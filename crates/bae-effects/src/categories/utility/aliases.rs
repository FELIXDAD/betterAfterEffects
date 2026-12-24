use crate::catalog::DefBuilder;
use crate::{
    Builtin,
    categories::color::ocio::Operation,
    effects::lut::ocio_effect,
    effects::sampled::{Sampled, Shader, unchanged},
    gpu,
    params::Params,
    rust_builtin,
};
use bae_gpu::wgpu;
use bae_render::{IRect, RenderError};
use std::sync::Arc;

static GROW_BOUNDS: Shader = Shader {
    label: "bae.effects/grow_bounds",
    source: &[
        bae_gpu::wgsl!("../../effects/sampled.wgsl"),
        bae_gpu::wgsl!("grow_bounds.wgsl"),
    ],
};

static CINEON: Shader = Shader {
    label: "bae.effects/cineon",
    source: &[
        bae_gpu::wgsl!("../../effects/sampled.wgsl"),
        bae_gpu::wgsl!("cineon.wgsl"),
    ],
};

pub(super) fn prewarm(rt: &gpu::Runtime, format: wgpu::TextureFormat) -> Result<(), RenderError> {
    GROW_BOUNDS.kernel(rt, format)?;
    CINEON.kernel(rt, format)?;
    Ok(())
}

/// AE grows the layer's buffer by Pixels on every side (at the render scale),
/// so effects after it can draw outside the original bounds.
fn grown(v: Params<'_>, input: IRect) -> IRect {
    input.inflate((v.f(1).max(0.) * v.p.scale).ceil() as i32)
}

pub(crate) fn cineon_converter() -> Builtin {
    let mut b = DefBuilder::new("ADBE Cineon Converter2", "Cineon Converter", "Utility");
    b = b.popup(
        1,
        "Conversion Type",
        "转换类型",
        2,
        &["Linear to Log", "Log to Linear", "Log to Log"],
    );
    b = b.slider(
        2,
        "10 Bit Black Point",
        "10 位黑场",
        95.0,
        [0.0, 1023.0],
        [0.0, 1023.0],
        2,
        "none",
    );
    b = b.slider(
        8,
        "Internal Black Point",
        "内部黑场",
        0.,
        [0., 1.],
        [0., 1.],
        3,
        "none",
    );
    b = b.slider(
        4,
        "10 Bit White Point",
        "10 位白场",
        685.0,
        [0.0, 1023.0],
        [0.0, 1023.0],
        2,
        "none",
    );
    b = b.slider(
        9,
        "Internal White Point",
        "内部白场",
        1.,
        [0., 1.],
        [0., 1.],
        3,
        "none",
    );
    b = b.slider(
        6,
        "Gamma",
        "灰度系数",
        1.699997,
        [0.009995, 5.0],
        [0.009995, 5.0],
        2,
        "none",
    );
    b = b.slider(
        7,
        "Highlight Rolloff",
        "高光滤除",
        20.0,
        [0.0, 150.0],
        [0.0, 150.0],
        2,
        "none",
    );
    let (def, labels) = b.build();
    let mut effect = rust_builtin(
        (
            Arc::new(Sampled {
                def,
                shader: &CINEON,
                mode: 0,
                inputs: &[],
                read: unchanged,
                bounds: unchanged,
                lights: None,
            }),
            labels,
        ),
        "cineon-converter",
        "Cineon 转换器",
        &["胶片", "对数"],
    );
    effect.info.param_options_zh.push((
        1,
        ["线性到对数", "对数到线性", "对数到对数"]
            .map(str::to_owned)
            .to_vec(),
    ));
    effect
}

/// The menu `profiles`: those BAE cannot have say so.
fn noted(profiles: &[&str]) -> Vec<String> {
    let note = |p: &&str| match super::profiles::is_measured(p) {
        true => format!("{p} (not available)"),
        false => (*p).to_owned(),
    };
    profiles.iter().map(note).collect()
}

fn texts(all: &[String]) -> Vec<&str> {
    all.iter().map(String::as_str).collect()
}

