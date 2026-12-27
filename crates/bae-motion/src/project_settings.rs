//! File ▸ Project Settings (AE: Cmd/Ctrl+Alt+Shift+K): the project-wide
//! settings on `/project` — color depth, working space, linearize, blending
//! gamma, time display style, expression engine. `project.set_settings`
//! changes any of them in one undo step (creating `/project` the first time).

use bae_color::ocio::{self, Management, named_in};
use bae_model::{Command, CommandError, PrimPath, PrimType, Stage, Transaction, Value};
use schemars::JsonSchema;
use serde::Deserialize;

use crate::util::{create, fail, set};

/// The project settings prim.
pub const PROJECT: &str = "/project";

/// The working spaces Project Settings offers; `""` is None.
pub const WORKING_SPACES: [&str; 14] = [
    "",
    "sRGB IEC61966-2.1",
    "HDTV (Rec. 709)",
    "Rec.709 Gamma 2.4",
    "Rec.2020 Gamma 2.4",
    "Rec.2100 PQ",
    "Rec.2100 HLG W100",
    "P3 D65 Gamma 2.4",
    "P3 D65 Gamma 2.6",
    "Adobe RGB (1998)",
    "image P3",
    "ProPhoto RGB",
    "ACEScg ACES Working Space AMPAS S-2014-004",
    "ACEScct",
];

/// The project's color depth in bits per channel (8, 16 or 32), as Project
/// Settings shows it: 16, AE's default, when the project never set one.
pub fn bit_depth(stage: &Stage) -> u8 {
    let value = PrimPath::new(PROJECT)
        .ok()
        .and_then(|p| stage.prim(&p))
        .and_then(|v| crate::query::static_value(&v, "bit_depth"))
        .or_else(|| {
            bae_model::schema::attr_def(&PrimType::PROJECT, "bit_depth")
                .and_then(|d| d.default.to_value())
        });
    match value {
        Some(Value::Enum(s) | Value::String(s)) if s == "8" => 8,
        Some(Value::Enum(s) | Value::String(s)) if s == "32" => 32,
        _ => 16,
    }
}

/// The gamma of linear light where there is no working space (AE's
/// `Project.workingGamma`): 2.4 at first, or 2.2.
pub const GAMMA: &str = "ae:workingGamma";

/// The project's working gamma.
pub fn working_gamma(stage: &Stage) -> f64 {
    let project = PrimPath::new(PROJECT).ok().and_then(|p| stage.prim(&p));
    let value = project.and_then(|v| crate::query::static_value(&v, GAMMA));
    match value.and_then(|v| v.as_f64()) {
        Some(2.2) => 2.2,
        _ => 2.4,
    }
}

/// How the project's colours are managed, in After Effects' JSON ([`Management`]).
const COLORS: &str = "ae:colorManagement";
/// What the composition is seen through with OCIO, in After Effects' JSON.
const DISPLAY: &str = "ae:displayColorSpace";
/// After Effects' own words for the working space ([`COLORS`] and the name are what BAE goes by).
const PROFILE: &str = "ae:color_profile";

fn text(stage: &Stage, attr: &str) -> Option<String> {
    let project = PrimPath::new(PROJECT).ok().and_then(|p| stage.prim(&p))?;
    let value = crate::query::static_value(&project, attr)?;
    value.as_str().map(str::to_owned)
}

/// Which engine manages the project's colours, and with what configuration.
pub fn management(stage: &Stage) -> Management {
    text(stage, COLORS).map_or_else(Management::default, |json| Management::of(&json))
}

/// The names a project's working space can have: [`WORKING_SPACES`], or with OCIO the
/// configuration's color spaces, by themselves and after their family.
pub fn working_spaces(stage: &Stage) -> Vec<String> {
    let colors = management(stage);
    if !colors.is_ocio() {
        return WORKING_SPACES.map(str::to_owned).to_vec();
    }
    let mut out = vec![String::new()];
    if let Ok(config) = ocio::config(colors.configuration()) {
        for space in &config.colorspaces {
            out.extend([config.label(&space.name), space.name.clone()]);
        }
    }
    out
}

