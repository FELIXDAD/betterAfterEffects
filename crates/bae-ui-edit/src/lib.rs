//! BPR's workspace (docs/packs.md): monitors, timeline, tools and panels for editing. The commands
//! behind it are in `bae-edit`.
//!
//! The panels share a session ([`SharedEdit`]): the sequence in front, the playhead, what is
//! selected, the tool. Those that are not there yet are placeholders under the ids of the
//! layout below.

mod actions;
mod arrange;
mod captions;
mod controls;
mod craft;
mod dialogs;
mod effects;
mod essential;
mod export;
mod face;
pub mod habits;
mod loud;
mod lumetri;
mod markers;
mod media;
mod meters;
mod mixer;
mod monitor;
mod pictures;
mod play;
mod prefs;
mod project;
mod properties;
mod session;
mod steps;
mod still;
mod subclips;
mod sync;
mod templates;
#[cfg(test)]
mod tests;
mod text;
mod timecode;
mod timeline;
mod times;
mod took;
mod tools;
mod windows;
mod zh;

pub use session::{Deck, EditSession, Marks, Points, SharedEdit, Tool, View};

use std::sync::Arc;

use bae_app::{AppBuilder, AppModule};
use bae_ui::PanelKind;
use bae_ui_panels::{ItemKind, ProjectPanel};

/// Id of the workspace and of the craft ([`bae_ui::Craft`]) it belongs to.
pub const WORKSPACE: &str = bae_ui::workspace::EDIT;

/// What a thing in the project is called.
fn name_of(stage: &bae_model::Stage, path: &bae_model::PrimPath) -> String {
    let view = stage.prim(path);
    let own = view.as_ref().and_then(|v| v.value("name")?.as_str());
    own.unwrap_or(path.name()).to_owned()
}

/// Registers the workspace, its panels, menus and shortcuts.
#[derive(Debug, Default)]
pub struct EditUiModule;

impl AppModule for EditUiModule {
    fn name(&self) -> &str {
        "bae-ui-edit"
    }

