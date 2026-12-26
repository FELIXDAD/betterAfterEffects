//! Interchange file → BAE project, the way AE imports a project into another:
//! everything goes into one new project-panel folder named after the AE
//! project, AE's folder tree rebuilt inside it, comps and footage in their
//! folders.
//!
//! The file is already in bae-model's Prim JSON; the import rewrites it:
//!
//! - AE property-tree attributes (`ae:` + matchName path) become BAE
//!   attributes through [`crate::mapping`]; the rest stay `ae:` attributes
//!   (kept, so going back to AE loses nothing).
//! - Times: AE's decimal NTSC rates become true NTSC with times on frames
//!   kept on the same frames; key times (comp time in the file) become layer
//!   time under layers.
//! - Effect parameters get the value types of BAE's effect definitions
//!   (AE exports checkboxes and popups as numbers); effects BAE does not
//!   have stay as placeholders with all their data.
//! - Prim references follow the items to their new paths; footage is
//!   relinked from the manifest ([`crate::relink`]).
//!
//! What did not map is listed in the [`ImportReport`].

use bae_model::ColdSort as _;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::Path;

use bae_model::effect::{EffectDef, ParamKind, param_attr, param_id};
use bae_model::schema;
use bae_model::{
    AttrSpec, FrameRate, Keyframe, Op, PrimPath, PrimSpec, PrimTree, PrimType, Specifier, Stage,
    Time, Value,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::format::Interchange;
use crate::mapping;
use crate::names;
use crate::report::{EntryKind, ImportReport};
use crate::time::{bae_rate, comp_to_layer, import_time};

/// Import options.
#[derive(Clone, Debug, Default, Deserialize, Serialize, JsonSchema)]
pub struct ImportOptions {
    /// The folder the BAE project is saved in: footage paths are written
    /// relative to it too (none for an unsaved project).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project_dir: Option<String>,
    /// Open rather than import (File ▸ Open Project on an `.aep`): AE's items
    /// go straight under the root, with no project folder around them, and
    /// AE's project settings are taken ([`ImportPlan::settings`]) instead of
    /// compared. Not an `ae.import` parameter.
    #[serde(skip)]
    pub at_root: bool,
    /// The project has something in it already, though the stage given has not
    /// ([`preview_import`]). Not an `ae.import` parameter.
    #[serde(skip)]
    pub in_use: bool,
}

/// Whether there is nothing in the project yet, its settings aside: an AE
/// project imported into it brings its settings too.
pub fn is_empty_project(stage: &Stage) -> bool {
    let items = stage.children(&PrimPath::root());
    items.iter().all(|p| p.name() == PROJECT_PRIM)
}

/// Effect definitions by matchName (the app's effect registry).
pub type EffectLookup<'a> = &'a dyn Fn(&str) -> Option<EffectDef>;

/// What [`plan_import`] decided: one folder tree to create at `folder`.
#[derive(Clone, Debug)]
pub struct ImportPlan {
    /// The new top-level project folder; the root with
    /// [`ImportOptions::at_root`] (then `tree`'s children go under the root).
    pub folder: PrimPath,
    pub tree: PrimTree,
    pub report: ImportReport,
    /// AE's project settings (`/project` attributes) to take, with
    /// [`ImportOptions::at_root`] or into an empty project
    /// ([`is_empty_project`]).
    pub settings: Vec<(String, Value)>,
    /// How the AE project defines the plug-ins' effects it has, `/project`
    /// attributes ([`set_project`]).
    pub definitions: Vec<(String, Value)>,
}

/// Plans the import of `doc` (read from `file`) into `stage`. Read only.
pub fn plan_import(
    doc: &Interchange,
    file: &Path,
    stage: &Stage,
    effects: EffectLookup<'_>,
    options: &ImportOptions,
) -> Result<ImportPlan, crate::Error> {
    let project_name = doc
        .source
        .as_ref()
        .and_then(|s| s.project_name.clone())
        .filter(|n| !n.is_empty())
        .unwrap_or_else(|| {
            let stem = file
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("AE Project");
            stem.strip_suffix(crate::FILE_SUFFIX)
                .or_else(|| stem.strip_suffix(".json"))
                .unwrap_or(stem)
                .to_owned()
        });
    let root = PrimPath::root();
    let (folder, folder_name) = if options.at_root {
        (root.clone(), String::new())
    } else {
        let mut name = sanitize(&project_name, "ae_project");
        if let Some(tag) = stage.name_tag() {
            name = format!("{name}_{tag}");
        }
        let name = unique_name(&name, |n| root.child(n).is_ok_and(|p| stage.has_prim(&p)));
        (root.child(&name)?, name)
    };
    let mut ctx = Importer {
        doc,
        file,
        psd_layers: HashMap::new(),
        psd: None,
        effects,
        report: ImportReport::new(folder.clone()),
        moved: Vec::new(),
        def_cache: HashMap::new(),
        fraction_text_scale: ae_script_before(&doc.generator, "0.2.1"),
        takes_settings: options.at_root || !options.in_use && is_empty_project(stage),
        settings: Vec::new(),
    };
    let mut top = PrimTree {
        name: folder_name,
        spec: PrimSpec::def(PrimType::FOLDER),
        children: Vec::new(),
    };
    set(&mut top.spec, "name", Value::String(project_name));

    // Where every item goes: AE folders nest by `ae:parentFolder`
    // (`folder` in the spec), comps and footage go into theirs.
    let mut items: Vec<(PrimPath, &PrimTree, &str)> = Vec::new();
    for (container, kind) in [
        ("folders", "folder"),
        ("assets", "asset"),
        ("comps", "comp"),
        // (Of an edit: Premiere's.)
        ("sequences", "sequence"),
    ] {
        if let Some(c) = doc.root(container) {
            let base = root.child(container)?;
            for t in &c.children {
                if let Ok(p) = base.child(&t.name) {
                    items.push((p, t, kind));
                }
            }
        }
    }
    let parent_of: HashMap<PrimPath, PrimPath> = items
        .iter()
        .filter_map(|(p, t, _)| folder_ref(t).map(|f| (p.clone(), f)))
        .filter(|(_, f)| items.iter().any(|(q, _, k)| q == f && *k == "folder"))
        .collect();
    // New path of every item, parents first (folders can nest).
    let mut placed: HashMap<PrimPath, PrimPath> = HashMap::new();
    let mut taken: HashMap<PrimPath, HashSet<String>> = HashMap::new();
    if options.at_root {
        // Under the root: next to what is there, and never the project
        // settings prim's name.
        let names = taken.entry(root.clone()).or_default();
        names.insert(PROJECT_PRIM.to_owned());
        names.extend(stage.children(&root).iter().map(|p| p.name().to_owned()));
    }
    fn place(
        item: &PrimPath,
        parent_of: &HashMap<PrimPath, PrimPath>,
        placed: &mut HashMap<PrimPath, PrimPath>,
        taken: &mut HashMap<PrimPath, HashSet<String>>,
        top: &PrimPath,
        depth: usize,
    ) -> PrimPath {
        if let Some(p) = placed.get(item) {
            return p.clone();
        }
        let parent = match parent_of.get(item) {
            // A cycle in the file: the top folder.
            Some(f) if depth < 64 => place(f, parent_of, placed, taken, top, depth + 1),
            _ => top.clone(),
        };
        let names = taken.entry(parent.clone()).or_default();
        let name = unique_name(&valid(item.name()), |n| names.contains(n));
        names.insert(name.clone());
        let path = parent.child(&name).expect("sanitized names are valid");
        placed.insert(item.clone(), path.clone());
        path
    }
    for (p, _, _) in &items {
        place(p, &parent_of, &mut placed, &mut taken, &folder, 0);
    }
    ctx.moved = placed.iter().map(|(a, b)| (a.clone(), b.clone())).collect();
    // Longest old prefixes first, so a reference resolves to the deepest item.
    ctx.moved
        .cold_sort_by_key(|(from, _)| std::cmp::Reverse(from.depth()));

    // Build each item's new tree and hang it under its new parent.
    let mut built: BTreeMap<PrimPath, PrimTree> = BTreeMap::new();
    let base_dir = file.parent().unwrap_or(Path::new("."));
    let project_dir = options.project_dir.as_deref().map(Path::new);
    // The footage files, many at a time: a disk can be slow, or away.
    let search = crate::relink::ProjectSearch::new(base_dir, project_dir, doc);
    let assets: Vec<_> = items
        .iter()
        .filter(|(_, _, kind)| *kind == "asset")
        .map(|(old, tree, _)| (old, *tree))
        .collect();
    let files = search.find_all(&assets);
    for ((old, tree), file) in assets.iter().zip(&files) {
        let key = tree.spec.attrs.get(bae_model::psd::LayerImage::KEY);
        if let Some(Value::Int(key)) = key.and_then(|a| a.value.as_ref())
            && let Some(file) = file
        {
            use bae_model::psd::LayerKey;
            let id = u32::try_from(*key).map(LayerKey::Id);
            let layer = id.or_else(|_| u32::try_from(!*key).map(LayerKey::Index));
            if let Ok(layer) = layer {
                let at = std::path::PathBuf::from(&file.original);
                ctx.psd_layers.insert((*old).clone(), (at, layer));
            }
        }
    }
    let mut files = files.into_iter();
    for (old, tree, kind) in &items {
        let new = &placed[old];
        let mut t = (*tree).clone();
        t.name = new.name().to_owned();
        t.spec.specifier = Specifier::Def;
        // The hierarchy is structural now.
        t.spec.attrs.remove("folder");
        t.spec.attrs.remove("ae:parentFolder");
        match *kind {
            "comp" => ctx.comp(&mut t),
            "asset" => {
                ctx.rewrite_tree(&mut t, &[], None);
                ctx.report.assets.push(new.clone());
                let report = &mut ctx.report;
                let file = files.next().expect("one for each asset");
                if crate::relink::relink(&mut t, old, doc, file, report) {
                    report.changed_footage.push(new.clone());
                }
                crate::relink::mark_vector_footage(&mut t);
            }
            _ => ctx.rewrite_tree(&mut t, &[], None),
        }
        match *kind {
            "comp" => ctx.report.comps.push(new.clone()),
            "sequence" => ctx.report.sequences.push(new.clone()),
            _ => {}
        }
        built.insert(new.clone(), t);
    }
    // Deepest first: children are complete before their folder is attached.
    let mut paths: Vec<PrimPath> = built.keys().cloned().collect();
    paths.cold_sort_by_key(|p| std::cmp::Reverse(p.depth()));
    for p in paths {
        let t = built.remove(&p).expect("listed");
        let parent = p.parent().expect("items are below the top folder");
        if parent == folder {
            top.children.push(t);
        } else if let Some(pt) = built.get_mut(&parent) {
            pt.children.push(t);
        }
    }
    // AE's project panel order: folders first, then by name.
    sort_items(&mut top);

    ctx.exporter_report();
    let mut definitions = Vec::new();
    if let Some(project) = doc.root("project") {
        ctx.project_settings(project, stage);
        let kept = project
            .spec
            .attrs
            .iter()
            .filter(|(k, _)| crate::aep::is_kept(k));
        definitions.extend(kept.filter_map(|(k, a)| Some((k.to_string(), a.value.clone()?))));
    }
    ctx.report.sort();
    Ok(ImportPlan {
        folder,
        tree: top,
        report: ctx.report,
        settings: ctx.settings,
        definitions,
    })
}

/// Take `settings` for the project, and the `definitions` of plug-ins'
/// effects it does not have yet.
pub(crate) fn set_project(
    tx: &mut bae_model::Transaction<'_>,
    settings: Vec<(String, Value)>,
    definitions: Vec<(String, Value)>,
) -> bae_model::Result<()> {
    let project = PrimPath::root().child(PROJECT_PRIM)?;
    let here = tx.stage().prim(&project);
    let known = |attr: &str| here.as_ref().is_some_and(|p| p.value(attr).is_some());
    let definitions = definitions.into_iter().filter(|(attr, _)| !known(attr));
    let values: Vec<_> = settings.into_iter().chain(definitions).collect();
    if values.is_empty() {
        return Ok(());
    }
    if here.is_none() {
        tx.apply(Op::CreatePrim {
            path: project.clone(),
            specifier: Specifier::Def,
            prim_type: Some(PrimType::PROJECT),
            index: None,
        })?;
    }
    // (It can be in another sublayer than the edit target.)
    tx.ensure_spec(&project)?;
    for (attr, value) in values {
        tx.apply(Op::SetValue {
            path: project.clone(),
            attr,
            value: Some(value),
        })?;
    }
    Ok(())
}

/// The project settings prim (`bae_motion::project_settings::PROJECT`).
const PROJECT_PRIM: &str = "project";

/// File ▸ Open Project on an After Effects project: reads `file` and puts
/// its items straight under the root of `stage` (normally a new project)
/// with AE's project settings, as no undo step. Returns what did not map and
/// what is missing (footage, effects), for the report.
pub fn open_project_into(
    file: &Path,
    stage: &mut Stage,
    effects: EffectLookup<'_>,
) -> Result<ImportReport, crate::Error> {
    let doc = crate::read_project(file)?;
    open_document_into(&doc, file, stage, effects)
}

/// Open an already decoded project so the caller can retain the same source
/// bytes for incremental saves without a second read of a changing file.
pub fn open_document_into(
    doc: &Interchange,
    file: &Path,
    stage: &mut Stage,
    effects: EffectLookup<'_>,
) -> Result<ImportReport, crate::Error> {
    let options = ImportOptions {
        at_root: true,
        ..ImportOptions::default()
    };
    let ImportPlan {
        tree,
        report,
        settings,
        definitions,
        ..
    } = plan_import(doc, file, stage, effects, &options)?;
    let root = PrimPath::root();
    stage.transact(
        &bae_model::AuthorId::system(),
        "Open Project",
        |tx| -> Result<(), crate::Error> {
            for item in tree.children {
                let path = root.child(&item.name)?;
                tx.apply(Op::RestorePrim {
                    path,
                    tree: item,
                    index: None,
                })?;
            }
            set_project(tx, settings, definitions)?;
            Ok(())
        },
    )?;
    stage.clear_undo();
    Ok(report)
}

/// A layer attribute an import does not write: a static value equal to the
/// schema default, other than the ones that say what the layer is and when.
fn is_unset_default(prim_type: &PrimType, name: &str, a: &AttrSpec) -> bool {
    const ALWAYS: &[&str] = &[
        "kind",
        "name",
        "label",
        "ae_id",
        "source",
        "in_point",
        "out_point",
        "start_time",
    ];
    a.keyframes.is_empty()
        && a.expression.is_none()
        && a.value.is_some()
        && !ALWAYS.contains(&name)
        && schema::attr_def(prim_type, name).and_then(|d| d.default.to_value()) == a.value
}

fn sort_items(t: &mut PrimTree) {
    let is_folder = |c: &PrimTree| c.spec.prim_type.as_ref() == Some(&PrimType::FOLDER);
    let label = |c: &PrimTree| {
        c.spec
            .attrs
            .get("name")
            .and_then(|s| s.value.as_ref())
            .and_then(Value::as_str)
            .unwrap_or(&c.name)
            .to_lowercase()
    };
    t.children.cold_sort_by_key(|c| (!is_folder(c), label(c)));
    for c in &mut t.children {
        if is_folder(c) {
            sort_items(c);
        }
    }
}

/// The folder an item is in (`folder`, or `ae:parentFolder` as AE writes it).
fn folder_ref(t: &PrimTree) -> Option<PrimPath> {
    ["folder", "ae:parentFolder"].iter().find_map(|a| {
        t.spec
            .attrs
            .get(a)
            .and_then(|s| s.value.as_ref())
            .and_then(Value::as_prim_ref)
            .cloned()
    })
}

fn set(spec: &mut PrimSpec, attr: &str, value: Value) {
    spec.attrs
        .insert(attr.to_owned().into(), AttrSpec::with_value(value));
}

/// A valid prim name from `name` (the exporter's rules: letters, digits,
/// `_` and `-`, no leading `-`).
pub fn sanitize(name: &str, fallback: &str) -> String {
    let mut out = String::new();
    for c in name.chars() {
        if c.is_alphanumeric() || c == '_' || c == '-' {
            out.push(c);
        } else if !out.ends_with('_') {
            out.push('_');
        }
    }
    let trimmed = out.trim_matches('_');
    let mut s = if trimmed.is_empty() {
        fallback.to_owned()
    } else {
        trimmed.to_owned()
    };
    if s.starts_with('-') {
        s = format!("{fallback}_{s}");
    }
    if bae_model::validate_name(&s).is_err() {
        s = fallback.to_owned();
    }
    s
}

/// The name of a path as the file has it, unless it cannot be one.
fn valid(name: &str) -> String {
    match bae_model::validate_name(name) {
        Ok(()) => name.to_owned(),
        Err(_) => sanitize(name, "item"),
    }
}

pub(crate) fn unique_name(base: &str, taken: impl Fn(&str) -> bool) -> String {
    if !taken(base) {
        return base.to_owned();
    }
    (2..)
        .map(|i| format!("{base}_{i}"))
        .find(|n| !taken(n))
        .expect("unbounded")
}

/// Times of one layer: key times in the file are comp times.
#[derive(Clone, Copy)]
struct LayerClock {
    ae: FrameRate,
    bae: FrameRate,
    start: Time,
    stretch: f64,
}

impl LayerClock {
    fn key(&self, comp: Time) -> Time {
        comp_to_layer(
            import_time(comp, self.ae, self.bae),
            self.start,
            self.stretch,
        )
    }
}

struct Importer<'a> {
    doc: &'a Interchange,
    /// The file it is from.
    file: &'a Path,
    /// The footage items that are a layer of a PSD: its file here, and which.
    psd_layers: HashMap<PrimPath, (std::path::PathBuf, bae_model::psd::LayerKey)>,
    /// The last PSD looked into (`None`: it cannot be read).
    psd: Option<(std::path::PathBuf, Option<bae_interop_psd::format::PsdFile>)>,
    effects: EffectLookup<'a>,
    report: ImportReport,
    /// Old item path → new path.
    moved: Vec<(PrimPath, PrimPath)>,
    def_cache: HashMap<String, Option<EffectDef>>,
    /// The file is from an AE export script before 0.2.1, which wrote text
    /// scales as AE's fractions.
    fraction_text_scale: bool,
    /// AE's project settings are taken: opening, or into an empty project.
    takes_settings: bool,
    settings: Vec<(String, Value)>,
}

