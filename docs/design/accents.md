# Letters with accents in every app

**Status: PLAN, 2026-12-25; the letters decided the same day.** He ruled that day: every app
gets accents first, so no "types nothing" and no plain-letter stand-in as
the end state. No code yet.

## In plain words

Today every app draws and types plain English letters only. A ü from a
keyboard, a contact from the PC or a song's title is dropped, or shown as u.
After this, it is typed, stored, searched, sorted and shown as itself, all
from inside the OS, with no card.

## Rule 0

- **Windows Mobile:** 16 bits for every letter and TrueType fonts drawn on
  the device: complete, but Tahoma alone is 130 KB in Dell's own image, and every
  English text takes twice its size.
- **Phones today:** UTF-8 text, fonts of many MB.
- **Ours:** UTF-8 (English text stays one byte a letter, and what is stored
  today is already valid), and each accented letter drawn from **the plain
  letter plus its accent**, not kept as a picture of its own. Our font,
  Didact Gothic, has every letter below but four rare ones (Ĳ ĳ ŉ ſ).

## The bytes (2026-12-25, from the real font at our sizes)

The first column is measured. The second is an estimate worked out from the
same pictures (each accent kept once at its largest size): composing isn't
built yet, and how it looks isn't checked.

| Letters | Pictures of their own | Letter plus accent |
|---|---|---|
| **West Europe** (121: é ü ñ ç ø ß, « » ¿ ¡ € £ and the curly quotes) | 60,322 | **28,190** |
| **All of Europe's Latin alphabets** (246: also Polish, Czech, Hungarian, Romanian, Turkish, Baltic) | 136,656 | **40,727** |

By size, for all 246: UI (18 px) 10,256; labels (15 px) 7,601; titles
(30 px) 22,870. The big clock's and the calculator's digits need none.

