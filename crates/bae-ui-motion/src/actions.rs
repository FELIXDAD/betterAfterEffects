//! Motion workspace actions: the AE shortcuts that act on the session (current time,
//! selection, playback) and turn into `bae-motion` commands. Every motion panel
//! forwards its `on_action` here, so the shortcuts work whichever of them has focus.

use bae_model::ColdSort as _;
use std::time::{Duration, Instant};

use bae_model::{LayerKind, PrimPath, Time};
use bae_motion::query::{self, CompInfo};
use bae_motion::{CopiedKey, KeyRef};
use bae_ui::{Binding, CommandVariant, Invocation, KeymapBindings, PanelContext};
use serde_json::json;

use crate::common;
use crate::session::{CopiedProp, KeyClipboard, Pending, Reveal, SharedSession};
use crate::why;

pub mod ids {
    pub const CACHE_WHEN_IDLE: &str = "motion.comp.cache_frames_when_idle";
    pub const PLAY: &str = "motion.play";
    pub const GO_START: &str = "motion.go_start";
    pub const GO_END: &str = "motion.go_end";
    /// Params `{"frames": n}`.
    pub const STEP: &str = "motion.step";
    pub const PREV_KEY: &str = "motion.prev_key";
    pub const NEXT_KEY: &str = "motion.next_key";
    pub const GO_IN: &str = "motion.go_in";
    pub const GO_OUT: &str = "motion.go_out";
    pub const WORK_AREA_START: &str = "motion.work_area_start";
    pub const WORK_AREA_END: &str = "motion.work_area_end";
    pub const TRIM_IN: &str = "motion.trim_in";
    pub const TRIM_OUT: &str = "motion.trim_out";
    pub const MOVE_IN: &str = "motion.move_in";
    pub const MOVE_OUT: &str = "motion.move_out";
    pub const DUPLICATE: &str = "motion.duplicate";
    pub const SPLIT: &str = "motion.split";
    pub const DELETE: &str = "motion.delete";
    /// Params `{"mode": "easy_ease" | "ease_in" | "ease_out"}`.
    pub const EASE: &str = "motion.ease";
    pub const TOGGLE_HOLD: &str = "motion.toggle_hold";
    pub const REVERSE_KEYS: &str = "motion.reverse_keys";
    pub const SELECT_ALL: &str = "motion.select_all";
    pub const DESELECT_ALL: &str = "motion.deselect_all";
    /// Params `{"what": "animated" | "animation" | "modified" | "<attr>", "add": bool}`.
    pub const REVEAL: &str = "motion.reveal";
    /// Show a prim: its comp active in the Timeline, its layer selected and
    /// (params `{"path": "<prim>", "attr": "<attr>"}`, `attr` optional) the
    /// property revealed (Window ▸ Activity Log).
    pub const GO_TO: &str = "motion.go_to";
    /// Params `{"attr": "<attr>"}`.
    pub const TOGGLE_KEY: &str = "motion.toggle_key";
    /// Composition > New Composition (Cmd/Ctrl+N): opens Composition Settings.
    pub const NEW_COMP: &str = "motion.new_comp";
    /// Composition > Composition Settings (Cmd/Ctrl+K): the active comp, or the
    /// comp selected in the focused Project panel.
    pub const COMP_SETTINGS: &str = "motion.comp.composition_settings";
    pub const MINI_FLOW: &str = bae_catalog::MINI_FLOW;
    /// Composition ▸ Composition Flowchart (Ctrl+Shift+F11): the Flowchart
    /// panel for the active comp.
    pub const COMP_FLOWCHART: &str = "motion.comp.composition_flowchart";
    pub const SET_POSTER_TIME: &str = "motion.comp.set_poster_time";
    /// Composition > Save Current Preview… (Cmd/Ctrl+Numpad 0; with Shift:
    /// the Shift+Numpad 0 preview settings).
    pub const SAVE_PREVIEW: &str = "motion.comp.save_current_preview";
    /// Composition > Preview > Audio (Numpad .; `{"work_area": true}`:
    /// Alt+Numpad .).
    pub const PREVIEW_AUDIO: &str = "motion.comp.preview_audio";
    /// Layer ▸ Reveal ▸ Reveal Composition in Project (and the Timeline's
    /// empty-space menu): the comp selected in the Project panel.
    pub const REVEAL_COMP_IN_PROJECT: &str = "motion.layer.reveal_composition_in_project";
    /// Params `{"kind": "<layer kind>", "shape": "rect" | …}`. A solid opens
    /// Solid Settings first.
    pub const NEW_LAYER: &str = "motion.new_layer";
    pub const TEXT_ORIENTATION: &str = "motion.layer.text_orientation";
    /// Layer > Layer Settings (Cmd/Ctrl+Shift+Y): Solid, Camera or Light
    /// Settings of the selected layer, or Solid Settings of the solid item
    /// selected in the focused Project panel.
    pub const LAYER_SETTINGS: &str = "motion.layer.layer_settings";
    /// Layer > Pre-compose (Cmd/Ctrl+Shift+C): the selected layers.
    pub const PRE_COMPOSE: &str = "motion.layer.pre_compose";
    pub const INTERPRET_FOOTAGE: &str = "motion.file.interpret_footage_main";
    /// File > Interpret Footage > Proxy...: the dialog for the selected items' proxies.
    pub const INTERPRET_FOOTAGE_PROXY: &str = "motion.file.interpret_footage_proxy";
    pub const MANAGE_EFFECTS: &str = "motion.effect.manage_effects";
    pub const BROWSE_PRESETS: &str = "motion.anim.browse_presets";
    pub const SAVE_PRESET: &str = "motion.anim.save_animation_preset";
    pub const APPLY_PRESET: &str = "motion.anim.apply_animation_preset";
    pub const TIME_STRETCH: &str = "motion.layer.time_stretch";
    pub const AUTO_ORIENT: &str = "motion.layer.auto_orient";
    pub const GO_TO_TIME: &str = "motion.view.go_to_time";
    pub const PROJECT_SETTINGS: &str = "motion.file.project_settings";
    /// File > Import > File (Cmd/Ctrl+I).
    pub const IMPORT_FILE: &str = "motion.file.import_file";
    /// File > Import > Solid... / Placeholder...: a new solid or placeholder item.
    pub const IMPORT_SOLID: &str = "motion.file.import_solid";
    pub const IMPORT_PLACEHOLDER: &str = "motion.file.import_placeholder";
    /// File ▸ Import ▸ After Effects Project… (.aep or exported, BAE).
    pub const IMPORT_AE_PROJECT: &str = "motion.file.import_ae_project";
    pub const IMPORT_PREMIERE_PROJECT: &str = "motion.file.import_adobe_premiere_project";
    /// Adobe Dynamic Link's: the same.
    pub const IMPORT_PREMIERE_SEQUENCE: &str = "motion.file.import_premiere_sequence";
    /// File ▸ Replace Footage ▸ Solid… / Placeholder…: a new solid or
    /// placeholder takes the selected footage item's place.
    pub const REPLACE_WITH_SOLID: &str = "motion.file.replace_footage_solid";
    pub const REPLACE_WITH_LAYERS: &str = "motion.file.replace_footage_with_layered_comp";
    pub const REPLACE_WITH_PLACEHOLDER: &str = "motion.file.replace_footage_placeholder";
    /// File ▸ Set Proxy ▸ File… (Cmd/Ctrl+Alt+P) / None: the selected footage
    /// items' or comps' proxy.
    pub const SET_PROXY_FILE: &str = "motion.file.set_proxy_file";
    pub const EXPORT_AE_SCRIPT: &str = "motion.file.export_ae_script";
    /// File > Export > Lottie (.json)...: the active comp as bodymovin JSON.
    pub const EXPORT_LOTTIE: &str = "motion.file.export_lottie";
    /// File > Export > Frame as PDF / SVG...: the current frame of the active comp with editable
    /// outlines, for Illustrator. With `path` (and `outlines`) without the dialog.
    pub const EXPORT_FRAME_PDF: &str = "motion.file.export_frame_pdf";
    pub const EXPORT_FRAME_SVG: &str = "motion.file.export_frame_svg";
    /// One of these is done, and there is something to say about it.
    pub const FRAME_EXPORTED: &str = "motion.file.frame_exported";
    pub const EXPORT_PREMIERE_PROJECT: &str = "motion.file.export_adobe_premiere_project";
    pub const SET_PROXY_NONE: &str = "motion.file.set_proxy_none";
    pub const CREATE_PROXY_STILL: &str = "motion.file.create_proxy_still";
    pub const CREATE_PROXY_MOVIE: &str = "motion.file.create_proxy_movie";
    /// File > New Comp from Selection... (Alt+\).
    pub const NEW_COMP_FROM_SELECTION: &str = "motion.file.new_comp_from_selection";
    /// File > Replace Footage > File... (Cmd/Ctrl+H).
    pub const REPLACE_FOOTAGE: &str = "motion.file.replace_footage_file";
    /// File > Reload Footage (Cmd/Ctrl+Alt+L).
    pub const RELOAD_FOOTAGE: &str = "motion.file.reload_footage";
    /// Project panel, on a 3D model: a folder is looked through for the
    /// pictures it does not find.
    pub const FIND_MODEL_PICTURES: &str = "motion.file.find_model_pictures";
    /// Every footage item whose file changed on disk is read again (AE's
    /// Cmd/Ctrl+Alt+Shift+Q, no menu item).
    pub const SCAN_CHANGED_FOOTAGE: &str = "motion.file.scan_for_changed_footage";
    /// The Info panel shows the file of the selected footage layer's current
    /// frame (AE's Cmd/Ctrl+Alt+E, no menu item).
    pub const SHOW_FRAME_FILE_NAME: &str = "motion.file.show_frame_file_name";
    /// File / Layer > Reveal in Explorer (Finder on macOS).
    pub const REVEAL_IN_EXPLORER: &str = "motion.file.reveal_in_explorer";
    /// File > Import > Multiple Files (Cmd/Ctrl+Alt+I).
    pub const IMPORT_MULTIPLE: &str = "motion.file.import_multiple_files";
    /// Params `{"to": "forward" | "backward" | "front" | "back"}`.
    pub const ORDER: &str = "motion.order";
    pub const TRIM_COMP: &str = "motion.trim_comp";
    /// Queue the active comp in the Render Queue (AE Cmd/Ctrl+M).
    pub const ADD_TO_RENDER_QUEUE: &str = "motion.add_to_render_queue";
    /// Composition > Add Output Module: on the selected render items.
    pub const ADD_OUTPUT_MODULE: &str = "motion.comp.add_output_module";
    /// Composition > Pre-render...: asks where, then queues the active comp
    /// with Post-Render Action > Import & Replace Usage.
    pub const PRE_RENDER: &str = "motion.comp.pre_render";
    /// Composition > Save Frame As > File... (Cmd/Ctrl+Alt+S).
    pub const SAVE_FRAME_AS: &str = "motion.comp.save_frame_as_file";
    /// Toggle the Timeline between layer bars and the Graph Editor (AE Shift+F3).
    pub const GRAPH_EDITOR: &str = "motion.timeline.graph_editor";
    /// Animation > Add Expression (AE Alt+Shift+=): toggles the selected
    /// properties' expressions.
    pub const ADD_EXPRESSION: &str = "motion.anim.add_expression";
    /// Layer > Switches > Enable / Disable Expressions: every expression of the
    /// selected layers.
    pub const ENABLE_EXPRESSIONS: &str = "motion.layer.enable_expressions";
    pub const DISABLE_EXPRESSIONS: &str = "motion.layer.disable_expressions";
    /// Layer > Reveal > Reveal Expression Errors: the properties whose expressions
    /// fail, revealed in the Timeline.
    pub const REVEAL_EXPRESSION_ERRORS: &str = "motion.layer.reveal_expression_errors";
    /// Animation > Keyframe Assistant > Convert Expression to Keyframes.
    pub const CONVERT_EXPRESSION: &str = "motion.anim.convert_expression_to_keyframes";
    /// Animation > Set Keyframe (AE: "Add “Position” Keyframe" / "Remove …"):
    /// a keyframe at the current time on the selected properties, or, when
    /// all of them have one there, removes those.
    pub const SET_KEYFRAME: &str = "motion.anim.set_keyframe";
    /// Edit > Copy Expression Only: the selected properties' expressions (the
    /// selected layers' when no property is selected).
    pub const COPY_EXPRESSION_ONLY: &str = "motion.edit.copy_expression_only";
    /// Edit > Copy with Property Links (AE Cmd/Ctrl+Alt+C) / Copy with Relative
    /// Property Links: what Paste makes is linked to the original by
    /// expressions (`comp("Comp 1").layer("A")…` / `thisComp.layer("A")…`).
    pub const COPY_WITH_LINKS: &str = "motion.edit.copy_with_property_links";
    pub const COPY_WITH_RELATIVE_LINKS: &str = "motion.edit.copy_with_relative_property_links";
    /// Edit > Lift Work Area / Extract Work Area: the work area's part of the
    /// selected layers (all unlocked layers when none is selected) goes; Extract
    /// closes the gap.
    pub const LIFT_WORK_AREA: &str = "motion.edit.lift_work_area";
    pub const EXTRACT_WORK_AREA: &str = "motion.edit.extract_work_area";
    /// Animation > Keyframe Assistant > Exponential Scale (two Scale keys).
    pub const EXPONENTIAL_SCALE: &str = "motion.anim.exponential_scale";
    /// Animation > Keyframe Assistant > Sequence Layers… (its dialog).
    pub const SEQUENCE_LAYERS: &str = "motion.anim.sequence_layers";
    /// Animation > Keyframe Interpolation… (AE Cmd/Ctrl+Alt+K).
    pub const KEY_INTERPOLATION: &str = "motion.anim.keyframe_interpolation";
    /// Animation > Keyframe Velocity… (AE Cmd/Ctrl+Shift+K).
    pub const KEY_VELOCITY: &str = "motion.anim.keyframe_velocity";
    /// Edit > Select Keyframe Label Group ▸ (params `{"scope": "selected_layers" |
    /// "all_layers" | "visible_selected_layers" | "visible_all_layers"}`).
    pub const SELECT_KEY_LABEL_GROUP: &str = "motion.edit.select_keyframe_label_group";
    /// Layer > Markers > Add Marker (AE numpad *, Mac Control+8): a layer marker at
    /// the current time on each selected layer, or a comp marker when none is.
    pub const ADD_MARKER: &str = "motion.layer.add_marker";
    /// Animation > Animate Text > … (params `{"property": "position"}`): a new
    /// animator on each selected text layer.
    pub const ANIMATE_TEXT: &str = "motion.anim.animate_text";
    pub const WARP_STABILIZER: &str = "motion.anim.warp_stabilizer_vfx";
    pub const TRACK_CAMERA: &str = "motion.anim.track_camera";
    pub const TRACK_MOTION: &str = "motion.anim.track_motion";
    /// Animation > Track this Property: a track whose motion target is the
    /// selected property (its motion source asked for first).
    pub const TRACK_THIS_PROPERTY: &str = "motion.anim.track_this_property";
    /// \: from the Composition panel to the Timeline, from anywhere else to
    /// the Composition panel (AE: Switch Between Composition/Timeline Panels).
    pub const TOGGLE_VIEWER_TIMELINE: &str = "motion.panel.toggle_viewer_timeline";
    /// Cmd/Ctrl+Alt+W: the viewer's Close All (every open comp).
    pub const CLOSE_ALL: &str = "motion.window.close_all";
    /// Enter / Return in the Composition panel (AE: Open Layer Source in Layer
    /// Panel): a pre-comp's composition, any other layer in the Layer panel.
    pub const OPEN_SOURCE: &str = "motion.layer.open_source";
    /// Esc (AE: Cancel Preview): stops a preview that is playing.
    pub const CANCEL_PREVIEW: &str = "motion.comp.cancel_all_previews";
    /// The work area fills the Timeline's time graph (AE: Zoom to Work Area).
    pub const ZOOM_WORK_AREA: &str = "motion.timeline.zoom_to_work_area";
    /// Return in the Timeline: rename the selected layer.
    pub const RENAME_LAYER: &str = "motion.timeline.rename";
    /// Enter in the Project panel (AE: Open Footage Item in Footage Panel).
    pub const OPEN_ITEM: &str = "motion.project.open_item";
    /// Animation > Track Mask: the Tracker panel's mask tracking for the
    /// selected masks.
    pub const TRACK_MASK: &str = "motion.anim.track_mask";
    /// Animation > Add Text Selector > Range: to the last animator.
    pub const ADD_TEXT_SELECTOR: &str = "motion.anim.add_text_selector";
    pub const REMOVE_ALL_TEXT_ANIMATORS: &str = "motion.anim.remove_all_text_animators";
    /// Numbered comp marker N at the current time (AE Shift+0–9 on the main
    /// keyboard; params `{"number": n}`): the comp marker whose comment is "N",
    /// moved here when it exists, else added.
    pub const SET_COMP_MARKER: &str = "motion.timeline.set_comp_marker";
    /// Go to numbered comp marker N (AE 0–9 on the main keyboard).
    pub const GO_TO_COMP_MARKER: &str = "motion.timeline.go_to_comp_marker";
    /// Add a marker through the Marker dialog (AE Alt+numpad *, Mac Option+Control+8).
    pub const ADD_MARKER_DIALOG: &str = "motion.timeline.add_marker_with_dialog";
    /// Layer > Markers > Delete All Markers (of the selected layers).
    pub const DELETE_ALL_MARKERS: &str = "motion.layer.delete_all_markers";
    /// Layer > Markers > Lock Markers (of the selected layers, a toggle).
    pub const LOCK_MARKERS: &str = "motion.layer.lock_markers";
    pub const UPDATE_MARKERS: &str = "motion.layer.update_markers_from_source";
    /// Composition > Responsive Design — Time: a protected-region comp marker
    /// from the comp start to the CTI, from the CTI to the end, over the work area.
    pub const CREATE_INTRO: &str = "motion.comp.create_intro";
    pub const CREATE_OUTRO: &str = "motion.comp.create_outro";
    pub const PROTECT_WORK_AREA: &str = "motion.comp.create_protected_region_from_work_area";
    /// Shell clipboard actions (Cmd+C / Cmd+V outside text fields).
    pub const COPY: &str = "edit.copy";
    pub const PASTE: &str = "edit.paste";
    /// Edit > Paste Reversed Keyframes (AE Cmd/Ctrl+Shift+V).
    pub const PASTE_REVERSED: &str = "motion.edit.paste_reversed_keyframes";
    /// Edit > Cut: Copy, then Clear.
    pub const CUT: &str = "edit.cut";
    /// Layer ▸ Switches ▸ Shy, Lock … and Layer ▸ 3D Layer: params `{"switch":
    /// "<attr>"}` (see [`super::SWITCHES`]); toggles the selected layers.
    pub const LAYER_SWITCH: &str = "motion.layer.switch";
    /// Layer ▸ Track Matte ▸ … (params `{"matte": "alpha", "source": "above"}`).
    pub const TRACK_MATTE: &str = "motion.layer.track_matte";
    /// ; — zoom in to frames (again: the whole comp); Shift+; — the whole
    /// comp and back to the last zoom.
    pub const ZOOM_FRAMES: &str = "motion.timeline.zoom_to_frames";
    pub const ZOOM_TOGGLE: &str = "motion.timeline.zoom_toggle_full";
    pub const ZOOM_IN_TIME: &str = "timeline.zoom_in";
    pub const ZOOM_OUT_TIME: &str = "timeline.zoom_out";
    /// D: scroll the Timeline to the CTI; X: the selected layer to the top.
    pub const SCROLL_TO_NOW: &str = "motion.timeline.scroll_to_current_time";
    pub const SCROLL_LAYER_TOP: &str = "motion.timeline.scroll_selected_layer_to_top";
    /// Ctrl+`: show / hide every property of the selected layers.
    pub const TWIRL: &str = "motion.timeline.twirl";
    /// Ctrl+Alt+V: paste layers at the current time.
    pub const PASTE_AT_TIME: &str = "motion.edit.paste_at_current_time";
    /// Ctrl+Down / Ctrl+Up (Shift adds): the next layer down / up the stack.
    pub const SELECT_NEXT_LAYER: &str = "motion.layer.select_next";
    pub const SELECT_PREV_LAYER: &str = "motion.layer.select_previous";
    /// Numpad 1–9 (Shift toggles): layer number N.
    pub const SELECT_LAYER_N: &str = "motion.timeline.select_layer";
    /// Alt+PageUp / PageDown (Shift ×10): the selected layers a frame earlier
    /// / later.
    pub const NUDGE_TIME: &str = "motion.layer.nudge_time";
    /// Alt+Left / Right (Shift ×10): the selected keyframes a frame earlier /
    /// later.
    pub const NUDGE_KEYS: &str = "motion.timeline.nudge_keyframes";
    /// Numpad + / − with no modifier, Ctrl or Alt, Ctrl+Alt (Shift ×10):
    /// rotation, scale, opacity of the selected layers by `delta`.
    pub const NUDGE_ROTATION: &str = "motion.layer.nudge_rotation";
    pub const NUDGE_SCALE: &str = "motion.layer.nudge_scale";
    pub const NUDGE_OPACITY: &str = "motion.layer.nudge_opacity";
    /// Ctrl+Alt+B: the work area spans the selected layers.
    pub const WORK_AREA_TO_SELECTION: &str = "motion.comp.set_work_area_to_selection";
    /// Shift+Home / Shift+End: the CTI to the work area's first / last frame.
    pub const GO_WORK_AREA_START: &str = "motion.comp.go_to_work_area_start";
    pub const GO_WORK_AREA_END: &str = "motion.comp.go_to_work_area_end";
    /// Ctrl+Alt+Shift+Left / Right: the previous / next layer in or out point.
    pub const GO_PREV_IN_OUT: &str = "motion.comp.go_to_previous_in_or_out_point";
    pub const GO_NEXT_IN_OUT: &str = "motion.comp.go_to_next_in_or_out_point";
    /// Alt+Home / Alt+End: the selected layers' in point to the comp start, out
    /// point to the comp end.
    pub const IN_TO_COMP_START: &str = "motion.layer.move_in_point_to_comp_start";
    pub const OUT_TO_COMP_END: &str = "motion.layer.move_out_point_to_comp_end";
    /// Ctrl+Shift+, / Ctrl+Alt+,: stretch the in / out point to the CTI.
    pub const STRETCH_IN: &str = "motion.timeline.stretch_in_point_to_current_time";
    pub const STRETCH_OUT: &str = "motion.timeline.stretch_out_point_to_current_time";
    /// Ctrl+Alt+A: every keyframe and property the Timeline shows.
    pub const SELECT_VISIBLE_KEYS: &str = "motion.timeline.select_all_visible_keyframes";
    /// Shift+F2, Ctrl+Alt+Shift+A: no keyframe or property selected (layers stay).
    pub const DESELECT_KEYS: &str = "motion.comp.deselect_all_keyframes";
    /// Shift+J / Shift+K: the previous / next keyframe of the selected
    /// properties (else of the selected layers).
    pub const PREV_SELECTED_KEY: &str = "motion.timeline.previous_keyframe_in_selection";
    pub const NEXT_SELECTED_KEY: &str = "motion.timeline.next_keyframe_in_selection";
    /// F4 / Shift+F4 (the Timeline handles them).
    pub const TOGGLE_SWITCHES_MODES: &str = "motion.timeline.toggle_switches_modes";
    pub const TOGGLE_PARENT_COLUMN: &str = "motion.timeline.toggle_parent_column";
    /// Layer ▸ Blending Mode ▸ … (params `{"mode": "multiply"}`).
    pub const BLENDING_MODE: &str = "motion.layer.blending_mode";
    /// Layer ▸ Next / Previous Blending Mode (AE Shift+= / Shift+-; `{"step": ±1}`).
    pub const BLENDING_MODE_STEP: &str = "motion.layer.blending_mode_step";
    pub const UNLOCK_ALL_LAYERS: &str = "motion.layer.unlock_all_layers";
    pub const SHOW_ALL_VIDEO: &str = "motion.layer.show_all_video";
    pub const HIDE_OTHER_VIDEO: &str = "motion.layer.hide_other_video";
    /// Layer ▸ Quality: params `{"quality": "best" | "draft"}`.
    pub const QUALITY: &str = "motion.layer.quality";
    /// Layer ▸ Frame Blending: params `{"mode": "off" | "frame_mix" | "pixel_motion"}`.
    pub const FRAME_BLENDING: &str = "motion.layer.frame_blending";
    /// Layer ▸ Quality ▸ Sampling: params `{"sampling": "bilinear" | "bicubic"}`.
    pub const SAMPLING: &str = "motion.layer.sampling";
    /// Edit ▸ Label ▸ colour: params `{"label": 0..=16}`.
    pub const LABEL: &str = "motion.edit.label";
    pub const SELECT_LABEL_GROUP: &str = "motion.edit.select_label_group";
    /// Layer ▸ Transform ▸ Flip Horizontal / Flip Vertical (Scale X / Y negated).
    pub const FLIP_HORIZONTAL: &str = "motion.layer.flip_horizontal";
    /// Layer ▸ Transform ▸ Anchor Point… / Position… / Scale… / Orientation… /
    /// Rotation… / Opacity…: params `{"attr": "position"}` (the value dialog).
    pub const TRANSFORM_DIALOG: &str = "motion.layer.transform_dialog";
    /// Layer ▸ Time: Enable Time Remapping (Cmd/Ctrl+Alt+T, toggles),
    /// Time-Reverse Layer (Cmd/Ctrl+Alt+R), Freeze Frame, Freeze On Last Frame.
    pub const TIME_REMAP: &str = "motion.layer.enable_time_remapping";
    pub const TIME_REVERSE: &str = "motion.layer.time_reverse_layer";
    pub const FREEZE_FRAME: &str = "motion.layer.freeze_frame";
    pub const FREEZE_LAST: &str = "motion.layer.freeze_on_last_frame";
    /// File ▸ New ▸ New Folder (Cmd/Ctrl+Alt+Shift+N).
    pub const NEW_FOLDER: &str = "motion.file.new_folder";
    /// Layer ▸ Open Layer: the selected layer in the Layer panel.
    pub const OPEN_LAYER: &str = "motion.layer.open_layer";
    /// Layer ▸ Open Layer Source (Alt+Enter): a pre-comp's composition, footage
    /// in the Footage panel.
    pub const OPEN_LAYER_SOURCE: &str = "motion.layer.open_layer_source";
    /// File ▸ Add Footage to Comp (Cmd/Ctrl+/): the selected Project items as
    /// layers of the active comp.
    pub const ADD_FOOTAGE_TO_COMP: &str = "motion.file.add_footage_to_comp";
    /// Edit ▸ Edit Original (Cmd/Ctrl+E).
    pub const EDIT_ORIGINAL: &str = "motion.edit.edit_original";
    /// Edit ▸ Label ▸ Edit Label Colors…: Preferences ▸ Labels.
    pub const EDIT_LABEL_COLORS: &str = "motion.edit.edit_label_colors";
    pub const RENDER_TEMPLATES: &str = "motion.edit.templates_render_settings";
    pub const OUTPUT_TEMPLATES: &str = "motion.edit.templates_output_module";
    /// Animation ▸ Separate Dimensions (Position of the selected layers).
    pub const SEPARATE_DIMENSIONS: &str = "motion.anim.separate_dimensions";
    /// Layer ▸ Camera ▸ Camera Settings… (and View ▸): the selected camera, else
    /// the comp's active camera.
    pub const CAMERA_SETTINGS: &str = "motion.layer.camera_settings";
    /// Layer ▸ Reveal ▸ Reveal Layer Source in Project / Reveal Composition in
    /// Project: the Project panel selects and scrolls to the item.
    pub const REVEAL_SOURCE_IN_PROJECT: &str = "motion.layer.reveal_layer_source_in_project";
    pub const REVEAL_IN_FLOWCHART: &str = "motion.layer.reveal_layer_in_project_flowchart";
    /// File ▸ Interpret Footage ▸ Remember Interpretation (Cmd/Ctrl+Alt+C) /
    /// Apply Interpretation (Cmd/Ctrl+Alt+V).
    pub const REMEMBER_INTERPRETATION: &str = "motion.file.remember_interpretation";
    pub const APPLY_INTERPRETATION: &str = "motion.file.apply_interpretation";
    /// Composition ▸ Crop Comp to Region of Interest / to Selected Layer(s)
    /// Bounds.
    pub const CROP_TO_ROI: &str = "motion.comp.crop_comp_to_region_of_interest";
    pub const CROP_TO_LAYERS: &str = "motion.comp.crop_comp_to_selected_layer_bounds";
    /// Layer ▸ Camera ▸ Link Focus Distance to Point of Interest / to Layer,
    /// Set Focus Distance to Layer.
    pub const FOCUS_TO_POI: &str = "motion.layer.link_focus_distance_to_point_of_interest";
    pub const LINK_FOCUS_TO_LAYER: &str = "motion.layer.link_focus_distance_to_layer";
    pub const SET_FOCUS_TO_LAYER: &str = "motion.layer.set_focus_distance_to_layer";
    /// Layer ▸ Camera ▸ Create Orbit Null, Layer ▸ Light ▸ Control Light with
    /// Camera.
    pub const ORBIT_NULL: &str = "motion.layer.create_orbit_null";
    pub const CONTROL_LIGHT: &str = "motion.layer.control_light_with_camera";
    pub const STEREO_RIG: &str = "motion.layer.create_stereo_3d_rig";
    pub const ENV_BACKGROUND: &str = "motion.layer.create_environment_light_background_layer";
    pub const VR_ENVIRONMENT: &str = "motion.comp.create_vr_environment";
    pub const EXTRACT_CUBEMAP: &str = "motion.comp.extract_cubemap";
    /// Switch to Next / Previous Item in Viewer (Shift+. / Shift+,): the
    /// comps open in the viewer, in turn.
    pub const NEXT_VIEWER_ITEM: &str = "motion.panel.select_next_viewer";
    pub const PREVIOUS_VIEWER_ITEM: &str = "motion.panel.select_previous_viewer";
    /// Toggle Casts Shadows for Selected 3D Layers (Alt+Shift+C).
    pub const TOGGLE_CASTS_SHADOWS: &str = "motion.layer.casts_shadows";
    /// Layer > Create > Create 3D Layer Instance.
    pub const LAYER_INSTANCE: &str = "motion.layer.create_3d_layer_instance";
    /// Replace Selected Layers with Selected Project Item (Cmd/Ctrl+Alt+/).
    pub const REPLACE_SOURCE: &str = "motion.file.replace_layer_with_footage";
    /// Show Flowchart for Project (Cmd/Ctrl+F11).
    pub const PROJECT_FLOWCHART: &str = "motion.file.project_flowchart";
    /// Switch Between Current and Last Accessed Composition (Shift+Esc).
    pub const LAST_COMP: &str = "motion.panel.activate_most_recent_viewer";
    /// File ▸ Dependencies ▸ Collect Files… (its dialog).
    pub const COLLECT_FILES: &str = crate::dialogs::collect_files::ACTION;
    /// File ▸ Dependencies ▸ Package Project… (BAE's; its dialog).
    pub const PACKAGE_PROJECT: &str = crate::dialogs::package_project::ACTION;
    /// Project panel / Flowchart: Delete without AE's question (Cmd/Ctrl+Delete).
    pub const CLEAR_WITHOUT_WARNING: &str = crate::dialogs::delete_items::CLEAR_WITHOUT_WARNING;
    /// Help ▸ Keyboard Shortcuts… (the shortcut editor) and Help ▸ Provide
    /// Feedback… (the project's issue tracker).
    pub const HELP_SHORTCUTS: &str = "motion.help.keyboard_shortcuts";
    pub const FEEDBACK: &str = "motion.help.provide_feedback";
    /// Help ▸ docs pages on the project's GitHub (`docs/` under `dev`).
    pub const IN_APP_TUTORIALS: &str = "motion.help.in_app_tutorials";
    pub const ONLINE_TUTORIALS: &str = "motion.help.online_tutorials";
    pub const SCRIPTING_HELP: &str = "motion.help.scripting_help";
    pub const EXPRESSION_REFERENCE: &str = "motion.help.expression_reference";
    pub const EFFECT_REFERENCE: &str = "motion.help.effect_reference";
    pub const ANIMATION_PRESETS_HELP: &str = "motion.help.animation_presets";
    pub const ONLINE_USER_FORUMS: &str = "motion.help.online_user_forums";
    /// Close Timeline Panels to the Left / Right (no default shortcut).
    pub const CLOSE_TIMELINES_LEFT: &str = "motion.timeline.close_timeline_panels_to_left";
    pub const CLOSE_TIMELINES_RIGHT: &str = "motion.timeline.close_timeline_panels_to_right";
    /// Layer > Scene Edit Detection… (its dialog).
    pub const SCENE_EDIT: &str = crate::dialogs::scene_edit::ACTION;
    /// Layer ▸ Camera ▸ Create Cameras from 3D Model, Layer ▸ Light ▸ Create
    /// Lights from 3D Model.
    pub const MODEL_CAMERAS: &str = "motion.layer.create_cameras_from_3d_model";
    pub const MODEL_LIGHTS: &str = "motion.layer.create_lights_from_3d_model";
    /// Layer ▸ New ▸ 3D Shape ▸ Cube … Cylinder (`{"shape": "cube"}`).
    pub const NEW_3D_SHAPE: &str = "motion.layer.new_3d_shape";
    /// Help ▸ Enable Logging (a toggle: debug-level lines in the session log)
    /// and Reveal Logging File.
    pub const ENABLE_LOGGING: &str = "motion.help.enable_logging";
    /// File ▸ Dependencies ▸ Remove Unused Footage / Consolidate All Footage /
    /// Reduce Project (the items selected in the Project panel are kept).
    pub const REMOVE_UNUSED: &str = "motion.file.remove_unused_footage";
    /// File ▸ Dependencies ▸ Find Missing Footage: the Project panel lists the
    /// footage whose file is not found.
    pub const FIND_MISSING_FOOTAGE: &str = "motion.file.find_missing_footage";
    /// Edit ▸ Purge ▸ … (`{"what": …}`): the memory caches here; the undo
    /// steps and the disk cache in the shell (not handled here).
    pub use bae_ui::action::ids::PURGE;
    /// File ▸ Dependencies ▸ Find Missing Effects / Fonts: the Project panel
    /// lists the comps that use them.
    pub const FIND_MISSING_EFFECTS: &str = "motion.file.find_missing_effects";
    pub const FIND_MISSING_FONTS: &str = "motion.file.find_missing_fonts";
    /// Help ▸ System Compatibility Report…
    pub const SYSTEM_REPORT: &str = "motion.help.system_compatibility_report";
    pub const CONSOLIDATE: &str = "motion.file.consolidate_all_footage";
    pub const REDUCE_PROJECT: &str = "motion.file.reduce_project";
    pub const REVEAL_LOG: &str = "motion.help.reveal_logging_file";
    /// Layer ▸ Transform ▸ Reset: AE's default transform (anchor point in the
    /// middle of the content, at the comp's center, 100%, no rotation).
    pub const RESET_TRANSFORM: &str = "motion.layer.reset_transform";
    /// Layer ▸ Transform ▸ Center Anchor Point in Layer Content
    /// (Cmd/Ctrl+Alt+Home): the layer stays where it is.
    pub const CENTER_ANCHOR: &str = "motion.layer.center_anchor_point_in_layer_content";
    pub const FLIP_VERTICAL: &str = "motion.layer.flip_vertical";
    /// Layer ▸ Transform ▸ Center In View (AE Ctrl+Home): the anchor point to the
    /// middle of the comp.
    pub const CENTER_IN_VIEW: &str = "motion.layer.center_in_view";
    /// Layer ▸ Transform ▸ Fit to Comp (Ctrl+Alt+F), Fit to Comp Width
    /// (Ctrl+Alt+Shift+H), Fit to Comp Height (Ctrl+Alt+Shift+G).
    pub const FIT_TO_COMP: &str = "motion.layer.fit_to_comp";
    pub const FIT_TO_COMP_WIDTH: &str = "motion.layer.fit_to_comp_width";
    pub const FIT_TO_COMP_HEIGHT: &str = "motion.layer.fit_to_comp_height";
}

