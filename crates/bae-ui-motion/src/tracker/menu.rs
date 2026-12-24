use super::*;
use crate::why;
use bae_ui::dialog::{self, Outcome};

pub(super) struct DisplayOptions {
    pub magnify: bool,
    pub paths: bool,
}
impl Default for DisplayOptions {
    fn default() -> Self {
        Self {
            magnify: true,
            paths: true,
        }
    }
}

pub(super) struct SourceDialog {
    target: (PrimPath, String),
    source: Option<PrimPath>,
}
impl SourceDialog {
    pub(super) fn show(&mut self, ctx: &egui::Context, cx: &mut PanelContext<'_>) -> bool {
        let Some(comp) = query::owning_comp(cx.stage, &self.target.0) else {
            return false;
        };
        let layers: Vec<_> = source_layers(cx.stage, &comp)
            .into_iter()
            .filter(|p| !query::is_locked(cx.stage, p))
            .collect();
        if !model::trackable_property(cx.stage, &self.target.0, &self.target.1) || layers.is_empty()
        {
            return false;
        }
        if self.source.as_ref().is_none_or(|p| !layers.contains(p)) {
            self.source = layers
                .iter()
                .find(|p| Some(*p) != query::owning_layer(cx.stage, &self.target.0).as_ref())
                .or(layers.first())
                .cloned();
        }
        let id = egui::Id::new("tracker_property_source");
        let shown = dialog::window(ctx, id, tr("Motion Source"), |ui| {
            ui.set_width(300.);
            dialog::line(ui, dialog::CONTROL_H, |ui| {
                ui.label(tr("Motion Source:"));
                ui.add_space(8.);
                let width = ui.available_width();
                choose_path(
                    ui,
                    cx.stage,
                    "Motion Source:",
                    &mut self.source,
                    &layers,
                    width,
                );
            });
            dialog::buttons(ui, self.source.is_some())
        });
        match shown {
            Some(Outcome::Ok) => {
                if let Some(source) = &self.source {
                    create_for(cx, source, false, Some(self.target.clone()));
                }
                false
            }
            Some(Outcome::Cancel) => false,
            Some(Outcome::None) => true,
            None => !dialog::closed_by_title_bar(ctx, id),
        }
    }
}

const TRACK: &str = "Track This Property";
const REVEAL: &str = "Reveal Current Track in Timeline";
const MAGNIFY: &str = "Magnify Feature When Dragging";
const ADD: &str = "New Track Point";
const PATHS: &str = "Display Motion Paths";

