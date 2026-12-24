//! Tools of the Motion workspace (AE-UI-300): the current tool, tool groups with
//! flyouts, tool shortcuts (tap to switch, repeat to cycle a group, hold to switch
//! only while the key is down), and the options of the shape, pen, type and other
//! tools shown right of the tool buttons (AE-UI-100).
//!
//! The state is an app resource, [`SharedTools`], that the toolbar
//! ([`toolbar::AeToolbar`], registered with the shell as the `ae` keymap's
//! [`bae_ui::Toolbar`]) changes and the viewer and other panels read. Like AE's
//! (`app.project.toolType`), it is application state: saved with the workbench
//! state, not in the project.

pub(crate) mod cursor;
pub mod toolbar;

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use bae_model::gradient::GradientColors;
use bae_ui::icons::Icon;
use bae_ui::{ActionHandler, Binding, Invocation, KeymapBindings, PanelContext};
use serde::{Deserialize, Serialize};

/// Every tool of the AE 26 toolbar.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Tool {
    Selection,
    Hand,
    Zoom,
    OrbitCursor,
    OrbitScene,
    OrbitPoi,
    PanCursor,
    PanPoi,
    DollyCursor,
    DollyTo,
    DollyPoi,
    Rotation,
    PanBehind,
    Rectangle,
    RoundedRectangle,
    Ellipse,
    Polygon,
    Star,
    Cube,
    Sphere,
    Plane,
    Torus,
    Cylinder,
    Cone,
    Pen,
    AddVertex,
    DeleteVertex,
    ConvertVertex,
    MaskFeather,
    TypeHorizontal,
    TypeVertical,
    Brush,
    CloneStamp,
    Eraser,
    RotoBrush,
    QuickSelection,
    SelectionBrush,
    RefineEdge,
    PuppetPosition,
    PuppetStarch,
    PuppetBend,
    PuppetAdvanced,
    PuppetOverlap,
}

/// A toolbar button: one tool or a group of tools sharing a button with a flyout.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Group {
    Selection,
    Hand,
    Zoom,
    Orbit,
    Pan,
    Dolly,
    Rotation,
    PanBehind,
    Shape,
    Mesh,
    Pen,
    Type,
    Brush,
    CloneStamp,
    Eraser,
    Roto,
    Puppet,
}

impl Group {
    /// Toolbar order, left to right (after the Home button).
    pub const ALL: [Group; 17] = [
        Group::Selection,
        Group::Hand,
        Group::Zoom,
        Group::Orbit,
        Group::Pan,
        Group::Dolly,
        Group::Rotation,
        Group::PanBehind,
        Group::Shape,
        Group::Mesh,
        Group::Pen,
        Group::Type,
        Group::Brush,
        Group::CloneStamp,
        Group::Eraser,
        Group::Roto,
        Group::Puppet,
    ];

    /// Members in flyout order; the first is the default.
    pub fn members(self) -> &'static [Tool] {
        use Tool::*;
        match self {
            Group::Selection => &[Selection],
            Group::Hand => &[Hand],
            Group::Zoom => &[Zoom],
            Group::Orbit => &[OrbitCursor, OrbitScene, OrbitPoi],
            Group::Pan => &[PanCursor, PanPoi],
            Group::Dolly => &[DollyCursor, DollyTo, DollyPoi],
            Group::Rotation => &[Rotation],
            Group::PanBehind => &[PanBehind],
            Group::Shape => &[Rectangle, RoundedRectangle, Ellipse, Polygon, Star],
            Group::Mesh => &[Cube, Sphere, Plane, Torus, Cylinder, Cone],
            Group::Pen => &[Pen, AddVertex, DeleteVertex, ConvertVertex, MaskFeather],
            Group::Type => &[TypeHorizontal, TypeVertical],
            Group::Brush => &[Brush],
            Group::CloneStamp => &[CloneStamp],
            Group::Eraser => &[Eraser],
            Group::Roto => &[RotoBrush, QuickSelection, SelectionBrush, RefineEdge],
            Group::Puppet => &[
                PuppetPosition,
                PuppetStarch,
                PuppetBend,
                PuppetAdvanced,
                PuppetOverlap,
            ],
        }
    }

    /// Members a repeated shortcut cycles through (AE: G cycles Pen and Mask
    /// Feather only; the vertex tools come from the flyout or modifiers).
    fn cycle(self) -> &'static [Tool] {
        match self {
            Group::Pen => &[Tool::Pen, Tool::MaskFeather],
            g => g.members(),
        }
    }
}

impl Tool {
    pub(crate) fn is_layer_paint(self) -> bool {
        matches!(
            self,
            Self::Brush
                | Self::CloneStamp
                | Self::Eraser
                | Self::RotoBrush
                | Self::QuickSelection
                | Self::SelectionBrush
                | Self::RefineEdge
        )
    }

    pub fn group(self) -> Group {
        Group::ALL
            .into_iter()
            .find(|g| g.members().contains(&self))
            .unwrap_or(Group::Selection)
    }

    /// English name (translated with `tr`), as in AE's tooltips.
    pub fn name(self) -> &'static str {
        use Tool::*;
        match self {
            Selection => "Selection Tool",
            Hand => "Hand Tool",
            Zoom => "Zoom Tool",
            OrbitCursor => "Orbit Around Cursor Tool",
            OrbitScene => "Orbit Around Scene Tool",
            OrbitPoi => "Orbit Around Camera POI Tool",
            PanCursor => "Pan Under Cursor Tool",
            PanPoi => "Pan Camera POI Tool",
            DollyCursor => "Dolly Towards Cursor Tool",
            DollyTo => "Dolly to Cursor Tool",
            DollyPoi => "Dolly to Camera POI Tool",
            Rotation => "Rotation Tool",
            PanBehind => "Pan Behind (Anchor Point) Tool",
            Rectangle => "Rectangle Tool",
            RoundedRectangle => "Rounded Rectangle Tool",
            Ellipse => "Ellipse Tool",
            Polygon => "Polygon Tool",
            Star => "Star Tool",
            Cube => "Cube Tool",
            Sphere => "Sphere Tool",
            Plane => "Plane Tool",
            Torus => "Torus Tool",
            Cylinder => "Cylinder Tool",
            Cone => "Cone Tool",
            Pen => "Pen Tool",
            AddVertex => "Add Vertex Tool",
            DeleteVertex => "Delete Vertex Tool",
            ConvertVertex => "Convert Vertex Tool",
            MaskFeather => "Mask Feather Tool",
            TypeHorizontal => "Horizontal Type Tool",
            TypeVertical => "Vertical Type Tool",
            Brush => "Brush Tool",
            CloneStamp => "Clone Stamp Tool",
            Eraser => "Eraser Tool",
            RotoBrush => "Object Matte Tool",
            QuickSelection => "Quick Selection Tool",
            SelectionBrush => "Selection Brush Tool",
            RefineEdge => "Refine Edge Tool",
            PuppetPosition => "Puppet Position Pin Tool",
            PuppetStarch => "Puppet Starch Pin Tool",
            PuppetBend => "Puppet Bend Pin Tool",
            PuppetAdvanced => "Puppet Advanced Pin Tool",
            PuppetOverlap => "Puppet Overlap Pin Tool",
        }
    }

    pub fn icon(self) -> Icon {
        use Tool::*;
        match self {
            Selection => Icon::Selection,
            Hand => Icon::Hand,
            Zoom => Icon::Zoom,
            OrbitCursor | OrbitScene | OrbitPoi => Icon::Orbit,
            PanCursor | PanPoi => Icon::PanCamera,
            DollyCursor | DollyTo | DollyPoi => Icon::Dolly,
            Rotation => Icon::Rotate,
            PanBehind => Icon::PanBehind,
            Rectangle => Icon::Rectangle,
            RoundedRectangle => Icon::RoundedRectangle,
            Ellipse => Icon::Ellipse,
            Polygon => Icon::Polygon,
            Star => Icon::StarTool,
            Cube => Icon::Extrude,
            Sphere => Icon::Sphere,
            Plane => Icon::Plane,
            Torus => Icon::Torus,
            Cylinder => Icon::Cylinder,
            Cone => Icon::Cone,
            Pen => Icon::Pen,
            AddVertex => Icon::PenAdd,
            DeleteVertex => Icon::PenDelete,
            ConvertVertex => Icon::PenConvert,
            MaskFeather => Icon::MaskFeather,
            TypeHorizontal => Icon::Type,
            TypeVertical => Icon::TypeVertical,
            Brush => Icon::Brush,
            CloneStamp => Icon::CloneStamp,
            Eraser => Icon::Eraser,
            RotoBrush => Icon::RotoBrush,
            QuickSelection => Icon::QuickSelection,
            SelectionBrush => Icon::SelectionBrush,
            RefineEdge => Icon::RefineEdge,
            PuppetPosition => Icon::Puppet,
            PuppetStarch => Icon::PuppetStarch,
            PuppetBend => Icon::PuppetBend,
            PuppetAdvanced => Icon::PuppetAdvanced,
            PuppetOverlap => Icon::PuppetOverlap,
        }
    }

    /// Rectangle, Rounded Rectangle, Ellipse, Polygon, Star.
    pub fn is_shape(self) -> bool {
        self.group() == Group::Shape
    }

    /// Pen, Add / Delete / Convert Vertex, Mask Feather.
    pub fn is_pen(self) -> bool {
        self.group() == Group::Pen
    }

    pub fn is_type(self) -> bool {
        self.group() == Group::Type
    }

    pub fn is_camera(self) -> bool {
        matches!(self.group(), Group::Orbit | Group::Pan | Group::Dolly)
    }
}

