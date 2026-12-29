//! The run log's words written back on the PC (os-slim F10).
//!
//! `rp_log!` lines leave the X51v as records: `\x01`, their words' place in
//! the image's `.rplog` section in hex, each value after a `\x1f`, then
//! `\x02` (`lib/log-macro`). The words stay in the ELF (`boot/link.x` keeps
//! `.rplog` out of the loaded image), so the PC turns each record back into
//! the line `write!` would have written before anything reads the log: the
//! emulator's checks, the card log, the user. A log names the build that
//! wrote it (`rplog: build <id>`, the ELF's GNU build-id, first in a run's
//! log): its words come from that ELF, from `target/` or `local/builds`.
//!
//! Rule 0: `defmt`'s PC side (`defmt-print`) decodes from the ELF given on
//! its command line and trusts it; ours finds the ELF by the id the log
//! carries and leaves a record it can't place as it came, marked, so a
//! wrong or missing build never shows a wrong line as a right one.

use std::path::{Path, PathBuf};

/// A build's words: its `.rplog` section's address and bytes.
#[derive(Clone, Debug, Default)]
pub struct Words {
    at: u64,
    bytes: Vec<u8>,
}

/// What precedes a log's build id (a plain line, `rp-today`'s first).
pub const BUILD_LINE: &str = "rplog: build ";

/// An ELF's section `name`: its address and bytes.
fn section(elf: &[u8], name: &str) -> Option<(u64, Vec<u8>)> {
    let u16_at = |o: usize| Some(u16::from_le_bytes(elf.get(o..o + 2)?.try_into().ok()?));
    let u32_at = |o: usize| Some(u32::from_le_bytes(elf.get(o..o + 4)?.try_into().ok()?));
    if elf.get(..5) != Some(b"\x7fELF\x01") {
        return None;
    }
    let shoff = u32_at(0x20)? as usize;
    let shnum = usize::from(u16_at(0x30)?);
    let shstr = usize::from(u16_at(0x32)?);
    let sh = |i: usize| {
        let o = shoff + i * 40;
        Some((
            u32_at(o)?,
            u32_at(o + 12)?,
            u32_at(o + 16)? as usize,
            u32_at(o + 20)? as usize,
        ))
    };
    let (_, _, names_at, _) = sh(shstr)?;
    for i in 0..shnum {
        let (n, addr, off, size) = sh(i)?;
        let s = elf.get(names_at + n as usize..)?;
        let s = &s[..s.iter().position(|&b| b == 0)?];
        if s == name.as_bytes() {
            return Some((u64::from(addr), elf.get(off..off + size)?.to_vec()));
        }
    }
    None
}

impl Words {
    /// The words of the ELF `elf` (none if it has no `.rplog`).
    #[must_use]
    pub fn of_elf(elf: &[u8]) -> Self {
        section(elf, ".rplog").map_or_else(Self::default, |(at, bytes)| Self { at, bytes })
    }

    /// [`Self::of_elf`] of the file at `path`.
    #[must_use]
    pub fn of(path: &Path) -> Self {
        std::fs::read(path)
            .map(|e| Self::of_elf(&e))
            .unwrap_or_default()
    }

    /// The words at `at`, up to their end (a zero).
    fn at(&self, at: u64) -> Option<&[u8]> {
        let s = self
            .bytes
            .get(usize::try_from(at.checked_sub(self.at)?).ok()?..)?;
        Some(&s[..s.iter().position(|&b| b == 0)?])
    }

    /// One record's line: the words at `at` with `values` in their
    /// placeholders. `None` if there are no such words or the values
    /// don't fit them.
    #[must_use]
    pub fn line(&self, at: u64, values: &[&[u8]]) -> Option<Vec<u8>> {
        let w = self.at(at)?;
        let mut out = Vec::with_capacity(w.len() + 16);
        let mut v = values.iter();
        let mut i = 0;
        while i < w.len() {
            match (w[i], w.get(i + 1)) {
                (b'{', Some(b'{')) | (b'}', Some(b'}')) => {
                    out.push(w[i]);
                    i += 2;
                }
                (b'{', _) => {
                    out.extend_from_slice(v.next()?);
                    i += w[i..].iter().position(|&b| b == b'}')? + 1;
                }
                (b, _) => {
                    out.push(b);
                    i += 1;
                }
            }
        }
        v.next().is_none().then_some(out)
    }
}

