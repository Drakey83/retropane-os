"""rp-vorbis' test streams and FFmpeg's decode of each (R758).

Our own tones, encoded by the installed FFmpeg's libvorbis into Ogg, and
decoded by FFmpeg's own Vorbis decoder into 16-bit PCM: the independent
decoder kernel/vorbis/src/tests.rs proves ours against. Each is short and
made to call on a part of the codec: stereo coupling, both block sizes
(clicks force short blocks), low and high quality (their codebooks and
residue types), mono, a low rate's block sizes.

Usage: python -I tools/music/make_vorbis_fixtures.py
"""

import subprocess
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
OUT = ROOT / "kernel" / "vorbis" / "data"
FFMPEG = Path.home() / "AppData/Local/Microsoft/WinGet/Packages/Gyan.FFmpeg_Microsoft.Winget.Source_8wekyb3d8bbwe/ffmpeg-8.1.1-full_build/bin/ffmpeg.exe"

TONES = "sine=f=440:d=0.6,aformat=channel_layouts=mono[a];sine=f=660:d=0.6[b];[a][b]amerge=inputs=2"
CLICKS = (
    "sine=f=110:d=0.6,volume=0.3[t];aevalsrc=exprs='if(lt(mod(t\\,0.1)\\,0.002)\\,0.8*sin(2*PI*3000*t)\\,0)':d=0.6[c];"
    "[t][c]amix=inputs=2:normalize=0"
)
NOISE = "anoisesrc=d=0.6:c=pink:seed=3:a=0.4,asplit[a][b];[b]volume=0.6[c];[a][c]amerge=inputs=2"

# name, filter graph, rate, channels, quality
STREAMS = [
    ("stereo-q3", TONES, 44100, 2, "3"),
    ("stereo-q9", TONES, 44100, 2, "9"),
    ("noise-q0", NOISE, 44100, 2, "0"),
    ("noise-q6", NOISE, 48000, 2, "6"),
    ("clicks-mono", CLICKS, 44100, 1, "4"),
    ("low-mono", "sine=f=300:d=0.6", 11025, 1, "2"),
]


def main():
    OUT.mkdir(parents=True, exist_ok=True)
    for name, graph, rate, ch, q in STREAMS:
        ogg = OUT / f"{name}.ogg"
        pcm = OUT / f"{name}.pcm"
        subprocess.run(
            [str(FFMPEG), "-hide_banner", "-loglevel", "error", "-y", "-filter_complex",
             f"{graph},aresample={rate}[out]", "-map", "[out]", "-ar", str(rate), "-ac", str(ch),
             "-c:a", "libvorbis", "-q:a", q, "-metadata", "title=Tone", "-metadata", "artist=RetroPane",
             "-metadata", "album=Tests", "-metadata", "tracknumber=4", str(ogg)],
            check=True,
        )
        subprocess.run(
            [str(FFMPEG), "-hide_banner", "-loglevel", "error", "-y", "-c:a", "vorbis", "-i", str(ogg),
             "-f", "s16le", "-ac", str(ch), str(pcm)],
            check=True,
        )
        print(f"{name}: {ogg.stat().st_size} B stream, {pcm.stat().st_size} B PCM")
    # a long one for the player (longer than its 64 KB window: its length
    # read from the last page, seeks): a rising chirp over quiet noise (the
    # noise makes it big enough), no PCM kept
    long = OUT / "long44.ogg"
    subprocess.run(
        [str(FFMPEG), "-hide_banner", "-loglevel", "error", "-y", "-filter_complex",
         "aevalsrc=exprs='0.5*sin(2*PI*(200+40*t)*t)|0.5*sin(2*PI*(300+40*t)*t)':s=44100:d=8[c];"
         "anoisesrc=d=8:c=pink:seed=5:a=0.05:r=44100,aformat=channel_layouts=stereo[n];"
         "[c][n]amix=inputs=2:normalize=0[out]",
         "-map", "[out]", "-c:a", "libvorbis", "-q:a", "3", str(long)],
        check=True,
    )
    print(f"long44: {long.stat().st_size} B stream")


if __name__ == "__main__":
    main()
