//! The host side of the object model: the prelude (`prelude.js`) calls
//! `__host(method, json)`; [`call`] answers reads from the transaction's stage
//! (so a script sees its own changes) and turns every change into a registered
//! command run inside the same transaction.
//!
//! Times are seconds of comp time, as in AE; keyframe times are converted with
//! `bae_motion::query::{to_key_time, to_comp_time}`.

use std::sync::Arc;

use bae_model::effect::param_attr;
use bae_model::layer_styles;
use bae_model::{AttrSpec, Change, PrimPath, PrimType, PrimView, Stage, Time, Transaction, Value};
use bae_motion::query;
use serde_json::{Value as Json, json};

use crate::convert::{from_js, to_js, zero_of};
use crate::{ScriptEnv, ScriptReport};

/// State of one run, reachable from the host function.
pub(crate) struct RunState<'a, 'e, 't> {
    pub sessions: Option<&'a crate::ScriptSessions>,
    pub engine_name: Option<&'a str>,
    /// The interactive run ([`crate::ScriptWindows`]) this is a part of.
    pub window: Option<u64>,
    /// The user started it ([`crate::RunScriptParams::by_user`]).
    pub by_user: bool,
    pub application: Option<&'a dyn crate::ScriptApplication>,
    /// The engine's; that of the window or session the run goes on in.
    pub scope: std::sync::Arc<crate::RunScope>,
    pub tx: &'a mut Transaction<'t>,
    pub env: &'a ScriptEnv<'e>,
    pub access: crate::ProjectAccess,
    /// Selected layers (`layer.selected = …` changes it for the rest of the run).
    pub selected: Vec<PrimPath>,
    /// Properties (`path`, `attr`) and keyframes selected in the Timeline;
    /// `prop.selected = …` and `setSelectedAtKey` change them for the rest
    /// of the run.
    pub selected_props: Vec<(PrimPath, String)>,
    /// Layer contents selected (`group.selected = …`).
    pub selected_groups: Vec<PrimPath>,
    /// Items selected in the Project panel.
    pub selected_items: Vec<PrimPath>,
    pub selected_keys: Vec<bae_motion::keys::KeyRef>,
    /// The run changed the selection: the view gets it when the run ends.
    pub selection_changed: bool,
    /// The installed effects (`app.effects`).
    pub effect_defs: Option<std::sync::Arc<bae_app::Registry<bae_model::EffectDef>>>,
    /// The comp `comp.openInViewer()` opened (`app.project.activeItem`).
    pub opened: Option<PrimPath>,
    /// Version of the project and selection visible to this run.
    pub generation: u32,
    /// The lists of layers and items the script counts in.
    pub lists: crate::lists::Lists,
    pub playheads: std::collections::BTreeMap<PrimPath, Time>,
    pub evaluator: bae_anim::Evaluator,
    /// The run's changes as evaluators see them.
    pub(crate) seen: Seen,
    /// How many of them `evaluator` has.
    pub(crate) evaluated: usize,
    pub output_bytes: usize,
    pub report: ScriptReport,
    /// `app.beginUndoGroup` / `endUndoGroup` state, kept across the parts of
    /// an interactive run.
    pub undo: UndoRun,
    /// The script file (`$.fileName`), when it runs from one.
    pub file: Option<String>,
}

/// What the script keeps of the project until it changes.
#[derive(Clone, Copy, Default)]
pub(crate) struct Versions {
    /// Of the project and the selection.
    pub project: u32,
    /// Of the lists ([`crate::lists::Lists::version`]).
    pub lists: u32,
}

impl RunState<'_, '_, '_> {
    pub fn versions(&self) -> Versions {
        Versions {
            project: self.generation,
            lists: self.lists.version,
        }
    }

    /// The lists scripts count in, as the project is now.
    fn lists(&mut self) -> (&mut crate::lists::Lists, &Stage) {
        self.lists.follow(self.tx);
        (&mut self.lists, self.tx.stage())
    }

    /// Goes on after a pause in which anything may have changed.
    pub fn resume(&mut self, before: Versions) {
        self.generation = before.project.wrapping_add(1);
        self.lists.version = before.lists.wrapping_add(1);
    }

    /// How long the run may take; `None`: until the user stops it.
    pub fn limit(&self) -> Option<std::time::Duration> {
        let told = self.env.time_limit;
        told.or_else(|| (!self.by_user).then_some(crate::TIME_LIMIT))
    }
}

/// A run's undo groups.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct UndoRun {
    /// `beginUndoGroup` calls not ended yet.
    pub depth: u32,
    /// The step has its name: the first group's.
    pub named: bool,
}

type R = Result<Json, String>;

const MARKER_FIELDS: [(&str, &str); 9] = [
    ("comment", "comment"),
    ("chapter", "chapter"),
    ("url", "url"),
    ("frameTarget", "frame_target"),
    ("cuePointName", "cue_point_name"),
    ("duration", "duration"),
    ("label", "label"),
    ("protectedRegion", "protected_region"),
    ("eventCuePoint", bae_motion::markers::EVENT_CUE_POINT),
];

/// A marker's cue point parameters by name.
fn marker_parameters(marker: &PrimView<'_>) -> Json {
    let named = marker.attr_names().into_iter().filter_map(|attr| {
        let name = attr.strip_prefix(bae_motion::markers::PARAMETER)?;
        let name = bae_interop_ae::names::decode_segment(name)?.match_name;
        let value = marker.value(attr)?.as_str()?;
        Some((name, json!(value)))
    });
    Json::Object(named.collect())
}

fn arg<'j>(args: &'j Json, key: &str) -> Result<&'j Json, String> {
    args.get(key)
        .filter(|v| !v.is_null())
        .ok_or_else(|| format!("missing `{key}`"))
}

fn path(args: &Json, key: &str) -> Result<PrimPath, String> {
    let s = arg(args, key)?
        .as_str()
        .ok_or_else(|| format!("`{key}` is not a path"))?;
    PrimPath::new(s).map_err(|e| e.to_string())
}

fn string(args: &Json, key: &str) -> Result<String, String> {
    arg(args, key)?
        .as_str()
        .map(str::to_owned)
        .ok_or_else(|| format!("`{key}` is not a string"))
}

fn seconds(args: &Json, key: &str) -> Option<f64> {
    args.get(key).and_then(Json::as_f64)
}

/// The first attribute in the `file:` namespace (an Asset's file reference,
/// `bae_model::asset::file`) that command `params` name: an `attr` string, an
/// `attrs` list, or the keys of an `attrs` map, at any depth.
fn file_attr(params: &Json) -> Option<&str> {
    let file = |name: &str| name.starts_with("file:");
    match params {
        Json::Object(map) => map
            .iter()
            .find_map(|(key, value)| match (key.as_str(), value) {
                ("attr", Json::String(name)) if file(name) => Some(name.as_str()),
                ("attrs", Json::Array(names)) => names
                    .iter()
                    .find_map(|n| n.as_str().filter(|n| file(n)))
                    .or_else(|| file_attr(value)),
                ("attrs", Json::Object(attrs)) => attrs
                    .keys()
                    .find(|n| file(n))
                    .map(String::as_str)
                    .or_else(|| file_attr(value)),
                _ => file_attr(value),
            }),
        Json::Array(items) => items.iter().find_map(file_attr),
        _ => None,
    }
}

fn secs(t: Time) -> f64 {
    t.as_seconds()
}

fn flicks(seconds: f64) -> Time {
    Time::from_seconds(seconds)
}

pub(crate) fn bool_attr(view: &PrimView<'_>, attr: &str, default: bool) -> bool {
    query::static_value(view, attr)
        .and_then(|v| v.as_bool())
        .unwrap_or(default)
}

fn prim_ref(view: &PrimView<'_>, attr: &str) -> Json {
    view.value(attr)
        .and_then(Value::as_prim_ref)
        .map_or(Json::Null, |p| json!(p.as_str()))
}

pub(crate) fn view<'s>(stage: &'s Stage, path: &PrimPath) -> Result<PrimView<'s>, String> {
    stage
        .prim(path)
        .ok_or_else(|| format!("{path} does not exist (it may have been deleted)"))
}

/// Project panel item type (`comp`, `folder`, `footage`), `None` for everything
/// else (layers, effects, the folders inside comps and layers).
pub(crate) fn item_type(stage: &Stage, path: &PrimPath) -> Option<&'static str> {
    let ty = item_kind(&stage.prim(path)?)?;
    let mut up = path.parent();
    while let Some(p) = up {
        if stage
            .prim(&p)
            .is_some_and(|a| a.is_a(&PrimType::COMP) || a.is_a(&PrimType::LAYER))
        {
            return None;
        }
        up = p.parent();
    }
    Some(ty)
}

