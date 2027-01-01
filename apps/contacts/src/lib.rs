//! Contacts, version 2 ([contacts-rule0.md](../../../docs/design/contacts-rule0.md)):
//! an app program ([`rp_app::Program`]).
//!
//! Iterate, don't imitate (rule 0): Windows Mobile 5 listed "Last, First"
//! rows and kept numbers exactly as typed; iOS and Google give everyone a
//! face (a photo or coloured initials), format numbers as typed and
//! suggest addresses. Ours does all three on the X51v: a favourites grid
//! and avatars painted once into the picture store, numbers formatted for
//! their country while typing from a few bytes a country, capitals at each
//! word in names and addresses, and addresses suggested over whatever
//! connection there is.

#![no_std]
#![forbid(unsafe_code)]

use rp_app::Text;
use rp_app::did;
use rp_app::kit::{self, DIM, TEXT, tint};
use rp_app::menu::{self, Menu, Setting};
use rp_app::words;
use rp_app::{Ctx, Event, Field, Frame, Key, MARGIN, Pic, Program, Rect, Reply, W, WIDE};
use rp_pim::contact::{Address, Day};
use rp_pim::phone;
use rp_pim::store::{Kind, tag};

pub mod chooser;
pub mod form;
pub mod io;
pub mod map;
pub mod photo;

pub use form::EditField;
use rp_app::several::{self, Several};

use form::{EXTRAS, Extra, FORM, ROOM, SLOTS};

/// People a view holds.
pub const MAX: usize = 800;

/// One of them as the list keeps them: where their record lies in the
/// store, read from there when they are drawn. (A whole [`Person`] each,
/// there was room for 48 in more memory than these 800 take, and the 49th
/// was in no list, no search and no letter: R689.)
#[derive(Clone, Copy, Debug)]
struct Row {
    /// The record's handle, good while the store is as [`Contacts::seen`].
    at: u32,
    id: u32,
    favourite: bool,
    /// A picture is kept for them.
    photo: bool,
    /// The letter they are listed under.
    letter: u8,
}

impl Row {
    const NONE: Self = Self {
        at: 0,
        id: 0,
        favourite: false,
        photo: false,
        letter: 0,
    };
}

/// In [`Contacts::found`]: the first of its group (a letter, a company).
const FIRST: u16 = 0x8000;

/// What the list was last found for: the store's change count, the
/// search, the letter it starts at, the favourites alone, the order.
type FoundFor = (Option<u32>, [u8; 32], usize, Option<u8>, bool, u8);
/// Pictures drawn and kept at once (a page of the list, its favourites
/// and a card).
const FACES: usize = 20;
/// A picture's pages in the store (as a note's ink: `Kind::Ink` records
/// naming the person), and the bytes one holds.
const PHOTO_PAGES: usize = 6;
/// The card's targets past what it copies: the avatar (the chooser).
const PICTURE: u8 = 9;
/// The card's Map key (group E: the address on the radar's map).
const MAP_KEY: u8 = 6;

/// What the network is asked for, or was.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Want {
    Nothing,
    /// The street's suggestions.
    Addr,
    /// The PC's pictures from this one on.
    List(u8),
    /// The PC's picture of this number.
    Photo(u8),
    /// The place of the address on the map page (Photon's first answer).
    Geo,
}

/// One person as the views show them (copied from the store's record).
#[derive(Clone, Copy, Debug)]
pub struct Person {
    /// The store's record.
    pub id: u32,
    /// First name.
    pub first: Text<24>,
    /// Last name.
    pub last: Text<24>,
    /// Company.
    pub company: Text<32>,
    /// Job title.
    pub job: Text<32>,
    /// Phones: a label and the number as kept (E.164).
    pub phones: [(&'static [u8], Text<20>); 3],
    /// E-mail.
    pub email: Text<40>,
    /// The address as the card shows it: the street, and the city line
    /// ("Seattle, WA 98101").
    pub address: [Text<40>; 2],
    /// A favourite.
    pub favourite: bool,
    /// Its categories, one name a line (the search finds them: Windows
    /// Mobile's category filter, typed).
    pub categories: Text<48>,
}

/// The three names a person is listed by: first, last, company.
fn names_of<'a>(r: &rp_pim::store::Rec<'a>) -> [&'a [u8]; 3] {
    [r.text(tag::FIRST), r.text(tag::LAST), r.text(tag::COMPANY)]
}

/// Where someone goes in the list, by the order `by` chosen: the last
/// name, the first, or the company (and the last name within it; no
/// company after everyone with one).
fn sort_key(by: u8, [first, last, company]: [&[u8]; 3]) -> [u8; 48] {
    let mut k = [0u8; 48];
    let put = |k: &mut [u8], s: &[u8]| {
        for (o, c) in k.iter_mut().zip(words::folded(s)) {
            *o = c;
        }
    };
    match by {
        1 => put(&mut k[..24], first),
        2 => {
            if company.is_empty() {
                k[0] = 0xFF;
            } else {
                put(&mut k[..32], company);
            }
            put(&mut k[32..], last);
        }
        _ => put(&mut k[..24], last),
    }
    k
}

/// The words over someone's group: their letter, or their company.
fn group_of(by: u8, [first, last, company]: [&[u8]; 3]) -> ([u8; 32], usize) {
    let mut g = [0u8; 32];
    let field = match by {
        1 => first,
        2 => {
            let c = if company.is_empty() {
                &b"NO COMPANY"[..]
            } else {
                company
            };
            let mut n = 0;
            for c in c.utf8_chunks().flat_map(|c| c.valid().chars()) {
                if !words::put(&mut g, &mut n, words::upper(c)) {
                    break;
                }
            }
            return (g, n);
        }
        _ => last,
    };
    g[0] = match field.first() {
        Some(c) if c.is_ascii() => c.to_ascii_uppercase(),
        // É under E; another script's letters under '#'
        _ => words::initial(field).unwrap_or(b'#'),
    };
    (g, 1)
}

impl Person {
    /// A person from the store's record.
    fn of(r: &rp_pim::store::Rec<'_>) -> Self {
        let a = Address::of(r.text(tag::ADDRESS));
        let mut city = [0u8; 96];
        let n = a.city_text(&mut city);
        let (a0, a1) = (a.street, &city[..n]);
        Self {
            id: r.id,
            first: Text::of(r.text(tag::FIRST)),
            last: Text::of(r.text(tag::LAST)),
            company: Text::of(r.text(tag::COMPANY)),
            job: Text::of(r.text(tag::JOB)),
            phones: [
                (b"MOBILE", Text::of(r.text(tag::MOBILE))),
                (b"HOME", Text::of(r.text(tag::HOME))),
                (b"WORK", Text::of(r.text(tag::WORK))),
            ],
            email: Text::of(r.text(tag::EMAIL)),
            address: [Text::of(a0), Text::of(a1)],
            favourite: r.num(tag::FAVOURITE) == Some(1),
            categories: Text::of(r.text(tag::CATEGORIES)),
        }
    }
}

/// The editor's avatar (a touch on a kept person's chooses a picture).
const EDIT_FACE: Rect = Rect::new(W - MARGIN - 52, 44, 40, 40);

/// What the last keyboard DONE (or softkey Done) did, for the run log.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Said {
    Nothing,
    /// Kept as record `id`; `true`: a change to one already kept.
    Kept(u32, bool),
    NoName,
    BadDay,
    /// On to the next field (a label's NEXT).
    Next,
    NoStore,
    Busy,
    Refused(rp_pim::store::Error),
}

impl Said {
    /// The words under the form's title for a refusal.
    const fn words(self) -> &'static [u8] {
        use rp_pim::store::Error as E;
        match self {
            Self::Refused(E::Full) => b"Not kept: the card's contacts are full",
            Self::Refused(E::TooLong) => b"Not kept: a field is too long",
            Self::Refused(E::Loading) => b"Not kept yet: the card is still reading",
            Self::Refused(E::NotFound) => b"Not kept: the contact was removed",
            Self::Busy => b"Not kept: busy, press Done again",
            _ => b"Not kept: no card",
        }
    }
}

/// The views.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum View {
    /// Everyone, the favourites on top.
    List,
    /// One person.
    Card(u16),
    /// A new person being typed: the field typed.
    Edit(EditField),
    /// One person's picture being chosen.
    Photo(u16),
    /// One person's address on the map (map.rs).
    Map(u16),
    /// Import, export and the doubles ([`io`]).
    Tools,
    /// Contacts' own Settings page (the kit's layout, R412).
    Settings,
    /// About Contacts.
    About,
    /// A .vcf file chosen to import.
    Files,
    /// A double offered as one.
    Merge,
}

/// Contacts' settings (R412's one page, R411's ring for birthdays).
const SETTINGS: [Setting; 6] = [
    Setting {
        section: b"IMPORT AND EXPORT",
        word: b"vCard version",
        options: &[b"3.0 (Outlook, every phone)", b"4.0 (newer programs)"],
        tone: false,
    },
    Setting {
        section: b"BIRTHDAY REMINDERS",
        word: b"Remind me",
        options: &[b"Off", b"On the day, 9:00 AM", b"The day before, 9:00 AM"],
        tone: false,
    },
    Setting {
        section: b"BIRTHDAY REMINDERS",
        word: b"Rings",
        options: &menu::RING_OPTIONS,
        tone: false,
    },
    Setting {
        section: b"BIRTHDAY REMINDERS",
        word: b"Sound",
        options: &menu::TONE_NAMES,
        tone: true,
    },
    Setting {
        section: b"LIST",
        word: b"Sorted by",
        options: &[b"Last name", b"First name", b"Company"],
        tone: false,
    },
    Setting {
        section: b"LIST",
        word: b"Rows",
        options: &[b"Name, company, number", b"Names only, more to a screen"],
        tone: false,
    },
];
/// The settings' first values: vCard 3.0, birthdays the day before at
/// 9:00 AM with one chime of the glass tone.
const PREFS: [u8; SETTINGS.len()] = [0, 2, 0, 0, 0, 0];
/// [`SETTINGS`]' bytes: the vCard version; the list's order and rows
/// (last, so a page of settings kept before they came reads the same).
const SET_V4: usize = 0;
const SET_SORT: usize = 4;
const SET_ROWS: usize = 5;
/// Settings' Sorted by, by company.
const BY_COMPANY: u8 = 2;
/// A list row's height, and a names-only one's.
const ROW_H: i32 = 54;
const ROW_SLIM: i32 = 34;

/// Where the form's first row lies.
const FORM_Y: u16 = 36 + kit::TITLE_BAND + 6;

/// A line of a person's card: its label, its text (and a second line for
/// an address).
#[derive(Clone, Copy, Debug)]
struct Detail {
    label: Text<24>,
    value: Text<64>,
    more: Text<64>,
}

impl Detail {
    const EMPTY: Self = Self {
        label: Text::EMPTY,
        value: Text::EMPTY,
        more: Text::EMPTY,
    };
}

/// The card's lines at most.
const DETAILS: usize = 20;

/// The search field, the content's first line under the band (R469: every
/// app screen opens with the band; people first under it, the count its
/// hint), left of the letter strip.
const SEARCH: Rect = Rect::new(MARGIN, kit::CONTENT.y, WIDE - 30, 44);
/// The list's window under the search, left of the letter strip (R414),
/// ending where the content does (above the foot tabs).
const LIST_VIEW: Rect = Rect::new(
    0,
    SEARCH.y + SEARCH.h + 8,
    W - MARGIN - 26,
    kit::CONTENT.y + kit::CONTENT.h - (SEARCH.y + SEARCH.h + 8),
);
/// A letter's height on the strip: the 26 down the content's height.
const STRIP_STEP: u16 = kit::CONTENT.h / 26;
/// The letter strip, the content's height at the right.
const STRIP: Rect = Rect::new(W - MARGIN - 22, kit::CONTENT.y, 26, 26 * STRIP_STEP);
/// The views along the foot (R469): everyone, the favourites.
const TABS: [&[u8]; 2] = [b"All", b"Favorites"];

/// Whether person `p` matches the search `q`: any part of the name, the
/// company, the e-mail, the city, the initials ("gh"), or the digits of a
/// number however it was typed ("617 555").
fn matches(p: &Person, q: &[u8]) -> bool {
    let mut nm = [0u8; 64];
    let nn = name(p, &mut nm);
    if words::find(&nm[..nn], q).is_some()
        || words::find(p.company.get(), q).is_some()
        || words::find(p.email.get(), q).is_some()
        || words::find(p.address[1].get(), q).is_some()
        || rp_pim::keep::names(p.categories.get()).any(|c| c.eq_ignore_ascii_case(q))
    {
        return true;
    }
    let ini = kit::initials(&nm[..nn]);
    if !q.is_empty() && words::order(ini.get(), q).is_eq() {
        return true;
    }
    let mut qd = [0u8; 24];
    let mut qn = 0;
    for &c in q.iter().filter(|c| c.is_ascii_digit()) {
        if qn < qd.len() {
            qd[qn] = c;
            qn += 1;
        }
    }
    qn >= 3
        && q.iter()
            .all(|c| c.is_ascii_digit() || *c == b' ' || *c == b'-')
        && p.phones.iter().any(|(_, num)| {
            let digits: [u8; 24] = {
                let mut d = [0u8; 24];
                let mut k = 0;
                for &c in num.get().iter().filter(|c| c.is_ascii_digit()) {
                    if k < d.len() {
                        d[k] = c;
                        k += 1;
                    }
                }
                d
            };
            let dn = num
                .get()
                .iter()
                .filter(|c| c.is_ascii_digit())
                .count()
                .min(24);
            words::find(&digits[..dn], &qd[..qn]).is_some()
        })
}

/// An address suggested: by the network (Photon) or, offline, from the
/// addresses already kept.
#[derive(Clone, Copy, Debug)]
pub struct Place {
    /// The street line.
    pub street: Text<48>,
    /// City, state and postal code.
    pub city: Text<48>,
    /// Where it is, when the service said (millionths of a degree): kept
    /// with the address when it is picked (map.rs).
    pub at: Option<(i32, i32)>,
}

/// Where suggestion `k` lies under the street field (the form folded
/// above it).
const fn suggestion_row(k: u16) -> Rect {
    // Under the street's row, the second of the form while it is typed.
    Rect::new(MARGIN, FORM_Y + 2 * 48 + 2 + k * 46, WIDE, 46)
}

/// The Contacts program.
pub struct Contacts {
    /// The map page while it is up (map.rs).
    map: Option<map::MapPage>,
    /// The place of the suggestion picked in the editor, with the street
    /// and city it came with (kept only if the address saved is that one),
    /// and the address the editor opened with.
    geo_pick: Option<((i32, i32), u32)>,
    addr_was: u32,
    /// Everyone, in the store's order, and how many more there are than
    /// there is room for.
    people: [Row; MAX],
    n_people: usize,
    n_more: usize,
    /// Their places in the order chosen, and the order it is.
    order: [u16; MAX],
    ordered: Option<u8>,
    /// Who the list shows now ([`FIRST`] marks a group's first), and what
    /// it was found for.
    found: [u16; MAX],
    n_found: usize,
    found_for: Option<FoundFor>,
    /// The address on the map page, as it is asked for.
    map_line: Text<96>,
    /// The store's change count the people were copied at.
    seen: Option<u32>,
    view: View,
    /// Typed text per editor field ([`FORM`]'s order), the person being
    /// changed (none: a new one), the favourite switch, Delete asked once,
    /// and the form's rows on screen.
    form: [[u8; ROOM]; SLOTS],
    form_n: [usize; SLOTS],
    /// The other address's line type as it was read ("OTHER", "POSTAL"),
    /// written again as it was.
    other_kind: [u8; 8],
    /// The quiet fields shown (More fields pressed, or one holds
    /// something).
    all_fields: bool,
    /// The note typed in (else the record's, which may be longer than the
    /// form holds, is kept whole).
    note_changed: bool,
    /// The person a copy is being made of (Copy on a card's menu): its
    /// note and the lines no field shows come from it.
    copy_of: Option<u32>,
    /// The extra phones and e-mails being edited, and a day typed that
    /// isn't one (its row says so).
    extras: [Extra; EXTRAS],
    n_extras: usize,
    bad_day: Option<EditField>,
    editing: Option<u32>,
    fav: bool,
    confirm_delete: bool,
    /// Done was pressed with no name typed: the form says so.
    need_name: bool,
    /// What the last keep did, for the run log ([`Program::log`], taken),
    /// and its refusal shown under the form's title until the next try
    /// (R416: a keep the store refused went back to the form in silence).
    said: Said,
    refused: Option<&'static [u8]>,
    form_at: [(Rect, EditField); 16],
    n_form: usize,
    /// Suggestions for the street (from the network service).
    places: [Option<Place>; 5],
    /// Several chosen at once (R692): who; the name being held and since
    /// when; the one held long enough with the key offered for it, and
    /// whether the stylus that asked is still down; where it went down.
    several: Several,
    hold: Option<(u16, u32)>,
    ask: Option<(u16, Rect)>,
    ask_held: bool,
    down_at: (u16, u16),
    preview: &'static [&'static [u8]],
    preview_slim: bool,
    /// The list's kinetic scroll (R414: the kit's one list).
    rows_scroll: rp_app::scroll::List,
    /// A card's lines under its keys (R475: the stylus scrolls them; they
    /// were pages turned by a drag or the D-pad).
    card_scroll: rp_app::scroll::List,
    /// The edit form's rows (R474: the stylus scrolls them), and the row
    /// whose focus last placed them (a new focus puts its row second).
    form_scroll: rp_app::scroll::List,
    form_focus: Option<EditField>,
    /// Where the stylus went down.
    down_y: Option<u16>,
    /// The card's targets (what each copies: 0-2 a phone, 3 the e-mail,
    /// 4 the address, 5 the Copy key), and the one just copied with the
    /// ticks its mark shows.
    card_at: [(Rect, u8); 24],
    n_card: usize,
    copied: Option<(u8, u8)>,
    /// The card's lines (read from the record as it is drawn).
    details: [Detail; DETAILS],
    n_details: usize,
    /// The card and its fields as the store takes them: kept here, not on
    /// a frame (4 KB together, the stack rule's whole).
    work: rp_pim::vcard::Card,
    scratch: rp_pim::vcard::Scratch,
    /// Import, export, duplicates and pictures from the card ([`io`]).
    io: io::Io,
    /// The doubles to be counted at the next draw.
    recount: bool,
    /// The JPEG reader of a picture being read, a vCard picture's bytes on
    /// their way to it, and the second card of a merge.
    dec: rp_pim::jpeg::Decoder,
    pic_buf: [u8; 2048],
    other: rp_pim::vcard::Card,
    /// A person's picture written as a JPEG for an export.
    jpeg_buf: [u8; io::JPEG_ROOM],
    /// The street text last asked about, and whether the last answer came
    /// from the device's own addresses (no connection).
    asked: Text<64>,
    offline: bool,
    /// First names kept that start as the one typed (the strip).
    names: [Text<24>; 3],
    /// The list's search typed (and being typed), the letter the list
    /// starts at, the letter under the pen on the strip (shown large), and
    /// the rows on screen with the people they open.
    query: [u8; 32],
    query_n: usize,
    /// The Favorites tab: the list holds the favourites alone (R469).
    only_favourites: bool,
    /// The D-pad moved the list: the focus goes to the row that came in
    /// at its bottom (`true`) or top, once it is drawn.
    focus_edge: Option<bool>,
    searching: bool,
    jump: Option<u8>,
    bubble: Option<u8>,
    rows_at: [(Rect, u16); 16],
    n_rows: usize,
    /// The D-pad's place among the people drawn.
    focus: kit::Focus,
    /// The three-dot menu (R412), the settings ([`SETTINGS`], one byte
    /// each, read once), their rows and the D-pad's row on the page.
    menu: Menu,
    prefs: [u8; SETTINGS.len()],
    prefs_read: bool,
    set_rows: [Rect; SETTINGS.len()],
    set_focus: Option<usize>,
    /// A tone to play (the Sound row tapped), for the shell.
    sound: Option<u8>,
    /// The avatars: one disc per identity colour at 40 px, the card's 96 px.
    discs: [Option<Pic>; 8],
    /// The favourites' big glossy discs, one an identity colour.
    bigs: [Option<Pic>; 8],
    big: Option<Pic>,
    /// The look (light or not) the discs are painted for.
    painted: Option<bool>,
    /// Pictures drawn (the person, the size, the picture), the next to
    /// give up its place.
    faces: [(u32, u8, Option<Pic>); FACES],
    face_next: usize,
    /// The picture chooser ([`chooser`]), what the network was asked, and
    /// the chooser's line of status.
    pick: chooser::Chooser,
    asked_for: Want,
    photo_note: &'static [u8],
}

