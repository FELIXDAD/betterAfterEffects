//! BPS's workspace (docs/packs.md): canvas, tools and panels for photo documents. The commands
//! behind it are in `bae-photo`.
//!
//! What is in the panels, dialogs and menus is written down in `windows/`
//! (docs/spec/table-windows.md); those that nobody made yet are there, and grey.

mod brushes;
mod canvas;
#[cfg(test)]
mod canvas_tests;
mod colors;
mod craft;
mod dialogs;
mod history;
mod layers;
mod names;
mod open;
mod painting;
mod pictures;
mod properties;
mod screen;
#[cfg(test)]
mod screen_tests;
mod selecting;
mod shell_part;
mod state;
mod status;
mod thumbs;
mod tools;
mod windows;

use std::sync::Arc;

use bae_app::{AppBuilder, AppModule};
use bae_ui::action::{ActionHandler, ActionInfo};
use bae_ui::craft::Craft;
use bae_ui::dock::Node;
use bae_ui::i18n::tr;
use bae_ui::menu::MenuItemSpec;
use bae_ui::{Invocation, Keymap, PanelContext, PanelKind, WorkspacePreset};

/// Id of the workspace and of the craft ([`bae_ui::Craft`]) it belongs to.
pub const WORKSPACE: &str = bae_ui::workspace::PHOTO;
/// Id of the keymap with Photoshop's shortcuts.
pub const KEYMAP: &str = "ps";
const CANVAS: &str = "ps.canvas";

/// Registers the workspace, its panels, menus and shortcuts.
#[derive(Debug, Default)]
pub struct PhotoUiModule;

impl AppModule for PhotoUiModule {
    fn name(&self) -> &str {
        "bae-ui-photo"
    }

    fn build(&self, app: &mut AppBuilder) {
        app.add_module(bae_photo::PhotoModule::default());
        app.add_module(bae_interop_photo::PhotoFilesModule);
        names_in_chinese();
        bae_ui::basics::names_in_chinese();
        let state = state::SharedPhoto::default();
        let craft: Arc<dyn Craft> = Arc::new(craft::PhotoCraft(state.clone()));
        app.insert_resource(state);
        app.insert_resource(bae_ui::own_steps::OwnSteps::default());
        let shaders = screen::Shaders::default();
        app.insert_resource(shaders.clone());
        let warm = app.register_arc::<dyn bae_gpu::WarmUp>("photo.canvas", Arc::new(shaders));
        debug_assert!(warm.is_ok(), "{warm:?}");
        let registered = app
            .register_arc::<dyn Craft>(WORKSPACE, craft)
            .and_then(|()| app.register_arc::<dyn ActionHandler>(WORKSPACE, Arc::new(Views)));
        debug_assert!(registered.is_ok(), "{registered:?}");
        let canvas = PanelKind::new("Canvas", |spawn| Box::new(canvas::Canvas::new(spawn)));
        let options = PanelKind::new("Options", |spawn| Box::new(tools::Options::new(spawn)));
        for (id, kind) in [(CANVAS, canvas), (tools::OPTIONS, options)] {
            if let Err(error) = app.register(id, kind.hidden_from_window_menu()) {
                debug_assert!(false, "panel {id}: {error}");
            }
        }
        windows::register(app);
        let part = app.register_arc::<dyn bae_ui::shell_part::ShellPart>(
            WORKSPACE,
            Arc::new(shell_part::PhotoPart),
        );
        debug_assert!(part.is_ok(), "{part:?}");
        // What the program itself has: its menu on macOS, the workspaces.
        let owner = app.current_owner();
        app.registry::<MenuItemSpec>().batch(|tx| {
            for (id, item) in bae_ui::basics::menu_items(WORKSPACE, TITLE) {
                let path: Vec<&str> = item.path.iter().map(String::as_str).collect();
                if matches!(path[..], [bae_ui::menu::APP_MENU] | ["Window", "Workspace"]) {
                    let _ = tx.register(owner.clone(), id, item);
                }
            }
        });
        // (Titles of actions, for the Keyboard Shortcuts window.)
        for (id, item) in windows::menus().items() {
            if !item.is_placeholder && ACTIONS.contains(&item.action.as_str()) {
                let info = ActionInfo {
                    title: item.title.trim_end_matches('.').to_owned(),
                    panel: None,
                };
                if let Err(error) = app.register(id.clone(), info) {
                    debug_assert!(false, "{id}: {error}");
                }
            }
        }
        if let Err(error) = app.register(WORKSPACE, workspace()) {
            debug_assert!(false, "workspace: {error}");
        }
        if let Err(error) = app.register(KEYMAP, keymap()) {
            debug_assert!(false, "keymap: {error}");
        }
    }
}

fn names_in_chinese() {
    for table in [
        ZH,
        layers::ZH,
        names::ZH,
        craft::ZH,
        status::ZH,
        history::ZH,
        brushes::ZH,
        selecting::ZH,
        canvas::ZH,
        dialogs::ZH,
        open::ZH,
    ] {
        bae_ui::i18n::register(table);
    }
}