fn color_profile_converter() -> Builtin {
    let mut b = DefBuilder::new(
        "ADBE ProfileToProfile",
        "Color Profile Converter",
        "Utility",
    );
    let (inputs, outputs) = (noted(INPUT_PROFILES), noted(OUTPUT_PROFILES));
    b = b.popup(1, "Input Profile", "输入配置文件", 1, &texts(&inputs));
    b = b.checkbox(2, "Linearize Input Profile", "线性化输入配置文件", false);
    b = b.popup(3, "Output Profile", "输出配置文件", 1, &texts(&outputs));
    b = b.checkbox(4, "Linearize Output Profile", "线性化输出配置文件", false);
    b = b.popup(
        5,
        "Intent",
        "意图",
        3,
        &[
            "Perceptual",
            "Saturation",
            "Relative Colorimetric",
            "Absolute Colorimetric",
        ],
    );
    b = b.checkbox(6, "Use Black Point Compensation", "使用黑场补偿", true);
    b = b.popup(
        7,
        "Scene-ref. Profile Compensation",
        "场景参考配置文件补偿",
        1,
        &["Use Project Setting", "On", "Off"],
    );
    let (def, labels) = b.build();
    let mut effect = rust_builtin(
        (ocio_effect(def, Operation::Profile), labels),
        "color-profile-converter",
        "颜色配置文件转换器",
        &["色彩管理"],
    );
    effect.info.param_options_zh.push((
        1,
        INPUT_PROFILES
            .iter()
            .map(|v| {
                match *v {
                    "Project Working Space" => "项目工作空间",
                    "Embedded" => "嵌入",
                    other if super::profiles::is_measured(other) => {
                        return format!("{other}（不可用）");
                    }
                    other => other,
                }
                .to_owned()
            })
            .collect(),
    ));
    effect.info.param_options_zh.push((
        3,
        OUTPUT_PROFILES
            .iter()
            .map(|v| {
                match *v {
                    "Project Working Space" => "项目工作空间",
                    "Embedded" => "嵌入",
                    other if super::profiles::is_measured(other) => {
                        return format!("{other}（不可用）");
                    }
                    other => other,
                }
                .to_owned()
            })
            .collect(),
    ));
    effect.info.param_options_zh.push((
        5,
        ["感性", "饱和度", "相对色度分析", "绝对色度分析"]
            .map(str::to_owned)
            .to_vec(),
    ));
    effect.info.param_options_zh.push((
        7,
        ["使用项目设置", "打开", "关闭"].map(str::to_owned).to_vec(),
    ));
    effect
}

pub(super) fn grow_bounds() -> Builtin {
    let mut b = DefBuilder::new("ADBE GROW BOUNDS", "Grow Bounds", "Utility");
    b = b.slider(
        1,
        "Pixels",
        "像素",
        10.0,
        [0.0, 10000.0],
        [0.0, 10000.0],
        2,
        "none",
    );
    let (def, labels) = b.build();
    rust_builtin(
        (
            Arc::new(Sampled {
                lights: None,
                def,
                shader: &GROW_BOUNDS,
                mode: 0,
                inputs: &[],
                read: unchanged,
                bounds: grown,
            }),
            labels,
        ),
        "grow-bounds",
        "范围扩散",
        &["范围扩散"],
    )
}

pub(crate) fn entries() -> Vec<Builtin> {
    vec![color_profile_converter()]
}

