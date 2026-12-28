//! What of a layer goes into an animation preset (AE: Animation ▸ Save
//! Animation Preset): the selection, in AE's words, for
//! [`bae_interop_ae::aep::write_ffx`].
//!
//! As AE 26.2.1 saves it (each case measured): a parameter of an effect takes
//! the whole effect; a property with some of its keyframes selected takes
//! those alone; a group and something in it take what is in it.

use bae_interop_ae::aep::FfxPart;
use bae_interop_ae::{Interchange, export, names};
use bae_model::layer_styles as styles;
use bae_model::{PrimPath, PrimTree, PrimType, Stage, Time, Value};

use crate::query;

/// AE's group of a layer's Layer Styles.
pub const LAYER_STYLES: &str = "ADBE Layer Styles";
const EFFECTS: &str = "ADBE Effect Parade";

/// Something selected on a layer, with its name as the user sees it.
#[derive(Clone, Debug, PartialEq)]
pub struct Selected {
    pub what: What,
    pub name: String,
}

#[derive(Clone, Debug, PartialEq)]
pub enum What {
    /// An effect, a mask, a shape, a text animator or a selector.
    Item(PrimPath),
    /// A property; the keyframes selected of it (none: all it has).
    Property {
        path: PrimPath,
        attr: String,
        keys: Vec<Time>,
    },
    /// A group of the layer or of the item `of`, by AE's matchNames below it
    /// (`ADBE Transform Group`).
    Group { of: PrimPath, ae: Vec<String> },
}

/// What [`bae_interop_ae::aep::write_ffx`] writes: the project with that layer
/// alone, the paths of its comp and of it there, and the parts.
#[derive(Debug)]
pub struct ToWrite {
    pub doc: Interchange,
    pub comp: String,
    pub layer: String,
    pub parts: Vec<FfxPart>,
    /// What has no place in an AE preset, by name.
    pub left_out: Vec<String>,
}

type Steps = Vec<(String, Option<usize>)>;

/// The preset of what is `selected` on `layer`; `None` when nothing of it can
/// be in one.
pub fn to_write(stage: &Stage, layer: &PrimPath, selected: &[Selected]) -> Option<ToWrite> {
    let comp = query::owning_comp(stage, layer)?;
    let (mut doc, links) = export::export_mapped(stage, &Default::default());
    let comp = links
        .iter()
        .find(|(from, _)| from == comp.as_str())?
        .1
        .clone();
    let in_file = format!("{comp}/layers/{}", layer.name());
    keep_only(&mut doc, &comp, layer.name());
    let tree = layer_tree(&mut doc, &comp)?;

    let mut left_out = Vec::new();
    let mut parts: Vec<FfxPart> = Vec::new();
    for s in selected {
        let path = match &s.what {
            What::Item(item) => item_path(tree, layer, item),
            What::Group { of, ae } => item_path(tree, layer, of).map(|mut path| {
                path.extend(ae.iter().map(|name| (name.clone(), None)));
                path
            }),
            What::Property { path, attr, keys } => {
                property_path(stage, tree, layer, path, attr, keys)
            }
        };
        match path {
            Some(path) if !path.is_empty() => {
                if parts.iter().all(|p| p.path != path) {
                    let name = s.name.clone();
                    parts.push(FfxPart { path, name });
                }
            }
            _ => left_out.push(s.name.clone()),
        }
    }
    // What is in a selected group is selected with it: only that is saved.
    let all: Vec<Steps> = parts.iter().map(|p| p.path.clone()).collect();
    parts.retain(|p| {
        let inside = |other: &Steps| other.len() > p.path.len() && other.starts_with(&p.path);
        !all.iter().any(inside)
    });
    // The items of a list in their order, whatever was clicked first.
    parts.sort_by_key(|p| rank(&p.path));
    only_these(tree, &mut parts);
    (!parts.is_empty()).then_some(ToWrite {
        doc,
        comp,
        layer: in_file,
        parts,
        left_out,
    })
}

/// Where a part comes in the preset: by its list, then by its places in it.
fn rank(path: &Steps) -> (usize, Vec<Option<usize>>) {
    const LISTS: [&str; 6] = [
        "ADBE Mask Parade",
        "ADBE Text Properties",
        "ADBE Root Vectors Group",
        "ADBE Transform Group",
        LAYER_STYLES,
        EFFECTS,
    ];
    let list = LISTS.iter().position(|l| *l == path[0].0);
    let places = path.iter().map(|(_, item)| *item).collect();
    (list.unwrap_or(LISTS.len()), places)
}

