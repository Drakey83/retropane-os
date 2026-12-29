//! The system's settings on the card (`rp_app::system::System`: the
//! desktop, motion, light, wallpaper, glass, dim at night; O3-4 "the
//! choice kept on the card with the settings").
//!
//! Iterate, don't imitate (rule 0): Windows Mobile kept such settings in
//! the registry hive, flushed whole to flash now and then, so a reset
//! between a change and the flush lost it, and a torn flush could lose the
//! hive; Android rewrites a settings XML file through a temporary file and
//! a rename (two directory writes a change). Ours is one file of two
//! sectors found once at start-up, each save one sector written in place
//! (a few milliseconds, no directory or FAT write) into the older of the
//! two, with a sequence number and a CRC: a torn or failed write leaves
//! the other sector, the last good settings, to be read; the
//! organiser's store (pim-store.md) proved the same in-place writes.
//! Generic over the card so the host tests run on a card image.

use crate::ontime;
use rp_app::desktop::KEEP;
use rp_app::system::{AppBackground, System};
use rp_fat::{AnyVolume, Error};
use rp_hal_api::BlockDevice;

/// The file (its folder made when missing).
pub const PATH: &str = "RPSYS/SYSTEM.RPS";
const SECTOR: usize = 512;
const MAGIC: &[u8; 4] = b"RPSY";
/// Where the apps' background is kept in a sector (eight bytes, past the
/// desktop's 18 + [`KEEP`]).
const BACKDROP: usize = SECTOR - 12;
/// Where the light look's level is kept (four bytes, R235: a record from
/// before it has zeros there, so 100 stands).
const LEVEL: usize = BACKDROP - 4;
/// Where the glass's shade and streaks are kept (four bytes, R560: a
/// record from before them has zeros there, so 50 and 50 stand).
const GLASS: usize = LEVEL - 4;
/// The picture's contrast and Original ([`rp_app::system::picture_record`]).
const PICTURE: usize = GLASS - 4;
/// Today's cards ([`rp_app::system::TodayCards::record`], R665: a record
/// from before them has zeros there, so the default stands).
const TODAY: usize = PICTURE - 4;
/// Which sounds the OS makes ([`rp_app::system::Sounds::record`], R781: a
/// record from before them has zeros there, so the default stands).
const SOUNDS: usize = TODAY - 4;
/// When the screen goes to standby ([`rp_app::system::Power::record`],
/// R783: a record from before it has zeros there, so the default stands).
const POWER: usize = SOUNDS - 4;
/// The program each program button opens ([`rp_app::system::Buttons::record`],
/// R783: a record from before it has zeros there, so the default stands).
const BUTTONS: usize = POWER - 4;
/// How moving lists move (R524: 1 slid by the display; a record from
/// before the switch has a zero there, so they move as before).
const LISTS: usize = BUTTONS - 4;
/// The ring's cards in the user's order ([`rp_app::system::RingOrder::record`],
/// R1146: a record from before it has zeros there, so the default stands).
const RING: usize = LISTS - 4;
/// How long the device has been on ([`crate::ontime`]), counted from the
/// sector's end like the rest, so the desktop's length can't move it;
/// checked on its own, so a record from before it is none.
const ON: usize = RING - ontime::LEN;
const _: () = assert!(18 + KEEP <= ON);

/// Where the file lies and which sector was written last.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Kept {
    /// The file's first sector on the card.
    pub lba: u32,
    /// The newer sector's sequence number and which sector it is.
    seq: u32,
    newer: u8,
    /// How long the device has been on, as read; written with each save.
    pub on: [u8; ontime::LEN],
}

/// The desktop's own arrangement as kept (`rp_app::desktop::Home::keep`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Desk {
    /// Its bytes.
    pub b: [u8; KEEP],
    /// How many.
    pub n: u16,
}

impl Desk {
    /// Nothing kept.
    pub const NONE: Self = Self { b: [0; KEEP], n: 0 };

    /// The bytes kept.
    #[must_use]
    pub fn get(&self) -> &[u8] {
        &self.b[..usize::from(self.n).min(KEEP)]
    }
}