const INPUT_PROFILES: &[&str] = &[
    "Project Working Space",
    "(-",
    "Adobe RGB (1998)",
    "Apple RGB",
    "ColorMatch RGB",
    "image P3",
    "ProPhoto RGB",
    "sRGB IEC61966-2.1",
    "(-",
    "Fujifilm ETERNA 250 Printing Density (by Adobe)",
    "Fujifilm ETERNA 250D Printing Density (by Adobe)",
    "Fujifilm ETERNA 400 Printing Density (by Adobe)",
    "Fujifilm ETERNA 500 Printing Density (by Adobe)",
    "Fujifilm ETERNA Vivid 160 Printing Density (by Adobe)",
    "Fujifilm F-125 Printing Density (by Adobe)",
    "Fujifilm F-64D Printing Density (by Adobe)",
    "Fujifilm REALA 500D Printing Density (by Adobe)",
    "Kodak 5205/7205 Printing Density (by Adobe)",
    "Kodak 5218/7218 Printing Density (by Adobe)",
    "Kodak 5229/7229 Printing Density (by Adobe)",
    "Universal Camera Film Printing Density",
    "ACEScct",
    "ARRI LogC3 Wide Color Gamut - EI 1000",
    "ARRI LogC3 Wide Color Gamut - EI 1280",
    "ARRI LogC3 Wide Color Gamut - EI 160",
    "ARRI LogC3 Wide Color Gamut - EI 1600",
    "ARRI LogC3 Wide Color Gamut - EI 200",
    "ARRI LogC3 Wide Color Gamut - EI 250",
    "ARRI LogC3 Wide Color Gamut - EI 320",
    "ARRI LogC3 Wide Color Gamut - EI 400",
    "ARRI LogC3 Wide Color Gamut - EI 500",
    "ARRI LogC3 Wide Color Gamut - EI 640",
    "ARRI LogC3 Wide Color Gamut - EI 800",
    "ARRI WCG Preview LUT for P3",
    "ARRI WCG Preview LUT for P3D65",
    "ARRI WCG Preview LUT for Rec. 709",
    "ARRIFLEX D-20 Daylight Log (by Adobe)",
    "ARRIFLEX D-20 Tungsten Log (by Adobe)",
    "Canon Cinema CLog2",
    "Canon Cinema CLog3",
    "Panasonic V-Gamut V-Log",
    "Panavision Genesis Tungsten Log (by Adobe)",
    "Rec.709 V-Log",
    "Sony S-Gamut3.Cine/S-Log3",
    "Sony S-Gamut3/S-Log3",
    "Viper FilmStream Daylight Log (by Adobe)",
    "Viper FilmStream Tungsten Log (by Adobe)",
    "Fujifilm 3510 (RDI) Theater Preview (by Adobe)",
    "Fujifilm 3513DI (RDI) Theater Preview (by Adobe)",
    "Fujifilm 3521XD (RDI) Theater Preview (by Adobe)",
    "Kodak 2383 Theater Preview 2 (by Adobe)",
    "Kodak 2393 Theater Preview 2 (by Adobe)",
    "Kodak 2395 Theater Preview 2 (by Adobe)",
    "(-",
    "ACES Academy Color Encoding Specification SMPTE ST 2065-1",
    "ACEScct",
    "ACEScg ACES Working Space AMPAS S-2014-004",
    "ARRI LogC3 Wide Color Gamut - EI 1000",
    "ARRI LogC3 Wide Color Gamut - EI 1280",
    "ARRI LogC3 Wide Color Gamut - EI 160",
    "ARRI LogC3 Wide Color Gamut - EI 1600",
    "ARRI LogC3 Wide Color Gamut - EI 200",
    "ARRI LogC3 Wide Color Gamut - EI 250",
    "ARRI LogC3 Wide Color Gamut - EI 320",
    "ARRI LogC3 Wide Color Gamut - EI 400",
    "ARRI LogC3 Wide Color Gamut - EI 500",
    "ARRI LogC3 Wide Color Gamut - EI 640",
    "ARRI LogC3 Wide Color Gamut - EI 800",
    "ARRI WCG Preview LUT for P3",
    "ARRI WCG Preview LUT for P3D65",
    "ARRI WCG Preview LUT for Rec. 709",
    "ARRIFLEX D-20 Daylight Log (by Adobe)",
    "ARRIFLEX D-20 Tungsten Log (by Adobe)",
    "Canon Cinema CLog2",
    "Canon Cinema CLog3",
    "CIE RGB",
    "DCDM X'Y'Z' D55 Gamma 2.6",
    "DCDM X'Y'Z' D60 Gamma 2.6",
    "DCDM X'Y'Z' D65 Gamma 2.6",
    "DCDM X'Y'Z' DCI Gamma 2.6",
    "e-sRGB",
    "Fujifilm 3510 (RDI) Theater Preview (by Adobe)",
    "Fujifilm 3513DI (RDI) Theater Preview (by Adobe)",
    "Fujifilm 3521XD (RDI) Theater Preview (by Adobe)",
    "Fujifilm ETERNA 250 Printing Density (by Adobe)",
    "Fujifilm ETERNA 250D Printing Density (by Adobe)",
    "Fujifilm ETERNA 400 Printing Density (by Adobe)",
    "Fujifilm ETERNA 500 Printing Density (by Adobe)",
    "Fujifilm ETERNA Vivid 160 Printing Density (by Adobe)",
    "Fujifilm F-125 Printing Density (by Adobe)",
    "Fujifilm F-64D Printing Density (by Adobe)",
    "Fujifilm REALA 500D Printing Density (by Adobe)",
    "HDTV (Rec. 709) 16-235",
    "Kodak 2383 Theater Preview 2 (by Adobe)",
    "Kodak 2393 Theater Preview 2 (by Adobe)",
    "Kodak 2395 Theater Preview 2 (by Adobe)",
    "Kodak 5205/7205 Printing Density (by Adobe)",
    "Kodak 5218/7218 Printing Density (by Adobe)",
    "Kodak 5229/7229 Printing Density (by Adobe)",
    "P3 D55 Gamma 2.6",
    "P3 D60 Gamma 2.6",
    "P3 D65 Gamma 2.4",
    "P3 D65 Gamma 2.6",
    "P3 D65 PQ",
    "P3 D65 PQ W100",
    "P3 D65 PQ W203",
    "P3 D65 PQ W300",
    "P3 DCI Gamma 2.6",
    "P3 DCI PQ",
    "PAL/SECAM",
    "Panasonic V-Gamut V-Log",
    "Panavision Genesis Tungsten Log (by Adobe)",
    "Rec.2020 Gamma 2.4",
    "Rec.2100 HLG Scene W100",
    "Rec.2100 HLG Scene W63",
    "Rec.2100 HLG Scene W75",
    "Rec.2100 HLG Scene W81",
    "Rec.2100 HLG W100",
    "Rec.2100 HLG W1000",
    "Rec.2100 HLG W203",
    "Rec.2100 HLG W300",
    "Rec.2100 PQ",
    "Rec.2100 PQ W100",
    "Rec.2100 PQ W10000",
    "Rec.2100 PQ W203",
    "Rec.2100 PQ W300",
    "Rec.601 NTSC Gamma 2.4",
    "Rec.601 PAL Gamma 2.4",
    "Rec.709 Gamma 2.4",
    "Rec.709 HLG Scene W100",
    "Rec.709 HLG Scene W63",
    "Rec.709 HLG Scene W75",
    "Rec.709 HLG Scene W81",
    "Rec.709 PQ",
    "Rec.709 PQ W100",
    "Rec.709 PQ W203",
    "Rec.709 PQ W300",
    "Rec.709 V-Log",
    "ROMM-RGB",
    "SDTV NTSC 16-235",
    "SDTV PAL 16-235",
    "SMPTE-C",
    "Sony S-Gamut3.Cine/S-Log3",
    "Sony S-Gamut3/S-Log3",
    "Universal Camera Film Printing Density",
    "Viper FilmStream Daylight Log (by Adobe)",
    "Viper FilmStream Tungsten Log (by Adobe)",
    "Wide Gamut RGB",
    "* wscRGB",
    "* wsRGB",
    "(-",
    "Embedded",
];

