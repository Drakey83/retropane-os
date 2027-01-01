//! The radios' glue (R787a, out of main.rs): Bluetooth's state, its
//! start, power, bonds and pads, its answers to the OS and the files it
//! shares, its pass in the loop, and Wi-Fi's pass; what they tell the
//! shell (System's tiles, the controller's keys and pointer).

#[allow(clippy::wildcard_imports)]
use super::*;
use rp_today::btswitch;

/// Bluetooth input in the OS (ADR-0033 P-S3, R667): the service and its
/// port, there only while a bonded device may connect (R7: no bonds,
/// the radio stays off).
///
/// Never built on the stack nor moved: the OS's stack is 40 KiB under
/// a 20 KB main frame, and this is ~6 KB (the first build made it in
/// `bt_start`'s frame and moved it out, 18 KB, and overflowed at start
/// in emu-today-bt). [`bt_make`] fills the slot; the port is set in
/// place.
pub(super) struct Bt {
    pub(super) svc: rp_bt_x51v::service::Service,
    /// The radio's port while it is powered.
    pub(super) port: Option<rp_bt_x51v::Uart>,
    /// The pointer's picture is in the chip's memory, put there in this
    /// memory epoch (a game had the 2700G since: it is put there again,
    /// the photos after kit 7aacd6fc's game showed it garbled).
    pub(super) arrow: Option<u32>,
    /// The pointer is on the cursor plane.
    pub(super) shown: bool,
    /// TI's script and FAT's room, lent at each power-up.
    pub(super) scratch: &'static mut [u8],
    /// The device key, once read or made (the first pairing makes it).
    pub(super) key: Option<[u8; rp_bt::bonds::KEY]>,
    /// ADR-0029's generator, seeded at its first need (2 s of the
    /// 32 kHz crystal's ticks): a keyboard's PIN, the device key, each
    /// save's nonce.
    pub(super) rng: Option<rp_crypto::drbg::Generator>,
    /// The generator's seeding under way, a slice a pass (quality
    /// audit C113): started with a search, done long before a
    /// keyboard can be tapped.
    pub(super) seeding: Option<rp_wifi_x51v::Seeding>,
    /// The open program was told the radios' state.
    pub(super) told: bool,
    /// An ask that powers the radio up (about 0.7 s: Dell's sequence
    /// and TI's script), kept for the next pass so the tap's answer
    /// ("Turning on") is drawn first (R727: kit os-0020's taps on
    /// Bluetooth waited 743-761 ms with the screen still).
    pub(super) deferred: Option<rp_app::radio::Ask>,
    /// The radio on its way up, a step a pass, the loop going round
    /// meanwhile (R805: 0.67 s in one pass, os-0038; 0.66 s again for a
    /// radio found on, 2026-12-16).
    pub(super) rise: Rise,
    /// When it was asked up (ticks).
    pub(super) rise_at: u32,
    /// The port while the radio rises: [`Self::port`] once it is set up.
    pub(super) rising: Option<rp_bt_x51v::Uart>,
    /// A device's actions said in the run's log, this connection
    /// (os-0038: the controller connected and its 229 reports were read,
    /// testing showed no navigation, and the log couldn't tell its keys
    /// from the X51v's own): the first 40 with what the shell answered.
    pub(super) acts_said: u16,
    /// The radio's DMA sender kept while it is powered down (taken
    /// once a start: R731).
    pub(super) tx_kept: Option<rp_bt_x51v::Tx>,
    /// The DMA receiver between the radio's power-ups (R748).
    pub(super) rx_kept: Option<&'static mut rp_bt_x51v::Rx>,
    /// A chime going to the headset (M6): its samples made as they
    /// go, when it began (ms) and the frames sent.
    pub(super) hs: Option<(rp_player::bell::Voice, u32, u32)>,
    /// When the headset's last sound ended (its stream paused 5 s on).
    pub(super) hs_idle: Option<u32>,
    /// `hs` is silence held while the volume sheet is open (R857): the
    /// headset kept unmuted, so a tick replaces it at once and is heard
    /// whole.
    pub(super) hs_fill: bool,
    /// The bonded headset called again (kit os-0041: the A50 missed the
    /// call at power-up and was never called again until the user paired
    /// it by hand): its bond's slot, when (ms) and the gap after that.
    pub(super) recall: Option<(u8, u32, u32)>,
    /// The bond store to seal on the card, owed since then (ms): written
    /// after the tap's answer is on the screen, not inside it (kit
    /// os-0041: each save held a Bluetooth pass 110-150 ms, the Wireless
    /// app frozen at every pair and forget).
    pub(super) save_owed: Option<u32>,
    /// File transfer's work area (R677), beside its session in the
    /// scratch's own end.
    pub(super) share_work: Option<&'static mut crate::btshare::Work>,
    /// A file offered (R677), told to the open program each pass until
    /// the user answers (the Wireless app opened for it may not be up
    /// yet when it first comes).
    pub(super) file_note: Option<rp_app::radio::Note>,
    /// Wi-Fi's state as last logged told to the radio (R673; the card
    /// log says what the coexistence settled on).
    pub(super) air_logged: Option<Option<u8>>,
    /// R779 M1b-3: what the radio asked of the OS while the sound
    /// thread read it (the loop away): input and events, handled by
    /// the loop's next Bluetooth pass as if just read; and how many
    /// didn't fit.
    pub(super) queued_acts: [Option<rp_hid::keymap::Action>; 8],
    pub(super) queued_evs: [Option<rp_bt_x51v::service::Event>; 6],
    pub(super) queue_lost: u32,
}

/// The OS's own card as Bluetooth's files (`rp_bt::bonds::Keep`): the
/// sealed bonds and TI's set-up script, through the image's card and
/// its read scratch, never a second owner of the controller. With another
/// card in the slot there are none: no key is written to it or taken from it.
pub(super) struct OsFiles<'a>(pub(super) &'a mut Option<(Card, u32)>);

impl<'a> OsFiles<'a> {
    /// `card`'s own.
    pub(super) fn on(card: &'a mut Option<(Card, u32)>) -> Self {
        Self(card)
    }
}

impl rp_bt::bonds::Keep for OsFiles<'_> {
    fn read(&mut self, path: &str, buf: &mut [u8]) -> Option<usize> {
        let (c, start) = self.0.as_mut().filter(|_| !super::visiting())?;
        rp_hal_x51v::cardsink::settle_sd();
        let mut vol = AnyVolume::mount(&mut *c, *start).ok()?;
        let (mut len, mut over) = (0usize, false);
        let r = rp_today::cardread::with(|scratch| {
            vol.read_range(path, 0, u64::MAX, scratch, &mut |chunk| {
                match buf.get_mut(len..len + chunk.len()) {
                    Some(o) => o.copy_from_slice(chunk),
                    None => over = true,
                }
                len += chunk.len();
            })
        });
        (r.is_ok() && !over).then_some(len)
    }

    fn write(&mut self, path: &str, data: &[u8]) -> bool {
        let Some((c, start)) = self.0.as_mut().filter(|_| !super::visiting()) else {
            return false;
        };
        rp_hal_x51v::cardsink::settle_sd();
        AnyVolume::mount(&mut *c, *start).is_ok_and(|mut vol| {
            rp_today::cardread::with(|scratch| vol.put(path, data, scratch).is_ok())
        })
    }
}

/// Bluetooth made ready in its slot (straight in, never on the
/// stack: the service is 8 KB and the OS's stack 40 KiB under a 22 KB
/// main frame): the bonds opened with the device key; when one is
/// kept the radio powered up by Dell's sequence, set up by TI's script
/// and page scan on. Nothing kept (or the store refused whole), the
/// radio isn't touched until the Wireless app switches it on or pairs.
/// What happened goes to the run log.
#[inline(never)]
#[optimize(size)]
pub(super) fn bt_start(
    card: &mut Option<(Card, u32)>,
    gpio: &RefCell<Gpio<rp_hal_pxa27x::Mmio>>,
    cpld: Option<&mut rp_bt_x51v::BoardCpld>,
    room: Option<&'static mut [u8]>,
) -> Option<&'static mut Bt> {
    use rp_bt::bonds;
    let (Some(cpld), Some(room)) = (cpld, room) else {
        let _ = writeln!(RunLog, "bluetooth: no CPLD or memory: no Bluetooth");
        return None;
    };
    let b = bt_make(room)?;
    let mut files = OsFiles(card);
    b.key = bonds::device_key_read(&mut files);
    let Some(key) = b.key else {
        let _ = writeln!(
            RunLog,
            "bluetooth: no device key: nothing paired, the radio left off"
        );
        return Some(b);
    };
    match bonds::load_in(&mut files, &key, b.scratch) {
        Ok(s) => b.svc.host.bonds = s,
        Err(why) => {
            let _ = writeln!(
                RunLog,
                "bluetooth: {} refused whole ({why:?}): the radio left off; a pairing makes a new store",
                bonds::PATH
            );
            return Some(b);
        }
    }
    if b.svc.host.bonds.is_empty() {
        let _ = writeln!(RunLog, "bluetooth: no bonds: the radio left off");
        return Some(b);
    }
    // the channels the A50's link played clean on (bta2dp-0047 to -0049),
    // kept on the card: the radio hops on the good ones only
    {
        use rp_bt::a2dp::channels;
        let mut sc = [0u8; channels::N];
        if bonds::Keep::read(&mut files, rp_bt::coex::SCORES_PATH, &mut sc) == Some(channels::N) {
            b.svc.channel_scores(sc);
            let _ = writeln!(
                RunLog,
                "bluetooth: the kept channel scores read: {} of 79 channels given (Wi-Fi off)",
                channels::count(&b.svc.channel_map())
            );
        } else {
            let _ = writeln!(
                RunLog,
                "bluetooth: no kept channel scores ({}): every channel given",
                rp_bt::coex::SCORES_PATH
            );
        }
    }
    // raised from the loop, Today already on the screen
    let _ = (gpio, cpld);
    // (the battery run measures without radios, whatever was on before)
    if draws::ON {
        return Some(b);
    }
    // switched off by hand: it stays off over a restart (R1284)
    let mut kept = [0u8; 2];
    let read = bonds::Keep::read(&mut files, btswitch::PATH, &mut kept);
    if !btswitch::on_at_start(read, &kept) {
        let _ = writeln!(RunLog, "bluetooth: off at start, as the owner left it");
        return Some(b);
    }
    b.deferred = Some(rp_app::radio::Ask::Power(true));
    Some(b)
}

/// The last switch of Bluetooth, to be kept on the card.
static BT_LEFT: rt::Global<Option<bool>> = rt::Global::new(None);

