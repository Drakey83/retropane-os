//! Signing in to Google, once, in the PC's own browser (R247;
//! docs/research/sheets/r247-google-sign-in.md), for the X51v to keep its
//! calendar, contacts and tasks the same as Google's by itself after that.
//!
//! Rule 0. Windows Mobile synced through Outlook on the PC every time; a
//! phone app opens a browser it carries; Google's way for a device without
//! one (a code typed on a phone) doesn't allow calendars. Ours uses the PC
//! once: the password is typed at Google's own page, what comes back is
//! the X51v's own key, and it is handed over and not kept here. No server
//! of the project's is anywhere in it, which is also what keeps Google's
//! review free.
//!
//! The project's one registration ([`Client`]) serves everybody: nobody who uses it registers anything. An
//! installed app can't keep its "secret" (Google says so), yet it stays out of the source and the logs; PKCE and
//! the way back to this PC alone are what keep a sign-in its the user's.

use std::net::TcpListener;
use std::path::Path;

use crate::random::new_key;
use crate::spotify::auth::{challenge, percent, wait_for_code};
use crate::spotify::http::text as ask;
use crate::spotify::json::Json;

/// What the X51v is let to do with the account.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum What {
    /// See and change events, see which calendars there are.
    Calendar,
    /// See and change contacts.
    Contacts,
    /// See and change tasks.
    Tasks,
}

/// Google's names for each. All asked for at once (an installed app can't
/// ask for more later); the user may still say no to any of them there.
const SCOPES: [(What, &[&str]); 3] = [
    (
        What::Calendar,
        &[
            "https://www.googleapis.com/auth/calendar.events",
            "https://www.googleapis.com/auth/calendar.calendarlist.readonly",
        ],
    ),
    (What::Contacts, &["https://www.googleapis.com/auth/carddav"]),
    (What::Tasks, &["https://www.googleapis.com/auth/tasks"]),
];

const TOKENS: &str = "oauth2.googleapis.com";
const FORM: &str = "Content-Type: application/x-www-form-urlencoded\r\n";

/// An account signed in: what the X51v is given.
#[derive(Clone, PartialEq, Eq)]
pub struct Account {
    /// Its address (its calendars' place on Google's server).
    pub email: String,
    /// What the user let it do.
    pub may: Vec<What>,
    /// Its lasting key.
    refresh: String,
}

// (the key is never printed)
impl std::fmt::Debug for Account {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Account(may {:?})", self.may)
    }
}

impl Account {
    /// The lasting key, for the X51v alone.
    #[must_use]
    pub fn key(&self) -> &str {
        &self.refresh
    }

    /// Where its calendars are found ([`rp_pim::davsync::DavSync::new`]).
    #[must_use]
    pub fn calendars(&self) -> String {
        format!(
            "apidata.googleusercontent.com/caldav/v2/{}/user",
            percent(&self.email)
        )
    }
}

/// Where any account's address book is found (the same engine; Google says
/// to ask here each time, never to keep where it leads).
pub const CONTACTS: &str = "www.googleapis.com/.well-known/carddav";

/// The project's registration: its client id and its secret.
#[derive(Clone, PartialEq, Eq)]
pub struct Client {
    id: String,
    secret: String,
}

// (nor is the secret)
impl std::fmt::Debug for Client {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Client(..)")
    }
}

/// The registration in the file Google's page gives (its JSON).
///
/// # Errors
/// Not that file, or not a "Desktop app" client.
pub fn client(file: &str) -> Result<Client, String> {
    let bad = "that isn't the file of a Desktop app client";
    let j = Json::parse(file).ok_or(bad)?;
    let j = j.get("installed").ok_or(bad)?;
    let (id, secret) = (j.text("client_id"), j.text("client_secret"));
    if !id.ends_with(".apps.googleusercontent.com") || secret.is_empty() {
        return Err(bad.into());
    }
    Ok(Client {
        id: id.into(),
        secret: secret.into(),
    })
}

/// The registration kept in LegacySync's own folder `dir`: the file as
/// Google named it, `client_secret_....json`. Never in the source: Google
/// forbids a secret there, and a release's build is given it.
///
/// # Errors
/// None there, more than one, or not a client's.
pub fn client_in(dir: &Path) -> Result<Client, String> {
    let mut all = std::fs::read_dir(dir)
        .map_err(|e| format!("{}: {e}", dir.display()))?
        .filter_map(|f| Some(f.ok()?.path()))
        .filter(|p| {
            p.file_name().and_then(|n| n.to_str()).is_some_and(|n| {
                let n = n.to_ascii_lowercase();
                n.starts_with("client_secret") && n.ends_with(".json")
            })
        });
    let one = all
        .next()
        .ok_or_else(|| format!("no client_secret file from Google in {}", dir.display()))?;
    if all.next().is_some() {
        return Err(format!(
            "more than one client_secret file in {}: keep the newest",
            dir.display()
        ));
    }
    client(&std::fs::read_to_string(&one).map_err(|e| e.to_string())?)
}

