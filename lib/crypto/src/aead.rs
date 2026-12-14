//! ChaCha20-Poly1305 (RFC 8439 §2.8), TLS 1.3's
//! `TLS_CHACHA20_POLY1305_SHA256` record protection: in place, no
//! allocation, the tag checked in constant time before a byte is
//! decrypted (a forged record is never turned into plaintext).
//!
//! Rule 0. TLS 1.3 offers AES-128-GCM first on most clients because PCs
//! have AES and carry-less multiply instructions. The XScale has neither:
//! table-free AES with GHASH costs it several times ChaCha20 with
//! Poly1305, which needs only adds, rotates and 32 x 32 multiplies, and
//! has no table to leak timing through. So ours offers ChaCha20-Poly1305
//! first, as phones without AES hardware do.

use crate::chacha::ChaCha;
use crate::poly1305::{Poly1305, TAG};

/// The key's length.
pub const KEY: usize = 32;
/// The nonce's length.
pub const NONCE: usize = 12;

/// The cipher's block 0 starts the one-time Poly1305 key (§2.6).
fn poly_key(c: &ChaCha<20>) -> [u8; 32] {
    let b = c.block(0);
    let mut k = [0u8; 32];
    for (o, w) in k.as_chunks_mut::<4>().0.iter_mut().zip(b) {
        o.copy_from_slice(&w.to_le_bytes());
    }
    k
}

/// `data` XORed with the key stream from block 1 (§2.8).
fn stream(c: &ChaCha<20>, data: &mut [u8]) {
    for (i, chunk) in data.chunks_mut(64).enumerate() {
        let b = c.block(1 + i as u32);
        for (j, d) in chunk.iter_mut().enumerate() {
            *d ^= (b[j / 4] >> (8 * (j % 4))) as u8;
        }
    }
}

/// The tag over `aad` and the ciphertext `ct` (§2.8: each padded to 16,
/// then both lengths).
fn tag(c: &ChaCha<20>, aad: &[u8], ct: &[u8]) -> [u8; TAG] {
    let mut p = Poly1305::new(&poly_key(c));
    let zeros = [0u8; 16];
    p.update(aad);
    p.update(&zeros[..(16 - aad.len() % 16) % 16]);
    p.update(ct);
    p.update(&zeros[..(16 - ct.len() % 16) % 16]);
    p.update(&(aad.len() as u64).to_le_bytes());
    p.update(&(ct.len() as u64).to_le_bytes());
    p.finish()
}

/// Encrypts `data` in place; the tag to send after it.
#[must_use]
pub fn seal(key: &[u8; KEY], nonce: &[u8; NONCE], aad: &[u8], data: &mut [u8]) -> [u8; TAG] {
    let mut c = ChaCha::<20>::new(key, nonce);
    stream(&c, data);
    let t = tag(&c, aad, data);
    c.wipe();
    t
}

/// Checks `tag` and only then decrypts `data` in place; `false` (the
/// data left as it came) for a record that is not genuine.
#[must_use]
pub fn open(
    key: &[u8; KEY],
    nonce: &[u8; NONCE],
    aad: &[u8],
    data: &mut [u8],
    tag_in: &[u8; TAG],
) -> bool {
    let mut c = ChaCha::<20>::new(key, nonce);
    let ok = crate::ct_eq(&tag(&c, aad, data), tag_in);
    if ok {
        stream(&c, data);
    }
    c.wipe();
    ok
}

#[cfg(test)]
mod tests {
    use super::{open, seal};
    use crate::poly1305::Poly1305;

    fn hex(s: &str) -> std::vec::Vec<u8> {
        (0..s.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap())
            .collect()
    }

    #[test]
    fn poly1305_matches_rfc_8439_2_5_2_in_any_pieces() {
        let k: [u8; 32] = hex("85d6be7857556d337f4452fe42d506a80103808afb0db2fd4abff6af4149f51b")
            .try_into()
            .unwrap();
        let m = b"Cryptographic Forum Research Group";
        let want = hex("a8061dc1305136c6c22b8baf0c0127a9");
        assert_eq!(Poly1305::mac(&k, m).to_vec(), want);
        for cut in [1, 15, 16, 17, 33] {
            let mut p = Poly1305::new(&k);
            p.update(&m[..cut]);
            p.update(&m[cut..]);
            assert_eq!(p.finish().to_vec(), want, "cut at {cut}");
        }
    }

