"""Which of the system's functions go onto the PXA270's own memory (ADR-0006).

    python tools/perf/fast_code.py <the image that was run.elf> <cache profile> [kilobytes] > shell/today/fast-code.txt

The profile is the X51v's caches modelled over the whole system in the
emulator: a line an instruction, its address, runs, fetch, load and store
misses. A function is worth its lines fetched for each byte it takes, so a
large one with a few busy lines doesn't push out ten small ones. The names are
written with the crates' own numbers left open (they change with every build);
shell/today/build.rs puts them together in the image.
"""

import bisect
import glob
import os
import re
import subprocess
import sys


def symbols(elf):
    nm = glob.glob(os.path.expanduser("~/.rustup/toolchains/*/lib/rustlib/*/bin/llvm-nm.exe"))[0]
    out = subprocess.run(
        [nm, "-n", "-S", "--defined-only", elf], capture_output=True, text=True, errors="replace", check=True
    ).stdout
    found = []
    for line in out.splitlines():
        p = line.split()
        if len(p) == 4 and p[2] in "tTwW" and int(p[1], 16) > 0:
            found.append((int(p[0], 16) & ~1, int(p[1], 16), p[3]))
    return found


def main():
    elf, profile = sys.argv[1], sys.argv[2]
    room = int(sys.argv[3] if len(sys.argv) > 3 else 124) * 1024
    syms = symbols(elf)
    starts = [s[0] for s in syms]
    fetched, all_fetched = {}, 0
    ran, begun = set(), set()
    for line in open(profile):
        p = line.split()
        if len(p) != 5:
            continue
        pc, misses = int(p[0], 16), int(p[2])
        all_fetched += misses
        i = bisect.bisect_right(starts, pc) - 1
        if i >= 0 and pc < syms[i][0] + syms[i][1]:
            fetched[i] = fetched.get(i, 0) + misses
            ran.add(i)
            if pc == starts[i]:
                begun.add(i)
    # A function that ran was begun: where most weren't, the profile is of
    # another build (2026-12-31: the emulator's own build counted, the X51v's
    # named, and a list of nonsense that looked like one).
    if 10 * len(begun) < 8 * len(ran):
        sys.exit(f"{len(begun)} of {len(ran)} functions run were begun: this profile is of another image")
    # (assembly keeps its place: the vectors' code is found by address)
    ranked = sorted(
        (i for i in fetched if fetched[i] and syms[i][2].startswith("_R") and "4twin" not in syms[i][2]),
        key=lambda i: -fetched[i] / syms[i][1],
    )
    size = got = 0
    names = []
    for i in ranked:
        # (a function starts on four bytes)
        n = (syms[i][1] + 3) & ~3
        if size + n > room:
            continue
        size += n
        got += fetched[i]
        names.append(re.sub(r"Cs[0-9A-Za-z]+_", "Cs*_", syms[i][2]))
    print(f"# {len(names)} functions, {size} bytes, {100 * got / all_fetched:.0f} % of the lines fetched (tools/perf/fast_code.py)")
    seen = set()
    for n in names:
        if n not in seen:
            seen.add(n)
            print(n)


main()
