#!/usr/bin/env python3
"""ci/perf.sh's report: one flow's counts, the base run twice and the work once, compared.
With --harvest <dir> only the deviation.on of the CLI's report in that output folder, the one thing the cache keeps.

The base against itself gives the noise floor: per part the relative difference of its two runs, floored by the
set's spread (the root mean square of those differences), so a part whose two runs happened to agree exactly does
not count every change as real. A part changed when its work count is more than three times that floor away from
the mean of its base runs. Totals and the changed parts count only the parts fully on their surfaces in the base's
first run (deviation.on, shown as 100.0%) that ran without error in all three."""

import argparse
import glob
import json
import math
import os
import statistics
import sys

K = 3.0  # a change counts beyond K times the noise floor
ZREC = 5.0  # a function's move counts beyond this many times its sampling error (many functions, one table)
FLAT = 1e-3  # instructions within their floor, or within this share, are flat: they cannot explain a layout effect


def perf_csv(path):
    """event -> (count or None when not counted, percent of the time it ran)"""
    out = {}
    try:
        with open(path) as f:
            for line in f:
                if line.startswith("#") or not line.strip():
                    continue
                c = line.rstrip("\n").split(";")
                if len(c) < 5:
                    continue
                try:
                    v = float(c[0])
                except ValueError:
                    v = None
                try:
                    pct = float(c[4])
                except ValueError:
                    pct = 0.0
                out[c[2]] = (v, pct)
    except OSError:
        pass
    return out


def notes(d, n):
    """the lines ci/perf.sh adds to a part's perf file: #status, #time, #on, #key"""
    out = {}
    try:
        with open(os.path.join(d, n + ".perf")) as f:
            for line in f:
                if line.startswith("#") and " " in line:
                    k, _, v = line[1:].rstrip("\n").partition(" ")
                    out[k] = v
    except OSError:
        pass
    return out


def time_file(d, n):
    """/usr/bin/time's line: peak resident KB, wall s, user s, system s, major, minor faults, involuntary, voluntary"""
    try:
        last = notes(d, n)["time"].split()
        return {k: float(v) for k, v in zip(("rss", "wall", "user", "sys", "major", "minor", "invol", "vol"), last)}
    except (KeyError, ValueError):
        return None


def status(d, n):
    try:
        return int(notes(d, n)["status"])
    except (KeyError, ValueError):
        return -1


def coverage(d, n):
    """the share of the part's area on its surfaces, kept from its report's deviation.on"""
    try:
        return float(notes(d, n)["on"])
    except (KeyError, ValueError):
        return None


def deviation_on(out):
    """deviation.on from the CLI's report in its output folder"""
    for j in glob.glob(os.path.join(out, "*.json")):
        try:
            with open(j) as f:
                return float(json.load(f)["deviation"]["on"])
        except (OSError, ValueError, KeyError, TypeError):
            continue
    return None


def pct(x):
    return f"{100 * x:+.4f}%" if abs(x) < 0.01 else f"{100 * x:+.2f}%"


def spread(x):
    return pct(x)[1:]


SHORT = {"cycles:u": "cycles", "branch-misses:u": "br-misses", "L1-icache-load-misses:u": "L1i-misses",
         "L1-dcache-load-misses:u": "L1d-misses", "LLC-load-misses:u": "LLC-misses"}
CACHE = ("L1-icache-load-misses:u", "L1-dcache-load-misses:u", "LLC-load-misses:u")


def big(x):
    return f"{x:.4e}"


def floors(rows, key):
    """per part the base's own spread, the set's spread (rms), and each part's threshold"""
    d = {n: r[key]["d"] for n, r in rows.items() if r[key]["d"] is not None}
    rms = math.sqrt(sum(v * v for v in d.values()) / len(d)) if d else 0.0
    for n, r in rows.items():
        own = r[key]["d"]
        r[key]["thr"] = K * max(own if own is not None else 0.0, rms)
    return d, rms


