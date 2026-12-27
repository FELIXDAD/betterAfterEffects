//! `bae screens <FOLDER>` (and `bai`, `bpr` …): every panel, dialog and page of Preferences is
//! opened once without a window and drawn, in English and in Chinese, each a picture of its own.
//! `index.html` in the folder shows both languages side by side; what a menu item with an
//! ellipsis did not open is listed there, too. Nobody has to click through the program to see
//! what is there and what looks wrong.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;

use anyhow::Context as _;
use bae_app::{App, AppBuilder, AppModule};
use bae_gpu::viewport::ViewportTextureRegistry;
use bae_gpu::{GpuContext, GpuContextDescriptor, transfer, wgpu};
use bae_platform::cli::CliSubcommand;
use bae_ui::i18n::{Lang, set_lang};
use bae_ui::{Invocation, MenuItemSpec, PanelId, PanelKind};
use clap::Arg;
use egui::{Vec2, vec2};

use crate::document::Document;
use crate::ui::{StatusInfo, UiOutput, UiRenderer, Workspace};

/// The window dialogs are drawn in, in points; pictures are twice as large.
const WINDOW: Vec2 = vec2(1280.0, 800.0);
const SCALE: f32 = 2.0;
/// A panel's own size: a narrow one, or one that is wide by nature.
const PANEL: Vec2 = vec2(380.0, 640.0);
const WIDE: Vec2 = vec2(1180.0, 560.0);
const PANELS: &str = "panels";
const DIALOGS: &str = "dialogs";
const PREFERENCES: &str = "preferences";
const GROUPS: [&str; 3] = [PANELS, DIALOGS, PREFERENCES];
/// egui settles what depends on its own size after a frame or two.
const FRAMES: usize = 4;
/// Seconds from one to the next: what fades in is there at the second.
const STEP: f64 = 0.5;

/// Adds the subcommand.
#[derive(Debug, Default)]
pub struct ScreensModule;

impl AppModule for ScreensModule {
    fn name(&self) -> &str {
        "bae-screens"
    }

    fn build(&self, app: &mut AppBuilder) {
        let about = "Draw every panel and dialog once, each into a picture (English and Chinese)";
        let command = CliSubcommand::new("screens", about)
            .hidden()
            .with_args(|cmd| {
                cmd.arg(
                    Arg::new("folder")
                        .value_name("FOLDER")
                        .required(true)
                        .value_parser(clap::value_parser!(PathBuf))
                        .help("Where the pictures go"),
                )
                .arg(
                    Arg::new("only")
                        .long("only")
                        .value_name("TEXT")
                        .help("Only those with this in their name"),
                )
            })
            .with_run(|ctx| {
                let folder = ctx.matches.get_one::<PathBuf>("folder").expect("required");
                let only = ctx.matches.get_one::<String>("only").cloned();
                let taken = Tour::new(ctx.app, folder, only)?.run(ctx.app)?;
                println!("{taken} pictures in {}", folder.display());
                Ok(ExitCode::SUCCESS)
            });
        if let Err(error) = app.register("screens", command) {
            tracing::warn!("screens not registered: {error}");
        }
    }
}

/// One thing in the list: its name, and its pictures in both languages.
struct Shown {
    group: &'static str,
    name: String,
    title: String,
    files: Vec<String>,
}

struct Tour<'a> {
    folder: &'a Path,
    only: Option<String>,
    gpu: Arc<GpuContext>,
    ctx: egui::Context,
    renderer: UiRenderer,
    /// The pictures of comps the panels show.
    textures: Option<Arc<ViewportTextureRegistry>>,
    time: f64,
    drawn: Option<wgpu::Texture>,
    shown: Vec<Shown>,
    /// Menu items that opened nothing, with what they are.
    nothing: Vec<String>,
    /// Panels that say they are not there yet.
    placeholders: Vec<String>,
}

/// A program just started, with something open that shows what its workspace can do.
struct Scene {
    workspace: Workspace,
    document: Document,
    /// The project as it was then.
    revision: u64,
}

