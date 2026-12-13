"""rp-opus' test streams and libopus' decode of each (R758).

Our own tones, encoded by the installed FFmpeg's libopus into Ogg, and
decoded by libopus itself (FFmpeg's `-c:a libopus` decoder) into 16-bit PCM
at 48 kHz: the independent decoder kernel/opus/src/tests.rs proves ours
against. Each is short and made to call on a part of the codec: every CELT
frame size (2.5 to 20 ms; "lowdelay" keeps libopus to CELT), mono and
stereo, high and low rates (low ones bring intensity and dual stereo, the
narrow bands), clicks for transients (short blocks, tf changes, anti-
collapse), and "audio" at low rates, where libopus picks SILK and hybrid.

Usage: python -I tools/music/make_opus_fixtures.py
"""

import struct
import subprocess
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
OUT = ROOT / "kernel" / "opus" / "data"
FFMPEG = Path.home() / "AppData/Local/Microsoft/WinGet/Packages/Gyan.FFmpeg_Microsoft.Winget.Source_8wekyb3d8bbwe/ffmpeg-8.1.1-full_build/bin/ffmpeg.exe"

TONES = "sine=f=440:d=0.6,aformat=channel_layouts=mono[a];sine=f=660:d=0.6[b];[a][b]amerge=inputs=2"
CLICKS = (
    "sine=f=110:d=0.6,volume=0.3[t];aevalsrc=exprs='if(lt(mod(t\\,0.1)\\,0.002)\\,0.8*sin(2*PI*3000*t)\\,0)':d=0.6[c];"
    "[t][c]amix=inputs=2:normalize=0"
)
NOISE = "anoisesrc=d=0.6:c=pink:seed=3:a=0.4,asplit[a][b];[b]volume=0.6[c];[a][c]amerge=inputs=2"
MUSIC = (
    "aevalsrc=exprs='0.4*sin(2*PI*(200+300*t)*t)|0.4*sin(2*PI*(330+200*t)*t)':s=48000:d=0.6[c];"
    "anoisesrc=d=0.6:c=pink:seed=7:a=0.08:r=48000,aformat=channel_layouts=stereo[n];"
    "[c][n]amix=inputs=2:normalize=0"
)

SWITCH = (
    "sine=f=220:d=1.2,volume=0.5,aformat=channel_layouts=stereo[a];"
    "anoisesrc=d=1.2:c=white:seed=9:a=0.5,aformat=channel_layouts=stereo[b];"
    "[a][b]concat=n=2:v=0:a=1,asplit[x][y];[x][y]amix=inputs=2:normalize=0"
)

# name, filter graph, channels, application, bitrate, frame ms[, cutoff]
STREAMS = [
    ("celt20-music-128k", MUSIC, 2, "lowdelay", "128k", "20"),
    ("celt20-noise-48k", NOISE, 2, "lowdelay", "48k", "20"),
    ("celt20-tones-24k", TONES, 2, "lowdelay", "24k", "20"),
    ("celt10-clicks-mono", CLICKS, 1, "lowdelay", "48k", "10"),
    ("celt5-tones", TONES, 2, "lowdelay", "96k", "5"),
    ("celt2.5-noise-mono", NOISE, 1, "lowdelay", "64k", "2.5"),
    ("audio-music-96k", MUSIC, 2, "audio", "96k", "20"),
    ("audio-music-32k", MUSIC, 2, "audio", "32k", "20"),
    ("voip-tones-mono-12k", TONES, 1, "voip", "12k", "20"),
    ("audio-clicks-60ms", CLICKS, 1, "audio", "24k", "60"),
    # SILK's other shapes: stereo (mid-side), 40 and 60 ms (two and three
    # frames a packet), 10 ms, narrow and medium band
    ("silk-wb-stereo-24k", MUSIC, 2, "voip", "24k", "20", "8000"),
    ("silk-wb-stereo-60ms", MUSIC, 2, "voip", "20k", "60", "8000"),
    ("silk-mb-40ms", TONES, 1, "voip", "10k", "40", "6000"),
    ("voip-noise-nb-60ms", NOISE, 1, "voip", "6k", "60"),
    ("voip-tones-wb-40ms", TONES, 1, "voip", "9k", "40"),
    ("voip-music-stereo-10ms", MUSIC, 2, "voip", "24k", "10"),
    # a song whose sound changes under a rate on the modes' borders, so
    # libopus moves between them (its redundant frames at the switches)
    ("audio-switch-28k", SWITCH, 2, "audio", "28k", "20"),
]

# Switches with no redundant frame (RFC 6716 4.5.2): libopus' encoder
# bridges its own mode changes with redundant CELT frames, so a stream that
# switches bare is made here by splicing two encodes of one song packet by
# packet: SILK (or hybrid) then CELT every `every` packets. libopus' decode
# of the splice holds its concealment's bridge at each seam.
VOICE = (
    "aevalsrc=exprs='0.3*sin(2*PI*(200+150*t)*t)+0.1*sin(2*PI*1200*t)|"
    "0.25*sin(2*PI*(260+100*t)*t)+0.08*sin(2*PI*2500*t)':s=48000:d=0.8"
)
# name, channels, the first encode's application, rate and cutoff, the
# second's rate (lowdelay: CELT), packets between switches
SPLICES = [
    ("switch-silk-celt-mono", 1, "voip", "14k", "8000", "48k", 4),
    ("switch-silk-celt-stereo", 2, "voip", "20k", "8000", "64k", 4),
    ("switch-hybrid-celt", 2, "audio", "24k", None, "64k", 4),
    ("switch-hybrid-celt-mono", 1, "audio", "16k", None, "48k", 3),
]


