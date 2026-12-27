//! `timeline.import`: sequences of a Premiere project, a Final Cut Pro XML or
//! an OpenTimelineIO file as comps, for File ▸ Import, scripts and agents.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::SystemTime;

use bae_interop_ae::{EffectLookup, Effects, ImportOptions, ImportPlan, ImportReport};
use bae_model::{
    AuthorId, Command, CommandError, CommandRegistry, ModelError, Op, PrimPath, Stage, Transaction,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::timeline::Timeline;
use crate::{Choice, ClipPlace, Error, Make, to_comps, to_sequences};

/// Registers `timeline.import`; `effects` finds BAE's effect definitions.
pub fn register_commands(r: &mut CommandRegistry, effects: Effects) -> Result<(), CommandError> {
    // Covers in part: `pr:PR-XCH-006`: what BAE has nothing for is named, not written back yet
    r.register(ImportTimeline { effects })
}

pub struct ImportTimeline {
    pub effects: Effects,
}

#[derive(Deserialize, JsonSchema)]
pub struct ImportTimelineParams {
    /// A Premiere project (`.prproj`), a Final Cut Pro XML (`.xml`) or an
    /// OpenTimelineIO file (`.otio`).
    pub file: String,
    /// The names of the sequences to import; all of them when left out. The
    /// ones they show come too, as pre-comps.
    #[serde(default)]
    pub sequences: Option<Vec<String>>,
    /// The same by their place in the file, the first one 0 (names can be
    /// there twice).
    #[serde(default)]
    pub indexes: Option<Vec<usize>>,
    /// What they become: `comps` (default), as After Effects makes of them, or
    /// `sequences` with their tracks and clips, for the edit workspace.
    #[serde(default)]
    pub make: Make,
    /// Only these clips, of the one sequence that is chosen: a comp that
    /// starts with the first of them.
    #[serde(default)]
    pub clips: Option<Vec<ClipPlace>>,
    /// Import the sound tracks (default true).
    #[serde(default = "yes")]
    pub audio: bool,
    /// The folder the BAE project is saved in: footage paths are written
    /// relative to it too.
    #[serde(default)]
    pub project_dir: Option<String>,
}

fn yes() -> bool {
    true
}

/// What came in.
#[derive(Clone, Debug, Serialize)]
pub struct Imported {
    #[serde(flatten)]
    pub report: ImportReport,
    /// The names of all the sequences the file has.
    pub sequences: Vec<String>,
}

impl Command for ImportTimeline {
    type Params = ImportTimelineParams;
    type Output = Imported;
    const ID: &'static str = "timeline.import";
    const FILESYSTEM: bool = true;
    const TITLE: &'static str = "Import Premiere Project";
    const DESCRIPTION: &'static str = "Import sequences of a Premiere project (.prproj), a Final Cut Pro XML (.xml) or an OpenTimelineIO file (.otio) as comps, as After Effects does: a layer for each clip with its in and out points, speed, Motion, opacity, blend mode, volume and their keyframes; cross dissolves as opacity keys; nested sequences as pre-comps; Premiere's After Effects effects as BAE's; linked After Effects comps read from their project. Returns the comps made, the names of all the file's sequences, and everything that did not come over.";

    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<Imported, CommandError> {
        let path = Path::new(&p.file);
        let timeline = read_once(path)?;
        let names: Vec<String> = timeline.sequences.iter().map(|s| s.name.clone()).collect();
        let chosen = match p.sequences {
            None => None,
            Some(wanted) => {
                let mut chosen = Vec::new();
                for name in wanted {
                    let own = names.iter().enumerate().filter(|(_, n)| **n == name);
                    let before = chosen.len();
                    chosen.extend(own.map(|(i, _)| i));
                    if chosen.len() == before {
                        return Err(CommandError::Failed(format!(
                            "there is no sequence \"{name}\"; there are: {}",
                            names.join(", ")
                        )));
                    }
                }
                Some(chosen)
            }
        };
        let choice = Choice {
            sequences: p.indexes.or(chosen),
            audio: p.audio,
            make: p.make,
        };
        let timeline = match &p.clips {
            None => timeline,
            Some(clips) => {
                let only = choice.sequences.as_deref().unwrap_or(&[0]);
                let mut own = Timeline::clone(&timeline);
                let kept = match only {
                    [one] => own.keep(*one, clips),
                    _ => 0,
                };
                if kept == 0 {
                    let why = "none of the clips is in the sequence";
                    return Err(CommandError::Failed(why.into()));
                }
                Arc::new(own)
            }
        };
        let options = ImportOptions {
            project_dir: p.project_dir,
            ..ImportOptions::default()
        };
        let made = plan(
            &timeline,
            path,
            &choice,
            tx.stage(),
            &self.effects,
            &options,
        )?;
        tx.apply(Op::RestorePrim {
            path: made.folder,
            tree: made.tree,
            index: None,
        })?;
        Ok(Imported {
            report: made.report,
            sequences: names,
        })
    }
}

/// What importing `choice` of `timeline` (read from `file`) into `stage`
/// would make, and what it could not. Read only.
pub fn plan(
    timeline: &Timeline,
    file: &Path,
    choice: &Choice,
    stage: &Stage,
    effects: &Effects,
    options: &ImportOptions,
) -> Result<ImportPlan, Error> {
    plan_with(timeline, file, choice, stage, &|m| effects(m), options)
}

fn plan_with(
    timeline: &Timeline,
    file: &Path,
    choice: &Choice,
    stage: &Stage,
    effects: EffectLookup<'_>,
    options: &ImportOptions,
) -> Result<ImportPlan, Error> {
    let doc = match choice.make {
        Make::Comps => to_comps(timeline, file, choice, effects),
        Make::Sequences => to_sequences(timeline, file, choice, effects),
    };
    let mut made = bae_interop_ae::plan_import(&doc, file, stage, effects, options)
        .map_err(|e| Error::Format(e.to_string()))?;
    made.report.timeline = true;
    Ok(made)
}

/// Opens a Premiere project (or another file [`crate::read`] knows) as `stage`, a new
/// project: its bins at the root, its sequences with their tracks and clips. What could not
/// be read is in the report.
pub fn open_into(
    file: &Path,
    stage: &mut Stage,
    effects: EffectLookup<'_>,
) -> Result<ImportReport, Error> {
    let timeline = read_once(file)?;
    let choice = Choice {
        make: Make::Sequences,
        ..Choice::default()
    };
    let options = ImportOptions {
        at_root: true,
        ..ImportOptions::default()
    };
    let made = plan_with(&timeline, file, &choice, stage, effects, &options)?;
    let root = PrimPath::root();
    let written = stage.transact(&AuthorId::system(), "Open Project", |tx| {
        for tree in made.tree.children {
            let path = root.child(&tree.name)?;
            let index = None;
            tx.apply(Op::RestorePrim { path, tree, index })?;
        }
        Ok::<(), ModelError>(())
    });
    written.map_err(|e| Error::Format(e.to_string()))?;
    stage.clear_undo();
    Ok(made.report)
}

/// The report of an import, worked out without the open project (off the UI
/// thread).
pub fn preview(
    timeline: &Timeline,
    file: &Path,
    choice: &Choice,
    effects: EffectLookup<'_>,
) -> Result<ImportReport, Error> {
    let options = ImportOptions::default();
    let made = plan_with(timeline, file, choice, &Stage::new(), effects, &options)?;
    Ok(made.report)
}

/// [`crate::read`], kept until it is asked for again: the dialog reads a file
/// on a thread, and the import that follows need not read it a second time.
pub fn read_once(file: &Path) -> Result<Arc<Timeline>, Error> {
    type Seen = (PathBuf, Option<SystemTime>, u64);
    static LAST: Mutex<Option<(Seen, Arc<Timeline>)>> = Mutex::new(None);
    let about = std::fs::metadata(file).ok();
    let seen: Seen = (
        file.to_owned(),
        about.as_ref().and_then(|m| m.modified().ok()),
        about.map_or(0, |m| m.len()),
    );
    let last = || LAST.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some((_, t)) = last().take_if(|(of, _)| *of == seen) {
        return Ok(t);
    }
    let read = Arc::new(crate::read(file)?);
    *last() = Some((seen, read.clone()));
    Ok(read)
}
