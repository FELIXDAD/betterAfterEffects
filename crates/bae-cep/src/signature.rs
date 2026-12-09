//! A bundle's signature, `META-INF/signatures.xml` (Adobe's ZXPSignCmd): an
//! XML signature (RSA, by the certificate it carries) over a manifest of the
//! bundle's files and their digests. As in AE, a signed bundle loads only
//! when the signature is the certificate's and the files are the ones
//! signed (none changed, added or removed), unless PlayerDebugMode is on.
//! Like CEP, any certificate that made the signature will do (ZXPSignCmd's
//! self-signed ones too). [`check`] reads every file (tens of milliseconds a
//! bundle, more from a cold disk): run it off the UI thread.

use std::collections::HashSet;
use std::path::{Component, Path, PathBuf};

use roxmltree::Node;
use sha1::Sha1;
use sha2::{Digest as _, Sha256};

use crate::c14n::canonical;
use crate::rsa::{self, Hash};

/// Where the signature is.
pub const SIGNATURES: &str = "META-INF/signatures.xml";

const DSIG: &str = "http://www.w3.org/2000/09/xmldsig#";
const C14N: &str = "http://www.w3.org/TR/2001/REC-xml-c14n-20010315";
const SHA1: &str = "http://www.w3.org/2000/09/xmldsig#sha1";
const SHA256: &str = "http://www.w3.org/2001/04/xmlenc#sha256";
const RSA_SHA1: &str = "http://www.w3.org/2000/09/xmldsig#rsa-sha1";
const RSA_SHA256: &str = "http://www.w3.org/2001/04/xmldsig-more#rsa-sha256";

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
    match verify(folder, &text) {
        Ok(()) => Signature::Matches,
        Err(why) => Signature::Broken(why),
    }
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

fn verify(folder: &Path, text: &str) -> Result<(), String> {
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
        if hash(canonical(target).as_bytes(), method) != digest {
            return Err(format!("{uri} changed"));
        }
        if target.has_tag_name((DSIG, "Manifest")) {
            manifest = Some(target);
        }
    }
    let manifest = manifest.ok_or("no manifest of files")?;

    // Signed by a certificate it carries.
    let algorithm = child(signed_info, "SignatureMethod").and_then(|n| n.attribute("Algorithm"));
    let method = match algorithm {
        Some(RSA_SHA1) => Hash::Sha1,
        Some(RSA_SHA256) => Hash::Sha256,
        other => return Err(format!("signature method {other:?} is not supported")),
    };
    let value = base64_of(child(signature, "SignatureValue")).ok_or("no signature value")?;
    let signed = hash(canonical(signed_info).as_bytes(), method);
    let signed_by_a_certificate = signature
        .descendants()
        .filter(|n| n.has_tag_name((DSIG, "X509Certificate")))
        .filter_map(|n| base64_of(Some(n)))
        .any(|certificate| rsa::verify(&certificate, &value, method, &signed));
    if !signed_by_a_certificate {
        return Err("the signature is not its certificate's".into());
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
        r##"<SignedInfo><CanonicalizationMethod Algorithm="{C14N}"/><SignatureMethod Algorithm="{RSA_SHA256}"/><Reference Type="{DSIG}Manifest" URI="#PackageContents"><Transforms><Transform Algorithm="{C14N}"/></Transforms><DigestMethod Algorithm="{SHA256}"/><DigestValue>{}</DigestValue></Reference></SignedInfo>"##,
        crate::fs::base64_encode(&manifest_digest)
    );
    let signed = Sha256::digest(canonical_in_signature(&signed_info, "SignedInfo").as_bytes());
    let value = rsa::sign(
        &bytes(MODULUS),
        &bytes(PRIVATE_EXPONENT),
        Hash::Sha256,
        &signed,
    );
    std::fs::create_dir_all(folder.join("META-INF"))?;
    std::fs::write(
        folder.join(SIGNATURES),
        format!(
            r#"<signatures><Signature xmlns="{DSIG}" Id="PackageSignature">{signed_info}<SignatureValue>{}</SignatureValue><KeyInfo><X509Data><X509Certificate>{CERTIFICATE}</X509Certificate></X509Data></KeyInfo><Object>{manifest}</Object></Signature></signatures>"#,
            crate::fs::base64_encode(&value)
        ),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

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
