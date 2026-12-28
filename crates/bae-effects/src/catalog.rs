//! Catalog metadata for the "Effects & Presets" panel (12), the AE importer
//! (15) and agents: names, categories and search keywords in English and
//! Simplified Chinese, the AE matchNames each effect stands in for, and how it
//! is implemented.

use bae_model::{EffectDef, EffectParamDef, ParamFlags, ParamKind, Value};

/// How a built-in effect is implemented (plugin spec §19).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Form {
    /// An embedded declarative WGSL package, pixel style (fusable).
    DeclarativePixel,
    /// An embedded declarative WGSL package, compute style (multi-pass).
    DeclarativeCompute,
    /// A Rust `bae_render::Effect` with its own WGSL kernels.
    Rust,
}

/// One built-in effect as listed in the Effects & Presets panel.
#[derive(Clone, Debug, PartialEq)]
pub struct EffectInfo {
    /// Document identity (`Effect` prim `match_name`): the AE matchName for AE
    /// effects, so AE projects map 1:1 (`ADBE Gaussian Blur 2`).
    pub match_name: String,
    /// Contribution id inside the built-in plugin (`bae.effects/<id>`).
    pub full_id: String,
    /// English display name (AE's).
    pub name: String,
    /// Simplified Chinese display name (Adobe's official translation).
    pub name_zh: String,
    /// Category key (AE's English category, e.g. `Blur & Sharpen`).
    pub category: String,
    /// Search keywords, English and Chinese.
    pub keywords: Vec<String>,
    /// Implementation form.
    pub form: Form,
    /// Obsolete AE versions kept for old projects (listed under Obsolete).
    pub obsolete: bool,
    /// Chinese parameter names by parameter id.
    pub param_names_zh: Vec<(u32, String)>,
    /// Chinese popup options by parameter id (in option order).
    pub param_options_zh: Vec<(u32, Vec<String>)>,
}

impl EffectInfo {
    /// The Chinese parameter name of `id`, if translated.
    pub fn param_name_zh(&self, id: u32) -> Option<&str> {
        self.param_names_zh
            .iter()
            .find(|(i, _)| *i == id)
            .map(|(_, n)| n.as_str())
    }
}

/// Chinese name of an AE effect category (Adobe's official translations).
pub fn category_zh(category: &str) -> &'static str {
    match category {
        "3D Channel" => "3D 通道",
        "Audio" => "音频",
        "Layer Styles" => "图层样式",
        "Blur & Sharpen" => "模糊和锐化",
        "Channel" => "通道",
        "Color Correction" => "颜色校正",
        "Distort" => "扭曲",
        "Expression Controls" => "表达式控制",
        "Generate" => "生成",
        "Immersive Video" => "沉浸式视频",
        "Keying" => "抠像",
        "Matte" => "遮罩",
        "Noise & Grain" => "杂色和颗粒",
        "Obsolete" => "过时",
        "Perspective" => "透视",
        "Simulation" => "模拟",
        "Stylize" => "风格化",
        "Text" => "文本",
        "Time" => "时间",
        "Transition" => "过渡",
        // Those of the transitions between clips (`crate::transitions`).
        "Dissolve" => "溶解",
        "Slide" => "滑动",
        "Wipe" => "划出",
        "Utility" => "实用工具",
        _ => "其他",
    }
}

/// Builds the `EffectDef` of a Rust built-in effect. Parameter ids are AE
/// disk ids and get the AE parameter matchName `<matchName>-NNNN`.
pub(crate) struct DefBuilder {
    def: EffectDef,
    zh: Vec<(u32, String)>,
}

impl DefBuilder {
    pub fn new(match_name: &str, name: &str, category: &str) -> Self {
        Self {
            def: EffectDef {
                match_name: match_name.to_owned(),
                name: name.to_owned(),
                category: category.to_owned(),
                plugin: None,
                params: Vec::new(),
                thread_safe: true,
                gpu: true,
            },
            zh: Vec::new(),
        }
    }

    pub(crate) fn push(
        &mut self,
        id: u32,
        name: &str,
        zh: &str,
        kind: ParamKind,
        default: Option<Value>,
    ) {
        self.def.params.push(EffectParamDef {
            id,
            name: name.to_owned(),
            match_name: Some(format!("{}-{id:04}", self.def.match_name)),
            kind,
            default,
            flags: ParamFlags::default(),
        });
        self.zh.push((id, zh.to_owned()));
    }

