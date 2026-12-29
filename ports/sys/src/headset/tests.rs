//! The game's mixer into a handed headset stream, the radio a fake line.

extern crate std;

use super::*;
use crate::sound::memory_for;
use rp_bt::avdtp::Sbc;
use rp_bt::handover::Stop;
use std::collections::VecDeque;
use std::vec::Vec;

/// A radio that frees each piece at once (or holds them) and can say
/// things of its own.
#[derive(Default)]
struct Radio {
    sent: Vec<Vec<u8>>,
    inbox: VecDeque<Vec<u8>>,
    /// Freed buffers reported for each piece sent.
    frees: bool,
    /// The line's buffers free (R731), if it has a limit; a send past it
    /// would have spun the CPU.
    room: Option<usize>,
    /// Sends made with no room: each one a wait on the device.
    waited: u32,
}

impl Line for &mut Radio {
    fn send(&mut self, p: &[u8]) -> bool {
        if let Some(r) = self.room.as_mut() {
            if *r == 0 {
                self.waited += 1;
            } else {
                *r -= 1;
            }
        }
        self.sent.push(p.to_vec());
        if self.frees {
            // Number Of Completed Packets: one, for handle 0x010
            self.inbox
                .push_back(std::vec![0x04, 0x13, 5, 1, 0x10, 0, 1, 0]);
        }
        true
    }
    fn free(&mut self) -> usize {
        self.room.unwrap_or(usize::MAX)
    }
    fn packet(&mut self, out: &mut [u8]) -> Option<usize> {
        let p = self.inbox.pop_front()?;
        out[..p.len()].copy_from_slice(&p);
        Some(p.len())
    }
}

fn handed() -> Handed {
    Handed {
        handle: 0x010,
        media: (0x0041, 0x0045),
        sig: 0x0044,
        mtu: 895,
        acl_max: 339,
        credits: 8,
        reserve: 2,
        sbc: Sbc {
            freq_mode: 0x21,
            blocks_bands: 0x15,
            min: 2,
            max: 53,
        },
        bitpool: 53,
        scms_t: false,
        ssrc: 0x1234_5678,
        seq: 65_534,
        stamp: 1000,
        stop: None,
        play: None,
    }
}

fn tone(n: usize) -> Vec<i16> {
    (0..n)
        .flat_map(|i| {
            let v = ((i as f32 * 440.0 * core::f32::consts::TAU / 44_100.0).sin() * 8000.0) as i16;
            [v, v]
        })
        .collect()
}

/// The RTP sequence numbers of the media packets sent (first pieces only).
fn seqs(sent: &[Vec<u8>]) -> Vec<u16> {
    sent.iter()
        .filter(|p| p[2] >> 4 & 3 == 2)
        .map(|p| u16::from_be_bytes([p[11], p[12]]))
        .collect()
}

