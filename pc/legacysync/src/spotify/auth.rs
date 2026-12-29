//! Signing in to Spotify: the authorization code flow with PKCE (no secret
//! anywhere), in the PC's own browser, once in six months.

use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use super::http::text as ask;
use super::json::Json;
use super::seal::dpapi;

/// What the sign-in asks for: the library read, and the player told what to
/// play (a song from its place in a playlist: Soloist's own `play` starts a
/// list only at its first), and a song kept, in the liked songs or in a
/// playlist of the user's. Nothing is ever taken out of either.
pub const SCOPES: &str = "playlist-read-private playlist-read-collaborative user-library-read user-read-recently-played user-read-playback-state user-modify-playback-state user-library-modify playlist-modify-private playlist-modify-public";

/// The redirect's port, as the owner's Spotify app names it.
pub const PORT: u16 = 43_110;

const ACCOUNTS: &str = "accounts.spotify.com";
const FORM: &str = "Content-Type: application/x-www-form-urlencoded\r\n";

/// How long Spotify keeps a sign-in (2026-06-18): about six months.
const SIGN_IN_SECS: u64 = 180 * 86_400;

/// The redirect the owner's Spotify app is given.
#[must_use]
pub fn redirect() -> String {
    format!("http://127.0.0.1:{PORT}/callback")
}