    /// Float slider: `valid` range, `slider` range, decimals, display token
    /// (`none`, `percent`, `pixels`, `degrees`).
    #[allow(clippy::too_many_arguments)]
    pub fn slider(
        mut self,
        id: u32,
        name: &str,
        zh: &str,
        default: f64,
        valid: [f64; 2],
        slider: [f64; 2],
        precision: u8,
        display: &str,
    ) -> Self {
        self.push(
            id,
            name,
            zh,
            ParamKind::Slider {
                valid_min: valid[0],
                valid_max: valid[1],
                slider_min: slider[0],
                slider_max: slider[1],
                precision,
                integer: false,
                display: display.to_owned(),
            },
            Some(Value::Float(default)),
        );
        self
    }

    /// Marks captured point defaults measured on AE's 640 × 360 reference layer.
    pub(crate) fn reference_points(mut self) -> Self {
        for p in &mut self.def.params {
            if matches!(p.kind, ParamKind::Point) {
                p.flags.reference_point_default = true;
            }
        }
        self
    }

    /// Integer slider.
    pub fn int(mut self, id: u32, name: &str, zh: &str, default: i64, valid: [i64; 2]) -> Self {
        self.push(
            id,
            name,
            zh,
            ParamKind::Slider {
                valid_min: valid[0] as f64,
                valid_max: valid[1] as f64,
                slider_min: valid[0] as f64,
                slider_max: valid[1] as f64,
                precision: 0,
                integer: true,
                display: "none".to_owned(),
            },
            Some(Value::Int(default)),
        );
        self
    }

    pub fn checkbox(mut self, id: u32, name: &str, zh: &str, default: bool) -> Self {
        self.push(
            id,
            name,
            zh,
            ParamKind::Checkbox,
            Some(Value::Bool(default)),
        );
        self
    }

    /// Popup (1-based default).
    pub fn popup(mut self, id: u32, name: &str, zh: &str, default: i64, options: &[&str]) -> Self {
        self.push(
            id,
            name,
            zh,
            ParamKind::Popup {
                options: options.iter().map(|s| (*s).to_owned()).collect(),
            },
            Some(Value::Int(default)),
        );
        self
    }

    /// The last parameter.
    pub(crate) fn last(&mut self) -> &mut EffectParamDef {
        self.def.params.last_mut().expect("one was added")
    }

    /// Hides the last parameter from Effect Controls (data the effect keeps).
    pub(crate) fn hide_last(&mut self) {
        self.def.params.last_mut().unwrap().flags.hidden = true;
    }

    /// The last parameter's default is a fraction of the layer.
    pub(crate) fn relative_last(&mut self) {
        self.def.params.last_mut().unwrap().flags.relative_default = true;
    }

    /// Marks the last parameter as static, as for AE path selectors.
    pub(crate) fn static_param(mut self) -> Self {
        let flags = &mut self.def.params.last_mut().unwrap().flags;
        flags.cannot_animate = true;
        flags.cannot_time_vary = true;
        self
    }

    /// Gives the last parameter AE's own matchName (for parameters AE does not
    /// name `<effect>-NNNN`).
    pub(crate) fn ae_match_name(mut self, name: &str) -> Self {
        self.def.params.last_mut().unwrap().match_name = Some(name.to_owned());
        self
    }

    /// A same-comp layer reference. An unwritten default resolves to self.
    pub fn layer(mut self, id: u32, name: &str, zh: &str) -> Self {
        self.push(id, name, zh, ParamKind::Layer, None);
        let flags = &mut self.def.params.last_mut().unwrap().flags;
        flags.cannot_animate = true;
        flags.cannot_time_vary = true;
        self
    }

    /// The host's second menu for an image layer parameter. It has no AE disk ID.
    pub(crate) fn layer_stage(mut self, layer_id: u32) -> Self {
        self = self.popup(
            layer_stage_id(layer_id),
            "Input Stage",
            "输入阶段",
            1,
            &["Source", "Masks", "Effects & Masks"],
        );
        let stage = self.def.params.last_mut().unwrap();
        stage.match_name = None;
        stage.flags.cannot_animate = true;
        stage.flags.cannot_time_vary = true;
        // AE 26 shows it beside the layer menu, not as a row of its own.
        stage.flags.hidden = true;
        self
    }

    pub fn build(self) -> (EffectDef, Vec<(u32, String)>) {
        (self.def, self.zh)
    }
}

pub use bae_model::effect::layer_stage_id;

/// Where AE's Effect Controls write what a checkbox is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BoxText {
    /// Its name is in the name column, like any parameter's.
    Name,
    /// Its name is beside the box, the name column is empty.
    Beside,
    /// Its name is in the name column, and beside the box is this (English, Chinese):
    /// Channel Blur's "Edge Behavior" box reads "Repeat Edge Pixels".
    Both(&'static str, &'static str),
}

