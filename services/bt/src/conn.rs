//! Links to devices: connections, PIN pairing and bonding, authentication
//! and encryption (Bluetooth 1.2, Volume 2 Part E 7.1 and 7.7; ADR-0033
//! P3 and R6). No allocation and no I/O: `event` reads what the radio said
//! and writes the commands to answer it into the caller's buffer.
//!
//! Rule 0. Windows Mobile's stack takes a connection from any device, asks
//! for a PIN whenever a remote wants to pair, and stores whatever link key
//! comes back, Bluetooth 1.1's unit keys included (one fixed key a device
//! shares with everyone it ever paired with). Ours takes a connection only
//! from a bonded device, or the one being paired while pairing is open;
//! authenticates and encrypts every link before a channel may open (the
//! caller asks [`Links::secure`]); refuses a unit key; and answers a PIN
//! request only while the owner is pairing that device, with the PIN the
//! app shows (a random 16 digits for a keyboard, ADR-0033 P3). A stranger
//! in range can't make it pair, can't reach a channel on an open link, and
//! a weak key never becomes a bond.

use crate::Addr;

/// HCI commands for links (opcodes, the specification's).
pub mod op {
    /// HCI_Create_Connection.
    pub const CREATE_CONNECTION: u16 = 0x0405;
    /// HCI_Disconnect.
    pub const DISCONNECT: u16 = 0x0406;
    /// HCI_Create_Connection_Cancel.
    pub const CREATE_CONNECTION_CANCEL: u16 = 0x0408;
    /// HCI_Accept_Connection_Request.
    pub const ACCEPT: u16 = 0x0409;
    /// HCI_Reject_Connection_Request.
    pub const REJECT: u16 = 0x040A;
    /// HCI_Link_Key_Request_Reply.
    pub const KEY_REPLY: u16 = 0x040B;
    /// HCI_Link_Key_Request_Negative_Reply.
    pub const KEY_NONE: u16 = 0x040C;
    /// HCI_PIN_Code_Request_Reply.
    pub const PIN_REPLY: u16 = 0x040D;
    /// HCI_PIN_Code_Request_Negative_Reply.
    pub const PIN_NONE: u16 = 0x040E;
    /// HCI_Authentication_Requested.
    pub const AUTHENTICATE: u16 = 0x0411;
    /// HCI_Set_Connection_Encryption.
    pub const ENCRYPT: u16 = 0x0413;
}

/// Events for links.
pub mod ev {
    /// Connection Complete.
    pub const CONN_COMPLETE: u8 = 0x03;
    /// Connection Request.
    pub const CONN_REQUEST: u8 = 0x04;
    /// HCI_Role_Change.
    pub const ROLE_CHANGE: u8 = 0x12;
    /// Disconnection Complete.
    pub const DISCONN_COMPLETE: u8 = 0x05;
    /// Authentication Complete.
    pub const AUTH_COMPLETE: u8 = 0x06;
    /// Encryption Change.
    pub const ENCRYPTION_CHANGE: u8 = 0x08;
    /// PIN Code Request.
    pub const PIN_REQUEST: u8 = 0x16;
    /// Link Key Request.
    pub const KEY_REQUEST: u8 = 0x17;
    /// Link Key Notification.
    pub const KEY_NOTIFY: u8 = 0x18;
    /// Command Complete.
    pub const COMMAND_COMPLETE: u8 = 0x0E;
    /// Command Status.
    pub const COMMAND_STATUS: u8 = 0x0F;
}

/// Reasons this host gives.
pub mod reason {
    /// Authentication failure.
    pub const AUTH_FAILED: u8 = 0x05;
    /// The device refused the key kept for it (its authentication failed,
    /// 0x05, or it said "PIN or key missing", 0x06) when this host
    /// answered with its bond's key: it has paired since with another
    /// host, or with this X51v under another program, and holds another
    /// key (R1018, today-0239: the A50 refused the OS's key at every
    /// call). Noted as HCI's "PIN or key missing".
    pub const KEY_REFUSED: u8 = 0x06;
    /// Connection timeout (the device went without a word).
    pub const TIMED_OUT: u8 = 0x08;
    /// Rejected: limited resources (no free link, or a voice link before
    /// HFP is built).
    pub const NO_ROOM: u8 = 0x0D;
    /// Rejected: an address this host doesn't take.
    pub const UNKNOWN: u8 = 0x0F;
    /// Remote user terminated the connection (this host closing).
    pub const CLOSED: u8 = 0x13;
}

