# The owner's sheet: looks and one go-ahead (2026-12-09)

Everything here is a look for you to pick, or a go-ahead only you can give.
Every other question from the night was decided by Claude (the owner's
delegation of 2026-11-30) and recorded in its reminder row. Each picture
shows the light look above and the dark look below, drawn by the X51v's
own code.

## Looks

1. **The light look's brightness (R542).**
   [mockups/light/r542-highlight-variants-sheet.png](../design/mockups/light/r542-highlight-variants-sheet.png).
   - A: as now.
   - B: the highlights brought down to 88%.
   - C: brought down to 78%.
   - D: B with a warmer white.

   Every option costs nothing a frame: it's the same table the contrast dial
   already uses. On the next device run, leave the Light level where it's
   comfortable for you, and the log will record it.
2. **How a notice shows (R558).**
   [mockups/r558-notice-sheet.png](../design/mockups/r558-notice-sheet.png).
   Longer notices ("That picture can't be made a wallpaper") currently run
   over the soft keys and the orb.
   - A: as built.
   - B: a glass toast just above the bar, which stays untouched.
   - C: the whole bar becomes the notice for its two seconds.

   Once you pick, the others go, and a test keeps every notice inside its
   space.
3. **Translucent bits on glass (R487).**
   [mockups/r487/](../design/mockups/r487/), sheets 1-5. Each shows the
   screen as built, then with tints, then the changed area enlarged. It
   covers 48 screens: menu rows, Tasks' cards, 1 px dividers, the time
   picker, and Picture's strip. As built, the wallpaper cuts through the
   glass in those spots. As tints, the glass reads as glass. Your choice is
   all tints, or keep any of them as built.
4. **A day's own page in Weather (R476).**
   [mockups/r476-day-page-sheet.png](../design/mockups/r476-day-page-sheet.png).
   It opens from a day in 10 Day or on Today.
   - A: a strip of days, the day, and its hours as one graph.
   - B: the hours as eight tiles, with rain, wind and UV.
   - C: no new screen; the day opens in place in 10 Day.

   All three work by D-pad and stylus.
5. **The Games page (R493).**
   [mockups/games/games-sheet.jpg](../design/mockups/games/games-sheet.jpg),
   still waiting on your pick.
6. **Pairing a keyboard, mouse or headset in Wireless (R638).**
   [mockups/wireless/pairing-sheet.jpg](../design/mockups/wireless/pairing-sheet.jpg):
   the app itself at each step, in your pick B (two chips), light above,
   dark below. Your notice comes first every time, word for word. A
   keyboard then shows 16 fresh digits in four groups to type on it. A
   mouse or headset is tried on the four common fixed PINs by itself
   (most pair with no typing), and only then asks for its own on a
   keypad. Is this look right, or should it change?

8. **A mouse's pointer (ADR-0033 P4).** With a mouse connected, a small
   arrow shows while the mouse moves and fades after two seconds still;
   it goes when you touch the screen. It is drawn on the graphics chip's
   own cursor layer, the one run D showed working, so moving it redraws
   nothing. The draft is a white arrow with a dark blue edge, 32 pixels,
   shown enlarged on white, dark blue and light blue in
   `docs/design/mockups/wireless/pointer-arrow.png`. Is this look right,
   or should it be glass with a blue glow, larger, or something else?

## A go-ahead only you can give

7. **"Yes, power them."** Should test images switch the Wi-Fi and
   Bluetooth radios on themselves, using Dell's own power-up sequences?
   This is needed before `rp-wifistart` and `rp-btstart` (R628, R631) can
   run without you switching each radio on in Windows Mobile first. Until
   you say yes, nothing switches a radio on by itself.

9. **"Yes, install Bumble."** ADR-0033 R8 tests every Bluetooth layer in
   the emulator against Google's Bumble (its open Bluetooth stack in
   Python, Apache 2.0), playing a keyboard, a mouse and a headset over
   the emulated radio, so pairing, typing, the pointer and A2DP sound
   are checked on every CI run without a real radio. It is not on this
   PC: it needs `python3-pip` from Ubuntu's own packages in WSL, then the
   `bumble` package and its dependencies from PyPI (a few MB). Nothing is
   downloaded until you say yes. Until then the emulator's own model of
   the BRF6150 (start-up, inquiry, names) is what the radio's tests run
   against.

10. **"Yes, fetch rustls."** The secure web connections the Weather app
    and the browser need (TLS 1.3) were planned on 2026-10-30 as
    `rustls` with `rustls-webpki` (the open-source Rust TLS library and
    its certificate checker, Apache 2.0 / MIT / ISC), with Mozilla's list
    of trusted certificate authorities built in. Tonight I wrote and
    tested every piece of cryptography it needs, fitted to the X51v's
    processor (ChaCha20-Poly1305, X25519, HKDF, SHA-384/512, ECDSA and RSA
    signature checks, each checked against OpenSSL), so rustls would use
    ours instead of a generic set. Getting rustls itself means
    downloading it and its few dependencies from crates.io (Rust's
    package site, about 2 MB of source), plus Mozilla's certificate list.
    Nothing is downloaded until you say yes.
