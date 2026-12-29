# lib/

Libraries the kernel, the services, the shell and the apps share: no
hardware, no unsafe, no allocation, each with host tests. They lived under
`kernel/` until 2026-12-14 (R787: they aren't the kernel; what stayed there
is the kernel's own: memory, the scheduler, IPC, FAT, the PE loader, power,
Game Mode).

- `mp3/`, `aac/`, `alac/`, `flac/`, `opus/`, `vorbis/`: the music player's
  decoders, fixed point for the XScale (docs/design/music-rule0.md).
- `mdct/`: their inverse MDCT, any power of two from 64 to 8192.
- `mjpeg/`: Motion JPEG's parser, cameras' films: the same macroblocks out
  as `mpeg4/`'s, range and color sampling done to the coefficients
  (ADR-0042 B9).
- `mpeg2/`: MPEG-1 and MPEG-2 video's parser: the same macroblocks out as
  `mpeg4/`'s (ADR-0042 amendment A). Nothing on the device uses it yet.
- `mpeg4/`: MPEG-4 Part 2 video's parser: a stream in, macroblocks out in
  the 2700G decoder's own coefficient words (ADR-0025).
- `mkv/`, `flv/`: Matroska, WebM and Flash Video files, read in place: which
  frame lies where, and when it is due (ADR-0042). Nothing on the device
  uses them yet.
- `inflate/`: Deflate and zlib, bounded (assets packed on the PC).
- `lz4/`: LZ4 blocks: the memory manager's page compression (ADR-0005
  rules 4 and 6) and the card's packs.
- `crypto/`: SHA, HKDF, AES, ChaCha20-Poly1305, X25519, ECDSA, RSA, the
  DRBG and WPA's keys, each checked against published vectors and OpenSSL
  (ADR-0029).