/// The slot filled, straight in (its own frame: the inquiry's 1.3 KB
/// list made beside the load and the bring-up, never under them).
#[inline(never)]
#[optimize(size)]
pub(super) fn bt_make(room: &'static mut [u8]) -> Option<&'static mut Bt> {
    // file transfer's session and work area (R677: 28 KB and 7 KB)
    // carved from the scratch's end, made once in place: the budgeted
    // RAM holds two pointers
    // (only where file transfer runs: none of it in this image while
    // the built-in radio keeps to ADR-0033 P3)
    let files = rp_bt_x51v::service::FILES;
    let at = room
        .len()
        .saturating_sub(if files { SHARE_ROOM } else { 0 });
    let (room, share_room) = room.split_at_mut(at);
    let carved = if files {
        rp_hal_mem::uninit_in::<rp_bt::share::Share>(share_room)
    } else {
        None
    };
    let (session, work) = match carved {
        Some((slot, rest)) => (
            Some(rp_bt::share::Share::make(slot)),
            rp_hal_mem::uninit_in::<crate::btshare::Work>(rest)
                .map(|(w, _)| crate::btshare::Work::make(w)),
        ),
        None => (None, None),
    };
    // its own state from the scratch's start (20 KB), not the image's zeroed
    // RAM: the image ends a megabyte before the loader, for a game
    let (at, room) = rp_hal_mem::uninit_in::<Bt>(room)?;
    let b = bt_make_in(at, room, work);
    if let Some(s) = session {
        b.svc.give_share(s);
    }
    Some(b)
}

/// Bluetooth's room of the shell's RAM, words: its own state, TI's script
/// (32 KB at most; a controller's record in its last 8 KB once the script
/// has run), and file transfer's.
pub(super) const BT_WORDS: usize =
    (core::mem::size_of::<Bt>() + 8 + 64 * 1024 + SHARE_ROOM).div_ceil(4);

/// File transfer's room at the end of Bluetooth's scratch.
pub(super) const SHARE_ROOM: usize = 64 * 1024;

#[inline(never)]
#[optimize(size)]
pub(super) fn bt_make_in(
    m: &'static mut core::mem::MaybeUninit<Bt>,
    room: &'static mut [u8],
    share_work: Option<&'static mut crate::btshare::Work>,
) -> &'static mut Bt {
    rp_hal_mem::in_place!(m, Bt {
        svc: @with rp_bt_x51v::service::Service::make,
        port: None,
        arrow: None,
        shown: false,
        scratch: room,
        key: None,
        rng: None,
        seeding: None,
        told: false,
        deferred: None,
        rise: Rise::No,
        rise_at: 0,
        rising: None,
        tx_kept: None,
        rx_kept: None,
        hs: None,
        hs_idle: None,
        hs_fill: false,
        recall: None,
        save_owed: None,
        share_work: share_work,
        file_note: None,
        air_logged: None,
        queued_acts: [None; 8],
        acts_said: 0,
        queued_evs: [None; 6],
        queue_lost: 0,
    })
}

/// The radio's packets read in one pass of the loop, at most: twice its
/// eight buffers.
const PACKETS_A_PASS: u8 = 16;

/// Whether `a` can only be done with the radio up.
const fn needs_radio(a: rp_app::radio::Ask) -> bool {
    use rp_app::radio::Ask;
    matches!(a, Ask::Power(true) | Ask::Search | Ask::Connect(_))
}

/// How far the radio has come on its way up.
#[derive(Default)]
pub(super) enum Rise {
    /// Off, or up already.
    #[default]
    No,
    /// Found on (Windows Mobile's hand-over) and held in reset since
    /// (ticks).
    Held(u32),
    /// Its reset released at (ticks): Dell's 300 ms. Whether it was found
    /// on.
    Starting(u32, bool),
    /// Its version being found.
    Finding(rp_bt_x51v::Find),
    /// TI's script being run: its length in the scratch.
    SettingUp(rp_bt_x51v::SetUp, usize),
    /// Up since the last ask, or it didn't come up: told to the ask that
    /// wanted it.
    Came(bool),
}

/// The most of one pass the radio's way up takes, ticks (3 ms): it sends a
/// command and the answer comes 2 to 5 ms later, so a pass does what is
/// ready and no pass waits long.
const RISE_TICKS: u32 = 3 * TICKS_MS;

/// The radio is between two commands of its set-up: the loop looks again
/// in a millisecond, not at its next frame.
pub(super) static BT_RISING: rt::Global<bool> = rt::Global::new(false);

/// Whether the ask `a` can be done now: one that needs the radio brings it
/// up first, a step a pass, the loop going round meanwhile.
///
/// Iterate (R805): Dell's driver and Linux's `hci_ti` do this in a thread of
/// its own, which costs a stack and a lock on the port. The set-up is 49
/// short commands and the waits between them, so here it is a state the
/// loop looks at: the same commands, no pass held by a wait, no memory.
#[inline(never)]
#[optimize(size)]
fn bt_risen(
    b: &mut Bt,
    a: rp_app::radio::Ask,
    gpio: &RefCell<Gpio<rp_hal_pxa27x::Mmio>>,
    cpld: Option<&mut rp_bt_x51v::BoardCpld>,
    card: &mut Option<(Card, u32)>,
) -> bool {
    if b.port.is_some() || !needs_radio(a) {
        return true;
    }
    // (no CPLD: the ask's own refusal)
    let Some(cpld) = cpld else { return true };
    let t0 = rt::ticks();
    loop {
        let had = core::mem::discriminant(&b.rise);
        if let Some(up) = bt_rise(b, gpio, cpld, card) {
            if !up {
                bt_give_back(b, gpio, cpld);
                let _ = writeln!(RunLog, "bluetooth: not started; powered down");
            }
            b.rise = Rise::Came(up);
            BT_RISING.with(|r| *r = false);
            return true;
        }
        let talking = matches!(b.rise, Rise::Finding(_) | Rise::SettingUp(..));
        BT_RISING.with(|r| *r = talking);
        // each stage its own pass: opening the port, the script's read
        if !talking
            || had != core::mem::discriminant(&b.rise)
            || rt::ticks().wrapping_sub(t0) >= RISE_TICKS
        {
            return false;
        }
        rt::check_in();
    }
}

/// One step of the radio's way up; `Some`: it ended, up or not.
#[inline(never)]
#[optimize(size)]
fn bt_rise(
    b: &mut Bt,
    gpio: &RefCell<Gpio<rp_hal_pxa27x::Mmio>>,
    cpld: &mut rp_bt_x51v::BoardCpld,
    card: &mut Option<(Card, u32)>,
) -> Option<bool> {
    let mut log = RunLog;
    let past = |since: u32, ms: u32| rt::ticks().wrapping_sub(since) / TICKS_MS >= ms;
    match &mut b.rise {
        Rise::No | Rise::Came(_) => {
            b.svc.reset();
            b.rise_at = rt::ticks();
            if rp_bt_x51v::powered(cpld) {
                rp_bt_x51v::reset_hold(cpld);
                b.rise = Rise::Held(rt::ticks());
                let _ = writeln!(log, "bluetooth: found on and reset, the loop going on");
            } else {
                rp_bt_x51v::power_up_start(&mut gpio.borrow_mut(), cpld);
                b.rise = Rise::Starting(rt::ticks(), false);
                let _ = writeln!(log, "bluetooth: its power raised, the loop going on");
            }
        }
        Rise::Held(since) => {
            if past(*since, rp_bt_x51v::RESET_HOLD_MS) {
                rp_bt_x51v::reset_release(cpld);
                b.rise = Rise::Starting(rt::ticks(), true);
            }
        }
        Rise::Starting(since, found_on) => {
            if !past(*since, rp_bt_x51v::RESET_MS) {
                return None;
            }
            let power = if *found_on {
                rp_bt_x51v::Power::Reset
            } else {
                rp_bt_x51v::Power::Raised
            };
            let open = rp_bt_x51v::open_port_with(
                &mut log,
                5,
                &mut gpio.borrow_mut(),
                cpld,
                power,
                &mut b.rising,
                BT_ROOMS.with(Option::take),
            );
            if let Some(port) = b.rising.as_mut()
                && b.tx_kept.is_some()
                && port.give_tx(&mut b.tx_kept)
            {
                let _ = writeln!(
                    log,
                    "  sends by DMA again (channel 5, kept from the last start)"
                );
            }
            if open.is_none() {
                return Some(false);
            }
            b.rise = Rise::Finding(rp_bt_x51v::Find::new());
        }
        Rise::Finding(find) => {
            let Some(port) = b.rising.as_mut() else {
                return Some(false);
            };
            let path = match find.step(&mut log, port) {
                rp_bt_x51v::Found::Waiting => return None,
                rp_bt_x51v::Found::Nothing => return Some(false),
                rp_bt_x51v::Found::Script(path) => path,
            };
            // TI's script read from this frame: under the bring-up the
            // card's read was the OS's deepest stack path (the stack rule)
            let _ = writeln!(log, "step 4 of 5: TI's script from the card");
            let mut files = OsFiles(card);
            let Some(n) = rp_bt::bonds::Keep::read(&mut files, path.as_str(), b.scratch) else {
                let _ = writeln!(log, "  {}: not on the card", path.as_str());
                return Some(false);
            };
            let Some(s) = rp_bt_x51v::SetUp::new(&mut log, path.as_str(), &b.scratch[..n], 5)
            else {
                return Some(false);
            };
            b.rise = Rise::SettingUp(s, n);
        }
        Rise::SettingUp(s, n) => {
            let Some(port) = b.rising.as_mut() else {
                return Some(false);
            };
            let up = s.step(&mut log, port, &b.scratch[..*n])?;
            if !up || !b.svc.start(&mut log, port) {
                return Some(false);
            }
            // its line received by DMA from here (R748): a look by the CPU
            // reads one 64-byte FIFO, the radio held until the next
            if let Some(r) = b.rx_kept.take().or_else(|| {
                BT_RX_ROOMS
                    .with(Option::take)
                    .and_then(rp_bt_x51v::rx_by_dma)
            }) {
                port.give_rx(r);
                let _ = writeln!(log, "bluetooth: receives by DMA (channel 7)");
            }
            // (swapped in place: its framer is 1 KB, never on the stack)
            core::mem::swap(&mut b.port, &mut b.rising);
            return Some(true);
        }
    }
    None
}

/// A radio on its way up put down again: the port given back, the power
/// off.
fn bt_give_back(
    b: &mut Bt,
    gpio: &RefCell<Gpio<rp_hal_pxa27x::Mmio>>,
    cpld: &mut rp_bt_x51v::BoardCpld,
) {
    if let Some(mut port) = b.rising.take() {
        // the DMA sender kept for the next start (R731)
        if let Some(t) = port.take_tx() {
            b.tx_kept = Some(t);
        }
        rt::give_btuart(port.uart.into_inner());
    }
    rp_bt_x51v::power_down(&mut gpio.borrow_mut(), cpld);
}