/// The display and view (`display/view`) the composition is seen through with OCIO; empty: none.
pub fn display_color_space(stage: &Stage) -> String {
    let json = text(stage, DISPLAY);
    json.and_then(|json| named_in(&json)).unwrap_or_default()
}

/// Which GPU After Effects is to use, in its own words.
const GPU: &str = "ae:gpuAccelType";

/// Whether the project is for Mercury Software Only (Video Rendering and
/// Effects): AE then clamps and rounds after every effect in 8 and 16 bpc.
pub fn software_only(stage: &Stage) -> bool {
    let project = PrimPath::new(PROJECT).ok().and_then(|p| stage.prim(&p));
    let value = project.and_then(|v| crate::query::static_value(&v, GPU));
    matches!(value, Some(Value::String(s) | Value::Enum(s)) if s == "software")
}

pub struct SetProjectSettings;

/// Edit a descriptive XMP property of a project or project item.
pub struct SetMetadata;

pub(crate) fn is_metadata_field(field: &str) -> bool {
    matches!(field.split_once(':'), Some(("dc" | "xmpDM", name)) if !name.is_empty() && name.bytes().all(|c| c.is_ascii_alphanumeric()))
}

#[derive(Deserialize, JsonSchema)]
pub struct MetadataParams {
    #[serde(default)]
    pub items: Vec<PrimPath>,
    pub field: String,
    pub text: String,
}

impl Command for SetMetadata {
    type Params = MetadataParams;
    type Output = ();
    const ID: &'static str = "item.set_metadata";
    const TITLE: &'static str = "Edit Metadata";
    const DESCRIPTION: &'static str =
        "Edit an XMP text property in the project. Omit items for project metadata.";
    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<(), CommandError> {
        if !is_metadata_field(&p.field) {
            return Err(fail("expected a Dublin Core or Dynamic Media field"));
        }
        if p.items.is_empty() {
            let path = PrimPath::new(PROJECT).map_err(|e| fail(e.to_string()))?;
            if !tx.stage().has_prim(&path) {
                create(tx, &path, PrimType::PROJECT, None)?;
            }
            return set(tx, &path, &p.field, Value::String(p.text));
        }
        for path in &p.items {
            tx.stage().require_prim(path)?;
            set(tx, path, &p.field, Value::String(p.text.clone()))?;
        }
        Ok(())
    }
}

#[derive(Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ProjectSettingsParams {
    /// Bits per channel: `8`, `16` or `32`.
    #[serde(default)]
    pub bit_depth: Option<String>,
    /// What manages colors: `adobe` or `ocio`. Another one than before: the working space (and
    /// with OCIO the display) are what a new project has with it, unless they are given.
    #[serde(default)]
    pub color_engine: Option<String>,
    /// With OCIO: `ACES 1.2`, `ACES 1.3 CG v1.0`, `ACES 1.3 Studio v1.0` or the path of an
    /// `.ocio` file. The working space and the display stay where it has them by their names.
    #[serde(default)]
    pub ocio_configuration: Option<String>,
    /// Read the `.ocio` file again.
    #[serde(default)]
    pub ocio_reload: bool,
    /// Working color space name; empty = none. With OCIO one of the configuration's, as After
    /// Effects lists it: `ACES/ACES - ACEScg`, or the name alone.
    #[serde(default)]
    pub working_space: Option<String>,
    /// With OCIO, what the viewer shows the composition through: `display/view`, such as
    /// `ACES/sRGB`; empty = none. Exports do not have it.
    #[serde(default)]
    pub display_color_space: Option<String>,
    /// Without a working color space, the gamma linear light is reckoned with:
    /// `2.2` or `2.4`.
    #[serde(default)]
    pub working_gamma: Option<f64>,
    #[serde(default)]
    pub linearize: Option<bool>,
    #[serde(default)]
    pub blend_colors_using_gamma_1: Option<bool>,
    /// `timecode` or `frames`.
    #[serde(default)]
    pub time_display: Option<String>,
    /// `javascript` or `extendscript`.
    #[serde(default)]
    pub expression_engine: Option<String>,
    /// Mercury GPU Acceleration; `false` is Mercury Software Only: in 8 and 16
    /// bpc every effect's result is clamped and rounded, as in After Effects.
    #[serde(default)]
    pub gpu_acceleration: Option<bool>,
}

