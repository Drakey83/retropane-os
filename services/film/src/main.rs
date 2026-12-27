//! The film engine as its own program (R1111, ADR-0042 rule 10): a PE user
//! image the shell loads when a film is wanted and lets go when Videos is
//! left. Its opening makes the decoder's tables, what a film's file is
//! read into and the mail in its own `.bss` and hands the shell the mail;
//! each call answers one op left there (`rp_video::call`), each picture's
//! words and each read of the file a request the shell checks and answers.
//! On the PC this is an empty program: the tests run the engine in place.

#![cfg_attr(target_os = "none", no_std, no_main)]
#![forbid(unsafe_code)]

#[cfg(target_os = "none")]
mod program {
    use core::cell::RefCell;

    use rp_hal_user::app::{AppCell, AppSlot, ask};
    use rp_mpeg4::Decoder;
    use rp_video::{
        call::{Block, OPENING_WORDS, Program, RING, Shared, mail, opening},
        clip,
    };

    static MAIL: AppSlot<Block<{ mail::LEN }>> = AppSlot::new();
    static SHARED: AppSlot<Shared> = AppSlot::new();
    static DECODER: AppSlot<Decoder> = AppSlot::new();
    static TABLES: AppSlot<Block<{ clip::ROOM }>> = AppSlot::new();
    static AHEAD: AppSlot<Block<RING>> = AppSlot::new();
    static PROGRAM: AppCell<Option<Program<'static>>> = AppCell::new(None);

    /// The shell's opening: everything made in place (never on the stack)
    /// and the mail's address handed back, unless the shell was built with
    /// another mail.
    fn open(o: &mut [u32; OPENING_WORDS]) {
        if o[..2] != opening()[..2] {
            return;
        }
        let (Some(m), Some(decoder), Some(tables), Some(ring)) = (
            MAIL.put_in(Block::make),
            DECODER.put_in(Decoder::new_in),
            TABLES.put_in(Block::make),
            AHEAD.put_in(Block::make),
        ) else {
            return;
        };
        // (exposed: the shell reaches the mail by this address)
        let at = m.bytes.as_mut_ptr().expose_provenance() as u32;
        let Some(m) = SHARED.put_with(|| RefCell::new(&mut m.bytes)) else {
            return;
        };
        let p = Program::new(m, decoder, &mut tables.bytes, &mut ring.bytes);
        if PROGRAM.with(|s| *s = Some(p)).is_some() {
            o[2] = at;
        }
    }

    /// One op (the record is the opening's, unused here).
    fn pass(_: &mut [u32; OPENING_WORDS]) {
        let _ = PROGRAM.with(|p| {
            p.as_mut()
                .map(|p| p.pass(&mut |op, w| ask(op, w[0], w[1], w[2])))
        });
    }

    rp_hal_user::app_entry!([u32; OPENING_WORDS], open, [u32; OPENING_WORDS], pass);
}

#[cfg(not(target_os = "none"))]
fn main() {}