/// The radio, brought up by [`bt_risen`], taken into use (a bonded headset
/// called); or down (the service stopped, Dell's sequence reversed, the
/// BTUART given back with its clock off), `on` its way up or not. `true`
/// when it is as asked.
#[inline(never)]
#[optimize(size)]
pub(super) fn bt_power(
    b: &mut Bt,
    on: bool,
    gpio: &RefCell<Gpio<rp_hal_pxa27x::Mmio>>,
    cpld: &mut rp_bt_x51v::BoardCpld,
) -> bool {
    let mut log = RunLog;
    let rise = core::mem::take(&mut b.rise);
    if !on {
        BT_RISING.with(|r| *r = false);
        if !matches!(rise, Rise::No | Rise::Came(_)) {
            bt_give_back(b, gpio, cpld);
            let _ = writeln!(RunLog, "bluetooth: powered down before it was up");
        }
        if let Some(mut port) = b.port.take() {
            b.svc.stop(&mut log, &mut port);
            // the DMA sender kept for the next start (R731)
            if let Some(t) = port.take_tx() {
                b.tx_kept = Some(t);
            }
            if let Some(r) = port.take_rx() {
                let _ = writeln!(
                    RunLog,
                    "bluetooth: receives by DMA: the most one look found {} bytes, faults {}, looks before the channel started {}",
                    r.most, r.faults, r.early
                );
                b.rx_kept = Some(r);
            }
            rp_bt_x51v::power_down(&mut gpio.borrow_mut(), cpld);
            rt::give_btuart(port.uart.into_inner());
            let _ = writeln!(RunLog, "bluetooth: powered down");
        }
        b.svc.reset();
        b.recall = None;
        return true;
    }
    if !matches!(rise, Rise::Came(true)) {
        // in use already, or it didn't come up
        return b.port.is_some();
    }
    // A bonded headset called as the radio comes up, the way Android's
    // PhonePolicy.autoConnect calls its most recent A2DP device when
    // Bluetooth turns on (os-0038: ours only waited to be called, and the
    // A50, which waits to be called itself, never came back). Its slot's
    // bond: one that has played here first (a learned level).
    let headset = b
        .svc
        .host
        .bonds
        .slots()
        .filter(|(_, d)| d.kind == rp_bt::bonds::Kind::Audio)
        .max_by_key(|(i, d)| (d.level.0 > 0, core::cmp::Reverse(*i)))
        .map(|(i, _)| i);
    if let Some(i) = headset
        && b.deferred.is_none()
    {
        b.deferred = Some(rp_app::radio::Ask::Connect(0x80 + i as u8));
    }
    let _ = writeln!(
        RunLog,
        "bluetooth: up in {} ms, {} bonded, {}",
        rt::ticks().wrapping_sub(b.rise_at) / TICKS_MS,
        b.svc.host.bonds.iter().count(),
        if headset.is_some() {
            "its headset called"
        } else {
            "waiting for a bonded device"
        }
    );
    true
}

/// ADR-0029's generator: the slices' seeding finished now, or seeded
/// whole (2 s) if none was started (quality audit C113).
#[inline(never)]
pub(super) fn bt_rng(b: &mut Bt) -> Option<&mut rp_crypto::drbg::Generator> {
    if b.rng.is_none() {
        let mut log = RunLog;
        // the slices' seeding finished now if one is under way (the
        // bytes asked before it was done), else the whole of it
        b.rng = match b.seeding.take() {
            Some(mut s) => {
                s.run_whole();
                s.finish(&mut log)
            }
            None => rp_wifi_x51v::generator(&mut log),
        };
        let _ = writeln!(
            RunLog,
            "bluetooth: the generator {}",
            if b.rng.is_some() {
                "seeded"
            } else {
                "refused: no pairing"
            }
        );
    }
    b.rng.as_mut()
}

/// The controller at `a`'s map from the controller list inside the OS
/// ([`rp_devdb::PADS`]), by its bond's IDs. Not listed, or no IDs: its
/// buttons in the PS4's order, as before.
#[inline(never)]
#[optimize(size)]
pub(super) fn bt_map(b: &mut Bt, a: rp_bt::Addr) {
    let Some((v, p)) = b.svc.host.bonds.get(&a).and_then(|d| d.ids) else {
        b.svc.set_map(&a, None);
        return;
    };
    let map = rp_devdb::find_pad(v, p);
    let _ = writeln!(
        RunLog,
        "bluetooth: controller {v:04x}:{p:04x} {}",
        if map.is_some() {
            "in the list"
        } else {
            "not in the list: the PS4's order"
        }
    );
    b.svc.set_map(&a, map);
}

/// How long after the change the bond store is sealed (ms): past the
/// tap's answer (a frame or two) and its opening animation.
pub(super) const SAVE_AFTER_MS: u32 = 400;

/// The bond store owed to the card from `now` ([`Bt::save_owed`]); `true`
/// (it will be kept), for the callers' logs.
fn bt_save_soon(b: &mut Bt, now: u32) -> bool {
    if b.save_owed.is_none() {
        b.save_owed = Some(now);
    }
    true
}

/// The bond store written to the card, sealed under the device key
/// (made now at the first pairing) with a fresh nonce.
#[inline(never)]
#[optimize(size)]
pub(super) fn bt_save(b: &mut Bt, card: &mut Option<(Card, u32)>) -> bool {
    use rp_bt::bonds;
    let mut files = OsFiles(card);
    if b.key.is_none() {
        let Some(rng) = bt_rng(b) else { return false };
        b.key = bonds::device_key(&mut files, Some(&mut |k: &mut [u8]| rng.fill(k)));
    }
    let Some(key) = b.key else {
        let _ = writeln!(RunLog, "bluetooth: no device key: the bond not kept");
        return false;
    };
    let mut nonce = [0u8; bonds::NONCE];
    match bt_rng(b) {
        Some(rng) => rng.fill(&mut nonce),
        None => return false,
    }
    let ok = bonds::save_in(&mut files, &b.svc.host.bonds, &key, &nonce, b.scratch);
    let _ = writeln!(
        RunLog,
        "bluetooth: {} bonds {}",
        b.svc.host.bonds.iter().count(),
        if ok {
            "kept on the card, sealed"
        } else {
            "NOT kept: the card refused"
        }
    );
    ok
}

/// The open program asks the radios (the Wireless app, R667).
#[inline(never)]
#[optimize(size)]
pub(super) fn bt_ask(
    b: &mut Bt,
    a: rp_app::radio::Ask,
    shell: &mut Shell,
    gpio: &RefCell<Gpio<rp_hal_pxa27x::Mmio>>,
    cpld: Option<&mut rp_bt_x51v::BoardCpld>,
    card: &mut Option<(Card, u32)>,
    now: u32,
) {
    use rp_app::radio::{Ask, Note};
    if crate::oswifi::is_wifi(a) {
        crate::oswifi::remember(a);
        crate::oswifi::queue(a);
        return;
    }
    // one that needs the radio, whoever asks, waits for it to come up
    // ([`bt_risen`], which then asks this again)
    if b.port.is_none() && needs_radio(a) && cpld.is_some() && !matches!(b.rise, Rise::Came(_)) {
        b.deferred = Some(a);
        return;
    }
    let _ = writeln!(RunLog, "bluetooth: asked {a:?}");
    match a {
        Ask::Power(on) => {
            let Some(cpld) = cpld else { return };
            bt_power(b, on, gpio, cpld);
            shell.radio_note(Note::Radios {
                wifi: crate::oswifi::is_on(),
                bt: b.port.is_some(),
            });
        }
        Ask::Search => {
            let up = match cpld {
                Some(c) => bt_power(b, true, gpio, c),
                None => false,
            };
            let Some(port) = b.port.as_mut().filter(|_| up) else {
                shell.radio_note(Note::SearchDone);
                return;
            };
            if !b.svc.search(port) {
                shell.radio_note(Note::SearchDone);
            }
            let _ = writeln!(
                RunLog,
                "bluetooth: the search began, {} pages stopped for it (R946)",
                b.svc.stopped_pages
            );
            // the generator seeded beside the search (C113), ready
            // for a keyboard's PIN before one can be tapped
            if b.rng.is_none() && b.seeding.is_none() {
                b.seeding = rp_wifi_x51v::Seeding::start(&mut RunLog);
            }
        }
        Ask::Pair { id, pin, len } => {
            let pin = &pin[..usize::from(len).min(pin.len())];
            let r = match b.port.as_mut() {
                Some(port) => b.svc.pair(port, id, pin, now),
                None => Err("the radio is off"),
            };
            if let Err(why) = r {
                let _ = writeln!(RunLog, "bluetooth: pair {id} refused: {why}");
                shell.radio_note(Note::TimedOut);
            }
        }
        Ask::Stop => {
            let mut log = RunLog;
            if let Some(port) = b.port.as_mut() {
                b.svc.stop(&mut log, port);
            }
        }
        Ask::Random => {
            let mut r = [0u8; 32];
            if let Some(rng) = bt_rng(b) {
                rng.fill(&mut r);
                shell.radio_note(Note::Random(r));
            }
        }
        // M6: a paired headset connected for the OS's sound, or let go
        Ask::Connect(id) => {
            let up = match cpld {
                Some(c) => bt_power(b, true, gpio, c),
                None => false,
            };
            let bond = b
                .svc
                .host
                .bonds
                .at(usize::from(id.wrapping_sub(0x80)))
                .map(|d| (d.addr, *d));
            let ok = match (b.port.is_some() && up && id >= 0x80, bond) {
                (true, Some((addr, d))) => {
                    let q = bt_quirks(&addr, d.name());
                    let Some(port) = b.port.as_mut() else { return };
                    // a search under way first ended: the radio can't
                    // page while it inquires (R727: kit os-0020's
                    // CONNECT taps during a search each failed with
                    // nothing on the screen; Android's own rule is to
                    // cancel discovery before a connection)
                    if b.svc.searching() {
                        let mut log = RunLog;
                        b.svc.stop(&mut log, port);
                        let _ = writeln!(RunLog, "bluetooth: the search ended for the connection");
                        shell.radio_note(Note::SearchDone);
                        // the connection asked next pass, once the
                        // radio's one command credit is back from the
                        // cancel
                        b.deferred = Some(Ask::Connect(id));
                        return;
                    }
                    b.svc.connect_sink(port, &addr, q, now)
                }
                _ => false,
            };
            if !ok {
                let _ = writeln!(RunLog, "bluetooth: the headset couldn't be paged");
                bt_bonds_note(b, shell);
            }
        }
        // the headset's test: the first chime, at the chime's level
        Ask::TestSound if hs_up(b) => {
            // a search under way ended first: an inquiry takes the
            // radio off the headset's link for most of its 5 s, and
            // the sound starves (kit os-0023: the first chime asked
            // 500 ms into a search never finished). Sound wins, as
            // the connection does (R727).
            if b.svc.searching()
                && let Some(port) = b.port.as_mut()
            {
                let mut log = RunLog;
                b.svc.stop(&mut log, port);
                let _ = writeln!(RunLog, "bluetooth: the search ended for the sound");
                shell.radio_note(Note::SearchDone);
                b.deferred = Some(Ask::TestSound);
                return;
            }
            // a chime asked over one still playing: how the last went
            // (kit os-0022: three asked, none logged as sent)
            if let (Some((_, _, sent)), Some(port)) = (b.hs.as_ref(), b.port.as_ref()) {
                let _ = writeln!(
                    RunLog,
                    "bluetooth: chime over an unfinished one (sent {sent}; stuck {}, CTS {} ms, can play {}; freed {}; mode chg {} last {:?}, unsniff {}; DMA sends {}, queue wait {} us, bufs {})",
                    port.stuck,
                    port.held_ms,
                    b.svc.can_play(),
                    b.svc.host.freed,
                    b.svc.host.modes,
                    b.svc.host.mode,
                    b.svc.host.unsniffed,
                    port.tx.as_ref().map_or(0, |t| t.sent),
                    port.gap_us,
                    b.svc.host.room.free()
                );
            }
            hs_chime(b, 0, CHIME_AMPLITUDE, now);
        }
        Ask::TestSound => {
            let _ = writeln!(RunLog, "bluetooth: no headset streaming: no test sound");
        }
        Ask::Disconnect(id) => {
            let mut log = RunLog;
            let addr = b
                .svc
                .host
                .bonds
                .at(usize::from(id.wrapping_sub(0x80)))
                .map(|d| d.addr)
                .filter(|_| id >= 0x80);
            if let Some(port) = b.port.as_mut() {
                let went = addr.is_some_and(|a| b.svc.let_go(&mut log, port, &a));
                let _ = writeln!(RunLog, "bluetooth: disconnect {id:#04x}: let go {went}");
            }
        }
        // a paired device forgotten (2026-12-11): let go if it is the
        // connected one, its bond out of the store, the store sealed on
        // the card again, then the rows left told afresh
        Ask::Forget(id) => {
            b.recall = None;
            let addr = b
                .svc
                .host
                .bonds
                .at(usize::from(id.wrapping_sub(0x80)))
                .map(|d| d.addr)
                .filter(|_| id >= 0x80);
            let Some(addr) = addr else {
                let _ = writeln!(RunLog, "bluetooth: forget {id:#04x}: no such bond");
                return;
            };
            let mut log = RunLog;
            let linked = match b.port.as_mut() {
                Some(port) => b.svc.let_go(&mut log, port, &addr),
                None => false,
            };
            let gone = b.svc.host.bonds.remove(&addr);
            let kept = gone && bt_save_soon(b, now);
            let _ = writeln!(
                RunLog,
                "bluetooth: a bond forgotten ({}), the store {}",
                if linked {
                    "let go first"
                } else {
                    "not connected"
                },
                if kept {
                    "to be sealed on the card again"
                } else {
                    "NOT written"
                }
            );
            shell.radio_note(Note::Forgot);
            bt_bonds_note(b, shell);
        }
        // a paired device's own name (Windows Mobile's Display Name): kept
        // with its bond, the store sealed on the card again, the rows told
        Ask::Rename { id, name, len } => {
            let slot = usize::from(id.wrapping_sub(0x80));
            let addr = b
                .svc
                .host
                .bonds
                .at(slot)
                .map(|d| d.addr)
                .filter(|_| id >= 0x80);
            let Some(addr) = addr else {
                let _ = writeln!(RunLog, "bluetooth: rename {id:#04x}: no such bond");
                return;
            };
            let Some(mut bond) = b.svc.host.bonds.get(&addr).copied() else {
                return;
            };
            bond.set_name(&name[..usize::from(len).min(name.len())]);
            b.svc.host.bonds.add(bond);
            let kept = bt_save_soon(b, now);
            let _ = writeln!(
                RunLog,
                "bluetooth: a bond renamed, the store {}",
                if kept {
                    "to be sealed on the card again"
                } else {
                    "NOT written"
                }
            );
            bt_bonds_note(b, shell);
        }
        // a paired device's services (Windows Mobile's Services tab): kept
        // with its bond at once, no reconnect, the store sealed again
        Ask::Services { id, off } => {
            let slot = usize::from(id.wrapping_sub(0x80));
            let bond = b.svc.host.bonds.at(slot).copied().filter(|_| id >= 0x80);
            let Some(mut bond) = bond else {
                let _ = writeln!(RunLog, "bluetooth: services {id:#04x}: no such bond");
                return;
            };
            bond.off = off & rp_bt::bonds::BUTTONS_OFF;
            b.svc.host.bonds.add(bond);
            let kept = bt_save_soon(b, now);
            let _ = writeln!(
                RunLog,
                "bluetooth: a bond's services off {:#04x}, the store {}",
                bond.off,
                if kept {
                    "to be sealed on the card again"
                } else {
                    "NOT written"
                }
            );
            bt_bonds_note(b, shell);
        }
        // the answer to a file offered (R677)
        Ask::FileAnswer(yes) => {
            b.file_note = None;
            if rp_bt_x51v::service::FILES {
                bt_file_answer(b, yes, shell, card, now);
            }
        }
        Ask::WifiPower(_)
        | Ask::WifiScan
        | Ask::WifiLeave
        | Ask::WifiJoin
        | Ask::WifiCheck
        | Ask::WifiSave { .. }
        | Ask::WifiForget { .. }
        | Ask::WifiInfo
        | Ask::WifiRenew
        | Ask::WifiPing(_)
        | Ask::WifiAddress { .. }
        | Ask::WifiAddressOf { .. }
        | Ask::WifiDoze(_) => {}
    }
}

