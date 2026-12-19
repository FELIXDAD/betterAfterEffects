# 11 · 界面外壳与工作区

| 项 | 内容 |
|---|---|
| 分支 | `ui/shell` |
| Orca 工作区 | `bae-11-ui-shell` |
| 阶段 | P1 |
| 依赖 | 01、02（命令） |
| 负责目录 | `crates/bae-ui/`、`assets/icons/`、`docs/glossary.md` |

## 目标

搭好 AE/Ai 风格的界面框架：可停靠面板、按岗位的工作区、AE/Ai 键位、深色主题和通用控件。12/13/14 在这个框架上做各自的工作区。

## 要做

- **外壳**：原生菜单栏（muda）；多窗口（浮动面板）；egui_dock 停靠系统；`Panel` trait 与面板注册。
- **工作区**：预设（分镜、动效、剪辑、审阅、Agent）；用户自定义、保存、重置；首次启动时选择岗位，进入对应的默认工作区。
- **主题**：深色主题的颜色、字号、间距、圆角 token，贴近 AE/Ai；界面亮度可调（AE 有这个设置）；图标用 Adobe 开源的 Spectrum 1 图标（Apache-2.0），AE 专有的按同一规格自画，构建期转成压缩矢量数据。**不复制 AE/Ai/Pr 安装包里的图标。**
- **通用控件**：AE 式可拖动数值（按住拖动改数值）、颜色拾取器、属性行（带秒表/关键帧导航）、树、带开关列的列表、时间码输入、下拉菜单、搜索框。
- **快捷键**：按工作区切换的键位表（AE 键位、Ai 键位），可以自定义，有冲突检查；全部绑定到命令 ID。
- **撤销与历史**：撤销/重做菜单；历史面板（显示命令名和作者，包括其他协作者和 Agent）。
- **Agent 工作区的基础面板**：Agent 活动记录、提案列表（接受/拒绝/合并），数据来自 17。
- **国际化**：中文/英文；建立 `docs/glossary.md`，收录 Adobe 官方中文版术语对照。
- **输入法验证**：确认中文输入法（拼音、候选框位置）在 egui 中可用；不达标就写报告并提出替换方案（见架构文档第 1 节）。

## 对外接口

- `Panel` trait、工作区注册、主题 token、通用控件、快捷键绑定 API。

## 验收

- 能拖动、停靠、组合面板，布局保存后重启能恢复。
- 切换工作区时快捷键随之切换。
- 一位 AE 用户看截图能认出各面板的位置和作用。
- 界面帧率 60 fps，空闲时不重绘。

## 不做

- 具体业务面板：时间轴、查看器（12）；工具栏、画板（13）；剪辑（14）。

## 进度

- 2026-12-19：浮动面板系统窗口里放不下的菜单改用系统菜单（`bae_ui::native_menu`，外壳在 `apps/bae/src/shell/native_menus.rs`；只在系统窗口模式下）：
  - 右键菜单（时间轴、合成、项目面板里按 AE 菜单表画的图层菜单和空白处菜单，时间轴属性名的右键菜单）和列表型下拉菜单（`widgets::dropdown` 的所有下拉，包括时间轴的混合模式；效果控件的弹出参数；`widgets::menu_dropdown`）在所在的浮动窗口里放不下时，弹出系统菜单（muda：macOS `show_context_menu_for_nsview`，Windows `show_context_menu_for_hwnd`）。菜单项的启用、勾选、分隔线、子菜单按原来的定义；命令旁边显示菜单栏同一份快捷键；选中后由原来的代码当成一次点击执行；项目只读时会改工程的项变灰（和菜单栏同一条规则）。放得下时、以及主窗口里，照旧画在窗口里。
  - 系统菜单开着时 egui 的弹出层留着但挪到看不见的地方，菜单关了再由它执行选中的项或者关掉；muda 在 macOS 上把位置当成“从视图底边量起”，winit 的视图是翻转的，外壳换算后再交给 muda（不换算时下拉菜单会落在字段下面 120 点）。
  - 其余自己画的菜单（不按菜单表画的右键菜单、子菜单、字体列表）在小浮动窗口里不超出窗口，放不下时可以滚动。
  - 实测（macOS，760×200 的浮动时间轴、360×280 的浮动效果控件）：图层右键菜单是系统菜单，选“重命名”进入改名，选“参考图层”执行；混合模式下拉是系统菜单、当前项打勾，选“相乘”生效；分形杂色的“分形类型”下拉是系统菜单、出现在字段正下方，选“动态”生效；只有 4 项的“杂色类型”放得下，仍画在窗口里；主窗口里的右键菜单照旧。截图 `native-menu-layer.png`、`native-menu-blending-mode.png`、`native-menu-fractal-type.png`。
  - 还是 egui 画、只做了滚动的：不按菜单表画的右键菜单（父级列表、关键帧、标记、栏标题、效果控件里效果名的菜单、图表编辑器等）和面板里的 `egui::ComboBox`（文字路径、灯光来源等）。Windows 分支照写，没有实机验证，默认仍关。
