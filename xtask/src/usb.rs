//! The PC side of the USB link (ADR-0012), through Windows' built-in serial
//! driver:
//!
//! - `cargo xtask usb`: with the USB link test (`rp-usb`) running, finds the
//!   COM port by RetroPane's USB IDs, opens it with DTR set (which makes the
//!   device send its banner), sends a line and checks it comes back.
//! - `cargo xtask load <image>`: with the resident loader (`rp-loader`)
//!   running, sends an image (an image name such as `rp-probe`, built first,
//!   or a `.bin` file) and waits for the loader's reply.
//!
//! PowerShell's `System.IO.Ports.SerialPort` does the port handling, so no
//! extra crates are needed; the script is passed base64-encoded (UTF-16LE,
//! as `-EncodedCommand` expects) so no quoting can break it.

use std::path::Path;
use std::process::Command;

/// Must match `rp_drv_pxa_udc::usb::{VENDOR_ID, PRODUCT_ID}`.
const VID_PID: &str = "VID_1209&PID_0001";
/// The running OS with both cards beside its port (ADR-0037): never the
/// loader, which keeps [`VID_PID`].
const VID_PID_CARDS: &str = "VID_1209&PID_0002";
/// Must match `rp_usb::BANNER` (without the line ending).
const BANNER: &str = "RetroPane 26 USB console OK";
/// The line sent for the echo check.
const PROBE: &str = "RetroPane echo test 26";
/// The scheduled task that restarts the Axim's USB device entry with admin
/// rights (`cargo xtask load --setup` creates it once). The X51v's D+
/// pull-up is a fixed resistor (docs/hw/udc.md), so the PC never notices
/// the device leaving and returning; restarting its device entry makes
/// Windows enumerate it afresh, which a cable replug otherwise did.
const RESTART_TASK: &str = "RetroPane USB restart";

/// Finds and opens the port (prints `PORT COMn`, or `NOPORT` and exits).
pub(crate) fn open_port_script() -> String {
    open_port()
}

fn open_port() -> String {
    format!(
        r#"$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
$dev = Get-CimInstance Win32_PnPEntity | Where-Object {{ $_.PNPDeviceID -like 'USB\{VID_PID}*' -and $_.Name -match '\(COM\d+\)' }} | Select-Object -First 1
if (-not $dev) {{ 'NOPORT'; exit 0 }}
$port = [regex]::Match($dev.Name, 'COM\d+').Value
"PORT $port"
$sp = New-Object System.IO.Ports.SerialPort $port, 115200
# Windows can take a moment to release the port after the previous
# command closed it (seen as a script dying right after PORT): retry.
function Open-Port {{
    for ($i = 0; $i -lt 20; $i++) {{
        try {{ $sp.Open(); return }} catch {{ Start-Sleep -Milliseconds 250 }}
    }}
    $sp.Open()
}}
"#
    )
}

fn script() -> String {
    open_port()
        + &format!(
            r#"$sp.DtrEnable = $true
$sp.RtsEnable = $true
$sp.ReadTimeout = 3000
$sp.NewLine = "`r`n"
Open-Port
try {{ "BANNER " + $sp.ReadLine() }} catch {{ 'NOBANNER' }}
$sp.WriteLine('{PROBE}')
try {{ "ECHO " + $sp.ReadLine() }} catch {{ 'NOECHO' }}
$sp.Close()
"#
        )
}

#[cfg(test)]
fn load_script(frame: &Path) -> String {
    load_script_opts(frame, true, 1, None)
}

/// [`load_script`], or with `wait_log` false only the send and the
/// loader's reply (for [`start`]). `frames`: control frames before the
/// image in the same send (the card log's `name`) each get their own
/// reply first (`EARLY`); the image's is the last. `relay`: a file that
/// exists while the dock's relay runs; the wait for the log leaves the
/// port alone then (the image's port has the loader's USB ID: opened and
/// held by this wait, the relay was refused all run, no station, the run
/// of 2026-11-01).
fn load_script_opts(frame: &Path, wait_log: bool, frames: usize, relay: Option<&Path>) -> String {
    let log_wait = log_wait_secs();
    let relay_up = relay.map_or_else(
        || "$false".to_string(),
        |f| {
            format!(
                "(Test-Path -LiteralPath '{}')",
                f.display().to_string().replace('\'', "''")
            )
        },
    );
    // The image sent: the relay may restart the device entry from now on
    // (`relay_wait`), never under the send.
    let mark_sent = relay.map_or_else(String::new, |f| {
        format!(
            "New-Item -ItemType File -Force -Path '{}' | Out-Null\n",
            f.with_file_name("image-sent")
                .display()
                .to_string()
                .replace('\'', "''")
        )
    });
    let path = frame.display().to_string().replace('\'', "''");
    let stop = if wait_log { "" } else { "exit 0\n" };
    let early = frames.saturating_sub(1);
    let kick = kick_task();
    open_port()
        + &format!(
            r#"$bytes = [System.IO.File]::ReadAllBytes('{path}')
$sp.DtrEnable = $true
$sp.RtsEnable = $true
$sp.ReadTimeout = 5000
$sp.WriteTimeout = 20000
$sp.NewLine = "`r`n"
Open-Port
$sp.DiscardInBuffer()
$sp.Write($bytes, 0, $bytes.Length)
"SENT " + $bytes.Length
$deadline = (Get-Date).AddSeconds(10)
$reply = ''
$early = {early}
while ((Get-Date) -lt $deadline) {{
    try {{ $l = $sp.ReadLine() }} catch {{ break }}
    if ($l -match '^RPL (OK|ERR)') {{
        if ($early -gt 0) {{ $early -= 1; "EARLY " + $l; continue }}
        $reply = $l; "REPLY " + $l; break
    }}
}}
try {{ $sp.Close() }} catch {{ }}
if ($reply -like 'RPL ERR*') {{ exit 0 }}
{mark_sent}{stop}# No reply read is normal too: the device disconnects to run the image
# within half a second of saying OK, and the port may go away first.
# The device disconnects to run the image. If the image returns to the
# loader, it reconnects and sends the run log: reopen the port and read it.
    $deadline = (Get-Date).AddSeconds({log_wait})
$done = $false
# The PC doesn't notice the device leaving and returning by itself: every
# few seconds, restart its device entry (admin rights come from the
# scheduled task; without it this is a no-op and a cable replug is needed).
$lastKick = Get-Date
while (-not $done -and (Get-Date) -lt $deadline) {{
    Start-Sleep -Milliseconds 500
    # The relay has the image's port: never opened or restarted here, but
    # the loader's own port (its `MI_` entry) is watched for meanwhile, so
    # an image back at the loader is seen at once (2026-12-15: the
    # decision was four times while the load sat out its whole wait with
    # the relay up).
    $relay = {relay_up}
    if ($relay) {{ $lastKick = Get-Date }}
    elseif (((Get-Date) - $lastKick).TotalSeconds -ge 8) {{
        {kick}
        $lastKick = Get-Date
        Start-Sleep -Milliseconds 2500
    }}
    $dev = Get-CimInstance Win32_PnPEntity | Where-Object {{ $_.PNPDeviceID -like 'USB\{VID_PID}*' -and $_.Name -match '\(COM\d+\)' -and (-not $relay -or ($_.Status -eq 'OK' -and $_.PNPDeviceID -like '*MI_*')) }} | Select-Object -First 1
    if (-not $dev) {{ continue }}
    $port = [regex]::Match($dev.Name, 'COM\d+').Value
    try {{
        $sp = New-Object System.IO.Ports.SerialPort $port, 115200
        $sp.DtrEnable = $true
        $sp.RtsEnable = $true
        $sp.ReadTimeout = 2000
        $sp.NewLine = "`r`n"
        $sp.Open()
    }} catch {{ continue }}
    $inlog = $false
    $sp.NewLine = "`n"
    while ((Get-Date) -lt $deadline) {{
        try {{ $l = $sp.ReadLine().TrimEnd("`r") }}
        catch [System.TimeoutException] {{ continue }}
        catch {{ break }}
        if ($l -eq 'RPL LOG') {{ $inlog = $true; continue }}
        if (-not $inlog -and $l -eq 'RPLOAD1 READY') {{ 'RESTARTED'; $done = $true; break }}
        if ($l -eq 'RPL END') {{ 'LOGEND'; $done = $true; break }}
        if ($inlog) {{ 'LOG ' + $l }}
    }}
    try {{ $sp.Close() }} catch {{ }}
}}
"#
        )
}

/// Times a frame the loader got short is sent again (quality audit C7,
/// R44: five times since 2026-10-18 one 64-byte USB packet of a frame never
/// arrived; each manual retry passed).
const SHORT_FRAME_RETRIES: u32 = 2;

/// The loader's reply to a frame that stopped arriving: it wrote nothing,
/// so sending the frame again is safe (the loader resets its receiver).
fn short_frame(reply: &str) -> bool {
    reply.starts_with("RPL ERR timeout: ") && reply.contains(" bytes, then nothing for ")
}

/// Sends a file frame and reads the loader's reply (the loader stays up, so
/// no reconnect dance; a card write and its read-back take a few seconds).
fn put_script(frame: &Path) -> String {
    let path = frame.display().to_string().replace('\'', "''");
    open_port()
        + &format!(
            r#"$bytes = [System.IO.File]::ReadAllBytes('{path}')
$sp.DtrEnable = $true
$sp.RtsEnable = $true
$sp.ReadTimeout = 5000
$sp.WriteTimeout = 30000
$sp.NewLine = "`r`n"
Open-Port
# A loader holding a run log sends it by itself when the port opens: pass
# it on (EARLY/PUSHED lines, kept by the PC side), never discard it.
Start-Sleep -Milliseconds 300
foreach ($e in ($sp.ReadExisting() -split "`r`n")) {{ if ($e) {{ "EARLY " + $e }} }}
$sp.Write($bytes, 0, $bytes.Length)
"SENT " + $bytes.Length
$deadline = (Get-Date).AddSeconds({PUT_WAIT_SECS})
$pushed = $false
while ((Get-Date) -lt $deadline) {{
    try {{ $l = $sp.ReadLine() }} catch [System.TimeoutException] {{ continue }} catch {{ break }}
    if ($l -eq 'RPL LOG') {{ $pushed = $true; "PUSHED RPL LOG"; continue }}
    if ($pushed) {{ "PUSHED " + $l; if ($l -eq 'RPL END') {{ $pushed = $false }}; continue }}
    if ($l -match '^RPL (OK|ERR)') {{ "REPLY " + $l; break }}
}}
try {{ $sp.Close() }} catch {{ }}
"#
        )
}

/// Like [`put_script`], but also passes on every `RPD ` data line before
/// the reply (listings, files).
fn query_script(frame: &Path) -> String {
    put_script(frame).replace(
        "    if ($l -match '^RPL (OK|ERR)') {",
        "    if ($l -like 'RPD *') { $l; continue }\n    if ($l -match '^RPL (OK|ERR)') {",
    )
}

/// `command` as a control frame, refused here when it is longer than the
/// loader takes (`COMMAND_MAX`): the loader would answer only "bad
/// command" (2026-10-23: `get rp-wmprobe/rp-wm-baseline.txt`, 33 bytes).
fn control_frame_checked(command: &str) -> Result<Vec<u8>, String> {
    if command.len() > rp_loadproto::COMMAND_MAX {
        return Err(format!(
            "`{command}` is {} bytes; the loader takes commands of at most {} (a shorter path, or the file's 8.3 short name)",
            command.len(),
            rp_loadproto::COMMAND_MAX
        ));
    }
    Ok(rp_loadproto::control_frame(command))
}

/// Sends a control command; returns its `RPD` data lines (without the
/// prefix) and the reply after `RPL OK `.
pub fn query(root: &Path, command: &str) -> Result<(Vec<String>, String), String> {
    let out = root.join("target/load");
    std::fs::create_dir_all(&out).map_err(|e| format!("{}: {e}", out.display()))?;
    let frame = out.join("query.frame");
    std::fs::write(&frame, control_frame_checked(command)?)
        .map_err(|e| format!("{}: {e}", frame.display()))?;
    let text = run_refinding(&query_script(&frame))?;
    if text.contains("NOPORT") {
        return Err(format!("no RetroPane USB port ({VID_PID}) found"));
    }
    keep_unsent_log(root, &text);
    parse_query(&text, command)
}

/// A run log the loader pushed while a command ran (it sends the last
/// run's log once, when the PC next opens the port: after an image ran with
/// the Axim out of its cradle, or after `load` stopped waiting). Saved to
/// `target/load/pushed-log-<seconds>.txt` and named on the console; before
/// 2026-10-14 such logs were thrown away (rp-today's first GPU run).
fn keep_unsent_log(root: &Path, text: &str) {
    let Some(body) = pushed_log(text) else {
        return;
    };
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let path = root.join(format!("target/load/pushed-log-{secs}.txt"));
    if std::fs::write(&path, body.join("\n") + "\n").is_ok() {
        eprintln!(
            "    the loader sent a waiting run log ({} lines): saved to {}",
            body.len(),
            path.display()
        );
    }
}

/// The lines of a run log pushed into a command's output (`EARLY`/`PUSHED`
/// lines from `RPL LOG` up to `RPL END`).
pub fn pushed_log(text: &str) -> Option<Vec<&str>> {
    let lines: Vec<&str> = text
        .lines()
        .filter_map(|l| {
            let l = l.trim_end();
            l.strip_prefix("EARLY ")
                .or_else(|| l.strip_prefix("PUSHED "))
        })
        .collect();
    let start = lines.iter().position(|l| *l == "RPL LOG")?;
    Some(
        lines[start + 1..]
            .iter()
            .take_while(|l| **l != "RPL END")
            .copied()
            .collect(),
    )
}

#[cfg(test)]
mod pushed_tests {
    #[test]
    fn a_pushed_log_is_kept_and_the_reply_still_found() {
        let text = "EARLY RPL LOG\nEARLY touch to flush: 3 answered\nSENT 20\nPUSHED stack: deepest 1 of 2\nPUSHED RPL END\nREPLY RPL ERR bad command\n";
        assert_eq!(
            super::pushed_log(text),
            Some(vec!["touch to flush: 3 answered", "stack: deepest 1 of 2"])
        );
        assert!(super::parse_query(text, "log").is_err_and(|e| e.contains("bad command")));
        assert_eq!(super::pushed_log("REPLY RPL OK cpld"), None);
    }
}

/// The data lines and the OK reply in a query's output.
pub fn parse_query(text: &str, command: &str) -> Result<(Vec<String>, String), String> {
    let data = text
        .lines()
        .filter_map(|l| l.trim_end().strip_prefix("RPD "))
        .map(str::to_string)
        .collect();
    let reply = text
        .lines()
        .find_map(|l| {
            let l = l.trim_end();
            l.strip_prefix("REPLY ")
                .or_else(|| (l.starts_with("RPL OK") || l.starts_with("RPL ERR")).then_some(l))
        })
        .ok_or("no reply from the loader")?;
    match reply.strip_prefix("RPL OK ") {
        Some(ok) => Ok((data, ok.to_string())),
        None => Err(format!("the loader refused `{command}`: {reply}")),
    }
}

/// A file's base64 lines decoded and checked against the reply's length
/// and CRC (`<n> bytes crc <hex>`).
pub fn decode_file(lines: &[String], reply: &str) -> Result<Vec<u8>, String> {
    let mut data = Vec::new();
    let mut buf = [0u8; rp_loadproto::b64::LINE_BYTES];
    for l in lines {
        let n = rp_loadproto::b64::decode(l.as_bytes(), &mut buf)
            .ok_or_else(|| format!("bad data line from the loader: {l:?}"))?;
        data.extend_from_slice(&buf[..n]);
    }
    let mut words = reply.split_whitespace();
    let len: usize = words
        .next()
        .and_then(|w| w.parse().ok())
        .ok_or("no length in the reply")?;
    let crc = words
        .nth(2)
        .and_then(|w| u32::from_str_radix(w, 16).ok())
        .ok_or("no CRC in the reply")?;
    if data.len() != len || rp_loadproto::crc32(&data) != crc {
        return Err(format!(
            "the file arrived damaged: {} bytes (sent {len}), CRC {:08x} (sent {crc:08x})",
            data.len(),
            rp_loadproto::crc32(&data)
        ));
    }
    Ok(data)
}

/// `cargo xtask ls [folder]`.
pub fn ls(root: &Path, folder: &str) -> Result<(), String> {
    let (entries, reply) = query(root, &format!("ls {folder}"))?;
    for e in &entries {
        let (size, name) = e.split_once(' ').unwrap_or(("?", e));
        if size == "d" {
            println!("{:>12}  {name}/", "");
        } else {
            println!("{size:>12}  {name}");
        }
    }
    eprintln!("    {reply}");
    Ok(())
}

/// `cargo xtask get <file> [local]`: never overwrites a local file.
pub fn get(root: &Path, file: &str, local: Option<&str>) -> Result<(), String> {
    let name = local.unwrap_or_else(|| file.rsplit(['/', '\\']).next().unwrap_or(file));
    let dest = Path::new(name);
    if dest.exists() {
        return Err(format!(
            "{} already exists: name another file to save to",
            dest.display()
        ));
    }
    // The size and digest first (`hash`; an older loader has none: one
    // transfer, as before). A big file then comes in ranges, each CRC
    // checked, none long enough to meet a time limit (R49), and the whole
    // is checked against the loader's SHA-256.
    let Some((size, sha)) = command_reply(root, &format!("hash {file}"))
        .ok()
        .and_then(|r| parse_hash(&r))
    else {
        let (lines, reply) = query(root, &format!("get {file}"))?;
        let data = decode_file(&lines, &reply)?;
        std::fs::write(dest, &data).map_err(|e| format!("{}: {e}", dest.display()))?;
        eprintln!(
            "    {} bytes, CRC checked, saved as {}",
            data.len(),
            dest.display()
        );
        return Ok(());
    };
    let mut data = Vec::with_capacity(size as usize);
    let t0 = std::time::Instant::now();
    while (data.len() as u64) < size {
        let at = data.len() as u64;
        let n = GET_CHUNK.min(size - at);
        let (lines, reply) = query(root, &format!("get @{at}+{n} {file}"))?;
        let piece = decode_file(&lines, &reply)?;
        if piece.len() as u64 != n {
            return Err(format!("{file}: {} bytes at {at}, asked {n}", piece.len()));
        }
        data.extend_from_slice(&piece);
        if size > GET_CHUNK {
            eprintln!("    {} of {size} bytes", data.len());
        }
    }
    let ours = rp_crypto::hex(&rp_crypto::Sha256::digest(&data));
    if ours[..] != *sha.as_bytes() {
        return Err(format!(
            "{file}: the whole file's SHA-256 differs from the card's"
        ));
    }
    std::fs::write(dest, &data).map_err(|e| format!("{}: {e}", dest.display()))?;
    eprintln!(
        "    {} bytes in {:.1} s, every range CRC checked and the whole SHA-256 matched, saved as {}",
        data.len(),
        t0.elapsed().as_secs_f64(),
        dest.display()
    );
    Ok(())
}

/// Bytes a ranged `get` asks for at a time.
const GET_CHUNK: u64 = 4 << 20;

/// `hash`'s reply (`hash <size> bytes crc <crc> sha256 <hex> in <ms> ms`):
/// the size and the SHA-256.
fn parse_hash(reply: &str) -> Option<(u64, String)> {
    let mut w = reply.split_whitespace();
    if w.next()? != "hash" {
        return None;
    }
    let size = w.next()?.parse().ok()?;
    let sha = w.skip_while(|x| *x != "sha256").nth(1)?;
    (sha.len() == 64 && sha.bytes().all(|b| b.is_ascii_hexdigit()))
        .then(|| (size, sha.to_ascii_lowercase()))
}

/// The name a run's card log carries: the image's, without `rp-` (lowercase
/// letters, digits, `-`, `_`; `run` otherwise, as the loader would).
pub fn card_log_name(image: &str) -> String {
    let base = image.rsplit(['/', '\\']).next().unwrap_or(image);
    let base = base.strip_suffix(".bin").unwrap_or(base);
    let name = base
        .strip_prefix("rp-")
        .unwrap_or(base)
        .to_ascii_lowercase();
    if rp_hal_x51v::cardlog::name_ok(name.as_bytes()) {
        name
    } else {
        "run".to_string()
    }
}

/// The card logs listed in `entries` (`ls` lines): (number, file name), of
/// `image` (or any) and `number` (or any).
fn card_logs(entries: &[String], image: Option<&str>, number: Option<u32>) -> Vec<(u32, String)> {
    let mut out = Vec::new();
    for e in entries {
        let Some((size, name)) = e.split_once(' ') else {
            continue;
        };
        if size == "d" {
            continue;
        }
        let Some((who, rest)) = name.rsplit_once('-') else {
            continue;
        };
        let Some(n) = rest
            .strip_suffix(".txt")
            .and_then(|d| d.parse::<u32>().ok())
        else {
            continue;
        };
        if image.is_some_and(|i| i != who) || number.is_some_and(|k| k != n) {
            continue;
        }
        out.push((n, name.to_string()));
    }
    out
}

/// `cargo xtask cardlog [image] [number]`: a run's log kept on the cards
/// as the run went (`rp_hal_x51v::cardlog`: a slot file `rplog/log-SS.txt`
/// found through `rplog/index.txt`, or an old-style `rplog/<image>-NNNN.txt`,
/// on the SD card, and on the CF card for what a program logged while it
/// had the SD card), the newest (of `image`, or of any image) or the one
/// numbered; both halves joined, saved under `local/cardlog/`, its text
/// printed. A log without the closing line is a run that didn't come
/// back: said so.
pub fn cardlog(root: &Path, image: Option<&str>, number: Option<u32>) -> Result<(), String> {
    let folder = rp_hal_x51v::cardlog::FOLDER;
    let image = image.map(card_log_name);
    let image = image.as_deref();
    // The slots first (R22): each card's index names the slot holding a run.
    if let Some(found) = cardlog_from_slots(root, image, number)? {
        return show_card_log(
            root,
            &found.file,
            found.sd.as_deref(),
            found.cf.as_deref(),
            found.reset_after,
        );
    }
    let sd = query(root, &format!("ls {folder}"))
        .map(|(e, _)| card_logs(&e, image, number))
        .unwrap_or_default();
    let cf = query(root, &format!("ls cf:{folder}"))
        .map(|(e, _)| card_logs(&e, image, number))
        .unwrap_or_default();
    // Newest: the highest number (per image the numbers rise; across
    // images, the listing's last of equal numbers).
    let Some((n, name)) = sd
        .iter()
        .chain(&cf)
        .fold(None::<&(u32, String)>, |best, e| match best {
            Some(b) if b.0 > e.0 => Some(b),
            _ => Some(e),
        })
        .cloned()
    else {
        return Err(format!(
            "no card log{} in {folder}/ on either card",
            image.map(|i| format!(" of {i}")).unwrap_or_default(),
        ));
    };
    let fetch = |unit: &str, list: &[(u32, String)]| -> Result<Option<Vec<u8>>, String> {
        if !list.iter().any(|(k, f)| *k == n && *f == name) {
            return Ok(None);
        }
        let (lines, reply) = query(root, &format!("get {unit}{folder}/{name}"))?;
        decode_file(&lines, &reply).map(Some)
    };
    let sd_part = fetch("", &sd)?;
    let cf_part = fetch("cf:", &cf)?;
    show_card_log(root, &name, sd_part.as_deref(), cf_part.as_deref(), false)
}

/// A run's log found through the cards' `rplog/index.txt` (the slots,
/// R22): the run's name for the saved file and each card's half; `None`
/// when neither index names such a run (the old-style files are then
/// looked for).
fn cardlog_from_slots(
    root: &Path,
    image: Option<&str>,
    number: Option<u32>,
) -> Result<Option<FoundLog>, String> {
    use rp_hal_x51v::cardlog;
    let index_of = |unit: &str| -> Option<Vec<u8>> {
        let (lines, reply) = query(root, &format!("get {unit}{}", cardlog::INDEX)).ok()?;
        decode_file(&lines, &reply).ok()
    };
    let sd = index_of("");
    let cf = index_of("cf:");
    // The run: by image and number, or the newest (by the index's order).
    let pick = |ix: &Option<Vec<u8>>| {
        ix.as_deref().and_then(|ix| {
            // A run's name is its image and, since kit e6f4914a, its build
            // (`today-e6f4914a`): `cardlog today` means the newest run of
            // the image under any build, not an older one named `today`
            // alone (2026-12-18: it fetched today-0176 while the run was
            // today-e6f4914a-0001, and the warning was cut off)
            let newest = cardlog::find(ix, None, None)
                .filter(|_| number.is_none())
                .filter(|&(slot, _)| {
                    image.is_some_and(|i| {
                        cardlog::index_entry(ix, slot).is_some_and(|e| of_image(e.name, i))
                    })
                });
            newest
                .or_else(|| cardlog::find(ix, image.map(str::as_bytes), number))
                .map(|(slot, n)| {
                    let e = cardlog::index_entry(ix, slot);
                    (
                        slot,
                        n,
                        e.map_or(0, |e| e.order),
                        e.map(|e| e.name.to_vec()),
                    )
                })
        })
    };
    let (a, b) = (pick(&sd), pick(&cf));
    // R439: the cards' run orders compare only when the loader read both
    // indexes as the run began (a run made while the PC held the SD card
    // as a drive counts from the CF card's newest alone). When the two
    // cards' picks differ, both are named, so a wrong pick shows itself.
    if let (Some((_, na, oa, Some(ma))), Some((_, nb, ob, Some(mb)))) = (&a, &b)
        && (na != nb || ma != mb)
    {
        eprintln!(
            "cardlog: the SD card's pick is {}-{na:04} (order {oa}), the CF card's {}-{nb:04}              (order {ob}); the higher order is shown. Name the run (`cargo xtask cardlog              <image> <number>`) if it is the other (R439)",
            String::from_utf8_lossy(ma),
            String::from_utf8_lossy(mb),
        );
    }
    let Some((_, n, order, name)) = [&a, &b]
        .into_iter()
        .flatten()
        .max_by_key(|(_, _, order, _)| *order)
        .cloned()
    else {
        return Ok(None);
    };
    let name = name.unwrap_or_default();
    // A run named, and a later one on the cards: said loudly (kit os-0042,
    // 2026-12-17: `cardlog rp-today` fetched today-0158, an older run,
    // while the kit had run as os-0042, its file's name; its findings were
    // reported to the user as the kit's)
    if image.is_some() || number.is_some() {
        for ix in [&sd, &cf].into_iter().flatten() {
            if let Some(newer) = newer_run(ix, order) {
                eprintln!(
                    "cardlog: NOT THE NEWEST RUN: this is {}-{n:04}; {newer} ran after it (`cargo xtask cardlog` alone fetches the newest)",
                    String::from_utf8_lossy(&name)
                );
                break;
            }
        }
    }
    let fetch = |unit: &str,
                 hit: &Option<(usize, u32, u32, Option<Vec<u8>>)>|
     -> Result<Option<Vec<u8>>, String> {
        let Some((slot, k, _, who)) = hit else {
            return Ok(None);
        };
        if *k != n || who.as_deref() != Some(&name[..]) {
            return Ok(None);
        }
        let mut path = [0u8; 32];
        let len = cardlog::slot_path(*slot, &mut path);
        let path = String::from_utf8_lossy(&path[..len]).into_owned();
        let (lines, reply) = query(root, &format!("get {unit}{path}"))?;
        decode_file(&lines, &reply).map(Some)
    };
    let sd_part = fetch("", &a)?;
    let cf_part = fetch("cf:", &b)?;
    let file = format!("{}-{n:04}.txt", String::from_utf8_lossy(&name));
    Ok(Some(FoundLog {
        file,
        sd: sd_part,
        cf: cf_part,
        reset_after: [&sd, &cf]
            .into_iter()
            .flatten()
            .any(|ix| loader_started_after(ix, order)),
    }))
}

/// Whether a run named `name` is of `image`: the same name, or the image's
/// name and a build after a dash (`today-e6f4914a` is of `today`).
fn of_image(name: &[u8], image: &str) -> bool {
    let i = image.as_bytes();
    name == i
        || name
            .strip_prefix(i)
            .is_some_and(|r| r.first() == Some(&b'-'))
}

