//! Any change goes into the `.aep` it was opened from: each project from AE
//! in `tests/aep` is opened, changed at random (attributes set, changed,
//! keyed, given expressions and removed; items, layers, effects, masks and
//! shapes copied, deleted, moved and renamed) and put back into its file
//! (`aep::encode_edits`). Read again it is what the same project written as a
//! new file is.
//!
//! The same seed makes the same changes. `BAE_EDIT_SEEDS=1..20`,
//! `BAE_EDIT_STEPS=300` (0: nothing is changed), `BAE_EDIT_EACH=1` (check after each),
//! `BAE_EDIT_ONLY=t7` for more, `BAE_EDIT_DIR=<folder>` for the projects in
//! it instead, `BAE_EDIT_PART=2/4` for the second of four parts of them;
//! `BAE_NEW_AEP_OUT=<folder>` keeps the files, for After Effects to open.
//! `tools/ae/aep_random_edits` does all of it.

use std::collections::BTreeMap;
use std::path::Path;

use bae_interop_ae::{Interchange, aep, export};
use bae_model::{
    AttrSpec, AuthorId, Ease, EffectDef, Interpolation, Keyframe, Op, PrimPath, PrimTree, PrimType,
    Stage, Time, Value, ValueType, schema,
};

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        // SplitMix64.
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n.max(1) as u64) as usize
    }
    fn of<T: Clone>(&mut self, all: &[T]) -> Option<T> {
        (!all.is_empty()).then(|| all[self.below(all.len())].clone())
    }
    /// A number of three digits after the point.
    fn number(&mut self, lo: f64, hi: f64) -> f64 {
        let v = lo + (hi - lo) * self.below(100_001) as f64 / 100_000.0;
        (v * 1000.0).round() / 1000.0
    }
}

struct Project {
    stage: Stage,
    author: AuthorId,
    defs: std::sync::Arc<std::collections::HashMap<String, EffectDef>>,
}

impl Project {
    fn open(
        bytes: &[u8],
        defs: &std::sync::Arc<std::collections::HashMap<String, EffectDef>>,
    ) -> Self {
        // Nothing is beside it, wherever this runs (`forget_files`).
        let path = Path::new("/nonexistent/x.aep");
        let doc = aep::read_aep(bytes, "x.aep").unwrap();
        let mut stage = Stage::new();
        let lookup = |m: &str| defs.get(m).cloned();
        bae_interop_ae::open_document_into(&doc, path, &mut stage, &lookup).unwrap();
        Project {
            stage,
            author: AuthorId::new("user:test").unwrap(),
            defs: defs.clone(),
        }
    }

    fn export(&self) -> Interchange {
        export::export(&self.stage, &Default::default())
    }

    fn prims(&self) -> Vec<PrimPath> {
        let mut all = vec![];
        let mut next = vec![PrimPath::root()];
        while let Some(p) = next.pop() {
            let children = self.stage.children(&p);
            next.extend(children.iter().cloned());
            all.extend(children);
        }
        all.sort_by(|a, b| a.as_str().cmp(b.as_str()));
        all
    }

    /// One change at random: what it was, or `None` when the stage does not
    /// take it.
    fn change(&mut self, rng: &mut Rng) -> Option<String> {
        let path = rng.of(&self.prims())?;
        let ops = self.ops(&path, rng)?;
        let what = format!("{ops:?}");
        self.stage
            .transact(&self.author, "Change", |tx| {
                ops.into_iter().try_for_each(|op| tx.apply(op))
            })
            .ok()
            .map(|_| what.chars().take(400).collect())
    }

