//! The dock's internet and everything else the X51v asks its PC over the
//! cable, answered by LegacySync from the moment Windows starts it (R1141;
//! 2026-12-25). Decided under ADR-0028; the comparison with the X51v as a
//! USB network adapter is in docs/design/legacysync-dock.md.
//!
//! The port is shared with the developer's tools by the locks they already
//! have (`xtask/src/devlock.rs`): one program serves the X51v at a time.
//! LegacySync holds `relay.lock` only while the OS's port is here and being
//! served, so a developer's relay that runs is left alone, a load of a new
//! image finds the lock free, and the moment neither serves, LegacySync
//! does. It opens nothing while a developer's command has the device
//! (`axim.lock`: a test image's log is read from the same port), and lets
//! go of a port nobody asks anything on, but never leaves an OS that asks.

pub mod ask;
pub mod cut;
pub mod forecast;
#[cfg(windows)]
pub mod pc;
pub mod pipe;
#[cfg(windows)]
pub mod port;
pub mod talk;
#[cfg(test)]
mod tests;
pub mod web;

use std::fs::File;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Instant;

/// The developer's tools' folder on this PC (`xtask/src/devlock.rs`'s).
#[must_use]
pub fn shared() -> Option<PathBuf> {
    std::env::var_os("LOCALAPPDATA").map(|d| PathBuf::from(d).join("RetroPane"))
}

/// `dir`'s lock `name`, held until dropped (Windows lets it go with the
/// program, however it ends); `None`: another program has it.
#[must_use]
pub fn lock(dir: &Path, name: &str) -> Option<File> {
    std::fs::create_dir_all(dir).ok()?;
    let f = File::options()
        .create(true)
        .truncate(false)
        .write(true)
        .open(dir.join(name))
        .ok()?;
    f.try_lock().ok().map(|()| f)
}

/// Serving the X51v: one program at a time.
pub const SERVES: &str = "relay.lock";
/// Held by a developer's relay that wants to serve in LegacySync's place.
pub const WANTS: &str = "relay.first";
/// Held by a developer's command that has the device, and the note beside
/// it while it does.
const DEVICE: (&str, &str) = ("axim.lock", "axim.holder");
/// A developer's "back to the loader", waiting to be sent.
pub const HOME: &str = "home-request";
/// Where a developer's checkout is.
pub const CHECKOUT: &str = "checkout.txt";

/// Whether a developer's relay asks for the port.
#[must_use]
pub fn wanted(dir: &Path) -> bool {
    dir.join(WANTS).exists() && lock(dir, WANTS).is_none()
}

/// Whether a developer's command has the device. (Its lock is tried only
/// where its note is, so a command that takes it never finds it tried.)
#[must_use]
pub fn busy(dir: &Path) -> bool {
    dir.join(DEVICE.1).exists() && lock(dir, DEVICE.0).is_none()
}

/// The command waiting for the X51v, if one was left in the last half
/// minute; taken by asking.
#[must_use]
pub fn command(dir: &Path) -> Option<Vec<u8>> {
    const SAID: &[u8] = b"RPCMD HOME\n";
    let f = dir.join(HOME);
    let at = std::fs::metadata(&f).ok()?.modified().ok()?;
    let said = std::fs::read(&f).ok()?;
    std::fs::remove_file(&f).ok()?;
    let fresh = at.elapsed().is_ok_and(|t| t.as_secs() < 30);
    (fresh && said == SAID).then_some(said)
}

/// The developer's checkout, if this PC has one.
#[must_use]
pub fn checkout(dir: &Path) -> Option<PathBuf> {
    let p = std::fs::read_to_string(dir.join(CHECKOUT)).ok()?;
    let p = PathBuf::from(p.trim());
    p.join("xtask").join("Cargo.toml").is_file().then_some(p)
}

/// When the X51v was last heard over the dock's cable.
pub struct Docked {
    from: Instant,
    /// Milliseconds after `from`, plus one (0: never).
    at: AtomicU64,
}