- 2026-12-19：浮动面板系统窗口的细节（只在系统窗口模式下）：
  - 工程文件拖到浮动窗口上、没有面板接收时，和拖到主窗口一样打开；macOS 上落点按它所在的窗口算。
  - 从一个窗口拖到另一个窗口的界面内容（效果和预设里的效果、项目里的素材）都能送到：鼠标下的窗口收到指针和松开，落在那里。实测：从浮动的“效果和预设”窗口把双边模糊拖到主窗口时间轴的图层上，效果加上、效果控件打开（截图 `native-drag-effect-over-layer.png`、`native-drag-effect-applied.png`）。
  - CEP 面板的右键菜单开在面板所在的窗口。
  - 每个浮动窗口有自己的无障碍（AccessKit）接口，读屏软件能读到里面的面板。
  - 查看器的“放大并调整窗口大小”直接改系统窗口的大小，之后仍能手动缩放。
  - HDR 预览时每个窗口留一份界面中间纹理，不再每帧为每个窗口重建。
  - AE 26.2.1（macOS）对照：主窗口最小化时，浮动面板窗口留在屏幕上，不跟着最小化；主窗口还原后一切照旧。AE 主窗口没有系统全屏按钮（绿色按钮是缩放），没有“全屏时浮动窗口去哪儿”这一项。BAE 在 macOS 上主窗口最小化时浮动窗口同样留在屏幕上（实测）。
  - 在真实应用里逐项试过（macOS，项目、合成、时间轴各在一个浮动窗口里）：
    - [x] 从别的程序拖文件到浮动的“项目”面板：悬停时面板描边，松手导入；拖到浮动的“时间轴”：导入并加成图层。
    - [x] CEP 扩展面板（Flow）在浮动窗口里右键：菜单开在这个窗口、鼠标处。
    - [x] 工具提示、下拉菜单画在浮动窗口里，位置对；下方放不下时往上翻。
    - [x] 浮动窗口里的查看器播放：30 fps，不掉帧。
    - [x] 别的浮动窗口有键盘时，在这个窗口里 Control 点按：打开右键菜单。
    - [x] 读屏接口（辅助功能）能读到每个浮动窗口和里面的控件。
    - [x] “窗口”菜单切换面板：关的是浮动窗口里的那个面板。以前再打开时它进了主窗口；AE 是在原来的位置、原来的大小再开一个浮动窗口，已改成一样（实测：在原处、原大小重新打开；窗口里还有别的面板时，回到那个窗口原来的标签位置）。
    - [x] Esc 关不掉菜单、下拉菜单和右键菜单：原因是系统菜单栏把单独的 Esc 当成“视图 › 切换到上一个 3D 视图”的快捷键先拿走了，两种方式、主窗口和浮动窗口都一样，不是浮动窗口带来的。已改成系统菜单栏不登记单独的 Esc，快捷键照样由 BAE 自己的按键表处理（菜单开着、在输入、在拖动时 Esc 先给它们）。这一项只有单元测试和验收测试，屏幕上没有复验：用程序合成的按键这时送不到 BAE 的窗口。
    - [ ] **已知问题**：右键菜单、长的下拉菜单比浮动窗口高时，会被窗口边缘截断（egui 的弹出层只能画在自己的系统窗口里；以前画在主窗口里的浮动面板没有这个问题）。要么浮动窗口里的菜单改用系统菜单，要么给弹出层单独开一个透明的系统窗口，待定。
