//! Sharing a project through a folder (workstream 09's `bae_sync::Connection`
//! on the project's `.bae` folder, usually on a NAS share): File ▸
//! Collaborate ▸ Share Project to Folder… / Join Shared Project… / Stop
//! Sharing, the connection's state in the toolbar, and its texts in the UI
//! language (the engine's own error texts only under Details).
//!
//! Everyone who opens the same `.bae` folder edits the same project: each
//! BAE appends its edits to its own log in the folder and reads the others'
//! (spec §4), so edits show up on the other machines within about a second.
//! A project that was shared once opens shared again.

use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use bae_model::{AuthorId, PrimPath};
use bae_sync::{
    Access, ClientId, ConnectionState, ConnectionStatus, Failure, PeerPresence, Playhead,
    PresenceState, PropertyRef,
};
use bae_ui::presence::Collaborator;
use bae_ui::{Invocation, ToolbarBadge};
use egui::{Color32, Ui};

use crate::i18n::tr;

/// Invocations the shell runs.
pub mod ids {
    /// File ▸ Collaborate ▸ Share Project to Folder…: the project's `.bae`
    /// folder is shared (an untitled project is saved as one first).
    pub const SHARE: &str = "collab.share";
    /// File ▸ Collaborate ▸ Join Shared Project…: open a shared `.bae` folder.
    pub const JOIN: &str = "collab.join";
    /// File ▸ Collaborate ▸ Stop Sharing.
    pub const STOP: &str = "collab.stop";
    /// The status popup's Retry.
    pub const RETRY: &str = "collab.retry";
    /// File ▸ Collaborate ▸ Work Offline (a toggle): the link closes until
    /// it is chosen again; then what merged meanwhile is summarized.
    pub const OFFLINE: &str = "collab.offline";
}

pub fn is_command(id: &str) -> bool {
    use bae_ui_collab::ids::{JOIN_HUB, SHARE_HUB};
    matches!(
        id,
        ids::SHARE | ids::JOIN | ids::STOP | ids::RETRY | ids::OFFLINE | SHARE_HUB | JOIN_HUB
    )
}

/// A folder that has been shared: the logs of the people editing it
/// (`Document::share` makes the folder for them).
pub fn was_shared(project: &Path) -> bool {
    project.join("updates").is_dir()
}

/// This installation's ID in shared folders, kept in the state folder so
/// every launch writes the same log (`BAE_HOME` gives a second BAE on the
/// same machine its own).
pub fn client_id(state: Option<&Path>) -> ClientId {
    let file = state.map(|dir| dir.join("collab-client-id"));
    if let Some(id) = file
        .as_ref()
        .and_then(|f| std::fs::read_to_string(f).ok())
        .and_then(|s| ClientId::new(s.trim()).ok())
    {
        return id;
    }
    let id = ClientId::random();
    if let Some(file) = &file
        && let Err(error) = std::fs::write(file, id.as_str())
    {
        tracing::warn!("{}: {error}", file.display());
    }
    id
}

/// Invocations of the version history run on the document
/// ([`run_version`]).
pub fn is_version_command(id: &str) -> bool {
    use bae_ui_collab::ids;
    matches!(
        id,
        ids::CREATE
            | ids::RENAME
            | ids::DELETE
            | ids::VIEW
            | ids::RETURN
            | ids::RESTORE
            | ids::CREATE_BRANCH
            | ids::SWITCH
            | ids::RENAME_BRANCH
            | ids::DELETE_BRANCH
            | ids::MERGE
    )
}

/// What [`run_version`] leaves to do.
#[derive(Debug, PartialEq, Eq)]
pub enum VersionDone {
    Nothing,
    /// The project changed (a restore).
    Changed,
    /// A new named version of a project on disk, not shared: save the
    /// project with it (a shared folder has it already).
    Save,
}

