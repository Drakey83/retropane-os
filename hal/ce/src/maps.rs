//! A file opened as memory (`CreateFileMapping`, `MapViewOfFile`), and
//! memory a program shares with itself by a handle (ADR-0043 rule 8).
//!
//! Rule 0. Windows Mobile gives a view pages with nothing in them: each
//! first touch is a fault, a trip to the file system's process and a read
//! of 4 KiB through its cache. Here a view is one read of just the part
//! asked for, from the card into the program's own memory, and no touch of
//! it costs anything after. What a program may write goes back when the
//! view ends, is flushed, or the program ends.
//!
//! There are as many as the program asks for: SDL's pictures on Windows CE
//! are each a mapping of their own past 64 KiB, and a game holds dozens
//! (Warcraft II's first mission ended at the 17th while there were 16
//! places). A place is taken from the heap when one is first needed.

use alloc::vec::Vec;

/// The most mappings and views at a time: what a handle has room to name.
const MOST: usize = 1 << 12;
/// Where a handle has its turn, above its place.
const TURN: u32 = 14;
/// Handles here, beside `files`' and `threads`' own.
const HANDLES: u32 = 0x4200_0000;
/// A mapping of memory alone has this for its file.
pub const NO_FILE: u32 = !0;

/// `ERROR_ACCESS_DENIED`.
pub const DENIED: u32 = 5;
/// `ERROR_INVALID_HANDLE`.
pub const BAD_HANDLE: u32 = 6;
/// `ERROR_NOT_ENOUGH_MEMORY`.
pub const NO_ROOM: u32 = 8;
/// `ERROR_INVALID_PARAMETER`.
pub const BAD_PARAMETER: u32 = 87;
/// `ERROR_INVALID_ADDRESS`.
pub const BAD_ADDRESS: u32 = 487;

/// A mapping.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Map {
    /// Its file's handle, or [`NO_FILE`].
    pub file: u32,
    /// Its memory where it has no file.
    pub base: usize,
    /// How long it is.
    pub size: u32,
    /// Its views may be written.
    pub write: bool,
    /// Its handle and its views: 0 is a free place.
    uses: u8,
    /// The handle is still open.
    open: bool,
    turn: u8,
}

/// A part of one as memory.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct View {
    /// Where it is; 0: a free place.
    pub at: usize,
    /// Its mapping's file.
    pub file: u32,
    /// Where in the file.
    pub from: u32,
    /// How much.
    pub len: u32,
    /// The program may write it.
    pub write: bool,
    map: u16,
}

/// The handle of place `k` in its `turn`.
fn handle(k: usize, turn: u8) -> u32 {
    HANDLES | u32::from(turn) << TURN | (k as u32) << 2
}

/// Room for one more in `all`.
fn one_more<T>(all: &mut Vec<T>) -> Result<(), u32> {
    if all.len() >= MOST {
        return Err(NO_ROOM);
    }
    all.try_reserve(1).map_err(|_| NO_ROOM)
}

/// Every mapping and view of the program.
pub struct Maps {
    maps: Vec<Map>,
    views: Vec<View>,
}

impl Maps {
    #[must_use]
    /// None yet.
    pub const fn new() -> Self {
        Self {
            maps: Vec::new(),
            views: Vec::new(),
        }
    }

    /// A mapping's handle.
    ///
    /// # Errors
    /// [`NO_ROOM`]: too many are open.
    pub fn add(&mut self, file: u32, base: usize, size: u32, write: bool) -> Result<u32, u32> {
        let free = self.maps.iter().position(|m| m.uses == 0);
        let k = free.unwrap_or(self.maps.len());
        let turn = free.map_or(1, |k| self.maps[k].turn.wrapping_add(1));
        let m = Map {
            file,
            base,
            size,
            write,
            uses: 1,
            open: true,
            turn,
        };
        if free.is_some() {
            self.maps[k] = m;
        } else {
            one_more(&mut self.maps)?;
            self.maps.push(m);
        }
        Ok(handle(k, turn))
    }

    /// Whether `h` is one of these, open or not.
    #[must_use]
    pub const fn mine(h: u32) -> bool {
        h & 0xFF00_0000 == HANDLES
    }

    fn place(&self, h: u32) -> Result<usize, u32> {
        let k = (h >> 2) as usize % MOST;
        let m = self.maps.get(k).filter(|m| m.open).ok_or(BAD_HANDLE)?;
        (h == handle(k, m.turn)).then_some(k).ok_or(BAD_HANDLE)
    }

    /// The part `len` long (0: to its end) from `from` of `h`, held until
    /// [`Self::seen`] or [`Self::let_go`]: what to read, its `at` not known.
    ///
    /// # Errors
    /// The handle, the right to write, or a part not inside.
    pub fn look(&mut self, h: u32, write: bool, from: u32, len: u32) -> Result<(Map, View), u32> {
        let k = self.place(h)?;
        let m = &mut self.maps[k];
        if write && !m.write {
            return Err(DENIED);
        }
        let left = m
            .size
            .checked_sub(from)
            .filter(|&n| n != 0)
            .ok_or(BAD_PARAMETER)?;
        let len = if len == 0 { left } else { len };
        if len > left {
            return Err(DENIED);
        }
        if !self.views.iter().any(|v| v.at == 0) {
            one_more(&mut self.views)?;
        }
        m.uses = m.uses.checked_add(1).ok_or(NO_ROOM)?;
        let v = View {
            at: 0,
            file: m.file,
            from,
            len,
            write,
            map: k as u16,
        };
        Ok((*m, v))
    }

