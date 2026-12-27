//! OCIO effect parameters select processors from the configuration of the project where OCIO
//! manages its colours, else from the one `$OCIO` names or BAE's built-in spaces.
use crate::effects::lut::ocio_effect;
use crate::{Builtin, catalog::DefBuilder, params::Params, rust_builtin};
use bae_color::ocio::{self, Config};
use bae_color::{CdlOp, ColorError, ColorOp, ColorTransform, OcioProject, builtin};
use bae_model::{EffectDef, ParamKind};
use bae_render::{EffectParams, RenderError};
use std::sync::OnceLock;

/// The menu's spaces. (HLG is light of the scene here, as it always was.)
static SPACES: std::sync::LazyLock<[bae_color::ColorSpace; 26]> = std::sync::LazyLock::new(|| {
    builtin::ALL.map(|s| match s == builtin::REC2100_HLG {
        true => bae_color::ColorSpace {
            name: s.name,
            ..builtin::REC2100_HLG_SCENE
        },
        false => s,
    })
});
fn config() -> Result<Option<&'static Config>, RenderError> {
    static CONFIG: OnceLock<Result<Option<Config>, String>> = OnceLock::new();
    CONFIG
        .get_or_init(|| {
            std::env::var_os("OCIO")
                .filter(|p| !p.is_empty())
                .map(|p| Config::load(p.as_ref()))
                .transpose()
                .map_err(|e| e.to_string())
        })
        .as_ref()
        .map(Option::as_ref)
        .map_err(|e| RenderError::Other(e.clone()))
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Operation {
    Cdl,
    Space,
    Display,
    File,
    Look,
    Profile,
}
impl Operation {
    pub(crate) fn data_id(self) -> u32 {
        match self {
            Self::File => 5,
            Self::Cdl => 6,
            _ => 0,
        }
    }
    pub(crate) fn selection(self, def: &EffectDef, p: &EffectParams<'_>) -> [i64; 9] {
        let params = Params::new(def, p);
        std::array::from_fn(|i| {
            if self == Self::Profile && i == 8 {
                return i64::from(p.linear);
            }
            params.f(i as u32 + 1) as i64
        })
    }

    /// What it does in a project OCIO manages the colours of. A menu not chosen from is at the
    /// project's working space (After Effects 26.2.1).
    fn in_project(self, s: [i64; 9], project: &OcioProject) -> Result<ColorTransform, ColorError> {
        let config = ocio::config(&project.configuration)?;
        let space = |n: i64| match chosen_space(&config, n) {
            Chosen::Space(name) => Some(name),
            Chosen::Line => None,
            Chosen::Nothing => Some(project.working.as_str()).filter(|w| !w.is_empty()),
        };
        let to = match self {
            Self::Display => {
                let Some((display, view)) = chosen_view(&config, s[1], s[2]) else {
                    return Ok(ColorTransform::identity());
                };
                return match space(s[0]) {
                    Some(from) => config.display_view(from, display, view),
                    None => Ok(ColorTransform::identity()),
                };
            }
            Self::Look => space(s[2]),
            _ => space(s[1]),
        };
        let (Some(from), Some(to)) = (space(s[0]), to) else {
            return Ok(ColorTransform::identity());
        };
        match self {
            Self::Look if s[1] > 1 => {
                let look = config.look_names().nth((s[1] - 2) as usize);
                let look =
                    look.ok_or_else(|| ColorError::Unsupported("unknown OCIO look".into()))?;
                config.look_transform(from, look, to)
            }
            _ => config.processor(from, to),
        }
    }