#[test]
fn the_game_s_mix_reaches_the_headset_at_its_pace_carrying_on_its_numbers() {
    let mut mem = std::vec![0u8; memory_for(44_100, 2).unwrap() + 64];
    let at = mem.as_ptr().align_offset(32);
    let sound = Sound::new(&mut mem[at..], SoftRing::new(), false).unwrap();
    let h = handed();
    let mut stream = Stream::new(&h.sbc, h.mtu, h.ssrc).unwrap();
    let mut radio = Radio {
        frees: true,
        ..Radio::default()
    };
    let mut hs = Headset::new(
        sound,
        &mut radio,
        h,
        &mut stream,
        std::vec![0u8; HELD * SLOT].leak(),
        |_| true,
    )
    .unwrap();
    hs.open(44_100, 2, 0).unwrap();
    let pcm = tone(44_100 * 5);
    let mut fed = 0;
    for ms in (0..=5_000u32).step_by(5) {
        let room = hs.room(ms).unwrap() as usize;
        let n = room.min(pcm.len() / 2 - fed);
        if n > 0 {
            fed += hs.write(&pcm[2 * fed..2 * (fed + n)], ms).unwrap() as usize;
        }
        hs.pump(ms);
    }
    // five seconds encoded at 44.1 kHz (the last wake's few ms aside)
    assert!((220_300..=220_500).contains(&hs.frames), "{}", hs.frames);
    let back = hs.hand_back();
    assert_eq!(back.stop, None);
    // a clean play judged for the OS's learned level
    let p = back.play.unwrap();
    assert_eq!((p.skipped_ms, p.worst_wait_pct), (0, 0));
    assert_eq!(hs.media().dropped, 0);
    // RTP carried on from the OS's numbers, through the wrap, no gap
    let s = seqs(&radio.sent);
    assert!(s.len() > 100, "{}", s.len());
    for (k, q) in s.iter().enumerate() {
        assert_eq!(*q, 65_534u16.wrapping_add(k as u16));
    }
    assert_eq!(back.seq, 65_534u16.wrapping_add(s.len() as u16));
    // every piece on our handle, to the headset's media channel first
    assert!(
        radio
            .sent
            .iter()
            .all(|p| p[0] == 0x02 && p[1] == 0x10 && p.len() <= 5 + 339)
    );
    let first = radio.sent.iter().find(|p| p[2] >> 4 & 3 == 2).unwrap();
    assert_eq!(&first[7..9], &[0x41, 0]);
}

#[test]
fn a_full_radio_drops_never_waits_and_the_headset_s_signal_stops_it() {
    let mut mem = std::vec![0u8; memory_for(44_100, 2).unwrap() + 64];
    let at = mem.as_ptr().align_offset(32);
    let sound = Sound::new(&mut mem[at..], SoftRing::new(), false).unwrap();
    let h = handed();
    let mut stream = Stream::new(&h.sbc, h.mtu, h.ssrc).unwrap();
    // a radio that never frees its buffers: six for media, then drops
    let mut radio = Radio::default();
    let mut hs = Headset::new(
        sound,
        &mut radio,
        h,
        &mut stream,
        std::vec![0u8; HELD * SLOT].leak(),
        |_| true,
    )
    .unwrap();
    hs.open(44_100, 2, 0).unwrap();
    // the game's sound kept coming, 10 ms a pass, well past the hold
    let pcm = tone(441);
    for ms in (0..=1_500u32).step_by(10) {
        let _ = hs.write(&pcm, ms);
        hs.pump(ms);
    }
    // held as far as the headset's own store, then no more encoded: one cut,
    // the air's, and nothing dropped (till 2026-12-25 the hold of 32 filled
    // and the oldest went one at a time)
    assert!((6..HELD).contains(&usize::from(hs.held_most)));
    assert_eq!((hs.dropped, hs.cuts.n), (0, [1, 0, 0]));
    let sent = radio_count(&hs);
    // the headset suspends: the music stops at once, nothing more sent
    hs.line
        .inbox
        .push_back(std::vec![0x02, 0x10, 0x20, 6, 0, 2, 0, 0x44, 0, 0x30, 0x09]);
    hs.line
        .inbox
        .push_back(std::vec![0x04, 0x13, 5, 1, 0x10, 0, 6, 0]);
    for ms in (1_500..=2_000u32).step_by(10) {
        hs.pump(ms);
    }
    assert_eq!(radio_count(&hs), sent);
    assert_eq!(hs.hand_back().stop, Some(Stop::Asked));
    // the game's end hands the record back through its call
    BACK.with(|b| b.borrow_mut().clear());
    hs.back = |b| {
        BACK.with(|k| k.borrow_mut().extend_from_slice(b));
        true
    };
    hs.shut();
    let got = BACK.with(|b| b.borrow().clone());
    assert_eq!(Handed::from_bytes(&got), Some(hs.hand_back()));
    // the freed buffers still counted for the OS: the six media took
    // back, beside the two kept for the signalling
    assert_eq!(hs.hand_back().credits, 8);
}

std::thread_local! {
    static BACK: core::cell::RefCell<Vec<u8>> = const { core::cell::RefCell::new(Vec::new()) };
}