/// `s` for a URL's query (RFC 3986's unreserved bytes as they are).
#[must_use]
pub fn percent(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b"-._~".contains(&b) {
            out.push(char::from(b));
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// Base64 as an address in a page has it (RFC 4648's first alphabet,
/// padded), put after what `out` holds.
pub fn base64(b: &[u8], out: &mut String) {
    const A: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    out.reserve(b.len().div_ceil(3) * 4);
    for c in b.chunks(3) {
        let at = |i: usize| u32::from(c.get(i).copied().unwrap_or(0));
        let v = at(0) << 16 | at(1) << 8 | at(2);
        for k in 0..4 {
            out.push(if k <= c.len() {
                char::from(A[(v >> (18 - 6 * k) & 63) as usize])
            } else {
                '='
            });
        }
    }
}

/// Base64 with the URL alphabet, no padding.
#[must_use]
pub fn base64url(b: &[u8]) -> String {
    const A: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let mut out = String::new();
    for c in b.chunks(3) {
        let v = c
            .iter()
            .chain([0, 0].iter())
            .take(3)
            .fold(0u32, |v, &b| v << 8 | u32::from(b));
        for k in 0..=c.len() {
            out.push(char::from(A[(v >> (18 - 6 * k) & 63) as usize]));
        }
    }
    out
}

/// PKCE's challenge for `verifier`.
#[must_use]
pub fn challenge(verifier: &str) -> String {
    base64url(&rp_crypto::Sha256::digest(verifier.as_bytes()))
}

/// The page the browser opens.
#[must_use]
pub fn sign_in_url(client: &str, challenge: &str, state: &str) -> String {
    format!(
        "https://{ACCOUNTS}/authorize?client_id={}&response_type=code&redirect_uri={}&scope={}&state={state}&code_challenge_method=S256&code_challenge={challenge}",
        percent(client),
        percent(&redirect()),
        percent(SCOPES)
    )
}

/// The code in the browser's way back (`None`: not our answer at all).
///
/// # Errors
/// Refused by the user or Spotify, or another sign-in's answer.
#[must_use]
pub fn came_back(head: &str, state: &str) -> Option<Result<String, String>> {
    let target = head.strip_prefix("GET ")?.split(' ').next()?;
    let query = target.strip_prefix("/callback?")?;
    let field = |k: &str| {
        query
            .split('&')
            .filter_map(|kv| kv.split_once('='))
            .find(|(n, _)| *n == k)
            .map_or("", |(_, v)| v)
    };
    if state.is_empty() || field("state") != state {
        return Some(Err("an answer to another sign-in".into()));
    }
    let code = field("code");
    let safe = |c: char| c.is_ascii_alphanumeric() || "-._~%".contains(c);
    Some(if !code.is_empty() && code.chars().all(safe) {
        Ok(code.to_string())
    } else {
        Err("no code came (was it refused?)".into())
    })
}

/// The kept sign-in: the app's client id, the refresh token and when the
/// owner signed in (seconds since 1970).
#[derive(Clone, PartialEq, Eq)]
pub struct Kept {
    client: String,
    refresh: String,
    since: u64,
}

// (the token is never printed)
impl std::fmt::Debug for Kept {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Kept(since {})", self.since)
    }
}

impl Kept {
    fn file(dir: &Path) -> PathBuf {
        dir.join("spotify-sign-in.bin")
    }

    /// The sign-in kept in `dir`.
    ///
    /// # Errors
    /// None kept, or not this Windows account's.
    pub fn read(dir: &Path) -> Result<Self, String> {
        let b = std::fs::read(Self::file(dir))
            .map_err(|_| "not signed in: run `legacysync spotify-login` once".to_string())?;
        let t = String::from_utf8(dpapi(&b, false)?).map_err(|e| e.to_string())?;
        let mut l = t.lines();
        let mut next = || l.next().unwrap_or("").to_string();
        let (client, refresh, since) = (next(), next(), next());
        Ok(Self {
            client,
            refresh,
            since: since.parse().map_err(|_| "the kept sign-in is damaged")?,
        })
    }

    fn write(&self, dir: &Path) -> Result<(), String> {
        let t = format!("{}\n{}\n{}\n", self.client, self.refresh, self.since);
        let f = Self::file(dir);
        std::fs::write(&f, dpapi(t.as_bytes(), true)?).map_err(|e| format!("{}: {e}", f.display()))
    }

    /// The owner's Spotify app's id.
    #[must_use]
    pub fn client(&self) -> &str {
        &self.client
    }

    /// Days until Spotify ends the sign-in.
    #[must_use]
    pub fn days_left(&self, now: u64) -> u64 {
        (self.since + SIGN_IN_SECS).saturating_sub(now) / 86_400
    }
}

/// Seconds since 1970.
#[must_use]
pub fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// The token endpoint's answer to `form`: the access token, how long it
/// lasts, and a new refresh token if one came.
fn token(form: &str) -> Result<(String, u64, Option<String>), String> {
    let (status, body) = ask("POST", ACCOUNTS, "/api/token", FORM, form)?;
    token_of(status, &body)
}

/// See [`token`].
///
/// # Errors
/// Refused; an ended sign-in said as such.
pub fn token_of(status: u32, body: &str) -> Result<(String, u64, Option<String>), String> {
    let j = Json::parse(body).unwrap_or(Json::Null);
    if status != 200 {
        return Err(if j.text("error") == "invalid_grant" {
            "Spotify's sign-in has ended: run `legacysync spotify-login` again".into()
        } else {
            format!("Spotify's sign-in answered {status} {}", j.text("error"))
        });
    }
    let access = j.text("access_token");
    if access.is_empty() || !access.bytes().all(|b| b.is_ascii_graphic()) {
        return Err("Spotify's sign-in gave no token".into());
    }
    let new = j.text("refresh_token");
    Ok((
        access.to_string(),
        u64::from(j.count("expires_in")),
        (!new.is_empty()).then(|| new.to_string()),
    ))
}

/// The browser's way back to this PC, waited for on `l` for five minutes:
/// the code it brings (Google's sign-in waits here too).
///
/// # Errors
/// Refused, another sign-in's answer, or none in time.
pub fn wait_for_code(l: &TcpListener, state: &str) -> Result<String, String> {
    l.set_nonblocking(true).map_err(|e| e.to_string())?;
    let end = Instant::now() + Duration::from_secs(300);
    loop {
        if Instant::now() > end {
            return Err("no sign-in within five minutes".into());
        }
        let Ok((mut c, _)) = l.accept() else {
            std::thread::sleep(Duration::from_millis(100));
            continue;
        };
        let _ = c.set_nonblocking(false);
        let _ = c.set_read_timeout(Some(Duration::from_secs(5)));
        let mut b = [0u8; 4096];
        let n = c.read(&mut b).unwrap_or(0);
        let got = came_back(&String::from_utf8_lossy(&b[..n]), state);
        let say = match &got {
            Some(Ok(_)) => "Signed in. You can close this page.",
            Some(Err(_)) => "Not signed in. See LegacySync.",
            None => "",
        };
        let status = if got.is_some() {
            "200 OK"
        } else {
            "404 Not Found"
        };
        let _ = write!(
            c,
            "HTTP/1.0 {status}\r\nContent-Type: text/plain\r\nContent-Length: {}\r\n\r\n{say}",
            say.len()
        );
        if let Some(r) = got {
            return r;
        }
    }
}

/// The user signs in: `open` shows the user the page, the browser comes
/// back to this PC alone, and the sign-in is kept in `dir`.
///
/// # Errors
/// Refused, not answered in five minutes, or not kept.
pub fn sign_in(
    dir: &Path,
    client: &str,
    open: impl FnOnce(&str) -> Result<(), String>,
) -> Result<(), String> {
    use crate::random::new_key;
    let verifier = new_key()? + &new_key()?;
    let state = new_key()?;
    let l = TcpListener::bind(("127.0.0.1", PORT)).map_err(|e| format!("port {PORT}: {e}"))?;
    open(&sign_in_url(client, &challenge(&verifier), &state))?;
    let code = wait_for_code(&l, &state)?;
    let (_, _, refresh) = token(&format!(
        "grant_type=authorization_code&code={code}&redirect_uri={}&client_id={}&code_verifier={verifier}",
        percent(&redirect()),
        percent(client)
    ))?;
    Kept {
        client: client.to_string(),
        refresh: refresh.ok_or("Spotify gave no lasting sign-in")?,
        since: now(),
    }
    .write(dir)
}

/// The signed-in account: an access token got when one is needed.
pub struct Account {
    dir: PathBuf,
    kept: Kept,
    access: Option<(String, Instant)>,
}

impl Account {
    /// The account kept in `dir`.
    ///
    /// # Errors
    /// As [`Kept::read`].
    pub fn open(dir: &Path) -> Result<Self, String> {
        Ok(Self {
            dir: dir.to_path_buf(),
            kept: Kept::read(dir)?,
            access: None,
        })
    }

    /// Days until a new sign-in is needed.
    #[must_use]
    pub fn days_left(&self) -> u64 {
        self.kept.days_left(now())
    }

    /// `path` of the Web API, read.
    ///
    /// # Errors
    /// No connection, or Spotify refused.
    pub fn get(&mut self, path: &str) -> Result<Json, String> {
        self.call("GET", path, "")
    }

    /// `body` put to `path` of the Web API.
    ///
    /// # Errors
    /// No connection, or Spotify refused.
    pub fn put(&mut self, path: &str, body: &str) -> Result<(), String> {
        self.call("PUT", path, body).map(|_| ())
    }

    /// `body` posted to `path` of the Web API.
    ///
    /// # Errors
    /// No connection, or Spotify refused.
    pub fn post(&mut self, path: &str, body: &str) -> Result<(), String> {
        self.call("POST", path, body).map(|_| ())
    }

    fn call(&mut self, method: &str, path: &str, body: &str) -> Result<Json, String> {
        for fresh in [false, true] {
            let t = self.token(fresh)?;
            let head = format!("Authorization: Bearer {t}\r\nContent-Type: application/json\r\n");
            let (status, body) = ask(method, "api.spotify.com", path, &head, body)?;
            match status {
                // (a command done: nothing, or not JSON, comes back)
                200..=204 if method != "GET" => return Ok(Json::Null),
                200 => return Json::parse(&body).ok_or_else(|| "Spotify's answer not read".into()),
                401 if !fresh => {}
                429 => return Err("Spotify asks for a pause: too many requests".into()),
                _ => return Err(format!("Spotify answered {status}")),
            }
        }
        Err("Spotify refused the sign-in".into())
    }

    fn token(&mut self, fresh: bool) -> Result<String, String> {
        if let Some((t, until)) = &self.access
            && !fresh
            && Instant::now() < *until
        {
            return Ok(t.clone());
        }
        let (t, secs, new) = token(&format!(
            "grant_type=refresh_token&refresh_token={}&client_id={}",
            percent(&self.kept.refresh),
            percent(&self.kept.client)
        ))?;
        if let Some(n) = new.filter(|n| *n != self.kept.refresh) {
            self.kept.refresh = n;
            self.kept.write(&self.dir)?;
        }
        // (renewed a minute before it ends)
        let until = Instant::now() + Duration::from_secs(secs.saturating_sub(60));
        self.access = Some((t.clone(), until));
        Ok(t)
    }
}
