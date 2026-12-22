//! AE 26's parametric mesh layers (Layer > New > 3D Shape): every one keeps
//! the options of all six shapes and shows its own shape's. BAE names an
//! option the same whatever the shape, so which of AE's properties one is
//! depends on the layer's shape ([`of`]). AE 26.2.1, tests/aep/meshes.

use super::{Bool, Int, PropertyMap, Same, p};

/// The shapes by their number in a mesh layer's record (`ldta` byte 139).
pub const SHAPES: [&str; 6] = ["cube", "sphere", "plane", "torus", "cone", "cylinder"];

/// Compositing Options: what other layers have in their Material Options.
pub const COMPOSITING: &str = "ADBE Compositing Options Group";
/// Material Assignment, and the material in it.
pub const MATERIALS: &str = "ADBE3D Para Mat Parade";
pub const MATERIAL: &str = "ADBE3D Param Mat Atom";

macro_rules! table {
    ($($group:tt { $($ae:literal $attr:literal $conv:ident,)* })*) => {
        &[$($(p("Layer", &table!(@path $group $ae), $attr, $conv),)*)*]
    };
    (@path [$($group:expr),*] $ae:literal) => { [$($group,)* $ae] };
}

static CUBE: &[PropertyMap] = table! {
    ["ADBE CubeMeshOptionsSGrp"] {
        "ADBE CubeWidthStrm" "mesh:width" Same,
        "ADBE CubeHeightStrm" "mesh:height" Same,
        "ADBE CubeDepthStrm" "mesh:depth" Same,
        "ADBE CubeSmoothingAngleStrm" "mesh:smoothing_angle" Same,
    }
    ["ADBE CubeBevelOptionsSGrp"] {
        "ADBE CubeBevelRadiusStrm" "mesh:bevel_radius" Same,
        "ADBE CubeBevelSidesStrm" "mesh:bevel_sides" Same,
    }
};
static SPHERE: &[PropertyMap] = table! {
    ["ADBE SphereMeshOptionsSGrp"] {
        "ADBE SphereRadiusStrm" "mesh:radius" Same,
        "ADBE SphereSidesStrm" "mesh:sides" Same,
        "ADBE SphereSliceCapsStrm" "mesh:slice_caps" Bool,
        "ADBE SphereStartAngleStrm" "mesh:slice_start" Same,
        "ADBE SphereEndAngleStrm" "mesh:slice_end" Same,
        "ADBE SphereInvertSliceStrm" "mesh:invert_slice" Bool,
        "ADBE SphereSmoothingAngleStrm" "mesh:smoothing_angle" Same,
    }
};
static PLANE: &[PropertyMap] = table! {
    ["ADBE PlaneMeshOptionsSGrp"] {
        "ADBE PlaneWidthStrm" "mesh:width" Same,
        "ADBE PlaneLengthStrm" "mesh:length" Same,
        "ADBE PlaneCornerRadiusStrm" "mesh:corner_radius" Same,
        "ADBE PlaneCornerSidesStrm" "mesh:corner_sides" Same,
    }
};
static TORUS: &[PropertyMap] = table! {
    ["ADBE TorusMeshOptionsSGrp"] {
        "ADBE TorusRingRadiusStrm" "mesh:ring_radius" Same,
        "ADBE TorusPipeRadiusStrm" "mesh:pipe_radius" Same,
        "ADBE TorusRingSidesStrm" "mesh:ring_sides" Same,
        "ADBE TorusPipeSidesStrm" "mesh:pipe_sides" Same,
        "ADBE TorusCapsStrm" "mesh:caps" Bool,
        "ADBE TorusStartAngleStrm" "mesh:slice_start" Same,
        "ADBE TorusEndAngleStrm" "mesh:slice_end" Same,
        "ADBE TorusInvertSliceStrm" "mesh:invert_slice" Bool,
        "ADBE TorusSmoothingAngleStrm" "mesh:smoothing_angle" Same,
    }
};
static CONE: &[PropertyMap] = table! {
    ["ADBE ConeMeshOptionsSGrp"] {
        "ADBE ConeTopRadiusStrm" "mesh:top_radius" Same,
        "ADBE ConeBottomRadiusStrm" "mesh:bottom_radius" Same,
        "ADBE ConeHeightStrm" "mesh:height" Same,
        "ADBE ConeSidesStrm" "mesh:sides" Same,
        "ADBE ConeTopCapStrm" "mesh:top_cap" Bool,
        "ADBE ConeBottomCapStrm" "mesh:bottom_cap" Bool,
        "ADBE ConeSliceCapsStrm" "mesh:slice_caps" Bool,
        "ADBE ConeStartAngleStrm" "mesh:slice_start" Same,
        "ADBE ConeEndAngleStrm" "mesh:slice_end" Same,
        "ADBE ConeInvertSliceStrm" "mesh:invert_slice" Bool,
        "ADBE ConeSmoothingAngleStrm" "mesh:smoothing_angle" Same,
    }
    ["ADBE ConeBevelBevelSGrp"] {
        "ADBE ConeBevelTopRadiusStrm" "mesh:bevel_top_radius" Same,
        "ADBE ConeBevelTopSidesStrm" "mesh:bevel_top_sides" Same,
        "ADBE ConeBevelBottomRadiusStrm" "mesh:bevel_bottom_radius" Same,
        "ADBE ConeBevelBottomSidesStrm" "mesh:bevel_bottom_sides" Same,
    }
};
static CYLINDER: &[PropertyMap] = table! {
    ["ADBE CylinderMeshOptionsSGrp"] {
        "ADBE CylinderRadiusStrm" "mesh:radius" Same,
        "ADBE CylinderHeightStrm" "mesh:height" Same,
        "ADBE CylinderSidesStrm" "mesh:sides" Same,
        "ADBE CylinderTopCapStrm" "mesh:top_cap" Bool,
        "ADBE CylinderBottomCapStrm" "mesh:bottom_cap" Bool,
        "ADBE CylinderSliceCapsStrm" "mesh:slice_caps" Bool,
        "ADBE CylinderStartAngleStrm" "mesh:slice_start" Same,
        "ADBE CylinderEndAngleStrm" "mesh:slice_end" Same,
        "ADBE CylinderInvertSliceStrm" "mesh:invert_slice" Bool,
        "ADBE CylinderSmoothingAngleStrm" "mesh:smoothing_angle" Same,
    }
    ["ADBE CylinderBevelOptionsSGrp"] {
        "ADBE CylinderBevelRadiusStrm" "mesh:bevel_radius" Same,
        "ADBE CylinderBevelSidesStrm" "mesh:bevel_sides" Same,
    }
};
/// By [`SHAPES`].
static BY_SHAPE: [&[PropertyMap]; 6] = [CUBE, SPHERE, PLANE, TORUS, CONE, CYLINDER];