impl Command for SetProjectSettings {
    type Params = ProjectSettingsParams;
    type Output = ();
    const ID: &'static str = "project.set_settings";
    const TITLE: &'static str = "Project Settings";
    const DESCRIPTION: &'static str = "Change the project settings (AE File > Project Settings): color depth (8/16/32), color engine (Adobe or OCIO, its configuration and display), working space, working gamma (2.2/2.4), linearize, blend colors using 1.0 gamma, time display style (timecode/frames), expression engine, GPU acceleration or Mercury Software Only.";

    fn run(&self, tx: &mut Transaction<'_>, mut p: Self::Params) -> Result<(), CommandError> {
        let path = PrimPath::new(PROJECT).map_err(|e| fail(e.to_string()))?;
        let choice = |v: &Option<String>, options: &[&str], name: &str| match v {
            Some(s) if !options.contains(&s.as_str()) => Err(fail(format!(
                "{name} must be one of {}",
                options.join(", ")
            ))),
            _ => Ok(()),
        };
        choice(&p.bit_depth, &["8", "16", "32"], "bit_depth")?;
        choice(&p.time_display, &["timecode", "frames"], "time_display")?;
        choice(
            &p.expression_engine,
            &["javascript", "extendscript"],
            "expression_engine",
        )?;
        choice(&p.color_engine, &["adobe", "ocio"], "color_engine")?;
        let colors = self::colors(tx.stage(), &mut p)?;
        // (One an AE project brought stays, whatever it is.)
        let brought = text(tx.stage(), "working_space");
        let is_new = p.working_space.is_some() && brought != p.working_space;
        if is_new && !colors.now.is_ocio() {
            choice(&p.working_space, &WORKING_SPACES, "working_space")?;
        }
        if let Some(g) = p.working_gamma.filter(|g| ![2.2, 2.4].contains(g)) {
            return Err(fail(format!("working_gamma must be 2.2 or 2.4, not {g}")));
        }
        if !tx.stage().has_prim(&path) {
            create(tx, &path, PrimType::PROJECT, None)?;
        }
        let edits: [(&str, Option<Value>); 9] = [
            (COLORS, colors.json.map(Value::String)),
            (DISPLAY, colors.display.map(Value::String)),
            ("bit_depth", p.bit_depth.map(Value::Enum)),
            ("working_space", p.working_space.map(Value::String)),
            (GAMMA, p.working_gamma.map(Value::Float)),
            ("linearize", p.linearize.map(Value::Bool)),
            (
                "blend_colors_using_gamma_1",
                p.blend_colors_using_gamma_1.map(Value::Bool),
            ),
            ("time_display", p.time_display.map(Value::Enum)),
            ("expression_engine", p.expression_engine.map(Value::Enum)),
        ];
        for (attr, value) in edits {
            if let Some(v) = value {
                set(tx, &path, attr, v)?;
            }
        }
        if colors.other {
            spaces_of_files(tx, &colors.now)?;
        }
        // (Of the space before.)
        if is_new
            && tx
                .stage()
                .prim(&path)
                .is_some_and(|v| v.value(PROFILE).is_some())
        {
            tx.clear_attr(&path, PROFILE)?;
        }
        match p.gpu_acceleration {
            Some(false) => set(tx, &path, GPU, Value::String("software".into()))?,
            // Which GPU is for AE to say: the one it said stays.
            Some(true) if software_only(tx.stage()) => tx.clear_attr(&path, GPU)?,
            _ => {}
        }
        Ok(())
    }
}

