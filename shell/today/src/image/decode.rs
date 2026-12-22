//! The music decoders as a program of their own (os-slim F5,
//! docs/research/os-slim-2026-12-21.md): loaded from the card when music
//! first needs them, let go when nothing has played for a minute or a
//! game starts, so their 229 KB of code is not in the image and their
//! 250 KB of state is not in the RAM pool while no music plays.
//!
//! Rule 0: Windows Mobile's codecs were DLLs in every process that played
//! (ROM-resident, mapped in for good); Android after Stagefright (2015)
//! moved its media decoders into a sandboxed process the player reaches
//! by IPC, one copy of the samples each way. Ours: the program is held by
//! [`super::held`] (its room in the domain no app holds, open only for the
//! length of a call, on whichever of the shell's threads decodes: the
//! loop, or the sound thread when the loop is late); each call copies the
//! frame's bytes into the program's own area and its samples back
//! (`rp_decode_call::through`) by the kernel's copies with the program's
//! own rights, never lending the shell's memory, and reads the answer as
//! words it checks, never a value it trusts. A decoder fault, or an answer
//! that isn't one, ends the call and the program, not the OS.
//!
//! The loop loads it: every song's byte comes through the loop's music
//! pass, which asks [`ready`] first and holds the bytes until it is, so
//! no decoder call is made before the program is open.

use super::held::{Copies, Held};
#[allow(clippy::wildcard_imports)]
use super::*;
use rp_decode_call::{Call, Opening, area};

/// The decoders' program: its card file (`DCMUSA.PAK`, ...), the last
/// room but one (the last is the app wall's check's), and the stack its
/// calls run on (the decoders' deepest path, Opus's concealment, is
/// ~12 KB in the Thumb image; ARM code here); let go after a minute of no
/// music.
static DECODERS: Held = Held::new(
    "decoders",
    (*b"DCMUS", rp_kernel_os::ROOMS - 2, 32 * 1024),
    60_000,
    (Opening::new().to_words(), area::LEN),
);

/// The player's link (`rp_decode_call::Link`): call `c` made in the
/// program; `false` when it is not open (or busy on the other thread), or
/// the call faulted or its answer wasn't one.
pub(super) fn link(c: &mut Call<'_>) -> bool {
    DECODERS.call(|o| {
        rp_decode_call::through(&mut Copies(o.area), c, |_| {
            rp_kernel_os::call_app(o.serve, o.sp, [o.area, 0, 0, 0], &mut |_, _| u32::MAX)
        })
    })
}

/// Whether the decoders can be called now; not, they are asked for (the
/// loop's next [`serve`] loads them) and the song's bytes wait.
pub(super) fn ready() -> bool {
    DECODERS.ready()
}

/// The loop's part, each pass before its music: the program loaded when
/// asked for, let go when broken or after a minute of no music.
pub(super) fn serve(
    shell: &mut Shell,
    ls: &mut Loop<'static>,
    card: &mut Option<(Card, u32)>,
    playing: bool,
    now: u32,
) {
    DECODERS.serve(shell, ls, card, playing, now);
}

/// The program's memory given back (before a game).
pub(super) fn let_go(why: &str) {
    DECODERS.let_go(why);
}
