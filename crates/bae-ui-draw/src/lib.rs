//! BAI's workspace (docs/packs.md): canvas, tools and panels for drawing. The commands
//! behind it are in `bae-draw`.
//!
//! Panels register themselves as `PanelKind` under the ids the layout below uses, menu items and
//! shortcuts as in `docs/spec/ui-shell.md`. Those that are still to come are placeholders.

mod adjust;
mod appearance;
mod artboards;
mod blends;
mod brushes;
mod canvas;
mod clip;
mod colors;
mod context;
mod control;
mod craft;
mod documents;
mod edits;
mod effects;
mod envelopes;
mod export;
mod find;
mod glyph_panel;
mod gradient;
mod guide;
mod i18n;
mod info;
mod layers;
mod links;
mod live;
mod live_paints;
mod masks;
mod names;
mod objects;
mod open;
mod package;
mod paint;
mod pattern_options;
mod prefs;
mod previews;
mod raster;
mod recolor;
mod repeats;
mod same;
mod save;
mod screens;
mod selected;
mod shell_part;
mod state;
mod styles;
mod swatches;
mod symbols;
#[cfg(test)]
mod testing;
mod texts;
mod tidy;
mod tool_options;
mod tools;
mod trace;
mod type_panels;
mod windows;

use std::sync::Arc;

use bae_app::{AppBuilder, AppModule};
use bae_blocks::OpenBlocks;
use bae_model::{CommandRegistry, DynCommand};
use bae_ui::action::{ActionHandler, ActionInfo};
use bae_ui::dock::Node;
use bae_ui::menu::MenuItemSpec;
use bae_ui::{Binding, Invocation, Keymap, PanelContext, PanelKind, WorkspacePreset};

