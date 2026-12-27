//! File ▸ Project Settings (AE: Cmd/Ctrl+Alt+Shift+K): the project-wide
//! settings on `/project` — color depth, working space, linearize, blending
//! gamma, time display style, expression engine. `project.set_settings`
//! changes any of them in one undo step (creating `/project` the first time).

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
    /// Working color space name; empty = none.
    #[serde(default)]
    pub working_space: Option<String>,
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
    const DESCRIPTION: &'static str = "Change the project settings (AE File > Project Settings): color depth (8/16/32), working space, working gamma (2.2/2.4), linearize, blend colors using 1.0 gamma, time display style (timecode/frames), expression engine, GPU acceleration or Mercury Software Only.";

    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<(), CommandError> {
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
        // (One an AE project brought stays, whatever it is.)
        let brought = tx.stage().prim(&path);
        let brought = brought.and_then(|v| crate::query::static_value(&v, "working_space"));
        if p.working_space.is_none() || brought != p.working_space.clone().map(Value::String) {
            choice(&p.working_space, &WORKING_SPACES, "working_space")?;
        }
        if let Some(g) = p.working_gamma.filter(|g| ![2.2, 2.4].contains(g)) {
            return Err(fail(format!("working_gamma must be 2.2 or 2.4, not {g}")));
        }
        if !tx.stage().has_prim(&path) {
            create(tx, &path, PrimType::PROJECT, None)?;
        }
        let edits: [(&str, Option<Value>); 7] = [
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
        match p.gpu_acceleration {
            Some(false) => set(tx, &path, GPU, Value::String("software".into()))?,
            // Which GPU is for AE to say: the one it said stays.
            Some(true) if software_only(tx.stage()) => tx.clear_attr(&path, GPU)?,
            _ => {}
        }
        Ok(())
    }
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
        assert!(!software_only(&stage));
        for gpu in [false, true, true, false] {
            let choice = json!({"gpu_acceleration": gpu});
            reg.execute(&mut stage, &author, "project.set_settings", choice)
                .unwrap();
            assert_eq!(software_only(&stage), !gpu);
        }
    }
}