    fn ops(&self, path: &PrimPath, rng: &mut Rng) -> Option<Vec<Op>> {
        let view = self.stage.prim(path)?;
        let ty = view.prim_type()?.clone();
        // A thing in a list of like things: a layer, an effect, a mask.
        let parent = path.parent()?;
        let siblings = self.stage.children(&parent);
        let listed = !matches!(ty.as_str(), "Project" | "Scope")
            && self
                .stage
                .prim(&parent)
                .is_some_and(|p| p.prim_type().is_none_or(|t| t.as_str() == "Scope"));
        let choice = rng.below(100);
        if listed && choice < 5 && !self.used(path) {
            return Some(vec![Op::DeletePrim { path: path.clone() }]);
        }
        if listed && choice < 10 && siblings.len() > 1 {
            return Some(vec![Op::MovePrim {
                from: path.clone(),
                to: path.clone(),
                index: Some(rng.below(siblings.len())),
            }]);
        }
        // A layer into another comp (as Pre-compose does), an item into
        // another folder.
        if choice < 13 && matches!(ty.as_str(), "Layer" | "Asset" | "Comp") {
            let all = self.prims();
            let holds = |p: &&PrimPath| {
                let view = self.stage.prim(p).unwrap();
                let of = view.prim_type().map(|t| t.as_str().to_owned());
                if ty.as_str() == "Layer" {
                    p.name() == "layers" && **p != parent
                } else {
                    of.as_deref() == Some("Folder")
                }
            };
            // Not a comp into itself.
            if view.value("kind").and_then(Value::as_str) == Some("pre_comp") {
                return None;
            }
            let there: Vec<_> = all.iter().filter(holds).cloned().collect();
            let to = rng.of(&there)?;
            let to = to.child(&format!("Moved_{}", rng.below(1_000_000))).ok()?;
            if !to.as_str().starts_with(&format!("{path}/")) && !self.used(path) {
                let mut ops = vec![];
                let mut to = to;
                // Half of the time into a new one.
                if rng.below(2) == 0 {
                    let new = format!("New_{}", rng.below(1_000_000));
                    let new = PrimPath::root().child(&new).ok()?;
                    let prim_type = if ty.as_str() == "Layer" {
                        PrimType::COMP
                    } else {
                        PrimType::FOLDER
                    };
                    let mut spec = bae_model::PrimSpec::def(prim_type);
                    let mut children = vec![];
                    to = new.child(to.name()).ok()?;
                    if ty.as_str() == "Layer" {
                        let comp = self.tree(&parent.parent()?)?;
                        spec.attrs = comp.spec.attrs;
                        spec.attrs.remove(bae_model::AE_ID);
                        children.push(PrimTree {
                            name: "layers".into(),
                            spec: bae_model::PrimSpec::def(PrimType::new("Scope")),
                            children: vec![],
                        });
                        to = new.child("layers").ok()?.child(to.name()).ok()?;
                    }
                    let tree = PrimTree {
                        name: new.name().to_owned(),
                        spec,
                        children,
                    };
                    ops.push(Op::RestorePrim {
                        path: new,
                        tree,
                        index: None,
                    });
                }
                ops.push(Op::MovePrim {
                    from: path.clone(),
                    to,
                    index: None,
                });
                return Some(ops);
            }
        }
        if listed && choice < 18 {
            let mut tree = self.tree(path)?;
            forget_ids(&mut tree);
            let copy = parent
                .child(&format!("Copy_{}", rng.below(1_000_000)))
                .ok()?;
            return Some(vec![Op::RestorePrim {
                path: copy,
                tree,
                index: Some(rng.below(siblings.len() + 1)),
            }]);
        }
        let kind = view
            .value("kind")
            .and_then(Value::as_str)
            .map(str::to_owned);
        let defs: Vec<_> = schema::attr_defs(&ty)
            .into_iter()
            .filter(|d| {
                let of_kind = |k: &String| d.kinds.is_empty() || d.kinds.contains(&k.as_str());
                kind.as_ref().is_none_or(of_kind) && !FIXED.contains(&d.name)
            })
            .collect();
        let held: Vec<String> = view
            .attr_names()
            .into_iter()
            .filter(|a| !FIXED.contains(a) && !a.starts_with("ae:"))
            .map(str::to_owned)
            .collect();
        // What is there, or anything the schema has.
        let attr = if rng.below(2) == 0 {
            rng.of(&held)?
        } else {
            rng.of(&defs)?.name.to_owned()
        };
        let def = schema::attr_def(&ty, &attr);
        let spec: AttrSpec = view.attr(&attr).cloned().unwrap_or_default();
        let set = |value| Op::SetValue {
            path: path.clone(),
            attr: attr.clone(),
            value,
        };
        let key_ops = |spec: &AttrSpec| -> Vec<Op> {
            let remove = |time: &Time| Op::RemoveKeyframe {
                path: path.clone(),
                attr: attr.clone(),
                time: *time,
            };
            spec.keyframes.keys().map(remove).collect()
        };
        let now = spec
            .value
            .clone()
            .or_else(|| spec.keyframes.values().next().map(|k| k.value.clone()));
        let choice = rng.below(100);
        if choice < 12 && spec != AttrSpec::default() {
            // Back to its default.
            let mut ops = key_ops(&spec);
            ops.push(set(None));
            if spec.expression.is_some() {
                ops.push(Op::SetExpression {
                    path: path.clone(),
                    attr: attr.clone(),
                    expression: None,
                });
            }
            return Some(ops);
        }
        let value = |rng: &mut Rng| match (&now, def) {
            (Some(v), _) => another(v, def.map_or(&[], |d| d.options), rng),
            (None, Some(d)) => fresh(d, rng),
            _ => None,
        };
        let animatable = def.map_or(attr.starts_with("param:"), |d| d.animatable);
        if animatable && choice < 45 {
            // Two keyframes, or one more.
            let at = |rng: &mut Rng| Time::from_seconds(rng.below(100) as f64 / 25.0);
            let interp = [
                Interpolation::Linear,
                Interpolation::Bezier,
                Interpolation::Hold,
            ];
            let count = if spec.keyframes.is_empty() { 2 } else { 1 };
            let mut ops = vec![];
            for _ in 0..count {
                let value = value(rng)?;
                let mut key = Keyframe::linear(value);
                key.interp_in = rng.of(&interp)?;
                key.interp_out = rng.of(&interp)?;
                if rng.below(3) == 0 {
                    let ease = Ease {
                        speed: rng.number(0.0, 50.0),
                        influence: rng.number(1.0, 99.0),
                    };
                    key.ease_in = vec![ease; eases(&key.value)];
                    key.ease_out = key.ease_in.clone();
                }
                ops.push(Op::SetKeyframe {
                    path: path.clone(),
                    attr: attr.clone(),
                    time: at(rng),
                    keyframe: key,
                });
            }
            return Some(ops);
        }
        if animatable && choice < 52 && !spec.keyframes.is_empty() {
            // Its keyframes gone.
            let mut ops = key_ops(&spec);
            ops.push(set(Some(value(rng)?)));
            return Some(ops);
        }
        if animatable && choice < 60 {
            return Some(vec![Op::SetExpression {
                path: path.clone(),
                attr: attr.clone(),
                expression: Some(bae_model::Expression {
                    source: format!("value // {}", rng.below(1000)),
                    enabled: true,
                }),
            }]);
        }
        Some(vec![set(Some(value(rng)?))])
    }

    /// Whether something else refers to `path` or what is in it.
    fn used(&self, path: &PrimPath) -> bool {
        let inside = |p: &PrimPath| p == path || p.as_str().starts_with(&format!("{path}/"));
        self.prims().iter().filter(|p| !inside(p)).any(|p| {
            let view = self.stage.prim(p).unwrap();
            let refers = |v: &Value| v.as_prim_ref().is_some_and(inside);
            view.attr_names().into_iter().any(|a| {
                let spec = view.attr(a).unwrap();
                spec.value.as_ref().is_some_and(refers)
                    || spec.keyframes.values().any(|k| refers(&k.value))
            })
        })
    }

    fn tree(&self, path: &PrimPath) -> Option<PrimTree> {
        let view = self.stage.prim(path)?;
        let mut spec = bae_model::PrimSpec::def(PrimType::LAYER);
        // None of `layers`, `effects` …
        spec.prim_type = view.prim_type().cloned();
        for name in view.attr_names() {
            spec.attrs
                .insert(name.to_owned().into(), view.attr(name)?.clone());
        }
        Some(PrimTree {
            name: path.name().to_owned(),
            spec,
            children: self
                .stage
                .children(path)
                .iter()
                .filter_map(|c| self.tree(c))
                .collect(),
        })
    }
}

/// What says what a thing is; and what no `.aep` has a place for.
const FIXED: &[&str] = &[
    "kind",
    "ae_id",
    "match_name",
    "definition",
    "source",
    "target",
    "target_attr",
    "file:original",
    "file:relative",
    // Names the item, for AE.
    "sequence:pattern",
    "sequence:first_frame",
];