def _crc_table():
    t = []
    for i in range(256):
        r = i << 24
        for _ in range(8):
            r = ((r << 1) ^ 0x04C11DB7) if r & 0x80000000 else (r << 1)
        t.append(r & 0xFFFFFFFF)
    return t


CRC = _crc_table()


def ogg_crc(b):
    c = 0
    for x in b:
        c = ((c << 8) & 0xFFFFFFFF) ^ CRC[((c >> 24) ^ x) & 0xFF]
    return c


def ogg_packets(data):
    out, cur, at = [], b"", 0
    while at < len(data):
        assert data[at:at + 4] == b"OggS"
        n = data[at + 26]
        body = at + 27 + n
        for lace in data[at + 27:at + 27 + n]:
            cur += data[body:body + lace]
            body += lace
            if lace < 255:
                out.append(cur)
                cur = b""
        at = body
    return out


def ogg_page(serial, seq, granule, flags, packet):
    lace = b"\xff" * (len(packet) // 255) + bytes([len(packet) % 255])
    head = b"OggS" + bytes([0, flags]) + struct.pack("<qII", granule, serial, seq) + b"\0\0\0\0"
    head += bytes([len(lace)]) + lace
    c = ogg_crc(head + packet)
    return head[:22] + struct.pack("<I", c) + head[26:] + packet


def samples(p):
    cfg = p[0] >> 3
    if cfg < 12:
        per = [480, 960, 1920, 2880][cfg & 3]
    elif cfg < 16:
        per = [480, 960][cfg & 1]
    else:
        per = [120, 240, 480, 960][cfg & 3]
    c = p[0] & 3
    return per * (1 if c == 0 else 2 if c in (1, 2) else p[1] & 0x3F)


def ffmpeg(*args):
    subprocess.run([str(FFMPEG), "-hide_banner", "-loglevel", "error", "-y", *args], check=True)


def splice(name, ch, app, rate, cutoff, celt_rate, every, tmp):
    a, b = tmp / "a.opus", tmp / "b.opus"
    pin = ["-cutoff", cutoff] if cutoff else []
    ffmpeg("-f", "lavfi", "-i", VOICE, "-ac", str(ch), "-c:a", "libopus", "-application", app,
           "-b:a", rate, "-frame_duration", "20", *pin, str(a))
    ffmpeg("-f", "lavfi", "-i", VOICE, "-ac", str(ch), "-c:a", "libopus", "-application", "lowdelay",
           "-b:a", celt_rate, "-frame_duration", "20", str(b))
    pa, pb = ogg_packets(a.read_bytes()), ogg_packets(b.read_bytes())
    data = ogg_page(0x5250, 0, 0, 2, pa[0]) + ogg_page(0x5250, 1, 0, 0, pa[1])
    n = min(len(pa), len(pb)) - 2
    g = 0
    for i in range(n):
        p = (pa if (i // every) % 2 == 0 else pb)[i + 2]
        g += samples(p)
        data += ogg_page(0x5250, i + 2, g, 4 if i == n - 1 else 0, p)
    opus, pcm = OUT / f"{name}.opus", OUT / f"{name}.pcm"
    opus.write_bytes(data)
    ffmpeg("-c:a", "libopus", "-i", str(opus), "-f", "s16le", "-ac", str(ch), str(pcm))
    print(f"{name}: {opus.stat().st_size} B stream, {pcm.stat().st_size} B PCM")


def main():
    OUT.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory() as tmp:
        for row in SPLICES:
            splice(*row, Path(tmp))
    for name, graph, ch, app, rate, ms, *cutoff in STREAMS:
        # a cutoff (Hz) pins libopus' bandwidth: 6000 medium, 8000 wide
        pin = ["-cutoff", cutoff[0]] if cutoff else []
        opus = OUT / f"{name}.opus"
        pcm = OUT / f"{name}.pcm"
        subprocess.run(
            [str(FFMPEG), "-hide_banner", "-loglevel", "error", "-y", "-filter_complex",
             f"{graph},aresample=48000[out]", "-map", "[out]", "-ac", str(ch),
             "-c:a", "libopus", "-application", app, "-b:a", rate, "-frame_duration", ms, *pin,
             "-metadata", "title=Tone", "-metadata", "artist=RetroPane",
             "-metadata", "album=Tests", "-metadata", "tracknumber=4", str(opus)],
            check=True,
        )
        subprocess.run(
            [str(FFMPEG), "-hide_banner", "-loglevel", "error", "-y", "-c:a", "libopus", "-i", str(opus),
             "-f", "s16le", "-ar", "48000", "-ac", str(ch), str(pcm)],
            check=True,
        )
        print(f"{name}: {opus.stat().st_size} B stream, {pcm.stat().st_size} B PCM")
    # a long one for the player (longer than its 64 KB window: its length
    # read from the last page, seeks): a rising chirp over quiet noise, no
    # PCM kept
    long = OUT / "long48.opus"
    subprocess.run(
        [str(FFMPEG), "-hide_banner", "-loglevel", "error", "-y", "-filter_complex",
         "aevalsrc=exprs='0.5*sin(2*PI*(200+40*t)*t)|0.5*sin(2*PI*(300+40*t)*t)':s=48000:d=8[c];"
         "anoisesrc=d=8:c=pink:seed=5:a=0.05:r=48000,aformat=channel_layouts=stereo[n];"
         "[c][n]amix=inputs=2:normalize=0[out]",
         "-map", "[out]", "-c:a", "libopus", "-application", "lowdelay", "-b:a", "96k", str(long)],
        check=True,
    )
    print(f"long48: {long.stat().st_size} B stream")


if __name__ == "__main__":
    main()
