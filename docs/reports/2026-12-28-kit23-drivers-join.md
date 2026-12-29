# Kit 23: the drivers' branch joined (2026-12-28)

`claude/drivers-beat-dell-2d87df` at 29f000c67 (137 commits) into
`claude/kit-23-join` at b85a4a445. Twelve files clashed, in 20 places. Each
was settled from both sides and what they started from.

| File | How it was settled |
|---|---|
| `drivers/pxa-mmc/src/lib.rs` | The drivers' line: the same fall-back to the FIFO, counted too |
| `drivers/pxa-udc/src/usb.rs` | Both: the running OS with its cards stays 0002; the USB speed test's build moves to 0003, or two things would share a number |
| `drivers/sdcard/src/lib.rs` (3) | The drivers' lines, which hold the kit's retry and add the card's own answer: a refused block is sent again |
| `images/drivertest/src/tests.rs` | Both: the kit's `motion` in the drivers' context |
| `shell/core/src/standby.rs` | Both functions |
| `shell/core/src/tests.rs` (3) | The kit's lines: they also check what the key did |
| `shell/today/Cargo.toml` | The kit's `rp-graphics`; `rp-hal-pxa27x` stood there twice |
| `shell/today/src/lib.rs` | Both modules |
| `shell/today/src/main.rs`, the swap file | Both conditions: no swap file on the SD card, and never on a visiting card |
| `shell/today/src/main.rs`, SD by DMA (2) | The kit's switch `SD_WRITES_BY_DMA`, off, and the drivers' test never by it either |
| `shell/today/src/main.rs`, the clock | Both: the seconds and the counter's mark, and the walk's fixed minute |
| `docs/adr/0013`, `docs/hw/2700g.md`, `docs/reminders.md` | Both, each row once; the scaler's start stood there twice in the same words |

## Off until the X51v has shown it

| What | Its switch |
|---|---|
| SD writes by DMA | `SD_WRITES_BY_DMA` in `shell/today/src/main.rs`, false |
| The notification light | `RP_TODAY_LIGHT` |
| The serial port to the dock connector | `RP_TODAY_DOCK_PORT` |
| The SD slot's power off | `RP_TODAY_SD_POWER` |
| The infrared part off | `RP_TODAY_IR_OFF` |
| The 2700G's bus at our timing | `RP_TODAY_CS3_FAST` |
| The CF card at its own timing | `RP_TODAY_CF_FAST` |
| The lower voltage, and 104 MHz | `RP_LOW_VOLTS`, `RP_LOW_VOLTS_104` |
| The Bluetooth radio's sleep | `RP_BT_SLEEP` |
| Wi-Fi's new join and goodbye, and the dozing change | no switch at 29f000c67: the drivers' next commit brings them |

`a_start_writes_kit_21s_words` and `the_default_build_writes_kit_21s_words`
hold the CF socket's and the 2700G bus's default words.

On with no switch: a backlight found dark at the start is lit (996540c62; one
found lit, as after Windows Mobile, is set as before), the headphones' volume
and mute in the sound chip (1cbf342eb, 9f79a453f), every SD write asking the
card whether it took it (66422fe90), the clock taking off its crystal's error
(84202e2af). No charger write was found, by a search of the difference.

The loader's code changes with this join; no kit holds a loader, so the
X51v's stays as it is.

## Checks

On this join, on the PC only:

- `rp-today`'s type check for the X51v: no errors; three warnings of unused
  code, each there before the join.
- The PC tests of the 34 crates it touches most: 2,646 passed, 0 failed, 16
  skipped.
- `cargo fmt --check`: clean.
- `cargo xtask drivers`: **fails**, on the drivers' branch too: the backlight's
  `dimmest` and `steps` were worked out from the log and stand in no line of
  it. Mended there, not here.

Not run on it: the link (`cross`), `stacks`, any emulator check, the full ci.
Nothing here has run on the X51v as a kit.