- 2026-12-19：窗口之间的拖动停靠（`bae_ui::dock` 的 `native_drag`）：拖动时外壳每帧给出系统的鼠标位置和左键状态，鼠标下的窗口（按上一帧各窗口的位置和前后次序）在自己那一帧里画 AE 的停靠区域，松手就停在那里；拖出所有窗口就在那里开新的浮动窗口；拖浮动窗口里唯一的面板或抓手时，整个系统窗口跟着鼠标走，macOS 上半透明（Windows 上分层窗口和 GPU 交换链不兼容，先不透明）；按住 Command / Ctrl 拖动立刻拉成跟着鼠标的新窗口。macOS 上浮动面板默认就是系统窗口（`BAE_NATIVE_FLOATING=0` 回到画在主窗口里），Windows 上在 Windows 实机看过之前仍要 `BAE_NATIVE_FLOATING=1` 打开。截图见 `docs/workstreams/11-ui-shell/native-drag-*.png`。
  - 跨屏逻辑只有测试（两块缩放不同、带负坐标的屏幕：开窗位置、存取、屏幕拔掉后挪回、从一块屏幕拖到另一块），没有实机验证。
  - **Windows 上要验证的项**（验证完把 `apps/bae/src/shell/floating.rs` 的 `enabled()` 在 Windows 上也改成默认打开）：
    - [ ] 窗口归属和层级：浮动窗口总在主窗口之上，切到别的程序时不挡住别的程序
    - [ ] 浮动窗口不在任务栏单独出现
    - [ ] 主窗口最小化时浮动窗口跟着最小化，还原时一起回来
    - [ ] CEP 扩展面板的网页随面板挪进浮动窗口、挪回主窗口，网页不丢失、能输入
    - [ ] 窗口之间拖动停靠：五个区域画在鼠标下的窗口里，松手停靠；拖出所有窗口开新窗口；Ctrl 拖出（Windows 上被拖的窗口不半透明）
    - [ ] DPI 不同的两块屏幕：浮动窗口放在另一块屏幕上，重启后回到原处；拖动时提示和落点对得上鼠标

- 2026-12-19：浮动面板可以是真正的系统窗口（`BAE_NATIVE_FLOATING=1` 打开，默认先关，等窗口之间的拖动停靠合入后再开）。`apps/bae/src/shell/floating.rs` 按 egui 的即时视口接口补上多窗口：每个浮动面板组一个系统窗口，有自己的 surface 和输入，和主窗口共用 GPU 设备与界面渲染器（查看器的画面就注册在那里）；窗口按布局里的屏幕位置打开，屏幕不在了就挪到主窗口上，移动和缩放写回布局；关窗口就关掉里面的面板；macOS 上应用在前台时浮在主窗口之上（和 AE 一样），Windows 上由主窗口拥有；浮动窗口里的按键也交给应用的快捷键（文本框在输入时除外），菜单的编辑命令和 CEP 网页跟着有键盘的窗口走，CEP 面板的网页挪进它所在的窗口。截图见 `docs/workstreams/11-ui-shell/native-floating-windows.png`。
- [x] 原生多窗口（浮动面板成为系统窗口，开关后面；窗口之间的拖动停靠是下一步）

- 2026-12-19：拖动停靠按 AE 26.2.1 重做（`bae_ui::dock`，`dock/zones.rs`）。鼠标下的面板组盖一层半透明，内容区分成中间矩形和四个梯形（中间离四边 50pt，实测），高亮的区域就是松手的落点；标签栏整行高亮，插在鼠标下那个标签之前（空白处：别的组排第一，自己组排最后，实测）；应用窗口左、右、下边缘 20pt 的绿条沿整边停靠；按住 Command / Ctrl 拖动，面板立刻变成跟着鼠标的半透明浮动窗口，松开按键又出现停靠区域；拖标签栏空白处（面板组抓手）移动整组，双击它最大化。浮动窗口：仍画在主窗口里（原生多窗口还没做），自己画标题栏（拖动移动、关闭），按布局里的位置摆放；能像主窗口一样拆分和成组（`FloatingFrame` 改成一棵树，旧布局照常读入）；拖它唯一的面板或抓手时整个窗口半透明跟着鼠标，停在面板上就停靠，停在别处就留在新位置。Esc 取消拖动。没有实测到的细节集中在 `dock::zones::ae`。截图见 `docs/workstreams/11-ui-shell/dock-drag-*.png`。

- 2026-12-15：Windows 启用菜单、快捷键编辑器、时间轴、布局验收和 200 层交互基准。补测 125% 和 150% 横竖屏布局，修正属性面板首行越界，标明预览选项的实际滚动范围。字符预览测试按菜单行定位同名字体。

- 2026-12-03：Windows 顶部菜单的普通、禁用、悬停文字与背景共享工作区主题色和可访问性对比度设置。

