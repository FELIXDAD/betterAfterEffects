//! Editing a project together through where it is (workstream 09's
//! `bae_sync::Connection`, usually on a NAS share): opening a project links
//! it ([`join_team`]), nothing to share, join or stop; the connection's
//! state in the toolbar, and its texts in the UI language (the engine's own
//! error texts only under Details). An AE project is edited by one person at
//! a time ([`SoloView`]).
//!
//! Everyone who opens the same project edits it: each BAE appends its edits
//! to its own log in the project's team folder, a hidden folder next to the
//! file while somebody has it open, and reads the others' (spec §4), so
//! edits show up on the other machines within about a second. A `.bae`
//! folder of an earlier version has the logs in itself.

use std::path::Path;
use std::sync::{Arc, Mutex};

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
    /// Share the project's `.bae` folder (an untitled project is saved as
    /// one first); no longer in the menus, opening a folder links it.
    pub const SHARE: &str = "collab.share";
    /// Open a `.bae` folder and link it (no longer in the menus).
    pub const JOIN: &str = "collab.join";
    /// Stop the link (no longer offered: a project folder stays linked).
    pub const STOP: &str = "collab.stop";
    /// The status popup's Retry.
    pub const RETRY: &str = "collab.retry";
    /// What the last reconnect merged (the link of its notice).
    pub const SHOW_MERGED: &str = "collab.show_merged";
    /// Work offline (a toggle; no longer offered): the link closes until
    /// it is chosen again; then what merged meanwhile is summarized.
    pub const OFFLINE: &str = "collab.offline";
}

pub fn is_command(id: &str) -> bool {
    use bae_ui_collab::ids::{JOIN_HUB, SHARE_HUB};
    matches!(
        id,
        ids::SHARE
            | ids::JOIN
            | ids::STOP
            | ids::RETRY
            | ids::SHOW_MERGED
            | ids::OFFLINE
            | SHARE_HUB
            | JOIN_HUB
    )
}

/// A folder that has been shared: the logs of the people editing it
/// (`Document::share` makes the folder for them).
pub fn was_shared(project: &Path) -> bool {
    project.join("updates").is_dir()
}

/// Whoever opens a BAE project edits it together with the others who have
/// it open: there is nothing to share or join (a `.bae` folder saved before
/// that, without `updates/`, becomes one the first time it is opened). An
/// After Effects project is edited by one person at a time. By name: no disk
/// access (it may be on a NAS that stopped answering, #1056).
pub fn is_team_project(location: &Path) -> bool {
    !location
        .extension()
        .is_some_and(|x| x.eq_ignore_ascii_case(bae_interop_ae::AEP_EXTENSION))
}

/// Somebody has the project at `location` open, or it is a `.bae` folder
/// with edits of others since its last save: it may not be replaced by
/// another project. Touches the disk.
pub fn others_edit(location: &Path) -> bool {
    was_shared(location) || bae_sync::is_open(location)
}

/// The open project joins the others editing it ([`is_team_project`])
/// unless it is already linked: what the shell does whenever a project
/// becomes the one open (opened, saved, given on the command line).
/// `Ok(false)`: not a team project.
pub fn join_team(
    doc: &mut crate::document::Document,
    client: ClientId,
    wake: Arc<dyn Fn() + Send + Sync>,
) -> anyhow::Result<bool> {
    let Some(location) = doc.location() else {
        return Ok(false);
    };
    if !is_team_project(location) || doc.sharing().is_some() {
        return Ok(false);
    }
    doc.share(client, wake)?;
    Ok(true)
}

/// A project that is not edited together ([`is_team_project`]): an After
/// Effects project. What the toolbar says about it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SoloView {
    /// It is on a network volume (a NAS): others may want to open it too.
    pub on_network: bool,
}

/// The hint for an AE project opened from a network volume.
pub const SAVE_AS_FOLDER_TO_SHARE: &str = "Save it as .bae or .baez to edit it together with others at the same time; when it is done, save it as an AE project for those who use AE.";

pub use bae_platform::disk::on_network_volume;

/// Merge into `stage` (and `history`) the edits of everyone sharing the
/// project at `path` since its last save: they are in the logs next to it
/// (`bae_sync::read_logs`, sync spec 4.9). For reading a
/// project without joining its sharing: `bae render`, `bae export-json`,
/// `bae mcp`, `bae pack`, `bae --headless`. The folder is only read, so
/// whoever shares it does not notice. Nothing to do for a project that is
/// not a shared folder. Blocks while the folder is read. Without `history`
/// the folder's is read all the same: it says where the sublayers made while
/// shared go (sync spec 2.5).
pub fn read_shared(
    path: &Path,
    stage: &mut bae_model::Stage,
    history: Option<&mut bae_sync::History>,
) -> Result<(), bae_sync::SyncError> {
    let folder = crate::document::project_path(path);
    let mut own = None;
    let history = match history {
        Some(history) => Some(history),
        None if was_shared(&folder) || folder.is_file() => Some(own.insert(
            bae_sync::History::load(&folder).unwrap_or_else(|error| {
                tracing::warn!("{}: {error}", folder.display());
                bae_sync::History::new()
            }),
        )),
        None => None,
    };
    let read = bae_sync::read_logs(&folder, stage, history, None)?;
    if !read.incomplete.is_empty() {
        tracing::warn!(
            "{}: some edits are in no file of the shared folder (a log was deleted or cut              short after others read it): {:?} lack them",
            folder.display(),
            read.incomplete
        );
    }
    if !read.skipped.is_empty() {
        tracing::warn!(
            "{}: files left out because they are damaged: {:?}",
            folder.display(),
            read.skipped
        );
    }
    for (layer, existing) in &read.not_added {
        tracing::warn!(
            "{}: sublayer {layer} left out: its name differs from {existing}'s only in case or \
             Unicode form, so the two would share their files (spec sync 4.1); its edits are not \
             in what is read",
            folder.display()
        );
    }
    Ok(())
}

/// This program's ID in shared folders: the installation's
/// ([`installation_id`]), with the program's name after it in BAI and BPR.
/// The same project can be open in two of them, which are two at work there.
pub fn client_id(state: Option<&Path>) -> ClientId {
    let id = installation_id(state);
    let product = bae_platform::product();
    if *product == bae_platform::BAE {
        return id;
    }
    ClientId::new(&format!("{id}{PROGRAM}{}", product.binary)).unwrap_or(id)
}

/// Between an installation's ID and the program's name.
const PROGRAM: &str = "-in-";

/// This installation's ID, kept in the common state folder so
/// every launch writes the same log (`BAE_HOME` gives a second BAE on the
/// same machine its own).
fn installation_id(state: Option<&Path>) -> ClientId {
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
            | ids::RESTORE_LAYER
            | ids::GO_BACK
            | ids::UNDO_ONE
            | ids::CANCEL_RESTORE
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
        // Applied once the version is made on another thread
        // (`Document::poll_restore`): nothing is replayed on this one.
        ids::RESTORE => {
            doc.begin_restore(crate::document::RestoreRequest::Version(id))?;
            VersionDone::Nothing
        }
        ids::RESTORE_LAYER => {
            let layer: bae_model::PrimPath = text("prim").parse()?;
            doc.begin_restore(crate::document::RestoreRequest::Layer {
                id,
                layer,
                name: text("name").to_owned(),
            })?;
            VersionDone::Nothing
        }
        ids::CANCEL_RESTORE => {
            doc.cancel_restore();
            VersionDone::Nothing
        }
        ids::GO_BACK | ids::UNDO_ONE => {
            let sublayer = bae_model::SublayerId::new(text("sublayer"))?;
            let peer: u64 = text("peer").parse()?;
            let counter = inv
                .params
                .get("counter")
                .and_then(serde_json::Value::as_i64)
                .and_then(|c| i32::try_from(c).ok())
                .ok_or_else(|| anyhow::anyhow!("no counter"))?;
            let first = bae_model::loro::ID::new(peer, counter);
            // Applied once the version is made on another thread
            // (`Document::poll_restore`).
            doc.begin_restore(crate::document::RestoreRequest::TakeBack {
                sublayer,
                first,
                what: text("what").to_owned(),
                only: inv.id == ids::UNDO_ONE,
            })?;
            VersionDone::Nothing
        }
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
    use bae_sync::SyncError;
    let undo = |reason: &str| {
        tr("The edit could not be taken back: {reason}").replace("{reason}", tr(reason))
    };
    match error.downcast_ref::<SyncError>() {
        Some(SyncError::CannotUndoOne) => undo("it can only go back with everything after it."),
        Some(SyncError::UndoTargetGone) => undo("what it changed has been deleted since."),
        Some(SyncError::UndoParentGone) => {
            undo("what it deleted was in something that has been deleted since.")
        }
        _ => tr("The version could not be changed: {reason}")
            .replace("{reason}", &format!("{error:#}")),
    }
}

