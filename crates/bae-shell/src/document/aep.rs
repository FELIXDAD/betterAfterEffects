//! A document whose project is After Effects' own ([`bae_host::aep`]).
//! A binary project keeps its source file and the corresponding BAE model
//! together. Both advance only after a successful replacement.
use super::{AssetLocator, Document, OpenedProject, Project};
use anyhow::Context as _;
use bae_host::{aep::Saving, view::ViewState};
use bae_interop_ae::{EffectLookup, ImportReport};
use std::path::Path;

pub(crate) use bae_host::aep::AeRefused;
pub use bae_host::aep::{AeRead, AepSource, save_ae};

/// What another program's project was read from, when it can be saved there again, and what
/// of it BAE does not have.
pub type ForeignRead = (Option<AepSource>, ImportReport);

impl Document {
    pub fn load_ae(
        path: &Path,
        effects: EffectLookup<'_>,
    ) -> anyhow::Result<(OpenedProject, AeRead)> {
        bae_host::aep::load_ae(path, effects)
    }

    /// Reads a Premiere project as a new one with its sequences: untitled, as nothing is
    /// saved back into it.
    pub fn load_premiere(
        path: &Path,
        effects: EffectLookup<'_>,
    ) -> anyhow::Result<(OpenedProject, ImportReport)> {
        let mut project = Project::new();
        let report = bae_interop_edit::open_into(path, &mut project.stage, effects)
            .with_context(|| path.display().to_string())?;
        for e in &report.entries {
            tracing::info!("not read: {} — {}: {}", e.location, e.what, e.detail);
        }
        let assets = AssetLocator::default();
        Ok((OpenedProject { project, assets }, report))
    }

    /// Before an AE project is saved as BAE's own: what BAE did not read of it
    /// stays behind in the `.aep`, and the user is told first.
    pub(super) fn leave_ae(&self) -> anyhow::Result<()> {
        if self.aep.is_none() || self.ae_without {
            return Ok(());
        }
        bae_host::aep::leave_ae(self.stage())
    }

    /// Writes the project as the AE project `path`; what to tell the user of
    /// it besides ([`Document::take_save_notes`]).
    pub(super) fn write_aep(&self, path: &Path) -> anyhow::Result<(AepSource, Vec<String>)> {
        let view = ViewState::saved_in(&self.project.manifest);
        let (what, source) = (self.saving(view.as_ref()), self.aep.as_ref());
        bae_host::aep::write_aep(what, source, self.ae_without, path)
    }

    /// Writes a copy for the older After Effects `to` at `path`; what to tell the
    /// user of it besides.
    pub(super) fn write_older_copy(
        &self,
        path: &Path,
        to: bae_interop_ae::aep::Older,
    ) -> anyhow::Result<Vec<String>> {
        let view = ViewState::saved_in(&self.project.manifest);
        let (what, source) = (self.saving(view.as_ref()), self.aep.as_ref());
        bae_host::aep::write_older_copy(what, source, self.ae_without, path, to)
    }

