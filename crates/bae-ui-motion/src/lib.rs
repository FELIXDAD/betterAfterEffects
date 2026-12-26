//! BAE motion workspace UI (workstream 12): the After Effects-style panels of the
//! Motion workspace, registered with the shell (`bae-ui`) through its Panel API.
//!
//! | Panel id | Panel |
//! |---|---|
//! | `project` | Project: folders, comps, footage and solids (AE columns) |
//! | `composition` | Composition viewer: active comp at the current time, selection and moving, zoom, safe areas, grid |
//! | `timeline` | Timeline: layer outline with switches and Parent & Link, properties with stopwatches and values, ruler, work area, CTI, layer bars, keyframes; the Graph Editor (`graph`, Shift+F3) |
//! | `properties` | Properties (AE 2024+): the selected layer's transform, text and shape fill |
//! | `effect_controls` | Effect Controls (F3): the selected layer's effects, controls from the effect definitions |
//! | `effects` | Effects & Presets: AE's effect categories, search, double-click or drag onto a layer to apply |
//! | `preview` | Preview: play/stop, frame stepping, loop |
//! | `render_queue` | Render Queue: queued comps, output format / path / frames, render on a background thread through 04's export pipeline, progress, stop, show in Finder |
//!
//! Panels share a [`SharedSession`] app resource (active comp, current time,
//! selection, playback); it holds view state only. All project changes are
//! commands (`bae-motion` and `bae-model`), run by the shell after the frame.
//! AE shortcuts are added to the shell's `ae` keymap ([`actions::bindings`]).
//!
//! The viewer renders through 04's GPU compositor when the app has a GPU context
//! (`gpu_preview`), and falls back to a simplified vector preview ([`render`])
//! without one (tests, headless hosts).

pub mod actions;
pub mod ae_panels;
mod ae_shells;
pub mod artwork;
mod assist;
mod audio_analysis;
pub mod catalog;
mod common;
mod comp_effects;
mod content_aware_fill;
mod context_menu;
mod data_layers;
pub mod dates;
pub mod demo;
pub mod dialogs;
pub mod disk_frames;
mod display_color;
mod drag_feedback;
pub mod effects;
mod effects_in_use;
mod essential_graphics;
mod expr;
mod expr_menu;
mod flowchart;
pub mod footage_panel;
mod footage_status;
mod frame_cost;
mod gpu_preview;
mod graph;
mod i18n;
pub mod import;
mod interop;
mod item_keys;
mod layer_panel;
mod layer_styles;
mod live_preview;
mod masks;
mod media_browser;
mod media_library;
pub mod menus;
mod model_layers;
pub mod origin;
mod pace_log;
mod packed;
mod paint_panels;
mod panel_columns;
mod panels;
mod path_menu;
mod path_nulls;
mod playback;
mod prefs;
mod presets;
mod vision_bake;
pub use presets::{RecentPresets, register_preset_index, register_recent_presets};
pub use vision_bake::last_failure as generation_failure;
pub mod presence;
mod preview_snapshot;
pub mod progress_metadata;
mod project;
mod props;
mod remote_drag;
mod render;
pub mod render_queue;
pub mod scopes;
pub mod script_services;
pub mod scripts;
mod scriptui;
pub mod session;
pub use remote_drag::DragSample;
mod source_view_menu;
mod text_outlines;
mod timeline;
pub mod tools;
mod tracker;
#[cfg(windows)]
pub use tracker::prepare_distribution;
pub use tracker::project_opened as end_tracking;
mod viewer;
mod vr_editor;
pub mod why;
mod workspaces;

use bae_app::{AppBuilder, AppModule};
use bae_ui::{ActionHandler, ActionInfo, KeymapBindings, MenuItemSpec, PanelKind};