/// The GNU build-id of the ELF `elf`, in hex (what `rplog: build` says).
#[must_use]
pub fn build_id(elf: &[u8]) -> Option<String> {
    let (_, note) = section(elf, ".note.gnu.build-id")?;
    // namesz, descsz, type, "GNU\0", the id
    let namesz = u32::from_le_bytes(note.get(..4)?.try_into().ok()?) as usize;
    let descsz = u32::from_le_bytes(note.get(4..8)?.try_into().ok()?) as usize;
    let at = 12 + namesz.div_ceil(4) * 4;
    let id = note.get(at..at + descsz)?;
    Some(id.iter().map(|b| format!("{b:02x}")).collect())
}

/// Where a build's ELF may be: the `rp-today` just built (whichever
/// target), the emulator's variants (`target/emu/<name>.elf`: each check's
/// own build, whose records read `[rplog ?]` without it), then the kept
/// ones (`local/builds`, newest first).
fn places(root: &Path) -> Vec<PathBuf> {
    let mut places = vec![
        crate::arm_release(root).join("rp-today"),
        crate::target_dir(root).join("thumbv5te-x51v-none-eabi/release/rp-today"),
    ];
    if let Ok(d) = crate::emu::emu_dir(root).map(std::fs::read_dir) {
        places.extend(
            d.into_iter()
                .flatten()
                .flatten()
                .map(|e| e.path())
                .filter(|p| p.extension().is_some_and(|x| x == "elf")),
        );
    }
    if let Ok(d) = std::fs::read_dir(root.join("local").join("builds")) {
        let mut kept: Vec<PathBuf> = d.flatten().map(|e| e.path()).collect();
        kept.sort();
        kept.reverse();
        places.extend(kept);
    }
    places
}

/// The ELF whose build-id is `id`, of [`places`].
#[must_use]
pub fn find_build(root: &Path, id: &str) -> Option<PathBuf> {
    places(root)
        .into_iter()
        .find(|p| std::fs::read(p).ok().and_then(|e| build_id(&e)).as_deref() == Some(id))
}

/// Where every OS build's words are kept by build id: the main checkout's
/// `local/words`, one place for all of its worktrees. A kit is often built in
/// one checkout and its log read in another, and `local/builds` names a
/// build by its commit, so the next build of that commit takes its place
/// (kit 20, 2026-12-25: both at once, and its log couldn't be read).
fn words_dir(root: &Path) -> Option<PathBuf> {
    let o = std::process::Command::new("git")
        .args(["rev-parse", "--path-format=absolute", "--git-common-dir"])
        .current_dir(root)
        .output()
        .ok()
        .filter(|o| o.status.success())?;
    let common = PathBuf::from(String::from_utf8(o.stdout).ok()?.trim());
    Some(common.parent()?.join("local").join("words"))
}

/// Keeps the words of the build `elf` (about 32 KB) in `dir` under its id.
fn keep_in(dir: &Path, elf: &[u8]) -> Option<PathBuf> {
    let (id, (at, bytes)) = (build_id(elf)?, section(elf, ".rplog")?);
    let to = dir.join(format!("{id}.words"));
    std::fs::create_dir_all(dir).ok()?;
    std::fs::write(&to, [&at.to_le_bytes()[..], &bytes].concat()).ok()?;
    Some(to)
}

/// The words kept in `dir` for the build `id`.
fn kept_in(dir: &Path, id: &str) -> Option<Words> {
    // an id off a log is a file's name only when it is one
    if id.is_empty() || !id.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let file = std::fs::read(dir.join(format!("{id}.words"))).ok()?;
    let (at, bytes) = file.split_first_chunk::<8>()?;
    Some(Words {
        at: u64::from_le_bytes(*at),
        bytes: bytes.to_vec(),
    })
}

/// Keeps the words of the OS build `elf` for good, for any checkout.
pub fn keep_words(root: &Path, elf: &Path) {
    let kept = words_dir(root)
        .zip(std::fs::read(elf).ok())
        .and_then(|(d, e)| keep_in(&d, &e));
    if kept.is_none() {
        eprintln!("    its log's words not kept: another checkout can't read its log");
    }
}

