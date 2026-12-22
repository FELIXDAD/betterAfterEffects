//! Dispatch only the result back onto the event loop, even for a modal plug-in.

use super::*;
use bae_aex::effect::dialog;

impl Shell {
    pub(super) fn open_aex_dialog(&mut self, params: serde_json::Value) {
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
        #[cfg(windows)]
        let Some(owner) = dialogs::hwnd(&view.window).map(|h| h.0 as usize) else {
            self.set_notice(tr("Could not get the parent window for the plug-in.").to_owned());
            return;
        };
        #[cfg(not(windows))]
        let owner = 0;
        let gpu = view.gpu.clone();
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
                let _ = proxy.send_event(UserEvent::AexDialog(result));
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

fn allow_foreground(_pid: u32) {
    #[cfg(windows)]
    // SAFETY: only the helper created for this user action may take foreground.
    unsafe {
        let _ = windows::Win32::UI::WindowsAndMessaging::AllowSetForegroundWindow(_pid);
    }
}
