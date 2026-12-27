//! The worker's side of the relay ([`rp_tls_relay::relay`], re-exported
//! here): a connection worked a pass at a time ([`Worker`]), or in one
//! piece ([`serve`]).

use alloc::sync::Arc;

pub use rp_tls_relay::relay::*;

use crate::client::{Bufs, Client, ClientConfig};

/// What a [`Worker::pass`] did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pass {
    /// Bytes moved: pass again.
    Moved,
    /// Nothing to do until the station wakes the worker.
    Idle,
    /// The connection is over (dropped, another asked for, or failed:
    /// [`Relay::over`] says).
    Over,
}

/// The connection asked for, worked a pass at a time (a program called
/// once a pass, os-slim F6, or [`serve`]'s loop).
pub struct Worker<'b> {
    c: Client<'b>,
    turn: u32,
    /// The request's piece and plain bytes out, on the heap: the frame is
    /// the worker's deepest, under rustls.
    hold: alloc::vec::Vec<u8>,
}

impl<'b> Worker<'b> {
    /// The connection asked for now, its hello ready; `seeded` takes its
    /// seed before its first key. `Err`, the arrays handed back: none is
    /// asked for, or it failed at once (said on the relay).
    ///
    /// # Errors
    /// As said.
    pub fn start(
        desk: &impl Desk,
        config: &Arc<ClientConfig>,
        b: &'b mut Bufs,
        seeded: impl FnOnce([u8; 32]),
    ) -> Result<Self, &'b mut Bufs> {
        let mut host = [0u8; HOST];
        let Some((turn, n, seed)) = desk.asked(&mut host) else {
            return Err(b);
        };
        seeded(seed);
        let name = core::str::from_utf8(&host[..n.min(HOST)]).unwrap_or("");
        match Client::make(config.clone(), name, b) {
            Ok(c) => Ok(Self {
                c,
                turn,
                hold: alloc::vec![0u8; 600 + 1_024],
            }),
            Err((f, b)) => {
                desk.fail(turn, f);
                Err(b)
            }
        }
    }

    /// Whether the server has proved itself.
    #[must_use]
    pub const fn up(&self) -> bool {
        self.c.up()
    }

    /// One pass: bytes to the wire, the request, plain bytes out, bytes
    /// from the wire, each as far as it goes.
    #[inline(never)]
    pub fn pass(&mut self, desk: &impl Desk) -> Pass {
        let (c, turn) = (&mut self.c, self.turn);
        let fail = |f: Fault| {
            desk.fail(turn, f);
            Pass::Over
        };
        let (part, plain) = self.hold.split_at_mut(600);
        let mut moved = 0;
        // to the wire
        let Some(n) = desk.wire_out(turn, c.up(), c.to_send()) else {
            return Pass::Over;
        };
        c.sent(n);
        moved += n;
        // the request, once there's room for it whole
        if c.up() && c.to_send().is_empty() {
            let n = desk.request(turn, part);
            if n > 0 {
                match c.write(&part[..n]) {
                    Ok(true) => moved += n,
                    Ok(false) => return fail(Fault::Broken),
                    Err(f) => return fail(f),
                }
            }
        }
        // plain bytes out, as much as is wanted
        let room = desk.out_room().min(plain.len());
        if room > 0 {
            match c.read(&mut plain[..room]) {
                Ok(n) => {
                    desk.out(turn, &plain[..n]);
                    moved += n;
                }
                Err(f) => return fail(f),
            }
        }
        // from the wire
        let to = c.room();
        let k = to.len().min(1_460);
        let n = desk.wire_in(turn, &mut to[..k]);
        if n > 0 {
            if let Err(f) = c.received(n) {
                return fail(f);
            }
            moved += n;
        }
        if moved == 0 { Pass::Idle } else { Pass::Moved }
    }

    /// The connection let go, its arrays handed back.
    #[must_use]
    pub fn end(self) -> &'b mut Bufs {
        self.c.into_bufs()
    }
}

/// The worker's side in one piece: the connection asked for now worked
/// until another is asked for or it is dropped; returns at once when none
/// is. `seeded` takes the connection's seed before its first key; `wait`
/// rests until [`Share::wake`].
pub fn serve(
    desk: &impl Desk,
    config: &Arc<ClientConfig>,
    b: &mut Bufs,
    seeded: impl FnOnce([u8; 32]),
    mut wait: impl FnMut(),
) {
    let Ok(mut w) = Worker::start(desk, config, b, seeded) else {
        return;
    };
    loop {
        match w.pass(desk) {
            Pass::Moved => {}
            Pass::Idle => wait(),
            Pass::Over => return,
        }
    }
}
