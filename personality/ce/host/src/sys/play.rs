//! `PlaySoundW` and `sndPlaySoundW`: a whole sound file, from the card, the
//! program's memory or its own file, by one call.
//!
//! Rule 0. Windows Mobile hands the name to the sound server, which reads it
//! and plays it as if by `waveOut`. Here it is that: one `waveOut` of the
//! program's own with the file as its one buffer, mixed with the rest, with
//! no other process and no copy of a sound that is in memory already.

use rp_ce_api::Dll;

use super::desk::desk;
use super::{Cx, Fun, Sys, library, res, wave};

const NOW: u32 = 1;
const IN_MEMORY: u32 = 4;
const AGAIN: u32 = 8;
const NOT_OVER_ANOTHER: u32 = 0x10;
const BY_NAME: u32 = 0x1_0000;
const IN_ITS_FILE: u32 = 0x4_0004;
/// The longest file played: ones for this are a second or two.
const MOST: u32 = 4 << 20;

/// What plays: its `waveOut`, its buffer's header, and the file read for it
/// (0: it was in memory).
#[derive(Clone, Copy, Debug)]
pub struct Playing {
    h: u32,
    header: u32,
    file: u32,
}

/// One of `waveOut`'s own, with `a`.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn ask(cx: &Cx<'_>, f: Fun, a: &[u32]) -> u64 {
    let at = cx.alloc(4 * a.len() as u32);
    if at == 0 {
        return 1;
    }
    cx.put(at, a);
    let r = f(&Cx::new(cx.m, at));
    cx.free(at);
    r
}

/// What plays ends, and what it had goes back.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn stop(cx: &Cx<'_>) {
    if let Some(p) = desk(cx, |d| d.playing.take()) {
        ask(cx, wave::reset, &[p.h]);
        ask(cx, wave::close, &[p.h]);
        cx.free(p.header);
        cx.free(p.file);
    }
}

/// Whether the one that plays isn't over.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn busy(cx: &Cx<'_>) -> bool {
    const DONE: u32 = 1;
    let now = desk(cx, |d| d.playing);
    now.is_some_and(|p| cx.word(p.header + 16) & DONE == 0)
}

/// The file `name` read into memory: where; 0: it isn't there, or no sound.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn read(cx: &Cx<'_>, name: u32) -> u32 {
    let mode = cx.alloc(8);
    cx.put(mode, &[0x62_0072, 0]); // "rb"
    let f = cx.m.system(Sys::OpenFile, [name, mode, 0, 0]);
    cx.free(mode);
    if f == 0 {
        return 0;
    }
    let mut at = 0;
    let head = cx.alloc(8);
    if cx.m.system(Sys::ReadFile, [head, 1, 8, f]) == 8 {
        let [mark, len] = cx.words::<2>(head);
        if mark == RIFF && len <= MOST {
            at = cx.alloc(len + 8);
        }
        if at != 0 {
            cx.put(at, &[mark, len]);
            let got = cx.m.system(Sys::ReadFile, [at + 8, 1, len, f]);
            cx.put(at + 4, &[got]);
        }
    }
    cx.free(head);
    cx.m.system(Sys::CloseFile, [f, 0, 0, 0]);
    at
}

const RIFF: u32 = u32::from_le_bytes(*b"RIFF");

/// Where a sound file's format and its samples lie, and how long these are.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn parts(cx: &Cx<'_>, file: u32) -> Option<(u32, u32, u32)> {
    let [mark, len, kind] = cx.words::<3>(file);
    if mark != RIFF || kind != u32::from_le_bytes(*b"WAVE") || len > MOST {
        return None;
    }
    let end = 8 + len;
    let (mut at, mut format) = (12, None);
    while at + 8 <= end {
        let [mark, n] = cx.words::<2>(file + at);
        at += 8;
        let left = end - at;
        if mark == u32::from_le_bytes(*b"fmt ") && n.min(left) >= 16 {
            format = Some(file + at);
        } else if mark == u32::from_le_bytes(*b"data") {
            // (many files say more than they hold)
            return format.map(|f| (f, file + at, n.min(left)));
        }
        at += n.min(left).next_multiple_of(2);
    }
    None
}

