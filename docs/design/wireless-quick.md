# Bluetooth and Wi-Fi one tap away (R843)

kit os-0041. The first three sheets were turned down on 2026-12-25.

## What was wrong with the first three

- Rows of equal dark keys: nothing says what matters, and nothing is drawn
  (design-language.md asks for a hero and for numbers drawn).
- A switch and its state were one key, so a tap meant to look could turn
  the radio off.
- "BLUETOOTH SETTINGS" and "WI-FI SETTINGS" took as much room as the
  headset, the thing the user asked for.
- They used none of the signal rings the user had picked for Wireless ("ring
1").

## What others do (findings, not the answer)

| | Layout | What works | What doesn't |
|---|---|---|---|
| iOS 18 Control Center | A group of round switches; the icon switches, the rest of the tile opens the list of devices | One tile, two clear targets | The Bluetooth list is behind a second panel unless its own control is added |
| Android 12 to 16 quick settings | Wide tiles; Android 12's Internet tile took two taps to switch Wi-Fi, and Android 16 was reported to go back to: the icon switches, the tile opens | The same split target | Years of complaint for making the switch two taps |
| Windows 7's network flyout | One small list hung from the tray's mark: networks with their bars, pick one, Connect | It opens where you tapped, and one tap connects | Networks only: Bluetooth lived elsewhere |
| Windows Mobile 5 | A grid of switches in Wireless Manager; a bubble from the title bar | It is under the bar's mark | Says nothing of what is connected, no headset |

Sources: [Android Authority on iOS 18](https://www.androidauthority.com/ios-18-control-center-hands-on-review-3450505/),
[9to5Mac](https://9to5mac.com/2024/09/16/ios-18-bluetooth-toggle-in-control-center/),
[Android Authority on Android 16](https://www.androidauthority.com/android-16-one-click-quick-settings-tiles-3494720),
[Microsoft on Windows 7's networks list](https://learn.microsoft.com/en-us/archive/blogs/rrasblog/van-ui-view-available-networks-ui-in-w7).

## Ours

- **A tap on the bar's Bluetooth or Wi-Fi mark opens it, over any app**, hung
  from that mark (Windows 7's place). No gesture to learn.
- **What is connected comes first, by name**; switching a radio off is its
  own target, never under a tap meant to look.
- **The headset is one tap from connected**, which neither phone gives
  without a second panel.
- **The rings are the Wireless app's**, so a signal looks the same in both.
- The X51v's Wireless button keeps its Windows Mobile job (two presses for
  both radios) and its own card (R724).
- The D-pad walks every row, tile and switch; Back, or a tap outside, closes
  it. It shows only what the radio service already sends: no scan and no
  polling until a list is opened.

## The three layouts

| | What it is | Best at |
|---|---|---|
| **D, Tiles** | Two glass tiles, each with its large ring, switch and name; the headset's card with its battery under them; a tile opens its list | The state at a glance |
| **E, List** | Windows 7's flyout for both radios: your devices, then your networks, the connected ones in the blue glow | The fewest taps to connect anything |
| **F, Map** | The X51v in the middle, a lit line to each thing it is connected to; a tap connects or drops one | The showpiece, and the only one with the dock |

Drawn over the Calendar app in both looks. **The pick, 2026-12-25: F, the
Map**. The other layouts are gone from the code (they are in git at
648ec84b3).

## F as built (`RP_PREVIEW_ONLY=r843-map cargo xtask ui-preview`)

`shell/core/src/radio_map.rs`. A tap on the bar's Bluetooth mark opens it over
any app; a tap outside, or Back, closes it.

- **Its pieces** (the wells, the rings, the lines, the marks, the X51v) are
  masks and one small picture made on the PC by the mock-up's own shapes
  (`tools/shell-assets/radio_map.py`), packed in the image and unpacked once:
  no line or ring is worked out on the device.
- **A tap** on a device connects it or lets it go; on Wi-Fi, turns it on,
  joins the network kept or leaves it; SETTINGS opens Wireless.
- **With nothing paired**, the headset's place says so and opens Bluetooth's
  page.

What the picture showed that the OS has no reading of yet, said as what it
does know (never a guess):

| The picture | As built | Why |
|---|---|---|
| "Headset, 70%" | "Headset, strong" (its signal, which the ring shows too) | The headset's battery isn't read: the hands-free link isn't up beside the music |
| "DESKTOP-PC" under the dock | "Connected" | The LegacySync on the PC does not send its name yet (R1225) |

Open, for the user: the bar draws no Bluetooth mark while Bluetooth is off,
so there is nothing to tap then (the X51v's Wireless button still turns it
on), and the bar has no Wi-Fi mark.