/// Window ▸ Version History and File ▸ Save Version… on the document.
pub fn run_version(
    doc: &mut crate::document::Document,
    inv: &Invocation,
) -> anyhow::Result<VersionDone> {
    use bae_ui_collab::ids;
    let text = |key: &str| inv.params.get(key).and_then(|v| v.as_str()).unwrap_or("");
    let id = bae_sync::CheckpointId(text("id").to_owned());
    Ok(match inv.id.as_str() {
        ids::CREATE => {
            doc.create_version(text("name"), text("note"))?;
            if doc.sharing().is_none() && doc.location().is_some() {
                VersionDone::Save
            } else {
                VersionDone::Nothing
            }
        }
        ids::RENAME => {
            doc.rename_version(&id, text("name"), text("note"))?;
            VersionDone::Nothing
        }
        ids::DELETE => {
            doc.delete_version(&id)?;
            VersionDone::Nothing
        }
        ids::VIEW => {
            let name = doc
                .versions()
                .lock()
                .history
                .checkpoint(&id)
                .map(|c| bae_ui_collab::shown_name(&c))
                .unwrap_or_default();
            doc.view_version(&id, &name)?;
            VersionDone::Nothing
        }
        ids::RETURN => {
            doc.return_to_current();
            VersionDone::Nothing
        }
        ids::RESTORE if doc.restore_version(&id)? => VersionDone::Changed,
        ids::CREATE_BRANCH => {
            let from = inv
                .params
                .get("from")
                .and_then(|v| v.as_str())
                .map(|id| bae_sync::CheckpointId(id.to_owned()));
            doc.create_branch(text("name"), text("note"), from.as_ref())?;
            VersionDone::Changed
        }
        ids::SWITCH => {
            doc.switch_line(&line_of(text("line"))?)?;
            VersionDone::Changed
        }
        ids::RENAME_BRANCH => {
            doc.rename_branch(
                &bae_sync::BranchId::parse(text("id"))?,
                text("name"),
                text("note"),
            )?;
            VersionDone::Nothing
        }
        ids::DELETE_BRANCH => {
            doc.delete_branch(&bae_sync::BranchId::parse(text("id"))?)?;
            VersionDone::Changed
        }
        ids::MERGE => {
            let preview = doc.versions().lock().merge.take();
            let Some(bae_ui_collab::MergePreview {
                target,
                source_name,
                result: Some(Ok(prepared)),
                ..
            }) = preview
            else {
                return Ok(VersionDone::Nothing);
            };
            doc.merge(prepared, &target, &source_name)?;
            VersionDone::Changed
        }
        _ => VersionDone::Nothing,
    })
}

/// A line by its ID in invocations (`""`: the main line).
pub fn line_of(id: &str) -> anyhow::Result<bae_sync::Line> {
    Ok(if id.is_empty() {
        bae_sync::Line::Main
    } else {
        bae_sync::Line::Branch(bae_sync::BranchId::parse(id)?)
    })
}

/// Works out the merge the merge dialog asks for on a worker: `wake` once
/// done. `None` when nothing is asked or it is already being worked out.
pub fn start_merge_preview(
    doc: &crate::document::Document,
    running: Option<&MergeJob>,
    wake: impl Fn() + Send + 'static,
) -> Option<MergeJob> {
    let (source, target, choices, name) = {
        let v = doc.versions().lock();
        let m = v.merge.as_ref().filter(|m| m.result.is_none())?;
        if running.is_some_and(|j| m.is(&j.source, &j.target, &j.choices)) {
            return None;
        }
        (
            m.source.clone(),
            m.target.clone(),
            m.choices.clone(),
            m.source_name.clone(),
        )
    };
    let (send, receive) = std::sync::mpsc::channel();
    let readers = doc.line_readers([&source, &target]);
    let author = doc.author().clone();
    let (s, t) = (source.clone(), choices.clone());
    std::thread::spawn(move || {
        let result =
            readers
                .map_err(|e| format!("{e:#}"))
                .and_then(|[read_source, read_target]| {
                    let (theirs, ours) = (
                        read_source().map_err(|e| e.to_string())?,
                        read_target().map_err(|e| e.to_string())?,
                    );
                    let label = format!("{}“{name}”", crate::document::MERGE_LABEL);
                    bae_sync::prepare_merge(&theirs, &s, &ours, t, &author, &label)
                        .map_err(|e| e.to_string())
                });
        let _ = send.send(result);
        wake();
    });
    Some(MergeJob {
        source,
        target,
        choices,
        receive,
    })
}

/// A merge preview being worked out ([`start_merge_preview`]).
pub struct MergeJob {
    source: bae_sync::Line,
    target: bae_sync::Line,
    choices: bae_sync::MergeChoices,
    receive: std::sync::mpsc::Receiver<Result<bae_sync::PreparedMerge, String>>,
}

