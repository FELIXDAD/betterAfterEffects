//! BPR's workspace (docs/packs.md): monitors, timeline, tools and panels for editing. The commands
//! behind it are in `bae-edit`.
//!
//! So far an empty workspace: panels register themselves as `PanelKind` under the ids
//! the layout below uses, menu items and shortcuts as in `docs/spec/ui-shell.md`.

use bae_app::{AppBuilder, AppModule};
use bae_ui::action::ids;
use bae_ui::dock::Node;
use bae_ui::{Binding, Keymap, PanelKind, WorkspacePreset};

/// Id of the workspace and of the craft ([`bae_ui::Craft`]) it belongs to.
pub const WORKSPACE: &str = bae_ui::workspace::EDIT;
/// Id of the keymap with Premiere's shortcuts.
pub const KEYMAP: &str = "pr";

/// Registers the workspace, its panels, menus and shortcuts.
#[derive(Debug, Default)]
pub struct EditUiModule;

impl AppModule for EditUiModule {
    fn name(&self) -> &str {
        "bae-ui-edit"
    }

    fn build(&self, app: &mut AppBuilder) {
        app.add_module(bae_edit::EditModule);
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

/// Premiere's name for the workspace it starts with.
const TITLE: &str = "Editing";

/// The panels of the layout, until each is there.
const PANELS: &[(&str, &str)] = &[
    ("edit_source", "Source"),
    ("edit_effect_controls", "Effect Controls"),
    ("edit_program", "Program"),
    ("edit_project", "Project"),
    ("edit_effects", "Effects"),
    ("edit_tools", "Tools"),
    ("edit_timeline", "Timeline"),
    ("edit_meters", "Audio Meters"),
];

/// Premiere's Editing workspace.
fn workspace() -> WorkspacePreset {
    WorkspacePreset::new(
        TITLE,
        KEYMAP,
        Node::column(vec![
            (
                500.0,
                Node::row(vec![
                    (861.0, Node::tabs(&["edit_source", "edit_effect_controls"])),
                    (861.0, Node::tabs(&["edit_program"])),
                ]),
            ),
            (
                435.0,
                Node::row(vec![
                    (460.0, Node::tabs(&["edit_project", "edit_effects"])),
                    (40.0, Node::tabs(&["edit_tools"])),
                    (1162.0, Node::tabs(&["edit_timeline"])),
                    (60.0, Node::tabs(&["edit_meters"])),
                ]),
            ),
        ]),
    )
    .order(0)
    .craft(WORKSPACE)
}

fn keymap() -> Keymap {
    let mut keys = bae_ui::basics::bindings();
    keys.extend([
        Binding::new("Cmd+Alt+N", ids::NEW_PROJECT),
        Binding::new("Cmd+Alt+S", ids::SAVE_A_COPY),
        Binding::new("Cmd+Alt+K", ids::KEYBOARD_SHORTCUTS),
    ]);
    Keymap::new("Premiere", keys)
}

const ZH: &[(&str, &str)] = &[
    (TITLE, "编辑"),
    ("Source", "源"),
    ("Program", "节目"),
    ("Effects", "效果"),
    ("Audio Meters", "音频仪表"),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_workspace_has_all_its_panels_in_both_languages() {
        let mut builder = AppBuilder::new();
        builder
            .add_module(bae_ui::UiModule)
            .add_module(EditUiModule);
        let mut app = builder.build();
        let kinds = app.registry::<PanelKind>().snapshot();
        let preset = app.registry::<WorkspacePreset>().get(WORKSPACE).unwrap();
        for panel in preset.panel_ids() {
            let kind = kinds.entry(panel.kind()).expect("registered").item();
            assert!(bae_ui::i18n::has_translation(&kind.title), "{}", kind.title);
        }
        assert!(bae_ui::i18n::has_translation(&preset.title));
        assert!(keymap().conflicts().is_empty());
        // Nothing of the Motion workspace comes along.
        assert_eq!(
            app.registry::<WorkspacePreset>().snapshot().iter().count(),
            1
        );
        assert_eq!(app.registry::<Keymap>().snapshot().iter().count(), 1);
    }
}