/// "(206) 555-0142" for a kept "+12065550142" (the home plan: the US).
fn shown(e164: &[u8]) -> phone::Formatted {
    let home = phone::plan(*b"US").unwrap_or(&phone::PLANS[0]);
    // A home number is shown nationally, others internationally.
    if e164.starts_with(b"+1") {
        phone::format(&e164[2..], home)
    } else {
        phone::format(e164, home)
    }
}

fn name(p: &Person, out: &mut [u8; 64]) -> usize {
    let mut n = 0;
    for &c in p
        .first
        .get()
        .iter()
        .chain(if p.first.is_empty() {
            &b""[..]
        } else {
            &b" "[..]
        })
        .chain(p.last.get())
    {
        if n < out.len() {
            out[n] = c;
            n += 1;
        }
    }
    n
}

/// Every field's start, made as a value or straight into a slot
/// (`rp_hal_mem::in_place!`): one list for [`Contacts::new`] and
/// [`Contacts::new_in`].
macro_rules! contacts_start {
    ($($how:tt)*) => {
        rp_hal_mem::in_place!($($how)* Contacts {
            map: None,
            geo_pick: None,
            addr_was: 0,
            people: @each Row::NONE,
            n_people: 0,
            n_more: 0,
            order: @each 0,
            ordered: None,
            found: @each 0,
            n_found: 0,
            found_for: None,
            map_line: Text::EMPTY,
            seen: None,
            view: View::List,
            form: [[0; ROOM]; SLOTS],
            form_n: [0; SLOTS],
            other_kind: *b"OTHER\0\0\0",
            all_fields: false,
            note_changed: false,
            copy_of: None,
            extras: [Extra::EMPTY; EXTRAS],
            n_extras: 0,
            bad_day: None,
            editing: None,
            fav: false,
            confirm_delete: false,
            need_name: false,
            said: Said::Nothing,
            refused: None,
            form_at: [(Rect::new(0, 0, 0, 0), EditField::First); 16],
            n_form: 0,
            places: [None; 5],
            several: Several::new(),
            hold: None,
            ask: None,
            ask_held: false,
            down_at: (0, 0),
            preview: &[],
            preview_slim: false,
            rows_scroll: rp_app::scroll::List::new(),
            card_scroll: rp_app::scroll::List::new(),
            form_scroll: rp_app::scroll::List::new(),
            form_focus: None,
            down_y: None,
            card_at: [(Rect::new(0, 0, 0, 0), 0); 24],
            n_card: 0,
            copied: None,
            details: @each Detail::EMPTY,
            n_details: 0,
            work: rp_pim::vcard::Card::new(),
            scratch: rp_pim::vcard::Scratch::new(),
            io: @with io::Io::new_in,
            recount: false,
            dec: rp_pim::jpeg::Decoder::new(),
            pic_buf: [0; 2048],
            jpeg_buf: @each 0,
            other: rp_pim::vcard::Card::new(),
            asked: Text::EMPTY,
            offline: false,
            names: [Text::EMPTY; 3],
            query: [0; 32],
            query_n: 0,
            only_favourites: false,
            focus_edge: None,
            searching: false,
            jump: None,
            bubble: None,
            rows_at: [(Rect::new(0, 0, 0, 0), 0); 16],
            n_rows: 0,
            focus: kit::Focus::default(),
            menu: Menu::new(),
            prefs: PREFS,
            prefs_read: false,
            set_rows: [Rect::new(0, 0, 0, 0); SETTINGS.len()],
            set_focus: None,
            sound: None,
            discs: [None; 8],
            bigs: [None; 8],
            big: None,
            painted: None,
            faces: @each (0, 0, None),
            face_next: 0,
            pick: chooser::Chooser::new(),
            asked_for: Want::Nothing,
            photo_note: b"",
        })
    };
}

/// How much of its row an extra's label has while it is typed (px).
const LABEL_TYPED: u16 = 212;

impl Contacts {
    /// No one yet.
    #[must_use]
    pub fn new() -> Self {
        contacts_start!(value)
    }

    /// [`Contacts::new`] made straight into `slot` (the program's, in
    /// `.bss`), a field at a time: made on the stack and moved it was a
    /// 31 KB frame (the stack rule, P6: 4 KB).
    pub fn new_in(slot: &mut core::mem::MaybeUninit<Self>) -> &mut Self {
        contacts_start!(slot,)
    }

    /// The people made again from the store when its records changed.
    fn refresh(&mut self, cx: &Ctx) {
        let Some(cell) = cx.pim else { return };
        let Ok(guard) = cell.try_borrow() else { return };
        let Some(store) = guard.as_ref() else { return };
        if self.seen == Some(store.changes()) {
            return;
        }
        // Who a card, a picture or a map is open for keeps their page
        // whatever place they have now; gone, it is the list again.
        let open = match self.view {
            View::Card(i) | View::Photo(i) | View::Map(i) => self.id_of(i),
            _ => None,
        };
        self.seen = Some(store.changes());
        self.ordered = None;
        self.found_for = None;
        self.n_people = 0;
        self.n_more = 0;
        for (at, r) in store.handles(Kind::Contact) {
            let Some(row) = self.people.get_mut(self.n_people) else {
                self.n_more += 1;
                continue;
            };
            *row = Row {
                at,
                id: r.id,
                favourite: r.num(tag::FAVOURITE) == Some(1),
                ..Row::NONE
            };
            self.n_people += 1;
        }
        if let Some(id) = open {
            let i = self.place_of(id).unwrap_or(u16::MAX);
            match &mut self.view {
                View::Card(k) | View::Photo(k) | View::Map(k) if i != u16::MAX => *k = i,
                _ => self.view = View::List,
            }
        }
        // Who has a picture, and the pictures drawn before made again
        // (one may have changed).
        for r in store.all(Kind::Ink) {
            if let Some(parent) = r.num(tag::PARENT)
                && let Some(row) = self.people[..self.n_people]
                    .iter_mut()
                    .find(|p| p.id == parent)
            {
                row.photo = true;
            }
        }
        for face in &mut self.faces {
            if let (Some(pic), Some(pics)) = (face.2.take(), cx.pics) {
                pics.free(pic);
            }
            face.0 = 0;
        }
    }

    /// The record of person `i`.
    fn id_of(&self, i: u16) -> Option<u32> {
        self.people[..self.n_people]
            .get(usize::from(i))
            .map(|p| p.id)
    }

    /// Where the person of record `id` is among [`Self::people`].
    fn place_of(&self, id: u32) -> Option<u16> {
        self.people[..self.n_people]
            .iter()
            .position(|p| p.id == id)
            .map(|k| k as u16)
    }

    /// Person `i`, read from the store.
    fn person(&self, cx: &Ctx, i: u16) -> Option<Person> {
        let row = self.people[..self.n_people].get(usize::from(i))?;
        let guard = cx.pim?.try_borrow().ok()?;
        let store = guard.as_ref()?;
        let r = if self.seen == Some(store.changes()) {
            store.at(row.at)
        } else {
            store.get(row.id)
        }?;
        (r.id == row.id).then(|| Person::of(&r))
    }

    /// Person `id`'s picture pages in the store, in the order written.
    fn photo_pages(store: &rp_pim::store::Store<'_>, id: u32) -> ([u32; PHOTO_PAGES], usize) {
        let mut ids = [0u32; PHOTO_PAGES];
        let mut n = 0;
        for r in store.all(Kind::Ink) {
            if r.num(tag::PARENT) == Some(id) && n < PHOTO_PAGES {
                let at = ids[..n].iter().position(|&i| i > r.id).unwrap_or(n);
                ids.copy_within(at..n, at + 1);
                ids[at] = r.id;
                n += 1;
            }
        }
        (ids, n)
    }

    /// Person `id`'s picture taken out of the store.
    fn photo_drop(cx: &Ctx, id: u32) {
        let Some(mut guard) = cx.pim.and_then(|c| c.try_borrow_mut().ok()) else {
            return;
        };
        let Some(store) = guard.as_mut() else { return };
        let (ids, n) = Self::photo_pages(store, id);
        for &page in &ids[..n] {
            let _ = store.remove(page);
        }
    }

    /// Person `id`'s picture as a disc `size` pixels across, drawn once
    /// and kept while there is room (`None`: no picture, or no room).
    fn face(&mut self, cx: &Ctx, id: u32, size: u8) -> Option<Pic> {
        let k = self.place_of(id)?;
        if !self.people[usize::from(k)].photo {
            return None;
        }
        if let Some(face) = self.faces.iter().find(|f| f.0 == id && f.1 == size) {
            return face.2;
        }
        let pics = cx.pics?;
        let guard = cx.pim?.try_borrow().ok()?;
        let store = guard.as_ref()?;
        // Its pages where they lie in the store.
        let (ids, n) = Self::photo_pages(store, id);
        let mut pages: [&[u8]; PHOTO_PAGES] = [&[]; PHOTO_PAGES];
        for (page, &id) in pages.iter_mut().zip(&ids[..n]) {
            *page = store.get(id)?.text(tag::INK);
        }
        let slot = self.face_next % FACES;
        if let Some(old) = self.faces[slot].2.take() {
            pics.free(old);
        }
        self.faces[slot] = (0, 0, None);
        let pic = pics.alloc(u16::from(size), u16::from(size))?;
        let mut drawn = false;
        pics.write(pic, |px| {
            drawn = photo::decode(&pages[..n], usize::from(size), px);
        });
        if !drawn {
            pics.free(pic);
            return None;
        }
        self.faces[slot] = (id, size, Some(pic));
        self.face_next += 1;
        Some(pic)
    }

    /// A person's avatar at `at`: their picture, or the disc with their
    /// initials.
    #[allow(clippy::too_many_arguments)]
    fn avatar(
        &mut self,
        f: &mut Frame,
        cx: &Ctx,
        id: Option<u32>,
        disc: Option<Pic>,
        at: (u16, u16),
        size: u8,
        font: &'static rp_app::Font,
        name: &[u8],
    ) {
        if let Some(pic) = id.and_then(|id| self.face(cx, id, size)) {
            did::shown(did::w(7));
            f.push(rp_app::Cmd::Pic {
                x: at.0,
                y: at.1 as i16,
                pic,
            });
        } else {
            did::shown(did::b(3));
            kit::avatar(f, cx, disc, at.0, at.1, u16::from(size), font, name);
        }
    }

    /// What is typed in field `at` (nothing for a switch or a key).
    fn val(&self, at: EditField) -> &[u8] {
        match at {
            EditField::Extra(k) => self
                .extras
                .get(usize::from(k))
                .map_or(&[][..], |e| &e.value[..e.value_n]),
            EditField::Label(k) => self
                .extras
                .get(usize::from(k))
                .map_or(&[][..], |e| &e.label[..e.label_n]),
            _ => at
                .slot()
                .map_or(&[][..], |k| &self.form[k][..self.form_n[k]]),
        }
    }

    /// Field `at` set to `s` (as much as it holds).
    fn put(&mut self, at: EditField, s: &[u8]) {
        match at {
            EditField::Extra(k) => {
                if let Some(e) = self.extras.get_mut(usize::from(k)) {
                    e.value_n = s.len().min(40);
                    e.value[..e.value_n].copy_from_slice(&s[..e.value_n]);
                }
            }
            EditField::Label(k) => {
                if let Some(e) = self.extras.get_mut(usize::from(k)) {
                    e.label_n = s.len().min(24);
                    e.label[..e.label_n].copy_from_slice(&s[..e.label_n]);
                }
            }
            _ => {
                if let Some(k) = at.slot() {
                    let n = s.len().min(FORM[k].2);
                    self.form[k][..n].copy_from_slice(&s[..n]);
                    self.form_n[k] = n;
                }
            }
        }
    }

    /// A character typed into field `at` (none past its room).
    fn push_char(&mut self, at: EditField, c: char) {
        if at == EditField::Note {
            self.note_changed = true;
        }
        let mut b = [0u8; ROOM + 4];
        let v = self.val(at);
        let mut n = v.len();
        b[..n].copy_from_slice(v);
        if matches!(at, EditField::Birthday | EditField::Anniversary)
            && let Ok(c) = u8::try_from(c)
        {
            let n = form::day_key(&mut b, n, c);
            self.put(at, &b[..n]);
            return;
        }
        words::put(&mut b, &mut n, c);
        self.put(at, &b[..n]);
    }

    /// The last character of field `at` taken off.
    fn pop_char(&mut self, at: EditField) {
        if at == EditField::Note {
            self.note_changed = true;
        }
        let mut b = [0u8; ROOM];
        let v = self.val(at);
        let n = words::back(v, v.len());
        b[..n].copy_from_slice(&v[..n]);
        self.put(at, &b[..n]);
    }

    /// The form's rows in order: the common fields, each extra phone and
    /// e-mail under its kind with a key to add another, the address's
    /// parts, the days, the switch, and Delete for a person already kept.
    fn fields(&self) -> ([EditField; 48], usize) {
        use EditField as E;
        let mut out = [E::First; 48];
        let mut n = 0;
        let quiet = |f: E| self.all_fields || !self.val(f).is_empty();
        let mut add = |f: E| {
            if !form::QUIET.contains(&f) || quiet(f) {
                out[n] = f;
                n += 1;
            }
        };
        for f in [
            E::Prefix,
            E::First,
            E::Middle,
            E::Last,
            E::Suffix,
            E::Nickname,
            E::Company,
            E::Department,
            E::Job,
            E::Office,
            E::Mobile,
            E::Home,
            E::Work,
        ] {
            add(f);
        }
        let room = self.n_extras < EXTRAS;
        for (k, e) in self.extras[..self.n_extras].iter().enumerate() {
            if e.phone {
                add(E::Extra(k as u8));
            }
        }
        if room {
            add(E::AddPhone);
        }
        add(E::Email);
        for (k, e) in self.extras[..self.n_extras].iter().enumerate() {
            if !e.phone {
                add(E::Extra(k as u8));
            }
        }
        if room {
            add(E::AddEmail);
        }
        for f in [
            E::Im,
            E::Street,
            E::City,
            E::Region,
            E::Postal,
            E::Country,
            E::WorkStreet,
            E::WorkCity,
            E::WorkRegion,
            E::WorkPostal,
            E::WorkCountry,
            E::OtherStreet,
            E::OtherCity,
            E::OtherRegion,
            E::OtherPostal,
            E::OtherCountry,
            E::Birthday,
            E::Anniversary,
            E::Spouse,
            E::Children,
            E::Assistant,
            E::Manager,
            E::Website,
            E::Categories,
            E::Note,
            E::Favourite,
        ] {
            add(f);
        }
        if form::QUIET.iter().any(|&f| !quiet(f)) {
            add(E::MoreFields);
        }
        if self.editing.is_some() {
            add(E::Delete);
        }
        (out, n)
    }

