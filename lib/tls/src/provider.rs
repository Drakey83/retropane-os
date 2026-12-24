//! The provider: rustls's crypto over rp-crypto (the `client` feature).

pub use rustls::crypto::{GetRandomFailed, SecureRandom};
pub use rustls::pki_types::UnixTime;
pub use rustls::time_provider::TimeProvider;

use alloc::boxed::Box;
use rp_crypto::{HmacSha256, Sha256, aead, aes::Aes128, ecdsa, gcm, p256, p384, rsa, x25519};
use rustls::crypto::cipher::{
    AeadKey, InboundOpaqueMessage, InboundPlainMessage, Iv, KeyBlockShape, MessageDecrypter,
    MessageEncrypter, Nonce, OutboundOpaqueMessage, OutboundPlainMessage, PrefixedPayload,
    Tls12AeadAlgorithm, Tls13AeadAlgorithm, UnsupportedOperationError, make_tls12_aad,
    make_tls13_aad,
};
use rustls::crypto::tls12::PrfUsingHmac;
use rustls::crypto::tls13::HkdfUsingHmac;

/// Poly1305's tag.
const TAG: usize = 16;
use rustls::crypto::{
    ActiveKeyExchange, CipherSuiteCommon, CryptoProvider, KeyExchangeAlgorithm, KeyProvider,
    SharedSecret, SupportedKxGroup, WebPkiSupportedAlgorithms, hash, hmac,
};
use rustls::pki_types::{
    AlgorithmIdentifier, InvalidSignature, SignatureVerificationAlgorithm, alg_id,
};
use rustls::{
    CipherSuite, ConnectionTrafficSecrets, ContentType, Error, NamedGroup, ProtocolVersion,
    SignatureScheme, SupportedCipherSuite, Tls12CipherSuite, Tls13CipherSuite,
};

/// The provider, its randomness from `random` (the OS's generator).
#[must_use]
pub fn provider(random: &'static dyn SecureRandom) -> CryptoProvider {
    CryptoProvider {
        // ChaCha20 first (no AES or carry-less multiply on the XScale),
        // TLS 1.3 before 1.2; AES-128-GCM only for the servers that offer
        // no ChaCha20 (R1056: stations on TLS 1.2 with nothing else; R1060:
        // stream.radiojar.com, on 1.3 with AES alone, hangs up on a 1.3
        // hello without it rather than falling back to 1.2)
        cipher_suites: alloc::vec![
            TLS13_CHACHA20_POLY1305_SHA256,
            TLS13_AES_128_GCM_SHA256,
            TLS12_ECDHE_ECDSA_CHACHA20_POLY1305_SHA256,
            TLS12_ECDHE_RSA_CHACHA20_POLY1305_SHA256,
            TLS12_ECDHE_ECDSA_AES_128_GCM_SHA256,
            TLS12_ECDHE_RSA_AES_128_GCM_SHA256,
        ],
        // made once at setup (the generator is the OS's, known at run time)
        // X25519 first; P-256 for the servers without it (R1056: every
        // TLS 1.2 station seen asked for P-256)
        kx_groups: alloc::vec![
            Box::leak(Box::new(X25519Group(random))) as &dyn SupportedKxGroup,
            Box::leak(Box::new(P256Group(random))) as &dyn SupportedKxGroup,
            Box::leak(Box::new(P384Group(random))) as &dyn SupportedKxGroup,
        ],
        signature_verification_algorithms: ALGORITHMS,
        secure_random: random,
        key_provider: &NoKeys,
    }
}

// ---- SHA-256 and HMAC ------------------------------------------------------

struct Sha256Hash;

impl hash::Hash for Sha256Hash {
    fn start(&self) -> Box<dyn hash::Context> {
        Box::new(Sha256Ctx(Sha256::new()))
    }
    fn hash(&self, data: &[u8]) -> hash::Output {
        hash::Output::new(&Sha256::digest(data))
    }
    fn output_len(&self) -> usize {
        32
    }
    fn algorithm(&self) -> hash::HashAlgorithm {
        hash::HashAlgorithm::SHA256
    }
}

struct Sha256Ctx(Sha256);

impl hash::Context for Sha256Ctx {
    fn fork_finish(&self) -> hash::Output {
        hash::Output::new(&self.0.clone().finish())
    }
    fn fork(&self) -> Box<dyn hash::Context> {
        Box::new(Sha256Ctx(self.0.clone()))
    }
    fn finish(self: Box<Self>) -> hash::Output {
        hash::Output::new(&self.0.finish())
    }
    fn update(&mut self, data: &[u8]) {
        self.0.update(data);
    }
}

struct Hmac256;

