# 首选项（macOS：设置）

AE 26：Windows 上是 编辑 ▸ 首选项 ▸ 各页，macOS 上是 After Effects ▸ 设置… ▸ 各页（macOS 13 起系统把 Preferences 菜单项显示成"设置…"）。两个平台打开的窗口标题都是"首选项"（`docs/reference/ae/mac/menus.md` 第 4 节）。BAE 的动作 id 是 `app.settings`，参数 `{"page": "<页面 id>"}`；Cmd+Option+; / Ctrl+Alt+; 打开"启动和修复"页。菜单入口和命令目录由 B 维护（`docs/ui/ae-commands.md`）。

## 数据来源

页面、分组、控件、中英文文字、默认值、范围、单位、下拉项、联动置灰都来自 R1 在 Windows AE 26.0 上逐页读取的 `docs/reference/ae/ui/preferences-dialog.json`（16 页、214 个控件）。`crates/bae-prefs/gen/pages.py` 把它生成为 `crates/bae-prefs/src/pages.rs`（页面表 `PAGES`、中文表 `ZH`、AE 中文版保留英文的文字 `SAME_IN_ZH`），不要手改生成文件：

```
python3 -I crates/bae-prefs/gen/pages.py docs/reference/ae/ui/preferences-dialog.json
```

生成时做的少量适配（都写在生成脚本开头）：

- 只读的路径显示（项目模板、自定义自动保存文件夹、磁盘缓存文件夹）变成路径值，旁边的"选择…"按钮由外壳弹出系统对话框（`choose:<键>`）。
- "在资源管理器中显示首选项"在 macOS 上显示为"在访达中显示首选项"；"使用系统快捷键"只在 macOS 上显示。
- 跟在复选框或单选项后面同一行的数值（"保存间隔"的分钟数等）、单选组，只把文字当作无障碍名称，不另外画出来，和 AE 一样。
- AE 按机器算的默认值（最大磁盘缓存大小 = 卷的 10%、为其他应用保留的内存）先用 100 GB 和 6 GB。
- "使用系统快捷键"（macOS）默认打开（生成脚本里的 `DEFAULTS`），和 macOS 版 AE 一样；R1 的 Windows 数据里没有这一项的 Mac 默认值。
- R1 记录为英文的中文文字（表达式主题名、单位、"New Project"等）不注册翻译；界面已经有的译名（例如"新建项目"）优先。

| 页面 id | 英文 | 中文 |
|---|---|---|
| `startup_repair` | Startup & Repair | 启动和修复 |
| `project` | Project | 项目 |
| `composition` | Composition | 合成 |
| `previews` | Previews | 预览 |
| `appearance` | Appearance | 外观 |
| `grids_guides` | Grids & Guides | 网格和参考线 |
| `labels` | Labels | 标签 |
| `type` | Type | 类型 |
| `import` | Import | 导入 |
| `export` | Export | 导出 |
| `audio` | Audio | 音频 |
| `disk` | Disk | 磁盘 |
| `memory_cpu` | Memory & CPU | 内存和 CPU |
| `video` | Video | 视频 |
| `3d` | 3D | 3D |
| `scripting_expressions` | Scripting & Expressions | 脚本和表达式 |
| `folders` | Plug-in & Script Folders | 插件和脚本文件夹（BAE 自己的，AE 没有） |

左侧列表平铺 17 页、没有分割线（分组只在菜单里）。

## 对话框

- 固定大小 948 × 801（AE 在 96 DPI 下的大小），不能缩放；左侧页面列表宽 210、行高 24；中间内容宽 593；右上角一竖列按钮（60 × 24，间隔 8）：确定（默认，Enter）、取消（Esc）、上一步、下一步。上一步 / 下一步循环翻页，首页末页都不置灰。
- 模态：对话框打开时主窗口点不动、快捷键不生效，但不压暗。
- 确定才保存；取消、Esc、关闭按钮都不保存。
- 没有功能的按钮（在安全模式下启动、清空所有缓存、清空磁盘缓存、GPU 信息……）照 AE 放出来但置灰。

## BAE 专有的项

AE 没有这些项。生成脚本开头的 `BAE_ITEMS`（放在页首）和 `BAE_GROUPS`（放在页尾）添加它们：

