from ed import edit
p='apps/bae/src/document.rs'
edit(p, [
("""//! when the project was last opened or saved.
""","""//! when the project was last opened or saved.
//!
//! The project's history of versions (named versions and automatic snapshots,
//! `history.loro` in a `.bae` folder) is loaded and saved with it; while a
//! version is shown read-only, [`Document::stage`] is that version and no
//! command runs.
"""),
("""use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
""","""use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Instant, SystemTime};
"""),
("""use bae_package::{AssetLocator, OpenedProject};
""","""use bae_package::{AssetLocator, OpenedProject};
use bae_sync::{CheckpointId, VersionView};
use bae_ui_collab::SharedVersions;
"""),
("""    /// The open project's named versions (loaded when an agent first asks).
    versions: Option<bae_agent::NamedVersions>,""","""    /// The project's named versions and automatic snapshots (an app
    /// resource too: the Version History panel reads it).
    versions: SharedVersions,
    /// The version shown read-only in place of the project.
    viewing: Option<Viewing>,"""),
("""/// What [`Document::run`] did with an invocation.
#[derive(Debug)]
pub enum Outcome {""","""/// A version shown read-only (Version History ▸ View).
struct Viewing {
    /// As the Version History panel lists it.
    name: String,
    view: VersionView,
}

/// What [`Document::run`] did with an invocation.
#[derive(Debug)]
pub enum Outcome {"""),
("""    /// The command failed.
    Failed(CommandError),
}""","""    /// The command failed.
    Failed(CommandError),
    /// A version is shown read-only: nothing changes it.
    ReadOnly,
}"""),
("""            commands: {
                // Model commands plus the agent proposal commands (accept / reject).
                let mut commands = CommandRegistry::with_builtins();
                bae_agent::register_commands(&mut commands);
                commands
            },""","""            commands: {
                // Model commands plus the agent proposal commands (accept /
                // reject) and Version History's restore (`version.revert`).
                let mut commands = CommandRegistry::with_builtins();
                bae_agent::register_commands(&mut commands);
                bae_sync::register_commands(&mut commands);
                commands
            },"""),
("""            agent_commands: None,
            versions: None,
            origin: None,
        };""","""            agent_commands: None,
            versions: SharedVersions::default(),
            viewing: None,
            origin: None,
        };"""),
("""    pub fn stage(&self) -> &Stage {
        &self.project.stage
    }
""","""    /// The project, or the version shown read-only.
    pub fn stage(&self) -> &Stage {
        self.viewing
            .as_ref()
            .map_or(&self.project.stage, |v| v.view.stage())
    }

    /// The project's versions (insert it as an app resource for the Version
    /// History panel).
    pub fn versions(&self) -> &SharedVersions {
        &self.versions
    }
"""),
("""    /// Whether the project changed since it was opened or last saved.
    pub fn is_dirty(&self) -> bool {
        SavePoint::of(&self.project.stage) != self.saved
    }""","""    /// Whether the project or its versions changed since it was opened or
    /// last saved.
    pub fn is_dirty(&self) -> bool {
        self.project_changed() || self.versions.lock().unsaved()
    }

    fn project_changed(&self) -> bool {
        SavePoint::of(&self.project.stage) != self.saved
    }"""),
("""    pub fn title(&self) -> String {
        let mark = if self.is_dirty() { " *" } else { "" };
        format!("{} - {}{mark}", bae_platform::APP_NAME, self.display_name())
    }""","""    /// A version shown read-only follows ("… - Version 2 (Read Only)").
    pub fn title(&self) -> String {
        let mark = if self.is_dirty() { " *" } else { "" };
        let viewing = self.viewing.as_ref().map_or_else(String::new, |v| {
            format!(" - {}", tr("{name} (Read Only)").replace("{name}", &v.name))
        });
        format!(
            "{} - {}{mark}{viewing}",
            bae_platform::APP_NAME,
            self.display_name()
        )
    }"""),
("""    /// Run a command id: undo/redo or a registered model command.
    pub fn run(&mut self, inv: &Invocation) -> Outcome {
        let stage = &mut self.project.stage;""","""    /// Run a command id: undo/redo or a registered model command.
    pub fn run(&mut self, inv: &Invocation) -> Outcome {
        if self.viewing.is_some() && (self.command(&inv.id).is_some() || is_undo(&inv.id)) {
            return Outcome::ReadOnly;
        }
        let stage = &mut self.project.stage;"""),
("""            id => {
                let Some(cmd) = self
                    .commands
                    .get(id)
                    .cloned()
                    .or_else(|| self.module_commands.as_ref()?.get(id))
                else {
                    return Outcome::Unknown;
                };""","""            id => {
                let Some(cmd) = self.command(id) else {
                    return Outcome::Unknown;
                };"""),
("""        if changed {
            Outcome::Changed
        } else {
            Outcome::Unchanged
        }
    }

    /// Run  on the project""","""        if changed {
            Outcome::Changed
        } else {
            Outcome::Unchanged
        }
    }

    fn command(&self, id: &str) -> Option<Arc<dyn bae_model::DynCommand>> {
        self.commands
            .get(id)
            .cloned()
            .or_else(|| self.module_commands.as_ref()?.get(id))
    }

    // ---- versions ----

    /// Name the project as it is now (File ▸ Save Version…).
    pub fn create_version(&mut self, name: &str, note: &str) -> anyhow::Result<()> {
        self.versions
            .lock()
            .history
            .create_checkpoint(&self.project.stage, &self.author, name, note)?;
        Ok(())
    }

    /// Rename a version; an automatic snapshot becomes a named version
    /// (under a new ID).
    pub fn rename_version(
        &mut self,
        id: &CheckpointId,
        name: &str,
        note: &str,
    ) -> anyhow::Result<()> {
        let mut versions = self.versions.lock();
        let renamed = versions
            .history
            .rename_checkpoint(id, &self.author, name, Some(note))?;
        if versions.viewing.as_ref() == Some(id) {
            versions.viewing = Some(renamed);
            if let Some(v) = &mut self.viewing {
                v.name = name.to_owned();
            }
        }
        drop(versions);
        self.save_versions()
    }

    pub fn delete_version(&mut self, id: &CheckpointId) -> anyhow::Result<()> {
        if self.versions.lock().viewing.as_ref() == Some(id) {
            self.return_to_current();
        }
        self.versions
            .lock()
            .history
            .delete_checkpoint(id, &self.author)?;
        self.save_versions()
    }

    /// Show a version read-only in place of the project.
    pub fn view_version(&mut self, id: &CheckpointId, name: &str) -> anyhow::Result<()> {
        let mut versions = self.versions.lock();
        let view = versions.history.view(&self.project.stage, id)?;
        versions.viewing = Some(id.clone());
        self.viewing = Some(Viewing {
            name: name.to_owned(),
            view,
        });
        Ok(())
    }

    /// Back from a read-only version to the project.
    pub fn return_to_current(&mut self) {
        self.viewing = None;
        self.versions.lock().viewing = None;
    }

    /// The name of the version shown read-only.
    pub fn viewing(&self) -> Option<&str> {
        self.viewing.as_ref().map(|v| v.name.as_str())
    }

    /// Put the project back to a version: one undoable step.
    pub fn restore_version(&mut self, id: &CheckpointId) -> Outcome {
        self.return_to_current();
        let Some(version) = self
            .versions
            .lock()
            .history
            .checkpoint(id)
            .map(|c| c.version)
        else {
            return Outcome::Unchanged;
        };
        let Some(cmd) = self.command("version.revert") else {
            return Outcome::Unknown;
        };
        if let Some(log) = &self.history {
            log.label_next(tr("Restore Version"));
        }
        let params = serde_json::json!({ "version": version.to_json() });
        match self
            .project
            .stage
            .transact(&self.author, "Restore Version", |tx| cmd.run_json(tx, params))
        {
            Ok((_, event)) if event.is_empty() => Outcome::Unchanged,
            Ok(_) => Outcome::Changed,
            Err(error) => Outcome::Failed(error),
        }
    }

    /// Make an automatic snapshot when one is due (Preferences ▸ Project ▸
    /// Version History); returns when one may be due next.
    pub fn tick_versions(&mut self, now: Instant) -> Option<Instant> {
        let made = {
            let mut guard = self.versions.lock();
            let v = &mut *guard;
            v.auto.tick(
                &mut v.history,
                &self.project.stage,
                &self.author,
                SystemTime::now(),
                now,
            )
        };
        match made {
            Ok(Some(_)) => {
                if let Err(error) = self.save_versions() {
                    tracing::warn!("automatic snapshot not saved: {error:#}");
                }
            }
            Ok(None) => {}
            Err(error) => tracing::warn!("automatic snapshot failed: {error}"),
        }
        self.versions.lock().auto.due_at().filter(|at| *at > now)
    }

    /// Write the versions now when the project on disk is the one they name
    /// (a `.bae` folder without unsaved changes); otherwise they are written
    /// with the next save.
    pub fn save_versions(&mut self) -> anyhow::Result<()> {
        if self.project_changed() {
            return Ok(());
        }
        let Some(dir) = self.location().filter(|p| p.is_dir()).map(Path::to_owned) else {
            return Ok(());
        };
        let mut versions = self.versions.lock();
        versions
            .history
            .save(&dir)
            .with_context(|| dir.display().to_string())?;
        versions.mark_saved();
        Ok(())
    }
}

    /// Run  on the project"""),
("""        let registry = self.agent_registry();
        let versions = self
            .versions
            .get_or_insert_with(|| bae_agent::named_versions(&self.project));
        let written = std::cell::RefCell::new(Vec::new());""","""        let registry = self.agent_registry();
        let shared = self.versions.clone();
        let mut versions = shared.lock();
        let before = versions.history.version();
        let written = std::cell::RefCell::new(Vec::new());"""),
("""        let result = f(&mut bae_agent::WorkspaceMut {
            project: &mut self.project,
            registry: &registry,
            history: versions,""","""        let result = f(&mut bae_agent::WorkspaceMut {
            project: &mut self.project,
            registry: &registry,
            history: &mut versions.history,"""),
("""                selection,
            }),
        });
        (result, written.into_inner())
    }""","""                selection,
            }),
        });
        let changed = versions.history.version() != before;
        drop(versions);
        if changed && let Err(error) = self.save_versions() {
            tracing::warn!("versions an agent changed not saved: {error:#}");
        }
        (result, written.into_inner())
    }"""),
("""        self.assets = opened.assets;
        self.saved = SavePoint::of(&self.project.stage);
        self.versions = None;""","""        self.assets = opened.assets;
        self.saved = SavePoint::of(&self.project.stage);
        self.viewing = None;
        self.versions
            .lock()
            .reset(bae_agent::named_versions(&self.project));"""),
("""            copy.save_as(&tmp)?;
            if with_package && let Some(pkg) = self.assets.package() {""","""            copy.save_as(&tmp)?;
            self.versions.lock().history.save(&tmp)?;
            if with_package && let Some(pkg) = self.assets.package() {"""),
("""        let mut copy = self.detached_copy()?;
        copy.save_as(path)
            .with_context(|| path.display().to_string())?;
        if path.is_dir()
            && let Some(pkg) = self.assets.package()
        {""","""        let mut copy = self.detached_copy()?;
        copy.save_as(path)
            .with_context(|| path.display().to_string())?;
        if path.is_dir() {
            self.versions
                .lock()
                .history
                .save(path)
                .with_context(|| path.display().to_string())?;
        }
        if path.is_dir()
            && let Some(pkg) = self.assets.package()
        {"""),
("""        self.write_copy(target, true)?;
        let context = || target.display().to_string();
        self.project.save_as(target).with_context(context)?;
        self.saved = SavePoint::of(&self.project.stage);""","""        self.write_copy(target, true)?;
        let context = || target.display().to_string();
        self.project.save_as(target).with_context(context)?;
        self.saved = SavePoint::of(&self.project.stage);
        self.versions.lock().mark_saved();"""),
("""        } else {
            self.project.save_as(target).with_context(context)?;
            if let Some(pkg) = &package {
                for name in &embedded {
                    pkg.extract_entry(name, &target.join(native(name)))
                        .with_context(context)?;
                }
            }
        }
        self.saved = SavePoint::of(&self.project.stage);""","""        } else {
            self.project.save_as(target).with_context(context)?;
            self.versions
                .lock()
                .history
                .save(target)
                .with_context(context)?;
            if let Some(pkg) = &package {
                for name in &embedded {
                    pkg.extract_entry(name, &target.join(native(name)))
                        .with_context(context)?;
                }
            }
        }
        self.saved = SavePoint::of(&self.project.stage);
        // A `.baez` package has no place for them: they stay with the session.
        self.versions.lock().mark_saved();"""),
])
