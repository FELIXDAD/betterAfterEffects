//! What keys, menus and buttons of the workspace do that is no command of `bae-edit`: the
//! tool, the playhead, the selection, how the timeline is looked at; and the commands on
//! what is selected.

use bae_app::AppBuilder;
use bae_model::Time;
use bae_ui::{ActionInfo, Binding, CommandVariant, Invocation, PanelContext};
use serde_json::{Value, json};

use crate::session::{SharedEdit, Tool};
use crate::timeline::{fit, zoom};

const TOOL: &str = "edit.tool";
const GO: &str = "edit.go";
const STEP: &str = "edit.step";
const ZOOM_IN: &str = "edit.zoom_in";
const ZOOM_OUT: &str = "edit.zoom_out";
const ZOOM_FIT: &str = "edit.zoom_fit";
const SNAP: &str = "edit.snap";
const SELECT_ALL: &str = "edit.select_all";
const DESELECT: &str = "edit.deselect_all";
const SELECT_HERE: &str = "edit.select_at_playhead";
const CLEAR: &str = "edit.clear";
const RIPPLE_DELETE: &str = "edit.ripple_delete";
const ADD_EDIT: &str = "edit.add_edit";
const LINK: &str = "edit.link";
const NUDGE: &str = "edit.nudge";
const NEST: &str = "edit.nest";

/// What `edit.*` says of itself, for the shortcut window.
const ACTIONS: &[(&str, &str)] = &[
    (TOOL, "Tool"),
    (GO, "Go to"),
    (STEP, "Step"),
    (ZOOM_IN, "Zoom In"),
    (ZOOM_OUT, "Zoom Out"),
    (ZOOM_FIT, "Zoom to Sequence"),
    (SNAP, "Snap in Timeline"),
    (SELECT_ALL, "Select All"),
    (DESELECT, "Deselect All"),
    (SELECT_HERE, "Select Clip at Playhead"),
    (CLEAR, "Clear"),
    (RIPPLE_DELETE, "Ripple Delete"),
    (ADD_EDIT, "Add Edit"),
    (LINK, "Link"),
    (NUDGE, "Nudge Clip Selection"),
    (NEST, "Nest..."),
];

/// Of the actions that do several things: which, and what that is called.
fn variants() -> Vec<(&'static str, Value, &'static str)> {
    let mut out: Vec<_> = Tool::ALL
        .into_iter()
        .map(|t| (TOOL, json!({"tool": t.id()}), t.title()))
        .collect();
    out.extend([
        (GO, json!({"to": "start"}), "Go to Sequence Start"),
        (GO, json!({"to": "end"}), "Go to Sequence End"),
        (GO, json!({"to": "previous"}), "Go to Previous Edit Point"),
        (GO, json!({"to": "next"}), "Go to Next Edit Point"),
        (STEP, json!({"frames": -1}), "Step Back 1 Frame"),
        (STEP, json!({"frames": 1}), "Step Forward 1 Frame"),
        (STEP, json!({"frames": -5}), "Step Back Five Frames"),
        (STEP, json!({"frames": 5}), "Step Forward Five Frames"),
        (ADD_EDIT, json!({"all": true}), "Add Edit to All Tracks"),
        (
            NUDGE,
            json!({"frames": -1}),
            "Nudge Clip Selection Left One Frame",
        ),
        (
            NUDGE,
            json!({"frames": 1}),
            "Nudge Clip Selection Right One Frame",
        ),
        (
            NUDGE,
            json!({"frames": -5}),
            "Nudge Clip Selection Left Five Frames",
        ),
        (
            NUDGE,
            json!({"frames": 5}),
            "Nudge Clip Selection Right Five Frames",
        ),
        (NUDGE, json!({"up": 1}), "Nudge Clip Selection Up"),
        (NUDGE, json!({"up": -1}), "Nudge Clip Selection Down"),
    ]);
    out
}

