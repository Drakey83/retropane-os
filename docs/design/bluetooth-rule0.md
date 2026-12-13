# Bluetooth app: the rule-0 study (R757)

The owner, kit os-0025 (2026-12-12), on the pairing screen: "the screen
should have a user selectable button, i am very confused with what i am
supposed to do here and have no buttons that make me feel like i have any
control over it. i still think this BT app is horrible, not intuitive at
all." The app's flows were built with no study (Notes, Calendar and
Contacts each had one). This is that study, done before the redo.

## What the others do (findings, not the answer)

**iOS (Settings > Bluetooth).** One switch, then two lists: **My Devices**
(paired, each saying Connected or Not Connected) and **Other Devices**
(found nearby, a spinner by the heading while it looks). Searching is
automatic while the page is open; there is no Search button. One tap on a
found device pairs *and* connects; the row itself says "Connecting..." and
then moves up into My Devices. One tap on a paired device connects. Each
paired row has an **(i)** button: the device's own page, with **Forget
This Device** (confirmed) and its settings. A code is asked only when the
device needs one, as a sheet with a big field, **Cancel** and **Pair**.

**Android (Connected devices).** The same shape: **Saved devices** and a
**Pair new device** page that searches as soon as it opens (a progress bar
under the title). Tap a found device: a dialog "Pair with *name*?" with the
code to compare, and **Cancel** / **Pair** buttons. A saved device's gear
opens its page: **Disconnect**, **Forget**, and per-profile switches
(media audio, phone calls). Fast Pair: a headset in pairing mode near the
phone raises a sheet with its picture and one **Connect** button.

**Windows 11.** A notification for a headset in pairing mode (Swift Pair)
with **Connect**; otherwise "Add device" opens a picker: *Bluetooth*,
then a live list; pick one, a "Connecting" line, then "Your device is
ready to go" and **Done**. A PIN is asked only when needed.

**Windows Mobile 5 (the X51v's own).** A wizard: "Add new device...", a
search with a progress bar, pick from a list, **Next**, a passkey page
(often typed by hand as 0000), a services page with check boxes, **Finish**.
It worked but every step was a page and the passkey was left to the user.

## What they all share

1. **The user always has a button.** Every wait has a **Cancel**, every
   ask has its answer buttons (Pair / Cancel), every end has a result and
   **Done** or the device in the list. Nothing waits silently.
2. **Two lists, never mixed:** the devices you have, and the devices found
   now. A device moves from the second to the first when paired.
3. **One tap does it:** tap a found device = pair and connect; tap a saved
   one = connect (tap again or its page = disconnect).
4. **The row is the progress:** "Connecting...", "Pairing...", "Connected",
   "Couldn't connect: is it on and in pairing mode?" on the row tapped,
   not in a separate status area.
5. **Searching happens by itself** while the found list is on screen; a
   heading spinner shows it. No Search button to learn.
6. **The device's own page** holds Forget (with a confirm), Disconnect,
   and its kinds of use. The list rows stay simple.
7. **Codes are asked only when needed,** in a clear sheet. The machine
   tries the obvious first silently (iOS and Android try none for "just
   works" pairing; WM asked for one every time).
8. **Errors say what to do next,** never a code or a guess.

## What was wrong with ours (os-0025)

- The pairing page showed "Trying the PIN it most likely has, 1 of 4" and
  a warning paragraph, with one dim Cancel: what's happening reads like
  jargon, and nothing says what the user should do (put the headset in
  pairing mode? wait?).
- Status went into the soft-key bar's middle, garbled over the keys
  (fixed: the toast, R558).
- Counters (Connected / Paired / Found) took the space the lists need.
- A **Find** button and a "Find devices" row: searching was the user's job.
- Rows matched by name and numbered by position: the paired headset could
  take a search's number and Connect/Forget acted on nothing (fixed in
  dc0f15d2, R754).

## Ours: the flows (beats them on this device)

- **One page:** the switch row; **My devices** (each: name, kind icon,
  "Connected" / "Not connected", a **>** to its page); **Found nearby**
  (searching by itself while shown, a spinner in the heading, stopping
  after 30 s with "Look again" as the heading's button, so the radio
  isn't kept hunting on battery: iOS and Android hunt while open).
- **Tap a found device:** its row says "Pairing..." with **Cancel** on the
  row. The PIN guesses (0000, 1234, ...) happen silently behind it (a
  2005 headset's legacy PIN, which iOS and Android leave to the user);
  only if all fail, a sheet: "Type the PIN in the headset's manual" with
  the keyboard, **Cancel** / **Pair**. Then "Connecting...", then the row
  moves up into My devices as **Connected**.
- **Tap a saved device:** connect or disconnect on the row.
- **Its page (>):** name, kind, what it's used for (sound, games, typing),
  **Disconnect**, **Forget this device** (asks "Forget *name*? You'll pair
  it again to use it." **Cancel** / **Forget**).
- **When something fails:** the row says what to do: "Couldn't pair: put
  the headset in pairing mode and tap it again" with the row tappable.
- **D-pad:** up/down through rows, Enter = the row's tap, Right = its page,
  the soft keys: **Back** and **Look again**.
- **The privacy warning** shows once, as a line under Found nearby the
  first time a pairing starts, not as a paragraph on every pairing.

Ours wins: the same one-tap shape as iOS and Android, plus the silent PIN
tries no modern phone does (old headsets just work), a search that stops
itself for the battery, and every step with a button on the row itself.

## Next

Mock-ups of the page, a pairing in progress, the PIN sheet, the device's
page and a failure, both looks, for the owner's pick (the look is his);
then the build with guard tests (every wait has a Cancel; no status text
outside its row or the toast).
