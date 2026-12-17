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

/// Whether the X51v finds this PC away from home too.
#[must_use]
pub fn away(dir: &Path) -> bool {
    std::fs::read_to_string(dir.join(serve::FOR_X51V)).is_ok_and(|s| s.starts_with("https://"))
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
        serve::serve(&listener, key, (48_000, 2, kbps), hub, || {
            let pid = process::find(program).ok_or(format!("{program} isn't running"))?;
            Loopback::start(pid, 48_000, 2)
        })
    })
}
