//! K12b (R642): rustls's `CryptoProvider` over rp-crypto, TLS 1.3 only.
//!
//! What others do: rustls ships providers over ring or aws-lc-rs (C and
//! assembly, every suite and group). Ours is the one suite and group the
//! PXA270 does fastest in software (ChaCha20-Poly1305 with SHA-256, X25519:
//! no AES or GHASH tables to time-leak or carry), and the verifiers every
//! public certificate chain needs (ECDSA P-256/P-384, RSA PKCS #1 and PSS),
//! all from rp-crypto (tested against OpenSSL), so no C, no assembly and no
//! second copy of a primitive in the image.

#![no_std]
#![forbid(unsafe_code)]
extern crate alloc;

pub mod client;
mod provider;
pub use provider::*;
// The relay (the shell links its protocol alone, `rp-tls-relay`) and the
// worker over it.
pub mod relay;
// TLS's worker as a program of its own (os-slim F6).
pub mod call;
