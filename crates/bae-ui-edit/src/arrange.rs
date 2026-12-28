//! Layers of graphics beside each other and over each other, and which of them is selected.
//! (Which way "next" goes was not measured: it is what is over this one.)

use bae_edit::Timeline;
use bae_edit::query::Clip;
use bae_model::{PrimPath, Stage};
use bae_motion::graphics::is_graphic;
use bae_ui::PanelContext;
use bae_ui_panels::arrange::{Bounds, Edge, align_offsets, distribute_offsets, space_offsets};
use serde_json::{Value as Json, json};

use crate::monitor::handles::{self, Change, Thing};
use crate::session::EditSession;

pub(crate) const ARRANGE: &str = "edit.arrange";

fn edge(said: &str) -> Option<Edge> {
    Some(match said {
        "left" => Edge::Left,
        "center" => Edge::HCenter,
        "right" => Edge::Right,
        "top" => Edge::Top,
        "middle" => Edge::VCenter,
        "bottom" => Edge::Bottom,
        _ => return None,
    })
}

pub(crate) fn run(session: &mut EditSession, cx: &mut PanelContext<'_>, params: &Json) {
    let word = |key: &str| params[key].as_str().unwrap_or_default();
    let Some(t) = session.timeline().cloned() else {
        return;
    };
    let done = match word("what") {
        "order" => order(session, cx, &t, word("to")),
        "layer" => next_layer(session, cx, &t, word("to") == "previous"),
        "graphic" => next_graphic(session, cx, &t, word("to") == "previous"),
        what => {
            let own = (
                what,
                word("to"),
                edge(word("edge")).unwrap_or(Edge::HCenter),
            );
            put(session, cx, &t, own)
        }
    };
    if let Err(why) = done {
        cx.notice(why);
    }
}

/// Aligns what is selected (`to` the frame, each or as one `group`, or the `selection`: without a
/// word one to the frame and several to each other), or spreads it evenly.
fn put(
    session: &mut EditSession,
    cx: &mut PanelContext<'_>,
    t: &Timeline,
    (what, to, edge): (&str, &str, Edge),
) -> Result<(), &'static str> {
    let all = handles::now(cx.stage, session, t);
    let mut own = handles::chosen(session, &all);
    if own.is_empty() {
        own = all.iter().filter(|t| t.is_selected(session)).collect();
    }
    if own.is_empty() {
        return Err("Nothing that is selected is in the picture.");
    }
    let bounds: Vec<Bounds> = own.iter().map(|t| t.bounds()).collect();
    let [wide, high] = t.sequence.size.map(f64::from);
    let frame = Some((wide, high));
    let to = match (to, own.len()) {
        ("", 1) => "frame",
        ("", _) => "selection",
        (to, _) => to,
    };
    let by = match (what, to) {
        ("distribute" | "space", _) if own.len() < 3 => {
            return Err("Select three layers or more to distribute them.");
        }
        ("distribute", _) => distribute_offsets(&bounds, edge),
        ("space", _) => space_offsets(&bounds, edge.horizontal()),
        (_, "selection") if own.len() < 2 => {
            return Err("Select two layers or more to align them to each other.");
        }
        (_, "selection") => align_offsets(&bounds, edge, None),
        (_, "group") => {
            let whole = Bounds::all(&bounds);
            let by = whole.map_or(Vec::new(), |b| align_offsets(&[b], edge, frame));
            vec![by.first().copied().unwrap_or_default(); own.len()]
        }
        _ => align_offsets(&bounds, edge, frame),
    };
    let moves = |(thing, by): (&&Thing, _)| thing.moved(by);
    let far = own.iter().zip(by).filter(|(_, by)| by.length() > 1e-6);
    let changes: Vec<Change> = far.filter_map(moves).collect();
    if let Some((id, params)) = handles::written(&changes) {
        cx.invoke_with(id, params);
    }
    Ok(())
}

/// The graphic that is selected: its layers from the top to the bottom.
fn layers(
    stage: &Stage,
    session: &EditSession,
    t: &Timeline,
) -> Result<Vec<PrimPath>, &'static str> {
    let own = session.selected.iter().filter_map(|c| t.clip(c));
    let mut own = own.filter_map(|(_, c)| graphic_of(stage, c));
    let comp = own.next().ok_or("Select a graphic first.")?;
    Ok(stage.children(&bae_motion::query::layers_folder(comp)))
}

fn graphic_of<'c>(stage: &Stage, clip: &'c Clip) -> Option<&'c PrimPath> {
    clip.source.as_ref().filter(|s| is_graphic(stage, s))
}

/// Over or under the others.
fn order(
    session: &EditSession,
    cx: &mut PanelContext<'_>,
    t: &Timeline,
    to: &str,
) -> Result<(), &'static str> {
    let all = layers(cx.stage, session, t)?;
    let own = |l: &&PrimPath| session.layers.contains(l);
    let mut own: Vec<&PrimPath> = all.iter().filter(own).collect();
    if own.is_empty() {
        own.extend(all.first());
    }
    let Some(first) = own.first().and_then(|l| all.iter().position(|a| a == *l)) else {
        return Ok(());
    };
    let index = match to {
        "front" => 0,
        "back" => all.len(),
        "forward" => first.saturating_sub(1),
        _ => first + 1,
    };
    cx.invoke_with("layer.reorder", json!({"layers": own, "index": index}));
    Ok(())
}

/// The layer over the one that is selected, or under it (`back`); from the last one on to the
/// first.
fn next_layer(
    session: &mut EditSession,
    cx: &PanelContext<'_>,
    t: &Timeline,
    back: bool,
) -> Result<(), &'static str> {
    let all = layers(cx.stage, session, t)?;
    let now = session.layers.last();
    let now = now.and_then(|l| all.iter().position(|a| a == l));
    let step = if back { 1 } else { all.len().max(1) - 1 };
    let to = now.map_or(0, |i| (i + step) % all.len().max(1));
    session.layers = all.get(to).cloned().into_iter().collect();
    Ok(())
}

/// The graphic that begins after the one that is selected, or before it.
fn next_graphic(
    session: &mut EditSession,
    cx: &PanelContext<'_>,
    t: &Timeline,
    back: bool,
) -> Result<(), &'static str> {
    let all = t.clips().filter(|(_, c)| graphic_of(cx.stage, c).is_some());
    let mut all: Vec<_> = all
        .map(|(track, c)| (c.place.start(), track, &c.path))
        .collect();
    all.sort_unstable();
    let now = session.playhead();
    let own = |(_, _, path): &(_, _, &PrimPath)| session.selected.contains(*path);
    let to = match (all.iter().position(own), back) {
        (Some(i), true) => i.checked_sub(1),
        (Some(i), false) => Some(i + 1),
        (None, true) => all.iter().rposition(|(at, ..)| *at < now),
        (None, false) => all.iter().position(|(at, ..)| *at >= now),
    };
    let Some((at, _, path)) = to.and_then(|i| all.get(i)) else {
        return Err("There is no other graphic there.");
    };
    session.pick_fade(None);
    session.select(path, false, false);
    session.layers.clear();
    session.go_to(*at);
    Ok(())
}