/// This installation's color for the others: one of the label colors,
/// picked by its ID, so it stays the same, in each of our programs.
pub fn color_of(client: &ClientId) -> Color32 {
    let id = client.as_str();
    let installation = id.split_once(PROGRAM).map_or(id, |(id, _)| id);
    // FNV-1a: stable across runs and platforms.
    let hash = installation
        .bytes()
        .fold(0xcbf2_9ce4_8422_2325_u64, |h, b| {
            (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
        });
    bae_ui::theme::label_color(1 + (hash % 16) as usize)
}

/// How long a property counts as being edited after the last drag step,
/// keystroke or change: others' marks go a few seconds after this user stops.
pub const EDITING_NOW: std::time::Duration = std::time::Duration::from_secs(4);

/// What this user shows the others: who, in which color, what they selected
/// and have open, their comp and time, the property they edit (`edited`,
/// else the one selected in the Timeline), the panel in front, and the
/// properties they are changing right now: those the workspace noted within
/// [`EDITING_NOW`] and `just_changed` (the last property changed, by any
/// command, within it).
#[allow(clippy::too_many_arguments)]
pub fn local_presence(
    author: &AuthorId,
    name: &str,
    color: Color32,
    craft: Option<&dyn bae_ui::Craft>,
    edited: Option<(PrimPath, String)>,
    just_changed: Option<(PrimPath, String)>,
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
    if let Some(craft) = craft {
        use bae_ui::Part;
        let s = craft.selection();
        let whole = s.parts.iter().filter_map(|part| match part {
            Part::Layer(p) | Part::Object(p) | Part::Artboard(p) | Part::Clip(p) => Some(p),
            _ => None,
        });
        state.selection = whole.cloned().collect();
        let samples = craft.dragging();
        if !samples.is_empty() {
            state
                .extra
                .insert("preview".into(), serde_json::json!(samples));
        }
        state.open = craft.open();
        // (A drawing has no time; that they are in it is said the same way.)
        state.playhead = s.open.clone().map(|comp| Playhead {
            time: s.time.unwrap_or_default(),
            comp,
        });
        // The advisory lock: the comp being worked on, and the prims of the
        // properties being changed.
        state.editing = s.open.clone().into_iter().collect();
        let mut props = craft.changing(EDITING_NOW);
        props.extend(just_changed.clone());
        for (path, attr) in props {
            if !state.editing.contains(&path) {
                state.editing.push(path.clone());
            }
            let p = PropertyRef { path, attr };
            if !state.editing_props.contains(&p) {
                state.editing_props.push(p);
            }
        }
        if state.property.is_none() {
            state.property = s.parts.iter().find_map(|part| match part {
                Part::Property(path, attr) => Some(PropertyRef {
                    path: path.clone(),
                    attr: attr.clone(),
                }),
                _ => None,
            });
        }
    }
    state
}

/// The others' properties this user was told they are editing (their
/// client ID, prim, attribute): told once, and again only after they
/// stopped ([`editing_notice`]).
#[derive(Debug, Default)]
pub struct EditingTold(Vec<(String, PrimPath, String)>);

/// The notice when this user starts changing a property someone else is
/// changing now: “Xiaolin is editing Shape Layer 1 ▸ Position”. Nothing is
/// blocked (both edits merge, the conflict notices explain the result); each
/// person and property once, until that person stops changing it.
pub fn editing_notice(
    stage: &bae_model::Stage,
    mine: &[PropertyRef],
    others: &[Collaborator],
    told: &mut EditingTold,
) -> Option<String> {
    told.0
        .retain(|(id, p, a)| others.iter().any(|c| c.id == *id && c.changing(p, a)));
    let mut notice = None;
    for m in mine {
        for c in others
            .iter()
            .filter(|c| c.elsewhere.is_none() && c.changing(&m.path, &m.attr))
        {
            let key = (c.id.clone(), m.path.clone(), m.attr.clone());
            if told.0.contains(&key) {
                continue;
            }
            told.0.push(key);
            if notice.is_none() {
                let owner = bae_motion::query::owning_layer(stage, &m.path)
                    .unwrap_or_else(|| m.path.clone());
                notice = Some(
                    tr("{name} is editing {layer} ▸ {property}")
                        .replace("{name}", &c.name)
                        .replace(
                            "{layer}",
                            &bae_motion::query::display_name_of(stage, &owner),
                        )
                        .replace(
                            "{property}",
                            &bae_ui_motion::attr_display_name(stage, &m.path, &m.attr),
                        ),
                );
            }
        }
    }
    notice
}

/// Whether two of this user's states differ only in the playhead's time
/// (sent at most a few times a second during playback).
pub fn only_time_differs(a: &PresenceState, b: &PresenceState) -> bool {
    let comp = |s: &PresenceState| s.playhead.as_ref().map(|p| p.comp.clone());
    let mut a = a.clone();
    a.playhead = b.playhead.clone();
    a == *b && comp(&a) == comp(b)
}

/// What to do with this user's presence now ([`presence_step`]).
#[derive(Debug, PartialEq, Eq)]
pub enum PresenceStep {
    /// Give it to the link.
    Send,
    /// The link has it already: nothing to send and nothing due (a
    /// playhead held back that came back where it was sent, #737 G).
    Keep,
    /// Only the playhead moved, and the last state went out less than a
    /// step ago: send it then.
    Hold(std::time::Instant),
}

/// Whether to give `state` to the link now: `last` is what it was last
/// given and when (`None`: nothing, as for a new link), and a playhead
/// that only moved goes out at most once a `step` (so does a pointer: the
/// shell gives it a pace of its own, [`presence_step_with_pointer`]).
#[cfg(test)]
pub fn presence_step(
    last: Option<&(PresenceState, std::time::Instant)>,
    state: &PresenceState,
    now: std::time::Instant,
    step: std::time::Duration,
) -> PresenceStep {
    presence_step_with_pointer(last, state, now, step, step)
}

/// [`presence_step`], a pointer that only moved (with the playhead's time
/// or not) at most once a `pointer_step`: often through a hub, a few times
/// a second into a shared folder, whose presence file each one rewrites.
/// A pointer that appears, leaves or goes over another comp goes out at
/// once.
pub fn presence_step_with_pointer(
    last: Option<&(PresenceState, std::time::Instant)>,
    state: &PresenceState,
    now: std::time::Instant,
    step: std::time::Duration,
    pointer_step: std::time::Duration,
) -> PresenceStep {
    let Some((sent, at)) = last else {
        return PresenceStep::Send;
    };
    if sent == state {
        return PresenceStep::Keep;
    }
    // An actual release (including cancel) is never delayed. The final
    // command travels over the durable channel independently.
    if sent.extra.contains_key("preview") && state.extra.contains_key("preview") {
        let due = *at + std::time::Duration::from_millis(90).min(pointer_step);
        return if now < due {
            PresenceStep::Hold(due)
        } else {
            PresenceStep::Send
        };
    }
    let pointer_moved = match (&sent.pointer, &state.pointer) {
        (Some(a), Some(b)) => a.comp == b.comp && a != b,
        _ => false,
    };
    let mut moved_only = sent.clone();
    moved_only.pointer.clone_from(&state.pointer);
    let wait = if pointer_moved && (moved_only == *state || only_time_differs(&moved_only, state)) {
        pointer_step
    } else if only_time_differs(sent, state) {
        step
    } else {
        return PresenceStep::Send;
    };
    if now < *at + wait {
        PresenceStep::Hold(*at + wait)
    } else {
        PresenceStep::Send
    }
}

/// This user's pointer for the others ([`bae_ui::Craft::pointer`]).
pub fn pointer_of(craft: Option<&dyn bae_ui::Craft>) -> Option<bae_sync::PointerPos> {
    let at = craft?.pointer()?;
    Some(wire_of(&at, None))
}

/// A pointer's place as presence carries it.
pub fn wire_of(at: &bae_ui::pointers::PointerAt, doing: Option<String>) -> bae_sync::PointerPos {
    use bae_ui::pointers::PointerAt;
    let mut w = bae_sync::PointerPos {
        doing,
        ..Default::default()
    };
    match at {
        PointerAt::Viewer { comp, pos } => {
            w.comp = Some(comp.clone());
            w.at = Some(*pos);
        }
        PointerAt::Timeline {
            comp,
            layer,
            prop,
            time,
        } => {
            w.comp = Some(comp.clone());
            w.layer.clone_from(layer);
            w.time = Some(*time);
            if let Some((prim, attr)) = prop {
                w.prim = Some(prim.clone());
                w.attr = Some(attr.clone());
            }
        }
        PointerAt::Property { path, attr } => {
            w.prim = Some(path.clone());
            w.attr = Some(attr.clone());
        }
        PointerAt::Control { panel, control } => {
            w.panel = Some(panel.clone());
            w.control = Some(control.clone());
        }
    }
    w
}

/// Where a pointer presence carries is (`None`: nothing this version knows).
pub fn place_of(w: &bae_sync::PointerPos) -> Option<bae_ui::pointers::PointerAt> {
    use bae_ui::pointers::PointerAt;
    let prop = w.prim.clone().zip(w.attr.clone());
    Some(match (&w.comp, w.at, w.time) {
        (Some(comp), Some(pos), _) => PointerAt::Viewer {
            comp: comp.clone(),
            pos,
        },
        (Some(comp), None, Some(time)) => PointerAt::Timeline {
            comp: comp.clone(),
            layer: w.layer.clone(),
            prop,
            time,
        },
        _ => match (prop, &w.panel, &w.control) {
            (Some((path, attr)), _, _) => PointerAt::Property { path, attr },
            (None, Some(panel), Some(control)) => PointerAt::Control {
                panel: panel.clone(),
                control: control.clone(),
            },
            _ => return None,
        },
    })
}

/// A short tag for the kind of place (an id suffix: one agent has a pointer
/// in the viewer and one on a row at once).
fn kind_tag(at: &bae_ui::pointers::PointerAt) -> &'static str {
    match at {
        bae_ui::pointers::PointerAt::Viewer { .. } => "viewer",
        bae_ui::pointers::PointerAt::Timeline { .. } => "timeline",
        bae_ui::pointers::PointerAt::Property { .. } => "row",
        bae_ui::pointers::PointerAt::Control { .. } => "control",
    }
}

/// How long an agent's pointer stays on a thing before it moves on to
/// the next one (calls coming faster are shown at this pace, the latest
/// wins), and how long it stays after the agent's last call.
pub const AGENT_POINTER_DWELL: std::time::Duration = std::time::Duration::from_millis(350);
pub const AGENT_POINTER_IDLE: std::time::Duration = std::time::Duration::from_secs(4);

/// An agent's pointer over what it changed last (`touch`, from
/// [`crate::document::Document::take_agent_touch`]): over the layer in the
/// viewer, at the layer's position at `time` (its comp's centre for the comp
/// itself or what has no position), saying what it does (`label`: the
/// command's title, "Set Value": "Set Value · Position").
pub fn agent_pointer(
    stage: &bae_model::Stage,
    touch: &crate::document::AgentTouch,
    time: bae_model::Time,
    label: Option<&str>,
) -> Vec<bae_ui::pointers::Pointer> {
    agent_pointer_viewer(stage, touch, time, label)
        .into_iter()
        .flat_map(|viewer| {
            // And on the row: the property it changed (the Timeline,
            // Properties, Effect Controls), else the layer's row at `time`.
            let at = match &touch.attr {
                Some(attr) => Some(bae_ui::pointers::PointerAt::Property {
                    path: touch.path.clone(),
                    attr: attr.clone(),
                }),
                None => match &viewer.at {
                    bae_ui::pointers::PointerAt::Viewer { comp, .. } => {
                        Some(bae_ui::pointers::PointerAt::Timeline {
                            comp: comp.clone(),
                            layer: bae_motion::query::owning_layer(stage, &touch.path),
                            prop: None,
                            time,
                        })
                    }
                    _ => None,
                },
            };
            let row = at.map(|at| bae_ui::pointers::Pointer {
                id: format!("{}#row", viewer.id),
                at,
                ..viewer.clone()
            });
            std::iter::once(viewer).chain(row)
        })
        .collect()
}

