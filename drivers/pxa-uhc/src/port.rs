//! The USB connector between its two controllers (ADR-0033 R4).
//!
//! Port 2's transceiver serves the device controller (the PC link) or this
//! one, by `UP2OCR`. [`Role`] says when it may change hands; [`to_host`] and
//! [`to_device`] are the only two register writes that do it, both seen on
//! the X51v (`rp-unplug` run 3, docs/hw/udc.md T4). Neither puts 5 V on the
//! connector: no board power bit is known (ADR-0033 P-S0), and none is
//! touched.

use rp_drv_pxa_udc::reg::{HXOE, UDCCR, UDCCR_WRITABLE, UDE, UP2OCR};
use rp_drv_pxa_udc::unplug::{DMPDE, DPPDE, HXS};
use rp_hal_api::RegisterBus;

/// Gives the connector to the host controller: the device controller off
/// first (the PC link ends), then the transceiver with a host's two
/// pull-downs.
pub fn to_host(udc: &mut impl RegisterBus) {
    let cr = udc.read32(UDCCR);
    udc.write32(UDCCR, cr & UDCCR_WRITABLE & !UDE);
    udc.write32(UP2OCR, HXS | HXOE | DPPDE | DMPDE);
}

/// Gives it back, as Windows Mobile leaves it (`HXOE` alone), the device
/// controller still off: its owner enables it when it wants the PC.
pub fn to_device(udc: &mut impl RegisterBus) {
    udc.write32(UP2OCR, HXOE);
}

/// Who has the connector.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Side {
    /// The device controller: the PC link. How every start begins.
    #[default]
    Device,
    /// The host controller: keyboards and mice.
    Host,
}

/// What the PC link is doing.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Link {
    /// Nothing plugged in, or a PC that has said nothing lately.
    Idle,
    /// A PC is using it: a transfer, a sync, a loader command, an open
    /// serial port.
    Busy,
}

/// What a request comes to.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Answer {
    /// Already so: nothing to do.
    Already,
    /// Switch now, and tell the owner on screen (every switch, both ways).
    Switch,
    /// The PC link is in use: ask on screen first, then ask again with
    /// `confirmed`.
    Confirm,
    /// Host mode isn't allowed on this image or by the owner's setting.
    Off,
}

/// The switch policy (ADR-0033 R4, the owner's fix 11). Host mode is never
/// taken by itself: nothing on the connector is known to tell a keyboard's
/// cable from a PC's (P-S0), and the port reads "connected" either way (the
/// X51v's own hard-wired pull-up), so a guess could drive a bus a PC is
/// driving.
#[derive(Clone, Copy, Debug, Default)]
pub struct Role {
    side: Side,
    allowed: bool,
}

impl Role {
    /// The connector with the PC link; `allowed`: whether host mode may be
    /// asked for at all.
    #[must_use]
    pub const fn new(allowed: bool) -> Self {
        Self {
            side: Side::Device,
            allowed,
        }
    }

    /// Who has it.
    #[must_use]
    pub const fn side(&self) -> Side {
        self.side
    }

    /// The owner asks for `want`. On [`Answer::Switch`] the caller switches,
    /// says so on screen, then calls [`Self::switched`].
    #[must_use]
    pub fn ask(&self, want: Side, link: Link, confirmed: bool) -> Answer {
        if want == self.side {
            return Answer::Already;
        }
        match want {
            // back to the PC link is always safe: the host side is ours
            Side::Device => Answer::Switch,
            Side::Host if !self.allowed => Answer::Off,
            Side::Host if link == Link::Busy && !confirmed => Answer::Confirm,
            Side::Host => Answer::Switch,
        }
    }

    /// The switch was made.
    pub fn switched(&mut self, to: Side) {
        self.side = to;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_connector_changes_hands_by_its_own_registers_only() {
        /// (register, value) in order; the device controller is enabled.
        struct Bus(Vec<(usize, u32)>);
        impl RegisterBus for Bus {
            fn read32(&mut self, at: usize) -> u32 {
                assert_eq!(at, UDCCR);
                UDE
            }
            fn write32(&mut self, at: usize, v: u32) {
                self.0.push((at, v));
            }
        }
        let mut b = Bus(Vec::new());
        to_host(&mut b);
        // the PC's side is off before the transceiver is the host's
        assert_eq!(b.0, [(UDCCR, 0), (UP2OCR, HXS | HXOE | DPPDE | DMPDE)]);
        b.0.clear();
        to_device(&mut b);
        assert_eq!(b.0, [(UP2OCR, HXOE)]);
    }

    #[test]
    fn host_mode_is_off_unless_allowed_and_asks_while_a_pc_is_there() {
        let off = Role::new(false);
        for link in [Link::Idle, Link::Busy] {
            for yes in [false, true] {
                assert_eq!(off.ask(Side::Host, link, yes), Answer::Off);
            }
        }
        let mut r = Role::new(true);
        assert_eq!(r.side(), Side::Device);
        assert_eq!(r.ask(Side::Device, Link::Idle, false), Answer::Already);
        assert_eq!(r.ask(Side::Host, Link::Busy, false), Answer::Confirm);
        assert_eq!(r.ask(Side::Host, Link::Busy, true), Answer::Switch);
        assert_eq!(r.ask(Side::Host, Link::Idle, false), Answer::Switch);
        r.switched(Side::Host);
        assert_eq!(r.ask(Side::Host, Link::Busy, false), Answer::Already);
        assert_eq!(r.ask(Side::Device, Link::Busy, false), Answer::Switch);
    }
}