/// The words of the build `id`, each build's read once a process (the
/// readers that take a whole log at a time decode it again at each read).
fn words_of_build(root: &Path, id: &str) -> Option<Words> {
    static KNOWN: std::sync::Mutex<Vec<(String, Words)>> = std::sync::Mutex::new(Vec::new());
    let mut known = KNOWN.lock().ok()?;
    if let Some((_, w)) = known.iter().find(|(k, _)| k == id) {
        return Some(w.clone());
    }
    let w = match words_dir(root).and_then(|d| kept_in(&d, id)) {
        Some(w) => w,
        None => Words::of(&find_build(root, id)?),
    };
    known.push((id.to_owned(), w.clone()));
    Some(w)
}

/// [`text`] as a string (the readers' form), the bytes not UTF-8 replaced.
#[must_use]
pub fn text_lossy(log: &[u8]) -> String {
    String::from_utf8_lossy(&text(&crate::workspace_root(), log)).into_owned()
}

/// Turns records back into lines as the bytes arrive, a chunk at a time
/// (a record may be cut between chunks: it waits for its end). Text
/// outside records passes through as it came.
#[derive(Debug, Default)]
pub struct Stream {
    words: Words,
    root: Option<PathBuf>,
    record: Option<Vec<u8>>,
    line: Vec<u8>,
}

impl Stream {
    /// A stream with `words` from the start (the image just built), or
    /// none (`root`: found by the build line the log carries).
    #[must_use]
    pub fn new(words: Words, root: Option<PathBuf>) -> Self {
        Self {
            words,
            root,
            record: None,
            line: Vec::new(),
        }
    }

    /// `chunk`'s bytes with every record whole in them written back.
    pub fn push(&mut self, chunk: &[u8]) -> Vec<u8> {
        let mut out = Vec::with_capacity(chunk.len() + 64);
        for &b in chunk {
            if let Some(r) = &mut self.record {
                if b == 0x02 {
                    let r = self.record.take().unwrap_or_default();
                    out.extend(self.decode(&r));
                } else if b == b'\n' || r.len() > 4096 {
                    // a record cut short (its end lost): as it came
                    let r = self.record.take().unwrap_or_default();
                    out.extend_from_slice(b"[rplog cut] ");
                    out.extend_from_slice(&r);
                    out.push(b);
                } else {
                    r.push(b);
                }
                continue;
            }
            if b == 0x01 {
                self.record = Some(Vec::new());
                continue;
            }
            out.push(b);
            self.see(b);
        }
        out
    }

    /// Watches the plain text for the build line, to find the words.
    fn see(&mut self, b: u8) {
        if b != b'\n' {
            if self.line.len() < 256 {
                self.line.push(b);
            }
            return;
        }
        let line = std::mem::take(&mut self.line);
        let line = String::from_utf8_lossy(&line);
        if let (Some(i), Some(root)) = (line.find(BUILD_LINE), &self.root) {
            let id = line[i + BUILD_LINE.len()..].trim();
            if let Some(w) = words_of_build(root, id) {
                self.words = w;
            }
        }
    }

    /// One record (between `\x01` and `\x02`) as its line, or as it came,
    /// marked, if its words aren't known.
    fn decode(&self, r: &[u8]) -> Vec<u8> {
        let mut parts = r.split(|&b| b == 0x1f);
        let at = parts
            .next()
            .and_then(|h| std::str::from_utf8(h).ok())
            .and_then(|h| u64::from_str_radix(h, 16).ok());
        let values: Vec<&[u8]> = parts.collect();
        if let Some(line) = at.and_then(|at| self.words.line(at, &values)) {
            return line;
        }
        let mut raw = b"[rplog ?] ".to_vec();
        for (k, part) in r.split(|&b| b == 0x1f).enumerate() {
            if k > 0 {
                raw.push(b'|');
            }
            raw.extend_from_slice(part);
        }
        raw
    }
}

