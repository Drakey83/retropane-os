//! SDP (Bluetooth 1.2, Volume 3 Part B): the client side asks a device
//! for a service's attributes and reads its answer; the server side
//! ([`serve`]) answers a connected, paired device's lookup of this host's
//! own records, only the allowed profiles' (ADR-0033 R11: the lookup
//! those profiles need to connect, advertising nothing else; a headset
//! looks its source up before it agrees a stream). No allocation and no
//! I/O.
//!
//! Rule 0. SDP is where 2017's BlueBorne broke other stacks: a response's
//! sizes trusted, continuation state replayed to read past a buffer. Ours
//! reads each data element with its size checked against what is left,
//! never recurses (a sequence is handed back as bytes, walked by the
//! caller one level at a time), takes a continuation of at most the
//! specification's 16 bytes and nothing more, and asks with one
//! ServiceSearchAttribute request where Windows Mobile's stack makes a
//! search and then an attribute request per record (one round trip, not
//! two or more, on a link where each costs tens of milliseconds).

/// The SDP PSM's PDUs this host uses.
pub mod pdu {
    /// Error response.
    pub const ERROR: u8 = 0x01;
    /// ServiceSearchAttributeRequest.
    pub const SEARCH_ATTR_REQ: u8 = 0x06;
    /// ServiceSearchAttributeResponse.
    pub const SEARCH_ATTR_RSP: u8 = 0x07;
}

/// Service class UUIDs (16-bit) this host looks for.
pub mod uuid {
    /// Human Interface Device.
    pub const HID: u16 = 0x1124;
    /// A2DP's audio sink (a headset's).
    pub const AUDIO_SINK: u16 = 0x110B;
    /// AVRCP's target.
    pub const AV_REMOTE_TARGET: u16 = 0x110C;
    /// Hands-free (the headset's side).
    pub const HANDSFREE: u16 = 0x111E;
    /// Headset.
    pub const HEADSET: u16 = 0x1108;
    /// Device ID (PnP information): the maker's vendor and product IDs.
    pub const DEVICE_ID: u16 = 0x1200;
}

/// Attribute IDs read.
pub mod attr {
    /// ProtocolDescriptorList (the PSM or RFCOMM channel to connect to).
    pub const PROTOCOLS: u16 = 0x0004;
    /// BluetoothProfileDescriptorList (the profile's version).
    pub const PROFILES: u16 = 0x0009;
    /// HID's descriptor list (its report descriptor).
    pub const HID_DESCRIPTORS: u16 = 0x0206;
    /// Device ID's vendor ID.
    pub const VENDOR_ID: u16 = 0x0201;
    /// Device ID's product ID.
    pub const PRODUCT_ID: u16 = 0x0202;
}

/// The longest continuation state the specification allows.
pub const MAX_CONTINUATION: usize = 16;

/// Why bytes were not taken.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Error {
    /// A size past the bytes, a reserved size or type, or a PDU of the
    /// wrong kind or transaction.
    Malformed,
    /// The device answered with an SDP error (its code).
    Refused(u16),
    /// No room in the caller's buffer.
    NoRoom,
}