def compare(a, b, w):
    """the base's mean, its own relative spread, the work's relative change"""
    if a is None or b is None or w is None:
        return {"base": None, "d": None, "ch": None}
    m = (a + b) / 2
    if m == 0:  # nothing counted in the base (no migration, say): no share to give, the counts still summed
        return {"base": m, "d": None, "ch": None, "w": w, "a": a, "b": b}
    return {"base": m, "d": abs(b - a) / m, "ch": (w - m) / m, "w": w, "a": a, "b": b}


def compare_runs(bases, works):
    """compare() for several runs of each: the bases' mean, their range as the spread, the works' mean's change"""
    if len(bases) < 2 or not works or any(v is None for v in bases + works):
        return {"base": None, "d": None, "ch": None}
    m, w = sum(bases) / len(bases), sum(works) / len(works)
    if m == 0:
        return {"base": m, "d": None, "ch": None}
    return {"base": m, "d": (max(bases) - min(bases)) / m, "ch": (w - m) / m, "w": w}


def total(rows, key, names):
    """the totals' change and their noise floor: the larger of the base totals' own difference and the
    per-part noise added in quadrature"""
    names = [n for n in names if rows[n][key].get("d") is not None]
    sa = sum(rows[n][key]["a"] for n in names)
    sb = sum(rows[n][key]["b"] for n in names)
    sw = sum(rows[n][key]["w"] for n in names)
    m = (sa + sb) / 2
    if m == 0:
        return m, sw, 0.0, 0.0
    quad = math.sqrt(sum((rows[n][key]["d"] * rows[n][key]["base"]) ** 2 for n in names)) / m
    floor = K * max(abs(sb - sa) / m, quad)
    return m, sw, (sw - m) / m, floor


