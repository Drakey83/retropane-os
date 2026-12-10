//! SDP, the client side (Bluetooth 1.2, Volume 3 Part B): asks a device
//! for a service's attributes and reads its answer, only as the lookup
//! the allowed profiles need to connect (ADR-0033 R11: this host
//! advertises nothing). No allocation and no I/O.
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
}

/// Attribute IDs read.
pub mod attr {
    /// ProtocolDescriptorList (the PSM or RFCOMM channel to connect to).
    pub const PROTOCOLS: u16 = 0x0004;
    /// BluetoothProfileDescriptorList (the profile's version).
    pub const PROFILES: u16 = 0x0009;
    /// HID's descriptor list (its report descriptor).
    pub const HID_DESCRIPTORS: u16 = 0x0206;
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
