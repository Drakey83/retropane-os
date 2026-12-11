//! OBEX's codec and both servers against storage in memory.

use super::*;
use std::collections::BTreeMap;
use std::string::{String, ToString};
use std::vec::Vec;

/// Storage in memory: paths joined by `/` from the root.
#[derive(Default)]
pub(crate) struct Mem {
    pub(crate) files: BTreeMap<String, Vec<u8>>,
    dirs: Vec<String>,
    pub(crate) writing: Option<(String, Vec<u8>)>,
    free: u64,
    reading: Option<Vec<u8>>,
    /// Sizes needed first, as the OS's card.
    pub(crate) sized: bool,
}

fn path(dir: &Dir, name: &Name) -> String {
    let mut s = String::new();
    for n in dir.names() {
        s.push_str(core::str::from_utf8(n.get()).unwrap());
        s.push('/');
    }
    s.push_str(core::str::from_utf8(name.get()).unwrap());
    s
}

fn dir_path(dir: &Dir) -> String {
    let mut s = String::new();
    for n in dir.names() {
        s.push_str(core::str::from_utf8(n.get()).unwrap());
        s.push('/');
    }
    s
}

impl Mem {
    pub(crate) fn new() -> Self {
        Self {
            free: 1 << 20,
            ..Self::default()
        }
    }
}

impl Files for Mem {
    fn entry(&mut self, dir: &Dir, k: u32) -> Option<Entry> {
        let pre = dir_path(dir);
        let mut all: Vec<(String, bool, u32)> = Vec::new();
        for d in &self.dirs {
            if let Some(rest) = d.strip_prefix(&pre)
                && !rest.is_empty()
                && !rest.contains('/')
            {
                all.push((rest.to_string(), true, 0));
            }
        }
        for (f, b) in &self.files {
            if let Some(rest) = f.strip_prefix(&pre)
                && !rest.contains('/')
            {
                all.push((rest.to_string(), false, b.len() as u32));
            }
        }
        let (n, folder, size) = all.into_iter().nth(k as usize)?;
        Some(Entry {
            name: Name::new(n.as_bytes()).unwrap(),
            folder,
            size,
            modified: Some((2026, 12, 11, 7, 5, 9)),
        })
    }
    fn kind(&mut self, dir: &Dir, name: &Name) -> Option<bool> {
        let p = path(dir, name);
        if self.dirs.contains(&p) {
            Some(true)
        } else if self.files.contains_key(&p) {
            Some(false)
        } else {
            None
        }
    }
    fn make_dir(&mut self, dir: &Dir, name: &Name) -> Result<(), Fail> {
        self.dirs.push(path(dir, name));
        Ok(())
    }
    fn free(&mut self) -> u64 {
        self.free
    }
    fn needs_length(&self) -> bool {
        self.sized
    }

    fn create(&mut self, dir: &Dir, name: &Name, _len: Option<u32>) -> Result<(), Fail> {
        assert!(self.writing.is_none(), "one file at a time");
        self.writing = Some((path(dir, name), Vec::new()));
        Ok(())
    }
    fn write(&mut self, bytes: &[u8]) -> Result<(), Fail> {
        let w = self.writing.as_mut().ok_or(Fail::Io)?;
        if bytes.len() as u64 > self.free {
            return Err(Fail::Full);
        }
        self.free -= bytes.len() as u64;
        w.1.extend_from_slice(bytes);
        Ok(())
    }
    fn finish(&mut self) -> Result<(), Fail> {
        let (p, b) = self.writing.take().ok_or(Fail::Io)?;
        self.files.insert(p, b);
        Ok(())
    }
    fn discard(&mut self) {
        if let Some((_, b)) = self.writing.take() {
            self.free += b.len() as u64;
        }
    }
    fn open(&mut self, dir: &Dir, name: &Name) -> Result<u32, Fail> {
        let b = self.files.get(&path(dir, name)).ok_or(Fail::NotFound)?;
        self.reading = Some(b.clone());
        Ok(b.len() as u32)
    }
    fn read(&mut self, at: u32, out: &mut [u8]) -> Result<usize, Fail> {
        let b = self.reading.as_ref().ok_or(Fail::Io)?;
        let at = (at as usize).min(b.len());
        let n = out.len().min(b.len() - at);
        out[..n].copy_from_slice(&b[at..at + n]);
        Ok(n)
    }
    fn remove(&mut self, dir: &Dir, name: &Name) -> Result<(), Fail> {
        self.files
            .remove(&path(dir, name))
            .map(|_| ())
            .ok_or(Fail::NotFound)
    }
    fn rename(&mut self, dir: &Dir, name: &Name, to: &Dir, to_name: &Name) -> Result<(), Fail> {
        let b = self.files.remove(&path(dir, name)).ok_or(Fail::NotFound)?;
        self.files.insert(path(to, to_name), b);
        Ok(())
    }
    fn copy(&mut self, dir: &Dir, name: &Name, to: &Dir, to_name: &Name) -> Result<(), Fail> {
        let b = self
            .files
            .get(&path(dir, name))
            .ok_or(Fail::NotFound)?
            .clone();
        self.files.insert(path(to, to_name), b);
        Ok(())
    }
}

