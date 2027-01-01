//! Both cards on the PC while RetroPane runs in the dock (ADR-0037 rule 2:
//! the loader's responder, `rp-usb-mtp`, here unchanged).
//!
//! Iterate: Windows Mobile gave the PC no card at all without ActiveSync;
//! a phone's drive mode took the card away from the phone. Here the PC asks
//! for each file and the loop, the cards' one owner, answers between its
//! own reads and writes: there is never a second writer. The USB stays the
//! plain port it was until the PC's relay says it knows the running OS with
//! its cards from the loader ([`ASK`]): an older relay is left as it is.
//!
//! What the OS writes by its place on the card (its settings, records, run
//! log, kept pictures) and its keys is never shown to the PC ([`own`]): one
//! of those deleted would let the OS write over the PC's next file.

#[allow(clippy::wildcard_imports)]
use super::*;
use rp_drv_pxa_udc::{Bulk, Layout as UsbLayout, Udc};
use rp_hal_api::DmaEngine;
use rp_hal_x51v::carve::{carve, carve_with};
use rp_usb_mtp::fat::{Cards, FatDevice, FatState};
use rp_usb_mtp::{
    Consent, DMA_ALIGN, Identity, Kind, Level, Mtp, PACKET, Pipe, Slot, StoreError, Text,
};

/// The question an older relay refuses and a newer one answers.
pub(super) const ASK: &[u8] = b"RPNET CARDS\n";

/// Objects one session can name. The SD card held 4,654 in all
/// (2026-10-17) and the PC names what it lists, folder by folder; a full
/// table is answered as busy, never a crash.
const HANDLES: usize = 8_192;
/// The responder's staging buffer and the card reads' scratch: the loader's
/// measured size (R463: 810-820 KB/s read, 598-983 written).
const STAGING: usize = 64 * 1024;
/// Folders deep a whole folder's delete or copy goes.
const DEEP: usize = 32;

/// The tables' memory, whole pages lent to the kernel until the PC first
/// gets the cards.
pub(super) const WORDS: usize = (HANDLES * (core::mem::size_of::<Slot>() + 8)
    + 2 * (STAGING + DMA_ALIGN)
    + DEEP * core::mem::size_of::<Level>()
    + 12 * 1024)
    .div_ceil(4096)
    * 1024;

/// The PC silent this long with the cards offered (no answer from the
/// relay, nothing asked of the cards): the plain port again.
const SILENT_MS: u64 = 20_000;
/// The longest one pass serves the PC while nothing moves (us)...
const TURN_US: u32 = 6_000;
/// ...and while something does, one step this often (ms): Windows waits,
/// the picture doesn't.
const MOVING_MS: u64 = 250;
/// After the PC's last change this long, the apps hear of it (ms).
const SETTLED_MS: u64 = 1_500;

/// What the responder keeps between passes.
struct Tables {
    mtp: Mtp<'static>,
    state: &'static mut FatState,
    scratch: &'static mut [u8],
    name: Text,
}

/// Where the sharing is.
pub(super) struct Share {
    lent: Option<rp_kernel_os::PoolLoan>,
    tables: Option<&'static mut Tables>,
    dma: Option<rp_hal_pxa27x::dma::Dma>,
    /// The relay's word: not asked yet, asked, or its answer.
    pub(super) word: Word,
    /// When the PC was last heard, and served.
    heard: u64,
    served: u64,
    /// Operations seen, and the objects' bytes received or changes made
    /// since the apps were last told.
    ops: u32,
    changed: Option<u64>,
    /// Which cards the PC was last told are there.
    there: [bool; 2],
    /// Times the PC stayed silent after an offer: at 3, no more offers.
    fails: u8,
    /// Whether the PC was heard since the last offer.
    met: bool,
}

/// The relay's answer to [`ASK`].
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Word {
    Unasked,
    Asked,
    Yes,
    No,
}

static SHARE: rt::Global<Option<Share>> = rt::Global::new(None);

/// The tables' memory, lent to the kernel at once.
pub(super) fn give(words: &'static mut [u32]) {
    let lent = rp_kernel_os::pool_loan(words).ok();
    SHARE.with(|s| {
        *s = Some(Share {
            lent,
            tables: None,
            dma: None,
            word: Word::Unasked,
            heard: 0,
            served: 0,
            ops: 0,
            changed: None,
            there: [false; 2],
            fails: 0,
            met: false,
        });
    });
}