    fn build(&self, app: &mut AppBuilder) {
        app.add_module(bae_edit::EditModule);
        let (session, source) = SharedEdit::both();
        let habits = session.lock().habits;
        bae_ui::i18n::register(habits.zh);
        bae_ui::i18n::register(zh::ZH);
        let craft: Arc<dyn bae_ui::Craft> = Arc::new(craft::EditCraft::new(&session));
        let _ = app.register_arc::<dyn bae_ui::Craft>(WORKSPACE, craft);
        bae_ui_panels::import::register_text();
        bae_ui_panels::thumbnails::register(app);
        bae_ui_panels::media_browser::install(app);
        media::register(app);
        app.insert_resource(session.clone());
        actions::register(app, habits);
        let everywhere = std::sync::Arc::new(actions::Everywhere(session.clone()));
        if let Err(error) = app.register_arc::<dyn bae_ui::ActionHandler>("bae-ui-edit", everywhere)
        {
            debug_assert!(false, "actions: {error}");
        }
        // (Of the menus of every program only the workspaces, and a Mac's own one: the table has
        // the others.)
        let owner = app.current_owner();
        app.registry::<bae_ui::menu::MenuItemSpec>().batch(|tx| {
            for (id, item) in bae_ui::basics::menu_items(habits.workspace.0, habits.workspace.1) {
                let path: Vec<&str> = item.path.iter().map(String::as_str).collect();
                let own = matches!(path[..], [bae_ui::menu::APP_MENU] | ["Window", "Workspace"]);
                if own && let Err(error) = tx.register(owner.clone(), id.clone(), item) {
                    debug_assert!(false, "{id}: {error}");
                }
            }
        });
        let kit = monitor::Kit {
            sources: app.registry::<dyn bae_render::SourceProvider>(),
            effects: app.registry::<dyn bae_render::Effect>(),
        };
        let exports = export::Exports::new(session.clone(), kit.clone());
        bae_ui_panels::scopes::install(app);
        bae_ui::i18n::register(export::ZH);
        bae_ui::i18n::register(export::OTHERS_ZH);
        app.insert_resource(exports.clone());
        let own = habits.panels.iter().map(|(id, _)| *id).collect();
        windows::register(app, habits, &own, &session, &exports);
        let shown: Arc<dyn bae_ui::DialogHost> = Arc::new(exports);
        if let Err(error) = app.register_arc::<dyn bae_ui::DialogHost>("edit.export", shown) {
            debug_assert!(false, "the exporter: {error}");
        }
        bae_ui::i18n::register(bae_ui_panels::project::ZH);
        bae_ui::i18n::register(bae_ui_panels::values::ZH);
        let sequences = std::sync::Arc::new(project::Sequences);
        if let Err(error) = app.register_arc::<dyn ItemKind>("Sequence", sequences) {
            debug_assert!(false, "sequences as items: {error}");
        }
        let kinds = app.registry::<dyn ItemKind>();
        let lists = effects::Lists {
            effects: app.registry(),
            transitions: app.registry(),
            defs: app.registry(),
            infos: app.registry(),
        };
        for (id, title) in habits.panels {
            let (session, source, kit) = (session.clone(), source.clone(), kit.clone());
            let lists = lists.clone();
            let kinds = kinds.clone();
            let kind = match *id {
                // Covers in part: `pr:PR-TL-001`: the mix only to be seen
                // Covers in part: `pr:PR-TL-002`: one at a time from the menu of a head, no window, no submix
                // Covers in part: `pr:PR-TL-003`: one track at a time, no recording
                // Covers in part: `pr:PR-TL-004`: no badges, a picture at the beginning of a clip only
                // Covers in part: `pr:PR-TL-005`: turns the page while it plays, does not go smoothly
                // Covers in part: `pr:PR-TL-006`: no edit points of a track alone
                // Covers in part: `pr:PR-TL-013`: all of them with one key not
                // Covers in part: `pr:PR-TL-014`: not for what comes from the project panel
                // Covers in part: `pr:PR-TL-015`: one picture and one sound of a source
                // Covers in part: `pr:PR-TL-010`: files from outside show where they will be, not how long
                // Covers in part: `pr:PR-TL-012`: one is selected at a time
                // Covers in part: `pr:PR-TL-017`: shown only, nothing is brought back into sync
                // Covers in part: `pr:PR-TL-021`, `pr:PR-MON-013`: not compared with Premiere yet
                // Covers in part: `pr:PR-TL-022`: the kind of trimming is not switched with a key, no numbers are typed
                // Covers in part: `pr:PR-TL-025`: what follows does not move along
                // Covers in part: `pr:PR-TL-030`: no attributes alone
                // Covers in part: `pr:PR-TL-031`: several of which only some are on were not measured
                // Covers in part: `pr:PR-TL-032`: from the source monitor and the clipboard, not from a bin
                // Covers in part: `pr:PR-TL-039`: pictures only as there; not backwards or standing still for a part, the line looks as we think
                // Covers in part: `pr:PR-TL-037`, `pr:PR-TL-040`, `pr:PR-TL-045`: not tried beside Premiere yet
                // Covers in part: `pr:PR-PRJ-026`, `pr:PR-FX-012`: not tried beside Premiere yet
                // Covers in part: `pr:PR-TL-035`: a group in a group is not one of its own
                // Covers in part: `pr:PR-KF-003`: opacity and level only, curves are bent with the menu alone
                // Covers in part: `pr:PR-AUD-004`: no keys for louder and softer
                // Covers in part: `pr:PR-AUD-005`: one way to draw them
                // Covers in part: `pr:PR-AUD-019`: as transitions only
                // Covers in part: `pr:PR-PRJ-027`: one timeline panel only
                // Covers in part: `pr:PR-TL-016`: one track at a time
                // Covers in part: `pr:PR-TL-007`: not to markers and in and out points, not measured
                // Covers in part: `pr:panel/timeline`: half of its menus is only to be seen
                "edit_timeline" => PanelKind::new(*title, move |_| {
                    Box::new(timeline::TimelinePanel::new(session.clone()).with(lists.clone()))
                })
                .edits_project(),
                // Covers in part: `pr:PR-FX-001`: no bins of one's own, only one of the filters
                // Covers in part: `pr:PR-FX-002`: not onto the monitor
                // Covers in part: `pr:PR-FX-016`: at one zoom only as it was measured
                // Covers in part: `pr:PR-FX-017`: how long one is cannot be set, and it is not kept
                // Covers in part: `pr:PR-FX-011`: made with BAE, After Effects' too; not those Premiere keeps, no bins
                // Covers in part: `pr:PR-AUD-011`: those the mixer has; Premiere's own are missing, some of theirs are After Effects' set in their way
                // Covers in part: `pr:PR-FX-015`, `pr:PR-FX-023`: Keylight instead of Ultra Key, a track matte cuts out after the other effects; plug-ins not tried here yet
                // Covers in part: `pr:panel/effects`: no bins of one's own
                "edit_effects" => PanelKind::new(*title, move |_| {
                    let (session, lists) = (session.clone(), lists.clone());
                    Box::new(effects::EffectsPanel::new(session, lists))
                }),
                // Covers in part: `pr:PR-FX-003`: only one clip at a time
                // Covers in part: `pr:PR-FX-005`: not tried beside Premiere yet
                // Covers in part: `pr:PR-FX-006`: one mask for an effect, no tracking, not on graphics
                // Covers in part: `pr:PR-FX-007`, `pr:PR-FX-010`: their masks are not copied with them
                // Covers in part: `pr:PR-FX-009`: one at a time, not those a clip always has
                // Covers in part: `pr:PR-KF-001`, `pr:PR-KF-002`, `pr:PR-KF-006`: no graphs, not made longer and shorter together
                // Covers in part: `pr:PR-KF-004`: its menu was not measured
                // Covers in part: `pr:PR-FX-004`: its anchor point is not moved in the picture
                // Covers in part: `pr:panel/effect-controls`: no controls of the source
                "edit_effect_controls" => PanelKind::new(*title, move |_| {
                    let (session, lists) = (session.clone(), lists.clone());
                    Box::new(controls::ControlsPanel::new(session, lists))
                })
                .edits_project(),
                // Covers in part: `pr:panel/tools`: no mask by an object, no remix
                "edit_tools" => PanelKind::new(*title, move |_| {
                    Box::new(tools::ToolsPanel::new(session.clone()))
                }),
                // Covers in part: `pr:PR-MON-002`: how the frames look in the picture was not measured, no parts of a picture are cut off there
                // Covers in part: `pr:PR-GFX-001`, `pr:PR-GFX-002`: no boxes for paragraphs, no free shapes with the pen
                // Covers in part: `pr:PR-MON-003`: timecode only, no typing without a click first
                // Covers in part: `pr:PR-MON-004`: to the end, in to out and in a loop only
                // Covers in part: `pr:PR-MON-005`: no sound but at once
                // Covers in part: `pr:PR-MON-006`: no ends of clips
                // Covers in part: `pr:PR-MON-020`: many of its buttons do nothing yet
                // Covers in part: `pr:PR-MON-014`: all steps are there whatever the size of the sequence is
                // Covers in part: `pr:PR-MON-015`: no keys, no scroll bars
                // Covers in part: `pr:panel/program-monitor`: half of its settings are only to be seen
                "edit_program" => PanelKind::new(*title, move |spawn| {
                    let program = session.clone();
                    Box::new(monitor::MonitorPanel::new(
                        program.clone(),
                        program,
                        kit.clone(),
                        spawn.state,
                    ))
                }),
                // Covers in part: `pr:PR-MON-001`: no list of what was open lately, no waveform of a sound
                // Covers in part: `pr:PR-MON-008`: a selected gap is not marked
                // Covers in part: `pr:PR-MON-016`: guides have one color, no templates of one's own
                // Covers in part: `pr:PR-MON-019`: no playing around the cut, no trimming on the pictures
                // Covers: `pr:PR-MON-009`
                // Covers in part: `pr:PR-MON-010`: no window that asks what gives way
                // Covers in part: `pr:PR-MON-011`: not dropped on the program monitor
                // Covers in part: `pr:PR-MON-022`: its clips do not show
                // Covers in part: `pr:panel/source-monitor`: no waveform of a sound, half of its settings are only to be seen
                "edit_source" => PanelKind::new(*title, move |spawn| {
                    let (source, program) = (source.clone(), session.clone());
                    let kit = kit.clone();
                    Box::new(monitor::MonitorPanel::new(
                        source,
                        program,
                        kit,
                        spawn.state,
                    ))
                }),
                // Covers in part: `pr:PR-MRK-001`: of what is selected those under the playhead, not measured
                // Covers in part: `pr:PR-MRK-004`: shown, not chosen
                // Covers in part: `pr:PR-MRK-005`: shown, not made
                // Covers in part: `pr:PR-MRK-006`: not measured
                // Covers in part: `pr:PR-MRK-007`: the times are not written there
                // Covers in part: `pr:PR-MRK-008`: not moved on the clip
                // Covers in part: `pr:panel/markers`: the times are not written there
                "edit_markers" => PanelKind::new(*title, move |_| {
                    Box::new(markers::MarkersPanel::new(session.clone()))
                }),
                // Covers in part: `pr:panel/timecode`: only this size, no presets
                "edit_timecode" => PanelKind::new(*title, move |_| {
                    Box::new(times::TimesPanel::new(session.clone()))
                }),
                // Covers in part: `pr:PR-GFX-012`: the captions only, no transcript and no graphics
                // Covers in part: `pr:panel/text`: the captions only
                captions::TEXT => PanelKind::new(*title, move |_| {
                    let side = text::Text::new(session.clone());
                    let window = windows::table(captions::TEXT);
                    Box::new(bae_ui_panels::table::TablePanel::new(window, side))
                })
                .edits_project(),
                // Covers in part: `pr:PR-CLR-001`, `pr:PR-CLR-002`, `pr:PR-CLR-003`, `pr:PR-CLR-004`, `pr:PR-CLR-005`, `pr:PR-CLR-006`, `pr:PR-CLR-007`: tables from files only, no automatic correction, no matching
                // Covers in part: `pr:panel/lumetri-color`: tables from files only, no automatic correction, no matching, no settings
                lumetri::PANEL => PanelKind::new(*title, move |_| {
                    let side = lumetri::Lumetri::new(session.clone());
                    let window = windows::table(lumetri::PANEL);
                    Box::new(bae_ui_panels::table::TablePanel::new(window, side))
                })
                .edits_project(),
                // Covers in part: `pr:PR-PRJ-014`, `pr:panel/media-browser`, `pr:menu/window.media-browser`: looks like After Effects' does; no ingest, no favorites of one's own, no import mode
                "pr.media_browser" => PanelKind::new(*title, move |spawn| {
                    let (session, saved) = (session.clone(), spawn.state);
                    let panel = bae_ui_panels::media_browser::MediaBrowserPanel::from_state(saved);
                    Box::new(panel.importing(move |cx, file| {
                        project::import_file(&session, cx, file);
                    }))
                }),
                // Covers in part: `pr:PR-CLR-008`, `pr:panel/lumetri-scopes`, `pr:menu/window.lumetri-scopes`: of the picture as it is on the screen, 8 bit
                "pr.lumetri_scopes" => PanelKind::new(*title, move |spawn| {
                    let (session, saved) = (session.clone(), spawn.state);
                    let panel = bae_ui_panels::scopes::ScopesPanel::from_state(saved);
                    Box::new(panel.of(move |_| bae_ui_panels::scopes::Seen {
                        frame: session.lock().seen.clone(),
                        source: None,
                    }))
                }),
                // Covers in part: `pr:PR-GFX-004`, `pr:panel/properties`: no linked styles, no responsive design, no masks
                properties::PANEL => PanelKind::new(*title, move |_| {
                    let side = properties::Properties::new(session.clone());
                    let window = windows::table(properties::PANEL);
                    Box::new(bae_ui_panels::table::TablePanel::new(window, side))
                })
                .edits_project(),
                // Covers in part: `pr:PR-AUD-012`, `pr:PR-AUD-013`, `pr:PR-AUD-014`, `pr:PR-AUD-015`, `pr:PR-AUD-016`: what the switches do is our own; no presets, no tags by themselves, nothing against noise, hissing and echo
                // Covers in part: `pr:panel/essential-sound`, `pr:menu/window.essential-sound`: no presets, no library of sounds, three of its switches do nothing yet
                essential::PANEL => PanelKind::new(*title, move |_| {
                    let side = essential::Essential::new(session.clone());
                    let window = windows::table(essential::PANEL);
                    Box::new(bae_ui_panels::table::TablePanel::new(window, side))
                })
                .edits_project(),
                // Covers in part: `pr:PR-AUD-010`: only stereo, no solo, no valleys
                // Covers in part: `pr:panel/audio-meters`: no solo, no valleys
                "edit_meters" => PanelKind::new(*title, move |_| {
                    Box::new(meters::MetersPanel::new(session.clone()))
                }),
                // Covers in part: `pr:PR-PRJ-007`: opens in place only
                // Covers in part: `pr:PR-PRJ-008`: no freeform view
                // Covers in part: `pr:panel/project`: no freeform view
                "edit_project" => PanelKind::new(*title, move |spawn| {
                    let side = project::EditSide {
                        program: session.clone(),
                        source: source.clone(),
                        pictures: Default::default(),
                    };
                    Box::new(ProjectPanel::new(
                        std::sync::Arc::new(side),
                        kinds.clone(),
                        spawn.state,
                    ))
                })
                .edits_project(),
                _ => PanelKind::placeholder(*title),
            };
            let kind = kind.beside(habits.near(id));
            if let Err(error) = app.register(*id, kind) {
                debug_assert!(false, "panel {id}: {error}");
            }
        }
        if let Err(error) = app.register(habits.workspace.0, habits.preset()) {
            debug_assert!(false, "workspace: {error}");
        }
        if let Err(error) = app.register(habits.keymap.0, habits.keymap()) {
            debug_assert!(false, "keymap: {error}");
        }
    }
}

