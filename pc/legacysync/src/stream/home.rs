//! Spotify for the X51v, served from this PC (hub steps H2 and H3): the
//! key and the address kept, the X51v's call on the home network answered,
//! Soloist's sound and the library behind one connection. The window and
//! `legacysync spotify` both run this.

use std::path::Path;

use super::{loopback::Loopback, near, process, serve};
use crate::spotify::service::Service;

/// The port the X51v's connection comes to.
pub const PORT: u16 = 8443;
/// Spotify's own player for this PC.
pub const PROGRAM: &str = "Soloist.exe";

/// What Soloist is started with (R836, kit os-0041: started bare it exited,
/// "--device-name is required"): the Connect name the hub plays on
/// ([`DEVICE`](crate:spotify:service:DEVICE)) and its local link on a port
/// the system picks, which Soloist leaves in its `ws.port` for the hub to
/// read. Its API key is the one Soloist keeps itself.
///
/// `quiet`, an output nobody hears (R861, 2026-12-18: the X51v's Spotify
/// also played aloud on the PC, into the headset's base station): Soloist
/// plays there, and the X51v still gets every sound, because Windows'
/// process capture takes a program's sound whatever output it goes to
/// (measured on the PC: peak 550 from Steam's virtual speakers, 583 from
/// the default). Muting it in Windows' mixer instead silences the capture
/// too (measured: peak 1), so that way is no way.
#[must_use]
pub fn soloist_args(quiet: Option<&str>) -> Vec<String> {
    // (`-i 100`: it starts full, R872; see `spotify::player::FULL_VOLUME`)
    let mut a: Vec<String> = [
        "-n",
        crate::spotify::service::DEVICE,
        "-w",
        "127.0.0.1:0",
        "-i",
        "100",
    ]
    .map(String::from)
    .into();
    if let Some(id) = quiet {
        a.extend(["-d".to_string(), id.to_string()]);
    }
    a
}

/// LegacySync's key, made the first time and kept in `dir` (never on the
/// X51v but in its link's address).
///
/// # Errors
/// It couldn't be made or kept.
pub fn key(dir: &Path) -> Result<String, String> {
    let kf = dir.join("spotify-key.txt");
    match std::fs::read_to_string(&kf) {
        Ok(k) if k.trim().len() == 32 => Ok(k.trim().to_string()),
        _ => {
            let k = serve::new_key()?;
            std::fs::write(&kf, &k).map_err(|e| format!("{}: {e}", kf.display()))?;
            Ok(k)
        }
    }
}

/// The X51v's address for this PC, given once and kept: the dock hands it
/// over, so nobody types 32 letters of key with a stylus. With no Tailscale
/// `address` it is the home network's alone. Whether it works away too.
///
/// # Errors
/// It isn't an address, or couldn't be kept.
pub fn address(dir: &Path, key: &str, address: Option<&str>) -> Result<bool, String> {
    let kept = dir.join(serve::FOR_X51V);
    let away = address.is_some() || away(dir);
    let home = (!away).then_some(serve::HOME);
    if let Some(a) = address.or(home) {
        std::fs::write(&kept, serve::for_x51v(a, key)?)
            .map_err(|e| format!("{}: {e}", kept.display()))?;
    }
    Ok(away)
}

/// The X51v's address for this PC changed: `to`, Tailscale's `https://`
/// name for it, or the home network's alone again.
///
/// # Errors
/// It isn't such an address, or couldn't be kept.
pub fn set_away(dir: &Path, key: &str, to: Option<&str>) -> Result<(), String> {
    if let Some(a) = to
        && !a.trim().starts_with("https://")
    {
        return Err(format!("{a}: Tailscale's address starts with https://"));
    }
    address(dir, key, Some(to.unwrap_or(serve::HOME))).map(|_| ())
}

/// Whether the X51v finds this PC away from home too.
#[must_use]
pub fn away(dir: &Path) -> bool {
    std::fs::read_to_string(dir.join(serve::FOR_X51V)).is_ok_and(|s| s.starts_with("https://"))
}

