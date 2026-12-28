//! Files from Finder or the Explorer let go over the timeline: they come into the project, and
//! from there onto the tracks, where they were let go. One step back takes both away.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use bae_edit::query::TrackKind;
use bae_edit::{Guest, Timeline, nearest_frame};
use bae_model::{AssetFile, PrimPath, PrimType, Stage, Time, UNDO_GROUP, UndoGroup};
use bae_ui::PanelContext;
use bae_ui::theme::color as colors;
use egui::{Pos2, Rect, Stroke, StrokeKind, Ui, pos2};
use serde_json::json;

use super::drag::{Drag, Grip, Held};
use super::scale::{Rows, Scale};
use super::{STICKS, TimelinePanel, pair};
use crate::project;
use crate::session::EditSession;

/// Files that are read on another thread: what comes of them has a place already.
pub(super) struct Awaited {
    files: Vec<PathBuf>,
    /// The footage there was before.
    known: HashSet<PrimPath>,
    /// `None`: no sequence is open, they make one.
    to: Option<Spot>,
    group: UndoGroup,
    revision: u64,
}

/// Where on the tracks.
#[derive(Clone, Debug, PartialEq)]
struct Spot {
    sequence: PrimPath,
    at: Time,
    onto: [Option<PrimPath>; 2],
    fresh: Option<TrackKind>,
    insert: bool,
}

/// Files that are held over the window, or let go in this frame.
struct Outside {
    at: Pos2,
    files: Vec<PathBuf>,
}

impl Outside {
    fn of(ui: &Ui, area: Rect) -> Option<Self> {
        let (held, files, at) = ui.input(|i| {
            let files = i.raw.dropped_files.iter();
            let files: Vec<_> = files.map(|f| f.path().to_path_buf()).collect();
            (
                !i.raw.hovered_files.is_empty(),
                files,
                i.pointer.latest_pos(),
            )
        });
        let at = at.filter(|at| (held || !files.is_empty()) && area.contains(*at))?;
        ui.rect_contains_pointer(area)
            .then_some(Outside { at, files })
    }
}

fn footage(stage: &Stage) -> HashSet<PrimPath> {
    stage.prims_of(&PrimType::ASSET).iter().cloned().collect()
}

/// Which of the files that were let go something came of: itself, a folder it is in, or a
/// picture with a number beside it.
fn came_of(stage: &Stage, item: &PrimPath, files: &[PathBuf]) -> Option<usize> {
    let file = AssetFile::from_prim(&stage.prim(item)?)?;
    let file = bae_model::asset::known(&file.original);
    let file: &Path = Path::new(&*file);
    let is = |f: &PathBuf| file.starts_with(f);
    let beside = |f: &PathBuf| file.parent().is_some() && file.parent() == f.parent();
    files
        .iter()
        .position(is)
        .or_else(|| files.iter().position(beside))
}

impl TimelinePanel {
    /// They are held over the tracks: where they would go, and there they go when they are let
    /// go. How long they are nobody knows before they are read.
    pub(super) fn files_over(
        &mut self,
        ui: &Ui,
        cx: &mut PanelContext<'_>,
        session: &EditSession,
        t: &Timeline,
        (scale, rows): (&Scale, &Rows),
    ) {
        let Some(outside) = Outside::of(ui, scale.area) else {
            return;
        };
        let at = outside.at;
        let Some(row) = rows.nearest(at.y, |_| true) else {
            return;
        };
        let mut time = scale.time(at.x).max(Time::ZERO);
        if session.snap {
            // (Their beginning alone sticks to something.)
            let grip = Grip::new(Drag::Guests(Vec::new()), at, t);
            time = grip.snapped(session.playhead(), time, scale.long(STICKS)).0;
        }
        let time = nearest_frame(t.sequence.frame_rate, time);
        let fresh = rows.beyond(at.y);
        let line = Stroke::new(2.0, colors::ACCENT);
        let x = scale.x(time);
        let p = ui.painter_at(scale.area);
        let y = match fresh {
            Some(_) => egui::Rangef::new(at.y - 8.0, at.y + 8.0),
            None => row.rect.y_range(),
        };
        p.line_segment([pos2(x, y.min), pos2(x, y.max)], line);
        p.rect_stroke(
            Rect::from_x_y_ranges(x..=scale.area.right(), y).shrink(1.0),
            0.0,
            Stroke::new(1.0, colors::ACCENT),
            StrokeKind::Inside,
        );
        let onto = pair(t, row.track).map(|i| Some(t.tracks[i?].info.path.clone()));
        let spot = Spot {
            sequence: t.sequence.path.clone(),
            at: time,
            onto,
            fresh: fresh.map(|half| [TrackKind::Video, TrackKind::Audio][half]),
            insert: session.habits.held.insert.on(ui.input(|i| i.modifiers)),
        };
        self.take_files(cx, session, outside.files, Some(spot));
    }