fn forget_ids(t: &mut PrimTree) {
    t.spec.attrs.remove(bae_model::AE_ID);
    t.children.iter_mut().for_each(forget_ids);
}

fn eases(v: &Value) -> usize {
    match v {
        Value::Vec2(_) => 2,
        Value::Vec3(_) => 3,
        _ => 1,
    }
}

/// Another value like `v`.
fn another(v: &Value, options: &[&str], rng: &mut Rng) -> Option<Value> {
    let near = |x: f64, rng: &mut Rng| {
        let v = x + rng.number(-10.0, 10.0);
        (v * 1000.0).round() / 1000.0
    };
    Some(match v {
        Value::Float(x) => Value::Float(near(*x, rng)),
        Value::Int(x) => Value::Int((x + rng.below(5) as i64 - 2).max(0)),
        Value::Bool(b) => Value::Bool(!b),
        Value::String(s) => Value::String(format!("{s} {}", rng.below(100))),
        Value::Vec2(p) => Value::Vec2(p.map(|x| near(x, rng))),
        Value::Vec3(p) => Value::Vec3(p.map(|x| near(x, rng))),
        Value::Color(_) => {
            let c = [0; 3].map(|_| rng.number(0.0, 1.0));
            Value::Color([c[0], c[1], c[2], 1.0])
        }
        Value::Bezier(p) => {
            let mut p = bae_model::BezierPath::clone(p);
            for v in &mut p.vertices {
                *v = v.map(|x| near(x, rng));
            }
            Value::Bezier(p.into())
        }
        Value::Enum(_) => Value::Enum(rng.of(options)?.to_owned()),
        Value::Time(t) => Value::Time(Time::from_seconds(
            t.as_seconds() + rng.below(20) as f64 / 25.0,
        )),
        Value::TextDocument(d) => {
            let mut d = d.clone();
            d.set_text(&format!("Text {}", rng.below(1000)));
            d.style.font_size = rng.number(10.0, 90.0);
            Value::TextDocument(d)
        }
        _ => return None,
    })
}

/// A value of `d`'s type.
fn fresh(d: &schema::AttrDef, rng: &mut Rng) -> Option<Value> {
    let start = d.default.to_value().or(match d.value_type {
        ValueType::Float => Some(Value::Float(0.0)),
        ValueType::Int => Some(Value::Int(1)),
        ValueType::Bool => Some(Value::Bool(false)),
        ValueType::Vec2 => Some(Value::Vec2([0.0; 2])),
        ValueType::Vec3 => Some(Value::Vec3([0.0; 3])),
        ValueType::Color => Some(Value::Color([0.0; 4])),
        _ => None,
    })?;
    another(&start, d.options, rng)
}

/// Each prim by its path, with its type, its attributes and the order of
/// what is in it. Items and layers go by AE's id: those of one name are
/// numbered as they come.
type Content = BTreeMap<String, (PrimType, BTreeMap<String, AttrSpec>, Vec<String>)>;

fn content(project: &Project) -> Content {
    let by_id = |path: &PrimPath| {
        let mut out = String::new();
        let mut at = PrimPath::root();
        for name in path.as_str().split('/').filter(|n| !n.is_empty()) {
            at = at.child(name).unwrap();
            let id = project.stage.prim(&at);
            let id = id.and_then(|p| p.value(bae_model::AE_ID).cloned());
            match id {
                Some(Value::Int(id)) => out.push_str(&format!("/#{id}")),
                _ => out.push_str(&format!("/{name}")),
            }
        }
        out
    };
    let canonical = |v: &Value| match v {
        Value::PrimRef(p) => Value::String(by_id(p)),
        v => v.clone(),
    };
    let mut out = BTreeMap::new();
    for path in project.prims() {
        let view = project.stage.prim(&path).unwrap();
        let attrs = view.attr_names().into_iter();
        let attrs = attrs
            // The definitions of plug-ins' effects are AE's own or BAE's.
            .filter(|k| *k != bae_model::AE_ID && !k.starts_with("ae:effect_definition"))
            .map(|k| {
                let mut a = view.attr(k).unwrap().clone();
                a.value = a.value.as_ref().map(canonical);
                for key in a.keyframes.values_mut() {
                    key.value = canonical(&key.value);
                }
                (k.to_owned(), a)
            })
            .collect();
        let inside = project.stage.children(&path);
        let mut order: Vec<String> = inside.iter().map(&by_id).collect();
        let layers = path.name() == "layers";
        let ty = view.prim_type().cloned().unwrap_or(PrimType::new("Scope"));
        // AE sorts a folder's items by their names.
        if ty.as_str() == "Folder" || !layers && order.iter().any(|p| p.contains('#')) {
            order.sort();
        }
        out.insert(by_id(&path), (ty, attrs, order));
    }
    out
}

/// Whether two values are the same but for the numbers AE keeps as floats or
/// as fractions of a size.
fn near(a: &Value, b: &Value) -> bool {
    fn numbers(v: &serde_json::Value, out: &mut Vec<f64>) -> String {
        match v {
            serde_json::Value::Number(n) => {
                out.push(n.as_f64().unwrap_or(0.0));
                "#".into()
            }
            serde_json::Value::Array(l) => {
                let l: Vec<_> = l.iter().map(|v| numbers(v, out)).collect();
                format!("[{}]", l.join(","))
            }
            serde_json::Value::Object(m) => {
                let each = m.iter().map(|(k, v)| format!("{k}:{}", numbers(v, out)));
                format!("{{{}}}", each.collect::<Vec<_>>().join(","))
            }
            other => other.to_string(),
        }
    }
    if a == b {
        return true;
    }
    let (mut x, mut y) = (vec![], vec![]);
    let json = |v: &Value| serde_json::to_value(v).unwrap();
    let time = |v: &Value| v.as_time().map(|t| t.as_seconds());
    if let (Some(a), Some(b)) = (time(a), time(b)) {
        return (a - b).abs() < 1e-4;
    }
    let close = |(x, y): (&f64, &f64)| (x - y).abs() <= 1e-4 * x.abs().max(y.abs()).max(1.0);
    numbers(&json(a), &mut x) == numbers(&json(b), &mut y)
        && x.len() == y.len()
        && x.iter().zip(&y).all(close)
}

