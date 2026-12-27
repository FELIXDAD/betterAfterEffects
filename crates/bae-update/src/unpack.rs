//! Packages into folders. For updates, and for whoever else installs something.

use std::fs;
use std::io;
use std::path::{Component, Path, PathBuf};

/// The files of the zip `package` into the folder `to`, which has none of them yet; with
/// `inside` only those of that folder in it. Nothing gets out of `to`, whatever its names say,
/// and nothing is written past `most` bytes in all. After an error `to` may hold a part.
pub fn zip(package: &Path, to: &Path, inside: Option<&str>, most: u64) -> io::Result<()> {
    let mut archive =
        bae_model::project::open_zip(fs::File::open(package)?).map_err(io::Error::other)?;
    let mut left = most;
    for i in 0..archive.len() {
        let mut entry = archive.by_index(i).map_err(io::Error::other)?;
        let name = entry.name().map_err(io::Error::other)?.replace('\\', "/");
        let name = match inside {
            Some(folder) => match name.strip_prefix(folder).and_then(|n| n.strip_prefix('/')) {
                Some(name) => name.to_owned(),
                None => continue,
            },
            None => name,
        };
        if name.is_empty() || name.ends_with('/') {
            continue;
        }
        let path = plain(&name).ok_or_else(|| io::Error::other(format!("a file named {name}")))?;
        let path = to.join(path);
        fs::create_dir_all(path.parent().unwrap_or(to))?;
        let mut file = fs::File::create_new(&path)?;
        // (What it says of its size counts for nothing.)
        let written = io::copy(
            &mut io::Read::take(&mut entry, left.saturating_add(1)),
            &mut file,
        )?;
        left = left
            .checked_sub(written)
            .ok_or_else(|| io::Error::other("larger than it may be"))?;
        #[cfg(unix)]
        if let Some(mode) = entry.unix_mode() {
            use std::os::unix::fs::PermissionsExt as _;
            file.set_permissions(fs::Permissions::from_mode(mode & 0o777 | 0o200))?;
        }
        // (A power cut later must not find it empty.)
        file.sync_all()?;
    }
    Ok(())
}

/// A file of a package: names only, nothing that leads out of the folder.
fn plain(name: &str) -> Option<PathBuf> {
    let path = Path::new(name);
    let fine = !name.contains(':') && path.components().all(|c| matches!(c, Component::Normal(_)));
    (fine && path.is_relative()).then(|| path.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_package_stays_in_its_folder() {
        for good in [
            "bae.exe",
            "shaders/fxc/v1/a.dxbc",
            "ThirdPartyNotices/ufbx.txt",
        ] {
            assert!(plain(good).is_some(), "{good}");
        }
        for bad in [
            "../bae.exe",
            "/etc/passwd",
            "a/../../b",
            "C:/Windows/x",
            "C:x",
            "./a/..",
        ] {
            assert!(plain(bad).is_none(), "{bad}");
        }
    }

    #[test]
    fn a_package_is_not_larger_than_it_may_be() {
        use std::io::Write as _;
        let folder = tempfile::tempdir().unwrap();
        let package = folder.path().join("a.zip");
        let mut zip = zip::ZipWriter::new(fs::File::create(&package).unwrap());
        for name in ["one.txt", "in/two.txt"] {
            zip.start_file(name, zip::write::SimpleFileOptions::default())
                .unwrap();
            zip.write_all(&[b'x'; 600]).unwrap();
        }
        zip.finish().unwrap();
        let to = |name: &str| folder.path().join(name);
        super::zip(&package, &to("all"), None, 1200).unwrap();
        assert_eq!(fs::read(to("all").join("in/two.txt")).unwrap().len(), 600);
        super::zip(&package, &to("part"), Some("in"), 600).unwrap();
        assert!(to("part").join("two.txt").is_file() && !to("part").join("one.txt").exists());
        assert!(super::zip(&package, &to("much"), None, 1199).is_err());
    }
}
