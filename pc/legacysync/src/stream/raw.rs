//! The link's plain streams ([`rp_hublink::raw`]): bytes both ways for one
//! thing named in the address, the speed test the first (R1165).

use std::io::{Read, Write};
use std::net::{Shutdown, TcpStream};
use std::sync::mpsc::RecvTimeoutError;
use std::time::{Duration, Instant};

use rp_hublink::raw::{Came, PIECE, TO, Way, piece};

/// A piece sent this often when nothing else goes down: the X51v takes a
/// connection it hears nothing on for 15 s for a dead one, as a station's.
const ALIVE: Duration = Duration::from_secs(5);
/// What a stream begins with.
const HEAD: &[u8] = b"HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n";
/// Pieces sent in one write.
const BATCH: u32 = 8;

/// The stream a request's `head` names, if it names one.
#[must_use]
pub fn to(head: &[u8]) -> Option<&str> {
    let line = std::str::from_utf8(head.split(|&b| b == b'\r').next()?).ok()?;
    let target = line.split(' ').nth(1)?;
    Some(target.split_once(TO)?.1)
}

/// `conn` given to the stream `to`, `rest` the bytes that came with its
/// request (its key is checked already).
///
/// # Errors
/// No such stream, or the connection failed as it began.
pub fn run(
    mut conn: TcpStream,
    rest: &[u8],
    to: &str,
    hub: &dyn super::link::Hub,
) -> Result<(), String> {
    if to == rp_hublink::screen::NAME {
        conn.write_all(HEAD).map_err(|e| e.to_string())?;
        hub.screen(conn, rest);
        return Ok(());
    }
    let Some(way) = Way::of(to) else {
        let _ = conn.write_all(b"HTTP/1.0 404 Not Found\r\nContent-Length: 0\r\n\r\n");
        return Err(format!("no stream {to}"));
    };
    let line = speed(conn, rest, way).map_err(|e| e.to_string())?;
    hub.said(&line);
    Ok(())
}

/// The speed test's end here, until the X51v closes: what it saw, in words.
fn speed(mut conn: TcpStream, rest: &[u8], way: Way) -> std::io::Result<String> {
    conn.write_all(HEAD)?;
    let _ = conn.set_nodelay(true);
    // (a link that takes or gives nothing for this long is dead)
    conn.set_write_timeout(Some(Duration::from_secs(10)))?;
    conn.set_read_timeout(way.up().then_some(Duration::from_secs(20)))?;
    let from = Instant::now();
    let ms = || from.elapsed().as_millis() as u64;
    let mut up = conn.try_clone()?;
    let mut came = Came::new();
    let mut sent = 0u64;
    let mut end = "the X51v closed it".to_string();
    let (over, gone) = std::sync::mpsc::channel::<()>();
    std::thread::scope(|all| {
        let came = &mut came;
        all.spawn(move || {
            came.take(rest, ms());
            let mut b = [0u8; 4096];
            while let Ok(n @ 1..) = up.read(&mut b) {
                came.take(&b[..n], ms());
            }
            // (the sender below ends with it)
            let _ = up.shutdown(Shutdown::Both);
            drop(over);
        });
        let mut n = 0u32;
        let batch = if way.down() { BATCH } else { 1 };
        // (nothing to send: until the X51v goes, a piece now and then)
        while way.down() || gone.recv_timeout(ALIVE) == Err(RecvTimeoutError::Timeout) {
            let b: Vec<u8> = (n..n + batch).flat_map(piece).collect();
            if let Err(e) = conn.write_all(&b) {
                // (which it was tells a dead link from one let go)
                end = format!("ended by {:?} at {} ms", e.kind(), ms());
                break;
            }
            n += batch;
            sent = u64::from(n) * PIECE as u64;
        }
        if way.down() {
            let _ = conn.shutdown(Shutdown::Both);
        }
    });
    let all = ms();
    Ok(format!(
        "{}: {} B came in {all} ms, {} B/s, longest gap {} ms, {}; {sent} B given to the link; {end}",
        way.name(),
        came.bytes,
        came.rate(all),
        came.gap,
        if came.wrong {
            "PIECES LOST"
        } else {
            "all in order"
        },
    ))
}