    /// The view is at `at` now; false: there is no room for it.
    #[must_use]
    pub fn seen(&mut self, v: View, at: usize) -> bool {
        let v = View { at, ..v };
        if let Some(p) = self.views.iter_mut().find(|p| p.at == 0) {
            *p = v;
            return true;
        }
        let room = one_more(&mut self.views).is_ok();
        if room {
            self.views.push(v);
        }
        room
    }

    /// The view at `at`.
    #[must_use]
    pub fn at(&self, at: usize) -> Option<View> {
        self.views.iter().find(|v| at != 0 && v.at == at).copied()
    }

    /// Where the `n`th place's view is, 0 where it has none; `None`: past
    /// the last place.
    #[must_use]
    pub fn nth(&self, n: usize) -> Option<usize> {
        self.views.get(n).map(|v| v.at)
    }

    /// The view at `at` is none any more.
    pub fn drop_view(&mut self, at: usize) {
        if let Some(v) = self.views.iter_mut().find(|v| v.at == at) {
            v.at = 0;
        }
    }

    /// One use of `v`'s mapping less: the mapping, if that was the last.
    pub fn let_go(&mut self, v: View) -> Option<Map> {
        self.less(usize::from(v.map))
    }

    /// The handle is closed; the mapping, if no view is left of it.
    ///
    /// # Errors
    /// [`BAD_HANDLE`].
    pub fn close(&mut self, h: u32) -> Result<Option<Map>, u32> {
        let k = self.place(h)?;
        self.maps[k].open = false;
        Ok(self.less(k))
    }

    /// Whether a mapping still uses `file`: closed by the program then, it
    /// stays open until the last view ends, as on Windows Mobile (Quake 3
    /// closes both handles as soon as it has its view).
    #[must_use]
    pub fn holds(&self, file: u32) -> bool {
        self.maps.iter().any(|m| m.uses > 0 && m.file == file)
    }

    fn less(&mut self, k: usize) -> Option<Map> {
        let m = &mut self.maps[k];
        m.uses = m.uses.saturating_sub(1);
        (m.uses == 0).then_some(*m)
    }
}

impl Default for Maps {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_stays_open_until_its_last_view_ends() {
        let mut t = Maps::new();
        let h = t.add(7, 0, 100_000, false).unwrap();
        let (_, a) = t.look(h, false, 0, 0).unwrap();
        assert_eq!((a.from, a.len, a.file), (0, 100_000, 7), "the whole");
        assert!(t.seen(a, 0x1000));
        let (_, b) = t.look(h, false, 65_536, 10).unwrap();
        assert!(t.seen(b, 0x9000));
        // Closed first, as most programs do: the views stay good.
        assert_eq!(t.close(h), Ok(None));
        assert_eq!(t.close(h), Err(BAD_HANDLE), "closed once");
        assert!(t.holds(7) && !t.holds(8));
        assert_eq!(t.look(h, false, 0, 0).unwrap_err(), BAD_HANDLE);
        let v = t.at(0x9000).unwrap();
        assert_eq!((v.from, v.len), (65_536, 10));
        t.drop_view(0x9000);
        assert_eq!(t.let_go(v), None);
        let v = t.at(0x1000).unwrap();
        t.drop_view(0x1000);
        assert_eq!(t.let_go(v).map(|m| m.file), Some(7), "now it closes");
        assert!(t.at(0x1000).is_none() && t.at(0).is_none() && !t.holds(7));
        // The place is given again, and the old handle isn't it.
        let again = t.add(8, 0, 1, true).unwrap();
        assert!(again != h && Maps::mine(again) && t.close(h).is_err());
    }

    #[test]
    fn a_view_is_inside_its_file_and_no_more_than_it_may() {
        let mut t = Maps::new();
        let h = t.add(7, 0, 5_000, false).unwrap();
        for (write, from, len, e) in [
            (true, 0, 0, DENIED),
            (false, 5_000, 0, BAD_PARAMETER),
            (false, u32::MAX, 1, BAD_PARAMETER),
            (false, 4_000, 1_001, DENIED),
            (false, 1, u32::MAX, DENIED),
        ] {
            assert_eq!(t.look(h, write, from, len).unwrap_err(), e);
        }
        assert_eq!(t.close(h).unwrap().unwrap().file, 7, "none was held");
        // As many as a game's pictures, each its own; then every place a
        // handle can name: an error, and nothing held by it.
        let all: Vec<u32> = (0..MOST)
            .map(|k| {
                let h = t.add(NO_FILE, k * 64 + 64, 16, true).unwrap();
                let (_, v) = t.look(h, true, 0, 0).unwrap();
                assert!(t.seen(v, k * 64 + 64) && Maps::mine(h));
                h
            })
            .collect();
        assert_eq!(t.add(1, 0, 1, false), Err(NO_ROOM));
        assert_eq!(t.look(all[0], true, 0, 0).unwrap_err(), NO_ROOM);
        for (k, &h) in all.iter().enumerate() {
            let v = t.at(k * 64 + 64).unwrap();
            t.drop_view(v.at);
            assert_eq!(t.let_go(v), None);
            assert_eq!(t.close(h).unwrap().unwrap().base, k * 64 + 64);
        }
        assert!(t.add(1, 0, 1, false).is_ok(), "their places are free");
    }
}
