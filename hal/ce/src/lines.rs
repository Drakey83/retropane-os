//! A C stream's text mode (Microsoft documents it as Windows CE's default):
//! checked on the PC.

/// How a file is opened.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct How {
    /// To be written.
    pub write: bool,
    /// Made if it isn't there.
    pub make: bool,
    /// Refused if it is.
    pub only_new: bool,
    /// Emptied.
    pub empty: bool,
}

/// How `fopen` opens one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Mode {
    /// As Windows' own functions would.
    pub how: How,
    /// Lines end as Windows' do.
    pub text: bool,
    /// Every write goes to the end.
    pub append: bool,
}

/// What `fopen`'s mode says; `None`: it is none.
#[must_use]
#[optimize(size)]
pub fn mode(s: &[u8]) -> Option<Mode> {
    let (&first, rest) = s.split_first()?;
    if !matches!(first, b'r' | b'w' | b'a') {
        return None;
    }
    Some(Mode {
        how: How {
            write: first != b'r' || rest.contains(&b'+'),
            make: first != b'r',
            only_new: false,
            empty: first == b'w',
        },
        text: !rest.contains(&b'b'),
        append: first == b'a',
    })
}

/// The next character of a stream whose next byte is `peek`'s, 0 on, and
/// how many bytes it takes; `None` at the end. In text mode a carriage
/// return before a line feed isn't there, and Ctrl+Z ends the file.
pub fn next(text: bool, mut peek: impl FnMut(u32) -> Option<u8>) -> Option<(u8, u32)> {
    let b = peek(0)?;
    match b {
        0x1A if text => None,
        b'\r' if text && peek(1) == Some(b'\n') => Some((b'\n', 2)),
        _ => Some((b, 1)),
    }
}

/// Where a move of `by` from `from` ends; `None` before the start, or past
/// what a file's place holds.
#[must_use]
pub fn moved(from: u32, by: i64) -> Option<u32> {
    u32::try_from(i64::from(from).checked_add(by)?).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_mode_says_text_unless_binary_and_what_it_may() {
        let say = |s: &[u8]| {
            mode(s).map(|m| {
                let h = m.how;
                [h.write, h.make, h.empty, m.text, m.append].map(u8::from)
            })
        };
        assert_eq!(say(b"r"), Some([0, 0, 0, 1, 0]));
        assert_eq!(say(b"rt"), Some([0, 0, 0, 1, 0]));
        assert_eq!(say(b"rb"), Some([0, 0, 0, 0, 0]));
        assert_eq!(say(b"r+b"), Some([1, 0, 0, 0, 0]));
        assert_eq!(say(b"w"), Some([1, 1, 1, 1, 0]));
        assert_eq!(say(b"wb+"), Some([1, 1, 1, 0, 0]));
        assert_eq!(say(b"ab"), Some([1, 1, 0, 0, 1]));
        for no in [&b""[..], b"b", b"x"] {
            assert_eq!(say(no), None);
        }
    }

    #[test]
    fn text_loses_its_carriage_returns_and_ends_at_ctrl_z() {
        let all = |text, file: &[u8]| {
            let (mut at, mut got) = (0u32, vec![]);
            while let Some((b, n)) = next(text, |k| file.get((at + k) as usize).copied()) {
                got.push(b);
                at += n;
            }
            got
        };
        assert_eq!(all(true, b"a\r\nb\rc\n\r\x1Ad"), b"a\nb\rc\n\r");
        assert_eq!(all(false, b"a\r\n\x1Ad"), b"a\r\n\x1Ad");
        assert_eq!(all(true, b"\r"), b"\r");
    }

    #[test]
    fn a_move_stays_in_a_file() {
        assert_eq!(moved(10, -10), Some(0));
        assert_eq!(moved(10, -11), None);
        assert_eq!(moved(u32::MAX, 1), None);
        assert_eq!(moved(5, 7), Some(12));
    }
}
