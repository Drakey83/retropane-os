//! OBEX over RFCOMM: Object Push (OPP) and File Transfer (FTP) servers
//! (R677; docs/hw/bluetooth.md "File transfer").
//!
//! What the others do (read 2026-12-11): BlueZ's obexd checks only that a
//! name has no `/` and lets a paired device browse its root freely;
//! Android refuses a push with no Length or no name, checks the type
//! against an accept-list, asks the user (no answer is a no) and has no
//! FTP at all; Windows Mobile's Widcomm on the X51v offers Object Push
//! only. Ours, per part:
//! - **One codec** ([`request`], [`Out`]): every length checked against
//!   the packet, every header's form taken from its ID's top two bits, a
//!   packet longer than [`MAX_PACKET`] refused before a byte of it is kept.
//! - **Names safe on FAT** ([`Name::from_utf16`]): UTF-16 with unpaired
//!   surrogates refused, then none of `/ \ : * ? " < > |`, no control
//!   characters, not `.` or `..`, no trailing dot or space, none of DOS's
//!   reserved device names, at most 255 bytes.
//! - **Asked first** ([`Event::Offer`]): a push waits for the owner's
//!   answer ([`Server::decide`]); declined, the session's later pushes are
//!   refused (Android's rule).
//! - **Space checked first**: a Length past the free space refused before
//!   a byte is written; a transfer cut short leaves no partial file.
//! - **Storage follows the install**: everything through [`Files`], so
//!   neither the protocol nor its tests assume a card.
//! - **Streams**: a body goes to the file as it arrives; a Get and a
//!   folder's listing go out a packet at a time.

/// The largest packet this side takes (and offers in Connect): 8 KiB, an
/// OBEX packet's round trip spread over twelve RFCOMM frames (R677's
/// device step measures it against smaller and larger).
pub const MAX_PACKET: usize = 8192;
/// The smallest packet OBEX allows a peer to ask for.
pub const MIN_PACKET: usize = 255;
/// How deep a folder may be (from the shared root).
pub const DEPTH: usize = 8;
/// A name's longest form in UTF-8 (FAT's long names).
pub const NAME: usize = 255;

/// File Transfer's Target (and Who) UUID.
pub const FTP_TARGET: [u8; 16] = [
    0xF9, 0xEC, 0x7B, 0xC4, 0x95, 0x3C, 0x11, 0xD2, 0x98, 0x4E, 0x52, 0x54, 0x00, 0xDC, 0x9E, 0x09,
];

/// Request opcodes (the final bit, 0x80, added where it applies).
pub mod op {
    /// Connect (always final).
    pub const CONNECT: u8 = 0x80;
    /// Disconnect (always final).
    pub const DISCONNECT: u8 = 0x81;
    /// Put.
    pub const PUT: u8 = 0x02;
    /// Get.
    pub const GET: u8 = 0x03;
    /// SetPath (always final).
    pub const SETPATH: u8 = 0x85;
    /// Action (copy, move).
    pub const ACTION: u8 = 0x06;
    /// Abort (always final).
    pub const ABORT: u8 = 0xFF;
}

/// Response codes (final bit set).
pub mod rsp {
    /// Continue.
    pub const CONTINUE: u8 = 0x90;
    /// OK, success.
    pub const OK: u8 = 0xA0;
    /// Bad Request.
    pub const BAD_REQUEST: u8 = 0xC0;
    /// Unauthorized.
    pub const UNAUTHORIZED: u8 = 0xC1;
    /// Forbidden.
    pub const FORBIDDEN: u8 = 0xC3;
    /// Not Found.
    pub const NOT_FOUND: u8 = 0xC4;
    /// Not Acceptable.
    pub const NOT_ACCEPTABLE: u8 = 0xC6;
    /// Conflict.
    pub const CONFLICT: u8 = 0xC9;
    /// Length Required.
    pub const LENGTH_REQUIRED: u8 = 0xCB;
    /// Request Entity Too Large.
    pub const TOO_LARGE: u8 = 0xCD;
    /// Unsupported Media Type.
    pub const UNSUPPORTED: u8 = 0xCF;
    /// Internal Server Error.
    pub const INTERNAL: u8 = 0xD0;
    /// Not Implemented.
    pub const NOT_IMPLEMENTED: u8 = 0xD1;
    /// Service Unavailable.
    pub const UNAVAILABLE: u8 = 0xD3;
    /// Database Full.
    pub const FULL: u8 = 0xE0;
}

/// Header IDs (the top two bits are the form: 00 text, 01 bytes, 10 one
/// byte, 11 four bytes).
pub mod hdr {
    /// Name (text).
    pub const NAME: u8 = 0x01;
    /// DestName (text).
    pub const DEST_NAME: u8 = 0x15;
    /// Type (bytes, ASCII ending in a zero).
    pub const TYPE: u8 = 0x42;
    /// Target (bytes).
    pub const TARGET: u8 = 0x46;
    /// Body (bytes).
    pub const BODY: u8 = 0x48;
    /// End of Body (bytes).
    pub const END_OF_BODY: u8 = 0x49;
    /// Who (bytes).
    pub const WHO: u8 = 0x4A;
    /// Action ID (one byte).
    pub const ACTION_ID: u8 = 0x94;
    /// Length (four bytes).
    pub const LENGTH: u8 = 0xC3;
    /// Connection ID (four bytes).
    pub const CONNECTION_ID: u8 = 0xCB;
}

/// Why a packet or a name was refused, as its response code.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Refused(pub u8);

/// A name: UTF-8, safe on FAT, at most [`NAME`] bytes.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Name {
    bytes: [u8; NAME],
    len: u8,
}

impl core::fmt::Debug for Name {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(f, "{:?}", core::str::from_utf8(self.get()).unwrap_or("?"))
    }
}

/// DOS's reserved device names (any case, with or without an extension).
const RESERVED: [&[u8]; 4] = [b"CON", b"PRN", b"AUX", b"NUL"];

impl Name {
    /// No name.
    pub const EMPTY: Self = Self {
        bytes: [0; NAME],
        len: 0,
    };

    /// The name's bytes.
    #[must_use]
    pub fn get(&self) -> &[u8] {
        &self.bytes[..usize::from(self.len)]
    }

    /// A name from UTF-8 `s`, checked as [`Self::from_utf16`] checks.
    ///
    /// # Errors
    /// Bad Request if it isn't a safe name.
    pub fn new(s: &[u8]) -> Result<Self, Refused> {
        if s.len() > NAME || core::str::from_utf8(s).is_err() {
            return Err(Refused(rsp::BAD_REQUEST));
        }
        let mut n = Self::EMPTY;
        n.bytes[..s.len()].copy_from_slice(s);
        n.len = s.len() as u8;
        if n.safe() {
            Ok(n)
        } else {
            Err(Refused(rsp::BAD_REQUEST))
        }
    }