impl MergeJob {
    /// Hands the result to the dialog once there is one (unless it asks for
    /// another merge by now); whether the job is over.
    pub fn deliver(&self, doc: &crate::document::Document) -> bool {
        let Ok(result) = self.receive.try_recv() else {
            return false;
        };
        let mut v = doc.versions().lock();
        if let Some(m) = &mut v.merge
            && m.is(&self.source, &self.target, &self.choices)
        {
            m.result = Some(result);
        }
        true
    }
}

/// A failed version change, for the notice.
pub fn version_error(error: &anyhow::Error) -> String {
    if error.is::<ReadOnlyShare>() {
        return tr(READ_ONLY_SHARE).to_owned();
    }
    tr("The version could not be changed: {reason}").replace("{reason}", &format!("{error:#}"))
}

/// Why an edit, version or branch change was refused: the project is shared
/// read-only with this user (spec 7.5). Shown in English to agents.
#[derive(Debug)]
pub struct ReadOnlyShare;

impl std::fmt::Display for ReadOnlyShare {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(READ_ONLY_SHARE)
    }
}

impl std::error::Error for ReadOnlyShare {}

/// The notice when something would change a project shared read-only with
/// this user.
pub const READ_ONLY_SHARE: &str =
    "This shared project is read-only for you. Ask for write access to edit it.";

/// The notice when a read-only shared project became editable (the folder
/// can be written now).
pub const WRITABLE_SHARE: &str = "You can edit this shared project now.";

