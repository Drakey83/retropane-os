"""Ogg songs with covers for the card's tag reader (R760).

No encoder at hand writes an Ogg cover (FFmpeg's Ogg muxer refuses a
picture stream), so this rebuilds two of our fixtures' comment packets with
`METADATA_BLOCK_PICTURE` comments (FLAC's picture block in base64, as
Vorbis' and Opus' players write and read them): a back cover first, the
front cover after, each a real JPEG made by FFmpeg. The comment packet is
paged small (4,080-byte bodies) so its text runs over many pages, every page's
CRC made again, the audio pages kept as they were (renumbered). FFmpeg's
own Ogg reader then takes the front cover out, which must equal the JPEG
put in: the file proved by an independent reader.

Usage: python -I tools/music/make_ogg_cover_fixtures.py
"""

import base64
import struct
import subprocess
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
FFMPEG = Path.home() / "AppData/Local/Microsoft/WinGet/Packages/Gyan.FFmpeg_Microsoft.Winget.Source_8wekyb3d8bbwe/ffmpeg-8.1.1-full_build/bin/ffmpeg.exe"

# source, output, header packets before the audio
SONGS = [
    (ROOT / "kernel/vorbis/data/stereo-q3.ogg", ROOT / "kernel/vorbis/data/cover.ogg", 3),
    (ROOT / "kernel/opus/data/celt20-tones-24k.opus", ROOT / "kernel/opus/data/cover.opus", 2),
]


def crc(data):
    c = 0
    for b in data:
        c ^= b << 24
        for _ in range(8):
            c = ((c << 1) ^ 0x04C11DB7) & 0xFFFFFFFF if c & 0x80000000 else (c << 1) & 0xFFFFFFFF
    return c


def pages(b):
    i = 0
    while i < len(b):
        assert b[i:i + 4] == b"OggS"
        n = b[i + 26]
        lace = b[i + 27:i + 27 + n]
        body = sum(lace)
        yield b[i:i + 27 + n + body]
        i += 27 + n + body


def page(flags, granule, serial, seq, lace, body):
    h = b"OggS" + bytes([0, flags]) + struct.pack("<qIII", granule, serial, seq, 0) + bytes([len(lace)]) + bytes(lace)
    p = bytearray(h + body)
    p[22:26] = struct.pack("<I", crc(p))
    return bytes(p)


def paged(packet, serial, seq, max_body=16 * 255):
    """A header packet on pages of its own, 16 whole segments of body each."""
    out = []
    at = 0
    first = True
    while True:
        chunk = packet[at:at + max_body]
        at += len(chunk)
        last = at >= len(packet)
        lace = [255] * (len(chunk) // 255)
        if last:
            lace.append(len(chunk) % 255)
        out.append(page(0 if first else 1, 0 if last else -1, serial, seq, lace, chunk))
        seq += 1
        first = False
        if last:
            return out, seq


def picture_block(ptype, jpeg, desc):
    mime = b"image/jpeg"
    return (struct.pack(">II", ptype, len(mime)) + mime + struct.pack(">I", len(desc)) + desc
            + struct.pack(">IIII", 300, 300, 24, 0) + struct.pack(">I", len(jpeg)) + jpeg)


def jpeg(tmp, src, name):
    out = Path(tmp) / f"{name}.jpg"
    subprocess.run([str(FFMPEG), "-hide_banner", "-loglevel", "error", "-y", "-f", "lavfi", "-i",
                    f"{src}=s=160x160:d=1", "-frames:v", "1", "-q:v", "5", str(out)], check=True)
    return out.read_bytes()


def main():
    with tempfile.TemporaryDirectory() as tmp:
        back = jpeg(tmp, "smptebars", "back")
        front = jpeg(tmp, "testsrc", "front")
        for src, dst, heads in SONGS:
            data = src.read_bytes()
            pgs = list(pages(data))
            serial = struct.unpack("<I", pgs[0][14:18])[0]
            # the header packets, and where the audio's pages start
            packets, cur, k = [], b"", 0
            while len(packets) < heads:
                p = pgs[k]
                n = p[26]
                lace = p[27:27 + n]
                at = 27 + n
                for l in lace:
                    cur += p[at:at + l]
                    at += l
                    if l < 255:
                        packets.append(cur)
                        cur = b""
                k += 1
            assert cur == b"" and len(packets) == heads
            # the comment packet: its words kept, two pictures added (the
            # framing bit after Vorbis' list kept last)
            c = packets[1]
            off = 8 if c.startswith(b"OpusTags") else 7
            vlen = struct.unpack("<I", c[off:off + 4])[0]
            at = off + 4 + vlen
            count = struct.unpack("<I", c[at:at + 4])[0]
            words, p = [], at + 4
            for _ in range(count):
                n = struct.unpack("<I", c[p:p + 4])[0]
                words.append(c[p + 4:p + 4 + n])
                p += 4 + n
            tail = c[p:]
            for ptype, pic, desc in [(4, back, b"back"), (3, front, b"front cover")]:
                words.append(b"METADATA_BLOCK_PICTURE=" + base64.b64encode(picture_block(ptype, pic, desc)))
            body = c[:at] + struct.pack("<I", len(words)) + b"".join(struct.pack("<I", len(w)) + w for w in words) + tail
            out = [pgs[0]]
            seq = 1
            more, seq = paged(body, serial, seq)
            out += more
            for extra in packets[2:]:
                more, seq = paged(extra, serial, seq)
                out += more
            for p in pgs[k:]:
                p = bytearray(p)
                p[18:22] = struct.pack("<I", seq)
                p[22:26] = b"\0\0\0\0"
                p[22:26] = struct.pack("<I", crc(p))
                out.append(bytes(p))
                seq += 1
            dst.write_bytes(b"".join(out))
            # FFmpeg's reader: both pictures out whole, the sound unchanged
            pics = []
            for v in range(2):
                got = Path(tmp) / f"got{v}.jpg"
                subprocess.run([str(FFMPEG), "-hide_banner", "-loglevel", "error", "-y", "-i", str(dst),
                                "-map", f"0:v:{v}", "-c", "copy", "-frames:v", "1", "-f", "image2", str(got)],
                               check=True)
                pics.append(got.read_bytes())
            pcm_new = subprocess.run([str(FFMPEG), "-hide_banner", "-loglevel", "error", "-i", str(dst),
                                      "-map", "0:a", "-f", "s16le", "-"], check=True, capture_output=True).stdout
            pcm_old = subprocess.run([str(FFMPEG), "-hide_banner", "-loglevel", "error", "-i", str(src),
                                      "-map", "0:a", "-f", "s16le", "-"], check=True, capture_output=True).stdout
            assert pcm_new == pcm_old, f"{dst.name}: the sound changed"
            assert pics == [back, front], f"{dst.name}: FFmpeg's pictures differ"
            print(f"{dst.name}: {len(out)} pages, {len(body)} B comments; FFmpeg reads back both "
                  f"pictures exact ({len(back)} and {len(front)} B), the sound unchanged")
            # the front's bytes for the test
            (dst.parent / (dst.stem + "-front.jpg")).write_bytes(front)


if __name__ == "__main__":
    main()
