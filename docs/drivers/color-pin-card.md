# The 8-color test, third try: the whole picture in 8 colors, and what it saves

R136, ADR-0031 ("8 colors"). Built with `RP_EIGHT_COLORS=1 RP_CF_READ_ONLY=1` from
`claude/drivers-battery-power-14a617`. Not loaded before `emu-colors8` has passed on that very
build, and then only on the owner's yes to this test by name and his "ready". About 3 minutes.

(The first try, pin 106, is closed for good: [report](../reports/runs/2026-12-30-pin106.md).)

## Not in it (first, so nobody looks for it)

- **A finished 8-color clock.** This looks for the right setting and what it saves.
- **The standby clock's small moves**, the dimming, and every other battery saving: not to be judged here.
- **The pen, Wi-Fi or any driver's speed.**

## What it does

Register 0 at 0 gave 8 colors at half the size, turned over
([report](../reports/runs/2026-12-30-register0.md)). This one tries the values that should be the
right way up, bit 0 included: 8 seconds each, the untouched picture first. Then two of them, by
turns, for the battery's meter. No voltage, clock or supply of ours is touched.

It writes its log to the SD card and nothing to the CF card.

## What could go wrong

A setting may turn the picture dark, torn or rolling until the next turn, 8 seconds. Not every bit
is known, so lasting harm is unlikely but can't be ruled out. The setting can't be read back: if the
picture stays odd, only the power fully off puts it back for sure. **If the screen stays dark for more
than 20 seconds, or anything smells or feels hot: press reset**, and take the battery out if it still
looks wrong. If Dell's restore question comes up, press Mail, which means No. Never Contacts.

## Steps

| | Do | Look for |
|---|---|---|
| 1 | Say "ready"; it loads in the dock | RetroPane's usual screen, **no color bars yet** |
| 2 | Start filming. After about 20 s, lift it out of the dock and lay it down | color bars, a big number under them, changing every 8 s |
| 3 | Film just over two minutes, the whole screen in view | numbers 0 to 6 once each, then 1 and 2 by turns. **On which number is the whole picture there with "8 COLORS" in white?** |
| 4 | The screen goes dark for 2 s and comes back | put it back in the dock |

## What each answer means

| Seen | Then |
|---|---|
| 1 looks like 0, and 2 has the words in white | as computed; the meter's figures for 1 and 2 are the saving |
| The words on another number | that one is the setting; its saving is measured in a run of its own |
| No whole picture on any | the size or the start value is not these bits; what is seen tells the next |
