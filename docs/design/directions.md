# The owner's directions, in one place

The owner, 2026-12-04: "document all of these directions I have been giving
you". This page lists every standing direction he has given, newest first in
each group, with the date and where its detail lives. It is the index; the
linked pages hold the designs. A direction is changed only by the owner. A
new one goes here in the same commit as the work it starts.

[README.md](README.md) "Owner decisions, by date" keeps the early design
votes (2026-10-12 to 10-19); [docs/reminders.md](../reminders.md) keeps
what is parked; ADRs keep the votes on architecture.

## How to work

- **Rule 0: iterate, don't imitate; be clever, modern and efficient**
  (2026-10-25, repeated 2026-11-15 "always consider rule 0, for each
  problem", and 2026-12-04 "make sure we are utilizing rule 0"). Every
  design and every problem met mid-task: what Windows Mobile, Dell, Linux,
  Android, iOS or the textbook do (a finding), the best today's tools allow,
  and why ours beats them, written before building. CLAUDE.md rule 0;
  enforced by `tools/remind/rules_gate.py`.
- **Nothing is impossible or a limit without proof** (2026-10-23, divide 1):
  every idea and every "did we do it wrong?" check first.
- **One session; Claude decides the small things** (2026-11-30): technical,
  test, tooling and order questions are Claude's, recorded as "Claude's
  call (the owner's delegation 2026-11-30)". The owner is asked only about
  **how things look** and **the game ports**, in one sheet. Never end a
  turn asking whether to keep going (2026-11-23 "keep going").
- **Do agreed fixes now** (2026-11-21): what he agrees to is built that
  session and is in the next kit; all known fixes in one kit before a
  manual test.
- **Finish before he tests** (2026-11-15): nothing left open that the code
  or the emulator can settle; every screen audited for dead controls.
- **Prove the cause first** (2026-10-30): the symptom quantified in the
  log and the code read before any fix; the evidence named.
- **Fix the class, not the instance**: siblings audited, a guard test.
- **Nothing parked is lost** (CLAUDE.md rule 4): docs/reminders.md, with a
  trigger, in the same reply.
- **No hour-long gates** (2026-11-13): targeted emulator checks for what
  changed; the full suite in the background.
- **Fix it right, rule 0 what keeps failing** (2026-12-05, run os-0008:
  "Please make sure you are actually fixing things correctly and that you
  are doing it the most clever and modern way, rule 0 everything that you
  keep struggling with!"): a fault that comes back from a device run is
  redesigned from its proven cause, not patched again.
- **Results are not decisions**: a test result is recorded with its
  options; the owner decides what is his (look, ports).
- **Plain results**: after every test, what it means first, the
  comparison named; Half-Life tests end with the average fps beside the
  last kit's (2026-11-17).

## The device and its tests

- **The device is an X51v** (with a replacement X50v bezel); he also has a
  real X50v to port to later. Tune for every X51v, never his unit only.
- **Proven on hardware**: nothing works until a run on the real X51v shows
  it.
- **Device runs**: plain steps in a final message, then wait for his
  "ready"; "run it" means the loader is up. For Half-Life he lets Claude
  run kits at will (2026-11-16) and, 2026-12-04, "keep working and test
  whatever on your own, the loader is up".
- **Tests at 5% volume** (2026-11-23, -27): every device test, played ones
  too (`-rpvol 22`).
- **Never retest passed steps** (2026-11-24); **fast tests** (hash first,
  fewest renders); **logs on the card** as the run goes.
- **The card is shared**: tests write only inside their own folder; card
  copies verified by hash before a run.

## The look

- **SPB Mobile Shell's whole experience as the reference, our own take**
  (2026-10-19): two desktops, **Modern** (the default, SPB's shape) and
  **Classic** (Windows Mobile 5 at stylus scale), switchable; every app
  has one design under either (2026-10-30). [ui.md](ui.md),
  [classic-desktop.md](classic-desktop.md).
- **Aero/XP glass, not Metro** (2026-11-14): glossy glass buttons, chips
  and cards, the blue glow for selection; colour only as accents.
  [design-language.md](design-language.md).
- **Apps ship modern and designed** (2026-11-14): Rule 0's wins go into
  version 1; one app frame (R469, 2026-12-03).
- **Never trade away an agreed look** (2026-11-21): its cost is solved by
  rule 0, never by changing the look.
- **Mock-ups first, several, unasked, and buildable** (2026-10-30, -31):
  drawn by the image's own renderer code (`cargo xtask ui-preview`),
  nothing the X51v can't draw.
- **D-pad and stylus everywhere** (2026-12-03): every screen by D-pad and
  stylus (the finger too in Modern); anything taller than its window
  scrolls 1:1 on the shared list.
- **The weather screen is the default home** (2026-10-19); everything
  customisable, themes included.
- **The SPB 3D carousel** (2026-12-04): swiping left and right in Modern
  turns its views on a 3D ring (ROADMAP O8, R491).
- **SPB's pages and the Games page** (2026-12-04): "research how SPB pages
  are laid out and its design language, and I want there to be a game page
  started to store the game Icon for HL like how the mobile shell would
  have. I also want you to start building out the looks and functionality
  of both modern and classic view". [spb-pages.md](spb-pages.md), R493.
- **SPB's carousel researched, then Rule 0'd for the X51v** (2026-12-04):
  "research it as in figure out how it worked", the Games page included,
  "all of this should just be a baseline for what we are going to build";
  mock-ups drawn from the real pages. [spb-pages.md](spb-pages.md).
- **Widgets only where they make sense** (2026-12-04): "not everything
  needs to be available as a widget, only the things that make sense as
  widgets". [spb-pages.md](spb-pages.md).
- **US units by default, any country supported** (2026-10-30): °F, mph,
  12-hour times; every feature works internationally.

## The apps

- **Every WM5 default app rebuilt and modernized** (2026-10-16), five at a
  time. [core-apps-list.md](core-apps-list.md).
- **Every app keeps all its WM counterpart's data, through ActiveSync and
  later LegacySync** (2026-12-04, repeated 2026-12-05 "which we need to
  start working on building in", beside the happy path: O10 is the work
  after the happy-path kit, W1 first): "make sure all of the apps that we are
  building now work with and are compatible with all of the information
  that would work with there WM counterparts, especially through
  ActiveSync... and eventually LegacySync once we build it out".
  [wm-compat.md](wm-compat.md), R492.
- **Legacy programs never locked out**: security refuses only damaged or
  dangerous programs, never old ones for lacking modern features.
- **Turnkey sign-in** (2026-11-15): any user just signs in to Google or
  mail; never per-user OAuth set-up or file editing.
- **Security first**: an internet-connected device; security in every ADR
  and parser ([../security.md](../security.md)).

- **An app's entrance like today's OSes, rule 0'd** (2026-12-05: "I don't
  really dig the entry app animation"): the real window grows out of what
  was touched on the carousel's spring, 300 ms. [app-opening.md](app-opening.md).
- **Settings shown live** (2026-12-05): the wallpaper picker shows the
  wallpaper and the glass as each option is chosen; every look setting
  (glass level, streaks) is the same in every app.
- **Both looks designed together** (2026-12-05: "we are supposed to be
  designing the light mode and dark mode simultaneously!!"): every screen,
  mock-up and 3D surface in light and dark at once ([ui.md](ui.md) "Light
  and dark, from the start"), R511.
- **The light look for people with eye problems** (2026-11-15, R234,
  repeated 2026-12-05 "light mode is back to basically being unusable"):
  set by the W3C's low-vision guidance, every light screen 34-49% of
  white's light with black words at 7:1; held by a test so it never drifts
  (R542).
- **A glass transparency slider** (2026-12-05), once the glass is the same
  in every app (R543).
- **Starts on Home** (2026-12-05: "i want home when it started"), R539.
- **A game's icon is its own** (2026-12-05): Half-Life's icon only for
  Half-Life; the generic Games icon for games in general.
- **No sloppy hand-offs** (2026-12-05): from one screen to the next (an app
  opening, a page swooped into, a game starting) nothing old or half-made
  shows between; a picture glitching, vanishing and reloading is a bug.
- **The carousel by the D-pad as by the stylus** (2026-12-05): the orb in
  the bar's middle reachable by the D-pad from any page; a key that lifts
  the ring without walking to it (Home on Today).

## The system

- **Bare metal first** (2026-11-14, -15): the flash-installed OS is the
  target; every app its own program; the base OS fits internal flash and
  RAM, a card adds more.
- **The OS's happy path from the card** (2026-12-04, ROADMAP O1-O7): the
  card into the X51v, HaRET, the countdown, the OS, the apps, Classic, the
  Half-Life icon, back. Worked on until it passes on the X51v.
- **Memory first**: designed for 64 MB of RAM and non-XIP flash; no brute
  force.
- **A whole session's log on the card** (2026-12-05: "we should be able to
  capture an entire session ... and its supposed to fall back onto the CF
  card if anything happens for any reason"): the run's file grows to a
  session's size where the card has room; the CF card takes over at the
  same offsets. R503.
- **Push it live** (2026-12-05: "why has nothing been pushed live since
  november?"; "I already said so"): work goes to GitHub and a PR to main
  after `cargo xtask ci` passes, not kept on the PC for weeks.

## What works with no card in

The owner's rulings in one table (2026-12-25: "some features get cut or
changed if there is no SD card available ... like we said the port for HL
wouldnt show up and there are less icon weather options available"). The
OS itself is whole in the flash; a card adds choices and big extras. Look
here before asking him what the ROM rule covers.

**The rule in his words (2026-12-25):** "I want a defalt theme, defult
font, default weather icon, default icon pack, default pack, everything
like that, the base funtionality, to all install and work out of box on
when installed on the ROM, but once an SD or CF card is inserted I want it
to be able to open up new features that will add extra funtionality and
customization through what is going to be a full screen app app store".
So the flash holds one default of each kind; the rest comes with a card,
through the store.

| Part | No card in | With an SD or CF card | Decided in |
|---|---|---|---|
| The OS, its drivers, settings and its own apps | All of it works, from flash | The same | [ADR-0018](../adr/0018-optional-packs.md) |
| Weather icons | VClouds only; Settings says more packs need a card | The owner's packs and the user's own | [weather.md](weather.md), [weather-rule0.md](weather-rule0.md) P2a |
| Wallpapers | One default, and the one last picked (copied into flash) | All ten, and the user's pictures | [ui.md](ui.md) "Where they live" |
| Fonts | One (Didact Gothic), and the one last picked | The font packs | [ui.md](ui.md) "Fonts the same way" |
| Themes and the desktop's icons | One default of each | More from the store | the owner, 2026-12-25 |
| The store, a full-screen app (later) | To design: what it shows with no card in | Opens the extras: apps, ports, packs, icons, themes | the owner, 2026-12-25; R1137 |
| Game ports (Half-Life and the rest) | The Start entry is hidden | Shown; the game's files are the user's own | [porting-guide.md](porting-guide.md), R251, R258 |
| Keyboard layouts | All of them, in the OS | The same | the owner, 2026-12-25 (10.B) |
| Radio stations | All 64,785, in the OS | The same | the owner, 2026-12-25 (23.A) |
| Optional apps and packs | None by default; ADR-0018 also allows a pack in flash: a question for the store's design | Installed there | [apps-and-packs.md](apps-and-packs.md) §5, ADR-0018 |

So "put it on the card" is never the way to save space on the OS's own
parts, and the extras above never count against the flash. A new feature
says which row it belongs to; one that fits none is the owner's to place.

## The game ports

- **Half-Life in the OS as its showcase** (2026-11-15), started in **Game
  Mode** (the OS frozen, the session returned), never a separate image;
  **45 fps or more on average** (2026-11-16), 60 the aim; every trick that
  doesn't change the look or the sound. [game-mode.md](game-mode.md),
  [ref-rp.md](ref-rp.md).
- **Every port 30 fps minimum, 60 the target**; draw everything (2026-11-16:
  no mesh skipped; a missing feature draws plainly, never vanishes).
- **Controls as DoomGLES** (2026-11-15): the D-pad under the left thumb,
  touch fires.
- **Game files in `Ports\<game>` at the card's root**; Valve's files and
  art never in the repository.