fn radio_count(hs: &Headset<'_, &mut Radio>) -> usize {
    hs.line.sent.len()
}

#[test]
fn a_rate_the_engine_can_t_pace_is_refused() {
    let mut mem = std::vec![0u8; memory_for(44_100, 2).unwrap() + 64];
    let at = mem.as_ptr().align_offset(32);
    let sound = Sound::new(&mut mem[at..], SoftRing::new(), false).unwrap();
    let h = Handed {
        sbc: Sbc {
            freq_mode: 0x11,
            ..handed().sbc
        },
        ..handed()
    };
    // (the encoder built for 44.1 kHz: the record's rate is what's checked)
    let mut stream = Stream::new(&handed().sbc, h.mtu, h.ssrc).unwrap();
    let mut radio = Radio::default();
    assert!(
        Headset::new(
            sound,
            &mut radio,
            h,
            &mut stream,
            std::vec![0u8; HELD * SLOT].leak(),
            |_| true
        )
        .is_none()
    );
}

/// R699 (kit os-0018: Half-Life dropped 43% of its packets for a full
/// radio): a game whose frames come 50 ms apart, the radio freeing its
/// buffers only after each, sends every packet, in order, none dropped.
#[test]
fn slow_frames_and_a_late_radio_lose_no_packet() {
    let mut mem = std::vec![0u8; memory_for(44_100, 2).unwrap() + 64];
    let at = mem.as_ptr().align_offset(32);
    let sound = Sound::new(&mut mem[at..], SoftRing::new(), false).unwrap();
    let h = handed();
    let mut stream = Stream::new(&h.sbc, h.mtu, h.ssrc).unwrap();
    let mut radio = Radio::default();
    let mut hs = Headset::new(
        sound,
        &mut radio,
        h,
        &mut stream,
        std::vec![0u8; HELD * SLOT].leak(),
        |_| true,
    )
    .unwrap();
    hs.open(44_100, 2, 0).unwrap();
    let pcm = tone(44_100);
    let mut put = 0;
    let mut freed_to = 0;
    for ms in (0..=1_000u32).step_by(50) {
        put += hs.write(&pcm[put.min(pcm.len())..], ms).unwrap_or(0) as usize * 2;
        hs.pump(ms);
        // the frame's end: the radio frees what it was given
        let now = radio_count(&hs);
        let n = u16::try_from(now - freed_to).unwrap();
        if n > 0 {
            let [lo, hi] = n.to_le_bytes();
            hs.line
                .inbox
                .push_back(std::vec![0x04, 0x13, 5, 1, 0x10, 0, lo, hi]);
            freed_to = now;
        }
    }
    assert_eq!(hs.dropped, 0, "nothing dropped");
    assert!(hs.held_most > 0, "the bursts were held, not lost");
    assert!(
        hs.media().sent > 30,
        "a second of music sent: {}",
        hs.media().sent
    );
}