impl hmac::Hmac for Hmac256 {
    fn with_key(&self, key: &[u8]) -> Box<dyn hmac::Key> {
        Box::new(Hmac256Key(HmacSha256::new(key)))
    }
    fn hash_output_len(&self) -> usize {
        32
    }
}

struct Hmac256Key(HmacSha256);

impl hmac::Key for Hmac256Key {
    fn sign_concat(&self, first: &[u8], middle: &[&[u8]], last: &[u8]) -> hmac::Tag {
        let mut h = self.0.clone();
        h.update(first);
        for m in middle {
            h.update(m);
        }
        h.update(last);
        hmac::Tag::new(&h.finish())
    }
    fn tag_len(&self) -> usize {
        32
    }
}

// ---- The suite --------------------------------------------------------------

/// TLS_CHACHA20_POLY1305_SHA256 (RFC 8446 B.4).
pub static TLS13_CHACHA20_POLY1305_SHA256: SupportedCipherSuite =
    SupportedCipherSuite::Tls13(&Tls13CipherSuite {
        common: CipherSuiteCommon {
            suite: CipherSuite::TLS13_CHACHA20_POLY1305_SHA256,
            hash_provider: &Sha256Hash,
            confidentiality_limit: u64::MAX,
        },
        hkdf_provider: &HkdfUsingHmac(&Hmac256),
        aead_alg: &ChaCha,
        quic: None,
    });

/// TLS_AES_128_GCM_SHA256 (RFC 8446 B.4), after ChaCha20: for the servers
/// whose TLS 1.3 has nothing else (R1060).
pub static TLS13_AES_128_GCM_SHA256: SupportedCipherSuite =
    SupportedCipherSuite::Tls13(&Tls13CipherSuite {
        common: CipherSuiteCommon {
            suite: CipherSuite::TLS13_AES_128_GCM_SHA256,
            hash_provider: &Sha256Hash,
            // RFC 8446 5.5: 2^24.5 records under one key
            confidentiality_limit: 1 << 24,
        },
        hkdf_provider: &HkdfUsingHmac(&Hmac256),
        aead_alg: &Gcm13,
        quic: None,
    });

struct Gcm13;

impl Tls13AeadAlgorithm for Gcm13 {
    fn encrypter(&self, key: AeadKey, iv: Iv) -> Box<dyn MessageEncrypter> {
        Box::new(Gcm13Sealer(aes(&key), iv))
    }
    fn decrypter(&self, key: AeadKey, iv: Iv) -> Box<dyn MessageDecrypter> {
        Box::new(Gcm13Opener(aes(&key), iv))
    }
    fn key_len(&self) -> usize {
        16
    }
    fn extract_keys(
        &self,
        key: AeadKey,
        iv: Iv,
    ) -> Result<ConnectionTrafficSecrets, UnsupportedOperationError> {
        Ok(ConnectionTrafficSecrets::Aes128Gcm { key, iv })
    }
}

struct Gcm13Sealer(Aes128, Iv);
struct Gcm13Opener(Aes128, Iv);

impl MessageEncrypter for Gcm13Sealer {
    fn encrypt(
        &mut self,
        msg: OutboundPlainMessage<'_>,
        seq: u64,
    ) -> Result<OutboundOpaqueMessage, Error> {
        let total = self.encrypted_payload_len(msg.payload.len());
        let mut payload = PrefixedPayload::with_capacity(total);
        payload.extend_from_chunks(&msg.payload);
        payload.extend_from_slice(&msg.typ.to_array());
        let nonce = Nonce::new(&self.1, seq).0;
        let tag = gcm::seal(&self.0, &nonce, &make_tls13_aad(total), payload.as_mut());
        payload.extend_from_slice(&tag);
        Ok(OutboundOpaqueMessage::new(
            ContentType::ApplicationData,
            ProtocolVersion::TLSv1_2,
            payload,
        ))
    }
    fn encrypted_payload_len(&self, payload_len: usize) -> usize {
        payload_len + 1 + gcm::TAG
    }
}

impl MessageDecrypter for Gcm13Opener {
    fn decrypt<'a>(
        &mut self,
        mut msg: InboundOpaqueMessage<'a>,
        seq: u64,
    ) -> Result<InboundPlainMessage<'a>, Error> {
        let payload = &mut msg.payload;
        let len = payload.len();
        if len < gcm::TAG {
            return Err(Error::DecryptError);
        }
        let nonce = Nonce::new(&self.1, seq).0;
        let aad = make_tls13_aad(len);
        let (data, tag) = payload.split_at_mut(len - gcm::TAG);
        let mut t = [0u8; gcm::TAG];
        t.copy_from_slice(tag);
        if !gcm::open(&self.0, &nonce, &aad, data, &t) {
            return Err(Error::DecryptError);
        }
        payload.truncate(len - gcm::TAG);
        msg.into_tls13_unpadded_message()
    }
}

