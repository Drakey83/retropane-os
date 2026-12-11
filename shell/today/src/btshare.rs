//! The shared folder of Bluetooth file transfer (R677 O2b): `Bluetooth`
//! on the storage the OS runs from (the owner's rule: storage follows the
//! install; today the OS's own card, through the same volume as the
//! bonds), as `rp_bt::obex::Files`.
//!
//! Rule 0. Windows Mobile's Widcomm wrote a pushed file as it came and
//! left the part on the card when a transfer broke; ours finds one free
//! run as long as the file first (`stage`: the sender's Length, which
//! every phone and Windows send, and Android requires), writes whole
//! sectors into it as the packets come, and links the file only once it is
//! whole (`commit`): a broken transfer leaves nothing on the card, and the
//! FAT is written once, not per packet.
//!
//! The work area (the path being written or read, the staged run, a
//! partial sector) lives with the session in Bluetooth's scratch
//! ([`Work`]), never in the OS's budgeted RAM.

use rp_bt::obex::{Dir, Entry, Fail, Files, Name};
use rp_fat::AnyVolume;
use rp_hal_api::BlockDevice;

/// The shared folder at the volume's root.
pub const ROOT: &str = "Bluetooth";
const SECTOR: usize = 512;
/// The longest path: the root, eight folders and a name of 255 bytes each.
const PATH: usize = 2400;

/// What a transfer has under way.
pub struct Work {
    path: [u8; PATH],
    plen: u16,
    staged: Option<rp_fat::Staged>,
    /// A zero-length file asked for (nothing to stage).
    empty: bool,
    sector: [u8; SECTOR],
    fill: u16,
    /// The next sector of the run to write.
    at: u32,
    /// The file being read.
    rpath: [u8; PATH],
    rlen: u16,
    /// A lookup's, a listing's or a removal's path (never the transfer's).
    tmp: [u8; PATH],
}

impl Work {
    /// The work area made straight into `slot` (in a scratch region).
    pub fn make(slot: &mut core::mem::MaybeUninit<Self>) -> &mut Self {
        rp_hal_mem::in_place!(slot, Work {
            path: @each 0,
            plen: 0,
            staged: None,
            empty: false,
            sector: @each 0,
            fill: 0,
            at: 0,
            rpath: @each 0,
            rlen: 0,
            tmp: @each 0,
        })
    }
}

/// `ROOT/dir.../name` into `out`, as text; `None` if too long.
fn join<'o>(out: &'o mut [u8], dir: &Dir, name: Option<&Name>) -> Option<&'o str> {
    let mut n = 0;
    let mut put = |b: &[u8]| -> Option<()> {
        out.get_mut(n..n + b.len())?.copy_from_slice(b);
        n += b.len();
        Some(())
    };
    put(ROOT.as_bytes())?;
    for d in dir.names() {
        put(b"/")?;
        put(d.get())?;
    }
    if let Some(name) = name {
        put(b"/")?;
        put(name.get())?;
    }
    core::str::from_utf8(&out[..n]).ok()
}

fn fail(e: rp_fat::Error) -> Fail {
    match e {
        rp_fat::Error::NotFound => Fail::NotFound,
        rp_fat::Error::Exists => Fail::Exists,
        rp_fat::Error::NoRoom | rp_fat::Error::Fragmented => Fail::Full,
        rp_fat::Error::NotEmpty => Fail::NotEmpty,
        _ => Fail::Io,
    }
}

/// The shared folder on volume `start` of `dev`, with its work area.
pub struct Shared<'a, D: BlockDevice> {
    /// The OS's storage and its volume's first sector (`None`: none).
    pub dev: Option<(&'a mut D, u32)>,
    /// The transfer's work area.
    pub work: &'a mut Work,
}