pub(crate) fn item_kind(v: &PrimView<'_>) -> Option<&'static str> {
    if v.is_a(&PrimType::COMP) {
        Some("comp")
    } else if v.is_a(&PrimType::FOLDER) {
        Some("folder")
    } else if v.is_a(&PrimType::ASSET) {
        Some("footage")
    } else {
        None
    }
}

/// The top-level folders the model keeps comps and footage in: no project
/// items (the Project panel shows their contents at the top level).
pub(crate) fn is_container(path: &PrimPath) -> bool {
    path.parent().is_some_and(|p| p.is_root()) && matches!(path.name(), "comps" | "assets")
}

/// The folder of the project `path` is right in, if it is in one.
pub(crate) fn parent_folder(stage: &Stage, path: &PrimPath) -> Option<PrimPath> {
    path.parent()
        .filter(|p| item_type(stage, p) == Some("folder") && !is_container(p))
}

fn item(stage: &Stage, path: &PrimPath) -> R {
    let v = view(stage, path)?;
    let ty = item_type(stage, path).ok_or_else(|| format!("{path} is not a project item"))?;
    let mut out = json!({
        "type": ty,
        "name": query::display_name(&v),
        "parent": parent_folder(stage, path),
        "comment": v.value("comment").and_then(|c| c.as_str().map(str::to_owned)),
        "guides": match v.value("guides") {
            Some(Value::FloatList(list)) => json!(list),
            _ => Json::Null,
        },
        "label": query::static_value(&v, "label").and_then(|x| x.as_f64()).unwrap_or(0.0),
    });
    match ty {
        "comp" => {
            let c = query::comp_info(stage, path).ok_or("not a comp")?;
            let o = json!({
                "width": c.width,
                "height": c.height,
                "pixelAspect": c.pixel_aspect,
                "frameRate": c.frame_rate.as_f64(),
                "frameDuration": secs(c.frame_duration()),
                "duration": secs(c.duration),
                "workAreaStart": secs(c.work_area.start),
                "workAreaDuration": secs(c.work_area.end - c.work_area.start),
                "displayStartTime": secs(c.display_start),
                "bgColor": [c.bg_color[0], c.bg_color[1], c.bg_color[2]],
            });
            merge(&mut out, o);
            let at = |a: &str| query::static_value(&v, a);
            let num = |a: &str, default: f64| at(a).and_then(|x| x.as_f64()).unwrap_or(default);
            let on = |a: &str| at(a).and_then(|x| x.as_bool()).unwrap_or(false);
            let resolution = match at("resolution") {
                Some(Value::Vec2([h, v])) => [h, v],
                _ => [1.0, 1.0],
            };
            let o = json!({
                "resolutionFactor": resolution,
                "shutterAngle": num("shutter_angle", 180.0),
                "shutterPhase": num("shutter_phase", -90.0),
                "motionBlurSamplesPerFrame": num("motion_blur_samples", 16.0),
                "motionBlurAdaptiveSampleLimit": num("motion_blur_adaptive_limit", 128.0),
                "motionBlur": on("motion_blur"),
                "frameBlending": on("frame_blending"),
                "draft3d": on("draft_3d"),
                "hideShyLayers": on("hide_shy_layers"),
                "preserveNestedResolution": on("preserve_resolution"),
                "dropFrame": on("drop_frame"),
                "preserveNestedFrameRate": on("preserve_frame_rate"),
                "renderer": at("renderer").and_then(|r| r.as_str().map(str::to_owned)),
                "useProxy": bae_motion::proxy::proxy_enabled(stage, path),
                "proxied": bae_model::asset::proxy_of(stage, path).is_some(),
            });
            merge(&mut out, o);
        }
        "folder" => {}
        _ => {
            merge(&mut out, asset(&v));
            merge(
                &mut out,
                json!({
                    "useProxy": bae_motion::proxy::proxy_enabled(stage, path),
                    "proxied": bae_model::asset::proxy_of(stage, path).is_some(),
                }),
            );
        }
    }
    Ok(out)
}

/// What scripts read of an asset: footage, a solid, a placeholder or a proxy.
fn asset(v: &PrimView<'_>) -> Json {
    let num = |a: &str| query::static_value(v, a).and_then(|x| x.as_f64());
    let duration = bae_model::asset::item_duration(v).map_or(0.0, secs);
    let rate = match query::static_value(v, "frame_rate") {
        Some(Value::FrameRate(r)) if r.num > 0 && r.den > 0 => r.as_f64(),
        _ => 0.0,
    };
    let kind = query::static_value(v, "kind").and_then(|k| k.as_str().map(str::to_owned));
    let color = match query::static_value(v, "solid_color") {
        Some(Value::Color(c)) if kind.as_deref() == Some("solid") => json!([c[0], c[1], c[2]]),
        _ => Json::Null,
    };
    json!({
                    "width": num("width").unwrap_or(0.0),
                    "height": num("height").unwrap_or(0.0),
                    "pixelAspect": num("pixel_aspect").unwrap_or(1.0),
                    "duration": duration,
                    "frameRate": rate,
                    "kind": kind,
                    "color": color,
                    // Where the project says it is; the app finds it
                    // (`assetFile`).
                    "file": bae_model::asset::AssetFile::from_prim(v).map(|f| f.original),
                    "alphaMode": query::static_value(v, "alpha_mode").and_then(|a| a.as_str().map(str::to_owned)),
                    "premulColor": match query::static_value(v, "premultiply_color") {
                        Some(Value::Color(c)) => json!([c[0], c[1], c[2]]),
                        _ => json!([0.0, 0.0, 0.0]),
                    },
                    "invertAlpha": bool_attr(v, "invert_alpha", false),
                    // Set for a file with alpha.
                    "hasAlpha": v.value("alpha_mode").is_some(),
                    "hasVideo": bool_attr(v, "has_video", true),
                    "hasAudio": bool_attr(v, "has_audio", false),
                    "loop": v.value(bae_model::asset::LOOP).and_then(Value::as_f64).unwrap_or(1.0),
                    // The file's own rate, once another is assumed.
                    "fileRate": match v.value(bae_motion::interpret::FILE_FRAME_RATE) {
                        Some(Value::FrameRate(r)) => json!(r.as_f64()),
                        _ => Json::Null,
                    },
    })
}

fn merge(out: &mut Json, more: Json) {
    if let (Json::Object(a), Json::Object(b)) = (out, more) {
        a.extend(b);
    }
}

fn layer(stage: &Stage, path: &PrimPath) -> R {
    let v = view(stage, path)?;
    if !v.is_a(&PrimType::LAYER) {
        return Err(format!("{path} is not a layer"));
    }
    let comp = query::owning_comp(stage, path).ok_or("the layer is not in a comp")?;
    let t = query::layer_timing(stage, path);
    let enum_attr =
        |a: &str| query::static_value(&v, a).and_then(|x| x.as_str().map(str::to_owned));
    Ok(json!({
        "name": query::display_name(&v),
        "nameSet": bool_attr(&v, bae_motion::replace_source::NAMED, false),
        "kind": query::layer_kind(stage, path),
        "comp": comp.as_str(),
        "inPoint": secs(t.in_point),
        "outPoint": secs(t.out_point),
        "startTime": secs(t.start_time),
        "stretch": t.stretch,
        "enabled": bool_attr(&v, "enabled", true),
        "solo": bool_attr(&v, "solo", false),
        "shy": bool_attr(&v, "shy", false),
        "locked": query::is_locked(stage, path),
        "comment": enum_attr("comment"),
        "threeD": bool_attr(&v, "three_d", false),
        "adjustment": bool_attr(&v, "adjustment_layer", false),
        "motionBlur": bool_attr(&v, "motion_blur", false),
        "collapseTransformation": bool_attr(&v, "collapse_transformation", false),
        "effectsActive": bool_attr(&v, "effects_enabled", true),
        "preserveTransparency": bool_attr(&v, "preserve_transparency", false),
        "guideLayer": bool_attr(&v, "guide", false),
        "label": query::static_value(&v, "label").and_then(|x| x.as_f64()).unwrap_or(0.0),
        "blendingMode": enum_attr("blend_mode"),
        "autoOrient": enum_attr("auto_orient"),
        "quality": enum_attr("quality"),
        "sampling": enum_attr("sampling"),
        "frameBlending": enum_attr("frame_blending"),
        "audioEnabled": bool_attr(&v, "audio_enabled", true),
        "environmentLayer": bool_attr(&v, "environment_layer", false),
        "threeDPerChar": bae_motion::text_outlines::per_character_3d(stage, path),
        "timeRemapEnabled": query::is_remapped(stage, path),
        "canTimeRemap": query::remap_duration(stage, path).is_some(),
        "parent": prim_ref(&v, "parent"),
        "source": prim_ref(&v, "source"),
    }))
}

/// Children of `parent/<folder>` of prim type `ty`, in stack order.
/// The AE property indices from the layer down to a mask or Bezier shape path.
fn path_info(stage: &Stage, path: &PrimPath) -> R {
    let prim = view(stage, path)?;
    let mask = prim.is_a(&PrimType::MASK);
    if !mask && !prim.is_a(&PrimType::PATH) {
        return Err(format!("{path} is not a Bezier path"));
    }
    let layer = query::owning_layer(stage, path).ok_or("path has no layer")?;
    let mut indices = Vec::new();
    let mut item = path.clone();
    while item != layer {
        let folder = item.parent().ok_or("path has no property group")?;
        let index = stage
            .children(&folder)
            .iter()
            .position(|p| p == &item)
            .ok_or("missing path item")?;
        indices.push(index + 1);
        item = folder.parent().ok_or("path has no containing layer")?;
    }
    indices.reverse();
    Ok(
        json!({"layer": layer, "mask": mask, "indices": indices, "name": query::display_name(&prim)}),
    )
}

/// How a script sees a mapped attribute's values, when not as stored: AE's
/// popup menu numbers and 0/1 checkboxes ([`bae_interop_ae::mapping`]).
fn ae_conv(stage: &Stage, path: &PrimPath, attr: &str) -> Option<bae_interop_ae::mapping::Conv> {
    use bae_interop_ae::mapping::{Conv, property_of_attr};
    let view = stage.prim(path)?;
    let conv = property_of_attr(view.prim_type()?.as_str(), attr)?.conv;
    matches!(conv, Conv::Menu(_) | Conv::Bool | Conv::Int).then_some(conv)
}

/// AE's LAYER_INDEX of `layer`: its place in its comp, from 1.
fn layer_index(stage: &Stage, layer: &PrimPath) -> usize {
    let place = |c| {
        query::comp_layers(stage, &c)
            .iter()
            .position(|l| l == layer)
    };
    let comp = query::owning_comp(stage, layer);
    comp.and_then(place).map_or(0, |i| i + 1)
}

/// AE's MASK_INDEX of `mask`: its place on its layer, from 1.
fn mask_index(stage: &Stage, mask: &PrimPath) -> usize {
    let masks = mask.parent().map(|m| stage.children(&m));
    let place = masks.and_then(|m| m.iter().position(|m| m == mask));
    place.map_or(0, |i| i + 1)
}

/// A stored value as the script sees it.
fn to_script(stage: &Stage, path: &PrimPath, attr: &str, v: &Value) -> Json {
    if let Value::PrimRef(on) = v {
        if query::is_layer(stage, on) {
            return json!(layer_index(stage, on));
        }
        let mask = stage.prim(on).is_some_and(|m| m.is_a(&PrimType::MASK));
        if mask {
            return json!(mask_index(stage, on));
        }
    }
    match ae_conv(stage, path, attr).and_then(|c| c.export(v)) {
        Some(ae) => to_js(&ae),
        // An effect's checkbox is a number (AE 26.2.1).
        None => match v {
            Value::Bool(on) if bae_model::effect::param_id(attr).is_some() => {
                json!(u8::from(*on))
            }
            _ => to_js(v),
        },
    }
}

fn marker(stage: &Stage, owner: &PrimPath, path: &PrimPath, time: Time) -> Json {
    let Some(v) = stage.prim(path) else {
        return Json::Null;
    };
    let mut value = json!({});
    for (js, attr) in MARKER_FIELDS {
        if let Some(field) = query::static_value(&v, attr) {
            value[js] = to_js(&field);
        }
    }
    let event = v.value(bae_motion::markers::EVENT_CUE_POINT);
    value["eventCuePoint"] = json!(event.and_then(Value::as_bool) == Some(true));
    value["parameters"] = marker_parameters(&v);
    let time = secs(query::to_comp_time(stage, owner, time));
    json!({"path": path, "time": time, "value": value})
}

/// AE's matchName of a shape item, text animator or selector.
fn ae_item_name(stage: &Stage, path: &PrimPath) -> Option<String> {
    let v = stage.prim(path)?;
    let own = v.value("match_name").and_then(Value::as_str);
    let token = |a: &str| query::static_value(&v, a).and_then(|x| x.as_str().map(str::to_owned));
    own.map(str::to_owned)
        .or_else(|| bae_interop_ae::export::ae_match_name(v.prim_type()?.as_str(), token))
}

/// With the attributes it has.
fn ae_item(stage: &Stage, path: &PrimPath) -> Json {
    let Some(v) = stage.prim(path) else {
        return Json::Null;
    };
    json!({
        "path": path,
        "type": v.prim_type().map(PrimType::as_str),
        "name": query::display_name(&v),
        "matchName": ae_item_name(stage, path),
        "attrs": v.attr_names(),
    })
}

/// The members of `all` that the script asks for: some from `at` on, or from the one at the path
/// `member` on (`place`: where that is).
fn parts<T>(
    args: &Json,
    all: &[T],
    path: impl Fn(&T) -> &PrimPath,
    row: impl Fn(&T) -> Json,
) -> Json {
    let mut asked = asked(args);
    let member = args["member"].as_str();
    let place = member.map(|m| all.iter().position(|one| path(one).as_str() == m));
    match place {
        Some(Some(place)) => asked.at = place,
        Some(None) => asked.count = 0,
        None => {}
    }
    crate::lists::some(all, &asked, row)
}

impl RunState<'_, '_, '_> {
    pub(crate) fn stage(&self) -> &Stage {
        self.tx.stage()
    }

    /// Runs a registered command inside the script's transaction. A user's
    /// script changes locked layers, as in AE; what AE refuses on them is
    /// refused by `prelude.js`. An assistant's script does not.
    pub fn invoke(&mut self, id: &str, params: Json) -> R {
        self.invoke_with(id, params, self.tx.by_user())
    }

    fn invoke_with(&mut self, id: &str, params: Json, lift_locks: bool) -> R {
        if self.access != crate::ProjectAccess::Write {
            return Err("this plugin requires project write permission".into());
        }
        if id == crate::RUN_SCRIPT {
            return Err("a script cannot run another script".into());
        }
        let cmd = (self.env.commands)(id).ok_or_else(|| format!("unknown command `{id}`"))?;
        // Script file grants are scoped handles. Raw-path commands cannot exercise
        // one, even when the manifest requests filesystem access.
        if cmd.requires_filesystem() {
            return Err(format!(
                "command `{id}` requires a host-granted file handle"
            ));
        }
        // Nor can a generic attribute command write an Asset's file reference
        // (`file:original` …): that would point footage at any path.
        if let Some(attr) = file_attr(&params) {
            return Err(format!(
                "`{attr}` is a file reference: command `{id}` cannot set it without a host-granted file handle"
            ));
        }
        self.generation += 1;
        let out = if lift_locks {
            self.tx.lift_locks(|tx| cmd.run_json(tx, params))
        } else {
            cmd.run_json(self.tx, params)
        };
        out.map_err(|e| e.to_string())
    }

    fn key_time(&self, path: &PrimPath, comp_seconds: f64) -> Time {
        query::to_key_time(self.stage(), path, flicks(comp_seconds))
    }

    fn comp_time(&self, comp: &PrimPath) -> Time {
        self.playheads.get(comp).copied().unwrap_or_else(|| {
            if self.env.active_comp.as_ref() == Some(comp) {
                self.env.time
            } else if let Some(view) = self.env.view {
                view.time(comp)
            } else if self.env.active_comp.is_none() {
                self.env.time
            } else {
                Time::ZERO
            }
        })
    }

    fn now(&self, path: &PrimPath) -> f64 {
        query::owning_comp(self.stage(), path).map_or(0.0, |comp| secs(self.comp_time(&comp)))
    }

    /// The effect parameter definition behind `param:NNNN` on an effect prim.
    fn effect_default(&self, path: &PrimPath, attr: &str) -> Option<Value> {
        self.effect_param(path, attr, |p| {
            let layer = bae_motion::effect::layer_of_effect(path)?;
            bae_motion::effect::instance_default(self.stage(), &layer, p)
                .or_else(|| p.kind.value_type().and_then(zero_of))
        })
        .flatten()
    }

    /// The value a new layer, effect or mask has: a layer is in the middle
    /// of its comp and turns around the middle of its source.
    fn starting_value(&self, path: &PrimPath, attr: &str) -> Option<Value> {
        let stage = self.stage();
        if let Some(style) = style_value(path, attr) {
            return Some(style.initial());
        }
        let middle = |[w, h]: [f64; 2]| Some(Value::Vec3([w / 2.0, h / 2.0, 0.0]));
        match attr {
            "transform:position" => {
                let comp = query::comp_info(stage, &query::owning_comp(stage, path)?)?;
                return middle([f64::from(comp.width), f64::from(comp.height)]);
            }
            "transform:anchor_point" => {
                let layer = stage.prim(path)?;
                let source = layer.value("source").and_then(Value::as_prim_ref);
                if let Some(source) = source {
                    let source = stage.prim(source)?;
                    let side = |a: &str| query::static_value(&source, a).and_then(|v| v.as_f64());
                    return middle([side("width")?, side("height")?]);
                }
            }
            _ => {}
        }
        let kind = stage.prim(path)?.prim_type().cloned()?;
        bae_model::schema::attr_def(&kind, attr)
            .and_then(|d| d.default.to_value())
            .or_else(|| self.effect_default(path, attr))
    }

    fn is_layer_param(&self, path: &PrimPath, attr: &str) -> bool {
        if attr == "light:source" {
            return query::layer_kind(self.stage(), path).as_deref() == Some("light");
        }
        self.effect_param(path, attr, |p| {
            matches!(p.kind, bae_model::ParamKind::Layer)
        })
        .unwrap_or(false)
    }

    /// What layer or path parameter `attr` of effect `path` is on, by its
    /// index as AE says it, 0 for none; `None` for others. Unset, a layer
    /// parameter may be on the effect's own layer.
    fn reference(&self, path: &PrimPath, attr: &str, value: Option<&Value>) -> Option<Json> {
        use bae_model::ParamKind;
        if self.is_text_path(path, attr) {
            // (Its mask can be gone.)
            return Some(match value {
                Some(Value::PrimRef(mask)) => json!(mask_index(self.stage(), mask)),
                _ => json!(0),
            });
        }
        let own = self.effect_param(path, attr, |p| match p.kind {
            ParamKind::Layer => Some(p.flags.default_ref == bae_model::effect::OWN_LAYER),
            ParamKind::Path => Some(false),
            _ => None,
        })??;
        Some(match value {
            Some(v @ Value::PrimRef(_)) => to_script(self.stage(), path, attr, v),
            // "None", chosen.
            Some(_) => json!(0),
            None if own => {
                let layer = path.parent().and_then(|effects| effects.parent());
                json!(layer.map_or(0, |l| layer_index(self.stage(), &l)))
            }
            None => json!(0),
        })
    }

    /// Text ▸ Path Options ▸ Path.
    fn is_text_path(&self, path: &PrimPath, attr: &str) -> bool {
        attr == bae_motion::text_path::PATH
            && query::layer_kind(self.stage(), path).as_deref() == Some("text")
    }

    fn is_path_param(&self, path: &PrimPath, attr: &str) -> bool {
        self.is_text_path(path, attr)
            || self
                .effect_param(path, attr, |p| matches!(p.kind, bae_model::ParamKind::Path))
                .unwrap_or(false)
    }

    /// `f` of the definition of `attr` when `path` is an effect.
    fn effect_param<T>(
        &self,
        path: &PrimPath,
        attr: &str,
        f: impl FnOnce(&bae_model::effect::EffectParamDef) -> T,
    ) -> Option<T> {
        let id = bae_model::effect::param_id(attr)?;
        let v = self.stage().prim(path)?;
        self.definition(&v)?.param(id).map(f)
    }

    /// The app's definition of the effect `v`, else the one a pseudo effect brings along: a
    /// script reads the parameters of a preset it has just applied.
    fn definition(&self, v: &PrimView<'_>) -> Option<Arc<bae_model::EffectDef>> {
        let word = |attr: &str| v.value(attr).and_then(Value::as_str);
        (self.env.effects)(word("match_name")?).or_else(|| {
            let own = word(bae_model::effect::DEFINITION_ATTR)?;
            serde_json::from_str(own).ok().map(Arc::new)
        })
    }

    /// Edit ▸ Copy, Cut, Paste or Duplicate on the run's selection (layer
    /// contents, else layers) through the app's clipboard; `false` for
    /// another action.
    fn edit_command(&mut self, action: &str) -> R {
        let Some(view) = self.env.view else {
            return Ok(json!(false));
        };
        let stage = self.tx.stage();
        let groups: Vec<PrimPath> = self
            .selected_groups
            .iter()
            .filter(|g| stage.has_prim(g))
            .cloned()
            .collect();
        // A shape group's or layer's Contents: Paste goes inside it.
        let is_contents = |p: &PrimPath| stage.prim(p).is_some_and(|v| v.is_a(&PrimType::FOLDER));
        let items: Vec<PrimPath> = groups.iter().filter(|g| !is_contents(g)).cloned().collect();
        let layers = self.selection(self.active_comp());
        match action {
            "edit.copy" | "edit.cut" => {
                let clipboard = if !items.is_empty() {
                    crate::ScriptClipboard::Content(bae_motion::copy_content(stage, &items))
                } else if !layers.is_empty() {
                    crate::ScriptClipboard::Layers(bae_motion::copy_layers(
                        stage,
                        &layers,
                        Time::ZERO,
                    ))
                } else {
                    return Ok(json!(true));
                };
                view.set_clipboard(clipboard);
                if action == "edit.cut" {
                    if items.is_empty() {
                        self.invoke("layer.delete", json!({"layers": layers}))?;
                    } else {
                        self.invoke("content.delete", json!({"prims": items}))?;
                    }
                }
            }
            "edit.paste" => match view.clipboard() {
                crate::ScriptClipboard::Content(items) => {
                    let targets: Vec<(PrimPath, Option<PrimPath>)> = match groups.last() {
                        Some(g) if is_contents(g) => vec![(g.clone(), None)],
                        Some(g) => g
                            .parent()
                            .map(|p| vec![(p, Some(g.clone()))])
                            .unwrap_or_default(),
                        None => layers
                            .iter()
                            .filter_map(|l| {
                                bae_motion::content::content_container(stage, l, &items[0].path)
                            })
                            .map(|c| (c, None))
                            .collect(),
                    };
                    let mut pasted = Vec::new();
                    for (parent, at) in targets {
                        let out = self.invoke(
                            "content.paste",
                            json!({"parent": parent, "items": items, "at": at}),
                        )?;
                        pasted.extend(
                            serde_json::from_value::<Vec<PrimPath>>(out["prims"].clone())
                                .map_err(|e| e.to_string())?,
                        );
                    }
                    // AE selects what it pasted.
                    self.selected_groups = pasted;
                    self.selection_changed = true;
                    self.generation += 1;
                }
                crate::ScriptClipboard::Layers(copied) => {
                    let comp = self
                        .opened
                        .clone()
                        .or_else(|| self.env.active_comp.clone())
                        .ok_or("Paste needs an active composition")?;
                    let out =
                        self.invoke("layer.paste", json!({"comp": comp, "layers": copied}))?;
                    self.select_in_comp(
                        serde_json::from_value(out["paths"].clone()).map_err(|e| e.to_string())?,
                    );
                }
                crate::ScriptClipboard::Empty => {}
            },
            "motion.duplicate" => {
                if items.is_empty() {
                    self.invoke("layer.duplicate", json!({"layers": layers}))?;
                } else {
                    self.invoke("content.duplicate", json!({"prims": items}))?;
                }
            }
            _ => return Ok(json!(false)),
        }
        Ok(json!(true))
    }

    /// The value of `attr` at comp time `t` with its expression. The layers
    /// its `sampleImage` calls read are drawn by the app and the value is
    /// evaluated again (rounds: a sampled layer's own expressions may sample
    /// too); without the app, samples read as transparent black.
    fn evaluate(&mut self, path: &PrimPath, attr: &str, t: f64) -> Result<Option<Value>, String> {
        self.catch_up();
        let samples = self.image_samples();
        let comp = query::owning_comp(self.stage(), path);
        let mut value = self
            .evaluator
            .evaluate_attribute(self.tx.stage(), path, attr, flicks(t));
        for _ in 0..bae_anim::SAMPLE_ROUNDS {
            let (Some(app), Some(comp)) = (self.application, &comp) else {
                break;
            };
            if !samples.has_requests() {
                break;
            }
            let run = crate::RunChanges {
                run: self.seen.run,
                changes: &self.seen.changes,
            };
            app.render_samples(self.tx.stage(), run, comp, flicks(t), &samples)?;
            value = self
                .evaluator
                .evaluate_attribute(self.tx.stage(), path, attr, flicks(t));
        }
        Ok(value.ok().or_else(|| self.effect_default(path, attr)))
    }

    /// The evaluator's `sampleImage` cache (invalidating the evaluator
    /// empties it).
    fn image_samples(&mut self) -> Arc<bae_anim::ImageSamples> {
        match self.evaluator.image_samples() {
            Some(samples) => samples.clone(),
            None => {
                let samples = Arc::new(bae_anim::ImageSamples::new());
                self.evaluator.set_image_samples(Some(samples.clone()));
                samples
            }
        }
    }

    /// Tells the evaluator what the run changed since it last evaluated
    /// (everything is new to it in another run).
    pub(crate) fn catch_up(&mut self) {
        let run = self.tx.memo::<RunMark>().0;
        let fresh = run != self.seen.run;
        if fresh {
            self.seen = Seen {
                run,
                ..Seen::default()
            };
        }
        let raw = self.tx.changes().len();
        if self.seen.raw < raw {
            let more = self.tx.changes_through_references(self.seen.raw);
            self.seen.changes.extend(more);
            self.seen.raw = raw;
        }
        if fresh {
            self.evaluator.clear();
        } else if self.evaluated < self.seen.changes.len() {
            self.evaluator.invalidate(&bae_model::StageEvent {
                origin: bae_model::EventOrigin::Local,
                author: None,
                sublayers: Vec::new(),
                changes: self.seen.changes[self.evaluated..].to_vec(),
                notes: Vec::new(),
            });
        }
        self.evaluated = self.seen.changes.len();
    }

    /// The value of `attr` at comp time `t` (keyframes, no expressions).
    fn sample(&self, path: &PrimPath, attr: &str, t: f64) -> Option<Value> {
        let kt = self.key_time(path, t);
        query::sample_attr(self.stage(), path, attr, kt).or_else(|| self.effect_default(path, attr))
    }

    fn keys(&self, path: &PrimPath, attr: &str) -> Vec<Time> {
        query::attr_spec(self.stage(), path, attr)
            .map(|s| s.keyframes.keys().copied().collect())
            .unwrap_or_default()
    }

    /// The keyframes of `attr` (`spec`) that the script asks for; null when it has none.
    fn keyframes(
        &self,
        path: &PrimPath,
        attr: &str,
        spec: Option<&AttrSpec>,
        asked: &crate::lists::Asked,
    ) -> Json {
        let stage = self.stage();
        let Some(spec) = spec.filter(|s| !s.keyframes.is_empty()) else {
            return Json::Null;
        };
        let all: Vec<_> = spec.keyframes.iter().collect();
        crate::lists::some(&all, asked, |(t, k)| {
            let selected = (self.selected_keys.iter())
                .any(|key| key.path == *path && key.attr == attr && key.time == **t);
            let f = k.flags;
            json!({
                "selected": selected,
                "temporal_continuous": f.temporal_continuous,
                "temporal_auto_bezier": f.temporal_auto_bezier,
                "spatial_continuous": f.spatial_continuous,
                "spatial_auto_bezier": f.spatial_auto_bezier,
                "roving": f.roving,
                "spatial_in": k.spatial_in, "spatial_out": k.spatial_out,
                "label": k.label,
                "time": secs(query::to_comp_time(stage, path, **t)),
                "value": to_script(stage, path, attr, &k.value),
                "interp_in": k.interp_in, "interp_out": k.interp_out,
                "ease_in": k.ease_in, "ease_out": k.ease_out,
                "dimensions": query::ease_dimensions(attr, spec, &k.value),
            })
        })
    }

    fn prop(&self, path: &PrimPath, attr: &str, asked: &crate::lists::Asked) -> R {
        let stage = self.stage();
        // A layer's style values before it has styles: AE's are there all
        // the same, unanimated.
        let styles = path.name() == layer_styles::PRIM;
        if !(styles && path.parent().is_some_and(|l| query::is_layer(stage, &l))) {
            view(stage, path)?;
        }
        let spec = query::attr_spec(stage, path, attr);
        let keys = self.keyframes(path, attr, spec, asked);
        let expr = spec.and_then(|s| s.expression.as_ref());
        let selected = self
            .selected_props
            .iter()
            .any(|(p, a)| p == path && a == attr);
        let spatial = spec.is_some_and(|s| {
            bae_anim::schema::curve_kind(attr, s) != bae_anim::CurveKind::PerDimension
        });
        // AE's PropertyValueType, and whether values interpolate (else only
        // Hold keyframes are valid).
        let sampled = query::sample_attr(stage, path, attr, Time::ZERO).or_else(|| {
            styles
                .then(|| style_field(attr).ok().map(layer_styles::Field::initial))
                .flatten()
        });
        let (value_type, interpolates) = match sampled {
            _ if self.is_layer_param(path, attr) => ("LAYER_INDEX", false),
            _ if self.is_path_param(path, attr) => ("MASK_INDEX", false),
            None => ("NO_VALUE", false),
            Some(Value::Float(_) | Value::FloatList(_)) => ("OneD", true),
            Some(Value::Int(_) | Value::Bool(_) | Value::Enum(_)) => ("OneD", false),
            Some(Value::Vec2(_)) => (if spatial { "TwoD_SPATIAL" } else { "TwoD" }, true),
            Some(Value::Vec3(_)) => (if spatial { "ThreeD_SPATIAL" } else { "ThreeD" }, true),
            Some(Value::Color(_)) => ("COLOR", true),
            Some(Value::Bezier(_)) => ("SHAPE", true),
            Some(Value::TextDocument(_)) => ("TEXT_DOCUMENT", false),
            Some(Value::PrimRef(_)) => ("LAYER_INDEX", false),
            Some(_) => ("CUSTOM_VALUE", false),
        };
        let mut info = json!({
            "selected": selected,
            "spatial": spatial,
            "valueType": value_type,
            "interpolates": interpolates,
            "expression": expr.map_or("", |e| e.source.as_str()),
            "expressionEnabled": expr.is_some_and(|e| e.enabled),
        });
        // (`json!` would copy them.)
        info["keys"] = keys;
        Ok(info)
    }

    /// `setValue` (`key` false) or `setValueAtTime` (`key` true).
    fn set(&mut self, args: &Json) -> R {
        let path = path(args, "path")?;
        let attr = string(args, "attr")?;
        let key = args.get("key").and_then(Json::as_bool).unwrap_or(false);
        let value = arg(args, "value")?;
        view(self.stage(), &path)?;
        let t = seconds(args, "time").unwrap_or_else(|| self.now(&path));
        let kt = self.key_time(&path, t);
        let animated =
            query::attr_spec(self.stage(), &path, &attr).is_some_and(|s| s.is_animated());
        if !key && animated {
            return Err(
                "After Effects error: Can not call setValue() on a property with keyframes. Use setValueAtTime() or setValueAtKey() instead."
                    .into(),
            );
        }
        if attr == "text:source" && value.is_string() && !key {
            // Characters only, the way the Type tool edits them.
            self.invoke("text.set_text", json!({ "layer": path, "text": value }))?;
        } else if self.is_layer_param(&path, &attr) {
            // AE's LAYER_INDEX: a layer of the comp by its index, 0 for none.
            let index = value.as_u64().ok_or("expected a layer index")?;
            let unset = self.reference(&path, &attr, None);
            if index == 0 && unset.is_none_or(|on| on == json!(0)) {
                self.invoke("attr.clear", json!({ "path": path, "attr": attr }))?;
            } else if index == 0 {
                // Unset is the effect's own layer: "None" as its menu says it.
                self.invoke(
                    "attr.set_at",
                    json!({ "path": path, "attr": attr, "time": kt, "value": Value::String(String::new()) }),
                )?;
            } else {
                let stage = self.stage();
                let layer = query::owning_comp(stage, &path)
                    .and_then(|c| {
                        query::comp_layers(stage, &c)
                            .get(index as usize - 1)
                            .cloned()
                    })
                    .ok_or_else(|| format!("{index} is not a layer of the composition"))?;
                self.invoke(
                    "attr.set_at",
                    json!({ "path": path, "attr": attr, "time": kt, "value": Value::PrimRef(layer) }),
                )?;
            }
        } else if self.is_path_param(&path, &attr) {
            // AE's MASK_INDEX: a mask of the layer by its index, 0 for none.
            let index = value.as_u64().ok_or("expected a mask index")?;
            let stage = self.stage();
            let of_text = self.is_text_path(&path, &attr);
            let layer = match of_text {
                true => Some(path.clone()),
                false => path.parent().and_then(|effects| effects.parent()),
            };
            let masks = layer.and_then(|l| l.child("masks").ok());
            let masks = masks.map(|m| stage.children(&m)).unwrap_or_default();
            let mask = match index {
                0 => None,
                n => Some(
                    masks
                        .get(n as usize - 1)
                        .cloned()
                        .ok_or_else(|| format!("{n} is not a mask of the layer"))?,
                ),
            };
            if of_text {
                self.invoke("text.set_path", json!({ "layer": path, "mask": mask }))?;
            } else {
                let v = mask.map_or(Value::String(String::new()), Value::PrimRef);
                self.invoke(
                    "attr.set_at",
                    json!({ "path": path, "attr": attr, "time": kt, "value": v }),
                )?;
            }
        } else {
            let template = self.sample(&path, &attr, t);
            let v = match ae_conv(self.stage(), &path, &attr) {
                // AE's menu number or 0/1.
                Some(conv) => {
                    let n = value
                        .as_f64()
                        .or_else(|| value.as_bool().map(|b| f64::from(u8::from(b))))
                        .ok_or("expected a number")?;
                    conv.import(&Value::Float(n))
                        .ok_or_else(|| format!("{n} is not a value of this property"))?
                }
                None => without_depth(
                    self.stage(),
                    &path,
                    &attr,
                    from_js(template.as_ref(), value)?,
                ),
            };
            self.invoke(
                "attr.set_at",
                json!({ "path": path, "attr": attr, "time": kt, "value": v }),
            )?;
        }
        if key && !animated {
            // The static value is in place: the stopwatch keys it at `kt`.
            self.invoke(
                "attr.set_animated",
                json!({ "path": path, "attr": attr, "animated": true, "time": kt }),
            )?;
        }
        if !args.get("untold").and_then(Json::as_bool).unwrap_or(false) {
            self.plugin_hears(&path, &attr, t)?;
        }
        Ok(Json::Null)
    }

    /// A plug-in effect whose parameter `attr` the script set at comp second
    /// `t` hears of it ([`crate::ScriptApplication::parameter_set`]); what it
    /// changes is there for the script's next line.
    fn plugin_hears(&mut self, path: &PrimPath, attr: &str, t: f64) -> Result<(), String> {
        let Some(application) = self.application else {
            return Ok(());
        };
        if bae_model::effect::param_id(attr).is_none() {
            return Ok(());
        }
        let edits = match application.parameter_set(self.stage(), path, attr, flicks(t)) {
            Ok(edits) => edits,
            Err(e) => {
                tracing::warn!("an AE plug-in did not hear of a parameter a script set: {e}");
                return Ok(());
            }
        };
        if !edits.is_empty() {
            self.invoke("attr.set_many", json!({ "edits": edits }))?;
        }
        Ok(())
    }

    fn add_key(&mut self, args: &Json) -> R {
        let path = path(args, "path")?;
        let attr = string(args, "attr")?;
        let t = seconds(args, "time").unwrap_or_else(|| self.now(&path));
        let kt = self.key_time(&path, t);
        let animated =
            query::attr_spec(self.stage(), &path, &attr).is_some_and(|s| s.is_animated());
        if animated {
            let v = self
                .sample(&path, &attr, t)
                .ok_or("the property has no value")?;
            self.invoke(
                "attr.set_at",
                json!({ "path": path, "attr": attr, "time": kt, "value": v }),
            )?;
        } else {
            if query::attr_spec(self.stage(), &path, &attr).is_none_or(|s| s.value.is_none()) {
                // Write the default first so the stopwatch has a value to key.
                if let Some(v) = self.sample(&path, &attr, t) {
                    self.invoke(
                        "attr.set_at",
                        json!({ "path": path, "attr": attr, "time": kt, "value": v }),
                    )?;
                }
            }
            self.invoke(
                "attr.set_animated",
                json!({ "path": path, "attr": attr, "animated": true, "time": kt }),
            )?;
        }
        self.plugin_hears(&path, &attr, t)?;
        let index = query::attr_spec(self.stage(), &path, &attr)
            .filter(|s| s.keyframes.contains_key(&kt))
            .map_or(0, |s| s.keyframes.range(..=kt).count());
        Ok(json!(index))
    }

    fn key_at(&self, args: &Json) -> Result<(PrimPath, String, Time), String> {
        let path = path(args, "path")?;
        let attr = string(args, "attr")?;
        let index = arg(args, "index")?.as_u64().unwrap_or(0) as usize;
        let keys = self.keys(&path, &attr);
        let t = index
            .checked_sub(1)
            .and_then(|i| keys.get(i))
            .copied()
            .ok_or_else(|| format!("keyframe index {index} is out of range (1–{})", keys.len()))?;
        Ok((path, attr, t))
    }

    fn set_layer(&mut self, args: &Json) -> R {
        let path = path(args, "path")?;
        let field = string(args, "field")?;
        let value = args.get("value").cloned().unwrap_or(Json::Null);
        let switch = |attr: &str| json!({ "layers": [&path], "attr": attr, "value": {"type": "bool", "value": value.as_bool().unwrap_or(false)} });
        match field.as_str() {
            "name" => self.invoke(
                "layer.set_name",
                json!({ "layer": path, "name": string(args, "value")? }),
            ),
            "comment" => self.invoke(
                "attr.set",
                json!({ "path": path, "attr": field, "value": {"type": "string", "value": string(args, "value")?} }),
            ),
            "enabled" | "solo" | "shy" | "locked" => self.invoke("layer.set_attr", switch(&field)),
            "threeD" => self.invoke("layer.set_attr", switch("three_d")),
            "adjustment" => self.invoke("layer.set_attr", switch("adjustment_layer")),
            "motionBlur" => self.invoke("layer.set_attr", switch("motion_blur")),
            "collapseTransformation" => {
                self.invoke("layer.set_attr", switch("collapse_transformation"))
            }
            "effectsActive" => self.invoke("layer.set_attr", switch("effects_enabled")),
            "preserveTransparency" => {
                self.invoke("layer.set_attr", switch("preserve_transparency"))
            }
            "guideLayer" => self.invoke("layer.set_attr", switch("guide")),
            "audioEnabled" => self.invoke("layer.set_attr", switch("audio_enabled")),
            "environmentLayer" => self.invoke("layer.set_attr", switch("environment_layer")),
            "quality" | "sampling" | "frame_blending" => self.invoke(
                "layer.set_attr",
                json!({ "layers": [&path], "attr": field, "value": {"type": "enum", "value": string(args, "value")?} }),
            ),
            "threeDPerChar" => {
                self.invoke("text.per_character_3d", json!({ "layers": [&path], "enabled": value }))
            }
            "timeRemapEnabled" => {
                self.invoke("layer.time_remap", json!({ "layers": [&path], "enabled": value }))
            }
            "label" => self.invoke(
                "layer.set_attr",
                json!({ "layers": [&path], "attr": "label", "value": {"type": "int", "value": value.as_f64().unwrap_or(0.0) as i64} }),
            ),
            "blendingMode" => self.invoke(
                "layer.set_attr",
                json!({ "layers": [&path], "attr": "blend_mode", "value": {"type": "enum", "value": value.as_str().unwrap_or("normal")} }),
            ),
            // AE moves the out point with it, so the layer lasts as long as it
            // did. It counts the new in point as layer time (26.2.1): that is
            // off where the layer does not start at 0 or is stretched, and
            // scripts are written for it.
            "inPoint" => {
                let to = Time(flicks(value.as_f64().ok_or("expected seconds")?).0);
                let was = query::layer_timing(self.stage(), &path);
                let long = was.out_point - was.in_point;
                let moved = was.start_time + Time((to.0 as f64 * was.stretch / 100.0) as i64) + long;
                // (A layer that ends before it starts, BAE has not.)
                let out = if was.stretch > 0.0 && moved > to { moved } else { to + long };
                self.invoke(
                    "layer.trim",
                    json!({ "layers": [&path], "in_point": to, "out_point": out }),
                )
            }
            "outPoint" => {
                let t = flicks(value.as_f64().ok_or("expected seconds")?);
                self.invoke("layer.trim", json!({ "layers": [&path], "out_point": t }))
            }
            "startTime" => {
                let old = query::layer_timing(self.stage(), &path).start_time;
                let t = flicks(value.as_f64().ok_or("expected seconds")?);
                self.invoke(
                    "layer.shift_time",
                    json!({ "layers": [&path], "delta": Time(t.0 - old.0) }),
                )
            }
            "parent" | "parentJump" => {
                let time = flicks(self.now(&path));
                self.invoke(
                    "layer.set_parent",
                    json!({ "layers": [&path], "parent": value, "keep_transform": field == "parent", "time": time }),
                )
            }
            "selected" => {
                self.generation += 1;
                self.selection_changed = true;
                self.selected.retain(|l| *l != path);
                if value.as_bool() == Some(true) {
                    self.selected.push(path);
                } else {
                    // What is selected in it goes along (AE 26.2.1).
                    let out = |p: &PrimPath| !path.is_prefix_of(p);
                    self.selected_groups.retain(|p| out(p));
                    self.selected_props.retain(|(p, _)| out(p));
                    self.selected_keys.retain(|k| out(&k.path));
                }
                Ok(Json::Null)
            }
            other => Err(format!("layer.{other} cannot be set from a script")),
        }
    }

    /// AE 26.2.1: with what is selected in it a layer is selected, too, and with a
    /// value or a puppet pin of an effect that effect.
    fn select_around(&mut self, path: &PrimPath, value: bool) {
        let stage = self.tx.stage();
        let is = |p: &PrimPath, ty: &PrimType| stage.prim(p).is_some_and(|v| v.is_a(ty));
        let effect = match path.parent() {
            _ if value && is(path, &PrimType::EFFECT) => Some(path.clone()),
            parent if is(path, &PrimType::PUPPET_PIN) => parent,
            _ => None,
        };
        if let Some(layer) = query::owning_layer(stage, path)
            && !self.selected.contains(&layer)
        {
            self.selected.push(layer);
        }
        if let Some(effect) = effect.filter(|e| !self.selected_groups.contains(e)) {
            self.selected_groups.push(effect);
        }
    }

    fn add_layer(&mut self, args: &Json) -> R {
        let comp = path(args, "comp")?;
        let mut params = json!({ "comp": comp, "kind": string(args, "kind")? });
        for (from, to) in [
            ("name", "name"),
            ("text", "text"),
            ("pixelAspect", "pixel_aspect"),
            ("source", "source"),
        ] {
            if let Some(v) = args.get(from).filter(|v| !v.is_null()) {
                params[to] = v.clone();
            }
        }
        // AE 26.2.1 has a camera or light of a script's look at `center` from the
        // comp's upper left corner, a light from half as far.
        if let Some(center) = args.get("center").and_then(Json::as_array) {
            let at = |i: usize| center.get(i).and_then(Json::as_f64).unwrap_or(0.0);
            let (width, aspect) = query::comp_info(self.stage(), &comp)
                .map_or((1920, 1.0), |info| (info.width, info.pixel_aspect));
            let zoom = bae_anim::default_camera_zoom(width, aspect);
            let far = if params["kind"] == "light" {
                zoom / 2.0
            } else {
                zoom
            };
            params["point_of_interest"] = json!([at(0), at(1), 0.0]);
            params["position_3d"] = json!([0.0, 0.0, -far]);
        }
        if let Some(c) = args.get("color").and_then(Json::as_array) {
            let n: Vec<f64> = c.iter().filter_map(Json::as_f64).collect();
            if let [r, g, b, ..] = n.as_slice() {
                params["color"] = json!([r, g, b, n.get(3).copied().unwrap_or(1.0)]);
            }
        }
        if let (Some(w), Some(h)) = (
            args.get("width").and_then(Json::as_f64),
            args.get("height").and_then(Json::as_f64),
        ) {
            params["size"] = json!([w.round().max(1.0) as u32, h.round().max(1.0) as u32]);
        }
        let out = self.invoke("layer.create", params)?;
        let layer = out
            .get("path")
            .and_then(Json::as_str)
            .ok_or("layer.create returned no path")?
            .to_owned();
        let lp = PrimPath::new(&layer).map_err(|e| e.to_string())?;
        if let Some(d) = seconds(args, "duration").filter(|d| *d > 0.0) {
            let start = query::layer_timing(self.stage(), &lp).in_point;
            self.invoke(
                "layer.trim",
                json!({ "layers": [&lp], "out_point": Time(start.0 + flicks(d).0) }),
            )?;
        }
        self.select_only(lp);
        Ok(json!(layer))
    }

    /// AE 26.2.1 selects a layer a script adds (`layers.add*`, the pre-comp
    /// layer of `precompose`, the solid `applyPreset` makes), and only it.
    fn select_only(&mut self, layer: PrimPath) {
        self.select_in_comp(vec![layer]);
    }

    /// Selects `layers` (of one comp) and nothing else in their comp. Every
    /// comp has a selection of its own (AE 26.2.1): a layer added to another
    /// comp leaves the active comp's as it is.
    fn select_in_comp(&mut self, layers: Vec<PrimPath>) {
        let stage = self.tx.stage();
        let comp = layers.first().and_then(|l| query::owning_comp(stage, l));
        self.selected
            .retain(|l| stage.has_prim(l) && query::owning_comp(stage, l) != comp);
        self.selected.extend(layers);
        self.selection_changed = true;
        self.generation += 1;
    }

    /// The selected layers still there; `comp`: only its.
    pub(crate) fn selection(&self, comp: Option<&PrimPath>) -> Vec<PrimPath> {
        let stage = self.tx.stage();
        self.selected
            .iter()
            .filter(|l| {
                stage.has_prim(l)
                    && comp.is_none_or(|c| query::owning_comp(stage, l).as_ref() == Some(c))
            })
            .cloned()
            .collect()
    }

    /// The comp `app.project.activeItem` returns.
    pub(crate) fn active_comp(&self) -> Option<&PrimPath> {
        self.opened.as_ref().or(self.env.active_comp.as_ref())
    }

    fn set_comp(&mut self, args: &Json) -> R {
        let comp = path(args, "path")?;
        let field = string(args, "field")?;
        let value = arg(args, "value")?;
        let mut params = json!({ "comp": comp });
        match field.as_str() {
            "name" => params["name"] = value.clone(),
            // Unlike Composition Settings, AE leaves the layers where they are.
            "width" | "height" => {
                params[field.as_str()] = json!(value.as_f64().unwrap_or(1.0).round() as u32);
                params["anchor"] = json!("top_left");
            }
            "pixelAspect" => params["pixel_aspect"] = value.clone(),
            "frameRate" => params["fps"] = value.clone(),
            "time" => {
                if self.access != crate::ProjectAccess::Write {
                    return Err("moving the playhead requires project write permission".into());
                }
                let info = query::comp_info(self.stage(), &comp).ok_or("expected composition")?;
                let time = info.playhead_time(flicks(value.as_f64().ok_or("expected seconds")?));
                if let Some(view) = self.env.view {
                    view.set_time(&info, time);
                }
                self.playheads.insert(comp, time);
                return Ok(Json::Null);
            }
            "duration" => {
                params["duration"] = json!(flicks(value.as_f64().ok_or("expected seconds")?))
            }
            "bgColor" => {
                let n: Vec<f64> = value
                    .as_array()
                    .map(|a| a.iter().filter_map(Json::as_f64).collect())
                    .unwrap_or_default();
                let [r, g, b] = [0, 1, 2].map(|i| n.get(i).copied().unwrap_or(0.0));
                params["bg_color"] = json!([r, g, b, 1.0]);
            }
            "displayStartTime" => {
                params["start_timecode"] = json!(flicks(value.as_f64().ok_or("expected seconds")?))
            }
            "resolutionFactor" => {
                let n: Vec<u32> = value
                    .as_array()
                    .map(|a| {
                        a.iter()
                            .filter_map(Json::as_u64)
                            .map(|x| x as u32)
                            .collect()
                    })
                    .unwrap_or_default();
                let [h, v] = [n.first(), n.get(1)].map(|x| x.copied().unwrap_or(0));
                params["resolution"] = json!([h, v]);
            }
            "shutterAngle" => params["shutter_angle"] = value.clone(),
            "shutterPhase" => params["shutter_phase"] = value.clone(),
            "motionBlurSamplesPerFrame" => params["samples_per_frame"] = value.clone(),
            "motionBlurAdaptiveSampleLimit" => params["adaptive_sample_limit"] = value.clone(),
            "preserveNestedResolution" => params["preserve_resolution"] = value.clone(),
            "dropFrame" => params["drop_frame"] = value.clone(),
            "preserveNestedFrameRate" => params["preserve_frame_rate"] = value.clone(),
            "renderer" => params["renderer"] = value.clone(),
            "workAreaStart" | "workAreaDuration" => {
                let info = query::comp_info(self.stage(), &comp).ok_or("expected composition")?;
                let t = flicks(value.as_f64().ok_or("expected seconds")?);
                let span = info.work_area.end - info.work_area.start;
                let (start, end) = if field == "workAreaStart" {
                    (t, t + span)
                } else {
                    (info.work_area.start, info.work_area.start + t)
                };
                return self.invoke(
                    "comp.set_work_area",
                    json!({ "comp": comp, "start": start, "end": end }),
                );
            }
            "motionBlur" | "frameBlending" | "draft3d" | "hideShyLayers" => {
                let switch = match field.as_str() {
                    "motionBlur" => "motion_blur",
                    "frameBlending" => "frame_blending",
                    "draft3d" => "draft_3d",
                    _ => "hide_shy_layers",
                };
                let on = value.as_bool().ok_or("expected a boolean")?;
                let nested = (self.application).is_none_or(|a| a.switches_affect_nested_comps());
                return self.invoke(
                    "comp.set_switch",
                    json!({ "comp": comp, "switch": switch, "on": on, "nested": nested }),
                );
            }
            other => return Err(format!("comp.{other} cannot be set from a script")),
        }
        self.invoke("comp.set_settings", params)
    }

    fn effect(&self, path: &PrimPath) -> R {
        let stage = self.stage();
        let v = view(stage, path)?;
        let match_name = v
            .value("match_name")
            .and_then(|m| m.as_str())
            .unwrap_or_default()
            .to_owned();
        let params: Vec<Json> = match self.definition(&v) {
            // As AE numbers them (and expressions do): without BAE's own
            // helpers, the Input Stage menu beside a layer parameter.
            Some(def) => def
                .params
                .iter()
                .filter(|p| def.plugin.is_some() || p.match_name.is_some() || !p.flags.hidden)
                .map(|p| {
                    json!({
                        "name": p.name,
                        "matchName": p.match_name,
                        "attr": bae_model::effect::param_attr(p.id),
                        "range": param_range(&p.kind),
                        "menu": match &p.kind {
                            bae_model::ParamKind::Popup { options } => json!(options),
                            _ => Json::Null,
                        },
                    })
                })
                .collect(),
            None => {
                let mut attrs: Vec<&str> = v
                    .attr_names()
                    .into_iter()
                    .filter(|a| a.starts_with("param:"))
                    .collect();
                attrs.sort_unstable();
                attrs
                    .into_iter()
                    .map(|a| json!({ "name": a, "matchName": Json::Null, "attr": a }))
                    .collect()
            }
        };
        Ok(json!({
            "name": query::display_name(&v),
            "matchName": match_name,
            "enabled": bool_attr(&v, "enabled", true),
            "params": params,
            "pointSpace": bae_model::effect::point_space(stage, path),
        }))
    }
}

