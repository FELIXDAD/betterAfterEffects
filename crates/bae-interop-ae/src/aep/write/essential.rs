//! Essential Graphics as AE 26.2.1 keeps them (tests/aep/t13, t46): a comp's
//! list of controllers (`CIF3`), each naming a property by its layer's id and
//! its place under it, and on every pre-comp layer showing the comp a stream
//! for each (`ADBE Layer Overrides`), laid out as the property's own, which
//! says whether the layer gives it a value. Groups name their members in the
//! list and hold them on the layers; comments have a place in both.

use super::effects;
use super::property::{components, is_spatial};
use super::*;
use bae_model::ColdSort as _;
use bae_model::effect::{EffectParamDef, ParamKind};
use bae_model::essential::OVERRIDE_PREFIX;
use bae_model::layer_styles::{Control, Field};

/// AE's "no place in a list".
const NO_INDEX: u32 = u32::MAX;
/// The title of BAE's comments: in AE a comment has one besides its text, and
/// one that has another keeps it.
const COMMENT: &str = "Comment";
/// The property holding a media layer's replacement.
const MEDIA: &str = "ADBE Layer Source Alternate";

/// A property's place under its layer: matchNames, with the place in their
/// group of those that are one of many.
type Place = Vec<(Option<u32>, String)>;

/// A published property found in its comp: the publishing one, or one in it.
struct Published<'a> {
    comp: &'a PrimTree,
    /// Its layer.
    layer: &'a PrimTree,
    /// The prim it is on (the layer, an effect, a shape …).
    on: &'a PrimTree,
    place: Place,
    /// Its attribute in the file's words.
    attr: &'a str,
}

/// One controller of a comp's list.
pub(super) struct Controller<'a> {
    name: &'a str,
    /// The attribute a pre-comp layer overrides it with.
    override_attr: String,
    id: String,
    published: Published<'a>,
}

/// A pre-comp layer whose values are laid out, for the comp it shows.
struct Overriding<'a> {
    values: &'a PrimTree,
    timing: Timing,
    layer: u32,
    /// The comp's path.
    path: &'a str,
}

/// The entries of a comp's list, those in groups in their place.
fn entries(comp: &PrimTree) -> Vec<&PrimTree> {
    fn walk<'a>(list: &'a [PrimTree], out: &mut Vec<&'a PrimTree>) {
        for t in list {
            match t.spec.prim_type.as_ref().map(|p| p.as_str()) {
                Some("EssentialProperty") => out.push(t),
                Some("EssentialGroup") => walk(&t.children, out),
                _ => {}
            }
        }
    }
    let mut out = Vec::new();
    walk(children(&comp.children, "essential"), &mut out);
    out
}

/// Whether some entry of `comp`, one of `comps`, is not a property AE has.
pub(super) fn unknown_entry(comp: &PrimTree, comps: &[PrimTree], defs: &Definitions<'_>) -> bool {
    known_entries(comp, comps, defs).len() < entries(comp).len()
}

/// The names of the entries of `comp`, one of `comps`, that are properties AE
/// has.
pub(super) fn known_entries<'a>(
    comp: &'a PrimTree,
    comps: &'a [PrimTree],
    defs: &Definitions<'_>,
) -> Vec<String> {
    let of = |name: &str| comps.iter().find(|c| c.name == name);
    let known = |t: &&'a PrimTree| find(t, &of, defs).is_some();
    let entries = entries(comp).into_iter().filter(known);
    entries.map(|t| t.name.clone()).collect()
}

