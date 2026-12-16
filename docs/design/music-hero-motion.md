# The Music hero's motion (R813)

The owner, 2026-12-15: "I do like the hero and the animation though, as long
as we can get it to not be choppy."

What moves: the record turning (its label is the cover, cut round), the
record sliding out of its sleeve, the needle, the meters.

## What made it choppy, found in the code (2026-12-15 night)

1. **The slide, the needle and the meters moved a step a frame.** A frame
   that came late was late and also moved no further, so a busy moment
   slowed the motion and then showed the delay. The record alone went by
   the clock.
2. **The meters' levels came with the song's state.** Asking it every frame
   cost 5,821 questions in 38 minutes (kit os-0038's log); asked once a
   second (10a5b876), the meters got new levels once a second: they jumped,
   then fell flat.

## The fix

- A player app's usual animation is a timer that moves a step, or a
  visualizer thread that copies the sound and works out its levels again.
- Ours: the motion is a function of the clock (a step each 16 ms gone,
  however many frames showed it), and the shell hands the levels the decoder
  has already worked out to the app with everything else it is told
  (`rp_app::Ctx::levels`, four bits a bar, 30 times a second). No question is
  asked and nothing is worked out twice.

**To measure on the X51v:** the hero's frame rate with a song playing, 30 fps
the floor and 60 the target, as the app opens and while it plays.
