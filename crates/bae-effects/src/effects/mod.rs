//! Built-in effects implemented in Rust (`bae_render::Effect` + own kernels):
//! the ones whose pass structure depends on parameters (blur pyramids,
//! iterations) or that need resources declarative effects cannot declare.

pub(crate) mod apc_space;
pub mod blur;
pub(crate) mod cc_map;
pub(crate) mod comp_view;
pub mod deep_glow;
pub(crate) mod image_grid;
pub(crate) mod layer_input;
pub(crate) mod lut;
pub(crate) mod morphology;
pub(crate) mod sampled;

pub use blur::{BoxBlur, GaussianBlur};

pub(crate) mod audio_visual;
pub(crate) mod color;
pub(crate) mod compound;
pub mod distort;
pub mod liquify;
pub mod long_shadow;
pub mod puppet;
pub mod spatial;
pub(crate) mod temporal;

/// Localized dropdown options for the Color Correction Rust effects.
pub fn options_zh(match_name: &str, param_id: u32) -> Option<&'static [&'static str]> {
    match (match_name, param_id) {
        ("ADBE Aud HiLo", 1) => Some(&["高通", "低通"]),
        ("APC Colorama", id) => color::colorama_definition::options_zh(id),
        ("ADBE Equalize", 1) => Some(&["RGB", "亮度", "Photoshop 样式"]),
        ("ADBE CurvesCustom", 2) => Some(&["RGB", "红色", "绿色", "蓝色", "Alpha"]),
        ("ADBE Easy Levels2", 1) => Some(&["RGB", "红色", "绿色", "蓝色", "Alpha"]),
        ("ADBE Easy Levels2", 8 | 9) => Some(&["打开", "关闭", "为 32 bpc 颜色关闭"]),
        ("ADBE HUE SATURATION", 2) => Some(&["主", "红色", "黄色", "绿色", "青色", "蓝色", "洋红"]),
        ("ADBE AudWave", 14) => Some(&["单声道", "左声道", "右声道"]),
        ("ADBE AudWave", 15) => Some(&["数字", "模拟谱线", "模拟频点"]),
        ("ADBE AudSpect", 20) => Some(&["数字", "模拟谱线", "模拟频点"]),
        ("ADBE AudSpect", 21) => Some(&["A 面", "B 面", "A 和 B 面"]),
        _ => None,
    }
}
