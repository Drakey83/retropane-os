# services/

Networking (TCP/IP, TLS 1.3), audio, file systems (FAT32/exFAT), registry, power, graphics (GLES 1.x engine). Layer: System.

| Crate | What | Decision |
|---|---|---|
| `graphics` (`rp-graphics`) | One owner for the 2700G's 2D engine and 3D core | ADR-0030 |
| `mode` (`rp-mode`) | The mode manager's protocol (Game Mode design B, G6): exclusivity grants, the 5 s watchdog, the one way out; pure logic, tested against stand-in hosts | design B (docs/design/game-mode-b.md) |
| `audio` (`rp-audio`) | The audio service: one owner of the codec, the I2S link and the speaker amplifier (S1); the mixer, its roles, rings, rewrite-ahead, signal chain and 44.1 kHz resampler (S2) | ADR-0032 |
| `audio-x51v` (`rp-audio-x51v`) | The X51v's audio wiring for the service (codec supply and amplifier through the CPLD, pins, I2C gate, jack), shared by the audio images and later the audio host | ADR-0032 |
| `video` (`rp-video`) | Films: AVI and MP4 read as packets, read ahead in one ring, MPEG-4 pictures drawn by the 2700G's decoder (or its software twin on the PC), shown in time with the sound | ADR-0042, ADR-0025 |
| `usbhost` (`rp-usbhost`) | USB keyboards, mice, controllers and hubs: enumeration and the HID class as one state machine that never waits; off in normal images | ADR-0033 |

The services' device images (their bring-up steps) are in `images/` (R787).