/// The newest run in `ix` if it ran after the run of `order`: its name
/// and number, as `name-NNNN`.
fn newer_run(ix: &[u8], order: u32) -> Option<String> {
    use rp_hal_x51v::cardlog;
    let (slot, n) = cardlog::find(ix, None, None)?;
    let e = cardlog::index_entry(ix, slot)?;
    (e.order > order).then(|| format!("{}-{n:04}", String::from_utf8_lossy(e.name)))
}

/// A run's log found through the index: its file name, each card's half.
struct FoundLog {
    file: String,
    sd: Option<Vec<u8>>,
    cf: Option<Vec<u8>>,
    /// The loader started afresh (its start-up log, `loader-NNNN`) after
    /// this run in the index's order (R464).
    reset_after: bool,
}

/// Whether an index holds a loader start-up log later than `order`: the
/// loader was started again (from HaRET) after that run.
fn loader_started_after(index: &[u8], order: u32) -> bool {
    use rp_hal_x51v::cardlog;
    (0..cardlog::SLOTS).any(|slot| {
        cardlog::index_entry(index, slot).is_some_and(|e| e.order > order && e.name == b"loader")
    })
}

/// A run's two halves joined to the last byte either holds, a missing
/// piece (sectors neither card holds) said in place and passed over
/// (R951, 2026-12-21: today-0208's CF part read back empty, and the join,
/// which ended at the first zero, showed 6,382 of its 143,846 bytes and
/// called a run that returned one that never did).
pub(crate) fn join_whole(sd: Option<&[u8]>, cf: Option<&[u8]>) -> Vec<u8> {
    const SECTOR: usize = rp_hal_x51v::cardlog::SECTOR;
    let at = |f: Option<&[u8]>, i: usize| f.and_then(|f| f.get(i)).copied().unwrap_or(0);
    let len = sd.map_or(0, <[u8]>::len).max(cf.map_or(0, <[u8]>::len));
    let end = (0..len)
        .rev()
        .find(|&i| at(sd, i) | at(cf, i) != 0)
        .map_or(0, |i| i + 1);
    let mut out = Vec::with_capacity(end);
    let mut i = 0;
    while i < end {
        let b = at(sd, i) | at(cf, i);
        if b != 0 {
            out.push(b);
            i += 1;
            continue;
        }
        // a zero: the rest of this sector is the written part's end; whole
        // sectors after it that neither card holds are a missing piece
        let next = (i / SECTOR + 1) * SECTOR;
        let mut j = next;
        while j < end && (j..(j + SECTOR).min(end)).all(|k| at(sd, k) | at(cf, k) == 0) {
            j += SECTOR;
        }
        if j > next {
            out.extend_from_slice(
                format!(
                    "\n[card log: sectors {} to {} on neither card (a part lost); the log goes on after them]\n",
                    next / SECTOR,
                    j / SECTOR - 1
                )
                .as_bytes(),
            );
        }
        i = j.max(next);
    }
    out
}

/// A run's log from its two slot files, copied off the cards while the PC
/// holds them as drives.
pub fn cardlog_files(root: &Path, name: &str, sd: &Path, cf: &Path) -> Result<(), String> {
    let read = |p: &Path| std::fs::read(p).map_err(|e| format!("{}: {e}", p.display()));
    let (sd, cf) = (read(sd)?, read(cf)?);
    show_card_log(root, name, Some(&sd), Some(&cf), false)
}

/// Joins a run's two halves, saves it under `local/cardlog/` as `name`
/// and prints it.
fn show_card_log(
    root: &Path,
    name: &str,
    sd_part: Option<&[u8]>,
    cf_part: Option<&[u8]>,
    reset_after: bool,
) -> Result<(), String> {
    let folder = rp_hal_x51v::cardlog::FOLDER;
    let joined = join_whole(sd_part, cf_part);
    // its records as their lines (os-slim F10), by the build it names
    let text = crate::rplog::text_lossy(&joined);
    let dir = root.join("local/cardlog");
    std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let mut dest = dir.join(name);
    // R908 (2026-12-19): today-0181's 548,638 B, saved at the load's end,
    // was written over by 0 B read again from the CF card alone; a copy
    // shorter than the one kept goes beside it, never over it
    let kept = std::fs::metadata(&dest).map_or(0, |m| m.len());
    if kept > text.len() as u64 {
        let shorter = dest.with_extension(format!("{}-bytes.txt", text.len()));
        eprintln!(
            "    {} already holds {kept} bytes of this run, more than this read's {}: kept, this read saved as {}",
            dest.display(),
            text.len(),
            shorter.display()
        );
        dest = shorter;
    }
    std::fs::write(&dest, text.as_bytes()).map_err(|e| format!("{}: {e}", dest.display()))?;
    println!("{text}");
    // R562: every run read is graded on motion, every time.
    eprint!("{}", crate::motion::verdict(&text).0);
    eprintln!(
        "    {folder}/{name}: {} bytes of log ({}), saved as {}",
        text.len(),
        match (sd_part.is_some(), cf_part.is_some()) {
            (true, true) => "the SD and CF cards' parts joined",
            (true, false) => "from the SD card",
            _ => "from the CF card",
        },
        dest.display()
    );
    if let Some((blocks, lost)) = rp_hal_x51v::cardlog::judge_sums(&joined) {
        let lost: Vec<String> = lost.map(|i| (i * 512).to_string()).collect();
        if lost.is_empty() {
            eprintln!(
                "    whole: each of its {blocks} blocks is what the run wrote, by its own sums"
            );
        } else {
            eprintln!(
                "    BAD: {} of its {blocks} blocks do not hold what the run wrote; they begin at bytes {}. What stands there may be an older run's",
                lost.len(),
                lost.join(", ")
            );
        }
    }
    let missing = missing_close(&text, reset_after);
    LAST_CLOSED.store(missing.is_none(), std::sync::atomic::Ordering::Relaxed);
    if let Some(missing) = missing {
        eprintln!("    no closing line: {missing}; the log ends at its last line written");
    }
    Ok(())
}

/// Whether the last card log shown had its closing line (R951).
static LAST_CLOSED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);

/// What a card log without its closing line means, or `None` when it has
/// one: a run's (`[card log closed: `) or the loader's start-up log's
/// (`[start-up log closed: `, R193), which closes itself and never with
/// the run's line.
fn missing_close(text: &str, reset_after: bool) -> Option<&'static str> {
    let startup = text.contains("RetroPane loader start-up log");
    match (
        startup,
        text.contains("[card log closed: "),
        text.contains("[start-up log closed: "),
    ) {
        (false, true, _) | (true, _, true) => None,
        (true, _, false) => Some(
            "the loader stopped before its start-up log closed (a reset or a hang inside its first 5 minutes)",
        ),
        // R464: a loader started from HaRET after the run says the Axim
        // was reset through Windows Mobile, which reuses the RAM the
        // loader closes a run from.
        (false, false, _) if reset_after => Some(
            "the Axim was reset while this run was going (the loader was started again from HaRET after it; a reset through Windows Mobile reuses the RAM the loader closes a run from)",
        ),
        (false, false, _) => Some(
            "this run didn't come back and the loader hasn't closed it (a watchdog reset clears what it needs)",
        ),
    }
}

/// The PC's offset from UTC, minutes (0 if it can't be read): Windows by
/// .NET's offset (no window: an output-captured child), elsewhere `date
/// +%z`.
pub(crate) fn local_offset_minutes() -> i32 {
    let run = |cmd: &str, args: &[&str]| {
        Command::new(cmd)
            .args(args)
            .output()
            .ok()
            .filter(|o| o.status.success())
            .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
    };
    if cfg!(windows)
        && let Some(m) = run(
            "powershell",
            &[
                "-NoProfile",
                "-Command",
                "[DateTimeOffset]::Now.Offset.TotalMinutes",
            ],
        )
        .and_then(|s| s.parse::<f64>().ok())
    {
        return m as i32;
    }
    run("date", &["+%z"])
        .filter(|z| z.len() == 5)
        .and_then(|z| {
            let sign = if z.starts_with('-') { -1 } else { 1 };
            let h: i32 = z[1..3].parse().ok()?;
            let m: i32 = z[3..5].parse().ok()?;
            Some(sign * (h * 60 + m))
        })
        .unwrap_or(0)
}

/// How long `cargo xtask put` waits for the loader's verdict on a file.
const PUT_WAIT_SECS: u32 = 90;

/// How long `cargo xtask load` waits for the image to return to the loader
/// with its run log: the loader's 30 s run limit, then a watchdog reset and
/// Windows Mobile's boot back into the loader.
const LOG_WAIT_SECS: u32 = 120;

/// [`LOG_WAIT_SECS`], or `RETROPANE_LOG_WAIT_SECS` for a run known to take
/// longer (`rp-gpubench` run G: up to ~20 minutes; run G2's log was given
/// up on at 120 s while the image still ran).
fn log_wait_secs() -> u32 {
    std::env::var("RETROPANE_LOG_WAIT_SECS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or_else(|| LONG_RUN_WAIT.load(std::sync::atomic::Ordering::Relaxed))
}

/// The wait when `RETROPANE_LOG_WAIT_SECS` isn't given: [`LOG_WAIT_SECS`],
/// or [`SHELL_WAIT_SECS`] once a load says its image is the shell. The
/// apps kit's load (`appskit::load`): the image's own build in the load is
/// the kit's quiet one (`RP_KIT_QUIET`), checked after it, just before the
/// image is sent. The load built it ordinary at level 70 after the kit's
/// check had passed: runs today-0012 and today-0013 (2026-11-23,
/// 2026-11-24) went out loud, against the 5% rule.
pub static KIT_QUIET: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

static LONG_RUN_WAIT: std::sync::atomic::AtomicU32 =
    std::sync::atomic::AtomicU32::new(LOG_WAIT_SECS);

/// rp-today is used by hand for as long as its user likes, and the dock's
/// relay (its internet: forecasts, addresses, rates) lives in the load that
/// started it: the load waits this long for it to come back, eight hours.
/// At the default 120 s the load gave up and took the relay with it, and
/// every question the X51v asked after that got no answer (runs today-0143,
/// 0146 and 0147, so Contacts offered the device's kept addresses, which
/// have no city; R202, R228).
const SHELL_WAIT_SECS: u32 = 8 * 3600;

/// Base64 of `text` as UTF-16LE, for PowerShell's `-EncodedCommand`.
fn encode_command(text: &str) -> String {
    const ABC: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let bytes: Vec<u8> = text.encode_utf16().flat_map(u16::to_le_bytes).collect();
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let n = chunk
            .iter()
            .enumerate()
            .fold(0u32, |a, (i, &b)| a | u32::from(b) << (16 - 8 * i));
        for i in 0..4 {
            if i <= chunk.len() {
                out.push(char::from(ABC[(n >> (18 - 6 * i)) as usize & 63]));
            } else {
                out.push('=');
            }
        }
    }
    out
}

/// What the check found.
#[derive(Debug, PartialEq, Eq)]
struct Outcome {
    port: Option<String>,
    banner: Option<String>,
    echo: Option<String>,
}

fn parse(output: &str) -> Outcome {
    let mut o = Outcome {
        port: None,
        banner: None,
        echo: None,
    };
    for line in output.lines().map(str::trim) {
        if let Some(p) = line.strip_prefix("PORT ") {
            o.port = Some(p.to_string());
        } else if let Some(b) = line.strip_prefix("BANNER ") {
            o.banner = Some(b.to_string());
        } else if let Some(e) = line.strip_prefix("ECHO ") {
            o.echo = Some(e.to_string());
        }
    }
    o
}

/// Runs a script on the device's port. The one way xtask reaches the Axim,
/// so it takes the machine-wide lock first and keeps it until the process
/// ends (crate:devlock; a test keeps this the only way). Before the cards
/// are taken from Windows (`drive off`, `ro`, `mtp`, `msc`, `auto`): every
/// volume on the X51v's cards has its write cache flushed and is ejected
/// as Explorer's Eject does, which clears the FAT volume's dirty flag; the
/// drive is switched only once Windows has let go. R1005 (2026-12-23):
/// K13's stagings switched the drive off under a mounted volume ~15 times,
/// Windows kept the card's dirty flag set, asked the user ~50 times to
/// scan and fix it, and the SD stuck at "No Media". Refused, said, if
/// Windows won't let go.
pub fn eject_cards() -> Result<(), String> {
    if !cfg!(windows) {
        return Ok(());
    }
    let out = powershell(EJECT_SCRIPT)?;
    let text = String::from_utf8_lossy(&out.stdout).into_owned();
    match eject_said(&text) {
        Ok(Some(letters)) => {
            eprintln!("    ejected from Windows first: {letters} (flushed, dirty flag cleared)");
            Ok(())
        }
        Ok(None) => Ok(()),
        Err(e) => Err(e),
    }
}

/// The eject script's last word: `Ok(Some(letters))` ejected, `Ok(None)`
/// none mounted, `Err` Windows still holds one (or the script failed).
fn eject_said(text: &str) -> Result<Option<String>, String> {
    let Some(line) = text.lines().rev().find(|l| l.starts_with("RPEJECT ")) else {
        return Err(format!(
            "the cards' eject said nothing; the drive left as it was: {}",
            text.trim()
        ));
    };
    let rest = &line["RPEJECT ".len()..];
    if rest == "none" {
        Ok(None)
    } else if let Some(l) = rest.strip_prefix("ok ") {
        Ok(Some(l.to_string()))
    } else if let Some(l) = rest.strip_prefix("held ") {
        Err(format!(
            "Windows still has {l} in use after 20 s (a window or file open on it?): the drive left as it was, never pulled from under it; close it and ask again"
        ))
    } else {
        Err(format!("the cards' eject: {rest}"))
    }
}

const EJECT_SCRIPT: &str = r#"
$vols = @(Get-Disk | Where-Object { $_.FriendlyName -like 'RetroPan*' -and $_.Size -gt 0 } |
    Get-Partition | Where-Object { $_.DriveLetter } | ForEach-Object { [string]$_.DriveLetter })
if ($vols.Count -eq 0) { 'RPEJECT none'; exit 0 }
$shell = New-Object -ComObject Shell.Application
foreach ($l in $vols) {
    try { Write-VolumeCache -DriveLetter $l -ErrorAction Stop } catch { }
    $item = $shell.Namespace(17).ParseName("$($l):")
    if ($item) { $item.InvokeVerb('Eject') }
}
$deadline = (Get-Date).AddSeconds(20)
do {
    Start-Sleep -Milliseconds 500
    $left = @($vols | Where-Object { (Get-Volume -DriveLetter $_ -ErrorAction SilentlyContinue).Size -gt 0 })
} while ($left.Count -gt 0 -and (Get-Date) -lt $deadline)
if ($left.Count) { "RPEJECT held $($left -join ',')" } else { "RPEJECT ok $($vols -join ',')" }
"#;

pub(crate) fn powershell(script: &str) -> Result<std::process::Output, String> {
    crate::devlock::ensure_held()?;
    powershell_beside(script, false)
}

/// [`powershell`] without taking the device's lock: for `home`, which runs
/// beside the load that holds it (it waited for that lock all run, the
/// first try 2026-12-05) and only asks the relay or the OS's own port.
///
/// `live` (R943): each line of its output shown as it comes as well (the
/// dock's relay: its whole run's lines came only when it ended, so a relay
/// serving and one stuck looked the same for a run, 2026-12-21).
fn powershell_beside(script: &str, live: bool) -> Result<std::process::Output, String> {
    let mut cmd = Command::new("powershell");
    let encoded = encode_command(script);
    // Windows takes a command line of 32,767 characters at most; the dock
    // relay's script, base64 of UTF-16, passed it once it answered the icon
    // pack too ("The filename or extension is too long", os error 206: the
    // relay never started, 2026-10-31). A long script runs from a file.
    let file = (encoded.len() > 30_000).then(|| {
        static N: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        std::env::temp_dir().join(format!("rp-xtask-{}-{n}.ps1", std::process::id()))
    });
    match &file {
        Some(f) => {
            // UTF-8 with its mark, so Windows PowerShell 5 reads it as such.
            let mut bytes = vec![0xEF, 0xBB, 0xBF];
            bytes.extend_from_slice(script.as_bytes());
            std::fs::write(f, bytes).map_err(|e| format!("{}: {e}", f.display()))?;
            cmd.args([
                "-NoProfile",
                "-NonInteractive",
                "-ExecutionPolicy",
                "Bypass",
                "-File",
            ])
            .arg(f);
        }
        None => {
            cmd.args(["-NoProfile", "-NonInteractive", "-EncodedCommand"])
                .arg(encoded);
        }
    }
    // No console window: each device command used to flash a blue
    // PowerShell window over whatever the user was typing in (2026-10-26).
    // The script only talks to the serial port and its output comes back
    // through the pipes, so it needs no console of its own.
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    let out =
        if live { live_output(cmd) } else { cmd.output() }.map_err(|e| format!("powershell: {e}"));
    // a run log's `rp_log!` records written back as their lines (os-slim
    // F10): every reader after this sees the text the X51v meant
    let out = out.map(|mut o| {
        o.stdout = crate::rplog::text(&crate::workspace_root(), &o.stdout);
        o
    });
    if let Some(f) = file {
        let _ = std::fs::remove_file(f);
    }
    out
}

/// `cmd` run with each line of its output on this program's as it comes
/// (and kept), its errors read beside it.
fn live_output(mut cmd: Command) -> std::io::Result<std::process::Output> {
    use std::io::{BufRead, Read};
    let mut child = cmd
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()?;
    let mut err = child.stderr.take();
    let errs = std::thread::spawn(move || {
        let mut v = Vec::new();
        if let Some(e) = err.as_mut() {
            let _ = e.read_to_end(&mut v);
        }
        v
    });
    let mut text = Vec::new();
    // records shown as their lines as they come (os-slim F10)
    let mut words = crate::rplog::Stream::new(
        crate::rplog::Words::default(),
        Some(crate::workspace_root()),
    );
    if let Some(o) = child.stdout.take() {
        for line in std::io::BufReader::new(o).split(b'\n') {
            let Ok(line) = line else { break };
            let mut line = words.push(&line);
            line.extend(words.push(b"\n"));
            line.pop();
            eprintln!("{}", String::from_utf8_lossy(&line).trim_end());
            text.extend_from_slice(&line);
            text.push(b'\n');
        }
    }
    let status = child.wait()?;
    Ok(std::process::Output {
        status,
        stdout: text,
        stderr: errs.join().unwrap_or_default(),
    })
}

/// Windows' `CREATE_NO_WINDOW` process creation flag: a console program
/// started with it gets no console window.
#[cfg(windows)]
pub(crate) const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Creates the scheduled task that restarts the Axim's USB device entry
/// (one UAC prompt, once). Without it, every `load` needs a cable replug for
/// the PC to find the loader again.
pub fn setup_restart_task(_root: &Path) -> Result<(), String> {
    let register = restart_task_registration(RESTART_SCRIPT_TEXT);
    // Elevated through UAC (the user approves the prompt), then waited for.
    let script = format!(
        "$p = Start-Process powershell -Verb RunAs -Wait -PassThru -WindowStyle Hidden \
         -ArgumentList '-NoProfile','-EncodedCommand','{}'; exit $p.ExitCode",
        encode_command(&register)
    );
    let out = powershell(&script)?;
    if !out.status.success() {
        return Err(format!(
            "creating the task failed (UAC declined?){}",
            stderr_note(&out.stderr)
        ));
    }
    let check = powershell(&format!(
        "if (Get-ScheduledTask -TaskName '{RESTART_TASK}' -ErrorAction SilentlyContinue) {{ 'OK' }}"
    ))?;
    if !String::from_utf8_lossy(&check.stdout).contains("OK") {
        return Err("the task was not created".into());
    }
    eprintln!(
        "    task '{RESTART_TASK}' created: cargo xtask load now re-finds the Axim by itself"
    );
    Ok(())
}

/// Starts the restart task only when it runs as SYSTEM, in the session no
/// window can show in. The rule (2026-10-26, every session). A task
/// registered the old way (an administrator task in the session) flashed
/// an "Administrator: powershell.exe" window and took the keyboard, so it
/// isn't started.
///
/// A refusal never ends the caller's script (2026-10-26, the GPU session's
/// 1,500 s wait gave up after 20 s): the scripts run with
/// `$ErrorActionPreference = 'Stop'`, where schtasks' "Access is denied" on
/// stderr (a task registered before [`restart_task_registration`] let the
/// user start it) is a terminating error. So it runs with errors as
/// output, inside a try.
fn kick_task() -> String {
    format!(
        "$rt = Get-ScheduledTask -TaskName '{RESTART_TASK}' -ErrorAction SilentlyContinue; \
         if ($rt -and $rt.Principal.UserId -eq 'SYSTEM') {{ try {{ & {{ $ErrorActionPreference = 'Continue'; \
         schtasks /Run /TN '{RESTART_TASK}' 2>&1 | Out-Null }} }} catch {{ }} }}"
    )
}

/// The script the task runs: restarts every present USB entry that could be
/// the Axim (ours, Windows Mobile's, or a failed one), so the port is
/// enumerated afresh.
/// The restart script, carried inside the task (not read from the
/// repository: an administrator task running a file any of the user's
/// programs can edit would hand them administrator rights).
const RESTART_SCRIPT_TEXT: &str = include_str!("../scripts/usb-restart.ps1");

/// The task's registration: run as SYSTEM, in the session no window is ever
/// shown in (2026-10-26: an "Administrator: powershell.exe" window popped up
/// over the work at every `load`, eight seconds apart while the loader came
/// back), with the script inline and the window hidden.
fn restart_task_registration(script: &str) -> String {
    format!(
        "$a = New-ScheduledTaskAction -Execute 'powershell.exe' -Argument \
         '-NoProfile -NonInteractive -WindowStyle Hidden -EncodedCommand {}'; \
         $p = New-ScheduledTaskPrincipal -UserId 'SYSTEM' -LogonType ServiceAccount -RunLevel Highest; \
         Register-ScheduledTask -TaskName '{RESTART_TASK}' -Action $a -Principal $p -Force | Out-Null; \
         $svc = New-Object -ComObject Schedule.Service; $svc.Connect(); \
         $t = $svc.GetFolder('\\').GetTask('{RESTART_TASK}'); \
         $me = [Security.Principal.WindowsIdentity]::GetCurrent().User.Value; \
         $t.SetSecurityDescriptor($t.GetSecurityDescriptor(4) + '(A;;{START_RIGHTS};;;' + $me + ')', 0)",
        encode_command(script)
    )
}

/// What the user who set the task up may do with it: read and start it
/// (FILE_GENERIC_READ | FILE_GENERIC_EXECUTE), never change it. Without
/// it a task running as SYSTEM can only be started by an administrator,
/// so `cargo xtask load` (run as the user) was refused (2026-10-26).
const START_RIGHTS: &str = "0x1200a9";

/// Sends the image `what` (an image name, built first, or a `.bin` file) to
/// the resident loader.
/// Whether an image is a resident loader (by name or as a `.bin`, e.g. the
/// card's loader put back from RAM): it carries the READY line it sends.
fn is_loader(image: &[u8]) -> bool {
    let ready = rp_loadproto::READY.trim_end().as_bytes();
    image.windows(ready.len()).any(|w| w == ready)
}

/// The image `what` (a name, built first, or a `.bin` file) as bytes, and
/// its load frame written next to it.
/// The image's raw bytes, and a frame file to send: for any image but a
/// loader, the card log's `name` first, in the same send (so it can't be
/// lost on its own); and how many frames the file holds.
fn image_frame(root: &Path, what: &str) -> Result<(Vec<u8>, std::path::PathBuf, usize), String> {
    let bin = if what.ends_with(".bin") {
        Path::new(what).to_path_buf()
    } else {
        if KIT_QUIET.load(std::sync::atomic::Ordering::Relaxed) {
            crate::appskit::quiet_cross()?;
            if !crate::appskit::built_quiet(&crate::arm_release(root))? {
                return Err(
                    "rp-today isn't the kit's quiet build (its build record has no                      RP_KIT_QUIET=1): not loaded"
                        .into(),
                );
            }
            eprintln!(
                "    rp-today: the kit's quiet build (chime at level {}), checked as sent",
                crate::xashkit::TEST_LEVEL
            );
        } else {
            crate::cross_one(what)?;
        }
        let out = root.join("target/load");
        std::fs::create_dir_all(&out).map_err(|e| format!("{}: {e}", out.display()))?;
        let bin = out.join(format!("{what}.bin"));
        let elf = crate::arm_release(root).join(what);
        if !elf.exists() {
            return Err(format!("no image `{what}` (looked for {})", elf.display()));
        }
        crate::sdkit::raw_binary(&elf, &bin)?;
        bin
    };
    let payload = std::fs::read(&bin).map_err(|e| format!("{}: {e}", bin.display()))?;
    let frame = bin.with_extension("frame");
    let mut bytes = Vec::new();
    let mut frames = 1;
    if !is_loader(&payload) {
        bytes = rp_loadproto::control_frame(&format!("name {}", card_log_name(what)));
        frames = 2;
    }
    bytes.extend(rp_loadproto::frame(&payload));
    std::fs::write(&frame, bytes).map_err(|e| format!("{}: {e}", frame.display()))?;
    Ok((payload, frame, frames))
}

/// Sends image `what` and returns as soon as the loader has said it starts
/// it, with that moment: for `cargo xtask measure`, whose schedule counts
/// from the image's start. The run log is left for `cargo xtask log`.
pub fn start(root: &Path, what: &str) -> Result<std::time::Instant, String> {
    let (payload, frame, frames) = image_frame(root, what)?;
    let out = powershell(&load_script_opts(&frame, false, frames, None))?;
    let at = std::time::Instant::now();
    let text = String::from_utf8_lossy(&out.stdout);
    if text.contains("NOPORT") || !text.contains("PORT ") {
        return Err(format!(
            "no RetroPane USB port ({VID_PID}) found. Is the loader running with the cable plugged in?{}",
            stderr_note(&out.stderr)
        ));
    }
    let reply = text
        .lines()
        .find_map(|l| l.trim_end().strip_prefix("REPLY "))
        .ok_or("the loader didn't confirm the start (no reply): try again")?;
    let theirs = reply
        .strip_prefix("RPL OK sha256 ")
        .ok_or_else(|| format!("the loader refused the image: {reply}"))?;
    check_digest(theirs, &payload, what)?;
    Ok(at)
}

/// The file the load's script writes once the image is sent: the relay
/// may restart the Axim's device entry only after it ([`relay_wait`]).
fn image_sent_flag(root: &Path) -> std::path::PathBuf {
    root.join("target").join("load").join("image-sent")
}

/// Whether the image puts the watchdog off for a run watched
/// (`rt::owner_present`'s first line in it).
fn needs_owner(payload: &[u8]) -> bool {
    let mark = b"OWNER PRESENT: the safety reset";
    payload.windows(mark.len()).any(|w| w == mark)
}