/// The property `entry` publishes; `comp_of`: the comp of a name.
fn find<'a>(
    entry: &'a PrimTree,
    comp_of: &dyn Fn(&str) -> Option<&'a PrimTree>,
    defs: &Definitions<'_>,
) -> Option<Published<'a>> {
    let attr = string(entry, "target_attr")?;
    let target = reference(entry, "target")?;
    let (comp, names) = target.strip_prefix("/comps/")?.split_once("/layers/")?;
    let comp = comp_of(comp)?;
    let mut names = names.split('/');
    let named = |list: &'a [PrimTree], name: &str| {
        let i = list.iter().position(|t| t.name == name)?;
        Some((Some(i as u32), &list[i]))
    };
    let (_, layer) = named(children(&comp.children, "layers"), names.next()?)?;
    let mut on = layer;
    let mut place: Place = Vec::new();
    while let Some(list) = names.next() {
        // The layer's styles: one prim, not one of a list.
        if list == bae_model::layer_styles::PRIM && std::ptr::eq(on, layer) {
            let on = layer_styles::of(layer)?;
            let (_, path) = layer_styles::place(attr)?;
            place.extend(path.into_iter().map(|m| (None, m)));
            return names.next().is_none().then_some(Published {
                comp,
                layer,
                on,
                place,
                attr,
            });
        }
        let (i, item) = named(children(&on.children, list), names.next()?)?;
        let own = || string(item, "match_name").map(str::to_owned);
        let (groups, mn): (&[&str], _) = match list {
            "effects" => (&["ADBE Effect Parade"], own()?),
            "masks" => (&["ADBE Mask Parade"], "ADBE Mask Atom".to_owned()),
            "contents" if std::ptr::eq(on, layer) => (&["ADBE Root Vectors Group"], own()?),
            "contents" => (&["ADBE Vectors Group"], own()?),
            "animators" => (
                &["ADBE Text Properties", "ADBE Text Animators"],
                "ADBE Text Animator".to_owned(),
            ),
            "selectors" => (&["ADBE Text Selectors"], own()?),
            _ => return None,
        };
        place.extend(groups.iter().map(|g| (None, (*g).to_owned())));
        place.push((i, mn));
        on = item;
    }
    if attr == "source" {
        let media = ["ADBE Source Options Group", MEDIA];
        place.extend(media.map(|m| (None, m.to_owned())));
    } else if let Some(id) = bae_model::effect::param_id(attr) {
        // By its place among the effect's parameters (its layer is 0).
        let mn = string(on, "match_name")?;
        let def = defs.of(on).def;
        let params = effects::plan(on, mn, def.as_deref()).ok()?;
        let i = params.iter().position(|p| p.id == id)?;
        place.push((Some(i as u32 + 1), effects::param_name(mn, id)));
    } else {
        let path = names::decode(attr)?;
        place.extend(path.into_iter().map(|s| (None, s.match_name)));
    }
    Some(Published {
        comp,
        layer,
        on,
        place,
        attr,
    })
}

/// An id for the controller at `path`, always the same one for a `salt`: AE's
/// are random UUIDs, and only tie a comp's list to the layers showing it.
fn uuid(salt: u64, path: &str) -> String {
    let hash = |seed: u64| {
        path.bytes().fold(seed ^ salt, |h, b| {
            (h ^ u64::from(b)).wrapping_mul(0x0000_0100_0000_01b3)
        })
    };
    let (a, b) = (hash(0xcbf2_9ce4_8422_2325), hash(0x9e37_79b9_7f4a_7c15));
    format!(
        "{:08x}-{:04x}-4{:03x}-{:04x}-{:012x}",
        a >> 32,
        (a >> 16) & 0xffff,
        a & 0xfff,
        0x8000 | (b >> 48) & 0x3fff,
        b & 0xffff_ffff_ffff
    )
}

/// What a controller's stream and its value in the list are laid out as.
enum Kind {
    Text,
    Media,
    /// An effect parameter: AE's kind and its definition.
    Param(u8, Option<Box<EffectParamDef>>),
    /// A property of a layer style.
    Style(&'static Field),
    /// Any other property.
    Plain,
}

impl<'a> Index<'a> {
    /// The id of an entry of the list of the comp at `path`.
    fn entry_id(&self, path: &str, entry: &PrimTree) -> String {
        uuid(self.salt, &format!("{path}/{}", entry.name))
    }

    /// The controllers of the comp at `path`, in list order.
    pub(super) fn controllers(&self, path: &str) -> Result<Vec<Controller<'a>>> {
        let Some(comp) = self.trees.get(path).copied() else {
            return Ok(Vec::new());
        };
        let of = |name: &str| self.trees.get(&format!("/comps/{name}")).copied();
        let list = entries(comp).into_iter().map(|entry| {
            let published = find(entry, &of, self.defs).ok_or_else(|| {
                format_error(format!(
                    "{}: AE has no property for the Essential Graphics entry {}",
                    super::name(comp),
                    super::name(entry)
                ))
            })?;
            Ok(Controller {
                name: super::name(entry),
                override_attr: format!("{OVERRIDE_PREFIX}{}", entry.name),
                id: self.entry_id(path, entry),
                published,
            })
        });
        list.collect()
    }