/// What a tool shortcut does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Shortcut {
    /// Activate this tool.
    Tool(Tool),
    /// Activate the group's last used tool; pressed again while a member is
    /// active, go to the next member (`cycle`) or stay (`!cycle`).
    Group { group: Group, cycle: bool },
    /// Ctrl/Cmd+B: Brush → Clone Stamp → Eraser.
    Paint,
    /// C: the Orbit → Pan → Dolly camera groups (each with its last used tool).
    Camera,
}

/// Tool action ids (`motion.tool.*`, the AE `CEggAppTool` context).
pub mod ids {
    pub const SELECTION: &str = "motion.tool.selection";
    pub const HAND: &str = "motion.tool.hand";
    pub const ZOOM: &str = "motion.tool.zoom";
    pub const ROTATION: &str = "motion.tool.rotation";
    pub const PAN_BEHIND: &str = "motion.tool.pan_behind";
    pub const SHAPE: &str = "motion.tool.shape";
    pub const SHAPE_CYCLE: &str = "motion.tool.shape_cycle";
    pub const PEN: &str = "motion.tool.pen";
    pub const PEN_CYCLE: &str = "motion.tool.pen_cycle";
    pub const TYPE: &str = "motion.tool.type";
    pub const PAINT: &str = "motion.tool.paint";
    pub const PUPPET: &str = "motion.tool.puppet";
    pub const ROTO_BRUSH: &str = "motion.tool.roto_brush";
    pub const CAMERA: &str = "motion.tool.camera";
    pub const CAMERA_CYCLE: &str = "motion.tool.camera_cycle";
    pub const CAMERA_ORBIT: &str = "motion.tool.camera_orbit";
    pub const CAMERA_ORBIT_CYCLE: &str = "motion.tool.camera_orbit_cycle";
    pub const CAMERA_PAN: &str = "motion.tool.camera_pan";
    pub const CAMERA_PAN_CYCLE: &str = "motion.tool.camera_pan_cycle";
    pub const CAMERA_DOLLY: &str = "motion.tool.camera_dolly";
    pub const CAMERA_DOLLY_CYCLE: &str = "motion.tool.camera_dolly_cycle";
    pub const PARAMETRIC_MESH: &str = "motion.tool.parametric_mesh";
    /// Arrow keys: nudge the selected layers (or mask vertices) by `{dx, dy}`
    /// screen pixels at the viewer's magnification (AE `NudgeUp` …, id from the
    /// command catalog).
    pub const NUDGE: &str = "motion.layer.nudge_position";
    /// View > Resolution ▸ Full / Half / Third / Quarter (`{factor}`): the active
    /// comp's resolution (Cmd/Ctrl+J, Cmd/Ctrl+Shift+J, Cmd/Ctrl+Alt+Shift+J).
    pub const RESOLUTION: &str = "motion.view.resolution";
    /// Layer > Mask and Shape Path > Free Transform Points (catalog id).
    pub const FREE_TRANSFORM: &str = "motion.layer.free_transform_points";
    /// View > Split with New Locked Viewer (Cmd/Ctrl+Alt+Shift+N).
    pub const SPLIT_LOCKED: &str = "motion.view.split_with_new_locked_viewer";
    /// New Viewer (Opt/Alt+Shift+N in a viewer).
    pub const NEW_VIEWER: &str = "motion.view.new_viewer";
}

/// `(action id, English title, default chord, what it does)`; chords from AE 26's
/// default shortcuts (`docs/reference/ae/shortcuts.json`, `CEggAppTool`).
const SHORTCUTS: &[(&str, &str, &str, Shortcut)] = &[
    (
        ids::SELECTION,
        "Selection Tool",
        "V",
        Shortcut::Tool(Tool::Selection),
    ),
    (ids::HAND, "Hand Tool", "H", Shortcut::Tool(Tool::Hand)),
    (ids::ZOOM, "Zoom Tool", "Z", Shortcut::Tool(Tool::Zoom)),
    (
        ids::ROTATION,
        "Rotation Tool",
        "W",
        Shortcut::Tool(Tool::Rotation),
    ),
    (
        ids::PAN_BEHIND,
        "Pan Behind (Anchor Point) Tool",
        "Y",
        Shortcut::Tool(Tool::PanBehind),
    ),
    (
        ids::SHAPE,
        "Shape Tools",
        "Q",
        Shortcut::Group {
            group: Group::Shape,
            cycle: true,
        },
    ),
    (
        ids::SHAPE_CYCLE,
        "Cycle Shape Tools",
        "Shift+Q",
        Shortcut::Group {
            group: Group::Shape,
            cycle: true,
        },
    ),
    (
        ids::PEN,
        "Pen Tool",
        "G",
        Shortcut::Group {
            group: Group::Pen,
            cycle: true,
        },
    ),
    (
        ids::PEN_CYCLE,
        "Cycle Pen Tools",
        "Shift+G",
        Shortcut::Group {
            group: Group::Pen,
            cycle: true,
        },
    ),
    (
        ids::TYPE,
        "Type Tools",
        "Cmd+T",
        Shortcut::Group {
            group: Group::Type,
            cycle: true,
        },
    ),
    (
        ids::PAINT,
        "Brush, Clone Stamp and Eraser Tools",
        "Cmd+B",
        Shortcut::Paint,
    ),
    (
        ids::PUPPET,
        "Puppet Tools",
        "Cmd+P",
        Shortcut::Group {
            group: Group::Puppet,
            cycle: true,
        },
    ),
    (
        ids::ROTO_BRUSH,
        // AE 26's shortcut name for Alt+W (KB/S/Tools/ToolRotoBrush).
        "Object Matte",
        "Alt+W",
        Shortcut::Group {
            group: Group::Roto,
            cycle: true,
        },
    ),
    (ids::CAMERA, "Camera Tools", "C", Shortcut::Camera),
    (
        ids::CAMERA_CYCLE,
        "Cycle Camera Tools",
        "Shift+C",
        Shortcut::Camera,
    ),
    (
        ids::CAMERA_ORBIT,
        "Orbit Camera Tools",
        "1",
        Shortcut::Group {
            group: Group::Orbit,
            cycle: false,
        },
    ),
    (
        ids::CAMERA_ORBIT_CYCLE,
        "Cycle Orbit Camera Tools",
        "Shift+1",
        Shortcut::Group {
            group: Group::Orbit,
            cycle: true,
        },
    ),
    (
        ids::CAMERA_PAN,
        "Pan Camera Tools",
        "2",
        Shortcut::Group {
            group: Group::Pan,
            cycle: false,
        },
    ),
    (
        ids::CAMERA_PAN_CYCLE,
        "Cycle Pan Camera Tools",
        "Shift+2",
        Shortcut::Group {
            group: Group::Pan,
            cycle: true,
        },
    ),
    (
        ids::CAMERA_DOLLY,
        "Dolly Camera Tools",
        "3",
        Shortcut::Group {
            group: Group::Dolly,
            cycle: false,
        },
    ),
    (
        ids::CAMERA_DOLLY_CYCLE,
        "Cycle Dolly Camera Tools",
        "Shift+3",
        Shortcut::Group {
            group: Group::Dolly,
            cycle: true,
        },
    ),
    (
        ids::PARAMETRIC_MESH,
        "3D Parametric Mesh Tools",
        "Shift+D",
        Shortcut::Group {
            group: Group::Mesh,
            cycle: true,
        },
    ),
];