def main():
    p = argparse.ArgumentParser()
    for a in ("flow", "list", "base1", "base2", "work", "tier2", "t2base", "t2work", "passes", "record", "context",
              "lacking", "tsv", "candidates", "cbase", "cwork", "harvest"):
        p.add_argument("--" + a, default="")
    o = p.parse_args()
    if o.harvest:  # the one thing kept of a part's painted output
        on = deviation_on(o.harvest)
        print("" if on is None else repr(on))
        return
    if o.candidates:  # only the parts to measure again, written to that file
        sys.stdout = open(os.devnull, "w")
    slots = {"a": o.base1, "w": o.work, "b": o.base2}
    parts = []
    with open(o.list) as f:
        for line in f:
            if line.strip():
                fl, n, flags = (line.rstrip("\n").split("|") + ["", "", ""])[:3]
                parts.append((n, fl, flags))

    print(f"\n{'=' * 4} ci/perf.sh: the {o.flow} flow, {len(parts)} parts {'=' * 4}")
    if o.context:
        with open(o.context) as f:
            sys.stdout.write(f.read())
    lacking = [x for x in o.lacking.split("|") if x]
    print("counters     " + ("all counted" if not lacking else "lacking here, left out: " + "; ".join(lacking)))

    rows, failed, partial, outside = {}, [], [], []
    for n, _, _ in parts:
        st = {s: status(d, n) for s, d in slots.items()}
        if any(v != 0 for v in st.values()):
            failed.append(f"{n} ({', '.join(f'{s} exit {v}' for s, v in st.items() if v != 0)})")
            continue
        pc = {s: perf_csv(os.path.join(d, n + ".perf")) for s, d in slots.items()}
        tm = {s: time_file(d, n) for s, d in slots.items()}
        for s, c in pc.items():
            for e, (v, run) in c.items():
                if v is not None and run < 100:
                    partial.append(f"{n} {s} {e} {run:.0f}%")
        on = coverage(o.base1, n)
        r = {"on": on}
        for e in ("instructions:u", "branches:u", "cycles:u", "cpu-migrations"):
            r[e] = compare(*(pc[s].get(e, (None, 0))[0] for s in "abw"))
        for k in ("user", "rss", "minor", "major", "invol", "vol"):
            r[k] = compare(*((tm[s] or {}).get(k) for s in "abw"))
        r["faults"] = compare(*((tm[s]["minor"] + tm[s]["major"]) if tm[s] else None for s in "abw"))
        r["switches"] = compare(*((tm[s]["invol"] + tm[s]["vol"]) if tm[s] else None for s in "abw"))
        rows[n] = r
        if on is None or round(100 * on, 1) < 100.0:
            outside.append(f"{n} ({'no report' if on is None else f'{100 * on:.2f}%'})")
    counted = [n for n in rows if rows[n]["on"] is not None and round(100 * rows[n]["on"], 1) >= 100.0
               and rows[n]["instructions:u"]["ch"] is not None]

    print(f"\nparts        {len(counted)} counted, fully on their surfaces in the base's report")
    print("left out     " + (", ".join(outside) if outside else "none") + ": not fully on their surfaces")
    if failed:
        print("failed       " + ", ".join(failed))
    if partial:
        print(f"multiplexed  {len(partial)} counts ran part of the time (scaled by perf): " + ", ".join(partial[:8]))
    if not counted:
        print("\nno part to compare")
        return

    crow = {n: rows[n] for n in counted}
    d, rms = floors(crow, "instructions:u")
    dv = sorted(d.values())
    worst = max(d, key=d.get)
    print(f"\nnoise floor  the base against itself, instructions: per part median {spread(statistics.median(dv))}, "
          f"largest {spread(d[worst])} ({worst}), the set's spread (rms) {spread(rms)};")
    print(f"             a part changed beyond {K:g} x the larger of its own spread and the set's "
          f"(here at least {spread(K * rms)}); {sum(1 for v in dv if v == 0)} of {len(dv)} parts agreed exactly"
          + ("; rough: the set's spread from few parts (PERF_ONLY)" if len(dv) < 20 else ""))
    tot = {}
    for e, label in (("instructions:u", "instructions"), ("branches:u", "branches"), ("cycles:u", "cycles")):
        if crow[counted[0]][e]["ch"] is None:
            continue
        if e != "instructions:u":
            floors(crow, e)
        m, sw, ch, fl = total(crow, e, counted)
        tot[e] = (ch, fl)
        verdict = "beyond the noise" if abs(ch) > fl else "within the noise"
        note = ""
        if e == "cycles:u":  # time-like: how long the machine took over the work, the parts run side by side
            dc = sorted(v for v in floors(crow, e)[0].values())
            note = (f"; per part median {spread(statistics.median(dc))}; secondary"
                    + (", informational only: its floor is above 2%" if fl > 0.02 else "") if dc else "")
        print(f"{label:<13}{big(m)} -> {big(sw)}  {pct(ch)}  ({verdict}: floor of the total {spread(fl)}{note})")
    if "cycles:u" in tot and abs(tot["instructions:u"][0]) <= tot["instructions:u"][1] \
            and abs(tot["cycles:u"][0]) > tot["cycles:u"][1]:
        print(f"\033[33mCYCLES\033[0m       instructions within their floor, total cycles {pct(tot['cycles:u'][0])}, beyond "
              f"theirs: the same work taken faster or slower (code layout, caches), or the machine's load changed")

    # a part's own spread comes from two runs, and some parts' counts switch between paths from run to run (hash
    # maps' seeds): two runs that agree prove little. A part beyond its floor but within K x the largest difference
    # the base showed anywhere in the set is measured again, and changed only when every work run lies beyond every
    # base run, by more than K x the base runs' range (floored by the set's spread)
    moved = [n for n in counted if abs(crow[n]["instructions:u"]["ch"]) > crow[n]["instructions:u"]["thr"]]
    clear = K * dv[-1]
    doubt = [n for n in moved if abs(crow[n]["instructions:u"]["ch"]) <= clear]
    if o.candidates:
        names = set(doubt)
        with open(o.list) as f, open(o.candidates, "w") as c:
            c.writelines(ln for ln in f if ln.strip() and ln.split("|")[1] in names)
        return
    cb = [x for x in o.cbase.split("|") if x]
    cw = [x for x in o.cwork.split("|") if x]
    noise = []
    if doubt and cb and cw:
        for n in doubt:
            r = crow[n]["instructions:u"]
            B = [r["a"], r["b"]] + [perf_csv(os.path.join(x, n + ".perf")).get("instructions:u", (None, 0))[0] for x in cb]
            W = [r["w"]] + [perf_csv(os.path.join(x, n + ".perf")).get("instructions:u", (None, 0))[0] for x in cw]
            if any(v is None for v in B + W):
                continue  # not measured again: the first verdict stands
            mb, mw = sum(B) / len(B), sum(W) / len(W)
            r.update(base=mb, w=mw, ch=(mw - mb) / mb, thr=K * max((max(B) - min(B)) / mb, rms))
            if not ((min(W) > max(B) or max(W) < min(B)) and abs(r["ch"]) > r["thr"]):
                noise.append(n)
        moved = [n for n in moved if n not in noise]
    up = sorted((n for n in moved if crow[n]["instructions:u"]["ch"] > 0), key=lambda n: -crow[n]["instructions:u"]["ch"])
    dn = sorted((n for n in moved if crow[n]["instructions:u"]["ch"] < 0), key=lambda n: crow[n]["instructions:u"]["ch"])
    if doubt:
        print(f"measured again {len(doubt)} parts beyond their floor but within {K:g} x the set's largest base "
              f"difference ({spread(clear)}), {len(cb)} more runs of each build: "
              + (f"{len(doubt) - len(noise)} confirmed" if cb and cw else "not run (PERF_CONFIRM=0)")
              + (f"; noise: {', '.join(noise[:8])}{' ...' if len(noise) > 8 else ''}" if noise else ""))
    print(f"changed      {len(up)} parts more instructions, {len(dn)} fewer, {len(counted) - len(moved)} within the noise")
    for title, ns in (("more", up), ("fewer", dn)):
        for n in ns[:10]:
            r = crow[n]["instructions:u"]
            print(f"  {title:<6} {n:<34} {big(r['base'])} -> {big(r['w'])}  {pct(r['ch']):>10}  (floor {spread(r['thr'])})")
        if len(ns) > 10:
            print(f"  {title:<6} ... and {len(ns) - 10} more")

    def sums(k):
        a = sum(crow[n][k]["a"] for n in counted if "a" in crow[n][k])
        b = sum(crow[n][k]["b"] for n in counted if "a" in crow[n][k])
        w = sum(crow[n][k]["w"] for n in counted if "a" in crow[n][k])
        return a, b, w

    a, b, w = sums("user")
    if a + b:
        m = (a + b) / 2
        print(f"\nCPU time     {m:.1f} s -> {w:.1f} s user ({pct((w - m) / m)}); the base against itself "
              f"{a:.1f} s and {b:.1f} s ({spread(abs(b - a) / m)} apart): secondary, it does not reproduce here")
    a, b, w = sums("rss")
    if a + b:
        m = (a + b) / 2
        # peak memory moves by over 10% between runs of one binary on some parts: changed only beyond K x the
        # largest base difference in the set
        dm, _ = floors(crow, "rss")
        top = max(dm.values()) if dm else 0.0
        mem = sorted((n for n in counted if crow[n]["rss"]["ch"] is not None and abs(crow[n]["rss"]["ch"]) > K * top),
                     key=lambda n: -abs(crow[n]["rss"]["ch"]))
        print(f"peak memory  the CLI's own resident peak, summed: {m / 1024:.0f} MB -> {w / 1024:.0f} MB "
              f"({pct((w - m) / m)}); {len(mem)} parts beyond {K:g} x the largest base difference ({spread(top)})"
              + (": " + ", ".join(f"{n} {pct(crow[n]['rss']['ch'])}" for n in mem[:6]) if mem else ""))
    for k, label in (("faults", "page faults"), ("switches", "context switches"), ("cpu-migrations", "migrations")):
        a, b, w = sums(k)
        print(f"{label:<17}{(a + b) / 2:.0f} -> {w:.0f}  (the base's two runs {a:.0f} and {b:.0f})")

    # ---- tier 2: how the machine took it
    t2 = []
    if o.tier2 and os.path.exists(o.tier2):
        with open(o.tier2) as f:
            t2 = [ln.split("|")[1] for ln in f if ln.strip()]
    passes = [p.split(",") for p in o.passes.split("|") if p]
    layout = []
    if t2 and passes:
        events = [e for ps in passes for e in ps if e != "instructions:u"]
        suspect = []
        t2rows, t2partial = {}, []
        dirs = [("base", d_) for d_ in o.t2base.split("|") if d_] + [("work", d_) for d_ in o.t2work.split("|") if d_]
        for n in t2:
            runs = []
            for side, d_ in dirs:
                c = {}
                for k in range(len(passes)):
                    cc = perf_csv(os.path.join(d_, f"{n}.t2-{k}.perf"))
                    # each pass counts instructions too, to check it by: the run's tier-1 count
                    # of the same build, within the part's own floor (some parts vary by tenths of a percent)
                    canary = cc.pop("instructions:u", (None, 0))[0]
                    ir = rows.get(n, {}).get("instructions:u", {})
                    ref = ir.get("base" if side == "base" else "w")
                    tol = max(ir.get("thr") or K * max(ir.get("d") or 0.0, rms), FLAT)
                    if canary is not None and ref and abs(canary / ref - 1) > tol:
                        suspect.append(f"{n} {side} pass {k + 1}: instructions {pct(canary / ref - 1)} "
                                       f"(tolerance {spread(tol)})")
                    c.update(cc)
                runs.append((side, c))
                for e, (v, run) in c.items():
                    if v is not None and run < 100:
                        t2partial.append(f"{n} {side} {e} {run:.0f}%")
            t2rows[n] = {e: compare_runs([c.get(e, (None, 0))[0] for side, c in runs if side == "base"],
                                         [c.get(e, (None, 0))[0] for side, c in runs if side == "work"])
                         for e in events}
        fl = {e: floors(t2rows, e)[1] for e in events}
        print(f"\ntier 2       {len(t2)} parts, one at a time on one core; noise floor (the base against itself, "
              f"the set's rms): " + ", ".join(f"{SHORT.get(e, e)} {spread(fl[e])}" for e in events)
              + (f"; rough, from {len(t2)} part{'s' if len(t2) > 1 else ''}" if len(t2) < 5 else ""))
        print(f"  {'part':<34} {'instr':>10} " + " ".join(f"{SHORT.get(e, e):>12}" for e in events))
        maybe = []
        for n in t2:
            ir = rows.get(n, {}).get("instructions:u", {"ch": None, "thr": 0})
            cells, ups = [], {}
            for e in events:
                r = t2rows[n][e]
                if r["ch"] is None:
                    cells.append(f"{'n/a':>12}")
                    continue
                beyond = abs(r["ch"]) > r["thr"]
                ratio = r["w"] / r["base"] if r["base"] else float("nan")
                txt = (pct(r["ch"]) if abs(r["ch"]) < 1 else f"x{ratio:.2f}") + ("*" if beyond else " ")
                cells.append(f"{txt:>12}")
                if beyond and r["ch"] > 0:
                    ups[e] = SHORT.get(e, e) + (f" x{ratio:.1f}" if abs(r["ch"]) >= 1 else f" {pct(r['ch'])}")
            ich = ir["ch"]
            print(f"  {n:<34} {(pct(ich) if ich is not None else 'n/a'):>10} " + " ".join(cells)
                  + ("" if n in counted else "  (left out of the totals)"))
            flat = ich is not None and abs(ich) <= max(ir.get("thr") or 0, FLAT)
            cache = [ups[e] for e in CACHE if e in ups]
            if flat and "cycles:u" in ups and cache:
                layout.append(f"{n}: instructions {pct(ich)}, " + ", ".join([ups["cycles:u"]] + cache))
            elif flat and cache:
                maybe.append(f"{n}: instructions {pct(ich)}, " + ", ".join(cache) + ", cycles within the noise")
        print(f"  (* beyond {K:g} x the floor; a rise of 100% or more shown as a ratio)")
        if suspect:
            print("  \033[31msuspect\033[0m: a pass's instructions differ from the part's own count, so its other "
                  "counts may read wrong too: " + ", ".join(suspect[:8]))
        if t2partial:
            print("  multiplexed, counts scaled by perf: " + ", ".join(t2partial[:8]))
        if layout:
            print("\n\033[33mLAYOUT\033[0m       instructions flat, cycles and cache misses up: a layout effect, not "
                  "more work:")
            for x in layout:
                print("  " + x)
        else:
            print("layout       no part with instructions flat and cycles and cache misses up beyond the noise")
        for x in maybe:
            print("  cache misses up alone: " + x)

    # ---- per function
    rec = []
    if o.record and os.path.exists(o.record):
        with open(o.record) as f:
            rec = [ln.split("|")[1] for ln in f if ln.strip()]
    for n in rec:
        for ev in ("instructions", "cycles"):
            fa, fw = os.path.join(o.base1, f"{n}.{ev}.rec"), os.path.join(o.work, f"{n}.{ev}.rec")
            if not (os.path.exists(fa) and os.path.exists(fw)):
                continue
            sa, sw = symbols(fa), symbols(fw)
            ta, tw = sum(sa.values()), sum(sw.values())
            if not ta:
                continue
            try:
                with open(os.path.join(o.base1, f"{n}.{ev}.period")) as f:
                    period = int(f.read())
            except (OSError, ValueError):
                period = 1

            # a symbol's samples are a count: its sampling error about their square root. Ordered by how far its
            # move lies beyond that, not by its size: a big function's noise outweighs a small real change
            def z(s):
                x, y = sa.get(s, 0) / period, sw.get(s, 0) / period
                return abs(y - x) / math.sqrt(x + y) if x + y else 0.0

            names = sorted(set(sa) | set(sw), key=lambda s: -z(s))
            print(f"\nper function {n}, {ev} (perf record, one sample every {period}, {round(ta / period)} -> "
                  f"{round(tw / period)} samples): {big(ta)} -> {big(tw)} ({pct((tw - ta) / ta)}); the moves "
                  f"farthest beyond their sampling error (sigma), * beyond {ZREC:g} sigma:")
            for s in names[:15]:
                x, y = sa.get(s, 0), sw.get(s, 0)
                print(f"  {x / 1e6:>10.1f}M -> {y / 1e6:>10.1f}M  {(pct((y - x) / x) if x else 'new'):>10}"
                      f" {z(s):>5.1f}{'*' if z(s) > ZREC else ' '} {s[:100]}")

    if o.tsv:
        with open(o.tsv, "w") as f:
            f.write("part\tcounted\ton\tinstr_base1\tinstr_base2\tinstr_work\tchange\tfloor\tuser_base1\tuser_base2"
                    "\tuser_work\trss_base1_kb\trss_work_kb\tchanged\n")
            for n, r in rows.items():
                i, u, m = r["instructions:u"], r["user"], r["rss"]
                f.write("\t".join(str(x) for x in (
                    n, int(n in counted), r["on"], i.get("a"), i.get("b"), i.get("w"), i.get("ch"), i.get("thr"),
                    u.get("a"), u.get("b"), u.get("w"), m.get("a"), m.get("w"), int(n in moved))) + "\n")


def symbols(path):
    """perf report's period per symbol"""
    out = {}
    with open(path) as f:
        for line in f:
            if line.startswith("#") or ";" not in line:
                continue
            v, _, s = line.partition(";")
            try:
                out[s.strip()] = out.get(s.strip(), 0) + float(v)
            except ValueError:
                continue
    return out


if __name__ == "__main__":
    main()