/// The page the browser opens.
#[must_use]
pub fn sign_in_url(id: &str, redirect: &str, challenge: &str, state: &str) -> String {
    let mut scope = String::from("openid email");
    for s in SCOPES.iter().flat_map(|s| s.1) {
        scope.push(' ');
        scope.push_str(s);
    }
    format!(
        "https://accounts.google.com/o/oauth2/v2/auth?client_id={}&response_type=code&redirect_uri={}&scope={}&state={state}&code_challenge_method=S256&code_challenge={challenge}&prompt=select_account%20consent",
        percent(id),
        percent(redirect),
        percent(&scope)
    )
}

/// The account in the token endpoint's answer.
///
/// # Errors
/// Refused, no lasting key, no address, or nothing allowed.
pub fn account_of(status: u32, body: &str) -> Result<Account, String> {
    let j = Json::parse(body).unwrap_or(Json::Null);
    if status != 200 {
        return Err(format!(
            "Google's sign-in answered {status} {}",
            j.text("error")
        ));
    }
    let refresh = j.text("refresh_token");
    if refresh.is_empty() || !refresh.bytes().all(|b| b.is_ascii_graphic()) {
        return Err("Google gave no lasting sign-in".into());
    }
    // Who signed in: the middle of the id token, straight from Google over
    // TLS (its signature is for one that came another way).
    let email = j
        .text("id_token")
        .split('.')
        .nth(1)
        .and_then(from_base64url)
        .and_then(|b| String::from_utf8(b).ok())
        .and_then(|t| Json::parse(&t))
        .map(|j| j.text("email").to_string())
        .filter(|e| e.contains('@') && e.len() < 200 && e.bytes().all(|b| b.is_ascii_graphic()))
        .ok_or("Google didn't say whose account it is")?;
    let given: Vec<&str> = j.text("scope").split(' ').collect();
    let may: Vec<What> = SCOPES
        .iter()
        .filter(|(_, all)| all.iter().all(|s| given.contains(s)))
        .map(|s| s.0)
        .collect();
    if may.is_empty() {
        return Err("nothing was allowed at Google's page".into());
    }
    Ok(Account {
        email,
        may,
        refresh: refresh.to_string(),
    })
}

/// Base64 with the URL alphabet, its padding left out.
fn from_base64url(s: &str) -> Option<Vec<u8>> {
    let (mut v, mut bits) = (0u32, 0);
    let mut out = Vec::new();
    for c in s.trim_end_matches('=').bytes() {
        let d = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'-' => 62,
            b'_' => 63,
            _ => return None,
        };
        v = v << 6 | u32::from(d);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((v >> bits) as u8);
            v &= (1 << bits) - 1;
        }
    }
    Some(out)
}

/// The user signs in: `open` shows them Google's page in their own
/// browser, which comes back to this PC alone; the registration is the one
/// in `dir` ([`client_in`]).
///
/// # Errors
/// Not registered, refused, or not answered in five minutes.
pub fn sign_in(
    dir: &Path,
    open: impl FnOnce(&str) -> Result<(), String>,
) -> Result<Account, String> {
    sign_in_with(&client_in(dir)?, open, |form| {
        ask("POST", TOKENS, "/token", FORM, form)
    })
}

