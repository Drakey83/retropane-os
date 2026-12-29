# Test cards for the app features (R689, 2026-12-25)

What the sheets ([app-scope.md](../design/app-scope.md)) still call "code":
written and tested on the PC, never seen on the X51v. The walk below proves
most of the organizer apps by itself; the cards hold only what needs the
user: a look, a sound, a feel, or something only the things can show.

- Not here because another card has it: anything in the six runs of
  `2026-12-25-test-batches.md` (branch `claude/open-orders-31f7a8`), and
  every row the X51v has already shown.
- Volume at 5%. If something is wrong, record it or take a photo; no need
  to describe it.
- Each card is about five minutes, in any order, on any day.
- A step the walk or an earlier run proves is struck out before its card is
  given to the user. After a run: `python tools/parity.py x51v <log>` puts
  the log's line in the sheets.
- The rows in italics are for whoever reads the run, not for the user.
- These need an image built after this work; kit 20's image does not name
  the rows in its log, and lacks the fixes marked **new**.

## The walk: nobody needed

About nine minutes. The Axim opens Calculator, Calendar, Contacts, Tasks,
Notes and Settings and works them by itself, by stylus, keyboard and D-pad:
116 features, each named in the log as it works. It uses pretend records in
memory only: the appointments, people, notes and settings are neither read
nor changed, and nothing is written to the card but the log.

1. `cargo xtask parity-walk` (writes the taps and the rows to expect).
2. The emulator first: `cargo xtask emu-parity`.
3. The X51v: the same image settings as `parity-walk` prints. Loading it
   waits for the user's "ready", like every run.

## 1. Contacts

1. **New:** add a person and type a birthday with the number keys alone (1 2 1 0 1 9 8 5). The slashes put themselves in.
   *(Contacts w14, b15)*
2. Press the Contacts button from Today, then from inside Weather.
   *(Contacts b21, w25)*
3. Three dots, Settings: Sorted by company, then Rows to names only. Easy to read?
   *(Contacts w2, w3)*
4. Give a person a second e-mail and a home address, then open the card again.
   *(Contacts w10, w12)*
5. Delete the person from step 1.
   *(Contacts w19)*

## 2. Calendar and Tasks

1. Before step 5 above: set that person's birthday to today. Calendar shows it on the day.
   *(Calendar b15, w31; Contacts b20)*
2. Make an appointment five minutes from now with a chime, and go to Weather. The banner comes over it; press snooze. Does the chime sound right?
   *(Calendar b12)*
3. In Month, tap a day with something on it, then go to Week and Day. Is the change between them smooth?
   *(Calendar b4, b5, b6, b7)*
4. Make two lists in Tasks and give each a color. The rings read well?
   *(Tasks b2)*

## 3. Notes and Calculator

1. Press Note on Today and write at once.
   *(Notes b12)*
2. Type two sentences: each starts with a capital, and a word is offered.
   *(Notes b11)*
3. Three dots, Export, RTF. Open the file on the PC in Word.
   *(Notes b8, w20)*
4. **New:** in Calculator's Sci, 4 then 1/x then =. It says 0.25.
   *(Calculator b5)*
5. Money, with Wi-Fi on: 100 dollars in euros, with today's date under it.
   *(Calculator b6)*

## 4. Wireless

At home with Wi-Fi on; nothing to unpair.

1. Open Wi-Fi, press Scan, then DETAILS on the network joined.
   *(Wireless w2, w9, w14, w15, w16, w17, w18, w23)*
2. **New:** IP settings, by hand: the number keys have a dot now. Type any address, then go Back without saving.
   *(Wireless w12, w13)*
3. Bluetooth: rename one paired device, then switch one of its services off and on.
   *(Wireless w27, w28, w30)*
4. Look at the title bar with Bluetooth on, then off.
   *(Wireless w39)*

## 5. Music

1. Now Playing's list: move a song, remove one, save the rest as a playlist, open it.
   *(Music w14, w15, w16, w17, w18)*
2. Give a song four stars, then find it under ratings.
   *(Music w20, w21)*
3. Hold next, then previous: it winds. Tap the time to see what is left.
   *(Music w11, w13)*
4. The equalizer: turn it on and off on a song you know. Better?
   *(Music b9)*
5. An album whose songs run into each other: no gap between two.
   *(Music b6)*
6. Set the sleep timer to its shortest and leave it.
   *(Music b8)*

## 6. Videos

1. Play a film, go to Weather and back; it plays on, then takes up where it was after an X.
   *(Videos w5, b6)*
2. Full screen, then the D-pad: pause, next, hold next.
   *(Videos b5, w3, w6)*
3. Its three dots: Properties, Repeat, then fit and rotate in Settings.
   *(Videos w9, w10, w11, w12)*

## 7. Classic

1. Start: type two letters of a program in the find line. Then All Programs.
   *(Classic b4, w6, w7, w8)*
2. Hold an icon and drag it to a new place; the others make room.
   *(Classic b2)*
3. Turn on the user, next appointment and tasks gadgets and tap each.
   *(Classic w2, w3, w4)*

## 8. Weather and Settings

1. Weather: add a second city, show it, switch to Celsius and back.
   *(Weather b6, b7, w5, w6)*
2. Settings, Region: another country, look at Calendar, then back to United States.
   *(Settings w14; Calendar b21; Calculator b11)*
3. Settings, Clock & alarms: a one-time alarm two minutes from now.
   *(Settings w11)*
