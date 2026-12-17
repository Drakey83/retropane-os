//! The radios, as an app asks the OS about them (ADR-0033 R6, R667): the
//! Wireless app names what it wants ([`Ask`], taken by the shell after each
//! event), the OS's radio service does it in its own loop, never blocking
//! the app, and answers with [`Note`]s. An app never holds an address, a
//! link key or the radio: it knows devices by the service's `id`.
//!
//! Windows Mobile's Bluetooth Manager called the Widcomm stack's blocking
//! API from its own thread; here the app is a model the OS feeds, so a
//! search or a pairing never stops the screen.

/// A PIN's most digits (Bluetooth's legacy PIN: 16 bytes).
pub const PIN: usize = 16;

/// A secret an ask carries (a PIN, a passphrase): its bytes as the
/// array, but its `Debug` says only that something is there, so the OS's
/// log line for every ask ("asked {a:?}") never writes it (the Bluetooth
/// PIN went into the card log in full until 2026-12-11).
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Hidden<T>(pub T);

impl<T> core::fmt::Debug for Hidden<T> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str("<hidden>")
    }
}

impl<T> core::ops::Deref for Hidden<T> {
    type Target = T;
    fn deref(&self) -> &T {
        &self.0
    }
}

/// A network's longest passphrase (WPA's 63 characters).
pub const PASS: usize = 63;

/// The oldest ask in `queue` taken, its slot's bytes overwritten first so
/// a passphrase or PIN it carried isn't left behind in the queue (taking
/// an `Option` writes only its tag). Each queue an ask passes through
/// takes it this way: the app's, the shell's, the OS's.
pub fn take_ask(queue: &mut [Option<Ask>]) -> Option<Ask> {
    let first = queue.first_mut()?;
    let a = *first;
    *first = Some(Ask::WifiSave {
        name: [0; 32],
        len: 0,
        pass: Hidden([0; PASS]),
        plen: 0,
        hidden: false,
    });
    core::hint::black_box(&*first);
    *first = None;
    queue.rotate_left(1);
    a
}