- Windows 顶部原生菜单栏使用 BAE 的外观首选项。启动、切换语言以及在首选项中预览或取消配色时，菜单栏都跟随当前的深浅主题。

- [x] macOS 第二批（2026-11-26）：按 AE Mac 键位表核对菜单与快捷键，补上系统快捷键切换和 Control 点按。导入面板支持多选、图像序列、按字母排序和创建合成。关闭未保存工程支持 ⌘D 放弃修改。渲染队列向程序坞显示进度，可按首选项发送完成通知。Apple Silicon 上已验证原生面板及 Metal 窗口。PSD 和 PSB 可在原生面板选择素材、合成或保留图层大小的合成，接续 Photoshop 图层选项。
- [x] 外壳与停靠（bae-ui 已接进 `apps/bae`：自绘标题栏、工具栏、工作区栏、停靠树、状态栏；原生菜单项都是命令 id）
- [x] 主题与图标（颜色与尺寸取自本机 AE 2026；图标见 `assets/icons/README.md`）
- [x] 通用控件（第一批：热文本、秒表、关键帧导航、展开箭头、勾选框、下拉框、搜索框、开关格、时间码）
- [x] `Panel` trait 与面板 / 工作区 / 键位表注册（PR #23，`docs/spec/ui-shell.md`）
- [x] 快捷键系统（按工作区切换键位表；AE 全局键位；面板作用域；自定义与冲突检查；快捷键编辑器）
- [x] 工作区预设（动效、审阅、Agent）与保存、重置（AE 语义：当前布局自动记住，"保存"后"重置"回到保存的布局）
- [x] 历史面板（命令名 + 作者，含协作者和 Agent；数据来自 Stage 事件）
- [x] Agent 活动记录、提案面板（`bae_ui::agent::AgentFeed`；`apps/bae` 用 bae-agent 的 `AuditLog` 和 `proposal::proposals` 实现）
- [x] 首次启动选择岗位、编辑工作区对话框（排序、显示/隐藏、另存为新工作区、删除自定义工作区）
- [x] 界面亮度设置：AE 26 改成"外观 ▸ 颜色主题"（最暗 / 深色 / 灯光）。主题 token 仍是常量，每帧细分后的顶点颜色统一经过 `theme::adjust`（只改灰色；默认"最暗"时不处理），见 `docs/ui/settings.md`（D，#161 / #188）
- [x] 输入法验证报告（模拟测试通过，候选框改为跟随光标；真实拼音端到端待授权后确认，见下文）
- [x] 工程文件配套（01 的 `app/project-files` 分支代改，2026-11-21，11 当时没有 worker）：新增 `ids::CLOSE_PROJECT`（关闭项目）；`HistoryLog::clear`（打开另一个工程时清空，序号继续增加，按序号缓存的面板会刷新）；`i18n::has_translation`（测试中文覆盖时不必切换全局语言）；欢迎框改成 `egui::Modal`，加关闭按钮，Esc 和点框外都能关掉，关掉时保持当前工作区。
- [x] 首选项对话框（D，`ui/ae-settings` #161、`ui/ae-settings-align` #188，2026-11-22 合并）：新 crate `bae-prefs`（设置结构、默认值、宽松读写、`PrefsStore` 变更通知，存 `<配置目录>/preferences.json`）；`bae_ui::settings` 对话框按 R1 的 AE 26.0 逐页数据生成（16 页、214 个控件，`crates/bae-prefs/gen/pages.py`），动作 `app.settings {page}`，Cmd+Option+; 打开启动和修复页；已接撤消级别（不显示，默认 1000）、颜色主题、标签颜色和名称、查看器网格和安全边距、自动保存。其余设置能改能存、暂不生效，由 A / C / E 和 bae-motion 接，清单见 `docs/ui/settings.md`。待办：R2 的 Mac 差异、分组说明文字、从机器读的值（内存、采样率）。

### 进展记录

- 2026-11-25，#609 补齐 Mac 原生设置与全屏快捷键、Dock 最近工程、Finder 跨面板导入，以及合成、图层、时间轴和图表的触控板导航。

