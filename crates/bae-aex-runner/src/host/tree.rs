//! A layer's property tree as AE's Dynamic Stream suite has it: every group of AE's in
//! AE's order, used or not (`gen/layer_tree.tsv`), with what BAE says of the layer in it.
//! Put together when a plug-in first asks about the layer.

use std::collections::HashMap;
use std::ops::Deref;
use std::sync::{Arc, Mutex, OnceLock, PoisonError};

use after_effects_sys as ae;
use bae_aex_host::definitions::{ParamStream, each};
use bae_aex_host::ipc::{
    CompLayer, LayerKind, LayerStream, MaskPath, StreamGroup, StreamKind, StreamNode,
};

/// A name in AE's table, or one BAE sent.
#[derive(Clone, Debug)]
pub(crate) enum Word {
    Ours(&'static str),
    Sent(Arc<str>),
}

impl Deref for Word {
    type Target = str;

    fn deref(&self) -> &str {
        match self {
            Word::Ours(s) => s,
            Word::Sent(s) => s,
        }
    }
}

impl PartialEq<str> for Word {
    fn eq(&self, other: &str) -> bool {
        **self == *other
    }
}

impl PartialEq<&str> for Word {
    fn eq(&self, other: &&str) -> bool {
        **self == **other
    }
}

impl From<&'static str> for Word {
    fn from(s: &'static str) -> Self {
        Word::Ours(s)
    }
}

impl From<&String> for Word {
    fn from(s: &String) -> Self {
        Word::Sent(s.as_str().into())
    }
}

/// A node of the tree, as [`StreamNode`] has it, with its group's index and its members'
/// indices.
#[derive(Debug)]
pub(crate) struct TreeEntry {
    pub(crate) match_name: Word,
    pub(crate) name: Word,
    pub(crate) group: StreamGroup,
    pub(crate) kind: StreamKind,
    pub(crate) value: [f64; 4],
    pub(crate) path: Option<MaskPath>,
    pub(crate) text: Option<String>,
    pub(crate) animated: bool,
    pub(crate) parent: Option<u32>,
    pub(crate) children: Vec<u32>,
    /// AE's flags (AEGP_DynStreamFlag).
    pub(crate) flags: u32,
    pub(crate) units: &'static str,
    /// It may have keyframes.
    pub(crate) varies: bool,
    /// The interpolations its keyframes may have (AEGP_KeyInterpMask).
    pub(crate) interpolations: u32,
    /// AEGP_StreamFlag, the least and the most; not known of BAE's own.
    pub(crate) range: Option<(u32, f64, f64)>,
    /// Not as in a new layer.
    pub(crate) modified: bool,
}

/// What BAE sent of a layer's tree, and the tree.
#[derive(Debug, Default)]
pub(crate) struct Tree {
    sent: Option<Arc<StreamNode>>,
    whole: OnceLock<Vec<TreeEntry>>,
}

impl Tree {
    pub(crate) fn of(layer: &CompLayer) -> Self {
        Tree {
            sent: layer.tree.clone(),
            whole: OnceLock::new(),
        }
    }

    /// Of a layer that is as AE makes it.
    pub(crate) fn untouched() -> Self {
        Tree {
            sent: Some(Arc::default()),
            whole: OnceLock::new(),
        }
    }

    /// Whether BAE sent it.
    pub(crate) fn is_sent(&self) -> bool {
        self.sent.is_some()
    }

    /// The tree, the layer itself first; empty when BAE sent none. `id`: the layer's;
    /// `streams`: its, for what is not in the tree BAE sent.
    pub(crate) fn entries(
        &self,
        id: u32,
        kind: LayerKind,
        streams: &[LayerStream],
    ) -> &[TreeEntry] {
        let Some(sent) = &self.sent else {
            return &[];
        };
        self.whole.get_or_init(|| {
            let mut made = Made {
                out: Vec::with_capacity(224),
                layer: id,
                streams,
            };
            made.add(None, None, Some(sent), of_kind(kind));
            // The layer itself.
            let root = &mut made.out[0];
            root.group = StreamGroup::Named;
            if root.match_name.is_empty() {
                root.match_name = match kind {
                    LayerKind::Av | LayerKind::Model => "ADBE AV Layer",
                    LayerKind::Text => "ADBE Text Layer",
                    LayerKind::Shape => "ADBE Vector Layer",
                    LayerKind::Camera => "ADBE Camera Layer",
                    LayerKind::Light => "ADBE Light Layer",
                }
                .into();
            }
            made.out
        })
    }
}

