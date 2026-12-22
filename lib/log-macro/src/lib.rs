//! `rp_log!`: a run-log line whose words stay on the PC (os-slim F10).
//!
//! `rp_log!(sink, "the {} words {x:>5}\n", a)` writes what `write!` would
//! write, but the format string's words (and a zero, their end) go to the
//! ELF's `.rplog` section
//! (`boot/link.x`: kept in the ELF, never loaded) and the line on the device
//! is a record: `\x01`, the string's place there in hex, then each value
//! formatted as the string asks (each after a `\x1f`), then `\x02`. The PC
//! (`cargo xtask`'s `rplog`) writes the text back from the build's own ELF
//! before anyone reads the log: the owner, the tools and the emulator tests
//! read the same text as before.
//!
//! Rule 0: Ferrous Systems' `defmt` (2020) writes each value in a binary
//! form of its own and needs its own `Format` trait on every type logged;
//! Windows Mobile and Linux carry every word on the device. Ours keeps the
//! values' own `Display` and `Debug` (every type the logs print already
//! has them, nothing new to write or test) and moves only the words, the
//! part that is the same every time: a line written by `write!` today
//! becomes a record by changing its macro's name, nothing else.
//!
//! No `syn`: the input is split at its top-level commas by hand, and the
//! format string is read as it stands in the source (its `{}`s are never
//! escaped by a backslash; a `\u{..}` is passed over).

#![forbid(unsafe_code)]

use proc_macro::{Delimiter, Group, Punct, Spacing, TokenStream, TokenTree};

/// See the crate's docs. `rp_log!(sink, "literal", args...)`: `write!`.
#[proc_macro]
pub fn rp_log(input: TokenStream) -> TokenStream {
    match expand(input, false) {
        Ok(t) => t,
        Err(e) => format!("::core::compile_error!({e:?})").parse().unwrap(),
    }
}

/// [`rp_log!`] ending its line: `writeln!`.
#[proc_macro]
pub fn rp_logln(input: TokenStream) -> TokenStream {
    match expand(input, true) {
        Ok(t) => t,
        Err(e) => format!("::core::compile_error!({e:?})").parse().unwrap(),
    }
}

/// The input's top-level parts, split at its commas.
fn parts(input: TokenStream) -> Vec<Vec<TokenTree>> {
    let mut out = vec![Vec::new()];
    for t in input {
        if let TokenTree::Punct(p) = &t
            && p.as_char() == ','
        {
            out.push(Vec::new());
            continue;
        }
        out.last_mut().unwrap().push(t);
    }
    if out.last().is_some_and(Vec::is_empty) {
        out.pop();
    }
    out
}

/// A literal's text between its quotes, and whether it is raw (`r"..."`,
/// `r#"..."#`): its escapes are then not escapes.
fn inside(lit: &str) -> Option<(&str, bool)> {
    if let Some(rest) = lit.strip_prefix('r') {
        let hashes = rest.len() - rest.trim_start_matches('#').len();
        let body = rest.get(hashes + 1..rest.len() - hashes - 1)?;
        return Some((body, true));
    }
    Some((lit.strip_prefix('"')?.strip_suffix('"')?, false))
}

/// The format string's placeholders, as they stand (`{x:>5}`), in order,
/// and how many words (pieces between them) it has: the record's string.
fn placeholders(body: &str, raw: bool) -> Result<Vec<&str>, String> {
    let b = body.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'\\' if !raw => {
                // an escape: `\u{..}`'s braces are not a placeholder
                if b.get(i + 1) == Some(&b'u') {
                    i += body[i..].find('}').ok_or("a `\\u{` with no `}`")? + 1;
                } else {
                    i += 2;
                }
            }
            b'{' if b.get(i + 1) == Some(&b'{') => i += 2,
            b'}' if b.get(i + 1) == Some(&b'}') => i += 2,
            b'{' => {
                let end = i + body[i..].find('}').ok_or("a `{` with no `}`")?;
                out.push(&body[i..=end]);
                i = end + 1;
            }
            b'}' => return Err("a `}` with no `{`".into()),
            _ => i += 1,
        }
    }
    Ok(out)
}

fn expand(input: TokenStream, ln: bool) -> Result<TokenStream, String> {
    let mut parts = parts(input).into_iter();
    let sink = parts.next().ok_or("rp_log!: no sink")?;
    let lit = match parts.next().as_deref() {
        Some([TokenTree::Literal(l)]) => l.clone(),
        _ => return Err("rp_log!: the format must be a string literal".into()),
    };
    let text = lit.to_string();
    let (body, raw) = inside(&text).ok_or("rp_log!: the format must be a string literal")?;
    let holes = placeholders(body, raw)?;
    // A line's end leaves the X51v as itself, after the record, so a
    // reader taking the log a line at a time (the USB port's) gets whole
    // records; its words then leave it out.
    let ends = !raw && body.ends_with("\\n") && !body.ends_with("\\\\n");
    let cut = usize::from(ends);
    // The record's format: its place, then each value as the words asked.
    let mut record = String::from("\"\\x01{__rplog_at:x}");
    for h in &holes {
        record.push_str("\\x1f");
        record.push_str(h);
    }
    record.push_str("\\x02");
    if ln || ends {
        record.push_str("\\n");
    }
    record.push('"');
    let rest: Vec<TokenTree> = parts
        .flat_map(|p| {
            let mut p = p;
            p.push(TokenTree::Punct(Punct::new(',', Spacing::Alone)));
            p
        })
        .collect();
    let mut args = TokenStream::new();
    args.extend(record.parse::<TokenStream>().map_err(|e| e.to_string())?);
    args.extend([TokenTree::Punct(Punct::new(',', Spacing::Alone))]);
    args.extend(rest);
    args.extend(
        "__rplog_at = ::core::ptr::addr_of!(__RPLOG) as usize"
            .parse::<TokenStream>()
            .unwrap(),
    );
    let fmt = TokenTree::Group(Group::new(Delimiter::Parenthesis, args));
    let sink = TokenStream::from_iter(sink);
    let mut lit_s = TokenStream::new();
    lit_s.extend([TokenTree::Literal(lit)]);
    let code = format!(
        "{{ const __RPLOG_TEXT: &str = {lit_s};
            #[unsafe(link_section = \".rplog\")]
            static __RPLOG: [u8; __RPLOG_TEXT.len() + 1 - {cut}] = {{
                let s = __RPLOG_TEXT.as_bytes();
                let mut a = [0u8; __RPLOG_TEXT.len() + 1 - {cut}];
                let mut i = 0;
                while i < s.len() - {cut} {{ a[i] = s[i]; i += 1; }}
                a
            }};
            ::core::fmt::Write::write_fmt(&mut {sink}, ::core::format_args!{fmt}) }}"
    );
    code.parse()
        .map_err(|e: proc_macro::LexError| e.to_string())
}