/// Leaves in `doc` the layer `layer` of `comp`, its source, and the project.
fn keep_only(doc: &mut Interchange, comp: &str, layer: &str) {
    let mut source = None;
    for root in doc.prims.iter_mut().filter(|t| t.name == "comps") {
        for c in &mut root.children {
            let ours = format!("/comps/{}", c.name) == comp;
            for group in &mut c.children {
                match group.name.as_str() {
                    "layers" if ours => group.children.retain(|l| l.name == layer),
                    _ => group.children.clear(),
                }
                let layers = group.children.iter().filter(|_| ours);
                let of = layers.filter_map(|l| l.spec.attrs.get("source")?.value.as_ref());
                source = source.or(of.filter_map(Value::as_prim_ref).next().cloned());
            }
        }
    }
    let kept = |root: &str, t: &PrimTree| {
        let path = format!("/{root}/{}", t.name);
        path == comp || source.as_ref().is_some_and(|s| s.as_str() == path)
    };
    for root in &mut doc.prims {
        if matches!(root.name.as_str(), "comps" | "assets") {
            let name = root.name.clone();
            root.children.retain(|t| kept(&name, t));
        }
    }
}

fn layer_tree<'d>(doc: &'d mut Interchange, comp: &str) -> Option<&'d mut PrimTree> {
    let comps = doc.prims.iter_mut().find(|t| t.name == "comps")?;
    let mut comps = comps.children.iter_mut();
    let comp = comps.find(|c| format!("/comps/{}", c.name) == comp)?;
    let layers = comp.children.iter_mut().find(|g| g.name == "layers")?;
    layers.children.first_mut()
}

/// The groups AE has the items of a folder of a layer or of an item in.
fn list_of(folder: &str, in_item: bool) -> Option<&'static [&'static str]> {
    Some(match (folder, in_item) {
        ("effects", false) => &["ADBE Effect Parade"],
        ("masks", false) => &["ADBE Mask Parade"],
        ("contents", false) => &["ADBE Root Vectors Group"],
        ("contents", true) => &["ADBE Vectors Group"],
        ("animators", false) => &["ADBE Text Properties", "ADBE Text Animators"],
        ("selectors", true) => &["ADBE Text Selectors"],
        _ => return None,
    })
}

/// AE's path to the item `item` of `layer` (`tree` in the file); empty for the
/// layer itself.
fn item_path(tree: &PrimTree, layer: &PrimPath, item: &PrimPath) -> Option<Steps> {
    if item == layer {
        return Some(Vec::new());
    }
    let rest = item.as_str().strip_prefix(layer.as_str())?;
    let mut names = rest.strip_prefix('/')?.split('/').peekable();
    let mut out = Steps::new();
    let mut at = tree;
    while names.peek().is_some() {
        // (A selector is a child of its animator in BAE, of a group in the file.)
        let selector = is_animator(at);
        let folder = if selector { "selectors" } else { names.next()? };
        let name = names.next()?;
        for group in list_of(folder, !out.is_empty())? {
            out.push(((*group).to_owned(), None));
        }
        let list = at.children.iter().find(|c| c.name == folder)?;
        let place = list.children.iter().position(|c| c.name == name)?;
        at = &list.children[place];
        let match_name = at.spec.attrs.get("match_name")?.value.as_ref()?;
        out.push((ae_name(match_name.as_str()?).to_owned(), Some(place)));
    }
    Some(out)
}

fn ae_name(match_name: &str) -> &str {
    bae_model::effect::ae_name(match_name)
}

fn is_animator(tree: &PrimTree) -> bool {
    tree.spec.prim_type.as_ref() == Some(&PrimType::TEXT_ANIMATOR)
}

/// AE's path to `attr` of `path`, a prim of `layer`; of its keyframes in the
/// file, only `keys` stay. An effect's parameter gives the effect.
fn property_path(
    stage: &Stage,
    tree: &mut PrimTree,
    layer: &PrimPath,
    path: &PrimPath,
    attr: &str,
    keys: &[Time],
) -> Option<Steps> {
    let ae = export::ae_attr(stage, path, attr);
    let mut out;
    let ae = if path.name() == styles::PRIM {
        out = style_path(attr)?;
        attr.to_owned()
    } else {
        out = item_path(tree, layer, path)?;
        if stage.prim(path)?.is_a(&PrimType::EFFECT) {
            return Some(out);
        }
        let ae = ae?;
        let segments = names::decode(&ae)?;
        out.extend(segments.into_iter().map(|s| (s.match_name, None)));
        ae
    };
    if !keys.is_empty() {
        keep_keys(stage, tree, layer, path, attr, &ae, keys);
    }
    Some(out)
}

