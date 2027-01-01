//! What a file is, by the letters after its last dot: its icon and its name
//! in words. Which app opens it is the OS's to say (ADR-0045 rule 7).

use rp_app::words;

use crate::art;
use crate::shelf::kind;

/// A file's kind.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    /// A folder.
    Folder,
    /// Text.
    Text,
    /// A document of a word processor.
    Document,
    /// A table.
    Sheet,
    /// A PDF.
    Pdf,
    /// A picture.
    Picture,
    /// Music, and a list of it.
    Music,
    /// A film.
    Video,
    /// Contacts.
    Contact,
    /// A calendar.
    Calendar,
    /// Many files in one.
    Archive,
    /// A program.
    Program,
    /// Anything else.
    Other,
}

const BY: [(Kind, &[&[u8]]); 11] = [
    (Kind::Text, &[b"txt", b"log", b"ini", b"md", b"csv"]),
    (
        Kind::Document,
        &[b"doc", b"docx", b"rtf", b"psw", b"pwi", b"htm", b"html"],
    ),
    (Kind::Sheet, &[b"xls", b"xlsx", b"pxl"]),
    (Kind::Pdf, &[b"pdf"]),
    (Kind::Picture, &[b"jpg", b"jpeg", b"png", b"gif", b"bmp"]),
    (
        Kind::Music,
        &[
            b"mp3", b"m4a", b"m4b", b"aac", b"flac", b"ogg", b"oga", b"opus", b"wma", b"wav",
            b"aif", b"aiff", b"m3u", b"m3u8", b"pls",
        ],
    ),
    (
        Kind::Video,
        &[
            b"mp4", b"m4v", b"mov", b"avi", b"wmv", b"asf", b"mkv", b"webm", b"mpg", b"mpeg",
            b"3gp", b"divx", b"flv", b"ts",
        ],
    ),
    (Kind::Contact, &[b"vcf"]),
    (Kind::Calendar, &[b"ics"]),
    (
        Kind::Archive,
        &[b"zip", b"cab", b"rar", b"7z", b"gz", b"tar"],
    ),
    (Kind::Program, &[b"exe", b"dll", b"lnk", b"pak", b"bin"]),
];

/// The kind of what is called `name`.
#[must_use]
pub fn of(name: &[u8], folder: bool) -> Kind {
    if folder {
        return Kind::Folder;
    }
    let k = kind(name);
    BY.iter()
        .find(|(_, all)| all.iter().any(|e| e.eq_ignore_ascii_case(k)))
        .map_or(Kind::Other, |b| b.0)
}

impl Kind {
    /// In words.
    #[must_use]
    pub const fn words(self) -> &'static [u8] {
        match self {
            Self::Folder => b"Folder",
            Self::Text => b"Text",
            Self::Document => b"Document",
            Self::Sheet => b"Spreadsheet",
            Self::Pdf => b"PDF",
            Self::Picture => b"Picture",
            Self::Music => b"Music",
            Self::Video => b"Video",
            Self::Contact => b"Contacts",
            Self::Calendar => b"Calendar",
            Self::Archive => b"Archive",
            Self::Program => b"Program",
            Self::Other => b"File",
        }
    }
}

/// The icon of what is called `name` (`art::PIECES`' number).
#[must_use]
pub fn icon(name: &[u8], folder: bool) -> usize {
    match of(name, folder) {
        Kind::Folder => {
            let is = |w: &[u8]| words::order(name, w).is_eq();
            if is(b"Music") {
                art::MUSIC_FOLDER
            } else if is(b"Pictures") || is(b"DCIM") || is(b"Photos") {
                art::PICTURES_FOLDER
            } else if is(b"Videos") {
                art::VIDEO_FOLDER
            } else if is(b"Documents") {
                art::DOCUMENTS_FOLDER
            } else if is(b"Games") {
                art::GAMES_FOLDER
            } else {
                art::FOLDER
            }
        }
        Kind::Text | Kind::Contact | Kind::Calendar | Kind::Other => art::TEXT_FILE,
        Kind::Document => art::DOCUMENT_FILE,
        Kind::Sheet => art::SHEET_FILE,
        Kind::Pdf => art::PDF_FILE,
        Kind::Picture => art::PICTURE_FILE,
        Kind::Music => art::MUSIC_FILE,
        Kind::Video => art::VIDEO_FILE,
        Kind::Archive => art::ARCHIVE,
        Kind::Program => art::PROGRAM_FILE,
    }
}
