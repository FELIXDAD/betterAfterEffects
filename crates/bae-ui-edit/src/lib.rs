//! BPR's workspace (docs/packs.md): monitors, timeline, tools and panels for editing. The commands
//! behind it are in `bae-edit`.
//!
//! The panels share a session ([`SharedEdit`]): the sequence in front, the playhead, what is
//! selected, the tool. Those that are not there yet are placeholders under the ids of the
//! layout below.

mod actions;
mod meters;
mod monitor;
mod play;
mod session;
#[cfg(test)]
mod tests;
mod timecode;
mod timeline;
mod tools;
mod zh;

pub use session::{EditSession, Points, SharedEdit, Tool, View};

use bae_app::{AppBuilder, AppModule};
use bae_ui::action::ids;
use bae_ui::dock::Node;
use bae_ui::{Binding, Keymap, PanelKind, WorkspacePreset};

/// Id of the workspace.
pub const WORKSPACE: &str = "edit";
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
        bae_ui::i18n::register(zh::ZH);
        let session = SharedEdit::default();
        app.insert_resource(session.clone());
        actions::register(app);
        bae_ui::basics::register(app, WORKSPACE, TITLE);
        let kit = monitor::Kit {
            sources: app.registry::<dyn bae_render::SourceProvider>(),
            effects: app.registry::<dyn bae_render::Effect>(),
        };
        for (id, title) in PANELS {
            let (session, kit) = (session.clone(), kit.clone());
            let kind = match *id {
                // Covers in part: `pr:PR-TL-001`: no meters, no heights of tracks, no thumbnails
                // Covers in part: `pr:PR-TL-003`: no sync lock, no renaming, one track at a time
                // Covers in part: `pr:PR-TL-005`: no bar to zoom with, does not follow while it plays
                // Covers in part: `pr:PR-TL-006`: no edit points, no next and previous clip
                // Covers in part: `pr:PR-TL-007`: not to markers and in and out points, not measured
                "edit_timeline" => PanelKind::new(*title, move |_| {
                    Box::new(timeline::TimelinePanel::new(session.clone()))
                })
                .edits_project(),
                "edit_tools" => PanelKind::new(*title, move |_| {
                    Box::new(tools::ToolsPanel::new(session.clone()))
                }),
                // Covers in part: `pr:PR-MON-002`: clips are not dragged in the picture
                // Covers in part: `pr:PR-MON-004`: to the end, in to out and in a loop only
                // Covers in part: `pr:PR-MON-005`: no sound but at once, no slow ones
                // Covers in part: `pr:PR-MON-006`: all tracks count, no ends of clips, no markers
                // Covers in part: `pr:PR-MON-014`: one resolution, playing or not
                // Covers in part: `pr:PR-MON-015`: no keys, a larger picture is not moved
                "edit_program" => PanelKind::new(*title, move |_| {
                    Box::new(monitor::ProgramPanel::new(session.clone(), kit.clone()))
                }),
                // Covers in part: `pr:PR-AUD-010`: only stereo, no solo, no choices
                "edit_meters" => PanelKind::new(*title, move |_| {
                    Box::new(meters::MetersPanel::new(session.clone()))
                }),
                _ => PanelKind::placeholder(*title),
            };
            if let Err(error) = app.register(*id, kind) {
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
}

fn keymap() -> Keymap {
    let mut keys = bae_ui::basics::bindings();
    keys.extend(actions::bindings());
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
mod layout_tests {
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