pub fn load(root: &Path, what: &str, force: bool) -> Result<(), String> {
    // An image that never returns would run into the watchdog on the
    // device (found 2026-10-12: rp-bench reset the Axim into Dell's
    // factory-restore prompt). The device gets only images that come back.
    if crate::size::on_device(what) == Some(crate::size::OnDevice::NeverReturns) && !force {
        return Err(format!(
            "`{what}` never returns to the loader (it runs in the emulator, or HaRET starts it \
             directly): on the device the watchdog would reset the Axim. `rp-probe` runs the \
             benchmarks on the device. Add --force to send it anyway."
        ));
    }
    // R1097: a staged kit loaded by its file (`target/os/rp-today.bin`) is
    // rp-today all the same: kit 15 went without its relay and its long
    // wait, and the Axim had no internet for its first two minutes
    let today = is_today(what);
    if today {
        icon_packs(root)?;
    }
    if !force {
        card_matches_kit(root, what)?;
    }
    let (payload, frame, frames) = image_frame(root, what)?;
    if needs_owner(&payload) && std::env::var_os("RP_OWNER_PRESENT").is_none() {
        return Err(format!(
            "`{what}` is built for a run the owner watches (its safety reset is put off 20 min): \
             set RP_OWNER_PRESENT=1 for this load, once he has said \"ready\" to it by name"
        ));
    }
    // R1216: the shell in a kit's or a test's file by another name gets the
    // PC's time too, and only that: kit 20's second run started 6 h 15 min
    // slow, on the time its card was staged
    if !today && wants_relay(&payload) {
        let dir = root.join("target/load");
        std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        put_parts(root, &dir, vec![pc_time()])?;
    }
    // rp-today asks the dock's relay for its forecast, places, Tempest and
    // the default icon pack: the relay runs alongside the load, in this
    // process, which holds the Axim's lock (a separate `cargo xtask net`
    // waited for that lock until the run was over, so no run had the
    // internet: 2026-10-31). It ends when the image's port goes. While it
    // runs, a file says so, and the wait for the run's log leaves the port
    // to it (`load_script_opts`).
    let shell = today || wants_relay(&payload);
    if shell {
        LONG_RUN_WAIT.store(SHELL_WAIT_SECS, std::sync::atomic::Ordering::Relaxed);
    }
    let relay_flag = root.join("target").join("load").join("relay-up");
    let _ = std::fs::remove_file(&relay_flag);
    let _ = std::fs::remove_file(image_sent_flag(root));
    // A relay already running (`cargo xtask net --always`, its own lock)
    // serves the image's port: none is started beside it, and the wait for
    // the run's log leaves the port to it all the same.
    let mut always = false;
    let relay_lock = if shell {
        let l = crate::devlock::relay_lock(&crate::devlock::dir())?;
        if l.is_none() {
            always = true;
            eprintln!(
                "    the dock's relay already runs (cargo xtask net --always): it serves the image"
            );
            let _ = std::fs::create_dir_all(root.join("target").join("load"));
            let _ = std::fs::write(&relay_flag, b"the dock's relay has the image's port\n");
        }
        l
    } else {
        None
    };
    let relay = relay_lock.map(|lock| {
        let root = root.to_path_buf();
        let flag = relay_flag.clone();
        eprintln!("    the dock's relay runs alongside (cargo xtask net)");
        let wait = u64::from(log_wait_secs());
        let _ = std::fs::create_dir_all(root.join("target").join("load"));
        let _ = std::fs::write(&flag, b"the dock's relay has the image's port\n");
        std::thread::spawn(move || {
            let sent = image_sent_flag(&root);
            let r = net_for(&root, false, wait, Some(&sent));
            let _ = std::fs::remove_file(&flag);
            drop(lock);
            r
        })
    });
    let hold = (relay.is_some() || always).then_some(relay_flag.as_path());
    let mut out = powershell(&load_script_opts(&frame, true, frames, hold))?;
    if String::from_utf8_lossy(&out.stdout).contains("NOPORT") {
        // Windows still holds a stale entry for the port (Windows Mobile's
        // device after a fresh start, or ours): restart it and look again.
        eprintln!("    no port yet: asking Windows to re-find the Axim");
        let _ = powershell(&format!("{}; Start-Sleep 6", kick_task()));
        out = powershell(&load_script_opts(&frame, true, frames, hold))?;
    }
    // A frame the loader got short ran nothing: send it again (C7).
    for n in 1..=SHORT_FRAME_RETRIES {
        let text = String::from_utf8_lossy(&out.stdout).into_owned();
        let Some(short) = text
            .lines()
            .filter_map(|l| l.trim_end().strip_prefix("REPLY "))
            .find(|r| short_frame(r))
        else {
            break;
        };
        eprintln!(
            "    {what}: the loader got the image short ({short}); nothing ran, sending it again ({n} of {SHORT_FRAME_RETRIES}; quality audit C7)"
        );
        out = powershell(&load_script_opts(&frame, true, frames, hold))?;
    }
    let text = String::from_utf8_lossy(&out.stdout);
    let mut port = None;
    let mut reply = None;
    let mut log = Vec::new();
    let mut returned = false;
    let mut restarted = false;
    for line in text.lines() {
        let trimmed = line.trim_end();
        if let Some(p) = trimmed.strip_prefix("PORT ") {
            port.get_or_insert_with(|| p.to_string());
        } else if let Some(r) = trimmed.strip_prefix("REPLY ") {
            reply = Some(r.to_string());
        } else if let Some(r) = trimmed.strip_prefix("EARLY ") {
            // The card log's name, sent with the image (2026-10-20: sent
            // on its own first, it was lost while Windows re-found the
            // port after the previous run, and the log was named `run`).
            if r.starts_with("RPL OK") {
                eprintln!(
                    "    card log: {}'s next run in rplog/ on the SD card (and the CF card when one is in); `cargo xtask cardlog` reads it",
                    card_log_name(what)
                );
            } else {
                eprintln!(
                    "    card log: the loader refused the name ({r}); an older loader keeps no card log for every run"
                );
            }
        } else if let Some(l) = trimmed.strip_prefix("LOG ") {
            log.push(l.to_string());
        } else if trimmed == "LOG" {
            log.push(String::new());
        } else if trimmed == "LOGEND" {
            returned = true;
        } else if trimmed == "RESTARTED" {
            restarted = true;
        }
    }
    let Some(port) = port else {
        return Err(format!(
            "no RetroPane USB port ({VID_PID}) found. Is the loader running with the cable plugged in?{}",
            stderr_note(&out.stderr)
        ));
    };
    // The loader's fingerprint of what it received must be ours.
    if let Some(theirs) = reply
        .as_deref()
        .and_then(|r| r.strip_prefix("RPL OK sha256 "))
    {
        check_digest(theirs, &payload, what)?;
    }
    let reply = reply.map(|r| {
        if r.starts_with("RPL OK") {
            "RPL OK".to_string()
        } else {
            r
        }
    });
    match reply.as_deref() {
        Some("RPL OK") | None => {
            if reply.is_none() {
                eprintln!(
                    "    {} bytes sent on {port}; no reply read (the device disconnects to run the image, so this is usual): waiting for the run log",
                    payload.len()
                );
            } else {
                eprintln!(
                    "    {} bytes sent on {port}: the loader started it",
                    payload.len()
                );
            }
            if is_loader(&payload) && (restarted || returned) {
                // A new loader sent as an image replaces the running one in
                // RAM (it moves itself home first) and announces itself; it
                // never "returns", so the run log says the image didn't,
                // and that is the success here.
                eprintln!(
                    "    the new loader is running from RAM; `cargo xtask install` puts it on the card"
                );
                return Ok(());
            }
            if restarted {
                // READY before any run log says only that the log didn't come
                // first: it may have gone out before the PC reopened the port.
                // The loader knows what happened; ask it (2026-10-15: a
                // deliberate crash was reported here as a watchdog reset).
                eprintln!("    the loader is back with no run log first; asking it for the run");
                let lines = after_restart(query(root, "log").map(|(lines, _)| lines))?;
                eprintln!("    the run log, from the loader:");
                for l in &lines {
                    println!("{l}");
                }
                whole_from_card(root, &lines);
                its_own_log(&lines, what)?;
                return run_verdict(&lines);
            }
            if let Some(r) = relay {
                match r.join() {
                    Ok(Ok(())) => eprintln!("    the relay ended with the image"),
                    Ok(Err(e)) => eprintln!("    the relay: {e}"),
                    Err(_) => eprintln!("    the relay stopped unexpectedly"),
                }
            }
            if returned {
                eprintln!("    the image returned to the loader; its run log:");
                for l in &log {
                    println!("{l}");
                }
                whole_from_card(root, &log);
                its_own_log(&log, what)?;
                run_verdict(&log)?;
            } else {
                if log.is_empty() {
                    eprintln!(
                        "    no run log within {} s; asking the loader for it",
                        log_wait_secs()
                    );
                } else {
                    eprintln!(
                        "    the run log arrived cut short ({} lines); asking for it again",
                        log.len()
                    );
                }
                if last_log(root).is_err() {
                    eprintln!(
                        "    the loader isn't answering: the image is still running (or hung), \
                         or doesn't return to the loader. Once it's back: cargo xtask log"
                    );
                }
            }
            Ok(())
        }
        Some(r) => Err(format!("the loader refused the image: {r}")),
    }
}

/// The loader's copy of a run log holds a long run's start only (`[run log
/// full: later output dropped]`): the whole run, kept on the cards as it
/// went, is fetched at once (`cardlog`, the newest run) so a cut copy is
/// never what is read (2026-12-18, the third time a cut copy stood in for
/// a run's log).
fn whole_from_card(root: &Path, lines: &[String]) {
    if !lines.iter().any(|l| l.contains("[run log full")) {
        return;
    }
    eprintln!("    the loader's copy is cut short: the whole run from the cards");
    // K13's eighth X51v run (2026-12-23): the loader refused the read
    // "card busy: the PC is writing" the moment the run came back (Windows
    // taking the drive back), and the leg's log was never saved; the
    // refusal is a time window, so the read is asked again until it ends
    for n in 1..=12 {
        match cardlog(root, None, None) {
            Err(e) if e.contains("card busy") && n < 12 => {
                eprintln!("    the card log: {e}: asked again in 10 s");
                std::thread::sleep(std::time::Duration::from_secs(10));
            }
            Err(e) => {
                eprintln!("    the card log: {e}");
                break;
            }
            Ok(()) => break,
        }
    }
    // R951 (today-0208): read the moment the run came back, the log showed
    // 6,382 B with no closing line; read again later, all 148,643 B and
    // closed. A read without its closing line is read once more after the
    // loader has had time to finish the cards.
    if !LAST_CLOSED.load(std::sync::atomic::Ordering::Relaxed) {
        eprintln!("    no closing line yet: the cards read again in 10 s");
        std::thread::sleep(std::time::Duration::from_secs(10));
        if let Err(e) = cardlog(root, None, None) {
            eprintln!("    the card log: {e}");
        }
    }
}

/// Whether a run log is `what`'s: the loader names the card log it kept on
/// the log's first lines. R1105 (2026-12-25): an image sent never started,
/// the loader gave the run before's log when asked, and the load ended as a
/// pass with another test's answers.
fn its_own_log(log: &[String], what: &str) -> Result<(), String> {
    let kept = log.iter().find_map(|l| {
        let l = l.split_once("[loader: card log ")?.1;
        l.split_once(" in rplog/")?.0.rsplit_once('-')
    });
    match kept {
        // ("run": the name was lost on its way, the run is still this one)
        Some((name, n)) if name != "run" && !name.eq_ignore_ascii_case(&card_log_name(what)) => {
            Err(format!(
                "{what} didn't run: the log above is {name}-{n}'s, the run before it. Load it again"
            ))
        }
        _ => Ok(()),
    }
}

/// What a run log says about the run: `Err` for a hang the watchdog reset
/// (the loader's note), a crash, or a probe report with bad lines.
fn run_verdict(log: &[String]) -> Result<(), String> {
    if log.iter().any(|l| l.contains("did not return")) {
        return Err(
            "the image hung: the watchdog reset the device (log above; an image that keeps a card log has the rest: `cargo xtask cardlog`)"
                .into(),
        );
    }
    if log.iter().any(|l| l.contains("[the image crashed")) {
        return Err("the image crashed (log above; also on the card as crashlog.txt)".into());
    }
    // A probe report: every line's checksum, checked here.
    if log.iter().any(|l| l.contains("P1|")) {
        let bad: Vec<&String> = log
            .iter()
            .filter(|l| l.starts_with('P') && l.contains('|'))
            .filter(|l| crate::emu::check_report_line(l).is_err())
            .collect();
        if bad.is_empty() {
            eprintln!("    probe report: every line's checksum is valid");
        } else {
            return Err(format!("probe report lines with bad checksums: {bad:?}"));
        }
    }
    Ok(())
}

/// The run's log after the loader came back with READY first, from the
/// loader's answer to `log`: its lines, or what the answer says happened.
/// Only a loader with no record of any run means the device was reset; a
/// loader that can't be asked proves nothing either way.
fn after_restart(answer: Result<Vec<String>, String>) -> Result<Vec<String>, String> {
    match answer {
        Ok(lines) => Ok(lines),
        Err(e) if e.contains("no image has run") => Err(
            "the loader has no record of the run: the device was reset (a hang the \
             watchdog caught, or power) and the reset cleared the log"
                .into(),
        ),
        Err(e) => Err(format!(
            "no run log, and the loader couldn't be asked for one ({e}): the device's \
             screen says what happened; once the PC sees the loader again: cargo xtask log"
        )),
    }
}

/// Writes `file` to the card's root directory as `name` (its own name by
/// default) through the resident loader, which replaces the file there and
/// reads it back before saying OK.
/// The image area of the loader on the cards, into which a put's frame is
/// taken: 928 KiB, the area before R208 (2026-12-01), proven on the X51v
/// (983 KiB refused, 553 KiB taken, 2026-11-15). A loader built since takes
/// 4,064 KiB (`rp_hal_x51v::devices::IMAGE_MAX`), but the cards keep the
/// old one until it is installed again; this rises when that install is
/// proven (R208's device run), and the loader saying its own room in its
/// banner is the lasting fix (audit C104).
const IMAGE_MAX: usize = 0xA80F_0000 - crate::size::IMAGE_BASE as usize;
/// The loader's own work room at the end of the image area, which a put's
/// frame may not use (`SCRATCH` in boot/loader/src/main.rs, `put_file`).
const LOADER_PUT_SCRATCH: usize = 64 * 1024;

/// Whether a file of `len` bytes named `name` on the card fits one `put`:
/// the loader takes a put's frame into its image area less its own work
/// room, and refuses a larger one as "too big" (found on the X51v
/// 2026-11-15: three of the Half-Life kit's files; R278).
#[must_use]
pub fn put_fits(name: &str, len: usize) -> bool {
    1 + name.len() + len <= IMAGE_MAX - LOADER_PUT_SCRATCH
}

/// The room a loader's `room` reply names (`room <bytes>`, audit C104),
/// believed only between the old loader's frame room and the largest image
/// area (a reply out of range, or from a loader without the command: none).
fn room_of(reply: &str) -> Option<usize> {
    let n: usize = reply.trim().strip_prefix("room ")?.parse().ok()?;
    let largest = (crate::size::IMAGE_END - crate::size::IMAGE_BASE) as usize;
    (IMAGE_MAX - LOADER_PUT_SCRATCH..=largest)
        .contains(&n)
        .then_some(n)
}

/// The most bytes a file named `name` may have for one `put`.
#[must_use]
pub fn put_max(name: &str) -> usize {
    IMAGE_MAX - LOADER_PUT_SCRATCH - 1 - name.len()
}

pub fn put(root: &Path, file: &str, name: Option<&str>) -> Result<(), String> {
    let path = Path::new(file);
    let name = match name {
        Some(n) => n.to_string(),
        None => path
            .file_name()
            .and_then(|n| n.to_str())
            .ok_or("the file has no name")?
            .to_string(),
    };
    let contents = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    // Past the old loader's room, the loader is asked its own (C104: a
    // loader built since R208 takes 4 MiB); within it, nothing is asked.
    let room = if put_fits(&name, contents.len()) {
        None
    } else {
        command_reply(root, "room").ok().and_then(|r| room_of(&r))
    };
    // Said here, before anything is sent: the loader would refuse it.
    if !room.map_or(put_fits(&name, contents.len()), |r| {
        1 + name.len() + contents.len() <= r
    }) {
        return Err(format!(
            "{} is {} bytes; one put takes at most {} for that name (the loader's image area).              Put it on through drive mode: `cargo xtask drive rw`, copy it onto the X51V SD drive              as {name}, `cargo xtask hash {name}` to check it on the X51v, `cargo xtask drive ro`",
            path.display(),
            contents.len(),
            room.map_or(put_max(&name), |r| r - 1 - name.len())
        ));
    }
    let out = root.join("target/load");
    std::fs::create_dir_all(&out).map_err(|e| format!("{}: {e}", out.display()))?;
    let frame = out.join("put.frame");
    std::fs::write(&frame, rp_loadproto::file_frame(&name, &contents))
        .map_err(|e| format!("{}: {e}", frame.display()))?;
    let mut tries = 0;
    let reply = loop {
        let text = run_put(&frame)?;
        if text.contains("NOPORT") {
            return Err(format!(
                "no RetroPane USB port ({VID_PID}) found. Is the loader running with the cable plugged in?"
            ));
        }
        let reply = text
            .lines()
            .find_map(|l| l.trim_end().strip_prefix("REPLY "))
            .ok_or_else(|| {
                format!(
                    "{} bytes sent, but no reply within {PUT_WAIT_SECS} s",
                    contents.len()
                )
            })?
            .to_string();
        if short_frame(&reply) && tries < SHORT_FRAME_RETRIES {
            tries += 1;
            eprintln!(
                "    {name}: the loader got the frame short ({reply}); nothing was written, sending it again ({tries} of {SHORT_FRAME_RETRIES}; quality audit C7)"
            );
            continue;
        }
        break reply;
    };
    let reply = reply.as_str();
    if let Some(detail) = reply.strip_prefix("RPL OK") {
        match detail.rsplit_once("sha256 ") {
            Some((_, theirs)) => check_digest(theirs.trim(), &contents, &name)?,
            None => eprintln!(
                "    (this loader reports no SHA-256: update it with `cargo xtask install`)"
            ),
        }
        eprintln!("    {name}: {} bytes on the card:{detail}", contents.len());
        Ok(())
    } else {
        Err(format!("the loader refused {name}: {reply}"))
    }
}

use rp_today::PACK_PART;

/// rp-today's card files onto the SD card: its icon packs (`RPIC<n>`; the
/// radar's built-in map `RPMAP` no longer: the image stopped reading it in
/// R184 step 2, and each place's map is now the device's own on the card,
/// R184 step 3), each in parts (`<stem>A.PAK`, `B`,...) and an empty part
/// after the last (the image joins parts up to the first missing or empty
/// one); a part already sent with the same contents (its SHA-256 kept in
/// `target/load/sent-<name>.txt`) isn't sent again. Packs the build didn't
/// make (no art in local/) are skipped.
fn icon_packs(root: &Path) -> Result<(), String> {
    let dir = root.join("target/load");
    std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let mut files = card_files(root)?;
    files.push(pc_time());
    put_parts(root, &dir, files)
}

/// The PC's time now (R182): the image's clock starts from it, not from the
/// minute its build.rs last ran (a day stale in the run of 2026-11-02).
/// Sent every load: it differs each time.
fn pc_time() -> CardFile {
    let utc_min = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| (d.as_secs() / 60) as i64);
    (
        rp_today::clock::card_time(utc_min, local_offset_minutes()).to_vec(),
        "RPTIM".to_string(),
        "the PC's time",
    )
}

