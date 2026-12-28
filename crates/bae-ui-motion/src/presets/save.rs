//! Saving an animation preset (AE: Animation ▸ Save Animation Preset, the
//! Effects & Presets panel's menu, properties and effects dragged onto that
//! panel): what is selected of one layer, as an `.ffx` After Effects opens.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use bae_model::layer_styles as styles;
use bae_model::{PrimPath, Stage, Time};
use bae_motion::effect::layer_of_effect;
use bae_motion::preset_save::{self, LAYER_STYLES, Selected, ToWrite, What};
use bae_motion::query;
use bae_ui::files::{SaveRequest, SharedFilePicker};
use bae_ui::{PanelContext, tr};

use super::{AE_EXTENSION, PresetIndex, folder};
use crate::props::{self, Node};
use crate::session::{Session, SharedSession, group_prim};

/// Writes a preset: its bytes, and what of it no AE preset can have.
pub type WritePreset = Arc<dyn Fn(ToWrite) -> Result<(Vec<u8>, Vec<String>), String> + Send + Sync>;

/// Registers how an `.ffx` is written (the app's: with its fonts and plug-ins).
pub fn register_preset_writer(app: &mut bae_app::App, write: WritePreset) {
    app.insert_resource(Writer(write));
}

pub(crate) struct Writer(pub(crate) WritePreset);

/// What is saved of a layer.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ToSave {
    pub layer: PrimPath,
    pub selected: Vec<Selected>,
}

/// Something of a layer in the Timeline or in Effect Controls: what is
/// selected, or what is dragged.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Part {
    /// A group's row (its id in the Timeline).
    Group(String),
    Property(PrimPath, String),
    Effect(PrimPath),
}

impl Part {
    fn layer(&self, stage: &Stage) -> Option<PrimPath> {
        match self {
            Self::Group(id) => match group_prim(id) {
                Some(prim) => query::owning_layer(stage, &prim),
                None => PrimPath::new(id.split('#').next()?).ok(),
            },
            Self::Property(path, _) | Self::Effect(path) => query::owning_layer(stage, path),
        }
    }

    fn is_selected(&self, s: &Session) -> bool {
        match self {
            Self::Group(id) => s.selected_groups.contains(id),
            Self::Property(path, attr) => {
                (s.selected_props.iter()).any(|(p, a)| p == path && a == attr)
            }
            Self::Effect(effect) => s.selected_effects.contains(effect),
        }
    }
}

/// What Save Animation Preset takes: the properties, keyframes, groups and
/// effects selected of one layer; `None` when nothing is but a layer, or
/// another layer is selected too (AE 26 greys the command then).
pub(crate) fn to_save(stage: &Stage, session: &SharedSession) -> Option<ToSave> {
    let (parts, keys) = selected(session);
    of_parts(stage, &parts, &keys)
}

/// Whether [`to_save`] has something.
pub(crate) fn can_save(stage: &Stage, session: &SharedSession) -> bool {
    layer_of(stage, &selected(session).0).is_some()
}

type Keys = Vec<(PrimPath, String, Vec<Time>)>;

fn selected(session: &SharedSession) -> (Vec<Part>, Keys) {
    let s = session.lock();
    if s.selected_layers.len() > 1 {
        return Default::default();
    }
    let mut parts: Vec<Part> = s.selected_groups.iter().cloned().map(Part::Group).collect();
    // (With the Effects row all of its effects are selected here: it is the
    // group that is meant.)
    let whole = s.selected_groups.iter().any(|g| g.ends_with("#effects"));
    if whole {
        let effect = |g: &str| group_prim(g).and_then(|p| layer_of_effect(&p)).is_some();
        parts.retain(|p| !matches!(p, Part::Group(g) if effect(g)));
    }
    for effect in s.selected_effects.iter().filter(|_| !whole) {
        let row = |g: &String| group_prim(g).as_ref() == Some(effect);
        if !s.selected_groups.iter().any(row) {
            parts.push(Part::Effect(effect.clone()));
        }
    }
    let props = s.selected_props.iter().cloned();
    parts.extend(props.map(|(path, attr)| Part::Property(path, attr)));
    let mut keys = Keys::new();
    for k in &s.selected_keys {
        match keys
            .iter_mut()
            .find(|(p, a, _)| *p == k.path && *a == k.attr)
        {
            Some((.., times)) => times.push(k.time),
            None => keys.push((k.path.clone(), k.attr.clone(), vec![k.time])),
        }
    }
    for (path, attr, _) in &keys {
        let part = Part::Property(path.clone(), attr.clone());
        if !parts.contains(&part) {
            parts.push(part);
        }
    }
    (parts, keys)
}