/// [`agent_pointer`] in the viewer.
fn agent_pointer_viewer(
    stage: &bae_model::Stage,
    touch: &crate::document::AgentTouch,
    time: bae_model::Time,
    label: Option<&str>,
) -> Option<bae_ui::pointers::Pointer> {
    use bae_motion::query;
    let comp = query::owning_comp(stage, &touch.path)
        .or_else(|| query::comp_info(stage, &touch.path).map(|_| touch.path.clone()))?;
    let info = query::comp_info(stage, &comp)?;
    let centre = [f64::from(info.width) / 2.0, f64::from(info.height) / 2.0];
    let pos = query::owning_layer(stage, &touch.path)
        .and_then(|layer| query::sample_attr(stage, &layer, "transform:position", time))
        .and_then(|v| match v {
            bae_model::Value::Vec2(p) => Some(p),
            bae_model::Value::Vec3(p) => Some([p[0], p[1]]),
            _ => None,
        })
        .unwrap_or(centre);
    let name = touch.agent.as_str().trim_start_matches("agent:").to_owned();
    let what = touch
        .attr
        .as_deref()
        .map(|attr| bae_ui_motion::attr_display_name(stage, &touch.path, attr))
        .unwrap_or_else(|| bae_motion::query::display_name_of(stage, &touch.path));
    let doing = match label.and_then(|l| l.split_once(": ").map(|(_, t)| t).or(Some(l))) {
        Some(title) if !title.is_empty() => format!("{} · {what}", tr(title)),
        _ => what,
    };
    Some(bae_ui::pointers::Pointer {
        id: touch.agent.as_str().to_owned(),
        name,
        color: agent_color(&touch.agent),
        kind: bae_ui::pointers::PointerKind::Agent,
        at: bae_ui::pointers::PointerAt::Viewer { comp, pos },
        doing: Some(doing),
    })
}

