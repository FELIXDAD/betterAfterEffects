//! BAE's own workspaces and the After Effects keymap, registered by [`AeWorkspaces`],
//! which the motion workspace adds: BAI and BPR on their own have neither.
//!
//! * **Motion (动效)**: AE's Default workspace (sizes measured from AE 2026 at
//!   1728×1000, see the dock tests).
//! * **Review (审阅)**: large viewer, timeline, preview and history.
//! * **Agent**: viewer and timeline next to the agent activity log and proposals.
//!
//! The AE keymap holds the application-wide AE shortcuts the shell itself handles;
//! workspace crates add their panel shortcuts (`when: Some("timeline")` …) to the
//! same keymap through their own registrations or by registering a keymap of their
//! own (see `docs/spec/ui-shell.md`).

use bae_app::{AppBuilder, AppModule};
use serde_json::json;

use crate::action::ids;
use crate::dock::{Frame, Node};
use crate::keymap::{Binding, Keymap};
use crate::workspace::WorkspacePreset;

/// Id of the After Effects keymap.
pub const AE_KEYMAP: &str = "ae";

/// Id of the Agent workspace.
pub const AGENT: &str = "agent";

/// Registers the workspaces and the keymap of this file.
#[derive(Debug, Default)]
pub struct AeWorkspaces;

impl AppModule for AeWorkspaces {
    fn name(&self) -> &str {
        "bae-ui.ae"
    }

    fn build(&self, app: &mut AppBuilder) {
        for (id, preset) in [("motion", motion()), ("review", review()), (AGENT, agent())] {
            if let Err(error) = app.register(id, preset) {
                debug_assert!(false, "workspace {id}: {error}");
            }
        }
        if let Err(error) = app.register(AE_KEYMAP, ae_keymap()) {
            debug_assert!(false, "keymap: {error}");
        }
    }
}

/// The three slots in Window > Assign Shortcut to Workspace.
pub const WORKSPACE_KEYS: [&str; 3] = ["Shift+F10", "Shift+F11", "Shift+F12"];

/// AE's Default workspace (id `motion`).
pub fn motion() -> WorkspacePreset {
    WorkspacePreset::new(
        "Default",
        AE_KEYMAP,
        Node::row(vec![
            (
                1406.0,
                Node::column(vec![
                    (
                        640.0,
                        Node::row(vec![
                            (320.0, Node::tabs(&["project", "effect_controls"])),
                            // AE 26's factory Default (WS_Default.xml): the
                            // Composition viewer alone; Footage and Layer
                            // open in groups of their own when used.
                            (1082.0, Node::tabs(&["composition"])),
                        ]),
                    ),
                    // AE 26 opens the Render Queue here when it is used.
                    (295.0, Node::tabs(&["timeline"])),
                ]),
            ),
            (
                316.0,
                Node::column(vec![
                    (52.0, Node::tabs(&["preview"])),
                    (
                        883.0,
                        Node::frame(
                            Frame::new(&["properties", "align", "audio", "effects"])
                                .stacked(None)
                                .multi(&["properties"]),
                        ),
                    ),
                ]),
            ),
        ]),
    )
    .order(0)
    .description(
        "Compositions, layers, keyframes, expressions and effects, laid out like After Effects.",
    )
}

/// AE's Review workspace: Project and Effect Controls, the viewer, the utility
/// panels stacked at the right and the Timeline below (AE 26's layout).
pub fn review() -> WorkspacePreset {
    WorkspacePreset::new(
        "Review",
        AE_KEYMAP,
        Node::column(vec![
            (
                599.0,
                Node::row(vec![
                    // AE 26 (WS_Review.xml): Frame.io in front.
                    (
                        505.0,
                        Node::tabs(&["frame_io", "project", "effect_controls"]),
                    ),
                    (1118.0, Node::tabs(&["composition"])),
                    (
                        99.0,
                        Node::frame(
                            Frame::new(&[
                                "info",
                                "audio",
                                "preview",
                                "effects",
                                "align",
                                "libraries",
                                "character",
                                "paragraph",
                                "tracker",
                                "content_aware_fill",
                            ])
                            .stacked(None),
                        ),
                    ),
                ]),
            ),
            (336.0, Node::tabs(&["timeline"])),
        ]),
    )
    .order(1)
    .description("Play back, annotate and compare versions.")
}