/// This installation's color for the others: one of the label colors,
/// picked by its client ID, so it stays the same.
pub fn color_of(client: &ClientId) -> Color32 {
    // FNV-1a: stable across runs and platforms.
    let hash = client
        .as_str()
        .bytes()
        .fold(0xcbf2_9ce4_8422_2325_u64, |h, b| {
            (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
        });
    bae_ui::theme::label_color(1 + (hash % 16) as usize)
}

/// What this user shows the others: who, in which color, what they selected
/// and have open, their comp and time, the property they edit (`edited`,
/// else the one selected in the Timeline) and the panel in front.
pub fn local_presence(
    author: &AuthorId,
    name: &str,
    color: Color32,
    session: Option<&bae_ui_motion::SharedSession>,
    edited: Option<(PrimPath, String)>,
    panel: Option<String>,
    workspace: &str,
) -> PresenceState {
    let mut state = PresenceState {
        user: Some(author.clone()),
        name: name.to_owned(),
        color: [color.r(), color.g(), color.b()],
        panel,
        workspace: Some(workspace.to_owned()),
        property: edited.map(|(path, attr)| PropertyRef { path, attr }),
        ..Default::default()
    };
    if let Some(session) = session {
        let s = session.lock();
        state.selection = s.selected_layers.clone();
        state.open = s.open_comps.clone();
        state.playhead = s.active_comp.clone().map(|comp| Playhead {
            time: s.time(&comp),
            comp,
        });
        // The advisory lock: the comp being worked on.
        state.editing = s.active_comp.clone().into_iter().collect();
        if state.property.is_none() {
            state.property = s.selected_props.first().map(|(path, attr)| PropertyRef {
                path: path.clone(),
                attr: attr.clone(),
            });
        }
    }
    state
}

/// Whether two of this user's states differ only in the playhead's time
/// (sent at most a few times a second during playback).
pub fn only_time_differs(a: &PresenceState, b: &PresenceState) -> bool {
    let comp = |s: &PresenceState| s.playhead.as_ref().map(|p| p.comp.clone());
    let mut a = a.clone();
    a.playhead = b.playhead.clone();
    a == *b && comp(&a) == comp(b)
}

/// A playhead that only moved is sent at most this often.
pub const PRESENCE_TIME_STEP: Duration = Duration::from_millis(250);

/// What this user's presence the link was last given, so it is given again
/// only when it changed (a playhead that only moved at most every
/// [`PRESENCE_TIME_STEP`]).
#[derive(Default)]
pub struct PresenceSent {
    sent: Option<(PresenceState, Instant)>,
    /// A playhead change held back until then.
    due: Option<Instant>,
}

impl PresenceSent {
    /// Not shared: the next link is told from scratch.
    pub fn forget(&mut self) {
        *self = Self::default();
    }

    /// When a held-back playhead change is to go out.
    pub fn due(&self) -> Option<Instant> {
        self.due
    }

    /// What to give the link now, if anything. `on_link`: what the link
    /// holds of this user ([`bae_sync::Connection::local_presence`]; `None`
    /// working offline). Compared with what the link holds, not only with
    /// what was sent last, a new link (shared again, Work Online) is told
    /// at once: it starts with the bare state of
    /// [`bae_sync::Connection::start`].
    pub fn next(
        &mut self,
        presence: PresenceState,
        on_link: Option<&PresenceState>,
        now: Instant,
    ) -> Option<PresenceState> {
        let Some(on_link) = on_link else {
            self.forget();
            return None;
        };
        if *on_link == presence {
            // Nothing new (also a playhead back where it was sent: nothing
            // is due any more).
            self.due = None;
            return None;
        }
        if let Some((sent, at)) = &self.sent
            && sent == on_link
            && only_time_differs(on_link, &presence)
            && now < *at + PRESENCE_TIME_STEP
        {
            self.due = Some(*at + PRESENCE_TIME_STEP);
            return None;
        }
        self.sent = Some((presence.clone(), now));
        self.due = None;
        Some(presence)
    }
}

/// A link that closed in the background failed: the last edits may not have
/// arrived (spec 7.7). `{file}`: the project's name.
pub const CLOSE_FAILED: &str = "Some edits to “{file}” may not have reached the shared project.";

/// After Stop Sharing, when something did not get to the folder or hub.
pub const UNSYNCED_AFTER_STOP: &str = "Some edits may not have reached the shared project. They are kept here as unsaved changes: save the project, or choose Save As to keep a copy elsewhere.";

/// A save moved the shared project out of its folder (Save As, Increment
/// and Save). `{file}`: the saved project, `{folder}`: the shared folder.
pub const LEFT_FOLDER: &str = "“{file}” is not shared. Collaborators keep working in “{folder}”. To keep a version inside the shared project, use File ▸ Save Version... instead.";

/// [`LEFT_FOLDER`], when some edits did not reach the folder.
pub const LEFT_FOLDER_UNSENT: &str = "“{file}” is not shared. Some of your edits may not have reached “{folder}”: they are saved in “{file}”.";

/// After [`LEFT_FOLDER_UNSENT`], when versions the folder did not get were
/// saved into a `.baez` or an AE project.
pub const LEFT_FOLDER_VERSIONS: &str = "Versions that did not reach “{folder}” are not kept: only a project folder (.bae) keeps versions.";

/// What to tell after a save left the shared folder (`file`: the project's
/// name now).
pub fn left_folder_text(file: &str, left: &crate::document::LeftFolder) -> String {
    let mut text = tr(if left.unsent {
        LEFT_FOLDER_UNSENT
    } else {
        LEFT_FOLDER
    })
    .to_owned();
    if left.versions_dropped {
        text.push(' ');
        text.push_str(tr(LEFT_FOLDER_VERSIONS));
    }
    text.replace("{file}", file)
        .replace("{folder}", &left.folder.display().to_string())
}

/// Someone else on the project as the panels show them.
pub fn collaborator(
    peer: PeerPresence,
    here: &bae_sync::Line,
    history: &bae_sync::History,
) -> Collaborator {
    let s = peer.state;
    let theirs = s
        .line
        .clone()
        .map_or(bae_sync::Line::Main, bae_sync::Line::Branch);
    let name = if s.name.is_empty() {
        s.user.as_ref().map_or_else(String::new, |u| {
            u.as_str().trim_start_matches("user:").to_owned()
        })
    } else {
        s.name
    };
    let mut c = Collaborator {
        id: peer.client.as_str().to_owned(),
        name,
        color: Color32::from_rgb(s.color[0], s.color[1], s.color[2]),
        selection: s.selection,
        open: s.open,
        playhead: s.playhead.map(|p| (p.comp, p.time)),
        property: s.property.map(|p| (p.path, p.attr)),
        panel: s.panel,
        elsewhere: None,
    };
    if theirs != *here {
        // Their prims and times are another line's.
        c = Collaborator {
            elsewhere: Some(bae_ui_collab::line_name(history, &theirs)),
            ..Collaborator {
                id: c.id,
                name: c.name,
                color: c.color,
                ..Default::default()
            }
        };
    }
    c
}

/// The others, for the panels' marks and Window ▸ Collaborators (none when
/// the project is not shared: that also ends following someone).
pub fn publish_collaborators(resources: &bae_app::Resources, doc: &crate::document::Document) {
    let Some(collaborators) = resources.get::<bae_ui::presence::Collaborators>() else {
        return;
    };
    let peers = doc
        .sharing()
        .and_then(|s| s.connection())
        .map(bae_sync::Connection::presence)
        .unwrap_or_default();
    let versions = doc.versions().lock();
    collaborators.set(
        peers
            .into_iter()
            .map(|p| collaborator(p, &versions.line, &versions.history))
            .collect(),
    );
}

/// What the toolbar shows of the shared project.
pub fn publish_sync(resources: &bae_app::Resources, doc: &crate::document::Document) {
    let Some(shared) = resources.get::<SharedSync>() else {
        return;
    };
    shared.set(doc.sharing().map(|s| {
        let notes = s.connection().map(|c| c.link_notes().clone());
        SyncView {
            place: s.place.clone(),
            pending_download: s.pending_download,
            too_large: s.upload_too_large
                || notes.as_ref().is_some_and(|n| {
                    n.not_written
                        .iter()
                        .any(|(_, why)| matches!(why, bae_sync::NotWritten::TooLarge { .. }))
                }),
            status: s.connection().map(bae_sync::Connection::status),
            last_error: notes.as_ref().and_then(|n| n.last_error.clone()),
            // Only logs of a newer format: the popup's text asks for a
            // newer BAE (a log being rewritten or too large is listed
            // for other reasons).
            not_written: notes.map_or(0, |n| {
                n.not_written
                    .iter()
                    .filter(|(_, why)| matches!(why, bae_sync::NotWritten::NewerFormat { .. }))
                    .count()
            }),
        }
    }));
}

/// [`publish_collaborators`] and [`publish_sync`]: whenever the open
/// project or its sharing changed.
pub fn publish_sharing(resources: &bae_app::Resources, doc: &crate::document::Document) {
    publish_collaborators(resources, doc);
    publish_sync(resources, doc);
}

/// The shared project as the toolbar shows it.
#[derive(Clone, Debug)]
pub struct SyncView {
    pub place: crate::document::SharedPlace,
    /// `None`: working offline.
    pub status: Option<ConnectionStatus>,
    /// The link's last skipped problem (the engine's text).
    pub last_error: Option<String>,
    /// Sublayers whose edits the folder does not take (a newer BAE wrote it).
    pub not_written: usize,
    pub pending_download: bool,
    pub too_large: bool,
}

/// The shared project, if any (an app resource the shell updates).
#[derive(Clone, Default)]
pub struct SharedSync(Arc<Mutex<Option<SyncView>>>);

impl SharedSync {
    pub fn set(&self, view: Option<SyncView>) {
        *self.0.lock().unwrap() = view;
    }

    pub fn get(&self) -> Option<SyncView> {
        self.0.lock().unwrap().clone()
    }

    pub fn is_sharing(&self) -> bool {
        self.0.lock().unwrap().is_some()
    }

    /// Shared, and working offline.
    pub fn is_offline(&self) -> bool {
        self.0
            .lock()
            .unwrap()
            .as_ref()
            .is_some_and(|v| v.status.is_none())
    }
}

const GREEN: Color32 = Color32::from_rgb(0x3c, 0xb4, 0x4b);
const AMBER: Color32 = Color32::from_rgb(0xe8, 0xa5, 0x2a);
const RED: Color32 = Color32::from_rgb(0xe3, 0x4b, 0x4b);

/// One line for the toolbar and its dot's color.
pub fn status_line(status: &ConnectionStatus, hub: bool) -> (String, Color32) {
    let (unresponsive, offline) = if hub {
        (
            tr("The hub is not responding"),
            tr("The hub cannot be reached, retrying in {n} s"),
        )
    } else {
        (
            tr("Shared folder not responding"),
            tr("Shared folder not responding, retrying in {n} s"),
        )
    };
    match &status.state {
        ConnectionState::Connecting => (tr("Connecting…").to_owned(), AMBER),
        ConnectionState::Unresponsive { .. } => (unresponsive.to_owned(), AMBER),
        ConnectionState::Online { .. } if status.access == Access::Read => {
            (tr("Shared (read-only)").to_owned(), AMBER)
        }
        ConnectionState::Online { .. } if status.unsynced => (tr("Syncing…").to_owned(), AMBER),
        ConnectionState::Online { .. } if status.peers > 0 => (
            tr("Shared · {n} online").replace("{n}", &status.peers.to_string()),
            GREEN,
        ),
        ConnectionState::Online { .. } => (tr("Shared").to_owned(), GREEN),
        ConnectionState::Offline { retry_in, .. } => (
            offline.replace("{n}", &retry_in.as_secs().max(1).to_string()),
            RED,
        ),
        ConnectionState::Failed { failure, .. } => (failure_text(*failure, hub).to_owned(), RED),
    }
}

/// Why the connection stopped trying, for the user.
pub fn failure_text(failure: Failure, hub: bool) -> &'static str {
    match failure {
        Failure::ClientIdInUse => {
            tr("Another BAE on this computer is already connected to this project.")
        }
        Failure::BadToken => tr("The hub did not accept the token."),
        Failure::NoAccess => tr("This token cannot open this project."),
        Failure::NoSuchProject => tr("The hub has no such project."),
        Failure::Refused(_) => tr("The hub refused the connection."),
        Failure::BadTarget if hub => tr("The hub address cannot be used."),
        Failure::BadTarget => tr("The shared folder cannot be used."),
    }
}