/// What an app asks of the radios.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Ask {
    /// Bluetooth on or off (the app's switch).
    Power(bool),
    /// Look for devices in pairing mode; each comes as [`Note::Found`],
    /// then [`Note::SearchDone`]. The radio stays connectable only: the
    /// X51v is never made discoverable.
    Search,
    /// Pair with device `id` (its [`Note::Found`]) using `pin` (the
    /// first `len` bytes).
    Pair {
        /// The service's number for the device.
        id: u8,
        /// The PIN.
        pin: Hidden<[u8; PIN]>,
        /// Its length.
        len: u8,
    },
    /// Stop the search or the pairing under way.
    Stop,
    /// Connect paired device `id` (its [`Note::Found`]): a headset the
    /// OS's sound then plays to (M6); its note comes again, connected,
    /// once its stream runs, or not connected if it didn't answer.
    Connect(u8),
    /// Let paired device `id` go (the sound back to the speaker).
    Disconnect(u8),
    /// Forget paired device `id`: let go if connected, its bond (link key)
    /// removed from the sealed store on the card; [`Note::Forgot`] follows,
    /// then the paired devices left, numbered again.
    Forget(u8),
    /// Paired device `id` shown by `name` (the first `len` bytes) from now
    /// on (Windows Mobile's Display Name): kept with its bond in the sealed
    /// store on the card; its [`Note::Found`] follows with it.
    Rename {
        /// The service's number for the device.
        id: u8,
        /// The name.
        name: [u8; 32],
        /// Its length.
        len: u8,
    },
    /// Paired device `id`'s services turned off ([`BUTTONS_OFF`]; 0: all
    /// on), kept with its bond; its [`Note::Services`] follows.
    Services {
        /// The service's number for the device.
        id: u8,
        /// The services turned off.
        off: u8,
    },
    /// A short sound in the connected headset (the chime), to hear that
    /// the OS's sound goes there.
    TestSound,
    /// Fresh bytes from the OS's generator (a keyboard's PIN).
    Random,
    /// Wi-Fi on or off (the app's switch): on, the OS powers the chip,
    /// listens for networks ([`Note::Net`], then [`Note::ScanDone`]) and
    /// joins the saved one when it hears it.
    WifiPower(bool),
    /// Listen for networks again.
    WifiScan,
    /// Leave the network joined (it stays saved: joined again when the
    /// switch next comes on).
    WifiLeave,
    /// Join network `name` (the first `len` bytes) with `pass` (the first
    /// `plen` bytes; none for an open network), kept sealed on the card
    /// for next time (the app's JOIN, typed on the X51v): it is listened
    /// for and joined when heard; [`Note::WifiJoined`] or
    /// [`Note::WifiRefused`] follows.
    WifiSave {
        /// The network's name.
        name: [u8; 32],
        /// Its length.
        len: u8,
        /// The passphrase.
        pass: Hidden<[u8; PASS]>,
        /// Its length (0: open).
        plen: u8,
        /// A hidden network (added by hand): the OS asks for it by name.
        hidden: bool,
    },
    /// Forget network `name` (the first `len` bytes): left if joined, its
    /// passphrase removed from the card; never joined by itself again.
    WifiForget {
        /// The network's name.
        name: [u8; 32],
        /// Its length.
        len: u8,
    },
    /// Join the saved network again after [`Ask::WifiLeave`]: it is
    /// listened for and joined when heard.
    WifiJoin,
    /// The joined network's details ([`Note::WifiInfo`]), Dell's Network
    /// Info and Config pages.
    WifiInfo,
    /// Renew the address now (Dell's Renew IP).
    WifiRenew,
    /// Ping an address four times (Dell's Ping); [`Note::WifiPinged`]
    /// after each answer.
    WifiPing([u8; 4]),
    /// Check the connection (the owner, 2026-12-11): the router pinged, a
    /// name looked up, the internet pinged; [`Note::WifiChecked`] follows.
    WifiCheck,
    /// Network `name`'s address and name servers (Windows Mobile's IP
    /// Address and Name Servers): kept for it, taken at once if it is
    /// joined (it is joined again).
    WifiAddress {
        /// The network's name.
        name: [u8; 32],
        /// Its length.
        len: u8,
        /// The settings.
        set: WifiAddress,
    },
    /// Network `name`'s settings, for its page: [`Note::WifiAddress`].
    WifiAddressOf {
        /// The network's name.
        name: [u8; 32],
        /// Its length.
        len: u8,
    },
    /// The owner's answer to [`Note::FileOffered`]: keep the file, or not
    /// (R677).
    FileAnswer(bool),
    /// Wi-Fi's power save set to this and kept (`None`: only told), then
    /// told by [`Note::WifiDoze`] (Dell's Power, wireless.md "Power save").
    WifiDoze(Option<Doze>),
}

/// Wi-Fi's power save (Dell's Power tab: Auto, On, Off).
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Doze {
    /// Dozing after 2 s with nothing sent; awake while the OS's own
    /// exchanges run.
    #[default]
    Auto,
    /// Dozing whenever joined.
    On,
    /// Never dozing.
    Off,
}

impl Doze {
    /// The byte kept on the card.
    #[must_use]
    pub const fn byte(self) -> u8 {
        self as u8
    }

    /// The setting a kept byte names (anything else: the default).
    #[must_use]
    pub const fn of(b: u8) -> Self {
        match b {
            1 => Doze::On,
            2 => Doze::Off,
            _ => Doze::Auto,
        }
    }

    /// The next a tap steps to.
    #[must_use]
    pub const fn next(self) -> Self {
        match self {
            Doze::Auto => Doze::On,
            Doze::On => Doze::Off,
            Doze::Off => Doze::Auto,
        }
    }
}

