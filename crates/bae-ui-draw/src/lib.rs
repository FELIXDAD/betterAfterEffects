//! BAI's workspace (docs/packs.md): canvas, tools and panels for drawing. The commands
//! behind it are in `bae-draw`.
//!
//! Panels register themselves as `PanelKind` under the ids the layout below uses, menu items and
//! shortcuts as in `docs/spec/ui-shell.md`. Those that are still to come are placeholders.

mod canvas;
mod layers;
mod names;
mod objects;
mod open;
mod state;

use std::sync::Arc;

use bae_app::{AppBuilder, AppModule};
use bae_model::{CommandRegistry, DynCommand};
use bae_ui::action::{ActionHandler, ActionInfo, ids};
use bae_ui::dock::Node;
use bae_ui::menu::{MenuItemSpec, MenuPos};
use bae_ui::{Binding, Invocation, Keymap, PanelContext, PanelKind, WorkspacePreset};

/// Id of the workspace.
pub const WORKSPACE: &str = "draw";
/// Id of the keymap with Illustrator's shortcuts.
pub const KEYMAP: &str = "ai";

/// Registers the workspace, its panels, menus and shortcuts.
#[derive(Debug, Default)]
pub struct DrawUiModule;

impl AppModule for DrawUiModule {
    fn name(&self) -> &str {
        "bae-ui-draw"
    }

    fn build(&self, app: &mut AppBuilder) {
        app.add_module(bae_draw::DrawModule);
        register_opening(app);
        bae_ui::i18n::register(ZH);
        bae_ui::i18n::register(layers::ZH);
        bae_ui::i18n::register(names::ZH);
        bae_ui::i18n::register(objects::ZH);
        bae_ui::i18n::register(open::ZH);
        bae_ui::basics::register(app, WORKSPACE, TITLE);
        app.insert_resource(state::SharedDraw::default());
        if let Err(error) = app.register_arc::<dyn ActionHandler>(WORKSPACE, Arc::new(Views)) {
            debug_assert!(false, "actions: {error}");
        }
        for (id, title) in PANELS {
            let kind = match *id {
                "canvas" => PanelKind::new(*title, |spawn| Box::new(canvas::Canvas::new(spawn))),
                // Covers in part: `ai:panel/AdobeLayerPalette1`: no selecting, dragging, thumbnails, panel menu, layer options
                "draw_layers" => {
                    let new =
                        |spawn: &bae_ui::PanelSpawn<'_>| Box::new(layers::Layers::new(spawn)) as _;
                    PanelKind::new(*title, new).edits_project()
                }
                _ => PanelKind::placeholder(*title),
            };
            if let Err(error) = app.register(*id, kind) {
                debug_assert!(false, "panel {id}: {error}");
            }
        }
        // Covers in part: `ai:menu/zoomin`, `ai:menu/zoomout`: not compared with Illustrator in a window yet
        // Covers in part: `ai:menu/fitin`, `ai:menu/fitall`: the first artboard, there is no active one yet
        // Covers in part: `ai:menu/actualsize`, `ai:menu/ruler`: not compared with Illustrator in a window yet
        for (order, (id, title, key)) in VIEWS.iter().enumerate() {
            let info = ActionInfo {
                title: (*title).to_owned(),
                panel: None,
            };
            let item = MenuItemSpec::new(&["View"], *title, *id)
                .at(vec![MenuPos::new(order as i32 / 5, order as i32)])
                .workspace(WORKSPACE);
            let registered = app
                .register(*id, info)
                .and_then(|()| app.register(*id, item));
            if let Err(error) = registered {
                debug_assert!(false, "{id} ({key}): {error}");
            }
        }
        for (order, item) in objects::ITEMS.iter().enumerate() {
            let menu = match item.menu[0] {
                "Edit" => 1,
                "Object" => 2,
                _ => 4,
            };
            let order = order as i32;
            let own = MenuPos::new(if menu == 1 { 2 } else { order / 6 }, order);
            let mut levels = vec![MenuPos::new(0, menu)];
            levels.extend(vec![own; item.menu.len()]);
            let mut spec = MenuItemSpec::new(item.menu, item.title, item.id)
                .at(levels)
                .workspace(WORKSPACE);
            spec.title_zh = Some(item.title_zh.to_owned());
            if item.needs {
                spec = spec.enabled_when(|cx| objects::has_selection(cx.stage, cx.resources));
            }
            let info = ActionInfo {
                title: item.title.to_owned(),
                panel: None,
            };
            let registered = app
                .register(item.id, info)
                .and_then(|()| app.register(item.id, spec));
            if let Err(error) = registered {
                debug_assert!(false, "{}: {error}", item.id);
            }
        }
        // Covers in part: `ai:menu/open`: .ai files only, from a menu item of its own
        let open = MenuItemSpec::new(&["File"], "Open Illustrator File...", open::OPEN)
            .at(vec![MenuPos::new(0, 0), MenuPos::new(0, 1)])
            .workspace(WORKSPACE);
        let info = ActionInfo {
            title: "Open Illustrator File...".to_owned(),
            panel: None,
        };
        let registered = app
            .register(open::OPEN, info)
            .and_then(|()| app.register(open::OPEN, open));
        if let Err(error) = registered {
            debug_assert!(false, "open: {error}");
        }
        if let Err(error) = app.register(WORKSPACE, workspace()) {
            debug_assert!(false, "workspace: {error}");
        }
        if let Err(error) = app.register(KEYMAP, keymap()) {
            debug_assert!(false, "keymap: {error}");
        }
    }
}