/// An agent's color, the same on every computer.
pub fn agent_color(agent: &AuthorId) -> Color32 {
    let hash = agent
        .as_str()
        .bytes()
        .fold(0xcbf2_9ce4_8422_2325_u64, |h, b| {
            (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
        });
    bae_ui::theme::label_color(1 + (hash % 16) as usize)
}

/// Agents' pointers on their way ([`bae_ui::pointers`], source `"agents"`):
/// each stays [`AGENT_POINTER_DWELL`] on a thing before it moves to the
/// next, so a burst of calls does not make it jump around (the latest wins),
/// and goes [`AGENT_POINTER_IDLE`] after the agent's last call.
#[derive(Debug, Default)]
pub struct AgentPointers {
    shown: Vec<(bae_ui::pointers::Pointer, std::time::Instant)>,
    pending: Vec<bae_ui::pointers::Pointer>,
    last_call: Option<std::time::Instant>,
}

impl AgentPointers {
    /// An agent's call put its pointer at `pointer`.
    pub fn push(&mut self, now: std::time::Instant, pointer: bae_ui::pointers::Pointer) {
        self.last_call = Some(now);
        self.pending.retain(|p| p.id != pointer.id);
        self.pending.push(pointer);
    }

    /// The pointers to show now (`None`: unchanged), and when to look again.
    pub fn step(
        &mut self,
        now: std::time::Instant,
    ) -> (
        Option<Vec<bae_ui::pointers::Pointer>>,
        Option<std::time::Instant>,
    ) {
        let mut changed = false;
        let mut next = None::<std::time::Instant>;
        let mut later = |at: std::time::Instant| {
            next = Some(next.map_or(at, |n: std::time::Instant| n.min(at)));
        };
        let pending = std::mem::take(&mut self.pending);
        for p in pending {
            let since = self
                .shown
                .iter()
                .find(|(s, _)| s.id == p.id)
                .map(|(_, at)| *at);
            match since {
                Some(at) if now < at + AGENT_POINTER_DWELL => {
                    later(at + AGENT_POINTER_DWELL);
                    self.pending.push(p);
                }
                _ => {
                    self.shown.retain(|(s, _)| s.id != p.id);
                    self.shown.push((p, now));
                    changed = true;
                }
            }
        }
        if let Some(last) = self.last_call {
            if self.pending.is_empty() && now >= last + AGENT_POINTER_IDLE {
                if !self.shown.is_empty() {
                    self.shown.clear();
                    changed = true;
                }
                self.last_call = None;
            } else {
                later(last + AGENT_POINTER_IDLE);
            }
        }
        let shown = changed.then(|| self.shown.iter().map(|(p, _)| p.clone()).collect());
        (shown, next)
    }
}

/// The others' pointers over a comp in their viewer, for this user's
/// ([`bae_ui::pointers`]); only those on the line `here` (another line's
/// comps are not these).
pub fn pointers_of(
    peers: &[bae_sync::PeerPresence],
    here: &bae_sync::Line,
) -> Vec<bae_ui::pointers::Pointer> {
    peers
        .iter()
        .filter_map(|peer| {
            let s = &peer.state;
            let theirs = s
                .line
                .clone()
                .map_or(bae_sync::Line::Main, bae_sync::Line::Branch);
            if theirs != *here {
                return None;
            }
            let p = s.pointer.as_ref()?;
            let at = place_of(p)?;
            let name = if s.name.is_empty() {
                s.user.as_ref().map_or_else(String::new, |u| {
                    u.as_str().trim_start_matches("user:").to_owned()
                })
            } else {
                s.name.clone()
            };
            Some(bae_ui::pointers::Pointer {
                id: peer.client.as_str().to_owned(),
                name,
                color: Color32::from_rgb(s.color[0], s.color[1], s.color[2]),
                kind: bae_ui::pointers::PointerKind::Collaborator,
                at,
                doing: p.doing.clone(),
            })
        })
        .chain(peers.iter().flat_map(|peer| {
            let theirs = peer
                .state
                .line
                .clone()
                .map_or(bae_sync::Line::Main, bae_sync::Line::Branch);
            let here = theirs == *here;
            peer.state
                .agents
                .iter()
                .filter(move |_| here)
                .filter_map(move |a| {
                    let at = place_of(&a.pointer)?;
                    Some(bae_ui::pointers::Pointer {
                        id: format!("{}/{}#{}", peer.client.as_str(), a.name, kind_tag(&at)),
                        name: a.name.clone(),
                        color: Color32::from_rgb(a.color[0], a.color[1], a.color[2]),
                        kind: bae_ui::pointers::PointerKind::Agent,
                        at,
                        doing: a.pointer.doing.clone(),
                    })
                })
        }))
        .collect()
}

/// This app's agents' pointers for the others ([`PresenceState::agents`]).
pub fn agents_of(pointers: &[bae_ui::pointers::Pointer]) -> Vec<bae_sync::AgentPresence> {
    pointers
        .iter()
        .map(|p| bae_sync::AgentPresence {
            name: p.name.clone(),
            color: [p.color.r(), p.color.g(), p.color.b()],
            pointer: wire_of(&p.at, p.doing.clone()),
        })
        .collect()
}

/// The names people go by ([`bae_ui::history::AuthorNames`]): what each
/// wrote to the project's history (`History::names`), else, while they are
/// online, what their presence says. Agents are named by their account.
pub fn author_names(
    history: &bae_sync::History,
    online: &[Collaborator],
) -> std::collections::BTreeMap<bae_model::AuthorId, String> {
    let mut names = history.names();
    for c in online {
        if let Some(author) = &c.author
            && !c.name.is_empty()
        {
            names
                .entry(author.clone())
                .or_insert_with(|| c.name.clone());
        }
    }
    names.retain(|author, _| !author.is_agent());
    names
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
        author: s.user.clone(),
        color: Color32::from_rgb(s.color[0], s.color[1], s.color[2]),
        selection: s.selection,
        open: s.open,
        playhead: s.playhead.map(|p| (p.comp, p.time)),
        property: s.property.map(|p| (p.path, p.attr)),
        panel: s.panel,
        editing: s
            .editing_props
            .into_iter()
            .map(|p| (p.path, p.attr))
            .collect(),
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

/// The shared project as the toolbar shows it.
#[derive(Clone, Debug)]
pub struct SyncView {
    pub place: crate::document::SharedPlace,
    /// This user may only read the project ([`crate::document::Document::read_only`]):
    /// the toolbar says so whatever the link's state.
    pub read_only: bool,
    /// `None`: working offline.
    pub status: Option<ConnectionStatus>,
    /// The link's last skipped problem (the engine's text).
    pub last_error: Option<String>,
    /// Sublayers whose edits the folder does not take (a newer BAE wrote it).
    pub not_written: usize,
    /// The hub has had more of some document than the link got for a few
    /// seconds (it may skip one it cannot send in one message).
    pub pending_download: bool,
    /// Edits to some sublayers do not fit in one message or folder record:
    /// they stay on this computer.
    pub too_large: bool,
    /// The version history does not fit either (spec 7.9 names it apart).
    pub history_too_large: bool,
    /// Our presence does not fit in one message: the others see our last
    /// one, then not us (`Connection::presence_too_large`, spec 7.9).
    pub presence_too_large: bool,
}

/// What the toolbar shows of `doc`'s shared project (`None`: not shared).
pub fn sync_view(doc: &crate::document::Document) -> Option<SyncView> {
    let s = doc.sharing()?;
    let notes = s.connection().map(|c| c.link_notes().clone());
    // Logs the folder does not write because a record would be too large,
    // sublayers and the version history apart.
    let unwritable = |history: bool| {
        notes.as_ref().is_some_and(|n| {
            n.not_written.iter().any(|(doc, why)| {
                matches!(why, bae_sync::NotWritten::TooLarge { .. })
                    && (*doc == bae_sync::DocKey::History) == history
            })
        })
    };
    Some(SyncView {
        place: s.place.clone(),
        read_only: doc.read_only(),
        pending_download: s.pending_download,
        too_large: s.upload_too_large || unwritable(false),
        history_too_large: s.history_too_large || unwritable(true),
        presence_too_large: s
            .connection()
            .is_some_and(bae_sync::Connection::presence_too_large),
        status: s.connection().map(bae_sync::Connection::status),
        last_error: notes.as_ref().and_then(|n| n.last_error.clone()),
        // Only logs of a newer format: the popup's text asks for a newer
        // BAE (a log being rewritten or too large is listed for other
        // reasons).
        not_written: notes.map_or(0, |n| {
            n.not_written
                .iter()
                .filter(|(_, why)| matches!(why, bae_sync::NotWritten::NewerFormat { .. }))
                .count()
        }),
    })
}

/// What the toolbar adds to the link's state while online, most pressing
/// first: the state itself stays shown before them (#1056).
pub fn sync_notes(view: &SyncView) -> Vec<&'static str> {
    let online = view
        .status
        .as_ref()
        .is_some_and(|s| matches!(s.state, ConnectionState::Online { .. }));
    let mut notes = Vec::new();
    if view.too_large {
        notes.push(tr(TOO_LARGE));
    }
    if view.history_too_large {
        notes.push(tr(HISTORY_TOO_LARGE));
    }
    if online && view.pending_download {
        notes.push(tr(PENDING_DOWNLOAD));
    }
    if online && view.presence_too_large {
        notes.push(tr(PRESENCE_TOO_LARGE));
    }
    notes
}

/// [`Failure::LimitTooSmall`]: the hub's message limit for this connection
/// cannot take what the link has to say (#1056).
pub const LIMIT_TOO_SMALL: &str = "The hub's message limit for this connection is too small for this project. Ask its administrator to raise it.";

/// Some sublayers' edits do not fit (toolbar).
pub const TOO_LARGE: &str = "Some edits are too large to sync";
/// The version history does not fit (toolbar).
pub const HISTORY_TOO_LARGE: &str = "The version history is too large to sync";
/// The hub has more than the link got (toolbar).
pub const PENDING_DOWNLOAD: &str = "Waiting for changes from the hub…";
/// Our presence does not fit (toolbar).
pub const PRESENCE_TOO_LARGE: &str = "Others cannot see your selection";
/// [`PRESENCE_TOO_LARGE`] in the popup.
pub const PRESENCE_TOO_LARGE_DETAIL: &str = "Your selection is too large to send: the others cannot see what you have selected. Select fewer items.";

/// The project edited together, if any, else a single-file project edited
/// alone (an app resource the shell updates).
#[derive(Clone, Default)]
pub struct SharedSync(Arc<Mutex<(Option<SyncView>, Option<SoloView>)>>);

impl SharedSync {
    pub fn set(&self, view: Option<SyncView>) {
        self.0.lock().unwrap().0 = view;
    }

    pub fn get(&self) -> Option<SyncView> {
        self.0.lock().unwrap().0.clone()
    }

    /// A project edited alone ([`SoloView`]), `None` for one edited
    /// together or none at all.
    pub fn set_solo(&self, solo: Option<SoloView>) {
        self.0.lock().unwrap().1 = solo;
    }

    pub fn solo(&self) -> Option<SoloView> {
        self.0.lock().unwrap().1.clone()
    }
}

const GREEN: Color32 = Color32::from_rgb(0x3c, 0xb4, 0x4b);
const AMBER: Color32 = Color32::from_rgb(0xe8, 0xa5, 0x2a);
const RED: Color32 = Color32::from_rgb(0xe3, 0x4b, 0x4b);

/// [`status_line_counting`] with the count (tests).
#[cfg(test)]
pub(crate) fn status_line(status: &ConnectionStatus, hub: bool) -> (String, Color32) {
    status_line_counting(status, hub, true)
}

/// One line for the toolbar and its dot's color. `count`: say how many
/// others are online ("Shared · 2 online"), else only "Shared" (the
/// toolbar's faces show them).
///
/// Linked to a hub too old for branches (`branches_withheld`, spec 5.7,
/// 7.9), an online, editable link says so after its state, in amber: the
/// branches never reach that hub. Offline, failed and read-only links keep
/// their own line, as do edits too large to send and changes still on
/// their way (the toolbar's own lines).
pub fn status_line_counting(
    status: &ConnectionStatus,
    hub: bool,
    count: bool,
) -> (String, Color32) {
    let (text, color) = connection_line(status, hub, count);
    if status.branches_withheld
        && matches!(status.state, ConnectionState::Online { .. })
        && status.access != Access::Read
    {
        return (tr(BRANCHES_NOT_SYNCED).replace("{status}", &text), AMBER);
    }
    (text, color)
}

/// [`status_line`] before what the hub does with branches.
fn connection_line(status: &ConnectionStatus, hub: bool, count: bool) -> (String, Color32) {
    if !hub {
        return folder_line(status, count);
    }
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
        ConnectionState::Online { .. } if status.peers > 0 && count => (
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

/// A project folder's line: connected, reconnecting (the link retries on
/// its own; nobody disconnects by hand), read-only, or what keeps it from
/// connecting.
fn folder_line(status: &ConnectionStatus, count: bool) -> (String, Color32) {
    match &status.state {
        ConnectionState::Connecting => (tr("Connecting…").to_owned(), AMBER),
        ConnectionState::Unresponsive { .. } | ConnectionState::Offline { .. } => {
            (tr("Reconnecting…").to_owned(), AMBER)
        }
        ConnectionState::Online { .. } if status.access == Access::Read => {
            (tr(READ_ONLY).to_owned(), AMBER)
        }
        ConnectionState::Online { .. } if status.peers > 0 && count => (
            tr("Online · {n} others").replace("{n}", &status.peers.to_string()),
            GREEN,
        ),
        ConnectionState::Online { .. } => (tr("Online").to_owned(), GREEN),
        ConnectionState::Failed { failure, .. } => (failure_text(*failure, false).to_owned(), RED),
    }
}

/// The toolbar's line on a hub too old for branches (`{status}`: the
/// connection's own line).
pub const BRANCHES_NOT_SYNCED: &str = "{status} · branches not synced";

/// The status popup on a hub too old for branches.
pub const OLD_HUB_BRANCHES: &str = "This hub is too old to sync branches: changes on branches stay on this computer. To keep them, save the project on this computer or upgrade the hub.";

/// Asked before a new branch on a hub too old for branches.
pub const OLD_HUB_NEW_BRANCH: &str = "This hub is too old to sync branches: changes on the new branch will stay on this computer. Create the branch anyway?";

/// Set on a New Branch invocation once [`OLD_HUB_NEW_BRANCH`] was answered.
const OLD_HUB_ANSWERED: &str = "old_hub_answered";

/// Before File ▸ Branches ▸ New Branch... while linked to a hub too old for
/// branches (`SyncSession::withholds_branches`, also before the first
/// branch, when `branches_withheld` cannot say so yet): the question whose
/// Continue runs `inv` again, answered. `None`: go ahead.
pub fn before_new_branch(
    doc: &crate::document::Document,
    inv: &Invocation,
) -> Option<crate::ui::PendingAlert> {
    use bae_ui::dialog::{Alert, AlertButton, AlertKind};
    if inv.id != bae_ui_collab::ids::CREATE_BRANCH
        || inv.params.get(OLD_HUB_ANSWERED).is_some()
        || !doc
            .sharing()
            .and_then(|s| s.connection())
            .is_some_and(|c| c.session().withholds_branches())
    {
        return None;
    }
    let mut again = inv.clone();
    if !again.params.is_object() {
        again.params = serde_json::json!({});
    }
    again.params[OLD_HUB_ANSWERED] = serde_json::Value::Bool(true);
    Some(crate::ui::PendingAlert {
        alert: Alert::new(
            AlertKind::Warning,
            tr(OLD_HUB_NEW_BRANCH),
            vec![
                AlertButton::new(tr("Continue")).default(),
                AlertButton::new(tr("Cancel")).cancel(),
            ],
        ),
        then: vec![Some(again), None],
    })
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
        Failure::BadTarget | Failure::NotShared => tr("The shared folder cannot be used."),
        Failure::LimitTooSmall => tr(LIMIT_TOO_SMALL),
    }
}

/// Marks the toolbar's text "Read-only" while the user may only read the
/// project, unless it says so already ("Shared (read-only)").
pub fn read_only_text(view: &SyncView, text: String) -> String {
    let said = view.status.as_ref().is_some_and(|s| {
        matches!(s.state, ConnectionState::Online { .. }) && s.access == Access::Read
    });
    if view.read_only && !said {
        format!("{} · {text}", tr(READ_ONLY))
    } else {
        text
    }
}

/// The toolbar's mark of a project the user may only read.
pub const READ_ONLY: &str = "Read-only";

/// The engine's own text of what went wrong, for Details.
fn details(view: &SyncView) -> Option<String> {
    match &view.status.as_ref()?.state {
        ConnectionState::Offline { error, .. } => Some(error.clone()),
        ConnectionState::Failed { reason, .. } => Some(reason.clone()),
        _ => view.last_error.clone(),
    }
}

/// The connection's state in the toolbar, left of the workspaces; a click
/// shows the folder, Details and Retry. An AE project says it is
/// edited by one person at a time. The others' faces
/// follow it on the left ([`bae_ui_motion::presence::faces`]).
pub struct Badge;

impl ToolbarBadge for Badge {
    fn ui(
        &self,
        ui: &mut Ui,
        resources: &bae_app::Resources,
        stage: &bae_model::Stage,
    ) -> Option<Invocation> {
        let sync = resources.get::<SharedSync>()?;
        let Some(view) = sync.get() else {
            // An AE project: edited alone, says so.
            let solo = sync.solo()?;
            let text = tr("Single-user editing");
            let galley = ui.painter().layout_no_wrap(
                text.to_owned(),
                bae_ui::theme::body(),
                bae_ui::theme::color::TEXT_DIM,
            );
            let size = egui::vec2(galley.size().x + 26.0, 22.0);
            let (rect, resp) = ui.allocate_exact_size(size, egui::Sense::click());
            let p = ui.painter();
            if resp.hovered() {
                p.rect_filled(rect, 4.0, bae_ui::theme::color::HOVER);
            }
            p.circle_filled(
                egui::pos2(rect.left() + 9.0, rect.center().y),
                4.0,
                bae_ui::theme::color::TEXT_DIM,
            );
            p.galley(
                egui::pos2(rect.left() + 19.0, rect.center().y - galley.size().y / 2.0),
                galley,
                bae_ui::theme::color::TEXT_DIM,
            );
            let resp = bae_ui::Accessible::labeled(resp, egui::WidgetType::Button, text);
            egui::Popup::menu(&resp).show(|ui| {
                ui.set_min_width(300.0);
                ui.label(tr(
                    "This project is a single file: one person edits it at a time.",
                ));
                if solo.on_network {
                    ui.label(tr(SAVE_AS_FOLDER_TO_SHARE));
                }
            });
            return None;
        };
        let notes = sync_notes(&view);
        let line = |count: bool| {
            let (text, mut dot) = match &view.status {
                Some(status) => status_line_counting(
                    status,
                    matches!(view.place, crate::document::SharedPlace::Hub { .. }),
                    count,
                ),
                None => (tr("Reconnecting…").to_owned(), AMBER),
            };
            let mut text = read_only_text(&view, text);
            // The state stays shown; what needs attention follows it.
            if let Some(first) = notes.first() {
                text = format!("{text} · {first}");
                if dot == GREEN {
                    dot = AMBER;
                }
            }
            (text, dot)
        };
        let width = |text: &str| {
            ui.painter()
                .layout_no_wrap(
                    text.to_owned(),
                    bae_ui::theme::body(),
                    bae_ui::theme::color::TEXT,
                )
                .size()
                .x
                + 26.0
        };
        // The others' faces say how many they are: with room for one next
        // to the shorter line, the line leaves the count out; without, it
        // keeps it and no face is drawn (the tools keep their place).
        let others = resources
            .get::<bae_ui::presence::Collaborators>()
            .map_or(0, |c| c.get().len());
        let faces_fit = others > 0
            && ui.available_width()
                >= width(&line(false).0)
                    + ui.spacing().item_spacing.x
                    + bae_ui_motion::presence::ONE_FACE_W;
        let (text, dot) = line(!faces_fit);
        let full = line(true).0;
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
                    // A `.baez`: the package (its team folder is hidden).
                    let title = if crate::document::is_baez(folder) {
                        "Project"
                    } else {
                        "Project Folder"
                    };
                    ui.label(egui::RichText::new(tr(title)).strong());
                    ui.label(folder.display().to_string());
                }
                crate::document::SharedPlace::Hub { address, project } => {
                    ui.label(egui::RichText::new(tr("Hub")).strong());
                    ui.label(format!("{address} · {project}"));
                }
            }
            ui.add_space(4.0);
            // With the count, also when the toolbar leaves it to the faces.
            ui.label(&full);
            if view.read_only {
                ui.label(tr(crate::document::READ_ONLY_SHARED));
            }
            for note in notes.iter().skip(1) {
                ui.label(*note);
            }
            if view.presence_too_large {
                ui.label(tr(PRESENCE_TOO_LARGE_DETAIL));
            }
            if view.too_large || view.history_too_large {
                ui.label(tr("Some edits are only on this computer. Save a local copy before closing."));
            }
            if view.not_written > 0 {
                ui.label(tr(
                    "Edits to some layers are not written to the shared folder: open it with a newer BAE.",
                ));
            }
            if view.status.as_ref().is_some_and(|s| s.branches_withheld) {
                ui.label(tr(OLD_HUB_BRANCHES));
            }
            if let Some(details) = details(&view) {
                egui::CollapsingHeader::new(tr("Details"))
                    .id_salt("collab-details")
                    .show(ui, |ui| {
                        ui.label(egui::RichText::new(details).small());
                    });
            }
            let retry = view.status.as_ref().is_some_and(|s| {
                matches!(
                    s.state,
                    ConnectionState::Offline { .. } | ConnectionState::Failed { .. }
                )
            });
            // It reconnects on its own; Retry only tries at once. Nobody
            // disconnects by hand: whoever has the project open edits it
            // with the others.
            if retry {
                ui.separator();
                if ui.button(tr("Retry")).clicked() {
                    out = Some(Invocation::new(ids::RETRY));
                    ui.close();
                }
            }
        });
        // The others' faces, left of the status.
        let faces = faces_fit
            .then(|| bae_ui_motion::presence::faces(ui, resources, stage))
            .flatten();
        out.or(faces)
    }
}

