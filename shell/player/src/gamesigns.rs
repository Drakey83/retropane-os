//! Whether a program on a card is a game (R682: 2026-12-26), read from
//! its file and its folder; it is never run.
//!
//! Rule 0. Windows Mobile shows a program only where an installer put a
//! shortcut; launchers of the time list every program, set-up files and
//! key makers too. Ours reads what the program calls: the game keys and
//! screen (`gx.dll`), OpenGL ES or Direct3D Mobile are what a game needs
//! and an installer doesn't. One weak sign alone is never enough.
//!
//! A card's files are not to be trusted: every offset in a header is
//! checked by the reader it is handed to, every loop has an end, and a
//! damaged file is simply no game.

/// What the folder says, as the walk of the card found it.
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub struct Beside {
    /// A game library lies in the folder ([`library`]).
    pub library: bool,
    /// Files of its own lie there ([`data`]): it is unpacked, not a
    /// download.
    pub data: bool,
}

/// What a program's header says.
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub struct Header {
    /// A Windows CE program for ARM, not a library.
    pub ours: bool,
    /// It calls the game keys, OpenGL ES or Direct3D Mobile.
    pub plays: bool,
    /// It calls `DirectDraw`, as films' players do too.
    pub draws: bool,
    /// It calls a game's sound or drawing library.
    pub helped: bool,
}

/// The most libraries looked at, and sections.
const LIBRARIES: usize = 48;
const SECTIONS: usize = 24;

fn starts(name: &[u8], with: &str) -> bool {
    name.get(..with.len())
        .is_some_and(|n| n.eq_ignore_ascii_case(with.as_bytes()))
}

/// Whether `name` has `word` in it, letters of either case alike.
fn holds(name: &[u8], word: &str) -> bool {
    name.windows(word.len())
        .any(|w| w.eq_ignore_ascii_case(word.as_bytes()))
}

fn plays(library: &[u8]) -> bool {
    ["gx.dll", "libgles_c", "libegl", "d3dm"]
        .iter()
        .any(|w| starts(library, w))
}

fn helps(library: &[u8]) -> bool {
    ["fmod", "hss.", "sdl", "hekkus", "bass"]
        .iter()
        .any(|w| starts(library, w))
}

/// Whether file `name` is a library games bring along.
#[must_use]
pub fn library(name: &[u8]) -> bool {
    let end = name.len().saturating_sub(4);
    name[end..].eq_ignore_ascii_case(b".dll") && (plays(name) || helps(name))
}

/// Whether file `name` is a game's own data: not a program, a library, a
/// download or something to read.
#[must_use]
pub fn data(name: &[u8]) -> bool {
    let Some(dot) = name.iter().rposition(|&c| c == b'.') else {
        return false;
    };
    ![
        "exe", "dll", "cab", "zip", "rar", "txt", "nfo", "diz", "htm", "html", "pdf", "doc", "rtf",
        "jpg", "gif", "png", "bmp", "url", "lnk", "ini", "inf", "sfv", "db",
    ]
    .iter()
    .any(|e| name[dot + 1..].eq_ignore_ascii_case(e.as_bytes()))
}

/// Words in the name of what comes with a game and is none.
const TOOLS: [&str; 14] = [
    "setup",
    "install",
    "uninst",
    "keygen",
    "keymaker",
    "key_gen",
    "ucareg",
    "server",
    "editor",
    "config",
    "benchmark",
    "gpstest",
    "player",
    "launcher",
];

/// Tools that call the game keys, for the buttons alone.
const NO_GAMES: [&str; 3] = ["rar", "winrar", "tcpmp"];

/// Whether `name` is a tool's that looks like a game by what it calls.
#[must_use]
pub fn tool(name: &[u8]) -> bool {
    let stem = &name[..name.len().saturating_sub(4)];
    NO_GAMES
        .iter()
        .any(|k| stem.eq_ignore_ascii_case(k.as_bytes()))
}

/// Games known by their file's name that call none of the libraries a game
/// is told by: they draw to the screen themselves.
const KNOWN: [&str; 11] = [
    "wolf3d",
    "sod",
    "spvduke3d",
    "stratagus",
    "codmw2",
    "pocketeq",
    "scummvm",
    "pocketscumm",
    "pocketuae",
    "warcraft2",
    "duke3d",
];

/// Whether program `name` in folder `dir` is a game.
#[must_use]
pub fn game(dir: &[u8], name: &[u8], head: Header, beside: Beside) -> bool {
    if !head.ours || tool(name) || TOOLS.iter().any(|w| holds(name, w)) {
        return false;
    }
    let stem = &name[..name.len().saturating_sub(4)];
    let known = KNOWN
        .iter()
        .any(|k| stem.eq_ignore_ascii_case(k.as_bytes()));
    let in_games = dir
        .split(|&c| c == b'/')
        .any(|d| d.eq_ignore_ascii_case(b"games"));
    let weak = [
        in_games,
        head.draws,
        head.helped || beside.library,
        beside.data,
    ];
    head.plays || known || weak.iter().filter(|w| **w).count() >= 2
}