/// One data element.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Element<'a> {
    /// Nil.
    Nil,
    /// An unsigned integer (up to 64 bits; a 128-bit one's low bits).
    Uint(u64),
    /// A signed integer.
    Int(i64),
    /// A UUID (16- and 32-bit ones as their short value; 128-bit ones as
    /// their bytes in `Long`).
    Uuid(u32),
    /// A 128-bit UUID.
    Long(&'a [u8]),
    /// Text (bytes as sent: not yet checked as UTF-8).
    Text(&'a [u8]),
    /// A boolean.
    Bool(bool),
    /// A sequence's contents.
    Seq(&'a [u8]),
    /// An alternative's contents.
    Alt(&'a [u8]),
    /// A URL's bytes.
    Url(&'a [u8]),
}

/// Reads one data element from the front of `b`: it and the bytes after.
pub fn element(b: &[u8]) -> Result<(Element<'_>, &[u8]), Error> {
    let (&h, rest) = b.split_first().ok_or(Error::Malformed)?;
    let (kind, size) = (h >> 3, h & 7);
    let (len, rest) = match size {
        0..=4 if kind == 0 && size == 0 => (0, rest),
        0..=4 => (1usize << size, rest),
        5 => {
            let (&n, r) = rest.split_first().ok_or(Error::Malformed)?;
            (usize::from(n), r)
        }
        6 => {
            let n = rest.get(..2).ok_or(Error::Malformed)?;
            (usize::from(u16::from_be_bytes([n[0], n[1]])), &rest[2..])
        }
        _ => {
            let n = rest.get(..4).ok_or(Error::Malformed)?;
            let n = u32::from_be_bytes([n[0], n[1], n[2], n[3]]);
            (
                usize::try_from(n).map_err(|_| Error::Malformed)?,
                &rest[4..],
            )
        }
    };
    let v = rest.get(..len).ok_or(Error::Malformed)?;
    let after = &rest[len..];
    let fixed = size <= 4;
    let uint = |v: &[u8]| {
        v.iter()
            .rev()
            .take(8)
            .rev()
            .fold(0u64, |a, &x| a << 8 | u64::from(x))
    };
    let e = match (kind, fixed) {
        (0, true) if size == 0 => Element::Nil,
        (1, true) => Element::Uint(uint(v)),
        (2, true) => {
            let u = uint(v);
            let bits = 8 * v.len().min(8) as u32;
            Element::Int(if bits == 64 {
                u as i64
            } else {
                ((u << (64 - bits)) as i64) >> (64 - bits)
            })
        }
        (3, true) if len == 2 || len == 4 => Element::Uuid(uint(v) as u32),
        (3, true) if len == 16 => Element::Long(v),
        (4, false) => Element::Text(v),
        (5, true) if len == 1 => Element::Bool(v[0] != 0),
        (6, false) => Element::Seq(v),
        (7, false) => Element::Alt(v),
        (8, false) => Element::Url(v),
        _ => return Err(Error::Malformed),
    };
    Ok((e, after))
}

/// The elements of a sequence's contents, in order; stops at the first
/// malformed one (reported once, then the end).
pub fn items(mut b: &[u8]) -> impl Iterator<Item = Result<Element<'_>, Error>> {
    core::iter::from_fn(move || {
        if b.is_empty() {
            return None;
        }
        match element(b) {
            Ok((e, rest)) => {
                b = rest;
                Some(Ok(e))
            }
            Err(e) => {
                b = &[];
                Some(Err(e))
            }
        }
    })
}

/// A ServiceSearchAttributeRequest for the records of service class
/// `class`, asking all attributes in `0..=0xFFFF` up to `max` bytes a
/// response, with `cont` (empty at first): the PDU's length in `out`.
pub fn request(
    tid: u16,
    class: u16,
    max: u16,
    cont: &[u8],
    out: &mut [u8],
) -> Result<usize, Error> {
    if cont.len() > MAX_CONTINUATION {
        return Err(Error::Malformed);
    }
    let params = 5 + 2 + 7 + 1 + cont.len();
    let n = 5 + params;
    let o = out.get_mut(..n).ok_or(Error::NoRoom)?;
    o[0] = pdu::SEARCH_ATTR_REQ;
    o[1..3].copy_from_slice(&tid.to_be_bytes());
    o[3..5].copy_from_slice(&(params as u16).to_be_bytes());
    // The search pattern: a sequence of one 16-bit UUID.
    o[5..10].copy_from_slice(&[0x35, 3, 0x19, (class >> 8) as u8, class as u8]);
    o[10..12].copy_from_slice(&max.to_be_bytes());
    // The attributes: a sequence of one range, 0x0000-0xFFFF.
    o[12..19].copy_from_slice(&[0x35, 5, 0x0A, 0, 0, 0xFF, 0xFF]);
    o[19] = cont.len() as u8;
    o[20..n].copy_from_slice(cont);
    Ok(n)
}

/// Reads a ServiceSearchAttributeResponse for `tid`: this piece of the
/// attribute lists and the continuation state (empty when it is the last
/// piece).
pub fn response(p: &[u8], tid: u16) -> Result<(&[u8], &[u8]), Error> {
    let h = p.get(..5).ok_or(Error::Malformed)?;
    let len = usize::from(u16::from_be_bytes([h[3], h[4]]));
    let d = p.get(5..5 + len).ok_or(Error::Malformed)?;
    if u16::from_be_bytes([h[1], h[2]]) != tid {
        return Err(Error::Malformed);
    }
    match h[0] {
        pdu::SEARCH_ATTR_RSP => {}
        pdu::ERROR => {
            let c = d.get(..2).ok_or(Error::Malformed)?;
            return Err(Error::Refused(u16::from_be_bytes([c[0], c[1]])));
        }
        _ => return Err(Error::Malformed),
    }
    let c = d.get(..2).ok_or(Error::Malformed)?;
    let count = usize::from(u16::from_be_bytes([c[0], c[1]]));
    let lists = d.get(2..2 + count).ok_or(Error::Malformed)?;
    let rest = &d[2 + count..];
    let (&cl, rest) = rest.split_first().ok_or(Error::Malformed)?;
    let cl = usize::from(cl);
    if cl > MAX_CONTINUATION || rest.len() != cl {
        return Err(Error::Malformed);
    }
    Ok((lists, rest))
}

/// The value of attribute `id` in one record (a sequence's contents of
/// alternating attribute IDs and values).
pub fn attribute<'a>(record: &'a [u8], id: u16) -> Option<Element<'a>> {
    let mut it = items(record);
    loop {
        let k = it.next()?.ok()?;
        let v = it.next()?.ok()?;
        if k == Element::Uint(u64::from(id)) {
            return Some(v);
        }
    }
}

/// The records in the whole attribute lists (a sequence of records, each
/// a sequence).
pub fn records(lists: &[u8]) -> impl Iterator<Item = &[u8]> {
    let outer = match element(lists) {
        Ok((Element::Seq(s), _)) => s,
        _ => &[],
    };
    items(outer).map_while(|e| match e {
        Ok(Element::Seq(r)) => Some(r),
        _ => None,
    })
}

/// The L2CAP PSM a record's protocol list names (L2CAP's UUID `0x0100`
/// followed by its PSM), the first one.
pub fn psm(record: &[u8]) -> Option<u16> {
    let Element::Seq(protos) = attribute(record, attr::PROTOCOLS)? else {
        return None;
    };
    items(protos).find_map(|p| {
        let Ok(Element::Seq(p)) = p else { return None };
        let mut f = items(p);
        match (f.next()?, f.next()?) {
            (Ok(Element::Uuid(0x0100)), Ok(Element::Uint(n))) => u16::try_from(n).ok(),
            _ => None,
        }
    })
}

/// A record's RFCOMM server channel (a headset's hands-free or headset
/// service), from its protocol list's RFCOMM entry (UUID 0x0003).
pub fn rfcomm_channel(record: &[u8]) -> Option<u8> {
    let Element::Seq(protos) = attribute(record, attr::PROTOCOLS)? else {
        return None;
    };
    items(protos).find_map(|p| {
        let Ok(Element::Seq(p)) = p else { return None };
        let mut f = items(p);
        match (f.next()?, f.next()?) {
            (Ok(Element::Uuid(0x0003)), Ok(Element::Uint(n))) => u8::try_from(n).ok(),
            _ => None,
        }
    })
}

/// A HID record's report descriptor: the first entry of type `0x22` in
/// its descriptor list.
pub fn hid_report_descriptor(record: &[u8]) -> Option<&[u8]> {
    let Element::Seq(list) = attribute(record, attr::HID_DESCRIPTORS)? else {
        return None;
    };
    items(list).find_map(|d| {
        let Ok(Element::Seq(d)) = d else { return None };
        let mut f = items(d);
        match (f.next()?, f.next()?) {
            (Ok(Element::Uint(0x22)), Ok(Element::Text(t))) => Some(t),
            _ => None,
        }
    })
}

/// A Device ID record's vendor and product IDs (the IDs a USB controller
/// of the same model carries, by which the controller list knows it).
pub fn device_ids(record: &[u8]) -> Option<(u16, u16)> {
    let id = |a| match attribute(record, a)? {
        Element::Uint(v) => u16::try_from(v).ok(),
        _ => None,
    };
    Some((id(attr::VENDOR_ID)?, id(attr::PRODUCT_ID)?))
}

/// The server side's PDUs (R11: a connected device's lookup of this
/// host's own records, nothing else).
pub mod serve_pdu {
    /// ServiceSearchRequest.
    pub const SEARCH_REQ: u8 = 0x02;
    /// ServiceSearchResponse.
    pub const SEARCH_RSP: u8 = 0x03;
    /// ServiceAttributeRequest.
    pub const ATTR_REQ: u8 = 0x04;
    /// ServiceAttributeResponse.
    pub const ATTR_RSP: u8 = 0x05;
}

/// SDP's error codes this server answers with.
pub mod code {
    /// Invalid service record handle.
    pub const BAD_HANDLE: u16 = 0x0002;
    /// Invalid request syntax.
    pub const BAD_SYNTAX: u16 = 0x0003;
    /// Invalid continuation state.
    pub const BAD_CONTINUATION: u16 = 0x0005;
}

/// One record this host answers with: its handle, its attribute pairs
/// (the contents of the record's sequence, IDs ascending) and every UUID
/// in it (what a search pattern is matched against).
#[derive(Clone, Copy, Debug)]
pub struct Record<'a> {
    /// The record's handle.
    pub handle: u32,
    /// The attribute ID and value pairs, as data elements.
    pub attrs: &'a [u8],
    /// The UUIDs it holds.
    pub uuids: &'a [u16],
}