struct ChaCha;

impl Tls13AeadAlgorithm for ChaCha {
    fn encrypter(&self, key: AeadKey, iv: Iv) -> Box<dyn MessageEncrypter> {
        Box::new(Sealer(key32(&key), iv))
    }
    fn decrypter(&self, key: AeadKey, iv: Iv) -> Box<dyn MessageDecrypter> {
        Box::new(Opener(key32(&key), iv))
    }
    fn key_len(&self) -> usize {
        aead::KEY
    }
    fn extract_keys(
        &self,
        key: AeadKey,
        iv: Iv,
    ) -> Result<ConnectionTrafficSecrets, UnsupportedOperationError> {
        Ok(ConnectionTrafficSecrets::Chacha20Poly1305 { key, iv })
    }
}

fn key32(k: &AeadKey) -> [u8; 32] {
    let mut out = [0u8; 32];
    out.copy_from_slice(&k.as_ref()[..32]);
    out
}

struct Sealer([u8; 32], Iv);
struct Opener([u8; 32], Iv);

impl MessageEncrypter for Sealer {
    fn encrypt(
        &mut self,
        msg: OutboundPlainMessage<'_>,
        seq: u64,
    ) -> Result<OutboundOpaqueMessage, Error> {
        let total = self.encrypted_payload_len(msg.payload.len());
        let mut payload = PrefixedPayload::with_capacity(total);
        payload.extend_from_chunks(&msg.payload);
        payload.extend_from_slice(&msg.typ.to_array());
        let nonce = Nonce::new(&self.1, seq).0;
        let tag = aead::seal(&self.0, &nonce, &make_tls13_aad(total), payload.as_mut());
        payload.extend_from_slice(&tag);
        Ok(OutboundOpaqueMessage::new(
            ContentType::ApplicationData,
            ProtocolVersion::TLSv1_2,
            payload,
        ))
    }
    fn encrypted_payload_len(&self, payload_len: usize) -> usize {
        payload_len + 1 + TAG
    }
}

impl MessageDecrypter for Opener {
    fn decrypt<'a>(
        &mut self,
        mut msg: InboundOpaqueMessage<'a>,
        seq: u64,
    ) -> Result<InboundPlainMessage<'a>, Error> {
        let payload = &mut msg.payload;
        let len = payload.len();
        if len < TAG {
            return Err(Error::DecryptError);
        }
        let nonce = Nonce::new(&self.1, seq).0;
        let aad = make_tls13_aad(len);
        let (data, tag) = payload.split_at_mut(len - TAG);
        let mut t = [0u8; TAG];
        t.copy_from_slice(tag);
        if !aead::open(&self.0, &nonce, &aad, data, &t) {
            return Err(Error::DecryptError);
        }
        payload.truncate(len - TAG);
        msg.into_tls13_unpadded_message()
    }
}

impl Drop for Sealer {
    fn drop(&mut self) {
        self.0 = [0; 32];
    }
}
impl Drop for Opener {
    fn drop(&mut self) {
        self.0 = [0; 32];
    }
}

// ---- X25519 -----------------------------------------------------------------