/// What [`open`] finds: where the record lies, and the settings and the
/// desktop's arrangement kept there (`None`: none whole).
pub type Opened = (Kept, Option<(System, Desk)>);

#[optimize(size)]
fn sector_of(s: &System, desk: &Desk, seq: u32, on: &[u8; ontime::LEN]) -> [u8; SECTOR] {
    let mut b = [0u8; SECTOR];
    b[..4].copy_from_slice(MAGIC);
    b[4..8].copy_from_slice(&seq.to_le_bytes());
    b[8..16].copy_from_slice(&s.encode());
    let d = desk.get();
    b[16..18].copy_from_slice(&(d.len() as u16).to_le_bytes());
    b[18..18 + d.len()].copy_from_slice(d);
    b[ON..ON + ontime::LEN].copy_from_slice(on);
    // The apps' background, in the sector's last bytes before its check
    // (a record from before the setting has zeros there: the default).
    b[BACKDROP..SECTOR - 4].copy_from_slice(&s.backdrop.encode());
    b[LEVEL..BACKDROP].copy_from_slice(&rp_app::system::light_level_record(
        s.light_level,
        s.light_other,
    ));
    b[GLASS..LEVEL].copy_from_slice(&rp_app::system::glass_record(s.tints, s.streaks));
    b[PICTURE..GLASS].copy_from_slice(&rp_app::system::picture_record(s.contrast, s.original));
    b[TODAY..PICTURE].copy_from_slice(&s.today.record());
    b[SOUNDS..TODAY].copy_from_slice(&s.sounds.record());
    b[POWER..SOUNDS].copy_from_slice(&s.power.record());
    b[BUTTONS..POWER].copy_from_slice(&s.buttons.record());
    b[LISTS] = u8::from(s.slide_lists);
    b[RING..LISTS].copy_from_slice(&s.ring.record());
    // What Start leaves out, in the lists' spare bytes (zeros before it
    // was kept: nothing left out).
    b[LISTS + 1..LISTS + 3]
        .copy_from_slice(&rp_app::system::start_kept(s.start_hidden).to_le_bytes());
    // The keyboard's size and its other alphabets, in the last of them
    // (zero: Small, none).
    b[LISTS + 3] = s.keys as u8 | s.alphabets << 2;
    let crc = rp_pim::store::crc32(&b[..SECTOR - 4]);
    b[SECTOR - 4..].copy_from_slice(&crc.to_le_bytes());
    b
}

/// What a whole sector holds: its sequence number, the settings record,
/// the desktop, and the apps' background with the light look's level and
/// the glass's shade and streaks.
type Sector<'a> = (
    u32,
    &'a [u8],
    Desk,
    (AppBackground, (u8, (u8, bool)), ([u8; 2], u8), (u8, bool)),
    (
        rp_app::system::TodayCards,
        rp_app::system::Sounds,
        rp_app::system::Power,
        rp_app::system::Buttons,
        bool,
        u16,
        (rp_app::system::KeySize, u8),
        rp_app::system::RingOrder,
    ),
);

