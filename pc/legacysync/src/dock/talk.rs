//! The dock's conversation, PC's side: a question a line, its answer sent
//! back (docs/design/weather-settings-build.md "The dock link, version 2").
//!
//! Rule 0. The developer's relay (`cargo xtask net`) answers one question
//! after another on one thread: a slow server held everything behind it,
//! and an answer that came after the X51v had given up (20 s) was read as
//! the next question's. Ours never sends a late answer: what the internet
//! is asked for is fetched beside the conversation, refused in time when it
//! isn't there, and kept, so the X51v's second ask finds it ready.

use std::collections::HashMap;
use std::io;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, RecvTimeoutError, channel};
use std::time::{Duration, Instant};

use super::pipe::{Far, Pipes};

/// The dock's cable, or anything that carries the same bytes.
pub trait Port {
    /// The next bytes, waited for up to `ms`: how many (0: none came).
    ///
    /// # Errors
    /// The port is gone.
    fn read(&mut self, buf: &mut [u8], ms: u32) -> io::Result<usize>;
    /// `b`, whole.
    ///
    /// # Errors
    /// The port is gone, or took nothing for seconds.
    fn write_all(&mut self, b: &[u8]) -> io::Result<()>;
}

/// What an answer is: its bytes, or the status it is refused with.
pub type Answer = Result<Vec<u8>, u16>;

/// Who answers.
pub trait Asked: Send + Sync + 'static {
    /// The answer to `line` (without its `RPNET `) and the body sent after
    /// it. Slow ones are called on a thread of their own.
    fn answer(&self, line: &str, body: &[u8]) -> Answer;
    /// The PC's time: UTC seconds and the minutes it is east.
    fn time(&self) -> (i64, i32);
}

/// Why the conversation ended.
#[derive(Debug, PartialEq, Eq)]
pub enum End {
    /// The cable is out, or the image that ran is gone.
    Gone(String),
    /// The loader answers on this port: it is a developer's now.
    Loader,
    /// A developer's program asked for the port.
    Aside,
    /// Nothing was asked for [`QUIET`]: no OS of ours is behind the port.
    Quiet,
}

/// The X51v waits this long for an answer (`NET_TIMEOUT_MS`), and nothing
/// is sent past it.
const GIVES_UP: Duration = Duration::from_secs(20);
/// An answer is waited for this long, then refused: well inside the
/// X51v's own wait, the way back counted.
const WAIT: Duration = Duration::from_secs(15);
/// The X51v asks at least every 1.5 s (its ping): silent this long, the
/// port is let go, for whatever else a developer runs there.
const QUIET: Duration = Duration::from_secs(8);
/// An answer that came after its question was refused is kept this long.
const KEPT: Duration = Duration::from_secs(120);
/// The longest line taken (the X51v's is 96).
const LINE: usize = 512;
/// The longest body taken (an export: 4 MB).
pub const BODY: usize = 4_000_000;
/// How often [`Talk::aside`] and a waiting [`Talk::command`] are looked at.
const LOOK: Duration = Duration::from_millis(250);

/// The conversation's parts.
pub struct Talk<'a> {
    /// Who answers.
    pub asked: Arc<dyn Asked>,
    /// Whether the port is wanted by a developer's program.
    pub aside: &'a dyn Fn() -> bool,
    /// A line for the X51v between answers (a developer's "back to the
    /// loader"), if one waits; taken by asking.
    pub command: &'a dyn Fn() -> Option<Vec<u8>>,
    /// The X51v was heard (each question; a ping is one).
    pub heard: &'a dyn Fn(),
    /// Where its own connections go.
    pub far: &'a dyn Far,
    /// How long an answer is waited for ([`Talk::WAIT`]).
    pub wait: Duration,
}

impl Talk<'_> {
    /// What `wait` is but in a test.
    pub const WAIT: Duration = WAIT;
}

/// The bytes come but not yet used.
struct Inbox<'p> {
    port: &'p mut dyn Port,
    held: Vec<u8>,
}

impl Inbox<'_> {
    fn more(&mut self, ms: u32) -> Result<bool, End> {
        let mut b = [0u8; 4096];
        match self.port.read(&mut b, ms) {
            Ok(n) => {
                self.held.extend_from_slice(&b[..n]);
                Ok(n > 0)
            }
            Err(e) => Err(End::Gone(e.to_string())),
        }
    }

    /// A line, if one is whole; anything past [`LINE`] with none is noise.
    fn line(&mut self) -> Option<String> {
        if let Some(n) = self.held.iter().position(|&b| b == b'\n') {
            let l: Vec<u8> = self.held.drain(..=n).collect();
            return Some(String::from_utf8_lossy(&l).trim().to_string());
        }
        if self.held.len() > LINE {
            self.held.clear();
        }
        None
    }

    /// The next `n` bytes; `None` if they stopped coming for 5 s. Past
    /// `most` they are read and dropped, so the port stays in step.
    fn body(&mut self, n: usize, most: usize) -> Result<Option<Vec<u8>>, End> {
        let mut got = Vec::with_capacity(n.min(most));
        let mut left = n;
        let mut last = Instant::now();
        while left > 0 {
            let k = left.min(self.held.len());
            if k > 0 {
                if got.len() < most {
                    got.extend_from_slice(&self.held[..k]);
                }
                self.held.drain(..k);
                left -= k;
                last = Instant::now();
            } else if !self.more(250)? && last.elapsed() > Duration::from_secs(5) {
                return Ok(None);
            }
        }
        Ok(Some(got))
    }
}

