//! Project versions for background rendering ([`bae_model::StageSnapshot`]).

pub use bae_model::StageSnapshot as PreviewSnapshot;

#[cfg(test)]
mod tests {
    use super::*;
    use bae_model::{PrimPath, Stage};

    pub fn stage_with_comp() -> (Stage, bae_model::CommandRegistry, PrimPath) {
        let mut stage = Stage::new();
        let mut reg = bae_model::CommandRegistry::with_builtins();
        bae_motion::register_commands(&mut reg);
        let author = bae_model::AuthorId::new("user:test").unwrap();
        let comp = reg
            .execute(
                &mut stage,
                &author,
                "comp.create",
                serde_json::json!({"name": "A"}),
            )
            .unwrap()
            .output;
        let comp = PrimPath::new(comp["path"].as_str().unwrap()).unwrap();
        (stage, reg, comp)
    }

    pub fn rename(
        reg: &bae_model::CommandRegistry,
        stage: &mut Stage,
        comp: &PrimPath,
        name: &str,
    ) {
        let author = bae_model::AuthorId::new("user:test").unwrap();
        reg.execute(
            stage,
            &author,
            "attr.set",
            serde_json::json!({"path": comp, "attr": "name",
                               "value": {"type": "string", "value": name}}),
        )
        .unwrap();
    }

    /// Each snapshot restores its own version, also after later edits, and a
    /// restored stage moves to another snapshot's version by taking its
    /// mirrors, publishing what changed.
    #[test]
    pub fn snapshots_restore_and_update_their_own_versions() {
        let (mut stage, reg, comp) = stage_with_comp();
        let name = |stage: &Stage| bae_motion::query::display_name_of(stage, &comp);
        let first = PreviewSnapshot::take(&stage);
        assert_eq!(name(&first.restore().unwrap()), "A");
        rename(&reg, &mut stage, &comp, "B");
        let second = PreviewSnapshot::take(&stage);
        rename(&reg, &mut stage, &comp, "C");
        assert_eq!(name(&second.restore().unwrap()), "B");
        assert_eq!(name(&first.restore().unwrap()), "A");
        let third = PreviewSnapshot::take(&stage);
        assert_eq!(name(&third.restore().unwrap()), "C");
        assert!(third.same_version(&PreviewSnapshot::take(&stage)));
        assert!(!second.same_version(&third));
        let mut restored = first.restore().unwrap();
        let events = third.update(&first, &mut restored).unwrap().unwrap();
        assert_eq!(name(&restored), "C");
        assert!(events.iter().any(|e| e.touches(&comp)));
        // And back.
        first.update(&third, &mut restored).unwrap().unwrap();
        assert_eq!(name(&restored), "A");
    }

    /// A dialog's preview is a version of its own, for the renderer and for
    /// the frames kept on disk; afterwards the project's own is back.
    #[test]
    pub fn a_preview_is_its_own_version() {
        let (mut stage, reg, comp) = stage_with_comp();
        let name = |stage: &Stage| bae_motion::query::display_name_of(stage, &comp);
        let author = bae_model::AuthorId::new("user:test").unwrap();
        let preview = |stage: &mut Stage, name: &str| {
            let mut params = serde_json::json!({"path": comp, "attr": "name",
                               "value": {"type": "string", "value": name}});
            params[bae_model::PREVIEW] = true.into();
            reg.execute(stage, &author, "attr.set", params).unwrap();
            PreviewSnapshot::take(stage)
        };
        let project = PreviewSnapshot::take(&stage);
        let first = preview(&mut stage, "P");
        let second = preview(&mut stage, "Q");
        let disk = [&project, &first, &second].map(PreviewSnapshot::disk_revision);
        assert!(disk[0] != disk[1] && disk[1] != disk[2] && disk[0] != disk[2]);
        let mut restored = project.restore().unwrap();
        for (from, to, shown) in [(&project, &first, "P"), (&first, &second, "Q")] {
            assert!(!to.same_version(from));
            to.update(from, &mut restored).unwrap().unwrap();
            assert_eq!(name(&restored), shown);
        }
        stage.end_preview().unwrap();
        let after = PreviewSnapshot::take(&stage);
        assert!(after.same_version(&project));
        assert_eq!(after.disk_revision(), disk[0]);
        after.update(&second, &mut restored).unwrap().unwrap();
        assert_eq!(name(&restored), "A");
    }

    /// A restored stage reads the snapshot's specs without a copy of the
    /// document, and edits made to the live stage afterwards do not reach it.
    #[test]
    pub fn restored_stages_share_specs_but_not_edits() {
        let (mut stage, reg, comp) = stage_with_comp();
        let snapshot = PreviewSnapshot::take(&stage);
        let restored = snapshot.restore().unwrap();
        let copied = restored.sublayers().map(|l| l.doc().len_ops()).max();
        assert_eq!(copied, Some(0), "no copy");
        rename(&reg, &mut stage, &comp, "B");
        assert_eq!(bae_motion::query::display_name_of(&restored, &comp), "A");
        assert_eq!(bae_motion::query::display_name_of(&stage, &comp), "B");
    }
}