struct Made<'a> {
    out: Vec<TreeEntry>,
    layer: u32,
    streams: &'a [LayerStream],
}

impl Made<'_> {
    /// Adds a node and all under it: `known` is AE's, `sent` BAE's of the same name;
    /// `members`: AE's members of it.
    fn add(
        &mut self,
        parent: Option<u32>,
        known: Option<&Known>,
        sent: Option<&StreamNode>,
        members: &[Known],
    ) -> u32 {
        let at = self.out.len() as u32;
        self.out.push(self.entry(parent, known, sent));
        let given = sent.map_or(&[][..], |s| &s.children);
        let params = sent.and_then(|s| s.definition).and_then(effect);
        if let Some(params) = params {
            return self.effect(at, &params, given);
        }
        let mut children = Vec::with_capacity(members.len().max(given.len()));
        let mut taken = vec![false; given.len()];
        // Members of an indexed group are BAE's, in its order; every effect ends alike.
        let indexed = known.is_some_and(|k| k.group == StreamGroup::Indexed);
        let its_members = match known.map_or("", |k| &k.name) {
            "ADBE Effect Parade" => &trees().effect[..],
            "ADBE Mask Parade" => &trees().mask[..],
            _ => &[],
        };
        for k in members.iter().filter(|_| !indexed) {
            let i = given.iter().position(|s| *s.match_name == *k.name);
            if let Some(i) = i {
                taken[i] = true;
            }
            children.push(self.add(Some(at), Some(k), i.map(|i| &given[i]), &k.members));
        }
        for (s, _) in given.iter().zip(&taken).filter(|(_, taken)| !**taken) {
            children.push(self.add(Some(at), None, Some(s), its_members));
        }
        // (What BAE says of an effect comes before what every effect ends with.)
        if parent.is_some() && std::ptr::eq(members, &trees().effect[..]) {
            children.rotate_left(members.len());
        }
        self.has(at, children, indexed)
    }

    /// Gives node `at` its `children`.
    fn has(&mut self, at: u32, children: Vec<u32>, indexed: bool) -> u32 {
        let modified = children.iter().any(|c| self.out[*c as usize].modified)
            || indexed && !children.is_empty();
        let entry = &mut self.out[at as usize];
        entry.modified |= modified;
        entry.children = children;
        at
    }

    /// Adds to the effect `at` all its `params`, with what BAE sent of them (in the same
    /// order), and what every effect ends with.
    fn effect(&mut self, at: u32, params: &[Known], given: &[StreamNode]) -> u32 {
        let ending = &trees().effect;
        let mut children = Vec::with_capacity(params.len() + ending.len());
        let mut next = 0;
        for k in params {
            let rest = given[next..].iter();
            let found = { rest }.position(|s| *s.match_name == *k.name);
            // (A parameter that has moved to another place.)
            let i = found.map(|i| i + next);
            let i = i.or_else(|| given[..next].iter().position(|s| *s.match_name == *k.name));
            next = i.map_or(next, |i| i + 1);
            children.push(self.add(Some(at), Some(k), i.map(|i| &given[i]), &[]));
        }
        for k in ending {
            children.push(self.add(Some(at), Some(k), None, &k.members));
        }
        self.has(at, children, false)
    }

    fn entry(
        &self,
        parent: Option<u32>,
        known: Option<&Known>,
        sent: Option<&StreamNode>,
    ) -> TreeEntry {
        let Some(k) = known else {
            let sent = sent.expect("AE's or BAE's");
            let group = sent.group != StreamGroup::Leaf || parent.is_none();
            let named = group && sent.match_name != "ADBE Mask Atom";
            return TreeEntry {
                match_name: (&sent.match_name).into(),
                name: (&sent.name).into(),
                group: sent.group,
                kind: sent.kind,
                value: sent.value,
                path: sent.path.clone(),
                text: sent.text.clone(),
                animated: sent.animated,
                parent,
                children: Vec::new(),
                flags: EYE | if named && parent.is_some() { NAMED } else { 0 },
                units: "",
                varies: !group,
                interpolations: ANY,
                range: None,
                modified: !group,
            };
        };
        let stream = k.stream.filter(|_| sent.is_none());
        let stream = stream.and_then(|which| self.streams.iter().find(|s| s.which == which));
        let mut value = stream.map_or(k.value, |s| s.value);
        if k.start == Start::Layer {
            value[0] = f64::from(self.layer);
        }
        let mut animated = stream.is_some_and(|s| s.animated);
        let (mut path, mut text) = (None, None);
        let mut flags = k.flags;
        if let Some(s) = sent {
            let numbers = match s.kind {
                StreamKind::OneD | StreamKind::Layer | StreamKind::Mask => 1,
                StreamKind::TwoD | StreamKind::TwoDSpatial => 2,
                StreamKind::ThreeD | StreamKind::ThreeDSpatial => 3,
                StreamKind::Color => 4,
                _ => 0,
            };
            value[..numbers].copy_from_slice(&s.value[..numbers]);
            (path, text) = (s.path.clone(), s.text.clone());
            animated = s.animated;
            // Time remapping that is on, a style that is there.
            let style = k.name.ends_with("/enabled") || k.name == "ADBE Layer Styles";
            if style || k.name == "ADBE Time Remapping" {
                flags = flags & !HIDDEN | EYE;
            }
        }
        let modified = k.start == Start::Never
            || animated
            || path.is_some()
            || text.is_some()
            || k.start == Start::Value && value != k.value && (sent.is_some() || stream.is_some());
        TreeEntry {
            match_name: k.name.clone(),
            name: k.english.clone(),
            group: k.group,
            kind: k.kind,
            value,
            path,
            text,
            animated,
            parent,
            children: Vec::new(),
            flags,
            units: k.units,
            varies: k.varies,
            interpolations: k.interpolations,
            range: Some(k.range),
            modified,
        }
    }
}

