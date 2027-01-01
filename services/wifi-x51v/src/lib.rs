//! The X51v's Wi-Fi wiring, as the Wi-Fi service ([`rp_wifi`]) sees it
//! (ADR-0041 S3b): the ACX100's reset line (GPIO89, high while held), its
//! interrupt line (GPIO107, falling), the five CPLD power bits, the window's
//! direct bound, the firmware and network files on the card, ADR-0029's
//! generator (source A, the 32 kHz crystal's jitter), and the secret a
//! network needs. Moved out of `rp-wifistart` (where each was proven on the
//! X51v, 2026-12-09) so every Wi-Fi image and, later, the shell use the one
//! copy, as `rp-audio-x51v` is audio's.
//!
//! The choices are pure and host-tested ([`running`], [`network`],
//! [`secret`]); the card and the generator are the device's.

#![cfg_attr(target_os = "none", no_std)]
#![forbid(unsafe_code)]

use rp_drv_acx100::frame::{self, Bss, Protection};
use rp_wifi::session::Secret;
use rp_wlan::sae;

/// The MAC firmware on the card (`tools/romdump` takes it from the
/// X51v; never in the repository).
pub const MAC_FILE: &str = "RetroPane/wifi/acx100_dl.bin";
/// The radio's firmware on the card.
pub const RADIO_FILE: &str = "RetroPane/wifi/maxim_radio_dl.bin";
/// The network to join: its name on the first line, its passphrase on the
/// second (the user writes it themselves; only its length is ever
/// logged).
pub const NETWORK_FILE: &str = "RetroPane/wifi/network.txt";
/// The ACX100's reset line (docs/hw/cpld.md): high while held in reset,
/// low while it runs (the X51v 2026-12-09).
pub const WIFI_RESET: u8 = 89;
/// The ACX100's interrupt line (acx100.md, R657): falls on each wanted
/// interrupt.
pub const WIFI_IRQ: u8 = 107;
/// The Wi-Fi power sequence's five CPLD bits (cpld.md): (register, bit).
pub const POWER_BITS: [(usize, u16); 5] = [
    (0x02, 0x0040),
    (0x1C, 0x0001),
    (0x16, 0x0004),
    (0x10, 0x2000),
    (0x10, 0x0008),
];
/// The window's direct bound: Windows Mobile's (`0x400`).
pub const DIRECT_BELOW: u32 = 0x400;
/// Channels listened to (1-11: every country allows them; 12-14 wait for
/// the country setting, the international rule).
pub const CHANNELS: u8 = 11;

/// One step of the chip's power sequence.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Step {
    /// The reset line (GPIO89) held (`true`) or released.
    Reset(bool),
    /// A CPLD bit set: (register, bit).
    Set(usize, u16),
    /// A CPLD bit cleared.
    Clear(usize, u16),
    /// A wait, in microseconds.
    Wait(u32),
}

/// The power-up (docs/hw/cpld.md "Wi-Fi (ACX100) power-up": Dell's and
/// AxDroid's in the same order): the reset held, the five bits in turn
/// with their waits (the 5 ms after `0x1C` is Dell's; AxDroid waits
/// 50 ms, taken: the longer of two agreeing sources until a run measures
/// the shorter), then 100 ms and the reset released.
///
/// Rule 0: Windows Mobile powers the chip only from its Wireless Manager
/// and every RetroPane Wi-Fi run so far needed it switched on there first;
/// the OS's own switch powers it here, by the same sequence, and the
/// power-down below takes it off whenever nothing needs the radio.
pub const POWER_UP: [Step; 11] = [
    Step::Reset(true),
    Step::Wait(1_000),
    Step::Set(0x02, 0x0040),
    Step::Wait(1_000),
    Step::Set(0x1C, 0x0001),
    Step::Wait(50_000),
    Step::Set(0x16, 0x0004),
    Step::Wait(1_000),
    Step::Set(0x10, 0x2000),
    Step::Wait(1_000),
    Step::Set(0x10, 0x0008),
];
/// After [`POWER_UP`]: 100 ms, then the reset released.
pub const POWER_UP_SETTLE_US: u32 = 100_000;

/// The power-down (cpld.md, Dell's): `0x02` bit 6 set, the other four
/// bits cleared in reverse, ~1 ms between, 5 ms before the last; the reset
/// held at the end (AxDroid's; Dell leaves it), so a chip half-powered is
/// never left running.
pub const POWER_DOWN: [Step; 10] = [
    Step::Set(0x02, 0x0040),
    Step::Wait(1_000),
    Step::Clear(0x10, 0x0008),
    Step::Wait(1_000),
    Step::Clear(0x10, 0x2000),
    Step::Wait(1_000),
    Step::Clear(0x16, 0x0004),
    Step::Wait(5_000),
    Step::Clear(0x1C, 0x0001),
    Step::Reset(true),
];

