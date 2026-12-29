//! R1055: the radio's three lists on the card from the start (2026-12-24).
//! A kit's staging reads the station directory on this PC and writes the
//! files the X51v itself writes (`RetroPane/Radio/*.rpd`), with the X51v's
//! own reader, line and writer (`rp_player::radiodir`), so they are byte
//! for byte the kind it keeps: Radio opens on them at once with no
//! network, and the X51v reads each anew a day on, in the background.
//!
//! Iterate: Windows Media Player's and every station app's directory came
//! over the network on first use (an empty list and a spinner); ours ships
//! with the catalog in the device's own format and only refreshes it.

use rp_player::radiodir::{
    self as dir, Catalog, GENRES, HEAD, ISO, Kind, List, NAME, PER_GENRE, PER_PLACE, PLACES,
    POPULAR, Reader, Writer,
};
use rp_player::{radionew, radiorom};
use std::path::Path;

/// One part's answer, read on this PC (the mirrors in turn).
fn fetch(list: List, part: u8, place: &[u8]) -> Result<Vec<u8>, String> {
    let mut last = String::new();
    for mirror in 0..dir::MIRRORS.len() {
        let mut url = [0u8; 200];
        let n = dir::address(list, part, mirror, place, false, &mut url);
        let url = std::str::from_utf8(&url[..n]).map_err(|e| e.to_string())?;
        let out = std::process::Command::new("curl.exe")
            .args(["-s", "-f", "--max-time", "60", "-A", "RetroPane/1.0", url])
            .output()
            .map_err(|e| format!("curl: {e}"))?;
        if out.status.success() && !out.stdout.is_empty() {
            return Ok(out.stdout);
        }
        last = format!("{url}: curl {}", out.status);
    }
    Err(last)
}

/// `list`'s file as the X51v writes it, read whole now (`day`: today).
fn build(list: List, day: u32) -> Result<Vec<u8>, String> {
    let mut file = vec![0u8; HEAD];
    let mut put = |sector: u32, b: &[u8]| {
        let at = sector as usize * 512;
        if file.len() < at + b.len() {
            file.resize(at + b.len(), 0);
        }
        file[at..at + b.len()].copy_from_slice(b);
        true
    };
    let mut w = Writer::new(matches!(list, List::Genres | List::Places));
    let mut places: Vec<([u8; 2], Vec<u8>)> = Vec::new();
    if list == List::Places {
        let body = fetch(list, 0, b"")?;
        let mut r = Reader::new();
        r.feed(&body, &mut |r| {
            let (cc, c) = (r.get(ISO), dir::country(r.get(NAME)));
            if places.len() < PLACES
                && cc.len() == 2
                && cc.iter().all(u8::is_ascii_alphabetic)
                && !c.is_empty()
            {
                places.push(([cc[0], cc[1]], c[..c.len().min(32)].to_vec()));
            }
        });
    }
    let parts: Vec<u8> = match list {
        List::Popular => vec![0],
        List::Genres => (0..GENRES.len() as u8).collect(),
        List::Places => (1..=places.len() as u8).collect(),
    };
    for part in parts {
        let (cc, name) = match list {
            List::Places => {
                let p = &places[usize::from(part) - 1];
                (p.0.to_vec(), p.1.clone())
            }
            _ => (Vec::new(), Vec::new()),
        };
        let per = match list {
            List::Popular => POPULAR,
            List::Genres => PER_GENRE,
            List::Places => PER_PLACE,
        };
        let body = fetch(list, part, &cc)?;
        let mut kept = 0;
        let mut r = Reader::new();
        r.feed(&body, &mut |r| {
            if kept >= per {
                return;
            }
            let kind = match list {
                List::Genres => Kind::Genre(GENRES[usize::from(part) % GENRES.len()].0),
                List::Places => Kind::Place(&name),
                List::Popular => Kind::Popular,
            };
            let mut lb = [0u8; dir::LINE_MAX];
            if let Some((n, (g0, g1))) = dir::line(r, kind, &mut lb)
                && w.add(&lb[..n], &lb[g0..g1], &mut put)
            {
                kept += 1;
            }
        });
    }
    let len = w
        .finish(day, &mut put)
        .ok_or_else(|| format!("{}: no stations", list.path()))?;
    file.truncate(len);
    Ok(file)
}