**Winning it back** (kit 20's size is the ceiling): today's letters are
62,405 bytes, one byte a dot. At half a byte a dot they take 31,203
(measured), and the new ones about half of theirs, so all of it could fit in
about what the fonts take now.

**Compared, 2026-12-25** (ten page views, both looks, drawn on the PC by the OS's own
renderer): 16 of 20 pictures are the same to the last dot, because the OS already
draws every solid word in 16 steps (`rp_draw::step16`, R914: the 2700G's exact
blend). Only see-through words on Today differ, in at most 0.5% of the dots, by at
most 16 of 255 a color. 16 steps fitted to our font were tried: no better. Side by
side: [mockups/letters-16-shades.png](mockups/letters-16-shades.png). Approved the
same day. **Built:** `rp_draw::HALF`, 31,247 bytes; with the lists'
own savings the image is 40,468 bytes under where it was before both.

Code for UTF-8, composing, sorting and searching: about 4 to 6 KB
(estimate).

**Built, step 1 (2026-12-25): 249 letters and signs in 18,423 bytes of
pictures** (UI 4,588, labels 2,822, titles 11,013), not 41 KB. The plan was a
plain letter and one of 28 shared accents, moved to its place; the build now
draws each letter with the real font and keeps only **the dots that differ
from its plain letter** (`rp_draw::letters`), so nothing is approximated:
all 747 pictures, put together again from the finished table by a second
program, equal the font's own in 16 steps. The nine or so a size that don't
lie on their plain letter exactly (ç, ø, ą...) keep a picture of their own.
A table of 2 bytes a letter (one for every size) and 8 a letter a size finds
them: 28,760 bytes of the image in all, code included. The 2700G keeps up to 128 of them uploaded in one table for every
color (`MORE`), since a slot each a color would be 16 KB of RAM. Screen
recordings carry them too, at the end of a font's record.

**Greek and Cyrillic (2026-12-28, R1019): 167 more letters**, Russian's,
Ukrainian's, Belarusian's, Bulgarian's, Serbian's, Macedonian's and modern
Greek's, so a song or a station named in them shows whole. Same font, same
way, one step on: the build tries every plain letter under each and keeps
what leaves the fewest dots, and the 38 that look the same (А, Р, о, Ζ) keep
none. Pictures 28,375 bytes for the three sizes against 34,189 kept as Latin's
are with those 38 already free; with their tables 32,717. All 1,248 pictures (416 letters, three sizes),
put together again by a second program, equal the font's own. A search finds
them with capitals and accents the same (`rp_app::words::small`, no table).
They are shown, not typed: keys for them are R1282. Chinese, Japanese and
Korean need a font of their own and stay in R1019.

**Built, step 2 (2026-12-25): `rp_app::words`**, 3,360 bytes: a letter is
typed, deleted and cut whole in every app and the shell; É, é and e are one
letter to a search ("zoe" finds "Zoë", "strasse" finds "Straße") and are
filed side by side. Each app had its own copies of typing and Delete, and
more than a dozen of those Deletes would have left half a letter. After both steps the
image is 8,348 bytes under where the winning-back began.

**Built, step 4 (2026-12-25):** the UK, German and French layouts type what
is printed on them, for USB and Bluetooth keyboards alike. An accent key waits
for its letter (`^` then `e` is ê, then a space is `^` alone, then a letter it
can't go on is both, and Backspace takes it back): 23 small pairs for every
layout, the capitals worked out (`rp_hid::keymap`).

**On-screen keyboard, 2026-12-25:** A of `mockups/accents-typing.png` (hold the
letter, its accents pop up over it, slide to one and lift), and, of the three
empty suggestion slots. Three layouts for the pick: `mockups/keyboard-again.png`
(A taller keys and no strip, B the strip holds signs when there are no words, C
four big rows, the digits by a hold). The user picked B, then asked for all three
as sizes to switch between.

**Built, step 3 (2026-12-25):** the three sizes and the accents' pop-up
(`rp_shell::keyboard`, `keys`; design-language.md "The keyboard's sizes and
accents"), in every app, Classic's Start and the shell's own fields, by the
stylus and the D-pad. What it drew is `mockups/keyboard-sizes.png`; four real
pages in every size, and with E held, as kit 21 draws them are
`mockups/keyboard-sizes-light.png` and `mockups/keyboard-sizes-dark.png`. Not
seen on the X51v.

**Built, step 5 (2026-12-25):** Weather's places, stations, conditions and
alerts keep their accents (`rp_weather::text_into`): "Zürich", not "Zurich".
Vietnamese's extra letters, which the fonts don't have, show as their plain
letter ("Hà Noi"; they were dropped).

## What changes, and where

| Part | Now | Change |
|---|---|---|
| Fonts (`rp_draw::Font`) | one byte is one letter | a letter is looked up by its number; an accented one is two pictures |
| Typing (`rp_app::Event::Char`, `rp_shell::Typed::Char`) | one byte | a whole letter; Delete takes a whole letter |
| On-screen keyboard | plain letters | accents by holding a letter (the A), three sizes |
| USB and Bluetooth keyboards | accents dropped | typed, and `^` then `e` gives ê |
| Text fields' limits | bytes | never cut in the middle of a letter |
| Stores, card files | bytes; vCard, iCalendar and Notes are UTF-8 already | read and written as they are |
| Search, sorting, matching a contact | plain letters' upper and lower case | É = é = e in a search; é sorted beside e |
| Weather's places and address search | were folded to plain letters | shown as they are |

**The apps:** Contacts, Calendar, Tasks, Notes, Music, Settings, Wireless and
Classic take typing and are each changed and tested; Calculator types no
letters; Today, Weather and Radio only show text.

## Order (each step a commit that works alone)

1. Fonts: the letters, composing, the half-byte pictures compared.
2. Text: the letter type, fields, Delete, limits, search and sorting, with
   random text tested.
3. The shell's keyboards, then one app at a time, Contacts first.
4. The USB and Bluetooth layouts give their accents (`keys.txt` has them).

Other scripts (Greek, Cyrillic, Japanese...) stay R1019: this plan's UTF-8
and lookup are what they need too.

## The choices

1. **Which letters: decided 2026-12-25, all of Europe's Latin alphabets**
   ("All of Europe"): 18,423 bytes of pictures as built.
2. **How accents are typed on screen:** mock-ups when step 3 comes.
