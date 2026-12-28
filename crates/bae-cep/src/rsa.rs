//! RSA signature verification, PKCS #1 v1.5 with the public key of an X.509
//! certificate: what the XML signature of a CEP bundle needs. Big numbers
//! are little-endian 32-bit limbs, multiplied in Montgomery form.

/// The hash a signature covers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hash {
    Sha1,
    Sha256,
}

impl Hash {
    /// The DER `DigestInfo` before the digest (RFC 8017, 9.2).
    fn digest_info(self) -> &'static [u8] {
        match self {
            Hash::Sha1 => &[
                0x30, 0x21, 0x30, 0x09, 0x06, 0x05, 0x2b, 0x0e, 0x03, 0x02, 0x1a, 0x05, 0x00, 0x04,
                0x14,
            ],
            Hash::Sha256 => &[
                0x30, 0x31, 0x30, 0x0d, 0x06, 0x09, 0x60, 0x86, 0x48, 0x01, 0x65, 0x03, 0x04, 0x02,
                0x01, 0x05, 0x00, 0x04, 0x20,
            ],
        }
    }
}

/// `rsaEncryption` (1.2.840.113549.1.1.1).
const RSA_ENCRYPTION: &[u8] = &[0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x01, 0x01, 0x01];

/// A DER element: its tag, its contents and what follows it.
pub(crate) fn der(input: &[u8]) -> Option<(u8, &[u8], &[u8])> {
    let (&tag, rest) = input.split_first()?;
    let (&first, rest) = rest.split_first()?;
    let (len, rest) = if first < 0x80 {
        (usize::from(first), rest)
    } else {
        let n = usize::from(first & 0x7f);
        if n == 0 || n > 4 || rest.len() < n {
            return None;
        }
        let len = rest[..n]
            .iter()
            .fold(0usize, |a, &b| a << 8 | usize::from(b));
        (len, &rest[n..])
    };
    (rest.len() >= len).then(|| (tag, &rest[..len], &rest[len..]))
}

/// The RSA public key of DER certificate `cert`: modulus and exponent,
/// big-endian.
pub fn public_key(cert: &[u8]) -> Option<(&[u8], &[u8])> {
    let Some((0x30, cert, _)) = der(cert) else {
        return None;
    };
    let Some((0x30, tbs, _)) = der(cert) else {
        return None;
    };
    let (tag, _, after_version) = der(tbs)?;
    let mut rest = if tag == 0xa0 { after_version } else { tbs };
    // Serial number, signature algorithm, issuer, validity, subject.
    for _ in 0..5 {
        rest = der(rest)?.2;
    }
    let Some((0x30, key_info, _)) = der(rest) else {
        return None;
    };
    let Some((0x30, algorithm, key_info)) = der(key_info) else {
        return None;
    };
    let Some((0x06, RSA_ENCRYPTION, _)) = der(algorithm) else {
        return None;
    };
    let Some((0x03, [0, key @ ..], _)) = der(key_info) else {
        return None;
    };
    let Some((0x30, key, _)) = der(key) else {
        return None;
    };
    let Some((0x02, modulus, key)) = der(key) else {
        return None;
    };
    let Some((0x02, exponent, _)) = der(key) else {
        return None;
    };
    Some((unsigned(modulus), unsigned(exponent)))
}

/// When DER certificate `cert` is valid: its notBefore and notAfter, in
/// seconds since 1970 (UTC).
pub fn validity(cert: &[u8]) -> Option<(i64, i64)> {
    let Some((0x30, cert, _)) = der(cert) else {
        return None;
    };
    let Some((0x30, tbs, _)) = der(cert) else {
        return None;
    };
    let (tag, _, after_version) = der(tbs)?;
    let mut rest = if tag == 0xa0 { after_version } else { tbs };
    // Serial number, signature algorithm, issuer.
    for _ in 0..3 {
        rest = der(rest)?.2;
    }
    let Some((0x30, validity, _)) = der(rest) else {
        return None;
    };
    let (tag, from, rest) = der(validity)?;
    let not_before = time(tag, from)?;
    let (tag, until, _) = der(rest)?;
    Some((not_before, time(tag, until)?))
}

