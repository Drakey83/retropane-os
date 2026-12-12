//! Every assembly routine keeps the stack 8-byte aligned at each call it
//! makes (AAPCS). Kit os-0019: `rp_guard_call` pushed nine words, so every
//! guarded call (every app the OS runs) ran 4 bytes off, and the XScale
//! faulted the first LDRD or STRD on its stack (Calendar's time-zone
//! guess, the Pages program's 64-bit divide); QEMU never checks, so only
//! the X51v showed it. This reads the HAL's and the memory library's
//! assembly and counts the words pushed before each `bl`/`blx`.

/// Words a register list names: `r4-r11, lr` is 9.
fn words(list: &str) -> u32 {
    let reg = |r: &str| -> u32 {
        match r.trim() {
            "sp" => 13,
            "lr" => 14,
            "pc" => 15,
            "ip" => 12,
            "fp" => 11,
            r => r.trim_start_matches('r').parse().expect("a register"),
        }
    };
    list.split(',')
        .map(|part| match part.split_once('-') {
            Some((a, b)) => reg(b) - reg(a) + 1,
            None => 1,
        })
        .sum()
}

/// The register list inside `{...}` (or `{{...}}` in a Rust asm string).
fn list_of(line: &str) -> Option<&str> {
    let a = line.find('{')?;
    let b = line.rfind('}')?;
    Some(line[a..=b].trim_matches(|c| c == '{' || c == '}'))
}

/// (routine, the call, words pushed) at each call made with an odd count.
fn odd_calls(src: &str) -> Vec<(String, String, u32)> {
    let mut out = Vec::new();
    let mut label = String::new();
    let mut pushed: i32 = 0;
    for raw in src.lines() {
        let line = raw.split('@').next().unwrap_or("").trim();
        if let Some(l) = line.strip_suffix(':')
            && !l.contains(' ')
            && !l.starts_with('.')
            && l.parse::<u32>().is_err()
        {
            // a routine's entry: its own count from 0
            label = l.to_string();
            pushed = 0;
            continue;
        }
        let op = line.split_whitespace().next().unwrap_or("");
        let on_sp = line.contains("sp!");
        if op == "push" || ((op == "stmfd" || op == "stmdb") && on_sp) {
            if let Some(l) = list_of(line) {
                pushed += words(l) as i32;
            }
        } else if op == "pop" || ((op == "ldmfd" || op == "ldmia") && on_sp) {
            if let Some(l) = list_of(line) {
                pushed -= words(l) as i32;
            }
        } else if (op == "bl" || op == "blx") && pushed > 0 && pushed % 2 != 0 {
            out.push((label.clone(), line.to_string(), pushed as u32));
        }
    }
    out
}

#[test]
fn the_register_count_is_read_right() {
    assert_eq!(words("r4-r11, lr"), 9);
    assert_eq!(words("r3-r11, lr"), 10);
    assert_eq!(words("r0-r3, r12, lr"), 6);
    let bad = "f:\n    stmfd   sp!, {{r4-r11, lr}}\n    blx     r3\n";
    assert_eq!(odd_calls(bad).len(), 1, "nine words then a call: caught");
    let good = "f:\n    stmfd   sp!, {{r3-r11, lr}}\n    blx     r3\n";
    assert!(odd_calls(good).is_empty());
}

#[test]
fn every_call_from_assembly_keeps_the_stack_8_byte_aligned() {
    let root = concat!(env!("CARGO_MANIFEST_DIR"), "/..");
    let mut bad = Vec::new();
    for dir in ["pxa27x/src", "mem/src"] {
        let d = std::path::Path::new(root).join(dir);
        for e in std::fs::read_dir(&d).expect("the source folder") {
            let p = e.expect("an entry").path();
            if p.extension().is_some_and(|x| x == "rs") {
                let src = std::fs::read_to_string(&p).expect("the file");
                for (label, line, n) in odd_calls(&src) {
                    bad.push(format!(
                        "{}: {label}: `{line}` with {n} words pushed",
                        p.display()
                    ));
                }
            }
        }
    }
    assert!(
        bad.is_empty(),
        "calls on a stack 4 off its 8-byte alignment:\n{}",
        bad.join("\n")
    );
}