/// An ask as the run log writes it: a network's name as text, never its
/// password or a PIN (R690: the derived form wrote a name as 32 numbers and
/// took 8 KB of the shell with the arrays' printers).
impl core::fmt::Debug for Ask {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        fn name(n: &[u8; 32], len: u8) -> &str {
            core::str::from_utf8(&n[..usize::from(len).min(32)]).unwrap_or("(not text)")
        }
        match *self {
            Ask::Power(on) => write!(f, "Power({on})"),
            Ask::Search => f.write_str("Search"),
            Ask::Pair { id, len, .. } => write!(f, "Pair({id}, a {len}-digit PIN)"),
            Ask::Stop => f.write_str("Stop"),
            Ask::Connect(i) => write!(f, "Connect({i})"),
            Ask::Disconnect(i) => write!(f, "Disconnect({i})"),
            Ask::Forget(i) => write!(f, "Forget({i})"),
            Ask::Rename { id, name: n, len } => write!(f, "Rename({id}, \"{}\")", name(&n, len)),
            Ask::Services { id, off } => write!(f, "Services({id}, off {off:#04x})"),
            Ask::TestSound => f.write_str("TestSound"),
            Ask::Random => f.write_str("Random"),
            Ask::WifiPower(on) => write!(f, "WifiPower({on})"),
            Ask::WifiScan => f.write_str("WifiScan"),
            Ask::WifiLeave => f.write_str("WifiLeave"),
            Ask::WifiSave {
                name: n,
                len,
                plen,
                hidden,
                ..
            } => write!(
                f,
                "WifiSave(\"{}\", a {plen}-character password{})",
                name(&n, len),
                if hidden { ", hidden" } else { "" }
            ),
            Ask::WifiForget { name: n, len } => write!(f, "WifiForget(\"{}\")", name(&n, len)),
            Ask::WifiJoin => f.write_str("WifiJoin"),
            Ask::WifiInfo => f.write_str("WifiInfo"),
            Ask::WifiRenew => f.write_str("WifiRenew"),
            Ask::WifiPing([a, b, c, d]) => write!(f, "WifiPing({a}.{b}.{c}.{d})"),
            Ask::WifiCheck => f.write_str("WifiCheck"),
            Ask::WifiAddress { name: n, len, set } => write!(
                f,
                "WifiAddress(\"{}\", {})",
                name(&n, len),
                if set.by_hand {
                    "set by hand"
                } else {
                    "by DHCP"
                }
            ),
            Ask::WifiAddressOf { name: n, len } => {
                write!(f, "WifiAddressOf(\"{}\")", name(&n, len))
            }
            Ask::FileAnswer(yes) => write!(f, "FileAnswer({yes})"),
            Ask::WifiDoze(d) => write!(f, "WifiDoze({d:?})"),
        }
    }
}

/// The longest file name a [`Note::FileOffered`] carries (a longer one is
/// cut, its end kept: the extension says what it is).
pub const FILE_NAME: usize = 48;

/// A headset's buttons left alone by the player ([`Ask::Services`]).
pub const BUTTONS_OFF: u8 = 1;

/// A proxy's longest host name.
pub const PROXY_HOST: usize = 63;

/// A network's web proxy (Connections; kept per network): its host, none
/// when empty, and port.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct WifiProxy {
    /// The host's name or dotted address (`[..len]`).
    pub host: [u8; PROXY_HOST],
    /// The host's length (0: no proxy).
    pub len: u8,
    /// Its port.
    pub port: u16,
}

impl Default for WifiProxy {
    fn default() -> Self {
        Self {
            host: [0; PROXY_HOST],
            len: 0,
            port: 0,
        }
    }
}

impl WifiProxy {
    /// The host (empty: no proxy).
    #[must_use]
    pub fn host(&self) -> &[u8] {
        &self.host[..usize::from(self.len).min(PROXY_HOST)]
    }
}

/// A network's address and name servers (Windows Mobile's Network
/// Adapters page; ours kept per network). An address of zeros is none: no
/// gateway, or the server's name server.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct WifiAddress {
    /// The address set by hand (else by DHCP).
    pub by_hand: bool,
    /// The address.
    pub addr: [u8; 4],
    /// The subnet mask.
    pub mask: [u8; 4],
    /// The gateway.
    pub router: [u8; 4],
    /// The name servers (by hand on a DHCP network too).
    pub dns: [[u8; 4]; 2],
    /// Its web proxy (Connections).
    pub proxy: WifiProxy,
}

