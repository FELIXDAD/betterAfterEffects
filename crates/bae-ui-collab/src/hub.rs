//! File ▸ Collaborate ▸ Share Project to Hub… and Join Hub Project…: the
//! hub's address, the project's ID on it and a token. The token is typed
//! each time and goes to the shell through [`HubLogin`], never in an
//! invocation's parameters (they are logged and replayed).

use std::sync::Mutex;

use bae_ui::Accessible as _;
use bae_ui::dialog::{self, Outcome};
use bae_ui::theme::color;
use bae_ui::{PanelContext, tr};
use egui::Ui;

use crate::versions::ids;

/// The token typed in the hub dialog, until the shell takes it, and the
/// address and project last used (an app resource).
#[derive(Default)]
pub struct HubLogin {
    token: Mutex<Option<String>>,
    last: Mutex<(String, String)>,
}

impl HubLogin {
    /// The token the dialog was answered with (once).
    pub fn take_token(&self) -> Option<String> {
        self.token.lock().unwrap().take()
    }
}

/// The hub dialog's fields.
#[derive(Clone, Debug)]
pub(crate) struct HubForm {
    join: bool,
    address: String,
    project: String,
    token: String,
    focused: bool,
}

impl HubForm {
    pub(crate) fn new(join: bool, login: Option<&HubLogin>) -> Self {
        let (address, project) =
            login.map_or_else(Default::default, |l| l.last.lock().unwrap().clone());
        HubForm {
            join,
            address,
            project,
            token: String::new(),
            focused: false,
        }
    }

    pub(crate) fn ui(
        &mut self,
        ctx: &egui::Context,
        id: egui::Id,
        cx: &PanelContext<'_>,
    ) -> Option<Option<(&'static str, serde_json::Value)>> {
        let title = if self.join {
            tr("Join Hub Project")
        } else {
            tr("Share Project to Hub")
        };
        let ready = !self.address.trim().is_empty() && !self.project.trim().is_empty();
        match dialog::window(ctx, id, title, |ui| self.form(ui, ready)) {
            Some(Outcome::Ok) if ready => {
                let (address, project) = (self.address.trim(), self.project.trim());
                if let Some(login) = cx.resources.get::<std::sync::Arc<HubLogin>>() {
                    *login.token.lock().unwrap() =
                        Some(self.token.trim().to_owned()).filter(|t| !t.is_empty());
                    *login.last.lock().unwrap() = (address.to_owned(), project.to_owned());
                }
                let what = if self.join {
                    ids::JOIN_HUB
                } else {
                    ids::SHARE_HUB
                };
                Some(Some((
                    what,
                    serde_json::json!({ "address": address, "project": project }),
                )))
            }
            Some(Outcome::Cancel) => Some(None),
            None if dialog::closed_by_title_bar(ctx, id) => Some(None),
            _ => None,
        }
    }

    /// Address, Project and Token, AE's label column at the left.
    fn form(&mut self, ui: &mut Ui, ready: bool) -> Outcome {
        ui.set_width(420.0);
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
                dialog::label_to(ui, 72.0, label);
                dialog::at_x(ui, 80.0);
                let r = ui
                    .add(
                        egui::TextEdit::singleline(value)
                            .desired_width(320.0)
                            .hint_text(hint)
                            .password(secret)
                            .text_color(color::TEXT_STRONG),
                    )
                    .labeled(egui::WidgetType::TextEdit, label);
                if focus && label == tr("Address:") {
                    r.request_focus();
                }
            });
            ui.add_space(8.0);
        }
        ui.label(
            egui::RichText::new(tr(
                "Connects over ws:// without encryption: use it on your own network or a VPN such as Tailscale.",
            ))
            .color(color::TEXT_DIM),
        );
        ui.add_space(10.0);
        dialog::buttons(ui, ready)
    }
}

/// Chinese strings.
pub(crate) const ZH: &[(&str, &str)] = &[
    ("Join Hub Project", "加入 Hub 上的项目"),
    ("Share Project to Hub", "共享项目到 Hub"),
    ("Join Hub Project...", "加入 Hub 上的项目..."),
    ("Share Project to Hub...", "共享项目到 Hub..."),
    ("Address:", "地址:"),
    ("Project:", "项目:"),
    ("Token:", "令牌:"),
    (
        "Connects over ws:// without encryption: use it on your own network or a VPN such as Tailscale.",
        "经 ws:// 连接，不加密：请在自己的网络或 Tailscale 等 VPN 里使用。",
    ),
];
