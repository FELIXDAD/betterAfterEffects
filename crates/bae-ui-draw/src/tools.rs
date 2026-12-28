//! The Tools panel, and which of its tools is in use.
// Covers in part: `ai:menu/Adobe Advanced Toolbar Menu`: only the selection tools, the pen and the anchor tools, scissors, pencil and paintbrush, the erasers, the knife, smooth, the shape builder, shapes, the tools that turn and scale, the eyedropper, artboards, type, hand and zoom do something, the basic toolbar and toolbars of one's own are missing

use bae_ui::{Binding, PanelContext, PanelSpawn};
use bae_ui_panels::table::{Is, Part, Side, Step, Value as Shown, Window, tool_keys};
use egui::{Rect, Ui, vec2};
use serde_json::json;

use crate::i18n::tr;
use crate::paint::Squares;
use crate::state::{self, SharedDraw};

/// The action of the tools' keys: `{"id": …}`.
pub const CHOOSE: &str = "draw.tool";
/// The panel.
pub const TOOLS: &str = "ai.tools";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tool {
    #[default]
    Selection,
    DirectSelection,
    GroupSelection,
    MagicWand,
    // Covers in part: `ai:tool/Adobe Direct Lasso Tool`: a text or a picture goes by its middle, not compared with Illustrator in a window yet
    Lasso,
    Pen,
    Curvature,
    LivePaint,
    AddAnchor,
    DeleteAnchor,
    AnchorPoint,
    Scissors,
    Pencil,
    Paintbrush,
    // (What of these is not as in Illustrator yet: `canvas/rub.rs`.)
    Eraser,
    BlobBrush,
    Knife,
    PathEraser,
    Smooth,
    Join,
    Reshape,
    ShapeBuilder,
    Gradient,
    // Covers in part: `ai:tool/Adobe Scroll Tool`: not compared with Illustrator in a window yet
    Hand,
    // Covers in part: `ai:tool/Adobe Zoom Tool`: not compared with Illustrator in a window yet, no frame around what is to be seen
    Zoom,
    // (What of the shapes is not as in Illustrator yet: `canvas/shapes.rs`.)
    Rectangle,
    RoundedRectangle,
    Ellipse,
    Polygon,
    Star,
    Line,
    // (And of these: `canvas/figures.rs`.)
    Arc,
    Spiral,
    RectangularGrid,
    PolarGrid,
    // (What of these is not as in Illustrator yet: `canvas/turn.rs`.)
    Rotate,
    Reflect,
    Scale,
    Shear,
    Eyedropper,
    // (And of these: `canvas/distort.rs`, `canvas/width.rs`.)
    FreeTransform,
    Width,
    // (And of these: `canvas/liquify.rs`, `canvas/measure.rs`.)
    Warp,
    Twirl,
    Pucker,
    Bloat,
    Scallop,
    Crystallize,
    Wrinkle,
    Measure,
    // (What of it is not as in Illustrator yet: `blends.rs`.)
    Blend,
    Artboard,
    Type,
    VerticalType,
    PathType,
    AreaType,
    // Covers in part: `ai:tool/Adobe Vertical Area Type Tool`, `ai:tool/Adobe Vertical Path Type Tool`: not compared with Illustrator in a window yet
    VerticalAreaType,
    VerticalPathType,
}

impl Tool {
    /// The drawing of a shape.
    pub fn draws(self) -> bool {
        matches!(
            self,
            Tool::Rectangle
                | Tool::RoundedRectangle
                | Tool::Ellipse
                | Tool::Polygon
                | Tool::Star
                | Tool::Line
                | Tool::Arc
                | Tool::Spiral
                | Tool::RectangularGrid
                | Tool::PolarGrid
        )
    }

    /// It does something to what is selected, about a point.
    pub fn turns(self) -> bool {
        matches!(
            self,
            Tool::Rotate | Tool::Reflect | Tool::Scale | Tool::Shear
        )
    }

    /// Something is typed with it.
    pub fn types(self) -> bool {
        self.is_vertical() || matches!(self, Tool::Type | Tool::PathType | Tool::AreaType)
    }

    /// Its lines go down.
    pub fn is_vertical(self) -> bool {
        matches!(
            self,
            Tool::VerticalType | Tool::VerticalAreaType | Tool::VerticalPathType
        )
    }

    /// It pushes outlines about.
    pub fn pushes(self) -> bool {
        matches!(
            self,
            Tool::Warp
                | Tool::Twirl
                | Tool::Pucker
                | Tool::Bloat
                | Tool::Scallop
                | Tool::Crystallize
                | Tool::Wrinkle
        )
    }