/// A DER UTCTime (`YYMMDDHHMM[SS]Z`, tag 0x17) or GeneralizedTime
/// (`YYYYMMDDHHMMSS[.fff]Z`, tag 0x18), in seconds since 1970 (UTC).
pub(crate) fn time(tag: u8, text: &[u8]) -> Option<i64> {
    let text = std::str::from_utf8(text).ok()?.strip_suffix('Z')?;
    let text = text.split('.').next()?;
    let (year, rest) = match tag {
        0x17 => {
            let yy: i64 = text.get(..2)?.parse().ok()?;
            (if yy < 50 { 2000 + yy } else { 1900 + yy }, &text[2..])
        }
        0x18 => (text.get(..4)?.parse().ok()?, &text[4..]),
        _ => return None,
    };
    let field = |i: usize| -> Option<i64> { rest.get(i..i + 2)?.parse().ok() };
    let (month, day, hour, minute) = (field(0)?, field(2)?, field(4)?, field(6)?);
    let second = if rest.len() >= 10 { field(8)? } else { 0 };
    // Days since 1970-01-01 of the civil date (proleptic Gregorian).
    let y = if month <= 2 { year - 1 } else { year };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * ((month + 9) % 12) + 2) / 5 + day - 1;
    let days = era * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719_468;
    Some(days * 86_400 + hour * 3_600 + minute * 60 + second)
}

/// A DER INTEGER's magnitude: without the 0 byte that keeps it positive.
fn unsigned(n: &[u8]) -> &[u8] {
    match n {
        [0, rest @ ..] => rest,
        n => n,
    }
}

/// Whether `signature` is the RSASSA-PKCS1-v1_5 signature of `digest`
/// (made with `hash`) by the key of DER certificate `cert`.
pub fn verify(cert: &[u8], signature: &[u8], hash: Hash, digest: &[u8]) -> bool {
    let Some((modulus, exponent)) = public_key(cert) else {
        return false;
    };
    match pow_mod(signature, exponent, modulus) {
        Some(encoded) => encoded == encode(hash, digest, modulus.len()),
        None => false,
    }
}

/// EMSA-PKCS1-v1_5: `00 01 FF … FF 00 DigestInfo digest`, `len` bytes.
fn encode(hash: Hash, digest: &[u8], len: usize) -> Vec<u8> {
    let info = hash.digest_info();
    let pad = len.saturating_sub(info.len() + digest.len() + 3);
    let mut out = vec![0x00, 0x01];
    out.extend(std::iter::repeat_n(0xff, pad));
    out.push(0x00);
    out.extend_from_slice(info);
    out.extend_from_slice(digest);
    out
}

/// Signs `digest` with private exponent `private` and `modulus` (big-endian):
/// the test signer's bundles ([`crate::signature::sign`]).
#[cfg(any(test, feature = "test-signing"))]
pub fn sign(modulus: &[u8], private: &[u8], hash: Hash, digest: &[u8]) -> Vec<u8> {
    pow_mod(&encode(hash, digest, modulus.len()), private, modulus)
        .expect("a message below the modulus")
}

/// `base ^ exponent mod modulus`, big-endian, `modulus.len()` bytes; `None`
/// when `base` is not below an odd `modulus`.
pub(crate) fn pow_mod(base: &[u8], exponent: &[u8], modulus: &[u8]) -> Option<Vec<u8>> {
    let m = Modulus::new(limbs(modulus))?;
    let base = limbs(base);
    if base.len() > m.n.len() {
        return None;
    }
    let mut x = base;
    x.resize(m.n.len(), 0);
    if !less(&x, &m.n) {
        return None;
    }
    let x = m.mul(&x, &m.rr);
    let mut one = vec![0; m.n.len()];
    one[0] = 1;
    let mut acc = m.mul(&one, &m.rr);
    for byte in exponent {
        for bit in (0..8).rev() {
            acc = m.mul(&acc, &acc);
            if byte >> bit & 1 == 1 {
                acc = m.mul(&acc, &x);
            }
        }
    }
    let result = m.mul(&acc, &one);
    let mut out: Vec<u8> = result.iter().rev().flat_map(|l| l.to_be_bytes()).collect();
    let skip = out.len() - modulus.len();
    out.drain(..skip);
    Some(out)
}