pub use ae_panels::character::installed_fonts_changed;
pub use dialogs::ae_import::{ae_effect_lookup, text as ae_import_text};
pub use dialogs::{MotionDialogs, SharedDialogs};
pub use display_color::{ExtendedDisplay, set_extended_display};
pub use gpu_preview::{PreviewEffects, PreviewSources};
pub use import::auto_reload::check_opened as check_opened_footage;
pub use panels::{EffectControlsPanel, PreviewPanel, PropertiesPanel};
pub use project::ProjectPanel;
pub use render_queue::{RenderQueuePanel, SharedRenderQueue};
pub use session::{Session, SharedSession};
pub use timeline::TimelinePanel;
pub use tools::{SharedTools, Tool};
pub use viewer::{CompositionViewer, request_smart_zoom};

/// The localized name of attribute `attr` of `path` as the Timeline shows it
/// ("Position", an effect's parameter name): for notices about an edit.
pub fn attr_display_name(
    stage: &bae_model::Stage,
    path: &bae_model::PrimPath,
    attr: &str,
) -> String {
    let view = stage.prim(path);
    if let Some(id) = attr
        .strip_prefix("param:")
        .and_then(|n| n.parse::<u32>().ok())
        && let Some(match_name) = view
            .as_ref()
            .and_then(|v| v.value("match_name"))
            .and_then(|m| m.as_str())
        && let Some(label) = effects::param_label_of(match_name, id)
    {
        return label;
    }
    common::attr_label(view.as_ref().and_then(|v| v.prim_type()), attr, false)
}

/// What each module registers itself: its Chinese strings (`ZH`) and panels.
/// A new module adds its `register` here, nothing else (new panels at the end
/// of the panel group).
const MODULES: &[fn(&mut AppBuilder)] = &[
    i18n::register,
    // Panels, in the Window menu's former registration order.
    project::register,
    viewer::register,
    timeline::register,
    panels::register,
    effects::register,
    essential_graphics::register,
    render_queue::register,
    layer_panel::register,
    content_aware_fill::register,
    tracker::register,
    ae_panels::register,
    presets::register,
    scopes::register,
    media_browser::register,
    flowchart::register,
    footage_panel::register,
    progress_metadata::register,
    paint_panels::register,
    path_nulls::register,
    vr_editor::register,
    assist::register,
    // Chinese strings only.
    actions::register,
    context_menu::register,
    dialogs::register,
    graph::register,
    import::register,
    menus::register,
];

/// Registers `kind` as panel `id`, replacing the shell's placeholder if it was
/// registered first.
pub(crate) fn register_panel(app: &mut AppBuilder, id: &str, kind: PanelKind) {
    let owner = app.current_owner();
    app.registry::<PanelKind>().batch(|tx| {
        let _ = tx.replace(owner, id, std::sync::Arc::new(kind));
    });
}

/// App module: the motion commands ([`bae_motion::MotionModule`]) plus the panels,
/// shortcuts and session of the Motion workspace.
#[derive(Debug, Default)]
pub struct MotionUiModule;

/// What of this crate programs without a window need (`bae-cli`): the script services
/// (`app.*` of scripts: files, footage, render queue, sampled pictures) and the words
/// they answer with. No panels, menus or shortcuts.
#[derive(Debug, Default)]
pub struct WindowlessModule;

impl AppModule for WindowlessModule {
    fn name(&self) -> &str {
        "bae-ui-motion-windowless"
    }

    fn build(&self, app: &mut AppBuilder) {
        app.add_module(bae_motion::MotionModule);
        app.add_module(bae_script::ScriptModule);
        for table in [
            scripts::ZH,
            scriptui::ZH,
            effects::ZH,
            render_queue::ZH,
            import::ZH,
            dialogs::ZH,
            dialogs::ae_import::ZH,
            dialogs::photoshop_layers::ZH,
        ] {
            bae_ui::i18n::register(table);
        }
        bae_ui::i18n::register(catalog::menu_zh());
        i18n::register(app);
        effects::register_i18n();
        app.insert_resource(SharedSession::default());
        app.insert_resource(SharedRenderQueue::default());
        let session = app.resource::<SharedSession>().expect("just inserted");
        let view: std::sync::Arc<dyn bae_script::ScriptView> =
            std::sync::Arc::new(session.downgrade());
        app.insert_resource(view);
        app.insert_resource(bae_script::ScriptWindows::default());
        render_queue::register_templates(app);
        script_services::install_windowless(app);
    }