- 2026-11-19：建立 Cargo 工作区骨架（`crates/*`）与 `bae-ui` crate；主题 token 取自本机 After Effects 2026 默认亮度下的实测像素值（面板 #1d1d1d、文字 #b1b1b1、强调蓝 #5895ed、焦点框 1pt、面板间距 4pt、标题栏 19pt、工具栏 40pt、图层行 17pt）。界面字体使用系统字体（SF / 苹方），不打包字体。
- 停靠方案：egui_dock 的标签样式无法还原 AE 的标签（下划线激活态、☰ 面板菜单、× 关闭、焦点蓝框、堆叠面板），因此在 `bae-ui` 内实现与 AE 工作区文件同构的 Splitter/Frame 停靠树。如需回到 egui_dock，替换范围只在 `bae-ui::dock`。

- 2026-11-19：完成第一批外壳模块。
  - `bae-ui::dock`：与 AE 工作区同构的 Splitter/Frame 树。拆分条拖动（4pt 黑缝即拖动区）；标签（激活态 1pt 下划线、☰ 面板菜单、×、标签色块、锁）；焦点框 1pt #5794ec；堆叠面板组（折叠标题 24pt，可拖动展开面板的高度）；拖动标签到其他 frame 的中间或四边重新停靠，拖出窗口变成浮动窗口（egui 多视口）；`~` 键最大化面板组；布局可存成 JSON 再恢复（`Layout::to_json` / `from_json`）。
  - `bae-ui::titlebar`：保留系统窗口（圆角、阴影、边缘缩放），隐藏系统标题和红绿灯，自己画 19pt 标题栏和 9pt 红绿灯；关闭、最小化、全屏、拖动窗口、双击缩放都走 `ViewportCommand`。
  - `bae-ui::widgets`：上面列出的控件和工作区切换栏（默认 ☰ / 审阅 / …，☰ 菜单含重置、保存、编辑工作区）。
  - `bae-ui::icons`：109 个图标，全部来自 SVG（Spectrum 1 开源图标 + 自绘的 AE 专有图标），由 `tools/icons/build_icons.py` 转成压缩的填充路径数据（`assets/icons/icons.bin`），运行时按实际像素光栅化进图集、按主题色和外观着色（见 `assets/icons/README.md`）。
  - `bae-ui::i18n` 与 `docs/glossary.md`：中文术语都和本机 AE 2026 简体中文界面词典核对过。
  - 示例：`cargo run -p bae-ui --example shell`（`--zh` 中文，`--reset` 恢复默认布局）。
  - 与 AE 截图逐像素对比：五个 frame 的位置误差 ≤1pt（有单元测试）；标题、标签文字、×、色块、锁、☰、下划线的位置误差 ≤1.5pt。AE 用 Adobe Clean 字体，我们用系统 SF，11.5pt 时文字宽度与 AE 相差约 1%。
  - 测试：拆分条拖动、标签拖到 frame 边缘重新停靠都用真实的 egui 指针事件在无窗口环境下模拟。
- 待做（当时）：原生菜单栏（muda）、快捷键系统、`Panel` 注册与工作区预设、历史面板、Agent 面板、输入法验证、界面亮度设置。

- 2026-11-20（接手）：
  - PR #23 `[interface]`：`Panel` / `PanelKind` / `PanelContext`（只读 Stage + `invoke(命令 id)`）、`WorkspacePreset`、`Keymap` / `Binding` / `Chord` / `KeymapOverrides`、`ActionInfo`，都注册到 bae-app 的 `Registry`；`UiModule` 给布局里没人注册的面板补占位。说明见 `docs/spec/ui-shell.md`。
  - `bae_ui::Workbench`：标题栏 + 工具栏 + 工作区栏 + 停靠区 + 状态栏；面板实例按需创建，关闭或切走时保存视图状态；命令 id 解析顺序：焦点面板 → 外壳动作 → `bae-model` 命令。
  - `apps/bae` 改用 Workbench（去掉 egui_dock 占位）：`Document`（Project + CommandRegistry，撤销/重做走 `Stage::undo/redo`）；菜单项 id = 命令 id；根视口命令走 `egui_winit::process_viewport_commands`；窗口用 `titlebar::viewport_builder` 创建；工作区状态存 `<state>/workspaces.json`。`--smoke-test` 和 `--headless --smoke-test` 都通过，headless 冒烟测试会轮流切换三个工作区；`BAE_SMOKE_SCREENSHOT=<path>` 可以把最后一帧存成 BMP。
  - 快捷键：键位表随工作区切换；文本框有焦点时不触发打字键和文本编辑键；Cmd+C/X/V 在非文本状态下变成 `edit.copy/cut/paste`；快捷键编辑器（Cmd+Alt+'）可以录制、删除、全部重置，冲突时先确认再替换。
  - `KeymapBindings`：模块往已有键位表追加快捷键（12 的时间轴键位），不替换整个键位表；插件卸载时一并撤销。
  - 首次启动（没有 `workspaces.json`）弹出"欢迎使用 BAE"选岗位；编辑工作区对话框；窗口 > 工作区 菜单加"另存为新工作区…""编辑工作区…"。
  - 历史面板：`bae_ui::history::HistoryLog`（应用资源）订阅 Stage 事件，显示命令名、作者（你 / 协作者 / Agent xxx）、撤销/重做；向 02 提了 `StageEvent.label` 和列出撤销栈的请求。