/// Whether to ask the relay for its word now (once a relay heard).
pub(super) fn ask() -> bool {
    SHARE.with(|s| {
        s.as_mut().is_some_and(|s| {
            let ask = s.word == Word::Unasked;
            if ask {
                s.word = Word::Asked;
            }
            ask
        })
    })
}

/// The relay's answer to [`ASK`].
pub(super) fn answered(yes: bool) {
    SHARE.with(|s| {
        if let Some(s) = s
            && s.word == Word::Asked
        {
            s.word = if yes { Word::Yes } else { Word::No };
            let _ = rp_logln!(
                RunLog,
                "pc cards: the relay {}",
                if yes {
                    "knows them"
                } else {
                    "does not know them: the plain port stays"
                }
            );
        }
    });
}

impl Tables {
    fn new(pool: &'static mut [u32]) -> Option<&'static mut Self> {
        let (slots, pool) = carve(pool, HANDLES, Slot::default())?;
        let (index, pool) = carve(pool, 2 * HANDLES, 0u32)?;
        let (walk, pool) = carve::<Level>(pool, DEEP, (0, 0, 0, false))?;
        // (on whole cache lines: DMA moves those)
        let (staging, pool) = carve(pool, STAGING + DMA_ALIGN, 0u8)?;
        let skip = staging.as_ptr().align_offset(DMA_ALIGN);
        let staging = staging.get_mut(skip..skip + STAGING)?;
        let (scratch, pool) = carve(pool, STAGING + DMA_ALIGN, 0u8)?;
        let skip = scratch.as_ptr().align_offset(DMA_ALIGN);
        let scratch = scratch.get_mut(skip..skip + STAGING)?;
        let (state, pool) = carve(pool, 1, FatState::new())?;
        let id = Identity {
            manufacturer: "Dell",
            model: rp_hal_x51v::MODEL,
            version: env!("CARGO_PKG_VERSION"),
            serial: *b"52504F53000000000000000000000001",
        };
        let state = state.first_mut()?;
        let (t, _) = carve_with(pool, || Self {
            mtp: Mtp::new(id, staging, slots, index, walk),
            state,
            scratch,
            name: Text::from_text(rp_hal_x51v::MODEL).unwrap_or_default(),
        })?;
        Some(t)
    }
}

/// Whether `name` in a card's first folder is the OS's own.
fn own(name: &[u16]) -> bool {
    let is = |s: &str| {
        name.len() == s.len()
            && name
                .iter()
                .zip(s.bytes())
                .all(|(&u, b)| u < 0x80 && (u as u8).eq_ignore_ascii_case(&b))
    };
    // (its folders, and what the loader starts)
    // (and every program, icon pack and game read by its place: `*.PAK`)
    let ends = |s: &str| {
        name.len() > s.len() && {
            let (_, z) = name.split_at(name.len() - s.len());
            z.iter()
                .zip(s.bytes())
                .all(|(&u, b)| u < 0x80 && (u as u8).eq_ignore_ascii_case(&b))
        }
    };
    [
        "RetroPane",
        "RPSYS",
        "RPPIM",
        "RPMAPS",
        "RPSTREET",
        "rplog",
        "RPNAME.TXT",
        "retropane.bin",
        "haret.exe",
        "startup.txt",
        "default.txt",
        "device.ico",
    ]
    .iter()
    .any(|s| is(s))
        || ends(".PAK")
}

/// The cards lent to the responder for one turn.
struct Lent<'a> {
    cards: [Option<&'a mut (Card, u32)>; 2],
    /// Nothing may be written: a recording runs, or the card is locked.
    held: [bool; 2],
    name: &'a mut Text,
}

impl Cards for Lent<'_> {
    type Disk<'b>
        = &'b mut Card
    where
        Self: 'b;

