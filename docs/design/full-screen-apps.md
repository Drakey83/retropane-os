# Full-screen apps: the one contract every app follows

**Written 2026-12-13** at the owner's ask ("please study what we have
designed and write up a design doc for full screen apps, i dont want to
fight this every new app we make"), after kit os-0030's Music app came out
off-design a third time. It gathers what is built and liked in Notes,
Tasks, Calendar, Contacts, Calculator, Settings and Weather into one page,
and turns each rule into something the build checks, so a new app can't
miss one by accident.

It doesn't re-decide the look: it points to where each rule was decided
([design-language.md](design-language.md) for the frame and materials,
[settings-rule0.md](settings-rule0.md) for One Settings,
[app-opening.md](app-opening.md) for the motion, `apps/api/src/menu.rs`
for the menu, `apps/api/src/aurora.rs` for the background). A new rule is
added there first, then listed here.

## 0. The full-screen apps (the list every rule below holds for)

The owner, 2026-12-18: "when i say ALL full screen apps need to have the
same design theme and all be universal we need to make sure that direction
is followed, we need to establish the full screen app list". A full-screen
app is any screen that takes the whole display under the title bar to do
one job, opened from Today, the Start menu, a card or another app. Every
one of these follows every rule of section 1, and the build checks it
(section 4); a new one joins this list in the same commit that adds it.

| App | Built as | Checked by |
|---|---|---|
| Calendar | its program (`apps/calendar`) | the conformance test |
| Contacts | its program (`apps/contacts`) | the conformance test |
| Tasks | its program (`apps/tasks`) | the conformance test |
| Notes | its program (`apps/notes`) | the conformance test |
| Calculator | its program (`apps/calculator`) | the conformance test |
| Settings | its program (`apps/settings`) | the conformance test |
| Wireless | its program (`apps/wireless`) | the conformance test |
| Music | its program (`apps/music`) | the conformance test |
| Weather, and its screens (Settings, Places, Add a place, Your station, Alert, About) | the shell's own screens (`shell/core`, ROADMAP O11e moves it to a program) | the shell's tests (`weather_has_the_minimize_and_x_every_full_screen_app_has`, `back_goes_up_a_screen_by_header_softkey_or_home`) |

Not full-screen apps: Today and the ring's pages (cards on the home), the
shade, the volume sheet, the switcher, the lock and standby screens, and
the games (Game Mode owns the screen, R-ports).

## 1. What every full-screen app is

