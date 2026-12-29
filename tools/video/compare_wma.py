"""Holds our Windows Media Audio decoder against FFmpeg's and Windows' own,
sample by sample:

    cargo build --release -p rp-wma --examples
    python tools/video/compare_wma.py [folder] [streams]     default target/sound 60

FFmpeg's encoder writes one kind of WMA only: whole blocks, no joined
packets, no old curves. So besides its songs this writes streams of its own,
random but valid, with everything the format has: each version, rate, block
size, noise band, joined packet, sum and difference, both kinds of curve.

Windows is the judge where it and FFmpeg differ (found with this, 2026-12-25):
  - an old curve sent for a short block spans that block; FFmpeg takes only
    the first part of a whole frame's (songs at 16 kHz and below);
  - WMA 1 without noise has the curve's fourth value at line 3, where the
    lines start; FFmpeg puts its first there.
Files by its own encoder are held to its own decoder, but for the noise,
whose random values are each decoder's.
"""

import random
import re
import struct
import subprocess
import sys
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

import numpy as np

TOOL = Path("target/release/examples/wma.exe")
SWEEP = ("aevalsrc='0.6*sin(2*PI*(60*t+1400*t*t))+0.1*random(0)-0.05|"
         "0.5*sin(2*PI*(9000*t-1000*t*t))+0.1*random(1)-0.05':s={r}:d=4")
SONGS = [(v, r, c, k) for v in ("wmav1", "wmav2") for r, c, k in
         [(44100, 2, 128), (44100, 2, 192), (44100, 2, 64), (44100, 1, 48), (48000, 2, 160), (32000, 2, 64),
          (32000, 1, 32), (22050, 2, 32), (22050, 1, 32), (16000, 1, 24), (11025, 1, 24), (8000, 1, 24)]]

RUST = Path("lib/wma/src/tables.rs").read_text(encoding="utf-8")


def table(name):
    return [int(x) for x in re.findall(r"-?\d+", re.search(name + r": \[\w+; \d+\] = \[(.*?)\];", RUST, re.S)[1])]


