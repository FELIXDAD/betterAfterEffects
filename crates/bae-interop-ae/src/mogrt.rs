//! Motion Graphics templates (`.mogrt`) as After Effects 26 exports them: a
//! zip with a description, thumbnails and `project.aegraphic`, itself a zip
//! of the collected project (`<name>.aep` and its footage folder). Opening
//! one unpacks the project into a folder of its own next to the template,
//! never over anything, and opens the `.aep` in it, as AE does. Templates
//! made in Premiere Pro (`project.prgraphic`) hold no After Effects project.

use std::fs::File;
use std::io::{Read, Seek};
use std::path::{Path, PathBuf};

use zip::ZipArchive;

use crate::Error;

/// The file extension of Motion Graphics templates.
pub const EXTENSION: &str = "mogrt";

/// Why a template could not be unpacked.
#[derive(Debug, thiserror::Error)]
pub enum UnpackError {
    #[error("no After Effects project in the template")]
    NoProject,
    #[error("a template made in Premiere Pro holds no After Effects project")]
    Premiere,
    #[error("the template is damaged: {0}")]
    Damaged(#[from] zip::result::ZipError),
    #[error("cannot unpack to {path}: {source}")]
    Write {
        path: PathBuf,
        source: std::io::Error,
    },
}

/// Whether `path` is named like a Motion Graphics template (a file).
pub fn is_template(path: &Path) -> bool {
    path.extension()
        .is_some_and(|e| e.eq_ignore_ascii_case(EXTENSION))
        && !path.is_dir()
}

/// Unpacks the project of the template at `path` and returns its `.aep`: in
/// the folder named like the template, or, where that holds something else
/// (an edited project too), in "name 2" …. Unpacked before and unchanged
/// since, it is that one.
pub fn unpack(path: &Path) -> Result<PathBuf, Error> {
    let stem = path.file_stem().unwrap_or_default().to_string_lossy();
    let parent = path.parent().unwrap_or(Path::new(""));
    let folder = |n: usize| match n {
        1 => parent.join(&*stem),
        n => parent.join(format!("{stem} {n}")),
    };
    // Unpacked aside first: a template that cannot be read leaves nothing.
    let part = parent.join(format!(".{stem}.{}.unpacking", std::process::id()));
    let result = collect(path, &part).and_then(|aep| {
        let mut n = 1;
        loop {
            let to = folder(n);
            if same_file(&to.join(&aep), &part.join(&aep)) {
                return Ok(to.join(&aep));
            }
            if !to.exists() {
                std::fs::rename(&part, &to).map_err(at(&to))?;
                return Ok(to.join(&aep));
            }
            n += 1;
        }
    });
    let _ = std::fs::remove_dir_all(&part);
    result
}

/// Unpacks into the new folder `to`; the name of the `.aep` in it.
fn collect(path: &Path, to: &Path) -> Result<PathBuf, Error> {
    let file = File::open(path).map_err(|source| Error::Io {
        path: path.to_owned(),
        source,
    })?;
    let mut template = archive(file)?;
    let named = |ext: &str| {
        let mut names = template.file_names().filter_map(Result::ok);
        names.find(|n| n.ends_with(ext)).map(|n| n.into_owned())
    };
    let Some(project) = named(".aegraphic") else {
        return Err(Error::Template(match named(".prgraphic") {
            Some(_) => UnpackError::Premiere,
            None => UnpackError::NoProject,
        }));
    };
    std::fs::create_dir_all(to).map_err(at(to))?;
    // A zip is read from its end, so the inner one becomes a file.
    let inner = to.join(".project.aegraphic");
    let mut entry = template.by_name(&project).map_err(damaged)?;
    let mut copy = File::create_new(&inner).map_err(at(&inner))?;
    std::io::copy(&mut entry, &mut copy).map_err(at(&inner))?;
    drop((entry, copy));
    let mut collected = archive(File::open(&inner).map_err(at(&inner))?)?;
    let mut aep = None;
    for i in 0..collected.len() {
        let mut entry = collected.by_index(i).map_err(damaged)?;
        // Only what stays in the folder; AE's thumbnails are the panel's.
        let Some(name) = entry.enclosed_name().filter(|_| entry.is_file()) else {
            continue;
        };
        if entry.is_symlink() || name.starts_with("Thumbnails") {
            continue;
        }
        let target = to.join(&name);
        if let Some(folder) = target.parent() {
            std::fs::create_dir_all(folder).map_err(at(folder))?;
        }
        let mut out = File::create(&target).map_err(at(&target))?;
        std::io::copy(&mut entry, &mut out).map_err(at(&target))?;
        let is_aep = |p: &Path| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("aep"));
        if aep.is_none() && name.components().count() == 1 && is_aep(&name) {
            aep = Some(name);
        }
    }
    drop(collected);
    std::fs::remove_file(&inner).map_err(at(&inner))?;
    aep.ok_or(Error::Template(UnpackError::NoProject))
}