/// A2DP's source (this host sending music): handle 0x00010001, class
/// Audio Source, L2CAP PSM 0x0019 with AVDTP 1.3, A2DP 1.3, a player. The
/// A50 looked this host up before it would agree a stream (the X51v,
/// bta2dp-0003, 2026-12-10).
pub const A2DP_SOURCE: Record<'static> = Record {
    handle: 0x0001_0001,
    attrs: &[
        0x09, 0x00, 0x00, 0x0A, 0x00, 0x01, 0x00, 0x01, // the handle
        0x09, 0x00, 0x01, 0x35, 0x03, 0x19, 0x11, 0x0A, // Audio Source
        0x09, 0x00, 0x04, 0x35, 0x10, // the protocols:
        0x35, 0x06, 0x19, 0x01, 0x00, 0x09, 0x00, 0x19, // L2CAP, PSM 0x0019
        0x35, 0x06, 0x19, 0x00, 0x19, 0x09, 0x01, 0x03, // AVDTP 1.3
        0x09, 0x00, 0x05, 0x35, 0x03, 0x19, 0x10, 0x02, // the public browse group
        0x09, 0x00, 0x09, 0x35, 0x08, 0x35, 0x06, 0x19, 0x11, 0x0D, 0x09, 0x01,
        0x03, // A2DP 1.3
        0x09, 0x03, 0x11, 0x09, 0x00, 0x01, // features: a player
    ],
    uuids: &[0x110A, 0x0100, 0x0019, 0x1002, 0x110D],
};