/// A URL read whole on this PC (compressed on the wire), the mirrors in
/// turn (`path` after the host).
fn fetch_path(path: &str, secs: u32) -> Result<Vec<u8>, String> {
    let mut last = String::new();
    for host in dir::MIRRORS {
        let url = format!("https://{host}{path}");
        let out = std::process::Command::new("curl.exe")
            .args([
                "-s",
                "-f",
                "--compressed",
                "--max-time",
                &secs.to_string(),
                "-A",
                "RetroPane/1.0",
                &url,
            ])
            .output()
            .map_err(|e| format!("curl: {e}"))?;
        if out.status.success() && !out.stdout.is_empty() {
            return Ok(out.stdout);
        }
        last = format!("{url}: curl {}", out.status);
    }
    Err(last)
}

/// Every station the directory has, as it answers.
fn every() -> Result<Vec<u8>, String> {
    fetch_path("/json/stations?hidebroken=true&limit=200000", 600)
}

/// R1055 stage B: the whole catalog's file (see [`dir::CATALOG`]) from the
/// directory's every station: each one the X51v plays as its list line,
/// the most voted first, its name's, first tags' and country's words
/// indexed.
///
/// `body`: the directory's answer ([`every`]).
pub fn catalog_of(day: u32, body: &[u8]) -> Result<Vec<u8>, String> {
    let mut st: Vec<(u32, Vec<u8>, Vec<[u8; dir::KEY]>)> = Vec::new();
    // the newest change it holds: the X51v asks from there. (The last of
    // `stations/changed?reverse=true`, asked for before, is the oldest one
    // the directory remembers: eleven months of changes.)
    let mut seen = [b'0'; 19];
    let mut r = Reader::new();
    r.feed(body, &mut |r| {
        if let Some(m) = radionew::moment(r.get(dir::CHANGED)) {
            seen = seen.max(m);
        }
        let mut lb = [0u8; dir::LINE_MAX];
        let Some((n, _)) = dir::line(r, Kind::Popular, &mut lb) else {
            return;
        };
        let mut keys = Vec::new();
        let mut add = |w: &[u8]| {
            let k = dir::key_of(w);
            if !keys.contains(&k) {
                keys.push(k);
            }
        };
        dir::words_of(r.get(NAME), &mut add);
        for t in r.get(dir::TAGS).split(|&c| c == b',').take(3) {
            dir::words_of(t, &mut add);
        }
        dir::words_of(dir::country(r.get(dir::COUNTRY)), &mut add);
        st.push((r.count(dir::VOTES), lb[..n].to_vec(), keys));
    });
    if st.is_empty() {
        return Err("the directory gave no stations".into());
    }
    st.sort_by_key(|s| std::cmp::Reverse(s.0));
    let mut lines = Vec::new();
    let mut entries: Vec<([u8; dir::KEY], u32)> = Vec::new();
    for (_, line, keys) in &st {
        let off = lines.len() as u32;
        entries.extend(keys.iter().map(|k| (*k, off)));
        lines.extend_from_slice(line);
    }
    entries.sort();
    let lines_at = 512u32;
    let index_at = lines_at + lines.len() as u32;
    let mut marks: Vec<u32> = st.iter().map(|s| radionew::mark(&s.1)).collect();
    marks.sort_unstable();
    let c = Catalog {
        day,
        total: st.len() as u32,
        lines_at,
        lines_len: lines.len() as u32,
        index_at,
        index_n: entries.len() as u32,
        seen,
        marks_at: index_at + (entries.len() * dir::ENTRY) as u32,
        marks_n: marks.len() as u32,
    };
    let mut file = c.write().to_vec();
    file.extend_from_slice(&lines);
    for (k, o) in entries {
        file.extend_from_slice(&k);
        file.extend_from_slice(&o.to_le_bytes());
    }
    file.extend(marks.iter().flat_map(|m| m.to_le_bytes()));
    Ok(file)
}

