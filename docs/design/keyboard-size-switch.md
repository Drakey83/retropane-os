# Switching the on-screen keyboard's size: research (2026-12-26, for kit 22)

The user on kit 21. Now: Settings > Buttons & input. Nothing is built; the sheet comes next.

What others do (findings, not the answer; from search summaries of these pages, not from using them):
- Gboard: a Resize button in the keyboard's own toolbar, about two taps, then handles are dragged.
  https://9to5google.com/2023/10/05/gboard-keyboard-height-resize/
- SwiftKey: three dots on the keyboard, Resize, drag. https://support.microsoft.com/en-US/swiftkey-keyboard/how-to-resize-microsoft-swiftkey-keyboard
- iPhone: hold the globe key, a small menu over it, slide to one-handed left or right, lift.
  https://www.macrumors.com/how-to/one-handed-keyboard-ios-11/
- Windows Mobile: nothing found that changes the size from the keyboard itself. Its keyboard's own button stood in the
  middle of the bottom bar (from memory of WM 5, not from a page read today).
- SPB's and Resco's keyboards used strokes across the keys to delete and space; no size stroke found.
  https://www.windowscentral.com/software-keyboard-roundup

What that says for ours:
- The others open a mode with handles because their keyboard's height changes the page. Ours is 208 px in every size,
  so a switch can be one touch with nothing to confirm.
- No toolbar: that would cost a row, and the user asked for no wasted space.
- A stroke alone can't be seen, and a slow press that slides already chooses accents: a flick needs care.
- A held key with choices over it is known here already (accents), and the D-pad already works it.
- Room on the panel: every row is full in every size; the only slack is the space bar.

Found in our own code: the bottom bar's middle already has the keyboard's button while a field is up
(`Target::Keys`, 72 x 40 px, shell/core/src/lib.rs:1024): a tap puts the keyboard away and brings it back.
Candidate C: hold that button for Small, Medium, Large, as a held key gives accents. No key added or made smaller,
the same place in every size, and it is still there with the keyboard put away.
On either side of it the bar has 44 px between the softkeys and the button: a possible place for A's own key
that takes nothing from the keyboard. To be tried on the real pages, with the longest softkey names.

## The sheet (`mockups/keyboard-size-switch.png`), the pick C, 2026-12-26

- **A (Claude's pick):** a size key in the bottom bar beside the keyboard button: a tap for the next size, a hold for all three.
- **B:** a flick up or down across the keys. Nothing shows it is there; the D-pad can't do it.
- **C:** the keyboard button already in the bar, held, for all three.

In all of them the words being typed stay, the page above stays, the keys glide to their new size and the size is kept.
**Built 2026-12-26** (`shell/core/src/keysize.rs`; design-language.md "The keyboard's sizes and accents").
What it draws, the sizes up and the keys part way, is `mockups/keyboard-size-built.png`.
The glide's frame rate is still to be measured on the X51v: aim 60 fps, floor 30 (its run-log line says).

## Classic's Start find line: the pick A, 2026-12-26

"A, bottom bar" of `mockups/keyboard-size-classic.png`: the button in the
bar's middle, in the place of the home's page dots, only while the find line is
typed in; the dots come back after. The other choice was the button at the end
of the find line (B). Built the same day: tapped, held and by the D-pad as on
every other page; held, a darker blue on the light look's blue bar.