    /// The row a field is typed on (an extra's label is its row's).
    const fn row_of(at: EditField) -> EditField {
        match at {
            EditField::Label(k) => EditField::Extra(k),
            f => f,
        }
    }

    /// `view` shown, the D-pad's focus and the marks of the last one gone.
    fn go(&mut self, view: View) {
        self.view = view;
        self.several.end();
        self.hold = None;
        self.ask = None;
        self.form_focus = None;
        self.need_name = false;
        self.refused = None;
        self.focus.clear();
        self.confirm_delete = false;
        self.copied = None;
        self.card_scroll = rp_app::scroll::List::new();
    }

    /// The editor on an empty form: a new person.
    fn open_new(&mut self) {
        self.form_n = [0; SLOTS];
        self.other_kind = *b"OTHER\0\0\0";
        self.n_extras = 0;
        self.bad_day = None;
        self.editing = None;
        self.fav = false;
        self.places = [None; 5];
        self.addr_was = self.address_key();
        self.geo_pick = None;
        self.go(View::Edit(EditField::First));
    }

    /// The editor on person `i`: every field as kept.
    fn open_edit(&mut self, i: u16, cx: &Ctx) {
        use EditField as E;
        let Some(p) = self.person(cx, i) else {
            return;
        };
        {
            let Some(guard) = cx.pim.and_then(|c| c.try_borrow().ok()) else {
                return;
            };
            let Some(r) = guard.as_ref().and_then(|s| s.get(p.id)) else {
                return;
            };
            // Into the app's own card: 2 KB, not on a frame.
            rp_pim::vcard::read_into(&r, &mut self.work);
        }
        self.form_n = [0; SLOTS];
        self.n_extras = 0;
        self.bad_day = None;
        let (first, last, company, job) = (
            self.work.first,
            self.work.last,
            self.work.company,
            self.work.job,
        );
        self.put(E::First, first.get());
        self.put(E::Last, last.get());
        self.put(E::Company, company.get());
        self.put(E::Job, job.get());
        for k in 0..self.work.n_phones {
            let ph = self.work.phones[k];
            let slot = match ph.label.get() {
                b"MOBILE" => Some(E::Mobile),
                b"HOME" => Some(E::Home),
                b"WORK" => Some(E::Work),
                _ => None,
            };
            match slot {
                Some(f) if self.val(f).is_empty() => self.put(f, ph.value.get()),
                _ if self.n_extras < EXTRAS => {
                    self.extras[self.n_extras] = Extra::of(true, ph.label.get(), ph.value.get());
                    self.n_extras += 1;
                }
                _ => {}
            }
        }
        for k in 0..self.work.n_emails {
            let e = self.work.emails[k];
            if k == 0 {
                self.put(E::Email, e.value.get());
            } else if self.n_extras < EXTRAS {
                self.extras[self.n_extras] = Extra::of(false, e.label.get(), e.value.get());
                self.n_extras += 1;
            }
        }
        for (k, f) in [E::Street, E::City, E::Region, E::Postal, E::Country]
            .into_iter()
            .enumerate()
        {
            let part = self.work.address[k];
            self.put(f, part.get());
        }
        for (d, f) in [
            (self.work.birthday, E::Birthday),
            (self.work.anniversary, E::Anniversary),
        ] {
            if let Some(d) = d {
                let (b, n) = form::day_text(d, cx.us);
                self.put(f, &b[..n]);
            }
        }
        let url = self.work.url;
        self.put(E::Website, url.get());
        let w = &self.work;
        let (pre, mid, suf, nick, dept, note) = (
            w.prefix,
            w.middle,
            w.suffix,
            w.nickname,
            w.department,
            w.note,
        );
        self.put(E::Prefix, pre.get());
        self.put(E::Middle, mid.get());
        self.put(E::Suffix, suf.get());
        self.put(E::Nickname, nick.get());
        self.put(E::Department, dept.get());
        self.put(E::Note, note.get());
        // The categories, one name a line, typed as "a, b".
        let mut cats = [0u8; ROOM];
        let mut cn = 0;
        for (k, name) in rp_pim::keep::names(self.work.categories.get()).enumerate() {
            for &b in if k > 0 { &b", "[..] } else { b"" }.iter().chain(name) {
                if cn < ROOM {
                    cats[cn] = b;
                    cn += 1;
                }
            }
        }
        self.put(E::Categories, &cats[..cn]);
        // The kept ADR lines: the first typed WORK the work address, the
        // first other the other one (any after them stay kept as they are).
        let keep = self.work.keep;
        self.other_kind = *b"OTHER\0\0\0";
        rp_pim::keep::each_line(keep.get(), |l| {
            let mut parts = [[0u8; ROOM]; 5];
            let mut pn = [0usize; 5];
            let Some(kind) = form::adr_parts(l, &mut parts, &mut pn) else {
                return;
            };
            let slot = usize::from(!kind.starts_with(b"WORK\0"));
            let fields = form::MORE_ADDRESSES[slot].1;
            if fields.iter().all(|&f| self.val(f).is_empty()) {
                for (k, f) in fields.into_iter().enumerate() {
                    self.put(f, &parts[k][..pn[k]]);
                }
                if slot == 1 && kind[0] != 0 {
                    self.other_kind = kind;
                }
            }
        });
        // Outlook's own lines for the office, IM and the people.
        rp_pim::keep::each_line(keep.get(), |l| {
            for (f, name) in form::OUTLOOK_LINES {
                let mut v = [0u8; ROOM];
                if let Some(n) = form::outlook_value(l, name, &mut v)
                    && self.val(f).is_empty()
                {
                    self.put(f, &v[..n]);
                }
            }
        });
        self.all_fields = false;
        self.note_changed = false;
        self.copy_of = None;
        self.addr_was = self.address_key();
        self.geo_pick = None;
        self.editing = Some(p.id);
        self.fav = p.favourite;
        self.places = [None; 5];
        self.go(View::Edit(E::First));
    }

    /// The form kept in the store: a new person, or the one being changed
    /// (a field emptied is taken off the record; fields the form doesn't
    /// show, a note, a picture, are left as they are). Numbers are kept as
    /// E.164 and formatted for the region when shown; a day typed that
    /// isn't one keeps nothing and says so on its row.
    fn keep(&mut self, cx: &Ctx) -> bool {
        use EditField as E;
        self.refused = None;
        if self.val(E::First).is_empty()
            && self.val(E::Last).is_empty()
            && self.val(E::Company).is_empty()
        {
            // Said, not refused in silence: back to the name's row.
            self.need_name = true;
            self.view = View::Edit(E::First);
            self.said = Said::NoName;
            return false;
        }
        let mut days = [None; 2];
        for (k, f) in [E::Birthday, E::Anniversary].into_iter().enumerate() {
            match form::day_typed(self.val(f), cx.us) {
                Some(d) => days[k] = d,
                None => {
                    self.bad_day = Some(f);
                    self.view = View::Edit(f);
                    self.said = Said::BadDay;
                    return false;
                }
            }
        }
        let home = phone::plan(*b"US").unwrap_or(&phone::PLANS[0]);
        Self::form_card(
            &self.form,
            &self.form_n,
            &self.extras[..self.n_extras],
            days,
            &mut self.work,
        );
        let Some(cell) = cx.pim else {
            return self.refuse(Said::NoStore);
        };
        let Ok(mut guard) = cell.try_borrow_mut() else {
            return self.refuse(Said::Busy);
        };
        let Some(store) = guard.as_mut() else {
            return self.refuse(Said::NoStore);
        };
        // The fields the form doesn't show come from the record changed
        // (or the one copied), as they are (wm-compat.md rule 1); a copy
        // gets no UID of its own: Outlook matches by it.
        if let Some(r) = self.editing.or(self.copy_of).and_then(|id| store.get(id)) {
            rp_pim::vcard::unshown_into(&r, &mut self.work);
            if !self.note_changed {
                // A note longer than the form holds, kept whole.
                self.work.note.push(r.text(tag::NOTE));
            }
            if self.editing.is_none() {
                self.work.uid.clear();
            }
        }
        if self.note_changed || self.editing.or(self.copy_of).is_none() {
            self.work.note.clear();
            let k = E::Note.slot().unwrap_or(0);
            self.work.note.push(&self.form[k][..self.form_n[k]]);
        }
        self.form_more_card();
        self.scratch.fill(&self.work, home);
        let f = self.scratch.fields(&self.work);
        let one = 1u32.to_le_bytes();
        let mut all = [(0u8, &[][..]); rp_pim::vcard::FIELDS + 1];
        all[..rp_pim::vcard::FIELDS].copy_from_slice(&f);
        all[rp_pim::vcard::FIELDS] = (tag::FAVOURITE, if self.fav { &one } else { &[] });
        let kept = match self.editing {
            Some(id) => store.change(id, &all).map(|_| id),
            None => store.put(Kind::Contact, None, &all),
        };
        let kept = match kept {
            Ok(id) => {
                self.keep_geo(store, id);
                self.said_kept();
                self.said = Said::Kept(id, self.editing.is_some());
                Some(id)
            }
            Err(e) => {
                drop(guard);
                return self.refuse(Said::Refused(e));
            }
        };
        let ok = kept.is_some();
        if ok {
            self.seen = None;
            self.form_n = [0; SLOTS];
            self.n_extras = 0;
            self.editing = None;
            self.copy_of = None;
        }
        ok
    }

    /// The rows of the sheet the person just kept proves: those of the
    /// fields the form holds.
    fn said_kept(&self) {
        use EditField as E;
        did::stored(did::b(10));
        let mail = !self.val(E::Email).is_empty();
        let mails = self.extras[..self.n_extras].iter().any(|e| !e.phone);
        for (row, fields) in [
            (
                did::w(6),
                &[E::Prefix, E::Middle, E::Suffix, E::Nickname][..],
            ),
            (did::w(8), &[E::Company, E::Department, E::Job, E::Office]),
            (did::w(9), &[E::Mobile, E::Home, E::Work]),
            (did::w(11), &[E::Im]),
            (did::w(12), &[E::Street, E::WorkStreet, E::OtherStreet]),
            (did::w(13), &[E::Website]),
            (did::w(14), &[E::Birthday, E::Anniversary]),
            (
                did::w(15),
                &[E::Spouse, E::Children, E::Assistant, E::Manager],
            ),
            (did::w(16), &[E::Categories]),
        ] {
            if fields.iter().any(|&f| !self.val(f).is_empty()) {
                did::stored(row);
            }
        }
        for (row, yes) in [
            (did::w(10), mail && mails),
            (did::b(15), self.n_extras > 0),
            (did::w(17), self.note_changed),
            (did::w(18), self.copy_of.is_some()),
            (did::b(13), self.geo_pick.is_some()),
        ] {
            if yes {
                did::stored(row);
            }
        }
    }

    /// The name's parts, the department and the categories from the form
    /// into the card, and the office, IM and people as Outlook's own lines
    /// in its kept ones (each old one of their names dropped first).
    fn form_more_card(&mut self) {
        use EditField as E;
        let form = &self.form;
        let form_n = &self.form_n;
        let v = |f: E| f.slot().map_or(&[][..], |k| &form[k][..form_n[k]]);
        let c = &mut self.work;
        c.prefix.clear();
        c.prefix.push(v(E::Prefix));
        c.middle.clear();
        c.middle.push(v(E::Middle));
        c.suffix.clear();
        c.suffix.push(v(E::Suffix));
        c.nickname.clear();
        c.nickname.push(v(E::Nickname));
        c.department.clear();
        c.department.push(v(E::Department));
        c.categories.clear();
        for name in v(E::Categories).split(|&b| b == b',') {
            rp_pim::keep::add_name(&mut c.categories, name);
        }
        let old = c.keep;
        c.keep.clear();
        // The form's work and other addresses first (the first WORK and
        // the first other are what the form reads back).
        for (slot, (kind, fields)) in form::MORE_ADDRESSES.into_iter().enumerate() {
            let parts = fields.map(v);
            if parts.iter().all(|p| p.is_empty()) {
                continue;
            }
            let k = if slot == 1 {
                let n = self.other_kind.iter().position(|&b| b == 0).unwrap_or(8);
                &self.other_kind[..n]
            } else {
                kind
            };
            let mut line = [0u8; 6 * ROOM + 24];
            let n = form::adr_line(k, parts, &mut line);
            let _ = rp_pim::keep::carry(&mut c.keep, &line[..n]);
        }
        // The ADR lines the form took (the first WORK, the first other)
        // dropped: written again from the form above.
        let (mut took_work, mut took_other) = (false, false);
        rp_pim::keep::each_line(old.get(), |l| {
            let mut scratch = [0u8; ROOM];
            let mut parts = [[0u8; ROOM]; 5];
            let mut pn = [0usize; 5];
            let ours = form::OUTLOOK_LINES
                .iter()
                .any(|(_, name)| form::outlook_value(l, name, &mut scratch).is_some())
                || match form::adr_parts(l, &mut parts, &mut pn) {
                    Some(kind) if kind.starts_with(b"WORK\0") && !took_work => {
                        took_work = true;
                        true
                    }
                    Some(_) if !took_other => {
                        took_other = true;
                        true
                    }
                    _ => false,
                };
            if !ours {
                let _ = rp_pim::keep::carry(&mut c.keep, l);
            }
        });
        for (f, name) in form::OUTLOOK_LINES {
            if !v(f).is_empty() {
                let mut line = [0u8; 2 * ROOM + 24];
                let n = form::outlook_line(name, v(f), &mut line);
                let _ = rp_pim::keep::carry(&mut c.keep, &line[..n]);
            }
        }
    }

    /// Copy on a card's menu (Windows Mobile's Copy Contact): the editor
    /// opens as a new contact holding everything this one has; Done adds
    /// it, the original left as it was.
    fn open_copy(&mut self, i: u16, cx: &Ctx) {
        self.open_edit(i, cx);
        if let Some(id) = self.editing.take() {
            self.copy_of = Some(id);
            self.fav = false;
        }
    }

    /// A keep the store could not take: said under the form's title and
    /// in the run log; the form stays as typed.
    fn refuse(&mut self, why: Said) -> bool {
        self.refused = Some(why.words());
        self.said = why;
        false
    }

    /// The address's place with the person (map.rs): the suggestion's when
    /// the address saved is the one picked; taken off when the address
    /// changed any other way (a stale pin is worse than none: the map page
    /// asks again); left as it is when the address didn't change.
    fn keep_geo(&mut self, store: &mut rp_pim::store::Store<'_>, id: u32) {
        let now = self.address_key();
        let bytes;
        let geo: &[u8] = match self.geo_pick {
            Some((at, picked)) if picked == now => {
                bytes = map::geo_bytes(at);
                &bytes
            }
            _ if self.addr_was == now => return,
            _ => &[],
        };
        let _ = store.change(id, &[(tag::GEO, geo)]);
        self.geo_pick = None;
    }

    /// The map page for person `i`: their kept place, or the address asked
    /// about once (map.rs).
    fn open_map(&mut self, i: u16, cx: &Ctx) {
        let Some(p) = self.person(cx, i) else {
            return;
        };
        let at = cx.pim.and_then(|c| c.try_borrow().ok()).and_then(|g| {
            g.as_ref()
                .and_then(|s| s.get(p.id).and_then(|r| map::geo_of(r.text(tag::GEO))))
        });
        self.map = Some(map::MapPage::new(p.id, at));
        self.map_line = map::address_line(&p.address);
        self.go(View::Map(i));
    }

    /// The place found for the map page's address (Photon's first answer
    /// with one), kept on the record.
    fn geo_found(&mut self, ok: bool, body: &[u8], cx: &Ctx) -> Reply {
        // The page's address (its person's), for asking it wider (R415).
        let line = match self.view {
            View::Map(_) => Some(self.map_line),
            _ => None,
        };
        let Some(page) = self.map.as_mut() else {
            return Reply::Nothing;
        };
        if !ok {
            page.status = map::Status::Offline;
            // No link at all: asked again at once, and the shell holds the
            // question until the link is back, so the map comes by itself
            // as its page promises (R398). A refusal or no answer in time
            // is not asked again (it would only fail again, in a loop).
            page.asked = body != rp_app::NO_LINK;
            return Reply::Redraw;
        }
        let mut found = [rp_pim::net::Place::EMPTY; 5];
        let n = rp_pim::net::photon(body, &mut found);
        let Some(at) = found[..n].iter().find_map(|p| p.at) else {
            // Nothing for the whole address: asked again without its
            // street, then its town's first part (R415), before it is said
            // not found.
            if page.wider < map::WIDER_MAX
                && line.is_some_and(|l| map::wider(l.get(), page.wider + 1).is_some())
            {
                page.wider += 1;
                page.asked = false;
                page.status = map::Status::Finding;
                return Reply::Redraw;
            }
            page.status = map::Status::NotFound;
            return Reply::Redraw;
        };
        page.at = Some(at);
        page.status = map::Status::Drawing;
        // Near, not at, the place: shown, never kept (a stale or wrong pin
        // on the record is worse than asking again).
        if page.wider > 0 {
            return Reply::Redraw;
        }
        let id = page.id;
        if let Some(cell) = cx.pim
            && let Ok(mut g) = cell.try_borrow_mut()
            && let Some(store) = g.as_mut()
        {
            let _ = store.change(id, &[(tag::GEO, &map::geo_bytes(at))]);
            self.seen = None;
        }
        Reply::Redraw
    }

