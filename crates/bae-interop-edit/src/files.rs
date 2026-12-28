//! The files of an exported timeline: the one that says it all, and beside it a folder with what
//! had to be rendered or was packed in the project (`Main.xml Media`).

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use bae_model::PrimPath;

use crate::{
    Abilities, EDL, EDL_CAN, Exported, OTIO, OTIO_CAN, PRPROJ, PRPROJ_CAN, Timeline, XML_CAN, edl,
    otio, prproj, xmeml,
};

fn is(path: &Path, ext: &str) -> bool {
    let own = path.extension();
    own.is_some_and(|e| e.eq_ignore_ascii_case(ext))
}

/// What a file called like this can say.
pub fn abilities(path: &Path) -> Abilities {
    [(OTIO, OTIO_CAN), (PRPROJ, PRPROJ_CAN), (EDL, EDL_CAN)]
        .into_iter()
        .find(|(ext, _)| is(path, ext))
        .map_or(XML_CAN, |(_, can)| can)
}

/// The timeline as it is in a file called like this.
pub fn bytes(path: &Path, t: &Timeline) -> Vec<u8> {
    if is(path, OTIO) {
        otio::write(t).into_bytes()
    } else if is(path, PRPROJ) {
        prproj::write(t)
    } else if is(path, EDL) {
        edl::write(t, &edl::Options::default()).into_bytes()
    } else {
        xmeml::write(t).into_bytes()
    }
}

/// (`Main.xml Media`: the same comp in another format is rendered in other
/// pieces.)
pub fn media_folder(path: &Path) -> PathBuf {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    path.with_file_name(format!("{name} Media"))
}

/// The names in the folder with the renders. (Those that differ in nothing
/// but capitals are the same file on a Mac and on Windows.)
#[derive(Default)]
pub struct Names(HashSet<String>);

impl Names {
    /// `stem.ext`, with a number where that is there already.
    pub fn own(&mut self, stem: &str, ext: &str) -> String {
        let named = |n: usize| match n {
            1 => format!("{stem}.{ext}"),
            n => format!("{stem} ({n}).{ext}"),
        };
        let free = (1..).map(named).find(|n| self.0.insert(n.to_lowercase()));
        free.expect("numbers do not end")
    }
}

/// Says where the footage is now: `place` knows it, and whether it is packed in the project. What
/// is has no file that stays: those to copy, and where to.
pub fn found(
    made: &mut Exported,
    folder: &Path,
    names: &mut Names,
    place: impl Fn(&PrimPath) -> Option<(PathBuf, bool)>,
) -> Vec<(PathBuf, PathBuf)> {
    let mut copies: Vec<(PathBuf, PathBuf)> = Vec::new();
    for (i, item) in &made.footage {
        let Some((mut file, packed)) = place(item) else {
            continue;
        };
        if packed {
            let copy = match copies.iter().find(|c| c.0 == file) {
                Some((_, copy)) => copy.clone(),
                None => {
                    let part = |p: Option<&std::ffi::OsStr>| {
                        p.unwrap_or_default().to_string_lossy().into_owned()
                    };
                    let name = names.own(&part(file.file_stem()), &part(file.extension()));
                    let copy = folder.join(name);
                    copies.push((file, copy.clone()));
                    copy
                }
            };
            file = copy;
        }
        made.timeline.sources[*i].path = Some(file.to_string_lossy().into_owned());
    }
    copies
}

/// The files the renders get; `movie`: the extension of those that move.
pub fn name_renders(made: &mut Exported, folder: &Path, names: &mut Names, movie: &str) {
    for r in &made.renders {
        let source = &mut made.timeline.sources[r.source];
        let ext = if r.still { "png" } else { movie };
        let clean = |c: char| {
            if c.is_control() || r#"/\:*?"<>|"#.contains(c) {
                '_'
            } else {
                c
            }
        };
        let name: String = stem_of(&source.name).chars().map(clean).collect();
        let file = names.own(name.trim(), ext);
        source.path = Some(folder.join(&file).to_string_lossy().into_owned());
        source.name = file;
    }
}

/// A layer's name without the extension it has from its file.
fn stem_of(name: &str) -> &str {
    let is_extension = |e: &str| {
        matches!(e.len(), 3 | 4)
            && e.bytes().all(|b| b.is_ascii_alphanumeric())
            && e.starts_with(|c: char| c.is_ascii_alphabetic())
    };
    match name.rsplit_once('.') {
        Some((stem, e)) if is_extension(e) && !stem.is_empty() => stem,
        _ => name,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_two_files_get_one_name() {
        let mut names = Names::default();
        let mut own = |stem: &str| names.own(stem, "mov");
        assert_eq!(own("Shot"), "Shot.mov");
        assert_eq!(own("SHOT"), "SHOT (2).mov");
        assert_eq!(own("shot"), "shot (3).mov");
        assert_eq!(own("Ärger"), "Ärger.mov");
        assert_eq!(own("ÄRGER"), "ÄRGER (2).mov");
        assert_eq!(stem_of("clip_a.mov"), "clip_a");
        assert_eq!(stem_of("Title v1.2"), "Title v1.2");
        assert_eq!(stem_of(".mov"), ".mov");
        let folder = |file: &str| media_folder(Path::new(file));
        assert_eq!(folder("/a/Main.xml"), Path::new("/a/Main.xml Media"));
        assert_ne!(folder("/a/Main.xml"), folder("/a/Main.otio"));
    }
}