/// The link's sound's rate (R1022). Spotify's own sound and every station's
/// are 44.1 kHz, as the X51v's speaker and its player are: Windows asked
/// for 48 kHz made Spotify's 48 here and the X51v made it 44.1 again, two
/// conversions where none is needed. At 44.1 kHz the X51v's player plays
/// the link's sound as it comes, and a station played here (decoded by the
/// X51v's own player, at its rate) is the same stream's rate (the X51v
/// keeps a stream's first).
pub const RATE: u32 = 44_100;
const _: () = assert!(RATE == crate::radio::play::RATE);

/// The link's sound (R1022): Spotify's from its player's process, or a
/// station read and decoded here.
pub enum Sound {
    /// Soloist's process's sound.
    Spotify(Loopback),
    /// A station's.
    Station(crate::radio::play::Stream),
}

impl serve::Source for Sound {
    fn read(&mut self, out: &mut Vec<i16>, wait_ms: u32) -> Result<usize, String> {
        match self {
            Self::Spotify(l) => serve::Source::read(l, out, wait_ms),
            Self::Station(s) => serve::Source::read(s, out, wait_ms),
        }
    }
}

/// Serves `hub` at `port` with `program`'s sound, until the listening fails.
///
/// # Errors
/// The port is another program's, or the listening failed.
pub fn run(hub: &Service, key: &str, port: u16, program: &str) -> Result<(), String> {
    let listener =
        std::net::TcpListener::bind(("0.0.0.0", port)).map_err(|e| format!("port {port}: {e}"))?;
    // The X51v calls, this PC answers (one other program in the way leaves
    // Tailscale's way alone).
    match std::net::UdpSocket::bind(("0.0.0.0", rp_hublink::near::PORT)) {
        Ok(s) => {
            let key = key.to_string();
            std::thread::spawn(move || near::answer_calls(&s, &key, port));
        }
        Err(e) => eprintln!("legacysync: the X51v can't find this PC at home: {e}"),
    }
    let kbps = hub.kbps().unwrap_or(160);
    std::thread::scope(|all| {
        all.spawn(|| hub.run(|| true));
        serve::serve(&listener, key, (RATE, 2, kbps), hub, || {
            // R1022: a station asked for plays here, whatever Spotify does
            if let Some(s) = hub.station_sound() {
                return Ok(Sound::Station(s));
            }
            // R861: "This PC" alone chosen in LegacySync
            if hub.plays() == crate::desk::Plays::Pc as u8 {
                return Err("Spotify plays on the PC: LegacySync's Plays on".into());
            }
            let pid = process::find(program).ok_or(format!("{program} isn't running"))?;
            Loopback::start(pid, RATE, 2).map(Sound::Spotify)
        })
    })
}

#[cfg(test)]
mod tests {
    /// Away switched on, kept over a start with no address given, refused
    /// in the clear, and off again.
    #[test]
    fn away_is_switched_on_and_off_again() {
        const K: &str = "0123456789abcdef0123456789abcdef";
        let dir = std::env::temp_dir().join(format!("legacysync-away-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let kept = || std::fs::read_to_string(dir.join(super::serve::FOR_X51V)).unwrap();
        super::set_away(&dir, K, Some("https://pc.example.ts.net/")).unwrap();
        assert_eq!(super::address(&dir, K, None), Ok(true));
        assert_eq!(kept(), format!("https://pc.example.ts.net/link?k={K}"));
        assert!(super::set_away(&dir, K, Some("http://pc.example.ts.net")).is_err());
        assert!(super::away(&dir));
        super::set_away(&dir, K, None).unwrap();
        assert_eq!(super::address(&dir, K, None), Ok(false));
        assert_eq!(kept(), format!("http://legacysync/link?k={K}"));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// R836: Soloist started bare exits ("--device-name is required"); the
    /// hub finds it by its Connect name and its link's port file.
    #[test]
    fn soloist_is_started_with_its_name_and_a_local_link() {
        let a = super::soloist_args(None);
        assert_eq!(a, ["-n", "LegacySync", "-w", "127.0.0.1:0", "-i", "100"]);
        let q = super::soloist_args(Some("{0.0.0.00000000}.{x}"));
        assert_eq!(q[6..], ["-d", "{0.0.0.00000000}.{x}"]);
        assert_eq!(a[1], crate::spotify::service::DEVICE);
    }
}