fn archive<R: Read + Seek>(file: R) -> Result<ZipArchive<R>, Error> {
    ZipArchive::new(file).map_err(damaged)
}

fn damaged(error: zip::result::ZipError) -> Error {
    Error::Template(error.into())
}

fn at(path: &Path) -> impl FnOnce(std::io::Error) -> Error {
    let path = path.to_owned();
    move |source| Error::Template(UnpackError::Write { path, source })
}

fn same_file(a: &Path, b: &Path) -> bool {
    let size = |p: &Path| std::fs::metadata(p).map(|m| m.len()).ok();
    size(a).is_some_and(|n| size(b) == Some(n))
        && std::fs::read(a).is_ok_and(|a| std::fs::read(b).is_ok_and(|b| a == b))
}

#[cfg(test)]
mod tests {
    use std::io::{Cursor, Write as _};

    use super::*;

    fn zip(files: &[(&str, &[u8])]) -> Vec<u8> {
        let mut out = zip::ZipWriter::new(Cursor::new(Vec::new()));
        for (name, data) in files {
            let options = zip::write::SimpleFileOptions::default();
            out.start_file(*name, options).unwrap();
            out.write_all(data).unwrap();
        }
        out.finish().unwrap().into_inner()
    }

    /// The project comes out next to the template with its footage; opened
    /// again it is the same one, unless it was edited; nothing leaves the
    /// folder, and a template without a project leaves nothing behind.
    #[test]
    fn a_template_unpacks_next_to_itself() {
        let dir = tempfile::tempdir().unwrap();
        let project = zip(&[
            ("Film.aep", b"RIFX project"),
            ("(素材)/clip.mov", b"clip"),
            ("Thumbnails/a.png", b"png"),
            ("../outside.txt", b"no"),
        ]);
        let template = dir.path().join("Lower Third.mogrt");
        let files: [(&str, &[u8]); 2] =
            [("definition.json", b"{}"), ("project.aegraphic", &project)];
        std::fs::write(&template, zip(&files)).unwrap();
        assert!(is_template(&template));
        let aep = unpack(&template).unwrap();
        let folder = dir.path().join("Lower Third");
        assert_eq!(aep, folder.join("Film.aep"));
        assert_eq!(std::fs::read(&aep).unwrap(), b"RIFX project");
        let clip = std::fs::read(folder.join("(素材)/clip.mov")).unwrap();
        assert_eq!(clip, b"clip");
        assert!(!folder.join("Thumbnails").exists());
        let names = || {
            let list = std::fs::read_dir(dir.path()).unwrap();
            let mut names: Vec<_> = list
                .map(|f| f.unwrap().file_name().into_string().unwrap())
                .collect();
            names.sort();
            names
        };
        assert_eq!(names(), ["Lower Third", "Lower Third.mogrt"]);
        // Again: the same one. Edited since: another folder.
        assert_eq!(unpack(&template).unwrap(), aep);
        std::fs::write(&aep, b"RIFX edited").unwrap();
        let second = unpack(&template).unwrap();
        assert_eq!(second, dir.path().join("Lower Third 2/Film.aep"));
        assert_eq!(std::fs::read(&aep).unwrap(), b"RIFX edited");
        // Premiere Pro's, and no template at all.
        let before = names();
        for (name, bytes) in [
            ("pr.mogrt", zip(&[("project.prgraphic", b"x")])),
            ("bad.mogrt", b"not a zip".to_vec()),
        ] {
            let path = dir.path().join(name);
            std::fs::write(&path, bytes).unwrap();
            assert!(matches!(unpack(&path), Err(Error::Template(_))), "{name}");
            std::fs::remove_file(&path).unwrap();
        }
        assert_eq!(names(), before);
    }
}
