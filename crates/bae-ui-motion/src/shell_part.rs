//! What the motion library has to do with the program as a whole ([`ShellPart`]).

use std::any::Any;
use std::path::PathBuf;
use std::sync::Arc;

use bae_app::{App, Resources};
use bae_interop_ae::ImportReport;
use bae_model::Stage;
use bae_prefs::{Preferences, PrefsStore};
use bae_ui::Invocation;
use bae_ui::shell_part::{AudioOutput, ExtendedDisplay, OverHome, ShellPart};
use serde_json::json;

use crate::actions::ids;
use crate::session::{SharedSession, WeakSession};

/// Weak: the registry is not what keeps the session, which owns the audio output.
struct MotionPart(WeakSession);

impl SharedSession {
    /// This session's part in the program; the module registers it.
    pub fn shell_part(&self) -> Arc<dyn ShellPart> {
        Arc::new(MotionPart(self.downgrade()))
    }
}

impl ShellPart for MotionPart {
    fn started(&self, app: &App) {
        let prefs = app.resource::<Arc<PrefsStore>>().cloned();
        let prefs = prefs.unwrap_or_default();
        crate::tools::configure_camera_keys(app, &prefs);
        let session = self.0.clone();
        let apply = move |p: &Preferences| {
            let Some(session) = session.upgrade() else {
                return;
            };
            session.configure_output(
                p.str("audio.audio_default_output"),
                p.str("audio.audio_latency_ms")
                    .parse()
                    .expect("validated latency"),
            );
            session.lock().set_audio_mapping(
                p.str("audio.audio_map_left") == "channel_2",
                p.str("audio.audio_map_right") == "channel_1",
            );
        };
        apply(&prefs.current());
        prefs.subscribe(apply);
    }

    fn in_window(&self, app: &mut App) {
        let Some(session) = self.0.upgrade() else {
            return;
        };
        session.lock().use_system_clipboard();
        let Some(works) = app.resource::<bae_ui::work::Works>().cloned() else {
            return;
        };
        let session = self.0.clone();
        app.insert_resource(crate::artwork::Paster::new(move |placement| {
            if let Some(session) = session.upgrade() {
                works.add(crate::artwork::work(placement, session));
            }
        }));
    }

    fn screen(&self, space: Option<ExtendedDisplay>) {
        crate::display_color::set_extended_display(space);
    }

    fn fonts_changed(&self) {
        crate::ae_panels::character::fonts_changed();
    }

    fn read_from_ae(&self, app: &App, report: &dyn Any) -> bool {
        let (Some(report), Some(dialogs)) = (
            report.downcast_ref::<ImportReport>(),
            app.resource::<crate::SharedDialogs>(),
        ) else {
            return false;
        };
        crate::import::auto_reload::check_opened(app.resources(), report.changed_footage.clone());
        dialogs.ae_project_opened(report.clone());
        true
    }

    fn audio_output(&self, look: bool) -> Option<AudioOutput> {
        let session = self.0.upgrade()?;
        if look {
            session.refresh_output_devices();
        }
        let s = session.lock();
        let devices = s.output_devices();
        Some(AudioOutput {
            device: s
                .audio_output_info()
                .map(|(name, channels, rate)| (name.to_owned(), channels, rate)),
            buffer_ms: s.audio_buffer_ms(),
            default_name: devices.default_name.clone(),
            outputs: devices.outputs.clone(),
            pending: s.audio_device_pending(),
        })
    }

    fn import(&self, files: &[PathBuf]) -> Option<Invocation> {
        let params = json!({ "paths": files });
        Some(Invocation::with_params(ids::IMPORT_FILE, params))
    }

    fn over_home(&self, command: &str) -> OverHome {
        match command {
            ids::NEW_COMP | ids::PROJECT_SETTINGS => OverHome::Works,
            ids::IMPORT_FILE
            | ids::IMPORT_MULTIPLE
            | ids::IMPORT_AE_PROJECT
            | ids::IMPORT_PREMIERE_PROJECT
            | ids::IMPORT_PREMIERE_SEQUENCE => OverHome::OpensProject,
            _ => OverHome::No,
        }
    }

    fn is_quiet(&self, command: &str) -> bool {
        crate::why::is_quiet(command)
    }

    fn demo(&self) -> Vec<Invocation> {
        crate::demo::steps()
    }

    fn show_demo(&self, resources: &Resources, stage: &Stage) {
        crate::demo::open(resources, stage);
    }

    fn pose(&self, resources: &Resources, stage: &Stage, command: &Invocation) -> bool {
        crate::demo::pose(resources, stage, command)
    }
}