    /// The size points of the layer `layer` are a fraction of: its source's
    /// (its anchor point), and that or its comp's (its effects').
    fn sizes(&self, layer: &PrimTree, comp: &PrimTree) -> Result<[[f64; 3]; 2]> {
        let pair = |(w, h): (u16, u16)| [f64::from(w), f64::from(h), f64::from(h)];
        let source = reference(layer, "source").and_then(|p| self.trees.get(p));
        let source = source.map(|s| pair(size(s)));
        let kind = string(layer, "kind").unwrap_or("solid");
        let collapsed = flag(layer, "collapse_transformation", false);
        let own = source.filter(|_| !bae_model::effect::effects_in_comp_space(kind, collapsed));
        Ok([
            source.unwrap_or([1.; 3]),
            match own {
                Some(s) => s,
                None => pair(size(comp)),
            },
        ])
    }

    /// The comp's list (`CIF3`), when it publishes anything or has a name.
    pub(super) fn essential_list(&self, path: &str, comp: &PrimTree) -> Result<Option<Chunks>> {
        let list = self.controllers(path)?;
        let title = string(comp, "essential_name");
        let entries = children(&comp.children, "essential");
        if entries.is_empty() && title.is_none() {
            return Ok(None);
        }
        let mut out = Chunks::default();
        out.titles(title.unwrap_or_else(|| super::name(comp)));
        out.leaf(b"CPTm", &[0, 0, 0, 0, 0, 0, 0, 1]);
        out.leaf(b"CROI", &[0; 8]);
        // Flat: a group names its members, which follow it.
        let mut lines = Vec::new();
        let mut properties = list.iter();
        self.lines(path, entries, &mut properties, &mut lines)?;
        out.number(b"CcCt", lines.len() as u32);
        for line in lines {
            out.list(b"CCtl", line);
        }
        Ok(Some(out))
    }

    /// The entries of `group` (of the list of the comp at `path`), one line
    /// each; `properties`: the controllers not laid out yet, in list order.
    fn lines(
        &self,
        path: &str,
        group: &[PrimTree],
        properties: &mut std::slice::Iter<'_, Controller<'_>>,
        out: &mut Vec<Chunks>,
    ) -> Result<()> {
        for t in group {
            let mut line = Chunks::default();
            let mut formatting = |title: &str, kind: u32| {
                line.titles(title);
                line.text(&self.entry_id(path, t));
                line.number(b"CTyp", kind);
            };
            match t.spec.prim_type.as_ref().map(|p| p.as_str()) {
                Some("EssentialProperty") => {
                    let Some(c) = properties.next() else {
                        continue;
                    };
                    out.push(self.controller(c)?);
                }
                Some("EssentialGroup") => {
                    formatting(super::name(t), 10);
                    let mut members = Chunks::default();
                    members.leaf(b"StVS", &(t.children.len() as u32).to_le_bytes());
                    for m in &t.children {
                        members.text(&self.entry_id(path, m));
                    }
                    line.list(b"StVc", members);
                    // Open.
                    line.leaf(b"CSGe", &[1]);
                    line.number(b"CprC", 0);
                    out.push(line);
                    self.lines(path, &t.children, properties, out)?;
                }
                Some("EssentialComment") => {
                    formatting(COMMENT, 8);
                    // Its text, and the text it goes back to.
                    line.text(super::name(t));
                    line.text(super::name(t));
                    line.number(b"CprC", 0);
                    out.push(line);
                }
                _ => {}
            }
        }
        Ok(())
    }

    fn controller(&self, c: &Controller<'_>) -> Result<Chunks> {
        let mut out = Chunks::default();
        out.titles(c.name);
        out.text(&c.id);
        self.controller_value(c, &mut out)?;
        out.number(b"CprC", 1);
        let place: serde_json::Map<_, _> = c
            .published
            .place
            .iter()
            .enumerate()
            .map(|(i, (index, mn))| {
                let step = serde_json::json!({"index": index.unwrap_or(NO_INDEX), "matchName": mn});
                (i.to_string(), step)
            })
            .collect();
        let mut property = Chunks::default();
        let path = format!("/comps/{}", c.published.comp.name);
        let id = |path: &str| {
            let id = self.ids.get(path).copied();
            id.ok_or_else(|| format_error(format!("unresolved {path}")))
        };
        property.number(b"CCId", id(&path)?);
        let layer = format!("{path}/layers/{}", c.published.layer.name);
        property.number(b"CLId", id(&layer)?);
        property.text(&serde_json::Value::Object(place).to_string());
        out.list(b"CPrp", property);
        Ok(out)
    }