/// AVRCP's target (this host reporting "playing" and taking a headset's
/// buttons): handle 0x00010002, class A/V Remote Control Target, L2CAP
/// PSM 0x0017 with AVCTP 1.3, AVRCP 1.4, category 1 (a player). A phone
/// lists it, and a headset looks for it when its remote-control channel
/// opens (the A50 did, bta2dp-0012, and found nothing).
pub const AVRCP_TARGET: Record<'static> = Record {
    handle: 0x0001_0002,
    attrs: &[
        0x09, 0x00, 0x00, 0x0A, 0x00, 0x01, 0x00, 0x02, // the handle
        0x09, 0x00, 0x01, 0x35, 0x03, 0x19, 0x11, 0x0C, // A/V Remote Control Target
        0x09, 0x00, 0x04, 0x35, 0x10, // the protocols:
        0x35, 0x06, 0x19, 0x01, 0x00, 0x09, 0x00, 0x17, // L2CAP, PSM 0x0017
        0x35, 0x06, 0x19, 0x00, 0x17, 0x09, 0x01, 0x03, // AVCTP 1.3
        0x09, 0x00, 0x05, 0x35, 0x03, 0x19, 0x10, 0x02, // the public browse group
        0x09, 0x00, 0x09, 0x35, 0x08, 0x35, 0x06, 0x19, 0x11, 0x0E, 0x09, 0x01,
        0x04, // AVRCP 1.4
        0x09, 0x03, 0x11, 0x09, 0x00, 0x01, // features: category 1
    ],
    uuids: &[0x110C, 0x0100, 0x0017, 0x1002, 0x110E],
};