fn same(a: &AttrSpec, b: &AttrSpec) -> bool {
    let value = |a: &Option<Value>, b: &Option<Value>| match (a, b) {
        (Some(a), Some(b)) => near(a, b),
        (a, b) => a == b,
    };
    let eases = |a: &[Ease], b: &[Ease]| {
        let one = |(a, b): (&Ease, &Ease)| {
            let close = |x: f64, y: f64| (x - y).abs() <= 1e-3 * x.abs().max(1.0);
            close(a.speed, b.speed) && close(a.influence, b.influence)
        };
        a.len() == b.len() && a.iter().zip(b).all(one)
    };
    value(&a.value, &b.value)
        && a.expression == b.expression
        && a.keyframes.len() == b.keyframes.len()
        && a.keyframes
            .iter()
            .zip(&b.keyframes)
            .all(|((s, a), (t, b))| {
                let tangent = |t: Option<[f64; 3]>| Value::Vec3(t.unwrap_or_default());
                (s.as_seconds() - t.as_seconds()).abs() < 1e-4
                    && near(&a.value, &b.value)
                    && (a.interp_in, a.interp_out, a.flags) == (b.interp_in, b.interp_out, b.flags)
                    && eases(&a.ease_in, &b.ease_in)
                    && eases(&a.ease_out, &b.ease_out)
                    && near(&tangent(a.spatial_in), &tangent(b.spatial_in))
                    && near(&tangent(a.spatial_out), &tangent(b.spatial_out))
            })
}

/// How the projects differ.
fn differences(new: &Project, edited: &Project) -> Vec<String> {
    let (a, b) = (content(new), content(edited));
    let mut out = vec![];
    for (path, (ty, attrs, order)) in &a {
        let Some((other_ty, other, other_order)) = b.get(path) else {
            out.push(format!("{path}: only in the new file"));
            continue;
        };
        if ty != other_ty || order != other_order {
            out.push(format!(
                "{path}: {ty:?} {order:?}\n     edited: {other_ty:?} {other_order:?}"
            ));
        }
        let mut names: Vec<_> = attrs.keys().chain(other.keys()).collect();
        names.sort();
        names.dedup();
        for name in names {
            let (x, y) = (attrs.get(name), other.get(name));
            // What was not read is not in a new file, nor is the note of it.
            if name == aep::UNREAD {
                continue;
            }
            // Set to what it is without: AE writes some of these, BAE none.
            let effect = || {
                let mn = attrs.get("match_name")?.value.as_ref()?.as_str()?;
                let id = bae_model::effect::param_id(name)?;
                new.defs.get(mn)?.param(id)?.default.clone()
            };
            let default = |a: Option<&AttrSpec>| {
                a.is_none_or(|a| {
                    let own = schema::attr_def(ty, name).and_then(|d| d.default.to_value());
                    let default = own.or_else(effect);
                    a.keyframes.is_empty()
                        && a.expression.is_none()
                        && (a.value.is_none() || a.value == default)
                })
            };
            if x.zip(y).is_some_and(|(x, y)| same(x, y)) || default(x) && default(y) {
                continue;
            }
            // Puppet's parameters have their defaults in no definition.
            let puppet = effect().is_none() && name.starts_with("param:");
            if puppet && (x.is_none() || y.is_none()) {
                continue;
            }
            let short = |v: Option<&AttrSpec>| -> String {
                v.map_or("nothing".into(), |v| {
                    format!("{v:?}").chars().take(400).collect()
                })
            };
            out.push(format!(
                "{path} {name} ({}):\n     new    {}\n     edited {}",
                ty.as_str(),
                short(x),
                short(y)
            ));
        }
    }
    let only = b.keys().filter(|p| !a.contains_key(*p));
    out.extend(only.map(|p| format!("{p}: only in the edited file")));
    out
}

/// What is wrong with the changes made to `project`, opened from `original`
/// as `before`: else the file they went into and the project in it, for the
/// next save. `Ok(None)` when it cannot be written as a new file either.
fn check(
    name: &str,
    original: &[u8],
    before: &Interchange,
    project: &Project,
) -> Result<Option<(Vec<u8>, Interchange)>, String> {
    let after = aep::with_ids(project.export(), Some((before, original)));
    for item in &after.report.unsupported {
        // `cargo test -- --nocapture`: what an AE file has no place for.
        println!(
            "NO PLACE {} {} {} {}",
            item.code,
            item.attr.as_deref().unwrap_or(""),
            item.match_name.as_deref().unwrap_or(""),
            item.message.as_deref().unwrap_or("")
        );
    }
    let defs = |m: &str| project.defs.get(m).cloned();
    let new = match aep::encode(&after, &defs) {
        Ok(new) => new,
        Err(bae_interop_ae::Error::NotWritable(_)) => return Ok(None),
        Err(e) => return Err(format!("as a new file: {e}")),
    };
    let edited = aep::encode_edits(original, before, &after, &defs)
        .map_err(|e| format!("into its file: {e}"))?;
    if let Some(out) = std::env::var_os("BAE_NEW_AEP_OUT") {
        std::fs::write(Path::new(&out).join(format!("{name}_edited.aep")), &edited).unwrap();
        std::fs::write(Path::new(&out).join(format!("{name}_new.aep")), &new).unwrap();
    }
    for (what, bytes) in [("new", &new), ("edited", &edited)] {
        if let Some(missing) = aep::missing(&after, bytes, true) {
            return Err(format!("not all in the {what} file: {missing:?}"));
        }
    }
    if let Some(wrong) = views_out_of_place(&edited) {
        return Err(wrong);
    }
    for (what, bytes) in [("new", &new), ("edited", &edited)] {
        if let Some(id) = id_of_two(bytes) {
            return Err(format!("two things in the {what} file have the id {id}"));
        }
    }
    let read = |bytes: &[u8]| Project::open(bytes, &project.defs);
    let wrong = differences(&read(&new), &read(&edited));
    if wrong.is_empty() {
        Ok(Some((edited, after)))
    } else {
        let first: Vec<_> = wrong.iter().take(6).cloned().collect();
        Err(format!("{} differ:\n  {}", wrong.len(), first.join("\n  ")))
    }
}