    /// By its name in the table. `None`: it is still to be made.
    pub fn of(id: &str) -> Option<Self> {
        Some(match id {
            "selection" => Tool::Selection,
            "direct_selection" => Tool::DirectSelection,
            "group_selection" => Tool::GroupSelection,
            "magic_wand" => Tool::MagicWand,
            "lasso" => Tool::Lasso,
            "pen" => Tool::Pen,
            "curvature" => Tool::Curvature,
            "add_anchor" => Tool::AddAnchor,
            "delete_anchor" => Tool::DeleteAnchor,
            "anchor_point" => Tool::AnchorPoint,
            "scissors" => Tool::Scissors,
            "pencil" => Tool::Pencil,
            "paintbrush" => Tool::Paintbrush,
            "eraser" => Tool::Eraser,
            "blob_brush" => Tool::BlobBrush,
            "knife" => Tool::Knife,
            "path_eraser" => Tool::PathEraser,
            "smooth" => Tool::Smooth,
            "shape_builder" => Tool::ShapeBuilder,
            "gradient" => Tool::Gradient,
            "hand" => Tool::Hand,
            "zoom" => Tool::Zoom,
            "rectangle" => Tool::Rectangle,
            "rounded_rectangle" => Tool::RoundedRectangle,
            "ellipse" => Tool::Ellipse,
            "polygon" => Tool::Polygon,
            "star" => Tool::Star,
            "line" => Tool::Line,
            "arc" => Tool::Arc,
            "spiral" => Tool::Spiral,
            "rectangular_grid" => Tool::RectangularGrid,
            "polar_grid" => Tool::PolarGrid,
            "rotate" => Tool::Rotate,
            "reflect" => Tool::Reflect,
            "scale" => Tool::Scale,
            "shear" => Tool::Shear,
            "eyedropper" => Tool::Eyedropper,
            "blend" => Tool::Blend,
            "free_transform" => Tool::FreeTransform,
            "width" => Tool::Width,
            "warp" => Tool::Warp,
            "twirl" => Tool::Twirl,
            "pucker" => Tool::Pucker,
            "bloat" => Tool::Bloat,
            "scallop" => Tool::Scallop,
            "crystallize" => Tool::Crystallize,
            "wrinkle" => Tool::Wrinkle,
            "measure" => Tool::Measure,
            "artboard" => Tool::Artboard,
            "type" => Tool::Type,
            "vertical_type" => Tool::VerticalType,
            "path_type" => Tool::PathType,
            "area_type" => Tool::AreaType,
            "vertical_area_type" => Tool::VerticalAreaType,
            "vertical_path_type" => Tool::VerticalPathType,
            "join" => Tool::Join,
            "live_paint" => Tool::LivePaint,
            "reshape" => Tool::Reshape,
            _ => return None,
        })
    }
}

pub fn keys(window: &Window) -> Vec<Binding> {
    tool_keys(window, CHOOSE)
}

/// A key was pressed.
pub fn choose(cx: &mut PanelContext<'_>, id: &str) {
    match Tool::of(id) {
        Some(tool) => {
            let state = state::of(cx.resources);
            let mut state = state.lock();
            // (Chosen once more it begins another blend.)
            (state.tool, state.blending) = (tool, false);
        }
        None => cx.notice(tr("Not done yet")),
    }
}

pub struct Tools {
    state: SharedDraw,
    /// What is selected or drawn next is painted with.
    squares: Squares,
}

impl Tools {
    pub fn new(spawn: &PanelSpawn<'_>) -> Self {
        Tools {
            state: state::of(spawn.resources),
            squares: Squares::default(),
        }
    }
}

impl Side for Tools {
    fn is(&self, _: &PanelContext<'_>, control: &Part) -> Is {
        match Tool::of(control.id) {
            Some(tool) => Is::Now(Shown::On(self.state.lock().tool == tool)),
            None => Is::NotDone,
        }
    }

    fn set(&mut self, _: &mut PanelContext<'_>, _: &Part, _: Shown, _: Step) {}

    fn press(&mut self, cx: &mut PanelContext<'_>, control: &Part) {
        cx.invoke_with(CHOOSE, json!({"id": control.id}));
    }

    /// The fill in front of the stroke, as they are of what is selected or drawn next.
    fn own(&mut self, ui: &mut Ui, cx: &mut PanelContext<'_>, _: &Part) -> bool {
        // (What is drawn next is under them.)
        let (all, _) =
            ui.allocate_exact_size(vec2(ui.available_width(), 46.0), egui::Sense::hover());
        let at = all.min + vec2(6.0, 4.0);
        let area = Rect::from_min_size(at, vec2(36.0, 36.0));
        let state = self.state.clone();
        let mut inside = ui.new_child(egui::UiBuilder::new().max_rect(area));
        self.squares.ui(&mut inside, cx, &state, area.size());
        crate::paint::buttons(ui, cx, area);
        true
    }
}