    /// A name from an OBEX text header's bytes (UTF-16 big-endian, a
    /// trailing zero allowed), checked safe.
    ///
    /// # Errors
    /// Bad Request for an odd length, an unpaired surrogate, a name too
    /// long or not safe.
    pub fn from_utf16(b: &[u8]) -> Result<Self, Refused> {
        let bad = Err(Refused(rsp::BAD_REQUEST));
        if !b.len().is_multiple_of(2) {
            return bad;
        }
        let mut units = b.as_chunks::<2>().0.iter().map(|c| u16::from_be_bytes(*c));
        let mut n = Self::EMPTY;
        let mut k = 0usize;
        while let Some(u) = units.next() {
            if u == 0 {
                // the terminator: nothing may follow it
                if units.next().is_some() {
                    return bad;
                }
                break;
            }
            let c = match u {
                0xD800..=0xDBFF => {
                    let Some(lo @ 0xDC00..=0xDFFF) = units.next() else {
                        return bad;
                    };
                    0x10000 + ((u32::from(u) - 0xD800) << 10) + (u32::from(lo) - 0xDC00)
                }
                0xDC00..=0xDFFF => return bad,
                _ => u32::from(u),
            };
            let Some(ch) = char::from_u32(c) else {
                return bad;
            };
            let w = ch.len_utf8();
            if k + w > NAME {
                return bad;
            }
            ch.encode_utf8(&mut n.bytes[k..k + w]);
            k += w;
        }
        n.len = k as u8;
        if n.safe() { Ok(n) } else { bad }
    }

    /// The name as UTF-16 big-endian with its terminator, into `out`: the
    /// bytes written, or `None` without room.
    #[must_use]
    pub fn to_utf16(&self, out: &mut [u8]) -> Option<usize> {
        let s = core::str::from_utf8(self.get()).ok()?;
        let mut k = 0;
        let mut buf = [0u16; 2];
        for ch in s.chars() {
            for u in ch.encode_utf16(&mut buf).iter() {
                out.get_mut(k..k + 2)?.copy_from_slice(&u.to_be_bytes());
                k += 2;
            }
        }
        out.get_mut(k..k + 2)?.copy_from_slice(&[0, 0]);
        Some(k + 2)
    }

    /// Safe on FAT and as one path element.
    fn safe(&self) -> bool {
        let s = self.get();
        if s.is_empty() || s == b"." || s == b".." {
            return false;
        }
        if s.iter()
            .any(|&c| c < 0x20 || c == 0x7F || b"/\\:*?\"<>|".contains(&c))
        {
            return false;
        }
        if matches!(s.last(), Some(b'.' | b' ')) {
            return false;
        }
        // DOS's device names, with or without an extension
        let stem = s.split(|&c| c == b'.').next().unwrap_or(s);
        let up = |a: &[u8], b: &[u8]| a.eq_ignore_ascii_case(b);
        if RESERVED.iter().any(|r| up(stem, r)) {
            return false;
        }
        if stem.len() == 4
            && (up(&stem[..3], b"COM") || up(&stem[..3], b"LPT"))
            && (b'1'..=b'9').contains(&stem[3])
        {
            return false;
        }
        true
    }

    /// "stem (k).ext": the name a push takes when its own is taken.
    #[must_use]
    pub fn numbered(&self, k: u8) -> Option<Self> {
        let s = self.get();
        let dot = s.iter().rposition(|&c| c == b'.').filter(|&d| d > 0);
        let (stem, ext) = dot.map_or((s, &b""[..]), |d| (&s[..d], &s[d..]));
        let mut t = [0u8; 8];
        let mut m = 0;
        t[m] = b' ';
        t[m + 1] = b'(';
        m += 2;
        if k >= 10 {
            t[m] = b'0' + k / 10;
            m += 1;
        }
        t[m] = b'0' + k % 10;
        t[m + 1] = b')';
        m += 2;
        let n = stem.len() + m + ext.len();
        if n > NAME {
            return None;
        }
        let mut out = Self::EMPTY;
        out.bytes[..stem.len()].copy_from_slice(stem);
        out.bytes[stem.len()..stem.len() + m].copy_from_slice(&t[..m]);
        out.bytes[stem.len() + m..n].copy_from_slice(ext);
        out.len = n as u8;
        Some(out)
    }
}

/// A folder under the shared root: its names from the root down.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Dir {
    names: [Name; DEPTH],
    depth: u8,
}

impl Dir {
    /// The shared root.
    pub const ROOT: Self = Self {
        names: [Name::EMPTY; DEPTH],
        depth: 0,
    };

    /// The names from the root down.
    #[must_use]
    pub fn names(&self) -> &[Name] {
        &self.names[..usize::from(self.depth)]
    }

    /// At the root.
    #[must_use]
    pub const fn is_root(&self) -> bool {
        self.depth == 0
    }

    /// As deep as a path goes ([`DEPTH`]).
    #[must_use]
    pub const fn full(&self) -> bool {
        self.depth as usize == DEPTH
    }

    /// Into `name`, in place (`false` past [`DEPTH`]). The server changes
    /// its folders in place: a path is 2 KB, and each copy of one was a
    /// stack frame that size on the X51v.
    pub fn push(&mut self, name: Name) -> bool {
        let d = usize::from(self.depth);
        if d == DEPTH {
            return false;
        }
        self.names[d] = name;
        self.depth += 1;
        true
    }

    /// Up one, in place (`false` at the root).
    pub fn pop(&mut self) -> bool {
        let Some(d) = self.depth.checked_sub(1) else {
            return false;
        };
        self.names[usize::from(d)] = Name::EMPTY;
        self.depth = d;
        true
    }

    /// Into `name`, as a new path (`None` past [`DEPTH`]).
    #[must_use]
    pub fn child(&self, name: Name) -> Option<Self> {
        let mut out = *self;
        out.push(name).then_some(out)
    }

    /// Up one, as a new path (`None` at the root).
    #[must_use]
    pub fn up(&self) -> Option<Self> {
        let mut out = *self;
        out.pop().then_some(out)
    }
}

/// A DestName (`a/b/c`, relative to `from`, or from the root when it
/// starts with `/`) as its folder and name: `.` stays, `..` goes up and
/// never past the root (BlueZ's rule), every element a safe name.
#[must_use]
pub fn resolve(from: &Dir, path: &[u8]) -> Option<(Dir, Name)> {
    let mut d = Dir::ROOT;
    resolve_into(&mut d, from, path).map(|n| (d, n))
}