/// AE's path to a parameter of a layer's Layer Styles.
fn style_path(attr: &str) -> Option<Steps> {
    let id = bae_model::effect::param_id(attr)?;
    let mut groups = styles::GROUPS.iter();
    let group = groups.find(|g| g.fields.iter().any(|f| f.id == id))?;
    let field = group.fields.iter().find(|f| f.id == id)?;
    let mut path = style_group(group);
    // Fill Opacity, the channels … are in a group of their own.
    if group.enabled == 0 && !field.match_name.starts_with("ADBE Global ") {
        path.push("ADBE Adv Blend Group".to_owned());
    }
    path.push(field.match_name.to_owned());
    Some(path.into_iter().map(|name| (name, None)).collect())
}

/// The group AE has `attr` of `path` in.
pub fn group_of(stage: &Stage, path: &PrimPath, attr: &str) -> Option<What> {
    let (of, mut ae): (_, Vec<String>) = if path.name() == styles::PRIM {
        let steps = style_path(attr)?.into_iter();
        (path.parent()?, steps.map(|(name, _)| name).collect())
    } else {
        let segments = names::decode(&export::ae_attr(stage, path, attr)?)?;
        let names = segments.into_iter().map(|s| s.match_name);
        (path.clone(), names.collect())
    };
    ae.pop();
    (!ae.is_empty()).then_some(What::Group { of, ae })
}

/// AE's path to a layer style, or to the Blending Options.
pub fn style_group(group: &styles::Group) -> Vec<String> {
    let name = match group.enabled {
        0 => "ADBE Blend Options Group".to_owned(),
        _ => format!("{}/enabled", group.token),
    };
    vec![LAYER_STYLES.to_owned(), name]
}

/// Leaves the keyframes at `keys` alone of the property `ae` in the file.
fn keep_keys(
    stage: &Stage,
    tree: &mut PrimTree,
    layer: &PrimPath,
    path: &PrimPath,
    attr: &str,
    ae: &str,
    keys: &[Time],
) {
    let Some(spec) = query::attr_spec(stage, path, attr) else {
        return;
    };
    // By their order: the file has them in comp time, on a reversed layer the
    // last first.
    let stretch = stage.prim(layer);
    let stretch = stretch.and_then(|l| query::static_value(&l, "stretch")?.as_f64());
    let reversed = stretch.is_some_and(|s| s < 0.0);
    let mut kept: Vec<bool> = spec.keyframes.keys().map(|t| keys.contains(t)).collect();
    if reversed {
        kept.reverse();
    }
    let rest = path.as_str().strip_prefix(layer.as_str());
    let names = rest
        .unwrap_or_default()
        .split('/')
        .filter(|n| !n.is_empty());
    let mut at = tree;
    for name in names {
        let step = at.children.iter().position(|c| c.name == name).or_else(|| {
            let group = at.children.iter().position(|c| c.name == "selectors")?;
            Some(group)
        });
        let Some(step) = step else { return };
        at = &mut at.children[step];
        if at.name == "selectors" {
            let Some(step) = at.children.iter().position(|c| c.name == name) else {
                return;
            };
            at = &mut at.children[step];
        }
    }
    if let Some(a) = at.spec.attrs.get_mut(ae)
        && a.keyframes.len() == kept.len()
    {
        let mut kept = kept.into_iter();
        a.keyframes.retain(|_, _| kept.next() == Some(true));
    }
}

/// Leaves out of the layer what is in none of `parts` nor named by them: what
/// cannot be in an AE project there is no reason not to save the rest.
fn only_these(tree: &mut PrimTree, parts: &mut [FfxPart]) {
    let has = |list: &str| parts.iter().any(|p| p.path[0].0 == list);
    let (effects, masks) = (has(EFFECTS), has("ADBE Mask Parade"));
    let (text, shapes) = (has("ADBE Text Properties"), has("ADBE Root Vectors Group"));
    let styles = has(LAYER_STYLES);
    tree.children.retain(|c| match c.name.as_str() {
        "effects" => effects,
        // (An effect and a text path name a mask.)
        "masks" => masks || effects || text,
        "animators" => text,
        "contents" => shapes,
        styles::PRIM => styles,
        _ => false,
    });
    // Of the effects, those saved: another may be of a plug-in that is not here.
    let list = tree.children.iter_mut().find(|c| c.name == "effects");
    let single = |p: &FfxPart| p.path[0].0 == EFFECTS && p.path.len() > 1;
    if let Some(list) = list
        && parts.iter().any(single)
    {
        let mut places = Vec::new();
        for part in parts.iter_mut().filter(|p| single(p)) {
            places.extend(part.path[1].1.replace(places.len()));
        }
        let mut at = 0..;
        list.children
            .retain(|_| at.next().is_some_and(|i| places.contains(&i)));
    }
}