/// Arrow-key nudges: `(chord, dx, dy, English title)` (AE `CCompCompCmd`
/// `NudgeUp` … `NudgeRightMore`: 1 pixel at the current magnification, Shift 10).
const NUDGES: &[(&str, i32, i32, &str)] = &[
    ("ArrowUp", 0, -1, "Nudge Up"),
    ("ArrowDown", 0, 1, "Nudge Down"),
    ("ArrowLeft", -1, 0, "Nudge Left"),
    ("ArrowRight", 1, 0, "Nudge Right"),
    ("Shift+ArrowUp", 0, -10, "Nudge Up 10 Pixels"),
    ("Shift+ArrowDown", 0, 10, "Nudge Down 10 Pixels"),
    ("Shift+ArrowLeft", -10, 0, "Nudge Left 10 Pixels"),
    ("Shift+ArrowRight", 10, 0, "Nudge Right 10 Pixels"),
];

fn nudge_params(dx: i32, dy: i32) -> serde_json::Value {
    serde_json::json!({ "dx": dx, "dy": dy })
}

/// View > Split with New Locked Viewer: a new Composition viewer locked to
/// the active comp, to the right of the focused viewer (else the main one).
fn split_with_locked_viewer(cx: &mut PanelContext<'_>) {
    let session = crate::common::session(cx.resources);
    let Some(comp) = session.lock().active_comp.clone() else {
        return;
    };
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_micros();
    let id = format!("composition:locked-{stamp}");
    session.lock().viewer_pins.insert(id.clone(), comp);
    let beside = cx
        .focused_panel
        .filter(|p| p.kind() == "composition")
        .cloned()
        .unwrap_or_else(|| bae_ui::PanelId::new("composition"));
    cx.split_open(id, beside);
}

/// New Viewer (Opt/Alt+Shift+N, AE's ViewerPanel shortcut): another
/// Composition viewer as a tab beside the viewer. As with Split with New
/// Locked Viewer the two get opposite lock states: the viewer keeps its comp
/// (locked), the new one follows the active comp.
fn new_viewer(cx: &mut PanelContext<'_>) {
    let session = crate::common::session(cx.resources);
    let Some(comp) = session.lock().active_comp.clone() else {
        return;
    };
    let current = cx
        .focused_panel
        .filter(|p| p.kind() == "composition")
        .cloned()
        .unwrap_or_else(|| bae_ui::PanelId::new("composition"));
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_micros();
    session
        .lock()
        .viewer_pins
        .insert(current.as_str().to_owned(), comp);
    cx.open_panel(format!("composition:viewer-{stamp}"));
}

/// Whether a mask or shape path is selected: vertices in the Composition
/// viewer, or its path property in the Timeline.
fn path_selected(cx: &PanelContext<'_>) -> bool {
    let session = crate::common::session(cx.resources);
    let s = session.lock();
    s.vertex_path.is_some()
        || s.selected_props.iter().any(|(p, attr)| {
            attr == "path"
                && cx.stage.prim(p).is_some_and(|v| {
                    v.is_a(&bae_model::PrimType::MASK) || v.is_a(&bae_model::PrimType::PATH)
                })
        })
}

/// `(id, English title)` of the tool actions, for the shortcut editor.
pub fn actions() -> impl Iterator<Item = (&'static str, &'static str)> {
    SHORTCUTS
        .iter()
        .map(|(id, title, ..)| (*id, *title))
        .chain([
            (ids::NUDGE, "Nudge Layer Position"),
            (ids::RESOLUTION, "Resolution"),
            (ids::FREE_TRANSFORM, "Free Transform Points"),
            (ids::SPLIT_LOCKED, "Split with New Locked Viewer"),
            (ids::NEW_VIEWER, "New Viewer"),
            (crate::viewer::ZOOM_100, "Zoom to 100%"),
            (crate::viewer::FIT_UP_TO_100, "Fit up to 100%"),
            (crate::viewer::ZOOM_IN_RESIZE, "Zoom In and Resize"),
            (crate::viewer::ZOOM_OUT_RESIZE, "Zoom Out and Resize"),
            (crate::viewer::ZOOM_100_RESIZE, "Zoom without Scrolling"),
            (crate::viewer::COPY_FRAME, "Copy Frame to Clipboard"),
            (crate::viewer::SELECT_NEXT_MASK, "Select Next Mask"),
            (crate::viewer::SELECT_PREVIOUS_MASK, "Select Previous Mask"),
        ])
        .chain(crate::path_menu::ACTIONS.iter().copied())
        .chain(crate::viewer::view3d::ACTIONS.iter().copied())
        .chain(crate::viewer::view_options::ACTIONS.iter().copied())
        .chain(crate::viewer::guides::ACTIONS.iter().copied())
        .chain([
            (crate::viewer::display::SHOW_CHANNEL, "Show Channel"),
            (crate::viewer::display::XRAY, "Toggle Refine Edge X-ray"),
            (crate::viewer::display::FAST_PREVIEWS, "Fast Previews"),
            (crate::viewer::display::TAKE_SNAPSHOT, "Take Snapshot"),
            (crate::viewer::display::SHOW_SNAPSHOT, "Show Snapshot"),
            (crate::viewer::display::PURGE_SNAPSHOT, "Purge Snapshot"),
        ])
        .chain(GIZMOS.iter().map(|(id, title, ..)| (*id, *title)))
        .chain(crate::viewer::look_at_actions())
        .chain(crate::paint_panels::ACTIONS.iter().copied())
}

