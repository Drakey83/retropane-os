# What moves, and when (finding 43, picked 2026-12-27)

Settings > Motion has three positions. What decides is **who started the
movement**, never how big it is.

| Who started it | Examples | Full | Calm | None |
|---|---|---|---|---|
| **A job**: the movement is what was asked for | a film, a game, a song's progress, lyrics, the radar when played, anything dragged | moves | moves | moves |
| **A hand**: the answer to a touch or a button | an app opening, a card turning, the carousel, a menu, a page sliding | moves | moves | at once |
| **Itself**: nobody asked just now | the live weather, glints, a moving background | moves, and rests after a minute | still | still |

1. What does a job always moves.
2. Only the user changes the setting. No look, app or mode changes it, and no
   look has a default of its own (this replaces the build where each look kept
   its own: finding 36).
3. Every app follows the same rule, new ones too, and a check holds them to it.
4. Settings says what each position does in plain words.

**The rest.** In Full, what moves by itself rests after about a minute without
a touch or a button, and goes on at the next one. It slows to a stop and starts
again softly; it never jumps and is never swapped for a still picture. At rest
nothing is drawn, so the clock can drop: what that saves is to be measured on
the X51v, before and after.

## In the code

One question, asked by everything that moves:
`rp_app::system::Motion::moves(Cause)`, with `Cause::Job`, `Cause::Hand` or
`Cause::Itself`. Nothing compares the setting itself; a test reads the sources
and fails on a comparison outside that one function and Settings' own page.

## What others do, and why this is better

Phones have one switch, "reduce motion", which mostly swaps slides for fades
and leaves each app to obey it or not. Windows Mobile had none. Here there are
three positions with one meaning each, the system asks the question for every
app, and what moves by itself also stops by itself, which costs nothing to look
at and saves the battery.