def book(leaves):
    """Each symbol's code as text."""
    out, code = {}, 0
    for leaf in leaves:
        n = leaf % 32
        out[leaf // 32] = format(code >> 32 - n, f"0{n}b")
        code += 1 << 32 - n
    return out


LEAVES, AT, RUNS, RUNS_AT = table("BOOKS"), table("BOOK_AT"), table("RUNS"), table("RUNS_AT")
BOOKS = [book(LEAVES[AT[k]:AT[k + 1]]) for k in range(6)]
GAINS, STEPS = book(table("GAINS")), book(table("STEPS"))
FIXED = {r: table(f"BANDS_{r}") for r in (22050, 32000, 44100)}
CRITICAL = table("CRITICAL")


def runs(k):
    out = {}
    s, level = 2, 1
    for n in RUNS[RUNS_AT[k]:RUNS_AT[k + 1]]:
        for run in range(n):
            out[s] = run
            s += 1
        level += 1
    while s < len(BOOKS[k]):
        out[s] = 0
        s += 1
    return out


PASSED = [runs(k) for k in range(6)]


class Stream:
    """A random stream: the format's own arithmetic, from FFmpeg's `wma.c`."""

    def __init__(self, seed):
        r = self.r = random.Random(seed)
        self.second = r.random() < 0.7
        self.rate = r.choice([8000, 11025, 12000, 16000, 22050, 24000, 32000, 44100, 48000])
        self.channels = r.choice([1, 2])
        low = self.rate <= 16000
        self.speed = int(self.rate * self.channels * r.choice([0.3, 0.45, 0.58, 0.68, 0.9, 1.5, 3]) / 8)
        self.curves = r.random() < 0.35
        self.joined = r.random() < 0.6
        self.changing = self.second and r.random() < 0.6
        self.bits = 9 if low else 10 if self.rate <= 22050 or (self.rate <= 32000 and not self.second) else 11
        f = self.frame = 1 << self.bits
        self.flags = (not self.curves) | self.joined << 1 | self.changing << 2 | (more := r.randrange(4)) << 3
        self.sizes = 1
        if self.changing:
            self.sizes = min(more + 1 + 2 * (self.speed * 8 // self.channels >= 32000), self.bits - 7) + 1
            if self.flags == 0xD:
                self.flags |= 16
                self.sizes = min(4 + 2 * (self.speed * 8 // self.channels >= 32000), self.bits - 7) + 1
        one = np.float32(np.float32(self.speed * 8) / np.float32(self.channels * self.rate))
        pair = np.float32(float(one) * 1.6) if self.channels == 2 else one
        self.place = int(float(one) * f / 8 + 0.5).bit_length() - 1 + 5
        rate = self.rate
        if self.second:
            rate = next(k for k in (44100, 22050, 16000, 11025, 8000) if rate >= k)
        one, pair = float(one), float(pair)
        above = {44100: None if pair >= 0.61 else 0.4,
                 22050: None if pair >= 1.16 else 0.7 if pair >= 0.72 else 0.6,
                 16000: 0.5 if one > 0.5 else 0.3, 11025: 0.7,
                 8000: 0.5 if one <= 0.625 else None if one > 0.75 else 0.65,
                 }.get(rate, 0.75 if one >= 0.8 else 0.6 if one >= 0.6 else 0.5)
        self.noisy = above is not None
        self.book = 4 if self.rate < 32000 or pair >= 1.16 else 2 if pair >= 0.72 else 0
        self.shape = [self.bands(f >> k, k, above or 1) for k in range(self.sizes)]
        self.first = True
        self.size = [0, 0, 0]
        self.known = [False, False]
        self.block = max(16, self.speed * f // self.rate) + 40

    def bands(self, n, k, above):
        if self.second and self.rate >= 22050 and n <= 512:
            t = next(FIXED[q] for q in (44100, 32000, 22050) if self.rate >= q)
            row = [128, 256, 512].index(n) * 25
            b = [x for x in t[row:row + 25] if x]
        else:
            b, last = [], 0
            for f in CRITICAL:
                to = ((n * 2 * f + 2 * self.rate) // (4 * self.rate) * 4 if self.second
                      else (n * 2 * f + self.rate // 2) // self.rate)
                to = min(to, n)
                if to > last or not self.second:
                    b.append(to - last)
                if to == n:
                    break
                last = to
        end = (self.frame - self.frame * 9 // 100) >> k
        start = int(n * 2 * (self.rate * 0.5 * above) / self.rate + 0.5)
        high, at = [], 0
        for w in b:
            lo, at = max(at, start), at + w
            if min(at, end) > lo:
                high.append(min(at, end) - lo)
        return b, high, end

    def split(self, at, n):
        k = self.bits - n.bit_length() + 1
        if k + 1 < self.sizes and self.r.random() < 0.45:
            return self.split(at, n // 2) + self.split(at + n // 2, n // 2)
        return [k]

    def lines(self, k, count, wide):
        r, out, at = self.r, "", 0
        leaves = list(BOOKS[k])
        weights = [2.0 ** -len(BOOKS[k][s]) for s in leaves]
        draws = r.choices(leaves, weights, k=count)
        stop = r.choice([1.0, 0.7, 0.2])
        for s in draws:
            if at >= count:
                return out
            if s == 1 or at > stop * count:
                break
            if s == 0 or r.random() < 0.01:
                far = min(r.randrange(6), count - at - 1)
                out += BOOKS[k][0] + format(r.randrange(1 << 5), f"0{wide}b") + format(far, f"0{self.bits}b")
                at += far + 1
            else:
                if at + PASSED[k][s] >= count:
                    break
                out += BOOKS[k][s]
                at += PASSED[k][s] + 1
            out += r.choice("01")
        return out if at >= count else out + BOOKS[k][1]

    def one_block(self, at, anew):
        r, out = self.r, ""
        size = self.size[0]
        if self.sizes > 1:
            n = (self.sizes - 1).bit_length()
            for v in ([self.size[1], size] if anew else []) + [self.size[2]]:
                out += format(v, f"0{n}b")
        sums = self.channels == 2 and r.random() < 0.6
        out += str(int(sums)) if self.channels == 2 else ""
        coded = [r.random() < 0.9 for _ in range(self.channels)]
        out += "".join(str(int(c)) for c in coded)
        if not any(coded):
            return out
        bands, high, end = self.shape[size]
        if size and not all(k or not c for k, c in zip(self.known, coded)):
            fresh = True
        else:
            fresh = size == 0 or r.random() < 0.5
        gain = r.choice([r.randrange(20, 50), r.randrange(45, 75), 130]) if r.random() < 0.05 else r.randrange(42, 66)
        v = gain - 1
        while v >= 127:
            out += "1" * 7
            v -= 127
        out += format(v, "07b")
        wide = 13 if gain < 15 else 12 if gain < 32 else 11 if gain < 40 else 10 if gain < 45 else 9
        # (Windows leaves out the very last line WMA 1 may send)
        counts = [end - (0 if self.second else 3 if self.noisy else 4)] * 2
        loud = [[False] * len(high)] * 2
        if self.noisy:
            for c in range(self.channels):
                if coded[c]:
                    loud[c] = [r.random() < 0.6 for _ in high]
                    out += "".join(str(int(x)) for x in loud[c])
                    counts[c] -= sum(n for n, x in zip(high, loud[c]) if x)
            for c in range(self.channels):
                last = None
                for x in loud[c] if coded[c] else []:
                    if x and last is None:
                        last = min(max(gain - r.randrange(8), 0), 100)
                        out += format(last + 19, "07b")
                    elif x:
                        step = r.randrange(-5, 6)
                        out += GAINS[step + 18]
        if size:
            out += str(int(fresh))
        if fresh:
            for c in range(self.channels):
                if not coded[c]:
                    continue
                self.known[c] = True
                if self.curves:
                    out += "".join(format(r.randrange(1 << n), f"0{n}b") for n in [3] + [4] * 7 + [3, 3])
                    continue
                step = 36
                for k, _ in enumerate(bands):
                    if k == 0 and not self.second:
                        step = r.randrange(20, 32) + 10
                        out += format(step - 10, "05b")
                        continue
                    to = min(max(step + r.randrange(-9, 10), -20), 80)
                    out += STEPS[to - step + 60]
                    step = to
        for c in range(self.channels):
            if coded[c]:
                out += self.lines(self.book + (c == 1 and sums), counts[c], wide)
            if not self.second and self.channels == 2:
                out += "0" * (-(self.phase + len(out)) % 8)
        return out

    def one_frame(self, anew, phase):
        self.phase, out = phase, ""
        plan = self.next_plan
        self.next_plan = self.split(0, self.frame) if self.changing else [0]
        for k, size in enumerate(plan):
            after = plan[k + 1] if k + 1 < len(plan) else self.next_plan[0]
            self.size = [size, self.size[0], after]
            self.phase = phase + len(out)
            out += self.one_block(k, anew and k == 0)
        return out

    def write(self, path, seconds):
        self.next_plan = self.split(0, self.frame) if self.changing else [0]
        packets = []
        if not self.joined:
            anew = True
            frames = []
            for _ in range(int(seconds * self.rate / self.frame)):
                frames.append(self.one_frame(anew, 0))
                anew = False
            self.block = max(len(f) for f in frames) // 8 + 1
            packets = [f.ljust(self.block * 8, "0") for f in frames]
        else:
            self.place = max(self.place, 5)
            head = 8 + self.place
            room, held = 0, ""
            total = int(seconds * self.rate / self.frame)
            made = 0
            self.block = int(self.block * self.r.choice([1.3, 2.7, 5]))
            while made < total:
                space = self.block * 8 - head
                start, body = len(held), held
                ended = 1 if held else 0
                if start > min(space, (1 << self.place) - 1):
                    return False
                anew = True
                while len(body) <= space:
                    # (a packet the frames fill to the bit counts otherwise)
                    phase = head + len(body)
                    f = self.one_frame(anew, phase)
                    anew = False
                    made += 1
                    body += f
                    if len(body) <= space:
                        ended += 1
                # (nor does FFmpeg follow one that ends no frame)
                if len(body) == space or not 1 <= ended <= 14:
                    return False
                packets.append(format(len(packets) % 16, "04b") + format(ended + (not held), "04b")
                               + format(start, f"0{self.place}b") + body[:space])
                held = body[space:]
        data = b"".join(int(p, 2).to_bytes(self.block, "big") for p in packets)
        setup = struct.pack("<HHH", 0, 0, self.flags) if self.second else struct.pack("<HH", 0, self.flags)
        fmt = struct.pack("<HHIIHHH", 0x161 if self.second else 0x160, self.channels, self.rate, self.speed,
                          self.block, 16, len(setup)) + setup
        body = b"WAVEfmt " + struct.pack("<I", len(fmt)) + fmt + b"data" + struct.pack("<I", len(data)) + data
        path.write_bytes(b"RIFF" + struct.pack("<I", len(body)) + body)
        return True

    def __str__(self):
        return (f"WMA {1 + self.second}, {self.rate} Hz x {self.channels}, {self.speed * 8 / 1000:.0f} kbit/s, "
                f"{self.sizes} sizes{', joined' * self.joined}{', old curves' * self.curves}{', noise' * self.noisy}")


def ours(file):
    raw = file.with_suffix(".raw")
    said = subprocess.run([TOOL, file, raw], capture_output=True, text=True)
    return np.fromfile(raw, np.int16).astype(np.float64) if not said.returncode else None, said.stderr.strip()[-300:]


def verdict(name, said, a, full):
    b, full = np.clip(full, -32768, 32767), np.abs(full)
    d = a - b
    rms, most, peak = np.sqrt((d * d).mean()), np.abs(d).max(), full.max()
    # Rounding to 16 bits alone is 0.289; sound far past full scale costs its share.
    ok = bool(rms < 0.32 + peak * 2e-6 and most < 1.6 + peak * 5e-5)
    note = "" if ok else f" (first at {int(np.argmax(np.abs(d) > 2))} of {len(d)})"
    return ok, (f"{name}: {'ok' if ok else 'WRONG'}: {said}, peak {peak:.0f}, "
                f"off by {rms:.3f} of a step RMS and {most:.2f} at most{note}")


def held(name, file):
    a, said = ours(file)
    if a is None:
        return False, f"{name}: WRONG: {said}"
    theirs = subprocess.run(["ffmpeg", "-v", "error", "-flags2", "+skip_manual", "-i", file, "-f", "f32le", "-"],
                            capture_output=True)
    b = np.frombuffer(theirs.stdout, np.float32).astype(np.float64) * 32768
    # FFmpeg gives the half frame after the last one too; ours has no use for it.
    if not len(a) or not 0 <= len(b) - len(a) <= 4096:
        return False, f"{name}: WRONG: {len(a)} samples, FFmpeg {len(b)}; {said}; {theirs.stderr[-200:]}"
    return verdict(name, said, a, b[:len(a)])


def windows(name, song, file, frame):
    """`song` by Windows, `file` the same packets as WAV by ours."""
    a, said = ours(file)
    raw = file.with_suffix(".f32")
    did = subprocess.run(["powershell", "-NoProfile", "-File", "tools/music/mfdecode.ps1", song, raw],
                         capture_output=True, text=True)
    if did.returncode or a is None:
        return False, f"{name}: WRONG: {said}; Windows: {did.stderr.strip()[:200]}"
    b = np.fromfile(raw, np.float32).astype(np.float64) * 32768
    channels = int(did.stdout.split()[3])
    # It leaves the first frame or two out.
    cut = min((frame * channels * k for k in range(5)),
              key=lambda c: np.abs(a[c:][:len(b)][:60000] - b[:len(a) - c][:60000]).mean())
    n = min(len(a) - cut, len(b))
    return verdict(f"{name}, against Windows", said, a[cut:cut + n], b[:n])


# Windows' own kinds with no noise in them: rate, channels, kbit/s, a frame.
WINDOWS = [(44100, 2, 320, 2048), (44100, 2, 192, 2048), (44100, 2, 128, 2048), (44100, 2, 96, 2048),
           (44100, 1, 48, 2048), (32000, 2, 48, 2048), (22050, 2, 32, 1024), (8000, 1, 8, 512)]


def windows_songs(folder):
    clicks = ("aevalsrc='0.45*sin(2*PI*(60*t+700*t*t))+0.5*random(0)*lt(mod(t,0.31),0.004)|0.4*sin(2*PI*(9000*t-600*t*t))"
              "+0.5*random(1)*lt(mod(t+0.1,0.23),0.004)+0.02*random(2)':s=44100:d=6")
    subprocess.run(["ffmpeg", "-y", "-v", "error", "-f", "lavfi", "-i", clicks, folder / "in.wav"], check=True)
    subprocess.run(["powershell", "-NoProfile", "-File", "tools/music/mfencode_wma.ps1", folder / "in.wav", folder,
                    *(f"{r}:{c}:{k}" for r, c, k, _ in WINDOWS)], check=True, capture_output=True)


def windows_song(folder, made, rate, channels, kbps, frame):
    made.result()
    song = folder / f"win-{rate}-{channels}-{kbps}.wma"
    subprocess.run(["ffmpeg", "-y", "-v", "error", "-i", song, "-c", "copy", song.with_suffix(".wav")], check=True)
    return windows(song.stem, song, song.with_suffix(".wav"), frame)


def song(folder, version, rate, channels, kbps):
    file = folder / f"{version}-{rate}-{channels}-{kbps}.wav"
    subprocess.run(["ffmpeg", "-y", "-v", "error", "-f", "lavfi", "-i", SWEEP.format(r=rate), "-c:a", version,
                    "-ac", str(channels), "-b:a", f"{kbps}k", file], check=True)
    return held(file.stem, file)


def stream(folder, seed):
    file = folder / f"stream{seed}.wav"
    s = Stream(seed)
    if not s.write(file, 1.5):
        return None, ""
    name = f"stream {seed} ({s})"
    if s.curves and s.sizes > 1:
        return None, ""
    if not s.second and not s.noisy:
        # (or, of these made-up ones, takes none that are joined, and clips a pair its own way)
        if s.joined or s.channels == 2:
            return None, ""
        song = file.with_suffix(".wma")
        subprocess.run(["ffmpeg", "-y", "-v", "error", "-i", file, "-c", "copy", song], check=True)
        return windows(name, song, file, s.frame)
    return held(name, file)


def main():
    folder = Path(sys.argv[1] if len(sys.argv) > 1 else "target/sound")
    count = int(sys.argv[2]) if len(sys.argv) > 2 else 60
    folder.mkdir(parents=True, exist_ok=True)
    with ThreadPoolExecutor(4) as pool:
        made = pool.submit(windows_songs, folder)
        songs = [pool.submit(windows_song, folder, made, *s) for s in WINDOWS]
        songs += [pool.submit(song, folder, *s) for s in SONGS]
        streams = [pool.submit(stream, folder, k) for k in range(count)]
        did = [f.result() for f in songs + streams]
    for ok, line in did:
        if ok is False or line.startswith(("wma", "win")) or "against" in line:
            print(line)
    bad = sum(ok is False for ok, _ in did)
    print(f"{sum(ok is True for ok, _ in did)} ok, {bad} wrong, {sum(ok is None for ok, _ in did)} not written or not judged")
    return bad


if __name__ == "__main__":
    sys.exit(main())