/// The owner's answer given to the file session, its events told.
#[inline(never)]
pub(super) fn bt_file_answer(
    b: &mut Bt,
    yes: bool,
    shell: &mut Shell,
    card: &mut Option<(Card, u32)>,
    now: u32,
) {
    let mut evs = [None; 2];
    let mut k = 0;
    if let (Some(port), Some(work)) = (b.port.as_mut(), b.share_work.as_deref_mut()) {
        let mut shared = crate::btshare::Shared {
            dev: card.as_mut().map(|(c, s)| (c, *s)),
            work,
        };
        b.svc.share_decide(port, yes, &mut shared, &mut |e| {
            if let Some(s) = evs.get_mut(k) {
                *s = Some(e);
                k += 1;
            }
        });
    }
    let _ = writeln!(
        RunLog,
        "bluetooth: the file offered {}",
        if yes { "accepted" } else { "declined" }
    );
    bt_events(b, &evs, shell, now);
}

/// A file offered (R677) as the open program's note: the sender's
/// bond name, the file's name cut keeping its end (its extension).
#[inline(never)]
pub(super) fn bt_offer_note(
    b: &Bt,
    a: rp_bt::Addr,
    len: Option<u32>,
) -> Option<rp_app::radio::Note> {
    use rp_app::radio::{FILE_NAME, Note};
    let offered = b.svc.offered()?.get();
    let mut from = [0u8; 32];
    let who = b
        .svc
        .host
        .bonds
        .get(&a)
        .map_or(&b"A paired device"[..], |d| d.name());
    let fl = who.len().min(32);
    from[..fl].copy_from_slice(&who[..fl]);
    let mut name = [0u8; FILE_NAME];
    let cut = offered.len().saturating_sub(FILE_NAME);
    let nl = offered.len() - cut;
    name[..nl].copy_from_slice(&offered[cut..]);
    Some(Note::FileOffered {
        from,
        from_len: fl as u8,
        name,
        name_len: nl as u8,
        len: len.unwrap_or(0),
    })
}

/// A device's known quirks (Android's interop list, by its address and
/// name).
#[inline(never)]
#[optimize(size)]
pub(super) fn bt_quirks(addr: &rp_bt::Addr, name: &[u8]) -> u32 {
    let mut msb = *addr;
    // ours least significant byte first (HCI's order), the list's most
    msb.reverse();
    let q = rp_devdb::quirks(&rp_devdb::Known {
        addr: Some(msb),
        name: Some(name).filter(|n| !n.is_empty()),
        ids: None,
        maker: None,
    });
    let _ = writeln!(RunLog, "bluetooth: the device's known quirks {q:#x}");
    q
}

/// Whether `a` is connected now: the keyboard or controller on its link,
/// or a headset whose sound stream is open (streaming or paused); both at
/// once (R804). Every note that says connected or not takes it from here
/// (R728).
#[inline(never)]
pub(super) fn bt_linked(b: &Bt, a: &rp_bt::Addr) -> bool {
    b.svc.connected().is_some_and(|c| c.0 == *a)
        || b.svc.sink().is_some_and(|s| {
            s.addr == *a
                && (s.stage() == rp_bt_x51v::sink::Stage::Streaming
                    || s.stage() == rp_bt_x51v::sink::Stage::Paused)
        })
}

/// Every bond told to the open program again, each connected or not
/// (the headset's connection began or ended, M6).
#[inline(never)]
pub(super) fn bt_bonds_note(b: &Bt, shell: &mut Shell) {
    use rp_app::radio::Note;
    // numbered by their slots: a number stays its device's (R754)
    for (i, bond) in b.svc.host.bonds.slots() {
        let mut name = [0u8; 32];
        let n = bond.name().len().min(32);
        name[..n].copy_from_slice(&bond.name()[..n]);
        shell.radio_note(Note::Found {
            id: 0x80 + i as u8,
            name,
            len: n as u8,
            kind: radio_kind(Some(bond.kind)),
            paired: true,
            connected: bt_linked(b, &bond.addr),
        });
        if bond.kind == rp_bt::bonds::Kind::Audio {
            shell.radio_note(Note::Services {
                id: 0x80 + i as u8,
                off: bond.off,
            });
        }
    }
}