/// [`resolve`] with the folder written into `d` in place (no path made on
/// the stack: the server's way); `d` is left as it got when `None`.
pub fn resolve_into(d: &mut Dir, from: &Dir, path: &[u8]) -> Option<Name> {
    if path.first() == Some(&b'/') {
        d.names = [Name::EMPTY; DEPTH];
        d.depth = 0;
    } else {
        d.clone_from(from);
    }
    let parts: [Option<&[u8]>; DEPTH + 2] = {
        let mut a = [None; DEPTH + 2];
        let mut k = 0;
        for p in path.split(|&c| c == b'/') {
            if p.is_empty() || p == b"." {
                continue;
            }
            *a.get_mut(k)? = Some(p);
            k += 1;
        }
        a
    };
    let n = parts.iter().flatten().count();
    let (last, folders) = (parts[n.checked_sub(1)?]?, &parts[..n - 1]);
    for p in folders.iter().flatten() {
        let ok = if *p == b".." {
            d.pop()
        } else {
            d.push(Name::new(p).ok()?)
        };
        if !ok {
            return None;
        }
    }
    if last == b".." {
        return None;
    }
    Name::new(last).ok()
}

/// What one folder entry is.
#[derive(Clone, Copy, Debug)]
pub struct Entry {
    /// Its name.
    pub name: Name,
    /// A folder.
    pub folder: bool,
    /// Its size in bytes (files).
    pub size: u32,
    /// When it last changed: year, month, day, hour, minute, second (UTC).
    pub modified: Option<(u16, u8, u8, u8, u8, u8)>,
}

/// Why storage refused.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Fail {
    /// Not there.
    NotFound,
    /// Already there (a folder where a file was asked, or the reverse).
    Exists,
    /// No room.
    Full,
    /// A folder with something in it.
    NotEmpty,
    /// The storage failed.
    Io,
}

impl Fail {
    const fn code(self) -> u8 {
        match self {
            Self::NotFound => rsp::NOT_FOUND,
            Self::Exists | Self::NotEmpty => rsp::CONFLICT,
            Self::Full => rsp::FULL,
            Self::Io => rsp::INTERNAL,
        }
    }
}

/// No storage: every request refused (a caller with no file system at
/// hand, such as the radio's start, where no session is open).
pub struct NoFiles;

impl Files for NoFiles {
    fn entry(&mut self, _: &Dir, _: u32) -> Option<Entry> {
        None
    }
    fn kind(&mut self, _: &Dir, _: &Name) -> Option<bool> {
        None
    }
    fn make_dir(&mut self, _: &Dir, _: &Name) -> Result<(), Fail> {
        Err(Fail::Io)
    }
    fn free(&mut self) -> u64 {
        0
    }
    fn create(&mut self, _: &Dir, _: &Name, _: Option<u32>) -> Result<(), Fail> {
        Err(Fail::Io)
    }
    fn write(&mut self, _: &[u8]) -> Result<(), Fail> {
        Err(Fail::Io)
    }
    fn finish(&mut self) -> Result<(), Fail> {
        Err(Fail::Io)
    }
    fn discard(&mut self) {}
    fn open(&mut self, _: &Dir, _: &Name) -> Result<u32, Fail> {
        Err(Fail::Io)
    }
    fn read(&mut self, _: u32, _: &mut [u8]) -> Result<usize, Fail> {
        Err(Fail::Io)
    }
    fn remove(&mut self, _: &Dir, _: &Name) -> Result<(), Fail> {
        Err(Fail::Io)
    }
    fn rename(&mut self, _: &Dir, _: &Name, _: &Dir, _: &Name) -> Result<(), Fail> {
        Err(Fail::Io)
    }
    fn copy(&mut self, _: &Dir, _: &Name, _: &Dir, _: &Name) -> Result<(), Fail> {
        Err(Fail::Io)
    }
}

/// The shared folder's storage (the OS's: the card it runs from, or the
/// flash store; the tests': memory). One file is written at a time.
pub trait Files {
    /// Entry `k` of `dir` (in any fixed order), `None` past the last.
    fn entry(&mut self, dir: &Dir, k: u32) -> Option<Entry>;
    /// Whether `name` in `dir` is a folder (`Some(true)`), a file
    /// (`Some(false)`) or not there.
    fn kind(&mut self, dir: &Dir, name: &Name) -> Option<bool>;
    /// Makes folder `name` in `dir`.
    ///
    /// # Errors
    /// The storage's.
    fn make_dir(&mut self, dir: &Dir, name: &Name) -> Result<(), Fail>;
    /// Bytes free.
    fn free(&mut self) -> u64;
    /// Whether a new file of `len` bytes can be written now: checked
    /// before the owner is asked, so a file that can't be kept is refused
    /// first (audit C118). A storage that writes a file into one free run
    /// answers by that search.
    fn fits(&mut self, len: u64) -> bool {
        len <= self.free()
    }
    /// Whether a file's size must be known before it is written (the
    /// OS's card writes a file into one free run found first): a push with
    /// no Length is then refused before the owner is asked (Android's
    /// rule for every push).
    fn needs_length(&self) -> bool {
        false
    }
    /// Starts writing file `name` in `dir` (replacing one there), `len`
    /// bytes long if the sender said.
    ///
    /// # Errors
    /// The storage's.
    fn create(&mut self, dir: &Dir, name: &Name, len: Option<u32>) -> Result<(), Fail>;
    /// More of the file being written.
    ///
    /// # Errors
    /// The storage's.
    fn write(&mut self, bytes: &[u8]) -> Result<(), Fail>;
    /// The file being written, kept.
    ///
    /// # Errors
    /// The storage's.
    fn finish(&mut self) -> Result<(), Fail>;
    /// The file being written, thrown away (nothing of it left).
    fn discard(&mut self);
    /// Opens file `name` in `dir` to read: its length.
    ///
    /// # Errors
    /// The storage's.
    fn open(&mut self, dir: &Dir, name: &Name) -> Result<u32, Fail>;
    /// Reads the open file from `at` into `out`: the bytes read.
    ///
    /// # Errors
    /// The storage's.
    fn read(&mut self, at: u32, out: &mut [u8]) -> Result<usize, Fail>;
    /// Removes `name` from `dir` (a folder only if empty).
    ///
    /// # Errors
    /// The storage's.
    fn remove(&mut self, dir: &Dir, name: &Name) -> Result<(), Fail>;
    /// Moves (renames) `name` in `dir` to `to_name` in `to`.
    ///
    /// # Errors
    /// The storage's.
    fn rename(&mut self, dir: &Dir, name: &Name, to: &Dir, to_name: &Name) -> Result<(), Fail>;
    /// Copies file `name` in `dir` to `to_name` in `to`.
    ///
    /// # Errors
    /// The storage's.
    fn copy(&mut self, dir: &Dir, name: &Name, to: &Dir, to_name: &Name) -> Result<(), Fail>;
}

