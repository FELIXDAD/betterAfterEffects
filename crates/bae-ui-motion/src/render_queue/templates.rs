//! User render and output templates, shared by every Render Queue panel.
use super::*;
use bae_platform::{SettingsFile, VersionedSettings};
use bae_ui::dialog::{self, Outcome};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::sync::RwLock;

/// AE's Time Span: the work area, the whole comp, or from one time to
/// another.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) enum Span {
    WorkArea,
    Composition,
    Custom(Time, Time),
}

impl Span {
    /// The frames `start..=end` of `rate`.
    pub fn frames(rate: FrameRate, (start, end): (i64, i64)) -> Self {
        Self::Custom(rate.frame_to_time(start), rate.frame_to_time(end + 1))
    }

    /// Its first and last frame in `comp`; a custom one may leave it.
    pub fn range(&self, comp: &CompInfo) -> (i64, i64) {
        let rate = comp.frame_rate;
        let last = (comp.frame_count() - 1).max(0);
        let (first, end) = match self {
            Self::WorkArea => (
                rate.time_to_frame(comp.work_area.start),
                rate.time_to_frame(comp.work_area.end) - 1,
            ),
            Self::Composition => (0, last),
            // As many frames as its length, rounded up, from the one its start
            // is in (AE).
            Self::Custom(start, end) => {
                let first = rate.time_to_frame(*start);
                return (
                    first,
                    first + rate.time_to_frame(*end - *start - Time(1)).max(0),
                );
            }
        };
        let first = first.clamp(0, last);
        (first, end.clamp(first, last))
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Render {
    pub span: Span,
    pub resolution: QueueResolution,
    /// Proxy Use; templates saved before it was stored use none.
    #[serde(default, with = "proxy_use")]
    pub proxy_use: ProxyUse,
    /// Motion Blur; templates saved before it was stored have it on, as the
    /// window showed.
    #[serde(default = "checked", with = "switch_use")]
    pub motion_blur: SwitchUse,
    /// Frame Blending, the same.
    #[serde(default = "checked", with = "switch_use")]
    pub frame_blending: SwitchUse,
    /// Quality, Effects, Solo Switches and Guide Layers; older templates: Best
    /// Settings.
    #[serde(default = "best", with = "layer_uses")]
    pub layers: LayerSwitchUse,
    /// Use this frame rate; `None`: the comp's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub frame_rate: Option<FrameRate>,
    #[serde(default)]
    pub skip_existing: bool,
}

fn checked() -> SwitchUse {
    SwitchUse::Checked
}

fn best() -> LayerSwitchUse {
    LayerSwitchUse::BEST
}

/// [`LayerSwitchUse`] in template files, in the words of [`SwitchUse`]'s.
mod layer_uses {
    use super::LayerSwitchUse;
    use bae_anim::LayerQuality;
    use bae_render::SwitchUse;
    use serde::{Deserialize, Deserializer, Serialize, Serializer};

    #[derive(Serialize, Deserialize)]
    struct Saved {
        quality: String,
        #[serde(with = "super::switch_use")]
        effects: SwitchUse,
        solo: bool,
        guides: bool,
    }

    pub fn serialize<S: Serializer>(v: &LayerSwitchUse, s: S) -> Result<S::Ok, S::Error> {
        let saved = Saved {
            quality: v.quality.map_or("current", LayerQuality::as_str).into(),
            effects: v.effects,
            solo: v.solo,
            guides: v.guides,
        };
        saved.serialize(s)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<LayerSwitchUse, D::Error> {
        let saved = Saved::deserialize(d)?;
        let quality = saved.quality.as_str();
        Ok(LayerSwitchUse {
            quality: (quality != "current").then(|| LayerQuality::from_token(Some(quality))),
            effects: saved.effects,
            solo: saved.solo,
            guides: saved.guides,
        })
    }
}

/// What a built-in template has where its motion blur and frame blending are
/// `switches` (AE 26.2.1).
fn layers_of(switches: SwitchUse) -> LayerSwitchUse {
    match switches {
        SwitchUse::Current => LayerSwitchUse::CURRENT,
        SwitchUse::Checked => LayerSwitchUse::BEST,
        SwitchUse::Off => LayerSwitchUse::DRAFT,
    }
}

/// [`SwitchUse`] in template files: `current`, `checked`, `off`.
mod switch_use {
    use super::SwitchUse;
    use serde::{Deserialize, Deserializer, Serializer};

    pub fn serialize<S: Serializer>(v: &SwitchUse, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(match v {
            SwitchUse::Current => "current",
            SwitchUse::Checked => "checked",
            SwitchUse::Off => "off",
        })
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<SwitchUse, D::Error> {
        Ok(match String::deserialize(d)?.as_str() {
            "current" => SwitchUse::Current,
            "off" => SwitchUse::Off,
            _ => SwitchUse::Checked,
        })
    }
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
    pub fn capture(item: &QueueItem) -> Self {
        Self {
            span: item.time_span(),
            resolution: item.resolution,
            proxy_use: item.proxy_use,
            motion_blur: item.motion_blur,
            frame_blending: item.frame_blending,
            layers: item.layers,
            frame_rate: item.frame_rate,
            skip_existing: item.skip_existing,
        }
    }

    pub fn apply(&self, item: &mut QueueItem, comp: &CompInfo) {
        item.set_time_span(self.span.clone(), comp);
        item.resolution = self.resolution;
        item.proxy_use = self.proxy_use;
        item.motion_blur = self.motion_blur;
        item.frame_blending = self.frame_blending;
        item.layers = self.layers;
        item.frame_rate = self.frame_rate;
        item.skip_existing = self.skip_existing;
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) struct Output {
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
    #[serde(default, skip_serializing_if = "String::is_empty")]
    color_space: String,
    /// Resize and Crop.
    #[serde(default)]
    geometry: OutputGeometry,
    /// Sound; older templates: the format's default.
    #[serde(default)]
    audio: Option<QueueAudio>,
    /// Bitrate Encoding ▸ CBR; older templates: VBR, 1 pass.
    #[serde(default)]
    constant_bit_rate: bool,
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
            color_space: module.color_space.clone(),
            geometry: module.geometry.clone(),
            audio: Some(module.audio),
            constant_bit_rate: module.constant_bit_rate,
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
        module.constant_bit_rate = self.constant_bit_rate;
        module.pcm_audio = self.pcm_audio;
        module.bits = self
            .bits
            .filter(|b| depths(format).contains(b))
            .unwrap_or_else(|| default_bits(format));
        module.straight = self.straight;
        module.compression = self.compression.clone();
        module.color_space.clone_from(&self.color_space);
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
            && copy.holds_bit_rate() == module.holds_bit_rate()
            && (!module.format.is_quicktime() || copy.pcm_audio == module.pcm_audio)
            && copy.bits == module.bits
            && copy.straight == module.straight
            && copy.compression == module.compression
            && copy.color_space == module.color_space
            && copy.geometry == module.geometry
            && (module.format.is_image() || copy.audio == module.audio)
    }
}

#[derive(Debug)]
pub(crate) enum Template {
    Render(Render),
    Output(Output),
    Filename(String),
    DefaultFilename(String),
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct Library {
    pub render: BTreeMap<String, Render>,
    pub outputs: BTreeMap<String, Output>,
    pub names: BTreeMap<String, String>,
    pub default_name: Option<String>,
    /// The Render Settings template new items of each kind begin with (Edit ▸
    /// Templates ▸ Render Settings), where one was chosen.
    pub render_defaults: BTreeMap<Purpose, String>,
    /// The same of Output Module templates.
    pub output_defaults: BTreeMap<Purpose, String>,
}

impl Library {
    /// Its Render Settings templates alone, or its Output Module templates.
    pub fn only(&self, output: bool) -> Self {
        let whole = self.clone();
        match output {
            true => Self {
                outputs: whole.outputs,
                output_defaults: whole.output_defaults,
                ..Self::default()
            },
            false => Self {
                render: whole.render,
                render_defaults: whole.render_defaults,
                ..Self::default()
            },
        }
    }

    /// Adds what `other` has, in place of what has its name.
    pub fn take_in(&mut self, other: Self) {
        self.render.extend(other.render);
        self.outputs.extend(other.outputs);
        self.render_defaults.extend(other.render_defaults);
        self.output_defaults.extend(other.output_defaults);
    }

    /// The user's template `name` is gone, and is nobody's default.
    pub fn forget(&mut self, output: bool, name: &str) {
        if output {
            self.outputs.remove(name);
            self.output_defaults.retain(|_, n| n != name);
        } else {
            self.render.remove(name);
            self.render_defaults.retain(|_, n| n != name);
        }
    }

    /// The user's template `from` is called `to`, as a default, too.
    pub fn rename(&mut self, output: bool, from: &str, to: &str) {
        let defaults = match output {
            true => {
                if let Some(settings) = self.outputs.remove(from) {
                    self.outputs.insert(to.to_owned(), settings);
                }
                &mut self.output_defaults
            }
            false => {
                if let Some(settings) = self.render.remove(from) {
                    self.render.insert(to.to_owned(), settings);
                }
                &mut self.render_defaults
            }
        };
        for name in defaults.values_mut().filter(|n| *n == from) {
            to.clone_into(name);
        }
    }

    /// Writes them to a file of the user's.
    pub fn write(&self, file: &Path) -> Result<(), String> {
        SettingsFile::new(file)
            .save(self)
            .map_err(|e| e.to_string())
    }

    /// Reads a file [`Self::write`] made.
    pub fn read(file: &Path) -> Result<Self, String> {
        let text = std::fs::read(file).map_err(|e| format!("{}: {e}", file.display()))?;
        let kind = serde_json::from_slice::<serde_json::Value>(&text);
        // (A file of something else would be moved aside as a broken one.)
        if !kind.is_ok_and(|v| v["kind"] == Self::KIND) {
            let name = file.display().to_string();
            return Err(tr("{file} has no templates.").replace("{file}", &name));
        }
        Ok(SettingsFile::<Self>::new(file).load().value)
    }
}

/// What a new render item is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Purpose {
    /// Composition ▸ Add to Render Queue.
    Movie,
    /// Composition ▸ Save Frame As ▸ File.
    Frame,
    /// Composition ▸ Save Current Preview: its output module only.
    Preview,
    PreRender,
    MovieProxy,
    StillProxy,
}

impl Purpose {
    /// The Render Settings template new items begin with where nobody chose one
    /// (AE 26.2.1).
    pub const fn render_settings(self) -> &'static str {
        match self {
            Self::Movie | Self::Preview | Self::PreRender | Self::StillProxy => "Best Settings",
            Self::Frame => "Current Settings",
            Self::MovieProxy => "Draft Settings",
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
pub(crate) struct Store {
    file: Option<PathBuf>,
    library: RwLock<Option<Arc<Library>>>,
}

impl Store {
    pub fn new(file: Option<PathBuf>) -> Self {
        let library = RwLock::new(file.is_none().then(Arc::default));
        Self { file, library }
    }

    pub fn snapshot(&self) -> Option<Arc<Library>> {
        self.library.read().unwrap().clone()
    }

    pub(super) fn save(&self, name: &str, value: &Template) -> Result<(), String> {
        let mut current = self.library.write().unwrap();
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

impl Store {
    /// Keeps `library`, as the templates' dialog left it.
    pub fn replace(&self, library: Library) -> Result<(), String> {
        if let Some(file) = &self.file {
            SettingsFile::new(file)
                .save(&library)
                .map_err(|e| e.to_string())?;
        }
        *self.library.write().unwrap() = Some(Arc::new(library));
        Ok(())
    }

    /// Reads the saved templates, when nothing did yet.
    pub fn load(&self) {
        if self.snapshot().is_none()
            && let Some(file) = &self.file
        {
            let saved = SettingsFile::<Library>::new(file).load().value;
            self.library
                .write()
                .unwrap()
                .get_or_insert_with(|| Arc::new(saved));
        }
    }
}

impl bae_gpu::WarmUp for Store {
    fn name(&self) -> &str {
        "render queue templates"
    }
    fn run(&self, _: &Arc<GpuContext>) -> Result<(), String> {
        self.load();
        Ok(())
    }
}

/// AE's output module templates that only scripts see: a PNG sequence with
/// alpha, by its bits and whether it is straight.
const HIDDEN: [(&str, u8, bool); 4] = [
    ("_HIDDEN X-Factor 16", 16, true),
    ("_HIDDEN X-Factor 16 Premul", 16, false),
    ("_HIDDEN X-Factor 8", 8, true),
    ("_HIDDEN X-Factor 8 Premul", 8, false),
];

/// Whether `name` is the built-in template `built_in`, as the UI's language
/// or English has it.
fn is(name: &str, built_in: &'static str) -> bool {
    name == tr(built_in) || name == built_in
}

/// The Render Settings templates [`apply_render`] takes.
pub(crate) fn render_names(library: Option<&Library>) -> Vec<&str> {
    let built_in = RS_TEMPLATES.iter().filter(|(_, r, ..)| r.is_some());
    let saved = library.iter().flat_map(|l| l.render.keys());
    built_in
        .map(|(name, ..)| tr(name))
        .chain(saved.map(String::as_str))
        .collect()
}

/// The Output Module templates [`apply_output`] takes.
pub(crate) fn output_names(library: Option<&Library>) -> Vec<&str> {
    let built_in = OM_TEMPLATES
        .iter()
        .filter(|(_, s)| s.is_some_and(|(f, ..)| ui_format_available(f)));
    let saved = library.iter().flat_map(|l| l.outputs.keys());
    built_in
        .map(|(name, _)| tr(name))
        .chain(saved.map(String::as_str))
        .chain(HIDDEN.iter().map(|(name, ..)| *name))
        .collect()
}

/// The template `item`'s Render Settings are now.
pub(super) fn render_name<'a>(
    item: &'a QueueItem,
    settings: &Render,
    library: Option<&Library>,
) -> Option<&'a str> {
    let saved = item.render_template.as_deref().filter(|n| {
        library
            .and_then(|l| l.render.get(*n))
            .is_some_and(|s| s == settings)
    });
    saved.or_else(|| {
        RS_TEMPLATES
            .iter()
            .find_map(|(name, resolution, proxies, switches)| {
                (settings.span == Span::WorkArea
                    && settings.frame_rate.is_none()
                    && !settings.skip_existing
                    && *resolution == Some(settings.resolution)
                    && *proxies == settings.proxy_use
                    && [settings.motion_blur, settings.frame_blending] == [*switches; 2]
                    && settings.layers == layers_of(*switches))
                .then(|| tr(name))
            })
    })
}

/// The template the settings of `module` are now.
pub(super) fn output_name<'a>(
    module: &'a QueueOutput,
    library: Option<&Library>,
) -> Option<&'a str> {
    let saved = module.template.as_deref().filter(|n| {
        library
            .and_then(|l| l.outputs.get(*n))
            .is_some_and(|p| p.matches(module))
    });
    saved.or_else(|| om_template(module).map(tr))
}

/// The format the Output Module template `name` writes.
pub(super) fn output_format(library: Option<&Library>, name: &str) -> Option<ExportFormat> {
    let user = library.and_then(|l| l.outputs.get(name));
    let built_in = OM_TEMPLATES.iter().find(|(n, _)| is(name, n));
    match user {
        Some(user) => user.settings().map(|s| s.0),
        None => built_in.and_then(|(_, s)| *s).map(|s| s.0),
    }
}

/// Gives `item` the Render Settings of the template `name`; whether there is
/// one.
pub(crate) fn apply_render(
    item: &mut QueueItem,
    comp: &CompInfo,
    library: Option<&Library>,
    name: &str,
) -> bool {
    if let Some(preset) = library.and_then(|l| l.render.get(name)) {
        preset.apply(item, comp);
        item.render_template = Some(name.to_owned());
        return true;
    }
    let built_in = RS_TEMPLATES
        .iter()
        .find(|(label, r, ..)| r.is_some() && is(name, label));
    let Some(&(_, Some(resolution), proxy_use, switches)) = built_in else {
        return false;
    };
    Render {
        span: Span::WorkArea,
        resolution,
        proxy_use,
        motion_blur: switches,
        frame_blending: switches,
        layers: layers_of(switches),
        frame_rate: None,
        skip_existing: false,
    }
    .apply(item, comp);
    item.render_template = None;
    true
}

/// Gives `module` the settings of the template `name`; whether there is one.
pub(crate) fn apply_output(
    module: &mut QueueOutput,
    library: Option<&Library>,
    name: &str,
) -> bool {
    let user = library.and_then(|l| l.outputs.get(name));
    if let Some(user) = user.filter(|p| p.settings().is_some()) {
        user.apply(module);
        module.template = Some(name.to_owned());
        return true;
    }
    let hidden = HIDDEN.iter().find(|(n, ..)| *n == name);
    let built_in = OM_TEMPLATES.iter().find(|(n, _)| is(name, n));
    let settings = match hidden {
        Some(_) => Some((ExportFormat::Png, Channels::RgbAlpha, DEFAULT_BIT_RATE_MBPS)),
        None => built_in.and_then(|(_, s)| *s),
    };
    let Some((format, channels, rate)) = settings else {
        return false;
    };
    module.set_format(format);
    module.channels = channels;
    module.bit_rate_mbps = rate;
    module.constant_bit_rate = false;
    module.pcm_audio = true;
    module.straight = false;
    module.start_number = None;
    module.color_space.clear();
    module.geometry = OutputGeometry::default();
    module.audio = QueueAudio::for_format(format);
    module.template = None;
    if let Some((_, bits, straight)) = hidden {
        module.bits = *bits;
        module.straight = *straight;
    }
    true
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

    /// Draws the dialog; whether it is done.
    pub fn show(&mut self, ui: &egui::Ui, store: &Store) -> bool {
        let id = ui.id().with("make_template");
        let title = tr("Make Template...").trim_end_matches("...");
        let value = &self.value;
        let available = |name: &str| {
            !name.is_empty()
                && store.snapshot().is_some_and(|library| {
                    let taken = |s: &str| name.eq_ignore_ascii_case(s);
                    let reserved = |s: &str| taken(s) || taken(tr(s));
                    match value {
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
                })
        };
        let (name, error) = (&mut self.name, self.error.as_deref());
        match dialog::ask_name(ui.ctx(), id, title, tr("Name:"), name, available, error) {
            Outcome::Ok => match store.save(self.name.trim(), &self.value) {
                Ok(()) => {
                    self.saved = true;
                    true
                }
                Err(e) => {
                    self.error = Some(e);
                    false
                }
            },
            outcome => outcome == Outcome::Cancel,
        }
    }
}
