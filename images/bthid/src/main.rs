//! Bluetooth's keyboard and controller step (ADR-0033 P-S3,
//! docs/hw/bluetooth.md): the BRF6150 set up as `rp-btstart` proved
//! (`rp-bt-x51v`), then a keyboard or game controller found by its Class
//! of Device, paired (a keyboard with a fresh 16-digit PIN typed on it; a
//! controller, which has no keys, with its fixed PIN), its link
//! authenticated and encrypted before any channel opens, and HID's control
//! and interrupt channels opened. A keyboard is asked for the boot
//! protocol and what is typed is shown until Esc; a controller's report
//! layout is read from its own SDP record and its buttons and sticks are
//! shown as they move (the raw report too, so a layout `rp-hid` can't read
//! still says what the controller sends).
//!
//! Nothing on the board is switched beyond what `rp-btstart` does (the
//! radio's own reset line); the bond is kept in memory only, never
//! written to the card (the shared-card rule; bonds on the card come with
//! ADR-0033 R6's encrypted store).
//!
//! Rule 0 (rp-bt's crate page; bluetooth.md "Rule 0, what we take"):
//! - Windows Mobile and Widcomm pair a keyboard with a PIN the user makes
//!   up (often 4 digits, about 13 bits); ours draws Bluetooth 1.2's full
//!   16 digits from ADR-0029's generator, a new one every try.
//! - Both take any incoming connection and open channels on an
//!   unencrypted link; ours connects only to the keyboard being paired,
//!   and HID's channels open only once the link is authenticated and
//!   encrypted (`Links::secure`).
//! - Both read the keyboard's report descriptor and give up on one they
//!   can't parse; ours asks for the boot protocol, which every keyboard
//!   must speak, so any keyboard types (its descriptor is P5's).
//! - A controller pairs with its own fixed PIN (it has nothing to type
//!   on), as on every host; ours still authenticates and encrypts the
//!   link before a channel opens, which Windows Mobile never asked of a
//!   HID device, and reads the controller's layout from its SDP record
//!   instead of a table of known controllers, so any controller reads.

#![cfg_attr(target_os = "none", no_std, no_main)]
#![forbid(unsafe_code)]

/// Printed once everything was reported.
pub const MARKER: &str = "RETROPANE-BTHID-OK";

/// Whether a Class of Device is a keyboard (major class 5, peripheral;
/// the minor class's top two bits 01 keyboard or 11 keyboard and pointer).
#[must_use]
pub const fn is_keyboard(class: u32) -> bool {
    (class >> 8) & 0x1F == 5 && matches!((class >> 6) & 3, 1 | 3)
}

/// Whether a Class of Device is a game controller (major class 5, no
/// keyboard or pointer bits, the minor class's low bits 0001 joystick or
/// 0010 gamepad: a PS4 controller says 0x002508).
#[must_use]
pub const fn is_controller(class: u32) -> bool {
    (class >> 8) & 0x1F == 5 && (class >> 6) & 3 == 0 && matches!((class >> 2) & 0xF, 1 | 2)
}

/// A controller's PIN: it has no keys, so it answers legacy pairing with
/// a fixed one; "0000" is the one controllers without input use.
pub const CONTROLLER_PIN: &[u8; 4] = b"0000";

#[cfg(target_os = "none")]
mod image {
    use core::fmt::Write;

    use rp_bt::allow::psm;
    use rp_bt::bonds::{self, Kind as BondKind};
    use rp_bt::conn::Note;
    use rp_bt::{hidp, l2cap, sdp};
    use rp_bt_x51v::host::{FRAME, Host, Polled};
    use rp_bt_x51v::{PIN_LEN, Uart, bring_up, keyboard_pin, us_since};
    use rp_drv_mbx_display::Display;
    use rp_drv_mbx_display::console::Console;
    use rp_hal_pxa27x::rt;
    use rp_hal_x51v::MBX_VRAM_SIZE;
    use rp_hal_x51v::devices;
    use rp_hid::Layout;
    use rp_hid::keymap::{Action, Keys};

    use super::{CONTROLLER_PIN, MARKER, is_controller, is_keyboard};

    rp_image::entry!(main);

    /// Steps shown on the screen.
    const STEPS: u32 = 11;
    /// How many inquiries look for a device (5.12 s each).
    /// Looks (about 10 s each): up to 2 minutes for the device to be put
    /// in pairing mode.
    const LOOKS: u32 = 12;
    /// The test's own device, picked by its name (the owner's, R670):
    /// nothing else is paired.
    const NAMED: &[&str] = &["Wireless Controller"];
    /// How long pairing may take: the PIN typed on the keyboard, then
    /// Enter.
    const PAIR_MS: u64 = 90_000;
    /// How long the channels may take once the link is secure.
    const OPEN_MS: u64 = 30_000;
    /// The typing step ends after this long without a key (or on Esc).
    const IDLE_MS: u64 = 60_000;
    /// The controller's step ends after this long untouched.
    const PAD_IDLE_MS: u64 = 10_000;
    /// Step 11's stream: how long, the echo sizes tried (largest first:
    /// a device may refuse a large one), how many in flight, and the rate
    /// a high-quality A2DP stream needs (SBC at bitpool 53, 44.1 kHz
    /// stereo, 328 kbps, with its headers about 345).
    const STREAM: (u64, u32, &[usize], u64) = (5_000, 3, &[600, 300, 44], 345);