/// What every mesh layer has.
static EVERY: &[PropertyMap] = table! {
    [MATERIALS, MATERIAL] {
        "ADBE3D Base Color" "mesh:base_color" Same,
        "ADBE3D Roughness" "mesh:roughness" Same,
        "ADBE3D Metallic" "mesh:metallic" Same,
        "ADBE3D Emission" "mesh:emission_color" Same,
        "ADBE3D Emission Intensity" "mesh:emission_intensity" Same,
    }
    [COMPOSITING] {
        "ADBE Casts Shadows" "material:casts_shadows" Int,
        "ADBE Accepts Shadows" "material:accepts_shadows" Int,
        "ADBE Accepts Lights" "material:accepts_lights" Bool,
        "ADBE Appears in Reflections" "material:appears_in_reflections" Int,
        "ADBE Shadow Color" "material:shadow_color" Same,
    }
};

/// The number of `shape` (a cube: BAE's default).
pub fn number(shape: Option<&str>) -> usize {
    SHAPES
        .iter()
        .position(|s| Some(*s) == shape)
        .unwrap_or_default()
}

/// The properties of a mesh layer of shape `shape` ([`number`]).
pub fn of(shape: usize) -> impl Iterator<Item = &'static PropertyMap> {
    BY_SHAPE
        .get(shape)
        .copied()
        .unwrap_or_default()
        .iter()
        .chain(EVERY)
}

/// The properties of every shape.
pub fn all() -> impl Iterator<Item = &'static PropertyMap> {
    BY_SHAPE.iter().copied().flatten().chain(EVERY)
}

/// The groups with the options of a shape: its Mesh Options, then its Bevel
/// Options.
pub fn groups(shape: usize) -> Vec<&'static str> {
    let mut out: Vec<_> = BY_SHAPE
        .get(shape)
        .copied()
        .unwrap_or_default()
        .iter()
        .map(|m| m.ae[0])
        .collect();
    out.dedup();
    out
}
