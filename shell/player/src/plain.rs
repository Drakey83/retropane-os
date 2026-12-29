//! LegacySync's plain streams (`rp_hublink::raw`), the X51v's side: where
//! one is, and when it is asked for (R827).

/// When such a stream is asked for: at once, and after a loss later and
/// later.
#[derive(Clone, Copy, Debug)]
pub struct Due {
    next: u64,
    wait: u64,
}

impl Due {
    /// The first wait after a connection was lost, and the longest.
    pub const AGAIN_MS: u64 = 5_000;
    /// (as above)
    pub const LONGEST_MS: u64 = 5 * 60_000;

    /// Due at once.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            next: 0,
            wait: Self::AGAIN_MS,
        }
    }

    /// Whether it is time.
    #[must_use]
    pub const fn now(&self, now: u64) -> bool {
        now >= self.next
    }

    /// The connection was lost; `on`: something had gone over it.
    pub const fn lost(&mut self, now: u64, on: bool) {
        if on {
            self.wait = Self::AGAIN_MS;
        }
        self.next = now + self.wait;
        let twice = self.wait * 2;
        self.wait = if twice < Self::LONGEST_MS {
            twice
        } else {
            Self::LONGEST_MS
        };
    }
}

impl Default for Due {
    fn default() -> Self {
        Self::new()
    }
}

/// The address of the plain stream `to` ([`rp_hublink::screen::NAME`]) from
/// LegacySync's `url`, into `out`: its length.
pub fn address(url: &[u8], to: &str, out: &mut [u8]) -> Option<usize> {
    rp_hublink::raw::key(url)?;
    let mut n = 0;
    for part in [url, rp_hublink::raw::TO.as_bytes(), to.as_bytes()] {
        out.get_mut(n..n + part.len())?.copy_from_slice(part);
        n += part.len();
    }
    Some(n)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stream_lost_is_asked_for_later_and_later_then_at_once_again() {
        let mut d = Due::new();
        assert!(d.now(0));
        let mut now = 0;
        for wait in [
            5_000, 10_000, 20_000, 40_000, 80_000, 160_000, 300_000, 300_000,
        ] {
            d.lost(now, false);
            assert!(!d.now(now + wait - 1) && d.now(now + wait), "{wait}");
            now += wait;
        }
        // (something had gone over it: the first wait again)
        d.lost(now, true);
        assert!(!d.now(now + 4_999) && d.now(now + 5_000));
    }

    #[test]
    fn an_address_that_does_not_fit_or_has_no_key_is_none() {
        let url = b"http://legacysync/link?k=0123456789abcdef0123456789abcdef";
        let mut out = [0; 240];
        let n = address(url, "screen", &mut out).unwrap();
        assert!(out[..n].starts_with(url) && out[..n].ends_with(b"screen"));
        assert_eq!(address(url, "screen", &mut [0; 40]), None);
        assert_eq!(address(b"http://legacysync/link", "screen", &mut out), None);
    }
}