/// AE's resolution shortcuts: `(params, English title)` (AE's names).
const RESOLUTIONS: &[(&str, &str)] = &[
    (r#"{"factor":1}"#, "Set Composition Resolution to High"),
    (r#"{"factor":2}"#, "Set Composition Resolution to Half"),
    (r#"{"factor":4}"#, "Set Composition Resolution to Low"),
    (
        r#"{"factor":1,"nested":true}"#,
        "Set Composition Resolution to High for the Focused and Nested Comps",
    ),
    (
        r#"{"factor":2,"nested":true}"#,
        "Set Composition Resolution to Half for the Focused and Nested Comps",
    ),
    (
        r#"{"factor":4,"nested":true}"#,
        "Set Composition Resolution to Low for the Focused and Nested Comps",
    ),
];

/// The variants of the nudge and resolution actions (one row per shortcut in the
/// shortcut editor).
pub fn variants() -> Vec<(String, bae_ui::CommandVariant)> {
    let nudges = NUDGES
        .iter()
        .map(|(_, dx, dy, title)| (ids::NUDGE, nudge_params(*dx, *dy), *title));
    let resolutions = RESOLUTIONS.iter().map(|(p, title)| {
        let params: serde_json::Value = serde_json::from_str(p).expect("JSON");
        (ids::RESOLUTION, params, *title)
    });
    let channels = crate::viewer::display::CHANNEL_SHORTCUTS
        .iter()
        .map(|(p, title)| {
            let params: serde_json::Value = serde_json::from_str(p).expect("JSON");
            (crate::viewer::display::SHOW_CHANNEL, params, *title)
        });
    let fast = crate::viewer::display::FAST_SHORTCUTS
        .iter()
        .map(|(p, title)| {
            let params: serde_json::Value = serde_json::from_str(p).expect("JSON");
            (crate::viewer::display::FAST_PREVIEWS, params, *title)
        });
    let views = crate::viewer::view3d::SHORTCUT_NAMES
        .iter()
        .map(|(slot, title)| {
            (
                crate::viewer::view3d::ids::SHORTCUT,
                serde_json::json!({ "slot": slot }),
                *title,
            )
        });
    let custom = crate::viewer::view_options::VARIANTS
        .iter()
        .map(|(p, title)| {
            let params: serde_json::Value = serde_json::from_str(p).expect("JSON");
            (
                crate::viewer::view_options::ids::CUSTOM_RESOLUTION,
                params,
                *title,
            )
        });
    // Shift+' is AE's TitleActionSafeToggle, named Show/Hide Grid in the
    // shortcut editor (Ctrl/Cmd+' is the View menu's Show Grid).
    let grid = std::iter::once((
        "motion.view.show_grid",
        serde_json::json!({ "key": "shift_quote" }),
        "Show/Hide Grid",
    ));
    nudges
        .chain(grid)
        .chain(resolutions)
        .chain(views)
        .chain(custom)
        .chain(channels)
        .chain(fast)
        .map(|(id, params, title)| (id, params, title.to_owned()))
        .chain(crate::viewer::display::snapshot_names())
        .chain(crate::paint_panels::variants())
        .map(|(id, params, title)| {
            (
                format!("{id}/{params}"),
                bae_ui::CommandVariant::new(id, params, title),
            )
        })
        .collect()
}

/// The tool shortcuts and arrow-key nudges, added to the `ae` keymap.
pub fn bindings() -> Vec<Binding> {
    SHORTCUTS
        .iter()
        .map(|(id, _, chord, _)| Binding::new(chord, id))
        .chain(NUDGES.iter().map(|(chord, dx, dy, _)| {
            Binding::new(chord, ids::NUDGE).params(nudge_params(*dx, *dy))
        }))
        // Esc is Switch to Last 3D View whichever panel has focus (AE). Text
        // fields and open menus keep their Esc (the workbench); the viewer
        // passes it on to a drag or text it is editing.
        .chain([Binding::new("Esc", crate::viewer::view3d::ids::LAST)])
        // AE's item-viewer views in the Layer panel too (Object Matte):
        // Toggle Alpha, Alpha Boundary, Alpha Overlay, Refine Edge X-ray.
        .chain(
            [("Alt+4", "alpha"), ("Alt+5", "alpha_boundary"), ("Alt+6", "alpha_overlay")].map(
                |(chord, channel)| {
                    Binding::new(chord, crate::viewer::display::SHOW_CHANNEL)
                        .params(serde_json::json!({"channel": channel, "colorize": false}))
                        .when("layer")
                },
            ),
        )
        .chain([Binding::new("Alt+X", crate::viewer::display::XRAY).when("layer")])
        .chain(GIZMOS.iter().map(|(id, _, chord, _)| Binding::new(chord, id)))
        // Cmd/Ctrl+T in the Composition and Timeline panels: Free Transform
        // Points with a path selected, else the Type tools (AE; the Layer menu
        // shows the shortcut).
        .chain(FREE_TRANSFORM_PANELS.map(|k| Binding::new("Cmd+T", ids::FREE_TRANSFORM).when(k)))
        .collect()
}

/// Panels where Cmd/Ctrl+T is Free Transform Points when a path is selected.
pub(crate) const FREE_TRANSFORM_PANELS: [&str; 2] = ["composition", "timeline"];

/// The keymap extension holding [`bindings`].
pub fn keymap_bindings() -> KeymapBindings {
    KeymapBindings::new(bae_ui::presets::AE_KEYMAP, bindings())
        .for_workspace(crate::menus::WORKSPACE)
}

/// Keep the Motion keymap and the Keyboard Shortcuts editor on the same factory
/// bindings. The workbench applies the user's own shortcuts over these.
pub fn configure_camera_keys(app: &bae_app::App, prefs: &bae_prefs::PrefsStore) {
    use std::sync::atomic::{AtomicBool, Ordering};
    const KEY: &str = "3d.override_123456_for_gizmos";
    let Some(registry) = app.get_registry::<KeymapBindings>() else {
        return;
    };
    let snapshot = registry.snapshot();
    let Some(entry) = snapshot.entry("motion.tools") else {
        return;
    };
    let owner = entry.owner().clone();
    let apply = move |camera: bool| {
        let mut map = keymap_bindings();
        if !camera {
            for number in 1..=6 {
                for (prefix, action) in [
                    ("", crate::actions::ids::GO_TO_COMP_MARKER),
                    ("Shift+", crate::actions::ids::SET_COMP_MARKER),
                ] {
                    let marker = Binding::new(&format!("{prefix}{number}"), action)
                        .params(serde_json::json!({"number":number}));
                    map.bindings.retain(|b| b.chord != marker.chord);
                    map.bindings.push(marker);
                }
            }
        }
        let _ = registry.replace(owner.clone(), "motion.tools", Arc::new(map));
    };
    let initial = prefs.current().bool(KEY);
    if !initial {
        apply(initial);
    }
    let previous = AtomicBool::new(initial);
    prefs.subscribe(move |p| {
        let enabled = p.bool(KEY);
        if previous.swap(enabled, Ordering::Relaxed) != enabled {
            apply(enabled);
        }
    });
}

/// A tool switched on while its key is held (AE: hold a tool's key to use it,
/// release to get the previous tool back).
#[derive(Clone, Debug)]
struct Momentary {
    /// The action whose key is held.
    action: String,
    /// Tool to return to.
    previous: Tool,
    since: Instant,
    /// The key was seen down after the switch (not just tapped).
    held: bool,
    /// The pointer was pressed while the key was down.
    used: bool,
}

/// Holding a tool key longer than this returns to the previous tool on release
/// even without a click (spec AE-UI-300, BAE decision; AE's exact rule 待核).
const SPRING_HOLD: Duration = Duration::from_millis(250);

/// Fill or stroke kind (Fill Options / Stroke Options dialog).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PaintKind {
    None,
    #[default]
    Solid,
    LinearGradient,
    RadialGradient,
}

impl PaintKind {
    pub(crate) fn is_gradient(self) -> bool {
        matches!(self, PaintKind::LinearGradient | PaintKind::RadialGradient)
    }
}

/// Fill or stroke settings for new shapes.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Paint {
    pub kind: PaintKind,
    /// Straight RGBA, 0–1.
    pub color: [f64; 4],
    /// Percent.
    pub opacity: f64,
    /// Blend mode id (`normal`, `multiply` …).
    pub blend_mode: String,
    /// The colors of the gradient kinds, as [`bae_model::gradient`] lists them,
    /// and how many color and opacity stops there are.
    pub gradient: Vec<f64>,
    pub gradient_stops: (usize, usize),
}

impl Default for Paint {
    fn default() -> Self {
        Paint {
            kind: PaintKind::Solid,
            color: [1.0, 1.0, 1.0, 1.0],
            opacity: 100.0,
            blend_mode: "normal".into(),
            gradient: GradientColors::default().flat(),
            gradient_stops: (2, 0),
        }
    }
}

impl Paint {
    pub(crate) fn gradient(&self) -> GradientColors {
        GradientColors::parse(&self.gradient, self.gradient_stops.0, self.gradient_stops.1)
    }

    pub(crate) fn set_gradient(&mut self, g: &GradientColors, radial: bool) {
        self.kind = if radial {
            PaintKind::RadialGradient
        } else {
            PaintKind::LinearGradient
        };
        let (list, opacity_stops) = g.to_list();
        self.gradient = list;
        self.gradient_stops = (g.colors.len(), opacity_stops);
    }
}

/// Axis mode for 3D layers (Local / World / View).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AxisMode {
    #[default]
    Local,
    World,
    View,
}