/// After Stop Sharing, when some edits did not reach the shared folder or
/// hub.
pub const UNSENT_AFTER_STOP: &str = "Some of your changes did not reach the shared project. They are kept here as unsaved changes: save the project, or use Save As to keep them in another place.";

/// A link closing in the background failed (`{place}`: the shared folder's
/// or hub project's name).
pub const CLOSE_FAILED: &str = "Some changes may not have reached the shared project “{place}”.";

/// A save put the project outside its shared folder (`{file}`: the project
/// now, `{place}`: the folder). Saved as a project folder it is edited
/// together too, but by whoever opens it there.
pub const LEFT_FOLDER: &str =
    "“{file}” is a separate project. Your collaborators keep working in “{place}”.";

/// [`LEFT_FOLDER`], when some edits did not reach the folder.
pub const LEFT_FOLDER_UNSENT: &str = "“{file}” is a separate project. Some of your changes did not reach “{place}”; they are saved in “{file}”.";

/// A collaborator's sublayer was not added (`{layer}`): its name differs from
/// one the project has (`{existing}`) only in case or in how a character is
/// encoded, which macOS and Windows store as one file.
pub const SAME_FILES_LAYER: &str = "A collaborator’s sublayer “{layer}” is not shown: its name differs from “{existing}” only in letter case or character encoding, which macOS and Windows store as the same file.";

/// Sublayers of an opened project that were not loaded (`{layers}`): each
/// has the files of one listed before it.
pub const NOT_LOADED_LAYERS: &str = "Sublayers {layers} were not opened: an earlier version saved them under names that differ from another sublayer’s only in letter case or character encoding, so they share its file.";

/// The last edits of a closed project did not get into its file (`{place}`).
pub const NOT_PUT_AWAY: &str = "The last changes to “{place}” are still in a hidden folder next to it, not in the file: do not copy it away yet. BAE tries again the next time it starts, or open the project and save it.";
pub const NOT_PUT_AWAY_NO_FILE: &str = "“{place}” is not in its place any more. The last changes to it stay in a hidden folder there, and are back when you put the file back and open it.";
pub const NOT_PUT_AWAY_UNREADABLE: &str = "Some of the changes to “{place}” cannot be read by this version of BAE and stay in a hidden folder next to it. The file has all the others.";

/// Opened after BAE ended without closing the project.
pub const RECOVERED: &str = "Changes that were not saved last time are back.";

/// The project's file was renamed while it was open.
pub const RENAMED: &str = "The project’s file is called “{file}” now; you go on working in it.";

/// Another project was at this place before.
pub const SET_ASIDE: &str = "Unsaved changes of another project that was here before are in the hidden folder “{folder}” now. They are back when that project is.";

/// Save As, after the file with the footage was moved away.
pub const FOOTAGE_LEFT_BEHIND: &str = "The footage that was inside the old project file is not in this one: the old file is not in its place any more.";

/// A power cut, or a share that went away, while the project was saved.
pub const UNFINISHED: &str =
    "The last save did not finish. The project is as it was saved before that.";

/// Pixels of photo documents are gone, in the project that was opened, or that was just saved.
pub const PIXELS_MISSING: &str = "Some pixels could not be found: {places} places in {layers}. They are shown as missing, and are not taken for empty.";
pub const SAVED_WITHOUT: &str = "Saved, but without some pixels that could not be found: {places} places in {layers}. The next save looks for them again.";

/// Files that documents were opened from are gone.
pub const ORIGINALS_MISSING: &str = "The original files of {count} documents could not be found. The documents are all here, but saved as .ai or .psd again they lose what only the original files have. Open the original file again to have it back.";

/// The disk with the cache is full, or away.
pub const PIXELS_NOT_WRITTEN: &str = "What you paint cannot be written to the disk cache: {why}. It is only in memory now. Save the project, and make room on that disk.";

/// Saved after the project's file was moved to another folder.
pub const MADE_AGAIN: &str = "“{file}” was not in its place any more: it is saved there again. The file you moved stays as it was.";

/// What the shell tells about `notice` (`file`: the open project's name).
pub fn notice_text(notice: &crate::document::SharingNotice, file: &str) -> String {
    use crate::document::{NotPutAway, SharingNotice};
    match notice {
        SharingNotice::CloseFailed { place } => tr(CLOSE_FAILED).replace("{place}", place),
        SharingNotice::LeftFolder { place, unsent } => tr(if *unsent {
            LEFT_FOLDER_UNSENT
        } else {
            LEFT_FOLDER
        })
        .replace("{file}", file)
        .replace("{place}", place),
        SharingNotice::SameFiles { layer, existing } => tr(SAME_FILES_LAYER)
            .replace("{layer}", layer.as_str())
            .replace("{existing}", existing.as_str()),
        SharingNotice::NotLoaded { layers } => {
            let names: Vec<String> = layers.iter().map(|l| format!("“{l}”")).collect();
            tr(NOT_LOADED_LAYERS).replace("{layers}", &names.join(", "))
        }
        SharingNotice::NotPutAway { place, why } => tr(match why {
            NotPutAway::Failed => NOT_PUT_AWAY,
            NotPutAway::NoFile => NOT_PUT_AWAY_NO_FILE,
            NotPutAway::Unreadable => NOT_PUT_AWAY_UNREADABLE,
        })
        .replace("{place}", place),
        SharingNotice::Recovered => tr(RECOVERED).to_owned(),
        SharingNotice::Renamed { to } => tr(RENAMED).replace("{file}", to),
        SharingNotice::SetAside { aside } => tr(SET_ASIDE).replace("{folder}", aside),
        SharingNotice::FootageLeftBehind => tr(FOOTAGE_LEFT_BEHIND).to_owned(),
        SharingNotice::Unfinished => tr(UNFINISHED).to_owned(),
        SharingNotice::MadeAgain => tr(MADE_AGAIN).replace("{file}", file),
        SharingNotice::MissingPixels {
            places,
            layers,
            saved,
        } => {
            let text = if *saved {
                SAVED_WITHOUT
            } else {
                PIXELS_MISSING
            };
            let some: Vec<String> = layers.iter().take(3).map(|l| format!("“{l}”")).collect();
            let more = if layers.len() > 3 { "…" } else { "" };
            let layers = format!("{}{more}", some.join(tr(", ")));
            tr(text)
                .replace("{places}", &places.to_string())
                .replace("{layers}", &layers)
        }
        SharingNotice::MissingOriginals { count } => {
            tr(ORIGINALS_MISSING).replace("{count}", &count.to_string())
        }
        SharingNotice::PixelsNotWritten { why } => tr(PIXELS_NOT_WRITTEN).replace("{why}", why),
    }
}

