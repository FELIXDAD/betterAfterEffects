//! Data-only UI skin files shared by the workbench and the market checker.
//! Resolution never opens paths supplied by a skin. The host resolves the
//! returned asset names inside its package, before switching the UI.
mod actors;
mod checks;
mod icon;
mod style;
pub use actors::{
    ACTOR_BYTES, Actor, ActorAtlas, Sequence, actor_for, decode_actors, decode_actors_at,
};
pub use checks::{contrast, difference, luminance, oklab};
pub use icon::{IconLayer, SkinIcon, parse_icon};
pub use style::*;

use std::collections::{BTreeMap, BTreeSet};
use std::sync::LazyLock;

use toml::{Table, Value};

pub const CLASSIC: &str = "adobe";

/// Built-in palettes in display order. Both readers borrow the same text.
/// Keep startup with the default palette independent of the bundled files.
pub static PRESET_FILES: LazyLock<Vec<(&str, &str)>> = LazyLock::new(|| {
    static TEXT: LazyLock<String> = LazyLock::new(|| {
        use std::io::Read as _;
        let packed = include_bytes!(concat!(env!("OUT_DIR"), "/skins.z"));
        let mut text = String::new();
        flate2::read::ZlibDecoder::new(&packed[..])
            .read_to_string(&mut text)
            .expect("bundled skin data");
        text
    });
    TEXT.split_terminator('\0')
        .map(|pair| pair.split_once('\n').expect("preset id and TOML"))
        .collect()
});

/// Names, never file paths supplied by a plug-in. Checked against Icon::ALL.
pub const ICON_NAMES: &str =
    "Menu Close ChevronRight ChevronDown ChevronLeft ChevronDoubleRight Lock Unlock
Search SortUp Stopwatch Keyframe KeyframeOutline TriangleLeft TriangleRight
Link Eyedropper Eye Speaker Solo Tag Shy ShyOn Collapse Quality Fx FrameBlend
MotionBlur Adjustment Cube Pickwhip Folder Composition Video Picture
PictureSequence Sound Data Star TextLayer Flowchart InterpretFootage Send
Trash Launch Save CurveTool CurvePencil Home Selection Hand Zoom Orbit
PanCamera Dolly Rotate PanBehind Rectangle Extrude Pen Type Brush CloneStamp
Eraser RotoBrush QuickSelection SelectionBrush MatteAlpha MatteBoundary
MatteOverlay PlayBoth Stop KeyframeAdd Freeze Puppet RoundedRectangle Ellipse
Polygon StarTool Sphere Cylinder Cone Torus Plane PenAdd PenDelete PenConvert
MaskFeather TypeVertical RefineEdge PuppetStarch PuppetBend PuppetAdvanced
PuppetOverlap AxisLocal AxisWorld AxisView SnapEdges SnapFeatures PlayCircle
AutoOpen FastPreview TransparencyGrid MaskVisibility RegionOfInterest Guides
Channels Exposure Snapshot ShowSnapshot MiniFlowchart GraphEditor Marker
CompButton MountainSmall MountainLarge PaneSwitches PaneModes PaneInOut
PaneRenderTime Alert FirstFrame PrevFrame Play PlayBackward Loop ResetValue
Pause NextFrame LastFrame AlignLeft AlignCenter AlignRight AlignTop
AlignMiddle AlignBottom DistributeTopEdge DistributeVerticalCenter
DistributeBottomEdge DistributeLeftEdge DistributeHorizontalCenter
DistributeRightEdge TextBold TextItalic SmallCaps TextSuperscript
TextSubscript TextSize TextKerning TextTracking TextBaselineShift TextStroke
TextAlignLeft TextAlignCenter TextAlignRight TextAlignJustify TextSpaceBefore
TextSpaceAfter TextIndentIncrease GpuAccelerated Checkmark Graphic FilmStrip
Tip LinePen LineBox LineCamera LineMonitor LinePlay Info Settings Add
LineCapButt LineCapRound LineCapProjecting LineJoinMiter LineJoinRound
LineJoinBevel EffectPoint DirectSelection MagicWand Line Pencil Scissors Reflect
Resize ColorFill Perspective Gradient Measure Artboard Slice RotateView Page
Flare Shapes GraphColumns GraphColumnsStacked GraphBars GraphBarsStacked
GraphArea GraphScatter GraphPie";

