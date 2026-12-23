//! Create Nulls From Paths: Window ▸ Create Nulls From Paths.jsx (the panel)
//! and AE 26's menu entries for the same three binds, Animation ▸ Keyframe
//! Assistant and Layer ▸ Create ▸ Null Controllers for Path Points, Nulls
//! Following Path Points and Null Tracing Along Path. All of them run the
//! bundled `org.bae.path-nulls` plugin's command on the selected mask or shape
//! paths.

use std::sync::Arc;

use bae_app::{AppBuilder, Registry};
use bae_model::{DynCommand, PrimPath, PrimType, Stage};
use bae_motion::query;
use bae_ui::{Panel, PanelContext, PanelKind, tr};
use serde_json::json;

use crate::session::Session;

const COMMAND: &str = "plugin.org.bae.path-nulls.bind";
/// The tab names the script without its extension (AE 26.2); the Window menu
/// item keeps it (catalog).
const TITLE: &str = "Create Nulls From Paths";
/// The script's alerts are titled with its file name.
const SCRIPT: &str = "Create Nulls From Paths.jsx";

/// The menu actions and the plugin mode each runs.
pub(crate) const ACTIONS: &[(&str, &str)] = &[
    (
        "motion.anim.null_controllers_for_path_points",
        "controllers",
    ),
    ("motion.anim.nulls_following_path_points", "followers"),
    ("motion.anim.null_tracing_along_path", "trace"),
];

pub(crate) fn register(app: &mut AppBuilder) {
    bae_ui::i18n::register(&[
        // AE's Chinese UI keeps script names.
        (TITLE, TITLE),
        ("Points Follow Nulls", "点跟随空对象"),
        ("Nulls Follow Points", "空对象跟随点"),
        ("Trace Path", "追踪路径"),
        (
            "Select a mask path or a Bezier shape path.",
            "请先选择蒙版路径或贝塞尔形状路径。",
        ),
    ]);
    let commands = app.registry::<dyn DynCommand>();
    crate::register_panel(
        app,
        "create_nulls_from_paths",
        PanelKind::new(TITLE, move |_| Box::new(PathNulls(commands.clone()))),
    );
}

/// The selected mask paths and Bezier shape paths of the active comp: their
/// Path properties or their rows.
pub(crate) fn selected_paths(stage: &Stage, s: &Session) -> Vec<PrimPath> {
    let mut paths = Vec::new();
    for path in s
        .selected_props
        .iter()
        .filter(|(_, a)| a == "path")
        .map(|(p, _)| p.clone())
        .chain(
            s.selected_groups
                .iter()
                .filter_map(|g| crate::session::group_prim(g)),
        )
    {
        if stage
            .prim(&path)
            .is_some_and(|v| v.is_a(&PrimType::MASK) || v.is_a(&PrimType::PATH))
            && query::owning_comp(stage, &path) == s.active_comp
            && query::locked_layer_of(stage, &path).is_none()
            && !paths.contains(&path)
        {
            paths.push(path);
        }
    }
    paths
}

/// Runs the bind `mode` on the selected paths; without one, AE's alert.
pub(crate) fn run(cx: &mut PanelContext<'_>, mode: &str) {
    let session = crate::common::session(cx.resources);
    let paths = selected_paths(cx.stage, &session.lock());
    if paths.is_empty() {
        crate::dialogs::alert(
            cx,
            SCRIPT,
            tr("Select a mask path or a Bezier shape path.").to_owned(),
        );
    } else {
        cx.invoke_with(COMMAND, json!({"mode": mode, "paths": paths}));
    }
}

struct PathNulls(Arc<Registry<dyn DynCommand>>);

impl Panel for PathNulls {
    fn ui(&mut self, ui: &mut egui::Ui, cx: &mut PanelContext<'_>) {
        ui.horizontal_wrapped(|ui| {
            for (mode, title) in [
                ("controllers", "Points Follow Nulls"),
                ("followers", "Nulls Follow Points"),
                ("trace", "Trace Path"),
            ] {
                if ui
                    .add_enabled(self.0.get(COMMAND).is_some(), egui::Button::new(tr(title)))
                    .clicked()
                {
                    run(cx, mode);
                }
            }
        });
    }
}

/// Layer ▸ Create / Animation ▸ Keyframe Assistant ▸ Null Controllers for
/// Positional Points.
pub(crate) const POSITIONAL: &str = "motion.anim.null_controllers_for_positional_points";