/// Whether `g` is the AE export script before `version` ("a.b.c").
fn ae_script_before(g: &crate::format::Generator, version: &str) -> bool {
    let parts = |v: &str| -> Vec<u32> { v.split('.').map(|p| p.parse().unwrap_or(0)).collect() };
    g.name == "bae-ae-export" && parts(&g.version) < parts(version)
}

/// Text scales in AE's fractions → percent (files from old export scripts;
/// a scale the file leaves out is BAE's default 100 already).
fn percent_text_scale(a: &mut AttrSpec) {
    let values = a
        .value
        .iter_mut()
        .chain(a.keyframes.values_mut().map(|k| &mut k.value));
    for v in values {
        if let Value::TextDocument(d) = v {
            let styles =
                std::iter::once(&mut d.style).chain(d.runs.iter_mut().map(|r| &mut r.style));
            for s in styles {
                for v in [&mut s.horizontal_scale, &mut s.vertical_scale] {
                    if *v != 100.0 {
                        *v *= 100.0;
                    }
                }
            }
        }
    }
}

/// Comp settings that are comp times.
const COMP_TIMES: &[&str] = &[
    "duration",
    "display_start_time",
    "work_area_start",
    "work_area_duration",
];
/// Layer settings that are comp times.
const LAYER_TIMES: &[&str] = &["start_time", "in_point", "out_point"];