    /// The previews' map page: person `i`, the picture lent.
    pub fn mock_map(&mut self, i: u16, at: (i32, i32), pic: Option<Pic>) {
        let id = self.id_of(i).unwrap_or(0);
        let mut page = map::MapPage::new(id, Some(at));
        if let Some(pic) = pic {
            page.pic = Some((pic, page.zoom));
            page.status = map::Status::Shown;
        }
        self.map = Some(page);
        self.view = View::Map(i);
    }

    /// Mock-ups only (R477): the map page as it would be with street data.
    pub fn mock_streets(&mut self, area: map::Area) {
        if let Some(page) = self.map.as_mut() {
            page.zoom = 15;
            page.area = area;
        }
    }

    /// The map page's taps and keys: zoom (the keys, or the D-pad's up and
    /// down), the address copied (its card, or the centre key), back.
    fn map_event(&mut self, e: Event, i: u16, cx: &Ctx) -> Reply {
        let Some(page) = self.map.as_mut() else {
            return Reply::Nothing;
        };
        let [plus, minus] = map::ZOOM_KEYS;
        let by = match e {
            Event::PenUp { x, y } if plus.contains_point(x, y) => 1,
            Event::PenUp { x, y } if minus.contains_point(x, y) => -1,
            Event::Key(Key::Up) => 1,
            Event::Key(Key::Down) => -1,
            Event::PenUp { x, y }
                if map::KEEP_KEY.contains_point(x, y) && page.area != map::Area::None =>
            {
                return if page.press_keep() {
                    Reply::Redraw
                } else {
                    Reply::Nothing
                };
            }
            // Across to the keep key and back to the address.
            Event::Key(Key::Left | Key::Right) if page.area != map::Area::None => {
                (page.on_keep, page.sure) = (!page.on_keep, false);
                return Reply::Redraw;
            }
            Event::Key(Key::Enter) if page.on_keep && page.area != map::Area::None => {
                page.press_keep();
                return Reply::Redraw;
            }
            Event::Tick if page.copied > 0 => {
                page.copied -= 1;
                return if page.copied > 0 {
                    Reply::Animate
                } else {
                    Reply::Redraw
                };
            }
            Event::PenUp { x, y } if map::ADDRESS_CARD.contains_point(x, y) => {
                return self.map_copy(i, cx);
            }
            Event::Key(Key::Enter) => return self.map_copy(i, cx),
            Event::Key(Key::SoftLeft) => {
                self.map = None;
                self.go(View::Card(i));
                return Reply::Redraw;
            }
            _ => return Reply::Nothing,
        };
        if page.zoom_by(by) {
            Reply::Redraw
        } else {
            Reply::Nothing
        }
    }

    /// The map page's address onto the clipboard, with its mark for a
    /// second (as the card's lines).
    fn map_copy(&mut self, i: u16, cx: &Ctx) -> Reply {
        if let Some(p) = self.person(cx, i) {
            *cx.clip.borrow_mut() = Text::of(map::address_line(&p.address).get());
        }
        if let Some(page) = self.map.as_mut() {
            page.copied = 32;
        }
        Reply::Animate
    }

    /// The address as the form holds it, every part (street, city, region,
    /// postal code, country), as one number: whether it changed since it
    /// was opened or picked.
    fn address_key(&self) -> u32 {
        use EditField as E;
        let mut h = 0x811C_9DC5u32;
        for f in [E::Street, E::City, E::Region, E::Postal, E::Country] {
            for &b in self.val(f).iter().chain(b"\n") {
                h = (h ^ u32::from(b)).wrapping_mul(0x0100_0193);
            }
        }
        h
    }

    /// The form as a card, into `c` (the app's own: not on a frame).
    #[inline(never)]
    fn form_card(
        form: &[[u8; ROOM]; SLOTS],
        form_n: &[usize; SLOTS],
        extras: &[Extra],
        days: [Option<Day>; 2],
        c: &mut rp_pim::vcard::Card,
    ) {
        use EditField as E;
        let v = |f: E| f.slot().map_or(&[][..], |k| &form[k][..form_n[k]]);
        c.clear();
        c.first.push(v(E::First));
        c.last.push(v(E::Last));
        c.company.push(v(E::Company));
        c.job.push(v(E::Job));
        for (f, label) in [
            (E::Mobile, &b"MOBILE"[..]),
            (E::Home, b"HOME"),
            (E::Work, b"WORK"),
        ] {
            if !v(f).is_empty() {
                let _ = c.add_phone(label, v(f));
            }
        }
        if !v(E::Email).is_empty() {
            let _ = c.add_email(b"Other", v(E::Email));
        }
        for e in extras.iter().filter(|e| e.value_n > 0) {
            let _ = if e.phone {
                c.add_phone(e.label(), &e.value[..e.value_n])
            } else {
                c.add_email(e.label(), &e.value[..e.value_n])
            };
        }
        for (k, f) in [E::Street, E::City, E::Region, E::Postal, E::Country]
            .into_iter()
            .enumerate()
        {
            c.address[k].push(v(f));
        }
        c.birthday = days[0];
        c.anniversary = days[1];
        c.url.push(v(E::Website));
    }

    /// The person being changed taken out of the store.
    fn delete(&mut self, cx: &Ctx) -> bool {
        let Some(id) = self.editing else { return false };
        let done = cx
            .pim
            .and_then(|c| c.try_borrow_mut().ok())
            .is_some_and(|mut g| g.as_mut().is_some_and(|s| s.remove(id).is_ok()));
        if done {
            Self::photo_drop(cx, id);
            self.seen = None;
            did::did(did::w(19));
            self.editing = None;
        }
        done
    }