fn entries(
    has_property: bool,
    has_track: bool,
    editable: bool,
    busy: bool,
    display: &DisplayOptions,
) -> [(&'static str, bool, Option<bool>); 7] {
    [
        (TRACK, has_property && !busy, None),
        (REVEAL, has_track, None),
        (MAGNIFY, true, Some(display.magnify)),
        ("", false, None),
        (ADD, has_track && editable && !busy, None),
        ("", false, None),
        (PATHS, true, Some(display.paths)),
    ]
}
/// The one selected property Track this Property can track: a layer's
/// Position, Rotation or Scale or an effect's point, on an unlocked layer.
pub(crate) fn trackable_selection(
    stage: &Stage,
    s: &crate::session::Session,
) -> Option<(PrimPath, String)> {
    match s.selected_props.as_slice() {
        [(p, a)]
            if model::trackable_property(stage, p, a)
                && query::locked_layer_of(stage, p).is_none() =>
        {
            Some((p.clone(), a.clone()))
        }
        _ => None,
    }
}

/// Animation ▸ Track this Property (and the Tracker panel menu): asks for the
/// motion source, then makes a track whose motion target is the property.
pub(crate) fn track_this_property(cx: &mut PanelContext<'_>) {
    let session = common::session(cx.resources);
    let target = trackable_selection(cx.stage, &session.lock());
    let Some(target) = target else {
        let none = session.lock().selected_props.is_empty();
        let why = if none {
            why::NO_PROPERTY
        } else {
            why::NOT_TRACKED
        };
        why::say(cx, crate::actions::ids::TRACK_THIS_PROPERTY, why);
        return;
    };
    let shared = shared(cx.resources);
    let mut s = shared.lock().unwrap();
    if s.job.is_some() {
        return;
    }
    s.choose_source = Some(SourceDialog {
        target,
        source: s.source.clone(),
    });
    drop(s);
    cx.open_panel("tracker");
}

pub(super) fn show(ui: &mut Ui, cx: &mut PanelContext<'_>) {
    let session = common::session(cx.resources);
    let property = trackable_selection(cx.stage, &session.lock());
    let shared = shared(cx.resources);
    let mut s = shared.lock().unwrap();
    let current = s.current.clone().filter(|t| {
        cx.stage.has_prim(t) && query::owning_comp(cx.stage, t) == session.lock().active_comp
    });
    let editable = current
        .as_ref()
        .is_some_and(|p| query::locked_layer_of(cx.stage, p).is_none());
    for (id, enabled, checked) in entries(
        property.is_some(),
        current.is_some(),
        editable,
        s.job.is_some(),
        &s.display,
    ) {
        if id.is_empty() {
            ui.separator();
            continue;
        }
        let clicked = if let Some(mut value) = checked {
            ui.add_enabled(enabled, egui::Checkbox::new(&mut value, tr(id)))
                .clicked()
        } else {
            ui.add_enabled(enabled, egui::Button::new(tr(id))).clicked()
        };
        if !clicked {
            continue;
        }
        match id {
            MAGNIFY => s.display.magnify = !s.display.magnify,
            PATHS => s.display.paths = !s.display.paths,
            ADD => {
                if let Some(t) = &current {
                    cx.invoke_with("tracker.add_point", json!({"tracker":t}));
                }
            }
            REVEAL => {
                if let Some(track) = &current
                    && let Some(layer) = query::owning_layer(cx.stage, track)
                {
                    let mut sess = session.lock();
                    sess.selected_layers = vec![layer.clone()];
                    sess.selected_keys.clear();
                    sess.selected_props.clear();
                    sess.reveal.remove(&layer);
                    sess.graph_editor = false;
                    sess.selected_groups = vec![track.to_string()];
                    sess.reveal_tracker = Some(track.clone());
                    cx.open_panel("timeline");
                }
            }
            TRACK => {
                if let Some(target) = &property {
                    s.choose_source = Some(SourceDialog {
                        target: target.clone(),
                        source: s.source.clone(),
                    });
                }
            }
            _ => unreachable!(),
        }
        ui.close();
    }
}
pub(super) const ZH: &[(&str, &str)] = &[
    (TRACK, "跟踪此属性"),
    (REVEAL, "在时间轴中显示当前跟踪"),
    (MAGNIFY, "在拖动时放大功能"),
    (ADD, "新建跟踪点"),
    (PATHS, "显示运动路径"),
    ("Motion Source", "运动源"),
];
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn menu_matches_the_empty_and_active_tracker() {
        let display = DisplayOptions::default();
        let labels = |row: (&str, bool, Option<bool>)| {
            (
                ZH.iter().find(|p| p.0 == row.0).map_or("", |p| p.1),
                row.1,
                row.2,
            )
        };
        assert_eq!(
            entries(false, false, false, false, &display).map(labels),
            [
                ("跟踪此属性", false, None),
                ("在时间轴中显示当前跟踪", false, None),
                ("在拖动时放大功能", true, Some(true)),
                ("", false, None),
                ("新建跟踪点", false, None),
                ("", false, None),
                ("显示运动路径", true, Some(true))
            ]
        );
        let active = entries(true, true, true, false, &display);
        assert!(active[0].1 && active[1].1 && active[4].1);
        assert!(!entries(true, true, true, true, &display)[4].1);
    }

    /// Animation ▸ Track this Property on a layer's Position: the motion
    /// source dialog for that property, the Tracker panel open; nothing for an
    /// untrackable property.
    #[test]
    fn track_this_property_asks_for_the_motion_source() {
        use bae_model::{AuthorId, CommandRegistry};
        use bae_ui::{PanelId, PanelRequests};
        let mut reg = CommandRegistry::with_builtins();
        bae_motion::register_commands(&mut reg);
        let author = AuthorId::new("user:test").unwrap();
        let mut stage = Stage::new();
        let comp = reg
            .execute(
                &mut stage,
                &author,
                "comp.create",
                json!({"width": 64, "height": 64, "fps": 30}),
            )
            .unwrap()
            .output["path"]
            .clone();
        let comp: PrimPath = serde_json::from_value(comp).unwrap();
        let layer = reg
            .execute(
                &mut stage,
                &author,
                "layer.create",
                json!({"comp": comp, "kind": "solid"}),
            )
            .unwrap()
            .output["path"]
            .clone();
        let layer: PrimPath = serde_json::from_value(layer).unwrap();
        let mut resources = Resources::new();
        resources.insert(crate::session::SharedSession::default());
        resources.insert(Shared::default());
        let session = common::session(&resources);
        session.lock().open_comp(&comp);
        let run = |attr: &str| {
            session.lock().selected_props = vec![(layer.clone(), attr.to_owned())];
            let mut requests = PanelRequests::default();
            let id = PanelId::new("timeline");
            let mut cx =
                PanelContext::new(&id, "Timeline", &stage, &author, &resources, &mut requests);
            track_this_property(&mut cx);
            let target = shared(&resources)
                .lock()
                .unwrap()
                .choose_source
                .take()
                .map(|d| d.target);
            (target, requests.open)
        };
        let (target, open) = run("transform:opacity");
        assert!(target.is_none() && open.is_empty());
        let (target, open) = run("transform:position");
        assert_eq!(
            target,
            Some((layer.clone(), "transform:position".to_owned()))
        );
        assert_eq!(open, vec![PanelId::new("tracker")]);
    }
}
