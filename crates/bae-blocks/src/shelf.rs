//! What is where: the lists of the files that blocks are in.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::SystemTime;

use bae_model::BlockName;
use bae_model::project::project_zip;
use rustc_hash::FxHashMap as HashMap;

use crate::pack::{Part, Place};
use crate::store::{EXT, FOLDER};

/// In this order they are looked in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// Written by this program, on this computer.
    Own,
    /// The project's file.
    Project,
    /// Written by others who have the project open.
    Team,
    /// By a program that ended without closing its project.
    Left,
}

impl Kind {
    pub const ALL: [Kind; 4] = [Kind::Own, Kind::Project, Kind::Team, Kind::Left];
}

/// The files of one kind.
#[derive(Default)]
pub struct Shelf {
    /// (Whoever goes through all of it takes this along, and does not keep the others waiting.)
    pub there: Arc<There>,
    /// Those that are damaged where it says there.
    pub amended: HashMap<BlockName, Amended>,
}

#[derive(Clone, Default)]
pub struct There {
    pub files: Vec<Listed>,
    pub places: HashMap<BlockName, (usize, Place)>,
}

#[derive(Clone)]
pub struct Listed {
    pub part: Part,
    /// How far it was read; 0: it is not one that this version reads.
    pub to: u64,
}

#[derive(Clone, Default)]
pub struct Amended {
    /// The files where it is damaged.
    pub bad: Vec<usize>,
    /// Where else it is.
    pub now: Option<(usize, Place)>,
}

impl Shelf {
    pub fn find(&self, name: BlockName) -> Option<(usize, Place)> {
        match self.amended.get(&name) {
            Some(amended) => amended.now,
            None => self.there.places.get(&name).copied(),
        }
    }

    pub fn add_file(&mut self, part: Part, to: u64) -> usize {
        let there = Arc::make_mut(&mut self.there);
        there.files.push(Listed { part, to });
        there.files.len() - 1
    }

    /// What is in other files, too. Whether there is any.
    pub fn take(&mut self, more: There) -> bool {
        let some = !more.places.is_empty();
        let there = Arc::make_mut(&mut self.there);
        let first = there.files.len();
        there.files.extend(more.files);
        for (name, (file, place)) in more.places {
            there.places.entry(name).or_insert((first + file, place));
        }
        some
    }

    /// These are in `file`. One that is known elsewhere stays there.
    pub fn found(&mut self, file: usize, blocks: &[(BlockName, Place)]) {
        let there = Arc::make_mut(&mut self.there);
        for (name, place) in blocks {
            match self.amended.get_mut(name) {
                Some(a) if a.now.is_none() && !a.bad.contains(&file) => {
                    a.now = Some((file, *place));
                }
                Some(_) => {}
                None => {
                    there.places.entry(*name).or_insert((file, *place));
                }
            }
        }
    }
}

/// Where `name` is in `files`, other than in the `bad` ones. Reads their lists.
pub fn elsewhere(files: &[Listed], bad: &[usize], name: BlockName) -> Option<(usize, Place)> {
    let others = files.iter().enumerate().rev();
    others
        .filter(|(at, _)| !bad.contains(at))
        .find_map(|(at, file)| {
            let (blocks, _) = file.part.list(0).ok()?;
            let (_, place) = blocks.into_iter().find(|(n, _)| *n == name)?;
            Some((at, place))
        })
}

pub type Stamp = (u64, Option<SystemTime>);

pub fn stamp(meta: &fs::Metadata) -> Stamp {
    (meta.len(), meta.modified().ok())
}

/// What is in the project's file at `path`: its files of blocks, what they are called in it, and
/// when that was.
pub fn in_project(path: &Path) -> io::Result<(There, Vec<String>, Stamp)> {
    let (whole, file) = Part::opened(path)?;
    let now = stamp(&file.metadata()?);
    let mut zip = project_zip(&file, path).map_err(io::Error::other)?;
    let mut there = There::default();
    let mut names = Vec::new();
    for i in 0..zip.len() {
        let entry = zip.by_index_raw(i).map_err(io::Error::other)?;
        let Ok(name) = entry.name() else { continue };
        // (Packed ones are nobody's of ours.)
        if !name.starts_with(FOLDER) || entry.size() != entry.compressed_size() {
            continue;
        }
        let Some(from) = entry.data_start() else {
            continue;
        };
        names.push(name.into_owned());
        let part = whole.at(from, entry.size());
        let (blocks, to) = match part.list(0) {
            // One of a later version, or that is something else: it is left as it is.
            Err(e) if e.raw_os_error().is_none() => Default::default(),
            listed => listed?,
        };
        let at = there.files.len();
        there.files.push(Listed { part, to });
        // The last one that has it: what was damaged was written again.
        let places = blocks.into_iter().map(|(name, place)| (name, (at, place)));
        there.places.extend(places);
    }
    Ok((there, names, now))
}

/// The files of blocks in a folder, in order.
pub fn files_in(folder: &Path) -> Vec<PathBuf> {
    let entries = fs::read_dir(folder).into_iter().flatten().flatten();
    let mut files: Vec<PathBuf> = entries.map(|e| e.path()).collect();
    files.retain(|p| p.extension().is_some_and(|e| e == EXT));
    files.sort();
    files
}
