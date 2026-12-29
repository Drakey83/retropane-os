//! The PC's end of the home network's link ([`rp_hublink::near`]): the
//! X51v's call answered, and its connections unsealed into this server's own
//! port, so everything behind it is the one server whichever way the X51v
//! came.
//!
//! Rule 0. A home server announces itself all the time and opens its port to
//! whatever asks; ours is silent until called, answers with proof and no
//! name, and takes nothing from the network that isn't sealed under the
//! dock's key (a request in the clear is refused unless it came from this
//! PC: Tailscale's own end of its tunnel).

use std::io::{Read, Write};
use std::net::{Shutdown, TcpStream, UdpSocket};
use std::time::{Duration, Instant};

use rp_hublink::near::{self, FRAME, HELLO, HI, NONCE, OVER};

/// Calls answered until the socket fails for good (`port`: the server's).
pub fn answer_calls(socket: &UdpSocket, key: &str, port: u16) {
    let mut b = [0u8; 64];
    let mut failed = 0;
    while failed < 100 {
        // (Windows reports an earlier answer nobody took as an error here)
        let Ok((n, from)) = socket.recv_from(&mut b) else {
            failed += 1;
            continue;
        };
        failed = 0;
        if let Some(a) = near::answer(key.as_bytes(), &b[..n], port) {
            let _ = socket.send_to(&a, from);
        }
    }
}

/// Whether a connection's first bytes are the X51v's on this network.
#[must_use]
pub fn is_hello(b: &[u8]) -> bool {
    b.starts_with(HI)
}

/// Connection `conn`, whose first bytes are `first`, unsealed into a new
/// connection to this server, and back, until either ends. The key is shown
/// by `until`, and `proved` told then.
///
/// # Errors
/// It ended before it was set up.
pub fn run(
    mut conn: TcpStream,
    first: &[u8],
    key: &str,
    until: Instant,
    proved: &dyn Fn(),
) -> Result<(), String> {
    let e = |e: std::io::Error| e.to_string();
    let mut hi = [0u8; HELLO];
    let n = first.len();
    if n > HELLO {
        return Err("more than a hello".into());
    }
    hi[..n].copy_from_slice(first);
    exact(&mut conn, &mut hi[n..], Some(until))?;
    let (mut x51v, mut pc) = ([0u8; NONCE], [0u8; NONCE]);
    x51v.copy_from_slice(&hi[6..]);
    super::random::fill(&mut pc)?;
    let (mut up, mut down) = near::ways(key.as_bytes(), &x51v, &pc);
    // (a first frame that opens is the key proven; until then nothing of
    // the server behind is spent on it)
    let mut f = [0u8; FRAME + OVER];
    conn.write_all(&pc).map_err(e)?;
    let n = frame(&mut conn, &mut up, &mut f, Some(until))?;
    proved();
    let port = conn.local_addr().map_err(e)?.port();
    let mut own = TcpStream::connect(("127.0.0.1", port)).map_err(e)?;
    own.write_all(&f[2..2 + n]).map_err(e)?;
    for c in [&conn, &own] {
        let _ = c.set_nodelay(true);
        c.set_read_timeout(None).map_err(e)?;
        // (a link that takes nothing for this long is dead)
        c.set_write_timeout(Some(Duration::from_secs(10)))
            .map_err(e)?;
    }
    let (mut conn2, mut own2) = (conn.try_clone().map_err(e)?, own.try_clone().map_err(e)?);
    let over = |a: &TcpStream, b: &TcpStream| {
        let _ = a.shutdown(Shutdown::Both);
        let _ = b.shutdown(Shutdown::Both);
    };
    std::thread::scope(|all| {
        all.spawn(|| {
            let mut f = [0u8; FRAME + OVER];
            while let Ok(n) = frame(&mut conn2, &mut up, &mut f, None) {
                if own2.write_all(&f[2..2 + n]).is_err() {
                    break;
                }
            }
            over(&conn2, &own2);
        });
        while let Ok(n @ 1..) = own.read(&mut f[2..2 + FRAME]) {
            let n = down.seal(&mut f, n);
            if conn.write_all(&f[..n]).is_err() {
                break;
            }
        }
        over(&conn, &own);
    });
    Ok(())
}

/// `b` filled from `c`, by `until` if there is one.
fn exact(c: &mut TcpStream, mut b: &mut [u8], until: Option<Instant>) -> Result<(), String> {
    let Some(until) = until else {
        return c.read_exact(b).map_err(|e| e.to_string());
    };
    while !b.is_empty() {
        match super::serve::read_by(c, b, until)? {
            0 => return Err("it left".into()),
            n => b = &mut b[n..],
        }
    }
    Ok(())
}

/// The next frame of `c` into `f`, opened: how long it is, from `f[2]`.
fn frame(
    c: &mut TcpStream,
    up: &mut near::Way,
    f: &mut [u8],
    until: Option<Instant>,
) -> Result<usize, String> {
    exact(c, &mut f[..2], until)?;
    let n = near::length([f[0], f[1]]).ok_or("not a frame")?;
    exact(c, &mut f[2..2 + n], until)?;
    if !up.open(&mut f[..2 + n]) {
        return Err("a frame that isn't the X51v's".into());
    }
    Ok(n - 16)
}