#[derive(Debug)]
struct X25519Group(&'static dyn SecureRandom);

impl SupportedKxGroup for X25519Group {
    fn start(&self) -> Result<Box<dyn ActiveKeyExchange>, Error> {
        let mut k = [0u8; 32];
        self.0
            .fill(&mut k)
            .map_err(|_| Error::FailedToGetRandomBytes)?;
        let public = x25519::public(&k);
        Ok(Box::new(X25519Kx { k, public }))
    }
    fn name(&self) -> NamedGroup {
        NamedGroup::X25519
    }
}

struct X25519Kx {
    k: [u8; 32],
    public: [u8; 32],
}

impl ActiveKeyExchange for X25519Kx {
    fn complete(self: Box<Self>, peer: &[u8]) -> Result<SharedSecret, Error> {
        let u: [u8; 32] = peer
            .try_into()
            .map_err(|_| Error::from(rustls::PeerMisbehaved::InvalidKeyShare))?;
        // `shared` refuses the all-zero result (a low-order point)
        let s = x25519::shared(&self.k, &u)
            .ok_or(Error::from(rustls::PeerMisbehaved::InvalidKeyShare))?;
        Ok(SharedSecret::from(&s[..]))
    }
    fn pub_key(&self) -> &[u8] {
        &self.public
    }
    fn group(&self) -> NamedGroup {
        NamedGroup::X25519
    }
}

impl Drop for X25519Kx {
    fn drop(&mut self) {
        self.k = [0; 32];
    }
}

// ---- TLS 1.2 (R1056) ----------------------------------------------------------

/// The schemes a TLS 1.2 server's key exchange may be signed with, by its
/// certificate's key.
static ECDSA_SCHEMES: &[SignatureScheme] = &[
    SignatureScheme::ECDSA_NISTP384_SHA384,
    SignatureScheme::ECDSA_NISTP256_SHA256,
];
static RSA_SCHEMES: &[SignatureScheme] = &[
    SignatureScheme::RSA_PSS_SHA512,
    SignatureScheme::RSA_PSS_SHA384,
    SignatureScheme::RSA_PSS_SHA256,
    SignatureScheme::RSA_PKCS1_SHA512,
    SignatureScheme::RSA_PKCS1_SHA384,
    SignatureScheme::RSA_PKCS1_SHA256,
];

const fn tls12(
    suite: CipherSuite,
    sign: &'static [SignatureScheme],
    aead_alg: &'static dyn Tls12AeadAlgorithm,
) -> Tls12CipherSuite {
    Tls12CipherSuite {
        common: CipherSuiteCommon {
            suite,
            hash_provider: &Sha256Hash,
            confidentiality_limit: u64::MAX,
        },
        prf_provider: &PrfUsingHmac(&Hmac256),
        kx: KeyExchangeAlgorithm::ECDHE,
        sign,
        aead_alg,
    }
}

static ECDSA_CHACHA: Tls12CipherSuite = tls12(
    CipherSuite::TLS_ECDHE_ECDSA_WITH_CHACHA20_POLY1305_SHA256,
    ECDSA_SCHEMES,
    &ChaCha12,
);
static RSA_CHACHA: Tls12CipherSuite = tls12(
    CipherSuite::TLS_ECDHE_RSA_WITH_CHACHA20_POLY1305_SHA256,
    RSA_SCHEMES,
    &ChaCha12,
);
static ECDSA_GCM: Tls12CipherSuite = tls12(
    CipherSuite::TLS_ECDHE_ECDSA_WITH_AES_128_GCM_SHA256,
    ECDSA_SCHEMES,
    &Gcm,
);
static RSA_GCM: Tls12CipherSuite = tls12(
    CipherSuite::TLS_ECDHE_RSA_WITH_AES_128_GCM_SHA256,
    RSA_SCHEMES,
    &Gcm,
);

/// TLS 1.2's ECDHE-ECDSA with ChaCha20-Poly1305 (RFC 7905).
pub static TLS12_ECDHE_ECDSA_CHACHA20_POLY1305_SHA256: SupportedCipherSuite =
    SupportedCipherSuite::Tls12(&ECDSA_CHACHA);
/// TLS 1.2's ECDHE-RSA with ChaCha20-Poly1305 (RFC 7905).
pub static TLS12_ECDHE_RSA_CHACHA20_POLY1305_SHA256: SupportedCipherSuite =
    SupportedCipherSuite::Tls12(&RSA_CHACHA);
/// TLS 1.2's ECDHE-ECDSA with AES-128-GCM (RFC 5289).
pub static TLS12_ECDHE_ECDSA_AES_128_GCM_SHA256: SupportedCipherSuite =
    SupportedCipherSuite::Tls12(&ECDSA_GCM);
/// TLS 1.2's ECDHE-RSA with AES-128-GCM (RFC 5289).
pub static TLS12_ECDHE_RSA_AES_128_GCM_SHA256: SupportedCipherSuite =
    SupportedCipherSuite::Tls12(&RSA_GCM);

/// ChaCha20-Poly1305 in TLS 1.2's records (RFC 7905: the 12-byte IV XORed
/// with the sequence number, nothing sent with it, the AAD TLS 1.2's).
struct ChaCha12;

impl Tls12AeadAlgorithm for ChaCha12 {
    fn encrypter(&self, key: AeadKey, iv: &[u8], _: &[u8]) -> Box<dyn MessageEncrypter> {
        Box::new(Sealer12(key32(&key), Iv::copy(iv)))
    }
    fn decrypter(&self, key: AeadKey, iv: &[u8]) -> Box<dyn MessageDecrypter> {
        Box::new(Opener12(key32(&key), Iv::copy(iv)))
    }
    fn key_block_shape(&self) -> KeyBlockShape {
        KeyBlockShape {
            enc_key_len: aead::KEY,
            fixed_iv_len: aead::NONCE,
            explicit_nonce_len: 0,
        }
    }
    fn extract_keys(
        &self,
        key: AeadKey,
        iv: &[u8],
        _: &[u8],
    ) -> Result<ConnectionTrafficSecrets, UnsupportedOperationError> {
        Ok(ConnectionTrafficSecrets::Chacha20Poly1305 {
            key,
            iv: Iv::copy(iv),
        })
    }
}

struct Sealer12([u8; 32], Iv);
struct Opener12([u8; 32], Iv);

impl MessageEncrypter for Sealer12 {
    fn encrypt(
        &mut self,
        msg: OutboundPlainMessage<'_>,
        seq: u64,
    ) -> Result<OutboundOpaqueMessage, Error> {
        let mut payload =
            PrefixedPayload::with_capacity(self.encrypted_payload_len(msg.payload.len()));
        payload.extend_from_chunks(&msg.payload);
        let nonce = Nonce::new(&self.1, seq).0;
        let aad = make_tls12_aad(seq, msg.typ, msg.version, msg.payload.len());
        let tag = aead::seal(&self.0, &nonce, &aad, payload.as_mut());
        payload.extend_from_slice(&tag);
        Ok(OutboundOpaqueMessage::new(msg.typ, msg.version, payload))
    }
    fn encrypted_payload_len(&self, payload_len: usize) -> usize {
        payload_len + TAG
    }
}

impl MessageDecrypter for Opener12 {
    fn decrypt<'a>(
        &mut self,
        mut msg: InboundOpaqueMessage<'a>,
        seq: u64,
    ) -> Result<InboundPlainMessage<'a>, Error> {
        let len = msg.payload.len();
        if len < TAG {
            return Err(Error::DecryptError);
        }
        let nonce = Nonce::new(&self.1, seq).0;
        let aad = make_tls12_aad(seq, msg.typ, msg.version, len - TAG);
        let payload = &mut msg.payload;
        let (data, tag) = payload.split_at_mut(len - TAG);
        let mut t = [0u8; TAG];
        t.copy_from_slice(tag);
        if !aead::open(&self.0, &nonce, &aad, data, &t) {
            return Err(Error::DecryptError);
        }
        payload.truncate(len - TAG);
        Ok(msg.into_plain_message())
    }
}

