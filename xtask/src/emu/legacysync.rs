//! `cargo xtask emu-legacysync` (R827): the OS in the emulator on the dock,
//! LegacySync's own server in this program. The X51v's screen is shown by
//! LegacySync's own player, then held against the emulator's.
//!
//! Iterate: each half has its tests against a stand-in for the other. Here
//! neither is one: the image that ships, the link, and what LegacySync
//! runs. It says nothing of the X51v's speed.

use super::game::below_bar_differ;
use super::linkspeed::watched;
use super::radio::Pc;
#[allow(clippy::wildcard_imports)]
use super::*;
use rp_legacysync::screen::Screen;
use rp_legacysync::stream::link::Hub;
use rp_legacysync::stream::serve::{Source, serve};
use rp_legacysync::sync::live::Shared;
use std::net::TcpStream;
use std::sync::{Arc, Mutex, PoisonError};

/// This run's own key: no LegacySync's.
const KEY: &str = "00112233445566778899aabbccddeeff";

/// A LegacySync with nothing playing, that takes the screen.
struct Takes(Arc<Shared>);

impl Hub for Takes {
    fn answer(&self, ask: &rp_hublink::Do<'_>) -> Option<(rp_hublink::Kind, Vec<u8>)> {
        if let rp_hublink::Do::Able(what) = ask {
            self.0.able(*what);
        }
        None
    }
    fn state(&self) -> (String, u32) {
        (String::new(), 0)
    }
    fn said(&self, line: &str) {
        eprintln!("    LegacySync's end: {line}");
    }
    fn more(&self) -> Option<(rp_hublink::Kind, Vec<u8>)> {
        self.0.more()
    }
    fn screen(&self, conn: TcpStream, rest: &[u8]) {
        self.0.screen_came(conn, rest);
    }
}

/// Never asked for: nothing plays.
struct Silent;

impl Source for Silent {
    fn read(&mut self, _: &mut Vec<i16>, _: u32) -> Result<usize, String> {
        Err("no sound here".into())
    }
}

/// The run (the module's words).
pub fn legacysync(root: &Path) -> Result<(), String> {
    // LegacySync mixes glass as the X51v does (R135), the emulator by its
    // older rule, one 16-bit step apart. Held here under the emulator's, so
    // every pixel still has to be equal; once the fork has R135's rule this
    // fails, and the line goes.
    rp_mbx_render::model::EMULATORS.store(true, std::sync::atomic::Ordering::Relaxed);
    let live = Arc::new(Shared::default());
    let listener = std::net::TcpListener::bind("127.0.0.1:0").map_err(|e| e.to_string())?;
    let pc = Pc {
        key: KEY,
        port: listener.local_addr().map_err(|e| e.to_string())?.port(),
    };
    // (these three serve until this program ends)
    let takes = Takes(live.clone());
    std::thread::spawn(move || {
        serve(&listener, KEY, (48_000, 2, 128), &takes, || {
            Ok::<_, String>(Silent)
        })
    });
    let shown: Arc<Mutex<(usize, Vec<u8>)>> = Arc::default();
    let (to, from) = (shown.clone(), live.clone());
    std::thread::spawn(move || {
        Screen::default().run(&from, &|rgb| {
            let mut s = to.lock().unwrap_or_else(PoisonError::into_inner);
            *s = (s.0 + 1, rgb.to_vec());
        });
    });
    live.look(true);

    let hands = super::apps::Hands {
        root,
        wsl: matches!(emulator(root)?, Emulator::Wsl),
    };
    // (the fewest pixels under the title bar that ever differed: its clock
    // moves)
    let nearest = Mutex::new(usize::MAX);
    let (log, kept) = watched(root, "legacysync", &[], Some(pc), 60, &|log| {
        let (n, last) = shown.lock().unwrap_or_else(PoisonError::into_inner).clone();
        let mut near = nearest.lock().unwrap_or_else(PoisonError::into_inner);
        if n > 0
            && *near > 0
            && let Ok(screen) = hands.dump("legacysync")
        {
            let d = below_bar_differ(&last, &screen);
            if d < *near {
                eprintln!("    the live screen: {n} pictures, {d} pixels differ");
                // (LegacySync's own picture beside the emulator's, to look at)
                let ppm = [b"P6 480 640 255\n", &last[..]].concat();
                let _ = std::fs::write(root.join("target/emulator/legacysync-pc.ppm"), ppm);
                let _ = hands.dump("legacysync-nearest");
            }
            *near = d.min(*near);
        }
        if *near == 0 {
            live.look(false);
        }
        log.contains("live screen: held")
    })?;
    for l in log.lines().filter(|l| l.contains("(R827)")) {
        eprintln!("    {}", l.trim());
    }
    match *nearest.lock().unwrap_or_else(PoisonError::into_inner) {
        0 => {}
        usize::MAX => return Err("legacysync: no screen ever came".into()),
        n => {
            return Err(format!(
                "legacysync: the live screen is {n} pixels off at best"
            ));
        }
    }
    if !log.contains("live screen: held") {
        return Err("legacysync: the stream went on with the page closed".into());
    }
    eprintln!("    LegacySync OK ({})", kept.display());
    Ok(())
}