    /// The same while no sequence is open.
    pub(super) fn files_first(
        &mut self,
        ui: &Ui,
        cx: &mut PanelContext<'_>,
        session: &EditSession,
        whole: Rect,
    ) {
        if let Some(outside) = Outside::of(ui, whole) {
            let line = Stroke::new(2.0, colors::ACCENT);
            let inside = StrokeKind::Inside;
            ui.painter()
                .rect_stroke(whole.shrink(1.0), 0.0, line, inside);
            self.take_files(cx, session, outside.files, None);
        }
    }

    fn take_files(
        &mut self,
        cx: &mut PanelContext<'_>,
        session: &EditSession,
        files: Vec<PathBuf>,
        to: Option<Spot>,
    ) {
        let files = project::not_footage(cx, session.active.as_ref(), files);
        let group = UndoGroup::new();
        if !files.is_empty() && project::read(cx, session.habits, files.clone(), group) {
            self.awaited = Some(Awaited {
                files,
                known: footage(cx.stage),
                to,
                group,
                revision: cx.stage.revision(),
            });
        }
    }

    /// They have been read: now they are clips.
    pub(super) fn files_came(&mut self, cx: &mut PanelContext<'_>, session: &EditSession) {
        let stage = cx.stage;
        let Some(awaited) = &mut self.awaited else {
            return;
        };
        if std::mem::replace(&mut awaited.revision, stage.revision()) == stage.revision() {
            return;
        }
        let new = footage(stage);
        let new = new.difference(&awaited.known);
        let new = new.filter_map(|i| Some((came_of(stage, i, &awaited.files)?, i)));
        let mut new: Vec<_> = new.collect();
        if new.is_empty() {
            return;
        }
        new.sort();
        let (to, group) = (awaited.to.clone(), awaited.group);
        let items = new.into_iter().map(|(_, i)| i);
        let done = match to {
            None => {
                let own = items.filter(|i| bae_edit::query::source(stage, i).is_some());
                let own: Vec<_> = own.map(|i| json!({ "source": i })).collect();
                let params = json!({ "items": own });
                (!own.is_empty()).then_some(("sequence.from_items", params))
            }
            Some(spot) => {
                let open = session
                    .timeline()
                    .filter(|t| t.sequence.path == spot.sequence);
                let read = || Timeline::read(stage, &spot.sequence).map(std::sync::Arc::new);
                let t = open.cloned().or_else(read);
                let rate = t.as_ref().map(|t| t.sequence.frame_rate);
                let rate = rate.unwrap_or(bae_model::FrameRate::FPS_25);
                let all = items.filter_map(|i| {
                    let ends = session.prefs.ends(stage, i, (None, None), rate);
                    Guest::of(stage, &spot.sequence, i, ends)
                });
                t.and_then(|t| placed(&t, all.collect(), &spot))
            }
        };
        self.awaited = None;
        if let Some((id, mut params)) = done {
            params[UNDO_GROUP] = json!(group);
            cx.invoke_with(id, session.along(params));
        }
    }
}

fn placed(t: &Timeline, all: Vec<Guest>, spot: &Spot) -> Option<(&'static str, serde_json::Value)> {
    let has = [all.iter().any(|g| g.picture), all.iter().any(|g| g.sound)];
    let track = |path: &PrimPath| t.tracks.iter().position(|t| t.info.path == *path);
    let own = spot.onto.each_ref().map(|p| track(p.as_ref()?));
    let mut onto = [own[0].filter(|_| has[0]), own[1].filter(|_| has[1])];
    // (What has no sound needs no new track for one.)
    let half = |kind: &TrackKind| usize::from(*kind == TrackKind::Audio);
    let fresh = spot.fresh.filter(|kind| has[half(kind)]);
    if let Some(kind) = &fresh {
        onto[half(kind)] = Some(t.tracks.len());
    }
    let held = Held {
        by: spot.at,
        onto,
        fresh,
        insert: spot.insert,
        ..Held::default()
    };
    Drag::Guests(all).command(t, held)
}
