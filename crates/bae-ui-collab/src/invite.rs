//! Invitation review and pairing. A link never starts a job by itself.
use crate::{HubLogin, hub::Answer, ids, members, teams};
use bae_platform::{
    AppDirs,
    connections::{Peer, Place, Team},
    invitation::Invitation,
};
use bae_ui::{
    PanelContext,
    dialog::{self, Choice, Outcome},
    tr, widgets,
};
use egui::{Context, Id, Ui};
use std::sync::{Arc, mpsc};

// Leave enough room for both "Invitation Link" and "Connection".
const FIELD_X: f32 = 92.;
const INVALID: &str = "This invitation is invalid. Ask for a new one.";
const UNAVAILABLE: &str = "Cannot connect. Install Tailscale or specify a server.";
const KEYCHAIN: &str = "Cannot access the system credential store. The key was not saved.";

#[cfg(any(windows, target_os = "macos"))]
fn describe(error: bae_platform::invitation::tls::Error) -> &'static str {
    use bae_platform::invitation::tls::Error;
    match error {
        Error::Fingerprint => "Server key mismatch. Connection stopped.",
        Error::Locked => "Five failed attempts. Wait ten minutes.",
        Error::Expired => INVALID,
        Error::Forbidden => "Only the project owner can invite or remove members.",
        _ => UNAVAILABLE,
    }
}

#[cfg_attr(not(any(windows, target_os = "macos")), allow(dead_code))]
enum Work {
    Lookup(Peer, String, String),
    Members(Team, Option<uuid::Uuid>),
    Issue(Team, usize, bool, u16, u16),
    Redeem(Invitation, String),
    Server(Vec<String>, String, Option<String>, bool),
    Publish(String),
}

#[cfg_attr(not(any(windows, target_os = "macos")), allow(dead_code))]
enum Done {
    Members(Team, members::List),
    Removed(uuid::Uuid, bool),
    Open(Peer, String, Option<String>, bool),
    Created(String, String),
    Configure,
}

type Response = Result<Done, &'static str>;

#[cfg(any(windows, target_os = "macos"))]
fn owner(dirs: &AppDirs, team: &Team) -> Result<(Peer, String), &'static str> {
    let book = bae_platform::connections::Book::open(dirs).map_err(teams::message)?;
    let saved = book
        .entries()
        .iter()
        .find(|t| t.id == team.id && t.place == team.place && t.project == team.project)
        .ok_or(INVALID)?;
    let Place::Secure(peer) = &saved.place else {
        return Err(UNAVAILABLE);
    };
    let key = book
        .secret(team.id)
        .map_err(teams::message)?
        .ok_or(KEYCHAIN)?;
    Ok((peer.clone(), key))
}

#[cfg(any(windows, target_os = "macos"))]
fn publish(
    dirs: &AppDirs,
    name: String,
    project: String,
    mut peer: Peer,
    key: String,
    previous: Option<(Peer, String)>,
) -> Response {
    use bae_platform::connections::Book;
    use bae_platform::invitation::tls::race;
    let book = Book::open(dirs).map_err(teams::message)?;
    book.check_credentials().map_err(|_| KEYCHAIN)?;
    // Reject a wrong pin, an unreachable destination and a scoped or
    // read-only key before changing the current sharing session.
    let response = race(&peer.addresses, &peer.fingerprint)
        .map_err(describe)?
        .request(
            Some(&key),
            serde_json::json!({"op":"members","project":project}),
        )
        .map_err(describe)?;
    if !response["members"].is_array() {
        return Err(UNAVAILABLE);
    }
    if let Some((old, project_id)) = previous {
        if old.fingerprint == peer.fingerprint {
            return Err("Choose a different server.");
        }
        let source = book
            .entries()
            .iter()
            .find(|t| t.project == project_id && matches!(&t.place, Place::Secure(p) if p == &old))
            .ok_or(INVALID)?;
        let retire = old
            .retire
            .lock()
            .map_err(|_| UNAVAILABLE)?
            .clone()
            .ok_or(UNAVAILABLE)?;
        retire().map_err(teams::message)?;
        peer.moved_from = Some(source.id);
    }
    peer.managed = true;
    peer.share_name = Some(name);
    Ok(Done::Open(peer, project, Some(key), false))
}

