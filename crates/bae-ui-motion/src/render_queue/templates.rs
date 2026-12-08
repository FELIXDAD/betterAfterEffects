//! User render and output templates, shared by every Render Queue panel.
use super::*;
use bae_platform::{SettingsFile, VersionedSettings};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::RwLock;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(super) enum Span {
    WorkArea,
    Composition,
    Custom(Time, Time),
}

impl Span {
    pub fn range(&self, comp: &CompInfo) -> (i64, i64) {
        let rate = comp.frame_rate;
        let last = (comp.frame_count() - 1).max(0);
        let (first, end) = match self {
            Self::WorkArea => (
                rate.time_to_frame(comp.work_area.start),
                rate.time_to_frame(comp.work_area.end) - 1,
            ),
            Self::Composition => (0, last),
            Self::Custom(start, end) => (rate.time_to_frame(*start), rate.time_to_frame(*end) - 1),
        };
        let first = first.clamp(0, last);
        (first, end.clamp(first, last))
    }

    pub fn capture(item: &QueueItem, comp: &CompInfo) -> Self {
        for span in [Self::WorkArea, Self::Composition] {
            if (item.start, item.end) == span.range(comp) {
                return span;
            }
        }
        let rate = comp.frame_rate;
        Self::Custom(
            rate.frame_to_time(item.start),
            rate.frame_to_time(item.end + 1),
        )
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Render {
    pub span: Span,
    pub resolution: QueueResolution,
    /// Proxy Use; templates saved before it was stored use none.
    #[serde(default, with = "proxy_use")]
    pub proxy_use: ProxyUse,
}

/// [`ProxyUse`] in template files: `none`, `comps`, `all`, `current`.
mod proxy_use {
    use super::ProxyUse;
    use serde::{Deserialize, Deserializer, Serializer};

    const IDS: [(ProxyUse, &str); 4] = [
        (ProxyUse::None, "none"),
        (ProxyUse::CompsOnly, "comps"),
        (ProxyUse::All, "all"),
        (ProxyUse::Current, "current"),
    ];

    pub fn serialize<S: Serializer>(v: &ProxyUse, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(
            IDS.iter()
                .find(|(p, _)| p == v)
                .map_or("none", |(_, id)| id),
        )
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<ProxyUse, D::Error> {
        let id = String::deserialize(d)?;
        Ok(IDS
            .iter()
            .find(|(_, i)| *i == id)
            .map_or(ProxyUse::None, |(p, _)| *p))
    }
}

impl Render {
    pub fn capture(item: &QueueItem, comp: &CompInfo) -> Self {
        Self {
            span: Span::capture(item, comp),
            resolution: item.resolution,
            proxy_use: item.proxy_use,
        }
    }

    pub fn apply(&self, item: &mut QueueItem, comp: &CompInfo) {
        (item.start, item.end) = self.span.range(comp);
        item.resolution = self.resolution;
        item.proxy_use = self.proxy_use;
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(super) struct Output {
    format: String,
    alpha: bool,
    mbps: f64,
    /// Templates saved before it was stored wrote PCM, like new modules.
    #[serde(default = "pcm_by_default")]
    pub pcm_audio: bool,
    /// Channels: Alpha (with `alpha`).
    #[serde(default)]
    alpha_only: bool,
    /// Bits per channel; older templates: the format's default.
    #[serde(default)]
    bits: Option<u8>,
    /// Color: Straight (Unmatted).
    #[serde(default)]
    straight: bool,
    #[serde(default)]
    compression: Option<String>,
    /// Resize and Crop.
    #[serde(default)]
    geometry: OutputGeometry,
    /// Sound; older templates: the format's default.
    #[serde(default)]
    audio: Option<QueueAudio>,
}

fn pcm_by_default() -> bool {
    true
}

impl Output {
    /// One of AE's templates BAE writes: the format's defaults otherwise.
    pub fn builtin((format, channels, mbps): OmSettings) -> Self {
        Self {
            format: format.name().into(),
            alpha: channels != Channels::Rgb,
            mbps,
            pcm_audio: true,
            alpha_only: channels == Channels::Alpha,
            bits: Some(default_bits(format)),
            straight: false,
            compression: None,
            geometry: OutputGeometry::default(),
            audio: Some(QueueAudio::for_format(format)),
        }
    }

    pub fn capture(module: &QueueOutput) -> Self {
        Self {
            format: module.format.name().into(),
            alpha: module.channels != Channels::Rgb,
            mbps: module.bit_rate_mbps,
            pcm_audio: module.pcm_audio,
            alpha_only: module.channels == Channels::Alpha,
            bits: Some(module.bits),
            straight: module.straight,
            compression: module.compression.clone(),
            geometry: module.geometry.clone(),
            audio: Some(module.audio),
        }
    }

    pub fn settings(&self) -> Option<OmSettings> {
        let format = ExportFormat::parse(&self.format)?;
        let channels = match (self.alpha && supports_alpha(format), self.alpha_only) {
            (false, _) => Channels::Rgb,
            (true, true) => Channels::Alpha,
            (true, false) => Channels::RgbAlpha,
        };
        Some((format, channels, self.mbps))
    }

    /// The template's settings on `module` (its file name stays; frames
    /// are numbered from the comp's again).
    pub fn apply(&self, module: &mut QueueOutput) {
        let Some((format, channels, rate)) = self.settings() else {
            return;
        };
        module.set_format(format);
        module.start_number = None;
        module.channels = channels;
        module.bit_rate_mbps = rate;
        module.pcm_audio = self.pcm_audio;
        module.bits = self
            .bits
            .filter(|b| depths(format).contains(b))
            .unwrap_or_else(|| default_bits(format));
        module.straight = self.straight;
        module.compression = self.compression.clone();
        module.geometry = self.geometry.clone();
        module.audio = self
            .audio
            .filter(|a| audio_rates(format, module.pcm_audio).contains(&a.rate))
            .unwrap_or_else(|| QueueAudio::for_format(format));
    }

    /// `module` has exactly these settings.
    pub fn matches(&self, module: &QueueOutput) -> bool {
        let mut copy = module.clone();
        self.apply(&mut copy);
        copy.format == module.format
            && copy.channels == module.channels
            && (!has_bit_rate(module.format)
                || (copy.bit_rate_mbps - module.bit_rate_mbps).abs() < 1e-6)
            && (!module.format.is_quicktime() || copy.pcm_audio == module.pcm_audio)
            && copy.bits == module.bits
            && copy.straight == module.straight
            && copy.compression == module.compression
            && copy.geometry == module.geometry
            && copy.start_number == module.start_number
            && (module.format.is_image() || copy.audio == module.audio)
    }
}

/// Render Settings or Output Module templates.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    Render,
    Output,
}

/// A template's settings.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Value {
    Render(Render),
    Output(Output),
}

impl Value {
    pub fn render(&self) -> Option<&Render> {
        match self {
            Self::Render(r) => Some(r),
            Self::Output(_) => None,
        }
    }

    pub fn output(&self) -> Option<&Output> {
        match self {
            Self::Output(o) => Some(o),
            Self::Render(_) => None,
        }
    }
}

/// A template by name; `None`: one of AE's that BAE does not write.
pub(super) type Entry = (String, Option<Value>);

/// AE 26's templates of `kind` in the Render Queue menus' order, with what
/// BAE writes for them (Render Settings: the work area).
pub(super) fn builtins(kind: Kind) -> Vec<(&'static str, Option<Value>)> {
    match kind {
        Kind::Render => RS_TEMPLATES
            .iter()
            .map(|(name, resolution, proxy_use)| {
                let value = resolution.map(|resolution| {
                    Value::Render(Render {
                        span: Span::WorkArea,
                        resolution,
                        proxy_use: *proxy_use,
                    })
                });
                (*name, value)
            })
            .collect(),
        Kind::Output => OM_TEMPLATES
            .iter()
            .map(|(name, s)| (*name, s.map(|s| Value::Output(Output::builtin(s)))))
            .collect(),
    }
}

/// Edit ▸ Templates' Defaults in AE's order: id, label, AE's template.
const RS_ROLES: [(&str, &str, &str); 5] = [
    ("movie", "Movie Default:", "Best Settings"),
    ("frame", "Frame Default:", "Current Settings"),
    ("pre_render", "Pre-Render Default:", "Best Settings"),
    ("movie_proxy", "Movie Proxy Default:", "Draft Settings"),
    ("still_proxy", "Still Proxy Default:", "Best Settings"),
];
const OM_ROLES: [(&str, &str, &str); 5] = [
    (
        "movie",
        "Movie Default:",
        "H.264 - Match Render Settings - 15 Mbps",
    ),
    ("frame", "Frame Default:", "Photoshop"),
    (
        "save_preview",
        "Save Current Preview Default:",
        "H.264 - Match Render Settings - 15 Mbps",
    ),
    ("pre_render", "Pre-Render Default:", "Lossless"),
    ("movie_proxy", "Movie Proxy Default:", "Lossless"),
];

pub(super) fn roles(kind: Kind) -> &'static [(&'static str, &'static str, &'static str)] {
    match kind {
        Kind::Render => &RS_ROLES,
        Kind::Output => &OM_ROLES,
    }
}

#[derive(Debug)]
pub(super) enum Template {
    Render(Render),
    Output(Output),
    Filename(String),
    DefaultFilename(String),
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct Library {
    /// The user's templates and AE's edited in Edit ▸ Templates (by name).
    pub render: BTreeMap<String, Render>,
    pub outputs: BTreeMap<String, Output>,
    pub names: BTreeMap<String, String>,
    pub default_name: Option<String>,
    /// AE's templates deleted or renamed in Edit ▸ Templates.
    #[serde(skip_serializing_if = "BTreeSet::is_empty")]
    removed_render: BTreeSet<String>,
    #[serde(skip_serializing_if = "BTreeSet::is_empty")]
    removed_outputs: BTreeSet<String>,
    /// Edit ▸ Templates' Defaults that are not AE's (role id → template).
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    render_defaults: BTreeMap<String, String>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    output_defaults: BTreeMap<String, String>,
}

impl Library {
    /// Every template of `kind` in the Render Queue menus' order: AE's (an
    /// edited one with its settings, deleted ones left out), then the user's.
    pub fn list(&self, kind: Kind) -> Vec<Entry> {
        let user = |name: &str| match kind {
            Kind::Render => self.render.get(name).cloned().map(Value::Render),
            Kind::Output => self.outputs.get(name).cloned().map(Value::Output),
        };
        let removed = match kind {
            Kind::Render => &self.removed_render,
            Kind::Output => &self.removed_outputs,
        };
        let builtins = builtins(kind);
        let mut out: Vec<Entry> = builtins
            .iter()
            .filter_map(|(name, value)| match user(name) {
                Some(edited) => Some(((*name).to_owned(), Some(edited))),
                None => (!removed.contains(*name)).then(|| ((*name).to_owned(), value.clone())),
            })
            .collect();
        let names: Vec<&String> = match kind {
            Kind::Render => self.render.keys().collect(),
            Kind::Output => self.outputs.keys().collect(),
        };
        for name in names {
            if !builtins.iter().any(|(b, _)| b == name) {
                out.push((name.clone(), user(name)));
            }
        }
        out
    }