/// What AE says of an effect parameter's least and greatest value and unit
/// (`property_data.js` has the other properties').
fn param_range(kind: &bae_model::ParamKind) -> Json {
    use bae_model::ParamKind;
    let plain = |unit: &str, expression: bool| json!({"unit": unit, "varies": expression, "expression": expression});
    let range = |unit: &str| match kind.range() {
        Some([min, max]) => {
            json!({"min": min, "max": max, "unit": unit, "varies": true, "expression": true})
        }
        None => plain(unit, true),
    };
    match kind {
        ParamKind::Slider { display, .. } => {
            let unit = match display.as_str() {
                "percent" | "fraction" => "%",
                "pixels" => "px",
                "degrees" => "deg",
                _ => "",
            };
            range(unit)
        }
        ParamKind::Checkbox | ParamKind::Popup { .. } | ParamKind::Color => range(""),
        ParamKind::Angle => plain("deg", true),
        ParamKind::Point | ParamKind::Point3d => plain("px", true),
        ParamKind::Layer | ParamKind::Path => plain("", false),
        _ => plain("", true),
    }
}

/// A run's changes as its evaluators see them ([`RunState::catch_up`]).
#[derive(Default)]
pub(crate) struct Seen {
    /// The [`RunMark`] they belong to (0: none yet).
    run: u64,
    changes: Vec<Change>,
    /// How many of the transaction's changes `changes` covers.
    raw: usize,
}

