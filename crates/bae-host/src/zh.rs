//! Chinese of what this crate says. Keys are the English text; the words are the AE 2026
//! Simplified Chinese UI's (`docs/glossary.md`).

/// See [`crate::register_words`].
pub(crate) const ZH: &[(&str, &str)] = &[
    ("{name} (converted)", "{name}（已转换）"),
    (
        "The file changed on disk. Save as a different file to keep both versions.",
        "磁盘上的文件已被修改。请另存为其他文件以保留两个版本。",
    ),
    (
        "This edit cannot be saved in an After Effects project. Save as a BAE project to keep it.",
        "无法把这项改动写入 After Effects 项目。请另存为 BAE 项目以保留改动。",
    ),
    (
        "“{file}” is a folder but not a BAE project. Choose another name.",
        "“{file}”是一个文件夹，但不是 BAE 项目。请换一个名字。",
    ),
    ("Could not open the project.", "无法打开项目。"),
    (
        "“{file}” is saved, but these are not in it. It may look different on another computer.",
        "“{file}”已保存，但下面这些没能放进去，在别的电脑上打开可能不一样。",
    ),
    ("and {n} more", "另外还有 {n} 个"),
    ("Footage that is missing:", "找不到的素材："),
    (
        "Fonts that are not installed on this computer:",
        "这台电脑上没有的字体：",
    ),
    (
        "Fonts of the system, or whose license does not allow it:",
        "系统自带，或许可证不允许打包的字体：",
    ),
    ("Other projects it refers to:", "引用的其他项目："),
    (
        crate::files::FILES_GONE,
        "“{file}”被移走或删除了，里面有这个项目的素材。请把它放回原处再保存，或者用“另存为”保存一份没有这些素材的项目。",
    ),
    (
        crate::files::REPLACED_MEANWHILE,
        "“{file}”打开以后被换成了另一个项目。请把当前项目另存为别的名字。",
    ),
    // Why a project did not open (open_error)
    ("“{file}” does not exist.", "“{file}”不存在。"),
    (
        "“{file}” is a folder but not a BAE project: it has no project.json.",
        "“{file}”是一个文件夹，但不是 BAE 项目：里面没有 project.json。",
    ),
    (
        "“{file}” is not a BAE project. Open a .bae or .baez file.",
        "“{file}”不是 BAE 项目。请打开 .bae 或 .baez 文件。",
    ),
    (
        "“{file}” is damaged or was not saved by BAE.",
        "“{file}”已损坏，或者不是 BAE 保存的。",
    ),
    (
        "“{file}” is shared, and some of its edits were saved by a newer version of BAE. Update BAE to open it.",
        "“{file}”是共享的项目，其中一些修改是新版 BAE 保存的。请更新 BAE 后再打开。",
    ),
    (
        "“{file}” is shared, and it kept changing while it was read. Try again in a moment.",
        "“{file}”是共享的项目，读取时它一直在变。请稍后再试。",
    ),
    (
        "The project description (project.json) in “{file}” is damaged.",
        "“{file}”里的项目描述（project.json）已损坏。",
    ),
    (
        "“{file}” was saved by a newer version of BAE (format {found}; this version reads up to {supported}). Update BAE to open it.",
        "“{file}”是用更新版本的 BAE 保存的（格式 {found}，当前版本最高支持 {supported}）。请更新 BAE 后再打开。",
    ),
    (
        "“{file}” is incomplete: the data of sublayer “{id}” is missing.",
        "“{file}”不完整：工程层“{id}”的数据缺失。",
    ),
    (
        "The sublayer data in “{file}” is damaged.",
        "“{file}”里的工程层数据已损坏。",
    ),
    (
        "You don't have permission to open “{file}”.",
        "没有权限打开“{file}”。",
    ),
    ("“{file}” cannot be read.", "无法读取“{file}”。"),
    (
        "“{file}” was made in Premiere Pro. There is no After Effects project in it.",
        "“{file}”是用 Premiere Pro 做的，里面没有 After Effects 项目。",
    ),
    (
        "There is no After Effects project in “{file}”.",
        "“{file}”里没有 After Effects 项目。",
    ),
    (
        "“{file}” is damaged or is not a Motion Graphics template.",
        "“{file}”已损坏，或者不是动态图形模板。",
    ),
    (
        "The project in “{file}” is unpacked into a folder next to it, but the disk is full.",
        "“{file}”里的项目要解开到它旁边的文件夹，但磁盘已满。",
    ),
    (
        "The project in “{file}” is unpacked into a folder next to it, but nothing can be written there. Copy the template somewhere else and open the copy.",
        "“{file}”里的项目要解开到它旁边的文件夹，但那里不能写入。请把模板复制到别的地方，再打开副本。",
    ),
    (
        "You don't have permission to save in “{folder}”.",
        "没有权限保存到“{folder}”。",
    ),
    (
        "The folder “{folder}” does not exist.",
        "文件夹“{folder}”不存在。",
    ),
    (
        "You don't have permission to change “{file}”.",
        "没有权限修改“{file}”。",
    ),
    (
        "There is not enough space to save “{file}”.",
        "空间不足，无法保存“{file}”。",
    ),
    ("“{file}” could not be saved.", "无法保存“{file}”。"),
    (
        "“{file}” is in use by another program. Close it there, then save again.",
        "“{file}”正被别的程序占用。请在那个程序里关掉它，再保存一次。",
    ),
    (
        "The name “{name}” is too long. Save the project under a shorter name.",
        "“{name}”这个名字太长，请换一个短一些的名字再保存。",
    ),
    (
        "The path “{file}” is too long. Save it in a shorter folder or under a shorter name.",
        "路径“{file}”太长。请存到短一些的文件夹里，或者换一个短一些的名字。",
    ),
    ("“{file}” could not be opened.", "无法打开“{file}”。"),
    (
        "The latest auto-saved copy of it is “{copy}”.",
        "最近一次自动保存的副本在“{copy}”。",
    ),
    ("Could not save the project.", "无法保存项目。"),
    (
        crate::files::SHARED_TARGET,
        "“{file}”是共享项目。替换它会删除协作者保存在其中的更改和版本。请换一个名称。",
    ),
    (
        "“{file}” already exists. Choose another name.",
        "“{file}”已存在。请选择其他名称。",
    ),
    // "Save as AE project": what a new .aep cannot carry yet.
    (
        "This project cannot be saved as an AE project yet. Not supported:",
        "这个项目暂时不能另存为 AE 项目。以下内容还不支持：",
    ),
    (
        "Saved. An AE project has no place for these, they are only in the open project:",
        "已保存。AE 项目里没有地方放以下内容，它们只在打开的项目里：",
    ),
    (
        "Saved. After Effects {version} has no place for these, they are only in the open project:",
        "已保存。After Effects {version} 里没有地方放以下内容，它们只在打开的项目里：",
    ),
    (
        "After Effects {version} has no place for these:",
        "After Effects {version} 里没有地方放以下内容：",
    ),
    (
        "The 3D meshes are in the copy as After Effects 2026 leaves them there; nobody has seen yet whether After Effects {version} opens it: {places}",
        "副本里的 3D 网格图层照 After Effects 2026 的做法留着，After Effects {version} 能不能打开还没有核对过：{places}",
    ),
    (
        "the displacement of a mesh (After Effects 26 and later)",
        "3D 网格的置换（After Effects 26 起才有）",
    ),
    (
        "Invert Slice of a mesh (After Effects 26 and later)",
        "3D 网格的反转切片（After Effects 26 起才有）",
    ),
    (
        "the materials of a mesh or a 3D model (After Effects 25 and later)",
        "3D 网格和 3D 模型的材质（After Effects 25 起才有）",
    ),
    (
        "the colors the movie says it is in, taken for Rec.709 Gamma 2.4 (After Effects 25 and later)",
        "视频自己标明的色彩，改按 Rec.709 Gamma 2.4 算（After Effects 25 起才有）",
    ),
    (
        "the color of its shadows (After Effects 24 and later)",
        "阴影颜色（After Effects 24 起才有）",
    ),
    (
        "an environment light, an empty layer in its place (After Effects 24 and later)",
        "环境光，换成同名的空图层（After Effects 24 起才有）",
    ),
    (
        "a 3D model, an empty layer in its place (After Effects 24 and later)",
        "3D 模型，换成同名的空图层（After Effects 24 起才有）",
    ),
    (
        "a 3D mesh, an empty layer in its place (After Effects 26 and later)",
        "3D 网格，换成同名的空图层（After Effects 26 起才有）",
    ),
    (
        "the Advanced 3D renderer, Classic 3D in its place (After Effects 24 and later)",
        "高级 3D 渲染器，改用经典 3D（After Effects 24 起才有）",
    ),
    ("a layer of kind {kind}", "{kind} 类型的图层"),
    (
        "Not all of the project would be in the AE file, so it was not saved ({what}). Save it as a .bae project.",
        "AE 项目文件里会缺少内容，所以没有保存（{what}）。请存成 .bae 项目。",
    ),
    (
        "Saved, but some keyframes are not in the AE file ({what}). Save a .bae project too, to keep them.",
        "已保存，但 AE 文件里少了关键帧（{what}）。请再存一份 .bae 项目保留它们。",
    ),
    (
        "Saved. These fonts are not on this computer; their names are in the AE file as they were: {fonts}. After Effects may show others.",
        "已保存。这台电脑上没有这些字体，字体名照原样写进了 AE 文件：{fonts}。AE 里可能显示成别的字体。",
    ),
    (
        "Saved. The AE project was written anew this time: what BAE does not know of the old file is only in “{file}”.",
        "已保存。这次是整份重写的：原来文件里 BAE 不认识的内容只在“{file}”里。",
    ),
    (
        crate::files::WITHOUT_QUESTION,
        "仍然保存（这些内容不写进去）吗？关闭项目之前，它们还在打开的项目里。",
    ),
    (
        "BAE did not read these from the AE project. They will not be in the saved project, only in the .aep file:",
        "以下内容 BAE 没能从 AE 项目里读出来。存下来的项目里不会有，只在原来的 .aep 文件里：",
    ),
    (
        "Saved. BAE did not read these from the AE project, they are only in the .aep file:",
        "已保存。以下内容 BAE 没能从 AE 项目里读出来，只在原来的 .aep 文件里：",
    ),
    (
        "“{what}”, which BAE did not read from the AE project it is from",
        "“{what}”（从原来的 AE 项目里没能读出来）",
    ),
    (
        crate::files::UNREAD_QUESTION,
        "仍然保存（不包含这些内容）吗？",
    ),
    ("comps", "合成"),
    ("layers", "图层"),
    ("effects", "效果"),
    ("masks", "蒙版"),
    ("shapes", "形状"),
    ("text animators", "文字动画"),
    ("keyframes", "关键帧"),
    ("the file cannot be read again", "写出的文件读不回来"),
    (
        "“{parameter}” of the effect “{effect}”",
        "效果“{effect}”的“{parameter}”",
    ),
    (
        "a working gamma other than 2.2 and 2.4",
        "2.2 和 2.4 以外的工作伽马",
    ),
    ("the working space {name}", "工作空间“{name}”"),
    ("content of kind {kind}", "{kind} 类型的内容"),
    (
        "layer styles read from an AE project (BAE does not take them over yet)",
        "从 AE 项目读进来的图层样式（BAE 还不能转成自己的）",
    ),
    (
        "the Blend If ranges of the layer styles (from a PSD file)",
        "图层样式的混合颜色带（来自 PSD 文件）",
    ),
    (
        "a parameter of the layer style “{style}”",
        "图层样式“{style}”的一个参数",
    ),
    (
        "a document, which After Effects does not have (layers that show it are missing footage there)",
        "文档，After Effects 里没有这种东西（用它的图层在那边是缺失的素材）",
    ),
    (
        "“{what}”, which an AE project has no place for",
        "“{what}”（AE 项目里没有对应的设置）",
    ),
    (
        "the effect “{effect}”, which BAE does not know yet",
        "BAE 还不认识的效果“{effect}”",
    ),
    (
        "the effect “{effect}” (After Effects keeps it in a form BAE cannot write yet)",
        "效果“{effect}”（AE 存它的方式 BAE 还写不了）",
    ),
    (
        "the effect “{effect}” (its plug-in is not on this computer, so its parameters cannot be saved)",
        "效果“{effect}”（这台电脑上没有装它的插件，参数存不进去）",
    ),
    ("{places} and {n} more", "{places}，另有 {n} 处"),
    ("{n} more places", "还有 {n} 处"),
    // (The panel's name in AE.)
    ("Essential Graphics", "基本图形"),
];