### 只读的共享项目（2026-12-19，`collab/read-only-ui`）

- 一个开关：`bae_ui::ProjectReadOnly`（应用资源，外壳按 `Document::read_only()` 设置）。打开它以后：
  - 菜单：标了 `MenuItemSpec::edits_project` 的项变灰。AE 菜单目录用 `catalog::edits_project` 统一分类：编辑、合成、图层、效果、动画菜单默认算修改，复制、选择、预览、渲染、显示等除外；文件、视图菜单只有导入、素材、项目设置、参考线、摄像机这些算修改。效果、保存版本、分支菜单项也标了。
  - 面板：标了 `PanelKind::edits_project` 的面板（时间轴、效果控件、属性、基本图形、字符、段落）在锁定状态下绘制，共享控件（`HotNumber`、码表、关键帧菱形、复选框、下拉框、滑块、色块、链接）自动禁用；时间轴自己的开关格、角度盘和属性面板的“重置”看同一个锁。选择、展开、滚动、播放头都照常。
  - 查看器：会改图层的工具拖动时改成平移视图。
  - 工具栏的共享状态始终带“只读”，撤销、重做变灰。
- 截图（只读的共享文件夹，英文界面）：

  ![窗口](11-ui-shell/read-only-window.png)
  ![离线时的工具栏](11-ui-shell/read-only-toolbar-offline.png)
  ![查看器里拖动只平移](11-ui-shell/read-only-viewer-drag-pans.png)
  ![编辑菜单](11-ui-shell/read-only-menu-edit.png) ![合成菜单](11-ui-shell/read-only-menu-composition.png) ![图层菜单](11-ui-shell/read-only-menu-layer.png)

### 中文输入法验证报告（2026-11-20）

**结论：暂不提替换方案。** egui 0.36 / egui-winit 0.36 / winit 0.30.13 的输入法路径是完整的，组字、提交、退格、候选框定位在模拟测试里都对；BAE 修正了候选框锚点。**还缺真实拼音输入法上的端到端确认**：本机运行 Agent 的终端没有"辅助功能 / 发送事件"权限（`CGPreflightPostEventAccess()` 为 false），合成按键进不了应用，所以没能自动打出拼音。授权后用 `crates/bae-ui/tools/ime_driver.swift` 可以直接跑（用法见文件头）。

**核对过的代码路径**

- 文本框获得焦点时 egui 输出 `PlatformOutput::ime`，egui-winit 据此调用 `Window::set_ime_allowed(true)` 和 `set_ime_cursor_area`；失焦时关闭。winit 的 `Ime::Preedit/Commit` 转成 egui 的 `ImeEvent::Preedit/Commit`，`TextEdit` 显示带下划线的预编辑文字，提交后替换。
- macOS：winit 的 `firstRectForCharacterRange` 返回 `set_ime_cursor_area` 给的矩形（视图坐标 → 屏幕坐标）。BAE 用 `fullsize_content_view` 隐藏系统标题栏，内容视图覆盖整个窗口，坐标系一致，候选框不会因为自绘标题栏偏移 19pt。
- Windows：winit 在 IME 处理过的按键上仍会发 `KeyboardInput`（winit #4508），egui-winit 0.36 按 `VK_PROCESSKEY` 过滤掉了。
- egui-winit 源码里记录了上游在 macOS 15 简体双拼、Windows 11 微软拼音、fcitx5 上实测的事件序列；模拟测试按 macOS 的序列（空格选词：`Preedit("")` → `Commit("你好")`；退格删光：`Preedit("")`）编写。

**BAE 做的处理**