#[cfg(any(windows, target_os = "macos"))]
fn run(work: Work, dirs: &AppDirs, previous: Option<(Peer, String)>) -> Response {
    use bae_platform::connections::Book;
    use bae_platform::invitation::tls::{race, server};
    use serde_json::json;
    let fetch_members = |team: Team, client: Option<&str>| {
        let (peer, key) = owner(dirs, &team)?;
        let response = race(&peer.addresses, &peer.fingerprint)
            .map_err(describe)?
            .request(Some(&key), json!({"op":"members","project":team.project}))
            .map_err(describe)?;
        members::List::from_response(&response, client)
            .map(|list| Done::Members(team, list))
            .ok_or("Could not read the member list. Try again.")
    };
    match work {
        Work::Publish(name) => {
            let book = Book::open(dirs).map_err(teams::message)?;
            let Some(team) = book.server() else {
                return Ok(Done::Configure);
            };
            let (peer, key) = owner(dirs, team)?;
            let project = teams::project_id(&name);
            publish(dirs, name, project, peer, key, previous)
        }
        Work::Server(addresses, project, token, join) => {
            let primary = addresses.first().ok_or(INVALID)?.clone();
            let channel = server(primary).map_err(describe)?;
            let mut peer = Peer::new(addresses, channel.fingerprint.clone());
            if !join {
                let key = token.ok_or("Enter an owner key to share this project.")?;
                return publish(dirs, project.clone(), project, peer, key, previous);
            }
            // Existing fixed-token servers may have no team endpoint.
            // They remain joinable but cannot become a publishing target.
            if let Some(key) = &token {
                peer.managed = channel
                    .request(Some(key), json!({"op":"members","project":project}))
                    .is_ok_and(|v| v["members"].is_array());
            }
            Ok(Done::Open(peer, project, token, true))
        }
        Work::Lookup(peer, project, client) => {
            let book = Book::open(dirs).map_err(teams::message)?;
            let place = Place::Secure(peer);
            let team = book
                .entries()
                .iter()
                .find(|t| t.project == project && t.place == place)
                .ok_or("The saved connection is no longer available.")?;
            fetch_members(team.clone(), Some(&client))
        }
        Work::Members(team, None) => fetch_members(team, None),
        Work::Members(team, Some(id)) => {
            let (peer, key) = owner(dirs, &team)?;
            let response = race(&peer.addresses, &peer.fingerprint)
                .map_err(describe)?
                .request(
                    Some(&key),
                    json!({"op":"remove","project":team.project,"id":id}),
                )
                .map_err(describe)?;
            if response["removed"] == true {
                Ok(Done::Removed(id, response["invites_revoked"] == true))
            } else {
                Err("Could not remove this device. Refresh the list and try again.")
            }
        }
        Work::Issue(team, route, write, hours, uses) => {
            let (peer, key) = owner(dirs, &team)?;
            let addresses = if route == 0 {
                peer.addresses.clone()
            } else {
                vec![peer.addresses.get(route - 1).ok_or(UNAVAILABLE)?.clone()]
            };
            let request = json!({
                "op": "invite",
                "version": bae_platform::VERSION,
                "access": if write { "write" } else { "read" },
                "project": team.project,
                "hours": hours,
                "uses": uses,
            });
            let response = race(&addresses, &peer.fingerprint)
                .map_err(describe)?
                .request(Some(&key), request)
                .map_err(describe)?;
            let code = response["code"]
                .as_str()
                .filter(|s| is_code(s))
                .ok_or(INVALID)?;
            let invite = Invitation {
                addresses,
                project: team.project,
                fingerprint: peer.fingerprint.clone(),
                ticket: response["ticket"].as_str().ok_or(INVALID)?.to_owned(),
            };
            let link = invite.web_link();
            Invitation::parse(&link).ok_or(INVALID)?;
            Ok(Done::Created(link, code.into()))
        }
        Work::Redeem(invitation, name) => {
            // Detect a locked credential store before spending a one-use ticket.
            let mut book = Book::open(dirs).map_err(teams::message)?;
            book.check_credentials().map_err(|_| KEYCHAIN)?;
            let Invitation {
                project,
                addresses,
                fingerprint,
                ticket,
            } = invitation;
            let response = race(&addresses, &fingerprint)
                .map_err(describe)?
                .request(
                    None,
                    json!({
                        "op":"redeem","project":project,"ticket":ticket,"name":name,
                    }),
                )
                .map_err(describe)?;
            let key = response["key"]
                .as_str()
                .filter(|s| s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit()))
                .ok_or(INVALID)?;
            let mut peer = Peer::new(addresses, fingerprint);
            peer.version = response["version"]
                .as_str()
                .filter(|s| bae_platform::connections::valid_version(s))
                .map(str::to_owned);
            // Save now: cancelling a subsequent save prompt cannot lose the
            // sole copy of a redeemed credential.
            book.remember(&project, Place::Secure(peer.clone()), &project, Some(key))
                .map_err(|error| match error {
                    bae_platform::connections::Error::Keychain => KEYCHAIN,
                    _ => teams::message(error),
                })?;
            Ok(Done::Open(peer, project, Some(key.to_owned()), true))
        }
    }
}