    /// A controller's kind and its property's value in the comp (as it is,
    /// and as the value the list goes back to).
    fn controller_value(&self, c: &Controller<'_>, out: &mut Chunks) -> Result<()> {
        let p = &c.published;
        let (kind, own) = self.kind(p)?;
        let mn = p.place.last().map_or("", |(_, m)| m.as_str());
        let twice = |out: &mut Chunks, ty: u32, value: &[u8]| {
            out.number(b"CTyp", ty);
            out.leaf(b"CVal", value);
            out.leaf(b"CDef", value);
        };
        let doubles = |v: &[f64]| -> Vec<u8> { v.iter().flat_map(|x| x.to_be_bytes()).collect() };
        let range = |out: &mut Chunks, [min, max]: [f64; 2]| {
            out.leaf(b"Smin", &min.to_be_bytes());
            out.leaf(b"Smax", &max.to_be_bytes());
        };
        let number = own.as_ref().and_then(Value::as_f64).unwrap_or(0.);
        match (&kind, &own) {
            (Kind::Text, Some(Value::TextDocument(d))) => {
                out.number(b"CTyp", 6);
                out.text(&d.text);
                out.text(&d.text);
                // Whether the font, its size and its styles can be edited
                // where the template is used (AE's default: not).
                for tag in [b"CFEd", b"CSEd", b"CFEd"] {
                    out.leaf(tag, &[0]);
                }
                let font = serde_json::json!({
                    "capPropFontEdit": false, "capPropFontFauxStyleEdit": false,
                    "capPropFontSizeEdit": false, "fontEditValue": d.style.font,
                    "fontFSAllCapsValue": false, "fontFSBoldValue": false,
                    "fontFSItalicValue": false, "fontFSSmallCapsValue": false,
                    "fontSizeEditValue": d.style.font_size,
                });
                out.text(&font.to_string());
                out.text(r#"{"compId":-1,"isEnabled":false,"layerId":-1}"#);
                out.leaf(b"CTov", &[7, 0, 0, 0]);
            }
            (Kind::Media, _) => {
                let [[w, h, _], _] = self.sizes(p.layer, p.comp)?;
                out.number(b"CTyp", 14);
                for _ in 0..2 {
                    out.text("00000000-0000-0000-0000-000000000000");
                }
                out.number(b"CSMw", w as u32);
                out.number(b"CSMh", h as u32);
                const BASE: u32 = 24_576;
                let seconds = time(p.comp, "duration", 0.);
                out.number(b"CSMs", 0);
                out.number(b"CSMe", (seconds * f64::from(BASE)).round() as u32);
                out.number(b"CSMt", BASE);
                out.leaf(b"CSMp", &[0, 0, 0, 0, 0, 0, 0, 1]);
                out.leaf(b"CCEx", &[1]);
                out.text(&format!(
                    "{}.png",
                    uuid(self.salt, &format!("{} preview", c.id))
                ));
                // Filling the frame, what is past it cut off.
                out.number(b"CSMd", 2);
            }
            (Kind::Param(effects::CHECKBOX, _), _) => {
                twice(out, 1, &[u8::from(number != 0.)]);
            }
            (Kind::Param(effects::POPUP, def), _) => {
                twice(out, 13, &(number.max(1.) as u32).to_be_bytes());
                if let Some(ParamKind::Popup { options }) = def.as_ref().map(|d| &d.kind) {
                    let mut menu = Chunks::default();
                    menu.leaf(b"StVS", &(options.len() as u32).to_le_bytes());
                    for option in options {
                        menu.text(option);
                    }
                    out.list(b"StVc", menu);
                }
            }
            (Kind::Style(f), _) if matches!(f.kind, Control::Switch(_)) => {
                let on = own.as_ref().and_then(Value::as_bool);
                twice(out, 1, &[u8::from(on.unwrap_or(number != 0.))]);
            }
            (Kind::Style(f), _) if matches!(f.kind, Control::Menu(..)) => {
                twice(out, 13, &(number.max(1.) as u32).to_be_bytes());
                if let Control::Menu(_, options) = f.kind {
                    let mut menu = Chunks::default();
                    menu.leaf(b"StVS", &(options.len() as u32).to_le_bytes());
                    for option in options {
                        menu.text(option);
                    }
                    out.list(b"StVc", menu);
                }
            }
            (Kind::Style(f), _) if matches!(f.kind, Control::Number(..)) => {
                twice(out, 2, &number.to_be_bytes());
                let (min, max) = layer_styles::kind(f).1.unwrap_or((0., 100.));
                range(out, [min, max]);
            }
            (
                Kind::Style(Field {
                    kind: Control::Angle(_),
                    ..
                }),
                _,
            )
            | (Kind::Param(effects::ANGLE, _), _) => {
                twice(out, 3, &number.to_be_bytes());
            }
            (Kind::Param(_, def), Some(Value::Float(_) | Value::Int(_))) => {
                twice(out, 2, &number.to_be_bytes());
                let slider = effects::slider(def.as_deref()).map(|(r, ..)| [r[2], r[3]]);
                range(out, slider.unwrap_or([0., 100.]));
            }
            (_, Some(Value::Color(color))) => {
                let bytes: Vec<u8> = color
                    .iter()
                    .flat_map(|v| (*v as f32).to_be_bytes())
                    .collect();
                twice(out, 4, &bytes);
            }
            (_, Some(v @ (Value::Vec2(_) | Value::Vec3(_)))) => {
                let v = components(v)?;
                if matches!(kind, Kind::Param(..) | Kind::Style(_)) || is_spatial(mn) {
                    twice(out, 5, &doubles(&v[..2]));
                } else {
                    let at = |i: usize| v.get(i).copied().unwrap_or(0.);
                    twice(out, 9, &doubles(&[at(0), at(1), at(2), 0.]));
                    out.leaf(b"CSLk", &[1]);
                    out.number(b"CDim", 2);
                }
            }
            _ if mn.contains("Rotat") => twice(out, 3, &number.to_be_bytes()),
            _ => {
                twice(out, 2, &number.to_be_bytes());
                range(out, [0., 100.]);
            }
        }
        Ok(())
    }

    /// How a property is laid out, and its value in the comp (its first key,
    /// or its default when the comp leaves it out).
    fn kind(&self, p: &Published<'_>) -> Result<(Kind, Option<Value>)> {
        let held = p.on.spec.attrs.get(p.attr);
        let now = held.and_then(|a| {
            let first = || a.keyframes.values().next().map(|k| &k.value);
            a.value.as_ref().or_else(first).cloned()
        });
        if p.attr == "source" {
            return Ok((Kind::Media, None));
        }
        if matches!(now, Some(Value::TextDocument(_))) {
            return Ok((Kind::Text, now));
        }
        if p.on.name == bae_model::layer_styles::PRIM
            && let Some((f, _)) = layer_styles::place(p.attr)
        {
            return Ok((Kind::Style(f), now.or_else(|| Some(f.initial()))));
        }
        let Some(id) = bae_model::effect::param_id(p.attr) else {
            let default = || {
                let ty = p.on.spec.prim_type.as_ref()?;
                let map = crate::mapping::property(ty.as_str(), &names::decode(p.attr)?)?;
                let def = bae_model::schema::attr_def(ty, map.attr)?;
                map.conv.export(&def.default.to_value()?)
            };
            return Ok((Kind::Plain, now.or_else(default)));
        };
        let mn = string(p.on, "match_name").unwrap_or_default();
        let def = self.defs.of(p.on).def;
        let (kind, def) = effects::plan(p.on, mn, def.as_deref())
            .ok()
            .and_then(|all| all.into_iter().find(|p| p.id == id))
            .map(|p| (p.kind, p.def.cloned()))
            .ok_or_else(|| format_error(format!("effect {mn} has no parameter {id}")))?;
        let [_, size] = self.sizes(p.layer, p.comp)?;
        let own = now.or_else(|| effects::default_value(def.as_ref(), kind, size));
        Ok((Kind::Param(kind, def.map(Box::new)), own))
    }

    /// What pre-comp layer `t` gives the properties of the comp it shows.
    pub(super) fn overrides(
        &self,
        t: &PrimTree,
        timing: Timing,
        layer: u32,
        root: &mut Chunks,
    ) -> Result<()> {
        let Some(comp) = reference(t, "source").filter(|p| p.starts_with("/comps/")) else {
            return Ok(());
        };
        let Some(shown) = self.trees.get(comp).copied() else {
            return Ok(());
        };
        let entries = children(&shown.children, "essential");
        if entries.is_empty() {
            return Ok(());
        }
        let list = self.controllers(comp)?;
        let on = Overriding {
            values: t,
            timing,
            layer,
            path: comp,
        };
        let mut ids = Vec::new();
        let mut group = Chunks::group("-_0_/-");
        self.streams(&on, entries, &mut list.iter(), &mut ids, &mut group)?;
        let mut listed = Chunks::default();
        listed.leaf(b"CprC", &(ids.len() as u32).to_le_bytes());
        for id in ids {
            let mut one = Chunks::default();
            one.text(&id);
            listed.list(b"CPrp", one);
        }
        root.match_name("ADBE Layer Overrides");
        root.list(b"OvG2", listed);
        root.list(b"tdgp", group.end());
        Ok(())
    }

    /// A layer's streams for the entries of `group`, with their ids in list
    /// order; `properties`: the controllers not laid out yet.
    fn streams(
        &self,
        on: &Overriding<'_>,
        group: &[PrimTree],
        properties: &mut std::slice::Iter<'_, Controller<'_>>,
        ids: &mut Vec<String>,
        out: &mut Chunks,
    ) -> Result<()> {
        for t in group {
            match t.spec.prim_type.as_ref().map(|p| p.as_str()) {
                Some("EssentialProperty") => {
                    let Some(c) = properties.next() else {
                        continue;
                    };
                    ids.push(c.id.clone());
                    let own = on.values.spec.attrs.get(&c.override_attr);
                    let start = out.0.len();
                    self.stream(c, own, on.timing, on.layer, out)?;
                    out.relabel(start, c.name, own.is_some());
                }
                Some("EssentialGroup") => {
                    ids.push(self.entry_id(on.path, t));
                    let mut members = Chunks::group(super::name(t));
                    self.streams(on, &t.children, properties, ids, &mut members)?;
                    out.match_name("ADBE Layer Overrides Group");
                    out.list(b"tdgp", members.end());
                }
                Some("EssentialComment") => {
                    ids.push(self.entry_id(on.path, t));
                    out.match_name("ADBE Layer Overrides Comment");
                    out.text(super::name(t));
                    out.list(b"tdgp", Chunks::group(COMMENT).end());
                }
                _ => {}
            }
        }
        Ok(())
    }

    /// Controller `c`'s stream on a layer: `own`, or what the comp has.
    fn stream(
        &self,
        c: &Controller<'_>,
        own: Option<&AttrSpec>,
        timing: Timing,
        layer: u32,
        out: &mut Chunks,
    ) -> Result<()> {
        let p = &c.published;
        let (kind, value) = self.kind(p)?;
        let default = value.map(AttrSpec::with_value);
        let mn = p.place.last().map_or("", |(_, m)| m.as_str());
        if matches!(kind, Kind::Media) {
            let item = own
                .and_then(|a| a.value.as_ref()?.as_prim_ref())
                .and_then(|r| self.ids.get(r.as_str()));
            out.match_name(MEDIA);
            out.number(b"blsv", 1);
            out.number(b"blsi", item.copied().unwrap_or(0));
            out.list(b"tdbs", Chunks::split(timing, &[], None));
            return Ok(());
        }
        // An expression alone has the comp's value before it.
        let merged = own.map(|a| {
            let mut a = a.clone();
            if a.value.is_none() && a.keyframes.is_empty() {
                a.value = default.as_ref().and_then(|d| d.value.clone());
            }
            a
        });
        let none = AttrSpec::with_value(Value::Float(0.));
        let a = merged.as_ref().or(default.as_ref()).unwrap_or(&none);
        let [source, size] = self.sizes(p.layer, p.comp)?;
        let given = a
            .value
            .as_ref()
            .or(a.keyframes.values().next().map(|k| &k.value));
        match kind {
            // The comp's own text was taken away, not the one given here.
            Kind::Plain if matches!(given, Some(Value::TextDocument(_))) => {
                out.source_text("ADBE EP Text Document", a, timing, layer)?;
            }
            Kind::Text => out.source_text("ADBE EP Text Document", a, timing, layer)?,
            // Neither has one: an empty text. AE takes a file with a number
            // for it for damaged.
            Kind::Plain if mn == "ADBE Text Document" => {
                let empty = bae_model::TextDocument::new("", "Helvetica", 36.);
                let empty = Value::TextDocument(Box::new(empty));
                let empty = AttrSpec::with_value(empty);
                out.source_text("ADBE EP Text Document", &empty, timing, layer)?;
            }
            Kind::Param(kind, def) => {
                let a = effects::as_kind(a, kind, def.as_deref());
                let range = effects::slider(def.as_deref()).map(|(r, _, _)| (r[2], r[3]));
                out.effect_value(mn, &a, timing, kind, range, size)?;
            }
            Kind::Style(f) => {
                let aspect = source[0] / source[1].max(1.);
                out.style_value(mn, a, timing, layer_styles::kind(f), aspect)?;
            }
            Kind::Media | Kind::Plain => {
                let units = match mn {
                    "ADBE Anchor Point" => source,
                    "ADBE Scale" | "ADBE Opacity" | "ADBE Mask Opacity" => [100.; 3],
                    _ => [1.; 3],
                };
                out.property(mn, a, timing, units)?;
            }
        }
        if matches!(mn, "ADBE Text Document" | "ADBE EP Text Document") {
            out.leaf(b"btov", &[7, 0, 0, 0]);
        }
        Ok(())
    }
}

impl Index<'_> {
    /// The effects whose parameters comps publish and those defined in the
    /// project itself (pseudo effects), each defined once (`EfDf`: its
    /// matchName and what an instance of it starts with). AE knows an
    /// override's parameter by them: without, a freshly started AE does not
    /// open a project where the override comes before the effect. A plug-in's
    /// effects need none, and AE does not open a project whose definition is
    /// another version's than the plug-in installed (without a word).
    pub(super) fn effect_definitions(&self) -> Result<Vec<(String, Chunks)>> {
        let mut out: Vec<(String, Chunks)> = Vec::new();
        let mut layers: Vec<&String> = self.trees.keys().collect();
        layers.retain(|p| p.contains("/layers/"));
        layers.cold_sort();
        for effect in layers
            .into_iter()
            .flat_map(|p| children(&self.trees[p].children, "effects"))
        {
            let Some(mn) = string(effect, "match_name") else {
                continue;
            };
            if crate::aep::is_pseudo(mn) && !out.iter().any(|(known, _)| known == mn) {
                out.push((mn.to_owned(), self.definition(effect)?));
            }
        }
        let mut comps: Vec<&String> = self.trees.keys().collect();
        comps.retain(|p| p.starts_with("/comps/") && !p.contains("/layers/"));
        comps.cold_sort();
        for path in comps {
            for c in self.controllers(path)? {
                let on = c.published.on;
                // (Layer styles are no effect in AE.)
                let mn = string(on, "match_name");
                let mn = mn.filter(|_| on.name != bae_model::layer_styles::PRIM);
                let Some(mn) = mn.filter(|mn| {
                    let param = bae_model::effect::param_id(c.published.attr);
                    param.is_some() && !out.iter().any(|(known, _)| known == mn)
                }) else {
                    continue;
                };
                out.push((mn.to_owned(), self.definition(on)?));
            }
        }
        Ok(out)
    }