/// A request's headers (the ones these servers read; others passed over).
#[derive(Clone, Copy, Default, Debug)]
pub struct Headers<'a> {
    /// Name's UTF-16 bytes (an empty one is "the root" to SetPath).
    pub name: Option<&'a [u8]>,
    /// DestName's UTF-16 bytes.
    pub dest: Option<&'a [u8]>,
    /// Type's bytes (its zero dropped).
    pub ty: Option<&'a [u8]>,
    /// Target.
    pub target: Option<&'a [u8]>,
    /// Body.
    pub body: Option<&'a [u8]>,
    /// End of Body.
    pub end: Option<&'a [u8]>,
    /// Length.
    pub length: Option<u32>,
    /// Connection ID.
    pub conn: Option<u32>,
    /// Action ID.
    pub action: Option<u8>,
}

/// A request: its opcode (final bit kept), Connect's or SetPath's fields,
/// its headers.
#[derive(Clone, Copy, Debug)]
pub struct Request<'a> {
    /// The opcode.
    pub op: u8,
    /// Connect: the peer's largest packet.
    pub max: Option<u16>,
    /// SetPath: its flags.
    pub flags: u8,
    /// The headers.
    pub h: Headers<'a>,
}

/// One whole packet read as a request.
///
/// # Errors
/// Bad Request for a packet whose length or any header's length disagrees
/// with its bytes.
pub fn request(p: &[u8]) -> Result<Request<'_>, Refused> {
    let bad = Refused(rsp::BAD_REQUEST);
    if p.len() < 3 || usize::from(u16::from_be_bytes([p[1], p[2]])) != p.len() {
        return Err(bad);
    }
    let op = p[0];
    let (max, flags, at) = match op {
        op::CONNECT => {
            let b = p.get(3..7).ok_or(bad)?;
            let m = u16::from_be_bytes([b[2], b[3]]);
            if usize::from(m) < MIN_PACKET {
                return Err(bad);
            }
            (Some(m), 0, 7)
        }
        op::SETPATH => {
            let b = p.get(3..5).ok_or(bad)?;
            (None, b[0], 5)
        }
        _ => (None, 0, 3),
    };
    Ok(Request {
        op,
        max,
        flags,
        h: headers(&p[at..])?,
    })
}

/// A packet's headers.
///
/// # Errors
/// Bad Request when a header's length runs past the bytes, or one is
/// given twice.
pub fn headers(mut b: &[u8]) -> Result<Headers<'_>, Refused> {
    let bad = Refused(rsp::BAD_REQUEST);
    let mut h = Headers::default();
    while let Some(&id) = b.first() {
        let (len, value): (usize, &[u8]) = match id >> 6 {
            0 | 1 => {
                let l = usize::from(u16::from_be_bytes([
                    *b.get(1).ok_or(bad)?,
                    *b.get(2).ok_or(bad)?,
                ]));
                if l < 3 {
                    return Err(bad);
                }
                (l, b.get(3..l).ok_or(bad)?)
            }
            2 => (2, b.get(1..2).ok_or(bad)?),
            _ => (5, b.get(1..5).ok_or(bad)?),
        };
        let four = || u32::from_be_bytes([value[0], value[1], value[2], value[3]]);
        let once = |slot: bool| if slot { Err(bad) } else { Ok(()) };
        match id {
            hdr::NAME => {
                once(h.name.is_some())?;
                h.name = Some(value);
            }
            hdr::DEST_NAME => {
                once(h.dest.is_some())?;
                h.dest = Some(value);
            }
            hdr::TYPE => {
                once(h.ty.is_some())?;
                h.ty = Some(value.strip_suffix(&[0]).unwrap_or(value));
            }
            hdr::TARGET => {
                once(h.target.is_some())?;
                h.target = Some(value);
            }
            hdr::BODY => {
                once(h.body.is_some())?;
                h.body = Some(value);
            }
            hdr::END_OF_BODY => {
                once(h.end.is_some())?;
                h.end = Some(value);
            }
            hdr::LENGTH => {
                once(h.length.is_some())?;
                h.length = Some(four());
            }
            hdr::CONNECTION_ID => {
                once(h.conn.is_some())?;
                h.conn = Some(four());
            }
            hdr::ACTION_ID => {
                once(h.action.is_some())?;
                h.action = Some(value[0]);
            }
            _ => {}
        }
        b = &b[len..];
    }
    Ok(h)
}

/// A packet being written (a response): its code, its length filled in
/// by [`Out::done`].
pub struct Out<'b> {
    buf: &'b mut [u8],
    n: usize,
}

impl<'b> Out<'b> {
    /// A response `code` into `buf`.
    pub fn new(buf: &'b mut [u8], code: u8) -> Self {
        buf[0] = code;
        Self { buf, n: 3 }
    }

    /// Raw bytes (Connect's fields).
    pub fn raw(&mut self, b: &[u8]) -> &mut Self {
        if let Some(d) = self.buf.get_mut(self.n..self.n + b.len()) {
            d.copy_from_slice(b);
            self.n += b.len();
        }
        self
    }

    /// A four-byte header.
    pub fn four(&mut self, id: u8, v: u32) -> &mut Self {
        let mut b = [id, 0, 0, 0, 0];
        b[1..].copy_from_slice(&v.to_be_bytes());
        self.raw(&b)
    }

    /// A byte-sequence header.
    pub fn bytes(&mut self, id: u8, v: &[u8]) -> &mut Self {
        let l = (v.len() + 3) as u16;
        self.raw(&[id]).raw(&l.to_be_bytes()).raw(v)
    }

    /// Room left for a header's value of `id`'s kind.
    #[must_use]
    pub fn room(&self) -> usize {
        self.buf.len().saturating_sub(self.n + 3)
    }

    /// The packet, its length written.
    pub fn done(&mut self) -> &[u8] {
        let l = (self.n as u16).to_be_bytes();
        self.buf[1..3].copy_from_slice(&l);
        &self.buf[..self.n]
    }
}

/// What a server's channel offers.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Profile {
    /// Object Push: a file pushed in, asked first.
    Push,
    /// File Transfer: browse, take, send, rename, delete.
    Browse,
}

