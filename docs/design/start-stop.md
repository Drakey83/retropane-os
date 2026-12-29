# Startup and shutdown: a sound and a screen each (R860)

2026-12-18. The user picks the sounds, then the startup screen, then the
shutdown screen, one at a time.

| Part | State (2026-12-26) |
|---|---|
| Three sound pairs (P, Q, R), playable on the PC | made from measurements of the real XP and Vista sounds: [mockups/r860/sounds.html](mockups/r860/sounds.html); **the user picked Q, 2026-12-25** |
| Q in the image | built (`rp_player::tune`, 58,514 bytes of MP3 and its own decoder, no card needed); host tests, compiled for the X51v |
| The switch in Settings > Sounds & notifications; silent when muted | built, host tests only; nothing plays yet |
| Playing at startup | built: with Today's first frame, at the volume kept, to a headset only if one is already connected; not heard on the X51v yet |
| Playing at shutdown | with the shutdown screen (below) |
| The startup screen | **the user picked B, the globe, 2026-12-25**, with the Start button empty until it lands: [mockups/r860/startup.html](mockups/r860/startup.html); built, its resting picture set beside the mock-up's; not seen on the X51v yet |
| The shutdown screen | **the user picked A, the globe sets, 2026-12-25**: [mockups/r860/shutdown.html](mockups/r860/shutdown.html); built, not seen on the X51v yet |

Nothing here has run in the emulator or on the X51v.

## How the OS starts and stops today (read from the code)