    /// The definition of `effect`: it as it is added, nothing set.
    fn definition(&self, effect: &PrimTree) -> Result<Chunks> {
        let mut fresh = effect.clone();
        fresh.children.clear();
        let kept = ["match_name", bae_model::effect::DEFINITION_ATTR];
        fresh.spec.attrs.retain(|k, _| kept.contains(&k.as_str()));
        let timing = Timing {
            base: 24_576,
            start: 0.,
            stretch: 100.,
            preset: false,
        };
        let size = ([1.; 3], false);
        let none = |_: &str| None;
        let (mn, stream) =
            Chunks::effect(&fresh, &fresh, timing, 0, size, &none, self.defs, false)?;
        let mut definition = Chunks::default();
        definition.match_name(mn);
        definition.list(b"sspc", stream);
        Ok(definition)
    }
}

/// `file` with the `effects` it does not have yet among those its header says
/// it uses (`Pefl`) and defines (`EfdG`).
pub(super) fn define_effects(file: Vec<u8>, effects: Vec<(String, Chunks)>) -> Result<Vec<u8>> {
    if effects.is_empty() {
        return Ok(file);
    }
    let known = crate::aep::effect_definitions(&file)?;
    let (mut used, mut defined, mut count) = (Chunks::default(), Chunks::default(), 0);
    for (mn, definition) in effects {
        if !known.contains_key(&mn) {
            // The plug-ins it needs: a pseudo effect is none.
            if !crate::aep::is_pseudo(&mn) {
                used.leaf(b"pjef", mn.as_bytes());
            }
            defined.list(b"EfDf", definition);
            count += 1;
        }
    }
    if count == 0 {
        return Ok(file);
    }
    let file = add_to_header(file, b"EfdG", defined, Some(count))?;
    if used.0.is_empty() {
        return Ok(file);
    }
    add_to_header(file, b"Pefl", used, None)
}