/// The command that makes a document of an .ai file ([`open`]).
fn register_opening(app: &mut AppBuilder) {
    let mut own = CommandRegistry::new();
    if own.register(bae_interop_ai::OpenDrawing).is_err() {
        return;
    }
    let owner = app.current_owner();
    app.registry::<dyn DynCommand>().batch(|tx| {
        for id in own.infos().map(|i| i.id.clone()).collect::<Vec<_>>() {
            if let Some(command) = own.get(&id) {
                let _ = tx.register_arc(owner.clone(), id, command.clone());
            }
        }
    });
}

/// Illustrator's name for the workspace it starts with.
const TITLE: &str = "Essentials";

/// The panels: those that are not there yet are placeholders in the Window menu.
const PANELS: &[(&str, &str)] = &[
    ("draw_tools", "Tools"),
    ("canvas", "Canvas"),
    ("draw_properties", "Properties"),
    ("draw_layers", "Layers"),
];

/// What the View menu does with the canvas, and Illustrator's keys for it.
const VIEWS: &[(&str, &str, &str)] = &[
    (canvas::ids::ZOOM_IN, "Zoom In", "Cmd+="),
    (canvas::ids::ZOOM_OUT, "Zoom Out", "Cmd+-"),
    (canvas::ids::FIT_ARTBOARD, "Fit Artboard in Window", "Cmd+0"),
    (canvas::ids::FIT_ALL, "Fit All in Window", "Cmd+Alt+0"),
    (canvas::ids::ACTUAL_SIZE, "Actual Size", "Cmd+1"),
    (canvas::ids::RULERS, "Show or Hide Rulers", "Cmd+R"),
];

/// [`VIEWS`], whatever has the focus.
#[derive(Debug)]
struct Views;

impl ActionHandler for Views {
    fn actions(&self) -> Vec<String> {
        let views = VIEWS.iter().map(|(id, ..)| *id);
        let objects = objects::ITEMS.iter().map(|i| i.id);
        let all = views.chain(objects).chain([open::OPEN]);
        all.map(str::to_owned).collect()
    }

    fn workspace(&self) -> Option<&str> {
        Some(WORKSPACE)
    }

    fn handle(&self, action: &Invocation, cx: &mut PanelContext<'_>) -> bool {
        if action.id == open::OPEN {
            open::ask(cx.resources);
        } else if !objects::act(&action.id, cx) {
            state::of(cx.resources).lock().ask(&action.id);
        }
        true
    }
}