impl Importer<'_> {
    fn comp(&mut self, t: &mut PrimTree) {
        let ae = match t
            .spec
            .attrs
            .get("frame_rate")
            .and_then(|s| s.value.as_ref())
        {
            Some(Value::FrameRate(r)) => *r,
            Some(Value::Float(f)) if *f > 0.0 => FrameRate::from_fps(*f),
            _ => FrameRate::FPS_30,
        };
        let bae = bae_rate(ae);
        if ae != bae {
            set(&mut t.spec, "frame_rate", Value::FrameRate(bae));
        }
        for attr in COMP_TIMES {
            convert_time(&mut t.spec, attr, |v| import_time(v, ae, bae));
        }
        let comp_name = display_name(t);
        let crumbs = vec![comp_name];
        // The comp's own attributes and markers: comp time.
        self.rewrite_attrs(&mut t.spec, "Comp", &crumbs, None);
        for c in &mut t.children {
            for item in &mut c.children {
                item.name = valid(&item.name);
            }
            dedupe_names(&mut c.children);
            match c.name.as_str() {
                "layers" => {
                    for layer in &mut c.children {
                        self.layer(layer, ae, bae, &crumbs);
                    }
                }
                "markers" => {
                    for m in &mut c.children {
                        convert_time(&mut m.spec, "time", |v| import_time(v, ae, bae));
                        convert_time(&mut m.spec, "duration", |v| import_time(v, ae, bae));
                        self.rewrite_tree(m, &crumbs, None);
                    }
                }
                _ => self.rewrite_tree(c, &crumbs, None),
            }
        }
        self.report.counts.comps += 1;
    }

    /// What AE takes from a PSD for the styles of a layer that shows a layer of it:
    /// the pattern, a stroke's gradient and Blend If are not in its project.
    fn styles_of_psd(&mut self, layer: &PrimTree, styles: &mut PrimTree) {
        use bae_model::layer_styles as ids;
        let on = |id: u32| styles.spec.attrs.contains_key(&param_attr(id));
        let group = |token: &str| ids::group(token).is_some_and(|g| on(g.enabled));
        let source = layer.spec.attrs.get("source");
        let Some(Value::PrimRef(source)) = source.and_then(|a| a.value.as_ref()) else {
            return;
        };
        let Some((path, key)) = self.psd_layers.get(source).cloned() else {
            return;
        };
        if self.psd.as_ref().is_none_or(|(p, _)| *p != path) {
            let file = std::fs::read(&path).ok();
            let file = file.and_then(|b| bae_interop_psd::format::PsdFile::from_bytes(&b).ok());
            self.psd = Some((path, file));
        }
        let Some((_, Some(file))) = &self.psd else {
            return;
        };
        let of_file = bae_interop_psd::import::styles(file, key);
        let pattern = group("patternFill").then_some(ids::PATTERN_TILE);
        let stroke = group("frameFX").then_some(ids::STROKE_GRADIENT);
        let wanted = pattern.into_iter().chain(stroke);
        for id in wanted.chain([ids::SOURCE_BLEND_RANGES]) {
            if let Some(v) = of_file.get(&id) {
                let v = AttrSpec::with_value(v.clone());
                styles.spec.attrs.insert(param_attr(id).into(), v);
            }
        }
    }

    fn layer(&mut self, t: &mut PrimTree, ae: FrameRate, bae: FrameRate, crumbs: &[String]) {
        // AE's layer styles become BAE's own (timed with the layer below, as
        // its effects are).
        if let Some(mut styles) = crate::ae_styles::take_over(&mut t.spec.attrs) {
            self.styles_of_psd(t, &mut styles);
            t.children
                .retain(|c| c.name != bae_model::layer_styles::PRIM);
            t.children.push(styles);
        }
        for attr in LAYER_TIMES {
            convert_time(&mut t.spec, attr, |v| import_time(v, ae, bae));
        }
        let start = t
            .spec
            .attrs
            .get("start_time")
            .and_then(|s| s.value.as_ref())
            .and_then(as_time)
            .unwrap_or(Time::ZERO);
        let stretch = t
            .spec
            .attrs
            .get("stretch")
            .and_then(|s| s.value.as_ref())
            .and_then(Value::as_f64)
            .unwrap_or(100.0);
        let clock = LayerClock {
            ae,
            bae,
            start,
            stretch,
        };
        let mut crumbs = crumbs.to_vec();
        crumbs.push(display_name(t));
        // Layer markers: their time is a key time too.
        if let Some(markers) = t.children.iter_mut().find(|c| c.name == "markers") {
            for m in &mut markers.children {
                convert_time(&mut m.spec, "time", |v| clock.key(v));
                let scale = 100.0 / if stretch == 0.0 { 100.0 } else { stretch.abs() };
                convert_time(&mut m.spec, "duration", |v| {
                    Time((import_time(v, ae, bae).0 as f64 * scale).round() as i64)
                });
            }
        }
        // When paint strokes show: layer times.
        for effect in t
            .children
            .iter_mut()
            .filter(|c| c.name == "effects")
            .flat_map(|c| &mut c.children)
        {
            for stroke in &mut effect.children {
                if stroke.spec.prim_type.as_ref() == Some(&PrimType::PAINT_STROKE) {
                    for attr in ["in_point", "out_point"] {
                        convert_time(&mut stroke.spec, attr, |v| import_time(v, ae, bae));
                    }
                }
            }
        }
        self.report.counts.layers += 1;
        self.rewrite_tree(t, &crumbs[..crumbs.len() - 1], Some(&clock));
    }

    /// Rewrites a prim and its descendants: attributes, key times (under a
    /// layer), references.
    fn rewrite_tree(&mut self, t: &mut PrimTree, crumbs: &[String], clock: Option<&LayerClock>) {
        let ty = t
            .spec
            .prim_type
            .as_ref()
            .map(|p| p.as_str().to_owned())
            .unwrap_or_default();
        let mut crumbs = crumbs.to_vec();
        if !ty.is_empty() && ty != "Comp" {
            crumbs.push(display_name(t));
        }
        if !ty.is_empty() {
            self.rewrite_attrs(&mut t.spec, &ty, &crumbs, clock);
        }
        // The interchange groups an animator's selectors as AE does; in BAE
        // they are the animator's own children (docs/spec/data-model.md), the
        // ones the renderer, expressions and the Timeline read.
        if ty == "TextAnimator"
            && let Some(i) = t.children.iter().position(|c| c.name == "selectors")
        {
            let group = t.children.remove(i);
            t.children.extend(group.children);
        }
        for c in &mut t.children {
            c.name = valid(&c.name);
            self.rewrite_tree(c, &crumbs, clock);
        }
        dedupe_names(&mut t.children);
    }

    fn rewrite_attrs(
        &mut self,
        spec: &mut PrimSpec,
        ty: &str,
        crumbs: &[String],
        clock: Option<&LayerClock>,
    ) {
        let mut attrs = std::mem::take(&mut spec.attrs);
        let prim_type = PrimType::new(ty.to_owned());
        let effect = (ty == "Effect")
            .then(|| {
                attrs
                    .get("match_name")
                    .and_then(|s| s.value.as_ref())
                    .and_then(Value::as_str)
                    .map(str::to_owned)
            })
            .flatten();
        let def = effect.as_ref().and_then(|m| self.effect_def_of(m, &attrs));
        if let Some((m, def)) = effect.as_ref().zip(def.as_ref()) {
            for profile in crate::aep::profiles::show(m, &mut attrs, def) {
                self.report.add(
                    EntryKind::Property,
                    crumbs,
                    &format!("{} ▸ {profile}", def.name),
                    "color profile BAE does not have: the project's working space is used",
                );
            }
        }
        if let Some(m) = &effect {
            crate::aep::arbitrary_map::show(m, &mut attrs);
            self.report.counts.effects += 1;
            if def.is_none() && bae_model::effect::left_out(m).is_none() {
                self.report.add(
                    EntryKind::Effect,
                    crumbs,
                    m,
                    "not available in BAE: kept as a placeholder with its settings",
                );
            }
        }
        // Essential Graphics: what a published property and a pre-comp
        // layer's values for it name, in the file's words.
        let source = attrs
            .get("source")
            .and_then(|s| s.value.as_ref())
            .and_then(|v| match v {
                Value::PrimRef(p) => Some(p.as_str().to_owned()),
                _ => None,
            });
        // Of a layer style: AE has it on the layer, BAE on the prim of the
        // layer's styles.
        let style = attrs.get("target_attr").and_then(|a| a.value.as_ref());
        let style = style
            .and_then(Value::as_str)
            .filter(|_| ty == "EssentialProperty")
            .and_then(crate::ae_styles::field_of);
        let published_target = (ty == "EssentialProperty")
            .then(|| self.essential_target(&attrs))
            .flatten();
        let kind = (ty == "Layer")
            .then(|| {
                attrs
                    .get("kind")?
                    .value
                    .as_ref()?
                    .as_str()
                    .map(str::to_owned)
            })
            .flatten();
        let mut out = bae_model::AttrMap::new();
        for (name, mut a) in attrs {
            if let Some(f) = style
                && name == "target_attr"
            {
                let attr = Value::String(bae_model::effect::param_attr(f.id));
                out.insert(name.clone(), AttrSpec::with_value(attr));
                continue;
            }
            // A published property's attribute: BAE's name for it.
            if name == "target_attr"
                && let Some((target_ty, target_def)) = &published_target
                && let Some(Value::String(ae)) = &a.value
            {
                let target_type = PrimType::new(target_ty.clone());
                let (bae, _) = self.map_attr(
                    ae.clone(),
                    AttrSpec::default(),
                    target_ty,
                    &target_type,
                    target_def.as_ref(),
                    crumbs,
                );
                out.insert(name.clone(), AttrSpec::with_value(Value::String(bae)));
                continue;
            }
            // References follow the items.
            self.remap_refs(&mut a);
            if style.is_some()
                && name == "target"
                && let Some(Value::PrimRef(layer)) = &a.value
                && let Ok(styles) = layer.child(bae_model::layer_styles::PRIM)
            {
                a.value = Some(Value::PrimRef(styles));
            }
            if self.fraction_text_scale {
                percent_text_scale(&mut a);
            }
            if let Some(clock) = clock {
                retime(&mut a, clock);
            }
            self.report.counts.keyframes += a.keyframes.len();
            if a.expression.is_some() {
                self.report.counts.expressions += 1;
            }
            // A pre-comp layer's value for a published property: converted
            // as that property is.
            if let Some(entry) = name.strip_prefix(bae_model::essential::OVERRIDE_PREFIX)
                && let Some((target_ty, ae, target_def)) = source
                    .as_deref()
                    .and_then(|comp| self.essential_entry(comp, entry))
            {
                if let Some(f) = crate::ae_styles::field_of(&ae) {
                    crate::ae_styles::retype(f, &mut a);
                    out.insert(name.clone(), a);
                    continue;
                }
                let target_type = PrimType::new(target_ty.clone());
                let (_, a) =
                    self.map_attr(ae, a, &target_ty, &target_type, target_def.as_ref(), crumbs);
                out.insert(name.clone(), a);
                continue;
            }
            let (name, a) =
                self.map_attr(name.to_string(), a, ty, &prim_type, def.as_ref(), crumbs);
            out.insert(name.into(), a);
        }
        // AE keeps a camera's or light's Point of Interest where other layers
        // keep the anchor point.
        if matches!(kind.as_deref(), Some("camera" | "light"))
            && let Some(a) = out.remove("transform:anchor_point")
        {
            out.insert("transform:point_of_interest".into(), a);
        }
        // A camera aimed at its point of interest is a two-node camera.
        if kind.as_deref() == Some("camera")
            && let Some(orient) = out.get("auto_orient").and_then(|a| a.value.as_ref())
        {
            let two_node = orient.as_str() == Some("towards_point_of_interest");
            let ty = if two_node { "two_node" } else { "one_node" };
            out.insert(
                "camera:type".into(),
                AttrSpec::with_value(Value::Enum(ty.into())),
            );
        }
        if ty == "ShapeOperator" {
            mapping::shape_operator(&mut out);
        }
        if effect.as_deref() == Some(crate::aep::lumetri::EFFECT)
            && let Some(def) = &def
        {
            for lut in crate::aep::lumetri::choose_luts(&mut out, def, self.file) {
                self.report.add(
                    EntryKind::Property,
                    crumbs,
                    &format!("{} ▸ {lut}", def.name),
                    "BAE does not come with this LUT: load its file in the effect to see it (kept for AE)",
                );
            }
        }
        if ty == "TextSelector" {
            if let Some(kind) = mapping::selector_type(&out) {
                out.insert("selector_type".into(), kind);
            }
            mapping::index_range(&mut out);
        }
        // AE writes every property of a layer; BAE leaves the ones at their
        // default unset (as `layer.create` does), and reading an unset
        // attribute gives the schema default. Three quarters of an import's
        // attributes, each a Loro map and two operations to write.
        if prim_type == PrimType::LAYER {
            let orient = out.get("auto_orient").cloned();
            out.retain(|name, a| !is_unset_default(&prim_type, name, a));
            // A light AE has turned off its point of interest: not what a new one does.
            let said = |a: &str| out.get(a)?.value.as_ref()?.as_str();
            let orient = orient.filter(|own| {
                let own = own.value.as_ref().and_then(Value::as_str);
                own.is_some_and(|own| own != bae_model::schema::auto_orient(said))
            });
            out.extend(orient.map(|own| ("auto_orient".to_owned(), own)));
        }
        spec.attrs = out;
    }

    /// A published property's target prim type and (for an effect) its
    /// definition, from the file.
    fn essential_target(
        &mut self,
        attrs: &bae_model::AttrMap,
    ) -> Option<(String, Option<EffectDef>)> {
        let Some(Value::PrimRef(target)) = attrs.get("target").and_then(|a| a.value.as_ref())
        else {
            return None;
        };
        let doc = self.doc;
        let t = find_prim(&doc.prims, target.as_str())?;
        let ty = t.spec.prim_type.as_ref()?.as_str().to_owned();
        let def = t
            .spec
            .attrs
            .get("match_name")
            .and_then(|a| a.value.as_ref())
            .and_then(Value::as_str)
            .filter(|_| ty == "Effect")
            .map(str::to_owned)
            .and_then(|m| self.effect_def_of(&m, &t.spec.attrs));
        Some((ty, def))
    }

    /// The published property `entry` of the comp at `comp` (file paths):
    /// its target's prim type, the attribute in the file's words, the
    /// effect definition.
    fn essential_entry(
        &mut self,
        comp: &str,
        entry: &str,
    ) -> Option<(String, String, Option<EffectDef>)> {
        let doc = self.doc;
        let e = find_prim(&doc.prims, &format!("{comp}/essential"))?
            .children
            .iter()
            .find(|e| e.name == entry)?;
        let Some(Value::String(ae)) = e
            .spec
            .attrs
            .get("target_attr")
            .and_then(|a| a.value.as_ref())
        else {
            return None;
        };
        let (ty, def) = self.essential_target(&e.spec.attrs)?;
        Some((ty, ae.clone(), def))
    }

    /// One attribute's BAE name and value.
    fn map_attr(
        &mut self,
        name: String,
        a: AttrSpec,
        ty: &str,
        prim_type: &PrimType,
        def: Option<&EffectDef>,
        crumbs: &[String],
    ) -> (String, AttrSpec) {
        if let Some(def) = def
            && let Some(id) = param_id(&name)
        {
            return (name.clone(), self.effect_param(def, id, &name, a, crumbs));
        }
        // AE's Constrain Proportions chain off (Scale, Size).
        if let Some(m) = name
            .strip_suffix(crate::aep::UNLINKED)
            .and_then(names::decode)
            .and_then(|path| mapping::property(ty, &path))
        {
            return (format!("{}_unlinked", m.attr), a);
        }
        if let Some(m) = mapping::setting(ty, &name) {
            if let Some(v) = a.value.as_ref().and_then(|v| m.import(v)) {
                return (m.attr.to_owned(), AttrSpec::with_value(v));
            }
            return (name, a);
        }
        let Some(path) = names::decode(&name) else {
            return (name, a);
        };
        let Some(m) = mapping::property(ty, &path) else {
            if let Some(what) = unused_setting(ty, &path, &a) {
                self.report
                    .add(EntryKind::Property, crumbs, &match_path(&path), what);
            } else if is_authored(&a) && !quiet(&path) && !mapping::is_index_range(ty, &path) {
                self.report.add(
                    EntryKind::Property,
                    crumbs,
                    &match_path(&path),
                    "animated in AE; kept, but BAE does not use it yet",
                );
            }
            return (name, a);
        };
        match convert(&a, m) {
            Some(b)
                if schema::attr_def(prim_type, m.attr).is_none()
                    || b.value.as_ref().is_none_or(|v| {
                        schema::check_value(&PrimPath::root(), Some(prim_type), m.attr, v).is_ok()
                    }) =>
            {
                if a.keyframes.len() > 1 && b.keyframes.is_empty() && !keeps_keyframes(m) {
                    self.report.add(
                        EntryKind::Property,
                        crumbs,
                        &match_path(&path),
                        "keyframes dropped: BAE cannot animate this setting (the first value is used)",
                    );
                }
                (m.attr.to_owned(), b)
            }
            _ => {
                self.report.add(
                    EntryKind::Property,
                    crumbs,
                    &match_path(&path),
                    "value BAE does not support; kept as AE data",
                );
                (name, a)
            }
        }
    }

    /// An effect instance's definition: BAE's, else the one it carries (a
    /// pseudo effect's, from the file).
    fn effect_def_of(&mut self, match_name: &str, attrs: &bae_model::AttrMap) -> Option<EffectDef> {
        self.effect_def(match_name).or_else(|| {
            let def = carried_definition(attrs).filter(|d| d.match_name == match_name)?;
            self.def_cache
                .insert(match_name.to_owned(), Some(def.clone()));
            Some(def)
        })
    }

    fn effect_def(&mut self, match_name: &str) -> Option<EffectDef> {
        if let Some(d) = self.def_cache.get(match_name) {
            return d.clone();
        }
        let d = (self.effects)(match_name);
        self.def_cache.insert(match_name.to_owned(), d.clone());
        d
    }

    fn effect_param(
        &mut self,
        def: &EffectDef,
        id: u32,
        name: &str,
        mut a: AttrSpec,
        crumbs: &[String],
    ) -> AttrSpec {
        let Some(p) = def.param(id) else {
            return a;
        };
        let convert = |v: &Value| param_value(&p.kind, v);
        let mut ok = true;
        if let Some(v) = a.value.as_mut() {
            match convert(v) {
                Some(n) => *v = n,
                None => ok = false,
            }
        }
        for k in a.keyframes.values_mut() {
            match convert(&k.value) {
                Some(n) => k.value = n,
                None => ok = false,
            }
        }
        if !ok {
            self.report.add(
                EntryKind::Property,
                crumbs,
                &format!("{} ▸ {}", def.name, p.name),
                &format!("{name}: value of another type than BAE's; kept as is"),
            );
        }
        a
    }

    fn remap_refs(&self, a: &mut AttrSpec) {
        let fix = |v: &mut Value| {
            if let Value::PrimRef(p) | Value::AssetRef(p) = v {
                if let Some(n) = self.remap(p) {
                    *p = n;
                }
                if let Some(n) = out_of_selectors_group(p) {
                    *p = n;
                }
            }
        };
        if let Some(v) = a.value.as_mut() {
            fix(v);
        }
        for k in a.keyframes.values_mut() {
            fix(&mut k.value);
        }
    }

    fn remap(&self, p: &PrimPath) -> Option<PrimPath> {
        self.moved
            .iter()
            .find_map(|(from, to)| p.reparent(from, to))
    }

    /// The exporter's own report: what AE could not hand over.
    fn exporter_report(&mut self) {
        let doc = self.doc;
        for (items, unsupported) in [
            (&doc.report.unsupported, true),
            (&doc.report.warnings, false),
        ] {
            for item in items {
                let location = item
                    .path
                    .as_deref()
                    .map(|p| display_location(doc, p))
                    .unwrap_or_default();
                let what = item
                    .match_name
                    .clone()
                    .or_else(|| {
                        item.attr
                            .as_deref()
                            .and_then(names::decode)
                            .map(|p| match_path(&p))
                    })
                    .unwrap_or_default();
                let kind = if item.code == "missing_footage" {
                    EntryKind::Footage
                } else {
                    EntryKind::Export
                };
                self.report.push(
                    kind,
                    location,
                    what,
                    export_message(&item.code, unsupported, item.message.as_deref()),
                );
            }
        }
    }

    /// AE project settings are not applied to a project with something in it (as
    /// when AE imports a project); differences are reported.
    fn project_settings(&mut self, project: &PrimTree, stage: &Stage) {
        let value = |attr: &str| project.spec.attrs.get(attr).and_then(|s| s.value.clone());
        // What an `.aep` read here does not say is as AE sets it at first; the
        // export script may not know of it.
        let whole = self.doc.generator.name == crate::aep::GENERATOR;
        let here = stage.prim(&PrimPath::new("/project").expect("valid"));
        let ours = |attr: &str| here.as_ref().and_then(|v| v.value(attr).cloned());
        if self.takes_settings {
            for attr in COMPARED_SETTINGS {
                let first = || ours(attr).filter(|_| whole).and_then(|_| usual(attr));
                if let Some(theirs) = value(attr).or_else(first) {
                    self.settings.push(((*attr).to_owned(), theirs));
                }
            }
            for (attr, a) in &project.spec.attrs {
                if let Some(theirs) = a.value.clone().filter(|_| {
                    crate::aep::is_kept_setting(attr) && !COMPARED_SETTINGS.contains(&&**attr)
                }) {
                    self.settings.push((attr.to_string(), theirs));
                }
            }
            return;
        }
        for attr in COMPARED_SETTINGS {
            let first = || usual(attr).filter(|_| whole);
            let Some(theirs) = value(attr).or_else(first) else {
                continue;
            };
            let ours = ours(attr).or_else(|| usual(attr));
            let none = |v: &Value| *attr == "working_space" && is_empty_str(v);
            if ours.as_ref() == Some(&theirs) || none(&theirs) && ours.as_ref().is_none_or(none) {
                continue;
            }
            let shown = |v: &Value| if none(v) { "none".to_owned() } else { show(v) };
            self.report.push(
                EntryKind::Setting,
                String::new(),
                match *attr {
                    GAMMA => "working_gamma",
                    attr => attr,
                }
                .to_owned(),
                format!(
                    "the AE project uses {}; this project keeps {}",
                    shown(&theirs),
                    ours.as_ref().map_or("the default".into(), shown)
                ),
            );
        }
    }
}