/// `file` with `added` at the end of its header's list `tag`, or in a new one
/// (after `adfr`: AE does not see `EfdG` before it). A list that starts with
/// how many it holds (little endian) gets `count` more.
fn add_to_header(
    mut file: Vec<u8>,
    tag: &[u8; 4],
    added: Chunks,
    count: Option<u32>,
) -> Result<Vec<u8>> {
    let damaged = || format_error("truncated");
    let size = |b: &[u8], at: usize| {
        let bytes = b.get(at + 4..at + 8).and_then(|b| b.try_into().ok());
        bytes
            .map(|b| u32::from_be_bytes(b) as usize)
            .ok_or_else(damaged)
    };
    let end = (8 + size(&file, 0)?).min(file.len());
    let (mut at, mut place, mut list) = (12, None, None);
    while at + 12 <= end && list.is_none() {
        let next = (at + 8 + size(&file, at)?.next_multiple_of(2)).min(end);
        let (id, ty) = (&file[at..at + 4], &file[at + 8..at + 12]);
        match id {
            b"nnhd" | b"adfr" => place = Some(next),
            b"LIST" if ty == tag => list = Some((at, next)),
            b"LIST" if ty == b"Fold" => break,
            _ => {}
        }
        at = next;
    }
    let grown = if let Some((start, stop)) = list {
        if let Some(count) = count {
            let held = file.get(start + 20..start + 24).ok_or_else(damaged)?;
            let held = u32::from_le_bytes([held[0], held[1], held[2], held[3]]);
            put(&mut file, start + 20, (held + count).to_le_bytes());
        }
        let grown = added.0.len();
        let total = size(&file, start)? + grown;
        word(&mut file, start + 4, total as u32);
        file.splice(stop..stop, added.0);
        grown
    } else {
        let mut body = Chunks::default();
        if let Some(count) = count {
            body.leaf(b"EfDC", &count.to_le_bytes());
        }
        body.0.extend(added.0);
        let mut group = Chunks::default();
        group.list(tag, body);
        let at = place.ok_or_else(|| format_error("no project header"))?;
        let grown = group.0.len();
        file.splice(at..at, group.0);
        grown
    };
    let total = size(&file, 0)? + grown;
    word(&mut file, 4, total as u32);
    Ok(file)
}

