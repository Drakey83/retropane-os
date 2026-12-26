//! Emulator screenshots: capture via QEMU's monitor, and check them against
//! the bring-up boot screen (test pattern plus boot log).

use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::Path;
use std::time::{Duration, Instant};

use rp_drv_mbx_display::{console, pattern};

/// `text` without terminal control sequences (`ESC [ ... letter`) and
/// carriage returns, which the monitor's line editor sends.
fn strip_terminal(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\u{1b}' => {
                if chars.peek() == Some(&'[') {
                    chars.next();
                    for n in chars.by_ref() {
                        if n.is_ascii_alphabetic() {
                            break;
                        }
                    }
                }
            }
            '\r' => {}
            _ => out.push(c),
        }
    }
    out
}

#[test]
fn terminal_sequences_are_stripped() {
    assert_eq!(
        strip_terminal("qom-get x\u{1b}[K\r\n19\r\n(qemu) "),
        "qom-get x\n19\n(qemu) "
    );
}

/// A connection to QEMU's human monitor.
pub struct Monitor {
    stream: TcpStream,
}

impl Monitor {
    /// Connects to the monitor on local `port`, retrying while QEMU starts.
    pub fn connect(port: u16) -> Result<Self, String> {
        let deadline = Instant::now() + Duration::from_secs(10);
        let mut stream = loop {
            match TcpStream::connect(("127.0.0.1", port)) {
                Ok(s) => break s,
                Err(e) if Instant::now() > deadline => {
                    return Err(format!("can't reach QEMU monitor on port {port}: {e}"));
                }
                Err(_) => std::thread::sleep(Duration::from_millis(100)),
            }
        };
        stream
            .set_read_timeout(Some(Duration::from_millis(300)))
            .map_err(|e| e.to_string())?;
        let mut banner = [0u8; 512];
        let _ = stream.read(&mut banner);
        Ok(Self { stream })
    }

    /// Sends one monitor command and waits until QEMU has run it (its next
    /// prompt): a command sent and its connection dropped at once can be
    /// lost (quality audit C62: the release's Windows build never pressed
    /// the key that returns `rp-mbx` to the loader).
    pub fn command(&mut self, cmd: &str) -> Result<(), String> {
        self.query(cmd).map(drop)
    }

    /// Sends a command and returns what QEMU printed before its next prompt.
    pub fn query(&mut self, cmd: &str) -> Result<String, String> {
        // Drop anything still pending, without waiting: a blocking read
        // here waited out the 300 ms timeout on every query, so a guest
        // clock read cost 390 ms and a 150 ms tap polled that way became
        // Classic's tap-and-hold (emu-game, 2026-12-04, measured).
        let mut sink = [0u8; 1024];
        self.stream
            .set_nonblocking(true)
            .map_err(|e| e.to_string())?;
        while matches!(self.stream.read(&mut sink), Ok(n) if n > 0) {}
        self.stream
            .set_nonblocking(false)
            .map_err(|e| e.to_string())?;
        writeln!(self.stream, "{cmd}").map_err(|e| e.to_string())?;
        // 5 s; `RP_MONITOR_SECS` longer, to tell a slow guest (QEMU's
        // main loop starved under `-icount`) from a frozen one
        let secs = std::env::var("RP_MONITOR_SECS")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(5);
        let deadline = Instant::now() + Duration::from_secs(secs);
        let mut got = Vec::new();
        let mut buf = [0u8; 512];
        while Instant::now() < deadline {
            if let Ok(n) = self.stream.read(&mut buf)
                && n > 0
            {
                got.extend_from_slice(&buf[..n]);
                let text = strip_terminal(&String::from_utf8_lossy(&got));
                // The echo, the answer, then a fresh prompt.
                if let Some((_, rest)) = text.rsplit_once(cmd)
                    && let Some((answer, _)) = rest.split_once("(qemu)")
                {
                    return Ok(answer.trim().to_string());
                }
            }
        }
        Err(format!("monitor: no answer to `{cmd}`"))
    }