/// The reset let go low once the power-down is over (R659, ADR-0031): held
/// high into a chip without its supply it feeds it. In a kit once its
/// start has allowed it (`rp_hal_x51v::savings`).
///
/// Rule 0: Dell leaves the line low through the whole power-down, a chip half
/// powered free to run; here it is held through it and let go at the end.
pub const LINE_LOW: bool = rp_hal_x51v::savings::built(rp_hal_x51v::savings::LINES, LINE_FORCED);
/// Asked for by its own switch, whatever the card says of the last start.
pub const LINE_FORCED: bool = option_env!("RP_LINES_LOW").is_some();

/// Whether all the chip's supplies are off (`0x02`'s bit is none: the
/// power-down sets it), so its reset may be let go.
#[must_use]
pub fn unpowered(shadow: impl Fn(usize) -> u16) -> bool {
    POWER_BITS[1..]
        .iter()
        .all(|&(reg, bit)| shadow(reg) & bit == 0)
}

/// Whether the chip is powered and running as Windows Mobile left it: all
/// five power bits set (`shadow` reads the CPLD's) and the reset line low.
#[must_use]
pub fn running(shadow: impl Fn(usize) -> u16, reset_high: bool) -> bool {
    POWER_BITS.iter().all(|&(reg, bit)| shadow(reg) & bit != 0) && !reset_high
}

/// The network file's name and passphrase (each line's `\r` dropped); `None`
/// unless the name is 1-32 bytes and the passphrase 8-63.
#[must_use]
pub fn network(f: &[u8]) -> Option<(&[u8], &[u8])> {
    fn line(s: &[u8]) -> &[u8] {
        s.strip_suffix(b"\r").unwrap_or(s)
    }
    let mut it = f.split(|&b| b == b'\n');
    let name = line(it.next()?);
    let pass = line(it.next()?);
    (!name.is_empty() && name.len() <= 32 && (8..=63).contains(&pass.len())).then_some((name, pass))
}

/// Why a network can't be joined.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Refused {
    /// WEP or WPA (TKIP): broken; never joined (docs/security.md).
    Broken,
    /// Protected, but neither WPA2's PSK nor WPA3's SAE with CCMP.
    Unsupported,
    /// Protected and no passphrase given.
    NoPassphrase,
    /// The passphrase isn't 8-63 printable characters.
    Passphrase,
    /// SAE found no password element (hunting and pecking's 40 tries).
    NoElement,
}

/// The secret `bss` needs and our RSN element for it: open; WPA3's SAE
/// commit when the network offers SAE (preferred, as Windows 11 and
/// Android do: forward secrecy, no offline guessing); else WPA2's PMK from
/// `pass`. `draw` gives SAE's random scalars (ADR-0029's generator), drawn
/// again until valid.
///
/// # Errors
///
/// Why the network can't be joined.
pub fn secret(
    bss: &Bss,
    pass: Option<&[u8]>,
    sta: [u8; 6],
    draw: &mut dyn FnMut() -> [u8; 32],
) -> Result<(Secret, &'static [u8]), Refused> {
    match bss.protection {
        Protection::Open => return Ok((Secret::Open, &frame::STA_RSN[..])),
        Protection::Wep | Protection::Wpa => return Err(Refused::Broken),
        Protection::Rsn => {}
    }
    let pass = pass.ok_or(Refused::NoPassphrase)?;
    if bss.sae_ccmp {
        let pwe = if bss.h2e {
            Some(sae::pwe(&sae::pt(bss.name(), pass, None), &sta, &bss.bssid))
        } else {
            sae::pwe_hunting(pass, None, &sta, &bss.bssid)
        }
        .ok_or(Refused::NoElement)?;
        loop {
            let (mut rand, mut mask) = (draw(), draw());
            let c = sae::Commit::new(&pwe, &rand, &mask);
            rand.fill(0);
            mask.fill(0);
            if let Some(c) = c {
                return Ok((Secret::Sae(c), &frame::STA_RSN_SAE[..]));
            }
        }
    }
    secret_wpa2(bss, pass)
}

/// WPA2's secret for `bss` even when it offers WPA3 too (a transition-mode
/// network takes either): the PMK from `pass` and our WPA2 RSN element.
/// For checking WPA2 on a network that offers both; [`secret`] is the
/// choice a join makes.
///
/// # Errors
///
/// Not a WPA2-Personal network, or the passphrase refused.
pub fn secret_wpa2(bss: &Bss, pass: &[u8]) -> Result<(Secret, &'static [u8]), Refused> {
    if bss.protection != Protection::Rsn || !bss.psk_ccmp {
        return Err(Refused::Unsupported);
    }
    let pmk = rp_crypto::wpa::psk(pass, bss.name()).ok_or(Refused::Passphrase)?;
    Ok((Secret::Psk(pmk), &frame::STA_RSN[..]))
}

pub mod saved;
#[cfg(target_os = "none")]
mod x51v;
#[cfg(target_os = "none")]
pub use x51v::*;

#[cfg(test)]
mod tests;