#[cfg(not(any(windows, target_os = "macos")))]
fn run(_: Work, _: &AppDirs, _: Option<(Peer, String)>) -> Response {
    Err(UNAVAILABLE)
}

fn is_code(s: &str) -> bool {
    s.len() == 6 && s.bytes().all(|b| b.is_ascii_digit())
}

#[derive(Default)]
pub(crate) struct Form {
    input: String,
    focused: bool,
    choices: Vec<Team>,
    selected: usize,
    confirmed: Option<Invitation>,
    issue: Option<Team>,
    members: Option<members::List>,
    direct: bool,
    settings: Options,
    switching: bool,
    routes: Vec<(usize, String)>,
    probing: Option<mpsc::Receiver<Vec<(usize, String)>>>,
    generated: Option<(String, String)>,
    pending: Option<Work>,
    task: Option<mpsc::Receiver<Response>>,
    error: Option<&'static str>,
}

#[derive(Default, PartialEq, Copy, Clone)]
pub(crate) struct Options {
    route: usize,
    read_only: bool,
    duration: usize,
    uses: usize,
}

impl Form {
    pub(crate) fn review(invite: Option<Invitation>) -> Self {
        let invite = invite.filter(|i| Invitation::parse(&i.web_link()).is_some());
        Self {
            error: invite.is_none().then_some(INVALID),
            confirmed: invite,
            ..Self::default()
        }
    }

    pub(crate) fn manage(peer: Peer, project: String, client: &str) -> Self {
        Self {
            direct: true,
            pending: Some(Work::Lookup(peer, project, client.to_owned())),
            ..Self::default()
        }
    }

    pub(crate) fn issue(team: Team) -> Self {
        Self {
            issue: Some(team),
            ..Self::default()
        }
    }

    pub(crate) fn after_share(team: Team, moved: Option<Options>) -> Self {
        let mut form = Self::issue(team.clone());
        if let Some(mut settings) = moved {
            settings.route = 0;
            form.settings = settings;
            form.pending = Some(settings.request(team, &[]));
        }
        form
    }

    pub(crate) fn publish(name: String) -> Self {
        Self {
            pending: Some(Work::Publish(name)),
            ..Self::default()
        }
    }