impl Scene {
    fn new(app: &mut App) -> anyhow::Result<Self> {
        let workspace = Workspace::new(app, bae_ui::WorkbenchState::default());
        let mut document = Document::new(None);
        document.add_module_commands(app);
        let parts = bae_ui::shell_part::parts(app);
        for step in parts.iter().flat_map(|part| part.demo()) {
            if let crate::document::Outcome::Failed(e) = document.run(&step) {
                anyhow::bail!("demo step `{}` failed: {e}", step.id);
            }
        }
        for part in &parts {
            part.show_demo(app.resources(), document.stage());
        }
        let revision = document.stage().revision();
        Ok(Scene {
            workspace,
            document,
            revision,
        })
    }
}

fn language(lang: Lang) -> &'static str {
    match lang {
        Lang::En => "en",
        Lang::Zh => "zh",
    }
}

/// A file name for an id: `edit_source`, `motion.comp.composition_settings`.
fn file_name(id: &str) -> String {
    let one = |c: char| match c {
        'a'..='z' | 'A'..='Z' | '0'..='9' | '_' | '-' | '.' => c,
        _ => '-',
    };
    id.chars().map(one).collect()
}

/// Whether a panel is wider than high by nature: pictures, time, lists with columns.
fn is_wide(id: &str) -> bool {
    [
        "timeline",
        "composition",
        "render_queue",
        "footage",
        "layer",
        "source",
        "program",
        "drawing",
        "canvas",
        "flowchart",
        "graph",
    ]
    .iter()
    .any(|w| id.ends_with(w))
}

impl<'a> Tour<'a> {
    fn new(app: &mut App, folder: &'a Path, only: Option<String>) -> anyhow::Result<Self> {
        for group in GROUPS {
            std::fs::create_dir_all(folder.join(group))?;
        }
        // Nothing here opens the browser or the Finder.
        bae_platform::record_launches();
        bae_ui::theme::prefetch_system_ui_fonts();
        let desc = app.resource::<GpuContextDescriptor>().cloned();
        let gpu = GpuContext::new_headless(desc.unwrap_or_default())?;
        app.insert_resource(gpu.clone());
        if let Some(desktop) = app.resource::<bae_ui_motion::script_services::Desktop>() {
            desktop.use_gpu(&gpu);
        }
        let ctx = egui::Context::default();
        bae_ui::theme::apply(&ctx);
        let renderer = UiRenderer::new(&gpu, wgpu::TextureFormat::Rgba8Unorm);
        Ok(Tour {
            folder,
            only,
            gpu,
            ctx,
            renderer,
            textures: app.resource::<Arc<ViewportTextureRegistry>>().cloned(),
            time: 0.0,
            drawn: None,
            shown: Vec::new(),
            nothing: Vec::new(),
            placeholders: Vec::new(),
        })
    }

    fn wanted(&self, id: &str) -> bool {
        self.only.as_ref().is_none_or(|o| id.contains(o.as_str()))
    }

    fn run(mut self, app: &mut App) -> anyhow::Result<usize> {
        for lang in [Lang::En, Lang::Zh] {
            set_lang(lang);
            // (One for all pictures: starting takes longer than drawing.)
            let mut scene = Scene::new(app)?;
            self.panels(app, &scene, lang)?;
            self.preferences(app, &mut scene, lang)?;
            self.dialogs(app, scene, lang)?;
        }
        std::fs::write(self.folder.join("index.html"), self.index())?;
        set_lang(Lang::En);
        Ok(self.shown.iter().map(|s| s.files.len()).sum())
    }

    /// Writes what was drawn last as the picture of `name` in `lang`.
    fn keep(
        &mut self,
        group: &'static str,
        name: &str,
        title: &str,
        lang: Lang,
    ) -> anyhow::Result<()> {
        let file = self.save(group, name, lang)?;
        let known = |s: &&mut Shown| s.group == group && s.name == name;
        match self.shown.iter_mut().find(known) {
            Some(shown) => shown.files.push(file),
            None => self.shown.push(Shown {
                group,
                name: name.to_owned(),
                title: title.to_owned(),
                files: vec![file],
            }),
        }
        Ok(())
    }

