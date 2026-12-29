"""Puts wmv_encode's pictures into an .avi, for the kinds FFmpeg's reader of
its own container doesn't take (WMV1, WMV2):

    python tools/video/rcv_avi.py <in.rcv> <WMV1|WMV2> <out.avi>
"""

import struct
import sys


def chunk(name, data):
    return name + struct.pack("<I", len(data)) + data + b"\0" * (len(data) & 1)


def main():
    rcv, kind = open(sys.argv[1], "rb").read(), sys.argv[2].encode()
    own = b"" if kind == b"WMV1" else rcv[8:12]
    h, w = struct.unpack("<II", rcv[12:20])
    at, pictures = 36, []
    while at + 8 <= len(rcv):
        size, _ = struct.unpack("<II", rcv[at:at + 8])
        n = size & 0xFFFFFF
        pictures.append((size >> 31, rcv[at + 8:at + 8 + n]))
        at += 8 + n
    most = max(len(p) for _, p in pictures)
    form = struct.pack("<IiiHH4sIiiII", 40 + len(own), w, h, 1, 24, kind, w * h * 3, 0, 0, 0, 0) + own
    head = struct.pack("<4s4sIHHIIIIIIIIHHHH", b"vids", kind, 0, 0, 0, 0, 1, 30, 0, len(pictures), most, 0xFFFFFFFF, 0, 0, 0, w, h)
    main_head = struct.pack("<14I", 33333, 0, 0, 0x10, len(pictures), 0, 1, most, w, h, 0, 0, 0, 0)
    lists = chunk(b"LIST", b"hdrl" + chunk(b"avih", main_head) + chunk(b"LIST", b"strl" + chunk(b"strh", head) + chunk(b"strf", form)))
    movi, index = b"movi", b""
    for key, p in pictures:
        index += struct.pack("<4sIII", b"00dc", 0x10 if key else 0, len(movi), len(p))
        movi += chunk(b"00dc", p)
    data = b"AVI " + lists + chunk(b"LIST", movi) + chunk(b"idx1", index)
    open(sys.argv[3], "wb").write(chunk(b"RIFF", data))


if __name__ == "__main__":
    main()