    pub(crate) fn server(
        address: Vec<String>,
        project: String,
        token: Option<String>,
        join: bool,
    ) -> Self {
        Self {
            pending: Some(Work::Server(address, project, token, join)),
            ..Self::default()
        }
    }

    pub(crate) fn paste(teams: &[Team]) -> Self {
        if cfg!(target_os = "linux") {
            return Self::default();
        }
        let text = bae_platform::clipboard::text().unwrap_or_default();
        if let Some(invite) = Invitation::parse(text.trim()) {
            return Self::review(Some(invite));
        }
        let code = text.trim().replace(' ', "");
        let choices = teams
            .iter()
            .filter(|t| matches!(t.place, Place::Secure(_)))
            .cloned()
            .collect();
        Self {
            input: if is_code(&code) { code } else { String::new() },
            choices,
            ..Self::default()
        }
    }

    fn probe(&mut self, ctx: &Context) {
        let Some(Team {
            place: Place::Secure(peer),
            ..
        }) = &self.issue
        else {
            return;
        };
        if let Some(rx) = &self.probing {
            if let Ok(rows) = rx.try_recv() {
                self.routes = rows;
            }
            return;
        }
        let peer = peer.clone();
        let wake = ctx.clone();
        let (tx, rx) = mpsc::channel();
        self.probing = Some(rx);
        let _ = std::thread::Builder::new()
            .name("bae-invite-routes".into())
            .spawn(move || {
                let (_, vpn) = bae_platform::invitation::routes::interfaces(
                    &bae_platform::system::addresses(),
                );
                let mut rows = Vec::new();
                for (i, address) in peer.addresses.iter().enumerate() {
                    let name = teams::route(address);
                    if name == "Tailscale" && vpn.is_empty() {
                        continue;
                    }
                    #[cfg(any(windows, target_os = "macos"))]
                    let latency = bae_platform::invitation::tls::race(
                        std::slice::from_ref(address),
                        &peer.fingerprint,
                    )
                    .ok()
                    .map(|v| v.latency.as_millis().max(1));
                    #[cfg(not(any(windows, target_os = "macos")))]
                    let latency = None::<u128>;
                    let status = latency.map_or_else(
                        || tr("Offline").to_owned(),
                        |ms| tr("{n} ms").replace("{n}", &ms.to_string()),
                    );
                    rows.push((i + 1, format!("{}   {status}", tr(name))));
                    if tx.send(rows.clone()).is_err() {
                        break;
                    }
                    wake.request_repaint();
                }
            });
    }

    fn entered(&self) -> Option<Invitation> {
        if let Some(invite) = Invitation::parse(self.input.trim()) {
            return Some(invite);
        }
        let code = self.input.trim().replace(' ', "");
        if !is_code(&code) {
            return None;
        }
        let team = self.choices.get(self.selected)?;
        let Place::Secure(peer) = &team.place else {
            return None;
        };
        Some(Invitation {
            project: team.project.clone(),
            addresses: peer.addresses.clone(),
            fingerprint: peer.fingerprint.clone(),
            ticket: code,
        })
    }

    fn start(&mut self, ctx: &Context, cx: &PanelContext<'_>, work: Work) {
        let Some(login) = cx.resources.get::<Arc<HubLogin>>() else {
            return;
        };
        let Some(dirs) = cx.resources.get::<AppDirs>().cloned() else {
            self.error = Some(UNAVAILABLE);
            return;
        };
        let publish = matches!(&work, Work::Publish(_) | Work::Server(_, _, _, false));
        let previous = if publish {
            login
                .active
                .lock()
                .unwrap()
                .as_ref()
                .and_then(|(place, project)| {
                    let Place::Secure(peer) = place else {
                        return None;
                    };
                    peer.hosted.then(|| (peer.clone(), project.clone()))
                })
        } else {
            None
        };
        self.switching = previous.is_some();
        if self.switching && self.issue.is_some() {
            *login.options.lock().unwrap() = self.settings;
        }
        self.error = None;
        let (send, recv) = mpsc::channel();
        let wake = ctx.clone();
        if let Err(e) = login.submit(Box::new(move || {
            let _ = send.send(run(work, &dirs, previous));
            wake.request_repaint();
        })) {
            self.error = Some(teams::message(e));
        } else {
            self.task = Some(recv);
        }
    }