impl<D: BlockDevice> Shared<'_, D> {
    /// Runs `f` on the volume mounted, with the card's scratch.
    fn vol<R>(
        &mut self,
        f: impl FnOnce(&mut AnyVolume<&mut D>, &mut [u8], &mut Work) -> Result<R, Fail>,
    ) -> Result<R, Fail> {
        let (d, start) = self.dev.as_mut().ok_or(Fail::Io)?;
        rp_hal_x51v::cardsink::settle_sd();
        let mut v = AnyVolume::mount(&mut **d, *start).map_err(|_| Fail::Io)?;
        let w = &mut *self.work;
        rp_today::cardread::with(|scratch| f(&mut v, scratch, w))
    }

    /// The entry `name` of `dir`: whether a folder, and its size.
    fn find(&mut self, dir: &Dir, name: &Name) -> Option<(bool, u64)> {
        let want = name.get();
        self.vol(|v, _, w| {
            let p = join(&mut w.tmp, dir, None).ok_or(Fail::Io)?;
            let mut hit = None;
            v.list(p, &mut |n, folder, size| {
                if hit.is_none() && n.eq_ignore_ascii_case(want) {
                    hit = Some((folder, size));
                }
            })
            .map_err(fail)?;
            hit.ok_or(Fail::NotFound)
        })
        .ok()
    }
}

