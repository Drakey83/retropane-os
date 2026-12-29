# The two tests, measure by measure (2026-12-28)

Every measure of the 27 records that is not settled, and where it is measured: the RetroPane test
(`images/drivertest`, `grouptest.rs`), the Windows Mobile test (`rp-wmgroup`), or why it can't be here.
"Held" means that side already has a figure from the same test. The card: [visit-card.md](visit-card.md).

| Measure | RetroPane test | Windows Mobile test | The same way? |
|---|---|---|---|
| 3d.small-triangles | 20 frames of 2,000, three times | held | The same corners. Dell's is the calls' time, so the real one can only be longer |
| backlight.dimmest, backlight.steps | the slider 100% to 2%, the register counted by the log itself | held | Both read the light's register |
| bluetooth.search, bluetooth.connect | logged by the OS | the taps on a bar | No: a tap is about half a second late. A gap smaller than that settles nothing |
| bluetooth.sound-skips | one minute of a song, counted by ear | the same, counted by ear | Yes: the same headset, place and song |
| bluetooth.range | the same song, steps walked until it breaks up | the same | Yes, in the same room on the same day |
| bluetooth.idle-current | off, then on, out of the dock | held | Dell's was read with the light off, ours with it on; the difference is what counts |
| buttons.misses | 40 quick presses | held | Yes |
| notices.delay | the dock's line to the system knowing | the same line to the system's status | Yes for the dock. The lock tab, which the record names, is not in |
| radio-button.off | eight presses, from the press to both supplies off | three rounds, the same two ends | Yes |
| sd.file-write | 4 MB, three rounds, by DMA | 4 MB, eight times | Yes, both through to the card |
| sound.cpu | the mixer's own time, three rounds | held | Not quite: Dell's counts interrupts and switches too, which favors ours; said in the record |
| sound.underruns | 20 s beside a busy program | held | Yes; ours makes its sound as it plays, which is more work |
| switches.hold | 20 presses under Hold | the same | Yes |
| touch.jitter, touch.accuracy, touch.rate | three holds, ten crosses, circles | held | Yes, the same screens |
| video.cpu | the film `clip`, its share logged | held | Yes, the same film |
| video.decode | the film's pictures and their time, logged | Dell's decoder flat out | Not yet: Dell's way also shows each picture. The screen's time is added to ours before anything is said |
| wifi.send, wifi.join | six rounds, three joins | three rounds, three joins | Dell's counts what was queued, ours what was acknowledged, which is harder on ours |
| wifi.idle-current | joined and idle, out of the dock | the same, out of the dock | Yes at the same brightness; both log the light |
| flash.read | not in: `rp-flashlook` isn't cleared to run | Windows Mobile's own files | Dell's half alone |
| wifi.receive | the PC's datagrams | not in: a guest network keeps the PC out | Ours alone |

## In neither, and why

| Measure | Why |
|---|---|
| 3d.triangles | Dell's draws return before the chip is done, so there is no fair time for the user's |
| battery.idle-current, battery.still-dark | the battery work's own loads, with the lower voltage and the light off |
| battery.gauge-error | a full drain on each system |
| clocks.sleep-late, threads.switch | Dell's is an ordinary program's; ours can't sleep or start a thread until old programs run (R1335) |
| clocks.wake | our sleep has never run; after the standby and full-sleep steps |
| display.tears | no safe way to read Dell's; the last one was withdrawn |
| infrared.beam | needs a second device |
| lights.delay | the light's control is not shown yet (steps 16 to 18) |
| rtc.drift | days of use |
| serial.speed, usb-host.connect, vga.refresh | no hardware here |
| usb-pc.to-pc, usb-pc.from-pc | hung on 2026-12-26; back with its own yes once its check passes |
