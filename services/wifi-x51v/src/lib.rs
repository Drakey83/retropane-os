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
/// owner's own X51v; never in the repository).
pub const MAC_FILE: &str = "RetroPane/wifi/acx100_dl.bin";
/// The radio's firmware on the card.
pub const RADIO_FILE: &str = "RetroPane/wifi/maxim_radio_dl.bin";
/// The network to join: its name on the first line, its passphrase on the
/// second (the owner writes it himself; only its length is ever logged).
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

#[cfg(target_os = "none")]
mod x51v;
#[cfg(target_os = "none")]
pub use x51v::*;

#[cfg(test)]
mod tests;