/// Kit os-0019: the hold full and 16-29% dropped at the OS's bitpool for the
/// whole game. A link carrying less than the stream steps the bitpool down
/// to what it carries, and the drops stop.
#[test]
fn a_link_slower_than_the_stream_brings_the_bitpool_down() {
    let mut mem = std::vec![0u8; memory_for(44_100, 2).unwrap() + 64];
    let at = mem.as_ptr().align_offset(32);
    let sound = Sound::new(&mut mem[at..], SoftRing::new(), false).unwrap();
    let mut h = handed();
    h.bitpool = 28;
    let start = h.bitpool;
    let mut stream = Stream::new(&h.sbc, h.mtu, h.ssrc).unwrap();
    let mut radio = Radio::default();
    let mut hs = Headset::new(
        sound,
        &mut radio,
        h,
        &mut stream,
        std::vec![0u8; HELD * SLOT].leak(),
        |_| true,
    )
    .unwrap();
    hs.open(44_100, 2, 0).unwrap();
    let pcm = tone(44_100 * 8);
    let mut put = 0;
    let mut freed_to = 0;
    let mut dropped_late = 0;
    // the link frees 1 buffer each 20 ms (under bitpool 28's stream, as
    // the A50 took it in kit os-0019), for 8 seconds
    for ms in (0..=8_000u32).step_by(20) {
        put += hs.write(&pcm[put.min(pcm.len())..], ms).unwrap_or(0) as usize * 2;
        hs.pump(ms);
        let now = radio_count(&hs);
        let n = u16::try_from((now - freed_to).min(1)).unwrap();
        if n > 0 {
            let [lo, hi] = n.to_le_bytes();
            hs.line
                .inbox
                .push_back(std::vec![0x04, 0x13, 5, 1, 0x10, 0, lo, hi]);
            freed_to += u32::from(n) as usize;
        }
        if ms == 4_000 {
            dropped_late = hs.dropped;
        }
    }
    assert!(
        hs.low_bitpool < start,
        "stepped down from {start}: {}",
        hs.low_bitpool
    );
    assert!(
        hs.low_bitpool >= rp_bt::a2dp::FLOOR_BITPOOL,
        "never muffled under the floor: {}",
        hs.low_bitpool
    );
    // without the rate control this link drops 88 of 290 (30%, as the X51v
    // did): with it, under 10%
    let sent = hs.media().sent as u32;
    assert!(
        hs.dropped * 10 < sent + hs.dropped,
        "dropped {} of {} ({dropped_late} in the first half)",
        hs.dropped,
        sent + hs.dropped
    );
}

std::thread_local! {
    /// The rate control off (to measure what it saves).
    pub(super) static NO_STEER: core::cell::Cell<bool> = const { core::cell::Cell::new(false) };
}

#[test]
fn the_same_link_without_the_rate_control() {
    NO_STEER.with(|c| c.set(true));
    a_link_slower_than_the_stream_brings_the_bitpool_down_measured();
    NO_STEER.with(|c| c.set(false));
}

fn a_link_slower_than_the_stream_brings_the_bitpool_down_measured() {
    let mut mem = std::vec![0u8; memory_for(44_100, 2).unwrap() + 64];
    let at = mem.as_ptr().align_offset(32);
    let sound = Sound::new(&mut mem[at..], SoftRing::new(), false).unwrap();
    let mut h = handed();
    h.bitpool = 28;
    let start = h.bitpool;
    let mut stream = Stream::new(&h.sbc, h.mtu, h.ssrc).unwrap();
    let mut radio = Radio::default();
    let mut hs = Headset::new(
        sound,
        &mut radio,
        h,
        &mut stream,
        std::vec![0u8; HELD * SLOT].leak(),
        |_| true,
    )
    .unwrap();
    hs.open(44_100, 2, 0).unwrap();
    let pcm = tone(44_100 * 8);
    let mut put = 0;
    let mut freed_to = 0;
    let mut dropped_late = 0;
    // the link frees 1 buffer each 20 ms (under bitpool 28's stream, as
    // the A50 took it in kit os-0019), for 8 seconds
    for ms in (0..=8_000u32).step_by(20) {
        put += hs.write(&pcm[put.min(pcm.len())..], ms).unwrap_or(0) as usize * 2;
        hs.pump(ms);
        let now = radio_count(&hs);
        let n = u16::try_from((now - freed_to).min(1)).unwrap();
        if n > 0 {
            let [lo, hi] = n.to_le_bytes();
            hs.line
                .inbox
                .push_back(std::vec![0x04, 0x13, 5, 1, 0x10, 0, lo, hi]);
            freed_to += u32::from(n) as usize;
        }
        if ms == 4_000 {
            dropped_late = hs.dropped;
        }
    }
    std::println!(
        "unsteered: bitpool {start} -> {}; dropped {dropped_late} then {}; sent {}",
        hs.low_bitpool,
        hs.dropped - dropped_late,
        hs.media().sent
    );
}

