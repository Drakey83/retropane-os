//! The 2D engine's "over" (blend word `0x09100000`), candidate by candidate
//! (R135): run WG found 21,595 of 110,880 words apart from the renderer's
//! model on the X51v. The bench compares the chip with every rule here over
//! 786,432 channel samples, and logs raw samples so a rule not listed can be
//! fitted on the PC from the same run. Pure, host-tested.

/// A rule: alpha, source and destination channel (0-255) to the result.
pub type Rule = fn(u32, u32, u32) -> u32;

/// The weight the renderer's model gives an alpha: 0-256. (`k(255 - a)` is
/// `256 - k(a)` for every alpha, so weighing the destination by its own
/// inverted alpha is no rule of its own.)
const fn k(a: u32) -> u32 {
    a + (a >> 7)
}

/// Division by 255, rounded (exact for 0-65,025).
const fn div255(v: u32) -> u32 {
    let v = v + 128;
    (v + (v >> 8)) >> 8
}

/// Every rule tried, named for the log. The first is `rp-mbx-render`'s.
pub const RULES: [(&str, Rule); 14] = [
    ("emulator rp-v0.55.0: one sum, k and 256-k", |a, s, d| {
        (s * k(a) + d * (256 - k(a))) >> 8
    }),
    (
        "the X51v's: each product truncated, k and 256-k",
        |a, s, d| ((s * k(a)) >> 8) + ((d * (256 - k(a))) >> 8),
    ),
    ("source truncated, destination rounded up", |a, s, d| {
        ((s * k(a)) >> 8) + d - ((d * k(a)) >> 8)
    }),
    ("one sum, a five-bit alpha", |a, s, d| {
        let k = (a >> 3) + (a >> 7);
        (s * k + d * (32 - k)) >> 5
    }),
    ("one sum rounded, k and 256-k", |a, s, d| {
        (s * k(a) + d * (256 - k(a)) + 128) >> 8
    }),
    ("each rounded, k and 256-k", |a, s, d| {
        ((s * k(a) + 128) >> 8) + ((d * (256 - k(a)) + 128) >> 8)
    }),
    ("each truncated, a+1 and 255-a", |a, s, d| {
        ((s * (a + 1)) >> 8) + ((d * (255 - a)) >> 8)
    }),
    ("one sum over 255, rounded", |a, s, d| {
        div255(s * a + d * (255 - a))
    }),
    ("one sum over 255, truncated", |a, s, d| {
        (s * a + d * (255 - a)) / 255
    }),
    ("each over 255, rounded", |a, s, d| {
        div255(s * a) + div255(d * (255 - a))
    }),
    ("each over 255, truncated", |a, s, d| {
        s * a / 255 + d * (255 - a) / 255
    }),
    ("one sum, a+1 and 255-a", |a, s, d| {
        (s * (a + 1) + d * (255 - a)) >> 8
    }),
    ("each truncated, a+1 and 256-a", |a, s, d| {
        ((s * (a + 1)) >> 8) + ((d * (256 - a)) >> 8)
    }),
    ("each truncated, a and 256-a", |a, s, d| {
        ((s * a) >> 8) + ((d * (256 - a)) >> 8)
    }),
];

/// Pixel `n`'s source and destination words: the alpha is `n`'s low eight
/// bits (every alpha the same number of times), the six colour channels
/// from a hash of `n`; the destination opaque, as the shell's pictures.
#[must_use]
pub const fn sample(n: u32) -> (u32, u32) {
    let mut h = n.wrapping_mul(0x9E37_79B9) ^ 0xA5A5_1234;
    h ^= h >> 15;
    h = h.wrapping_mul(0x85EB_CA77);
    h ^= h >> 13;
    let mut g = h.wrapping_mul(0xC2B2_AE3D);
    g ^= g >> 16;
    (
        (n & 0xFF) << 24 | h & 0x00FF_FFFF,
        0xFF00_0000 | g & 0x00FF_FFFF,
    )
}

/// Counts, a rule at a time, the channels of one pixel it gets wrong.
pub fn judge(wrong: &mut [u32; RULES.len()], (s, d): (u32, u32), got: u32) {
    let a = s >> 24;
    for (n, (_, rule)) in wrong.iter_mut().zip(RULES) {
        for sh in [0, 8, 16] {
            let want = rule(a, (s >> sh) & 0xFF, (d >> sh) & 0xFF).min(255);
            *n += u32::from(want != (got >> sh) & 0xFF);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_rule_is_transparent_at_0_and_the_source_at_255_within_one() {
        for (name, rule) in RULES {
            for v in 0..256 {
                assert!(rule(0, 99, v).abs_diff(v) <= 1, "{name}: clear over {v}");
                assert!(rule(255, v, 99).abs_diff(v) <= 1, "{name}: opaque {v}");
            }
        }
    }

    /// Two rules no sample parts would leave the run's answer open.
    #[test]
    fn the_samples_tell_every_two_rules_apart() {
        for (i, (one, f)) in RULES.iter().enumerate() {
            for (two, g) in &RULES[i + 1..] {
                let apart = (0..0x1_0000)
                    .filter(|&n| {
                        let (s, d) = sample(n);
                        f(s >> 24, s & 0xFF, d & 0xFF) != g(s >> 24, s & 0xFF, d & 0xFF)
                    })
                    .count();
                assert!(apart > 100, "{one} / {two}: {apart} samples apart");
            }
        }
    }

    #[test]
    fn the_judge_clears_the_rule_that_drew_and_no_other() {
        let mut wrong = [0; RULES.len()];
        for n in 0..0x4000 {
            let (s, d) = sample(n);
            let ch = |sh: u32| RULES[1].1(s >> 24, (s >> sh) & 0xFF, (d >> sh) & 0xFF).min(255);
            judge(&mut wrong, (s, d), ch(16) << 16 | ch(8) << 8 | ch(0));
        }
        assert_eq!(wrong[1], 0);
        assert_eq!(wrong.iter().filter(|&&n| n == 0).count(), 1, "{wrong:?}");
    }
}
