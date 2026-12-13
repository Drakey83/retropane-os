"""WMA songs made playable on the X51v (R719): each WMA turned into FLAC.

Windows' own Media Foundation decodes the WMA (`mfdecode.ps1`, part of
Windows, nothing downloaded: every WMA kind Windows plays, Standard, Pro,
Lossless and Voice, by Microsoft's own decoder). FFmpeg packs that sound
losslessly as FLAC, with the WMA's title, artist, album, track, year and
genre and its cover. The FLAC is then decoded again and held to Windows'
decode sample for sample, so the song on the card is exactly what Windows
Media Player plays.

Why FLAC (rule 0): the old plan was MP3 at the WMA's bitrate, a second
lossy generation on top of the first. FLAC adds no loss, and of the
formats the player decodes it costs the PXA270 least (no transform, a
short predictor), so battery is spent on nothing but playing. It is
about four times the WMA's size; the card's free space is checked first.

    python -I tools/music/wma_to_flac.py <folder or file> [out folder]

Each `x.wma` becomes `x.flac` in the out folder (default: beside it), the
album folders kept. A FLAC already there that matches is left alone.
Prints one line a song, by its file's place in the list, never its name
(the owner's songs stay on his PC and card).
"""

import json
import os
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
FFMPEG_DIR = Path.home() / (
    "AppData/Local/Microsoft/WinGet/Packages/"
    "Gyan.FFmpeg_Microsoft.Winget.Source_8wekyb3d8bbwe/ffmpeg-8.1.1-full_build/bin"
)


def tool(name):
    found = shutil.which(name)
    if found:
        return found
    p = FFMPEG_DIR / f"{name}.exe"
    if p.exists():
        return str(p)
    sys.exit(f"{name} not found (FFmpeg packs the FLAC; Windows decodes the WMA)")


FFMPEG, FFPROBE = tool("ffmpeg"), tool("ffprobe")


def run(*args):
    return subprocess.run(args, check=True, capture_output=True)


def probe(path):
    out = run(FFPROBE, "-v", "error", "-show_streams", "-show_format", "-of", "json", str(path)).stdout
    info = json.loads(out)
    streams = info["streams"]
    audio = next(s for s in streams if s["codec_type"] == "audio")
    cover = any(
        s["codec_type"] == "video"
        and s.get("disposition", {}).get("attached_pic")
        and s["codec_name"] in ("mjpeg", "png")
        for s in streams
    )
    return audio, cover, tags(info.get("format", {}).get("tags", {}))


def tags(asf):
    """The fields a player reads, by FLAC's names, from the WMA's: FFmpeg
    names some of ASF's itself (title, artist, album, genre), the rest
    keep their WM/ names. WMA's private ones (levels, SDK versions) are
    left behind."""
    t = {k.lower(): v for k, v in asf.items()}

    def first(*keys):
        return next((t[k] for k in keys if t.get(k)), None)

    track = first("track", "wm/tracknumber")
    if track is None and t.get("wm/track", "").isdigit():
        track = str(int(t["wm/track"]) + 1)  # WM/Track counts from 0
    out = {
        "title": first("title"),
        "artist": first("artist", "author"),
        "album_artist": first("album_artist", "wm/albumartist"),
        "album": first("album", "wm/albumtitle"),
        "genre": first("genre", "wm/genre"),
        "date": first("date", "wm/year"),
        "track": track,
        "disc": first("disc", "wm/partofset"),
        "composer": first("composer", "wm/composer"),
    }
    return {k: v for k, v in out.items() if v}


def mf_decode(src, f32):
    """Windows' decode: raw 32-bit float, interleaved; (rate, channels)."""
    out = run(
        "powershell", "-NoProfile", "-ExecutionPolicy", "Bypass", "-File",
        str(ROOT / "tools/music/mfdecode.ps1"), str(src), str(f32),
    ).stdout.decode().split()
    return int(out[out.index("rate") + 1]), int(out[out.index("channels") + 1])


def bits(audio):
    # WMA Standard and Voice are 16-bit by nature; Pro and Lossless say so
    raw = audio.get("bits_per_raw_sample")
    return 24 if raw and raw.isdigit() and int(raw) > 16 else 16


def pcm(path_args, depth):
    """Raw interleaved samples at the FLAC's depth, by FFmpeg's one
    conversion (float to integer rounds, past full scale clips)."""
    fmt = "s16le" if depth == 16 else "s32le"
    return run(FFMPEG, "-v", "error", *path_args, "-f", fmt, "-").stdout


def convert(src, dst, tmp):
    audio, cover, meta = probe(src)
    depth = bits(audio)
    f32 = tmp / "song.f32"
    rate, ch = mf_decode(src, f32)
    raw_in = ["-f", "f32le", "-ar", str(rate), "-ac", str(ch), "-i", str(f32)]
    sample_fmt = "s16" if depth == 16 else "s32"
    maps = ["-map", "0:a"] + (["-map", "1:v:0", "-c:v", "copy", "-disposition:v:0", "attached_pic"] if cover else [])
    part = tmp / "song.flac"
    run(
        FFMPEG, "-v", "error", "-y", *raw_in, "-i", str(src), *maps,
        "-map_metadata", "-1", *[a for k, v in meta.items() for a in ("-metadata", f"{k}={v}")],
        "-c:a", "flac", "-compression_level", "8",
        "-sample_fmt", sample_fmt, *(["-bits_per_raw_sample", "24"] if depth == 24 else []),
        str(part),
    )
    # held to Windows' decode, sample for sample
    want = pcm(raw_in, depth)
    got = pcm(["-i", str(part)], depth)
    if got != want:
        sys.exit(f"the FLAC differs from Windows' decode ({len(got)} vs {len(want)} bytes)")
    dst.parent.mkdir(parents=True, exist_ok=True)
    shutil.copyfile(part, dst)
    return rate, ch, depth, cover, part.stat().st_size


def main():
    if len(sys.argv) < 2:
        sys.exit(__doc__)
    src = Path(sys.argv[1])
    out = Path(sys.argv[2]) if len(sys.argv) > 2 else None
    base = src if src.is_dir() else src.parent
    songs = sorted(p for p in (src.rglob("*") if src.is_dir() else [src]) if p.suffix.lower() == ".wma")
    if not songs:
        print("no WMA found")
        return
    need = 4 * sum(p.stat().st_size for p in songs)
    free = shutil.disk_usage(out or base).free if (out or base).exists() else None
    if free is not None and need > free:
        sys.exit(f"about {need >> 20} MB of FLAC needs room; {free >> 20} MB free")
    done = 0
    with tempfile.TemporaryDirectory() as t:
        tmp = Path(t)
        for i, song in enumerate(songs, 1):
            dst = (out / song.relative_to(base) if out else song).with_suffix(".flac")
            if dst.exists() and dst.stat().st_mtime >= song.stat().st_mtime:
                print(f"song {i} of {len(songs)}: FLAC already there")
                continue
            rate, ch, depth, cover, size = convert(song, dst, tmp)
            done += 1
            print(
                f"song {i} of {len(songs)}: {rate} Hz, {ch} ch, {depth}-bit FLAC "
                f"({size // 1024} KB{', cover' if cover else ''}), Windows' decode exact"
            )
    print(f"{done} converted, {len(songs) - done} already there")
    if os.name == "nt" and out and str(out)[:2].upper() == "I:":
        print("on the X51v's card in drive mode: run Write-VolumeCache I before `xtask drive ro`")


if __name__ == "__main__":
    main()