    pub(crate) fn transform(
        self,
        bytes: &[u8],
        s: [i64; 9],
        project: Option<&OcioProject>,
    ) -> Result<ColorTransform, RenderError> {
        let inverse = matches!(self, Self::Display | Self::Look) && s[3] != 0;
        let grade = (|| -> Result<ColorTransform, ColorError> {
            if let Some(project) = project
                && matches!(self, Self::Space | Self::Display | Self::Look)
            {
                let t = self.in_project(s, project)?;
                return if inverse { t.inverse() } else { Ok(t) };
            }
            if self == Self::Profile {
                return crate::categories::utility::aliases::profile_processor(s);
            }
            if self == Self::Cdl {
                return cdl(bytes, s[1], s[2] != 0);
            }
            if self == Self::File {
                let t = bae_color::lutfile::from_embedded(bytes)?;
                return if s[1] != 0 { t.inverse() } else { Ok(t) };
            }
            let cfg = config().map_err(|e| ColorError::Io(e.to_string()))?;
            let fallback = |n: i64, len: usize| {
                usize::try_from(n.saturating_sub(1))
                    .ok()
                    .filter(|i| *i < len)
                    .unwrap_or(0)
            };
            let t = if let Some(c) = cfg {
                let space = |n: i64| {
                    c.colorspaces
                        .get(fallback(n, c.colorspaces.len()))
                        .map(|v| v.name.as_str())
                        .ok_or_else(|| ColorError::Unsupported("no OCIO color spaces".into()))
                };
                match self {
                    Self::Display => {
                        let display = c
                            .displays
                            .get(fallback(s[1], c.displays.len()))
                            .ok_or_else(|| ColorError::Unsupported("no OCIO displays".into()))?;
                        let names = view_names(c);
                        let name = names
                            .get(fallback(s[2], names.len()))
                            .copied()
                            .filter(|n| display.views.iter().any(|v| v.name == *n))
                            .or_else(|| display.views.first().map(|v| v.name.as_str()))
                            .ok_or_else(|| ColorError::Unsupported("no OCIO views".into()))?;
                        c.display_view(space(s[0])?, &display.name, name)?
                    }
                    Self::Look if s[1] > 1 => {
                        let name = c
                            .look_names()
                            .nth((s[1] - 2) as usize)
                            .ok_or_else(|| ColorError::Unsupported("unknown OCIO look".into()))?;
                        c.look_transform(space(s[0])?, name, space(s[2])?)?
                    }
                    _ => c.processor(
                        space(s[0])?,
                        space(if self == Self::Look { s[2] } else { s[1] })?,
                    )?,
                }
            } else if !(1..=builtin::ALL.len() as i64).contains(&s[0]) {
                // No input space chosen (AE's own default, or its projects'
                // 0): without an OCIO config AE leaves the picture alone
                // (26.2.1).
                return Ok(ColorTransform::identity());
            } else {
                let space = |n: i64| &SPACES[fallback(n, builtin::ALL.len())];
                let dst = match self {
                    Self::Look => space(s[2]),
                    Self::Display => match s[1] {
                        2 => &builtin::DISPLAY_P3,
                        3 => &builtin::REC709_GAMMA24,
                        _ => &builtin::SRGB,
                    },
                    _ => space(s[1]),
                };
                space(s[0]).transform_to(dst)?
            };
            if inverse { t.inverse() } else { Ok(t) }
        })();
        grade.map_err(|e| RenderError::Other(e.to_string()))
    }
}
/// What a menu of colour spaces has at `n` (from 1): the configuration's roles, a line, then its
/// spaces, all in its order (After Effects 26.2.1).
enum Chosen<'a> {
    Space(&'a str),
    Line,
    Nothing,
}

fn chosen_space(config: &Config, n: i64) -> Chosen<'_> {
    let roles = config.roles.len();
    let Some(i) = usize::try_from(n - 1).ok() else {
        return Chosen::Nothing;
    };
    match i {
        i if i < roles => Chosen::Space(&config.roles[i].1),
        i if i == roles => Chosen::Line,
        i => match config.colorspaces.get(i - roles - 1) {
            Some(space) => Chosen::Space(&space.name),
            None => Chosen::Nothing,
        },
    }
}

/// The display at `display` and its view at `view` (from 1), of those the configuration offers.
fn chosen_view(config: &Config, display: i64, view: i64) -> Option<(&str, &str)> {
    let views = config.views();
    let name = nth_or_first(&display_names(config), display)?;
    let of_it: Vec<_> = views.into_iter().filter(|(d, _)| *d == name).collect();
    nth_or_first(&of_it, view)
}

fn nth_or_first<T: Copy>(all: &[T], n: i64) -> Option<T> {
    let i = usize::try_from(n - 1).ok();
    i.and_then(|i| all.get(i)).or_else(|| all.first()).copied()
}

fn display_names(config: &Config) -> Vec<&str> {
    let mut out: Vec<&str> = Vec::new();
    for (display, _) in config.views() {
        if !out.contains(&display) {
            out.push(display);
        }
    }
    out
}