fn utf16(s: &str) -> Vec<u8> {
    let mut v: Vec<u8> = s.encode_utf16().flat_map(u16::to_be_bytes).collect();
    v.extend([0, 0]);
    v
}

pub(crate) fn text(id: u8, s: &str) -> Vec<u8> {
    let b = utf16(s);
    let mut v = std::vec![id];
    v.extend(((b.len() + 3) as u16).to_be_bytes());
    v.extend(b);
    v
}

pub(crate) fn bytes(id: u8, b: &[u8]) -> Vec<u8> {
    let mut v = std::vec![id];
    v.extend(((b.len() + 3) as u16).to_be_bytes());
    v.extend_from_slice(b);
    v
}

pub(crate) fn four(id: u8, x: u32) -> Vec<u8> {
    let mut v = std::vec![id];
    v.extend(x.to_be_bytes());
    v
}

pub(crate) fn pkt(op: u8, fields: &[u8], hs: &[Vec<u8>]) -> Vec<u8> {
    let mut v = std::vec![op, 0, 0];
    v.extend_from_slice(fields);
    for h in hs {
        v.extend_from_slice(h);
    }
    let l = (v.len() as u16).to_be_bytes();
    v[1] = l[0];
    v[2] = l[1];
    v
}

pub(crate) fn connect(max: u16, target: bool) -> Vec<u8> {
    let mut f = std::vec![0x10, 0];
    f.extend(max.to_be_bytes());
    let hs = if target {
        std::vec![bytes(hdr::TARGET, &FTP_TARGET)]
    } else {
        std::vec![]
    };
    pkt(op::CONNECT, &f, &hs)
}

/// One exchange: the request in, the one response out.
fn ask(s: &mut Server, m: &mut Mem, p: &[u8]) -> (Vec<u8>, Option<Event>) {
    let mut out = Vec::new();
    let ev = s
        .input(p, m, &mut |b| {
            assert!(out.is_empty(), "one response a request");
            out.extend_from_slice(b);
        })
        .expect("not broken");
    (out, ev)
}

fn push_server(m: &mut Mem) -> Server {
    let mut s = Server::new(Profile::Push, false, 7);
    let (r, _) = ask(&mut s, m, &connect(1024, false));
    assert_eq!(r[0], rsp::OK);
    s
}

fn ftp_server(m: &mut Mem, max: u16) -> Server {
    let mut s = Server::new(Profile::Browse, true, 0x1234);
    let (r, _) = ask(&mut s, m, &connect(max, true));
    assert_eq!(r[0], rsp::OK);
    // the Who and the Connection ID back
    let h = headers(&r[7..]).unwrap();
    assert_eq!(h.conn, Some(0x1234));
    s
}