/// A whole log (the card's, the loader's) written back: its words from
/// the build line it carries.
#[must_use]
pub fn text(root: &Path, log: &[u8]) -> Vec<u8> {
    Stream::new(Words::default(), Some(root.to_path_buf())).push(log)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words() -> Words {
        Words {
            at: 0x100,
            bytes: b"tls: loaded in {} us, {x:>5} {{ok}}\0none\0".to_vec(),
        }
    }

    #[test]
    fn a_build_s_words_are_found_by_its_id_alone() {
        let d = std::env::temp_dir().join(format!("rp-words-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let mut file = 0x100u64.to_le_bytes().to_vec();
        file.extend_from_slice(&words().bytes);
        std::fs::write(d.join("c01c.words"), file).unwrap();
        let w = kept_in(&d, "c01c").unwrap();
        assert_eq!((w.at, w.bytes), (words().at, words().bytes));
        assert!(kept_in(&d, "c01d").is_none() && kept_in(&d, "../c01c").is_none());
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn a_record_reads_back_as_its_line() {
        let mut s = Stream::new(words(), None);
        let out = s.push(b"before\n\x01100\x1f12\x1f    7\x02\nafter\n\x01124\x02\n");
        assert_eq!(
            out,
            b"before\ntls: loaded in 12 us,     7 {ok}\nafter\nnone\n"
        );
    }

    /// emu-today's profile replay had its log back as `[rplog ?]` records:
    /// its image is a variant's, and only the main build was looked at.
    #[test]
    fn a_variants_words_are_looked_for_too() {
        let root = std::env::temp_dir().join(format!("rplog-places-{}", std::process::id()));
        let dir = crate::emu::emu_dir(&root).expect("the emulator's folder");
        let elf = dir.join("rp-today-rp_today_replay.elf");
        std::fs::write(&elf, b"x").expect("an ELF");
        std::fs::write(dir.join("rp-today.bin"), b"x").expect("a raw image");
        let found = places(&root);
        let _ = std::fs::remove_dir_all(&root);
        assert!(found.contains(&elf), "{found:?}");
        assert!(!found.iter().any(|p| p.ends_with("rp-today.bin")));
    }

    /// The emulator's log kept in `RP_LOG_AT` (its folder), read as
    /// `ram_log` joins it: nothing unread, a record across the join whole.
    #[test]
    #[ignore = "needs RP_LOG_AT"]
    fn a_kept_emulator_log_reads_past_its_first_part() {
        let at = PathBuf::from(std::env::var("RP_LOG_AT").unwrap());
        let mut log = std::fs::read(at.join("game-log.bin")).unwrap()[16..].to_vec();
        let n = std::fs::read(at.join("game-log-extra.bin")).unwrap();
        let n = u32::from_le_bytes([n[0], n[1], n[2], n[3]]) as usize;
        log.extend(&std::fs::read(at.join("game-log-more.bin")).unwrap()[..n]);
        let t = text_lossy(&log);
        eprintln!(
            "unread {}, cut {}, Pages opened {}",
            t.matches("[rplog ?]").count(),
            t.matches("[rplog cut]").count(),
            t.matches("program: Pages back warm").count()
        );
        assert!(!t.contains("[rplog ?]") && !t.contains("[rplog cut]"));
    }

    /// The log of an emulator run that was cut off, in words: `RP_LOG_AT`'s
    /// `game-log.bin` as `game-log.txt` beside it.
    #[test]
    #[ignore = "needs RP_LOG_AT"]
    fn a_cut_off_runs_log_is_put_in_words() {
        let at = PathBuf::from(std::env::var("RP_LOG_AT").unwrap());
        let b = std::fs::read(at.join("game-log.bin")).unwrap();
        let used = u32::from_le_bytes([b[4], b[5], b[6], b[7]]) as usize;
        let t = text_lossy(&b[16..(16 + used).min(b.len())]);
        std::fs::write(at.join("game-log.txt"), &t).unwrap();
        assert!(!t.contains("[rplog ?]"));
    }

    #[test]
    fn a_record_cut_between_chunks_waits_for_its_end() {
        let mut s = Stream::new(words(), None);
        let mut out = s.push(b"\x01100\x1f1");
        out.extend(s.push(b"2\x1f3\x02\n"));
        assert_eq!(out, b"tls: loaded in 12 us, 3 {ok}\n");
    }

    #[test]
    fn a_record_that_doesnt_fit_its_words_is_kept_and_marked() {
        let mut s = Stream::new(words(), None);
        // one value for two placeholders; a place with no words
        assert_eq!(s.push(b"\x01100\x1f12\x02"), b"[rplog ?] 100|12");
        assert_eq!(s.push(b"\x01999\x02"), b"[rplog ?] 999");
        // its end lost: the line ends it
        assert_eq!(s.push(b"\x01100\x1f1\nnext"), b"[rplog cut] 100\x1f1\nnext");
    }
}