/// The engine's own text of what went wrong, for Details.
fn details(view: &SyncView) -> Option<String> {
    match &view.status.as_ref()?.state {
        ConnectionState::Offline { error, .. } => Some(error.clone()),
        ConnectionState::Failed { reason, .. } => Some(reason.clone()),
        _ => view.last_error.clone(),
    }
}

/// The connection's state in the toolbar, left of the workspaces; a click
/// shows the folder, Details, Retry and Stop Sharing.
pub struct Badge;

impl ToolbarBadge for Badge {
    fn ui(&self, ui: &mut Ui, resources: &bae_app::Resources) -> Option<Invocation> {
        let view = resources.get::<SharedSync>()?.get()?;
        let (text, dot) = match &view.status {
            Some(status)
                if matches!(status.state, ConnectionState::Online { .. }) && view.too_large =>
            {
                (tr("Some edits are too large to sync").to_owned(), AMBER)
            }
            Some(status)
                if matches!(status.state, ConnectionState::Online { .. })
                    && view.pending_download =>
            {
                (tr("Waiting for changes from the hub…").to_owned(), AMBER)
            }
            Some(status) => status_line(
                status,
                matches!(view.place, crate::document::SharedPlace::Hub { .. }),
            ),
            None => (tr("Working Offline").to_owned(), AMBER),
        };
        let galley = ui.painter().layout_no_wrap(
            text.clone(),
            bae_ui::theme::body(),
            bae_ui::theme::color::TEXT,
        );
        let size = egui::vec2(galley.size().x + 26.0, 22.0);
        let (rect, resp) = ui.allocate_exact_size(size, egui::Sense::click());
        let p = ui.painter();
        if resp.hovered() {
            p.rect_filled(rect, 4.0, bae_ui::theme::color::HOVER);
        }
        p.circle_filled(egui::pos2(rect.left() + 9.0, rect.center().y), 4.0, dot);
        p.galley(
            egui::pos2(rect.left() + 19.0, rect.center().y - galley.size().y / 2.0),
            galley,
            bae_ui::theme::color::TEXT,
        );
        let resp = bae_ui::Accessible::labeled(resp, egui::WidgetType::Button, &text);
        let mut out = None;
        egui::Popup::menu(&resp).show(|ui| {
            ui.set_min_width(300.0);
            match &view.place {
                crate::document::SharedPlace::Folder(folder) => {
                    ui.label(egui::RichText::new(tr("Shared Folder")).strong());
                    ui.label(folder.display().to_string());
                }
                crate::document::SharedPlace::Hub { address, project } => {
                    ui.label(egui::RichText::new(tr("Hub")).strong());
                    ui.label(format!("{address} · {project}"));
                }
            }
            ui.add_space(4.0);
            ui.label(&text);
            if view.too_large {
                ui.label(tr("Some edits are only on this computer. Save a local copy before closing."));
            }
            if view.not_written > 0 {
                ui.label(tr(
                    "Edits to some layers are not written to the shared folder: open it with a newer BAE.",
                ));
            }
            if let Some(details) = details(&view) {
                egui::CollapsingHeader::new(tr("Details"))
                    .id_salt("collab-details")
                    .show(ui, |ui| {
                        ui.label(egui::RichText::new(details).small());
                    });
            }
            ui.separator();
            let retry = view.status.as_ref().is_some_and(|s| {
                matches!(
                    s.state,
                    ConnectionState::Offline { .. } | ConnectionState::Failed { .. }
                )
            });
            if retry && ui.button(tr("Retry")).clicked() {
                out = Some(Invocation::new(ids::RETRY));
                ui.close();
            }
            let offline = if view.status.is_some() {
                tr("Work Offline")
            } else {
                tr("Work Online")
            };
            if ui.button(offline).clicked() {
                out = Some(Invocation::new(ids::OFFLINE));
                ui.close();
            }
            if ui.button(tr("Stop Sharing")).clicked() {
                out = Some(Invocation::new(ids::STOP));
                ui.close();
            }
        });
        out
    }
}

