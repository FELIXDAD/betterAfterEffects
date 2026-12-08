//! A bundle's signature, `META-INF/signatures.xml` (Adobe's ZXPSignCmd): an
//! XML signature over a manifest of the bundle's files and their SHA-256
//! digests. As in AE, a signed bundle whose files changed (edited, added or
//! removed since it was signed) does not load unless PlayerDebugMode is on.
//! [`check`] reads every file (tens of milliseconds a bundle, more from a
//! cold disk): run it off the UI thread. The RSA signature over the manifest
//! and its certificate are not checked yet.

use std::collections::HashSet;
use std::path::{Component, Path, PathBuf};

use sha2::{Digest as _, Sha256};

/// Where the signature is.
pub const SIGNATURES: &str = "META-INF/signatures.xml";

const SHA256: &str = "http://www.w3.org/2001/04/xmlenc#sha256";

/// What a bundle's signature says.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Signature {
    Missing,
    /// Every file is listed with its digest, and nothing else is there.
    Matches,
    /// Why it does not match the files.
    Broken(String),
}

/// Checks the signature of the bundle in `folder` against its files.
pub fn check(folder: &Path) -> Signature {
    let Ok(text) = std::fs::read_to_string(folder.join(SIGNATURES)) else {
        return Signature::Missing;
    };
    match listed_files(folder, &text) {
        Ok(()) => Signature::Matches,
        Err(why) => Signature::Broken(why),
    }
}

fn listed_files(folder: &Path, text: &str) -> Result<(), String> {
    let doc = roxmltree::Document::parse(text).map_err(|e| e.to_string())?;
    let manifest = doc
        .descendants()
        .find(|n| n.has_tag_name("Manifest"))
        .ok_or("no manifest of files")?;
    let mut listed = HashSet::new();
    for reference in manifest.children().filter(|n| n.has_tag_name("Reference")) {
        let uri = reference.attribute("URI").ok_or("a file without a name")?;
        let child = |name: &str| reference.children().find(|n| n.has_tag_name(name));
        let algorithm = child("DigestMethod").and_then(|n| n.attribute("Algorithm"));
        if algorithm != Some(SHA256) {
            return Err(format!("{uri}: digest {algorithm:?} is not supported"));
        }
        let digest: String = child("DigestValue")
            .and_then(|n| n.text())
            .unwrap_or_default()
            .split_whitespace()
            .collect();
        let relative = PathBuf::from(percent_decode(uri));
        if relative
            .components()
            .any(|c| !matches!(c, Component::Normal(_)))
        {
            return Err(format!("{uri}: not a file of the bundle"));
        }
        let bytes =
            std::fs::read(folder.join(&relative)).map_err(|_| format!("{uri} is missing"))?;
        if crate::fs::base64_encode(&Sha256::digest(&bytes)) != digest {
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

/// The `<Manifest>` of the bundle's files that a signature covers (what
/// ZXPSignCmd lists before it signs): for tests and tools that make bundles.
pub fn file_manifest(folder: &Path) -> std::io::Result<String> {
    let mut references = String::new();
    let mut list = files(folder, Path::new(""));
    list.sort();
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
    Ok(format!(
        r#"<Signature xmlns="http://www.w3.org/2000/09/xmldsig#" Id="PackageSignature"><Object><Manifest Id="PackageContents">{references}</Manifest></Object></Signature>"#
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn signatures_match_the_files() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path();
        assert_eq!(check(dir), Signature::Missing);
        std::fs::create_dir_all(dir.join("CSXS")).unwrap();
        std::fs::create_dir_all(dir.join("META-INF")).unwrap();
        std::fs::write(dir.join("CSXS/manifest.xml"), "<m/>").unwrap();
        std::fs::write(dir.join("my page.html"), "<p>hi</p>").unwrap();
        let sign = || std::fs::write(dir.join(SIGNATURES), file_manifest(dir).unwrap()).unwrap();
        sign();
        assert_eq!(check(dir), Signature::Matches);
        // Finder's folder view is not the bundle's.
        std::fs::write(dir.join(".DS_Store"), "x").unwrap();
        assert_eq!(check(dir), Signature::Matches);

        std::fs::write(dir.join("my page.html"), "<p>edited</p>").unwrap();
        assert_eq!(
            check(dir),
            Signature::Broken("my%20page.html changed".into())
        );
        sign();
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
        std::fs::write(dir.join(SIGNATURES), "<Signature/>").unwrap();
        assert_eq!(check(dir), Signature::Broken("no manifest of files".into()));
    }
}