    /// What was found.
    #[derive(Clone, Copy, PartialEq, Eq, Debug)]
    enum Kind {
        Keyboard,
        Controller,
    }

    /// Where the channels are.
    #[derive(Clone, Copy, PartialEq, Eq, Debug)]
    enum Stage {
        /// A controller's SDP record being read.
        Describing,
        /// HID's channels opening.
        Opening,
        /// Both open.
        Typing,
        /// Over: the link gone, or a refusal.
        Over,
    }

    /// The image's state, in a `static` (built at compile time; its
    /// buffers never pass through the stack).
    struct State {
        host: Host,
        frame: [u8; FRAME],
        req: [u8; FRAME],
        kind: Kind,
        stage: Stage,
        /// This host's CIDs for SDP and HID's two channels.
        sdp: Option<u16>,
        control: Option<u16>,
        interrupt: Option<u16>,
        /// SDP's attribute lists as they come, and its transaction.
        lists: [u8; FRAME],
        have: usize,
        tid: u16,
        /// The controller's layout, from its report descriptor.
        layout: Option<Layout>,
        /// Its Device ID record's vendor and product, asked for once the
        /// HID record is read (`asking_ids`), and the controller list's
        /// map for them.
        ids: Option<(u16, u16)>,
        asking_ids: bool,
        map: Option<rp_devdb::Pad>,
        /// The device paired.
        found: Option<rp_bt::Addr>,
    }

    impl State {
        const fn new() -> Self {
            Self {
                host: Host::new(),
                frame: [0; FRAME],
                req: [0; FRAME],
                kind: Kind::Keyboard,
                stage: Stage::Opening,
                sdp: None,
                control: None,
                interrupt: None,
                lists: [0; FRAME],
                have: 0,
                tid: 0,
                layout: None,
                ids: None,
                asking_ids: false,
                map: None,
                found: None,
            }
        }
    }

    static STATE: rt::Global<State> = rt::Global::new(State::new());

    fn main() -> ! {
        rt::init_mmu();
        let Some((regs, vram)) = rp_image::take_mbx() else {
            rp_image::fail("no display")
        };
        let (plane, _) = Display::new(regs).adopt(MBX_VRAM_SIZE as usize);
        let end = plane.offset + plane.stride * usize::from(plane.height);
        let mut con = Console::new(
            &mut vram[plane.offset..end],
            plane.stride,
            (0, 0),
            (480, 640),
            2,
            (0xFFFF, 0x0000),
        );
        let mut out = Tee(&mut con);
        let _ = writeln!(out, "RetroPane Bluetooth keyboard and controller");
        let Some(mut port) = bring_up(&mut out, STEPS) else {
            finish()
        };
        STATE.with(|s| run(&mut out, &mut port, s));
        port.leave_as_found(&mut out);
        finish()
    }

