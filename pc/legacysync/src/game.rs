//! A recording's game played into its video on the PC (R620;
//! 2026-12-08).
//!
//! Iterate, don't imitate (rule 0). GoldSrc makes a demo's video with its
//! own PC renderer (`playdemo`, `startmovie`): the same play, another
//! look. Until now LegacySync handed the demo to `cargo xtask rec-video`,
//! which plays it in the whole emulated X51v (exact, about 0.55 s a
//! frame: a minute of play about 17 minutes, and only on a PC with this
//! checkout). Here the X51v's own C (the engine, ref_rp's emitter, our
//! platform files, picolibc, our C++ runtime) runs as DLLs built for
//! x86-64 (`cargo xtask xash-pc`), its port-layer calls answered by this
//! module through one table (`ports/xash/pc/rp_pc.h`), and its frames'
//! words fed by the X51v's own Rust (`rp_port::gfx`'s check and runs, the
//! 2700G driver's set-up, feed and start table) into the emulator's own
//! 2700G model (our QEMU fork's tile accelerator and 3D core, the pinned
//! release's source, as `rp-2700g.dll`). The same words drawn by the same
//! model: the emulator's pixels, at the PC's native speed.
//!
//! One play at a time (the model and the engine keep their state in
//! their DLLs).

use std::path::{Path, PathBuf};

/// What a play needs.
pub struct Play {
    /// The DLLs (`engine.dll`, `client.dll`,... and `rp-2700g.dll`).
    pub dlls: PathBuf,
    /// Folders the port's paths are read from, the longest first matched:
    /// (`/Ports`, the game's own files), (`/rp-xash`, the packs beside the
    /// game: `tex-pvrtc.bin`, `mdl-lod.bin`), each read only.
    pub mounts: Vec<(String, PathBuf)>,
    /// Where the engine writes (`-rpbase`'s folder: its settings, and the
    /// demos it plays, copied in first), as the port names it, and where
    /// that is on the PC.
    pub base: (String, PathBuf),
    /// The engine's command line after its name (the card's `args.txt`).
    pub args: String,
    /// R624: the device's tape of the play's inputs (`<name>.rpin`): the
    /// clock, the pad and stylus and the sound's answers given back as the
    /// X51v gave them, its frames placed by its own clock. `None`: a demo
    /// played frame by frame (`-rpdemoshots`).
    pub tape: Option<Vec<u8>>,
    /// R737: every console line holding this is kept whole in
    /// [`Played::kept`] (a campaign bot's report runs past the tail's 200);
    /// several markers split by `|`, any of them.
    pub keep: Option<String>,
}

/// How a play ended.
#[derive(Debug, Default)]
pub struct Played {
    /// Frames drawn and handed over.
    pub frames: u32,
    /// The engine's last console lines.
    pub tail: Vec<String>,
    /// R737: every console line [`Play::keep`] asked for, in order.
    pub kept: Vec<String>,
    /// The game's sound, if it opened any.
    pub sound: Option<Sound>,
    /// R624: where a replay from a tape stopped following it, if it did
    /// (the play then ran on its own clock and was asked to end).
    pub left: Option<String>,
}

/// The game's sound as it mixed it, on the frames' clock: frame `k`
/// (from 0) goes with sample frames `k * rate / 30` to `(k + 1) * rate /
/// 30` (the player moves the sound's play position 1/30 s at each frame
/// kept, as the device's speaker would have, and the engine mixes ahead
/// of that position as it does on the device).
#[derive(Clone, Debug, Default)]
pub struct Sound {
    /// Sample frames a second.
    pub rate: u32,
    /// 1 or 2.
    pub channels: u16,
    /// Interleaved, 16-bit.
    pub samples: Vec<i16>,
}

/// R890 (2026-12-18): a taped game's sound laid out on the device's clock
/// by its speaker's own played count. `heard` holds each read of it (the
/// device's time in us, sample frames played by then): the frames played
/// since the read before end at that read's time, any gap before them
/// silence (the speaker stalled: a slow frame, the map loading). Joined
/// end to end, each stall pulled every sound after it early: the
/// 2026-12-17 recording by 11.8 s. Interleaved samples from `open_us` on;
/// returns them, the silence put in (sample frames) and the stalls.
#[must_use]
pub fn lay_out(s: &Sound, open_us: u64, heard: &[(u64, u64)]) -> (Vec<i16>, u64, u32) {
    let ch = usize::from(s.channels.max(1));
    let total = (s.samples.len() / ch) as u64;
    let rate = u64::from(s.rate);
    let mut out = Vec::with_capacity(s.samples.len());
    let (mut cursor, mut from, mut dry, mut stalls) = (0u64, 0u64, 0u64, 0u32);
    for &(t, played) in heard {
        let to = played.min(total);
        if to <= from {
            continue;
        }
        let n = to - from;
        let ends = t.saturating_sub(open_us) * rate / 1_000_000;
        let start = ends.saturating_sub(n).max(cursor);
        if start > cursor {
            dry += start - cursor;
            stalls += 1;
            out.resize(out.len() + (start - cursor) as usize * ch, 0);
        }
        out.extend_from_slice(&s.samples[from as usize * ch..to as usize * ch]);
        cursor = start + n;
        from = to;
    }
    out.extend_from_slice(&s.samples[from as usize * ch..]);
    (out, dry, stalls)
}

#[cfg(windows)]
pub use win::{Chip3d, play};

/// Not on Windows: the 2700G's model is a Windows library.
#[cfg(not(windows))]
#[allow(missing_docs)]
pub struct Chip3d(core::convert::Infallible);

#[cfg(not(windows))]
#[allow(missing_docs, clippy::missing_errors_doc)]
impl Chip3d {
    pub fn open(_: &Path) -> Result<Self, String> {
        Err("the 2700G's model runs on Windows".into())
    }
    pub fn texels(&mut self, _: u32, _: &[u16]) {}
    pub fn frame(&mut self, _: &[u32]) -> bool {
        false
    }
    pub fn picture(&self) -> &[u8] {
        match self.0 {}
    }
}

/// Not on Windows: the DLLs are Windows' (`cargo xtask xash-pc`).
///
/// # Errors
/// Always.
#[cfg(not(windows))]
pub fn play(_p: &Play, _frame: &mut dyn FnMut(u32, &[u8]) -> bool) -> Result<Played, String> {
    Err("the game's PC build runs on Windows".into())
}

/// The screen's pixels widened to RGB as the emulator's screendump
/// widens them (each channel's top bits repeated: 0x1F is 255), so a
/// video's game part is the same whether the emulator or the PC played
/// it: `W` x `H` RGB.
#[must_use]
pub fn screen_rgb(vram: &[u8]) -> Vec<u8> {
    let n = (W * H) as usize;
    let mut out = Vec::with_capacity(n * 3);
    for p in vram[..n * 2].as_chunks::<2>().0 {
        out.extend_from_slice(&widen(u16::from_le_bytes(*p)));
    }
    out
}

/// The screen through its picture path at step `look` (0 to 8, 4 the
/// default: `rp_port::gfx::picture_table`), as the 2700G's scan-out shows
/// a game's frame and the emulator's screendump keeps it: each lane
/// shifted up to 8 bits (the scan-out's own widening, the fork's
/// `plane_pixel`: 0x1F is 248 there, not 255), then through the table.
#[must_use]
pub fn screen_rgb_look(vram: &[u8], look: u8) -> Vec<u8> {
    let t = rp_port::gfx::picture_table(look);
    let lane: [u8; 256] = core::array::from_fn(|v| rp_port::gfx::picture_lane(&t, v as u8));
    let n = (W * H) as usize;
    let mut out = Vec::with_capacity(n * 3);
    for p in vram[..n * 2].as_chunks::<2>().0 {
        let v = u16::from_le_bytes(*p);
        let (r, g, b) = ((v >> 11) as u8, ((v >> 5) & 63) as u8, (v & 31) as u8);
        out.extend_from_slice(&[
            lane[usize::from(r << 3)],
            lane[usize::from(g << 2)],
            lane[usize::from(b << 3)],
        ]);
    }
    out
}

fn widen(v: u16) -> [u8; 3] {
    let (r, g, b) = ((v >> 11) as u8, ((v >> 5) & 63) as u8, (v & 31) as u8);
    [
        (r << 3) | (r >> 2),
        (g << 2) | (g >> 4),
        (b << 3) | (b >> 2),
    ]
}

/// A screen kept small (R570 (b), a minute of play is 1,800 of them):
/// its RGB 5-6-5 (the panel's own; [`screen_rgb`]'s 8 bits narrow back
/// exactly) in LZ4 blocks of 64 KiB, each its length (4 bytes) first.
#[must_use]
pub fn pack_frame(rgb: &[u8]) -> Vec<u8> {
    let words: Vec<u8> = rgb
        .as_chunks::<3>()
        .0
        .iter()
        .flat_map(|p| {
            let w =
                (u16::from(p[0] >> 3) << 11) | (u16::from(p[1] >> 2) << 5) | u16::from(p[2] >> 3);
            w.to_le_bytes()
        })
        .collect();
    let mut out = Vec::new();
    let mut buf = vec![0u8; rp_lz4::max_compressed(64 * 1024)];
    for c in words.chunks(64 * 1024) {
        let n = rp_lz4::compress(c, &mut buf)
            .unwrap_or_else(|_| unreachable!("a 64 KiB block fits its bound"));
        out.extend_from_slice(&(n as u32).to_le_bytes());
        out.extend_from_slice(&buf[..n]);
    }
    out
}

/// [`pack_frame`] undone: RGB as [`screen_rgb`] gives it.
///
/// # Errors
/// The bytes aren't a packed frame.
pub fn unpack_frame(packed: &[u8]) -> Result<Vec<u8>, String> {
    let mut words = Vec::new();
    let mut at = 0;
    let mut block = vec![0u8; 64 * 1024];
    while at + 4 <= packed.len() {
        let n = u32::from_le_bytes([packed[at], packed[at + 1], packed[at + 2], packed[at + 3]])
            as usize;
        let src = packed
            .get(at + 4..at + 4 + n)
            .ok_or("a kept frame cut short")?;
        let got = rp_lz4::decompress(src, &mut block).map_err(|_| "a kept frame doesn't unpack")?;
        words.extend_from_slice(&block[..got]);
        at += 4 + n;
    }
    Ok(words
        .as_chunks::<2>()
        .0
        .iter()
        .flat_map(|w| widen(u16::from_le_bytes([w[0], w[1]])))
        .collect())
}

/// The screen (the X51v's panel, upright).
pub const W: u32 = 480;
/// See [`W`].
pub const H: u32 = 640;

/// A port path (`/Ports/valve/x.wad`) on the PC: the longest mount whose
/// name begins it, the rest under its folder. `None` outside every mount
/// or with a `..` part.
#[must_use]
pub fn map_path(mounts: &[(String, PathBuf)], path: &str) -> Option<PathBuf> {
    let path = path.replace('\\', "/");
    let mut best: Option<&(String, PathBuf)> = None;
    for m in mounts {
        let p = m.0.trim_end_matches('/');
        let hit = path == p || path.starts_with(&format!("{p}/"));
        if hit && best.is_none_or(|b| b.0.len() < m.0.len()) {
            best = Some(m);
        }
    }
    let (name, dir) = best?;
    let rest = path[name.trim_end_matches('/').len()..].trim_start_matches('/');
    let mut out = dir.clone();
    for part in rest.split('/').filter(|s| !s.is_empty() && *s != ".") {
        if part == ".." {
            return None;
        }
        out.push(part);
    }
    Some(out)
}

/// The engine's frames counted from its console: `rp-demoshot: N` after
/// frame N is drawn, `rp-demoshot: end N` after the last.
#[derive(Debug, PartialEq, Eq)]
pub enum Shot {
    /// Frame N is on the screen.
    Frame(u32),
    /// The play is over.
    End,
}

/// The demo-shot line `line` names, if it is one.
#[must_use]
pub fn shot_of(line: &str) -> Option<Shot> {
    // the console's color codes (ESC [ ... m) may come first: the line
    // before ended in one (os-0013's frame 1155, after a level change)
    let mut plain = String::with_capacity(line.len());
    let mut it = line.chars();
    while let Some(c) = it.next() {
        if c == '\u{1b}' {
            for d in it.by_ref() {
                if d.is_ascii_alphabetic() {
                    break;
                }
            }
        } else {
            plain.push(c);
        }
    }
    let rest = plain.trim().strip_prefix("rp-demoshot: ")?;
    if rest.starts_with("end") {
        return Some(Shot::End);
    }
    rest.parse().ok().map(Shot::Frame)
}