/// An id that two of the items, layers and comps' views of `file` have: AE
/// may not open it.
fn id_of_two(file: &[u8]) -> Option<u32> {
    let mut seen = std::collections::HashSet::new();
    let word = |at: usize| u32::from_be_bytes(file[at..at + 4].try_into().unwrap());
    // Both kinds of record have a length of their own.
    let mut ids = (0..file.len() - 8).filter_map(|at| match (&file[at..at + 4], word(at + 4)) {
        (b"idta", 84) => Some(word(at + 8 + 16)),
        (b"ldta", 160 | 164) => Some(word(at + 8)),
        _ => None,
    });
    ids.find(|id| !seen.insert(*id))
}

/// What is wrong with the view records of `file`: the small chunks after each
/// item and layer (`fvdv` first, `fifl` last or before `fips`), which only AE
/// reads. One run after each, none left without.
fn views_out_of_place(file: &[u8]) -> Option<String> {
    /// Its tag, a list's type and what is in it.
    type Part<'a> = ([u8; 4], Option<[u8; 4]>, &'a [u8]);
    fn chunks(b: &[u8]) -> Vec<Part<'_>> {
        let (mut at, mut out) = (0, vec![]);
        while at + 8 <= b.len() {
            let len = u32::from_be_bytes(b[at + 4..at + 8].try_into().unwrap()) as usize;
            let (id, data) = (b[at..at + 4].try_into().unwrap(), &b[at + 8..at + 8 + len]);
            if &id == b"LIST" {
                let kind: [u8; 4] = data[..4].try_into().unwrap();
                out.push((id, Some(kind), &data[4..]));
            } else {
                out.push((id, None, data));
            }
            at += 8 + len.next_multiple_of(2);
        }
        out
    }
    // It has none.
    fn is_folder(item: &[u8]) -> bool {
        chunks(item)
            .iter()
            .any(|(_, kind, _)| *kind == Some(*b"Sfdr"))
    }
    fn walk(b: &[u8], at: &str) -> Option<String> {
        // How many runs since the last item or layer.
        let mut runs = None;
        // The last one has to have one, and has none yet.
        let mut without = false;
        for (id, kind, data) in chunks(b) {
            match kind {
                Some(k)
                    if matches!(
                        &k,
                        b"Item" | b"Layr" | b"DLay" | b"SLay" | b"CLay" | b"SecL"
                    ) =>
                {
                    if without {
                        return Some(format!("{at}: an item without views"));
                    }
                    runs = Some(0);
                    without = &k != b"Item" || !is_folder(data);
                }
                Some(k) if matches!(&k, b"Ewst" | b"FEE ") => {}
                _ if &id == b"fvdv" => match &mut runs {
                    Some(n) if *n < 1 || at.ends_with("Item") && *n < 2 => {
                        *n += 1;
                        without = false;
                    }
                    _ => return Some(format!("{at}: views without an item")),
                },
                _ => {}
            }
            if let Some(k) = kind
                && matches!(&k, b"Fold" | b"Sfdr" | b"Item")
            {
                let at = format!("{at}/{}", String::from_utf8_lossy(&k));
                if let Some(wrong) = walk(data, &at) {
                    return Some(wrong);
                }
            }
        }
        without.then(|| format!("{at}: an item without views"))
    }
    // AE's metadata comes after the end.
    let len = u32::from_be_bytes(file[4..8].try_into().unwrap()) as usize;
    walk(&file[12..8 + len], "")
}

fn fixtures() -> Vec<(String, Vec<u8>)> {
    let mut all = all_fixtures();
    all.sort();
    if let Ok(part) = std::env::var("BAE_EDIT_PART") {
        let (part, of) = part.split_once('/').expect("BAE_EDIT_PART=2/4");
        let (part, of): (usize, usize) = (part.parse().unwrap(), of.parse().unwrap());
        all = all.into_iter().skip(part - 1).step_by(of).collect();
    }
    all
}

fn all_fixtures() -> Vec<(String, Vec<u8>)> {
    // Projects that are not in the repository.
    if let Some(dir) = std::env::var_os("BAE_EDIT_DIR") {
        let files = std::fs::read_dir(dir).unwrap().filter_map(|e| {
            let path = e.ok()?.path();
            let name = path.file_name()?.to_str()?.strip_suffix(".aep")?.to_owned();
            Some((name, std::fs::read(&path).ok()?))
        });
        return files.collect();
    }
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/aep");
    let only = std::env::var("BAE_EDIT_ONLY").unwrap_or_default();
    std::fs::read_dir(dir)
        .unwrap()
        .filter_map(|e| {
            let e = e.ok()?;
            let name = e.file_name().into_string().ok()?;
            let name = name.strip_suffix(".aep.gz")?.to_owned();
            if !only.is_empty() && name != only {
                return None;
            }
            let mut bytes = vec![];
            let mut gz = flate2::read::GzDecoder::new(std::fs::File::open(e.path()).ok()?);
            std::io::Read::read_to_end(&mut gz, &mut bytes).ok()?;
            forget_files(&mut bytes);
            Some((name, bytes))
        })
        .collect()
}

/// The footage of `project` where no computer has any, the one the project
/// was made on neither: a PSD that is there names its layers itself.
fn forget_files(project: &mut [u8]) {
    const PATH: &[u8] = b"\"fullpath\":\"/";
    for at in 0..project.len() - PATH.len() {
        if project[at] == PATH[0] && project[at..].starts_with(PATH) {
            project[at + PATH.len()] = b'-';
        }
    }
}