- 外观 ▸ 语言（Language / 语言）：跟随系统 / 简体中文 / English，切换后马上生效，不用重启。
- 外观 ▸ 主题 ▸ 皮肤（Skin，放在“颜色主题”前面，由生成脚本的 `BEFORE` 加入）：界面配色的预设和自定义皮肤，选了马上生效，取消会恢复；“颜色主题”只用于 Adobe 皮肤，选别的皮肤时置灰。见 `docs/ui/skins.md`。
- 插件和脚本文件夹（最后一页，由生成脚本的 `BAE_PAGES` 加入）：按查找的次序列出 BAE 找插件和脚本的每个文件夹、里面有几个、是谁的（BAE、After Effects、自己添加的、环境变量）。表格和按钮由外壳填写和执行（`crates/bae-shell/src/folders.rs`），读盘和查找都在后台线程。
  - “移除”只对自己添加的行有效，“打开文件夹”对有这个文件夹的行有效；BAE 自己的文件夹还没有时，打开前先建好。
  - 添加、移除按“确定”才保存；“重新查找”马上按表里现在的样子找一遍，之后又点了“取消”的，再按原来的找一遍。
  - 启动时，添加的文件夹里的脚本在后台读，读完才进菜单，读之前菜单里是原来的那些。添加的文件夹 10 秒内没有回应的（连不上的网盘），这一次跳过，表里还列着，能移除。
  - 存在 `folders.added` 里，一行一个文件夹，不单独显示。
  - 按钮下面是“找到了，但没用上”（`Item::Notes`，外壳填写，空的时候不显示）：每个文件一条，名字、位置、原因和怎么办。原因从日志里的那句话认出来（`bae_aex::catalog::NotLoaded`），文字在 `crates/bae-shell/src/plugin_failures.rs`，和左下角“查看原因”的框共用。
- 启动和修复 ▸ 文件关联（File Association）：显示现在由哪个应用打开 After Effects 项目 (.aep)，并有两个按钮："设为 BAE"、"恢复为 After Effects"。应用名和按钮状态由外壳读取（`crates/bae-shell/src/file_association.rs`）：每次打开首选项都重读，读到之前两个按钮置灰；已经是默认的那一方置灰；没装 AE 时"恢复为 After Effects"置灰。
  - macOS：用 LaunchServices（`NSWorkspace setDefaultApplicationAtURL:toOpenContentType:`）改默认应用。BAE 不是从 .app 包运行时，"设为 BAE"置灰。
  - Windows：系统只允许用户自己在"设置"里改默认应用（Windows 10 起"打开方式"选择框只会弹一个"请到设置里改"的提示）。两个按钮都打开"设置 ▸ 应用 ▸ 默认应用"：Windows 11 直达 BAE 那一页（`ms-settings:defaultapps?registeredAppUser=BAE`，需要 `RegisteredApplications` 里的 BAE 注册），Windows 10 或深链接打不开时打开默认应用列表。按钮下有两行说明："Windows 要求在系统设置中更改默认应用。""在打开的页面中点 .aep，选择应用。"首选项开着时，BAE 窗口重新拿到焦点就重读并刷新显示。BAE 从不写 `UserChoice`。
  - 安装和启动都不会改默认应用：macOS 的 `Info.plist` 以 Alternate 级别声明 .aep；Windows 启动时只为当前用户注册"打开方式"。
  - 双击 `.bae`、`.baez` 由最新的 BAE 打开。Windows：启动时如果登记的是更旧的 BAE（比 exe 里的编译时间），就换成自己；登记的更新，或者是别的软件，都不动。文件名不是 `bae.exe` 的、调试版、带 `BAE_HOME` 启动的，都不登记。macOS：系统按 `CFBundleVersion` 选，打包时写入打包时间，启动过一次就换过来。

## 存储

- 文件：配置目录下的 `preferences.json`（`bae_platform::SettingsFile` 信封，`kind = "bae-preferences"`，`version = 1`），内容是 `"<页面 id>.<控件 id>": 值` 的平铺对象；下拉和单选存选项的值（`lines`、`custom_location`……），颜色存 `#rrggbb`，时间码存 `h:mm:ss:ff`。
- 读取宽松：缺的键用默认值；类型不对、选项不存在、时间码格式不对的键用默认值；数字超出范围时夹到范围内；不认识的键原样保留、写回。文件损坏时移到 `preferences.json.corrupt`，全部用默认值，不会崩。
- 冒烟测试不读也不写这个文件。
- AE 26 的界面里已经没有"撤消级别"。BAE 把它留在存储里（`general.levels_of_undo`，不显示），默认 1000（BAE 一直用的深度）；AE 底层的默认值是 99。

## 别的模块怎么读