/// The joined network's details.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct WifiInfo {
    /// This X51v's Wi-Fi address (MAC).
    pub mac: [u8; 6],
    /// The access point's (BSSID).
    pub bssid: [u8; 6],
    /// The subnet mask.
    pub mask: [u8; 4],
    /// The router (default gateway); zeros: none named.
    pub router: [u8; 4],
    /// The name servers; zeros: none.
    pub dns: [[u8; 4]; 2],
    /// The channel.
    pub channel: u8,
    /// The signal when joined (dBm; 0: not known).
    pub dbm: i8,
    /// The network's fastest rate this X51v can use (Mbit/s x 2, as
    /// 802.11 counts: 22 is 11 Mbit/s).
    pub rate: u8,
    /// The lease's length and what is left of it (s).
    pub lease: u32,
    /// Seconds left.
    pub left: u32,
    /// Frames sent, received and delivered, dropped, refused by the air.
    pub sent: u32,
    /// Received.
    pub got: u32,
    /// Dropped.
    pub dropped: u32,
    /// Refused by the air.
    pub refused: u32,
    /// The firmware the chip runs, its revision as its image names it
    /// ("Rev 1.10.7.0"), zero-padded; empty if the image names none.
    pub firmware: [u8; 16],
}

/// Why a join didn't begin.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum WifiWhy {
    /// The network said no to the password (WPA2's handshake never
    /// finished; WPA3's check failed): not tried again until asked.
    WrongPassword,
    /// The passphrase didn't make a key (wrong length or characters).
    Passphrase,
    /// The network's security isn't one this X51v joins.
    Unsupported,
    /// The card refused the saved file.
    NotKept,
    /// No key on the card to seal it with.
    NoKey,
    /// The address set by hand is another device's: not taken.
    Clash,
    /// The battery is low off the dock: Wi-Fi stays off until it is docked
    /// or charged (`rp_wifi::low`).
    LowBattery,
}

/// One echo of a ping.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Echo {
    /// Not sent yet, or waiting.
    Waiting,
    /// Answered in this many ms.
    Ms(u16),
    /// No answer in a second.
    NoAnswer,
    /// Not sent: nothing on the way answered (no route).
    NoRoute,
}

/// One question of the connection check.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Hop {
    /// Answered in this many ms.
    Ms(u16),
    /// No answer.
    NoAnswer,
    /// Not asked: an earlier one failed.
    Skipped,
}

/// A network's lock, as its beacon names it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Lock {
    /// None.
    Open,
    /// WEP.
    Wep,
    /// WPA (TKIP).
    Wpa,
    /// WPA2-Personal.
    Wpa2,
    /// WPA3-Personal (or a WPA2/WPA3 network, joined by WPA3).
    Wpa3,
    /// Another RSN network (an account sign-in, other ciphers).
    Other,
}

/// A device's kind as the radio service reads its class.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    /// A keyboard.
    Keyboard,
    /// A mouse or other pointer.
    Mouse,
    /// A game controller.
    Controller,
    /// Headphones or a headset.
    Headset,
    /// Anything else.
    Other,
}

