//! The mouse's pointer in a recording's video, drawn over each frame as
//! the X51v's cursor plane shows it over everything.

use rp_capture::cursor::{Place, read};
use rp_capture::event;
use rp_capture::player::{Item, Player};
use rp_shell::pointer::{PICTURE, SIDE};

use super::{H, W};

/// Where the pointer was from when on (ms); `None`: off.
pub type Moves = Vec<(u64, Option<Place>)>;

/// The pointer's moves in a recording (none in one made before it was
/// recorded).
///
/// # Errors
/// `file` is no recording.
pub fn moves(file: &[u8]) -> Result<Moves, String> {
    let mut p = Player::new(file).map_err(|e| format!("the recording: {e:?}"))?;
    let mut out = Vec::new();
    while let Ok(Some(i)) = p.read() {
        if let Item::Event {
            kind: event::CURSOR,
            data,
            t,
        } = i
        {
            out.push((t, read(data)));
        }
    }
    Ok(out)
}

/// Where it is at `t` ms.
#[must_use]
pub fn at(moves: &Moves, t: u64) -> Option<Place> {
    let k = moves.partition_point(|m| m.0 <= t);
    moves.get(k.checked_sub(1)?)?.1
}

/// The pointer at `(x, y)` over the frame `px`, its picture's alpha and its
/// plane's both.
pub fn draw(px: &mut [u8], (x, y, alpha): Place) {
    let (x, y) = (usize::from(x), usize::from(y));
    for (r, row) in PICTURE
        .as_chunks::<SIDE>()
        .0
        .iter()
        .enumerate()
        .take(H.saturating_sub(y))
    {
        for (c, &p) in row.iter().enumerate().take(W.saturating_sub(x)) {
            let part = |s: u32| u32::from(p >> s & 15) * 17;
            let a = part(12) * u32::from(alpha);
            let at = ((y + r) * W + x + c) * 3;
            for (d, s) in px[at..at + 3].iter_mut().zip([8, 4, 0]) {
                *d = ((part(s) * a + u32::from(*d) * (255 * 255 - a) + 32_512) / (255 * 255)) as u8;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_is_over_the_frame_where_it_points_and_cut_at_the_edges() {
        let grey = vec![100u8; W * H * 3];
        let mut px = grey.clone();
        draw(&mut px, (200, 300, 255));
        let changed = |px: &[u8]| -> Vec<(usize, usize)> {
            (0..W * H)
                .filter(|i| px[i * 3..i * 3 + 3] != grey[i * 3..i * 3 + 3])
                .map(|i| (i % W, i / W))
                .collect()
        };
        let whole = changed(&px);
        assert!(whole.len() > 150, "{}", whole.len());
        assert!(
            whole.iter().all(|&(x, y)| {
                (200..200 + SIDE).contains(&x) && (300..300 + SIDE).contains(&y)
            })
        );
        // faded, it is nearer what is under it
        let far = |px: &[u8]| -> u32 { px.iter().map(|&b| u32::from(b.abs_diff(100))).sum() };
        let mut half = grey.clone();
        draw(&mut half, (200, 300, 128));
        assert!((far(&px) * 45 / 100..far(&px) * 55 / 100).contains(&far(&half)));
        for edge in [(479, 639), (470, 5), (5, 630), (900, 900)] {
            draw(&mut px, (edge.0, edge.1, 255));
        }
    }

    #[test]
    fn it_is_where_the_last_move_left_it() {
        let m = vec![(10, Some((1, 2, 255))), (20, Some((3, 4, 255))), (30, None)];
        assert_eq!(at(&m, 9), None);
        assert_eq!(at(&m, 10), Some((1, 2, 255)));
        assert_eq!(at(&m, 29), Some((3, 4, 255)));
        assert_eq!(at(&m, 30), None);
        assert_eq!(at(&Vec::new(), 30), None);
    }
}