/// Identifies the run, kept in its transaction: a layer stack edit drops it
/// (that edit changes the project without changes), and the run counts as a
/// new one whose evaluators start over.
pub(crate) struct RunMark(pub(crate) u64);

impl Default for RunMark {
    fn default() -> Self {
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        Self(NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed))
    }
}

/// Prims this transaction moved (`from`, `to`), oldest first, as of `seen`
/// of its changes ([`Transaction::memo`]).
#[derive(Default)]
struct Moves {
    seen: usize,
    list: Vec<(PrimPath, PrimPath)>,
}

/// `args` with the paths of prims that a command of this run moved since the
/// script got them (`comp.parentFolder = …` moves the comp and its layers)
/// forwarded to where the prims are now: AE's objects stay valid when their
/// item moves. Layers a precompose moved are not followed: AE's objects of
/// them become invalid. `None` when nothing needs forwarding.
fn forward_moves(s: &mut RunState<'_, '_, '_>, args: &Json) -> Option<Json> {
    let mut moves = std::mem::take(s.tx.memo::<Moves>());
    for change in &s.tx.changes()[moves.seen..] {
        if let Change::PrimMoved { from, to } = change
            && from != to
            && !query::is_layer(s.tx.stage(), to)
        {
            moves.list.push((from.clone(), to.clone()));
        }
    }
    moves.seen = s.tx.changes().len();
    let stage = s.tx.stage();
    let out = (!moves.list.is_empty() && holds_moved(stage, &moves.list, args)).then(|| {
        let mut args = args.clone();
        forward(stage, &moves.list, &mut args);
        args
    });
    *s.tx.memo::<Moves>() = moves;
    out
}

