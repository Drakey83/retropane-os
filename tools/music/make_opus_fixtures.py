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

import subprocess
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


def main():
    OUT.mkdir(parents=True, exist_ok=True)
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