/// Chinese strings.
pub const ZH: &[(&str, &str)] = &[
    ("Collaborate", "协作"),
    ("Show Changes", "查看修改"),
    (
        NOT_PUT_AWAY,
        "“{place}”最后的修改还在旁边的隐藏文件夹里，没有写进文件，先别把文件拷走。BAE 下次启动时会再写一次；也可以打开项目保存一下。",
    ),
    (
        NOT_PUT_AWAY_NO_FILE,
        "“{place}”已经不在原处。最后的修改留在那里的隐藏文件夹里，把文件放回去再打开就会恢复。",
    ),
    (
        NOT_PUT_AWAY_UNREADABLE,
        "“{place}”有一部分修改这个版本的 BAE 读不懂，留在旁边的隐藏文件夹里。其他修改都在文件里。",
    ),
    (UNFINISHED, "上次保存没有完成，已恢复到上一次的内容。"),
    (
        PIXELS_MISSING,
        "有些像素找不到了：{layers}里一共 {places} 处。这几处显示成缺失，不会当成空的。",
    ),
    (
        SAVED_WITHOUT,
        "已经保存，但有些像素找不到，没存进去：{layers}里一共 {places} 处。下次保存会再找一遍。",
    ),
    (
        ORIGINALS_MISSING,
        "有 {count} 个文档找不到打开时的原文件。文档都在，但存回 .ai、.psd 时会少掉只有原文件里才有的东西。重新打开一次原文件就能接上。",
    ),
    (
        PIXELS_NOT_WRITTEN,
        "画的内容写不进磁盘缓存：{why}。现在只在内存里。请先保存项目，再给那个磁盘腾出空间。",
    ),
    (
        MADE_AGAIN,
        "“{file}”已经不在原处，现在在原来的位置重新存了一份。被移走的那一份还是移走时的样子。",
    ),
    (RECOVERED, "上次没保存的修改已经恢复。"),
    (RENAMED, "项目文件现在叫“{file}”，您继续编辑的就是它。"),
    (
        SET_ASIDE,
        "这里以前的另一个项目有没保存的修改，已移到隐藏文件夹“{folder}”。把那个项目放回来打开就会恢复。",
    ),
    (
        FOOTAGE_LEFT_BEHIND,
        "原来的项目文件不在原处，它里面的素材没有带到这个文件里。",
    ),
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
    (BRANCHES_NOT_SYNCED, "{status} · 分支不同步"),
    (
        OLD_HUB_BRANCHES,
        "这个 Hub 版本太旧，分支不经它同步：分支上的修改只在本机。要保留这些修改，请把项目保存在本机，或升级 Hub。",
    ),
    (
        OLD_HUB_NEW_BRANCH,
        "这个 Hub 版本太旧，分支不经它同步：新分支上的修改只会在本机。仍要新建分支吗？",
    ),
    (
        "Some edits are only on this computer. Save a local copy before closing.",
        "部分修改仅保存在本机。关闭前请另存一份本地副本。",
    ),
    ("Shared · {n} online", "已共享 · {n} 人在线"),
    ("Shared", "已共享"),
    ("Online", "已连接"),
    ("Online · {n} others", "已连接 · {n} 人在线"),
    ("Reconnecting…", "正在重连…"),
    ("Single-user editing", "单人编辑"),
    (
        "This project is a single file: one person edits it at a time.",
        "这个项目是单个文件，同一时间只能一个人编辑。",
    ),
    (
        SAVE_AS_FOLDER_TO_SHARE,
        "另存为 .bae 或 .baez 就能多人同时编辑；做完再另存为 AE 项目交给用 AE 的人。",
    ),
    ("Project Folder", "项目文件夹"),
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
    ("Restore Layer", "恢复图层"),
    ("Restore Layer “{name}”", "恢复图层“{name}”"),
    // Window ▸ Activity Log.
    ("Activity Log", "活动记录"),
    ("Go Back to Before {what}", "回到{what}之前"),
    ("Revert {what}", "还原{what}"),
    ("Go Back to Before an Edit", "回到某条修改之前"),
    ("Undo One Edit", "撤回一条修改"),
    (
        "The edit could not be taken back: {reason}",
        "无法撤回这条修改：{reason}",
    ),
    (
        "it can only go back with everything after it.",
        "它只能和之后的修改一起回退。",
    ),
    (
        "what it changed has been deleted since.",
        "它改的东西之后已被删除。",
    ),
    (
        "what it deleted was in something that has been deleted since.",
        "它删除的内容原来所在的位置之后已被删除。",
    ),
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
    ("Share Project to Hub...", "共享项目到 Hub..."),
    ("Join Hub Project...", "加入 Hub 上的项目..."),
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
    (
        UNSENT_AFTER_STOP,
        "部分更改没有同步到共享项目，已作为未保存的更改保留在本机：请保存项目，或用“另存为”保存到别处。",
    ),
    (CLOSE_FAILED, "部分更改可能没有同步到共享项目“{place}”。"),
    (
        NOT_LOADED_LAYERS,
        "工程层 {layers} 没有打开：旧版本存它们时用的名字和另一个工程层只差字母大小写或字符的编码写法，它们和那个工程层共用一个文件。",
    ),
    (
        SAME_FILES_LAYER,
        "协作者的工程层“{layer}”没有显示：它的名字和“{existing}”只差字母大小写或字符的编码写法，macOS 和 Windows 会把两者存成同一个文件。",
    ),
    (READ_ONLY, "只读"),
    (HISTORY_TOO_LARGE, "版本历史过大，无法同步"),
    (
        LIMIT_TOO_SMALL,
        "Hub 对这个连接的消息上限太小，容纳不了这个项目。请让管理员调高上限。",
    ),
    (PRESENCE_TOO_LARGE, "其他人看不到你的选择"),
    (
        PRESENCE_TOO_LARGE_DETAIL,
        "你选择的内容太多，无法发送：其他人看不到你选择了什么。请少选一些。",
    ),
    (
        LEFT_FOLDER,
        "“{file}”是另一个项目。协作者仍在“{place}”中工作。",
    ),
    (
        LEFT_FOLDER_UNSENT,
        "“{file}”是另一个项目。部分更改没有同步到“{place}”，它们已保存在“{file}”中。",
    ),
];

#[cfg(test)]
mod tests {
    use std::net::TcpListener;
    use std::sync::mpsc;
    use std::time::{Duration, Instant};

    use bae_sync::{ClientId, DocKey, HubLimits, HubTransport, Message, Transport};

    use super::*;
    use crate::document::{Document, Outcome};

    fn status(state: ConnectionState, access: Access) -> ConnectionStatus {
        ConnectionStatus {
            state,
            access,
            unsynced: false,
            branches_withheld: true,
            peers: 0,
            generation: 0,
        }
    }

    fn online() -> ConnectionState {
        ConnectionState::Online {
            since: Instant::now(),
        }
    }

    /// The name someone goes by: the history's, else their presence's
    /// while online, else none (their account name shows); agents keep
    /// theirs (#1158).
    /// One person in two of our programs: two clients, in one color.
    #[test]
    fn a_person_has_one_color_in_every_program() {
        let id = |s: &str| ClientId::new(s).unwrap();
        let installation = id("0123456789abcdef");
        let color = color_of(&installation);
        assert_eq!(color_of(&id("0123456789abcdef-in-bpr")), color);
        let others = (0..16).map(|n| color_of(&id(&format!("{n}-other"))));
        assert!(others.into_iter().any(|c| c != color));
    }

    #[test]
    fn names_come_from_the_history_then_the_presence() {
        let author = |a: &str| bae_model::AuthorId::new(a).unwrap();
        let mut history = bae_sync::History::new();
        history
            .set_name(&author("user:alice"), Some("小林"))
            .unwrap();
        history
            .set_name(&author("agent:claude"), Some("Helper"))
            .unwrap();
        let online = |a: &str, name: &str| Collaborator {
            author: Some(author(a)),
            name: name.into(),
            ..Default::default()
        };
        let names = author_names(
            &history,
            &[
                online("user:alice", "alice"),
                online("user:bob", "Alex"),
                online("user:carol", ""),
                Collaborator {
                    name: "anonymous".into(),
                    ..Default::default()
                },
            ],
        );
        assert_eq!(
            names.into_iter().collect::<Vec<_>>(),
            [
                (author("user:alice"), "小林".to_owned()),
                (author("user:bob"), "Alex".to_owned()),
            ]
        );
        let shown = bae_ui::history::AuthorNames::default();
        shown.set(author_names(&history, &[online("user:bob", "Alex")]));
        let label = |a: &str| {
            bae_ui::history::author_label_named(Some(&author(a)), &author("user:me"), Some(&shown))
                .0
        };
        assert_eq!(label("user:alice"), "小林");
        assert_eq!(label("user:bob"), "Alex");
        assert_eq!(label("user:carol"), "carol");
        assert_eq!(
            label("agent:claude"),
            bae_ui::history::author_label(Some(&author("agent:claude")), &author("user:me")).0
        );
        assert_eq!(
            bae_ui::history::author_label_named(
                Some(&author("user:bob")),
                &author("user:bob"),
                Some(&shown)
            )
            .0,
            "You"
        );
    }

    /// A pointer that only moves goes out at most once a pointer step (often
    /// through a hub, about three times a second into a shared folder); one
    /// that appears, leaves or goes over another comp goes out at once.
    #[test]
    fn a_moving_pointer_goes_out_at_its_own_pace() {
        use std::time::Duration;
        let comp = |c: &str| -> PrimPath { c.parse().unwrap() };
        let at = |c: &str, x: f64| PresenceState {
            name: "Alice".into(),
            pointer: Some(bae_sync::PointerPos {
                comp: Some(comp(c)),
                at: Some([x, 10.0]),
                ..Default::default()
            }),
            ..Default::default()
        };
        let t = std::time::Instant::now();
        let time = Duration::from_millis(250);
        let folder = Duration::from_millis(300);
        let sent = (at("/A", 0.0), t);
        let step = |state: &PresenceState, after: u64| {
            presence_step_with_pointer(
                Some(&sent),
                state,
                t + Duration::from_millis(after),
                time,
                folder,
            )
        };
        assert_eq!(step(&at("/A", 5.0), 10), PresenceStep::Hold(t + folder));
        assert_eq!(step(&at("/A", 5.0), 300), PresenceStep::Send);
        // Over another comp, gone, or something else changed: at once.
        assert_eq!(step(&at("/B", 5.0), 10), PresenceStep::Send);
        let gone = PresenceState {
            pointer: None,
            ..at("/A", 0.0)
        };
        assert_eq!(step(&gone, 10), PresenceStep::Send);
        let renamed = PresenceState {
            name: "Al".into(),
            ..at("/A", 5.0)
        };
        assert_eq!(step(&renamed, 10), PresenceStep::Send);
        assert_eq!(step(&at("/A", 0.0), 10), PresenceStep::Keep);
        // The playhead moving too keeps the pointer's pace.
        let both = PresenceState {
            playhead: Some(Playhead {
                comp: comp("/A"),
                time: bae_model::Time(1),
            }),
            ..at("/A", 5.0)
        };
        let sent_with_time = PresenceState {
            playhead: Some(Playhead {
                comp: comp("/A"),
                time: bae_model::Time(0),
            }),
            ..at("/A", 0.0)
        };
        assert_eq!(
            presence_step_with_pointer(
                Some(&(sent_with_time, t)),
                &both,
                t + Duration::from_millis(10),
                time,
                folder
            ),
            PresenceStep::Hold(t + folder)
        );
    }