/// A project setting as AE has it in a new project.
fn usual(attr: &str) -> Option<Value> {
    match attr {
        GAMMA => Some(Value::Float(2.4)),
        _ => schema::attr_def(&PrimType::PROJECT, attr).and_then(|d| d.default.to_value()),
    }
}

/// AE's "None" working space is BAE's empty one.
/// The prim at `path` in the file's tree.
fn find_prim<'d>(prims: &'d [PrimTree], path: &str) -> Option<&'d PrimTree> {
    let mut level = prims;
    let mut found = None;
    for segment in path.split('/').filter(|s| !s.is_empty()) {
        let t = level.iter().find(|t| t.name == segment)?;
        level = &t.children;
        found = Some(t);
    }
    found
}

fn is_empty_str(v: &Value) -> bool {
    v.as_str().is_some_and(|s| s.is_empty() || s == "None")
}

/// "Comp ▸ Layer ▸ Effect" for a prim path of the file: the display names of
/// the typed prims along it.
fn display_location(doc: &Interchange, path: &str) -> String {
    let mut names = Vec::new();
    let mut level: &[PrimTree] = &doc.prims;
    for segment in path.split('/').filter(|s| !s.is_empty()) {
        let Some(t) = level.iter().find(|t| t.name == segment) else {
            break;
        };
        if t.spec.prim_type.is_some() {
            names.push(display_name(t));
        }
        level = &t.children;
    }
    if names.is_empty() {
        path.to_owned()
    } else {
        names.join(" ▸ ")
    }
}

