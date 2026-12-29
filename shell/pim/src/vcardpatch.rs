//! A contact changed in its server's own card (R247): only the lines of
//! what the user changed are written anew, every other byte stays.
//!
//! Iterate, don't imitate (rule 0): ActiveSync's desktop and most phones
//! write the whole card again from the fields they know, so a picture, a
//! second address, a chat name or a number's place in the list is lost or
//! moved. Ours has the server's card, fetched just before, as the carrier:
//! a number or address still there keeps its own line (its label, its
//! "preferred" mark, the way it was typed), and a name's or an address's
//! component the store cuts short keeps its whole text.

use super::{
    Card, Labelled, Lines, PHONES, Unfold, Version, apple_label, contains_nocase, decode, put_day,
    put_labelled, split_line,
};
use crate::contact::same_email;
use crate::phone::{Plan, e164};
use crate::vcard::{EMAILS, Folder, VALUE, categories};

/// The lines met in a card, a bit each.
mod line {
    pub const N: u16 = 1;
    pub const ORG: u16 = 4;
    pub const TITLE: u16 = 8;
    pub const NICK: u16 = 16;
    pub const URL: u16 = 32;
    pub const NOTE: u16 = 64;
    pub const ADR: u16 = 128;
}
use line::{ADR, N, NICK, NOTE, ORG, TITLE, URL};

/// The name's parts in the N line's order.
fn names(c: &Card) -> [&[u8]; 5] {
    [
        c.last.get(),
        c.first.get(),
        c.middle.get(),
        c.prefix.get(),
        c.suffix.get(),
    ]
}

/// The parts of a contact that change apart from one another.
pub mod part {
    /// The name, its title and suffix too.
    pub const NAME: u8 = 1;
    /// Company, department, job.
    pub const WORK: u8 = 2;
    /// Every phone and e-mail.
    pub const REACH: u8 = 4;
    /// The address.
    pub const ADDRESS: u8 = 8;
    /// Birthday and anniversary.
    pub const DAYS: u8 = 16;
    /// The web address and the nickname.
    pub const WEB: u8 = 32;
    /// The note.
    pub const NOTE: u8 = 64;
    /// The categories.
    pub const CATEGORIES: u8 = 128;
}

/// A structured value (`raw`, its escapes kept) with the components of
/// `ours` that differ from `theirs` changed.
fn structured(f: &mut Folder<'_>, raw: &[u8], first: usize, ours: &[&[u8]], theirs: &[&[u8]]) {
    let mut rest = Some(raw);
    let mut k = 0;
    while rest.is_some() || k < first + ours.len() {
        let mut esc = false;
        let r = rest.unwrap_or(&[]);
        let end = r.iter().position(|&c| {
            let over = c == b';' && !esc;
            esc = c == b'\\' && !esc;
            over
        });
        let here = &r[..end.unwrap_or(r.len())];
        rest = end.map(|e| &r[e + 1..]);
        if k > 0 {
            f.put(b";");
        }
        let at = k.checked_sub(first);
        match at.and_then(|k| Some((ours.get(k)?, theirs.get(k)?))) {
            Some((o, t)) if o != t => f.escaped(o),
            _ => f.put(here),
        }
        k += 1;
    }
}

/// A line's name, group and parameters written again, up to its `:`.
fn head(f: &mut Folder<'_>, line: &[u8]) {
    let mut quoted = false;
    for c in (Unfold {
        raw: line,
        at: 0,
        qp: false,
    }) {
        f.put(&[c]);
        if c == b'"' {
            quoted = !quoted;
        }
        if c == b':' && !quoted {
            return;
        }
    }
}

/// The Apple label of `group` in the card, whether it is an anniversary's.
fn is_anniversary(text: &[u8], group: &[u8]) -> bool {
    let mut buf = [0; VALUE];
    !group.is_empty()
        && (Lines { text, at: 0 }).any(|(_, l)| {
            split_line(l).is_some_and(|(h, v)| {
                h.name() == b"X-ABLABEL" && h.group() == group && {
                    let n = decode(&h, v, &mut buf);
                    contains_nocase(apple_label(&buf[..n]), b"ANNIVERSARY")
                }
            })
        })
}

/// Groups (`item1`) whose line was left out: their labels go too.
struct Groups {
    b: [[u8; 8]; PHONES + EMAILS + 1],
    n: usize,
}

