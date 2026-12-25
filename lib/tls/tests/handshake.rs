//! TLS 1.3 handshakes with OpenSSL's server, the client on rp-tls's
//! provider (K12b, R642): a fresh ECDSA P-256 CA and two server keys under
//! it (ECDSA P-256 and RSA 2048), made by OpenSSL for each run so nothing
//! in the tree expires; and a chain under a root the client doesn't trust,
//! refused.
//!
//! OpenSSL is found on the PATH, or in Git for Windows' folder (the
//! owner's PC); without it the test fails saying so, never passes quietly.

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use rustls::pki_types::CertificateDer;
use rustls::pki_types::pem::PemObject;

fn openssl() -> PathBuf {
    for p in [
        PathBuf::from("openssl"),
        PathBuf::from("C:/Program Files/Git/mingw64/bin/openssl.exe"),
        PathBuf::from("C:/Program Files/Git/usr/bin/openssl.exe"),
    ] {
        if Command::new(&p)
            .arg("version")
            .output()
            .is_ok_and(|o| o.status.success())
        {
            return p;
        }
    }
    panic!(
        "OpenSSL not found (on the PATH or in Git for Windows): the handshake test needs its s_server"
    );
}

fn run(dir: &Path, args: &[&str]) {
    let out = Command::new(openssl())
        .current_dir(dir)
        .args(args)
        .env("MSYS2_ARG_CONV_EXCL", "*")
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "openssl {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
}

/// A fresh CA and the two servers' keys and certificates in a new folder.
fn certs() -> PathBuf {
    // a counter as well as the clock: two tests starting at once got one
    // folder, and the first done deleted it under the other (CI on the
    // owner's PC, 2026-12-19: "ca.pem" not found)
    static N: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("rp-tls-{}-{n}-{}", std::process::id(), nanos()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("ext.cnf"),
        "subjectAltName=DNS:localhost\nbasicConstraints=CA:FALSE\nkeyUsage=digitalSignature,keyEncipherment\nextendedKeyUsage=serverAuth\n",
    )
    .unwrap();
    run(
        &dir,
        &[
            "ecparam",
            "-name",
            "prime256v1",
            "-genkey",
            "-noout",
            "-out",
            "ca.key",
        ],
    );
    run(
        &dir,
        &[
            "req",
            "-x509",
            "-new",
            "-key",
            "ca.key",
            "-sha256",
            "-days",
            "2",
            "-subj",
            "/CN=rp-tls test CA",
            "-addext",
            "basicConstraints=critical,CA:TRUE",
            "-addext",
            "keyUsage=critical,keyCertSign",
            "-out",
            "ca.pem",
        ],
    );
    run(
        &dir,
        &[
            "ecparam",
            "-name",
            "prime256v1",
            "-genkey",
            "-noout",
            "-out",
            "ec.key",
        ],
    );
    run(&dir, &["genrsa", "-out", "rsa.key", "2048"]);
    for k in ["ec", "rsa"] {
        run(
            &dir,
            &[
                "req",
                "-new",
                "-key",
                &format!("{k}.key"),
                "-subj",
                "/CN=localhost",
                "-out",
                &format!("{k}.csr"),
            ],
        );
        run(
            &dir,
            &[
                "x509",
                "-req",
                "-in",
                &format!("{k}.csr"),
                "-CA",
                "ca.pem",
                "-CAkey",
                "ca.key",
                "-CAcreateserial",
                "-days",
                "2",
                "-sha256",
                "-extfile",
                "ext.cnf",
                "-out",
                &format!("{k}.pem"),
            ],
        );
    }
    dir
}

fn nanos() -> u128 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos()
}

/// The test's generator: rp-crypto's, seeded from the clock and process
/// (the device seeds it from its noise pool).
struct TestRandom(Mutex<rp_crypto::drbg::Generator>);

impl std::fmt::Debug for TestRandom {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("TestRandom")
    }
}

impl rustls::crypto::SecureRandom for TestRandom {
    fn fill(&self, buf: &mut [u8]) -> Result<(), rustls::crypto::GetRandomFailed> {
        self.0.lock().unwrap().fill(buf);
        Ok(())
    }
}

fn random() -> &'static TestRandom {
    let seed = rp_crypto::Sha256::digest(
        &[
            &nanos().to_le_bytes()[..],
            &std::process::id().to_le_bytes(),
        ]
        .concat(),
    );
    Box::leak(Box::new(TestRandom(Mutex::new(
        rp_crypto::drbg::Generator::new(seed),
    ))))
}