#[test]
fn names_are_checked_safe_and_converted_both_ways() {
    for ok in [
        "photo.jpg",
        "Résumé 2026.doc",
        "a😀b.txt",
        "icon.txt.bak2",
        "COM10",
    ] {
        let n = Name::from_utf16(&utf16(ok)).unwrap_or_else(|e| panic!("{ok}: {e:?}"));
        assert_eq!(n.get(), ok.as_bytes());
        let mut b = [0u8; 600];
        let k = n.to_utf16(&mut b).unwrap();
        assert_eq!(&b[..k], utf16(ok).as_slice());
    }
    for bad in [
        "",
        ".",
        "..",
        "a/b",
        "a\\b",
        "c:x",
        "x*",
        "what?",
        "a\"b",
        "<x>",
        "a|b",
        "tab\tx",
        "trail.",
        "trail ",
        "CON",
        "con.txt.bak2",
        "nul.txt",
        "Com1.log",
        "LPT9",
    ] {
        assert!(
            Name::from_utf16(&utf16(bad)).is_err(),
            "{bad:?} let through"
        );
    }
    // an unpaired surrogate, an odd length, units after the terminator
    assert!(Name::from_utf16(&[0xD8, 0x3D, 0, b'a', 0, 0]).is_err());
    assert!(Name::from_utf16(&[0xDE, 0x00, 0, 0]).is_err());
    assert!(Name::from_utf16(&[0, b'a', 0]).is_err());
    assert!(Name::from_utf16(&[0, b'a', 0, 0, 0, b'b']).is_err());
    // 255 bytes is the most
    assert!(Name::from_utf16(&utf16(&"x".repeat(255))).is_ok());
    assert!(Name::from_utf16(&utf16(&"x".repeat(256))).is_err());
    assert!(Name::from_utf16(&utf16(&"é".repeat(128))).is_err());
}

#[test]
fn a_taken_name_is_numbered_before_its_extension() {
    let n = Name::new(b"song.mp3").unwrap();
    assert_eq!(n.numbered(2).unwrap().get(), b"song (2).mp3");
    assert_eq!(n.numbered(12).unwrap().get(), b"song (12).mp3");
    assert_eq!(
        Name::new(b"README").unwrap().numbered(3).unwrap().get(),
        b"README (3)"
    );
    assert_eq!(
        Name::new(b".profile").unwrap().numbered(2).unwrap().get(),
        b".profile (2)"
    );
    assert!(Name::new(&[b'x'; 255]).unwrap().numbered(2).is_none());
}

#[test]
fn a_dest_name_never_climbs_past_the_root() {
    let sub = Dir::ROOT.child(Name::new(b"a").unwrap()).unwrap();
    let (d, n) = resolve(&sub, b"../b/c.txt").unwrap();
    assert_eq!(d.names().len(), 1);
    assert_eq!(d.names()[0].get(), b"b");
    assert_eq!(n.get(), b"c.txt");
    let (d, _) = resolve(&sub, b"/x.txt").unwrap();
    assert!(d.is_root());
    let (d, n) = resolve(&sub, b"./y.txt").unwrap();
    assert_eq!((d, n.get()), (sub, &b"y.txt"[..]));
    assert!(resolve(&sub, b"../../x").is_none());
    assert!(resolve(&Dir::ROOT, b"../x").is_none());
    assert!(resolve(&sub, b"..").is_none());
    assert!(resolve(&sub, b"").is_none());
    assert!(resolve(&sub, b"b/CON/x").is_none());
    // past the depth
    assert!(resolve(&Dir::ROOT, b"1/2/3/4/5/6/7/8/9/x").is_none());
}

#[test]
fn a_header_running_past_its_packet_or_given_twice_is_refused() {
    assert!(headers(&[hdr::NAME, 0, 9, 0, b'a']).is_err());
    assert!(headers(&[hdr::NAME, 0, 2]).is_err());
    assert!(headers(&[hdr::LENGTH, 0, 0]).is_err());
    assert!(headers(&[hdr::ACTION_ID]).is_err());
    let mut twice = four(hdr::LENGTH, 1);
    twice.extend(four(hdr::LENGTH, 2));
    assert!(headers(&twice).is_err());
    // an unknown header is passed over
    let mut v = bytes(0x7F, b"xyz");
    v.extend(four(hdr::LENGTH, 5));
    assert_eq!(headers(&v).unwrap().length, Some(5));
    // a packet whose length disagrees, or a Connect asking under 255
    assert!(request(&[op::DISCONNECT, 0, 4]).is_err());
    assert!(request(&connect(254, false)).is_err());
}

