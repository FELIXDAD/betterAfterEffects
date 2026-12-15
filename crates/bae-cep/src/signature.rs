//! A bundle's signature, `META-INF/signatures.xml` (Adobe's ZXPSignCmd): an
//! XML signature (RSA-SHA1, by the certificate it carries) over a manifest
//! of the bundle's files and their digests. As in AE 26.2 (measured), a
//! signed bundle loads only when the signature is the certificate's, the
//! files are the ones signed (none changed, added or removed) and the
//! certificate is valid today, or its XAdES timestamp (ZXPSignCmd `-tsa`)
//! shows the signature was made while it was; unless PlayerDebugMode is on.
//! Like CEP, any certificate will do whoever issued it (ZXPSignCmd's
//! self-signed ones too), and RSA-SHA256 signatures are refused.
//! [`check`] reads every file (tens of milliseconds a bundle, more from a
//! cold disk): run it off the UI thread.

use std::collections::HashSet;
use std::path::{Component, Path, PathBuf};

use roxmltree::Node;
use sha1::Sha1;
use sha2::{Digest as _, Sha256, Sha384, Sha512};

use crate::c14n::{canonical, compact};
use crate::rsa::{self, Hash};

/// Where the signature is.
pub const SIGNATURES: &str = "META-INF/signatures.xml";

const DSIG: &str = "http://www.w3.org/2000/09/xmldsig#";
const C14N: &str = "http://www.w3.org/TR/2001/REC-xml-c14n-20010315";
const SHA1: &str = "http://www.w3.org/2000/09/xmldsig#sha1";
const SHA256: &str = "http://www.w3.org/2001/04/xmlenc#sha256";
const RSA_SHA1: &str = "http://www.w3.org/2000/09/xmldsig#rsa-sha1";
/// The name newer ZXPSignCmd signatures (AE's own bundles) give RSA-SHA1.
const RSA_SHA1_CORE: &str = "http://www.w3.org/TR/xmldsig-core#rsa-sha1";

/// Digest algorithms of a timestamp's message imprint (DER OIDs).
const SHA1_OID: &[u8] = &[0x2b, 0x0e, 0x03, 0x02, 0x1a];
const SHA256_OID: &[u8] = &[0x60, 0x86, 0x48, 0x01, 0x65, 0x03, 0x04, 0x02, 0x01];
const SHA384_OID: &[u8] = &[0x60, 0x86, 0x48, 0x01, 0x65, 0x03, 0x04, 0x02, 0x02];
const SHA512_OID: &[u8] = &[0x60, 0x86, 0x48, 0x01, 0x65, 0x03, 0x04, 0x02, 0x03];

/// What a bundle's signature says.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Signature {
    Missing,
    /// Signed by its certificate, and the files are the ones signed.
    Matches,
    /// Why not.
    Broken(String),
}

/// Checks the signature of the bundle in `folder` and its files.
pub fn check(folder: &Path) -> Signature {
    let Ok(text) = std::fs::read_to_string(folder.join(SIGNATURES)) else {
        return Signature::Missing;
    };
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64);
    match verify(folder, &text, now) {
        Ok(()) => Signature::Matches,
        Err(why) => Signature::Broken(why),
    }
}

/// `secs` (since 1970, UTC) as `YYYY-MM-DD`.
fn date(secs: i64) -> String {
    let z = secs.div_euclid(86_400) + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!("{year:04}-{month:02}-{day:02}")
}