    /// Steps 6 to 11.
    #[inline(never)]
    fn run(out: &mut dyn Write, port: &mut Uart, s: &mut State) {
        // 6. The radio's address and buffers.
        let _ = writeln!(out, "step 6 of {STEPS}: the radio's address and buffers");
        if !s.host.start(out, port) {
            return;
        }

        // 7. A keyboard or controller in range.
        let _ = writeln!(out, "step 7 of {STEPS}: a keyboard or controller in range");
        let _ = writeln!(
            out,
            "  put it in pairing mode now (a PS4 controller: hold Share and PS until the light flashes fast)"
        );
        let pick = |class: u32| {
            if is_keyboard(class) {
                Some(Kind::Keyboard)
            } else if is_controller(class) {
                Some(Kind::Controller)
            } else {
                None
            }
        };
        let label = |k: Kind| match k {
            Kind::Keyboard => "keyboard",
            Kind::Controller => "controller",
        };
        let Some(found) = Host::find(out, port, LOOKS, &pick, &label, NAMED) else {
            return;
        };
        s.kind = found.kind;
        s.found = Some(found.addr);

        // 8. Pairing.
        let _ = writeln!(out, "step 8 of {STEPS}: pairing");
        // ADR-0029's generator: the keyboard's PIN, the device key (made
        // once) and the bond file's nonce; no generator, no pairing
        let Some(mut rng) = rp_wifi_x51v::generator(out) else {
            let _ = writeln!(out, "  no random numbers: nothing is paired");
            return;
        };
        let mut pin = [0u8; 16];
        let len = if s.kind == Kind::Keyboard {
            pin = keyboard_pin(&rng.bytes32());
            let _ = writeln!(
                out,
                "  on the keyboard, type these 16 digits, then Enter, when it asks:"
            );
            let _ = writeln!(
                out,
                "      {} {} {} {}",
                text(&pin[0..4]),
                text(&pin[4..8]),
                text(&pin[8..12]),
                text(&pin[12..16])
            );
            PIN_LEN
        } else {
            pin[..CONTROLLER_PIN.len()].copy_from_slice(CONTROLLER_PIN);
            let _ = writeln!(
                out,
                "  a controller has no keys: its fixed PIN {} (the link is still encrypted)",
                text(CONTROLLER_PIN)
            );
            CONTROLLER_PIN.len()
        };
        // a keyboard's one PIN, or a controller's fixed ones in turn
        // (0000 first: a controller wanting 1234 or 8888 pairs untyped)
        // (a keyboard Android's list knows has a fixed PIN gets those
        // too; a device that mustn't be guessed at, 0000 alone)
        let q = rp_bt_x51v::host::quirks(out, &found, None);
        let typed: [&[u8]; 1] = [&pin[..len]];
        let pins: &[&[u8]] =
            if s.kind == Kind::Keyboard && q & rp_bt_x51v::quirk::FIXED_PIN_KEYBOARD == 0 {
                &typed
            } else if q & rp_bt_x51v::quirk::NO_AUTO_PAIRING != 0 {
                &rp_bt_x51v::FIXED_PINS[..1]
            } else {
                &rp_bt_x51v::FIXED_PINS
            };
        if !s.host.pair(out, port, &found, pins, PAIR_MS, &mut s.frame) {
            return;
        }

        // 9. HID's channels (a controller's layout first, from SDP).
        let _ = writeln!(out, "step 9 of {STEPS}: its channels");
        let first = if s.kind == Kind::Keyboard {
            s.stage = Stage::Opening;
            psm::HID_CONTROL
        } else {
            s.stage = Stage::Describing;
            psm::SDP
        };
        if !open(out, port, s, first) {
            return;
        }
        let t1 = rt::ticks();
        while s.stage != Stage::Typing && s.stage != Stage::Over && us_since(t1) / 1000 < OPEN_MS {
            serve(out, port, s, 50, &mut |_| {});
        }
        if s.stage != Stage::Typing {
            let _ = writeln!(out, "  the channels didn't open");
            s.host.disconnect(out, port);
            return;
        }
        keep_bond(out, port, s, &mut rng);

        // 10. Typing, or the controller's buttons.
        let t2 = rt::ticks();
        if s.kind == Kind::Keyboard {
            let _ = writeln!(out, "step 10 of {STEPS}: typing");
            let _ = writeln!(
                out,
                "  type on the keyboard: it shows here; Esc ends (or a minute without a key)"
            );
            typing(out, port, s, t2);
        } else {
            let _ = writeln!(out, "step 10 of {STEPS}: the controller");
            look_up(out, s);
            let _ = writeln!(
                out,
                "  press its buttons and move its sticks: they show here (ends after 10 s untouched)"
            );
            pad(out, port, s, t2);
        }

        // 11. The outgoing stream audio needs, measured with L2CAP's echo
        // (every device must answer it).
        let _ = writeln!(
            out,
            "step 11 of {STEPS}: the outgoing stream (what headphones need)"
        );
        if s.stage == Stage::Typing {
            rp_bt_x51v::host::stream(out, port, &mut s.host, STREAM, &mut s.frame, &mut s.req);
        } else {
            let _ = writeln!(out, "  the link is gone: not measured");
        }
        s.host.disconnect(out, port);
    }

    /// Asks the device for the channel to `psm`.
    fn open(out: &mut dyn Write, port: &mut Uart, s: &mut State, psm: u16) -> bool {
        match s.host.open_first(port, psm) {
            Ok(cid) => {
                match psm {
                    psm::HID_CONTROL => s.control = Some(cid),
                    psm::HID_INTERRUPT => s.interrupt = Some(cid),
                    _ => s.sdp = Some(cid),
                }
                true
            }
            Err(e) => {
                let _ = writeln!(out, "  channel {psm:#06x}: {e:?}");
                false
            }
        }
    }

    /// One packet from the radio served: the links' and channels' notes
    /// acted on, SDP's answers read, an input report to `report`.
    fn serve(
        out: &mut dyn Write,
        port: &mut Uart,
        s: &mut State,
        ms: u32,
        report: &mut dyn FnMut(&[u8]),
    ) -> bool {
        let Some(got) = s.host.poll(port, ms, &mut s.frame) else {
            return false;
        };
        on_polled(out, port, s, &got, report);
        true
    }

