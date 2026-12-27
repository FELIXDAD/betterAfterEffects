//! Chinese of what the render queue says and lists (AE 2026's words, `docs/glossary.md`).

use super::*;

pub const ZH: &[(&str, &str)] = &[
    (
        BARS_MISSING,
        "“{file}”的文件丢失，渲染成了彩条（图层 {layers}，第 {frames} 帧）",
    ),
    (
        BARS_UNREADABLE,
        "“{file}”读不出来，渲染成了彩条（图层 {layers}，第 {frames} 帧）：{why}",
    ),
    ("Plus Settings", "增加设置"),
    ("Plus Per Frame Info", "增加每帧信息"),
    ("Comp Name", "合成名称"),
    ("Best Settings", "最佳设置"),
    ("DV Settings", "DV 设置"),
    ("Draft Settings", "草图设置"),
    ("Multi-Machine Settings", "多机设置"),
    ("Comp and Output Module Name", "合成和输出模块名称"),
    ("Project and Comp Name", "项目和合成名称"),
    ("Comp Name and Dimensions", "合成名称和尺寸"),
    ("Comp and Frame Range", "合成和帧范围"),
    ("Comp Name and Date/Time", "合成名称和日期/时间"),
    ("Comp Folder and Name", "合成文件夹和名称"),
    ("Comp Name and Aspect Ratio", "合成名称和长宽比"),
    ("Render Next to Project File", "项目文件旁边的渲染"),
    ("AIFF 48kHz", "AIFF 48kHz"),
    ("Alpha Only", "仅 Alpha"),
    (
        "H.264 - Match Render Settings - 15 Mbps",
        "H.264 - 匹配渲染设置 - 15 Mbps",
    ),
    (
        "H.264 - Match Render Settings - 40 Mbps",
        "H.264 - 匹配渲染设置 - 40 Mbps",
    ),
    (
        "H.264 - Match Render Settings - 5 Mbps",
        "H.264 - 匹配渲染设置 - 5 Mbps",
    ),
    ("High Quality", "高品质"),
    ("High Quality with Alpha", "具有 Alpha 的高品质"),
    ("Lossless", "无损"),
    ("Lossless with Alpha", "使用 Alpha 无损耗"),
    ("Multi-Machine Sequence", "多机序列"),
    ("Photoshop", "Photoshop"),
    ("TIFF Sequence with Alpha", "带有 Alpha 的 TIFF 序列"),
    ("Errors Only", "仅错误"),
    ("Done (with Warnings)", "完成（有警告）"),
    ("Format", "格式"),
    ("Channels", "通道"),
    (
        "Output modules must use different files.",
        "每个输出模块需要使用不同的文件。",
    ),
    ("Please wait.", "请稍候。"),
    (
        "Effect “{effect}” used {used} of the {asked} pictures its settings ask for (frames {frames}): GPU memory has no room for more",
        "效果“{effect}”需要 {asked} 幅画面，显存放不下，只用了 {used} 幅（第 {frames} 帧）",
    ),
    (
        "Layer “{layer}” has too many shapes to be drawn. It is missing in frames {frames}",
        "图层“{layer}”的图形太多，画不出来，第 {frames} 帧里没有它",
    ),
    (
        "Effect “{effect}” took {memory} of memory and was stopped before the computer ran out. Frames {frames} were rendered without it: try smaller settings",
        "效果“{effect}”占了 {memory} 内存，为了不拖垮电脑已被结束。第 {frames} 帧没有这个效果，请把参数改小再试",
    ),
    // Output module (AE 26 输出模块设置)
    ("PNG Sequence", "PNG 序列"),
    ("QuickTime (Animation)", "QuickTime (动画)"),
    ("TIFF Sequence", "TIFF 序列"),
    ("OpenEXR Sequence", "OpenEXR 序列"),
    (
        "Choose where to render: Output To is empty.",
        "请选择渲染输出位置：“输出到”为空。",
    ),
    (
        "The frames are outside the composition (0–{last}).",
        "帧范围超出了合成（0–{last}）。",
    ),
    ("The composition no longer exists.", "合成已不存在。"),
    (
        "The GPU stopped drawing, so the frames would come out black. Save the project and restart BAE, then render again.",
        "GPU 已停止绘制，渲染出来的帧会是全黑的。请保存项目、重新启动 BAE 后再渲染。",
    ),
    (
        "The render stopped at frame {frame}: the footage “{file}” could not be read ({reason}). Check the file, or import it again, then render again.",
        "渲染停在了第 {frame} 帧：素材“{file}”读不出来（{reason}）。请检查这个文件，或者重新导入，然后再渲染。",
    ),
    // A render that failed (#302): writing the output, preparing the project.
    (
        "There is not enough disk space to write “{file}”. Free up some space or choose another output folder.",
        "磁盘空间不足，无法写入“{file}”。请清出一些空间，或者换一个输出文件夹。",
    ),
    (
        "You don't have permission to replace “{file}”. Choose another file name, or make the file writable.",
        "没有权限替换“{file}”。请换一个文件名，或者把这个文件改成可写。",
    ),
    (
        "You don't have permission to write to “{folder}”. Choose another output folder.",
        "没有权限写入“{folder}”。请换一个输出文件夹。",
    ),
    (
        "The folder “{folder}” does not exist. Choose another output folder.",
        "文件夹“{folder}”不存在。请换一个输出文件夹。",
    ),
    (
        "The file “{file}” cannot be overwritten because it is used in this render. Choose another file name.",
        "由于文件“{file}”将用于渲染，因此无法被覆盖。请换一个文件名。",
    ),
    (
        "The system's video encoder stopped answering. What was rendered is in “{file}”, but the end of the movie is missing. Restart BAE before you render again.",
        "系统的视频编码器没有反应了。已经渲染的部分在“{file}”里，但影片缺少结尾。请先重启 BAE，再重新渲染。",
    ),
    (
        "{codec} could not be encoded at {size}. Choose HEVC or ProRes, or a smaller size in the output module.",
        "无法用 {codec} 编码 {size} 的画面。请改用 HEVC 或 ProRes，或者在输出模块里把尺寸改小。",
    ),
    (
        "{codec} could not be encoded at {size}. Choose ProRes, or a smaller size in the output module.",
        "无法用 {codec} 编码 {size} 的画面。请改用 ProRes，或者在输出模块里把尺寸改小。",
    ),
    (
        "Another item of this render just wrote “{file}”. Choose another file name.",
        "这次渲染里的另一项刚写过“{file}”。请换一个文件名。",
    ),
    (
        "The file “{file}” already exists. Turn off Skip existing files, or choose another file name.",
        "文件“{file}”已存在。请关掉“跳过现有文件”，或者换一个文件名。",
    ),
    (
        "“{file}” is in use by another program. Close it there, then render again.",
        "“{file}”正被别的程序占用。请在那个程序里关掉它，再重新渲染。",
    ),
    (
        "The path “{file}” is too long. Choose a shorter output folder or file name.",
        "路径“{file}”太长。请换一个短一些的输出文件夹或文件名。",
    ),
    (
        "“{file}” could not be written. The render log has the details.",
        "无法写入“{file}”。详情见渲染日志。",
    ),
    (
        "The project could not be prepared for rendering.",
        "无法准备要渲染的项目。",
    ),
    (NO_LOG, "渲染日志没能写入：{error}"),
    ("Untitled Project", "未命名项目"),
    ("{file} has no templates.", "{file} 里没有模板。"),
];