#[test]
fn a_push_is_asked_first_and_kept_when_accepted() {
    let mut m = Mem::new();
    let mut s = push_server(&mut m);
    let body = b"hello from a phone".repeat(40);
    let first = pkt(
        op::PUT,
        &[],
        &[
            text(hdr::NAME, "note.txt"),
            four(hdr::LENGTH, body.len() as u32),
            bytes(hdr::BODY, &body[..300]),
        ],
    );
    // a byte at a time: nothing answered until the packet is whole, then
    // the offer and no answer until the owner's
    let mut out = Vec::new();
    let mut ev = None;
    for b in &first {
        ev = s
            .input(core::slice::from_ref(b), &mut m, &mut |r| {
                out.extend_from_slice(r)
            })
            .unwrap()
            .or(ev);
    }
    assert!(out.is_empty());
    assert_eq!(
        ev,
        Some(Event::Offer {
            name: Name::new(b"note.txt").unwrap(),
            len: Some(body.len() as u32)
        })
    );
    s.decide(true, &mut m, &mut |r| out.extend_from_slice(r));
    assert_eq!(out, [rsp::CONTINUE, 0, 3]);
    let (r, ev) = ask(
        &mut s,
        &mut m,
        &pkt(
            op::PUT | 0x80,
            &[],
            &[bytes(hdr::END_OF_BODY, &body[300..])],
        ),
    );
    assert_eq!(r[0], rsp::OK);
    assert_eq!(
        ev,
        Some(Event::Received {
            name: Name::new(b"note.txt").unwrap(),
            len: body.len() as u32
        })
    );
    assert_eq!(m.files["note.txt"], body);
    // the same name again: kept beside it
    let p = pkt(
        op::PUT | 0x80,
        &[],
        &[
            text(hdr::NAME, "note.txt"),
            four(hdr::LENGTH, 2),
            bytes(hdr::END_OF_BODY, b"hi"),
        ],
    );
    let (_, ev) = ask(&mut s, &mut m, &p);
    assert!(matches!(ev, Some(Event::Offer { .. })));
    let mut out = Vec::new();
    s.decide(true, &mut m, &mut |r| out.extend_from_slice(r));
    assert_eq!(out[0], rsp::OK);
    assert_eq!(m.files["note (2).txt"], b"hi");
}

#[test]
fn a_push_with_no_length_is_refused_unasked_where_sizes_are_needed() {
    let mut m = Mem::new();
    m.sized = true;
    let mut s = push_server(&mut m);
    let p = pkt(
        op::PUT | 0x80,
        &[],
        &[text(hdr::NAME, "x.txt"), bytes(hdr::END_OF_BODY, b"hi")],
    );
    let (r, ev) = ask(&mut s, &mut m, &p);
    assert_eq!((r[0], ev), (rsp::LENGTH_REQUIRED, None));
    // with its Length: asked as ever
    let p = pkt(
        op::PUT | 0x80,
        &[],
        &[
            text(hdr::NAME, "x.txt"),
            four(hdr::LENGTH, 2),
            bytes(hdr::END_OF_BODY, b"hi"),
        ],
    );
    let (_, ev) = ask(&mut s, &mut m, &p);
    assert!(matches!(ev, Some(Event::Offer { .. })));
}

#[test]
fn a_declined_push_ends_the_session_s_pushes() {
    let mut m = Mem::new();
    let mut s = push_server(&mut m);
    let p = pkt(
        op::PUT | 0x80,
        &[],
        &[
            text(hdr::NAME, "a.jpg"),
            four(hdr::LENGTH, 1),
            bytes(hdr::END_OF_BODY, b"x"),
        ],
    );
    ask(&mut s, &mut m, &p);
    let mut out = Vec::new();
    assert_eq!(
        s.decide(false, &mut m, &mut |r| out.extend_from_slice(r)),
        Some(Event::Stopped)
    );
    assert_eq!(out[0], rsp::FORBIDDEN);
    let (r, ev) = ask(&mut s, &mut m, &p);
    assert_eq!((r[0], ev), (rsp::FORBIDDEN, None));
    assert!(m.files.is_empty());
}

#[test]
fn a_push_withdrawn_while_the_owner_is_asked_is_let_go() {
    let mut m = Mem::new();
    let mut s = push_server(&mut m);
    let p = pkt(
        op::PUT | 0x80,
        &[],
        &[
            text(hdr::NAME, "a.jpg"),
            four(hdr::LENGTH, 1),
            bytes(hdr::END_OF_BODY, b"x"),
        ],
    );
    assert!(matches!(
        ask(&mut s, &mut m, &p).1,
        Some(Event::Offer { .. })
    ));
    let (r, ev) = ask(&mut s, &mut m, &pkt(op::ABORT, &[], &[]));
    assert_eq!((r[0], ev), (rsp::OK, Some(Event::Stopped)));
    // the owner's late answer does nothing; the next push is asked again
    assert_eq!(s.decide(true, &mut m, &mut |_| panic!("answered")), None);
    assert!(matches!(
        ask(&mut s, &mut m, &p).1,
        Some(Event::Offer { .. })
    ));
    assert!(m.files.is_empty());
}

