//! Chinese strings shared by the motion workspace's modules (keys are the
//! English text, see `bae_ui::i18n`). Terms follow the Adobe After Effects
//! Simplified Chinese UI and `docs/glossary.md`. Each module registers its own
//! table (`<module>::ZH` / `<module>/zh.rs`); only common words stay here.

pub(crate) const ZH: &[(&str, &str)] = &[
    (
        crate::artwork::NO_COMP,
        "先打开一个合成，再粘贴复制的图形。",
    ),
    (crate::artwork::NOTHING, "剪贴板里没有能粘贴到这里的内容。"),
    (crate::artwork::NOT_THERE_YET, "BAE 还没有做这种粘贴。"),
    ("Rename Layer", "重命名图层"),
    (crate::artwork::NOT_PASTED, "图形没有粘贴进来：{why}"),
    (
        "What was copied could not be read as artwork",
        "复制的内容不能作为矢量图读取",
    ),
    // What is said after File ▸ Export ▸ Frame as PDF / SVG.
    ("PDF", "PDF"),
    ("SVG", "SVG"),
    ("Adobe Illustrator", "Adobe Illustrator"),
    ("Open a composition first.", "请先打开一个合成。"),
    ("Exported {file}", "已导出 {file}"),
    (
        "Exported {file}. These layers are not in it as they are here:",
        "已导出 {file}。这些图层和 BAE 里的不一样：",
    ),
    ("a picture, for its effects", "变成了图片，因为有效果"),
    (
        "a picture, for its layer styles",
        "变成了图片，因为有图层样式",
    ),
    (
        "a picture, for the angle it is seen at",
        "变成了图片，因为是带角度的三维图层",
    ),
    (
        "a picture, as its footage is",
        "变成了图片，因为素材本来就是像素",
    ),
    (
        "a picture, for its feathered masks",
        "变成了图片，因为蒙版有羽化",
    ),
    (
        "a picture, for its track matte",
        "变成了图片，因为轨道遮罩没有矢量的写法",
    ),
    (
        "outlines, for the text animators",
        "文字变成了轮廓，因为有文字动画",
    ),
    (
        "outlines: in an SVG text does not run down the page or along a path",
        "文字变成了轮廓，SVG 里没有竖排和沿路径的文字",
    ),
    (
        "without faux bold and italic: Illustrator has none",
        "文字的仿粗体、仿斜体没有带过去，Illustrator 没有这种字",
    ),
    (
        "in normal mode: Illustrator does not have its blending mode",
        "混合模式改成了正常，Illustrator 没有原来那种",
    ),
    ("left out: an adjustment layer", "没有导出：调整图层"),
    ("missing: it could not be drawn", "没有导出：没能画出来"),
    // Why artwork was not pasted (Illustrator's transfer panel shows them).
    ("there is no artwork to paste", "剪贴板里没有矢量图"),
    (
        "something else was copied meanwhile",
        "这时又复制了别的内容",
    ),
    ("there is nothing to see in it", "里面没有能显示的内容"),
    (
        "Illustrator has not finished copying",
        "Illustrator 还没有复制完，这次没有传",
    ),
    ("Illustrator copied nothing", "Illustrator 没有复制出内容"),
    ("another program", "别的程序"),
    (
        "Fonts not installed: {fonts}. Others are shown in their place.",
        "缺少字体：{fonts}。先用别的字体显示。",
    ),
    (
        "Another program interrupted Illustrator's copy. Copy once more in Illustrator.",
        "Illustrator 的复制被别的程序打断了，请在 Illustrator 里再复制一次。",
    ),
    (
        "{program} had the clipboard, and Illustrator could not copy",
        "剪贴板被 {program} 占用，Illustrator 没能复制",
    ),
    ("the layers were not made", "图层没有建成"),
    ("there is no comp to paste into", "没有可以放进去的合成"),
    ("the project is read-only", "工程是只读的"),
    ("nothing changed", "工程没有变化"),
    ("Project Columns", "项目面板列"),
    ("Scroll Project Columns", "滚动项目面板列"),
    ("Timeline Layer Pane Width", "时间轴图层列表宽度"),
    ("Scroll Timeline Columns", "滚动时间轴列"),
    ("Timeline Columns", "时间轴列"),
    ("Column Width", "列宽"),
    ("Timeline Layer List", "时间轴图层列表"),
    ("Label and Layer Number", "标签和图层编号"),
    // Command title (`layer.auto_orient`).
    ("Auto-Orient", "自动定向"),
    // Command title (`project.set_settings`).
    ("Project Settings", "项目设置"),
    // Titles of bae-motion's commands: Edit > Undo / Redo, History, Keyboard Shortcuts
    // (#136). The command crate stays UI-free; its titles are translated here.
    // AE 26 (BEE LStr/0795, 0796, 0927).
    ("Object Matte Stroke Foreground", "对象遮罩描边前景"),
    ("Object Matte Stroke Background", "对象遮罩描边背景"),
    ("Refine Edge Stroke", "调整边缘描边"),
    ("Object Matte Freeze Change", "对象遮罩冻结变化"),
    ("Waveform Audio (WAV)", "波形音频（WAV）"),
    ("Stereo, 48 kHz, 24-bit PCM", "立体声，48 kHz，24 位 PCM"),
    ("Convert Audio to Keyframes", "将音频转换为关键帧"),
    ("Audio Amplitude", "音频振幅"),
    ("Left Channel", "左声道"),
    ("Right Channel", "右声道"),
    ("Both Channels", "两个声道"),
    ("Analyzing audio…", "正在分析音频…"),
    ("Audio analysis stopped.", "音频分析已停止。"),
    (
        "The composition has no enabled audio layers.",
        "合成中没有开启声音的图层。",
    ),
    (
        "Play/Stop (Shift + Numpad 0)",
        "播放/停止（Shift + 数字小键盘 0）",
    ),
    ("Cache Frames When Idle", "空闲时缓存帧"),
    ("Play/Stop (Numpad 0)", "播放/停止（数字小键盘 0）"),
    (
        "Preview Number of Frames (Alt + Numpad 0)",
        "预览指定帧数（数字小键盘 0）",
    ),
    ("Set Frame", "设置帧"),
    ("3D Camera Tracker", "3D 摄像机跟踪器"),
    ("Solve Camera", "解算摄像机"),
    ("Track Camera", "跟踪摄像机"),
    ("Track Motion", "跟踪运动"),
    ("Warp Stabilizer VFX", "变形稳定器 VFX"),
    ("Analyze Stabilization", "分析稳定运动"),
    ("Apply Motion Tracker", "应用动态跟踪器"),
    ("Edit Motion Tracker", "编辑动态跟踪器"),
    ("Analyze Motion", "分析运动"),
    ("Reset Tracker", "重置跟踪器"),
    ("Change Value", "更改值"),
    ("Change Values", "更改多个值"),
    ("Set Work Area", "设置工作区域"),
    ("Composition Switch", "合成开关"),
    ("Crop Comp", "裁剪合成"),
    ("Delete Keyframes", "删除关键帧"),
    ("Move Keyframes", "移动关键帧"),
    ("Paste Keyframes", "粘贴关键帧"),
    ("Caching frames", "正在缓存帧"),
    ("Range cached", "已缓存整个范围"),
    ("RAM cache full", "RAM 缓存已满"),
    ("Frame unavailable", "帧不可用"),
    ("Dropped frames", "丢帧"),
    ("New Layer", "新建图层"),
    ("New Layers", "新建多个图层"),
    // AE 26 zh_CN BEE/LStr/0970.
    ("New 3D Shape", "新建 3D 参数网格图层"),
    ("Delete Layers", "删除图层"),
    ("Reorder Layers", "排列图层"),
    ("Set Parent", "设置父级"),
    ("Move Layer in Time", "在时间上移动图层"),
    ("Trim Layer", "修剪图层"),
    ("Change Layers", "更改图层"),
    // Composition viewer: an effect or the text renderer still warming up.
    ("Preparing…", "正在准备…"),
    ("Time Stretch", "时间伸缩"),
    ("New Item", "新建项"),
    // Panel-scoped zoom shortcuts (timeline: = / -, viewer: . / , / ?)
    ("Zoom In Time", "放大时间"),
    ("Zoom Out Time", "缩小时间"),
    // Panels and tabs
    ("Composition", "合成"),
    ("Timeline", "时间轴"),
    ("Effect Controls", "效果控件"),
    ("Properties", "属性"),
    ("Preview", "预览"),
    ("Project", "项目"),
    ("(none)", "（无）"),
    // Column names of the Project panel and the Timeline (AE 26 zh_CN).
    ("#", "#"),
    ("A/V Features", "A/V 功能"),
    ("Comment", "注释"),
    ("Date", "日期"),
    ("File Path", "文件路径"),
    ("In", "入"),
    ("In Point", "入点"),
    ("Keys", "键"),
    ("Media Duration", "媒体持续时间"),
    ("Media End", "媒体结束"),
    ("Media Start", "媒体开始"),
    ("Modes", "模式"),
    ("Out", "出"),
    ("Out Point", "出点"),
    ("Render Time", "渲染时间"),
    ("ms", "毫秒"),
    ("Stretch", "伸缩"),
    ("Tape Name", "磁带名称"),
    ("Video Info", "视频信息"),
    ("Easy Ease In", "缓入"),
    ("Easy Ease Out", "缓出"),
    ("Time-Reverse Keyframes", "时间反向关键帧"),
    ("Toggle Hold Keyframe", "切换定格关键帧"),
    ("Linear", "线性"),
    ("Bezier", "贝塞尔曲线"),
    ("Hold", "定格"),
    ("Keyframe Interpolation", "关键帧插值"),
    // Pixel unit after numbers (AE zh_CN unitsText, #197).
    ("px", "像素"),
    // Where a property's value comes from (`origin`).
    (
        "Set by “{layer}”, a proposal: editing it takes it over",
        "由“{layer}”决定（Agent 提案）：修改它就由你接手",
    ),
    (
        "Set by “{layer}”: what you change here stays hidden under it",
        "由“{layer}”决定：你在这里的修改会被它盖住",
    ),
    // Someone else changing a property now (`presence::editing_marks`).
    ("{name} is editing", "{name} 正在编辑"),
];