    fn stores(&self) -> u8 {
        2
    }
    fn disk(&mut self, s: u8) -> Option<(&mut Card, u32)> {
        let c = self.cards.get_mut(usize::from(s))?.as_deref_mut()?;
        Some((&mut c.0, c.1))
    }
    fn kind(&self, _s: u8) -> Kind {
        Kind::Removable
    }
    fn writable(&self, s: u8) -> bool {
        self.held.get(usize::from(s)).is_some_and(|h| !h)
    }
    fn protected(&self, _s: u8, _sector: u32, _offset: usize) -> bool {
        // (what must be kept is not listed at all: `hides`)
        false
    }
    fn hides(&self, _s: u8, dir: u64, name: &[u16]) -> bool {
        dir == rp_usb_mtp::ROOT && own(name)
    }
    fn boots_from(&mut self, _s: u8) -> bool {
        // (no card is ever formatted from the PC while the OS uses it)
        true
    }
    fn description(&self, s: u8) -> &'static str {
        if s == 0 { "SD Card" } else { "CF Card" }
    }
    fn format_consent(&mut self, _s: u8, _start: bool) -> Consent {
        Consent::No
    }
    fn format(&mut self, _s: u8) -> Result<(), StoreError> {
        Err(StoreError::ReadOnly)
    }
    fn friendly_name(&self) -> Text {
        *self.name
    }
    fn set_friendly_name(&mut self, name: &Text) {
        *self.name = *name;
    }
    fn now_ms(&self) -> u32 {
        rt::uptime_ms()
    }
}

/// The controller's MTP endpoints, whole runs of packets by its DMA channel.
struct UsbPipe<'a>(&'a mut Udc<Mmio>, Option<&'a mut rp_hal_pxa27x::dma::Dma>);

const _: () =
    assert!(STAGING / 2 <= rp_hal_pxa27x::dma_map::max_bytes(rp_hal_pxa27x::dma_map::UDC));

impl UsbPipe<'_> {
    fn off(&mut self) {
        self.0.set_dma(Bulk::StorageIn, false);
        self.0.set_dma(Bulk::StorageOut, false);
    }
}

impl Pipe for UsbPipe<'_> {
    fn read_packet(&mut self, buf: &mut [u8; PACKET]) -> Option<usize> {
        self.0.msc_read(buf)
    }
    fn can_write(&mut self) -> bool {
        self.0.msc_can_write()
    }
    fn write_packet(&mut self, data: &[u8]) {
        self.0.msc_write(data);
    }
    fn event_can_write(&mut self) -> bool {
        self.0.mtp_event_can_write()
    }
    fn event_write(&mut self, data: &[u8]) {
        self.0.mtp_event_write(data);
    }
    fn stall(&mut self) {
        self.0.mtp_stall();
    }
    fn flush(&mut self) {
        self.0.mtp_flush();
    }
    fn service(&mut self) {
        self.0.poll();
    }
    fn send_dma(&mut self, data: &[u8]) -> bool {
        let up = self.0.configured();
        let Some(d) = self.1.as_deref_mut().filter(|_| up) else {
            return false;
        };
        let ok = d.arm_to_device(Udc::<Mmio>::dma_port(Bulk::StorageIn), data);
        if ok {
            self.0.set_dma(Bulk::StorageIn, true);
        }
        ok
    }
    fn receive_dma(&mut self, buf: &mut [u8]) -> bool {
        let up = self.0.configured();
        let Some(d) = self.1.as_deref_mut().filter(|_| up) else {
            return false;
        };
        let ok = d.arm_from_device(Udc::<Mmio>::dma_port(Bulk::StorageOut), buf);
        if ok {
            self.0.set_dma(Bulk::StorageOut, true);
        }
        ok
    }
    fn dma_done(&mut self) -> Option<bool> {
        let on = self.0.dma_on(Bulk::StorageIn) || self.0.dma_on(Bulk::StorageOut);
        let d = self.1.as_deref_mut()?;
        // (a bus reset meanwhile took the endpoints back: it can't end)
        let r = if on {
            d.done()?
        } else {
            d.abort();
            false
        };
        if self.0.dma_on(Bulk::StorageIn) {
            self.0.dma_in_end(Bulk::StorageIn, 0);
        }
        self.off();
        Some(r)
    }
    fn dma_abort(&mut self) {
        if let Some(d) = self.1.as_deref_mut() {
            d.abort();
        }
        self.off();
    }
}

/// The port as `layout`, seen by the PC as a fresh plug-in (~155 ms). The
/// USB host is borrowed for it with its clock on: the kit's savings turn that
/// off (`unused`), and the X51v stopped dead here (R1505).
#[inline(never)]
#[optimize(size)]
fn present(udc: &mut Udc<Mmio>, uhc: Option<&mut Mmio>, layout: UsbLayout) -> bool {
    match uhc {
        Some(u) => {
            let off = rt::clock_enables() & 1 << rt::CKEN_UHC == 0;
            rt::with_clock(rt::CKEN_UHC, || udc.unplug(u, &mut rt::delay_us));
            if off {
                let _ = rp_logln!(
                    RunLog,
                    "pc cards: the USB host's clock lent for the plug-in"
                );
            }
        }
        None => udc.disable(),
    }
    udc.set_layout(layout);
    udc.enable().is_ok()
}