impl Groups {
    fn add(&mut self, g: &[u8]) {
        if let Some(b) = self.b.get_mut(self.n).filter(|_| !g.is_empty()) {
            for (o, c) in b.iter_mut().zip(g) {
                *o = *c;
            }
            self.n += 1;
        }
    }
    fn has(&self, g: &[u8]) -> bool {
        let mut k = [0; 8];
        for (o, c) in k.iter_mut().zip(g) {
            *o = *c;
        }
        !g.is_empty() && self.b[..self.n].contains(&k)
    }
}

/// Which of `ours` each of `theirs` is, as bits of `ours` still to write.
fn matched(
    theirs: &[Labelled],
    ours: &[Labelled],
    same: impl Fn(usize, usize) -> bool,
) -> (u16, u16) {
    let (mut keep, mut left) = (0u16, (1u16 << ours.len()) - 1);
    for t in 0..theirs.len() {
        if let Some(o) = (0..ours.len()).find(|&o| left & 1 << o != 0 && same(t, o)) {
            keep |= 1 << t;
            left &= !(1 << o);
        }
    }
    (keep, left)
}

/// The server's card `text` with the `parts` of it changed to what `ours`
/// says, written to `out`; `theirs` is `text` as read, `home` the plan its
/// numbers are read in. `false`: `text` is no card.
#[inline(never)]
pub fn patch(
    text: &[u8],
    theirs: &Card,
    ours: &Card,
    parts: u8,
    home: &Plan,
    out: &mut dyn FnMut(&[u8]),
) -> bool {
    let mut f = Folder { out, col: 0 };
    let v4 = (Lines { text, at: 0 }).any(|(_, l)| {
        let l = l.trim_ascii_end();
        l.len() == 11 && l.eq_ignore_ascii_case(b"VERSION:4.0")
    });
    let version = if v4 { Version::V4 } else { Version::V3 };
    let (on, tn) = (names(ours), names(theirs));
    let named = on.iter().any(|p| !p.is_empty());
    let new_fn = parts & part::NAME != 0 && on != tn
        || parts & part::WORK != 0 && !named && ours.company != theirs.company;
    let phones = &ours.phones[..ours.n_phones.min(PHONES)];
    let mails = &ours.emails[..ours.n_emails.min(EMAILS)];
    let their_phones = &theirs.phones[..theirs.n_phones.min(PHONES)];
    let their_mails = &theirs.emails[..theirs.n_emails.min(EMAILS)];
    let (mut keep, mut left) = ((!0u16, !0u16), (0u16, 0u16));
    if parts & part::REACH != 0 {
        let alike = |a: &Labelled, b: &Labelled| a.label.get().eq_ignore_ascii_case(b.label.get());
        let p = matched(their_phones, phones, |t, o| {
            alike(&their_phones[t], &phones[o])
                && e164(their_phones[t].value.get(), home).get()
                    == e164(phones[o].value.get(), home).get()
        });
        // (the store keeps no label of the first address)
        let m = matched(their_mails, mails, |t, o| {
            (o == 0 || t == 0 || alike(&their_mails[t], &mails[o]))
                && same_email(their_mails[t].value.get(), mails[o].value.get())
        });
        (keep, left) = ((p.0, m.0), (p.1, m.1));
    }
    let days = parts & part::DAYS != 0;
    let (new_birthday, new_anniversary) = (
        days && ours.birthday != theirs.birthday,
        days && ours.anniversary != theirs.anniversary,
    );
    let mut dropped = Groups {
        b: [[0; 8]; PHONES + EMAILS + 1],
        n: 0,
    };
    let mut buf = [0; VALUE];
    // What was met: a line for each, so the rest is written at the end.
    let (mut inside, mut met) = (false, 0u16);
    let (mut tels, mut mails_met) = (0, 0);
    for (_, line) in (Lines { text, at: 0 }) {
        let whole = |f: &mut Folder<'_>| {
            (f.out)(line);
            f.end();
        };
        let Some((h, value)) = split_line(line) else {
            whole(&mut f);
            continue;
        };
        let key = h.name();
        if !inside {
            inside = key == b"BEGIN" && contains_nocase(line, b"VCARD");
            if inside {
                whole(&mut f);
            }
            continue;
        }
        if key == b"END" {
            finish(&mut f, ours, theirs, parts, met, new_fn);
            let mut item = 0;
            for (_, p) in phones.iter().enumerate().filter(|p| left.0 & 1 << p.0 != 0) {
                put_labelled(
                    &mut f,
                    b"TEL",
                    p,
                    true,
                    version,
                    &mut free_item(text, &mut item),
                );
            }
            for (_, m) in mails.iter().enumerate().filter(|m| left.1 & 1 << m.0 != 0) {
                put_labelled(
                    &mut f,
                    b"EMAIL",
                    m,
                    false,
                    version,
                    &mut free_item(text, &mut item),
                );
            }
            if new_birthday && let Some(d) = ours.birthday {
                put_day(&mut f, b"BDAY", d, version);
            }
            if new_anniversary && let Some(d) = ours.anniversary {
                let key: &[u8] = if v4 { b"ANNIVERSARY" } else { b"X-ANNIVERSARY" };
                put_day(&mut f, key, d, version);
            }
            whole(&mut f);
            return true;
        }
        // The value changed, its line's name and parameters as they are (a
        // quoted-printable one's can't be: it is written anew at the end).
        let old_way = value.qp || h.param(b"CHARSET").is_some();
        let value_raw = value.clone();
        let text_line = |f: &mut Folder<'_>, new: &[u8], old: &[u8], full: bool| {
            // The end of a text longer than the store holds stays.
            let rest = if full && !old_way {
                crate::icspatch::unseen(line, old.len())
            } else {
                &[]
            };
            if new.is_empty() && rest.is_empty() {
                return;
            }
            head(f, line);
            f.escaped(crate::icspatch::whole_letters(new));
            for c in (Unfold {
                raw: rest,
                at: 0,
                qp: false,
            }) {
                f.put(&[c]);
            }
            f.end();
        };
        let first = |bit: u16, met: &mut u16| {
            let f = *met & bit == 0;
            // (one that can't be kept is as good as missing)
            if !old_way {
                *met |= bit;
            }
            f
        };
        match key {
            b"N" if parts & part::NAME != 0 && on != tn => {
                if first(N, &mut met) && !old_way {
                    let n = decode(&h, value, &mut buf);
                    head(&mut f, line);
                    structured(&mut f, &buf[..n], 0, &on, &tn);
                    f.end();
                }
            }
            b"FN" if new_fn => {}
            b"ORG"
                if parts & part::WORK != 0
                    && (ours.company, ours.department) != (theirs.company, theirs.department) =>
            {
                if first(ORG, &mut met) && !old_way {
                    let n = decode(&h, value, &mut buf);
                    if !(ours.company.is_empty() && ours.department.is_empty()) {
                        head(&mut f, line);
                        let o = [ours.company.get(), ours.department.get()];
                        let t = [theirs.company.get(), theirs.department.get()];
                        // (no department on either side: no second part)
                        let k = if o[1] == t[1] { 1 } else { 2 };
                        structured(&mut f, &buf[..n], 0, &o[..k], &t[..k]);
                        f.end();
                    }
                }
            }
            b"TITLE" if parts & part::WORK != 0 && ours.job != theirs.job => {
                if first(TITLE, &mut met) && !old_way {
                    text_line(
                        &mut f,
                        ours.job.get(),
                        theirs.job.get(),
                        theirs.job.is_full(),
                    );
                }
            }
            b"NICKNAME"
                if parts & part::WEB != 0
                    && ours.nickname != theirs.nickname
                    && met & NICK == 0 =>
            {
                if first(NICK, &mut met) && !old_way {
                    let full = theirs.nickname.is_full();
                    text_line(&mut f, ours.nickname.get(), theirs.nickname.get(), full);
                }
            }
            b"URL" if parts & part::WEB != 0 && ours.url != theirs.url && met & URL == 0 => {
                met |= URL;
                if ours.url.is_empty() {
                    dropped.add(h.group());
                } else {
                    head(&mut f, line);
                    f.put(ours.url.get());
                    f.end();
                }
            }
            b"NOTE" if parts & part::NOTE != 0 && ours.note != theirs.note => {
                if first(NOTE, &mut met) && !old_way {
                    text_line(
                        &mut f,
                        ours.note.get(),
                        theirs.note.get(),
                        theirs.note.is_full(),
                    );
                }
            }
            b"CATEGORIES" if parts & part::CATEGORIES != 0 => {}
            b"BDAY" if new_birthday => {}
            b"ANNIVERSARY" | b"X-ANNIVERSARY" | b"X-MS-ANNIVERSARY" if new_anniversary => {}
            b"X-ABDATE" if new_anniversary && is_anniversary(text, h.group()) => {
                dropped.add(h.group());
            }
            b"TEL" if tels < PHONES => {
                if keep.0 & 1 << tels != 0 {
                    whole(&mut f);
                } else {
                    dropped.add(h.group());
                }
                tels += 1;
            }
            b"EMAIL" if mails_met < EMAILS => {
                if keep.1 & 1 << mails_met != 0 {
                    whole(&mut f);
                } else {
                    dropped.add(h.group());
                }
                mails_met += 1;
            }
            // (the store has the first; another's line stays)
            b"ADR" if parts & part::ADDRESS != 0 && met & ADR == 0 => {
                met |= ADR;
                let (o, t) = (&ours.address, &theirs.address);
                let (o, t) = (o.each_ref().map(|s| s.get()), t.each_ref().map(|s| s.get()));
                if o == t && ours.adr_kind == theirs.adr_kind {
                    whole(&mut f);
                } else if ours.address().is_empty() {
                    dropped.add(h.group());
                } else if ours.adr_kind != theirs.adr_kind || old_way {
                    dropped.add(h.group());
                    super::put_address(&mut f, ours);
                } else {
                    let n = decode(&h, value_raw, &mut buf);
                    head(&mut f, line);
                    if o[0] == t[0] {
                        structured(&mut f, &buf[..n], 2, &o, &t);
                    } else {
                        // The street shown holds the box and the suite too.
                        let mut o7: [&[u8]; 7] = [&[]; 7];
                        o7[2..].copy_from_slice(&o);
                        let t7: [&[u8]; 7] = core::array::from_fn(|k| match k {
                            0..3 => &b"\0"[..],
                            _ => t[k - 2],
                        });
                        structured(&mut f, &buf[..n], 0, &o7, &t7);
                    }
                    f.end();
                }
            }
            b"X-ABLABEL" if dropped.has(h.group()) => {}
            _ => whole(&mut f),
        }
    }
    false
}