#[cfg(test)]
mod layout_tests {
    use bae_ui::{Keymap, WorkspacePreset};

    use super::*;
    use crate::habits::PREMIERE;

    /// A panel the workspace has no place for opens beside one that is there, whichever has the
    /// focus; over the timeline only the export page does.
    #[test]
    fn no_panel_opens_over_the_timeline() {
        let mut builder = AppBuilder::new();
        builder
            .add_module(bae_ui::UiModule)
            .add_module(EditUiModule);
        let mut app = builder.build();
        let kinds = app.registry::<PanelKind>().snapshot();
        let mut opens = |id: &str, beside: &str| {
            let mut bench = bae_ui::Workbench::new(&mut app, Default::default());
            let timeline = "edit_timeline".into();
            bench.dock_mut().focus_panel(&timeline);
            let there = bench.dock().contains(&id.into());
            bench.open_panel(id.into());
            let at = |panel: &str| bench.dock().frame_of(&panel.into());
            let over = !there && at(id) == at("edit_timeline");
            assert_eq!(over, id == "pr.export", "{id}");
            assert!(beside.is_empty() || at(id) == at(beside), "{id}");
        };
        for entry in kinds.iter().filter(|e| e.id().starts_with("pr.")) {
            opens(entry.id(), "");
        }
        opens("pr.track_mixer", "edit_source");
        opens("pr.clip_mixer", "edit_source");
        opens("edit_markers", "edit_project");
    }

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
        assert!(PREMIERE.keymap().conflicts().is_empty());
        // Nothing of the Motion workspace comes along.
        assert_eq!(
            app.registry::<WorkspacePreset>().snapshot().iter().count(),
            1
        );
        assert_eq!(app.registry::<Keymap>().snapshot().iter().count(), 1);
    }
}