#[test]
fn any_change_goes_into_the_file_it_was_opened_from() {
    let number = |name: &str, or: usize| {
        let v = std::env::var(name).ok();
        v.map_or(or, |v| v.parse().unwrap())
    };
    let steps = number("BAE_EDIT_STEPS", 40);
    let each = number("BAE_EDIT_EACH", 10);
    let seeds = std::env::var("BAE_EDIT_SEEDS").unwrap_or("1..2".into());
    let (from, to) = seeds.split_once("..").expect("BAE_EDIT_SEEDS=1..20");
    let (from, to): (u64, u64) = (from.parse().unwrap(), to.parse().unwrap());
    let mut failures = vec![];
    let (mut checked, mut unwritable) = (0, 0);
    for (name, original) in fixtures() {
        let defs = std::sync::Arc::new(aep::effect_definitions(&original).unwrap());
        'seeds: for seed in from..to {
            let mut rng = Rng(seed);
            let mut project = Project::open(&original, &defs);
            // As it was read or saved last.
            let (mut file, mut before) = (original.clone(), project.export());
            let mut did = vec![];
            // Of no steps, what was not changed: AE's file and a new one.
            for step in steps.min(1)..=steps {
                let undo = project.tree_of_all();
                if step > 0 {
                    let Some(what) = project.change(&mut rng) else {
                        continue;
                    };
                    did.push(what);
                }
                if step % each != 0 && step != steps {
                    continue;
                }
                match check(&name, &file, &before, &project) {
                    Ok(Some(saved)) => {
                        checked += 1;
                        if rng.below(2) == 0 {
                            (file, before) = saved;
                        }
                    }
                    // Not this one, then.
                    Ok(None) => {
                        unwritable += 1;
                        if each == 1 {
                            project.restore(undo);
                            did.pop();
                        } else {
                            continue 'seeds;
                        }
                    }
                    Err(e) => {
                        let last = did[did.len().saturating_sub(each)..].join("\n    ");
                        failures.push(format!(
                            "{name}, seed {seed}, step {step}: {e}\n  after\n    {last}"
                        ));
                        continue 'seeds;
                    }
                }
            }
        }
    }
    println!("{checked} checks, {unwritable} with what no AE file can have");
    assert!(
        failures.is_empty(),
        "{} of them:\n{}",
        failures.len(),
        failures.join("\n\n")
    );
    assert!(checked > 0);
}

/// AE names a PSD's layer after the layer and the file while the item has no
/// name of its own. Another layer's name, or no layer, went into the file and
/// the item was called after that when it was opened again.
#[test]
fn a_psd_layer_keeps_the_items_name_when_it_is_another_layer() {
    let original = fixtures()
        .into_iter()
        .find(|(name, _)| name == "psd_styles");
    let Some((name, original)) = original else {
        return;
    };
    let defs = std::sync::Arc::new(aep::effect_definitions(&original).unwrap());
    let text = |project: &Project, path: &PrimPath, attr: &str| {
        let value = project.stage.prim(path).unwrap().value(attr).cloned();
        value.and_then(|v| v.as_str().map(str::to_owned))
    };
    for (attr, value) in [
        ("psd:layer_name", Some(Value::String("another".into()))),
        (bae_model::psd::LayerImage::KEY, None),
        // Its file's name, given by hand.
        ("name", Some(Value::String("styles.psd".into()))),
    ] {
        let mut project = Project::open(&original, &defs);
        let before = project.export();
        let is = |p: &PrimPath| text(&project, p, "name").as_deref() == Some("stroke/styles.psd");
        let item = project.prims().into_iter().find(is).unwrap();
        let id = |project: &Project, p: &PrimPath| {
            let prim = project.stage.prim(p).unwrap();
            prim.value(bae_model::AE_ID).cloned()
        };
        let author = project.author.clone();
        let set = Op::SetValue {
            path: item.clone(),
            attr: attr.into(),
            value,
        };
        project
            .stage
            .transact(&author, "Change", |tx| tx.apply(set))
            .unwrap();
        let (edited, _) = check(&name, &original, &before, &project).unwrap().unwrap();
        let again = Project::open(&edited, &defs);
        // Its path goes by its name.
        let same = |p: &PrimPath| id(&again, p) == id(&project, &item);
        let now = again.prims().into_iter().find(same).unwrap();
        for kept in ["name", "psd:layer_name"] {
            // No layer has no name.
            if attr == bae_model::psd::LayerImage::KEY && kept != "name" {
                continue;
            }
            let (now, was) = (text(&again, &now, kept), text(&project, &item, kept));
            assert_eq!(now, was, "{attr}: {kept}");
        }
    }
}

/// The folder BAE makes comps in has an id only in the file. A comp made after
/// a save got the same, was taken for the folder and had no views, as folders
/// (AE: "file data missing").
#[test]
fn comps_made_after_a_save_do_not_take_their_folders_place() {
    let original = fixtures().into_iter().find(|(name, _)| name == "t32");
    let Some((name, original)) = original else {
        return;
    };
    let defs = std::sync::Arc::new(aep::effect_definitions(&original).unwrap());
    let mut project = Project::open(&original, &defs);
    let (mut file, mut before) = (original, project.export());
    let mut ids = vec![];
    // In the folder, which the first one makes, and beside it as Pre-compose
    // does.
    for made in ["/comps/A", "/B", "/comps/C", "/comps/D", "/E"] {
        let made = PrimPath::new(made).unwrap();
        let author = project.author.clone();
        let new = |path: PrimPath, prim_type| Op::CreatePrim {
            path,
            specifier: Default::default(),
            prim_type: Some(prim_type),
            index: None,
        };
        project
            .stage
            .transact(&author, "New Comp", |tx| {
                let folder = PrimPath::new("/comps").unwrap();
                if folder.is_ancestor_of(&made) && !tx.stage().has_prim(&folder) {
                    tx.apply(new(folder, PrimType::FOLDER))?;
                }
                tx.apply(new(made, PrimType::COMP))
            })
            .unwrap();
        (file, before) = check(&name, &file, &before, &project).unwrap().unwrap();
        let folders = before.prims.iter().filter(|t| t.name == "folders");
        let folder = folders
            .flat_map(|t| &t.children)
            .find(|t| t.name == "comps")
            .unwrap();
        ids.push(folder.spec.attrs["ae:id"].value.clone());
    }
    assert!(ids.windows(2).all(|w| w[0] == w[1]), "{ids:?}");
}

/// AE leaves out a position that is its comp's middle: in a comp of another
/// size it is written, or the layer moves. Also in a comp called "layers".
#[test]
fn layers_stay_where_they_are_in_a_comp_of_another_size() {
    let original = fixtures().into_iter().find(|(name, _)| name == "settings");
    let Some((name, original)) = original else {
        return;
    };
    let defs = std::sync::Arc::new(aep::effect_definitions(&original).unwrap());
    let mut project = Project::open(&original, &defs);
    let before = project.export();
    for comp in ["/layers", "/lights"] {
        let set = Op::SetValue {
            path: PrimPath::new(comp).unwrap(),
            attr: "width".into(),
            value: Some(Value::Int(200)),
        };
        let author = project.author.clone();
        project
            .stage
            .transact(&author, "Width", |tx| tx.apply(set))
            .unwrap();
    }
    check(&name, &original, &before, &project).unwrap().unwrap();
}