fn show(v: &Value) -> String {
    match v {
        Value::String(s) | Value::Enum(s) => s.clone(),
        Value::Bool(b) => b.to_string(),
        Value::Float(n) => n.to_string(),
        other => format!("{other:?}"),
    }
}

fn export_message(code: &str, unsupported: bool, message: Option<&str>) -> String {
    // What the .aep reader could not read says so itself.
    if code == "aep_not_read" {
        return message.unwrap_or("not read from the .aep file").to_owned();
    }
    let what = match code {
        "gradient_colors" => "gradient colors could not be read in AE (BAE uses its default)",
        "custom_value" => "AE does not let scripts read this value (curves, levels…)",
        "attr_name_too_long" => "property path too long to export",
        "expression_error" => "the expression had an error in AE",
        "missing_footage" => "the footage was missing in AE",
        "collect_failed" => "collecting the file failed in AE",
        "read_error" => "AE could not read this property",
        "non_finite" => "AE reported an invalid number (written as 0)",
        "unknown_enum" => "an AE setting BAE does not know",
        "unknown_value_type" => "a value type AE does not document",
        other => {
            return format!(
                "{}{}",
                if unsupported { "not exported: " } else { "" },
                message.map_or_else(|| other.to_owned(), str::to_owned)
            );
        }
    };
    match message {
        Some(m) if !m.is_empty() && code == "expression_error" => format!("{what}: {m}"),
        _ => what.to_owned(),
    }
}

