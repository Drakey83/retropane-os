use super::*;
use crate::store::{Kind, MEMORY, Store};
use crate::vcard::{Scratch, each, read_into};
use std::boxed::Box;
use std::string::{String, ToString};
use std::vec;
use std::vec::Vec;

const GOOGLE: &str = "BEGIN:VCARD\r\nVERSION:3.0\r\nN:Hopper;Grace;Brewster;Rear Adm.;\r\nFN:Rear Adm. Grace Brewster Hopper\r\n\
ORG:Navy;Computing;Desk 4\r\nTITLE:Admiral\r\nitem1.TEL;TYPE=pref:(202) 555-0143\r\nitem1.X-ABLabel:Cabin\r\n\
TEL;TYPE=CELL;TYPE=pref:+1 202-555-0100\r\nTEL;TYPE=HOME:202 555 0111\r\nEMAIL;TYPE=INTERNET;TYPE=WORK:grace@example.com\r\n\
EMAIL;TYPE=HOME:g@example.org\r\nADR;TYPE=HOME;X-A=b:;Apt 4;10 Elm St;Arlington;VA;22201;USA\r\nADR;TYPE=WORK:;;1 Navy Way;DC;;20001;\r\n\
item2.URL:https://example.com/a\r\nitem2.X-ABLabel:_$!<HomePage>!$_\r\nitem3.X-ABDATE:1930-06-15\r\nitem3.X-ABLabel:_$!<Anniversary>!$_\r\n\
BDAY:1906-12-09\r\nIMPP;X-SERVICE-TYPE=Jabber:xmpp:grace\r\nPHOTO;VALUE=URI:https://example.com/p.jpg\r\nNOTE:First line\\nsecond\\, line\r\n\
X-FOO;A=\"b:c\":kept\r\nEND:VCARD\r\n";

fn home() -> &'static Plan {
    crate::phone::plan(*b"US").unwrap()
}

fn read(t: &str) -> Box<Card> {
    let mut c = Box::new(Card::new());
    assert_eq!(each(t.as_bytes(), &mut c, |_| false), 1);
    c
}

/// The card as the store gives it back after `change`, and `t` patched.
fn patched(t: &str, parts: u8, change: impl FnOnce(&mut Card)) -> String {
    let theirs = read(t);
    let mut st = Store::new(vec![0; MEMORY].leak());
    st.load_start(None);
    let mut k = Box::new(Scratch::new());
    k.fill(&theirs, home());
    let id = st.put(Kind::Contact, None, &k.fields(&theirs)).unwrap();
    let mut ours = Box::new(Card::new());
    read_into(&st.get(id).unwrap(), &mut ours);
    change(&mut ours);
    // (as the store keeps the change)
    let kept = *ours;
    k.fill(&kept, home());
    st.change(id, &k.fields(&kept)).unwrap();
    read_into(&st.get(id).unwrap(), &mut ours);
    let mut out = Vec::new();
    assert!(patch(
        t.as_bytes(),
        &theirs,
        &ours,
        parts,
        home(),
        &mut |b| out.extend_from_slice(b)
    ));
    String::from_utf8(out).unwrap()
}

/// The lines only in `a`, and only in `b`.
fn lines_apart(a: &str, b: &str) -> (Vec<String>, Vec<String>) {
    let only = |x: &str, y: &str| {
        let y: Vec<_> = y.lines().collect();
        x.lines()
            .filter(|l| !y.contains(l))
            .map(ToString::to_string)
            .collect()
    };
    (only(a, b), only(b, a))
}

#[test]
fn nothing_changed_is_the_same_card_byte_for_byte() {
    assert_eq!(patched(GOOGLE, !0, |_| {}), GOOGLE);
}

#[test]
fn a_number_changed_leaves_the_others_as_typed() {
    let p = patched(GOOGLE, part::REACH, |c| {
        let k = c.phones[..c.n_phones]
            .iter()
            .position(|p| p.label.get() == b"HOME")
            .unwrap();
        c.phones[k].value.clear();
        c.phones[k].value.push(b"202 555 0199");
    });
    let (gone, new) = lines_apart(GOOGLE, &p);
    assert_eq!(gone, ["TEL;TYPE=HOME:202 555 0111"]);
    assert_eq!(new, ["TEL;TYPE=home,voice:+12025550199"]);
    // A labelled number out takes its label with it, a new one gets a
    // group nothing else has.
    let p = patched(GOOGLE, part::REACH, |c| {
        let k = c.phones[..c.n_phones]
            .iter()
            .position(|p| p.label.get() == b"Cabin")
            .unwrap();
        c.phones[k].label.clear();
        c.phones[k].label.push(b"Boat");
    });
    let (gone, new) = lines_apart(GOOGLE, &p);
    assert_eq!(
        gone,
        [
            "item1.TEL;TYPE=pref:(202) 555-0143",
            "item1.X-ABLabel:Cabin"
        ]
    );
    assert_eq!(new, ["item01.TEL:+12025550143", "item01.X-ABLabel:Boat"]);
    let q = patched(&p, part::REACH, |c| {
        c.add_phone(b"Shed", b"+12025550177").unwrap();
    });
    assert!(q.contains("item02.X-ABLabel:Shed") && q.contains("item01.X-ABLabel:Boat"));
}