/// Photoshop's name for the workspace it starts with.
const TITLE: &str = "Essentials";

/// What this module does itself.
// Covers in part: `ps:menu/view-1004`, `ps:menu/view-1005`, `ps:menu/view-1192`, `ps:menu/view-1190`, `ps:menu/view-1299`, `ps:menu/view-1002`: not compared with Photoshop in a window yet
const ACTIONS: &[&str] = &[
    canvas::ids::ZOOM_IN,
    canvas::ids::ZOOM_OUT,
    canvas::ids::FIT,
    canvas::ids::ACTUAL,
    canvas::ids::DOUBLE,
    canvas::ids::RULERS,
    tools::CHOOSE,
    tools::DEFAULT_COLORS,
    tools::SWAP_COLORS,
    open::OPEN,
    open::SAVE_A_COPY,
    REOPEN,
    brushes::SIZE,
    brushes::HARDNESS,
    brushes::DIGIT,
    selecting::ids::ALL,
    selecting::ids::NONE,
    selecting::ids::AGAIN,
    selecting::ids::INVERSE,
    selecting::ids::CLEAR,
    selecting::ids::FILL,
    selecting::ids::NUDGE,
];

/// The document whose tab was closed last gets one again.
const REOPEN: &str = "photo.reopen";

fn blocks(cx: &PanelContext<'_>) -> Option<bae_blocks::Blocks> {
    cx.resources.get::<bae_blocks::OpenBlocks>()?.get()
}

/// [`ACTIONS`], whatever has the focus.
#[derive(Debug)]
struct Views;

impl ActionHandler for Views {
    fn actions(&self) -> Vec<String> {
        ACTIONS.iter().map(|id| (*id).to_owned()).collect()
    }

    fn workspace(&self) -> Option<&str> {
        Some(WORKSPACE)
    }

    fn handle(&self, action: &Invocation, cx: &mut PanelContext<'_>) -> bool {
        let state = state::of(cx.resources);
        match action.id.as_str() {
            tools::CHOOSE => {
                let id = action.params.get("id").and_then(|id| id.as_str());
                tools::choose(cx, id.unwrap_or_default());
            }
            tools::DEFAULT_COLORS => {
                let mut state = state.lock();
                (state.foreground, state.background) = ([0.0; 3], [1.0; 3]);
            }
            tools::SWAP_COLORS => {
                let mut state = state.lock();
                (state.foreground, state.background) = (state.background, state.foreground);
            }
            open::OPEN => open::act(cx.resources, &action.params),
            REOPEN => {
                if !state.lock().reopen(cx.stage) {
                    cx.notice(tr("No document is closed"));
                }
            }
            open::SAVE_A_COPY => open::save_a_copy(cx),
            _ if brushes::key(&state, action, cx) => {}
            _ if selecting::act(&state, action, blocks(cx).as_ref(), cx) => {}
            // (The command of this name, with all it needs.)
            selecting::ids::CLEAR => return false,
            view => state.lock().ask(view),
        }
        true
    }
}

/// Photoshop's Essentials workspace (PS-WORKSPACE-001): the options over all, the tools in one
/// column, at the right colors, properties and layers one below the other. Of the panels only those
/// that do something, and with them the history.
fn workspace() -> WorkspacePreset {
    let right = Node::column(vec![
        (260.0, Node::tabs(&[colors::COLOR])),
        (
            250.0,
            Node::tabs(&[history::HISTORY, properties::PROPERTIES]),
        ),
        (480.0, Node::tabs(&[layers::LAYERS])),
    ]);
    let middle = Node::row(vec![
        (44.0, Node::tabs(&[tools::TOOLS])),
        (1390.0, Node::tabs(&[CANVAS])),
        (290.0, right),
    ]);
    let all = Node::column(vec![(36.0, Node::tabs(&[tools::OPTIONS])), (960.0, middle)]);
    WorkspacePreset::new(TITLE, KEYMAP, all)
        .order(0)
        .craft(WORKSPACE)
}