/// When the signature's XAdES timestamp says it was made: the time of its
/// RFC 3161 token, when the token stamps this signature (its message
/// imprint is the digest of the canonical SignatureValue).
fn timestamp(signature: Node<'_, '_>) -> Option<i64> {
    use rsa::der;
    let value = child(signature, "SignatureValue")?;
    let token = signature
        .descendants()
        .find(|n| n.tag_name().name() == "EncapsulatedTimeStamp")?;
    let cms = base64_of(Some(token))?;
    // ContentInfo { contentType, [0] SignedData { version, digestAlgorithms,
    // encapContentInfo { eContentType, [0] OCTET STRING TSTInfo } … } }.
    let (_, info, _) = der(&cms)?;
    let (_, explicit, _) = der(der(info)?.2)?;
    let (_, signed_data, _) = der(explicit)?;
    let rest = der(der(signed_data)?.2)?.2;
    let (_, encapsulated, _) = der(rest)?;
    let (_, content, _) = der(der(encapsulated)?.2)?;
    let (_, tst_info, _) = der(content)?;
    // TSTInfo { version, policy, messageImprint { algorithm, hashed },
    // serialNumber, genTime … }.
    let (_, tst_info, _) = der(tst_info)?;
    let rest = der(der(tst_info)?.2)?.2;
    let (_, imprint, rest) = der(rest)?;
    let (_, algorithm, hashed) = der(imprint)?;
    let (_, oid, _) = der(algorithm)?;
    let (_, hashed, _) = der(hashed)?;
    let stamped = canonical(value);
    let digest = match oid {
        SHA1_OID => Sha1::digest(stamped.as_bytes()).to_vec(),
        SHA256_OID => Sha256::digest(stamped.as_bytes()).to_vec(),
        SHA384_OID => Sha384::digest(stamped.as_bytes()).to_vec(),
        SHA512_OID => Sha512::digest(stamped.as_bytes()).to_vec(),
        _ => return None,
    };
    if digest != hashed {
        return None;
    }
    let (tag, time, _) = der(der(rest)?.2)?;
    rsa::time(tag, time)
}

fn hash(bytes: &[u8], hash: Hash) -> Vec<u8> {
    match hash {
        Hash::Sha1 => Sha1::digest(bytes).to_vec(),
        Hash::Sha256 => Sha256::digest(bytes).to_vec(),
    }
}

fn child<'a, 'i>(node: Node<'a, 'i>, name: &str) -> Option<Node<'a, 'i>> {
    node.children().find(|n| n.has_tag_name((DSIG, name)))
}

/// The base64 contents of `node`, whitespace ignored.
fn base64_of(node: Option<Node<'_, '_>>) -> Option<Vec<u8>> {
    let text: String = node?.text()?.split_whitespace().collect();
    crate::fs::base64_decode(&text)
}

/// A reference's digest method and value.
fn digest_of(reference: Node<'_, '_>, name: &str) -> Result<(Hash, Vec<u8>), String> {
    let algorithm = child(reference, "DigestMethod").and_then(|n| n.attribute("Algorithm"));
    let hash = match algorithm {
        Some(SHA1) => Hash::Sha1,
        Some(SHA256) => Hash::Sha256,
        other => return Err(format!("{name}: digest {other:?} is not supported")),
    };
    let value = base64_of(child(reference, "DigestValue")).ok_or(format!("{name}: no digest"))?;
    Ok((hash, value))
}

