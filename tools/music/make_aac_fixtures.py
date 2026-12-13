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

# HE-AAC (C120): Windows' own encoder (Media Foundation's, the one FFmpeg
# wraps as aac_mf) writes SBR at every bitrate it takes; FFmpeg's decoder
# is the reference. ADTS carries SBR implicitly (an LC header at the core's
# rate), so these prove the implicit path too. Each made to call on a part
# of SBR: tones and their harmonics (the patches, the limiter), noise (the
# noise floors, inverse filtering), a sweep (envelopes that move), clicks
# (transient grids), low bitrates (coupled stereo, coarse envelopes). The
# encoder writes HE-AAC in stereo only (mono comes out LC at every rate
# and bitrate), so a single channel's SBR has no fixture (quality audit).
HE = [
    ("he44", "sine=f=440:d=0.5,aformat=channel_layouts=mono[a];anoisesrc=d=0.5:c=pink:seed=3:a=0.2[b];[a][b]amerge=inputs=2", 44100, 2, "48k"),
    ("he44lo", "anoisesrc=d=0.5:c=pink:seed=9:a=0.3,asplit[a][b];[b]volume=0.7[c];[a][c]amerge=inputs=2", 44100, 2, "24k"),
    ("he48", "aevalsrc=exprs='0.25*sin(2*PI*(200+3000*t)*t)+0.05*sin(2*PI*6000*t)|0.2*sin(2*PI*1500*t)+0.08*sin(2*PI*4500*t)':d=0.5", 48000, 2, "32k"),
    # LC from the same encoder (it writes LC from 96 kb/s): its long-window
    # TNS with two filters, which FFmpeg's encoder never writes
    ("mf44", "sine=f=440:d=0.5,aformat=channel_layouts=mono[a];anoisesrc=d=0.5:c=pink:seed=3:a=0.2[b];[a][b]amerge=inputs=2", 44100, 2, "96k"),
    # bursts of noise over two quiet tones, each channel its own beat, at a
    # low bitrate: grids with a transient envelope inside the frame (the
    # pointer's envelopes, no smoothing, the sinusoid alone)
    ("he44tr", "aevalsrc=exprs='0.02*sin(2*PI*700*t)+0.6*(random(0)-0.5)*exp(-60*mod(t+0.013\\,0.137))*gt(t\\,0.1)|0.02*sin(2*PI*900*t)+0.6*(random(1)-0.5)*exp(-60*mod(t+0.05\\,0.111))*gt(t\\,0.1)':s=44100:d=0.6", 44100, 2, "32k"),
    ("he48click", "sine=f=220:d=0.5,volume=0.2[t];aevalsrc=exprs='if(lt(mod(t\\,0.125)\\,0.003)\\,0.7*sin(2*PI*5000*t)\\,0)':d=0.5[c];[t][c]amix=inputs=2:normalize=0,asplit[l][r];[r]volume=0.6[r2];[l][r2]amerge=inputs=2", 48000, 2, "48k"),
]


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
    for name, src, rate, ch, br in HE:
        aac = OUT / f"{name}.aac"
        pcm = OUT / f"{name}.pcm"
        args = [str(FFMPEG), "-hide_banner", "-loglevel", "error", "-y"]
        if "[" in src:
            args += ["-filter_complex", f"{src},aresample={rate}[out]", "-map", "[out]"]
        else:
            args += ["-f", "lavfi", "-i", f"{src},aresample={rate}"]
        args += ["-ar", str(rate), "-ac", str(ch), "-c:a", "aac_mf", "-b:a", br, "-f", "adts", str(aac)]
        subprocess.run(args, check=True)
        subprocess.run(
            [str(FFMPEG), "-hide_banner", "-loglevel", "error", "-y", "-i", str(aac), "-f", "s16le", "-ac", str(ch), str(pcm)],
            check=True,
        )
        print(f"{name}: {aac.stat().st_size} B stream, {pcm.stat().st_size} B PCM")
    # the first encoded again straight into MP4: the encoder writes its
    # config with the explicit signal (object type 5, the core's rate, the
    # output rate, then LC), where a copy from ADTS would keep the implicit
    # LC config; the encoder is deterministic, so its packets are the ADTS
    # file's frames
    he_m4a = OUT / "he44.m4a"
    name, src, rate, ch, br = HE[0]
    subprocess.run(
        [str(FFMPEG), "-hide_banner", "-loglevel", "error", "-y", "-filter_complex", f"{src},aresample={rate}[out]",
         "-map", "[out]", "-ar", str(rate), "-ac", str(ch), "-c:a", "aac_mf", "-b:a", br, str(he_m4a)],
        check=True,
    )
    print(f"he44.m4a: {he_m4a.stat().st_size} B")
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
