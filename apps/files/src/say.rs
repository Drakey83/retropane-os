//! Numbers and dates in the fewest letters that still tell two files apart.

use rp_app::Text;
use rp_app::door::When;
use rp_pim::date::{MONTHS, date_of};

pub use rp_app::words::{number, size};

/// "1 item", "24 items".
pub fn items<const N: usize>(t: &mut Text<N>, n: u64) {
    number(t, n);
    t.push(if n == 1 { b" item" } else { b" items" });
}

/// The day of `w`: "Dec 24" where that can be no other year's (eleven
/// months back at most, so last month's files don't all say "2025" on New
/// Year's Day), else "2024" alone (`us`: the month first).
#[must_use]
pub fn day(w: When, today: i32, us: bool) -> Text<12> {
    let mut t = Text::EMPTY;
    let Some((y, m, d, ..)) = w.parts() else {
        return t;
    };
    let now = date_of(today);
    let back = (now.year * 12 + i32::from(now.month)) - (i32::from(y) * 12 + i32::from(m));
    if !(0..=11).contains(&back) {
        number(&mut t, u64::from(y));
        return t;
    }
    month_day(&mut t, m, d, us);
    t
}

fn month_day<const N: usize>(t: &mut Text<N>, m: u8, d: u8, us: bool) {
    let m = MONTHS[usize::from(m - 1) % 12].as_bytes();
    if us {
        t.push(m);
        t.push(b" ");
    }
    number(t, u64::from(d));
    if !us {
        t.push(b" ");
        t.push(m);
    }
}

/// All of `w`: "Dec 24, 2026, 1:05 PM".
#[must_use]
pub fn whole(w: When, us: bool, clock12: bool) -> Text<32> {
    let mut t = Text::EMPTY;
    let Some((y, m, d, h, min)) = w.parts() else {
        t.push(b"No date");
        return t;
    };
    month_day(&mut t, m, d, us);
    t.push(if us { b", " } else { b" " });
    number(&mut t, u64::from(y));
    t.push(b", ");
    let at = u16::from(h) * 60 + u16::from(min);
    t.push(rp_app::clock::time(at.min(1439), clock12).get());
    t
}
