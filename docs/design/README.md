# RetroPane design: everything in one place

The product's design, as decided: what RetroPane looks like, which apps
and games it has, how it's customized, and what lives on the card. Start
here; every design idea is on this page or one link away. Engineering
decisions (kernel, drivers, memory) live in the ADRs and `docs/hw/`; they
are linked below only where they shape what people see.

**Rule for every item:** a design doc, mock-ups and the vote come before code (ROADMAP Phase
5), and: Windows Mobile's feature list is kept on purpose, but its look and behaviour are only
kept where they measurably win. Own artwork only (`CLEANROOM.md`). **Rule 0, then borrow the
best and beat it (2026-10-31):** iterate, don't imitate; every design surveys how Windows,
Android, Apple and lean Linux solve its problem, borrows the idea that wins and says how ours
goes further on the X51v, then measures both; the practices P1-P7 (work at refresh, read only
what is on screen, compose once, start from a snapshot, the right depth, budgets the build
enforces, cache by key) hold for every screen: [principles.md](principles.md). **International
from the start (2026-10-30):** Every feature that touches places, units, dates, times, data
sources, alerts, names or words works for any country: US defaults (the user's), a region
setting for the rest, sources and alerts chosen per country, every on-screen word from a
strings table, names in their own script. Choices are named for what they are ("Metric", "US
customary", "24-hour"), never for a country or a continent (2026-10-30).

## The pages in this area

| Page | What's in it |
|---|---|
| [directions.md](directions.md) | **The standing directions in one place (2026-12-04, the ask)**: how to work, the device and its tests, the look, the apps, the system, the ports, each dated with where its detail is |
| [spb-pages.md](spb-pages.md) | **SPB Mobile Shell's pages and design language, researched (2026-12-04), and the Games page**: SPB 3.0/3.5's layouts, widgets, launcher, carousel and look; Rule 0 for a Games page holding Half-Life's icon under Modern and Classic; its mock-ups for the pick |
| [wm-compat.md](wm-compat.md) | **Every app keeps all its WM counterpart's data (2026-12-04)**: the fields WM5's Calendar, Contacts, Tasks, Notes and the rest held, what our store keeps and misses, files, ActiveSync and LegacySync over one model; steps W1-W5 |
| [game-mode.md](game-mode.md) | **Game Mode, the brief (2026-11-01), recorded; sheet A approved 2026-11-07 (alternative 3), design B drafted ([game-mode-b.md](game-mode-b.md), for the go):** one kernel, Full Mode and Game Mode as user-space profiles, no loss, fast switch (up to ~15 s each way when app state is written to internal flash or SD, the decision), memory budget, crash return, native and CE games alike; deliverables A (alternatives sheet) and B (design) await the go |
| [principles.md](principles.md) | **The design philosophy for the whole UI/UX (2026-10-31):** rule 0 as its foundation; borrow the best from Windows, Android, Apple and lean Linux, then beat it on the X51v; the survey table; the practices P1-P7 every screen meets, with targets the image logs |
| [ui.md](ui.md) | The look: the decisions, **SPB Mobile Shell's whole experience as the reference with our own take (2026-10-19): two looks, Modern and Classic; the weather screen the default home; everything customisable, themes included; the carousel and a part-by-part survey of SPB's demo video**; **3D acceleration for the whole UI (a proposal, options A/B/C) and ideas for modern 3D effects (a 3D flip clock, a living weather sky, glass that catches the light, a card-stack task switcher...), not voted yet**; the smoked-glass design language (**boards N-R: the chosen design**), the Today screen, the Start menu, wallpapers and their licences, type, how the glass renders on the 624 MHz XScale |
| [interaction.md](interaction.md) | **Draft for a vote (2026-10-30): the interaction foundations every app follows** in both looks: the screen's physical facts, a 12-column grid and 8 px rhythm, touch targets for stylus and finger (measured on the X51v, R124), softkey and button rules, navigation and Back, D-pad focus, states, type roles; votes I1-I12 |
| [classic-desktop.md](classic-desktop.md) | **For the votes (2026-11-30, R180): the Classic desktop and the Modern / Classic switch**: what one setting changes and never changes, how the shell carries it (one `Desktop`, apps never told), D1-D4, the still weather widget, Start menu, bars and motion options, C1-C10; mock-ups drawn by the X51v's renderer |
| [weather-flows.md](weather-flows.md) | **Draft for a vote (2026-10-30): Weather's screens and flows** in Classic and Modern, built on interaction.md: where the weather appears, the screens, first start, places, refresh, stale and offline, the D-pad per screen, our improvements (now from the held forecast, sun and moon on the device); votes WF1-WF10 |
| [icon-brief.md](icon-brief.md) | **The icon set brief for an artist (2026-10-30, R126):** the Frutiger Aero / Vista-era glass look drawn fresh, the ~110 icons (all drafted by Claude), masters at 256 px, CC BY 4.0 or written permission, credit, a three-icon first step |
| [build-ui-foundation.md](build-ui-foundation.md) | **Build plan, waiting for approval (2026-10-30):** Weather app, the Classic and Modern foundations, themes and wallpaper, built on the proposed answers to the 37 open votes, in seven steps through the preview, emulator and X51v |
| [icons.md](icons.md) | **Icons as a feature (2026-10-30):** Claude's set is the stand-in base; custom icons per item, per file type and as whole packs (legacy programs included), the pack format, decoded once into an atlas; votes IC1-IC5 |
| [icon-prompt.md](icon-prompt.md) | **A prompt for other AIs (2026-10-30):** the same look and the full ~110-icon list, written to paste into other AIs to compare their packs with Claude's drafts; notes on images, licences and SVG |
| [ui-workbench.md](ui-workbench.md) | **Start here for UI/UX work (2026-10-30):** the loop from idea to the X51v (`cargo xtask ui-preview`: the real shell code drawn on the PC in seconds; host tests; `emu-today`; the device), what exists to build on, and what waits on a vote |
| [compositor.md](compositor.md) | **The compositor for option D, voted 2026-10-19 (all A; [ADR-0034](../adr/0034-compositor.md)):** layers, the frame modes (still, pan, pan under glass, partial, full), the frame budget from the measured costs and its designed degrade order, memory, where content comes from, and the five choices for the vote (C1-C5) |
| [apps-and-packs.md](apps-and-packs.md) | Every Windows Mobile 5 default app rebuilt and modernized, a new coat of paint on everything, themes and customization, legacy apps and games, the SD expansion pack and its download location, our own DOOM / Heretic / Quake ports, more ideas to modernize |
| [display-calibration.md](display-calibration.md) | Getting the most out of the X51v's screen: what we control (gamma table, backlight, refresh, PWM1, dither, content) and what we can't, and the plan (C1-C5) to calibrate it by eye on the device |
| [today-screen-plan.md](today-screen-plan.md) | The plan for the Today screen on the device: what runs now, the four steps, the icon format |
| [weather.md](weather.md) | The Weather app and the Today screen's weather, the icon packs (VClouds' built in, five optional ones on the card, bring your own), the pack format keyed by the WMO codes |
| [p4-ta-speed.md](p4-ta-speed.md) | **Decided 2026-10-24 (Q1 A, Q2 A, Q3 synthetic quads); built after the divide-1 work:** the gate's P4 run: the tile accelerator against CPU-built lists at 100 / 1,000 / 5,000 quads (`rp-tabench`), where the TA code lives, C53 first or not |
| [workload-brief.md](workload-brief.md) | **A draft hypothesis for the user to correct (2026-10-22):** the frames the shell will draw (W1-W8: the home screen scrolled, a list under glass, an app opening, the keyboard, the task switcher, the living sky, a rotation, video), which the gate's compositor harness (T1, T3, T4) measures once corrected |
| [clock-selftest.md](clock-selftest.md) | **Voted (2026-10-22: all four as recommended; ADR-0035 proposed):** the per-device 2700G clock self-test: the ladder of settings, the test each runs, a hang counted as a failure, the choice, the guard while running, re-tests, four questions |
| [accents.md](accents.md) | **Plan (2026-12-25):** letters with accents typed, stored and shown in every app; all of Europe's Latin alphabets |
| [usb-in-a-game.md](usb-in-a-game.md) | **Design (2026-12-25), no code:** a USB keyboard, mouse or controller in a game (ADR-0033), read by the OS while the game plays; one unplugged can come back (the B) |
| [legacysync-as-it-runs.md](legacysync-as-it-runs.md) | **LegacySync while the X51v runs (R827, 2026-12-25):** the X51v's screen live from the recorder's own stream; files and updates held apart |
| [legacysync-dock.md](legacysync-dock.md) | **The dock's internet from LegacySync (R1141, 2026-12-25):** nothing to start by hand; compared with a USB network adapter; how the port is shared with the developer's tools |
| [peripherals.md](peripherals.md) | Keyboards, mice and headsets over USB and Bluetooth: the requirement and the hardware questions; the design is [ADR-0033](../adr/0033-keyboards-mice-headsets.md) |
| [start-stop.md](start-stop.md) | **Startup and shutdown, a sound and a screen each (R860)**: three sound pairs to pick from, how the OS starts and stops today, how the sounds play without slowing either |
| [mockups/](mockups/README.md) | Images of the Today screen with the default weather icons (VClouds'), an icon sheet, the five optional packs, and their credits and licences |

**Mock-ups:** the concept canvas, private to the user (Claude artifact,
2026-10-12): concepts A-K, then boards N-R, the chosen direction.
Third-party art appears only there, credited, never in this repository.

## Design decisions recorded elsewhere

| Topic | Where |
|---|---|
| Vision and goals, the "Windows-esque, retro, modernised" look, theme engine (Modern + Classic) | [DESIGN.md](../DESIGN.md) §1 Vision, §7 GWES, graphics and the shell |
| Fast and modern from the start: 50 ms touch, no dropped frames, instant wake, pre-rendered chrome and atlases, what lives on the card | [design-brief.md](../design-brief.md) |
| Memory budgets the design must fit (64 MB RAM, non-XIP flash) | [memory-budget.md](../memory-budget.md) |
| Night light: the backlight down to Windows Mobile's dimmest, then the picture through the gamma table; **the control: one slider reaching lower plus a schedule** (decided 2026-10-16); device results | [hw/backlight.md](../hw/backlight.md) "Finer and lower steps", "The night setting's control" |
| Optional packs: a complete base in flash, extras on the card | [ADR-0018](../adr/0018-optional-packs.md) |
| Field Kit: the network and utility tools pack | [ADR-0020](../adr/0020-field-kit-pack.md) |
| The shell library and the first Today screen | [ADR-0021](../adr/0021-shell-library-and-first-today-screen.md) |
| The graphics stack and service: compositor, GDI, the 2D and 3D renderers | [ADR-0022](../adr/0022-graphics-stack.md), [ADR-0030](../adr/0030-graphics-service.md) |
| GLES for games: our own 3D renderer, the binary GLES layer for closed games, native ports for open engines | [ADR-0026](../adr/0026-own-mbx-3d-renderer.md), [research/gles-games.md](../research/gles-games.md), the whole 2700G 3D library: [research/3d-games-catalogue.md](../research/3d-games-catalogue.md), Quake 3 measured and projected: [research/quake3-on-the-x51v.md](../research/quake3-on-the-x51v.md), the clocks' and drivers' gains for the shell and games: [research/performance-outlook.md](../research/performance-outlook.md) |
| Sound: the audio service (mixing, volumes per output and kind, headphones unplugged, tone controls, the microphone's permission); **decided 2026-10-18** | [ADR-0032](../adr/0032-audio-service.md) |
| Keyboards, mice and headsets over USB and Bluetooth; **decided 2026-10-18** (P1-P5 all A) | [ADR-0033](../adr/0033-keyboards-mice-headsets.md), [peripherals.md](peripherals.md) |
| Legacy apps: unmodified WM5/WM6 programs, CAB installs | **[legacy-layer.md](legacy-layer.md)** (the architecture, picked 2026-12-25), [ADR-0043](../adr/0043-running-windows-mobile-programs.md), [DESIGN.md](../DESIGN.md) §6, [ROADMAP](../ROADMAP.md) Phase 4 |
| LegacySync: the Windows 11 companion doing ActiveSync's jobs | [ADR-0028](../adr/0028-legacysync.md), [legacysync/](../legacysync/) |
| A faster Quake 3 port | [ROADMAP](../ROADMAP.md) "At the end: a faster Quake 3 port" |
| Security every design respects (internet-connected device, signed packs, legacy never locked out) | [security.md](../security.md) |
| Which Windows Mobile and Dell values are still copied, not measured | [research/imitation-audit.md](../research/imitation-audit.md) |
| What the largest app programs carry, by crate, and the levers to shrink them | [research/app-sizes.md](../research/app-sizes.md) |

## decisions, by date

A running list; each line points to where the detail is.

- **2026-10-12:** the UI direction and its constraints; weather as the
  Today screen's hero; the smoked-glass design language; **boards N-R chosen**
  ("I LOVE it"); wallpapers that ship ([ui.md](ui.md)). Optional packs
  ([ADR-0018](../adr/0018-optional-packs.md)).
- **2026-10-13:** the Field Kit pack ([ADR-0020](../adr/0020-field-kit-pack.md)).
- **2026-10-14:** a faster Quake 3 port ([ROADMAP](../ROADMAP.md));
  weather icons must be realistic and modern, the open sets rejected
  ([weather.md](weather.md)).
- **2026-10-15:** LegacySync ([ADR-0028](../adr/0028-legacysync.md)).
- **2026-10-16:** the night control: one slider plus a schedule ([hw/backlight.md](../hw/backlight.md));
  every WM5 default app rebuilt and modernized, themes, GLES for all games, the SD expansion pack, our own
  DOOM / Heretic / Quake / Quake 2 ports ([apps-and-packs.md](apps-and-packs.md)); the Weather app as a
  headline feature, icon packs (one built in, five on the card, bring your own), never Claude-drawn icons
  ([weather.md](weather.md)); the NAS hosts the downloads behind security layers
  ([apps-and-packs.md](apps-and-packs.md) §5).
- **2026-10-17:** VClouds gave permission to use the weather icons and skin
  design with credit; the icons are the default pack, the first pack is dropped
  and the other five are optional ([weather.md](weather.md), [ui.md](ui.md)); the
  optional packs and all other generated icons stay off the front page; fifteen
  wallpapers approved ([ui.md](ui.md)); Quake 2 added to the game ports;
  connected services (iCal, then CalDAV, then Google sign-in) with one
  Connections page, and streaming from the libraries as a pack
  ([apps-and-packs.md](apps-and-packs.md) §7, §7b); Tailscale for away from home:
  a gateway at home (A) until our own tailnet client (C) exists (§7c); every game
  port draws textures at 16 bits dithered or better (never 4 bits a channel) and
  has its own brightness curve (§6a); the Today screen plan
  ([today-screen-plan.md](today-screen-plan.md)).
- **2026-10-18:** the audio service ([ADR-0032](../adr/0032-audio-service.md)):
  44.1 kHz fixed; music pauses when headphones come out (old programs
  muted); volumes per output and per kind, with a gentle hearing warning;
  the codec's bass and treble in Settings plus speaker tuning, no software
  equaliser; the microphone asks once per program, with a mark while
  recording; thirteen engineering conditions before S1.
- **2026-10-18:** keyboards, mice and headsets ([ADR-0033](../adr/0033-keyboards-mice-headsets.md)):
  both Bluetooth radios (built-in for classic, a dongle for Low Energy and
  secure pairing), our own Rust Bluetooth stack, PIN pairing only for
  keyboards, mice and headsets, an iPad-style pointer, modern keyboard
  shortcuts; radio routing and a profile allowlist per radio before P-S1.
- **2026-10-19:** audio S1 passed; when the sound chip sleeps
  ([ADR-0032](../adr/0032-audio-service.md) R5): after 5 s of quiet, the link
  kept running, woken early by a touch or a key so clicks stay instant.
- **2026-10-19:** the UI follows SPB Mobile Shell's whole experience with
  our own take: two looks, Modern (the default, SPB-shaped; the finger for
  navigation only) and Classic (WM5, stylus), switchable (**2026-10-30:
  they are desktops; every app has one design under either**); the weather
  screen the default home; everything customisable, themes included; the
  carousel ([ui.md](ui.md)). Proposals waiting for a vote: 3D acceleration
  for the whole UI (A planes only = ADR-0022 as accepted, B a 3D compositor,
  C showpieces only) and ideas for modern 3D effects ([ui.md](ui.md)).