/// The packet types this host asks for: DM1, DH1, DM3, DH3, DM5, DH5.
pub const PACKET_TYPES: u16 = 0xCC18;

/// Where bonds are kept (encrypted with the device's own key, ADR-0033
/// R6; the store is the caller's).
pub trait Bonds {
    /// The link key bonded with `addr`.
    fn key(&self, addr: &Addr) -> Option<[u8; 16]>;
    /// Keeps a new bond.
    fn keep(&mut self, addr: &Addr, key: &[u8; 16]);
}

/// What happened to a link.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Note {
    /// Connected (not yet secure): its handle and address.
    Connected(u16, Addr),
    /// Authenticated and encrypted: channels may open.
    Secure(u16, Addr),
    /// Paired and bonded (a new key kept).
    Bonded(Addr),
    /// A device turned away, or a link closed for weak security: the
    /// address and the reason.
    Refused(Addr, u8),
    /// Gone: its handle and the radio's reason.
    Gone(u16, u8),
}

/// Why a call failed.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Error {
    /// The commands didn't fit the caller's buffer.
    NoRoom,
    /// No free link.
    Full,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum State {
    /// Asked for, by either side.
    Connecting,
    /// Up; authenticating.
    Authenticating,
    /// Authenticated; encryption asked for.
    Encrypting,
    /// Authenticated and encrypted.
    Secure,
}

#[derive(Clone, Copy, Debug)]
struct Link {
    addr: Addr,
    /// 0 until connected.
    handle: u16,
    state: State,
    /// Calls between the two still unanswered: this host's page, and the
    /// device's own if it called at the same time (each gets its answer).
    calls: u8,
    /// One of them is this host's page (never two at once).
    paged: bool,
    /// R945: when this host last asked to authenticate the link (ms), how
    /// many times, and whether the radio has asked for its key or PIN
    /// since (the asking under way).
    auth_at: u32,
    auth_tries: u8,
    key_heard: bool,
}

impl Link {
    const fn calling(addr: Addr) -> Self {
        Self {
            addr,
            handle: 0,
            state: State::Connecting,
            calls: 1,
            paged: false,
            auth_at: 0,
            auth_tries: 0,
            key_heard: false,
        }
    }
}

/// The owner pairing a device: its address if chosen (or the first that
/// asks while the app's "pair a new device" screen is up), and the PIN
/// the app shows (1-16 bytes).
#[derive(Clone, Copy, Debug)]
pub struct Pairing {
    /// The device, once known.
    pub addr: Option<Addr>,
    /// The PIN.
    pub pin: [u8; 16],
    /// Its length.
    pub len: u8,
}

/// The radio's links (`N` at most).
pub struct Links<const N: usize> {
    links: [Option<Link>; N],
    pairing: Option<Pairing>,
    /// The time as [`Links::stalled`] last gave it (ms).
    now: u32,
    /// R945: what became of the last Connection Complete: 0 taken (the
    /// authentication asked), 1 its length wrong, 2 not a data link, 3 no
    /// call of ours to that address, 4 a failure. today-0203: the A50's
    /// link was made and never authenticated, nor asked again.
    pub made: u8,
}

/// R945: how long an authentication asked waits for the radio's key or PIN
/// request before it is asked again (ms), and how many asks before the
/// link is let go. Kit 89737dc4: the PS4 controller called, its link was
/// made, the X51v asked to authenticate it and nothing more came; the link
/// sat half-made and the owner's pairing was refused ("command
/// disallowed") until he switched the radio off.
pub const AUTH_WAIT_MS: u32 = 1_000;
/// See [`AUTH_WAIT_MS`].
pub const AUTH_TRIES: u8 = 3;

struct Out<'a> {
    buf: &'a mut [u8],
    n: usize,
}

impl Out<'_> {
    fn cmd(&mut self, opcode: u16, parts: &[&[u8]]) -> Result<(), Error> {
        let len: usize = parts.iter().map(|p| p.len()).sum();
        let end = self.n + 4 + len;
        if end > self.buf.len() || len > 255 {
            return Err(Error::NoRoom);
        }
        self.buf[self.n] = 0x01;
        self.buf[self.n + 1..self.n + 3].copy_from_slice(&opcode.to_le_bytes());
        self.buf[self.n + 3] = len as u8;
        let mut at = self.n + 4;
        for p in parts {
            self.buf[at..at + p.len()].copy_from_slice(p);
            at += p.len();
        }
        self.n = end;
        Ok(())
    }
}

