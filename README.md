# RetroPane OS

A new, open-source operating system for the **Dell Axim X51v**: a modern take
on Windows Mobile. The first release is **RetroPane 26**.

<img src="docs/img/look/hero.webp" width="100%" alt="Four screens in smoked glass: the Today screen with a large forecast over a sunset, the standby clock, an alarm card with a big Stop button over the lock page, and the Headphones page with its sound curve">

<img src="docs/img/look/new.webp" width="100%" alt="Four more: Contacts with softly colored initials, Videos playing a film over its list, Music as a turntable with a glass sleeve and level meters, and Wireless with a signal gauge">

**Real glass, real weather, and a turntable for your music, on a 2005 pocket
PC.** The alarm card over the lock page, the Headphones page and the softer
colors in Contacts are brand new designs, coming in the next build.

### Weather you can watch

<img src="docs/img/look/today-weather.webp" width="100%" alt="Moving picture of the Today screen: rain falling behind light glass by day, and a thunderstorm with lightning behind dark glass at night, over a sunset wallpaper">

The forecast is the desktop. Rain falls behind the glass, snow drifts, lightning
strikes, and clouds pass, in a light look and a dark one.

### The standby clock

<img src="docs/img/look/standby-clock.webp" width="100%" alt="The standby clock under four skies: partly cloudy at 72 degrees, a clear night at 48, rain at 55 and snow at 28. Each is a thin white weather symbol over the time and the date, on black">

Put the X51v down, and it turns into a clock. After a minute without a touch on
battery, or five in the cradle, the screen goes black except for the time, the
date, the battery, and the weather outside, drawn in a few thin white lines.
The backlight drops to 5%. Touch it anywhere, and you're back where you were.

Windows Mobile dimmed the last program and then switched off. We wanted
something worth leaving on your desk, and quiet enough for a nightstand. You
choose how long it waits, or turn it off.

<img src="docs/img/look/standby-empty.webp" width="26%" align="right" alt="The same clock with one line at the bottom: Battery empty: dock to charge">

Coming next is the same clock when the battery runs out. It adds one calm line,
**"Battery empty: dock to charge"**, stays dimly lit for a few seconds, and then
goes dark to protect your files with the power that's left.

<br clear="both">

### One glass, light and dark

<img src="docs/img/look/apps-dark.webp" width="100%" alt="Calendar, Tasks, Notes and Contacts in the dark look: smoked glass panels with fine bright edges, each app over its own color">

<img src="docs/img/look/apps-light.webp" width="100%" alt="The same four apps in the light look: frosted glass with dark text">

Calendar, Tasks, Notes and Contacts are cut from the same glass, and each has a
color of its own. They follow the light or dark look, and work with the stylus
or the D-pad.

<img src="docs/img/look/more-dark.webp" width="100%" alt="The Today screen with the day's appointments, the lock page with the owner's details and a PIN pad, Music's lyrics with the current line lit, and the calculator">

Today, the lock page, lyrics that follow the song, and a calculator with a paper
trail.