/// The AE matchName path, readable.
fn match_path(path: &[names::Segment]) -> String {
    path.iter()
        .map(|s| s.match_name.as_str())
        .collect::<Vec<_>>()
        .join(" ▸ ")
}

/// AE groups listed for every layer whatever is used: not worth a report line.
fn quiet(path: &[names::Segment]) -> bool {
    path.first().is_some_and(|s| {
        matches!(
            s.match_name.as_str(),
            "ADBE Effect Built In Params" | "ADBE Layer Styles" | "ADBE Plane Options Group"
        )
    })
}

/// A static setting BAE does not render yet but that changes the picture in
/// AE: worth a report line although it is not animated.
fn unused_setting(ty: &str, path: &[names::Segment], a: &AttrSpec) -> Option<&'static str> {
    let last = path.last()?.match_name.as_str();
    match (ty, last) {
        ("TextAnimator", m) if !m.starts_with("ADBE 3DText") => {
            let default = match m {
                "ADBE Text Fill Opacity" | "ADBE Text Stroke Opacity" => 100.0,
                "ADBE Text Character Range" => 1.0,
                "ADBE Text Line Anchor" => 50.0,
                _ => 0.0,
            };
            let changed = match a.value.as_ref()? {
                Value::Float(f) => (*f - default).abs() > 1e-9,
                Value::Vec2(v) => v.iter().any(|x| x.abs() > 1e-9),
                Value::Vec3(v) => v.iter().any(|x| x.abs() > 1e-9),
                _ => false,
            };
            changed.then_some("text animator property BAE does not apply yet: kept as AE data")
        }
        _ => None,
    }
}