    /// The previews: those of these last names chosen, once the people are
    /// read (the first draw).
    /// `slim`: in the names-only list.
    pub fn preview_several(&mut self, last: &'static [&'static [u8]], slim: bool) {
        self.preview = last;
        self.preview_slim = slim;
        self.several.start(None);
    }

    /// Everyone chosen deleted, their pictures with them.
    fn delete_several(&mut self, cx: &Ctx) {
        for &id in self.several.ids() {
            let gone = cx
                .pim
                .and_then(|c| c.try_borrow_mut().ok())
                .is_some_and(|mut g| g.as_mut().is_some_and(|s| s.remove(id).is_ok()));
            if gone {
                Self::photo_drop(cx, id);
            }
        }
        self.seen = None;
        self.several.end();
    }

    /// A name under the stylus: held half a second, choosing several is
    /// offered there (R692). A drag is no hold.
    fn held(&mut self, e: Event, ms: u32) -> Reply {
        match e {
            Event::PenDown { x, y } if !self.several.on() && self.ask.is_none() => {
                self.hold = self.rows_at[..self.n_rows]
                    .iter()
                    .find(|(r, _)| r.contains_point(x, y))
                    .map(|t| (t.1, ms));
                self.down_at = (x, y);
            }
            Event::PenMove { x, y } => {
                let (x0, y0) = self.down_at;
                if x.abs_diff(x0).max(y.abs_diff(y0)) > rp_app::scroll::DRAG_PX {
                    self.hold = None;
                }
            }
            Event::Tick => {
                let (x, y) = self.down_at;
                let row = self
                    .hold
                    .filter(|h| ms.wrapping_sub(h.1) >= several::HOLD_MS)
                    .and_then(|_| {
                        self.rows_at[..self.n_rows]
                            .iter()
                            .find(|(r, _)| r.contains_point(x, y))
                    });
                if let Some(&(r, i)) = row {
                    // In the row's middle, or over a favorite's picture.
                    let left = (r.x + r.w / 2).saturating_sub(90);
                    let left = left.clamp(MARGIN, LIST_VIEW.right() - 184);
                    let key = Rect::new(left, r.y + (r.h / 2).saturating_sub(20), 180, 40);
                    self.hold = None;
                    self.ask = Some((i, key));
                    self.ask_held = true;
                    return Reply::Redraw;
                }
            }
            _ => {}
        }
        if self.hold.is_some() {
            Reply::Animate
        } else {
            Reply::Nothing
        }
    }

    /// The list from its first page (the search or the letter changed).
    fn first_page(&mut self) {
        self.rows_scroll.top();
        if self.jump.is_some() {
            did::did(did::b(7));
        }
    }

    /// The list moved: drawn, and frames kept coming while it flies.
    /// The edit form's window (its rows under the title, to the tabs'
    /// line).
    const fn form_view() -> Rect {
        Rect::new(0, FORM_Y, W, 596 - FORM_Y)
    }

    fn form_moved(&self) -> Reply {
        if self.form_scroll.moving() {
            Reply::Animate
        } else {
            Reply::Redraw
        }
    }

    fn list_moved(&self) -> Reply {
        did::did(did::b(11));
        if self.rows_scroll.moving() {
            Reply::Animate
        } else {
            Reply::Redraw
        }
    }

    /// The text target `kind` of the card copies: a line (its two lines
    /// joined for an address), or (the Copy key) the first number.
    fn card_text(&self, p: &Person, kind: u8) -> Text<96> {
        if let Some(d) = self.details[..self.n_details].get(usize::from(kind).wrapping_sub(10)) {
            let mut b = [0u8; 96];
            let mut n = 0;
            for &c in d
                .value
                .get()
                .iter()
                .chain(if d.more.is_empty() { &b""[..] } else { b", " })
                .chain(d.more.get())
            {
                if n < b.len() {
                    b[n] = c;
                    n += 1;
                }
            }
            return Text::of(&b[..n]);
        }
        p.phones
            .iter()
            .find(|ph| !ph.1.is_empty())
            .map_or(Text::EMPTY, |ph| Text::of(shown(ph.1.get()).get()))
    }

    /// Shows `view` (the tools and the doubles counted at the next draw,
    /// where the store is).
    pub fn show(&mut self, view: View) {
        self.view = view;
        self.recount = matches!(view, View::Tools | View::Merge);
    }

    /// An extra phone or e-mail added to the editor and typed in (the
    /// previews).
    pub fn typed_extra(&mut self, phone: bool, label: &[u8], value: &[u8]) {
        if self.n_extras < EXTRAS {
            self.extras[self.n_extras] = Extra::of(phone, label, value);
            self.n_extras += 1;
        }
    }

    /// Field `at` typed (the previews).
    pub fn typed_field(&mut self, at: EditField, text: &[u8]) {
        self.put(at, text);
    }

    /// A day typed that isn't one, said on its row (the previews).
    pub fn typed_bad_day(&mut self, at: EditField, text: &[u8]) {
        self.put(at, text);
        self.bad_day = Some(at);
    }

    /// Types into the editor's fields (the previews).
    pub fn typed(&mut self, first: &[u8], mobile: &[u8], street: &[u8]) {
        self.put(EditField::First, first);
        self.put(EditField::Mobile, mobile);
        self.put(EditField::Street, street);
    }

    /// Suggestions read from an address service's answer (Photon's
    /// GeoJSON): the network's answer, and the previews' canned one.
    pub fn set_places_from(&mut self, answer: &[u8]) {
        let mut found = [rp_pim::net::Place::EMPTY; 5];
        let n = rp_pim::net::photon(answer, &mut found);
        self.places = [None; 5];
        for (slot, p) in self.places.iter_mut().zip(&found[..n]) {
            *slot = Some(Place {
                street: Text::of(p.street.get()),
                city: Text::of(p.city.get()),
                at: p.at,
            });
        }
        self.offline = false;
    }

    /// Offline: the addresses already kept whose street starts as typed.
    fn places_kept(&mut self, cx: &Ctx) {
        self.places = [None; 5];
        self.offline = true;
        let typed = Text::<48>::of(self.val(EditField::Street));
        let typed = typed.get();
        let Some(cell) = cx.pim else { return };
        let Ok(guard) = cell.try_borrow() else { return };
        let Some(store) = guard.as_ref() else { return };
        let mut k = 0;
        for r in store.all(Kind::Contact) {
            let a = Address::of(r.text(tag::ADDRESS));
            let st = a.street;
            if k < 5 && words::starts(st, typed).is_some() {
                let mut city = [0u8; 96];
                let n = a.city_text(&mut city);
                self.places[k] = Some(Place {
                    street: Text::of(st),
                    city: Text::of(&city[..n]),
                    at: map::geo_of(r.text(tag::GEO)),
                });
                k += 1;
            }
        }
    }

    /// Suggestion `k` taken: street and city filled, the list gone.
    fn take_place(&mut self, k: usize) {
        let Some(p) = self.places.get(k).copied().flatten() else {
            return;
        };
        self.put(EditField::Street, p.street.get());
        let a = Address::city_line(p.city.get());
        self.put(EditField::City, a.city);
        self.put(EditField::Region, a.region);
        self.put(EditField::Postal, a.postal);
        // The suggestion's place, kept if the address saved is this one.
        self.geo_pick = p.at.map(|at| (at, self.address_key()));
        self.places = [None; 5];
        self.asked = Text::of(p.street.get());
    }

    /// The first names kept that start as the one typed (the strip).
    fn names_like(&mut self, cx: &Ctx) {
        self.names = [Text::EMPTY; 3];
        let typed = Text::<48>::of(self.val(EditField::First));
        let typed = typed.get();
        if typed.is_empty() {
            return;
        }
        let Some(cell) = cx.pim else { return };
        let Ok(guard) = cell.try_borrow() else { return };
        let Some(store) = guard.as_ref() else { return };
        let mut k = 0;
        for r in store.all(Kind::Contact) {
            let f = r.text(tag::FIRST);
            if k < 3
                && f.len() > typed.len()
                && words::starts(f, typed).is_some()
                && !self.names[..k].iter().any(|n| n.get() == f)
            {
                self.names[k] = Text::of(f);
                k += 1;
            }
        }
    }

    /// Everyone put in the order chosen (Settings' Sorted by), once a
    /// change of the store or of the setting: each found their place by
    /// halves, so 800 people take some 8,000 looks at a name. (The
    /// library's sort was 5,060 bytes of the program: R552.) Equal names
    /// stay in the store's order.
    fn sort(&mut self, store: &rp_pim::store::Store<'_>) {
        let by = self.prefs[SET_SORT];
        let key = |row: &Row| {
            store
                .at(row.at)
                .map_or([0; 48], |r| sort_key(by, names_of(&r)))
        };
        for i in 0..self.n_people {
            let k = key(&self.people[i]);
            let (mut a, mut b) = (0, i);
            while a < b {
                let mid = (a + b) / 2;
                if key(&self.people[usize::from(self.order[mid])]) > k {
                    b = mid;
                } else {
                    a = mid + 1;
                }
            }
            self.order.copy_within(a..i, a + 1);
            self.order[a] = i as u16;
            let l = k[0].to_ascii_uppercase();
            self.people[i].letter = if l == 0 { b'#' } else { l };
        }
        self.ordered = Some(by);
        self.found_for = None;
    }

    /// Who the list shows: everyone the search, the letter and the
    /// Favorites tab leave, in order. Looked for once a change of any.
    fn find(&mut self, cx: &Ctx) {
        let Some(guard) = cx.pim.and_then(|c| c.try_borrow().ok()) else {
            return;
        };
        let Some(store) = guard.as_ref() else { return };
        if self.seen != Some(store.changes()) {
            return;
        }
        if self.ordered != Some(self.prefs[SET_SORT]) {
            self.sort(store);
        }
        let now = Some((
            self.seen,
            self.query,
            self.query_n,
            self.jump,
            self.only_favourites,
            self.prefs[SET_SORT],
        ));
        if self.found_for == now {
            return;
        }
        self.found_for = now;
        let q = &self.query[..self.query_n];
        let mut last = None;
        self.n_found = 0;
        for &i in &self.order[..self.n_people] {
            let row = self.people[usize::from(i)];
            if self.jump.is_some_and(|j| row.letter < j) || (self.only_favourites && !row.favourite)
            {
                continue;
            }
            let Some(r) = store.at(row.at) else { continue };
            if !q.is_empty() && !matches(&Person::of(&r), q) {
                continue;
            }
            let group = Some(group_of(self.prefs[SET_SORT], names_of(&r)));
            self.found[self.n_found] = if group == last { i } else { i | FIRST };
            self.n_found += 1;
            last = group;
        }
    }

    /// The D-pad's left and right on a person: the list from the letter
    /// before or after theirs (the strip's letters are the stylus's).
    fn letter_step(&mut self, on: bool) -> bool {
        let Some(&(_, i)) = self.rows_at[..self.n_rows]
            .iter()
            .find(|t| Some(t.0) == self.focus.rect() && t.0.w > WIDE / 2)
        else {
            return false;
        };
        let at = self.people[usize::from(i)].letter;
        let there = |p: &&Row| !self.only_favourites || p.favourite;
        let all = self.people[..self.n_people]
            .iter()
            .filter(there)
            .map(|p| p.letter);
        let to = if on {
            all.filter(|&l| l > at).min()
        } else {
            all.filter(|&l| l < at).max()
        };
        let Some(to) = to else { return false };
        self.jump = Some(to);
        self.first_page();
        self.focus_edge = Some(false);
        true
    }

    /// The list's row height (Settings' "Rows").
    fn row_h(&self) -> i32 {
        if self.prefs[SET_ROWS] == 1 {
            ROW_SLIM
        } else {
            ROW_H
        }
    }

    fn paint(&mut self, cx: &Ctx) {
        // (again when the look changes under it, from the shade)
        let light = Some(cx.look.light);
        if self.painted == light {
            return;
        }
        if let Some(p) = cx.pics {
            let old = self.discs.iter_mut().chain(&mut self.bigs);
            for d in old.filter_map(Option::take) {
                p.free(d);
            }
            for (k, d) in self.discs.iter_mut().enumerate() {
                *d = kit::gloss_disc(p, 40, kit::person_disc(cx, kit::IDENTITY[k]));
            }
            for (k, d) in self.bigs.iter_mut().enumerate() {
                *d = kit::gloss_disc(p, 64, kit::person_disc(cx, kit::IDENTITY[k]));
            }
            // (its slot the chooser's while that shows a picture there)
            if self.painted.is_none() || self.big.is_some() {
                if let Some(d) = self.big.take() {
                    p.free(d);
                }
                self.big = kit::disc(p, 96, kit::person_disc(cx, tint::CONTACTS), None);
            }
        }
        self.painted = light;
    }

    /// A favourite's big disc, by the name's colour.
    fn big_for(&self, name: &[u8]) -> Option<Pic> {
        let c = kit::colour_of(name);
        let k = kit::IDENTITY.iter().position(|&x| x == c).unwrap_or(0);
        self.bigs[k]
    }

    fn disc_for(&self, name: &[u8]) -> Option<Pic> {
        let c = kit::colour_of(name);
        let k = kit::IDENTITY.iter().position(|&x| x == c).unwrap_or(0);
        self.discs[k]
    }

    fn list(&mut self, f: &mut Frame, cx: &Ctx) {
        self.n_rows = 0;
        self.find(cx);
        let query = self.query;
        let q = &query[..self.query_n];
        let n = self.n_found;
        if n > 0 {
            did::shown(did::b(1));
            did::shown(did::w(1));
            if self.query_n > 0 {
                did::did(did::b(6));
                did::did(did::w(4));
            }
            if self.only_favourites {
                did::did(did::b(2));
            }
            if self.prefs[SET_SORT] == BY_COMPANY {
                did::shown(did::w(2));
            }
            if self.prefs[SET_ROWS] == 1 {
                did::shown(did::w(3));
            }
        }
        let mut s = [0u8; 24];
        let mut k = 0;
        let mut num = n;
        let mut digits = [0u8; 4];
        let mut d = digits.len();
        loop {
            d -= 1;
            digits[d] = b'0' + (num % 10) as u8;
            num /= 10;
            if num == 0 {
                break;
            }
        }
        for &c in digits[d..].iter().chain(b" people") {
            s[k] = c;
            k += 1;
        }
        // The band (R469): the name, the count and the favourites, the
        // menu's dots at its right.
        let favs = self.people[..self.n_people]
            .iter()
            .filter(|p| p.favourite)
            .count();
        let mut live = [0u8; 64];
        let mut ln = 0;
        for &c in s[..k].iter() {
            live[ln] = c;
            ln += 1;
        }
        if favs > 0 && !self.only_favourites {
            for &c in b" \x80 " {
                live[ln] = c;
                ln += 1;
            }
            let mut d = [0u8; 4];
            let mut dn = d.len();
            let mut v = favs;
            loop {
                dn -= 1;
                d[dn] = b'0' + (v % 10) as u8;
                v /= 10;
                if v == 0 {
                    break;
                }
            }
            for &c in d[dn..].iter().chain(if favs == 1 {
                &b" favorite"[..]
            } else {
                &b" favorites"[..]
            }) {
                live[ln] = c;
                ln += 1;
            }
        }
        // Never left out in silence.
        if self.n_more > 0 {
            for &c in b" \x80 more on the card" {
                live[ln] = c;
                ln += 1;
            }
        }
        kit::large_title(
            f,
            cx,
            kit::BAND_TOP,
            if self.only_favourites {
                b"Favorites"
            } else {
                b"Contacts"
            },
            &live[..ln],
            tint::CONTACTS,
        );
        kit::foot_tabs(
            f,
            cx,
            &TABS,
            usize::from(self.only_favourites),
            tint::CONTACTS,
        );
        // Search, its hint the count.
        let field = SEARCH;
        kit::panel(f, cx, field);
        self.tools_key(f, cx);
        let mut hint = [0u8; 32];
        let mut hn = 0;
        for &c in b"Search ".iter().chain(&s[..k]) {
            hint[hn] = c;
            hn += 1;
        }
        kit::typed(f, cx, field, q, &hint[..hn], self.searching);
        // One continuous list under the search (R414: it turned pages),
        // moved by the stylus and flung: everything below drawn at the
        // list's offset, clipped to its window, the rows outside it
        // skipped.
        let view = LIST_VIEW;
        let top = i32::from(view.y);
        let bottom = i32::from(view.y + view.h);
        let mut y = top - self.rows_scroll.offset();
        // Every row any part of which is inside the window, cut at its
        // edge, still or moving (R471).
        let scroll = self.rows_scroll;
        let vis = |y: i32, h: i32| scroll.shows(view, y, h);
        let outer = self.rows_scroll.window(f, Rect::new(0, view.y, W, view.h));
        let searching = !q.is_empty() || self.jump.is_some();
        // The favourites grid: large discs with initials, three across
        // (not while searching: the matches come first).
        if !searching && !self.only_favourites {
            if vis(y, 22) && y >= 0 {
                kit::section_in(f, cx, y as u16, b"FAVORITES", tint::CONTACTS, WIDE - 24);
            }
            y += 22;
            let mut col = 0u16;
            for at in 0..n {
                let i = self.found[at] & !FIRST;
                if col == 4 {
                    break;
                }
                if !self.people[usize::from(i)].favourite {
                    continue;
                }
                let Some(p) = self.person(cx, i) else {
                    continue;
                };
                if vis(y, 100) && y >= 0 {
                    let cell = Rect::new(MARGIN + col * 104, y as u16, 104, 100);
                    let mut nm = [0u8; 64];
                    let nn = name(&p, &mut nm);
                    let disc = self.big_for(&nm[..nn]);
                    self.avatar(
                        f,
                        cx,
                        Some(p.id),
                        disc,
                        (cell.x + 20, cell.y + 2),
                        64,
                        cx.fonts.title,
                        &nm[..nn],
                    );
                    kit::centred(f, cell, cell.y + 90, cx.fonts.ui, TEXT, p.first.get());
                    // A favourite opens its card (drawn, so a target).
                    if self.n_rows < self.rows_at.len() {
                        self.rows_at[self.n_rows] = (cell.intersect(&view), i);
                        self.n_rows += 1;
                    }
                }
                col += 1;
            }
            y += 104;
        }
        // Everyone, by letter (or company): each group's people on one
        // glass card.
        let rh = self.row_h();
        let slim = rh == ROW_SLIM;
        let mut at = 0;
        while at < n {
            let mut group = 1;
            while at + group < n && self.found[at + group] & FIRST == 0 {
                group += 1;
            }
            if vis(y, 22)
                && y >= 0
                && let Some(p) = self.person(cx, self.found[at] & !FIRST)
            {
                let (l, ln) = group_of(
                    self.prefs[SET_SORT],
                    [p.first.get(), p.last.get(), p.company.get()],
                );
                kit::section_in(f, cx, y as u16, &l[..ln], DIM, WIDE - 24);
            }
            y += 22;
            let h = group as i32 * rh;
            if y + h > top && y < bottom {
                // The whole card, cut only by the screen's edge ([`panel_at`]
                // keeps its shading and its rows' keys): cut to the window
                // it was a new card each frame of a drag, every row on it
                // new with it, and letters of four or more people left the
                // 3D core for the 2D engine all the way (R1152).
                kit::panel_at(f, cx, MARGIN, y, WIDE - 24, h as u16);
            }
            for k in 0..group {
                let i = self.found[at + k] & !FIRST;
                let ry = y + k as i32 * rh;
                if !vis(ry, rh) || ry < 0 {
                    continue;
                }
                let Some(p) = self.person(cx, i) else {
                    continue;
                };
                let r = Rect::new(MARGIN, ry as u16, WIDE - 24, rh as u16);
                if k > 0 && vis(ry - rh, rh) {
                    let inset = if slim { 14 } else { 62 };
                    f.push(rp_app::Cmd::Tint {
                        r: Rect::new(r.x + inset, r.y, r.w - inset - 14, 1),
                        color: kit::alpha(TEXT, 0x28),
                    });
                }
                if self.n_rows < self.rows_at.len() {
                    self.rows_at[self.n_rows] = (r.intersect(&view), i);
                    self.n_rows += 1;
                }
                let mut nm = [0u8; 64];
                let nn = name(&p, &mut nm);
                if slim {
                    // Names only: the name and the first number, no
                    // picture, a third more to a screen.
                    let left = if self.several.has(p.id) {
                        self.several.check(f, cx, r.x + 8, r.y + 5, 24);
                        r.x + 40
                    } else {
                        r.x + 14
                    };
                    let wide = r.x + 284 - left;
                    kit::fitted(f, left, r.y + 23, cx.fonts.ui, TEXT, &nm[..nn], wide);
                    if let Some(m) = words::find(&nm[..nn], q) {
                        let x = left + cx.fonts.ui.width(&nm[..m.start]);
                        kit::text(f, x, r.y + 23, cx.fonts.ui, kit::FOCUS, &nm[m]);
                    }
                    if !p.phones[0].1.is_empty() {
                        let ph = shown(p.phones[0].1.get());
                        kit::right(f, r.right() - 14, r.y + 23, cx.fonts.label, DIM, ph.get());
                    }
                    continue;
                }
                // Chosen, the picture is the check (R692).
                if self.several.has(p.id) {
                    self.several.check(f, cx, r.x + 12, r.y + 7, 40);
                } else {
                    let disc = self.disc_for(&nm[..nn]);
                    self.avatar(
                        f,
                        cx,
                        Some(p.id),
                        disc,
                        (r.x + 12, r.y + 7),
                        40,
                        cx.fonts.ui,
                        &nm[..nn],
                    );
                }
                kit::fitted(f, r.x + 66, r.y + 24, cx.fonts.ui, TEXT, &nm[..nn], 220);
                // The match in the name, in the system accent.
                if let Some(m) = words::find(&nm[..nn], q) {
                    let x = r.x + 66 + cx.fonts.ui.width(&nm[..m.start]);
                    kit::text(f, x, r.y + 24, cx.fonts.ui, kit::FOCUS, &nm[m]);
                }
                let sub = if p.company.is_empty() {
                    p.email.get()
                } else {
                    p.company.get()
                };
                kit::fitted(f, r.x + 66, r.y + 44, cx.fonts.label, DIM, sub, 220);
                if !p.phones[0].1.is_empty() {
                    let ph = shown(p.phones[0].1.get());
                    kit::right(f, r.right() - 14, r.y + 24, cx.fonts.ui, DIM, ph.get());
                }
            }
            y += h + 4;
            at += group;
        }
        if n == 0 && vis(y, 30) && y >= 0 {
            kit::text(
                f,
                MARGIN + 8,
                y as u16 + 24,
                cx.fonts.ui,
                DIM,
                b"No one matches",
            );
        }
        if let Some(down) = self.focus_edge.take() {
            let rows = self.rows_at[..self.n_rows].iter().map(|r| r.0);
            let edge = if down {
                rows.max_by_key(|r| r.y)
            } else {
                rows.min_by_key(|r| r.y)
            };
            if let Some(r) = edge {
                self.focus.set(r);
            }
        }
        // The content's length: how far it scrolls (a little room under the
        // last card).
        let content =
            (y + self.rows_scroll.offset() - top + 8).clamp(0, i32::from(u16::MAX)) as u16;
        self.rows_scroll.fit(content, view.h);
        self.rows_scroll
            .close(f, cx, Rect::new(0, view.y, W, view.h), outer);
        // A name held: what is offered for it.
        if let Some((_, key)) = self.ask {
            several::offer(f, cx, key);
        }
        // The letter strip; the letter under the pen large beside it.
        let strip = STRIP;
        for (k, c) in (b'A'..=b'Z').enumerate() {
            let col = if self.jump == Some(c) {
                kit::FOCUS
            } else {
                TEXT
            };
            kit::centred(
                f,
                Rect::new(strip.x, 0, strip.w, 1),
                strip.y + 12 + k as u16 * STRIP_STEP,
                cx.fonts.label,
                col,
                &[c],
            );
        }
        if let Some(c) = self.bubble {
            let r = Rect::new(
                strip.x - 96,
                (strip.y + (u16::from(c - b'A')) * STRIP_STEP)
                    .saturating_sub(30)
                    .max(kit::CONTENT.y),
                80,
                72,
            );
            kit::key(f, cx, r, kit::KeyState::On);
            kit::centred(f, r, r.y + 50, cx.fonts.title, TEXT, &[c]);
        }
    }

    /// Person `p`'s card's lines from their record: the numbers and
    /// e-mails (the three kept on their own, then each extra with its own
    /// label), the address, the days, the website, the note.
    fn details_of(&mut self, cx: &Ctx, p: &Person) {
        self.n_details = 0;
        let Some(guard) = cx.pim.and_then(|c| c.try_borrow().ok()) else {
            return;
        };
        let Some(r) = guard.as_ref().and_then(|s| s.get(p.id)) else {
            return;
        };
        let add = |this: &mut Self, label: &[u8], value: &[u8], more: &[u8]| {
            if this.n_details < DETAILS && !value.is_empty() {
                // Labels shown in capitals, as the fixed ones are.
                let mut l = [0u8; 24];
                let n = label.len().min(24);
                for (o, c) in l.iter_mut().zip(&label[..n]) {
                    *o = c.to_ascii_uppercase();
                }
                this.details[this.n_details] = Detail {
                    label: Text::of(&l[..n]),
                    value: Text::of(value),
                    more: Text::of(more),
                };
                this.n_details += 1;
            }
        };
        for (label, number) in &p.phones {
            if !number.is_empty() {
                did::shown(did::w(23));
                add(self, label, shown(number.get()).get(), b"");
            }
        }
        let more = r.text(tag::MORE);
        for e in rp_pim::contact::entries(more).filter(|e| e.kind == rp_pim::contact::Kind::Phone) {
            add(
                self,
                if e.label.is_empty() {
                    b"Other"
                } else {
                    e.label
                },
                shown(e.value).get(),
                b"",
            );
        }
        add(self, b"E-MAIL", p.email.get(), b"");
        for e in rp_pim::contact::entries(more).filter(|e| e.kind == rp_pim::contact::Kind::Email) {
            add(
                self,
                if e.label.is_empty() {
                    b"Other"
                } else {
                    e.label
                },
                e.value,
                b"",
            );
        }
        if !p.address[0].is_empty() || !p.address[1].is_empty() {
            let (a, b) = if p.address[0].is_empty() {
                (p.address[1], Text::EMPTY)
            } else {
                (p.address[0], p.address[1])
            };
            add(self, b"HOME", a.get(), b.get());
        }
        for (label, t) in [
            (&b"BIRTHDAY"[..], tag::BIRTHDAY),
            (b"ANNIV.", tag::ANNIVERSARY),
        ] {
            if let Some(d) = Day::of_field(r.text(t)) {
                let (b, n) = form::day_shown(d, cx.us);
                let mut more = [0u8; 24];
                let mut m = 0;
                // The age or the years at the next one.
                if let Some(y) = d.years_on(d.next_from(cx.now.day)) {
                    let mut put = |s: &[u8]| {
                        for &c in s {
                            if m < more.len() {
                                more[m] = c;
                                m += 1;
                            }
                        }
                    };
                    put(if t == tag::BIRTHDAY { b"turns " } else { b"" });
                    let mut digits = [0u8; 5];
                    let mut k = digits.len();
                    let mut v = y;
                    loop {
                        k -= 1;
                        digits[k] = b'0' + (v % 10) as u8;
                        v /= 10;
                        if v == 0 {
                            break;
                        }
                    }
                    put(&digits[k..]);
                    put(if t == tag::BIRTHDAY {
                        b" next"
                    } else {
                        b" years next"
                    });
                }
                add(self, label, &b[..n], &more[..m]);
            }
        }
        // The work and other addresses (kept ADR lines): the street, and
        // the rest under it.
        let mut seen = [false; 2];
        rp_pim::keep::each_line(r.text(tag::KEEP), |l| {
            let mut parts = [[0u8; form::ROOM]; 5];
            let mut pn = [0usize; 5];
            let Some(kind) = form::adr_parts(l, &mut parts, &mut pn) else {
                return;
            };
            let slot = usize::from(!kind.starts_with(b"WORK\0"));
            if seen[slot] {
                return;
            }
            seen[slot] = true;
            let mut rest = [0u8; 96];
            let mut n = 0;
            for (k, sep) in [(1, &b""[..]), (2, b", "), (3, b" "), (4, b", ")] {
                if pn[k] == 0 {
                    continue;
                }
                for &b in if n > 0 { sep } else { b"" }
                    .iter()
                    .chain(&parts[k][..pn[k]])
                {
                    if n < rest.len() {
                        rest[n] = b;
                        n += 1;
                    }
                }
            }
            let (street, rest) = if pn[0] > 0 {
                (&parts[0][..pn[0]], &rest[..n])
            } else {
                (&rest[..n], &[][..])
            };
            add(
                self,
                if slot == 0 {
                    b"WORK ADDRESS"
                } else {
                    b"OTHER ADDRESS"
                },
                street,
                rest,
            );
        });
        add(self, b"WEBSITE", r.text(tag::WEBSITE), b"");
        add(self, b"DEPT.", r.text(tag::DEPARTMENT), b"");
        add(self, b"NICKNAME", r.text(tag::NICKNAME), b"");
        // Outlook's own lines: the office, IM and the people.
        for (label, name) in [
            (&b"OFFICE"[..], &b"X-MS-OFFICE"[..]),
            (b"IM", b"X-MS-IMADDRESS"),
            (b"SPOUSE", b"X-MS-SPOUSE"),
            (b"CHILDREN", b"X-MS-CHILD"),
            (b"ASSISTANT", b"X-MS-ASSISTANT"),
            (b"MANAGER", b"X-MS-MANAGER"),
        ] {
            let mut v = [0u8; form::ROOM];
            let mut n = 0;
            rp_pim::keep::each_line(r.text(tag::KEEP), |l| {
                if n == 0 {
                    n = form::outlook_value(l, name, &mut v).unwrap_or(0);
                }
            });
            add(self, label, &v[..n], b"");
        }
        let (mut cats, mut cn) = ([0u8; 96], 0);
        for (k, c) in rp_pim::keep::names(r.text(tag::CATEGORIES)).enumerate() {
            for &b in if k > 0 { &b", "[..] } else { b"" }.iter().chain(c) {
                if cn < cats.len() {
                    cats[cn] = b;
                    cn += 1;
                }
            }
        }
        add(self, b"CATEGORIES", &cats[..cn], b"");
        let note = r.text(tag::NOTE);
        let first = &note[..note.iter().position(|&c| c == b'\n').unwrap_or(note.len())];
        add(self, b"NOTE", first, b"");
    }

    fn card(&mut self, f: &mut Frame, cx: &Ctx, i: u16) {
        self.n_card = 0;
        let Some(p) = self.person(cx, i) else {
            return;
        };
        self.details_of(cx, &p);
        let mut nm = [0u8; 64];
        let nn = name(&p, &mut nm);
        // The band: the big avatar on the person's colour.
        let band = Rect::new(0, 36, W, 200);
        kit::panel(f, cx, Rect::new(8, band.y + 4, W - 16, band.h - 8));
        // (A touch on it chooses the person's picture.)
        let big = self.big;
        self.avatar(
            f,
            cx,
            Some(p.id),
            big,
            ((W - 96) / 2, 48),
            96,
            cx.fonts.title,
            &nm[..nn],
        );
        self.card_at[0] = (Rect::new((W - 96) / 2, 48, 96, 96), PICTURE);
        self.n_card = 1;
        let line = Rect::new(0, 0, W, 1);
        kit::centred(f, line, 180, cx.fonts.title, TEXT, &nm[..nn]);
        // "Programmer, Analytical Engines".
        let mut sub = [0u8; 72];
        let mut sn = 0;
        for &c in p
            .job
            .get()
            .iter()
            .chain(if p.job.is_empty() || p.company.is_empty() {
                &b""[..]
            } else {
                b", "
            })
            .chain(p.company.get())
        {
            if sn < sub.len() {
                sub[sn] = c;
                sn += 1;
            }
        }
        kit::centred(f, line, 204, cx.fonts.ui, DIM, &sub[..sn]);
        if p.favourite {
            kit::centred(f, line, 224, cx.fonts.label, tint::CONTACTS, b"FAVORITE");
        }
        let hit = |this: &mut Self, r: Rect, kind: u8| {
            if this.n_card < this.card_at.len() {
                this.card_at[this.n_card] = (r, kind);
                this.n_card += 1;
            }
        };
        let copied = self.copied.map(|c| c.0);
        // The action row. Copy and Map work (Map: the address on the
        // radar's map, map.rs); E-mail and To PC wait for the mail program
        // and the PC's side, and are drawn dim until then (a key that looks
        // live and does nothing is worse than one that says it is not
        // there yet).
        let y = 246;
        let has_number = p.phones.iter().any(|ph| !ph.1.is_empty());
        let has_address = !p.address[0].is_empty() || !p.address[1].is_empty();
        for (k, word) in [&b"E-mail"[..], b"Map", b"Copy", b"To PC"]
            .iter()
            .enumerate()
        {
            let r = Rect::new(MARGIN + k as u16 * 112, y, 104, 64);
            let live = (k == 2 && has_number) || (k == 1 && has_address);
            kit::key(
                f,
                cx,
                r,
                if live && copied == Some(5) {
                    kit::KeyState::On
                } else {
                    kit::KeyState::Rest
                },
            );
            let (word, col): (&[u8], _) = match (live, k == 2 && copied == Some(5)) {
                (true, true) => (b"Copied", TEXT),
                (true, false) => (word, TEXT),
                _ => (word, kit::alpha(DIM, 0x70)),
            };
            kit::centred(f, r, r.y + 40, cx.fonts.ui, col, word);
            if live {
                hit(self, r, if k == 1 { MAP_KEY } else { 5 });
            }
        }
        // The details, a line each (an address two): a list under the keys
        // the stylus drags and flings and the D-pad walks a line at a time
        // (R475, 2026-12-03: every screen by D-pad and stylus; they were
        // pages turned by a drag or the D-pad). A tap copies the line.
        // Lines are kept where they lie, below the window too, so the
        // D-pad steps onto one and the list brings it in.
        let view = Self::card_view();
        let content: i32 = self.details[..self.n_details]
            .iter()
            .map(|d| if d.more.is_empty() { 46 } else { 68 })
            .sum();
        self.card_scroll
            .fit(content.clamp(0, 60_000) as u16, view.h);
        let mut ry = i32::from(view.y) - self.card_scroll.offset();
        let outer = self.card_scroll.window(f, view);
        for k in 0..self.n_details {
            let d = self.details[k];
            let h: u16 = if d.more.is_empty() { 44 } else { 66 };
            let at = ry;
            ry += i32::from(h) + 2;
            if !(0..=1000).contains(&at) {
                continue;
            }
            let r = Rect::new(MARGIN, at as u16, WIDE, h);
            let kind = 10 + k as u8;
            hit(self, r, kind);
            if !self.card_scroll.shows(view, at, i32::from(h)) {
                continue;
            }
            kit::panel(f, cx, r);
            kit::fitted(
                f,
                r.x + 14,
                r.y + 28,
                cx.fonts.label,
                DIM,
                d.label.get(),
                92,
            );
            if copied == Some(kind) {
                kit::right(
                    f,
                    r.right() - 14,
                    r.y + 28,
                    cx.fonts.label,
                    tint::CONTACTS,
                    b"COPIED",
                );
            }
            kit::fitted(
                f,
                r.x + 110,
                r.y + 29,
                cx.fonts.ui,
                TEXT,
                d.value.get(),
                r.w - 190,
            );
            if !d.more.is_empty() {
                kit::fitted(
                    f,
                    r.x + 110,
                    r.y + 53,
                    cx.fonts.ui,
                    DIM,
                    d.more.get(),
                    r.w - 124,
                );
            }
        }
        self.card_scroll.close(f, cx, view, outer);
    }

    /// A card's lines' window (under its four keys, to the softkeys).
    const fn card_view() -> Rect {
        Rect::new(0, 322, W, 592 - 322)
    }

    fn card_moved(&self) -> Reply {
        if self.card_scroll.moving() {
            Reply::Animate
        } else {
            Reply::Redraw
        }
    }

    fn edit(&mut self, f: &mut Frame, cx: &Ctx, at: EditField) {
        self.n_form = 0;
        let mut y = kit::large_title(
            f,
            cx,
            36,
            if self.editing.is_some() {
                b"Edit contact"
            } else {
                b"New contact"
            },
            self.refused
                .unwrap_or(kit::tagline(b"Typed fields format themselves")),
            tint::CONTACTS,
        );
        let ini = Text::<48>::of(self.val(EditField::First));
        let disc = self.disc_for(ini.get());
        let id = self.editing;
        self.avatar(
            f,
            cx,
            id,
            disc,
            (EDIT_FACE.x, EDIT_FACE.y),
            40,
            cx.fonts.ui,
            ini.get(),
        );
        y += 6;
        let home = phone::plan(*b"US").unwrap_or(&phone::PLANS[0]);
        // The form is a list the stylus drags and flings (R474, the user
        // on the X51v 2026-12-03). A new focus (a tap, the D-pad, a field
        // filled) puts its row second (the one before it leads, for the
        // place), so it and what follows it sit above the keyboard; so
        // does an open list of the street's suggestions, which lie at
        // their own place over the rows.
        let (order, n) = self.fields();
        let row = Self::row_of(at);
        let i = order[..n].iter().position(|&o| o == row).unwrap_or(0);
        let view = Rect::new(0, y, W, 596 - y);
        let pinned = (i.saturating_sub(1) * 48) as i32;
        let suggesting = row == EditField::Street && self.places.iter().any(Option::is_some);
        self.form_scroll.fit((n * 48) as u16, view.h);
        if self.form_focus != Some(row) || suggesting {
            self.form_focus = Some(row);
            self.form_scroll.scroll.set(pinned);
        }
        let off = self.form_scroll.offset();
        let outer = self.form_scroll.window(f, view);
        for (k, &fld) in order[..n].iter().enumerate() {
            let ry = i32::from(view.y) - off + k as i32 * 48;
            if !self.form_scroll.shows(view, ry, 44) || ry < 0 {
                continue;
            }
            y = ry as u16;
            let r = Rect::new(MARGIN, y, WIDE, 44);
            let on = fld == row;
            kit::panel(f, cx, r);
            let typing = on && self.keyboard().is_some();
            if on && !typing {
                kit::focus_ring(f, r);
            }
            let x = r.x + 110;
            // where its words are typed: right of its label
            let field = Rect::new(r.x + 90, r.y, r.w - 92, r.h);
            match fld {
                EditField::Favourite => {
                    kit::text(f, r.x + 12, r.y + 28, cx.fonts.label, DIM, b"FAVORITE");
                    let (word, col): (&[u8], _) = if self.fav {
                        (b"Yes", tint::CONTACTS)
                    } else {
                        (b"No", DIM)
                    };
                    kit::text(f, x, r.y + 29, cx.fonts.ui, col, word);
                }
                EditField::Delete => {
                    let word: &[u8] = if self.confirm_delete {
                        b"Delete for good? Once more to delete"
                    } else {
                        b"Delete this contact"
                    };
                    kit::text(f, r.x + 12, r.y + 29, cx.fonts.ui, kit::LATE, word);
                }
                EditField::MoreFields => {
                    kit::text(
                        f,
                        r.x + 12,
                        r.y + 29,
                        cx.fonts.ui,
                        tint::CONTACTS,
                        b"+  More fields",
                    );
                    kit::right(
                        f,
                        r.right() - 14,
                        r.y + 28,
                        cx.fonts.label,
                        DIM,
                        b"TITLE, OFFICE, FAMILY",
                    );
                }
                EditField::AddPhone | EditField::AddEmail => {
                    // A key in the row's place: "+ Add phone".
                    kit::text(
                        f,
                        r.x + 12,
                        r.y + 29,
                        cx.fonts.ui,
                        tint::CONTACTS,
                        if fld == EditField::AddPhone {
                            b"+  Add a phone"
                        } else {
                            b"+  Add an e-mail"
                        },
                    );
                    kit::right(
                        f,
                        r.right() - 14,
                        r.y + 28,
                        cx.fonts.label,
                        DIM,
                        b"WITH ITS OWN LABEL",
                    );
                }
                EditField::Extra(k) => {
                    let Some(e) = self.extras.get(usize::from(k)).copied() else {
                        continue;
                    };
                    // The label (tapped: typed, or one from the strip) in
                    // the tint; the value as a phone's or an e-mail's.
                    let typing_label = at == EditField::Label(k);
                    let mut label = [0u8; 24];
                    let shown_label = e.label();
                    for (o, c) in label.iter_mut().zip(shown_label) {
                        *o = c.to_ascii_uppercase();
                    }
                    let label = &label[..shown_label.len().min(24)];
                    if typing_label {
                        // (92 px hold five large letters;
                        // 2026-12-26: its number stays in view)
                        let hint = b"Its label";
                        let own = Rect::new(r.x, r.y, LABEL_TYPED, r.h);
                        kit::typed(f, cx, own, &e.label[..e.label_n], hint, true);
                        let value = &e.value[..e.value_n];
                        let number = phone::format(value, home);
                        let value = if e.phone { number.get() } else { value };
                        let at = own.right() + 6;
                        kit::fitted(
                            f,
                            at,
                            r.y + 29,
                            cx.fonts.ui,
                            TEXT,
                            value,
                            r.right() - at - 12,
                        );
                        if self.n_form < self.form_at.len() {
                            self.form_at[self.n_form] = (r, fld);
                            self.n_form += 1;
                        }
                        continue;
                    }
                    kit::fitted(
                        f,
                        r.x + 12,
                        r.y + 28,
                        cx.fonts.label,
                        tint::CONTACTS,
                        label,
                        92,
                    );
                    let value = &e.value[..e.value_n];
                    let number = phone::format(value, home);
                    let value = if e.phone { number.get() } else { value };
                    let hint: &[u8] = if e.phone {
                        b"Number"
                    } else {
                        b"name@example.com"
                    };
                    if typing {
                        kit::typed(f, cx, field, value, hint, true);
                    } else if value.is_empty() {
                        kit::text(f, x, r.y + 29, cx.fonts.ui, kit::alpha(DIM, 0x90), hint);
                    } else {
                        kit::fitted(f, x, r.y + 29, cx.fonts.ui, TEXT, value, r.w - 124);
                    }
                }
                _ => {
                    let Some(slot) = fld.slot() else { continue };
                    let (label, hint, _) = FORM[slot];
                    // The days' hint the region's way round.
                    let hint: &[u8] = match fld {
                        EditField::Birthday | EditField::Anniversary if !cx.us => {
                            b"DD/MM/YYYY, the year if known"
                        }
                        _ => hint,
                    };
                    let typed = self.val(fld);
                    let number = phone::format(typed, home);
                    let value =
                        if matches!(fld, EditField::Mobile | EditField::Home | EditField::Work) {
                            number.get()
                        } else {
                            typed
                        };
                    kit::fitted(f, r.x + 12, r.y + 28, cx.fonts.label, DIM, label, 96);
                    let need = value.is_empty() && self.need_name && fld == EditField::First;
                    if typing {
                        let mut at = field;
                        if self.bad_day == Some(fld) {
                            at.w -= cx.fonts.label.width(b"NOT A DAY") + 14;
                        }
                        kit::typed(f, cx, at, value, if need { b"" } else { hint }, true);
                        if need {
                            let x = at.x + 22;
                            kit::text(f, x, r.y + 29, cx.fonts.ui, kit::LATE, b"A name first");
                        }
                    } else if need {
                        kit::text(f, x, r.y + 29, cx.fonts.ui, kit::LATE, b"A name first");
                    } else if value.is_empty() {
                        kit::text(f, x, r.y + 29, cx.fonts.ui, kit::alpha(DIM, 0x90), hint);
                    } else {
                        kit::fitted(f, x, r.y + 29, cx.fonts.ui, TEXT, value, r.w - 124);
                    }
                    if self.bad_day == Some(fld) {
                        kit::right(
                            f,
                            r.right() - 14,
                            r.y + 28,
                            cx.fonts.label,
                            kit::LATE,
                            b"NOT A DAY",
                        );
                    }
                }
            }
            if self.n_form < self.form_at.len() {
                self.form_at[self.n_form] = (r, fld);
                self.n_form += 1;
            }
            y += 48;
            if on && fld == EditField::Street && self.places.iter().any(Option::is_some) {
                // The suggestions sheet over the rest of the form.
                let n = self.places.iter().flatten().count() as u16;
                let sheet = Rect::new(MARGIN, y - 2, WIDE, 6 + n.min(3) * 46);
                kit::panel(f, cx, sheet);
                for (k, pl) in self.places.iter().flatten().take(3).enumerate() {
                    let ry = sheet.y + 4 + k as u16 * 46;
                    kit::text(f, sheet.x + 14, ry + 20, cx.fonts.ui, TEXT, pl.street.get());
                    kit::text(f, sheet.x + 14, ry + 40, cx.fonts.ui, DIM, pl.city.get());
                    if k == 0 && self.offline {
                        kit::right(f, sheet.right() - 12, ry + 20, cx.fonts.label, DIM, b"KEPT");
                    }
                    if k > 0 {
                        // tinted over the sheet's glass, never a hole to
                        // the wallpaper (R755)
                        f.push(rp_app::Cmd::Tint {
                            r: Rect::new(sheet.x + 12, ry, sheet.w - 24, 1),
                            color: kit::alpha(TEXT, 0x30),
                        });
                    }
                }
                break;
            }
        }
        self.form_scroll.close(f, cx, view, outer);
    }
}