/// [`BoxText`] of a checkbox of one of AE's own effects (AE 26.2.1, from the parameter
/// lists it saves). One of a plug-in says it itself.
pub fn box_text(match_name: &str, param_id: u32) -> BoxText {
    let (en, zh) = match (match_name, param_id) {
        ("ADBE Channel Blur", 5) | ("ADBE Camera Lens Blur", 21) => {
            ("Repeat Edge Pixels", "重复边缘像素")
        }
        ("ADBE Arithmetic", 5) | ("ADBE Noise" | "ADBE Noise2", 3) => {
            ("Clip Result Values", "剪切结果值")
        }
        ("ADBE Noise" | "ADBE Noise2", 2) => ("Use Color Noise", "使用杂色"),
        ("ADBE Basic 3D", 4) => ("Show Specular Highlight", "显示镜面高光"),
        ("ADBE Basic 3D", 5) => ("Draw Preview Wireframe", "绘制预览线框"),
        ("ADBE Bulge", 7) => ("Pin All Edges", "固定所有边缘"),
        ("ADBE Compound Blur", 3) | ("ADBE Time Displacement", 4) => {
            ("Stretch Map to Fit", "伸缩对应图以适合")
        }
        ("ADBE Displacement Map", 7) => ("Wrap Pixels Around", "像素回绕"),
        ("ADBE Drop Shadow", 6) => ("Shadow Only", "仅阴影"),
        ("ADBE LIQUIFY", 17) => ("Aligned", "已对齐"),
        ("ADBE Lightning", 15) => ("Fixed Endpoint", "固定端点"),
        ("ADBE Lightning", 25) => ("Rerun At Each Frame", "在每一帧处重新运行"),
        ("ADBE Lumetri", 57) => ("Active", "现用"),
        ("ADBE Remove Color Matting", 2) => ("Clip HDR Results", "剪切 HDR 结果"),
        ("ADBE Scatter", 3) => ("Randomize Every Frame", "随机分布每个帧"),
        ("ADBE Set Channels", 9) => ("Stretch Layers to Fit", "伸缩图层以适合"),
        ("ADBE Set Matte2" | "ADBE Set Matte3", 4) => ("Stretch Matte to Fit", "伸缩遮罩以适合"),
        _ if named_like_any(match_name).contains(&param_id) => return BoxText::Name,
        _ => return BoxText::Beside,
    };
    BoxText::Both(en, zh)
}

/// The checkboxes of `match_name` AE names in the name column alone.
fn named_like_any(match_name: &str) -> &'static [u32] {
    match match_name {
        "ADBE 3D Tracker" => &[26, 36, 306, 406],
        "ADBE AUX CHANNEL EXTRACT" => &[4, 5, 6],
        "ADBE Aud Compressor" => &[6],
        "ADBE AutoColor" => &[2, 5],
        "ADBE AutoContrast" | "ADBE AutoLevels" => &[2],
        "ADBE Black&White" => &[7],
        "ADBE CHANNEL MIXER" => &[13],
        "ADBE CM TransCard" | "ADBE CM TransSlide" => &[2],
        "ADBE CM WiggleScale" => &[3],
        "ADBE CM Wigglerama" => &[6],
        "ADBE Camera Lens Blur" => &[14],
        "ADBE Checkbox Control" => &[1],
        "ADBE DigitalVideoLimiter" => &[3],
        "ADBE Extract" => &[7],
        "ADBE Fractal" => &[16, 17, 22],
        "ADBE FreePin3" => &[3],
        "ADBE KeyCleaner" => &[2],
        "ADBE OCIO Color Space Transform" => &[3],
        "ADBE OCIO Display Transform" | "ADBE OCIO Look Transform" => &[5],
        "ADBE Paint" => &[1],
        "ADBE RefineMatte" | "ADBE RefineRBMatte" => &[8, 11, 12, 14, 20],
        "ADBE RefineMatte2" => &[8, 11, 12, 14, 20, 24, 26],
        "ADBE Rolling Shutter" => &[5],
        "ADBE ShadowHighlight" => &[1, 5],
        "ADBE Stereo 3D Controls" => &[6],
        "ADBE SubspaceStabilizer" => &[26, 36, 44, 280, 306, 308],
        "ADBE Timewarp" => &[12, 13, 24],
        "ADBE Unmult" => &[33, 34],
        "VISINF Grain Duplication" => &[31, 117, 148, 154],
        "VISINF Grain Implant" => &[5, 28, 38, 58],
        "VISINF Grain Removal" => &[12, 22, 56],
        _ => &[],
    }
}

