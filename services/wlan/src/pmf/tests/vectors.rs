//! Protected management frames written separately from the standard in
//! Python with OpenSSL's AES-CCM and AES-CMAC.

pub const TK: &str = "215a632cd5dcba162fe2083637ed0e92";
pub const IGTK: &str = "d27ea10171ee0c9dcc241552d34269a5";

/// A deauthentication (reason 7) sealed under the pairwise key, PN 5.
pub const DEAUTH_SEALED: &str =
    "c0483a01025200000009025250000001025250000001d00405000020000000003755b58e503d9a5a6f9e";
/// An SA Query response (category 8, action 1, transaction 0xBEEF) sealed, PN 6.
pub const SA_RESPONSE_SEALED: &str =
    "d0483a01025200000009025250000001025250000001d00406000020000000003df973bc18db835d946d4b54";
/// A broadcast deauthentication (reason 3) with BIP's MMIE, key 4, IPN 0x0102030407.
pub const DEAUTH_BIP: &str =
    "c0183a01ffffffffffff025250000001025250000001e00403004c100400070403020100e407f8c0f5e92a5a";
/// A broadcast disassociation (reason 8), key 4, IPN 0x0102030408.
pub const DISASSOC_BIP: &str =
    "a0003a01ffffffffffff025250000001025250000001e00408004c100400080403020100d762a976448281cc";