/// Registers the common strings (`MotionUiModule::build`).
pub(crate) fn register(_app: &mut bae_app::AppBuilder) {
    bae_ui::i18n::register(ZH);
    bae_ui::i18n::register(crate::expr_menu::assist::ZH);
}

/// Every module's table, common words first (what was one table): tests check
/// coverage against it.
#[cfg(test)]
pub(crate) fn all() -> Vec<(&'static str, &'static str)> {
    [
        ZH,
        crate::effects::ZH,
        crate::actions::ZH,
        crate::timeline::ZH,
        crate::project::ZH,
        bae_ui_panels::values::ZH,
        crate::menus::ZH,
        bae_host::render_queue::zh::ZH,
        bae_import::ZH,
        crate::render_queue::ZH,
        crate::context_menu::ZH,
        crate::panels::ZH,
        crate::viewer::ZH,
        crate::graph::ZH,
        crate::dialogs::ZH,
        crate::dialogs::ae_import::ZH,
        crate::dialogs::timeline_import::ZH,
        crate::dialogs::timeline_export::ZH,
        crate::dialogs::missing_footage::ZH,
        crate::import::ZH,
        crate::assist::ZH,
        crate::expr_menu::assist::ZH,
        crate::text_outlines::ZH,
        crate::dialogs::auto_trace::ZH,
        crate::dialogs::photoshop_layers::ZH,
        crate::data_layers::ZH,
        crate::model_layers::ZH,
        crate::dialogs::scene_edit::ZH,
        crate::dialogs::collect_files::ZH,
        crate::dialogs::package_project::ZH,
    ]
    .concat()
}
