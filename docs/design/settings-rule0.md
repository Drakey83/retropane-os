# Settings (apps/settings): sheet

One app holding every setting (One Settings, R586, the owner's pick A,
2026-12-07), grouped as Windows Mobile grouped them, with a find line over
them. Its design: the module's own notes in `apps/settings/src/lib.rs` and
[classic-desktop.md](classic-desktop.md) (its S0 page). This sheet is the
registry's list for the rules gate (docs/design/app-scope.md).

## Build list

| Item | From | Status | Code |
|---|---|---|---|
| One page holding every setting, grouped Personal, System, Connections, with a find line | R586 (the owner's pick A, 2026-12-07) | built | apps/settings/src/lib.rs |
| Modern or Classic in one tap, the motion chips | classic-desktop.md S0 | built | apps/settings/src/lib.rs |
| Wallpaper: the built-in picture, the pack's approved ten, your own picture from the card, glass darkness, dim at night | the owner's board P, 2026-10-12 | built | apps/settings/src/lib.rs |
| App background: ten styles, a color for each app or one shared | the owner's design, 2026-12-05 | built | apps/settings/src/lib.rs |
| Screen & region: the screen's alignment and the test tools | R586 | built | apps/settings/src/lib.rs |
| Today's cards: which cards Today pages through, in what order | R665 | built | apps/settings/src/lib.rs |
| About: the version and the credits owed | the kit's About page | built | apps/settings/src/lib.rs |
| The D-pad's ring stays on its target as a page changes under it (R705) | the owner 2026-12-11 | built | apps/settings/src/lib.rs, apps/api/src/kit.rs |

## WM parity

What Windows Mobile 5's Settings offered on its three tabs (from WM5's
own Settings as generally documented; to be checked against the X51v's
ROM help pages in `local/imgfs-a08` before a row is called matched, the
verify-yourself rule), a row each.

| WM feature or information | WM's | Status | Code |
|---|---|---|---|
| The Today screen's look and items | Personal > Today | built | apps/settings/src/lib.rs |
| Hardware buttons' programs | Personal > Buttons | pending | apps/settings/src/lib.rs |
| Input: keyboard, letter recognizer, word completion | Personal > Input | pending | apps/settings/src/lib.rs |
| Device lock and password | Personal > Lock, Password | pending | apps/settings/src/lib.rs |
| Start menu's programs | Personal > Menus | pending | apps/settings/src/lib.rs |
| The owner's name and details | Personal > Owner Information | pending | apps/settings/src/lib.rs |
| Sounds and notifications, volume | Personal > Sounds & Notifications | pending | apps/settings/src/lib.rs |
| The version, the device's details | System > About | built | apps/settings/src/lib.rs |
| Backlight brightness and timeouts | System > Backlight | pending | apps/settings/src/lib.rs |
| Certificates | System > Certificates | pending | apps/settings/src/lib.rs |
| Clock, time zone, alarms | System > Clock & Alarms | pending | apps/settings/src/lib.rs |
| Memory: storage and program memory, running programs | System > Memory | pending | apps/settings/src/lib.rs |
| Battery level, charging, power timeouts | System > Power | pending | apps/settings/src/lib.rs, shell/today/src/osbatt.rs |
| Regional settings: language, units, date and time formats | System > Regional Settings | pending | apps/settings/src/lib.rs |
| Remove programs | System > Remove Programs | pending | apps/settings/src/lib.rs |
| Screen alignment, orientation, text size | System > Screen | built | apps/settings/src/lib.rs |
| Beaming | Connections > Beam | pending | apps/settings/src/lib.rs |
| Bluetooth | Connections > Bluetooth | built | apps/wireless/src/lib.rs |
| Wi-Fi networks and network cards | Connections > Network Cards, Wireless Manager | built | apps/wireless/src/lib.rs |
| Connections (internet, work, proxies) | Connections > Connections | pending | apps/settings/src/lib.rs |
