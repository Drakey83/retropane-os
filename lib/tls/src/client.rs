//! A TLS 1.3 client connection with no I/O of its own: bytes from the
//! network go in, plain bytes come out, and the other way round.
//!
//! What others do: rustls's usual `ClientConnection` (and OpenSSL's) keeps
//! growing buffers of its own and copies each record in, out and out again.
//! Ours runs rustls's unbuffered side over three fixed arrays: what is held
//! is bounded whatever a server sends, and nothing grows with a stream.

use alloc::boxed::Box;
use alloc::string::ToString;
use alloc::sync::Arc;
use alloc::vec;
use alloc::vec::Vec;

pub use rustls::ClientConfig;
use rustls::RootCertStore;
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::client::{
    UnbufferedClientConnection, verify_server_cert_signed_by_trust_anchor, verify_server_name,
};
use rustls::crypto::SecureRandom;
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::server::ParsedCertificate;
use rustls::time_provider::TimeProvider;
use rustls::unbuffered::{ConnectionState, UnbufferedStatus};
use rustls::{DigitallySignedStruct, SignatureScheme};

/// The largest record on the wire (RFC 8446 5.2: 2^14 + 256, its head).
pub const RECORD: usize = 16_384 + 256 + 5;
/// Our own records waiting to go out (the hello, the finish, a request).
pub const OUT: usize = 2_048;

/// Let's Encrypt's two roots (<https://letsencrypt.org/certificates/>), who
/// sign every Tailscale address: the hub is all this connects to, so no
/// other authority can vouch for it. SHA-256 held by a test.
pub const ROOTS: [&[u8]; 2] = [
    include_bytes!("roots/isrg-x1.der"),
    include_bytes!("roots/isrg-x2.der"),
];

pub use crate::relay::Fault;

/// The settings every connection shares, trusting `roots`; `None` if none
/// of them reads as a certificate.
#[must_use]
pub fn config(
    random: &'static dyn SecureRandom,
    clock: Arc<dyn TimeProvider>,
    roots: &[&[u8]],
) -> Option<Arc<ClientConfig>> {
    let mut store = RootCertStore::empty();
    for r in roots {
        store.add(CertificateDer::from(*r)).ok()?;
    }
    // R1056 (today-0266: four stations `Untrusted`, chained to USERTrust,
    // Sectigo and Google Trust Services): Mozilla's public roots beside
    // the hub's, so a station's certificate from any public authority is
    // checked like a browser checks it
    store.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
    let mut c = ClientConfig::builder_with_details(Arc::new(crate::provider(random)), clock)
        // TLS 1.2 too (R1056: stations whose servers speak nothing newer)
        .with_protocol_versions(&[&rustls::version::TLS13, &rustls::version::TLS12])
        .ok()?
        .dangerous()
        .with_custom_certificate_verifier(Arc::new(Checker(store)))
        .with_no_client_auth();
    // one hub, asked now and then: no session kept between
    c.resumption = rustls::client::Resumption::disabled();
    Some(Arc::new(c))
}

/// The server's certificate checked by rustls's own steps, as its
/// `WebPkiServerVerifier` takes them with no revocation lists (ours has
/// none: `with_root_certificates` built it so): the chain to one of
/// [`ROOTS`] (`verify_server_cert_signed_by_trust_anchor`, the same
/// call `WebPkiServerVerifier` makes), the name
/// (`verify_server_name`), the handshake's signature
/// (`rustls::crypto::verify_tls13_signature`), each over [`crate::ALGORITHMS`].
/// Not `WebPkiServerVerifier` itself: rustls asks every checker to print
/// itself (`Debug`), and its printer brought the revocation lists', the
/// roots' and the schemes' printers, 5-6 KB never printed
/// (docs/research/os-slim-2026-12-21.md F9; docs/security.md).
struct Checker(RootCertStore);

impl core::fmt::Debug for Checker {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str("Checker")
    }
}