const EYE: u32 = ae::AEGP_DynStreamFlag_ACTIVE_EYEBALL as u32;
const HIDDEN: u32 = ae::AEGP_DynStreamFlag_HIDDEN as u32;
/// The flag a hidden parameter has besides [`HIDDEN`]; its interface has no name for it.
pub(crate) const HIDDEN_TOO: u32 = 0x1000;
/// Of effects and shape groups, which users name; its interface has no name for it.
const NAMED: u32 = 8;
const ANY: u32 = 0xffff;

/// What AE takes as not modified.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Start {
    /// This value.
    Value,
    /// One that goes by the layer's size, which nobody says here.
    Place,
    /// The layer itself.
    Layer,
    /// Nothing.
    Never,
}

/// A line of the table, or a parameter.
#[derive(Clone, Debug)]
struct Known {
    name: Word,
    english: Word,
    group: StreamGroup,
    kind: StreamKind,
    flags: u32,
    units: &'static str,
    varies: bool,
    interpolations: u32,
    range: (u32, f64, f64),
    /// The AEGP_LayerStream it is.
    stream: Option<i32>,
    value: [f64; 4],
    start: Start,
    members: Vec<Known>,
}

/// The effects BAE told this runner of, by its numbers for them.
static EFFECTS: Mutex<Option<HashMap<u64, Arc<[Known]>>>> = Mutex::new(None);

/// The layers of the effect's comp, the top one first, and what effects are on them, as the
/// last message had them: an effect that is just set up asks, before there is a frame.
static LAYERS: Mutex<Vec<(u32, Vec<String>)>> = Mutex::new(Vec::new());

/// How many members every effect ends with after its parameters (Compositing Options).
pub(crate) fn effect_ending() -> usize {
    trees().effect.len()
}

/// The place of layer `id` in its comp, 0 the top one.
pub(crate) fn place(id: u32) -> Option<usize> {
    let layers = LAYERS.lock().unwrap_or_else(PoisonError::into_inner);
    layers.iter().position(|(layer, _)| *layer == id)
}

/// The match names of the effects on layer `id`, the first one first.
pub(crate) fn effects_on(id: u32) -> Option<Vec<String>> {
    let layers = LAYERS.lock().unwrap_or_else(PoisonError::into_inner);
    let layer = layers.iter().find(|(layer, _)| *layer == id);
    layer.map(|(_, effects)| effects.clone())
}

/// The message is about `layers`.
pub(super) fn now(layers: &[CompLayer]) {
    let mut last = LAYERS.lock().unwrap_or_else(PoisonError::into_inner);
    let same = |(l, (id, effects)): (&CompLayer, &(u32, Vec<String>))| {
        (l.id, &l.effects) == (*id, effects)
    };
    if last.len() != layers.len() || !layers.iter().zip(&*last).all(same) {
        *last = layers.iter().map(|l| (l.id, l.effects.clone())).collect();
    }
}