    /// Every kind of place goes through presence and comes back the same;
    /// an agent's pointers in the viewer and on a row stay two.
    #[test]
    fn every_kind_of_pointer_place_goes_through_presence() {
        use bae_ui::pointers::PointerAt;
        let path = |p: &str| -> PrimPath { p.parse().unwrap() };
        let places = [
            PointerAt::Viewer {
                comp: path("/C"),
                pos: [1.5, 2.5],
            },
            PointerAt::Timeline {
                comp: path("/C"),
                layer: Some(path("/C/L")),
                prop: None,
                time: bae_model::Time(7),
            },
            PointerAt::Timeline {
                comp: path("/C"),
                layer: Some(path("/C/L")),
                prop: Some((path("/C/L"), "transform:rotation".into())),
                time: bae_model::Time(7),
            },
            PointerAt::Property {
                path: path("/C/L/fx"),
                attr: "param_1".into(),
            },
            PointerAt::Control {
                panel: "effect_controls".into(),
                control: "Blurriness".into(),
            },
        ];
        for at in &places {
            assert_eq!(place_of(&wire_of(at, None)).as_ref(), Some(at));
        }
        let agent = |at: PointerAt, id: &str| bae_ui::pointers::Pointer {
            id: id.into(),
            name: "claude".into(),
            color: Color32::WHITE,
            kind: bae_ui::pointers::PointerKind::Agent,
            at,
            doing: None,
        };
        let peer = PeerPresence {
            client: ClientId::new("alice").unwrap(),
            state: PresenceState {
                agents: agents_of(&[
                    agent(places[0].clone(), "agent:claude"),
                    agent(places[3].clone(), "agent:claude#row"),
                ]),
                ..Default::default()
            },
        };
        let shown = pointers_of(&[peer], &bae_sync::Line::Main);
        assert_eq!(shown.len(), 2);
        assert_ne!(shown[0].id, shown[1].id);
        assert_eq!(shown[1].at, places[3]);
    }

    /// An agent's pointer stays a moment on each thing it changes: a burst
    /// of calls shows at that pace (the latest wins), and the pointer goes a
    /// few seconds after the last call.
    #[test]
    fn agent_pointers_dwell_and_go() {
        use bae_ui::pointers::{Pointer, PointerAt, PointerKind};
        let at = |x: f64| Pointer {
            id: "agent:claude".into(),
            name: "claude".into(),
            color: Color32::WHITE,
            kind: PointerKind::Agent,
            at: PointerAt::Viewer {
                comp: "/C".parse().unwrap(),
                pos: [x, 0.0],
            },
            doing: None,
        };
        let x = |shown: &[Pointer]| match &shown[0].at {
            PointerAt::Viewer { pos, .. } => pos[0],
            other => panic!("{other:?}"),
        };
        let t = std::time::Instant::now();
        let ms = |n: u64| t + std::time::Duration::from_millis(n);
        let mut q = AgentPointers::default();
        q.push(t, at(1.0));
        let (shown, _) = q.step(t);
        assert_eq!(x(&shown.unwrap()), 1.0);
        // Three more calls within the dwell: the last one, once it is due.
        q.push(ms(50), at(2.0));
        q.push(ms(60), at(3.0));
        q.push(ms(70), at(4.0));
        let (shown, next) = q.step(ms(80));
        assert!(shown.is_none());
        assert_eq!(next, Some(t + AGENT_POINTER_DWELL));
        let (shown, _) = q.step(t + AGENT_POINTER_DWELL);
        assert_eq!(x(&shown.unwrap()), 4.0);
        // Gone after the agent stops.
        let (shown, _) = q.step(ms(70) + AGENT_POINTER_IDLE);
        assert_eq!(shown, Some(Vec::new()));
        assert_eq!(q.step(ms(70) + AGENT_POINTER_IDLE * 2), (None, None));
    }

    /// A collaborator's agents show with their pointers, on the same line.
    #[test]
    fn a_collaborators_agents_come_with_their_presence() {
        let comp: PrimPath = "/C".parse().unwrap();
        let mine = vec![bae_ui::pointers::Pointer {
            id: "agent:claude".into(),
            name: "claude".into(),
            color: Color32::from_rgb(1, 2, 3),
            kind: bae_ui::pointers::PointerKind::Agent,
            at: bae_ui::pointers::PointerAt::Viewer {
                comp: comp.clone(),
                pos: [5.0, 6.0],
            },
            doing: Some("Set Value · Position".into()),
        }];
        let peer = PeerPresence {
            client: ClientId::new("alice").unwrap(),
            state: PresenceState {
                name: "Alice".into(),
                agents: agents_of(&mine),
                ..Default::default()
            },
        };
        let shown = pointers_of(std::slice::from_ref(&peer), &bae_sync::Line::Main);
        assert_eq!(shown.len(), 1);
        assert_eq!(shown[0].id, "alice/claude#viewer");
        assert_eq!(shown[0].kind, bae_ui::pointers::PointerKind::Agent);
        assert_eq!(shown[0].at, mine[0].at);
        assert_eq!(shown[0].doing, mine[0].doing);
        assert_eq!(shown[0].color, Color32::from_rgb(1, 2, 3));
        let other = bae_sync::Line::Branch(bae_sync::BranchId::parse("b1").unwrap());
        assert!(pointers_of(&[peer], &other).is_empty());
    }

    /// A BAE project is edited together, an AE project alone; the line is
    /// connected, reconnecting or read-only.
    #[test]
    fn a_project_folder_is_a_team_project_and_says_how_it_is_connected() {
        assert!(is_team_project(Path::new("/Volumes/NAS/Film.bae")));
        assert!(is_team_project(Path::new("/Volumes/NAS/Film.baez")));
        assert!(!is_team_project(Path::new("/Volumes/NAS/Film.aep")));
        let line = |state, access| folder_line(&status(state, access), true).0;
        assert_eq!(line(online(), Access::Write), "Online");
        assert_eq!(line(online(), Access::Read), "Read-only");
        let offline = ConnectionState::Offline {
            retry_in: Duration::from_secs(3),
            error: "gone".into(),
        };
        assert_eq!(line(offline, Access::Write), "Reconnecting…");
        let mut s = status(online(), Access::Write);
        s.peers = 2;
        assert_eq!(folder_line(&s, true).0, "Online · 2 others");
        assert_eq!(folder_line(&s, false).0, "Online");
    }

    fn has(doc: &Document, path: &str) -> bool {
        doc.stage().prim(&path.parse().unwrap()).is_some()
    }

    fn online_doc(doc: &Document) -> bool {
        doc.sharing()
            .and_then(|s| s.connection())
            .is_some_and(|c| c.is_online())
    }

