//! Which compositions were open when a project was saved, so opening it shows
//! them again: BAE's projects have it in `project.json` under
//! [`MANIFEST_KEY`], After Effects' own among their items
//! ([`bae_interop_ae::aep::OpenComps`]).

use bae_interop_ae::Interchange;
use bae_interop_ae::aep::{self, OpenComps};
use bae_model::{AE_ID, PrimPath, ProjectManifest, Stage, Time, Value};
use bae_motion::query;
use serde::{Deserialize, Serialize};

/// `project.json` key of the saved view.
pub const MANIFEST_KEY: &str = "view";

/// The saved view.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ViewState {
    /// Open compositions (Timeline tabs) in tab order, with their current times.
    #[serde(default)]
    pub comps: Vec<OpenComp>,
    /// The composition shown in the viewer and the Timeline.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active: Option<PrimPath>,
}

/// One open composition.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct OpenComp {
    pub path: PrimPath,
    /// Current time (comp time, flicks).
    #[serde(default)]
    pub time: Time,
}

impl ViewState {
    /// The one `manifest` has.
    pub fn saved_in(manifest: &ProjectManifest) -> Option<Self> {
        let view = manifest.extra.get(MANIFEST_KEY)?;
        serde_json::from_value(view.clone()).ok()
    }

    /// Puts it into `manifest`.
    pub fn save_in(&self, manifest: &mut ProjectManifest) {
        if let Ok(view) = serde_json::to_value(self) {
            manifest.extra.insert(MANIFEST_KEY.to_owned(), view);
        }
    }

    /// The one of the AE project `file`, which `stage` was read from. `None`
    /// where no comp was open.
    pub(crate) fn in_ae(file: &[u8], stage: &Stage) -> Option<Self> {
        let open = aep::open_comps(file);
        let comps = query::comps(stage);
        let path = |id: u32| {
            let mut comps = comps.iter();
            comps.find(|c| ae_id(stage, c) == Some(id)).cloned()
        };
        let shown: Vec<_> = open
            .comps
            .iter()
            .filter_map(|&(id, time)| {
                Some(OpenComp {
                    path: path(id)?,
                    time: Time::from_seconds(time),
                })
            })
            .collect();
        (!shown.is_empty()).then(|| Self {
            comps: shown,
            active: open.active.and_then(path),
        })
    }

    /// It as the AE project has it that `model`, which is of `stage`, was
    /// written to.
    pub(crate) fn for_ae(&self, stage: &Stage, model: &Interchange) -> OpenComps {
        let id = |path: &PrimPath| aep::comp_in_file(model, ae_id(stage, path)?);
        let comps = self.comps.iter();
        OpenComps {
            comps: comps
                .filter_map(|c| Some((id(&c.path)?, c.time.as_seconds())))
                .collect(),
            active: self.active.as_ref().and_then(id),
        }
    }
}

fn ae_id(stage: &Stage, comp: &PrimPath) -> Option<u32> {
    match stage.prim(comp)?.value(AE_ID)? {
        Value::Int(id) => u32::try_from(*id).ok(),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use std::io::Read as _;
    use std::path::Path;

    use super::*;
    use crate::aep::{AepSource, load_ae, save_ae};
    use bae_model::Project;

    /// The ids and names of the tabs, and the one in front.
    fn tabs(project: &Project) -> (Vec<String>, Option<String>) {
        let view = ViewState::saved_in(&project.manifest).unwrap();
        let name = |path: &PrimPath| query::display_name_of(&project.stage, path);
        let comps = view.comps.iter().map(|c| name(&c.path)).collect();
        (comps, view.active.as_ref().map(name))
    }

    fn open(file: &Path) -> (Project, Option<AepSource>) {
        let defs = |m: &str| bae_effects::get(m).map(|b| b.registered_def());
        let (opened, (source, _)) = load_ae(file, &defs).unwrap();
        (opened.project, Some(source))
    }

    /// AE 26.2.1's own file, with two comps open: they come back in their
    /// order, and what is changed about them does, the file otherwise as it was.
    #[test]
    fn the_open_comps_of_an_ae_project_are_read_and_written() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("Meshes.aep");
        let fixture = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../crates/bae-interop-ae/tests/aep/meshes.aep.gz"
        );
        let mut bytes = Vec::new();
        let mut packed = flate2::read::GzDecoder::new(std::fs::File::open(fixture).unwrap());
        packed.read_to_end(&mut bytes).unwrap();
        std::fs::write(&file, &bytes).unwrap();

        let (mut project, mut source) = open(&file);
        let both = |front: &str| {
            let tabs = ["Defaults", "Changed"].map(String::from).to_vec();
            (tabs, Some(front.to_owned()))
        };
        assert_eq!(tabs(&project), both("Changed"));
        // Nothing was changed: AE's file, byte for byte.
        assert!(save_ae(&project, &mut source, &file).unwrap().is_empty());
        assert!(std::fs::read(&file).unwrap() == bytes);

        let mut view = ViewState::saved_in(&project.manifest).unwrap();
        view.active = Some(view.comps[0].path.clone());
        view.comps[0].time = Time::from_seconds(0.4);
        view.save_in(&mut project.manifest);
        save_ae(&project, &mut source, &file).unwrap();
        let (mut project, mut source) = open(&file);
        assert_eq!(tabs(&project), both("Defaults"));
        let back = ViewState::saved_in(&project.manifest).unwrap();
        assert_eq!(back, view);

        view.comps.reverse();
        view.save_in(&mut project.manifest);
        save_ae(&project, &mut source, &file).unwrap();
        let (mut project, mut source) = open(&file);
        assert_eq!(tabs(&project).0, ["Changed", "Defaults"]);

        // All closed: as a file that says nothing of it.
        ViewState::default().save_in(&mut project.manifest);
        save_ae(&project, &mut source, &file).unwrap();
        assert_eq!(ViewState::saved_in(&open(&file).0.manifest), None);
    }
}
