//! Our register maps held against Intel's datasheet (R84):
//! docs/hw/2700g-registers.md, the datasheet's section 4.2 map with each
//! register's reset value and what the X51v reads under Windows Mobile.

use crate::rebuild::HEALTHY;
use crate::{SAVED_REGS, SNAPSHOT_REGS};

const TABLE: &str = include_str!("../../../docs/hw/2700g-registers.md");

/// The table's rows: offset, Intel's name, the run S value if read.
fn rows() -> Vec<(usize, &'static str, Option<u32>)> {
    let hex = |s: &str| {
        let s = s.trim().trim_matches('*').trim_matches('`');
        s.strip_prefix("0x")
            .and_then(|h| u32::from_str_radix(h, 16).ok())
    };
    TABLE
        .lines()
        .filter_map(|l| {
            let c: Vec<&str> = l.split('|').map(str::trim).collect();
            let off = hex(c.get(1)?)?;
            Some((off as usize, *c.get(2)?, hex(c.get(4)?)))
        })
        .collect()
}

/// mbxfb's name for a register Intel names otherwise.
fn intels(name: &str) -> &str {
    match name {
        "LCDCONFIG" => "LCD_CONFIG",
        n => n,
    }
}

#[test]
fn our_register_maps_match_intels_datasheet() {
    let rows = rows();
    assert_eq!(
        rows.len(),
        150,
        "Intel's 148 and the two clocks it leaves out"
    );
    let maps = SNAPSHOT_REGS
        .iter()
        .chain(SAVED_REGS)
        .copied()
        .chain(HEALTHY.iter().map(|&(n, o, _)| (n, o)));
    for (name, off) in maps {
        let row = rows.iter().find(|r| r.0 == off);
        assert_eq!(
            row.map(|r| r.1),
            Some(intels(name)),
            "{name} at 0x{off:04X}: the datasheet's table differs"
        );
    }
    // The table's run S column is HEALTHY's (the doc can't go stale).
    for &(name, off, v) in &HEALTHY {
        let row = rows.iter().find(|r| r.0 == off).unwrap();
        assert_eq!(row.2, Some(v), "{name}: the table's run S value");
    }
}
