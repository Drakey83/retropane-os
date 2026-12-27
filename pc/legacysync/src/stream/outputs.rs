//! The PC's sound outputs, read from where Windows lists them, for an
//! output nobody hears (R861): Soloist plays there when Spotify plays on
//! the X51v alone, and Windows' process capture still takes every sound.
//!
//! Iterate, don't imitate (rule 0): a casting app either plays aloud on the
//! PC or installs its own virtual sound driver (a signed kernel driver,
//! an install and a reboot). Ours uses an output the PC already has that
//! no speaker is behind (Steam's streaming speakers, a virtual cable), found
//! by itself, and says plainly when there is none.
#![allow(unsafe_code)]

use std::ffi::c_void;

type Key = *mut c_void;

#[link(name = "advapi32")]
unsafe extern "system" {
    fn RegOpenKeyExW(key: Key, at: *const u16, opts: u32, rights: u32, out: *mut Key) -> i32;
    fn RegEnumKeyExW(
        key: Key,
        i: u32,
        name: *mut u16,
        n: *mut u32,
        reserved: *mut u32,
        class: *mut u16,
        cn: *mut u32,
        time: *mut c_void,
    ) -> i32;
    fn RegGetValueW(
        key: Key,
        at: *const u16,
        name: *const u16,
        kinds: u32,
        kind: *mut u32,
        out: *mut c_void,
        n: *mut u32,
    ) -> i32;
    fn RegCloseKey(key: Key) -> i32;
}

/// Where Windows lists the outputs (one key per output, its GUID).
const RENDER: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\MMDevices\Audio\Render";
/// An output's own name ("Steam Streaming Speakers"), and its kind's
/// ("Speakers").
const NAME: &str = "{b3f8fa53-0004-438e-9003-51a46e139bfc},6";
const KIND: &str = "{a45c254e-df1c-4efd-8020-67d146a850e0},2";

/// Outputs with no speaker behind them, by their names: Steam's, VB-Audio's
/// cable, Voicemeeter's and any named virtual.
const UNHEARD: [&str; 4] = ["steam streaming", "cable input", "voicemeeter", "virtual"];

/// One output: its id as Soloist's `--audio-device` takes it, and its name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Output {
    /// `{0.0.0.00000000}.{guid}`.
    pub id: String,
    /// What Windows calls it.
    pub name: String,
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

/// The PC's working outputs (unplugged and turned-off ones left out).
#[must_use]
pub fn all() -> Vec<Output> {
    const LOCAL_MACHINE: isize = 0x8000_0002_u32 as i32 as isize;
    const READ: u32 = 0x2_0019;
    const DWORD: u32 = 0x10;
    const SZ: u32 = 0x2;
    let mut found = Vec::new();
    let mut root: Key = std::ptr::null_mut();
    // SAFETY: keys opened for reading and closed once; every buffer's
    // length passed with it.
    unsafe {
        if RegOpenKeyExW(
            LOCAL_MACHINE as Key,
            wide(RENDER).as_ptr(),
            0,
            READ,
            &mut root,
        ) != 0
        {
            return found;
        }
        let text = |at: &str, name: &str| -> Option<String> {
            let mut buf = [0u16; 256];
            let mut n = (buf.len() * 2) as u32;
            let r = RegGetValueW(
                root,
                wide(at).as_ptr(),
                wide(name).as_ptr(),
                SZ,
                std::ptr::null_mut(),
                buf.as_mut_ptr().cast(),
                &mut n,
            );
            let len = (n as usize / 2).saturating_sub(1).min(buf.len());
            (r == 0).then(|| String::from_utf16_lossy(&buf[..len]))
        };
        for i in 0.. {
            let mut buf = [0u16; 64];
            let mut n = buf.len() as u32;
            let r = RegEnumKeyExW(
                root,
                i,
                buf.as_mut_ptr(),
                &mut n,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
            );
            if r != 0 {
                break;
            }
            let guid = String::from_utf16_lossy(&buf[..n as usize]);
            let (mut state, mut sn) = (0u32, 4u32);
            let ok = RegGetValueW(
                root,
                wide(&guid).as_ptr(),
                wide("DeviceState").as_ptr(),
                DWORD,
                std::ptr::null_mut(),
                (&raw mut state).cast(),
                &mut sn,
            ) == 0;
            // DEVICE_STATE_ACTIVE
            if !ok || state != 1 {
                continue;
            }
            let props = format!("{guid}\\Properties");
            let name = match (text(&props, KIND), text(&props, NAME)) {
                (Some(k), Some(n)) => format!("{k} ({n})"),
                (k, n) => n.or(k).unwrap_or_default(),
            };
            found.push(Output {
                id: format!("{{0.0.0.00000000}}.{guid}"),
                name,
            });
        }
        RegCloseKey(root);
    }
    found
}

/// The output nobody hears among `outs`, the first of [`UNHEARD`]'s kinds.
#[must_use]
pub fn unheard(outs: &[Output]) -> Option<&Output> {
    UNHEARD.iter().find_map(|w| {
        outs.iter()
            .find(|o| o.name.to_ascii_lowercase().contains(w))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn o(name: &str) -> Output {
        Output {
            id: format!("{{0.0.0.00000000}}.{{{name}}}"),
            name: name.into(),
        }
    }

    /// Steam's speakers first, a virtual cable next; a headset or a
    /// monitor never.
    #[test]
    fn only_an_output_with_no_speaker_is_taken() {
        let heard = [
            o("Headphones (3- A50 Game)"),
            o("XZ342CK (NVIDIA High Definition Audio)"),
        ];
        assert_eq!(unheard(&heard), None);
        let mut all = heard.to_vec();
        all.push(o("CABLE Input (VB-Audio Virtual Cable)"));
        all.push(o("Speakers (Steam Streaming Speakers)"));
        assert_eq!(
            unheard(&all).map(|o| o.name.as_str()),
            Some("Speakers (Steam Streaming Speakers)")
        );
    }

    /// By hand: this PC's outputs as Windows lists them.
    #[test]
    #[ignore = "reads this PC's outputs"]
    fn list_this_pcs_outputs() {
        for o in all() {
            println!("{} {}", o.id, o.name);
        }
        println!("unheard: {:?}", unheard(&all()));
    }
}
