//! BAI's workspace (docs/packs.md): canvas, tools and panels for drawing. The commands
//! behind it are in `bae-draw`.
//!
//! So far an empty workspace: panels register themselves as `PanelKind` under the ids
//! the layout below uses, menu items and shortcuts as in `docs/spec/ui-shell.md`.

use bae_app::{AppBuilder, AppModule};
use bae_ui::action::ids;
use bae_ui::dock::Node;
use bae_ui::{Binding, Keymap, PanelKind, WorkspacePreset};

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
        bae_ui::i18n::register(ZH);
        bae_ui::basics::register(app, WORKSPACE, TITLE);
        for (id, title) in PANELS {
            if let Err(error) = app.register(*id, PanelKind::placeholder(*title)) {
                debug_assert!(false, "panel {id}: {error}");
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

/// Illustrator's name for the workspace it starts with.
const TITLE: &str = "Essentials";

/// The panels of the layout, until each is there.
const PANELS: &[(&str, &str)] = &[
    ("draw_tools", "Tools"),
    ("canvas", "Canvas"),
    ("draw_properties", "Properties"),
    ("draw_layers", "Layers"),
];

/// Illustrator's Essentials workspace.
fn workspace() -> WorkspacePreset {
    WorkspacePreset::new(
        TITLE,
        KEYMAP,
        Node::row(vec![
            (40.0, Node::tabs(&["draw_tools"])),
            (1402.0, Node::tabs(&["canvas"])),
            (280.0, Node::tabs(&["draw_properties", "draw_layers"])),
        ]),
    )
    .order(0)
    .craft(WORKSPACE)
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
    Keymap::new("Illustrator", keys)
}

const ZH: &[(&str, &str)] = &[
    (TITLE, "基本功能"),
    ("Canvas", "画布"),
    ("Layers", "图层"),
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