/// The menu of parameter `param` of the OCIO effect `match_name` in a project of `project`, and
/// the item it is at with the value `n`; `display`: the value of its display. `None`: it has no
/// menu of the configuration's.
pub fn ocio_menu(
    match_name: &str,
    param: u32,
    project: &OcioProject,
    (n, display): (i64, i64),
) -> Option<(Vec<String>, i64)> {
    let config = ocio::config(&project.configuration).ok()?;
    let is = match_name.strip_prefix("ADBE OCIO ")?;
    match (is, param) {
        ("Color Space Transform", 1 | 2) | ("Display Transform", 1) | ("Look Transform", 1 | 3) => {
            let roles = config
                .roles
                .iter()
                .map(|(role, space)| format!("{role}: {space}"));
            let spaces = config.colorspaces.iter().map(|s| config.label(&s.name));
            let items: Vec<String> = roles.chain(["(-".to_owned()]).chain(spaces).collect();
            let at = match chosen_space(&config, n) {
                Chosen::Nothing => {
                    let own = config
                        .colorspaces
                        .iter()
                        .position(|s| s.name == project.working);
                    own.map_or(0, |i| (config.roles.len() + 2 + i) as i64)
                }
                _ => n,
            };
            Some((items, at))
        }
        ("Display Transform", 2) => {
            let names = display_names(&config);
            let at = if (1..=names.len() as i64).contains(&n) {
                n
            } else {
                1
            };
            Some((names.into_iter().map(str::to_owned).collect(), at))
        }
        ("Display Transform", 3) => {
            let display = nth_or_first(&display_names(&config), display)?;
            let views = config.views().into_iter().filter(|(d, _)| *d == display);
            let views: Vec<String> = views.map(|(_, v)| v.to_owned()).collect();
            let at = if (1..=views.len() as i64).contains(&n) {
                n
            } else {
                1
            };
            Some((views, at))
        }
        ("Look Transform", 2) => {
            let looks = config.look_names().map(str::to_owned);
            let looks: Vec<String> = std::iter::once("None".to_owned()).chain(looks).collect();
            let at = if (1..=looks.len() as i64).contains(&n) {
                n
            } else {
                1
            };
            Some((looks, at))
        }
        _ => None,
    }
}

