//! `cargo xtask <command>`: one entry point for every build, check and test,
//! used identically by developers and CI.

#![forbid(unsafe_code)]

mod adrs;
mod app_frame_mockups;
mod app_mockups;
mod appskit;
mod builds;
mod calib;
mod callers;
mod campaign;
mod capture;
mod capture_film;
mod cc;
mod classic_mockups;
#[cfg(test)]
mod conformance;
mod day_mockups;
mod design_v3;
mod deskicons;
mod devdb;
mod devlock;
mod draw;
mod drivers;
mod emu;
mod eol;
#[cfg(test)]
mod files_art;
#[cfg(test)]
mod files_look;
mod files_pages;
mod frames;
mod g7;
mod games_mockups;
mod gate;
mod hl_mockups;
mod hlbot;
mod hldemo;
mod hlprep;
mod hlroute;
mod hltape;
mod kit23_mockups;
#[cfg(test)]
mod legacysync_look;
mod localart;
mod lookcheck;
mod measure;
mod menu_fit_mockups;
mod menu_mockups;
mod module;
mod motion;
mod motion_cost;
mod music_mockups;
mod mutants;
mod osbuild;
mod parity_walk;
mod perf;
mod picks;
mod picks_mockups;
mod picture_mockups;
mod pim_mockups;
mod policy;
mod profile;
mod radiorom;
mod radioseed;
#[cfg(test)]
mod readcheck;
mod reminders;
mod ring_pages_mockups;
mod rplog;
mod sampled;
mod screen;
mod sdkit;
mod serve;
mod settings_place_mockups;
mod size;
mod smoke;
mod spot;
mod stacks;
mod switcher_mockups;
mod symbols;
mod sync_mockups;
mod taframe;
#[cfg(test)]
mod taglines;
mod trace;
mod typing;
mod ui_preview;
mod usb;
mod usbbench;
mod userimg;
mod volume_mockups;
mod vpn_mockups;
mod wallpacks;
mod widget_mockups;
mod xash;
mod xashkit;
mod xashpc;

use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

use policy::{DepKind, Placement};
use serde_json::Value;

pub(crate) const TARGET_SPEC: &str = "targets/armv5te-x51v-none-eabi.json";

/// Where cargo puts the X51v's release builds: under `CARGO_TARGET_DIR` when
/// it is set (relative to the workspace, as cargo takes it), else the
/// workspace's `target`. Every image path goes through here: one built
/// elsewhere and read from `target` is a stale image, measured and run
/// without a word (2026-10-24: `emu-storfast` ran an old `rp-storfast`).
pub(crate) fn arm_release(root: &Path) -> PathBuf {
    target_dir(root).join("armv5te-x51v-none-eabi/release")
}

/// Cargo's build folder: `CARGO_TARGET_DIR` when it is set (relative to the
/// workspace, as cargo takes it), else the workspace's `target`. Every
/// path to a build cargo made without `--target-dir` starts here (the Thumb
/// images were copied from `target` too: `emu-cf` ran an old loader,
/// 2026-10-24).
pub(crate) fn target_dir(root: &Path) -> PathBuf {
    std::env::var_os("CARGO_TARGET_DIR")
        .filter(|d| !d.is_empty())
        .map_or_else(|| root.join("target"), |d| root.join(d))
}
/// The Thumb variant of the target (ADR-0015: cold code as Thumb).
pub(crate) const THUMB_TARGET_SPEC: &str = "targets/thumbv5te-x51v-none-eabi.json";
/// Images built as Thumb (ADR-0015); empty it to go back to all-ARM.
const THUMB_IMAGES: &[&str] = &["rp-loader", "rp-today"];
/// The target `image` ships as, and the folder its ELF lands in: every
/// build of it, a check's or a measurement's too, asks here, so none tests
/// other machine code than ships (until 2026-12-26 each check's rp-today was
/// ARM code, 570 KB larger than the kit's Thumb).
pub(crate) fn target_of(image: &str) -> (&'static str, &'static str) {
    if THUMB_IMAGES.contains(&image) {
        (THUMB_TARGET_SPEC, "thumbv5te-x51v-none-eabi")
    } else {
        (TARGET_SPEC, "armv5te-x51v-none-eabi")
    }
}
/// Images built with frame pointers (ADR-0001, "The crash-screen backtrace
/// is mode-dependent"): their crash report walks the frame chain
/// (hal/pxa27x/src/backtrace.rs). Every other image is may-omit, has no
/// walker and says so. Emptying it puts every image back to may-omit. ARM
/// code only: a Thumb image's frame pointer is r7 and calls between ARM and
/// Thumb break the chain (`cross` refuses an image in both lists).
pub(crate) const FRAME_POINTER_IMAGES: &[&str] = &["rp-crash"];
/// What a frame-pointer image is built with: frame pointers in the whole
/// build (`core` and `compiler_builtins` too, `-Zbuild-std` builds them
/// with these flags, so the chain is unbroken) and the walker compiled in.
const FRAME_POINTER_FLAGS: &str =
    "-C force-frame-pointers=yes --cfg rp_frame_pointers -Zlocation-detail=none";
/// The X51v targets' own flags (`.cargo/config.toml`), given again wherever
/// a build sets RUSTFLAGS, which replaces them: no panic places in the
/// image, the crash's `CALLS` line named on the PC (os-slim-2026-12-21.md
/// F2, F4: `cargo xtask symbols`).
pub(crate) const TARGET_FLAGS: &str = "-Zlocation-detail=none";

/// Sets up a cargo build of `image` into target folder `dir`: for a
/// frame-pointer image ([`FRAME_POINTER_IMAGES`]) its flags, and a folder of
/// its own inside `dir` (the flags rebuild everything, `core` included, so
/// it never shares a folder with a may-omit build). Returns the target
/// folder to build into. Every image build goes through it (`cross`, the
/// emulator's variants, `perf`, `codegen-variant`). `RP_MAY_OMIT=1` builds
/// a listed image may-omit anyway: the X51v check of a may-omit crash
/// report (`RP_MAY_OMIT=1 cargo xtask codegen-variant rp-crash may-omit`).
pub(crate) fn frame_pointer_build(cmd: &mut Command, image: &str, dir: &str) -> String {
    let may_omit = std::env::var_os("RP_MAY_OMIT").is_some_and(|v| v == "1");
    if FRAME_POINTER_IMAGES.contains(&image) && !may_omit {
        cmd.env("RUSTFLAGS", FRAME_POINTER_FLAGS);
        format!("{dir}/frame-pointers")
    } else {
        dir.to_string()
    }
}

const USAGE: &str = "\
usage: cargo xtask <command>