    fn on_polled(
        out: &mut dyn Write,
        port: &mut Uart,
        s: &mut State,
        got: &Polled,
        report: &mut dyn FnMut(&[u8]),
    ) {
        for note in got.notes.iter().flatten() {
            if let Note::Gone(handle, why) = *note {
                let _ = writeln!(
                    out,
                    "  the link went (handle {handle:#05x}, reason {why:#04x})"
                );
                s.stage = Stage::Over;
            }
        }
        for note in got.channels.iter().flatten() {
            on_channel(out, port, s, *note);
        }
        let Some((cid, len)) = got.data else { return };
        if Some(cid) == s.sdp {
            sdp_piece(out, port, s, len);
        } else if Some(cid) == s.interrupt {
            if let hidp::Msg::Report(r) = hidp::interrupt(&s.frame[..len]) {
                report(r);
            }
        } else if Some(cid) == s.control {
            match hidp::control(&s.frame[..len]) {
                hidp::Msg::Handshake(r) => {
                    let _ = writeln!(out, "  it answered on the control channel: {r}");
                }
                hidp::Msg::Unplug => {
                    let _ = writeln!(out, "  it unplugged itself (the bond ended)");
                    if let Some(a) = s.found {
                        s.host.bonds.remove(&a);
                    }
                    s.stage = Stage::Over;
                }
                _ => {}
            }
        }
    }

    /// A channel's note: SDP's open asks for the HID record; the control
    /// channel open asks for the interrupt channel; both open (a keyboard
    /// asked for the boot protocol) and the stage is typing.
    fn on_channel(out: &mut dyn Write, port: &mut Uart, s: &mut State, note: l2cap::Note) {
        match note {
            l2cap::Note::Opened { cid, psm, mtu } => {
                let _ = writeln!(
                    out,
                    "  channel {psm:#06x} open (ours {cid:#06x}, its MTU {mtu})"
                );
                // a device may open its own channels: take them by PSM
                if psm == psm::SDP {
                    s.sdp = Some(cid);
                    s.have = 0;
                    ask_sdp(port, s, &[]);
                } else if psm == psm::HID_CONTROL {
                    s.control = Some(cid);
                    if s.interrupt.is_none() {
                        let _ = open(out, port, s, psm::HID_INTERRUPT);
                    }
                } else if psm == psm::HID_INTERRUPT {
                    s.interrupt = Some(cid);
                }
                if let (Some(c), Some(_)) = (s.control, s.interrupt)
                    && s.stage == Stage::Opening
                {
                    if s.kind == Kind::Keyboard {
                        s.host.send_on(port, c, &[hidp::set_protocol(true)]);
                        let _ = writeln!(out, "  the boot protocol asked for");
                    } else {
                        // its full report (the touchpad's fingers, motion,
                        // battery): asked for by reading feature report 2
                        s.host.send_on(port, c, &hidp::get_feature(0x02));
                        let _ = writeln!(out, "  its full report asked for");
                    }
                    s.stage = Stage::Typing;
                }
            }
            l2cap::Note::Closed { cid } => {
                let _ = writeln!(out, "  channel {cid:#06x} closed");
                if Some(cid) == s.sdp {
                    s.sdp = None;
                } else if Some(cid) == s.control || Some(cid) == s.interrupt {
                    s.stage = Stage::Over;
                }
            }
            l2cap::Note::Refused { psm, result } => {
                let _ = writeln!(out, "  channel {psm:#06x} refused: {result:#06x}");
                if psm == psm::SDP {
                    // no layout: the raw reports still show
                    s.sdp = None;
                    described(out, port, s);
                } else {
                    s.stage = Stage::Over;
                }
            }
        }
    }

    /// Asks the controller's SDP server for its HID record (`cont` empty at
    /// first, then the continuation it gave).
    #[inline(never)]
    fn ask_sdp(port: &mut Uart, s: &mut State, cont: &[u8]) {
        let Some(c) = s.sdp else { return };
        s.tid = s.tid.wrapping_add(1);
        let mut req = [0u8; 40];
        let class = if s.asking_ids {
            sdp::uuid::DEVICE_ID
        } else {
            sdp::uuid::HID
        };
        if let Ok(n) = sdp::request(s.tid, class, 600, cont, &mut req) {
            s.host.send_on(port, c, &req[..n]);
        }
    }