fn half(b: &[u8], at: usize) -> Option<usize> {
    Some(usize::from(u16::from_le_bytes(
        *b.get(at..)?.first_chunk()?,
    )))
}

fn word(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(*b.get(at..)?.first_chunk()?))
}

/// A program's header by `read` (that many bytes at an offset of the file;
/// whether they are there): some 2 KB of a file of any size.
#[optimize(size)]
pub fn header(read: &mut dyn FnMut(u32, &mut [u8]) -> bool) -> Header {
    looked(read).unwrap_or_default()
}

fn looked(read: &mut dyn FnMut(u32, &mut [u8]) -> bool) -> Option<Header> {
    let mut b = [0u8; 256];
    read(0, &mut b[..64]).then_some(())?;
    (b[..2] == *b"MZ").then_some(())?;
    let pe = word(&b, 60)?;
    // the header to the end of the import table's place in it
    read(pe, &mut b[..136]).then_some(())?;
    (b[..4] == *b"PE\0\0").then_some(())?;
    let (machine, sections) = (half(&b, 4)?, half(&b, 6)?);
    let (optional, flags) = (half(&b, 20)?, half(&b, 22)?);
    let (magic, system) = (half(&b, 24)?, half(&b, 24 + 68)?);
    let ours = matches!(machine, 0x1C0 | 0x1C2 | 0x1C4)
        && magic == 0x10B
        && system == 9
        && flags & 0x2000 == 0;
    let mut h = Header {
        ours,
        ..Header::default()
    };
    let imports = word(&b, 24 + 104)?;
    if !ours || imports == 0 || word(&b, 24 + 92)? < 2 {
        return Some(h);
    }
    let table = pe.checked_add(24 + optional as u32)?;
    // where an address of the loaded program is in the file
    let place = |rva: u32, read: &mut dyn FnMut(u32, &mut [u8]) -> bool| {
        for k in 0..sections.min(SECTIONS) as u32 {
            let mut s = [0u8; 40];
            read(table.checked_add(k * 40)?, &mut s).then_some(())?;
            let (size, at, raw) = (
                word(&s, 8)?.max(word(&s, 16)?),
                word(&s, 12)?,
                word(&s, 20)?,
            );
            if let Some(d) = rva.checked_sub(at)
                && d < size
            {
                return raw.checked_add(d);
            }
        }
        None
    };
    let mut at = place(imports, read)?;
    for _ in 0..LIBRARIES {
        let mut one = [0u8; 20];
        if !read(at, &mut one) {
            break;
        }
        let name = word(&one, 12)?;
        if name == 0 {
            break;
        }
        // (a name at the file's very end is read shorter)
        let mut text = [0u8; 16];
        if let Some(from) = place(name, read)
            && (read(from, &mut text) || read(from, &mut text[..8]))
        {
            let end = text.iter().position(|&c| c == 0).unwrap_or(text.len());
            let text = &text[..end];
            h.plays |= plays(text);
            h.helped |= helps(text);
            h.draws |= starts(text, "ddraw");
        }
        at = at.checked_add(20)?;
    }
    Some(h)
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use std::vec::Vec;

    /// A Windows CE program for ARM that calls `libraries`.
    fn program(machine: u16, libraries: &[&str]) -> Vec<u8> {
        let mut b = std::vec![0u8; 0x400];
        b[..2].copy_from_slice(b"MZ");
        b[60] = 0x80;
        let mut put = |at: usize, v: &[u8]| b[0x80 + at..0x80 + at + v.len()].copy_from_slice(v);
        put(0, b"PE\0\0");
        put(4, &machine.to_le_bytes());
        put(6, &1u16.to_le_bytes());
        put(20, &224u16.to_le_bytes());
        put(24, &0x10Bu16.to_le_bytes());
        put(24 + 68, &9u16.to_le_bytes());
        put(24 + 92, &16u32.to_le_bytes());
        put(24 + 104, &0x1000u32.to_le_bytes());
        for (at, v) in [(8, 0x1000u32), (12, 0x1000), (16, 0x1000), (20, 0x400)] {
            put(24 + 224 + at, &v.to_le_bytes());
        }
        let mut names = 20 * (libraries.len() + 1);
        let mut table = std::vec![0u8; names];
        for (k, l) in libraries.iter().enumerate() {
            table[k * 20 + 12..k * 20 + 16].copy_from_slice(&(0x1000 + names as u32).to_le_bytes());
            table.extend_from_slice(l.as_bytes());
            table.extend_from_slice(&[0; 17]);
            names = table.len();
        }
        b.extend(table);
        b
    }

    fn head(b: &[u8]) -> Header {
        header(&mut |at, out| {
            let from = (at as usize).checked_add(out.len());
            let from = from.and_then(|end| b.get(at as usize..end));
            from.map(|f| out.copy_from_slice(f)).is_some()
        })
    }

    #[test]
    fn a_game_is_told_by_what_it_calls() {
        // (an archive's tool that asks for the buttons as a game does)
        let plays = Header {
            ours: true,
            plays: true,
            ..Header::default()
        };
        let there = Beside::default();
        assert!(!game(b"Program Files/rar", b"rar.exe", plays, there));
        assert!(game(b"Games/Rarity", b"rarity.exe", plays, there));
        let no = Beside::default();
        let is = |dir: &str, name: &str, libs: &[&str], beside| {
            let h = head(&program(0x1C0, libs));
            game(dir.as_bytes(), name.as_bytes(), h, beside)
        };
        assert!(is(
            "Program Files/Jewels",
            "jewels.exe",
            &["COREDLL.dll", "GX.dll"],
            no
        ));
        assert!(is("x", "pool.exe", &["libGLES_CL.dll"], no));
        assert!(is("x", "race.exe", &["d3dmobile.dll"], no));
        // what lies in a Games folder is not all games
        assert!(!is("Games/Isles", "isles.exe", &["COREDLL.dll"], no));
        assert!(!is("Games/Isles", "Isles_Setup.exe", &["gx.dll"], no));
        assert!(!is("Games/Cube", "server.exe", &["libGLES_CL.dll"], no));
        // a film's player calls the screen too: one sign alone
        assert!(!is("Program Files/Films", "films.exe", &["ddraw.dll"], no));
        assert!(is("Games/War", "war.exe", &["ddraw.dll"], no));
        let library = Beside {
            library: true,
            data: false,
        };
        assert!(is(
            "Games/Dragons",
            "dragons.exe",
            &["COREDLL.dll"],
            library
        ));
        assert!(!is("Tools", "notes.exe", &["COREDLL.dll"], library));
        assert!(is("Games", "WOLF3D.EXE", &[], no));
        // a PC's program, or a library, never
        for b in [program(0x14C, &["gx.dll"]), {
            let mut b = program(0x1C0, &["gx.dll"]);
            b[0x80 + 23] = 0x20;
            b
        }] {
            assert!(!game(b"Games", b"wolf3d.exe", head(&b), library));
        }
        assert!(library_and_data());
    }

    fn library_and_data() -> bool {
        library(b"GX.DLL")
            && library(b"SDL_imagece.dll")
            && !library(b"zlibce.dll")
            && !library(b"gx.txt")
            && data(b"level1.pak")
            && !data(b"readme.TXT")
            && !data(b"setup.exe")
            && !data(b"noend")
    }

    /// A damaged file is no game, and never more than some reads: cut at
    /// every length, and every byte of its headers changed.
    #[test]
    fn a_damaged_program_is_read_safely() {
        let whole = program(0x1C0, &["COREDLL.dll", "gx.dll", "fmodce.dll"]);
        assert!(head(&whole).plays && head(&whole).helped);
        for n in 0..whole.len() {
            let _ = head(&whole[..n]);
        }
        for at in (0..0x80 + 24 + 224 + 40).chain(0x400..whole.len()) {
            for v in [0u8, 1, 0x7F, 0x80, 0xFF] {
                let mut b = whole.clone();
                b[at] = v;
                let mut reads = 0u32;
                header(&mut |from, out| {
                    reads += 1;
                    let end = (from as usize).checked_add(out.len());
                    let f = end.and_then(|end| b.get(from as usize..end));
                    f.map(|f| out.copy_from_slice(f)).is_some()
                });
                assert!(reads < 2_600, "{reads} reads, byte {at} as {v}");
            }
        }
    }

    /// His SD card's programs, as listed when it was in the PC (`local/`,
    /// none of it in the repository): which are taken. The list has what
    /// each calls but not its processor, nor the other files beside it.
    #[test]
    fn his_card_s_programs() {
        let root = std::path::PathBuf::from(std::env::var_os("USERPROFILE").unwrap_or_default())
            .join("retropane-os/local/apps");
        let Ok(scan) = std::fs::read_to_string(root.join("card-gles-scan.txt")) else {
            return;
        };
        let rows: Vec<(&str, &str, std::string::String)> = scan
            .lines()
            .filter_map(|l| {
                let (path, calls) = l.split_once('\t')?;
                let (dir, name) = path.rsplit_once('\\')?;
                Some((dir, name, calls.to_lowercase()))
            })
            .collect();
        let (mut taken, mut left) = (0, 0);
        for (dir, name, calls) in &rows {
            if !name.to_lowercase().ends_with(".exe") {
                continue;
            }
            let h = Header {
                ours: true,
                plays: calls.contains(" gx") || calls.contains("libgles_c"),
                draws: calls.contains("ddraw"),
                helped: false,
            };
            let beside = Beside {
                library: rows.iter().any(|r| r.0 == *dir && library(r.1.as_bytes())),
                data: false,
            };
            let at = dir[3..].replace('\\', "/");
            let yes = game(at.as_bytes(), name.as_bytes(), h, beside);
            (taken, left) = (taken + u32::from(yes), left + u32::from(!yes));
            std::println!("{}\t{dir}\\{name}", if yes { "TAKEN" } else { "left" });
        }
        std::println!("{taken} taken, {left} left");
    }
}