/// What the card had no line for, before its end.
fn finish(f: &mut Folder<'_>, ours: &Card, theirs: &Card, parts: u8, met: u16, new_fn: bool) {
    let mut line = |bit: u16, p: u8, changed: bool, key: &[u8], v: &[u8]| {
        if met & bit == 0 && parts & p != 0 && changed && !v.is_empty() {
            f.put(key);
            f.escaped(v);
            f.end();
        }
    };
    line(
        TITLE,
        part::WORK,
        ours.job != theirs.job,
        b"TITLE:",
        ours.job.get(),
    );
    let nick = ours.nickname != theirs.nickname;
    line(NICK, part::WEB, nick, b"NICKNAME:", ours.nickname.get());
    line(
        NOTE,
        part::NOTE,
        ours.note != theirs.note,
        b"NOTE:",
        ours.note.get(),
    );
    if met & URL == 0 && parts & part::WEB != 0 && ours.url != theirs.url && !ours.url.is_empty() {
        f.put(b"URL:");
        f.put(ours.url.get());
        f.end();
    }
    if met & N == 0 && parts & part::NAME != 0 && names(ours) != names(theirs) {
        super::put_name(f, ours);
    }
    if new_fn {
        super::put_full_name(f, ours);
    }
    if met & ORG == 0
        && parts & part::WORK != 0
        && (ours.company, ours.department) != (theirs.company, theirs.department)
    {
        super::put_org(f, ours);
    }
    if met & ADR == 0 && parts & part::ADDRESS != 0 && !ours.address().is_empty() {
        super::put_address(f, ours);
    }
    if parts & part::CATEGORIES != 0 {
        categories(f, ours.categories.get());
    }
}

/// The next group number no line of `text` has, less one (the writer adds
/// it).
fn free_item(text: &[u8], last: &mut u8) -> u8 {
    let mut k = *last;
    while k < 98 {
        let g = [
            b'I',
            b'T',
            b'E',
            b'M',
            b'0' + (k + 1) / 10,
            b'0' + (k + 1) % 10,
        ];
        let used = (Lines { text, at: 0 })
            .any(|(_, l)| split_line(l).is_some_and(|(h, _)| h.group() == g));
        if !used {
            break;
        }
        k += 1;
    }
    *last = k + 1;
    k
}

#[cfg(test)]
#[path = "vcardpatch_tests.rs"]
mod tests;