fn addr_at(d: &[u8], o: usize) -> Option<Addr> {
    d.get(o..o + 6)?.try_into().ok()
}

fn u16_at(d: &[u8], o: usize) -> Option<u16> {
    Some(u16::from_le_bytes([*d.get(o)?, *d.get(o + 1)?]))
}

impl<const N: usize> Default for Links<N> {
    fn default() -> Self {
        Self::new()
    }
}

impl<const N: usize> Links<N> {
    /// No links, not pairing.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            links: [None; N],
            pairing: None,
            now: 0,
            made: 0,
        }
    }

    /// R946: the devices this host is paging now (no link yet): a search
    /// stops them first, since the radio won't search while it pages.
    pub fn paging(&self) -> impl Iterator<Item = Addr> + '_ {
        self.links
            .iter()
            .flatten()
            .filter(|l| l.paged && l.handle == 0)
            .map(|l| l.addr)
    }

    /// Opens pairing (the app's "pair a new device", its PIN shown), or
    /// closes it with `None`.
    pub fn pair(&mut self, p: Option<Pairing>) {
        self.pairing = p;
    }

    /// Whether the link `handle` is authenticated and encrypted (channels
    /// may open on it).
    #[must_use]
    pub fn secure(&self, handle: u16) -> bool {
        self.find(handle)
            .is_some_and(|i| self.links[i].is_some_and(|l| l.state == State::Secure))
    }

    /// R945: a link whose authentication went unanswered asked again
    /// ([`AUTH_WAIT_MS`] after the last ask, sooner after a refusal or a
    /// role switch), and let go after [`AUTH_TRIES`] asks so the device can
    /// call again. `ms` is the time now; the commands go in `out`.
    ///
    /// # Errors
    /// `out` too small.
    pub fn stalled(
        &mut self,
        ms: u32,
        out: &mut [u8],
        note: &mut dyn FnMut(Note),
    ) -> Result<usize, Error> {
        self.now = ms;
        let mut o = Out { buf: out, n: 0 };
        for l in self.links.iter_mut().flatten() {
            if l.state != State::Authenticating
                || l.handle == 0
                || l.key_heard
                || l.auth_tries == u8::MAX
                || ms.wrapping_sub(l.auth_at) < AUTH_WAIT_MS
            {
                continue;
            }
            if l.auth_tries < AUTH_TRIES {
                o.cmd(op::AUTHENTICATE, &[&l.handle.to_le_bytes()])?;
                l.auth_tries += 1;
                l.auth_at = ms;
            } else {
                o.cmd(
                    op::DISCONNECT,
                    &[&l.handle.to_le_bytes(), &[reason::AUTH_FAILED]],
                )?;
                l.auth_tries = u8::MAX;
                note(Note::Refused(l.addr, reason::AUTH_FAILED));
            }
        }
        Ok(o.n)
    }

    fn find(&self, handle: u16) -> Option<usize> {
        self.links
            .iter()
            .position(|l| l.is_some_and(|l| l.handle == handle && l.state != State::Connecting))
    }

    fn by_addr(&self, a: &Addr) -> Option<usize> {
        self.links
            .iter()
            .position(|l| l.is_some_and(|l| l.addr == *a))
    }

    /// `a`'s own place, else a free one: a device never has two.
    fn place(&self, a: &Addr) -> Option<usize> {
        self.by_addr(a)
            .or_else(|| self.links.iter().position(Option::is_none))
    }

    /// This host's page in place `i` over with no link (`status` why): the
    /// place freed when no other call is under way.
    fn page_over(&mut self, i: usize, status: u8, note: &mut dyn FnMut(Note)) {
        let Some(l) = self.links[i].as_mut() else {
            return;
        };
        l.paged = false;
        l.calls = l.calls.saturating_sub(1);
        if l.calls == 0 {
            let a = l.addr;
            self.links[i] = None;
            note(Note::Refused(a, status));
        }
    }

    /// One more call with `a` under way, in place `i`.
    /// The radio asked for `a`'s key or PIN: its authentication is under
    /// way (R945).
    fn heard_key(&mut self, a: &Addr) {
        if let Some(i) = self.by_addr(a)
            && let Some(l) = self.links[i].as_mut()
        {
            l.key_heard = true;
        }
    }

    fn called(&mut self, i: usize, a: &Addr) {
        match self.links[i].as_mut() {
            Some(l) => l.calls = l.calls.saturating_add(1),
            None => self.links[i] = Some(Link::calling(*a)),
        }
    }

    fn pairing_with(&mut self, a: &Addr) -> Option<Pairing> {
        let p = self.pairing.as_mut()?;
        match p.addr {
            Some(x) if x != *a => None,
            _ => {
                p.addr = Some(*a);
                Some(*p)
            }
        }
    }

    /// Pages `addr` (its page-scan mode and clock offset from the
    /// inquiry, `None` if unknown): the command's length in `out`.
    pub fn connect(
        &mut self,
        addr: &Addr,
        scan_mode: u8,
        clock: Option<u16>,
        out: &mut [u8],
    ) -> Result<usize, Error> {
        let i = self.place(addr).ok_or(Error::Full)?;
        if self.links[i].is_some_and(|l| l.handle != 0 || l.paged) {
            return Err(Error::Full); // connected, or being paged, already
        }
        let mut o = Out { buf: out, n: 0 };
        let clk = clock.map_or(0, |c| (c & 0x7FFF) | 0x8000);
        o.cmd(
            op::CREATE_CONNECTION,
            &[
                addr,
                &PACKET_TYPES.to_le_bytes(),
                &[scan_mode, 0],
                &clk.to_le_bytes(),
                &[1],
            ],
        )?;
        self.called(i, addr);
        if let Some(l) = self.links[i].as_mut() {
            l.paged = true;
        }
        Ok(o.n)
    }

    /// Reads an H4 event packet, writing the answering commands into
    /// `out`: their length. Events about other things are passed over.
    pub fn event(
        &mut self,
        packet: &[u8],
        bonds: &mut dyn Bonds,
        out: &mut [u8],
        note: &mut dyn FnMut(Note),
    ) -> Result<usize, Error> {
        let mut o = Out { buf: out, n: 0 };
        let [0x04, code, len, d @ ..] = packet else {
            return Ok(0);
        };
        if usize::from(*len) != d.len() {
            if *code == ev::CONN_COMPLETE {
                self.made = 1;
            }
            return Ok(0);
        }
        match *code {
            // A page the radio turned down at once (Command Status, not
            // Connection Complete), or a cancel of a page already over
            // without one: no Connection Complete ever comes, so the
            // place is let go here. Until kit os-0041 it stayed "being
            // paged" for good and every pairing of that device was refused
            // ("the radio refused the page", five times) until the radio
            // was switched off.
            ev::COMMAND_STATUS => {
                if let [status, _, o0, o1] = *d
                    && status != 0
                    && u16::from_le_bytes([o0, o1]) == op::CREATE_CONNECTION
                    && let Some(i) = self
                        .links
                        .iter()
                        .position(|l| l.is_some_and(|l| l.paged && l.handle == 0))
                {
                    self.page_over(i, status, note);
                }
                // R945: an authentication refused (a role switch under
                // way): asked again soon, or at the switch's end
                if let [status, _, o0, o1] = *d
                    && status != 0
                    && u16::from_le_bytes([o0, o1]) == op::AUTHENTICATE
                {
                    let soon = self.now.wrapping_sub(AUTH_WAIT_MS - AUTH_WAIT_MS / 4);
                    for l in self.links.iter_mut().flatten() {
                        if l.state == State::Authenticating && !l.key_heard && l.handle != 0 {
                            l.auth_at = soon;
                        }
                    }
                }
            }
            ev::ROLE_CHANGE => {
                // R945: the role switch the accept asked for is over: an
                // authentication not yet under way is asked at once
                if let Some(a) = addr_at(d, 1)
                    && let Some(i) = self.by_addr(&a)
                    && let Some(l) = self.links[i].as_mut()
                    && l.state == State::Authenticating
                    && !l.key_heard
                    && l.handle != 0
                    && l.auth_tries < AUTH_TRIES
                {
                    o.cmd(op::AUTHENTICATE, &[&l.handle.to_le_bytes()])?;
                    l.auth_tries += 1;
                    l.auth_at = self.now;
                }
            }
            ev::COMMAND_COMPLETE => {
                if let [_, o0, o1, status, ..] = *d
                    && status != 0
                    && u16::from_le_bytes([o0, o1]) == op::CREATE_CONNECTION_CANCEL
                    && let Some(a) = addr_at(d, 4)
                    && let Some(i) = self.by_addr(&a)
                    && self.links[i].is_some_and(|l| l.paged && l.handle == 0)
                {
                    self.page_over(i, status, note);
                }
            }
            ev::CONN_REQUEST => {
                let (Some(a), Some(&kind)) = (addr_at(d, 0), d.get(9)) else {
                    return Ok(0);
                };
                // a voice link (SCO 0, eSCO 2) asked for by a device whose
                // data link is secure: its call (a headset's button);
                // anyone else's turned away without a note (no device
                // refused anything)
                if kind != 1 {
                    let ours = self
                        .links
                        .iter()
                        .flatten()
                        .any(|l| l.addr == a && l.state == State::Secure);
                    if ours {
                        o.cmd(crate::sco::op::ACCEPT, &[&crate::sco::accept(&a)])?;
                    } else {
                        o.cmd(op::REJECT, &[&a, &[reason::UNKNOWN]])?;
                    }
                    return Ok(o.n);
                }
                let free = self.place(&a);
                let wanted = bonds.key(&a).is_some() || self.pairing_with(&a).is_some();
                match (kind, wanted, free) {
                    (1, true, Some(i)) => {
                        // Master (role 0): this radio schedules its links,
                        // a keyboard and a headset at once.
                        o.cmd(op::ACCEPT, &[&a, &[0]])?;
                        self.called(i, &a);
                    }
                    (1, true, None) | (_, true, _) => {
                        o.cmd(op::REJECT, &[&a, &[reason::NO_ROOM]])?;
                        note(Note::Refused(a, reason::NO_ROOM));
                    }
                    _ => {
                        o.cmd(op::REJECT, &[&a, &[reason::UNKNOWN]])?;
                        note(Note::Refused(a, reason::UNKNOWN));
                    }
                }
            }
            ev::CONN_COMPLETE => {
                let (Some(&status), Some(h), Some(a)) = (d.first(), u16_at(d, 1), addr_at(d, 3))
                else {
                    return Ok(0);
                };
                // a voice link (SCO, type 0) completes with this event too
                // (eSCO with its own): it's the call's, never a data link
                // (emu-bthfp 2026-12-10: a plain SCO call's completion
                // replaced the headset's link and asked to authenticate
                // the voice handle; when the call ended the host thought
                // the headset gone)
                if d.get(9) != Some(&1) {
                    self.made = 2;
                    return Ok(0);
                }
                let Some(i) = self.by_addr(&a) else {
                    self.made = 3;
                    return Ok(0);
                };
                let Some(l) = self.links[i].as_mut() else {
                    return Ok(0);
                };
                l.calls = l.calls.saturating_sub(1);
                l.paged = false;
                self.made = if status == 0 { 0 } else { 4 };
                if status != 0 {
                    // one of two calls crossing: the link it made, or may
                    // yet make, stands (a headset switched on calls in
                    // while this host calls it; until 2026-12-15 the live
                    // link was forgotten here, or its second place kept
                    // for good)
                    if l.handle == 0 && l.calls == 0 {
                        self.links[i] = None;
                        note(Note::Refused(a, status));
                    }
                    return Ok(0);
                }
                let h = h & 0x0FFF;
                // back before its old link was seen to end: that one's over
                if l.handle != 0 && l.handle != h {
                    note(Note::Gone(l.handle, reason::TIMED_OUT));
                }
                l.handle = h;
                l.state = State::Authenticating;
                l.auth_at = self.now;
                l.auth_tries = 1;
                l.key_heard = false;
                note(Note::Connected(h, a));
                o.cmd(op::AUTHENTICATE, &[&h.to_le_bytes()])?;
            }
            ev::KEY_REQUEST => {
                let Some(a) = addr_at(d, 0) else {
                    return Ok(0);
                };
                self.heard_key(&a);
                // A device being paired again starts from a new key.
                match bonds.key(&a) {
                    Some(k) if self.pairing.is_none_or(|p| p.addr != Some(a)) => {
                        o.cmd(op::KEY_REPLY, &[&a, &k])?;
                    }
                    _ => o.cmd(op::KEY_NONE, &[&a])?,
                }
            }
            ev::PIN_REQUEST => {
                let Some(a) = addr_at(d, 0) else {
                    return Ok(0);
                };
                self.heard_key(&a);
                match self.pairing_with(&a) {
                    Some(p) if (1..=16).contains(&p.len) => {
                        o.cmd(op::PIN_REPLY, &[&a, &[p.len], &p.pin])?;
                    }
                    _ => o.cmd(op::PIN_NONE, &[&a])?,
                }
            }
            ev::KEY_NOTIFY => {
                let (Some(a), Some(k), Some(&kind)) = (
                    addr_at(d, 0),
                    d.get(6..22).and_then(|k| <[u8; 16]>::try_from(k).ok()),
                    d.get(22),
                ) else {
                    return Ok(0);
                };
                // Combination keys only (type 0): a unit key (1, 2) is the
                // device's one key for everyone.
                let pairing = self.pairing.is_some_and(|p| p.addr == Some(a));
                if kind == 0 && pairing {
                    bonds.keep(&a, &k);
                    self.pairing = None;
                    note(Note::Bonded(a));
                } else if let Some(i) = self.by_addr(&a)
                    && let Some(l) = self.links[i]
                {
                    o.cmd(
                        op::DISCONNECT,
                        &[&l.handle.to_le_bytes(), &[reason::AUTH_FAILED]],
                    )?;
                    note(Note::Refused(a, reason::AUTH_FAILED));
                }
            }
            ev::AUTH_COMPLETE => {
                let (Some(&status), Some(h)) = (d.first(), u16_at(d, 1)) else {
                    return Ok(0);
                };
                let h = h & 0x0FFF;
                let Some(i) = self.find(h) else {
                    return Ok(0);
                };
                let Some(l) = self.links[i].as_mut() else {
                    return Ok(0);
                };
                if status == 0 && l.state == State::Authenticating {
                    l.state = State::Encrypting;
                    o.cmd(op::ENCRYPT, &[&h.to_le_bytes(), &[1]])?;
                } else {
                    let a = l.addr;
                    // its kept key refused, outside a pairing of it: told
                    // apart, so the caller can pair it again (R1018)
                    let why = if matches!(status, 0x05 | 0x06)
                        && bonds.key(&a).is_some()
                        && self.pairing.is_none_or(|p| p.addr != Some(a))
                    {
                        reason::KEY_REFUSED
                    } else {
                        reason::AUTH_FAILED
                    };
                    o.cmd(op::DISCONNECT, &[&h.to_le_bytes(), &[reason::AUTH_FAILED]])?;
                    note(Note::Refused(a, why));
                }
            }
            ev::ENCRYPTION_CHANGE => {
                let (Some(&status), Some(h), Some(&on)) = (d.first(), u16_at(d, 1), d.get(3))
                else {
                    return Ok(0);
                };
                let h = h & 0x0FFF;
                let Some(i) = self.find(h) else {
                    return Ok(0);
                };
                let Some(l) = self.links[i].as_mut() else {
                    return Ok(0);
                };
                if status == 0 && on == 1 && l.state != State::Authenticating {
                    l.state = State::Secure;
                    note(Note::Secure(h, l.addr));
                } else {
                    // Encryption refused or turned off: no channel may stay.
                    let a = l.addr;
                    l.state = State::Encrypting;
                    o.cmd(op::DISCONNECT, &[&h.to_le_bytes(), &[reason::AUTH_FAILED]])?;
                    note(Note::Refused(a, reason::AUTH_FAILED));
                }
            }
            ev::DISCONN_COMPLETE => {
                let (Some(&status), Some(h), Some(&why)) = (d.first(), u16_at(d, 1), d.get(3))
                else {
                    return Ok(0);
                };
                let h = h & 0x0FFF;
                if status == 0
                    && let Some(i) = self.find(h)
                {
                    self.links[i] = None;
                    note(Note::Gone(h, why));
                }
            }
            _ => {}
        }
        Ok(o.n)
    }
}

