//! A binary project keeps its source file and the corresponding BAE model
//! together. Both advance only after a successful replacement.
use super::{AssetLocator, Document, OpenedProject, Project, same_path};
use anyhow::Context as _;
use bae_interop_ae::{EffectLookup, ImportReport, Interchange, aep, export};
use std::path::{Path, PathBuf};

pub struct AepSource {
    pub(super) path: PathBuf,
    bytes: Vec<u8>,
    model: Interchange,
}

pub type AeRead = (AepSource, ImportReport);

impl Document {
    pub fn load_ae(
        path: &Path,
        effects: EffectLookup<'_>,
    ) -> anyhow::Result<(OpenedProject, AeRead)> {
        let context = || path.display().to_string();
        let bytes = std::fs::read(path).with_context(context)?;
        let input = bae_interop_ae::read_project_bytes(path, &bytes).with_context(context)?;
        let mut project = Project::new();
        let report = bae_interop_ae::open_document_into(&input, path, &mut project.stage, effects)
            .with_context(context)?;
        let model = export::export(&project.stage, &Default::default());
        let source = AepSource {
            path: path.to_owned(),
            bytes,
            model,
        };
        Ok((
            OpenedProject {
                project,
                assets: AssetLocator::default(),
            },
            (source, report),
        ))
    }

    pub(super) fn write_aep(&self, path: &Path) -> anyhow::Result<AepSource> {
        let source = self.aep.as_ref();
        let model = export::export(self.stage(), &Default::default());
        let source = source.filter(|s| aep::is_aep(&s.bytes));
        let bytes = match source {
            Some(prev)
                if prev.model.prims == model.prims
                    && prev.model.report.unsupported == model.report.unsupported =>
            {
                prev.bytes.clone()
            }
            _ => {
                if let Some(item) = model.report.unsupported.first() {
                    anyhow::bail!("unsupported AE export: {}", item.code);
                }
                if let Some(prev) = source {
                    let result = aep::encode_edits(&prev.bytes, &prev.model, &model)?;
                    anyhow::ensure!(result != prev.bytes, "no encoded AE change");
                    result
                } else {
                    aep::encode(&model)?
                }
            }
        };
        let expected = source
            .filter(|s| same_path(&s.path, path))
            .map(|s| s.bytes.as_slice());
        aep::save_aep(path, &bytes, expected).with_context(|| path.display().to_string())?;
        Ok(AepSource {
            path: path.to_owned(),
            bytes,
            model,
        })
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::document::Outcome;
    use bae_ui::Invocation;
    use serde_json::json;

    /// #737 B: saving a shared project as an AE project (the early return
    /// in `write`) leaves the shared folder like any Save As; a copy does
    /// not.
    #[test]
    fn saving_as_an_ae_project_leaves_the_shared_folder() {
        let dir = tempfile::tempdir().unwrap();
        let bae = dir.path().join("Shared.bae");
        let aep = dir.path().join("Film.aep");
        let mut doc = Document::new(None);
        bae_motion::register_commands(&mut doc.commands);
        for (command, args) in [
            (
                "comp.create",
                json!({"name":"Main","width":320,"height":180,"fps":25}),
            ),
            (
                "layer.create",
                json!({"comp":"/comps/Main","kind":"solid","name":"Tile","size":[80,60],"color":[1.,0.25,0.,1.]}),
            ),
        ] {
            assert!(matches!(
                doc.run(&Invocation::with_params(command, args)),
                Outcome::Changed
            ));
        }
        doc.save_as(&bae).unwrap();
        doc.share(
            bae_sync::ClientId::new("alice").unwrap(),
            std::sync::Arc::new(|| {}),
        )
        .unwrap();
        doc.save_a_copy(&dir.path().join("Copy.aep")).unwrap();
        assert!(doc.sharing().is_some() && doc.take_left().is_empty());
        doc.save_as(&aep).unwrap();
        assert!(doc.sharing().is_none());
        assert_eq!(doc.location(), Some(aep.as_path()));
        let left = doc.take_left();
        assert_eq!(left.len(), 1);
        assert_eq!(left[0].folder, bae);
        while doc.has_closings() {
            doc.reap_closings();
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
    }

    #[test]
    fn new_solid_save_copy_and_format_switch() {
        let dir = tempfile::tempdir().unwrap();
        let aep = dir.path().join("New.aep");
        let bae = dir.path().join("Native.bae");
        let mut doc = Document::new(None);
        bae_motion::register_commands(&mut doc.commands);
        for (command, args) in [
            (
                "comp.create",
                json!({"name":"Main","width":320,"height":180,"fps":25}),
            ),
            (
                "layer.create",
                json!({"comp":"/comps/Main","kind":"solid","name":"Tile","size":[80,60],"color":[1.,0.25,0.,1.]}),
            ),
        ] {
            assert!(matches!(
                doc.run(&Invocation::with_params(command, args)),
                Outcome::Changed
            ));
        }
        doc.save_as(&bae).unwrap();
        doc.save_as(&aep).unwrap();
        assert_eq!(doc.location(), Some(aep.as_path()));
        assert!(!doc.is_dirty());
        let first = std::fs::read(&aep).unwrap();
        let rename = Invocation::with_params(
            "attr.set",
            json!({"path":"/comps/Main","attr":"name","value":{"type":"string","value":"Revised"}}),
        );
        assert!(matches!(doc.run(&rename), Outcome::Changed));
        let copy = dir.path().join("Copy.aep");
        doc.save_a_copy(&copy).unwrap();
        assert!(doc.is_dirty());
        assert_eq!(std::fs::read(&aep).unwrap(), first);
        doc.save().unwrap();
        assert!(!doc.is_dirty());
        assert_eq!(std::fs::read(&aep).unwrap(), std::fs::read(&copy).unwrap());
        doc.open(&aep).unwrap();
        let comps = bae_motion::query::comps(doc.stage());
        assert_eq!(comps.len(), 1);
        assert_eq!(
            bae_motion::query::display_name_of(doc.stage(), &comps[0]),
            "Revised"
        );
        doc.save_as(&bae).unwrap();
        assert_eq!(doc.location(), Some(bae.as_path()));
        assert!(doc.origin().is_none());
    }
}
