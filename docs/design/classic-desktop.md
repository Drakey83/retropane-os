# The Classic desktop and the Modern / Classic switch (R180)

Part of the design area: [README.md](README.md). **Voted by the owner
2026-12-04: C1-C10 all as recommended** ("Take all"), for the OS build
([os-build.md](os-build.md) step O3); **built 2026-12-04** as
`apps/classic` (os-build.md "O3 as built" lists the choices made in
building it). The questions are at the end.

The owner, 2026-11-01: "you haven't designed the classic view or the frame
work behind being able to switch between retro and classic. classic should
not have living sky, it would go against the spirit of retro esthetic".

<img src="mockups/classic/r180-sheet.jpg" width="900" alt="Thirteen Classic concept screens drawn by the X51v's renderer: three bar looks, the switch in Settings, three Start menus, two widget sizes, an icon's menu, an icon being moved, the desktop's menu">

Every screen on the sheet was drawn by the X51v's own 2D renderer code
on the X51v's own wallpaper (`RP_PREVIEW_ONLY=classic- cargo xtask
ui-preview`, `xtask/src/classic_mockups.rs`), with the kit's glass, gel
keys and blue glow and Claude's stand-in icon set (ruled to ship,
2026-10-30, [icons.md](icons.md)) made into pictures on the PC, as the
shipped set will be. Each PNG is in `target/ui-preview/classic-*.png`.

## What is already ruled (the inputs)

- **Modern and Classic are desktops, not app skins** (2026-10-30,
  [ui.md](ui.md) "The two looks' layouts"): the home screen, the
  launcher, the Start menu, how you move round them and reach an app.
  **Every app has one design**, the same under either.
- **Classic follows Windows Mobile 5, modernised, at stylus scale;
  Modern follows SPB Mobile Shell, finger-friendly for navigation**
  (2026-10-19). Names: Modern and Classic.
- **The Classic desktop: the weather widget over free XP/Vista-style
  icons** (2026-10-30, `mockups/classic-desktop-sheet.jpg`); D1-D4
  proposed, D5 (the icon art) ruled: Claude's set as the stand-in.
- **Classic has no living sky** (2026-11-01).
- **The home's softkeys: Calendar and Edit Today** (2026-10-12).
- Light and dark in both; Aero/XP glass, never flat Metro tiles.

## Rule 0: what others do, ours, and why it wins

| Part | Windows Mobile 5 | XP / Vista / 7 | SPB Shell / Android | Ours | Why it wins |
|---|---|---|---|---|---|
| The switch | Today themes (colours, a picture); no second shell | Classic / Luna / Aero themes: skin only, one restart for some | launchers swapped by installing another app | one setting; the desktop swapped live, its picture from the snapshot (P4), apps untouched | one tap, no restart, nothing in any app to re-test |
| The home | plug-in rows; no icons | free icons, double-click, Arrange Icons By, Align to Grid; Vista's Sidebar gadgets | a snapping grid, long press menu, folders, badges | WM's **one tap** on XP's **free, editable** icons, Android's **badges** and snap, Vista's gadgets as a choice | the best of each era; nothing a stylus can't do precisely |
| Start | a list from the top left, a strip of six recent programs over it | XP: two columns; Vista: one column with search at its foot | an app drawer with search | WM5's menu with a **find line** (type to find, which no 2005 Start had) | WM5's shape the owner asked for, today's search |
| At rest | redraws its rows on a timer | composited desktop, redrawn on change | live wallpapers cost battery | the desktop is **one still picture** made once (P3) and kept (P4); no frame at rest | Classic costs **no CPU** at rest; the living sky costs ~4 ms a step at 30 a second, **~12%** (sky.rs, run of 2026-11-01) |
| How code asks | (no second shell) | each theme part reads the theme | each launcher is its own app | the shell holds one **`Desktop`** (C1); apps are never told | the "apps look the same" ruling held by the types, not by care |

## 1. What the one setting changes, and what it never does

| Part | Modern | Classic |
|---|---|---|
| Home screen | weather hero over the living sky, the five days, Today's list, the app keys (as built) | the still weather widget (C5) over free desktop icons (D1-D4) |
| Start menu | as built (the glass list) | C4's Start (WM5's list with the find line, recommended) |
| Title and softkey bars | smoked glass (as built) | C3's look (blue glass, black glass, or Modern's) |
| Softkey bar height | 56 px *(provisional, interaction.md I2)* | 40 px (WM5's) |
| Widgets | live: the sky moves with the forecast | still: redrawn only when the forecast changes |
| Motion | full (the sky, Reveal, Cascade) | C6 (recommended: calm, menus and windows only, never the sky) |
| Gestures | swipe between panels, pull the shade from the top 48 px | none beyond tap, drag and tap-and-hold (interaction.md §5); the shade opens by a tap on the status bar (C10) |
| Task switcher | the card stack (W5) | C10 (recommended: a glass list, WM5's Running Programs modernised) |
| Lock screen | the living sky behind, if chosen | a still picture only |

**Never changes:** every app (its window, title bar words, kit,
layout, menus, motion inside it), light or dark, the accent, the
wallpaper, the icon pack, the fonts, the buttons' jobs, Settings' pages,
the data, old Windows Mobile programs (their own windows, as decided).

## 2. How a screen asks which desktop is on (C1)

The setting is one byte, `desktop: Modern | Classic`, kept in the
settings record (today `rp_weather::settings::Settings`, 760 B with its
CRC-32; R168 moves it to the OS's one Settings). Four ways to carry it
through the code:

- **F-A, a flag every shell screen tests** (`if shell.classic()`).
  *Pros:* least code, today. *Cons:* the tests spread through the shell
  (home, Start, bars, switcher, lock screen, motion); a screen that forgets
  one shows Modern's part under Classic; nothing stops an app reading it
  and growing a second look (against the ruling).
- **F-B, one `Desktop` the shell holds** (a Rust trait with two makers,
  Modern and Classic): the home, the Start menu, the bars' art and
  heights, the task switcher and the motion policy are its methods; the
  shell calls `self.desktop.home(frame)`, never asks which one it is.
  `Shell::desktop_kind()` answers the few places that only need the name
  (Settings' page, the log). **Apps' `Ctx` gets no field for it**, so no
  app can tell (the ruling held by the compiler). *Pros:* every desktop
  part in one place, a third desktop later is one more maker, a test can
  walk every screen under both. *Cons:* a refactor of today's home and
  Start code into the first maker before Classic starts.
- **F-C, desktops as data** (a desktop file: bar pictures, grid, which
  Start style, motion level) read by one shell. *Pros:* anyone could make
  a desktop pack. *Cons:* "icons on the wallpaper" and "panels you swipe"
  are behaviour, not data: the file grows into a language.
- **F-D, F-B for behaviour plus F-C's data for the skin** (bar art,
  colours, the Start mark, icon sizes in a desktop pack, so packs can
  reskin Classic or Modern without code). **Recommended.**

**Where each desktop's code lives (part of C1).** rp-today is ~4 KB under
the loader's 928 KiB image limit (R427); Classic's home, Start and
widget are perhaps 20-40 KB of code. Two ways:
- **In the shell, both resident.** *Pros:* the switch is instant.
  *Cons:* pays both desktops' code and RAM all the time; needs R427's room
  first.
- **Each desktop its own program** (the bare-metal rule: every app its
  own program), the shell loading the one chosen; the other costs no RAM.
  The switch shows the new desktop's last snapshot (P4) at once while it
  loads (~0.1-0.3 s from flash, to measure). **Recommended**: the RAM rule
  and R427 both point here.

**The switch's moment (C2):** **at once**, a cross-fade from the old
desktop's picture to the new one's at 30 fps or better (the owner's
floor), the open app (if any) untouched; or on the next start. At once
is recommended: nothing in an app depends on it, so nothing has to
restart.

## 3. The Classic desktop (D1-D4)

- **D1, icons, not tiles.** Full-colour glossy icons straight on the
  wallpaper, 48 px in four columns under the large widget (12 shown; 64
  px in three or 32 px in five from Icon size). Labels in white with a
  shadow **and a soft dark pill** under the words: the mock-ups found
  that XP's shadow alone is unreadable on a bright photo (the sunset).
  Android's **badge** for counts (Inbox's 3). A shortcut can point at a
  program, a folder, a file or a web page; folders too; the Trash can
  may sit on the desktop.
- **D2, tap opens** (WM's one tap, not XP's double-click); **tap and
  hold** (500 ms, interaction.md's ring) opens the icon's menu: Open,
  Rename, Change icon..., Move, Remove from desktop, Properties. The
  D-pad walks the icons (the spatial focus of interaction.md §6, proved
  by its every-target test); Enter held gives the same menu.
- **D3, moving.** Hold, the icon lifts (drawn larger, a shadow under it),
  drag; Align to grid (on by default) shows the grid and outlines where
  it will land; Auto arrange keeps them packed. The D-pad moves an icon
  by Move in its menu, then the arrows. Dropped on another icon (C9):
  **A** the others make room (Android), **B** the two swap, **C** the
  drop is refused (back where it was).
- **D4, the desktop's own menu** (tap and hold on the wallpaper, or
  Edit Today): Add icons (a tick list, in New shortcut's place), New folder, Arrange icons by (Name, Type,
  Most used), Auto arrange, Align to grid, Icon size, Weather widget
  (C5), Change wallpaper..., Properties. "Most used" is counted on the
  device only, never sent anywhere.
- **D5, the art:** ruled (Claude's set as the stand-in; R126 stays open
  for a set the owner likes better). The Start mark is R127's (the
  mock-ups show the orb R candidate).

## 4. The weather widget: still, never a sky (C5)

All four are still pictures, redrawn only when the forecast changes, so
Classic draws nothing between refreshes (P1: work at refresh, never
during touch):
- **W1 large** (as the owner kept it, 2026-10-30): place and date, the
  temperature, the sky in words, high and low, five days. *Pros:* the
  most weather at a glance. *Cons:* 12 icons fit under it.
- **W2 a glass line:** the temperature, the sky and the place. *Pros:* a
  fourth row of icons (16). *Cons:* no days.
- **W3 gadgets in a column** (Vista's Sidebar): weather, a clock with
  the next alarm, the next appointment. *Pros:* three glances in one
  column. *Cons:* icons in three columns. **Built (2026-12-17)** as four
  gadgets, Windows Mobile 5's Today items: the weather, the next
  appointment, the tasks due and the owner's name (the clock is the
  title bar's, so its place went to Today's Tasks and Owner Info items);
  drawn again only when what one shows changes.
- **W4 hidden:** the wallpaper and icons only.

Recommended: W1 by default, the others in the desktop menu. Like every
widget (R170), a tap opens the app it shows, its first frame the
widget's own picture.

## 5. The Start menu (C4)

- **S1 Windows Mobile 5's, modernised:** the find line on top (type a
  few letters: programs, settings, files), WM5's strip of six recent
  programs, the list with icons (Today, Calendar, Contacts, Inbox, Tasks,
  Notes, Weather), then Programs, Settings, Help. *Pros:* Classic's
  promise (WM5's layout) kept; the find line is the modern beat.
  *Cons:* the least new. **Recommended.**
- **S2 XP's two columns:** pinned and most used on the left, the places
  (Documents, Pictures, My Device, Settings, Search, Help) on the right,
  Lock and Turn off at its foot. *Pros:* everything one tap away.
  *Cons:* full width: it hides the whole desktop.
- **S3 Vista's one column:** the places as a row of icons, each program
  with its news (Calendar's next appointment, Inbox's count), search at
  its foot. *Pros:* the richest list. *Cons:* the furthest from WM5.

## 6. The bars (C3)

- **B1 blue glass** (XP's Luna and WM5's own blue bar, our art).
- **B2 black glass** (Vista's Aero, the blue glow kept for choices).
- **B3 Modern's bars** (only the home differs).
- **B4 by the look:** B1 in the light look, B2 in the dark.
  **Recommended:** both looks keep their character, and the bar never
  fights the panel's light.

Each bar is one picture made on the PC (one draw command), as the
mock-ups draw it: a gradient drawn row by row cost a command a row and
ran the frame out of its 256 commands (found making S2).

## 7. Motion in Classic (C6)

- **M-A none:** everything appears at once (WM5). *Pros:* the most
  battery. *Cons:* feels broken next to today's phones.
- **M-B calm:** menus slide and windows open (Reveal) at 30 fps or
  better, never the sky, no parallax. **Recommended.**
- **M-C full:** as Modern, without the sky.

Offered as chips in Settings, Themes & desktop (the S0 screen), so the
owner (or any user) can pick per device.

## 8. Costs

- **CPU at rest:** none (no frame drawn while nothing changes).
- **RAM:** the desktop's picture once (480 x 564 at 16 bits, 541 KB,
  kept as the Today picture is: ui.md "The cached desktop is pinned");
  the icons shown at 48 px, ~9 KB each at 32 bits (~110 KB for 12), or
  half at ARGB4444 (P5, each depth chosen on the panel).
- **Flash:** the icon set rendered to each size the desktops use, in the
  base pack (the atlas the mock-ups use: 27 icons at four sizes in a
  300 KB PNG).
- **Code:** in its own program (C1), so rp-today's 928 KiB limit is
  untouched.

## What was built for this design (no feature)

- `Shell::preview_home` (shell/core/src/lib.rs): the previews' home drawn
  by a mock-up after the look's pass, over the wallpaper and bars.
  **Host builds only:** in a device image it is a zero-sized `()` field,
  no code.
- `tools/mockups/classic_icon_atlas.py`: the stand-in set's SVG masters
  made into pictures by Chrome, scaled with a Lanczos filter, stacked into
  `docs/design/mockups/classic/icon-atlas.png` (64, 48, 32 and 24 px),
  which the mock-ups decode with the device's own PNG reader.
- `xtask/src/classic_mockups.rs` (15 screens) and
  `tools/mockups/classic_sheet.py` (the sheet).

## Questions for the owner (all ten taken as recommended, 2026-12-04)

1. **C1, the framework:** F-D (one `Desktop` the shell holds, apps never
   told, skins as data) with each desktop its own program?
   *Recommended: yes.*
2. **C2, the switch:** at once with a cross-fade, or on the next start?
   *Recommended: at once.*
3. **C3, the bars:** B1 blue, B2 black, B3 Modern's, or B4 by the look?
   *Recommended: B4.*
4. **C4, the Start menu:** S1 (WM5's with the find line), S2 (XP's), or
   S3 (Vista's)? *Recommended: S1.*
5. **C5, the weather widget's default:** W1 large, W2 line, W3 gadgets
   or W4 hidden (all four in the desktop menu)? *Recommended: W1.*
6. **C6, Classic's motion default:** none, calm or full?
   *Recommended: calm.*
7. **C7 (D1):** 48 px icons in four columns by default, with the soft
   label pill? *Recommended: yes.*
8. **C8 (D2):** one tap opens (WM), or tap to choose and tap again
   (XP's double-click)? *Recommended: one tap.*
9. **C9 (D3):** an icon dropped on another: the others make room, the
   two swap, or refused? *Recommended: make room.*
10. **C10, the rest under Classic:** the task switcher as a glass list
    (WM5's Running Programs) and the shade opened by a tap on the status
    bar, while Modern keeps the card stack and the pull-down?
    *Recommended: yes.*
