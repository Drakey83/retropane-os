//! The dock link from the PC's side (R572): rp-today over the emulated
//! cable with LegacySync's dock service answering.

#[allow(clippy::wildcard_imports)]
use super::*;
use rp_legacysync::dock::pipe;
use rp_legacysync::dock::talk::{self, End};
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};

/// The PC's time the service gives (2030-03-17 17:46:40 UTC, far from
/// any build's clock) and its local offset (UTC-6, the user's).
const PC_UTC: i64 = 1_900_000_000;
const PC_OFFSET: i32 = -360;

/// The time alone: everything else refused as LegacySync refuses what it
/// can't answer.
struct Says;

impl talk::Asked for Says {
    fn answer(&self, _: &str, _: &[u8]) -> talk::Answer {
        Err(404)
    }
    fn time(&self) -> (i64, i32) {
        (PC_UTC, PC_OFFSET)
    }
}

/// `cargo xtask emu-dock-clock`: rp-today started over the emulated cable,
/// LegacySync's own dock service (R1141) on the PC's end, let go and begun
/// again once, with a time years from the image's own clock. The image must take it
/// and say so (`clock: the PC's time over the dock link`), the case the
/// X51v never showed in run os-0010 (R572: that run's OS was built before
/// R564, R575).
pub fn boot_loader_dock_clock(root: &Path) -> Result<(), String> {
    if !has_usb_model(root) {
        eprintln!("    dock clock: skipped (this emulator has no USB controller model)");
        return Ok(());
    }
    let release = crate::arm_release(root);
    let dir = emu_dir(root)?;
    let loader = dir.join("rp-loader.bin");
    let bin = dir.join("rp-today.bin");
    crate::sdkit::raw_binary(&release.join("rp-loader"), &loader)?;
    crate::sdkit::raw_binary(&release.join("rp-today"), &bin)?;
    let payload = std::fs::read(&bin).map_err(|e| format!("{}: {e}", bin.display()))?;
    let frame = rp_loadproto::frame(&payload);
    let args: Vec<String> = usb_args(3).into();
    let extra: Vec<&str> = args.iter().map(String::as_str).collect();
    let relay = || -> Result<(), String> {
        let mut s = usb_connect(3)?;
        usb_read_until(&mut s, "RPLOAD1 READY", 20)?;
        s.write_all(&frame).map_err(|e| e.to_string())?;
        // Twice, as when LegacySync restarts or the port comes back: the
        // image is left unanswered past its link's 4 s between them.
        let deadline = Instant::now() + Duration::from_secs(150);
        let mut s = s;
        let pings = AtomicU32::new(0);
        for want in [5, 10] {
            let mut cable = EmuCable(s, &AtomicU64::new(0));
            // (the image's port opens a while after it starts: a silence is
            // asked again, as LegacySync does)
            loop {
                let end = talk::talk(
                    &mut cable,
                    &talk::Talk {
                        asked: std::sync::Arc::new(Says),
                        aside: &|| pings.load(Ordering::SeqCst) >= want,
                        command: &|| None,
                        heard: &|| {
                            pings.fetch_add(1, Ordering::SeqCst);
                        },
                        far: &pipe::Internet,
                        wait: talk::Talk::WAIT,
                    },
                );
                match end {
                    End::Aside => break,
                    End::Quiet if Instant::now() < deadline => {}
                    e => {
                        return Err(format!(
                            "dock clock: {} question(s), then {e:?} (the image's port never opened?)",
                            pings.load(Ordering::SeqCst)
                        ));
                    }
                }
            }
            s = cable.0;
            if want == 5 {
                std::thread::sleep(Duration::from_secs(6));
            }
        }
        let pings = pings.into_inner();
        // Back to the loader as `cargo xtask home` asks (rp_today:link:HOME),
        // which sends the image's run log.
        s.write_all(b"RPCMD HOME\n").map_err(|e| e.to_string())?;
        let log = usb_read_until(&mut s, "RPL END", 90)?;
        let Some(text) = log
            .lines()
            .find(|l| l.contains("clock: the PC's time over the dock link"))
        else {
            return Err(format!(
                "dock clock: {pings} question(s) answered with the PC's time and no clock line in the run log:\n{log}"
            ));
        };
        // Ours (the build's local clock, no card) against the PC's local
        // 2030: years behind. The image's build and xtask's may be hours
        // apart: two days' leeway, still telling a taken time from any
        // other number.
        let off = text
            .rsplit("ours was ")
            .next()
            .and_then(|r| r.split(' ').next())
            .and_then(|n| n.parse::<i64>().ok())
            .ok_or_else(|| format!("dock clock: no offset in `{text}`"))?;
        let (utc, local) = rp_today::build_minutes();
        let want = (utc + i64::from(local)) * 60 - (PC_UTC + i64::from(PC_OFFSET) * 60);
        if (off - want).abs() > 2 * 86_400 {
            return Err(format!(
                "dock clock: ours was {off} s off, the build's clock against the PC's is {want} s: `{text}`"
            ));
        }
        eprintln!("    dock clock OK: the PC's time taken over the link, ours was {off} s off");
        Ok(())
    };
    boot(
        root,
        &Boot {
            image: &loader,
            marker: LOADER_MARKER,
            screenshot: None,
            sd_image: None,
            steps: &[],
            extra: &extra,
            input: None,
            during: Some(&relay),
            then: None,
            timeout: Duration::from_secs(240),
        },
    )
    .map(|_| ())
}
