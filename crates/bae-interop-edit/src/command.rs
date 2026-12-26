//! `timeline.import`: sequences of a Premiere project, a Final Cut Pro XML or
//! an OpenTimelineIO file as comps, for File ▸ Import, scripts and agents.

use std::path::Path;

use bae_interop_ae::{Effects, ImportOptions, ImportPlan, ImportReport};
use bae_model::{Command, CommandError, CommandRegistry, Op, Stage, Transaction};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::timeline::Timeline;
use crate::{Choice, Error, to_comps};

/// Registers `timeline.import`; `effects` finds BAE's effect definitions.
pub fn register_commands(r: &mut CommandRegistry, effects: Effects) -> Result<(), CommandError> {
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
        let timeline = crate::read(path)?;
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
            sequences: chosen,
            audio: p.audio,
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
    let doc = to_comps(timeline, file, choice);
    let lookup = |m: &str| effects(m);
    bae_interop_ae::plan_import(&doc, file, stage, &lookup, options)
        .map_err(|e| Error::Format(e.to_string()))
}