    fn failed(&mut self, error: &'static str) {
        self.error = Some(error);
        if error == KEYCHAIN && self.confirmed.take().is_some() {
            // Do not automatically retry, reuse a ticket or read the clipboard.
            self.input.clear();
            self.focused = false;
            self.error = Some("Cannot access the credential store. Paste an invitation to retry.");
        }
    }

    pub(crate) fn ui(&mut self, ctx: &Context, id: Id, cx: &PanelContext<'_>) -> Answer {
        // Linux has no secure invitation transport. Offer the existing
        // folder picker before starting a job, probing routes or redeeming.
        if cfg!(target_os = "linux") {
            use dialog::{Alert, AlertButton, AlertKind};
            let alert = Alert::new(
                AlertKind::Info,
                tr("Link sharing is not available on Linux yet. Use a shared folder."),
                vec![
                    AlertButton::new(tr("Cancel")).cancel().default(),
                    AlertButton::new(tr("Open Shared Folder...")),
                ],
            );
            let open = dialog::alert(ctx, id, &alert)? == 1;
            return Some(open.then_some((ids::JOIN_FOLDER, serde_json::Value::Null)));
        }
        if let Some(work) = self.pending.take() {
            self.start(ctx, cx, work);
        }
        if let Some(result) = self.task.as_ref().and_then(|r| r.try_recv().ok()) {
            self.task = None;
            match result {
                Err(error) => self.failed(error),
                Ok(Done::Configure) => {
                    return Some(Some((ids::SHARE_HUB_DIALOG, true.into())));
                }
                Ok(Done::Members(team, list)) => {
                    self.issue = Some(team);
                    self.members = Some(list);
                }
                Ok(Done::Removed(id, revoked)) => {
                    self.generated = None;
                    self.error = (!revoked).then_some(members::OLD_HUB);
                    if let Some(list) = &mut self.members {
                        list.removed(id);
                    }
                }
                Ok(Done::Created(link, code)) => self.generated = Some((link, code)),
                Ok(Done::Open(peer, project, token, join)) => {
                    let login = cx.resources.get::<Arc<HubLogin>>()?;
                    let action = if join { ids::JOIN_HUB } else { ids::SHARE_HUB };
                    return Some(Some((
                        action,
                        login.prepare((Place::Secure(peer), project, token)),
                    )));
                }
            }
        }
        if !self.direct {
            self.probe(ctx);
        }
        let busy = self.task.is_some();
        let title = if self.switching && busy {
            tr("Switch to Server")
        } else if self.direct || self.members.is_some() {
            tr("Manage Members")
        } else if self.issue.is_some() {
            tr("Invite a Colleague")
        } else {
            tr("Join Project")
        };
        let mut close = false;
        let mut work = None;
        let shown = dialog::window(ctx, id, title, |ui| {
            ui.set_width(484.);
            ui.spacing_mut().item_spacing = egui::vec2(8., 4.);
            if let (Some(list), Some(team)) = (&mut self.members, &self.issue) {
                ui.strong(&team.project);
                ui.separator();
                match ui.add_enabled_ui(!busy, |ui| list.ui(ui)).inner {
                    Some(members::Action::Back) => {
                        close = self.direct;
                        self.members = None;
                        self.error = None;
                    }
                    Some(members::Action::Refresh) => {
                        work = Some(Work::Members(team.clone(), None))
                    }
                    Some(members::Action::Remove(id)) => {
                        work = Some(Work::Members(team.clone(), Some(id)))
                    }
                    None => {}
                }
            } else if self.direct {
                close = dialog::button(ui, tr("Cancel"), 0.).clicked();
            } else if let Some(team) = &self.issue {
                if matches!(&team.place, Place::Secure(p) if p.hosted) {
                    ui.horizontal(|ui| {
                        ui.small(tr("Others cannot connect after you quit BAE."));
                        if ui.add_enabled(!busy, egui::Link::new(tr("Switch to Server")))
                            .on_hover_text(tr("The old invitation and device keys will stop working. Send the new link to your team."))
                            .clicked()
                        {
                            work = Some(Work::Publish(team.name.clone()));
                        }
                    });
                }
                let before = self.settings;
                ui.add_enabled_ui(!busy, |ui| self.settings.controls(ui, team, &self.routes));
                if before != self.settings {
                    self.generated = None;
                    self.error = None;
                }
                ui.separator();
                if let Some((link, code)) = &self.generated {
                    dialog::line(ui, 24., |ui| {
                        ui.label(tr("Invitation Link"));
                        dialog::at_x(ui, FIELD_X);
                        ui.label("https://rimlight.studio/join#…");
                        dialog::at_x(ui, 389.);
                        if dialog::button(ui, tr("Copy Link"), 95.).clicked() {
                            ctx.copy_text(link.clone());
                        }
                    });
                    dialog::line(ui, 24., |ui| {
                        ui.label(tr("Pairing Code"));
                        dialog::at_x(ui, FIELD_X);
                        ui.strong(format!("{} {}", &code[..3], &code[3..]));
                        dialog::at_x(ui, 389.);
                        if dialog::button(ui, tr("Copy Code"), 95.).clicked() {
                            ctx.copy_text(code.clone());
                        }
                    });
                    dialog::line(ui, 24., |ui| {
                        if ui
                            .add_enabled_ui(!busy, |ui| {
                                dialog::button(ui, tr("Manage Members"), 0.)
                            })
                            .inner
                            .clicked()
                        {
                            work = Some(Work::Members(team.clone(), None));
                        }
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            close = dialog::pill(ui, tr("Done"), true, true).clicked();
                        });
                    });
                } else if !busy {
                    dialog::line(ui, dialog::CONTROL_H, |ui| {
                        if dialog::button(ui, tr("Manage Members"), 0.).clicked() {
                            work = Some(Work::Members(team.clone(), None));
                        }
                        match dialog::button_row(ui, true, tr("Create Invitation"), tr("Cancel")) {
                            Outcome::Ok => {
                                work = Some(self.settings.request(team.clone(), &self.routes))
                            }
                            Outcome::Cancel => close = true,
                            Outcome::None => {}
                        }
                    });
                }
            } else if let Some(invite) = &self.confirmed {
                ui.strong(&invite.project);
                for addr in &invite.addresses {
                    ui.label(addr);
                }
                let fingerprint = &invite.fingerprint;
                ui.label(format!(
                    "{}  {}…{}",
                    tr("Server Key"),
                    &fingerprint[..12],
                    &fingerprint[52..]
                ))
                .on_hover_text(fingerprint);
                ui.label(tr(
                    "Only join if you know the sender and these destinations.",
                ));
                if !busy {
                    // A queued key press cannot authorize a connection.
                    match dialog::confirm_by_click(ui, tr("Join"), tr("Cancel")) {
                        Outcome::Ok => {
                            let name = cx
                                .author
                                .as_str()
                                .trim_start_matches("user:")
                                .chars()
                                .take(24)
                                .collect::<String>();
                            work = Some(Work::Redeem(
                                invite.clone(),
                                if name.trim().is_empty() {
                                    "BAE".into()
                                } else {
                                    name
                                },
                            ));
                        }
                        Outcome::Cancel => close = true,
                        Outcome::None => {}
                    }
                }
            } else if !busy {
                let response = ui.add(
                    egui::TextEdit::singleline(&mut self.input)
                        .id(id.with("invitation-entry"))
                        .desired_width(f32::INFINITY)
                        .char_limit(1024)
                        .hint_text(tr("Invitation link or six-digit code"))
                        .password(true),
                );
                if !self.focused {
                    response.request_focus();
                    self.focused = true;
                }
                if response.changed() {
                    self.error = None;
                }
                if is_code(&self.input.trim().replace(' ', "")) {
                    if self.choices.is_empty() {
                        ui.label(tr("Ask for a link the first time you join a team."));
                    } else {
                        let names: Vec<_> = self
                            .choices
                            .iter()
                            .map(|t| Choice::Item(t.name.as_str()))
                            .collect();
                        dialog::dropdown(ui, "team", &mut self.selected, &names, 250.);
                    }
                }
                let invite = self.entered();
                match dialog::buttons_labeled(
                    ui,
                    invite.is_some(),
                    tr("View Invitation"),
                    tr("Cancel"),
                ) {
                    Outcome::Ok => {
                        self.confirmed = invite;
                        self.input.clear();
                    }
                    Outcome::Cancel => close = true,
                    Outcome::None => {}
                }
            }
            if busy {
                let label = tr("Connecting…");
                #[cfg(target_os = "macos")]
                let label = teams::keychain_status(ctx).unwrap_or(label);
                ui.label(label);
            }
            if let Some(error) = self.error {
                ui.colored_label(ui.visuals().warn_fg_color, tr(error));
            }
        });
        if self.switching && busy {
            return None;
        }
        if close
            || shown.is_none() && dialog::closed_by_title_bar(ctx, id)
            || ctx.input(|i| i.key_pressed(egui::Key::Escape))
        {
            return Some(None);
        }
        if let Some(work) = work {
            self.start(ctx, cx, work)
        }
        None
    }
}