/// AVRCP's controller (this host setting a headset's absolute volume):
/// handle 0x00010003, classes A/V Remote Control and its Controller, the
/// same protocols, AVRCP 1.4, category 1.
pub const AVRCP_CONTROLLER: Record<'static> = Record {
    handle: 0x0001_0003,
    attrs: &[
        0x09, 0x00, 0x00, 0x0A, 0x00, 0x01, 0x00, 0x03, // the handle
        0x09, 0x00, 0x01, 0x35, 0x06, 0x19, 0x11, 0x0E, 0x19, 0x11,
        0x0F, // A/V Remote Control, its Controller
        0x09, 0x00, 0x04, 0x35, 0x10, // the protocols:
        0x35, 0x06, 0x19, 0x01, 0x00, 0x09, 0x00, 0x17, // L2CAP, PSM 0x0017
        0x35, 0x06, 0x19, 0x00, 0x17, 0x09, 0x01, 0x03, // AVCTP 1.3
        0x09, 0x00, 0x05, 0x35, 0x03, 0x19, 0x10, 0x02, // the public browse group
        0x09, 0x00, 0x09, 0x35, 0x08, 0x35, 0x06, 0x19, 0x11, 0x0E, 0x09, 0x01,
        0x04, // AVRCP 1.4
        0x09, 0x03, 0x11, 0x09, 0x00, 0x01, // features: category 1
    ],
    uuids: &[0x110E, 0x110F, 0x0100, 0x0017, 0x1002],
};

/// Every record this host serves for its sound: A2DP's source and AVRCP's
/// two roles (ADR-0033 R11: the lookups those profiles need, nothing else).
pub const SOUND: [Record<'static>; 3] = [A2DP_SOURCE, AVRCP_TARGET, AVRCP_CONTROLLER];

/// The RFCOMM server channel of Object Push (R677; BlueZ obexd's 9).
pub const PUSH_CHANNEL: u8 = 9;
/// The RFCOMM server channel of File Transfer (R677; BlueZ obexd's 10).
pub const BROWSE_CHANNEL: u8 = 10;

/// OBEX Object Push's server (a phone or a PC sending a file in): handle
/// 0x00010004, class OBEX Object Push, L2CAP then RFCOMM channel
/// [`PUSH_CHANNEL`] then OBEX, OPP 1.2, named, any format taken (0xFF:
/// the Accept sheet asks for every file, whatever its type).
pub const OBJECT_PUSH: Record<'static> = Record {
    handle: 0x0001_0004,
    attrs: &[
        0x09,
        0x00,
        0x00,
        0x0A,
        0x00,
        0x01,
        0x00,
        0x04, // the handle
        0x09,
        0x00,
        0x01,
        0x35,
        0x03,
        0x19,
        0x11,
        0x05, // OBEX Object Push
        0x09,
        0x00,
        0x04,
        0x35,
        0x11, // the protocols:
        0x35,
        0x03,
        0x19,
        0x01,
        0x00, // L2CAP
        0x35,
        0x05,
        0x19,
        0x00,
        0x03,
        0x08,
        PUSH_CHANNEL, // RFCOMM, its channel
        0x35,
        0x03,
        0x19,
        0x00,
        0x08, // OBEX
        0x09,
        0x00,
        0x05,
        0x35,
        0x03,
        0x19,
        0x10,
        0x02, // the public browse group
        0x09,
        0x00,
        0x09,
        0x35,
        0x08,
        0x35,
        0x06,
        0x19,
        0x11,
        0x05,
        0x09,
        0x01,
        0x02, // OPP 1.2
        0x09,
        0x01,
        0x00,
        0x25,
        0x0B,
        b'O',
        b'b',
        b'j',
        b'e',
        b'c',
        b't',
        b' ',
        b'P',
        b'u',
        b's',
        b'h', // its name
        0x09,
        0x03,
        0x03,
        0x35,
        0x02,
        0x08,
        0xFF, // formats: any
    ],
    uuids: &[0x1105, 0x0100, 0x0003, 0x0008, 0x1002],
};