/// R731 (kit os-0020: Half-Life 15.4 fps on the headset against 24.0 on the
/// speaker, 40% of the time in the headset's pump): the line's buffers
/// full, a packet is held, never sent into a send that would spin the CPU;
/// as the line frees them the held ones go, in order, none lost.
#[test]
fn a_full_line_holds_the_packet_never_waits_on_it() {
    let mut mem = std::vec![0u8; memory_for(44_100, 2).unwrap() + 64];
    let at = mem.as_ptr().align_offset(32);
    let sound = Sound::new(&mut mem[at..], SoftRing::new(), false).unwrap();
    let h = handed();
    let mut stream = Stream::new(&h.sbc, h.mtu, h.ssrc).unwrap();
    let mut radio = Radio {
        frees: true,
        room: Some(1),
        ..Radio::default()
    };
    let mut hs = Headset::new(
        sound,
        &mut radio,
        h,
        &mut stream,
        std::vec![0u8; HELD * SLOT].leak(),
        |_| true,
    )
    .unwrap();
    hs.open(44_100, 2, 0).unwrap();
    let pcm = tone(44_100);
    let mut put = 0;
    for ms in (0..=600u32).step_by(20) {
        put += hs.write(&pcm[put.min(pcm.len())..], ms).unwrap_or(0) as usize * 2;
        hs.pump(ms);
        // the DMA sent what it had: two buffers free again by the next pass
        hs.line.room = Some(2);
    }
    assert_eq!(hs.line.waited, 0, "no send ever waited on the line");
    assert!(hs.held_most > 0, "packets the line couldn't take were held");
    assert!(
        hs.media().sent > 10,
        "and sent as it freed: {}",
        hs.media().sent
    );
    let order = seqs(&hs.line.sent);
    assert!(
        order.windows(2).all(|w| w[1] == w[0].wrapping_add(1)),
        "in order: {order:?}"
    );
}

/// R731: an encoder taking more than its share of the CPU switches to the
/// specification's cheaper stereo test; the run's log says how long.
#[test]
fn an_encoder_eating_the_cpu_steps_down_to_the_cheaper_stereo_test() {
    use core::sync::atomic::{AtomicU32, Ordering};
    // a clock where every read is 1 ms later (1000 ticks a ms): each
    // encode looks as slow as the X51v's starved one
    static T: AtomicU32 = AtomicU32::new(0);
    fn slow() -> u32 {
        T.fetch_add(1000, Ordering::Relaxed)
    }
    let mut mem = std::vec![0u8; memory_for(44_100, 2).unwrap() + 64];
    let at = mem.as_ptr().align_offset(32);
    let sound = Sound::new(&mut mem[at..], SoftRing::new(), false).unwrap();
    let h = handed();
    let mut stream = Stream::new(&h.sbc, h.mtu, h.ssrc).unwrap();
    let mut radio = Radio {
        frees: true,
        ..Radio::default()
    };
    let mut hs = Headset::new(
        sound,
        &mut radio,
        h,
        &mut stream,
        std::vec![0u8; HELD * SLOT].leak(),
        |_| true,
    )
    .unwrap();
    hs.clock = Some((slow, 1000));
    hs.open(44_100, 2, 0).unwrap();
    let pcm = tone(44_100);
    let mut put = 0;
    for ms in (0..=2_000u32).step_by(10) {
        put += hs.write(&pcm[put.min(pcm.len())..], ms).unwrap_or(0) as usize * 2;
        hs.pump(ms);
    }
    assert!(hs.spec_windows > 0, "stepped down");
    assert!(hs.stream.cheap(), "and stays down while starved");
    let mut log = std::string::String::new();
    hs.report(&mut log);
    assert!(
        log.contains("half-seconds in the cheaper stereo test"),
        "{log}"
    );
}