/// The service's events since the last pass, for the open program and
/// the run log; a pairing's bond saved.
#[inline(never)]
#[optimize(size)]
pub(super) fn bt_events(
    b: &mut Bt,
    evs: &[Option<rp_bt_x51v::service::Event>],
    shell: &mut Shell,
    ms: u32,
) -> bool {
    use rp_app::radio::Note;
    use rp_bt_x51v::service::{Event, Fail};
    let mut open = false;
    for e in evs.iter().flatten() {
        if !matches!(e, Event::Found(_)) {
            let _ = writeln!(RunLog, "bluetooth: {e:?} at {ms} ms");
        }
        match *e {
            Event::Found(id) => {
                let Some(s) = b.svc.seen(id) else { continue };
                let _ = writeln!(
                    RunLog,
                    "bluetooth: found {id} {:?} \"{}\"",
                    s.kind,
                    core::str::from_utf8(&s.name[..usize::from(s.len)]).unwrap_or("")
                );
                // R1018 (today-0239: the A50 twice in the Bluetooth list): a
                // bonded device the search finds is its bond's row, under
                // the bond's number. Under the search's number its first
                // note, unnamed, matched no row and came as a second one,
                // which took the name a moment later.
                let bond = b
                    .svc
                    .host
                    .bonds
                    .slots()
                    .find(|(_, d)| d.addr == s.found.addr)
                    .map(|(i, d)| (0x80 + i as u8, d.kind));
                if let Some((bid, kind)) = bond {
                    let mut name = s.name;
                    let mut len = s.len;
                    if len == 0
                        && let Some(d) = b.svc.host.bonds.get(&s.found.addr)
                    {
                        let n = d.name().len().min(32);
                        name = [0u8; 32];
                        name[..n].copy_from_slice(&d.name()[..n]);
                        len = n as u8;
                    }
                    shell.radio_note(Note::Found {
                        id: bid,
                        name,
                        len,
                        kind: radio_kind(Some(kind)),
                        paired: true,
                        connected: bt_linked(b, &s.found.addr),
                    });
                    continue;
                }
                shell.radio_note(Note::Found {
                    id,
                    name: s.name,
                    len: s.len,
                    kind: radio_kind(s.kind),
                    paired: false,
                    connected: false,
                });
            }
            Event::SearchDone | Event::SearchFailed(_) => {
                let (n, looked) = b.svc.sliced();
                if n > 0 {
                    let _ = writeln!(
                        RunLog,
                        "bluetooth: the search beside Wi-Fi: {n} slices, looked {looked} ms"
                    );
                }
                shell.radio_note(Note::SearchDone);
            }
            Event::Paired(_) => {
                bt_save_soon(b, ms);
                shell.radio_note(Note::Paired);
                // its bond's number told at once, so the row connects
                // it with no second tap (R725)
                bt_bonds_note(b, shell);
            }
            Event::PairFailed(Fail::WrongPin) => shell.radio_note(Note::WrongPin),
            Event::PairFailed(Fail::TimedOut) => shell.radio_note(Note::TimedOut),
            // a controller's descriptor and IDs kept in its bond: saved
            // again, so it reconnects with its layout and no SDP; its
            // map found in the controller list
            // paired again, its old key refused (R1018): the new key saved
            Event::Rekeyed(_) => {
                bt_save_soon(b, ms);
            }
            Event::Described(a) => {
                bt_save_soon(b, ms);
                bt_map(b, a);
            }
            Event::Connected(a, rp_bt::bonds::Kind::Controller) => {
                b.acts_said = 0;
                bt_map(b, a);
                bt_bonds_note(b, shell);
            }
            // a headset (M6): its quirks for the session; its stream's
            // start and end told to the program
            Event::Connected(a, rp_bt::bonds::Kind::Audio) => {
                let name = b.svc.host.bonds.get(&a).map(|d| *d);
                let q = bt_quirks(&a, name.as_ref().map_or(&[][..], |d| d.name()));
                b.svc.set_sink_quirks(&a, q);
            }
            Event::Streaming(_) | Event::SinkOver(..) | Event::Connected(..) | Event::Gone(_) => {
                // R945: what the link carried before it went (today-0189's
                // controller went 8 s in, twice, saying nothing of it)
                if matches!(e, Event::Gone(_)) {
                    let _ = writeln!(
                        RunLog,
                        "bluetooth: gone after {} reports ({} full, {} points; channels {:06b})",
                        b.svc.reports, b.svc.fulls, b.svc.points, b.svc.hid_ch
                    );
                }
                bt_recall(b, e, ms);
                bt_bonds_note(b, shell);
            }
            Event::Refused(..) | Event::BadReport => {}
            // file transfer (R677): an offer asked in Wireless (opened
            // for it), its end told; the rest logged above
            Event::Offered(a, len) if rp_bt_x51v::service::FILES => {
                b.file_note = bt_offer_note(b, a, len);
                open = b.file_note.is_some();
            }
            Event::Received(..) | Event::TransferStopped(_) if rp_bt_x51v::service::FILES => {
                b.file_note = None;
                shell.radio_note(Note::FileDone {
                    kept: matches!(e, Event::Received(..)),
                });
            }
            Event::Offered(..)
            | Event::Received(..)
            | Event::Sent(_)
            | Event::FilesChanged(_)
            | Event::TransferStopped(_) => {}
            // the link's signal (logged above with its raw reads)
            Event::Signal { percent, .. } => shell.radio_note(Note::BtSignal { percent }),
        }
    }
    open
}

/// The first wait before a headset that didn't answer is called again
/// (ms), doubled each time to [`RECALL_MOST_MS`].
pub(super) const RECALL_FIRST_MS: u32 = 30_000;
/// The longest wait between calls (ms): a headset switched on later joins
/// within five minutes without a tap. Windows Mobile waited to be called
/// (the A50 waits too) and Android calls once at power-up; ours keeps
/// calling a headset that missed, more and more rarely, so the radio's
/// page (about 5 s of its time, under 2% at the longest gap) costs little.
pub(super) const RECALL_MOST_MS: u32 = 300_000;

/// A headset's session over or begun at `ms`: one that didn't answer, or
/// that ended its stream or link itself, is called again later; one that
/// plays, or one let go on purpose, isn't.
fn bt_recall(b: &mut Bt, e: &rp_bt_x51v::service::Event, ms: u32) {
    use rp_bt_x51v::service::Event;
    match *e {
        Event::Streaming(_) => b.recall = None,
        Event::SinkOver(a, why) if rp_bt::a2dp::call_again(why) => {
            if let Some((i, _)) = b.svc.host.bonds.slots().find(|(_, d)| d.addr == a) {
                let gap = b.recall.map_or(RECALL_FIRST_MS, |r| r.2);
                b.recall = Some((i as u8, ms.wrapping_add(gap), gap));
            }
        }
        Event::SinkOver(..) => b.recall = None,
        _ => {}
    }
}

/// What a Bluetooth pass gave the loop.
#[derive(Default)]
pub(super) struct BtPass {
    /// A device's key or button was used.
    pub(super) input: bool,
    /// Back to the loader asked.
    pub(super) back: bool,
    /// An action the loop carries out (a program, a change, a game).
    pub(super) act: Option<Action>,
    /// The shell's screen to draw.
    pub(super) redraw: bool,
    /// The keys and buttons taken, for the input trail.
    pub(super) pressed: [Option<&'static str>; 4],
}

/// A press's name in the input trail (a mouse's motion has none).
fn press_name(a: rp_hid::keymap::Action) -> Option<&'static str> {
    use rp_hid::keymap::Action as K;
    Some(match a {
        K::Up => "Up",
        K::Down => "Down",
        K::Left => "Left",
        K::Right => "Right",
        K::Enter => "Enter",
        K::Back => "Back",
        K::Start => "Start",
        K::SwitchApps => "next program",
        // never which (a password may be typed)
        K::Char(_) => "a character",
        K::Pointer { .. } => return None,
        _ => "another key",
    })
}

/// R945: Bluetooth passes since the controller's last 5-second line.
static BT_PASSES: rt::Global<u32> = rt::Global::new(0);