/// Keeps the effects a message about `layers` tells of, and the layers' places.
pub fn receive_effects(layers: &mut [CompLayer]) {
    now(layers);
    each(layers, &mut |d| {
        if let Some(params) = d.params.take() {
            let mut effects = EFFECTS.lock().unwrap_or_else(PoisonError::into_inner);
            let effects = effects.get_or_insert_default();
            effects.insert(d.id, params_of(&params));
        }
    });
}

fn effect(definition: u64) -> Option<Arc<[Known]>> {
    let effects = EFFECTS.lock().unwrap_or_else(PoisonError::into_inner);
    effects.as_ref()?.get(&definition).cloned()
}

/// The parameters of an effect as AE has them; the first is the layer the effect is on.
fn params_of(params: &[ParamStream]) -> Arc<[Known]> {
    let first = params.first().map(|p| {
        let effect = p
            .match_name
            .rsplit_once('-')
            .map_or("", |(effect, _)| effect);
        Known {
            name: (&format!("{effect}-0000")).into(),
            english: "".into(),
            group: StreamGroup::Leaf,
            kind: StreamKind::Layer,
            flags: EYE | HIDDEN,
            units: "",
            varies: false,
            interpolations: 0,
            range: (0, 0.0, 0.0),
            stream: None,
            value: [0.0; 4],
            start: Start::Layer,
            members: Vec::new(),
        }
    });
    first.into_iter().chain(params.iter().map(param)).collect()
}

fn param(p: &ParamStream) -> Known {
    let limited = (ae::AEGP_StreamFlag_HAS_MIN | ae::AEGP_StreamFlag_HAS_MAX) as u32;
    let spatial = ae::AEGP_StreamFlag_IS_SPATIAL as u32;
    let hold = ae::AEGP_KeyInterpMask_HOLD as u32;
    let any = hold | (ae::AEGP_KeyInterpMask_LINEAR | ae::AEGP_KeyInterpMask_BEZIER) as u32;
    let mut flags = p.range.map_or(0, |_| limited);
    // (AE says so of colours and of an effect's own data too.)
    if matches!(
        p.kind,
        StreamKind::TwoDSpatial | StreamKind::ThreeDSpatial | StreamKind::Color | StreamKind::Data
    ) {
        flags |= spatial;
    }
    let [least, most] = p.range.unwrap_or_default();
    Known {
        name: (&p.match_name).into(),
        english: (&p.name).into(),
        group: StreamGroup::Leaf,
        kind: p.kind,
        flags: if p.hidden {
            EYE | HIDDEN | HIDDEN_TOO
        } else {
            EYE
        },
        units: match p.units.as_str() {
            "percent" => "percent",
            "pixels" => "pixels",
            "degrees" => "degrees",
            _ => "",
        },
        varies: p.varies,
        interpolations: match p.kind {
            StreamKind::NoData | StreamKind::Layer | StreamKind::Mask => 0,
            StreamKind::Data => any,
            _ if p.choice => hold,
            _ => ANY,
        },
        range: (flags, least, most),
        stream: None,
        value: p.start.unwrap_or_default(),
        start: match p.kind {
            StreamKind::NoData | StreamKind::Data => Start::Never,
            StreamKind::Layer if p.start.is_none() => Start::Layer,
            _ if p.start.is_none() => Start::Place,
            _ => Start::Value,
        },
        members: Vec::new(),
    }
}

#[derive(Debug, Default)]
struct Trees {
    av: Vec<Known>,
    text: Vec<Known>,
    shape: Vec<Known>,
    camera: Vec<Known>,
    light: Vec<Known>,
    effect: Vec<Known>,
    mask: Vec<Known>,
}

fn of_kind(kind: LayerKind) -> &'static [Known] {
    let t = trees();
    match kind {
        LayerKind::Av | LayerKind::Model => &t.av,
        LayerKind::Text => &t.text,
        LayerKind::Shape => &t.shape,
        LayerKind::Camera => &t.camera,
        LayerKind::Light => &t.light,
    }
}