/// The radio's line as the X51v's was in kits os-0022 and os-0023
/// (`rp_drv_pxa_uart::dmatx` before it sent all it had queued at each
/// look; the stricter line of the two): six send buffers, one piece on
/// the wire at a time (4 ms at 921,600 baud), the next started only when
/// the line is looked at ([`Line::free`], a send), never by a read. The radio behind it is a healthy one: every
/// piece that reaches it is sent on and its buffer freed at once.
struct Queued {
    now: std::rc::Rc<core::cell::Cell<u32>>,
    busy: Option<u32>,
    waiting: usize,
    /// Pieces started on the wire, and the radio's reports waiting.
    started: u32,
    inbox: VecDeque<Vec<u8>>,
}

impl Queued {
    fn poll(&mut self) {
        if self.busy.is_some_and(|done| self.now.get() >= done) {
            self.busy = None;
            self.inbox
                .push_back(std::vec![0x04, 0x13, 5, 1, 0x10, 0, 1, 0]);
        }
        if self.busy.is_none() && self.waiting > 0 {
            self.waiting -= 1;
            self.busy = Some(self.now.get() + 4);
            self.started += 1;
        }
    }
}

impl Line for &mut Queued {
    fn send(&mut self, _: &[u8]) -> bool {
        self.poll();
        assert!(Line::free(self) > 0, "a send with the line full waits");
        self.waiting += 1;
        self.poll();
        true
    }
    fn free(&mut self) -> usize {
        self.poll();
        6 - self.waiting - usize::from(self.busy.is_some())
    }
    fn packet(&mut self, out: &mut [u8]) -> Option<usize> {
        let p = self.inbox.pop_front()?;
        out[..p.len()].copy_from_slice(&p);
        Some(p.len())
    }
}

/// Kit os-0023 (and os-0022): Half-Life's sound to the headset stopped
/// after 5 packets for the whole game, the radio healthy: "5 packets
/// sent, 5 packets by DMA, 5 buffers freed", no send stuck, the line
/// never waited on. The X51v's numbers here: 6 radio buffers, none
/// reserved, bitpool 28, packets of two pieces. Ten seconds of music all
/// reach the radio; on the code before, four packets did and the rest
/// were dropped.
#[test]
fn the_line_s_queue_moves_on_with_the_radio_s_buffers_all_in_use() {
    let mut mem = std::vec![0u8; memory_for(44_100, 2).unwrap() + 64];
    let at = mem.as_ptr().align_offset(32);
    let sound = Sound::new(&mut mem[at..], SoftRing::new(), false).unwrap();
    let mut h = handed();
    (h.credits, h.reserve, h.bitpool) = (6, 0, 28);
    let mut stream = Stream::new(&h.sbc, h.mtu, h.ssrc).unwrap();
    let now = std::rc::Rc::new(core::cell::Cell::new(0u32));
    let mut line = Queued {
        now: now.clone(),
        busy: None,
        waiting: 0,
        started: 0,
        inbox: VecDeque::new(),
    };
    let mut hs = Headset::new(
        sound,
        &mut line,
        h,
        &mut stream,
        std::vec![0u8; HELD * SLOT].leak(),
        |_| true,
    )
    .unwrap();
    hs.open(44_100, 2, 0).unwrap();
    let pcm = tone(44_100 * 10);
    let mut fed = 0;
    for ms in (0..=10_000u32).step_by(5) {
        now.set(ms);
        let room = hs.room(ms).unwrap() as usize;
        let n = room.min(pcm.len() / 2 - fed);
        if n > 0 {
            fed += hs.write(&pcm[2 * fed..2 * (fed + n)], ms).unwrap() as usize;
        }
        hs.pump(ms);
    }
    let (sent, freed) = (hs.media().sent, hs.media().freed);
    assert_eq!(hs.dropped, 0, "{sent} packets sent, {freed} buffers freed");
    // ten seconds: a packet of nine frames each 26 ms
    assert!(sent > 370, "{sent}");
    assert_eq!(hs.media().stop(), None);
    // every piece queued was started, and freed by the radio
    assert!(hs.line.waiting <= 1, "{}", hs.line.waiting);
    assert!(
        freed + 2 >= hs.line.started,
        "{freed} of {}",
        hs.line.started
    );
}