/// Chinese strings.
pub const ZH: &[(&str, &str)] = &[
    ("Collaborate", "协作"),
    // Window ▸ Collaborators (the panel is the motion workspace's).
    ("Collaborators", "协作者"),
    ("Share Project to Folder...", "共享项目到文件夹..."),
    ("Join Shared Project...", "加入共享项目..."),
    ("Stop Sharing", "停止共享"),
    ("Connecting…", "正在连接…"),
    ("Shared folder not responding", "共享文件夹无响应"),
    ("The hub is not responding", "Hub 无响应"),
    (
        "The hub cannot be reached, retrying in {n} s",
        "无法连接 Hub，{n} 秒后重试",
    ),
    ("The hub address cannot be used.", "无法使用这个 Hub 地址。"),
    ("Hub", "Hub"),
    ("Shared (read-only)", "已共享（只读）"),
    ("Syncing…", "正在同步…"),
    ("Some edits are too large to sync", "部分修改过大，无法同步"),
    (
        "Waiting for changes from the hub…",
        "正在等待 Hub 发送修改…",
    ),
    (
        "Some edits are only on this computer. Save a local copy before closing.",
        "部分修改仅保存在本机。关闭前请另存一份本地副本。",
    ),
    ("Shared · {n} online", "已共享 · {n} 人在线"),
    ("Shared", "已共享"),
    (
        "Shared folder not responding, retrying in {n} s",
        "共享文件夹无响应，{n} 秒后重试",
    ),
    (
        "Another BAE on this computer is already connected to this project.",
        "这台电脑上的另一个 BAE 已经连接了此项目。",
    ),
    ("The hub did not accept the token.", "服务器不接受此令牌。"),
    (
        "This token cannot open this project.",
        "此令牌无法打开此项目。",
    ),
    ("The hub has no such project.", "服务器上没有此项目。"),
    ("The hub refused the connection.", "服务器拒绝了连接。"),
    (
        "The shared folder cannot be used.",
        "无法使用此共享文件夹。",
    ),
    ("Shared Folder", "共享文件夹"),
    (
        "Edits to some layers are not written to the shared folder: open it with a newer BAE.",
        "部分图层的修改没有写入共享文件夹：请用新版本的 BAE 打开。",
    ),
    ("Details", "详细信息"),
    // The version history (Document, shell).
    ("{name} (Read Only)", "{name}（只读）"),
    (
        "This version is read-only. Return to the current version to edit.",
        "此版本是只读的。返回当前版本后才能编辑。",
    ),
    (
        "The version could not be changed: {reason}",
        "无法更改版本：{reason}",
    ),
    ("Restore “{name}”", "恢复“{name}”"),
    ("Restore Automatic Snapshot", "恢复自动快照"),
    ("Merge “{name}”", "合并“{name}”"),
    ("Before merging “{name}”", "合并“{name}”之前"),
    ("Branch “{name}”", "分支“{name}”"),
    // File ▸ Branches (the menu items are the shell's).
    ("Branches", "分支"),
    ("New Branch...", "新建分支..."),
    ("Merge...", "合并..."),
    ("Rename Branch...", "重命名分支..."),
    ("Delete Branch...", "删除分支..."),
    ("Switch To", "切换到"),
    ("Main Line", "主线"),
    ("Share Project to Hub...", "共享工程到 Hub..."),
    ("Join Hub Project...", "加入 Hub 上的工程..."),
    (
        "The branch you were working on was deleted. You are on the main line now.",
        "你正在使用的分支已被删除，现在回到主线。",
    ),
    ("Restore Version", "恢复版本"),
    (" ({n} more)", "（另有 {n} 项）"),
    ("Retry", "重试"),
    ("Work Offline", "离线工作"),
    ("Work Online", "联机工作"),
    ("Working Offline", "正在离线工作"),
    (
        "Only a project folder (.bae) can be shared. Save the project as a .bae folder first.",
        "只有项目文件夹 (.bae) 可以共享。请先将项目存储为 .bae 文件夹。",
    ),
    (CLOSE_FAILED, "“{file}”的部分修改可能没有同步到共享项目。"),
    (
        UNSYNCED_AFTER_STOP,
        "部分修改可能没有同步到共享项目，已作为未保存的修改保留在本机。请保存项目，或用“另存为”在别处保存一份。",
    ),
    (
        LEFT_FOLDER,
        "“{file}”未共享。协作者仍在“{folder}”中工作。要在共享项目里保留一个版本，请改用 文件 ▸ 保存版本...。",
    ),
    (
        LEFT_FOLDER_UNSENT,
        "“{file}”未共享。你的部分修改可能没有写入“{folder}”，它们已保存在“{file}”中。",
    ),
    (
        READ_ONLY_SHARE,
        "此共享项目对你是只读的。需要获得写入权限才能编辑。",
    ),
    (WRITABLE_SHARE, "现在可以编辑此共享项目了。"),
    (
        LEFT_FOLDER_VERSIONS,
        "没有写入“{folder}”的版本不会保留：只有项目文件夹 (.bae) 会保留版本。",
    ),
];