/// All that is read of AE's own files is in the new ones they are written as.
#[test]
fn a_new_file_has_all_that_was_read() {
    let mut wrong = vec![];
    for (name, original) in fixtures() {
        let defs = std::sync::Arc::new(aep::effect_definitions(&original).unwrap());
        let project = Project::open(&original, &defs);
        let doc = aep::with_ids(project.export(), Some((&project.export(), &original)));
        let new = match aep::encode(&doc, &|m: &str| defs.get(m).cloned()) {
            Ok(new) => new,
            // Something has no place in a new file; it says so.
            Err(bae_interop_ae::Error::NotWritable(_)) => continue,
            Err(e) => panic!("{name}: {e}"),
        };
        let lost = differences(&project, &Project::open(&new, &defs));
        wrong.extend(lost.into_iter().map(|l| format!("{name}: {l}")));
    }
    assert!(wrong.is_empty(), "{}:\n{}", wrong.len(), wrong.join("\n"));
}

/// A project nothing was changed in is the one it was read as, ids and all:
/// saved, its file stays as it is.
#[test]
fn what_was_not_changed_is_the_same_with_its_ids() {
    for (name, original) in fixtures() {
        let defs = std::sync::Arc::new(aep::effect_definitions(&original).unwrap());
        let before = Project::open(&original, &defs).export();
        let again = Project::open(&original, &defs).export();
        let again = aep::with_ids(again, Some((&before, &original)));
        assert!(again.prims == before.prims, "{name}");
    }
}

/// A damaged file has any number for an id: what is new gets one that is free
/// all the same.
#[test]
fn a_damaged_id_leaves_ids_for_what_is_new() {
    let (_, mut file) = fixtures().into_iter().find(|(n, _)| n == "t2").unwrap();
    let item = file.windows(4).rposition(|w| w == b"idta").unwrap() + 8;
    file[item + 16..item + 20].copy_from_slice(&u32::MAX.to_be_bytes());
    let defs = std::sync::Arc::new(aep::effect_definitions(&file).unwrap());
    let mut project = Project::open(&file, &defs);
    let before = project.export();
    let author = project.author.clone();
    let made = ["/New", "/New2"].map(|path| PrimPath::new(path).unwrap());
    for path in &made {
        let new = Op::CreatePrim {
            path: path.clone(),
            specifier: Default::default(),
            prim_type: Some(PrimType::COMP),
            index: None,
        };
        project
            .stage
            .transact(&author, "New Comp", |tx| tx.apply(new))
            .unwrap();
    }
    let after = aep::with_ids(project.export(), Some((&before, &file)));
    let mut ids: Vec<i64> = after
        .prims
        .iter()
        .flat_map(|group| &group.children)
        .filter_map(|t| match t.spec.attrs.get("ae:id")?.value {
            Some(Value::Int(id)) => Some(id),
            _ => None,
        })
        .collect();
    let all = ids.len();
    ids.sort_unstable();
    ids.dedup();
    assert!(ids.len() == all && ids[0] > 0, "{ids:?}");
}

/// Each comp BAE writes takes ids of its own for its views, which the project
/// does not know: of what was made after the save some got one of them. And
/// what got another id for that keeps it, at every save.
#[test]
fn what_is_made_after_a_save_does_not_take_the_ids_of_views() {
    for name in ["t2", "t6", "t18", "t32"] {
        let original = fixtures().into_iter().find(|(n, _)| n == name);
        if let Some((_, original)) = original {
            comps_and_layers_after_saves(name, original);
        }
    }
}

fn comps_and_layers_after_saves(name: &str, original: Vec<u8>) {
    let defs = std::sync::Arc::new(aep::effect_definitions(&original).unwrap());
    let mut project = Project::open(&original, &defs);
    let (mut file, mut before) = (original, project.export());
    let mut kept = BTreeMap::new();
    let new = |path: PrimPath, prim_type| Op::CreatePrim {
        path,
        specifier: Default::default(),
        prim_type,
        index: None,
    };
    let set = |path: &PrimPath, attr: &str, value| Op::SetValue {
        path: path.clone(),
        attr: attr.into(),
        value: Some(value),
    };
    // One of AE's layers, for Pre-compose.
    let theirs = project.prims().into_iter();
    let mut theirs = theirs.filter(|p| p.parent().is_some_and(|l| l.name() == "layers"));
    let theirs = theirs.next_back().unwrap();
    // A comp and how many layers are made in it: more than the ids up to the
    // views' last. `/P`: the layer goes into it.
    for (step, (comp, layers)) in [("/A", 0), ("/A", 30), ("/P", 0), ("/B", 3), ("/B", 30)]
        .into_iter()
        .enumerate()
    {
        let comp = PrimPath::new(comp).unwrap();
        let author = project.author.clone();
        let make = |tx: &mut bae_model::Transaction<'_>| -> Result<(), bae_model::ModelError> {
            let group = comp.child("layers")?;
            if !tx.stage().has_prim(&comp) {
                tx.apply(new(comp.clone(), Some(PrimType::COMP)))?;
                tx.apply(new(group.clone(), None))?;
            }
            if comp.name() == "P" {
                let to = group.child("In")?;
                let from = theirs.clone();
                tx.apply(Op::MovePrim {
                    from,
                    to,
                    index: None,
                })?;
                tx.apply(new(theirs.clone(), Some(PrimType::LAYER)))?;
                tx.apply(set(&theirs, "kind", Value::Enum("pre_comp".into())))?;
                tx.apply(set(&theirs, "source", Value::PrimRef(comp.clone())))?;
                // The parent of one that stays: no file of AE's has it.
                let stays = PrimPath::new("/A/layers/L30_0")?;
                let moved = Value::PrimRef(group.child("In")?);
                tx.apply(set(&stays, "parent", moved))?;
            }
            for i in 0..layers {
                let path = group.child(&format!("L{layers}_{i}"))?;
                tx.apply(new(path.clone(), Some(PrimType::LAYER)))?;
                tx.apply(set(&path, "kind", Value::Enum("text".into())))?;
            }
            Ok(())
        };
        project.stage.transact(&author, "New", make).unwrap();
        (file, before) = check(name, &file, &before, &project).unwrap().unwrap();
        if let Some(out) = std::env::var_os("BAE_NEW_AEP_OUT") {
            let name = format!("{name}_save{step}.aep");
            std::fs::write(Path::new(&out).join(name), &file).unwrap();
        }
        // What was saved stays what it is in the file.
        let comps = before.prims.iter().filter(|t| t.name == "comps");
        for comp in comps.flat_map(|c| &c.children) {
            let layers = comp.children.iter().filter(|c| c.name == "layers");
            for t in layers.flat_map(|l| &l.children).chain([comp]) {
                let id = t.spec.attrs["ae:id"].value.clone();
                let own = t.spec.attrs.get("ae:own_id");
                let own = own.map_or(id.clone(), |a| a.value.clone());
                let was = kept.entry(format!("{own:?}")).or_insert(id.clone());
                assert_eq!(*was, id, "{name}: {}/{}", comp.name, t.name);
            }
        }
    }
    assert!(kept.len() > 60);
}