/// Checks `text` (the signature of the bundle in `folder`) at `now`
/// (seconds since 1970, UTC).
fn verify(folder: &Path, text: &str, now: i64) -> Result<(), String> {
    let doc = roxmltree::Document::parse(text).map_err(|e| e.to_string())?;
    let signature = doc
        .descendants()
        .find(|n| n.has_tag_name((DSIG, "Signature")))
        .ok_or("no signature")?;
    let signed_info = child(signature, "SignedInfo").ok_or("no SignedInfo")?;
    let method =
        child(signed_info, "CanonicalizationMethod").and_then(|n| n.attribute("Algorithm"));
    if method != Some(C14N) {
        return Err(format!("canonicalization {method:?} is not supported"));
    }

    // What the signature covers: the manifest of files.
    let mut manifest = None;
    for reference in signed_info
        .children()
        .filter(|n| n.has_tag_name((DSIG, "Reference")))
    {
        let uri = reference.attribute("URI").unwrap_or_default();
        let id = uri
            .strip_prefix('#')
            .ok_or(format!("{uri}: not a part of the signature"))?;
        let transforms = child(reference, "Transforms")
            .into_iter()
            .flat_map(|t| t.children().filter(|n| n.has_tag_name((DSIG, "Transform"))));
        for transform in transforms {
            let algorithm = transform.attribute("Algorithm");
            if algorithm != Some(C14N) {
                return Err(format!("{uri}: transform {algorithm:?} is not supported"));
            }
        }
        let target = doc
            .descendants()
            .find(|n| n.attribute("Id") == Some(id))
            .ok_or(format!("{uri} is missing"))?;
        let (method, digest) = digest_of(reference, uri)?;
        let matches = |form: String| hash(form.as_bytes(), method) == digest;
        if !matches(canonical(target)) && !matches(compact(target)) {
            return Err(format!("{uri} changed"));
        }
        if target.has_tag_name((DSIG, "Manifest")) {
            manifest = Some(target);
        }
    }
    let manifest = manifest.ok_or("no manifest of files")?;

    // Signed by a certificate it carries.
    let algorithm = child(signed_info, "SignatureMethod").and_then(|n| n.attribute("Algorithm"));
    // AE 26.2 refuses RSA-SHA256 signatures (measured).
    let method = match algorithm {
        Some(RSA_SHA1 | RSA_SHA1_CORE) => Hash::Sha1,
        other => return Err(format!("signature method {other:?} is not supported")),
    };
    let value = base64_of(child(signature, "SignatureValue")).ok_or("no signature value")?;
    let signed = [canonical(signed_info), compact(signed_info)].map(|f| hash(f.as_bytes(), method));
    let signer = signature
        .descendants()
        .filter(|n| n.has_tag_name((DSIG, "X509Certificate")))
        .filter_map(|n| base64_of(Some(n)))
        .find(|certificate| {
            signed
                .iter()
                .any(|digest| rsa::verify(certificate, &value, method, digest))
        })
        .ok_or("the signature is not its certificate's")?;
    let (from, until) = rsa::validity(&signer).ok_or("its certificate cannot be read")?;
    let valid = |t: i64| (from..=until).contains(&t);
    if !valid(now) && !timestamp(signature).is_some_and(valid) {
        return Err(if now < from {
            format!("its certificate is not valid before {}", date(from))
        } else {
            format!("its certificate expired on {}", date(until))
        });
    }

    // The files.
    let mut listed = HashSet::new();
    for reference in manifest
        .children()
        .filter(|n| n.has_tag_name((DSIG, "Reference")))
    {
        let uri = reference.attribute("URI").ok_or("a file without a name")?;
        let (method, digest) = digest_of(reference, uri)?;
        let relative = PathBuf::from(percent_decode(uri));
        if relative
            .components()
            .any(|c| !matches!(c, Component::Normal(_)))
        {
            return Err(format!("{uri}: not a file of the bundle"));
        }
        let bytes =
            std::fs::read(folder.join(&relative)).map_err(|_| format!("{uri} is missing"))?;
        if hash(&bytes, method) != digest {
            return Err(format!("{uri} changed"));
        }
        listed.insert(relative);
    }
    for file in files(folder, Path::new("")) {
        if !listed.contains(&file) {
            return Err(format!("{} is not signed", file.display()));
        }
    }
    Ok(())
}

/// The bundle's files under `relative`, relative to `folder`, except the
/// signature's folder and the folder views Finder and Explorer add.
fn files(folder: &Path, relative: &Path) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(folder.join(relative)) else {
        return Vec::new();
    };
    let mut found = Vec::new();
    for entry in entries.flatten() {
        let name = entry.file_name();
        let path = relative.join(&name);
        if path == Path::new("META-INF") || name == ".DS_Store" || name == "Thumbs.db" {
            continue;
        }
        if entry.file_type().is_ok_and(|t| t.is_dir()) {
            found.extend(files(folder, &path));
        } else {
            found.push(path);
        }
    }
    found
}

