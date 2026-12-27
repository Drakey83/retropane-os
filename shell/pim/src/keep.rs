//! What a file or a sync brought that no screen of ours shows yet, kept
//! whole and written back out (docs/design/wm-compat.md rule 1: "nothing
//! a WM5 app could hold is lost here").
//!
//! Iterate, don't imitate (rule 0): Windows Mobile kept a field it had no
//! place for on the PC (ActiveSync's copy), Palm dropped it on the next
//! HotSync, Android keeps a sync adapter's rows in spare columns and iOS
//! keeps unknown vCard and iCal properties. Ours is iOS's lesson at a
//! 2005 device's cost: a vCard or iCal content line the device doesn't map
//! (a spouse, a car phone, a meeting's attendees, Outlook's busy status)
//! is kept as it came, in one [`crate::store::tag::KEEP`] field beside the
//! fields we do map, and written back after them. **Why ours wins:** no
//! table per WM field to keep in step, nothing of a record from Outlook,
//! a WM device or a phone lost through any number of edits here, and one
//! field per record instead of a database's spare columns.
//!
//! The kept text is hostile on the way out too (a card's store could be
//! damaged): [`each_line`] hands on only lines with a plain name and a
//! value, never a `BEGIN`, `END` or `VERSION` that would break the file
//! they go into.

use crate::net::Short;

/// The bytes a record keeps of lines it doesn't map (a WM5 contact's
/// extras are a few hundred: three addresses, spouse, children, IM).
pub const KEEP: usize = 768;

/// The kept lines: each as it came (folds and all), ended by CR LF.
pub type Kept = Short<KEEP>;

/// `raw` (one content line, without its final line break) kept whole when
/// it fits beside what is already kept, and is a line [`each_line`] will
/// write back. False when it was left (no room, or not a line to keep): the
/// caller counts it.
pub fn carry(k: &mut Kept, raw: &[u8]) -> bool {
    let raw = raw.strip_suffix(b"\r").unwrap_or(raw);
    if !safe(raw) || k.get().len() + raw.len() + 2 > KEEP {
        return false;
    }
    k.push(raw);
    k.push(b"\r\n");
    true
}

/// Whether `line` is one to write back: a name of letters, digits, `-`
/// and a group's `.`, then parameters or the value; never a component's
/// edge or the file's version; every line break in it a fold.
fn safe(line: &[u8]) -> bool {
    let end = line
        .iter()
        .position(|&c| c == b':' || c == b';')
        .unwrap_or(0);
    let name = &line[..end];
    let bare = name.rsplit(|&c| c == b'.').next().unwrap_or(name);
    end > 0
        && name
            .iter()
            .all(|&c| c.is_ascii_alphanumeric() || c == b'-' || c == b'.')
        && !bare.eq_ignore_ascii_case(b"BEGIN")
        && !bare.eq_ignore_ascii_case(b"END")
        && !bare.eq_ignore_ascii_case(b"VERSION")
        && line.iter().enumerate().all(|(k, &c)| match c {
            b'\n' => matches!(line.get(k + 1), Some(b' ' | b'\t')),
            b'\r' => line.get(k + 1) == Some(&b'\n'),
            _ => true,
        })
}

/// Each kept line of `kept` (a [`Kept`]'s bytes or a store's field) that
/// is safe to write, without its CR LF; anything else in it is skipped.
pub fn each_line(kept: &[u8], mut f: impl FnMut(&[u8])) {
    let mut rest = kept;
    while !rest.is_empty() {
        // A line ends at a break not followed by a fold's space or tab.
        let mut end = rest.len();
        let mut next = rest.len();
        let mut k = 0;
        while let Some(p) = rest[k..].iter().position(|&c| c == b'\n') {
            let nl = k + p;
            if matches!(rest.get(nl + 1), Some(b' ' | b'\t')) {
                k = nl + 1;
                continue;
            }
            end = if nl > 0 && rest[nl - 1] == b'\r' {
                nl - 1
            } else {
                nl
            };
            next = nl + 1;
            break;
        }
        let line = &rest[..end];
        if safe(line) {
            f(line);
        }
        rest = &rest[next..];
    }
}

