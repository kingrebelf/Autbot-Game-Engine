#!/usr/bin/env python3
"""What a change costs in a frame: compare the output of `autbot bench` for two builds.

    frame_cost.py <old.txt> <new.txt> [<old2.txt> <new2.txt> ...]

Each file is what `autbot bench --views "...;..."` printed. For every view the graphics card's passes and the
processor's timers are set side by side, and those that changed by more than the runs vary by are listed. Several
pairs of runs are averaged.

A machine that is busy or saving power is slower in everything. Some passes do exactly the same work in every build
(YARD): how long those took says how fast the graphics card was running, and the new times are corrected by it. A run
whose card was more than 15% off is called out: run it again. The processor has such steps too (CPU_YARD): another
program taking its cores makes them slower, and the steps that spread over all cores slower still, so processor times
are not corrected, only called out. Below 0.5 ms, or on a machine with other work, they mean little.
"""
import re
import statistics
import sys

YARD = ("sky env", "cloud shadow", "sky clouds", "sky bake")
CPU_YARD = ("finish post", "bf tiles", "finish begin", "bf particles, rocks", "sim player")
# parts of a frame that contain others
SUMS = ("gpu total", "build frame", "render encode", "render finish", "bf entities", "rt total", "re compute, rt")


def read(path):
    """{view: {"gpu": {pass: ms}, "cpu": {timer: ms}, "avg": ms}}"""
    views, name = {}, "view"
    for line in open(path, errors="replace"):
        if m := re.match(r"view \d+: (\[.*?\].*)", line):
            name = m[1].strip()
        elif m := re.match(r"bench .*avg ([\d.]+) ms.*p99 ([\d.]+) ms", line):
            views.setdefault(name, {})["avg"] = float(m[1])
            views[name]["p99"] = float(m[2])
        elif m := re.match(r"  (gpu|cpu) ms: (.*)", line):
            views.setdefault(name, {})[m[1]] = {k.strip(): float(v) for k, v in re.findall(r"([^|]+?) ([\d.]+) \(max [\d.]+\)", m[2])}
    return {k: v for k, v in views.items() if "gpu" in v and "cpu" in v}


def mean(runs, view, kind):
    out = {}
    for r in runs:
        for k, v in r.get(view, {}).get(kind, {}).items():
            out.setdefault(k, []).append(v)
    return {k: sum(v) / len(v) for k, v in out.items()}


def main(files):
    if len(files) < 2 or len(files) % 2:
        sys.exit(__doc__)
    old, new = [read(f) for f in files[0::2]], [read(f) for f in files[1::2]]
    views = [v for v in old[0] if all(v in r for r in old + new)]
    if not views:
        sys.exit("no view was measured in both runs (did a run stop early?)")
    worst = 0.0
    for v in views:
        a, b = mean(old, v, "gpu"), mean(new, v, "gpu")
        yard = sum(b.get(k, 0) for k in YARD) / max(sum(a.get(k, 0) for k in YARD), 1e-6) or 1.0
        print(f"\nview {v}")
        if abs(yard - 1) > 0.15:
            print(f"  ! the graphics card ran at {100 / yard:.0f}% of the old run's speed (passes that never change took {yard:.2f} times as long). Run it again.")
        b = {k: x / yard for k, x in b.items()}
        d = b.get("gpu total", 0) - a.get("gpu total", 0)
        worst = max(worst, d)
        print(f"  graphics card  {a.get('gpu total', 0):7.2f} -> {b.get('gpu total', 0):7.2f} ms  ({d:+.2f})")
        rows = [(b.get(k, 0) - a.get(k, 0), k) for k in {*a, *b} if k not in SUMS]
        for diff, k in sorted(rows, key=lambda x: -abs(x[0])):
            if abs(diff) > max(0.10, 0.04 * a.get(k, 0)):
                print(f"      {k:<18}{a.get(k, 0):7.2f} -> {b.get(k, 0):7.2f}  ({diff:+.2f})")
        a, b = mean(old, v, "cpu"), mean(new, v, "cpu")
        one, two = (x.get("build frame", 0) + x.get("render encode", 0) + sum(t for k, t in x.items() if k.startswith("sim ")) for x in (a, b))
        print(f"  processor      {one:7.2f} -> {two:7.2f} ms  ({two - one:+.2f})")
        slower = statistics.median([b[k] / a[k] for k in CPU_YARD if a.get(k) and k in b] or [1.0])
        if slower > 1.1 or slower < 0.9:
            print(f"  ! steps that never change took the processor {slower:.2f} times as long: other programs were busy in one of the runs.")
        rows = [(b.get(k, 0) - a.get(k, 0), k) for k in {*a, *b} if k not in SUMS]
        for diff, k in sorted(rows, key=lambda x: -abs(x[0])):
            if abs(diff) > max(0.25, 0.25 * a.get(k, 0)):
                print(f"      {k:<18}{a.get(k, 0):7.2f} -> {b.get(k, 0):7.2f}  ({diff:+.2f})")
    print(f"\nmost added in one view: {worst:+.2f} ms on the graphics card")


if __name__ == "__main__":
    main(sys.argv[1:])