/// Big-endian bytes as little-endian limbs (no leading zero limbs).
fn limbs(bytes: &[u8]) -> Vec<u32> {
    let mut out: Vec<u32> = bytes
        .rchunks(4)
        .map(|c| c.iter().fold(0u32, |a, &b| a << 8 | u32::from(b)))
        .collect();
    while out.len() > 1 && out.last() == Some(&0) {
        out.pop();
    }
    out
}

fn less(a: &[u32], b: &[u32]) -> bool {
    a.iter().rev().cmp(b.iter().rev()) == std::cmp::Ordering::Less
}

fn sub_in_place(a: &mut [u32], b: &[u32]) {
    let mut borrow = 0u64;
    for (x, &y) in a.iter_mut().zip(b) {
        let d = u64::from(*x)
            .wrapping_sub(u64::from(y))
            .wrapping_sub(borrow);
        *x = d as u32;
        borrow = d >> 63;
    }
}

/// An odd modulus with its Montgomery constants (R = 2^(32·limbs)).
struct Modulus {
    n: Vec<u32>,
    /// -n⁻¹ mod 2³².
    n0: u32,
    /// R² mod n.
    rr: Vec<u32>,
}

impl Modulus {
    fn new(n: Vec<u32>) -> Option<Self> {
        if n[0] & 1 == 0 {
            return None;
        }
        let mut inv = 1u32;
        for _ in 0..5 {
            inv = inv.wrapping_mul(2u32.wrapping_sub(n[0].wrapping_mul(inv)));
        }
        // R² mod n by doubling 1 (2·32·limbs times).
        let mut rr = vec![0u32; n.len()];
        rr[0] = 1;
        for _ in 0..64 * n.len() {
            let mut carry = 0;
            for limb in rr.iter_mut() {
                let next = *limb >> 31;
                *limb = *limb << 1 | carry;
                carry = next;
            }
            if carry == 1 || !less(&rr, &n) {
                sub_in_place(&mut rr, &n);
            }
        }
        Some(Modulus {
            n0: inv.wrapping_neg(),
            n,
            rr,
        })
    }

    /// a·b·R⁻¹ mod n (CIOS), for a, b below n.
    fn mul(&self, a: &[u32], b: &[u32]) -> Vec<u32> {
        let s = self.n.len();
        let mut t = vec![0u32; s + 2];
        for &bi in b {
            let mut carry = 0u64;
            for j in 0..s {
                let x = u64::from(t[j]) + u64::from(a[j]) * u64::from(bi) + carry;
                t[j] = x as u32;
                carry = x >> 32;
            }
            let x = u64::from(t[s]) + carry;
            t[s] = x as u32;
            t[s + 1] = (x >> 32) as u32;
            let m = t[0].wrapping_mul(self.n0);
            let mut carry = (u64::from(t[0]) + u64::from(m) * u64::from(self.n[0])) >> 32;
            for j in 1..s {
                let x = u64::from(t[j]) + u64::from(m) * u64::from(self.n[j]) + carry;
                t[j - 1] = x as u32;
                carry = x >> 32;
            }
            let x = u64::from(t[s]) + carry;
            t[s - 1] = x as u32;
            t[s] = t[s + 1] + (x >> 32) as u32;
            t[s + 1] = 0;
        }
        if t[s] != 0 || !less(&t[..s], &self.n) {
            let (low, _) = t.split_at_mut(s);
            sub_in_place(low, &self.n);
        }
        t.truncate(s);
        t
    }
}

