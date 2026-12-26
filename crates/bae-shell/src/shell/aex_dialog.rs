//! Dispatch only the result back onto the event loop, even for a modal plug-in.

use super::*;
use bae_aex::effect::dialog::{self, DialogAction};
use bae_aex::effect::drawn;
use bae_model::{BY_ITSELF, PREVIEW, PrimPath, UNDO_GROUP, UndoGroup};

/// A question to an AE plug-in no window belongs to: what a change of the user's
/// means for its other parameters and which controls it shows.
pub(super) struct Question {
    /// Its `step` is the undo step the answer belongs to (`None`: no step of the
    /// user's).
    request: dialog::Request,
    stage: bae_model::Stage,
    base: Option<std::path::PathBuf>,
    /// The window a plug-in's own one belongs to (Windows).
    owner: usize,
}

/// Whether the user changes values with command `id`: not Reset, a preset or a
/// script, after which AE only asks which controls to show.
fn is_users_edit(id: &str) -> bool {
    matches!(id, "attr.set" | "attr.set_at" | "attr.set_many")
}

impl Shell {
    /// Runs a command on the project; AE plug-ins hear of the changes to their
    /// parameters, and their answer joins the command's undo step. So do the
    /// sliders of a color picked for one of BAE's own effects.
    pub(super) fn run_watched(&mut self, inv: &mut Invocation) -> Outcome {
        let preview = inv.params.get(PREVIEW).is_some_and(|p| p == true);
        let edit = is_users_edit(&inv.id);
        if preview || matches!(inv.id.as_str(), ids::UNDO | ids::REDO) || !(edit || dialog::any()) {
            return self.document.run(inv);
        }
        let step = (edit || inv.id.starts_with("effect."))
            .then(|| inv.params.as_object_mut())
            .flatten()
            .and_then(|params| {
                let step = params
                    .entry(UNDO_GROUP)
                    .or_insert_with(|| serde_json::json!(UndoGroup::new()));
                serde_json::from_value(step.clone()).ok()
            });
        let before = dialog::before(self.document.stage());
        let outcome = self.document.run(inv);
        if matches!(outcome, Outcome::Changed) {
            for (effect, action) in dialog::questions(self.document.stage(), before, edit) {
                self.ask_aex(effect, action, step);
            }
            if edit {
                let time = |effect: &PrimPath| self.time_of(effect);
                let stage = self.document.stage();
                let edits = bae_ui_motion::effects::picked_colors(stage, before, &time);
                self.join_step(edits, step);
            }
        }
        outcome
    }

    /// The current time of the composition `effect` is in.
    fn time_of(&self, effect: &PrimPath) -> bae_model::Time {
        let stage = self.document.stage();
        let is_comp = |p: &PrimPath| {
            let comp = &bae_model::PrimType::COMP;
            stage.prim(p).is_some_and(|prim| prim.is_a(comp))
        };
        let session = self.app.resource::<bae_ui_motion::SharedSession>();
        (effect.ancestors().find(is_comp).zip(session))
            .map(|(comp, session)| session.lock().time(&comp))
            .unwrap_or_default()
    }

    /// Applies `edits` that follow a change of the user's, in its undo `step`
    /// (`None`: no step of the user's).
    fn join_step(&mut self, edits: Vec<serde_json::Value>, step: Option<UndoGroup>) {
        if edits.is_empty() {
            return;
        }
        let mut params = serde_json::json!({"edits": edits});
        match step {
            Some(step) => params[UNDO_GROUP] = serde_json::json!(step),
            None => params[BY_ITSELF] = true.into(),
        }
        let inv = Invocation::with_params("attr.set_many", params);
        if let Outcome::Failed(e) = self.document.run(&inv) {
            tracing::warn!("what follows an edit was not applied: {e}");
        }
        if let Some(menu) = &mut self.menu {
            menu.set_undo_state(self.document.undo_state());
        }
    }