    #[test]
    fn poly1305_reduces_a_sum_past_p() {
        // RFC 8439 A.3 #5 and #6: h at and past 2^130 - 5
        let mut k = [0u8; 32];
        k[0] = 2;
        assert_eq!(
            Poly1305::mac(&k, &[0xFF; 16]).to_vec(),
            hex("03000000000000000000000000000000")
        );
        let mut k = [0u8; 32];
        k[16] = 0xFF;
        k[17..32].fill(0xFF);
        k[0] = 2;
        let mut m = [0u8; 16];
        m[0] = 2;
        assert_eq!(
            Poly1305::mac(&k, &m).to_vec(),
            hex("03000000000000000000000000000000")
        );
    }

    #[test]
    fn the_aead_matches_rfc_8439_2_8_2_and_refuses_any_change() {
        let key: [u8; 32] = core::array::from_fn(|i| 0x80 + i as u8);
        let nonce: [u8; 12] = hex("070000004041424344454647").try_into().unwrap();
        let aad = hex("50515253c0c1c2c3c4c5c6c7");
        let pt: &[u8] = b"Ladies and Gentlemen of the class of '99: If I could offer you only one tip for the future, sunscreen would be it.";
        let mut d = pt.to_vec();
        let t = seal(&key, &nonce, &aad, &mut d);
        assert_eq!(
            d,
            hex(concat!(
                "d31a8d34648e60db7b86afbc53ef7ec2a4aded51296e08fea9e2b5a736ee62d6",
                "3dbea45e8ca9671282fafb69da92728b1a71de0a9e060b2905d6a5b67ecd3b36",
                "92ddbd7f2d778b8c9803aee328091b58fab324e4fad675945585808b4831d7bc",
                "3ff4def08e4b7a9de576d26586cec64b6116"
            ))
        );
        assert_eq!(t.to_vec(), hex("1ae10b594f09e26a7e902ecbd0600691"));
        // opened: the plaintext back
        let mut o = d.clone();
        assert!(open(&key, &nonce, &aad, &mut o, &t));
        assert_eq!(o, pt);
        // a bit flipped anywhere: refused, the data untouched
        for i in [0, 57, d.len() - 1] {
            let mut bad = d.clone();
            bad[i] ^= 1;
            let before = bad.clone();
            assert!(!open(&key, &nonce, &aad, &mut bad, &t));
            assert_eq!(bad, before);
        }
        let mut bad_aad = aad.clone();
        bad_aad[3] ^= 0x80;
        assert!(!open(&key, &nonce, &bad_aad, &mut d.clone(), &t));
        let mut bad_tag = t;
        bad_tag[15] ^= 1;
        assert!(!open(&key, &nonce, &aad, &mut d.clone(), &bad_tag));
        // empty message, empty aad: a tag still
        let mut e = [];
        let t0 = seal(&key, &nonce, &[], &mut e);
        assert!(open(&key, &nonce, &[], &mut [], &t0));
    }