fn trees() -> &'static Trees {
    static TREES: OnceLock<Trees> = OnceLock::new();
    TREES.get_or_init(|| {
        let mut trees = Trees::default();
        let mut lines = include_str!("../../gen/layer_tree.tsv")
            .lines()
            .filter(|l| !l.starts_with('#'))
            .peekable();
        while let Some(section) = lines.next() {
            let mut groups = Vec::new();
            while lines.peek().is_some_and(|l| !l.starts_with('[')) {
                if let Some(name) = lines.peek().and_then(|l| l.strip_prefix("= ")) {
                    lines.next();
                    groups.extend(trees.av.iter().find(|k| k.name == name).cloned());
                } else {
                    groups.push(known(&mut lines));
                }
            }
            *match section {
                "[av]" => &mut trees.av,
                "[text]" => &mut trees.text,
                "[shape]" => &mut trees.shape,
                "[camera]" => &mut trees.camera,
                "[light]" => &mut trees.light,
                "[mask]" => &mut trees.mask,
                _ => &mut trees.effect,
            } = groups;
        }
        trees
    })
}

/// The node of the next line, with the deeper ones after it.
fn known(lines: &mut std::iter::Peekable<impl Iterator<Item = &'static str>>) -> Known {
    let depth = |l: &str| -> usize { l.split('\t').next().unwrap().parse().unwrap() };
    let line = lines.next().unwrap();
    let column = |i: usize| line.split('\t').nth(i).unwrap_or("");
    let hex = |s: &str| u32::from_str_radix(s.trim_start_matches("0x"), 16);
    let mut value = [0.0; 4];
    for (to, v) in value.iter_mut().zip(column(11).split_whitespace()) {
        *to = v.parse().unwrap();
    }
    let mut range = column(10).split(' ');
    let range = (
        range.next().map_or(0, |f| hex(f).unwrap_or(0)),
        range.next().map_or(0.0, |v| v.parse().unwrap()),
        range.next().map_or(0.0, |v| v.parse().unwrap()),
    );
    let mut node = Known {
        name: column(1).into(),
        english: column(2).into(),
        start: match column(1) {
            // (AE says so of these two.)
            "ADBE Position_0" | "ADBE Position_1" => Start::Never,
            "ADBE Anchor Point" | "ADBE Position" => Start::Place,
            _ => Start::Value,
        },
        group: match column(3) {
            "0" => StreamGroup::Leaf,
            "1" => StreamGroup::Named,
            _ => StreamGroup::Indexed,
        },
        // (AEGP_StreamType.)
        kind: match column(4) {
            "1" => StreamKind::ThreeDSpatial,
            "2" => StreamKind::ThreeD,
            "3" => StreamKind::TwoDSpatial,
            "4" => StreamKind::TwoD,
            "5" => StreamKind::OneD,
            "6" => StreamKind::Color,
            "8" => StreamKind::Marker,
            "10" => StreamKind::Mask,
            "12" => StreamKind::Text,
            _ => StreamKind::NoData,
        },
        flags: hex(column(5)).unwrap(),
        units: column(6),
        varies: column(7) == "1",
        interpolations: hex(column(8)).unwrap_or(0),
        range,
        stream: column(9).parse().ok(),
        value,
        members: Vec::new(),
    };
    while lines
        .peek()
        .is_some_and(|l| !l.starts_with(['[', '=']) && depth(l) > depth(line))
    {
        node.members.push(known(lines));
    }
    node
}

#[cfg(test)]
mod tests {
    use super::*;

    fn node(name: &str, group: StreamGroup, children: Vec<StreamNode>) -> StreamNode {
        StreamNode {
            match_name: name.into(),
            group,
            children,
            ..StreamNode::default()
        }
    }

    fn number(name: &str, value: f64) -> StreamNode {
        StreamNode {
            kind: StreamKind::OneD,
            value: [value, 0.0, 0.0, 0.0],
            ..node(name, StreamGroup::Leaf, Vec::new())
        }
    }

    fn node_of(name: &str, kind: StreamKind) -> StreamNode {
        StreamNode {
            kind,
            ..node(name, StreamGroup::Leaf, Vec::new())
        }
    }