/// Where the prim `text` names is now, when a move left `text` behind.
fn moved(stage: &Stage, moves: &[(PrimPath, PrimPath)], text: &str) -> Option<PrimPath> {
    let path = PrimPath::new(text).ok()?;
    if !moves.iter().any(|(from, _)| from.is_prefix_of(&path)) || stage.has_prim(&path) {
        return None;
    }
    Some(
        moves
            .iter()
            .fold(path, |p, (from, to)| p.reparent(from, to).unwrap_or(p)),
    )
}

fn holds_moved(stage: &Stage, moves: &[(PrimPath, PrimPath)], v: &Json) -> bool {
    match v {
        Json::String(text) => text.starts_with('/') && moved(stage, moves, text).is_some(),
        Json::Array(items) => items.iter().any(|v| holds_moved(stage, moves, v)),
        Json::Object(map) => map.values().any(|v| holds_moved(stage, moves, v)),
        _ => false,
    }
}

fn forward(stage: &Stage, moves: &[(PrimPath, PrimPath)], v: &mut Json) {
    match v {
        Json::String(text) if text.starts_with('/') => {
            if let Some(p) = moved(stage, moves, text) {
                *text = p.as_str().to_owned();
            }
        }
        Json::Array(items) => items.iter_mut().for_each(|v| forward(stage, moves, v)),
        Json::Object(map) => map.values_mut().for_each(|v| forward(stage, moves, v)),
        _ => {}
    }
}

/// The Layer Styles tree scripts build: Blending Options (its Advanced
/// Blending nested, as in AE) and each style with its values.
fn style_table() -> Json {
    let field = |f: &layer_styles::Field| json!({"attr": param_attr(f.id), "matchName": f.match_name, "name": f.name});
    let (light, advanced): (Vec<_>, Vec<_>) = layer_styles::GROUPS[0]
        .fields
        .iter()
        .partition(|f| f.match_name.starts_with("ADBE Global"));
    json!({
        "blending": {
            "top": light.into_iter().map(field).collect::<Vec<_>>(),
            "advanced": advanced.into_iter().map(field).collect::<Vec<_>>(),
        },
        "styles": layer_styles::GROUPS[1..]
            .iter()
            .map(|g| json!({"token": g.token, "name": g.name, "fields": g.fields.iter().map(field).collect::<Vec<_>>()}))
            .collect::<Vec<_>>(),
    })
}

fn style_field(attr: &str) -> Result<&'static layer_styles::Field, String> {
    bae_model::effect::param_id(attr)
        .and_then(layer_styles::field_by_id)
        .ok_or_else(|| format!("{attr} is not a layer style value"))
}

/// `v` of a layer as AE has it (26.2.1): the Position and the Anchor Point of a layer that is not
/// 3D have no depth, whatever an expression or a script gives them, and its Scale's is 100.
fn without_depth(stage: &Stage, path: &PrimPath, attr: &str, v: Value) -> Value {
    let depth = match attr {
        "transform:position" | "transform:anchor_point" => 0.0,
        "transform:scale" => 100.0,
        _ => return v,
    };
    let flat = || {
        let aimed = matches!(
            query::layer_kind(stage, path).as_deref(),
            Some("camera" | "light")
        );
        let three_d = stage
            .prim(path)
            .is_some_and(|l| bool_attr(&l, "three_d", false));
        query::is_layer(stage, path) && !aimed && !three_d
    };
    match v {
        Value::Vec3([x, y, _]) if flat() => Value::Vec3([x, y, depth]),
        v => v,
    }
}

/// The style value `attr` of a layer's styles, at `path` whether the layer has them yet or not.
fn style_value(path: &PrimPath, attr: &str) -> Option<&'static layer_styles::Field> {
    (path.name() == layer_styles::PRIM)
        .then(|| style_field(attr).ok())
        .flatten()
}

/// A style value as AE scripts read it: switches 0/1, menus numbers.
fn style_to_script(field: &layer_styles::Field, value: &Value) -> Json {
    match (field.kind, value) {
        (layer_styles::Control::Switch(_), v) => json!(u8::from(v.as_bool() == Some(true))),
        (_, v) => to_js(v),
    }
}