/// The selected points Null Controllers for Positional Points takes: layer
/// Positions and effect points, on unlocked layers of the active comp.
pub(crate) fn selected_points(stage: &Stage, s: &Session) -> Vec<(PrimPath, String)> {
    s.selected_props
        .iter()
        .filter(|(p, a)| {
            let Some(layer) = query::owning_layer(stage, p) else {
                return false;
            };
            use bae_motion::point_nulls::{PointKind, point_kind};
            let point = match point_kind(stage, p, a) {
                // Effect parameters that are points (a pin's Position is one).
                Some(PointKind::Effect | PointKind::CompEffect)
                    if stage.prim(p).is_some_and(|v| v.is_a(&PrimType::PUPPET_PIN)) =>
                {
                    true
                }
                Some(PointKind::Effect | PointKind::CompEffect) => query::attr_spec(stage, p, a)
                    .is_some_and(|spec| {
                        matches!(spec.value, Some(bae_model::Value::Vec2(_)))
                            || spec
                                .keyframes
                                .values()
                                .any(|k| matches!(k.value, bae_model::Value::Vec2(_)))
                    }),
                Some(_) => true,
                None => false,
            };
            point
                && !query::is_locked(stage, &layer)
                && query::owning_comp(stage, &layer) == s.active_comp
        })
        .cloned()
        .collect()
}

/// Null Controllers for Positional Points on the selected points, in one
/// `layer.null_controllers` step.
pub(crate) fn positional(cx: &mut PanelContext<'_>) {
    let session = crate::common::session(cx.resources);
    let (points, now) = {
        let s = session.lock();
        let Some(comp) = s.active_comp.clone() else {
            return;
        };
        (selected_points(cx.stage, &s), s.time(&comp))
    };
    let Some(comp) = points
        .first()
        .and_then(|(p, _)| query::owning_comp(cx.stage, p))
    else {
        return;
    };
    let Ok(evaluated) = bae_anim::evaluate_comp(cx.stage, &comp, now) else {
        return;
    };
    let mut eval = bae_anim::Evaluator::new();
    let mut items = Vec::new();
    for (path, attr) in points {
        let Some(layer) = query::owning_layer(cx.stage, &path) else {
            continue;
        };
        let Some(l) = evaluated.layer(&layer) else {
            continue;
        };
        let local = if path == layer {
            l.transform.anchor_point
        } else {
            let mut value = |p: &PrimPath, a: &str| {
                crate::common::current_value(&mut eval, cx.stage, p, a, now)
            };
            match bae_motion::point_nulls::point_in_layer(cx.stage, &path, &attr, &mut value) {
                Some([x, y]) => bae_anim::glam::DVec3::new(x, y, 0.0),
                None => continue,
            }
        };
        // A generic point (a text animator's) puts the null at its value.
        use bae_motion::point_nulls::{PointKind, point_kind};
        let kind = point_kind(cx.stage, &path, &attr);
        let comp_effect = kind == Some(PointKind::CompEffect);
        let world = if comp_effect {
            local
        } else if kind == Some(PointKind::Generic) {
            match crate::common::current_value(&mut eval, cx.stage, &path, &attr, now) {
                Some(bae_model::Value::Vec3(v)) => bae_anim::glam::DVec3::from(v),
                Some(bae_model::Value::Vec2([x, y])) => bae_anim::glam::DVec3::new(x, y, 0.0),
                _ => continue,
            }
        } else {
            l.world_matrix.transform_point3(local)
        };
        let three_d = !comp_effect && crate::common::is_3d(cx.stage, &layer);
        let group = if path == layer {
            tr("Transform").to_owned()
        } else {
            query::display_name_of(cx.stage, &path)
        };
        let property =
            crate::props::prop_label(cx.stage, &path, &attr).unwrap_or_else(|| attr.clone());
        let control = format!("{group} > {property}");
        let null_name = format!("{}: {control}", query::display_name_of(cx.stage, &layer));
        items.push(
            json!({"path": path, "attr": attr, "null_name": null_name, "control_name": control,
                          "position": world.to_array(), "three_d": three_d}),
        );
    }
    if !items.is_empty() {
        cx.invoke_with("layer.null_controllers", json!({ "points": items }));
    }
}