commands:
  ci        everything CI runs: eol, fmt, clippy, lint, gate, reminders, drivers, adrs, test, cross
  eol       no tracked file with CRLF line endings in the working tree
  drivers   every driver's record against Dell's (docs/drivers), its proof checked
  picks     his design picks (docs/design/picks.md): which this code has,
            which wait; os-build --stage refuses a kit that lacks one
  reminders the reminders list (docs/reminders.md) checked, the open count printed
  fmt       check formatting
  clippy    lint all crates (warnings are errors)
  lint      architecture policy: layering and unsafe rules (DESIGN.md §3.1)
  test      host unit tests
  cross     build every OS crate for the X51v (ARMv5TE)
  stacks    every image again with the compiler's frame sizes (target-stack):
            no frame of 4 KB or more but main's, the deepest call path
            under 75% of the image's stack (docs/design/weather-rule0.md P6)
  scope     Rule 0 reaches the build: each app's build list (docs/design/
            app-scope.md) covers its plan, nothing pending or unblocked-later
  coverage  host test coverage (needs cargo-llvm-cov), 80% line floor
  gate      count the performance gate's checklist lines (docs/ROADMAP.md)
  adrs      the ADR index (docs/adr/README.md) must match the records
  adr-index write the ADR index from the records
  symbols   a crash report's addresses as functions and source lines:
            `symbols <image | elf> <addr...>` (its CHAIN or CALLS line as it is, the fault address)
  draw      `draw LOG...`: what the OS drew in each state by its card logs, beside
            Windows Mobile's (R659); fails when a state draws more or a part
            was left on
  perf      the performance ratchet on the docked X51v: the device suite against
            docs/perf-floors.md (`--update` ratchets faster floors down;
            `perf noise N` sets every floor and tolerance from N runs;
            `perf refloor N` from the newest N saved ones)
  emu       boot the bring-up, probe, kernel, threads, first-light and USB images
            in the emulator
            (downloads it if needed)
  qemu      build the emulator locally in WSL from ../retropane-qemu (fast loop)
  apps-kit  the organiser apps' device test kit (target/apps-kit): the
            image with the chime at 5%, the test files read back by the
            device's parsers, the numbered steps (--stage: put the files on
            the card and in the PC's Documents folder, RetroPane: a device
            action, on a go)
  sdkit     SD card kit for the real X51v: HaRET + raw image (target/sdkit)
            (--serve: also serve it over Wi-Fi for the device's browser)
  axim      who is using the docked Axim, if anyone: every command that
            talks to it holds a machine-wide lock for its whole run, and
            waits while another holds it (--no-wait, or RP_AXIM_NO_WAIT=1:
            fail at once instead; RP_AXIM_WHO=<label> names the holder)
  net       the dock's dev-only relay (R132, audit C95): answers a running
            image's Tempest request with the forecast for local/tempest-key.txt;
            `net --wait <secs>` serves the OS's port a whole session
            (`net --mine`: this checkout's relay instead of LegacySync's own,
            which steps aside and takes the dock back when it ends; R1141)
  home      RetroPane (a development image) back to the loader from the PC
  usb     talk to an X51v running the USB link test (target/sdkit/usb) over
            its sync cable: find the COM port, check the banner and echo
  codegen-variant <image> <label> <--config ...>...
            build a measurement variant of an image with other build
            settings (e.g. 'profile.release.package.rp-probe.opt-level=3')
            into target/variants/<label>/, its .bin beside it, for
            `load <file.bin>`; size reported against the budget, not
            enforced (never shipped: the gate's C9 comparisons)
  load      send an image (name, e.g. rp-probe, or a .bin) to an X51v running
            the resident loader (target/sdkit/loader) over USB; `load kit`
            sends the staged kit's own OS image, with no second build
            (--setup: create the admin task that lets it re-find the Axim
            after each run without a cable replug; one UAC prompt, once)
  usbbench  USB throughput through the loader (docs/perf.md, item 74):
            `usbbench [serial|drive|all] [runs]`; a bad-CRC image frame and a
            16 MiB unbuffered file written, read back and compared on the card;
            `usbbench trial [loader image] [runs]` tries a new loader from RAM
            (probe + benches), then loads the card's loader back
  devdb     pack the device lists inside the OS (controllers, Bluetooth and
            USB work-arounds, keyboard layouts) from local/dl and
            services/devdb/lists into services/devdb/data
  put       write a file to the X51v's SD card over USB through the resident
            loader (ADR-0013): cargo xtask put <file> [name on the card]
  install   put the kit's loader, HaRET and scripts on the card the same way
            (replaces the files already there; run cargo xtask sdkit first);
            `install cf` puts them in the CF card's RetroPane folder instead
            (through the loader, as the PC may not change them; each file
            read back and compared)
  drive     the SD and CF cards as drives on the PC (ADR-0014): writable by
            default except their boot files; `drive ro` makes them read-only,
            `drive rw` writable again,
            `drive off`/`drive on` withdraws/offers the card (an empty reader
            to the PC), `drive status` reports counters and the last card error
  backlight the X51v's backlight through the loader: `backlight` reports
            it, `backlight <0-100>` fades to that level (perceptual percent)
  card      card diagnostics through the loader: `card scan <lba> <count>`
            reads blocks one by one, reports failures and the slowest read;
            `card scrub <lba>` rewrites a weak first-FAT sector in place,
            verified against its mirror in the second FAT; `card repair
            <lba>` restores a damaged one from the mirror (only when the
            first copy's differing entries are invalid); `card check`
            checks the file system read-only (FAT32 or exFAT); `card dma` reports
            the SD DMA self-test, `card dma writes` lets writes use DMA
  ls        list a folder on the card through the loader (read-only)
  get       `get <file> [local name]`: copy a file from the card, CRC
            checked end to end; never overwrites a local file
  rm        delete a file or empty folder on the card through the loader
            (crash-safe; the files the device boots from are refused)
  card layout <sd|cf>: the card's partition, file system, clusters and
            alignment, read-only (through `cargo xtask card`)
  hash      `hash <file>`: its size, CRC-32 and SHA-256, read on the device
            (no data over USB); `get` checks big files with it, in ranges
  format    `format <sd|cf> <auto|fat12|fat16|fat32|exfat>`: formats a card on
            the device; prints the plan unless --yes; boot files and icon kept
  cf        identify the CompactFlash card through the loader (read-only;
            then it is the drive's second unit); `cf log`: READY changes,
            attach and drop times; `cf soft`: no hardware reset (diagnostics)
  stack     the loader's deepest stack use so far, of its size (quality
            audit C83: the CF attach's timing searches overflowed it once)
  log       the last image's run log again, from the loader (for a log
            lost on the way back; `load` asks for it by itself)
  cardlog   `cardlog [image] [number]`: a run's log kept on the cards as
            the run went (one of 32 files rplog/log-SS.txt reused in turn,
            which run each holds in rplog/index.txt; every run the loader
            starts; the SD card's part and the CF card's joined): the
            newest, or the one numbered; it survives hangs, watchdog and
            soft resets; saved under local/cardlog/; ends with its motion
            verdict (R562)
  cardlog-files  `cardlog-files <name.txt> <SD part> <CF part>`: the same
            from two slot files copied off the cards (drive mode: the
            loader sends no files then)
  img-get   `img-get <card.img> <path> <out>`: a file copied out of an
            emulator card image (a run's rplog/ log, a recording)
  motion    `motion <log>`: a saved run log's movements graded against
            interaction.md's targets (60 fps under the finger, 30 the
            floor); fails when any missed
  cpld      the CPLD's registers as the loader found them at start-up
            (read-only diagnostics)
  handoff   which DMA channels the loader's start found running, how long
            it waited for it to stop, and its boot time
  board     what the loader's start did with the board record (quality
            audit C39/C57): recorded, put back, or still differing
  trace    the last program's trace ring (thread switches, faults,
            calls...) from the loader, as a timeline (item 54)
  g7-frame  [capture] [log] [out]: Dell's divide-1 frame out of rp-wmprobe
            v4's capture, for rp-glesfeat G7 (defaults local/rp-wmprobe-div1-vram.bin,
            local/rp-wmprobe-7.txt, local/g7-dell-frame.bin)
  wmbench   build the stock Windows Mobile baseline program (tools/wmbench:
            run by hand under WM; it writes rp-wm-baseline.txt next to itself)
  reboot-wm reset the X51v back into Windows Mobile the way its own
            reboot does (GPIO99; item 64, not yet tried on the device)
  tone     the audio check: loads rp-tone (440 Hz to the speaker or the
            headphones, then waits 15 s for the jack to change; the run log
            names the output and the CPU's busy share)
  audio-s1  audio service step S1 (ADR-0032), a guided run with the
            owner listening: loads rp-audio-s1 (44.1 kHz, the jack while up
            and while down, the I2S restart guard)
  audio-s2  audio service step S2 (ADR-0032), the mixer, a guided run
            with the owner listening: loads rp-audio-s2 (two rates, taps,
            the tune with and without clicks, old-game rates, the limiter
            and the speaker filter A/B)
  device-check  the read-only checks waiting for the device, in one run
            (drive, SD DMA, backlight, the unscanned card blocks), report
            in target/device-check.txt; --with-owner adds CF (the tone:
            `cargo xtask tone`)
  emu-picture  only the rp-picture check (a UI concept on screen, then
            back to the loader): run it before `load rp-picture`
  emu-blend-scale rp-blend's P9 scaler steps (RP_BLEND_SCALE): each step up,
            the scaler registers read back as written, put back
  emu-blend-filter rp-blend's P9d filter steps (RP_BLEND_FILTER): the scaler
            and its computed filters read back as written, put back
  emu-blend-p10g rp-blend's P10g (RP_BLEND_KEYS=3), P10h (RP_BLEND_STREAM)
            and P10i (RP_BLEND_SIGS) run to their ends without a crash,
            the display put back
  emu-mved-r618 rp-mved's S6 fifth run (RP_MVED_S6=5) and S8 (RP_MVED_S8)
            run to their ends without a crash, the unit put back
  emu-blend only the rp-blend check (plane blending, three stages
            pixel-exact): run it before `load rp-blend`
  cc        the C compiler and C library for the X51v, ready (the pinned
            Clang and picolibc: downloaded by their hashes on first use,
            467 MB; xtask/src/cc.rs)
  xash-eval  the Half-Life port's evaluation build: Xash3D FWGS and the
            Half-Life SDK (target/ports-src, fetched by hand) compiled
            for the X51v, each part's size and what the port layer
            still lacks (xtask/src/xash.rs)
  xash-modules  the Half-Life port as it runs (ADR-0039): its three module
            files linked at their addresses against the module runner
            (ports/runner), which is built to keep exactly the names
            they import; sizes and counts (xtask/src/module.rs)
  xash-os   the same modules for Half-Life under the OS (os-build.md
            O4c-6): linked for Game Mode's pool against the runner's
            user build, and the runner packaged as the PE the shell
            starts (target/xash-modules-os); with the game's files, the
            OS card's rp-xash for play (target/xash-os-card)
  os-build  the OS for the card (os-build.md O1): target/os/card and its
            manifest. --stage <drive>: copied onto a card in the PC's
            reader, its cache written out, compared (refused if it has
            none of a thing the card's last kit carried, unless named:
            --without <thing>, R1148); --check <drive>
  emu-xash  those modules on a card in the emulator under the runner (a
            test image): the engine must say its own start-up lines and
            stop with its own message (the card has no game files);
            with RETROPANE_HL_FILES=<the folder holding valve> the card
            gets the game's files too and the run is shown, not checked
            (RETROPANE_XASH_UNTIL, RETROPANE_XASH_SECS; RETROPANE_XASH_SKIP
            leaves files off the card by a part of their path); the
            menu's background is made for the screen on the way
            (xtask/src/hlprep.rs) and the engine's 30th frame comes back
            as target/xash-modules/frame.png
  hl-tape record [map|from:N] [secs] | check [N|N,M,..] | play [N] | emu [secs]  the play-through taped
            map by map and replayed exactly (docs/research/hl-taped-run.md)
  hl-bot [map] [secs] the campaign bot plays from a map on the PC build
            (R737; its lines in local/runs/hl-bot.txt)
  card-check <image>  a card image's file system checked read-only by
            the OS's own checker (rp_fat): files, lost clusters, chains
            cross-linked or broken, sizes that don't match their chains
  hl-bot-map [log]  the bot's walk drawn on each map it visited, from
            above (K13): floors grey, his places white, put-ons red;
            from a bot or tape run's lines (default the live hl-bot log)
            into local/runs/bot-map/NN-map.png
  hl-demo-routes [folder]  the bot taught by a speedrun (R782): the
            run's GoldSrc demos (default local/hl-demos/pack) read as data,
            each map's path given to the bot where it leads to the full
            game's next map from the route's entry to its exit, into
            target/hl-route/rpbot-demo.txt; the summary into
            docs/reports/hl-campaign/demo-routes.md
  hl-route [map ...]  the campaign bot's routes (R737): each campaign
            map's way from its entry to its exit, worked from its
            collision hulls and trigger chains, into target/hl-route;
            the summary into docs/reports/hl-campaign/routes.md
  hl-campaign build | run <tape> [tape ...] | report  the whole-campaign
            test (R734): the bench runner and modules (its own files in
            rp-bench), the owner's taped play replayed and timed on the
            X51v, the report into docs/reports/hl-campaign/<kit>.md;
            bot [map]: the campaign bot's whole game on the X51v (K13),
            in rp-bench/game, taped as rp-xash/k13bot.rpin
  xash-profile [samples.bin] [elf folder]  where a run of the port
            runner spent its time: the samples it wrote with -rpsample
            (the kit's run does; `cargo xtask get rp-xash/samples.bin
            target/xash-kit/samples.bin` after a device run) named against
            the kit's own ELFs (target/xash-kit/elf), by the run's steps,
            with the callers of the float and copy helpers
            (xtask/src/sampled.rs, R285)
  emu-chello  the first C program (rp-port-hello: printf, the heap, software
            floats, the maths library, checked by itself) in the emulator
  emu-mbx   only the GPU check (rp-mbx: fills by the emulated MBX 2D
            engine, edges exact): run it before `load rp-mbx`
  emu-mbx-blend  only the blend and display-event probe (rp-mbx-blend:
            every stage runs, state put back): run it before `load rp-mbx-blend`
  emu-glesfeat the alpha test, depth 'less' and grey textures (rp-glesfeat:
            every case runs and returns): run it before `load rp-glesfeat`
  emu-mbx3d the 3D core's first-triangle test (rp-mbx3d: runs and returns;
            the 3D core isn't modelled): run it before `load rp-mbx3d`
  emu-unplug only the USB disconnect hunt's safety check (rp-unplug: every
            candidate tried and undone, back at the loader): run it before
            `load rp-unplug`
  emu-mbx3d-api  the 3D renderer's device test (rp-mbx3d-api: every frame
            refused safely, the 3D core isn't modelled; back on a button):
            run it before `load rp-mbx3d-api`
  emu-tabench the performance gate's P4 (rp-tabench: the CPU binner drawn
            repeatably on the modelled 3D core, every TA way through the
            fork's TA drawing exactly the binner's picture; back on a button): run it before
            `load rp-tabench`
  emu-cs3bus the 2700G bus-timing experiment (rp-cs3bus: every step and
            the soak run, MSC1 put back): run it before `load rp-cs3bus`
  emu-cpldbus the CPLD bus-timing test (rp-cpldbus: every read step run,
            MSC2 put back): run it before `load rp-cpldbus`
  emu-gpubench  the GPU measuring run for the 3D compositor proposal
            (rp-gpubench run A and every RP_GPUBENCH_* run, run P's target
            formats included: every stage runs, memory given back, each
            returns): run it before `load rp-gpubench`
  emu-mved  the video decoder's first test (rp-mved: runs, times out
            safely, returns; the decoder isn't modelled): before `load rp-mved`
  emu-noise the RNG noise-source measurement (rp-noise, ADR-0029: every
            source collected and saved to the card; plumbing only, the
            emulator's timing is the PC's): run it before `load rp-noise`
  emu-clocks the clocks test (rp-clocks: every operating point visited,
            the clocks and voltage put back): run it before `load rp-clocks`
  ui-preview the shell's screens drawn on the PC by the image's own shell and 2D
            renderer code: PNGs and an index page in target/ui-preview/
  motion-cost Calendar's motion (the week strip, the zooms) frame by frame
            through the shell, the app and the 2D engine's model, each frame
            priced from the engine's measured rates against the 33 ms rule
  emu-today the shell's Today screen (ADR-0021): pixel-exact, a tap on
            Start opens the menu, Back to loader returns with latencies
  emu-apps  the organiser's app programs (version 2) on the image: each
            read from the card, loaded, hosted, its screen pixel-exact
            against the PC's model; then the lists' drags (emu-lists)
  emu-lists Contacts', Music's Songs' and Videos' lists, longer than their
            page on a made card, dragged slowly and flicked: each list's
            frames by the 3D core and by the 2D path with each reason's
            count, each movement's rate and worst frame
  emu-videos  Videos (R1111): a film opened from the list on the card,
            sought, shown full and left again, the decoder's twin drawing
  emu-drivertest  run 2's touch and button parts (R1151) in Calculator's
            place, done as the owner will do them
  emu-usb-speed  the plain USB transfer Windows Mobile was timed with
            (R1151), answered by rp-usb built with RP_USB_LINK=1
  drivertest on|off  that program put in Calculator's place on the X51v's
            card (its loader up), or Calculator put back
  emu-game  Game Mode from the shell (os-build.md O4b): Classic's Half-Life
            icon runs the probe game as the one user process, the shell's
            RAM frozen and thawed; the probe's checks and the screen after.
            --cf: a CF card in too (R788): the swap file made on it, the
            store out to it and back for both games
            --hang: a game that stops answering, the question over it
            answered Wait by the D-pad, then Close game by the stylus.
            --swap: the SD card changed for another with the desktop up and
            during a game (R1168): the other left to the byte, the first
            taken up again
            --ce: a Windows CE program of our own on the Windows Mobile
            personality (ADR-0043), in the build that has it
            --ce-old <folder> <program> <seconds> [presses] [--rec]: an old
              program from this PC, twice (first: --ce-old-build); --rec:
              once, recorded, the recording kept in target/capture/old
            --ce-other: another game with that program named on the card:
            it gets none of its files
            --xash: the real game (O4c-8), built by xash-os, on a card with
            RETROPANE_HL_FILES' valve: its first map played, its clean end
            --xash --maps a,b,c: each map in turn in Game Mode's own heap
            (R995), its peak use against the heap said; a refusal fails it
            --xash --rec: the recorder on through the game (R570): Power
            held 3 s asks the game to end, its demo closed whole, the
            recording replayed and matched with the screens around it
  rec-video <recording.rpcap> [--dems <folder>] [--out <video.avi or .mp4>]
            [--fps <n>]: the screen recording made a video with each
            game's span played (R570 b): its demo run in the emulator
            through the X51v image frame by frame, put in at its mark
  emu-happy the OS's happy path (os-build.md O7): the OS build's card
            started by the loader with no PC, the six apps, a wallpaper,
            Classic, Half-Life in Game Mode and back, Modern again; a glass
            slider moved on System and every card's face taken again (R560)
  emu-covers  covers decoded once, ever (R1067): the OS started twice on one
            card of songs with covers, none read or decoded the second time
  emu-lyrics  a song's synced lyrics rolling (R1064): paused, Calendar over
            them and back, a seek, a new song; the motion verdict on its log
  emu-files   File Explorer (R1352): both cards' folders by stylus and D-pad,
            a file opened in each app, a card pulled, in both looks
  emu-press   a program read on the press into its own memory (R1189): held,
            tapped, by its button, slid off, the card pulled under it
  emu-radio   a station played on the emulator over the dock's relay (R1061):
            a card song, a station from the dial, Pause, each screen kept
            --lists: a card without the station lists: read from the
            directory and saved by the image, the card checked after (R1162)
            --late: a forecast answered after 23 s: passed over, the next
            question given its own answer
            (with RP_TODAY_RADIO_NO_CARD=1 its radio is told no card is in)
  emu-legacysync  the X51v's screen shown live by LegacySync's own code
            (R827)
  emu-link-speed  the link's speed test over the emulated dock against
            LegacySync's own server (R1165; RP_TODAY_LINK_SPEED=1)
  emu-radio-lists  the installed set's station list read and searched by
            the image, timed beside the card's catalog (R1121;
            RP_TODAY_RADIO_TIME=1, RP_SEED_BODY=<the directory's answer>)
  worktree-remove <path>  a git worktree removed with its local/ art
            links unlinked first, so the main checkout's art survives (R591)
  rec-replay <file.rpcap>  a kept recording replayed on the PC, every
            screen it shows written with its time to target/emulator/rec-dump
  emu-rec   the screen recorder on the image (R554): RECORD SCREEN, a walk
            through Today, Weather's pages, Start and Calendar, STOP; the
            card's recording replayed by LegacySync, every screen shown
  emu-os-cards  both cards on the PC while the OS runs in the dock (the
                images as built: run cross first)
  emu-dock-clock  the dock link from the PC's side (R572): rp-today over the
            emulated cable, every RPNET PING answered with the PC's time
            as relay-start does; the image must take it (its clock line)
  emu-radar-loop  R1180: Radar with a dock's 13 rain frames and kit 20's 48 band
            slots: it plays untouched and in step, its key pauses and plays
            it, and it plays again when opened again
  emu-dark   [judge] R659: the screen put out and on by the power button at
              every stage of the way, silent and with a song, and a song
              minutes in the dark, every saving on
  emu-clock  [apps|alarm] R136: the standby clock over an open app off the
            dock: a station in Music, a film held up, an alarm due under it;
            each waking touch timed, landing to picture
  emu-wakes  [build|sky] R659: how often the OS wakes with nothing to do, a
            finger read and a button seen, before the fix and now; then with
            rain on Today, which may wake nothing behind the standby clock
  emu-savings [build] R659: a start cut off with the battery's savings on comes up the next time without them
  emu-clocksoak [build] R1495: the standby clock in the panel's 8 colors in and out by itself for
            12 minutes, the very image the docked X51v runs
  emu-colors8 [build] R136: the search for the panel's 8-color mode run through, every word once
  emu-draws  [build|no-volts|short|radios|sky] R659: the whole OS's battery run through all its states, each
            with its own savings on, on a played battery
  emu-volts  [21|22|23|24|25|26|27|104|104-21...] R659: the OS at Dell's voltage for 208 MHz under
            the standby clock; a faster clock, a crash, a hang and dead pins
            while it is low; `104`: the same at his 104 MHz (PC only)
  emu-still  [bites|alarm|walk|radar|videos] R659: the 2700G asleep on every still
            screen, its window closed to the processor meanwhile and its
            memory summed: Today, rolling lyrics, a touch, Radar, a film
  emu-runout  R707: the battery running out under a song: a sag that
            recovers, the saving, the end at empty, the dock
  emu-typing  R1140: the typing field on the OS's own keyboard, in Songs'
            search, a contact's name and a note's title, both looks
  emu-buttons  R1151: buttons tapped while three apps open: none may be lost
  emu-buttons-slow  R1151: quick taps on a slowed processor, the ones kept
            counted off the screen: the check that shows a tap lost in a pass
  emu-today-look  R185's look check unattended: the image taps its way
            through Appearance three times round, every page judged light or
            dark from the pixels the display shows (also part of emu-today)
  emu-today-motion  R777's motion replay with the paging test's small
            store (K10) in the emulator: the run must come back to the loader
  parity-walk  R689's parity walk (xtask/src/parity-walk.txt): every
            organiser app worked by its words, the keyboard and the D-pad;
            the recording and the parity rows its log must name
  emu-parity  that recording on the image in the emulator: passes when the
            log names every row
  emu-today-tear  Today judging its own refreshes (R610) through the tear
            replay in the emulator: openings ended part-way, the looks' fades
  tear-replay  that replay for the X51v, into target/tear-taps.txt
  look-replay  makes the look check's tap recordings from the shell's
            layout (target/look-check-taps.txt for the X51v, -emu.txt)
  smoke-grade <log>  K14: an unattended X51v run's card log graded, each
            failure ever found (dropped log bytes, the speaker's ring
            refused, the sound test, a crash) a PASS or FAIL line
  fix-replay R914/R922's unattended run into target/fix-taps.txt: Weather
            light at rest (the word probe), Calendar's Agenda (the foot probe)
  radio-replay <station>:<seconds>,...  the radio with no one at the X51v:
            Popular's stations by their place on the dial, each played that
            long at the test level, into target/radio-taps.txt
  film-replay  R1111's walk through Videos (films played, sought, shown
            full, left and opened again) as a recording rp-today replays
  games-replay  the Games page opened, its games tapped, scrolled and
            flicked, twice, as a recording rp-today replays
  motion-replay  R777's drags from the shell's layout (Weather's pages up
            and down fast, slow and flicked; Today both ways) into
            target/motion-taps.txt, for an image built with
            RP_TODAY_REPLAY_REALTIME: drags measured on the X51v unattended
  emu-crash only the crash path check (an image's crash box on the plane
            on screen, then the loader's crash screen, log and card report)
  emu-probe only the probe's check (rp-probe: the device report, its
            benchmarks and checks, every page's checksums)
  emu-kernel only the kernel image's check (VM, IPC, the driver host)
  emu-threads only the threads image's check (rp-threads: scheduler, user
            mode, KData, FCSE in a native slot): run it before `load rp-threads`
  emu-quantum the time-slice policies' touch, frame and switch-cost tests
            (rp-quantum: all run; numbers printed): run it before `load rp-quantum`
  emu-usb   only the loader-over-USB check (image in, run log out)
  emu-loader only the loader's boot check (boot time, an image's round trip)
  emu-keepfed after an image returns, the loader keeps the watchdog fed with no PC
            program (150 s; needs rp-v0.21.0's timer fix)
  emu-asfound  only the three registers read as found (rp-asfound)
  emu-boardbit only one board bit changed and put back (rp-boardbit; the
            step in RP_BOARDBIT, none: look only)
  emu-handover only the hand-over check (rp-handover: the 2700G with no fixed
            wait, the CPLD shadow adopted from Windows Mobile's table)
  emu-nightlight only the night-light experiment's check (rp-nightlight)
  emu-cfdetect only the CF detect diagnostic's check (rp-cfdetect)
  emu-wifiprobe only Wi-Fi's first step's check (rp-wifiprobe, R444)
  emu-wifistart only Wi-Fi's second step's check (rp-wifistart, R569)
  emu-wifinet   only the Wi-Fi service alone (rp-wifinet, ADR-0041 S3)
  emu-btstart   only Bluetooth's first step's check (rp-btstart, TI's script)
  emu-bthid     only Bluetooth's keyboard and controller step's check (rp-bthid, P-S3)
  emu-bta2dp    only Bluetooth's sound step's check (rp-bta2dp, P-S4)
  emu-bta2dp-song  the same with a 60 s song on the card, as the owner's test
                runs: bitpool 33 until the link settles, then the headset's 42
  emu-bthfp     only Bluetooth's call audio step's check (rp-bthfp, P-S5)
  emu-radios    only the unattended two-radio run (rp-radios)
  emu-radios-idle  what a joined, idle Wi-Fi draws (rp-radios built with
            RP_RADIOS_IDLE, R1151): every power-save setting, the link kept
  emu-btpower   only Bluetooth's power-up check (rp-btpower, R667)
  emu-power     only rp-power's: the docked run, standby and the battery's parts run
  emu-crash-board  only the crash runs that change the board (rp-crash, C39)
  emu-today-bt  the OS's Bluetooth input: a bonded keyboard reconnects and
                drives the Start menu (rp-today, R667)
  emu-today-btpad  the OS's controller list: a bonded controller reconnects,
                its map found by its Device ID, and its listed Start and A
                drive the Start menu (rp-today, R670)
  emu-today-usb  a USB keyboard and mouse behind a hub: the mouse opens
                Start and a field, the keyboard types a task onto the card,
                is pulled out and comes back (rp-today, RP_TODAY_USB_HOST;
                ADR-0033 R4)
  emu-today-two-links  a bonded headset calls in while the OS calls it and
                stays connected; a controller beside it drives the Start
                menu (rp-today, R804)
  emu-today-wifi  the OS's own Wi-Fi: Settings' Wi-Fi row, Wireless's switch
                powers the chip, the OS scans and joins the test network by
                WPA2 and gets its address; off again (R681; ~5 min)
  emu-today-cards  the SD and CF cards lifted while the OS runs, the same
                one back and another put in (R740, R1168)
  emu-today-btpair  pairing inside the OS: the OS card, Settings' Bluetooth
                row, Wireless finds the keyboard and pairs it with the PIN
                the app drew, the bond sealed on the card (R667; ~5 min)
  emu-today-switches  the power button, the hold switch and the battery's
                latch on the OS's card (R740)
  emu-kernel-loader the kernel's device build (G5) under the loader
  emu-screen-measure the colorimeter patches' check (rp-screen-measure driven
            by a measurement program: steps on time, the table switched, a
            damaged program refused; not part of `emu`): run it before `measure`
  measure   the screen measured with a colorimeter (ArgyllCMS + Spyder4):
            starts rp-screen-measure, reads each patch, writes a report and a
            correcting gamma table to local/screen-measure/
            --profile: a profiling set (Argyll targen + greys and ramps) at
            full backlight, one spotread kept open, missed patches read again;
            .csv + Argyll .ti3 to local/screen-measure/c6/. --ti1 <file>
            other patches, --table <file> through a 17-point table, --light
            found|<0-432>, --name <text>, --dry-run (plan only)
  calibrate <readings.ti3> 17-point tables (native, 9000 K, 7500 K, D65
            white; BT.1886 greys) from a profiling run, with a report.
            --verify native,9000,6504 [--passes n]: each table's greys read on
            the Axim, corrected, read again (n passes, default 2; hands-free)
  emu-refresh the refresh-rate test's check (rp-refresh: frames counted, no PLL
            switch without Windows Mobile's value): run it before `load rp-refresh`
  emu-scene the graphics service's device run (rp-scene, R110): 600 frames of a
            3D scene beside a 2D bar through three phases, the shape only (no
            DSIG in the emulator): run it before `load rp-scene`
  emu-scene-d1 R121's device check (rp-scene with RP_SCENE_DIVIDE1): R110's
            P3 (149.50 / 2), then three at 143.00 / 1 (the copy with the divide-1
            cures, rows with them, the copy without), the shape only: run it
            before loading target/variants/rp_scene_divide1/rp-scene.bin
  emu-display-cal the display calibration image's check (rp-display-cal: the
            picture pixel-exact through each gamma table its dials set)
  emu-tone  the audio test image (rp-tone): the codec behind its GPIO82 gate,
            440 Hz to the speaker, the GPIO96 jack, 1000 Hz to headphones
  emu-audio-s1  the S1 image's check (rp-audio-s1: three notes at
            44.1 kHz, the jack re-routes while up, the restart guard, no
            power-up for a jack change while down)
  emu-silent-pc  a PC silent after the loader's first plug-in (the fork's
            pxa27x-udc.ignore-plugs=1): the loader's retry must get it
            configured
  emu-audio-s2  the mixer's check (rp-audio-s2: two notes from 22.05 and
            48 kHz recorded at the same pitch back to back, taps and clicks
            within 10 ms, long sleeps with music alone, nothing late or dry,
            the limiter on the overload)
  emu-today-sound  R779 M1b-2: the OS plays a chirp from the card with its
            loop held 2 s; the speaker's recording rises unbroken with the
            sound thread (and, built without it, shows the fault)
            (cost: the build that counts what a song costs the processor)
  emu-today-wall  O5 P2: code run as an app runs (user mode, its own
            memory) on the shell's thread: writes to the shell, a device, a
            bad instruction and a game's system calls are all stopped and
            the OS starts all the same
  emu-today-pack  emu-today with a card's own icon pack chosen
  emu-music-headset  a headset dropped and called back with the Music app
            open: its name on the deck goes and comes back by itself
  emu-today-hs-sound  R779 M1b-3: the same to a Bluetooth headset the
            image pairs by itself: the stream never falls behind its lead
            with the sound thread (built without it, the hold's 2 s)
  emu-audio-e3  ADR-0032 A6, audit E3 (rp-audio-s2 built with
            RP_AUDIO_E3): a 400 ms stall mid-music recorded as silence then
            the music carrying on, never a repeat; five forced races with
            no gap
  emu-audio-sleep  the codec's sleep (ADR-0032 R5, S1b): rp-audio-s1 built
            with RP_AUDIO_SLEEP: the idle sleep with I2S kept on, a sound
            with no wake first, three taps that wake it early
  emu-tabench-wm  Windows Mobile's two 3D test scenes on our path
            (rp-tabench built with RP_TABENCH_WM, R1151)
  emu-tone-wake  the codec woken eight ways (rp-tone built with
            RP_TONE_WAKE, R1151): every wake finds it and plays
  emu-dma-restart  ADR-0032 A6's bench (rp-tone built with
            RP_TONE_DMA_RESTART): the audio DMA stopped at a STOP link
            while I2S runs, restarted, every try moving and finishing
  emu-looks the C6 looks test's check (rp-looks: photos, chart and ramps
            pixel-exact through each measured table)
  emu-drive only the drive check (the card as a USB drive, its blocks by DMA)
  emu-cardtest the loader's SD write test alone (R1438; a loader built with
            RP_SD_WRITE_TEST)
  emu-usb-suite every emulator check that goes through the USB controller
  emu-fullsize the loader's card commands on 4 GB and 32 GB card images
            (sparse files, 90% full), as the owner's cards (item 57)
  emu-trace only the trace-over-USB check (rp-threads under the loader)
  emu-cf    only the CompactFlash check (slot power through the CPLD,
            the card as the PC's second drive)
  emu-stale only the stale-view check (a PC write from before an image's
            run is refused; the drive goes away; no file lost)
  emu-format   formatting on the device: SD and CF into FAT12/16/32 and exFAT
            through the loader, kept files read back, guards rebuilt
  emu-cardlog  the card log for every run: on the SD card line for line, moved
            to the CF card when a program takes the SD card, closed by the
            loader (returned, crashed, a watchdog reset), old files cleaned
  emu-storfast the storage speed-ups' device test (rp-storfast) under the
            loader with SD and CF cards: DMA sizes, the write soak, CF paths
  mutants   the deliberate bugs each test suite must catch (docs/testing.md);
            --emu adds the slow emulator ones; RETROPANE_MUTANT=<text> only those
            whose name holds it
  taframe   R991: a Half-Life frame's render work from its dump (`-rptadump`'s
            shot-N.ta): `taframe <shot-N.ta>...`
  size-diff what grew and shrank, by function, between two kept OS builds
            (local/builds, one per build): `size-diff [<old> [<new>]]`,
            a commit or a path; the two newest when left out
  bench     deterministic emulator benchmarks vs bench/baseline-emulator.json
            (--update records a new baseline)";

/// Rule 0 reaches the build (2026-11-14): every app in
/// docs/design/app-scope.md has a build list covering its row of
/// apps-and-packs.md's "Modernize" column, with nothing left pending or
/// waiting without a named blocker. The rules gate checks the same at each
/// commit touching an app; here it is strict, so no push carries an app
/// whose survey stopped short of its build.
fn scope_check() -> Result {
    let root = workspace_root();
    let script = root.join("tools/remind/rules_gate.py");
    for python in ["python", "python3"] {
        match std::process::Command::new(python)
            .arg("-I")
            .arg(&script)
            .args(["scope", "--strict"])
            .current_dir(&root)
            .status()
        {
            Ok(st) if st.success() => return Ok(()),
            Ok(_) => {
                return Err("scope: an app's build list falls short of its plan (above)".into());
            }
            Err(_) => continue,
        }
    }
    Err("scope: no python found to run tools/remind/rules_gate.py".into())
}

/// Rule 0 by proof (2026-12-25): every driver's record in docs/drivers
/// holds figures from X51v runs, every copied value has a verdict, no
/// figure got worse; and the guards' own tests, which nothing ran before.
/// A driver only behind Dell's is printed, not refused.
fn drivers_check() -> Result {
    let root = workspace_root();
    for (script, arg) in [
        ("tools/remind/rules_gate.py", "--self-test"),
        ("tools/remind/own_words.py", "--self-test"),
        ("tools/remind/drivers.py", "--self-test"),
        ("tools/remind/drivers.py", "check"),
    ] {
        let run = |python: &str| {
            std::process::Command::new(python)
                .args(["-I", script, arg])
                .current_dir(&root)
                .status()
        };
        let status = run("python")
            .or_else(|_| run("python3"))
            .map_err(|e| format!("drivers: no python to run {script}: {e}"))?;
        if !status.success() {
            return Err(format!("drivers: {script} {arg} failed (above)"));
        }
    }
    drivers::run(&root)
}

/// CI's last step, the app scope (rule 0 reaches the build). With
/// `--backup` (the ruling 2026-11-17) it is run and shown but not
/// enforced, and the stamp says `backup`: the rules gate then lets that
/// commit go only to `backup/...` branches, never to a working branch or
/// `main`, so an app short of its plan still never reaches either.
fn ci_scope(backup: bool) -> Result {
    if !backup {
        return run_step("scope");
    }
    if let Err(e) = scope_check() {
        eprintln!(
            "xtask: {e}; reported, not enforced: a backup pass (`ci --backup`), its pushes to backup/... only"
        );
    }
    Ok(())
}

fn main() -> ExitCode {
    // Every command on a thread with a stack of its own (R835, 2026-12-21:
    // emu-apps overflowed the main thread's 1 MB on Windows in the debug
    // build, drawing its reference screens with the shell's frames on the
    // stack); the shell and its apps are sized for the X51v's stacks, not
    // the host's debug frames.
    std::thread::Builder::new()
        .name("xtask".into())
        .stack_size(64 << 20)
        .spawn(run_command)
        .map_or(ExitCode::FAILURE, |t| t.join().unwrap_or(ExitCode::FAILURE))
}

fn run_command() -> ExitCode {
    // A worktree has no `local/` of its own: the art folders the build
    // reads are linked to the main checkout's before anything is built or
    // measured (R528).
    localart::link(&workspace_root(), local_input::DIRS);
    // ...and the folders the PC's own tools read while the OS runs (the
    // relay's map drawer, its font): without them a worktree's relay
    // refused every place it had no map for (R1009).
    localart::link(&workspace_root(), localart::RUN_DIRS);
    let cmd = args().nth(1).unwrap_or_default();
    let flag = args().nth(2).unwrap_or_default();
    let result = match cmd.as_str() {
        "ci" => [
            "eol",
            "fmt",
            "clippy",
            "lint",
            "gate",
            "reminders",
            "drivers",
            "adrs",
            "test",
            "cross",
            "old-programs",
            "stacks",
        ]
        .iter()
        .try_for_each(|c| run_step(c))
        .and_then(|()| ci_scope(flag == "--backup"))
        .and_then(|()| ci_stamp(&workspace_root(), flag == "--backup")),
        "eol"
        | "reminders"
        | "drivers"
        | "fmt"
        | "clippy"
        | "lint"
        | "gate"
        | "adrs"
        | "test"
        | "cross"
        | "stacks"
        | "old-programs"
        | "scope"
        | "coverage"
        | "emu"
        | "emu-apps"
        | "emu-lists"
        | "emu-videos"
        | "emu-drivertest"
        | "emu-usb-speed"
        | "emu-today-sound"
        | "rec-replay"
        | "worktree-remove"
        | "emu-game"
        | "rec-video"
        | "rec-slice"
        | "xash-pc"
        | "forecast-convert"
        | "emu-happy"
        | "emu-covers"
        | "emu-lyrics"
        | "emu-files"
        | "emu-press"
        | "emu-radio"
        | "emu-legacysync"
        | "emu-link-speed"
        | "emu-radio-lists"
        | "emu-rec"
        | "cc"
        | "emu-chello"
        | "xash-eval"
        | "xash-modules"
        | "xash-os"
        | "xash-kit"
        | "hl-campaign"
        | "hl-route"
        | "hl-demo-routes"
        | "hl-bot-map"
        | "card-check"
        | "motion-replay"
        | "film-replay"
        | "games-replay"
        | "files-replay"
        | "emu-files-walk"
        | "fix-replay"
        | "radio-replay"
        | "hl-bot"
        | "hl-tape"
        | "emu-xash-kit"
        | "xash-profile"
        | "emu-xash"
        | "emu-picture"
        | "emu-blend"
        | "emu-blend-scale"
        | "emu-blend-filter"
        | "emu-blend-p10g"
        | "emu-mved-r618"
        | "emu-mbx"
        | "emu-mbx-blend"
        | "emu-mbx3d"
        | "emu-glesfeat"
        | "emu-mbx3d-api"
        | "emu-tabench"
        | "emu-tabench-wm"
        | "emu-gpubench"
        | "emu-cs3bus"
        | "emu-cpldbus"
        | "emu-mved"
        | "emu-clocks"
        | "emu-noise"
        | "emu-today"
        | "emu-today-watch"
        | "emu-today-steps"
        | "emu-dock-clock"
        | "emu-os-cards"
        | "emu-heap-ratio"
        | "emu-today-radar-card"
        | "emu-radar-loop"
        | "emu-typing"
        | "emu-still"
        | "emu-runout"
        | "emu-clocksoak"
        | "emu-colors8"
        | "emu-savings"
        | "emu-draws"
        | "emu-volts"
        | "emu-wakes"
        | "emu-clock"
        | "emu-dark"
        | "emu-buttons"
        | "emu-buttons-slow"
        | "look-replay"
        | "tear-replay"
        | "capture-check"
        | "capture-film"
        | "look-judge"
        | "smoke-grade"
        | "emu-today-look"
        | "emu-today-motion"
        | "emu-parity"
        | "parity-walk"
        | "emu-today-tear"
        | "ui-preview"
        | "motion-cost"
        | "emu-crash"
        | "emu-probe"
        | "emu-cf"
        | "emu-kernel"
        | "emu-quantum"
        | "emu-threads"
        | "emu-trace"
        | "emu-fullsize"
        | "emu-usb"
        | "emu-mtp"
        | "emu-stale"
        | "emu-drive"
        | "emu-cardtest"
        | "emu-usb-suite"
        | "emu-storfast"
        | "emu-loader"
        | "emu-handover"
        | "emu-asfound"
        | "emu-boardbit"
        | "emu-nightlight"
        | "emu-cfdetect"
        | "emu-wifiprobe"
        | "emu-wifistart"
        | "emu-wifinet"
        | "emu-btstart"
        | "emu-bthid"
        | "emu-bta2dp"
        | "emu-bta2dp-song"
        | "emu-bthfp"
        | "emu-btpower"
        | "emu-power"
        | "emu-crash-board"
        | "emu-radios"
        | "emu-radios-idle"
        | "emu-today-bt"
        | "emu-today-btpad"
        | "emu-today-usb"
        | "emu-today-two-links"
        | "emu-today-btpair"
        | "emu-today-cards"
        | "emu-today-btsound"
        | "emu-today-switches"
        | "emu-today-wifi"
        | "emu-kernel-loader"
        | "emu-display-cal"
        | "emu-looks"
        | "emu-os"
        | "emu-tone"
        | "emu-audio-s1"
        | "emu-audio-sleep"
        | "emu-dma-restart"
        | "emu-tone-wake"
        | "emu-audio-s2"
        | "emu-audio-e3"
        | "emu-today-wall"
        | "emu-today-hs-sound"
        | "emu-today-pack"
        | "emu-music-headset"
        | "emu-silent-pc"
        | "emu-refresh"
        | "emu-screen-measure"
        | "emu-scene"
        | "emu-scene-d1"
        | "emu-unplug"
        | "emu-keepfed"
        | "emu-cardlog"
        | "emu-format"
        | "mutants"
        | "qemu"
        | "qemu-pinned" => run_step(&cmd),
        "apps-kit" => {
            eprintln!("==> apps-kit {flag}");
            if flag == "--stage" {
                appskit::stage(&workspace_root())
            } else if flag == "--load" {
                appskit::load(&workspace_root())
            } else {
                // The images built with `RP_KIT_QUIET` (rp-today's chime at
                // the test level): a child build with it in its environment
                // alone.
                appskit::quiet_cross().and_then(|()| appskit::build(&workspace_root()))
            }
        }
        "os-build" => {
            eprintln!("==> os-build {flag}");
            if let Some(why) = stale_self(&workspace_root()) {
                Err(why)
            } else if flag == "--check" {
                match args().nth(3) {
                    // The SD kit built fresh: its boot files are what the
                    // card's are checked against.
                    // The OS built again from this checkout first (run
                    // os-0010, 2026-12-06: `--stage` copied a build from
                    // 16:39, three hours of fixes missing, and `--check`
                    // compared the card with that same stale build).
                    Some(card) => cross()
                        .and_then(|()| sdkit::build(&workspace_root()))
                        .and_then(|()| osbuild::build(&workspace_root()))
                        .and_then(|()| {
                            osbuild::check(&workspace_root(), Path::new(&format!("{card}/")))
                        }),
                    None => Err("usage: cargo xtask os-build --check <card drive, e.g. I:>".into()),
                }
            } else if flag == "--stage" {
                match args().nth(3) {
                    // Built again first: a stage is always this checkout's
                    // OS (run os-0010 ran a stale one).
                    Some(card) => osbuild::without(&args().skip(4).collect::<Vec<_>>()).and_then(
                        |without| {
                            // (what it lacks said before the long build)
                            picks::check(&workspace_root())?;
                            cross()?;
                            sdkit::build(&workspace_root())?;
                            osbuild::build(&workspace_root())?;
                            let card = format!("{card}/");
                            osbuild::stage(&workspace_root(), Path::new(&card), &without)
                        },
                    ),
                    None => Err("usage: cargo xtask os-build --stage <card drive, e.g. I:> [--without <thing>]...".into()),
                }
            } else if flag.is_empty() {
                osbuild::build(&workspace_root())
            } else {
                Err(
                    "usage: cargo xtask os-build [--stage <card drive> [--without <thing>]... | --check <card drive>]"
                        .into(),
                )
            }
        }
        "picks" => {
            eprintln!("==> picks");
            picks::check(&workspace_root())
        }
        "sdkit" => {
            eprintln!("==> sdkit");
            cross()
                .and_then(|()| sdkit::build(&workspace_root()))
                .and_then(|()| {
                    if flag == "--serve" {
                        serve::serve(&workspace_root().join("target").join("sdkit"))
                    } else {
                        Ok(())
                    }
                })
        }
        "axim" => devlock::status(&devlock::dir()).map(|s| println!("{s}")),
        "usb" => {
            eprintln!("==> usb");
            usb::run()
        }
        "home" => {
            eprintln!("==> home (RetroPane back to the loader, from the PC)");
            usb::home(&workspace_root())
        }
        "net" => {
            eprintln!("==> net (the dock's dev relay: settings, place search, forecasts, Tempest)");
            if flag == "--always" || flag == "--mine" {
                usb::net_always(&workspace_root(), flag == "--mine")
            } else if flag == "--wait" {
                match args().nth(3).map(|n| n.parse::<u64>()) {
                    Some(Ok(s)) => usb::net_session(&workspace_root(), s),
                    _ => Err("usage: cargo xtask net --wait <seconds>".into()),
                }
            } else {
                usb::net(&workspace_root(), flag == "--canned")
            }
        }
        "relay-start" => {
            eprintln!("==> relay-start (the dock's relay, always on, hidden)");
            usb::relay_start(&workspace_root())
        }
        "adr-index" => adrs::write(&workspace_root()),
        "draw" => draw::run(&workspace_root(), &args().skip(2).collect::<Vec<_>>()),
        "perf" => {
            eprintln!("==> perf {flag}");
            if flag == "noise" {
                match args().nth(3).map(|n| n.parse::<usize>()) {
                    Some(Ok(n)) => perf::noise(&workspace_root(), n),
                    _ => Err("usage: cargo xtask perf noise <runs>".into()),
                }
            } else if flag == "sessions" {
                perf::session_report(&workspace_root())
            } else if flag == "refloor" {
                match args().nth(3).map(|n| n.parse::<usize>()) {
                    Some(Ok(n)) => perf::refloor(&workspace_root(), n),
                    _ => Err("usage: cargo xtask perf refloor <saved noise runs>".into()),
                }
            } else if flag.is_empty() || flag == "--update" {
                perf::check(&workspace_root(), flag == "--update")
            } else {
                Err("usage: cargo xtask perf [--update] | perf noise <runs>".into())
            }
        }
        "codegen-variant" => {
            let rest: Vec<String> = args().skip(3).collect();
            codegen_variant(&flag, &rest)
        }
        "load" => {
            eprintln!("==> load {flag}");
            if flag == "--setup" {
                usb::setup_restart_task(&workspace_root())
            } else if flag.is_empty() {
                Err("usage: cargo xtask load kit | <image name | file.bin> | --setup".into())
            } else {
                let force = args().skip(3).any(|a| a == "--force");
                let root = workspace_root();
                // R1091: the staged kit's own image, never built again
                if flag == "kit" {
                    osbuild::image(&root)
                        .and_then(|bin| usb::load(&root, &bin.to_string_lossy(), force))
                } else {
                    usb::load(&root, &flag, force)
                }
            }
        }
        "usbbench" => {
            eprintln!("==> usbbench {flag}");
            if flag == "drivers" {
                usbbench::drivers()
            } else if flag == "latency" {
                usbbench::latency(&workspace_root())
            } else if flag == "trial" {
                let image = args().nth(3).unwrap_or_else(|| "rp-loader".into());
                let runs = args().nth(4).and_then(|n| n.parse().ok()).unwrap_or(3);
                usbbench::trial(&workspace_root(), &image, runs)
            } else {
                let runs = args().nth(3).and_then(|n| n.parse().ok()).unwrap_or(3);
                usbbench::run(&workspace_root(), &flag, runs)
            }
        }
        // the device database's tables from the downloaded lists (R670)
        "devdb" => devdb::run(&workspace_root()),
        "drivertest" => {
            eprintln!("==> drivertest {flag}");
            match flag.as_str() {
                "on" => usb::put_driver_test(&workspace_root(), true),
                "off" => usb::put_driver_test(&workspace_root(), false),
                "list" => usb::list_driver_test(&workspace_root()),
                _ => Err("usage: cargo xtask drivertest on|off|list".into()),
            }
        }
        "put" => {
            eprintln!("==> put {flag}");
            if flag.is_empty() {
                Err("usage: cargo xtask put <file> [name on the card]".into())
            } else {
                usb::put(&workspace_root(), &flag, args().nth(3).as_deref())
            }
        }
        "drive" => {
            eprintln!("==> drive {flag}");
            match flag.as_str() {
                "rw" | "on" | "status" => usb::command(&workspace_root(), &format!("drive {flag}")),
                // Taken from Windows only after Windows has let go (R1005).
                "ro" | "off" | "mtp" | "msc" | "auto" => usb::eject_cards()
                    .and_then(|()| usb::command(&workspace_root(), &format!("drive {flag}"))),
                // MTP's counters and the layout (ADR-0037).
                "mtp-status" => usb::command(&workspace_root(), "drive mtp status"),
                _ => Err(
                    "usage: cargo xtask drive rw|ro|on|off|status|mtp|msc|auto|mtp-status".into(),
                ),
            }
        }
        "card" => {
            // Diagnostics: `cargo xtask card scan <lba> <count>`.
            let rest: Vec<String> = args().skip(2).collect();
            eprintln!("==> card {}", rest.join(" "));
            usb::command(&workspace_root(), &format!("card {}", rest.join(" ")))
        }
        "backlight" => {
            eprintln!("==> backlight {flag}");
            usb::command(&workspace_root(), &format!("backlight {flag}"))
        }
        "ls" => {
            eprintln!("==> ls {flag}");
            usb::ls(&workspace_root(), &flag)
        }
        "get" => {
            eprintln!("==> get {flag}");
            if flag.is_empty() {
                Err("usage: cargo xtask get <file on the card> [local name]".into())
            } else {
                usb::get(&workspace_root(), &flag, args().nth(3).as_deref())
            }
        }
        "hash" => {
            // The file's size, CRC-32 and SHA-256 read on the device: no
            // data over USB (R49).
            let rest: Vec<String> = args().skip(2).collect();
            eprintln!("==> hash {}", rest.join(" "));
            if rest.is_empty() {
                Err("usage: cargo xtask hash <file on the card, cf: for the CF card>".into())
            } else {
                usb::command(&workspace_root(), &format!("hash {}", rest.join(" ")))
            }
        }
        "format" => {
            // ADR-0036: the plan alone unless --yes; the card's boot files
            // and icon are saved to local/ before anything is written.
            let rest: Vec<String> = args().skip(2).collect();
            eprintln!("==> format {}", rest.join(" "));
            usb::format(&workspace_root(), &rest)
        }
        "rm" => {
            let rest: Vec<String> = args().skip(2).collect();
            eprintln!("==> rm {}", rest.join(" "));
            if rest.is_empty() {
                Err("usage: cargo xtask rm <file or empty folder on the card>".into())
            } else {
                usb::command(&workspace_root(), &format!("rm {}", rest.join(" ")))
            }
        }
        "cf" => {
            // `cf soft`: without the hardware reset; `cf log`: the slot's
            // timestamped events (diagnostics only).
            // `cf trace`: the drive's commands since the last pull (R43).
            let cmd = match args().nth(2).as_deref() {
                Some("soft") => "cf soft",
                Some("log") => "cf log",
                Some("trace") => "cf trace",
                _ => "cf",
            };
            eprintln!("==> {cmd}");
            if cmd == "cf trace" {
                usb::cf_trace(&workspace_root())
            } else {
                usb::command(&workspace_root(), cmd)
            }
        }
        "stack" => {
            eprintln!("==> loader stack");
            usb::command(&workspace_root(), "loader stack")
        }
        "log" => {
            eprintln!("==> log");
            usb::last_log(&workspace_root())
        }
        "img-get" => {
            let a: Vec<String> = args().skip(2).collect();
            match a.as_slice() {
                [img, path, out] => emu::img_get(Path::new(img), path, Path::new(out)),
                _ => Err("usage: cargo xtask img-get <card.img> <path> <out>".into()),
            }
        }
        "motion" => {
            // R562: a saved run log graded against the motion targets.
            eprintln!("==> motion {flag}");
            std::fs::read(&flag)
                .map_err(|e| format!("usage: cargo xtask motion <log>: {flag}: {e}"))
                .and_then(|log| {
                    // (its build's ELF is kept in the worktree the log is in)
                    let root = Path::new(&flag)
                        .ancestors()
                        .find(|p| p.join("local/builds").is_dir())
                        .filter(|p| !p.as_os_str().is_empty())
                        .map_or_else(workspace_root, Path::to_path_buf);
                    let log = rplog::text(&root, &log);
                    let log = String::from_utf8_lossy(&log);
                    let (text, fails) = motion::verdict(&log);
                    eprint!("{text}");
                    if fails == 0 {
                        Ok(())
                    } else {
                        Err(format!("{fails} movements under their target"))
                    }
                })
        }
        "cardlog-files" => {
            let part = |k| args().nth(k).map(std::path::PathBuf::from);
            match (args().nth(2), part(3), part(4)) {
                (Some(name), Some(sd), Some(cf)) => {
                    usb::cardlog_files(&workspace_root(), &name, &sd, &cf)
                }
                _ => Err("usage: cargo xtask cardlog-files <name.txt> <SD part> <CF part>".into()),
            }
        }
        "cardlog" => {
            let image = (!flag.is_empty()).then_some(flag.as_str());
            let number = args().nth(3).map(|n| n.parse::<u32>()).transpose();
            eprintln!("==> cardlog {flag}");
            match number {
                Ok(n) => usb::cardlog(&workspace_root(), image, n),
                Err(_) => Err("usage: cargo xtask cardlog [image] [number]".into()),
            }
        }
        "measure" => {
            eprintln!("==> measure");
            if flag == "--report" {
                match args().nth(3) {
                    Some(csv) => measure::report(Path::new(&csv)),
                    None => Err("usage: cargo xtask measure --report <readings.csv>".into()),
                }
            } else if matches!(flag.as_str(), "--profile" | "--ti1" | "--table" | "--light") {
                measure_options().and_then(|o| profile::run(&workspace_root(), &o))
            } else {
                measure::measure(&workspace_root())
            }
        }
        "calibrate" => {
            // C6 step 4 (docs/design/display-calibration.md): 17-point
            // tables from a profiling run's readings.
            eprintln!("==> calibrate");
            let a: Vec<String> = args().skip(2).collect();
            let usage = "usage: cargo xtask calibrate <readings.ti3> [--verify native,9000,6504 [--passes n]]";
            match a.as_slice() {
                [ti3] => calib::run(Path::new(ti3)),
                [ti3, v, whites, rest @ ..] if v == "--verify" => {
                    let passes = match rest {
                        [] => Ok(2),
                        [p, n] if p == "--passes" => n
                            .parse::<u32>()
                            .ok()
                            .filter(|n| (1..=5).contains(n))
                            .ok_or_else(|| "--passes: 1-5".to_string()),
                        _ => Err(usage.to_string()),
                    };
                    passes.and_then(|passes| {
                        let w: Vec<calib::White> = whites
                            .split(',')
                            .map(calib::parse_white)
                            .collect::<Result<_>>()?;
                        calib::verify(&workspace_root(), Path::new(ti3), &w, passes)
                    })
                }
                _ => Err(usage.into()),
            }
        }
        "udc" => {
            // Diagnostics: `cargo xtask udc stats` (item 74, docs/hw/udc.md).
            eprintln!("==> udc {flag}");
            usb::command(&workspace_root(), &format!("udc {flag}"))
        }
        "cpld" => {
            eprintln!("==> cpld");
            usb::command(&workspace_root(), "cpld")
        }
        "handoff" => {
            eprintln!("==> handoff");
            usb::command(&workspace_root(), "handoff")
        }
        "board" => {
            eprintln!("==> board");
            usb::command(&workspace_root(), "board")
        }
        "trace" => {
            eprintln!("==> trace");
            trace::run(&workspace_root())
        }
        "wmbench" => {
            // The stock Windows Mobile baseline program (tools/wmbench),
            // built with cegcc in WSL; run by hand under Windows Mobile.
            eprintln!("==> wmbench");
            std::fs::create_dir_all(workspace_root().join("target/wmbench"))
                .map_err(|e| e.to_string())
                .and_then(|()| {
                    emu::wsl_run(&format!(
                        "cd '{}' && ~/cegcc/bin/arm-mingw32ce-gcc -O2 -mcpu=xscale -Wall -s \
                         -Wl,--major-subsystem-version,5,--minor-subsystem-version,1 \
                         -o target/wmbench/rp-wmbench.exe tools/wmbench/rp-wmbench.c && \
                         ~/cegcc/bin/arm-mingw32ce-gcc -O2 -mcpu=xscale -Wall -s \
                         -Wl,--major-subsystem-version,5,--minor-subsystem-version,1 \
                         -o target/wmbench/rp-wmgpu.exe tools/wmbench/rp-wmgpu.c && \
                         ~/cegcc/bin/arm-mingw32ce-gcc -O2 -mcpu=xscale -Wall -s \
                         -Wl,--major-subsystem-version,5,--minor-subsystem-version,1 \
                         -o target/wmbench/rp-wm3d.exe tools/wmbench/rp-wm3d.c -ltoolhelp &&                          ~/cegcc/bin/arm-mingw32ce-gcc -O2 -mcpu=xscale -Wall -s                          -Wl,--major-subsystem-version,5,--minor-subsystem-version,1                          -o target/wmbench/rp-wmaudio.exe tools/wmbench/rp-wmaudio.c -lmmtimer &&                          ~/cegcc/bin/arm-mingw32ce-gcc -O2 -mcpu=xscale -Wall -s                          -Wl,--major-subsystem-version,5,--minor-subsystem-version,1                          -o target/wmbench/rp-wmpower.exe tools/wmbench/rp-wmpower.c &&                          ~/cegcc/bin/arm-mingw32ce-gcc -O2 -mcpu=xscale -Wall -s                          -Wl,--major-subsystem-version,5,--minor-subsystem-version,1                          -o target/wmbench/rp-wmtones.exe tools/wmbench/rp-wmtones.c &&                          ~/cegcc/bin/arm-mingw32ce-gcc -O2 -mcpu=xscale -Wall -s                          -Wl,--major-subsystem-version,5,--minor-subsystem-version,1                          -o target/wmbench/rp-wmprobe.exe tools/wmbench/rp-wmprobe.c && ~/cegcc/bin/arm-mingw32ce-gcc -O2 -mcpu=xscale -Wall -Wno-unused -DTRIANGLES_ONLY -s -Wl,--major-subsystem-version,5,--minor-subsystem-version,1 -o target/wmbench/rp-wmtriangles.exe tools/wmbench/rp-wmprobe.c && ~/cegcc/bin/arm-mingw32ce-gcc -O2 -mcpu=xscale -Wall -s -Wl,--major-subsystem-version,5,--minor-subsystem-version,1 -o target/wmbench/rp-wmrest.exe tools/wmbench/rp-wmrest.c -lole32 && ~/cegcc/bin/arm-mingw32ce-gcc -O2 -mcpu=xscale -Wall -s -Wl,--major-subsystem-version,5,--minor-subsystem-version,1 -o target/wmbench/rp-wmwake.exe tools/wmbench/rp-wmwake.c && ~/cegcc/bin/arm-mingw32ce-gcc -O2 -mcpu=xscale -Wall -s -Wl,--major-subsystem-version,5,--minor-subsystem-version,1 -o target/wmbench/rp-wmgroup.exe tools/wmbench/rp-wmgroup.c && ~/cegcc/bin/arm-mingw32ce-gcc -O2 -mcpu=xscale -Wall -s -Wl,--major-subsystem-version,5,--minor-subsystem-version,1 -o target/wmbench/rp-wmdec.exe tools/wmbench/rp-wmdec.c &&                          ~/cegcc/bin/arm-mingw32ce-gcc -O2 -mcpu=xscale -Wall -s                          -Wl,--major-subsystem-version,5,--minor-subsystem-version,1                          -o target/wmbench/rp-wmwifi.exe tools/wmbench/rp-wmwifi.c && ~/cegcc/bin/arm-mingw32ce-gcc -O2 -mcpu=xscale -Wall -s -Wl,--major-subsystem-version,5,--minor-subsystem-version,1 -o target/wmbench/rp-wmudp.exe tools/wmbench/rp-wmudp.c -lws2 -liphlpapi && ~/cegcc/bin/arm-mingw32ce-gcc -O2 -mcpu=xscale -Wall -s -Wl,--major-subsystem-version,5,--minor-subsystem-version,1 -o target/wmbench/rp-wmdrivers.exe tools/wmbench/rp-wmdrivers.c -lmmtimer -lws2 && cp target/wmbench/rp-wmdrivers.exe target/wmbench/rp-wmredo.exe && ~/cegcc/bin/arm-mingw32ce-gcc -O2 -mcpu=xscale -Wall -s -Wl,--major-subsystem-version,5,--minor-subsystem-version,1 -o target/wmbench/rp-wmrssi.exe tools/wmbench/rp-wmrssi.c -lws2 -liphlpapi && ~/cegcc/bin/arm-mingw32ce-gcc -O2 -mcpu=xscale -Wall -DRP_ASLEEP -s -Wl,--major-subsystem-version,5,--minor-subsystem-version,1 -o target/wmbench/rp-wmasleep.exe tools/wmbench/rp-wmwake.c &&                          ~/cegcc/bin/arm-mingw32ce-gcc -O2 -mcpu=xscale -Wall -s -Wl,--major-subsystem-version,5,--minor-subsystem-version,1 -o target/wmbench/rp-wmstates.exe tools/wmbench/rp-wmstates.c && ~/cegcc/bin/arm-mingw32ce-gcc -O2 -mcpu=xscale -Wall -s -Wl,--major-subsystem-version,5,--minor-subsystem-version,1 -o target/wmbench/rp-wmcard.exe tools/wmbench/rp-wmcard.c",
                        emu::to_wsl_path(&workspace_root())
                    ))
                })
                .map(|()| {
                    eprintln!("    target/wmbench/rp-wmbench.exe: put it in the SD root (cargo xtask put target/wmbench/rp-wmbench.exe rp-wmbench.exe), run it under Windows Mobile, then fetch rp-wm-baseline.txt");
                    eprintln!("    target/wmbench/rp-wmgpu.exe (item 69, what draws WM's screen): the same way; its log is rp-wm-gpu.txt");
                    eprintln!("    target/wmbench/rp-wmtones.exe (the A/B notes through Dell's driver, docs/hw/audio.md): into its own folder (cargo xtask put target/wmbench/rp-wmtones.exe rp-wmtones/rp-wmtones.exe), run under Windows Mobile, headphones out; its log is rp-wmtones/rp-wm-tones.txt");
                    eprintln!("    target/wmbench/rp-wmpower.exe (ADR-0032 S1, the idle audio power): into its own folder (cargo xtask put target/wmbench/rp-wmpower.exe rp-wmpower/rp-wmpower.exe), run on battery under Windows Mobile; its log is rp-wmpower/rp-wm-power.txt");
                    eprintln!("    target/wmbench/rp-wmaudio.exe (docs/hw/audio.md): into its own folder (cargo xtask put target/wmbench/rp-wmaudio.exe rp-wmaudio/rp-wmaudio.exe), run under Windows Mobile; its log is rp-wmaudio/rp-wm-audio.txt");
                    eprintln!("    target/wmbench/rp-wmprobe.exe (the Windows Mobile probe and baseline suite): into its own folder with rp-wmbench.exe beside it (cargo xtask put target/wmbench/rp-wmprobe.exe rp-wmprobe/rp-wmprobe.exe, and rp-wmbench.exe to rp-wmprobe/rp-wmbench.exe), run under Windows Mobile, soft-reset when it says, run it again; its log is rp-wmprobe/rp-wmprobe.txt");
                    eprintln!("    target/wmbench/rp-wmwifi.exe (R652, the ACX100 under Windows Mobile's Wi-Fi): into its own folder (cargo xtask put target/wmbench/rp-wmwifi.exe rp-wmwifi/rp-wmwifi.exe), run under Windows Mobile with Wi-Fi on; its log is rp-wmwifi/rp-wm-wifi.txt");
                    eprintln!("    target/wmbench/rp-wmstates.exe (R659, Windows Mobile's battery current per state, beside rp-power's): into its own folder (cargo xtask put target/wmbench/rp-wmstates.exe rp-wmstates/rp-wmstates.exe), run under Windows Mobile out of the dock altogether (a USB link may hold its speed up), untouched ~4 minutes; its log is rp-wmstates/rp-wm-states.txt");
                    eprintln!("    target/wmbench/rp-wmrssi.exe (R648, Windows Mobile's dBm per access point, the level byte's calibration): into its own folder (cargo xtask put target/wmbench/rp-wmrssi.exe rp-wmrssi/rp-wmrssi.exe), run under Windows Mobile with Wi-Fi on; its log is rp-wmrssi/rp-wm-rssi.txt");
                    eprintln!("    target/wmbench/rp-wmudp.exe (R655 (3, 6), Windows Mobile's Wi-Fi beside rp-wifistart's): into its own folder (cargo xtask put target/wmbench/rp-wmudp.exe rp-wmudp/rp-wmudp.exe), run under Windows Mobile on battery, joined to the access point; its log is rp-wmudp/rp-wm-udp.txt");
                    eprintln!("    target/wmbench/rp-wmdrivers.exe (R1151, Dell's sound, touch and buttons for docs/drivers): into its own folder (cargo xtask put target/wmbench/rp-wmdrivers.exe rp-wmdrivers/rp-wmdrivers.exe), run under Windows Mobile, headphones out; its log is rp-wmdrivers/rp-wm-drivers.txt");
                    eprintln!("    target/wmbench/rp-wm3d.exe (ADR-0024 M3): the same way, then start DoomGLES; its log is rp-wm3d.txt, its copies rp-wm3d-1.bin and -2.bin (16 MiB each)");
                })
        }
        "g7-frame" => {
            // Test G7's frame out of rp-wmprobe v4's capture (xtask/src/g7.rs).
            eprintln!("==> g7-frame");
            let rest: Vec<String> = args().skip(2).collect();
            g7::run(&workspace_root(), &rest)
        }
        "reboot-wm" => {
            eprintln!("==> reboot wm");
            usb::command(&workspace_root(), "reboot wm")
        }
        "tone" => {
            eprintln!("==> tone (rp-tone)");
            usb::load(&workspace_root(), "rp-tone", false)
        }
        "audio-s1" => {
            eprintln!("==> audio-s1 (rp-audio-s1)");
            usb::load(&workspace_root(), "rp-audio-s1", false)
        }
        "audio-s2" => {
            eprintln!("==> audio-s2 (rp-audio-s2)");
            usb::load(&workspace_root(), "rp-audio-s2", false)
        }
        "device-check" => {
            eprintln!("==> device-check {flag}");
            usb::device_check(&workspace_root(), flag == "--with-owner")
        }
        "install" => {
            eprintln!("==> install");
            // Always from a fresh kit: an old target/sdkit once put a stale
            // loader on the card while reporting "up to date".
            cross()
                .and_then(|()| sdkit::build(&workspace_root()))
                .and_then(|()| match flag.as_str() {
                    "" | "sd" => usb::install(&workspace_root()),
                    "cf" => usb::install_cf(&workspace_root()),
                    _ => Err("usage: cargo xtask install [sd|cf]".into()),
                })
        }
        "symbols" => {
            let addrs: Vec<String> = args().skip(3).collect();
            symbols::symbols(&workspace_root(), &flag, &addrs).map(|lines| {
                for l in lines {
                    println!("{l}");
                }
            })
        }
        "taframe" => taframe::run(&args().skip(2).collect::<Vec<_>>()),
        "size-diff" => builds::diff(
            &workspace_root(),
            args().nth(2).as_deref(),
            args().nth(3).as_deref(),
        ),
        "bench" => {
            eprintln!("==> bench");
            cross().and_then(|()| emu::bench(&workspace_root(), flag == "--update"))
        }
        _ => {
            eprintln!("{USAGE}");
            return ExitCode::from(2);
        }
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("xtask: {e}");
            ExitCode::FAILURE
        }
    }
}

type Result<T = ()> = std::result::Result<T, String>;

/// One emulator check of the `emu` suite.
type EmuCheck = fn(&std::path::Path) -> Result;

/// The command line without `--no-wait` (devlock reads that one itself),
/// so it can go anywhere without shifting the positional arguments.
fn args() -> impl Iterator<Item = String> {
    std::env::args().filter(|a| a != devlock::NO_WAIT_FLAG)
}

/// The emulator suite's check times so far (R194), slowest first, with the
/// suite's total: written after every check, so a failure keeps them.
fn emu_suite_times(root: &std::path::Path, times: &[(&str, f64)], total: f64) {
    let mut sorted = times.to_vec();
    sorted.sort_by(|a, b| b.1.total_cmp(&a.1));
    let mut text = format!(
        "emulator suite: {} checks timed, {total:.0} s in all\n",
        times.len()
    );
    for (name, secs) in &sorted {
        text.push_str(&format!("{secs:8.1} s  {name}\n"));
    }
    let path = root.join("target").join("emulator").join("suite-times.txt");
    if std::fs::create_dir_all(path.parent().unwrap_or(root)).is_ok() {
        let _ = std::fs::write(&path, text);
    }
}

/// After a full `ci` pass: `target/ci-pass.txt` holds HEAD and whether
/// tracked files were clean, the stamp `tools/remind/rules_gate.py`
/// checks before a push (the rule: full CI before every push;
/// 2026-10-25, a push found three problems a skipped CI would have).
fn ci_stamp(root: &std::path::Path, backup: bool) -> Result {
    let git = |args: &[&str]| -> std::result::Result<String, String> {
        let out = std::process::Command::new("git")
            .args(args)
            .current_dir(root)
            .output()
            .map_err(|e| format!("git: {e}"))?;
        if !out.status.success() {
            return Err(format!(
                "git {args:?}: {}",
                String::from_utf8_lossy(&out.stderr)
            ));
        }
        Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
    };
    // The hard rules hold only with git's hooks on: a checkout without
    // them can't pass CI, so it can't push.
    let hooks = git(&["config", "--get", "core.hooksPath"]).unwrap_or_default();
    if hooks != "tools/githooks" {
        return Err(format!(
            "git's hooks are off here (core.hooksPath {hooks:?}): run `git config core.hooksPath tools/githooks` (CLAUDE.md rule 0)"
        ));
    }
    let head = git(&["rev-parse", "HEAD"])?;
    let dirty = !git(&["status", "--porcelain", "--untracked-files=no"])?.is_empty();
    let state = if dirty { "dirty" } else { "clean" };
    let kind = if backup { " backup" } else { "" };
    let path = root.join("target").join("ci-pass.txt");
    std::fs::write(
        &path,
        format!(
            "{head} {state}{kind}
"
        ),
    )
    .map_err(|e| format!("{}: {e}", path.display()))?;
    eprintln!(
        "    ci passed on {} ({state}): pushes of this commit allowed",
        &head[..8]
    );
    Ok(())
}

fn run_step(step: &str) -> Result {
    eprintln!("==> {step}");
    match step {
        "fmt" => cargo(&["fmt", "--all", "--check"]),
        "clippy" => cargo(&[
            "clippy",
            "--workspace",
            "--all-targets",
            "--",
            "-D",
            "warnings",
        ]),
        "eol" => eol::check(&workspace_root()),
        "reminders" => reminders::run(&workspace_root()),
        "drivers" => drivers_check(),
        "lint" => lint(),
        "gate" => gate::run(&workspace_root()),
        "adrs" => adrs::check(&workspace_root()),
        "test" => cargo(&["test", "--workspace"]),
        "cross" => cross(),
        "stacks" => stack_check(),
        // (the OS without them is `cross`'s: each way built, neither rots)
        "old-programs" => emu::old_programs_build(&workspace_root()).map(|_| ()),
        "scope" => scope_check(),
        "emu-apps" => cross()
            .and_then(|()| emu::apps(&workspace_root()))
            .and_then(|()| emu::lists(&workspace_root())),
        "emu-lists" => cross().and_then(|()| emu::lists(&workspace_root())),
        "emu-drivertest" => cross().and_then(|()| {
            emu::drivertest(&workspace_root(), args().nth(2).as_deref() == Some("build"))
        }),
        "emu-videos" => cross().and_then(|()| emu::videos(&workspace_root())),
        "worktree-remove" => args()
            .nth(2)
            .ok_or_else(|| "worktree-remove: the worktree's folder".to_string())
            .and_then(|w| localart::remove_worktree(std::path::Path::new(&w))),
        "rec-replay" => args()
            .nth(2)
            .ok_or_else(|| "rec-replay: the .rpcap file".to_string())
            .and_then(|f| emu::replay(&workspace_root(), std::path::Path::new(&f))),
        "emu-game" if args().nth(2).as_deref() == Some("--xash") => {
            cross().and_then(|()| xash_os()).and_then(|set| {
                // R995: `--maps a,b,c` runs each map in Game Mode's heap and
                // says how much of it each took (default: the kit's map)
                let maps = args()
                    .skip(3)
                    .skip_while(|a| a != "--maps")
                    .nth(1)
                    .unwrap_or_else(|| xashkit::MAP.to_string());
                let mut failed = Vec::new();
                let mut fits = Vec::new();
                for map in maps.split(',').filter(|m| !m.is_empty()) {
                    match emu::game_xash(
                        &workspace_root(),
                        &set.files,
                        args().skip(3).any(|a| a == "--rec"),
                        args().skip(3).any(|a| a == "--headset"),
                        map,
                    ) {
                        Ok(f) => fits.push(format!("{map}: {f}")),
                        Err(e) => {
                            eprintln!("{e}");
                            failed.push(map.to_string());
                        }
                    }
                }
                for f in &fits {
                    eprintln!("    {f}");
                }
                if failed.is_empty() {
                    Ok(())
                } else {
                    Err(format!("emu-game --xash: failed on {}", failed.join(", ")))
                }
            })
        }
        "emu-game" if args().nth(2).as_deref() == Some("--cf") => {
            cross().and_then(|()| emu::game_cf(&workspace_root()))
        }
        "emu-game" if args().nth(2).as_deref() == Some("--swap") => {
            cross().and_then(|()| emu::game_swap(&workspace_root()))
        }
        "emu-game" if args().nth(2).as_deref() == Some("--hang") => {
            cross().and_then(|()| emu::game_hang(&workspace_root()))
        }
        "emu-game" if args().nth(2).as_deref() == Some("--ce") => {
            cross().and_then(|()| emu::game_ce(&workspace_root()))
        }
        "emu-game" if args().nth(2).as_deref() == Some("--ce-threads") => {
            cross().and_then(|()| emu::game_ce_threads(&workspace_root()))
        }
        "emu-game" if args().nth(2).as_deref() == Some("--ce-window") => {
            cross().and_then(|()| emu::game_ce_window(&workspace_root()))
        }
        "emu-game" if args().nth(2).as_deref() == Some("--ce-old-build") => {
            cross().and_then(|()| emu::game_ce_old_build(&workspace_root()))
        }
        // (builds nothing: --ce-old-build has)
        "emu-game" if args().nth(2).as_deref() == Some("--ce-old") => {
            let mut a = args().skip(3);
            match (a.next(), a.next(), a.next().and_then(|s| s.parse().ok())) {
                (Some(folder), Some(program), Some(secs)) => {
                    emu::OldProgram::presses(&a.next().unwrap_or_default()).and_then(|does| {
                        let old = emu::OldProgram {
                            folder: folder.into(),
                            program,
                            secs,
                            does,
                            rec: args().any(|a| a == "--rec"),
                        };
                        emu::game_ce_old(&workspace_root(), old)
                    })
                }
                _ => Err("emu-game --ce-old <folder> <program> <seconds> [presses]".into()),
            }
        }
        "emu-game" if args().nth(2).as_deref() == Some("--ce-other") => {
            cross().and_then(|()| emu::game_ce_other(&workspace_root()))
        }
        "emu-game" if args().nth(2).as_deref() == Some("--ce-crash") => {
            cross().and_then(|()| emu::game_ce_crash(&workspace_root()))
        }
        "emu-game" => cross().and_then(|()| emu::game(&workspace_root())),
        "rec-video" => rec_video(),
        // R620: one slice of rec-video's split render (run by it).
        // R620: the port built for the PC (LegacySync's game videos).
        "xash-pc" if args().nth(2).as_deref() == Some("--model") => {
            xashpc::build_model(&workspace_root())
        }
        "xash-pc" => xashpc::build(&workspace_root()),
        "rec-slice" => {
            let a: Vec<String> = args().skip(2).collect();
            match (
                a.first(),
                a.get(1).and_then(|v| v.parse().ok()),
                a.get(2).and_then(|v| v.parse().ok()),
            ) {
                (Some(card), Some(from), Some(to)) => {
                    emu::rec_slice(&workspace_root(), Path::new(card), from, to)
                }
                _ => Err("usage: cargo xtask rec-slice <card folder> <from> <to>".into()),
            }
        }
        "emu-happy" => cross().and_then(|()| emu::happy(&workspace_root())),
        "emu-covers" => cross().and_then(|()| emu::covers(&workspace_root())),
        #[cfg(windows)]
        "emu-radio" => cross().and_then(|()| {
            let how = args().nth(2);
            let is = |w| how.as_deref() == Some(w);
            emu::radio(&workspace_root(), is("--lists"), is("--late"))
        }),
        #[cfg(windows)]
        "emu-lyrics" => cross().and_then(|()| {
            if args().nth(2).as_deref() == Some("--online") {
                emu::lyrics_online(&workspace_root())
            } else {
                emu::lyrics(&workspace_root())
            }
        }),
        "emu-files" => cross().and_then(|()| emu::files(&workspace_root())),
        "emu-press" => cross().and_then(|()| emu::press(&workspace_root())),
        #[cfg(windows)]
        "emu-legacysync" => cross().and_then(|()| emu::legacysync(&workspace_root())),
        #[cfg(windows)]
        "emu-link-speed" => cross().and_then(|()| emu::link_speed(&workspace_root())),
        #[cfg(windows)]
        "emu-radio-lists" => cross().and_then(|()| emu::radio_lists(&workspace_root())),
        // (a kept recording replayed on the PC needs no image)
        "emu-rec" if std::env::var_os("RP_REC_REPLAY").is_some() => emu::rec(&workspace_root()),
        "emu-rec" => cross().and_then(|()| emu::rec(&workspace_root())),
        "cc" => cc::ready(&workspace_root()).map(|_| ()),
        "xash-eval" => xash::eval(&workspace_root()),
        "xash-modules" => xash_modules().map(|_| ()),
        "xash-os" => xash_os().map(|_| ()),
        "emu-xash" => emu_xash(),
        "xash-kit" => xash_kit().map(|_| ()),
        // R734: the whole-campaign test (build, run [tape ...], report)
        "hl-campaign" => hl_campaign(
            &args().nth(2).unwrap_or_default(),
            &args().skip(3).collect::<Vec<_>>(),
        ),
        // R737: the campaign bot's routes, from the maps
        "hl-route" => hl_route(&args().skip(2).collect::<Vec<_>>()),
        "hl-bot" => hl_bot(&args().skip(2).collect::<Vec<_>>()),
        "hl-tape" => hl_tape(&args().skip(2).collect::<Vec<_>>()),
        "hl-demo-routes" => hl_demo_routes(args().nth(2)),
        "hl-bot-map" => hl_bot_map(args().nth(2)),
        "card-check" => emu::card_check(&args().nth(2).unwrap_or_default()),
        "emu-xash-kit" => emu_xash_kit(args().nth(2).as_deref() == Some("--cf")),
        "xash-profile" => {
            let root = workspace_root();
            let kit = root.join("target").join("xash-kit");
            let file = args()
                .nth(2)
                .map_or_else(|| kit.join("samples.bin"), PathBuf::from);
            let elf = args().nth(3).map_or_else(|| kit.join("elf"), PathBuf::from);
            sampled::run(&file, &elf, &elf.join("rp-port-runner")).and_then(|report| {
                print!("{report}");
                let text = file.with_extension("txt");
                std::fs::write(&text, &report).map_err(|e| format!("{}: {e}", text.display()))?;
                eprintln!("    written to {}", text.display());
                Ok(())
            })
        }
        "emu-chello" => c_hello().and_then(|()| emu::boot_chello(&workspace_root())),
        "emu-picture" => cross().and_then(|()| emu::boot_loader_picture(&workspace_root())),
        "emu-blend" => cross().and_then(|()| emu::boot_loader_blend(&workspace_root())),
        "emu-blend-scale" => cross().and_then(|()| emu::boot_loader_blend_scale(&workspace_root())),
        "emu-blend-filter" => {
            cross().and_then(|()| emu::boot_loader_blend_filter(&workspace_root()))
        }
        "emu-blend-p10g" => cross().and_then(|()| emu::boot_loader_blend_p10g(&workspace_root())),
        "emu-mved-r618" => cross().and_then(|()| emu::boot_loader_mved_r618(&workspace_root())),
        "emu-mbx" => cross().and_then(|()| emu::boot_loader_mbx(&workspace_root())),
        "emu-mbx-blend" => cross().and_then(|()| emu::boot_loader_mbx_blend(&workspace_root())),
        "emu-mbx3d" => cross().and_then(|()| emu::boot_loader_mbx3d(&workspace_root())),
        "emu-glesfeat" => cross().and_then(|()| emu::boot_loader_glesfeat(&workspace_root())),
        "emu-unplug" => cross().and_then(|()| emu::boot_loader_unplug(&workspace_root())),
        "emu-mbx3d-api" => cross().and_then(|()| emu::boot_loader_mbx3d_api(&workspace_root())),
        "emu-tabench-wm" => cross().and_then(|()| emu::boot_loader_tabench_wm(&workspace_root())),
        "emu-tabench" => cross().and_then(|()| emu::boot_loader_tabench(&workspace_root())),
        "emu-gpubench" => cross().and_then(|()| emu::boot_loader_gpubench(&workspace_root())),
        "emu-cs3bus" => cross().and_then(|()| emu::boot_loader_cs3bus(&workspace_root())),
        "emu-cpldbus" => cross().and_then(|()| emu::boot_loader_cpldbus(&workspace_root())),
        "emu-mved" => cross().and_then(|()| emu::boot_loader_mved(&workspace_root())),
        "emu-clocks" => cross().and_then(|()| emu::boot_loader_clocks(&workspace_root())),
        "emu-noise" => cross().and_then(|()| emu::boot_loader_noise(&workspace_root())),
        // (a few mock-ups alone draw from the images already built: the
        // look's own code is in this program)
        "ui-preview" if std::env::var_os("RP_PREVIEW_ONLY").is_some() => {
            ui_preview::run(&workspace_root())
        }
        "ui-preview" => cross().and_then(|()| ui_preview::run(&workspace_root())),
        "motion-cost" => cross().and_then(|()| motion_cost::run(&workspace_root())),
        "emu-today-steps" => cross().and_then(|()| emu::today_steps(&workspace_root())),
        "emu-dock-clock" => cross().and_then(|()| emu::boot_loader_dock_clock(&workspace_root())),
        // (on the images as built: `cross` first)
        "emu-os-cards" => emu::boot_os_cards(&workspace_root()),
        "emu-heap-ratio" => cross().and_then(|()| emu::heap_ratio(&workspace_root())),
        "emu-today-watch" => cross()
            .and_then(|()| emu::today_watch(&workspace_root(), &args().nth(2).unwrap_or_default())),
        "emu-today" => cross()
            .and_then(|()| emu::boot_loader_today(&workspace_root()))
            .and_then(|()| emu::today_replay(&workspace_root()))
            .and_then(|()| emu::today_radar_card(&workspace_root()))
            .and_then(|()| emu::today_look(&workspace_root())),
        "emu-today-pack" => {
            cross().and_then(|()| emu::boot_loader_today_pack(&workspace_root(), 1))
        }
        "emu-music-headset" => cross().and_then(|()| emu::music_headset(&workspace_root())),
        "emu-today-radar-card" => cross().and_then(|()| emu::today_radar_card(&workspace_root())),
        "emu-radar-loop" => cross().and_then(|()| emu::radar_loop(&workspace_root())),
        "emu-buttons" => cross().and_then(|()| emu::buttons(&workspace_root())),
        "emu-buttons-slow" => cross().and_then(|()| emu::buttons_slow(&workspace_root())),
        "emu-typing" => cross().and_then(|()| emu::typing(&workspace_root())),
        // (its own build switch: each part builds what it needs with it)
        "emu-runout" => emu::runout(&workspace_root()),
        "emu-still" => emu::still(&workspace_root(), args().nth(2).as_deref()),
        "emu-savings" => emu::savings(&workspace_root(), args().nth(2).as_deref()),
        "emu-clocksoak" => emu::clocksoak(&workspace_root(), args().nth(2).as_deref()),
        "emu-colors8" => emu::colors8(&workspace_root(), args().nth(2).as_deref()),
        "emu-draws" => emu::draws(&workspace_root(), args().nth(2).as_deref()),
        "emu-volts" => emu::volts(&workspace_root(), args().nth(2).as_deref()),
        "emu-dark" => emu::dark(&workspace_root(), args().nth(2).as_deref()),
        #[cfg(windows)]
        "emu-clock" => emu::clock(&workspace_root(), args().nth(2).as_deref()),
        "emu-wakes" => emu::wakes(&workspace_root(), args().nth(2).as_deref()),
        "look-replay" => lookcheck::make(&workspace_root()),
        #[cfg(windows)]
        "parity-walk" => parity_walk::make(&workspace_root()).map(|()| {
            eprintln!(
                "    load it with RP_TODAY_PARITY_WALK=1 RP_TODAY_REPLAY=1 RP_TODAY_REPLAY_REALTIME=1 RP_TODAY_REPLAY_FILE={} RP_TODAY_REPLAY_GAP_MS={} cargo xtask load rp-today",
                parity_walk::RECORDING,
                parity_walk::GAP_MS
            );
        }),
        #[cfg(windows)]
        "radio-replay" => {
            let out = "target/radio-taps.txt";
            lookcheck::radio_recording(&workspace_root(), &args().nth(2).unwrap_or_default(), out).map(|said| {
                for l in said {
                    eprintln!("    {l}");
                }
                eprintln!(
                    "    {out}: load it with RP_TODAY_REPLAY=1 RP_TODAY_REPLAY_NET=1 RP_TODAY_REPLAY_REALTIME=1 RP_TODAY_REPLAY_FILE={out} RP_TODAY_REPLAY_GAP_MS=65000 cargo xtask load rp-today",
                );
            })
        }
        "fix-replay" => {
            let root = workspace_root();
            let set = std::fs::read(root.join("local/weather-settings.bin")).ok();
            lookcheck::fix_recording(&root, set.as_deref(), lookcheck::FIX_RECORDING).map(|said| {
                for l in said {
                    eprintln!("    {l}");
                }
            })
        }
        "tear-replay" => {
            let root = workspace_root();
            let set = std::fs::read(root.join("local/weather-settings.bin")).ok();
            lookcheck::tear_recording(&root, set.as_deref(), lookcheck::TEAR_RECORDING).map(|said| {
                for l in said {
                    eprintln!("    {l}");
                }
                eprintln!(
                    "    {0}: load it with RP_TODAY_TEAR=1 RP_TODAY_REPLAY=1 RP_TODAY_REPLAY_REALTIME=1 RP_TODAY_REPLAY_FILE={0} RP_TODAY_REPLAY_GAP_MS={1} cargo xtask load rp-today",
                    lookcheck::TEAR_RECORDING,
                    lookcheck::TEAR_FIRST_MS
                );
            })
        }
        "film-replay" => {
            let root = workspace_root();
            let set = std::fs::read(root.join("local/weather-settings.bin")).ok();
            let out = lookcheck::FILM_RECORDING;
            lookcheck::film_recording(&root, set.as_deref(), out).map(|said| {
                for l in said {
                    eprintln!("    {l}");
                }
                eprintln!(
                    "    {out}: load it with RP_TODAY_REPLAY=1 RP_TODAY_REPLAY_REALTIME=1 RP_TODAY_REPLAY_FILE={out} RP_TODAY_REPLAY_GAP_MS=12000 cargo xtask load rp-today",
                );
            })
        }
        "files-replay" => {
            let root = workspace_root();
            let out = lookcheck::FILES_RECORDING;
            lookcheck::files_recording(&root, out)
                .and_then(|()| emu::files_test_folder(&root))
                .map(|dir| {
                    eprintln!(
                        "    {out}: load it with RP_FILE_WRITES=1 RP_TODAY_REPLAY=1 RP_TODAY_REPLAY_REALTIME=1 RP_TODAY_REPLAY_FILE={out} RP_TODAY_REPLAY_GAP_MS=65000 cargo xtask load rp-today; the card's test folder: {}",
                        dir.display()
                    );
                })
        }
        "emu-files-walk" => emu::files_walk(&workspace_root(), args().nth(2).as_deref()),
        "games-replay" => {
            let out = lookcheck::GAMES_RECORDING;
            lookcheck::games_recording(&workspace_root(), out).map(|()| {
                eprintln!(
                    "    {out}: load it with RP_TODAY_REPLAY=1 RP_TODAY_REPLAY_REALTIME=1 RP_TODAY_REPLAY_FILE={out} RP_TODAY_REPLAY_GAP_MS=15000 cargo xtask load rp-today",
                );
            })
        }
        "motion-replay" => {
            let root = workspace_root();
            let set = std::fs::read(root.join("local/weather-settings.bin")).ok();
            lookcheck::motion_recording(&root, set.as_deref(), lookcheck::MOTION_RECORDING).map(|said| {
                for l in said {
                    eprintln!("    {l}");
                }
                eprintln!(
                    "    {}: load it with RP_TODAY_REPLAY=1 RP_TODAY_REPLAY_REALTIME=1 RP_TODAY_REPLAY_FILE={} RP_TODAY_REPLAY_GAP_MS=12000 cargo xtask load rp-today",
                    lookcheck::MOTION_RECORDING,
                    lookcheck::MOTION_RECORDING
                );
            })
        }
        "capture-check" => capture::check(&workspace_root()),
        "capture-film" => capture_film::run(&workspace_root()),
        "look-judge" => lookcheck::judge_file(&args().nth(2).unwrap_or_default()),
        "smoke-grade" => smoke::run(&args().nth(2).unwrap_or_default()),
        "emu-today-look" => cross().and_then(|()| emu::today_look(&workspace_root())),
        "emu-parity" => cross().and_then(|()| emu::today_parity(&workspace_root())),
        "emu-today-tear" => cross().and_then(|()| emu::today_tear_replay(&workspace_root())),
        "emu-today-motion" => cross().and_then(|()| emu::today_motion_replay(&workspace_root())),
        "emu-crash" => cross().and_then(|()| emu::boot_loader_crash(&workspace_root())),
        "emu-probe" => cross().and_then(|()| emu::boot_probe(&workspace_root())),
        "emu-cf" => cross().and_then(|()| emu::boot_loader_cf_alone(&workspace_root())),
        "emu-stale" => cross().and_then(|()| emu::boot_loader_stale_view_alone(&workspace_root())),
        "emu-kernel" => cross().and_then(|()| emu::boot_kernel(&workspace_root())),
        "emu-quantum" => cross().and_then(|()| emu::boot_quantum(&workspace_root())),
        "emu-threads" => cross().and_then(|()| emu::boot_threads(&workspace_root())),
        "emu-trace" => cross().and_then(|()| emu::boot_loader_trace(&workspace_root())),
        "emu-fullsize" => cross().and_then(|()| emu::boot_loader_full_size(&workspace_root())),
        "emu-mtp" => cross().and_then(|()| emu::boot_loader_mtp(&workspace_root())),
        "emu-usb-speed" => cross().and_then(|()| emu::boot_loader_usb_speed(
            &workspace_root(),
            args().nth(2).as_deref() == Some("os"),
        )),
        "emu-usb" => cross().and_then(|()| emu::boot_loader_usb_alone(&workspace_root())),
        "emu-loader" => cross().and_then(|()| emu::boot_loader(&workspace_root())),
        "emu-keepfed" => cross().and_then(|()| emu::boot_loader_keeps_feeding(&workspace_root())),
        "emu-asfound" => cross().and_then(|()| emu::boot_loader_asfound(&workspace_root())),
        "emu-boardbit" => cross().and_then(|()| emu::boot_loader_boardbit(&workspace_root())),
        "emu-handover" => cross().and_then(|()| emu::boot_loader_handover(&workspace_root())),
        "emu-nightlight" => cross().and_then(|()| emu::boot_loader_nightlight(&workspace_root())),
        "emu-cfdetect" => cross().and_then(|()| emu::boot_loader_cfdetect(&workspace_root())),
        "emu-wifiprobe" => cross().and_then(|()| emu::boot_loader_wifiprobe(&workspace_root())),
        "emu-wifistart" => cross().and_then(|()| emu::boot_loader_wifistart(&workspace_root())),
        "emu-wifinet" => cross().and_then(|()| emu::boot_loader_wifinet(&workspace_root())),
        "emu-btstart" => cross().and_then(|()| emu::boot_loader_btstart(&workspace_root())),
        "emu-bthid" => cross().and_then(|()| emu::boot_loader_bthid(&workspace_root())),
        "emu-bta2dp" => cross().and_then(|()| emu::boot_loader_bta2dp(&workspace_root())),
        "emu-bta2dp-song" => cross().and_then(|()| emu::boot_loader_bta2dp_song(&workspace_root())),
        "emu-bthfp" => cross().and_then(|()| emu::boot_loader_bthfp(&workspace_root())),
        "emu-radios" => cross_one("rp-loader")
            .and_then(|()| cross_one("rp-radios"))
            .and_then(|()| emu::boot_loader_radios(&workspace_root())),
        "emu-radios-idle" => {
            cross_one("rp-loader").and_then(|()| emu::boot_loader_radios_idle(&workspace_root()))
        }
        "emu-btpower" => cross().and_then(|()| emu::boot_loader_btpower(&workspace_root())),
        "emu-power" => cross().and_then(|()| emu::boot_loader_power(&workspace_root())),
        "emu-crash-board" => cross().and_then(|()| emu::boot_loader_crash_board(&workspace_root())),
        "emu-today-bt" => cross().and_then(|()| emu::boot_loader_today_bt(&workspace_root())),
        "emu-today-btpad" => cross().and_then(|()| emu::boot_loader_today_btpad(&workspace_root())),
        "emu-today-usb" => cross().and_then(|()| emu::boot_loader_today_usb(&workspace_root())),
        "emu-today-two-links" => {
            cross().and_then(|()| emu::boot_loader_today_two_links(&workspace_root()))
        }
        "emu-today-cards" => cross().and_then(|()| emu::cards_lifted(&workspace_root())),
        "emu-today-btpair" => cross().and_then(|()| emu::btpair(&workspace_root())),
        "emu-today-switches" => cross().and_then(|()| emu::switches(&workspace_root())),
        "emu-today-btsound" => cross().and_then(|()| emu::btsound(&workspace_root())),
        "emu-today-wifi" => cross().and_then(|()| emu::wifijoin(&workspace_root())),
        "emu-kernel-loader" => cross().and_then(|()| emu::boot_loader_kernel(&workspace_root())),
        "emu-display-cal" => cross().and_then(|()| emu::boot_loader_display_cal(&workspace_root())),
        "emu-looks" => cross().and_then(|()| emu::boot_loader_looks(&workspace_root())),
        "emu-os" => cross().and_then(|()| emu::boot_loader_os(&workspace_root())),
        "emu-tone" => cross().and_then(|()| emu::boot_loader_tone(&workspace_root())),
        "emu-audio-s1" => cross().and_then(|()| emu::boot_loader_audio_s1(&workspace_root())),
        "emu-audio-sleep" => cross().and_then(|()| emu::boot_loader_audio_sleep(&workspace_root())),
        "emu-dma-restart" => cross().and_then(|()| emu::boot_loader_dma_restart(&workspace_root())),
        "emu-tone-wake" => cross().and_then(|()| emu::boot_loader_tone_wake(&workspace_root())),
        "emu-audio-s2" => cross().and_then(|()| emu::boot_loader_audio_s2(&workspace_root())),
        "emu-audio-e3" => cross().and_then(|()| emu::boot_loader_audio_e3(&workspace_root())),
        "emu-today-wall" => cross().and_then(|()| emu::boot_loader_today_wall(&workspace_root())),
        "emu-today-sound" => cross().and_then(|()| {
            if args().nth(2).as_deref() == Some("cost") {
                emu::boot_loader_sound_cost(&workspace_root())
            } else {
                emu::boot_loader_today_sound(&workspace_root())
            }
        }),
        "emu-today-hs-sound" => {
            cross().and_then(|()| emu::boot_loader_today_hs_sound(&workspace_root()))
        }
        "emu-silent-pc" => cross().and_then(|()| emu::boot_loader_silent_pc(&workspace_root())),
        "emu-refresh" => cross().and_then(|()| emu::boot_loader_refresh(&workspace_root())),
        "emu-scene" => cross().and_then(|()| emu::boot_loader_scene(&workspace_root(), false)),
        "emu-scene-d1" => cross().and_then(|()| emu::boot_loader_scene(&workspace_root(), true)),
        "emu-screen-measure" => {
            cross().and_then(|()| emu::boot_loader_screen_measure(&workspace_root()))
        }
        "emu-storfast" => cross().and_then(|()| emu::boot_loader_storfast(&workspace_root())),
        "emu-cardlog" => cross().and_then(|()| emu::boot_loader_cardlog(&workspace_root())),
        "emu-format" => cross().and_then(|()| emu::boot_loader_format_alone(&workspace_root())),
        "emu-drive" => cross().and_then(|()| emu::boot_loader_drive_alone(&workspace_root())),
        "emu-cardtest" => emu::boot_loader_card_test(&workspace_root()),
        // Every check that goes through the USB controller, in `emu`'s order
        // (UDC work: the rest of the suite doesn't touch it).
        "emu-usb-suite" => cross()
            .and_then(|()| emu::boot_loader(&workspace_root()))
            .and_then(|()| emu::boot_usb_link(&workspace_root()))
            .and_then(|()| emu::boot_loader_usb(&workspace_root()))
            .and_then(|()| emu::boot_loader_trace(&workspace_root()))
            .and_then(|()| emu::boot_loader_put(&workspace_root()))
            .and_then(|()| emu::boot_loader_put_exfat(&workspace_root()))
            .and_then(|()| emu::boot_loader_cf(&workspace_root()))
            .and_then(|()| emu::boot_loader_format(&workspace_root()))
            .and_then(|()| emu::boot_loader_drive(&workspace_root()))
            .and_then(|()| emu::boot_loader_fallback(&workspace_root()))
            .and_then(|()| emu::boot_loader_locked(&workspace_root()))
            .and_then(|()| emu::boot_loader_backlight(&workspace_root()))
            .and_then(|()| emu::boot_loader_full_size(&workspace_root())),
        "mutants" => mutants::run(&workspace_root(), args().any(|a| a == "--emu")),
        "emu" => cross().and_then(|()| {
            // `RETROPANE_EMU_FROM=<check>` resumes the suite at that check
            // (its function's name), after a known flake stopped it
            // (docs/quality-audit.md C25).
            let checks: &[(&str, EmuCheck)] = &[
                ("boot_hello", emu::boot_hello),
                ("boot_probe", emu::boot_probe),
                ("boot_kernel", emu::boot_kernel),
                ("boot_threads", emu::boot_threads),
                ("boot_quantum", emu::boot_quantum),
                ("boot_light", emu::boot_light),
                ("boot_usb", emu::boot_usb),
                ("boot_loader", emu::boot_loader),
                ("boot_loader_hang", emu::boot_loader_hang),
                ("boot_loader_run_limit", emu::boot_loader_run_limit),
                ("boot_loader_picture", emu::boot_loader_picture),
                ("boot_loader_blend", emu::boot_loader_blend),
                ("boot_loader_blend_scale", emu::boot_loader_blend_scale),
                ("boot_loader_blend_filter", emu::boot_loader_blend_filter),
                ("boot_loader_mbx", emu::boot_loader_mbx),
                ("boot_loader_mbx_blend", emu::boot_loader_mbx_blend),
                ("boot_loader_mbx3d", emu::boot_loader_mbx3d),
                ("boot_loader_glesfeat", emu::boot_loader_glesfeat),
                ("boot_loader_mbx3d_api", emu::boot_loader_mbx3d_api),
                ("boot_loader_tabench", emu::boot_loader_tabench),
                ("boot_loader_gpubench", emu::boot_loader_gpubench),
                ("boot_loader_cs3bus", emu::boot_loader_cs3bus),
                ("boot_loader_cpldbus", emu::boot_loader_cpldbus),
                ("boot_loader_mved", emu::boot_loader_mved),
                ("boot_loader_clocks", emu::boot_loader_clocks),
                ("boot_loader_noise", emu::boot_loader_noise),
                ("boot_loader_today", emu::boot_loader_today),
                ("apps", emu::apps),
                ("game", emu::game),
                ("game_cf", emu::game_cf),
                ("boot_loader_crash", emu::boot_loader_crash),
                ("boot_loader_handover", emu::boot_loader_handover),
                ("boot_loader_asfound", emu::boot_loader_asfound),
                ("boot_loader_boardbit", emu::boot_loader_boardbit),
                ("boot_loader_nightlight", emu::boot_loader_nightlight),
                ("boot_loader_cfdetect", emu::boot_loader_cfdetect),
                ("boot_loader_wifiprobe", emu::boot_loader_wifiprobe),
                ("boot_loader_wifistart", emu::boot_loader_wifistart),
                ("boot_loader_btstart", emu::boot_loader_btstart),
                ("boot_loader_bthid", emu::boot_loader_bthid),
                ("boot_loader_bta2dp", emu::boot_loader_bta2dp),
                ("boot_loader_bta2dp_song", emu::boot_loader_bta2dp_song),
                ("boot_loader_bthfp", emu::boot_loader_bthfp),
                ("boot_loader_btpower", emu::boot_loader_btpower),
                ("boot_loader_power", emu::boot_loader_power),
                ("boot_loader_radios", emu::boot_loader_radios),
                ("boot_loader_radios_idle", emu::boot_loader_radios_idle),
                ("boot_loader_today_bt", emu::boot_loader_today_bt),
                ("boot_loader_today_btpad", emu::boot_loader_today_btpad),
                ("boot_loader_today_usb", emu::boot_loader_today_usb),
                (
                    "boot_loader_today_two_links",
                    emu::boot_loader_today_two_links,
                ),
                ("boot_loader_kernel", emu::boot_loader_kernel),
                ("boot_loader_display_cal", emu::boot_loader_display_cal),
                ("boot_loader_looks", emu::boot_loader_looks),
                ("boot_loader_os", emu::boot_loader_os),
                ("boot_loader_refresh", emu::boot_loader_refresh),
                ("boot_usb_link", emu::boot_usb_link),
                ("boot_loader_usb", emu::boot_loader_usb),
                ("boot_loader_mtp", emu::boot_loader_mtp),
                ("boot_loader_trace", emu::boot_loader_trace),
                ("boot_loader_put", emu::boot_loader_put),
                ("boot_loader_put_exfat", emu::boot_loader_put_exfat),
                ("boot_loader_cf", emu::boot_loader_cf),
                ("boot_loader_format", emu::boot_loader_format),
                ("boot_loader_tone", emu::boot_loader_tone),
                ("boot_loader_audio_s1", emu::boot_loader_audio_s1),
                ("boot_loader_audio_sleep", emu::boot_loader_audio_sleep),
                ("boot_loader_dma_restart", emu::boot_loader_dma_restart),
                ("boot_loader_tone_wake", emu::boot_loader_tone_wake),
                ("boot_loader_audio_s2", emu::boot_loader_audio_s2),
                ("boot_loader_audio_e3", emu::boot_loader_audio_e3),
                ("boot_loader_today_sound", emu::boot_loader_today_sound),
                (
                    "boot_loader_today_hs_sound",
                    emu::boot_loader_today_hs_sound,
                ),
                ("boot_loader_silent_pc", emu::boot_loader_silent_pc),
                ("boot_loader_drive", emu::boot_loader_drive),
                ("boot_loader_stale_view", emu::boot_loader_stale_view),
                ("boot_loader_fallback", emu::boot_loader_fallback),
                ("boot_loader_locked", emu::boot_loader_locked),
                ("boot_loader_backlight", emu::boot_loader_backlight),
                ("boot_loader_full_size", emu::boot_loader_full_size),
                ("boot_loader_keeps_feeding", emu::boot_loader_keeps_feeding),
                ("boot_loader_cardlog", emu::boot_loader_cardlog),
                ("boot_loader_dock_clock", emu::boot_loader_dock_clock),
            ];
            let from = std::env::var("RETROPANE_EMU_FROM").ok();
            let start = match from.as_deref() {
                Some(name) => checks
                    .iter()
                    .position(|(n, _)| *n == name)
                    .ok_or_else(|| format!("RETROPANE_EMU_FROM: no check named {name}"))?,
                None => 0,
            };
            // `RETROPANE_EMU_ONLY=<check>` runs that one check alone (a
            // targeted check for what changed, not the hour-long suite).
            if let Ok(name) = std::env::var("RETROPANE_EMU_ONLY") {
                let (_, check) = checks
                    .iter()
                    .find(|(n, _)| *n == name)
                    .ok_or_else(|| format!("RETROPANE_EMU_ONLY: no check named {name}"))?;
                return check(&workspace_root());
            }
            // Every check timed (R194: where the suite's hour goes,
            // measured before anything runs in parallel), kept in
            // target/emulator/suite-times.txt, slowest first, as it goes.
            let mut times: Vec<(&str, f64)> = Vec::new();
            let suite_t0 = std::time::Instant::now();
            for (name, check) in &checks[start..] {
                let t0 = std::time::Instant::now();
                let r = check(&workspace_root());
                times.push((name, t0.elapsed().as_secs_f64()));
                emu_suite_times(&workspace_root(), &times, suite_t0.elapsed().as_secs_f64());
                r?;
            }
            // The benchmark image's on-target checks (pixel paths, memory,
            // crypto, SD) and no regression past the baseline.
            emu::bench(&workspace_root(), false)
        }),
        "qemu" => emu::build_wsl(&workspace_root()),
        "qemu-pinned" => emu::build_wsl_pinned(&workspace_root()),
        "forecast-convert" => {
            let rest: Vec<String> = std::env::args().skip(2).collect();
            rp_legacysync::dock::forecast::run(&rest)
        }
        "coverage" => cargo(&[
            "llvm-cov",
            "--workspace",
            "--exclude",
            "xtask",
            "--exclude",
            "rp-hello",
            "--exclude",
            "rp-bench",
            "--exclude",
            "rp-bench-suite",
            "--exclude",
            "rp-kernel",
            "--exclude",
            "rp-threads",
            "--exclude",
            "rp-quantum",
            // CLI glue; its logic lives in the tested romdump library.
            "--ignore-filename-regex",
            r"romdump.src.main\.rs",
            "--fail-under-lines",
            "80",
        ]),
        _ => unreachable!(),
    }
}

fn cargo(args: &[&str]) -> Result {
    cargo_with(&mut Command::new(""), args)
}

/// `c`, and all it starts, below the programs (2026-12-14, the Half-Life
/// bot held the PC; the full tests ran at normal priority until
/// 2026-12-16): set where the builds and tests are started, so no one has
/// to remember it.
fn low_priority(c: &mut Command) -> &mut Command {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt as _;
        const BELOW_NORMAL_PRIORITY_CLASS: u32 = 0x4000;
        c.creation_flags(BELOW_NORMAL_PRIORITY_CLASS);
    }
    c
}

/// [`cargo`] with `cmd`'s environment (a [`frame_pointer_build`]'s flags):
/// only its environment is used.
fn cargo_with(cmd: &mut Command, args: &[&str]) -> Result {
    let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".into());
    let mut run = Command::new(cargo);
    low_priority(&mut run);
    for (k, v) in cmd.get_envs() {
        match v {
            Some(v) => run.env(k, v),
            None => run.env_remove(k),
        };
    }
    let status = run
        .args(args)
        .env("RP_BUILD_ID", build_id())
        .env(local_input::VAR, local_inputs(&workspace_root()))
        .current_dir(workspace_root())
        .status()
        .map_err(|e| format!("failed to run cargo: {e}"))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("`cargo {}` failed", args.join(" ")))
    }
}

/// The build scripts' `local/` helper (quality audit C40), for its folder
/// list and variable name.
mod local_input {
    include!("../../tools/build/local_input.rs");
    pub const DIRS: &[&str] = LOCAL_INPUT_DIRS;
    pub const VAR: &str = LOCAL_INPUTS_VAR;
}

/// Quality audit C40: a fingerprint of every file the build scripts read
/// from `local/` (its path, length and modification time), given to every
/// cargo build as `RP_LOCAL_INPUTS`. The scripts watch the variable, so a
/// picture overwritten in place by an older-dated copy, which cargo's time
/// comparison misses, still reruns them. Times alone would do for a copy;
/// a same-length file given its predecessor's exact time is the one change
/// it can't see (only by setting the time on purpose).
fn local_inputs(root: &Path) -> String {
    use std::hash::{Hash, Hasher};
    fn files(dir: &Path, out: &mut Vec<PathBuf>) {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        for e in entries.flatten() {
            let p = e.path();
            // Followed, not the entry's own type: `local/` may be a link.
            if p.is_dir() {
                files(&p, out);
            } else {
                out.push(p);
            }
        }
    }
    let mut h = std::collections::hash_map::DefaultHasher::new();
    for dir in local_input::DIRS {
        dir.hash(&mut h);
        let mut list = Vec::new();
        files(&root.join(dir), &mut list);
        list.sort();
        for f in list {
            f.strip_prefix(root).unwrap_or(&f).hash(&mut h);
            let meta = std::fs::metadata(&f).ok();
            meta.as_ref().map(std::fs::Metadata::len).hash(&mut h);
            meta.and_then(|m| m.modified().ok())
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map(|d| d.as_nanos())
                .hash(&mut h);
        }
    }
    format!("{:016x}", h.finish())
}

/// Gives a cargo command the `local/` inputs' fingerprint (C40).
fn with_local_inputs(cmd: &mut Command) -> &mut Command {
    cmd.env(local_input::VAR, local_inputs(&workspace_root()))
}

/// `cargo xtask codegen-variant <image> <label> <--config ...>...`: the gate's
/// C9 comparisons (code generation) built the same way every time. The
/// image is built with the extra cargo `--config` settings in
/// `target/variants/<label>/`, and its raw binary written there for
/// `cargo xtask load <file.bin>`. Its size is reported against the image's
/// budget but not held to it: a measurement variant is never shipped.
fn codegen_variant(image: &str, rest: &[String]) -> Result {
    let (Some(label), configs) = (rest.first(), &rest[rest.len().min(1)..]) else {
        return Err("usage: cargo xtask codegen-variant <image> <label> <--config ...>...".into());
    };
    if image.is_empty()
        || !label
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-')
        || label.is_empty()
    {
        return Err("codegen-variant: an image name and a label of letters, digits and -".into());
    }
    let mut env = Command::new("");
    let dir = frame_pointer_build(&mut env, image, &format!("target/variants/{label}"));
    let (spec, folder) = target_of(image);
    let mut args: Vec<&str> = vec![
        "build",
        "--release",
        "--target",
        spec,
        "-Zbuild-std=core,alloc,compiler_builtins",
        "-Zjson-target-spec",
        "-p",
        image,
        "--target-dir",
        &dir,
    ];
    for c in configs {
        args.extend(["--config", c.as_str()]);
    }
    eprintln!("==> codegen-variant {image} {label}: {}", configs.join(" "));
    cargo_with(&mut env, &args)?;
    let root = workspace_root();
    let elf = root.join(&dir).join(folder).join("release").join(image);
    let bin = root.join(&dir).join(format!("{image}.bin"));
    // This is the way a bench image goes to the X51v: never one that must
    // hang there.
    stacks::check_variant(&elf, image)?;
    sdkit::raw_binary(&elf, &bin)?;
    let bytes = std::fs::read(&elf).map_err(|e| format!("{}: {e}", elf.display()))?;
    let s = size::measure(&bytes)?;
    let budget = size::BUDGETS.iter().find(|b| b.image == image);
    eprintln!(
        "    {image} ({label}): {} B loaded{}, {} B zeroed RAM; load it with: cargo xtask load {}",
        s.load,
        budget.map_or(String::new(), |b| format!(
            " (the shipped image's budget {}, not held: a measurement variant)",
            b.max_load
        )),
        s.zero,
        bin.display()
    );
    Ok(())
}

/// The commit being built (short hash, `+` if there are uncommitted
/// changes), so a photo of the probe report names its exact build.
fn build_id() -> String {
    let git = |args: &[&str]| {
        Command::new("git")
            .args(args)
            .current_dir(workspace_root())
            .output()
            .ok()
            .filter(|o| o.status.success())
            .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
    };
    let hash = git(&["rev-parse", "--short=8", "HEAD"]).unwrap_or_else(|| "unknown".into());
    let dirty = git(&["status", "--porcelain"]).is_some_and(|s| !s.is_empty());
    if dirty { format!("{hash}+") } else { hash }
}

/// R933 (kit c716246f, 2026-12-21: the user): the kit was built by an xtask
/// from the morning before, so Half-Life started with `+rp_defaults 5`
/// where the source said 7, and the saved keys were kept. Whatever an xtask
/// writes into a kit is its own code's: one older than any file of its
/// source says why, and builds nothing.
fn stale_self(root: &Path) -> Option<String> {
    let built = std::env::current_exe()
        .ok()?
        .metadata()
        .ok()?
        .modified()
        .ok()?;
    let mut newest: Option<(std::time::SystemTime, PathBuf)> = None;
    let mut dirs = vec![root.join("xtask/src")];
    while let Some(d) = dirs.pop() {
        for e in std::fs::read_dir(&d).ok()?.flatten() {
            let path = e.path();
            if path.is_dir() {
                dirs.push(path);
            } else if let Ok(t) = e.metadata().and_then(|m| m.modified())
                && newest.as_ref().is_none_or(|(n, _)| t > *n)
            {
                newest = Some((t, path));
            }
        }
    }
    let (t, path) = newest?;
    (t > built).then(|| {
        format!(
            "this xtask is older than its source ({} changed since it was built): build it again (cargo build -p xtask) and run that one",
            path.display()
        )
    })
}

#[cfg(test)]
#[test]
fn a_kit_is_never_built_by_an_xtask_older_than_its_source() {
    let root = std::env::temp_dir().join(format!("rp-stale-{}", std::process::id()));
    let src = root.join("xtask/src");
    std::fs::create_dir_all(&src).unwrap();
    let f = std::fs::File::create(src.join("main.rs")).unwrap();
    let built = std::env::current_exe()
        .unwrap()
        .metadata()
        .unwrap()
        .modified()
        .unwrap();
    f.set_modified(built - std::time::Duration::from_secs(60))
        .unwrap();
    assert_eq!(stale_self(&root), None, "source older: fine");
    f.set_modified(built + std::time::Duration::from_secs(60))
        .unwrap();
    let why = stale_self(&root).expect("source newer: refused");
    assert!(why.contains("main.rs"), "{why}");
    let _ = std::fs::remove_dir_all(&root);
}

pub(crate) fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("xtask lives one level below the workspace root")
        .to_path_buf()
}

/// A workspace crate, as far as the policy checks care.
struct Crate {
    name: String,
    place: Placement,
    lib_root: Option<PathBuf>,
    deps: Vec<(String, DepKind)>,
}

fn workspace_crates() -> Result<Vec<Crate>> {
    let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".into());
    let out = low_priority(&mut Command::new(cargo))
        .args(["metadata", "--format-version", "1", "--no-deps"])
        .current_dir(workspace_root())
        .output()
        .map_err(|e| format!("cargo metadata: {e}"))?;
    if !out.status.success() {
        return Err("cargo metadata failed".into());
    }
    let meta: Value = serde_json::from_slice(&out.stdout).map_err(|e| e.to_string())?;
    let root = workspace_root();
    let mut crates = Vec::new();
    for pkg in meta["packages"].as_array().into_iter().flatten() {
        let name = pkg["name"].as_str().unwrap_or_default().to_string();
        let manifest = PathBuf::from(pkg["manifest_path"].as_str().unwrap_or_default());
        let dir = manifest.parent().unwrap_or(&root);
        let rel = dir
            .strip_prefix(&root)
            .map_err(|_| format!("{name} is outside the workspace"))?
            .to_string_lossy()
            .replace('\\', "/");
        let place = policy::placement(&rel)
            .ok_or_else(|| format!("{name} ({rel}) is not in a known layer directory"))?;
        let lib_root = pkg["targets"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|t| {
                // a proc macro is a library too (rp-log-macro, os-slim
                // F10): run on the PC while building, never an image
                t["kind"]
                    .as_array()
                    .is_some_and(|k| k.iter().any(|k| k == "lib" || k == "proc-macro"))
            })
            .and_then(|t| t["src_path"].as_str())
            .map(PathBuf::from);
        let deps = pkg["dependencies"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|d| {
                let kind = match d["kind"].as_str() {
                    Some("dev") => DepKind::Dev,
                    Some("build") => DepKind::Build,
                    _ => DepKind::Normal,
                };
                (d["name"].as_str().unwrap_or_default().to_string(), kind)
            })
            .collect();
        crates.push(Crate {
            name,
            place,
            lib_root,
            deps,
        });
    }
    Ok(crates)
}

fn lint() -> Result {
    let crates = workspace_crates()?;
    let mut violations = Vec::new();
    for c in &crates {
        for (dep, kind) in &c.deps {
            // Only workspace-internal edges are layered.
            if let Some(target) = crates.iter().find(|t| &t.name == dep) {
                violations.extend(policy::check_edge(
                    (&c.name, c.place),
                    (&target.name, target.place),
                    *kind,
                ));
            }
        }
        if let Some(lib) = &c.lib_root {
            let src =
                std::fs::read_to_string(lib).map_err(|e| format!("{}: {e}", lib.display()))?;
            violations.extend(policy::check_unsafe_policy(&c.name, c.place, &src));
        }
    }
    // Every text file that is or could be committed: no merge-conflict
    // markers. New files too (not only tracked ones): `apps/api/src/sheet.rs`
    // passed here while it was new and failed once committed (51c450e4).
    let mut inherited = Vec::new();
    let tracked = Command::new("git")
        .args([
            "ls-files",
            "-z",
            "--cached",
            "--others",
            "--exclude-standard",
        ])
        .current_dir(workspace_root())
        .output()
        .map_err(|e| format!("git ls-files: {e}"))?;
    for path in String::from_utf8_lossy(&tracked.stdout).split('\0') {
        if path.is_empty() {
            continue;
        }
        // Binary or unreadable files are skipped: markers are text.
        if let Ok(text) = std::fs::read_to_string(workspace_root().join(path)) {
            violations.extend(policy::check_conflict_markers(path, &text));
            // One crash path for every image (quality audit C38).
            violations.extend(policy::check_crash_path(path, &text));
            violations.extend(policy::check_unchecked_2d(path, &text));
            violations.extend(policy::check_mbxclk_writes(path, &text));
            violations.extend(policy::check_program_glass(path, &text));
            violations.extend(policy::check_climbing_paths(path, &text));
            // Device-run claims point at committed reports (item 2).
            violations.extend(policy::check_run_reports(path, &text));
            // Copied values (quality-audit D1), in Rust sources outside xtask
            // (whose policy code names the tag itself).
            if path.ends_with(".rs") && !path.starts_with("xtask/") {
                let (tags, bad) = policy::inherited_tags(path, &text);
                inherited.extend(tags);
                violations.extend(bad);
            }
        }
    }
    // The checklist's rows and the code's tags agree (R9).
    let list = std::fs::read_to_string(workspace_root().join(policy::INHERITED_LIST))
        .map_err(|e| format!("{}: {e}", policy::INHERITED_LIST))?;
    violations.extend(policy::check_inherited_rows(&list, &inherited));
    let mut items: Vec<(&str, usize)> = Vec::new();
    for t in &inherited {
        match items.iter_mut().find(|(i, _)| *i == t.item) {
            Some((_, n)) => *n += 1,
            None => items.push((&t.item, 1)),
        }
    }
    eprintln!(
        "    {} copied values tagged `inherited:` (docs/research/imitation-audit.md){}",
        inherited.len(),
        if items.is_empty() {
            String::new()
        } else {
            format!(
                ": {}",
                items
                    .iter()
                    .map(|(i, n)| format!("{i} {n}"))
                    .collect::<Vec<_>>()
                    .join(", ")
            )
        }
    );
    if violations.is_empty() {
        eprintln!("    {} crates, no policy violations", crates.len());
        Ok(())
    } else {
        for v in &violations {
            eprintln!("    violation: {v}");
        }
        Err(format!("{} policy violation(s)", violations.len()))
    }
}

/// `measure --profile | --ti1 <file>`, `--table <file>`, `--light found|<counts>`,
/// `--name <text>`, `--dry-run` (C6, docs/design/display-calibration.md).
fn measure_options() -> Result<profile::Options> {
    let a: Vec<String> = args().skip(2).collect();
    let mut o = profile::Options {
        name: "profile".into(),
        ti1: None,
        table: None,
        light: rp_screen_measure::program::StepLight::Counts(432),
        dry: false,
    };
    let mut i = 0;
    let value = |i: usize| {
        a.get(i + 1)
            .cloned()
            .ok_or(format!("{} needs a value", a[i]))
    };
    while i < a.len() {
        match a[i].as_str() {
            "--profile" => i += 1,
            "--dry-run" => {
                o.dry = true;
                i += 1;
            }
            "--ti1" => {
                o.ti1 = Some(value(i)?.into());
                i += 2;
            }
            "--table" => {
                o.table = Some(value(i)?.into());
                i += 2;
            }
            "--name" => {
                o.name = value(i)?;
                i += 2;
            }
            "--light" => {
                let v = value(i)?;
                o.light = if v == "found" {
                    rp_screen_measure::program::StepLight::Found
                } else {
                    let c: u16 = v
                        .parse()
                        .map_err(|_| format!("--light {v}: found or 0-432"))?;
                    if c > 432 {
                        return Err(format!("--light {v}: at most 432"));
                    }
                    rp_screen_measure::program::StepLight::Counts(c)
                };
                i += 2;
            }
            other => return Err(format!("measure: unknown option {other}")),
        }
    }
    Ok(o)
}

/// Images holding a C program: built only by their own commands, with the
/// C toolchain ([`cc`]), never by `cross` (a checkout without the toolchain
/// builds everything else).
const C_IMAGES: &[&str] = &["rp-port-hello", "rp-port-runner"];

/// Builds the first C program's image: the C library, `ports/hello/c` and
/// the Rust image that starts it.
fn c_hello() -> Result {
    let root = workspace_root();
    let (tc, libc) = cc::ready(&root)?;
    cc::program(&root, &tc, &libc, "rpcxx", &root.join("ports/libc"))?;
    cc::program(&root, &tc, &libc, "hello", &root.join("ports/hello/c"))?;
    let mut env = Command::new("");
    env.env("RP_C_LIBS", &libc.lib_dir);
    cargo_with(
        &mut env,
        &[
            "build",
            "--release",
            "--target",
            TARGET_SPEC,
            "-Zbuild-std=core,alloc,compiler_builtins",
            "-Zjson-target-spec",
            "-p",
            "rp-port-hello",
            "--features",
            "c",
        ],
    )
}

/// The libraries linked into every module (ADR-0039 rule 6: what has no
/// state and is hot lives in each module, not behind a call into the
/// runner): the compiler's arithmetic helpers (software floating point,
/// the integer divides), the memory routines (`rp-hal-mem`: the tuned
/// ones every image uses) and `core`, which those two call. They are the
/// very libraries a RetroPane image links, as cargo built them for the
/// X51v: found from cargo's own report of what it built, not by a guess
/// at a file name.
fn arithmetic() -> Result<Vec<PathBuf>> {
    let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".into());
    let out = low_priority(&mut Command::new(cargo))
        .args([
            "build",
            "--release",
            "--target",
            TARGET_SPEC,
            "-Zbuild-std=core,alloc,compiler_builtins",
            "-Zjson-target-spec",
            "-p",
            "rp-hal-mem",
            // The float routines of apps-and-packs.md's layer 2 in place
            // of compiler_builtins' (R282): the modules only.
            "--features",
            "float",
            "--message-format=json",
        ])
        .env("RP_BUILD_ID", build_id())
        .env(local_input::VAR, local_inputs(&workspace_root()))
        .current_dir(workspace_root())
        .stderr(std::process::Stdio::inherit())
        .output()
        .map_err(|e| format!("failed to run cargo: {e}"))?;
    if !out.status.success() {
        return Err("`cargo build -p rp-hal-mem` for the X51v failed".into());
    }
    module_libraries(&String::from_utf8_lossy(&out.stdout))
}

/// The libraries of [`arithmetic`] in cargo's `--message-format=json`
/// report: the `.rlib` of `rp-hal-mem`, `compiler_builtins` and `core`.
fn module_libraries(report: &str) -> Result<Vec<PathBuf>> {
    let mut found = Vec::new();
    for want in ["rp_hal_mem", "compiler_builtins", "core"] {
        let lib = report
            .lines()
            .filter_map(|l| serde_json::from_str::<serde_json::Value>(l).ok())
            .filter(|m| m["reason"] == "compiler-artifact" && m["target"]["name"] == want)
            .find_map(|m| {
                m["filenames"].as_array().and_then(|f| {
                    f.iter()
                        .filter_map(|n| n.as_str())
                        .find(|n| n.ends_with(".rlib"))
                        .map(PathBuf::from)
                })
            })
            .ok_or_else(|| format!("cargo's report names no library for `{want}`"))?;
        found.push(lib);
    }
    Ok(found)
}

/// The module runner's image, built with the C library and the table of
/// what the modules import (both in `libs`): the linked image.
fn build_runner(libs: &Path) -> Result<PathBuf> {
    let mut env = Command::new("");
    env.env("RP_C_LIBS", libs);
    cargo_with(
        &mut env,
        &[
            "build",
            "--release",
            "--target",
            TARGET_SPEC,
            "-Zbuild-std=core,alloc,compiler_builtins",
            "-Zjson-target-spec",
            "-p",
            "rp-port-runner",
            "--features",
            "c",
        ],
    )?;
    Ok(arm_release(&workspace_root()).join("rp-port-runner"))
}

/// The runner's bench build (R734): bare, its own files in `rp-bench`.
fn build_runner_bench(libs: &Path) -> Result<PathBuf> {
    let mut env = Command::new("");
    env.env("RP_C_LIBS", libs);
    cargo_with(
        &mut env,
        &[
            "build",
            "--release",
            "--target",
            TARGET_SPEC,
            "-Zbuild-std=core,alloc,compiler_builtins",
            "-Zjson-target-spec",
            "-p",
            "rp-port-runner",
            "--features",
            "c,bench",
        ],
    )?;
    Ok(arm_release(&workspace_root()).join("rp-port-runner"))
}

/// `cargo xtask hl-route [map ...]` (R737, the roadmap's 7h7): every
/// campaign map's route for the campaign bot (xtask/src/hlroute.rs), the
/// routes into target/hl-route, the summary into
/// docs/reports/hl-campaign/routes.md (all maps only).
fn hl_route(only: &[String]) -> Result {
    let root = workspace_root();
    let md = hlroute::run(&root, &hl_files()?.join("valve"), only)?;
    if md.is_empty() {
        // RP_ROUTE_PROBE: printed, nothing written
    } else if only.is_empty() {
        let dir = root.join("docs").join("reports").join("hl-campaign");
        std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        let f = dir.join("routes.md");
        std::fs::write(&f, md).map_err(|e| format!("{}: {e}", f.display()))?;
        eprintln!("    the summary: {}", f.display());
    } else {
        print!("{md}");
    }
    Ok(())
}

/// `cargo xtask hl-bot [first-map] [seconds]` (R737): the campaign bot
/// on the PC build, its lines into `local/runs/hl-bot.txt`.
/// `cargo xtask hl-demo-routes [folder]` (R782): the generated routes
/// with a speedrun's paths where they lead the same way.
fn hl_demo_routes(dir: Option<String>) -> Result {
    let root = workspace_root();
    let dir = dir.map_or_else(
        || root.join("local").join("hl-demos").join("pack"),
        PathBuf::from,
    );
    let md = hldemo::run(&root, &dir)?;
    let out = root.join("docs").join("reports").join("hl-campaign");
    std::fs::create_dir_all(&out).map_err(|e| format!("{}: {e}", out.display()))?;
    let f = out.join("demo-routes.md");
    std::fs::write(&f, &md).map_err(|e| format!("{}: {e}", f.display()))?;
    eprintln!("    {}", md.lines().nth(2).unwrap_or(""));
    eprintln!("    the summary: {}", f.display());
    Ok(())
}

fn hl_bot(rest: &[String]) -> Result {
    let root = workspace_root();
    let first = rest.first().map_or("c0a0", String::as_str);
    let secs = rest.get(1).and_then(|s| s.parse().ok()).unwrap_or(36_000);
    // its file named when it starts (routes made during a 10 h run don't
    // rename it)
    let name = hlbot::routes(&root).1;
    // The bot reads no pictures, but the PC host draws every frame through
    // the 2700G model, a copy a thread, one per core less two by default:
    // 26 on the PC, 81% of it for hours (2026-12-14). Two for the bot
    // (LEGACYSYNC_THREADS set by hand wins). The command runs itself again
    // with it set (no unsafe env write).
    if std::env::var_os("LEGACYSYNC_THREADS").is_none() {
        // The PC build made first, from the sources as they are (K13,
        // 2026-12-21: a run after the bot's vent fix played the
        // engine.dll of days before, the fix nowhere in it, and its log
        // looked like the old failure; the build is incremental, a
        // moment when nothing changed)
        xashpc::build(&root)?;
        let me = std::env::current_exe().map_err(|e| e.to_string())?;
        // the bot's live log (R782): read while it plays, kept if it stops
        let live = root
            .join("local")
            .join("runs")
            .join(format!("{}-live.txt", hlbot::routes(&root).1));
        let _ = std::fs::write(&live, "");
        eprintln!("    hl-bot: live log {}", live.display());
        // R791 (c2a5d, 2026-12-14: the engine went silent and the run
        // ended, the night's progress with it): a stall (the child's exit
        // 3) keeps the saves and plays on from the last autosave, at most
        // RESUMES times, each attempt's lines added to the live log, so a
        // run reaches the game's end unattended. The bot's own watchdog
        // (bot_rp.c's Bot_Watch) handles a stopped game clock; this, an
        // engine that stops altogether.
        const RESUMES: u32 = 5;
        let base = root
            .join("target")
            .join("hl-bot")
            .join(if name == "hl-bot" {
                "game".into()
            } else {
                format!("game-{name}")
            });
        let mut args: Vec<String> = rest.to_vec();
        let mut log = String::new();
        // put-ons that came just before an engine stop ("map:point;"),
        // handed to the bot so a resume never walks into one again
        // (RP_BOT_AVOID set by hand: a stop seen in an earlier run)
        let mut avoid = std::env::var("RP_BOT_AVOID").unwrap_or_default();
        for attempt in 0..=RESUMES {
            let part = live.with_extension(format!("{attempt}.txt"));
            let code = Command::new(&me)
                .arg("hl-bot")
                .args(&args)
                .env("LEGACYSYNC_THREADS", "2")
                .env("RP_BOT_LOG", &part)
                .env("RP_BOT_AVOID", &avoid)
                .status()
                .map_err(|e| e.to_string())?
                .code();
            let lines = std::fs::read_to_string(&part).unwrap_or_default();
            if let Some(spot) = last_put_on(&lines) {
                avoid.push_str(&spot);
            }
            log.push_str(&lines);
            let _ = std::fs::write(&live, &log);
            match code {
                Some(0) => return Ok(()),
                Some(3) if attempt < RESUMES => {
                    let kept = root
                        .join("local")
                        .join("runs")
                        .join(format!("{name}-saves-{}", attempt + 1));
                    let _ = std::fs::remove_dir_all(&kept);
                    copy_tree(&base.join("valve").join("save"), &kept)?;
                    let line = format!(
                        "rp-bot: the engine stopped (attempt {}); played on from the last autosave, kept in {}\n",
                        attempt + 1,
                        kept.display()
                    );
                    eprint!("    hl-bot: {line}");
                    log.push_str(&line);
                    let first = format!("resume:{}", kept.display());
                    if args.is_empty() {
                        args.push(first);
                    } else {
                        args[0] = first;
                    }
                }
                _ => return Err("hl-bot failed".into()),
            }
        }
        return Err(format!("hl-bot: stopped {RESUMES} times; the run ends"));
    }
    let out = hlbot::run(&root, &hl_files()?.join("valve"), first, secs)?;
    let f = root.join("local").join("runs").join(format!("{name}.txt"));
    std::fs::write(&f, &out).map_err(|e| format!("{}: {e}", f.display()))?;
    print!("{}", out.lines().last().unwrap_or(""));
    println!();
    Ok(())
}

/// `cargo xtask hl-tape record [first-map|from:N|only:N] [secs] | check [N|N,M,..] | play [N]`
/// (K13, R816; hltape.rs, docs/research/hl-taped-run.md): the play-through
/// as a taped, segmented run. Each run's lines to `local/runs/hl-tape-*.txt`;
/// `check` with no number checks every kept segment, two processes side by
/// side, and names each.
/// How `cargo xtask hl-tape` is used.
const HL_TAPE_USAGE: &str = "usage: cargo xtask hl-tape record [first-map|from:N|only:N] [secs] | check [N|N,M,..] | play [N] | emu [secs] | emu-record [first-map|from:N] [secs]";

fn hl_tape(rest: &[String]) -> Result {
    let root = workspace_root();
    let what = rest.first().map_or("", String::as_str);
    let runs = root.join("local").join("runs");
    // two threads for the PC host's model, as hl-bot (the PC runs low
    // priority, 2026-12-14): the command runs itself again with it set,
    // after the PC engine is built from the sources as they are
    if what == "emu" {
        return hl_tape_emu(rest.get(1).and_then(|s| s.parse().ok()).unwrap_or(60));
    }
    if what == "emu-record" {
        return hl_tape_emu_record(
            rest.get(1).map_or("c0a0", String::as_str),
            rest.get(2).and_then(|s| s.parse().ok()).unwrap_or(3600),
        );
    }
    // the words first: a bare `hl-tape` built the PC engine under a
    // running recording before it said how to use it (2026-12-22)
    if !matches!(what, "record" | "check" | "play") {
        return Err(HL_TAPE_USAGE.into());
    }
    if std::env::var_os("LEGACYSYNC_THREADS").is_none() {
        xashpc::build(&root)?;
        let me = std::env::current_exe().map_err(|e| e.to_string())?;
        // `check` with no number: the kept segments shared between two
        // processes (one engine a process: its DLL's state is global), each
        // drawing with one thread, so the PC still gives the run two
        let parts: Vec<Vec<String>> = if what == "check" && rest.get(1).is_none() {
            let segs = hltape::segments(&root);
            if segs.is_empty() {
                return Err("no tapes yet (cargo xtask hl-tape record)".into());
            }
            let w = segs.len().min(2);
            (0..w)
                .map(|k| {
                    let list: Vec<String> =
                        segs.iter().skip(k).step_by(w).map(u32::to_string).collect();
                    vec!["check".to_string(), list.join(",")]
                })
                .collect()
        } else {
            vec![rest.to_vec()]
        };
        let shared = parts.len() > 1;
        let mut kids = Vec::new();
        for (k, args) in parts.iter().enumerate() {
            let tag = if shared {
                format!("{what}-{k}")
            } else {
                what.to_string()
            };
            let live = runs.join(format!("hl-tape-{tag}-live.txt"));
            let _ = std::fs::write(&live, "");
            eprintln!("    hl-tape: live log {}", live.display());
            kids.push(
                Command::new(&me)
                    .arg("hl-tape")
                    .args(args)
                    .env("LEGACYSYNC_THREADS", if shared { "1" } else { "2" })
                    .env("RP_BOT_LOG", &live)
                    .env("RP_TAPE_PART", &tag)
                    .spawn()
                    .map_err(|e| e.to_string())?,
            );
        }
        let mut ok = true;
        for mut c in kids {
            ok &= c.wait().map_err(|e| e.to_string())?.success();
        }
        if shared {
            let all: String = (0..parts.len())
                .map(|k| {
                    std::fs::read_to_string(runs.join(format!("hl-tape-{what}-{k}.txt")))
                        .unwrap_or_default()
                })
                .collect();
            let f = runs.join(format!("hl-tape-{what}.txt"));
            std::fs::write(&f, &all).map_err(|e| format!("{}: {e}", f.display()))?;
            let (taped, exact, not) = hltape::counts(&all);
            println!(
                "    hl-tape {what}: {taped} taped, {exact} replayed exactly, {not} not; lines in {}",
                f.display()
            );
        }
        return if ok {
            Ok(())
        } else {
            Err("hl-tape failed".into())
        };
    }
    let valve = hl_files()?.join("valve");
    let number = |i: usize| rest.get(i).and_then(|s| s.parse::<u32>().ok());
    let modes: Vec<hltape::Mode> = match what {
        "record" => vec![hltape::Mode::Record(
            rest.get(1).cloned().unwrap_or_else(|| "c0a0".into()),
        )],
        // a number, a list ("0,2,4": a share of `check`'s), or every one
        "check" => match rest.get(1) {
            Some(list) => list
                .split(',')
                .map(|n| {
                    n.parse()
                        .map(hltape::Mode::Check)
                        .map_err(|_| format!("hl-tape check: {n} is not a segment's number"))
                })
                .collect::<std::result::Result<_, _>>()?,
            None => hltape::segments(&root)
                .into_iter()
                .map(hltape::Mode::Check)
                .collect(),
        },
        "play" => vec![hltape::Mode::Play(number(1).unwrap_or(0))],
        _ => {
            return Err(HL_TAPE_USAGE.into());
        }
    };
    let secs = if what == "record" {
        number(2).unwrap_or(36_000)
    } else {
        36_000
    };
    let mut all = String::new();
    for mode in &modes {
        let out = match (hltape::run(&root, &valve, mode, secs), mode) {
            (Ok(out), _) => out,
            // one segment's check that could not run is that segment's
            // result: the others are still checked
            (Err(e), hltape::Mode::Check(n)) => {
                format!("rp-tape: segment {n} check failed: {e}\n")
            }
            (Err(e), _) => return Err(e),
        };
        eprint!(
            "{}",
            out.lines()
                .filter(|l| l.starts_with("rp-tape:")
                    && !l.ends_with("taping")
                    && !l.ends_with("playing"))
                .map(|l| format!("    {l}\n"))
                .collect::<String>()
        );
        all.push_str(&out);
    }
    let tag = std::env::var("RP_TAPE_PART").unwrap_or_else(|_| what.to_string());
    let f = runs.join(format!("hl-tape-{tag}.txt"));
    std::fs::write(&f, &all).map_err(|e| format!("{}: {e}", f.display()))?;
    let (taped, exact, not) = hltape::counts(&all);
    println!(
        "    hl-tape {tag}: {taped} taped, {exact} replayed exactly, {not} not; lines in {}",
        f.display()
    );
    Ok(())
}

/// `cargo xtask hl-tape emu [secs]` (K13): the first segment's tape (c0a0,
/// taped on the PC) replayed by the X51v's own kit in the emulator, as the
/// X51v's whole run starts: `+map c0a0`, then the segment's save and load
/// made on the X51v itself (a PC save is never needed there). `secs` of
/// play at most. Whether the PC's tapes replay exactly on the ARM's code
/// and software floats, before the X51v is free; the lines in
/// `local/runs/hl-tape-emu.txt`.
fn hl_tape_emu(secs: u32) -> Result {
    let root = workspace_root();
    let game = hl_files()?;
    let tape = hltape::store(&root).join("tapes").join("000.rpt");
    let bytes = std::fs::read(&tape).map_err(|e| format!("{}: {e}", tape.display()))?;
    // the loader and every other image first, as emu-xash-kit
    cross()?;
    let mut kit = xash_kit()?;
    let line = xashkit::os_args(&format!(
        "+map c0a0 -rptapeplay {} -rpend {secs} -rplimit {} -log +r_norefresh 1",
        hltape::REPEAT,
        xashkit::LIMIT_SECS
    ));
    xashkit::args_fit(&line)?;
    let folder = xashkit::FOLDER;
    for f in &mut kit.card {
        if f.0 == format!("{folder}/args.txt") {
            f.1 = line.clone().into_bytes();
        }
    }
    kit.card
        .push((format!("{folder}/game/valve/tapes/000.rpt"), bytes));
    // and every later tape in the store, so the replay goes on map after
    // map as far as the run's seconds go (an emulator recording checked
    // against its own replay)
    for n in 1..400u32 {
        let t = hltape::store(&root)
            .join("tapes")
            .join(format!("{n:03}.rpt"));
        let Ok(b) = std::fs::read(&t) else { break };
        kit.card
            .push((format!("{folder}/game/valve/tapes/{n:03}.rpt"), b));
    }
    eprintln!("    hl-tape emu: {line}");
    let text = emu::boot_xash_tape(&root, &kit, &game)?;
    let tape_lines: String = text
        .lines()
        .filter_map(|l| l.find("rp-tape:").map(|at| &l[at..]))
        .flat_map(|l| [l, "\n"])
        .collect();
    let f = root.join("local").join("runs").join("hl-tape-emu.txt");
    std::fs::write(&f, &text).map_err(|e| format!("{}: {e}", f.display()))?;
    eprint!(
        "{}",
        tape_lines
            .lines()
            .map(|l| format!("    {l}\n"))
            .collect::<String>()
    );
    let (taped, exact, not) = hltape::counts(&tape_lines);
    println!(
        "    hl-tape emu: {taped} taped, {exact} replayed exactly, {not} not; the run's lines in {}",
        f.display()
    );
    Ok(())
}

/// `hl-tape emu-record [first-map|from:N] [secs]` (K13): the taped
/// recording made on the emulated X51v, the ARM build on the emulated CPU,
/// so its tapes replay on the X51v with the X51v's own soft floats (the
/// PC's, made with hardware floats, drifted there from c1a1 on). The bot
/// and the taping words as `hl-tape record`'s, through the X51v kit's own
/// (`os_args`); the routes on the card; from a stopped recording's segment
/// N its entry save from the store. After the run every tape and entry
/// save it made is copied from the card image into the store
/// (`hltape::store`, `RP_TAPE_HOME` as for the PC's).
fn hl_tape_emu_record(first: &str, secs: u32) -> Result {
    let root = workspace_root();
    let game = hl_files()?;
    let from = hltape::resume_at(first);
    if from.is_none() && !campaign::map_ok(first) {
        return Err(format!("{first}: not a map name or from:N"));
    }
    let store = hltape::store(&root);
    for d in ["tapes", "save"] {
        std::fs::create_dir_all(store.join(d)).map_err(|e| format!("{}: {e}", store.display()))?;
    }
    let (routes, _) = hlbot::routes(&root);
    let routes = std::fs::read(&routes).map_err(|e| format!("{}: {e}", routes.display()))?;
    cross()?;
    let mut kit = xash_kit()?;
    let start = match from {
        Some(n) => format!("+load rpt-{n:03} -rpfrom {n}"),
        None => format!("+map {first}"),
    };
    let line = xashkit::os_args(&format!(
        "{start} -rpbot -rpnoholdend -rptape {} -rpend {secs} -rplimit {secs} -log +r_norefresh 1",
        hltape::REPEAT
    ));
    xashkit::args_fit(&line)?;
    let folder = xashkit::FOLDER;
    let valve = format!("{folder}/game/valve");
    for f in &mut kit.card {
        if f.0 == format!("{folder}/args.txt") {
            f.1 = line.clone().into_bytes();
        }
    }
    kit.card.push((format!("{valve}/rpbot.txt"), routes));
    if let Some(n) = from {
        let save = store.join("save").join(format!("rpt-{n:03}.sav"));
        let bytes = std::fs::read(&save).map_err(|e| format!("{}: {e}", save.display()))?;
        kit.card
            .push((format!("{valve}/save/rpt-{n:03}.sav"), bytes));
    }
    eprintln!("    hl-tape emu-record: {line}");
    let (text, sd) = emu::record_xash_tape(&root, &kit, &game, 256 << 20, secs)?;
    let f = root
        .join("local")
        .join("runs")
        .join("hl-tape-emu-record.txt");
    std::fs::write(&f, &text).map_err(|e| format!("{}: {e}", f.display()))?;
    let mut kept = 0;
    for n in from.unwrap_or(0)..400 {
        let tape = emu::xash_card_read(&sd, &format!("/{valve}/tapes/{n:03}.rpt"))?;
        let save = emu::xash_card_read(&sd, &format!("/{valve}/save/rpt-{n:03}.sav"))?;
        if tape.is_none() && save.is_none() {
            break;
        }
        for (what, bytes) in [
            ("tapes", (tape, format!("{n:03}.rpt"))),
            ("save", (save, format!("rpt-{n:03}.sav"))),
        ] {
            if let (Some(b), name) = bytes {
                let to = store.join(what).join(name);
                std::fs::write(&to, b).map_err(|e| format!("{}: {e}", to.display()))?;
            }
        }
        kept += 1;
    }
    let assists = text
        .lines()
        .filter(|l| l.contains("rp-bot: assist"))
        .count();
    println!(
        "    hl-tape emu-record: {kept} segments kept in {}, {assists} assists; the run's lines in {}",
        store.display(),
        f.display()
    );
    if assists > 0 {
        return Err(format!(
            "{assists} assists: not a playthrough (the pass rule is none)"
        ));
    }
    Ok(())
}

/// `cargo xtask hl-bot-map [log]` (K13): every map visit in a bot run's
/// lines drawn from above with the walk on it ([`hlroute::walk_picture`]),
/// so a run is looked at map by map for a wall walked into again and again.
/// The log by default the live hl-bot run's engine log.
fn hl_bot_map(log: Option<String>) -> Result {
    let root = workspace_root();
    let valve = hl_files()?.join("valve");
    let log = log.map_or_else(
        || {
            root.join("target")
                .join("hl-bot")
                .join("game-hl-bot-taught")
                .join("engine.log")
        },
        PathBuf::from,
    );
    let text = std::fs::read(&log).map_err(|e| format!("{}: {e}", log.display()))?;
    let walks = hlbot::walks(&String::from_utf8_lossy(&text));
    let out = root.join("local").join("runs").join("bot-map");
    let _ = std::fs::remove_dir_all(&out);
    std::fs::create_dir_all(&out).map_err(|e| format!("{}: {e}", out.display()))?;
    for (i, w) in walks.iter().enumerate() {
        if w.at.is_empty() {
            continue;
        }
        let png = hlroute::walk_picture(&valve, &w.map, &w.at, &w.put_ons)?;
        let f = out.join(format!("{i:02}-{}.png", w.map));
        std::fs::write(&f, png).map_err(|e| format!("{}: {e}", f.display()))?;
        println!(
            "    {}: {} places, {} put-ons",
            f.display(),
            w.at.len(),
            w.put_ons.len()
        );
    }
    Ok(())
}

/// The last put-on in a bot's lines, as "map:point;" (R791), when it is
/// the last thing the bot said before its engine stopped.
fn last_put_on(lines: &str) -> Option<String> {
    let last = lines.lines().rev().find(|l| l.starts_with("rp-bot:"))?;
    let rest = last.strip_prefix("rp-bot: assist ")?;
    let (_, rest) = rest.split_once(" on ")?;
    let (map, rest) = rest.split_once(": put ")?;
    let (_, rest) = rest.split_once(", at point ")?;
    let point = rest.split(' ').next()?;
    point.parse::<u32>().ok()?;
    Some(format!("{map}:{point};"))
}

/// `from` copied into `to`, folders and all.
fn copy_tree(from: &Path, to: &Path) -> Result {
    std::fs::create_dir_all(to).map_err(|e| format!("{}: {e}", to.display()))?;
    for e in std::fs::read_dir(from)
        .map_err(|e| format!("{}: {e}", from.display()))?
        .flatten()
    {
        let (s, d) = (e.path(), to.join(e.file_name()));
        if s.is_dir() {
            copy_tree(&s, &d)?;
        } else {
            std::fs::copy(&s, &d).map_err(|e| format!("{}: {e}", s.display()))?;
        }
    }
    Ok(())
}

/// `cargo xtask hl-campaign build | run [tape ...] | report` (R734,
/// `campaign`).
fn hl_campaign(what: &str, rest: &[String]) -> Result {
    let root = workspace_root();
    match what {
        "build" => {
            let set = xash::modules_as(
                &root,
                &arithmetic()?,
                &build_runner_bench,
                xashkit::LOW_MEMORY,
                module::Pool::BARE,
            )?;
            for line in &set.lines {
                eprintln!("    {line}");
            }
            // K13: the bot's own game folder beside them (the kit's
            // settings and the routes the PC run plays), so its X51v run
            // saves nothing into the user's
            let mut files = set.files.clone();
            let kit_game = root.join("target/xash-kit/card/rp-xash/game");
            for (rel, bytes) in files_under(&kit_game)? {
                files.push((format!("{}/{rel}", campaign::BOT_GAME), bytes));
            }
            let routes = hlbot::routes(&root).0;
            files.push((
                format!("{}/valve/rpbot.txt", campaign::BOT_GAME),
                std::fs::read(&routes).map_err(|e| format!("{}: {e} (cargo xtask hl-route)", routes.display()))?,
            ));
            // the PC's tapes (cargo xtask hl-tape record), for the taped
            // run (`hl-campaign taped`)
            let tapes = hltape::store(&root).join("tapes");
            if tapes.is_dir() {
                for (rel, bytes) in files_under(&tapes)? {
                    files.push((format!("{}/valve/tapes/{rel}", campaign::BOT_GAME), bytes));
                }
            }
            campaign::lay_out(&root, &arm_release(&root).join("rp-port-runner"), &files).map(|_| ())
        }
        "run" => campaign::run(&root, rest),
        "bot" => campaign::bot(
            &root,
            rest.first().map_or("c0a0", String::as_str),
            &hlbot::routes(&root).0,
        ),
        "taped" => campaign::taped(&root, &hlbot::routes(&root).0),
        "report" => {
            let kit = git_short(&root)?;
            campaign::write_report(&root, &kit, &hl_files()?.join("valve")).map(|_| ())
        }
        _ => Err(
            "usage: cargo xtask hl-campaign build | run <tape> [tape ...] | report | bot [first-map] | taped"
                .into(),
        ),
    }
}

/// Every file under `dir`, by its path from there with `/` between
/// folders (the kit's game folder: `cargo xtask xash-kit` makes it).
fn files_under(dir: &Path) -> Result<Vec<(String, Vec<u8>)>> {
    let mut out = Vec::new();
    let mut todo = vec![dir.to_path_buf()];
    while let Some(d) = todo.pop() {
        let rd = std::fs::read_dir(&d)
            .map_err(|e| format!("{}: {e} (cargo xtask xash-kit)", d.display()))?;
        for e in rd {
            let p = e.map_err(|e| e.to_string())?.path();
            if p.is_dir() {
                todo.push(p);
            } else {
                let rel = p
                    .strip_prefix(dir)
                    .map_err(|e| e.to_string())?
                    .components()
                    .map(|c| c.as_os_str().to_string_lossy().into_owned())
                    .collect::<Vec<_>>()
                    .join("/");
                out.push((
                    rel,
                    std::fs::read(&p).map_err(|e| format!("{}: {e}", p.display()))?,
                ));
            }
        }
    }
    out.sort();
    Ok(out)
}

/// The checkout's commit, short.
fn git_short(root: &Path) -> Result<String> {
    let out = Command::new("git")
        .args(["rev-parse", "--short=8", "HEAD"])
        .current_dir(root)
        .output()
        .map_err(|e| format!("git: {e}"))?;
    Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
}

/// The runner as Game Mode's game under the OS (os-build.md O4c-6): the
/// HAL's `user` build, linked as a user image; kept beside the bare one
/// (`rp-port-runner-os`), since the two builds share the binary's name.
fn build_runner_os(libs: &Path) -> Result<PathBuf> {
    let mut env = Command::new("");
    env.env("RP_C_LIBS", libs);
    cargo_with(
        &mut env,
        &[
            "build",
            "--release",
            "--target",
            TARGET_SPEC,
            "-Zbuild-std=core,alloc,compiler_builtins",
            "-Zjson-target-spec",
            "-p",
            "rp-port-runner",
            "--features",
            "c,os",
        ],
    )?;
    let release = arm_release(&workspace_root());
    let os = release.join(xash::OS_RUNNER_ELF);
    std::fs::copy(release.join("rp-port-runner"), &os)
        .map_err(|e| format!("{}: {e}", os.display()))?;
    Ok(os)
}

/// `cargo xtask rec-video` (R570 b): see [`emu::rec_video`].
fn rec_video() -> Result {
    let mut input = None;
    let mut dems = None;
    let mut out = None;
    let mut fps = 30;
    let rest: Vec<String> = args().skip(2).collect();
    let mut it = rest.iter();
    while let Some(a) = it.next() {
        let mut val = || {
            it.next()
                .ok_or_else(|| format!("rec-video: {a} needs a value"))
        };
        match a.as_str() {
            "--dems" => dems = Some(PathBuf::from(val()?)),
            "--out" => out = Some(PathBuf::from(val()?)),
            "--fps" => fps = val()?.parse().map_err(|_| "rec-video: --fps: a number")?,
            _ if input.is_none() => input = Some(PathBuf::from(a)),
            _ => return Err(format!("rec-video: what is {a}?")),
        }
    }
    let input: PathBuf = input.ok_or("usage: cargo xtask rec-video <recording.rpcap> [--dems <folder>] [--out <video.avi or .mp4>] [--fps <n>]")?;
    let dems = dems.unwrap_or_else(|| input.parent().map(PathBuf::from).unwrap_or_default());
    let out = out.unwrap_or_else(|| input.with_extension("avi"));
    cross()?;
    let set = xash_os()?;
    emu::rec_video(&workspace_root(), &set.files, &input, &dems, &out, fps)
}

/// `cargo xtask xash-os`: Half-Life under the OS (os-build.md O4c-6): the
/// modules linked for Game Mode's pool against the runner's user build,
/// and the runner packaged as the PE the shell starts.
pub(crate) fn xash_os() -> Result<xash::Set> {
    let root = workspace_root();
    // What it is built from, read before the build (R545's class: os-build
    // packs this runner only while it matches the checkout).
    let inputs = osbuild::runner_inputs(&root)?;
    // The kit's engine build, the one played on the X51v.
    let mut set = xash::modules_as(
        &root,
        &arithmetic()?,
        &build_runner_os,
        xashkit::LOW_MEMORY,
        module::Pool::OS,
    )?;
    let elf = arm_release(&root).join(xash::OS_RUNNER_ELF);
    let bytes = std::fs::read(&elf).map_err(|e| format!("{}: {e}", elf.display()))?;
    let pe = xash::os_runner_pe(&bytes)?;
    let dir = root.join("target").join("xash-modules-os");
    let path = dir.join(xash::OS_RUNNER_PE);
    std::fs::write(&path, &pe).map_err(|e| format!("{}: {e}", path.display()))?;
    let stamp = dir.join(osbuild::RUNNER_STAMP);
    std::fs::write(&stamp, &inputs).map_err(|e| format!("{}: {e}", stamp.display()))?;
    set.lines.push(format!(
        "{}: {} KiB, the runner as Game Mode's game",
        xash::OS_RUNNER_PE,
        pe.len().div_ceil(1024)
    ));
    for line in &set.lines {
        eprintln!("    {line}");
    }
    eprintln!("    written to {}", dir.display());
    // The OS card's folder (O4c-8), when the files are on this PC:
    // `os-build` puts it on the card beside the runner.
    if let Ok(game) = hl_files() {
        // An experiment's words for the OS kit's game too (the same
        // `RETROPANE_XASH_EXTRA` the Half-Life kit reads), e.g. R613's
        // `-rprebuild S`: one forced reset and rebuild of the 2700G.
        let more = std::env::var(xashkit::EXTRA).unwrap_or_default();
        let card = xashkit::os_card(&root, &set.files, &game, &more)?;
        let out = root.join("target").join(xash::OS_CARD);
        let _ = std::fs::remove_dir_all(&out);
        for (name, bytes) in &card {
            let at = out.join(name);
            if let Some(d) = at.parent() {
                std::fs::create_dir_all(d).map_err(|e| format!("{}: {e}", d.display()))?;
            }
            std::fs::write(&at, bytes).map_err(|e| format!("{}: {e}", at.display()))?;
        }
        eprintln!(
            "    the OS card's {} ({} files): {}",
            xashkit::FOLDER,
            card.len(),
            out.display()
        );
    } else {
        eprintln!(
            "    no OS card folder: set {} for the game's prepared files",
            emu::XASH_GAME_ENV
        );
    }
    Ok(set)
}

/// `cargo xtask xash-modules`: the Half-Life port's three modules and the
/// runner they are linked against (ADR-0039), with what the build found.
fn xash_modules() -> Result<xash::Set> {
    let root = workspace_root();
    let set = xash::modules(&root, &arithmetic()?, &build_runner)?;
    for line in &set.lines {
        eprintln!("    {line}");
    }
    let names: Vec<&str> = set.files.iter().map(|f| f.0.as_str()).collect();
    eprintln!(
        "    written to {}: {}",
        root.join("target").join("xash-modules").display(),
        names.join(", ")
    );
    Ok(set)
}

/// `cargo xtask emu-xash`: the modules and the runner built, then booted
/// in the emulator with the modules on the card.
fn emu_xash() -> Result {
    let root = workspace_root();
    let set = xash_modules()?;
    if let Some(game) = std::env::var_os(emu::XASH_GAME_ENV).filter(|g| !g.is_empty()) {
        let output = emu::boot_xash_game(&root, &set.files, Path::new(&game))?;
        eprint!("{output}");
        return Ok(());
    }
    let found = emu::boot_xash(&root, &set.files)?;
    let mut report = String::new();
    for line in set.lines.iter().chain(&found) {
        report.push_str(line);
        report.push('\n');
    }
    for line in &found {
        eprintln!("    {line}");
    }
    let file = root.join("target").join("xash-modules").join("report.txt");
    std::fs::write(&file, report).map_err(|e| format!("{}: {e}", file.display()))?;
    eprintln!("    emu-xash OK; written to {}", file.display());
    Ok(())
}

/// The folder that holds the user's `valve` (`RETROPANE_HL_FILES`, else
/// the PC's copy in `local/hl`): the kit's background is made from it,
/// and the emulator's card.
fn hl_files() -> Result<PathBuf> {
    emu::hl_folder().ok_or_else(|| {
        format!(
            "set {} to the folder that holds the game's `valve`, or copy it to {} (read only; nothing of it goes into the repository)",
            emu::XASH_GAME_ENV,
            emu::XASH_GAME_COPY
        )
    })
}

/// `cargo xtask xash-kit`: the Half-Life port's test run for the X51v
/// laid out in target/xash-kit (xtask/src/xashkit.rs): the modules and
/// the runner built as the low-memory experiment, whatever the
/// environment says, the runner's image and the card's `rp-xash` folder.
fn xash_kit() -> Result<xashkit::Kit> {
    let root = workspace_root();
    let game = hl_files()?;
    let set = xash::modules_as(
        &root,
        &arithmetic()?,
        &build_runner,
        xashkit::LOW_MEMORY,
        module::Pool::BARE,
    )?;
    for line in &set.lines {
        eprintln!("    {line}");
    }
    xashkit::lay_out(
        &root,
        &arm_release(&root).join("rp-port-runner"),
        &set.files,
        &game,
    )
}

/// `cargo xtask emu-xash-kit [--cf]`: the kit built, then its own bytes
/// run under the loader in the emulator from start to their own end.
fn emu_xash_kit(cf: bool) -> Result {
    let root = workspace_root();
    let game = hl_files()?;
    // The loader (and every other image) first: the kit's build of the
    // runner is the last thing to touch the runner's image.
    cross()?;
    let kit = xash_kit()?;
    let found = emu::boot_xash_kit(&root, &kit, &game, cf)?;
    let mut report = String::new();
    for line in &found {
        eprintln!("    {line}");
        report.push_str(line);
        report.push('\n');
    }
    let file = kit.dir.join(if cf {
        "emu-report-cf.txt"
    } else {
        "emu-report.txt"
    });
    std::fs::write(&file, report).map_err(|e| format!("{}: {e}", file.display()))?;
    eprintln!("    emu-xash-kit OK; written to {}", file.display());
    Ok(())
}

/// [`cross`] for one image a load sends (R672): an ordinary OS image is
/// built alone and checked alone (its size budget, its frames), instead of
/// all ~90 (a change to a shared crate made each load rebuild every image
/// while the user waited at the loader, 2026-12-10). The kernel (it embeds
/// the user programs), `rp-today` (its library and binary), the Thumb,
/// frame-pointer and C images, and the user programs take the full build
/// as before. `cargo xtask ci` still builds and checks them all.
pub(crate) fn cross_one(image: &str) -> Result {
    let crates = workspace_crates()?;
    let plain = crates
        .iter()
        .any(|c| c.name == image && matches!(c.place, Placement::Os(_)) && c.lib_root.is_none())
        && !THUMB_IMAGES.contains(&image)
        && !FRAME_POINTER_IMAGES.contains(&image)
        && !C_IMAGES.contains(&image)
        && !userimg::IMAGES.contains(&image)
        && image != policy::MOCK_CRATE
        && image != "rp-kernel"
        && image != "rp-today";
    if !plain {
        return cross();
    }
    cargo_with(
        &mut Command::new(""),
        &[
            "build",
            "--release",
            "--target",
            TARGET_SPEC,
            "-Zbuild-std=core,alloc,compiler_builtins",
            "-Zjson-target-spec",
            "-p",
            image,
        ],
    )?;
    let release = crate::arm_release(&workspace_root());
    size::check(&release, &[image])?;
    frames::check(&release, &[image])
}

fn cross() -> Result {
    // A test repeated on images already built (copied aside, named by
    // CARGO_TARGET_DIR), so a race can be hunted over many runs while the
    // code is worked on: never for a result that stands for the tree.
    if std::env::var_os("RP_EMU_BUILT").is_some() {
        println!("    the images as already built (RP_EMU_BUILT): nothing compiled or checked");
        return Ok(());
    }
    let crates = workspace_crates()?;
    build_images(&crates, None)?;
    // Bare-metal images: OS crates that are binaries only.
    let images: Vec<&str> = crates
        .iter()
        .filter(|c| matches!(c.place, Placement::Os(_)) && c.lib_root.is_none())
        .map(|c| c.name.as_str())
        .filter(|n| !C_IMAGES.contains(n))
        .collect();
    let release = crate::arm_release(&workspace_root());
    size::check(&release, &images)?;
    frames::check(&release, &images)?;
    check_game_build()
}

/// Game Mode's game as its crates are built for it: the runner's `os`
/// feature list (ports/runner/Cargo.toml) turns on each crate's `user`
/// build (`rt` from urt.rs, the crash path as a game has it), which no
/// other build compiles. The runner itself needs the C toolchain and the
/// engine's sources (`xash-os`), so `cross` checks the crates under it,
/// with the runner's own list, read each time so a crate added there is
/// checked too. Without it, a change to `rt` alone broke only `xash-os`,
/// found at a kit (os-slim F4, 2026-12-22).
fn check_game_build() -> Result {
    let path = workspace_root().join("ports/runner/Cargo.toml");
    let toml = std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    let features = feature_list(&toml, "os")
        .ok_or_else(|| format!("{}: no `os` feature list", path.display()))?;
    let mut args = vec![
        "check",
        "--release",
        "--target",
        TARGET_SPEC,
        "-Zbuild-std=core,alloc,compiler_builtins",
        "-Zjson-target-spec",
    ];
    let packages = game_packages(&features);
    for p in &packages {
        args.extend(["-p", p]);
    }
    let joined = features.join(",");
    args.extend(["--features", &joined]);
    cargo_with(&mut Command::new(""), &args)?;
    println!(
        "    Game Mode's game: {} crates checked in its user build ({joined})",
        packages.len()
    );
    Ok(())
}

/// The quoted entries of `[features]`' list `name` in a Cargo.toml (one
/// entry a line or several, comments skipped).
fn feature_list(toml: &str, name: &str) -> Option<Vec<String>> {
    let features = toml.split("\n[features]").nth(1)?;
    let features = features.split("\n[").next()?;
    let start = features
        .lines()
        .position(|l| l.trim_start().starts_with(&format!("{name} =")))?;
    let mut list = String::new();
    for line in features.lines().skip(start) {
        let line = line.split('#').next().unwrap_or("");
        list.push_str(line);
        if line.contains(']') {
            break;
        }
    }
    let inside = list.split_once('[')?.1.split(']').next()?;
    Some(
        inside
            .split(',')
            .map(|s| s.trim().trim_matches('"').to_string())
            .filter(|s| !s.is_empty())
            .collect(),
    )
}

/// The crates a feature list names (`crate/feature`), each once.
fn game_packages(features: &[String]) -> Vec<&str> {
    let mut out: Vec<&str> = Vec::new();
    for f in features {
        if let Some((p, _)) = f.split_once('/')
            && !out.contains(&p)
        {
            out.push(p);
        }
    }
    out
}

/// P6 (docs/design/weather-rule0.md): every image built again with the
/// compiler's own frame sizes, in a folder of its own (the flag in `target`
/// would rebuild it for every other build), checked frame by frame and
/// path by path. A CI step of its own, so the emulator's commands don't pay
/// for a second build.
fn stack_check() -> Result {
    let root = workspace_root();
    // The key before the build: code changed while it ran stays unstamped.
    let key = stacks::tree_key(&root)?;
    let crates = workspace_crates()?;
    build_images(&crates, Some(stacks::DIR))?;
    stacks::check(&crates_built(&crates, stacks::DIR))?;
    if stacks::tree_key(&root)? == key {
        std::fs::write(root.join(stacks::STAMP), key)
            .map_err(|e| format!("{}: {e}", stacks::STAMP))?;
    }
    Ok(())
}

/// The OS crates whose image was built into `dir`'s ARM and Thumb release
/// folders (a crate with a library and a binary too, as `rp-today`).
fn crates_built(crates: &[Crate], dir: &str) -> Vec<PathBuf> {
    let root = workspace_root().join(dir);
    let release = root.join("armv5te-x51v-none-eabi/release");
    crates
        .iter()
        .filter(|c| matches!(c.place, Placement::Os(_)))
        .map(|c| release.join(&c.name))
        .filter(|p| p.is_file())
        .collect()
}

/// Builds every image into `target` (`stack_dir` `None`), or into the
/// folder `stack_dir` with `-Zemit-stack-sizes` ([`stacks`]), the same
/// way: user images, the OS crates, the Thumb and frame-pointer ones.
fn build_images(crates: &[Crate], stack_dir: Option<&str>) -> Result {
    let flags = |more: Option<&str>| {
        let all: Vec<&str> = more
            .into_iter()
            .chain(stack_dir.map(|_| stacks::FLAG))
            .collect();
        if all.is_empty() {
            return String::new();
        }
        // RUSTFLAGS replaces the targets' own flags: given again (once: a
        // frame-pointer image's flags carry them already)
        let mut f = all.join(" ");
        if !f.contains(TARGET_FLAGS) {
            f.push(' ');
            f.push_str(TARGET_FLAGS);
        }
        f
    };
    let env = |more: Option<&str>| {
        let mut cmd = Command::new("");
        let f = flags(more);
        if !f.is_empty() {
            cmd.env("RUSTFLAGS", f);
        }
        cmd
    };
    let dir_args: Vec<&str> = stack_dir.map_or(vec![], |d| vec!["--target-dir", d]);
    let base = stack_dir.map_or_else(
        || target_dir(&workspace_root()),
        |d| workspace_root().join(d),
    );
    let release = base.join("armv5te-x51v-none-eabi/release");
    // User process images first: the kernel image embeds them (its build
    // script reads `<name>.pe` next to them).
    let mut user = vec![
        "build",
        "--release",
        "--target",
        TARGET_SPEC,
        "-Zbuild-std=core,alloc,compiler_builtins",
        "-Zjson-target-spec",
    ];
    user.extend(&dir_args);
    // One build each: a build's features are unified, and a process's
    // runtime (`runtime`) and an app program's (`app`) each bring a panic
    // handler.
    for name in userimg::IMAGES {
        let mut one = user.clone();
        one.extend(["-p", name]);
        cargo_with(&mut env(None), &one)?;
    }
    userimg::package_all(&release)?;
    let mut args = vec![
        "build".to_string(),
        "--release".into(),
        "--target".into(),
        TARGET_SPEC.into(),
        "-Zbuild-std=core,alloc,compiler_builtins".into(),
        "-Zjson-target-spec".into(),
    ];
    args.extend(dir_args.iter().map(|a| (*a).to_string()));
    for c in crates
        .iter()
        .filter(|c| matches!(c.place, Placement::Os(_)) && c.name != policy::MOCK_CRATE)
        // Built on their own above: a build's features are unified, and a
        // program's runtime (its panic handler) mustn't reach the kernel.
        .filter(|c| !userimg::IMAGES.contains(&c.name.as_str()))
        .filter(|c| !C_IMAGES.contains(&c.name.as_str()))
    {
        args.push("-p".into());
        args.push(c.name.clone());
    }
    let refs: Vec<&str> = args.iter().map(String::as_str).collect();
    cargo_with(&mut env(None), &refs)?;
    // The HAL as a game sees it (`user`: `urt.rs` for `rt`, no exception
    // entry or threads): only the port runner links it, which this build
    // doesn't, so a kernel-only call in a shared module (R964: the guarded
    // lends, 9478bd25, broke the runner's build and reached main) is
    // checked here, in seconds.
    let mut game_hal = vec![
        "check",
        "--release",
        "--target",
        TARGET_SPEC,
        "-Zbuild-std=core,alloc,compiler_builtins",
        "-Zjson-target-spec",
        "-p",
        "rp-hal-pxa27x",
        "--features",
        "user",
    ];
    game_hal.extend(&dir_args);
    cargo_with(&mut env(None), &game_hal)?;
    // ADR-0015: these images are built as Thumb code (the HAL's assembly
    // stays ARM, marked per function), then put where the ARM build put
    // them, so everything downstream (sizes, the emulator, the SD kit) uses
    // them unchanged. Reverting to all-ARM is emptying this list.
    for image in THUMB_IMAGES {
        let mut thumb = vec![
            "build",
            "--release",
            "--target",
            THUMB_TARGET_SPEC,
            "-Zbuild-std=core,alloc,compiler_builtins",
            "-Zjson-target-spec",
            "-p",
            image,
        ];
        thumb.extend(&dir_args);
        cargo_with(&mut env(None), &thumb)?;
        let from = base.join("thumbv5te-x51v-none-eabi/release").join(image);
        let to = release.join(image);
        std::fs::copy(&from, &to).map_err(|e| format!("{}: {e}", from.display()))?;
    }
    // ADR-0001: these images are built with frame pointers (their crash
    // report walks the chain), in a folder of their own, then put where the
    // build above put them, as the Thumb ones are.
    for image in FRAME_POINTER_IMAGES {
        if THUMB_IMAGES.contains(image) {
            return Err(format!(
                "{image}: in both the Thumb and the frame-pointer lists (the walker follows ARM                  code's chain only)"
            ));
        }
        let mut fp = Command::new("");
        let dir = frame_pointer_build(&mut fp, image, stack_dir.unwrap_or("target"));
        if dir == stack_dir.unwrap_or("target") {
            // `RP_MAY_OMIT=1`: built may-omit above, where it stays (a copy
            // onto itself could empty it).
            continue;
        }
        let fp_flags = fp
            .get_envs()
            .find(|(k, _)| *k == "RUSTFLAGS")
            .and_then(|(_, v)| v)
            .map(|v| v.to_string_lossy().into_owned());
        cargo_with(
            &mut env(fp_flags.as_deref()),
            &[
                "build",
                "--release",
                "--target",
                TARGET_SPEC,
                "-Zbuild-std=core,alloc,compiler_builtins",
                "-Zjson-target-spec",
                "-p",
                image,
                "--target-dir",
                &dir,
            ],
        )?;
        let from = workspace_root()
            .join(&dir)
            .join("armv5te-x51v-none-eabi/release")
            .join(image);
        let to = release.join(image);
        std::fs::copy(&from, &to).map_err(|e| format!("{}: {e}", from.display()))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    /// `cross` checks Game Mode's game with the runner's own `os` list: read
    /// from the real Cargo.toml, every `user` build named, each crate once.
    #[test]
    fn the_game_build_check_reads_the_runners_own_feature_list() {
        let toml = std::fs::read_to_string(
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../ports/runner/Cargo.toml"),
        )
        .unwrap();
        let features = super::feature_list(&toml, "os").unwrap();
        assert!(features.iter().any(|f| f == "rp-image/user"));
        assert!(features.iter().any(|f| f == "rp-hal-pxa27x/user"));
        let packages = super::game_packages(&features);
        assert!(packages.contains(&"rp-image") && packages.contains(&"rp-port"));
        // a list over lines with comments, a name that only starts alike, and
        // a repeated crate
        let made = "[package]\nname = \"x\"\n[features]\nosx = [\"no/no\"]\nos = [\n  # why\n  \"a/user\", \"b/user\", # more\n  \"a/os\",\n]\n[dependencies]\nc = 1\n";
        let f = super::feature_list(made, "os").unwrap();
        assert_eq!(f, ["a/user", "b/user", "a/os"]);
        assert_eq!(super::game_packages(&f), ["a", "b"]);
        assert!(super::feature_list(made, "none").is_none());
    }

    #[test]
    fn the_put_on_before_an_engine_stop_is_named_for_the_resume() {
        let stopped = "rp-bot: playing again\nrp-bot: assist 3 on c2a5d: put 516 units on, at point 13 of 69 (426 -514 -288)\nengine noise\n";
        assert_eq!(super::last_put_on(stopped).as_deref(), Some("c2a5d:13;"));
        // the bot said something after the put-on: it wasn't the stop
        let after = "rp-bot: assist 3 on c2a5d: put 516 units on, at point 13 of 69 (1 2 3)\nrp-bot: playing again\n";
        assert_eq!(super::last_put_on(after), None);
        assert_eq!(super::last_put_on(""), None);
    }

    /// Class guard (R620, 2026-12-08: `rec-slice` was given a `run_step`
    /// arm but not a place in `main`'s list of steps, so every slice the
    /// split render started printed the usage and failed): each command
    /// `run_step` answers is in `main`'s list that sends commands to it.
    #[test]
    fn every_command_run_step_answers_is_reachable_from_main() {
        let src = include_str!("main.rs");
        let quoted = |s: &str| -> Vec<String> {
            s.split('"')
                .skip(1)
                .step_by(2)
                .map(str::to_string)
                .collect()
        };
        let list_end = src
            .find("=> run_step(&cmd)")
            .expect("main's list ends at run_step(&cmd)");
        let list_start = src[..list_end].rfind("\n        \"").unwrap_or(0);
        let mut list = Vec::new();
        for line in src[list_start..list_end].lines() {
            let t = line.trim();
            if t.starts_with('"') || t.starts_with("| \"") {
                list.extend(quoted(t));
            }
        }
        let body_at = src.find("\nfn run_step(").expect("fn run_step");
        let body = &src[body_at..];
        let body = &body[..body.find("\n}\n").expect("run_step's end")];
        let mut missing = Vec::new();
        for line in body.lines() {
            let t = line.trim_start();
            // An arm at match depth: `"name" =>` or `"a" | "b" =>`, 8 spaces in.
            if line.starts_with("        \"") && !line.starts_with("         ") && t.contains("=>")
            {
                let head = &t[..t.find("=>").unwrap_or(0)];
                // a guard's own words (`"emu-game" if ... == Some("--xash")`) aren't names
                let head = head.find(" if ").map_or(head, |i| &head[..i]);
                for name in quoted(head) {
                    if !list.contains(&name) {
                        missing.push(name);
                    }
                }
            }
        }
        assert!(list.len() > 20, "main's list read short: {list:?}");
        assert!(
            missing.is_empty(),
            "run_step answers these but main never sends them: {missing:?}"
        );
    }

    /// Class guard for the relay's PowerShell (2026-11-14: `"ICAL $n: ..."`
    /// stopped the whole relay script from parsing, so the device run had
    /// no internet): in PowerShell `$name:` inside a string is a drive or
    /// scope reference; only the scopes are meant. Every `$word:` in the
    /// xtask sources' PowerShell must be `$script:`, `$env:`, `$global:` or
    /// `$using:` (a variable before a colon is written `${name}`).
    #[test]
    fn powershell_strings_have_no_variable_before_a_colon() {
        let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let scopes = ["script", "env", "global", "using", "local", "private"];
        let mut found = Vec::new();
        let mut dirs = vec![src];
        while let Some(dir) = dirs.pop() {
            for entry in std::fs::read_dir(&dir).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    dirs.push(path);
                    continue;
                }
                if !path.extension().is_some_and(|e| e == "rs") {
                    continue;
                }
                let text = std::fs::read_to_string(&path).unwrap();
                for (n, line) in text.lines().enumerate() {
                    // Comments explain the rule; scripts are in strings.
                    if line.trim_start().starts_with("//") {
                        continue;
                    }
                    let b = line.as_bytes();
                    for k in 0..b.len() {
                        if b[k] != b'$' {
                            continue;
                        }
                        let w: Vec<u8> = b[k + 1..]
                            .iter()
                            .copied()
                            .take_while(|c| c.is_ascii_alphanumeric() || *c == b'_')
                            .collect();
                        let after = k + 1 + w.len();
                        if !w.is_empty()
                            && b.get(after) == Some(&b':')
                            && b.get(after + 1) != Some(&b':')
                            && !scopes.contains(
                                &std::str::from_utf8(&w)
                                    .unwrap()
                                    .to_ascii_lowercase()
                                    .as_str(),
                            )
                        {
                            found.push(format!("{}:{}: {}", path.display(), n + 1, line.trim()));
                        }
                    }
                }
            }
        }
        assert!(
            found.is_empty(),
            "a variable before a colon in PowerShell: {found:#?}"
        );
    }

    /// Class guard for the light look's keep mark (`rp_app::kit::keep`:
    /// an alpha whose low nibble is 0xD): no colour written in the shell,
    /// the apps or the renderer has it by accident, or the light look
    /// would leave it unmapped. The CRC constant and the mark itself are
    /// allowed by name.
    #[test]
    fn no_colour_carries_the_keep_mark_by_accident() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
        let allowed = ["0xEDB8_8320", "0x0D00_0000"];
        let mut found = Vec::new();
        let mut dirs = vec![
            root.join("apps"),
            root.join("shell/core/src"),
            root.join("drivers/draw/src"),
        ];
        while let Some(dir) = dirs.pop() {
            for entry in std::fs::read_dir(&dir).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    dirs.push(path);
                } else if path.extension().is_some_and(|e| e == "rs") {
                    let text = std::fs::read_to_string(&path).unwrap();
                    let b = text.as_bytes();
                    for k in 0..b.len().saturating_sub(11) {
                        let w = &b[k..k + 11];
                        let before = &b[k.saturating_sub(10)..k];
                        if w[0] == b'0'
                            && w[1] == b'x'
                            && w[3].eq_ignore_ascii_case(&b'd')
                            && w[6] == b'_'
                            && w[2..].iter().all(|c| c.is_ascii_hexdigit() || *c == b'_')
                            && !allowed.iter().any(|a| a.as_bytes() == w)
                            && !before.windows(5).any(|x| x == b"keep(")
                        {
                            found.push(format!(
                                "{}: {}",
                                path.display(),
                                String::from_utf8_lossy(w)
                            ));
                        }
                    }
                }
            }
        }
        assert!(found.is_empty(), "colours with the keep mark: {found:?}");
    }

    #[test]
    fn a_check_tests_the_code_that_ships() {
        use super::{TARGET_SPEC, THUMB_IMAGES, THUMB_TARGET_SPEC, target_of};
        for image in THUMB_IMAGES {
            assert_eq!(target_of(image).0, THUMB_TARGET_SPEC, "{image}");
        }
        assert_eq!(target_of("rp-kernel").0, TARGET_SPEC);
        // and no variant's build names a target of its own
        let emu = include_str!("emu/mod.rs");
        let build = emu.split("fn variant_image_build").nth(1).unwrap();
        let build = build.split("\nfn ").next().unwrap();
        assert!(build.contains("target_of(image)") && !build.contains("TARGET_SPEC"));
    }

    /// Class guard for stale images: no xtask source names the X51v's build
    /// folder under `target` itself; every path comes from `arm_release`.
    #[test]
    fn image_paths_come_from_arm_release() {
        let folders = [
            ["target/", "armv5te-x51v-none-eabi"].concat(),
            ["target/", "thumbv5te-x51v-none-eabi"].concat(),
        ];
        let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut found = Vec::new();
        // Every source file, in subfolders too (`emu/`).
        let mut files = Vec::new();
        let mut dirs = vec![src];
        while let Some(dir) = dirs.pop() {
            for entry in std::fs::read_dir(&dir).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    dirs.push(path);
                } else {
                    files.push(path);
                }
            }
        }
        assert!(
            files.iter().any(|f| f.ends_with("emu/mtp.rs")),
            "the walk sees subfolders"
        );
        for path in files {
            let text = std::fs::read_to_string(&path).unwrap();
            for (n, line) in text.lines().enumerate() {
                if folders.iter().any(|f| line.contains(f.as_str())) {
                    found.push(format!("{}:{}", path.display(), n + 1));
                }
            }
        }
        assert!(
            found.is_empty(),
            "image paths outside arm_release: {found:?}"
        );
    }

    #[test]
    fn the_modules_arithmetic_is_found_in_cargo_s_report() {
        let line = |name: &str, files: &str| {
            format!(
                "{{\"reason\":\"compiler-artifact\",\"target\":{{\"name\":\"{name}\"}},\"filenames\":[{files}]}}\n"
            )
        };
        let mut report =
            String::from("warning: not a message\n{\"reason\":\"build-script-executed\"}\n");
        report += &line(
            "core",
            "\"/t/deps/libcore-1a.rlib\",\"/t/deps/libcore-1a.rmeta\"",
        );
        report += &line(
            "compiler_builtins",
            "\"/t/deps/libcompiler_builtins-2b.rmeta\",\"/t/deps/libcompiler_builtins-2b.rlib\"",
        );
        report += &line("rp_hal_api", "\"/t/deps/librp_hal_api-9.rlib\"");
        report += &line("rp_hal_mem", "\"/t/deps/librp_hal_mem-3c.rlib\"");
        report += "{\"reason\":\"build-finished\",\"success\":true}\n";
        // The memory routines first, then the arithmetic, then what both
        // call: the order the linker reads them in.
        assert_eq!(
            super::module_libraries(&report),
            Ok(vec![
                super::PathBuf::from("/t/deps/librp_hal_mem-3c.rlib"),
                super::PathBuf::from("/t/deps/libcompiler_builtins-2b.rlib"),
                super::PathBuf::from("/t/deps/libcore-1a.rlib"),
            ])
        );
        // One of them missing from the report is an error, not a link
        // that silently imports the arithmetic from somewhere else.
        let without: String = report
            .lines()
            .filter(|l| !l.contains("compiler_builtins"))
            .map(|l| format!("{l}\n"))
            .collect();
        let err = super::module_libraries(&without).expect_err("missing");
        assert!(err.contains("compiler_builtins"));
        assert!(super::module_libraries("").is_err());
    }

    #[test]
    fn arm_release_follows_cargo_target_dir() {
        let root = Path::new("/w");
        // The variable is the process's; this test only reads it.
        let want = match std::env::var_os("CARGO_TARGET_DIR").filter(|d| !d.is_empty()) {
            Some(d) => root.join(d),
            None => root.join("target"),
        };
        assert_eq!(
            super::arm_release(root),
            want.join("armv5te-x51v-none-eabi/release")
        );
    }
}
