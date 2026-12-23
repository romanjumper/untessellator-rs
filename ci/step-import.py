#!/usr/bin/env python3
"""Import the STEP files `untessellator --solid` writes in SolidCraft, and tally its import warnings by kind.

For each part (a mesh path, or a gallery id: gallery/parts/<id>/<id>.zip's input.stl, with its hint from
ci/hints.tsv) it writes the STEP with --solid (and --allow-invalid: every file, valid or not), then imports it with
`solidcraft-cli run --in <part>.step --json-out` (solidcraft-cli, or $SOLIDCRAFT_CLI) and records what SolidCraft says: its import warnings (those
`--fail-on-import-warnings` fails on; each one's kind: its text with the solid's number and the counts taken out,
and its count), and the bodies, whether each is closed, their volume and area, and how long the import took: its
wall seconds and its CPU seconds (user and system, every thread of SolidCraft's, by /usr/bin/time), the CPU the
measure a loaded machine blurs least. A part with no warning imports clean.

  ci/step-import.py PART ...                  those parts (.stl/.ctm paths or gallery ids)
  ci/step-import.py --gallery                 every gallery part
  --untess BIN   the untessellator to run (default target/release/untessellator)
  --out DIR      where the files go (default target/step-import); one row per part in DIR/import.tsv
  --against TSV  an earlier run's import.tsv: print the parts whose warnings, bodies, closedness, volume or area
                 differ from it, and those whose import took over twice the CPU and over 10 s more (with no parts
                 given, the run already in --out is compared, nothing run)
  --timeout S    seconds per part for each program (default 600)
  --strict       import each part a second time with --fail-on-import-warnings, and note a part whose exit does
                 not agree with its warnings
  -j N           parts at once (default: half the cores)

Report only: no baseline, not part of ci/check.sh (which must not need SolidCraft).
"""

import argparse
import collections
import concurrent.futures as cf
import json
import os
import re
import signal
import subprocess
import sys
import time
import zipfile

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
CLI = os.environ.get("SOLIDCRAFT_CLI", "solidcraft-cli")


def hints():
    out = {}
    with open(os.path.join(ROOT, "ci", "hints.tsv")) as f:
        for line in f:
            cols = line.rstrip("\n").split("\t")
            if len(cols) >= 2 and not line.startswith("#"):
                out[cols[0]] = cols[1]
    return out


def kind(warning):
    """A warning's kind: its text after the solid's number, with every number taken out; and its count (the first
    number in it, 1 if none)."""
    text = re.sub(r"^.*?warning: (solid #\d+: )?", "", warning.strip())
    m = re.search(r"\d+(\.\d+)?", text)
    count = int(float(m.group(0))) if m and m.start() == 0 else 1
    return re.sub(r"\d+(\.\d+)?(e-?\d+)?", "N", text), count