/// A CATEGORIES value (vCard and iCal write it alike: names apart by `,`,
/// a `\,` inside one) added to `out` as names one per line, a name already
/// there not added twice.
pub fn categories_read<const N: usize>(v: &[u8], out: &mut Short<N>) {
    let mut name: Short<64> = Short::new();
    let mut esc = false;
    for &c in v {
        if esc {
            name.push(&[c]);
            esc = false;
        } else if c == b'\\' {
            esc = true;
        } else if c == b',' {
            add_name(out, name.get());
            name.clear();
        } else if c != b'\r' && c != b'\n' {
            name.push(&[c]);
        }
    }
    add_name(out, name.get());
}

/// `name` (spaces trimmed) added to a categories list (one name a line)
/// unless it is empty, already there, or would be cut.
pub fn add_name<const N: usize>(out: &mut Short<N>, name: &[u8]) {
    let n = trim(name);
    let room = N - out.get().len();
    if !n.is_empty()
        && !n.contains(&b'\n')
        && n.len() + usize::from(!out.is_empty()) <= room
        && !names(out.get()).any(|h| h == n)
    {
        if !out.is_empty() {
            out.push(b"\n");
        }
        out.push(n);
    }
}

fn trim(s: &[u8]) -> &[u8] {
    let a = s
        .iter()
        .position(|c| !c.is_ascii_whitespace())
        .unwrap_or(s.len());
    let b = s
        .iter()
        .rposition(|c| !c.is_ascii_whitespace())
        .map_or(a, |k| k + 1);
    &s[a..b]
}

/// The names of a categories list (one per line), each once, never empty.
pub fn names(list: &[u8]) -> impl Iterator<Item = &[u8]> {
    list.split(|&c| c == b'\n').filter(|n| !n.is_empty())
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use std::vec::Vec;

    fn lines(k: &[u8]) -> Vec<Vec<u8>> {
        let mut v = Vec::new();
        each_line(k, |l| v.push(l.to_vec()));
        v
    }

    #[test]
    fn lines_are_kept_whole_with_their_folds_and_given_back() {
        let mut k = Kept::new();
        assert!(carry(&mut k, b"X-SPOUSE:Grace"));
        assert!(carry(
            &mut k,
            b"ATTENDEE;CN=Ada:mailto:ada@\r\n example.com\r"
        ));
        assert!(carry(&mut k, b"item7.X-ABLabel:Car"));
        assert_eq!(
            lines(k.get()),
            [
                &b"X-SPOUSE:Grace"[..],
                b"ATTENDEE;CN=Ada:mailto:ada@\r\n example.com",
                b"item7.X-ABLabel:Car"
            ]
        );
    }

    #[test]
    fn edges_versions_bare_breaks_and_junk_are_never_kept_or_written() {
        let mut k = Kept::new();
        for bad in [
            &b"END:VCARD"[..],
            b"BEGIN:VEVENT",
            b"item1.END:VCARD",
            b"version:2.1",
            b"X-A:one\nEND:VCARD",
            b"no colon here",
            b":empty name",
            b"X A:space in the name",
        ] {
            assert!(!carry(&mut k, bad), "{bad:?}");
        }
        assert!(k.is_empty());
        // A damaged store's field: only its good lines come out.
        let damaged = b"X-OK:1\r\nEND:VCARD\r\n\xff\xfe:x\r\nX-OK:2\r\n\r\n";
        assert_eq!(lines(damaged), [&b"X-OK:1"[..], b"X-OK:2"]);
    }

    #[test]
    fn a_full_keep_takes_no_part_of_a_line() {
        let mut k = Kept::new();
        let long = [b'A'; 300];
        let mut line = b"X-LONG:".to_vec();
        line.extend_from_slice(&long);
        assert!(carry(&mut k, &line));
        assert!(carry(&mut k, &line));
        assert!(!carry(&mut k, &line));
        assert_eq!(lines(k.get()).len(), 2);
    }

    #[test]
    fn categories_are_read_as_names_once_each() {
        let mut c: Short<96> = Short::new();
        categories_read(b"Business, VIP,Hol\\,iday", &mut c);
        categories_read(b"VIP,Golf", &mut c);
        assert_eq!(c.get(), b"Business\nVIP\nHol,iday\nGolf");
        assert_eq!(names(c.get()).count(), 4);
    }
}
