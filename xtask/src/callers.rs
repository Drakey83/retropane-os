//! Which of an image's functions call a given kind of routine, read from the
//! relocations the linker leaves (`--emit-relocs`). It lets the no-float
//! check name the functions that may use floats instead of a whole image.

const SHT_SYMTAB: u32 = 2;
const SHT_REL: u32 = 9;
const STT_FUNC: u8 = 2;

fn word(d: &[u8], at: usize) -> Result<u32, String> {
    d.get(at..)
        .and_then(|d| d.first_chunk())
        .map(|b| u32::from_le_bytes(*b))
        .ok_or_else(|| format!("ELF truncated at {at:#x}"))
}

fn half(d: &[u8], at: usize) -> Result<usize, String> {
    d.get(at..)
        .and_then(|d| d.first_chunk())
        .map(|b| usize::from(u16::from_le_bytes(*b)))
        .ok_or_else(|| format!("ELF truncated at {at:#x}"))
}

/// The functions of `elf` that refer to a symbol `wanted` says yes to, each
/// once, in the order of their addresses. A reference from outside every
/// function (a table of data) is given as its address. An ELF with no
/// relocations is an error: it can't tell, and must not look clean.
pub fn callers(elf: &[u8], wanted: impl Fn(&str) -> bool) -> Result<Vec<String>, String> {
    let (at, each, count) = (
        word(elf, 0x20)? as usize,
        half(elf, 0x2E)?,
        half(elf, 0x30)?,
    );
    // kind, offset, size, link
    let mut sections = Vec::with_capacity(count);
    for i in 0..count {
        let s = at + i * each;
        sections.push((
            word(elf, s + 4)?,
            word(elf, s + 16)? as usize,
            word(elf, s + 20)? as usize,
            word(elf, s + 24)? as usize,
        ));
    }
    let &(_, table, size, link) = sections
        .iter()
        .find(|s| s.0 == SHT_SYMTAB)
        .ok_or("no symbol table")?;
    let &(_, names, names_size, _) = sections.get(link).ok_or("the symbols' names missing")?;
    let names = elf
        .get(names..names + names_size)
        .ok_or("symbol names outside the file")?;
    let mut functions = Vec::new();
    let mut hit = Vec::with_capacity(size / 16);
    for sym in (table..table + size).step_by(16) {
        let name = names.get(word(elf, sym)? as usize..).unwrap_or(&[]);
        let end = name.iter().position(|&b| b == 0).unwrap_or(name.len());
        let name = String::from_utf8_lossy(&name[..end]).into_owned();
        hit.push(wanted(&name));
        let (start, long) = (word(elf, sym + 4)? & !1, word(elf, sym + 8)?);
        if elf.get(sym + 12).is_some_and(|i| i & 15 == STT_FUNC) && long != 0 {
            functions.push((start, start.saturating_add(long), name));
        }
    }
    functions.sort();
    let (mut any, mut from) = (false, Vec::new());
    for &(_, offset, size, _) in sections.iter().filter(|s| s.0 == SHT_REL) {
        for rel in (offset..offset + size).step_by(8) {
            any = true;
            let symbol = (word(elf, rel + 4)? >> 8) as usize;
            if hit.get(symbol) == Some(&true) {
                from.push(word(elf, rel)?);
            }
        }
    }
    if !any {
        return Err("no relocations: which functions call what can't be read".into());
    }
    from.sort_unstable();
    let mut out: Vec<String> = Vec::new();
    for at in from {
        let i = functions.partition_point(|f| f.0 <= at);
        let name = match i.checked_sub(1).and_then(|i| functions.get(i)) {
            Some((_, end, name)) if at < *end => name.clone(),
            _ => format!("the data at {at:#x}"),
        };
        if !out.contains(&name) {
            out.push(name);
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Two functions, `clean` at 0x100 and `sums` at 0x200 (32 bytes each),
    /// and the helper; each address of `from` refers to the helper.
    fn elf(from: &[u32]) -> Vec<u8> {
        let names = b"\0clean\0sums\0__aeabi_fadd\0";
        let mut symbols = vec![0u8; 16];
        for (name, at, long) in [(1u32, 0x100u32, 32u32), (7, 0x200, 32), (12, 0x300, 8)] {
            symbols.extend([name, at, long].iter().flat_map(|w| w.to_le_bytes()));
            symbols.extend([STT_FUNC, 0, 1, 0]);
        }
        let mut rel = Vec::new();
        for at in from {
            rel.extend(at.to_le_bytes());
            rel.extend((3u32 << 8 | 2).to_le_bytes());
        }
        let mut e = vec![0u8; 0x34];
        let mut headers = Vec::new();
        for (kind, body, link) in [
            (SHT_SYMTAB, &symbols[..], 1u32),
            (3, names, 0),
            (SHT_REL, &rel, 0),
        ] {
            let words = [
                0,
                kind,
                0,
                0,
                e.len() as u32,
                body.len() as u32,
                link,
                0,
                0,
                0,
            ];
            headers.extend(words.iter().flat_map(|w| w.to_le_bytes()));
            e.extend(body);
        }
        let at = e.len() as u32;
        e[0x20..0x24].copy_from_slice(&at.to_le_bytes());
        e[0x2E..0x30].copy_from_slice(&40u16.to_le_bytes());
        e[0x30..0x32].copy_from_slice(&3u16.to_le_bytes());
        e.extend(headers);
        e
    }

    #[test]
    fn a_call_is_laid_to_the_function_it_is_in() {
        let of = |from: &[u32]| callers(&elf(from), |n| n == "__aeabi_fadd").unwrap();
        assert_eq!(of(&[0x204, 0x210]), ["sums"]);
        assert_eq!(of(&[0x21C, 0x100]), ["clean", "sums"]);
        assert_eq!(of(&[0x220]), ["the data at 0x220"]);
        assert!(callers(&elf(&[0x204]), |_| false).unwrap().is_empty());
    }

    #[test]
    fn an_image_without_relocations_does_not_look_clean() {
        assert!(callers(&elf(&[]), |_| true).is_err());
    }
}
