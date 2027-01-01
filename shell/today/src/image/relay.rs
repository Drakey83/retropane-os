//! The dock's dev relay in the shell's loop (R787a, out of `fn main`):
//! the port polled, the shell's questions sent, the answers handed back.

#[allow(clippy::wildcard_imports)]
use super::*;

/// The PC's own millisecond count as the port last heard it (docs/hw/udc.md).
const UDCFNR: usize = 0x14;

/// H1: when the pipe's stream is asked for its bytes.
static PIPE_PACE: rt::Global<rp_player::dock::Pace> = rt::Global::new(rp_player::dock::Pace::new());

/// The dock's dev relay: the port polled each pass; the shell's next
/// question sent when none is waiting, its answer read into the RAM pool
/// and handed back whole (weather-settings-build.md).
#[inline(never)]
// cold: once an occasion, a log or a check (built for size: R787a's
// call boundaries kept the image in its budget)
#[cfg_attr(target_os = "none", optimize(size))]
#[allow(clippy::too_many_arguments)]
pub(super) fn relay_pass(
    ls: &mut Loop<'static>,
    now_ms: u64,
    shell: &mut Shell,
    kept: &mut KeptMap,
    radar: &mut Option<RadarMem>,
    def_file: &mut [u8],
    maker: &mut rp_today::Maker<'static>,
    radar_job: &mut Option<crate::image::weather::Job>,
    gfx: &mut rp_graphics::Graphics<'static, rp_hal_pxa27x::Mmio, Vram>,
    spans_shown: &mut [Option<(u16, u16)>; rp_today::rain::BANDS],
    card: &mut Option<(crate::image::Card, u32)>,
) {
    if wakes::dock_gone(now_ms) {
        // the check's played dock is gone: nothing asked, nothing waited for
        if let Some(n) = ls.net.as_mut() {
            n.reset();
        }
        return;
    }
    // (R892) a forecast answer kept on the card at a pass nothing moves
    // (113-128 ms a write on the X51v, today-0170s: inside a movement it
    // held the frame), or after 5 s whatever moves; its bytes stay in the
    // answer's buffer meanwhile, no question asked over them
    forecast_owed_pass(ls, shell, card, now_ms);
    // The dock's dev relay: the port polled each pass; the shell's
    // next question sent when none is waiting, its answer read into
    // the RAM pool and handed back whole (weather-settings-build.md
    // "The dock link, version 2").
    if let Some(n) = ls.net.as_mut() {
        n.udc.poll();
        // Closed before an answer (another program had the port,
        // `load` reading the log say): asked again on the next open.
        if n.waiting && !n.udc.host_open() {
            // Said in the log: a question lost this way went
            // without a word (run today-0014: "RPNET PHOTOS 0" at
            // 528 s, then no program question for the rest of the
            // run, R398).
            let _ = rp_logln!(
                RunLog,
                "net: the port closed under the question at {now_ms} ms: asked again when it opens"
            );
            shell.net_retry();
            n.reset();
            // (and what the port held is gone with it)
            n.late = rp_today::link::Late::new();
        }
        let frame = n.udc.read_reg(UDCFNR);
        n.cable.look(frame, now_ms);
        // (a check whose board has no PC greets none: the emulator's is always
        // there, and 31 greetings a minute kept a still page's voltage up)
        // (nor does the USB speed test's build ask anything: its orders have
        // the port, and a greeting among the answers was taken for one)
        let here = n.pc_here(now_ms) && !wakes::NO_PC && !usblink::ON;
        if !(here && n.udc.host_open()) {
            n.heard.closed();
        }
        // The link's ping (R406): nothing in flight and the relay not
        // heard for a while. Unanswered, the link is down within
        // `link::PING_TIMEOUT_MS` and the open program is told at once.
        if !n.waiting
            && ls.forecast_owed.is_none()
            && here
            && n.udc.host_open()
            && n.heard.ping_due(now_ms, shell.on_battery())
        {
            let line = rp_today::link::PING;
            n.out[..line.len()].copy_from_slice(line);
            n.out_n = line.len();
            n.out_at = 0;
            n.waiting = true;
            n.ping = true;
            n.late.pinged(n.heard.up(now_ms, false));
            n.asked_ms = now_ms;
        }
        // Both cards on the PC (ADR-0037): the relay asked once, when heard,
        // whether it knows the OS's port with the cards beside it.
        if !n.waiting
            && ls.forecast_owed.is_none()
            && here
            && n.udc.host_open()
            && n.heard(now_ms)
            // (never while an older question's answer is still to come)
            && !n.late.on()
            && pccards::ask()
        {
            n.out[..pccards::ASK.len()].copy_from_slice(pccards::ASK);
            n.out_n = pccards::ASK.len();
            n.out_at = 0;
            n.waiting = true;
            n.cards = true;
            n.asked_ms = now_ms;
        }
        if !n.waiting
            && ls.forecast_owed.is_none()
            && here
            && n.udc.host_open()
            && n.heard(now_ms)
            && !n.late.on()
            && let Some(q) = shell.next_ask()
        {
            let line = q.line();
            n.out[..line.len()].copy_from_slice(line);
            n.out_n = line.len();
            if let Some(b) = q.body {
                n.out[n.out_n..n.out_n + b.len()].copy_from_slice(&b);
                n.out_n += b.len();
            }
            n.out_at = 0;
            n.tile = q.tile;
            n.pack = q.ask == rp_shell::Ask::Pack;
            n.stream = q.stream;
            n.streamed = 0;
            n.waiting = true;
            n.asked_ms = now_ms;
            let _ = writeln!(
                RunLog,
                // (Quoted by hand: `{:?}` of a string brings the
                // library's Unicode escape tables, 5 KB, into the
                // image for a line of ASCII.)
                "net: asked \"{}\" at {now_ms} ms",
                core::str::from_utf8(q.logged()).unwrap_or("?").trim_end()
            );
        }
        // H1: LegacySync's connection over the cable while the relay is
        // there (its bytes as questions when the shell has none; a
        // stream's asked for every few ms with none to send)
        let up = n.udc.configured() && n.udc.host_open() && n.heard(now_ms);
        crate::osradio::docked(up);
        if up && !n.waiting && !n.late.on() && ls.forecast_owed.is_none() {
            let poll = PIPE_PACE.with(|p| p.due(now_ms));
            if let Some(k) = crate::osradio::pipe_ask(&mut n.out, poll) {
                PIPE_PACE.with(|p| p.asked(now_ms, !poll));
                n.out_n = k;
                n.out_at = 0;
                n.waiting = true;
                n.pipe = true;
                n.asked_ms = now_ms;
            }
        }
        // What is left of the question, as the port takes it; then
        // a PUT's body, a piece at a time (zeros if the program's
        // ran short: the relay reads the length it was told).
        if n.out_at >= n.out_n && n.waiting && n.streamed < n.stream {
            let room = n.out.len().min(n.stream - n.streamed);
            let mut k = shell.program_body(n.streamed, &mut n.out[..room]);
            if k == 0 {
                n.out[..room].fill(0);
                k = room;
            }
            n.streamed += k;
            n.out_n = k;
            n.out_at = 0;
        }
        if n.out_at < n.out_n {
            n.out_at += n.udc.write(&n.out[n.out_at..n.out_n]);
        }
        // While an answer's body is arriving the pass stays with
        // the link (R472): the endpoint holds two 64-byte packets,
        // and a pass a millisecond took them alone (the loop's 1 ms
        // wait while asking), 128 bytes a millisecond: every large
        // answer ran at 117-120 KB/s (today-0010..0016, a map drawn
        // in 0.6 s on the PC arriving in 2.2 s). Read on until the
        // body is in, the link is quiet half a millisecond, or 4 ms
        // have gone (frames still go between passes).
        let burst_from = rt::ticks();
        let mut heard_at = burst_from;
        let mut chunk = [0u8; 64];
        loop {
            let k = n.udc.read(&mut chunk);
            if k == 0 {
                let now = rt::ticks();
                let arriving = n.waiting && n.len.is_some_and(|l| n.got < l);
                if arriving
                    && now.wrapping_sub(heard_at) < NET_QUIET
                    && now.wrapping_sub(burst_from) < NET_BURST_MAX
                {
                    continue;
                }
                break;
            }
            heard_at = rt::ticks();
            for &b in &chunk[..k] {
                // An answer given up on, come after all: passed over, to
                // the ping's behind it.
                if n.late.on() {
                    n.home |= n.cmd.feed(b);
                    if let Some(time) = n.late.feed(b) {
                        n.heard.answered(now_ms);
                        ls.pc_time = ls.pc_time.or(Some(time));
                        let _ = rp_logln!(RunLog, "net: the PC caught up at {now_ms} ms");
                        n.reset();
                    }
                    continue;
                }
                // Between answers only the PC's own command line
                // counts (a loader command from the PC on the same
                // port, say, is dropped).
                // While a ping waits too (with no relay the device
                // pings nearly all the time): any line answers it.
                // R1037: and in place of an answer's first line (a busy
                // relay sends it there: between answers it never found a
                // quiet half second)
                if !n.waiting || n.ping || n.len.is_none() {
                    n.home |= n.cmd.feed(b);
                    if !n.waiting {
                        continue;
                    }
                }
                match n.len {
                    None => {
                        if b == b'\n' {
                            n.heard.answered(now_ms);
                            // The ping's answer: the relay is there,
                            // whatever it said (an older relay
                            // refuses the word, and is there too).
                            if n.ping {
                                n.late.ponged();
                                // With the PC's time (R564).
                                ls.pc_time =
                                    ls.pc_time.or(rp_today::clock::from_ping(&n.header[..n.hn]));
                                n.reset();
                                continue;
                            }
                            // (a ping's given up on, come after all: this
                            // question's is still to come)
                            if rp_today::clock::from_ping(&n.header[..n.hn]).is_some() {
                                n.late.ponged();
                                n.hn = 0;
                                continue;
                            }
                            n.late.answered();
                            if n.cards {
                                pccards::answered(n.header[..n.hn].starts_with(b"RPNET 200"));
                                n.reset();
                                continue;
                            }
                            // "RPNET <status> <length>"
                            let h = core::str::from_utf8(&n.header[..n.hn]).unwrap_or("");
                            let mut f = h.split(' ');
                            let ok = f.next() == Some("RPNET") && f.next() == Some("200");
                            let len = f.next().and_then(|l| l.parse::<usize>().ok());
                            match (ok, len) {
                                (true, Some(l)) if l <= ls.net_buf.len() => n.len = Some(l),
                                _ => {
                                    ls.relay_failed |= n.pack;
                                    let _ = rp_logln!(RunLog, "net: the relay answered \"{h}\"");
                                    if n.pipe {
                                        crate::osradio::pipe_answered(false, &[]);
                                    } else {
                                        shell.net_answer(false, &[]);
                                    }
                                    n.reset();
                                }
                            }
                        } else if n.hn < n.header.len() {
                            n.header[n.hn] = b;
                            n.hn += 1;
                        }
                    }
                    Some(l) if n.got < l => {
                        ls.net_buf[n.got] = b;
                        n.got += 1;
                    }
                    Some(_) => {}
                }
            }
        }
        // H1: the pipe's answer is LegacySync's bytes (or its call's)
        if n.pipe
            && let Some(l) = n.len
            && n.got == l
        {
            crate::osradio::pipe_answered(true, &ls.net_buf[..l]);
            // R1098: a station with more waiting is asked again at once
            let behind = crate::osradio::pipe_behind();
            PIPE_PACE.with(|p| p.answered(l, behind));
            n.reset();
        }
        if let Some(l) = n.len
            && n.got == l
        {
            let before = *shell.forecast();
            // A tile: decoded here into the map or its rain frame
            // (the shell only moves on to the next).
            if let Some((None, _, _)) = n.tile {
                use rp_weather::mapcard::HEAD;
                if l == 0 {
                    // The check of the card's map (R184 step 3): the
                    // relay's is the same.
                    let _ = rp_logln!(
                        RunLog,
                        "radar map: the card's is the relay's ({} ms to check)",
                        now_ms.wrapping_sub(n.asked_ms)
                    );
                    shell.net_answer(true, &[]);
                } else {
                    // The place's map: its layers in one answer (R184),
                    // the first for the place or the relay's newer one
                    // (a card read under way stops), kept to write to
                    // the card in a later pass. Or the open program's
                    // map (prog_map.rs), kept the same way.
                    let prog = shell.layers_for_program();
                    let key = shell.layers_key();
                    let t0 = rt::ticks();
                    // (the radar's memory is open while either asks:
                    // os-slim R3; an answer after it went is refused)
                    let got = match (ls.map_file.get_mut(HEAD..HEAD + l), radar.as_mut()) {
                        (Some(f), Some(m)) => {
                            f.copy_from_slice(&ls.net_buf[..l]);
                            rp_weather::maplayers::unpack(f, m.layers())
                        }
                        _ => Err(rp_weather::maplayers::Error::Room),
                    };
                    let _ = rp_logln!(
                        RunLog,
                        "radar map: the place's layers, {l} bytes, unpacked {got:?} in {} us",
                        rt::ticks().wrapping_sub(t0) / 13 * 4
                    );
                    ls.layers_of = (got.is_ok() && !prog).then_some(MapOf::Place);
                    ls.coloured = None;
                    if got.is_ok() {
                        kept.key = Some(key);
                        kept.len = l;
                        kept.crc = rp_weather::store::crc32(&ls.map_file[HEAD..HEAD + l]);
                        kept.ram = Some(key);
                        kept.step = MapStep::Write { key, wait: true };
                    } else {
                        kept.key = None;
                        kept.ram = None;
                        kept.step = MapStep::Idle;
                    }
                    if prog
                        && got.is_ok()
                        && let Some(m) = radar.as_mut()
                    {
                        shell.prog_map_layers(key, m.layers());
                    }
                    shell.net_answer(got.is_ok(), &[]);
                    if got.is_ok() && !prog {
                        shell.radar_map_in();
                    }
                }
            } else if let Some((Some(f), k, _)) = n.tile {
                // Kept as it came (R184 step 2): decoded when its
                // frame is composed. A frame's first tile starts it
                // afresh.
                let f = usize::from(f);
                // (an answer after the radar's memory went, os-slim R3:
                // the frame is forgotten, as the radar was)
                let ok = radar.as_mut().is_some_and(|m| {
                    if ls.filling != Some(f) {
                        m.store.clear(f);
                        ls.filling = Some(f);
                    }
                    let ok = m.store.put(f, usize::from(k), &ls.net_buf[..l]);
                    if !ok {
                        let _ = rp_logln!(
                            RunLog,
                            "radar: frame {f}'s tile {k} ({l} bytes) not kept: the rain's store is full ({} bytes held): asked again once, never shown dry",
                            m.store.used()
                        );
                        // Audit C97: never composed without its rain.
                        m.store.clear(f);
                    }
                    ok
                });
                shell.net_answer(true, &[]);
                if !ok {
                    shell.radar_forget(f as u8);
                }
            } else if n.pack {
                // The default pack's next piece, kept where the
                // card's copy would be; a short piece is its end.
                let at = ls.relay_got.unwrap_or(0);
                let fits = def_file.get_mut(at..at + l);
                let ok = fits.is_some();
                if let Some(d) = fits {
                    d.copy_from_slice(&ls.net_buf[..l]);
                    ls.relay_got = Some(at + l);
                }
                shell.net_answer(ok, &[]);
                if !ok || l < rp_weather::settings::PACK_CHUNK {
                    let got = ls.relay_got.unwrap_or(0);
                    ls.def_index = rp_today::PackIndex::read(&def_file[..got])
                        .filter(|i| ok && i.file_len() as usize <= got);
                    ls.relay_failed = ls.def_index.is_none();
                    ls.def_on_card = false;
                    ls.relay_got = None;
                    maker.forget();
                    let _ = rp_logln!(
                        RunLog,
                        "icons: the default pack {} ({got} bytes from the PC through the dock, kept in RAM)",
                        if ls.relay_failed {
                            "not usable"
                        } else {
                            "read"
                        },
                    );
                }
            } else {
                shell.net_answer(true, &ls.net_buf[..l]);
                // A radar refresh kept frames by their time (P7).
                if let Some(m) = shell.take_radar_moves()
                    && let Some(mem) = radar.as_mut()
                {
                    let rain_store = &mut mem.store;
                    // Only the frame-to-row map moves: the kept PNGs
                    // and composed bands stay in their rows; the rows
                    // whose frame went give their band slots back
                    // (the bands first stop reading them).
                    let gone = rain_store.moved(&m);
                    if let Some(j) = radar_job.take() {
                        j.give_back(&mut ls.band_pool);
                    }
                    ls.banded = ls
                        .banded
                        .and_then(|b| m.iter().position(|&j| usize::from(j) == b));
                    if ls.banded.is_none() {
                        if let Ok((a, n)) = show_bands(gfx, ls.rc, &ls.band_pool, None, spans_shown)
                        {
                            a[..n].iter().for_each(|&r| shell.redraw(r));
                        }
                    }
                    for r in 0..rp_weather::radar::PAST {
                        if gone & 1 << r != 0 {
                            give_back(&mut ls.band_pool, &mut rain_store.take_row(r));
                        }
                    }
                    ls.filling = None;
                    let _ = rp_logln!(
                        RunLog,
                        "radar: {} frames kept by their time, the rest asked",
                        m.iter().filter(|&&j| j != u8::MAX).count()
                    );
                }
                // The forecast kept on the card (R155): its header
                // in front of the same bytes.
                if let Some(h) = shell.take_forecast_to_keep() {
                    ls.forecast_owed = fold_forecast(ls.net_buf, l, &h).map(|n| (n, now_ms));
                }
            }
            let after = shell.forecast();
            if *after != before {
                ls.pages_check = true;
            }
            let _ = rp_logln!(
                RunLog,
                "net: {l} bytes answered at {now_ms} ms ({} ms after asking){}",
                now_ms.wrapping_sub(n.asked_ms),
                if *after != before {
                    ", the forecast changed"
                } else {
                    ""
                }
            );
            n.reset();
        }
        // The ping unanswered: the relay isn't there (said once an
        // outage, by the link's line below).
        if n.waiting && n.ping && now_ms.wrapping_sub(n.asked_ms) > rp_today::link::PING_TIMEOUT_MS
        {
            n.heard.lost(now_ms);
            n.reset();
        }
        // No answer in time: the shell decides what still matters.
        if n.waiting && now_ms.wrapping_sub(n.asked_ms) > NET_TIMEOUT_MS {
            let _ = rp_logln!(RunLog, "net: no answer in {NET_TIMEOUT_MS} ms");
            if n.cards {
                // (the OS's own question, never the shell's: the plain port,
                // asked again when the relay has been away)
                pccards::answered(false);
            } else if n.pipe {
                crate::osradio::pipe_answered(false, &[]);
            } else {
                shell.net_answer(false, &[]);
            }
            n.reset();
            n.late.begin();
        }
    }
}