/// What the server tells the OS.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Event {
    /// A push offered: the owner asked (answer by [`Server::decide`]; 30 s
    /// with no answer is a no, the caller's clock).
    Offer {
        /// Its name.
        name: Name,
        /// Its length, if the sender said.
        len: Option<u32>,
    },
    /// A file received whole and kept.
    Received {
        /// Its name as kept.
        name: Name,
        /// Its bytes.
        len: u32,
    },
    /// A file sent whole.
    Sent {
        /// Its name.
        name: Name,
    },
    /// A file or folder deleted, moved or made.
    Changed,
    /// A transfer stopped (aborted, refused or broken): nothing kept.
    Stopped,
}

// Fixed size by design (no heap; one session, one of these).
#[allow(clippy::large_enum_variant)]
#[derive(Clone, Copy, Debug)]
enum Get {
    File { name: Name, at: u32, len: u32 },
    List(Listing),
}

#[derive(Clone, Copy, Debug)]
struct Listing {
    /// The next entry to write.
    k: u32,
    /// 0 head, 1 parent line, 2 entries, 3 tail, 4 done.
    part: u8,
    /// A line partly sent: its bytes and how far.
    line: [u8; 640],
    len: u16,
    sent: u16,
}

// Fixed size by design (no heap; one session, one of these).
#[allow(clippy::large_enum_variant)]
#[derive(Clone, Copy, Debug)]
enum State {
    /// Waiting for a request.
    Idle,
    /// A push waits for the owner (its packet kept in the reader).
    Asking,
    /// A file being received: its name, bytes so far, the Length said.
    Putting {
        name: Name,
        got: u32,
        len: Option<u32>,
    },
    /// A Get answering.
    Getting(Get),
}

/// One OBEX session on one RFCOMM channel: its state beside the packet
/// being received, so a request is read where it lies (a copy of the 8 KB
/// packet was an 8 KB stack frame, past the X51v's 4 KB rule).
pub struct Server {
    core: Core,
    rx: [u8; MAX_PACKET],
    have: usize,
}

/// A session's state and the packet being sent.
struct Core {
    offers: Profile,
    /// The peer is paired and allowed to browse.
    trusted: bool,
    connected: bool,
    conn: u32,
    peer_max: u16,
    dir: Dir,
    /// A DestName's folder, resolved in place.
    dest: Dir,
    state: State,
    /// A push declined: the session's others refused.
    declined: bool,
    tx: [u8; MAX_PACKET],
}

impl Server {
    /// A session offering `offers`; `trusted` when the peer is paired and
    /// the owner lets it browse. `conn` is the Connection ID handed out.
    #[must_use]
    pub const fn new(offers: Profile, trusted: bool, conn: u32) -> Self {
        Self {
            core: Core {
                offers,
                trusted,
                connected: false,
                conn,
                peer_max: MIN_PACKET as u16,
                dir: Dir::ROOT,
                dest: Dir::ROOT,
                state: State::Idle,
                declined: false,
                tx: [0; MAX_PACKET],
            },
            rx: [0; MAX_PACKET],
            have: 0,
        }
    }

    /// A session made straight into `slot` (no 19 KB value on the stack:
    /// the X51v's file-sharing session is made once in a scratch region),
    /// offering nothing until [`reset`](Self::reset).
    pub fn make(slot: &mut core::mem::MaybeUninit<Self>) -> &mut Self {
        rp_hal_mem::in_place!(slot, Server {
            core: @with Core::make,
            rx: @each 0,
            have: 0,
        })
    }

    /// A new channel's session: offering `offers`, `trusted` when the peer
    /// may browse, `conn` the Connection ID handed out; nothing of the last
    /// one kept (the buffers are overwritten as they fill).
    pub fn reset(&mut self, offers: Profile, trusted: bool, conn: u32) {
        let c = &mut self.core;
        c.offers = offers;
        c.trusted = trusted;
        c.connected = false;
        c.conn = conn;
        c.peer_max = MIN_PACKET as u16;
        c.dir = Dir::ROOT;
        c.state = State::Idle;
        c.declined = false;
        self.have = 0;
    }

    /// The folder browsed now.
    #[must_use]
    pub const fn dir(&self) -> &Dir {
        &self.core.dir
    }

    /// Bytes from the channel: a whole packet answered (`send`), and what
    /// it meant. `Err` when the peer broke the protocol (the caller closes
    /// the channel; anything half-written is thrown away).
    ///
    /// # Errors
    /// A packet past [`MAX_PACKET`], or bytes past one packet while it is
    /// unanswered.
    pub fn input(
        &mut self,
        mut bytes: &[u8],
        files: &mut dyn Files,
        send: &mut dyn FnMut(&[u8]),
    ) -> Result<Option<Event>, Refused> {
        let mut event = None;
        while !bytes.is_empty() {
            if matches!(self.core.state, State::Asking) {
                // only an Abort may come while a push waits: the offer
                // withdrawn (the owner's sheet closed by the caller)
                if bytes == [op::ABORT, 0, 3] {
                    self.core.state = State::Idle;
                    self.have = 0;
                    Core::reply(&mut self.core.tx, rsp::OK, send);
                    return Ok(Some(Event::Stopped));
                }
                return self.broken(files);
            }
            let need = if self.have < 3 {
                3
            } else {
                usize::from(u16::from_be_bytes([self.rx[1], self.rx[2]]))
            };
            if !(3..=MAX_PACKET).contains(&need) {
                return self.broken(files);
            }
            let k = (need - self.have).min(bytes.len());
            self.rx[self.have..self.have + k].copy_from_slice(&bytes[..k]);
            self.have += k;
            bytes = &bytes[k..];
            if self.have >= 3 {
                let need = usize::from(u16::from_be_bytes([self.rx[1], self.rx[2]]));
                if !(3..=MAX_PACKET).contains(&need) {
                    return self.broken(files);
                }
                if self.have == need {
                    event = self.core.packet(&self.rx[..need], files, send).or(event);
                    if !matches!(self.core.state, State::Asking) {
                        self.have = 0;
                    }
                }
            }
        }
        Ok(event)
    }

    fn broken(&mut self, files: &mut dyn Files) -> Result<Option<Event>, Refused> {
        self.closed(files);
        Err(Refused(rsp::BAD_REQUEST))
    }

    /// The channel closed: a file half-written thrown away.
    pub fn closed(&mut self, files: &mut dyn Files) {
        if matches!(self.core.state, State::Putting { .. }) {
            files.discard();
        }
        self.core.state = State::Idle;
        self.have = 0;
        self.core.connected = false;
    }