#[cfg(test)]
mod tests {
    use super::*;

    fn ms(n: u64) -> Duration {
        Duration::from_millis(n)
    }

    /// Alice's state with the playhead at `time` in /Comp1.
    fn at(time: i64) -> PresenceState {
        PresenceState {
            name: "Alice".into(),
            playhead: Some(Playhead {
                comp: "/Comp1".parse().unwrap(),
                time: bae_model::Time(time),
            }),
            ..Default::default()
        }
    }

    /// #737 G: a playhead back where it was given before the held-back
    /// step went out leaves nothing due (the event loop does not spin on
    /// it); a playhead that only moved is still held back, anything else
    /// goes at once.
    #[test]
    fn a_playhead_back_where_it_was_given_leaves_nothing_due() {
        let mut sent = PresenceSent::default();
        let t = Instant::now();
        assert_eq!(
            sent.next(at(0), Some(&PresenceState::default()), t),
            Some(at(0))
        );
        assert_eq!(sent.next(at(5), Some(&at(0)), t + ms(10)), None);
        assert_eq!(sent.due(), Some(t + PRESENCE_TIME_STEP));
        assert_eq!(sent.next(at(0), Some(&at(0)), t + ms(20)), None);
        assert_eq!(sent.due(), None);
        assert_eq!(sent.next(at(5), Some(&at(0)), t + ms(30)), None);
        assert_eq!(
            sent.next(at(5), Some(&at(0)), t + PRESENCE_TIME_STEP),
            Some(at(5))
        );
        assert_eq!(sent.due(), None);
        let renamed = PresenceState {
            name: "Al".into(),
            ..at(5)
        };
        assert_eq!(
            sent.next(
                renamed.clone(),
                Some(&at(5)),
                t + PRESENCE_TIME_STEP + ms(1)
            ),
            Some(renamed)
        );
    }

    /// #737 J: what the link holds decides: a new link (it holds the bare
    /// state) is told at once, also right after the same state was given to
    /// the old one; working offline nothing is given and nothing is due.
    #[test]
    fn a_new_link_is_given_the_state_again() {
        let mut sent = PresenceSent::default();
        let t = Instant::now();
        let bare = PresenceState::default();
        assert_eq!(sent.next(at(0), Some(&bare), t), Some(at(0)));
        assert_eq!(sent.next(at(0), Some(&at(0)), t + ms(1)), None);
        // Shared again: the new link holds the bare state.
        assert_eq!(sent.next(at(0), Some(&bare), t + ms(2)), Some(at(0)));
        // Another new link: a playhead step is not held back for it.
        assert_eq!(sent.next(at(5), Some(&bare), t + ms(3)), Some(at(5)));
        assert_eq!(sent.next(at(5), None, t + ms(4)), None);
        assert_eq!(sent.due(), None);
        assert_eq!(sent.next(at(5), Some(&bare), t + ms(5)), Some(at(5)));
    }
}