/// One pass of Bluetooth in the OS's loop: at most one packet from
/// the radio (a device's keys into the shell), the service's events
/// to the open program, and the program's asks done.
#[inline(never)]
#[optimize(size)]
pub(super) fn bt_pass(
    b: &mut Bt,
    shell: &mut Shell,
    gpio: &RefCell<Gpio<rp_hal_pxa27x::Mmio>>,
    mut cpld: Option<&mut rp_bt_x51v::BoardCpld>,
    card: &mut Option<(Card, u32)>,
    ms: u32,
) -> BtPass {
    let mut out = BtPass::default();
    // R945: a controller's reports said each 5 s while they change (kit
    // c8a72c78's froze with nothing said of them), and its first full
    // report's bytes once
    BT_PASSES.with(|p| *p = p.wrapping_add(1));
    // R945: the links' events said as they change (a reconnect that
    // fails says where: the call, the key asked, the link made or lost)
    static LINKS_SAID: rt::Global<u32> = rt::Global::new(0);
    let n = b.svc.host.link_n;
    // (and each ask again, with the line's state then)
    let key = n ^ b.svc.host.auth_again << 16;
    if LINKS_SAID.with(|s| core::mem::replace(s, key)) != key {
        let _ = writeln!(
            RunLog,
            "bluetooth: link events {n} at {ms} ms (event << 8 | status, docs/hw/bluetooth.md R945): {:04x?}; auth asked again {}, last link made {}; commands held {}, forced {}",
            b.svc.host.link_log,
            b.svc.host.auth_again,
            b.svc.host.links.made,
            b.port.as_ref().map_or(0, |p| p.cmd_held),
            b.port.as_ref().map_or(0, |p| p.cmd_forced)
        );
    }
    static SAID: rt::Global<(u32, u32, u8, u8, usize)> = rt::Global::new((0, 0, 0, 0, 0));
    if ms.wrapping_sub(SAID.with(|s| s.0)) >= 5_000
        && let Some((_, rp_bt::bonds::Kind::Controller)) = b.svc.connected()
    {
        let (r, f) = (b.svc.reports + b.svc.bad, b.svc.first_full_n);
        let (ch, sdp, have, acl) = b.svc.hid_trace();
        // (kit 0041a87a: a controller that sent nothing was never said)
        if SAID.with(|s| (s.1, s.2, s.3, s.4)) != (r, f, ch, have) || r == 0 {
            let _ = writeln!(
                RunLog,
                "bluetooth: controller channels {ch:06b}, SDP open {sdp} with {have} bytes, radio pieces {} ({} refused), events {}; {} reports, {} full, {} refused, {} points, the last {} ms ago, the longest gap between two {} ms; first full {:02x?}",
                acl.0,
                acl.1,
                acl.2,
                b.svc.reports,
                b.svc.fulls,
                b.svc.bad,
                b.svc.points,
                ms.wrapping_sub(b.svc.last_rep),
                core::mem::take(&mut b.svc.rep_gap),
                &b.svc.first_full[..usize::from(f)]
            );
        }
        let (pieces, frames, int, ctl) = b.svc.host_trace();
        // R945 (kit c61856b2: 4.4 reports a second, Wi-Fi off, a couple
        // of seconds behind): the line's bytes and the radio's sleeps
        // (HCILL), the passes that read it, and the link's mode changes
        let passes = BT_PASSES.with(core::mem::take);
        let (heard, slept) = b.port.as_ref().map_or((0, 0), |p| (p.heard, p.slept));
        let _ = writeln!(
            RunLog,
            "bluetooth: the last pieces {pieces:04x?}; {} frames, the last to {:04x?}; interrupt {int:04x?}, control {ctl:04x?}; line bytes {heard}, radio sleeps {slept}, passes {passes}, link modes {} (last {:?})",
            frames.0, frames.1, b.svc.host.modes, b.svc.host.mode
        );
        let _ = writeln!(
            RunLog,
            "bluetooth: channel notes {} (kind 1 ours, 2 the device's, 3 closed, 4 refused; PSM; CID or result): {:012x?}",
            b.svc.chan_n, b.svc.chan_log
        );
        SAID.with(|s| *s = (ms, r, f, ch, have));
    }
    // the bond store sealed once the tap that changed it has its answer
    if let Some(t) = b.save_owed
        && ms.wrapping_sub(t) >= SAVE_AFTER_MS
        && !super::visiting()
    {
        b.save_owed = None;
        bt_save(b, card);
    }
    let mut evs = [None; 6];
    let mut k = 0;
    // R779 M1b-3: what the sound thread read from the radio while the
    // loop was away, handled first, as if read now
    for e in core::mem::replace(&mut b.queued_evs, [None; 6])
        .into_iter()
        .flatten()
    {
        if let Some(s) = evs.get_mut(k) {
            *s = Some(e);
            k += 1;
        }
    }
    let acts_said = &mut b.acts_said;
    let mut on_act = |a: rp_hid::keymap::Action| {
        out.input = true;
        if let Some(p) = press_name(a)
            && let Some(s) = out.pressed.iter_mut().find(|s| s.is_none())
        {
            *s = Some(p);
        }
        let answer = bt_action(shell, a);
        // by name, never the key itself (a typed character could be a
        // password's; R938: and 1.3 KB of printing no longer in the image)
        if *acts_said < 40
            && let Some(p) = press_name(a)
        {
            *acts_said += 1;
            // (whether the shell acted, not its answer printed whole: the
            // shell's Debug printer was 1.3 KB of the image, Game Mode's line)
            let acted = if answer == Action::Nothing {
                "nothing"
            } else {
                "acted"
            };
            let _ = writeln!(RunLog, "bluetooth: its {p}: the shell {acted}");
        }
        match answer {
            Action::BackToLoader => out.back = true,
            a @ (Action::OpenProgram(_)
            | Action::Changed(_)
            | Action::Game(_)
            | Action::OldGame(_)
            | Action::Recorder(_)) => out.act = Some(a),
            Action::Redraw => out.redraw = true,
            _ => {}
        }
    };
    for a in core::mem::replace(&mut b.queued_acts, [None; 8])
        .into_iter()
        .flatten()
    {
        on_act(a);
    }
    if let Some(port) = b.port.as_mut() {
        // a controller's SDP record collects in the scratch's last
        // 8 KB, clear of the script and the store at its start
        let at = b.scratch.len().saturating_sub(8192);
        // the shared folder (R677), on the storage the OS runs from
        let mut none = rp_bt::obex::NoFiles;
        let mut shared;
        let files: &mut dyn rp_bt::obex::Files = match b
            .share_work
            .as_deref_mut()
            .filter(|_| rp_bt_x51v::service::FILES)
        {
            Some(work) => {
                shared = crate::btshare::Shared {
                    dev: card.as_mut().map(|(c, s)| (c, *s)),
                    work,
                };
                &mut shared
            }
            None => &mut none,
        };
        // Everything the radio has said since the last pass, not one packet
        // of it (K1): a sent piece's buffer comes back in an answer, so one
        // answer a pass held a headset's music to the screen's pace, 60
        // buffers a second at best and 20 in a slow drag, where it needs
        // 77 to 118. Bounded, with room kept for what they tell.
        for _ in 0..PACKETS_A_PASS {
            let more = b.svc.poll(
                port,
                &mut b.scratch[at..],
                files,
                ms,
                &mut on_act,
                &mut |e| {
                    if let Some(s) = evs.get_mut(k) {
                        *s = Some(e);
                        k += 1;
                    }
                },
            );
            if !more || k >= 3 {
                break;
            }
        }
    }
    if SOUND_TEST_HS && let Some(a) = hs_test_ask(b, &evs, ms) {
        bt_ask(b, a, shell, gpio, cpld.as_deref_mut(), card, ms);
    }
    if bt_events(b, &evs, shell, ms) {
        out.act = Some(Action::OpenProgram(rp_shell::WIRELESS_PROGRAM));
    }
    // the generator's samples come by the timer's own interrupt, 2 s in
    // all; the loop hashes what came since its last pass (C113, R888,
    // R1099)
    if let Some(s) = b.seeding.as_mut()
        && s.run()
        && let Some(s) = b.seeding.take()
    {
        b.rng = s.finish(&mut RunLog);
        let _ = writeln!(
            RunLog,
            "bluetooth: the generator {} beside the search",
            if b.rng.is_some() {
                "seeded"
            } else {
                "refused: no pairing"
            }
        );
    }
    bt_tell(b, shell);
    // the headset that didn't answer, called again when its time comes (a
    // search under way first: the call would end it)
    if let Some((slot, at, gap)) = b.recall
        && b.port.is_some()
        && !b.svc.searching()
        && b.deferred.is_none()
        && ms.wrapping_sub(at) < u32::MAX / 2
        && b.svc
            .sink()
            .is_none_or(|s| s.stage() == rp_bt_x51v::sink::Stage::Over)
    {
        b.recall = Some((slot, ms.wrapping_add(gap), (gap * 2).min(RECALL_MOST_MS)));
        let _ = writeln!(
            RunLog,
            "bluetooth: the headset called again at {ms} ms, next in {} s",
            gap / 1000
        );
        b.deferred = Some(rp_app::radio::Ask::Connect(0x80 + slot));
    }
    if b.deferred.is_none()
        && let Some(on) = draws::bluetooth(b.port.is_some())
    {
        b.deferred = Some(rp_app::radio::Ask::Power(on));
    }
    // the ask kept from the last pass, its answer on the screen now
    if let Some(a) = b.deferred
        && bt_risen(b, a, gpio, cpld.as_deref_mut(), card)
    {
        b.deferred = None;
        bt_ask(b, a, shell, gpio, cpld.as_deref_mut(), card, ms);
    }
    while let Some(a) = shell.take_radio_ask() {
        use rp_app::radio::Ask;
        if let Some(on) = btswitch::left_at(a) {
            BT_LEFT.with(|l| *l = Some(on));
        }
        // one that powers the radio up waits a pass: the frame that
        // shows it turning on goes first
        if b.port.is_none() && needs_radio(a) {
            b.deferred = Some(a);
            out.redraw = true;
            continue;
        }
        // (switched off again before it was up)
        if matches!(a, Ask::Power(false)) {
            b.deferred = None;
        }
        bt_ask(b, a, shell, gpio, cpld.as_deref_mut(), card, ms);
    }
    // a file offered, said again until answered (after the asks: an
    // answer just given is never followed by the question)
    if let Some(n) = b.file_note {
        shell.radio_note(n);
    }
    // a headset's learned level changed (M6c: at a pause, the
    // session's end or the game's return, never while music plays):
    // the bonds kept
    if b.svc.take_levels_changed() {
        let (level, run) = b.svc.learned_level().unwrap_or((0, 0));
        let _ = writeln!(
            RunLog,
            "bluetooth: the headset's learned level kept: bitpool {level} (run {}), played at {}",
            run as i8,
            b.svc.level_at()
        );
        bt_save(b, card);
    }
    out
}

/// When the generator's seeding begins by itself (R1099): the start's own
/// reads and first frames are over.
const SEED_AT_MS: u64 = 6_000;

/// Wi-Fi once round the loop (R681): the Wireless app's asks (taken
/// here when Bluetooth isn't there to read the queue), then the
/// service's pass; whether the open program was told something. Out
/// of main's frame, as `bt_pass`.
#[inline(never)]
#[optimize(size)]
pub(super) fn wifi_pass(
    w: &mut crate::oswifi::Wifi,
    mut bt: Option<&mut Bt>,
    shell: &mut Shell,
    gpio: &RefCell<Gpio<rp_hal_pxa27x::Mmio>>,
    cpld: Option<&mut rp_bt_x51v::BoardCpld>,
    card: &mut Option<(Card, u32)>,
    now_ms: u64,
) -> bool {
    use rp_app::radio::Ask;
    if bt.is_none() {
        while let Some(a) = shell.take_radio_ask() {
            if crate::oswifi::is_wifi(a) {
                crate::oswifi::remember(a);
                crate::oswifi::queue(a);
            }
        }
    }
    // the switch: kept on the card when the user moves it, read back once
    // after start (on: Wi-Fi up, the saved network joined by itself); both
    // when nothing moves (R884: the write, in the switch's own pass as it
    // slid, held the screen 131-211 ms, today-0179) (and not while another
    // card is in the slot: it waits for ours)
    let still = super::draw::at_rest(shell) && !super::visiting();
    if let Some(on) = still.then(crate::oswifi::take_wanted).flatten() {
        let ok =
            rp_bt::bonds::Keep::write(&mut OsFiles(card), crate::oswifi::ON_PATH, &[u8::from(on)]);
        let _ = writeln!(
            RunLog,
            "wi-fi: switched {} by the owner, kept {ok}",
            if on { "on" } else { "off" }
        );
    } else if still && !draws::ON && crate::oswifi::restore_due(now_ms) {
        let mut b = [0u8; 2];
        let kept = rp_bt::bonds::Keep::read(&mut OsFiles(card), crate::oswifi::ON_PATH, &mut b);
        if kept == Some(1) && b[0] == 1 && !crate::oswifi::is_on() {
            let _ = writeln!(RunLog, "wi-fi: on at start, as the owner left it");
            crate::oswifi::queue(Ask::WifiPower(true));
        }
    }
    if let Some(on) = still.then(|| BT_LEFT.with(Option::take)).flatten() {
        let ok = rp_bt::bonds::Keep::write(&mut OsFiles(card), btswitch::PATH, &[u8::from(on)]);
        let _ = writeln!(
            RunLog,
            "bluetooth: switched {} by the owner, kept {ok}",
            if on { "on" } else { "off" }
        );
    }
    if crate::osradio::check_wants_wifi(now_ms) {
        crate::oswifi::queue(Ask::WifiPower(true));
    }
    let mut told = false;
    if let Some(c) = cpld {
        while let Some(a) = crate::oswifi::take() {
            // the battery holding the radio off refuses a switch-on, and
            // says why
            if !crate::oswifi::low_allows(a) {
                let _ = writeln!(RunLog, "wi-fi: {a:?} refused: the battery is low");
                shell.radio_note(rp_app::radio::Note::WifiRefused(
                    rp_app::radio::WifiWhy::LowBattery,
                ));
                shell.radio_note(rp_app::radio::Note::Radios {
                    wifi: w.on_or_coming(),
                    bt: bt.as_ref().is_some_and(|b| b.port.is_some()),
                });
                told = true;
                continue;
            }
            // fresh bytes for our address: the generator's when it is
            // seeded, else the clock's (the address is private either
            // way: locally administered, new each power-up)
            let mut fresh = [0u8; 32];
            match bt.as_deref_mut().and_then(|b| b.rng.as_mut()) {
                Some(g) => g.fill(&mut fresh),
                None => {
                    for (i, f) in fresh.iter_mut().enumerate() {
                        *f = (rt::ticks() >> (i % 4 * 8)) as u8 ^ i as u8;
                        rt::delay_us(1);
                    }
                }
            }
            // a join needs the generator: its seeding started now,
            // in slices beside the scan (C113)
            if a == Ask::WifiPower(true)
                && let Some(b) = bt.as_deref_mut()
                && b.rng.is_none()
                && b.seeding.is_none()
            {
                b.seeding = rp_wifi_x51v::Seeding::start(&mut RunLog);
            }
            let mut files = OsFiles(card);
            w.ask(
                a,
                &mut gpio.borrow_mut(),
                c,
                &mut files,
                fresh,
                now_ms,
                &mut |n| {
                    shell.radio_note(n);
                },
            );
            told = true;
        }
        // R879: the power-up's steps due this pass; the radios' state told
        // after an ask or the power-up's end
        let mut files = OsFiles(card);
        if w.power_pass(&mut gpio.borrow_mut(), c, &mut files, now_ms) || told {
            crate::oswifi::set_on(w.on_or_coming());
            shell.radio_note(rp_app::radio::Note::Radios {
                wifi: w.on_or_coming(),
                bt: bt.as_ref().is_some_and(|b| b.port.is_some()),
            });
            told = true;
        }
    }
    // R1046 (today-0263: docked, Wi-Fi off, the radio never moved): the
    // station's connection needs the generator (ports, sequence, TLS) over
    // the dock as over the air, and it was seeded only when Wi-Fi switched
    // on: seeded as soon as a station or a list is wanted R1099 (kit 15,
    // today-0275: I-Radio Jakarta "Connecting" till the user turned the
    // dial away, the station's answer 0.2 s from the PC; it waited for the
    // generator, 4.4 s of work begun only once wanted): begun in the quiet
    // after the start, so it is ready before a station, a join or a
    // pairing asks
    if (crate::osradio::active() || still && now_ms >= SEED_AT_MS)
        && let Some(b) = bt.as_deref_mut()
        && b.rng.is_none()
        && b.seeding.is_none()
    {
        let _ = writeln!(
            RunLog,
            "radio: the generator's seeding began at {now_ms} ms (R1046, R1099)"
        );
        b.seeding = rp_wifi_x51v::Seeding::start(&mut RunLog);
    }
    let mut files = OsFiles(card);
    let mut g = bt.and_then(|b| b.rng.as_mut());
    // the join waits for the generator (seeded beside the scan)
    let ready = g.is_some();
    let mut d = || {
        let mut r = [0u8; 32];
        if let Some(g) = g.as_mut() {
            g.fill(&mut r);
        }
        r
    };
    let draw: Option<&mut dyn FnMut() -> [u8; 32]> = if ready { Some(&mut d) } else { None };
    w.pass(now_ms, &mut files, draw, &mut |n| {
        told = true;
        shell.radio_note(n);
    });
    told
}

