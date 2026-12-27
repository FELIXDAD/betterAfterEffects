//! UI language for the shell's own strings (menus, About, status bar).
//!
//! Translation lives in `bae_ui::i18n`; this module adds the shell's strings to its
//! table and picks the language from the environment. Keys are the English text;
//! Chinese follows the AE 2026 Simplified Chinese UI (`docs/glossary.md`).

pub use bae_ui::i18n::tr;
use bae_ui::i18n::{self, Lang};

/// Environment variable forcing the UI language: `zh` or `en`.
pub const LANG_ENV: &str = "BAE_LANG";

const ZH: &[(&str, &str)] = &[
    (
        "The effect or its layer was deleted. Plug-in changes were not applied.",
        "效果或所在图层已删除，未写入插件窗口里的修改。",
    ),
    (
        "Someone else also changed “{parameter}”. The plug-in value was applied.",
        "“{parameter}”同时被别人改过，已用插件窗口里的值。",
    ),
    (
        crate::mcp_cli::LOST,
        "工程里还有没存的改动，随这次运行一起丢掉了。脚本可以存盘：app.project.save(new File(路径))。",
    ),
    ("Plug-in dialog failed.", "插件对话框调用失败。"),
    (
        crate::elsewhere::SAVE_FIRST,
        "请先把工程存成 BAE 工程。{name} 会打开同一个工程，一边改了，另一边马上看得到。",
    ),
    (
        crate::elsewhere::NOT_HERE,
        "这个要在 {name} 里改，但这台电脑上没找到 {name}。不管它放在哪，启动它一次，以后就找得到。",
    ),
    (crate::elsewhere::NOT_STARTED, "没能启动 {name}：{error}"),
    (crate::elsewhere::NOT_THERE, "要看的内容不在这个工程里。"),
    ("Opening plug-in dialog…", "正在打开插件窗口…"),
    (
        "A plug-in dialog is already open.",
        "已有插件窗口打开，请先关闭它。",
    ),
    (
        "Could not get the parent window for the plug-in.",
        "无法获取插件对话框的父窗口。",
    ),
    ("The plug-in returned no changes.", "插件未返回修改。"),
    // A user's edit of what an agent proposed (`EditNote`, status bar).
    (
        "Took over {agent}’s proposal for “{property}”",
        "已接手 {agent} 对“{property}”的提议",
    ),
    (
        "Took over {agent}’s proposal for “{property}” and {count} more",
        "已接手 {agent} 对“{property}”和另外 {count} 项的提议",
    ),
    (
        "“{property}” is overridden by “{layer}”: your change is hidden for now",
        "“{property}”被“{layer}”覆盖，你的修改暂时看不到",
    ),
    (
        "“{property}” and {count} more are overridden by other layers: your changes are hidden for now",
        "“{property}”和另外 {count} 项被其他层覆盖，你的修改暂时看不到",
    ),
    (
        "{name} is editing {layer} ▸ {property}",
        "{name} 正在编辑 {layer} ▸ {property}",
    ),
    (
        "Kept the current “{property}”: it changed after {agent} proposed it",
        "保留了现在的“{property}”：{agent} 提议之后它被改过",
    ),
    (
        "Kept the current “{property}” and {count} more: they changed after {agent} proposed them",
        "保留了现在的“{property}”和另外 {count} 项：{agent} 提议之后它们被改过",
    ),
    (
        "Composition viewer: render output appears here.",
        "合成查看器：渲染结果显示在这里。",
    ),
    ("Edit", "编辑"),
    ("Exit", "退出"),
    // Edit > Undo / Redo with nothing to undo (AE 26).
    ("Can’t Undo", "无法撤消"),
    ("Can’t Redo", "无法重做"),
    ("File", "文件"),
    ("Help", "帮助"),
    ("Quit BAE", "退出 BAE"),
    (
        "Restart BAE with installed plugins disabled for this session?",
        "重新启动 BAE，并在本次运行中停用已安装的插件？",
    ),
    (
        "BAE is using software rendering. Check that a hardware GPU driver is available.",
        "BAE 正在使用软件渲染。请检查显卡驱动是否可用。",
    ),
    (
        "The graphics card stopped responding. BAE reconnected to it; your project is unchanged and cached frames were dropped.",
        "显卡停止了响应。BAE 已重新连接显卡；工程没有改动，缓存的帧已清空。",
    ),
    (
        "BAE ran out of GPU memory. Cached frames were dropped so you can keep working. If this happens again, lower Maximum GPU Memory Usage in Preferences > Memory & CPU, or quit other applications that use the GPU.",
        "BAE 的显存已用完。已丢弃缓存的帧，以便继续工作。如果再次出现，请在“首选项 > 内存和 CPU”中调低“最大显存占用”，或退出其他使用显卡的应用程序。",
    ),
    (
        "Other programs have {others} of the graphics card's {total} of memory. BAE takes less for now and is slower.",
        "显卡的 {total} 显存，别的程序占了 {others}。BAE 先少用一些，会慢一点。",
    ),
    (
        "Other programs have {others} of the graphics card's {total} of memory, {program} the most ({most}). BAE takes less for now and is slower.",
        "显卡的 {total} 显存，别的程序占了 {others}，最多的是 {program}（{most}）。BAE 先少用一些，会慢一点。",
    ),
    ("Window", "窗口"),
    // Auto-save failures (`shell::run_autosave`).
    (
        "Auto-save could not save a copy of the project: {error}\n\nBAE tries again every minute until it can. The project itself is not affected; save it with File > Save.",
        "自动保存无法保存项目副本：{error}\n\nBAE 每分钟重试一次，直到成功。项目本身不受影响；可以用“文件 > 保存”保存。",
    ),
    (
        "Auto-save failed again: {error}",
        "自动保存再次失败：{error}",
    ),
    ("Auto-save works again.", "自动保存已恢复。"),
    (crate::autosave::SILENT, "项目所在的文件夹没有响应。"),
    (
        crate::autosave::ON_THIS_COMPUTER,
        "无法访问项目所在的文件夹。自动保存已把副本存到这台电脑：{path}",
    ),
    (
        crate::autosave::LEFT_COPY,
        "上次无法访问这个项目所在的文件夹时，那段时间的改动存在这台电脑的一份副本里：\n\n{path}\n\n要打开这份副本吗？项目本身不会改变。",
    ),
    ("Open Copy", "打开副本"),
    ("Not Now", "以后再说"),
    (
        "Auto-save destination already in use: {path}",
        "自动保存位置已被占用：{path}",
    ),
    // Named versions and branches that cannot be read (`document::stored`).
    (
        "The named versions of this project cannot be read from “{file}”: {error}\n\nUntil that file can be read, BAE does not save named versions or branches, and leaves that file and the branches folder as they are. The project itself is saved as usual. Once the file can be read again (for example after the network drive reconnects or its permissions are fixed), save the project: the versions in the file and the ones made since are kept together.",
        "无法读取此项目的命名版本：“{file}”：{error}\n\n在这个文件能读取之前，BAE 不保存命名版本和分支，也不改动这个文件和 branches 文件夹。项目本身照常保存。文件能读取以后（例如网络盘重新连上、权限修好以后），保存一次项目：文件里的版本和这期间新建的版本会一起保留。",
    ),
    (
        "The branches of this project cannot be read from “{file}”: {error}\n\nUntil they can be read, BAE does not save branches or named versions, and leaves the branches folder and the named versions file as they are. The project itself is saved as usual. Once the files can be read again, save the project: the branches come back.",
        "无法读取此项目的分支：“{file}”：{error}\n\n在分支能读取之前，BAE 不保存分支和命名版本，也不改动 branches 文件夹和命名版本文件。项目本身照常保存。文件能读取以后，保存一次项目，分支就会回来。",
    ),
    (
        "Project saved. Named versions and branches were not saved: “{file}” cannot be read.",
        "项目已保存。命名版本和分支没有保存：无法读取“{file}”。",
    ),
    (
        "The named versions and branches can be read again and were saved with the project.",
        "命名版本和分支已能读取，并已随项目一起保存。",
    ),
    // CEP extension panels (`crate::cep`): AE's signature rule.
    ("Checking the extension’s signature…", "正在检查扩展的签名…"),
    (
        "This extension’s signature does not match ({}), so it is not loaded. After Effects loads it only when PlayerDebugMode is on.",
        "此扩展的签名不符（{}），因此未加载。After Effects 只在打开 PlayerDebugMode 时加载它。",
    ),
    // File > Import > File: the options of the import dialog (AE 26's terms).
    ("{} Sequence", "{} 序列"),
    ("Sequence not available", "序列不可用"),
    ("Sequence Options:", "序列选项:"),
    ("Import Options:", "导入选项:"),
    ("Import Folder", "导入文件夹"),
    ("All Acceptable Files", "所有可接受的文件"),
    ("All Files (*.*)", "所有文件 (*.*)"),
    // Window ▸ Workspace (AE 26: 将“默认”重置为已保存的布局).
    (
        "Reset “{name}” to Saved Layout",
        "将“{name}”重置为已保存的布局",
    ),
    ("Workspace", "工作区"),
    ("Minimize", "最小化"),
    ("Settings...", "设置..."),
    (
        "The project template could not be opened. A blank project is created instead.",
        "无法打开项目模板，已改为新建空白项目。",
    ),
    ("App", "应用"),
    ("Full Screen", "全屏"),
    ("frame {ms} ms", "帧 {ms} 毫秒"),
    // About window
    ("debug", "调试版"),
    ("release", "发布版"),
    ("License: {license}", "许可证：{license}"),
    ("English", "English"),
    // File commands and their dialogs
    ("Open Project", "打开项目"),
    ("Opening project...", "正在打开项目..."),
    ("After Effects Project (.aep)", "After Effects 项目 (.aep)"),
    ("Motion Graphics Template (.mogrt)", "动态图形模板 (.mogrt)"),
    (
        "The template’s project was unpacked to “{folder}”.",
        "模板里的项目已解开到“{folder}”。",
    ),
    (
        "The file changed on disk. Save as a different file to keep both versions.",
        "磁盘上的文件已被修改。请另存为其他文件以保留两个版本。",
    ),
    (
        "This edit cannot be saved in an After Effects project. Save as a BAE project to keep it.",
        "无法把这项改动写入 After Effects 项目。请另存为 BAE 项目以保留改动。",
    ),
    // Home screen (AE 26's com.adobe.ccx.start strings, zh_CN).
    ("New project", "新建项目"),
    ("Open project", "打开项目"),
    ("Animate your compositions", "将合成内容制成动画"),
    ("New file", "新文件"),
    ("New Team Project", "新建团队项目"),
    ("Open Team Project", "打开团队项目"),
    ("BAE has no team projects yet.", "BAE 目前还没有团队项目。"),
    ("Recent", "最近使用项"),
    ("Just now", "刚刚"),
    ("{n} min ago", "{n} 分钟前"),
    ("{n} hr ago", "{n} 小时前"),
    ("Yesterday", "昨天"),
    ("{n} days ago", "{n} 天前"),
    // Crash Repair Options at the launch after a crash (AE 26's words; BAE's
    // Safe Mode only leaves out installed plugins).
    ("Crash Repair Options", "崩溃修复选项"),
    (
        crate::ui::crash_repair::MESSAGE,
        "我们检测到您的上次会话发生崩溃。崩溃可能是由存在缺陷的增效工具引起。我们建议启动安全模式会话以诊断问题。在安全模式会话期间，不会加载已安装的增效工具。",
    ),
    (
        crate::ui::crash_repair::COPY_SAVED,
        "您项目的副本保存在以下位置: {path}。",
    ),
    ("Start in Safe Mode", "以安全模式启动"),
    ("Continue", "继续"),
    ("Save As", "另存为"),
    ("BAE Project", "BAE 项目"),
    ("BAI Project", "BAI 项目"),
    ("BPR Project", "BPR 项目"),
    // Windows Explorer: the default verb of `.bae` project folders.
    ("Open in BAE", "用 BAE 打开"),
    ("BAE Package", "BAE 打包项目"),
    (
        "BAE Project (.bae, .baez, project.json)",
        "BAE 项目（.bae、.baez、project.json）",
    ),
    ("Format:", "格式："),
    // AE 2026 zh_CN: SaveAlert.
    (
        "Save changes to “{}” before closing?",
        "是否在关闭前保存对“{}”所做的更改？",
    ),
    ("Don't Save", "不保存"),
    (
        "“{}” already exists. Do you want to replace it?",
        "“{}”已存在。要替换它吗？",
    ),
    (
        "The existing project is replaced. This cannot be undone.",
        "已有的项目会被替换，无法撤消。",
    ),
    ("Replace", "替换"),
    (
        "“{file}” is a folder but not a BAE project. Choose another name.",
        "“{file}”是一个文件夹，但不是 BAE 项目。请换一个名字。",
    ),
    // Edit > Purge > All Cache... / All 3D Cache... (AE 26's Clear Disk Cache
    // and Clear 3D Cache dialogs).
    ("Clear Disk Cache", "清除磁盘缓存"),
    ("Clear 3D Cache", "清除 3D 缓存"),
    (
        "Are you sure you want to delete all files ({size}) from your disk cache?",
        "是否确实要将磁盘缓存中的所有文件 ({size}) 删除？",
    ),
    (
        "Are you sure you want to delete all files ({size}) from your 3D cache?",
        "是否确实要将所有文件 ({size}) 从 3D 缓存中删除？",
    ),
    (
        "Clear disk cache for all versions.",
        "清除所有版本的磁盘缓存。",
    ),
    (
        "Clear 3D cache for all versions.",
        "清除所有版本的 3D 缓存。",
    ),
    ("Could not open the project.", "无法打开项目。"),
    (
        "Not read of the project: {n}. The log says which.",
        "工程里有 {n} 处没有读懂，是哪些写在日志里。",
    ),
    ("Premiere Project (.prproj)", "Premiere 工程（.prproj）"),
    ("Saving project...", "正在保存项目…"),
    (
        "Saving project: {percent}% of {size}...",
        "正在保存项目：已完成 {percent}%，共 {size}…",
    ),
    ("Saving project ({size})...", "正在保存项目（{size}）…"),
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
    ("Save canceled.", "已取消保存。"),
    (
        "There is nothing here for “{name}” to do.",
        "“{name}”在这里没有可以做的。",
    ),
    ("BAE cannot do “{name}” yet.", "BAE 还不能执行“{name}”。"),
    (
        crate::files::FILES_GONE,
        "“{file}”被移走或删除了，里面有这个项目的素材。请把它放回原处再保存，或者用“另存为”保存一份没有这些素材的项目。",
    ),
    ("Project saved.", "项目已保存。"),
    (
        crate::files::REPLACED_MEANWHILE,
        "“{file}”打开以后被换成了另一个项目。请把当前项目另存为别的名字。",
    ),
    ("RAM Available for BAE:", "BAE 可用内存："),
    ("Memory Usage Details", "内存使用情况详细信息"),
    ("Resident Memory:", "驻留内存："),
    ("GPU Information", "GPU 信息"),
    ("Driver:", "驱动程序："),
    ("Maximum Texture Dimension:", "最大纹理尺寸："),
    ("No active GPU device.", "当前没有可用的 GPU 设备。"),
    // AE 2026 zh_CN: RevertCancelAlert
    (
        "Revert the project to the last saved version? All changes will be lost.",
        "是否将项目恢复到上次保存的版本？所有更改都将丢失。",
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
    // bae pack
    ("packed", "已打包"),
    ("asset file(s)", "个素材文件"),
    ("trimmed", "已裁片"),
    ("warning", "警告"),
    (
        "“{file}” already exists; use --overwrite to replace it.",
        "“{file}”已存在；要替换请加 --overwrite。",
    ),
    (
        "“{file}” would overwrite the project or one of its assets.",
        "“{file}”会覆盖项目本身或它的素材。",
    ),
    (
        "{n} asset file(s) are missing; nothing was written.",
        "缺少 {n} 个素材文件，没有写出任何文件。",
    ),
    ("Could not save the project.", "无法保存项目。"),
    // A shared project (`files`): before it goes away, and Save As onto one.
    (
        crate::files::UNSENT_QUESTION,
        "“{}”的部分更改可能没有同步到共享项目。关闭前要把这些更改另存为一个单独的项目吗？",
    ),
    (
        crate::files::WRITING_QUESTION,
        "BAE 还在把最后的更改写入共享项目“{}”。现在退出，这些更改可能无法送达。",
    ),
    (crate::files::QUIT_ANYWAY, "仍然退出"),
    (
        crate::files::RENDERING_QUESTION,
        "BAE 还在渲染“{}”。继续的话，渲染会停止。已经渲染好的部分会保留。",
    ),
    (crate::files::STOP_RENDERING, "停止渲染"),
    (
        crate::files::SHARED_TARGET,
        "“{file}”是共享项目。替换它会删除协作者保存在其中的更改和版本。请换一个名称。",
    ),
    ("copy", "副本"),
    (
        "“{file}” already exists. Choose another name.",
        "“{file}”已存在。请选择其他名称。",
    ),
    // Status bar: the kind of GPU
    ("Discrete GPU", "独立显卡"),
    ("Integrated GPU", "集成显卡"),
    ("Virtual GPU", "虚拟显卡"),
    ("Software Rendering", "软件渲染"),
    ("Other GPU", "其他显卡"),
    // Status bar: why the last command failed
    (
        "The last action failed: {reason}",
        "上一个操作失败：{reason}",
    ),
    // Plug-ins that could not be loaded: the line and the box behind it
    (crate::plugin_failures::ONE, "1 个插件没能载入"),
    (crate::plugin_failures::MANY, "{n} 个插件没能载入"),
    (crate::plugin_failures::DETAILS, "查看原因"),
    (
        crate::plugin_failures::INTRO,
        "BAE 会照常运行，只是用不了下面这些插件；用到它们的图层会显示成没有加这个效果的样子。",
    ),
    (
        crate::plugin_failures::BLOCKED,
        "它是下载来的，被 macOS 拦住了。请到“系统设置 > 隐私与安全性”里允许它，然后重新启动 BAE。",
    ),
    (
        crate::plugin_failures::CRASHED,
        "BAE 读取它的效果时它崩溃了。下次启动时会再试一次。",
    ),
    (
        crate::plugin_failures::GAVE_UP,
        "BAE 每次读取它的效果时它都崩溃，所以不再载入。更新这个插件或更新 BAE 后会再试。",
    ),
    (
        crate::plugin_failures::LACKS,
        "它没能启动。它要用 After Effects 的这些接口，BAE 还没有：{suites}。更新这个插件或更新 BAE 后会再试。",
    ),
    (crate::plugin_failures::MORE, "另外还有 {n} 个。"),
    // Artwork from Illustrator that is not as it is there: the line and the box behind it
    (
        bae_ui_artwork::unlike::LINE,
        "和 Illustrator 里不一样：{objects}",
    ),
    (bae_ui_artwork::unlike::SHOW_ALL, "查看全部"),
    (
        bae_ui_artwork::unlike::INTRO,
        "从 Illustrator 传来的内容，有些和那边看到的不一样。",
    ),
    (bae_ui_artwork::unlike::MORE, "{objects}，还有 {n} 处"),
    (bae_ui_artwork::unlike::UNNAMED, "没有名字的对象"),
    (bae_ui_artwork::unlike::ALL, "整个文档"),
    (
        bae_ui_artwork::unlike::FONTS,
        "缺少这些字体，先用别的字体显示。",
    ),
    (
        "An opacity mask is missing (feathers and inner glows are made with one, too): all of the object is shown.",
        "不透明蒙版没有带过来（羽化、内发光也是用它做的），整个都显示出来了。",
    ),
    (
        "Its blending mode reaches only what is in the same group.",
        "混合模式只和同组的内容混合，和组下面的不混合。",
    ),
    (
        "The knockout group is an ordinary group.",
        "挖空组显示成了普通的组。",
    ),
    ("The pattern is grey.", "图案显示成了灰色。"),
    (
        "Illustrator keeps documents with very large artboards at a tenth of their size, and so it is here. At a scale of 1000 % it has its full size.",
        "画板特别大的文档，Illustrator 自己按十分之一的大小存，这里也是十分之一大。缩放到 1000% 就是原来的大小。",
    ),
    (
        "The blending modes in the pattern reach only what is in the pattern.",
        "图案里的混合模式只在图案里起作用，和下面的画面不混合。",
    ),
    (
        "The gradient mesh or freeform gradient is a single color.",
        "网格渐变或任意形状渐变只剩一种颜色。",
    ),
    (
        "Of clipping masks inside one another not all count.",
        "套在一起的剪切蒙版没有全部起作用。",
    ),
    ("The slanted picture is upright.", "斜切的图片没有斜切。"),
    (
        "The dashed gradient stroke is solid.",
        "渐变描边的虚线画成了实线。",
    ),
    (
        "The stretched stroke is equally wide all around.",
        "拉伸过的描边画成了一样粗。",
    ),
    ("A picture is missing.", "有图片没有带过来。"),
    ("Some letters could not be read.", "有些文字没能读出来。"),
    (
        "The fill and stroke of the text frame are missing.",
        "文字框自己的填色和描边没有带过来。",
    ),
    (
        "The columns or rows of the text are one.",
        "文字的分栏、分行变成了一栏。",
    ),
    (
        "The text frame is a rectangle.",
        "不规则的文字框变成了矩形。",
    ),
    (
        "Text runs across the object instead of around it.",
        "文字没有绕开这个对象。",
    ),
    (
        "Letters turned by themselves are upright.",
        "单独旋转的字没有旋转。",
    ),
    (
        "Underlines and strikethroughs are missing.",
        "下划线、删除线没有带过来。",
    ),
    ("Tab stops are in other places.", "制表符的位置不一样。"),
    (
        "Bullets and numbers are missing.",
        "项目符号、编号没有带过来。",
    ),
    (
        "OpenType features (ligatures, swashes, fractions, proportional metrics) are missing.",
        "OpenType 特性（连字、花体、分数、比例间距等）没有带过来。",
    ),
    (
        "The variable font has its default weight and width.",
        "可变字体用的是默认的粗细和宽窄。",
    ),
    (
        "The pattern on the text is black.",
        "文字的图案变成了黑色。",
    ),
    // Status bar: plugin problems (bae-plugin notices)
    (
        "Plugin {plugin} could not be loaded and is disabled: {detail}",
        "插件 {plugin} 无法加载，已停用：{detail}",
    ),
    (
        "Plugin {plugin} failed to render a frame: {detail}",
        "插件 {plugin} 渲染一帧时出错：{detail}",
    ),
    (
        "Plugin {plugin} crashed and will be restarted: {detail}",
        "插件 {plugin} 崩溃，将自动重启：{detail}",
    ),
    (
        "Plugin {plugin} stopped working and was disabled for this session: {detail}",
        "插件 {plugin} 多次出错，本次运行中已停用：{detail}",
    ),
    (
        "{plugin} took {detail} of memory and was stopped before the computer ran out: try smaller settings.",
        "{plugin} 占了 {detail} 内存，为了不拖垮电脑已被结束。请把参数改小再试。",
    ),
    (
        "GPU-first motion graphics and compositing.",
        "以 GPU 为基础的动态图形与合成应用。",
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
    ("Save Anyway", "仍然保存"),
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
];

/// Adds the shell strings to the translation table (without changing the
/// language).
pub fn register_tables() {
    i18n::register(ZH);
    // `bae render`'s messages (bae-render cannot reach the UI's table).
    i18n::register(bae_render::ZH);
    i18n::register(crate::collab::ZH);
    i18n::register(bae_ui_collab::ZH);
}

/// Registers the shell strings and picks the system language: `BAE_LANG`, then
/// `LC_ALL` / `LC_MESSAGES` / `LANG`, then the system's preferred language (an
/// app opened from Finder or the Start menu has no locale variables).
pub fn init_from_env() {
    register_tables();
    let locale = [LANG_ENV, "LC_ALL", "LC_MESSAGES", "LANG"]
        .iter()
        .find_map(|v| std::env::var(v).ok().filter(|s| !s.is_empty()))
        .or_else(system_locale)
        .unwrap_or_default();
    let lang = Lang::from_locale(&locale);
    i18n::set_system_lang(lang);
    set(lang);
}

/// Switches to the language Preferences > Appearance > Language picks
/// (`system`, `zh-CN`, `en`); the UI follows on the next frame.
pub fn apply_setting(value: &str) {
    set(i18n::lang_for_setting(value));
}

fn set(lang: Lang) {
    i18n::set_lang(lang);
    // New folders, comps, layers and shape contents are named in it (AE).
    bae_motion::names::set_chinese(lang == Lang::Zh);
}

/// The first of the user's preferred languages (macOS: System Settings >
/// Language & Region), e.g. `zh-Hans-CN`.
#[cfg(target_os = "macos")]
fn system_locale() -> Option<String> {
    let languages = objc2_foundation::NSLocale::preferredLanguages();
    languages.firstObject().map(|l| l.to_string())
}

/// The user's locale name (Windows: Settings > Time & language), e.g. `zh-CN`.
#[cfg(windows)]
fn system_locale() -> Option<String> {
    let mut name = [0u16; 85];
    // SAFETY: the buffer is LOCALE_NAME_MAX_LENGTH (85) UTF-16 units.
    let n = unsafe { windows::Win32::Globalization::GetUserDefaultLocaleName(&mut name) };
    (n > 1).then(|| String::from_utf16_lossy(&name[..n as usize - 1]))
}

#[cfg(not(any(target_os = "macos", windows)))]
fn system_locale() -> Option<String> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_menu_and_dialog_strings_have_chinese() {
        register_tables();
        let mut strings: Vec<String> = crate::shell::file_menu_titles();
        strings.extend(
            [
                "File",
                "Exit",
                "Open Project",
                "Save As",
                "BAE Project",
                "BAE Package",
                "BAE Project (.bae, .baez, project.json)",
                "All Acceptable Files",
                "After Effects Project (.aep)",
                "Motion Graphics Template (.mogrt)",
                "The template’s project was unpacked to “{folder}”.",
                "Opening project...",
                "Format:",
                "Save changes to “{}” before closing?",
                "Save",
                "Don't Save",
                "Cancel",
                "Could not open the project.",
                "Revert the project to the last saved version? All changes will be lost.",
                "Revert",
                "Crash Repair Options",
                crate::ui::crash_repair::MESSAGE,
                crate::ui::crash_repair::COPY_SAVED,
                "Start in Safe Mode",
                "Continue",
                "Could not save the project.",
                "Untitled Project",
                "Layer “{name}” is locked. Unlock it first.",
                "The last action failed: {reason}",
                crate::autosave::FAILED,
                crate::autosave::FAILED_AGAIN,
                crate::autosave::WORKS_AGAIN,
                crate::autosave::SILENT,
                crate::autosave::ON_THIS_COMPUTER,
                crate::autosave::LEFT_COPY,
                "Open Copy",
                "Not Now",
                crate::autosave::IN_USE,
                crate::document::stored::HISTORY_UNREADABLE,
                crate::document::stored::BRANCHES_UNREADABLE,
                crate::document::stored::SAVED_WITHOUT_VERSIONS,
                crate::document::stored::RECOVERED,
                "Save As...",
                crate::files::UNSENT_QUESTION,
                crate::files::WRITING_QUESTION,
                crate::files::QUIT_ANYWAY,
                crate::files::RENDERING_QUESTION,
                crate::files::STOP_RENDERING,
                crate::files::SHARED_TARGET,
                crate::collab::UNSENT_AFTER_STOP,
                crate::elsewhere::SAVE_FIRST,
                crate::elsewhere::NOT_HERE,
                crate::elsewhere::NOT_STARTED,
                crate::elsewhere::NOT_THERE,
                crate::collab::CLOSE_FAILED,
                crate::collab::LEFT_FOLDER,
                crate::collab::LEFT_FOLDER_UNSENT,
                crate::document::READ_ONLY_SHARED,
                crate::collab::READ_ONLY,
                crate::collab::TOO_LARGE,
                crate::collab::HISTORY_TOO_LARGE,
                crate::collab::PENDING_DOWNLOAD,
                crate::collab::PRESENCE_TOO_LARGE,
                crate::collab::PRESENCE_TOO_LARGE_DETAIL,
                crate::collab::LIMIT_TOO_SMALL,
            ]
            .map(String::from),
        );
        strings.extend(
            [
                bae_plugin::NoticeKind::LoadFailed,
                bae_plugin::NoticeKind::RenderFailed,
                bae_plugin::NoticeKind::Crashed,
                bae_plugin::NoticeKind::Disabled,
                bae_plugin::NoticeKind::TooMuchMemory,
            ]
            .map(|kind| crate::ui::plugin_notice_template(kind).to_owned()),
        );
        {
            use crate::plugin_failures as p;
            let texts = [
                p::ONE,
                p::MANY,
                p::DETAILS,
                p::INTRO,
                p::BLOCKED,
                p::CRASHED,
                p::GAVE_UP,
                p::LACKS,
                p::MORE,
            ];
            strings.extend(texts.map(String::from));
        }
        {
            use bae_ui_artwork::unlike as u;
            let texts = [
                u::LINE,
                u::SHOW_ALL,
                u::INTRO,
                u::MORE,
                u::UNNAMED,
                u::ALL,
                u::FONTS,
            ];
            strings.extend(texts.map(String::from));
            let all = bae_interop_ai::Difference::ALL;
            strings.extend(all.iter().map(|d| d.text().to_owned()));
        }
        let missing: Vec<_> = strings
            .iter()
            .filter(|s| !i18n::has_translation(s))
            .collect();
        assert!(missing.is_empty(), "no Chinese for {missing:?}");
    }

    #[test]
    fn every_gpu_kind_has_chinese() {
        use bae_gpu::wgpu::DeviceType;
        i18n::register(ZH);
        for kind in [
            DeviceType::DiscreteGpu,
            DeviceType::IntegratedGpu,
            DeviceType::VirtualGpu,
            DeviceType::Cpu,
            DeviceType::Other,
        ] {
            let en = crate::ui::workspace_gpu_kind(kind);
            assert!(i18n::has_translation(en), "{en}");
        }
    }

    #[test]
    fn a_locked_layer_failure_names_the_layer() {
        let error = bae_model::CommandError::Model(bae_model::ModelError::LayerLocked {
            layer: bae_model::PrimPath::new("/comps/c/layers/a").unwrap(),
            name: "背景".into(),
        });
        let text = crate::ui::failure_notice(&error);
        assert!(text.contains("“背景”") && text.contains("locked"), "{text}");
        let other = crate::ui::failure_notice(&bae_model::CommandError::Failed("nope".into()));
        assert!(other.ends_with("nope"), "{other}");
    }

    #[test]
    fn edit_notices_name_the_agent_the_property_and_the_layer() {
        use bae_model::{EditNote, PrimPath, SublayerId};
        let crafts = crate::testing::crafts();
        let stage = bae_model::Stage::new();
        let path = PrimPath::new("/comps/c/layers/a").unwrap();
        let taken = |attr: &str| EditNote::TakenOver {
            path: path.clone(),
            attr: attr.into(),
            proposal: SublayerId::new("agent/claude").unwrap(),
        };
        let one = crate::ui::edit_notice(&crafts, &stage, &[taken("transform:position")]);
        assert_eq!(one, "Took over claude’s proposal for “Position”");
        let two = crate::ui::edit_notice(
            &crafts,
            &stage,
            &[taken("transform:position"), taken("transform:opacity")],
        );
        assert!(two.ends_with("and 1 more"), "{two}");
        let hidden = crate::ui::edit_notice(
            &crafts,
            &stage,
            &[EditNote::Hidden {
                path: path.clone(),
                attr: "transform:opacity".into(),
                by: SublayerId::new("anim/shot010").unwrap(),
            }],
        );
        assert!(
            hidden.contains("“Opacity”") && hidden.contains("“anim/shot010”"),
            "{hidden}"
        );
        let kept = |attr: &str| EditNote::Kept {
            path: path.clone(),
            attr: attr.into(),
            proposal: SublayerId::new("agent/claude").unwrap(),
        };
        let one = crate::ui::edit_notice(&crafts, &stage, &[kept("transform:scale")]);
        assert_eq!(
            one,
            "Kept the current “Scale”: it changed after claude proposed it"
        );
        let two = crate::ui::edit_notice(
            &crafts,
            &stage,
            &[kept("transform:scale"), kept("transform:opacity")],
        );
        assert!(two.contains("and 1 more"), "{two}");
        assert!(crate::ui::edit_notice(&crafts, &stage, &[]).is_empty());
        for key in [
            "Took over {agent}’s proposal for “{property}”",
            "Took over {agent}’s proposal for “{property}” and {count} more",
            "“{property}” is overridden by “{layer}”: your change is hidden for now",
            "Kept the current “{property}”: it changed after {agent} proposed it",
            "Kept the current “{property}” and {count} more: they changed after {agent} proposed them",
            "{name} is editing {layer} ▸ {property}",
        ] {
            assert!(ZH.iter().any(|(k, _)| *k == key), "{key}");
        }
    }

    #[test]
    fn a_hidden_edit_offers_its_layer_only_when_the_user_may_write() {
        use bae_model::{EditNote, PrimPath, SublayerId};
        let crafts = crate::testing::crafts();
        let mut stage = bae_model::Stage::new();
        let anim = SublayerId::new("anim/shot").unwrap();
        stage.create_sublayer(anim.clone(), 0).unwrap();
        let path = PrimPath::new("/comps/c/layers/a").unwrap();
        let hidden = EditNote::Hidden {
            path: path.clone(),
            attr: "transform:opacity".into(),
            by: anim.clone(),
        };
        let action = crate::ui::edit_notice_action(&stage, std::slice::from_ref(&hidden), true)
            .expect("an action");
        assert_eq!(action.label, "Edit in That Layer");
        assert_eq!(action.invocation.id, "opinion.move_up");
        let moves = &action.invocation.params["moves"];
        assert_eq!(moves.as_array().map(Vec::len), Some(1));
        assert_eq!(moves[0]["from"], "root");
        assert_eq!(moves[0]["to"], "anim/shot");
        // Every hidden edit of the step, in one invocation.
        let other = EditNote::Hidden {
            path: PrimPath::new("/comps/c/layers/b").unwrap(),
            attr: "transform:opacity".into(),
            by: anim.clone(),
        };
        let both = crate::ui::edit_notice_action(&stage, &[hidden.clone(), other.clone()], true)
            .expect("an action");
        assert_eq!(
            both.invocation.params["moves"].as_array().map(Vec::len),
            Some(2)
        );
        let text = crate::ui::edit_notice(&crafts, &stage, &[hidden.clone(), other]);
        assert!(text.contains("and 1 more"), "{text}");
        assert!(
            crate::ui::edit_notice_action(&stage, std::slice::from_ref(&hidden), false).is_none(),
            "read-only"
        );
        let taken = EditNote::TakenOver {
            path,
            attr: "transform:position".into(),
            proposal: SublayerId::new("agent/claude").unwrap(),
        };
        assert!(
            crate::ui::edit_notice_action(&stage, &[taken, hidden], true).is_none(),
            "the notice is about the take-over"
        );
    }

    #[test]
    fn table_has_unique_keys() {
        let mut keys: Vec<_> = ZH.iter().map(|(k, _)| *k).collect();
        keys.sort_unstable();
        let before = keys.len();
        keys.dedup();
        assert_eq!(before, keys.len());
    }
}
