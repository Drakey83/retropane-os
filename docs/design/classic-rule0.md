# Classic desktop (apps/classic): sheet

Windows Mobile 5's home modernised at stylus scale (the owner's votes
C1-C10 of 2026-12-04). Its design: [classic-desktop.md](classic-desktop.md).
This sheet is the registry's list for the rules gate
(docs/design/app-scope.md).

## Build list

| Item | From | Status | Code |
|---|---|---|---|
| The weather widget over free glossy icons, one tap opens | classic-desktop.md C1, D1, D2 | built | apps/classic/src/lib.rs |
| Hold for an icon's menu; hold and drag to move it, the others making room | classic-desktop.md D3, C9 A | built | apps/classic/src/lib.rs |
| The desktop's own menu | classic-desktop.md D4 | built | apps/classic/src/lib.rs |
| WM5's Start menu with a find line, most used counted on the device only | classic-desktop.md S1 | built | apps/classic/src/lib.rs |
| Blue glass bars in the light look, black in the dark; calm motion | classic-desktop.md B4, C6 | built | apps/classic/src/lib.rs |
| Every part by the D-pad and the stylus; scrolls 1:1 when taller than its window | the owner's rule 2026-12-03 | built | apps/classic/src/lib.rs |

## WM parity

What Windows Mobile 5's Today screen and Start menu offered (from WM5 as
generally documented; to be checked against the X51v's ROM help pages in
`local/imgfs-a08` before a row is called matched), a row each.

| WM feature or information | WM's | Status | Code |
|---|---|---|---|
| The date and time | Today's title bar and Date item | built | apps/classic/src/lib.rs |
| The owner's information (W3's OWNER gadget, the name from Settings > Owner; a tap opens Settings) | Today's Owner Info item | built | apps/classic/src/lib.rs |
| The next appointment (W3's NEXT gadget: the next one still to come today, its time and title, a private one by its kind; a tap opens Calendar) | Today's Calendar item | built | apps/classic/src/lib.rs |
| Tasks due (W3's TASKS gadget: how many due, how many late, the first; a tap opens Tasks) | Today's Tasks item | built | apps/classic/src/lib.rs |
| Unread messages | Today's Messaging item | blocked: owner 2026-12-11 mail waits on the turnkey sign-in work (R642's TLS needs his yes) | apps/classic/src/lib.rs |
| Six recent programs | Start menu's recent row | built | apps/classic/src/lib.rs |
| Every program by its folder | Start > Programs | built | apps/classic/src/lib.rs |
| Settings, Help, Find | Start menu's foot | built | apps/classic/src/lib.rs |
| Battery and connection status | Today's title bar icons | built | shell/core/src/lib.rs |
| A wallpaper behind it | Today's background picture | built | apps/classic/src/lib.rs |