/// A bond's kind as the app names it.
#[inline(never)]
pub(super) fn radio_kind(k: Option<rp_bt::bonds::Kind>) -> rp_app::radio::Kind {
    use rp_app::radio::Kind as R;
    use rp_bt::bonds::Kind as B;
    match k {
        Some(B::Keyboard) => R::Keyboard,
        Some(B::Mouse) => R::Mouse,
        Some(B::Controller) => R::Controller,
        Some(B::Audio) => R::Headset,
        // a phone or PC: no use on the built-in radio (ADR-0033 P3)
        Some(B::Peer) | None => R::Other,
    }
}

/// A program opened: told the radios' state and the devices paired
/// (numbered past the search's); closed: a search or a pairing
/// stopped.
#[inline(never)]
#[optimize(size)]
pub(super) fn bt_tell(b: &mut Bt, shell: &mut Shell) {
    use rp_app::radio::Note;
    // (the map over Today shows the paired devices too, R843)
    let open = shell.program_open() || shell.radio_map_open();
    if open == b.told {
        return;
    }
    b.told = open;
    if !open {
        let mut log = RunLog;
        if let Some(port) = b.port.as_mut()
            && (b.svc.searching() || b.svc.pairing())
        {
            b.svc.stop(&mut log, port);
        }
        return;
    }
    shell.radio_note(Note::Radios {
        wifi: crate::oswifi::is_on(),
        bt: b.port.is_some(),
    });
    // the network joined, as Wireless and Home's pages show it (told
    // only as it happens otherwise)
    if let rp_app::radio::WifiNow::Joined { name, len, addr } = shell.radios().wifi {
        shell.radio_note(Note::WifiJoined { name, len, addr });
    }
    bt_bonds_note(b, shell);
}

/// Both radios as Today's Wireless card shows them (R665): Wi-Fi's
/// network joined, Bluetooth's device connected by its bonded name.
/// Today's Wireless card's radios as they are now (R665), and on a
/// change R738's line: the radios' states beside the board's power
/// bits, so the photo of the status light names each colour's cause.
/// True when the shell's keys need drawing. Its own frame (never
/// inlined): two radio states and the line's nine values had put 256
/// B on the OS's deepest stack path (CI's stack rule).
#[inline(never)]
#[optimize(size)]
pub(super) fn radios_pass(
    shell: &mut Shell,
    w: Option<&crate::oswifi::Wifi>,
    b: Option<&Bt>,
    cpld: Option<&mut rp_bt_x51v::BoardCpld>,
    light: &mut u8,
    now_ms: u64,
) -> bool {
    let radios = radios_now(w, b);
    draws::radios_are(radios.wifi, radios.bt);
    let was = shell.radios();
    let redraw = shell.set_radios(radios);
    shell.set_radio_pc(crate::osradio::pc_name());
    let mut cpld = cpld;
    // The radio light (R738, read from Dell's kernel, `nk` 0x8c2548c4
    // and its table; cpld.md): CPLD 0x10's bits 0x10-0x80 its pattern,
    // 0x4000 its latch, the state Bluetooth (1) and Wi-Fi (2). Windows
    // Mobile hands over with it latched (os-0025's log: 0x10 5050,
    // pattern 2) and nothing of ours set it again, so it flashed with
    // both radios off. Ours sets it from the radios as Dell's does, at
    // the start and at every change; both off clears it.
    let state = u8::from(!matches!(radios.bt, rp_app::radio::BtNow::Off))
        | u8::from(!matches!(radios.wifi, rp_app::radio::WifiNow::Off)) << 1;
    if state != *light
        && let Some(c) = cpld.as_deref_mut()
    {
        // Bluetooth alone 0x50, Wi-Fi alone 0x70, both 0x60 (R762: the
        // user on kit os-0028, 2026-12-13: the first reading of Dell's
        // table had the two single-radio patterns the other way round).
        const PATTERN: [u16; 4] = [0x0000, 0x0050, 0x0070, 0x0060];
        let before = c.shadow(0x10);
        if state == 0 {
            c.clear(0x10, 0x4000);
        }
        // the pattern's bits, as Dell's kernel writes them: each one
        // cleared or set, then the latch
        let p = PATTERN[usize::from(state)];
        c.clear(0x10, 0x00F0 & !p);
        c.set(0x10, p);
        if state != 0 {
            c.set(0x10, 0x4000);
        }
        *light = state;
        let _ = writeln!(
            RunLog,
            "radios: the radio light set for state {state} (0x10 {before:04X} -> {:04X}) at {now_ms} ms",
            c.shadow(0x10)
        );
    }
    let cpld = cpld.as_deref();
    if radios != was
        && let Some(c) = cpld
    {
        super::power::radios_are(
            !matches!(radios.wifi, rp_app::radio::WifiNow::Off),
            !matches!(radios.bt, rp_app::radio::BtNow::Off),
        );
        let _ = writeln!(
            RunLog,
            "radios: wifi {} bt {} at {now_ms} ms; CPLD 0x02 {:04X} 0x10 {:04X} 0x16 {:04X} 0x18 {:04X} 0x1A {:04X} 0x1C {:04X}",
            !matches!(radios.wifi, rp_app::radio::WifiNow::Off),
            !matches!(radios.bt, rp_app::radio::BtNow::Off),
            c.shadow(0x02),
            c.shadow(0x10),
            c.shadow(0x16),
            c.shadow(0x18),
            c.shadow(0x1A),
            c.shadow(0x1C)
        );
        // (the pass that saw the press to the one that saw the radio's power)
        if let Some(at) = shell.wireless_done() {
            let _ = rp_logln!(
                RunLog,
                "radios: BENCH wireless_button {} ms from the button's press to wifi {} bt {}",
                now_ms.wrapping_sub(u64::from(at)) as u32,
                !matches!(radios.wifi, rp_app::radio::WifiNow::Off),
                !matches!(radios.bt, rp_app::radio::BtNow::Off)
            );
        }
    }
    redraw
}

#[inline(never)]
pub(super) fn radios_now(w: Option<&crate::oswifi::Wifi>, b: Option<&Bt>) -> rp_app::radio::Now {
    use rp_app::radio::{BtNow, Now, WifiNow};
    let bt = match b {
        // every connected device, the headset's name first (it has the
        // sound), then a controller's (2026-12-22: the card named the
        // A50 alone with the controller on)
        Some(b) if b.port.is_some() => {
            let head = b.svc.sink().map(|s| s.addr).filter(|a| bt_linked(b, a));
            let pad = b.svc.connected().map(|c| c.0).filter(|a| Some(*a) != head);
            let (mut name, mut n) = ([0u8; 32], 0usize);
            for addr in [head, pad].into_iter().flatten() {
                let Some(k) = b.svc.host.bonds.iter().find(|k| k.addr == addr) else {
                    continue;
                };
                if n > 0 && n + 2 < name.len() {
                    name[n..n + 2].copy_from_slice(b", ");
                    n += 2;
                }
                // R1034 (today-0244: the card said "A50," with the
                // controller on): a bond kept with no name says its kind
                let nm = match k.name() {
                    [] if Some(addr) == head => &b"Headset"[..],
                    [] => b"Controller",
                    nm => nm,
                };
                let m = nm.len().min(name.len() - n);
                name[n..n + m].copy_from_slice(&nm[..m]);
                n += m;
            }
            match (head, pad) {
                (None, None) => BtNow::On,
                _ => BtNow::Connected { name, len: n as u8 },
            }
        }
        _ => BtNow::Off,
    };
    Now {
        wifi: w.map_or(WifiNow::Off, crate::oswifi::Wifi::now),
        bt,
    }
}

#[inline(never)]
// cold: a Bluetooth control pressed (built for size: the image's budget)
#[cfg_attr(target_os = "none", optimize(size))]
pub(super) fn bt_action(shell: &mut Shell, a: rp_hid::keymap::Action) -> Action {
    use rp_hid::keymap::Action as K;
    use rp_shell::hwkeys::Typed;
    let t = match a {
        K::Up => Typed::Arrow(Key::Up),
        K::Down => Typed::Arrow(Key::Down),
        K::Left => Typed::Arrow(Key::Left),
        K::Right => Typed::Arrow(Key::Right),
        K::Enter => Typed::Enter,
        K::Back => Typed::Back,
        K::Start => Typed::Start,
        K::SwitchApps => Typed::SwitchApps,
        K::Char(c) => Typed::Char(c),
        K::Delete => Typed::Delete,
        K::Tab => Typed::Tab,
        K::Copy => Typed::Copy,
        K::Cut => Typed::Cut,
        K::Paste => Typed::Paste,
        K::Undo => Typed::Undo,
        K::Pointer {
            dx,
            dy,
            wheel,
            buttons,
        } => return shell.pointed(dx, dy, wheel, buttons),
        // the media keys reach the audio service once it plays
        // music (R667 note: nothing plays yet but chimes)
        K::Media(_) => return Action::Nothing,
    };
    shell.typed(t)
}