```rust
let store = cx.resources.get::<Arc<bae_prefs::PrefsStore>>();
let prefs = store.current();            // Arc<Preferences>，便宜
prefs.bool(bae_prefs::keys::DEFAULT_SPATIAL_LINEAR);
// 变了再刷新缓存：比较 store.generation()，或 store.subscribe(|p| …)
```

常用的键在 `bae_prefs::keys`；其余按 `<页面 id>.<控件 id>`（见生成文件）。命令 crate 可以依赖 `bae-prefs`（不开 `file` 特性就没有平台依赖）。

## 逐项核对（2026-12-15）

对照 AE 26 的 186 个可设置的项（按钮和只读显示不算），逐项查了两件事：默认值是否和 AE 一样，代码里是否读了这一项。

- **生效**：179 项。代码在对应功能里读取这一项（`crates/bae-prefs` 以外，包括经由 `Preferences` 的访问函数读取的，比如标签颜色和名称、自动保存）。
- **不适用**：6 项。BAE 没有对应的功能，设置照 AE 显示，可以改也可以存。
- **未接**：1 项。下面列了原因。
- **默认值**：全部和 AE 26 一致。macOS 的“使用系统快捷键”默认打开，和 macOS 版 AE 26.2.1 实测的一样（`docs/reference/ae/mac/shortcuts.md` 第 2.4 节）。R1 的数据是在 Windows 上读的，Windows 版没有这一项，所以记成了关闭；生成脚本里的 `DEFAULTS` 把它改回 Mac 的默认值。“最大磁盘缓存大小”和“为其他应用保留的内存”跟 AE 一样，按机器计算（`set_cache_free_space` / `set_installed_ram`），用户改过以后用用户的值。

### 未接

| 页面 | 设置 | 现在的情况 |
|---|---|---|
| 视频 | 启用扩展显示范围/高动态范围预览（可用时）（`video.enable_hdr_previews`） | 查看器还没有扩展显示范围（EDR / HDR）的输出。 |

### 不适用

| 页面 | 设置 | 原因 |
|---|---|---|
| 项目 | 与 After Effects 链接的 Dynamic Link 将项目文件名与最大编号结合使用（`project.dynamic_link_highest_number`） | BAE 没有 Dynamic Link |
| 预览 | 色彩管理品质（`previews.color_management_quality`） | BAE 的显示色彩管理总是逐像素精确计算（AE 的“更准确”），没有更快但不准的档位 |
| 外观 | 硬件加速合成、图层和素材面板（`appearance.hardware_accelerate_panels`） | BAE 的面板总是在 GPU 上画 |
| 音频 | 设备类型（`audio.audio_device_class`） | 只在 Windows 上有（ASIO / MME / WASAPI）；macOS 只有 Core Audio |
| 磁盘 | 导入时将 XMP ID 写入文件（`disk.write_xmp_ids_on_import`） | XMP ID 是和 Premiere、Audition、AME 共享用的 |
| 视频 | 在后台时禁用视频输出（`video.disable_video_output_when_in_background`） | BAE 还没有视频输出设备 |

### 全部设置

`gen/pages.py` 的数据加上代码检索得出。“未接”和“不适用”的原因见上面两张表。

**启动和修复**（`startup_repair`，2/2 生效）：启用主屏幕、显示系统兼容性问题

**项目**（`project`，8/9 生效）：打开项目时保留当前工作区、与 After Effects 链接的 Dynamic Link 将项目文件名与最大编号结合使用（不适用）、新建项目加载模板、新建项目纯色文件夹、保存间隔、保存间隔数值、启动渲染队列时保存、最大项目版本、自动保存位置

**合成**（`composition`，16/16 生效）：在新形状图层上居中放置锚点、在合成开始时创建图层、在原始图层上创建拆分图层、默认的空间插值为线性、分隔尺寸的默认位置属性、钢笔工具快捷方式在钢笔和蒙版羽化工具之间切换、在编辑蒙版时保持固定的顶点和羽化点数、显示预合成中图层的定界框、开关影响嵌套的合成、同步所有相关项目的时间、使用系统快捷键、在素材图层上打开、在复合图层上打开、使用绘图、Roto 笔刷和调整边缘工具双击时将打开“图层”面板、合成图层初始长度、指定时间码

**预览**（`previews`，12/13 生效）：优先考虑、3D 渲染器可降低、缩放质量、色彩管理品质（不适用）、自动启用帧混合和运动模糊渲染、非实时预览时将音频静音、缓存开始前的空闲延迟、缓存帧、缓存范围、类型、行为、触控板滚动、Deep Glow 用 BAE 的算法（BAE 自己的设置，见 `docs/effects/deep-glow.md`）、LaForge 里慢的效果用 BAE 的算法（同样，见 `docs/effects/laforge.md`）

