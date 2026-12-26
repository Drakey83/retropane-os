//! TLS's program's side ([`rp_tls_relay::call`], re-exported here): the
//! client worked a pass a call ([`Program`]), its time by a request
//! ([`AskedTime`]).

use alloc::boxed::Box;
use alloc::sync::Arc;
use core::cell::RefCell;

pub use rp_tls_relay::call::*;

#[cfg(doc)]
use crate::client::ROOTS;
use crate::client::{Bufs, ClientConfig, config};
use crate::relay::{Desk, Fault, Pass, Worker};
use crate::{SecureRandom, TimeProvider};

/// The program's time: UTC by a request (the certificates' dates).
#[derive(Debug)]
pub struct AskedTime(pub Ask);

impl TimeProvider for AskedTime {
    fn current_time(&self) -> Option<crate::UnixTime> {
        let s = (self.0)(TIME, 0, 0, 0);
        (s != u32::MAX).then(|| {
            crate::UnixTime::since_unix_epoch(core::time::Duration::from_secs(u64::from(s)))
        })
    }
}

/// The program: the client's settings (made at its first pass), the
/// connection's arrays, the connection worked now.
pub struct Program {
    mail: &'static RefCell<Mail>,
    ask: Ask,
    random: &'static dyn SecureRandom,
    time: Arc<dyn TimeProvider>,
    roots: &'static [&'static [u8]],
    seeded: fn([u8; 32]),
    config: Option<Arc<ClientConfig>>,
    bufs: Option<&'static mut Bufs>,
    worker: Option<Worker<'static>>,
}

impl Program {
    /// Over its `mail`, its requests by `ask`, its keys from `random`
    /// (`seeded` takes each connection's seed), its dates from `time`,
    /// trusting `roots` (the device's: [`ROOTS`]).
    #[must_use]
    pub fn new(
        mail: &'static RefCell<Mail>,
        ask: Ask,
        random: &'static dyn SecureRandom,
        time: Arc<dyn TimeProvider>,
        roots: &'static [&'static [u8]],
        seeded: fn([u8; 32]),
    ) -> Self {
        Self {
            mail,
            ask,
            random,
            time,
            roots,
            seeded,
            config: None,
            bufs: None,
            worker: None,
        }
    }

    /// One pass of the connection asked for ([`MOVED`], [`IDLE`] or
    /// [`OVER`]), also left in the mail with `held` (the most heap held).
    pub fn pass(&mut self, held: impl FnOnce() -> usize) -> u32 {
        let said = self.step();
        let mut m = self.mail.borrow_mut();
        put_word(&mut *m, mail::SAID, said);
        put_word(&mut *m, mail::HELD, held() as u32);
        said
    }

    fn step(&mut self) -> u32 {
        let desk = Asking::new(self.mail, self.ask);
        if self.worker.is_none() {
            if self.config.is_none() {
                self.config = config(self.random, self.time.clone(), self.roots);
            }
            let Some(config) = self.config.as_ref() else {
                // (the roots don't read: no connection can be made)
                desk.fail(0, Fault::Broken);
                return OVER;
            };
            // (made once, kept for every connection after)
            let b = self
                .bufs
                .take()
                .unwrap_or_else(|| Box::leak(Box::new(Bufs::new())));
            match Worker::start(&desk, config, b, self.seeded) {
                Ok(w) => self.worker = Some(w),
                Err(b) => {
                    self.bufs = Some(b);
                    return OVER;
                }
            }
        }
        let Some(w) = self.worker.as_mut() else {
            return OVER;
        };
        match w.pass(&desk) {
            Pass::Moved => MOVED,
            Pass::Idle => IDLE,
            Pass::Over => {
                self.bufs = self.worker.take().map(Worker::end);
                OVER
            }
        }
    }
}