    fn panels(&mut self, app: &mut App, scene: &Scene, lang: Lang) -> anyhow::Result<()> {
        // (Not the scene's: its panels are in the dock, where they stay as they are.)
        let mut workspace = Workspace::new(app, bae_ui::WorkbenchState::default());
        let kinds = app.registry::<PanelKind>().snapshot();
        for kind in kinds.iter() {
            let (id, title) = (kind.id().to_string(), &kind.item().title);
            if !self.wanted(&id) {
                continue;
            }
            if kind.item().is_placeholder {
                let line = format!("{title} ({id})");
                if !self.placeholders.contains(&line) {
                    self.placeholders.push(line);
                }
                continue;
            }
            let size = if is_wide(&id) { WIDE } else { PANEL };
            let sheet = [(PanelId::new(&id), size)];
            for _ in 0..FRAMES {
                self.frame(size, Vec::new(), |ui| {
                    workspace.panel_sheet(ui, &sheet, &scene.document, app.resources());
                });
            }
            self.keep(PANELS, &id, title, lang)?;
        }
        Ok(())
    }

    fn preferences(&mut self, app: &App, scene: &mut Scene, lang: Lang) -> anyhow::Result<()> {
        for page in bae_prefs::schema::PAGES {
            if !self.wanted(page.id) {
                continue;
            }
            scene.workspace.show_settings(Some(page.id));
            // (Not one this program leaves out.)
            if scene.workspace.preferences_page() == page.id {
                self.window(app, scene);
                self.keep(PREFERENCES, page.id, page.title, lang)?;
            }
            self.close(app, scene);
        }
        Ok(())
    }

    /// What the menu items with an ellipsis open.
    fn dialogs(&mut self, app: &mut App, mut scene: Scene, lang: Lang) -> anyhow::Result<()> {
        let items = app.registry::<MenuItemSpec>().snapshot();
        for item in items.iter() {
            let (id, spec) = (item.id().to_string(), item.item());
            let asks = spec.title.ends_with("...") || spec.title.ends_with('…');
            if !asks || spec.is_placeholder || !self.wanted(&id) {
                continue;
            }
            // The last one is gone, and what it changed.
            let changed = scene.document.stage().revision() != scene.revision;
            if self.close(app, &mut scene) || changed {
                scene = Scene::new(app)?;
            }
            let path = format!("{} ▸ {}", spec.path.join(" ▸ "), spec.title);
            let open = Invocation::with_params(spec.action.clone(), spec.params.clone());
            if let Some(rest) = (scene.workspace).handle(open, &scene.document, app.resources()) {
                scene.document.run(&rest);
            }
            self.window(app, &mut scene);
            if scene.workspace.modal_open(app.resources()) {
                self.keep(DIALOGS, &id, &path, lang)?;
                continue;
            }
            let line = format!("{path} ({})", spec.action);
            if !self.nothing.contains(&line) {
                self.nothing.push(line);
            }
        }
        self.close(app, &mut scene);
        Ok(())
    }

    /// Closes what is open. (Dialogs are the app's, not the scene's.) `true`: it stays.
    fn close(&mut self, app: &App, scene: &mut Scene) -> bool {
        for _ in 0..4 {
            if !scene.workspace.modal_open(app.resources()) {
                break;
            }
            for pressed in [true, false] {
                let escape = egui::Event::Key {
                    key: egui::Key::Escape,
                    physical_key: None,
                    pressed,
                    repeat: false,
                    modifiers: Default::default(),
                };
                self.window_frame(app, scene, vec![escape]);
            }
        }
        scene.workspace.modal_open(app.resources())
    }

    /// Some frames of the whole window.
    fn window(&mut self, app: &App, scene: &mut Scene) {
        for _ in 0..FRAMES {
            self.window_frame(app, scene, Vec::new());
        }
    }

