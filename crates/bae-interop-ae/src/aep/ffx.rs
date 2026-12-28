//! AE animation presets (`.ffx`, RIFX `FaFX`). After a header (`beso`: the
//! time base at 12 and the frame rate, 16.16, at 16) a preset lists where
//! its parts go, as matchName paths from the layer (`tdsp`, each followed by
//! the part's name, `tdsn`) up to an end sentinel, then the parts in the same
//! order: an effect (`sspc`: definition and values, as in projects), a
//! property (`tdbs`, a path's `om-s`), a group (`tdgp`; a mask's is preceded
//! by `mkif`) or text (`btds` + `btgu`). A path names a group's members with
//! their index (`tdix`, -1 for what a layer has one of).
//!
//! What applying one does (AE 26.2.1, each case saved and applied there): an
//! item of a list (an effect, a mask, a shape, a text animator, a style) is
//! added at its end; a part of such an item saved without it (Mask Opacity, a
//! shape's Fill) comes in a new one, all parts of the same index in the same
//! one; a list saved whole replaces the layer's ([`Ffx::replaces`]).
//!
//! Read: effects (values, keys, expressions; pseudo effects with their
//! definitions), the layer's properties (Transform, Source Text, text
//! options …; those BAE does not use yet kept as AE data and listed in
//! [`Ffx::unused`]), layer contents (masks, shape items, text animators, as
//! the .aep reader reads them) and Photoshop layer styles. What is not read is
//! listed in [`Ffx::skipped`].

use std::collections::HashMap;
use std::sync::Arc;

use bae_model::layer_styles;
use bae_model::{AttrMap, AttrSpec, EffectDef, PrimSpec, PrimTree, PrimType, Value};

use super::{
    Chunk, Clock, Effects, Fields, LAYER_STYLES, LayerFlags, LayerInfo, PARAM_COLOR,
    PERCENT_AS_FRACTION, PropContext, ReportItem, UNLINKED, hidden, items, mask, masks,
    param_types, pard, parse_chunks, raw_prop, reshape, shape_contents, shape_item, source_text,
    text_animator, text_animators,
};
use crate::Error;
use crate::names::{self, Segment};

/// What a preset adds to a layer.
#[derive(Clone, Debug, Default)]
pub struct Ffx {
    pub effects: Vec<FfxEffect>,
    pub properties: Vec<FfxProperty>,
    pub styles: Vec<FfxStyle>,
    pub contents: Vec<FfxContent>,
    /// The layer's folders whose whole group the preset has (`effects`,
    /// `masks`, `contents`, `animators`, `layer_styles`): what the layer has
    /// there gives way to the preset's.
    pub replaces: Vec<&'static str>,
    /// Parts not read yet, by their names in the preset.
    pub skipped: Vec<String>,
    /// Layer properties read but not used by BAE yet (kept as AE data), by
    /// their AE matchNames.
    pub unused: Vec<String>,
    /// The size of the layer the preset was saved from: effect points are
    /// fractions of it, and AE applies them at that size on any layer
    /// (AE 26.2.1).
    pub size: [f64; 2],
    /// The pixel aspect ratios of that layer and of its comp: a layer and a
    /// comp with others get points and positions as wide on the screen.
    pub aspect: [f64; 2],
    /// The size of that layer's source, which its anchor point is a fraction
    /// of: one pixel for a layer without (text, shapes, cameras, lights).
    pub source: [f64; 2],
    /// Whether its anchor point came with the whole Transform group: AE puts
    /// that one at the same place in the picture of a layer of another size,
    /// an anchor point saved alone at the same pixel (26.2.1).
    pub anchor_in_picture: bool,
    /// The masks' ids and names (a text path names its mask by id).
    mask_ids: Vec<(u32, String)>,
    /// Text paths, by their mask's id, until every mask is read.
    text_paths: Vec<(Vec<String>, u32)>,
}

/// Layer contents a preset adds (masks, shape items, text animators), with
/// BAE's attributes. Mask paths are as AE keeps them: pixels from the middle
/// of the layer.
#[derive(Clone, Debug)]
pub struct FfxContent {
    /// The layer's folder they go in: `masks`, `contents` or `animators`.
    pub container: &'static str,
    pub tree: PrimTree,
}

/// An effect of a preset.
#[derive(Clone, Debug)]
pub struct FfxEffect {
    pub match_name: String,
    /// The instance's name (the effect's, or what it was renamed to).
    pub name: String,
    /// The effect's own name, in the language of the AE that wrote it.
    pub default_name: String,
    /// Whether it is on.
    pub enabled: bool,
    /// A pseudo effect's own definition.
    pub definition: Option<EffectDef>,
    /// Parameter values, keys and expressions (`param:NNNN`), as AE keeps
    /// them: points are fractions of [`Ffx::size`], checkboxes and popups
    /// numbers; key times from the preset's start. Also the Compositing
    /// Options ([`super::compositing_attr`]), whose Effect Opacity can have
    /// an expression too, [`bae_model::effect::STATE_ATTR`] and, where the
    /// preset has the mask the effect is limited to, a reference to it.
    pub params: AttrMap,
    /// Puppet pins and paint strokes, in pixels of [`Ffx::size`].
    pub children: Vec<PrimTree>,
    /// The mask it is limited to, by its id or its place among the preset's.
    mask: Option<u32>,
}

/// A layer property of a preset, as the BAE attribute it maps to.
#[derive(Clone, Debug)]
pub struct FfxProperty {
    /// AE's matchNames from the layer down.
    pub path: Vec<String>,
    /// The BAE attribute of a layer.
    pub attr: String,
    pub spec: AttrSpec,
}

/// A Photoshop layer style of a preset (Layer Styles ▸ Drop Shadow …), or its
/// Blending Options.
#[derive(Clone, Debug)]
pub struct FfxStyle {
    /// `dropShadow` … ([`layer_styles::GROUPS`]); [`layer_styles::PRIM`] for
    /// all of them, switched off.
    pub token: String,
    /// Whether the style is on.
    pub enabled: bool,
    /// `param:<id>` → its value, keys and expression, for what the preset has.
    pub values: AttrMap,
}

/// The lists of a layer: the folder BAE has each in, and its group's path.
const LISTS: [(&str, &[&str]); 5] = [
    ("effects", &["ADBE Effect Parade"]),
    ("masks", &["ADBE Mask Parade"]),
    ("contents", &["ADBE Root Vectors Group"]),
    (
        "animators",
        &["ADBE Text Properties", "ADBE Text Animators"],
    ),
    (layer_styles::PRIM, &[LAYER_STYLES]),
];