fn view_names(config: &Config) -> Vec<&str> {
    let mut views = Vec::new();
    for v in config.displays.iter().flat_map(|d| &d.views) {
        if !views.contains(&v.name.as_str()) {
            views.push(v.name.as_str());
        }
    }
    views
}
fn cdl(bytes: &[u8], index: i64, inverse: bool) -> Result<ColorTransform, ColorError> {
    let error = |s: &str| ColorError::Parse {
        what: "ASC CDL".into(),
        message: s.into(),
    };
    let data = bytes.splitn(2, |b| *b == 0).nth(1).unwrap_or(bytes);
    let text = std::str::from_utf8(data).map_err(|_| error("expected UTF-8 XML"))?;
    let doc = roxmltree::Document::parse(text).map_err(|e| error(&e.to_string()))?;
    let correction = doc
        .descendants()
        .filter(|n| n.is_element() && n.tag_name().name() == "ColorCorrection")
        .nth(index.saturating_sub(1).max(0) as usize)
        .ok_or_else(|| error("missing ColorCorrection"))?;
    let values = |tag: &str| -> Result<Option<Vec<f64>>, ColorError> {
        correction
            .descendants()
            .find(|n| n.tag_name().name() == tag)
            .map(|n| {
                n.text()
                    .unwrap_or("")
                    .split_whitespace()
                    .map(|x| {
                        x.parse::<f64>()
                            .ok()
                            .filter(|v| v.is_finite())
                            .ok_or_else(|| error(tag))
                    })
                    .collect()
            })
            .transpose()
    };
    let triple = |name: &str, default: [f64; 3]| -> Result<[f64; 3], ColorError> {
        values(name)?
            .map(|v| v.try_into().map_err(|_| error(name)))
            .unwrap_or(Ok(default))
    };
    let sat = values("Saturation")?.unwrap_or_else(|| vec![1.]);
    let [saturation] = sat.as_slice() else {
        return Err(error("Saturation"));
    };
    Ok(ColorTransform::from_ops([ColorOp::Cdl(CdlOp {
        slope: triple("Slope", [1.; 3])?,
        offset: triple("Offset", [0.; 3])?,
        power: triple("Power", [1.; 3])?,
        saturation: *saturation,
        clamp: true,
        inverse,
    })]))
}
pub(crate) fn entries() -> Vec<Builtin> {
    let cfg = config().ok().flatten();
    let spaces = cfg
        .map(|c| {
            c.colorspaces
                .iter()
                .map(|s| s.name.as_str())
                .collect::<Vec<_>>()
        })
        .unwrap_or_else(|| SPACES.iter().map(|s| s.name.as_ref()).collect());
    let displays = cfg
        .map(|c| {
            c.displays
                .iter()
                .map(|s| s.name.as_str())
                .collect::<Vec<_>>()
        })
        .unwrap_or_else(|| vec!["sRGB", "Display P3", "Rec.709"]);
    let views = cfg.map(view_names).unwrap_or_else(|| vec!["Standard"]);
    let mut looks = vec!["None"];
    if let Some(c) = cfg {
        looks.extend(c.look_names());
    }
    [
        (
            Operation::Cdl,
            "OCIO CDL Transform",
            "OCIO CDL 变换",
            "ADBE OCIO CDL Transform",
            "ocio-cdl-transform",
        ),
        (
            Operation::Space,
            "OCIO Color Space Transform",
            "OCIO 颜色空间变换",
            "ADBE OCIO Color Space Transform",
            "ocio-color-space-transform",
        ),
        (
            Operation::Display,
            "OCIO Display Transform",
            "OCIO 显示变换",
            "ADBE OCIO Display Transform",
            "ocio-display-transform",
        ),
        (
            Operation::File,
            "OCIO File Transform",
            "OCIO 文件转换",
            "ADBE OCIO FILE Transform",
            "ocio-file-transform",
        ),
        (
            Operation::Look,
            "OCIO Look Transform",
            "OCIO 外观变换",
            "ADBE OCIO Look Transform",
            "ocio-look-transform",
        ),
    ]
    .into_iter()
    .map(|(op, en, zh, mn, id)| {
        let mut b = DefBuilder::new(mn, en, "Color Correction");
        let info = match op {
            Operation::Cdl | Operation::File => {
                b.push(1, "File", "文件", ParamKind::Button, None);
                let inv = if op == Operation::Cdl {
                    b = b.int(2, "CCCID", "CCCID", 1, [1, 1]);
                    3
                } else {
                    2
                };
                b = b
                    .checkbox(inv, "Inverse transform", "逆向变换", false)
                    .checkbox(inv + 1, " ", " ", false);
                inv + 2
            }
            Operation::Profile => unreachable!("registered as a utility alias"),
            Operation::Space | Operation::Look | Operation::Display => {
                b = b.popup(1, "Input Color Space", "输入色彩空间", 1, &spaces);
                match op {
                    Operation::Space => {
                        b = b.popup(2, "Output Color Space", "输出色彩空间：", 1, &spaces)
                    }
                    Operation::Look => {
                        b = b
                            .popup(2, "Look", "Look", 1, &looks)
                            .popup(3, "Output Color Space", "输出色彩空间：", 1, &spaces)
                            .checkbox(4, "Inverse transform", "逆向变换", false)
                    }
                    _ => {
                        b = b
                            .popup(2, "Display Device", "显示设备", 1, &displays)
                            .popup(3, "View Transform", "视图变换", 1, &views)
                            .checkbox(4, "Inverse transform", "逆向变换", false)
                    }
                }
                let reset = if op == Operation::Space { 3 } else { 5 };
                b = b.checkbox(reset, "Reset Control", "重置控制", false);
                reset + 1
            }
        };
        b.push(info, "Information", "信息", ParamKind::Button, None);
        if op.data_id() != 0 {
            b.push(op.data_id(), " ", " ", ParamKind::ArbitraryData, None);
        }
        let (mut def, labels) = b.build();
        // AE records opaque menu tokens for its config-dependent defaults.
        // An unresolved token selects the config's first space.
        let token = match op {
            Operation::Space => Some(954204852),
            Operation::Display => Some(522),
            Operation::Look => Some(527),
            _ => None,
        };
        if let Some(token) = token {
            def.params[0].default = Some(bae_model::Value::Int(token));
        }
        if matches!(op, Operation::Space | Operation::Look) {
            let id = if op == Operation::Space { 2 } else { 3 };
            if let Some(p) = def.params.iter_mut().find(|p| p.id == id) {
                p.default = Some(bae_model::Value::Int(0));
            }
        }
        for p in &mut def.params {
            p.flags.hidden = p.name.trim().is_empty();
        }
        rust_builtin(
            (ocio_effect(def, op), labels),
            id,
            zh,
            &["OpenColorIO", "OCIO", zh],
        )
    })
    .collect()
}