    /// One SDP answer (in `s.frame`): its piece of the lists kept, the next
    /// asked for, or the whole record read into a layout and the channel
    /// closed.
    #[inline(never)]
    fn sdp_piece(out: &mut dyn Write, port: &mut Uart, s: &mut State, len: usize) {
        let mut cont = [0u8; 17];
        let cn = match sdp::response(&s.frame[..len], s.tid) {
            Ok((piece, c)) => {
                let room = s.lists.len() - s.have;
                if piece.len() > room || c.len() > cont.len() {
                    let _ = writeln!(out, "  its SDP record is over {FRAME} bytes: passed over");
                    s.have = 0;
                    described(out, port, s);
                    return;
                }
                s.lists[s.have..s.have + piece.len()].copy_from_slice(piece);
                s.have += piece.len();
                cont[..c.len()].copy_from_slice(c);
                c.len()
            }
            Err(e) => {
                let _ = writeln!(out, "  SDP: {e:?}");
                s.have = 0;
                described(out, port, s);
                return;
            }
        };
        if cn > 0 {
            ask_sdp(port, s, &cont[..cn]);
            return;
        }
        if !s.asking_ids {
            // then its Device ID record, on the same channel: the IDs the
            // controller list knows it by
            read_layout(out, s);
            s.asking_ids = true;
            s.have = 0;
            ask_sdp(port, s, &[]);
            return;
        }
        s.ids = sdp::records(&s.lists[..s.have]).find_map(sdp::device_ids);
        match s.ids {
            Some((v, p)) => {
                let _ = writeln!(out, "  its Device ID: vendor {v:04x}, product {p:04x}");
            }
            None => {
                let _ = writeln!(
                    out,
                    "  no Device ID record: the controller list can't name it"
                );
            }
        }
        described(out, port, s);
    }

    /// The controller list's map for the controller's IDs, into `s.map`.
    fn look_up(out: &mut dyn Write, s: &mut State) {
        let Some((v, p)) = s.ids else { return };
        s.map = rp_devdb::find_pad(v, p);
        let _ = writeln!(
            out,
            "  {}",
            if s.map.is_some() {
                "in the controller list"
            } else {
                "not in the controller list: its own layout only"
            }
        );
    }

    /// The controller's layout from the SDP lists read so far, into
    /// `s.layout` (its own frame: a layout is 1.5 KiB).
    #[inline(never)]
    fn keep_bond(
        out: &mut dyn Write,
        port: &mut Uart,
        s: &mut State,
        rng: &mut rp_crypto::drbg::Generator,
    ) {
        let Some(mut card) = port.card() else {
            let _ = writeln!(out, "  the bond isn't kept: no card");
            return;
        };
        let made = {
            let mut fresh = |b: &mut [u8]| rng.fill(b);
            bonds::device_key(&mut card, Some(&mut fresh))
        };
        let Some(key) = made else {
            let _ = writeln!(
                out,
                "  the bond isn't kept: {} can't be read or made",
                bonds::KEY_PATH
            );
            return;
        };
        // the bonds already kept, this one added (a store that won't
        // open is left as it is, never overwritten)
        let mut kept = match bonds::load(&mut card, &key) {
            Ok(k) => k,
            Err(e) => {
                let _ = writeln!(
                    out,
                    "  the bond isn't kept: {} refused ({e:?}), left as it is",
                    bonds::PATH
                );
                return;
            }
        };
        for b in s.host.bonds.iter() {
            kept.add(*b);
        }
        let mut nonce = [0u8; bonds::NONCE];
        rng.fill(&mut nonce);
        if bonds::save(&mut card, &kept, &key, &nonce) {
            let _ = writeln!(
                out,
                "  the bond kept on the card, sealed ({} kept in {})",
                kept.iter().count(),
                bonds::PATH
            );
        } else {
            let _ = writeln!(out, "  the bond isn't kept: the card refused the write");
        }
    }

    /// The controller's kind and descriptor put in its bond; `false` if
    /// the descriptor is too long to keep.
    #[inline(never)]
    fn describe_bond(store: &mut bonds::Store, a: &rp_bt::Addr, d: &[u8]) -> bool {
        let Some(mut b) = store.get(a).copied() else {
            return true;
        };
        b.kind = BondKind::Controller;
        let kept = b.set_descriptor(d);
        store.add(b);
        kept
    }

    #[inline(never)]
    fn read_layout(out: &mut dyn Write, s: &mut State) {
        s.layout = None;
        let Some(d) = sdp::records(&s.lists[..s.have]).find_map(sdp::hid_report_descriptor) else {
            let _ = writeln!(out, "  no report descriptor in its record");
            return;
        };
        let _ = writeln!(out, "  its report descriptor: {} bytes", d.len());
        // kept with the bond: a reconnecting controller needs no SDP
        if let Some(a) = s.found
            && !describe_bond(&mut s.host.bonds, &a, d)
        {
            let _ = writeln!(out, "  (longer than the bond keeps: the OS asks SDP again)");
        }
        // parsed in place in the state: no second layout on the stack
        let l = s.layout.insert(Layout::empty());
        match l.parse_into(d) {
            Ok(()) => {
                let _ = writeln!(
                    out,
                    "  its layout: {} fields{}",
                    l.fields().len(),
                    if l.ids { ", report IDs" } else { "" }
                );
            }
            Err(e) => {
                s.layout = None;
                let _ = writeln!(
                    out,
                    "  rp-hid can't read it ({e:?}): the raw reports show instead"
                );
            }
        }
    }