impl ServerCertVerifier for Checker {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        intermediates: &[CertificateDer<'_>],
        server_name: &ServerName<'_>,
        _ocsp_response: &[u8],
        now: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        let cert = ParsedCertificate::try_from(end_entity)?;
        verify_server_cert_signed_by_trust_anchor(
            &cert,
            &self.0,
            intermediates,
            now,
            crate::ALGORITHMS.all,
        )?;
        verify_server_name(&cert, server_name)?;
        Ok(ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls12_signature(message, cert, dss, &crate::ALGORITHMS)
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls13_signature(message, cert, dss, &crate::ALGORITHMS)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        crate::ALGORITHMS.supported_schemes()
    }
}

/// A connection's arrays, made once (on the heap: no stack holds them).
pub struct Bufs {
    rx: Vec<u8>,
    plain: Vec<u8>,
    tx: Vec<u8>,
}

impl Bufs {
    /// Empty ones.
    #[must_use]
    pub fn new() -> Self {
        Self {
            rx: vec![0; RECORD],
            plain: vec![0; RECORD],
            tx: vec![0; OUT],
        }
    }
}

impl Default for Bufs {
    fn default() -> Self {
        Self::new()
    }
}

/// One connection.
pub struct Client<'b> {
    /// (on the heap: about 1 KB, carried through the worker's frames else)
    conn: Box<UnbufferedClientConnection>,
    b: &'b mut Bufs,
    /// Bytes received and held.
    rx_n: usize,
    /// Decrypted, not given out yet: `[plain.0..plain.1)`.
    plain: (usize, usize),
    /// Bytes to send: `[tx_at..tx_n)`.
    tx_at: usize,
    tx_n: usize,
    up: bool,
    closed: bool,
}

impl<'b> Client<'b> {
    /// A connection to `host` (a DNS name or an address), its hello ready
    /// to send.
    ///
    /// # Errors
    /// `host` can't be a server's name, or no room.
    pub fn new(config: Arc<ClientConfig>, host: &str, b: &'b mut Bufs) -> Result<Self, Fault> {
        Self::make(config, host, b).map_err(|(f, _)| f)
    }

    /// [`Self::new`], the arrays handed back with its fault (a worker that
    /// keeps them for the next connection, os-slim F6).
    ///
    /// # Errors
    /// As [`Self::new`].
    #[inline(never)]
    pub fn make(
        config: Arc<ClientConfig>,
        host: &str,
        b: &'b mut Bufs,
    ) -> Result<Self, (Fault, &'b mut Bufs)> {
        let Ok(name) = ServerName::try_from(host.to_string()) else {
            return Err((Fault::Broken, b));
        };
        let conn = match UnbufferedClientConnection::new(config, name) {
            Ok(c) => Box::new(c),
            Err(_) => return Err((Fault::Broken, b)),
        };
        let mut c = Self {
            conn,
            b,
            rx_n: 0,
            plain: (0, 0),
            tx_at: 0,
            tx_n: 0,
            up: false,
            closed: false,
        };
        match c.run(None) {
            Ok(()) => Ok(c),
            Err(f) => Err((f, c.b)),
        }
    }

