//! User render and output templates, shared by every Render Queue panel.
use super::*;
use bae_platform::{SettingsFile, VersionedSettings};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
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

#[derive(Clone, Debug, Serialize, Deserialize)]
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

    /// The template's settings on `module` (its file name stays).
    pub fn apply(&self, module: &mut QueueOutput) {
        let Some((format, channels, rate)) = self.settings() else {
            return;
        };
        module.set_format(format);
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
            && (module.format.is_image() || copy.audio == module.audio)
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
    pub render: BTreeMap<String, Render>,
    pub outputs: BTreeMap<String, Output>,
    pub names: BTreeMap<String, String>,
    pub default_name: Option<String>,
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
        let mut current = self.library.write().unwrap_or_else(|e| e.into_inner());
        let mut library = current
            .as_deref()
            .cloned()
            .ok_or_else(|| tr("Please wait.").to_owned())?;
        match value {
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
        }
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
                    let reserved = |s: &str| taken(s) || taken(tr(s));
                    match &self.value {
                        Template::Filename(_) | Template::DefaultFilename(_) => false,
                        Template::Render(_) => {
                            !RS_TEMPLATES.iter().any(|(s, ..)| reserved(s))
                                && !library.render.keys().any(|s| taken(s))
                        }
                        Template::Output(_) => {
                            !OM_TEMPLATES.iter().any(|(s, _)| reserved(s))
                                && !library.outputs.keys().any(|s| taken(s))
                        }
                    }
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
