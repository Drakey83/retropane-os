# RetroPane OS

A new, open-source operating system for the **Dell Axim X51v**: a modern take
on Windows Mobile. The first release is **RetroPane 26**.

**The look we are going for** (design mock-ups, not screenshots: the shell is
still in design):

<img src="docs/design/mockups/themes-montage.jpg" width="100%" alt="Six mock-ups of the RetroPane Today screen: smoked-glass panels with a large weather forecast, a five-day row, today's calendar and quick buttons, over six different wallpapers, with VClouds' weather icons">

The weather icons are by **VClouds**, used with his permission
([credits](#credits)); the wallpapers are public-domain photographs. Wallpapers
and icon packs are swappable from the SD or CF card.

- **Native drivers for all of the hardware**, reverse-engineered where no
  documentation exists, including the Intel 2700G 3D, 2D and video blocks and
  the built-in Wi-Fi.
- **Runs Windows Mobile 5 and 6.x apps** unmodified. DoomGLES, HereticGLES,
  Cube and Quake 3 are the benchmark.
- **Modern internet:** TLS 1.3, **WPA3** (SAE with protected management
  frames) with WPA2 for older networks, IPv6, and a browser that does as much
  as possible on the device itself.
- **Secure by design:** memory-safe Rust, W^X, every parser fuzzed, signed
  updates and add-on packs, and development-only access that never ships
  ([security](docs/security.md)).
- **Faster than stock:** full 624 MHz, DMA everywhere, compressed RAM, and the
  goal of beating the original drivers.
- **Zero extra hardware:** an X51v, its stock USB cradle, the SD card already in
  it, and a PC. It boots from the SD card and overwrites nothing.

> **Status (2026-12-11): pre-alpha, not yet for everyday use.** RetroPane
> boots on the real X51v from the SD card, and a resident loader takes new
> builds over USB. The whole OS runs from the card in test kits: the Today
> screen in its Modern and Classic looks, the organiser apps, wallpapers,
> and Half-Life in Game Mode (in the low-to-mid 20s fps on the X51v so far;
> the goal is 45 on average). Shown on the device with our own drivers:
> the display and 2D/3D engine, SD and SDHC cards (32 GB tested),
> CompactFlash, USB, touch, the backlight and sound; Wi-Fi joining a
> WPA3 network (2026-12-09) and Bluetooth playing music to a headset and
> reading a PS4 controller (2026-12-10), each from its own test image.
> Wi-Fi and Bluetooth from inside the OS, and Half-Life's sound in a
> headset, pass in the emulator and are in the next device kit. The kernel
> runs processes with protected memory, demand paging, compressed RAM and
> fast message passing. See the [roadmap](docs/ROADMAP.md).

<img src="docs/img/emulator-boot-log.png" width="160" alt="RetroPane 26 boot log on the emulated X51v screen">

Everything is judged through four lenses: 🔁 **iterate** · ✨ **modernize** ·
🗄️ **legacy support** · ⚡ **better/faster**.

## LegacySync, the PC companion

LegacySync is RetroPane's program for Windows 10 and 11: the jobs
ActiveSync did for a Pocket PC, rebuilt for today. It keeps the X51v's
calendar, contacts, tasks, notes and pictures in step with the PC, streams
Spotify to the X51v's Music app, makes the X51v's screen recordings into
videos, and copies files either way. [More, with screenshots](docs/legacysync/README.md).

<img src="docs/legacysync/screenshots/x51v.png" width="70%" alt="LegacySync's X51v page: connected, synchronized, each kind of information with its status, and the song playing on the X51v">

## The look (in design)

- **A PDA, proudly.** Organiser, capture, reading and media, with two card
  slots. It doesn't pretend to be a phone.
- **An ode to Windows Mobile:** the title bar with Start at the top left, a
  real Start menu, softkeys, and the Today screen, all modernised.
- **Weather is the desktop.** A large forecast blends into the wallpaper,
  with today's calendar, tasks and quick buttons (Note, Record, Reader,
  Media, Games) below it. Time, battery and Wi-Fi are always visible.
- **Smoked glass over a wallpaper you choose:** dark, tinted glass panels
  with fine bright edges over photography, a retro and modern mix in the
  spirit of the glassy desktop art of the late 2000s (the look comes from
  VClouds' Rainmeter skins, with his permission). A few wallpapers ship
  with it, or you can use your own from either card.
- **Stylus and D-pad equally**, with the buttons doing what they did on
  Windows Mobile.
- **Fast on a 624 MHz CPU:** tinted glass with no blur, composed once and
  cached, with only the changed parts redrawn.

Details: [the design area](docs/design/README.md).

## Credits

- **Weather icons: VClouds** ([deviantart.com/vclouds](https://www.deviantart.com/vclouds)).
  RetroPane's default weather icons and the glass look of the design are his
  work, used with his permission and under his terms, kept apart from the
  code's licence ([assets/weather/vclouds](assets/weather/vclouds/README.md)).
- **Memory card icons: Juanje** (puntodepartida.com), used with his
  permission ([assets/cards](assets/cards/README.md)).
- Typeface Didact Gothic, SIL Open Font License 1.1. Wallpaper credits are in
  [the mock-up notes](docs/design/mockups/README.md).

## Documents

- [Design document](docs/DESIGN.md)
- [Roadmap](docs/ROADMAP.md)
- [Design: everything in one place](docs/design/README.md) (UI direction, apps and packs, weather)
- [Security](docs/security.md)
- [LegacySync, the PC companion](docs/legacysync/README.md)
- [Architecture decision records](docs/adr/)
- [Clean-room and reverse-engineering policy](docs/CLEANROOM.md)
- [Hardware inventory and prior work](docs/research/hardware-inventory.md)
- [Contributing](CONTRIBUTING.md)

## Building

You need [rustup](https://rustup.rs). The pinned toolchain installs itself.

```bash
cargo xtask ci      # line endings, fmt, clippy, architecture lint, unit tests, X51v cross-build
cargo xtask emu     # boot every image in the X51v emulator and check it
cargo xtask bench   # deterministic benchmarks vs the committed baseline (docs/perf.md)
cargo xtask qemu    # (optional) build the emulator locally in WSL for emulator development
cargo xtask qemu-pinned  # (optional) build the pinned emulator release in WSL (the checks use it; RETROPANE_EMU_LOAD needs it)
```

## License

GPL-2.0-or-later. See [LICENSE](LICENSE).

RetroPane is an independent clean-room project. It is not affiliated with or
endorsed by Microsoft, Dell or Intel, and it contains no code from them.
"Windows Mobile" is a trademark of Microsoft, used here only to describe
compatibility.