impl Project {
    fn tree_of_all(&self) -> Vec<PrimTree> {
        let top = self.stage.children(&PrimPath::root());
        top.iter().filter_map(|p| self.tree(p)).collect()
    }

    /// As it was.
    fn restore(&mut self, trees: Vec<PrimTree>) {
        let mut stage = Stage::new();
        stage
            .transact(&self.author, "Before", |tx| {
                trees.into_iter().try_for_each(|tree| {
                    tx.apply(Op::RestorePrim {
                        path: PrimPath::root().child(&tree.name)?,
                        tree,
                        index: None,
                    })
                })
            })
            .unwrap();
        self.stage = stage;
    }
}

/// A comp's published properties stay what and where they are over many saves,
/// opened again in between: those of a list BAE has written once have ids
/// made from their names then, which may be other entries' names now.
#[test]
fn published_properties_stay_over_saves() {
    let original = fixtures()
        .into_iter()
        .find(|(n, _)| n == "essential_groups");
    let Some((_, mut file)) = original else {
        return;
    };
    let defs = std::sync::Arc::new(aep::effect_definitions(&file).unwrap());
    let kinds = PrimPath::new("/Kinds").unwrap();
    // Each entry: its group, its name, the property; and a layer's values.
    let listed = |project: &Project| {
        let text = |p: &PrimPath, a: &str| {
            let v = project.stage.prim(p).and_then(|v| v.value(a));
            v.map(|v| format!("{v:?}")).unwrap_or_default()
        };
        let (mut out, mut names) = (Vec::new(), Vec::new());
        let mut next = vec![kinds.child("essential").unwrap()];
        while let Some(group) = next.pop() {
            for entry in project.stage.children(&group) {
                let line = [&group, &entry]
                    .map(|p| text(p, "name"))
                    .into_iter()
                    .chain([text(&entry, "target"), text(&entry, "target_attr")]);
                out.push(line.collect::<Vec<_>>().join(" "));
                names.push(format!("essential:{}", entry.name()));
                next.push(entry);
            }
        }
        for name in ["set", "plain"] {
            let layer = PrimPath::new("/Main/layers").unwrap();
            let tree = project.tree(&layer.child(name).unwrap()).unwrap();
            let own = tree.spec.attrs.iter();
            let own = own.filter(|(a, _)| names.contains(&a.to_string()));
            let mut values: Vec<_> = own.map(|(_, a)| format!("{:?}", a.value)).collect();
            values.sort();
            out.push(format!("{name}: {values:?}"));
        }
        out
    };
    for round in 0..6 {
        let mut project = Project::open(&file, &defs);
        let before = project.export();
        let author = project.author.clone();
        // Every other time an entry goes, or one comes; else only a layer
        // changes that is not in the list.
        let entries = project.stage.children(&kinds.child("essential").unwrap());
        let change = |tx: &mut bae_model::Transaction<'_>| match round % 4 {
            0 => tx.apply(Op::DeletePrim {
                path: entries[3].clone(),
            }),
            2 => {
                let path = kinds.child("essential")?.child("New")?;
                tx.apply(Op::CreatePrim {
                    path: path.clone(),
                    specifier: Default::default(),
                    prim_type: Some(PrimType::new("EssentialProperty")),
                    index: Some(0),
                })?;
                for (attr, value) in [
                    ("name", Value::String("New".into())),
                    (
                        "target",
                        Value::PrimRef(kinds.child("layers")?.child("shape")?),
                    ),
                    ("target_attr", Value::String("transform:opacity".into())),
                ] {
                    tx.apply(Op::SetValue {
                        path: path.clone(),
                        attr: attr.into(),
                        value: Some(value),
                    })?;
                }
                Ok(())
            }
            _ => tx.apply(Op::SetValue {
                path: kinds.child("layers")?.child("title")?,
                attr: "transform:opacity".into(),
                value: Some(Value::Float(10. + f64::from(round))),
            }),
        };
        project.stage.transact(&author, "Change", change).unwrap();
        let want = listed(&project);
        (file, _) = check("essential", &file, &before, &project)
            .unwrap()
            .unwrap();
        let is = listed(&Project::open(&file, &defs));
        for (is, want) in is.iter().zip(&want) {
            assert_eq!(is, want, "save {round}");
        }
        assert_eq!(is.len(), want.len(), "save {round}");
    }
}

/// A comp that publishes nothing any more keeps the name its template had.
#[test]
fn a_templates_name_outlives_its_list() {
    let original = fixtures()
        .into_iter()
        .find(|(n, _)| n == "essential_groups");
    let Some((_, file)) = original else {
        return;
    };
    let defs = std::sync::Arc::new(aep::effect_definitions(&file).unwrap());
    let mut project = Project::open(&file, &defs);
    let before = project.export();
    let author = project.author.clone();
    let list = PrimPath::new("/Kinds/essential").unwrap();
    let entries = project.stage.children(&list);
    let clear = |tx: &mut bae_model::Transaction<'_>| {
        let mut all = entries.into_iter();
        all.try_for_each(|path| tx.apply(Op::DeletePrim { path }))
    };
    project.stage.transact(&author, "Clear", clear).unwrap();
    let (file, _) = check("cleared", &file, &before, &project).unwrap().unwrap();
    let back = Project::open(&file, &defs);
    assert!(back.stage.children(&list).is_empty());
    let kinds = back.stage.prim(&PrimPath::new("/Kinds").unwrap()).unwrap();
    let name = kinds.value("essential_name");
    assert_eq!(name, Some(&Value::String("All Kinds".into())));
}
