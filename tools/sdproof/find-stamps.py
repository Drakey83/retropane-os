"""Did a write of the drivers' test land in a file it had no business in?

    python -I tools/sdproof/find-stamps.py <a file or folder> [more ...]
    python -I tools/sdproof/find-stamps.py --raw <a whole card, or its image>
    python -I tools/sdproof/find-stamps.py --test

Reads only. Every 512-byte step of every file (a card's files start on a
sector) is looked up among the sectors the test writes (rp_today::cardproof):
each names its area and place, so a file that holds none of them was not hit
by the test, with no earlier copy to compare. The two write commands lost on
the X51v on 2026-12-28 (area 265, pieces 49 and 52, that run's mark) are named apart; so is
any other sector of any pass of either run, whatever that run's mark (two
words of a sector, taken together, cancel it).

Ends 0: nothing found and every file read. 1: a stamp in a file that is not
the test's own. 2: some file could not be read or not wholly looked at.
Free space and the file tables are not looked at so.

--raw reads every sector of a card, tables and free space too (Windows: as
administrator, \\\\.\\PhysicalDriveN), and looks for the two lost commands
alone: they are not at their own place, so found anywhere they went astray.
Other stamps are only counted, for the test's removed files leave theirs in
free space. Ends 0: every sector read and neither is there now (one written
over since can't be seen); 1: found, the
sectors named; 2: not all of it could be read.

Put the card's lock on
first: a PC may write to a card by itself when it is put in.
"""

import os
import sys
import tempfile

M = 0xFFFFFFFF
SECTOR = 512
AREAS = [*range(32), *range(256, 288)]
SECTORS = 8192  # an area: 4 MB
LOST = (265, (49, 52))
MARK = 985882597  # the second run's, from the test's own 12 MB file
OWN = ("rp-group-a.tmp", "rp-group-b.tmp", "rp-group-r.tmp")