/// How many steps of `path` lead to the item of a list the part is in, when
/// the preset has only a part of that item.
fn item_of(path: &[&str]) -> Option<usize> {
    let (_, list) = LISTS[1..].iter().find(|(_, l)| path.starts_with(l))?;
    (path.len() > list.len() + 1).then_some(list.len() + 1)
}

const TRANSFORM: &str = "ADBE Transform Group";
const TEXT: &str = "ADBE Text Properties";
/// A text animator's path from its layer.
const TEXT_ANIMATOR: [&str; 3] = [
    "ADBE Text Properties",
    "ADBE Text Animators",
    "ADBE Text Animator",
];

/// One step of a part's path: a matchName and which of its group's items it
/// is (the bytes of its `tdmn` and `tdix`).
#[derive(PartialEq)]
struct Step<'a> {
    name: &'a [u8],
    index: &'a [u8],
}

impl Step<'_> {
    fn match_name(&self) -> String {
        Fields(self.name).cstr(0, self.name.len())
    }
}

impl<'a> Chunk<'a> {
    /// An empty property group.
    fn group() -> Self {
        Chunk {
            id: *b"LIST",
            list: Some(*b"tdgp"),
            data: &[],
            children: Vec::new(),
        }
    }

    fn leaf(id: &[u8; 4], data: &'a [u8]) -> Self {
        Chunk {
            id: *id,
            list: None,
            data,
            children: Vec::new(),
        }
    }