def run_part(part, hint, args):
    name = os.path.basename(part)
    for ext in (".stl", ".ctm"):
        if name.endswith(ext):
            name = name[: -len(ext)]
    work = os.path.join(args.out, name)
    os.makedirs(work, exist_ok=True)
    row = {"part": name, "result": "", "bodies": "", "closed": "", "volume": "", "area": "", "warnings": {}, "wall": "", "cpu": ""}
    mesh = part
    if not os.path.exists(part):
        # a matched part's zip holds its STL; a miss's is beside its zip, <id>.stl (as ci/gallery-extract.sh reads)
        beside = os.path.join(ROOT, "gallery", "parts", part, f"{part}.stl")
        with zipfile.ZipFile(os.path.join(ROOT, "gallery", "parts", part, f"{part}.zip")) as z:
            if "input.stl" in z.namelist() or not os.path.exists(beside):
                z.extract("input.stl", work)
                mesh = os.path.join(work, "input.stl")
            else:
                mesh = beside
    # every STEP file written, whatever its checks find: SolidCraft's import is what is tallied
    cmd = [args.untess, mesh, "-o", work, "-q", "--solid", "--allow-invalid"]
    for h in hint.split():
        if h.startswith("tol="):
            cmd += ["--tol", h[4:]]
        elif h == "skip":
            row["result"] = "skip"
            return row
    stem = os.path.splitext(os.path.basename(mesh))[0]
    step = os.path.join(work, f"{stem}.step")
    try:
        p = subprocess.run(cmd, capture_output=True, text=True, timeout=args.timeout,
                           env={**os.environ, "SOLIDCRAFT_CLI": os.path.join(work, "none")})
    except subprocess.TimeoutExpired:
        row["result"] = "timeout"
        return row
    if not os.path.exists(step):
        row["result"] = "no-step"
        return row
    report = os.path.join(work, "import.json")
    # the warnings are those --fail-on-import-warnings fails on (it writes no report then, so one import without
    # it gives both: the warnings on stderr and the report); --strict imports with it as well, to check the exit
    timing = os.path.join(work, "import.time")
    p = timed([CLI, "run", "--in", step, "--json-out", report], args.timeout, work, timing)
    if p is None:
        row["result"] = "sc-timeout"
        row["wall"] = row["cpu"] = ">%g" % args.timeout
        return row
    try:
        with open(timing) as f:
            wall, user, sys_ = (float(x) for x in f.read().split()[-3:])
        row["wall"], row["cpu"] = "%.1f" % wall, "%.1f" % (user + sys_)
    except (OSError, ValueError):
        pass
    for line in p.stderr.splitlines():
        if "warning:" in line:
            k, n = kind(line)
            row["warnings"][k] = row["warnings"].get(k, 0) + n
    if p.returncode != 0:
        row["result"] = "sc-error: " + (p.stderr.strip().splitlines() or ["?"])[-1][:200]
        return row
    if args.strict:
        try:
            q = subprocess.run([CLI, "run", "--in", step, "--fail-on-import-warnings"],
                               capture_output=True, text=True, timeout=args.timeout, cwd=work)
            if (q.returncode == 0) != (not row["warnings"]):
                row["warnings"]["strict exit disagrees"] = 1
        except subprocess.TimeoutExpired:
            pass
    try:
        with open(report) as f:
            res = json.load(f)
        bodies = res.get("bodies", [])
        row["bodies"] = len(bodies)
        row["closed"] = sum(1 for b in bodies if b.get("closed"))
        # a body SolidCraft gives no volume or area (an open one, say) leaves the part's blank
        for key, field in (("volume", "volume_mm3"), ("area", "area_mm2")):
            values = [b.get(field) for b in bodies]
            if all(isinstance(v, (int, float)) for v in values):
                row[key] = "%.6g" % sum(values)
        row["result"] = "ok" if not row["warnings"] else "warned"
    except (OSError, json.JSONDecodeError):
        row["result"] = row["result"] or "no-report"
    return row


def timed(cmd, timeout, cwd, timing):
    """`cmd` run in a process group of its own under /usr/bin/time (its wall, user and system seconds written to
    `timing`): the finished process, or None when it ran past `timeout` (the whole group killed then, SolidCraft
    with its wrapper)."""
    wrapped = ["/usr/bin/time", "-f", "%e %U %S", "-o", timing] + cmd if os.path.exists("/usr/bin/time") else cmd
    # a cache of SolidCraft's own, new for each import: an earlier read of the same file is not reused, so the time
    # is the import's
    cache = os.path.join(cwd, "sc-cache-%d-%d" % (os.getpid(), time.time_ns()))
    env = {**os.environ, "SOLIDCRAFT_IMPORT_CACHE_DIR": cache}
    with subprocess.Popen(wrapped, stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True, cwd=cwd, env=env,
                          start_new_session=True) as p:
        try:
            out, err = p.communicate(timeout=timeout)
        except subprocess.TimeoutExpired:
            os.killpg(p.pid, signal.SIGKILL)
            p.communicate()
            return None
    return subprocess.CompletedProcess(cmd, p.returncode, out, err)


def guarded(part, hint, args):
    try:
        return run_part(part, hint, args)
    except Exception as e:  # one part's failure is its row, not the run's end
        return {"part": os.path.basename(part), "result": f"error: {e}"[:200], "bodies": "", "closed": "", "volume": "",
                "area": "", "warnings": {}, "wall": "", "cpu": ""}


def write_tsv(rows, path):
    with open(path, "w") as f:
        f.write("part\tresult\tbodies\tclosed\tvolume\tarea\twarnings\twall_s\tcpu_s\n")
        for r in rows:
            w = ";".join(f"{k}={n}" for k, n in sorted(r["warnings"].items()))
            f.write(f"{r['part']}\t{r['result']}\t{r['bodies']}\t{r['closed']}\t{r['volume']}\t{r['area']}\t{w}"
                    f"\t{r.get('wall', '')}\t{r.get('cpu', '')}\n")


def read_tsv(path):
    rows = {}
    with open(path) as f:
        next(f)
        for line in f:
            c = line.rstrip("\n").split("\t")
            # each kind=count, joined by ";" (a kind's text may hold one too)
            w = {k: int(n) for k, n in re.findall(r"(.*?)=(\d+)(?:;|$)", c[6] if len(c) > 6 else "")}
            # the times are the last two columns of a run that kept them
            rows[c[0]] = {"part": c[0], "result": c[1], "bodies": c[2], "closed": c[3], "volume": c[4],
                          "area": c[5], "warnings": w, "wall": c[7] if len(c) > 8 else "", "cpu": c[8] if len(c) > 8 else ""}
    return rows