/// Paint and Brushes panel settings for the next stroke (AE-UI-104); each
/// stroke keeps its own copy.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PaintOptions {
    pub foreground: [f64; 3],
    pub background: [f64; 3],
    /// Percent.
    pub opacity: f64,
    pub flow: f64,
    /// A layer blend mode token.
    pub mode: String,
    /// `rgba`, `rgb` or `alpha`.
    pub channels: String,
    /// `constant`, `write_on`, `single_frame` or `custom`.
    pub duration: String,
    /// Custom duration in frames.
    pub frames: u32,
    /// Eraser: `layer_and_paint`, `paint` or `last_stroke`.
    pub erase: String,
    /// Clone Stamp: the source layer (none: the layer painted on).
    pub clone_source: Option<bae_model::PrimPath>,
    pub aligned: bool,
    pub lock_source_time: bool,
    /// Clone Stamp: source point minus the stroke's start (pixels).
    pub clone_offset: [f64; 2],
    /// Clone Stamp: source time shift in seconds.
    pub clone_time_shift: f64,
    /// Clone Stamp, Lock Source Time: the source time in seconds.
    pub clone_source_time: f64,
    /// Brush tip (Brushes panel): pixels, degrees, percents.
    pub diameter: f64,
    pub angle: f64,
    pub roundness: f64,
    pub hardness: f64,
    pub spacing: f64,
    /// Brush Dynamics of Size, Angle, Roundness, Opacity, Flow: 0 Off, 1 Pen
    /// Pressure, 2 Pen Tilt, 3 Stylus Wheel.
    pub dynamics: [u8; 5],
    pub minimum_size: f64,
    /// Clone Source Overlay (the source shown over the layer while cloning)
    /// and its opacity in percent.
    pub clone_overlay: bool,
    pub overlay_opacity: f64,
    /// The Paint panel's five Clone presets and the one in use.
    pub clone_presets: [ClonePreset; 5],
    pub clone_preset: usize,
}

/// One of the Paint panel's Clone presets: the Clone Options it recalls.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ClonePreset {
    pub source: Option<bae_model::PrimPath>,
    pub aligned: bool,
    pub lock_source_time: bool,
    pub offset: [f64; 2],
    pub time_shift: f64,
}

impl Default for ClonePreset {
    fn default() -> Self {
        ClonePreset {
            source: None,
            aligned: true,
            lock_source_time: false,
            offset: [0.0, 0.0],
            time_shift: 0.0,
        }
    }
}

impl PaintOptions {
    /// The Clone Options as they are now.
    fn clone_settings(&self) -> ClonePreset {
        ClonePreset {
            source: self.clone_source.clone(),
            aligned: self.aligned,
            lock_source_time: self.lock_source_time,
            offset: self.clone_offset,
            time_shift: self.clone_time_shift,
        }
    }

    /// Recalls Clone preset `i`, keeping the current options in the one in
    /// use first (AE: changes go to the selected preset).
    pub fn choose_clone_preset(&mut self, i: usize) {
        let i = i.min(4);
        self.clone_presets[self.clone_preset.min(4)] = self.clone_settings();
        let p = self.clone_presets[i].clone();
        self.clone_source = p.source;
        self.aligned = p.aligned;
        self.lock_source_time = p.lock_source_time;
        self.clone_offset = p.offset;
        self.clone_time_shift = p.time_shift;
        self.clone_preset = i;
    }

    /// AE's Alt/Option-click on a Clone Preset button: the selected preset's
    /// settings are pasted into preset `i`; the selection stays.
    pub fn copy_clone_preset_to(&mut self, i: usize) {
        let current = self.clone_settings();
        self.clone_presets[self.clone_preset.min(4)] = current.clone();
        self.clone_presets[i.min(4)] = current;
    }
}

impl Default for PaintOptions {
    fn default() -> Self {
        PaintOptions {
            foreground: [0.0, 0.0, 0.0],
            background: [1.0, 1.0, 1.0],
            opacity: 100.0,
            flow: 100.0,
            mode: "normal".to_owned(),
            channels: "rgba".to_owned(),
            duration: "constant".to_owned(),
            frames: 1,
            erase: "layer_and_paint".to_owned(),
            clone_source: None,
            aligned: true,
            lock_source_time: false,
            clone_offset: [0.0, 0.0],
            clone_time_shift: 0.0,
            clone_source_time: 0.0,
            diameter: 21.0,
            angle: 0.0,
            roundness: 100.0,
            hardness: 100.0,
            spacing: 25.0,
            dynamics: [1, 0, 0, 0, 0],
            minimum_size: 1.0,
            clone_overlay: false,
            overlay_opacity: 50.0,
            clone_presets: Default::default(),
            clone_preset: 0,
        }
    }
}

/// What the Selection tool's 3D gizmo does (AE's 3D Gizmo modes).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GizmoMode {
    /// Arrows, scale squares and rotation arcs together (AE 26's default).
    #[default]
    Universal,
    Position,
    Scale,
    Rotation,
}

/// AE's 3D Gizmo shortcuts: `(action id, English title, chord, mode)`; `None`
/// goes to the next mode.
const GIZMOS: &[(&str, &str, &str, Option<GizmoMode>)] = &[
    (
        "motion.tool.gizmo_position",
        "3D Gizmo: Position",
        "4",
        Some(GizmoMode::Position),
    ),
    (
        "motion.tool.gizmo_scale",
        "3D Gizmo: Scale",
        "5",
        Some(GizmoMode::Scale),
    ),
    (
        "motion.tool.gizmo_rotate",
        "3D Gizmo: Rotation",
        "6",
        Some(GizmoMode::Rotation),
    ),
    (
        "motion.tool.gizmo_toggle",
        "Toggle 3D Gizmo Mode",
        "Shift+V",
        None,
    ),
];

/// Options of the tools, shown right of the tool buttons. First-run values follow
/// the spec's best understanding of AE's (AE-SHP-057, 待核).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ToolOptions {
    pub fill: Paint,
    pub stroke: Paint,
    /// Stroke width in pixels.
    pub stroke_width: f64,
    /// Shape tools create Bezier paths instead of parametric shapes.
    pub bezier_path: bool,
    /// Pen: RotoBezier.
    pub roto_bezier: bool,
    /// Tool Creates Mask (on a selected shape layer) instead of Tool Creates Shape.
    pub creates_mask: bool,
    /// Snapping (Selection, Rotation, Pan Behind, shape and pen tools).
    pub snapping: bool,
    /// Snap to edges extended beyond layer bounds (AE, off by default).
    pub snap_edges: bool,
    /// Snap to features inside collapsed compositions and text layers (AE,
    /// on by default).
    pub snap_features: bool,
    /// Type and paint tools: open the Character / Paragraph (Paint / Brushes) panels.
    pub auto_open_panels: bool,
    pub axis_mode: AxisMode,
    pub gizmo: GizmoMode,
    /// Rotation tool on 3D layers: set Orientation (true) or Rotation.
    pub rotation_sets_orientation: bool,
    /// Rounded Rectangle tool: last roundness in pixels.
    pub roundness: f64,
    /// Polygon and Star tools: last number of points.
    pub points: f64,
    /// Paint and Brushes panels.
    pub paint: PaintOptions,
    /// Puppet tools: show the mesh, expansion and density.
    pub puppet_show_mesh: bool,
    pub puppet_expansion: f64,
    pub puppet_density: f64,
    /// A new Overlap pin's In Front (percent) and Extent (pixels).
    pub puppet_in_front: f64,
    pub puppet_overlap_extent: f64,
    /// A new Starch pin's Amount and Extent (pixels), for the Legacy engine.
    pub puppet_starch_amount: f64,
    pub puppet_starch_extent: f64,
    /// Puppet Record Options (Cmd/Ctrl-dragging a pin records it).
    pub puppet_record: PuppetRecord,
}