impl Default for Docked {
    fn default() -> Self {
        Self {
            from: Instant::now(),
            at: AtomicU64::new(0),
        }
    }
}

impl Docked {
    /// It asked just now.
    #[cfg(windows)]
    fn heard(&self) {
        let ms = self.from.elapsed().as_millis() as u64;
        self.at.store(ms + 1, Ordering::Relaxed);
    }
    /// Whether it is on the dock and served by this program: it asks at
    /// least every 1.5 s.
    #[must_use]
    pub fn here(&self) -> bool {
        let at = self.at.load(Ordering::Relaxed);
        at > 0 && self.from.elapsed().as_millis() as u64 + 1 - at < 5_000
    }
}

/// Serves the X51v over the dock's cable whenever it is there, until the
/// program ends. `own` is LegacySync's folder.
#[cfg(windows)]
pub fn run(own: &Path, docked: &Docked) -> ! {
    use std::sync::Arc;
    use std::time::Duration;
    use talk::{End, Talk};
    let changes = port::Changes::watched();
    let dir = shared().unwrap_or_else(|| own.to_path_buf());
    let say = |s: &str| eprintln!("legacysync: dock: {s}");
    let quiet = |s: Duration| changes.wait(s);
    let mut refused = false;
    loop {
        let Some(at) = port::find() else {
            // (Windows says when; asked anyway now and then)
            quiet(Duration::from_secs(60));
            continue;
        };
        if wanted(&dir) || busy(&dir) {
            std::thread::sleep(Duration::from_secs(1));
            continue;
        }
        let Some(held) = lock(&dir, SERVES) else {
            quiet(Duration::from_secs(2));
            continue;
        };
        let mut cable = match port::Cable::open(&at) {
            Ok(c) => c,
            Err(e) => {
                if !refused {
                    say(&format!("the X51v's port isn't free yet: {e}"));
                }
                refused = true;
                drop(held);
                quiet(Duration::from_millis(500));
                continue;
            }
        };
        refused = false;
        let desk = ask::Desk::new(
            own.to_path_buf(),
            checkout(&dir),
            Arc::new(web::Internet),
            Arc::new(pc::ThisPc),
        );
        let end = talk::talk(
            &mut cable,
            &Talk {
                asked: Arc::new(desk),
                aside: &|| wanted(&dir),
                command: &|| command(&dir),
                heard: &|| {
                    if !docked.here() {
                        say("the X51v is on the dock: it has this PC's internet");
                    }
                    docked.heard();
                },
                far: &pipe::Internet,
                wait: Talk::WAIT,
            },
        );
        drop(cable);
        drop(held);
        match end {
            End::Gone(why) => {
                say(&format!("the cable is out, or the X51v restarted ({why})"));
                quiet(Duration::from_millis(500));
            }
            End::Loader => {
                say("its loader is up: left to the developer's tools");
                quiet(Duration::from_secs(30));
            }
            // (asked again at once: a command waiting for the port has it)
            End::Quiet => std::thread::sleep(Duration::from_millis(500)),
            End::Aside => {
                say("a developer's relay asked for the port");
                std::thread::sleep(Duration::from_secs(1));
            }
        }
    }
}

/// A PNG's width, height and pixels (`0xAARRGGBB`), by the X51v's own
/// reader.
fn png(png: &[u8]) -> Option<(usize, usize, Vec<u32>)> {
    use rp_weather::png::{decode, size};
    let (w, h) = size(png)?;
    if w == 0 || h == 0 || w > 1024 || h > 1024 {
        return None;
    }
    let (w, h) = (w as usize, h as usize);
    let mut out = vec![0; w * h];
    let mut data = vec![0; png.len()];
    let mut raw = vec![0; h * (1 + w * 4)];
    decode(png, &mut out, &mut data, &mut raw).ok()?;
    Some((w, h, out))
}