/// The one layer all of `parts` are of.
fn layer_of(stage: &Stage, parts: &[Part]) -> Option<PrimPath> {
    let layer = parts.first()?.layer(stage)?;
    let mut others = parts.iter().map(|p| p.layer(stage));
    others.all(|l| l.as_ref() == Some(&layer)).then_some(layer)
}

/// What a drop of `dragged` on Effects & Presets saves: all that is selected
/// when it is part of it, else it alone.
pub(crate) fn dropped(stage: &Stage, session: &SharedSession, dragged: &[Part]) -> Option<ToSave> {
    let selected = {
        let s = session.lock();
        dragged.iter().all(|p| p.is_selected(&s))
    };
    let all = selected.then(|| to_save(stage, session)).flatten();
    all.or_else(|| of_parts(stage, dragged, &[]))
}

/// What of a layer is being dragged from the Timeline or Effect Controls.
pub(crate) fn dragged(ctx: &egui::Context) -> Option<Vec<Part>> {
    use crate::effects::EffectDrag;
    use crate::essential_graphics::PropDrag;
    if let Some(prop) = egui::DragAndDrop::payload::<PropDrag>(ctx) {
        return Some(vec![Part::Property(prop.path.clone(), prop.attr.clone())]);
    }
    if let Some(part) = egui::DragAndDrop::payload::<Part>(ctx) {
        return Some(vec![(*part).clone()]);
    }
    match &*egui::DragAndDrop::payload::<EffectDrag>(ctx)? {
        EffectDrag::Existing(effects) => Some(effects.iter().cloned().map(Part::Effect).collect()),
        _ => None,
    }
}

fn of_parts(
    stage: &Stage,
    parts: &[Part],
    keys: &[(PrimPath, String, Vec<Time>)],
) -> Option<ToSave> {
    let layer = layer_of(stage, parts)?;
    let tree = props::layer_tree(stage, &layer);
    let selected = parts.iter().map(|part| match part {
        Part::Effect(effect) => Selected {
            what: What::Item(effect.clone()),
            name: crate::effects::instance_name(stage, effect),
        },
        Part::Property(path, attr) => {
            let times = keys.iter().find(|(p, a, _)| p == path && a == attr);
            Selected {
                what: What::Property {
                    path: path.clone(),
                    attr: attr.clone(),
                    keys: times.map(|(.., t)| t.clone()).unwrap_or_default(),
                },
                name: props::prop_label(stage, path, attr).unwrap_or_else(|| attr.clone()),
            }
        }
        Part::Group(id) => group(stage, &layer, &tree, id),
    });
    Some(ToSave {
        selected: selected.collect(),
        layer,
    })
}

/// A group's row of the Timeline as AE's group.
fn group(stage: &Stage, layer: &PrimPath, tree: &[Node], id: &str) -> Selected {
    let node = find(tree, id);
    let (label, children) = match node {
        Some(Node::Group {
            label, children, ..
        }) => (label.as_str(), &children[..]),
        _ => (id, &[][..]),
    };
    let of = |of: &PrimPath, ae: &[&str]| What::Group {
        of: of.clone(),
        ae: ae.iter().map(|name| (*name).to_owned()).collect(),
    };
    let own = id.strip_prefix(layer.as_str()).unwrap_or(id);
    let what = match own {
        "#effects" => of(layer, &["ADBE Effect Parade"]),
        "#masks" => of(layer, &["ADBE Mask Parade"]),
        "#contents" => of(layer, &["ADBE Root Vectors Group"]),
        "#text" => of(layer, &["ADBE Text Properties"]),
        "#styles" => of(layer, &[LAYER_STYLES]),
        _ => {
            let style = own.strip_prefix("#styles#").and_then(styles::group);
            let contents = own
                .strip_prefix('#')
                .and_then(|p| p.strip_suffix("#contents"));
            let contents = contents.and_then(|p| PrimPath::new(p).ok());
            if let Some(prim) = group_prim(id) {
                What::Item(prim)
            } else if let Some(style) = style {
                What::Group {
                    of: layer.clone(),
                    ae: preset_save::style_group(style),
                }
            } else if let Some(shape) = contents {
                of(&shape, &["ADBE Vectors Group"])
            } else {
                // The group its properties are in in AE (Transform, Dashes …).
                let first = children.iter().find_map(|n| match n {
                    Node::Prop { path, attr, .. } => preset_save::group_of(stage, path, attr),
                    Node::Group { .. } => None,
                });
                first.unwrap_or_else(|| of(layer, &["?"]))
            }
        }
    };
    let name = match &what {
        What::Item(prim) if layer_of_effect(prim).is_some() => {
            crate::effects::instance_name(stage, prim)
        }
        _ => label.to_owned(),
    };
    Selected { what, name }
}