/// Agent: what agents are doing, their proposals, and the result in the viewer.
pub fn agent() -> WorkspacePreset {
    WorkspacePreset::new(
        "Agent",
        AE_KEYMAP,
        Node::row(vec![
            (
                1100.0,
                Node::column(vec![
                    (640.0, Node::tabs(&["composition"])),
                    (295.0, Node::tabs(&["timeline"])),
                ]),
            ),
            (
                622.0,
                Node::column(vec![
                    (520.0, Node::tabs(&["agent_activity"])),
                    (415.0, Node::tabs(&["agent_proposals", "history"])),
                ]),
            ),
        ]),
    )
    // After AE's own workspaces, so the bar reads like AE's (Default,
    // Review, Learn, Small Screen, Standard, Libraries); BAE's Agent is in »
    // and Window ▸ Workspace.
    .order(30)
    .description("Watch what agents do and review their proposals.")
}

/// Application-wide After Effects shortcuts (Windows `Ctrl` = macOS `Cmd`).
/// Source: docs/spec/ae ui-preview-render-io (AE-UI-001, AE-UI-005) and the AE
/// 2026 keyboard shortcut editor.
pub fn ae_keymap() -> Keymap {
    let panel = |chord: &str, id: &str| {
        Binding::new(chord, ids::OPEN_PANEL).params(json!({ "id": id, "toggle": true }))
    };
    Keymap::new(
        "After Effects",
        vec![
            // File
            Binding::new("Cmd+Alt+N", ids::NEW_PROJECT),
            Binding::new("Cmd+O", ids::OPEN_PROJECT),
            Binding::new("Cmd+S", ids::SAVE),
            Binding::new("Cmd+Shift+S", ids::SAVE_AS),
            Binding::new("Cmd+W", ids::CLOSE_PANEL),
            Binding::new("Cmd+Q", ids::QUIT),
            // Edit
            Binding::new("Cmd+Z", ids::UNDO),
            Binding::new("Cmd+Shift+Z", ids::REDO),
            Binding::new("Cmd+Alt+Quote", ids::KEYBOARD_SHORTCUTS),
            // Window: panels (AE-UI-001)
            // Panels that exist; AE's Cmd+1 … Cmd+9 for the others (Tools, Info,
            // Audio, Effects & Presets, Character, Paragraph …) come from the AE
            // command catalog once their panel is real (bae-ui-motion's late
            // bindings), so a key never opens a "not implemented" placeholder
            // whose Window item is greyed.
            panel("Cmd+0", "project"),
            panel("Cmd+Alt+0", "render_queue"),
            panel("Cmd+3", "preview"),
            panel("F3", "effect_controls"),
            // Window: workspaces (AE-UI-005). AE assigns Shift+F10 / F11 / F12 to
            // the Default, Review and Learn workspaces (Window ▸ Assign Shortcut
            // to Workspace), so the menu items show them.
            Binding::new(WORKSPACE_KEYS[0], ids::SWITCH_WORKSPACE)
                .params(json!({ "id": "motion" })),
            Binding::new(WORKSPACE_KEYS[1], ids::SWITCH_WORKSPACE)
                .params(json!({ "id": "review" })),
            Binding::new(WORKSPACE_KEYS[2], ids::SWITCH_WORKSPACE)
                .params(json!({ "id": "ae_learn" })),
        ],
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ae_keymap_has_no_conflicts() {
        let km = ae_keymap();
        assert!(km.conflicts().is_empty(), "{:?}", km.conflicts());
        assert_eq!(
            km.chords_for(ids::UNDO).next().map(|c| c.to_string()),
            Some("Cmd+Z".to_owned())
        );
    }

    #[test]
    fn presets_use_known_panels() {
        for preset in [motion(), review(), agent()] {
            assert_eq!(preset.keymap, AE_KEYMAP);
            assert!(
                preset
                    .panel_ids()
                    .iter()
                    .any(|p| p.as_str() == "composition")
            );
        }
    }
}