#[test]
fn names_work_and_addresses_change_by_component() {
    let set = |s: &mut crate::net::Short<24>, v: &[u8]| {
        s.clear();
        s.push(v);
    };
    let long = GOOGLE.replace("Hopper;Grace", "Wolfeschlegelsteinhausenbergerdorff;Grace");
    let p = patched(&long, part::NAME, |c| set(&mut c.first, b"Gr;ace"));
    let (gone, new) = lines_apart(&long, &p);
    assert_eq!(gone.len(), 2, "N and FN: {gone:?}");
    // (the family name is longer than the store holds, and stays whole)
    assert!(
        new[0].starts_with("N:Wolfeschlegelsteinhausenbergerdorff;Gr\\;ace;Brewster;Rear Adm.;")
    );
    let p = patched(GOOGLE, part::WORK, |c| {
        c.company.clear();
        c.company.push(b"US Navy");
    });
    assert_eq!(lines_apart(GOOGLE, &p).1, ["ORG:US Navy;Computing;Desk 4"]);
    let p = patched(GOOGLE, part::ADDRESS, |c| {
        c.address[1].clear();
        c.address[1].push(b"Alexandria");
    });
    assert_eq!(
        lines_apart(GOOGLE, &p).1,
        ["ADR;TYPE=HOME;X-A=b:;Apt 4;10 Elm St;Alexandria;VA;22201;USA"]
    );
    let p = patched(GOOGLE, part::ADDRESS, |c| {
        c.address[0].clear();
        c.address[0].push(b"12 Oak St");
    });
    assert_eq!(
        lines_apart(GOOGLE, &p).1,
        ["ADR;TYPE=HOME;X-A=b:;;12 Oak St;Arlington;VA;22201;USA"]
    );
    let p = patched(GOOGLE, part::ADDRESS, |c| {
        c.address = [crate::net::Short::new(); 5]
    });
    assert!(!p.contains("Elm St") && p.contains("1 Navy Way"));
}

#[test]
fn days_the_web_and_a_long_note() {
    let p = patched(GOOGLE, part::DAYS, |c| c.anniversary = None);
    let (gone, new) = lines_apart(GOOGLE, &p);
    assert_eq!(
        (gone.len(), new.len()),
        (2, 0),
        "the date and its label: {gone:?}"
    );
    let p = patched(GOOGLE, part::WEB, |c| c.url.clear());
    assert_eq!(lines_apart(GOOGLE, &p).0.len(), 2);
    let long = GOOGLE.replace("First line", &"0123456789".repeat(60));
    let p = patched(&long, part::NOTE, |c| {
        let b = *c;
        c.note.clear();
        c.note.push(b"NEW");
        c.note.push(&b.note.get()[3..]);
    });
    let flat = p.replace("\r\n ", "");
    let want = std::format!(
        "NOTE:NEW{}\\nsecond\\, line\r\n",
        &"0123456789".repeat(60)[3..]
    );
    assert!(flat.contains(&want), "{flat}");
    // Parts that weren't there.
    let bare = "BEGIN:VCARD\r\nVERSION:4.0\r\nFN:Ada\r\nEND:VCARD\r\n";
    let p = patched(bare, !0, |c| {
        c.note.push(b"n");
        c.job.push(b"j");
        c.company.push(b"co");
        c.nickname.push(b"nick");
        c.url.push(b"https://a.b/;c");
        c.address[1].push(b"Rome");
        c.categories.push(b"Friends");
        c.add_email(b"Other", b"a@b.c").unwrap();
        c.birthday = Some(crate::contact::Day {
            year: None,
            month: 2,
            day: 3,
        });
        c.last.push(b"L");
    });
    let c = read(&p);
    assert_eq!((c.last.get(), c.first.get()), (&b"L"[..], &b"Ada"[..]));
    assert_eq!(
        (c.note.get(), c.job.get(), c.company.get()),
        (&b"n"[..], &b"j"[..], &b"co"[..])
    );
    assert_eq!(
        (c.nickname.get(), c.url.get()),
        (&b"nick"[..], &b"https://a.b/;c"[..])
    );
    assert_eq!(
        (c.address[1].get(), c.categories.get()),
        (&b"Rome"[..], &b"Friends"[..])
    );
    assert_eq!((c.n_emails, c.birthday.unwrap().month), (1, 2));
}

#[test]
fn junk_and_old_cards_never_panic() {
    let old = "BEGIN:VCARD\r\nVERSION:2.1\r\nN;CHARSET=ISO-8859-1;ENCODING=QUOTED-PRINTABLE:M=FCller;Ann\r\nNOTE;ENCODING=QUOTED-PRINTABLE:a=0D=0Ab=\r\nc\r\nEND:VCARD\r\n";
    let p = patched(old, !0, |c| {
        c.first.clear();
        c.first.push(b"Anna");
        c.note.push(b"!");
    });
    let c = read(&p);
    assert_eq!(
        (c.last.get(), c.first.get()),
        ("Müller".as_bytes(), &b"Anna"[..])
    );
    assert_eq!(c.note.get(), b"a\nbc!");
    let (a, b) = (read(GOOGLE), Box::new(Card::new()));
    for cut in 0..GOOGLE.len() {
        patch(&GOOGLE.as_bytes()[..cut], &a, &b, !0, home(), &mut |_| {});
        patch(&GOOGLE.as_bytes()[cut..], &b, &a, !0, home(), &mut |_| {});
    }
}
