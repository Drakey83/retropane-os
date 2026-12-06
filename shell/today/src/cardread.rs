//! The card reads' scratch (R153 step 1, docs/research/sheets/weather-p4-p5-p7.md).
//!
//! Every card read the image makes (packs, settings, clock, maps, the
//! organiser, the apps' files) went through a `[0u8; 2 * BLOCK]` or 1 KiB
//! array on the stack: two sectors a card command, and a buffer anywhere in
//! memory, while the PXA27x's DMA arms whole 32-byte cache lines only
//! (`rp_hal_pxa27x::dma`, a shared line could be written back over the
//! device's data), so most multi-block reads fell back to the CPU moving
//! every word. The image read its files at 0.5-0.9 MB/s; the card gives
//! 8.2 MB/s by DMA (docs/perf.md).
//!
//! Rule 0: the textbook move is a bigger stack array, which still lands
//! anywhere and costs the stack line; ours is one buffer from the RAM pool
//! (not the image's area), put on a cache line, [`LEN`] bytes, given once
//! at start and lent to each read in turn: up to 64 sectors a command, by
//! DMA. A read while it is lent (none today: the image reads one file at a
//! time) or before it is given (host builds) gets a small stack one, the
//! old way, never a wrong answer.

/// The scratch's size: 64 sectors, 32 KiB.
pub const LEN: usize = 32 * 1024;
/// Words to carve from the pool for it: [`LEN`] and a cache line's slack.
pub const WORDS: usize = (LEN + LINE) / 4;
/// The XScale's cache line.
const LINE: usize = 32;

/// The scratch while it isn't lent (taken out for a read, put back after:
/// IRQs are masked only for the take and the return, never the read).
#[cfg(target_os = "none")]
static BUF: rp_hal_pxa27x::rt::Global<Option<&'static mut [u8]>> =
    rp_hal_pxa27x::rt::Global::new(None);

/// [`LEN`] bytes of `bytes` from its first cache line boundary on.
fn on_a_line(bytes: &mut [u8]) -> Option<&mut [u8]> {
    let skip = bytes.as_ptr().align_offset(LINE).min(bytes.len());
    bytes.get_mut(skip..skip + LEN)
}

/// Gives the scratch: [`WORDS`] words from the RAM pool, kept for the
/// image's life (host builds keep the stack's).
pub fn give(words: &'static mut [u32]) {
    let Some(_buf) = on_a_line(rp_hal_mem::words_as_bytes_mut(words)) else {
        return;
    };
    #[cfg(target_os = "none")]
    BUF.with(|b| *b = Some(_buf));
}

/// Runs `f` with the scratch (or a 1 KiB one on the stack when it isn't
/// there or is lent). `f` is called once, whichever it gets: one copy of
/// each caller's body in the image, not two (rp-today's area).
#[inline(always)]
pub fn with<R>(f: impl FnOnce(&mut [u8]) -> R) -> R {
    let mut small = [0u8; 1024];
    let mut lent = take();
    let r = f(match &mut lent {
        Some(b) => b,
        None => &mut small,
    });
    put(lent);
    r
}

/// The scratch, taken out (`None`: not given, or lent).
#[inline(never)]
fn take() -> Option<&'static mut [u8]> {
    #[cfg(target_os = "none")]
    return BUF.with(Option::take);
    #[cfg(not(target_os = "none"))]
    None
}

/// The scratch put back after a read.
#[inline(never)]
fn put(buf: Option<&'static mut [u8]>) {
    #[cfg(target_os = "none")]
    if let Some(b) = buf {
        BUF.with(|s| *s = Some(b));
    }
    #[cfg(not(target_os = "none"))]
    let _ = buf;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_scratch_is_whole_and_on_a_line_wherever_its_words_start() {
        let mut words = vec![0u32; WORDS + 1];
        for skip in 0..8 {
            let b = rp_hal_mem::words_as_bytes_mut(&mut words[skip % 2..]);
            let s = on_a_line(b).expect("room for it");
            assert_eq!(s.len(), LEN);
            assert_eq!(s.as_ptr() as usize % LINE, 0);
        }
        with(|a| assert_eq!(a.len(), 1024));
    }
}