impl Contacts {
    /// Straight to the settings page (Settings' YOUR APPS opened it:
    /// [`rp_app::INTENT_SETTINGS`]); Back leaves it for the list.
    pub fn show_settings(&mut self) {
        self.set_focus = None;
        self.go(View::Settings);
    }
}

/// Contacts as it first opens (the program's entry and the PC's model).
#[must_use]
pub fn opened(_today: i32) -> Contacts {
    Contacts::new()
}

/// [`opened`] made straight into the program's slot.
pub fn opened_in(slot: &mut core::mem::MaybeUninit<Contacts>, _today: i32) -> &mut Contacts {
    Contacts::new_in(slot)
}

impl Default for Contacts {
    fn default() -> Self {
        Self::new()
    }
}

impl Program for Contacts {
    /// Kept warm (R779 M5b): a plain opening carries on where it was;
    /// Settings' YOUR APPS goes straight to its settings page, as a fresh
    /// opening does.
    fn reopen(&mut self, intent: u8) -> bool {
        match intent {
            0 => true,
            rp_app::INTENT_SETTINGS => {
                self.show_settings();
                true
            }
            // (File Explorer's file: on the import page, a tap reads it in)
            rp_app::INTENT_FILE => {
                self.set_focus = None;
                self.ask_handed();
                true
            }
            _ => false,
        }
    }
    fn accent(&self) -> Option<rp_app::Argb> {
        Some(rp_app::kit::tint::CONTACTS)
    }