/// A sound: its name or place, whose file, how.
#[cfg_attr(target_os = "none", optimize(size), instruction_set(arm::t32))]
fn play(cx: &Cx<'_>, name: u32, module: u32, how: u32) -> u64 {
    if how & NOT_OVER_ANOTHER != 0 && busy(cx) {
        return 0;
    }
    stop(cx);
    if name == 0 {
        return 1;
    }
    let (at, file) = if how & IN_ITS_FILE == IN_ITS_FILE {
        let found = res::named(cx, module, "WAVE", name);
        (found.map_or(0, |f| f.0), 0)
    } else if how & IN_MEMORY != 0 {
        (name, 0)
    } else if how & BY_NAME != 0 || name >> 16 == 0 {
        // (one of the system's own sounds: this one has none of that name)
        return 0;
    } else {
        let at = read(cx, name);
        (at, at)
    };
    let found = if at == 0 { None } else { parts(cx, at) };
    let Some((format, data, len)) = found else {
        cx.free(file);
        return 0;
    };
    let header = cx.alloc(36);
    let to = cx.alloc(4);
    let opened = header != 0 && to != 0 && ask(cx, wave::open, &[to, 0, format, 0, 0, 0]) == 0;
    let h = if opened { cx.word(to) } else { 0 };
    cx.free(to);
    if !opened {
        cx.free(header);
        cx.free(file);
        return 0;
    }
    // (first and last of a loop, for ever)
    let (marks, times) = if how & AGAIN != 0 { (0xC, !0) } else { (0, 0) };
    cx.put(header, &[data, len, 0, 0, marks, times, 0, 0, 0]);
    desk(cx, |d| d.playing = Some(Playing { h, header, file }));
    ask(cx, wave::prepare, &[h, header, 32]);
    ask(cx, wave::write, &[h, header, 32]);
    if how & (NOW | AGAIN) == 0 {
        while busy(cx) {
            cx.m.nap(10);
        }
        stop(cx);
    }
    1
}

library!(small Dll::Coredll, LIST, FUNS, 0, {
    "PlaySoundW" => |c| play(c, c.n(0), c.n(1), c.n(2)),
    "sndPlaySoundW" => |c| play(c, c.n(0), 0, c.n(1)),
});

#[cfg(test)]
mod tests {
    use super::super::pretend::Pretend;
    use super::*;

    /// A sound of four samples, with a part nobody knows before them.
    fn sound(says: u32) -> Vec<u8> {
        let mut f = Vec::new();
        let words: &[u32] = &[RIFF, 50, u32::from_le_bytes(*b"WAVE")];
        f.extend(words.iter().flat_map(|w| w.to_le_bytes()));
        f.extend(b"LIST\x02\0\0\0ab");
        f.extend(b"fmt \x10\0\0\0\x01\0\x01\0");
        f.extend([8000u32, 8000].iter().flat_map(|w| w.to_le_bytes()));
        f.extend([1, 0, 8, 0]);
        f.extend(b"data");
        f.extend(says.to_le_bytes());
        f.extend([128, 255, 0, 128]);
        f
    }

    #[test]
    fn a_sound_in_memory_is_played_and_the_next_ends_it() {
        for says in [4, 4000] {
            let p = Pretend::new();
            let at = p.put(&sound(says));
            assert_eq!(p.core("PlaySoundW", &[at, 0, IN_MEMORY | NOW]), 1);
            let want = [0, 127 << 8, -128 << 8, 0];
            assert_eq!(p.voices.borrow()[0].samples, want, "{says}");
            assert_eq!(p.core("PlaySoundW", &[at, 0, IN_MEMORY | NOW | 0x10]), 0);
            assert_eq!(p.core("PlaySoundW", &[0, 0, 0]), 1);
            assert!(p.voices.borrow().iter().all(|v| v.over));
        }
    }

    #[test]
    fn what_is_no_sound_plays_nothing() {
        let p = Pretend::new();
        let good = sound(4);
        for n in 0..44 {
            let mut f = good.clone();
            f[n] ^= 0x40;
            f.resize(80, 0);
            let at = p.put(&f);
            p.core("PlaySoundW", &[at, 0, IN_MEMORY | NOW]);
        }
        let at = p.put(&[0; 64]);
        assert_eq!(p.core("PlaySoundW", &[at, 0, IN_MEMORY]), 0);
    }
}