/// Illustrator's Essentials workspace, with those of its panels that are there: the tools go on
/// the left and the properties before the layers once they are more than a placeholder.
fn workspace() -> WorkspacePreset {
    WorkspacePreset::new(
        TITLE,
        KEYMAP,
        Node::row(vec![
            (1442.0, Node::tabs(&["canvas"])),
            (280.0, Node::tabs(&["draw_layers"])),
        ]),
    )
    .order(0)
}

fn keymap() -> Keymap {
    let mut keys = bae_ui::basics::bindings();
    keys.extend([
        Binding::new("Cmd+N", ids::NEW_PROJECT),
        Binding::new("Cmd+Alt+S", ids::SAVE_A_COPY),
        Binding::new("Cmd+K", bae_ui::settings::ACTION)
            .params(serde_json::json!({ "page": "startup_repair" })),
        Binding::new("Cmd+Alt+Shift+K", ids::KEYBOARD_SHORTCUTS),
    ]);
    keys.extend(VIEWS.iter().map(|(id, _, key)| Binding::new(key, id)));
    let objects = objects::ITEMS.iter().filter(|i| !i.key.is_empty());
    keys.extend(objects.map(|i| Binding::new(i.key, i.id)));
    keys.push(Binding::new("Backspace", "draw.clear").when("canvas"));
    Keymap::new("Illustrator", keys)
}

const ZH: &[(&str, &str)] = &[
    (TITLE, "基本功能"),
    ("Canvas", "画布"),
    ("Layers", "图层"),
    ("View", "视图"),
    ("Preview", "预览"),
    ("Zoom In", "放大"),
    ("Zoom Out", "缩小"),
    ("Fit Artboard in Window", "画板适合窗口大小"),
    ("Fit All in Window", "全部适合窗口大小"),
    ("Actual Size", "实际大小"),
    ("Show or Hide Rulers", "显示或隐藏标尺"),
    // What a step to undo is called: the titles of the commands.
    ("New Document", "新建文档"),
    ("Document Setup", "文档设置"),
    ("New Artboard", "新建画板"),
    ("Artboard Options", "画板选项"),
    ("Delete Artboards", "删除画板"),
    ("Rearrange All Artboards", "重新排列所有画板"),
    ("New Artwork Layer", "新建图层"),
    ("Create Artwork", "新建图稿"),
    ("Layer and Object Options", "图层和对象选项"),
    ("Delete Artwork", "删除图稿"),
    ("Transform Objects", "变换对象"),
    ("Change Appearance", "更改外观"),
    ("Edit Outline", "编辑路径"),
    ("Arrange Objects", "排列对象"),
    ("Group Objects", "编组"),
    ("Ungroup Objects", "取消编组"),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_workspace_has_all_its_panels_in_both_languages() {
        let mut builder = AppBuilder::new();
        builder
            .add_module(bae_ui::UiModule)
            .add_module(DrawUiModule);
        let mut app = builder.build();
        let kinds = app.registry::<PanelKind>().snapshot();
        let preset = app.registry::<WorkspacePreset>().get(WORKSPACE).unwrap();
        for panel in preset.panel_ids() {
            let kind = kinds.entry(panel.kind()).expect("registered").item();
            assert!(bae_ui::i18n::has_translation(&kind.title), "{}", kind.title);
        }
        assert!(bae_ui::i18n::has_translation(&preset.title));
        assert!(keymap().conflicts().is_empty());
        let commands = app.registry::<dyn bae_model::DynCommand>().snapshot();
        let own = |id: &str| {
            ["drawing.", "artboard.", "art."]
                .iter()
                .any(|p| id.starts_with(p))
        };
        let titles = commands.iter().map(|c| c.item().info());
        let titles: Vec<_> = titles.filter(|i| own(&i.id)).map(|i| &i.title).collect();
        assert!(!titles.is_empty());
        for title in titles {
            assert!(bae_ui::i18n::has_translation(title), "{title}");
        }
        // Nothing of the Motion workspace comes along.
        assert_eq!(
            app.registry::<WorkspacePreset>().snapshot().iter().count(),
            1
        );
        assert_eq!(app.registry::<Keymap>().snapshot().iter().count(), 1);
    }
}