    /// The owner's answer to an [`Event::Offer`].
    pub fn decide(
        &mut self,
        accept: bool,
        files: &mut dyn Files,
        send: &mut dyn FnMut(&[u8]),
    ) -> Option<Event> {
        if !matches!(self.core.state, State::Asking) {
            return None;
        }
        self.core.state = State::Idle;
        if !accept {
            self.core.declined = true;
            self.have = 0;
            Core::reply(&mut self.core.tx, rsp::FORBIDDEN, send);
            return Some(Event::Stopped);
        }
        let n = self.have;
        self.have = 0;
        self.core.put(&self.rx[..n], true, files, send)
    }
}

impl Core {
    fn make(slot: &mut core::mem::MaybeUninit<Self>) -> &mut Self {
        rp_hal_mem::in_place!(slot, Core {
            offers: Profile::Push,
            trusted: false,
            connected: false,
            conn: 0,
            peer_max: MIN_PACKET as u16,
            dir: Dir::ROOT,
            dest: Dir::ROOT,
            state: State::Idle,
            declined: false,
            tx: @each 0,
        })
    }

    fn reply(tx: &mut [u8], code: u8, send: &mut dyn FnMut(&[u8])) {
        send(Out::new(tx, code).done());
    }

    /// The largest packet to send the peer.
    fn out_max(&self) -> usize {
        usize::from(self.peer_max).min(MAX_PACKET)
    }

    fn packet(
        &mut self,
        p: &[u8],
        files: &mut dyn Files,
        send: &mut dyn FnMut(&[u8]),
    ) -> Option<Event> {
        let n = p.len();
        let req = match request(&p[..n]) {
            Ok(r) => r,
            Err(Refused(c)) => {
                let ev = self.stop(files);
                Self::reply(&mut self.tx, c, send);
                return ev;
            }
        };
        // a Connection ID that isn't ours: not this session's request
        if req.h.conn.is_some_and(|c| c != self.conn) && req.op != op::CONNECT {
            Self::reply(&mut self.tx, rsp::UNAVAILABLE, send);
            return None;
        }
        match req.op {
            op::CONNECT => {
                self.connect(&req, send);
                None
            }
            op::DISCONNECT => {
                let ev = self.stop(files);
                self.connected = false;
                self.dir = Dir::ROOT;
                Self::reply(&mut self.tx, rsp::OK, send);
                ev
            }
            op::ABORT => {
                let ev = self.stop(files);
                Self::reply(&mut self.tx, rsp::OK, send);
                ev
            }
            _ if !self.connected => {
                Self::reply(&mut self.tx, rsp::BAD_REQUEST, send);
                None
            }
            o if o & 0x7F == op::PUT => self.put(&p[..n], false, files, send),
            o if o & 0x7F == op::GET => self.get(&req, files, send),
            op::SETPATH => {
                let c = self.set_path(&req, files);
                Self::reply(&mut self.tx, c, send);
                None
            }
            o if o & 0x7F == op::ACTION => {
                let (c, ev) = self.action(&req, files);
                Self::reply(&mut self.tx, c, send);
                ev
            }
            _ => {
                Self::reply(&mut self.tx, rsp::NOT_IMPLEMENTED, send);
                None
            }
        }
    }

    /// Whatever was under way, stopped (a half-written file thrown away).
    fn stop(&mut self, files: &mut dyn Files) -> Option<Event> {
        let ev = match self.state {
            State::Putting { .. } => {
                files.discard();
                Some(Event::Stopped)
            }
            State::Getting(_) => Some(Event::Stopped),
            _ => None,
        };
        self.state = State::Idle;
        ev
    }

    fn connect(&mut self, req: &Request, send: &mut dyn FnMut(&[u8])) {
        let ftp = req.h.target == Some(&FTP_TARGET[..]);
        let code = match (self.offers, ftp, req.h.target.is_some()) {
            (Profile::Browse, true, _) if self.trusted => rsp::OK,
            (Profile::Browse, true, _) => rsp::UNAUTHORIZED,
            (Profile::Push, false, false) => rsp::OK,
            _ => rsp::UNAVAILABLE,
        };
        let mut o = Out::new(&mut self.tx, code);
        if code == rsp::OK {
            self.connected = true;
            self.peer_max = req.max.unwrap_or(MIN_PACKET as u16);
            self.dir = Dir::ROOT;
            self.declined = false;
            o.raw(&[0x10, 0x00]).raw(&(MAX_PACKET as u16).to_be_bytes());
            if ftp {
                o.four(hdr::CONNECTION_ID, self.conn)
                    .bytes(hdr::WHO, &FTP_TARGET);
            }
        } else {
            o.raw(&[0x10, 0x00]).raw(&(MAX_PACKET as u16).to_be_bytes());
        }
        send(o.done());
    }

    /// A Put packet (`decided`: the owner already said yes to it).
    fn put(
        &mut self,
        p: &[u8],
        decided: bool,
        files: &mut dyn Files,
        send: &mut dyn FnMut(&[u8]),
    ) -> Option<Event> {
        let Ok(req) = request(p) else {
            let ev = self.stop(files);
            Self::reply(&mut self.tx, rsp::BAD_REQUEST, send);
            return ev;
        };
        let last = req.op & 0x80 != 0;
        if let State::Putting { .. } = self.state {
            return self.more(&req, last, files, send);
        }
        if !matches!(self.state, State::Idle) {
            self.stop(files);
        }
        let name = match req.h.name.map(Name::from_utf16) {
            Some(Ok(n)) => n,
            Some(Err(Refused(c))) => {
                Self::reply(&mut self.tx, c, send);
                return None;
            }
            None => {
                Self::reply(&mut self.tx, rsp::BAD_REQUEST, send);
                return None;
            }
        };
        let delete = req.h.body.is_none() && req.h.end.is_none() && req.h.length.is_none();
        if delete && last {
            // a delete: File Transfer's only
            let c = if self.offers == Profile::Browse {
                match files.remove(&self.dir, &name) {
                    Ok(()) => rsp::OK,
                    Err(f) => f.code(),
                }
            } else {
                rsp::NOT_IMPLEMENTED
            };
            Self::reply(&mut self.tx, c, send);
            return (c == rsp::OK).then_some(Event::Changed);
        }
        if self.offers == Profile::Push && self.declined {
            Self::reply(&mut self.tx, rsp::FORBIDDEN, send);
            return None;
        }
        if req.h.length.is_some_and(|l| !files.fits(u64::from(l))) {
            Self::reply(&mut self.tx, rsp::FULL, send);
            return None;
        }
        if req.h.length.is_none() && files.needs_length() {
            Self::reply(&mut self.tx, rsp::LENGTH_REQUIRED, send);
            return None;
        }
        if self.offers == Profile::Push && !decided {
            // the owner asked; the packet kept until the answer
            self.state = State::Asking;
            return Some(Event::Offer {
                name,
                len: req.h.length,
            });
        }
        // a push takes a free name; File Transfer replaces, as a copy does
        let mut name = name;
        if self.offers == Profile::Push {
            let mut k = 2;
            while files.kind(&self.dir, &name).is_some() {
                match name.numbered(k).filter(|_| k < 100) {
                    Some(n) if files.kind(&self.dir, &n).is_none() => {
                        name = n;
                        break;
                    }
                    Some(_) => k += 1,
                    None => {
                        Self::reply(&mut self.tx, rsp::CONFLICT, send);
                        return None;
                    }
                }
            }
        } else if files.kind(&self.dir, &name) == Some(true) {
            Self::reply(&mut self.tx, rsp::CONFLICT, send);
            return None;
        }
        if let Err(f) = files.create(&self.dir, &name, req.h.length) {
            Self::reply(&mut self.tx, f.code(), send);
            return None;
        }
        self.state = State::Putting {
            name,
            got: 0,
            len: req.h.length,
        };
        self.more(&req, last, files, send)
    }