/// A sector's sequence number, record and desktop bytes, if it is whole.
#[optimize(size)]
fn read_sector(b: &[u8; SECTOR]) -> Option<Sector<'_>> {
    let crc = u32::from_le_bytes(b[SECTOR - 4..].try_into().ok()?);
    if &b[..4] != MAGIC || rp_pim::store::crc32(&b[..SECTOR - 4]) != crc {
        return None;
    }
    let n = usize::from(u16::from_le_bytes([b[16], b[17]])).min(KEEP);
    let mut desk = Desk::NONE;
    desk.b[..n].copy_from_slice(&b[18..18 + n]);
    desk.n = n as u16;
    Some((
        u32::from_le_bytes(b[4..8].try_into().ok()?),
        &b[8..16],
        desk,
        (
            AppBackground::decode(&b[BACKDROP..SECTOR - 4]).unwrap_or(AppBackground::DEFAULT),
            rp_app::system::light_level_of(&b[LEVEL..BACKDROP]).unwrap_or((100, (0, false))),
            rp_app::system::glass_of(&b[GLASS..LEVEL]).unwrap_or(([50, 50], 50)),
            rp_app::system::picture_of(&b[PICTURE..GLASS])
                .unwrap_or((rp_app::system::CONTRAST_DEFAULT, false)),
        ),
        (
            rp_app::system::TodayCards::of(&b[TODAY..PICTURE])
                .unwrap_or(rp_app::system::TodayCards::DEFAULT),
            rp_app::system::Sounds::of(&b[SOUNDS..TODAY])
                .unwrap_or(rp_app::system::Sounds::DEFAULT),
            rp_app::system::Power::of(&b[POWER..SOUNDS]).unwrap_or(rp_app::system::Power::DEFAULT),
            rp_app::system::Buttons::of(&b[BUTTONS..POWER])
                .unwrap_or(rp_app::system::Buttons::DEFAULT),
            b[LISTS] == 1,
            rp_app::system::start_from_kept(u16::from_le_bytes([b[LISTS + 1], b[LISTS + 2]])),
            (
                rp_app::system::KeySize::of(b[LISTS + 3] & 3),
                b[LISTS + 3] >> 2 & 3,
            ),
            rp_app::system::RingOrder::of(&b[RING..LISTS])
                .unwrap_or(rp_app::system::RingOrder::DEFAULT),
        ),
    ))
}

/// The file on the card's volume at `start`, found or made (`scratch`:
/// rp-fat's, 4 KiB), and the settings and desktop arrangement it keeps
/// (`None`: a new file, or neither sector whole: the defaults stand);
/// `wallpapers` the card's pack count.
///
/// # Errors
/// The reason in words: no volume, or not writable.
// The card by `&mut D`, mounted as `&mut D`: the image's other card code
// mounts `&mut SdCard`, so one copy of rp-fat serves both (taken by value,
// a `&mut SdCard` became `&mut &mut SdCard` and compiled rp-fat a second
// time, 20 KB of the image).
#[optimize(size)]
pub fn open<D: BlockDevice>(
    card: &mut D,
    start: u32,
    scratch: &mut [u8],
    wallpapers: u8,
) -> Result<Opened, &'static str> {
    let lba = {
        let mut vol = AnyVolume::mount(&mut *card, start).map_err(|_| "the card not readable")?;
        match vol.extent(PATH) {
            Ok(r) if r.sectors >= 2 => r.lba,
            Ok(_) | Err(Error::NotFound | Error::Fragmented) => {
                vol.reserve(PATH, 2 * SECTOR, scratch)
                    .map_err(|_| "the card not writable")?
                    .lba
            }
            Err(_) => return Err("the card's folder not readable"),
        }
    };
    let mut best: Option<(u32, u8, System, Desk)> = None;
    let mut on = [0; ontime::LEN];
    for k in 0..2u8 {
        let mut b = [0u8; SECTOR];
        if card.read_blocks(lba + u32::from(k), &mut b).is_err() {
            continue;
        }
        if let Some((
            seq,
            rec,
            desk,
            (backdrop, (light_level, light_other), (tints, streaks), (contrast, original)),
            (today, sounds, power, buttons, slide_lists, start_hidden, (keys, alphabets), ring),
        )) = read_sector(&b)
            && let Some(s) = System::decode(rec, wallpapers).map(|s| System {
                backdrop,
                light_level,
                light_other,
                tints,
                streaks,
                contrast,
                original,
                today,
                sounds,
                power,
                buttons,
                slide_lists,
                start_hidden,
                keys,
                alphabets,
                ring,
                ..s
            })
            && best.is_none_or(|(q, ..)| seq.wrapping_sub(q) as i32 > 0)
        {
            best = Some((seq, k, s, desk));
            on.copy_from_slice(&b[ON..ON + ontime::LEN]);
        }
    }
    Ok(match best {
        Some((seq, newer, s, desk)) => (
            Kept {
                lba,
                seq,
                newer,
                on,
            },
            Some((s, desk)),
        ),
        None => (
            Kept {
                lba,
                seq: 0,
                newer: 1,
                on,
            },
            None,
        ),
    })
}