fn style_from_script(field: &layer_styles::Field, js: &Json) -> Result<Value, String> {
    use layer_styles::Control;
    let number = || {
        js.as_f64()
            .ok_or_else(|| format!("expected a number, got {js}"))
    };
    Ok(match field.kind {
        Control::Switch(_) => Value::Bool(
            js.as_bool()
                .map_or_else(|| number().map(|n| n != 0.0), Ok)?,
        ),
        Control::Menu(..) => Value::Int(number()? as i64),
        Control::Number(..) | Control::Angle(_) => Value::Float(number()?),
        _ => from_js(Some(&field.initial()), js)?,
    })
}

/// AE's integer id of an item or layer (`item.id`, `itemByID`,
/// `Layer.id`): the same as plug-ins see ([`Stage::persistent_id`]).
fn prim_id(stage: &Stage, path: &PrimPath) -> u64 {
    stage.persistent_id(path) as u64
}

fn asked(args: &Json) -> crate::lists::Asked {
    let number = |key: &str| args[key].as_u64().map_or(0, |n| n as usize);
    crate::lists::Asked {
        at: number("at"),
        count: number("count"),
    }
}

/// Answers one `__host(method, args)` call.
pub(crate) fn call(s: &mut RunState<'_, '_, '_>, method: &str, args: &Json) -> R {
    let out = answer(s, method, args);
    s.lists.follow(s.tx);
    out
}

