//! Connection details stay out of logged, replayable invocations.
use crate::versions::ids;
use bae_platform::{
    AppDirs,
    connections::{Book, Error, Place, hub_address},
};
use bae_ui::Accessible as _;
use bae_ui::dialog::{self, Outcome};
use bae_ui::theme::color;
use bae_ui::{PanelContext, tr};
use egui::Ui;
use std::sync::{Arc, Mutex, OnceLock, mpsc};
use uuid::Uuid;

pub(crate) type Answer = Option<Option<(&'static str, serde_json::Value)>>;
type Job = Box<dyn FnOnce() + Send>;
type Details = (Place, String, Option<String>);

#[derive(Default)]
pub struct HubLogin {
    pending: Mutex<Option<(String, Details)>>,
    dialog: Arc<Mutex<Option<Box<crate::invite::Form>>>>,
    pub(crate) options: Arc<Mutex<crate::invite::Options>>,
    queue: OnceLock<Option<mpsc::Sender<Job>>>,
    notice: Arc<Mutex<Option<Error>>>,
    pub(crate) active: Mutex<Option<(Place, String)>>,
}

impl HubLogin {
    /// Only an authenticated team owner has a member list. The request
    /// stays out of command history and never contains a credential.
    pub fn manage_member(resources: &bae_app::Resources, client: &str) {
        let Some(login) = resources.get::<Arc<Self>>() else {
            return;
        };
        let active = login.active.lock().unwrap();
        if let Some((Place::Secure(peer), project)) = &*active
            && (peer.hosted || peer.managed)
            && !bae_ui::ProjectReadOnly::of(resources)
        {
            login.queue_dialog(crate::invite::Form::manage(
                peer.clone(),
                project.clone(),
                client,
            ));
        }
    }

    pub(crate) fn queue_dialog(&self, form: crate::invite::Form) {
        self.dialog
            .lock()
            .unwrap()
            .get_or_insert_with(|| Box::new(form));
    }
    pub(crate) fn next_dialog(&self) -> Option<Box<crate::invite::Form>> {
        self.dialog.lock().unwrap().take()
    }

    pub fn is_hub_request(&self, request: &serde_json::Value) -> bool {
        self.pending
            .lock()
            .unwrap()
            .as_ref()
            .is_some_and(|(id, (place, _, _))| {
                !matches!(place, Place::Folder(_)) && Some(id.as_str()) == request.as_str()
            })
    }

    pub fn take(&self, request: &serde_json::Value) -> Option<Details> {
        let id = request.as_str()?;
        let mut pending = self.pending.lock().unwrap();
        if pending.as_ref()?.0 != id {
            return None;
        }
        pending.take().map(|(_, details)| details)
    }

    pub(crate) fn prepare(&self, details: Details) -> serde_json::Value {
        let id = Uuid::new_v4().simple().to_string();
        *self.pending.lock().unwrap() = Some((id.clone(), details));
        id.into()
    }

    /// Keep a single writer. Opening the keychain may prompt, and even a
    /// settings folder can be a network volume.
    pub(crate) fn submit(&self, job: Job) -> Result<(), Error> {
        let queue = self.queue.get_or_init(|| {
            let (send, recv) = mpsc::channel::<Job>();
            std::thread::Builder::new()
                .name("bae-teams".into())
                .spawn(move || {
                    for job in recv {
                        job()
                    }
                })
                .ok()
                .map(|_| send)
        });
        queue
            .as_ref()
            .ok_or(Error::Settings)?
            .send(job)
            .map_err(|_| Error::Settings)
    }

    /// Run from the setup worker. Use the same writer as opening, renaming
    /// and deleting teams, then release it before looking through media.
    pub fn setup_team(
        &self,
        dirs: AppDirs,
        place: Place,
        project: String,
        root: Option<std::path::PathBuf>,
    ) -> Option<bae_platform::connections::Team> {
        let (tx, rx) = mpsc::channel();
        self.submit(Box::new(move || {
            let Ok(mut book) = Book::open(&dirs) else {
                return;
            };
            let Some(mut team) = book
                .entries()
                .iter()
                .find(|t| t.project == project && t.place == place)
                .cloned()
            else {
                return;
            };
            if let Some(folder) = root {
                if book.media_root(team.id, folder.clone()).is_err() {
                    return;
                }
                team.media_root = Some(folder);
            }
            let _ = tx.send(team);
        }))
        .ok()?;
        rx.recv().ok()
    }

    pub fn remember(
        &self,
        dirs: AppDirs,
        place: Place,
        project: String,
        secret: Option<String>,
        wake: Arc<dyn Fn() + Send + Sync>,
    ) {
        *self.active.lock().unwrap() = Some((place.clone(), project.clone()));
        let notice = self.notice.clone();
        let dialog = self.dialog.clone();
        let options = self.options.clone();
        let queued = self.submit(Box::new(move || {
            let invite = matches!(&place, Place::Secure(p) if p.share_name.is_some());
            let moved = match &place {
                Place::Secure(p) => p.moved_from,
                _ => None,
            };
            let name = match &place {
                Place::Secure(p) => p.share_name.clone().unwrap_or_else(|| project.clone()),
                Place::Hub(_) => project.clone(),
                Place::Folder(path) => path
                    .file_name()
                    .and_then(|s| s.to_str())
                    .unwrap_or(&project)
                    .to_owned(),
            };
            let save = Book::open(&dirs).and_then(|mut book| {
                let id = book.remember(&name, place, &project, secret.as_deref())?;
                if let Some(old) = moved
                    && old != id
                {
                    book.remove(old)?;
                }
                if invite && let Some(team) = book.entries().iter().find(|t| t.id == id) {
                    dialog.lock().unwrap().get_or_insert_with(|| {
                        Box::new(crate::invite::Form::after_share(
                            team.clone(),
                            moved.map(|_| std::mem::take(&mut *options.lock().unwrap())),
                        ))
                    });
                    wake();
                }
                Ok(())
            });
            if let Err(error) = save {
                *notice.lock().unwrap() = Some(error);
                wake();
            }
        }));
        if let Err(error) = queued {
            *self.notice.lock().unwrap() = Some(error);
        }
    }

    pub fn disconnected(&self) {
        *self.active.lock().unwrap() = None;
    }

    pub(crate) fn take_notice(&self) -> Option<Error> {
        self.notice.lock().unwrap().take()
    }
}

#[derive(Default)]
pub(crate) struct HubForm {
    join: bool,
    publish: bool,
    server_only: bool,
    address: String,
    project: String,
    token: String,
    focused: bool,
    folder: bool,
}

impl HubForm {
    pub(crate) fn configure_server() -> Self {
        Self {
            address: "wss://".into(),
            server_only: true,
            ..Self::default()
        }
    }

    pub(crate) fn new(join: bool) -> Self {
        Self {
            join,
            ..Self::default()
        }
    }
    pub(crate) fn ui(
        &mut self,
        ctx: &egui::Context,
        id: egui::Id,
        cx: &PanelContext<'_>,
    ) -> Answer {
        let title = if self.server_only {
            tr("Share on My Server")
        } else if self.join {
            tr("Connect Manually")
        } else {
            tr("Share Project to Hub")
        };
        let shown = dialog::window(ctx, id, title, |ui| self.form(ui));
        if self.folder {
            return Some(Some((ids::JOIN_FOLDER, serde_json::Value::Null)));
        }
        match shown {
            Some(Outcome::Ok) => {
                let login = cx.resources.get::<Arc<HubLogin>>()?;
                let project = self.project.trim().to_owned();
                let (address, tls) = self.endpoint();
                let place = Place::Hub(address.clone());
                place.validate(&project).ok()?;
                let token = Some(self.token.trim().to_owned()).filter(|s| !s.is_empty());
                if tls {
                    login.queue_dialog(crate::invite::Form::server(
                        bae_platform::invitation::server_addresses(self.address.trim())?,
                        project,
                        token,
                        self.join && !self.publish,
                    ));
                    return Some(None);
                }
                if self.server_only {
                    return None;
                }
                let what = if self.join {
                    ids::JOIN_HUB
                } else {
                    ids::SHARE_HUB
                };
                Some(Some((what, login.prepare((place, project, token)))))
            }
            Some(Outcome::Cancel) => Some(None),
            None if dialog::closed_by_title_bar(ctx, id) => Some(None),
            _ => None,
        }
    }

    fn endpoint(&self) -> (String, bool) {
        if self.address.trim().starts_with("wss://") {
            let first = bae_platform::invitation::server_addresses(self.address.trim())
                .and_then(|v| v.into_iter().next())
                .unwrap_or_default();
            (first, true)
        } else {
            (hub_address(&self.address), false)
        }
    }

    fn form(&mut self, ui: &mut Ui) -> Outcome {
        ui.set_width(420.);
        ui.spacing_mut().item_spacing = egui::Vec2::ZERO;
        let focus = !self.focused;
        self.focused = true;
        for (label, value, hint, secret) in [
            (
                tr("Address:"),
                &mut self.address,
                "192.168.1.20:7341",
                false,
            ),
            (tr("Project:"), &mut self.project, "film", false),
            (tr("Token:"), &mut self.token, "", true),
        ] {
            dialog::line(ui, dialog::CONTROL_H, |ui| {
                ui.label(label);
                dialog::at_x(ui, 80.);
                let r = ui
                    .add(
                        egui::TextEdit::singleline(value)
                            .desired_width(f32::INFINITY)
                            .hint_text(hint)
                            .password(secret)
                            .char_limit(2560)
                            .text_color(color::TEXT_STRONG),
                    )
                    .labeled(egui::WidgetType::TextEdit, label);
                if label == tr("Project:") {
                    dialog::select_on_entry(&r, value);
                } else if label == tr("Address:") {
                    if focus {
                        r.request_focus();
                    }
                    r.on_hover_text(tr(
                        "Use wss:// followed by the trusted name and up to two comma-separated addresses for this server.",
                    ));
                }
            });
            ui.add_space(4.);
        }
        let (address, tls) = self.endpoint();
        if self.join && tls {
            dialog::line(ui, dialog::CONTROL_H, |ui| {
                dialog::at_x(ui, 80.);
                bae_ui::widgets::checkbox(ui, &mut self.publish, tr("Share This Project"));
            });
        } else {
            self.publish = false;
        }
        let ready = (!self.server_only || tls && !self.token.trim().is_empty())
            && Place::Hub(address.clone())
                .validate(self.project.trim())
                .is_ok();
        if !self.address.trim().is_empty() && !self.project.trim().is_empty() && !ready {
            ui.colored_label(
                ui.visuals().warn_fg_color,
                tr("Check the address and project ID."),
            );
        } else if !tls
            && !self.address.trim().is_empty()
            && crate::teams::route(&address) == "My Server"
        {
            ui.colored_label(
                ui.visuals().warn_fg_color,
                tr("This legacy connection is not encrypted. Use a private network."),
            );
        }
        ui.add_space(10.);
        let mut result = Outcome::None;
        dialog::line(ui, dialog::CONTROL_H, |ui| {
            if self.join && dialog::button(ui, tr("Shared Folder..."), 0.).clicked() {
                self.folder = true;
            }
            result = dialog::button_row(ui, ready, tr("Connect"), tr("Cancel"));
        });
        result
    }
}

pub(crate) const ZH: &[(&str, &str)] = &[
    ("Share on My Server", "改用服务器分享"),
    ("Connect Manually", "手动连接"),
    ("Connect Manually...", "手动连接…"),
    ("Shared Folder...", "共享文件夹…"),
    ("Share Project to Hub", "共享项目到 Hub"),
    ("Share Project to Hub...", "共享项目到 Hub..."),
    ("Address:", "地址:"),
    ("Project:", "项目:"),
    ("Token:", "令牌:"),
    ("Connect", "连接"),
    (
        "Use wss:// followed by the trusted name and up to two comma-separated addresses for this server.",
        "填写 wss:// 和受信任的域名。同一服务器还可以再填两个地址，用逗号分隔。",
    ),
    (
        "Check the address and project ID.",
        "请检查地址和工程编号。",
    ),
    (
        "This legacy connection is not encrypted. Use a private network.",
        "旧版连接未加密，请在专用网络内使用。",
    ),
];