/// Id of the workspace and of the craft ([`bae_ui::Craft`]) it belongs to.
pub const WORKSPACE: &str = bae_ui::workspace::DRAW;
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
        i18n::register();
        register_opening(app);
        // (The first text and the menu of fonts do not wait for them.)
        let read = std::thread::Builder::new().name("bae-draw-fonts".into());
        if let Err(error) = read.spawn(bae_ui_panels::fonts::read) {
            tracing::warn!(%error, "the fonts are not read");
        }
        let state = state::SharedDraw::default();
        let craft = Arc::new(craft::DrawCraft::new(state.clone()));
        if let Err(error) = app.register_arc::<dyn bae_ui::Craft>(WORKSPACE, craft) {
            debug_assert!(false, "craft: {error}");
        }
        let control = Arc::new(control::ControlBar::new(state.clone()));
        if let Err(error) = app.register_arc::<dyn bae_ui::toolbar::Toolbar>(KEYMAP, control) {
            debug_assert!(false, "control: {error}");
        }
        app.insert_resource(state);
        let saving = save::Saving::default();
        app.insert_resource(saving.clone());
        let saving = Arc::new(saving);
        if let Err(error) = app.register_arc::<dyn bae_ui::dialog::DialogHost>("draw.save", saving)
        {
            debug_assert!(false, "save: {error}");
        }
        app.insert_resource(screens::Screens::default());
        app.insert_resource(previews::Previews::default());
        let exporting = export::Exporting::default();
        app.insert_resource(exporting.clone());
        let exporting = Arc::new(exporting);
        let host = app.register_arc::<dyn bae_ui::dialog::DialogHost>("draw.export", exporting);
        if let Err(error) = host {
            debug_assert!(false, "export: {error}");
        }
        let part = Arc::new(shell_part::DrawPart);
        if let Err(error) = app.register_arc::<dyn bae_ui::shell_part::ShellPart>(WORKSPACE, part) {
            debug_assert!(false, "shell: {error}");
        }
        if let Err(error) = app.register_arc::<dyn ActionHandler>(WORKSPACE, Arc::new(Views)) {
            debug_assert!(false, "actions: {error}");
        }
        let canvas = PanelKind::new("Canvas", |spawn| Box::new(canvas::Canvas::new(spawn)));
        if let Err(error) = app.register("canvas", canvas.hidden_from_window_menu()) {
            debug_assert!(false, "canvas: {error}");
        }
        // Covers in part: `ai:menu/zoomin`, `ai:menu/zoomout`: not compared with Illustrator in a window yet
        // Covers in part: `ai:menu/fitin`, `ai:menu/fitall`: not compared with Illustrator in a window yet
        // Covers in part: `ai:menu/actualsize`, `ai:menu/ruler`: not compared with Illustrator in a window yet
        // Covers in part: `ai:menu/open`: .ai files and projects, not the other formats Illustrator reads
        windows::register(app);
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
            let known = item.action.starts_with("draw.") && !item.is_placeholder;
            if known && handled(&item.action) {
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

/// The commands that make a document of a file ([`open`]) and place pictures and artwork.
fn register_opening(app: &mut AppBuilder) {
    let blocks = match app.resource::<OpenBlocks>() {
        Some(there) => there.clone(),
        None => {
            let new = OpenBlocks::default();
            app.insert_resource(new.clone());
            new
        }
    };
    let keep = move |of: &str, own: &[u8]| open::keep(Some(&blocks), of, own);
    let mut own = CommandRegistry::new();
    if own
        .register(bae_interop_ai::OpenDrawing(Some(Arc::new(keep))))
        .is_err()
    {
        return;
    }
    let relink = own.register(bae_interop_ai::place::RelinkArt);
    if relink.is_err() || own.register(bae_interop_ai::place::PlaceArt).is_err() {
        return;
    }
    if own.register(bae_interop_ai::trace::TraceArt).is_err()
        || own.register(bae_interop_ai::PlaceArtwork).is_err()
        || own.register(bae_interop_ai::SetColorMode).is_err()
    {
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

/// The panels with code of their own, by their names in the tables.
const PROPERTIES: &str = "ai.properties";
const LAYERS: &str = "ai.layers";

/// What the canvas does itself.
const VIEWS: &[&str] = &[
    canvas::ids::ZOOM_IN,
    canvas::ids::ZOOM_OUT,
    canvas::ids::FIT_ARTBOARD,
    canvas::ids::FIT_ALL,
    canvas::ids::ACTUAL_SIZE,
    canvas::ids::RULERS,
    canvas::ids::SMART_GUIDES,
    canvas::ids::SNAP_TO_POINT,
    canvas::ids::GUIDES_SHOW,
    canvas::ids::GUIDES_LOCK,
    canvas::ids::GUIDES_MAKE,
    canvas::ids::GUIDES_RELEASE,
    canvas::ids::GUIDES_CLEAR,
];

/// Whether this module does it.
fn handled(action: &str) -> bool {
    let files = [open::OPEN, open::PLACE, save::SAVE, control::TOGGLE];
    VIEWS.contains(&action)
        || canvas::ids::VIEWING.contains(&action)
        || files.contains(&action)
        || export::ACTIONS.contains(&action)
        || effects::actions().any(|id| id == action)
        || action == find::NEXT
        || objects::all_items().any(|i| i.id == action)
}

/// [`VIEWS`], whatever has the focus.
#[derive(Debug)]
struct Views;

impl ActionHandler for Views {
    fn actions(&self) -> Vec<String> {
        let views = VIEWS.iter().chain(canvas::ids::VIEWING).copied();
        let objects = objects::all_items().map(|i| i.id);
        let all = views
            .chain(objects)
            .chain(clip::ACTIONS.iter().copied())
            .chain(export::ACTIONS.iter().copied())
            .chain(effects::actions())
            .chain([
                canvas::REOPEN,
                control::TOGGLE,
                find::NEXT,
                open::LOADED,
                open::OPEN,
                open::PLACE,
                open::PUT,
                save::SAVE,
                tools::CHOOSE,
                tool_options::RUN,
                paint::PAINT,
                prefs::SET,
                raster::PUT,
                raster::RUN,
                package::RUN,
            ]);
        all.map(str::to_owned).collect()
    }

    fn workspace(&self) -> Option<&str> {
        Some(WORKSPACE)
    }

    fn handle(&self, action: &Invocation, cx: &mut PanelContext<'_>) -> bool {
        if action.id == open::OPEN {
            open::act(cx.resources, &action.params);
        } else if action.id == open::PLACE {
            open::place(cx.resources);
        } else if action.id == open::LOADED {
            open::has_loaded(cx.resources, &action.params);
        } else if action.id == open::PUT {
            open::put(cx, &action.params);
        } else if action.id == package::RUN {
            package::start(cx, &action.params);
        } else if action.id == canvas::REOPEN {
            state::of(cx.resources).lock().reopen(cx.stage);
        } else if action.id == save::SAVE {
            let drawing = state::of(cx.resources).lock().drawing(cx.stage);
            let saving = cx.resources.get::<save::Saving>().cloned();
            if let (Some(drawing), Some(saving)) = (drawing, saving) {
                save::ask(&saving, cx, &drawing);
            }
        } else if clip::act(&action.id, cx)
            || export::act(&action.id, &action.params, cx)
            || edits::act(&action.id, cx)
            || effects::act(&action.id, cx)
            || find::act(&action.id, cx)
            || tool_options::act(&action.id, &action.params, cx)
        {
            // (Done.)
        } else if action.id == raster::RUN {
            raster::start(cx, &action.params);
        } else if action.id == raster::PUT {
            raster::put(cx, &action.params);
        } else if action.id == control::TOGGLE {
            prefs::turn_control(cx);
        } else if action.id == prefs::SET {
            prefs::set(cx, &action.params);
        } else if action.id == paint::PAINT {
            let id = action.params.get("id").and_then(|id| id.as_str());
            paint::act(cx, id.unwrap_or_default());
        } else if action.id == tools::CHOOSE {
            let id = action.params.get("id").and_then(|id| id.as_str());
            tools::choose(cx, id.unwrap_or_default());
        } else {
            let state = state::of(cx.resources);
            // (Single anchors are the canvas's.)
            let partly = state.lock().partly;
            if action.id == canvas::ids::CLEAR && partly || !objects::act(&action.id, cx) {
                state.lock().ask(&action.id);
            }
        }
        true
    }
}

/// Illustrator's Essentials workspace, with the tools in two columns.
fn workspace() -> WorkspacePreset {
    WorkspacePreset::new(
        TITLE,
        KEYMAP,
        Node::row(vec![
            (86.0, Node::tabs(&[tools::TOOLS])),
            (1356.0, Node::tabs(&["canvas"])),
            (280.0, Node::tabs(&[PROPERTIES, LAYERS])),
        ]),
    )
    .order(0)
    .craft(WORKSPACE)
    .beside(PROPERTIES)
}

fn keymap() -> Keymap {
    let mut keys = bae_ui::basics::bindings();
    let own = windows::menus().bindings();
    // (Close is the tab in front, here too.)
    keys.retain(|k| !own.iter().any(|o| o.chord == k.chord));
    keys.extend(own);
    keys.extend(windows::tool_keys());
    keys.extend(paint::keys());
    keys.push(Binding::new("Backspace", "draw.clear").when("canvas"));
    keys.push(Binding::new("Delete", "draw.clear").when("canvas"));
    Keymap::new("Illustrator", keys)
}

const ZH: &[(&str, &str)] = &[
    (TITLE, "基本功能"),
    ("Canvas", "画布"),
    ("Layers", "图层"),
    ("View", "视图"),
    ("Preview", "预览"),
    ("Outline", "轮廓"),
    ("Zoom In", "放大"),
    ("Zoom Out", "缩小"),
    ("Fit Artboard in Window", "画板适合窗口大小"),
    ("Fit All in Window", "全部适合窗口大小"),
    ("Actual Size", "实际大小"),
    ("Show or Hide Rulers", "显示或隐藏标尺"),
    // What a step to undo is called: the titles of the commands.
    ("New Document", "新建文档"),
    ("Open Illustrator File", "打开 Illustrator 文件"),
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
    ("Align Objects", "对齐对象"),
    ("Change Appearance", "更改外观"),
    ("Edit Outline", "编辑路径"),
    ("Cut Path", "剪切路径"),
    ("Clear Guides", "清除参考线"),
    ("Paste", "粘贴"),
    ("Open...", "打开..."),
    ("Reopen Closed Document", "重新打开关闭的文档"),
    (
        "The document stays in the project: File > Reopen Closed Document.",
        "文档还在工程里：文件 > 重新打开关闭的文档。",
    ),
    (
        "{file} cannot be opened or placed yet.",
        "{file} 还不能打开，也不能置入。",
    ),
    ("Shape Builder", "形状生成器"),
    ("Edit Text", "编辑文字"),
    ("Text Style", "文字样式"),
    ("Arrange Objects", "排列对象"),
    ("Pathfinder", "路径查找器"),
    ("Offset Path", "偏移路径"),
    ("Join", "连接"),
    ("Add Anchor Points", "添加锚点"),
    ("Remove Anchor Points", "移去锚点"),
    ("Reverse Path Direction", "反转路径方向"),
    ("Average", "平均"),
    ("Make Compound Path", "建立复合路径"),
    ("Release Compound Path", "释放复合路径"),
    ("Divide Objects Below", "分割下方对象"),
    ("Outline Stroke", "轮廓化描边"),
    ("Expand Appearance", "扩展外观"),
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
        // (What everything says that is still to be made.)
        assert!(bae_ui::i18n::has_translation("Not done yet"));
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