    /// The layout is known (or isn't to be): SDP's channel closed, HID's
    /// opened.
    #[inline(never)]
    fn described(out: &mut dyn Write, port: &mut Uart, s: &mut State) {
        if let Some(c) = s.sdp.take() {
            s.host.close(port, c);
        }
        if s.stage == Stage::Describing {
            s.stage = Stage::Opening;
            let _ = open(out, port, s, psm::HID_CONTROL);
        }
    }

    /// Step 10 for a controller: each report read with its layout, the
    /// buttons and sticks shown as they change, the raw report beside
    /// them, until [`PAD_IDLE_MS`] passes untouched.
    #[inline(never)]
    fn pad(out: &mut dyn Write, port: &mut Uart, s: &mut State, t0: u32) {
        let mut last = rt::ticks();
        let mut shown = 0u32;
        let mut before = [0u8; hidp::MAX_REPORT];
        let mut blen = usize::MAX;
        let mut was = rp_hid::State::default();
        let mut touched: [Option<(u16, u16)>; 2] = [None, None];
        let mut battery = None;
        let (mut reports, mut changes) = (0u32, 0u32);
        while s.stage == Stage::Typing && us_since(last) / 1000 < PAD_IDLE_MS {
            let mut got = [0u8; hidp::MAX_REPORT];
            let mut len = 0;
            serve(out, port, s, 20, &mut |r| {
                len = r.len().min(got.len());
                got[..len].copy_from_slice(&r[..len]);
            });
            if len == 0 {
                continue;
            }
            reports += 1;
            // a PS4 controller's full report 0x11 (Sony's layout: the
            // basic report's nine bytes from byte 3, the battery at 32,
            // two fingers from 37): its first part read as report 1 by the
            // descriptor, the touchpad and battery from their places
            let mut basic = [0u8; 10];
            let full = len >= 45 && got[0] == 0x11;
            if full {
                basic[0] = 1;
                basic[1..].copy_from_slice(&got[3..12]);
                let t = touch(&got[..len]);
                if t != touched {
                    touched = t;
                    last = rt::ticks();
                    for (i, f) in t.iter().enumerate() {
                        if let Some((x, y)) = f {
                            let _ = writeln!(out, "  touch {}: x {x} y {y}", i + 1);
                        }
                    }
                    if t == [None, None] {
                        let _ = writeln!(out, "  touch: lifted");
                    }
                }
                let b = got[32] & 0x0F;
                if battery != Some(b) {
                    battery = Some(b);
                    let _ = writeln!(out, "  battery {}/10", b.min(10));
                }
            }
            let r = if full { &basic[..] } else { &got[..len] };
            // from here on the report is `r`, whatever its source's length
            let len = r.len();
            let state = s.layout.as_ref().and_then(|l| rp_hid::read(l, r).ok());
            // sticks wobble: a change of 3 or less isn't news
            let moved = match state {
                Some(st) => {
                    st.buttons != was.buttons
                        || st.hat != was.hat
                        || (st.dx - was.dx).abs() > 3
                        || (st.dy - was.dy).abs() > 3
                        || (st.z - was.z).abs() > 3
                        || (st.rz - was.rz).abs() > 3
                        || (st.rx - was.rx).abs() > 3
                        || (st.ry - was.ry).abs() > 3
                }
                None => len != blen || differs(&before[..len], r),
            };
            if !moved {
                continue;
            }
            changes += 1;
            last = rt::ticks();
            // at most ten lines a second, a button always
            let pressed = state.is_some_and(|st| st.buttons != was.buttons || st.hat != was.hat);
            if pressed || us_since(shown) > 100_000 {
                shown = rt::ticks();
                match state {
                    Some(st) => {
                        shown_change(out, &was, &st);
                        if let (Some(m), Some(l)) = (s.map.as_ref(), s.layout.as_ref()) {
                            let ax = l.axes();
                            let (g, h) = (m.apply(&ax, &st), m.apply(&ax, &was));
                            for (t, n) in rp_devdb::NAMES.iter().enumerate() {
                                if g.buttons & !h.buttons & (1 << t) != 0 {
                                    let _ = writeln!(out, "    (a game sees: {n})");
                                }
                            }
                        }
                    }
                    None => {
                        let _ = writeln!(out, "  report [{}]", Hex(&r[..len.min(16)]));
                    }
                }
            }
            if let Some(st) = state {
                was = st;
            }
            before[..len].copy_from_slice(r);
            blen = len;
        }
        let _ = writeln!(
            out,
            "  {reports} reports, {changes} changes in {} s",
            us_since(t0) / 1_000_000
        );
    }

