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
    let dir = std::env::temp_dir().join(format!("rp-tls-{}-{}", std::process::id(), nanos()));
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
    let port = port();
    let child = Command::new(openssl())
        .current_dir(dir)
        .args([
            "s_server",
            "-quiet",
            "-www",
            "-tls1_3",
            "-ciphersuites",
            "TLS_CHACHA20_POLY1305_SHA256",
        ])
        .args(["-groups", "X25519", "-accept", &format!("127.0.0.1:{port}")])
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
    for _ in 0..100 {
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