/// How many bytes follow a question's line.
fn body_of(w: &[&str]) -> usize {
    let n = |i: usize| w.get(i).and_then(|s| s.parse::<usize>().ok()).unwrap_or(0);
    match (w[0], w.get(1).copied()) {
        ("SAVE" | "COVER" | "PUT", _) => n(1),
        // OPEN's number is a port; DIAL's too, then its host's length
        ("PIPE" | "PIPE2", Some("OPEN")) => 0,
        ("PIPE" | "PIPE2", Some("DIAL")) => n(3),
        ("PIPE" | "PIPE2", _) => n(2),
        _ => 0,
    }
}

/// Speaks with the X51v on `port` until it ends.
pub fn talk(port: &mut dyn Port, t: &Talk<'_>) -> End {
    match run(port, t) {
        Err(e) => e,
    }
}

type Late = HashMap<(String, Vec<u8>), (Instant, Receiver<Answer>)>;

fn run(port: &mut dyn Port, t: &Talk<'_>) -> Result<std::convert::Infallible, End> {
    let gone = |e: io::Error| End::Gone(e.to_string());
    let mut inbox = Inbox {
        port,
        held: Vec::new(),
    };
    let mut pipes = Pipes::new(t.far);
    let mut late: Late = HashMap::new();
    let mut looked = Instant::now();
    let mut asked = Instant::now();
    loop {
        let mut command = None;
        if looked.elapsed() >= LOOK {
            looked = Instant::now();
            if (t.aside)() {
                return Err(End::Aside);
            }
            command = (t.command)();
        }
        let Some(line) = inbox.line() else {
            if let Some(c) = command {
                inbox.port.write_all(&c).map_err(gone)?;
            }
            inbox.more(LOOK.as_millis() as u32)?;
            if asked.elapsed() > QUIET {
                return Err(End::Quiet);
            }
            continue;
        };
        let since = Instant::now();
        if line == "RPL LOG" || line.starts_with("RPLOAD1") {
            return Err(End::Loader);
        }
        // (the image's own words can stand before it with no line's end)
        let Some((_, line)) = line.split_once("RPNET ") else {
            // (its command isn't lost with a line that asks nothing)
            if let Some(c) = command {
                inbox.port.write_all(&c).map_err(gone)?;
            }
            continue;
        };
        (t.heard)();
        asked = Instant::now();
        let w: Vec<&str> = line.split(' ').collect();
        let n = body_of(&w);
        let body = inbox.body(n, BODY)?;
        // (R1037: the X51v takes it in place of an answer's first line)
        if let Some(c) = command {
            inbox.port.write_all(&c).map_err(gone)?;
            continue;
        }
        if w[0] == "PING" {
            let (utc, east) = t.asked.time();
            let a = format!("RPNET 200 0 {utc} {east}\n");
            inbox.port.write_all(a.as_bytes()).map_err(gone)?;
            continue;
        }
        let answer = match body {
            None => Err(408),
            Some(_) if n > BODY => Err(413),
            Some(b) if w[0].starts_with("PIPE") => pipes.answer(&w, &b, t.wait),
            Some(b) => fetched(t, line, b, &mut late),
        };
        if since.elapsed() >= GIVES_UP {
            continue;
        }
        let a = match answer {
            Ok(b) => {
                let mut a = format!("RPNET 200 {}\n", b.len()).into_bytes();
                a.extend_from_slice(&b);
                a
            }
            Err(code) => format!("RPNET {code} 0\n").into_bytes(),
        };
        inbox.port.write_all(&a).map_err(gone)?;
        asked = Instant::now();
    }
}

/// `line` answered beside the conversation, refused past `t.wait`; what
/// comes after is kept for the same question asked again.
fn fetched(t: &Talk<'_>, line: &str, body: Vec<u8>, late: &mut Late) -> Answer {
    late.retain(|_, (at, _)| at.elapsed() < KEPT);
    let key = (line.to_string(), body);
    let (at, rx) = late.remove(&key).unwrap_or_else(|| {
        let (tx, rx) = channel();
        let (asked, (line, body)) = (t.asked.clone(), key.clone());
        std::thread::spawn(move || {
            let _ = tx.send(asked.answer(&line, &body));
        });
        (Instant::now(), rx)
    });
    match rx.recv_timeout(t.wait) {
        Ok(a) => a,
        Err(RecvTimeoutError::Timeout) => {
            late.insert(key, (at, rx));
            Err(504)
        }
        Err(RecvTimeoutError::Disconnected) => Err(500),
    }
}