/// The cards taken back from the PC: what it was sending dropped, no DMA
/// left running, the plain port again unless the port goes too (`shut`: a
/// game or the loader has the machine next).
#[inline(never)]
#[optimize(size)]
pub(super) fn stop(
    n: &mut Net,
    card: &mut Option<(Card, u32)>,
    cf: &mut Option<(Card, u32)>,
    shut: bool,
) {
    SHARE.with(|s| {
        let Some(s) = s else { return };
        if n.udc.layout() != UsbLayout::Cards {
            return;
        }
        if let Some(t) = s.tables.as_deref_mut() {
            let mut lent = Lent {
                cards: [card.as_mut(), cf.as_mut()],
                held: [false; 2],
                name: &mut t.name,
            };
            let mut dev = FatDevice::new(&mut lent, t.scratch, t.state);
            t.mtp
                .reset(&mut dev, &mut UsbPipe(&mut n.udc, s.dma.as_mut()));
        }
        s.word = Word::Unasked;
        if shut {
            n.udc.disable();
            n.udc.set_layout(UsbLayout::Serial);
        } else {
            present(&mut n.udc, n.uhc.as_mut(), UsbLayout::Serial);
        }
        let _ = rp_logln!(RunLog, "pc cards: taken back from the PC");
    });
}