/// The test signer (`test-signing`): a 2048-bit key made with OpenSSL for
/// BAE's tests only, and its self-signed certificate.
#[cfg(any(test, feature = "test-signing"))]
pub mod test_signer {
    /// The certificate, DER in base64.
    pub const CERTIFICATE: &str = concat!(
        "MIICsjCCAZoCCQCymrdcQCXhqTANBgkqhkiG9w0BAQsFADAaMRgwFgYDVQQDDA9CQUUgdGVzdCBzaWdu",
        "ZXIwIBcNMjYxMjA4MTI1MDE2WhgPMjEyNjExMTQxMjUwMTZaMBoxGDAWBgNVBAMMD0JBRSB0ZXN0IHNp",
        "Z25lcjCCASIwDQYJKoZIhvcNAQEBBQADggEPADCCAQoCggEBAJx9Z1Z5z+fB2Eije94PaZH2Oz+OKZMn",
        "tMJL9YJJU1cG0yyG8jXWwdeSZB01g2UH2u8J58EAAu88zYHcv+DfEkqy3t86J8YAEYomzBG9nEtDtDZx",
        "pg4oIA8I3ynEgGv0HoJlj7KmKjgoAzuWN1VS0NassWb8uO7O/Vmhu249i1lAQSEsEMno+Gw4DSsFK4d0",
        "jZWy8GX9JpTZcB3X1x99YuhdcgtxhvBIqgZVunpqoc4s7VtyuOvu8hhz6DZQezu0mkGPsUD9YqlD/le4",
        "r6t2SDSU0M1c1ZwDuxPaIqq+kuBnIKcAH0PflrnElq2y4NMrZ4AuBDMYIx6licDaKOCxBBECAwEAATAN",
        "BgkqhkiG9w0BAQsFAAOCAQEAXAcpWweo8/7LASleOnuoo5BN55lnAAYxsINCpu5dhQERTrb6giTalNvx",
        "dWt3PoV9BQqBnz1vRn0lTpnIh0tzUlWPlK8dLyFz6syxDw023m6OfPcIq43mW5jEJDDeg9SIlqz0gIW4",
        "TpzrODm73O/RU3rb64FpT93OwJP4cUGgrV8QRgaHzAxtJZiMyrOXhDy4KIdS9DPDrOtGChK16U1IB/Kn",
        "i+C/rToV/PvbwTQDdJ5ZpPydbSKlien2lECDe/0LKSvcqWCEGPYYKBGIAdpfOWmnjLpy2g4q1hQ7P7vj",
        "nGJF9WqQ3BgCLbZpUbDXAB74hN3grMLdak3eb8cQzmfxmQ==",
    );
    /// Modulus and private exponent, hexadecimal.
    pub const MODULUS: &str = concat!(
        "9c7d675679cfe7c1d848a37bde0f6991f63b3f8e299327b4c24bf58249535706d32c86f235d6c1d7",
        "92641d35836507daef09e7c10002ef3ccd81dcbfe0df124ab2dedf3a27c600118a26cc11bd9c4b43",
        "b43671a60e28200f08df29c4806bf41e82658fb2a62a3828033b96375552d0d6acb166fcb8eecefd",
        "59a1bb6e3d8b594041212c10c9e8f86c380d2b052b87748d95b2f065fd2694d9701dd7d71f7d62e8",
        "5d720b7186f048aa0655ba7a6aa1ce2ced5b72b8ebeef21873e836507b3bb49a418fb140fd62a943",
        "fe57b8afab76483494d0cd5cd59c03bb13da22aabe92e06720a7001f43df96b9c496adb2e0d32b67",
        "802e043318231ea589c0da28e0b10411",
    );
    pub const PRIVATE_EXPONENT: &str = concat!(
        "50b22e0e9ec4022ba89f5486746d1830677c07fb041f5913523a1f40ef14e5c4a432cae7adb1afc5",
        "bd3c98ff56614bdaaef739a6019e81c5a5e7b870cdc1da49e0d122e5774b180ff360ac4cddacf1f6",
        "d8c0567c9dc23d3de38248a486e0a442f354f1f3dad1dca16d8155a5f4febea864e71a476a09e37d",
        "2bb245d7c42ece77904726a58b398ac07a64f8821de9fdcdd88d7ea8bd9f0c916ce8ca6bfe91c6d6",
        "fb9ab13c65569bf34a9dd5da894639fa36ed8bf4cbab8f64ff718a6731de62212ae9e72d8b822b12",
        "25d9010c080f4785648485ee98b152c4b46a6aeed2b30c28a41d072eb85965b9621119b6a5495814",
        "5a41690d0828eaa605522fd6bc1ce89d",
    );