impl Drop for Sealer12 {
    fn drop(&mut self) {
        self.0 = [0; 32];
    }
}
impl Drop for Opener12 {
    fn drop(&mut self) {
        self.0 = [0; 32];
    }
}

/// AES-128-GCM in TLS 1.2's records (RFC 5288: 4 bytes of salt from the
/// key block, 8 sent before each record, here the sequence number).
struct Gcm;

/// The 8 bytes sent before each GCM record, and its whole overhead.
const EXPLICIT: usize = 8;

impl Tls12AeadAlgorithm for Gcm {
    fn encrypter(&self, key: AeadKey, iv: &[u8], explicit: &[u8]) -> Box<dyn MessageEncrypter> {
        let mut n = [0u8; gcm::NONCE];
        n[..4].copy_from_slice(iv);
        n[4..].copy_from_slice(explicit);
        Box::new(GcmSealer(aes(&key), Iv::new(n)))
    }
    fn decrypter(&self, key: AeadKey, iv: &[u8]) -> Box<dyn MessageDecrypter> {
        let mut salt = [0u8; 4];
        salt.copy_from_slice(iv);
        Box::new(GcmOpener(aes(&key), salt))
    }
    fn key_block_shape(&self) -> KeyBlockShape {
        KeyBlockShape {
            enc_key_len: 16,
            fixed_iv_len: 4,
            explicit_nonce_len: EXPLICIT,
        }
    }
    fn extract_keys(
        &self,
        key: AeadKey,
        iv: &[u8],
        explicit: &[u8],
    ) -> Result<ConnectionTrafficSecrets, UnsupportedOperationError> {
        let mut n = [0u8; gcm::NONCE];
        n[..4].copy_from_slice(iv);
        n[4..].copy_from_slice(explicit);
        Ok(ConnectionTrafficSecrets::Aes128Gcm {
            key,
            iv: Iv::new(n),
        })
    }
}

fn aes(k: &AeadKey) -> Aes128 {
    let mut key = [0u8; 16];
    key.copy_from_slice(&k.as_ref()[..16]);
    let a = Aes128::new(&key);
    key.fill(0);
    core::hint::black_box(&key);
    a
}

struct GcmSealer(Aes128, Iv);
struct GcmOpener(Aes128, [u8; 4]);