/// AE's Puppet Record Options.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PuppetRecord {
    /// Recorded time per real time, percent.
    pub speed: f64,
    /// How far (pixels) the recorded path may stray when thinning keyframes.
    pub smoothing: f64,
    /// Use Draft Deformation (stored; the deformation is the same).
    pub draft: bool,
    /// Show the mesh while recording.
    pub show_mesh: bool,
}

impl Default for PuppetRecord {
    fn default() -> Self {
        PuppetRecord {
            speed: 100.0,
            smoothing: 5.0,
            draft: false,
            show_mesh: false,
        }
    }
}

impl Default for ToolOptions {
    fn default() -> Self {
        ToolOptions {
            fill: Paint {
                color: [1.0, 0.0, 0.0, 1.0],
                ..Paint::default()
            },
            stroke: Paint::default(),
            stroke_width: 2.0,
            bezier_path: false,
            roto_bezier: false,
            creates_mask: false,
            snapping: false,
            snap_edges: false,
            snap_features: true,
            auto_open_panels: true,
            axis_mode: AxisMode::Local,
            gizmo: GizmoMode::Universal,
            rotation_sets_orientation: true,
            roundness: 10.0,
            points: 5.0,
            paint: PaintOptions::default(),
            puppet_show_mesh: false,
            puppet_expansion: 3.0,
            puppet_density: 10.0,
            puppet_in_front: 50.0,
            puppet_overlap_extent: 15.0,
            puppet_starch_amount: 0.3,
            puppet_starch_extent: 15.0,
            puppet_record: PuppetRecord::default(),
        }
    }
}

/// A viewer change requested from the toolbar (double-clicking the Hand or Zoom
/// tool), applied by the Composition viewer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ViewRequest {
    /// Double-click Hand: center the composition in the viewer.
    Center,
    /// Double-click Zoom: magnification 100%.
    Actual,
    /// View ▸ Fit up to 100% (Alt/Option+/).
    FitUpTo100,
    /// Zoom in (true) or out by one step (Zoom In and Resize from another
    /// panel).
    Step(bool),
}

/// A double-click on a shape tool button (AE-SHP-054), applied by the viewer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FillRequest {
    pub tool: Tool,
    /// Shift was held: the largest square / circle that fits.
    pub shift: bool,
}

/// The tool state (an app resource through [`SharedTools`]).
#[derive(Debug)]
pub struct ToolState {
    current: Tool,
    /// Last used member of each group (the button shows it; shortcuts return to it).
    last: HashMap<Group, Tool>,
    momentary: Option<Momentary>,
    pub options: ToolOptions,
    pub(crate) brushes: crate::paint_panels::BrushLibrary,
    /// For the viewer (see [`ViewRequest`]).
    pub view_request: Option<ViewRequest>,
    /// A shape tool button was double-clicked: the viewer adds a layer- or
    /// comp-sized shape or mask with this tool.
    pub fill_request: Option<FillRequest>,
    /// Cmd/Ctrl double-click on the Pan Behind tool: center the anchor points.
    pub center_anchor_request: bool,
    /// Edit this text layer in the viewer now (Layer > New > Text): the viewer
    /// switches to the Horizontal Type tool and puts the caret in it.
    pub edit_text_request: Option<bae_model::PrimPath>,
    /// With [`Self::edit_text_request`]: all its text selected (AE's
    /// double-click on a text layer in the Timeline).
    pub edit_text_select_all: bool,
    /// Free Transform Points was chosen: the viewer puts a box on the selected
    /// mask path (its selected vertices, or all).
    pub free_transform_request: bool,
    /// Magnification of the Composition viewer (1 = 100%), for the arrow keys.
    pub magnification: f32,
}

impl Default for ToolState {
    fn default() -> Self {
        ToolState {
            current: Tool::Selection,
            last: HashMap::new(),
            momentary: None,
            options: ToolOptions::default(),
            brushes: Default::default(),
            view_request: None,
            fill_request: None,
            center_anchor_request: false,
            edit_text_request: None,
            edit_text_select_all: false,
            free_transform_request: false,
            magnification: 1.0,
        }
    }
}

/// What the toolbar saves between sessions.
#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(default)]
struct Saved {
    tool: Option<Tool>,
    last: Vec<Tool>,
    options: ToolOptions,
    brushes: crate::paint_panels::BrushLibrary,
}

impl ToolState {
    /// The active tool.
    pub fn current(&self) -> Tool {
        self.current
    }

    /// The tool a group's button shows.
    pub fn shown(&self, group: Group) -> Tool {
        if self.current.group() == group {
            return self.current;
        }
        self.last.get(&group).copied().unwrap_or(group.members()[0])
    }

    /// Make `tool` the active tool (toolbar click, flyout, shortcut).
    pub fn set(&mut self, tool: Tool) {
        self.current = tool;
        self.last.insert(tool.group(), tool);
        self.momentary = None;
    }

    /// The member after the one `group`'s button shows: every member for an
    /// Alt/Option-click on the button (`all`), the shortcut's cycle otherwise.
    pub fn next_in_group(&self, group: Group, all: bool) -> Tool {
        let list = if all { group.members() } else { group.cycle() };
        let shown = self.shown(group);
        match list.iter().position(|t| *t == shown) {
            Some(i) => list[(i + 1) % list.len()],
            None => list[0],
        }
    }

    fn apply(&self, shortcut: Shortcut, toggle_pen: bool) -> Tool {
        match shortcut {
            Shortcut::Tool(t) => t,
            Shortcut::Group { group, cycle } => {
                if cycle && self.current.group() == group {
                    self.next_in_group(group, group == Group::Pen && !toggle_pen)
                } else if group == Group::Pen
                    && toggle_pen
                    && !group.cycle().contains(&self.shown(group))
                {
                    Tool::Pen
                } else {
                    self.shown(group)
                }
            }
            Shortcut::Paint => match self.current {
                Tool::Brush => Tool::CloneStamp,
                Tool::CloneStamp => Tool::Eraser,
                _ => Tool::Brush,
            },
            Shortcut::Camera => {
                let next = match self.current.group() {
                    Group::Orbit => Group::Pan,
                    Group::Pan => Group::Dolly,
                    Group::Dolly => Group::Orbit,
                    _ => self
                        .last
                        .keys()
                        .copied()
                        .find(|g| matches!(g, Group::Orbit | Group::Pan | Group::Dolly))
                        .unwrap_or(Group::Orbit),
                };
                self.shown(next)
            }
        }
    }

    /// Run a tool shortcut (`motion.tool.*`). Returns false for other actions.
    pub fn shortcut(&mut self, action: &str, toggle_pen: bool) -> bool {
        let Some((_, _, _, what)) = SHORTCUTS.iter().find(|(id, ..)| *id == action) else {
            return false;
        };
        // Key repeat while the key is held: keep the tool.
        if self
            .momentary
            .as_ref()
            .is_some_and(|m| m.action == action && m.held)
        {
            return true;
        }
        let previous = self.momentary.as_ref().map_or(self.current, |m| m.previous);
        let tool = self.apply(*what, toggle_pen);
        self.set(tool);
        self.momentary = Some(Momentary {
            action: action.to_owned(),
            previous,
            since: Instant::now(),
            held: false,
            used: false,
        });
        true
    }