/// R980: the radio's completions counted per whole second, and how long it
/// freed nothing while full: a radio that stops completing while the pump
/// looks every 5 ms shows as stuck (the radio slow), not as a long gap
/// between feeds (not looked at).
#[test]
fn a_radio_that_stops_completing_is_told_from_a_pump_that_stops_looking() {
    let mut mem = std::vec![0u8; memory_for(44_100, 2).unwrap() + 64];
    let at = mem.as_ptr().align_offset(32);
    let sound = Sound::new(&mut mem[at..], SoftRing::new(), false).unwrap();
    let h = handed();
    let mut stream = Stream::new(&h.sbc, h.mtu, h.ssrc).unwrap();
    let mut radio = Radio {
        frees: true,
        ..Radio::default()
    };
    let mut hs = Headset::new(
        sound,
        &mut radio,
        h,
        &mut stream,
        std::vec![0u8; HELD * SLOT].leak(),
        |_| true,
    )
    .unwrap();
    hs.open(44_100, 2, 0).unwrap();
    let pcm = tone(44_100 * 5);
    let mut fed = 0;
    for ms in (0..=4_000u32).step_by(5) {
        if ms == 2_000 {
            hs.line_mut().frees = false;
        }
        let room = hs.room(ms).unwrap() as usize;
        let n = room.min(pcm.len() / 2 - fed);
        if n > 0 {
            fed += hs.write(&pcm[2 * fed..2 * (fed + n)], ms).unwrap() as usize;
        }
        hs.pump(ms);
    }
    assert!(hs.seconds >= 3, "{}", hs.seconds);
    assert_eq!(hs.freed_least_s, 0);
    assert!(hs.stuck_most_ms >= 1_500, "{}", hs.stuck_most_ms);
    assert!(hs.gap_most_ms <= 5, "{}", hs.gap_most_ms);
    let mut out = std::string::String::new();
    hs.report(&mut out);
    assert!(
        out.contains("R980 the radio's completions: 0 a second at the least"),
        "{out}"
    );
}

/// How a game played to the end: the mixer's late wakes and dry stretches,
/// the packets sent and dropped, frames encoded, and the headset's report.
struct Played {
    late: u32,
    dry: u32,
    sent: u32,
    dropped: u32,
    held_most: u8,
    frames: u64,
    /// The most frames encoded in one pump.
    most: u64,
    log: std::string::String,
}

/// A game writing on its own frames' clock at the ends of `frames` (ms), the
/// radio freeing up to `link(ms)` pieces at each.
fn game(frames: impl Iterator<Item = u32>, link: impl Fn(u32) -> u16) -> Played {
    let mut mem = std::vec![0u8; memory_for(44_100, 2).unwrap() + 64];
    let at = mem.as_ptr().align_offset(32);
    let sound = Sound::new(&mut mem[at..], SoftRing::new(), false).unwrap();
    let mut h = handed();
    (h.credits, h.reserve, h.bitpool) = (6, 0, 17);
    let mut stream = Stream::new(&h.sbc, h.mtu, h.ssrc).unwrap();
    let mut radio = Radio::default();
    let mut hs = Headset::new(
        sound,
        &mut radio,
        h,
        &mut stream,
        std::vec![0u8; HELD * SLOT].leak(),
        |_| true,
    )
    .unwrap();
    hs.open(44_100, 2, 0).unwrap();
    let pcm = tone(44_100);
    let (mut put, mut freed, mut most) = (0, 0, 0);
    for ms in frames {
        let was = hs.frames;
        // as Half-Life paints: 100 ms past what the OS says has played
        let ahead = hs.played(ms).unwrap() as usize + 4_410;
        while put / 2 < ahead {
            let from = put % pcm.len();
            let to = pcm.len().min(from + 2 * (ahead - put / 2));
            let n = hs.write(&pcm[from..to], ms).unwrap() as usize;
            put += 2 * n;
            if n == 0 {
                break;
            }
        }
        hs.pump(ms);
        most = most.max(hs.frames - was);
        let n = u16::try_from(radio_count(&hs) - freed)
            .unwrap()
            .min(link(ms));
        if n > 0 {
            let [lo, hi] = n.to_le_bytes();
            hs.line
                .inbox
                .push_back(std::vec![0x04, 0x13, 5, 1, 0x10, 0, lo, hi]);
            freed += usize::from(n);
        }
    }
    let stats = hs.sound.stats();
    let mut log = std::string::String::new();
    hs.report(&mut log);
    Played {
        late: stats.late,
        dry: stats.starved,
        sent: hs.media().sent,
        dropped: hs.dropped,
        held_most: hs.held_most,
        frames: hs.frames,
        most,
        log,
    }
}

