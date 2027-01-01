//! An old program's installer as it crosses the wall (ADR-0043 rule 11):
//! what the Installer app asks to be put on the SD card ([`Step`], the body
//! of [`ASK`]). Both sides are built from this one page.
//!
//! Rule 0: Windows Mobile's installer ran with every right there is, and
//! read the hostile file with them. Here the file is read by an app that can
//! reach nothing, and the shell takes only single steps from it: a folder of
//! its own under `Program Files`, and new files inside that.

/// The question's name; its words are its body's length.
pub const ASK: &[u8] = b"CARDINSTALL";
/// The kind a handed installer is read as ([`crate::door::handed_ask`]).
pub const KIND: &[u8] = b"cab";
/// Where programs are put on the SD card.
pub const FOLDER: &str = "Program Files";
/// The bytes of a file sent at once, at most: whole sectors but the last.
pub const PIECE: usize = 32 * 1024;
/// The longest path from the program's folder.
pub const PATH: usize = 200;

/// An answer's first byte: the step is done.
pub const DONE: u8 = 0;
/// ... it goes on: ask again.
pub const MORE: u8 = 1;
/// ... to [`Step::New`]: a folder of that name is there, nothing begun.
pub const THERE: u8 = 2;

/// One thing asked for.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Step<'a> {
    /// A folder `name` for the program; `over`: the one there is used, and
    /// a file of the same name in it replaced.
    New {
        /// Whether one that is there may be used.
        over: bool,
        /// Its name.
        name: &'a [u8],
    },
    /// A folder in it, by its path from there (`/` between names).
    Folder(&'a [u8]),
    /// A file of `size` bytes begun, last changed at `at` (the date and the
    /// time as FAT writes them).
    File {
        /// Its bytes.
        size: u32,
        /// Its date and time.
        at: [u16; 2],
        /// Its path from the program's folder.
        path: &'a [u8],
    },
    /// The file's next bytes.
    Data(&'a [u8]),
    /// The file read back from the card, compared, and given its name.
    End,
    /// All is there; the program to start is at this path (empty: none).
    Ready(&'a [u8]),
    /// Taken back: a folder made new goes with all that is in it.
    Undo,
    /// The program in folder `name` taken off the card, asked again until it
    /// is done: the shell asks the owner itself first, with what it counted.
    Remove(&'a [u8]),
    /// Whether a folder `name` is there ([`THERE`]); nothing is changed.
    Look(&'a [u8]),
}

/// A step's bytes before its last part.
pub const HEAD: usize = 9;

impl<'a> Step<'a> {
    /// Its head into `out`, how long, and the rest of it.
    #[must_use]
    pub fn put(&self, out: &mut [u8; HEAD]) -> (usize, &'a [u8]) {
        let (op, rest): (u8, &'a [u8]) = match *self {
            Self::New { over, name } => {
                out[1] = over.into();
                out[0] = 0;
                return (2, name);
            }
            Self::Folder(p) => (1, p),
            Self::File { size, at, path } => {
                out[0] = 2;
                out[1..5].copy_from_slice(&size.to_le_bytes());
                out[5..7].copy_from_slice(&at[0].to_le_bytes());
                out[7..9].copy_from_slice(&at[1].to_le_bytes());
                return (HEAD, path);
            }
            Self::Data(b) => (3, b),
            Self::End => (4, b""),
            Self::Ready(p) => (5, p),
            Self::Undo => (6, b""),
            Self::Remove(name) => (7, name),
            Self::Look(name) => (8, name),
        };
        out[0] = op;
        (1, rest)
    }

    /// The step in `b`.
    #[must_use]
    pub fn of(b: &'a [u8]) -> Option<Self> {
        let (&op, rest) = b.split_first()?;
        Some(match op {
            0 => {
                let (&over, name) = rest.split_first()?;
                Self::New {
                    over: over != 0,
                    name,
                }
            }
            1 => Self::Folder(rest),
            2 => {
                let (h, path) = rest.split_first_chunk::<{ HEAD - 1 }>()?;
                Self::File {
                    size: u32::from_le_bytes([h[0], h[1], h[2], h[3]]),
                    at: [
                        u16::from_le_bytes([h[4], h[5]]),
                        u16::from_le_bytes([h[6], h[7]]),
                    ],
                    path,
                }
            }
            3 => Self::Data(rest),
            4 => Self::End,
            5 => Self::Ready(rest),
            6 => Self::Undo,
            7 => Self::Remove(rest),
            8 => Self::Look(rest),
            _ => return None,
        })
    }

    /// The step's bytes from `at` on into `out`: how many
    /// ([`crate::Program::net_body`]).
    #[must_use]
    pub fn body(&self, at: usize, out: &mut [u8]) -> usize {
        let mut h = [0; HEAD];
        let (n, rest) = self.put(&mut h);
        let mut done = 0;
        for (from, part) in [(0, &h[..n]), (n, rest)] {
            let skip = (at + done).saturating_sub(from);
            if let Some(b) = part.get(skip..) {
                let k = b.len().min(out.len() - done);
                out[done..done + k].copy_from_slice(&b[..k]);
                done += k;
            }
        }
        done
    }

    /// How long [`Self::body`] is in all.
    #[must_use]
    pub fn len(&self) -> usize {
        let (n, rest) = self.put(&mut [0; HEAD]);
        n + rest.len()
    }

    /// Never: a step has its first byte.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_step_crosses_whole_in_pieces_of_any_length() {
        let all = [
            Step::New {
                over: true,
                name: b"Tank Ace 1944",
            },
            Step::Folder(b"data/maps"),
            Step::File {
                size: 0x0102_0304,
                at: [0x3456, 0x789A],
                path: b"tank.exe",
            },
            Step::Data(&[7; 700]),
            Step::End,
            Step::Ready(b"tank.exe"),
            Step::Undo,
            Step::Remove(b"Tank Ace 1944"),
            Step::Look(b"Tank Ace 1944"),
        ];
        for s in all {
            for by in [1, 3, 9, 512, 1024] {
                let mut got = [0; 1024];
                let mut n = 0;
                loop {
                    let to = (n + by).min(got.len());
                    let k = s.body(n, &mut got[n..to]);
                    if k == 0 {
                        break;
                    }
                    n += k;
                }
                assert_eq!(n, s.len());
                assert_eq!(Step::of(&got[..n]), Some(s));
            }
        }
        for bad in [&b""[..], b"\x00", b"\x02abc", b"\x09"] {
            assert_eq!(Step::of(bad), None);
        }
    }
}