/// What the radios tell an app.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Note {
    /// Paired device `id`'s services turned off ([`BUTTONS_OFF`]), as its
    /// bond keeps them.
    Services {
        /// The service's number for the device.
        id: u8,
        /// The services turned off.
        off: u8,
    },
    /// The radios as they are now.
    Radios {
        /// Wi-Fi on.
        wifi: bool,
        /// Bluetooth on.
        bt: bool,
    },
    /// A device found, or one already paired.
    Found {
        /// The service's number for it.
        id: u8,
        /// Its name (the first `len` bytes; empty while unknown).
        name: [u8; 32],
        /// The name's length.
        len: u8,
        /// Its kind.
        kind: Kind,
        /// Paired already.
        paired: bool,
        /// Connected now.
        connected: bool,
    },
    /// The search ended.
    SearchDone,
    /// Fresh bytes from the generator (asked by [`Ask::Random`]).
    Random([u8; 32]),
    /// The pairing asked: bonded (the bond kept, sealed, on the card).
    Paired,
    /// The device refused the PIN.
    WrongPin,
    /// The device stopped answering.
    TimedOut,
    /// A network heard (one access point's beacon or probe answer).
    Net {
        /// Its name (the first `len` bytes).
        name: [u8; 32],
        /// The name's length.
        len: u8,
        /// Its signal in dBm.
        dbm: i8,
        /// Its lock.
        lock: Lock,
        /// Whether it lets an 802.11b device join (its basic rates).
        b_joins: bool,
        /// It is the network saved on this X51v.
        saved: bool,
    },
    /// The scan heard every channel.
    ScanDone,
    /// The saved network is joined and this X51v has its address.
    WifiJoined {
        /// Its name (the first `len` bytes).
        name: [u8; 32],
        /// The name's length.
        len: u8,
        /// The address the network gave.
        addr: [u8; 4],
    },
    /// Wi-Fi is no longer joined (left, out of range, or refused).
    WifiLeft,
    /// A join refused before it began: why, in the app's words.
    WifiRefused(WifiWhy),
    /// The joined network's details (Dell's WLAN Utility's Network Info
    /// and Config, Windows Mobile's adapter settings): told on joining
    /// and on [`Ask::WifiInfo`].
    WifiInfo(WifiInfo),
    /// A network's address and name servers ([`Ask::WifiAddressOf`]).
    WifiAddress(WifiAddress),
    /// Wi-Fi's power save as kept ([`Ask::WifiDoze`]).
    WifiDoze(Doze),
    /// A ping's answers so far ([`Ask::WifiPing`]); `done` once all four
    /// are in.
    WifiPinged {
        /// Each echo's answer.
        replies: [Echo; 4],
        /// All four in.
        done: bool,
    },
    /// The connection check's answers ([`Ask::WifiCheck`]).
    WifiChecked {
        /// The router's ping.
        router: Hop,
        /// A name looked up through the network's name server.
        lookup: Hop,
        /// The internet's ping (the name's address).
        internet: Hop,
    },
    /// A paired device forgotten ([`Ask::Forget`]): the paired rows shown
    /// are dropped, and the ones left come again as [`Note::Found`].
    Forgot,
    /// A paired phone or PC offers a file (R677): the owner is asked,
    /// [`Ask::FileAnswer`]; 30 s with no answer is a no.
    FileOffered {
        /// The sender's name (the first `from_len` bytes).
        from: [u8; 32],
        /// Its length.
        from_len: u8,
        /// The file's name (the first `name_len` bytes, cut at
        /// [`FILE_NAME`] keeping its end).
        name: [u8; FILE_NAME],
        /// Its length.
        name_len: u8,
        /// Its bytes, if the sender said (0: not said).
        len: u32,
    },
    /// The file offered is over: kept in the shared Bluetooth folder, or
    /// not (declined, no answer, or the transfer broke).
    FileDone {
        /// Kept whole.
        kept: bool,
    },
    /// The connected Bluetooth link's signal strength moved: 0 to 100
    /// (the radio service reads it once a second while a device is
    /// connected; told when it moves by 3 or more).
    BtSignal {
        /// The percent.
        percent: u8,
    },
}

/// Wi-Fi as Today's Wireless card shows it (R665).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum WifiNow {
    /// The radio off.
    Off,
    /// On, not joined: looking, joining or resting between tries.
    Looking,
    /// Joined.
    Joined {
        /// The network's name (the first `len` bytes).
        name: [u8; 32],
        /// The name's length.
        len: u8,
        /// The address it gave.
        addr: [u8; 4],
    },
}

/// Bluetooth as Today's Wireless card shows it (R665).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum BtNow {
    /// The radio off.
    Off,
    /// On, nothing connected.
    On,
    /// A device connected.
    Connected {
        /// Its name (the first `len` bytes).
        name: [u8; 32],
        /// The name's length.
        len: u8,
    },
}

/// Both radios now, as the OS hands them to the shell each pass.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Now {
    /// Wi-Fi.
    pub wifi: WifiNow,
    /// Bluetooth.
    pub bt: BtNow,
}

impl Now {
    /// Both off (the start).
    pub const OFF: Self = Self {
        wifi: WifiNow::Off,
        bt: BtNow::Off,
    };
}