impl MessageEncrypter for GcmSealer {
    fn encrypt(
        &mut self,
        msg: OutboundPlainMessage<'_>,
        seq: u64,
    ) -> Result<OutboundOpaqueMessage, Error> {
        let mut payload =
            PrefixedPayload::with_capacity(self.encrypted_payload_len(msg.payload.len()));
        let nonce = Nonce::new(&self.1, seq).0;
        let aad = make_tls12_aad(seq, msg.typ, msg.version, msg.payload.len());
        payload.extend_from_slice(&nonce[4..]);
        payload.extend_from_chunks(&msg.payload);
        let tag = gcm::seal(&self.0, &nonce, &aad, &mut payload.as_mut()[EXPLICIT..]);
        payload.extend_from_slice(&tag);
        Ok(OutboundOpaqueMessage::new(msg.typ, msg.version, payload))
    }
    fn encrypted_payload_len(&self, payload_len: usize) -> usize {
        payload_len + EXPLICIT + gcm::TAG
    }
}

impl MessageDecrypter for GcmOpener {
    fn decrypt<'a>(
        &mut self,
        mut msg: InboundOpaqueMessage<'a>,
        seq: u64,
    ) -> Result<InboundPlainMessage<'a>, Error> {
        let len = msg.payload.len();
        if len < EXPLICIT + gcm::TAG {
            return Err(Error::DecryptError);
        }
        let plain = len - EXPLICIT - gcm::TAG;
        let mut nonce = [0u8; gcm::NONCE];
        nonce[..4].copy_from_slice(&self.1);
        nonce[4..].copy_from_slice(&msg.payload[..EXPLICIT]);
        let aad = make_tls12_aad(seq, msg.typ, msg.version, plain);
        let payload = &mut msg.payload;
        let (data, tag) = payload[EXPLICIT..].split_at_mut(plain);
        let mut t = [0u8; gcm::TAG];
        t.copy_from_slice(tag);
        if !gcm::open(&self.0, &nonce, &aad, data, &t) {
            return Err(Error::DecryptError);
        }
        payload.copy_within(EXPLICIT..EXPLICIT + plain, 0);
        payload.truncate(plain);
        Ok(msg.into_plain_message())
    }
}