    fn title(&self) -> &'static str {
        "Contacts"
    }

    fn sound(&mut self) -> Option<u8> {
        self.sound.take()
    }

    fn log(&mut self, out: &mut [u8]) -> usize {
        use core::fmt::Write as _;
        let said = core::mem::replace(&mut self.said, Said::Nothing);
        let mut w = rp_app::Bytes::new(out);
        let _ = match said {
            Said::Nothing => return 0,
            Said::Kept(id, true) => write!(w, "changes kept to record {id}"),
            Said::Kept(id, false) => write!(w, "kept as new record {id}"),
            Said::NoName => write!(w, "not kept: no name (the form says so)"),
            Said::BadDay => write!(w, "not kept: a day that isn't one (the row says so)"),
            Said::Next => write!(w, "on to the number"),
            Said::NoStore | Said::Busy | Said::Refused(_) => write!(
                w,
                "not kept ({said:?}): {}",
                core::str::from_utf8(said.words()).unwrap_or("")
            ),
        };
        w.len()
    }

    fn softkeys(&self) -> (&'static str, &'static str) {
        match self.view {
            View::List if self.several.on() => self.several.softkeys(),
            View::List => ("Back", "New"),
            View::Card(_) => ("Back", "Edit"),
            View::Edit(_) => ("Back", "Save"),
            View::Photo(_) => ("Back", self.pick_soft()),
            View::Map(_) => ("Back", ""),
            View::Tools | View::Files | View::Merge | View::Settings | View::About => ("Back", ""),
        }
    }

    fn draw(&mut self, f: &mut Frame, cx: &Ctx) {
        self.paint(cx);
        self.refresh(cx);
        if !matches!(self.view, View::Photo(_)) {
            self.pick_release(cx);
        }
        if core::mem::take(&mut self.recount) {
            self.count_doubles(cx);
        }
        if !self.prefs_read {
            self.prefs_read = true;
            menu::load(cx, b"Contacts", &mut self.prefs);
            self.io.v4 = self.prefs[SET_V4] == 1;
        }
        self.prefs[SET_V4] = u8::from(self.io.v4);
        for name in core::mem::take(&mut self.preview) {
            let who = (0..self.n_people as u16)
                .filter_map(|i| self.person(cx, i))
                .find(|p| p.last.get() == *name);
            if let Some(id) = who.map(|p| p.id) {
                self.several.toggle(id);
            }
        }
        if self.preview_slim {
            self.prefs[SET_ROWS] = 1;
        }
        let slim = self.row_h() == ROW_SLIM;
        self.several.ready(cx, if slim { 24 } else { 40 });
        match self.view {
            View::List => {
                self.list(f, cx);
                self.focus.ring(f, self.targets());
            }
            View::Card(i) => {
                self.card(f, cx, i);
                self.focus.ring(f, self.targets());
            }
            View::Edit(at) => self.edit(f, cx, at),
            View::Photo(i) => {
                self.chooser(f, cx, i);
                self.focus.ring(f, self.targets());
            }
            View::Map(i) => {
                let Some(p) = self.person(cx, i) else {
                    return;
                };
                let mut nm = [0u8; 64];
                let nn = name(&p, &mut nm);
                if let Some(page) = self.map.as_mut() {
                    map::draw(
                        f,
                        cx,
                        page,
                        &nm[..nn],
                        p.address[0].get(),
                        p.address[1].get(),
                    );
                }
            }
            View::Tools => {
                self.tools_view(f, cx);
                self.focus.ring(f, self.targets());
            }
            View::Settings => {
                menu::settings_page(
                    f,
                    cx,
                    b"Contacts",
                    tint::CONTACTS,
                    &SETTINGS,
                    &self.prefs,
                    self.set_focus,
                    &mut self.set_rows,
                );
            }
            View::About => menu::about(
                f,
                cx,
                b"Contacts",
                tint::CONTACTS,
                &[
                    b"Contacts, version 2 (contacts-rule0.md)",
                    b"Address suggestions: Photon, OpenStreetMap contributors",
                    b"Maps: Natural Earth",
                    b"Streets: OpenFreeMap, OpenMapTiles, OpenStreetMap",
                ],
            ),
            View::Files => {
                self.files_view(f, cx);
                self.focus.ring(f, self.targets());
            }
            View::Merge => {
                self.merge_view(f, cx);
                self.focus.ring(f, self.targets());
            }
        }
        // The three-dot menu over the list and a card (R412).
        match self.view {
            View::List => self.menu.draw(f, cx, &LIST_ACTIONS, b"Contacts"),
            View::Card(_) => {
                self.menu.key(f, cx);
                self.menu.draw(f, cx, &CARD_ACTIONS, b"Contacts");
            }
            _ => {}
        }
    }

    fn quick(&self) -> bool {
        self.rows_scroll.moving()
            || self.card_scroll.moving()
            || self.form_scroll.moving()
            || self.pick.scroll.moving()
    }

    fn event(&mut self, e: Event, cx: &Ctx) -> Reply {
        let _by = did::by(&e);
        // The stylus takes over from the D-pad (the centre key's tap is
        // a lift only).
        if matches!(e, Event::PenDown { .. }) {
            self.focus.clear();
        }
        if matches!(self.view, View::List | View::Card(_)) && !self.searching {
            match self.menu.event(e) {
                menu::Answer::Not => {}
                menu::Answer::Nothing => return Reply::Nothing,
                menu::Answer::Redraw => return Reply::Redraw,
                menu::Answer::Picked(p) => return self.picked(p, cx),
            }
        }
        if matches!(self.view, View::Settings | View::About) {
            return self.settings_event(e, cx);
        }
        if let View::Map(i) = self.view
            && e != Event::Key(Key::App)
        {
            return self.map_event(e, i, cx);
        }
        // The D-pad (R203) on every screen. The list and a card: the
        // arrows walk what a stylus can tap (the search, the people; a
        // card's lines and its Copy key), the centre taps it; past the
        // list's last row or its first, the next page or the one before.
        // The editor: up and down move from row to row, the centre flips
        // the favourite switch and presses Delete. Windows Mobile's
        // Contacts moves a row at a time through one long list.
        if matches!(self.view, View::Tools | View::Files | View::Merge) {
            if let Event::Key(k @ (Key::Up | Key::Down | Key::Left | Key::Right)) = e {
                let mut focus = self.focus;
                let moved = focus.step(k, self.targets());
                self.focus = focus;
                // Past the files shown: the list moves a row (R414).
                if !moved && self.view == View::Files && matches!(k, Key::Up | Key::Down) {
                    let off = self.io.files.scroll.offset();
                    self.io.files.scroll.scroll.set(if k == Key::Down {
                        off + 50
                    } else {
                        off - 50
                    });
                    if self.io.files.scroll.offset() != off {
                        return Reply::Redraw;
                    }
                }
                return if moved { Reply::Redraw } else { Reply::Nothing };
            }
            if e == Event::Key(Key::Enter)
                && let Some((x, y)) = self.focus.point()
            {
                return self.io_event(Event::PenUp { x, y }, cx);
            }
            if e == Event::Key(Key::App) {
                self.go(View::List);
                return Reply::Redraw;
            }
            return self.io_event(e, cx);
        }
        if let Event::Key(k) = e
            && matches!(self.view, View::List | View::Card(_) | View::Photo(_))
            && !self.searching
        {
            if matches!(self.view, View::Photo(_)) && k != Key::Enter {
                if self.pick_arrow(k) {
                    return Reply::Redraw;
                }
                if matches!(k, Key::Up | Key::Down | Key::Left | Key::Right) {
                    return Reply::Nothing;
                }
            }
            if self.view == View::List
                && matches!(k, Key::Left | Key::Right)
                && self.letter_step(k == Key::Right)
            {
                return Reply::Redraw;
            }
            let mut focus = self.focus;
            // Up and down in the list walk its people before the foot
            // tabs (R469): the tabs are reached once the list is at its
            // end.
            let in_list = self.view == View::List
                && matches!(k, Key::Down | Key::Up)
                && self.focus.rect().is_none_or(|r| r.y < kit::FOOT.y);
            let moved = if in_list {
                focus.step(k, self.targets().filter(|r| r.y < kit::FOOT.y))
            } else {
                focus.step(k, self.targets())
            };
            self.focus = focus;
            // A card's line stepped onto outside its window: brought in.
            if moved
                && matches!(self.view, View::Card(_))
                && let Some(r) = self.focus.rect()
                && self.card_at[..self.n_card]
                    .iter()
                    .any(|t| t.0 == r && t.1 >= 10)
            {
                let d = self.card_scroll.reveal(r, Self::card_view());
                if d != 0 {
                    self.focus
                        .set(Rect::new(r.x, (i32::from(r.y) - d) as u16, r.w, r.h));
                }
            }
            if moved {
                return Reply::Redraw;
            }
            // Past the rows shown: the list moves a row (R414), and the
            // next arrow finds the row that came in.
            if self.view == View::List && matches!(k, Key::Down | Key::Up) {
                let off = self.rows_scroll.offset();
                let to = if k == Key::Down {
                    off + self.row_h()
                } else {
                    off - self.row_h()
                };
                self.rows_scroll.scroll.set(to);
                if self.rows_scroll.offset() != off {
                    // The focus to the row that came in, wherever the
                    // list's end left it (R469: the last step is shorter).
                    self.focus_edge = Some(k == Key::Down);
                    return Reply::Redraw;
                }
                // The list at its end: on to the tabs.
                if in_list {
                    let mut focus = self.focus;
                    if focus.step(k, self.targets()) {
                        self.focus = focus;
                        return Reply::Redraw;
                    }
                }
            }
            // A card's lines past the last line kept (or above the first):
            // the list moves a line's height.
            if matches!(self.view, View::Card(_)) && matches!(k, Key::Down | Key::Up) {
                let off = self.card_scroll.offset();
                self.card_scroll
                    .scroll
                    .set(if k == Key::Down { off + 46 } else { off - 46 });
                if self.card_scroll.offset() != off {
                    return Reply::Redraw;
                }
            }
            if k == Key::Enter
                && let Some((x, y)) = self.focus.point()
            {
                return self.event(Event::PenUp { x, y }, cx);
            }
        }
        if let (Event::Key(k @ (Key::Up | Key::Down | Key::Enter)), View::Edit(at)) = (e, self.view)
        {
            let (order, n) = self.fields();
            let row = Self::row_of(at);
            let i = order[..n].iter().position(|&o| o == row).unwrap_or(0);
            match k {
                Key::Enter => return self.press(at, cx),
                Key::Down if i + 1 < n => self.view = View::Edit(order[i + 1]),
                Key::Up if i > 0 => self.view = View::Edit(order[i - 1]),
                _ => return Reply::Nothing,
            }
            self.confirm_delete = false;
            return Reply::Redraw;
        }
        // An added number's label, and its value again (the stylus taps
        // either end of the row).
        match (e, self.view) {
            (Event::Key(Key::Left), View::Edit(EditField::Extra(k))) => {
                self.view = View::Edit(EditField::Label(k));
                return Reply::Redraw;
            }
            (Event::Key(Key::Right), View::Edit(EditField::Label(k))) => {
                self.view = View::Edit(EditField::Extra(k));
                return Reply::Redraw;
            }
            _ => {}
        }
        // The Contacts button, pressed in Contacts: back to the list.
        if e == Event::Key(Key::App) {
            self.searching = false;
            self.go(View::List);
            return Reply::Redraw;
        }
        match (e, self.view) {
            // The softkey Done keeps the person (as the keyboard's does).
            (Event::Key(Key::SoftRight), View::Edit(_)) => {
                if self.keep(cx) {
                    self.go(View::List);
                }
                Reply::Redraw
            }
            (Event::Key(Key::SoftRight), View::Card(i)) => {
                self.open_edit(i, cx);
                Reply::Redraw
            }
            // The card's lines follow the stylus (R475).
            (Event::PenDown { .. } | Event::PenMove { .. }, View::Card(_)) => {
                match self.card_scroll.event(e, Self::card_view(), cx.ms) {
                    rp_app::scroll::Answer::Moved => self.card_moved(),
                    _ => Reply::Nothing,
                }
            }
            // A card's line, or its Copy key: onto the clipboard as it is
            // shown, with a mark for a second.
            (Event::PenUp { x, y }, View::Card(i)) => {
                let (x, y) = match self.card_scroll.event(e, Self::card_view(), cx.ms) {
                    rp_app::scroll::Answer::Moved => return self.card_moved(),
                    rp_app::scroll::Answer::Tap(x, y) => (x, y),
                    _ => (x, y),
                };
                // A line only inside the window (kept below it for the
                // D-pad).
                let hit = self.card_at[..self.n_card]
                    .iter()
                    .find(|(r, k)| {
                        r.contains_point(x, y)
                            && (*k < 10 || Self::card_view().contains_point(x, y))
                    })
                    .map(|t| t.1);
                if hit == Some(PICTURE) {
                    self.open_photo(i);
                    return Reply::Redraw;
                }
                if hit == Some(MAP_KEY) {
                    self.open_map(i, cx);
                    return Reply::Redraw;
                }
                if let Some(kind) = hit
                    && let Some(p) = self.person(cx, i)
                {
                    *cx.clip.borrow_mut() = Text::of(self.card_text(&p, kind).get());
                    self.copied = Some((kind, 32));
                    did::did(did::b(8));
                    did::did(did::w(5));
                    return Reply::Animate;
                }
                Reply::Nothing
            }
            (Event::Tick, View::Card(_))
                if self.card_scroll.event(e, Self::card_view(), cx.ms)
                    == rp_app::scroll::Answer::Moved =>
            {
                self.card_moved()
            }
            (Event::Tick, View::Card(_)) => match self.copied {
                Some((kind, left)) if left > 1 => {
                    self.copied = Some((kind, left - 1));
                    Reply::Animate
                }
                Some(_) => {
                    self.copied = None;
                    Reply::Redraw
                }
                None => Reply::Nothing,
            },
            // Choosing: Cancel, or those chosen deleted (it asks once more).
            (Event::Key(Key::SoftLeft), View::List) if self.several.on() => {
                self.several.end();
                Reply::Redraw
            }
            (Event::Key(Key::SoftRight), View::List) if self.several.on() => {
                if self.several.delete() {
                    self.delete_several(cx);
                }
                Reply::Redraw
            }
            (Event::Key(Key::SoftLeft), View::List)
                if self.searching || self.query_n > 0 || self.jump.is_some() =>
            {
                self.searching = false;
                self.query_n = 0;
                self.jump = None;
                self.first_page();
                Reply::Redraw
            }
            (Event::Key(Key::SoftLeft), View::List) => Reply::Close,
            (Event::PenDown { x, y } | Event::PenMove { x, y }, View::List)
                if STRIP.contains_point(x, y) =>
            {
                let k = ((y.saturating_sub(STRIP.y)) / STRIP_STEP).min(25) as u8;
                let c = b'A' + k;
                self.bubble = Some(c);
                self.jump = Some(c);
                self.down_y = None;
                self.first_page();
                Reply::Redraw
            }
            // The list follows the stylus and flies on (R414).
            (Event::PenDown { .. } | Event::PenMove { .. } | Event::Tick, View::List)
                if !self.searching =>
            {
                let a = self.rows_scroll.event(e, LIST_VIEW, cx.ms);
                if a == rp_app::scroll::Answer::Moved {
                    self.hold = None;
                    return self.list_moved();
                }
                self.held(e, cx.ms)
            }
            (Event::PenUp { x, y }, View::List) => {
                if self.bubble.take().is_some() {
                    return Reply::Redraw;
                }
                self.hold = None;
                // The lift that ends a hold leaves its key up; the next tap
                // answers it, on the key or anywhere else.
                if let Some((i, key)) = self.ask {
                    let _ = self.rows_scroll.event(e, LIST_VIEW, cx.ms);
                    if core::mem::take(&mut self.ask_held) {
                        return Reply::Nothing;
                    }
                    self.ask = None;
                    if key.contains_point(x, y)
                        && let Some(p) = self.person(cx, i)
                    {
                        self.several.start(Some(p.id));
                    }
                    return Reply::Redraw;
                }
                let (x, y) = match self.rows_scroll.event(e, LIST_VIEW, cx.ms) {
                    rp_app::scroll::Answer::Moved => return self.list_moved(),
                    rp_app::scroll::Answer::Tap(x, y) => (x, y),
                    _ => (x, y),
                };
                if SEARCH.contains_point(x, y) {
                    self.searching = true;
                    return Reply::Redraw;
                }
                if let Some(t) =
                    (0..TABS.len()).find(|&t| kit::foot_tab(TABS.len(), t).contains_point(x, y))
                {
                    self.only_favourites = t == 1;
                    self.searching = false;
                    self.first_page();
                    return Reply::Redraw;
                }
                if menu::MORE.contains_point(x, y) {
                    self.searching = false;
                    self.menu.open();
                    return Reply::Redraw;
                }
                match self.rows_at[..self.n_rows]
                    .iter()
                    .find(|(r, _)| r.contains_point(x, y))
                {
                    Some(&(_, i)) => {
                        let p = self.person(cx, i);
                        if let (true, Some(p)) = (self.several.on(), p) {
                            self.several.toggle(p.id);
                        } else {
                            self.go(View::Card(i));
                        }
                        Reply::Redraw
                    }
                    None => Reply::Nothing,
                }
            }
            (Event::Char(c), View::List) if self.searching => {
                words::put(&mut self.query, &mut self.query_n, c);
                self.first_page();
                Reply::Redraw
            }
            (Event::Delete, View::List) if self.searching => {
                words::rub(&self.query, &mut self.query_n);
                self.first_page();
                Reply::Redraw
            }
            (Event::Done, View::List) if self.searching => {
                self.searching = false;
                Reply::Redraw
            }
            // The chooser (chooser.rs): the grid follows the stylus, a cell
            // tries its picture, USE PICTURE keeps it, REMOVE takes the kept.
            (Event::PenDown { .. } | Event::PenMove { .. } | Event::Tick, View::Photo(_)) => {
                match self.pick.scroll.event(e, chooser::GRID, cx.ms) {
                    rp_app::scroll::Answer::Moved => self.pick_moved(),
                    _ => Reply::Nothing,
                }
            }
            (Event::PenUp { x, y }, View::Photo(i)) => {
                match self.pick.scroll.event(e, chooser::GRID, cx.ms) {
                    rp_app::scroll::Answer::Moved => return self.pick_moved(),
                    rp_app::scroll::Answer::Nothing => return Reply::Nothing,
                    _ => {}
                }
                if !self.pick_press(cx, i, x, y) {
                    return Reply::Nothing;
                }
                Reply::Redraw
            }
            (Event::Key(Key::SoftRight), View::Photo(i)) => {
                self.pick_soft_use(cx, i);
                Reply::Redraw
            }
            (Event::Key(Key::SoftLeft), View::Photo(i)) => {
                self.go(View::Card(i));
                Reply::Redraw
            }
            (Event::Key(Key::SoftLeft), _) => {
                self.go(View::List);
                Reply::Redraw
            }
            (Event::Key(Key::SoftRight), View::List) => {
                self.open_new();
                Reply::Redraw
            }
            (Event::Char(_) | Event::Delete, View::Edit(at)) => {
                if !at.typed() {
                    return Reply::Nothing;
                }
                match e {
                    Event::Char(c) => {
                        self.push_char(at, c);
                        if matches!(at, EditField::Mobile | EditField::Home | EditField::Work) {
                            did::did(did::b(12));
                        }
                        self.need_name = false;
                    }
                    Event::Delete => self.pop_char(at),
                    _ => {}
                }
                if self.bad_day == Some(at) {
                    self.bad_day = None;
                }
                if at == EditField::First {
                    self.names_like(cx);
                }
                if at == EditField::Street && self.val(at).len() < 3 {
                    self.places = [None; 5];
                }
                Reply::Redraw
            }
            // The form follows the stylus and flies on (R474).
            (Event::PenDown { .. } | Event::PenMove { .. } | Event::Tick, View::Edit(_)) => {
                match self.form_scroll.event(e, Self::form_view(), cx.ms) {
                    rp_app::scroll::Answer::Moved => self.form_moved(),
                    _ => Reply::Nothing,
                }
            }
            // A kept person's avatar in the editor: what is typed is
            // kept, then the chooser.
            (Event::PenUp { x, y }, View::Edit(_))
                if EDIT_FACE.contains_point(x, y)
                    && self.editing.is_some()
                    && !self.form_scroll.scroll.held() =>
            {
                let id = self.editing;
                if self.keep(cx) {
                    self.refresh(cx);
                    match id.and_then(|id| self.place_of(id)) {
                        Some(i) => self.open_photo(i),
                        None => self.go(View::List),
                    }
                }
                Reply::Redraw
            }
            (Event::PenUp { x, y }, View::Edit(at)) => {
                let (x, y) = match self.form_scroll.event(e, Self::form_view(), cx.ms) {
                    rp_app::scroll::Answer::Moved => return self.form_moved(),
                    rp_app::scroll::Answer::Tap(x, y) => (x, y),
                    _ => (x, y),
                };
                // The street's suggestions lie over the rows under it.
                if at == EditField::Street
                    && let Some(k) = (0..3u16).find(|&k| {
                        suggestion_row(k).contains_point(x, y)
                            && self.places.get(usize::from(k)).is_some_and(Option::is_some)
                    })
                {
                    self.take_place(usize::from(k));
                    return Reply::Redraw;
                }
                // A row: typed from now, or (a switch, a key, Delete)
                // pressed; an extra's label, tapped, is typed (or one from
                // the strip over the keyboard).
                match self.form_at[..self.n_form]
                    .iter()
                    .find(|(r, _)| r.contains_point(x, y))
                    .copied()
                {
                    Some((r, EditField::Extra(k)))
                        if x < r.x
                            + if at == EditField::Label(k) {
                                LABEL_TYPED
                            } else {
                                100
                            } =>
                    {
                        self.view = View::Edit(EditField::Label(k));
                        self.confirm_delete = false;
                        Reply::Redraw
                    }
                    Some((_, fld)) if fld == at || !fld.typed() => {
                        self.view = View::Edit(fld);
                        self.press(fld, cx)
                    }
                    Some((_, fld)) => {
                        self.view = View::Edit(fld);
                        self.confirm_delete = false;
                        Reply::Redraw
                    }
                    None => Reply::Nothing,
                }
            }
            (Event::Suggestion(k), View::Edit(EditField::Street)) => {
                self.take_place(usize::from(k));
                Reply::Redraw
            }
            (Event::Suggestion(k), View::Edit(EditField::Label(j))) => {
                if let Some(e) = self.extras.get(usize::from(j)).copied() {
                    let labels = if e.phone {
                        form::PHONE_LABELS
                    } else {
                        form::EMAIL_LABELS
                    };
                    self.put(EditField::Label(j), labels[usize::from(k).min(2)]);
                    self.view = View::Edit(EditField::Extra(j));
                }
                Reply::Redraw
            }
            // The label typed: on to its value.
            (Event::Done, View::Edit(EditField::Label(j))) => {
                self.view = View::Edit(EditField::Extra(j));
                self.said = Said::Next;
                Reply::Redraw
            }
            (Event::Suggestion(k), View::Edit(EditField::First)) => {
                let name = self.names[usize::from(k).min(2)];
                if !name.is_empty() {
                    self.put(EditField::First, name.get());
                    self.names = [Text::EMPTY; 3];
                }
                Reply::Redraw
            }
            // The keyboard's Done is done: the person is kept, as the
            // softkey's Done keeps them (it moved to the next field, and on
            // the last one did nothing: the user on the X51v, 2026-11-15).
            // The rows are chosen by a tap or the D-pad.
            (Event::Done, View::Edit(_)) => {
                if self.keep(cx) {
                    self.go(View::List);
                }
                Reply::Redraw
            }
            _ => Reply::Nothing,
        }
    }

    fn keyboard(&self) -> Option<Field> {
        use EditField as E;
        if self.view == View::List && self.searching {
            return Some(Field::Line);
        }
        match self.view {
            View::Edit(
                E::First
                | E::Last
                | E::Company
                | E::Job
                | E::City
                | E::Region
                | E::Country
                | E::Prefix
                | E::Middle
                | E::Suffix
                | E::Nickname
                | E::Department
                | E::Office
                | E::Spouse
                | E::Children
                | E::Assistant
                | E::Manager
                | E::Categories
                | E::WorkCity
                | E::WorkRegion
                | E::WorkCountry
                | E::OtherCity
                | E::OtherRegion
                | E::OtherCountry
                | E::Label(_),
            ) => Some(Field::Name),
            View::Edit(E::Note) => Some(Field::Sentence),
            View::Edit(E::Im) => Some(Field::Email),
            View::Edit(E::Mobile | E::Home | E::Work) => Some(Field::Phone),
            View::Edit(E::Extra(k)) => Some(
                if self.extras.get(usize::from(k)).is_some_and(|e| e.phone) {
                    Field::Phone
                } else {
                    Field::Email
                },
            ),
            View::Edit(E::Email) => Some(Field::Email),
            View::Edit(
                E::Street
                | E::Postal
                | E::WorkStreet
                | E::WorkPostal
                | E::OtherStreet
                | E::OtherPostal,
            ) => Some(Field::Address),
            View::Edit(E::Birthday | E::Anniversary) => Some(Field::Number),
            View::Edit(E::Website) => Some(Field::Link),
            _ => None,
        }
    }

    fn keyboard_next(&self) -> bool {
        // A phone's own label: DONE moves on to its number (R410).
        matches!(self.view, View::Edit(EditField::Label(_)))
    }

    fn suggestions(&self) -> [&[u8]; 3] {
        match self.view {
            View::Edit(EditField::First) => [
                self.names[0].get(),
                self.names[1].get(),
                self.names[2].get(),
            ],
            View::Edit(EditField::Street) => {
                let st = |k: usize| self.places[k].as_ref().map_or(&b""[..], |p| p.street.get());
                [st(0), st(1), st(2)]
            }
            View::Edit(EditField::Label(k)) => {
                if self.extras.get(usize::from(k)).is_some_and(|e| e.phone) {
                    form::PHONE_LABELS
                } else {
                    form::EMAIL_LABELS
                }
            }
            _ => [&[], &[], &[]],
        }
    }

    /// The street typed, once it has three characters and differs from
    /// the last one asked: Photon is asked over whatever connection there
    /// is; the answer's round trip paces the asking.
    fn map_ask(&self) -> Option<rp_app::MapAsk> {
        match self.view {
            View::Map(_) => self.map.as_ref().and_then(map::MapPage::ask),
            _ => None,
        }
    }

    fn map_answer(&mut self, ask: rp_app::MapAsk, map: Option<Pic>, _cx: &Ctx) -> Reply {
        let Some(page) = self.map.as_mut().filter(|p| p.ask() == Some(ask)) else {
            return Reply::Nothing;
        };
        if map.is_some() {
            did::did(did::b(16));
        }
        page.answered(map);
        Reply::Redraw
    }

    fn net_ask(&mut self) -> Option<rp_app::NetAsk> {
        // The map page's address, asked once when its place isn't kept.
        if let (View::Map(_), Some(page)) = (self.view, self.map.as_mut())
            && matches!(page.status, map::Status::Finding | map::Status::Offline)
            && !page.asked
        {
            page.asked = true;
            self.asked_for = Want::Geo;
            let line = self.map_line;
            let asked = if page.wider == 0 {
                line.get()
            } else {
                map::wider(line.get(), page.wider).unwrap_or(line.get())
            };
            return Some(rp_app::NetAsk {
                what: b"ADDR",
                arg: Text::of(asked),
            });
        }
        if let Some(a) = self.io_net_ask() {
            return Some(a);
        }
        // The chooser's questions: the PC's pictures, then each thumbnail.
        if let View::Photo(_) = self.view {
            return self.pick_net_ask();
        }
        if self.view != View::Edit(EditField::Street) || self.val(EditField::Street).len() < 3 {
            return None;
        }
        let typed = Text::<48>::of(self.val(EditField::Street));
        let typed = typed.get();
        if self.asked.get() == typed {
            return None;
        }
        self.asked = Text::of(typed);
        self.asked_for = Want::Addr;
        Some(rp_app::NetAsk {
            what: b"ADDR",
            arg: Text::of(typed),
        })
    }

    fn net_answer(&mut self, ok: bool, body: &[u8], cx: &Ctx) -> Reply {
        if let Some(page) = self.map.as_mut().filter(|p| p.area_asked) {
            page.area_asked = false;
            let area = map::Area::of(if ok { body } else { b"" });
            if page.zoom < map::AREA_FROM || page.area == area {
                return Reply::Nothing;
            }
            page.area = area;
            return Reply::Redraw;
        }
        if self.io.asking() {
            return self.io_answer(ok, body, cx);
        }
        match core::mem::replace(&mut self.asked_for, Want::Nothing) {
            Want::Geo => return self.geo_found(ok, body, cx),
            Want::List(from) => {
                self.pick_list_answer(ok, body, from);
                return Reply::Redraw;
            }
            Want::Photo(n) => {
                self.pick_photo_answer(ok, body, n, cx);
                return Reply::Redraw;
            }
            Want::Addr | Want::Nothing => {}
        }
        if ok {
            self.set_places_from(body);
            if self.places[0].is_none() {
                self.places_kept(cx);
            }
        } else {
            self.places_kept(cx);
        }
        Reply::Redraw
    }

    fn card_ask(&mut self) -> Option<rp_app::NetAsk> {
        if let (View::Map(_), Some(page)) = (self.view, self.map.as_mut())
            && let Some(arg) = page.area_ask()
        {
            return Some(rp_app::NetAsk {
                what: b"CARDAREA",
                arg,
            });
        }
        self.io_card_ask()
    }

    fn net_body(&mut self, at: usize, out: &mut [u8], cx: &Ctx) -> usize {
        self.io_body(at, out, cx)
    }
}