/// A reference to a text selector in its animator's `selectors` group (the
/// interchange groups them as AE does, e.g. an Essential Graphics property
/// published from a selector): in BAE the selectors are the animator's own
/// children (`Importer::rewrite_tree`), so the group is left out.
fn out_of_selectors_group(p: &PrimPath) -> Option<PrimPath> {
    let segments: Vec<&str> = p.segments().collect();
    let at = segments
        .windows(4)
        .position(|w| w[0] == "animators" && w[2] == "selectors")?;
    let mut out = PrimPath::root();
    for (i, s) in segments.iter().enumerate() {
        if i != at + 2 {
            out = out.child(s).ok()?;
        }
    }
    Some(out)
}

pub(crate) fn is_authored(a: &AttrSpec) -> bool {
    !a.keyframes.is_empty() || a.expression.is_some()
}

/// An animator property at AE's value for a property not added to it (the
/// reader's guess for a property without AE's `tdsb` flags).
pub(crate) fn is_animator_default(attr: &str, a: &AttrSpec) -> bool {
    let Some(v) = &a.value else {
        return true;
    };
    let close = |x: &[f64], y: &[f64]| x.iter().zip(y).all(|(a, b)| (a - b).abs() < 1e-9);
    match (attr, v) {
        ("animator:scale", Value::Vec3(s)) => close(s, &[100.0; 3]),
        (
            "animator:opacity" | "animator:fill_opacity" | "animator:stroke_opacity",
            Value::Float(o),
        ) => (*o - 100.0).abs() < 1e-9,
        ("animator:character_range", v) => v.as_str() == Some("preserve_case_digits"),
        ("animator:tracking_type", v) => v.as_str() == Some("before_and_after"),
        ("animator:character_alignment", v) => v.as_str() == Some("left_or_top"),
        ("animator:fill_color" | "animator:stroke_color", Value::Color(c)) => {
            close(c, &[1.0, 0.0, 0.0, 1.0])
        }
        (_, Value::Float(f)) => *f == 0.0,
        (_, Value::Vec2(v)) => close(v, &[0.0; 2]),
        (_, Value::Vec3(v)) => close(v, &[0.0; 3]),
        _ => false,
    }
}