    /// The connection over, its arrays handed back.
    #[must_use]
    pub fn into_bufs(self) -> &'b mut Bufs {
        self.b
    }

    /// Whether the server has proved itself and a request may go.
    #[must_use]
    pub const fn up(&self) -> bool {
        self.up
    }

    /// Whether the server said it was done (all it sent may still be read).
    #[must_use]
    pub const fn closed(&self) -> bool {
        self.closed
    }

    /// Room for received bytes: fill some, then [`Self::received`].
    pub fn room(&mut self) -> &mut [u8] {
        &mut self.b.rx[self.rx_n..]
    }

    /// `n` bytes put into [`Self::room`].
    ///
    /// # Errors
    /// [`Fault`]: the connection is over.
    pub fn received(&mut self, n: usize) -> Result<(), Fault> {
        self.rx_n = (self.rx_n + n).min(RECORD);
        self.run(None)
    }

    /// What is to be sent: send some, then [`Self::sent`].
    #[must_use]
    pub fn to_send(&self) -> &[u8] {
        &self.b.tx[self.tx_at..self.tx_n]
    }

    /// `n` bytes of [`Self::to_send`] sent.
    pub fn sent(&mut self, n: usize) {
        self.tx_at = (self.tx_at + n).min(self.tx_n);
        if self.tx_at == self.tx_n {
            (self.tx_at, self.tx_n) = (0, 0);
        }
    }

    /// `data` encrypted to be sent: `false` while the connection isn't up
    /// or there's no room (ask again later).
    ///
    /// # Errors
    /// [`Fault`]: the connection is over.
    pub fn write(&mut self, data: &[u8]) -> Result<bool, Fault> {
        // (a record's head, kind and tag)
        if !self.up || OUT - self.tx_n < data.len() + 22 {
            return Ok(false);
        }
        let before = self.tx_n;
        self.run(Some(data))?;
        Ok(self.tx_n > before)
    }

    /// Plain bytes into `out`: how many (0: none yet).
    ///
    /// # Errors
    /// [`Fault`]: the connection is over.
    pub fn read(&mut self, out: &mut [u8]) -> Result<usize, Fault> {
        if self.plain.0 == self.plain.1 {
            self.run(None)?;
        }
        let n = (self.plain.1 - self.plain.0).min(out.len());
        out[..n].copy_from_slice(&self.b.plain[self.plain.0..self.plain.0 + n]);
        self.plain.0 += n;
        Ok(n)
    }

    /// The records held worked through, until more bytes are wanted, a
    /// record's plain bytes wait to be read, or (`data`) it is encrypted.
    fn run(&mut self, mut data: Option<&[u8]>) -> Result<(), Fault> {
        // One record decrypted at a time: the next waits until it is read.
        if self.plain.0 < self.plain.1 {
            return Ok(());
        }
        loop {
            let UnbufferedStatus { mut discard, state } =
                self.conn.process_tls_records(&mut self.b.rx[..self.rx_n]);
            let mut more = true;
            match state.map_err(|e| fault(&e))? {
                ConnectionState::ReadTraffic(mut s) => {
                    if let Some(r) = s.next_record() {
                        let r = r.map_err(|e| fault(&e))?;
                        discard += r.discard;
                        let to = self.b.plain.get_mut(..r.payload.len());
                        to.ok_or(Fault::Broken)?.copy_from_slice(r.payload);
                        self.plain = (0, r.payload.len());
                    }
                    more = self.plain.0 == self.plain.1;
                }
                ConnectionState::EncodeTlsData(mut s) => {
                    self.tx_n += s
                        .encode(&mut self.b.tx[self.tx_n..])
                        .map_err(|_| Fault::Broken)?;
                }
                // It is in `tx`, whose sender keeps the order.
                ConnectionState::TransmitTlsData(s) => s.done(),
                ConnectionState::BlockedHandshake => more = false,
                ConnectionState::WriteTraffic(mut s) => {
                    self.up = true;
                    if let Some(d) = data.take() {
                        self.tx_n += s
                            .encrypt(d, &mut self.b.tx[self.tx_n..])
                            .map_err(|_| Fault::Broken)?;
                    }
                    more = false;
                }
                ConnectionState::PeerClosed | ConnectionState::Closed => {
                    self.closed = true;
                    more = false;
                }
                _ => return Err(Fault::Broken),
            }
            let n = discard.min(self.rx_n);
            self.b.rx.copy_within(n..self.rx_n, 0);
            self.rx_n -= n;
            if !more {
                return Ok(());
            }
        }
    }
}

fn fault(e: &rustls::Error) -> Fault {
    if matches!(e, rustls::Error::InvalidCertificate(_)) {
        Fault::Untrusted
    } else {
        Fault::Broken
    }
}
