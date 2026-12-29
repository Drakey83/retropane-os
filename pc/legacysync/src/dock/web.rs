//! The web as the dock's answers need it: Windows' own client, one session
//! kept for LegacySync's life, so a server asked again is asked on the
//! connection it already has (the rain's 117 tiles share a few instead of
//! opening 117), compressed on the way and over HTTP/2 where the server
//! speaks it.

/// An answer and what it says about its own age.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Got {
    /// The status.
    pub status: u32,
    /// `Last-Modified`, `Cache-Control` and `Expires`, as sent.
    pub modified: String,
    /// See [`Self::modified`].
    pub cache: String,
    /// See [`Self::modified`].
    pub expires: String,
    /// The body.
    pub body: Vec<u8>,
}

/// Where the answers come from: the internet, or a test's recorded ones.
pub trait Web: Send + Sync + 'static {
    /// `url` asked, `since` its `If-Modified-Since` (Unix seconds).
    ///
    /// # Errors
    /// No answer, or a body past the limit. Never the address: a key can
    /// be in it.
    fn get(&self, url: &str, since: Option<i64>) -> Result<Got, String>;
    /// `url`'s body, a 200 alone.
    ///
    /// # Errors
    /// As [`Self::get`]'s, and any other status.
    fn body(&self, url: &str) -> Result<Vec<u8>, String> {
        let g = self.get(url, None)?;
        match g.status {
            200 => Ok(g.body),
            s => Err(format!("status {s}")),
        }
    }
}

/// `https://host[:port]/path`, split.
#[must_use]
pub fn split(url: &str) -> Option<(&str, u16, bool, &str)> {
    let (secure, rest) = match url.strip_prefix("https://") {
        Some(r) => (true, r),
        None => (false, url.strip_prefix("http://")?),
    };
    let at = rest.find('/').unwrap_or(rest.len());
    let (host, path) = rest.split_at(at);
    let (host, port) = match host.split_once(':') {
        Some((h, p)) => (h, p.parse().ok()?),
        None => (host, if secure { 443 } else { 80 }),
    };
    (!host.is_empty()).then_some((host, port, secure, if path.is_empty() { "/" } else { path }))
}

/// Unix seconds of an HTTP date (`Tue, 15 Nov 1994 08:12:31 GMT`).
#[must_use]
pub fn unix(date: &str) -> Option<i64> {
    let mut w = date.split_once(", ")?.1.split(' ');
    let d: i64 = w.next()?.parse().ok()?;
    let m = w.next()?;
    let m = MONTHS.iter().position(|&n| n == m)? as i64 + 1;
    let y: i64 = w.next()?.parse().ok()?;
    let mut t = w.next()?.split(':').map(str::parse::<i64>);
    let (h, mi, s) = (t.next()?.ok()?, t.next()?.ok()?, t.next()?.ok()?);
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + (153 * ((m + 9) % 12) + 2) / 5 + d - 1;
    Some((era * 146_097 + doe - 719_468) * 86_400 + h * 3600 + mi * 60 + s)
}

const MONTHS: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];

/// `t` as an HTTP date.
#[must_use]
pub fn date(t: i64) -> String {
    let (days, s) = (t.div_euclid(86_400), t.rem_euclid(86_400));
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    format!(
        "{}, {:02} {} {} {:02}:{:02}:{:02} GMT",
        ["Thu", "Fri", "Sat", "Sun", "Mon", "Tue", "Wed"][days.rem_euclid(7) as usize],
        doy - (153 * mp + 2) / 5 + 1,
        MONTHS[m as usize - 1],
        yoe + era * 400 + i64::from(m <= 2),
        s / 3600,
        s % 3600 / 60,
        s % 60
    )
}

impl Got {
    /// `Last-Modified`, Unix seconds.
    #[must_use]
    pub fn changed(&self) -> Option<i64> {
        unix(&self.modified)
    }
    /// Good until (Unix seconds): its `max-age` from `now`, else `Expires`.
    #[must_use]
    pub fn until(&self, now: i64) -> Option<i64> {
        let age = self.cache.split("max-age=").nth(1).and_then(|a| {
            let n = a.find(|c: char| !c.is_ascii_digit()).unwrap_or(a.len());
            a[..n].parse::<i64>().ok()
        });
        age.map(|a| now + a).or_else(|| unix(&self.expires))
    }
}

/// The internet.
pub struct Internet;

#[cfg(windows)]
impl Web for Internet {
    fn get(&self, url: &str, since: Option<i64>) -> Result<Got, String> {
        let (host, port, secure, path) = split(url).ok_or("not an address")?;
        let head = since.map_or(String::new(), |t| {
            format!("If-Modified-Since: {}\r\n", date(t))
        });
        crate::spotify::http::kept((host, port, secure), path, &head)
    }
}

#[cfg(not(windows))]
impl Web for Internet {
    fn get(&self, _: &str, _: Option<i64>) -> Result<Got, String> {
        Err("the dock runs on Windows".into())
    }
}
