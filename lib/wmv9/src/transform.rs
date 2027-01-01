//! The format's own transform: whole numbers all through, so every decoder
//! makes the same residual.

fn eight(s: [i32; 8], round: i32) -> [i32; 8] {
    let (t1, t2) = (12 * (s[0] + s[4]) + round, 12 * (s[0] - s[4]) + round);
    let (t3, t4) = (16 * s[2] + 6 * s[6], 6 * s[2] - 16 * s[6]);
    let even = [t1 + t3, t2 + t4, t2 - t4, t1 - t3];
    let odd = [
        16 * s[1] + 15 * s[3] + 9 * s[5] + 4 * s[7],
        15 * s[1] - 4 * s[3] - 16 * s[5] - 9 * s[7],
        9 * s[1] - 16 * s[3] + 4 * s[5] + 15 * s[7],
        4 * s[1] - 9 * s[3] + 15 * s[5] - 16 * s[7],
    ];
    [
        even[0] + odd[0],
        even[1] + odd[1],
        even[2] + odd[2],
        even[3] + odd[3],
        even[3] - odd[3],
        even[2] - odd[2],
        even[1] - odd[1],
        even[0] - odd[0],
    ]
}

fn four(s: [i32; 4], round: i32) -> [i32; 4] {
    let (t1, t2) = (17 * (s[0] + s[2]) + round, 17 * (s[0] - s[2]) + round);
    let (t3, t4) = (22 * s[1] + 10 * s[3], 22 * s[3] - 10 * s[1]);
    [t1 + t3, t2 - t4, t2 + t4, t1 - t3]
}

/// Transforms the block `wide` x `tall` whose first place is `corner` of
/// `block` (rows of 8), where it lies. `flat`: only its first coefficient
/// is not 0.
pub(crate) fn inverse(block: &mut [i16; 64], corner: usize, wide: usize, tall: usize, flat: bool) {
    if flat {
        let v = i32::from(block[corner]);
        let v = (v * if wide == 8 { 12 } else { 17 } + 4) >> 3;
        let v = ((v * if tall == 8 { 12 } else { 17 } + 64) >> 7) as i16;
        for y in 0..tall {
            block[corner + y * 8..][..wide].fill(v);
        }
        return;
    }
    if rp_hal_simd::block::inverse(block, corner, wide, tall) {
        return;
    }
    for y in 0..tall {
        let row = &mut block[corner + y * 8..][..wide];
        if row.iter().all(|&v| v == 0) {
            continue;
        }
        if wide == 8 {
            let out = eight(core::array::from_fn(|k| i32::from(row[k])), 4);
            for (to, v) in row.iter_mut().zip(out) {
                *to = (v >> 3) as i16;
            }
        } else {
            let out = four(core::array::from_fn(|k| i32::from(row[k])), 4);
            for (to, v) in row.iter_mut().zip(out) {
                *to = (v >> 3) as i16;
            }
        }
    }
    for x in 0..wide {
        let at = corner + x;
        if tall == 8 {
            let out = eight(core::array::from_fn(|k| i32::from(block[at + k * 8])), 64);
            for (k, v) in out.into_iter().enumerate() {
                // The lower half rounds the other way at a tie.
                block[at + k * 8] = ((v + i32::from(k > 3)) >> 7) as i16;
            }
        } else {
            let out = four(core::array::from_fn(|k| i32::from(block[at + k * 8])), 64);
            for (k, v) in out.into_iter().enumerate() {
                block[at + k * 8] = (v >> 7) as i16;
            }
        }
    }
}