const PANELS: &str = "project effect_controls composition timeline properties align audio
effects preview brushes character content_aware_fill essential_graphics frame_io history
info layer learn libraries lumetri_scopes mask_interpolation metadata motion_sketch paint
paragraph render_queue smoother tracker wiggler footage agent_activity agent_proposals";

pub const TOOL_GROUPS: &str = "Selection Hand Zoom Orbit Pan Dolly Rotation PanBehind
Shape Mesh Pen Type Brush CloneStamp Eraser Roto Puppet";

pub type Colors = BTreeMap<String, [u8; 3]>;

/// Values not needed by drawing code stay outside the per-thread snapshot.
#[derive(Clone, Debug, PartialEq)]
pub struct Extension {
    pub motion_only: bool,
    pub actors: Vec<Actor>,
    pub style: SkinStyle,
    pub family: String,
    pub layout: Layout,
    pub background_file: Option<String>,
    pub icons: BTreeMap<String, String>,
    /// Validated optional tables, retained for lossless copying and export.
    pub tables: Table,
}

impl Extension {
    /// Keep the catalog metadata and the decoded card in the same picker.
    pub fn has_motion(&self) -> bool {
        !self.actors.is_empty() || self.tables.contains_key("motion")
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Layout {
    pub left: Vec<String>,
    pub center: Vec<String>,
    pub right: Vec<String>,
    pub bottom: Vec<String>,
    pub left_pct: u8,
    pub right_pct: u8,
    pub bottom_pct: u8,
    pub toolbar: Vec<String>,
}

#[derive(Debug)]
pub struct ResolvedSkin {
    pub motion_only: bool,
    pub version: u8,
    pub name: String,
    pub name_zh: String,
    pub base: String,
    pub light: bool,
    pub colors: Colors,
    pub labels: Colors,
    pub extension: Extension,
    /// Rejections for publication. Local colors can still be edited.
    pub issues: Vec<String>,
    /// Relative to the skin file, in deterministic order.
    pub assets: Vec<String>,
}

struct Section {
    name: &'static str,
    values: Table,
}

impl Section {
    fn take(&mut self, name: &'static str) -> Result<Self, String> {
        let values = match self.values.remove(name) {
            Some(Value::Table(t)) => t,
            None => Table::new(),
            _ => return Err(format!("expected [{name}]")),
        };
        Ok(Self { name, values })
    }

    fn get<T>(
        &mut self,
        key: &str,
        parse: impl FnOnce(&Value) -> Option<T>,
    ) -> Result<Option<T>, String> {
        self.values
            .remove(key)
            .map(|v| parse(&v).ok_or_else(|| format!("invalid {}.{key}", self.name)))
            .transpose()
    }

    fn done(self) -> Result<(), String> {
        match self.values.keys().next() {
            Some(k) => Err(format!("unknown {}.{k}", self.name)),
            None => Ok(()),
        }
    }

    fn names(
        &mut self,
        key: &str,
        allowed: &str,
        seen: &mut BTreeSet<String>,
    ) -> Result<Vec<String>, String> {
        self.get(key, |v| {
            v.as_array()?
                .iter()
                .map(|value| {
                    let name = value.as_str()?;
                    (allowed.split_ascii_whitespace().any(|s| s == name)
                        && seen.insert(name.to_owned()))
                    .then(|| name.to_owned())
                })
                .collect::<Option<Vec<_>>>()
        })
        .map(Option::unwrap_or_default)
    }
}

fn name(v: &Value) -> Option<String> {
    let s = v.as_str()?;
    (!s.trim().is_empty() && s.chars().count() <= 64 && !s.chars().any(char::is_control))
        .then(|| s.to_owned())
}

fn color(v: &str) -> Option<[u8; 3]> {
    let c = crate::parse_color(v)?;
    v[1..].bytes().all(|b| b.is_ascii_hexdigit()).then_some(c)
}

fn colors(base: &Table, overrides: Section, strict: bool) -> Result<Colors, String> {
    let section = overrides.name;
    let defaults = base
        .get(section)
        .and_then(Value::as_table)
        .ok_or("missing preset colors")?;
    let mut values = overrides.values;
    let mut result = Colors::new();
    for (key, default) in defaults {
        let value = values.remove(key);
        let value = value
            .as_ref()
            .unwrap_or(default)
            .as_str()
            .unwrap_or_default();
        let rgb = if strict {
            color(value)
        } else {
            crate::parse_color(value.trim())
        };
        result.insert(
            key.clone(),
            rgb.ok_or_else(|| format!("invalid {section}.{key} color (#rrggbb)"))?,
        );
    }
    if strict && let Some(key) = values.keys().next() {
        return Err(format!("unknown {section}.{key}"));
    }
    Ok(result)
}

fn layout(mut s: Section) -> Result<Layout, String> {
    let mut panels = BTreeSet::new();
    let mut tools = BTreeSet::new();
    let pct = |min, max| {
        move |v: &Value| {
            u8::try_from(v.as_integer()?)
                .ok()
                .filter(|x| (min..=max).contains(x))
        }
    };
    let mut layout = Layout {
        left: s.names("left", PANELS, &mut panels)?,
        center: s.names("center", PANELS, &mut panels)?,
        right: s.names("right", PANELS, &mut panels)?,
        bottom: s.names("bottom", PANELS, &mut panels)?,
        left_pct: s.get("left_pct", pct(10, 30))?.unwrap_or(20),
        right_pct: s.get("right_pct", pct(10, 30))?.unwrap_or(20),
        bottom_pct: s.get("bottom_pct", pct(15, 50))?.unwrap_or(32),
        toolbar: s.names("toolbar", TOOL_GROUPS, &mut tools)?,
    };
    s.done()?;
    if !panels.is_empty() && layout.center.is_empty() {
        return Err("layout.center is required for a panel layout".into());
    }
    if !tools.is_empty() {
        layout.toolbar.extend(
            TOOL_GROUPS
                .split_ascii_whitespace()
                .filter(|g| !tools.contains(*g))
                .map(str::to_owned),
        );
    }
    Ok(layout)
}

/// Validate just the extension when editing a local palette in place.
pub fn resolve_extension(tables: Table) -> Result<Extension, String> {
    let mut root = Section {
        name: "skin",
        values: tables.clone(),
    };
    let mut font = root.take("font")?;
    let family = font
        .get("family", name)?
        .unwrap_or_else(|| "system".to_owned());
    let mut background = root.take("background")?;
    let file = background.get("file", |v| match v.as_str()? {
        f @ ("background.jpg" | "background.png") => Some(f.to_owned()),
        _ => None,
    })?;
    let mut shape = root.take("shape")?;
    let mut parts = root.take("parts")?;
    let mut timeline = root.take("timeline")?;
    let mut motion = root.take("motion")?;
    let style = SkinStyle {
        custom: true,
        shape: Shape::read(&mut shape)?,
        parts: Parts::read(&mut parts)?,
        font: Font::read(&mut font)?,
        timeline: Timeline::read(&mut timeline)?,
        motion: Motion::read(&mut motion)?,
        background: Background::read(&mut background)?,
    };
    for s in [font, shape, parts, timeline, motion, background] {
        s.done()?;
    }
    if style.font.small > style.font.size {
        return Err("font.small exceeds font.size".into());
    }
    let mut icons = BTreeMap::new();
    for (key, v) in root.take("icons")?.values {
        let path = format!("icons/{key}.svg");
        if !ICON_NAMES.split_ascii_whitespace().any(|icon| icon == key)
            || v.as_str() != Some(path.as_str())
        {
            return Err(format!("invalid icons.{key}"));
        }
        icons.insert(key, path);
    }
    let layout = layout(root.take("layout")?)?;
    let actors = actors::parse(root.values.remove("actor"))?;
    root.done()?;
    Ok(Extension {
        motion_only: false,
        actors,
        style,
        family,
        background_file: file,
        icons,
        layout,
        tables,
    })
}

/// Parse, inherit and check a local or packaged skin. Syntax, unsafe paths,
/// unsupported versions and out-of-range fields fail before any asset I/O.
pub fn resolve_toml(text: &str) -> Result<ResolvedSkin, String> {
    resolve_table(parse_table(text)?)
}

/// Decode once before choosing a legacy or a versioned reader.
pub fn parse_table(text: &str) -> Result<Table, String> {
    if text.len() > 256 * 1024 {
        return Err("skin TOML exceeds 256 KiB".into());
    }
    text.parse::<Table>().map_err(|e| e.message().to_owned())
}

pub fn resolve_table(values: Table) -> Result<ResolvedSkin, String> {
    resolve(values, false)
}

/// Plug-ins must not silently ignore mistyped colors even in legacy files.
pub fn resolve_package(text: &str) -> Result<ResolvedSkin, String> {
    resolve(parse_table(text)?, true)
}

fn resolve(values: Table, package: bool) -> Result<ResolvedSkin, String> {
    let motion_only = (values.contains_key("actor") || values.contains_key("motion"))
        && values.keys().all(|k| {
            matches!(
                k.as_str(),
                "skin_version" | "actor" | "motion" | "name" | "name_zh"
            )
        });
    let mut root = Section {
        name: "skin",
        values,
    };
    let version = root.get("skin_version", Value::as_integer)?.unwrap_or(1);
    if !matches!(version, 1 | 2) {
        return Err(format!("unsupported skin_version {version}"));
    }
    let strict = version == 2;
    let requested = root.get("base", name)?.unwrap_or_default();
    let default = if strict { CLASSIC } else { "bae" };
    let id = if requested.is_empty() {
        default
    } else {
        &requested
    };
    let lookup = |id: &str| PRESET_FILES.iter().find(|(k, _)| *k == id);
    let &(base, text) = lookup(id)
        .or_else(|| if strict { None } else { lookup(default) })
        .ok_or_else(|| format!("unknown base {id}"))?;
    let palette = text.parse::<Table>().map_err(|e| e.message().to_owned())?;
    let overrides = root.take("colors")?;
    let explicit_panel = overrides.values.contains_key("panel");
    if package && !strict && overrides.values.is_empty() {
        return Err("a skin needs [colors] (docs/ui/skins.md)".into());
    }
    let colors = colors(&palette, overrides, strict || package)?;
    let labels = self::colors(&palette, root.take("labels")?, strict || package)?;
    let light = root.get("light", Value::as_bool)?.unwrap_or_else(|| {
        if explicit_panel {
            checks::luminance(colors["panel"]) > 0.4
        } else {
            palette
                .get("light")
                .and_then(Value::as_bool)
                .unwrap_or_default()
        }
    });
    let name_zh = root.get("name_zh", name)?.unwrap_or_default();
    let name = root.get("name", name)?.unwrap_or_default();
    let mut issues = Vec::new();
    if !strict && !root.values.is_empty() {
        issues.push("extended fields require skin_version = 2".into());
    }
    let mut extension = resolve_extension(if strict { root.values } else { Table::new() })?;
    extension.motion_only = strict && motion_only;
    let mut assets: Vec<_> = extension
        .icons
        .values()
        .chain(extension.background_file.iter())
        .cloned()
        .collect();
    let mut seen = BTreeSet::new();
    for path in actors::paths(&extension.actors) {
        if seen.insert(path) {
            assets.push(path.clone());
        }
    }
    let mut skin = ResolvedSkin {
        motion_only: strict && motion_only,
        version: version as u8,
        name,
        name_zh,
        base: base.to_owned(),
        light,
        colors,
        labels,
        extension,
        issues,
        assets,
    };
    if !skin.motion_only {
        checks::readability(&mut skin);
    }
    Ok(skin)
}

#[cfg(test)]
#[test]
fn accepts_named_actors_and_a_shared_response_profile() {
    let source = r#"skin_version=2
[motion]
movement=0.11
[[actor]]
who="agent:sample"
idle={file="actors/rest.png"}
move={file="actors/walk-{n}.png",frames=2,fps=12}
"#;
    let skin = resolve_toml(source).expect("a motion skin with numbered PNG frames");
    assert_eq!(
        skin.assets,
        ["actors/rest.png", "actors/walk-0.png", "actors/walk-1.png"]
    );
    assert!(skin.issues.is_empty());
}