impl Options {
    fn request(self, team: Team, routes: &[(usize, String)]) -> Work {
        Work::Issue(
            team,
            self.route
                .checked_sub(1)
                .and_then(|i| routes.get(i))
                .map_or(0, |r| r.0),
            !self.read_only,
            [24, 1, 8, 72, 168][self.duration],
            [1, 2, 5, 10][self.uses],
        )
    }

    fn controls(&mut self, ui: &mut Ui, team: &Team, routes: &[(usize, String)]) {
        let mut choices = vec![Choice::Item(tr("Automatic"))];
        choices.extend(routes.iter().map(|(_, label)| Choice::Item(label.as_str())));
        ui.add(
            egui::Label::new(
                egui::RichText::new(format!("{} · {}", team.name, team.project)).strong(),
            )
            .truncate(),
        );
        dialog::line(ui, 24., |ui| {
            ui.label(tr("Connection"));
            dialog::at_x(ui, FIELD_X);
            dialog::dropdown(ui, "route", &mut self.route, &choices, 177.);
        });
        dialog::line(ui, 24., |ui| {
            ui.label(tr("Access"));
            dialog::at_x(ui, FIELD_X);
            widgets::radio_value(ui, &mut self.read_only, true, tr("View Only"));
            ui.add_space(16.);
            widgets::radio_value(ui, &mut self.read_only, false, tr("Can Edit"));
        });
        for (label, id, selected, options) in [
            (
                "Expires In",
                "hours",
                &mut self.duration,
                &["24 hours", "1 hour", "8 hours", "3 days", "7 days"][..],
            ),
            (
                "Uses",
                "uses",
                &mut self.uses,
                &["Once", "Twice", "5 times", "10 times"][..],
            ),
        ] {
            let choices = options
                .iter()
                .map(|s| Choice::Item(tr(s)))
                .collect::<Vec<_>>();
            dialog::line(ui, 24., |ui| {
                ui.label(tr(label));
                dialog::at_x(ui, FIELD_X);
                dialog::dropdown(ui, id, selected, &choices, 177.);
            });
        }
    }
}

