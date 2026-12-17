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
| Hardware buttons' programs | Personal > Buttons | built | apps/settings/src/lib.rs |
| Input: keyboard, letter recognizer, word completion | Personal > Input | blocked: owner 2026-12-17 set aside at the stopping point ("get to a stopping point with everything ... I want to test what we have now"): taken up one session at a time from docs/ROADMAP.md "Now: kit os-0041" | apps/settings/src/lib.rs |
| Device lock and password (Owner & lock: a PIN set, changed or off, lock after, lock now) | Personal > Lock, Password | built | apps/settings/src/lib.rs |
| Start menu's programs (ours: Buttons & input lists every Start entry but Settings, a tap leaves one out or brings it back; kept with the system's settings on the card, so the shell's Start skips it at once and after a restart; Settings is never hidden, so the way back is always there) | Personal > Menus | built | apps/settings/src/lib.rs, apps/api/src/system.rs, shell/core/src/lib.rs, shell/today/src/syscard.rs |
| The owner's name and details (Owner & lock's OWNER INFORMATION, kept in the organizer's store) | Personal > Owner Information | built | apps/settings/src/lib.rs |
| Sounds and notifications, volume | Personal > Sounds & Notifications | built | apps/settings/src/lib.rs |
| The version, the device's details | System > About | built | apps/settings/src/lib.rs |
| Backlight brightness and timeouts (Brightness & power: the light, the clock face after a time on battery and on the dock) | System > Backlight | built | apps/settings/src/lib.rs |
| Certificates | System > Certificates | blocked: owner 2026-12-11 certificates are TLS's, which waits on the turnkey sign-in work (R642's TLS needs his yes) | apps/settings/src/lib.rs |
| Clock, time zone, alarms (ours: Settings > Clock & alarms; the PC sets the clock on the dock, a time set by hand goes the dock's way, anchored to the real-time clock and the card so it holds across a restart; the zone is Calendar's and Today's one record, stepped through the common zones; alarms are appointments in a hidden calendar of their own, so the one reminder scan rings, rises, snoozes and rings through mute as any alarm, six of them with their days) | System > Clock & Alarms | built | apps/settings/src/lib.rs, shell/pim/src/alarm.rs, apps/api/src/system.rs, shell/today/src/image/input.rs |
| Memory: storage and program memory, running programs (Memory & programs: RAM and the card; the running programs are the switcher's, which shows and closes them) | System > Memory | built | apps/settings/src/lib.rs, shell/core/src/switcher.rs |
| Battery level, charging, power timeouts | System > Power | built | apps/settings/src/lib.rs, shell/today/src/osbatt.rs |
| Regional settings: language, units, date and time formats (ours: Screen & region's REGION row opens the region kept with the weather's place: the country sets units, date order and clock at once, each changeable; English is the one language, as the owner's X51v ROM) | System > Regional Settings | built | apps/settings/src/lib.rs, shell/core/src/weather_settings.rs |
| Remove programs (ours: Memory & programs lists the card's games, the folders in Ports; a tap asks SURE?, a second takes its whole folder away, deepest first, a few entries a question so the X51v and its music carry on, crash-safe at every step, then the space is counted again; the built-in apps are the OS itself and aren't listed) | System > Remove Programs | built | apps/settings/src/lib.rs, shell/player/src/cardfiles.rs, shell/today/src/image/player.rs |
| Screen alignment, orientation, text size | System > Screen | built | apps/settings/src/lib.rs |
| Beaming | Connections > Beam | blocked: owner 2026-10-18 ADR-0033 P3 and fix 6: beaming is OBEX, which the built-in radio's PIN pairing refuses; the secure dongle's, later | apps/settings/src/lib.rs |
| Bluetooth | Connections > Bluetooth | built | apps/wireless/src/lib.rs |
| Wi-Fi networks and network cards | Connections > Network Cards, Wireless Manager | built | apps/wireless/src/lib.rs |
| Connections (internet, work, proxies; ours: a web proxy per Wi-Fi network on its IP settings page, as Android keeps it, plain `http://` in absolute form and `https://` through `CONNECT` with the TLS still end to end; home, Tailscale and link-local hosts never sent to it, so no exceptions list to type; Settings' find line finds it by what an applet holds) | Connections > Connections | built | apps/settings/src/lib.rs, apps/wireless/src/lib.rs, apps/api/src/radio.rs, services/wifi/src/proxy.rs, shell/player/src/stream.rs, shell/today/src/oswifi.rs, shell/today/src/osradio.rs |