/// The link kept awake for sound (R743): its policy, flush timeout and
/// mode changes (Bluetooth 1.2, Vol 2 Part E 7.2 and 7.3).
pub mod link {
    /// Mode Change (Bluetooth 1.2, Vol 2 Part E 7.7.20).
    pub const EV_MODE_CHANGE: u8 = 0x14;
    /// HCI_Exit_Sniff_Mode.
    pub const EXIT_SNIFF: u16 = 0x0804;
    /// HCI_Sniff_Mode (Bluetooth 1.2, Vol 2 Part E 7.2.2).
    pub const SNIFF: u16 = 0x0803;
    /// The link policy while no sound plays (R745): a role switch and
    /// sniff, so a silent headset lets the radio sleep between its wakes.
    pub const POLICY_DOZE: u16 = POLICY_ROLE_SWITCH | 0x0004;
    /// Sniff's parameters while dozing: woken every 250-500 ms (slots of
    /// 0.625 ms), 4 slots listened each wake, 1 more after traffic. A
    /// headset's keys and the next sound's start answer within half a
    /// second; the radio is idle for ~98% of the time otherwise.
    pub const SNIFF_PARAMS: [u16; 4] = [800, 400, 4, 1];
    /// HCI_Write_Link_Policy_Settings.
    pub const WRITE_LINK_POLICY: u16 = 0x080D;
    /// HCI_Flush: the link's pieces waiting in the radio thrown away now
    /// (reported sent by Number Of Completed Packets).
    pub const HCI_FLUSH: u16 = 0x0C08;
    /// HCI_Write_Automatic_Flush_Timeout.
    pub const WRITE_FLUSH_TIMEOUT: u16 = 0x0C28;
    /// The link policy: master-slave switch allowed; hold, sniff and park not.
    pub const POLICY_ROLE_SWITCH: u16 = 0x0001;
    /// The link's automatic flush timeout: 0, never (HCI 7.3.30). A flushed
    /// piece is a hole the listener hears: bta2dp-0021 "much better quality,
    /// but cutting in and out" until R670 stopped flushing, and R743's
    /// 200 ms flush brought the cut-outs back to every OS kit after it
    /// (os-0044, the owner's A50, Wi-Fi off: never 40 ms behind and still
    /// "cutting in and out"). A piece stuck for good is the host's stall
    /// reclaim's (`STALL_US`, R850), not the radio's to throw away.
    pub const FLUSH_SLOTS: u16 = 0;