/// Chinese popup labels for Rust effects in the controls and channel group,
/// in the same one-based order as the corresponding parameter definition.
pub fn options_zh(match_name: &str, param_id: u32) -> Option<&'static [&'static str]> {
    Some(match (match_name, param_id) {
        (_, 0x10001..=0x1ffff) => &["源", "蒙版", "效果和蒙版"],
        ("ADBE Samurai", 1) => &["1.0（经典）", "2.0", "3.0", "4.0"],
        ("ADBE 3D Glasses2", 8) => &["像素", "源的 %"],
        ("ADBE Stereo 3D Controls", 2) => &["中央", "左边对象", "右边对象"],
        ("ADBE Stereo 3D Controls", 7) => &["摄像机位置", "摄像机目标点", "焦距"],
        ("ADBE 3D Glasses2", 5) => &[
            "立体图像对（并排）",
            "上下",
            "隔行交错高场在左，低场在右",
            "差值",
            "(-",
            "左红右绿",
            "左红右蓝",
            "(-",
            "平衡左红右绿",
            "平衡左红右蓝",
            "(-",
            "平衡红蓝染色",
        ],
        ("ADBE Samurai", 2) => &["标准", "最佳"],
        ("ADBE Samurai", 9) => &["预测边缘优先", "平衡", "当前边缘优先"],
        ("ADBE Samurai", 28) => &["关闭", "(-", "更详细", "更平滑（更慢）"],
        ("ADBE Echo", 5) => &[
            "相加",
            "最大值",
            "最小值",
            "滤色",
            "从后至前组合",
            "从前至后组合",
            "混合",
        ],
        ("ADBE Difference", 5) => &[
            "原始",
            "目标",
            "混合",
            "最大值",
            "完全打开",
            "(-",
            "结果亮度",
            "结果最大值",
            "(-",
            "Alpha 差值",
            "仅 Alpha 差值",
        ],
        ("ADBE OFMotionBlur", 1) => &["手动", "自动"],
        ("ADBE Timewarp", 1) => &["全帧", "帧混合", "像素运动"],
        ("ADBE Timewarp", 2) => &["速度", "源帧"],
        ("ADBE Timewarp", 14) => &["正常", "极端"],
        ("ADBE Timewarp", 25) => &["手动", "自动"],
        ("ADBE Timewarp", 30) => &["明亮度", "反转明亮度", "Alpha", "反转 Alpha"],
        ("ADBE Timewarp", 32) => &["正常", "遮罩", "前景", "背景"],
        ("ADBE Gradient Wipe", 4) => &["拼贴渐变", "中心渐变", "伸缩渐变以适合"],
        ("ADBE Displacement Map", 2 | 4) => &[
            "红色",
            "绿色",
            "蓝色",
            "Alpha",
            "明亮度",
            "色相",
            "亮度",
            "饱和度",
            "完全",
            "一半",
            "关闭",
        ],
        ("ADBE Displacement Map", 6) => &["中心图", "伸缩对应图以适合", "拼贴图"],
        ("ADBE Texturize", 4) => &["拼贴纹理", "居中纹理", "拉伸纹理以适合"],
        ("ADBE Dropdown Control", 1) => &["项目 1", "项目 2", "项目 3"],
        (
            "ADBE Camera Lens Blur"
            | "ADBE Smart Blur"
            | "ADBE Channel Blur"
            | "CC Radial Blur"
            | "CC Radial Fast Blur"
            | "CC Vector Blur"
            | "CS CrossBlur",
            id,
        ) => return crate::categories::blur_sharpen::optics::definitions::options(match_name, id),
        ("ADBE Minimax", 1) => &["最小值", "最大值", "先最小值再最大值", "先最大值再最小值"],
        ("ADBE Minimax", 3) => &["颜色", "Alpha 和颜色", "红色", "绿色", "蓝色", "Alpha"],
        ("ADBE Minimax", 4) => &["水平和垂直", "仅水平", "仅垂直"],
        ("ADBE Simple Choker", 1) => &["最终输出", "遮罩"],
        ("ADBE Set Matte3", 2) => &[
            "红色通道",
            "绿色通道",
            "蓝色通道",
            "Alpha 通道",
            "明亮度",
            "色相",
            "亮度",
            "饱和度",
            "完全",
            "关闭",
        ],
        _ => {
            return crate::categories::keying::keyer::definitions::options(match_name, param_id)
                .or_else(|| {
                    crate::categories::noise_grain::fractal::options_zh(match_name, param_id)
                })
                .or_else(|| {
                    crate::categories::noise_grain::grain::definitions::options(
                        match_name, param_id,
                    )
                });
        }
    })
}