    /// Big-endian bytes of hexadecimal `hex`.
    pub fn bytes(hex: &str) -> Vec<u8> {
        let hex = if hex.len() % 2 == 1 {
            format!("0{hex}")
        } else {
            hex.to_owned()
        };
        hex.as_bytes()
            .chunks(2)
            .map(|p| u8::from_str_radix(std::str::from_utf8(p).unwrap(), 16).unwrap())
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sha1::Sha1;
    use sha2::{Digest as _, Sha256};

    /// "hello" signed by OpenSSL with the test key (`openssl dgst -sign`).
    const HELLO_SHA1: &str = concat!(
        "OvQNofmbGxUxT3XtASDQKoh1Ag1NWfN0wGcA+gzg692+bcwRRrbQV9iCkXP32SauSOKIlB8obl1kPkAM",
        "6JqqYCovr7JCmSYAEg5BNP+6rCkZPjqhyQafPMHQEpGS3yt01a5+fOWuuelL/hy4QxfUbIJYMmCXpRWw",
        "M2T7+WU/J2jOyCg5M5gEFU/Nuo+zshB+x+OwR9DIOukvDMMDSZ3H/GkLcfG2y8iKjap8749JwqWflqFu",
        "bdGH5hukgMNNsn5gDt8yI06zPfH9AFKr35w6iwinjsrknAedcgH09SvDs9thS4byjbyQCx0PX0NlVHsS",
        "Tq8iSZwp//HoD+DXoO8Igw==",
    );
    const HELLO_SHA256: &str = concat!(
        "b86Mzw3gYCABK9m80nZqQI4M6g/ybWLc1TfTTMp3yQllTfmoVWbIcbmKLpMAFPyn5Q2/u5NhTLX+K8rB",
        "HsAiIs5cx28gUf62aLVl3NihUmSCOnTjsE53iEHGspEwPF6a3hgK9EBzbSIT3lVIbOczbKc3khPHEj/Y",
        "8208hFfA9w/LqoEXaqZ75K7SaPDdBdii8hlromLkcXIfNAQ2wNEPF7AQ6TjSDaM0waof01hG31VIHh84",
        "qRB45+sQlnrTRIDseoQZQZbjdLysqzSWaMMUZ7eFeaM3Xuf86PLSjDqdnYlp5/ntHmuxMBjnfY611Bvg",
        "UCiJGtyUQZpQB32n9VDQHA==",
    );

    #[test]
    fn certificate_validity_and_der_times() {
        let cert = crate::fs::base64_decode(test_signer::CERTIFICATE).unwrap();
        // openssl x509 -startdate -enddate: Dec 8 12:50:16 2026, Nov 14
        // 12:50:16 2126 GMT.
        assert_eq!(validity(&cert), Some((1_796_734_216, 4_950_334_216)));
        assert_eq!(time(0x18, b"20251010073233Z"), Some(1_760_081_553));
        assert_eq!(time(0x18, b"20251010073233.25Z"), Some(1_760_081_553));
        assert_eq!(time(0x17, b"231103000000Z"), Some(1_698_969_600));
        assert_eq!(time(0x17, b"991231235959Z"), Some(946_684_799));
        assert_eq!(time(0x17, b"5001010000Z"), Some(-631_152_000));
        assert_eq!(time(0x18, b"20251010073233"), None);
    }

    #[test]
    fn openssl_signatures_verify() {
        let cert = crate::fs::base64_decode(test_signer::CERTIFICATE).unwrap();
        let (modulus, exponent) = public_key(&cert).unwrap();
        assert_eq!(modulus, test_signer::bytes(test_signer::MODULUS));
        assert_eq!(exponent, [1, 0, 1]);
        let sha1 = Sha1::digest(b"hello");
        let sha256 = Sha256::digest(b"hello");
        let sig1 = crate::fs::base64_decode(HELLO_SHA1).unwrap();
        let sig256 = crate::fs::base64_decode(HELLO_SHA256).unwrap();
        assert!(verify(&cert, &sig1, Hash::Sha1, &sha1));
        assert!(verify(&cert, &sig256, Hash::Sha256, &sha256));
        assert!(!verify(&cert, &sig1, Hash::Sha256, &sha256));
        assert!(!verify(
            &cert,
            &sig256,
            Hash::Sha256,
            &Sha256::digest(b"hellO")
        ));
        let mut forged = sig256.clone();
        forged[100] ^= 1;
        assert!(!verify(&cert, &forged, Hash::Sha256, &sha256));
        // The test signer signs as OpenSSL does (PKCS #1 v1.5 is deterministic).
        let private = test_signer::bytes(test_signer::PRIVATE_EXPONENT);
        assert_eq!(sign(modulus, &private, Hash::Sha256, &sha256), sig256);
        assert!(public_key(b"\x30\x03\x02\x01\x01").is_none());
    }
}