    /// A PS4 controller's buttons by number (its report descriptor's
    /// button usages 1-14, as the X51v read them, bthid-0005).
    const PAD_NAMES: [&str; 14] = [
        "Square", "Cross", "Circle", "Triangle", "L1", "R1", "L2", "R2", "Share", "Options", "L3",
        "R3", "PS", "Touchpad",
    ];

    /// The D-pad's eight directions, from up clockwise.
    const HAT_NAMES: [&str; 8] = [
        "up",
        "up-right",
        "right",
        "down-right",
        "down",
        "down-left",
        "left",
        "up-left",
    ];

    /// What changed from `was` to `st`, each on its own short line (the
    /// test console is 30 characters wide): a button or D-pad direction
    /// pressed, by name; a stick moved; a trigger's pull in percent.
    fn shown_change(out: &mut dyn Write, was: &rp_hid::State, st: &rp_hid::State) {
        let pressed = st.buttons & !was.buttons;
        for b in 0..32 {
            if pressed & (1 << b) != 0 {
                match PAD_NAMES.get(b) {
                    Some(n) => {
                        let _ = writeln!(out, "  {n}");
                    }
                    None => {
                        let _ = writeln!(out, "  button {}", b + 1);
                    }
                }
            }
        }
        if st.hat != was.hat
            && let Some(d) = HAT_NAMES.get(usize::from(st.hat))
        {
            let _ = writeln!(out, "  D-pad {d}");
        }
        if (st.dx - was.dx).abs() > 3 || (st.dy - was.dy).abs() > 3 {
            let _ = writeln!(out, "  left stick {} {}", st.dx, st.dy);
        }
        if (st.z - was.z).abs() > 3 || (st.rz - was.rz).abs() > 3 {
            let _ = writeln!(out, "  right stick {} {}", st.z, st.rz);
        }
        if (st.rx - was.rx).abs() > 3 {
            let _ = writeln!(out, "  L2 {}%", st.rx * 100 / 255);
        }
        if (st.ry - was.ry).abs() > 3 {
            let _ = writeln!(out, "  R2 {}%", st.ry * 100 / 255);
        }
    }

    /// The touchpad's two fingers in a PS4 controller's full report 0x11
    /// (from byte 37, four bytes a finger: bit 7 of the first set when not
    /// touching, then 12-bit x and y), `None` for a finger up.
    fn touch(r: &[u8]) -> [Option<(u16, u16)>; 2] {
        let mut t = [None, None];
        for (i, f) in t.iter_mut().enumerate() {
            let at = 37 + 4 * i;
            if let Some(b) = r.get(at..at + 4)
                && b[0] & 0x80 == 0
            {
                let x = u16::from(b[1]) | u16::from(b[2] & 0x0F) << 8;
                let y = u16::from(b[2] >> 4) | u16::from(b[3]) << 4;
                *f = Some((x, y));
            }
        }
        t
    }

    /// Whether two reports differ by more than a stick's wobble (any
    /// byte by more than 3).
    fn differs(a: &[u8], b: &[u8]) -> bool {
        a.iter().zip(b).any(|(x, y)| x.abs_diff(*y) > 3)
    }