    fn window_frame(&mut self, app: &App, scene: &mut Scene, events: Vec<egui::Event>) {
        let status = StatusInfo {
            size_px: pixels(WINDOW),
            pixels_per_point: SCALE,
            ..StatusInfo::default()
        };
        let mut asked = Vec::new();
        self.frame(WINDOW, events, |ui| {
            asked = (scene.workspace).ui(ui, &status, &scene.document, app.resources());
        });
        for inv in asked {
            if let Some(rest) = (scene.workspace).handle(inv, &scene.document, app.resources()) {
                scene.document.run(&rest);
            }
        }
    }

    /// Draws one frame of `size` points.
    fn frame(&mut self, size: Vec2, events: Vec<egui::Event>, draw: impl FnMut(&mut egui::Ui)) {
        self.time += STEP;
        let viewport = egui::ViewportInfo {
            native_pixels_per_point: Some(SCALE),
            ..Default::default()
        };
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
            viewports: std::iter::once((egui::ViewportId::ROOT, viewport)).collect(),
            time: Some(self.time),
            max_texture_side: Some(self.gpu.limits().max_texture_dimension_2d as usize),
            events,
            ..Default::default()
        };
        let output = self.ctx.run_ui(input, draw);
        let target = self.renderer.offscreen(&self.gpu, pixels(size));
        if let Some(textures) = &self.textures {
            self.renderer.sync_viewports(&self.gpu, textures);
        }
        let background = self.ctx.global_style().visuals.panel_fill;
        self.renderer.render(
            &self.gpu,
            &self.ctx,
            UiOutput {
                shapes: output.shapes,
                textures_delta: output.textures_delta,
                pixels_per_point: output.pixels_per_point,
            },
            &target.create_view(&Default::default()),
            pixels(size),
            background,
        );
        self.gpu.poll();
        self.drawn = Some(target);
    }

    /// Writes what was drawn last; its path in the folder.
    fn save(&self, group: &str, id: &str, lang: Lang) -> anyhow::Result<String> {
        let name = format!("{group}/{}.{}.png", file_name(id), language(lang));
        let drawn = self.drawn.as_ref().context("nothing was drawn")?;
        let image = transfer::read_texture(&self.gpu, drawn)?;
        let path = self.folder.join(&name);
        let file = std::fs::File::create(&path).with_context(|| path.display().to_string())?;
        let mut png = png::Encoder::new(std::io::BufWriter::new(file), image.width, image.height);
        png.set_color(png::ColorType::Rgba);
        png.set_depth(png::BitDepth::Eight);
        png.set_compression(png::Compression::Fast);
        png.write_header()?.write_image_data(&image.data)?;
        Ok(name)
    }

    fn index(&self) -> String {
        let mut html = String::from(
            "<!doctype html><meta charset=utf-8><style>body{background:#222;color:#ddd;font:14px \
             sans-serif}img{max-width:48%;margin:4px}h3{margin:24px 0 4px}</style>\n",
        );
        for group in GROUPS {
            let _ = writeln!(html, "<h1>{group}</h1>");
            for shown in self.shown.iter().filter(|s| s.group == group) {
                let _ = writeln!(
                    html,
                    "<h3>{} <small>{}</small></h3>",
                    shown.title, shown.name
                );
                for file in &shown.files {
                    let _ = write!(html, "<img loading=lazy src=\"{file}\">");
                }
            }
        }
        for (title, all) in [
            ("Panels that are not there yet", &self.placeholders),
            ("Menu items that opened nothing", &self.nothing),
        ] {
            let _ = writeln!(html, "<h1>{title} ({})</h1><ul>", all.len());
            for one in all {
                let _ = writeln!(html, "<li>{one}");
            }
            html += "</ul>\n";
        }
        html
    }
}

/// How large a picture of `size` points is.
fn pixels(size: Vec2) -> [u32; 2] {
    [size.x, size.y].map(|v| (v * SCALE).round() as u32)
}