/// P-256's key exchange (constant time, `rp_crypto::p256`), for servers
/// without X25519.
#[derive(Debug)]
struct P256Group(&'static dyn SecureRandom);

impl SupportedKxGroup for P256Group {
    fn start(&self) -> Result<Box<dyn ActiveKeyExchange>, Error> {
        let mut k = [0u8; 32];
        // (a scalar out of range is drawn again: once in 2^32 draws)
        let public = loop {
            self.0
                .fill(&mut k)
                .map_err(|_| Error::FailedToGetRandomBytes)?;
            if let Some(p) = p256::public(&k) {
                break p;
            }
        };
        Ok(Box::new(P256Kx { k, public }))
    }
    fn name(&self) -> NamedGroup {
        NamedGroup::secp256r1
    }
}

struct P256Kx {
    k: [u8; 32],
    public: [u8; 65],
}

impl ActiveKeyExchange for P256Kx {
    fn complete(self: Box<Self>, peer: &[u8]) -> Result<SharedSecret, Error> {
        let s = p256::ecdh(&self.k, peer)
            .ok_or(Error::from(rustls::PeerMisbehaved::InvalidKeyShare))?;
        Ok(SharedSecret::from(&s[..]))
    }
    fn pub_key(&self) -> &[u8] {
        &self.public
    }
    fn group(&self) -> NamedGroup {
        NamedGroup::secp256r1
    }
}

/// P-384, last: listed for its certificates (TLS 1.2 lets a server use an
/// ECDSA certificate only on a curve the client lists, RFC 8422 §5.1.1;
/// R1056: dc5.serverse.com refused a hello without it) and exchanged on
/// for a server that takes nothing else (R1058; today-0269: the owner's
/// "some radio stations still arent loading", stream.radiojar.com's 1.2
/// handshake picks P-384 over P-256 and X25519, so its stations never
/// played). Constant time ([`p384`]); a key is made only when a server
/// asks for it (X25519 goes in the hello).
#[derive(Debug)]
struct P384Group(&'static dyn SecureRandom);

impl SupportedKxGroup for P384Group {
    fn start(&self) -> Result<Box<dyn ActiveKeyExchange>, Error> {
        let mut k = [0u8; 48];
        // (a scalar out of range is drawn again: once in 2^190 draws)
        let public = loop {
            self.0
                .fill(&mut k)
                .map_err(|_| Error::FailedToGetRandomBytes)?;
            if let Some(p) = p384::public(&k) {
                break p;
            }
        };
        Ok(Box::new(P384Kx { k, public }))
    }
    fn name(&self) -> NamedGroup {
        NamedGroup::secp384r1
    }
}

struct P384Kx {
    k: [u8; 48],
    public: [u8; 97],
}

impl ActiveKeyExchange for P384Kx {
    fn complete(self: Box<Self>, peer: &[u8]) -> Result<SharedSecret, Error> {
        let s = p384::ecdh(&self.k, peer)
            .ok_or(Error::from(rustls::PeerMisbehaved::InvalidKeyShare))?;
        Ok(SharedSecret::from(&s[..]))
    }
    fn pub_key(&self) -> &[u8] {
        &self.public
    }
    fn group(&self) -> NamedGroup {
        NamedGroup::secp384r1
    }
}

impl Drop for P384Kx {
    fn drop(&mut self) {
        self.k = [0; 48];
    }
}

impl Drop for P256Kx {
    fn drop(&mut self) {
        self.k = [0; 32];
    }
}

// ---- Keys: a client with no certificate of its own --------------------------

#[derive(Debug)]
struct NoKeys;

impl KeyProvider for NoKeys {
    fn load_private_key(
        &self,
        _key: rustls::pki_types::PrivateKeyDer<'static>,
    ) -> Result<alloc::sync::Arc<dyn rustls::sign::SigningKey>, Error> {
        Err(Error::General(
            "no client certificates on this device".into(),
        ))
    }
}

// ---- Signature verification -------------------------------------------------

#[derive(Debug)]
enum Verify {
    Ecdsa256,
    Ecdsa384,
    EcdsaP256Sha384,
    /// A P-384 key signing SHA-256 (R1056: a certificate on
    /// dc5.serverse.com's path; webpki's own table has it too).
    EcdsaP384Sha256,
    Pkcs1(rsa::Hash),
    Pss(rsa::Hash),
}

static ECDSA_P256_SHA256: Verify = Verify::Ecdsa256;
static ECDSA_P384_SHA384: Verify = Verify::Ecdsa384;
static ECDSA_P256_SHA384: Verify = Verify::EcdsaP256Sha384;
static ECDSA_P384_SHA256: Verify = Verify::EcdsaP384Sha256;
static RSA_PKCS1_SHA256: Verify = Verify::Pkcs1(rsa::Hash::Sha256);
static RSA_PKCS1_SHA384: Verify = Verify::Pkcs1(rsa::Hash::Sha384);
static RSA_PKCS1_SHA512: Verify = Verify::Pkcs1(rsa::Hash::Sha512);
static RSA_PSS_SHA256: Verify = Verify::Pss(rsa::Hash::Sha256);
static RSA_PSS_SHA384: Verify = Verify::Pss(rsa::Hash::Sha384);
static RSA_PSS_SHA512: Verify = Verify::Pss(rsa::Hash::Sha512);

/// The algorithms certificates and handshakes are checked with.
pub static ALGORITHMS: WebPkiSupportedAlgorithms = WebPkiSupportedAlgorithms {
    all: &[
        &ECDSA_P256_SHA256,
        &ECDSA_P384_SHA384,
        &ECDSA_P256_SHA384,
        &ECDSA_P384_SHA256,
        &RSA_PKCS1_SHA256,
        &RSA_PKCS1_SHA384,
        &RSA_PKCS1_SHA512,
        &RSA_PSS_SHA256,
        &RSA_PSS_SHA384,
        &RSA_PSS_SHA512,
    ],
    mapping: &[
        (
            SignatureScheme::ECDSA_NISTP256_SHA256,
            &[&ECDSA_P256_SHA256, &ECDSA_P384_SHA256],
        ),
        (
            SignatureScheme::ECDSA_NISTP384_SHA384,
            &[&ECDSA_P384_SHA384, &ECDSA_P256_SHA384],
        ),
        (SignatureScheme::RSA_PSS_SHA256, &[&RSA_PSS_SHA256]),
        (SignatureScheme::RSA_PSS_SHA384, &[&RSA_PSS_SHA384]),
        (SignatureScheme::RSA_PSS_SHA512, &[&RSA_PSS_SHA512]),
        (SignatureScheme::RSA_PKCS1_SHA256, &[&RSA_PKCS1_SHA256]),
        (SignatureScheme::RSA_PKCS1_SHA384, &[&RSA_PKCS1_SHA384]),
        (SignatureScheme::RSA_PKCS1_SHA512, &[&RSA_PKCS1_SHA512]),
    ],
};

fn digest(h: rsa::Hash, m: &[u8], out: &mut [u8; 64]) -> usize {
    match h {
        rsa::Hash::Sha256 => out[..32].copy_from_slice(&Sha256::digest(m)),
        rsa::Hash::Sha384 => out[..48].copy_from_slice(&rp_crypto::sha512::Sha384::digest(m)),
        rsa::Hash::Sha512 => out.copy_from_slice(&rp_crypto::sha512::Sha512::digest(m)),
    }
    h.len()
}

impl SignatureVerificationAlgorithm for Verify {
    fn verify_signature(
        &self,
        key: &[u8],
        message: &[u8],
        sig: &[u8],
    ) -> Result<(), InvalidSignature> {
        let mut d = [0u8; 64];
        let ok = match self {
            Self::Ecdsa256 => {
                let n = digest(rsa::Hash::Sha256, message, &mut d);
                ecdsa::P256.verify_der(key, &d[..n], sig)
            }
            Self::EcdsaP256Sha384 => {
                let n = digest(rsa::Hash::Sha384, message, &mut d);
                ecdsa::P256.verify_der(key, &d[..n], sig)
            }
            Self::EcdsaP384Sha256 => {
                let n = digest(rsa::Hash::Sha256, message, &mut d);
                ecdsa::P384.verify_der(key, &d[..n], sig)
            }
            Self::Ecdsa384 => {
                let n = digest(rsa::Hash::Sha384, message, &mut d);
                ecdsa::P384.verify_der(key, &d[..n], sig)
            }
            Self::Pkcs1(h) | Self::Pss(h) => {
                let Some((n, e)) = rsa_key(key) else {
                    return Err(InvalidSignature);
                };
                let len = digest(*h, message, &mut d);
                if matches!(self, Self::Pkcs1(_)) {
                    rsa::verify_pkcs1(n, e, *h, &d[..len], sig)
                } else {
                    rsa::verify_pss(n, e, *h, &d[..len], sig)
                }
            }
        };
        if ok { Ok(()) } else { Err(InvalidSignature) }
    }

    fn public_key_alg_id(&self) -> AlgorithmIdentifier {
        match self {
            Self::Ecdsa256 | Self::EcdsaP256Sha384 => alg_id::ECDSA_P256,
            Self::Ecdsa384 | Self::EcdsaP384Sha256 => alg_id::ECDSA_P384,
            Self::Pkcs1(_) | Self::Pss(_) => alg_id::RSA_ENCRYPTION,
        }
    }

    fn signature_alg_id(&self) -> AlgorithmIdentifier {
        match self {
            Self::Ecdsa256 | Self::EcdsaP384Sha256 => alg_id::ECDSA_SHA256,
            Self::Ecdsa384 | Self::EcdsaP256Sha384 => alg_id::ECDSA_SHA384,
            Self::Pkcs1(rsa::Hash::Sha256) => alg_id::RSA_PKCS1_SHA256,
            Self::Pkcs1(rsa::Hash::Sha384) => alg_id::RSA_PKCS1_SHA384,
            Self::Pkcs1(rsa::Hash::Sha512) => alg_id::RSA_PKCS1_SHA512,
            Self::Pss(rsa::Hash::Sha256) => alg_id::RSA_PSS_SHA256,
            Self::Pss(rsa::Hash::Sha384) => alg_id::RSA_PSS_SHA384,
            Self::Pss(rsa::Hash::Sha512) => alg_id::RSA_PSS_SHA512,
        }
    }
}

/// RSAPublicKey (RFC 8017 A.1.1): SEQUENCE { modulus INTEGER,
/// publicExponent INTEGER }, read strictly; the integers without their
/// sign byte.
fn rsa_key(der: &[u8]) -> Option<(&[u8], &[u8])> {
    let (body, rest) = tlv(der, 0x30)?;
    if !rest.is_empty() {
        return None;
    }
    let (n, body) = tlv(body, 0x02)?;
    let (e, body) = tlv(body, 0x02)?;
    if !body.is_empty() {
        return None;
    }
    Some((unsigned(n)?, unsigned(e)?))
}

/// A positive DER INTEGER's magnitude, minimally encoded.
fn unsigned(x: &[u8]) -> Option<&[u8]> {
    match x {
        [0, rest @ ..] if rest.first().is_some_and(|b| b & 0x80 != 0) => Some(rest),
        [b, ..] if b & 0x80 == 0 && *b != 0 => Some(x),
        _ => None,
    }
}

/// One DER element of `tag`: its contents and what follows.
fn tlv(d: &[u8], tag: u8) -> Option<(&[u8], &[u8])> {
    let (&t, d) = d.split_first()?;
    if t != tag {
        return None;
    }
    let (&l, d) = d.split_first()?;
    let (len, d) = match l {
        0..=0x7F => (usize::from(l), d),
        0x81 => {
            let (&a, d) = d.split_first()?;
            (a >= 0x80).then_some((usize::from(a), d))?
        }
        0x82 => {
            let (a, d) = d.split_at_checked(2)?;
            let n = usize::from(a[0]) << 8 | usize::from(a[1]);
            (n >= 0x100).then_some((n, d))?
        }
        _ => return None,
    };
    d.split_at_checked(len)
}