    /// Bytes as hex, two digits each.
    struct Hex<'a>(&'a [u8]);

    impl core::fmt::Display for Hex<'_> {
        fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
            for b in self.0 {
                write!(f, "{b:02X}")?;
            }
            Ok(())
        }
    }

    /// Step 10: reports into keys, keys onto the screen, until Esc, the
    /// link going, or [`IDLE_MS`] without a key.
    #[inline(never)]
    fn typing(out: &mut dyn Write, port: &mut Uart, s: &mut State, t0: u32) {
        let layout = Layout::boot_keyboard();
        let mut keys = Keys::new();
        let mut last = rt::ticks();
        let (mut reports, mut typed) = (0u32, 0u32);
        let mut esc = false;
        let mut line = Line::new();
        while s.stage == Stage::Typing && !esc && us_since(last) / 1000 < IDLE_MS {
            let ms = (us_since(t0) / 1000) as u32;
            let mut got = [0u8; hidp::MAX_REPORT];
            let mut len = 0;
            if !serve(out, port, s, 20, &mut |r| {
                len = r.len().min(got.len());
                got[..len].copy_from_slice(&r[..len]);
            }) {
                keys.tick(ms, &mut |a| show(out, &mut line, a, &mut typed, &mut esc));
                continue;
            }
            if len == 0 {
                continue;
            }
            reports += 1;
            last = rt::ticks();
            // the boot report: [modifiers, 0, key x6]; a keyboard still in
            // report protocol puts its report ID first
            let r = if len == 9 { &got[1..9] } else { &got[..len] };
            if let Ok(state) = rp_hid::read(&layout, r) {
                keys.report(&state, ms, &mut |a| {
                    show(out, &mut line, a, &mut typed, &mut esc)
                });
            }
        }
        line.flush(out);
        let _ = writeln!(
            out,
            "  {reports} reports, {typed} keys typed in {} s{}",
            us_since(t0) / 1_000_000,
            if esc { ", ended by Esc" } else { "" }
        );
    }

    /// One action onto the line being typed.
    fn show(out: &mut dyn Write, line: &mut Line, a: Action, typed: &mut u32, esc: &mut bool) {
        *typed += 1;
        match a {
            Action::Char(c) => {
                for &b in c.encode_utf8(&mut [0; 4]).as_bytes() {
                    line.push(b);
                }
            }
            Action::Delete => line.pop(),
            Action::Enter => line.flush(out),
            Action::Back => *esc = true,
            Action::Tab => line.push(b' '),
            // (named here: `Action`'s own Debug brings Rust's Unicode
            // tables, 6 KB, for the letter it may hold)
            Action::Media(m) => {
                line.flush(out);
                let _ = writeln!(out, "  key: Media({m:?})");
            }
            Action::Pointer {
                dx,
                dy,
                wheel,
                buttons,
            } => {
                line.flush(out);
                let _ = writeln!(
                    out,
                    "  key: Pointer {{ dx: {dx}, dy: {dy}, wheel: {wheel}, buttons: {buttons} }}"
                );
            }
            other => {
                let name = match other {
                    Action::Up => "Up",
                    Action::Down => "Down",
                    Action::Left => "Left",
                    Action::Right => "Right",
                    Action::Start => "Start",
                    Action::SwitchApps => "SwitchApps",
                    Action::Copy => "Copy",
                    Action::Cut => "Cut",
                    Action::Paste => "Paste",
                    Action::Undo => "Undo",
                    _ => "?",
                };
                line.flush(out);
                let _ = writeln!(out, "  key: {name}");
            }
        }
    }

    /// The line being typed, shown whole when Enter is pressed (or the
    /// step ends).
    struct Line {
        b: [u8; 60],
        n: usize,
    }

    impl Line {
        const fn new() -> Self {
            Self { b: [0; 60], n: 0 }
        }
        fn push(&mut self, c: u8) {
            if self.n == self.b.len() {
                return;
            }
            self.b[self.n] = c;
            self.n += 1;
        }
        fn pop(&mut self) {
            self.n = self.n.saturating_sub(1);
        }
        fn flush(&mut self, out: &mut dyn Write) {
            if self.n > 0 {
                let _ = writeln!(out, "  typed: {}", text(&self.b[..self.n]));
                self.n = 0;
            }
        }
    }

    /// ASCII bytes as text.
    fn text(b: &[u8]) -> &str {
        core::str::from_utf8(b).unwrap_or("?")
    }

    fn finish() -> ! {
        let _ = writeln!(devices::RunLog, "{MARKER}");
        if devices::loader_present() {
            rt::delay_us(3_000_000);
        }
        rp_image::finish()
    }

    /// Writes to the screen and the run log.
    struct Tee<'a, 'b>(&'a mut Console<'b>);

    impl Write for Tee<'_, '_> {
        fn write_str(&mut self, s: &str) -> core::fmt::Result {
            let _ = self.0.write_str(s);
            devices::log_write(s.as_bytes());
            Ok(())
        }
    }
}

#[cfg(not(target_os = "none"))]
fn main() {}

#[cfg(test)]
mod tests {
    use super::{is_controller, is_keyboard};

    #[test]
    fn keyboards_are_known_by_their_class() {
        // keyboard (0x002540), keyboard and mouse combo (0x0025C0)
        assert!(is_keyboard(0x0000_2540));
        assert!(is_keyboard(0x0000_25C0));
        // a mouse (0x002580), a headset (0x240404), a phone (0x5A020C)
        assert!(!is_keyboard(0x0000_2580));
        assert!(!is_keyboard(0x0024_0404));
        assert!(!is_keyboard(0x005A_020C));
        assert!(!is_keyboard(0x0000_2508));
    }

    #[test]
    fn controllers_are_known_by_their_class() {
        // a PS4 controller (0x002508), a joystick (0x002504)
        assert!(is_controller(0x0000_2508));
        assert!(is_controller(0x0000_2504));
        // a keyboard, a mouse, a keyboard with a gamepad's bits, a remote
        assert!(!is_controller(0x0000_2540));
        assert!(!is_controller(0x0000_2580));
        assert!(!is_controller(0x0000_2548));
        assert!(!is_controller(0x0000_250C));
    }
}