    /// Screenshots the 2700G console to `guest_path` (as QEMU sees it) and
    /// waits for the file to appear completely at `host_path`, whose folder
    /// is created first (QEMU can't). QEMU's own complaint, if it has one,
    /// is the error: it used to be dropped, leaving only "no screenshot".
    pub fn screendump(&mut self, guest_path: &str, host_path: &Path) -> Result<(), String> {
        if let Some(dir) = host_path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        }
        // A monitor too busy to answer in time (a loaded host) isn't an
        // error by itself: the file below decides.
        let answer = self.query(&format!("screendump {guest_path} mbx2700g"));
        if let Some(complaint) = answer.as_deref().ok().and_then(screendump_error) {
            return Err(format!("QEMU screendump {guest_path}: {complaint}"));
        }
        let deadline = Instant::now() + Duration::from_secs(10);
        while Instant::now() < deadline {
            if let Ok(meta) = std::fs::metadata(host_path)
                && meta.len() > 0
            {
                // Give QEMU a moment to finish writing, then check it's complete.
                std::thread::sleep(Duration::from_millis(200));
                if std::fs::metadata(host_path).is_ok_and(|m| m.len() == meta.len()) {
                    return Ok(());
                }
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        Err(match answer {
            Ok(_) => format!("no screenshot at {}", host_path.display()),
            Err(e) => format!("no screenshot at {} ({e})", host_path.display()),
        })
    }
}

/// QEMU's reply to `screendump`: nothing when it worked, else its
/// complaint (a folder it can't write, an unknown device).
fn screendump_error(answer: &str) -> Option<&str> {
    let answer = answer.trim();
    (!answer.is_empty()).then_some(answer)
}

/// Against a stand-in monitor that refuses, as QEMU does for a folder it
/// can't write: the folder is made first, and QEMU's words are the error.
#[test]
fn screendump_makes_the_folder_and_reports_qemu() {
    use std::net::TcpListener;
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let port = listener.local_addr().expect("addr").port();
    let fake = std::thread::spawn(move || {
        let (mut s, _) = listener.accept().expect("accept");
        s.write_all(b"QEMU 10 monitor\r\n(qemu) ").expect("banner");
        let mut line = Vec::new();
        let mut b = [0u8; 1];
        while s.read(&mut b).is_ok_and(|n| n == 1) && b[0] != b'\n' {
            line.push(b[0]);
        }
        let cmd = String::from_utf8_lossy(&line).trim().to_string();
        let reply = format!("{cmd}\r\nCould not open 'x.ppm': Permission denied\r\n(qemu) ");
        s.write_all(reply.as_bytes()).expect("reply");
        std::thread::sleep(Duration::from_millis(500));
    });
    let dir = std::env::temp_dir().join(format!("rp-screendump-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let shot = dir.join("deeper").join("x.ppm");
    let mut mon = Monitor::connect(port).expect("connect");
    let err = mon.screendump("x.ppm", &shot).expect_err("refused");
    assert!(err.contains("Permission denied"), "{err}");
    assert!(shot.parent().expect("dir").is_dir());
    fake.join().expect("fake monitor");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn screendump_complaints_are_errors() {
    assert_eq!(screendump_error(""), None);
    assert_eq!(screendump_error("\n"), None);
    let e = "Could not open '/mnt/c/x/target/emulator/a.ppm': No such file or directory";
    assert_eq!(screendump_error(&format!("{e}\n")), Some(e));
}

/// A connection to QEMU's machine protocol (QMP), for absolute pointer input.
pub struct Qmp {
    stream: TcpStream,
}

impl Qmp {
    /// Connects to QMP on local `port` and leaves capabilities negotiation mode.
    pub fn connect(port: u16) -> Result<Self, String> {
        let deadline = Instant::now() + Duration::from_secs(10);
        let stream = loop {
            match TcpStream::connect(("127.0.0.1", port)) {
                Ok(s) => break s,
                Err(e) if Instant::now() > deadline => {
                    return Err(format!("can't reach QMP on port {port}: {e}"));
                }
                Err(_) => std::thread::sleep(Duration::from_millis(100)),
            }
        };
        stream
            .set_read_timeout(Some(Duration::from_millis(500)))
            .map_err(|e| e.to_string())?;
        let mut q = Self { stream };
        q.read_reply()?; // greeting
        q.execute(&serde_json::json!({ "execute": "qmp_capabilities" }))?;
        Ok(q)
    }

    fn read_reply(&mut self) -> Result<String, String> {
        let mut buf = [0u8; 4096];
        let n = self
            .stream
            .read(&mut buf)
            .map_err(|e| format!("QMP read: {e}"))?;
        Ok(String::from_utf8_lossy(&buf[..n]).into_owned())
    }

    /// Sends a command and checks QEMU didn't report an error.
    pub fn execute(&mut self, cmd: &serde_json::Value) -> Result<(), String> {
        writeln!(self.stream, "{cmd}").map_err(|e| e.to_string())?;
        let reply = self.read_reply()?;
        if reply.contains("\"error\"") {
            return Err(format!("QMP error: {reply}"));
        }
        Ok(())
    }

    /// A key down or up by QEMU key code (`"f4"`: the Home button), so a
    /// caller can hold it for the guest's own time rather than `sendkey`'s
    /// fixed wall-clock hold (missed under load, 2026-10-18).
    pub fn key(&mut self, qcode: &str, down: bool) -> Result<(), String> {
        self.execute(&serde_json::json!({
            "execute": "input-send-event",
            "arguments": { "events": [{
                "type": "key",
                "data": { "down": down, "key": { "type": "qcode", "data": qcode } }
            }] }
        }))
    }

    /// A key tapped by QEMU itself: `ms` of the guest's own time down, then
    /// as long up before the next (its input queue's timer is on the virtual
    /// clock), however slow the PC's round trips are. Answers at once; taps
    /// sent meanwhile wait their turn.
    pub fn tap_key(&mut self, qcode: &str, ms: u32) -> Result<(), String> {
        self.execute(&serde_json::json!({
            "execute": "send-key",
            "arguments": {
                "keys": [{ "type": "qcode", "data": qcode }],
                "hold-time": ms
            }
        }))
    }

    /// Stylus down at absolute pointer position `(x, y)` (0..0x7FFF), or up.
    pub fn touch(&mut self, at: Option<(u32, u32)>) -> Result<(), String> {
        let mut events = Vec::new();
        if let Some((x, y)) = at {
            events.push(serde_json::json!({ "type": "abs", "data": { "axis": "x", "value": x } }));
            events.push(serde_json::json!({ "type": "abs", "data": { "axis": "y", "value": y } }));
        }
        events.push(serde_json::json!({
            "type": "btn",
            "data": { "down": at.is_some(), "button": "left" }
        }));
        self.execute(&serde_json::json!({
            "execute": "input-send-event",
            "arguments": { "events": events }
        }))
    }
}

/// A decoded binary PPM (P6, 8-bit).
#[derive(Debug)]
pub struct Image {
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
    /// RGB triples, row-major.
    pub rgb: Vec<u8>,
}

/// Parses a binary PPM.
pub fn parse_ppm(data: &[u8]) -> Result<Image, String> {
    let mut fields = Vec::new();
    let mut pos = 0;
    while fields.len() < 4 {
        while pos < data.len() && data[pos].is_ascii_whitespace() {
            pos += 1;
        }
        if data.get(pos) == Some(&b'#') {
            while pos < data.len() && data[pos] != b'\n' {
                pos += 1;
            }
            continue;
        }
        let start = pos;
        while pos < data.len() && !data[pos].is_ascii_whitespace() {
            pos += 1;
        }
        if start == pos {
            return Err("truncated PPM header".into());
        }
        fields.push(String::from_utf8_lossy(&data[start..pos]).into_owned());
    }
    pos += 1; // single whitespace before pixel data
    if fields[0] != "P6" || fields[3] != "255" {
        return Err(format!("unsupported PPM ({} max {})", fields[0], fields[3]));
    }
    let width: u32 = fields[1].parse().map_err(|_| "bad PPM width")?;
    let height: u32 = fields[2].parse().map_err(|_| "bad PPM height")?;
    let len = (width * height * 3) as usize;
    let rgb = data
        .get(pos..pos + len)
        .ok_or("PPM pixel data truncated")?
        .to_vec();
    Ok(Image { width, height, rgb })
}

/// Checks a bring-up screenshot at 480 × 640: the test pattern
/// ([`pattern::rgb`]) everywhere outside the boot log box
/// ([`console::BOOT_LOG`]), and inside it the log's background with some text
/// drawn on it. Allows for RGB565 quantisation (up to 8 per channel).
pub fn check_boot_screen(ppm: &[u8]) -> Result<(), String> {
    let img = parse_ppm(ppm)?;
    if (img.width, img.height) != (480, 640) {
        return Err(format!(
            "screen is {}x{}, expected 480x640",
            img.width, img.height
        ));
    }
    let (lx, ly, lw, lh) = console::BOOT_LOG;
    let in_log = |x: u32, y: u32| {
        (lx..lx + lw).contains(&(x as usize)) && (ly..ly + lh).contains(&(y as usize))
    };
    let close = |want: (u8, u8, u8), got: &[u8]| {
        want.0.abs_diff(got[0]) <= 8 && want.1.abs_diff(got[1]) <= 8 && want.2.abs_diff(got[2]) <= 8
    };
    let (fg, bg) = console::BOOT_LOG_COLORS;
    let (fg, bg) = (from_rgb565(fg), from_rgb565(bg));
    let mut bad = Vec::new();
    let (mut ink, mut paper) = (0usize, 0usize);
    for y in 0..img.height {
        for x in 0..img.width {
            let i = ((y * img.width + x) * 3) as usize;
            let got = &img.rgb[i..i + 3];
            if in_log(x, y) {
                if close(fg, got) {
                    ink += 1;
                } else if close(bg, got) {
                    paper += 1;
                } else {
                    bad.push((x, y, bg, (got[0], got[1], got[2])));
                }
                continue;
            }
            let want = pattern::rgb(x, y, img.width, img.height);
            if !close(want, got) {
                bad.push((x, y, want, (got[0], got[1], got[2])));
            }
        }
    }
    if let Some(&(x, y, want, got)) = bad.first() {
        return Err(format!(
            "{} pixels are wrong; first at ({x},{y}): expected {want:?}, got {got:?}",
            bad.len()
        ));
    }
    // A few lines of 5x7 text at scale 2 is thousands of ink pixels.
    if ink < 1000 || paper < ink {
        return Err(format!(
            "boot log looks wrong: {ink} text pixels, {paper} background pixels"
        ));
    }
    Ok(())
}

/// Checks a text screen (the probe report): 480 × 640, mostly black
/// background with a few thousand white text pixels and nothing else.
pub fn check_text_screen(ppm: &[u8]) -> Result<(), String> {
    let img = parse_ppm(ppm)?;
    if (img.width, img.height) != (480, 640) {
        return Err(format!(
            "screen is {}x{}, expected 480x640",
            img.width, img.height
        ));
    }
    let (mut white, mut black, mut other) = (0usize, 0usize, 0usize);
    for px in img.rgb.as_chunks::<3>().0 {
        match (px[0], px[1], px[2]) {
            (r, g, b) if r >= 0xF0 && g >= 0xF0 && b >= 0xF0 => white += 1,
            (0, 0, 0) => black += 1,
            _ => other += 1,
        }
    }
    if other > 0 || white < 5000 || black < white * 3 {
        return Err(format!(
            "report screen looks wrong: {white} text, {black} background, {other} other pixels"
        ));
    }
    Ok(())
}

/// The test runner's panel (ports/runner/src/panel.rs): its colours as
/// RGB 5-6-5 (background, text, the step, the note) and the rows of its
/// title, its step line and its clock.
const PANEL_COLOURS: [u16; 4] = [0x0886, 0xE73C, 0xFFE0, 0x07FF];
const PANEL_TITLE_ROWS: (u32, u32) = (8, 64);
const PANEL_STEP_ROWS: (u32, u32) = (72, 112);
const PANEL_CLOCK_ROWS: (u32, u32) = (440, 480);

/// Checks a screenshot of the test runner's panel at 480 x 640: nothing
/// but the panel's four colours, mostly background, with text in its
/// title, its step line (in the step's colour: `STEP n of m` or
/// `FINISHED`) and its clock. A blank screen, a screen left as another
/// program drew it, or a panel with no step fails.
pub fn check_panel_screen(ppm: &[u8]) -> Result<(), String> {
    let img = parse_ppm(ppm)?;
    if (img.width, img.height) != (480, 640) {
        return Err(format!(
            "screen is {}x{}, expected 480x640",
            img.width, img.height
        ));
    }
    let colours = PANEL_COLOURS.map(from_rgb565);
    let (mut title, mut step, mut clock, mut paper) = (0usize, 0usize, 0usize, 0usize);
    for (i, px) in img.rgb.as_chunks::<3>().0.iter().enumerate() {
        let (x, y) = (i as u32 % img.width, i as u32 / img.width);
        let Some(which) = colours
            .iter()
            .position(|c| *c == (px[0] & 0xF8, px[1] & 0xFC, px[2] & 0xF8))
        else {
            return Err(format!(
                "the runner's panel: a pixel at ({x}, {y}) is none of its colours ({px:?})"
            ));
        };
        let within = |rows: (u32, u32)| (rows.0..rows.1).contains(&y);
        match which {
            0 => paper += 1,
            1 if within(PANEL_TITLE_ROWS) => title += 1,
            1 if within(PANEL_CLOCK_ROWS) => clock += 1,
            2 if within(PANEL_STEP_ROWS) => step += 1,
            _ => {}
        }
    }
    if title < 500 || step < 500 || clock < 300 || paper < 480 * 640 / 2 {
        return Err(format!(
            "the runner's panel looks wrong: {title} title, {step} step and {clock} clock pixels, {paper} of background"
        ));
    }
    Ok(())
}

#[test]
fn the_runners_panel_is_told_from_other_screens() {
    let colour = |c: u16| {
        let (r, g, b) = from_rgb565(c);
        [r, g, b]
    };
    let screen = |fill: u16, marks: &[((u32, u32), u16)]| {
        let mut ppm = b"P6\n480 640\n255\n".to_vec();
        for y in 0..640u32 {
            for x in 0..480u32 {
                let c = marks
                    .iter()
                    .find(|(rows, _)| (rows.0..rows.1).contains(&y) && x < 100 && y % 2 == 0)
                    .map_or(fill, |(_, c)| *c);
                ppm.extend_from_slice(&colour(c));
            }
        }
        ppm
    };
    let [bg, fg, loud, cool] = PANEL_COLOURS;
    let panel = [
        (PANEL_TITLE_ROWS, fg),
        (PANEL_STEP_ROWS, loud),
        ((328, 400), cool),
        (PANEL_CLOCK_ROWS, fg),
    ];
    check_panel_screen(&screen(bg, &panel)).expect("the panel");
    // Blank, no step, the step in the wrong colour, another program's
    // screen (black, white text).
    assert!(check_panel_screen(&screen(bg, &[])).is_err());
    assert!(check_panel_screen(&screen(bg, &[panel[0], panel[3]])).is_err());
    let plain_step = [panel[0], (PANEL_STEP_ROWS, fg), panel[3]];
    assert!(check_panel_screen(&screen(bg, &plain_step)).is_err());
    assert!(check_panel_screen(&screen(0x0000, &[(PANEL_TITLE_ROWS, 0xFFFF)])).is_err());
    assert!(check_panel_screen(b"P6\n4 4\n255\n").is_err());
}

/// Expands RGB565 to 8 bits per channel (low bits zero, as QEMU's
/// screendump produces).
fn from_rgb565(c: u16) -> (u8, u8, u8) {
    (
        ((c >> 11) << 3) as u8,
        (((c >> 5) & 0x3F) << 2) as u8,
        ((c & 0x1F) << 3) as u8,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ppm(w: u32, h: u32, f: impl Fn(u32, u32) -> (u8, u8, u8)) -> Vec<u8> {
        let mut out = format!("P6\n# test\n{w} {h}\n255\n").into_bytes();
        for y in 0..h {
            for x in 0..w {
                let (r, g, b) = f(x, y);
                out.extend([r, g, b]);
            }
        }
        out
    }

    /// The screen a bring-up image draws, rendered on the host with the same
    /// drivers, then quantised the way QEMU's screendump reports it.
    fn boot_screen(text: &str) -> Vec<u8> {
        use core::fmt::Write;
        let stride = 480 * 2;
        let mut fb = vec![0u8; stride * 640];
        pattern::fill_rgb565(&mut fb, 480, 640, stride);
        let (x, y, w, h) = console::BOOT_LOG;
        let mut con = console::Console::new(
            &mut fb,
            stride,
            (x, y),
            (w, h),
            console::BOOT_LOG_SCALE,
            console::BOOT_LOG_COLORS,
        );
        con.write_str(text).unwrap();
        ppm(480, 640, |x, y| {
            let i = (y as usize) * stride + (x as usize) * 2;
            from_rgb565(u16::from_le_bytes([fb[i], fb[i + 1]]))
        })
    }

    #[test]
    fn accepts_the_boot_screen() {
        check_boot_screen(&boot_screen(
            "RetroPane 26\nDisplay: 480x640\nSD: SD card\n",
        ))
        .unwrap();
    }

    #[test]
    fn rejects_an_empty_boot_log() {
        let err = check_boot_screen(&boot_screen("")).unwrap_err();
        assert!(err.contains("boot log"), "{err}");
    }

    #[test]
    fn rejects_a_black_screen() {
        let err = check_boot_screen(&ppm(480, 640, |_, _| (0, 0, 0))).unwrap_err();
        assert!(err.contains("wrong"), "{err}");
    }

    #[test]
    fn rejects_wrong_size() {
        assert!(check_boot_screen(&ppm(640, 480, |_, _| (0, 0, 0))).is_err());
    }

    #[test]
    fn rejects_truncated_ppm() {
        assert!(parse_ppm(b"P6\n4 4\n255\n\x00\x00").is_err());
        assert!(parse_ppm(b"P5\n1 1\n255\n\x00").is_err());
    }
}