/// Premiere's keys for them.
pub(crate) fn bindings() -> Vec<Binding> {
    let keys = [
        ("V", TOOL, json!({"tool": "selection"})),
        ("A", TOOL, json!({"tool": "track_select_forward"})),
        ("Shift+A", TOOL, json!({"tool": "track_select_backward"})),
        ("B", TOOL, json!({"tool": "ripple"})),
        ("N", TOOL, json!({"tool": "roll"})),
        ("C", TOOL, json!({"tool": "razor"})),
        ("Y", TOOL, json!({"tool": "slip"})),
        ("U", TOOL, json!({"tool": "slide"})),
        ("H", TOOL, json!({"tool": "hand"})),
        ("Z", TOOL, json!({"tool": "zoom"})),
        ("Home", GO, json!({"to": "start"})),
        ("End", GO, json!({"to": "end"})),
        ("Up", GO, json!({"to": "previous"})),
        ("Down", GO, json!({"to": "next"})),
        ("Left", STEP, json!({"frames": -1})),
        ("Right", STEP, json!({"frames": 1})),
        ("Shift+Left", STEP, json!({"frames": -5})),
        ("Shift+Right", STEP, json!({"frames": 5})),
        ("=", ZOOM_IN, Value::Null),
        ("-", ZOOM_OUT, Value::Null),
        ("\\", ZOOM_FIT, Value::Null),
        ("S", SNAP, Value::Null),
        ("Cmd+A", SELECT_ALL, Value::Null),
        ("Shift+Cmd+A", DESELECT, Value::Null),
        ("D", SELECT_HERE, Value::Null),
        ("Backspace", CLEAR, Value::Null),
        ("Delete", CLEAR, Value::Null),
        ("Shift+Delete", RIPPLE_DELETE, Value::Null),
        ("Alt+Backspace", RIPPLE_DELETE, Value::Null),
        ("Cmd+K", ADD_EDIT, Value::Null),
        ("Shift+Cmd+K", ADD_EDIT, json!({"all": true})),
        ("Cmd+L", LINK, Value::Null),
        ("Alt+Left", NUDGE, json!({"frames": -1})),
        ("Alt+Right", NUDGE, json!({"frames": 1})),
        ("Alt+Shift+Left", NUDGE, json!({"frames": -5})),
        ("Alt+Shift+Right", NUDGE, json!({"frames": 5})),
        ("Alt+Up", NUDGE, json!({"up": 1})),
        ("Alt+Down", NUDGE, json!({"up": -1})),
    ];
    let binding = |(chord, action, params): (&str, &str, Value)| match params {
        Value::Null => Binding::new(chord, action),
        params => Binding::new(chord, action).params(params),
    };
    keys.into_iter().map(binding).collect()
}

pub(crate) fn register(app: &mut AppBuilder) {
    let owner = app.current_owner();
    app.registry::<ActionInfo>().batch(|tx| {
        for (id, title) in ACTIONS {
            let known = tx.register(owner.clone(), *id, ActionInfo::new(*title));
            debug_assert!(known.is_ok(), "{id}");
        }
    });
    app.registry::<CommandVariant>().batch(|tx| {
        for (n, (command, params, title)) in variants().into_iter().enumerate() {
            let id = format!("{command}.{n}");
            let known = tx.register(
                owner.clone(),
                id,
                CommandVariant::new(command, params, title),
            );
            debug_assert!(known.is_ok(), "{title}");
        }
    });
}

fn queue() -> egui::Id {
    egui::Id::new("bae-ui-edit.later")
}

/// Runs a command when the panel has drawn: from where there is no context for it.
pub(crate) fn later(ctx: &egui::Context, id: &str, params: Value) {
    let one = (id.to_owned(), params);
    ctx.data_mut(|d| {
        d.get_temp_mut_or_default::<Vec<(String, Value)>>(queue())
            .push(one);
    });
}

pub(crate) fn flush(ctx: &egui::Context, cx: &mut PanelContext<'_>) {
    let all = ctx
        .data_mut(|d| std::mem::take(d.get_temp_mut_or_default::<Vec<(String, Value)>>(queue())));
    for (id, params) in all {
        cx.invoke_with(&id, params);
    }
}

