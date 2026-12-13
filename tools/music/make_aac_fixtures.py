"""rp-aac's test streams and FFmpeg's decode of each (R758).

Our own tones, encoded by the installed FFmpeg's AAC encoder into ADTS,
and decoded by its AAC decoder into 16-bit PCM: the independent decoder
kernel/aac/src/tests.rs proves ours against, sample for sample. Each
stream is short (a quarter to a third of a second) and made to call on a
tool: M/S, intensity stereo, noise substitution, short windows and TNS,
every sample rate's band layout.

Usage: python -I tools/music/make_aac_fixtures.py
"""

import subprocess
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
OUT = ROOT / "kernel" / "aac" / "data"
FFMPEG = Path.home() / "AppData/Local/Microsoft/WinGet/Packages/Gyan.FFmpeg_Microsoft.Winget.Source_8wekyb3d8bbwe/ffmpeg-8.1.1-full_build/bin/ffmpeg.exe"

# name, lavfi source, rate, channels, bitrate, extra encoder options
STREAMS = [
    # two tones a fifth apart, the right a little behind: M/S's case
    ("stereo44", "sine=f=440:d=0.3,aformat=channel_layouts=mono[a];sine=f=660:d=0.3[b];[a][b]amerge=inputs=2", 44100, 2, "128k", ["-aac_pns", "0"]),
    # one noise in both channels at different levels, at a low rate: the
    # high bands by intensity stereo
    ("intensity44", "anoisesrc=d=0.3:c=pink:seed=3,asplit[a][b];[b]volume=0.5[c];[a][c]amerge=inputs=2", 44100, 2, "48k", ["-aac_pns", "0", "-aac_is", "1"]),
    # noise at a low rate: noise substitution
    ("noise44", "anoisesrc=d=0.3:c=white:seed=5:a=0.3", 44100, 1, "32k", ["-aac_pns", "1"]),
    # one noise twice, a little apart, at a low rate: noise in a pair,
    # M/S on noise bands (the right's noise the left's)
    ("pairnoise44", "anoisesrc=d=0.3:c=white:seed=7:a=0.3,asplit[a][b];[b]volume=0.9[c];[a][c]amerge=inputs=2", 44100, 2, "40k", ["-aac_pns", "1", "-aac_is", "0"]),
    # clicks on a low tone: short windows and TNS
    ("transient48", "sine=f=110:d=0.3,volume=0.3[t];aevalsrc=exprs='if(lt(mod(t\\,0.1)\\,0.002)\\,0.8*sin(2*PI*3000*t)\\,0)':d=0.3[c];[t][c]amix=inputs=2:normalize=0", 48000, 1, "96k", ["-aac_pns", "0"]),
]
for rate in (8000, 16000, 22050, 32000, 64000, 96000):
    STREAMS.append((f"rate{rate // 1000}", f"sine=f={rate // 20}:d=0.15", rate, 1, "48k", ["-aac_pns", "0"]))


def main():
    OUT.mkdir(parents=True, exist_ok=True)
    for name, src, rate, ch, br, extra in STREAMS:
        aac = OUT / f"{name}.aac"
        pcm = OUT / f"{name}.pcm"
        graph = src if "[" in src else src
        args = [str(FFMPEG), "-hide_banner", "-loglevel", "error", "-y"]
        if "[" in src:
            args += ["-filter_complex", f"{graph},aresample={rate}[out]", "-map", "[out]"]
        else:
            args += ["-f", "lavfi", "-i", f"{src},aresample={rate}"]
        args += ["-ar", str(rate), "-ac", str(ch), "-c:a", "aac", "-b:a", br, *extra, "-f", "adts", str(aac)]
        subprocess.run(args, check=True)
        subprocess.run(
            [str(FFMPEG), "-hide_banner", "-loglevel", "error", "-y", "-i", str(aac), "-f", "s16le", "-ac", str(ch), str(pcm)],
            check=True,
        )
        print(f"{name}: {aac.stat().st_size} B stream, {pcm.stat().st_size} B PCM")
    # MP4: the stereo stream as iTunes lays it out (moov first) and as
    # FFmpeg does by default (moov after mdat), with a cover in the tags,
    # the same samples as the ADTS file
    # an 8 x 8 PNG for the first one's cover (iTunes' `covr`)
    cover = OUT / "cover8.png"
    subprocess.run(
        [str(FFMPEG), "-hide_banner", "-loglevel", "error", "-y", "-f", "lavfi", "-i", "color=c=0x3060c0:s=8x8:d=1",
         "-frames:v", "1", str(cover)],
        check=True,
    )
    for name, flags in (("stereo44-fast", ["-movflags", "+faststart"]), ("stereo44-late", [])):
        m4a = OUT / f"{name}.m4a"
        pic = ["-i", str(cover), "-map", "0:a", "-map", "1:v", "-c:v", "copy", "-disposition:v", "attached_pic"] if name.endswith("fast") else []
        subprocess.run(
            [str(FFMPEG), "-hide_banner", "-loglevel", "error", "-y", "-i", str(OUT / "stereo44.aac"), *pic,
             "-c:a", "copy", "-metadata", "title=Tone", "-metadata", "artist=RetroPane", "-metadata", "album=Tests",
             "-metadata", "track=3/9", *flags, str(m4a)],
            check=True,
        )
        print(f"{name}: {m4a.stat().st_size} B")
    # a longer song encoded straight to MP4 (its edit list names the
    # encoder's priming, so FFmpeg's decode is the gapless one), moov
    # last: the player's batches of sizes and chunks, and its trim
    cover.unlink()
    long = OUT / "long16.m4a"
    subprocess.run(
        [str(FFMPEG), "-hide_banner", "-loglevel", "error", "-y", "-f", "lavfi", "-i",
         "sine=f=500:d=6,volume=0.5", "-ar", "16000", "-ac", "1", "-c:a", "aac", "-b:a", "24k",
         "-aac_pns", "0", str(long)],
        check=True,
    )
    subprocess.run(
        [str(FFMPEG), "-hide_banner", "-loglevel", "error", "-y", "-i", str(long), "-f", "s16le", "-ac", "1",
         str(OUT / "long16.pcm")],
        check=True,
    )
    print(f"long16: {long.stat().st_size} B, {(OUT / 'long16.pcm').stat().st_size} B PCM")


if __name__ == "__main__":
    main()
