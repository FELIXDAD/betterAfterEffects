//! A layer's property tree as AE's Dynamic Stream suite has it: every group of AE's in
//! AE's order, used or not (`gen/layer_tree.tsv`), with what BAE says of the layer in it.
//! Put together when a plug-in first asks about the layer.

use std::borrow::Cow;
use std::sync::{Arc, OnceLock};

use after_effects_sys as ae;
use bae_aex_host::ipc::{
    CompLayer, LayerKind, LayerStream, MaskPath, StreamGroup, StreamKind, StreamNode,
};

/// A node of the tree, as [`StreamNode`] has it, with its group's index and its members'
/// indices.
#[derive(Debug)]
pub(crate) struct TreeEntry {
    pub(crate) match_name: Cow<'static, str>,
    pub(crate) name: Cow<'static, str>,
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

    /// The tree, the layer itself first; empty when BAE sent none. `streams`: the
    /// layer's, for what is not in the tree BAE sent.
    pub(crate) fn entries(&self, kind: LayerKind, streams: &[LayerStream]) -> &[TreeEntry] {
        let Some(sent) = &self.sent else {
            return &[];
        };
        self.whole.get_or_init(|| {
            let mut made = Made {
                out: Vec::with_capacity(224),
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
    streams: &'a [LayerStream],
}

impl Made<'_> {
    /// Adds a node and all under it: `known` is AE's, `sent` BAE's of the same name;
    /// `members`: AE's members of it.
    fn add(
        &mut self,
        parent: Option<u32>,
        known: Option<&'static Known>,
        sent: Option<&StreamNode>,
        members: &'static [Known],
    ) -> u32 {
        let at = self.out.len() as u32;
        self.out.push(self.entry(parent, known, sent));
        let given = sent.map_or(&[][..], |s| &s.children);
        let mut children = Vec::with_capacity(members.len().max(given.len()));
        let mut taken = vec![false; given.len()];
        // Members of an indexed group are BAE's, in its order; every effect ends alike.
        let indexed = known.is_some_and(|k| k.group == StreamGroup::Indexed);
        let its_members = match known.map_or("", |k| k.name) {
            "ADBE Effect Parade" => &trees().effect[..],
            "ADBE Mask Parade" => &trees().mask[..],
            _ => &[],
        };
        for k in members.iter().filter(|_| !indexed) {
            let i = given.iter().position(|s| s.match_name == k.name);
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
        let modified = children.iter().any(|c| self.out[*c as usize].modified)
            || indexed && !children.is_empty();
        let entry = &mut self.out[at as usize];
        entry.modified |= modified;
        entry.children = children;
        at
    }

    fn entry(
        &self,
        parent: Option<u32>,
        known: Option<&'static Known>,
        sent: Option<&StreamNode>,
    ) -> TreeEntry {
        let Some(k) = known else {
            let sent = sent.expect("AE's or BAE's");
            let group = sent.group != StreamGroup::Leaf || parent.is_none();
            let named = group && sent.match_name != "ADBE Mask Atom";
            return TreeEntry {
                match_name: sent.match_name.clone().into(),
                name: sent.name.clone().into(),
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
        let mut animated = stream.is_some_and(|s| s.animated);
        let (mut path, mut text) = (None, None);
        let mut flags = k.flags;
        if let Some(s) = sent {
            let numbers = match s.kind {
                StreamKind::OneD => 1,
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
        // (AE says so of these two, and not of a place, whose usual one BAE does not know.)
        let split = ["ADBE Position_0", "ADBE Position_1"].contains(&k.name);
        let place = ["ADBE Anchor Point", "ADBE Position"].contains(&k.name);
        let modified = split
            || animated
            || path.is_some()
            || text.is_some()
            || !place && value != k.value && (sent.is_some() || stream.is_some());
        TreeEntry {
            match_name: k.name.into(),
            name: k.english.into(),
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
/// Of effects and shape groups, which users name; its interface has no name for it.
const NAMED: u32 = 8;
const ANY: u32 = 0xffff;

/// A line of the table.
#[derive(Clone, Debug)]
struct Known {
    name: &'static str,
    english: &'static str,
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
    members: Vec<Known>,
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
        name: column(1),
        english: column(2),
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
        tree.entries(kind, streams);
        tree
    }

    /// AE 26.2.1 has these groups of a solid, in this order, and 163 streams in all
    /// (the layer among them) while nothing of it is used.
    #[test]
    fn an_untouched_layer_has_all_of_ae_s_groups() {
        let tree = whole(LayerKind::Av, StreamNode::default(), &[]);
        let tree = tree.entries(LayerKind::Av, &[]);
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
            assert_eq!(tree.entries(kind, &[]).len(), count, "{kind:?}");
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
        let tree = tree.entries(LayerKind::Av, &streams);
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
        let sent = Arc::new(sent);
        trees();
        for walks in [false, true] {
            let began = std::time::Instant::now();
            for _ in 0..50 {
                for _ in 0..100 {
                    let tree = Tree {
                        sent: Some(sent.clone()),
                        whole: OnceLock::new(),
                    };
                    if walks {
                        assert!(tree.entries(LayerKind::Av, &[]).len() > 100);
                    }
                }
            }
            let ms = began.elapsed().as_secs_f64() * 20.0;
            println!("walks {walks}: {ms:.3} ms a frame");
        }
    }
}