impl<D: BlockDevice> Files for Shared<'_, D> {
    fn entry(&mut self, dir: &Dir, k: u32) -> Option<Entry> {
        self.vol(|v, _, w| {
            let p = join(&mut w.tmp, dir, None).ok_or(Fail::Io)?;
            let (mut i, mut hit) = (0u32, None);
            v.list(p, &mut |n, folder, size| {
                if n == b"." || n == b".." || hit.is_some() {
                    return;
                }
                if i == k
                    && let Ok(name) = Name::new(n)
                {
                    hit = Some(Entry {
                        name,
                        folder,
                        size: u32::try_from(size).unwrap_or(u32::MAX),
                        modified: None,
                    });
                }
                i += 1;
            })
            .map_err(fail)?;
            hit.ok_or(Fail::NotFound)
        })
        .ok()
    }

    fn kind(&mut self, dir: &Dir, name: &Name) -> Option<bool> {
        self.find(dir, name).map(|(folder, _)| folder)
    }

    fn make_dir(&mut self, dir: &Dir, name: &Name) -> Result<(), Fail> {
        self.vol(|v, scratch, w| {
            let mkdir = |v: &mut AnyVolume<&mut D>, p: &str, s: &mut [u8]| match v {
                AnyVolume::Fat(f) => f.mkdir(p, s),
                AnyVolume::ExFat(f) => f.mkdir(p, s),
            };
            // the shared folder itself first, if this is its first folder
            match mkdir(v, ROOT, scratch) {
                Ok(()) | Err(rp_fat::Error::Exists) => {}
                Err(e) => return Err(fail(e)),
            }
            let p = join(&mut w.tmp, dir, Some(name)).ok_or(Fail::Io)?;
            mkdir(v, p, scratch).map_err(fail)
        })
    }

    fn free(&mut self) -> u64 {
        // the volume's size: only the streaming check reads it, and every
        // push here has a length checked by `fits` first
        self.vol(|v, _, _| Ok(v.bytes())).unwrap_or(0)
    }

    fn fits(&mut self, len: u64) -> bool {
        // the question the write asks (one free run that long), before the
        // owner is asked (audit C118)
        let Ok(len) = usize::try_from(len) else {
            return false;
        };
        self.vol(|v, scratch, _| v.fits(len, scratch).map_err(|_| Fail::Io))
            .unwrap_or(false)
    }

    fn needs_length(&self) -> bool {
        true
    }

    fn create(&mut self, dir: &Dir, name: &Name, len: Option<u32>) -> Result<(), Fail> {
        let len = len.ok_or(Fail::Io)?;
        self.vol(|v, scratch, w| {
            let n = join(&mut w.path, dir, Some(name)).ok_or(Fail::Io)?.len();
            w.plen = n as u16;
            w.fill = 0;
            w.at = 0;
            w.empty = len == 0;
            w.staged = None;
            if len > 0 {
                let p = core::str::from_utf8(&w.path[..n]).map_err(|_| Fail::Io)?;
                w.staged = Some(v.stage(p, len as usize, scratch).map_err(fail)?);
            }
            Ok(())
        })
    }

    fn write(&mut self, mut bytes: &[u8]) -> Result<(), Fail> {
        self.vol(|v, _, w| {
            let s = w.staged.ok_or(Fail::Io)?;
            while !bytes.is_empty() {
                let fill = usize::from(w.fill);
                if fill == 0 && bytes.len() >= SECTOR {
                    // whole sectors straight from the packet
                    let k = bytes.len() / SECTOR * SECTOR;
                    v.stage_write(&s, w.at, &bytes[..k]).map_err(fail)?;
                    w.at += (k / SECTOR) as u32;
                    bytes = &bytes[k..];
                    continue;
                }
                let k = (SECTOR - fill).min(bytes.len());
                w.sector[fill..fill + k].copy_from_slice(&bytes[..k]);
                w.fill += k as u16;
                bytes = &bytes[k..];
                if usize::from(w.fill) == SECTOR {
                    v.stage_write(&s, w.at, &w.sector).map_err(fail)?;
                    w.at += 1;
                    w.fill = 0;
                }
            }
            Ok(())
        })
    }

    fn finish(&mut self) -> Result<(), Fail> {
        self.vol(|v, scratch, w| {
            let n = usize::from(w.plen);
            let p = core::str::from_utf8(&w.path[..n]).map_err(|_| Fail::Io)?;
            if w.empty {
                return v.put(p, &[], scratch).map(|_| ()).map_err(fail);
            }
            let s = w.staged.take().ok_or(Fail::Io)?;
            let fill = usize::from(w.fill);
            if fill > 0 {
                w.sector[fill..].fill(0);
                v.stage_write(&s, w.at, &w.sector).map_err(fail)?;
                w.fill = 0;
            }
            v.commit(p, s, scratch).map(|_| ()).map_err(fail)
        })
    }

    fn discard(&mut self) {
        // a staged run is never linked: nothing of the file on the card
        self.work.staged = None;
        self.work.empty = false;
        self.work.fill = 0;
    }

    fn open(&mut self, dir: &Dir, name: &Name) -> Result<u32, Fail> {
        match self.find(dir, name) {
            Some((false, size)) => {
                let w = &mut *self.work;
                let n = join(&mut w.rpath, dir, Some(name)).ok_or(Fail::Io)?.len();
                w.rlen = n as u16;
                u32::try_from(size).map_err(|_| Fail::Io)
            }
            Some((true, _)) => Err(Fail::Exists),
            None => Err(Fail::NotFound),
        }
    }

    fn read(&mut self, at: u32, out: &mut [u8]) -> Result<usize, Fail> {
        self.vol(|v, scratch, w| {
            let p = core::str::from_utf8(&w.rpath[..usize::from(w.rlen)]).map_err(|_| Fail::Io)?;
            let mut n = 0;
            v.read_range(p, u64::from(at), out.len() as u64, scratch, &mut |chunk| {
                let k = chunk.len().min(out.len() - n);
                out[n..n + k].copy_from_slice(&chunk[..k]);
                n += k;
            })
            .map_err(fail)?;
            Ok(n)
        })
    }

    fn remove(&mut self, dir: &Dir, name: &Name) -> Result<(), Fail> {
        self.vol(|v, _, w| {
            let p = join(&mut w.tmp, dir, Some(name)).ok_or(Fail::Io)?;
            v.remove(p).map_err(fail)
        })
    }

    fn rename(&mut self, dir: &Dir, name: &Name, to: &Dir, to_name: &Name) -> Result<(), Fail> {
        // the card's rename (audit C117): new entries on the same clusters,
        // then the old ones gone; the second path in the read's room (a
        // read never spans a rename: its file is opened again first)
        self.vol(|v, scratch, w| {
            w.rlen = 0;
            let from = join(&mut w.tmp, dir, Some(name)).ok_or(Fail::Io)?;
            let dest = join(&mut w.rpath, to, Some(to_name)).ok_or(Fail::Io)?;
            v.rename(from, dest, scratch).map_err(fail)
        })
    }

    fn copy(&mut self, dir: &Dir, name: &Name, to: &Dir, to_name: &Name) -> Result<(), Fail> {
        // a copy is a read of the one into a staged run of the other, a
        // piece at a time through the partial sector's room
        let len = self.open(dir, name)?;
        self.create(to, to_name, Some(len))?;
        let mut at = 0u32;
        let mut buf = [0u8; SECTOR];
        while at < len {
            let k = self.read(at, &mut buf)?;
            if k == 0 {
                self.discard();
                return Err(Fail::Io);
            }
            if let Err(e) = self.write(&buf[..k]) {
                self.discard();
                return Err(e);
            }
            at += k as u32;
        }
        self.finish()
    }
}