/// The lists written onto `card` where it has none, or one more than a
/// day old (the X51v's own newer copy is never replaced). A list the
/// directory doesn't give now is left as it is: the X51v reads it itself.
pub fn stage(card: &Path) {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let day = (now / 86_400) as u32;
    for list in [List::Popular, List::Genres, List::Places] {
        let to = card.join(list.path());
        let kept = std::fs::read(&to)
            .ok()
            .and_then(|b| dir::Head::read(&b[..b.len().min(HEAD)]))
            .filter(|h| h.total > 0 && h.day != dir::SHORT_DAY && h.day + 1 > day);
        if kept.is_some() {
            eprintln!("    radio: {} on the card is today's: kept", list.path());
            continue;
        }
        match build(list, day) {
            Ok(b) => {
                let ok = to
                    .parent()
                    .is_some_and(|d| std::fs::create_dir_all(d).is_ok())
                    && std::fs::write(&to, &b).is_ok();
                eprintln!(
                    "    radio: {} {} ({} KB, read on this PC: Radio opens on it at once, R1055)",
                    list.path(),
                    if ok { "written" } else { "NOT written" },
                    b.len() >> 10
                );
            }
            Err(e) => eprintln!(
                "    radio: {} not read on this PC ({e}): the X51v reads it",
                list.path()
            ),
        }
    }
    let (all, set) = (card.join(dir::CATALOG), card.join(radiorom::PATH));
    let all_kept = std::fs::read(&all)
        .ok()
        .and_then(|b| Catalog::read(&b))
        .is_some_and(|c| c.total > 0 && c.marks_n > 0 && c.day + 1 > day);
    let set_kept = std::fs::read(&set)
        .ok()
        .and_then(|b| radiorom::Head::read(&b))
        .is_some_and(|h| h.total > 0 && h.day + 1 > day);
    if all_kept && set_kept {
        eprintln!("    radio: every station on the card is today's: kept");
        return;
    }
    // (asked for once, for both)
    let body = match every() {
        Ok(b) => b,
        Err(e) => {
            eprintln!(
                "    radio: the stations not read on this PC ({e}): the X51v searches online"
            );
            return;
        }
    };
    let put = |to: &Path, name: &str, made: Result<Vec<u8>, String>| match made {
        Ok(b) => eprintln!(
            "    radio: {name} {} ({} KB)",
            if std::fs::write(to, &b).is_ok() {
                "written"
            } else {
                "NOT written"
            },
            b.len() >> 10
        ),
        Err(e) => eprintln!("    radio: {name} not made: {e}"),
    };
    // R1121: the installed set's, searched with no network and no card
    if !set_kept {
        put(
            &set,
            radiorom::PATH,
            crate::radiorom::pack(day, &body).map(|(b, z)| {
                eprintln!("    the station list packed: {z}");
                b
            }),
        );
    }
    // R1055: the card's own, which takes the day's changes
    if !all_kept {
        put(&all, dir::CATALOG, catalog_of(day, &body));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The writer's file as the X51v reads it back: its index first.
    #[test]
    fn a_file_built_here_reads_back_as_the_x51vs() {
        let mut file = vec![0u8; HEAD];
        let mut put = |sector: u32, b: &[u8]| {
            let at = sector as usize * 512;
            if file.len() < at + b.len() {
                file.resize(at + b.len(), 0);
            }
            file[at..at + b.len()].copy_from_slice(b);
            true
        };
        let mut w = Writer::new(false);
        assert!(w.add(
            b"Z\thttp://a/b\tA\tJazz\t128K MP3\t5\tradio:x\n",
            b"Jazz",
            &mut put
        ));
        let len = w.finish(20_000, &mut put).unwrap();
        file.truncate(len);
        let h = dir::Head::read(&file[..HEAD]).unwrap();
        assert_eq!((h.day, h.total), (20_000, 1));
    }

    /// The changes since an older answer of the directory, as the X51v
    /// reads them (network: run by hand, `RP_SEED_BODY=<an older
    /// stations?hidebroken=true answer> cargo test -p xtask radioseed --
    /// --ignored --nocapture`).
    #[test]
    #[ignore = "reads the internet"]
    fn the_real_directorys_changes_since_an_older_answer() {
        use rp_player::radionew::{Changes, Ids, Next, Update};
        let Ok(old) = std::env::var("RP_SEED_BODY") else {
            return;
        };
        let file = catalog_of(1, &std::fs::read(old).unwrap()).unwrap();
        let c = Catalog::read(&file).unwrap();
        let (mut reads, mut u) = (0, Update::new());
        let mut read = |at: u32, out: &mut [u8]| {
            reads += 1;
            out.copy_from_slice(&file[at as usize..at as usize + out.len()]);
            out.len()
        };
        let body =
            fetch_path("/json/stations/lastchange?hidebroken=true&limit=10000", 300).unwrap();
        let h = Changes::none(&c).unwrap();
        let (ids, mut room) = (Ids::new(), vec![0u8; 32 * 1024]);
        let (mut r, mut at, mut next) = (Reader::new(), 0, Next::More);
        for piece in body.chunks(1024) {
            r.feed(piece, &mut |r| {
                if next == Next::More {
                    next = u.station(r, &c, &h, &ids, &mut read, &mut room);
                }
            });
            at += piece.len();
            if next != Next::More {
                break;
            }
        }
        let mut len = 0;
        let new = u.file(&h, &mut |_, _| 0, &room, &mut |_, b| {
            len += b.len();
            true
        });
        eprintln!(
            "catalog {} stations, {} bytes, seen {}; {} looked at in {at} bytes and {reads} reads, {} news, {len} bytes, full {}, {next:?}",
            c.total,
            file.len(),
            String::from_utf8_lossy(&c.seen),
            u.looked,
            u.news(),
            u.full,
        );
        assert!(new.is_some() && next != Next::Failed);
    }

    /// The real directory read into a folder (network: run by hand,
    /// `RP_SEED_DIR=<folder> cargo test -p xtask radioseed -- --ignored`).
    #[test]
    #[ignore = "reads the internet"]
    fn the_lists_built_from_the_real_directory() {
        let to = std::env::var("RP_SEED_DIR").expect("RP_SEED_DIR");
        stage(Path::new(&to));
        for l in [List::Popular, List::Genres, List::Places] {
            let b = std::fs::read(Path::new(&to).join(l.path())).unwrap();
            let h = dir::Head::read(&b[..HEAD]).unwrap();
            eprintln!("{}: {} stations, {} bytes", l.path(), h.total, b.len());
            assert!(h.total > 0);
        }
        let b = std::fs::read(Path::new(&to).join(dir::CATALOG)).unwrap();
        let c = Catalog::read(&b).unwrap();
        let mut read = |at: u32, out: &mut [u8]| {
            let at = at as usize;
            let n = out.len().min(b.len().saturating_sub(at));
            out[..n].copy_from_slice(&b[at..at + n]);
            n
        };
        for q in [&b"jazz"[..], b"bbc radio", b"lofi", b"france", b"kexp"] {
            let mut first = Vec::new();
            let n = dir::search(&c, q, &mut read, &mut |l| {
                if first.is_empty() {
                    first = l.to_vec();
                }
                true
            });
            eprintln!(
                "{:?}: {n} found, first {:?}",
                String::from_utf8_lossy(q),
                String::from_utf8_lossy(&first[..first.len().min(90)])
            );
            assert!(n > 0);
        }
    }
}