/// A card file: its bytes, its card stem and what it is.
pub type CardFile = (Vec<u8>, String, &'static str);

/// The files `rp-today` reads from the card (the icon packs, the Weather
/// settings, the organiser's app programs), each as its bytes, its card
/// stem and what it is: what a load sends and what the OS build
/// (`crate::osbuild`) lays on the card.
pub fn card_files(root: &Path) -> Result<Vec<CardFile>, String> {
    let release = crate::arm_release(root);
    let packs = rp_weather::settings::PACKS.iter().enumerate();
    let mut files: Vec<(Vec<u8>, String, &str)> = packs
        .map(|(n, what)| (format!("rp-icons{n}.pak"), format!("RPIC{n}"), *what))
        .filter_map(|(out, stem, what)| {
            Some((crate::emu::today_output(&release, &out).ok()?, stem, what))
        })
        .collect();
    // The Weather settings the relay keeps (never the station key): on the
    // card too, so the image knows the chosen icon pack and place from its
    // first frame (the relay answers ~15 s in: the run of 2026-10-31 made
    // Today's pictures twice).
    if let Ok(set) = std::fs::read(root.join("local").join("weather-settings.bin")) {
        files.push((set, "RPSET".to_string(), "Weather settings"));
    }
    // The organiser's app programs (rp_today::program::PROGRAMS: loaded by
    // the image when opened). On the card in this test stage, standing in
    // for internal storage.
    for (crate_name, (name, stem)) in [
        "rp-app-calendar",
        "rp-app-contacts",
        "rp-app-tasks",
        "rp-app-notes",
        "rp-app-calculator",
        "rp-app-settings",
        "rp-app-home",
        "rp-app-wireless",
        "rp-app-music",
        "rp-app-videos",
        "rp-app-legacysync",
        "rp-app-files",
        "rp-app-install",
    ]
    .iter()
    .zip(rp_today::program::PROGRAMS)
    {
        let pe = release.join(format!("{crate_name}.pe"));
        let bytes = std::fs::read(&pe).map_err(|e| format!("{}: {e}", pe.display()))?;
        files.push((bytes, String::from_utf8_lossy(&stem).into_owned(), name));
    }
    // The Classic desktop's program (O3-2: loaded into the desktop's slot
    // when Classic is chosen) and its icon files.
    let (name, stem) = rp_today::program::CLASSIC;
    let pe = release.join("rp-app-classic.pe");
    let bytes = std::fs::read(&pe).map_err(|e| format!("{}: {e}", pe.display()))?;
    files.push((bytes, String::from_utf8_lossy(&stem).into_owned(), name));
    // The music decoders' program (os-slim F5), loaded when music plays.
    let pe = release.join("rp-decode.pe");
    let bytes = std::fs::read(&pe).map_err(|e| format!("{}: {e}", pe.display()))?;
    files.push((bytes, DECODERS.to_string(), "Music's decoders"));
    // TLS's program (os-slim F6), loaded when a station is on https://.
    let pe = release.join("rp-tls-program.pe");
    let bytes = std::fs::read(&pe).map_err(|e| format!("{}: {e}", pe.display()))?;
    files.push((bytes, TLS.to_string(), "TLS"));
    // The film engine's program (R1111), loaded when a film is wanted.
    let pe = release.join("rp-film-program.pe");
    let bytes = std::fs::read(&pe).map_err(|e| format!("{}: {e}", pe.display()))?;
    files.push((bytes, FILMS.to_string(), "Videos' engine"));
    files.extend(crate::deskicons::card_files(root)?);
    // The wallpaper pack and Settings' tiles of it (O3b), from the
    // owner's local copies when this checkout has them.
    files.extend(crate::wallpacks::card_files(root)?);
    // The black-glass Music page's record and sleeve (R708), baked from
    // the mock-up's own painters.
    files.extend(crate::music_mockups::card_files());
    Ok(files)
}

/// The music decoders' card file's stem (`rp_today`'s `image::decode`).
pub const DECODERS: &str = "DCMUS";

/// TLS's program's card file's stem (`rp_today`'s `image::held::TLS`).
pub const TLS: &str = "TLSPR";

/// The film engine's card file's stem (`rp_today`'s `image::film`).
pub const FILMS: &str = "FLMPR";

/// A card file's parts (`<stem>A.PAK`, `B`,..., [`PACK_PART`] each, an
/// empty one closing it): the names and bytes, as the image joins them.
pub fn parts(stem: &str, pack: &[u8]) -> Vec<(String, Vec<u8>)> {
    let mut parts: Vec<&[u8]> = pack.chunks(PACK_PART).collect();
    parts.push(&[]);
    parts
        .iter()
        .enumerate()
        .map(|(p, part)| {
            (
                format!("{stem}{}.PAK", (b'A' + p as u8) as char),
                part.to_vec(),
            )
        })
        .collect()
}

/// Run 2's touch and button test (`images/drivertest`, R1151): its bytes and
/// Calculator's card stem, the place it takes.
pub fn driver_test(root: &Path) -> Result<(Vec<u8>, String), String> {
    let pe = crate::arm_release(root).join("rp-drivertest.pe");
    let bytes = std::fs::read(&pe).map_err(|e| format!("{}: {e}", pe.display()))?;
    let (_, stem) = rp_today::program::PROGRAMS
        .iter()
        .find(|(name, _)| *name == "Calculator")
        .ok_or("no Calculator among the programs")?;
    Ok((bytes, String::from_utf8_lossy(stem).into_owned()))
}

/// The files the test's image runs with: this build's own, the test in
/// Calculator's place.
fn driver_test_files(root: &Path) -> Result<Vec<CardFile>, String> {
    let (test, stem) = driver_test(root)?;
    let mut files = card_files(root)?;
    let calculator = files
        .iter_mut()
        .find(|f| f.1 == stem)
        .ok_or("no Calculator among the card's files")?;
    calculator.0 = test;
    calculator.2 = "the drivers' test, in Calculator's place";
    Ok(files)
}

/// The test's files put on the X51v's card, those it doesn't hold yet, or
/// (`on` false) Calculator back. The image is then loaded by a file of
/// another name than `rp-today`: that name's load sends every app again,
/// Calculator over the test (found 2026-12-28, before a run).
pub fn put_driver_test(root: &Path, on: bool) -> Result<(), String> {
    let files = if on {
        driver_test_files(root)?
    } else {
        let (_, stem) = driver_test(root)?;
        let pe = crate::arm_release(root).join("rp-app-calculator.pe");
        let bytes = std::fs::read(&pe).map_err(|e| format!("{}: {e}", pe.display()))?;
        vec![(bytes, stem, "Calculator")]
    };
    let dir = root.join("target/load");
    std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    put_parts(root, &dir, files)
}

/// Every file `drivertest on` would have on the card: its SHA-256, size and
/// name, a line each, as built now. Nothing is sent: to be set against the
/// kit's before a run (a load itself writes the PC's time too, `RPTIM`).
pub fn list_driver_test(root: &Path) -> Result<(), String> {
    for (pack, stem, _) in driver_test_files(root)? {
        for (name, part) in parts(&stem, &pack) {
            println!(
                "{} {} {name}",
                String::from_utf8_lossy(&rp_crypto::hex(&rp_crypto::Sha256::digest(&part))),
                part.len()
            );
        }
    }
    Ok(())
}

/// Sends each file's parts the card doesn't hold yet.
fn put_parts(root: &Path, dir: &Path, files: Vec<CardFile>) -> Result<(), String> {
    for (pack, stem, what) in files {
        for (name, part) in parts(&stem, &pack) {
            let part = part.as_slice();
            let digest = rp_crypto::hex(&rp_crypto::Sha256::digest(part));
            let stamp = dir.join(format!("sent-{name}.txt"));
            if std::fs::read(&stamp).is_ok_and(|s| s == digest) {
                continue;
            }
            // The card may hold it already, put there another way (a kit
            // copied in drive mode, R695: the user waited ~25 minutes while
            // all ~95 went again): the loader's SHA-256 of its copy, read on
            // the device in ~90 ms, against ours.
            if !part.is_empty()
                && card_holds(root, &name, core::str::from_utf8(&digest).unwrap_or(""))
            {
                std::fs::write(&stamp, digest).map_err(|e| format!("{}: {e}", stamp.display()))?;
                continue;
            }
            let file = dir.join(&name);
            std::fs::write(&file, part).map_err(|e| format!("{}: {e}", file.display()))?;
            eprintln!("    card file ({what}): {name}, {} bytes", part.len());
            let sent = put(root, &file.to_string_lossy(), Some(&name));
            // The empty end marker matters only after a pack shrank: a
            // loader that refuses an empty file is told, not fatal.
            match sent {
                Err(e) if part.is_empty() => {
                    eprintln!("    {name} (the end marker) not written: {e}");
                    continue;
                }
                r => r?,
            }
            std::fs::write(&stamp, digest).map_err(|e| format!("{}: {e}", stamp.display()))?;
        }
    }
    Ok(())
}

/// Whether the card's `name` is these bytes already: the loader's `hash`
/// (size, CRC-32 and SHA-256 read on the device) against `digest` (hex).
/// A file it lacks, or any refusal, is not held.
fn card_holds(root: &Path, name: &str, digest: &str) -> bool {
    command_reply(root, &format!("hash {name}")).is_ok_and(|r| {
        r.split_whitespace()
            .skip_while(|w| *w != "sha256")
            .nth(1)
            .is_some_and(|h| h == digest)
    })
}

/// Compares the loader's SHA-256 (hex) of what it holds with ours of what
/// was sent.
pub fn check_digest(theirs: &str, sent: &[u8], what: &str) -> Result<(), String> {
    let ours = rp_crypto::hex(&rp_crypto::Sha256::digest(sent));
    if theirs.as_bytes() == ours {
        eprintln!(
            "    {what}: SHA-256 matches ({})",
            &theirs[..16.min(theirs.len())]
        );
        Ok(())
    } else {
        Err(format!(
            "{what}: the loader holds something else (SHA-256 {theirs}, sent {})",
            String::from_utf8_lossy(&ours)
        ))
    }
}

/// Sends a command to the resident loader (`drive rw` / `drive ro`) and
/// prints its reply.
/// An OS image (`target/os/...bin`) goes to the X51v only when the card
/// holds that build's own files (R774: kit os-0030 was loaded with its apps
/// never copied to the card, so the new shell ran the card's old apps: the
/// Music app refused as another layout, an old Settings app crashed the
/// shell, and a whole test was lost). The card's kit manifest (every file's
/// SHA-256, written by `os-build --stage` after the files are compared) is
/// hashed by the loader on the device (21 ms, no data over USB) and must
/// equal this build's. Anything else is refused, naming the step to run.
fn card_matches_kit(root: &Path, what: &str) -> Result<(), String> {
    let p = Path::new(what);
    let os_image = p.extension().is_some_and(|e| e == "bin")
        && p.components().any(|c| c.as_os_str() == "os")
        && p.components().any(|c| c.as_os_str() == "target");
    if !os_image {
        return Ok(());
    }
    let local = root.join("target/os/card/RetroPane/os/manifest.txt");
    let bytes = std::fs::read(&local).map_err(|e| format!("{}: {e}", local.display()))?;
    let want =
        String::from_utf8_lossy(&rp_crypto::hex(&rp_crypto::Sha256::digest(&bytes))).into_owned();
    let unstaged = "run `cargo xtask os-build --stage <card drive>` first (drive mode), then load";
    let reply = command_reply(root, "hash RetroPane/os/manifest.txt")
        .map_err(|e| format!("the card's kit couldn't be checked ({e}): {unstaged}"))?;
    let got = reply
        .split_whitespace()
        .skip_while(|w| *w != "sha256")
        .nth(1)
        .unwrap_or("");
    if got.eq_ignore_ascii_case(&want) {
        // Every app's file hashed on the device too: a copy in drive mode
        // can be lost under a manifest that arrived (R411's lost writes).
        let text = String::from_utf8_lossy(&bytes);
        let mut apps = 0;
        for line in text.lines().skip(1) {
            let mut w = line.split_whitespace();
            let (Some(sha), Some(size), Some(path)) = (w.next(), w.next(), w.next()) else {
                continue;
            };
            if !path.starts_with("AP") || size == "0" {
                continue;
            }
            let r = command_reply(root, &format!("hash {path}"))
                .map_err(|e| format!("{path} couldn't be checked on the card ({e}): {unstaged}"))?;
            let on_card = r
                .split_whitespace()
                .skip_while(|w| *w != "sha256")
                .nth(1)
                .unwrap_or("");
            if !on_card.eq_ignore_ascii_case(sha) {
                return Err(format!(
                    "{path} on the card isn't this kit's (the card's {}, the kit's {}): {unstaged}",
                    if on_card.is_empty() {
                        "missing"
                    } else {
                        on_card
                    },
                    &sha[..12]
                ));
            }
            apps += 1;
        }
        eprintln!(
            "    the card holds this kit's files: its manifest {} and all {apps} app files, hashed on the X51v",
            &want[..12]
        );
        Ok(())
    } else {
        Err(format!(
            "the card holds another build's files (its manifest {}, this kit's {}): {unstaged}",
            if got.is_empty() { "missing" } else { got },
            &want[..12]
        ))
    }
}

pub fn command(root: &Path, command: &str) -> Result<(), String> {
    let detail = command_reply(root, command)?;
    eprintln!("    {detail}");
    Ok(())
}

/// Prints the last run's log again (the loader's `log` command): for a log
/// lost on the way while Windows re-found the device.
pub fn last_log(root: &Path) -> Result<(), String> {
    let (lines, _) = query(root, "log")?;
    eprintln!("    the last run's log, from the loader:");
    for l in &lines {
        println!("{l}");
    }
    whole_from_card(root, &lines);
    Ok(())
}

/// `cargo xtask cf trace`: the CF drive's commands since the last pull (or
/// the loader's start), as the loader traced them (R43), saved under
/// `local/cftrace.txt` with the slot's events, and printed.
pub fn cf_trace(root: &Path) -> Result<(), String> {
    let (lines, reply) = query(root, "cf trace")?;
    let events = command_reply(root, "cf log").unwrap_or_default();
    let mut text = String::from("at_ms took_ms op lba blocks result\n");
    for l in &lines {
        text.push_str(l);
        text.push('\n');
    }
    text.push_str(&format!("{reply}\n{events}\n"));
    let dest = root.join("local").join("cftrace.txt");
    std::fs::write(&dest, &text).map_err(|e| format!("{}: {e}", dest.display()))?;
    print!("{text}");
    eprintln!("    saved as {}", dest.display());
    Ok(())
}

/// Sends a control command and returns the loader's reply (after `RPL OK `),
/// or why it failed.
pub fn command_reply(root: &Path, command: &str) -> Result<String, String> {
    let out = root.join("target/load");
    std::fs::create_dir_all(&out).map_err(|e| format!("{}: {e}", out.display()))?;
    let frame = out.join("command.frame");
    std::fs::write(&frame, control_frame_checked(command)?)
        .map_err(|e| format!("{}: {e}", frame.display()))?;
    let text = run_put(&frame)?;
    if text.contains("NOPORT") {
        return Err(format!("no RetroPane USB port ({VID_PID}) found"));
    }
    let reply = text
        .lines()
        .find_map(|l| l.trim_end().strip_prefix("REPLY "))
        .ok_or("no reply from the loader")?;
    if let Some(detail) = reply.strip_prefix("RPL OK ") {
        Ok(detail.to_string())
    } else {
        Err(format!("the loader refused `{command}`: {reply}"))
    }
}

/// Runs the checks waiting for the device, read-only and each well inside
/// the loader's run limit, and writes a report (target/device-check.txt):
/// the drive's counters, the SD DMA self-test verdict, the backlight level,
/// and a scan of the card's blocks not yet scanned, in short chunks. With
/// `with_owner` (someone at the device: it touches the CF socket): the CF
/// card. The audio check is an image of its own (`cargo xtask tone`).
pub fn device_check(root: &Path, with_owner: bool) -> Result<(), String> {
    let mut steps: Vec<(String, String)> = vec![
        ("drive".into(), "drive status".into()),
        ("SD DMA".into(), "card dma".into()),
        ("backlight".into(), "backlight".into()),
        ("file system".into(), "card check".into()),
    ];
    // The rest of the first FAT (docs/hw/sd.md), 400 blocks a command.
    let (first, last) = (15_074u32, 16_975u32);
    let mut at = first;
    while at <= last {
        let n = (last + 1 - at).min(400);
        steps.push((format!("scan {at}+{n}"), format!("card scan {at} {n}")));
        at += n;
    }
    if with_owner {
        steps.push(("CF card".into(), "cf".into()));
    }
    let mut report = String::new();
    let mut failed = 0;
    for (name, cmd) in &steps {
        eprintln!("    {name}: {cmd}");
        let line = match command_reply(root, cmd) {
            Ok(r) => format!("OK   {name}: {r}"),
            Err(e) if e.contains("no RetroPane USB port") => {
                return Err(format!("{e} (is the Axim docked and the loader running?)"));
            }
            Err(e) => {
                failed += 1;
                format!("FAIL {name}: {e}")
            }
        };
        eprintln!("    {line}");
        report.push_str(&line);
        report.push('\n');
    }
    if !with_owner {
        report.push_str(
            "(CF skipped: run with --with-owner when someone is at the device; the tone: cargo xtask tone)\n",
        );
    }
    let path = root.join("target/device-check.txt");
    std::fs::write(&path, &report).map_err(|e| format!("{}: {e}", path.display()))?;
    eprintln!("    report: {}", path.display());
    if failed > 0 {
        Err(format!("{failed} of {} checks failed", steps.len()))
    } else {
        Ok(())
    }
}

fn run_put(frame: &Path) -> Result<String, String> {
    run_refinding(&put_script(frame))
}

/// Runs a script that talks to the loader; when Windows has no port for the
/// Axim (it lost the device when an image handed back to the loader), runs
/// the restart task and tries once more. Every command goes through here,
/// so none of them needs a cable replug after a run.
fn run_refinding(script: &str) -> Result<String, String> {
    let out = powershell(script)?;
    let text = String::from_utf8_lossy(&out.stdout).into_owned();
    if !text.contains("NOPORT") {
        return Ok(text);
    }
    eprintln!("    no port yet: asking Windows to re-find the Axim");
    let _ = powershell(&format!("{}; Start-Sleep 6", kick_task()));
    let out = powershell(script)?;
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

/// What `cargo xtask install` puts on the card: (file in the kit, name on
/// the card). The loader is what HaRET starts (the kit's loader folder);
/// the icon pair is the card's drive icon on the PC; `device.ico` the
/// Axim's own (the CF card gets it too).
pub(crate) const KIT_FILES: [(&str, &str); 7] = [
    ("loader/retropane.bin", "retropane.bin"),
    ("loader/startup.txt", "startup.txt"),
    ("default.txt", "default.txt"),
    ("haret.exe", "haret.exe"),
    ("cards/sd/card-sd.ico", "card-sd.ico"),
    ("cards/sd/autorun.inf", "autorun.inf"),
    ("device.ico", "device.ico"),
];

/// Puts the kit's files on the card through the loader: each replaced,
/// or created if the card doesn't have it yet.
pub fn install(root: &Path) -> Result<(), String> {
    let kit = root.join("target/sdkit");
    for (local, name) in KIT_FILES {
        let path = kit.join(local);
        if !path.exists() {
            return Err(format!(
                "{} is missing: run cargo xtask sdkit first",
                path.display()
            ));
        }
        put(root, &path.display().to_string(), Some(name))?;
    }
    // The card's loader started from RAM at once (R462): left to a soft
    // reset, the old loader kept running, and since C77 an image started
    // by it never hands back (it passes no start token), so the next load
    // ran to the watchdog (2026-12-02). As `usbbench trial` does.
    eprintln!("    the card is up to date; starting its loader from RAM (no reset needed)");
    load(root, &kit.join(KIT_FILES[0].0).display().to_string(), false)
}

/// The CF card's folder for HaRET and the loader (reminder R27): Windows
/// Mobile starts `haret.exe` there, and HaRET boots `startup.txt` from its
/// own folder.
pub const CF_KIT_DIR: &str = "RetroPane";

/// R193's X50v USB test folder on the CF card: the same loader and HaRET,
/// with the opt-in script (`sdkit::X50V_USB_TXT`) as `startup.txt` and
/// `default.txt`. Started on the X50v only; the X51v keeps `RetroPane`.
pub const CF_X50V_DIR: &str = "RetroPaneX50v";

/// The X50v test folder's files: (the kit's file, the name on the card).
const X50V_FILES: [(&str, &str); 4] = [
    ("loader/retropane.bin", "retropane.bin"),
    ("haret.exe", "haret.exe"),
    ("x50v/startup.txt", "startup.txt"),
    ("x50v/startup.txt", "default.txt"),
];

/// The kit's boot files for the CF card: [`KIT_FILES`] less the SD card's
/// drive icon pair, from the same list, so the CF card can't get another
/// file under a boot file's name (2026-10-24: a hand copy put rp-probe
/// there as `retropane.bin`, and left `startup.txt` out).
pub fn cf_kit_files() -> Vec<(&'static str, &'static str)> {
    KIT_FILES
        .iter()
        .copied()
        .filter(|(local, _)| !local.starts_with("cards/"))
        .collect()
}

/// The CF card's drive icon pair, in the card's root (R67: a CF card our
/// tools prepared showed no icon on the PC; the SD card's pair is in
/// [`KIT_FILES`]). The loader guards both (`guard_with_icon` names
/// `autorun.inf` and the icon it points at).
const CF_ROOT_FILES: [(&str, &str); 2] = [
    ("cards/cf/card-compact-flash.ico", "card-compact-flash.ico"),
    ("cards/cf/autorun.inf", "autorun.inf"),
];

/// A file's `cf:` name: in `dir`, or the card's root when `dir` is empty.
fn cf_name(dir: &str, name: &str) -> String {
    if dir.is_empty() {
        format!("cf:{name}")
    } else {
        format!("cf:{dir}/{name}")
    }
}

/// Puts the kit's boot files on the CF card, in [`CF_KIT_DIR`], through the
/// loader (`cf:` names: the PC itself may not change them, the guard keeps
/// them, ADR-0014), each checked by its SHA-256 as the SD card's are, then
/// every file read back through the loader and compared byte for byte with
/// the kit's.
pub fn install_cf(root: &Path) -> Result<(), String> {
    let kit = root.join("target/sdkit");
    let folders = [
        (CF_KIT_DIR, cf_kit_files()),
        (CF_X50V_DIR, X50V_FILES.to_vec()),
        ("", CF_ROOT_FILES.to_vec()),
    ];
    for (_, files) in &folders {
        for (local, _) in files {
            if !kit.join(local).exists() {
                return Err(format!(
                    "{} is missing: run cargo xtask sdkit first",
                    kit.join(local).display()
                ));
            }
        }
    }
    for (dir, files) in &folders {
        for (local, name) in files {
            let on_card = cf_name(dir, name);
            put(root, &kit.join(local).display().to_string(), Some(&on_card))?;
        }
    }
    for (dir, files) in &folders {
        for (local, name) in files {
            let want = std::fs::read(kit.join(local)).map_err(|e| e.to_string())?;
            let on_card = cf_name(dir, name);
            let (lines, reply) = query(root, &format!("get {on_card}"))?;
            let got = decode_file(&lines, &reply)
                .map_err(|e| format!("{on_card} on the CF card: {e}"))?;
            if got != want {
                return Err(format!(
                    "{on_card} on the CF card differs from the kit's {local}"
                ));
            }
            eprintln!(
                "    {on_card}: {} bytes, read back from the card the same as {local}",
                got.len()
            );
        }
    }
    eprintln!(
        "    the CF card is up to date: in Windows Mobile, start haret.exe from the CF card's {CF_KIT_DIR} folder ({CF_X50V_DIR}: the X50v's USB test, R193, on the X50v only)"
    );
    Ok(())
}

/// Runs the check.
pub fn run() -> Result<(), String> {
    let out = powershell(&script())?;
    let text = String::from_utf8_lossy(&out.stdout);
    let o = parse(&text);
    let Some(port) = o.port else {
        return Err(format!(
            "no RetroPane USB port ({VID_PID}) found. Is the Axim running rp-usb with its cable plugged in? \
             The screen's status lines show what the PC has done so far.{}",
            stderr_note(&out.stderr)
        ));
    };
    eprintln!("    found the Axim on {port}");
    match o.banner.as_deref() {
        Some(BANNER) => eprintln!("    banner: {BANNER}"),
        Some(other) => eprintln!("    unexpected banner: {other:?}"),
        None => eprintln!("    no banner (the device didn't see the port open)"),
    }
    match o.echo.as_deref() {
        Some(PROBE) => {
            eprintln!("    echo OK: the USB link works both ways");
            Ok(())
        }
        Some(other) => Err(format!("echo came back wrong: {other:?}")),
        None => Err(format!("no echo from {port}{}", stderr_note(&out.stderr))),
    }
}

fn stderr_note(stderr: &[u8]) -> String {
    let s = String::from_utf8_lossy(stderr);
    let s = s.trim();
    // Serialized progress records (not errors) when PowerShell has no console.
    if s.is_empty() || (s.starts_with("#< CLIXML") && !s.contains("S=\"Error\"")) {
        String::new()
    } else {
        format!("\n    powershell said: {s}")
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_run_the_owner_watches_is_known_by_its_first_line() {
        // the line as the hal has it, so the two can't part
        let rt = include_bytes!("../../hal/pxa27x/src/rt.rs");
        assert!(super::needs_owner(rt));
        assert!(!super::needs_owner(b"RetroPane battery states"));
    }

    #[test]
    fn a_missing_piece_is_said_and_the_log_goes_on() {
        let s = rp_hal_x51v::cardlog::SECTOR;
        let mut sd = vec![0u8; 8 * s];
        sd[..5].copy_from_slice(b"head\n");
        sd[3 * s..3 * s + 5].copy_from_slice(b"tail\n");
        let j = String::from_utf8(super::join_whole(Some(&sd), Some(&[]))).unwrap();
        assert!(j.starts_with("head\n"), "{j}");
        assert!(j.contains("sectors 1 to 2 on neither card"), "{j}");
        assert!(j.ends_with("tail\n"), "{j}");
        let whole = String::from_utf8(super::join_whole(Some(b"a\nb\n"), None)).unwrap();
        assert_eq!(whole, "a\nb\n");
    }

    /// R1051: the relay keeps the X51v's second connection (`PIPE2`) apart
    /// from the first: its own pipe, counts and log lines (parsed by
    /// `the_relay_script_parses_and_waits_out_the_cradle`).
    #[test]
    fn the_relay_keeps_the_second_pipe_apart() {
        let p = std::path::Path::new("x");
        let s = super::relay_script(p, false, p, p, p);
        assert!(s.contains("$_ -eq 'PIPE2'"), "the second lane routed");
        assert!(s.contains("$script:pipes[$ln]"), "a pipe each");
        assert!(
            !s.contains("$script:pipe.") && !s.contains("$script:pipe "),
            "no shared pipe left"
        );
    }

    use super::of_image;

    /// 2026-12-18: `cardlog today` must take today-e6f4914a's run, the
    /// image under a build, and never a different image that starts alike.
    #[test]
    fn a_run_is_of_its_image_with_or_without_a_build() {
        assert!(of_image(b"today", "today"));
        assert!(of_image(b"today-e6f4914a", "today"));
        assert!(!of_image(b"todayish", "today"));
        assert!(!of_image(b"rp-today", "today"));
        assert!(!of_image(b"today-e6f4914a", "today-e6"));
    }

    /// A loader's room (C104): believed between the old loader's frame room
    /// and the largest image area, from its own reply only.
    #[test]
    fn a_loaders_room_is_believed_only_in_range() {
        let old = super::IMAGE_MAX - super::LOADER_PUT_SCRATCH;
        let largest = (crate::size::IMAGE_END - crate::size::IMAGE_BASE) as usize;
        let new = largest - super::LOADER_PUT_SCRATCH;
        assert_eq!(super::room_of(&format!("room {new}")), Some(new));
        assert_eq!(super::room_of(&format!(" room {old}\r\n")), Some(old));
        assert_eq!(super::room_of(&format!("room {}", old - 1)), None);
        assert_eq!(super::room_of(&format!("room {}", largest + 1)), None);
        for bad in [
            "",
            "room",
            "room -5",
            "room 9999999999999999999999",
            "rooms 1000000",
            "board ok",
        ] {
            assert_eq!(super::room_of(bad), None, "{bad}");
        }
    }

    /// The relay's address check (R382): every script's letters come as
    /// %XX, decoded strictly as UTF-8 (refused if not), then held to
    /// letters of any script with their marks, digits and ` ,.'#/-`, 2 to
    /// 60, case-sensitively (upper-case hex only, as the device sends it);
    /// only then asked of Photon. Checked in the source: running PowerShell
    /// here would pass by the device lock's guard (`devlock.rs`: only
    /// `fn powershell` may start it), and the run of 2026-11-23 (0adbd838)
    /// took every script and refused non-UTF-8, cut sequences, symbols and
    /// lower-case hex.
    #[test]
    fn the_relay_takes_addresses_of_every_script_and_nothing_else() {
        let src = include_str!("usb.rs");
        let start = src
            .find(&["function Address", "-Text($raw)"].concat())
            .expect("the check");
        let end = start
            + src[start..]
                .find(
                    "
}}
",
                )
                .expect("its end");
        let f = &src[start..end];
        for want in [
            r#"$raw -cnotmatch "^([A-Za-z0-9 ,.'#/-]|%[0-9A-F]{{2}}){{2,240}}$""#,
            "[Text.UTF8Encoding]::new($false, $true)",
            "catch {{ return $null }}",
            r#"$t -cnotmatch "^[\p{{L}}\p{{M}}\p{{N}} ,.'#/-]{{2,60}}$""#,
        ] {
            assert!(f.contains(want), "the check holds {want}");
        }
        assert!(src.contains(&["$q = Address", "-Text $line.Substring(11)"].concat()));
        assert!(src.contains(&["if ($null -eq $q) {{ Refuse 400 'not an ", "address'"].concat()));
    }

    /// The load's relay and its wait for the run hand the port over both
    /// ways (R398: runs today-0013 and today-0014 linked at 329 s or never,
    /// and the wait never saw the loader come back). The relay lets go
    /// the moment the loader speaks on the port; it restarts the device
    /// entry itself while no image port shows (the wait leaves that to it
    /// while it runs), and only after the load's script says the image is
    /// sent. Checked in the source (running PowerShell here would pass by
    /// the device lock's guard).
    #[test]
    fn the_relay_hands_the_port_back_and_finds_the_image_s_port() {
        let src = include_str!("usb.rs");
        assert!(src.contains(&["$line -eq 'RPL LOG' -or $line -like 'RPLO", "AD1*'"].concat()));
        assert!(src.contains(&["\"LOADER BACK: $line\"; ", "break"].concat()));
        assert!(src.contains(&["let _ = powershell(&kick", "_task());"].concat()));
        assert!(src.contains(&["{mark_sent}", "{stop}"].concat()));
        assert!(src.contains(&["sent.is_some_and(Path::", "exists)"].concat()));
    }

    /// The relay's script parses in Windows PowerShell (a script that
    /// doesn't parse runs not at all: the relay was gone for a whole device
    /// run twice, 6c23bd21 and R398), with the link's ping answered at once
    /// and the cradle waited out (R406, run today-0015).
    #[cfg(windows)]
    #[test]
    fn the_relay_script_parses_and_waits_out_the_cradle() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
        let p = std::path::Path::new("x");
        let script = relay_script(&root, false, p, p, p);
        assert!(script.contains("'PING'"));
        assert!(script.contains("out of the cradle"));
        // Reopen answers true or false only: its lines go through Say (a
        // bare string inside it joined its answer, and the relay read a
        // closed port 404 times after run today-0016 ended).
        let reopen = &script
            [script.find("function Reopen").unwrap()..script.find("function Answer").unwrap()];
        for l in reopen.lines() {
            let t = l.trim_start();
            let bare = t.starts_with('"')
                || t.starts_with('\'')
                || t.contains("{ '")
                || t.contains("{ \"");
            assert!(!bare, "a bare string in Reopen: {l}");
        }
        assert!(
            !script.contains("-not (Reopen)"),
            "Reopen's answer read as its last value"
        );
        let errors = parse_only_powershell(&script);
        assert!(
            errors.is_empty(),
            "the relay's script doesn't parse: {errors}"
        );
    }

    /// Windows PowerShell's parser over a script, run nowhere: the one
    /// PowerShell here besides `fn powershell`, and the device lock's guard
    /// (`devlock.rs`) holds it to the parser alone (no port, no device).
    #[cfg(windows)]
    fn parse_only_powershell(script: &str) -> String {
        let file = std::env::temp_dir().join(format!("rp-relay-parse-{}.ps1", std::process::id()));
        std::fs::write(&file, script).unwrap();
        let check = format!(
            "$e = $null; [void][System.Management.Automation.Language.Parser]::ParseFile('{}', [ref]$null, [ref]$e); $e | ForEach-Object {{ $_.Message }}; exit $e.Count",
            file.display()
        );
        let out = std::process::Command::new("powershell")
            .args(["-NoProfile", "-NonInteractive", "-Command", &check])
            .output()
            .expect("Windows PowerShell");
        let _ = std::fs::remove_file(&file);
        if out.status.success() {
            String::new()
        } else {
            String::from_utf8_lossy(&out.stdout).into_owned() + " "
        }
    }

    /// The relay takes every frame number RainViewer's two hours give
    /// (R184 step 2: 13 frames; a one-digit check refused 10-12 and the
    /// newest frames showed dry, run today-0054), and keeps all of them.
    #[test]
    fn the_relay_serves_all_thirteen_rain_frames() {
        let src = include_str!("usb.rs");
        // Two digits, and under the list's count (the tile branch that
        // held this check went with R184 step 3).
        let digits = ["$w[2] -notmatch '^", r"\d{{1,2}}$'"].concat();
        assert!(src.contains(&digits), "the frame number's digits");
        let count = ["$f -ge $script", ":rv.Count"].concat();
        assert!(src.contains(&count), "the frame number under the count");
        assert!(src.contains(&["Select-Object -Last ", "13)"].concat()));
        // A frame stitched and encoded on the PC (RPRN), one answer each.
        assert!(src.contains(&["'RA", "IN' {{"].concat()));
        assert!(src.contains(&["Add-Type -Path '{", "rain_cs}'"].concat()));
        assert!(src.contains(&["[RpRain]::", "Encode($tiles, $ox, $oy)"].concat()));
    }

    /// LegacySync's address goes to the X51v as LegacySync wrote it or not
    /// at all, and the relay's log never says it (its key opens the sound;
    /// LegacySync's `stream` is Windows' alone).
    #[cfg(windows)]
    #[test]
    fn the_relay_hands_over_legacysync_s_address_and_never_logs_it() {
        let p = std::path::Path::new("x");
        let s = relay_script(p, false, p, p, p);
        let at = s.find("'HUB' {").expect("the route");
        let route = &s[at..at + s[at..].find("'ICAL' {").expect("the next one")];
        assert!(
            route.contains(rp_legacysync::stream::serve::FOR_X51V),
            "{route}"
        );
        assert!(
            route.contains(r"'^https?://[A-Za-z0-9.:-]{1,100}/link\?k=[0-9a-f]{32}$'"),
            "{route}"
        );
        let said: Vec<&str> = route
            .lines()
            .map(str::trim_start)
            .filter(|l| l.contains("$u") && !l.starts_with("$u = "))
            .collect();
        assert_eq!(said.len(), 2, "{said:?}");
        assert!(said[0].starts_with("if ($u -cnotmatch "), "{said:?}");
        assert!(said[1].starts_with("Answer "), "{said:?}");
    }

    /// The relay checks the device's kept radar map by its CRC-32 and
    /// answers nothing when its own is the same (R184 step 3); the old
    /// tile branch (OpenStreetMap's tiles, whose policy forbids a shipped
    /// product, and single rain tiles) is gone: nothing asks for it.
    #[test]
    fn the_relay_checks_a_kept_map_and_serves_no_osm_tiles() {
        let src = include_str!("usb.rs");
        assert!(
            src.contains(
                &[
                    "$w.Length -eq 6 -and ('{{0:x8}}' -f [RpRain]::",
                    "Crc32($b)) -eq $w[5]"
                ]
                .concat()
            )
        );
        assert!(src.contains(&["Answer ([byte[]]", "@())"].concat()));
        assert!(
            src.contains(&["_$($z)_", "v2.rpml"].concat()),
            "version 2 maps cached apart"
        );
        assert!(!src.contains(&["tile.openstreet", "map.org"].concat()));
        assert!(!src.contains(&["'TI", "LE' {{"].concat()));
        let cs = include_str!("../../tools/maps/RpRain.cs");
        assert!(cs.contains("public static uint Crc32(byte[] b)"));
    }

    /// What a script says, run by Windows PowerShell with no device in reach:
    /// `devlock.rs` holds this to scripts that name no port.
    #[cfg(windows)]
    fn portless_powershell(script: &str, env: &[(&str, &std::path::Path)]) -> String {
        // Parts of the relay run by themselves, never the relay: no port.
        assert!(!script.contains("Ports") && !script.contains("SerialPort"));
        let out = std::process::Command::new("powershell")
            .args(["-NoProfile", "-NonInteractive", "-Command", script])
            .envs(env.iter().copied())
            .output()
            .expect("Windows PowerShell");
        String::from_utf8_lossy(&out.stdout).into_owned() + &String::from_utf8_lossy(&out.stderr)
    }

    /// R159: the weather service's rain file (made up by
    /// `tools/maps/mrms_sample.py`, not by the reader) read as Windows
    /// PowerShell runs it: the right points under the view, no radar told
    /// from no rain, two hours picked from the list, a cut file refused, and
    /// the frame the X51v's own parser takes.
    #[cfg(windows)]
    #[test]
    fn the_relay_draws_the_weather_service_s_rain_the_x51v_reads() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
        let out = std::env::temp_dir().join(format!("rp-mrms-{}.rprn", std::process::id()));
        let said = portless_powershell(MRMS_CHECK, &[("RP_ROOT", &root), ("RP_OUT", &out)]);
        let lines: Vec<&str> = said.lines().map(str::trim).collect();
        assert_eq!(
            lines,
            [
                "1 1 30",
                "0",
                "13 1798158000 1798164600 1798165080",
                "refused"
            ],
            "{said}"
        );
        let f = std::fs::read(&out).expect("the frame");
        let _ = std::fs::remove_file(&out);
        let mut px = vec![0u32; rp_weather::tiles::VIEW_W * rp_weather::tiles::VIEW_H];
        assert_eq!(rp_weather::rprn::decode(&f, &mut px), Ok(()));
        // Light green rain on its west, the scale's orange on its east.
        let row = rp_weather::tiles::VIEW_H / 2 * rp_weather::tiles::VIEW_W;
        let (w, e) = (px[row + 20], px[row + 460]);
        let part = |c: u32, sh: u32| c >> sh & 0xFF;
        assert!(part(w, 8) > part(w, 16) && part(w, 24) < 200, "{w:08X}");
        assert!(
            part(e, 16) > part(e, 8) && part(e, 24) > part(w, 24),
            "{e:08X}"
        );
    }

    /// No request the dock's relay makes names the user: not the account,
    /// no link; the services that demand a contact get the one the user
    /// wrote down, or aren't asked.
    #[test]
    fn no_request_of_the_relay_s_names_the_owner() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
        let at = |p: &str| std::fs::read_to_string(root.join(p)).expect(p);
        // (a path of this checkout may hold the name: none here does)
        let p = std::path::Path::new("x");
        let script = relay_script(p, false, p, p, p);
        let all = [
            ("the relay's script", script.clone()),
            ("RpRain.cs", at("tools/maps/RpRain.cs")),
            ("RpMrms.cs", at("tools/maps/RpMrms.cs")),
            ("RpTrim.cs", at("tools/relay/RpTrim.cs")),
            ("radar_layers.py", at("tools/maps/radar_layers.py")),
        ];
        for (what, text) in &all {
            let text = text.to_lowercase();
            for name in ["drakey", "github", "retropaneos-dev"] {
                assert!(!text.contains(name), "{what} holds {name}");
            }
        }
        assert!(script.contains("$ua = 'dock-relay/1.0'"));
        // (nor does a failed fetch pass for an empty answer)
        assert!(
            !script.contains(").Result"),
            "a task's Result in PowerShell"
        );
        // Every request names itself by `$ua` or `Name-For`, nothing else.
        for l in script.lines().filter(|l| l.contains("UserAgent")) {
            assert!(
                l.contains("UserAgent $ua") || l.contains("Name-For $url"),
                "{l}"
            );
        }
        for l in script
            .lines()
            .filter(|l| l.contains("Invoke-WebRequest") || l.contains("Invoke-RestMethod"))
        {
            assert!(l.contains("-UserAgent"), "{l}");
        }
    }

    /// The names themselves, as Windows PowerShell makes them.
    #[cfg(windows)]
    #[test]
    fn a_contact_goes_only_where_the_service_demands_one() {
        let dir = std::env::temp_dir().join(format!("rp-contact-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("local")).expect("a folder");
        let p = std::path::Path::new("x");
        let script = relay_script(&dir, false, p, p, p);
        let from = script.find("$ua = 'dock-relay").expect("the name");
        let end = from + script[from..].find("\"RELAY on").expect("its end");
        let ask = format!(
            "$ErrorActionPreference = 'Stop'\n$root = '{}'\n{}\nforeach ($u in 'https://api.met.no/a', 'https://musicbrainz.org/b', 'https://coverartarchive.org/c', 'https://api.rainviewer.com/d', 'https://nominatim.openstreetmap.org/e', 'https://met.no.example.com/f') {{ try {{ Name-For $u }} catch {{ 'not asked' }} }}",
            dir.display(),
            &script[from..end]
        );
        let names = || {
            portless_powershell(&ask, &[])
                .lines()
                .map(str::to_owned)
                .collect::<Vec<_>>()
        };
        let plain = "dock-relay/1.0";
        assert_eq!(
            names(),
            ["not asked", "not asked", plain, plain, plain, plain]
        );
        let file = dir.join("local").join("relay-contact.txt");
        std::fs::write(&file, "relay@example.com\n").expect("the file");
        let told = "dock-relay/1.0 (relay@example.com)";
        assert_eq!(names(), [told, told, plain, plain, plain, plain]);
        // A line that would break out of the header isn't one.
        std::fs::write(&file, "a) b\n").expect("the file");
        assert_eq!(names()[0], "not asked");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(windows)]
    const MRMS_CHECK: &str = r"
$ErrorActionPreference = 'Stop'
$m = Join-Path $env:RP_ROOT 'tools\maps'
Add-Type -Path (Join-Path $m 'RpRain.cs'),(Join-Path $m 'RpMrms.cs') -ReferencedAssemblies System.Drawing, System.Net.Http
$g = [IO.File]::ReadAllBytes((Join-Path $env:RP_ROOT 'shell\weather\tests\data\mrms-made-up.grib2.gz'))
# Seattle's view at zoom 7: 1 mm/h on its west, 30 on its east
$w = [RpMrms]::Cut($g, 7, 19, 43, 145, 206)
$r = [int]($w.Nj / 2) * $w.Ni
'{0} {1} {2}' -f $w.Covered(), $w.V[$r + 2], $w.V[$r + $w.Ni - 3]
# Mexico's: on the grid, past the radars
[RpMrms]::Cut($g, 7, 27, 55, 0, 100).Covered()
$l = New-Object 'Collections.Generic.List[long]'
for ($k = 0; $k -lt 70; $k++) { $l.Add(1798156800 + $k * 120) }
$p = [RpMrms]::Pick($l)
'{0} {1} {2} {3}' -f $p.Count, $p[0], $p[-2], $p[-1]
try { [void][RpMrms]::Cut([byte[]]$g[0..250], 7, 19, 43, 145, 206); 'taken' } catch { 'refused' }
[IO.File]::WriteAllBytes($env:RP_OUT, [RpMrms]::Encode($g, 7, 19, 43, 145, 206))
";

    /// Tempest's forecast is cut to exactly what the image reads (C103):
    /// the parser's own counts, so the relay never cuts an hour it shows.
    #[test]
    fn the_relay_cuts_tempest_to_the_hours_and_days_the_image_reads() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
        let p = std::path::Path::new("x");
        let src = relay_script(&root, false, p, p, p);
        assert!(src.contains("RpTrim.cs'"));
        let call = format!(
            "[RpTrim]::Arrays($b, [string[]]@('hourly', 'daily'), [int[]]@({}, {}))",
            rp_weather::HOURS,
            rp_weather::DAYS
        );
        assert!(src.contains(&call), "the cut's counts aren't the parser's");
        let cs = include_str!("../../tools/relay/RpTrim.cs");
        assert!(cs.contains("public static byte[] Arrays(byte[] json, string[] keys, int[] keep)"));
    }

    /// The restart task never shows a window over the work and runs
    /// nothing a user program could edit (2026-10-26).
    #[test]
    fn the_restart_task_runs_hidden_as_system_with_its_script_inline() {
        let r = restart_task_registration(RESTART_SCRIPT_TEXT);
        assert!(r.contains("-UserId 'SYSTEM' -LogonType ServiceAccount"));
        assert!(r.contains("-WindowStyle Hidden -EncodedCommand "));
        assert!(!r.contains("-File"), "no script file read at run time");
        assert!(RESTART_SCRIPT_TEXT.contains("pnputil /restart-device"));
    }

    use super::*;

    /// The CF card gets the loader under the loader's name, HaRET's two
    /// scripts, HaRET and the device's icon, all from the SD list, never
    /// the kit's top-level image (the probe) and never the SD card's drive
    /// icon.
    #[test]
    fn the_cf_kit_is_the_sd_kit_less_its_icon() {
        let cf = cf_kit_files();
        assert!(cf.contains(&("loader/retropane.bin", "retropane.bin")));
        assert!(cf.contains(&("loader/startup.txt", "startup.txt")));
        assert!(cf.contains(&("default.txt", "default.txt")));
        assert!(cf.contains(&("haret.exe", "haret.exe")));
        assert!(cf.contains(&("device.ico", "device.ico")));
        assert_eq!(cf.len(), 5);
        assert!(cf.iter().all(|(local, _)| *local != "retropane.bin"));
    }

    /// The CF card's root gets its own drive icon pair (R67), never the SD
    /// card's, and the names land in the root.
    #[test]
    fn the_cf_card_gets_its_own_icon_pair_in_its_root() {
        assert!(
            CF_ROOT_FILES
                .iter()
                .all(|(local, _)| local.starts_with("cards/cf/"))
        );
        assert!(CF_ROOT_FILES.contains(&("cards/cf/autorun.inf", "autorun.inf")));
        assert_eq!(cf_name("", "autorun.inf"), "cf:autorun.inf");
        assert_eq!(cf_name(CF_KIT_DIR, "haret.exe"), "cf:RetroPane/haret.exe");
    }

    /// Only the loader's "the frame stopped arriving" reply is resent: a
    /// refusal (a full card, a bad name) never is.
    #[test]
    fn only_a_short_frame_is_sent_again() {
        assert!(short_frame(
            "RPL ERR timeout: 772 of 836 bytes, then nothing for 2 s (usb rx 13060 B, count mismatches 0, out csr 4 bcr 0 ring 0)"
        ));
        assert!(!short_frame(
            "RPL ERR card is write-protected (lock switch)"
        ));
        assert!(!short_frame("RPL ERR timeout"));
        assert!(!short_frame("RPL OK 836 bytes in 12 ms"));
    }

    #[test]
    fn encodes_like_powershell_expects() {
        // "dir" as UTF-16LE is 64 00 69 00 72 00.
        assert_eq!(encode_command("dir"), "ZABpAHIA");
        assert_eq!(encode_command("ab"), "YQBiAA==");
    }

    /// R1105: the log of the run before never passes as this image's.
    #[test]
    fn the_run_befores_log_is_not_this_images() {
        let log = |name: &str| {
            vec![
                "[loader: image intact after the cache flush]".to_string(),
                format!("[loader: card log {name} in rplog/ on the SD and CF cards]"),
                "all steps OK".to_string(),
            ]
        };
        let flip = "C:/images/night-2700g-flip.bin";
        let said = its_own_log(&log("night-2700g-line-0001"), flip).unwrap_err();
        assert!(said.contains("night-2700g-line-0001"), "{said}");
        assert!(its_own_log(&log("night-2700g-flip-0002"), flip).is_ok());
        assert!(its_own_log(&log("today-0276"), "target/os/rp-today.bin").is_ok());
        assert!(
            its_own_log(&log("run-0003"), flip).is_ok(),
            "a name lost on its way"
        );
        assert!(
            its_own_log(&["all steps OK".into()], flip).is_ok(),
            "no card log kept"
        );
    }

    /// READY before the run log is not a hang (2026-10-15: a deliberate
    /// crash was reported as a watchdog reset): only the loader's own
    /// record decides.
    #[test]
    fn a_restart_is_judged_by_the_loaders_record_not_by_a_missing_log() {
        let crashed = vec![
            "PANIC deliberate test panic".to_string(),
            "[the image crashed: report kept on the card as crashlog.txt]".to_string(),
        ];
        let lines = after_restart(Ok(crashed)).unwrap();
        let verdict = run_verdict(&lines).unwrap_err();
        assert!(verdict.contains("crashed"), "{verdict}");
        assert!(!verdict.contains("watchdog"), "{verdict}");
        assert!(run_verdict(&after_restart(Ok(vec!["all steps OK".into()])).unwrap()).is_ok());
        let hung = vec!["[the image did not return: it hung and the device was reset]".into()];
        assert!(run_verdict(&hung).unwrap_err().contains("watchdog"));
        let reset = after_restart(Err(
            "the loader refused `log`: RPL ERR log: no image has run since the loader started"
                .into(),
        ))
        .unwrap_err();
        assert!(reset.contains("device was reset"), "{reset}");
        let unknown = after_restart(Err("no reply from the loader".into())).unwrap_err();
        assert!(
            !unknown.contains("watchdog") && !unknown.contains("hung"),
            "{unknown}"
        );
    }

    #[test]
    fn parses_a_good_run() {
        let o = parse(
            "PORT COM7\r\nBANNER RetroPane 26 USB console OK\r\nECHO RetroPane echo test 26\r\n",
        );
        assert_eq!(o.port.as_deref(), Some("COM7"));
        assert_eq!(o.banner.as_deref(), Some(BANNER));
        assert_eq!(o.echo.as_deref(), Some(PROBE));
    }

    #[test]
    fn parses_a_missing_port() {
        let o = parse("NOPORT\r\n");
        assert_eq!(o.port, None);
    }

    #[test]
    fn the_script_looks_for_our_ids() {
        assert!(script().contains("USB\\VID_1209&PID_0001*"));
        assert!(load_script(Path::new("x.frame")).contains("USB\\VID_1209&PID_0001*"));
    }

    /// The card log's name goes in the same send as the image: its reply
    /// comes first and is set apart, the image's is the one acted on.
    #[test]
    fn a_name_sent_with_the_image_has_its_reply_set_apart() {
        let s = load_script_opts(Path::new("x.frame"), true, 2, None);
        assert!(s.contains("$early = 1"));
        assert!(s.contains("\"EARLY \" + $l"));
        assert!(load_script(Path::new("x.frame")).contains("$early = 0"));
    }

    #[test]
    fn the_log_wait_kicks_the_device_restart_task() {
        let s = load_script(Path::new("x.frame"));
        assert!(s.contains("schtasks /Run /TN 'RetroPane USB restart'"));
    }

    /// The rule (2026-10-26): nothing pops up over the work. The task is
    /// started only when it runs as SYSTEM (no window can show), from
    /// every place that starts it.
    #[test]
    fn a_refused_kick_never_ends_the_script_and_the_user_may_start_the_task() {
        let k = kick_task();
        assert!(k.contains("try {"), "{k}");
        assert!(k.contains("$ErrorActionPreference = 'Continue'"), "{k}");
        let r = restart_task_registration("x");
        assert!(r.contains("SetSecurityDescriptor"), "{r}");
        assert!(r.contains(&format!("(A;;{START_RIGHTS};;;")), "{r}");
        // Read and execute only: no write, delete or change of owner.
        assert_eq!(START_RIGHTS, "0x1200a9");
    }

    #[test]
    fn the_restart_task_is_started_only_when_it_runs_hidden() {
        let k = kick_task();
        assert!(k.contains("$rt.Principal.UserId -eq 'SYSTEM'"));
        let src = include_str!("usb.rs");
        let starts = src.matches("schtasks /Run /TN").count();
        assert_eq!(starts, 3, "one start in kick_task, two in its tests");
    }

    #[test]
    fn the_put_script_waits_for_one_reply_line() {
        let s = put_script(Path::new("p.frame"));
        assert!(s.contains("ReadAllBytes('p.frame')"));
        assert!(s.contains("-match '^RPL (OK|ERR)'"));
        assert!(!s.contains("schtasks"), "no reconnect dance for a put");
    }

    #[test]
    fn a_pushed_run_log_is_not_a_reply() {
        // The loader sends the last run's log (RPL LOG.. RPL END) by itself
        // when the port opens; its end marker once passed for `log`'s reply,
        // twice: the second time its start marker was lost. Only OK and ERR
        // lines are replies.
        for s in [
            put_script(Path::new("p.frame")),
            query_script(Path::new("q.frame")),
        ] {
            let skip = s.find("if ($pushed)").expect("pushed log skipped");
            assert!(skip < s.find("-match '^RPL (OK|ERR)'").unwrap());
        }
    }

    #[test]
    fn a_loader_is_known_by_its_ready_line() {
        assert!(is_loader(b"..\x00RPLOAD1 READY\r\n.."));
        assert!(!is_loader(b"RPLOAD1 READ"));
    }

    #[test]
    fn load_paths_are_quoted_for_powershell() {
        let s = load_script(Path::new("C:/it's/x.frame"));
        assert!(s.contains("ReadAllBytes('C:/it''s/x.frame')"));
    }
}

