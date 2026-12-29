# images/

Device images built on the services: each service's bring-up steps on the
real X51v (`audio-s1`, `audio-s2`; Bluetooth's `btpower`, `btstart`,
`bthid`, `bta2dp`, `bthfp`; Wi-Fi's `wifistart`, `wifinet`), the driver
host (`display-host`) and the power measurements (`power`). Loaded with
`cargo xtask load <name>`, each with its own size budget. They sat in
`services/` among the services themselves until 2026-12-14 (R787).

They are the top layer: an image may use any crate, and no crate depends
on an image. Bare-metal images that need only the HAL and drivers (the
loader, the kernel, the hardware tests) stay in `boot/`.

| Crate | What | Decision |
|---|---|---|
| `display-host` | The display and input driver host | ADR-0016 D5 |
| `audio-s1` (`rp-audio-s1`) | The audio service's S1 test image (a guided device run) | ADR-0032 S1 |
| `audio-s2` (`rp-audio-s2`) | The audio service's S2 test image: the mixer, a guided device run | ADR-0032 S2 |
| `drivertest` (`rp-drivertest`) | The touch and button test Windows Mobile runs too, a program put in Calculator's place for one run | ADR-0033, R1151 |
| `film` (`rp-film`) | Films played whole, unattended: the decoder, the video plane, the sound as the clock | ADR-0042 |
| `mved` (`rp-mved`) | The 2700G's video decoder, step by step: registers, blocks, whole frames, whole films | ADR-0025 |
