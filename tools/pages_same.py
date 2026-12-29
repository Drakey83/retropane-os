"""Compares two folders of pages kept by xtask's every_page_by_the_model
(raw 565, 480 x 640): which pages differ, in how many pixels, and by how many
steps of a channel at most.  python tools/pages_same.py BEFORE AFTER
"""
import array
import pathlib
import sys

before, after = map(pathlib.Path, sys.argv[1:3])
names = {p.name for p in before.glob("*.565")}
other = {p.name for p in after.glob("*.565")}
bad = sorted(names ^ other)
worst, changed = 0, 0
for name in sorted(names & other):
    a, b = (array.array("H", (d / name).read_bytes()) for d in (before, after))
    off = [i for i, (x, y) in enumerate(zip(a, b)) if x != y]
    if not off:
        continue
    changed += 1
    step = max(
        max(abs((a[i] >> s & m) - (b[i] >> s & m)) for s, m in ((0, 31), (5, 63), (11, 31)))
        for i in off
    )
    worst = max(worst, step)
    print(f"{name}: {len(off)} px, up to {step} steps, first at {off[0] % 480},{off[0] // 480}")
print(f"{len(names & other)} pages, {changed} differ, the worst by {worst} steps; in one folder only: {bad}")
sys.exit(bool(changed or bad))