    /// A Mode Change event's link, mode and interval (slots), if `p` is one
    /// that succeeded.
    pub fn mode_change(p: &[u8]) -> Option<(u16, u8, u16)> {
        match *p {
            [0x04, EV_MODE_CHANGE, _, 0, h0, h1, mode, i0, i1, ..] => Some((
                u16::from_le_bytes([h0, h1]) & 0x0FFF,
                mode,
                u16::from_le_bytes([i0, i1]),
            )),
            _ => None,
        }
    }
    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn a_mode_change_is_read_for_its_link_mode_and_interval() {
            // the headset's link 0x0029 into sniff every 800 slots (500 ms)
            let ev = [0x04, EV_MODE_CHANGE, 6, 0, 0x29, 0x20, 2, 0x20, 0x03];
            assert_eq!(mode_change(&ev), Some((0x029, 2, 800)));
            // back to active
            let ev = [0x04, EV_MODE_CHANGE, 6, 0, 0x29, 0x00, 0, 0, 0];
            assert_eq!(mode_change(&ev), Some((0x029, 0, 0)));
            // a failed change, or another event, is none
            let ev = [0x04, EV_MODE_CHANGE, 6, 0x0C, 0x29, 0x00, 2, 0, 0];
            assert_eq!(mode_change(&ev), None);
            assert_eq!(mode_change(&[0x04, 0x13, 5, 1, 0x29, 0, 1, 0]), None);
        }

        #[test]
        fn dozing_allows_sniff_with_spec_parameters() {
            // R745: sniff (bit 2) on top of the role switch, nothing else
            assert_eq!(POLICY_DOZE, 0b0101);
            let [max, min, attempt, timeout] = SNIFF_PARAMS;
            // the spec: min <= max, even, 0x0002..=0xFFFE; attempt 1..=0x7FFF
            assert!(min <= max && min % 2 == 0 && max % 2 == 0 && min >= 2);
            assert!((1..=0x7FFF).contains(&attempt) && timeout <= 0x7FFF);
            // half a second at most between wakes
            assert_eq!(u32::from(max) * 625 / 1000, 500);
        }

        #[test]
        fn the_links_policy_refuses_sniff_and_never_flushes_music() {
            // role switch only: bit 0; hold (1), sniff (2), park (3) off
            assert_eq!(POLICY_ROLE_SWITCH & 0b1110, 0);
            assert_eq!(POLICY_ROLE_SWITCH & 1, 1);
            // 0: the radio never gives up on a piece of music
            assert_eq!(FLUSH_SLOTS, 0);
        }
    }
}
