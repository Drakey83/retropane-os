"""clip-mute.wmv's pictures one after another, as rp-wmdec feeds them to Dell's
decoder by hand (R1330, docs/drivers/video.toml), and the same pictures
decoded here to check the against.

    python -I tools/wmbench/make-frames.py target/wmbench/clip-mute.wmv
    python -I tools/wmbench/make-frames.py --check rp-wmdec.yuv clip-mute.wmv

Writes rp-wmdec.frm beside the film: "RPFR", width, height, the codec's name,
pictures, the header's length and 8 bytes of it, then each picture as its
length + 4, whether it stands alone, a 4 (where the picture begins: the
decoder's own way of being told) and its bytes, padded to 4.
"""
import json, os, struct, subprocess, sys

SHOWN = 300  # the picture rp-wmdec keeps


def run(*a):
    return subprocess.run(a, check=True, stdout=subprocess.PIPE).stdout


def main(film):
    s = json.loads(run("ffprobe", "-v", "error", "-show_streams", "-show_data", "-of", "json", film))["streams"][0]
    # "00000000: 4ff9 1a01 00   O...." : the hex of each row
    head = b"".join(bytes.fromhex(row.split(":", 1)[1].split("  ")[0]) for row in s["extradata"].strip().splitlines())
    p = json.loads(run("ffprobe", "-v", "error", "-select_streams", "v:0", "-show_entries", "packet=size,flags", "-of", "json", film))
    raw = run("ffmpeg", "-v", "error", "-i", film, "-map", "0:v:0", "-c", "copy", "-f", "data", "-")
    p = p["packets"]
    assert sum(int(k["size"]) for k in p) == len(raw), "the pictures don't add up"
    assert len(head) <= 8
    out = [b"RPFR", struct.pack("<2I4s2I", s["width"], s["height"], s["codec_tag_string"].encode(), len(p), len(head)), head.ljust(8, b"\0")]
    at = 0
    for k in p:
        n = int(k["size"])
        out.append(struct.pack("<3I", n + 4, int(k["flags"].startswith("K")), 4))
        out.append(raw[at : at + n].ljust((n + 3) & ~3, b"\0"))
        at += n
    to = os.path.join(os.path.dirname(film), "rp-wmdec.frm")
    with open(to, "wb") as f:
        f.write(b"".join(out))
    print(f"{to}: {len(p)} pictures, {sum(map(len, out))} bytes, header {head.hex()}")


def check(yuv, film):
    """His picture against ours: the same but for rounding, or not."""
    his = open(yuv, "rb").read()
    one = 320 * 240 * 3 // 2
    all_ = run("ffmpeg", "-v", "error", "-i", film, "-fps_mode", "passthrough", "-pix_fmt", "yuv420p", "-f", "rawvideo", "-")
    y = 320 * 240
    best = min((sum(abs(a - b) for a, b in zip(his[:y], all_[k * one : k * one + y])) / y, k) for k in range(SHOWN - 3, SHOWN + 4))
    print(f"his picture {SHOWN} is nearest ours {best[1]}: {best[0]:.2f} of 255 apart on average")


if __name__ == "__main__":
    check(*sys.argv[2:4]) if sys.argv[1] == "--check" else main(sys.argv[1])