/// Does `action` if it is one of these: every panel of the workspace hands them here, as
/// Premiere's keys do the same wherever one is. `false`: it is not.
pub(crate) fn run(shared: &SharedEdit, action: &Invocation, cx: &mut PanelContext<'_>) -> bool {
    if !ACTIONS.iter().any(|(id, _)| *id == action.id) {
        return false;
    }
    let mut session = shared.lock();
    session.sync(cx.stage);
    let params = &action.params;
    let word = |key: &str| params.get(key).and_then(Value::as_str);
    let number = |key: &str| params.get(key).and_then(Value::as_i64).unwrap_or(0);
    let Some(sequence) = session.active.clone() else {
        return true;
    };
    let chosen = session.chosen();
    let linked = session.linked;
    let frame = session
        .timeline()
        .map(|t| t.sequence.frame_rate.frame_duration());
    match action.id.as_str() {
        TOOL => {
            if let Some(tool) = word("tool").and_then(Tool::of) {
                session.tool = tool;
            }
        }
        GO => {
            let end = session.timeline().map(|t| t.duration());
            let to = match word("to") {
                Some("start") => Some(Time::ZERO),
                Some("end") => end,
                Some("previous") => session.next_edit(true),
                _ => session.next_edit(false),
            };
            if let Some(to) = to {
                session.go_to(to);
            }
        }
        STEP => session.step(number("frames")),
        ZOOM_IN | ZOOM_OUT => {
            let times = if action.id == ZOOM_IN { 1.5 } else { 1.0 / 1.5 };
            if let Some(view) = session.view() {
                zoom(view, times, view.playhead);
            }
        }
        ZOOM_FIT => {
            let long = session.timeline().map_or(Time::ZERO, |t| t.duration());
            if let Some(view) = session.view() {
                match view.before_fit.take() {
                    Some((scale, from)) => (view.scale, view.from) = (scale, from),
                    None => {
                        view.before_fit = Some((view.scale, view.from));
                        fit(view, long, view.wide);
                    }
                }
            }
        }
        SNAP => session.snap = !session.snap,
        SELECT_ALL => {
            let all = session.timeline().into_iter().flat_map(|t| t.clips());
            session.selected = all.map(|(_, c)| c.path.clone()).collect();
        }
        DESELECT => session.selected.clear(),
        SELECT_HERE => {
            let now = session.playhead();
            let all = session.timeline().into_iter().flat_map(|t| t.clips());
            let here = all.filter(|(_, c)| c.place.contains(now));
            session.selected = here.map(|(_, c)| c.path.clone()).collect();
        }
        CLEAR | RIPPLE_DELETE if chosen.is_empty() => cx.notice("No clip is selected."),
        CLEAR | RIPPLE_DELETE => {
            let ripple = action.id == RIPPLE_DELETE;
            let params = json!({"clips": chosen, "ripple": ripple, "linked": linked});
            cx.invoke_with("clip.delete", params);
        }
        ADD_EDIT => {
            // Of what is selected, else of all there is.
            let at = session.playhead();
            let mut params = json!({"sequence": sequence, "at": at, "linked": linked});
            let every = action.params.get("all").and_then(Value::as_bool);
            if every != Some(true) && !chosen.is_empty() {
                let tracks: std::collections::BTreeSet<_> =
                    chosen.iter().filter_map(|c| c.parent()).collect();
                params["tracks"] = json!(tracks);
            }
            cx.invoke_with("clip.razor", params);
        }
        LINK if chosen.is_empty() => cx.notice("No clip is selected."),
        LINK => {
            let t = session.timeline();
            let on = t.is_some_and(|t| chosen.iter().any(|c| t.linked(c).len() < 2));
            cx.invoke_with("clip.link", json!({"clips": chosen, "on": on}));
        }
        NUDGE if chosen.is_empty() => cx.notice("No clip is selected."),
        NUDGE => {
            let by = Time(frame.map_or(0, |f| f.0) * number("frames"));
            let params = json!({"clips": chosen, "by": by, "up": number("up"), "linked": linked});
            cx.invoke_with("clip.move", params);
        }
        NEST if chosen.is_empty() => cx.notice("No clip is selected."),
        NEST => {
            let known = cx.stage.prims_of(&bae_model::PrimType::SEQUENCE).len();
            let name = format!("{} {:02}", bae_ui::tr("Nested Sequence"), known);
            let params = json!({"clips": chosen, "name": name, "linked": linked});
            cx.invoke_with("clip.nest", params);
        }
        _ => {}
    }
    true
}
