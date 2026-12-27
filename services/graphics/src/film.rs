//! The video plane and blocks of the 2700G's memory lent to the film
//! (R1111, ADR-0042 rule 11): its own thread puts a picture up at any
//! moment, by a register list the chip writes itself, so the plane can't
//! go through this service's one commit a refresh.
//!
//! Rule 0: a compositor of today gives a film an overlay plane by a list of
//! rules it asks each frame (Android's hardware composer); Dell's player
//! took the plane and hoped. Ours is one bit both sides see: while it is
//! set nothing of this service may use the plane, the chip's list or the 3D
//! core (whose place in memory a plane over the pool can't share: ADR-0034
//! amendment P); each of them has its 2D way, which they already take while
//! a page's layer is up. The film's frames are the pool's, under the
//! client's quota as a page's picture is.

use rp_hal_api::RegisterBus;
use rp_mbx_render::LocalMem;

use super::{ClientId, Error, Graphics, Job};

impl<R: RegisterBus, M: LocalMem> Graphics<'_, R, M> {
    /// The video plane and the chip's register list lent (`on`), once
    /// nothing of this service has them, or given back, hidden. Whether it
    /// is as asked.
    #[cfg_attr(target_os = "none", optimize(size))]
    #[inline(never)]
    pub fn lend_plane(&mut self, on: bool) -> bool {
        // (wanted: a list slid on the layer is handed back by its next
        // frame, and none begins)
        self.plane_wanted = on;
        if self.plane_lent == on {
            return true;
        }
        if on {
            if self.job != Job::None
                || !self.no_layer()
                || self.aside_held()
                || self.opening
                || self.fade.is_some()
                || self.two_d.depth_busy()
                || self.two_d.flip_posted()
            {
                return false;
            }
            self.compose_yield();
            if self.open().is_some() {
                return false;
            }
        }
        self.plane_lent = on;
        true
    }

    /// The 3D core may start, asked where every scene opens (its callers
    /// ask too): not while a film has the plane, which reads the pool all
    /// through a render (ADR-0034 amendment P), nor over the
    /// film's own places in the core's memory ([`rp_vram_map::FILM`]).
    pub(crate) const fn core_free(&self) -> Result<(), Error> {
        if self.plane_lent {
            return Err(Error::LayerAnd3d);
        }
        Ok(())
    }

    /// Whether the plane is lent.
    #[must_use]
    pub const fn plane_lent(&self) -> bool {
        self.plane_lent
    }

    /// `bytes` of the 2700G's memory for client `c`, within its quota: where
    /// they start (on a 4 KB line).
    ///
    /// # Errors
    /// No such client, past its quota, or no room.
    pub fn block(&mut self, c: ClientId, bytes: u32) -> Result<u32, Error> {
        let rec = self.rec(c)?;
        if rec.used.saturating_add(bytes) > rec.quota {
            return Err(Error::Quota);
        }
        let at = self.pool.alloc(bytes, 4096).ok_or(Error::NoMemory)?;
        self.clients[usize::from(c.0)].used += bytes;
        Ok(at)
    }

    /// The block at `at` given back.
    pub fn block_back(&mut self, c: ClientId, at: u32, bytes: u32) {
        let freed = self.pool.free(at, bytes);
        debug_assert!(freed, "a lent block not in the pool");
        if let Some(r) = self.clients.get_mut(usize::from(c.0)) {
            r.used = r.used.saturating_sub(bytes);
        }
    }
}