**外观**（`appearance`，17/18 生效）：路径点和手柄大小、硬件加速合成、图层和素材面板（不适用）、使用系统拾色器、在信息面板和流程图中显示渲染进度、在项目面板中禁用缩览图、在时间轴面板中同时显示时间码和帧、显示工具提示、显示引导标记、颜色主题、无障碍色彩对比度、对图层手柄和路径使用标签颜色、对相关选项卡使用标签颜色、循环蒙版颜色（使用标签颜色）、为蒙版路径使用对比度颜色、使用渐变色、运动路径显示方式、最大关键帧数、运动路径时长

**网格和参考线**（`grids_guides`，16/16 生效）：颜色、样式、网格线间隔、次分隔线、水平、垂直、颜色、样式、动作安全、字幕安全、中心剪切动作安全、中心剪切字幕安全、网格大小、网格颜色、棋盘格色 1、棋盘格色 2

**标签**（`labels`，32/32 生效）：合成、视频、音频、静止图像、文件夹、空对象、3D 模型、纯色、摄像机、灯光、形状、调整、文本、其他 3D、注释、片段、红色、黄色、浅绿色、粉色、淡紫色、桃红色、海泡沫、蓝色、绿色、紫色、橙色、棕色、紫红色、青色、砂岩、深绿色

**类型**（`type`，3/3 生效）：预览大小、要显示的近期字体数量、打开项目时，不要提醒我缺失字体。

**导入**（`import`，11/11 生效）：不确定的媒体 NTSC、将未标记的 Alpha 解释为、通过拖动将多个项目导入为、有关替换的素材解释、静止素材初始长度、静止素材时长、每秒帧数、报告缺失帧、验证各个帧（较慢）、启用硬件加速解码（需要重新启动）、自动重新加载

**导出**（`export`，9/9 生效）：使用默认文件名和文件夹、渲染队列输出期间预览输出、在渲染完成时播放声音、启用 ProRes 硬件加速编码（如果可用）、序列拆分为、序列拆分文件数、仅拆分视频影片为、影片拆分大小、将合成添加到渲染队列时自动启用通知

**音频**（`audio`，5/6 生效）：设备类型（不适用）、默认输出、等待时间、左侧、右侧、音频块持续时间

**磁盘**（`disk`，5/6 生效）：启用磁盘缓存、最大磁盘缓存大小、启用从磁盘缓存预览、启用压缩帧（无损）、导入时将 XMP ID 写入文件（不适用）、从素材 XMP 元数据创建图层标记

**内存和 CPU**（`memory_cpu`，3/3 生效）：为其他应用程序保留的 RAM、启用多帧渲染、为其他应用程序保留 CPU

**视频**（`video`，1/3 生效）：启用扩展显示范围/高动态范围预览（可用时）（未接）、启用 Mercury Transmit、在后台时禁用视频输出（不适用）

**3D**（`3d`，5/5 生效）：小工具的 1/2/3 用于导航，4/5/6 用于变换、激活 Alt-单击鼠标左/中/右键以进行摄像机导航、摄像机操作点、鼠标滚轮行为、拖动方向

**脚本和表达式**（`scripting_expressions`，35/35 生效）：允许脚本写入文件和访问网络、启用 JavaScript 调试器、执行文件时警告用户、显示脚本进度对话框、以简明英语编写表达式拾取、当项目包含表达式错误时显示警告横幅、字体大小、语法突出显示、显示行号、显示缩进标尺、突出显示匹配的大括号、自动插入括号、自动缩进大括号、回车取消缩进、内联错误、自动完成、折叠、自动换行、使用选项卡、宽度、主题、默认设置、背景、行号、关键字、标识符、注释、数字、字符串、运算符、缩进指示、正确的大括号、错误的大括号、选择项、选择项 Alpha

## 待核

- Mac 版和 Windows 版的差异由 R2 补（例如 macOS 上"使用系统快捷键"显示、音频设备类型是 CoreAudio）。
- 分组下方的说明文字：R1 只给了中文摘要，没有原文，暂时没画。
- "颜色主题"的三张缩略图卡片是自绘的近似样子；"灯光"主题是把灰色反相得到的近似效果。
- 安装的内存、可用内存、采样率这类从机器读的值显示为"—"。
