//! The CompactFlash socket's words in the memory controller, apart from the
//! code that writes them (`devices::take_cf`, for the device alone), so the
//! PC's tests hold what a start leaves there (R1159).

/// Memory controller (docs/hw/cf.md): `MECR`, and socket 1's timings.
pub const MECR: usize = 0x14;
/// Socket 1's common memory.
pub const MCMEM1: usize = 0x2C;
/// Socket 1's attribute memory.
pub const MCATT1: usize = 0x34;
/// Socket 1's I/O space.
pub const MCIO1: usize = 0x3C;

/// Windows Mobile's common-memory timing for the socket, what `take_cf`
/// sets (`MCMEM1`; docs/research/storage-speed.md A1).
// inherited: iv-A4 R7, Windows Mobile's MCMEM1 read by the probe (storage-speed.md A1)
pub const CF_MEM_TIMING_WM: u32 = 0x0002_0508;

/// Every word `take_cf` writes, in its order: the socket timed as Windows
/// Mobile times it (the probe's readings), then enabled (two sockets, card
/// inserted).
pub const AT_START: [(usize, u32); 4] = [
    (MCMEM1, CF_MEM_TIMING_WM),
    (MCATT1, 0x0002_0E08),
    (MCIO1, 0x0002_0510),
    (MECR, 0x0000_0003),
];

#[cfg(test)]
mod tests {
    use super::*;

    /// Kit 21's words, written out: a faster timing goes in by its own flag
    /// after the start (`rp-today`'s `RP_TODAY_CF_FAST`), never here.
    #[test]
    fn a_start_writes_kit_21s_words() {
        assert_eq!(
            AT_START,
            [
                (0x2C, 0x0002_0508),
                (0x34, 0x0002_0E08),
                (0x3C, 0x0002_0510),
                (0x14, 0x0000_0003),
            ]
        );
    }
}