/// [`sign_in`] with the registration and the way to Google given.
///
/// # Errors
/// See there.
pub fn sign_in_with(
    Client { id, secret }: &Client,
    open: impl FnOnce(&str) -> Result<(), String>,
    tokens: impl FnOnce(&str) -> Result<(u32, String), String>,
) -> Result<Account, String> {
    let verifier = new_key()? + &new_key()?;
    let state = new_key()?;
    // (any free port: Google takes them all for an installed app)
    let l = TcpListener::bind(("127.0.0.1", 0)).map_err(|e| e.to_string())?;
    let port = l.local_addr().map_err(|e| e.to_string())?.port();
    let redirect = format!("http://127.0.0.1:{port}/callback");
    open(&sign_in_url(id, &redirect, &challenge(&verifier), &state))?;
    let code = wait_for_code(&l, &state)?;
    let (status, body) = tokens(&format!(
        "grant_type=authorization_code&code={code}&redirect_uri={}&client_id={}&client_secret={}&code_verifier={verifier}",
        percent(&redirect),
        percent(id),
        percent(secret)
    ))?;
    account_of(status, &body)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::spotify::auth::base64url;
    use std::io::{Read, Write};

    const ID: &str = "123-abc.apps.googleusercontent.com";

    fn file(secret: &str) -> String {
        format!("{{\"installed\":{{\"client_id\":\"{ID}\",\"client_secret\":\"{secret}\"}}}}")
    }

    fn answer(scope: &str, email: &str) -> String {
        let who = base64url(format!("{{\"sub\":\"1\",\"email\":\"{email}\"}}").as_bytes());
        format!(
            "{{\"access_token\":\"a\",\"expires_in\":3599,\"refresh_token\":\"1//key\",\"scope\":\"{scope}\",\"id_token\":\"h.{who}.s\"}}"
        )
    }

    /// The whole sign-in, a browser and a Google of the test's own.
    #[test]
    fn the_browser_comes_back_to_this_pc_and_the_key_is_the_x51vs() {
        let page = std::cell::RefCell::new(String::new());
        let mut browser = None;
        let got = sign_in_with(
            &client(&file("sec ret")).unwrap(),
            |url| {
                *page.borrow_mut() = url.to_string();
                let q = |k: &str| {
                    let at = url.find(&format!("&{k}=")).unwrap() + k.len() + 2;
                    url[at..].split('&').next().unwrap().to_string()
                };
                let port = q("redirect_uri")
                    .strip_prefix("http%3A%2F%2F127.0.0.1%3A")
                    .and_then(|r| r.strip_suffix("%2Fcallback"))
                    .unwrap()
                    .parse::<u16>()
                    .unwrap();
                let state = q("state");
                browser = Some(std::thread::spawn(move || {
                    // (a browser asks for the icon too)
                    for path in [
                        "/favicon.ico",
                        &format!("/callback?state={state}&code=4%2F0AB"),
                    ] {
                        let mut c = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
                        write!(c, "GET {path} HTTP/1.1\r\n\r\n").unwrap();
                        let _ = c.read_to_string(&mut String::new());
                    }
                }));
                Ok(())
            },
            |form| {
                assert!(form.contains("code=4%2F0AB&") && form.contains("client_secret=sec%20ret"));
                let v = form.split("code_verifier=").nth(1).unwrap();
                assert!(
                    page.borrow()
                        .contains(&format!("code_challenge={}", challenge(v)))
                );
                let all = SCOPES.iter().flat_map(|s| s.1).copied().collect::<Vec<_>>();
                Ok((200, answer(&all.join(" "), "ada@example.com")))
            },
        )
        .unwrap();
        browser.unwrap().join().unwrap();
        assert_eq!(got.key(), "1//key");
        assert_eq!(got.may, [What::Calendar, What::Contacts, What::Tasks]);
        assert_eq!(
            got.calendars(),
            "apidata.googleusercontent.com/caldav/v2/ada%40example.com/user"
        );
        assert!(!format!("{got:?}").contains("1//key"), "never printed");
        let page = page.into_inner();
        assert!(!page.contains("drive") && !page.contains("mail.google"));
    }

    #[test]
    fn what_the_user_refused_stays_refused() {
        let two = "openid https://www.googleapis.com/auth/calendar.events https://www.googleapis.com/auth/tasks";
        // (events without the list of calendars is no calendar)
        assert_eq!(
            account_of(200, &answer(two, "a@b")).unwrap().may,
            [What::Tasks]
        );
        assert!(account_of(200, &answer("openid email", "a@b")).is_err());
        assert!(account_of(200, &answer(two, "nobody")).is_err());
        assert!(account_of(200, "{\"access_token\":\"a\"}").is_err());
        let no = account_of(400, "{\"error\":\"invalid_grant\"}").unwrap_err();
        assert!(no.contains("invalid_grant"));
        assert!(account_of(200, "<html>").is_err());
    }

    #[test]
    fn an_unregistered_build_says_so_and_opens_nothing() {
        assert!(client("").is_err() && client("{}").is_err() && client(&file("")).is_err());
        assert!(client(&file("s").replace("installed", "web")).is_err());
        let dir = std::env::temp_dir().join(format!("rp-google-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        assert!(client_in(&dir).is_err(), "none yet");
        std::fs::write(dir.join("client_secret_1.json"), file("s")).unwrap();
        let one = client_in(&dir).unwrap();
        std::fs::write(dir.join("client_secret_2.json"), file("t")).unwrap();
        let two = client_in(&dir);
        std::fs::remove_dir_all(&dir).unwrap();
        assert!(two.is_err(), "which one?");
        assert_eq!((&one.id[..], &one.secret[..]), (ID, "s"));
        assert_eq!(format!("{one:?}"), "Client(..)", "never printed");
        for n in 0..9 {
            let b: Vec<u8> = (0..n).map(|k| k * 6 + 200).collect();
            assert_eq!(from_base64url(&base64url(&b)).unwrap(), b);
        }
    }
}