/// `%XX` escapes in a reference's URI.
fn percent_decode(uri: &str) -> String {
    let bytes = uri.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let hex = |b: u8| (b as char).to_digit(16);
        if bytes[i] == b'%'
            && let (Some(Some(hi)), Some(Some(lo))) = (
                bytes.get(i + 1).map(|b| hex(*b)),
                bytes.get(i + 2).map(|b| hex(*b)),
            )
        {
            out.push((hi * 16 + lo) as u8);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Signs the bundle in `folder` as ZXPSignCmd does, with BAE's test signer
/// ([`rsa::test_signer`]): for tests that need a signed bundle.
#[cfg(any(test, feature = "test-signing"))]
pub fn sign(folder: &Path) -> std::io::Result<()> {
    sign_as(folder, RSA_SHA1, Hash::Sha1)
}

/// [`sign`] with the signature method `method` (its URI), signing a digest
/// made with `digest`.
#[cfg(any(test, feature = "test-signing"))]
fn sign_as(folder: &Path, method: &str, digest: Hash) -> std::io::Result<()> {
    use rsa::test_signer::{CERTIFICATE, MODULUS, PRIVATE_EXPONENT, bytes};
    let canonical_in_signature = |xml: &str, name: &str| {
        let text = format!(r#"<Signature xmlns="{DSIG}">{xml}</Signature>"#);
        let doc = roxmltree::Document::parse(&text).expect("well-formed");
        let node = doc
            .descendants()
            .find(|n| n.has_tag_name(name))
            .expect("the element");
        canonical(node)
    };
    let mut list = files(folder, Path::new(""));
    list.sort();
    let mut references = String::new();
    for file in list {
        let digest = Sha256::digest(std::fs::read(folder.join(&file))?);
        let uri = file
            .components()
            .map(|c| {
                c.as_os_str()
                    .to_string_lossy()
                    .replace('%', "%25")
                    .replace(' ', "%20")
            })
            .collect::<Vec<_>>()
            .join("/");
        references.push_str(&format!(
            r#"<Reference URI="{uri}"><DigestMethod Algorithm="{SHA256}"/><DigestValue>{}</DigestValue></Reference>"#,
            crate::fs::base64_encode(&digest)
        ));
    }
    let manifest = format!(r#"<Manifest Id="PackageContents">{references}</Manifest>"#);
    let manifest_digest = Sha256::digest(canonical_in_signature(&manifest, "Manifest").as_bytes());
    let signed_info = format!(
        r##"<SignedInfo><CanonicalizationMethod Algorithm="{C14N}"/><SignatureMethod Algorithm="{method}"/><Reference Type="{DSIG}Manifest" URI="#PackageContents"><Transforms><Transform Algorithm="{C14N}"/></Transforms><DigestMethod Algorithm="{SHA256}"/><DigestValue>{}</DigestValue></Reference></SignedInfo>"##,
        crate::fs::base64_encode(&manifest_digest)
    );
    let signed = hash(
        canonical_in_signature(&signed_info, "SignedInfo").as_bytes(),
        digest,
    );
    let value = rsa::sign(&bytes(MODULUS), &bytes(PRIVATE_EXPONENT), digest, &signed);
    std::fs::create_dir_all(folder.join("META-INF"))?;
    std::fs::write(
        folder.join(SIGNATURES),
        format!(
            r#"<signatures><Signature xmlns="{DSIG}" Id="PackageSignature">{signed_info}<SignatureValue Id="PackageSignatureValue">{}</SignatureValue><KeyInfo><X509Data><X509Certificate>{CERTIFICATE}</X509Certificate></X509Data></KeyInfo><Object>{manifest}</Object></Signature></signatures>"#,
            crate::fs::base64_encode(&value)
        ),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A DER element.
    fn tlv(tag: u8, content: &[u8]) -> Vec<u8> {
        let mut out = vec![tag];
        match content.len() {
            n if n < 0x80 => out.push(n as u8),
            n if n < 0x100 => out.extend([0x81, n as u8]),
            n => out.extend([0x82, (n >> 8) as u8, n as u8]),
        }
        out.extend_from_slice(content);
        out
    }

    /// An RFC 3161 token (unsigned: BAE does not check the authority's
    /// signature) stamping `imprint` (SHA-256) at `time` (GeneralizedTime).
    fn token(imprint: &[u8], time: &str) -> String {
        let algorithm = [tlv(0x06, SHA256_OID), tlv(0x05, &[])].concat();
        let tst_info = tlv(
            0x30,
            &[
                tlv(0x02, &[1]),
                tlv(0x06, &[0x2a, 0x03]),
                tlv(0x30, &[tlv(0x30, &algorithm), tlv(0x04, imprint)].concat()),
                tlv(0x02, &[7]),
                tlv(0x18, time.as_bytes()),
            ]
            .concat(),
        );
        let encapsulated = tlv(
            0x30,
            &[
                tlv(
                    0x06,
                    &[
                        0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x01, 0x09, 0x10, 0x01, 0x04,
                    ],
                ),
                tlv(0xa0, &tlv(0x04, &tst_info)),
            ]
            .concat(),
        );
        let signed_data = tlv(
            0x30,
            &[
                tlv(0x02, &[3]),
                tlv(0x31, &[]),
                encapsulated,
                tlv(0x31, &[]),
            ]
            .concat(),
        );
        let info = tlv(
            0x30,
            &[
                tlv(
                    0x06,
                    &[0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x01, 0x07, 0x02],
                ),
                tlv(0xa0, &signed_data),
            ]
            .concat(),
        );
        crate::fs::base64_encode(&info)
    }

    /// The signature of `dir` with a XAdES timestamp (as ZXPSignCmd -tsa
    /// adds it, outside what is signed).
    fn with_timestamp(dir: &Path, token: &str) -> String {
        let signed = std::fs::read_to_string(dir.join(SIGNATURES)).unwrap();
        signed.replace(
            "</Signature>",
            &format!(
                r#"<Object xmlns:xades="http://uri.etsi.org/01903/v1.1.1#"><xades:QualifyingProperties><xades:UnsignedProperties><xades:UnsignedSignatureProperties><xades:SignatureTimeStamp><xades:HashDataInfo uri="SignatureValue"><Transforms><Transform Algorithm="{C14N}"/></Transforms><xades:EncapsulatedTimeStamp>{token}</xades:EncapsulatedTimeStamp></xades:HashDataInfo></xades:SignatureTimeStamp></xades:UnsignedSignatureProperties></xades:UnsignedProperties></xades:QualifyingProperties></Object></Signature>"#
            ),
        )
    }

    /// As AE 26.2 (measured with PlayerDebugMode off): a certificate that
    /// is not valid today fails unless a timestamp of this signature falls
    /// within its validity; RSA-SHA1 under either name, not RSA-SHA256.
    #[test]
    fn certificates_are_valid_or_the_signature_timestamped() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path();
        std::fs::write(dir.join("index.html"), "<p>hi</p>").unwrap();
        sign(dir).unwrap();
        let signed = std::fs::read_to_string(dir.join(SIGNATURES)).unwrap();
        // The test signer's certificate: 2026-12-08 12:50:16 to 2126-11-14.
        let (from, until) = (1_796_734_216, 4_950_334_216);
        assert_eq!(verify(dir, &signed, from), Ok(()));
        assert_eq!(
            verify(dir, &signed, from - 1),
            Err("its certificate is not valid before 2026-12-08".into())
        );
        assert_eq!(
            verify(dir, &signed, until + 1),
            Err("its certificate expired on 2126-11-14".into())
        );

        // Timestamped while the certificate was valid: still loads.
        let doc = roxmltree::Document::parse(&signed).unwrap();
        let value = doc
            .descendants()
            .find(|n| n.has_tag_name((DSIG, "SignatureValue")))
            .unwrap();
        let imprint = Sha256::digest(canonical(value).as_bytes());
        let stamped = with_timestamp(dir, &token(&imprint, "20270101000000.5Z"));
        assert_eq!(verify(dir, &stamped, until + 1), Ok(()));
        // Stamped before the certificate, or another signature's stamp.
        let early = with_timestamp(dir, &token(&imprint, "20260101000000Z"));
        assert!(verify(dir, &early, until + 1).is_err());
        let other = with_timestamp(dir, &token(&Sha256::digest(b"x"), "20270101000000Z"));
        assert!(verify(dir, &other, until + 1).is_err());

        sign_as(dir, RSA_SHA1_CORE, Hash::Sha1).unwrap();
        assert_eq!(check(dir), Signature::Matches);
        // Newer ZXPSignCmd versions sign before they indent the file (AE's
        // own bundles): the whitespace between elements is not signed.
        let compact = std::fs::read_to_string(dir.join(SIGNATURES)).unwrap();
        std::fs::write(dir.join(SIGNATURES), compact.replace("><", ">\n  <")).unwrap();
        assert_eq!(check(dir), Signature::Matches);
        sign_as(
            dir,
            "http://www.w3.org/2001/04/xmldsig-more#rsa-sha256",
            Hash::Sha256,
        )
        .unwrap();
        assert_eq!(
            check(dir),
            Signature::Broken(
                "signature method Some(\"http://www.w3.org/2001/04/xmldsig-more#rsa-sha256\") is not supported".into()
            )
        );
    }

    #[test]
    fn signatures_match_their_certificate_and_the_files() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path();
        assert_eq!(check(dir), Signature::Missing);
        std::fs::create_dir_all(dir.join("CSXS")).unwrap();
        std::fs::write(dir.join("CSXS/manifest.xml"), "<m/>").unwrap();
        std::fs::write(dir.join("my page.html"), "<p>hi</p>").unwrap();
        sign(dir).unwrap();
        assert_eq!(check(dir), Signature::Matches);
        // Finder's folder view is not the bundle's.
        std::fs::write(dir.join(".DS_Store"), "x").unwrap();
        assert_eq!(check(dir), Signature::Matches);

        // The files.
        std::fs::write(dir.join("my page.html"), "<p>edited</p>").unwrap();
        assert_eq!(
            check(dir),
            Signature::Broken("my%20page.html changed".into())
        );
        sign(dir).unwrap();
        std::fs::write(dir.join("extra.js"), "1").unwrap();
        assert_eq!(
            check(dir),
            Signature::Broken("extra.js is not signed".into())
        );
        std::fs::remove_file(dir.join("extra.js")).unwrap();
        std::fs::remove_file(dir.join("CSXS/manifest.xml")).unwrap();
        assert_eq!(
            check(dir),
            Signature::Broken("CSXS/manifest.xml is missing".into())
        );

        // The manifest and the signature: a file's digest changed in the
        // list, then the list's digest changed to match, unsigned.
        std::fs::write(dir.join("CSXS/manifest.xml"), "<m/>").unwrap();
        sign(dir).unwrap();
        let signed = std::fs::read_to_string(dir.join(SIGNATURES)).unwrap();
        let doc = roxmltree::Document::parse(&signed).unwrap();
        let file_digest = doc
            .descendants()
            .filter(|n| n.has_tag_name((DSIG, "DigestValue")))
            .nth(1)
            .and_then(|n| n.text())
            .unwrap()
            .to_owned();
        let forged_digest = crate::fs::base64_encode(&Sha256::digest(b"<p>forged</p>"));
        let forged = signed.replacen(&file_digest, &forged_digest, 1);
        std::fs::write(dir.join(SIGNATURES), &forged).unwrap();
        assert_eq!(
            check(dir),
            Signature::Broken("#PackageContents changed".into())
        );
        let doc = roxmltree::Document::parse(&forged).unwrap();
        let manifest = doc
            .descendants()
            .find(|n| n.has_tag_name((DSIG, "Manifest")))
            .unwrap();
        let old = doc
            .descendants()
            .find(|n| n.has_tag_name((DSIG, "DigestValue")))
            .and_then(|n| n.text())
            .unwrap();
        let new = crate::fs::base64_encode(&Sha256::digest(canonical(manifest).as_bytes()));
        std::fs::write(dir.join(SIGNATURES), forged.replacen(old, &new, 1)).unwrap();
        assert_eq!(
            check(dir),
            Signature::Broken("the signature is not its certificate's".into())
        );
        std::fs::write(dir.join(SIGNATURES), "<Signature/>").unwrap();
        assert_eq!(check(dir), Signature::Broken("no signature".into()));
    }
}
