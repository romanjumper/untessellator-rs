#!/usr/bin/env python3
"""Compare `untessellator --solid` with the original STEP of every gallery part, in SolidCraft.

For each part (gallery/parts/<id>/<id>.zip: input.stl and original.step) it paints the mesh with --solid (with the
part's hint from ci/hints.tsv), then in SolidCraft (solidcraft-cli, or $SOLIDCRAFT_CLI) opens the original, inserts
the rebuilt STEP beside it, pairs each original body with the rebuilt body nearest it (centre of mass and volume)
and compares each pair with inspect.compare: how far each surface is from the other (both ways), the material only
in one of them, and the volume difference.

A part passes when it builds, has as many bodies as the original, every body closed, and every pair is within
--tol (mm; default the larger of 1 um and 1e-4 x the part's diagonal) both ways, with no material only in one.

  ci/compare-solids.py                     every gallery part
  ci/compare-solids.py 00000079_020 ...    those parts
  -j N        parts at once (default: half the cores)
  --tol MM    the pass bar instead of the default
  --keep DIR  keep each part's files (input.step, original.step, the SolidCraft scripts) in DIR/<id>
  --tsv FILE  one row per part (default out/solid-compare.tsv)

Exits 1 when any part fails. Report only: no baseline, not part of ci/check.sh.
"""

import argparse
import concurrent.futures as cf
import json
import math
import os
import shutil
import subprocess
import sys
import tempfile
import zipfile

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
CLI = os.environ.get("SOLIDCRAFT_CLI", "solidcraft-cli")
UNTESS = os.path.join(ROOT, "target", "release", "untessellator")


def hints():
    out = {}
    with open(os.path.join(ROOT, "ci", "hints.tsv")) as f:
        for line in f:
            cols = line.rstrip("\n").split("\t")
            if len(cols) >= 2 and not line.startswith("#"):
                out[cols[0]] = cols[1]
    return out


def solidcraft(work, script, timeout=900):
    """Runs a command script on original.step; returns each step's result."""
    path = os.path.join(work, "script.json")
    with open(path, "w") as f:
        json.dump(script, f)
    p = subprocess.run(
        [CLI, "run", path, "--in", os.path.join(work, "original.step"), "--results", "--quiet"],
        capture_output=True, text=True, timeout=timeout, cwd=work,
    )
    try:
        res = json.loads(p.stdout)
    except json.JSONDecodeError:
        raise RuntimeError(f"solidcraft: {p.stderr.strip()[-300:] or p.stdout[-300:]}")
    if isinstance(res, dict) and res.get("error"):
        raise RuntimeError(f"solidcraft: {res['error']}")
    return res


def compare_part(pid, hint, tol_arg, keep):
    work = os.path.join(keep, pid) if keep else tempfile.mkdtemp(prefix=f"cmp-{pid}-")
    os.makedirs(work, exist_ok=True)
    row = {"part": pid}
    try:
        with zipfile.ZipFile(os.path.join(ROOT, "gallery", "parts", pid, f"{pid}.zip")) as z:
            z.extract("input.stl", work)
            z.extract("original.step", work)
        # the STEP written whatever its own checks find: SolidCraft's comparison judges it here
        args = [UNTESS, os.path.join(work, "input.stl"), "-o", work, "-q", "--solid", "--allow-invalid", "--classic"]
        for h in hint.split():  # one or more, space-separated
            if h.startswith("tol="):
                args += ["--tol", h[4:]]
            elif h.startswith("freeform="):
                args += ["--freeform", h[9:]]
            elif h == "skip":
                row["result"] = "skip"
                return row
        # the STEP only: SolidCraft is run here, on both
        p = subprocess.run(args, capture_output=True, text=True, timeout=900,
                           env={**os.environ, "SOLIDCRAFT_CLI": os.path.join(work, "none")})
        if not os.path.exists(os.path.join(work, "input.step")):
            row["result"] = "FAIL"
            row["why"] = (p.stderr.strip().splitlines() or ["no STEP"])[-1]
            return row

        # 1: the rebuilt bodies beside the original's, each measured
        insert = {"command": "file.insert_step",
                  "params": {"path": "input.step", "flatten": True, "link": False, "name": "rebuilt"}}
        res = solidcraft(work, [insert, {"command": "inspect.measure", "params": {}}])
        ours = set(res[0]["created_bodies"])
        bodies = res[1]["bodies"]
        orig = [b for b in bodies if b["name"] not in ours]
        built = [b for b in bodies if b["name"] in ours]
        lo = [min(b["bbox"]["min"][k] for b in orig) for k in range(3)]
        hi = [max(b["bbox"]["max"][k] for b in orig) for k in range(3)]
        diag = math.dist(lo, hi)
        tol = tol_arg or max(1e-3, 1e-4 * diag)
        row.update(bodies=f"{len(built)}/{len(orig)}", diag=diag, tol=tol,
                   closed=all(b["closed"] for b in built))
        # pairs: each original body with the rebuilt one nearest it
        def key(a, b):
            ca, cb = a.get("center_of_mass") or [0] * 3, b.get("center_of_mass") or [0] * 3
            va, vb = a.get("volume_mm3") or 0, b.get("volume_mm3") or 0
            return math.dist(ca, cb) / diag + abs(va - vb) / max(abs(va), 1e-9)
        free, pairs = list(built), []
        for o in orig:
            if not free:
                break
            b = min(free, key=lambda b: key(o, b))
            free.remove(b)
            pairs.append((o["name"], b["name"]))

        if not pairs:
            row["result"] = "FAIL"
            row["why"] = f"body count {len(built)}/{len(orig)}"
            return row

        # 2: each pair compared
        script = [insert] + [{"command": "inspect.compare", "params": {"a": a, "b": b, "tolerance": tol}}
                             for a, b in pairs]
        res = solidcraft(work, script)[1:]
        dev = max(r["deviation"]["max_mm"] for r in res)
        mean = max(max(r["deviation"]["a_to_b"]["mean_mm"], r["deviation"]["b_to_a"]["mean_mm"]) for r in res)
        beyond = sum((r["deviation"]["a_to_b"]["area_beyond_mm2"] or 0) + (r["deviation"]["b_to_a"]["area_beyond_mm2"] or 0)
                     for r in res)
        # null where SolidCraft could not measure it (no volume to split): then none
        only = sum((r["only_in_a"]["volume_mm3"] or 0) + (r["only_in_b"]["volume_mm3"] or 0) for r in res)
        vol_a = sum(r["a"].get("volume_mm3") or 0 for r in res)
        dvol = sum(r["difference"].get("volume_mm3") or 0 for r in res)
        row.update(max_mm=dev, max_rel=dev / diag, mean_mm=mean, beyond_mm2=beyond, only_mm3=only,
                   dvol_pct=100 * dvol / vol_a if vol_a else float("nan"),
                   faces=f'{sum(r["b"]["faces"] for r in res)}/{sum(r["a"]["faces"] for r in res)}')
        fails = []
        if len(built) != len(orig):
            fails.append("body count")
        if not row["closed"]:
            fails.append("open")
        if dev > tol:
            fails.append(f"{dev:.2g} mm off")
        if only > 0:
            fails.append(f"{only:.3g} mm3 only in one")
        row["result"] = "FAIL" if fails else "ok"
        row["why"] = ", ".join(fails)
    except Exception as e:  # one part's failure is that part's row
        row["result"] = "FAIL"
        row["why"] = str(e)[:300]
    finally:
        if not keep:
            shutil.rmtree(work, ignore_errors=True)
    return row


