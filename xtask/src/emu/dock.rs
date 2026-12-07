//! The dock link from the PC's side (R572): rp-today over the emulated
//! cable with a relay answering its pings.

#[allow(clippy::wildcard_imports)]
use super::*;

/// The PC's time the emulated relay gives (2030-03-17 17:46:40 UTC, far
/// from any build's clock) and its local offset (UTC-6, the owner's).
const PC_UTC: i64 = 1_900_000_000;
const PC_OFFSET: i32 = -360;

/// `cargo xtask emu-dock-clock`: rp-today started over the emulated cable,
/// a relay on the PC's end answering every `RPNET PING` as
/// `xtask relay-start` does (`RPNET 200 0 <UTC seconds> <minutes>`, R564),
/// with a time years from the image's own clock. The image must take it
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
        let answer = format!("RPNET 200 0 {PC_UTC} {PC_OFFSET}\n");
        // The relay's loop: a line at a time, every ping answered and every
        // other question refused, until five pings were answered (the image
        // takes the time from the first it hears while its clock is off).
        let deadline = Instant::now() + Duration::from_secs(150);
        let (mut line, mut pings) = (Vec::new(), 0u32);
        let mut buf = [0u8; 512];
        while pings < 5 {
            if Instant::now() > deadline {
                return Err(format!(
                    "dock clock: only {pings} ping(s) in 150 s (the image's port never opened?)"
                ));
            }
            let n = match s.read(&mut buf) {
                Ok(0) => return Err("dock clock: the emulated cable closed".into()),
                Ok(n) => n,
                Err(e)
                    if matches!(
                        e.kind(),
                        std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                    ) =>
                {
                    continue;
                }
                Err(e) => return Err(format!("dock clock: {e}")),
            };
            for &b in &buf[..n] {
                if b != b'\n' {
                    line.push(b);
                    continue;
                }
                let text = String::from_utf8_lossy(&line).into_owned();
                line.clear();
                if text.trim_end() == "RPNET PING" {
                    pings += 1;
                    s.write_all(answer.as_bytes()).map_err(|e| e.to_string())?;
                } else if text.starts_with("RPNET ") {
                    // As the relay refuses what it can't answer (no
                    // settings kept, no internet here): the image is never
                    // left waiting and goes back to pinging.
                    s.write_all(b"RPNET 404 0\n").map_err(|e| e.to_string())?;
                }
            }
        }
        // Back to the loader as `cargo xtask home` asks (rp_today::link::HOME),
        // which sends the image's run log.
        s.write_all(b"RPCMD HOME\n").map_err(|e| e.to_string())?;
        let log = usb_read_until(&mut s, "RPL END", 90)?;
        let Some(text) = log
            .lines()
            .find(|l| l.contains("clock: the PC's time over the dock link"))
        else {
            return Err(format!(
                "dock clock: {pings} ping(s) answered with the PC's time and no clock line in the run log:\n{log}"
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