fn keymap() -> Keymap {
    let mut keys = bae_ui::basics::bindings();
    let mut own = windows::menus().bindings();
    own.extend(windows::tool_keys());
    own.push(bae_ui::Binding::new("D", tools::DEFAULT_COLORS));
    own.push(bae_ui::Binding::new("X", tools::SWAP_COLORS));
    for (chord, action, by) in [
        ("[", brushes::SIZE, -1),
        ("]", brushes::SIZE, 1),
        ("Shift+[", brushes::HARDNESS, -1),
        ("Shift+]", brushes::HARDNESS, 1),
    ] {
        let params = serde_json::json!({ "by": by });
        let key = bae_ui::Binding::new(chord, action);
        own.push(bae_ui::Binding { params, ..key });
    }
    for (chord, params) in [
        ("Alt+Backspace", serde_json::json!({"with": "foreground"})),
        ("Cmd+Backspace", serde_json::json!({"with": "background"})),
        (
            "Alt+Shift+Backspace",
            serde_json::json!({"with": "foreground", "keep": true}),
        ),
        (
            "Cmd+Shift+Backspace",
            serde_json::json!({"with": "background", "keep": true}),
        ),
    ] {
        let key = bae_ui::Binding::new(chord, selecting::ids::FILL);
        own.push(bae_ui::Binding { params, ..key });
    }
    for chord in ["Backspace", "Delete"] {
        own.push(bae_ui::Binding::new(chord, selecting::ids::CLEAR));
    }
    for (key, [x, y]) in [
        ("ArrowLeft", [-1, 0]),
        ("ArrowRight", [1, 0]),
        ("ArrowUp", [0, -1]),
        ("ArrowDown", [0, 1]),
    ] {
        for (shift, by) in [("", 1), ("Shift+", 10)] {
            let params = serde_json::json!({ "by": [x * by, y * by] });
            let key = bae_ui::Binding::new(&format!("{shift}{key}"), selecting::ids::NUDGE);
            own.push(bae_ui::Binding { params, ..key });
        }
    }
    for digit in 0..10 {
        let one = serde_json::json!({ "digit": digit });
        let two = serde_json::json!({ "digit": digit, "flow": true });
        for (shift, params) in [("", one), ("Shift+", two)] {
            let key = bae_ui::Binding::new(&format!("{shift}{digit}"), brushes::DIGIT);
            own.push(bae_ui::Binding { params, ..key });
        }
    }
    // (Close is the tab in front, here too.)
    keys.retain(|k| !own.iter().any(|o| o.chord == k.chord));
    keys.extend(own);
    Keymap::new("Photoshop", keys)
}

const ZH: &[(&str, &str)] = &[
    (
        "Default Foreground and Background Colors",
        "默认前景色和背景色",
    ),
    (
        "Switch Foreground and Background Colors",
        "切换前景色和背景色",
    ),
    ("{name}: not done yet", "{name}：还没做"),
    ("No document is closed", "没有关掉的文档"),
    ("Set foreground color", "设置前景色"),
    ("Set background color", "设置背景色"),
    (TITLE, "基本功能"),
    ("Canvas", "画布"),
    // What a step to undo is called: the titles of the commands.
    ("New Document", "新建文档"),
    ("Brush Stroke", "画笔描边"),
    ("Paint", "绘画"),
    ("Fill", "填充"),
    ("Clear", "清除"),
    ("Move", "移动"),
    ("Canvas Size", "画布大小"),
    ("Save Selection", "存储选区"),
    ("Open Photoshop File", "打开 Photoshop 文件"),
    ("Document Settings", "文档设置"),
    ("New Layer", "新建图层"),
    ("Layer Properties", "图层属性"),
    ("Delete Layers", "删除图层"),
    ("Layer From Background", "背景变成图层"),
    ("Arrange Layers", "排列图层"),
    ("Group Layers", "图层编组"),
    ("Ungroup Layers", "取消图层编组"),
    ("Create or Release Clipping Mask", "创建或释放剪贴蒙版"),
    ("Add Layer Mask", "添加图层蒙版"),
    ("Layer Mask Properties", "图层蒙版属性"),
    ("Delete Layer Mask", "删除图层蒙版"),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_workspace_has_all_its_panels_in_both_languages() {
        let mut builder = AppBuilder::new();
        builder
            .add_module(bae_ui::UiModule)
            .add_module(PhotoUiModule);
        let mut app = builder.build();
        let kinds = app.registry::<PanelKind>().snapshot();
        let preset = app.registry::<WorkspacePreset>().get(WORKSPACE).unwrap();
        for panel in preset.panel_ids() {
            let kind = kinds.entry(panel.kind()).expect("registered").item();
            assert!(bae_ui::i18n::has_translation(&kind.title), "{}", kind.title);
        }
        assert!(bae_ui::i18n::has_translation(&preset.title));
        let conflicts = keymap().conflicts();
        assert!(conflicts.is_empty(), "{conflicts:?}");
        // One line of a name in each menu: with two, the program would take the other one.
        let menus = app.registry::<MenuItemSpec>().snapshot();
        let mut lines = std::collections::HashSet::new();
        for (id, item) in menus.iter().map(|e| (e.id().to_string(), e.item())) {
            let shown = !item.is_placeholder && item.workspace.as_deref() == Some(WORKSPACE);
            let line = (item.path.clone(), item.title.clone());
            assert!(
                !shown || lines.insert(line),
                "{id}: {} is there twice",
                item.title
            );
        }
        assert!(!lines.is_empty());
        let commands = app.registry::<dyn bae_model::DynCommand>().snapshot();
        let titles = commands.iter().map(|c| c.item().info());
        let titles: Vec<_> = titles
            .filter(|i| i.id.starts_with("photo."))
            .map(|i| &i.title)
            .collect();
        assert!(!titles.is_empty());
        for title in titles {
            assert!(bae_ui::i18n::has_translation(title), "{title}");
        }
        assert_eq!(
            app.registry::<WorkspacePreset>().snapshot().iter().count(),
            1
        );
    }
}