/// What [`SetProjectSettings`] makes of the colour engine.
struct Colors {
    /// What the project then has.
    now: Management,
    /// Another engine or configuration than before.
    other: bool,
    /// [`COLORS`] and [`DISPLAY`], where they change.
    json: Option<String>,
    display: Option<String>,
}

/// Color spaces that were chosen for files and are not of `now` are given up.
fn spaces_of_files(tx: &mut Transaction<'_>, now: &Management) -> Result<(), CommandError> {
    let config = match now.is_ocio() {
        true => ocio::config(now.configuration()).ok(),
        false => None,
    };
    let stage = tx.stage();
    let gone = |path: &PrimPath| {
        let view = stage.prim(path);
        let space = view.as_ref().and_then(|v| v.value("color_space")?.as_str());
        let space = space.filter(|s| !s.is_empty());
        space.is_some_and(|s| config.as_ref().is_none_or(|c| c.labelled(s).is_none()))
    };
    let files: Vec<PrimPath> = stage.traverse().into_iter().filter(gone).collect();
    for file in files {
        tx.clear_attr(&file, "color_space")?;
    }
    Ok(())
}

/// Checks the engine, the configuration and its spaces, and fills in what an engine or a
/// configuration begins with.
fn colors(stage: &Stage, p: &mut ProjectSettingsParams) -> Result<Colors, CommandError> {
    let before = management(stage);
    let mut now = before.clone();
    if let Some(engine) = &p.color_engine {
        now.set_ocio(engine == "ocio");
    }
    if let Some(name) = &p.ocio_configuration {
        now.set_configuration(name);
    }
    if p.ocio_reload {
        ocio::forget(now.configuration());
    }
    let mut display = p.display_color_space.take();
    let other = now.is_ocio() != before.is_ocio()
        || now.is_ocio() && now.configuration() != before.configuration();
    if now.is_ocio() && (other || p.working_space.is_some() || display.is_some()) {
        // (Settings are changed without it as well: a project keeps what it says.)
        let said = |space: &Option<String>, had: Option<String>| *space == had;
        let same = !other
            && (p.working_space.is_none() || said(&p.working_space, text(stage, "working_space")))
            && (display.is_none() || said(&display, Some(display_color_space(stage))));
        let config = match ocio::config(now.configuration()) {
            Ok(config) => config,
            Err(_) if same => {
                return Ok(Colors {
                    now,
                    other,
                    json: None,
                    display: None,
                });
            }
            Err(e) => {
                let name = now.configuration();
                return Err(fail(format!(
                    "the OCIO configuration {name} cannot be read: {e}"
                )));
            }
        };
        // (What the configuration before had and this one knows by the name stays.)
        let was = before.is_ocio();
        let space = text(stage, "working_space").unwrap_or_default();
        let stays = was && (space.is_empty() || config.labelled(&space).is_some());
        if other && !stays && p.working_space.is_none() {
            let start = config.start_working_space();
            p.working_space = Some(start.unwrap_or_default().to_owned());
        }
        let view = display_color_space(stage);
        let stays = was && (view.is_empty() || config.view_called(&view).is_some());
        if other && !stays && display.is_none() {
            let start = config.start_view();
            display = Some(start.map_or_else(String::new, |(d, v)| format!("{d}/{v}")));
        }
        if let Some(space) = p.working_space.as_ref().filter(|s| !s.is_empty())
            && config.labelled(space).is_none()
        {
            return Err(fail(format!(
                "the OCIO configuration has no color space {space}"
            )));
        }
        display = match display {
            Some(view) if view.is_empty() => Some("{}".to_owned()),
            Some(view) => Some(config.view_json(&view).ok_or_else(|| {
                fail(format!(
                    "the OCIO configuration has no display and view {view}"
                ))
            })?),
            None => None,
        };
    } else if display.as_ref().is_some_and(|d| !d.is_empty()) {
        return Err(fail(
            "display_color_space is for projects OCIO manages the colors of",
        ));
    } else if other {
        p.working_space.get_or_insert_default();
        display = Some("{}".to_owned());
    }
    let json = (now != before).then(|| now.json());
    Ok(Colors {
        now,
        other,
        json,
        display,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use bae_model::{AuthorId, CommandRegistry, Stage};
    use serde_json::json;

    #[test]
    fn settings_go_to_the_project_prim_in_one_step() {
        let mut stage = Stage::new();
        let mut reg = CommandRegistry::with_builtins();
        crate::register_commands(&mut reg);
        let author = AuthorId::new("user:test").unwrap();
        reg.execute(
            &mut stage,
            &author,
            "project.set_settings",
            json!({"bit_depth": "32", "time_display": "frames"}),
        )
        .unwrap();
        let view = stage.prim(&PrimPath::new(PROJECT).unwrap()).unwrap();
        assert_eq!(view.value("bit_depth"), Some(&Value::Enum("32".into())));
        assert_eq!(
            view.value("time_display"),
            Some(&Value::Enum("frames".into()))
        );
        assert!(
            reg.execute(
                &mut stage,
                &author,
                "project.set_settings",
                json!({"bit_depth": "10"})
            )
            .is_err()
        );
        // What is not a setting is said, not passed over.
        for wrong in [json!({"working_gama": 2.2}), json!({"working_gamma": 2.3})] {
            let out = reg.execute(&mut stage, &author, "project.set_settings", wrong);
            assert!(out.is_err());
        }
        assert_eq!(working_gamma(&stage), 2.4);
        for gamma in [2.2, 2.4] {
            let set = json!({ "working_gamma": gamma });
            reg.execute(&mut stage, &author, "project.set_settings", set)
                .unwrap();
            assert_eq!(working_gamma(&stage), gamma);
        }
        assert!(stage.can_undo(&author));

        // OCIO: what a project begins with, and what it does not take.
        let text = |stage: &Stage, attr: &str| super::text(stage, attr).unwrap_or_default();
        let run = |stage: &mut Stage, settings: serde_json::Value| {
            reg.execute(stage, &author, "project.set_settings", settings)
        };
        run(&mut stage, json!({"color_engine": "ocio"})).unwrap();
        assert!(management(&stage).is_ocio());
        assert_eq!(management(&stage).configuration(), "ACES 1.2");
        assert_eq!(text(&stage, "working_space"), "ACES - ACEScg");
        assert_eq!(display_color_space(&stage), "ACES/sRGB");
        for wrong in [
            json!({"working_space": "sRGB IEC61966-2.1"}),
            json!({"display_color_space": "ACES/Nowhere"}),
            json!({"ocio_configuration": "/nowhere/config.ocio"}),
        ] {
            assert!(run(&mut stage, wrong).is_err());
        }
        let studio = json!({"ocio_configuration": "ACES 1.3 Studio v1.0"});
        run(&mut stage, studio).unwrap();
        // Known there by the same name; the display is not.
        assert_eq!(text(&stage, "working_space"), "ACES - ACEScg");
        assert_eq!(
            display_color_space(&stage),
            "sRGB - Display/ACES 1.0 - SDR Video"
        );
        let none = json!({"display_color_space": "", "working_space": ""});
        run(&mut stage, none).unwrap();
        let back = json!({"ocio_configuration": "ACES 1.2"});
        run(&mut stage, back).unwrap();
        assert_eq!(
            text(&stage, "working_space") + &display_color_space(&stage),
            ""
        );
        // Back, in one step.
        run(&mut stage, json!({"color_engine": "adobe"})).unwrap();
        assert!(!management(&stage).is_ocio());
        assert_eq!(
            text(&stage, "working_space") + &display_color_space(&stage),
            ""
        );

        assert!(!software_only(&stage));
        for gpu in [false, true, true, false] {
            let choice = json!({"gpu_acceleration": gpu});
            reg.execute(&mut stage, &author, "project.set_settings", choice)
                .unwrap();
            assert_eq!(software_only(&stage), !gpu);
        }
    }
}