/// The layer switches the Layer menu toggles (`layer.set_attr` attributes) with
/// their English names (AE's menu titles).
pub const SWITCHES: &[(&str, &str)] = &[
    ("shy", "Shy"),
    ("locked", "Lock"),
    ("audio_enabled", "Audio"),
    ("enabled", "Video"),
    ("effects_enabled", "Effect"),
    ("solo", "Solo"),
    ("collapse_transformation", "Collapse"),
    ("motion_blur", "Motion Blur"),
    ("adjustment_layer", "Adjustment Layer"),
    ("three_d", "3D Layer"),
    ("preserve_transparency", "Preserve Transparency"),
    ("guide", "Guide Layer"),
    ("environment_layer", "Environment Layer"),
];

/// Frames Alt+Numpad 0 previews, up to the current one (AE's default 5).
const NUMPAD0_N_FRAMES: u32 = 5;

/// Whether a switch is on for a layer.
pub(crate) fn switch_on(stage: &bae_model::Stage, layer: &PrimPath, attr: &str) -> bool {
    stage
        .prim(layer)
        .and_then(|v| query::static_value(&v, attr))
        .and_then(|v| v.as_bool())
        .unwrap_or(false)
}

/// A layer's quality (`best`, `draft`, `wireframe`).
pub(crate) fn quality_of(stage: &bae_model::Stage, layer: &PrimPath) -> String {
    stage
        .prim(layer)
        .and_then(|v| query::static_value(&v, "quality"))
        .and_then(|v| v.as_str().map(str::to_owned))
        .unwrap_or_else(|| "best".to_owned())
}

/// Every layer of `comp` and of the comps nested in it (each comp once).
fn layers_with_nested(stage: &bae_model::Stage, comp: &PrimPath) -> Vec<PrimPath> {
    let mut out = Vec::new();
    let mut seen = std::collections::HashSet::new();
    let mut stack = vec![comp.clone()];
    while let Some(c) = stack.pop() {
        if !seen.insert(c.clone()) {
            continue;
        }
        for layer in query::comp_layers(stage, &c) {
            if query::layer_kind(stage, &layer).as_deref() == Some("pre_comp")
                && let Some(source) = bae_motion::markers::marker_source(stage, &layer)
            {
                stack.push(source);
            }
            out.push(layer);
        }
    }
    out
}

/// A layer's label (0 = none, 1–16).
/// A layer's Sampling (`bilinear`, AE's default, or `bicubic`).
pub(crate) fn sampling_of(stage: &bae_model::Stage, layer: &PrimPath) -> String {
    stage
        .prim(layer)
        .and_then(|v| query::static_value(&v, "sampling"))
        .and_then(|v| v.as_str().map(str::to_owned))
        .unwrap_or_else(|| "bilinear".to_owned())
}

pub(crate) fn label_of(stage: &bae_model::Stage, layer: &PrimPath) -> i64 {
    stage
        .prim(layer)
        .and_then(|v| query::static_value(&v, "label"))
        .and_then(|v| v.as_f64())
        .map_or(0, |v| v as i64)
}

/// The layers of `layers` Frame Blending applies to (moving footage), with
/// their modes.
pub(crate) fn frame_blending_targets(
    stage: &bae_model::Stage,
    layers: &[PrimPath],
) -> Vec<PrimPath> {
    layers
        .iter()
        .filter(|l| crate::timeline::frame_blending_switch(stage, l).is_some())
        .cloned()
        .collect()
}

/// Timeline switch painting and menu toggles share the single undoable edit.
/// Move ([ / ], Alt-click In / Out) or stretch (Cmd+Shift+, / Cmd+Alt+,,
/// Cmd-click In / Out) `layer` so its In or Out point is at `now`.
pub(crate) fn edge_to_time(
    cx: &mut PanelContext<'_>,
    stage: &bae_model::Stage,
    layer: &PrimPath,
    id: &str,
    now: Time,
    frame: Time,
) {
    let t = query::layer_timing(stage, layer);
    match id {
        ids::STRETCH_IN | ids::STRETCH_OUT => {
            let (a, b) = (t.in_point.min(t.out_point), t.in_point.max(t.out_point));
            let (duration, hold) = if id == ids::STRETCH_IN {
                (b - now, "out_point")
            } else {
                (now + frame - a, "in_point")
            };
            if duration > Time::ZERO {
                cx.invoke_with(
                    "layer.time_stretch",
                    json!({"layers": [layer], "new_duration": duration, "hold": hold}),
                );
            }
        }
        _ => {
            let delta = if id == ids::MOVE_IN {
                now - t.in_point
            } else {
                now + frame - t.out_point
            };
            if delta != Time::ZERO {
                cx.invoke_with(
                    "layer.shift_time",
                    json!({"layers": [layer], "delta": delta}),
                );
            }
        }
    }
}

/// How soon the next keypad digit must follow to extend the layer number.
const LAYER_DIGITS: Duration = Duration::from_millis(600);

/// A keypad digit: layer `digit`, or the number typed so far extended by it.
fn type_layer_digit(
    stage: &bae_model::Stage,
    s: &mut crate::session::Session,
    comp: &PrimPath,
    digit: usize,
    toggle: bool,
) {
    let pending = s.layer_number.take().filter(|n| {
        n.at.elapsed() < LAYER_DIGITS && n.toggle == toggle && n.number * 10 + digit <= 999
    });
    let (number, before) = match pending {
        Some(n) => (n.number * 10 + digit, n.before),
        None => (digit, s.selected_layers.clone()),
    };
    s.layer_number = Some(crate::session::LayerNumber {
        at: Instant::now(),
        number,
        toggle,
        before: before.clone(),
    });
    let Some(layer) = number
        .checked_sub(1)
        .and_then(|i| query::comp_layers(stage, comp).get(i).cloned())
    else {
        return;
    };
    s.selected_layers = if toggle {
        let mut v = before;
        match v.iter().position(|x| *x == layer) {
            Some(i) => {
                v.remove(i);
            }
            None => v.push(layer),
        }
        v
    } else {
        vec![layer]
    };
}

/// Sets a switch of `comp`: in the comps nested in it as well, where the preference Switches
/// Affect Nested Comps says so.
pub(crate) fn set_comp_switch(cx: &mut PanelContext<'_>, comp: &PrimPath, switch: &str, on: bool) {
    let nested =
        crate::prefs::current(cx.resources).bool("composition.switches_affect_nested_comps");
    cx.invoke_with(
        "comp.set_switch",
        json!({"comp": comp, "switch": switch, "on": on, "nested": nested}),
    );
}

pub(crate) fn set_layer_switch(
    cx: &mut PanelContext<'_>,
    layers: impl serde::Serialize,
    attr: &str,
    value: bae_model::Value,
) {
    set_layer_switches(cx, layers, attr, value, None);
}

/// [`set_layer_switch`], with the `sampling` a click on the quality switch sets as well.
pub(crate) fn set_layer_switches(
    cx: &mut PanelContext<'_>,
    layers: impl serde::Serialize,
    attr: &str,
    value: bae_model::Value,
    sampling: Option<&str>,
) {
    let mut params = json!({"layers": layers, "attr": attr, "value": value});
    if let Some(sampling) = sampling {
        params["sampling"] = json!(sampling);
    }
    let prefs = crate::prefs::current(cx.resources);
    if matches!(attr, "frame_blending" | "motion_blur") {
        params["enable_comp_switch"] =
            json!(prefs.bool("previews.auto_enable_frame_blending_motion_blur"));
    }
    if matches!(attr, "frame_blending" | "motion_blur" | "quality") {
        params["nested"] = json!(prefs.bool("composition.switches_affect_nested_comps"));
    }
    cx.invoke_with("layer.set_attr", params);
}

/// `(id, English title)` of every motion action, for the shortcut editor.
pub const ACTIONS: &[(&str, &str)] = &[
    (ids::INTERPRET_FOOTAGE, "Interpret Footage: Main..."),
    (ids::INTERPRET_FOOTAGE_PROXY, "Interpret Footage: Proxy..."),
    (ids::MANAGE_EFFECTS, "Manage Effects..."),
    (ids::BROWSE_PRESETS, "Browse Presets..."),
    (ids::SAVE_PRESET, "Save Animation Preset..."),
    (ids::APPLY_PRESET, "Apply Animation Preset..."),
    (ids::TIME_STRETCH, "Time Stretch..."),
    (ids::AUTO_ORIENT, "Auto-Orient..."),
    (ids::GO_TO_TIME, "Go to Time..."),
    (ids::PROJECT_SETTINGS, "Project Settings..."),
    (ids::ADD_EXPRESSION, "Add Expression"),
    (ids::ENABLE_EXPRESSIONS, "Enable Expressions"),
    (ids::DISABLE_EXPRESSIONS, "Disable Expressions"),
    (ids::REVEAL_EXPRESSION_ERRORS, "Reveal Expression Errors"),
    (ids::CONVERT_EXPRESSION, "Convert Expression to Keyframes"),
    (ids::SET_KEYFRAME, "Set Keyframe"),
    (
        "motion.anim.null_controllers_for_path_points",
        "Null Controllers for Path Points",
    ),
    (
        "motion.anim.nulls_following_path_points",
        "Nulls Following Path Points",
    ),
    (
        "motion.anim.null_tracing_along_path",
        "Null Tracing Along Path",
    ),
    (
        crate::path_nulls::POSITIONAL,
        "Null Controllers for Positional Points",
    ),
    (ids::TRACK_THIS_PROPERTY, "Track this Property"),
    // Panel keys (Project panel, Effect Controls, Render Queue).
    (crate::render_queue::keys::SELECT_NEXT, "Select Next Item"),
    (
        crate::render_queue::keys::SELECT_PREVIOUS,
        "Select Previous Item",
    ),
    (
        crate::render_queue::keys::TWIRL_OPEN,
        "Expand Selected Item",
    ),
    (
        crate::render_queue::keys::TWIRL_CLOSED,
        "Collapse Selected Item",
    ),
    (crate::render_queue::keys::START, "Start Render"),
    // AE's text shortcuts while editing text in the viewer (TextLayerUI).
    (
        "motion.tool.text_align_left",
        "Align Selected Text Left (Horiz) or Top (Vert)",
    ),
    (
        "motion.tool.text_align_center",
        "Align Selected Text Center (Horiz or Vert)",
    ),
    (
        "motion.tool.text_align_right",
        "Align Selected Text Right (Horiz) or Bottom (Vert)",
    ),
    (
        "motion.tool.text_justify_left",
        "Justify Paragraph; Left Align Last Line",
    ),
    (
        "motion.tool.text_justify_right",
        "Justify Paragraph; Right Align Last Line",
    ),
    (
        "motion.tool.text_justify_all",
        "Justify Paragraph; Force Last Line",
    ),
    (
        "motion.tool.text_all_caps",
        "Toggle All Caps for Selected Text",
    ),
    (
        "motion.tool.text_small_caps",
        "Toggle Small Caps for Selected Text",
    ),
    (
        "motion.tool.text_auto_leading",
        "Auto Leading for Selected Text",
    ),
    (
        "motion.tool.text_increase_font_size",
        "Increase Font Size by 2 px",
    ),
    (
        "motion.tool.text_increase_font_size_a_lot",
        "Increase Font Size by 10 px",
    ),
    (
        "motion.tool.text_decrease_font_size",
        "Decrease Font Size by 2 px",
    ),
    (
        "motion.tool.text_decrease_font_size_a_lot",
        "Decrease Font Size by 10 px",
    ),
    (
        "motion.tool.text_increase_leading",
        "Increase Leading by 2 px",
    ),
    (
        "motion.tool.text_increase_leading_a_lot",
        "Increase Leading by 10 px",
    ),
    (
        "motion.tool.text_decrease_leading",
        "Decrease Leading by 2 px",
    ),
    (
        "motion.tool.text_decrease_leading_a_lot",
        "Decrease Leading by 10 px",
    ),
    (
        "motion.tool.text_increase_baseline_shift",
        "Increase Baseline Shift by 2 px",
    ),
    (
        "motion.tool.text_increase_baseline_shift_a_lot",
        "Increase Baseline Shift by 10 px",
    ),
    (
        "motion.tool.text_decrease_baseline_shift",
        "Decrease Baseline Shift by 2 px",
    ),
    (
        "motion.tool.text_decrease_baseline_shift_a_lot",
        "Decrease Baseline Shift by 10 px",
    ),
    (
        "motion.tool.text_increase_kerning",
        "Increase Kerning or Tracking by 20 px",
    ),
    (
        "motion.tool.text_increase_kerning_a_lot",
        "Increase Kerning or Tracking by 100 px",
    ),
    (
        "motion.tool.text_decrease_kerning",
        "Decrease Kerning or Tracking by 20 units",
    ),
    (
        "motion.tool.text_decrease_kerning_a_lot",
        "Decrease Kerning or Tracking by 100 units",
    ),
    (
        "motion.tool.text_reset_tracking",
        "Reset Tracking of Selected Text",
    ),
    (
        "motion.tool.text_reset_horizontal_scale",
        "Reset Horizontal Scale of Selected Text",
    ),
    (
        "motion.tool.text_reset_vertical_scale",
        "Reset Vertical Scale of Selected Text",
    ),
    (
        "motion.tool.text_super_script",
        "Toggle Superscript for Selected Text",
    ),
    (
        "motion.tool.text_sub_script",
        "Toggle Subscript for Selected Text",
    ),
    (
        "motion.tool.text_toggle_composer",
        "Toggle Composer for Selected Paragraphs",
    ),
    (
        ids::TOGGLE_VIEWER_TIMELINE,
        "Switch Between Composition/Timeline Panels",
    ),
    (ids::CLOSE_ALL, "Close All"),
    (ids::OPEN_SOURCE, "Open Layer Source in Layer Panel"),
    (ids::CANCEL_PREVIEW, "Cancel Preview"),
    (ids::ZOOM_WORK_AREA, "Zoom to Work Area"),
    (ids::OPEN_ITEM, "Open Footage Item in Footage Panel"),
    (crate::render_queue::keys::STOP, "Stop Render"),
    (ids::TRACK_MASK, "Track Mask"),
    (ids::LIFT_WORK_AREA, "Lift Work Area"),
    (ids::EXTRACT_WORK_AREA, "Extract Work Area"),
    (ids::COPY_EXPRESSION_ONLY, "Copy Expression Only"),
    (ids::COPY_WITH_LINKS, "Copy with Property Links"),
    (
        ids::COPY_WITH_RELATIVE_LINKS,
        "Copy with Relative Property Links",
    ),
    (ids::EXPONENTIAL_SCALE, "Exponential Scale"),
    (ids::SEQUENCE_LAYERS, "Sequence Layers..."),
    (ids::PLAY, "Play/Stop"),
    (ids::CACHE_WHEN_IDLE, "Cache Frames When Idle"),
    (ids::GO_START, "Go to Start"),
    (ids::GO_END, "Go to End"),
    ("motion.file.find", "Find"),
    (ids::STEP, "Next Frame"),
    (ids::PREV_KEY, "Go to Previous Keyframe"),
    (ids::NEXT_KEY, "Go to Next Keyframe"),
    (ids::GO_IN, "Go to Layer In Point"),
    (ids::GO_OUT, "Go to Layer Out Point"),
    (ids::WORK_AREA_START, "Set Work Area Start"),
    (ids::WORK_AREA_END, "Set Work Area End"),
    (ids::TRIM_IN, "Trim Layer In Point"),
    (ids::TRIM_OUT, "Trim Layer Out Point"),
    (ids::MOVE_IN, "Move In Point to Current Time"),
    (ids::MOVE_OUT, "Move Out Point to Current Time"),
    (ids::DUPLICATE, "Duplicate"),
    (ids::SPLIT, "Split Layer"),
    (ids::DELETE, "Delete"),
    (ids::EASE, "Easy Ease"),
    (ids::TOGGLE_HOLD, "Toggle Hold Keyframe"),
    (ids::REVERSE_KEYS, "Time-Reverse Keyframes"),
    (ids::SELECT_ALL, "Select All"),
    (ids::DESELECT_ALL, "Deselect All"),
    (
        "motion.anim.convert_audio_to_keyframes",
        "Convert Audio to Keyframes",
    ),
    (ids::REVEAL, "Reveal Properties with Keyframes"),
    (ids::GO_TO, "Show in Timeline"),
    (ids::TOGGLE_KEY, "Add or Remove Keyframe at Current Time"),
    (ids::NEW_COMP, "New Composition"),
    (ids::COMP_SETTINGS, "Composition Settings"),
    (ids::MINI_FLOW, "Composition Mini-Flowchart"),
    (ids::COMP_FLOWCHART, "Composition Flowchart"),
    (ids::SET_POSTER_TIME, "Set Poster Time"),
    (ids::SAVE_PREVIEW, "Save Current Preview..."),
    (ids::PREVIEW_AUDIO, "Audio"),
    (ids::REVEAL_COMP_IN_PROJECT, "Reveal Composition in Project"),
    (
        ids::REVEAL_IN_FLOWCHART,
        "Reveal Layer in Project Flowchart",
    ),
    (ids::NEW_LAYER, "New"),
    (ids::TEXT_ORIENTATION, "Text Orientation"),
    (ids::LAYER_SETTINGS, "Layer Settings"),
    (ids::PRE_COMPOSE, "Pre-compose"),
    (ids::IMPORT_FILE, "Import File"),
    (ids::IMPORT_SOLID, "Solid..."),
    (ids::IMPORT_PLACEHOLDER, "Placeholder..."),
    (ids::IMPORT_AE_PROJECT, "After Effects Project..."),
    (
        ids::IMPORT_PREMIERE_PROJECT,
        "Import Adobe Premiere Project...",
    ),
    (ids::IMPORT_PREMIERE_SEQUENCE, "Import Premiere Sequence..."),
    (ids::REPLACE_WITH_SOLID, "Replace Footage: Solid..."),
    (
        ids::REPLACE_WITH_PLACEHOLDER,
        "Replace Footage: Placeholder...",
    ),
    (ids::SET_PROXY_FILE, "Set Proxy: File..."),
    (ids::SET_PROXY_NONE, "Set Proxy: None"),
    (ids::EXPORT_AE_SCRIPT, "AE Script (.jsx)..."),
    (ids::EXPORT_LOTTIE, "Lottie (.json)..."),
    (ids::EXPORT_FRAME_PDF, "Frame as PDF (.pdf)..."),
    (ids::EXPORT_FRAME_SVG, "Frame as SVG (.svg)..."),
    (
        ids::EXPORT_PREMIERE_PROJECT,
        "Export Adobe Premiere Project...",
    ),
    (ids::CREATE_PROXY_STILL, "Create Proxy: Still..."),
    (ids::CREATE_PROXY_MOVIE, "Create Proxy: Movie..."),
    (ids::NEW_COMP_FROM_SELECTION, "New Comp from Selection..."),
    (ids::REPLACE_FOOTAGE, "Replace Footage File"),
    (ids::REPLACE_WITH_LAYERS, "Replace with Layered Comp"),
    (ids::RELOAD_FOOTAGE, "Reload Footage"),
    (ids::FIND_MODEL_PICTURES, crate::model_layers::FIND_PICTURES),
    (ids::SCAN_CHANGED_FOOTAGE, "Scan for Changed Footage"),
    (
        ids::SHOW_FRAME_FILE_NAME,
        "Show Frame File Name in Info Panel",
    ),
    (ids::REVEAL_IN_EXPLORER, "Reveal in Explorer"),
    (ids::IMPORT_MULTIPLE, "Import Multiple Files"),
    (ids::ORDER, "Bring Layer Forward"),
    (ids::TRIM_COMP, "Trim Comp to Work Area"),
    (ids::ADD_TO_RENDER_QUEUE, "Add to Render Queue"),
    (ids::ADD_OUTPUT_MODULE, "Add Output Module"),
    (ids::PRE_RENDER, "Pre-render..."),
    (ids::SAVE_FRAME_AS, "Save Frame As File"),
    // Edit > Copy / Paste (Cmd+C / Cmd+V): selected keyframes.
    (ids::COPY, "Copy"),
    (ids::CUT, "Cut"),
    (ids::PASTE, "Paste"),
    (ids::PASTE_REVERSED, "Paste Reversed Keyframes"),
    (ids::LAYER_SWITCH, "Layer Switch"),
    (ids::TRACK_MATTE, "Track Matte"),
    (
        ids::TOGGLE_SWITCHES_MODES,
        "Toggle Switches / Modes Columns",
    ),
    (ids::TOGGLE_PARENT_COLUMN, "Show / Hide Parent Column"),
    (ids::ZOOM_FRAMES, "Zoom In to Frames"),
    (ids::ZOOM_TOGGLE, "Toggle Zoom Level"),
    (ids::SCROLL_TO_NOW, "Scroll to Current Time"),
    (ids::SCROLL_LAYER_TOP, "Scroll Selected Layer to Top"),
    (ids::PASTE_AT_TIME, "Paste Layers at Current Time"),
    (
        ids::WORK_AREA_TO_SELECTION,
        "Set Work Area to Selected Layers",
    ),
    (ids::GO_WORK_AREA_START, "Go to Work Area Start"),
    (ids::GO_WORK_AREA_END, "Go to Work Area End"),
    (ids::GO_PREV_IN_OUT, "Go to Previous Layer In or Out Point"),
    (ids::GO_NEXT_IN_OUT, "Go to Next Layer In or Out Point"),
    (
        ids::IN_TO_COMP_START,
        "Align Selected Layers' In Points to Composition Start",
    ),
    (
        ids::OUT_TO_COMP_END,
        "Align Selected Layers' Out Points to Composition End",
    ),
    (ids::STRETCH_IN, "Stretch Layer In Point to Current Time"),
    (ids::STRETCH_OUT, "Stretch Layer Out Point to Current Time"),
    (
        ids::SELECT_VISIBLE_KEYS,
        "Select All Visible Keyframes and Revealed Properties",
    ),
    (ids::DESELECT_KEYS, "Deselect All Keyframes and Properties"),
    (
        ids::PREV_SELECTED_KEY,
        "Go to Previous Keyframe on Selected Layers/Properties",
    ),
    (
        ids::NEXT_SELECTED_KEY,
        "Go to Next Keyframe on Selected Layers/Properties",
    ),
    (ids::BLENDING_MODE, "Blending Mode"),
    (ids::BLENDING_MODE_STEP, "Next Blending Mode"),
    (ids::UNLOCK_ALL_LAYERS, "Unlock All Layers"),
    (ids::SHOW_ALL_VIDEO, "Show All Video"),
    (ids::HIDE_OTHER_VIDEO, "Hide Other Video"),
    (ids::QUALITY, "Quality"),
    (ids::FRAME_BLENDING, "Frame Blending"),
    (ids::SAMPLING, "Sampling"),
    (ids::LABEL, "Label"),
    (ids::FLIP_HORIZONTAL, "Flip Horizontal"),
    (ids::TRANSFORM_DIALOG, "Transform"),
    (crate::masks::ids::NEW_MASK, "New Mask"),
    (crate::masks::ids::MASK_SHAPE, "Mask Shape..."),
    (crate::masks::ids::MASK_FEATHER, "Mask Feather..."),
    (crate::masks::ids::MASK_OPACITY, "Mask Opacity..."),
    (crate::masks::ids::MASK_EXPANSION, "Mask Expansion..."),
    (crate::masks::ids::RESET_MASK, "Reset Mask"),
    (crate::masks::ids::REMOVE_MASK, "Remove Mask"),
    (crate::masks::ids::REMOVE_ALL_MASKS, "Remove All Masks"),
    (crate::masks::ids::MASK_MODE, "Mask Mode"),
    (crate::masks::ids::MASK_INVERTED, "Inverted"),
    (crate::masks::ids::MASK_LOCKED, "Mask Locked"),
    (crate::masks::ids::UNLOCK_ALL_MASKS, "Unlock All Masks"),
    (crate::masks::ids::LOCK_OTHER_MASKS, "Lock Other Masks"),
    (crate::masks::ids::HIDE_LOCKED_MASKS, "Hide Locked Masks"),
    (crate::masks::ids::MASK_FEATHER_FALLOFF, "Feather Falloff"),
    (crate::masks::ids::MASK_MOTION_BLUR, "Mask Motion Blur"),
    (ids::RESET_TRANSFORM, "Reset"),
    (ids::TIME_REMAP, "Enable Time Remapping"),
    (ids::TIME_REVERSE, "Time-Reverse Layer"),
    (ids::FREEZE_FRAME, "Freeze Frame"),
    (ids::FREEZE_LAST, "Freeze On Last Frame"),
    (ids::NEW_FOLDER, "New Folder"),
    (ids::OPEN_LAYER, "Open Layer"),
    (ids::OPEN_LAYER_SOURCE, "Open Layer Source"),
    (ids::ADD_FOOTAGE_TO_COMP, "Add Footage to Comp"),
    (ids::EDIT_ORIGINAL, "Edit Original..."),
    (ids::EDIT_LABEL_COLORS, "Edit Label Colors..."),
    (ids::RENDER_TEMPLATES, "Render Settings Templates"),
    (ids::OUTPUT_TEMPLATES, "Output Module Templates"),
    (ids::SEPARATE_DIMENSIONS, "Separate Dimensions"),
    (ids::CAMERA_SETTINGS, "Camera Settings..."),
    (
        ids::REVEAL_SOURCE_IN_PROJECT,
        "Reveal Layer Source in Project",
    ),
    (ids::REMEMBER_INTERPRETATION, "Remember Interpretation"),
    (ids::APPLY_INTERPRETATION, "Apply Interpretation"),
    (ids::CROP_TO_ROI, "Crop Comp to Region of Interest"),
    (ids::CROP_TO_LAYERS, "Crop Comp to Selected Layer(s) Bounds"),
    (
        ids::FOCUS_TO_POI,
        "Link Focus Distance to Point of Interest",
    ),
    (ids::LINK_FOCUS_TO_LAYER, "Link Focus Distance to Layer"),
    (ids::SET_FOCUS_TO_LAYER, "Set Focus Distance to Layer"),
    (ids::ORBIT_NULL, "Create Orbit Null"),
    (ids::STEREO_RIG, "Create Stereo 3D Rig"),
    (ids::VR_ENVIRONMENT, "Create VR Environment..."),
    (ids::EXTRACT_CUBEMAP, "Extract Cubemap..."),
    (ids::SCENE_EDIT, "Scene Edit Detection..."),
    (ids::LAYER_INSTANCE, "Create 3D Layer Instance"),
    (
        ids::REPLACE_SOURCE,
        "Replace Selected Layers with Selected Project Item",
    ),
    (ids::PROJECT_FLOWCHART, "Show Flowchart for Project"),
    (ids::COLLECT_FILES, "Collect Files..."),
    (ids::PACKAGE_PROJECT, "Package Project..."),
    (ids::CLEAR_WITHOUT_WARNING, "Delete Without Confirmation"),
    (ids::HELP_SHORTCUTS, "Keyboard Shortcuts..."),
    (ids::FEEDBACK, "Provide Feedback..."),
    (ids::IN_APP_TUTORIALS, "BAE In-App Tutorials..."),
    (ids::ONLINE_TUTORIALS, "BAE Online Tutorials..."),
    (ids::SCRIPTING_HELP, "Scripting Help..."),
    (ids::EXPRESSION_REFERENCE, "Expression Reference..."),
    (ids::EFFECT_REFERENCE, "Effect Reference..."),
    (ids::ANIMATION_PRESETS_HELP, "Animation Presets..."),
    (ids::ONLINE_USER_FORUMS, "Online User Forums..."),
    (
        ids::LAST_COMP,
        "Switch Between Current and Last Accessed Composition",
    ),
    (
        ids::CLOSE_TIMELINES_LEFT,
        "Close Timeline Panels to the Left",
    ),
    (
        ids::CLOSE_TIMELINES_RIGHT,
        "Close Timeline Panels to the Right",
    ),
    (ids::NEXT_VIEWER_ITEM, "Switch to Next Item in Viewer"),
    (
        ids::PREVIOUS_VIEWER_ITEM,
        "Switch to Previous Item in Viewer",
    ),
    (
        ids::TOGGLE_CASTS_SHADOWS,
        "Toggle Casts Shadows for Selected 3D Layers",
    ),
    (
        ids::ENV_BACKGROUND,
        "Create Environment Light Background Layer",
    ),
    (ids::CONTROL_LIGHT, "Control Light with Camera"),
    (ids::MODEL_CAMERAS, "Create Cameras from 3D Model"),
    (ids::MODEL_LIGHTS, "Create Lights from 3D Model"),
    (ids::NEW_3D_SHAPE, "3D Shape"),
    (ids::ENABLE_LOGGING, "Enable Logging"),
    (ids::REMOVE_UNUSED, "Remove Unused Footage"),
    (ids::FIND_MISSING_FOOTAGE, "Find Missing Footage"),
    (ids::PURGE, "Purge"),
    (ids::FIND_MISSING_EFFECTS, "Find Missing Effects"),
    (ids::FIND_MISSING_FONTS, "Find Missing Fonts"),
    (ids::SYSTEM_REPORT, "System Compatibility Report..."),
    (ids::CONSOLIDATE, "Consolidate All Footage"),
    (ids::REDUCE_PROJECT, "Reduce Project"),
    (ids::REVEAL_LOG, "Reveal Logging File"),
    (ids::CENTER_ANCHOR, "Center Anchor Point in Layer Content"),
    (ids::FLIP_VERTICAL, "Flip Vertical"),
    (ids::CENTER_IN_VIEW, "Center In View"),
    (ids::FIT_TO_COMP, "Fit to Comp"),
    (ids::FIT_TO_COMP_WIDTH, "Fit to Comp Width"),
    (ids::FIT_TO_COMP_HEIGHT, "Fit to Comp Height"),
    (ids::SELECT_LABEL_GROUP, "Select Label Group"),
    (ids::GRAPH_EDITOR, "Graph Editor"),
    (ids::KEY_INTERPOLATION, "Keyframe Interpolation"),
    (ids::KEY_VELOCITY, "Keyframe Velocity"),
    (ids::SELECT_KEY_LABEL_GROUP, "Select Keyframe Label Group"),
    (ids::ADD_MARKER, "Add Marker"),
    (ids::ANIMATE_TEXT, "Animate Text"),
    (ids::WARP_STABILIZER, "Warp Stabilizer VFX"),
    (ids::TRACK_MOTION, "Track Motion"),
    (ids::TRACK_CAMERA, "Track Camera"),
    (ids::ADD_TEXT_SELECTOR, "Add Text Selector"),
    (ids::REMOVE_ALL_TEXT_ANIMATORS, "Remove All Text Animators"),
    (ids::SET_COMP_MARKER, "Set Composition Marker"),
    (ids::GO_TO_COMP_MARKER, "Go to Composition Marker"),
    (ids::ADD_MARKER_DIALOG, "Add Marker with Dialog"),
    (ids::DELETE_ALL_MARKERS, "Delete All Markers"),
    (ids::LOCK_MARKERS, "Lock Markers"),
    (ids::UPDATE_MARKERS, "Update Markers From Source"),
    (ids::CREATE_INTRO, "Create Intro"),
    (ids::CREATE_OUTRO, "Create Outro"),
    (
        ids::PROTECT_WORK_AREA,
        "Create Protected Region from Work Area",
    ),
    // Panel-scoped (`bindings`): handled by the timeline and the viewer. Registered
    // so the Keyboard Shortcuts window shows a name, not the id (#136).
    (ids::ZOOM_IN_TIME, "Zoom In Time"),
    (ids::ZOOM_OUT_TIME, "Zoom Out Time"),
    ("viewer.zoom_in", "Zoom In"),
    ("viewer.zoom_out", "Zoom Out"),
    ("viewer.fit", "Fit"),
];