fn find<'n>(nodes: &'n [Node], id: &str) -> Option<&'n Node> {
    nodes.iter().find_map(|n| match n {
        Node::Group { id: own, .. } if own == id => Some(n),
        Node::Group { children, .. } => find(children, id),
        Node::Prop { .. } => None,
    })
}

/// Where presets are saved unless the user goes elsewhere: the newest After
/// Effects' User Presets, so that it lists them too; without one BAE's folder.
fn usual_folder(cx: &PanelContext<'_>) -> Option<PathBuf> {
    let index = cx.resources.get::<Arc<PresetIndex>>();
    let own = index.and_then(|index| index.own_folders().into_iter().next());
    own.or_else(|| folder(cx.resources))
}

/// Asks for a file and saves `what` there.
pub(crate) fn save(cx: &PanelContext<'_>, what: &ToSave) {
    let title = tr("Save Animation Preset");
    let Some(write) = cx.resources.get::<Writer>().map(|w| w.0.clone()) else {
        return;
    };
    let failed = |why: &str| {
        let text = format!("{}\n\n{why}", tr("The preset could not be saved."));
        crate::dialogs::alert(cx, title, text);
    };
    let directory = usual_folder(cx);
    if let Some(d) = &directory {
        let _ = std::fs::create_dir_all(d);
    }
    let request = SaveRequest {
        title: tr("Save Animation Preset As:").to_owned(),
        filters: vec![(
            tr("Animation Preset").to_owned(),
            vec![AE_EXTENSION.to_owned()],
        )],
        directory,
        // (AE's, whatever is selected.)
        file_name: format!("{}.{AE_EXTENSION}", tr("Untitled")),
    };
    let Some(mut path) = SharedFilePicker::save(cx.resources, &request) else {
        return;
    };
    if !(path.extension()).is_some_and(|x| x.eq_ignore_ascii_case(AE_EXTENSION)) {
        let mut name = path.file_name().unwrap_or_default().to_owned();
        name.push(format!(".{AE_EXTENSION}"));
        path.set_file_name(name);
    }
    let Some(to_write) = preset_save::to_write(cx.stage, &what.layer, &what.selected) else {
        return failed(tr(
            "An After Effects preset has no place for what is selected.",
        ));
    };
    let mut left_out = to_write.left_out.clone();
    let bytes = match write(to_write) {
        Ok((bytes, more)) => {
            left_out.extend(more);
            bytes
        }
        Err(why) => return failed(&why),
    };
    if let Err(why) = bae_platform::settings::write_atomic(&path, &bytes) {
        return failed(&why.to_string());
    }
    let mut notes = Vec::new();
    if !left_out.is_empty() {
        let head =
            tr("Saved. An After Effects preset has no place for these, so they are not in it:");
        notes.push(format!("{head}\n{}", left_out.join("\n")));
    }
    if let Some(index) = cx.resources.get::<Arc<PresetIndex>>() {
        if !index.lists(&path) {
            notes.push(tr("The preset is outside the presets folders, so Effects & Presets does not list it. Animation ▸ Apply Animation Preset finds it.").to_owned());
        }
        index.refresh(true);
    }
    if !notes.is_empty() {
        crate::dialogs::alert(cx, title, notes.join("\n\n"));
    }
}

/// Whether `path` is in one of `folders`.
pub(super) fn is_in<'f>(path: &Path, mut folders: impl Iterator<Item = &'f PathBuf>) -> bool {
    let real = |p: &Path| p.canonicalize().unwrap_or_else(|_| p.to_owned());
    let path = real(path);
    folders.any(|f| path.starts_with(real(f)))
}

/// Chinese for saving (AE 26).
pub(super) const ZH: &[(&str, &str)] = &[
    (
        "An After Effects preset has no place for what is selected.",
        "选中的内容没法存进 After Effects 的预设。",
    ),
    (
        "Saved. An After Effects preset has no place for these, so they are not in it:",
        "已保存。After Effects 的预设装不下以下内容，没有存进去：",
    ),
    (
        "The preset is outside the presets folders, so Effects & Presets does not list it. Animation ▸ Apply Animation Preset finds it.",
        "预设存在了预设文件夹外面，“效果和预设”面板里不会列出来。用“动画 ▸ 将动画预设应用于”可以选到它。",
    ),
];