    /// Sealed by Python's `cryptography` 49 (OpenSSL) with seeded random
    /// keys, nonces, aad and messages of lengths 0 to 200 (every padding
    /// case and several blocks): (key, nonce, aad, plaintext,
    /// ciphertext and tag).
    const OPENSSL: [(&str, &str, &str, &str, &str); 9] = [
        (
            "999991fd17054f74f65e1b7ccbfd59aede06eec4b87037b69bfa4a3d76203a08",
            "9c853ded7b6de7c810c98af5",
            "",
            "",
            "7e9923c770625a40e6dad432c3c996d0",
        ),
        (
            "6d2ba8e077d2f1ea40d019365f449c30d974c0ecf90d57669abb3acc4a4d3a79",
            "6ffbc252d6db446b668c8427",
            "",
            "0b",
            "e5e4f8b3076003e35eba296452c8065ac2",
        ),
        (
            "5e8554230ece5206aad5dc6cbb5644e2b55ac6359837e109b0b7ba52f299c4d1",
            "3383da74ea5c080d182c181f",
            "4e9dda",
            "0eff8c7f94607c47cc4145e7d77149",
            "dee73300fb83cf6d2ae378e523bc05194294f9c0d486cc09091da83b0bdca3",
        ),
        (
            "a3f64f2b1f2fac61d0bb2e5848f62c43b3486a2866c212f79d13009c62458d4b",
            "4f1c0ef1ffe0897ab2def984",
            "2956be144da33c3fd524590844bdbe01",
            "51b328b9cbbb551b900d9f330cf80ff9",
            "f0183b918d946f7057b6cf5b7c10f54d24d5b366b58f2641494e3b681a03d4af",
        ),
        (
            "59f33591d0f44afcd54b60306201596668031ac5d1ab6d0b429d86e91d19d0d1",
            "cdc108bac8eb449b3d72d8af",
            "e4",
            "41e0d997bf1f393eea5d921ffb3dd06568",
            "8e0c4839921a27ff02d7895d8ce0ed8fbe9f3a5d73646db66835830091521661a9",
        ),
        (
            "8a9f82128e072dea717ae6644ee45e03373deb594ba324d12d245b0495b2b641",
            "71ad720e772f66796a6013a4",
            "c0504ea272efde",
            "af98f383fa1ff2b0ea9a886e25c5cc96e6057b8847d845d0b8818da4d36dc14c36933bede96a70a4416d6c35298dd5a88ca20f22ad13ce27ceef2885898f47",
            "9ea0cd8a181af7edd7556167d9bc92e67e0aa326ad822c6da374a6fb980d058b2c819084a8cd0afac5e453138cc94c2e4374fa0a6367647319d0b91c4436871915099c641133ab32405015c1250749",
        ),
        (
            "d0766dd2af9d9b1fe36545da5cd78882abd5cc45b0bdf7e7dae31939df9dc664",
            "b6aa437ec284d732edf8db02",
            "",
            "fd56d8d3918161929385707074010f4bdee364dbf0025a868e6b60b8cc7a869978fdc1bb8963e63336d01dc25838ad3a0f468d733e6076bd7040689f1b08495d",
            "11a476ebf7a3b25a859bbbe27b88f32d701492135ea92f77945ea092e4f973944858094a45f120870e292e16d3b6367e40c66a19703c719287605306a314ef983ef5adb940d723b38e17322e9a8200d5",
        ),
        (
            "2c1326d24e3e8d21605f739da63c186c8f4549682c0a18d944aff74c6b7bd459",
            "c5c07eb85c8d3cefce15fb71",
            "7471090cfdc9f0b73ce4f96871",
            "326b3fe4d767c5ca6bc44dc051cbe857abf65f6cc86e4aac0e2ead3d7922242baa556875b1f11b1ae1cb2a5eea6dc22a1d4b63ee257f3db4e6216218809b54c49b",
            "ced8f4df29cc542c385860aa0b64eca349fc5cdfef0f157cfcc881954f8819c82ae1805083c216cff35fb7e1f0af41fc2da86282e9d51a0df3cca485f278ef19f86915f9e0b16817af7e31a218e58995d0",
        ),
        (
            "39a7d0584a44b839d8d07949bda0669be40874cb566b070e14b0978c2dc3e2be",
            "cd25bf5efff701c7e7ace846",
            "361de37428c9607fc7a275850c379b6bbb3a3c8e46816f2b5732c9c117",
            "3520d8ea380a02f6decdd8f3080455e3105c6a60d91118788586f38b93948223522ed5fd2d7a6eda8a303c327e4dab7155fdc74b40bfe0f15001894d63b1713c53c58eacc00e55b99297a831ee6fd040982825c7adb27611da4f98d17d9cf658a01a6c1b7376b99049b5915db7c450db2579e3f8abde9f0da1e81e53604336f9f0980598d0b4314b059cd3c975d833988142410d84f1e6e259ba04589486ea090c9e801a08d8c2a4a3fefb096afe3f1c93b5b3c1d6a1f4c382d280433b9ff0b8b4635992c1c6ad4b",
            "30f4933d4a941df2091910bca643b2203575aef1cb02ca45c1255bc8fd3d39894361caa776980f4d78ee7650f21904e4ce2cd2900428cc6831afaa5465128c634844331f6c0dedf87676e8314ab4441bc4931129d7c4a7cba2bddb62629414e90c19ccd6fe8b7be6ab612dd1c5d2d025f53e6b39f28ac9e78c119bfebc47adf1f00fb677d491873d98b0bec68dc1662283b69d1ba157f52891fbb5cdb276f6c03988fefd5ec41d4d3250d78b86ac23b535933689c9f4ea701818b7801fb896033e5ce514988a906c3438e96b562e4bddc49844345db1fc16",
        ),
    ];

    #[test]
    fn it_agrees_with_openssl_on_every_padding_case() {
        for (k, n, a, p, c) in OPENSSL {
            let key: [u8; 32] = hex(k).try_into().unwrap();
            let nonce: [u8; 12] = hex(n).try_into().unwrap();
            let (aad, pt, ct) = (hex(a), hex(p), hex(c));
            let mut d = pt.clone();
            let t = seal(&key, &nonce, &aad, &mut d);
            assert_eq!([d.as_slice(), &t].concat(), ct, "{} bytes", pt.len());
            let (body, tag) = ct.split_at(ct.len() - 16);
            let mut o = body.to_vec();
            assert!(open(&key, &nonce, &aad, &mut o, tag.try_into().unwrap()));
            assert_eq!(o, pt);
        }
    }
}