#[test]
fn a_push_past_the_free_space_is_refused_before_a_byte() {
    let mut m = Mem::new();
    m.free = 100;
    let mut s = push_server(&mut m);
    let p = pkt(
        op::PUT,
        &[],
        &[text(hdr::NAME, "big.mp4"), four(hdr::LENGTH, 101)],
    );
    let (r, ev) = ask(&mut s, &mut m, &p);
    assert_eq!((r[0], ev), (rsp::FULL, None));
    // with no Length: stopped when the space ends, nothing left of it
    let mut s = Server::new(Profile::Browse, true, 1);
    ask(&mut s, &mut m, &connect(1024, true));
    let (r, _) = ask(
        &mut s,
        &mut m,
        &pkt(
            op::PUT,
            &[],
            &[text(hdr::NAME, "x.bin"), bytes(hdr::BODY, &[0; 80])],
        ),
    );
    assert_eq!(r[0], rsp::CONTINUE);
    let (r, ev) = ask(
        &mut s,
        &mut m,
        &pkt(op::PUT, &[], &[bytes(hdr::BODY, &[0; 80])]),
    );
    assert_eq!((r[0], ev), (rsp::FULL, Some(Event::Stopped)));
    assert!(m.files.is_empty());
    assert_eq!(m.free, 100);
}

#[test]
fn an_abort_or_a_dropped_link_leaves_no_partial_file() {
    let mut m = Mem::new();
    let mut s = Server::new(Profile::Browse, true, 1);
    ask(&mut s, &mut m, &connect(1024, true));
    let start = pkt(
        op::PUT,
        &[],
        &[
            text(hdr::NAME, "x.bin"),
            four(hdr::LENGTH, 10),
            bytes(hdr::BODY, b"12345"),
        ],
    );
    ask(&mut s, &mut m, &start);
    let (r, ev) = ask(&mut s, &mut m, &pkt(op::ABORT, &[], &[]));
    assert_eq!((r[0], ev), (rsp::OK, Some(Event::Stopped)));
    assert!(m.files.is_empty() && m.writing.is_none());
    ask(&mut s, &mut m, &start);
    s.closed(&mut m);
    assert!(m.files.is_empty() && m.writing.is_none());
    // a Length said and not met
    ask(&mut s, &mut m, &connect(1024, true));
    let short = pkt(
        op::PUT | 0x80,
        &[],
        &[
            text(hdr::NAME, "y.bin"),
            four(hdr::LENGTH, 10),
            bytes(hdr::END_OF_BODY, b"123"),
        ],
    );
    let (r, ev) = ask(&mut s, &mut m, &short);
    assert_eq!((r[0], ev), (rsp::BAD_REQUEST, Some(Event::Stopped)));
    // more than the Length said
    let long = pkt(
        op::PUT | 0x80,
        &[],
        &[
            text(hdr::NAME, "y.bin"),
            four(hdr::LENGTH, 2),
            bytes(hdr::END_OF_BODY, b"123"),
        ],
    );
    let (r, _) = ask(&mut s, &mut m, &long);
    assert_eq!(r[0], rsp::BAD_REQUEST);
    assert!(m.files.is_empty());
}

#[test]
fn browsing_needs_a_trusted_peer_and_its_target() {
    let mut m = Mem::new();
    let mut s = Server::new(Profile::Browse, false, 1);
    assert_eq!(
        ask(&mut s, &mut m, &connect(1024, true)).0[0],
        rsp::UNAUTHORIZED
    );
    let mut s = Server::new(Profile::Browse, true, 1);
    assert_eq!(
        ask(&mut s, &mut m, &connect(1024, false)).0[0],
        rsp::UNAVAILABLE
    );
    let mut s = Server::new(Profile::Push, true, 1);
    assert_eq!(
        ask(&mut s, &mut m, &connect(1024, true)).0[0],
        rsp::UNAVAILABLE
    );
    // nothing before Connect
    let mut s = Server::new(Profile::Browse, true, 1);
    let g = pkt(
        op::GET | 0x80,
        &[],
        &[bytes(hdr::TYPE, b"x-obex/folder-listing\0")],
    );
    assert_eq!(ask(&mut s, &mut m, &g).0[0], rsp::BAD_REQUEST);
    // pushes can't browse or delete
    let mut s = push_server(&mut m);
    assert_eq!(ask(&mut s, &mut m, &g).0[0], rsp::FORBIDDEN);
    let del = pkt(op::PUT | 0x80, &[], &[text(hdr::NAME, "a")]);
    assert_eq!(ask(&mut s, &mut m, &del).0[0], rsp::NOT_IMPLEMENTED);
}