#[cfg(test)]
mod command_length_tests {
    use super::control_frame_checked;

    #[test]
    fn a_command_the_loader_cannot_take_is_refused_on_the_pc() {
        let max = rp_loadproto::COMMAND_MAX;
        let at = "g".repeat(max);
        assert_eq!(
            control_frame_checked(&at),
            Ok(rp_loadproto::control_frame(&at))
        );
        let over = "g".repeat(max + 1);
        let err = control_frame_checked(&over).unwrap_err();
        assert!(err.contains(&format!("{} bytes", max + 1)), "{err}");
        // The command that met the old 32-byte limit (2026-10-23) fits now;
        // one past 64 doesn't.
        assert!(control_frame_checked("get rp-wmprobe/rp-wm-baseline.txt").is_ok());
        assert!(control_frame_checked(&format!("get {}", "d/".repeat(31))).is_err());
        assert!(control_frame_checked("get rp-wmprobe/rp-wmprobe.txt").is_ok());
    }
}

/// The files a format keeps on each card (the loader's own list, ADR-0036
/// Q4 A), plus the icon `autorun.inf` names: what `format` saves to the PC
/// first.
fn format_keep(unit: &str) -> &'static [&'static str] {
    if unit == "cf" {
        &[
            "cf:RetroPane/retropane.bin",
            "cf:RetroPane/haret.exe",
            "cf:RetroPane/startup.txt",
            "cf:RetroPane/default.txt",
            "cf:autorun.inf",
        ]
    } else {
        &[
            "retropane.bin",
            "haret.exe",
            "startup.txt",
            "default.txt",
            "autorun.inf",
        ]
    }
}

/// The loader's `format` command for `cargo xtask format <sd|cf> <fs>
/// [--cluster <KiB>] [--label <name>] [--wipe-boot]`, or a usage error.
pub fn format_command(args: &[String]) -> Result<String, String> {
    const USAGE: &str = "usage: cargo xtask format <sd|cf> <auto|fat12|fat16|fat32|exfat> [--cluster <KiB>] [--label <name>] [--wipe-boot] [--yes]";
    let (Some(unit), Some(fs)) = (args.first(), args.get(1)) else {
        return Err(USAGE.into());
    };
    if !matches!(unit.as_str(), "sd" | "cf")
        || !matches!(
            fs.to_ascii_lowercase().as_str(),
            "auto" | "fat12" | "fat16" | "fat32" | "exfat"
        )
    {
        return Err(USAGE.into());
    }
    let mut cmd = format!("format {unit} {}", fs.to_ascii_lowercase());
    let mut rest = args[2..].iter();
    while let Some(a) = rest.next() {
        match a.as_str() {
            "--cluster" => {
                let kib = rest
                    .next()
                    .and_then(|k| k.parse::<u32>().ok())
                    .ok_or(USAGE)?;
                cmd.push_str(&format!(" cluster {kib}"));
            }
            "--label" => {
                let label = rest.next().ok_or(USAGE)?;
                if label.is_empty() || label.contains(char::is_whitespace) {
                    return Err("the label is one word (up to 11 characters)".into());
                }
                cmd.push_str(&format!(" label {label}"));
            }
            "--wipe-boot" => cmd.push_str(" wipe-boot"),
            "--yes" => {}
            _ => return Err(USAGE.into()),
        }
    }
    Ok(cmd)
}

/// `cargo xtask format`: shows what the loader would do (nothing written);
/// with `--yes`, saves the card's boot files and icon under
/// `local/format-backup/<unit>-<time>/` (a second copy beside the one the
/// loader keeps in RAM), then formats.
pub fn format(root: &Path, args: &[String]) -> Result<(), String> {
    let cmd = format_command(args)?;
    let plan = command_reply(root, &format!("{cmd} plan"))?;
    eprintln!("    {plan}");
    if !args.iter().any(|a| a == "--yes") {
        eprintln!(
            "    nothing written: add --yes to format (the card's boot files are saved to local/ first)"
        );
        return Ok(());
    }
    let unit = args[0].as_str();
    if !args.iter().any(|a| a == "--wipe-boot") {
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs());
        let dir = root
            .join("local/format-backup")
            .join(format!("{unit}-{stamp}"));
        std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        let mut names: Vec<String> = format_keep(unit).iter().map(|s| (*s).to_string()).collect();
        let mut i = 0;
        while i < names.len() {
            let name = names[i].clone();
            i += 1;
            let leaf = name.rsplit(['/', ':']).next().unwrap_or(&name);
            let dest = dir.join(leaf);
            match query(root, &format!("get {name}")) {
                Ok((lines, reply)) => {
                    let data = decode_file(&lines, &reply)?;
                    std::fs::write(&dest, &data).map_err(|e| format!("{}: {e}", dest.display()))?;
                    eprintln!("    saved {name} ({} bytes)", data.len());
                    if leaf.eq_ignore_ascii_case("autorun.inf")
                        && let Some(icon) = autorun_icon(&data)
                    {
                        let prefix = if unit == "cf" { "cf:" } else { "" };
                        names.push(format!("{prefix}{icon}"));
                    }
                }
                Err(e) if e.contains("not found") => eprintln!("    {name}: not on the card"),
                Err(e) => return Err(format!("saving {name} before the format: {e}")),
            }
        }
        eprintln!("    a copy is in {}", dir.display());
    }
    let done = command_reply(root, &cmd)?;
    eprintln!("    {done}");
    Ok(())
}

/// The icon an `autorun.inf` names, as the loader reads it: a plain file
/// name in the root, an index after a comma dropped.
fn autorun_icon(text: &[u8]) -> Option<String> {
    let text = String::from_utf8_lossy(text);
    let line = text
        .lines()
        .map(str::trim)
        .find(|l| l.len() > 5 && l[..5].eq_ignore_ascii_case("icon="))?;
    let name = line[5..].split(',').next()?.trim();
    let plain = |c: char| c.is_ascii_alphanumeric() || "._-".contains(c);
    ((1..=32).contains(&name.len()) && name.chars().all(plain)).then(|| name.to_string())
}

#[cfg(test)]
mod format_tests {
    use super::*;

    #[test]
    fn a_hash_reply_gives_the_size_and_digest() {
        let sha = "ab".repeat(32);
        assert_eq!(
            parse_hash(&format!(
                "hash 36962304 bytes crc e758cb61 sha256 {sha} in 812 ms"
            )),
            Some((36_962_304, sha.clone()))
        );
        assert_eq!(parse_hash("hash x bytes"), None);
        assert_eq!(
            parse_hash(&format!("hash 1 bytes crc 0 sha256 {}", &sha[..63])),
            None
        );
        assert_eq!(
            parse_hash("1 bytes crc 0"),
            None,
            "a get reply is not a hash"
        );
    }