    /// The template `kind`'s Defaults role `role` names.
    pub fn role(&self, kind: Kind, role: &str) -> String {
        let chosen = match kind {
            Kind::Render => &self.render_defaults,
            Kind::Output => &self.output_defaults,
        };
        chosen.get(role).cloned().unwrap_or_else(|| {
            roles(kind)
                .iter()
                .find(|(id, ..)| *id == role)
                .map_or_else(String::new, |(.., ae)| (*ae).to_owned())
        })
    }

    /// Whether the user chose `role`'s template (it is not AE's).
    pub fn role_chosen(&self, kind: Kind, role: &str) -> bool {
        match kind {
            Kind::Render => self.render_defaults.contains_key(role),
            Kind::Output => self.output_defaults.contains_key(role),
        }
    }

    /// `role`'s template and its settings, when BAE writes them.
    pub fn role_value(&self, kind: Kind, role: &str) -> Option<(String, Value)> {
        let name = self.role(kind, role);
        let (_, value) = self.list(kind).into_iter().find(|(n, _)| *n == name)?;
        Some((name, value?))
    }

    /// Edit ▸ Templates' OK: `entries` become `kind`'s templates and
    /// `defaults` (one per [`roles`] entry) its Defaults. AE's templates
    /// kept unchanged are not stored.
    pub fn set_kind(&mut self, kind: Kind, entries: &[Entry], defaults: &[String]) {
        let builtins = builtins(kind);
        let mut removed = BTreeSet::new();
        for (name, _) in &builtins {
            if !entries.iter().any(|(n, _)| n == name) {
                removed.insert((*name).to_owned());
            }
        }
        let mut render = BTreeMap::new();
        let mut outputs = BTreeMap::new();
        for (name, value) in entries {
            let ae = builtins.iter().find(|(b, _)| b == name).map(|(_, v)| v);
            if ae.is_some_and(|v| v == value) {
                continue;
            }
            match value {
                Some(Value::Render(r)) => {
                    render.insert(name.clone(), r.clone());
                }
                Some(Value::Output(o)) => {
                    outputs.insert(name.clone(), o.clone());
                }
                None => {}
            }
        }
        let chosen: BTreeMap<String, String> = roles(kind)
            .iter()
            .zip(defaults)
            .filter(|((_, _, ae), name)| *ae != name.as_str())
            .map(|((id, ..), name)| ((*id).to_owned(), name.clone()))
            .collect();
        match kind {
            Kind::Render => {
                (self.render, self.removed_render, self.render_defaults) =
                    (render, removed, chosen);
            }
            Kind::Output => {
                (self.outputs, self.removed_outputs, self.output_defaults) =
                    (outputs, removed, chosen);
            }
        }
    }
}

impl VersionedSettings for Library {
    const KIND: &'static str = "render-queue-templates";
    const VERSION: u32 = 2;

