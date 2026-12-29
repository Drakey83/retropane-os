//! Every hardware driver in the X51v's ROM has its record: part of `cargo
//! xtask drivers` (CI). `tools/remind/drivers.py` checks what a record says;
//! this checks that no program of Dell's is left out of all of them (R740).

use std::path::Path;

/// The A08 ROM's hardware programs: those its registry loads as drivers,
/// those whose code holds a hardware address (a scan of all 510, 2026-12-25)
/// and the panels that act on them. Names only (docs/CLEANROOM.md).
const PROGRAMS: &[&str] = &[
    "AximSDK.dll",
    "BTControl.dll",
    "BTHCI.dll",
    "BTuartDMA.dll",
    "Backlight.dll",
    "Backlight.exe",
    "HTCDispSrvc.dll",
    "Mirror.exe",
    "MirrorMode.exe",
    "OemNotify.dll",
    "PowerExe.exe",
    "PowerStateManager.dll",
    "RunCpy.exe",
    "RunReg.exe",
    "SerialUSBFn.dll",
    "TiWlnapiCE.dll",
    "TrueFFS.dll",
    "WirelessButton.exe",
    "WirelessIcon.exe",
    "WirelessOnOff.exe",
    "atadisk.dll",
    "audevman.dll",
    "aximFsdspy.dll",
    "battdrvr.dll",
    "bthcsr.dll",
    "bthsdio.dll",
    "bthuart.dll",
    "d3d_2700g.dll",
    "ddi.dll",
    "ddi_2700g.dll",
    "gx.dll",
    "gxdma.dll",
    "hidparse.dll",
    "idledetect.exe",
    "ircomm.dll",
    "irsir.dll",
    "kbdhid.dll",
    "keybddr.dll",
    "libGLES_CL.dll",
    "mmtimer.dll",
    "ne2000.dll",
    "nk.exe",
    "nleddrvr.dll",
    "pcc_serv.dll",
    "pcc_socket.dll",
    "pcmcia.dll",
    "peripheral.dll",
    "pm.dll",
    "pvrvadd.dll",
    "pxa27x_sdhc.dll",
    "pxa27x_serial.dll",
    "rndisfn.dll",
    "sdbus.dll",
    "sdmemory.dll",
    "serial.dll",
    "serial32.dll",
    "tiacxwln.dll",
    "touch.dll",
    "uptime.dll",
    "usbfndrv.dll",
    "wavedev.dll",
    "waveapi.dll",
    "wifioff.exe",
    "wmv9decoder2700G.dll",
];

/// The programs no record's `dell` list names.
fn left_out(records: &str) -> Vec<&'static str> {
    PROGRAMS
        .iter()
        .filter(|p| !records.contains(&format!("\"{p}\"")))
        .copied()
        .collect()
}

/// The `dell` list of one record's text, whichever way it is wrapped.
fn dell(text: &str) -> &str {
    text.split_once("\ndell = [")
        .and_then(|(_, rest)| rest.split_once(']'))
        .map_or("", |(list, _)| list)
}

pub fn run(root: &Path) -> Result<(), String> {
    let folder = root.join("docs/drivers");
    let mut all = String::new();
    for entry in std::fs::read_dir(&folder).map_err(|e| format!("docs/drivers: {e}"))? {
        let path = entry.map_err(|e| format!("docs/drivers: {e}"))?.path();
        if path.extension().is_some_and(|x| x == "toml") {
            let text =
                std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
            all.push_str(dell(&text));
            all.push('\n');
        }
    }
    let gone = left_out(&all);
    if gone.is_empty() {
        println!(
            "drivers: all {} of Dell's programs have a record",
            PROGRAMS.len()
        );
        Ok(())
    } else {
        Err(format!(
            "docs/drivers: no record's `dell` list names {}",
            gone.join(", ")
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_program_named_only_outside_the_dell_lists_is_left_out() {
        let whole: String = PROGRAMS.iter().map(|p| format!("\"{p}\", ")).collect();
        let record = format!("title = \"All\"\ndell = [{whole}]\ncode = []\n");
        assert!(left_out(dell(&record)).is_empty());
        let less = record.replace("\"nk.exe\", ", "") + "source = \"nk.exe\"\n";
        assert_eq!(left_out(dell(&less)), ["nk.exe"]);
        assert_eq!(left_out(dell("no list")).len(), PROGRAMS.len());
    }
}