/// An AE effect parameter value with BAE's type for `kind` (popups and
/// checkboxes are numbers in AE).
pub fn param_value(kind: &ParamKind, v: &Value) -> Option<Value> {
    let want = kind.value_type()?;
    if v.value_type() == want {
        return Some(v.clone());
    }
    let n = v.as_f64();
    Some(match (kind, v) {
        (ParamKind::Checkbox, _) => Value::Bool(n? != 0.0),
        (ParamKind::Popup { .. }, _) | (ParamKind::Slider { integer: true, .. }, _) => {
            Value::Int(n?.round() as i64)
        }
        (ParamKind::Slider { .. } | ParamKind::Angle, Value::Int(i)) => Value::Float(*i as f64),
        (ParamKind::Point, Value::Vec3(p)) => Value::Vec2([p[0], p[1]]),
        (ParamKind::Point3d, Value::Vec2(p)) => Value::Vec3([p[0], p[1], 0.0]),
        (ParamKind::Color, Value::Vec3(c)) => Value::Color([c[0], c[1], c[2], 1.0]),
        // Levels and Hue/Saturation keep their settings as numbers.
        (ParamKind::ArbitraryData, Value::FloatList(_)) => v.clone(),
        _ => return None,
    })
}

/// The definition an effect instance carries (`definition`: a pseudo
/// effect's, as JSON).
pub fn carried_definition(attrs: &bae_model::AttrMap) -> Option<EffectDef> {
    let json = attrs
        .get(bae_model::effect::DEFINITION_ATTR)?
        .value
        .as_ref()?
        .as_str()?;
    serde_json::from_str(json).ok()
}

/// An attribute's value and keyframes through `conv`; `None` when a value
/// does not convert.
/// Whether BAE's attribute keeps the keyframes of AE's property.
pub(crate) fn keeps_keyframes(m: &mapping::PropertyMap) -> bool {
    m.conv.keeps_keyframes()
        || schema::attr_def(&PrimType::new(m.prim), m.attr).is_some_and(|d| d.animatable)
}

pub(crate) fn convert(a: &AttrSpec, m: &mapping::PropertyMap) -> Option<AttrSpec> {
    let conv = m.conv;
    let mut out = AttrSpec {
        value: None,
        keyframes: BTreeMap::new(),
        expression: a.expression.clone(),
    };
    if let Some(v) = &a.value {
        out.value = Some(conv.import(v)?);
    }
    if keeps_keyframes(m) {
        for (t, k) in &a.keyframes {
            out.keyframes.insert(
                *t,
                Keyframe {
                    value: conv.import(&k.value)?,
                    ..k.clone()
                },
            );
        }
    } else if let Some((_, first)) = a.keyframes.iter().next() {
        // A discrete BAE setting: the value at the first key.
        out.value = Some(conv.import(&first.value)?);
        out.expression = None;
    }
    Some(out)
}

/// Key times from comp time (the file) to layer time.
fn retime(a: &mut AttrSpec, clock: &LayerClock) {
    if a.keyframes.is_empty() {
        return;
    }
    let keys = std::mem::take(&mut a.keyframes);
    for (t, k) in keys {
        a.keyframes.insert(clock.key(t), k);
    }
}

fn as_time(v: &Value) -> Option<Time> {
    match v {
        Value::Time(t) => Some(*t),
        Value::Int(i) => Some(Time(*i)),
        _ => None,
    }
}

/// Converts a time setting (`time`, or `int` flicks as v0.1 wrote) in place.
fn convert_time(spec: &mut PrimSpec, attr: &str, f: impl Fn(Time) -> Time) {
    if let Some(a) = spec.attrs.get_mut(attr)
        && let Some(t) = a.value.as_ref().and_then(as_time)
    {
        a.value = Some(Value::Time(f(t)));
    }
}

fn display_name(t: &PrimTree) -> String {
    t.spec
        .attrs
        .get("name")
        .and_then(|s| s.value.as_ref())
        .and_then(Value::as_str)
        .map_or_else(|| t.name.clone(), str::to_owned)
}

/// Sibling names made unique again after sanitizing.
fn dedupe_names(children: &mut [PrimTree]) {
    let mut seen = HashSet::new();
    for c in children.iter_mut() {
        if !seen.insert(c.name.clone()) {
            let name = unique_name(&c.name, |n| seen.contains(n));
            seen.insert(name.clone());
            c.name = name;
        }
    }
}

/// The report an import of `file` gives, without a project to import into
/// (for UIs that show it next to the `ae.import` command running): `project`
/// holds the open project's settings to compare with the AE project's (`None`:
/// there is nothing in it yet, so it takes them).
pub fn preview_import(
    file: &Path,
    effects: EffectLookup<'_>,
    project: Option<&[(String, Value)]>,
) -> Result<ImportReport, crate::Error> {
    let doc = crate::read_project(file)?;
    let mut stage = Stage::new();
    let options = ImportOptions {
        in_use: project.is_some(),
        ..ImportOptions::default()
    };
    if let Some(project) = project.filter(|p| !p.is_empty()) {
        let mut spec = PrimSpec::def(PrimType::PROJECT);
        for (attr, value) in project {
            set(&mut spec, attr, value.clone());
        }
        let author = bae_model::AuthorId::new("user:preview").expect("valid author");
        stage.transact(&author, "preview", |tx| {
            tx.apply(bae_model::Op::RestorePrim {
                path: PrimPath::new("/project").expect("valid"),
                tree: PrimTree {
                    name: "project".into(),
                    spec,
                    children: Vec::new(),
                },
                index: None,
            })
        })?;
    }
    Ok(plan_import(&doc, file, &stage, effects, &options)?.report)
}

/// The project settings an import compares (pass the open project's values to
/// [`preview_import`]).
pub const COMPARED_SETTINGS: &[&str] = &[
    "bit_depth",
    "working_space",
    "linearize",
    "blend_colors_using_gamma_1",
    "expression_engine",
    "time_display",
    GAMMA,
];

/// Which gamma linear light has where there is no working space
/// (`bae_motion::project_settings::GAMMA`).
const GAMMA: &str = "ae:workingGamma";