    /// Version 1 stored a render template as its time span only: it rendered
    /// at full resolution.
    fn migrate(from: u32, mut data: serde_json::Value) -> Result<serde_json::Value, String> {
        if from == 1
            && let Some(render) = data.get_mut("render").and_then(|r| r.as_object_mut())
        {
            for template in render.values_mut() {
                *template = serde_json::json!({
                    "span": template.take(),
                    "resolution": QueueResolution::Full,
                });
            }
        }
        Ok(data)
    }
}

#[derive(Debug)]
pub(super) struct Store {
    file: Option<PathBuf>,
    library: RwLock<Option<Arc<Library>>>,
}

impl Store {
    fn new(file: Option<PathBuf>) -> Self {
        let library = RwLock::new(file.is_none().then(Arc::default));
        Self { file, library }
    }

    pub fn snapshot(&self) -> Option<Arc<Library>> {
        self.library
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    pub(super) fn save(&self, name: &str, value: &Template) -> Result<(), String> {
        self.change(|library| match value {
            Template::Filename(pattern) => {
                library.names.insert(name.into(), pattern.clone());
            }
            Template::DefaultFilename(pattern) => library.default_name = Some(pattern.clone()),
            Template::Render(s) => {
                library.render.insert(name.into(), s.clone());
            }
            Template::Output(s) => {
                library.outputs.insert(name.into(), s.clone());
            }
        })
    }

    /// Changes the library and saves it.
    pub(super) fn change(&self, edit: impl FnOnce(&mut Library)) -> Result<(), String> {
        let mut current = self.library.write().unwrap_or_else(|e| e.into_inner());
        let mut library = current
            .as_deref()
            .cloned()
            .ok_or_else(|| tr("Please wait.").to_owned())?;
        edit(&mut library);
        if let Some(file) = &self.file {
            SettingsFile::new(file)
                .save(&library)
                .map_err(|e| e.to_string())?;
        }
        *current = Some(Arc::new(library));
        Ok(())
    }
}

impl bae_gpu::WarmUp for Store {
    fn name(&self) -> &str {
        "render queue templates"
    }
    fn run(&self, _: &Arc<GpuContext>) -> Result<(), String> {
        if self.snapshot().is_none()
            && let Some(file) = &self.file
        {
            let saved = SettingsFile::<Library>::new(file).load().value;
            self.library
                .write()
                .unwrap_or_else(|e| e.into_inner())
                .get_or_insert_with(|| Arc::new(saved));
        }
        Ok(())
    }
}

pub(super) fn register(app: &mut bae_app::AppBuilder) {
    let store = Arc::new(Store::new(
        app.resource::<bae_platform::AppDirs>()
            .map(|d| d.config_file("render-queue-templates.json")),
    ));
    let _ = app.register_arc::<dyn bae_gpu::WarmUp>("bae.render/queue-templates", store.clone());
    app.insert_resource(store);
}

#[derive(Debug)]
pub(super) struct NameDialog {
    pub value: Template,
    pub name: String,
    pub saved: bool,
    error: Option<String>,
}

impl NameDialog {
    pub fn new(value: Template) -> Self {
        Self {
            value,
            name: String::new(),
            saved: false,
            error: None,
        }
    }