def seconds(x):
    """A time column's seconds: a number, or None (not kept, or past a timeout: `>S`)."""
    try:
        return float(x)
    except (TypeError, ValueError):
        return None


def slower(o, r):
    """An import that took over twice the CPU it took before and over 10 s more (a timeout now, a finished one
    before, counted at the timeout): its two times, else None."""
    a, b = seconds(o.get("cpu")), r.get("cpu", "")
    if a is None or not b:
        return None
    nb = seconds(b) if not b.startswith(">") else seconds(b[1:])
    if nb is None or not (nb > 2 * a and nb - a > 10):
        return None
    return f"import CPU {a:g} s -> {b} s"


def summary(rows, label):
    tally = collections.Counter()
    parts = collections.Counter()
    for r in rows:
        for k, n in r["warnings"].items():
            tally[k] += n
            parts[k] += 1
    results = collections.Counter(r["result"].split(":")[0] for r in rows)
    cpu = [float(r["cpu"]) for r in rows if seconds(r.get("cpu", ""))]
    timed_ = f"; import CPU {sum(cpu):.0f} s over {len(cpu)} parts" if cpu else ""
    print(f"== {label}: {len(rows)} parts; " + ", ".join(f"{k} {n}" for k, n in sorted(results.items())) + timed_)
    for k, n in sorted(tally.items(), key=lambda kv: (-kv[1], kv[0])):
        print(f"  {n:6d} in {parts[k]:4d} parts  {k}")


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("parts", nargs="*")
    ap.add_argument("--gallery", action="store_true")
    ap.add_argument("--untess", default=os.path.join(ROOT, "target", "release", "untessellator"))
    ap.add_argument("--out", default=os.path.join(ROOT, "target", "step-import"))
    ap.add_argument("--against")
    ap.add_argument("--timeout", type=float, default=600)
    ap.add_argument("--strict", action="store_true")
    ap.add_argument("-j", type=int, default=max(1, (os.cpu_count() or 2) // 2))
    args = ap.parse_args()
    args.out = os.path.abspath(args.out)
    args.untess = os.path.abspath(args.untess)
    parts = [os.path.abspath(p) if os.path.exists(p) else p for p in args.parts]
    if args.gallery:
        parts += sorted(os.listdir(os.path.join(ROOT, "gallery", "parts")))
    done = os.path.join(args.out, "import.tsv")
    if not parts and args.against and os.path.exists(done):
        # no parts: the run in --out compared with --against, nothing run
        rows = list(read_tsv(done).values())
        parts = None
    elif not parts:
        ap.error("no parts")
    if parts is not None:
        rows = run_all(parts, args)
    summary(rows, args.out)
    if args.against:
        compare(rows, args.against)
    return 0


def run_all(parts, args):
    os.makedirs(args.out, exist_ok=True)
    hs = hints()
    with cf.ThreadPoolExecutor(args.j) as ex:
        futs = {ex.submit(guarded, p, hs.get(p, ""), args): p for p in parts}
        rows = []
        for fut in cf.as_completed(futs):
            r = fut.result()
            rows.append(r)
            w = ", ".join(f"{k}={n}" for k, n in sorted(r["warnings"].items()))
            print(f"{r['part']}\t{r['result']}\t{r['volume']}\t{w}", flush=True)
    rows.sort(key=lambda r: r["part"])
    write_tsv(rows, os.path.join(args.out, "import.tsv"))
    return rows


def compare(rows, against):
    old = read_tsv(against)
    summary([o for p, o in old.items() if p in {r["part"] for r in rows}], against)
    for r in rows:
        o = old.get(r["part"])
        if o is None:
            continue
        moved = []
        if o["result"] != r["result"]:
            moved.append(f"result {o['result']} -> {r['result']}")
        for key in ("bodies", "closed"):
            if str(o[key]) != str(r[key]):
                moved.append(f"{key} {o[key]} -> {r[key]}")
        for key in ("volume", "area"):
            a, b = o[key], r[key]
            if a and b and abs(float(a) - float(b)) > 1e-5 * max(1.0, abs(float(a))):
                moved.append(f"{key} {a} -> {b}")
        for k in sorted(set(o["warnings"]) | set(r["warnings"])):
            if o["warnings"].get(k, 0) != r["warnings"].get(k, 0):
                moved.append(f"'{k}' {o['warnings'].get(k, 0)} -> {r['warnings'].get(k, 0)}")
        if s := slower(o, r):
            moved.append("SLOWER: " + s)
        if moved:
            print(f"{r['part']}: " + "; ".join(moved))


if __name__ == "__main__":
    sys.exit(main())