const OUTPUT_PROFILES: &[&str] = &[
    "Project Working Space",
    "(-",
    "Adobe RGB (1998)",
    "Apple RGB",
    "ColorMatch RGB",
    "image P3",
    "ProPhoto RGB",
    "sRGB IEC61966-2.1",
    "(-",
    "Fujifilm ETERNA 250 Printing Density (by Adobe)",
    "Fujifilm ETERNA 250D Printing Density (by Adobe)",
    "Fujifilm ETERNA 400 Printing Density (by Adobe)",
    "Fujifilm ETERNA 500 Printing Density (by Adobe)",
    "Fujifilm ETERNA Vivid 160 Printing Density (by Adobe)",
    "Fujifilm F-125 Printing Density (by Adobe)",
    "Fujifilm F-64D Printing Density (by Adobe)",
    "Fujifilm REALA 500D Printing Density (by Adobe)",
    "Kodak 5205/7205 Printing Density (by Adobe)",
    "Kodak 5218/7218 Printing Density (by Adobe)",
    "Kodak 5229/7229 Printing Density (by Adobe)",
    "Universal Camera Film Printing Density",
    "ACEScct",
    "ARRI LogC3 Wide Color Gamut - EI 1000",
    "ARRI LogC3 Wide Color Gamut - EI 1280",
    "ARRI LogC3 Wide Color Gamut - EI 160",
    "ARRI LogC3 Wide Color Gamut - EI 1600",
    "ARRI LogC3 Wide Color Gamut - EI 200",
    "ARRI LogC3 Wide Color Gamut - EI 250",
    "ARRI LogC3 Wide Color Gamut - EI 320",
    "ARRI LogC3 Wide Color Gamut - EI 400",
    "ARRI LogC3 Wide Color Gamut - EI 500",
    "ARRI LogC3 Wide Color Gamut - EI 640",
    "ARRI LogC3 Wide Color Gamut - EI 800",
    "ARRI WCG Preview LUT for P3",
    "ARRI WCG Preview LUT for P3D65",
    "ARRI WCG Preview LUT for Rec. 709",
    "ARRIFLEX D-20 Daylight Log (by Adobe)",
    "ARRIFLEX D-20 Tungsten Log (by Adobe)",
    "Canon Cinema CLog2",
    "Canon Cinema CLog3",
    "Panasonic V-Gamut V-Log",
    "Panavision Genesis Tungsten Log (by Adobe)",
    "Rec.709 V-Log",
    "Sony S-Gamut3.Cine/S-Log3",
    "Sony S-Gamut3/S-Log3",
    "Viper FilmStream Daylight Log (by Adobe)",
    "Viper FilmStream Tungsten Log (by Adobe)",
    "(-",
    "ACES Academy Color Encoding Specification SMPTE ST 2065-1",
    "ACEScct",
    "ACEScg ACES Working Space AMPAS S-2014-004",
    "ARRI LogC3 Wide Color Gamut - EI 1000",
    "ARRI LogC3 Wide Color Gamut - EI 1280",
    "ARRI LogC3 Wide Color Gamut - EI 160",
    "ARRI LogC3 Wide Color Gamut - EI 1600",
    "ARRI LogC3 Wide Color Gamut - EI 200",
    "ARRI LogC3 Wide Color Gamut - EI 250",
    "ARRI LogC3 Wide Color Gamut - EI 320",
    "ARRI LogC3 Wide Color Gamut - EI 400",
    "ARRI LogC3 Wide Color Gamut - EI 500",
    "ARRI LogC3 Wide Color Gamut - EI 640",
    "ARRI LogC3 Wide Color Gamut - EI 800",
    "ARRI WCG Preview LUT for P3",
    "ARRI WCG Preview LUT for P3D65",
    "ARRI WCG Preview LUT for Rec. 709",
    "ARRIFLEX D-20 Daylight Log (by Adobe)",
    "ARRIFLEX D-20 Tungsten Log (by Adobe)",
    "Canon Cinema CLog2",
    "Canon Cinema CLog3",
    "CIE RGB",
    "DCDM X'Y'Z' D55 Gamma 2.6",
    "DCDM X'Y'Z' D60 Gamma 2.6",
    "DCDM X'Y'Z' D65 Gamma 2.6",
    "DCDM X'Y'Z' DCI Gamma 2.6",
    "e-sRGB",
    "Fujifilm 3510 (RDI) Theater Preview (by Adobe)",
    "Fujifilm 3513DI (RDI) Theater Preview (by Adobe)",
    "Fujifilm 3521XD (RDI) Theater Preview (by Adobe)",
    "Fujifilm ETERNA 250 Printing Density (by Adobe)",
    "Fujifilm ETERNA 250D Printing Density (by Adobe)",
    "Fujifilm ETERNA 400 Printing Density (by Adobe)",
    "Fujifilm ETERNA 500 Printing Density (by Adobe)",
    "Fujifilm ETERNA Vivid 160 Printing Density (by Adobe)",
    "Fujifilm F-125 Printing Density (by Adobe)",
    "Fujifilm F-64D Printing Density (by Adobe)",
    "Fujifilm REALA 500D Printing Density (by Adobe)",
    "HDTV (Rec. 709) 16-235",
    "Kodak 2383 Theater Preview 2 (by Adobe)",
    "Kodak 2393 Theater Preview 2 (by Adobe)",
    "Kodak 2395 Theater Preview 2 (by Adobe)",
    "Kodak 5205/7205 Printing Density (by Adobe)",
    "Kodak 5218/7218 Printing Density (by Adobe)",
    "Kodak 5229/7229 Printing Density (by Adobe)",
    "P3 D55 Gamma 2.6",
    "P3 D60 Gamma 2.6",
    "P3 D65 Gamma 2.4",
    "P3 D65 Gamma 2.6",
    "P3 D65 PQ",
    "P3 D65 PQ W100",
    "P3 D65 PQ W203",
    "P3 D65 PQ W300",
    "P3 DCI Gamma 2.6",
    "P3 DCI PQ",
    "PAL/SECAM",
    "Panasonic V-Gamut V-Log",
    "Panavision Genesis Tungsten Log (by Adobe)",
    "Rec.2020 Gamma 2.4",
    "Rec.2100 HLG Scene W100",
    "Rec.2100 HLG Scene W63",
    "Rec.2100 HLG Scene W75",
    "Rec.2100 HLG Scene W81",
    "Rec.2100 HLG W100",
    "Rec.2100 HLG W1000",
    "Rec.2100 HLG W203",
    "Rec.2100 HLG W300",
    "Rec.2100 PQ",
    "Rec.2100 PQ W100",
    "Rec.2100 PQ W10000",
    "Rec.2100 PQ W203",
    "Rec.2100 PQ W300",
    "Rec.601 NTSC Gamma 2.4",
    "Rec.601 PAL Gamma 2.4",
    "Rec.709 Gamma 2.4",
    "Rec.709 HLG Scene W100",
    "Rec.709 HLG Scene W63",
    "Rec.709 HLG Scene W75",
    "Rec.709 HLG Scene W81",
    "Rec.709 PQ",
    "Rec.709 PQ W100",
    "Rec.709 PQ W203",
    "Rec.709 PQ W300",
    "Rec.709 V-Log",
    "ROMM-RGB",
    "SDTV NTSC 16-235",
    "SDTV PAL 16-235",
    "SMPTE-C",
    "Sony S-Gamut3.Cine/S-Log3",
    "Sony S-Gamut3/S-Log3",
    "Universal Camera Film Printing Density",
    "Viper FilmStream Daylight Log (by Adobe)",
    "Viper FilmStream Tungsten Log (by Adobe)",
    "Wide Gamut RGB",
    "* wscRGB",
    "* wsRGB",
    "(-",
    "Embedded",
];