/// OBEX File Transfer's server (a paired PC or phone browsing the shared
/// folder): handle 0x00010005, class OBEX File Transfer, L2CAP then
/// RFCOMM channel [`BROWSE_CHANNEL`] then OBEX, FTP 1.2, named.
pub const FILE_TRANSFER: Record<'static> = Record {
    handle: 0x0001_0005,
    attrs: &[
        0x09,
        0x00,
        0x00,
        0x0A,
        0x00,
        0x01,
        0x00,
        0x05, // the handle
        0x09,
        0x00,
        0x01,
        0x35,
        0x03,
        0x19,
        0x11,
        0x06, // OBEX File Transfer
        0x09,
        0x00,
        0x04,
        0x35,
        0x11, // the protocols:
        0x35,
        0x03,
        0x19,
        0x01,
        0x00, // L2CAP
        0x35,
        0x05,
        0x19,
        0x00,
        0x03,
        0x08,
        BROWSE_CHANNEL, // RFCOMM, its channel
        0x35,
        0x03,
        0x19,
        0x00,
        0x08, // OBEX
        0x09,
        0x00,
        0x05,
        0x35,
        0x03,
        0x19,
        0x10,
        0x02, // the public browse group
        0x09,
        0x00,
        0x09,
        0x35,
        0x08,
        0x35,
        0x06,
        0x19,
        0x11,
        0x06,
        0x09,
        0x01,
        0x02, // FTP 1.2
        0x09,
        0x01,
        0x00,
        0x25,
        0x0D,
        b'F',
        b'i',
        b'l',
        b'e',
        b' ',
        b'T',
        b'r',
        b'a',
        b'n',
        b's',
        b'f',
        b'e',
        b'r', // its name
    ],
    uuids: &[0x1106, 0x0100, 0x0003, 0x0008, 0x1002],
};