/// The mouse's pointer on the hardware cursor plane (ADR-0033 P4-A):
/// shown, moved and faded by register writes alone, its picture put
/// in the chip's memory the first time.
#[inline(never)]
pub(super) fn bt_pointer<R: rp_hal_api::RegisterBus, M: LocalMem>(
    b: &mut Bt,
    at: Option<(u16, u16, u8)>,
    regs: &mut R,
    mem: &mut M,
    epoch: u32,
) {
    pointer_plane(&mut b.arrow, &mut b.shown, at, regs, mem, epoch);
}

/// [`bt_pointer`] for any mouse: `arrow` and `shown` are its owner's
/// ([`Bt::arrow`], [`Bt::shown`]; the USB host's, ADR-0033 R4).
#[inline]
pub(super) fn pointer_plane<R: rp_hal_api::RegisterBus, M: LocalMem>(
    arrow: &mut Option<u32>,
    shown: &mut bool,
    at: Option<(u16, u16, u8)>,
    regs: &mut R,
    mem: &mut M,
    epoch: u32,
) {
    use rp_drv_mbx_display::layers::{CursorPic, cursor_hide, cursor_move, cursor_show};
    let pic = CursorPic {
        at: rp_vram_map::CURSOR.at,
        side: rp_shell::pointer::SIDE as u16,
    };
    match at {
        Some((x, y, alpha)) => {
            if *arrow != Some(epoch) {
                // after a game the cursor plane is set up again too
                *shown &= arrow.is_none();
                // a row (16 words) at a time: no 2 KB array on the stack
                for (r, row) in rp_shell::pointer::PICTURE
                    .chunks_exact(rp_shell::pointer::SIDE)
                    .enumerate()
                {
                    let mut words = [0u32; rp_shell::pointer::SIDE / 2];
                    for (w, p) in words.iter_mut().zip(row.chunks_exact(2)) {
                        *w = u32::from(p[0]) | u32::from(p[1]) << 16;
                    }
                    mem.store(pic.at as usize + r * rp_shell::pointer::SIDE * 2, &words);
                }
                *arrow = Some(epoch);
            }
            if *shown {
                cursor_move(regs, x, y, alpha);
            } else {
                let before = rp_drv_mbx_display::layers::slots(regs);
                let under = cursor_show(regs, pic, x, y, alpha);
                *shown = true;
                // R952: the planes' slots as the pointer appears (GSCADR,
                // VSCADR, HCSIZE before, then after), and DINTRS's underrun
                // bits as the plane went on (6 the cursor's: the flash)
                let _ = writeln!(
                    RunLog,
                    "pointer: shown, slots {:08x?} then {:08x?}, underrun {under:#x}",
                    before,
                    rp_drv_mbx_display::layers::slots(regs)
                );
            }
        }
        None if *shown => {
            cursor_hide(regs);
            *shown = false;
        }
        None => {}
    }
}

/// A bonded Bluetooth keyboard, mouse or controller (ADR-0033, R667): at
/// most one packet a pass, its actions as a button's; the Wireless app's
/// asks and the radio's answers.
#[inline(never)]
#[allow(clippy::too_many_arguments)]
pub(super) fn bt_input_pass(
    audio: &mut Option<rp_audio_x51v::Service<'_>>,
    spare_cpld: &mut Option<rp_audio_x51v::BoardCpld>,
    shell: &mut Shell,
    gpio: &rp_audio_x51v::SharedGpio,
    card: &mut Option<(crate::image::Card, u32)>,
    now_ms: u64,
    radio_us: &mut (u32, u32, u32, u32),
    input_ms: &mut u64,
    back: &mut bool,
    key_act: &mut Action,
    key_redraw: &mut bool,
    gfx: &mut rp_graphics::Graphics<'static, rp_hal_pxa27x::Mmio, Vram>,
    trail: &mut rp_today::trail::Trail,
) {
    // A bonded Bluetooth keyboard, mouse or controller (ADR-0033,
    // R667): at most one packet a pass, its actions as a button's;
    // the Wireless app's asks and the radio's answers. Out of
    // main's frame (`bt_pass`): in it, R667 grew main by 1.8 KB and
    // the OS's deepest path past the stack rule.
    // (R779 M1b-3: Bluetooth's lock held only around its work)
    sound::bt(|bt| {
        if let Some(b) = bt {
            let c = cpld_of(audio, spare_cpld);
            let t0 = rt::ticks();
            let screen = shell.screen().name();
            let got = bt_pass(b, shell, gpio, c, card, now_ms as u32);
            // (File Explorer's door has its key as soon as there are random
            // numbers, once a start: ADR-0045 rule 3)
            if let Some(rng) = b.rng.as_mut()
                && files::keyless()
            {
                let mut key = [0; 32];
                rng.fill(&mut key);
                files::give_key(key, now_ms as u32);
                shell.cards_moved();
            }
            let us = rt::ticks().wrapping_sub(t0) / 13 * 4;
            radio_us.0 = radio_us.0.saturating_add(us);
            radio_us.2 = radio_us.2.max(us);
            if got.input {
                *input_ms = now_ms;
            }
            for k in got.pressed.into_iter().flatten() {
                let what = rp_today::trail::What::Bluetooth(k);
                trail.push(now_ms as u32, what, screen);
            }
            *back |= got.back;
            if let Some(a) = got.act {
                *key_act = a;
            }
            *key_redraw |= got.redraw;
            if b.port.is_some() {
                let at = shell.pointer();
                let epoch = gfx.memory_epoch();
                let (engine, mem) = gfx.two_d().parts();
                bt_pointer(b, at, &mut engine.regs, mem, epoch);
            }
        }
    });
}

/// The board's CPLD: the audio service's, or the spare one when it didn't
/// take it (one copy of the choice for every pass that powers a part).
#[inline(never)]
#[cfg_attr(target_os = "none", optimize(size))]
pub(super) fn cpld_of<'a>(
    audio: &'a mut Option<rp_audio_x51v::Service<'_>>,
    spare_cpld: &'a mut Option<rp_audio_x51v::BoardCpld>,
) -> Option<&'a mut rp_audio_x51v::BoardCpld> {
    match audio.as_mut() {
        Some(a) => a.board_mut().cpld.as_mut(),
        None => spare_cpld.as_mut(),
    }
}

/// Wi-Fi (R681): its asks, the scan's channel, the session; and the two
/// radios on one band (R673), each told of the other once per change.
#[inline(never)]
#[allow(clippy::too_many_arguments)]
pub(super) fn wifi_loop_pass(
    wifi: &mut Option<&mut crate::oswifi::Wifi>,
    audio: &mut Option<rp_audio_x51v::Service<'_>>,
    spare_cpld: &mut Option<rp_audio_x51v::BoardCpld>,
    shell: &mut Shell,
    gpio: &rp_audio_x51v::SharedGpio,
    card: &mut Option<(crate::image::Card, u32)>,
    now_ms: u64,
    key_redraw: &mut bool,
    radio_us: &mut (u32, u32, u32, u32),
) {
    // Wi-Fi (R681): its asks, the scan's channel, the session.
    if let Some(w) = wifi.as_mut() {
        let c = cpld_of(audio, spare_cpld);
        let t0 = rt::ticks();
        if sound::bt(|bt| wifi_pass(w, bt, shell, gpio, c, card, now_ms)) {
            *key_redraw = true;
        }
        let us = rt::ticks().wrapping_sub(t0) / 13 * 4;
        radio_us.1 = radio_us.1.saturating_add(us);
        radio_us.3 = radio_us.3.max(us);
    }
    // the two radios on one band (R673): each told of the other,
    // once per change (Bluetooth's commands sent from its poll)
    sound::bt(|mut bt| {
        if let Some(b) = bt.as_deref_mut() {
            let air = wifi.as_deref().and_then(crate::oswifi::Wifi::air);
            b.svc.wifi_air(air);
            b.svc.trial_gemini(coex_trial().1);
            let joining = wifi.as_deref().is_some_and(crate::oswifi::Wifi::joining);
            if let Some(port) = b.port.as_mut() {
                let did = b.svc.give_air(port, joining, now_ms as u32);
                if did != rp_bt::airtime::Do::Nothing {
                    let _ = writeln!(
                        RunLog,
                        "bluetooth: the headset's call {} at {now_ms} ms",
                        if did == rp_bt::airtime::Do::Stop {
                            "waits while Wi-Fi joins"
                        } else {
                            "goes on"
                        }
                    );
                }
            }
            if b.port.is_none() {
                b.air_logged = None;
            } else if b.svc.wifi_told() && b.air_logged != Some(air) {
                b.air_logged = Some(air);
                // None: Wi-Fi off; Some(0): on, no channel; Some(c)
                let _ = writeln!(RunLog, "bluetooth: told Wi-Fi {air:?} at {now_ms} ms");
            }
        }
        if let Some(w) = wifi.as_mut() {
            let (joined, quiet) = w.quiet(now_ms);
            let wants = bt
                .as_deref_mut()
                .is_some_and(|b| b.port.is_some() && b.svc.search_beside(joined, quiet));
            w.hush(wants);
            w.bluetooth(bt.as_deref().is_some_and(|b| b.port.is_some()) && coex_trial().0);
            w.trial_rx(super::hs_music());
        }
        // The headset's sound (M6b): the chime's frames due, sent.
        if let Some(b) = bt.as_deref_mut() {
            hs_pass(b, now_ms as u32);
        }
    });
}

/// The radio's two DMA send buffers, in the RAM pool (R866: 4.3 KB of the
/// image's zeroed RAM before, which took rp-today past Game Mode's line);
/// handed to the port the first time it opens, its sender kept after.
static BT_ROOMS: rt::Global<Option<[&'static mut rp_bt_x51v::Room; 2]>> = rt::Global::new(None);

/// The receiver's two (R748), taken the first time the radio is up.
static BT_RX_ROOMS: rt::Global<Option<[&'static mut rp_bt_x51v::RxRoom; 2]>> =
    rt::Global::new(None);

/// The four buffers made in `bytes` (the pool's, on cache lines):
/// whether they fit.
#[inline(never)]
pub(crate) fn bt_rooms_in(bytes: &'static mut [u8]) -> bool {
    let Some((a, rest)) = rp_hal_mem::uninit_in::<rp_bt_x51v::Room>(bytes) else {
        return false;
    };
    let Some((b, rest)) = rp_hal_mem::uninit_in::<rp_bt_x51v::Room>(rest) else {
        return false;
    };
    let Some((c, rest)) = rp_hal_mem::uninit_in::<rp_bt_x51v::RxRoom>(rest) else {
        return false;
    };
    let Some((d, _)) = rp_hal_mem::uninit_in::<rp_bt_x51v::RxRoom>(rest) else {
        return false;
    };
    let rx = [
        c.write(rp_bt_x51v::RxRoom::new()),
        d.write(rp_bt_x51v::RxRoom::new()),
    ];
    BT_RX_ROOMS.with(|r| *r = Some(rx));
    let rooms = [
        a.write(rp_bt_x51v::Room::new()),
        b.write(rp_bt_x51v::Room::new()),
    ];
    BT_ROOMS.with(|r| *r = Some(rooms));
    true
}