/// Every profile of both menus.
#[cfg(test)]
pub(super) fn every_profile() -> impl Iterator<Item = &'static str> {
    let all = INPUT_PROFILES.iter().chain(OUTPUT_PROFILES).copied();
    all.filter(|p| *p != "(-")
}

/// Where `label` stands in the menus (from 1).
#[cfg(test)]
pub(super) fn places(label: &str) -> (Option<i64>, Option<i64>) {
    let at = |t: &[&str]| t.iter().position(|l| *l == label).map(|i| i as i64 + 1);
    (at(INPUT_PROFILES), at(OUTPUT_PROFILES))
}

/// Whether the menus' `label` can be converted.
#[cfg(test)]
pub(super) fn is_known(label: &str) -> bool {
    let (input, output) = places(label);
    let one = |s| profile_processor(s).is_ok();
    input.is_none_or(|i| one([i, 0, 1, 0, 3, 1, 1, 0, 0]))
        && output.is_none_or(|o| one([1, 0, o, 0, 3, 1, 1, 0, 0]))
}

// Cineon controls describe an OCIO LogAffineTransform. Code values are in
// 10-bit film density units; the black and white points anchor the linear side.
pub(crate) fn profile_processor(
    s: [i64; 9],
) -> Result<bae_color::ColorTransform, bae_color::ColorError> {
    use bae_color::{ColorError, ColorSpace, builtin as b};
    let name = |id: i64, table: &[&'static str]| -> &'static str {
        let at = id.saturating_sub(1) as usize;
        table.get(at).copied().unwrap_or("")
    };
    let choose =
        |id: i64, table: &[&'static str], linear: bool| -> Result<ColorSpace, ColorError> {
            let label = name(id, table);
            // (Without a working space AE takes the project's colours as Rec.709 of a display, and
            // without an embedded profile a layer's as Adobe RGB.)
            let space = if label == "Project Working Space" {
                match s[8] {
                    1 => b::SRGB_LINEAR,
                    _ => b::REC709_GAMMA24,
                }
            } else if label == "Embedded" || label == "Adobe RGB (1998)" {
                b::ADOBE_RGB
            } else if label == "image P3" {
                b::DISPLAY_P3
            } else if label.starts_with("sRGB") || label == "* wsRGB" {
                b::SRGB
            } else if label == "* wscRGB" {
                b::SRGB_LINEAR
            } else if label == "ACEScct" {
                b::ACESCCT
            } else if label.starts_with("ACEScg") {
                b::ACESCG
            } else if label.starts_with("ACES Academy") {
                b::ACES2065_1
            } else if label == "ARRI LogC3 Wide Color Gamut - EI 800" {
                b::LOGC3_AWG3
            } else if label == "Canon Cinema CLog3" {
                b::CLOG3_CINEMA_GAMUT
            } else if label == "Sony S-Gamut3.Cine/S-Log3" {
                b::SLOG3_SGAMUT3_CINE
            } else if label == "Sony S-Gamut3/S-Log3" {
                b::SLOG3_SGAMUT3
            } else if label == "Panasonic V-Gamut V-Log" {
                b::VLOG_VGAMUT
            } else if label == "Rec.709 Gamma 2.4" {
                b::REC709_GAMMA24
            } else if label == "Rec.2020 Gamma 2.4" {
                b::REC2020_GAMMA24
            } else if label == "Rec.2100 PQ" {
                b::REC2100_PQ
            } else if let Some(space) = super::profiles::space(label, linear) {
                return Ok(space);
            } else {
                return Err(ColorError::Unsupported(format!("ICC profile: {label}")));
            };
            Ok(if linear {
                space.linearized().unwrap_or(space)
            } else {
                space
            })
        };
    let input = choose(s[0], INPUT_PROFILES, s[1] != 0)?;
    let output = choose(s[2], OUTPUT_PROFILES, s[3] != 0)?;
    let scene = |id, table| super::profiles::is_scene(name(id, table));
    let (from, to) = (scene(s[0], INPUT_PROFILES), scene(s[2], OUTPUT_PROFILES));
    // 1: as the project says (AE's projects start with it on), 2: on, 3: off.
    if from == to || s[6] == 3 {
        return input.transform_to(&output);
    }
    let there = super::profiles::scene_to_display();
    // In the primaries of the one that is of a display.
    let (id, table) = if from {
        (s[2], OUTPUT_PROFILES)
    } else {
        (s[0], INPUT_PROFILES)
    };
    let light = choose(id, table, true)?;
    let middle = if from { there } else { there.inverse()? };
    let (first, last) = (input.transform_to(&light)?, light.transform_to(&output)?);
    Ok(first.then(&middle).then(&last))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn project_profile_and_grown_bounds() {
        let rgb = [0.2, 0.5, 0.8];
        assert_eq!(
            profile_processor([1, 0, 1, 0, 3, 1, 1, 0, 0])
                .unwrap()
                .apply_f64(rgb),
            rgb
        );
        let fx = grow_bounds().effect();
        assert!(fx.renders_pixels());
        let instance = bae_render::RenderEffect {
            path: bae_model::PrimPath::new("/fx").unwrap(),
            effect: "ADBE GROW BOUNDS".into(),
            enabled: true,
            params: vec![(1, bae_model::Value::Float(10.))],
        };
        let p = bae_render::EffectParams {
            scale: 0.5,
            ..bae_render::EffectParams::new(&instance)
        };
        assert_eq!(
            fx.output_bounds(&p, IRect::new(0, 0, 20, 20)),
            IRect::new(-5, -5, 25, 25)
        );
    }
}