<sub>These screens are drawn on a PC by RetroPane's own drawing code, at the
X51v's 480 x 640, with sample people and weather. They aren't photographs of the
device. What runs on a real X51v is under [Status](#status).</sub>

### Six wallpapers, one design

The design mock-ups it all started from:

<img src="docs/design/mockups/themes-montage.jpg" width="100%" alt="Six mock-ups of the RetroPane Today screen: smoked-glass panels with a large weather forecast, a five-day row, today's calendar and quick buttons, over six different wallpapers, with VClouds' weather icons">

The weather icons are by **VClouds**, used with his permission
([credits](#credits)); the wallpapers are public-domain photographs. Wallpapers
and icon packs are swappable from the SD or CF card.

### Startup and shutdown

A design, not in the OS yet:

<p>
<img src="docs/design/mockups/r860/retropane-startup.webp" width="48%" alt="Startup: the RetroPane globe on a dark polished floor, then gliding up into the empty Start button as the Today screen appears">
<img src="docs/design/mockups/r860/retropane-shutdown.webp" width="48%" alt="Shutdown: the globe leaves the Start button, grows onto the dark floor, and its light goes out">
</p>

[Hear them with their sounds](https://github.com/Drakey83/retropane-os/releases/tag/preview-startup-shutdown). The globe is a stand-in until the final logo.

## What we are building

These are the goals. What works today is under [Status](#status).

- **Our own drivers for all of the hardware**, reverse-engineered where no
  documentation exists, including the Intel 2700G's 3D, 2D and video blocks
  and the built-in Wi-Fi.
- **Windows Mobile 5 and 6.x apps, unmodified.** DoomGLES, HereticGLES, Cube
  and Quake 3 are the benchmark.
- **Modern internet:** TLS 1.3, **WPA3** (SAE with protected management
  frames) with WPA2 for older networks, IPv6, and a browser that does as much
  as possible on the device itself.
- **Secure by design:** memory-safe Rust, no memory both writable and
  executable, parsers tested with damaged files, signed updates and add-on
  packs, and development-only access that never ships
  ([security](docs/security.md)).
- **Better than the original drivers**, in speed and in battery life, each
  one measured against Windows Mobile on the same X51v.
- **Zero extra hardware:** an X51v, its stock USB cradle, the SD card already
  in it, and a PC. Today it boots from the SD card and leaves the built-in
  flash alone.

## Status

**2026-12-25: pre-alpha, not yet for everyday use.**

**Runs on a real X51v,** from the SD card:

- The Today screen in its Modern and Classic looks, the organizer apps,
  music and internet radio, each app in its own protected memory.
- Our own drivers for the display and the 2D and 3D engine, SD, SDHC and
  CompactFlash cards, USB to a PC, touch, the backlight, sound, Wi-Fi
  (a WPA3 network joined) and Bluetooth (music to a headset, a PS4
  controller).
- Half-Life, at about 32 frames a second in a recently measured scene. About
  a third of its frames are still slower than our floor of 30.
- MPEG-4 films on the 2700G's video decoder, from a test image.

**Works in the emulator only so far:** USB keyboards and mice, and the first
small Windows CE test programs. No Windows Mobile app or game runs yet.

**Not there yet:**

- The built-in flash and infrared have no driver, so RetroPane can't be
  installed in the device and needs its card.
- Battery life is worse than Windows Mobile's in every state measured: at
  idle with the screen on it draws 592 mA against 157-168.
- Several drivers haven't been compared with the originals yet.
- There is no true sleep, no web browser, and no signing of updates or packs.

See the [roadmap](docs/ROADMAP.md).

<img src="docs/img/emulator-boot-log.png" width="160" alt="RetroPane 26 boot log on the emulated X51v screen">

Everything is judged through four lenses: 🔁 **iterate** · ✨ **modernize** ·
🗄️ **legacy support** · ⚡ **better/faster**.

## LegacySync, the PC companion

LegacySync is RetroPane's program for Windows 10 and 11: the jobs
ActiveSync did for a Pocket PC, rebuilt for today. It keeps the X51v's
calendar, contacts, tasks and notes in step with the PC, streams Spotify to
the X51v's Music app, makes the X51v's screen recordings into videos, and
copies files either way. Pictures and music are kept in step only while the
card is in the PC or shown to it as a drive. [More, with screenshots](docs/legacysync/README.md).

<img src="docs/legacysync/screenshots/x51v.png" width="70%" alt="LegacySync's X51v page: connected, synchronized, each kind of information with its status, and the song playing on the X51v">

## The look

- **A PDA, proudly.** Organizer, capture, reading and media, with two card
  slots. It doesn't pretend to be a phone.
- **An ode to Windows Mobile:** the title bar with Start at the top left, a
  real Start menu, softkeys, and the Today screen, all modernized.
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
  code's license ([assets/weather/vclouds](assets/weather/vclouds/README.md)).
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