    #[test]
    fn the_loader_command_is_built_from_the_flags() {
        let a = |s: &str| s.split(' ').map(String::from).collect::<Vec<_>>();
        assert_eq!(format_command(&a("sd fat32")).unwrap(), "format sd fat32");
        assert_eq!(
            format_command(&a("cf exFAT --cluster 128 --label CF8GB --wipe-boot --yes")).unwrap(),
            "format cf exfat cluster 128 label CF8GB wipe-boot"
        );
        for bad in [
            "",
            "sd",
            "usb fat32",
            "sd ntfs",
            "sd fat32 --cluster",
            "sd fat32 --cluster x",
            "sd fat32 --what",
        ] {
            assert!(format_command(&a(bad)).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn the_icon_named_by_autorun_inf_is_read_as_the_loader_reads_it() {
        assert_eq!(
            autorun_icon(b"[autorun]\r\nicon=card-sd.ico\r\n").as_deref(),
            Some("card-sd.ico")
        );
        assert_eq!(
            autorun_icon(b"[autorun]\r\nICON = x.ico,0\r\n"),
            None,
            "spaces before ="
        );
        assert_eq!(
            autorun_icon(b"[autorun]\r\nIcon=pda.ico,0\r\n").as_deref(),
            Some("pda.ico")
        );
        assert_eq!(autorun_icon(b"icon=..\\boot\\x.ico"), None);
        assert_eq!(autorun_icon(b"icon=a/b.ico"), None);
        assert_eq!(autorun_icon(b"label=X51V"), None);
    }

    /// R1097: a staged kit loaded by its file has rp-today's relay and wait.
    #[test]
    fn a_staged_kit_is_rp_today() {
        assert!(super::is_today("rp-today"));
        assert!(super::is_today("target/os/rp-today.bin"));
        assert!(!super::is_today("target/os/os.bin"));
        assert!(!super::is_today("rp-light"));
    }

    #[test]
    fn an_image_that_asks_for_the_relay_gets_it_whatever_its_name() {
        assert!(super::wants_relay(
            b"\0\0net: USB serial up, waiting for the PC's relay (cargo xtask net)\0"
        ));
        assert!(!super::wants_relay(b"rp-light: no network here"));
        assert!(!super::wants_relay(b""));
    }

    /// R1216: the PC's time a load sends is this minute, in a file the
    /// shell's clock reads, whatever name the shell was loaded by.
    #[test]
    fn a_load_s_time_is_the_pc_s_now() {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_secs() as i64
            / 60;
        let (file, stem, _) = super::pc_time();
        assert_eq!(stem, "RPTIM");
        let local = rp_today::clock::from_card(&file).expect("read by the clock");
        let utc = local - i64::from(super::local_offset_minutes());
        assert!((now..=now + 1).contains(&utc), "{utc} is not {now}");
    }
}

/// `cargo xtask net`: the dock's **dev-only** relay (R132, quality audit C95; the
/// ruling 2026-10-31: TLS at the PC while developing, on the device before
/// anything is live). While a RetroPane image runs with its USB serial port up, it
/// answers the image's questions (docs/design/weather-settings-build.md "The dock
/// link, version 2"): `LOAD` / `SAVE` the Weather settings
/// (`local/weather-settings.bin`, never the key), `FIND` a place (Open-Meteo's
/// geocoder), `HERE` (Windows' location, named by Nominatim), `CLIP` (the
/// clipboard's first line), `OPENMETEO` / `METNO` forecasts for a position, `PACK
/// <offset>` (the default icon pack's file the build made, 192 KiB a question, for
/// an image with no card: option C), `TEMPEST` (the key in
/// `local/tempest-key.txt`, never committed, never over USB), `HISTORY` (the
/// station's last day, its rows cut to the fields the image reads). Each is a
/// fixed URL; the device's arguments are checked (a place name's characters,
/// positions in range). Answers are `RPNET <status> <length>` then the body.
/// `--canned` answers from the recorded samples. It ends when the port goes.
/// Prints what it did, never the key.
pub fn net(root: &std::path::Path, canned: bool) -> Result<(), String> {
    net_for(root, canned, 60, None)
}

/// `cargo xtask net --always`: the dock's relay with no end (2026-12-06:
/// the dock's internet must be there whenever the user tests; a session
/// relay ran out, or was stopped, mid-run more than once). It waits for
/// the image's port, serves it, and waits again when it goes (Game Mode,
/// a reset, the loader), for as long as it runs. One on the PC
/// ([`crate::devlock::relay_lock`]); a load beside it leaves the image to
/// it. The Tempest key and settings are read again at each port.
///
/// `mine`: in LegacySync's place (`net --mine`), which serves the X51v
/// from Windows' start (R1141) and takes over again when this ends.
pub fn net_always(root: &std::path::Path, mine: bool) -> Result<(), String> {
    let dir = crate::devlock::dir();
    note_checkout(root, &dir);
    let lock = if mine {
        crate::devlock::relay_mine(&dir)?.map(Vec::from)
    } else {
        crate::devlock::relay_lock(&dir)?.map(|l| vec![l])
    };
    let Some(_lock) = lock else {
        eprintln!("    net: a relay already runs on this PC; it serves the image's port");
        return Ok(());
    };
    eprintln!("    net: always on: waiting for the image's port");
    let mut served = 0u32;
    loop {
        match net_for(root, false, 3600, None) {
            Ok(()) => {
                served += 1;
                eprintln!("    net: the port went ({served} times served); waiting for it again");
            }
            Err(e) if e.contains("no RetroPane port") => {}
            Err(e) => {
                eprintln!("    net: {e}; trying again in 5 s");
                std::thread::sleep(std::time::Duration::from_secs(5));
            }
        }
    }
}

/// The checkout LegacySync's dock answers from where it has no file of its
/// own (R1141): the main one, never a worktree that is removed.
fn note_checkout(root: &std::path::Path, dir: &std::path::Path) {
    let main = std::fs::read_to_string(root.join(".git"))
        .ok()
        .and_then(|g| crate::localart::main_checkout(&g))
        .unwrap_or_else(|| root.to_path_buf());
    let _ = std::fs::create_dir_all(dir);
    let _ = std::fs::write(
        dir.join(rp_legacysync::dock::CHECKOUT),
        main.display().to_string(),
    );
}

/// `cargo xtask relay-start`: [`net_always`] started on its own, hidden
/// (no window over the owner's work), outliving the command and the
/// session that ran it. It runs from a copy of this xtask
/// (`%LOCALAPPDATA%\RetroPane\relay`), so building xtask again is never
/// blocked by the running relay. Nothing is started if one runs.
pub fn relay_start(root: &std::path::Path) -> Result<(), String> {
    let dir = crate::devlock::dir();
    note_checkout(root, &dir);
    if crate::devlock::relay_lock(&dir)?.is_none() {
        eprintln!("    the dock's relay already runs");
        return Ok(());
    }
    let home = dir.join("relay");
    std::fs::create_dir_all(&home).map_err(|e| format!("{}: {e}", home.display()))?;
    let me = std::env::current_exe().map_err(|e| e.to_string())?;
    // A name per start: the copy a running relay uses is never overwritten.
    let exe = home.join(format!("xtask-relay-{}.exe", std::process::id()));
    std::fs::copy(&me, &exe).map_err(|e| format!("{}: {e}", exe.display()))?;
    let log = home.join("relay.log");
    let out = std::fs::File::create(&log).map_err(|e| format!("{}: {e}", log.display()))?;
    let err = out.try_clone().map_err(|e| e.to_string())?;
    let mut cmd = Command::new(&exe);
    cmd.args(["net", "--always"])
        .current_dir(root)
        .stdin(std::process::Stdio::null())
        .stdout(out)
        .stderr(err);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // No window, and apart from this console (a closed terminal or an
        // ended session doesn't end it).
        const DETACHED_PROCESS: u32 = 0x0000_0008;
        const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
        cmd.creation_flags(CREATE_NO_WINDOW | DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP);
    }
    let child = cmd.spawn().map_err(|e| format!("{}: {e}", exe.display()))?;
    eprintln!(
        "    the dock's relay runs on its own (pid {}), its log in {}",
        child.id(),
        log.display()
    );
    // Old copies no relay uses any more (a running one can't be removed).
    if let Ok(rd) = std::fs::read_dir(&home) {
        for e in rd.flatten() {
            if e.path() != exe && e.file_name().to_string_lossy().starts_with("xtask-relay-") {
                let _ = std::fs::remove_file(e.path());
            }
        }
    }
    Ok(())
}

/// `cargo xtask net --wait <secs>`: the relay for a whole session with no
/// load (the OS build started from the card, the kit 2026-12-05 had no
/// internet: nothing on the PC answered). It waits for the OS's port (the
/// loader's is another device: never opened, so the card start's
/// countdown hears nothing), serves it, and when the port goes (Game
/// Mode, back to the loader) waits again, until `secs` run out.
pub fn net_session(root: &std::path::Path, secs: u64) -> Result<(), String> {
    let Some(_lock) = crate::devlock::relay_lock(&crate::devlock::dir())? else {
        eprintln!("    net: a relay already runs on this PC; it serves the image's port");
        return Ok(());
    };
    let start = std::time::Instant::now();
    let mut served = 0u32;
    loop {
        let left = secs.saturating_sub(start.elapsed().as_secs());
        if left == 0 {
            eprintln!("    net: the session's {secs} s are over ({served} times served)");
            return Ok(());
        }
        match net_for(root, false, left, None) {
            Ok(()) => {
                served += 1;
                eprintln!("    net: the port went; waiting for it again");
            }
            Err(e) if e.contains("no RetroPane port") => {
                eprintln!("    net: the session's {secs} s are over ({served} times served)");
                return Ok(());
            }
            Err(e) => {
                eprintln!("    net: {e}; waiting again");
                std::thread::sleep(std::time::Duration::from_secs(2));
            }
        }
    }
}

/// `cargo xtask home`: RetroPane back to the loader from the PC
/// (2026-12-05; before it only the Start menu could). A running relay sends
/// `RPCMD HOME` between answers; with none, the line goes straight onto the
/// OS's own port (never the loader's). Done when the loader's port is back.
/// Development images only: a shipped OS has no such entry and refuses the
/// line.
pub fn home(root: &std::path::Path) -> Result<(), String> {
    let req = root.join("target").join("load").join("home-request");
    std::fs::create_dir_all(req.parent().unwrap_or(root)).map_err(|e| e.to_string())?;
    // (LegacySync's, whichever checkout asks: R1141)
    let shared = crate::devlock::dir().join(rp_legacysync::dock::HOME);
    let loader_up = format!(
        "if (Get-CimInstance Win32_PnPEntity | Where-Object {{ $_.Status -eq 'OK' -and $_.PNPDeviceID -like 'USB\\{VID_PID}*' -and $_.PNPDeviceID -like '*MI_*' -and $_.Name -match '\\(COM\\d+\\)' }}) {{ 'LOADER' }}"
    );
    let direct = format!(
        r#"$d = Get-CimInstance Win32_PnPEntity | Where-Object {{ $_.Status -eq 'OK' -and (($_.PNPDeviceID -like 'USB\{VID_PID}*' -and $_.PNPDeviceID -notlike '*MI_*') -or $_.PNPDeviceID -like 'USB\{VID_PID_CARDS}*') -and $_.Name -match '\(COM\d+\)' }} | Select-Object -First 1
if (-not $d) {{ 'NOPORT'; exit 0 }}
$p = [regex]::Match($d.Name, 'COM\d+').Value
try {{
    $sp = New-Object System.IO.Ports.SerialPort $p, 115200
    $sp.DtrEnable = $true
    $sp.Open()
    $sp.Write("RPCMD HOME`n")
    Start-Sleep -Milliseconds 200
    $sp.Close()
    "SENT $p"
}} catch {{ "HELD $($_.Exception.Message)" }}"#
    );
    if String::from_utf8_lossy(&powershell_beside(&loader_up, false)?.stdout).contains("LOADER") {
        eprintln!("    the loader is already up");
        return Ok(());
    }
    for f in [&req, &shared] {
        std::fs::write(f, b"RPCMD HOME\n").map_err(|e| format!("{}: {e}", f.display()))?;
    }
    let start = std::time::Instant::now();
    let mut last_direct: Option<std::time::Instant> = None;
    while start.elapsed().as_secs() < 30 {
        std::thread::sleep(std::time::Duration::from_secs(1));
        if String::from_utf8_lossy(&powershell_beside(&loader_up, false)?.stdout).contains("LOADER")
        {
            let _ = std::fs::remove_file(&req);
            let _ = std::fs::remove_file(&shared);
            eprintln!(
                "    RetroPane went back to the loader in {} s",
                start.elapsed().as_secs()
            );
            return Ok(());
        }
        // No relay took the request in 3 s: straight to the OS's port.
        if req.exists()
            && shared.exists()
            && start.elapsed().as_secs() >= 3
            && last_direct.is_none_or(|t| t.elapsed().as_secs() >= 4)
        {
            last_direct = Some(std::time::Instant::now());
            let out = powershell_beside(&direct, false)?;
            eprintln!(
                "    no relay took it: {}",
                String::from_utf8_lossy(&out.stdout).trim()
            );
        }
    }
    let _ = std::fs::remove_file(&req);
    let _ = std::fs::remove_file(&shared);
    Err("RetroPane didn't go back to the loader in 30 s (is a development image running with its USB up?)".into())
}

/// Whether `what` (an image's name, or its file) is rp-today (R1097).
fn is_today(what: &str) -> bool {
    Path::new(what)
        .file_stem()
        .is_some_and(|s| s.eq_ignore_ascii_case("rp-today"))
}

/// Whether an image waits for the dock's relay: it holds the line it logs
/// when nothing answers. Read from the image itself, so the OS build's
/// `os.bin` loaded by path gets the relay as `rp-today` by name does (the
/// kit's run 2026-12-05 loaded os.bin and had no internet all run).
fn wants_relay(payload: &[u8]) -> bool {
    const ASKS: &[u8] = b"waiting for the PC's relay";
    payload.windows(ASKS.len()).any(|w| w == ASKS)
}

/// [`net`], looking for the image's port for up to `wait_secs` (a load's
/// relay looks as long as the load waits for the run: the image comes up
/// after the image is sent and started, often past a minute).
fn net_for(
    root: &std::path::Path,
    canned: bool,
    wait_secs: u64,
    sent: Option<&Path>,
) -> Result<(), String> {
    // The Tempest key (optional: without it Tempest questions are
    // refused), the settings kept between runs, the recorded answers
    // `--canned` gives.
    let key = root.join("local").join("tempest-key.txt");
    let store = root.join("local").join("weather-settings.bin");
    // The default icon pack (option C): copied where the script reads it,
    // none if the build didn't make it (no art in local/).
    let pack = root.join("target").join("load").join("relay-rp-icons0.pak");
    if let Ok(b) = crate::emu::today_output(&crate::arm_release(root), "rp-icons0.pak") {
        std::fs::create_dir_all(root.join("target").join("load")).map_err(|e| e.to_string())?;
        std::fs::write(&pack, b).map_err(|e| format!("{}: {e}", pack.display()))?;
    } else {
        let _ = std::fs::remove_file(&pack);
    }
    if !canned {
        map_index_ahead(root);
    }
    let script = relay_script(root, canned, &key, &store, &pack);
    relay_wait(&script, wait_secs, sent)
}

/// The map drawer's index built while the relay looks for the port (R472:
/// `tools/maps/radar_layers.py --index`, a few seconds once after Natural
/// Earth's files change, nothing after), so a contact's first map never
/// waits for it. Not waited on and no window; a failure only leaves the
/// first map to build it.
fn map_index_ahead(root: &std::path::Path) {
    let maps = root.join("local").join("maps");
    if !maps.join("ne").exists() {
        return;
    }
    let mut cmd = Command::new("python");
    cmd.arg("-I")
        .arg(root.join("tools").join("maps").join("radar_layers.py"))
        .arg("--index")
        .arg(&maps)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    let _ = cmd.spawn();
}

/// The relay's PowerShell script (its own function so a test parses it:
/// a script that doesn't parse runs not at all, and the relay was gone for
/// a whole device run twice, 6c23bd21 and R398).
/// The relay's cover lookup (R749), PowerShell: its functions as they go
/// into the relay's script, and as `cargo xtask cover-find` runs them on
/// their own.
///
/// What MusicBrainz Picard and foobar2000 do is ask MusicBrainz for the
/// release and take the Cover Art Archive's picture as it comes (any size,
/// progressive or not, PNG or JPEG). Ours asks for the album's *group*
/// (the community's chosen front, there far more often than one pressing's
/// own), walks the best matches until one has a picture, takes the
/// archive's ready 250-pixel copy, and hands the device a picture made for
/// it: its middle square, at most 250 pixels, a baseline JPEG its own
/// small reader takes whole. One MusicBrainz request a second at most
/// (their rule), the program named in the User-Agent, never the user.
const COVER_PS: &str = r#"
function Album-Text($s) {
    $t = ([string]$s -replace '[\x00-\x1F]', ' ').Trim()
    if ($t.Length -gt 120) { $t = $t.Substring(0, 120) }
    $t
}
# A phrase as MusicBrainz's search (Lucene) reads it.
function Lucene($s) { '"' + ($s -replace '([\\"])', '\$1') + '"' }
function Fetch-Bytes($url) {
    $q = [Net.HttpWebRequest]::Create($url); $q.UserAgent = Name-For $url; $q.Timeout = 15000
    $q.AutomaticDecompression = [Net.DecompressionMethods]'GZip,Deflate'
    $r = $null
    try {
        $r = $q.GetResponse()
        if ($r.ContentLength -gt 4000000) { return $null }
        $ms = New-Object IO.MemoryStream; $r.GetResponseStream().CopyTo($ms)
        return ,$ms.ToArray()
    } finally { if ($r) { $r.Close() } }
}
# The picture as the device takes it: the middle square, 250 pixels at
# most, a baseline JPEG (what came may be progressive, a PNG, or huge).
function Cover-Jpeg($raw) {
    $in = New-Object IO.MemoryStream (,[byte[]]$raw)
    $src = [Drawing.Image]::FromStream($in)
    try {
        $side = [math]::Min($src.Width, $src.Height)
        if ($side -lt 32) { return $null }
        $to = [math]::Min($side, 250)
        $bmp = New-Object Drawing.Bitmap $to, $to, ([Drawing.Imaging.PixelFormat]::Format24bppRgb)
        $g = [Drawing.Graphics]::FromImage($bmp)
        $g.InterpolationMode = [Drawing.Drawing2D.InterpolationMode]::HighQualityBicubic
        $g.PixelOffsetMode = [Drawing.Drawing2D.PixelOffsetMode]::HighQuality
        $at = New-Object Drawing.Rectangle 0, 0, $to, $to
        $g.DrawImage($src, $at, [int](($src.Width - $side) / 2), [int](($src.Height - $side) / 2), $side, $side, [Drawing.GraphicsUnit]::Pixel)
        $g.Dispose()
        $enc = [Drawing.Imaging.ImageCodecInfo]::GetImageEncoders() | Where-Object { $_.MimeType -eq 'image/jpeg' }
        $p = New-Object Drawing.Imaging.EncoderParameters 1
        $p.Param[0] = New-Object Drawing.Imaging.EncoderParameter ([Drawing.Imaging.Encoder]::Quality, [long]88)
        $out = New-Object IO.MemoryStream
        $bmp.Save($out, $enc, $p); $bmp.Dispose()
        return ,$out.ToArray()
    } finally { $src.Dispose(); $in.Dispose() }
}
# A cover for the emulator's runs and the tests: no network, a made
# picture (a blue square with a paler middle).
function Canned-Cover {
    $bmp = New-Object Drawing.Bitmap 250, 250, ([Drawing.Imaging.PixelFormat]::Format24bppRgb)
    $g = [Drawing.Graphics]::FromImage($bmp)
    $g.Clear([Drawing.Color]::FromArgb(20, 60, 140))
    $g.FillEllipse([Drawing.Brushes]::LightSkyBlue, 50, 50, 150, 150)
    $g.Dispose()
    $out = New-Object IO.MemoryStream
    $bmp.Save($out, [Drawing.Imaging.ImageFormat]::Jpeg); $bmp.Dispose()
    return ,$out.ToArray()
}
function Find-Cover($artist, $album) {
    $q = 'releasegroup:' + (Lucene $album)
    if ($artist) { $q = 'artist:' + (Lucene $artist) + ' AND ' + $q }
    # MusicBrainz's rule: one request a second at most, counted from the
    # last answer; a 503 is its "slow down": waited out and asked again,
    # three times at most.
    $j = $null
    for ($try = 0; $try -lt 3 -and $null -eq $j; $try++) {
        if ($script:mbAt) {
            $wait = 1100 + 1500 * $try - ([DateTime]::UtcNow - $script:mbAt).TotalMilliseconds
            if ($wait -gt 0) { Start-Sleep -Milliseconds $wait }
        }
        try {
            $raw = Fetch-Bytes "https://musicbrainz.org/ws/2/release-group?query=$([uri]::EscapeDataString($q))&fmt=json&limit=5"
            $j = [Text.Encoding]::UTF8.GetString([byte[]]$raw) | ConvertFrom-Json
        } catch {
            if ("$_" -notmatch '503') { $script:mbAt = [DateTime]::UtcNow; throw }
        }
        $script:mbAt = [DateTime]::UtcNow
    }
    if ($null -eq $j) { return $null }
    foreach ($g in @($j.'release-groups')) {
        if ([int]$g.score -lt 80 -or [string]$g.id -notmatch '^[0-9a-f-]{36}$') { continue }
        # 404: this group has no front picture; the next match may.
        try { $raw = Fetch-Bytes "https://coverartarchive.org/release-group/$($g.id)/front-250" } catch { continue }
        if ($null -eq $raw) { continue }
        try { $pic = Cover-Jpeg $raw } catch { continue }
        if ($null -ne $pic) { return ,$pic }
    }
    $null
}
"#;

fn relay_script(
    root: &std::path::Path,
    canned: bool,
    key: &std::path::Path,
    store: &std::path::Path,
    pack: &std::path::Path,
) -> String {
    let data = root
        .join("shell")
        .join("weather")
        .join("tests")
        .join("data");
    // The image's own port: its serial-only entry (no `MI_` interface in
    // the device id, unlike the loader's composite one), present now. The
    // first entry with the id was the loader's stale COM4 once (2026-10-31).
    // (or its port with the cards beside it, which has its own product id)
    open_port().replace(
        &format!("$_.PNPDeviceID -like 'USB\\{VID_PID}*'"),
        &format!(
            "$_.Status -eq 'OK' -and (($_.PNPDeviceID -notlike '*MI_*' -and $_.PNPDeviceID -like 'USB\\{VID_PID}*') -or $_.PNPDeviceID -like 'USB\\{VID_PID_CARDS}*')"
        ),
    ) + &format!(
        r#"$sp.DtrEnable = $true
$sp.RtsEnable = $true
$sp.ReadTimeout = 500
$sp.NewLine = "`n"
Open-Port
$canned = {canned}
$keyFile = '{key}'
$store = '{store}'
$pack = '{pack}'
$data = '{data}'
$maps = '{maps}'
# The repository (local/calendars.txt: the owner's calendar links).
$root = '{root_dir}'
# The rain's frames stitched and encoded for the X51v (R184 step 2):
# compiled once here.
Add-Type -Path '{rain_cs}','{mrms_cs}' -ReferencedAssemblies System.Drawing, System.Net.Http
Add-Type -Path '{trim_cs}'
# What the relay calls itself to every service: what it is, with no account,
# link or name of the owner's (2026-12-26; before it, his account's name went
# with every request).
$ua = 'dock-relay/1.0'
# MET Norway's and MusicBrainz's own rules want a way to reach whoever runs
# the program: the line he puts in local\relay-contact.txt, never committed.
# With none they aren't asked at all, rather than asked against their rules.
# To those two alone (his yes, 2026-12-26): the Cover Art Archive asks for
# none and sends its pictures on from archive.org, which would get it too.
$contactFile = Join-Path $root 'local\relay-contact.txt'
$contact = if (Test-Path $contactFile) {{ ([string](Get-Content $contactFile -TotalCount 1)).Trim() }} else {{ '' }}
if ($contact -notmatch '^[\x21-\x27\x2A-\x7E]{{5,100}}$') {{ $contact = '' }}
function Name-For($url) {{
    if (([uri]$url).Host -notmatch '(^|\.)(met\.no|musicbrainz\.org)$') {{ return $ua }}
    if (-not $contact) {{ throw "$(([uri]$url).Host) wants a contact address: none in local\relay-contact.txt" }}
    "$ua ($contact)"
}}
"RELAY on $port"
function Send-Bytes($b) {{ $sp.Write($b, 0, $b.Length) }}
# A line to the relay's output from inside a function: a bare string
# there is part of the function's answer, so Reopen's "LOADER BACK" made
# its $false a true and the relay read a closed port 404 times after run
# today-0016 ended (its "PORT BACK" never showed either).
function Say($t) {{ [Console]::Out.WriteLine($t) }}
# The port lost mid-run (Windows closed it under an answer, 2026-11-15,
# and the relay died with it: no question was answered for the rest of the
# session): found and opened again, for 15 s; the image asks again on the
# next open. $false once the image's port is gone for good (the image
# ended).
function Reopen {{
    # The old handle let go first: left to .NET it kept the port, and
    # every try to open it again was refused for the 15 s this waited
    # (the run of 2026-11-15 at 42668b0e: "PORT LOST", "PORT GONE" a
    # minute in, the image still running). It keeps trying while Windows
    # still shows the image's port, and gives up only when the port has
    # been away 15 s (the image ended) or after two minutes of refusals.
    try {{ $sp.Close() }} catch {{ }}
    try {{ $sp.Dispose() }} catch {{ }}
    [GC]::Collect()
    [GC]::WaitForPendingFinalizers()
    # Out of the cradle (the user takes the X51v out mid-run and docks it
    # again, run today-0015: the relay gave up after 15 s away, "PORT
    # GONE", and no PC question was answered after): waited for as long as
    # no port of the Axim shows, up to two hours. It ends only when the
    # loader's own port is back (the image ended) or the image's port has
    # refused to open for two minutes.
    $refused = 0
    for ($i = 0; $i -lt 14400 -and $refused -lt 240; $i++) {{
        Start-Sleep -Milliseconds 500
        $all = @(Get-CimInstance Win32_PnPEntity | Where-Object {{ $_.Status -eq 'OK' -and ($_.PNPDeviceID -like 'USB\{VID_PID}*' -or $_.PNPDeviceID -like 'USB\{VID_PID_CARDS}*') -and $_.Name -match '\(COM\d+\)' }})
        if ($all | Where-Object {{ $_.PNPDeviceID -like 'USB\{VID_PID}*MI_*' }}) {{ Say 'LOADER BACK (its port)'; return $false }}
        $d = $all | Select-Object -First 1
        if (-not $d) {{
            if ($i % 120 -eq 0) {{ Say "PORT AWAY $([int]($i / 2)) s (out of the cradle?)" }}
            continue
        }}
        $refused++
        $p = [regex]::Match($d.Name, 'COM\d+').Value
        try {{
            $n = New-Object System.IO.Ports.SerialPort $p, 115200
            $n.DtrEnable = $true
            $n.RtsEnable = $true
            $n.ReadTimeout = 500
            $n.NewLine = "`n"
            $n.Open()
            $script:sp = $n
            Say "PORT BACK on $p"
            return $true
        }} catch {{
            if ($i % 20 -eq 0) {{ Say "PORT REFUSED: $($_.Exception.Message)" }}
        }}
    }}
    return $false
}}
function Answer($b) {{
    Send-Bytes ([Text.Encoding]::ASCII.GetBytes("RPNET 200 $($b.Length)`n"))
    if ($b.Length -gt 0) {{ Send-Bytes $b }}
}}
function Refuse($code, $why) {{
    "REFUSED $code $why"
    Send-Bytes ([Text.Encoding]::ASCII.GetBytes("RPNET $code 0`n"))
}}
function Fetch($url) {{
    $r = Invoke-WebRequest -UseBasicParsing -UserAgent (Name-For $url) $url
    [Text.Encoding]::UTF8.GetBytes($r.Content)
}}
{cover_fns}
# A forecast asked changed since? (R155, P7 point 3): If-Modified-Since
# with the device's kept time when it sent one; the answer's Last-Modified
# and its lifetime (max-age, else Expires) as Unix seconds ('-' for none),
# and its bytes unless the provider said 304. Only those headers pass.
function Fetch-Kept($url, $since) {{
    $q = [Net.HttpWebRequest]::Create($url); $q.UserAgent = Name-For $url
    $q.AutomaticDecompression = [Net.DecompressionMethods]'GZip,Deflate'
    if ($since) {{ $q.IfModifiedSince = [DateTimeOffset]::FromUnixTimeSeconds([long]$since).UtcDateTime }}
    try {{ $r = $q.GetResponse() }} catch {{
        $e = $_.Exception; while ($e -and $e -isnot [Net.WebException]) {{ $e = $e.InnerException }}
        if (-not $e -or -not $e.Response -or [int]$e.Response.StatusCode -ne 304) {{ throw }}
        $r = $e.Response
    }}
    $inv = [Globalization.CultureInfo]::InvariantCulture
    $k = @{{ Same = ([int]$r.StatusCode -eq 304); Modified = '-'; Expires = '-'; Bytes = $null }}
    $m = $r.Headers['Last-Modified']
    if ($m) {{ try {{ $k.Modified = [DateTimeOffset]::Parse($m, $inv).ToUnixTimeSeconds() }} catch {{ }} }}
    if ($r.Headers['Cache-Control'] -match 'max-age=(\d+)') {{
        $k.Expires = [DateTimeOffset]::UtcNow.ToUnixTimeSeconds() + [long]$Matches[1]
    }} elseif ($r.Headers['Expires']) {{
        try {{ $k.Expires = [DateTimeOffset]::Parse($r.Headers['Expires'], $inv).ToUnixTimeSeconds() }} catch {{ }}
    }}
    if (-not $k.Same) {{
        $ms = New-Object IO.MemoryStream; $r.GetResponseStream().CopyTo($ms); $k.Bytes = $ms.ToArray()
    }}
    $r.Close(); $k
}}
# An address as the device sends it (R382): ASCII letters, digits and
# ` ,.'#/-` as they are, every other script's letters as their UTF-8 bytes
# in %XX. Decoded strictly (a byte sequence that isn't UTF-8 is refused),
# then held to letters (any script, with their marks), digits and those
# signs, 2 to 60 of them; $null when it isn't one.
function Address-Text($raw) {{
    if ($raw -cnotmatch "^([A-Za-z0-9 ,.'#/-]|%[0-9A-F]{{2}}){{2,240}}$") {{ return $null }}
    $bytes = New-Object 'Collections.Generic.List[byte]'
    for ($i = 0; $i -lt $raw.Length; $i++) {{
        if ($raw[$i] -eq '%') {{ $bytes.Add([Convert]::ToByte($raw.Substring($i + 1, 2), 16)); $i += 2 }}
        else {{ $bytes.Add([byte][char]$raw[$i]) }}
    }}
    try {{ $t = ([Text.UTF8Encoding]::new($false, $true)).GetString($bytes.ToArray()) }} catch {{ return $null }}
    if ($t -cnotmatch "^[\p{{L}}\p{{M}}\p{{N}} ,.'#/-]{{2,60}}$") {{ return $null }}
    $t
}}
# The pictures in local\photos, by name.
function Photo-Files {{
    # local\photos first, then the user's own Pictures folder and the
    # folders in it, the newest first (2026-11-15: the first relay
    # looked only in a folder of the repository the user was to fill by
    # hand). 250 at most.
    $dirs = @((Join-Path $root 'local\photos'), [Environment]::GetFolderPath('MyPictures')) | Where-Object {{ $_ -and (Test-Path $_) }}
    $dirs | ForEach-Object {{ Get-ChildItem $_ -File -Recurse -Depth 2 -ErrorAction SilentlyContinue }} |
        Where-Object {{ $_.Extension -match '^\.(jpe?g|png|bmp|gif)$' }} |
        Sort-Object LastWriteTime -Descending | Select-Object -First 250
}}
# The PC's files of a kind ('vcf', 'ics'): Documents\RetroPane, Downloads
# and the Desktop, the newest first, 40 at most.
function Pc-Files($kind) {{
    $home2 = [Environment]::GetFolderPath('UserProfile')
    $dirs = @((Join-Path ([Environment]::GetFolderPath('MyDocuments')) 'RetroPane'), (Join-Path $home2 'Downloads'), [Environment]::GetFolderPath('Desktop')) | Where-Object {{ $_ -and (Test-Path $_) }}
    $dirs | ForEach-Object {{ Get-ChildItem $_ -File -ErrorAction SilentlyContinue }} |
        Where-Object {{ $_.Extension -eq ".$kind" }} |
        Sort-Object LastWriteTime -Descending | Select-Object -First 40
}}
# A position the device sent: a number in range, three decimals at most.
function Degrees($v, $max) {{
    if ($v -notmatch '^-?\d{{1,3}}(\.\d{{1,3}})?$') {{ return $null }}
    $d = [double]::Parse($v, [Globalization.CultureInfo]::InvariantCulture)
    if ([math]::Abs($d) -gt $max) {{ return $null }}
    $v
}}
$homeReq = Join-Path $root 'target\load\home-request'
$homeLooked = [Diagnostics.Stopwatch]::StartNew()
while ($true) {{
    try {{ $line = $sp.ReadLine().Trim() }}
    catch [System.TimeoutException] {{
        # `cargo xtask home`: the OS back to the loader, sent between
        # answers (the device looks for it only then).
        if (Test-Path $homeReq) {{
            Remove-Item $homeReq -ErrorAction SilentlyContinue
            Send-Bytes ([Text.Encoding]::ASCII.GetBytes("RPCMD HOME`n"))
            'SENT HOME'
        }}
        continue
    }}
    catch {{
        "PORT LOST: $($_.Exception.Message)"
        if (@(Reopen)[-1] -ne $true) {{ 'PORT GONE'; break }}
        continue
    }}
    # The loader back on the port (the image ended and the port the
    # relay reopened is the loader's): let go at once, so the load's wait
    # opens it and reads the run (it never did while the relay held the
    # port, ignoring the loader's lines: runs today-0013 and today-0014,
    # R398).
    if ($line -eq 'RPL LOG' -or $line -like 'RPLOAD1*') {{ "LOADER BACK: $line"; break }}
    $w = $line.Split(' ')
    if ($w[0] -ne 'RPNET') {{ continue }}
    # R1037 (today-0247, today-0248: "no relay took it" while the pipe and
    # the pings kept the port busy, the user pressing Back to loader
    # themselves): a request waiting goes in place of this question's
    # answer (the device reads it as its answer's first line), looked for
    # every half second, not only once the port has been quiet
    if ($homeLooked.ElapsedMilliseconds -ge 500) {{
        $homeLooked.Restart()
        if (Test-Path $homeReq) {{
            Remove-Item $homeReq -ErrorAction SilentlyContinue
            Send-Bytes ([Text.Encoding]::ASCII.GetBytes("RPCMD HOME`n"))
            'SENT HOME'
            continue
        }}
    }}
    # The device's link check (R406): answered at once and not logged
    # (it comes every 1.5 s while nothing else is asked).
    # It carries the PC's time (R564): UTC seconds and the local offset,
    # taken by the device whenever its clock is off.
    if ($w[1] -eq 'PING') {{
        $utc = [DateTimeOffset]::UtcNow.ToUnixTimeSeconds()
        $off = [int][TimeZoneInfo]::Local.GetUtcOffset([DateTime]::Now).TotalMinutes
        Send-Bytes ([Text.Encoding]::ASCII.GetBytes("RPNET 200 0 $utc $off`n"))
        continue
    }}
    # The running OS asks whether this relay follows its port to the device
    # with both cards beside it (ADR-0037; Reopen does): yes.
    if ($w[1] -eq 'CARDS') {{
        Send-Bytes ([Text.Encoding]::ASCII.GetBytes("RPNET 200 0`n"))
        'CARDS (both cards beside the port next)'
        continue
    }}
    "ASKED $($w[1])"
    try {{
        switch ($w[1]) {{
            'LOAD' {{
                if (Test-Path $store) {{ $b = [IO.File]::ReadAllBytes($store); "SETTINGS $($b.Length) bytes"; Answer $b }}
                else {{ Refuse 404 'no settings kept yet' }}
            }}
            'SAVE' {{
                $n = [int]$w[2]
                if ($n -ne {store_len} -and $n -ne {store_len_v2}) {{ Refuse 400 "a record of $n bytes"; continue }}
                $b = New-Object byte[] $n
                $got = 0
                $sp.ReadTimeout = 3000
                while ($got -lt $n) {{ $got += $sp.Read($b, $got, $n - $got) }}
                $sp.ReadTimeout = 500
                [IO.File]::WriteAllBytes($store, $b)
                "SAVED $n bytes"
                Answer @()
            }}
            'FIND' {{
                # Any country's letters, as ADDR's (R1128).
                $q = Address-Text $line.Substring(11)
                if ($null -eq $q) {{ Refuse 400 'not a place name'; continue }}
                if ($canned) {{ Answer ([IO.File]::ReadAllBytes("$data\open-meteo-find-harborview.json")); continue }}
                $b = Fetch "https://geocoding-api.open-meteo.com/v1/search?name=$([uri]::EscapeDataString($q))&count=8&language=en&format=json"
                "FOUND for '$q': $($b.Length) bytes"
                Answer $b
            }}
            'ADDR' {{
                # Address suggestions as typed (contacts-rule0.md version 2):
                # Photon, OpenStreetMap's search built for typing (Nominatim's
                # public server forbids as-you-type use). Raw GeoJSON: the
                # device reads it (rp_pim::net::photon), as it will over Wi-Fi.
                # Any country's (R382): letters of every script come as %XX.
                $q = Address-Text $line.Substring(11)
                if ($null -eq $q) {{ Refuse 400 'not an address'; continue }}
                if ($canned) {{ Answer ([IO.File]::ReadAllBytes("$data\photon-410-pi.json")); continue }}
                $b = Fetch "https://photon.komoot.io/api/?q=$([uri]::EscapeDataString($q))&limit=5&lang=en"
                "ADDR for '$q': $($b.Length) bytes"
                Answer $b
            }}
            'PHOTOS' {{
                # The pictures the user put in local\photos (never
                # committed), by name, thirteen from the number asked (a
                # page of Contacts' chooser, twelve, and one more: more
                # follow). The folders are walked once a list, here, and
                # PHOTO takes its numbers from that walk (R397: a page's
                # twelve thumbnails walked them twelve times).
                $from = 0
                if ($w.Length -ge 3 -and $w[2] -match '^[0-9]{{1,3}}$') {{ $from = [int]$w[2] }}
                $out = ''
                $script:photoList = @(Photo-Files)
                $all = $script:photoList
                for ($i = $from; $i -lt $all.Count -and $i -lt $from + 13 -and $i -lt 250; $i++) {{
                    $n = ($all[$i].BaseName -replace '[^A-Za-z0-9 _.()-]', '')
                    if ($n.Length -gt 28) {{ $n = $n.Substring(0, 28) }}
                    $out += "$i|$n`n"
                }}
                "PHOTOS: $($all.Count) pictures found, listed from $from"
                Answer ([Text.Encoding]::ASCII.GetBytes($out))
            }}
            'PHOTO' {{
                # Picture n as the device keeps it from: its middle square
                # at 96 x 96, turned as the camera held it, RGB565 row by
                # row (18,432 bytes): Contacts' chooser shows it as the
                # picture's thumbnail and keeps it as it is (R397). The
                # file's name and place never cross the cable. Drawn
                # straight into a 16-bit bitmap and copied out whole (a
                # pixel at a time took most of a second a picture), and
                # kept for the relay's run by file and time.
                if ($w.Length -lt 3 -or $w[2] -notmatch '^[0-9]{{1,3}}$') {{ Refuse 400 'not a picture number'; continue }}
                if ($null -eq $script:photoList) {{ $script:photoList = @(Photo-Files) }}
                $all = $script:photoList
                if ([int]$w[2] -ge $all.Count) {{ Refuse 404 'no such picture'; continue }}
                $file = $all[[int]$w[2]]
                $key = "$($file.FullName)|$($file.LastWriteTimeUtc.Ticks)"
                if ($null -eq $script:squares) {{ $script:squares = @{{}} }}
                $b = $script:squares[$key]
                if ($null -eq $b) {{
                    $src = [Drawing.Image]::FromFile($file.FullName)
                    try {{
                        if ($src.PropertyIdList -contains 0x112) {{
                            switch ($src.GetPropertyItem(0x112).Value[0]) {{
                                3 {{ $src.RotateFlip([Drawing.RotateFlipType]::Rotate180FlipNone) }}
                                6 {{ $src.RotateFlip([Drawing.RotateFlipType]::Rotate90FlipNone) }}
                                8 {{ $src.RotateFlip([Drawing.RotateFlipType]::Rotate270FlipNone) }}
                            }}
                        }}
                        $side = [math]::Min($src.Width, $src.Height)
                        $bmp = New-Object Drawing.Bitmap 96, 96, ([Drawing.Imaging.PixelFormat]::Format16bppRgb565)
                        $g = [Drawing.Graphics]::FromImage($bmp)
                        $g.InterpolationMode = [Drawing.Drawing2D.InterpolationMode]::HighQualityBicubic
                        $g.PixelOffsetMode = [Drawing.Drawing2D.PixelOffsetMode]::HighQuality
                        $at = New-Object Drawing.Rectangle 0, 0, 96, 96
                        $g.DrawImage($src, $at, [int](($src.Width - $side) / 2), [int](($src.Height - $side) / 2), $side, $side, [Drawing.GraphicsUnit]::Pixel)
                        $g.Dispose()
                        $data = $bmp.LockBits($at, [Drawing.Imaging.ImageLockMode]::ReadOnly, [Drawing.Imaging.PixelFormat]::Format16bppRgb565)
                        try {{
                            # Rows 192 bytes, as the device reads them (a
                            # stride of more is copied a row at a time).
                            $b = New-Object byte[] (96 * 96 * 2)
                            for ($y = 0; $y -lt 96; $y++) {{
                                [Runtime.InteropServices.Marshal]::Copy([IntPtr]::Add($data.Scan0, $y * $data.Stride), $b, $y * 192, 192)
                            }}
                        }} finally {{ $bmp.UnlockBits($data); $bmp.Dispose() }}
                    }} finally {{ $src.Dispose() }}
                    $script:squares[$key] = $b
                }}
                "PHOTO $($w[2]): $($b.Length) bytes"
                Answer $b
            }}
            'RATES' {{
                # The European Central Bank's daily reference rates (the
                # calculator's money; no key, no account).
                if ($canned) {{ Answer ([IO.File]::ReadAllBytes("$data\ecb-daily.xml")); continue }}
                $b = Fetch 'https://www.ecb.europa.eu/stats/eurofxref/eurofxref-daily.xml'
                "RATES: $($b.Length) bytes"
                Answer $b
            }}
            'ICALS' {{
                # The calendars the user listed on the PC (local/calendars.txt,
                # "Name|https://...ics" a line, never committed): their numbers
                # and names only. The links never cross the cable.
                $f = Join-Path $root 'local\calendars.txt'
                # A calendar's secret iCal address copied on the PC (the
                # device's screen asks for that: 2026-11-15; editing a
                # file on the PC was no option at all) is added to the
                # list, named by the calendar itself, once. Only an https
                # address ending .ics is taken; it stays on the PC.
                $c = ''
                try {{ $c = ((Get-Clipboard -Raw) -replace '\s', '') }} catch {{ }}
                if ($c -match '^webcal://') {{ $c = 'https://' + $c.Substring(9) }}
                if ($c -match '^https://[^|]{{8,400}}\.ics(\?[^|]*)?$') {{
                    $have = @()
                    if (Test-Path $f) {{ $have = @(Get-Content $f) }}
                    if (-not ($have | Where-Object {{ $_.Split('|').Length -ge 2 -and $_.Split('|')[1].Trim() -eq $c }})) {{
                        $name = "Calendar $(@($have | Where-Object {{ $_ -match '\|https://' }}).Count + 1)"
                        try {{
                            $head = [Text.Encoding]::UTF8.GetString((Fetch $c))
                            $m = [regex]::Match($head, 'X-WR-CALNAME:([^\x0D\x0A]{{1,40}})')
                            if ($m.Success) {{ $name = ($m.Groups[1].Value -replace '[^A-Za-z0-9 _.@-]', '').Trim() }}
                            Add-Content -Path $f -Value "$name|$c"
                            "ICALS: added '$name' from the clipboard"
                        }} catch {{ "ICALS: the address on the clipboard did not answer" }}
                    }}
                }}
                $out = ''
                if (Test-Path $f) {{
                    $i = 0
                    foreach ($l in Get-Content $f) {{
                        $p = $l.Split('|')
                        if ($p.Length -ge 2 -and $p[1].StartsWith('https://')) {{ $out += "$i|$($p[0].Trim())`n"; $i++ }}
                    }}
                }}
                "ICALS: $([regex]::Matches($out, "`n").Count) calendars"
                Answer ([Text.Encoding]::UTF8.GetBytes($out))
            }}
            'HUB' {{
                # LegacySync's address for the X51v (docs/design/spotify.md),
                # with the key this PC made for it: over the dock's cable
                # only, never said in this log, and nothing but an address
                # of that one shape.
                $f = Join-Path $env:LOCALAPPDATA 'LegacySync\x51v-link.txt'
                $u = if (Test-Path $f) {{ "$(Get-Content -Raw $f)".Trim() }} else {{ '' }}
                if ($u -cnotmatch '^https?://[A-Za-z0-9.:-]{{1,100}}/link\?k=[0-9a-f]{{32}}$') {{ Refuse 404 'no LegacySync address on this PC'; continue }}
                'HUB: LegacySync''s address handed over'
                Answer ([Text.Encoding]::ASCII.GetBytes($u))
            }}
            'ICAL' {{
                # Calendar n's events (calendar-rule0.md: an iCal link, read
                # only): from last year on, and every repeating one, at most
                # 240 KB, so a calendar of many years fits the device's answer.
                $n = $line.Substring(11)
                if ($n -notmatch '^[0-9]{{1,2}}$') {{ Refuse 400 'not a calendar number'; continue }}
                $f = Join-Path $root 'local\calendars.txt'
                $urls = @()
                if (Test-Path $f) {{ foreach ($l in Get-Content $f) {{ $p = $l.Split('|'); if ($p.Length -ge 2 -and $p[1].StartsWith('https://')) {{ $urls += $p[1].Trim() }} }} }}
                if ([int]$n -ge $urls.Count) {{ Refuse 404 'no such calendar'; continue }}
                $text = [Text.Encoding]::UTF8.GetString((Fetch $urls[[int]$n]))
                $from = (Get-Date).Year - 1
                $keep = New-Object Text.StringBuilder
                [void]$keep.Append("BEGIN:VCALENDAR`r`n")
                # The file's zones first: the device matches each to its
                # tzdata name (an Outlook "Pacific Standard Time" too).
                foreach ($tz in [regex]::Matches($text, '(?s)BEGIN:VTIMEZONE.*?END:VTIMEZONE')) {{
                    if ($keep.Length + $tz.Value.Length -gt 20000) {{ break }}
                    [void]$keep.Append($tz.Value + "`r`n")
                }}
                foreach ($ev in [regex]::Matches($text, '(?s)BEGIN:VEVENT.*?END:VEVENT')) {{
                    $v = $ev.Value
                    $y = [regex]::Match($v, 'DTSTART[^:]*:(\d{{4}})')
                    if ($v -match 'RRULE:' -or ($y.Success -and [int]$y.Groups[1].Value -ge $from)) {{
                        if ($keep.Length + $v.Length -gt 240000) {{ break }}
                        [void]$keep.Append($v + "`r`n")
                    }}
                }}
                [void]$keep.Append("END:VCALENDAR`r`n")
                $b = [Text.Encoding]::UTF8.GetBytes($keep.ToString())
                "ICAL ${{n}}: $($b.Length) bytes"
                Answer $b
            }}
            'FILES' {{
                # The PC's files of a kind for an import (contacts-rule0.md
                # vCard, calendar-rule0.md .ics): Documents\RetroPane first,
                # then Downloads and the Desktop, the newest first, by name
                # and number only (no path crosses the cable).
                if ($w.Length -lt 3 -or $w[2] -notmatch '^(vcf|ics)$') {{ Refuse 400 'not a kind of file'; continue }}
                $out = ''
                $all = @(Pc-Files $w[2])
                for ($i = 0; $i -lt $all.Count; $i++) {{
                    $n = ($all[$i].Name -replace '[^A-Za-z0-9 _.()-]', '')
                    if ($n.Length -gt 40) {{ $n = $n.Substring(0, 40) }}
                    $out += "$i|$n`n"
                }}
                "FILES $($w[2]): $($all.Count)"
                Answer ([Text.Encoding]::ASCII.GetBytes($out))
            }}
            'FILE' {{
                # File n of that kind's list, whole (240 KB at most: the
                # device's answer room).
                if ($w.Length -lt 4 -or $w[2] -notmatch '^[0-9]{{1,2}}$' -or $w[3] -notmatch '^(vcf|ics)$') {{ Refuse 400 'not a file number'; continue }}
                $all = @(Pc-Files $w[3])
                if ([int]$w[2] -ge $all.Count) {{ Refuse 404 'no such file'; continue }}
                $f = $all[[int]$w[2]]
                if ($f.Length -gt 240000) {{ Refuse 413 'too big for the device'; continue }}
                $b = [IO.File]::ReadAllBytes($f.FullName)
                "FILE $($w[2]): $($b.Length) bytes"
                Answer $b
            }}
            'COVER' {{
                # An album's cover found online (R749), asked only on the
                # user's own key: "RPNET COVER <length>", then the artist
                # and the album as tagged, a line each, UTF-8 (any script,
                # any length: a body, not the line). The answer is a
                # baseline JPEG of at most 250 pixels a side, or 404.
                # (The body is read whatever the answer, so the port stays
                # in step. The names are not written to the relay's log.)
                if ($w.Length -lt 3 -or $w[2] -notmatch '^[0-9]{{1,3}}$') {{ Refuse 400 'no length'; continue }}
                $n = [int]$w[2]
                $b = New-Object byte[] $n
                $got = 0
                $sp.ReadTimeout = 5000
                try {{ while ($got -lt $n) {{ $got += $sp.Read($b, $got, $n - $got) }} }} finally {{ $sp.ReadTimeout = 500 }}
                $names = [Text.Encoding]::UTF8.GetString($b).Split("`n")
                $artist = Album-Text $names[0]
                $album = Album-Text $(if ($names.Length -gt 1) {{ $names[1] }} else {{ '' }})
                if (-not $album) {{ Refuse 400 'no album named'; continue }}
                if ($canned) {{ Answer ([byte[]](Canned-Cover)); continue }}
                $pic = Find-Cover $artist $album
                if ($null -eq $pic) {{ Refuse 404 'no cover found'; continue }}
                "COVER found: $($pic.Length) bytes"
                Answer ([byte[]]$pic)
            }}
            {{ $_ -eq 'PIPE' -or $_ -eq 'PIPE2' }} {{
                # R1051: PIPE2 is the X51v's second connection (covers and
                # lists beside a playing station), kept apart from the
                # first in every variable and log line
                $ln = [int]($w[1] -eq 'PIPE2')
                if ($null -eq $script:pipes) {{ $script:pipes = @($null, $null); $script:pipeOuts = @(0, 0); $script:pipeIns = @(0, 0) }}
                # H1 (R894): LegacySync's connection over the dock's cable.
                # The X51v's near call goes to LegacySync on this PC, then
                # its stream's bytes both ways; LegacySync's seal proves
                # it to the X51v, the relay only carries bytes. Its body
                # is read first, so the port stays in step.
                $verb = $w[2]
                $n = 0
                if ($w.Length -gt 3 -and $w[3] -match '^[0-9]{{1,5}}$') {{ $n = [int]$w[3] }}
                # OPEN's number is LegacySync's port, not a body's length
                # (R1033: read as a length it waited 5 s for 50,000-odd
                # bytes that never came, and no pipe ever opened).
                $len = $n
                if ($verb -eq 'OPEN') {{ $len = 0 }}
                # R1046: DIAL's port, then its host's length (the body)
                if ($verb -eq 'DIAL') {{
                    $len = 0
                    if ($w.Length -gt 4 -and $w[4] -match '^[0-9]{{1,3}}$') {{ $len = [int]$w[4] }}
                }}
                $b = New-Object byte[] $len
                $got = 0
                $sp.ReadTimeout = 5000
                try {{ while ($got -lt $len) {{ $got += $sp.Read($b, $got, $len - $got) }} }} finally {{ $sp.ReadTimeout = 500 }}
                if ($verb -eq 'CALL') {{
                    if ($null -eq $script:pipeUdp) {{
                        $script:pipeUdp = New-Object Net.Sockets.UdpClient 0
                        $script:pipeUdp.Client.ReceiveTimeout = 1500
                    }}
                    try {{
                        $null = $script:pipeUdp.Send($b, $b.Length, '127.0.0.1', 8443)
                        $ep = New-Object Net.IPEndPoint ([Net.IPAddress]::Any), 0
                        $a = $script:pipeUdp.Receive([ref]$ep)
                        "PIPE$(if ($ln) {{ '2' }}): LegacySync answered the X51v's call over the dock"
                        Answer $a
                    }} catch {{ Refuse 504 'LegacySync did not answer on this PC' }}
                }} elseif ($verb -eq 'OPEN') {{
                    if ($script:pipes[$ln]) {{ $script:pipes[$ln].Close() }}
                    $script:pipes[$ln] = $null
                    try {{
                        $c = New-Object Net.Sockets.TcpClient
                        $c.NoDelay = $true
                        $c.Connect('127.0.0.1', $n)
                        $script:pipes[$ln] = $c
                        "PIPE$(if ($ln) {{ '2' }}): open to LegacySync (port $n) over the dock"
                        Answer @()
                    }} catch {{ Refuse 502 'LegacySync refused the connection' }}
                }} elseif ($verb -eq 'DIAL') {{
                    # R1046 (2026-12-24: the radio dead on the dock with Wi-Fi
                    # off): the X51v's own connection to an internet host (a
                    # station, the station list, a cover) dialed from this PC;
                    # its TLS stays end to end, the relay only carries the
                    # bytes
                    if ($script:pipes[$ln]) {{ $script:pipes[$ln].Close() }}
                    $script:pipes[$ln] = $null
                    $hostName = [Text.Encoding]::ASCII.GetString($b)
                    if ($hostName -notmatch '^[A-Za-z0-9.-]{{1,128}}$' -or $n -lt 1) {{ Refuse 400 'not a host'; continue }}
                    try {{
                        $c = New-Object Net.Sockets.TcpClient
                        $c.NoDelay = $true
                        $c.Connect($hostName, $n)
                        $script:pipes[$ln] = $c
                        $script:pipeOuts[$ln] = 0; $script:pipeIns[$ln] = 0
                        "PIPE$(if ($ln) {{ '2' }}): $hostName port $n dialed for the X51v over the dock"
                        Answer @()
                    }} catch {{ Refuse 502 "could not reach $hostName" }}
                }} elseif ($verb -eq 'DATA') {{
                    $c = $script:pipes[$ln]
                    $room = 0
                    if ($w.Length -gt 4 -and $w[4] -match '^[0-9]{{1,5}}$') {{ $room = [int]$w[4] }}
                    if ($null -eq $c -or -not $c.Connected) {{
                        Refuse 410 'the pipe is closed'
                    }} else {{
                        try {{
                            $s = $c.GetStream()
                            if ($n -gt 0) {{ $s.Write($b, 0, $n); $script:pipeOuts[$ln] += $n }}
                            $k = [Math]::Min($c.Available, $room)
                            if ($k -eq 0 -and $c.Client.Poll(0, [Net.Sockets.SelectMode]::SelectRead) -and $c.Available -eq 0) {{
                                # readable with nothing to read: LegacySync closed it
                                $c.Close(); $script:pipes[$ln] = $null
                                # R1054: how far it got, each way
                                "PIPE$(if ($ln) {{ '2' }}): the far end closed after $($script:pipeOuts[$ln]) bytes sent and $($script:pipeIns[$ln]) received"
                                Refuse 410 'LegacySync closed the pipe'
                            }} else {{
                                $o = New-Object byte[] $k
                                $r = 0
                                while ($r -lt $k) {{ $r += $s.Read($o, $r, $k - $r) }}
                                $script:pipeIns[$ln] += $k
                                Answer $o
                            }}
                        }} catch {{ $c.Close(); $script:pipes[$ln] = $null; Refuse 410 'the pipe was lost' }}
                    }}
                }} elseif ($verb -eq 'SHUT') {{
                    if ($script:pipes[$ln]) {{ $script:pipes[$ln].Close() }}
                    $script:pipes[$ln] = $null
                    "PIPE$(if ($ln) {{ '2' }}): closed by the X51v"
                    Answer @()
                }} else {{ Refuse 400 'what pipe?' }}
            }}
            'PUT' {{
                # An export (a .vcf or .ics the device wrote) kept in
                # Documents\RetroPane: a plain name only, 4 MB at most.
                if ($w.Length -lt 4 -or $w[2] -notmatch '^[0-9]{{1,7}}$') {{ Refuse 400 'no length'; continue }}
                $n = [int]$w[2]
                # "RPNET PUT <length> <name>": the name is all past the length.
                $name = $line.Substring($line.IndexOf(' ', 10) + 1).Trim()
                # (The body is read whatever the answer, so the port stays
                # in step.)
                $b = New-Object byte[] $n
                $got = 0
                $sp.ReadTimeout = 5000
                try {{ while ($got -lt $n) {{ $got += $sp.Read($b, $got, $n - $got) }} }} finally {{ $sp.ReadTimeout = 500 }}
                if ($n -gt 4000000) {{ Refuse 413 'too big'; continue }}
                if ($name -notmatch '^[A-Za-z0-9 _.-]{{1,36}}\.(vcf|ics)$' -or $name.StartsWith('.')) {{ Refuse 400 'not a name an export may have'; continue }}
                $dir = Join-Path ([Environment]::GetFolderPath('MyDocuments')) 'RetroPane'
                New-Item -ItemType Directory -Force -Path $dir | Out-Null
                [IO.File]::WriteAllBytes((Join-Path $dir $name), $b)
                "PUT ${{name}}: $n bytes"
                Answer @()
            }}
            'HERE' {{
                # The PC's own location service (Windows), named by
                # OpenStreetMap's Nominatim: no IP-location company.
                Add-Type -AssemblyName System.Device
                $gw = New-Object System.Device.Location.GeoCoordinateWatcher
                $null = $gw.TryStart($false, [TimeSpan]::FromSeconds(10))
                $c = $gw.Position.Location
                $gw.Stop()
                if ($c.IsUnknown) {{ Refuse 503 'Windows location is off or unknown'; continue }}
                $lat = [math]::Round($c.Latitude, 3); $lon = [math]::Round($c.Longitude, 3)
                $inv = [Globalization.CultureInfo]::InvariantCulture
                $r = Invoke-RestMethod -UserAgent $ua ("https://nominatim.openstreetmap.org/reverse?format=jsonv2&zoom=10&lat=" + $lat.ToString($inv) + "&lon=" + $lon.ToString($inv))
                $a = $r.address
                $name = @($a.city, $a.town, $a.village, $a.county) | Where-Object {{ $_ }} | Select-Object -First 1
                $o = @{{ results = @(@{{ name = $name; admin1 = $a.state; country_code = $a.country_code.ToUpper(); latitude = $lat; longitude = $lon }}) }}
                $b = [Text.Encoding]::UTF8.GetBytes(($o | ConvertTo-Json -Depth 4 -Compress))
                "HERE $name (to the nearest km)"
                Answer $b
            }}
            'CLIP' {{
                # The whole clipboard (printable, lines kept, 1024 at most):
                # the device picks what its field takes (a key out of a
                # longer text, a place's first line).
                $t = ((Get-Clipboard -Raw) -replace '[^\x20-\x7E\n]', '').Trim()
                if ($t.Length -gt 1024) {{ $t = $t.Substring(0, 1024) }}
                if ($t.Length -eq 0) {{ Refuse 404 'nothing usable on the clipboard'; continue }}
                "CLIPBOARD $($t.Length) characters"
                Answer ([Text.Encoding]::ASCII.GetBytes($t))
            }}
            'OPENMETEO' {{
                $lat = Degrees $w[2] 90; $lon = Degrees $w[3] 180
                if (-not $lat -or -not $lon) {{ Refuse 400 'not a position'; continue }}
                if ($canned) {{ Answer ([IO.File]::ReadAllBytes("$data\open-meteo-seattle.json")); continue }}
                $b = Fetch "https://api.open-meteo.com/v1/forecast?latitude=$lat&longitude=$lon&current=temperature_2m,apparent_temperature,relative_humidity_2m,weather_code,is_day,cloud_cover,wind_speed_10m,wind_direction_10m,uv_index&hourly=temperature_2m,weather_code,precipitation_probability,is_day,cloud_cover,wind_speed_10m,apparent_temperature,relative_humidity_2m,dew_point_2m,wind_gusts_10m,wind_direction_10m,precipitation,uv_index,visibility&daily=weather_code,temperature_2m_max,temperature_2m_min,precipitation_probability_max,sunrise,sunset&forecast_days=10&forecast_hours=24&timezone=auto&timeformat=unixtime"
                "FORECAST Open-Meteo: $($b.Length) bytes"
                Answer $b
            }}
            'METNO' {{
                # MET Norway's complete forecast (it has the chance of rain,
                # the dew point and gusts; compact has none), turned here
                # into the one shape the device reads (R143: xtask's
                # forecast_convert, so the X51v keeps one reader).
                $lat = Degrees $w[2] 90; $lon = Degrees $w[3] 180
                if (-not $lat -or -not $lon) {{ Refuse 400 'not a position'; continue }}
                $inv = [Globalization.CultureInfo]::InvariantCulture
                $http = @()
                if ($canned) {{
                    $b = [IO.File]::ReadAllBytes("$data\met-norway-seattle.json"); $off = -25200
                }} else {{
                    # The device's kept time, if it sent one (P7 point 3).
                    $since = if ($w[4] -match '^\d{{9,11}}$') {{ $w[4] }} else {{ $null }}
                    $k = Fetch-Kept "https://api.met.no/weatherapi/locationforecast/2.0/complete?lat=$lat&lon=$lon" $since
                    if ($k.Same) {{
                        "FORECAST MET Norway: not changed since $since (304)"
                        Answer ([Text.Encoding]::ASCII.GetBytes("SAME $($k.Expires)")); continue
                    }}
                    $b = $k.Bytes; $http = @('--http', $k.Modified, $k.Expires)
                    # MET Norway's times are UTC: the place's clock from
                    # Open-Meteo's zone lookup alone (no forecast asked),
                    # else the nearest hour by longitude.
                    try {{
                        $z = Fetch "https://api.open-meteo.com/v1/forecast?latitude=$lat&longitude=$lon&timezone=auto&forecast_days=1"
                        $off = [int]([Text.Encoding]::UTF8.GetString($z) | ConvertFrom-Json).utc_offset_seconds
                    }} catch {{
                        $off = [int]([math]::Round([double]::Parse($lon, $inv) / 15) * 3600)
                        "ZONE by longitude: $off s"
                    }}
                }}
                $in = Join-Path $env:TEMP 'rp-metno-in.json'; $out = Join-Path $env:TEMP 'rp-metno-out.json'
                [IO.File]::WriteAllBytes($in, $b)
                & '{xtask}' forecast-convert metno $in $out $lat $lon $off @http
                if ($LASTEXITCODE -ne 0) {{ Refuse 502 'MET Norway answer unreadable'; continue }}
                $c = [IO.File]::ReadAllBytes($out)
                "FORECAST MET Norway: $($b.Length) bytes, $($c.Length) as the device reads it"
                Answer $c
            }}
            'NWS' {{
                # The US National Weather Service (R143): the point's own
                # URLs, then its hourly forecast, its day-and-night forecast
                # and its grid data, turned here into the one shape the
                # device reads (xtask's forecast_convert). Outside the US
                # the point is refused, and so is the question.
                $lat = Degrees $w[2] 90; $lon = Degrees $w[3] 180
                if (-not $lat -or -not $lon) {{ Refuse 400 'not a position'; continue }}
                $dir = $env:TEMP
                $hf = Join-Path $dir 'rp-nws-hourly.json'; $df = Join-Path $dir 'rp-nws-daily.json'
                $gf = Join-Path $dir 'rp-nws-grid.json'; $out = Join-Path $dir 'rp-nws-out.json'
                $http = @()
                if ($canned) {{
                    Copy-Item "$data\nws-hourly-seattle.json" $hf; Copy-Item "$data\nws-forecast-seattle.json" $df
                    Copy-Item "$data\nws-grid-seattle.json" $gf
                }} else {{
                    try {{ $pt = [Text.Encoding]::UTF8.GetString((Fetch "https://api.weather.gov/points/$lat,$lon")) | ConvertFrom-Json }}
                    catch {{ Refuse 404 'NWS covers the US only'; continue }}
                    # The hours asked changed since? with the device's
                    # kept time (P7 point 3): NWS answers 304 when not.
                    $since = if ($w[4] -match '^\d{{9,11}}$') {{ $w[4] }} else {{ $null }}
                    $k = Fetch-Kept $pt.properties.forecastHourly $since
                    if ($k.Same) {{
                        "FORECAST NWS: not changed since $since (304)"
                        Answer ([Text.Encoding]::ASCII.GetBytes("SAME $($k.Expires)")); continue
                    }}
                    [IO.File]::WriteAllBytes($hf, $k.Bytes); $http = @('--http', $k.Modified, $k.Expires)
                    # The other two are extras: the hours stand without them.
                    try {{ [IO.File]::WriteAllBytes($df, (Fetch $pt.properties.forecast)) }} catch {{ [IO.File]::WriteAllBytes($df, @()) }}
                    try {{ [IO.File]::WriteAllBytes($gf, (Fetch $pt.properties.forecastGridData)) }} catch {{ [IO.File]::WriteAllBytes($gf, @()) }}
                }}
                & '{xtask}' forecast-convert nws $hf $df $gf $out $lat $lon @http
                if ($LASTEXITCODE -ne 0) {{ Refuse 502 'NWS answer unreadable'; continue }}
                $c = [IO.File]::ReadAllBytes($out)
                "FORECAST NWS: $($c.Length) bytes as the device reads it"
                Answer $c
            }}
            'ALERTS' {{
                # The US National Weather Service's alerts in force at a
                # point (outside the US it answers an error: none shown).
                $lat = Degrees $w[2] 90; $lon = Degrees $w[3] 180
                if (-not $lat -or -not $lon) {{ Refuse 400 'not a position'; continue }}
                if ($canned) {{ Answer ([IO.File]::ReadAllBytes("$data\nws-alerts-two.json")); continue }}
                $b = Fetch "https://api.weather.gov/alerts/active?point=$lat,$lon"
                "ALERTS: $($b.Length) bytes"
                Answer $b
            }}
            'FRAMES' {{
                # The rain's source for the device's view (R159, the owner's
                # pick B): the US weather service's own radar where it covers
                # the view (tools/maps/RpMrms.cs: a frame every two minutes),
                # RainViewer elsewhere and whenever MRMS doesn't answer.
                $script:mr = [long[]]@()
                if (-not $canned -and $w.Length -eq 7 -and -not ($w[2..6] | Where-Object {{ $_ -notmatch '^-?\d{{1,4}}$' }})) {{
                    $z, $tx, $ty, $ox, $oy = [int[]]$w[2..6]
                    if ($z -ge 1 -and $z -le 7 -and $ox -ge 0 -and $ox -le 255 -and $oy -ge 0 -and $oy -le 255) {{
                        try {{
                            $script:mr = [RpMrms]::List($z, $tx, $ty, $ox, $oy, $ua)
                            [RpMrms]::Prefetch($script:mr, $z, $tx, $ty, $ox, $oy, $ua)
                        }} catch {{ $script:mr = [long[]]@(); "RADAR MRMS not used: $($_.Exception.GetBaseException().Message)" }}
                    }}
                }}
                if ($script:mr.Count -gt 0) {{
                    "RADAR $($script:mr.Count) frames, NOAA MRMS"
                    Answer ([Text.Encoding]::ASCII.GetBytes('MRMS ' + ($script:mr -join ' ')))
                    continue
                }}
                # RainViewer's radar frames: its whole past list (two hours,
                # every ten minutes: 13; R184 step 2), kept for the tiles
                # that follow; their times (Unix) to the device.
                if ($canned) {{ $script:rv = @(); Answer ([Text.Encoding]::ASCII.GetBytes('1793457000 1793457600')); continue }}
                $m = Invoke-RestMethod -UserAgent $ua 'https://api.rainviewer.com/public/weather-maps.json'
                $script:rvHost = $m.host
                $script:rv = @($m.radar.past | Select-Object -Last 13)
                [RpRain]::Keep([string[]]@($script:rv | ForEach-Object {{ $_.path }}))
                $t = ($script:rv | ForEach-Object {{ $_.time }}) -join ' '
                "RADAR $($script:rv.Count) frames"
                Answer ([Text.Encoding]::ASCII.GetBytes($t))
            }}
            'RAIN' {{
                # A rain frame for the device's view (R184 step 2, run
                # today-0055: 117 tile asks and 549 ms of PNG decoding a
                # frame on the X51v): RainViewer's nine tiles fetched here,
                # stitched, cropped to the view and sent as RPRN
                # (tools/maps/RpRain.cs, rp_weather::rprn). Every number
                # checked; the URL fixed.
                # RPNET RAIN <frame> <zoom> <tile x> <tile y> <x in it> <y in it>
                if ($w.Length -ne 8 -or $w[2] -notmatch '^\d{{1,2}}$' -or ($w[3..7] | Where-Object {{ $_ -notmatch '^-?\d{{1,4}}$' }})) {{ Refuse 400 'not a frame'; continue }}
                $f = [int]$w[2]; $z = [int]$w[3]; $tx = [int]$w[4]; $ty = [int]$w[5]; $ox = [int]$w[6]; $oy = [int]$w[7]
                if ($z -lt 1 -or $z -gt 7 -or $ox -lt 0 -or $ox -gt 255 -or $oy -lt 0 -or $oy -gt 255) {{ Refuse 400 'not a frame'; continue }}
                if ($script:mr.Count -gt 0) {{
                    if ($f -ge $script:mr.Count) {{ Refuse 404 'no such frame'; continue }}
                    try {{
                        $b = [RpMrms]::Frame($script:mr[$f], $z, $tx, $ty, $ox, $oy, $ua).GetAwaiter().GetResult()
                    }} catch {{
                        [RpMrms]::Drop($script:mr[$f])
                        Refuse 502 "a frame not fetched: $($_.Exception.GetBaseException().Message)"; continue
                    }}
                    if ($null -eq $b -or $b.Length -gt 240000) {{ Refuse 422 'too many colours or too big'; continue }}
                    "RAIN $f $($b.Length) bytes, NOAA MRMS"
                    Answer $b
                    continue
                }}
                if (-not $canned -and $f -ge $script:rv.Count) {{ Refuse 404 'no such frame'; continue }}
                if ($canned) {{
                    $n = 1 -shl $z
                    $tiles = New-Object 'byte[][]' 9
                    for ($k = 0; $k -lt 9; $k++) {{
                        $y = $ty + [math]::Floor($k / 3)
                        if ($y -ge 0 -and $y -lt $n) {{ $tiles[$k] = [IO.File]::ReadAllBytes("$data\rainviewer-7-29-52.png") }}
                    }}
                    $b = [RpRain]::Encode($tiles, $ox, $oy)
                }} else {{
                    # Every frame of the list fetched for this view at once
                    # (nine tiles each, together): this one's ready when its
                    # own tiles are, the rest while the device takes them.
                    $paths = [string[]]@($script:rv | ForEach-Object {{ $_.path }})
                    [RpRain]::Prefetch($script:rvHost, $paths, $z, $tx, $ty, $ox, $oy, $ua)
                    try {{
                        # (never `.Result`: PowerShell gives nothing for a
                        # property that throws, so a tile not fetched was
                        # told as "too many colours" and its frame, never
                        # dropped, stayed refused until the list moved on)
                        $b = [RpRain]::Frame($script:rvHost, $paths[$f], $z, $tx, $ty, $ox, $oy, $ua).GetAwaiter().GetResult()
                    }} catch {{
                        [RpRain]::Drop($paths[$f])
                        Refuse 502 "a tile not fetched: $($_.Exception.GetBaseException().Message)"; continue
                    }}
                }}
                if ($null -eq $b -or $b.Length -gt 240000) {{ Refuse 422 'too many colours or too big'; continue }}
                "RAIN $f $($b.Length) bytes"
                Answer $b
            }}
            'LAYERS' {{
                # The radar's base map for a place as layers (R184): drawn
                # here once by tools/maps/radar_layers.py from Natural Earth
                # and the open elevation tiles, kept in local/maps/cache
                # (RPML version 2: one stream a layer). A sixth word is the
                # CRC-32 of the map the device keeps on its card (R184 step
                # 3): the same map answers nothing, a changed one (a redrawn
                # style, finer data) answers the new file. Every number
                # checked; nothing else reaches the drawer.
                if (($w.Length -ne 5 -and $w.Length -ne 6) -or $w[2] -notmatch '^-?\d{{1,2}}\.\d{{3}}$' -or $w[3] -notmatch '^-?\d{{1,3}}\.\d{{3}}$' -or $w[4] -notmatch '^\d{{1,2}}$' -or ($w.Length -eq 6 -and $w[5] -notmatch '^[0-9a-f]{{8}}$')) {{ Refuse 400 'not a place'; continue }}
                $lat = [double]$w[2]; $lon = [double]$w[3]; $z = [int]$w[4]
                if ([math]::Abs($lat) -gt 85 -or [math]::Abs($lon) -gt 180 -or $z -lt 3 -or $z -gt 10) {{ Refuse 400 'not a place'; continue }}
                if ($canned) {{ $f = "$maps\radar-builtin.rpml" }} else {{
                    $f = "$maps\cache\$($w[2])_$($w[3])_$($z)_v2.rpml"
                    if (-not (Test-Path $f)) {{
                        New-Item -ItemType Directory -Force "$maps\cache" | Out-Null
                        & python -I '{drawer}' $maps '{font}' $f $w[2] $w[3] $z | Out-Null
                    }}
                }}
                if (-not (Test-Path $f)) {{ Refuse 404 'no map drawn'; continue }}
                # Every zoom out to 6 drawn ahead at once (R472; the run
                # today-0017 showed a zoom drawn ahead answers in 277 ms and
                # one drawn only a step ahead in ~950 ms, the - key outrunning
                # it), each in its own process, no window, not waited on: the
                # key then waits only for the link. A marker a draw leaves for
                # two minutes keeps a second ask from drawing it twice.
                if (-not $canned -and $z -ge 7) {{
                    for ($z2 = $z - 1; $z2 -ge 6; $z2--) {{
                        $f2 = "$maps\cache\$($w[2])_$($w[3])_$($z2)_v2.rpml"
                        $m2 = "$f2.ahead"
                        if ((Test-Path $f2) -or ((Test-Path $m2) -and ((Get-Date) - (Get-Item $m2).LastWriteTime).TotalSeconds -lt 120)) {{ continue }}
                        $si = New-Object Diagnostics.ProcessStartInfo 'python'
                        $si.Arguments = "-I `"{drawer}`" `"$maps`" `"{font}`" `"$f2`" $($w[2]) $($w[3]) $z2"
                        $si.UseShellExecute = $false
                        $si.CreateNoWindow = $true
                        try {{ [void](New-Item -ItemType File -Force $m2); [void][Diagnostics.Process]::Start($si); "LAYERS $($w[2]) $($w[3]) $z2 drawn ahead" }} catch {{ }}
                    }}
                }}
                $b = [IO.File]::ReadAllBytes($f)
                if ($w.Length -eq 6 -and ('{{0:x8}}' -f [RpRain]::Crc32($b)) -eq $w[5]) {{
                    "LAYERS $($w[2]) $($w[3]) $z the same as the card's"
                    Answer ([byte[]]@())
                    continue
                }}
                "LAYERS $($w[2]) $($w[3]) $z"
                Answer $b
            }}
            'PACK' {{
                # The default icon pack's file from an offset, 192 KiB at
                # most a question (the image's answer buffer is 256 KiB);
                # an empty answer at its end. Only that file, only digits.
                if ($w.Length -ne 3 -or $w[2] -notmatch '^\d{{1,8}}$') {{ Refuse 400 'not an offset'; continue }}
                if (-not (Test-Path $pack)) {{ Refuse 404 'no icon pack built'; continue }}
                $all = [IO.File]::ReadAllBytes($pack)
                $off = [int]$w[2]
                $n = [math]::Max(0, [math]::Min({pack_chunk}, $all.Length - $off))
                $b = New-Object byte[] $n
                if ($n -gt 0) {{ [Array]::Copy($all, $off, $b, 0, $n) }}
                "PACK from $off`: $n of $($all.Length) bytes"
                Answer $b
            }}
            'TEMPEST' {{
                if ($canned) {{
                    # A fixed forecast in Tempest's shape: the link checked without a key.
                    $b = [Text.Encoding]::UTF8.GetBytes('{CANNED}')
                    "CANNED $($b.Length) bytes"
                    Answer $b
                    continue
                }}
                # The key the device sends (typed or pasted on it), else
                # the PC's file. Used for this call only, never printed.
                $key = $null
                if ($w.Length -ge 3 -and $w[2] -match '^[A-Za-z0-9-]{{8,64}}$') {{ $key = $w[2] }}
                elseif (Test-Path $keyFile) {{ $key = (Get-Content -Raw $keyFile).Trim() }}
                if (-not $key) {{ Refuse 404 'no Tempest key: enter it on the device'; continue }}
                $st = Invoke-RestMethod -UserAgent $ua "https://swd.weatherflow.com/swd/rest/stations?token=$key"
                $sid = $st.stations[0].station_id
                $b = Fetch "https://swd.weatherflow.com/swd/rest/better_forecast?station_id=$sid&token=$key&units_temp=c&units_wind=kph&units_pressure=mb&units_precip=mm&units_distance=km"
                # Cut to the {hours} hours and {days} days the image reads,
                # byte for byte otherwise (C103, tools/relay/RpTrim.cs):
                # ~95 KB to ~15 KB, so it is kept on the card too.
                $whole = $b.Length
                $b = [RpTrim]::Arrays($b, [string[]]@('hourly', 'daily'), [int[]]@({hours}, {days}))
                "FORECAST Tempest station $sid ($($st.stations[0].name)): $($b.Length) of $whole bytes"
                Answer $b
            }}
            'HISTORY' {{
                # The station's last day for its charts (N3): its outdoor
                # unit's (ST) one-minute rows, each cut to the sixteen
                # fields the image reads (time, wind lull, average, gust,
                # direction, interval, pressure, temperature, humidity,
                # light, UV, sunlight, rain, its type, strike distance and
                # count): ~110 KB, not ~200 KB.
                if ($canned) {{ Refuse 404 'no recorded history'; continue }}
                $key = $null
                if ($w.Length -ge 3 -and $w[2] -match '^[A-Za-z0-9-]{{8,64}}$') {{ $key = $w[2] }}
                elseif (Test-Path $keyFile) {{ $key = (Get-Content -Raw $keyFile).Trim() }}
                if (-not $key) {{ Refuse 404 'no Tempest key: enter it on the device'; continue }}
                $st = Invoke-RestMethod -UserAgent $ua "https://swd.weatherflow.com/swd/rest/stations?token=$key"
                $dev = @($st.stations[0].devices | Where-Object {{ $_.device_type -eq 'ST' }})[0]
                if (-not $dev) {{ Refuse 404 'no Tempest outdoor unit'; continue }}
                $end = [DateTimeOffset]::UtcNow.ToUnixTimeSeconds()
                $obs = Invoke-RestMethod -UserAgent $ua "https://swd.weatherflow.com/swd/rest/observations/device/$($dev.device_id)?time_start=$($end - 86400)&time_end=$end&token=$key"
                $rows = foreach ($r in @($obs.obs)) {{
                    $f = foreach ($v in @($r)[0..15]) {{ if ($null -eq $v) {{ 'null' }} else {{ [string]::Format([Globalization.CultureInfo]::InvariantCulture, '{{0}}', $v) }} }}
                    '[' + ($f -join ',') + ']'
                }}
                $b = [Text.Encoding]::UTF8.GetBytes('{{"obs":[' + (@($rows) -join ',') + ']}}')
                "HISTORY Tempest unit $($dev.device_id): $(@($rows).Count) rows, $($b.Length) bytes"
                Answer $b
            }}
            default {{ Refuse 501 "unknown question $($w[1])" }}
        }}
    }} catch {{
        # The message only: a URL with the key in it is never printed.
        "ERROR $($_.Exception.GetType().Name)"
        try {{ Send-Bytes ([Text.Encoding]::ASCII.GetBytes("RPNET 502 0`n")) }}
        catch {{
            'PORT LOST'
            if (@(Reopen)[-1] -ne $true) {{ 'PORT GONE'; break }}
        }}
    }}
}}
try {{ $sp.Close() }} catch {{ }}
"#,
        key = key.display(),
        store = store.display(),
        pack = pack.display(),
        pack_chunk = rp_weather::settings::PACK_CHUNK,
        data = data.display(),
        maps = root.join("local").join("maps").display(),
        root_dir = root.display(),
        drawer = root
            .join("tools")
            .join("maps")
            .join("radar_layers.py")
            .display(),
        rain_cs = root.join("tools").join("maps").join("RpRain.cs").display(),
        mrms_cs = root.join("tools").join("maps").join("RpMrms.cs").display(),
        trim_cs = root.join("tools").join("relay").join("RpTrim.cs").display(),
        hours = rp_weather::HOURS,
        days = rp_weather::DAYS,
        font = root
            .join("local")
            .join("fonts")
            .join("didactgothic")
            .join("DidactGothic-Regular.ttf")
            .display(),
        store_len = rp_weather::store::LEN,
        // MET Norway's answers are translated by this xtask (R143).
        xtask =
            std::env::current_exe().map_or_else(|_| "xtask".into(), |p| p.display().to_string()),
        // An image from before version 3 (R447) still saves its record.
        store_len_v2 = rp_weather::store::LEN_V2,
        canned = if canned { "$true" } else { "$false" },
        cover_fns = COVER_PS,
        CANNED = CANNED_FORECAST,
    )
}

/// How long the relay waits for the image's port, once the image is sent,
/// before it asks Windows to re-find the Axim (and again as often while
/// none shows): the image's port showed in about 17 s in every run to
/// 2026-11-15, and not for 329 s or ever in runs today-0014 and today-0013
/// (R398), while nothing restarted the device entry: the load's wait leaves
/// that to the relay while it runs, and the relay never did it.
const RELAY_KICK_SECS: u64 = 25;

/// Runs the relay's script until it finds the image's port (a second a
/// try, up to `wait_secs`) and then for as long as the port lasts. `sent`:
/// a file the load writes once the image is sent: only after it may the
/// device entry be restarted (never under the image's send).
fn relay_wait(script: &str, wait_secs: u64, sent: Option<&Path>) -> Result<(), String> {
    let start = std::time::Instant::now();
    let mut sent_at: Option<std::time::Instant> = None;
    let mut kicked_at: Option<std::time::Instant> = None;
    // The image's port comes up a moment after the loader's goes: waited
    // for, a second a try.
    for _ in 0..wait_secs {
        if sent_at.is_none() && sent.is_some_and(Path::exists) {
            sent_at = Some(std::time::Instant::now());
        }
        if let Some(t) = sent_at
            && t.elapsed().as_secs() >= RELAY_KICK_SECS
            && kicked_at.is_none_or(|k| k.elapsed().as_secs() >= RELAY_KICK_SECS)
        {
            eprintln!(
                "    net: no image port {} s after the image was sent: asking Windows to re-find the Axim",
                t.elapsed().as_secs()
            );
            let _ = powershell(&kick_task());
            kicked_at = Some(std::time::Instant::now());
        }
        // Past the Axim's lock: the script opens only the image's own port
        // (no `MI_` interface), never the loader's, so a loader command
        // never waits on the relay (2026-12-06: a check waited, the relay
        // was stopped, "From PC" went dead).
        let out = powershell_beside(script, true)?;
        let text = String::from_utf8_lossy(&out.stdout);
        let err = String::from_utf8_lossy(&out.stderr);
        // The port held past the script's own 5 s of retries (Windows
        // settling a new USB serial port: the run, 2026-11-01 and no
        // relay all run, so no station and no Station button): tried
        // again, as a port not there yet, until the wait ends.
        let refused = err.contains("UnauthorizedAccess") || err.contains("is denied");
        // Found means the port opened ("RELAY on"), nothing less: run
        // today-0015 (2026-11-24) listed COM3, then Windows said for the
        // script's 5 s of retries, and that counted as found: the relay
        // ended and no PC question was answered all run. Any open that
        // failed is tried again.
        let opened = text.contains("RELAY on");
        if refused {
            eprintln!("    net: the image's port is held; trying again");
        } else if !opened && !text.contains("NOPORT") {
            eprintln!(
                "    net: the image's port didn't open ({}); trying again",
                err.lines().next().unwrap_or("no reason given").trim()
            );
        } else if opened {
            // (its lines shown as they came)
            eprintln!(
                "    net: the relay's port served, from {} s after it started",
                start.elapsed().as_secs()
            );
            eprintln!("{err}");
            return Ok(());
        }
        std::thread::sleep(std::time::Duration::from_secs(1));
    }
    Err(format!(
        "net: no RetroPane port in {wait_secs} s (is the image running with its USB up?)"
    ))
}

/// `cargo xtask net --canned`'s answer: a forecast in Tempest's shape
/// (metric), so the dock link is checked end to end without a key.
const CANNED_FORECAST: &str = r#"{"timezone_offset_minutes":-300,"location_name":"Canned Test Station","current_conditions":{"icon":"partly-cloudy-day","air_temperature":11.5,"feels_like":9.8,"relative_humidity":61,"wind_avg":12.0,"wind_direction":270,"uv":3},"forecast":{"daily":[{"day_start_local":1761886800,"icon":"rainy","sunrise":1761911400,"sunset":1761950400,"air_temp_high":14.0,"air_temp_low":4.5,"precip_probability":70}],"hourly":[{"icon":"cloudy","air_temperature":11.0,"precip_probability":20,"local_hour":9,"wind_avg":10.0}]}}"#;

#[cfg(test)]
mod close_tests {
    use super::missing_close;

    #[test]
    fn a_start_up_log_closes_with_its_own_line_and_a_run_with_its() {
        let run = "line
[card log closed: the run ended]
";
        let boot = "[   0.624] RetroPane loader start-up log (R193), loader-0001
";
        assert_eq!(missing_close(run, false), None);
        assert!(
            missing_close(
                "line
", false
            )
            .unwrap()
            .contains("didn't come back")
        );
        assert_eq!(
            missing_close(
                &format!(
                    "{boot}[start-up log closed: 5 minutes]
"
                ),
                false
            ),
            None
        );
        assert!(
            missing_close(boot, false)
                .unwrap()
                .contains("start-up log closed")
        );
        // A run's closing line doesn't close a start-up log.
        assert!(missing_close(&format!("{boot}{run}"), false).is_some());
        // R464: a loader started from HaRET after the run: a reset mid-run.
        assert!(
            missing_close(
                "line
", true
            )
            .unwrap()
            .contains("reset while this run")
        );
        assert_eq!(missing_close(run, true), None);
    }

    #[test]
    fn a_loader_start_later_in_the_index_is_found() {
        use rp_hal_x51v::cardlog::{Entry, INDEX_BYTES, set_index_entry};
        let mut ix = vec![0u8; INDEX_BYTES];
        let run = Entry {
            order: 7,
            number: 2,
            name: b"screen-measure",
        };
        set_index_entry(&mut ix, 0, run);
        assert!(!super::loader_started_after(&ix, 7));
        let boot = Entry {
            order: 8,
            number: 5,
            name: b"loader",
        };
        set_index_entry(&mut ix, 1, boot);
        assert!(super::loader_started_after(&ix, 7));
        assert!(!super::loader_started_after(&ix, 8));
    }
}

#[cfg(test)]
mod newest_run_tests {
    use rp_hal_x51v::cardlog::{Entry, INDEX_BYTES, set_index_entry};

    /// Kit os-0042 (2026-12-17): the card held today-0158 and then os-0041
    /// and os-0042 (a kit runs under its file's name, numbered from 1); a
    /// fetch of the newest "today" must be told a later run exists.
    #[test]
    fn a_named_run_with_a_later_one_on_the_card_is_said_to_be_older() {
        let mut ix = vec![0u8; INDEX_BYTES];
        let runs: [(u32, u32, &[u8]); 3] = [
            (2064, 158, b"today"),
            (2065, 1, b"os-0041"),
            (2066, 1, b"os-0042"),
        ];
        for (slot, (order, number, name)) in runs.into_iter().enumerate() {
            set_index_entry(
                &mut ix,
                slot,
                Entry {
                    order,
                    number,
                    name,
                },
            );
        }
        assert_eq!(super::newer_run(&ix, 2064).as_deref(), Some("os-0042-0001"));
        assert_eq!(super::newer_run(&ix, 2066), None);
    }
}

#[cfg(test)]
mod eject_tests {
    use super::eject_said;

    #[test]
    fn the_eject_is_read_from_its_last_word() {
        assert_eq!(eject_said("RPEJECT none\n"), Ok(None));
        assert_eq!(eject_said("x\nRPEJECT ok I,J\n"), Ok(Some("I,J".into())));
        assert!(
            eject_said("RPEJECT held I\n")
                .unwrap_err()
                .contains("never pulled")
        );
        assert!(eject_said("").is_err());
    }
}