impl Chunks {
    /// A list's or a controller's name (`CpS2`, `CapS`).
    fn titles(&mut self, name: &str) {
        let mut own = Self::default();
        own.leaf(b"CsCt", &[1, 0, 0, 0]);
        own.text(name);
        own.text("en_US");
        self.list(b"CpS2", own);
        let mut caption = Self::default();
        caption.leaf(b"CsCt", &[1, 0, 0, 0]);
        caption.leaf(b"CapL", &[0; 4]);
        caption.text(name);
        self.list(b"CapS", caption);
    }

    /// Names the stream written from `start` `name` and says whether it is
    /// `set`: its `tdbs`, wherever it is in it, starts with the flags and
    /// the name.
    fn relabel(&mut self, start: usize, name: &str, set: bool) {
        let size = |b: &[u8], at: usize| {
            u32::from_be_bytes(b[at + 4..at + 8].try_into().expect("4 bytes")) as usize
        };
        let mut lists = Vec::new();
        let mut at = start;
        while at + 12 <= self.0.len() {
            if &self.0[at..at + 4] != b"LIST" {
                at += 8 + size(&self.0, at).next_multiple_of(2);
                continue;
            }
            lists.push(at);
            let ty: [u8; 4] = self.0[at + 8..at + 12].try_into().expect("4 bytes");
            at += 12;
            if &ty == b"tdbs" {
                break;
            }
        }
        debug_assert_eq!(&self.0[at..at + 4], b"tdsb");
        debug_assert_eq!(&self.0[at + 12..at + 16], b"tdsn");
        self.0[at + 11] = u8::from(set);
        let old = 8 + size(&self.0, at + 12).next_multiple_of(2);
        let mut text = Self::default();
        text.text(name);
        let mut label = Self::default();
        label.leaf(b"tdsn", &text.0);
        let new = label.0.len();
        self.0.splice(at + 12..at + 12 + old, label.0);
        for list in lists {
            let total = size(&self.0, list) + new - old;
            word(&mut self.0, list + 4, total as u32);
        }
    }
}