    /// Called every frame with whether a key of the momentary tool's action is
    /// down and whether the pointer was pressed; returns to the previous tool when
    /// the key is released after being held or used. Returns true while a
    /// momentary tool is pending (the caller keeps repainting until the release).
    pub fn spring(&mut self, key_down: impl Fn(&str) -> bool, pointer_pressed: bool) -> bool {
        let Some(m) = &mut self.momentary else {
            return false;
        };
        if key_down(&m.action) {
            m.held = true;
            m.used |= pointer_pressed;
            return true;
        }
        let m = self.momentary.take().expect("checked above");
        if m.held && (m.used || m.since.elapsed() >= SPRING_HOLD) && m.previous != self.current {
            let previous = m.previous;
            self.current = previous;
            self.last.insert(previous.group(), previous);
        }
        false
    }

    fn save(&self) -> serde_json::Value {
        let saved = Saved {
            tool: Some(self.current),
            last: self.last.values().copied().collect(),
            options: self.options.clone(),
            brushes: self.brushes.clone(),
        };
        serde_json::to_value(saved).unwrap()
    }

    fn load(&mut self, value: &serde_json::Value) {
        let Ok(saved) = serde_json::from_value::<Saved>(value.clone()) else {
            return;
        };
        for t in saved.last {
            self.last.insert(t.group(), t);
        }
        if let Some(t) = saved.tool {
            self.set(t);
        }
        self.options = saved.options;
        self.brushes = saved.brushes;
    }
}

/// The tool state as an app resource (`Resources::get::<SharedTools>()`).
#[derive(Clone, Debug, Default)]
pub struct SharedTools(Arc<Mutex<ToolState>>);

impl SharedTools {
    pub fn lock(&self) -> MutexGuard<'_, ToolState> {
        self.0.lock().unwrap()
    }

    /// The active tool.
    pub fn current(&self) -> Tool {
        self.lock().current
    }
}

/// The tools of the app (a default state when the module is not loaded, e.g. in
/// panel tests).
pub(crate) fn shared(resources: &bae_app::Resources) -> SharedTools {
    resources.get::<SharedTools>().cloned().unwrap_or_default()
}

/// Handles the `motion.tool.*` shortcuts whichever panel has focus.
pub struct ToolActions;

impl ActionHandler for ToolActions {
    fn actions(&self) -> Vec<String> {
        actions().map(|(id, _)| id.to_owned()).collect()
    }

    fn workspace(&self) -> Option<&str> {
        Some("motion")
    }

    fn handle(&self, inv: &Invocation, cx: &mut PanelContext<'_>) -> bool {
        if inv.id == ids::RESOLUTION {
            let factor = inv
                .params
                .get("factor")
                .and_then(|v| v.as_u64())
                .unwrap_or(1);
            let session = crate::common::session(cx.resources);
            let nested = inv.params.get("nested").and_then(|v| v.as_bool()) == Some(true);
            let f = factor.max(1) as u32;
            crate::viewer::set_resolution(cx, &session, [f, f], nested);
            return true;
        }
        if crate::paint_panels::handle(inv, cx) {
            return true;
        }
        if inv.id == ids::NUDGE {
            // Another panel has focus (the viewer handles it itself).
            let p = |k: &str| inv.params.get(k).and_then(|v| v.as_f64()).unwrap_or(0.0);
            let mag = f64::from(shared(cx.resources).lock().magnification);
            let session = crate::common::session(cx.resources);
            return crate::viewer::nudge_layers(cx, &session, p("dx"), p("dy"), mag);
        }
        if crate::viewer::view3d::handle(inv, cx) || crate::viewer::guides::handle(inv, cx) {
            return true;
        }
        if let Some((.., mode)) = GIZMOS.iter().find(|(id, ..)| *id == inv.id) {
            let tools = shared(cx.resources);
            let mut t = tools.lock();
            let o = &mut t.options;
            o.gizmo = mode.unwrap_or(match o.gizmo {
                GizmoMode::Universal => GizmoMode::Position,
                GizmoMode::Position => GizmoMode::Scale,
                GizmoMode::Scale => GizmoMode::Rotation,
                GizmoMode::Rotation => GizmoMode::Universal,
            });
            t.set(Tool::Selection);
            return true;
        }
        if crate::viewer::look_at(inv, cx) {
            return true;
        }
        if inv.id == crate::viewer::ZOOM_100 || inv.id == crate::viewer::ZOOM_100_RESIZE {
            shared(cx.resources).lock().view_request = Some(ViewRequest::Actual);
            return true;
        }
        if inv.id == crate::viewer::ZOOM_IN_RESIZE || inv.id == crate::viewer::ZOOM_OUT_RESIZE {
            shared(cx.resources).lock().view_request =
                Some(ViewRequest::Step(inv.id == crate::viewer::ZOOM_IN_RESIZE));
            return true;
        }
        if inv.id == crate::viewer::FIT_UP_TO_100 {
            shared(cx.resources).lock().view_request = Some(ViewRequest::FitUpTo100);
            return true;
        }
        if crate::viewer::view_options::handle(inv, cx) {
            return true;
        }
        // Ctrl+T with a mask or shape path selected: Free Transform Points,
        // else the Type tools (AE).
        if inv.id == ids::TYPE && path_selected(cx) {
            let tools = shared(cx.resources);
            let mut t = tools.lock();
            t.set(Tool::Selection);
            t.free_transform_request = true;
            return true;
        }
        if crate::path_menu::handle(&inv.id, cx) {
            return true;
        }
        if inv.id == ids::FREE_TRANSFORM
            && !crate::path_menu::can_free_transform(cx.stage, cx.resources)
        {
            // The key with no mask or path to transform: the Type tools.
            return shared(cx.resources).lock().shortcut(ids::TYPE, false);
        }
        if inv.id == ids::SPLIT_LOCKED {
            split_with_locked_viewer(cx);
            return true;
        }
        if inv.id == ids::NEW_VIEWER {
            new_viewer(cx);
            return true;
        }
        if inv.id == ids::FREE_TRANSFORM {
            let tools = shared(cx.resources);
            let mut t = tools.lock();
            t.set(Tool::Selection);
            t.free_transform_request = true;
            return true;
        }
        let toggle_pen = !matches!(inv.id.as_str(), ids::PEN | ids::PEN_CYCLE)
            || crate::prefs::current(cx.resources)
                .bool("composition.pen_shortcut_toggles_mask_feather");
        shared(cx.resources).lock().shortcut(&inv.id, toggle_pen)
    }
}