1. **候选框跟随光标。** egui-winit 把整个文本框的矩形（`IMEOutput::rect`）交给系统，候选框会出现在文本框左下角，不跟光标走；AE 和系统原生文本框都在光标下方。`Workbench` 每帧把它换成光标矩形（`workbench::ime_follows_caret`）。12 号以后在合成查看器里直接编辑文字时，只要用 egui 的 `TextEdit` 或者自己设置 `PlatformOutput::ime`，都会经过这一步。
2. **组字时不触发快捷键。** 文本框有焦点时，`U`、`J`、`K` 这类不带修饰键的快捷键、方向键/退格/回车，以及 Cmd+Z/A/C/V/X 都留给文本框（macOS 上组字时 winit 本来就不发按键事件；这里再保险一次）。
3. 测试：`workbench::tests::ime_composition_in_text_fields`（打开快捷键编辑器 → 搜索框自动聚焦 → 组字 "ni'hao" 期间按 U 不触发快捷键 → 候选框矩形等于光标矩形且在文本框内 → 提交 "你好" → 退格删光预编辑不留字 → 光标后移）。

**需要人工确认的清单**（授权后脚本覆盖前 3 条）

1. 简体拼音：候选框出现在光标正下方（搜索框、以后的图层重命名和文字工具）。
2. 空格 / 数字选词、回车上屏英文、Esc 取消、退格删到空。
3. 组字时按 AE 快捷键字母不触发命令。
4. Shift 切换中英文、全角标点。
5. Retina 与外接 1x 屏、全屏、窗口在副屏时的候选框位置。
6. Windows 11 微软拼音（`VK_PROCESSKEY` 过滤、候选框位置）。
7. 多行文本（文字图层的源文本）：换行后候选框跟到新行。

**如果真实测试不达标**：先在外壳层面修（egui-winit 是小 crate，必要时 fork 或给上游提 PR），其次对文字工具这类重度输入场景用原生文本控件（NSTextView / Win32 EDIT）叠在 egui 上只负责输入；目前没有证据需要替换整个界面框架。

## 请求（其他工作流在这里留言）

- 致 01 core/foundation：本分支临时加入了根 `Cargo.toml`（成员 `crates/*`，因为空通配会报错）和 `rust-toolchain.toml`，以便 UI crate 能单独构建；foundation 合并后以 foundation 的版本为准。

### 09 collab/sync → 11（2026-11-27，自动快照，#737 子任务 6）

引擎已在 `bae-sync`（`docs/spec/sync.md` 5.5），应用还没有任何地方调用。请：

1. **谁持有**：应用现在还没有用 `bae-sync`。每个打开的工程（`Document`）先持有一个 `bae_sync::History`（打开时 `History::load(工程目录)`，`Project::save` 时 `history.save(工程目录)`，见 spec 5.1），再加一个 `bae_sync::AutoSnapshots`；关闭工程时一起丢掉。
2. **多久调一次**：每几秒调一次 `tick(&mut history, &stage, &author, SystemTime::now(), Instant::now())`（例如 5 秒的定时器或帧循环里节流）。空闲时很便宜，不要在事务进行中调用（它只拿 `&Stage`）。返回 `Some(id)` 时历史文档变了：工程是已保存的 `.bae` 目录就 `History::save(目录)`（或者标记历史需要保存，跟 `Project::save` 一起写）。
3. **时区**：`utc_offset_minutes` 设成本机当前的 UTC 偏移（只影响旧客户端看到的兼容名字）。
4. **首选项**（`bae-prefs`，建议放在"自动保存"页，和文件自动保存 `project.auto_save_*` 分开）：启用 → `enabled`；间隔（分钟，默认 10）→ `interval`；保留 → `retention`（默认 `Retention::default()`：1 小时全留、1 天内每小时、30 天内每天；"全部保留"是 `Retention::keep_all()`）。改了首选项直接改字段，不用重建。
5. **版本历史面板**：列表用 `history.checkpoints()`（或 `named_checkpoints()` / `auto_snapshots()` 过滤），自动快照按 `kind` 显示界面语言的标签加 `created_ms` 换算的本地时间，不要显示 `name`（那是给旧客户端的中文兼容名）。查看用 `History::view`，差异用 `History::diff`，恢复用 `History::revert_to`（或命令 `version.revert`）。
6. **"保留这个快照"就是改名**：`rename_checkpoint(id, author, 名字, 说明)`，它**返回新的 ID**（自动快照会另存为一个新 ID 的命名版本），面板的选中项要换成新 ID。删除用 `delete_checkpoint`，删掉的不会被马上重做。

### 14 ui/edit → 11（2026-11-20，Pr 剪辑规划）

