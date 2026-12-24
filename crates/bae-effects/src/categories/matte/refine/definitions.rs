//! The parameters of the three, as After Effects has them.
use crate::catalog::DefBuilder;
use bae_model::ParamKind;

pub(super) fn cleaner() -> DefBuilder {
    let mut b = DefBuilder::new("ADBE KeyCleaner", "Key Cleaner", "Keying");
    b = b.slider(
        6,
        "Additional Edge Radius",
        "其他边缘半径",
        10.0,
        [0.0, 250.0],
        [0.0, 250.0],
        2,
        "none",
    );
    b = b.checkbox(2, "Reduce Chatter", "减少震颤", false);
    b = b.slider(
        16,
        "Alpha Contrast",
        "Alpha 对比度",
        0.0,
        [0.0, 100.0],
        [0.0, 100.0],
        2,
        "none",
    );
    b = b.slider(
        1,
        "Strength",
        "强度",
        100.0,
        [0.0, 100.0],
        [0.0, 100.0],
        2,
        "none",
    );
    b
}

pub(super) fn soft() -> DefBuilder {
    let mut b = DefBuilder::new("ADBE RefineMatte2", "Refine Soft Matte", "Matte");
    b = b.checkbox(24, "Calculate Edge Details", "计算边缘细节", true);
    b = b.slider(
        25,
        "Additional Edge Radius",
        "其他边缘半径",
        10.0,
        [0.0, 250.0],
        [0.0, 250.0],
        2,
        "none",
    );
    b = b.checkbox(26, "View Edge Region", "查看边缘区域", false);
    b = b.slider(
        27,
        "Smooth",
        "平滑",
        0.0,
        [0.0, 50.0],
        [0.0, 50.0],
        2,
        "none",
    );
    b = b.slider(
        36,
        "Feather",
        "羽化",
        0.0,
        [0.0, 1000.0],
        [0.0, 1000.0],
        2,
        "none",
    );
    b = b.slider(
        30,
        "Contrast",
        "对比度",
        0.0,
        [0.0, 100.0],
        [0.0, 100.0],
        2,
        "none",
    );
    b = b.slider(
        33,
        "Shift Edge",
        "移动边缘",
        0.0,
        [-100.0, 100.0],
        [-100.0, 100.0],
        2,
        "none",
    );
    b = b.popup(
        35,
        "Chatter Reduction",
        "震颤减少",
        1,
        &["Off", "(-", "More Detailed", "Smoother (Slower)"],
    );
    b = b.slider(
        29,
        "Reduce Chatter",
        "减少震颤",
        50.0,
        [0.0, 400.0],
        [0.0, 400.0],
        2,
        "none",
    );
    b = b.checkbox(8, "More Motion Blur", "更多运动模糊", false);
    b.push(17, "Motion Blur", "运动模糊", ParamKind::GroupStart, None);
    b = b.slider(
        9,
        "Samples Per Frame",
        "每帧样本",
        8.0,
        [2.0, 128.0],
        [2.0, 128.0],
        2,
        "none",
    );
    b = b.slider(
        10,
        "Shutter Angle",
        "快门角度",
        180.0,
        [1.0, 720.0],
        [1.0, 720.0],
        2,
        "none",
    );
    b = b.checkbox(14, "Higher Quality", "较高品质", false);
    b.push(18, "Higher Quality", "较高品质", ParamKind::GroupEnd, None);
    b = b.checkbox(11, "Decontaminate Edge Colors", "净化边缘颜色", true);
    b.push(19, "Decontamination", "净化", ParamKind::GroupStart, None);
    b = b.slider(
        22,
        "Amount",
        "数量",
        100.0,
        [0.0, 100.0],
        [0.0, 100.0],
        2,
        "none",
    );
    b = b.checkbox(12, "Extend Where Smoothed", "扩展平滑的地方", false);
    b = b.slider(
        2,
        "Increase Radius",
        "增大半径",
        0.0,
        [0.0, 80.0],
        [0.0, 80.0],
        2,
        "none",
    );
    b = b.checkbox(20, "View Map", "查看地图", false);
    b.push(21, "View Map", "查看地图", ParamKind::GroupEnd, None);
    b
}

pub(super) fn hard() -> DefBuilder {
    let mut b = DefBuilder::new("ADBE RefineRBMatte", "Refine Hard Matte", "Matte");
    b = b.slider(
        24,
        "Feather",
        "羽化",
        2.0,
        [0.0, 1000.0],
        [0.0, 1000.0],
        2,
        "none",
    );
    b = b.slider(
        6,
        "Contrast",
        "对比度",
        80.0,
        [0.0, 100.0],
        [0.0, 100.0],
        2,
        "none",
    );
    b = b.slider(
        23,
        "Shift Edge",
        "移动边缘",
        0.0,
        [-100.0, 100.0],
        [-100.0, 100.0],
        2,
        "none",
    );
    b = b.slider(
        16,
        "Reduce Chatter",
        "减少震颤",
        50.0,
        [0.0, 100.0],
        [0.0, 100.0],
        2,
        "none",
    );
    b = b.checkbox(8, "Use Motion Blur", "使用运动模糊", true);
    b.push(17, "Motion Blur", "运动模糊", ParamKind::GroupStart, None);
    b = b.slider(
        9,
        "Samples Per Frame",
        "每帧样本",
        8.0,
        [2.0, 128.0],
        [2.0, 128.0],
        2,
        "none",
    );
    b = b.slider(
        10,
        "Shutter Angle",
        "快门角度",
        180.0,
        [1.0, 720.0],
        [1.0, 720.0],
        2,
        "none",
    );
    b = b.checkbox(14, "Higher Quality", "较高品质", false);
    b.push(18, "Higher Quality", "较高品质", ParamKind::GroupEnd, None);
    b = b.checkbox(11, "Decontaminate Edge Colors", "净化边缘颜色", true);
    b.push(19, "Decontamination", "净化", ParamKind::GroupStart, None);
    b = b.slider(
        22,
        "Amount",
        "数量",
        100.0,
        [0.0, 100.0],
        [0.0, 100.0],
        2,
        "none",
    );
    b = b.checkbox(12, "Extend Where Smoothed", "扩展平滑的地方", false);
    b = b.slider(
        2,
        "Increase Radius",
        "增大半径",
        0.0,
        [0.0, 80.0],
        [0.0, 80.0],
        2,
        "none",
    );
    b = b.checkbox(20, "View Map", "查看地图", false);
    b.push(21, "View Map", "查看地图", ParamKind::GroupEnd, None);
    b
}

pub(crate) fn options(m: &str, id: u32) -> Option<&'static [&'static str]> {
    (m == "ADBE RefineMatte2" && id == 35).then_some(&["关闭", "(-", "更详细", "更平滑（更慢）"])
}