/// Chinese names of the tools and tool options (`docs/glossary.md`; names marked
/// 待核 in the PR are best effort until R1 checks AE 26's Chinese UI).
pub(crate) const ZH: &[(&str, &str)] = &[
    // AE 26 zh_CN $$$/AE/KB/S/ViewerPanel/NewViewer.
    ("New Viewer", "新建查看器"),
    // AE 26 zh_CN $$$/AE/Tool_Palette/LStr/0119: the 3D gizmo mode.
    ("Universal", "通用"),
    // The shape tools' Add menu (AE's ShapeLayer/AddMenu).
    ("Add Shape Item", "添加形状项"),
    ("Group (empty)", "组（空）"),
    ("Polystar", "多边星形"),
    ("Gradient Fill", "渐变填充"),
    ("Gradient Stroke", "渐变描边"),
    ("Merge Paths", "合并路径"),
    ("Offset Paths", "位移路径"),
    ("Pucker & Bloat", "收缩和膨胀"),
    ("Repeater", "中继器"),
    ("Round Corners", "圆角"),
    ("Trim Paths", "修剪路径"),
    ("Twist", "扭转"),
    ("Wiggle Paths", "摆动路径"),
    ("Wiggle Transform", "摆动变换"),
    ("Zig Zag", "Z 字形"),
    ("Zoom to 100%", "缩放到 100%"),
    ("3D Gizmo: Position", "3D 位置 Gizmo"),
    ("3D Gizmo: Scale", "三维缩放 Gizmo"),
    ("3D Gizmo: Rotation", "三维旋转 Gizmo"),
    ("Toggle 3D Gizmo Mode", "向前循环 3D Gizmo 模式"),
    ("Orbit Around Scene Tool", "绕场景旋转工具"),
    ("Orbit Around Camera POI Tool", "绕摄像机目标点旋转工具"),
    ("Pan Camera POI Tool", "平移摄像机目标点工具"),
    ("Dolly to Cursor Tool", "推拉至光标工具"),
    ("Dolly to Camera POI Tool", "推拉至摄像机目标点工具"),
    ("Rounded Rectangle Tool", "圆角矩形工具"),
    ("Ellipse Tool", "椭圆工具"),
    ("Polygon Tool", "多边形工具"),
    ("Star Tool", "星形工具"),
    ("Sphere Tool", "球体工具"),
    ("Plane Tool", "平面工具"),
    ("Torus Tool", "圆环工具"),
    ("Cylinder Tool", "圆柱体工具"),
    ("Cone Tool", "圆锥体工具"),
    ("Add Vertex Tool", "添加“顶点”工具"),
    ("Delete Vertex Tool", "删除“顶点”工具"),
    ("Convert Vertex Tool", "转换“顶点”工具"),
    ("Mask Feather Tool", "蒙版羽化工具"),
    ("Vertical Type Tool", "直排文字工具"),
    ("Quick Selection Tool", "快速选择工具"),
    ("Selection Brush Tool", "选择画笔工具"),
    ("Refine Edge Tool", "调整边缘工具"),
    ("Puppet Starch Pin Tool", "人偶固化控点工具"),
    ("Puppet Bend Pin Tool", "人偶弯曲控点工具"),
    ("Puppet Advanced Pin Tool", "人偶高级控点工具"),
    ("Puppet Overlap Pin Tool", "人偶重叠控点工具"),
    // Shortcut editor titles of the tool shortcuts.
    ("Shape Tools", "形状工具"),
    ("Cycle Shape Tools", "循环切换形状工具"),
    ("Cycle Pen Tools", "循环切换钢笔工具"),
    ("Type Tools", "文字工具"),
    (
        "Brush, Clone Stamp and Eraser Tools",
        "画笔、仿制图章和橡皮擦工具",
    ),
    ("Puppet Tools", "人偶工具"),
    ("Object Matte", "对象遮罩"),
    ("Camera Tools", "摄像机工具"),
    ("Cycle Camera Tools", "循环切换摄像机工具"),
    ("Orbit Camera Tools", "环绕摄像机工具"),
    ("Cycle Orbit Camera Tools", "循环切换环绕摄像机工具"),
    ("Pan Camera Tools", "平移摄像机工具"),
    ("Cycle Pan Camera Tools", "循环切换平移摄像机工具"),
    ("Dolly Camera Tools", "推拉摄像机工具"),
    ("Cycle Dolly Camera Tools", "循环切换推拉摄像机工具"),
    ("3D Parametric Mesh Tools", "3D 参数化网格工具"),
    // Tool options (AE-UI-100).
    ("Tool Creates Shape", "工具创建形状"),
    ("Tool Creates Mask", "工具创建蒙版"),
    ("Fill:", "填充:"),
    ("Stroke:", "描边:"),
    ("Fill Options", "填充选项"),
    ("Stroke Options", "描边选项"),
    ("Fill Color", "填充颜色"),
    ("Stroke Color", "描边颜色"),
    ("Stroke Width", "描边宽度"),
    ("px", "像素"),
    ("Bezier Path", "贝塞尔曲线路径"),
    ("RotoBezier", "RotoBezier"),
    ("Snapping", "对齐"),
    (
        "Snap to edges extended beyond layer bounds",
        "沿扩展到图层边界以外的边缘对齐",
    ),
    (
        "Snap to features inside collapsed compositions and text layers",
        "对齐并显示折叠合成和文本图层内的特性",
    ),
    ("Auto-Open Panel", "自动打开面板"),
    (
        "Automatically open the utility panel for this tool.",
        "自动打开此工具的实用程序面板。",
    ),
    ("Toggle the Properties panel", "切换属性面板"),
    (
        "Create new shape as a Bezier path",
        "创建新形状作为贝塞尔曲线路径",
    ),
    ("Local Axis Mode", "本地轴模式"),
    ("World Axis Mode", "世界轴模式"),
    ("View Axis Mode", "视图轴模式"),
    ("Set:", "设置："),
    ("Orientation", "方向"),
    ("Rotation", "旋转"),
    ("Mesh:", "网格:"),
    ("Show", "显示"),
    ("Expansion", "扩展"),
    ("Density", "密度"),
    ("Expansion:", "扩展:"),
    ("Density:", "密度:"),
    (
        "Expansion of intrinsic shape used for deformation",
        "用于变形的内在形状扩展",
    ),
    ("Target mesh triangle density", "目标网格三角形密度"),
    (
        "Show the underlying structure used by the Puppet tool",
        "显示操控工具使用的基础结构",
    ),
    ("In Front:", "置前:"),
    ("Extent:", "范围:"),
    ("Amount:", "数量:"),
    ("Relative occlusion level", "相对闭塞级别"),
    (
        "Distance from the pin that In Front reaches",
        "与受置前度影响的固定点的距离",
    ),
    ("Strength of the starch", "硬化剂强度"),
    (
        "Distance from the pin that the starch reaches",
        "与受硬化剂影响的固定点的距离",
    ),
    ("Record Options", "记录选项"),
    // Puppet Record Options (AE's zh_CN dictionary: PuppetRecordOptions).
    ("Puppet Record Options", "操控录制选项"),
    ("Use Draft Deformation", "使用草图变形"),
    ("Show Mesh", "显示网格"),
    (
        "Command-drag pins to record animation.",
        "按住 Command 键的同时拖动操控点可录制动画。",
    ),
    (
        "Ctrl-drag pins to record animation.",
        "按住 Control 键的同时拖动操控点可录制动画。",
    ),
    (
        "To record pin motion, Command-click and drag pins",
        "要记录固定点移动，请按住 Command 键单击并拖动固定点",
    ),
    (
        "To record pin motion, Ctrl-click and drag pins",
        "要记录固定点移动，请按住 Ctrl 键单击并拖动固定点",
    ),
    ("Add", "添加"),
    ("Add:", "添加:"),
    ("None", "无"),
    ("Solid Color", "纯色"),
    ("Linear Gradient", "线性渐变"),
    ("Radial Gradient", "径向渐变"),
    ("Blend Mode", "混合模式"),
    ("Opacity", "不透明度"),
    ("Normal", "正常"),
    ("Mixed", "混合"),
    // Arrow-key nudges.
    ("Nudge Layer Position", "微移图层位置"),
    // AE's names of the resolution shortcuts.
    ("Set Composition Resolution to High", "将合成分辨率设为高"),
    ("Set Composition Resolution to Half", "将合成分辨率设为一半"),
    ("Set Composition Resolution to Low", "将合成分辨率设为低"),
    (
        "Set Composition Resolution to High for the Focused and Nested Comps",
        "将“合成分辨率”设置为“高”，以便对嵌套在其中的焦点合成和预合成进行处理",
    ),
    (
        "Set Composition Resolution to Half for the Focused and Nested Comps",
        "将“合成分辨率”设置为“一半”，以便对嵌套在其中的焦点合成和预合成进行处理",
    ),
    (
        "Set Composition Resolution to Low for the Focused and Nested Comps",
        "将“合成分辨率”设置为“低”，以便对嵌套在其中的焦点合成和预合成进行处理",
    ),
    ("Free Transform Points", "自由变换点"),
    ("Nudge Up", "向上微移"),
    ("Nudge Down", "向下微移"),
    ("Nudge Left", "向左微移"),
    ("Nudge Right", "向右微移"),
    ("Nudge Up 10 Pixels", "向上微移 10 像素"),
    ("Nudge Down 10 Pixels", "向下微移 10 像素"),
    ("Nudge Left 10 Pixels", "向左微移 10 像素"),
    ("Nudge Right 10 Pixels", "向右微移 10 像素"),
];

#[cfg(test)]
mod tests;