/// Validate and embed a selected CDL or LUT file for the OCIO effect controls.
pub fn embed_color_file(path: &std::path::Path, is_cdl: bool) -> Result<Vec<u8>, ColorError> {
    if !is_cdl {
        return bae_color::lutfile::embed(path);
    }
    let text = std::fs::read_to_string(path).map_err(|e| ColorError::Io(e.to_string()))?;
    let mut data = path
        .file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .as_bytes()
        .to_vec();
    data.push(0);
    data.extend_from_slice(text.as_bytes());
    cdl(&data, 1, false)?;
    Ok(data)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn selected_cdl_grade_round_trips() {
        let data=b"<ColorCorrectionCollection><ColorCorrection/><ColorCorrection><SOPNode><Slope>2 1 1</Slope></SOPNode></ColorCorrection></ColorCorrectionCollection>";
        let input = [0.2, 0.3, 0.4];
        let result = cdl(data, 2, false).unwrap().apply_f64(input);
        assert_eq!(result, [0.4, 0.3, 0.4]);
        assert_eq!(cdl(data, 2, true).unwrap().apply_f64(result), input);
    }

    fn aces_12() -> OcioProject {
        OcioProject {
            configuration: "ACES 1.2".into(),
            working: "ACES - ACEScg".into(),
            read: 0,
        }
    }

    /// The menus in a project of ACES 1.2 that works in ACEScg, as After Effects 26.2.1 has them.
    #[test]
    fn menus_are_the_projects_configuration() {
        let project = aces_12();
        let menu = |effect: &str, param, n| {
            let name = format!("ADBE OCIO {effect} Transform");
            ocio_menu(&name, param, &project, (n, 1)).unwrap()
        };
        let (items, at) = menu("Color Space", 1, 0);
        assert_eq!((items.len(), at), (365, 17));
        assert_eq!(items[0], "color_picking: Output - sRGB");
        assert_eq!(items[11], "(-");
        assert_eq!(items[16], "ACES/ACES - ACEScg");
        assert_eq!(menu("Color Space", 2, 13).1, 13);
        let (displays, views) = (menu("Display", 2, 1).0, menu("Display", 3, 22));
        assert_eq!(displays, ["ACES"]);
        assert_eq!((views.0.len(), views.1), (26, 22));
        assert_eq!(views.0[21], "Rec.709");
        assert!(ocio_menu("ADBE OCIO CDL Transform", 2, &project, (1, 1)).is_none());
    }

    /// 0.18, 0.5, 0.9 through them, by the numbers in those menus, as After Effects 26.2.1 draws
    /// it (`sampleImage`, 32 bits per channel).
    #[test]
    fn projects_of_ocio_are_after_effects() {
        let project = aces_12();
        let measured: [(Operation, [i64; 4], [f64; 3]); 9] = [
            (
                Operation::Space,
                [1, 17, 0, 0],
                [0.194178, 0.295198, 1.51362],
            ),
            (
                Operation::Space,
                [2, 17, 0, 0],
                [0.0105516, 0.514061, 66.1648],
            ),
            (
                Operation::Space,
                [4, 17, 0, 0],
                [0.0281644, 0.315378, 2.52013],
            ),
            (Operation::Space, [12, 17, 0, 0], [0.18, 0.5, 0.9]),
            (Operation::Space, [0, 0, 0, 0], [0.18, 0.5, 0.9]),
            (
                Operation::Space,
                [17, 13, 0, 0],
                [0.343003, 0.523879, 0.902368],
            ),
            (
                Operation::Space,
                [17, 16, 0, 0],
                [0.417412, 0.488889, 0.530744],
            ),
            (Operation::Display, [0, 1, 22, 0], [0.0, 0.683100, 0.813331]),
            (Operation::Look, [0, 1, 0, 0], [0.18, 0.5, 0.9]),
        ];
        for (operation, chosen, ae) in measured {
            let mut selection = [0; 9];
            selection[..4].copy_from_slice(&chosen);
            let to = operation.transform(&[], selection, Some(&project)).unwrap();
            let got = to.apply_f64([0.18, 0.5, 0.9]);
            // (ACESproxy, the 16th, is of 10-bit codes: AE's table of it has their steps.)
            let close = if chosen[1] == 16 {
                1.0 / 1023.0
            } else {
                0.0005
            };
            for (got, ae) in got.iter().zip(ae) {
                let near = (got - ae).abs() < close * ae.abs().max(1.0);
                assert!(near, "{operation:?} {chosen:?}: {got}, AE {ae}");
            }
        }
    }
}