    /// Asks the plug-in of `effect` on a thread of its own ([`Question`]); its
    /// answer comes back as an event.
    fn ask_aex(&mut self, effect: PrimPath, action: DialogAction, step: Option<UndoGroup>) {
        let time = self.time_of(&effect);
        let question = Question {
            request: dialog::Request {
                effect,
                time,
                action,
                step,
            },
            stage: self.document.stage().reading_copy(),
            base: self.project_folder(),
            owner: self.owner_window().unwrap_or_default(),
        };
        let questions = self.aex_questions.get_or_insert_with(|| {
            let (send, receive) = std::sync::mpsc::channel();
            let proxy = self.proxy.clone();
            let started = std::thread::Builder::new()
                .name("bae-aex-questions".into())
                .spawn(move || answer(&receive, &proxy));
            if let Err(e) = started {
                tracing::warn!("AE plug-ins do not hear of changes: {e}");
            }
            send
        });
        let _ = questions.send(question);
    }

    /// The window a plug-in's own one belongs to; only Windows has such a thing
    /// between programs. `None`: there is none yet.
    fn owner_window(&self) -> Option<usize> {
        let _view = self.view.as_ref()?;
        #[cfg(windows)]
        return dialogs::hwnd(&_view.window).map(|h| h.0 as usize);
        #[cfg(not(windows))]
        Some(0)
    }

    fn project_folder(&self) -> Option<std::path::PathBuf> {
        let folder = self.document.location()?.parent()?;
        Some(folder.to_owned())
    }

    /// What a plug-in answered to a change of the user's.
    pub(super) fn apply_aex_answer(
        &mut self,
        result: Result<dialog::Changes, String>,
        step: Option<UndoGroup>,
    ) {
        let mut control = None;
        let answer = match result {
            Ok(mut changes) => {
                control = changes.take_ui();
                changes.prepare(self.document.stage())
            }
            Err(e) => {
                tracing::warn!("an AE plug-in did not answer a change: {e}");
                None
            }
        };
        if let Some((effect, param, panel, answer)) = control {
            if answer.window
                && let Some(view) = &self.view
            {
                view.window.focus_window();
            }
            drawn::answered(effect, param, panel, Ok(answer));
        }
        let Some(answer) = answer else {
            self.request_redraw();
            return;
        };
        self.join_step(answer.edits, step);
        if !answer.message.is_empty() {
            self.workspace.alert(PendingAlert::new(Alert::ok(
                AlertKind::Info,
                answer.message.as_str(),
            )));
        }
        self.request_redraw();
    }

    pub(super) fn open_aex_dialog(&mut self, params: serde_json::Value) {
        // Effect Controls shows an effect whose plug-in was not asked yet.
        if let Ok(request) = serde_json::from_value::<dialog::Request>(params.clone())
            && request.action.is_quiet()
        {
            self.ask_aex(request.effect, request.action, request.step);
            return;
        }
        if self.aex_dialog {
            self.set_notice(tr("A plug-in dialog is already open.").to_owned());
            return;
        }
        let request = match serde_json::from_value(params) {
            Ok(request) => request,
            Err(e) => {
                self.set_notice(format!("{} {e}", tr("Plug-in dialog failed.")));
                return;
            }
        };
        let Some(view) = self.view.as_ref() else {
            return;
        };
        let gpu = view.gpu.clone();
        let Some(owner) = self.owner_window() else {
            self.set_notice(tr("Could not get the parent window for the plug-in.").to_owned());
            return;
        };
        let sources = self.app.get_registry::<dyn bae_render::SourceProvider>();
        let effects = self.app.get_registry::<dyn bae_render::Effect>();
        let media = self.app.resource::<Arc<bae_media::MediaLibrary>>().cloned();
        let base = self
            .document
            .location()
            .and_then(|p| p.parent())
            .map(std::path::Path::to_owned);
        let stage = self.document.stage();
        let snapshot = stage.snapshot_reader();
        let proxy = self.proxy.clone();
        let started = std::thread::Builder::new()
            .name("bae-aex-dialog".into())
            .spawn(move || {
                let result = snapshot().map_err(|e| e.to_string()).and_then(|stage| {
                    dialog::run(
                        &stage,
                        request,
                        owner,
                        allow_foreground,
                        move || {
                            let mut renderer = bae_render::Renderer::new(gpu);
                            renderer.yield_to_ui(true);
                            if let Some(registry) = effects {
                                renderer.sync_effects(&registry);
                            }
                            if let Some(sources) = sources {
                                for e in sources.snapshot().iter() {
                                    renderer.providers_mut().register(e.item().clone());
                                }
                            }
                            if let Some(media) = media {
                                renderer.set_media_library(media);
                            }
                            renderer
                        },
                        base,
                    )
                });
                let _ = proxy.send_event(UserEvent::AexDialog(Box::new(result)));
            });
        match started {
            Ok(_) => {
                self.aex_dialog = true;
                self.set_notice(tr("Opening plug-in dialog…").to_owned());
            }
            Err(e) => self.set_notice(format!("{} {e}", tr("Plug-in dialog failed."))),
        }
    }