    fn finish(&self, app: &mut AppBuilder) {
        publish_effects(app);
    }
}

/// The app's effects, for this crate and for expressions, which name an effect's
/// parameters (`effect("Gaussian Blur")("Blurriness")`).
fn publish_effects(app: &mut AppBuilder) -> effects::EffectRegistries {
    let registries = effects::EffectRegistries {
        defs: app.registry::<bae_model::EffectDef>(),
        infos: app.registry::<bae_effects::EffectInfo>(),
    };
    // Process-wide copy for code without resources (timeline labels). An
    // app without effect modules (tests) must not replace a real one.
    if !registries.defs.is_empty() {
        effects::set_global(registries.clone());
    }
    app.insert_resource(registries.clone());
    registries
}

impl AppModule for MotionUiModule {
    fn name(&self) -> &str {
        "bae-ui-motion"
    }

    fn build(&self, app: &mut AppBuilder) {
        app.add_module(bae_motion::MotionModule);
        app.add_module(bae_script::ScriptModule);
        bae_ui::i18n::register(scripts::ZH);
        bae_ui::i18n::register(scriptui::ZH);
        // Every module registers its own Chinese strings and panels.
        for register in MODULES {
            register(app);
        }
        bae_ui::i18n::register(tools::ZH);
        bae_ui::i18n::register(catalog::menu_zh());
        bae_ui::i18n::register(ae_panels::ZH);
        bae_ui::i18n::register(ae_shells::ZH);
        // The Character panel's font list, scanned before it is first opened.
        ae_panels::character::prewarm();
        effects::register_i18n();
        bae_ui::i18n::register(text_outlines::ZH);
        bae_ui::i18n::register(dialogs::auto_trace::ZH);
        bae_ui::i18n::register(dialogs::photoshop_layers::ZH);
        bae_ui::i18n::register(data_layers::ZH);
        bae_ui::i18n::register(model_layers::ZH);
        bae_ui::i18n::register(why::ZH);
        // A shared project's other people: marks in the panels, Window ▸
        // Collaborators.
        bae_ui::i18n::register(presence::ZH);
        if app.resource::<bae_ui::presence::Collaborators>().is_none() {
            app.insert_resource(bae_ui::presence::Collaborators::default());
        }
        register_panel(
            app,
            "collaborators",
            PanelKind::new("Collaborators", |_| Box::new(presence::CollaboratorsPanel)),
        );
        layer_styles::register_i18n();
        if app.resource::<SharedSession>().is_none() {
            app.insert_resource(SharedSession::default());
        }
        if app
            .resource::<std::sync::Arc<footage_status::Found>>()
            .is_none()
        {
            app.insert_resource(std::sync::Arc::new(footage_status::Found::default()));
        }
        if app.resource::<common::ActionEval>().is_none() {
            app.insert_resource(common::ActionEval::default());
        }
        let session = app
            .resource::<SharedSession>()
            .expect("motion session")
            .clone();
        // Weak: `script.run` keeps it, and the session owns the audio output.
        app.insert_resource::<std::sync::Arc<dyn bae_script::ScriptView>>(std::sync::Arc::new(
            session.downgrade(),
        ));
        // Space should play sound as soon as the window is up, GPU or not.
        session.start_audio();
        let _ = app.register_arc::<dyn bae_gpu::WarmUp>(
            "bae.media/audio-output",
            std::sync::Arc::new(session.downgrade()),
        );
        if app.resource::<SharedTools>().is_none() {
            app.insert_resource(SharedTools::default());
        }
        if app.resource::<SharedRenderQueue>().is_none() {
            app.insert_resource(SharedRenderQueue::default());
        }
        if app.resource::<SharedDialogs>().is_none() {
            app.insert_resource(SharedDialogs::default());
        }
        let dialogs: std::sync::Arc<dyn bae_ui::DialogHost> = std::sync::Arc::new(MotionDialogs);
        let _ = app.register_arc::<dyn bae_ui::DialogHost>("bae-ui-motion", dialogs);
        let owner = app.current_owner();
        // AE's other Window-menu panels: outlines until a module implements them.
        ae_shells::register(app);
        let actions = app.registry::<ActionInfo>();
        actions.batch(|tx| {
            for (id, title) in actions::ACTIONS
                .iter()
                .chain(effects::ACTIONS)
                .chain(text_outlines::TITLES)
            {
                if !tx.contains(id) {
                    let _ = tx.register(owner.clone(), *id, ActionInfo::new(*title));
                }
            }
        });
        let _ = app.register::<KeymapBindings>("motion", actions::bindings());
        // Tools: the toolbar of the `ae` keymap, tool shortcuts and their handler.
        let _ = app.register::<KeymapBindings>("motion.tools", tools::keymap_bindings());
        actions.batch(|tx| {
            for (id, title) in tools::actions() {
                if !tx.contains(id) {
                    let _ = tx.register(owner.clone(), id, ActionInfo::new(title));
                }
            }
        });
        let shared_tools = app.resource::<SharedTools>().cloned().unwrap_or_default();
        // Window ▸ Tools (Cmd/Ctrl+1): the toolbar in a panel, same current tool.
        let panel_tools = shared_tools.clone();
        let tools_panel = PanelKind::new("Tools", move |_| {
            Box::new(ae_shells::ToolsPanel::new(panel_tools.clone()))
        });
        app.registry::<PanelKind>().batch(|tx| {
            let _ = tx.replace(owner.clone(), "tools", std::sync::Arc::new(tools_panel));
        });
        let toolbar: std::sync::Arc<dyn bae_ui::Toolbar> =
            std::sync::Arc::new(tools::toolbar::AeToolbar::new(shared_tools));
        let _ = app.register_arc::<dyn bae_ui::Toolbar>(bae_ui::presets::AE_KEYMAP, toolbar);
        let tool_actions: std::sync::Arc<dyn ActionHandler> =
            std::sync::Arc::new(tools::ToolActions);
        let _ = app.register_arc::<dyn ActionHandler>("bae-ui-motion.tools", tool_actions);
        let variants = app.registry::<bae_ui::CommandVariant>();
        variants.batch(|tx| {
            for (id, variant) in actions::variants().into_iter().chain(tools::variants()) {
                let _ = tx.register(owner.clone(), id, variant);
            }
        });
        // Menus and the global handler: AE shortcuts and menu items work whichever
        // panel has focus.
        let handler: std::sync::Arc<dyn ActionHandler> = std::sync::Arc::new(menus::MotionActions);
        let _ = app.register_arc::<dyn ActionHandler>("bae-ui-motion", handler);
        let _ = app.register_arc::<dyn ActionHandler>(
            "bae-ui-motion.presence",
            std::sync::Arc::new(presence::PresenceActions),
        );
        let _ = app.register_arc::<dyn ActionHandler>(
            "bae-ui-motion.layer-styles",
            std::sync::Arc::new(layer_styles::Actions),
        );
        let _ = app.register_arc::<dyn ActionHandler>(
            "bae-ui-motion.text-outlines",
            std::sync::Arc::new(text_outlines::Actions),
        );
        let _ = app.register_arc::<dyn ActionHandler>(
            "bae-ui-motion.data-layers",
            std::sync::Arc::new(data_layers::Actions),
        );
        let effect_actions: std::sync::Arc<dyn ActionHandler> =
            std::sync::Arc::new(effects::EffectActions);
        let _ = app.register_arc::<dyn ActionHandler>("bae-ui-motion.effects", effect_actions);
        // File ▸ Scripts: Run Script File…, Install Script File…, installed scripts.
        let scripts_dir = app
            .resource::<bae_platform::AppDirs>()
            .map(|d| d.data.join("Scripts"));
        scriptui::install(app, scripts_dir.as_deref());
        script_services::install(app);
        let menu = app.registry::<MenuItemSpec>();
        if let Some(dir) = &scripts_dir {
            scripts::register_menu(&menu, &owner, dir);
        }
        let _ = app.register("script_editor", scripts::editor_panel());
        let editor = MenuItemSpec::new(
            &["File", "Scripts"],
            "Open Script Editor...",
            "motion.file.script_editor",
        )
        .workspace(menus::WORKSPACE)
        .at(vec![
            bae_ui::menu::MenuPos::new(i32::MAX, i32::MAX),
            bae_ui::menu::MenuPos::new(0, 3),
        ]);
        let _ = app.register("motion.file.script_editor", editor);
        let recent = scripts::RecentScripts::load(
            app.resource::<bae_platform::AppDirs>()
                .map(|d| d.config_file("recent-scripts.json")),
        );
        recent.publish(&menu, &owner);
        recent.check_files();
        let script_actions: std::sync::Arc<dyn ActionHandler> =
            std::sync::Arc::new(scripts::ScriptActions {
                recent: std::sync::Mutex::new(recent),
                dir: scripts_dir,
                menu,
                owner: owner.clone(),
                panels: app.registry::<PanelKind>(),
                windows: app
                    .resource::<bae_script::ScriptWindows>()
                    .cloned()
                    .unwrap_or_default(),
            });
        let _ = app.register_arc::<dyn ActionHandler>("bae-ui-motion.scripts", script_actions);
        let menu = app.registry::<MenuItemSpec>();
        menu.batch(|tx| {
            for (id, item) in menus::items() {
                if !tx.contains(&id) {
                    let _ = tx.register(owner.clone(), id, item);
                }
            }
        });
        // Plug-in effects load after startup (AE plug-ins in the background):
        // the Effect menu follows the effect registry.
        let defs = app.registry::<bae_model::EffectDef>();
        effects::publish_plugin_menu(&defs, &menu, &owner, menus::WORKSPACE);
        let watched = defs.clone();
        defs.subscribe(move |_| {
            effects::publish_plugin_menu(&watched, &menu, &owner, menus::WORKSPACE);
        });
    }