    /// The entries at `path` under the layer.
    fn at<'a>(tree: &'a [TreeEntry], path: &[&str]) -> &'a TreeEntry {
        path.iter().fold(&tree[0], |e, name| {
            let member = e.children.iter().map(|c| &tree[*c as usize]);
            let mut member = member.filter(|c| c.match_name == *name);
            member.next().unwrap_or_else(|| panic!("no {name}"))
        })
    }

    fn whole(kind: LayerKind, sent: StreamNode, streams: &[LayerStream]) -> Tree {
        let tree = Tree {
            sent: Some(Arc::new(sent)),
            whole: OnceLock::new(),
        };
        tree.entries(1, kind, streams);
        tree
    }

    /// AE 26.2.1 has these groups of a solid, in this order, and 163 streams in all
    /// (the layer among them) while nothing of it is used.
    #[test]
    fn an_untouched_layer_has_all_of_ae_s_groups() {
        let tree = whole(LayerKind::Av, StreamNode::default(), &[]);
        let tree = tree.entries(1, LayerKind::Av, &[]);
        assert_eq!(tree.len(), 163);
        let names = tree[0].children.iter();
        let names: Vec<_> = names
            .map(|c| tree[*c as usize].match_name.trim_start_matches("ADBE "))
            .collect();
        assert_eq!(
            names,
            [
                "Marker",
                "Time Remapping",
                "MTrackers",
                "Mask Parade",
                "Effect Parade",
                "Transform Group",
                "Layer Styles",
                "Plane Options Group",
                "Extrsn Options Group",
                "Material Options Group",
                "Audio Group",
                "Data Group",
                "Layer Overrides",
                "Layer Sets",
                "Source Options Group"
            ]
        );
        assert!(at(tree, &["ADBE Mask Parade"]).children.is_empty());
        assert!(!at(tree, &["ADBE Layer Styles"]).modified);
        let shadow = ["ADBE Layer Styles", "dropShadow/enabled"];
        assert_eq!(at(tree, &shadow).flags, 0xa);
        let opacity = at(tree, &["ADBE Transform Group", "ADBE Opacity"]);
        assert_eq!((opacity.value[0], opacity.units), (100.0, "percent"));
        for (kind, count) in [
            (LayerKind::Text, 170),
            (LayerKind::Camera, 29),
            (LayerKind::Light, 30),
        ] {
            let tree = whole(kind, StreamNode::default(), &[]);
            assert_eq!(tree.entries(1, kind, &[]).len(), count, "{kind:?}");
        }
    }

    /// What BAE says is where AE has it; what it does not, is the layer stream's or as
    /// in a new layer.
    #[test]
    fn what_bae_sends_is_in_its_place() {
        let effect = node(
            "CC Blur",
            StreamGroup::Named,
            vec![number("CC Blur-0001", 7.0)],
        );
        let sent = node(
            "ADBE AV Layer",
            StreamGroup::Named,
            vec![
                node(
                    "ADBE Transform Group",
                    StreamGroup::Named,
                    vec![number("ADBE Opacity", 40.0)],
                ),
                node("ADBE Effect Parade", StreamGroup::Indexed, vec![effect]),
                node("BAE Only", StreamGroup::Named, Vec::new()),
            ],
        );
        let turned = LayerStream {
            which: 3,
            value: [30.0, 0.0, 0.0, 0.0],
            animated: true,
            expression: None,
        };
        let streams = [turned];
        let tree = whole(LayerKind::Av, sent, &streams);
        let tree = tree.entries(1, LayerKind::Av, &streams);
        let transform = |name| at(tree, &["ADBE Transform Group", name]);
        assert_eq!(transform("ADBE Opacity").value[0], 40.0);
        assert!(transform("ADBE Opacity").modified && !transform("ADBE Scale").modified);
        let turn = transform("ADBE Rotate Z");
        assert_eq!((turn.value[0], turn.animated), (30.0, true));
        let blur = at(tree, &["ADBE Effect Parade", "CC Blur"]);
        let members: Vec<_> = blur.children.iter().map(|c| &tree[*c as usize]).collect();
        assert_eq!(members[0].match_name, "CC Blur-0001");
        assert_eq!(members[1].match_name, "ADBE Effect Built In Params");
        assert_eq!((members.len(), blur.flags), (2, 9));
        // Something of BAE's comes last.
        let last = tree[0].children.last().unwrap();
        assert_eq!(tree[*last as usize].match_name, "BAE Only");
        for (i, e) in tree.iter().enumerate().skip(1) {
            let group = &tree[e.parent.unwrap() as usize];
            assert!(group.children.contains(&(i as u32)));
        }
    }

    /// What a frame of a hundred layers costs a plug-in that walks them all, and one
    /// that walks none. `cargo test -p bae-aex-runner --lib tree_cost -- --ignored
    /// --nocapture`, optimized (CARGO_PROFILE_TEST_OPT_LEVEL=3).
    #[test]
    #[ignore = "a measurement"]
    fn tree_cost() {
        let sent = node(
            "ADBE AV Layer",
            StreamGroup::Named,
            vec![node(
                "ADBE Transform Group",
                StreamGroup::Named,
                vec![number("ADBE Opacity", 40.0), number("ADBE Rotate Z", 4.0)],
            )],
        );
        // Three effects with sixty parameters each.
        let params: Vec<_> = (1..=60)
            .map(|i| ParamStream {
                match_name: format!("CC Blur-{i:04}"),
                kind: StreamKind::OneD,
                ..ParamStream::default()
            })
            .collect();
        let values = params.iter().map(|p| number(&p.match_name, 2.0)).collect();
        let effect = StreamNode {
            definition: Some(1),
            ..node("CC Blur", StreamGroup::Named, values)
        };
        let mut with = sent.clone();
        let effects = vec![effect; 3];
        with.children
            .push(node("ADBE Effect Parade", StreamGroup::Indexed, effects));
        let mut layers = crate::using::comp_layers("");
        layers[0].definitions = vec![bae_aex_host::definitions::Definition {
            id: 1,
            params: Some(params),
            ..Default::default()
        }];
        receive_effects(&mut layers);
        let (sent, with) = (Arc::new(sent), Arc::new(with));
        for (what, sent, count) in [
            ("walks none", None, 0),
            ("walks all", Some(&sent), 163),
            ("walks all, with three effects each", Some(&with), 340),
        ] {
            let began = std::time::Instant::now();
            for _ in 0..50 {
                for _ in 0..100 {
                    let tree = Tree {
                        sent: sent.cloned(),
                        whole: OnceLock::new(),
                    };
                    assert!(tree.entries(1, LayerKind::Av, &[]).len() >= count);
                }
            }
            let ms = began.elapsed().as_secs_f64() * 20.0;
            println!("{what}: {ms:.3} ms a frame");
        }
    }

    /// A parameter of every kind, as AE 26.2.1 has those of our own plug-in: all of them,
    /// the ones without a value too, after the layer it is on.
    #[test]
    fn an_effect_has_all_its_parameters() {
        use bae_aex_host::definitions::{Definition, Told};
        use bae_model::Value;
        use bae_model::effect::{EffectDef, EffectParamDef, ParamFlags, ParamKind};

        let slider = |min: f64, max: f64, display: &str| ParamKind::Slider {
            valid_min: min,
            valid_max: max,
            slider_min: min,
            slider_max: max,
            precision: 1,
            integer: false,
            display: display.into(),
        };
        let hidden = ParamFlags {
            hidden: true,
            ..ParamFlags::default()
        };
        let still = ParamFlags {
            cannot_time_vary: true,
            ..ParamFlags::default()
        };
        let none = ParamFlags::default();
        let options = ["a", "b", "c"].map(String::from).to_vec();
        let white = Value::Color([1.0; 4]);
        let params = [
            (
                "Case",
                slider(0.0, 1000.0, "none"),
                Some(Value::Float(0.0)),
                none,
            ),
            ("Layer", ParamKind::Layer, None, none),
            (
                "Point",
                ParamKind::Point,
                Some(Value::Vec2([0.5, 0.5])),
                none,
            ),
            ("Angle", ParamKind::Angle, Some(Value::Float(30.0)), none),
            ("Color", ParamKind::Color, Some(white), none),
            (
                "Checkbox",
                ParamKind::Checkbox,
                Some(Value::Bool(true)),
                none,
            ),
            (
                "Popup",
                ParamKind::Popup { options },
                Some(Value::Int(2)),
                none,
            ),
            (
                "Fixed",
                slider(0.0, 100.0, "percent"),
                Some(Value::Float(2.5)),
                none,
            ),
            ("Topic", ParamKind::GroupStart, None, none),
            (
                "Still",
                slider(-5.0, 5.0, "none"),
                Some(Value::Float(3.0)),
                still,
            ),
            ("", ParamKind::GroupEnd, None, none),
            ("Path", ParamKind::Path, None, none),
            (
                "Hidden",
                slider(0.0, 9.0, "none"),
                Some(Value::Float(0.0)),
                hidden,
            ),
            ("Data", ParamKind::ArbitraryData, None, none),
        ];
        let params = params.into_iter().zip(1..);
        let effect = Arc::new(EffectDef {
            match_name: "BAE Probe".into(),
            name: "BAE Probe".into(),
            category: String::new(),
            plugin: None,
            params: params
                .map(|((name, kind, default, flags), id)| EffectParamDef {
                    id,
                    name: name.into(),
                    match_name: None,
                    kind,
                    default,
                    flags,
                })
                .collect(),
            thread_safe: true,
            gpu: false,
        });
        let definition = Definition::of(effect);
        let sent = StreamNode {
            definition: Some(definition.id),
            // BAE sends those with a value.
            children: vec![
                number("BAE Probe-0001", 1.0),
                StreamNode {
                    value: [80.0, 135.0, 0.0, 0.0],
                    ..node_of("BAE Probe-0003", StreamKind::TwoDSpatial)
                },
                number("BAE Probe-0004", 30.0),
                number("BAE Probe-0008", 40.0),
            ],
            ..node("BAE Probe", StreamGroup::Named, Vec::new())
        };
        let mut layers = crate::using::comp_layers("");
        layers[0].definitions = vec![definition];
        Told::default().tell(&mut layers);
        receive_effects(&mut layers);
        let sent = node(
            "",
            StreamGroup::Named,
            vec![node("ADBE Effect Parade", StreamGroup::Indexed, vec![sent])],
        );
        let tree = whole(LayerKind::Av, sent, &[]);
        let tree = tree.entries(1, LayerKind::Av, &[]);
        let effect = at(tree, &["ADBE Effect Parade", "BAE Probe"]);
        let said: Vec<_> = effect
            .children
            .iter()
            .map(|c| {
                let e = &tree[*c as usize];
                let (flags, least, most) = e.range.unwrap();
                format!(
                    "{} '{}' {:?} {:#x} {} {:#x} '{}' {flags:#x} {least} {most} {:?} {}",
                    e.match_name.trim_start_matches("BAE Probe-"),
                    &*e.name,
                    e.kind,
                    e.flags,
                    u8::from(e.varies),
                    e.interpolations,
                    e.units,
                    e.value,
                    u8::from(e.modified),
                )
            })
            .collect();
        // Number, name, type, flags, varies, interpolations, units, range, value, modified.
        assert_eq!(
            said,
            [
                "0000 '' Layer 0x3 0 0x0 '' 0x0 0 0 [1.0, 0.0, 0.0, 0.0] 0",
                "0001 'Case' OneD 0x1 1 0xffff '' 0x3 0 1000 [1.0, 0.0, 0.0, 0.0] 1",
                "0002 'Layer' Layer 0x1 0 0x0 '' 0x0 0 0 [0.0, 0.0, 0.0, 0.0] 0",
                "0003 'Point' TwoDSpatial 0x1 1 0xffff 'pixels' 0x4 0 0 [80.0, 135.0, 0.0, 0.0] 0",
                "0004 'Angle' OneD 0x1 1 0xffff 'degrees' 0x0 0 0 [30.0, 0.0, 0.0, 0.0] 0",
                "0005 'Color' Color 0x1 1 0xffff '' 0x7 -3921568.62745098 3921568.62745098 [1.0, 1.0, 1.0, 1.0] 0",
                "0006 'Checkbox' OneD 0x1 1 0x4 '' 0x3 0 1 [1.0, 0.0, 0.0, 0.0] 0",
                "0007 'Popup' OneD 0x1 1 0x4 '' 0x3 1 3 [2.0, 0.0, 0.0, 0.0] 0",
                "0008 'Fixed' OneD 0x1 1 0xffff 'percent' 0x3 0 100 [40.0, 0.0, 0.0, 0.0] 1",
                "0009 'Topic' NoData 0x1 0 0x0 '' 0x0 0 0 [0.0, 0.0, 0.0, 0.0] 1",
                "0010 'Still' OneD 0x1 0 0xffff '' 0x3 -5 5 [3.0, 0.0, 0.0, 0.0] 0",
                "0011 '' NoData 0x1 0 0x0 '' 0x0 0 0 [0.0, 0.0, 0.0, 0.0] 1",
                "0012 'Path' Mask 0x1 0 0x0 '' 0x0 0 0 [0.0, 0.0, 0.0, 0.0] 0",
                "0013 'Hidden' OneD 0x1003 1 0xffff '' 0x3 0 9 [0.0, 0.0, 0.0, 0.0] 0",
                "0014 'Data' Data 0x1 1 0x7 '' 0x4 0 0 [0.0, 0.0, 0.0, 0.0] 1",
                "ADBE Effect Built In Params '' NoData 0x1 0 0x0 '' 0x0 0 0 [0.0, 0.0, 0.0, 0.0] 0",
            ]
        );
    }
}
