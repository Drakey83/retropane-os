# Connecting a Bluetooth device, and live radio feedback (R724, R725)

The owner, kit os-0020, 2026-12-11: "the bt connection process is still
VERY clumsey and NOT intuitive", "when i push buttons in bt setting they
are very unresponsive", and "there are no pop up menues that tell you in
real time what the wifi/bt button is doing". This page is the research
before any design (the research-before-building rule): what our flow
does now, what Windows Mobile, Android and iOS do, and what ours should
be. Claims about other systems are tagged with where they come from;
"to verify" marks one not yet checked against its source.

## Ours today (apps/wireless, read from the code)

A headset from off to playing takes six steps, each answered somewhere
else on the page:

1. The Bluetooth switch: ON. Nothing says it is starting (the radio takes
   about a second to load its patch and answer).
2. The Find row's FIND key: a 10.24 s inquiry (Bluetooth's own length);
   the row says "Looking for devices".
3. A found device's row: PAIR starts pairing (`start_pairing`): a PIN
   panel for a keyboard, none for a headset.
4. Paired, the row says ", paired". Tap it again: its keys open under it.
5. CONNECT: the row says ", connecting", then ", connected".
6. TEST: the chime.

What is wrong with it, as the owner met it:

- Nothing happens until FIND is tapped, though the only reason to be on
  the page is to find or use a device.
- Pairing and connecting are two separate acts with a tap between, and
  the second is hidden behind opening the row.
- Progress shows in three places (the switch's line, the Find row, the
  device's own line), each a word at the end of a line.
- A device that sends no name was titled "No use here yet" over "Found"
  (fixed with R726: "Unnamed device").
- Taps felt slow (R727): the cause is to be proven from the card log.

## Windows Mobile 5 on the X51v (Dell's build, Widcomm/Broadcom stack)

From the owner's device and the Widcomm Bluetooth Manager's screens (the
files in local/, not committed; paraphrased):

- Bluetooth Manager: a list of "My Shortcuts" (paired services), and
  New > a wizard: "Connect to a headset", "Explore a Bluetooth device",
  ActiveSync, and so on.
- The wizard: Next > a search with a progress bar > pick the device >
  a passkey if it asks > pick the service > Finish. A shortcut appears in
  the list; tapping it connects.
- Power: the Wireless Manager (Today's wireless icon) shows each radio's
  state in words ("Bluetooth: On", "Turning on...") and a bubble
  notification when a device connects or a connection drops (to verify
  on the device).

So WM made it a wizard (many screens, Next and Back), and kept "connect"
a separate act from pairing (a shortcut you tap). Clear, but slow: the
kind of flow the owner calls clumsy today.

## Android (AOSP Settings and SettingsLib)

From AOSP's Settings app (packages/apps/Settings, `BluetoothPairingDetail`
and SettingsLib's `CachedBluetoothDevice`; to verify against the source):

- "Pair new device" is its own page; opening it starts discovery at once
  (no Find key), the found devices fill in live under "Available
  devices" with a spinner while it looks, and discovery restarts when it
  ends while the page is open.
- Tapping a found device bonds it (`createBond`); the row's second line
  says "Pairing..." in place. A PIN or a passkey to confirm comes as a
  dialog only when the device asks.
- Bonded, Settings connects its profiles by itself (A2DP, HFP, HID): one
  tap from found to playing. The row moves up to "Previously connected"
  or the connected group, its line "Connected" (with "(no phone)" or the
  battery where the device reports one).
- Turning Bluetooth on from the switch: the switch's line says "Turning
  on..." until the stack answers; Quick Settings' tile shows the same.
  A connected or dropped device is a notification or a status-bar icon.

## iOS (Settings > Bluetooth; to verify)

- One page: the switch, "My Devices" (paired, each with "Connected" or
  "Not Connected"), then "Other Devices" with a spinner: searching runs
  whenever the page is open, nothing to tap.
- Tap an other device: its line says "Connecting" with a spinner in place;
  pairing and connecting are one act. A PIN only when asked.
- Tap a paired device: it connects. The (i) beside it holds Disconnect and
  Forget This Device.

## What the modern ones agree on

1. Searching starts when the page opens (no FIND); a spinner while it looks.
2. One tap on a found device pairs AND connects it; nothing to open first.
3. Progress shows in place, on the row tapped, as it happens: "Pairing...",
   "Connecting...", "Connected", or the reason it failed with a way to
   try again.
4. A PIN or passkey is asked only when the device needs one.
5. The radio's own state shows in its switch line ("Turning on...") and
   in the system's status (a bubble or icon), wherever you are.

## Ours: borrow the winner, then beat it on the X51v

To be drawn as mock-ups for the owner's pick (looks are his call); the
behavior, Claude's call:

- The page searches as it opens and again while it stays open with no
  device connected (the BRF6150 can't search during a link's audio
  without cutting it: no search while the headset plays).
- One tap: pair (with the PIN panel only for a keyboard) then connect at
  once; the row shows each step with a small live ring (the same ring as
  the hero's) and the words, in place.
- A failure says why in the row (no answer, refused the PIN, out of
  range) with TRY AGAIN, from the HCI reason codes we already read.
- The switch's line and a pop-up (R724) tell each radio step as it
  happens, on any screen: turning on, on, searching, connecting to X,
  connected, dropped.
- Beat them: a headset we have paired before reconnects by itself when
  it turns on (page scan), and the hero's ring shows the link's signal
  live, which none of the three show.