/// Every record this host serves a phone or a PC (ADR-0033 R11: the two
/// file profiles, nothing else).
pub const FILES: [Record<'static>; 2] = [OBJECT_PUSH, FILE_TRANSFER];

/// The most UUIDs a search pattern may hold (the specification's 12).
const MAX_PATTERN: usize = 12;

/// The UUIDs of a search pattern (a sequence of UUIDs) and the bytes
/// after it; `None` if malformed, empty or longer than [`MAX_PATTERN`]. A
/// 128-bit UUID outside the Bluetooth base becomes one no record holds.
fn pattern(b: &[u8]) -> Option<([u32; MAX_PATTERN], usize, &[u8])> {
    let (Element::Seq(s), rest) = element(b).ok()? else {
        return None;
    };
    let mut u = [0u32; MAX_PATTERN];
    let mut n = 0;
    for e in items(s) {
        let v = match e.ok()? {
            Element::Uuid(v) => v,
            Element::Long(l) => {
                // the base UUID 0000xxxx-0000-1000-8000-00805F9B34FB
                const BASE: [u8; 12] = [0, 0, 0x10, 0, 0x80, 0, 0, 0x80, 0x5F, 0x9B, 0x34, 0xFB];
                if l.get(4..) == Some(&BASE[..]) {
                    u32::from_be_bytes([l[0], l[1], l[2], l[3]])
                } else {
                    u32::MAX
                }
            }
            _ => return None,
        };
        *u.get_mut(n)? = v;
        n += 1;
    }
    (n > 0).then_some((u, n, rest))
}

/// Whether `r` holds every UUID of the pattern (the specification's
/// match).
fn holds(r: &Record<'_>, u: &[u32]) -> bool {
    u.iter()
        .all(|&x| r.uuids.iter().any(|&y| u32::from(y) == x))
}

/// Whether attribute `id` is asked for by an ID list (16-bit IDs, header
/// `0x09`, and 32-bit ranges, header `0x0A`: told apart by the header,
/// since a range's value can be under 0x10000); `None` if the list holds
/// anything else.
fn wanted(list: &[u8], id: u16) -> Option<bool> {
    let mut any = false;
    let mut b = list;
    while let Some((&h, rest)) = b.split_first() {
        match h {
            0x09 => {
                let v = rest.get(..2)?;
                any |= u16::from_be_bytes([v[0], v[1]]) == id;
                b = &rest[2..];
            }
            0x0A => {
                let v = rest.get(..4)?;
                let (lo, hi) = (
                    u16::from_be_bytes([v[0], v[1]]),
                    u16::from_be_bytes([v[2], v[3]]),
                );
                any |= (lo..=hi).contains(&id);
                b = &rest[4..];
            }
            _ => return None,
        }
    }
    Some(any)
}

/// `r`'s attributes asked for by `list`, as one sequence, into `out`:
/// its length; `None` on a malformed list or no room.
fn filtered(r: &Record<'_>, list: &[u8], out: &mut [u8]) -> Option<usize> {
    let mut n = 2;
    let mut b = r.attrs;
    while !b.is_empty() {
        let (k, rest) = element(b).ok()?;
        let (_, after) = element(rest).ok()?;
        let len = b.len() - after.len();
        let Element::Uint(id) = k else { return None };
        if wanted(list, id as u16)? {
            out.get_mut(n..n + len)?.copy_from_slice(&b[..len]);
            n += len;
        }
        b = after;
    }
    let o = out.get_mut(..2)?;
    o[0] = 0x35;
    o[1] = u8::try_from(n - 2).ok()?;
    Some(n)
}

/// SDP's error response with `code` for transaction `tid`: its length.
fn refuse(tid: [u8; 2], code: u16, out: &mut [u8]) -> Result<usize, Error> {
    let o = out.get_mut(..7).ok_or(Error::NoRoom)?;
    o[0] = pdu::ERROR;
    o[1..3].copy_from_slice(&tid);
    o[3..5].copy_from_slice(&2u16.to_be_bytes());
    o[5..7].copy_from_slice(&code.to_be_bytes());
    Ok(7)
}

/// Answers one SDP request `req` from a connected, paired device with
/// `records` (R11: this host's own allowed profiles, nothing else): the
/// reply in `out`, at most `mtu` bytes (the asker's), its length. A
/// request this server doesn't take, or a malformed one, gets SDP's error
/// response; nothing is read past the bytes given. A long answer goes in
/// pieces, the continuation state two bytes of offset, checked against
/// the answer's length.
pub fn serve(req: &[u8], records: &[Record<'_>], mtu: u16, out: &mut [u8]) -> Result<usize, Error> {
    let h = req.get(..5).ok_or(Error::Malformed)?;
    let tid = [h[1], h[2]];
    let plen = usize::from(u16::from_be_bytes([h[3], h[4]]));
    let Some(p) = req.get(5..5 + plen) else {
        return refuse(tid, code::BAD_SYNTAX, out);
    };
    // the whole answer, before it is cut to the asker's sizes
    let mut whole = [0u8; 256];
    let (rsp, wn, max, cont) = match h[0] {
        serve_pdu::SEARCH_REQ => {
            let Some((u, n, rest)) = pattern(p) else {
                return refuse(tid, code::BAD_SYNTAX, out);
            };
            let Some(mx) = rest.get(..2) else {
                return refuse(tid, code::BAD_SYNTAX, out);
            };
            let max = usize::from(u16::from_be_bytes([mx[0], mx[1]]));
            // a search answer is never cut: at most 8 handles, 42 bytes
            let mut k = 0;
            for r in records
                .iter()
                .filter(|r| holds(r, &u[..n]))
                .take(max.min(8))
            {
                whole[4 * k..4 * k + 4].copy_from_slice(&r.handle.to_be_bytes());
                k += 1;
            }
            let total = 5 + 4 + 4 * k + 1;
            let o = out.get_mut(..total).ok_or(Error::NoRoom)?;
            o[0] = serve_pdu::SEARCH_RSP;
            o[1..3].copy_from_slice(&tid);
            o[3..5].copy_from_slice(&((total - 5) as u16).to_be_bytes());
            o[5..7].copy_from_slice(&(k as u16).to_be_bytes());
            o[7..9].copy_from_slice(&(k as u16).to_be_bytes());
            o[9..9 + 4 * k].copy_from_slice(&whole[..4 * k]);
            o[9 + 4 * k] = 0;
            return Ok(total);
        }
        serve_pdu::ATTR_REQ => {
            let (Some(hd), Some(mx)) = (p.get(..4), p.get(4..6)) else {
                return refuse(tid, code::BAD_SYNTAX, out);
            };
            let handle = u32::from_be_bytes([hd[0], hd[1], hd[2], hd[3]]);
            let Ok((Element::Seq(list), cont)) = element(&p[6..]) else {
                return refuse(tid, code::BAD_SYNTAX, out);
            };
            let Some(r) = records.iter().find(|r| r.handle == handle) else {
                return refuse(tid, code::BAD_HANDLE, out);
            };
            let Some(n) = filtered(r, list, &mut whole) else {
                return refuse(tid, code::BAD_SYNTAX, out);
            };
            (
                serve_pdu::ATTR_RSP,
                n,
                u16::from_be_bytes([mx[0], mx[1]]),
                cont,
            )
        }
        pdu::SEARCH_ATTR_REQ => {
            let Some((u, n, rest)) = pattern(p) else {
                return refuse(tid, code::BAD_SYNTAX, out);
            };
            let Some(mx) = rest.get(..2) else {
                return refuse(tid, code::BAD_SYNTAX, out);
            };
            let Ok((Element::Seq(list), cont)) = element(&rest[2..]) else {
                return refuse(tid, code::BAD_SYNTAX, out);
            };
            let mut w = 2;
            for r in records.iter().filter(|r| holds(r, &u[..n])) {
                let Some(k) = filtered(r, list, &mut whole[w..]) else {
                    return refuse(tid, code::BAD_SYNTAX, out);
                };
                w += k;
            }
            whole[0] = 0x35;
            whole[1] = (w - 2) as u8;
            (
                pdu::SEARCH_ATTR_RSP,
                w,
                u16::from_be_bytes([mx[0], mx[1]]),
                cont,
            )
        }
        _ => return refuse(tid, code::BAD_SYNTAX, out),
    };
    // the continuation state: none, or our two bytes of offset into the
    // same answer (a stale or forged one is refused, never followed)
    let at = match cont {
        [0] => 0,
        [2, a, b] => usize::from(u16::from_be_bytes([*a, *b])),
        _ => return refuse(tid, code::BAD_CONTINUATION, out),
    };
    if at > 0 && at >= wn {
        return refuse(tid, code::BAD_CONTINUATION, out);
    }
    // a piece fits the asker's MTU (header 5, count 2, continuation up
    // to 3) and its byte count
    let room = usize::from(mtu)
        .saturating_sub(10)
        .min(usize::from(max))
        .max(1);
    let piece = (wn - at).min(room);
    let more = at + piece < wn;
    let total = 7 + piece + if more { 3 } else { 1 };
    let o = out.get_mut(..total).ok_or(Error::NoRoom)?;
    o[0] = rsp;
    o[1..3].copy_from_slice(&tid);
    o[3..5].copy_from_slice(&((total - 5) as u16).to_be_bytes());
    o[5..7].copy_from_slice(&(piece as u16).to_be_bytes());
    o[7..7 + piece].copy_from_slice(&whole[at..at + piece]);
    if more {
        o[7 + piece] = 2;
        o[8 + piece..10 + piece].copy_from_slice(&((at + piece) as u16).to_be_bytes());
    } else {
        o[7 + piece] = 0;
    }
    Ok(total)
}