| # | Rule | Where it's decided | Where it lives |
|---|---|---|---|
| F1 | **Its own program on the card** (`APxxxA.PAK`), opened by the shell, never a page drawn by another program. Its main.rs is the five-line `AppSlot` entry every app shares (Notes' is the model) | app-scope.md; the owner 2026-11-14 | `apps/<app>/src/main.rs`, `rp_hal_user::app` |
| F2 | **It opens and closes by Depth**: the screen behind sinks and dims while the app comes forward, from any card, page or Start row; Back reverses it. No app animates its own entrance | the owner's pick "4", 2026-12-05 | the shell (`rp_draw::depth`); the app does nothing |
| F3 | **The shared background, never its own and never the wallpaper.** The window behind the app is Settings > App background: one of the ten styles (Solid, Soft ribbons (default), Stage, Metal, Weave, Falling light, Silk, Frost, Linen, Ripples), its lightness slider, and one color for all apps or each app's own tint. The only exception is a screen whose subject *is* the wallpaper (Settings' wallpaper picker, `over_wallpaper`) | the owner's design 2026-12-05; R201; R567 | `rp_app::system::AppBackground`, `aurora.rs`; the app sets only `accent()` |
| F4 | **The frame (480 x 640) is the shell's and the kit's**: the title bar (y 0-36, the shell's), the app band (y 36-112: the name in 30 px beside the tint mark, one live line, the three dots), content (y 120-550, 16 px margins), foot tabs (y 558-596, when the app has views), the two softkeys (y 600-640). No exceptions: Music's Now Playing and library pages have the band too (the owner 2026-12-18, "all full screen apps are supposed to have it universally"), its tabs at the foot | design-language.md "The frame every screen shares" | `kit::large_title_at`, `kit::CONTENT`, `kit::foot_tabs`, `Program::softkeys` |
| F5 | **One menu, one place**: the three-dot key at the band's right (`menu::MORE`), its sheet dropping under it: the screen's own actions first (at most the kit's limit), then always **Settings** and **About**. The key is a kit glass key at all times (lit blue while its sheet is open), in the band beside the title, never beside a page's own bar (the owner 2026-12-18, with a picture of Music's Up Next: "the header in which the 3 dot stting app lives in should look like this"; and of the Music tabs beside it: "id rather this be on the bottom") | R412, the owner's ruling 2026-11-25; the owner 2026-12-18 | `rp_app::menu` |
| F6 | **One settings layout, reachable two ways**: the app's Settings page is `menu::settings_title` + `menu::setting_row` (large title, sections, rows of name, value and chevron, every change applied at once, no Save), and the same page is listed under **Settings > YOUR APPS**, opening the app on it (`Place::AppSettings(n)`) | R412; One Settings R586 (the owner's pick A, 2026-12-07) | `rp_app::menu`, `apps/settings` applet list |
| F7 | **Panels and keys from the kit only**: glass panels, pressed glass, keys, groups, sliders, round art painted once into the picture store. No app draws its own chrome, fills a press over content, or paints pixels a frame | design-language.md "Materials" | `rp_app::kit` |
| F8 | **D-pad and stylus reach everything**: every target is in the app's hits in reading order; the ring stays on its target as a page changes under it; Enter acts; left softkey and the title bar's ok go back | the owner 2026-12-03 ("D-pad and stylus everywhere"); R705 | the app's `Hits`; `kit` focus ring |
| F9 | **Both looks designed together** (light and dark): every color comes from the kit's twins, nothing hard-coded for one look | the owner 2026-12-05 | `kit::window_twin`, `kit::light_twin` |
| F10 | **No accent lines, no taglines**: no decorative bars, no line under a title restating it | R663 (adopted 2026-12-09) | `kit::plain()` |
| F11 | **Motion at 60 fps, 30 the floor**: anything that moves is measured on the X51v and logged; heavy work never runs beside an animation | the owner 2026-12-06; app-opening.md rule 2 | the shell's motion log; the card log's verdict |
| F12 | **Nothing a program hands the shell is trusted**: its texts and names are checked at the boundary; a stale or broken app can be wrong, never crash the OS | os-0030 (2026-12-13) | `Text::sane`, `Name::get` |
| F13 | **Minimize and X on the title bar** (the marks alone, his pick C): minimize keeps the app where it was, its music playing; X ends it, Music's music with it; Weather's screens too | R865, the owner 2026-12-18 ("Full screen weather IS a full screen app") | the shell (`Target::Minimize`, `Target::CloseApp`, `shows_caption`) |
| F14 | **Back left, one main action right**, on every screen: the right softkey a word from design-language.md's fixed list or none | R867, the owner 2026-12-18 | `Program::softkeys`; the shell's for Weather |

## 2. Making a new app: the steps

1. Copy Notes' `main.rs` (F1) and its Cargo entries; add the app to
   `rp_app::system::APPS` and the shell's card table
   (`rp_today::program::PROGRAMS`, its test keeps the order).
2. Implement `Program`: `title`, `softkeys`, `accent` (the app's tint:
   that is all it says about its background, F3), `draw`, `event`. Never
   `over_wallpaper` unless the screen picks the wallpaper.
3. Draw the band with `kit::large_title_at`, content inside `kit::CONTENT`,
   views with `kit::foot_tabs`; add `menu::MORE` to the hits (F4, F5, F8).
4. Settings: one page from `menu::settings_title` and `setting_row`, kept
   with `menu::save`/`load`; add an applet under YOUR APPS opening it (F6).
5. Run the conformance check (section 4) and the stack and size checks;
   then stage the kit and load it (the load refuses a card without this
   build's app files, R774).

## 3. Where the built apps stand (2026-12-13)

| App | F1 program | F3 shared background | F5 menu | F6 in YOUR APPS | Notes |
|---|---|---|---|---|---|
| Calendar | yes | yes | yes | yes | |
| Contacts | yes | yes | yes | yes | |
| Notes | yes | yes | yes | yes (R775) | |
| Tasks | yes | yes | yes | yes (R775) | |
| Calculator | yes | yes | yes | yes (R775) | |
| Weather | in the shell | its own sky (the owner's) | yes | yes | Reveal, not Depth (ROADMAP O11e); minimize and X, Back/Refresh since 2026-12-18 |
| Settings | yes | yes | none (Settings' own, section 4) | (it is Settings) | |
| Wireless | yes | yes | none (Settings' own, section 4) | (Settings' rows open it) | |
| Music | yes | yes (alone, `over_wallpaper` false; the ring's page stays over the wallpaper as a card) | yes | yes (R775) | |

## 4. Making it impossible to drift (the build checks it)

A rule kept by care drifts; a rule the build checks can't (R775, built
2026-12-13):

- **The conformance test** (`xtask/src/conformance.rs`, a host test, so
  part of `cargo xtask ci`; about 6 s): opens every full-screen app on the
  PC as its program opens it, in both looks, and checks from what it draws
  and answers: nothing drawn in the title bar (F4); the band's title, the
  first text in the title font, at the same place in every app (F4);
  `over_wallpaper` false and a tint given as it opens (F3); the three-dot
  key opening the menu with Settings above About (F5); the D-pad reaching
  the three-dot key (F8: a few presses right then up, else a breadth-first
  walk of every screen the arrows reach, each known by what it draws, with
  Enter tried on each, so a focus with no ring on it also fails); and every
  app with settings under YOUR APPS opening its own page (F6). Its first run
  found three apps breaking F8: Tasks drew its home screen's ring before
  the key joined its targets (focus on the key, no ring), Notes' first
  arrow on an empty list chose a sheet that wasn't there, and Music's
  D-pad never reached the key (a band target, outside the page's walk).
  All three fixed; the D-pad's ring is one kit call, `kit::focus_ring`,
  where an app keeps its own focus.
- **Settings' own screens** (Settings and Wireless) carry no three-dot
  menu: they are where settings change, and a Settings row there would
  open itself (Claude's call under the owner's delegation 2026-11-30).
- **One frame call** (`kit::app_frame`): not built. The band is already one
  kit call (`kit::large_title`), the tabs one (`kit::foot_tabs`) and the
  menu key one (`Menu::key`), and the conformance test fails any app that
  places them differently, which is what the wrapper was for (Claude's call
  under the owner's delegation 2026-11-30: a wrapper over three calls adds
  code to every app program for no rule the test doesn't already hold).
- **The card check at load** (built, R774): `xtask load` of an OS image
  hashes the card's kit manifest and every app file on the X51v and
  refuses a card that isn't this build's.