    /// A Put's body bytes written; the last kept whole or refused.
    fn more(
        &mut self,
        req: &Request,
        last: bool,
        files: &mut dyn Files,
        send: &mut dyn FnMut(&[u8]),
    ) -> Option<Event> {
        let State::Putting { name, got, len } = self.state else {
            return None;
        };
        let mut got = got;
        for b in [req.h.body, req.h.end].into_iter().flatten() {
            let past = len.is_some_and(|l| got as usize + b.len() > l as usize);
            let room = u64::from(got) + b.len() as u64 <= u64::from(got) + files.free();
            let w = if past {
                Err(Fail::Io)
            } else if !room {
                Err(Fail::Full)
            } else {
                files.write(b)
            };
            if let Err(f) = w {
                files.discard();
                self.state = State::Idle;
                Self::reply(
                    &mut self.tx,
                    if past { rsp::BAD_REQUEST } else { f.code() },
                    send,
                );
                return Some(Event::Stopped);
            }
            got += b.len() as u32;
        }
        if !(last || req.h.end.is_some()) {
            self.state = State::Putting { name, got, len };
            Self::reply(&mut self.tx, rsp::CONTINUE, send);
            return None;
        }
        self.state = State::Idle;
        // a Length said and not met: the file isn't whole
        if len.is_some_and(|l| l != got) {
            files.discard();
            Self::reply(&mut self.tx, rsp::BAD_REQUEST, send);
            return Some(Event::Stopped);
        }
        match files.finish() {
            Ok(()) => {
                Self::reply(&mut self.tx, rsp::OK, send);
                Some(Event::Received { name, len: got })
            }
            Err(f) => {
                files.discard();
                Self::reply(&mut self.tx, f.code(), send);
                Some(Event::Stopped)
            }
        }
    }

    fn get(
        &mut self,
        req: &Request,
        files: &mut dyn Files,
        send: &mut dyn FnMut(&[u8]),
    ) -> Option<Event> {
        if let State::Getting(_) = self.state {
            return self.get_more(files, send);
        }
        if self.offers != Profile::Browse {
            Self::reply(&mut self.tx, rsp::FORBIDDEN, send);
            return None;
        }
        if req.h.ty == Some(b"x-obex/folder-listing") {
            self.state = State::Getting(Get::List(Listing {
                k: 0,
                part: 0,
                line: [0; 640],
                len: 0,
                sent: 0,
            }));
            return self.get_more(files, send);
        }
        let name = match req.h.name.map(Name::from_utf16) {
            Some(Ok(n)) => n,
            _ => {
                Self::reply(&mut self.tx, rsp::BAD_REQUEST, send);
                return None;
            }
        };
        match files.open(&self.dir, &name) {
            Ok(len) => {
                self.state = State::Getting(Get::File { name, at: 0, len });
                self.get_more(files, send)
            }
            Err(f) => {
                Self::reply(&mut self.tx, f.code(), send);
                None
            }
        }
    }

    /// The next packet of a Get.
    fn get_more(&mut self, files: &mut dyn Files, send: &mut dyn FnMut(&[u8])) -> Option<Event> {
        let max = self.out_max();
        let State::Getting(g) = self.state else {
            return None;
        };
        // room for the body: the packet less its code, length, a Length
        // header (a file's first packet) and the body header's own three;
        // the body read straight into the packet being sent (an 8 KB
        // buffer of its own was a frame past the X51v's 4 KB rule)
        let first = match g {
            Get::File { at, .. } => at == 0,
            Get::List(l) => l.part == 0,
        };
        let has_len = first && matches!(g, Get::File { .. });
        let head = 3 + if has_len { 5 } else { 0 } + 3;
        let room = max - head;
        let body = &mut self.tx[head..head + room];
        let (n, end, g) = match g {
            Get::File { name, at, len } => match files.read(at, body) {
                Ok(k) => {
                    let k = k.min(room);
                    let at = at + k as u32;
                    let end = at >= len || k == 0;
                    (k, end, Get::File { name, at, len })
                }
                Err(f) => {
                    self.state = State::Idle;
                    Self::reply(&mut self.tx, f.code(), send);
                    return Some(Event::Stopped);
                }
            },
            Get::List(mut l) => {
                let k = listing(&mut l, &self.dir, files, body);
                (k, l.part == 4 && l.sent == l.len, Get::List(l))
            }
        };
        let t = &mut self.tx;
        t[0] = if end { rsp::OK } else { rsp::CONTINUE };
        t[1..3].copy_from_slice(&((head + n) as u16).to_be_bytes());
        if has_len && let Get::File { len, .. } = g {
            t[3] = hdr::LENGTH;
            t[4..8].copy_from_slice(&len.to_be_bytes());
        }
        t[head - 3] = if end { hdr::END_OF_BODY } else { hdr::BODY };
        t[head - 2..head].copy_from_slice(&((n + 3) as u16).to_be_bytes());
        send(&t[..head + n]);
        if end {
            self.state = State::Idle;
            if let Get::File { name, .. } = g {
                return Some(Event::Sent { name });
            }
            return None;
        }
        self.state = State::Getting(g);
        None
    }