    fn finish(&self, app: &mut AppBuilder) {
        // AE's predefined workspaces (a module may have registered one already).
        let presets = app.registry::<bae_ui::WorkspacePreset>();
        for (id, preset) in workspaces::presets() {
            if !presets.snapshot().contains(id) {
                let _ = app.register(id, preset);
            }
        }
        // AE's shortcuts for the AE commands other modules handle (registered in
        // their `build`): bound now that every handler is known.
        let handled = bae_ui::menu::handled_actions(
            &app.registry::<dyn ActionHandler>().snapshot(),
            &app.registry::<ActionInfo>().snapshot(),
            &app.registry::<PanelKind>().snapshot(),
        );
        let taken: Vec<bae_ui::Binding> = app
            .registry::<KeymapBindings>()
            .snapshot()
            .iter()
            .filter(|e| e.item().keymap == bae_ui::presets::AE_KEYMAP)
            .flat_map(|e| e.item().bindings.clone())
            .collect();
        let late = actions::late_bindings(&handled, &taken);
        app.insert_resource(context_menu::HandledActions(std::sync::Arc::new(
            handled.clone(),
        )));
        if !late.is_empty() {
            let _ = app.register::<KeymapBindings>(
                "motion.ae",
                KeymapBindings::new(bae_ui::presets::AE_KEYMAP, late)
                    .for_workspace(menus::WORKSPACE),
            );
        }
        // Layer sources other modules registered (05's shape layers …) for the
        // viewer's GPU preview.
        let sources = app.registry::<dyn bae_render::SourceProvider>();
        app.insert_resource(PreviewSources(sources));
        // Effects (07's built-ins, plugins) for the viewer and the render queue.
        let effect_impls = app.registry::<dyn bae_render::Effect>();
        app.insert_resource(PreviewEffects(effect_impls));
        // Effect definitions for the Effect menu and the effect panels.
        let registries = publish_effects(app);
        // Pseudo effects' definitions, from the projects that carry them.
        let _ = app.register_arc::<dyn bae_ui::DialogHost>(
            "effects.pseudo",
            std::sync::Arc::new(effects::pseudo::PseudoDefs::new(registries.defs.clone())),
        );
        // Old projects' parameters that have another id today.
        let _ = app.register_arc::<dyn bae_ui::DialogHost>(
            "effects.renumber",
            std::sync::Arc::new(effects::renumber::Renumber::new(registries.defs.clone())),
        );
    }
}

#[cfg(test)]
mod tests;