/// A whole Get, packet by packet: the body.
fn get_all(s: &mut Server, m: &mut Mem, first: &[u8], max: usize) -> Vec<u8> {
    let mut body = Vec::new();
    let (mut r, _) = ask(s, m, first);
    loop {
        assert!(
            r.len() <= max,
            "a packet of {} past the peer's {max}",
            r.len()
        );
        let h = headers(&r[3..]).unwrap();
        if let Some(b) = h.body.or(h.end) {
            body.extend_from_slice(b);
        }
        if r[0] == rsp::OK {
            return body;
        }
        assert_eq!(r[0], rsp::CONTINUE);
        r = ask(
            s,
            m,
            &pkt(op::GET | 0x80, &[], &[four(hdr::CONNECTION_ID, 0x1234)]),
        )
        .0;
    }
}

#[test]
fn a_folder_lists_escaped_across_small_packets_and_paths_move() {
    let mut m = Mem::new();
    m.dirs.push("Music".into());
    m.files
        .insert("Tom & Jerry's.txt".into(), b"12345".to_vec());
    m.files.insert("Music/song.mp3".into(), std::vec![7; 3000]);
    let mut s = ftp_server(&mut m, 255);
    let list = pkt(
        op::GET | 0x80,
        &[],
        &[
            four(hdr::CONNECTION_ID, 0x1234),
            bytes(hdr::TYPE, b"x-obex/folder-listing\0"),
        ],
    );
    let x = String::from_utf8(get_all(&mut s, &mut m, &list, 255)).unwrap();
    assert!(x.starts_with("<?xml version=\"1.0\"?>"), "{x}");
    assert!(
        x.contains("<folder name=\"Music\" modified=\"20261211T070509Z\"/>"),
        "{x}"
    );
    assert!(
        x.contains("<file name=\"Tom &amp; Jerry&apos;s.txt\" size=\"5\""),
        "{x}"
    );
    assert!(!x.contains("parent-folder"));
    assert!(x.ends_with("</folder-listing>\n"));
    // into Music, its listing with the parent, a file taken whole
    let into = pkt(op::SETPATH, &[2, 0], &[text(hdr::NAME, "Music")]);
    assert_eq!(ask(&mut s, &mut m, &into).0[0], rsp::OK);
    let x = String::from_utf8(get_all(&mut s, &mut m, &list, 255)).unwrap();
    assert!(
        x.contains("<parent-folder/>") && x.contains("song.mp3"),
        "{x}"
    );
    let take = pkt(op::GET | 0x80, &[], &[text(hdr::NAME, "song.mp3")]);
    assert_eq!(get_all(&mut s, &mut m, &take, 255), std::vec![7; 3000]);
    // up, up again refused; "don't create" refused for a new one; a new one made
    assert_eq!(
        ask(&mut s, &mut m, &pkt(op::SETPATH, &[1, 0], &[])).0[0],
        rsp::OK
    );
    assert_eq!(
        ask(&mut s, &mut m, &pkt(op::SETPATH, &[1, 0], &[])).0[0],
        rsp::NOT_FOUND
    );
    assert_eq!(
        ask(
            &mut s,
            &mut m,
            &pkt(op::SETPATH, &[2, 0], &[text(hdr::NAME, "New")])
        )
        .0[0],
        rsp::NOT_FOUND
    );
    assert_eq!(
        ask(
            &mut s,
            &mut m,
            &pkt(op::SETPATH, &[0, 0], &[text(hdr::NAME, "New")])
        )
        .0[0],
        rsp::OK
    );
    assert!(m.dirs.contains(&"New".to_string()));
    // the root by an empty name; a file isn't a folder
    assert_eq!(
        ask(
            &mut s,
            &mut m,
            &pkt(op::SETPATH, &[0, 0], &[bytes(hdr::NAME, &[])])
        )
        .0[0],
        rsp::OK
    );
    assert!(s.dir().is_root());
    assert_eq!(
        ask(
            &mut s,
            &mut m,
            &pkt(
                op::SETPATH,
                &[2, 0],
                &[text(hdr::NAME, "Tom & Jerry's.txt")]
            )
        )
        .0[0],
        rsp::FORBIDDEN
    );
    // moved into Music, renamed; past the root refused
    let mv = pkt(
        op::ACTION | 0x80,
        &[],
        &[
            text(hdr::NAME, "Tom & Jerry's.txt"),
            text(hdr::DEST_NAME, "Music/b.txt"),
            bytes(hdr::ACTION_ID, &[]),
        ],
    );
    // (an Action ID is a one-byte header: written by hand)
    let mut mv2 = mv[..mv.len() - 3].to_vec();
    mv2.extend([hdr::ACTION_ID, 1]);
    let l = (mv2.len() as u16).to_be_bytes();
    mv2[1] = l[0];
    mv2[2] = l[1];
    assert_eq!(ask(&mut s, &mut m, &mv2).0[0], rsp::OK);
    assert!(m.files.contains_key("Music/b.txt"));
    let mut up = pkt(
        op::ACTION | 0x80,
        &[],
        &[text(hdr::NAME, "x"), text(hdr::DEST_NAME, "../x")],
    );
    up.extend([hdr::ACTION_ID, 1]);
    let l = (up.len() as u16).to_be_bytes();
    up[1] = l[0];
    up[2] = l[1];
    assert_eq!(ask(&mut s, &mut m, &up).0[0], rsp::FORBIDDEN);
    // deleted
    let into = pkt(op::SETPATH, &[2, 0], &[text(hdr::NAME, "Music")]);
    ask(&mut s, &mut m, &into);
    let del = pkt(op::PUT | 0x80, &[], &[text(hdr::NAME, "b.txt")]);
    assert_eq!(
        ask(&mut s, &mut m, &del),
        (std::vec![rsp::OK, 0, 3], Some(Event::Changed))
    );
    assert!(!m.files.contains_key("Music/b.txt"));
    // another session's Connection ID
    let other = pkt(
        op::GET | 0x80,
        &[],
        &[four(hdr::CONNECTION_ID, 9), text(hdr::NAME, "song.mp3")],
    );
    assert_eq!(ask(&mut s, &mut m, &other).0[0], rsp::UNAVAILABLE);
}