pub(crate) const ZH: &[(&str, &str)] = &[
    (
        "Others cannot connect after you quit BAE.",
        "关掉 BAE 以后别人就连不上了",
    ),
    ("Switch to Server", "改用服务器分享"),
    (
        "The old invitation and device keys will stop working. Send the new link to your team.",
        "旧链接和设备钥匙会失效，请把新链接发给同事。",
    ),
    ("Choose a different server.", "请选择另一台服务器。"),
    (
        "Enter an owner key to share this project.",
        "共享工程需要管理员钥匙。",
    ),
    #[cfg(target_os = "linux")]
    (
        "Link sharing is not available on Linux yet. Use a shared folder.",
        "Linux 版暂时不能用链接共享，请用共享文件夹。",
    ),
    #[cfg(target_os = "linux")]
    ("Open Shared Folder...", "打开共享文件夹…"),
    ("Invite", "邀请同事"),
    ("Invite a Colleague", "邀请同事"),
    ("Join Project", "加入工程"),
    ("Paste Invitation...", "粘贴邀请…"),
    ("Invitation Link", "邀请链接"),
    ("Copy Link", "复制链接"),
    ("Pairing Code", "配对码"),
    ("Copy Code", "复制配对码"),
    ("Create Invitation", "生成邀请"),
    ("Done", "完成"),
    ("Server Key", "公钥指纹"),
    (
        "Only join if you know the sender and these destinations.",
        "请核对邀请人和连接地址再加入。",
    ),
    ("Join", "加入"),
    ("Invitation link or six-digit code", "邀请链接或六位配对码"),
    (
        "Ask for a link the first time you join a team.",
        "首次加入团队请使用邀请链接。",
    ),
    ("View Invitation", "查看邀请"),
    ("Connecting…", "正在连接…"),
    ("Automatic", "自动"),
    ("Access", "权限"),
    ("View Only", "仅查看"),
    ("Can Edit", "可编辑"),
    ("Expires In", "有效期"),
    ("Uses", "可用次数"),
    ("24 hours", "24 小时"),
    ("1 hour", "1 小时"),
    ("8 hours", "8 小时"),
    ("3 days", "3 天"),
    ("7 days", "7 天"),
    ("Once", "1 次"),
    ("Twice", "2 次"),
    ("5 times", "5 次"),
    ("10 times", "10 次"),
    (INVALID, "邀请已失效，请重新邀请。"),
    (UNAVAILABLE, "连不上。请安装 Tailscale 或填写服务器地址。"),
    (KEYCHAIN, "系统钥匙串不可用，未保存密钥。"),
    (
        "Cannot access the credential store. Paste an invitation to retry.",
        "无法访问系统钥匙串，请重新粘贴邀请链接。",
    ),
    (
        "Server key mismatch. Connection stopped.",
        "指纹不符，已停止连接。",
    ),
    (
        "Five failed attempts. Wait ten minutes.",
        "配对码输错 5 次，请等 10 分钟。",
    ),
    (
        "Only the project owner can invite or remove members.",
        "只有工程所有者能邀请或移除成员。",
    ),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn denied_credential_access_returns_to_a_fresh_paste_field() {
        let link = format!(
            "bae://join#v=1&project=film&fp={}&ticket={}&via=studio.test:443",
            "a".repeat(64),
            "b".repeat(64)
        );
        let mut form = Form::review(Invitation::parse(&link));
        assert!(form.confirmed.is_some());
        form.focused = true;
        form.failed(UNAVAILABLE);
        assert!(form.confirmed.is_some());
        form.failed(KEYCHAIN);
        assert!(!form.focused && form.confirmed.is_none());
        assert!(form.input.is_empty() && form.task.is_none() && form.pending.is_none());
        assert!(form.error.is_some());
        form.input = link;
        assert!(form.entered().is_some());
        assert!(form.confirmed.is_none() && form.pending.is_none());
    }
}