    /// Puts `part` into this group at `path`, inside the groups on the way:
    /// those there are, else new ones, which keep their index.
    fn put(&mut self, path: &[Step<'a>], part: &Chunk<'a>) {
        let Some((step, rest)) = path.split_first() else {
            return;
        };
        if rest.is_empty() {
            self.children.push(Chunk::leaf(b"tdmn", step.name));
            self.children.push(part.clone());
            return;
        }
        let there = self.children.windows(2).position(|c| {
            c[0].is(b"tdmn")
                && c[0].data == step.name
                && c[1].child(b"tdix").is_some_and(|i| i.data == step.index)
        });
        let at = there.unwrap_or(self.children.len()) + 1;
        if there.is_none() {
            let mut group = Chunk::group();
            group.children.push(Chunk::leaf(b"tdix", step.index));
            self.children.push(Chunk::leaf(b"tdmn", step.name));
            self.children.push(group);
        }
        self.children[at].put(rest, part);
    }
}

/// The path after a preset's last part.
pub(super) const END: &str = "ADBE End of path sentinel";

/// The effect the `.ffx` preset that begins with `head` is for: the only part
/// it has. (It names its parts at its start, before what they hold.)
pub fn ffx_effect(head: &[u8]) -> Option<String> {
    if !is_ffx(head) {
        return None;
    }
    let mut only = None;
    let mut at = 12;
    loop {
        let size = Fields(head).u32(at + 4)? as usize;
        let (id, body) = (head.get(at..at + 4)?, at + 8);
        let list = match id {
            b"LIST" => head.get(body..body + 4)?,
            _ => &[],
        };
        if list == b"besc" {
            at = body + 4;
            continue;
        }
        if list == b"tdsp" {
            let path = parse_chunks(head.get(body + 4..body.checked_add(size)?)?, 0).ok()?;
            let steps = path.iter().filter(|s| s.is_list(b"tdsi"));
            let names = steps.filter_map(|s| s.child(b"tdmn"));
            let names: Vec<String> = names
                .map(|n| Fields(n.data).cstr(0, n.data.len()))
                .collect();
            match &names[..] {
                [end] if end == END => return only,
                [parade, effect] if parade == "ADBE Effect Parade" && only.is_none() => {
                    only = Some(effect.clone());
                }
                _ => return None,
            }
        }
        at = body.checked_add(size)? + size % 2;
    }
}

/// Whether `bytes` look like an `.ffx` preset.
pub fn is_ffx(bytes: &[u8]) -> bool {
    bytes.len() >= 12 && &bytes[..4] == b"RIFX" && &bytes[8..12] == b"FaFX"
}

/// Reads an `.ffx` preset.
pub fn read_ffx(bytes: &[u8]) -> Result<Ffx, Error> {
    let error = |what: &str| Error::Format(format!(".ffx: {what}"));
    if !is_ffx(bytes) {
        return Err(error("not an After Effects preset (no RIFX/FaFX header)"));
    }
    let len = u32::from_be_bytes(bytes[4..8].try_into().expect("4 bytes")) as usize;
    let body = bytes
        .get(12..(8 + len).min(bytes.len()))
        .ok_or_else(|| error("truncated"))?;
    let root = parse_chunks(body, 0)?;
    let besc = root
        .iter()
        .find(|c| c.is_list(b"besc"))
        .ok_or_else(|| error("no preset body (besc)"))?;
    // Keys stay where the preset has them, on a frame of the layer they go to
    // or not (AE 26.2.1).
    let clock = Clock {
        base: besc
            .child(b"beso")
            .and_then(|b| Fields(b.data).u32(12))
            .filter(|b| *b != 0)
            .map_or(1.0, f64::from),
        fps: f64::INFINITY,
    };
    // The targets, then their parts in the same order.
    let mut targets: Vec<(Vec<Step<'_>>, String)> = Vec::new();
    // Each part, with the `mkif` before it (a mask's settings).
    let mut parts: Vec<(&Chunk<'_>, &[u8])> = Vec::new();
    let mut mkif: &[u8] = &[];
    let mut ended = false;
    for c in &besc.children {
        if c.is_list(b"tdsp") {
            let path: Vec<Step<'_>> = c
                .children
                .iter()
                .filter(|s| s.is_list(b"tdsi"))
                .filter_map(|s| {
                    Some(Step {
                        name: s.child(b"tdmn")?.data,
                        index: s.child(b"tdix").map_or(&[], |i| i.data),
                    })
                })
                .collect();
            if path.first().is_some_and(|m| m.match_name() == END) {
                ended = true;
            } else if !ended {
                targets.push((path, String::new()));
            }
        } else if c.is(b"tdsn") && !ended {
            if let Some(t) = targets.last_mut() {
                t.1 = pard::text(c.data);
            }
        } else if ended && c.is(b"mkif") {
            mkif = c.data;
        } else if ended && c.list.is_some() && !c.is_list(b"btgu") {
            // `btgu` belongs to the text before it.
            parts.push((c, std::mem::take(&mut mkif)));
        }
    }
    let layer = LayerInfo {
        id: 0,
        name: String::new(),
        kind: "solid",
        source: None,
        parent: None,
        matte_layer: None,
        matte_above: false,
        start: 0.0,
        in_point: 0.0,
        out_point: 0.0,
        stretch: 100.0,
        flags: LayerFlags::default(),
        blend: 2,
        dancing: false,
        matte: 0,
        quality: 2,
        label: 0,
        light: 0,
        towards_letters: false,
        named: false,
    };
    // The layer size the preset was saved from, at bytes 28–31 of `beso`.
    // All 621 presets AE 26.2.1 ships (macOS) have a `beso` of 50 or 56
    // bytes with it (575 saved from 1920 × 1080, the others from 720 × 480,
    // 720 × 486 and a few more), so 1920 × 1080 stands in only for a damaged
    // file with a shorter one.
    let beso = Fields(besc.child(b"beso").map_or(&[], |b| b.data));
    // The two pixel aspect ratios after it.
    let aspect = |at| {
        beso.f64(at)
            .filter(|a| a.is_finite() && *a > 0.0)
            .unwrap_or(1.0)
    };
    let mut out = Ffx {
        size: beso
            .u16(28)
            .zip(beso.u16(30))
            .map_or([1920.0, 1080.0], |(w, h)| [f64::from(w), f64::from(h)]),
        aspect: [aspect(32), aspect(40)],
        // Bytes 20–23 say what the layer was: 0 one with a source, 1 a light,
        // 2 a camera, 3 text, 4 shapes.
        source: match (beso.u32(20), beso.u16(24), beso.u16(26)) {
            (Some(0), Some(w), Some(h)) if w > 0 && h > 0 => [f64::from(w), f64::from(h)],
            _ => [1.0; 2],
        },
        ..Ffx::default()
    };
    let mut report = Vec::new();
    let cx = PropContext {
        clock: &clock,
        layer: &layer,
        path: LAYER,
    };
    // AE writes an effect's parameter table (and a pseudo effect's
    // definition) with its first instance only.
    let mut types = HashMap::new();
    for (part, _) in &parts {
        param_types(std::slice::from_ref(*part), &mut types);
    }
    let mut parts = targets.iter().zip(parts).peekable();
    // The Layer Styles, put together from the parts that have some of them.
    let mut styles = Chunk::group();
    while let Some(((path, name), part)) = parts.next() {
        let at: Vec<String> = path.iter().map(Step::match_name).collect();
        let at: Vec<&str> = at.iter().map(String::as_str).collect();
        if at.is_empty() {
            continue;
        }
        for (folder, list) in LISTS {
            if list.starts_with(&at) && !out.replaces.contains(&folder) {
                out.replaces.push(folder);
            }
        }
        if at == [LAYER_STYLES] {
            // (Hidden: a layer without styles.)
            if !hidden(part.0) {
                styles = part.0.clone();
            }
            continue;
        }
        if at[0] == LAYER_STYLES {
            styles.put(&path[1..], part.0);
            continue;
        }
        // Parts of one item saved without the item: AE puts them in a new one,
        // all of the same index in the same one.
        let read = if let Some(own) = item_of(&at) {
            let mut item = Chunk::group();
            item.put(&path[own..], part.0);
            while let Some(((path, _), part)) =
                parts.next_if(|((p, _), _)| p.len() > own && p[..own] == path[..own])
            {
                item.put(&path[own..], part.0);
            }
            let item = (&item, &[][..]);
            read_part(&mut out, &at[..own], "", item, &types, &cx, &mut report)
        } else {
            read_part(&mut out, &at, name, part, &types, &cx, &mut report)
        };
        if !read {
            out.skipped.push(if name.is_empty() {
                at.join(" > ")
            } else {
                name.clone()
            });
        }
    }
    read_styles(&mut out, &styles, &cx, &mut report);
    if !super::group_enabled(&styles) {
        out.styles.push(FfxStyle {
            token: layer_styles::PRIM.to_owned(),
            enabled: false,
            values: AttrMap::new(),
        });
    }
    // What the readers left out of a part they took.
    for name in report.into_iter().filter_map(|r| r.match_name) {
        if !out.skipped.contains(&name) {
            out.skipped.push(name);
        }
    }
    // A text path naming a mask the preset does not have names one of the
    // layer it was saved from: another layer has none with its id, so AE
    // sets no path.
    for (path, id) in std::mem::take(&mut out.text_paths) {
        if let Some((_, mask)) = out.mask_ids.iter().find(|(i, _)| *i == id) {
            let target = bae_model::PrimPath::new(&format!("{LAYER}/masks/{mask}"))
                .map_err(|e| error(&e.to_string()))?;
            out.properties.push(FfxProperty {
                path,
                attr: "text:path".into(),
                spec: AttrSpec::with_value(Value::PrimRef(target)),
            });
        }
    }
    for e in &mut out.effects {
        // (Magnify & Preserve Alpha says 0 for the one mask it brings.)
        let Some(id) = e.mask.take() else { continue };
        let named = out.mask_ids.iter().find(|(i, _)| *i == id);
        if let Some((_, mask)) = named.or_else(|| out.mask_ids.get(id as usize)) {
            let target = bae_model::PrimPath::new(&format!("{LAYER}/masks/{mask}"))
                .map_err(|e| error(&e.to_string()))?;
            let target = AttrSpec::with_value(Value::PrimRef(target));
            e.params.insert(bae_model::effect::MASK_ATTR.into(), target);
        }
    }
    for i in 1..out.effects.len() {
        let (first, rest) = out.effects.split_at_mut(i);
        let e = &mut rest[0];
        if pard::is_pseudo(&e.match_name) && e.definition.is_none() {
            e.definition = first.iter().find_map(|f| {
                f.definition
                    .clone()
                    .filter(|_| f.match_name == e.match_name)
            });
        }
    }
    untab(&mut out);
    // Text saved from a layer with Per-character 3D: AE turns it on, and the
    // 3D switch with it, for a text layer the preset goes on (byte 50; the
    // 3D switch is byte 49). A preset without text leaves a layer 2D, as any
    // preset does a layer without text (AE 26.2.1).
    let per_char_3d = besc
        .child(b"beso")
        .is_some_and(|b| b.data.len() >= 52 && b.data[50] == 1);
    let text = targets
        .iter()
        .filter_map(|(path, _)| path.first())
        .any(|m| m.match_name() == TEXT);
    if per_char_3d && text {
        out.properties.push(FfxProperty {
            path: Vec::new(),
            attr: PER_CHAR_3D.to_owned(),
            spec: AttrSpec::with_value(Value::Bool(true)),
        });
    }
    Ok(out)
}

/// A preset marks the names of its own parts with a leading tab, in their
/// names and in its expressions (`effect("\tFade Master Control")`); AE
/// drops the marks when it applies the preset. In an expression a mark is a
/// tab right after `("`, whatever is called; any other tab stays: after a
/// closing quote, in a string that is no call's argument, after `('` or
/// `( "` (AE 26.2.1, one crafted preset each; its own 621 presets have all
/// their 2184 marks after `("`).
fn untab(ffx: &mut Ffx) {
    let expression = |spec: &mut AttrSpec| {
        if let Some(x) = &mut spec.expression {
            // A lone tab (`split("\t")`) is no name: AE loses the whole
            // expression there.
            const MARK: &str = "(\"\t";
            let mut parts = x.source.split(MARK);
            let mut out = parts.next().unwrap_or_default().to_owned();
            for part in parts {
                out += if part.starts_with('"') { MARK } else { "(\"" };
                out += part;
            }
            x.source = out;
        }
    };
    for s in &mut ffx.styles {
        s.values.values_mut().for_each(expression);
    }
    for p in &mut ffx.properties {
        expression(&mut p.spec);
    }
    fn tree(t: &mut PrimTree, expression: &dyn Fn(&mut AttrSpec)) {
        for (attr, spec) in &mut t.spec.attrs {
            if attr == "name"
                && let Some(Value::String(n)) = &mut spec.value
            {
                *n = untabbed(n);
            }
            expression(spec);
        }
        t.children.iter_mut().for_each(|c| tree(c, expression));
    }
    for c in &mut ffx.contents {
        tree(&mut c.tree, &expression);
    }
    for e in &mut ffx.effects {
        e.name = untabbed(&e.name);
        e.params.values_mut().for_each(expression);
        e.children.iter_mut().for_each(|c| tree(c, &expression));
    }
}

fn untabbed(name: &str) -> String {
    name.strip_prefix('\t').unwrap_or(name).to_owned()
}

/// The layer a preset's paths start from: references between its parts
/// (a text path's mask) point under it, and applying a preset moves them to
/// where the parts went.
pub const PRESET_LAYER: &str = "/comps/preset/layers/preset";
const LAYER: &str = PRESET_LAYER;
/// Per-character 3D, which a preset turns on together with the 3D switch.
pub const PER_CHAR_3D: &str = "text:per_char_3d";

/// Reads one part of a preset (with the `mkif` before it), at `path` (AE's
/// matchNames from the layer, `name` its name in the preset), into `out`;
/// false when BAE cannot read it. `types`: the preset's parameter types.
fn read_part(
    out: &mut Ffx,
    path: &[&str],
    name: &str,
    (part, mkif): (&Chunk<'_>, &[u8]),
    types: &HashMap<String, u8>,
    cx: &PropContext<'_>,
    report: &mut Vec<ReportItem>,
) -> bool {
    let taken = |out: &Ffx, container: &str| -> Vec<PrimTree> {
        out.contents
            .iter()
            .filter(|c| c.container == container)
            .map(|c| c.tree.clone())
            .collect()
    };
    let add = |out: &mut Ffx, container: &'static str, tree: PrimTree| {
        out.contents.push(FfxContent {
            container,
            tree: bae_tree(tree),
        });
    };
    match (path, part.list.as_ref()) {
        (["ADBE Effect Parade", mn], Some(b"sspc")) => {
            let size = out.size;
            out.effects
                .push(effect(mn, name, part, size, types, cx, report));
            true
        }
        (["ADBE Mask Parade", "ADBE Mask Atom"], Some(b"tdgp")) => {
            let (tree, id) = mask(
                part,
                mkif,
                &taken(out, "masks"),
                (1.0, 1.0),
                cx.clock,
                cx.layer,
                LAYER,
                report,
            );
            if let Some(id) = id {
                out.mask_ids.push((id, tree.name.clone()));
            }
            add(out, "masks", tree);
            true
        }
        (["ADBE Mask Parade"], Some(b"tdgp")) => {
            let (trees, ids) = masks(part, (1.0, 1.0), cx.clock, cx.layer, LAYER, report);
            out.mask_ids.extend(ids);
            for tree in trees {
                add(out, "masks", tree);
            }
            true
        }
        (["ADBE Root Vectors Group"], Some(b"tdgp")) => {
            for tree in shape_contents(part, cx, report) {
                add(out, "contents", tree);
            }
            true
        }
        (["ADBE Root Vectors Group", mn], Some(b"tdgp")) => {
            match shape_item(mn, part, &taken(out, "contents"), cx, report) {
                Some(tree) => {
                    add(out, "contents", tree);
                    true
                }
                None => false,
            }
        }
        (path, Some(b"tdgp")) if *path == TEXT_ANIMATOR => {
            let tree = text_animator(part, &taken(out, "animators"), cx, report);
            add(out, "animators", tree);
            true
        }
        (["ADBE Text Properties", "ADBE Text Animators"], Some(b"tdgp")) => {
            for tree in text_animators(part, cx, report) {
                add(out, "animators", tree);
            }
            true
        }
        (["ADBE Text Properties", "ADBE Text Document"], Some(b"btds")) => {
            match source_text(part, cx.clock, cx.layer, LAYER, report) {
                // With an expression, AE keeps the layer's own text and style
                // (AE 26.2.1: Frame Number, the Number Counters); without
                // one, the preset's text replaces it.
                Some(mut spec) => {
                    if spec.expression.is_some() && spec.keyframes.is_empty() {
                        spec.value = None;
                    }
                    property(out, path, spec)
                }
                None => false,
            }
        }
        // A text path: a mask of the preset, by its id (0: none).
        ([.., "ADBE Text Path"], Some(b"tdbs")) => {
            let id = part
                .child(b"tdli")
                .and_then(|t| Fields(t.data).u32(0))
                .unwrap_or(0);
            if id != 0 {
                let path = path.iter().map(|m| (*m).to_owned()).collect();
                out.text_paths.push((path, id));
            }
            true
        }
        // `otst`: Orientation.
        ([.., mn], Some(b"tdbs" | b"otst")) => {
            let raw = raw_prop(part);
            let color = raw.dims() == 4;
            let units = match *mn {
                "ADBE Anchor Point" => [out.source[0], out.source[1], out.source[1]],
                _ if PERCENT_AS_FRACTION.contains(mn) => [100.0; 3],
                // ARGB, 0 to 255.
                _ if color => [1.0 / 255.0; 3],
                _ => [1.0; 3],
            };
            match raw.into_attr(mn, units, cx.clock, cx.layer, report, LAYER) {
                Some(spec) if color => property(out, path, reshape(spec, PARAM_COLOR)),
                Some(spec) => property(out, path, spec),
                None => false,
            }
        }
        // A group of them (Transform, the Effects, text options …): each
        // member, read as if it were a part of its own. What AE hides in it is
        // not the layer's (a 2D layer's X Rotation, a Position's X while its
        // dimensions are not separated).
        ([.., group], Some(b"tdgp")) => {
            let separated = *group == TRANSFORM && separated(part);
            out.anchor_in_picture |= *group == TRANSFORM;
            let mut all = true;
            for (mn, c) in items(part) {
                if hidden(c) || separated && mn == "ADBE Position" {
                    continue;
                }
                let mut at = path.to_vec();
                at.push(&mn);
                all &= read_part(out, &at, "", (c, &[]), types, cx, report);
            }
            all
        }
        _ => false,
    }
}

/// Whether the dimensions of Position are separated in a Transform group.
fn separated(transform: &Chunk<'_>) -> bool {
    transform
        .group_item("ADBE Position")
        .and_then(|p| Fields(p.child(b"tdsb")?.data).u32(0))
        .is_some_and(|flags| flags & 0x800 != 0)
}

/// Whether a layer property BAE does not use has the value a new layer has
/// (AE's text presets store these too): nothing is missing then.
fn at_default(mn: &str, a: &AttrSpec) -> bool {
    let default = match mn {
        "ADBE Text Variable Font Spacing" | "ADBE Envir Appear in Reflect" => 1.0,
        _ => return false,
    };
    !crate::import::is_authored(a) && a.value.as_ref().and_then(Value::as_f64) == Some(default)
}

/// A layer property at `path`: as BAE's attribute, else kept as AE data
/// (listed in [`Ffx::unused`]), as the .aep importer keeps it.
fn property(out: &mut Ffx, path: &[&str], spec: AttrSpec) -> bool {
    let segments: Vec<Segment> = path
        .iter()
        .map(|m| Segment {
            match_name: (*m).to_owned(),
            occurrence: 1,
        })
        .collect();
    let mapped = crate::mapping::property("Layer", &segments)
        .and_then(|m| Some((m.attr.to_owned(), crate::import::convert(&spec, m)?)));
    let mapped = mapped.map(|(attr, mut spec)| {
        // Points are read as 3D ones, as positions are.
        let def = bae_model::schema::attr_def(&bae_model::PrimType::LAYER, &attr);
        if def.is_some_and(|d| d.value_type == bae_model::ValueType::Vec2) {
            let keys = spec.keyframes.values_mut().map(|k| &mut k.value);
            for v in spec.value.iter_mut().chain(keys) {
                if let Value::Vec3([x, y, _]) = *v {
                    *v = Value::Vec2([x, y]);
                }
            }
        }
        (attr, spec)
    });
    let (attr, spec) = mapped.unwrap_or_else(|| {
        let mn = *path.last().expect("a property");
        if !at_default(mn, &spec) {
            out.unused.push(mn.to_owned());
        }
        (crate::names::encode_names(path), spec)
    });
    out.properties.push(FfxProperty {
        path: path.iter().map(|m| (*m).to_owned()).collect(),
        attr,
        spec,
    });
    true
}

/// A tree the .aep reader made (AE's names) with BAE's attributes, as the
/// importer maps them (the reader already left out the text animator
/// properties AE lists but nobody added).
fn bae_tree(mut tree: PrimTree) -> PrimTree {
    let ty = tree
        .spec
        .prim_type
        .as_ref()
        .map(|t| t.as_str().to_owned())
        .unwrap_or_default();
    for (name, a) in std::mem::take(&mut tree.spec.attrs) {
        if let Some(m) = name
            .strip_suffix(UNLINKED)
            .and_then(crate::names::decode)
            .and_then(|path| crate::mapping::property(&ty, &path))
        {
            tree.spec
                .attrs
                .insert(format!("{}_unlinked", m.attr).into(), a);
            continue;
        }
        if let Some(m) = crate::mapping::setting(&ty, &name) {
            match a.value.as_ref().and_then(|v| m.import(v)) {
                Some(v) => tree
                    .spec
                    .attrs
                    .insert(m.attr.to_owned().into(), AttrSpec::with_value(v)),
                None => tree.spec.attrs.insert(name, a),
            };
            continue;
        }
        let Some(m) =
            crate::names::decode(&name).and_then(|path| crate::mapping::property(&ty, &path))
        else {
            tree.spec.attrs.insert(name, a);
            continue;
        };
        match crate::import::convert(&a, m) {
            Some(b) => tree.spec.attrs.insert(m.attr.to_owned().into(), b),
            None => tree.spec.attrs.insert(name, a),
        };
    }
    if ty == "TextSelector" {
        if let Some(kind) = crate::mapping::selector_type(&tree.spec.attrs) {
            tree.spec.attrs.insert("selector_type".into(), kind);
        }
        crate::mapping::index_range(&mut tree.spec.attrs);
    }
    // AE groups an animator's selectors; in BAE they are the animator's own
    // children, as an imported project's (`import.rs`).
    if ty == "TextAnimator"
        && let Some(i) = tree.children.iter().position(|c| c.name == "selectors")
    {
        let group = tree.children.remove(i);
        tree.children.extend(group.children);
    }
    tree.children = tree.children.into_iter().map(bae_tree).collect();
    tree
}

/// The mask an effect (`sspc`) is limited to in its Compositing Options.
fn mask_of(sspc: &Chunk<'_>) -> Option<u32> {
    let masks = sspc
        .list_child(b"tdgp")?
        .group_item("ADBE Effect Built In Params")?
        .group_item("ADBE Effect Mask Parade")?;
    let mask = masks
        .group_item("ADBE Effect Mask")?
        .group_item("ADBE Effect Path Stream Ref")?
        .child(b"tdli")?;
    Fields(mask.data).u32(0)
}

/// An effect (`sspc`) of a preset; `name` its name in the preset, if any,
/// `size` that of the layer it was saved from.
fn effect(
    mn: &str,
    name: &str,
    part: &Chunk<'_>,
    size: [f64; 2],
    types: &HashMap<String, u8>,
    cx: &PropContext<'_>,
    report: &mut Vec<ReportItem>,
) -> FfxEffect {
    let definition = if pard::is_pseudo(mn) {
        pard::definition(mn, part).filter(|d| !d.params.is_empty())
    } else {
        None
    };
    let none = HashMap::new();
    let fx = Effects {
        types,
        defs: &none,
        // The layer it is applied to gives the others their defaults.
        unset: &HashMap::new(),
        layer_path: "",
        size: [1.0; 3],
        layer_ref: &|_| None,
        masks: &[],
        clock: cx.clock,
        layer: cx.layer,
    };
    let mut tree = fx.effect(mn, part, 2, &[], report);
    if !tree.children.is_empty() {
        // Pins and strokes are not typed by the effect's definition: they are
        // read in pixels at once.
        let fx = Effects {
            size: [size[0], size[1], size[1]],
            ..fx
        };
        tree.children = fx.effect(mn, part, 2, &[], &mut Vec::new()).children;
        for stroke in &mut tree.children {
            from_the_middle(stroke, size);
        }
    }
    let instance = tree
        .spec
        .attrs
        .get("name")
        .and_then(|a| a.value.as_ref())
        .and_then(|v| v.as_str())
        .map(str::to_owned);
    let enabled = (tree.spec.attrs.get("enabled"))
        .and_then(|a| a.value.as_ref()?.as_bool())
        .unwrap_or(true);
    let params = tree
        .spec
        .attrs
        .into_iter()
        .filter(|(k, _)| {
            k.starts_with("param:")
                || super::is_compositing_attr(k)
                || k == bae_model::effect::STATE_ATTR
        })
        .collect();
    let default_name = part.child(b"fnam").map(|f| pard::text(f.data));
    FfxEffect {
        match_name: mn.to_owned(),
        default_name: default_name.unwrap_or_default(),
        name: if name.is_empty() {
            instance.unwrap_or_else(|| mn.to_owned())
        } else {
            name.to_owned()
        },
        enabled,
        definition,
        params,
        children: tree.children.into_iter().map(bae_tree).collect(),
        mask: mask_of(part),
    }
}

/// A preset has the path of a paint stroke from the middle of the layer (its
/// size is `size`) and with where the stroke is moved to; BAE from the layer's
/// corner and without, as a project.
fn from_the_middle(stroke: &mut PrimTree, size: [f64; 2]) {
    let point = |name: &str| {
        let key = names::encode_names(&["ADBE Paint Transform", name]);
        let spec = stroke.spec.attrs.get(&key)?;
        let first = spec.keyframes.values().next().map(|k| &k.value);
        match first.or(spec.value.as_ref())? {
            Value::Vec2([x, y]) | Value::Vec3([x, y, _]) => Some([*x, *y]),
            _ => None,
        }
    };
    let [anchor, position] =
        ["ADBE Paint Anchor Point", "ADBE Paint Position"].map(|p| point(p).unwrap_or_default());
    let by = [0, 1].map(|i| size[i] / 2.0 + anchor[i] - position[i]);
    let path = names::encode_names(&["ADBE Paint Shape"]);
    let Some(spec) = stroke.spec.attrs.get_mut(&path) else {
        return;
    };
    let keys = spec.keyframes.values_mut().map(|k| &mut k.value);
    for value in spec.value.iter_mut().chain(keys) {
        if let Value::Bezier(path) = value {
            for v in &mut Arc::make_mut(path).vertices {
                *v = [v[0] + by[0], v[1] + by[1]];
            }
        }
    }
}

/// The styles in `group` (`ADBE Layer Styles`, whole or put together from
/// single parts), without those nobody added, which AE hides.
fn read_styles(
    out: &mut Ffx,
    group: &Chunk<'_>,
    cx: &PropContext<'_>,
    report: &mut Vec<ReportItem>,
) {
    for (mn, c) in items(group) {
        let blending = &layer_styles::GROUPS[0];
        let style = match mn.strip_suffix("/enabled") {
            Some(token) => layer_styles::group(token),
            None => (mn == "ADBE Blend Options Group").then_some(blending),
        };
        let Some(style) = style else {
            out.skipped.push(mn);
            continue;
        };
        if hidden(c) && style.token != blending.token {
            continue;
        }
        let mut spec = PrimSpec::def(PrimType::EFFECT);
        cx.member(&mn, c, &[LAYER_STYLES], &mut spec, report);
        let values = spec.attrs.into_iter().filter_map(|(attr, mut a)| {
            let field = crate::ae_styles::field_of(&attr)?;
            crate::ae_styles::retype(field, &mut a);
            Some((bae_model::effect::param_attr(field.id), a))
        });
        out.styles.push(FfxStyle {
            token: style.token.to_owned(),
            enabled: super::group_enabled(c),
            values: values.collect(),
        });
    }
}

#[cfg(test)]
mod tests {
    use bae_model::Value;

    use super::super::pard::build::*;
    use super::*;

    /// An `.ffx` with the given targets (matchName paths, `name#2` for the
    /// item of index 2, and names) and parts.
    fn preset(targets: &[(&[&str], &str)], parts: &[Vec<u8>]) -> Vec<u8> {
        let tdsp = |path: &[&str]| {
            list(
                b"tdsp",
                &path
                    .iter()
                    .map(|m| {
                        let (m, index) = m.split_once('#').unwrap_or((m, "-1"));
                        let index = index.parse::<i32>().unwrap().to_be_bytes();
                        list(b"tdsi", &[leaf(b"tdix", &index), cstr(b"tdmn", m)])
                    })
                    .collect::<Vec<_>>(),
            )
        };
        let mut beso = vec![0u8; 20];
        beso[12..16].copy_from_slice(&1u32.to_be_bytes());
        beso[16..20].copy_from_slice(&fixed(25.0));
        let mut body = vec![leaf(b"beso", &beso)];
        for (path, name) in targets {
            body.push(tdsp(path));
            body.push(utf8_in(b"tdsn", name));
        }
        body.push(tdsp(&["ADBE End of path sentinel"]));
        body.extend(parts.iter().cloned());
        let besc = list(b"besc", &body);
        let mut out = b"RIFX".to_vec();
        out.extend_from_slice(&((besc.len() + 4) as u32).to_be_bytes());
        out.extend_from_slice(b"FaFX");
        out.extend_from_slice(&besc);
        out
    }

    /// A one-dimensional property (`tdbs`) with a value and, optionally,
    /// an expression.
    fn tdbs(value: f64, expression: Option<&str>) -> Vec<u8> {
        tdbs_of(&[value], expression)
    }

    fn tdbs_of(value: &[f64], expression: Option<&str>) -> Vec<u8> {
        let mut tdb4 = vec![0u8; 124];
        tdb4[2..4].copy_from_slice(&(value.len() as u16).to_be_bytes());
        let value: Vec<u8> = value.iter().flat_map(|v| v.to_be_bytes()).collect();
        let mut children = vec![leaf(b"tdb4", &tdb4), leaf(b"cdat", &value)];
        if let Some(e) = expression {
            children.push(leaf(b"Utf8", e.as_bytes()));
        }
        list(b"tdbs", &children)
    }

    /// Presets of older versions have names without the `Utf8` around them.
    #[test]
    fn a_mask_of_an_older_preset_keeps_its_name() {
        let name = leaf(b"tdsn", b"Lyrical Path \0");
        let mask = [leaf(b"mkif", &[0; 48]), list(b"tdgp", &[name])].concat();
        let path: &[&str] = &["ADBE Mask Parade", "ADBE Mask Atom#0"];
        let read = read_ffx(&preset(&[(path, "Lyrical Path ")], &[mask])).unwrap();
        let name = &read.contents[0].tree.spec.attrs["name"].value;
        assert_eq!(*name, Some(Value::String("Lyrical Path ".into())));
    }

    /// What the preset is for is read from its first bytes.
    #[test]
    fn a_preset_for_one_effect_says_so_at_its_start() {
        let blur: &[&str] = &["ADBE Effect Parade", "ADBE Gaussian Blur 2#0"];
        let (opacity, value) = (&["ADBE Transform Group", "ADBE Opacity"][..], || {
            tdbs(0.5, None)
        });
        let head = |targets: &[(&[&str], &str)]| {
            let parts: Vec<_> = targets.iter().map(|_| value()).collect();
            let bytes = preset(targets, &parts);
            ffx_effect(&bytes[..bytes.len() - 40])
        };
        let only = head(&[(blur, "\u{9ad8}\u{65af}\u{6a21}\u{7cca}")]);
        assert_eq!(only.as_deref(), Some("ADBE Gaussian Blur 2"));
        assert_eq!(head(&[(blur, "Blur"), (opacity, "Opacity")]), None);
        assert_eq!(head(&[(blur, "Blur"), (blur, "Blur 2")]), None);
        assert_eq!(head(&[]), None);
        assert_eq!(
            ffx_effect(b"RIFX\0\0\0\x20FaFXLIST\xff\xff\xff\xffbesc"),
            None
        );
        assert_eq!(
            ffx_effect(b"RIFX\0\0\0\x20FaFXLIST\xff\xff\xff\xfftdsp"),
            None
        );
        assert_eq!(ffx_effect(b"{}"), None);
    }

    #[test]
    fn a_preset_brings_its_pseudo_effect_and_layer_properties() {
        let mn = "Pseudo/abc";
        let values = [
            cstr(b"tdmn", &format!("{mn}-0001")),
            tdbs(3.0, None),
            cstr(b"tdmn", &format!("{mn}-0002")),
            tdbs(40.0, Some("time * 10")),
            cstr(b"tdmn", "ADBE Group End"),
        ];
        let bytes = preset(
            &[
                (&["ADBE Effect Parade", mn], "Look"),
                (&["ADBE Transform Group", "ADBE Rotate Z"], "Rotation"),
                (&["ADBE Mystery Group"], "Mystery"),
            ],
            &[
                sspc(mn, "My Controls", &values),
                tdbs(45.0, None),
                list(b"Odd!", &[]),
            ],
        );
        assert!(is_ffx(&bytes));
        let ffx = read_ffx(&bytes).unwrap();
        let [fx] = ffx.effects.as_slice() else {
            panic!("{ffx:?}")
        };
        assert_eq!(fx.match_name, mn);
        assert_eq!(fx.name, "Look");
        let def = fx.definition.as_ref().unwrap();
        assert_eq!(def.name, "My Controls");
        assert_eq!(def.params.len(), 4);
        // Values as AE keeps them: the popup a number.
        assert_eq!(fx.params["param:0001"].value, Some(Value::Float(3.0)));
        assert_eq!(fx.params["param:0002"].value, Some(Value::Float(40.0)));
        assert_eq!(
            fx.params["param:0002"]
                .expression
                .as_ref()
                .map(|e| e.source.as_str()),
            Some("time * 10")
        );
        let [rotation] = ffx.properties.as_slice() else {
            panic!("{ffx:?}")
        };
        assert_eq!(rotation.attr, "transform:rotation");
        assert_eq!(rotation.spec.value, Some(Value::Float(45.0)));
        assert_eq!(ffx.skipped, ["Mystery"]);
    }

    /// Single properties of text animators go in new ones (AE 26.2.1), one
    /// for each index; Position, Scale and Anchor Point under the names they
    /// had before per-character 3D are the 3D ones.
    #[test]
    fn single_properties_of_a_text_animator_make_one() {
        let selector = |n| {
            [
                "ADBE Text Properties",
                "ADBE Text Animators",
                n,
                "ADBE Text Selectors",
                "ADBE Text Selector#0",
                "ADBE Text Percent End",
            ]
        };
        let of = |n, mn| {
            [
                "ADBE Text Properties",
                "ADBE Text Animators",
                n,
                "ADBE Text Animator Properties",
                mn,
            ]
        };
        let (first, second) = ("ADBE Text Animator#0", "ADBE Text Animator#1");
        let bytes = preset(
            &[
                (
                    &[
                        "ADBE Text Properties",
                        "ADBE Text More Options",
                        "ADBE Text Anchor Point Align",
                    ],
                    "Grouping Alignment",
                ),
                (&selector(first), "End"),
                (&of(first, "ADBE Text Scale"), "Scale"),
                (&of(first, "ADBE Text Opacity"), "Opacity"),
                (&of(second, "ADBE Text Position"), "Position"),
            ],
            &[
                tdbs_of(&[0.0, -25.0], None),
                tdbs(50.0, None),
                tdbs_of(&[100.0, -100.0], None),
                tdbs(0.0, None),
                tdbs_of(&[5.0, 6.0], None),
            ],
        );
        let ffx = read_ffx(&bytes).unwrap();
        assert!(ffx.unused.is_empty() && ffx.skipped.is_empty(), "{ffx:?}");
        let [align] = ffx.properties.as_slice() else {
            panic!("{ffx:?}")
        };
        assert_eq!(align.attr, "text:grouping_alignment");
        assert_eq!(align.spec.value, Some(Value::Vec2([0.0, -25.0])));
        let [a, b] = ffx.contents.as_slice() else {
            panic!("{ffx:?}")
        };
        let value = |t: &PrimTree, attr: &str| t.spec.attrs[attr].value.clone();
        assert_eq!(
            value(&a.tree, "animator:scale"),
            Some(Value::Vec3([100.0, -100.0, 100.0]))
        );
        assert_eq!(value(&a.tree, "animator:opacity"), Some(Value::Float(0.0)));
        assert_eq!(value(&a.tree.children[0], "end"), Some(Value::Float(50.0)));
        assert_eq!(
            value(&b.tree, "animator:position"),
            Some(Value::Vec3([5.0, 6.0, 0.0]))
        );
        assert!(b.tree.children.is_empty());
        assert_ne!(a.tree.name, b.tree.name);
    }

    /// Presets of AE before CS6 keep an expression as `expr`.
    #[test]
    fn older_expressions_are_read() {
        let mut tdb4 = vec![0u8; 124];
        tdb4[2..4].copy_from_slice(&1u16.to_be_bytes());
        let opacity = list(
            b"tdbs",
            &[
                leaf(b"tdb4", &tdb4),
                leaf(b"cdat", &0.5f64.to_be_bytes()),
                leaf(b"expr", b"// \xa9\rtime * 10\0"),
            ],
        );
        let path: &[&str] = &["ADBE Transform Group", "ADBE Opacity"];
        let ffx = read_ffx(&preset(&[(path, "Opacity")], &[opacity])).unwrap();
        let [p] = ffx.properties.as_slice() else {
            panic!("{ffx:?}")
        };
        let source = p.spec.expression.as_ref().map(|e| e.source.as_str());
        assert_eq!(source, Some("// \u{a9}\rtime * 10"));
        assert_eq!(p.spec.value, Some(Value::Float(50.0)));
    }

    /// A tab that marks a name goes from an expression, any other stays
    /// (each line as AE 26.2.1 reads it from a preset; AE also writes the
    /// names in its own language).
    #[test]
    fn only_the_tabs_that_mark_names_go() {
        let read = |source: &str| {
            let path: &[&str] = &["ADBE Transform Group", "ADBE Opacity"];
            let bytes = preset(&[(path, "Opacity")], &[tdbs(0.5, Some(source))]);
            let ffx = read_ffx(&bytes).unwrap();
            let expression = ffx.properties[0].spec.expression.clone();
            expression.unwrap().source
        };
        assert_eq!(
            read("effect(\"\tFade\")(\"\tAmount\") + // effect(\"\tFade\")"),
            "effect(\"Fade\")(\"Amount\") + // effect(\"Fade\")"
        );
        assert_eq!(
            read("\"x\tfoo\".split(\"\tfoo\")"),
            "\"x\tfoo\".split(\"foo\")"
        );
        for kept in [
            "a = \"\tA B\"; b = '\tsingle'; [\"\tabc\"]",
            "a = \"abc\"\t+ 'd'\t+ \"e\"",
            "effect('\tFade')( \"\tAmount\" )",
            "f(\"ab\", \"\tdef\")",
            "// it's\t\"quoted\"\tcomment",
            // AE drops this expression ("expected localizable name").
            "\"x\ty\".split(\"\t\")",
        ] {
            assert_eq!(read(kept), kept);
        }
    }

    /// A preset's Source Text replaces the layer's, unless it has an
    /// expression: then the layer keeps its own text and style (AE 26.2.1).
    #[test]
    fn source_text_with_an_expression_leaves_the_layers_text() {
        // The text AE wrote in t20.aep ("Hello").
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/aep/t20.aep.gz");
        let mut aep = Vec::new();
        let file = std::fs::File::open(path).unwrap();
        std::io::Read::read_to_end(&mut flate2::read::GzDecoder::new(file), &mut aep).unwrap();
        let at = aep.windows(4).position(|w| w == b"btds").unwrap();
        let size = u32::from_be_bytes(aep[at - 4..at].try_into().unwrap()) as usize;
        let text = &aep[at + 4..at + size];
        let read = |expression: Option<&str>| {
            let mut body = text.to_vec();
            if let Some(e) = expression {
                // Its first child holds the property (`tdbs`).
                let len = u32::from_be_bytes(body[4..8].try_into().unwrap()) as usize;
                assert_eq!(&body[8..12], b"tdbs");
                let mut tdbs = vec![body[12..8 + len].to_vec()];
                tdbs.push(leaf(b"Utf8", e.as_bytes()));
                let rest = body.split_off(8 + len);
                body = list(b"tdbs", &tdbs);
                body.extend(rest);
            }
            let target: &[&str] = &["ADBE Text Properties", "ADBE Text Document"];
            let bytes = preset(&[(target, "Source Text")], &[list(b"btds", &[body])]);
            let ffx = read_ffx(&bytes).unwrap();
            let [p] = ffx.properties.as_slice() else {
                panic!("{ffx:?}")
            };
            p.spec.clone()
        };
        let plain = read(None);
        let Some(Value::TextDocument(d)) = &plain.value else {
            panic!("{plain:?}")
        };
        assert_eq!(d.text, "Hello");
        let driven = read(Some("time"));
        assert_eq!(driven.value, None);
        assert_eq!(driven.expression.unwrap().source, "time");
    }

    #[test]
    fn not_a_preset_is_an_error() {
        assert!(read_ffx(b"").is_err());
        assert!(read_ffx(b"RIFX\0\0\0\x04Egg!").is_err());
        // A header with no body.
        assert!(read_ffx(b"RIFX\0\0\0\x04FaFX").is_err());
        let truncated = b"RIFX\0\0\0\x20FaFXLIST\xff\xff\xff\xffbesc";
        assert!(read_ffx(truncated).is_err());
        // An empty preset adds nothing.
        let empty = preset(&[], &[]);
        let ffx = read_ffx(&empty).unwrap();
        assert!(ffx.effects.is_empty() && ffx.properties.is_empty() && ffx.skipped.is_empty());
    }

    /// A setting BAE does not use is told only when it is not what a new
    /// layer has: AE's text presets store them either way.
    #[test]
    fn unused_settings_at_their_default_are_not_told() {
        let mut out = Ffx::default();
        let option = |mn| ["ADBE Text Properties", "ADBE Text More Options", mn];
        let put = |out: &mut Ffx, mn, v| property(out, &option(mn), AttrSpec::with_value(v));
        put(&mut out, "ADBE Text Anchor Point Option", Value::Float(2.0));
        put(
            &mut out,
            "ADBE Text Anchor Point Align",
            Value::Vec2([0.0, -30.0]),
        );
        put(
            &mut out,
            "ADBE Text Variable Font Spacing",
            Value::Float(1.0),
        );
        assert!(out.unused.is_empty(), "{:?}", out.unused);
        put(
            &mut out,
            "ADBE Text Variable Font Spacing",
            Value::Float(3.0),
        );
        assert_eq!(out.unused, ["ADBE Text Variable Font Spacing"]);
        let attrs: Vec<&str> = out.properties.iter().map(|p| p.attr.as_str()).collect();
        assert_eq!(
            attrs[..2],
            ["text:anchor_grouping", "text:grouping_alignment"]
        );
        assert_eq!(attrs.len(), 4, "all of them are kept");
    }
}