    pub fn show(&mut self, ui: &egui::Ui, store: &Store) -> bool {
        let mut close = false;
        let modal = egui::Modal::new(ui.id().with("make_template")).show(ui.ctx(), |ui| {
            ui.heading(tr("Make Template..."));
            ui.horizontal(|ui| {
                ui.label(tr("Name:"));
                ui.text_edit_singleline(&mut self.name);
            });
            let name = self.name.trim();
            let available = !name.is_empty()
                && store.snapshot().is_some_and(|library| {
                    let taken = |s: &str| name.eq_ignore_ascii_case(s);
                    let kind = match &self.value {
                        Template::Filename(_) | Template::DefaultFilename(_) => return false,
                        Template::Render(_) => Kind::Render,
                        Template::Output(_) => Kind::Output,
                    };
                    // AE's names are taken in English and as shown.
                    let mut names = library.list(kind).into_iter().map(|(n, _)| n);
                    !names.any(|n| taken(&n) || taken(tr(&n)))
                });
            if let Some(error) = &self.error {
                ui.colored_label(ui.visuals().error_fg_color, error);
            }
            ui.horizontal(|ui| {
                close = ui.button(tr("Cancel")).clicked();
                if ui
                    .add_enabled(available, egui::Button::new(tr("OK")))
                    .clicked()
                    || available && ui.input(|i| i.key_pressed(egui::Key::Enter))
                {
                    match store.save(name, &self.value) {
                        Ok(()) => {
                            self.saved = true;
                            close = true;
                        }
                        Err(e) => self.error = Some(e),
                    }
                }
            });
        });
        close || modal.should_close()
    }
}