fn answer(s: &mut RunState<'_, '_, '_>, method: &str, args: &Json) -> R {
    let forwarded = forward_moves(s, args);
    let args = forwarded.as_ref().unwrap_or(args);
    if s.access == crate::ProjectAccess::None
        && !matches!(
            method,
            "log" | "alert" | "undoGroup" | "endUndoGroup" | "blendModes" | "locale" | "os"
        )
    {
        return Err("this plugin has no project access".into());
    }
    match method {
        // The system's file and folder dialogs from a session (`__uiWait`
        // has no ScriptUI there).
        "desktopDialog" => {
            let desktop = s.application.ok_or("application services are unavailable for this script")?;
            let op = string(args, "op")?;
            match op.as_str() {
                "folder" | "pickFile" => desktop.call(&s.scope, s.stage(), &op, &args["args"]),
                // Menu commands, Save and Render need the app's window: they
                // run right after this run of the session.
                "menu" | "save" | "render" => desktop.call(
                    &s.scope,
                    s.stage(),
                    "post",
                    &json!({"op": op, "args": args["args"].clone()}),
                ),
                // After the run too; the others would leave the script with
                // the project that goes.
                "replaceProject" if args["args"]["how"] == "close" => {
                    desktop.call(&s.scope, s.stage(), "closeProject", &args["args"])
                }
                _ => Err(format!("{op} is not available in a script session")),
            }
        }
        // File.fs and Folder.fs are also available to scripts without a
        // desktop, e.g. a preset with an absolute path.
        "application" if args["op"] == "knownFolder" && args["args"]["name"] == "fs" => {
            Ok(json!(if cfg!(windows) {
                "Windows"
            } else if cfg!(target_os = "macos") {
                "Macintosh"
            } else {
                "Unix"
            }))
        }
        "application" => {
            let desktop = s.application.ok_or("application services are unavailable for this script")?;
            let op = string(args, "op")?;
            let given = &args["args"];
            if op == "photoshop" {
                let params = desktop.call(&s.scope, s.stage(), &op, given)?;
                let id = "item.import_photoshop";
                let cmd = (s.env.commands)(id).ok_or_else(|| format!("{id} unavailable"))?;
                s.generation += 1;
                return cmd.run_json(s.tx, params).map_err(|e| e.to_string());
            }
            if !matches!(op.as_str(), "import" | "replaceFile" | "setProxy") {
                return desktop.call(&s.scope, s.stage(), &op, given);
            }
            // Only the host can produce a file's scoped, probed import
            // descriptor, so the commands that take one run from here.
            let file = if given["path"].is_null() {
                Json::Null
            } else {
                desktop.call(&s.scope, s.stage(), "import", given)?
            };
            let item = &given["item"];
            let (id, params) = match op.as_str() {
                "import" => ("item.import", json!({ "files": [file] })),
                "replaceFile" => {
                    let keep = given["keep"] == true;
                    let params = json!({ "item": item, "file": file, "keep_name": keep,
                        "keep_interpretation": keep });
                    ("item.replace_file", params)
                }
                _ => ("item.set_proxy", json!({ "items": [item], "file": file })),
            };
            let cmd = (s.env.commands)(id).ok_or_else(|| format!("{id} unavailable"))?;
            let out = cmd.run_json(s.tx, params).map_err(|e| e.to_string())?;
            s.generation += 1;
            Ok(out["items"][0].clone())
        }
        "blendModes" => Ok(json!(bae_model::schema::BLEND_MODES)),
        "os" => Ok(json!(match std::env::consts::OS {
            "windows" => "Windows",
            "macos" => "Mac OS",
            os => os,
        })),
        "locale" => Ok(json!(s.application.map_or("en_US", |app| app.locale()))),
        "context" => Ok(json!({
            "activeComp": s.active_comp().map(PrimPath::as_str),
            "selected": s.selection(None).iter().map(PrimPath::as_str).collect::<Vec<_>>(),
            "selectedProps": s.selected_props.iter().map(|(p, a)| json!([p, a])).collect::<Vec<_>>(),
            "selectedGroups": s.selected_groups.iter().map(PrimPath::as_str).collect::<Vec<_>>(),
            "selectedItems": s.selected_items.iter().filter(|i| s.stage().has_prim(i)).map(PrimPath::as_str).collect::<Vec<_>>(),
            "version": env!("CARGO_PKG_VERSION"),
            "file": s.file,
            "changed": !s.tx.changes().is_empty(),
            "revision": s.stage().revision() + s.tx.changes().len() as u64,
        })),
        // `$.evalFile` / `#include`: a script file's text as JavaScript
        // (JSXBIN decoded in memory).
        "scriptText" => Ok(json!(crate::engine::script_text(&string(args, "source")?)?)),
        "clearOutput" => {
            s.report.log.clear();
            Ok(Json::Null)
        }
        "log" | "alert" => {
            const MAX_ENTRIES: usize = 256;
            const MAX_BYTES: usize = 64 * 1024;
            if s.report.log.len() + s.report.alerts.len() < MAX_ENTRIES && s.output_bytes < MAX_BYTES {
                let text = args.get("text").and_then(Json::as_str).unwrap_or_default();
                let text = &text[..text.floor_char_boundary((MAX_BYTES - s.output_bytes).min(text.len()))];
                s.output_bytes += text.len();
                if method == "alert" {
                    s.report.alerts.push(text.to_owned());
                } else {
                    tracing::info!(target: "script", "{text}");
                    s.report.log.push(text.to_owned());
                }
            }
            Ok(Json::Null)
        }
        "scheduleTask" | "cancelTask" if s.application.is_some() => {
            let sessions = s.sessions.ok_or("script sessions are unavailable")?;
            if method == "scheduleTask" {
                let place = match (s.window, s.engine_name) {
                    (Some(id), _) => crate::sessions::TaskPlace::Window(id),
                    (None, Some(name)) => crate::sessions::TaskPlace::Session(name.to_owned()),
                    (None, None) => crate::sessions::TaskPlace::Main,
                };
                sessions.schedule(args, place, s.file.as_deref(), &s.scope)
            } else {
                sessions.cancel(args["id"].as_u64().ok_or("invalid task id")?);
                Ok(Json::Null)
            }
        }
        // Whether tasks of this interactive run are still to come.
        "tasksLeft" => Ok(json!(
            s.window
                .zip(s.sessions)
                .is_some_and(|(id, sessions)| sessions.has_tasks(id))
        )),
        "undoGroup" => {
            let name = string(args, "name").unwrap_or_default();
            if s.report.undo_group.is_none() {
                s.report.undo_group = Some(name.clone());
            }
            // The step is named after the first group, as AE's Edit menu
            // names it ("Undo <group>").
            if !s.undo.named && !name.is_empty() {
                s.tx.set_undo_label(name);
                s.undo.named = true;
            }
            s.undo.depth = s.undo.depth.saturating_add(1);
            Ok(Json::Null)
        }
        "endUndoGroup" => {
            s.undo.depth = s.undo.depth.saturating_sub(1);
            Ok(Json::Null)
        }
        #[cfg(test)]
        "allAnew" => Ok(crate::lists::tests::all_anew(s.stage())),
        #[cfg(test)]
        "pathNow" => Ok(args["path"].clone()),
        // The members from `at` on of a list the script counts in ([`crate::lists`]).
        "items" => {
            let folder = args["of"].is_string().then(|| path(args, "of"));
            let (folder, asked) = (folder.transpose()?, asked(args));
            let (lists, stage) = s.lists();
            Ok(lists.items(stage, folder.as_ref(), &asked))
        }
        "layers" => {
            let asked = asked(args);
            let (lists, stage) = s.lists();
            if args["layer"].is_string() {
                return lists.layers_from(stage, &path(args, "layer")?, asked.count);
            }
            let comp = path(args, "of")?;
            match args["named"].as_str() {
                Some(name) => lists.layer_named(stage, &comp, name),
                None => lists.layers(stage, &comp, &asked),
            }
        }
        "item" => item(s.stage(), &path(args, "path")?),
        "primId" => Ok(json!(prim_id(s.stage(), &path(args, "path")?))),
        "primById" => {
            let id = args["id"].as_u64().ok_or("expected an id")?;
            let stage = s.stage();
            // (Those that BAE numbered. Others have one made of what they are.)
            let numbered = stage.ae_ids();
            if let Some((path, _)) = numbered.iter().find(|(_, of)| **of as u64 == id) {
                return Ok(json!(path));
            }
            Ok(stage
                .traverse()
                .into_iter()
                .find(|p| prim_id(stage, p) == id)
                .map_or(Json::Null, |p| json!(p.as_str())))
        }
        // `app.project.bitsPerChannel = …` (checked by the prelude as AE
        // does); a working space BAE does not offer is None, as AE sets an
        // unknown name.
        "setProjectSettings" => {
            let offered = bae_motion::project_settings::working_spaces(s.stage());
            let space = args["workingSpace"].as_str().map(|n| {
                let known = offered.iter().any(|o| o == n);
                if known { n } else { "" }
            });
            s.invoke(
                "project.set_settings",
                json!({
                    "bit_depth": args["bitsPerChannel"].as_u64().map(|b| b.to_string()),
                    "blend_colors_using_gamma_1": args["linearBlending"].as_bool(),
                    "color_engine": args["ocio"].as_bool().map(|on| if on { "ocio" } else { "adobe" }),
                    "ocio_configuration": args["ocioConfiguration"].as_str(),
                    "working_space": space,
                    "working_gamma": args["workingGamma"].as_f64(),
                    "linearize": args["linearizeWorkingSpace"].as_bool(),
                    "time_display": args["timeDisplay"].as_str(),
                    "expression_engine": args["expressionEngine"].as_str(),
                    "gpu_acceleration": args["gpu"].as_bool(),
                }),
            )
        }
        // `trackMatteType`, `trackMatteLayer`, `isTrackMatte` (AE 2023+).
        "trackMatte" => {
            let layer = path(args, "path")?;
            let (lists, stage) = s.lists();
            let v = view(stage, &layer)?;
            let comp = query::owning_comp(stage, &layer).ok_or("the layer is not in a comp")?;
            let (own, is_one) = lists.mattes(stage, &comp, &layer)?;
            Ok(json!({
                "type": query::static_value(&v, "track_matte").and_then(|t| t.as_str().map(str::to_owned)),
                "layer": own,
                "isMatte": is_one,
            }))
        }
        "soloed" => {
            let moves = s.tx.memo::<Moves>().list.clone();
            let (lists, stage) = s.lists();
            let now = |path: &PrimPath| moved(stage, &moves, path.as_str());
            lists.soloed(stage, &path(args, "path")?, &now)
        }
        "cameras" => {
            let (lists, stage) = s.lists();
            lists.cameras(stage, &path(args, "path")?)
        }
        "usedIn" => {
            let (lists, stage) = s.lists();
            lists.used_in(stage, &path(args, "path")?)
        }
        "hasAudio" => {
            let moves = s.tx.memo::<Moves>().list.clone();
            let (lists, stage) = s.lists();
            let now = |path: &PrimPath| moved(stage, &moves, path.as_str());
            let item = path(args, "path")?;
            let has = lists.has_audio(stage, &item, &now, &mut Default::default());
            has.map(Json::Bool)
        }
        // `app.project.bitsPerChannel` …
        "projectSettings" => {
            let project = PrimPath::new(bae_motion::project_settings::PROJECT).expect("valid");
            let value = |attr: &str| {
                s.stage()
                    .prim(&project)
                    .and_then(|v| query::static_value(&v, attr))
                    .or_else(|| {
                        bae_model::schema::attr_def(&PrimType::PROJECT, attr)
                            .and_then(|d| d.default.to_value())
                    })
            };
            let flag = |attr: &str| value(attr).and_then(|v| v.as_bool()).unwrap_or(false);
            let word = |attr: &str| value(attr).and_then(|v| v.as_str().map(str::to_owned));
            let space = value("working_space")
                .and_then(|v| v.as_str().map(str::to_owned))
                .filter(|v| !v.is_empty());
            let colors = bae_motion::project_settings::management(s.stage());
            Ok(json!({
                "ocio": colors.is_ocio(),
                "ocioConfiguration": colors.configuration(),
                "bitsPerChannel": bae_motion::project_settings::bit_depth(s.stage()),
                "linearBlending": flag("blend_colors_using_gamma_1"),
                "workingSpace": space.as_deref().unwrap_or("None"),
                "workingGamma": bae_motion::project_settings::working_gamma(s.stage()),
                "linearizeWorkingSpace": flag("linearize"),
                "timeDisplay": word("time_display"),
                "expressionEngine": word("expression_engine"),
                "gpu": !bae_motion::project_settings::software_only(s.stage()),
            }))
        }
        // AE's words for what is wrong with the expression; empty: nothing.
        "expressionError" => {
            let (prim, attr) = (path(args, "path")?, string(args, "attr")?);
            s.catch_up();
            let at = flicks(s.now(&prim));
            let error = s.evaluator.expression_error(s.tx.stage(), &prim, &attr, at);
            Ok(json!(error.unwrap_or_default()))
        }
        "fixExpressions" => {
            if s.access != crate::ProjectAccess::Write {
                return Err("this plugin requires project write permission".into());
            }
            let (old, new) = (string(args, "old")?, string(args, "new")?);
            let fixed = if s.tx.by_user() {
                s.tx.lift_locks(|tx| bae_anim::fix_expressions(tx, &old, &new))
            } else {
                bae_anim::fix_expressions(s.tx, &old, &new)
            };
            s.generation += 1;
            Ok(json!(fixed.len()))
        }
        "essentials" => Ok(crate::essential::list(s.stage(), &path(args, "comp")?)),
        "canPublish" => {
            let (comp, prim) = (path(args, "comp")?, path(args, "path")?);
            let attr = string(args, "attr")?;
            Ok(json!(crate::essential::can_publish(s.stage(), &comp, &prim, &attr)))
        }
        "alternateSource" => {
            let layer = path(args, "layer")?;
            Ok(crate::essential::alternate(s.stage(), &layer, &string(args, "attr")?))
        }
        "workingSpaces" => {
            let offered = bae_motion::project_settings::working_spaces(s.stage());
            Ok(offered.into_iter().filter(|n| !n.is_empty()).collect())
        }
        "fonts" => crate::fonts::installed(args),
        "usedFonts" => Ok(crate::fonts::used(s.stage())),
        "replaceFont" => crate::fonts::replace(s, &string(args, "from")?, &string(args, "to")?),
        // What TextDocument.resetCharStyle and resetParagraphStyle bring.
        "textDefaults" => Ok(crate::convert::text_to_js(&bae_model::TextDocument::new(
            "",
            bae_motion::text::DEFAULT_FONT,
            bae_motion::text::DEFAULT_SIZE,
        ))),
        // A TextDocument's characterRange, paragraphRange and composedLineRange.
        "textRead" => crate::text_ranges::read(args),
        "textWrite" => crate::text_ranges::write(args),
        "textPaste" => crate::text_ranges::paste(args),
        "textLines" => crate::text_ranges::lines(args),
        // `Property.isModified`: animated, or not at the value it starts
        // with. One whose start is not known counts as changed.
        "isModified" => {
            let (prim, attr) = (path(args, "path")?, string(args, "attr")?);
            let spec = query::attr_spec(s.stage(), &prim, &attr);
            if spec.is_some_and(|a| a.is_animated() || a.expression.is_some()) {
                return Ok(json!(true));
            }
            let start = s.starting_value(&prim, &attr);
            let now = s.sample(&prim, &attr, s.now(&prim));
            // A layer that has no styles yet has AE's, as they start.
            let now = now.or_else(|| style_value(&prim, &attr).map(layer_styles::Field::initial));
            Ok(json!(start.is_none() || now != start))
        }
        // `AVItem.proxySource`: the proxy's own footage.
        "proxy" => {
            let item = path(args, "path")?;
            let proxy = bae_model::asset::proxy_of(s.stage(), &item).ok_or("no proxy")?;
            Ok(asset(&view(s.stage(), &proxy)?))
        }
        "selectItem" => {
            let item = path(args, "path")?;
            s.selected_items.retain(|i| *i != item);
            if args["value"].as_bool() == Some(true) {
                s.selected_items.push(item);
            }
            s.selection_changed = true;
            s.generation += 1;
            Ok(Json::Null)
        }
        // Null once a later edit removed it.
        "nameOf" => Ok(s
            .stage()
            .prim(&path(args, "path")?)
            .map_or(Json::Null, |v| json!(query::display_name(&v)))),
        "pathInfo" => path_info(s.stage(), &path(args, "path")?),
        "copyLayersToComp" => {
            let layers: Vec<PrimPath> = serde_json::from_value(arg(args, "layers")?.clone())
                .map_err(|e| e.to_string())?;
            let comp = path(args, "comp")?;
            if !view(s.stage(), &comp)?.is_a(&PrimType::COMP)
                || layers.iter().any(|p| !query::is_layer(s.stage(), p)) {
                return Err("expected layers and a destination composition".into());
            }
            let names: Vec<String> =
                layers.iter().map(|l| query::display_name_of(s.stage(), l)).collect();
            let copied = bae_motion::layer::copy_layers(s.stage(), &layers, Time::ZERO);
            let out = s.invoke("layer.paste", json!({"layers": copied, "comp":comp}))?;
            // `Layer.copyToComp` keeps the names, unlike a paste (AE 26.2).
            if args["keepNames"].as_bool() == Some(true) {
                for (path, name) in out["paths"].as_array().into_iter().flatten().zip(names) {
                    let value = Value::String(name);
                    s.invoke("attr.set", json!({"path": path, "attr": "name", "value": value}))?;
                }
            }
            Ok(out["paths"].clone())
        }
        "layer" => layer(s.stage(), &path(args, "path")?),
        // (With a few keyframes of a long list, where the script was or the first.)
        "prop" => {
            let mut asked = asked(args);
            asked.count = 4;
            s.prop(&path(args, "path")?, &string(args, "attr")?, &asked)
        }
        "keys" => {
            let (path, attr) = (path(args, "path")?, string(args, "attr")?);
            let spec = query::attr_spec(s.stage(), &path, &attr);
            Ok(s.keyframes(&path, &attr, spec, &asked(args)))
        }
        // How much of its layer a layer parameter reads: the menu beside it.
        "layerSource" => {
            use bae_model::effect::{LAYER_STAGES, layer_stage_id, param_attr};
            let (p, attr) = (path(args, "path")?, string(args, "attr")?);
            let is_layer = |p: &bae_model::EffectParamDef| {
                matches!(p.kind, bae_model::ParamKind::Layer).then_some(p.id)
            };
            let Some(id) = s.effect_param(&p, &attr, is_layer).flatten() else {
                return Ok(Json::Null);
            };
            let menu = param_attr(layer_stage_id(id));
            if let Some(value) = args.get("value") {
                let n = value.as_i64().filter(|n| (1..=LAYER_STAGES.len() as i64).contains(n));
                let n = n.ok_or("layerSource is 1 (source), 2 (masks) or 3 (effects and masks)")?;
                s.invoke("attr.set", json!({"path": p, "attr": menu, "value": Value::Int(n)}))?;
            }
            let set = s.stage().prim(&p).and_then(|v| v.value(&menu).cloned());
            let first = || s.effect_param(&p, &menu, |p| p.default.clone()).flatten();
            let set = set.or_else(first).and_then(|v| v.as_f64());
            Ok(json!(set.map_or(1, |n| n.round() as i64)))
        }
        "selectProp" => {
            let (p, attr) = (path(args, "path")?, string(args, "attr")?);
            s.generation += 1;
            s.selection_changed = true;
            s.selected_props.retain(|(q, a)| *q != p || *a != attr);
            if args["value"].as_bool() == Some(true) {
                s.select_around(&p, true);
                s.selected_props.push((p, attr));
            }
            Ok(Json::Null)
        }
        "selectGroup" => {
            let p = path(args, "path")?;
            s.generation += 1;
            s.selection_changed = true;
            s.selected_groups.retain(|q| *q != p);
            if args["value"].as_bool() == Some(true) {
                s.select_around(&p, false);
                s.selected_groups.push(p);
            }
            Ok(Json::Null)
        }
        // `app.executeCommand(id)`: Edit's Copy, Cut, Paste and Duplicate run
        // here, in the run's transaction (a CEP session's too), so the script
        // reads the result at once; `false` for every other command.
        "scriptCommand" => {
            let Some(desktop) = s.application else {
                return Ok(json!(false));
            };
            let item = desktop.call(&s.scope, s.stage(), "menuItem", args)?;
            s.edit_command(item["action"].as_str().unwrap_or_default())
        }
        "selectKey" => {
            let (p, attr, time) = s.key_at(args)?;
            let key = bae_motion::keys::KeyRef::new(p, attr, time);
            s.generation += 1;
            s.selection_changed = true;
            s.selected_keys.retain(|k| *k != key);
            if args["value"].as_bool() == Some(true) {
                s.select_around(&key.path, false);
                s.selected_keys.push(key);
            }
            Ok(Json::Null)
        }
        // `layer.sourceRectAtTime(t, extents)`: [left, top, width, height].
        "sourceRect" => {
            let p = path(args, "path")?;
            let comp = query::owning_comp(s.stage(), &p).ok_or("the layer is in no comp")?;
            let t = seconds(args, "time").unwrap_or_else(|| s.now(&p));
            s.catch_up();
            let evaluated = s
                .evaluator
                .evaluate_comp(s.tx.stage(), &comp, flicks(t))
                .map_err(|e| e.to_string())?;
            let layer = evaluated
                .layers
                .iter()
                .find(|l| l.path == p)
                .ok_or("the layer is not in its comp")?;
            let extents = args["extents"].as_bool() == Some(true);
            Ok(json!(bae_anim::layer_source_rect(&evaluated, layer, extents)))
        }
        // `layer.sourcePointToComp(point)` (`toComp`) and `compPointToSource`.
        "layerPoint" => {
            let p = path(args, "path")?;
            let comp = query::owning_comp(s.stage(), &p).ok_or("the layer is in no comp")?;
            let t = seconds(args, "time").unwrap_or_else(|| s.now(&p));
            s.catch_up();
            let evaluated = s
                .evaluator
                .evaluate_comp(s.tx.stage(), &comp, flicks(t))
                .map_err(|e| e.to_string())?;
            let layer = evaluated
                .layers
                .iter()
                .find(|l| l.path == p)
                .ok_or("the layer is not in its comp")?;
            let point = arg(args, "point")?.as_array().ok_or("expected a point")?;
            let c = |i: usize| point.get(i).and_then(Json::as_f64).unwrap_or(0.0);
            let m = if args["toComp"].as_bool() == Some(true) {
                layer.world_matrix
            } else {
                layer.world_matrix.inverse()
            };
            let v = m.transform_point3(bae_anim::glam::DVec3::new(c(0), c(1), c(2)));
            Ok(if point.len() > 2 { json!([v.x, v.y, v.z]) } else { json!([v.x, v.y]) })
        }
        // `comp.openInViewer()`.
        "openComp" => {
            let comp = path(args, "path")?;
            if let Some(view) = s.env.view {
                view.open_comp(&comp);
            }
            // The selection belongs to the comp that was active (the
            // Timeline clears it too).
            if s.opened.as_ref().or(s.env.active_comp.as_ref()) != Some(&comp) {
                s.selected.clear();
                s.selected_props.clear();
                s.selected_keys.clear();
            }
            s.generation += 1;
            s.opened = Some(comp);
            Ok(Json::Null)
        }
        "sample" => {
            let (p, attr) = (path(args, "path")?, string(args, "attr")?);
            if let Some(style) = style_value(&p, &attr).filter(|_| !s.stage().has_prim(&p)) {
                return Ok(style_to_script(style, &style.initial()));
            }
            view(s.stage(), &p)?;
            let t = seconds(args, "time").unwrap_or_else(|| s.now(&p));
            let value = if args["preExpression"].as_bool() == Some(true) {
                s.sample(&p, &attr, t)
            } else {
                s.evaluate(&p, &attr, t)?
            };
            if let Some(on) = s.reference(&p, &attr, value.as_ref()) {
                return Ok(on);
            }
            let value = value.map(|v| without_depth(s.stage(), &p, &attr, v));
            Ok(match value {
                Some(v) => to_script(s.stage(), &p, &attr, &v),
                // No layer chosen (a light's).
                None if s.is_layer_param(&p, &attr) => json!(0),
                None => Json::Null,
            })
        }
        // (The members asked for: [`parts`].)
        "effects" | "masks" => {
            let ty = match method {
                "effects" => PrimType::EFFECT,
                _ => PrimType::MASK,
            };
            let folder = path(args, "path")?.child(method).map_err(|e| e.to_string())?;
            let stage = s.stage();
            let all = stage.children_of_type(&folder, &ty);
            Ok(parts(args, &all, |p| p, |p| {
                let v = stage.prim(p);
                let match_name = v.as_ref().and_then(|v| v.value("match_name")?.as_str());
                json!({
                    "path": p,
                    "name": v.as_ref().map(query::display_name),
                    "matchName": match_name,
                })
            }))
        }
        // A layer's motion trackers, and the points of one.
        "trackers" | "trackPoints" => {
            let (stage, of) = (s.stage(), path(args, "path")?);
            let all = match method {
                "trackers" => bae_motion::tracker::trackers(stage, &of),
                _ => bae_motion::tracker::points(stage, &of),
            };
            Ok(parts(args, &all, |p| p, |p| {
                let name = stage.prim(p).map(|v| query::display_name(&v));
                json!({ "path": p, "name": name })
            }))
        }
        "effect" => s.effect(&path(args, "path")?),
        // A Puppet effect's engine and pins (`puppet.js`).
        "puppet" => {
            let (stage, effect) = (s.stage(), path(args, "path")?);
            let pins = bae_motion::puppet::pins_of(stage, &effect);
            let pins = pins.iter().filter_map(|p| {
                let v = stage.prim(p)?;
                let word = |attr: &str, unset: &str| {
                    let word = query::static_value(&v, attr);
                    let word = word.as_ref().and_then(Value::as_str);
                    word.filter(|w| !w.is_empty()).unwrap_or(unset).to_owned()
                };
                Some(json!({
                    "path": p,
                    "name": query::display_name(&v),
                    "kind": word("pin_type", "position"),
                    "mesh": word("mesh", "Mesh 1"),
                    "placed": v.value("rest").is_some(),
                }))
            });
            Ok(json!({
                "legacy": bae_motion::puppet::is_legacy(stage, &effect),
                "pins": pins.collect::<Vec<_>>(),
            }))
        }
        "set" => s.set(args),
        // After several values at once (`setValuesAtTimes`), at the comp's time.
        "pluginHears" => {
            let (path, attr) = (path(args, "path")?, string(args, "attr")?);
            s.plugin_hears(&path, &attr, s.now(&path))?;
            Ok(Json::Null)
        }
        "aeItems" => {
            let (stage, folder) = (s.stage(), path(args, "path")?);
            let mut all = stage.children(&folder);
            all.retain(|p| ae_item_name(stage, p).is_some());
            Ok(parts(args, &all, |p| p, |p| ae_item(stage, p)))
        }
        // `app.effects`: AE's list of installed effects.
        "effectList" => Ok(Json::Array(s.effect_defs.as_ref().map_or_else(Vec::new, |defs| {
            defs.snapshot()
                .iter()
                .map(|e| {
                    let d = e.item();
                    json!({"displayName": d.name, "matchName": d.match_name, "category": d.category, "version": ""})
                })
                .collect()
        }))),
        // The least and greatest number a property's values can be, `null`
        // where there is no limit ([`bae_anim::value_range`]).
        "range" => {
            let (p, attr) = (path(args, "path")?, string(args, "attr")?);
            let range = match s.stage().prim(&p) {
                Some(view) => bae_anim::value_range(&view, &attr),
                // A layer's styles before it has any.
                None if p.name() == bae_model::layer_styles::PRIM => attr
                    .strip_prefix("param:")
                    .and_then(|id| bae_model::layer_styles::range(id.parse().ok()?))
                    .map(|[min, max]| (min, max)),
                None => None,
            };
            Ok(range.map_or(Json::Null, |(min, max)| json!([min, max])))
        }
        // The AE properties of a prim type: matchName paths and attributes.
        "aeProps" => {
            let ty = string(args, "type")?;
            let props = bae_interop_ae::mapping::PROPERTIES
                .iter()
                .filter(|m| m.prim == ty)
                .map(|m| json!({"ae": m.ae, "attr": m.attr}));
            Ok(Json::Array(props.collect()))
        }
        // `addProperty("ADBE Text Animator")`: an animator with no selector,
        // as AE adds it.
        "addTextAnimator" => {
            let layer = path(args, "layer")?;
            let folder = layer.child(bae_motion::text_animators::ANIMATORS).map_err(|e| e.to_string())?;
            let n = bae_motion::text_animators::animators_of(s.stage(), &layer).len() + 1;
            let name = query::unique_child_name(s.stage(), &folder, &format!("animator_{n}"));
            let created = s.invoke("text.create_animator", json!({"layer": layer, "name": name}))?;
            let animator = PrimPath::new(created["path"].as_str().ok_or("no animator")?).map_err(|e| e.to_string())?;
            for selector in bae_motion::text_animators::selectors_of(s.stage(), &animator) {
                s.invoke("prim.delete", json!({"path": selector}))?;
            }
            s.invoke("attr.set", json!({"path": animator, "attr": "name", "value": {"type": "string", "value": format!("Animator {n}")}}))?;
            Ok(json!(animator))
        }
        "addKey" => s.add_key(args),
        "editKey" => {
            let (p, attr, time) = s.key_at(args)?;
            let mut edit = arg(args, "fields")?.clone();
            edit["key"] = json!({"path": p, "attr": attr, "time": time});
            s.invoke("key.edit", json!({"edits": [edit]}))
        }
        "markers" => {
            let (stage, owner) = (s.stage(), path(args, "path")?);
            let all = bae_motion::markers::markers_of(stage, &owner);
            Ok(parts(args, &all, |(p, _)| p, |(p, t)| marker(stage, &owner, p, *t)))
        }
        "setMarker" => {
            let owner = path(args, "path")?;
            let t = s.key_time(&owner, seconds(args, "time").ok_or("expected marker time")?);
            let value = arg(args, "value")?;
            let mut params = json!({"time": t});
            for (js, attr) in MARKER_FIELDS {
                if let Some(field) = value.get(js) {
                    params[attr] = if attr == "duration" {
                        json!(flicks(field.as_f64().ok_or("expected marker duration")?))
                    } else { field.clone() };
                }
            }
            if let Some(event) = params.as_object_mut().and_then(|p| p.remove(bae_motion::markers::EVENT_CUE_POINT)) {
                params["event_cue_point"] = event;
            }
            if let Some(named) = value["parameters"].as_object() {
                let encoded = named.iter().map(|(name, v)| (bae_interop_ae::names::encode_segment(name), v.clone()));
                params["parameters"] = Json::Object(encoded.collect());
            }
            if let Some((p, _)) = bae_motion::markers::markers_of(s.stage(), &owner).into_iter().find(|(_, time)| *time == t) {
                params["path"] = json!(p);
                s.invoke("marker.edit", params)
            } else {
                params["owner"] = json!(owner);
                s.invoke("marker.add", params)
            }
        }
        "removeKey" => {
            let (p, attr, t) = s.key_at(args)?;
            s.invoke(
                "key.delete",
                json!({ "keys": [{ "path": p, "attr": attr, "time": t }] }),
            )
        }
        "setInterpolation" => {
            let (p, attr, t) = s.key_at(args)?;
            s.invoke(
                "key.set_interpolation",
                json!({
                    "keys": [{ "path": p, "attr": attr, "time": t }],
                    "interp_in": args.get("in"),
                    "interp_out": args.get("out"),
                    "keep_curve": true,
                }),
            )
        }
        "setExpression" => {
            let source = args
                .get("source")
                .and_then(Json::as_str)
                .filter(|s| !s.is_empty());
            s.invoke(
                "attr.set_expression",
                json!({
                    "path": path(args, "path")?,
                    "attr": string(args, "attr")?,
                    "source": source,
                    "enabled": args.get("enabled").and_then(Json::as_bool).unwrap_or(true),
                }),
            )
        }
        "setLayer" => s.set_layer(args),
        "compTime" => Ok(json!(secs(s.comp_time(&path(args, "path")?)))),
        "setComp" => s.set_comp(args),
        "rename" => s.invoke(
            "attr.set",
            json!({ "path": path(args, "path")?, "attr": "name", "value": {"type": "string", "value": string(args, "name")?} }),
        ),
        "addLayer" => s.add_layer(args),
        "addComp" => {
            // (AE 26.2.1; its Composition Settings start with -90.)
            let mut params = json!({ "shutter_phase": 0.0 });
            for (from, to) in [("name", "name"), ("pixelAspect", "pixel_aspect"), ("frameRate", "fps"), ("parent", "parent")] {
                if let Some(v) = args.get(from).filter(|v| !v.is_null()) {
                    params[to] = v.clone();
                }
            }
            for key in ["width", "height"] {
                if let Some(v) = args.get(key).and_then(Json::as_f64) {
                    params[key] = json!(v.round().max(1.0) as u32);
                }
            }
            if let Some(d) = seconds(args, "duration") {
                params["duration"] = json!(flicks(d));
            }
            let out = s.invoke("comp.create", params)?;
            Ok(out.get("path").cloned().unwrap_or(Json::Null))
        }
        "addFolder" => {
            let mut params = json!({ "name": args.get("name") });
            if let Some(p) = args.get("parent").filter(|v| !v.is_null()) {
                params["parent"] = p.clone();
            }
            let out = s.invoke("folder.create", params)?;
            Ok(out.get("path").cloned().unwrap_or(Json::Null))
        }
        "deleteItem" => s.invoke("item.delete", json!({ "paths": [path(args, "path")?] })),
        "deleteLayer" => {
            let layer = path(args, "path")?;
            let time = flicks(s.now(&layer));
            s.invoke(
                "layer.delete",
                json!({ "layers": [layer], "time": time }),
            )
        }
        "duplicateLayer" => {
            let out = s.invoke("layer.duplicate", json!({ "layers": [path(args, "path")?] }))?;
            Ok(out["paths"].get(0).cloned().unwrap_or(Json::Null))
        }
        "moveLayer" => s.invoke(
            "layer.reorder",
            json!({ "layers": [path(args, "path")?], "index": arg(args, "index")?.as_u64().unwrap_or(0) }),
        ),
        "applyEffect" => {
            let name = string(args, "matchName")?;
            let def = (s.env.effects)(&name).ok_or_else(|| format!("unknown effect `{name}`"))?;
            let out = s.invoke(
                "effect.apply",
                json!({ "layers": [path(args, "layer")?], "match_name": def.match_name }),
            )?;
            Ok(out["effects"].get(0).cloned().unwrap_or(Json::Null))
        }
        // AE: the preset goes onto the selected layers of the layer's comp,
        // or onto a new solid (shape layer for a preset with shapes) when none
        // is selected.
        "applyPreset" => {
            let file = string(args, "path")?;
            let bytes = std::fs::read(&file).map_err(|e| format!("{file}: {e}"))?;
            let preset = bae_motion::preset::read_preset(&bytes, s.env.effects)
                .map_err(|e| format!("{file}: {e}"))?;
            let comp = match args.get("layer") {
                None => path(args, "comp")?,
                Some(_) => {
                    let layer = path(args, "layer")?;
                    query::owning_comp(s.stage(), &layer)
                        .ok_or_else(|| format!("{layer} is not in a composition"))?
                }
            };
            let layers: Vec<PrimPath> = s
                .selected
                .iter()
                .filter(|l| query::owning_comp(s.stage(), l).as_ref() == Some(&comp))
                .cloned()
                .collect();
            let time = s.comp_time(&comp);
            let mut params = serde_json::to_value(&preset).map_err(|e| e.to_string())?;
            params["layers"] = json!(layers);
            params["time"] = json!(time);
            if layers.is_empty() {
                params["new_layer"] = json!({ "comp": comp });
            }
            let out = s.invoke("effect.apply_preset", params)?;
            // The layer it made is the selected one.
            if let Some(new) = out["layers"][0].as_str().filter(|_| layers.is_empty()) {
                s.select_only(PrimPath::new(new).map_err(|e| e.to_string())?);
            }
            Ok(Json::Null)
        }
        "removeEffect" => s.invoke("effect.remove", json!({ "effects": [path(args, "path")?] })),
        // Layer ▸ Layer Styles as AE's "ADBE Layer Styles" group.
        "layerStyleTable" => Ok(style_table()),
        "layerStyles" => {
            let layer = path(args, "layer")?;
            let stage = s.stage();
            let prim = layer_styles::effective_styles(stage, &layer).and_then(|p| stage.prim(&p));
            let on = |attr: &str| {
                prim.as_ref()
                    .and_then(|v| query::static_value(v, attr))
                    .and_then(|v| v.as_bool())
            };
            let groups: serde_json::Map<String, Json> = layer_styles::GROUPS[1..]
                .iter()
                .map(|g| (g.token.to_owned(), json!(on(&param_attr(g.enabled)) == Some(true))))
                .collect();
            Ok(json!({
                "enabled": prim.is_some() && on("enabled") != Some(false),
                "on": groups,
            }))
        }
        "layerStyleField" => {
            let layer = path(args, "layer")?;
            let attr = string(args, "attr")?;
            let field = style_field(&attr)?;
            let value = layer_styles::effective_styles(s.stage(), &layer)
                .and_then(|prim| s.sample(&prim, &attr, s.now(&layer)))
                .unwrap_or_else(|| field.initial());
            Ok(style_to_script(field, &value))
        }
        "setLayerStyleField" => {
            let layer = path(args, "layer")?;
            let attr = string(args, "attr")?;
            let field = style_field(&attr)?;
            let value = style_from_script(field, &args["value"])?;
            let own = layer.child(layer_styles::PRIM).map_err(|e| e.to_string())?;
            if s.stage().prim(&own).and_then(|v| v.attr(&attr).cloned()).is_none() {
                // AE's styles always have every value: BAE adds them, off.
                s.invoke("layer.styles", json!({"layers": [&layer], "operation": "show_all"}))?;
            }
            s.invoke("attr.set", json!({"path": own, "attr": attr, "value": value}))
        }
        "setLayerStyles" => {
            let layer = path(args, "layer")?;
            let own = layer.child(layer_styles::PRIM).map_err(|e| e.to_string())?;
            if let Some(style) = args["style"].as_str() {
                let group = layer_styles::group(style).ok_or("unknown layer style")?;
                if args["on"].as_bool() == Some(true) {
                    return s.invoke(
                        "layer.styles",
                        json!({"layers": [&layer], "operation": "add", "style": style}),
                    );
                }
                let attr = param_attr(group.enabled);
                if s.stage().prim(&own).and_then(|v| v.attr(&attr).cloned()).is_none() {
                    return Ok(Json::Null);
                }
                return s.invoke("attr.set", json!({"path": own, "attr": attr, "value": Value::Bool(false)}));
            }
            if layer_styles::effective_styles(s.stage(), &layer).is_none() {
                return Ok(Json::Null);
            }
            if !s.stage().has_prim(&own) {
                s.invoke("layer.styles", json!({"layers": [&layer], "operation": "convert"}))?;
            }
            // The styles prim's switch, as the renderer reads it.
            let on = Value::Bool(args["enabled"].as_bool() == Some(true));
            s.invoke("attr.set", json!({"path": own, "attr": "enabled", "value": on}))
        }
        "setEffectEnabled" => s.invoke(
            "effect.set_enabled",
            json!({ "effects": [path(args, "path")?], "enabled": args.get("value").and_then(Json::as_bool).unwrap_or(true) }),
        ),
        "invoke" => {
            let id = string(args, "id")?;
            let params = args.get("params").cloned().unwrap_or_else(|| json!({}));
            // `bae.commands.invoke`, BAE's own: as from a menu.
            let lift = s.tx.by_user() && args["own"] != true;
            let out = s.invoke_with(&id, params, lift)?;
            if id == "layer.precompose"
                && let Some(layer) = out["layer"].as_str().and_then(|p| PrimPath::new(p).ok())
            {
                s.select_only(layer);
            }
            Ok(out)
        }
        other => Err(format!("unknown host method `{other}`")),
    }
}