def word(area, at):
    x = ((area << 20 | (at // 4) & 0xFFFFF) * 0x9E3779B1) & M
    return x ^ x >> 15


def sector(run, area, at):
    return b"".join(((word(area, at + i) ^ run) & M).to_bytes(4, "little") for i in range(0, SECTOR, 4))


def table():
    """What a sector's first two words give together: its area and place."""
    t = {}
    for a in AREAS:
        for s in range(SECTORS):
            at = s * SECTOR
            t.setdefault(word(a, at) ^ word(a, at + 4), []).append((a, at))
    return t


def stamp(t, b):
    """The (area, place, run's mark) a sector, or a file's last part of one,
    holds."""
    if len(b) < 16:
        return None
    w0 = int.from_bytes(b[:4], "little")
    for a, at in t.get(w0 ^ int.from_bytes(b[4:8], "little"), ()):
        mark = w0 ^ word(a, at)
        if b[: len(b) // 4 * 4] == sector(mark, a, at)[: len(b) // 4 * 4]:
            return a, at, mark
    return None


def is_lost(a, at, mark):
    """One of the two lost commands' sectors, of the run that lost them."""
    return mark == MARK and a == LOST[0] and at // 65536 in LOST[1]


def look(t, path):
    """The stamps in a file, how many bytes were read, and whether its end
    was too short to tell."""
    hits, n = [], 0
    size = os.path.getsize(path)
    with open(path, "rb") as f:
        while b := f.read(1 << 20):
            for o in range(0, len(b), SECTOR):
                if s := stamp(t, b[o : o + SECTOR]):
                    hits.append((n + o, *s))
            n += len(b)
    if n != size:
        raise OSError(f"{n} bytes read of {size}")
    return hits, n, 0 < size % SECTOR < 16


def files(paths, bad):
    for p in paths:
        if os.path.isdir(p):
            for d, _, names in os.walk(p, onerror=lambda e: bad.append(str(e))):
                yield from (os.path.join(d, n) for n in names)
        else:
            yield p


def main(paths, say=print):
    t, bad, hit, own, short = table(), [], [], [], []
    n = all_bytes = 0
    for p in files(paths, bad):
        try:
            hits, size, tail = look(t, p)
        except OSError as e:
            bad.append(f"{p}: {e}")
            continue
        n, all_bytes = n + 1, all_bytes + size
        if tail:
            short.append(p)
        if hits:
            (own if os.path.basename(p).lower() in OWN else hit).append(p)
            for at, a, place, mark in hits[:4]:
                lost = is_lost(a, place, mark)
                say(f"{p}: byte {at} holds area {a}, place {place}, mark {mark:#x}{', A LOST WRITE' if lost else ''}")
            say(f"{p}: {len(hits)} sectors of the test's")
    for b in bad:
        say(f"NOT READ {b}")
    for p in short:
        say(f"its last few bytes are too few to tell: {p}")
    say(f"{n} files, {all_bytes} bytes looked at; {len(hit)} hit, {len(own)} of the test's own, "
        f"{len(bad)} not read, {len(short)} with an end too short to tell")
    return 1 if hit else 2 if bad or not n else 0


def raw(path, say=print):
    t, lost, marks, other, bad, at = table(), [], {}, 0, 0, 0
    with open(path, "rb", buffering=0) as f:
        size = f.seek(0, 2)
        if not size and os.name == "nt":  # a drive doesn't say
            size = None
        while size is None or at < size:
            f.seek(at)
            try:
                b = f.read(1 << 20)
            except OSError as e:
                say(f"NOT READ: 1 MB from sector {at // SECTOR}: {e}")
                bad += 1
                if size is None and bad > 8:
                    break
                at += 1 << 20
                continue
            if not b:
                break
            for o in range(0, len(b), SECTOR):
                if s := stamp(t, b[o : o + SECTOR]):
                    if is_lost(*s):
                        lost.append((at + o) // SECTOR)
                        if len(lost) <= 8:
                            say(f"sector {lost[-1]} holds a lost write: area {s[0]}, place {s[1]}")
                    else:
                        other += 1
                        if s[0] == LOST[0] and s[1] // 65536 in LOST[1]:
                            marks[s[2]] = marks.get(s[2], 0) + 1
            at += len(b)
    say(f"{at} bytes looked at (compare with the card's size); {len(lost)} sectors of the lost "
        f"writes, {other} others of the test's, {bad} pieces not read")
    for m, n in marks.items():
        say(f"of the others, {n} are the same place in another run, mark {m:#x}: not the lost ones")
    if not lost:
        say("the lost writes are not on the card now, in what was read; one that went astray and was "
            "written over since can't be seen")
    return 1 if lost else 2 if bad or not at else 0


def test():
    run = MARK
    lost = [sector(run, 265, p * 65536 + s * SECTOR) for p in (49, 52) for s in (0, 127)]
    plain = bytes((i * 7 + i // 512) & 0xFF for i in range(5 * SECTOR))
    with tempfile.TemporaryDirectory() as d:
        def ends(name, data):
            said = []
            with open(os.path.join(d, name), "wb") as f:
                f.write(data)
            return main([os.path.join(d, name)], said.append), "\n".join(said)

        for s in lost:
            for k in (0, 2, 4):
                got, said = ends("a.bin", plain[: k * SECTOR] + s + plain[(k + 1) * SECTOR :])
                assert got == 1 and "A LOST WRITE" in said and f"byte {k * SECTOR} " in said, said
        # sizes that are no multiple of a sector: the hit whole, or cut off
        assert ends("b.bin", plain[:SECTOR] + lost[1] + b"tail")[0] == 1
        assert ends("c.bin", plain + lost[2][:101])[0] == 1
        assert "too short to tell" in ends("d.bin", plain + lost[2][:9])[1]
        # another pass, another run's mark
        got, said = ends("e.bin", plain + sector(0x1234567, 5, 77 * SECTOR))
        assert got == 1 and "area 5" in said and "LOST" not in said, said
        # none: ordinary bytes, zeros, all ones, an empty file, one byte off
        for data in (plain, plain[:-3], bytes(4096), b"\xff" * 4096, b"", b"\0" + lost[0] + plain):
            got, said = ends("f.bin", data)
            assert got == 0, said
        assert ends(OWN[2], lost[0])[0] == 0
        for name in os.listdir(d):
            os.remove(os.path.join(d, name))
        got, said = ends("g.bin", sector(77, 265, 49 * 65536) + plain)
        assert got == 1 and "LOST" not in said and "mark 0x4d" in said, said
        card = os.path.join(d, "card.img")
        for extra, want in ((b"", 0), (lost[3], 1)):
            with open(card, "wb") as f:
                f.write(plain * 999 + sector(run, 264, 49 * 65536) + extra + plain)
            said = []
            assert raw(card, said.append) == want, said
            assert "1 others" in "\n".join(said) and ("not on the card now" in said[-1]) == (not want), said
        with open(card, "wb") as f:
            f.write(plain + sector(77, 265, 49 * 65536) + plain)
        said = []
        assert raw(card, said.append) == 0 and "another run, mark 0x4d" in "\n".join(said), said
        os.remove(card)
        os.remove(os.path.join(d, "g.bin"))
        assert main([os.path.join(d, "gone.bin")], lambda _: None) == 2
        assert main([d], lambda _: None) == 2, "an empty card is no pass"
    print("find-stamps: every made file told right")


if __name__ == "__main__":
    if sys.argv[1:] == ["--test"]:
        test()
    elif sys.argv[1:2] == ["--raw"] and len(sys.argv) == 3:
        sys.exit(raw(sys.argv[2]))
    elif sys.argv[1:]:
        sys.exit(main(sys.argv[1:]))
    else:
        sys.exit(__doc__)