#[test]
fn a_packet_past_the_size_or_noise_never_panics() {
    let mut m = Mem::new();
    let mut s = push_server(&mut m);
    let mut big = std::vec![op::PUT, 0xFF, 0xFF];
    big.extend([0; 16]);
    assert!(s.input(&big, &mut m, &mut |_| {}).is_err());
    assert!(s.input(&[op::PUT, 0, 2], &mut m, &mut |_| {}).is_err());
    // noise: whatever comes, an answer or a refusal, never a panic, and
    // never two files open
    let mut x = 0x1234_5678u32;
    for round in 0..3000u32 {
        let mut s = if round.is_multiple_of(2) {
            Server::new(Profile::Push, true, 1)
        } else {
            Server::new(Profile::Browse, true, 1)
        };
        let mut m = Mem::new();
        m.files.insert("f".into(), std::vec![1; 50]);
        let _ = s.input(&connect(300, round % 2 == 1), &mut m, &mut |_| {});
        for _ in 0..6 {
            let mut p = std::vec![0u8; (x % 60) as usize + 3];
            for b in p.iter_mut() {
                x = x.wrapping_mul(1_103_515_245).wrapping_add(12_345);
                *b = (x >> 16) as u8;
            }
            p[0] = [
                op::PUT,
                op::PUT | 0x80,
                op::GET | 0x80,
                op::SETPATH,
                op::ACTION | 0x80,
                op::ABORT,
            ][(x % 6) as usize];
            let l = (p.len() as u16).to_be_bytes();
            p[1] = l[0];
            p[2] = l[1];
            if s.input(&p, &mut m, &mut |_| {}).is_err() {
                break;
            }
            s.decide(x.is_multiple_of(2), &mut m, &mut |_| {});
        }
        s.closed(&mut m);
        assert!(m.writing.is_none());
    }
}
