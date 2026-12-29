//! The maps a recording's video needs: its own ([`event::MAP`]), else (one
//! made before it held them) the X51v's card's, a copy of which is kept.

use std::path::{Path, PathBuf};

use rp_capture::event;
use rp_capture::map::Maps;
use rp_capture::player::{Item, Player};
use rp_weather::mapcard::{self, Key};
use rp_weather::maplayers;

/// The maps in a recording.
///
/// # Errors
/// `file` is no recording.
pub fn held(file: &[u8]) -> Result<Maps, String> {
    let mut p = Player::new(file).map_err(|e| format!("the recording: {e:?}"))?;
    let mut out = Maps::default();
    while let Ok(Some(i)) = p.read() {
        if let Item::Event {
            kind: event::MAP,
            data,
            ..
        } = i
        {
            out.add(data);
        }
    }
    Ok(out)
}

/// A packed map's layers; `None`: damaged.
#[must_use]
pub fn layers(packed: &[u8]) -> Option<Vec<u8>> {
    let mut out = vec![0u8; maplayers::BYTES];
    maplayers::unpack(packed, &mut out).ok()?;
    Some(out)
}

/// `key`'s layers from its file under one of `roots`, checked as the X51v
/// checks it; one found on a card is kept in `keep` for the next video.
#[must_use]
pub fn from_files(roots: &[PathBuf], keep: Option<&Path>, key: Key) -> Option<Vec<u8>> {
    let path = key.path();
    let rel = std::str::from_utf8(&path).ok()?;
    let read = |root: &Path| {
        let file = std::fs::read(root.join(rel)).ok()?;
        let head = mapcard::check(file.get(..mapcard::HEAD)?, key).ok()?;
        let map = file.get(mapcard::HEAD..mapcard::HEAD + head.len)?;
        mapcard::check_map(&head, map).ok()?;
        Some((layers(map)?, file))
    };
    if let Some((l, _)) = keep.and_then(read) {
        return Some(l);
    }
    let (l, file) = roots.iter().find_map(|r| read(r))?;
    if let Some(to) = keep.map(|k| k.join(rel)) {
        let _ = to.parent().map(std::fs::create_dir_all);
        let _ = std::fs::write(to, file);
    }
    Some(l)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_damaged_or_missing_map_file_is_none_and_nothing_is_kept_of_it() {
        let dir = std::env::temp_dir().join(format!("legacysync-maps-{}", std::process::id()));
        let (card, keep) = (dir.join("card"), dir.join("kept"));
        let key = Key {
            lat: 34_684,
            lon: 33_037,
            zoom: 7,
        };
        let roots = [dir.join("no such card"), card.clone()];
        assert!(from_files(&roots, Some(&keep), key).is_none());
        let at = card.join(std::str::from_utf8(&key.path()).unwrap());
        std::fs::create_dir_all(at.parent().unwrap()).unwrap();
        let mut file = mapcard::head(key, b"no map", 0).to_vec();
        file.extend(b"no map");
        std::fs::write(at, file).unwrap();
        assert!(from_files(&roots, Some(&keep), key).is_none());
        assert!(!keep.exists());
        std::fs::remove_dir_all(dir).unwrap();
    }
}