COLS = ["part", "result", "bodies", "faces", "closed", "max_mm", "max_rel", "mean_mm", "beyond_mm2", "only_mm3",
        "dvol_pct", "tol", "why"]


def fmt(v):
    if isinstance(v, float):
        return f"{v:.3g}"
    return "" if v is None else str(v)


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("parts", nargs="*")
    ap.add_argument("-j", type=int, default=max(1, (os.cpu_count() or 2) // 2))
    ap.add_argument("--tol", type=float)
    ap.add_argument("--keep")
    ap.add_argument("--tsv", default=os.path.join(ROOT, "out", "solid-compare.tsv"))
    a = ap.parse_args()
    if shutil.which(CLI) is None and not os.path.exists(CLI):
        sys.exit(f"{CLI} not found: install SolidCraft or set $SOLIDCRAFT_CLI")
    if subprocess.run(["cargo", "build", "--release", "-q", "--bin", "untessellator"], cwd=ROOT).returncode:
        sys.exit("build failed")
    parts = a.parts or sorted(os.listdir(os.path.join(ROOT, "gallery", "parts")))
    h = hints()
    rows = []
    with cf.ThreadPoolExecutor(a.j) as ex:
        futs = {ex.submit(compare_part, p, h.get(p, ""), a.tol, a.keep): p for p in parts}
        for f in cf.as_completed(futs):
            r = f.result()
            rows.append(r)
            print(f"[{len(rows)}/{len(parts)}] {r['part']}: {r['result']}"
                  + (f"  max {fmt(r.get('max_mm'))} mm ({fmt(r.get('max_rel'))} x diag), mean {fmt(r.get('mean_mm'))}"
                     f", volume {fmt(r.get('dvol_pct'))}%" if "max_mm" in r else "")
                  + (f"  [{r['why']}]" if r.get("why") else ""), flush=True)
    rows.sort(key=lambda r: r["part"])
    os.makedirs(os.path.dirname(a.tsv), exist_ok=True)
    with open(a.tsv, "w") as f:
        f.write("\t".join(COLS) + "\n")
        for r in rows:
            f.write("\t".join(fmt(r.get(c)) for c in COLS) + "\n")
    done = [r for r in rows if "max_mm" in r]
    bad = [r for r in rows if r["result"] == "FAIL"]
    if done:
        devs = sorted(r["max_rel"] for r in done)
        print(f"\n{len(rows)} parts: {len(rows) - len(bad)} pass, {len(bad)} fail; deviation x diagonal: "
              f"median {devs[len(devs) // 2]:.2g}, worst {devs[-1]:.2g}; wrote {a.tsv}")
    for r in bad:
        print(f"  FAIL {r['part']}: {r.get('why')}")
    sys.exit(1 if bad else 0)


if __name__ == "__main__":
    main()