/// The properties the P / S / R / T / A shortcuts act on, with their English names.
const TRANSFORM_PROPERTIES: [(&str, &str, &str); 5] = [
    ("P", "transform:position", "Position"),
    ("S", "transform:scale", "Scale"),
    ("R", "transform:rotation", "Rotation"),
    ("T", "transform:opacity", "Opacity"),
    ("A", "transform:anchor_point", "Anchor Point"),
];

/// Variants with fixed parameters: (command, parameters as JSON, English name). A
/// table rather than `json!` calls keeps the code small (parsed once at startup).
const VARIANTS: &[(&str, &str, &str)] = &[
    // Edit ▸ Purge (AE 2026's names).
    (
        ids::PURGE,
        r#"{"what":"memory_and_disk_cache"}"#,
        "Purge All Memory & Disk Cache",
    ),
    (ids::PURGE, r#"{"what":"all_memory"}"#, "Purge All Memory"),
    (
        ids::PURGE,
        r#"{"what":"disk_cache"}"#,
        "Purge All Disk Cache",
    ),
    (ids::PURGE, r#"{"what":"undo"}"#, "Purge Undo"),
    (
        ids::PURGE,
        r#"{"what":"image_cache_memory"}"#,
        "Purge Image Cache Memory",
    ),
    (
        ids::PLAY,
        r#"{"preview":"numpad0"}"#,
        "Play/Stop (Numpad 0)",
    ),
    (
        ids::PLAY,
        r#"{"preview":"shift_numpad0"}"#,
        "Play/Stop (Shift + Numpad 0)",
    ),
    (
        ids::PLAY,
        r#"{"preview":"numpad0_n_frames"}"#,
        "Preview Number of Frames (Alt + Numpad 0)",
    ),
    (
        ids::BLENDING_MODE_STEP,
        r#"{"step":1}"#,
        "Next Blending Mode",
    ),
    (
        ids::BLENDING_MODE_STEP,
        r#"{"step":-1}"#,
        "Previous Blending Mode",
    ),
    (
        ids::SAVE_PREVIEW,
        r#"{"shift":true}"#,
        "Save Current Preview (Shift + Numpad 0)",
    ),
    (
        ids::PREVIEW_AUDIO,
        r#"{"work_area":false}"#,
        "Audio Preview (Here Forward)",
    ),
    (
        ids::PREVIEW_AUDIO,
        r#"{"work_area":true}"#,
        "Audio Preview (Work Area)",
    ),
    (ids::STEP, r#"{"frames":-1}"#, "Previous Frame"),
    (ids::STEP, r#"{"frames":1}"#, "Next Frame"),
    (ids::STEP, r#"{"frames":-10}"#, "Back 10 Frames"),
    (ids::STEP, r#"{"frames":10}"#, "Forward 10 Frames"),
    (ids::EASE, r#"{"mode":"easy_ease"}"#, "Easy Ease"),
    (ids::EASE, r#"{"mode":"ease_in"}"#, "Easy Ease In"),
    (ids::EASE, r#"{"mode":"ease_out"}"#, "Easy Ease Out"),
    ("key.ease", r#"{"mode":"easy_ease"}"#, "Easy Ease"),
    ("key.ease", r#"{"mode":"ease_in"}"#, "Easy Ease In"),
    ("key.ease", r#"{"mode":"ease_out"}"#, "Easy Ease Out"),
    (ids::ORDER, r#"{"to":"forward"}"#, "Bring Layer Forward"),
    (ids::ORDER, r#"{"to":"backward"}"#, "Send Layer Backward"),
    (ids::ORDER, r#"{"to":"front"}"#, "Bring Layer to Front"),
    (ids::ORDER, r#"{"to":"back"}"#, "Send Layer to Back"),
    (
        ids::REVEAL,
        r#"{"what":"animated","add":false}"#,
        "Reveal Properties with Keyframes",
    ),
    (
        ids::REVEAL,
        r#"{"what":"audio:levels","add":false}"#,
        "Reveal Audio Levels",
    ),
    (
        ids::REVEAL,
        r#"{"what":"audio:levels","add":true}"#,
        "Add Audio Levels to Revealed Properties",
    ),
    (
        ids::REVEAL,
        r#"{"what":"animated","add":true}"#,
        "Add Properties with Keyframes to Revealed Properties",
    ),
    (
        ids::TWIRL,
        r#"{"explode":true,"preserve_solo":false}"#,
        "Show or Hide All Properties of Selected Layers",
    ),
    (
        ids::TWIRL,
        r#"{"explode":false,"preserve_solo":false}"#,
        "Twirl",
    ),
    (
        ids::TWIRL,
        r#"{"explode":false,"preserve_solo":true}"#,
        "Twirl and Preserve Visibility",
    ),
    (
        ids::TWIRL,
        r#"{"explode":true,"preserve_solo":true}"#,
        "Twirl and Expand Groups",
    ),
    (ids::PLAY, r#"{"alternate":true}"#, "Preview (Shift)"),
    (
        ids::MOVE_IN,
        r#"{"relative":true}"#,
        "Set Layer In Point (Relative to Selection)",
    ),
    (
        ids::SELECT_NEXT_LAYER,
        r#"{"add":false}"#,
        "Select Next Layer",
    ),
    (
        ids::SELECT_NEXT_LAYER,
        r#"{"add":true}"#,
        "Extend Selection to Next Layer",
    ),
    (
        ids::SELECT_PREV_LAYER,
        r#"{"add":false}"#,
        "Select Previous Layer",
    ),
    (
        ids::SELECT_PREV_LAYER,
        r#"{"add":true}"#,
        "Extend Selection to Previous Layer",
    ),
    (
        ids::NUDGE_TIME,
        r#"{"frames":-1}"#,
        "Move Layer 1 Frame Earlier",
    ),
    (
        ids::NUDGE_TIME,
        r#"{"frames":-10}"#,
        "Move Layer 10 Frames Earlier",
    ),
    (
        ids::NUDGE_TIME,
        r#"{"frames":1}"#,
        "Move Layer 1 Frame Later",
    ),
    (
        ids::NUDGE_TIME,
        r#"{"frames":10}"#,
        "Move Layer 10 Frames Later",
    ),
    (
        ids::NUDGE_KEYS,
        r#"{"frames":-1}"#,
        "Move Selected Keyframes 1 Frame Earlier",
    ),
    (
        ids::NUDGE_KEYS,
        r#"{"frames":-10}"#,
        "Move Selected Keyframes 10 Frames Earlier",
    ),
    (
        ids::NUDGE_KEYS,
        r#"{"frames":1}"#,
        "Move Selected Keyframes 1 Frame Later",
    ),
    (
        ids::NUDGE_KEYS,
        r#"{"frames":10}"#,
        "Move Selected Keyframes 10 Frames Later",
    ),
    (
        ids::NUDGE_ROTATION,
        r#"{"delta":1}"#,
        "Rotate Layer 1 Degree Clockwise",
    ),
    (
        ids::NUDGE_ROTATION,
        r#"{"delta":10}"#,
        "Rotate Layer 10 Degrees Clockwise",
    ),
    (
        ids::NUDGE_ROTATION,
        r#"{"delta":-1}"#,
        "Rotate Layer 1 Degree Counterclockwise",
    ),
    (
        ids::NUDGE_ROTATION,
        r#"{"delta":-10}"#,
        "Rotate Layer 10 Degrees Counterclockwise",
    ),
    (ids::NUDGE_SCALE, r#"{"delta":1}"#, "Scale Layer Up 1%"),
    (ids::NUDGE_SCALE, r#"{"delta":10}"#, "Scale Layer Up 10%"),
    (ids::NUDGE_SCALE, r#"{"delta":-1}"#, "Scale Layer Down 1%"),
    (ids::NUDGE_SCALE, r#"{"delta":-10}"#, "Scale Layer Down 10%"),
    (
        ids::NUDGE_OPACITY,
        r#"{"delta":1}"#,
        "Increase Layer Opacity 1%",
    ),
    (
        ids::NUDGE_OPACITY,
        r#"{"delta":10}"#,
        "Increase Layer Opacity 10%",
    ),
    (
        ids::NUDGE_OPACITY,
        r#"{"delta":-1}"#,
        "Decrease Layer Opacity 1%",
    ),
    (
        ids::NUDGE_OPACITY,
        r#"{"delta":-10}"#,
        "Decrease Layer Opacity 10%",
    ),
    (
        ids::MOVE_OUT,
        r#"{"relative":true}"#,
        "Set Layer Out Point (Relative to Selection)",
    ),
    (
        ids::TRIM_IN,
        r#"{"relative":true}"#,
        "Trim Layer In Point (Relative to Selection)",
    ),
    (
        ids::TRIM_OUT,
        r#"{"relative":true}"#,
        "Trim Layer Out Point (Relative to Selection)",
    ),
    (
        ids::REVEAL,
        r#"{"what":"mask_path","add":false}"#,
        "Reveal Mask Path",
    ),
    (
        ids::REVEAL,
        r#"{"what":"mask_path","add":true}"#,
        "Add Mask Path to Revealed Properties",
    ),
    (
        ids::REVEAL,
        r#"{"what":"mask_feather","add":false}"#,
        "Reveal Mask Feather",
    ),
    (
        ids::REVEAL,
        r#"{"what":"mask_feather","add":true}"#,
        "Add Mask Feather to Revealed Properties",
    ),
    (
        ids::TOGGLE_KEY,
        r#"{"attr":"mask_path"}"#,
        "Mask Path: Add or Remove Keyframe",
    ),
    (
        ids::TOGGLE_KEY,
        r#"{"attr":"mask_feather"}"#,
        "Mask Feather: Add or Remove Keyframe",
    ),
    (
        ids::TOGGLE_KEY,
        r#"{"attr":"audio:levels"}"#,
        "Audio Levels: Add or Remove Keyframe",
    ),
    // Down / Up and Shift+Down / Up in the Project panel, Effect Controls and
    // the Render Queue.
    (
        crate::render_queue::keys::SELECT_NEXT,
        r#"{"add":false}"#,
        "Select Next Item",
    ),
    (
        crate::render_queue::keys::SELECT_NEXT,
        r#"{"add":true}"#,
        "Extend Selection to Next Item",
    ),
    (
        crate::render_queue::keys::SELECT_PREVIOUS,
        r#"{"add":false}"#,
        "Select Previous Item",
    ),
    (
        crate::render_queue::keys::SELECT_PREVIOUS,
        r#"{"add":true}"#,
        "Extend Selection to Previous Item",
    ),
    // AE's names of the "only" variants ($$$/AE/KB/S/TimelineLayerProperties/
    // Comp…NewKF; Mac Option+P, A, S, R, T, L, M, F).
    (
        ids::TOGGLE_KEY,
        r#"{"attr":"transform:position","only":true}"#,
        "Add and Reveal a New Position Keyframe",
    ),
    (
        ids::TOGGLE_KEY,
        r#"{"attr":"transform:anchor_point","only":true}"#,
        "Add and Reveal a New Anchor Point Keyframe",
    ),
    (
        ids::TOGGLE_KEY,
        r#"{"attr":"transform:scale","only":true}"#,
        "Add and Reveal a New Scale Keyframe",
    ),
    (
        ids::TOGGLE_KEY,
        r#"{"attr":"transform:rotation","only":true}"#,
        "Add and Reveal a New Rotation Keyframe",
    ),
    (
        ids::TOGGLE_KEY,
        r#"{"attr":"transform:opacity","only":true}"#,
        "Add and Reveal a New Opacity Keyframe",
    ),
    (
        ids::TOGGLE_KEY,
        r#"{"attr":"audio:levels","only":true}"#,
        "Add and Reveal a New Audio Levels Keyframe",
    ),
    (
        ids::TOGGLE_KEY,
        r#"{"attr":"mask_path","only":true}"#,
        "Add and Reveal a New Mask Shape Keyframe",
    ),
    (
        ids::TOGGLE_KEY,
        r#"{"attr":"mask_feather","only":true}"#,
        "Add and Reveal a New Mask Feather Keyframe",
    ),
];

/// Layer kinds by name, for both the UI action and the model command it runs.
const LAYER_VARIANTS: &[(&str, &str)] = &[
    (r#"{"kind":"solid"}"#, "New Solid"),
    (r#"{"kind":"adjustment"}"#, "New Adjustment Layer"),
    (r#"{"kind":"null"}"#, "New Null Object"),
    (r#"{"kind":"text"}"#, "New Text Layer"),
    (r#"{"kind":"camera"}"#, "New Camera"),
    (r#"{"kind":"light"}"#, "New Light"),
    (r#"{"kind":"shape"}"#, "New Shape Layer"),
    (r#"{"kind":"shape","shape":"rect"}"#, "New Rectangle"),
    (r#"{"kind":"shape","shape":"ellipse"}"#, "New Ellipse"),
];

/// Names of the variants of motion actions and of the model commands they run, so
/// the Keyboard Shortcuts window, Edit > Undo and History say which one (#140):
/// "Back 10 Frames", not four "Next Frame" rows; "Undo New Solid", not "Undo New
/// Layer". `(registry id, variant)`.
pub fn variants() -> Vec<(String, CommandVariant)> {
    let mut v = Vec::new();
    let mut add = |command: &str, params: serde_json::Value, title: String| {
        let id = format!("{command}/{params}");
        v.push((id, CommandVariant::new(command, params, title)));
    };
    let parse = |json: &str| serde_json::from_str(json).expect("variant parameters are JSON");
    for (command, params, title) in VARIANTS {
        add(command, parse(params), (*title).to_owned());
    }
    // Numpad 1–9: select (Shift: toggle) layer number N.
    for n in 1..10 {
        add(
            ids::SELECT_LAYER_N,
            json!({ "index": n }),
            format!("Select Layer by Number: {n}"),
        );
        add(
            ids::SELECT_LAYER_N,
            json!({ "index": n, "toggle": true }),
            format!("Toggle Layer Selection by Number: {n}"),
        );
    }
    // Numbered comp markers (Shift+0–9, 0–9): one row per number.
    for n in 0..10 {
        let params = json!({ "number": n });
        add(
            ids::SET_COMP_MARKER,
            params.clone(),
            format!("Set Composition Marker {n}"),
        );
        add(
            ids::GO_TO_COMP_MARKER,
            params,
            format!("Go to Composition Marker {n}"),
        );
    }
    for (params, title) in LAYER_VARIANTS {
        add(ids::NEW_LAYER, parse(params), (*title).to_owned());
        add("layer.create", parse(params), (*title).to_owned());
    }
    for (attr, name) in SWITCHES {
        add(
            ids::LAYER_SWITCH,
            json!({ "switch": attr }),
            (*name).to_owned(),
        );
        add(
            "layer.set_attr",
            json!({ "attr": attr }),
            (*name).to_owned(),
        );
    }
    // Layer ▸ Transform's value dialogs: one row each.
    for (attr, name) in [
        ("anchor_point", "Anchor Point..."),
        ("position", "Position..."),
        ("scale", "Scale..."),
        ("orientation", "Orientation..."),
        ("rotation", "Rotation..."),
        ("opacity", "Opacity..."),
    ] {
        add(
            ids::TRANSFORM_DIALOG,
            json!({ "attr": attr }),
            name.to_owned(),
        );
    }
    for (quality, name) in [
        ("best", "Best Quality"),
        ("draft", "Draft Quality"),
        ("wireframe", "Wireframe Quality"),
    ] {
        add(ids::QUALITY, json!({ "quality": quality }), name.to_owned());
    }
    // AE's names of the recursing quality shortcuts.
    for (quality, name) in [
        (
            "best",
            "Set Layer Quality to Best for Focused Comp and Precomps Nested Within it",
        ),
        (
            "draft",
            "Set Layer Quality to Draft for Focused Comp and Precomps Nested Within it",
        ),
        (
            "wireframe",
            "Set Layer Quality to Wireframe for All Layers in a Comp",
        ),
    ] {
        add(
            ids::QUALITY,
            json!({ "quality": quality, "nested": true }),
            name.to_owned(),
        );
    }
    // AE 26's Keyboard Shortcuts names (KB/S/General/SetSamplingQuality…).
    for (sampling, name) in [
        ("bilinear", "Set Layer Sampling Quality to Bilinear"),
        ("bicubic", "Set Layer Sampling Quality to Bicubic"),
    ] {
        add(
            ids::SAMPLING,
            json!({ "sampling": sampling }),
            name.to_owned(),
        );
    }
    add(
        "layer.set_attr",
        json!({ "attr": "quality" }),
        "Quality".to_owned(),
    );
    add(
        "layer.set_attr",
        json!({ "attr": "label" }),
        "Label".to_owned(),
    );
    for (_, attr, name) in TRANSFORM_PROPERTIES {
        for add_to_shown in [false, true] {
            let title = if add_to_shown {
                format!("Add {name} to Shown Properties")
            } else {
                format!("Show {name}")
            };
            add(
                ids::REVEAL,
                json!({ "what": attr, "add": add_to_shown }),
                title,
            );
        }
        add(
            ids::TOGGLE_KEY,
            json!({ "attr": attr }),
            format!("{name}: Add or Remove Keyframe"),
        );
    }
    // E, Shift+E.
    add(
        ids::REVEAL,
        json!({ "what": "effects", "add": false }),
        "Show Effects".to_owned(),
    );
    add(
        ids::REVEAL,
        json!({ "what": "effects", "add": true }),
        "Add Effects to Shown Properties".to_owned(),
    );
    v
}

/// AE's default shortcuts of the commands that run (catalog status done or
/// partial), added to the shell's `ae` keymap: every chord of AE's shortcut file
/// for this platform, scoped like AE's context, except the chords the shell's own
/// `ae` keymap already binds. Commands other modules handle are bound when the
/// app starts ([`late_bindings`]).
pub fn bindings() -> KeymapBindings {
    let mut v = without_base(crate::catalog::ae_bindings(crate::catalog::keys(), &|k| {
        k.status.works()
    }));
    // Return opens the layer source in the Composition panel only. AE's
    // context for it is application-wide in BAE's mapping, but the Timeline
    // and the Project panel rename with Return (their own Enter, which yields
    // to an open dialog) and dialogs confirm with it.
    v.push(Binding::new("Enter", ids::OPEN_SOURCE).when("composition"));
    // AE's numpad Enter opens it from the Timeline as well, where only Return
    // renames.
    for panel in ["composition", "timeline"] {
        v.push(Binding::new("PadEnter", ids::OPEN_SOURCE).when(panel));
    }
    KeymapBindings::new(bae_ui::presets::AE_KEYMAP, v).for_workspace(crate::menus::WORKSPACE)
}

/// AE's default shortcuts of the commands another module handles (`handled`,
/// `bae_ui::menu::handled_actions`) that are not done in the catalog yet, minus
/// the chords and commands already bound (`taken`: the other keymap
/// extensions). An agent that implements an AE command gets AE's shortcut for
/// it without touching the catalog.
pub fn late_bindings(
    handled: &std::collections::HashSet<String>,
    taken: &[Binding],
) -> Vec<Binding> {
    let live = |k: &crate::catalog::Key| {
        !k.status.works() && crate::catalog::live_by_handler(k.action, k.params, handled)
    };
    without_base(crate::catalog::ae_bindings(crate::catalog::keys(), &live))
        .into_iter()
        .filter(|b| {
            !taken.iter().any(|t| {
                (t.chord == b.chord && t.when == b.when)
                    || (t.action == b.action && t.params == b.params)
            })
        })
        .collect()
}

/// Drops the bindings whose chord the shell's `ae` keymap binds already (its
/// File, Edit, Window shortcuts).
fn without_base(v: Vec<Binding>) -> Vec<Binding> {
    let base = bae_ui::presets::ae_keymap();
    v.into_iter()
        .filter(|b| {
            !base
                .bindings
                .iter()
                .any(|x| x.chord == b.chord && x.when == b.when)
        })
        .collect()
}

/// The comp Composition Settings edits: the one selected in the Project panel
/// when that panel has focus (AE), otherwise the active comp.
/// The Project items New Comp from Selection takes from `items`: comps,
/// footage and solids (not folders).
pub(crate) fn comp_items(stage: &bae_model::Stage, items: &[PrimPath]) -> Vec<PrimPath> {
    items
        .iter()
        .filter(|i| {
            query::comp_info(stage, i).is_some()
                || stage
                    .prim(i)
                    .is_some_and(|v| v.is_a(&bae_model::PrimType::ASSET))
        })
        .cloned()
        .collect()
}

/// New Comp from Selection with `items` (the Project selection, or items
/// dropped on the Project panel's New Composition button).
pub(crate) fn new_comp_from_items(
    cx: &mut PanelContext<'_>,
    session: &SharedSession,
    items: &[PrimPath],
) {
    let items = comp_items(cx.stage, items);
    let prefs = crate::prefs::current(cx.resources);
    let still = crate::import::ImportDefaults::of(&prefs).still_duration;
    crate::dialogs::comp_from_selection(cx, session, items, still);
}

pub(crate) fn settings_target(cx: &PanelContext<'_>, session: &SharedSession) -> Option<PrimPath> {
    let s = session.lock();
    if cx.panel.kind() == "project"
        && let [item] = s.selected_items.as_slice()
        && query::comp_info(cx.stage, item).is_some()
    {
        return Some(item.clone());
    }
    s.active_comp
        .clone()
        .filter(|c| query::comp_info(cx.stage, c).is_some())
}

/// The variation axes of the fonts text `layer`'s Source Text uses
/// (Animate Text > Variable Font Axes), each tag once.
pub(crate) fn text_font_axes(
    stage: &bae_model::Stage,
    layer: &PrimPath,
) -> Vec<bae_text::FontAxis> {
    let Some(doc) = bae_motion::text_paste::document_at(stage, layer, Time::ZERO) else {
        return Vec::new();
    };
    let mut fonts: Vec<&str> = vec![doc.style.font.as_str()];
    for run in &doc.runs {
        if !fonts.contains(&run.style.font.as_str()) {
            fonts.push(&run.style.font);
        }
    }
    let mut axes: Vec<bae_text::FontAxis> = Vec::new();
    for font in fonts {
        for axis in crate::ae_panels::character::font_axes(font) {
            if !axes.iter().any(|a| a.tag == axis.tag) {
                axes.push(axis);
            }
        }
    }
    axes
}

/// What Layer Settings edits: the solid item selected in the Project panel
/// when that panel has focus, otherwise the one selected layer when it has
/// settings (solid and adjustment layers, cameras, lights).
pub(crate) fn layer_settings_target(
    stage: &bae_model::Stage,
    session: &SharedSession,
    project_focused: bool,
) -> Option<PrimPath> {
    let s = session.lock();
    if project_focused
        && let [item] = s.selected_items.as_slice()
        && bae_motion::solid::solid_info(stage, item).is_some()
    {
        return Some(item.clone());
    }
    match s.selected_layers.as_slice() {
        [layer]
            if bae_motion::solid::layer_solid(stage, layer).is_some()
                || matches!(
                    query::layer_kind(stage, layer).as_deref(),
                    Some("camera" | "light")
                ) =>
        {
            Some(layer.clone())
        }
        _ => None,
    }
}

/// Selected layers, or the layers of the selected keyframes.
/// The layers an action applies to: the selected ones (or those of the
/// selected keys), never locked ones (AE: menu commands do not act on them).
/// What Animation ▸ Set Keyframe does at comp time `now`: `(true, props)`
/// removes the keyframes there (every selected property has one), `(false,
/// props)` adds them to these. Only animatable properties of unlocked layers.
pub(crate) fn set_keyframe_targets(
    stage: &bae_model::Stage,
    props: &[(PrimPath, String)],
    now: Time,
) -> (bool, Vec<(PrimPath, String)>) {
    let props: Vec<(PrimPath, String)> = props
        .iter()
        .filter(|(p, a)| {
            query::locked_layer_of(stage, p).is_none()
                && stage
                    .prim(p)
                    .is_some_and(|v| bae_model::schema::is_animatable(v.prim_type(), a))
        })
        .cloned()
        .collect();
    let has_key = |(p, a): &(PrimPath, String)| {
        query::attr_spec(stage, p, a)
            .is_some_and(|s| s.keyframes.contains_key(&query::to_key_time(stage, p, now)))
    };
    if !props.is_empty() && props.iter().all(has_key) {
        return (true, props);
    }
    (false, props.into_iter().filter(|p| !has_key(p)).collect())
}

fn target_layers(stage: &bae_model::Stage, s: &crate::session::Session) -> Vec<PrimPath> {
    let mut out: Vec<PrimPath> = if !s.selected_layers.is_empty() {
        s.selected_layers.clone()
    } else {
        let mut out: Vec<PrimPath> = Vec::new();
        for k in &s.selected_keys {
            if let Some(l) = query::owning_layer(stage, &k.path)
                && !out.contains(&l)
            {
                out.push(l);
            }
        }
        out
    };
    out.retain(|l| !query::is_locked(stage, l));
    out
}

/// Numbered comp marker `n` of `comp` (the comp marker whose comment is the number,
/// as AE names the markers Shift+0–9 set) and its time.
pub(crate) fn numbered_comp_marker(
    stage: &bae_model::Stage,
    comp: &PrimPath,
    n: i64,
) -> Option<(PrimPath, Time)> {
    let label = n.to_string();
    bae_motion::markers::markers_of(stage, comp)
        .into_iter()
        .find(|(m, _)| {
            stage
                .prim(m)
                .and_then(|v| query::static_value(&v, "comment"))
                .and_then(|v| v.as_str().map(|c| c.trim() == label))
                .unwrap_or(false)
        })
}

/// Comp times of every keyframe of `layer` and the prims below it.
pub(crate) fn layer_key_times(stage: &bae_model::Stage, layer: &PrimPath) -> Vec<Time> {
    let mut out = Vec::new();
    let mut stack = vec![layer.clone()];
    while let Some(p) = stack.pop() {
        if let Some(v) = stage.prim(&p) {
            for name in v.attr_names() {
                if let Some(spec) = v.attr(name) {
                    for t in spec.keyframes.keys() {
                        out.push(query::to_comp_time(stage, &p, *t));
                    }
                }
            }
        }
        stack.extend(stage.children(&p));
    }
    out
}

fn jump_to_key(
    stage: &bae_model::Stage,
    s: &mut crate::session::Session,
    info: &CompInfo,
    next: bool,
) {
    jump_to_key_with(stage, s, info, next, &[]);
}

/// J / K with more stops (comp times): the Layer panel adds the Object Matte
/// span's start, end and base frames (AE).
pub(crate) fn jump_to_key_with(
    stage: &bae_model::Stage,
    s: &mut crate::session::Session,
    info: &CompInfo,
    next: bool,
    extra: &[Time],
) {
    let layers = {
        let t = target_layers(stage, s);
        if t.is_empty() {
            query::comp_layers(stage, &info.path)
        } else {
            t
        }
    };
    let now = s.time(&info.path);
    let mut times: Vec<Time> = Vec::new();
    for l in &layers {
        times.extend(layer_key_times(stage, l));
        let timing = query::layer_timing(stage, l);
        times.push(timing.in_point);
        times.push(timing.out_point - info.frame_duration());
    }
    times.extend_from_slice(extra);
    let snapped: Vec<Time> = times.into_iter().map(|t| info.frame_rate.snap(t)).collect();
    let pick = if next {
        snapped.into_iter().filter(|t| *t > now).min()
    } else {
        snapped.into_iter().filter(|t| *t < now).max()
    };
    if let Some(t) = pick {
        s.set_time(info, t);
    }
}

/// The middle of what Center Anchor Point in Layer Content centers on (AE
/// 26.2.1): the layer's content, or as much of it as its masks span with their
/// handles; an inverted mask, and one that takes away first, span all of it.
fn content_middle(layer: &bae_anim::EvaluatedLayer) -> Option<bae_anim::glam::DVec2> {
    use bae_anim::glam::DVec2;
    let (lo, hi) = crate::render::layer_bounds(layer)?;
    let mut masks = layer.masks.iter().filter(|m| m.mode != "none").peekable();
    let whole = masks.peek().is_none_or(|m| m.mode == "subtract");
    let (mut from, mut to) = (DVec2::INFINITY, DVec2::NEG_INFINITY);
    for m in masks {
        if whole || m.inverted {
            return Some((lo + hi) / 2.0);
        }
        for (i, v) in m.shape.vertices.iter().enumerate() {
            let v = DVec2::from(*v);
            let handle = |of: &[[f64; 2]]| of.get(i).map_or(v, |t| v + DVec2::from(*t));
            for p in [
                v,
                handle(&m.shape.in_tangents),
                handle(&m.shape.out_tangents),
            ] {
                (from, to) = (from.min(p), to.max(p));
            }
        }
    }
    if whole || from.x > to.x {
        return Some((lo + hi) / 2.0);
    }
    Some((from.max(lo) + to.min(hi)) / 2.0)
}

/// Layer ▸ Transform commands on `layers` at comp time `now`, as `attr.set_many`
/// edits (a keyframe where the property is animated, like AE). Center In View
/// and the Fit commands put a layer with a parent where they say, too (AE
/// takes the parent's space for the comp's there).
fn transform_edits(
    stage: &bae_model::Stage,
    info: &CompInfo,
    now: Time,
    layers: &[PrimPath],
    id: &str,
) -> Vec<serde_json::Value> {
    use bae_anim::glam::DVec3;
    use bae_model::Value;
    let Ok(comp) = bae_anim::Evaluator::new().evaluate_comp(stage, &info.path, now) else {
        return Vec::new();
    };
    let size = bae_anim::glam::DVec2::new(info.width.into(), info.height.into());
    let center = (size / 2.0).extend(0.0);
    // A 3D layer in the middle of the view: as far away as the camera's zoom.
    let camera = crate::viewer::view3d::active_camera(&comp, size);
    let in_view = camera.position() + camera.direction() * camera.zoom;
    let mut out = Vec::new();
    for l in comp.layers.iter().filter(|l| layers.contains(&l.path)) {
        let three_d = l.switches.three_d;
        let parent = comp.parent_space(l);
        let mut t = l.transform;
        match id {
            ids::FLIP_HORIZONTAL => t.scale.x = -t.scale.x,
            ids::FLIP_VERTICAL => t.scale.y = -t.scale.y,
            ids::CENTER_IN_VIEW => {
                let to = if three_d { in_view } else { center };
                t.position = parent.inverse().transform_point3(to);
            }
            ids::CENTER_ANCHOR => {
                // The new anchor goes where the content's middle is now.
                let z = t.anchor_point.z;
                let c = content_middle(l).map_or(t.anchor_point, |c| c.extend(z));
                t.position = t.matrix(three_d).transform_point3(c);
                t.anchor_point = c;
            }
            ids::RESET_TRANSFORM => {
                // What a new layer has: Position in numbers, whatever the
                // parent.
                use bae_model::LayerKind::{Null, Shape, Text};
                t.anchor_point = match l.kind {
                    Null | Shape | Text => DVec3::ZERO,
                    _ => crate::render::layer_bounds(l)
                        .map_or(t.anchor_point, |(a, b)| ((a + b) / 2.0).extend(0.0)),
                };
                t.scale = DVec3::splat(100.0);
                t.rotation = DVec3::ZERO;
                t.orientation = DVec3::ZERO;
                t.opacity = if l.kind == Null { 0.0 } else { 100.0 };
                t.position = center;
            }
            _ => {
                let Some((a, b)) = crate::render::layer_bounds(l) else {
                    continue;
                };
                let size = b - a;
                if size.x <= 0.0 || size.y <= 0.0 {
                    continue;
                }
                let w = f64::from(info.width) / size.x * 100.0;
                let h = f64::from(info.height) / size.y * 100.0;
                let (sx, sy) = match id {
                    ids::FIT_TO_COMP => (w, h),
                    ids::FIT_TO_COMP_WIDTH => (w, w),
                    _ => (h, h),
                };
                // Straight and the right way round (AE).
                (t.scale.x, t.scale.y) = (sx, sy);
                t.rotation = DVec3::ZERO;
                t.orientation = DVec3::ZERO;
                let c = ((a + b) / 2.0).extend(0.0);
                let d = center - (parent * t.matrix(three_d)).transform_point3(c);
                t.position += parent.inverse().transform_vector3(d);
            }
        }
        let time = query::to_key_time(stage, &l.path, now);
        let mut push = |attr: &str, v: Value| {
            out.push(json!({"path": l.path, "attr": attr, "time": time, "value": v}));
        };
        if t.scale != l.transform.scale {
            let v = t.scale;
            push("transform:scale", Value::Vec3([v.x, v.y, v.z]));
        }
        if t.anchor_point != l.transform.anchor_point {
            let a = t.anchor_point;
            let value = match query::sample_attr(stage, &l.path, "transform:anchor_point", time) {
                Some(Value::Vec2(_)) => Value::Vec2([a.x, a.y]),
                _ => Value::Vec3([a.x, a.y, a.z]),
            };
            push("transform:anchor_point", value);
        }
        if t.orientation != l.transform.orientation && three_d {
            let o = t.orientation;
            push("transform:orientation", Value::Vec3([o.x, o.y, o.z]));
        }
        let r = (t.rotation, l.transform.rotation);
        if r.0.z != r.1.z {
            push("transform:rotation", Value::Float(r.0.z));
        }
        if three_d && r.0.x != r.1.x {
            push("transform:rotation_x", Value::Float(r.0.x));
        }
        if three_d && r.0.y != r.1.y {
            push("transform:rotation_y", Value::Float(r.0.y));
        }
        if t.opacity != l.transform.opacity {
            push("transform:opacity", Value::Float(t.opacity));
        }
        if t.position != l.transform.position {
            let p = t.position;
            let separate = stage
                .prim(&l.path)
                .and_then(|v| query::static_value(&v, "transform:separate_dimensions"))
                .and_then(|v| v.as_bool())
                == Some(true);
            if separate {
                push("transform:position_x", Value::Float(p.x));
                push("transform:position_y", Value::Float(p.y));
                if three_d {
                    push("transform:position_z", Value::Float(p.z));
                }
            } else {
                push("transform:position", Value::Vec3([p.x, p.y, p.z]));
            }
        }
    }
    out
}

/// Help ▸ System Compatibility Report…: AE's report (no known conflicts) and
/// the system components BAE runs on.
fn system_report(cx: &PanelContext<'_>) {
    use bae_ui::tr;
    let mut lines = vec![format!("BAE : {}", bae_platform::version_details())];
    lines.push(format!(
        "{} : {} {}",
        tr("Operating System"),
        std::env::consts::OS,
        std::env::consts::ARCH
    ));
    if let Some(gpu) = cx.resources.get::<std::sync::Arc<bae_gpu::GpuContext>>() {
        let a = gpu.adapter_info();
        lines.push(format!(
            "{} : {} ({:?}) {} {}",
            tr("Video"),
            a.name,
            a.backend,
            a.driver,
            a.driver_info
        ));
    }
    let message = format!(
        "{}\n\n{}\n\n{}",
        tr("No conflicts to report."),
        tr("System Components:"),
        lines.join("\n")
    );
    crate::dialogs::alert(cx, tr("System Compatibility Report"), message);
}

/// File ▸ Dependencies ▸ Remove Unused Footage, Consolidate All Footage and
/// Reduce Project, then AE's alert with how many items went.
fn clean_up(cx: &mut PanelContext<'_>, session: &SharedSession, id: &str) {
    use bae_motion::cleanup;
    use bae_ui::tr;
    let stage = cx.stage;
    let (command, title, n) = match id {
        ids::REMOVE_UNUSED => (
            "item.remove_unused",
            "Remove Unused Footage",
            cleanup::unused_footage(stage).len(),
        ),
        ids::CONSOLIDATE => (
            "item.consolidate",
            "Consolidate All Footage",
            cleanup::duplicate_footage(stage).len(),
        ),
        _ => {
            let keep = session.lock().selected_items.clone();
            if keep.is_empty() {
                crate::dialogs::alert(
                    cx,
                    tr("Reduce Project"),
                    tr("Reduce Project removes all items from the project that are not used directly or indirectly by the selected items. Select one or more items before using this command.").to_owned(),
                );
                return;
            }
            let n = cleanup::unused_by(stage, &keep).len();
            if n > 0 {
                cx.invoke_with("item.reduce", json!({ "items": keep }));
            }
            let message = match n {
                0 => tr("All project items are used directly or indirectly by the selected items. No items were removed.").to_owned(),
                1 => tr("Removed one item not used by the selection. You can undo this if you like.\nWarning: items referenced only by expressions are not kept.").to_owned(),
                n => tr("Removed {n} items not used by the selection. You can undo this if you like.\nWarning: items referenced only by expressions are not kept.").replace("{n}", &n.to_string()),
            };
            crate::dialogs::alert(cx, tr("Reduce Project"), message);
            return;
        }
    };
    if n > 0 {
        cx.invoke_with(command, json!({}));
    }
    let message = if id == ids::REMOVE_UNUSED {
        tr("{n} footage or folder items removed.")
    } else {
        tr("{n} footage or folder items consolidated.")
    };
    crate::dialogs::alert(cx, tr(title), message.replace("{n}", &n.to_string()));
}

/// The footage item File ▸ Replace Footage acts on: the first footage or solid
/// selected in the Project panel, else the selected layer's source.
fn footage_to_replace(stage: &bae_model::Stage, session: &SharedSession) -> Option<PrimPath> {
    let asset = |p: &PrimPath| {
        stage
            .prim(p)
            .is_some_and(|v| v.is_a(&bae_model::PrimType::ASSET))
    };
    let s = session.lock();
    if let Some(item) = s.selected_items.iter().find(|p| asset(p)) {
        return Some(item.clone());
    }
    let layer = s.selected_layers.first()?;
    let source = stage
        .prim(layer)
        .and_then(|v| v.value("source").and_then(|v| v.as_prim_ref()).cloned())?;
    asset(&source).then_some(source)
}

/// File ▸ Add Footage to Comp: the selected Project items (not folders) as
/// layers of the active comp, the first one on top (AE).
fn add_footage_to_comp(cx: &mut PanelContext<'_>, session: &SharedSession) {
    use crate::project::{AsLayers as _, DropPlacement, ItemDrag, ItemKind, item_kind};
    let items: Vec<PrimPath> = session
        .lock()
        .selected_items
        .iter()
        .filter(|p| matches!(item_kind(cx.stage, p), Some(k) if k != ItemKind::Folder))
        .cloned()
        .collect();
    for item in items.into_iter().rev() {
        ItemDrag(vec![item]).add_as_layer(cx, session, DropPlacement::Viewer(None));
    }
}

/// Whether every one of `layers` has its Position separated (Animation ▸
/// Separate Dimensions is checked).
pub(crate) fn all_separated(stage: &bae_model::Stage, layers: &[PrimPath]) -> bool {
    !layers.is_empty()
        && layers
            .iter()
            .all(|l| bae_motion::dimensions::is_separated(stage, l))
}

/// The camera Camera Settings edits: the selected camera layer, else the
/// topmost camera of the active comp (AE's active camera).
fn camera_settings_target(stage: &bae_model::Stage, session: &SharedSession) -> Option<PrimPath> {
    let is_camera = |l: &PrimPath| query::layer_kind(stage, l).as_deref() == Some("camera");
    let s = session.lock();
    if let Some(layer) = s.selected_layers.iter().find(|l| is_camera(l)) {
        return Some(layer.clone());
    }
    let comp = s.active_comp.clone()?;
    drop(s);
    query::comp_layers(stage, &comp).into_iter().find(is_camera)
}

/// The comp-space box around `layers`' content at `now` ([left, top, right,
/// bottom]; Crop Comp to Selected Layer(s) Bounds).
fn layers_bounds(
    stage: &bae_model::Stage,
    comp: &PrimPath,
    now: Time,
    layers: &[PrimPath],
) -> Option<[f64; 4]> {
    use bae_anim::glam::DVec3;
    let evaluated = bae_anim::Evaluator::new()
        .evaluate_comp(stage, comp, now)
        .ok()?;
    let mut rect: Option<[f64; 4]> = None;
    for l in evaluated.layers.iter().filter(|l| layers.contains(&l.path)) {
        let Some((a, b)) = crate::render::layer_bounds(l) else {
            continue;
        };
        for (x, y) in [(a.x, a.y), (b.x, a.y), (a.x, b.y), (b.x, b.y)] {
            let p = l.world_matrix.transform_point3(DVec3::new(x, y, 0.0));
            let r = rect.get_or_insert([p.x, p.y, p.x, p.y]);
            *r = [r[0].min(p.x), r[1].min(p.y), r[2].max(p.x), r[3].max(p.y)];
        }
    }
    rect.filter(|r| r[2] - r[0] >= 1.0 && r[3] - r[1] >= 1.0)
}

/// The selected layers Create Orbit Null (cameras) or Control Light with
/// Camera (spot and parallel lights not controlled yet) applies to.
pub(crate) fn rig_targets(
    stage: &bae_model::Stage,
    session: &SharedSession,
    id: &str,
) -> Vec<PrimPath> {
    let selected = session.lock().selected_layers.clone();
    selected
        .into_iter()
        .filter(|l| !query::is_locked(stage, l))
        .filter(|l| {
            if id == ids::ORBIT_NULL {
                query::layer_kind(stage, l).as_deref() == Some("camera")
            } else {
                bae_motion::camera_rig::can_control_light(stage, l)
            }
        })
        .collect()
}

/// The selected unlocked layers Layer ▸ Markers ▸ Update Markers From Source
/// applies to: those with a source.
pub(crate) fn marker_source_layers(stage: &bae_model::Stage, layers: &[PrimPath]) -> Vec<PrimPath> {
    layers
        .iter()
        .filter(|l| {
            !query::is_locked(stage, l) && bae_motion::markers::marker_source(stage, l).is_some()
        })
        .cloned()
        .collect()
}

/// The camera Layer ▸ Camera ▸ Create Stereo 3D Rig builds on: the one
/// selected unlocked camera (AE needs exactly one).
pub(crate) fn stereo_rig_camera(
    stage: &bae_model::Stage,
    session: &SharedSession,
) -> Option<PrimPath> {
    let selected = session.lock().selected_layers.clone();
    match selected.as_slice() {
        [l] if query::layer_kind(stage, l).as_deref() == Some("camera")
            && !query::is_locked(stage, l) =>
        {
            Some(l.clone())
        }
        _ => None,
    }
}

/// Layer ▸ Light ▸ Create Environment Light Background Layer on the one
/// selected environment light with a Source; otherwise AE's script alerts.
/// The new layer becomes the selection.
/// Toggle Casts Shadows for Selected 3D Layers (Alt+Shift+C): Off when
/// every selected 3D layer casts shadows (On or Only), else On.
fn toggle_casts_shadows(cx: &mut PanelContext<'_>, session: &SharedSession) {
    const ATTR: &str = "material:casts_shadows";
    let stage = cx.stage;
    let layers: Vec<PrimPath> = session
        .lock()
        .selected_layers
        .iter()
        .filter(|l| {
            switch_on(stage, l, "three_d")
                && !query::is_locked(stage, l)
                && query::layer_kind(stage, l)
                    .is_some_and(|k| !matches!(k.as_str(), "camera" | "light" | "null" | "audio"))
        })
        .cloned()
        .collect();
    if layers.is_empty() {
        why::say(cx, ids::TOGGLE_CASTS_SHADOWS, why::NOT_3D);
        return;
    }
    let casts = |l: &PrimPath| {
        stage
            .prim(l)
            .and_then(|v| query::static_value(&v, ATTR))
            .and_then(|v| v.as_f64())
            .unwrap_or(0.0)
            != 0.0
    };
    let value = i64::from(!layers.iter().all(casts));
    let now = common::active_comp(stage, session).map(|info| session.lock().time(&info.path));
    let edits: Vec<_> = layers
        .iter()
        .map(|l| {
            let time = now.map_or(Time::ZERO, |t| query::to_key_time(stage, l, t));
            json!({"path": l, "attr": ATTR, "time": time, "value": bae_model::Value::Int(value)})
        })
        .collect();
    cx.invoke_with("attr.set_many", json!({ "edits": edits }));
}

/// Help ▸ Report a Problem… and Provide Feedback…, and the button in Preferences ▸ About: a
/// new issue on the web that begins with BAE's version, the system and the graphics card, and
/// asks for the rest. Nothing else of the computer or the project is in it.
pub fn problem_report(resources: &bae_app::Resources) -> String {
    let gpu = resources.get::<std::sync::Arc<bae_gpu::GpuContext>>();
    let gpu = gpu.map_or("—", |gpu| gpu.adapter_info().name.as_str());
    let text = bae_ui::tr(PROBLEM_REPORT)
        .replace("{version}", &bae_platform::version_details())
        .replace("{system}", &bae_platform::system::name())
        .replace("{gpu}", gpu);
    bae_platform::links::new_issue(&text)
}

const PROBLEM_REPORT: &str = "**BAE**: {version}
**System**: {system}
**Graphics card**: {gpu}

**What to do for it to happen**


**What should happen**


**Drop the log and screenshots here**
(Preferences ▸ About ▸ Open Log Folder: the newest file. A log has paths of folders in it; have a look first if you mind.)

";

/// Help ▸ … items that open a `docs/` page in the system browser.
pub(crate) const HELP_DOC_PAGES: &[(&str, &str)] = &[
    (ids::IN_APP_TUTORIALS, "user/in-app-tutorials.md"),
    (ids::ONLINE_TUTORIALS, "user/online-tutorials.md"),
    (ids::SCRIPTING_HELP, "plugins/scripting.md"),
    (ids::EXPRESSION_REFERENCE, "user/expression-reference.md"),
    (ids::EFFECT_REFERENCE, "user/effect-reference.md"),
    (ids::ANIMATION_PRESETS_HELP, "user/animation-presets.md"),
    (ids::ONLINE_USER_FORUMS, "user/forums.md"),
];

fn open_docs_page(path: &str) {
    let url = bae_platform::links::docs(path);
    bae_platform::open(std::path::Path::new(&url));
}

/// Replace Selected Layers with Selected Project Item (and AE's Alt-drag of
/// project items onto a layer): the first comp, footage or solid of `items`
/// becomes the source of the `layers` that have one.
pub(crate) fn replace_layer_sources(
    cx: &mut PanelContext<'_>,
    layers: &[PrimPath],
    items: &[PrimPath],
) {
    use bae_motion::replace_source::{kind_for_item, replaceable};
    let layers = replaceable(cx.stage, layers);
    let source = items.iter().find(|i| kind_for_item(cx.stage, i).is_some());
    if let Some(source) = source.filter(|_| !layers.is_empty()) {
        cx.invoke_with(
            "layer.replace_source",
            json!({ "layers": layers, "source": source }),
        );
    } else {
        why::say(cx, ids::REPLACE_SOURCE, why::NOT_REPLACED);
    }
}

/// Layer ▸ Create ▸ Create 3D Layer Instance: AE's script alerts, else an
/// instance solid on top for each selected 3D layer.
fn layer_instance(cx: &mut PanelContext<'_>, session: &SharedSession) {
    use bae_ui::tr;
    let (comp, selected) = {
        let s = session.lock();
        (s.active_comp.clone(), s.selected_layers.clone())
    };
    let title = tr("Create 3D Layer Instance");
    let Some(comp) = comp else {
        let message = tr("Error: No composition selected.").to_owned();
        crate::dialogs::alert(cx, title, message);
        return;
    };
    if let Err(e) = bae_motion::layer_instance::check(cx.stage, &selected) {
        crate::dialogs::alert(cx, title, tr(e.message()).to_owned());
        return;
    }
    cx.invoke_with("layer.create_3d_instance", json!({ "layers": selected }));
    session.lock().expect(Pending::NewLayers {
        before: query::comp_layers(cx.stage, &comp),
        comp,
    });
}

fn environment_background(cx: &mut PanelContext<'_>, session: &SharedSession) {
    use bae_motion::light_background::environment_source;
    use bae_ui::tr;
    let title = tr("Create Environment Light Background Layer");
    let (comp, selected) = {
        let s = session.lock();
        (s.active_comp.clone(), s.selected_layers.clone())
    };
    let Some(comp) = comp else {
        let message = tr("Error: Please select a composition.").to_owned();
        crate::dialogs::alert(cx, title, message);
        return;
    };
    let [light] = selected.as_slice() else {
        let message = tr("Error: Please select one Environment light.").to_owned();
        crate::dialogs::alert(cx, title, message);
        return;
    };
    if let Err(e) = environment_source(cx.stage, light) {
        crate::dialogs::alert(cx, title, tr(e.message()).to_owned());
        return;
    }
    cx.invoke_with(
        "light.create_environment_background",
        json!({ "light": light }),
    );
    session.lock().expect(Pending::NewLayers {
        before: query::comp_layers(cx.stage, &comp),
        comp,
    });
}

/// Layer ▸ New ▸ 3D Shape (AE 26): a parametric mesh layer above the
/// selected layers (the top without a selection), with the Labels page's
/// Other 3D label; it becomes the selection.
fn new_mesh(cx: &mut PanelContext<'_>, session: &SharedSession, shape: &str) {
    let stage = cx.stage;
    let (comp, index) = {
        let s = session.lock();
        let Some(comp) = s.active_comp.clone() else {
            return;
        };
        let layers = query::comp_layers(stage, &comp);
        let index = s
            .selected_layers
            .iter()
            .filter_map(|l| layers.iter().position(|x| x == l))
            .min()
            .unwrap_or(0);
        (comp, index)
    };
    let mut params = json!({"comp": comp, "shape": shape, "index": index});
    if let Some(info) = query::comp_info(stage, &comp) {
        crate::prefs::apply_layer_defaults(
            cx.resources,
            session,
            &info,
            LayerKind::Mesh,
            &mut params,
        );
    }
    cx.invoke_with("layer.create_mesh", params);
    session.lock().expect(Pending::NewLayers {
        before: query::comp_layers(stage, &comp),
        comp,
    });
}

/// The selected 3D model layers (glTF / GLB / OBJ) and their model, when
/// it has loaded.
pub(crate) fn model_layers(
    stage: &bae_model::Stage,
    session: &SharedSession,
) -> Vec<(PrimPath, std::sync::Arc<bae_render::model::Model>)> {
    let selected = session.lock().selected_layers.clone();
    selected
        .into_iter()
        .filter_map(|l| {
            let source = stage.prim(&l)?.value("source")?.as_prim_ref().cloned()?;
            let view = stage.prim(&source)?;
            if query::static_value(&view, "kind")
                .as_ref()
                .and_then(|k| k.as_str())
                != Some("model")
            {
                return None;
            }
            let file = crate::import::footage_file(stage, &source)?;
            let file = bae_render::model::ModelFile::of(&view, file);
            match bae_render::model::get_file(&file, false) {
                bae_render::model::State::Ready(m) => Some((l, m)),
                _ => None,
            }
        })
        .collect()
}

/// Whether Create Cameras / Lights from 3D Model applies: a selected model
/// layer whose file has cameras (lights).
pub(crate) fn model_rig_enabled(
    stage: &bae_model::Stage,
    session: &SharedSession,
    cameras: bool,
) -> bool {
    model_layers(stage, session).iter().any(|(_, m)| {
        if cameras {
            !m.cameras.is_empty()
        } else {
            !m.lights.is_empty()
        }
    })
}

/// AE puts a model camera's or light's point of interest this far in front
/// of it (comp pixels, AE 26).
const MODEL_POI_DISTANCE: f64 = 1000.0;

/// Layer ▸ Camera ▸ Create Cameras from 3D Model / Layer ▸ Light ▸ Create
/// Lights from 3D Model (AE 26, checked in AE 26.2): a camera (light) layer
/// at the top of the comp for each glTF camera (punctual light) of the
/// selected model layers, named after its node, where the model puts it now,
/// its point of interest 1000 pixels in front. Cameras: zoom from the vertical
/// field of view as AE does it (the angle across the comp's width is yfov ×
/// aspect ratio). Lights: AE's type, color, ten times the intensity, the cone
/// from the outer and inner angles, Inverse Square Clamped falloff, casting
/// shadows. One undo step.
fn model_rig(cx: &mut PanelContext<'_>, session: &SharedSession, cameras: bool) {
    use bae_anim::glam::Vec3;
    let stage = cx.stage;
    let models = model_layers(stage, session);
    let Some(comp) = models
        .first()
        .and_then(|(l, _)| query::owning_comp(stage, l))
    else {
        let id = if cameras {
            ids::MODEL_CAMERAS
        } else {
            ids::MODEL_LIGHTS
        };
        why::say(cx, id, why::NO_MODEL);
        return;
    };
    let Some(info) = query::comp_info(stage, &comp) else {
        return;
    };
    let now = session.lock().time(&comp);
    let Ok(evaluated) = bae_anim::evaluate_comp(stage, &comp, now) else {
        return;
    };
    let mut layers = Vec::new();
    for (layer, model) in &models {
        let Some(world) = evaluated.layer(layer).map(|l| l.world_matrix) else {
            continue;
        };
        // A node's place and the direction it faces (−z) in the comp.
        let place = |m: &bae_anim::glam::Mat4| {
            let at = world.transform_point3(model.layer_point(m.transform_point3(Vec3::ZERO)));
            let ahead = world
                .transform_vector3(model.layer_direction(m.transform_vector3(Vec3::NEG_Z)))
                .normalize_or(bae_anim::glam::DVec3::Z);
            (at, at + ahead * MODEL_POI_DISTANCE)
        };
        if cameras {
            for c in &model.cameras {
                let (at, poi) = place(&c.world);
                let mut params = json!({
                    "comp": comp, "kind": "camera", "name": c.name, "index": 0,
                    "position_3d": at.to_array(), "point_of_interest": poi.to_array(),
                });
                if let Some(yfov) = c.yfov {
                    let across = f64::from(yfov) * f64::from(c.aspect.unwrap_or(1.0));
                    let zoom = f64::from(info.width) / 2.0 / (across / 2.0).tan();
                    if zoom.is_finite() && zoom > 0.0 {
                        params["camera"] = json!({ "zoom": zoom });
                    }
                }
                layers.push(params);
            }
        } else {
            for light in &model.lights {
                let (at, poi) = place(&light.world);
                let kind = match light.kind.as_str() {
                    "directional" => "parallel",
                    "spot" => "spot",
                    _ => "point",
                };
                let outer = f64::from(light.outer_cone);
                let feather = if outer > 0.0 {
                    ((outer - f64::from(light.inner_cone)) / outer * 100.0).clamp(0.0, 100.0)
                } else {
                    0.0
                };
                let [r, g, b] = light.color.map(f64::from);
                layers.push(json!({
                    "comp": comp, "kind": "light", "name": light.name, "index": 0,
                    "position_3d": at.to_array(), "point_of_interest": poi.to_array(),
                    "light": {
                        "light_type": kind,
                        "color": [r, g, b, 1.0],
                        "intensity": f64::from(light.intensity) * 10.0,
                        "cone_angle": (outer * 2.0).to_degrees().clamp(0.0, 180.0),
                        "cone_feather": feather,
                        "falloff": "inverse_square_clamped",
                        "casts_shadows": true,
                    },
                }));
            }
        }
    }
    if layers.is_empty() {
        return;
    }
    cx.invoke_with("layer.create_many", json!({ "layers": layers }));
    session.lock().expect(Pending::NewLayers {
        before: query::comp_layers(stage, &comp),
        comp,
    });
}

/// Layer ▸ Camera ▸ Create Orbit Null and Layer ▸ Light ▸ Control Light with
/// Camera on the selected cameras or lights; the new nulls or cameras become
/// the selection (AE).
fn camera_rig(cx: &mut PanelContext<'_>, session: &SharedSession, id: &str) {
    let stage = cx.stage;
    let targets = rig_targets(stage, session, id);
    let Some(comp) = targets.first().and_then(|l| query::owning_comp(stage, l)) else {
        let null = id == ids::ORBIT_NULL;
        let why = if null {
            why::SELECT_CAMERA
        } else {
            why::SELECT_LIGHT
        };
        why::say(cx, id, why);
        return;
    };
    let now = session.lock().time(&comp);
    let (command, key) = if id == ids::ORBIT_NULL {
        ("camera.create_orbit_null", "cameras")
    } else {
        ("light.control_with_camera", "lights")
    };
    cx.invoke_with(command, json!({ key: targets, "time": now }));
    session.lock().expect(Pending::NewLayers {
        before: query::comp_layers(stage, &comp),
        comp,
    });
}

/// Layer ▸ Camera ▸ Link Focus Distance to Point of Interest (each selected
/// camera), Link Focus Distance to Layer and Set Focus Distance to Layer (a
/// selected camera and one other selected layer): AE's expressions, or the
/// distance now along the camera's view.
fn camera_focus(cx: &mut PanelContext<'_>, session: &SharedSession, id: &str) {
    use bae_anim::glam::DVec3;
    let stage = cx.stage;
    let (selected, comp, now) = {
        let s = session.lock();
        let Some(comp) = s.active_comp.clone() else {
            return;
        };
        (s.selected_layers.clone(), comp.clone(), s.time(&comp))
    };
    let is_camera = |l: &PrimPath| query::layer_kind(stage, l).as_deref() == Some("camera");
    let cameras: Vec<PrimPath> = selected
        .iter()
        .filter(|l| is_camera(l) && !query::is_locked(stage, l))
        .cloned()
        .collect();
    const ATTR: &str = "camera:focus_distance";
    if id == ids::FOCUS_TO_POI {
        let items: Vec<_> = cameras
            .iter()
            .map(
                |c| json!({"path": c, "attr": ATTR, "source": "length(position, pointOfInterest)"}),
            )
            .collect();
        if !items.is_empty() {
            cx.invoke_with("attr.set_expressions", json!({ "items": items }));
        } else {
            why::say(cx, id, why::SELECT_CAMERA);
        }
        return;
    }
    let others: Vec<&PrimPath> = selected.iter().filter(|l| !is_camera(l)).collect();
    let (Some(camera), [target]) = (cameras.first(), others.as_slice()) else {
        why::say(cx, id, why::CAMERA_AND_LAYER);
        return;
    };
    if id == ids::LINK_FOCUS_TO_LAYER {
        let name = query::display_name_of(stage, target)
            .replace('\\', "\\\\")
            .replace('"', "\\\"");
        let source = format!(
            "m = thisComp.layer(\"{name}\");\nv = sub(m.toWorld(m.anchorPoint), toWorld([0,0,0]));\ndot(v, toWorldVec([0,0,1]))"
        );
        cx.invoke_with(
            "attr.set_expressions",
            json!({"items": [{"path": camera, "attr": ATTR, "source": source}]}),
        );
        return;
    }
    let Ok(evaluated) = bae_anim::Evaluator::new().evaluate_comp(stage, &comp, now) else {
        return;
    };
    let find = |p: &PrimPath| evaluated.layers.iter().find(|l| l.path == *p);
    let (Some(cam), Some(layer)) = (find(camera), find(target)) else {
        return;
    };
    let point = layer
        .world_matrix
        .transform_point3(layer.transform.anchor_point);
    let eye = cam.world_matrix.transform_point3(DVec3::ZERO);
    let forward = cam
        .world_matrix
        .transform_vector3(DVec3::Z)
        .normalize_or_zero();
    let distance = (point - eye).dot(forward);
    if distance > 0.0 {
        let time = query::to_key_time(stage, camera, now);
        cx.invoke_with(
            "attr.set_many",
            json!({"edits": [{"path": camera, "attr": ATTR, "time": time, "value": bae_model::Value::Float(distance)}]}),
        );
    }
}

/// File ▸ New ▸ New Folder: an “Untitled N” folder in the folder selected in
/// the Project panel, else at the top level (AE).
pub(crate) fn new_folder(cx: &mut PanelContext<'_>, session: &SharedSession) {
    use crate::project::{ItemKind, item_kind};
    let parent = session
        .lock()
        .selected_items
        .first()
        .cloned()
        .filter(|p| item_kind(cx.stage, p) == Some(ItemKind::Folder));
    let root = PrimPath::root();
    let name = common::numbered(
        cx.stage,
        session,
        parent.as_ref().unwrap_or(&root),
        "Untitled",
    );
    let prefs = crate::prefs::current(cx.resources);
    let mut params = json!({ "name": name, "label": prefs.int("labels.label_default_folder") });
    if let Some(folder) = &parent {
        params["parent"] = json!(folder);
    }
    cx.invoke_with("folder.create", params);
    cx.open_panel("project");
}

/// Layer ▸ Open Layer: the Layer panel (not for cameras and lights). Open
/// Layer Source: a pre-comp's composition, footage in the Footage panel, a
/// solid in the Layer panel; nothing for layers without a source (AE).
fn open_layer(cx: &mut PanelContext<'_>, session: &SharedSession, layer: &PrimPath, source: bool) {
    use crate::project::{ItemKind, item_kind};
    if matches!(
        query::layer_kind(cx.stage, layer).as_deref(),
        Some("camera" | "light")
    ) {
        why::say(cx, ids::OPEN_LAYER, why::NOT_OPENED);
        return;
    }
    if source {
        let Some(src) = cx
            .stage
            .prim(layer)
            .and_then(|v| v.value("source").and_then(|s| s.as_prim_ref()).cloned())
        else {
            why::say(cx, ids::OPEN_LAYER_SOURCE, why::NO_SOURCE);
            return;
        };
        match item_kind(cx.stage, &src) {
            Some(ItemKind::Comp) => {
                session.lock().open_comp(&src);
                cx.open_panel("timeline");
                cx.open_panel("composition");
                return;
            }
            Some(ItemKind::Footage) => {
                session.lock().footage_view = Some(src);
                cx.invoke_with(bae_ui::action::ids::OPEN_PANEL, json!({"id": "footage"}));
                return;
            }
            _ => {}
        }
    }
    session.lock().layer_panel = Some(layer.clone());
    cx.open_panel("layer");
}

/// Composition ▸ Save Current Preview…: asks where (AE's "Output Movie
/// To"), queues the active comp over the preview range at the preview
/// resolution (the Preview panel's current shortcut settings, or Shift +
/// Numpad 0's with `shift`), renders it at once and shows the Render Queue.
fn save_current_preview(cx: &mut PanelContext<'_>, session: &SharedSession, shift: bool) {
    use crate::render_queue::QueueResolution;
    let Some(info) = common::active_comp(cx.stage, session) else {
        return;
    };
    let (range, resolution) = {
        let s = session.lock();
        let options = if shift {
            &s.preview.profiles[crate::session::PreviewShortcut::ShiftNumpad as usize]
        } else {
            s.preview_options()
        };
        (
            options.range.bounds(&info, s.time(&info.path)),
            options.resolution,
        )
    };
    let resolution = match resolution {
        None => QueueResolution::Current,
        Some(1) => QueueResolution::Full,
        Some(2) => QueueResolution::Half,
        Some(3) => QueueResolution::Third,
        Some(_) => QueueResolution::Quarter,
    };
    let rate = info.frame_rate;
    let start = rate.time_to_frame(range.start);
    // The range's end is exclusive.
    let end = rate.time_to_frame(range.end - Time(1)).max(start);
    let queue = crate::render_queue::shared(cx.resources);
    let preview = crate::render_queue::Purpose::Preview;
    let format = queue.lock().format_for(preview);
    let name = info.name.replace(['/', '\\', ':'], "_");
    let request = bae_ui::files::SaveRequest {
        title: bae_ui::tr("Output Movie To").to_owned(),
        filters: vec![(
            bae_ui::tr(crate::render_queue::format_label(format)).to_owned(),
            vec![format.extension().to_owned()],
        )],
        directory: Some(crate::render_queue::default_output_dir()),
        file_name: format!("{name}.{}", format.extension()),
    };
    let Some(path) = cx
        .resources
        .get::<bae_ui::files::SharedFilePicker>()
        .and_then(|picker| picker.0.save(&request))
    else {
        return;
    };
    queue
        .lock()
        .add_preview(&info, &path, (start, end), resolution);
    crate::render_queue::render(cx);
    cx.open_panel("render_queue");
}

/// [`ids::GO_TO`]: the prim's comp active (a comp itself, or the comp it is
/// in), its layer the only one selected and shown, `attr` revealed under it,
/// and the Timeline in front. A prim that is not there, or not in a comp,
/// shows nothing.
fn go_to(inv: &Invocation, cx: &mut PanelContext<'_>, session: &SharedSession) {
    let stage = cx.stage;
    let Some(path) = inv
        .params
        .get("path")
        .and_then(|v| v.as_str())
        .and_then(|p| p.parse::<PrimPath>().ok())
        .filter(|p| stage.prim(p).is_some())
    else {
        return;
    };
    let Some(comp) = query::owning_comp(stage, &path) else {
        return;
    };
    let attr = inv.params.get("attr").and_then(|v| v.as_str());
    {
        let mut s = session.lock();
        s.open_comp(&comp);
        if let Some(layer) = query::owning_layer(stage, &path) {
            s.hidden_rows.remove(&layer);
            s.selected_layers = vec![layer.clone()];
            if let Some(attr) = attr {
                s.reveal
                    .insert(layer, Reveal::Props(vec![(path.clone(), attr.to_owned())]));
            }
        }
    }
    cx.open_panel("timeline");
}

/// The properties of `layer` that have an expression.
fn with_expression(stage: &bae_model::Stage, layer: &PrimPath) -> Vec<(PrimPath, String)> {
    crate::props::all_props(stage, layer)
        .into_iter()
        .filter(|(path, attr)| {
            query::attr_spec(stage, path, attr).is_some_and(|s| s.expression.is_some())
        })
        .collect()
}

/// Handle a motion action. Returns `false` for ids it does not know.
pub(crate) fn handle(inv: &Invocation, cx: &mut PanelContext<'_>, session: &SharedSession) -> bool {
    let id = inv.id.as_str();
    if id == ids::PASTE {
        if crate::artwork::paste(cx, session) {
            return true;
        }
        if !session.lock().has_copied() {
            crate::artwork::paste_nothing(cx);
            return true;
        }
    }
    if !why::can_begin(cx, session, inv) {
        return true;
    }
    let done = act(inv, cx, session);
    if !done && matches!(id, ids::COPY | ids::PASTE) {
        // (Of locked layers, or where nothing takes it.)
        let why = why::not_taken(cx.stage, &session.lock(), id);
        why::say(cx, id, why);
        return true;
    }
    if done
        && matches!(
            id,
            ids::COPY | ids::COPY_WITH_LINKS | ids::COPY_WITH_RELATIVE_LINKS
        )
    {
        {
            let mut s = session.lock();
            s.artwork.copied_here();
            s.item_clipboard.clear();
        }
        if id == ids::COPY {
            crate::artwork::copied(cx, session);
        }
    }
    done
}

pub(crate) fn act(inv: &Invocation, cx: &mut PanelContext<'_>, session: &SharedSession) -> bool {
    let stage = cx.stage;
    let id = inv.id.as_str();
    if !id.starts_with("motion.")
        && ![ids::COPY, ids::PASTE, ids::CUT].contains(&id)
        && !crate::timeline::QUEUED.contains(&id)
    {
        return false;
    }
    if id == ids::DELETE && crate::tracker::stabilizer::delete_point(cx) {
        return true;
    }
    if id == ids::WARP_STABILIZER {
        let layers: Vec<_> = session
            .lock()
            .selected_layers
            .iter()
            .filter(|l| !query::is_locked(stage, l))
            .cloned()
            .collect();
        crate::effects::apply(cx, &layers, bae_model::effect::stabilizer::MATCH_NAME);
        return true;
    }
    if id == ids::TRACK_CAMERA {
        let layers = session.lock().selected_layers.clone();
        if !layers.is_empty() && layers.iter().all(|l| !query::is_locked(stage, l)) {
            crate::effects::apply(cx, &layers, bae_motion::camera_track::MATCH_NAME);
        } else {
            why::say(cx, id, why::LOCKED);
        }
        return true;
    }
    if id == crate::path_nulls::POSITIONAL {
        crate::path_nulls::positional(cx);
        return true;
    }
    // Keyframe Assistant / Layer ▸ Create ▸ the Create Nulls From Paths binds.
    if let Some((_, mode)) = crate::path_nulls::ACTIONS.iter().find(|(a, _)| *a == id) {
        crate::path_nulls::run(cx, mode);
        return true;
    }
    if id == ids::CACHE_WHEN_IDLE {
        if let Some(store) = cx.resources.get::<std::sync::Arc<bae_prefs::PrefsStore>>() {
            let mut prefs = (*store.current()).clone();
            let key = bae_prefs::keys::CACHE_FRAMES_WHEN_IDLE;
            prefs.set(key, !prefs.bool(key));
            if let Err(error) = store.set(prefs) {
                cx.settings_not_saved(&error);
            }
        }
        return true;
    }
    if id == ids::TOGGLE_VIEWER_TIMELINE {
        let to = if cx.panel.kind() == "composition" {
            "timeline"
        } else {
            "composition"
        };
        cx.open_panel(to);
        return true;
    }
    if id == ids::GO_TO {
        go_to(inv, cx, session);
        return true;
    }
    if id == ids::OPEN_SOURCE {
        let layer = session.lock().selected_layers.first().cloned();
        if let Some(layer) = layer {
            let precomp = query::layer_kind(stage, &layer).as_deref() == Some("pre_comp");
            open_layer(cx, session, &layer, precomp);
        }
        return true;
    }
    if id == ids::CANCEL_PREVIEW {
        // Esc does something only while a preview plays.
        let mut s = session.lock();
        if !s.is_playing() {
            return false;
        }
        s.stop();
        return true;
    }
    if id == ids::CLOSE_ALL {
        let comps = session.lock().open_comps.clone();
        let mut s = session.lock();
        for c in &comps {
            s.close_comp(c);
        }
        return true;
    }
    if id == ids::TRACK_MASK {
        crate::tracker::track_mask(cx);
        return true;
    }
    if id == ids::TRACK_THIS_PROPERTY {
        crate::tracker::track_this_property(cx);
        return true;
    }
    if id == ids::TRACK_MOTION {
        let layer = session.lock().selected_layers.first().cloned();
        if let Some(layer) = layer
            && !query::is_locked(stage, &layer)
        {
            crate::tracker::create(cx, &layer, false);
        }
        return true;
    }
    if id == ids::CUT {
        // AE: Cut = Copy + Clear (one undo step: the Clear).
        if handle(&Invocation::new(ids::COPY), cx, session) {
            handle(&Invocation::new(ids::DELETE), cx, session);
        }
        return true;
    }
    match id {
        ids::NEW_COMP => {
            // Into the folder selected in the Project panel, as New Folder
            // and the panel's button (AE).
            let folder = session.lock().selected_items.first().cloned().filter(|p| {
                crate::project::item_kind(stage, p) == Some(crate::project::ItemKind::Folder)
            });
            common::new_comp(cx, session, folder.as_ref());
            return true;
        }
        ids::NEW_FOLDER => {
            new_folder(cx, session);
            return true;
        }
        ids::ADD_FOOTAGE_TO_COMP => {
            add_footage_to_comp(cx, session);
            return true;
        }
        ids::EDIT_ORIGINAL => {
            crate::import::edit_original(cx, session);
            return true;
        }
        ids::EDIT_LABEL_COLORS => {
            cx.invoke_with(bae_ui::settings::ACTION, json!({"page": "labels"}));
            return true;
        }
        ids::SEPARATE_DIMENSIONS => {
            let layers = target_layers(stage, &session.lock());
            if !layers.is_empty() {
                let separated = !all_separated(stage, &layers);
                cx.invoke_with(
                    "transform.separate_dimensions",
                    json!({"layers": layers, "separated": separated}),
                );
            }
            return true;
        }
        ids::CAMERA_SETTINGS => {
            if let Some(camera) = camera_settings_target(stage, session) {
                crate::dialogs::layer_settings(cx, session, &camera);
            } else {
                why::say(cx, id, why::NO_CAMERA);
            }
            return true;
        }
        ids::RENDER_TEMPLATES | ids::OUTPUT_TEMPLATES => {
            crate::dialogs::render_templates(cx, id == ids::OUTPUT_TEMPLATES);
            return true;
        }
        ids::ADD_OUTPUT_MODULE => {
            crate::render_queue::shared(cx.resources)
                .lock()
                .add_output_to_selected();
            return true;
        }
        ids::PURGE => {
            let what = inv.params.get("what").and_then(|w| w.as_str());
            if matches!(
                what,
                Some("image_cache_memory" | "all_memory" | "memory_and_disk_cache" | "all_caches")
            ) {
                if let Some(media) = cx.resources.get::<std::sync::Arc<bae_media::FrameCache>>() {
                    media.clear();
                }
                session.lock().purge += 1;
            }
            if what == Some("snapshot") {
                session.lock().snapshot_purge += 1;
                return true;
            }
            // Undo steps, the disk cache and the 3D cache (All Cache... and All
            // 3D Cache... ask first): the shell's.
            return what == Some("image_cache_memory");
        }
        ids::FIND_MISSING_EFFECTS | ids::FIND_MISSING_FONTS => {
            let term = if id == ids::FIND_MISSING_EFFECTS {
                crate::project::MISSING_EFFECTS
            } else {
                crate::project::MISSING_FONTS
            };
            session.lock().project_search = Some(bae_ui::tr(term).to_owned());
            cx.open_panel("project");
            return true;
        }
        ids::FIND_MISSING_FOOTAGE => {
            session.lock().project_search =
                Some(bae_ui::tr(crate::project::MISSING_FOOTAGE).to_owned());
            cx.open_panel("project");
            return true;
        }
        ids::SYSTEM_REPORT => {
            system_report(cx);
            return true;
        }
        ids::REMOVE_UNUSED | ids::CONSOLIDATE | ids::REDUCE_PROJECT => {
            clean_up(cx, session, id);
            return true;
        }
        ids::ENABLE_LOGGING => {
            bae_platform::logging::set_verbose(!bae_platform::logging::verbose());
            return true;
        }
        ids::REVEAL_LOG => {
            if let Some(file) = bae_platform::logging::current_log_file() {
                bae_platform::logging::flush();
                bae_platform::reveal(&file);
            }
            return true;
        }
        ids::REVEAL_IN_FLOWCHART => {
            let layer = session.lock().selected_layers.first().cloned();
            if let Some(layer) = layer {
                let comp = query::owning_comp(stage, &layer);
                let mut s = session.lock();
                s.flowchart_root = comp;
                s.flowchart_reveal = Some(layer);
                drop(s);
                cx.open_panel("flowchart");
            }
            return true;
        }
        ids::REVEAL_SOURCE_IN_PROJECT | ids::REVEAL_COMP_IN_PROJECT => {
            let item = {
                let s = session.lock();
                if id == ids::REVEAL_COMP_IN_PROJECT {
                    s.active_comp.clone()
                } else {
                    s.selected_layers.first().and_then(|l| {
                        stage
                            .prim(l)
                            .and_then(|v| v.value("source").and_then(|s| s.as_prim_ref()).cloned())
                    })
                }
            };
            if let Some(item) = item {
                let mut s = session.lock();
                s.selected_items = vec![item.clone()];
                s.reveal_in_project = Some(item);
                drop(s);
                cx.open_panel("project");
            } else {
                why::say(cx, id, why::NO_SOURCE);
            }
            return true;
        }
        ids::REMEMBER_INTERPRETATION | ids::APPLY_INTERPRETATION => {
            use crate::dialogs::interpret_footage::InterpretFootage;
            let selected = session.lock().selected_items.clone();
            let Some(current) = InterpretFootage::new(stage, &selected) else {
                why::say(cx, id, why::NO_FOOTAGE);
                return true;
            };
            if id == ids::REMEMBER_INTERPRETATION {
                session.lock().remembered_interpretation = Some(current.settings());
            } else if let Some(mut params) = session.lock().remembered_interpretation.clone() {
                params["items"] = json!(current.items());
                cx.invoke_with("footage.interpret", params);
            } else {
                why::say(cx, id, why::NOT_REMEMBERED);
            }
            return true;
        }
        ids::CROP_TO_ROI => {
            let roi = session.lock().roi.clone();
            let active = session.lock().active_comp.clone();
            if let Some((comp, rect)) = roi.filter(|(c, _)| Some(c) == active.as_ref()) {
                cx.invoke_with("comp.crop", json!({"comp": comp, "rect": rect}));
                session.lock().roi_cropped = true;
            } else {
                why::say(cx, id, why::NO_ROI);
            }
            return true;
        }
        ids::CROP_TO_LAYERS => {
            let (comp, now, layers) = {
                let s = session.lock();
                let Some(comp) = s.active_comp.clone() else {
                    return true;
                };
                (comp.clone(), s.time(&comp), s.selected_layers.clone())
            };
            if let Some(rect) = layers_bounds(stage, &comp, now, &layers) {
                cx.invoke_with("comp.crop", json!({"comp": comp, "rect": rect}));
            } else {
                why::say(cx, id, why::NOTHING_SHOWN);
            }
            return true;
        }
        ids::FOCUS_TO_POI | ids::LINK_FOCUS_TO_LAYER | ids::SET_FOCUS_TO_LAYER => {
            camera_focus(cx, session, id);
            return true;
        }
        ids::ORBIT_NULL | ids::CONTROL_LIGHT => {
            camera_rig(cx, session, id);
            return true;
        }
        ids::VR_ENVIRONMENT | ids::EXTRACT_CUBEMAP => {
            let form = if id == ids::VR_ENVIRONMENT {
                "master"
            } else {
                "cube"
            };
            crate::vr_editor::request(cx, form);
            return true;
        }
        ids::ENV_BACKGROUND => {
            environment_background(cx, session);
            return true;
        }
        ids::SCENE_EDIT => {
            crate::dialogs::scene_edit::open(cx);
            return true;
        }
        ids::LAYER_INSTANCE => {
            layer_instance(cx, session);
            return true;
        }
        ids::REPLACE_SOURCE => {
            let (layers, items) = {
                let s = session.lock();
                (s.selected_layers.clone(), s.selected_items.clone())
            };
            replace_layer_sources(cx, &layers, &items);
            return true;
        }
        ids::PROJECT_FLOWCHART => {
            // The comp selected in the Project panel, else the active one.
            let mut s = session.lock();
            let comp = s
                .selected_items
                .iter()
                .find(|i| query::comp_info(stage, i).is_some())
                .cloned()
                .or_else(|| s.active_comp.clone());
            if comp.is_some() {
                s.flowchart_root = comp;
            }
            drop(s);
            cx.open_panel("flowchart");
            return true;
        }
        ids::COLLECT_FILES => {
            crate::dialogs::collect_files::open(cx);
            return true;
        }
        ids::PACKAGE_PROJECT => {
            crate::dialogs::package_project::open(cx);
            return true;
        }
        ids::CLEAR_WITHOUT_WARNING => {
            let items = session.lock().selected_items.clone();
            crate::dialogs::delete_items::delete(cx, items, false);
            return true;
        }
        ids::HELP_SHORTCUTS => {
            cx.invoke(bae_ui::action::ids::KEYBOARD_SHORTCUTS);
            return true;
        }
        ids::FEEDBACK => {
            let report = problem_report(cx.resources);
            bae_platform::open(std::path::Path::new(&report));
            return true;
        }
        ids::IN_APP_TUTORIALS
        | ids::ONLINE_TUTORIALS
        | ids::SCRIPTING_HELP
        | ids::EXPRESSION_REFERENCE
        | ids::EFFECT_REFERENCE
        | ids::ANIMATION_PRESETS_HELP
        | ids::ONLINE_USER_FORUMS => {
            if let Some((_, path)) = HELP_DOC_PAGES.iter().find(|(a, _)| *a == id) {
                open_docs_page(path);
            }
            return true;
        }
        ids::CLOSE_TIMELINES_LEFT | ids::CLOSE_TIMELINES_RIGHT => {
            crate::timeline::close_timelines(&mut session.lock(), id == ids::CLOSE_TIMELINES_LEFT);
            return true;
        }
        ids::LAST_COMP => {
            let mut s = session.lock();
            if let Some(last) = s
                .last_comp
                .clone()
                .filter(|c| query::comp_info(stage, c).is_some())
            {
                s.open_comp(&last);
            }
            return true;
        }
        ids::NEXT_VIEWER_ITEM | ids::PREVIOUS_VIEWER_ITEM => {
            let mut s = session.lock();
            let n = s.open_comps.len();
            if n > 1 {
                let at = s
                    .active_comp
                    .as_ref()
                    .and_then(|c| s.open_comps.iter().position(|p| p == c))
                    .unwrap_or(0);
                let next = if id == ids::NEXT_VIEWER_ITEM {
                    (at + 1) % n
                } else {
                    (at + n - 1) % n
                };
                let comp = s.open_comps[next].clone();
                s.open_comp(&comp);
            }
            return true;
        }
        ids::TOGGLE_CASTS_SHADOWS => {
            toggle_casts_shadows(cx, session);
            return true;
        }
        ids::SAVE_PREVIEW => {
            let shift = inv.params.get("shift").and_then(|v| v.as_bool()) == Some(true);
            save_current_preview(cx, session, shift);
            return true;
        }
        ids::STEREO_RIG => {
            if let Some(camera) = stereo_rig_camera(cx.stage, session) {
                cx.invoke_with("camera.create_stereo_rig", json!({ "camera": camera }));
            } else {
                why::say(cx, id, why::SELECT_CAMERA);
            }
            return true;
        }
        ids::MODEL_CAMERAS | ids::MODEL_LIGHTS => {
            model_rig(cx, session, id == ids::MODEL_CAMERAS);
            return true;
        }
        ids::OPEN_LAYER | ids::OPEN_LAYER_SOURCE => {
            // A script says which: a layer, or footage.
            let given = |key: &str| {
                let path = inv.params.get(key)?.as_str()?;
                PrimPath::new(path).ok()
            };
            if let Some(item) = given("item") {
                session.lock().footage_view = Some(item);
                cx.invoke_with(bae_ui::action::ids::OPEN_PANEL, json!({"id": "footage"}));
                return true;
            }
            let layer = given("layer");
            let layer = layer.or_else(|| session.lock().selected_layers.first().cloned());
            if let Some(layer) = layer {
                open_layer(cx, session, &layer, id == ids::OPEN_LAYER_SOURCE);
            }
            return true;
        }
        ids::COMP_SETTINGS => {
            if let Some(comp) = settings_target(cx, session) {
                crate::dialogs::comp_settings(cx, &comp);
            }
            return true;
        }
        ids::NEW_3D_SHAPE => {
            let shape = inv.params.get("shape").and_then(|s| s.as_str());
            new_mesh(cx, session, shape.unwrap_or("cube"));
            return true;
        }
        ids::NEW_LAYER => {
            let kind = inv
                .params
                .get("kind")
                .cloned()
                .and_then(|k| serde_json::from_value::<LayerKind>(k).ok())
                .unwrap_or(LayerKind::Solid);
            let mut extra = json!({});
            if let Some(shape) = inv.params.get("shape") {
                extra["shape"] = shape.clone();
            }
            if kind == LayerKind::Text {
                extra["text"] = json!(bae_ui::tr("Text"));
            }
            // AE: Solid, Camera and Light Settings first; OK creates the layer.
            let dialog = match kind {
                LayerKind::Solid => Some(crate::dialogs::new_solid as fn(&_, &_)),
                LayerKind::Camera => Some(crate::dialogs::new_camera as fn(&_, &_)),
                LayerKind::Light => Some(crate::dialogs::new_light as fn(&_, &_)),
                _ => None,
            };
            if let Some(open) = dialog {
                open(cx, session);
                return true;
            }
            common::new_layer(cx, session, kind, extra);
            return true;
        }
        "motion.effect.open_color_file" => {
            use bae_ui::files::{OpenRequest, SharedFilePicker};
            let cdl = inv.params["cdl"].as_bool() == Some(true);
            let extensions = if cdl {
                vec!["cc", "ccc", "cdl"]
            } else {
                vec!["cube", "spi1d", "spi3d"]
            };
            let request = OpenRequest {
                title: bae_ui::tr("Open...").into(),
                filters: vec![(
                    if cdl { "ASC CDL" } else { "LUT" }.into(),
                    extensions.into_iter().map(str::to_owned).collect(),
                )],
                ..Default::default()
            };
            if let Some(path) = SharedFilePicker::open(cx.resources, &request).first() {
                match bae_effects::embed_color_file(path,cdl){
                    Ok(bytes)=>cx.invoke_with("attr.set_at",json!({"path":inv.params["path"],"attr":bae_model::effect::param_attr(if cdl{6}else{5}),"time":inv.params["time"],"value":bae_model::Value::Bytes(bytes.into())})),
                    Err(error)=>crate::dialogs::alert(cx,"OCIO",error.to_string()),
                }
            }
            return true;
        }
        // Curves' Open… and Save…: AE's .acv curves and .amp maps.
        "motion.effect.curves_open" => {
            use bae_ui::files::{OpenRequest, SharedFilePicker};
            let curve = (bae_ui::tr("Curve Files").to_owned(), vec!["acv".to_owned()]);
            let map = (bae_ui::tr("Map Files").to_owned(), vec!["amp".to_owned()]);
            let request = OpenRequest {
                title: bae_ui::tr("Load Curve/Map Settings").into(),
                filters: vec![curve, map],
                ..Default::default()
            };
            if let Some(path) = SharedFilePicker::open(cx.resources, &request).first() {
                let bytes = std::fs::read(path).unwrap_or_default();
                let amp = path
                    .extension()
                    .is_some_and(|e| e.eq_ignore_ascii_case("amp"));
                let settings = if amp {
                    bae_effects::CurveSettings::from_amp(&bytes)
                } else {
                    bae_effects::CurveSettings::from_acv(&bytes)
                };
                // PS Arbitrary Map has maps only.
                let maps = inv.params["maps"].as_bool() == Some(true);
                let settings = settings.map(|s| if maps { s.to_pencil() } else { s });
                match settings {
                    Some(s) => cx.invoke_with(
                        "attr.set_at",
                        json!({"path": inv.params["path"], "attr": inv.params["attr"], "time": inv.params["time"], "value": s.to_value()}),
                    ),
                    None => crate::dialogs::alert(
                        cx,
                        bae_ui::tr("Curves"),
                        bae_ui::tr("File version not recognized").to_owned(),
                    ),
                }
            }
            return true;
        }
        "motion.effect.curves_save" => {
            use bae_ui::files::{SaveRequest, SharedFilePicker};
            let value =
                serde_json::from_value::<bae_model::Value>(inv.params["value"].clone()).ok();
            let settings = bae_effects::CurveSettings::from_value(value.as_ref());
            let (title, label, ext, name) = if settings.is_pencil() {
                ("Save Map Settings", "Map Files", "amp", "Pencil.AMP")
            } else {
                ("Save Curve Settings", "Curve Files", "acv", "Curve.ACV")
            };
            let request = SaveRequest {
                title: bae_ui::tr(title).into(),
                filters: vec![(bae_ui::tr(label).into(), vec![ext.to_owned()])],
                directory: None,
                file_name: bae_ui::tr(name).into(),
            };
            if let Some(path) = SharedFilePicker::save(cx.resources, &request) {
                let bytes = if settings.is_pencil() {
                    settings.to_amp()
                } else {
                    settings.to_acv()
                };
                if let Err(error) = std::fs::write(&path, bytes) {
                    crate::dialogs::alert(cx, bae_ui::tr("Curves"), error.to_string());
                }
            }
            return true;
        }
        ids::IMPORT_FILE => {
            if let Some(paths) = inv.params.get("paths") {
                if let Ok(paths) = serde_json::from_value::<Vec<std::path::PathBuf>>(paths.clone())
                {
                    crate::import::import_paths(cx, &paths, None);
                }
            } else {
                crate::import::import_file(cx, session);
            }
            return true;
        }
        ids::NEW_COMP_FROM_SELECTION => {
            let selected = session.lock().selected_items.clone();
            new_comp_from_items(cx, session, &selected);
            return true;
        }
        ids::SET_PROXY_FILE => {
            crate::import::set_proxy_file(cx, session);
            return true;
        }
        ids::EXPORT_AE_SCRIPT => {
            crate::interop::export_ae_script(cx, &inv.params);
            return true;
        }
        ids::EXPORT_LOTTIE => {
            crate::interop::export_lottie(cx, session, &inv.params);
            return true;
        }
        ids::EXPORT_FRAME_PDF | ids::EXPORT_FRAME_SVG => {
            let format = match id {
                ids::EXPORT_FRAME_PDF => crate::artwork::Format::Pdf,
                _ => crate::artwork::Format::Svg,
            };
            match inv.params["path"].is_string() {
                true => crate::artwork::export(cx, session, format, &inv.params),
                false => crate::dialogs::frame_export(cx, format),
            }
            return true;
        }
        ids::FRAME_EXPORTED => {
            crate::artwork::exported(cx, &inv.params);
            return true;
        }
        ids::EXPORT_PREMIERE_PROJECT => {
            crate::dialogs::timeline_export::run(cx, session, &inv.params);
            return true;
        }
        ids::CREATE_PROXY_STILL | ids::CREATE_PROXY_MOVIE => {
            crate::render_queue::create_proxy(cx, session, inv.id == ids::CREATE_PROXY_STILL);
            return true;
        }
        ids::SET_PROXY_NONE => {
            let items = crate::import::proxy_targets(cx, session);
            if !items.is_empty() {
                cx.invoke_with("item.set_proxy", json!({ "items": items }));
            } else {
                why::say(cx, id, why::NO_FOOTAGE);
            }
            return true;
        }
        ids::REPLACE_WITH_SOLID | ids::REPLACE_WITH_PLACEHOLDER => {
            if let Some(item) = footage_to_replace(stage, session) {
                crate::dialogs::replace_footage_with(
                    cx,
                    session,
                    item,
                    id == ids::REPLACE_WITH_SOLID,
                );
            } else {
                why::say(cx, id, why::NO_FOOTAGE);
            }
            return true;
        }
        ids::IMPORT_SOLID => {
            crate::dialogs::import_solid(cx, session);
            return true;
        }
        ids::IMPORT_PLACEHOLDER => {
            crate::dialogs::import_placeholder(cx);
            return true;
        }
        ids::IMPORT_AE_PROJECT => {
            crate::dialogs::ae_import::import(cx);
            return true;
        }
        ids::IMPORT_PREMIERE_PROJECT | ids::IMPORT_PREMIERE_SEQUENCE => {
            crate::dialogs::timeline_import::import(cx);
            return true;
        }
        ids::REPLACE_FOOTAGE => {
            crate::import::replace_footage(cx, session);
            return true;
        }
        ids::REPLACE_WITH_LAYERS => {
            crate::import::replace_with_layered_comp(cx, session);
            return true;
        }
        ids::RELOAD_FOOTAGE => {
            crate::import::reload_footage(cx, session);
            return true;
        }
        ids::FIND_MODEL_PICTURES => {
            crate::import::find_model_pictures(cx, session);
            return true;
        }
        ids::SCAN_CHANGED_FOOTAGE => {
            crate::import::auto_reload::scan_now(cx.resources);
            return true;
        }
        ids::REVEAL_IN_EXPLORER => {
            crate::import::reveal_footage(cx, session);
            return true;
        }
        ids::ADD_EXPRESSION => {
            // AE toggles: the selected properties get their default expression;
            // when all of them have one, the expressions are removed.
            let props: Vec<(PrimPath, String)> = session
                .lock()
                .selected_props
                .iter()
                .filter(|(p, a)| {
                    query::locked_layer_of(stage, p).is_none()
                        && stage
                            .prim(p)
                            .is_some_and(|v| bae_model::schema::is_animatable(v.prim_type(), a))
                })
                .cloned()
                .collect();
            let has = |p: &PrimPath, a: &str| {
                query::attr_spec(stage, p, a).is_some_and(|s| s.expression.is_some())
            };
            let remove = props.iter().all(|(p, a)| has(p, a));
            let items: Vec<_> = props
                .iter()
                .filter(|(p, a)| remove || !has(p, a))
                .map(|(p, a)| {
                    let source = (!remove).then(|| crate::expr::default_expression(stage, p, a));
                    json!({"path": p, "attr": a, "source": source})
                })
                .collect();
            if !items.is_empty() {
                if !remove && let Some((p, a)) = props.iter().find(|(p, a)| !has(p, a)) {
                    session.lock().edit_expression(p, a);
                }
                cx.invoke_with("attr.set_expressions", json!({"items": items}));
            } else {
                why::say(cx, id, why::NOT_ANIMATED);
            }
            return true;
        }
        ids::IMPORT_MULTIPLE => {
            crate::import::import_multiple(cx, session);
            return true;
        }
        ids::INTERPRET_FOOTAGE => {
            crate::dialogs::interpret_footage(cx, session, false);
            return true;
        }
        ids::INTERPRET_FOOTAGE_PROXY => {
            crate::dialogs::interpret_footage(cx, session, true);
            return true;
        }
        ids::MANAGE_EFFECTS => {
            crate::effects::open_manager(cx);
            return true;
        }
        ids::BROWSE_PRESETS => {
            crate::presets::browse(cx, session);
            return true;
        }
        // F4 / Shift+F4 with another panel in front: the Timeline toggles its
        // columns on its next frame (AE: they work whatever panel is active).
        ids::TOGGLE_SWITCHES_MODES
        | ids::TOGGLE_PARENT_COLUMN
        | ids::SELECT_VISIBLE_KEYS
        | ids::ZOOM_FRAMES
        | ids::ZOOM_TOGGLE
        | ids::ZOOM_IN_TIME
        | ids::ZOOM_OUT_TIME
        | ids::SCROLL_TO_NOW
        | ids::SCROLL_LAYER_TOP
        | ids::ZOOM_WORK_AREA
        | ids::TWIRL => {
            if id == ids::TWIRL {
                let key = crate::timeline::twirl_key(&inv.params);
                session.lock().timeline_toggles.push(key);
                return true;
            }
            let id = crate::timeline::QUEUED
                .into_iter()
                .find(|i| *i == id)
                .unwrap_or(ids::TOGGLE_PARENT_COLUMN);
            session.lock().timeline_toggles.push(id);
            return true;
        }
        ids::SAVE_PRESET => {
            crate::presets::save(cx, session);
            return true;
        }
        ids::APPLY_PRESET => {
            crate::presets::apply(cx, session);
            return true;
        }
        ids::TIME_STRETCH => {
            crate::dialogs::time_stretch(cx, session);
            return true;
        }
        ids::AUTO_ORIENT => {
            crate::dialogs::auto_orient(cx, session);
            return true;
        }
        ids::GO_TO_TIME => {
            crate::dialogs::go_to_time(cx, session);
            return true;
        }
        ids::PROJECT_SETTINGS => {
            crate::dialogs::project_settings(cx);
            return true;
        }
        ids::PRE_COMPOSE => {
            // The selected layers; locked ones cannot be pre-composed (AE).
            let layers: Vec<PrimPath> = session
                .lock()
                .selected_layers
                .iter()
                .filter(|l| !query::is_locked(cx.stage, l))
                .cloned()
                .collect();
            crate::dialogs::precompose(cx, layers);
            return true;
        }
        ids::TEXT_ORIENTATION => {
            let layers: Vec<_> = session
                .lock()
                .selected_layers
                .iter()
                .filter(|l| {
                    query::layer_kind(stage, l).as_deref() == Some("text")
                        && !query::is_locked(stage, l)
                })
                .cloned()
                .collect();
            if !layers.is_empty() {
                cx.invoke_with(
                    "text.convert_orientation",
                    json!({"layers":layers,"orientation":inv.params["orientation"]}),
                );
            } else {
                why::say(cx, id, why::NO_TEXT);
            }
            return true;
        }
        ids::LAYER_SETTINGS => {
            let project = cx.panel.kind() == "project";
            if let Some(target) = layer_settings_target(cx.stage, session, project) {
                crate::dialogs::layer_settings(cx, session, &target);
            } else {
                why::say(cx, id, why::NO_SETTINGS);
            }
            return true;
        }
        _ => {}
    }
    let Some(info) = common::active_comp(stage, session) else {
        return true;
    };
    // Layer ▸ Mask (they read the selection themselves).
    if crate::masks::is_mask_action(id) {
        let (now, layers) = {
            let s = session.lock();
            (s.time(&info.path), target_layers(stage, &s))
        };
        crate::masks::handle(id, &inv.params, cx, session, &info.path, &layers, now);
        return true;
    }
    if id == "motion.anim.convert_audio_to_keyframes" {
        crate::audio_analysis::convert(cx, &info);
        return true;
    }
    if id == ids::PLAY {
        session.retry_audio_for(cx, &info);
    }
    if id == ids::DELETE && crate::viewer::puppet_tool::delete_selected(cx, session) {
        return true;
    }
    let mut s = session.lock();
    if id == ids::SELECT_ALL && crate::viewer::puppet_tool::select_all(stage, &mut s) {
        return true;
    }
    let now = s.time(&info.path);
    let frame = info.frame_duration();
    let layers = target_layers(stage, &s);
    let keys = s.selected_keys.clone();
    // Selected layer contents (shape groups, masks, effects, text animators).
    let content: Vec<PrimPath> = s
        .selected_groups
        .iter()
        .filter_map(|g| crate::session::group_prim(g))
        // Only inside the selected layers (the viewer may have changed them).
        .filter(|p| {
            stage.has_prim(p)
                && s
                    .selected_layers
                    .iter()
                    .any(|l| p.as_str().starts_with(&format!("{l}/")))
        })
        .collect();
    // AE: Duplicate on a top-level group (Effects, like Contents, Masks and
    // Transform) duplicates the layer.
    let effects_group = s.selected_groups.iter().any(|g| g.ends_with("#effects"));
    match id {
        ids::COPY if keys.is_empty() && !content.is_empty() => {
            s.content_clipboard = bae_motion::copy_content(stage, &content);
            s.layer_clipboard.clear();
            s.clipboard = None;
            s.expression_clipboard.clear();
        }
        ids::COPY_WITH_LINKS | ids::COPY_WITH_RELATIVE_LINKS => {
            // Properties, else layer contents (effects, masks, shapes), else
            // layers: Paste then makes linked properties, contents or layers.
            let relative = id == ids::COPY_WITH_RELATIVE_LINKS;
            let props = s.selected_props.clone();
            if !props.is_empty() {
                let clip = crate::expr::copy_links(stage, &props, relative);
                if !clip.is_empty() {
                    s.set_expression_clipboard(clip);
                }
            } else if !content.is_empty() {
                let mut copied = bae_motion::copy_content(stage, &content);
                for c in &mut copied {
                    crate::expr::link_tree(stage, &c.path, &mut c.tree, relative);
                }
                s.content_clipboard = copied;
                s.layer_clipboard.clear();
                s.clipboard = None;
                s.expression_clipboard.clear();
            } else if !layers.is_empty() {
                let mut copied = bae_motion::copy_layers(stage, &layers, now);
                for c in &mut copied {
                    crate::expr::link_tree(stage, &c.path, &mut c.tree, relative);
                }
                s.layer_clipboard = copied;
                s.content_clipboard.clear();
                s.clipboard = None;
                s.expression_clipboard.clear();
            }
        }
        ids::SHOW_FRAME_FILE_NAME => {
            if let [layer] = s.selected_layers.as_slice()
                && let Some(name) = crate::ae_panels::info::frame_file_name(stage, layer, now)
            {
                s.info.note = Some((s.selected_layers.clone(), name));
            }
        }
        ids::COPY_EXPRESSION_ONLY => {
            let props = s.selected_props.clone();
            let clip = crate::expr::copy_expressions(stage, &props, &s.selected_layers);
            if !clip.is_empty() {
                s.info.note = Some((
                    s.selected_layers.clone(),
                    crate::ae_panels::info::expressions_note(false, clip.len()),
                ));
                s.set_expression_clipboard(clip);
            } else {
                why::say(cx, id, why::NO_EXPRESSION);
            }
        }
        ids::LIFT_WORK_AREA | ids::EXTRACT_WORK_AREA => {
            let extract = id == ids::EXTRACT_WORK_AREA;
            // AE: the selected layers, else every unlocked layer.
            let targets = if s.selected_layers.is_empty() {
                query::comp_layers(stage, &info.path)
                    .into_iter()
                    .filter(|l| !query::is_locked(stage, l))
                    .collect()
            } else {
                layers.clone()
            };
            let wa = info.work_area;
            let touched = targets.iter().any(|l| {
                let t = query::layer_timing(stage, l);
                let (lo, hi) = (t.in_point.min(t.out_point), t.in_point.max(t.out_point));
                hi > wa.start && (extract || lo < wa.end)
            });
            if touched {
                let above = cx
                    .resources
                    .get::<std::sync::Arc<bae_prefs::PrefsStore>>()
                    .is_none_or(|p| p.current().bool(bae_prefs::keys::SPLIT_LAYERS_ABOVE));
                cx.invoke_with(
                    "comp.lift_work_area",
                    json!({"comp": info.path, "layers": targets, "extract": extract, "above": above}),
                );
                s.selected_keys.clear();
                if !s.selected_layers.is_empty() {
                    s.expect(Pending::AddedLayers {
                        comp: info.path.clone(),
                        before: query::comp_layers(stage, &info.path),
                    });
                }
            } else {
                why::say(cx, id, why::WORK_AREA_EMPTY);
            }
        }
        ids::SET_KEYFRAME => {
            let (remove, targets) = set_keyframe_targets(stage, &s.selected_props, now);
            if targets.is_empty() {
                why::say(cx, id, why::NOT_ANIMATED);
            }
            if remove {
                let keys: Vec<KeyRef> = targets
                    .iter()
                    .map(|(p, a)| KeyRef::new(p.clone(), a, query::to_key_time(stage, p, now)))
                    .collect();
                cx.invoke_with("key.delete", json!({ "keys": keys }));
            } else {
                let edits: Vec<_> = targets
                    .iter()
                    .filter_map(|(p, a)| {
                        let kt = query::to_key_time(stage, p, now);
                        let value = query::sample_attr(stage, p, a, kt)?;
                        Some(json!({"path": p, "attr": a, "time": kt, "value": value}))
                    })
                    .collect();
                if !edits.is_empty() {
                    cx.invoke_with("attr.set_many", json!({"auto_key": true, "edits": edits}));
                }
            }
        }
        // Effects only (Effect Controls, the Timeline's effect rows): each
        // copy right below its original, the copies selected (AE 26.2).
        ids::DUPLICATE if !effects_group && !content.is_empty() && all_effects(&content) => {
            let layers = layers_of(&content);
            let before = layers
                .iter()
                .flat_map(|l| bae_motion::effect::effects_of(stage, l))
                .collect();
            cx.invoke_with("effect.duplicate", json!({ "effects": content }));
            s.expect(crate::session::Pending::NewEffects { layers, before });
        }
        ids::DELETE if keys.is_empty() && !content.is_empty() && all_effects(&content) => {
            cx.invoke_with("effect.remove", json!({ "effects": content }));
            s.selected_groups.clear();
            s.selected_effects.clear();
        }
        // Copied effects onto every selected layer that takes effects: at the
        // bottom, a selected effect of the same kind replaced (effect.paste),
        // one undo step; the pasted effects become the selection.
        ids::PASTE
            if !s.content_clipboard.is_empty()
                && all_effects(
                    &s.content_clipboard
                        .iter()
                        .map(|c| c.path.clone())
                        .collect::<Vec<_>>(),
                ) =>
        {
            let targets: Vec<PrimPath> = layers
                .iter()
                .filter(|l| {
                    !matches!(
                        query::layer_kind(stage, l).as_deref(),
                        Some("camera" | "light")
                    )
                })
                .cloned()
                .collect();
            if !targets.is_empty() {
                let effects: Vec<_> = s.content_clipboard.iter().map(|c| c.tree.clone()).collect();
                let before = targets
                    .iter()
                    .flat_map(|l| bae_motion::effect::effects_of(stage, l))
                    .collect();
                cx.invoke_with(
                    "effect.paste",
                    json!({"layers": targets, "effects": effects, "selected": s.selected_effects}),
                );
                s.expect(crate::session::Pending::NewEffects {
                    layers: targets,
                    before,
                });
            } else {
                why::say(cx, id, why::not_taken(stage, &s, id));
            }
        }
        ids::DUPLICATE if !effects_group && !content.is_empty() => {
            cx.invoke_with("content.duplicate", json!({ "prims": content }));
        }
        ids::DELETE if keys.is_empty() && !content.is_empty() => {
            cx.invoke_with("content.delete", json!({ "prims": content }));
            s.selected_groups.clear();
        }
        ids::PASTE if !s.content_clipboard.is_empty() => {
            // After the selected group, else into each selected layer's
            // container of the same kind (contents, masks, effects …).
            let items = s.content_clipboard.clone();
            let targets: Vec<(PrimPath, Option<PrimPath>)> = match content.last() {
                Some(g) => g
                    .parent()
                    .map(|p| vec![(p, Some(g.clone()))])
                    .unwrap_or_default(),
                None => layers
                    .iter()
                    .filter_map(|l| {
                        bae_motion::content::content_container(stage, l, &items[0].path)
                    })
                    .map(|c| (c, None))
                    .collect(),
            };
            if targets.is_empty() {
                why::say(cx, id, why::not_taken(stage, &s, id));
            }
            for (parent, at) in targets {
                cx.invoke_with(
                    "content.paste",
                    json!({"parent": parent, "items": items, "at": at}),
                );
            }
        }
        // Numpad 0 right after a layer digit is the digit (layer 10, 20 …).
        ids::PLAY
            if matches!(
                inv.params.get("preview").and_then(|v| v.as_str()),
                Some("numpad0" | "shift_numpad0")
            ) && s
                .layer_number
                .as_ref()
                .is_some_and(|n| n.at.elapsed() < LAYER_DIGITS && n.number * 10 <= 999) =>
        {
            let toggle = inv.params["preview"] == "shift_numpad0";
            type_layer_digit(stage, &mut s, &info.path, 0, toggle);
        }
        ids::PLAY => {
            if s.is_playing() {
                s.stop_preview(&info);
            } else {
                use crate::session::PreviewShortcut;
                if inv.params["preview"].as_str() == Some("numpad0_n_frames") {
                    s.preview_frames_before(cx, &info, NUMPAD0_N_FRAMES);
                    return true;
                }
                let editing = s.preview.selected;
                s.preview.selected = match inv.params["preview"].as_str() {
                    Some("numpad0") => PreviewShortcut::Numpad,
                    Some("shift_numpad0") => PreviewShortcut::ShiftNumpad,
                    Some("panel") => editing,
                    _ => PreviewShortcut::Space,
                };
                s.preview(cx, &info);
                s.preview.selected = editing;
                // AE: playback neither moves the keyboard focus nor switches
                // tabs (the timeline's [ ] Delete and marker keys keep working).
            }
        }
        ids::PREVIEW_AUDIO => {
            if s.is_playing() {
                s.stop_preview(&info);
            } else {
                let work_area = inv.params.get("work_area").and_then(|v| v.as_bool()) == Some(true);
                s.preview_audio(cx, &info, work_area);
            }
        }
        ids::GRAPH_EDITOR => s.graph_editor = !s.graph_editor,
        ids::COMP_FLOWCHART => cx.open_panel("flowchart"),
        ids::SET_POSTER_TIME => {
            cx.invoke_with(
                "comp.set_poster_time",
                json!({"comp": info.path, "time": now}),
            );
        }
        ids::MINI_FLOW => {
            s.mini_flow = Some(crate::timeline::navigation::MiniFlow::new(
                stage, &info.path,
            ));
        }
        ids::GO_START => s.set_time(&info, Time::ZERO),
        ids::GO_END => s.set_time(&info, info.duration),
        ids::STEP => {
            let n = inv
                .params
                .get("frames")
                .and_then(|v| v.as_i64())
                .unwrap_or(1);
            s.stop();
            s.set_time(&info, now + Time(frame.0 * n));
        }
        ids::PREV_KEY | ids::NEXT_KEY => jump_to_key(stage, &mut s, &info, id == ids::NEXT_KEY),
        ids::PREV_SELECTED_KEY | ids::NEXT_SELECTED_KEY => {
            let now = s.time(&info.path);
            let mut times: Vec<Time> = Vec::new();
            if s.selected_props.is_empty() {
                for l in &layers {
                    times.extend(layer_key_times(stage, l));
                }
            } else {
                for (p, a) in &s.selected_props {
                    if let Some(spec) = query::attr_spec(stage, p, a) {
                        times.extend(
                            spec.keyframes
                                .keys()
                                .map(|t| query::to_comp_time(stage, p, *t)),
                        );
                    }
                }
            }
            let times = times.into_iter().map(|t| info.frame_rate.snap(t));
            let pick = if id == ids::NEXT_SELECTED_KEY {
                times.filter(|t| *t > now).min()
            } else {
                times.filter(|t| *t < now).max()
            };
            if let Some(t) = pick {
                s.set_time(&info, t);
            }
        }
        ids::DESELECT_KEYS => {
            // AE: Shift+F2 deselects every component (keys, properties,
            // masks, effects, shape groups); the layers stay selected.
            s.selected_keys.clear();
            s.selected_props.clear();
            s.selected_groups.clear();
            s.selected_effects.clear();
        }
        ids::GO_IN | ids::GO_OUT if !layers.is_empty() => {
            // AE: the earliest In point / the latest Out point of the layers.
            let timings = layers.iter().map(|l| query::layer_timing(stage, l));
            let to = if id == ids::GO_IN {
                timings.map(|t| t.in_point.min(t.out_point)).min()
            } else {
                timings.map(|t| t.in_point.max(t.out_point) - frame).max()
            };
            s.set_time(&info, to.unwrap());
        }
        ids::WORK_AREA_START => {
            cx.invoke_with(
                "comp.set_work_area",
                json!({"comp": info.path, "start": now}),
            );
        }
        ids::WORK_AREA_END => {
            cx.invoke_with(
                "comp.set_work_area",
                json!({"comp": info.path, "end": now + frame}),
            );
        }
        ids::TRIM_COMP => {
            cx.invoke_with("comp.trim_to_work_area", json!({"comp": info.path}));
        }
        ids::ADD_TO_RENDER_QUEUE | ids::SAVE_FRAME_AS => {
            let frame = (id == ids::SAVE_FRAME_AS).then(|| info.frame_rate.time_to_frame(now));
            crate::render_queue::add_to_queue(cx, &info, frame);
            cx.open_panel("render_queue");
        }
        ids::PRE_RENDER => {
            if crate::render_queue::pre_render(cx, &info) {
                cx.open_panel("render_queue");
            }
        }
        ids::SELECT_NEXT_LAYER | ids::SELECT_PREV_LAYER => {
            let all = query::comp_layers(stage, &info.path);
            let add = inv.params.get("add").and_then(|v| v.as_bool()) == Some(true);
            let at: Vec<usize> = s
                .selected_layers
                .iter()
                .filter_map(|l| all.iter().position(|x| x == l))
                .collect();
            let next = if id == ids::SELECT_NEXT_LAYER {
                at.iter()
                    .max()
                    .map_or(0, |i| (i + 1).min(all.len().saturating_sub(1)))
            } else {
                at.iter().min().map_or(0, |i| i.saturating_sub(1))
            };
            if let Some(l) = all.get(next).cloned() {
                if add {
                    if !s.selected_layers.contains(&l) {
                        s.selected_layers.push(l);
                    }
                } else {
                    s.selected_layers = vec![l];
                }
                s.selected_keys.clear();
            }
        }
        ids::SELECT_LAYER_N => {
            let digit = inv
                .params
                .get("index")
                .and_then(|v| v.as_u64())
                .unwrap_or(1) as usize;
            let toggle = inv.params.get("toggle").and_then(|v| v.as_bool()) == Some(true);
            type_layer_digit(stage, &mut s, &info.path, digit, toggle);
        }
        ids::NUDGE_TIME | ids::NUDGE_KEYS => {
            let frames = inv
                .params
                .get("frames")
                .and_then(|v| v.as_i64())
                .unwrap_or(1);
            let delta = Time(frame.0 * frames);
            if id == ids::NUDGE_TIME {
                if !layers.is_empty() {
                    cx.invoke_with(
                        "layer.shift_time",
                        json!({"layers": layers, "delta": delta}),
                    );
                }
            } else if !keys.is_empty() {
                cx.invoke_with("key.move", json!({"keys": keys, "delta": delta}));
                // The selection names where the keys land.
                let moved: Vec<KeyRef> = keys
                    .iter()
                    .map(|k| KeyRef::new(k.path.clone(), &k.attr, k.time + delta))
                    .collect();
                s.selected_keys = moved.clone();
                s.expect(Pending::Keys(moved));
            }
        }
        ids::NUDGE_ROTATION | ids::NUDGE_SCALE | ids::NUDGE_OPACITY if !layers.is_empty() => {
            let delta = inv
                .params
                .get("delta")
                .and_then(|v| v.as_f64())
                .unwrap_or(1.0);
            let attr = match id {
                ids::NUDGE_ROTATION => "transform:rotation",
                ids::NUDGE_SCALE => "transform:scale",
                _ => "transform:opacity",
            };
            let mut edits = Vec::new();
            for l in &layers {
                let kt = query::to_key_time(stage, l, now);
                let Some(v) = query::sample_attr(stage, l, attr, kt) else {
                    continue;
                };
                let three_d = common::is_3d(stage, l);
                let value = match v {
                    bae_model::Value::Float(x) if attr == "transform:opacity" => {
                        bae_model::Value::Float((x + delta).clamp(0.0, 100.0))
                    }
                    bae_model::Value::Float(x) => bae_model::Value::Float(x + delta),
                    bae_model::Value::Vec3([x, y, z]) => bae_model::Value::Vec3([
                        x + delta,
                        y + delta,
                        if three_d { z + delta } else { z },
                    ]),
                    bae_model::Value::Vec2([x, y]) => {
                        bae_model::Value::Vec2([x + delta, y + delta])
                    }
                    other => other,
                };
                edits.push(json!({"path": l, "attr": attr, "time": kt, "value": value}));
            }
            if !edits.is_empty() {
                cx.invoke_with("attr.set_many", json!({ "edits": edits }));
            }
        }
        // Relative to the selection (Shift / Alt+Shift+[ ]): the earliest in
        // point (latest out point) goes to the CTI and the others keep their
        // offsets from it (AE).
        ids::MOVE_IN | ids::MOVE_OUT | ids::TRIM_IN | ids::TRIM_OUT
            if inv.params.get("relative").and_then(|v| v.as_bool()) == Some(true)
                && !layers.is_empty() =>
        {
            let spans: Vec<(PrimPath, Time, Time)> = layers
                .iter()
                .map(|l| {
                    let t = query::layer_timing(stage, l);
                    (
                        l.clone(),
                        t.in_point.min(t.out_point),
                        t.in_point.max(t.out_point),
                    )
                })
                .collect();
            let first = spans.iter().map(|(_, a, _)| *a).min().unwrap_or(now);
            let last = spans.iter().map(|(_, _, b)| *b).max().unwrap_or(now);
            let ins = id == ids::MOVE_IN || id == ids::TRIM_IN;
            let delta = if ins { now - first } else { now + frame - last };
            if delta != Time::ZERO {
                if id == ids::MOVE_IN || id == ids::MOVE_OUT {
                    cx.invoke_with(
                        "layer.shift_time",
                        json!({"layers": layers, "delta": delta}),
                    );
                } else {
                    for (l, a, b) in spans {
                        let field = if ins {
                            json!({"layers": [l], "in_point": (a + delta).min(b - frame)})
                        } else {
                            json!({"layers": [l], "out_point": (b + delta).max(a + frame)})
                        };
                        cx.invoke_with("layer.trim", field);
                    }
                }
            }
        }
        // AE: nothing selected → the whole comp.
        ids::WORK_AREA_TO_SELECTION if layers.is_empty() => {
            cx.invoke_with(
                "comp.set_work_area",
                json!({"comp": info.path, "start": Time::ZERO, "end": info.duration}),
            );
        }
        ids::WORK_AREA_TO_SELECTION => {
            let (mut start, mut end) = (Time::MAX, Time::MIN);
            for l in &layers {
                let t = query::layer_timing(stage, l);
                start = start.min(t.in_point.min(t.out_point));
                end = end.max(t.in_point.max(t.out_point));
            }
            let (start, end) = (start.max(Time::ZERO), end.min(info.duration));
            if end > start {
                cx.invoke_with(
                    "comp.set_work_area",
                    json!({"comp": info.path, "start": start, "end": end}),
                );
            }
        }
        ids::GO_WORK_AREA_START => s.set_time(&info, info.work_area.start),
        ids::GO_WORK_AREA_END => {
            s.set_time(&info, (info.work_area.end - frame).max(Time::ZERO));
        }
        ids::GO_PREV_IN_OUT | ids::GO_NEXT_IN_OUT => {
            let mut times = Vec::new();
            for l in query::comp_layers(stage, &info.path) {
                let t = query::layer_timing(stage, &l);
                let (a, b) = (t.in_point.min(t.out_point), t.in_point.max(t.out_point));
                times.push(info.frame_rate.snap(a));
                times.push(info.frame_rate.snap(b - frame));
            }
            let times = times.into_iter();
            let pick = if id == ids::GO_NEXT_IN_OUT {
                times.filter(|t| *t > now).min()
            } else {
                times.filter(|t| *t < now).max()
            };
            if let Some(t) = pick {
                s.set_time(&info, t.clamp(Time::ZERO, info.duration));
            }
        }
        ids::IN_TO_COMP_START | ids::OUT_TO_COMP_END => {
            for l in &layers {
                let t = query::layer_timing(stage, l);
                let delta = if id == ids::IN_TO_COMP_START {
                    Time::ZERO - t.in_point.min(t.out_point)
                } else {
                    info.duration - t.in_point.max(t.out_point)
                };
                if delta != Time::ZERO {
                    cx.invoke_with("layer.shift_time", json!({"layers": [l], "delta": delta}));
                }
            }
        }
        ids::STRETCH_IN | ids::STRETCH_OUT | ids::MOVE_IN | ids::MOVE_OUT => {
            for l in &layers {
                edge_to_time(cx, stage, l, id, now, frame);
            }
        }
        ids::TRIM_IN if !layers.is_empty() => {
            cx.invoke_with("layer.trim", json!({"layers": layers, "in_point": now}));
        }
        ids::TRIM_OUT if !layers.is_empty() => {
            cx.invoke_with(
                "layer.trim",
                json!({"layers": layers, "out_point": now + frame}),
            );
        }
        // AE selects the new layers, so the next edit (or the next split
        // further on) applies to them.
        ids::DUPLICATE if !layers.is_empty() => {
            cx.invoke_with("layer.duplicate", json!({"layers": layers}));
            s.expect(Pending::NewLayers {
                comp: info.path.clone(),
                before: query::comp_layers(stage, &info.path),
            });
        }
        ids::SPLIT if !layers.is_empty() => {
            // Preferences > Composition > Create Split Layers Above Original
            // Layer (AE default on).
            let above = cx
                .resources
                .get::<std::sync::Arc<bae_prefs::PrefsStore>>()
                .is_none_or(|p| p.current().bool(bae_prefs::keys::SPLIT_LAYERS_ABOVE));
            cx.invoke_with(
                "layer.split",
                json!({"layers": layers, "time": now, "above": above}),
            );
            s.expect(Pending::NewLayers {
                comp: info.path.clone(),
                before: query::comp_layers(stage, &info.path),
            });
        }
        ids::DELETE => {
            if !keys.is_empty() {
                cx.invoke_with("key.delete", json!({"keys": keys}));
                s.selected_keys.clear();
            } else if !s.selected_layers.is_empty() {
                cx.invoke_with(
                    "layer.delete",
                    json!({"layers": s.selected_layers, "time": now}),
                );
                s.selected_layers.clear();
            }
        }
        ids::EASE if !keys.is_empty() => {
            let mode = inv
                .params
                .get("mode")
                .cloned()
                .unwrap_or(json!("easy_ease"));
            cx.invoke_with("key.ease", json!({"keys": keys, "mode": mode}));
        }
        ids::TOGGLE_HOLD if !keys.is_empty() => {
            let all_hold = keys.iter().all(|k| {
                query::attr_spec(stage, &k.path, &k.attr)
                    .and_then(|a| a.keyframes.get(&k.time))
                    .is_some_and(|kf| kf.interp_out == bae_model::Interpolation::Hold)
            });
            let to = if all_hold { "linear" } else { "hold" };
            cx.invoke_with(
                "key.set_interpolation",
                json!({"keys": keys, "interp_out": to}),
            );
        }
        ids::SELECT_KEY_LABEL_GROUP if !keys.is_empty() => {
            // The labels of the selected keyframes, on the selected layers or all.
            let mut labels: Vec<u8> = keys
                .iter()
                .filter_map(|k| {
                    query::attr_spec(stage, &k.path, &k.attr)
                        .and_then(|a| a.keyframes.get(&k.time))
                        .map(|kf| kf.label)
                })
                .filter(|l| *l != 0)
                .collect();
            labels.sort_unstable();
            labels.dedup();
            let scope = inv
                .params
                .get("scope")
                .and_then(|v| v.as_str())
                .unwrap_or("");
            let on: Vec<PrimPath> = if scope.ends_with("all_layers") {
                query::comp_layers(stage, &info.path)
            } else {
                layers.clone()
            };
            if !labels.is_empty() {
                s.selected_keys = crate::timeline::keys_with_labels(stage, &on, &labels);
            }
        }
        ids::KEY_INTERPOLATION if !keys.is_empty() => {
            s.key_dialog = Some(crate::timeline::KeyDialog::Interpolation(
                crate::timeline::InterpolationDialog::new(keys),
            ));
        }
        ids::EXPONENTIAL_SCALE => {
            // Two Scale keyframes of one layer (AE does nothing otherwise).
            let scale: Vec<&KeyRef> = keys
                .iter()
                .filter(|k| k.attr == "transform:scale")
                .collect();
            if let [a, b] = scale.as_slice()
                && a.path == b.path
                && a.time != b.time
            {
                cx.invoke_with("key.exponential_scale", json!({"keys": [a, b]}));
            } else {
                why::say(cx, id, why::SCALE_KEYS);
            }
        }
        // In the selection order, as AE sequences them.
        ids::SEQUENCE_LAYERS if layers.len() > 1 => {
            s.key_dialog = Some(crate::timeline::KeyDialog::Sequence(
                crate::timeline::SequenceDialog::new(layers.clone(), info.clone()),
            ));
        }
        ids::KEY_VELOCITY if !keys.is_empty() => {
            s.key_dialog = crate::timeline::VelocityDialog::new(stage, keys)
                .map(crate::timeline::KeyDialog::Velocity);
        }
        ids::ANIMATE_TEXT | ids::ADD_TEXT_SELECTOR | ids::REMOVE_ALL_TEXT_ANIMATORS => {
            let texts: Vec<PrimPath> = layers
                .iter()
                .filter(|l| query::layer_kind(stage, l).as_deref() == Some("text"))
                .cloned()
                .collect();
            if texts.is_empty() {
                why::say(cx, id, why::NO_TEXT);
                return true;
            }
            match id {
                // Variable Font Axes: the named axes (or all of them) of the
                // fonts each layer uses, one undo step per layer.
                ids::ANIMATE_TEXT if inv.params.get("property") == Some(&json!("font_axes")) => {
                    let wanted = inv.params.get("axis").and_then(|v| v.as_str());
                    let jobs: Vec<(PrimPath, Vec<String>)> = texts
                        .iter()
                        .map(|l| {
                            let tags = text_font_axes(stage, l)
                                .into_iter()
                                .map(|a| a.tag)
                                .filter(|t| wanted.is_none_or(|w| w == t))
                                .collect();
                            (l.clone(), tags)
                        })
                        .filter(|(_, tags): &(PrimPath, Vec<String>)| !tags.is_empty())
                        .collect();
                    if jobs.is_empty() {
                        why::say(cx, id, why::NO_AXES);
                    }
                    for (layer, axes) in jobs {
                        cx.invoke_with(
                            "text.animate",
                            json!({"layers": [layer], "property": "font_axes", "axes": axes}),
                        );
                    }
                }
                ids::ANIMATE_TEXT => {
                    let property = inv
                        .params
                        .get("property")
                        .cloned()
                        .unwrap_or(json!("position"));
                    cx.invoke_with(
                        "text.animate",
                        json!({"layers": texts, "property": property}),
                    );
                }
                ids::ADD_TEXT_SELECTOR => {
                    let kind = inv
                        .params
                        .get("selector")
                        .and_then(|v| v.as_str())
                        .unwrap_or("range");
                    if let Some(a) =
                        bae_motion::text_animators::animators_of(stage, &texts[0]).last()
                    {
                        cx.invoke_with(
                            "text.add_selector",
                            json!({ "animator": a, "selector": kind }),
                        );
                    } else {
                        why::say(cx, id, why::NO_ANIMATOR);
                    }
                }
                _ => cx.invoke_with("text.remove_animators", json!({ "layers": texts })),
            }
        }
        ids::SET_COMP_MARKER | ids::GO_TO_COMP_MARKER => {
            let n = inv
                .params
                .get("number")
                .and_then(|v| v.as_i64())
                .unwrap_or(0);
            let numbered = numbered_comp_marker(stage, &info.path, n);
            if id == ids::GO_TO_COMP_MARKER {
                if let Some((_, t)) = numbered {
                    s.stop();
                    s.set_time(&info, t);
                }
            } else {
                match numbered {
                    Some((m, t)) if t != now => {
                        cx.invoke_with("marker.edit", json!({"path": m, "time": now}));
                    }
                    Some(_) => {}
                    None => cx.invoke_with(
                        "marker.add",
                        json!({"owner": info.path, "time": now, "comment": n.to_string(), "label": crate::prefs::marker_label(&crate::prefs::current(cx.resources), false)}),
                    ),
                }
            }
        }
        ids::ADD_MARKER => {
            let label = crate::prefs::marker_label(&crate::prefs::current(cx.resources), false);
            if layers.is_empty() {
                cx.invoke_with(
                    "marker.add",
                    json!({"owner": info.path, "time": now, "label": label}),
                );
            } else {
                cx.invoke_with(
                    "marker.add",
                    json!({"owners": layers, "comp_time": now, "label": label}),
                );
            }
        }
        ids::ADD_MARKER_DIALOG => {
            let owner = layers.first().cloned().unwrap_or_else(|| info.path.clone());
            s.key_dialog = Some(crate::timeline::KeyDialog::Marker(Box::new(
                crate::timeline::MarkerDialog::new_marker(
                    &info,
                    owner,
                    now,
                    crate::prefs::marker_label(&crate::prefs::current(cx.resources), false),
                ),
            )));
        }
        ids::UPDATE_MARKERS => {
            let layers = marker_source_layers(stage, &layers);
            if !layers.is_empty() {
                cx.invoke_with("marker.update_from_source", json!({ "layers": layers }));
            } else {
                why::say(cx, id, why::NO_SOURCE_MARKERS);
            }
        }
        ids::LOCK_MARKERS if !layers.is_empty() => {
            let all = layers
                .iter()
                .all(|l| bae_motion::markers::markers_locked(stage, l));
            cx.invoke_with("marker.lock", json!({"owners": layers, "locked": !all}));
        }
        ids::CREATE_INTRO | ids::CREATE_OUTRO | ids::PROTECT_WORK_AREA => {
            let (start, end) = match id {
                ids::CREATE_INTRO => (Time::ZERO, now),
                ids::CREATE_OUTRO => (now, info.duration),
                _ => (info.work_area.start, info.work_area.end),
            };
            if bae_motion::markers::markers_locked(stage, &info.path) {
                why::say(cx, id, why::MARKERS_LOCKED);
            } else if end > start {
                cx.invoke_with(
                    "marker.add",
                    json!({"owner": info.path, "time": start, "duration": end - start, "protected_region": true}),
                );
            }
        }
        ids::DELETE_ALL_MARKERS if !layers.is_empty() => {
            let all: Vec<PrimPath> = layers
                .iter()
                .filter(|l| !bae_motion::markers::markers_locked(stage, l))
                .flat_map(|l| bae_motion::markers::markers_of(stage, l))
                .map(|(p, _)| p)
                .collect();
            if !all.is_empty() {
                cx.invoke_with("marker.delete", json!({ "markers": all }));
            } else {
                why::say(cx, id, why::NO_MARKERS);
            }
        }
        ids::REVERSE_KEYS if keys.len() > 1 => {
            cx.invoke_with("key.reverse", json!({"keys": keys}));
        }
        ids::SELECT_ALL => {
            // AE: Select All skips locked layers, and shy layers while Hide
            // Shy Layers is on.
            let on = |p: &PrimPath, a| {
                stage
                    .prim(p)
                    .and_then(|v| query::static_value(&v, a))
                    .and_then(|v| v.as_bool())
                    == Some(true)
            };
            let hide_shy = on(&info.path, "hide_shy_layers");
            s.selected_layers = query::comp_layers(stage, &info.path)
                .into_iter()
                .filter(|l| !query::is_locked(stage, l) && !(hide_shy && on(l, "shy")))
                .collect();
        }
        ids::DESELECT_ALL => s.deselect_all(),
        ids::REVEAL => {
            let what = inv
                .params
                .get("what")
                .and_then(|v| v.as_str())
                .unwrap_or("animated");
            let add = inv.params.get("add").and_then(|v| v.as_bool()) == Some(true);
            let targets = if layers.is_empty() {
                query::comp_layers(stage, &info.path)
            } else {
                layers.clone()
            };
            for l in &targets {
                s.hidden_rows.remove(l);
            }
            // Double presses (AE): UU the modified properties, LL the waveform,
            // MM every mask property, EE the expressions.
            let double = |slot: &mut Option<Instant>| {
                if slot
                    .take()
                    .is_some_and(|at| at.elapsed() < Duration::from_millis(450))
                {
                    true
                } else {
                    *slot = Some(Instant::now());
                    false
                }
            };
            let what = match (what, add) {
                ("audio:levels", false) if double(&mut s.last_l) => "audio:waveform",
                ("mask_path", false) if double(&mut s.last_m) => "masks",
                ("effects", false) if double(&mut s.last_e) => "expressions",
                // FF: the effects whose plug-in is missing (AE).
                ("mask_feather", false) if double(&mut s.last_f) => "missing_effects",
                ("transform:scale", false)
                    if !s.selected_props.is_empty() && double(&mut s.last_s) =>
                {
                    "selected"
                }
                _ => what,
            };
            // SS: only the selected properties stay shown.
            if what == "selected" {
                for l in targets {
                    let inside = format!("{l}/");
                    let list: Vec<(PrimPath, String)> = s
                        .selected_props
                        .iter()
                        .filter(|(p, _)| *p == l || p.as_str().starts_with(&inside))
                        .cloned()
                        .collect();
                    if list.is_empty() {
                        s.reveal.remove(&l);
                    } else {
                        s.reveal.insert(l, Reveal::Props(list));
                    }
                }
                return true;
            }
            // Shift+U: the properties with keyframes added to those shown.
            if what == "animated" && add {
                for l in targets {
                    let mut list: Vec<(PrimPath, String)> = Vec::new();
                    let current = s.reveal.get(&l).cloned();
                    let shown = current
                        .iter()
                        .flat_map(|r| crate::props::revealed(stage, &l, r))
                        .chain(crate::props::revealed(stage, &l, &Reveal::Keyframed));
                    for n in shown {
                        if let crate::props::Node::Prop { path, attr, .. } = n
                            && !list.iter().any(|(p, a)| *p == path && *a == attr)
                        {
                            list.push((path, attr));
                        }
                    }
                    if !list.is_empty() {
                        s.reveal.insert(l, Reveal::Props(list));
                    }
                }
                return true;
            }
            // EE: the properties with expressions, their text open.
            if what == "expressions" {
                for l in targets {
                    let list = with_expression(stage, &l);
                    if list.is_empty() {
                        s.reveal.remove(&l);
                        s.close_layers.push(l);
                    } else {
                        s.open_expressions.extend(list.iter().cloned());
                        s.reveal.insert(l, Reveal::Props(list));
                    }
                }
                return true;
            }
            let reveal = match what {
                // U; again at once (UU), the modified properties.
                "animated" if double(&mut s.last_u) => Some(Reveal::Modified),
                "animated" => Some(Reveal::Keyframed),
                // Animation ▸ Reveal All Modified Properties.
                "modified" => Some(Reveal::Modified),
                // Animation ▸ Reveal Properties with Animation: keyframes or
                // expressions.
                "animation" => Some(Reveal::Animated),
                _ => None,
            };
            for l in targets {
                let current = s.reveal.get(&l).cloned();
                let next = match (&reveal, current) {
                    // Asked for again: closed. After UU any of the three
                    // closes the layer (AE).
                    (Some(r), Some(c)) if c == *r || c == Reveal::Modified => None,
                    (Some(r), _) => Some(r.clone()),
                    (None, Some(Reveal::Attrs(mut v))) if add => {
                        if let Some(i) = v.iter().position(|a| a == what) {
                            v.remove(i);
                        } else {
                            v.push(what.to_owned());
                        }
                        (!v.is_empty()).then_some(Reveal::Attrs(v))
                    }
                    // Shift+P … after U, UU or SS: the attribute joins (or,
                    // when already shown, leaves) the properties shown.
                    (
                        None,
                        Some(
                            current @ (Reveal::Keyframed
                            | Reveal::Animated
                            | Reveal::Modified
                            | Reveal::Props(_)),
                        ),
                    ) if add => {
                        let props = |r: &Reveal| -> Vec<(PrimPath, String)> {
                            crate::props::revealed(stage, &l, r)
                                .into_iter()
                                .filter_map(|n| match n {
                                    crate::props::Node::Prop { path, attr, .. } => {
                                        Some((path, attr))
                                    }
                                    crate::props::Node::Group { .. } => None,
                                })
                                .collect()
                        };
                        let mut list = props(&current);
                        let new = props(&Reveal::Attrs(vec![what.to_owned()]));
                        if !new.is_empty() && new.iter().all(|p| list.contains(p)) {
                            list.retain(|p| !new.contains(p));
                        } else {
                            for p in new {
                                if !list.contains(&p) {
                                    list.push(p);
                                }
                            }
                        }
                        (!list.is_empty()).then_some(Reveal::Props(list))
                    }
                    (None, Some(Reveal::Attrs(v))) if v == [what.to_owned()] => None,
                    (None, _) => Some(Reveal::Attrs(vec![what.to_owned()])),
                };
                match next {
                    Some(r) => {
                        // U lists the keyframes: the text of an expression, which
                        // may take the whole Timeline, is closed. The others
                        // open it (AE).
                        match r {
                            Reveal::Keyframed => {
                                for property in with_expression(stage, &l) {
                                    s.open_expressions.remove(&property);
                                }
                            }
                            Reveal::Animated | Reveal::Modified => {
                                s.open_expressions.extend(with_expression(stage, &l));
                            }
                            _ => {}
                        }
                        s.reveal.insert(l, r);
                    }
                    None => {
                        s.reveal.remove(&l);
                        s.close_layers.push(l);
                    }
                }
            }
        }
        ids::TOGGLE_KEY => {
            let Some(reveal_as) = inv.params.get("attr").and_then(|v| v.as_str()) else {
                return true;
            };
            // Mask Path / Mask Feather (Alt+Shift+M / F): every mask of the layer.
            let mask_attr = match reveal_as {
                "mask_path" => Some("path"),
                "mask_feather" => Some("feather"),
                _ => None,
            };
            let targets: Vec<(PrimPath, PrimPath)> = layers
                .iter()
                .flat_map(|l| match mask_attr {
                    Some(_) => crate::props::masks_of(stage, l)
                        .into_iter()
                        .map(|m| (l.clone(), m))
                        .collect::<Vec<_>>(),
                    None => vec![(l.clone(), l.clone())],
                })
                .collect();
            let attr = mask_attr.unwrap_or(reveal_as);
            // AE's "Add and Reveal a New … Keyframe" (`only`): a key is added,
            // never removed, and only that property is shown.
            let only = inv.params.get("only").and_then(|v| v.as_bool()) == Some(true);
            for (l, path) in &targets {
                let kt = query::to_key_time(stage, path, now);
                let spec = query::attr_spec(stage, path, attr);
                match spec {
                    Some(a) if a.keyframes.contains_key(&kt) && only => {}
                    Some(a) if a.keyframes.contains_key(&kt) => {
                        cx.invoke_with(
                            "key.delete",
                            json!({"keys": [KeyRef::new(path.clone(), attr, kt)]}),
                        );
                    }
                    Some(a) if a.is_animated() => {
                        if let Some(v) = query::sample_attr(stage, path, attr, kt) {
                            cx.invoke_with(
                                "attr.set_at",
                                json!({"path": path, "attr": attr, "time": kt, "value": v}),
                            );
                        }
                    }
                    _ => cx.invoke_with(
                        "attr.set_animated",
                        json!({"path": path, "attr": attr, "animated": true, "time": kt}),
                    ),
                }
                let mut r = match s.reveal.get(l) {
                    Some(Reveal::Attrs(v)) if !only => v.clone(),
                    _ => Vec::new(),
                };
                if !r.iter().any(|a| a == reveal_as) {
                    r.push(reveal_as.to_owned());
                }
                s.reveal.insert(l.clone(), Reveal::Attrs(r));
            }
        }
        // AE: with effects, masks or shape items selected, Arrange moves
        // them within their own stack.
        ids::ORDER if !content.is_empty() => {
            let parent = content[0].parent();
            let siblings = parent
                .as_ref()
                .map(|p| stage.children(p))
                .unwrap_or_default();
            let moved: Vec<PrimPath> = content
                .iter()
                .filter(|c| c.parent() == parent)
                .cloned()
                .collect();
            let first = moved
                .iter()
                .filter_map(|c| siblings.iter().position(|x| x == c))
                .min()
                .unwrap_or(0);
            let index = match inv.params.get("to").and_then(|v| v.as_str()) {
                Some("front") => 0,
                Some("back") => siblings.len(),
                Some("backward") => first + 1,
                _ => first.saturating_sub(1),
            };
            if all_effects(&moved) {
                cx.invoke_with("effect.reorder", json!({"effects": moved, "index": index}));
            } else {
                cx.invoke_with("content.reorder", json!({"prims": moved, "index": index}));
            }
        }
        ids::ORDER if !s.selected_layers.is_empty() => {
            let all = query::comp_layers(stage, &info.path);
            let first = s
                .selected_layers
                .iter()
                .filter_map(|l| all.iter().position(|x| x == l))
                .min()
                .unwrap_or(0);
            let index = match inv.params.get("to").and_then(|v| v.as_str()) {
                Some("front") => 0,
                Some("back") => all.len(),
                Some("backward") => first + 1,
                _ => first.saturating_sub(1),
            };
            cx.invoke_with(
                "layer.reorder",
                json!({"layers": s.selected_layers, "index": index}),
            );
        }
        ids::BLENDING_MODE if !layers.is_empty() => {
            if let Some(mode) = inv.params.get("mode").and_then(|v| v.as_str()) {
                cx.invoke_with(
                    "layer.set_attr",
                    json!({"layers": layers, "attr": "blend_mode", "value": {"type": "enum", "value": mode}}),
                );
            }
        }
        ids::BLENDING_MODE_STEP if !layers.is_empty() => {
            // Each layer steps from its own mode through AE's menu order.
            let step = inv.params.get("step").and_then(|v| v.as_i64()).unwrap_or(1);
            let modes = bae_model::schema::BLEND_MODES;
            let mut by_mode: Vec<(&str, Vec<PrimPath>)> = Vec::new();
            for l in &layers {
                let current = stage
                    .prim(l)
                    .and_then(|v| query::static_value(&v, "blend_mode"))
                    .and_then(|v| v.as_str().map(str::to_owned))
                    .unwrap_or_else(|| "normal".into());
                let i = modes.iter().position(|m| *m == current).unwrap_or(0) as i64;
                let next = modes[(i + step).rem_euclid(modes.len() as i64) as usize];
                match by_mode.iter_mut().find(|(m, _)| *m == next) {
                    Some((_, ls)) => ls.push(l.clone()),
                    None => by_mode.push((next, vec![l.clone()])),
                }
            }
            for (mode, ls) in by_mode {
                cx.invoke_with(
                    "layer.set_attr",
                    json!({"layers": ls, "attr": "blend_mode", "value": {"type": "enum", "value": mode}}),
                );
            }
        }
        ids::TRACK_MATTE if !layers.is_empty() => {
            // "source": "above" / "below" picks the adjacent layer of each layer.
            let matte = inv
                .params
                .get("matte")
                .and_then(|v| v.as_str())
                .unwrap_or("none");
            let all = query::comp_layers(stage, &info.path);
            let side = inv.params.get("source").and_then(|v| v.as_str());
            for l in &layers {
                let mut p = json!({"layers": [l], "matte": matte});
                let i = all.iter().position(|x| x == l).unwrap_or(0);
                let src = match side {
                    Some("above") => i.checked_sub(1).and_then(|j| all.get(j)),
                    Some("below") => all.get(i + 1),
                    _ => None,
                };
                if let Some(s) = src {
                    p["source"] = json!(s);
                }
                cx.invoke_with("layer.set_track_matte", p);
            }
        }
        ids::LAYER_SWITCH => {
            let Some(attr) = inv.params.get("switch").and_then(|v| v.as_str()) else {
                return true;
            };
            if !SWITCHES.iter().any(|(a, _)| *a == attr) {
                return true;
            }
            // Lock acts on the selected layers even when they are locked;
            // layers without the switch (a camera's 3D) are left alone.
            let targets: Vec<PrimPath> = if attr == "locked" {
                s.selected_layers.clone()
            } else {
                layers.clone()
            }
            .into_iter()
            .filter(|l| crate::timeline::has_switch(stage, l, attr))
            .collect();
            if targets.is_empty() {
                why::say(cx, id, why::NO_SWITCH);
                return true;
            }
            // AE: on for all unless every one is on already.
            let on = !targets.iter().all(|l| switch_on(stage, l, attr));
            set_layer_switch(cx, targets, attr, bae_model::Value::Bool(on));
        }
        ids::UNLOCK_ALL_LAYERS | ids::SHOW_ALL_VIDEO | ids::HIDE_OTHER_VIDEO => {
            let all = query::comp_layers(stage, &info.path);
            let (attr, on, targets): (&str, bool, Vec<PrimPath>) = match id {
                ids::UNLOCK_ALL_LAYERS => (
                    "locked",
                    false,
                    all.into_iter()
                        .filter(|l| switch_on(stage, l, "locked"))
                        .collect(),
                ),
                ids::SHOW_ALL_VIDEO => (
                    "enabled",
                    true,
                    all.into_iter()
                        .filter(|l| !switch_on(stage, l, "enabled"))
                        .collect(),
                ),
                _ => (
                    "enabled",
                    false,
                    all.into_iter()
                        .filter(|l| !layers.contains(l) && switch_on(stage, l, "enabled"))
                        .collect(),
                ),
            };
            if !targets.is_empty() && (id != ids::HIDE_OTHER_VIDEO || !layers.is_empty()) {
                cx.invoke_with(
                    "layer.set_attr",
                    json!({"layers": targets, "attr": attr, "value": {"type": "bool", "value": on}}),
                );
            }
        }
        ids::TIME_REMAP | ids::TIME_REVERSE | ids::FREEZE_FRAME | ids::FREEZE_LAST => {
            // Layers with time to remap: footage with a duration and pre-comps.
            let timed: Vec<PrimPath> = layers
                .iter()
                .filter(|l| {
                    !query::is_locked(stage, l)
                        && matches!(
                            query::layer_kind(stage, l).as_deref(),
                            Some("footage" | "pre_comp" | "audio")
                        )
                        && query::remap_duration(stage, l).is_some()
                })
                .cloned()
                .collect();
            if !timed.is_empty() {
                match id {
                    ids::TIME_REMAP => {
                        // AE toggles: off when every layer has it on.
                        let on = !timed
                            .iter()
                            .all(|l| switch_on(stage, l, "time_remap_enabled"));
                        cx.invoke_with("layer.time_remap", json!({"layers": timed, "enabled": on}));
                    }
                    ids::TIME_REVERSE => {
                        cx.invoke_with("layer.time_reverse", json!({ "layers": timed }));
                    }
                    ids::FREEZE_FRAME => {
                        cx.invoke_with("layer.freeze_frame", json!({"layers": timed, "time": now}));
                    }
                    _ => {
                        cx.invoke_with("layer.freeze_on_last_frame", json!({ "layers": timed }));
                    }
                }
            } else {
                why::say(cx, id, why::NO_TIME);
            }
        }
        ids::TRANSFORM_DIALOG => {
            let kind = inv
                .params
                .get("attr")
                .and_then(|v| v.as_str())
                .and_then(crate::dialogs::TransformKind::from_param);
            if let Some(kind) = kind
                && !layers.is_empty()
            {
                crate::dialogs::transform_value(cx, &info.path, &layers, now, kind, None);
            }
        }
        ids::FLIP_HORIZONTAL
        | ids::FLIP_VERTICAL
        | ids::RESET_TRANSFORM
        | ids::CENTER_ANCHOR
        | ids::CENTER_IN_VIEW
        | ids::FIT_TO_COMP
        | ids::FIT_TO_COMP_WIDTH
        | ids::FIT_TO_COMP_HEIGHT => {
            let edits = transform_edits(stage, &info, now, &layers, id);
            if !edits.is_empty() {
                cx.invoke_with("attr.set_many", json!({ "edits": edits }));
            }
        }
        // Layer ▸ Frame Blending: the selected layers with moving footage (the
        // ones the Timeline shows the switch for), one undo step.
        ids::FRAME_BLENDING => {
            let mode = inv
                .params
                .get("mode")
                .and_then(|v| v.as_str())
                .unwrap_or("off")
                .to_owned();
            let targets = frame_blending_targets(stage, &layers);
            if !targets.is_empty() {
                set_layer_switch(cx, targets, "frame_blending", bae_model::Value::Enum(mode));
            } else {
                why::say(cx, id, why::NO_BLENDING);
            }
        }
        ids::QUALITY => {
            let quality = inv
                .params
                .get("quality")
                .and_then(|v| v.as_str())
                .unwrap_or("best");
            // The recursing shortcuts: every layer of the comp and of the
            // comps nested in it.
            let nested = inv.params.get("nested").and_then(|v| v.as_bool()) == Some(true);
            let pool = if nested {
                layers_with_nested(stage, &info.path)
            } else {
                layers.clone()
            };
            // (One that has it already may show a comp whose layers do not.)
            let inside = crate::prefs::current(cx.resources)
                .bool("composition.switches_affect_nested_comps");
            let targets: Vec<PrimPath> = pool
                .iter()
                .filter(|l| {
                    (quality_of(stage, l) != quality
                        || inside && query::precomp_source(stage, l).is_some())
                        && query::layer_kind(stage, l)
                            .is_some_and(|k| !matches!(k.as_str(), "camera" | "light" | "audio"))
                })
                .cloned()
                .collect();
            if !targets.is_empty() {
                let quality = bae_model::Value::Enum(quality.to_owned());
                set_layer_switch(cx, targets, "quality", quality);
            }
        }
        // Layer ▸ Quality ▸ Bilinear / Bicubic (Alt+B / Alt+Shift+B).
        ids::SAMPLING => {
            let sampling = inv
                .params
                .get("sampling")
                .and_then(|v| v.as_str())
                .unwrap_or("bilinear");
            let targets: Vec<PrimPath> = layers
                .iter()
                .filter(|l| sampling_of(stage, l) != sampling)
                .cloned()
                .collect();
            if !targets.is_empty() {
                cx.invoke_with(
                    "layer.set_attr",
                    json!({"layers": targets, "attr": "sampling", "value": {"type": "enum", "value": sampling}}),
                );
            }
        }
        ids::LABEL => {
            let label = inv
                .params
                .get("label")
                .and_then(|v| v.as_i64())
                .unwrap_or(0)
                .clamp(0, 16);
            if !layers.is_empty() {
                cx.invoke_with(
                    "layer.set_attr",
                    json!({"layers": layers, "attr": "label", "value": {"type": "int", "value": label}}),
                );
            }
        }
        ids::SELECT_LABEL_GROUP => {
            // AE: selects every layer with the label of a selected one.
            let labels: Vec<i64> = layers.iter().map(|l| label_of(stage, l)).collect();
            if !labels.is_empty() {
                let group: Vec<PrimPath> = query::comp_layers(stage, &info.path)
                    .into_iter()
                    .filter(|l| labels.contains(&label_of(stage, l)) && !query::is_locked(stage, l))
                    .collect();
                s.selected_layers = group;
                s.selected_keys.clear();
            }
        }
        // Properties without keyframes: their values (AE).
        ids::COPY
            if keys.is_empty()
                && let props = copy_values(stage, &s.selected_props, now)
                && !props.is_empty() =>
        {
            s.clipboard = Some(KeyClipboard {
                props,
                values: true,
            });
            s.layer_clipboard.clear();
            s.content_clipboard.clear();
            s.expression_clipboard.clear();
        }
        ids::COPY if keys.is_empty() => {
            // Layers: everything they hold, so Paste works after a Cut and in
            // another comp.
            if layers.is_empty() {
                return false;
            }
            s.layer_clipboard = bae_motion::copy_layers(stage, &layers, now);
            s.clipboard = None;
            s.content_clipboard.clear();
            s.expression_clipboard.clear();
        }
        ids::COPY => {
            let Some(first) = keys.first() else {
                return false;
            };
            s.layer_clipboard.clear();
            s.content_clipboard.clear();
            s.expression_clipboard.clear();
            // The selected keys of each layer (the layers in selection
            // order), relative to the earliest key of all (AE 26.2).
            let mut from: Vec<Option<PrimPath>> = Vec::new();
            for k in &keys {
                let l = query::owning_layer(stage, &k.path);
                if !from.contains(&l) {
                    from.push(l);
                }
            }
            from.cold_sort_by_key(|l| {
                l.as_ref()
                    .and_then(|l| s.selected_layers.iter().position(|x| x == l))
                    .unwrap_or(usize::MAX)
            });
            let t0 = keys.iter().map(|k| k.time).min().unwrap_or(first.time);
            let mut props: Vec<CopiedProp> = Vec::new();
            for k in &keys {
                let layer = from
                    .iter()
                    .position(|l| *l == query::owning_layer(stage, &k.path))
                    .unwrap();
                let Some(keyframe) = query::attr_spec(stage, &k.path, &k.attr)
                    .and_then(|spec| spec.keyframes.get(&k.time))
                    .cloned()
                else {
                    continue;
                };
                let Some((_, rel)) = crate::expr::relative_to_layer(stage, &k.path) else {
                    continue;
                };
                let copied = CopiedKey {
                    offset: k.time - t0,
                    keyframe,
                };
                match props
                    .iter_mut()
                    .find(|p| p.layer == layer && p.rel == rel && p.attr == k.attr)
                {
                    Some(p) => p.keys.push(copied),
                    None => props.push(CopiedProp {
                        layer,
                        rel,
                        attr: k.attr.clone(),
                        keys: vec![copied],
                        expression: s
                            .selected_props
                            .iter()
                            .any(|(p, a)| *p == k.path && *a == k.attr)
                            .then(|| {
                                query::attr_spec(stage, &k.path, &k.attr)
                                    .and_then(|spec| spec.expression.clone())
                            })
                            .flatten(),
                    }),
                }
            }
            s.clipboard = (!props.is_empty()).then_some(KeyClipboard {
                props,
                values: false,
            });
        }
        ids::ENABLE_EXPRESSIONS | ids::DISABLE_EXPRESSIONS => {
            let enabled = id == ids::ENABLE_EXPRESSIONS;
            let mut items = Vec::new();
            for l in layers.iter().filter(|l| !query::is_locked(stage, l)) {
                for n in crate::props::revealed(stage, l, &Reveal::Animated) {
                    if let crate::props::Node::Prop { path, attr, .. } = n
                        && let Some(e) =
                            query::attr_spec(stage, &path, &attr).and_then(|s| s.expression.clone())
                        && e.enabled != enabled
                    {
                        items.push(json!({"path": path, "attr": attr, "source": e.source, "enabled": enabled}));
                    }
                }
            }
            if !items.is_empty() {
                cx.invoke_with("attr.set_expressions", json!({"items": items}));
            } else {
                why::say(cx, id, why::NO_EXPRESSION);
            }
        }
        ids::REVEAL_EXPRESSION_ERRORS => {
            // AE: the failing properties of the selected layers (all layers
            // when none is selected), and only them.
            let selected = s.selected_layers.clone();
            let mut by_layer: Vec<(PrimPath, Vec<(PrimPath, String)>)> = Vec::new();
            for e in s.expr_errors.clone() {
                let Some(l) = query::owning_layer(stage, &e.prim) else {
                    continue;
                };
                if !selected.is_empty() && !selected.contains(&l) {
                    continue;
                }
                let prop = (e.prim, e.attr);
                match by_layer.iter_mut().find(|(x, _)| *x == l) {
                    Some((_, props)) => props.push(prop),
                    None => by_layer.push((l, vec![prop])),
                }
            }
            if by_layer.is_empty() {
                why::say(cx, id, why::NO_ERRORS);
            }
            for (l, props) in by_layer {
                s.open_expressions.extend(props.iter().cloned());
                s.reveal.insert(l, Reveal::Props(props));
            }
        }
        ids::CONVERT_EXPRESSION => {
            // Every frame of the layer's span in the comp becomes a keyframe.
            let props: Vec<(PrimPath, String)> = s
                .selected_props
                .iter()
                .filter(|(p, a)| {
                    query::locked_layer_of(stage, p).is_none()
                        && query::attr_spec(stage, p, a)
                            .and_then(|s| s.expression.as_ref())
                            .is_some_and(|e| e.enabled)
                })
                .cloned()
                .collect();
            let mut eval = bae_anim::Evaluator::new();
            let mut items = Vec::new();
            for (path, attr) in props {
                let Some(layer) = query::owning_layer(stage, &path) else {
                    continue;
                };
                let timing = query::layer_timing(stage, &layer);
                let end = timing.out_point.max(timing.in_point).min(info.duration);
                let mut t = timing.in_point.min(timing.out_point).max(Time::ZERO);
                let mut keys = Vec::new();
                while t < end {
                    if let Some(v) = common::current_value(&mut eval, stage, &path, &attr, t) {
                        keys.push(json!({"time": query::to_key_time(stage, &path, t), "value": v}));
                    }
                    t += frame;
                }
                items.push(json!({"path": path, "attr": attr, "keys": keys}));
            }
            // All the properties in one undo step (AE).
            if !items.is_empty() {
                cx.invoke_with("attr.bake_expression", json!({ "items": items }));
            } else {
                why::say(cx, id, why::NO_EXPRESSION);
            }
        }
        // Expressions copied with Copy Expression Only or as property links:
        // onto the selected properties, else the same properties of the
        // selected layers (AE).
        ids::PASTE
            if !s.expression_clipboard.is_empty()
                && (!s.selected_props.is_empty() || !layers.is_empty()) =>
        {
            let items = crate::expr::paste_items(
                stage,
                &s.expression_clipboard,
                &s.selected_props,
                &layers,
            );
            if !items.is_empty() {
                s.info.note = Some((
                    s.selected_layers.clone(),
                    crate::ae_panels::info::expressions_note(true, items.len()),
                ));
                cx.invoke_with("attr.set_expressions", json!({"items": items}));
            } else {
                why::say(cx, id, why::not_taken(stage, &s, id));
            }
        }
        ids::PASTE_AT_TIME if !s.layer_clipboard.is_empty() => {
            let before = query::comp_layers(stage, &info.path);
            let above = before
                .iter()
                .find(|l| s.selected_layers.contains(l))
                .cloned();
            cx.invoke_with(
                "layer.paste",
                json!({"comp": info.path, "layers": s.layer_clipboard, "above": above, "time": now}),
            );
            s.expect(Pending::NewLayers {
                comp: info.path.clone(),
                before,
            });
        }
        ids::PASTE if !s.layer_clipboard.is_empty() => {
            // Above the topmost selected layer, else on top; named like
            // Duplicate; the pasted layers end up selected.
            let before = query::comp_layers(stage, &info.path);
            let above = before
                .iter()
                .find(|l| s.selected_layers.contains(l))
                .cloned();
            cx.invoke_with(
                "layer.paste",
                json!({"comp": info.path, "layers": s.layer_clipboard, "above": above}),
            );
            s.expect(Pending::NewLayers {
                comp: info.path.clone(),
                before,
            });
        }
        ids::PASTE | ids::PASTE_REVERSED => {
            let Some(clip) = s.clipboard.clone() else {
                if id == ids::PASTE_REVERSED {
                    why::say(cx, id, why::NO_KEYS_COPIED);
                }
                return id == ids::PASTE_REVERSED;
            };
            let reversed = id == ids::PASTE_REVERSED;
            let items = key_paste_items(stage, &clip, &s.selected_props, &layers, now);
            if !items.is_empty() {
                let reversed = reversed && !clip.values;
                // AE: the pasted keyframes are selected.
                let span = items
                    .iter()
                    .flat_map(|i| i.keys.iter().map(|k| k.offset))
                    .max()
                    .unwrap_or(Time::ZERO);
                let landing: Vec<KeyRef> = items
                    .iter()
                    .filter(|i| {
                        !clip.values
                            || query::attr_spec(stage, &i.path, &i.attr)
                                .is_some_and(|a| a.is_animated())
                    })
                    .flat_map(|i| {
                        i.keys.iter().map(move |k| {
                            let offset = if reversed { span - k.offset } else { k.offset };
                            KeyRef::new(i.path.clone(), &i.attr, i.time.saturating_add(offset))
                        })
                    })
                    .collect();
                cx.invoke_with(
                    "key.paste_many",
                    json!({"items": items, "reversed": reversed, "values": clip.values}),
                );
                if !landing.is_empty() {
                    s.selected_keys = landing.clone();
                    s.expect(Pending::Keys(landing));
                }
            } else {
                why::say(cx, id, why::not_taken(stage, &s, id));
            }
        }
        // This module's actions are handled even when there is nothing to do
        // (e.g. no keys selected); others go on to their handlers (tools, menus).
        id => return ACTIONS.iter().any(|(a, _)| *a == id),
    }
    true
}

/// Edit ▸ Copy on properties without selected keyframes: the values of the
/// first one's layer's properties at `now` (comp time).
fn copy_values(
    stage: &bae_model::Stage,
    props: &[(PrimPath, String)],
    now: Time,
) -> Vec<CopiedProp> {
    let Some(layer) = props
        .first()
        .and_then(|(p, _)| query::owning_layer(stage, p))
    else {
        return Vec::new();
    };
    let mut eval = bae_anim::Evaluator::new();
    props
        .iter()
        .filter(|(p, _)| query::owning_layer(stage, p).as_ref() == Some(&layer))
        .filter_map(|(path, attr)| {
            let (_, rel) = crate::expr::relative_to_layer(stage, path)?;
            let value = common::current_value(&mut eval, stage, path, attr, now)?;
            Some(CopiedProp {
                layer: 0,
                rel,
                attr: attr.clone(),
                keys: vec![CopiedKey {
                    offset: Time::ZERO,
                    keyframe: bae_model::Keyframe::linear(value),
                }],
                expression: query::attr_spec(stage, path, attr).and_then(|s| s.expression.clone()),
            })
        })
        .collect()
}

/// The `key.paste_many` items of Edit ▸ Paste (AE): one copied property goes
/// onto the selected properties that take its values; otherwise every copied
/// property goes onto the same property of each selected layer. Offset 0
/// lands at `now`.
fn key_paste_items(
    stage: &bae_model::Stage,
    clip: &KeyClipboard,
    selected: &[(PrimPath, String)],
    layers: &[PrimPath],
    now: Time,
) -> Vec<bae_motion::PasteKeysItem> {
    let takes = |path: &PrimPath, attr: &str, prop: &CopiedProp| {
        let Some(view) = stage.prim(path) else {
            return false;
        };
        query::locked_layer_of(stage, path).is_none()
            && bae_model::schema::is_animatable(view.prim_type(), attr)
            && prop.keys.iter().all(|k| {
                bae_model::schema::check_value(path, view.prim_type(), attr, &k.keyframe.value)
                    .is_ok()
            })
    };
    let item = |path: PrimPath, attr: &str, prop: &CopiedProp| bae_motion::PasteKeysItem {
        time: query::to_key_time(stage, &path, now),
        path,
        attr: attr.to_owned(),
        keys: prop.keys.clone(),
        expression: prop.expression.clone(),
    };
    if let [prop] = clip.props.as_slice() {
        let onto: Vec<_> = selected
            .iter()
            .filter(|(p, a)| takes(p, a, prop))
            .map(|(p, a)| item(p.clone(), a, prop))
            .collect();
        if !onto.is_empty() {
            return onto;
        }
    }
    // Keys of several layers pair with the selected layers in order; one
    // layer's go onto every selected layer.
    let several = clip.props.iter().any(|p| p.layer > 0);
    let mut items = Vec::new();
    for (i, layer) in layers.iter().enumerate() {
        for prop in clip.props.iter().filter(|p| !several || p.layer == i) {
            let path = if prop.rel.is_empty() {
                Some(layer.clone())
            } else {
                PrimPath::new(&format!("{layer}/{}", prop.rel)).ok()
            };
            if let Some(path) = path.filter(|p| takes(p, &prop.attr, prop)) {
                items.push(item(path, &prop.attr, prop));
            }
        }
    }
    items
}

/// Whether every prim of `prims` is an effect instance (in a layer's effects).
fn all_effects(prims: &[PrimPath]) -> bool {
    prims
        .iter()
        .all(|p| bae_motion::effect::layer_of_effect(p).is_some())
}

/// The layers of effect instances, first seen first.
fn layers_of(effects: &[PrimPath]) -> Vec<PrimPath> {
    let mut layers = Vec::new();
    for l in effects
        .iter()
        .filter_map(bae_motion::effect::layer_of_effect)
    {
        if !layers.contains(&l) {
            layers.push(l);
        }
    }
    layers
}

/// Chinese strings of this module (keys are the English text, see
/// `bae_ui::i18n`).
pub(crate) const ZH: &[(&str, &str)] = &[
    (
        "Import Adobe Premiere Project...",
        "导入 Adobe Premiere 项目...",
    ),
    ("Import Premiere Sequence...", "导入 Premiere 序列..."),
    (
        "Export Adobe Premiere Project...",
        "导出 Adobe Premiere 项目...",
    ),
    ("Interpret Footage: Main...", "解释素材：主要..."),
    ("Interpret Footage: Proxy...", "解释素材：代理..."),
    // Expression and keyframe commands (AE 26's Chinese menus).
    ("Set Keyframe", "设置关键帧"),
    ("Null Controllers for Path Points", "路径点的空控制器"),
    ("Nulls Following Path Points", "空值跟随路径点"),
    ("Null Tracing Along Path", "沿路径进行空值追踪"),
    ("Null Controllers for Positional Points", "位置点的空控制器"),
    // The undo step of `layer.null_controllers` ($$$/AE/Script/CreateControlNull).
    (
        "Create Control Nulls For Position Points",
        "创建位置点的控件空白",
    ),
    ("Track this Property", "跟踪此属性"),
    ("Select Next Item", "选择下一项"),
    ("Select Previous Item", "选择上一项"),
    ("Extend Selection to Next Item", "扩展选区到下一项"),
    ("Extend Selection to Previous Item", "扩展选区到上一项"),
    ("Expand Selected Item", "展开所选项"),
    ("Collapse Selected Item", "折叠所选项"),
    // $$$/AE/KB/S/RenderQueuePanel/StartRenderQueue, StopRenderQueue.
    ("Start Render", "开始渲染"),
    // $$$/AE/KB/S/*/Text* (the text editing shortcuts).
    (
        "Align Selected Text Left (Horiz) or Top (Vert)",
        "向左对齐所选的文本（水平）或顶端对齐（垂直）",
    ),
    (
        "Align Selected Text Center (Horiz or Vert)",
        "将所选文本居中对齐（水平或垂直）",
    ),
    (
        "Align Selected Text Right (Horiz) or Bottom (Vert)",
        "向右对齐所选的文本（水平）或底端对齐（垂直）",
    ),
    (
        "Justify Paragraph; Left Align Last Line",
        "对齐段落；左对齐最后一行",
    ),
    (
        "Justify Paragraph; Right Align Last Line",
        "对齐段落；右对齐最后一行",
    ),
    (
        "Justify Paragraph; Force Last Line",
        "对齐段落；强制对齐最后一行",
    ),
    (
        "Toggle All Caps for Selected Text",
        "切换所选文本的所有大写形式",
    ),
    (
        "Toggle Small Caps for Selected Text",
        "切换所选文本的小写形式",
    ),
    ("Auto Leading for Selected Text", "所选文本的自动行距"),
    ("Increase Font Size by 2 px", "将字体大小增加 2 个像素"),
    ("Increase Font Size by 10 px", "将字体大小增加 10 个像素"),
    ("Decrease Font Size by 2 px", "将字体大小缩小 2 个像素"),
    ("Decrease Font Size by 10 px", "将字体大小缩小 10 个像素"),
    ("Increase Leading by 2 px", "将行距增加 2 个像素"),
    ("Increase Leading by 10 px", "将行距增加 10 个像素"),
    ("Decrease Leading by 2 px", "将行距缩小 2 个像素"),
    ("Decrease Leading by 10 px", "将行距缩小 10 个像素"),
    ("Increase Baseline Shift by 2 px", "将基线偏移增加 2 个像素"),
    (
        "Increase Baseline Shift by 10 px",
        "将基线偏移增加 10 个像素",
    ),
    ("Decrease Baseline Shift by 2 px", "将基线偏移缩小 2 个像素"),
    (
        "Decrease Baseline Shift by 10 px",
        "将基线偏移缩小 10 个像素",
    ),
    (
        "Increase Kerning or Tracking by 20 px",
        "将字偶距或字间距增加 20 个像素",
    ),
    (
        "Increase Kerning or Tracking by 100 px",
        "将字偶距或字间距增加 100 个像素",
    ),
    (
        "Decrease Kerning or Tracking by 20 units",
        "将字偶距或字间距缩小 20 个单位",
    ),
    (
        "Decrease Kerning or Tracking by 100 units",
        "将字偶距或字间距缩小 100 个单位",
    ),
    ("Reset Tracking of Selected Text", "重置所选文本的字间距"),
    (
        "Reset Horizontal Scale of Selected Text",
        "重置所选文本的水平大小",
    ),
    (
        "Reset Vertical Scale of Selected Text",
        "重置所选文本的垂直比例",
    ),
    ("Toggle Superscript for Selected Text", "切换所选文本的上标"),
    ("Toggle Subscript for Selected Text", "切换所选文本的下标"),
    (
        "Toggle Composer for Selected Paragraphs",
        "切换所选段落的合成器",
    ),
    // $$$/AE/KB/S/Previewing/OpenComp, ViewerTabMenu/CloseAll.
    (
        "Switch Between Composition/Timeline Panels",
        "在合成/时间轴面板之间切换",
    ),
    ("Close All", "全部关闭"),
    // $$$/AE/KB/S/TimelineLayers/OpenSource, Previewing/CancelAllPreviews,
    // TimelineNavigation/CompTimeZoomWorkArea, ProjectPanel/OpenItemWindow.
    (
        "Open Layer Source in Layer Panel",
        "在图层面板中打开图层来源",
    ),
    ("Cancel Preview", "取消预览"),
    ("Zoom to Work Area", "缩放至工作区域"),
    (
        "Open Footage Item in Footage Panel",
        "在素材面板中打开素材项",
    ),
    ("Stop Render", "停止渲染"),
    ("Track Mask", "跟踪蒙版"),
    ("Lift Work Area", "提升工作区域"),
    ("Extract Work Area", "提取工作区域"),
    ("Copy Expression Only", "仅复制表达式"),
    ("Copy with Property Links", "带属性链接复制"),
    ("Copy with Relative Property Links", "带相对属性链接复制"),
    ("Manage Effects...", "管理效果..."),
    ("Browse Presets...", "浏览预设..."),
    ("Save Animation Preset...", "保存动画预设..."),
    ("Apply Animation Preset...", "应用动画预设..."),
    // Layer ▸ Time and switches (AE 26's Chinese).
    ("Enable Time Remapping", "启用时间重映射"),
    ("Time-Reverse Layer", "时间反向图层"),
    ("Freeze Frame", "冻结帧"),
    ("Freeze On Last Frame", "在最后一帧上冻结"),
    ("Guide Layer", "参考线图层"),
    ("Time Stretch...", "时间伸缩..."),
    ("Auto-Orient...", "自动定向..."),
    ("Go to Time...", "转到时间..."),
    ("Project Settings...", "项目设置..."),
    // Variants of motion actions and commands (`actions::variants`, #140): the
    // Keyboard Shortcuts window, Edit > Undo and History name each one.
    ("Back 10 Frames", "后退 10 帧"),
    ("Forward 10 Frames", "前进 10 帧"),
    ("New Solid", "新建纯色"),
    ("New Adjustment Layer", "新建调整图层"),
    ("New Null Object", "新建空对象"),
    ("New Text Layer", "新建文本图层"),
    ("New Camera", "新建摄像机"),
    ("New Light", "新建灯光"),
    ("New Shape Layer", "新建形状图层"),
    ("New Rectangle", "新建矩形"),
    ("New Ellipse", "新建椭圆"),
    // Layer menu actions and their variants (Keyboard Shortcuts, Undo).
    ("Layer Switch", "图层开关"),
    ("Unlock All Layers", "解锁所有图层"),
    ("Show All Video", "显示所有视频"),
    ("Hide Other Video", "隐藏其他视频"),
    ("Quality", "品质"),
    ("Best Quality", "最佳品质"),
    ("Draft Quality", "草图品质"),
    ("Wireframe Quality", "线框品质"),
    ("Sampling", "采样"),
    (
        "Set Layer Sampling Quality to Bilinear",
        "将图层采样质量设为双线性",
    ),
    (
        "Set Layer Sampling Quality to Bicubic",
        "将图层采样质量设为双三次",
    ),
    ("Show Position", "显示位置"),
    ("Show Effects", "显示效果"),
    ("Add Effects to Shown Properties", "将效果添加到显示的属性"),
    ("Add Position to Shown Properties", "将位置添加到显示的属性"),
    ("Position: Add or Remove Keyframe", "位置：添加或移除关键帧"),
    (
        "Add and Reveal a New Position Keyframe",
        "添加并显示新的位置关键帧",
    ),
    (
        "Add and Reveal a New Anchor Point Keyframe",
        "添加并显示新的锚点关键帧",
    ),
    (
        "Add and Reveal a New Scale Keyframe",
        "添加并显示新的缩放关键帧",
    ),
    (
        "Add and Reveal a New Rotation Keyframe",
        "添加并显示新的旋转关键帧",
    ),
    (
        "Add and Reveal a New Opacity Keyframe",
        "添加并显示新的不透明度关键帧",
    ),
    (
        "Add and Reveal a New Audio Levels Keyframe",
        "添加并显示新的音频级别关键帧",
    ),
    (
        "Add and Reveal a New Mask Shape Keyframe",
        "添加并显示新的蒙版形状关键帧",
    ),
    (
        "Add and Reveal a New Mask Feather Keyframe",
        "添加并显示新的蒙版羽化关键帧",
    ),
    ("Show Scale", "显示缩放"),
    ("Add Scale to Shown Properties", "将缩放添加到显示的属性"),
    ("Scale: Add or Remove Keyframe", "缩放：添加或移除关键帧"),
    ("Show Rotation", "显示旋转"),
    ("Add Rotation to Shown Properties", "将旋转添加到显示的属性"),
    ("Rotation: Add or Remove Keyframe", "旋转：添加或移除关键帧"),
    ("Show Opacity", "显示不透明度"),
    (
        "Add Opacity to Shown Properties",
        "将不透明度添加到显示的属性",
    ),
    (
        "Opacity: Add or Remove Keyframe",
        "不透明度：添加或移除关键帧",
    ),
    ("Show Anchor Point", "显示锚点"),
    (
        "Add Anchor Point to Shown Properties",
        "将锚点添加到显示的属性",
    ),
    (
        "Anchor Point: Add or Remove Keyframe",
        "锚点：添加或移除关键帧",
    ),
    // Edit / layer commands
    ("Duplicate", "重复"),
    ("Split Layer", "拆分图层"),
    ("Select All", "全选"),
    ("Deselect All", "全部取消选择"),
    ("Copy", "复制"),
    ("Paste", "粘贴"),
    // Layer > Arrange: AE 26 and the usual Chinese UI wording (docs/glossary.md).
    ("Bring Layer Forward", "前移一层"),
    ("Send Layer Backward", "后移一层"),
    ("Bring Layer to Front", "置于顶层"),
    ("Send Layer to Back", "置于底层"),
    ("Trim Layer In Point", "修剪图层入点至当前时间"),
    ("Trim Layer Out Point", "修剪图层出点至当前时间"),
    ("Move In Point to Current Time", "在当前时间设置图层入点"),
    ("Move Out Point to Current Time", "在当前时间设置图层出点"),
    ("Set Work Area Start", "将工作区域开头设置为当前时间"),
    ("Set Work Area End", "将工作区域结尾设置为当前时间"),
    ("Trim Comp to Work Area", "将合成裁剪到工作区"),
    // Layer > Transform (AE 26's Chinese menu).
    ("Flip Horizontal", "水平翻转"),
    ("Flip Vertical", "垂直翻转"),
    ("Center In View", "视点居中"),
    ("Fit to Comp", "适合复合"),
    ("Fit to Comp Width", "适合复合宽度"),
    ("Fit to Comp Height", "适合复合高度"),
    ("Find", "查找"),
    ("Open Layer", "打开图层"),
    ("Open Layer Source", "打开图层源"),
    ("Add Footage to Comp", "将素材添加到合成"),
    ("Edit Original...", "编辑原稿..."),
    ("Replace Footage: Solid...", "替换素材：纯色..."),
    ("Replace Footage: Placeholder...", "替换素材：占位符..."),
    ("Set Proxy: File...", "设置代理：文件..."),
    ("Set Proxy: None", "设置代理：无"),
    ("AE Script (.jsx)...", "AE 脚本 (.jsx)..."),
    ("Export AE Script", "导出 AE 脚本"),
    ("AE Script", "AE 脚本"),
    ("Lottie (.json)...", "Lottie 动画 (.json)..."),
    ("Export Lottie", "导出 Lottie"),
    ("Frame as PDF (.pdf)...", "当前帧为 PDF (.pdf)..."),
    ("Frame as SVG (.svg)...", "当前帧为 SVG (.svg)..."),
    ("Lottie", "Lottie"),
    ("The project has no composition.", "项目中没有合成。"),
    (
        "{n} items have no place in Lottie and were left out:",
        "{n} 项在 Lottie 中没有对应，已略去：",
    ),
    (
        "Could not write {path}: {error}",
        "无法写入 {path}：{error}",
    ),
    (
        "{n} items have no place in After Effects and were left out:",
        "{n} 项在 After Effects 中没有对应，已略去：",
    ),
    (
        "Paint strokes: AE scripts cannot draw them; save as an AE project instead",
        "绘画笔触：AE 脚本画不了，请改用另存为 AE 项目",
    ),
    ("Create Proxy: Still...", "创建代理：静止图像..."),
    ("Create Proxy: Movie...", "创建代理：影片..."),
    ("Set Proxy File", "设置代理文件"),
    (
        "The proxy file is missing; the original is used.",
        "代理文件丢失，已改用原素材。",
    ),
    // Model commands (Undo, History).
    ("Set Proxy", "设置代理"),
    ("Use Proxy", "使用代理"),
    ("Reveal Layer Source in Project", "在项目中显示图层源"),
    (
        "Reveal Layer in Project Flowchart",
        "在项目流程图中显示图层",
    ),
    ("Remember Interpretation", "记住解释"),
    ("Apply Interpretation", "应用解释"),
    // AE 2026 zh_CN menus.
    ("Crop Comp to Region of Interest", "裁剪合成到目标区域"),
    (
        "Crop Comp to Selected Layer(s) Bounds",
        "裁切合成至选定图层边界",
    ),
    (
        "Link Focus Distance to Point of Interest",
        "将焦距链接到目标点",
    ),
    ("Link Focus Distance to Layer", "将焦距链接到图层"),
    ("Set Focus Distance to Layer", "将焦距设置为图层"),
    ("Create Orbit Null", "创建空轨道"),
    ("Create Stereo 3D Rig", "创建立体 3D 设备"),
    ("Set Poster Time", "设置海报时间"),
    ("Hide Locked Masks", "隐藏锁定的蒙版"),
    ("Feather Falloff", "羽化衰减"),
    ("Mask Motion Blur", "蒙版运动模糊"),
    ("Create VR Environment...", "创建 VR 环境..."),
    ("Extract Cubemap...", "提取立方图…"),
    ("Scene Edit Detection...", "场景编辑检测..."),
    // $$$/AE/Script/EffectInstance3D/…
    ("Create 3D Layer Instance", "创建 3D 图层实例"),
    (
        "Replace Selected Layers with Selected Project Item",
        "将所选图层取代为所选项目项",
    ),
    ("Show Flowchart for Project", "显示项目的流程图"),
    ("Keyboard Shortcuts...", "键盘快捷键..."),
    ("Provide Feedback...", "提供反馈..."),
    ("Report a Problem...", "报告问题..."),
    (
        PROBLEM_REPORT,
        "**BAE**：{version}
**系统**：{system}
**显卡**：{gpu}

**怎么做会出问题**


**应该是什么样**


**日志和截图拖到这里**
（首选项 ▸ 关于 ▸ 打开日志文件夹，拖最新的那个。日志里有文件夹的路径，介意的话先看一眼。）

",
    ),
    ("BAE In-App Tutorials...", "BAE 应用内教程..."),
    ("BAE Online Tutorials...", "BAE 在线教程..."),
    ("Scripting Help...", "脚本帮助..."),
    ("Expression Reference...", "表达式引用..."),
    ("Effect Reference...", "效果参考..."),
    ("Animation Presets...", "动画预设..."),
    ("Online User Forums...", "联机用户论坛..."),
    ("Delete Without Confirmation", "删除而没有确认"),
    // The undo name of `layer.replace_source`.
    ("Replace Layer Source", "替换图层源"),
    (
        "Switch Between Current and Last Accessed Composition",
        "在当前和上次访问的合成之间切换",
    ),
    ("Error: No composition selected.", "错误 - 未选择合成。"),
    // $$$/AE/KB/S/General/…Quality…
    (
        "Set Layer Quality to Best for Focused Comp and Precomps Nested Within it",
        "将“图层质量”设置为“最佳”，以便对嵌套在其中的焦点合成和预合成进行处理",
    ),
    (
        "Set Layer Quality to Draft for Focused Comp and Precomps Nested Within it",
        "将“图层质量”设置为“草稿”，以便对嵌套在其中的焦点合成和预合成进行处理",
    ),
    (
        "Set Layer Quality to Wireframe for All Layers in a Comp",
        "将合成中所有图层的“图层质量”设置为“线框”",
    ),
    // $$$/AE/KB/S/General/…
    ("Switch to Next Item in Viewer", "切换到查看器中的下一项"),
    (
        "Switch to Previous Item in Viewer",
        "切换到查看器中的上一项",
    ),
    (
        "Toggle Casts Shadows for Selected 3D Layers",
        "切换投射所选 3D 图层的阴影",
    ),
    ("Error: No layers selected.", "错误 - 未选择图层。"),
    (
        "Error: Please select a 3D layer to copy.",
        "错误 - 请选择要复制的 3D 图层。",
    ),
    (
        "Error: Cameras and Lights are not supported.",
        "错误 - 不支持相机和灯光。",
    ),
    ("Save Current Preview...", "保存当前预览..."),
    ("Pre-render...", "预渲染..."),
    ("Audio", "音频"),
    // $$$/AE/KB/S/Previewing/PreviewAudio…
    ("Audio Preview (Here Forward)", "音频预览（从当前处开始）"),
    ("Audio Preview (Work Area)", "音频预览（工作区域）"),
    (
        "Save Current Preview (Shift + Numpad 0)",
        "保存当前预览（Shift + 数字小键盘 0）",
    ),
    (
        "Create Environment Light Background Layer",
        "创建环境光背景图层",
    ),
    // AE's Create 3D Environment Layer script alerts.
    ("Error: Please select a composition.", "错误: 请选择合成。"),
    (
        "Error: Please select one Environment light.",
        "错误 - 请选择一种环境光。",
    ),
    (
        "Error: Please select an Environment light.",
        "错误 - 请选择环境光。",
    ),
    (
        "Error: Environment light set to Default. Please choose a light source to create a background layer.",
        "错误 - 环境光被设置为默认。请选择光源以创建背景图层。",
    ),
    ("Control Light with Camera", "使用摄像机控制光线"),
    ("Create Cameras from 3D Model", "基于 3D 模型生成摄像机"),
    ("Create Lights from 3D Model", "从 3D 模型创建光线"),
    ("3D Shape", "3D 形状"),
    ("Enable Logging", "启用日志记录"),
    // File ▸ Dependencies (AE 2026 zh_CN: menu items and their alerts).
    ("Remove Unused Footage", "删除未用过的素材"),
    ("Find Missing Footage", "查找缺失的素材"),
    ("Purge", "清理"),
    ("Purge All Memory & Disk Cache", "清理所有内存与磁盘缓存"),
    ("Purge All Memory", "清理所有内存"),
    ("Purge All Disk Cache", "清理所有磁盘缓存"),
    ("Purge Undo", "清理撤消"),
    ("Purge Image Cache Memory", "清理图像缓存内存"),
    ("Find Missing Effects", "查找缺失的效果"),
    ("Find Missing Fonts", "查找缺失的字体"),
    ("Missing Effects", "缺失效果"),
    ("Missing Fonts", "缺失字体"),
    ("Missing Footage", "缺失素材"),
    ("System Compatibility Report...", "系统兼容性报告..."),
    ("System Compatibility Report", "系统兼容性报告"),
    ("No conflicts to report.", "无任何冲突要报告。"),
    ("System Components:", "系统组件:"),
    ("Operating System", "操作系统"),
    ("Consolidate All Footage", "整合所有素材"),
    ("Reduce Project", "减少项目"),
    (
        "{n} footage or folder items removed.",
        "{n} 个素材或文件夹项目已移除。",
    ),
    (
        "{n} footage or folder items consolidated.",
        "{n} 个素材或文件夹项目已整合。",
    ),
    (
        "Reduce Project removes all items from the project that are not used directly or indirectly by the selected items. Select one or more items before using this command.",
        "“减少项目”会从项目中删除所选项没有直接或间接使用的所有项。请在使用此命令之前选择一个或多个项。",
    ),
    (
        "All project items are used directly or indirectly by the selected items. No items were removed.",
        "所有项目项都由所选项直接或间接使用。没有删除任何项。",
    ),
    (
        "Removed one item not used by the selection. You can undo this if you like.\nWarning: items referenced only by expressions are not kept.",
        "已删除所选项没有使用的一项。如果您愿意，可以撤消。\n警告: 不保留仅由表达式引用的项。",
    ),
    (
        "Removed {n} items not used by the selection. You can undo this if you like.\nWarning: items referenced only by expressions are not kept.",
        "已删除所选项没有使用的 {n} 项。如果您愿意，可以撤消。\n警告: 不保留仅由表达式引用的项。",
    ),
    ("Reveal Logging File", "显示日志记录文件"),
];

/// Registers this module's Chinese strings (`MotionUiModule::build`).
pub(crate) fn register(_app: &mut bae_app::AppBuilder) {
    bae_ui::i18n::register(ZH);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bindings_parse_and_do_not_conflict_with_the_shell() {
        let ext = bindings();
        let base = bae_ui::presets::ae_keymap();
        let mut all = base.bindings.clone();
        all.extend(ext.bindings.iter().cloned());
        let km = bae_ui::Keymap::new("test", all);
        assert!(km.conflicts().is_empty(), "{:?}", km.conflicts());
    }
}