    pub(super) fn finish_aex_dialog(
        &mut self,
        event_loop: &ActiveEventLoop,
        result: Result<dialog::Changes, String>,
    ) {
        self.aex_dialog = false;
        if let Some(view) = &self.view {
            view.window.focus_window();
            if view.status.notice == tr("Opening plug-in dialog…") {
                self.set_notice(String::new());
            }
        }
        match result {
            Ok(changes) => {
                let Some(changes) = changes.prepare(self.document.stage()) else {
                    self.set_notice(tr("The effect or its layer was deleted. Plug-in changes were not applied.").to_owned());
                    self.request_redraw();
                    return;
                };
                if changes.edits.is_empty() {
                    // A plug-in can return success both on Cancel and when its
                    // external editor never appeared. Do not claim either.
                    if changes.message.is_empty() {
                        self.set_notice(tr("The plug-in returned no changes.").to_owned());
                    }
                } else {
                    let before = self.document.stage().revision();
                    self.dispatch(
                        event_loop,
                        Invocation::with_params(
                            "attr.set_many",
                            serde_json::json!({"edits":changes.edits}),
                        ),
                    );
                    // Leave the command's lock or read-only error visible on failure.
                    if let Some(name) = changes.conflict
                        && self.document.stage().revision() != before
                    {
                        self.set_notice(tr("Someone else also changed “{parameter}”. The plug-in value was applied.").replace("{parameter}",&name));
                    }
                }
                if !changes.message.is_empty() {
                    self.workspace.alert(PendingAlert::new(Alert::ok(
                        AlertKind::Info,
                        changes.message.as_str(),
                    )));
                }
            }
            Err(e) => self.workspace.alert(PendingAlert::new(Alert::ok(
                AlertKind::Error,
                format!("{} {e}", tr("Plug-in dialog failed.")),
            ))),
        }
        self.request_redraw();
    }
}

/// Asks the plug-ins, one question after the other.
fn answer(questions: &std::sync::mpsc::Receiver<Question>, proxy: &Proxy) {
    let mut waiting = std::collections::VecDeque::new();
    while let Some(question) = waiting.pop_front().or_else(|| questions.recv().ok()) {
        waiting.extend(questions.try_iter());
        // A later one about the same effect says which controls to show too.
        let later = |q: &Question| {
            q.request.effect == question.request.effect
                && !matches!(q.request.action, DialogAction::Event(_))
        };
        if question.request.action == DialogAction::Update && waiting.iter().any(later) {
            continue;
        }
        let step = question.request.step;
        let control = match question.request.action {
            DialogAction::Event(event) => {
                Some((question.request.effect.clone(), event.param, event.panel))
            }
            _ => None,
        };
        let result = dialog::run(
            &question.stage,
            question.request,
            question.owner,
            allow_foreground,
            || unreachable!("no pixels are read for a quiet question"),
            question.base,
        );
        if let (Err(e), Some((effect, param, panel))) = (&result, control) {
            drawn::answered(effect, param, panel, Err(e.clone()));
        }
        let event = UserEvent::AexAnswer(Box::new(result), step);
        if proxy.send_event(event).is_err() {
            break;
        }
    }
}

fn allow_foreground(_pid: u32) {
    #[cfg(windows)]
    // SAFETY: only the helper created for this user action may take foreground.
    unsafe {
        let _ = windows::Win32::UI::WindowsAndMessaging::AllowSetForegroundWindow(_pid);
    }
}