/// Whether the card, back in its slot, holds the settings last read or
/// written here (R1168): another device's, or an older copy put back, are
/// not written over.
// (kept apart: `sd_back` asks three such in turn, and their buffers together
// were a 5.8 KB frame)
#[inline(never)]
#[optimize(size)]
pub fn stands<D: BlockDevice>(card: &mut D, kept: &Kept) -> bool {
    let mut newest: Option<(u32, u8)> = None;
    for k in 0..2u8 {
        let mut b = [0u8; SECTOR];
        if card.read_blocks(kept.lba + u32::from(k), &mut b).is_err() {
            return false;
        }
        if let Some((seq, ..)) = read_sector(&b)
            && newest.is_none_or(|(q, _)| seq.wrapping_sub(q) as i32 > 0)
        {
            newest = Some((seq, k));
        }
    }
    newest.map_or(kept.seq == 0, |n| n == (kept.seq, kept.newer))
}

/// `s` and the desktop's arrangement written into the older sector (one
/// sector, in place).
///
/// # Errors
/// The card refused the write (the other sector still holds the last).
#[optimize(size)]
pub fn save<D: BlockDevice>(
    card: &mut D,
    kept: &mut Kept,
    s: &System,
    desk: &Desk,
) -> Result<(), &'static str> {
    let (seq, k) = (kept.seq.wrapping_add(1), kept.newer ^ 1);
    card.write_blocks(kept.lba + u32::from(k), &sector_of(s, desk, seq, &kept.on))
        .map_err(|_| "the card refused the write")?;
    kept.seq = seq;
    kept.newer = k;
    Ok(())
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use rp_app::system::{Desktop, Wallpaper};
    use rp_hal_api::BlockError;
    use std::vec::Vec;

    struct Card(Vec<u8>, bool);

    impl BlockDevice for Card {
        fn read_blocks(&mut self, lba: u32, buf: &mut [u8]) -> Result<(), BlockError> {
            let o = lba as usize * 512;
            let src = self.0.get(o..o + buf.len()).ok_or(BlockError::OutOfRange)?;
            buf.copy_from_slice(src);
            Ok(())
        }
        fn write_blocks(&mut self, lba: u32, buf: &[u8]) -> Result<(), BlockError> {
            if self.1 {
                return Err(BlockError::OutOfRange);
            }
            let o = lba as usize * 512;
            let dst = self
                .0
                .get_mut(o..o + buf.len())
                .ok_or(BlockError::OutOfRange)?;
            dst.copy_from_slice(buf);
            Ok(())
        }
    }

    fn card() -> (Card, u32) {
        let other = rp_fat::format::Entry {
            name: "RPIC0A.PAK",
            data: b"the icon pack",
        };
        let img = rp_fat::format::build(&rp_fat::format::Image {
            total_sectors: 16 * 1024 * 1024 / 512,
            sectors_per_cluster: 8,
            files: &[other],
            blocked_clusters: &[],
            ballast: 0,
        });
        let start = u32::from_le_bytes([img[454], img[455], img[456], img[457]]);
        (Card(img, false), start)
    }

    /// R1168: one change made in another X51v, or an older copy, is seen.
    #[test]
    fn settings_changed_elsewhere_are_not_gone_on_with() {
        let (mut c, start) = card();
        let mut scratch = [0u8; 4096];
        let (mut ours, _) = open(&mut c, start, &mut scratch, 10).unwrap();
        assert!(stands(&mut c, &ours), "a new file");
        save(&mut c, &mut ours, &System::DEFAULT, &Desk::NONE).unwrap();
        let (was, copy) = (ours, c.0.clone());
        save(&mut c, &mut ours, &System::DEFAULT, &Desk::NONE).unwrap();
        assert!(stands(&mut c, &ours));
        assert!(!stands(&mut c, &was), "changed once elsewhere");
        c.0 = copy;
        assert!(!stands(&mut c, &ours), "an older copy put back");
        c.0[was.lba as usize * 512..][..1024].fill(0);
        assert!(!stands(&mut c, &ours), "emptied");
    }

    #[test]
    fn a_new_card_keeps_the_defaults_then_each_save_comes_back() {
        let (mut c, start) = card();
        let mut scratch = [0u8; 4096];
        let (mut kept, got) = open(&mut c, start, &mut scratch, 10).unwrap();
        assert_eq!(got, None, "a new file: the defaults stand");
        let mut s = System {
            wallpapers: 10,
            ..System::DEFAULT
        };
        for n in 0..5u8 {
            s.wallpaper = Wallpaper::Pack(n);
            // The light look's level kept beside them (R235).
            s.light_level = 100 - 10 * n;
            // The glass's shades (each look's) and streaks beside them
            // (R560).
            s.tints = [10 * n, 90 - 10 * n];
            s.streaks = 100 - 20 * n;
            // Which sounds play beside them (R781).
            s.sounds = rp_app::system::Sounds {
                reminders: n % 2 == 0,
                alarms_through_mute: n < 3,
                start_stop: n % 3 == 1,
                // Headphones' sound with them (R740).
                phones: rp_app::system::Phones::default()
                    .set(n % 3, n as i8 - 2)
                    .chosen(n),
            };
            // When the screen goes to standby beside them (R783).
            s.power = rp_app::system::Power {
                battery: n % 5,
                docked: 4 - n % 5,
            };
            // The program buttons beside them (R783).
            s.buttons = rp_app::system::Buttons::DEFAULT.stepped(usize::from(n % 3), 1);
            // How moving lists move beside them (R524).
            s.slide_lists = n % 2 == 1;
            // What Start leaves out beside them (Settings > Menus).
            s.start_hidden = u16::from(n) * 3;
            s.keys = rp_app::system::KeySize::ALL[usize::from(n % 3)];
            s.alphabets = n % 4;
            // The ring's cards in another order beside them (R1146).
            let mut cards = [0, 1, 2, 3, 4, 5, 6, 7];
            cards[1..].rotate_left(usize::from(n));
            s.ring = rp_app::system::RingOrder::of_cards(&cards).unwrap();
            let mut desk = Desk::NONE;
            desk.b[..3].copy_from_slice(&[n, 7, 9]);
            desk.n = 3 + u16::from(n) * 60;
            kept.on = [n; ontime::LEN];
            save(&mut c, &mut kept, &s, &desk).unwrap();
            let (at, back) = open(&mut c, start, &mut scratch, 10).unwrap();
            assert_eq!(back, Some((s, desk)), "save {n}");
            assert_eq!(at, kept);
        }
        // The other file on the shared card untouched.
        let mut vol = AnyVolume::mount(&mut c, start).unwrap();
        assert!(vol.extent("RPIC0A.PAK").is_ok());
    }

    #[test]
    fn a_torn_write_leaves_the_last_good_settings() {
        let (mut c, start) = card();
        let mut scratch = [0u8; 4096];
        let (mut kept, _) = open(&mut c, start, &mut scratch, 10).unwrap();
        let first = System {
            desktop: Desktop::Classic,
            wallpapers: 10,
            ..System::DEFAULT
        };
        save(&mut c, &mut kept, &first, &Desk::NONE).unwrap();
        let second = System { glass: 90, ..first };
        save(&mut c, &mut kept, &second, &Desk::NONE).unwrap();
        // The newer sector torn (its last bytes lost).
        let at = (kept.lba as usize + usize::from(kept.newer)) * 512;
        c.0[at + 300..at + 512].fill(0);
        let (_, back) = open(&mut c, start, &mut scratch, 10).unwrap();
        assert_eq!(back, Some((first, Desk::NONE)));
        // A refused write keeps what was there.
        c.1 = true;
        let (mut kept, _) = {
            c.1 = false;
            let k = open(&mut c, start, &mut scratch, 10).unwrap();
            c.1 = true;
            k
        };
        assert!(save(&mut c, &mut kept, &second, &Desk::NONE).is_err());
        c.1 = false;
        assert_eq!(
            open(&mut c, start, &mut scratch, 10).unwrap().1,
            Some((first, Desk::NONE))
        );
    }
}