/// today-0248 (26 late, 14 dry in the first minute): the game at 33 ms a
/// frame, one of 130 ms each second. The headset holds 200 ms, so every one
/// of them joins on: no silence mixed in, nothing cut, the whole time sent.
#[test]
fn a_slow_frame_inside_the_headset_s_store_is_never_heard() {
    let mut t = 0;
    let frames = (1..600).map(move |k| {
        t += if k % 28 == 0 { 130 } else { 33 };
        t
    });
    let p = game(frames, |_| 6);
    assert_eq!((p.late, p.dry), (0, 0), "{}", p.log);
    assert_eq!(p.dropped, 0);
    assert!(p.log.contains("cuts: 0 "), "{}", p.log);
    // 599 frames are 21.8 s; all but the last 200 ms at most is out
    let ms = p.frames * 10 / 441;
    assert!(ms > 21_600, "{ms} ms");
}

/// today-0165 (a level's load: 2,973 ms with nobody pumping, the hold of 32
/// filled, 277 packets dropped one by one) and worse, two loads of 9 s: one
/// cut each, nothing dropped, no second of delay left behind.
#[test]
fn a_level_s_load_is_one_cut_and_leaves_no_backlog() {
    for (load, n) in [(2_973, 1), (9_000, 2)] {
        let mut t = 0;
        let frames = (1..400).map(move |k| {
            t += if k == 100 || (n == 2 && k == 250) {
                load
            } else {
                33
            };
            t
        });
        // the A50's own rhythm: two pieces a report
        let p = game(frames, |_| 2);
        assert_eq!(p.dropped, 0, "{}", p.log);
        assert!(p.held_most <= 9, "{} held", p.held_most);
        let want = std::format!("cuts: {n} (the air 0, longest 0 ms; no sound ready 0");
        assert!(p.log.contains(&want), "{}", p.log);
    }
}

/// The radio takes nothing for 1.5 s (worse than today-0201's), then
/// carries on: one cut, the air's; no packet dropped, and the sound goes on
/// where it stopped.
#[test]
fn a_radio_stuck_for_long_is_one_cut_too() {
    let p = game((1..300).map(|k| k * 33), |ms| {
        if (3_000..4_500).contains(&ms) { 0 } else { 6 }
    });
    assert_eq!(p.dropped, 0, "{}", p.log);
    assert!(p.log.contains("cuts: 1 (the air 1"), "{}", p.log);
    assert!(p.sent > 200, "{}", p.sent);
}

/// The frame after a slow one doesn't encode the whole wait: pumped each
/// millisecond as a game's calls do, a 130 ms wait is caught up over later
/// passes, and still in time for the headset.
#[test]
fn a_wait_is_caught_up_over_several_passes() {
    let mut t = 0;
    let frames = (1..3_000).map(move |k| {
        t += if k % 500 == 0 { 130 } else { 1 };
        t
    });
    let p = game(frames, |_| 6);
    assert_eq!((p.late, p.dry, p.dropped), (0, 0, 0), "{}", p.log);
    assert!(p.log.contains("cuts: 0 "), "{}", p.log);
    // the wait past half the store (30 ms), 10 ms of the rest, and what was
    // still owed before it (a few ms), in frames; all at once is 5,733
    assert!(p.most <= 50 * 441 / 10, "{} frames at once", p.most);
}