/// The list's actions in its three-dot menu (R412), before Settings and
/// About.
const LIST_ACTIONS: [menu::Action; 4] = [
    menu::Action::new(b"Import contacts", b".vcf from the card or your PC"),
    menu::Action::new(b"Export everyone", b"to the card or your PC"),
    menu::Action::new(b"Find doubles", b"the same number or e-mail"),
    menu::Action::new(several::WORDS, b"to delete them together"),
];
/// A card's.
const CARD_ACTIONS: [menu::Action; 2] = [
    menu::Action::new(b"Edit", b"this person's details"),
    menu::Action::new(b"Copy", b"a new contact from this one"),
];

impl Contacts {
    /// A pick in the three-dot menu.
    fn picked(&mut self, p: menu::Pick, cx: &Ctx) -> Reply {
        use menu::Pick;
        match (p, self.view) {
            (Pick::Action(3), View::List) => self.several.start(None),
            (Pick::Action(0), View::List) => self.ask_import(),
            (Pick::Action(1), View::List) => self.open_tools(cx),
            (Pick::Action(2), View::List) => {
                self.count_doubles(cx);
                if self.io.n_pairs > 0 {
                    self.go(View::Merge);
                } else {
                    self.open_tools(cx);
                }
            }
            (Pick::Action(0), View::Card(i)) => self.open_edit(i, cx),
            (Pick::Action(1), View::Card(i)) => self.open_copy(i, cx),
            (Pick::Settings, _) => {
                self.set_focus = None;
                self.go(View::Settings);
            }
            (Pick::About, _) => self.go(View::About),
            _ => {}
        }
        Reply::Redraw
    }

    /// The Settings and About pages' events: a row's tap steps it (kept at
    /// once), Back to the list.
    fn settings_event(&mut self, e: Event, cx: &Ctx) -> Reply {
        let n = SETTINGS.len();
        let tap = match e {
            Event::Key(Key::SoftLeft | Key::App) => {
                self.go(View::List);
                return Reply::Redraw;
            }
            Event::PenUp { x, y } if self.view == View::Settings => Some((x, y)),
            Event::Key(Key::Enter) => self
                .set_focus
                .map(|k| (self.set_rows[k].x + 4, self.set_rows[k].y + 4)),
            Event::Key(Key::Down) if self.view == View::Settings => {
                self.set_focus = Some(self.set_focus.map_or(0, |k| (k + 1).min(n - 1)));
                return Reply::Redraw;
            }
            Event::Key(Key::Up) if self.view == View::Settings => {
                self.set_focus = Some(self.set_focus.map_or(0, |k| k.saturating_sub(1)));
                return Reply::Redraw;
            }
            _ => None,
        };
        let Some((x, y)) = tap else {
            return Reply::Nothing;
        };
        let Some(k) = menu::settings_tap(&SETTINGS, &mut self.prefs, &self.set_rows, x, y) else {
            return Reply::Nothing;
        };
        self.io.v4 = self.prefs[SET_V4] == 1;
        if SETTINGS[k].tone {
            self.sound = Some(self.prefs[k]);
        }
        let _ = menu::save(cx, b"Contacts", &self.prefs);
        Reply::Redraw
    }

    /// Everything on the screen a stylus can tap, for the D-pad: the
    /// list's search and people, a card's lines and its Copy key.
    fn targets(&self) -> impl Iterator<Item = Rect> + '_ {
        let list = self.view == View::List;
        let card = matches!(self.view, View::Card(_));
        let choosing = matches!(self.view, View::Photo(_));
        core::iter::once(SEARCH)
            .filter(move |_| list)
            .chain(core::iter::once(menu::MORE).filter(move |_| list || card))
            .chain(
                (0..TABS.len())
                    .map(|t| kit::foot_tab(TABS.len(), t))
                    .filter(move |_| list),
            )
            .chain(
                self.rows_at[..self.n_rows]
                    .iter()
                    .filter(move |_| list)
                    .map(|t| t.0),
            )
            .chain(
                self.card_at[..self.n_card]
                    .iter()
                    .filter(move |_| card)
                    .map(|t| t.0),
            )
            .chain(
                self.pick.keys[..self.pick.n_keys]
                    .iter()
                    .filter(move |_| choosing)
                    .map(|t| t.0),
            )
            .chain(self.io.targets(self.view))
    }

    /// A press on the editor's row `at` (a tap on it once chosen, or the
    /// centre key): the favourite switch flips, Delete asks and then
    /// deletes; a typed field only takes the typing.
    fn press(&mut self, at: EditField, cx: &Ctx) -> Reply {
        match at {
            EditField::Favourite => self.fav = !self.fav,
            EditField::Delete if self.confirm_delete => {
                if self.delete(cx) {
                    self.go(View::List);
                }
            }
            EditField::Delete => self.confirm_delete = true,
            EditField::MoreFields => self.all_fields = true,
            // A new row under its kind, typed at once.
            EditField::AddPhone | EditField::AddEmail if self.n_extras < EXTRAS => {
                self.extras[self.n_extras] = Extra::of(at == EditField::AddPhone, b"", b"");
                self.view = View::Edit(EditField::Extra(self.n_extras as u8));
                self.n_extras += 1;
            }
            // (a field: the keyboard's)
            _ => return Reply::Nothing,
        }
        Reply::Redraw
    }
}

#[cfg(test)]
mod tests;
