//! TLS's relay and its program's requests (os-slim F6): what the OS's
//! image links of TLS. The station and TLS's worker share a [`relay`];
//! TLS's program reaches it through [`call`]'s requests, which the shell's
//! worker answers. The TLS itself (rustls, the certificates, the keys and
//! their heap) is `rp-tls`, linked only by TLS's program and the PC's
//! tests.

#![no_std]
#![forbid(unsafe_code)]

pub mod call;
pub mod relay;