/// Where the DLLs are found: beside LegacySync, else this checkout's build.
#[must_use]
pub fn dll_dir(exe: &Path) -> Option<PathBuf> {
    let beside = exe.parent()?.join("game");
    if beside.join("engine.dll").is_file() {
        return Some(beside);
    }
    exe.ancestors()
        .map(|a| a.join("target").join("xash-pc").join("dll"))
        .find(|d| d.join("engine.dll").is_file())
}

#[cfg(windows)]
#[allow(unsafe_code)]
mod win {
    use super::{Play, Played, Shot, map_path, screen_rgb_look, shot_of};
    use rp_ce_load::solid::{PICTURE, Solid, Tools};
    use rp_drv_blit2d::{MBX, reg};
    use rp_drv_mbx3d::{self as m3, ta};
    use rp_hal_api::RegisterBus;
    use rp_hal_cabi::{Event, Gfx};
    use rp_mbx3d_render::{Picture, PixelFormat, Target, binner};
    use std::collections::HashMap;
    use std::ffi::{CStr, CString, c_char, c_int, c_void};
    use std::io::{Read, Seek, SeekFrom, Write};
    use std::path::PathBuf;
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicU32, Ordering};

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn LoadLibraryW(name: *const u16) -> *mut c_void;
        fn GetProcAddress(module: *mut c_void, name: *const c_char) -> *mut c_void;
        fn FreeLibrary(module: *mut c_void) -> i32;
        fn VirtualAlloc(at: *mut c_void, size: usize, kind: u32, protect: u32) -> *mut c_void;
        fn VirtualFree(at: *mut c_void, size: usize, kind: u32) -> i32;
        fn AddVectoredExceptionHandler(
            first: u32,
            handler: unsafe extern "system" fn(*mut Pointers) -> i32,
        ) -> *mut c_void;
        fn GetModuleHandleW(name: *const u16) -> *mut c_void;
        fn RtlCaptureStackBackTrace(
            skip: u32,
            n: u32,
            frames: *mut *mut c_void,
            hash: *mut u32,
        ) -> u16;
        fn GetCurrentThreadId() -> u32;
        fn OpenThread(access: u32, inherit: i32, id: u32) -> *mut c_void;
        fn SuspendThread(thread: *mut c_void) -> u32;
        fn ResumeThread(thread: *mut c_void) -> u32;
        fn GetThreadContext(thread: *mut c_void, context: *mut Context) -> i32;
        fn SetThreadContext(thread: *mut c_void, context: *const Context) -> i32;
        fn CloseHandle(h: *mut c_void) -> i32;
    }

    /// x86-64's `CONTEXT`, as much as a sample reads (flags at 0x30, rsp
    /// at 0x98, rip at 0xF8), its whole 0x4D0 bytes 16-aligned.
    #[repr(C, align(16))]
    struct Context([u8; 0x4D0]);

    /// The game's DLL and offset `at` is in, if any.
    fn where_in(at: usize) -> Option<String> {
        for dll in ["engine.dll", "client.dll", "rp-2700g.dll", "server.dll"] {
            let w: Vec<u16> = dll.encode_utf16().chain(Some(0)).collect();
            // SAFETY: a NUL-ended name; a module loaded or none.
            let base = unsafe { GetModuleHandleW(w.as_ptr()) } as usize;
            if base != 0 && at >= base && at < base + (64 << 20) {
                return Some(format!("{dll}+{:#x}", at - base));
            }
        }
        None
    }

    /// With `LEGACYSYNC_TRACE`: when no frame has come for a few seconds,
    /// where the engine's thread is (its rip and the game's addresses on
    /// its stack, newest first), five samples.
    fn sampler(id: u32, frames: &'static AtomicU32, stop: &'static std::sync::atomic::AtomicBool) {
        // SAFETY: the engine's thread, alive while `stop` is false.
        let h = unsafe { OpenThread(0x1F_03FF, 0, id) };
        if h.is_null() {
            return;
        }
        watch(h);
        let mut last = (u32::MAX, std::time::Instant::now());
        while !stop.load(Ordering::Relaxed) {
            std::thread::sleep(std::time::Duration::from_millis(500));
            let n = frames.load(Ordering::Relaxed);
            if n != last.0 {
                last = (n, std::time::Instant::now());
                continue;
            }
            if last.1.elapsed().as_secs() < 4 {
                continue;
            }
            for _ in 0..5 {
                let mut c = Context([0; 0x4D0]);
                c.0[0x30..0x34].copy_from_slice(&0x0010_0001u32.to_le_bytes());
                // SAFETY: suspended for the read, resumed at once.
                let ok = unsafe {
                    SuspendThread(h);
                    let ok = GetThreadContext(h, &raw mut c);
                    ResumeThread(h);
                    ok
                };
                if ok == 0 {
                    break;
                }
                let q = |o: usize| usize::from_le_bytes(c.0[o..o + 8].try_into().unwrap_or([0; 8]));
                let (rip, rsp) = (q(0xF8), q(0x98));
                let mut line = format!(
                    "legacysync game: stuck at frame {n}: {}",
                    where_in(rip).unwrap_or(format!("{rip:#x}"))
                );
                for k in 0..256 {
                    // SAFETY: the thread's own stack, readable in this process.
                    let v = unsafe { std::ptr::read_volatile((rsp + 8 * k) as *const usize) };
                    if let Some(w) = where_in(v) {
                        line.push_str(&format!(" < {w}"));
                    }
                }
                eprintln!("{line}");
                std::thread::sleep(std::time::Duration::from_millis(300));
            }
            last.1 = std::time::Instant::now();
        }
        // SAFETY: opened above.
        unsafe { CloseHandle(h) };
    }
    /// R737 (debug): `LEGACYSYNC_WATCH=<hex offset in engine.dll>`: a
    /// hardware write watch (DR0, 4 bytes) on that word of the engine's
    /// thread; every write that leaves it outside 0..=512 is said with the
    /// writer (rip after the write) and the game's addresses on the stack.
    static WATCH_AT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    static WATCH_SAID: AtomicU32 = AtomicU32::new(0);

    fn watch(h: *mut c_void) {
        let Some(off) = std::env::var("LEGACYSYNC_WATCH")
            .ok()
            .and_then(|v| usize::from_str_radix(v.trim_start_matches("0x"), 16).ok())
        else {
            return;
        };
        let w: Vec<u16> = "engine.dll".encode_utf16().chain(Some(0)).collect();
        let mut base = 0;
        for _ in 0..600 {
            // SAFETY: a NUL-ended name; a module loaded or none.
            base = unsafe { GetModuleHandleW(w.as_ptr()) } as usize;
            if base != 0 {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        if base == 0 {
            eprintln!("legacysync game: watch: engine.dll never loaded");
            return;
        }
        WATCH_AT.store(base + off, Ordering::Relaxed);
        let mut c = Context([0; 0x4D0]);
        // CONTEXT_DEBUG_REGISTERS
        c.0[0x30..0x34].copy_from_slice(&0x0010_0010u32.to_le_bytes());
        // SAFETY: suspended while its debug registers are set.
        let ok = unsafe {
            SuspendThread(h);
            let mut ok = GetThreadContext(h, &raw mut c);
            if ok != 0 {
                c.0[0x48..0x50].copy_from_slice(&(base + off).to_le_bytes());
                // DR7: L0 on, a write (RW0 = 01), 4 bytes (LEN0 = 11)
                c.0[0x70..0x78].copy_from_slice(&0x000D_0001usize.to_le_bytes());
                ok = SetThreadContext(h, &raw const c);
            }
            ResumeThread(h);
            ok
        };
        eprintln!(
            "legacysync game: watch on engine.dll+{off:#x} ({})",
            if ok != 0 { "set" } else { "not set" }
        );
    }

    static SHOTS: AtomicU32 = AtomicU32::new(0);
    /// Time in the feed and in the model's render, for the trace.
    static SAMPLER_STOP: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

    /// `EXCEPTION_POINTERS`: the record's code and address are all a
    /// trace reads.
    #[repr(C)]
    struct Pointers {
        record: *const Record,
        context: *const c_void,
    }
    #[repr(C)]
    struct Record {
        code: u32,
        flags: u32,
        next: *const Record,
        address: *const c_void,
        params: u32,
        info: [usize; 15],
    }

    /// With `LEGACYSYNC_TRACE`: a fault in the game's code said with its
    /// DLL and offset (read against `llvm-objdump` of that DLL).
    unsafe extern "system" fn windows_fault_note(p: *mut Pointers) -> i32 {
        // SAFETY: Windows hands the handler a live record.
        let r = unsafe { &*(*p).record };
        if r.code == 0x8000_0004 {
            let at = WATCH_AT.load(Ordering::Relaxed);
            if at == 0 {
                return 0;
            }
            // SAFETY: the watched word, in the engine's loaded image.
            let v = unsafe { std::ptr::read_volatile(at as *const i32) };
            if !(0..=512).contains(&v) && WATCH_SAID.fetch_add(1, Ordering::Relaxed) < 3 {
                let rip = r.address as usize;
                // SAFETY: Windows hands the handler a live context.
                let rsp = unsafe { *((*p).context.cast::<u8>().add(0x98).cast::<usize>()) };
                let mut said = format!(
                    "legacysync game: watch: {v} written at {}",
                    where_in(rip).unwrap_or(format!("{rip:#x}"))
                );
                for k in 0..256 {
                    // SAFETY: the writing thread's own stack, in this process.
                    let w = unsafe { std::ptr::read_volatile((rsp + 8 * k) as *const usize) };
                    if let Some(w) = where_in(w) {
                        said.push_str(&format!(" < {w}"));
                    }
                }
                eprintln!("{said}");
            }
            return -1;
        }
        if r.code == 0xC000_0005 || r.code == 0xC000_001D || r.code == 0xC000_0094 {
            let at = r.address as usize;
            let mut said = format!("legacysync game: fault {:08X} at {at:#x}", r.code);
            for dll in ["engine.dll", "client.dll", "rp-2700g.dll"] {
                let w: Vec<u16> = dll.encode_utf16().chain(Some(0)).collect();
                // SAFETY: a NUL-ended name; a module already loaded or none.
                let base = unsafe { GetModuleHandleW(w.as_ptr()) } as usize;
                if base != 0 && at >= base && at < base + (64 << 20) {
                    said.push_str(&format!(" = {dll}+{:#x}", at - base));
                }
            }
            if r.code == 0xC000_0005 {
                said.push_str(&format!(" (reading or writing {:#x})", r.info[1]));
            }
            // R737: the callers, walked by Windows' own unwinder (through
            // the exception's frame to the faulting one; a fault in memcpy
            // says nothing without them), and the call's first three
            // arguments (CONTEXT's Rcx, Rdx and R8 at 0x80, 0x88, 0xB8).
            // SAFETY: Windows hands the handler a live context.
            let reg = |at: usize| unsafe { *((*p).context.cast::<u8>().add(at).cast::<usize>()) };
            said.push_str(&format!(
                " (rcx {:#x} rdx {:#x} r8 {:#x})",
                reg(0x80),
                reg(0x88),
                reg(0xB8)
            ));
            let mut frames = [std::ptr::null_mut(); 48];
            // SAFETY: room for 48 frames; no hash asked for.
            let n = unsafe {
                RtlCaptureStackBackTrace(0, 48, frames.as_mut_ptr(), std::ptr::null_mut())
            };
            for f in &frames[..usize::from(n)] {
                if let Some(w) = where_in(*f as usize) {
                    said.push_str(&format!(" < {w}"));
                }
            }
            eprintln!("{said}");
        }
        0
    }
    const MEM_COMMIT_RESERVE: u32 = 0x3000;
    const MEM_RELEASE: u32 = 0x8000;
    const PAGE_READWRITE: u32 = 4;

    /// `rp_pc.h`'s `struct rp_pc_host`, field for field.
    #[repr(C)]
    struct Host {
        version: u32,
        size: u32,
        ctx: *mut c_void,
        write: unsafe extern "C" fn(*mut c_void, c_int, *const u8, usize, *mut c_int) -> i64,
        read: unsafe extern "C" fn(*mut c_void, c_int, *mut u8, usize, *mut c_int) -> i64,
        open: unsafe extern "C" fn(*mut c_void, *const c_char, u32, *mut c_int) -> c_int,
        close: unsafe extern "C" fn(*mut c_void, c_int, *mut c_int) -> c_int,
        seek: unsafe extern "C" fn(*mut c_void, c_int, i64, c_int, *mut c_int) -> i64,
        stat: unsafe extern "C" fn(
            *mut c_void,
            *const c_char,
            *mut c_int,
            *mut i64,
            *mut i64,
        ) -> c_int,
        remove: unsafe extern "C" fn(*mut c_void, *const c_char, *mut c_int) -> c_int,
        mkdir: unsafe extern "C" fn(*mut c_void, *const c_char, *mut c_int) -> c_int,
        rename:
            unsafe extern "C" fn(*mut c_void, *const c_char, *const c_char, *mut c_int) -> c_int,
        dir_open: unsafe extern "C" fn(*mut c_void, *const c_char, *mut c_int) -> c_int,
        dir_next: unsafe extern "C" fn(*mut c_void, c_int, *mut c_char, usize, *mut c_int) -> c_int,
        dir_close: unsafe extern "C" fn(*mut c_void, c_int),
        heap: unsafe extern "C" fn(*mut c_void, usize) -> *mut c_void,
        time_us: unsafe extern "C" fn(*mut c_void) -> u64,
        input_open: unsafe extern "C" fn(*mut c_void, c_int) -> c_int,
        input_poll: unsafe extern "C" fn(*mut c_void, *mut Event) -> c_int,
        gfx_open: unsafe extern "C" fn(*mut c_void, *mut Gfx) -> c_int,
        gfx_frame: unsafe extern "C" fn(*mut c_void, *const Part, usize, *mut c_int) -> c_int,
        gfx_wait: unsafe extern "C" fn(*mut c_void) -> c_int,
        gfx_close: unsafe extern "C" fn(*mut c_void) -> c_int,
        module_load: unsafe extern "C" fn(*mut c_void, *const c_char) -> *mut c_void,
        module_free: unsafe extern "C" fn(*mut c_void, *mut c_void) -> c_int,
        module_find: unsafe extern "C" fn(*mut c_void, *mut c_void, *const c_char) -> *mut c_void,
        module_name: unsafe extern "C" fn(*mut c_void, *mut c_void, *const c_void) -> *const c_char,
        module_error: unsafe extern "C" fn(*mut c_void) -> *const c_char,
        snd_open: unsafe extern "C" fn(*mut c_void, u32, c_int, *mut c_int) -> c_int,
        snd_write: unsafe extern "C" fn(*mut c_void, *const i16, usize) -> c_int,
        snd_played: unsafe extern "C" fn(*mut c_void) -> i64,
        snd_close: unsafe extern "C" fn(*mut c_void) -> c_int,
        snd_room: unsafe extern "C" fn(*mut c_void) -> c_int,
    }
    const VERSION: u32 = 3;
    // rp_pc.h's open flags
    const F_READ: u32 = 1;
    const F_WRITE: u32 = 2;
    const F_CREATE: u32 = 4;
    const F_TRUNC: u32 = 8;
    const F_APPEND: u32 = 16;
    // picolibc's errno values the face passes on
    const ENOENT: c_int = 2;
    const EIO: c_int = 5;
    const EBADF: c_int = 9;
    const EACCES: c_int = 13;
    const EINVAL: c_int = 22;

    /// `struct rp_gfx_part`.
    #[repr(C)]
    struct Part {
        words: *const u32,
        count: usize,
    }

    /// One copy of the 2700G model's DLL (`ports/xash/pc/mbx_pc.c`): its
    /// chip state and memory are that DLL's own, so each copy loaded (under
    /// its own file name) is a chip of its own.
    #[derive(Clone, Copy)]
    struct Model {
        start: unsafe extern "C" fn(Option<unsafe extern "C" fn(*const c_char)>) -> *mut u8,
        write: unsafe extern "C" fn(u32, u32),
        read: unsafe extern "C" fn(u32) -> u32,
        advance: unsafe extern "C" fn(i64),
    }

    /// A drawing thread's chip: its model, its memory, its clock.
    struct Chip {
        m: Model,
        us: u32,
    }

    static ONE_PLAY: Mutex<()> = Mutex::new(());

    thread_local! {
        /// This thread's chip (a drawing thread's own, for its life).
        static CHIP: std::cell::Cell<*mut Chip> = const { std::cell::Cell::new(std::ptr::null_mut()) };
    }

    fn chip<R>(f: impl FnOnce(&mut Chip) -> R) -> R {
        let c = CHIP.with(std::cell::Cell::get);
        assert!(!c.is_null(), "a chip is this thread's");
        // SAFETY: set by this thread's worker for its life, used only here.
        f(unsafe { &mut *c })
    }

    /// The driver's clock: each read moves the model on 10 us, so a wait on
    /// the chip's status ends as on the device, in the model's time. It
    /// wraps as the device's 32-bit timer does (R816: the bot's whole run
    /// ended when it overflowed, 71.6 minutes of the model's time in).
    fn model_now() -> u32 {
        chip(|c| {
            // SAFETY: the chip's own model.
            unsafe { (c.m.advance)(10_000) };
            c.us = c.us.wrapping_add(10);
            c.us
        })
    }

    const CLOCK: ta::Clock = ta::Clock {
        now: model_now,
        ticks_per_ms: 1000,
    };

    /// The register window, as the driver writes it, into this thread's chip.
    struct Regs;
    impl RegisterBus for Regs {
        fn read32(&mut self, offset: usize) -> u32 {
            // SAFETY: the chip's model answers any offset.
            chip(|c| unsafe { (c.m.read)(offset as u32) })
        }
        fn write32(&mut self, offset: usize, value: u32) {
            // SAFETY: as `read32`.
            chip(|c| unsafe { (c.m.write)(offset as u32, value) });
        }
    }

    /// A frame for a drawing thread: its words, and the texture memory as
    /// the engine had it when the frame was handed over.
    struct Job {
        seq: u64,
        parts: Vec<Vec<u32>>,
        tex: std::sync::Arc<Vec<u8>>,
        /// The picture's step the game had asked for (`rp_gfx_look`).
        look: u8,
    }

    /// A frame drawn: the screen (RGB565), or why not.
    struct Done {
        seq: u64,
        screen: Result<(u8, Vec<u8>), c_int>,
        feed_ns: u64,
        render_ns: u64,
    }

    /// The model in `dll`, loaded.
    fn model(dll: &std::path::Path) -> Result<(*mut c_void, Model), String> {
        // SAFETY: a copy of the play's own model DLL, by its full path.
        let h = unsafe { LoadLibraryW(wide(dll).as_ptr()) };
        if h.is_null() {
            return Err(format!("{}: not loaded", dll.display()));
        }
        // SAFETY: the model's own signatures (ports/xash/pc/mbx_pc.c).
        let m = unsafe {
            let f = |n: &CStr| proc(h, n);
            match (
                f(c"rp_2700g_start"),
                f(c"rp_2700g_write"),
                f(c"rp_2700g_read"),
                f(c"rp_2700g_advance"),
            ) {
                (Ok(a), Ok(b), Ok(c), Ok(d)) => Model {
                    start: std::mem::transmute::<
                        *mut c_void,
                        unsafe extern "C" fn(
                            Option<unsafe extern "C" fn(*const c_char)>,
                        ) -> *mut u8,
                    >(a),
                    write: std::mem::transmute::<*mut c_void, unsafe extern "C" fn(u32, u32)>(b),
                    read: std::mem::transmute::<*mut c_void, unsafe extern "C" fn(u32) -> u32>(c),
                    advance: std::mem::transmute::<*mut c_void, unsafe extern "C" fn(i64)>(d),
                },
                _ => return Err(format!("{}: not the 2700G's model", dll.display())),
            }
        };
        Ok((h, m))
    }

    /// The 2700G for an old program's recording (R1351): the model, driven
    /// by the X51v's own code for old games ([`rp_ce_load::solid`]).
    pub struct Chip3d {
        solid: Option<Solid>,
        chip: Box<Chip>,
        vram: *mut u8,
        dll: *mut c_void,
    }

    /// The X51v's clock and waits, on the model's time.
    const TOOLS: Tools = Tools {
        clock: CLOCK,
        delay: |us| {
            for _ in 0..us.div_ceil(10) {
                let _ = model_now();
            }
        },
        drain: || {},
    };

    impl Chip3d {
        /// The model in `dll`, a copy no other chip uses
        /// ([`crate::leftovers::models`]): two in one would share a memory.
        ///
        /// # Errors
        /// It isn't there, or doesn't start.
        pub fn open(dll: &std::path::Path) -> Result<Self, String> {
            let (dll, m) = model(dll)?;
            // SAFETY: the model's own signature.
            let vram = unsafe { (m.start)(Some(model_said)) };
            let mut c = Self {
                solid: None,
                chip: Box::new(Chip { m, us: 0 }),
                vram,
                dll,
            };
            c.solid = c.with(|_, mem| Solid::open(&mut Regs, mem, TOOLS));
            if c.solid.is_none() {
                return Err("it doesn't answer".into());
            }
            Ok(c)
        }

        /// `f` with this chip as the thread's, and its memory.
        fn with<R>(&mut self, f: impl FnOnce(Option<&mut Solid>, &mut [u8]) -> R) -> R {
            let before = CHIP.with(|x| x.replace(&raw mut *self.chip));
            // SAFETY: the model's 16 MiB, this value's alone.
            let mem = unsafe { std::slice::from_raw_parts_mut(self.vram, 16 << 20) };
            let r = f(self.solid.as_mut(), mem);
            CHIP.with(|x| x.set(before));
            r
        }

        /// Texels at `at` in the textures' memory.
        pub fn texels(&mut self, at: u32, texels: &[u16]) {
            self.with(|s, mem| {
                if let Some(s) = s {
                    s.texels(&mut Regs, mem, at, texels);
                }
            });
        }

        /// A frame's words drawn; whether it was.
        pub fn frame(&mut self, words: &[u32]) -> bool {
            let mut words = words.to_vec();
            rp_ce_load::solid::as_floats(&mut words);
            self.with(|s, mem| {
                s.is_some_and(|s| {
                    let lost = s.lost;
                    s.frame(&mut Regs, mem, &words);
                    s.wait(&mut Regs, mem);
                    s.copy_by_hand(mem);
                    s.lost == lost
                })
            })
        }

        /// The glass (RGB565).
        #[must_use]
        pub fn picture(&self) -> &[u8] {
            // SAFETY: the model's 16 MiB, this value's alone.
            unsafe { std::slice::from_raw_parts(self.vram, PICTURE) }
        }
    }

    impl Drop for Chip3d {
        fn drop(&mut self) {
            // SAFETY: loaded by `open`, none of its code running.
            unsafe { FreeLibrary(self.dll) };
        }
    }

    /// A drawing thread: its own model (`dll`, a copy), set up as the
    /// runner sets up the chip, then each frame it is handed drawn.
    fn worker(
        dll: PathBuf,
        jobs: std::sync::Arc<Mutex<std::sync::mpsc::Receiver<Job>>>,
        done: std::sync::mpsc::Sender<Done>,
    ) {
        let fail = |e: c_int| {
            let _ = done.send(Done {
                seq: u64::MAX,
                screen: Err(e),
                feed_ns: 0,
                render_ns: 0,
            });
        };
        let Ok((h, m)) = model(&dll) else {
            return fail(EIO);
        };
        // SAFETY: as above.
        let vram = unsafe { (m.start)(Some(model_said)) };
        let mut c = Chip { m, us: 0 };
        CHIP.with(|x| x.set(&raw mut c));
        let mut regs = Regs;
        regs.write32(
            rp_drv_mbx_display::clock::MBXCLK,
            rp_drv_mbx_display::clock::with_3d(0),
        );
        // SAFETY: the model's 16 MiB.
        let mem = unsafe { std::slice::from_raw_parts_mut(vram, 16 << 20) };
        let delay = |us: u32| {
            for _ in 0..us.div_ceil(10) {
                let _ = model_now();
            }
        };
        let Ok(ready) = ta::set_up(&mut regs, mem, TA_PM, &KEEP, delay, || {}, CLOCK) else {
            CHIP.with(|x| x.set(std::ptr::null_mut()));
            return fail(EIO);
        };
        loop {
            let job = {
                let rx = jobs
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                rx.recv()
            };
            let Ok(job) = job else { break };
            // SAFETY: the model's 16 MiB, this thread's alone.
            let mem = unsafe { std::slice::from_raw_parts_mut(vram, 16 << 20) };
            let at = TEX_AT as usize;
            mem[at..at + job.tex.len()].copy_from_slice(&job.tex);
            drop(job.tex);
            let parts: Vec<&[u32]> = job.parts.iter().map(Vec::as_slice).collect();
            let (r, feed_ns, render_ns) = render(&ready, mem, &parts);
            let screen = r.map(|()| (job.look, mem[..STRIDE * super::H as usize].to_vec()));
            if done
                .send(Done {
                    seq: job.seq,
                    screen,
                    feed_ns,
                    render_ns,
                })
                .is_err()
            {
                break;
            }
        }
        CHIP.with(|x| x.set(std::ptr::null_mut()));
        // SAFETY: loaded above, its code no longer running on this thread.
        unsafe { FreeLibrary(h) };
    }

    /// One frame's words drawn by this thread's chip, as the runner draws
    /// them: the background, each part's runs, the 3D core started on the
    /// tile accelerator's lists. Its time in the feed and in the render.
    fn render(
        ready: &ta::Ready,
        vram: &mut [u8],
        parts: &[&[u32]],
    ) -> (Result<(), c_int>, u64, u64) {
        let t0 = std::time::Instant::now();
        let _ = ta::clear(vram, &TA);
        let mut regs = Regs;
        let mut feed = ta::Feed::start(&mut regs, ready, &TA, CLOCK, TA_LIMIT_US);
        let bg = background();
        let _ = ta::draws(&[&bg]).all(|i| feed.put(i));
        for words in parts {
            rp_port::gfx::send_runs(
                words,
                &mut feed,
                |f, ws| f.put_words(ws),
                |f| f.put(ta::Item::End),
            );
        }
        if !feed.finish().done {
            return (Err(EIO), t0.elapsed().as_nanos() as u64, 0);
        }
        let t1 = std::time::Instant::now();
        let feed_ns = (t1 - t0).as_nanos() as u64;
        let en = regs.read32(MBX + reg::ENABLE);
        regs.write32(MBX + reg::CLEAR, m3::RENDER_DONE);
        regs.write32(MBX + reg::ENABLE, en | m3::RENDER_DONE);
        for (off, v) in binner::start_table(&FROM_TA, SCREEN) {
            regs.write32(MBX + off, v);
        }
        for _ in 0..100_000 {
            if regs.read32(MBX + reg::STATUS) & m3::RENDER_DONE != 0 {
                return (Ok(()), feed_ns, t1.elapsed().as_nanos() as u64);
            }
            let _ = model_now();
        }
        (Err(EIO), feed_ns, t1.elapsed().as_nanos() as u64)
    }

    // The X51v runner's layout (ports/runner/src/gfx.rs: LAY_SDRAM, the
    // game's every frame), so the model draws from the same addresses.
    const STRIDE: usize = super::W as usize * 2;
    const PM_TABLE: u32 = 0x000F_C000;
    const TAIL: u32 = 0x0010_0000;
    const TAIL_BYTES: u32 = 0x1_0000;
    const TA_REGIONS: u32 = 0x0012_0000;
    const PM: u32 = 0x0020_0000;
    const PM_SIZE: u32 = 0x0050_0000;
    const TEX_AT: u32 = 0x0080_0000;
    const TEX_BYTES: u32 = 0x0070_0000;
    const SAFE: u32 = 0x000B_0000;
    const KEEP: [(u32, u32); 4] = [
        (0, SAFE),
        (TAIL, TAIL_BYTES),
        (TA_REGIONS, 0x4B08),
        (TEX_AT, TEX_BYTES),
    ];
    const TA: ta::Layout = ta::Layout {
        tail: TAIL,
        tail_bytes: TAIL_BYTES,
        regions: TA_REGIONS,
        width: super::W,
        height: super::H,
    };
    const TA_PM: ta::ParamMemory = ta::ParamMemory {
        at: PM,
        size: PM_SIZE,
        table: PM_TABLE,
    };
    const FROM_TA: binner::Layout = binner::Layout {
        params: PM,
        params_size: PM_SIZE,
        regions: TA_REGIONS,
        w: super::W as u16,
        h: super::H as u16,
    };
    const SCREEN: Target = Target {
        picture: Picture::packed(0, super::W as u16, super::H as u16, PixelFormat::Rgb565),
        x: 0,
        y: 0,
    };
    const TA_LIMIT_US: u32 = 200_000;

    /// The runner's background: the screen cleared to opaque black first
    /// (ports/runner/src/gfx.rs `background`, the same words).
    fn background() -> [u32; 26] {
        let mut s = [0u32; 26];
        s[..6].copy_from_slice(&[
            0x1000_0053,
            m3::depth_test(0x2260_0E80, m3::depth::ALWAYS, true),
            m3::ISP_ALWAYS,
            ta::clip(super::W, super::H),
            0,
            ta::STRIP,
        ]);
        let one = 1.0f32.to_bits();
        let f = |v: i32| rp_mbx3d_render::fixed::f32_bits(v, 0);
        for (k, (x, y)) in [
            (0, 0),
            (super::W as i32, 0),
            (0, super::H as i32),
            (super::W as i32, super::H as i32),
        ]
        .into_iter()
        .enumerate()
        {
            s[6 + 5 * k..11 + 5 * k].copy_from_slice(&[f(x), f(y), 0, one, 0xFF00_0000]);
        }
        s
    }

    enum Key {
        None,
        /// A frame was taken: the engine's drain of old presses comes next.
        Drain,
        /// Then its wait: the key.
        Press,
    }

    struct Player<'a> {
        play: &'a Play,
        files: HashMap<c_int, std::fs::File>,
        dirs: HashMap<c_int, (Vec<(String, bool)>, usize)>,
        next: c_int,
        heaps: Vec<(usize, usize)>,
        modules: Vec<(usize, String)>,
        /// Each module's functions by address, its exports' names: what a
        /// saved game stores a think or use function as (read from the
        /// DLL's export table the first time a name is asked).
        names: HashMap<usize, HashMap<usize, CString>>,
        error: CString,
        t0: std::time::Instant,
        console: Vec<u8>,
        tail: Vec<String>,
        kept: Vec<String>,
        gfx: Option<Gfx>,
        /// The texture memory the engine writes (`Gfx::tex`): a copy of it
        /// goes with each frame to its drawing thread.
        tex: Vec<u8>,
        /// What `Gfx::screen` shows (the drawn frames go to `frame`).
        screen: Vec<u8>,
        /// The drawing threads: their model copies, the frames for them,
        /// what they drew (by frame number), the frames taken (frame number
        /// and shot) not yet handed on.
        model_dlls: Vec<PathBuf>,
        jobs: Option<std::sync::mpsc::SyncSender<Job>>,
        done: Option<std::sync::mpsc::Receiver<Done>>,
        workers: Vec<std::thread::JoinHandle<()>>,
        seq: u64,
        drawn: HashMap<u64, Result<(u8, Vec<u8>), c_int>>,
        /// The face's `rp_pc_look` (the game's picture step), once loaded.
        look: *const c_int,
        look_seen: Option<u8>,
        /// The game's sound: its format once opened, whether open now,
        /// what it wrote, the frames kept so far (its play position).
        snd: Option<(u32, u16)>,
        snd_on: bool,
        samples: Vec<i16>,
        snd_shots: u64,
        /// The engine's clock ([`h_time_us`]).
        clock_us: u64,
        shots: std::collections::VecDeque<(u64, u32)>,
        feed_ns: u64,
        render_ns: u64,
        key: Key,
        frames: u32,
        ended: bool,
        frame: &'a mut dyn FnMut(u32, &[u8]) -> bool,
        refused: u32,
        /// R624: the tape's answers, kind by kind, and its frames' times.
        taped: Option<Taping>,
    }

    /// A tape's answers by kind (each in its own order: the PC's C library
    /// reaches the files by another path than the device's, so only what
    /// decides the play is taken from the tape; the files are the card's),
    /// and the video's clock.
    #[derive(Default)]
    struct Taping {
        /// Each answer with the frame it came in (the frames handed to the
        /// chip before it): a frame's answers go to that frame only, so a
        /// C library that reads its clock more or less often than the
        /// device's never carries a difference into the next frame.
        times: Q<u64>,
        polls: Q<Result<Option<Event>, rp_hal_cabi::Errno>>,
        played: Q<Result<u64, rp_hal_cabi::Errno>>,
        rooms: Q<Result<u64, rp_hal_cabi::Errno>>,
        writes: Q<Result<u64, rp_hal_cabi::Errno>>,
        /// The frame the play is in; answers of frames gone by not asked
        /// for, and asks past a frame's answers.
        at: u32,
        unasked: u64,
        past: u64,
        /// The frames the device handed over on the tape.
        frames_taped: u32,
        /// The device's last time given, the first and last on the tape.
        now: u64,
        first: u64,
        end: u64,
        /// The tape ran out (or the play left it): the game asked to end.
        over: bool,
        quit_sent: bool,
        /// Each frame handed to the chip: the device's time then.
        frame_us: HashMap<u64, u64>,
        /// The video's next frame's time, its frames so far, the picture
        /// shown until the next frame drawn.
        out_us: u64,
        out_n: u32,
        last: Option<Vec<u8>>,
        snd_open_us: Option<u64>,
        /// R890: the device's speaker's played count at each read, and
        /// the device's time then: the track is laid out by it.
        heard: Vec<(u64, u64)>,
        /// Sample frames the device's mixer took that the PC's engine
        /// didn't hand over at that write (each a slide of the sound).
        short: u64,
        shorts: u32,
    }

    type Q<T> = std::collections::VecDeque<(u32, T)>;

    impl Taping {
        fn from(tape: &[u8]) -> Result<Self, String> {
            use rp_port::tape::{Call, Record, Replay};
            let mut r = Replay::new(tape).ok_or("not a tape (no RPIN header)")?;
            let _ = r.args();
            let mut t = Self::default();
            let mut frame = 0u32;
            while let Some(rec) = r.next_record() {
                match rec {
                    Record::Time(us) => t.times.push_back((frame, us)),
                    Record::Poll(p) => t.polls.push_back((frame, p)),
                    Record::Answer(Call::SndPlayed, a) => t.played.push_back((frame, a)),
                    Record::Answer(Call::SndRoom, a) => t.rooms.push_back((frame, a)),
                    Record::Answer(Call::SndWrite, a) => t.writes.push_back((frame, a)),
                    Record::Answer(Call::GfxFrame, _) => frame += 1,
                    _ => {}
                }
            }
            if !r.done() {
                return Err(format!("the tape is damaged at {:?}", r.left()));
            }
            t.frames_taped = frame;
            t.first = t.times.front().ok_or("the tape holds no clock read")?.1;
            t.end = t.times.back().map_or(t.first, |x| x.1);
            t.now = t.first;
            t.out_us = t.first;
            Ok(t)
        }

        /// This frame's next answer from `q` (its earlier frames' left
        /// over counted and dropped); `None` past this frame's answers.
        fn take<T>(q: &mut Q<T>, at: u32, unasked: &mut u64, past: &mut u64) -> Option<T> {
            while q.front().is_some_and(|f| f.0 < at) {
                q.pop_front();
                *unasked += 1;
            }
            if q.front().is_some_and(|f| f.0 == at) {
                return q.pop_front().map(|f| f.1);
            }
            *past += 1;
            None
        }

        /// The play is past the tape's last frame's answers.
        fn done(&self) -> bool {
            self.times.back().is_none_or(|f| f.0 < self.at)
        }
    }

    /// # Safety
    /// `ctx` is the play's own [`Player`], alive for the call.
    unsafe fn me<'b>(ctx: *mut c_void) -> &'b mut Player<'b> {
        // SAFETY: the caller's contract.
        unsafe { &mut *ctx.cast::<Player<'b>>() }
    }

    /// # Safety
    /// `p` is null or a NUL-ended string alive for the call.
    unsafe fn text<'b>(p: *const c_char) -> Option<&'b str> {
        if p.is_null() {
            return None;
        }
        // SAFETY: the caller's contract.
        unsafe { CStr::from_ptr(p) }.to_str().ok()
    }

    fn set(err: *mut c_int, v: c_int) {
        if !err.is_null() {
            // SAFETY: the face passes its own int's address.
            unsafe { *err = v };
        }
    }

    impl Player<'_> {
        /// A path to read: the base first, then the mounts.
        fn read_path(&self, path: &str) -> Option<PathBuf> {
            let base = [(self.play.base.0.clone(), self.play.base.1.clone())];
            if let Some(p) = map_path(&base, path) {
                return Some(p);
            }
            map_path(&self.play.mounts, path)
        }
        /// A path to write: the base only.
        fn write_path(&self, path: &str) -> Option<PathBuf> {
            map_path(
                &[(self.play.base.0.clone(), self.play.base.1.clone())],
                path,
            )
        }
        fn said(&mut self, bytes: &[u8]) {
            self.console.extend_from_slice(bytes);
            while let Some(at) = self.console.iter().position(|b| *b == b'\n') {
                let line: Vec<u8> = self.console.drain(..=at).collect();
                let line = String::from_utf8_lossy(&line).trim_end().to_string();
                match shot_of(&line) {
                    Some(Shot::Frame(n)) => self.take(n),
                    Some(Shot::End) => self.ended = true,
                    None => {}
                }
                if std::env::var_os("LEGACYSYNC_TRACE").is_some() {
                    eprintln!("  | {line}");
                }
                if self
                    .play
                    .keep
                    .as_deref()
                    .is_some_and(|k| k.split('|').any(|p| line.contains(p)))
                {
                    self.kept.push(line.clone());
                }
                if self.tail.len() == 200 {
                    self.tail.remove(0);
                }
                self.tail.push(line);
            }
        }
        /// Frame `n` (the engine's count) is the last one handed over: its
        /// picture goes on when its drawing thread has drawn it.
        fn take(&mut self, n: u32) {
            // R620's lead: the texture memory at frame N, beside the
            // emulator's (`RETROPANE_DEMO_TEXDUMP`)
            if let Some(to) = std::env::var_os("LEGACYSYNC_TEXDUMP_TO")
                && std::env::var("LEGACYSYNC_TEXDUMP")
                    .ok()
                    .and_then(|v| v.parse().ok())
                    == Some(n)
            {
                let _ = std::fs::write(PathBuf::from(to), &self.tex);
            }
            if self.seq > 0 {
                self.shots.push_back((self.seq - 1, n));
            }
            SHOTS.store(n, Ordering::Relaxed);
            self.snd_shots += 1;
            self.key = Key::Drain;
            self.hand_on(false);
        }

        /// The drawn frames that are next in order handed to `frame`; with
        /// `wait`, every taken one (the play's end).
        fn hand_on(&mut self, wait: bool) {
            loop {
                if let Some(rx) = self.done.as_ref() {
                    loop {
                        let got = if wait && !self.shots.is_empty() {
                            rx.recv_timeout(std::time::Duration::from_secs(60)).ok()
                        } else {
                            rx.try_recv().ok()
                        };
                        let Some(d) = got else { break };
                        self.feed_ns += d.feed_ns;
                        self.render_ns += d.render_ns;
                        if d.seq == u64::MAX {
                            self.refused += 1;
                            continue;
                        }
                        // kept only while a screenshot may still ask for
                        // it: one pending, or the one the next shot names
                        // (the last frame handed over, `seq - 1`). A play
                        // that takes none (the campaign bot) kept every
                        // frame before: 130 GB in 55 minutes (R737's run 4)
                        let oldest = self
                            .shots
                            .front()
                            .map_or(self.seq.saturating_sub(1), |f| f.0);
                        if d.seq >= oldest {
                            self.drawn.insert(d.seq, d.screen);
                        }
                        self.drawn.retain(|k, _| *k >= oldest);
                        if self
                            .shots
                            .front()
                            .is_some_and(|f| self.drawn.contains_key(&f.0))
                        {
                            break;
                        }
                    }
                }
                let Some(&(seq, n)) = self.shots.front() else {
                    break;
                };
                let Some(screen) = self.drawn.remove(&seq) else {
                    if wait && self.done.is_some() {
                        continue;
                    }
                    break;
                };
                self.shots.pop_front();
                // frames drawn but never taken (a level's loading) go
                self.drawn.retain(|k, _| *k > seq);
                match screen {
                    Ok((look, screen)) => {
                        if Some(look) != self.look_seen {
                            self.look_seen = Some(look);
                            if std::env::var_os("LEGACYSYNC_TRACE").is_some() {
                                eprintln!("legacysync game: frame {n}: the picture's step {look}");
                            }
                        }
                        let rgb = screen_rgb_look(&screen, look);
                        if let Some(t) = self.taped.as_mut() {
                            // R624: the video's frames at 30 a second on
                            // the device's clock, each the last drawn by
                            // then (black before the first)
                            let at = t.frame_us.remove(&seq).unwrap_or(t.now);
                            let blank = vec![0u8; rgb.len()];
                            while t.out_us < at {
                                let show = t.last.as_deref().unwrap_or(&blank);
                                t.out_n += 1;
                                t.out_us += 33_333;
                                if !(self.frame)(t.out_n, show) {
                                    self.ended = true;
                                }
                            }
                            self.frames = t.out_n;
                            t.last = Some(rgb);
                        } else {
                            self.frames = n;
                            if !(self.frame)(n, &rgb) {
                                self.ended = true;
                            }
                        }
                        if n % 100 == 0 && std::env::var_os("LEGACYSYNC_TRACE").is_some() {
                            eprintln!(
                                "legacysync game: frame {n}: {:.0} ms in all; on {} drawing threads, the feeds {:.0} ms and the renders {:.0} ms of their time",
                                self.t0.elapsed().as_secs_f64() * 1e3,
                                self.workers.len(),
                                self.feed_ns as f64 / 1e6,
                                self.render_ns as f64 / 1e6
                            );
                        }
                    }
                    Err(_) => self.refused += 1,
                }
            }
        }

        /// The drawing threads stopped and joined, every taken frame first
        /// handed on.
        fn finish_drawing(&mut self) {
            if std::env::var_os("LEGACYSYNC_STREAMSTAT").is_some() {
                // each clock read steps the clock 1 us beside each frame's step
                eprintln!(
                    "legacysync: stream: {} frames, {} clock reads",
                    self.seq,
                    self.clock_us.saturating_sub(self.seq * 33_333)
                );
            }
            self.jobs = None;
            self.hand_on(true);
            for w in self.workers.drain(..) {
                let _ = w.join();
            }
            self.done = None;
            if let Some(t) = self.taped.as_mut()
                && let Some(last) = t.last.take()
            {
                while t.out_us <= t.end {
                    t.out_n += 1;
                    t.out_us += 33_333;
                    (self.frame)(t.out_n, &last);
                }
                self.frames = t.out_n;
            }
        }
    }

    unsafe extern "C" fn h_write(
        ctx: *mut c_void,
        fd: c_int,
        buf: *const u8,
        n: usize,
        err: *mut c_int,
    ) -> i64 {
        // SAFETY: the face's contract: the play's player, `n` bytes at `buf`.
        let (me, bytes) = unsafe { (me(ctx), std::slice::from_raw_parts(buf, n)) };
        if fd == 1 || fd == 2 {
            me.said(bytes);
            return n as i64;
        }
        match me.files.get_mut(&fd).map(|f| f.write_all(bytes)) {
            Some(Ok(())) => n as i64,
            Some(Err(_)) => {
                set(err, EIO);
                -1
            }
            None => {
                set(err, EBADF);
                -1
            }
        }
    }

    unsafe extern "C" fn h_read(
        ctx: *mut c_void,
        fd: c_int,
        buf: *mut u8,
        n: usize,
        err: *mut c_int,
    ) -> i64 {
        // SAFETY: as `h_write`, `n` writable bytes.
        let (me, bytes) = unsafe { (me(ctx), std::slice::from_raw_parts_mut(buf, n)) };
        match me.files.get_mut(&fd).map(|f| f.read(bytes)) {
            Some(Ok(k)) => k as i64,
            Some(Err(_)) => {
                set(err, EIO);
                -1
            }
            None if fd == 0 => 0,
            None => {
                set(err, EBADF);
                -1
            }
        }
    }

    unsafe extern "C" fn h_open(
        ctx: *mut c_void,
        path: *const c_char,
        flags: u32,
        err: *mut c_int,
    ) -> c_int {
        // SAFETY: the face's contract.
        let (me, path) = unsafe { (me(ctx), text(path)) };
        let Some(path) = path else {
            set(err, EINVAL);
            return -1;
        };
        let writing = flags & (F_WRITE | F_CREATE | F_TRUNC | F_APPEND) != 0;
        if std::env::var("LEGACYSYNC_TRACE").is_ok_and(|v| v == "files") {
            eprintln!("  open {path:?} {flags:#x}");
        }
        let at = if writing {
            me.write_path(path)
        } else {
            me.read_path(path)
        };
        let Some(at) = at else {
            set(err, if writing { EACCES } else { ENOENT });
            return -1;
        };
        let mut o = std::fs::OpenOptions::new();
        o.read(flags & F_READ != 0 || !writing)
            .write(flags & F_WRITE != 0)
            .create(flags & F_CREATE != 0)
            .truncate(flags & F_TRUNC != 0)
            .append(flags & F_APPEND != 0);
        match o.open(&at) {
            Ok(f) => {
                let fd = me.next;
                me.next += 1;
                me.files.insert(fd, f);
                fd
            }
            Err(e) => {
                set(
                    err,
                    if e.kind() == std::io::ErrorKind::NotFound {
                        ENOENT
                    } else {
                        EIO
                    },
                );
                -1
            }
        }
    }

    unsafe extern "C" fn h_close(ctx: *mut c_void, fd: c_int, err: *mut c_int) -> c_int {
        // SAFETY: the face's contract.
        let me = unsafe { me(ctx) };
        if me.files.remove(&fd).is_some() || fd <= 2 {
            0
        } else {
            set(err, EBADF);
            -1
        }
    }

    unsafe extern "C" fn h_seek(
        ctx: *mut c_void,
        fd: c_int,
        by: i64,
        whence: c_int,
        err: *mut c_int,
    ) -> i64 {
        // SAFETY: the face's contract.
        let me = unsafe { me(ctx) };
        let to = match whence {
            0 => SeekFrom::Start(by.max(0) as u64),
            1 => SeekFrom::Current(by),
            _ => SeekFrom::End(by),
        };
        match me.files.get_mut(&fd).map(|f| f.seek(to)) {
            Some(Ok(at)) => at as i64,
            Some(Err(_)) => {
                set(err, EINVAL);
                -1
            }
            None => {
                set(err, EBADF);
                -1
            }
        }
    }

    unsafe extern "C" fn h_stat(
        ctx: *mut c_void,
        path: *const c_char,
        kind: *mut c_int,
        size: *mut i64,
        mtime: *mut i64,
    ) -> c_int {
        // SAFETY: the face's contract: its own ints' addresses.
        let (me, path) = unsafe { (me(ctx), text(path)) };
        if std::env::var("LEGACYSYNC_TRACE").is_ok_and(|v| v == "files") {
            eprintln!(
                "  stat {path:?} -> {:?}",
                path.and_then(|p| me.read_path(p))
            );
        }
        let Some(md) = path
            .and_then(|p| me.read_path(p))
            .and_then(|p| std::fs::metadata(p).ok())
        else {
            // SAFETY: as above.
            unsafe { *kind = 0 };
            return -1;
        };
        let secs = md
            .modified()
            .ok()
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map_or(0, |d| d.as_secs() as i64);
        // SAFETY: as above.
        unsafe {
            *kind = if md.is_dir() { 2 } else { 1 };
            *size = md.len() as i64;
            *mtime = secs;
        }
        0
    }

    unsafe extern "C" fn h_remove(ctx: *mut c_void, path: *const c_char, err: *mut c_int) -> c_int {
        // SAFETY: the face's contract.
        let (me, path) = unsafe { (me(ctx), text(path)) };
        match path
            .and_then(|p| me.write_path(p))
            .map(std::fs::remove_file)
        {
            Some(Ok(())) => 0,
            _ => {
                set(err, ENOENT);
                -1
            }
        }
    }

    unsafe extern "C" fn h_mkdir(ctx: *mut c_void, path: *const c_char, err: *mut c_int) -> c_int {
        // SAFETY: the face's contract.
        let (me, path) = unsafe { (me(ctx), text(path)) };
        match path.and_then(|p| me.write_path(p)) {
            Some(p) if std::fs::create_dir_all(&p).is_ok() => 0,
            Some(_) => {
                set(err, EIO);
                -1
            }
            // a read-only folder is there already (`-rpbase`'s parent)
            None if path
                .and_then(|p| me.read_path(p))
                .is_some_and(|p| p.is_dir()) =>
            {
                0
            }
            None => {
                set(err, EACCES);
                -1
            }
        }
    }

    unsafe extern "C" fn h_rename(
        ctx: *mut c_void,
        from: *const c_char,
        to: *const c_char,
        err: *mut c_int,
    ) -> c_int {
        // SAFETY: the face's contract.
        let (me, from, to) = unsafe { (me(ctx), text(from), text(to)) };
        match (
            from.and_then(|p| me.write_path(p)),
            to.and_then(|p| me.write_path(p)),
        ) {
            (Some(a), Some(b)) if std::fs::rename(&a, &b).is_ok() => 0,
            _ => {
                set(err, EACCES);
                -1
            }
        }
    }

    unsafe extern "C" fn h_dir_open(
        ctx: *mut c_void,
        path: *const c_char,
        err: *mut c_int,
    ) -> c_int {
        // SAFETY: the face's contract.
        let (me, path) = unsafe { (me(ctx), text(path)) };
        let Some(path) = path else {
            set(err, EINVAL);
            return -1;
        };
        if std::env::var("LEGACYSYNC_TRACE").is_ok_and(|v| v == "files") {
            eprintln!("  dir {path:?}");
        }
        // the base's entries and the mount's, as one folder
        let mut names: Vec<(String, bool)> = Vec::new();
        let base = [(me.play.base.0.clone(), me.play.base.1.clone())];
        for dir in [map_path(&base, path), map_path(&me.play.mounts, path)]
            .into_iter()
            .flatten()
        {
            if let Ok(rd) = std::fs::read_dir(dir) {
                for e in rd.flatten() {
                    let name = e.file_name().to_string_lossy().into_owned();
                    if !names.iter().any(|n| n.0.eq_ignore_ascii_case(&name)) {
                        names.push((name, e.file_type().is_ok_and(|t| t.is_dir())));
                    }
                }
            }
        }
        if names.is_empty() && me.read_path(path).is_none_or(|p| !p.is_dir()) {
            set(err, ENOENT);
            return -1;
        }
        names.sort();
        let h = me.next;
        me.next += 1;
        me.dirs.insert(h, (names, 0));
        h
    }

    unsafe extern "C" fn h_dir_next(
        ctx: *mut c_void,
        dir: c_int,
        name: *mut c_char,
        cap: usize,
        is_dir: *mut c_int,
    ) -> c_int {
        // SAFETY: the face's contract: `cap` writable bytes at `name`.
        let me = unsafe { me(ctx) };
        let Some((names, at)) = me.dirs.get_mut(&dir) else {
            return 0;
        };
        let Some((n, d)) = names.get(*at) else {
            return 0;
        };
        *at += 1;
        let b = n.as_bytes();
        let k = b.len().min(cap.saturating_sub(1));
        // SAFETY: `k + 1 <= cap` bytes written.
        unsafe {
            std::ptr::copy_nonoverlapping(b.as_ptr(), name.cast::<u8>(), k);
            *name.add(k) = 0;
            *is_dir = c_int::from(*d);
        }
        1
    }

    unsafe extern "C" fn h_dir_close(ctx: *mut c_void, dir: c_int) {
        // SAFETY: the face's contract.
        unsafe { me(ctx) }.dirs.remove(&dir);
    }

    unsafe extern "C" fn h_heap(ctx: *mut c_void, bytes: usize) -> *mut c_void {
        // SAFETY: the face's contract; the block is the DLL's until the
        // play ends, then freed here.
        let me = unsafe { me(ctx) };
        // At the same address each play, the DLLs' first, second... heap
        // at fixed 1 GiB steps from 64 GiB up (R1003: Windows' address
        // randomization put a replay's heap elsewhere each run, so a
        // trashed block's address couldn't be watched in the next; now a
        // deterministic replay is deterministic to the address too). Where
        // that place is taken, anywhere, as before.
        let fixed = (64usize << 30).wrapping_add(me.heaps.len() << 30);
        // SAFETY: a fresh allocation of the process's own; at `fixed` only
        // if that range is free (VirtualAlloc fails otherwise).
        let mut p = unsafe {
            VirtualAlloc(
                fixed as *mut c_void,
                bytes,
                MEM_COMMIT_RESERVE,
                PAGE_READWRITE,
            )
        };
        if p.is_null() {
            // SAFETY: as above, anywhere.
            p = unsafe {
                VirtualAlloc(
                    std::ptr::null_mut(),
                    bytes,
                    MEM_COMMIT_RESERVE,
                    PAGE_READWRITE,
                )
            };
        }
        if !p.is_null() {
            me.heaps.push((p as usize, bytes));
        }
        p
    }

    /// The engine's clock is the play's own, not the PC's (R620: two
    /// plays of one demo differed from frame 187 on, the engine choosing
    /// by the wall clock): a microsecond each read, so every wait on it
    /// ends, and 1/30 s each frame drawn, the video's pace. The same demo
    /// is then the same frames every time, whatever the PC's speed.
    unsafe extern "C" fn h_time_us(ctx: *mut c_void) -> u64 {
        // SAFETY: the face's contract.
        let me = unsafe { me(ctx) };
        if let Some(t) = me.taped.as_mut() {
            // R624: the device's own clock, read for read
            match Taping::take(&mut t.times, t.at, &mut t.unasked, &mut t.past) {
                Some(us) => t.now = us,
                // past this frame's reads: its last again (a microsecond
                // on, so a wait on the clock ends); past the tape: the end
                None => {
                    t.over |= t.done();
                    t.now += 1;
                }
            }
            return t.now;
        }
        me.clock_us += 1;
        me.clock_us
    }

    unsafe extern "C" fn h_snd_room(ctx: *mut c_void) -> c_int {
        // SAFETY: the face's contract.
        let me = unsafe { me(ctx) };
        match me
            .taped
            .as_mut()
            .and_then(|t| Taping::take(&mut t.rooms, t.at, &mut t.unasked, &mut t.past))
        {
            // R913: on a tape the room is the clock's (`clocked_played`):
            // half a second queued at most, as the device's ring holds
            Some(Ok(_)) => {
                let (played, written, rate) = clocked(me);
                (rate / 2).saturating_sub(written.saturating_sub(played)) as c_int
            }
            Some(Err(_)) => -1,
            // the player keeps everything: a second's worth is always room
            None => 48_000,
        }
    }

    /// R913 (2026-12-19): on a tape, the sound frames played by the
    /// device's clock (its time since the sound opened, at the rate), the
    /// frames written, the rate. R890 replayed the device's own played
    /// counts and laid the PC's sound out by them, but the PC's engine
    /// asked at other moments and mixed other amounts (rec 204114: 6.80 M
    /// frames written against 4.85 M played, 14,466 asks with no answer
    /// taped): the count belonged to other samples. Clocked, frame `n` of
    /// the PC's sound plays at `n / rate` after the open by construction.
    fn clocked(me: &Player<'_>) -> (u64, u64, u64) {
        let rate = me.snd.map_or(0, |f| u64::from(f.0));
        let written = me
            .snd
            .map_or(0, |f| (me.samples.len() / usize::from(f.1)) as u64);
        let played = me.taped.as_ref().map_or(0, |t| {
            t.snd_open_us
                .map_or(0, |o| t.now.saturating_sub(o) * rate / 1_000_000)
        });
        (played, written, rate)
    }

    unsafe extern "C" fn h_snd_open(
        ctx: *mut c_void,
        rate: u32,
        channels: c_int,
        err: *mut c_int,
    ) -> c_int {
        // SAFETY: the face's contract.
        let me = unsafe { me(ctx) };
        let ch = match channels {
            1 => 1u16,
            2 => 2,
            _ => {
                set(err, EINVAL);
                return -1;
            }
        };
        if !(8000..=48_000).contains(&rate) {
            set(err, EINVAL);
            return -1;
        }
        // one format for the whole play (a reopen at another one would
        // need its own stream: refused, the engine then plays silent)
        if me.snd.is_some_and(|f| f != (rate, ch)) && !me.samples.is_empty() {
            set(err, EINVAL);
            return -1;
        }
        me.snd = Some((rate, ch));
        me.snd_on = true;
        if let Some(t) = me.taped.as_mut() {
            t.snd_open_us.get_or_insert(t.now);
        }
        0
    }

    unsafe extern "C" fn h_snd_write(ctx: *mut c_void, samples: *const i16, count: usize) -> c_int {
        // SAFETY: the face's contract: `count` samples.
        let me = unsafe { me(ctx) };
        let Some((_, ch)) = me.snd.filter(|_| me.snd_on) else {
            return -1;
        };
        // a frame's worth at a time is all the engine hands over; an
        // hour's sound at most (ADR-0039 rule 10: the player's bound)
        let ch = usize::from(ch);
        let mut count = count / ch * ch;
        // R624: only what the device's mixer took (the engine hands the
        // rest over again later, as it did there)
        match me
            .taped
            .as_mut()
            .and_then(|t| Taping::take(&mut t.writes, t.at, &mut t.unasked, &mut t.past))
        {
            Some(Ok(_)) => {
                // R913: everything the engine hands over, at the clock:
                // where it fell behind (a slow frame, a load), the silence
                // the device's speaker played, so frame n stays at n / rate
                let (played, written, _) = clocked(me);
                if played > written {
                    if let Some(t) = me.taped.as_mut() {
                        t.short += played - written;
                        t.shorts += 1;
                    }
                    let gap = ((played - written) as usize * ch).min(1 << 22);
                    me.samples.resize(me.samples.len() + gap, 0);
                }
                let room = clocked(me);
                let room = (room.2 / 2).saturating_sub(room.1.saturating_sub(room.0));
                count = count.min(room as usize * ch);
            }
            Some(Err(_)) => return -1,
            None => {}
        }
        if samples.is_null() || count > 1 << 20 || me.samples.len() > 48_000 * 2 * 3600 {
            return -1;
        }
        // SAFETY: as above.
        me.samples
            .extend_from_slice(unsafe { std::slice::from_raw_parts(samples, count) });
        (count / ch) as c_int
    }

    unsafe extern "C" fn h_snd_played(ctx: *mut c_void) -> i64 {
        // SAFETY: the face's contract.
        let me = unsafe { me(ctx) };
        match me
            .taped
            .as_mut()
            .and_then(|t| Taping::take(&mut t.played, t.at, &mut t.unasked, &mut t.past))
        {
            Some(Ok(v)) => {
                if let Some(t) = me.taped.as_mut() {
                    t.heard.push((t.now, v));
                }
                let (played, written, _) = clocked(me);
                return played.min(written) as i64;
            }
            Some(Err(_)) => return -1,
            None => {}
        }
        let rate = me.snd.map_or(0, |f| u64::from(f.0));
        // never past what was written (a device plays only what it has)
        let written = me
            .snd
            .map_or(0, |f| (me.samples.len() / usize::from(f.1)) as u64);
        (me.snd_shots * rate / 30).min(written) as i64
    }

    unsafe extern "C" fn h_snd_close(ctx: *mut c_void) -> c_int {
        // SAFETY: the face's contract.
        unsafe { me(ctx) }.snd_on = false;
        0
    }

    unsafe extern "C" fn h_input_open(_ctx: *mut c_void, _turn: c_int) -> c_int {
        0
    }

    unsafe extern "C" fn h_input_poll(ctx: *mut c_void, ev: *mut Event) -> c_int {
        // SAFETY: the face's contract: one writable event.
        let me = unsafe { me(ctx) };
        if let Some(t) = me.taped.as_mut() {
            t.over |= t.done();
            let next = if t.over {
                None
            } else {
                match Taping::take(&mut t.polls, t.at, &mut t.unasked, &mut t.past) {
                    // past this frame's polls: nothing more this frame
                    None => return 0,
                    some => some,
                }
            };
            let e = match next {
                Some(Ok(None)) => return 0,
                Some(Ok(Some(e))) => e,
                Some(Err(_)) => return -1,
                // the tape's end: the game asked to end, once (as the OS's
                // Power held does), so it closes its files and returns
                None if t.quit_sent => return 0,
                None => {
                    t.over = true;
                    t.quit_sent = true;
                    Event {
                        kind: rp_hal_cabi::event::SYS,
                        code: rp_hal_cabi::event::SYS_QUIT,
                        down: 0,
                        pad: 0,
                        x: 0,
                        y: 0,
                        time_us: t.now,
                    }
                }
            };
            // SAFETY: the face's contract: one writable event.
            unsafe { *ev = e };
            return 1;
        }
        match me.key {
            Key::None => 0,
            Key::Drain => {
                me.key = Key::Press;
                0
            }
            Key::Press if me.ended => 0,
            Key::Press => {
                me.key = Key::None;
                // SAFETY: as above.
                unsafe {
                    *ev = Event {
                        kind: rp_hal_cabi::event::KEY,
                        code: 5,
                        down: 1,
                        pad: 0,
                        x: 0,
                        y: 0,
                        time_us: me.t0.elapsed().as_micros() as u64,
                    };
                }
                1
            }
        }
    }

    unsafe extern "C" fn h_gfx_open(ctx: *mut c_void, g: *mut Gfx) -> c_int {
        // SAFETY: the face's contract: one writable `struct rp_gfx`.
        let me = unsafe { me(ctx) };
        if me.workers.is_empty() {
            let (jtx, jrx) = std::sync::mpsc::sync_channel::<Job>(2 * me.model_dlls.len());
            let (dtx, drx) = std::sync::mpsc::channel::<Done>();
            let jrx = std::sync::Arc::new(Mutex::new(jrx));
            for dll in &me.model_dlls {
                let (dll, jrx, dtx) = (dll.clone(), jrx.clone(), dtx.clone());
                me.workers
                    .push(std::thread::spawn(move || worker(dll, jrx, dtx)));
            }
            me.jobs = Some(jtx);
            me.done = Some(drx);
        }
        let gfx = Gfx {
            width: super::W as u16,
            height: super::H as u16,
            tex_at: TEX_AT,
            tex_bytes: TEX_BYTES,
            tex: me.tex.as_mut_ptr().cast(),
            screen: me.screen.as_ptr().cast(),
            flags: 0,
        };
        // SAFETY: as above.
        unsafe { *g = gfx };
        me.gfx = Some(gfx);
        0
    }

    unsafe extern "C" fn h_gfx_frame(
        ctx: *mut c_void,
        parts: *const Part,
        n: usize,
        err: *mut c_int,
    ) -> c_int {
        // SAFETY: the face's contract: `n` parts, each `count` words.
        let me = unsafe { me(ctx) };
        if n > 32 || parts.is_null() {
            set(err, EINVAL);
            return -1;
        }
        let Some(g) = me.gfx.as_ref() else {
            set(err, EBADF);
            return -1;
        };
        // SAFETY: as above.
        let list: Vec<Vec<u32>> = unsafe { std::slice::from_raw_parts(parts, n) }
            .iter()
            .filter(|p| p.count > 0 && !p.words.is_null())
            // SAFETY: as above.
            .map(|p| unsafe { std::slice::from_raw_parts(p.words, p.count) }.to_vec())
            .collect();
        if list.iter().any(|w| rp_port::gfx::check(w, g).is_err()) {
            me.refused += 1;
            set(err, EINVAL);
            return -1;
        }
        if std::env::var_os("LEGACYSYNC_STREAMSTAT").is_some() {
            stream_stat(&list, &me.tex);
        }
        let job = Job {
            seq: me.seq,
            parts: list,
            tex: std::sync::Arc::new(me.tex.clone()),
            // SAFETY: the face's own int, alive while its DLL is loaded.
            look: if me.look.is_null() {
                rp_port::gfx::PICTURE_MID
            } else {
                // SAFETY: the face's own int, alive while its DLL is loaded.
                unsafe { std::ptr::read_volatile(me.look) }.clamp(0, 8) as u8
            },
        };
        if let Some(t) = me.taped.as_mut() {
            // R624: every frame is the device's, at its time on the tape
            t.frame_us.insert(me.seq, t.now);
            me.shots.push_back((me.seq, (me.seq + 1) as u32));
            t.at += 1;
        }
        me.seq += 1;
        me.clock_us += std::env::var("LEGACYSYNC_FRAME_US")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(33_333);
        if me.jobs.as_ref().is_none_or(|j| j.send(job).is_err()) {
            set(err, EIO);
            return -1;
        }
        me.hand_on(false);
        0
    }

    /// `LEGACYSYNC_STREAMSTAT` (2026-12-08: one recorder for every game and
    /// app): what recording this game at the 2700G driver would write, a
    /// frame's job words and its texture pages (4 KiB) never seen before by
    /// their hash, raw and LZ4'd 64 KiB at a time; printed every 300 frames.
    fn stream_stat(parts: &[Vec<u32>], tex: &[u8]) {
        use std::collections::HashSet;
        use std::hash::{BuildHasher, BuildHasherDefault, DefaultHasher};
        struct St {
            seen: HashSet<u64>,
            n: u64,
            raw: [u64; 2],
            lz: [u64; 3],
            last: Vec<u8>,
        }
        static ST: std::sync::Mutex<Option<St>> = std::sync::Mutex::new(None);
        let lz = |b: &[u8]| -> u64 {
            let mut out = vec![0u8; rp_lz4::max_compressed(64 * 1024)];
            b.chunks(64 * 1024)
                .map(|c| rp_lz4::compress(c, &mut out).unwrap_or(c.len()) as u64)
                .sum()
        };
        let words: Vec<u8> = parts
            .iter()
            .flatten()
            .flat_map(|w| w.to_le_bytes())
            .collect();
        let mut g = ST.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let st = g.get_or_insert_with(|| St {
            seen: HashSet::new(),
            n: 0,
            raw: [0; 2],
            lz: [0; 3],
            last: Vec::new(),
        });
        let mut fresh = Vec::new();
        for page in tex.chunks(4096) {
            if st
                .seen
                .insert(BuildHasherDefault::<DefaultHasher>::default().hash_one(page))
            {
                fresh.extend_from_slice(page);
            }
        }
        st.n += 1;
        st.raw[0] += words.len() as u64;
        st.lz[0] += lz(&words);
        st.raw[1] += fresh.len() as u64;
        st.lz[1] += lz(&fresh);
        // the words against the last frame's (a byte that didn't change is 0)
        let delta: Vec<u8> = words
            .iter()
            .enumerate()
            .map(|(i, b)| b ^ st.last.get(i).copied().unwrap_or(0))
            .collect();
        st.lz[2] += lz(&delta);
        st.last = words;
        if st.n.is_multiple_of(300) {
            eprintln!(
                "legacysync: stream: {} frames: jobs {} KB ({} KB LZ4, {} KB LZ4 against the last frame), new texture pages {} KB ({} KB LZ4)",
                st.n,
                st.raw[0] / 1024,
                st.lz[0] / 1024,
                st.lz[2] / 1024,
                st.raw[1] / 1024,
                st.lz[1] / 1024
            );
        }
    }

    unsafe extern "C" fn h_gfx_wait(_ctx: *mut c_void) -> c_int {
        0
    }

    unsafe extern "C" fn h_gfx_close(ctx: *mut c_void) -> c_int {
        // SAFETY: the face's contract.
        unsafe { me(ctx) }.gfx = None;
        0
    }

    fn wide(p: &std::path::Path) -> Vec<u16> {
        use std::os::windows::ffi::OsStrExt;
        p.as_os_str().encode_wide().chain(Some(0)).collect()
    }

    /// The table, for a DLL loaded here.
    fn host(me: *mut c_void) -> Host {
        Host {
            version: VERSION,
            size: std::mem::size_of::<Host>() as u32,
            ctx: me,
            write: h_write,
            read: h_read,
            open: h_open,
            close: h_close,
            seek: h_seek,
            stat: h_stat,
            remove: h_remove,
            mkdir: h_mkdir,
            rename: h_rename,
            dir_open: h_dir_open,
            dir_next: h_dir_next,
            dir_close: h_dir_close,
            heap: h_heap,
            time_us: h_time_us,
            input_open: h_input_open,
            input_poll: h_input_poll,
            gfx_open: h_gfx_open,
            gfx_frame: h_gfx_frame,
            gfx_wait: h_gfx_wait,
            gfx_close: h_gfx_close,
            module_load: h_module_load,
            module_free: h_module_free,
            module_find: h_module_find,
            module_name: h_module_name,
            module_error: h_module_error,
            snd_open: h_snd_open,
            snd_write: h_snd_write,
            snd_played: h_snd_played,
            snd_close: h_snd_close,
            snd_room: h_snd_room,
        }
    }

    /// The table every DLL of the play holds: one, alive for the play.
    static HOST: Mutex<usize> = Mutex::new(0);

    unsafe extern "C" fn h_module_load(ctx: *mut c_void, name: *const c_char) -> *mut c_void {
        // SAFETY: the face's contract.
        let (me, name) = unsafe { (me(ctx), text(name)) };
        let Some(name) = name else {
            return std::ptr::null_mut();
        };
        let base = name.trim_end_matches(".rpm");
        let file = me.play.dlls.join(format!("{base}.dll"));
        // SAFETY: a DLL of this play's own build, loaded by its full path.
        let h = unsafe { LoadLibraryW(wide(&file).as_ptr()) };
        if h.is_null() {
            me.error = CString::new(format!("{}: not loaded", file.display())).unwrap_or_default();
            return std::ptr::null_mut();
        }
        // SAFETY: as above; the attach takes the play's table.
        let attach = unsafe { GetProcAddress(h, c"rp_pc_attach".as_ptr()) };
        let table = *HOST
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let ok = !attach.is_null() && {
            // SAFETY: `rp_pc_attach`'s own signature (face_pc.c).
            let f: unsafe extern "C" fn(*const Host) -> c_int =
                unsafe { std::mem::transmute(attach) };
            // SAFETY: the table outlives every module of the play.
            unsafe { f(table as *const Host) == 0 }
        };
        if !ok {
            // SAFETY: loaded above.
            unsafe { FreeLibrary(h) };
            me.error = CString::new(format!("{}: not one of the port's DLLs", file.display()))
                .unwrap_or_default();
            return std::ptr::null_mut();
        }
        me.modules.push((h as usize, base.to_string()));
        h
    }

    unsafe extern "C" fn h_module_free(_ctx: *mut c_void, _module: *mut c_void) -> c_int {
        // kept until the play ends (a module's memory is its own for good,
        // as on the X51v)
        0
    }

    unsafe extern "C" fn h_module_find(
        _ctx: *mut c_void,
        module: *mut c_void,
        name: *const c_char,
    ) -> *mut c_void {
        if module.is_null() || name.is_null() {
            return std::ptr::null_mut();
        }
        // SAFETY: a module this play loaded; a NUL-ended name.
        unsafe { GetProcAddress(module, name) }
    }

    unsafe extern "C" fn h_module_name(
        ctx: *mut c_void,
        module: *mut c_void,
        f: *const c_void,
    ) -> *const c_char {
        // a function's name: what a saved game stores a think or use
        // function as (every level change saves the level left), found
        // again by `h_module_find`'s GetProcAddress. A stub that named
        // nothing wrote saves whose fields after an unnamed function were
        // read out of step (the campaign's c1a1c revisit: its monster
        // makers restored without the monster they make).
        // SAFETY: the face's contract.
        let me = unsafe { me(ctx) };
        let base = module as usize;
        if module.is_null() || !me.modules.iter().any(|m| m.0 == base) {
            return std::ptr::null();
        }
        let names = me.names.entry(base).or_insert_with(|| {
            // SAFETY: a DLL this play loaded and holds until it ends.
            unsafe { exports(base) }
        });
        names
            .get(&(f as usize))
            .map_or(std::ptr::null(), |n| n.as_ptr())
    }

    /// A loaded DLL's exported functions by address, from its PE export
    /// directory in memory (forwarders, which name another DLL's
    /// function, left out).
    ///
    /// # Safety
    /// `base` is a module loaded by `LoadLibraryW` and still loaded.
    unsafe fn exports(base: usize) -> HashMap<usize, CString> {
        let mut out = HashMap::new();
        // SAFETY: the image's headers and export directory, as the loader
        // mapped them; every RVA read is the image's own.
        unsafe {
            let at = |rva: usize| (base + rva) as *const u8;
            let u16_at = |rva: usize| at(rva).cast::<u16>().read_unaligned();
            let u32_at = |rva: usize| at(rva).cast::<u32>().read_unaligned() as usize;
            let nt = u32_at(0x3C);
            let opt = nt + 24;
            let dirs = opt + if u16_at(opt) == 0x20B { 112 } else { 96 };
            let (dir, dir_len) = (u32_at(dirs), u32_at(dirs + 4));
            if dir == 0 {
                return out;
            }
            let (count, funcs, names, ords) = (
                u32_at(dir + 24),
                u32_at(dir + 28),
                u32_at(dir + 32),
                u32_at(dir + 36),
            );
            for i in 0..count {
                let ord = usize::from(u16_at(ords + 2 * i));
                let rva = u32_at(funcs + 4 * ord);
                if rva == 0 || (dir..dir + dir_len).contains(&rva) {
                    continue;
                }
                let name = CStr::from_ptr(at(u32_at(names + 4 * i)).cast::<c_char>());
                out.insert(base + rva, name.to_owned());
            }
        }
        out
    }

    unsafe extern "C" fn h_module_error(ctx: *mut c_void) -> *const c_char {
        // SAFETY: the face's contract.
        unsafe { me(ctx) }.error.as_ptr()
    }

    unsafe extern "C" fn model_said(line: *const c_char) {
        // SAFETY: the model's NUL-ended line.
        if let Some(t) = unsafe { text(line) } {
            eprintln!("    2700G model: {}", t.trim_end());
        }
    }

    fn proc(h: *mut c_void, name: &CStr) -> Result<*mut c_void, String> {
        // SAFETY: a loaded DLL, a NUL-ended name.
        let p = unsafe { GetProcAddress(h, name.as_ptr()) };
        if p.is_null() {
            Err(format!(
                "{name:?} isn't in the game's DLLs (built again by `cargo xtask xash-pc`?)"
            ))
        } else {
            Ok(p)
        }
    }

    /// Plays `p`'s demo: `frame(n, rgb)` for each frame drawn (`W` x `H`
    /// RGB, as the screen showed it), `false` to stop.
    ///
    /// # Errors
    /// The DLLs aren't there or aren't this build's, or the engine stopped
    /// before its first frame (its last lines in the message).
    pub fn play(p: &Play, frame: &mut dyn FnMut(u32, &[u8]) -> bool) -> Result<Played, String> {
        let _one = ONE_PLAY
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let load = |name: &str| {
            let f = p.dlls.join(name);
            // SAFETY: the play's own DLL, by its full path.
            let h = unsafe { LoadLibraryW(wide(&f).as_ptr()) };
            if h.is_null() {
                Err(format!("{}: not loaded", f.display()))
            } else {
                Ok(h)
            }
        };
        let trace = std::env::var_os("LEGACYSYNC_TRACE").is_some();
        let say = |what: &str| {
            if trace {
                eprintln!("legacysync game: {what}");
            }
        };
        if trace {
            // SAFETY: a handler of this module's own, for the process.
            unsafe { AddVectoredExceptionHandler(1, windows_fault_note) };
        }
        // The model's copies, one a drawing thread (each its own chip).
        let threads = std::env::var("LEGACYSYNC_THREADS")
            .ok()
            .and_then(|v| v.parse::<usize>().ok())
            .unwrap_or_else(|| {
                std::thread::available_parallelism()
                    .map_or(4, std::num::NonZero::get)
                    .saturating_sub(2)
            })
            .clamp(1, 32);
        let model_dlls =
            crate::leftovers::models(&std::env::temp_dir(), &p.dlls.join("rp-2700g.dll"), threads)?;
        say(&format!(
            "{threads} drawing threads, each its own 2700G model"
        ));
        std::fs::create_dir_all(&p.base.1).map_err(|e| format!("{}: {e}", p.base.1.display()))?;
        let mut me = Player {
            play: p,
            files: HashMap::new(),
            dirs: HashMap::new(),
            next: 3,
            heaps: Vec::new(),
            modules: Vec::new(),
            names: HashMap::new(),
            error: CString::default(),
            t0: std::time::Instant::now(),
            console: Vec::new(),
            tail: Vec::new(),
            kept: Vec::new(),
            gfx: None,
            tex: vec![0; TEX_BYTES as usize],
            screen: vec![0; STRIDE * super::H as usize],
            model_dlls,
            jobs: None,
            done: None,
            workers: Vec::new(),
            seq: 0,
            drawn: HashMap::new(),
            shots: std::collections::VecDeque::new(),
            feed_ns: 0,
            render_ns: 0,
            key: Key::None,
            frames: 0,
            ended: false,
            frame,
            refused: 0,
            look: std::ptr::null(),
            look_seen: None,
            snd: None,
            snd_on: false,
            samples: Vec::new(),
            snd_shots: 0,
            clock_us: 0,
            taped: match p.tape.as_deref() {
                Some(t) => Some(Taping::from(t)?),
                None => None,
            },
        };
        let me_ptr: *mut Player<'_> = &raw mut me;
        let table = host(me_ptr.cast());
        *HOST
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = (&raw const table) as usize;
        say("loading the engine");
        let engine = load("engine.dll")?;
        // SAFETY: `me` outlives the run; the face's export (face_pc.c).
        unsafe {
            (*me_ptr).look =
                proc(engine, c"rp_pc_look").map_or(std::ptr::null(), |a| a.cast_const().cast())
        };
        say("the engine loaded");
        let run = proc(engine, c"rp_pc_run")?;
        // SAFETY: `rp_pc_run`'s own signature (face_pc.c).
        let run: unsafe extern "C" fn(*const Host, c_int, *mut *mut c_char) -> c_int =
            unsafe { std::mem::transmute(run) };
        let mut argv: Vec<CString> = std::iter::once("engine".to_string())
            .chain(p.args.split_whitespace().map(str::to_string))
            .filter_map(|a| CString::new(a).ok())
            .collect();
        let mut ptrs: Vec<*mut c_char> = argv.iter_mut().map(|a| a.as_ptr().cast_mut()).collect();
        ptrs.push(std::ptr::null_mut());
        // SAFETY: the table outlives the run (dropped after it); argv's
        // strings too. The engine runs on this thread to its end.
        let sampling = trace.then(|| {
            SAMPLER_STOP.store(false, Ordering::Relaxed);
            // SAFETY: no arguments.
            let id = unsafe { GetCurrentThreadId() };
            std::thread::spawn(move || sampler(id, &SHOTS, &SAMPLER_STOP))
        });
        say("running the engine");
        // SAFETY: the table outlives the run (dropped after it); argv's
        // strings too. The engine runs on this thread to its end.
        let code = unsafe {
            run(
                &raw const table,
                (ptrs.len() - 1) as c_int,
                ptrs.as_mut_ptr(),
            )
        };
        SAMPLER_STOP.store(true, Ordering::Relaxed);
        if let Some(t) = sampling {
            let _ = t.join();
        }
        // SAFETY: `me` is alive; the engine, its only other user, is done.
        let me = &mut *unsafe { &mut *me_ptr };
        me.finish_drawing();
        let mut played = Played {
            frames: me.frames,
            tail: std::mem::take(&mut me.tail),
            kept: std::mem::take(&mut me.kept),
            sound: me.snd.map(|(rate, channels)| super::Sound {
                rate,
                channels,
                samples: std::mem::take(&mut me.samples),
            }),
            left: None,
        };
        if let Some(t) = me.taped.as_ref() {
            // the sound from its open on the device's clock, the video's
            // from the tape's first time
            if let (Some(s), Some(at)) = (played.sound.as_mut(), t.snd_open_us) {
                let written = (s.samples.len() / usize::from(s.channels.max(1))) as u64;
                let last = t.heard.last().map_or(0, |h| h.1);
                eprintln!(
                    "legacysync: the game's sound on the device's clock (R913): {written} sample frames, the device's speaker played {last}; {} silences where the engine fell behind ({} ms)",
                    t.shorts,
                    t.short * 1000 / u64::from(s.rate.max(1))
                );
                let lead = (at.saturating_sub(t.first) * u64::from(s.rate) / 1_000_000) as usize
                    * usize::from(s.channels);
                s.samples.splice(0..0, std::iter::repeat_n(0i16, lead));
            }
            let frames_taped = t.frames_taped;
            if t.at < frames_taped || std::env::var_os("LEGACYSYNC_TRACE").is_some() {
                played.left = Some(format!(
                    "{} of the tape's {frames_taped} frames played; {} answers not asked for, {} asks past a frame's answers",
                    t.at, t.unasked, t.past
                ));
            }
        }
        let refused = me.refused;
        for (h, _) in me.modules.drain(..).rev() {
            // SAFETY: loaded by this play, its code no longer running.
            unsafe { FreeLibrary(h as *mut c_void) };
        }
        // SAFETY: as above.
        unsafe {
            FreeLibrary(engine);
        }
        for (at, _) in me.heaps.drain(..) {
            // SAFETY: allocated by this play for DLLs now gone.
            unsafe { VirtualFree(at as *mut c_void, 0, MEM_RELEASE) };
        }
        *HOST
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = 0;
        // a play kept for its lines (R737's bot) hands no frame over: its
        // lines are what it gives
        if played.frames == 0 && played.kept.is_empty() {
            return Err(format!(
                "the game drew no frame (code {code}, {refused} frames refused); its last lines:\n{}",
                played.tail.join("\n")
            ));
        }
        Ok(played)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// R890: a speaker that stalls for a second between two reads: the
    /// sound after it starts a second later, not straight after the
    /// sound before (each stall pulled every later sound early); one
    /// that keeps up is joined end to end, nothing put in.
    #[test]
    fn a_game_s_sound_is_laid_out_by_the_speaker_s_played_count() {
        let rate = 1000;
        let s = super::Sound {
            rate,
            channels: 1,
            samples: (1..=300).collect(),
        };
        // 100 played by 0.1 s, the speaker stalled, the next 100 played
        // by 1.2 s, the last 100 by 1.3 s
        let heard = [(100_000, 100), (1_200_000, 200), (1_300_000, 300)];
        let (out, dry, stalls) = super::lay_out(&s, 0, &heard);
        assert_eq!((dry, stalls), (1000, 1));
        assert_eq!(out[99], 100, "the first stretch where it was");
        assert!(out[100..1100].iter().all(|&x| x == 0), "the stall silent");
        assert_eq!(out[1100], 101, "the second stretch a second on");
        assert_eq!(out.len(), 1300);
        // kept up: the same samples, nothing put in
        let even = [(100_000, 100), (200_000, 200), (300_000, 300)];
        let (out, dry, _) = super::lay_out(&s, 0, &even);
        assert_eq!((out, dry), (s.samples.clone(), 0));
    }

    #[test]
    fn a_port_path_maps_by_its_longest_mount_and_never_climbs_out() {
        let m = vec![
            ("/Ports".to_string(), PathBuf::from("P")),
            ("/rp-xash".to_string(), PathBuf::from("X")),
            ("/rp-xash/game".to_string(), PathBuf::from("G")),
        ];
        assert_eq!(
            map_path(&m, "/Ports/valve/a.wad"),
            Some(PathBuf::from("P/valve/a.wad"))
        );
        assert_eq!(
            map_path(&m, "/rp-xash/tex-pvrtc.bin"),
            Some(PathBuf::from("X/tex-pvrtc.bin"))
        );
        assert_eq!(
            map_path(&m, "/rp-xash/game/valve/x.dem"),
            Some(PathBuf::from("G/valve/x.dem"))
        );
        assert_eq!(
            map_path(&m, "/rp-xash/gamex"),
            None.or(Some(PathBuf::from("X/gamex")))
        );
        assert_eq!(map_path(&m, "/Ports/../secret"), None);
        assert_eq!(map_path(&m, "/elsewhere"), None);
        assert_eq!(map_path(&m, "/Ports"), Some(PathBuf::from("P")));
    }

    #[test]
    fn the_engines_shot_lines_are_read_and_nothing_else() {
        assert_eq!(shot_of("rp-demoshot: 12\n"), Some(Shot::Frame(12)));
        assert_eq!(shot_of("rp-demoshot: end 1900"), Some(Shot::End));
        assert_eq!(
            shot_of("rp-demoshot: playing x at 0.0333333 s a frame"),
            None
        );
        assert_eq!(shot_of("rp-demoshot: on to x-1"), None);
        assert_eq!(shot_of("demo 12"), None);
        assert_eq!(
            shot_of("\u{1b}[0mrp-demoshot: 1155"),
            Some(Shot::Frame(1155))
        );
        assert_eq!(
            shot_of("\u{1b}[1;32mrp-demoshot: end 9\u{1b}[0m"),
            Some(Shot::End)
        );
    }

    #[test]
    fn the_screen_widens_as_the_screendump_does_and_packs_back_exactly() {
        let px = [0xFFFFu16, 0xF800, 0x07E0, 0x001F, 0x0000];
        let mut v = vec![0u8; (W * H * 2) as usize];
        for (k, p) in px.iter().enumerate() {
            v[2 * k..2 * k + 2].copy_from_slice(&p.to_le_bytes());
        }
        let rgb = screen_rgb(&v);
        assert_eq!(
            &rgb[..15],
            &[255, 255, 255, 255, 0, 0, 0, 255, 0, 0, 0, 255, 0, 0, 0]
        );
        assert_eq!(unpack_frame(&pack_frame(&rgb)).unwrap(), rgb);
        assert_eq!(rgb.len(), (W * H * 3) as usize);
    }

    /// The picture path's straight step leaves the shifted screen as it
    /// is below the middle; the default (M75) lifts a mid grey as the
    /// scan-out does.
    #[test]
    fn the_screen_goes_through_the_picture_path_as_the_scan_out_does() {
        let mut v = vec![0u8; (W * H * 2) as usize];
        v[..2].copy_from_slice(&0x8410u16.to_le_bytes());
        // 0x8410: red 16 of 31 -> 128 (the scan-out's shift)
        assert_eq!(screen_rgb_look(&v, 0)[..3], [128, 128, 128]);
        // M75 at 128: its point 8, 150
        assert_eq!(screen_rgb_look(&v, 4)[0], 150);
    }
}