/// One turn: the cards offered once the relay knows them, served while they
/// are, and taken back when the PC falls silent. `true` while an answer is
/// under way (the loop sleeps short).
#[inline(never)]
#[optimize(size)]
pub(super) fn pass(
    ls: &mut Loop<'static>,
    shell: &mut Shell,
    card: &mut Option<(Card, u32)>,
    now_ms: u64,
) -> bool {
    let rest = super::draw::at_rest(shell);
    let recording = ls.recording.to_card();
    let locked = ls.switches.no_writes();
    let Some(n) = ls.net.as_mut() else {
        return false;
    };
    let relay = n.udc.host_open() && n.heard(now_ms);
    let shared = n.udc.layout() == UsbLayout::Cards;
    let silent = SHARE.with(|s| {
        s.as_mut().is_some_and(|s| {
            if relay || !shared {
                s.heard = now_ms;
            }
            if relay && shared {
                (s.met, s.fails) = (true, 0);
            }
            if !relay && !shared && matches!(s.word, Word::Yes | Word::No) {
                // (another PC, or another relay, next time)
                s.word = Word::Unasked;
            }
            shared && now_ms.wrapping_sub(s.heard) > SILENT_MS
        })
    });
    if silent {
        n.reset();
        SHARE.with(|s| {
            if let Some(s) = s
                && !s.met
            {
                s.fails = s.fails.saturating_add(1);
            }
        });
        stop(n, card, ls.cf, false);
        return false;
    }
    if !shared {
        let offer = relay
            && rest
            && !n.waiting
            && !recording
            && SHARE.with(|s| {
                s.as_ref()
                    .is_some_and(|s| s.word == Word::Yes && s.fails < 3)
            });
        if !offer {
            return false;
        }
        if ls.cf.is_none() {
            *ls.cf = take_cf_card();
        }
        SHARE.with(|s| {
            let Some(s) = s else { return };
            if s.tables.is_none() {
                let words = match s.lent.take().map(rp_kernel_os::pool_reclaim) {
                    Some(Ok(w)) => w,
                    Some(Err(l)) => {
                        // (a page of it is an app's: asked again later)
                        s.lent = Some(l);
                        return;
                    }
                    None => {
                        s.word = Word::No;
                        return;
                    }
                };
                s.tables = Tables::new(words);
                s.dma = rt::take_dma(rp_hal_pxa27x::dma_map::UDC);
            }
            if s.tables.is_none() {
                s.word = Word::No;
                return;
            }
            s.there = [card.is_some(), ls.cf.is_some()];
            (s.heard, s.served, s.changed) = (now_ms, now_ms, None);
            s.met = false;
            let up = present(&mut n.udc, n.uhc.as_mut(), UsbLayout::Cards);
            let _ = rp_logln!(
                RunLog,
                "pc cards: offered to the PC at {now_ms} ms (SD {}, CF {}, DMA {}, USB {})",
                u8::from(s.there[0]),
                u8::from(s.there[1]),
                u8::from(s.dma.is_some()),
                u8::from(up)
            );
            n.reset();
        });
        return false;
    }
    let (busy, tell) = SHARE.with(|s| {
        let Some(s) = s else { return (false, false) };
        let Some(t) = s.tables.as_deref_mut() else {
            return (false, false);
        };
        if !rest && now_ms.wrapping_sub(s.served) < MOVING_MS {
            return (false, false);
        }
        s.served = now_ms;
        let there = [card.is_some(), ls.cf.is_some()];
        for k in 0..2u8 {
            let i = usize::from(k);
            if there[i] != s.there[i] {
                t.state.forget(k);
                t.mtp.store_changed(k, there[i]);
            }
        }
        s.there = there;
        rp_hal_x51v::cardsink::settle_sd();
        let before = t.mtp.stats();
        let mut lent = Lent {
            cards: [card.as_mut(), ls.cf.as_mut()],
            held: [recording || locked, recording],
            name: &mut t.name,
        };
        let mut dev = FatDevice::new(&mut lent, t.scratch, t.state);
        let mut pipe = UsbPipe(&mut n.udc, s.dma.as_mut());
        if let Some(tid) = pipe.0.take_mtp_cancel() {
            t.mtp.cancel(&mut dev, &mut pipe, tid);
        }
        if pipe.0.take_mtp_reset() {
            t.mtp.reset(&mut dev, &mut pipe);
        }
        if pipe.0.take_mtp_cleared() {
            t.mtp.cleared();
        }
        let t0 = rt::ticks();
        loop {
            pipe.0.poll();
            t.mtp.poll(&mut dev, &mut pipe);
            if !rest || !t.mtp.busy() || rt::ticks().wrapping_sub(t0) / 13 * 4 > TURN_US {
                break;
            }
        }
        let mut st = [0u8; 12];
        t.mtp.device_status(&mut st);
        pipe.0.set_mtp_status(u16::from_le_bytes([st[2], st[3]]));
        let mut done = [rp_usb_mtp::Traced::default(); 8];
        let k = t.mtp.take_trace(&mut done);
        let after = t.mtp.stats();
        if after.ops != before.ops || after.bytes_in != before.bytes_in || after.bytes_out != before.bytes_out {
            s.heard = now_ms;
        }
        use rp_usb_mtp::codes::{op, rc};
        if done[..k].iter().any(|d| {
            d.rc == rc::OK
                && matches!(
                    d.op,
                    op::SEND_OBJECT
                        | op::DELETE_OBJECT
                        | op::MOVE_OBJECT
                        | op::COPY_OBJECT
                        | op::SEND_OBJECT_INFO
                        | op::SEND_OBJECT_PROP_LIST
                        | op::SET_OBJECT_PROP_VALUE
                        | op::SET_OBJECT_PROP_LIST
                )
        }) {
            s.changed = Some(now_ms);
        }
        if after.ops / 256 != s.ops / 256 {
            let (used, size) = t.mtp.handles_used();
            let _ = rp_logln!(
                RunLog,
                "pc cards: {} asks ({} refused), {} bytes to the PC, {} from it, {used}/{size} names, DMA {} ({} refused)",
                after.ops,
                after.failed,
                after.bytes_out,
                after.bytes_in,
                after.dma,
                after.refused
            );
        }
        s.ops = after.ops;
        let busy = t.mtp.busy();
        let tell = !busy && s.changed.is_some_and(|at| now_ms.wrapping_sub(at) > SETTLED_MS);
        if tell {
            s.changed = None;
        }
        (busy, tell)
    });
    if tell {
        // (the PC changed files: the lists the apps hold are read again)
        places_gone();
        forget_sectors();
        rp_fat::card_left();
        for k in 0..2 {
            games::card_moved(k, true);
            files::card_moved(k);
        }
        if let Some((c, start)) = card.as_mut() {
            let _ = find_places(c, *start);
        }
        shell.cards_moved();
        let _ = rp_logln!(
            RunLog,
            "pc cards: the PC changed files; the apps told at {now_ms} ms"
        );
    }
    busy
}