    fn saving<'a>(&'a self, view: Option<&'a ViewState>) -> Saving<'a> {
        Saving {
            stage: self.stage(),
            base_dir: self.project.base_dir(),
            view,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::document::Outcome;
    use bae_host::aep::each_text;
    use bae_interop_ae::{aep, export};
    use bae_ui::Invocation;
    use serde_json::json;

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

    /// What is random starts from a layer's path: after an `.aep` was saved and
    /// opened the paths are what they were, though the names shown would make other
    /// ones (BAE's Chinese default names, a layer that was renamed, a name with
    /// brackets), and what refers to them does.
    #[test]
    fn a_saved_aep_opens_with_the_same_paths() {
        let dir = tempfile::tempdir().unwrap();
        let aep = dir.path().join("Names.aep");
        let mut doc = Document::new(None);
        bae_motion::register_commands(&mut doc.commands);
        let run = |doc: &mut Document, command: &str, args: serde_json::Value| {
            let done = doc.run(&Invocation::with_params(command, args));
            assert!(matches!(done, Outcome::Changed), "{command}");
        };
        let name = |path: &str, name: &str| json!({"path":path,"attr":"name","value":{"type":"string","value":name}});
        run(
            &mut doc,
            "comp.create",
            json!({"name":"合成 1","width":320,"height":180,"fps":25}),
        );
        for layer in ["形状图层 1", "Tile", "A & <B>", "Plain", "Plain"] {
            run(
                &mut doc,
                "layer.create",
                json!({"comp":"/comps/Comp_1","kind":"solid","name":layer,"size":[80,60],"color":[1.,0.25,0.,1.]}),
            );
        }
        let layers = "/comps/Comp_1/layers";
        // (A mask that moves at random: as an effect, it is told by its place.)
        run(
            &mut doc,
            "mask.create",
            json!({"layer":format!("{layers}/Shape_Layer_1"),"kind":"rect","size":[40,30],"position":[40,30]}),
        );
        let mask = format!("{layers}/Shape_Layer_1/masks/Mask_1");
        run(
            &mut doc,
            "attr.set_expression",
            json!({"path":mask,"attr":"opacity","source":"wiggle(2, 30)"}),
        );
        run(&mut doc, "attr.set", name(&mask, "Edge (soft)"));
        run(
            &mut doc,
            "attr.set",
            name(&format!("{layers}/Tile"), "Title"),
        );
        run(
            &mut doc,
            "layer.set_parent",
            json!({"layers":[format!("{layers}/Tile")],"parent":format!("{layers}/Shape_Layer_1")}),
        );
        let paths = |doc: &Document| -> Vec<String> {
            let all = doc.stage().traverse().into_iter();
            all.map(|p| p.to_string())
                .filter(|p| p.starts_with("/comps/"))
                .collect()
        };
        let parent = |doc: &Document, layer: &str| {
            let layer = bae_model::PrimPath::new(layer).unwrap();
            let parent = bae_motion::query::attr_spec(doc.stage(), &layer, "parent");
            parent.unwrap().value.clone()
        };
        let list = |file: &Path| {
            let file = std::fs::read(file).unwrap();
            String::from_utf8_lossy(&file)
                .matches("<bae:paths>")
                .count()
        };
        let (was, whose) = (paths(&doc), parent(&doc, &format!("{layers}/Tile")));
        doc.save_as(&aep).unwrap();
        assert_eq!(list(&aep), 1);
        doc.open(&aep).unwrap();
        assert_eq!(paths(&doc), was);
        assert_eq!(parent(&doc, &format!("{layers}/Tile")), whose);

        // Changed, and saved into that file.
        let plain = format!("{layers}/Plain");
        run(&mut doc, "attr.set", name(&plain, "Title"));
        doc.save().unwrap();
        assert_eq!(list(&aep), 1);
        doc.open(&aep).unwrap();
        assert_eq!(paths(&doc), was);
        assert_eq!(parent(&doc, &format!("{layers}/Tile")), whose);
        // With names that make the same paths there is no list. (Of two layers with
        // one name the upper is read first: they would change places.)
        for (layer, now) in [
            ("Shape_Layer_1", "Shape Layer 1"),
            ("Tile", "Tile"),
            ("Plain", "Plain"),
        ] {
            run(
                &mut doc,
                "attr.set",
                name(&format!("{layers}/{layer}"), now),
            );
        }
        run(&mut doc, "attr.set", name("/comps/Comp_1", "Comp 1"));
        run(&mut doc, "attr.set", name(&mask, "Mask 1"));
        run(
            &mut doc,
            "layer.delete",
            json!({"layers":[format!("{layers}/A____B_"), format!("{layers}/Plain_2")]}),
        );
        doc.save().unwrap();
        assert_eq!(list(&aep), 0);
    }

    /// After Effects finds a font by its PostScript name. A project of BAE
    /// 0.2.0 has the family's, `Arial`, in a text nobody chose a font for: in
    /// the `.aep` it is `ArialMT`, in a file 0.2.0 wrote too once saved again.
    /// The user is told of a font no one has here, once.
    #[test]
    fn fonts_are_in_the_aep_by_their_postscript_names() {
        let fonts = bae_text::FontSystem::new().postscript_name("Arial");
        let arial = fonts.unwrap_or_else(|| "Arial".into());
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("Fonts.aep");
        let mut doc = Document::new(None);
        bae_motion::register_commands(&mut doc.commands);
        let text = |font: &str| {
            let mut text = bae_model::TextDocument::new("Ab", font, 40.0);
            let mut run = text.style.clone();
            run.font = "Arial".into();
            text.runs = vec![bae_model::StyleRun {
                start: 1,
                style: run,
            }];
            text
        };
        doc.run(&Invocation::with_params(
            "comp.create",
            json!({"name": "Main", "width": 320, "height": 180, "fps": 25}),
        ));
        for (name, font) in [("One", "Arial"), ("Two", "No Such Font 26")] {
            let made = doc.run(&Invocation::with_params(
                "text.create",
                json!({"comp": "/comps/Main", "name": name, "text": "Ab", "position": [0, 100]}),
            ));
            assert!(matches!(made, Outcome::Changed));
            let value = bae_model::Value::TextDocument(Box::new(text(font)));
            let path = format!("/comps/Main/layers/{name}");
            doc.run(&Invocation::with_params(
                "attr.set",
                json!({"path": path, "attr": "text:source", "value": value}),
            ));
        }
        // As 0.2.0 wrote it.
        let old = aep::encode(
            &export::export(doc.stage(), &Default::default()),
            &|_: &str| None,
        );
        doc.save_as(&file).unwrap();
        let fonts_in = |file: &Path| {
            let mut doc = Document::new(None);
            doc.open(file).unwrap();
            let mut trees = doc.stage().flatten();
            let mut fonts = Vec::new();
            each_text(&mut trees, &mut |t| {
                let runs = t.runs.iter().map(|r| r.style.font.clone());
                fonts.extend(runs.chain([t.style.font.clone()]));
            });
            fonts.sort();
            fonts.dedup();
            fonts
        };
        let want = [arial.as_str(), "No Such Font 26"];
        assert_eq!(fonts_in(&file), want);
        let notes = doc.take_save_notes();
        assert!(
            notes[0].contains("No Such Font 26") && notes.len() == 1,
            "{notes:?}"
        );
        doc.save().unwrap();
        assert!(doc.take_save_notes().is_empty());

        std::fs::write(&file, old.unwrap()).unwrap();
        assert_eq!(fonts_in(&file), ["Arial", "No Such Font 26"]);
        doc.open(&file).unwrap();
        doc.save().unwrap();
        assert_eq!(fonts_in(&file), want);
        assert!(doc.take_save_notes().is_empty());
    }

    /// A `.aep` BAE wrote before 0.2, whose keyframe lists say there is room
    /// for 4: opened and saved as it is, AE opens it again.
    #[test]
    fn saving_an_old_aep_again_mends_its_keyframe_lists() {
        let dir = tempfile::tempdir().unwrap();
        let aep = dir.path().join("Old.aep");
        let mut doc = Document::new(None);
        bae_motion::register_commands(&mut doc.commands);
        let mut commands = vec![
            (
                "comp.create",
                json!({"name":"Main","width":320,"height":180,"fps":25}),
            ),
            (
                "layer.create",
                json!({"comp":"/comps/Main","kind":"solid","name":"Tile","size":[80,60],"color":[1.,0.25,0.,1.]}),
            ),
        ];
        commands.extend((0..9).map(|i| {
            (
                "key.set",
                json!({"path":"/comps/Main/layers/Tile","attr":"transform:opacity","time":i * 28_224_000,"keyframe":{"value":{"type":"float","value":f64::from(i)}}}),
            )
        }));
        for (command, args) in commands {
            assert!(matches!(
                doc.run(&Invocation::with_params(command, args)),
                Outcome::Changed
            ));
        }
        doc.save_as(&aep).unwrap();
        let good = std::fs::read(&aep).unwrap();
        let mut old = good.clone();
        let nine = [b"\0\xd0\x0b\xee\0\0\0\0".as_slice(), &9u32.to_be_bytes()].concat();
        let at = (0..old.len())
            .find(|&i| old[i..].starts_with(&nine))
            .unwrap();
        assert_eq!(old[at + 12..at + 16], 3u32.to_be_bytes());
        old[at + 12..at + 16].copy_from_slice(&1u32.to_be_bytes());
        old[at + 28..at + 32].copy_from_slice(&4u32.to_be_bytes());
        std::fs::write(&aep, &old).unwrap();
        doc.open(&aep).unwrap();
        doc.save().unwrap();
        assert!(std::fs::read(&aep).unwrap() == good);
    }

    /// A `.aep` of AE's, changed where AE's file and BAE's writing of it do
    /// not line up (the orientation of a 3D layer, which AE writes and BAE
    /// does not while it is 0), is saved all the same; so is a change that
    /// has no place in an AE file.
    #[test]
    fn a_change_that_does_not_fit_the_ae_file_is_saved() {
        let dir = tempfile::tempdir().unwrap();
        let aep = dir.path().join("Changed.aep");
        let fixture = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../crates/bae-interop-ae/tests/aep/t6.aep.gz"
        );
        let mut bytes = Vec::new();
        let mut packed = flate2::read::GzDecoder::new(std::fs::File::open(fixture).unwrap());
        std::io::Read::read_to_end(&mut packed, &mut bytes).unwrap();
        std::fs::write(&aep, bytes).unwrap();
        let mut doc = Document::new(None);
        bae_motion::register_commands(&mut doc.commands);
        doc.open(&aep).unwrap();
        let comps = bae_motion::query::comps(doc.stage());
        let layers: Vec<_> = comps
            .iter()
            .flat_map(|c| doc.stage().children(&bae_motion::query::layers_folder(c)))
            .collect();
        let set = |path: &bae_model::PrimPath, attr: &str, value: serde_json::Value| {
            Invocation::with_params(
                "attr.set",
                json!({"path": path.as_str(), "attr": attr, "value": value}),
            )
        };
        let turned = json!({"type": "vec3", "value": [10.0, 20.0, 30.0]});
        for layer in &layers {
            let three_d = json!({"type": "bool", "value": true});
            doc.run(&set(layer, "three_d", three_d));
            doc.run(&set(layer, "transform:orientation", turned.clone()));
        }
        doc.save().unwrap();
        doc.open(&aep).unwrap();
        for layer in &layers {
            let v = doc.stage().prim(layer).unwrap();
            assert_eq!(
                v.value("transform:orientation"),
                Some(&bae_model::Value::Vec3([10.0, 20.0, 30.0])),
                "{layer}"
            );
        }
    }

    /// What BAE did not read of an AE project (here published properties of a comp
    /// that is not there, and a layer's values for them) is said, with its comp and
    /// layer, before the project is saved as BAE's own, and again before that is
    /// saved as an AE project; the AE project itself keeps it (issue 2192).
    #[test]
    fn what_was_not_read_of_an_ae_project_is_said_before_it_is_left() {
        let fixture = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../crates/bae-interop-ae/tests/aep/essential_nested.aep.gz"
        );
        let mut bytes = Vec::new();
        let mut packed = flate2::read::GzDecoder::new(std::fs::File::open(fixture).unwrap());
        std::io::Read::read_to_end(&mut packed, &mut bytes).unwrap();
        let dir = tempfile::tempdir().unwrap();
        let whole = dir.path().join("Whole.aep");
        std::fs::write(&whole, &bytes).unwrap();
        let mut at = 0;
        while let Some(i) = bytes[at..].windows(4).position(|w| w == b"CCId") {
            at += i + 8;
            bytes[at..at + 4].copy_from_slice(&9999u32.to_be_bytes());
        }
        let aep = dir.path().join("Unread.aep");
        std::fs::write(&aep, &bytes).unwrap();
        let mut doc = Document::new(None);
        bae_motion::register_commands(&mut doc.commands);
        let refused = |saved: anyhow::Result<()>| {
            let error = saved.expect_err("not asked");
            error
                .downcast_ref::<AeRefused>()
                .expect("a question")
                .clone()
        };

        // Everything was read of this one.
        doc.open(&whole).unwrap();
        doc.save_as(&dir.path().join("Whole.bae")).unwrap();

        doc.open(&aep).unwrap();
        doc.save().unwrap();
        let bae = dir.path().join("Unread.bae");
        for asked in [doc.save_a_copy(&bae), doc.save_as(&bae)] {
            let asked = refused(asked);
            assert!(asked.unread && asked.without.is_some());
            for said in ["Outer › middle layer", "Middle › inner layer", "“Level”"] {
                assert!(asked.text.contains(said), "{}", asked.text);
            }
            assert!(!bae.exists());
        }
        doc.leaving_out(|doc| doc.save_as(&bae)).unwrap();
        // Told once.
        doc.save().unwrap();
        doc.open(&bae).unwrap();
        doc.save().unwrap();
        let again = dir.path().join("Again.aep");
        let asked = refused(doc.save_as(&again));
        assert!(
            asked.text.contains("Outer › middle layer"),
            "{}",
            asked.text
        );
        doc.leaving_out(|doc| doc.save_as(&again)).unwrap();
        doc.open(&again).unwrap();
        doc.save_as(&dir.path().join("Again.bae")).unwrap();
    }
}