    fn set_path(&mut self, req: &Request, files: &mut dyn Files) -> u8 {
        if self.offers != Profile::Browse {
            return rsp::FORBIDDEN;
        }
        if req.flags & 1 != 0 {
            return if self.dir.pop() {
                rsp::OK
            } else {
                rsp::NOT_FOUND
            };
        }
        let Some(raw) = req.h.name else {
            return rsp::BAD_REQUEST;
        };
        if raw.is_empty() || raw == [0, 0] {
            self.dir = Dir::ROOT;
            return rsp::OK;
        }
        let Ok(name) = Name::from_utf16(raw) else {
            return rsp::BAD_REQUEST;
        };
        if self.dir.full() {
            return rsp::FORBIDDEN;
        }
        match files.kind(&self.dir, &name) {
            Some(true) => {}
            Some(false) => return rsp::FORBIDDEN,
            None if req.flags & 2 != 0 => return rsp::NOT_FOUND,
            None => {
                if let Err(f) = files.make_dir(&self.dir, &name) {
                    return f.code();
                }
            }
        }
        self.dir.push(name);
        rsp::OK
    }

    fn action(&mut self, req: &Request, files: &mut dyn Files) -> (u8, Option<Event>) {
        if self.offers != Profile::Browse {
            return (rsp::FORBIDDEN, None);
        }
        let (Some(Ok(name)), Some(dest)) = (req.h.name.map(Name::from_utf16), req.h.dest) else {
            return (rsp::BAD_REQUEST, None);
        };
        // the DestName may hold `/`s: read as text, split, each checked
        let mut utf8 = [0u8; 512];
        let Some(k) = utf16_path(dest, &mut utf8) else {
            return (rsp::BAD_REQUEST, None);
        };
        let Some(to_name) = resolve_into(&mut self.dest, &self.dir, &utf8[..k]) else {
            return (rsp::FORBIDDEN, None);
        };
        let r = match req.h.action {
            Some(0) => files.copy(&self.dir, &name, &self.dest, &to_name),
            Some(1) => files.rename(&self.dir, &name, &self.dest, &to_name),
            _ => return (rsp::NOT_IMPLEMENTED, None),
        };
        match r {
            Ok(()) => (rsp::OK, Some(Event::Changed)),
            Err(f) => (f.code(), None),
        }
    }
}

/// A DestName's UTF-16 as UTF-8 (its `/`s kept), into `out`.
fn utf16_path(b: &[u8], out: &mut [u8]) -> Option<usize> {
    if !b.len().is_multiple_of(2) {
        return None;
    }
    let units = b
        .as_chunks::<2>()
        .0
        .iter()
        .map(|c| u16::from_be_bytes(*c))
        .take_while(|&u| u != 0);
    let mut k = 0;
    for c in char::decode_utf16(units) {
        let c = c.ok()?;
        let w = c.len_utf8();
        c.encode_utf8(out.get_mut(k..k + w)?);
        k += w;
    }
    Some(k)
}

/// XML's five escapes.
fn escaped(s: &[u8], out: &mut [u8]) -> usize {
    let mut k = 0;
    for &c in s {
        let e: &[u8] = match c {
            b'&' => b"&amp;",
            b'<' => b"&lt;",
            b'>' => b"&gt;",
            b'"' => b"&quot;",
            b'\'' => b"&apos;",
            _ => core::slice::from_ref(&c),
        };
        if k + e.len() > out.len() {
            break;
        }
        out[k..k + e.len()].copy_from_slice(e);
        k += e.len();
    }
    k
}

fn digits(v: u32, w: usize, out: &mut [u8]) -> usize {
    let mut t = [0u8; 10];
    let mut n = 0;
    let mut v = v;
    loop {
        t[n] = b'0' + (v % 10) as u8;
        n += 1;
        v /= 10;
        if v == 0 && n >= w {
            break;
        }
    }
    for i in 0..n {
        out[i] = t[n - 1 - i];
    }
    n
}

/// One entry's line of `x-obex/folder-listing`.
fn entry_line(e: &Entry, out: &mut [u8; 640]) -> usize {
    let mut k = 0;
    let mut put = |b: &[u8], k: &mut usize| {
        out[*k..*k + b.len()].copy_from_slice(b);
        *k += b.len();
    };
    put(
        if e.folder {
            b"<folder name=\""
        } else {
            b"<file name=\""
        },
        &mut k,
    );
    let mut esc = [0u8; 6 * NAME];
    let n = escaped(e.name.get(), &mut esc);
    let n = n.min(640 - 120);
    put(&esc[..n], &mut k);
    put(b"\"", &mut k);
    if !e.folder {
        put(b" size=\"", &mut k);
        let mut d = [0u8; 10];
        let m = digits(e.size, 1, &mut d);
        put(&d[..m], &mut k);
        put(b"\"", &mut k);
    }
    if let Some((y, mo, d, h, mi, s)) = e.modified {
        put(b" modified=\"", &mut k);
        let mut t = [0u8; 16];
        let mut m = digits(u32::from(y), 4, &mut t);
        for v in [mo, d] {
            m += digits(u32::from(v), 2, &mut t[m..]);
        }
        t[m] = b'T';
        m += 1;
        for v in [h, mi, s] {
            m += digits(u32::from(v), 2, &mut t[m..]);
        }
        t[m] = b'Z';
        m += 1;
        put(&t[..m], &mut k);
        put(b"\"", &mut k);
    }
    put(b"/>\n", &mut k);
    k
}

/// The next bytes of a folder's listing into `out`: how many (the
/// listing's `part` reaches 4 when it is all written).
fn listing(l: &mut Listing, dir: &Dir, files: &mut dyn Files, out: &mut [u8]) -> usize {
    let mut k = 0;
    loop {
        // the line under way first
        if l.sent < l.len {
            let m = usize::from(l.len - l.sent).min(out.len() - k);
            out[k..k + m].copy_from_slice(&l.line[usize::from(l.sent)..usize::from(l.sent) + m]);
            l.sent += m as u16;
            k += m;
            if l.sent < l.len {
                return k;
            }
        }
        let next: &[u8] = match l.part {
            0 => {
                l.part = 1;
                b"<?xml version=\"1.0\"?>\n<!DOCTYPE folder-listing SYSTEM \"obex-folder-listing.dtd\">\n<folder-listing version=\"1.0\">\n"
            }
            1 => {
                l.part = 2;
                if dir.is_root() {
                    continue;
                }
                b"<parent-folder/>\n"
            }
            2 => match files.entry(dir, l.k) {
                Some(e) => {
                    l.k += 1;
                    let n = entry_line(&e, &mut l.line);
                    l.len = n as u16;
                    l.sent = 0;
                    continue;
                }
                None => {
                    l.part = 3;
                    continue;
                }
            },
            3 => {
                l.part = 4;
                b"</folder-listing>\n"
            }
            _ => return k,
        };
        l.line[..next.len()].copy_from_slice(next);
        l.len = next.len() as u16;
        l.sent = 0;
    }
}

#[cfg(test)]
pub(crate) mod tests;