struct Server(Child);

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// A free port on the loopback.
fn port() -> u16 {
    TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port()
}

/// OpenSSL's TLS 1.3 server with `kind`'s key, ChaCha20-Poly1305 and X25519
/// only, once it accepts.
fn server(dir: &Path, kind: &str) -> (Server, u16) {
    server_with(
        dir,
        kind,
        &[
            "-tls1_3",
            "-ciphersuites",
            "TLS_CHACHA20_POLY1305_SHA256",
            "-groups",
            "X25519",
        ],
    )
}

/// openssl's server on `kind`'s certificate, speaking only what `only`
/// allows.
fn server_with(dir: &Path, kind: &str, only: &[&str]) -> (Server, u16) {
    let port = port();
    let child = Command::new(openssl())
        .current_dir(dir)
        .args(["s_server", "-quiet", "-www"])
        .args(only)
        .args(["-accept", &format!("127.0.0.1:{port}")])
        .args([
            "-cert",
            &format!("{kind}.pem"),
            "-key",
            &format!("{kind}.key"),
        ])
        .env("MSYS2_ARG_CONV_EXCL", "*")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let s = Server(child);
    // Up to 30 s: CI runs on the owner's PC at low priority, where
    // openssl took more than 5 s to listen beside the workspace's other
    // tests (2026-12-19); it costs only the time openssl actually takes.
    for _ in 0..600 {
        if TcpStream::connect(("127.0.0.1", port)).is_ok() {
            return (s, port);
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    panic!("openssl s_server never accepted on {port}");
}

fn client(root_pem: &Path) -> Arc<rustls::ClientConfig> {
    let mut roots = rustls::RootCertStore::empty();
    for c in CertificateDer::pem_file_iter(root_pem).unwrap() {
        roots.add(c.unwrap()).unwrap();
    }
    Arc::new(
        rustls::ClientConfig::builder_with_provider(Arc::new(rp_tls::provider(random())))
            .with_protocol_versions(&[&rustls::version::TLS13])
            .unwrap()
            .with_root_certificates(roots)
            .with_no_client_auth(),
    )
}

/// `GET /` over TLS: the page, or the error.
fn get(config: Arc<rustls::ClientConfig>, port: u16) -> Result<String, std::io::Error> {
    let mut conn = rustls::ClientConnection::new(config, "localhost".try_into().unwrap()).unwrap();
    let mut sock = TcpStream::connect(("127.0.0.1", port)).unwrap();
    sock.set_read_timeout(Some(Duration::from_secs(10)))
        .unwrap();
    let mut tls = rustls::Stream::new(&mut conn, &mut sock);
    tls.write_all(b"GET / HTTP/1.0\r\n\r\n")?;
    let mut out = Vec::new();
    match tls.read_to_end(&mut out) {
        Ok(_) => {}
        // s_server -www closes without close_notify
        Err(e) if e.kind() == std::io::ErrorKind::UnexpectedEof && !out.is_empty() => {}
        Err(e) => return Err(e),
    }
    Ok(String::from_utf8_lossy(&out).into_owned())
}

#[test]
fn a_handshake_with_openssl_under_an_ecdsa_ca_with_an_ecdsa_and_an_rsa_server_key() {
    let dir = certs();
    for kind in ["ec", "rsa"] {
        let (_s, port) = server(&dir, kind);
        let page = get(client(&dir.join("ca.pem")), port).unwrap();
        assert!(
            page.starts_with("HTTP/1.0 200 ok"),
            "{kind}: {}",
            &page[..page.len().min(200)]
        );
        assert!(
            page.contains("TLS_CHACHA20_POLY1305_SHA256"),
            "{kind}: the suite"
        );
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_chain_under_a_root_the_client_does_not_trust_is_refused() {
    let dir = certs();
    let (_s, port) = server(&dir, "ec");
    // the RSA server's own certificate as the only root: not the CA
    assert!(get(client(&dir.join("rsa.pem")), port).is_err());
    let _ = std::fs::remove_dir_all(&dir);
}

#[derive(Debug)]
struct Clock(u64);

impl rustls::time_provider::TimeProvider for Clock {
    fn current_time(&self) -> Option<rustls::pki_types::UnixTime> {
        Some(rustls::pki_types::UnixTime::since_unix_epoch(
            Duration::from_secs(self.0),
        ))
    }
}

/// The device's connection ([`rp_tls::client`]) over a socket, its bytes
/// moved at most `step` at a time: the page.
fn get_unbuffered(
    root: &[u8],
    host: &str,
    at: u64,
    port: u16,
    step: usize,
) -> Result<Vec<u8>, rp_tls::client::Fault> {
    use rp_tls::client::{Bufs, Client, config};
    let c = config(random(), Arc::new(Clock(at)), &[root]).unwrap();
    let mut b = Box::new(Bufs::new());
    let mut t = Client::new(c, host, &mut b)?;
    let mut sock = TcpStream::connect(("127.0.0.1", port)).unwrap();
    sock.set_read_timeout(Some(Duration::from_secs(10)))
        .unwrap();
    let (mut asked, mut out, mut part) = (false, Vec::new(), vec![0u8; 700]);
    loop {
        let n = t.to_send().len().min(step);
        if n > 0 {
            sock.write_all(&t.to_send()[..n]).unwrap();
            t.sent(n);
            continue;
        }
        if t.up() && !asked {
            asked = t.write(b"GET / HTTP/1.0\r\n\r\n")?;
            continue;
        }
        let n = t.read(&mut part)?;
        out.extend_from_slice(&part[..n]);
        if n > 0 {
            continue;
        }
        if t.closed() {
            return Ok(out);
        }
        let room = t.room();
        let k = room.len().min(step);
        assert!(k > 0, "a full buffer and nothing to read");
        let got = sock.read(&mut room[..k]).unwrap_or(0);
        if got == 0 {
            return Ok(out);
        }
        t.received(got)?;
    }
}

fn now() -> u64 {
    (nanos() / 1_000_000_000) as u64
}

fn der(pem: &Path) -> Vec<u8> {
    CertificateDer::from_pem_file(pem).unwrap().to_vec()
}

#[test]
fn the_devices_connection_gets_the_same_page_whatever_the_pieces() {
    let dir = certs();
    let ca = der(&dir.join("ca.pem"));
    for kind in ["ec", "rsa"] {
        let (_s, port) = server(&dir, kind);
        for step in [1, 7, 536, 1460, 20_000] {
            let page = get_unbuffered(&ca, "localhost", now(), port, step).unwrap();
            let page = String::from_utf8_lossy(&page);
            assert!(page.starts_with("HTTP/1.0 200 ok"), "{kind} {step}");
            assert!(page.trim_end().ends_with("</HTML>"), "{kind} {step}: whole");
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// TLS 1.3 with each suite offered as the only one the server takes.
#[test]
fn the_devices_connection_speaks_tls_1_3_each_suite() {
    let dir = certs();
    let ca = der(&dir.join("ca.pem"));
    for suite in ["TLS_CHACHA20_POLY1305_SHA256", "TLS_AES_128_GCM_SHA256"] {
        for kind in ["ec", "rsa"] {
            let (_s, port) = server_with(&dir, kind, &["-tls1_3", "-ciphersuites", suite]);
            for step in [1, 20_000] {
                let page = get_unbuffered(&ca, "localhost", now(), port, step).unwrap();
                let page = String::from_utf8_lossy(&page);
                assert!(page.starts_with("HTTP/1.0 200 ok"), "{suite} {kind} {step}");
                assert!(page.contains(suite), "{suite} {kind}: the suite asked");
            }
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// R1056: TLS 1.2 by the device's own client, each suite and group it
/// offers, as the one the server allows: ChaCha20 and AES-128-GCM records
/// under ECDSA and RSA certificates, P-256 and X25519 exchanges.
#[test]
fn the_devices_connection_speaks_tls_1_2_each_suite_and_group() {
    let dir = certs();
    let ca = der(&dir.join("ca.pem"));
    for (kind, cipher) in [
        ("ec", "ECDHE-ECDSA-CHACHA20-POLY1305"),
        ("ec", "ECDHE-ECDSA-AES128-GCM-SHA256"),
        ("rsa", "ECDHE-RSA-CHACHA20-POLY1305"),
        ("rsa", "ECDHE-RSA-AES128-GCM-SHA256"),
    ] {
        for group in ["P-256", "X25519"] {
            let (_s, port) = server_with(
                &dir,
                kind,
                &["-tls1_2", "-cipher", cipher, "-groups", group],
            );
            // a record at a time and the whole page at once
            for step in [1, 20_000] {
                let page = get_unbuffered(&ca, "localhost", now(), port, step).unwrap();
                let page = String::from_utf8_lossy(&page);
                assert!(
                    page.starts_with("HTTP/1.0 200 ok"),
                    "{cipher} {group} {step}"
                );
                assert!(page.contains(cipher), "{cipher} {group}: the suite asked");
            }
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_devices_connection_refuses_another_name_signer_or_date() {
    use rp_tls::client::{Fault, ROOTS};
    let dir = certs();
    let ca = der(&dir.join("ca.pem"));
    let (_s, port) = server(&dir, "ec");
    let get = |root: &[u8], host, at| get_unbuffered(root, host, at, port, 1460);
    assert!(get(&ca, "localhost", now()).is_ok());
    assert_eq!(get(&ca, "example.org", now()), Err(Fault::Untrusted));
    assert_eq!(get(ROOTS[0], "localhost", now()), Err(Fault::Untrusted));
    let ten_years = 10 * 365 * 86_400;
    assert_eq!(
        get(&ca, "localhost", now() + ten_years),
        Err(Fault::Untrusted)
    );
    assert_eq!(get(&ca, "localhost", 0), Err(Fault::Untrusted));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_roots_are_lets_encrypts_own() {
    let hex = |d: [u8; 32]| d.iter().map(|b| format!("{b:02x}")).collect::<String>();
    let [x1, x2] = rp_tls::client::ROOTS.map(|r| hex(rp_crypto::Sha256::digest(r)));
    assert_eq!(
        x1,
        "96bcec06264976f37460779acf28c5a7cfe8a3c0aae11a8ffcee05c0bddf08c6"
    );
    assert_eq!(
        x2,
        "69729b8e15a86efc177a57afb7171dfc64add28c2fca8cf1507e34453ccb1470"
    );
}

/// The relay shared by two host threads.
#[derive(Clone)]
struct Shared(Arc<(Mutex<rp_tls::relay::Relay>, std::sync::Condvar, Mutex<bool>)>);

impl rp_tls::relay::Share for Shared {
    fn with<R>(&self, f: impl FnOnce(&mut rp_tls::relay::Relay) -> R) -> R {
        f(&mut self.0.0.lock().unwrap())
    }
    fn wake(&self) {
        *self.0.2.lock().unwrap() = true;
        self.0.1.notify_one();
    }
}

impl Shared {
    fn rest(&self) {
        let g = self.0.2.lock().unwrap();
        let (mut g, _) = self
            .0
            .1
            .wait_timeout_while(g, Duration::from_millis(50), |w| !*w)
            .unwrap();
        *g = false;
    }
}

/// What a request from the program reaches: the relay, the program's
/// mail and the answering side (one worker thread's).
type Asked = (
    Shared,
    &'static std::cell::RefCell<rp_tls::call::Mail>,
    rp_tls::call::Answering,
);

thread_local! {
    static ASKED: std::cell::RefCell<Option<Asked>> = const { std::cell::RefCell::new(None) };
}

/// The worker thread's side of a request (as the X51v's shell answers the
/// program's system call).
fn ask(op: u32, a: u32, b: u32, c: u32) -> u32 {
    ASKED.with(|x| {
        let mut x = x.borrow_mut();
        let (share, mail, answering) = x.as_mut().expect("a worker's requests");
        let share = share.clone();
        answering.answer(&share, None, &mut mail.borrow_mut()[..], op, [a, b, c])
    })
}

fn fresh(s: [u8; 32]) {
    assert_eq!(s, [9; 32]);
}

/// The music loop's side and the worker's on two threads, one connection
/// after another: pages whole, a wrong signer said, a drop mid-handshake
/// and the next connection none the worse.
#[test]
fn a_worker_does_the_arithmetic_and_the_caller_only_moves_bytes() {
    caller_and_worker(false);
}

/// The same with the worker as the X51v runs it, a program of its own
/// (os-slim F6): called once a pass, every touch of the relay a request
/// its thread answers, the bytes through the program's own mail.
#[test]
fn a_worker_as_a_program_does_the_same() {
    caller_and_worker(true);
}

fn caller_and_worker(through_requests: bool) {
    use rp_tls::client::{Bufs, Fault, config};
    use rp_tls::relay::{End, Relay, serve};
    let dir = certs();
    let ca = der(&dir.join("ca.pem"));
    let (_s, good) = server(&dir, "ec");
    let (_t, rsa) = server(&dir, "rsa");
    let share = Shared(Arc::new((
        Mutex::new(Relay::new()),
        std::sync::Condvar::new(),
        Mutex::new(false),
    )));
    let done = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let worker = {
        let (share, done) = (share.clone(), done.clone());
        std::thread::spawn(move || {
            if through_requests {
                let mail: &'static _ = Box::leak(Box::new(std::cell::RefCell::new(
                    [0u8; rp_tls::call::mail::LEN],
                )));
                ASKED.with(|x| {
                    *x.borrow_mut() = Some((share.clone(), mail, rp_tls::call::Answering::new()));
                });
                let roots: &'static [&'static [u8]] = Box::leak(Box::new([&*ca.leak()]));
                let time = Arc::new(Clock(now()));
                let mut p = rp_tls::call::Program::new(mail, ask, random(), time, roots, fresh);
                while !done.load(std::sync::atomic::Ordering::Relaxed) {
                    if p.pass(|| 0) != rp_tls::call::MOVED {
                        share.rest();
                    }
                }
                return;
            }
            let c = config(random(), Arc::new(Clock(now())), &[&ca]).unwrap();
            let mut b = Box::new(Bufs::new());
            while !done.load(std::sync::atomic::Ordering::Relaxed) {
                serve(&share, &c, &mut b, fresh, || share.rest());
                share.rest();
            }
        })
    };
    let mut e = End::new(share);
    let mut page = |host: &str, port: u16, stop_at: usize| -> Result<Vec<u8>, Fault> {
        assert!(e.start(host, [9; 32]));
        let mut sock = TcpStream::connect(("127.0.0.1", port)).unwrap();
        sock.set_read_timeout(Some(Duration::from_millis(2)))
            .unwrap();
        let (mut asked, mut out, mut part) = (false, Vec::new(), [0u8; 700]);
        let (mut shut, mut got) = (0, 0);
        let t0 = std::time::Instant::now();
        loop {
            assert!(
                t0.elapsed().as_secs() < 20,
                "{host}: asked {asked}, {} out, {got} in, shut {shut}",
                out.len()
            );
            let n = e.to_send().len();
            if n > 0 {
                sock.write_all(e.to_send()).unwrap();
                e.sent(n);
            }
            if !asked {
                asked = e.write(b"GET / HTTP/1.0\r\n\r\n")?;
            }
            let n = e.read(&mut part)?;
            out.extend_from_slice(&part[..n]);
            let room = e.room();
            if !room.is_empty() {
                match sock.read(room) {
                    Ok(0) => shut += 1,
                    Ok(n) => {
                        got += n;
                        e.received(n)?;
                    }
                    Err(_) => {}
                }
            }
            if got > stop_at || (out.trim_ascii_end().ends_with(b"</HTML>")) || shut > 5_000 {
                e.stop();
                return Ok(out);
            }
        }
    };
    let whole =
        |p: &[u8]| p.starts_with(b"HTTP/1.0 200 ok") && p.trim_ascii_end().ends_with(b"</HTML>");
    for _ in 0..3 {
        assert!(whole(&page("localhost", good, usize::MAX).unwrap()));
        assert!(whole(&page("localhost", rsa, usize::MAX).unwrap()));
        assert_eq!(page("example.org", good, usize::MAX), Err(Fault::Untrusted));
        assert_eq!(page("localhost", good, 10).unwrap(), b"");
        assert_eq!(page("not a name!", good, usize::MAX), Err(Fault::Broken));
    }
    done.store(true, std::sync::atomic::Ordering::Relaxed);
    worker.join().unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

/// Real stations over the internet, by the device's own client and its own
/// roots: three signed by Let's Encrypt (its 2026 families, EC and RSA) and
/// one by another public authority (R1056: Mozilla's roots, so SomaFM's,
/// refused under Let's Encrypt's two alone, now connects) send a stream
/// and say so. Run by hand: CI needs no internet.
#[test]
#[ignore = "needs the internet"]
fn real_stations_by_our_own_roots() {
    use rp_tls::client::{Bufs, Client, Fault, ROOTS, config};
    let now = (nanos() / 1_000_000_000) as u64;
    for (host, ask, signed) in [
        ("radio.plaza.one", "/mp3", true),
        ("stream.nightride.fm", "/nightride.mp3", true),
        ("icecast.radiofrance.fr", "/fip-midfi.mp3", true),
        ("ice1.somafm.com", "/groovesalad-128-mp3", true),
    ] {
        let t0 = std::time::Instant::now();
        let mut sock = TcpStream::connect((host, 443)).unwrap();
        sock.set_read_timeout(Some(Duration::from_secs(10)))
            .unwrap();
        let c = config(random(), Arc::new(Clock(now)), &ROOTS).unwrap();
        let mut b = Box::new(Bufs::new());
        let mut t = Client::new(c, host, &mut b).unwrap();
        let (mut asked, mut out, mut part) = (false, Vec::new(), vec![0u8; 700]);
        let end = loop {
            let n = t.to_send().len();
            if n > 0 {
                sock.write_all(t.to_send()).unwrap();
                t.sent(n);
                continue;
            }
            if t.up() && !asked {
                println!("{host}: up in {} ms", t0.elapsed().as_millis());
                asked = t
                    .write(
                        format!("GET {ask} HTTP/1.0\r\nHost: {host}\r\nUser-Agent: test\r\n\r\n")
                            .as_bytes(),
                    )
                    .unwrap();
                continue;
            }
            match t.read(&mut part) {
                Ok(0) => {}
                Ok(n) => {
                    out.extend_from_slice(&part[..n]);
                    if out.len() > 40_000 {
                        break Ok(());
                    }
                    continue;
                }
                Err(f) => break Err(f),
            }
            let got = if t.closed() {
                0
            } else {
                sock.read(t.room()).unwrap_or(0)
            };
            if got == 0 {
                break Ok(());
            }
            if let Err(f) = t.received(got) {
                break Err(f);
            }
        };
        let head = out.iter().position(|&c| c == b'\r').unwrap_or(0);
        println!(
            "{host}: {end:?}, {} B, \"{}\"",
            out.len(),
            String::from_utf8_lossy(&out[..head])
        );
        if signed {
            assert_eq!(end, Ok(()), "{host}");
            assert!(out.len() > 100, "{host} sent nothing");
        } else {
            assert_eq!(end, Err(Fault::Untrusted), "{host}");
            assert!(out.is_empty());
        }
    }
}

/// R1056: the device's own client (its suites, groups and roots) against
/// the station servers today-0266 found silent, over the real internet:
/// which connect, and why the others don't (`cargo test -p rp-tls --test
/// handshake real_stations -- --ignored --nocapture`).
#[test]
#[ignore = "reads the internet"]
fn real_stations() {
    use rp_tls::client::{Bufs, Client, ROOTS, config};
    let hosts = [
        "dc5.serverse.com",
        "eatv.radioca.st",
        "ice8.securenetsystems.net",
        "chantefrance.ice.infomaniak.ch",
        "icecast-qmusicnl-cdp.triple-it.nl",
        "xmas-node1.zip.wf",
        "kexp.streamguys1.com",
        "icecast.radiofrance.fr",
    ];
    // (RP_TLS_HOSTS: others to try, comma-separated: the stations a run's
    // relay log saw close in the handshake)
    let given = std::env::var("RP_TLS_HOSTS").unwrap_or_default();
    let hosts: Vec<&str> = if given.is_empty() {
        hosts.to_vec()
    } else {
        given.split(',').collect()
    };
    let mut up = 0;
    for &host in &hosts {
        let c = config(random(), Arc::new(Clock(now())), &ROOTS).unwrap();
        let mut b = Box::new(Bufs::new());
        let mut t = Client::new(c, host, &mut b).unwrap();
        // (a server down or gone is said, not a stop: the list goes on)
        let Ok(mut sock) = TcpStream::connect((host, 443)) else {
            eprintln!("{host}: unreachable");
            continue;
        };
        sock.set_read_timeout(Some(Duration::from_secs(10)))
            .unwrap();
        let mut part = vec![0u8; 4096];
        let got = loop {
            let n = t.to_send().len();
            if n > 0 {
                if sock.write_all(&t.to_send()[..n]).is_err() {
                    break Err("the server closed".to_string());
                }
                t.sent(n);
                continue;
            }
            if t.up() {
                break Ok(());
            }
            let n = match sock.read(&mut part) {
                Ok(0) | Err(_) => break Err("the server closed".to_string()),
                Ok(n) => n,
            };
            let room = t.room();
            let k = n.min(room.len());
            room[..k].copy_from_slice(&part[..k]);
            if let Err(f) = t.received(k) {
                break Err(format!("{f:?}"));
            }
        };
        eprintln!("{host}: {got:?}");
        up += usize::from(got.is_ok());
    }
    eprintln!("{up} of {} connected", hosts.len());
}