- **Starting:** the loader's picture stays up until Today's first frame,
  1,690 ms after the OS began (kit 19's log on the X51v, `radiorun19`). The
  start is one straight run of work with nothing drawn in it.
- **Stopping:** the one way out is Back to loader (`leave_pass`): it saves a
  running recording, stops the music, powers the radios and the sound down,
  then saves the organizer, then hands over. Nothing is drawn.
- **There is no Restart and no power off yet**, and the shell does nothing
  with the Power button outside a game. When they come they use the same two
  calls.
- **An empty battery** shows the standby face with the light off. It gets no
  sound: the power left belongs to the saves.

## The sounds: rule 0

**2026-12-25:**, and of D to F, which were composed from memory. They were
not, and all six (A to F) are dropped.

**Found: the real ones, measured** (four files, downloaded with the yes from
the Internet Archive, items `windowsxpstartup_201910` and
`Microsoft_Windows-Vista-Default-sounds`; other people's uploads, not checked
against a Windows disc; kept out of the project):

| | XP startup | Vista startup | XP shutdown | Vista shutdown |
|---|---|---|---|---|
| Length | 4.8 s | 5.0 s, silent after 4.3 | 3.2 s | 1.4 s |
| Made of | strings swelling through three chords, a piano-like tune, deep bass | near-pure glass tones in pairs, then a held airy chord | the same as its startup, two chords | one glass chord, very high |
| When | bass steps at 1.0 and 2.1 s; a note about every 0.3 s | pairs at 0.1, 0.35, 0.7 and 1.0 s | arrival at 0.8 s | all at once |
| Sound under 150 Hz | much (-8 dB) | none to speak of (-29 dB) | much (-5 dB) | none |
| Width, side against middle | 0.68 | 1.26 | 0.70 | 0.69 |
| The end | falls about 30 dB a second from 2.6 s | holds level to 3.2 s, then falls | falls from 1.2 s | gone in 0.8 s |

G to I, the first three built from this table, the user turned down the same
day. Two causes, measured:

- **No deep bass.** XP plays an octave under its bass notes (30 to 60 Hz at
  about -19 dB against its loudness, and 60 to 125 Hz from the first quarter
  second); G had nothing at all under 60 Hz and little under 90 Hz until 2 s.
- **Tunes that went their own way.** The instruments alone don't say XP; the
  tune's gesture and rhythm do.

M to O (homages with the originals' tunes' gestures and XP's bass) the user
turned down too. Measured, the user was right: N had A and G# ringing together,
a half step apart (17 % of its clash), M and O G against G#; the real Vista's
neighbors are never nearer than a whole step. The glass also had overtones
outside its own key.

**Ours** (`tools/shell-assets/start_sounds.py`): all three from N. Every note
is one of five (E F# G# B C#), so no two are ever a half step apart; the
glass's overtones are in key; the strings keep only the overtones that fit.
Vista's times and, for P and R, its measured balance and loudness curve; the
notes are ours, nothing sampled.

| Pair | Startup | Shutdown |
|---|---|---|
| P, four steps up | glass climbing one step at a time, then its echo, 4.8 s | two steps down, 1.4 s |
| Q, with deep bass | glass over two warm, deep chords, the second one home, 4.8 s | three steps down, home, 2.4 s |
| R, leap and lift | a leap, a step back, up to the top, 4.8 s | one soft chord, 1.4 s |

Clash is the roughness between the strongest partials (Plomp and Levelt), as a
share of their sum; lower is smoother (PC, headphones):

| | Real Vista | N (refused) | P | Q | R |
|---|---|---|---|---|---|
| Clash, startup | 49 | 46 | 29 | 54 | 11 |
| Half steps ringing together | none in its five worst | A against G#, 17 % | none in its five worst | none in its five worst | none in its five worst |

Q's figure is its low chord, as in XP's (73). The one figure did not tell N
apart from Vista; the pairs that make it up did, so both are read.

These are figures only; whether they sound right is for the ears.

**The pick is Q** (2026-12-25), startup and shutdown both.

### How the Axim plays it

Kept as an MP3, which the OS's own decoder (`rp-mp3`) reads. Both sounds in
stereo, measured on the PC. "Over the cover" is the noise in its worst band
against what the sound itself hides there (a simple ear model); under 0 it is
hidden:

| Kept as | Both sounds | Noise over the cover, startup / shutdown |
|---|---|---|
| IMA ADPCM, 22,050 Hz | 161,912 bytes | +16 / +13 dB |
| IMA ADPCM, 11,025 Hz | 82,040 bytes | +21 / +18 dB |
| MP3, 48 kbit/s | 43,885 bytes | -4 / -5 dB, above 0 at times |
| **MP3, 22,050 Hz, 64 kbit/s** | **58,514 bytes** | **-7 / -8 dB, at most about 0 (95 %)** |
| MP3, 96 kbit/s | 87,771 bytes | -10 / -11 dB |

So the MP3 is smaller than any raw form and is the only one whose hiss stays
hidden. The score engine (32 partials, a few hundred bytes) can't make Q's
strings and hall; it goes if nothing else comes to use it.
`python tools/shell-assets/start_sounds.py --keep Q` writes
`shell/player/data/start.mp3` and `stop.mp3`; nothing reads them yet.

## The startup screen: three designs

Shown from the moment the OS begins until Today is ready, the 1.69 s it already
takes; then the screen gives way while Today, already there and answering
touches, comes through. It adds no wait. The same in every look: the user's look
is on the card or in flash and isn't read yet when the screen goes up.

| | At start | As Today is ready |
|---|---|---|
| A, First light | a line of light grows along a dark world's edge | the light lifts and fades, 0.7 s |
| B, The globe | the Start mark on a polished floor | it glides into the empty Start button, 0.8 s |
| C, Black glass | the shell's black glass, the mark behind it | a shine crosses and the glass clears, 0.75 s |

- **Found:** Windows, Palm and phones hold a logo with a looping bar or
  spinner, then cut or fade to the desktop.
- **Ours:** no bar, since the start has no honest measure of progress; the
  picture itself turns into the desktop, on the sound's first note.
- **Buildable:** a whole picture faded, one picture moved and scaled; the
  processor touches no pixel. 60 fps is to be measured on the X51v.
- **The mark** is one picture (today R127's D); a new logo (R1170) replaces it
  and nothing else.
- `tools/mockups/start_screens.py` draws them over the shell's own rendered
  Today pages, with the name in the OS's own letters.

**The pick is B** (2026-12-25). So the Start button is drawn without its mark
until the globe lands (0.8 s), then with it; the button answers a tap all
the while. The shutdown keeps the same rule: one globe.

## The shutdown screen: three designs

Played with Q's shutdown, 2.4 s, over the way out. The saves run first and the
screen never holds them; if they take longer, the last picture stays dark.

| | What it does |
|---|---|
| A, The globe sets | the globe leaves the Start button, grows onto the polished floor by the sound's last chord (0.62 s), its light sets, black by 2.3 s |
| B, Last light | Today goes dark; a line of light along the world's edge draws in and goes out |
| C, The glass closes | Today darkens behind black glass, a shine slides back across, black |

- **Found:** Windows shows "Shutting down" with a spinner; phones fade a logo.
- **Ours:** the start played backward, no spinner and no words to wait on.

**The pick is A** (2026-12-25).

## As built (2026-12-26): how the screens move

Not seen on the X51v yet. Every time below that isn't from a named run is
worked out, not measured.

1. **The globe** (`rp_today::globe`) is one 160-pixel picture kept packed in the
   image (`start-globe.planes`, made by `tools/shell-assets/start_art.py` from
   the Start mark's own art), shrunk and lit by the processor at each step's
   size. A new logo (R1218) replaces that file and `start_art.rs`.
2. **At start** (`image/splash.rs`) the floor goes on the video plane as soon as
   the memory is given out, and the globe, its mirror and the name are drawn
   under it. A thread of its own then lowers the floor's opacity, a register a
   refresh, for 0.4 s, while the rest of the start goes on.
3. **As Today is ready** its first frame is drawn under the floor, Start empty.
   The floor fades for 0.5 s and the globe flies into Start in 0.8 s
   (`rp_graphics::glide`): each step is made out of sight and copied into both
   pictures in the blanking, so the globe stays whole while they change over.
   The start's other work waits for those 0.8 s; a touch or a button ends the
   flight at once and is then answered.
4. **The way out** saves first: the card's log, a recording still running, the
   organizer (`system::save_all`). Then the menu closes and Today comes up, 0.8 s
   at most; if it can't settle by then the screen is left out. The globe leaves
   Start, its light sets, the screen is black by 2.3 s, and the sound's end is
   waited for 0.4 s at most.
5. **If a part can't be had** (the engine or a plane busy, no thread) it is left
   out and the log says so. The unattended test images skip the way out's screen.
6. **Room:** the globe is made in the buffer a program's file is read into
   (352 KB, unused then); the glide's pictures are in the 3D core's parameter
   memory, free while no scene is open. No new memory but a 2 KB stack.
7. **What pays for it:** the start made two wallpapers and shows one; painted the
   station's dials (156 ms, `radioshort-3`) before Today; and drew three radar
   cells no screen reads (119 ms). All three are out of the way of Today's first
   picture now.

## How they will play

1. **Startup costs no time:** the sound begins with Today's first frame, its
   notes mixed a few at a time as a reminder's chime is, the codec's start-up
   (about 150 ms) stepped so nothing waits for it. Startup is measured before
   and after on the same build.
2. **Shutdown never holds a save:** the saves go first, the sound starts
   beside the rest of the way out, and only what is left of it is waited for,
   with a limit. No sound on an empty battery.
3. **Level:** the user's own volume; nothing when muted or switched off. To a
   Bluetooth headset only if it is already connected; else the speaker or the
   wired headphones.
4. **No card needed:** the sounds are in the image.