依据：`docs/spec/pr/`（Premiere Pro 基础功能清单）和 `docs/spec/pr/edit-model.md`（剪辑数据模型），PR #73。

1. **键位按平台覆盖**：Pr 的一些默认键在 macOS 和 Windows 上修饰键不对应（微移剪辑：macOS `Cmd+←/→`、Windows `Alt+←/→`；外滑：macOS `Opt+Cmd+←/→`、Windows `Ctrl+Alt+←/→`），`Binding` 需要能写"只在某个平台生效"或按平台给不同 `Chord`（`docs/spec/pr/shortcuts.md` 开头）。
2. **共用面板的作用域跟随工作区键位表**：项目面板、效果控件这类两个工作区都用的面板，面板作用域的绑定应该随当前工作区的键位表变化（同一个键在剪辑和动效里含义不同，PR-KEY-014）。
3. **时间码控件**：支持相对输入（`+10`、`-1.00`）、时间轴获得焦点时直接敲数字进入跳转、显示格式（丢帧 / 非丢帧时间码、帧、英尺+帧）和起始时间码偏移（PR-MON-003）。
4. **术语表**：请把 `docs/spec/pr/README.md` 第 8 节的剪辑术语（素材箱、序列、源监视器、节目监视器、外滑、内滑、提升、提取……）合并进 `docs/glossary.md`；中文已按 Pr 2026 自带的简体中文词典核对。
5. （以后）工具键的"按住临时切换、松开恢复"（弹簧键）。

### 12 ui/motion → 11（2026-11-20）

1. **模块级全局动作处理。** 动效工作区的快捷键（空格播放、J/K、F9、U/P/S/R/T/A 等，`motion.*`）现在只能经过获得焦点的面板的 `on_action` 处理；焦点在历史记录、Agent 面板时这些键不生效，而 AE 里它们在任何面板都有效。希望 `bae-ui` 提供一个注册表（例如 `Registry<dyn ActionHandler>`，`fn handle(&self, inv, cx: &mut PanelContext) -> bool`），在"焦点面板"之后、"外壳动作"之前调用。
2. **工具栏工具。** `Workbench` 的工具选择现在是内部状态；动效工作区需要读取当前工具（选取、手形、缩放、旋转、锚点、形状、钢笔、文字），并在选中工具时接收 `V`、`H`、`Z`、`W`、`Y`、`Q`、`G`、`Cmd+T` 等快捷键。希望把当前工具放进应用资源（或提供注册 / 查询接口）。
3. 术语：12 新增的界面文字（`crates/bae-ui-motion/src/i18n.rs`）可以并入 `docs/glossary.md`，12 不直接改术语表。

### 来自 09 collab/sync（2026-11-27，接入协同连接的注意事项）

接入 `bae_sync::Connection`（分享、加入工程，`docs/spec/sync.md` 第 7 节，细节见 7.9）时请注意，都不急，接界面时再做：

1. **`wake` 不能只接 egui 的 `request_repaint`。** `Hello` 和在线状态心跳只在 `Connection::pump` 里发，Hub 60 秒收不到客户端的任何字节就断开它。窗口最小化或被遮住时 egui 可能不出帧，只接 `request_repaint` 的话不会 `pump`，链路会断。希望外壳提供一个"尽快在主线程上调用一次"的唤醒（例如经 `EventLoopProxy` 发用户事件，在 `Shell::about_to_wait` 里处理，不依赖重绘），再加一个定时兜底（例如每秒一次 `ControlFlow::WaitUntil`），`wake` 接到前者上。`wake` 在后台线程上调用，不能阻塞。
2. **状态和错误的文字按 `Failure` 本地化。** `ConnectionState::Offline { error }`、`Failed { reason }`、`ConnectionOutcome::errors`、关闭结果、`Connection::link_notes().last_error` 都是英文的内部错误文字。状态栏和对话框请按 `Failure`（令牌不对、没有权限、工程不存在、这个 ID 已在别处打开、地址不能用……）和状态（离线、N 秒后重试、"NAS 无响应"）显示中英文文案（i18n），原文放在可展开的详细信息里。`link_notes().not_written` 不为空时提示"这些工程层的修改没有写进共享目录，请用新版本打开"。
3. **离线合并汇总放到后台线程。** 重连后的 `ConflictTracker::caught_up` 要导出、导入旧版本快照，大工程会卡住界面：用 `caught_up_detached`，把返回的 `DetachedMerge` 交给后台线程 `summarize()`，结果再送回界面。