    fn pump_both(a: &mut Document, b: &mut Document, done: impl Fn(&Document, &Document) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(60);
        while !done(a, b) {
            assert!(Instant::now() < deadline, "the two did not get there");
            a.pump_sync();
            b.pump_sync();
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    /// Two people open the same project folder (one saved before anything
    /// was shared): nothing to share or join, they edit it together. The
    /// folder gone for a while (a NAS away) and back: what was done
    /// meanwhile arrives.
    #[test]
    fn opening_the_same_project_folder_is_editing_it_together() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("Film.bae");
        let wake: Arc<dyn Fn() + Send + Sync> = Arc::new(|| {});
        let mut first = Document::new(None);
        create(&mut first, "/Comp1");
        first.save_as_folder(&path).unwrap();
        assert!(!was_shared(&path), "an old project folder");
        let mut alice = Document::new(None);
        alice.open(&path).unwrap();
        assert!(join_team(&mut alice, ClientId::new("alice").unwrap(), wake.clone()).unwrap());
        let mut bob = Document::new(None);
        bob.open(&path).unwrap();
        assert!(join_team(&mut bob, ClientId::new("bob").unwrap(), wake.clone()).unwrap());
        // Already linked: nothing more.
        assert!(!join_team(&mut bob, ClientId::new("bob").unwrap(), wake.clone()).unwrap());
        pump_both(&mut alice, &mut bob, |a, b| online_doc(a) && online_doc(b));
        assert!(was_shared(&path), "upgraded on opening");
        create(&mut alice, "/FromAlice");
        pump_both(&mut alice, &mut bob, |_, b| has(b, "/FromAlice"));

        // The folder away (a NAS unmounted), Bob edits; back: Alice gets
        // it. (Unix: Windows does not let a folder with an open lock file
        // be moved away.)
        if cfg!(unix) {
            let away = dir.path().join("Away.bae");
            std::fs::rename(&path, &away).unwrap();
            pump_both(&mut alice, &mut bob, |_, b| !online_doc(b));
            create(&mut bob, "/WhileAway");
            std::fs::rename(&away, &path).unwrap();
            pump_both(&mut alice, &mut bob, |a, b| {
                online_doc(a) && online_doc(b) && has(a, "/WhileAway")
            });
        }

        for doc in [&mut alice, &mut bob] {
            doc.stop_sharing();
        }
    }

    /// Two people open the same .baez: they edit it together through the
    /// hidden folder next to it. One saves, then the other: the package has
    /// both sides. Another project may not take its place. Its team folder
    /// deleted while it is open: it comes back, with the edits since;
    /// deleted while closed: it opens as last saved and is edited together
    /// again.
    #[test]
    fn opening_the_same_baez_is_editing_it_together() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("Film.baez");
        let team = dir.path().join(".Film.baez-team");
        let wake: Arc<dyn Fn() + Send + Sync> = Arc::new(|| {});
        let id = |name: &str| ClientId::new(name).unwrap();
        let mut first = Document::new(None);
        create(&mut first, "/Comp1");
        first.save_as(&path).unwrap();
        let mut alice = Document::new(None);
        alice.open(&path).unwrap();
        assert!(join_team(&mut alice, id("alice"), wake.clone()).unwrap());
        let mut bob = Document::new(None);
        bob.open(&path).unwrap();
        assert!(join_team(&mut bob, id("bob"), wake.clone()).unwrap());
        pump_both(&mut alice, &mut bob, |a, b| online_doc(a) && online_doc(b));
        assert!(team.join("updates").is_dir() && path.is_file());
        create(&mut alice, "/FromAlice");
        create(&mut bob, "/FromBob");
        pump_both(&mut alice, &mut bob, |a, b| {
            has(a, "/FromBob") && has(b, "/FromAlice")
        });

        alice.save().unwrap();
        bob.save().unwrap();
        let mut saved = Document::new(None);
        saved.open(&path).unwrap();
        assert!(has(&saved, "/FromAlice") && has(&saved, "/FromBob"));
        assert!(others_edit(&path));
        assert!(alice.sharing().is_some(), "a save in place stays linked");

        // The team folder deleted while open (Unix: Windows does not let a
        // folder with an open lock file go).
        if cfg!(unix) {
            // The links may be writing into it meanwhile.
            let deadline = Instant::now() + Duration::from_secs(10);
            while let Err(error) = std::fs::remove_dir_all(&team) {
                assert!(Instant::now() < deadline, "{error}");
                std::thread::sleep(Duration::from_millis(20));
            }
            pump_both(&mut alice, &mut bob, |a, _| !online_doc(a));
            create(&mut alice, "/AfterTheFolder");
            assert!(alice.is_dirty(), "nobody has it yet");
            pump_both(&mut alice, &mut bob, |a, b| {
                has(b, "/AfterTheFolder") && !a.is_dirty()
            });
        }
        alice.stop_sharing();
        bob.stop_sharing();

        let _ = std::fs::remove_dir_all(&team);
        let mut carol = Document::new(None);
        carol.open(&path).unwrap();
        assert!(has(&carol, "/FromAlice") && has(&carol, "/FromBob"));
        assert!(join_team(&mut carol, id("carol"), wake).unwrap());
        let deadline = Instant::now() + Duration::from_secs(60);
        while !online_doc(&carol) {
            assert!(Instant::now() < deadline, "carol never got online");
            carol.pump_sync();
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(team.join("updates").is_dir());
        carol.stop_sharing();
    }

    /// On a hub too old for branches, an online, editable link says so
    /// after its own line, in amber; offline, failed and read-only links
    /// keep their own line.
    #[test]
    fn the_toolbar_says_when_branches_do_not_reach_the_hub() {
        let mut s = status(online(), Access::Write);
        assert_eq!(
            status_line(&s, true),
            ("Shared · branches not synced".to_owned(), AMBER)
        );
        s.peers = 2;
        assert_eq!(
            status_line(&s, true).0,
            "Shared · 2 online · branches not synced"
        );
        s.unsynced = true;
        assert_eq!(status_line(&s, true).0, "Syncing… · branches not synced");
        let read_only = status(online(), Access::Read);
        assert_eq!(
            status_line(&read_only, true),
            ("Shared (read-only)".to_owned(), AMBER)
        );
        let offline = status(
            ConnectionState::Offline {
                retry_in: Duration::from_secs(3),
                error: "gone".into(),
            },
            Access::Write,
        );
        assert_eq!(
            status_line(&offline, true),
            ("The hub cannot be reached, retrying in 3 s".to_owned(), RED)
        );
        let mut current = status(online(), Access::Write);
        current.branches_withheld = false;
        assert_eq!(status_line(&current, true), ("Shared".to_owned(), GREEN));
    }

    #[test]
    fn the_same_file_notices_have_chinese() {
        crate::i18n::register_tables();
        for s in [SAME_FILES_LAYER, NOT_LOADED_LAYERS] {
            assert!(bae_ui::i18n::has_translation(s), "{s}");
        }
    }

    #[test]
    fn the_old_hub_texts_have_chinese() {
        crate::i18n::register_tables();
        for s in [BRANCHES_NOT_SYNCED, OLD_HUB_BRANCHES, OLD_HUB_NEW_BRANCH] {
            assert!(bae_ui::i18n::has_translation(s), "{s}");
        }
    }

    /// A hub that speaks protocol 1 (a v0.1.x hub): it says hello with that
    /// protocol, takes what it is sent and records the documents it got
    /// data of. It stops when the returned sender is dropped.
    fn old_hub() -> (String, Arc<Mutex<Vec<DocKey>>>, mpsc::Sender<()>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap().to_string();
        let got = Arc::new(Mutex::new(Vec::new()));
        let (stop, stopped) = mpsc::channel::<()>();
        let docs = got.clone();
        std::thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            let mut link = HubTransport::accept_granting(
                stream,
                None,
                HubLimits::default(),
                bae_sync::Access::Write,
            )
            .unwrap();
            let mut said = false;
            while matches!(stopped.try_recv(), Err(mpsc::TryRecvError::Empty)) {
                match link.recv() {
                    Ok(Some(Message::Hello { .. })) if !said => {
                        said = true;
                        link.send(Message::Hello {
                            protocol: 1,
                            client: ClientId::new("old-hub").unwrap(),
                            versions: Vec::new(),
                            seq: 1,
                            ack: None,
                        })
                        .unwrap();
                    }
                    Ok(Some(msg)) => docs.lock().unwrap().extend(msg.doc().cloned()),
                    Ok(None) => std::thread::sleep(Duration::from_millis(2)),
                    Err(_) => return,
                }
            }
        });
        (addr, got, stop)
    }

    fn link_status(doc: &Document) -> ConnectionStatus {
        doc.sharing()
            .and_then(|s| s.connection())
            .map(bae_sync::Connection::status)
            .expect("linked")
    }

    fn pump_until(doc: &mut Document, what: &str, done: impl Fn(&Document) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(60);
        while !done(doc) {
            assert!(Instant::now() < deadline, "never got there: {what}");
            doc.pump_sync();
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    fn create(doc: &mut Document, path: &str) {
        let inv = Invocation::with_params(
            "prim.create",
            serde_json::json!({ "path": path, "prim_type": "Comp" }),
        );
        assert!(matches!(doc.run(&inv), Outcome::Changed), "{path}");
    }

    fn new_branch(name: &str) -> Invocation {
        Invocation::with_params(
            bae_ui_collab::ids::CREATE_BRANCH,
            serde_json::json!({ "name": name, "note": "" }),
        )
    }

    /// Joined to a hub that speaks protocol 1, New Branch asks first, even
    /// before the first branch (the status cannot say so yet), and goes on
    /// once answered. Then the toolbar says the branches do not reach the
    /// hub (also once the branch is edited and stays unsynced), the popup
    /// explains, and the hub never gets a branch document.
    #[test]
    fn an_old_hub_is_told_and_asks_before_a_new_branch() {
        let (addr, got, _stop) = old_hub();
        let mut doc = Document::new(None);
        create(&mut doc, "/Comp1");
        doc.share_hub(
            &addr,
            "film",
            None,
            ClientId::new("alice").unwrap(),
            Arc::new(|| {}),
        );
        pump_until(&mut doc, "online and synced", |d| {
            let s = link_status(d);
            matches!(s.state, ConnectionState::Online { .. }) && !s.unsynced
        });
        let s = link_status(&doc);
        assert!(!s.branches_withheld, "no branch yet");
        assert_eq!(status_line(&s, true).0, "Shared");

        let inv = new_branch("Client");
        let question = before_new_branch(&doc, &inv).expect("asked first");
        assert_eq!(question.alert.message, OLD_HUB_NEW_BRANCH);
        assert!(question.then[1].is_none(), "Cancel does nothing");
        let again = question.then[0].clone().expect("Continue goes on");
        assert!(before_new_branch(&doc, &again).is_none(), "asked once");
        run_version(&mut doc, &again).unwrap();
        pump_until(&mut doc, "the branch withheld", |d| {
            link_status(d).branches_withheld
        });
        let s = link_status(&doc);
        assert_eq!(status_line(&s, true).0, "Shared · branches not synced");

        // Edited, the branch stays unsynced: its edits are only here.
        create(&mut doc, "/OnTheBranch");
        pump_until(&mut doc, "the edit counted", |d| link_status(d).unsynced);
        assert_eq!(
            status_line(&link_status(&doc), true).0,
            "Syncing… · branches not synced"
        );
        assert!(
            !got.lock().unwrap().iter().any(DocKey::is_branch),
            "a branch reached the old hub"
        );
        doc.stop_sharing();
    }

    /// A current hub gets branches: New Branch asks nothing.
    #[test]
    fn a_current_hub_asks_nothing_before_a_new_branch() {
        let data = tempfile::tempdir().unwrap();
        let mut config = bae_hub::HubConfig::new(data.path());
        config.listen = std::net::SocketAddr::from(([127, 0, 0, 1], 0));
        config.anonymous = bae_hub::Anonymous::Write;
        let hub = bae_hub::start(config).unwrap();
        let mut doc = Document::new(None);
        create(&mut doc, "/Comp1");
        doc.share_hub(
            &hub.local_addr().to_string(),
            "film",
            None,
            ClientId::new("alice").unwrap(),
            Arc::new(|| {}),
        );
        pump_until(&mut doc, "online", |d| {
            matches!(link_status(d).state, ConnectionState::Online { .. })
        });
        assert!(before_new_branch(&doc, &new_branch("Client")).is_none());
        doc.stop_sharing();
        hub.shutdown();
    }

    /// Starting to change a property someone else is changing: told once,
    /// with their name, the layer and the property; not again while they
    /// keep at it; again once they stopped and started over. Nothing else
    /// happens (the edit is not blocked).
    #[test]
    fn starting_to_edit_what_someone_else_edits_is_told_once() {
        let mut stage = bae_model::Stage::new();
        let reg = bae_model::CommandRegistry::with_builtins();
        let me = bae_model::AuthorId::new("user:alex").unwrap();
        for (path, ty) in [
            ("/Comp1", "Comp"),
            ("/Comp1/layers", "Folder"),
            ("/Comp1/layers/Shape", "Layer"),
        ] {
            reg.execute(
                &mut stage,
                &me,
                "prim.create",
                serde_json::json!({"path": path, "prim_type": ty}),
            )
            .unwrap();
        }
        reg.execute(
            &mut stage,
            &me,
            "attr.set",
            serde_json::json!({"path": "/Comp1/layers/Shape", "attr": "name",
                "value": {"type": "string", "value": "Shape Layer 1"}}),
        )
        .unwrap();
        let layer: PrimPath = "/Comp1/layers/Shape".parse().unwrap();
        let position = "transform:position";
        let mine = [PropertyRef {
            path: layer.clone(),
            attr: position.into(),
        }];
        let xiaolin = |editing: bool| Collaborator {
            id: "p1".into(),
            name: "小林".into(),
            editing: if editing {
                vec![(layer.clone(), position.to_owned())]
            } else {
                Vec::new()
            },
            ..Default::default()
        };
        let mut told = EditingTold::default();
        let first = editing_notice(&stage, &mine, &[xiaolin(true)], &mut told);
        assert_eq!(
            first.as_deref(),
            Some("小林 is editing Shape Layer 1 ▸ Position")
        );
        assert_eq!(
            editing_notice(&stage, &mine, &[xiaolin(true)], &mut told),
            None
        );
        // Not changing anything this user changes: nothing.
        assert_eq!(
            editing_notice(&stage, &[], &[xiaolin(true)], &mut told),
            None
        );
        // They stopped, then started again.
        assert_eq!(
            editing_notice(&stage, &mine, &[xiaolin(false)], &mut told),
            None
        );
        assert!(editing_notice(&stage, &mine, &[xiaolin(true)], &mut told).is_some());
    }
}
