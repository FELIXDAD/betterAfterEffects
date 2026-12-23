# 界面外壳接口（bae-ui）

负责工作流：11 `ui/shell`。本文说明其他工作流怎样把面板、工作区、快捷键接进界面。代码在 `crates/bae-ui`，模块文档里有可运行的示例。

## 1. 注册方式

所有条目都在各自 crate 的 `AppModule::build` 里注册到 `bae-app` 的注册表（见 `app-shell.md` 第 2 节），插件以后也走同一条路。

| 注册表 | id | 内容 |
|---|---|---|
| `Registry<PanelKind>` | 面板类型，如 `"timeline"` | 标题（英文，界面经 `tr()` 翻译）、是否可以开多个、工厂函数 |
| `Registry<WorkspacePreset>` | 工作区，如 `"motion"` | 标题、默认布局（`dock::Layout`）、使用的键位表 id、在工作区栏里的顺序 |
| `Registry<Keymap>` | 键位表，如 `"ae"`、`"ai"` | 快捷键列表（`Binding`） |
| `Registry<KeymapBindings>` | 任意唯一 id，如 `"motion.timeline"` | 模块往某个键位表追加的快捷键（12 的时间轴 `U`、`J`/`K` 等），不必替换整个键位表 |
| `Registry<ActionInfo>` | 命令 id，如 `"edit.undo"` | 界面层动作的标题；`bae-model` 的命令不用在这里注册 |
| `Registry<dyn Toolbar>` | 键位表 id，如 `"ae"` | 工具栏左侧的工具区（工具按钮和工具选项），见第 5b 节 |

`bae_ui::UiModule` 由外壳加载：注册外壳自己的动作；所有模块 build 完之后，给工作区布局里用到、但没有模块注册的面板补一个占位面板（显示"尚未实现"）。所以 12 号先注册 `"timeline"` 也好、晚一点注册也好，布局都不会出错；注册了同名 id 就替换掉占位。

## 2. 面板

```rust
app.register("timeline", PanelKind::new("Timeline", |spawn| Box::new(Timeline::new(spawn))).multi_instance())?;
```

- **面板 id**（`PanelId`）是布局里保存的字符串：单实例面板就是类型名（`"project"`），可以开多个的面板写成 `类型:实例`（`"timeline:comp-1"`）。`PanelId::kind()` 取类型。
- **`Panel` trait**（在界面线程上，不要求 `Send`）：
  - `ui(ui, cx)`：画面板内容。
  - `tab(cx)`：标签上的标题、标签色块、锁（默认用类型标题）。
  - 同一面板中的多个文档可通过 `document_tabs(cx)` 返回有序的 `dock::DocumentTab`（稳定的文档键、标签信息、选中状态）。停靠栏在面板的位置排出这些标签，宽度不足时放入 » 菜单。`document_tab_action` 接收文档键和选择、关闭操作。面板的停靠、拖动和工作区持久化继续使用原有的 `PanelId`。
  - `menu(ui, cx)`：追加到面板 ☰ 菜单里的项。
  - `on_action(invocation, cx) -> bool`：面板获得焦点时，快捷键和菜单命令先交给它（缩放、视图切换这类只影响视图的动作）。
  - `save_state()`：视图状态随工作区布局保存，重新打开时通过 `PanelSpawn::state` 交回工厂。
- **`PanelContext`**：
  - `stage: &Stage`：当前工程合成后的 Stage，只读。
  - `author: &AuthorId`：本机用户。
  - `resources: &Resources`：应用资源（`Arc<GpuContext>`、`Arc<ViewportTextureRegistry>`，以及别的模块插入的服务，例如 17 的 Agent 会话）。
  - `invoke(id)` / `invoke_with(id, params)`：请求执行一个命令 id，本帧结束后由外壳执行。**面板不直接改数据**，改动都经过 `bae-model` 的 `CommandRegistry`，成为带作者的一步撤销。
  - `open_panel(id)`、`close()`：打开 / 关闭面板。
  - `focused`：是否是获得焦点的面板（AE 的蓝框）。

## 3. 命令 id 的解析顺序

菜单项、快捷键、工具栏按钮、面板请求都只给出命令 id 和 JSON 参数（`Invocation`）。外壳依次尝试：

1. 获得焦点的面板的 `on_action`；
2. 外壳自己的动作（`bae_ui::action::ids`）：`edit.undo` / `edit.redo`（`Stage::undo/redo`，按本机作者）、`workspace.switch`（参数 `{"id": "motion"}`）、`workspace.reset`、`workspace.save`、`window.panel`（参数 `{"id": "<面板 id>"}`）、`window.close_panel`、`window.maximize_frame`、`app.quit`、`app.about`、`app.keyboard_shortcuts`、`app.language`、`file.*`；
3. `bae-model` 的命令：`CommandRegistry::execute(stage, author, id, params)`，没有参数时传 `{}`。

只有第 3 步会改工程数据。

## 4. 快捷键

- `Chord` 写法和 AE 文档一致：`"Cmd+Shift+Z"`、`"Alt+["`、`"U"`。`Cmd` 是平台命令键（macOS 的 ⌘、Windows 的 Ctrl），`Ctrl` 是 macOS 的 Control 键。匹配时同时看逻辑键和物理键，所以 `Shift+[` 能匹配，非拉丁键盘布局下快捷键也有效。
- `Binding { chord, action, params, when }`：`when` 是面板类型，表示只在这类面板获得焦点时生效；同一个键，面板内的绑定优先于全局绑定。
- 每个工作区指定一个键位表，切换工作区就切换快捷键。
- 最终键位表 = 键位表本身 + 所有指向它的 `KeymapBindings` + 用户自定义。模块卸载（插件）时它的 `KeymapBindings` 随之撤销。
- 自定义：`KeymapOverrides { add, remove }` 保存在用户设置里，`Keymap::with_overrides` 合成最终键位表。`Keymap::conflicts()` 列出同一作用域里重复的键，`Keymap::conflict_for(chord, when)` 在用户确认前检查冲突。
- 不带修饰键的快捷键（`U`、`P`、`J`、`K` …）在文本框获得键盘焦点时不触发（`Chord::is_typing_key`）。

## 5. 工作区

`WorkspacePreset::new(title, keymap, root)` 给出默认布局。用户的修改由外壳保存：切换工作区时保留各自当前的布局；"重置为已保存的布局"回到用户上次"保存对此工作区所做的更改"时的布局，没保存过就回到预设。

## 5b. 工具栏的工具区

窗口顶部工具栏左边（工作区栏左侧）的工具按钮和工具选项由工作区模块提供：实现 `bae_ui::Toolbar`，以键位表 id 注册到 `Registry<dyn Toolbar>`（动效工作区的 `ae` 由 12 的 `bae-ui-motion` 注册）。外壳每帧对当前工作区键位表的工具栏调用：

- `ui(ui, cx, keymap)`：`ui` 是裁剪到工作区栏左侧的一行（从左往右排）；`cx` 和面板的一样（`cx.panel` 是 `"toolbar"`），命令通过 `cx.invoke_with` 发出；`keymap` 是当前生效的键位表（提示里显示快捷键；按住工具键临时切换时用它判断键是否还按着）。
- `save_state()` / `load_state(state)`：工具状态（当前工具、新形状的填充描边等工具选项）是应用状态，不进工程。外壳把它和面板视图状态一起存在 `WorkbenchState::panels["toolbar:<键位表 id>"]`，第一次画之前交回 `load_state`。

当前工具本身放在提供工具栏的模块的应用资源里，供它的面板读取（动效工作区是 `bae_ui_motion::SharedTools`，查看器、时间轴按它决定指针行为）。工具快捷键照常注册成 `KeymapBindings`（动作 id `motion.tool.*`），由模块的 `ActionHandler` 处理，在快捷键编辑器里可以改。没有注册工具栏的键位表不画工具区（`ae` 键位表在动效模块没加载时退回静态图标）。

## 6. 外壳提供的应用资源

| 资源 | 谁插入 | 用途 |
|---|---|---|
| `Arc<bae_ui::history::HistoryLog>` | `UiModule` | 历史面板的数据。持有 Stage 的一方用 `stage.subscribe(move \|e\| log.record(e))` 喂事件，执行命令前调用 `log.label_next(标题)` 记下命令名（等 02 给 `StageEvent` 加上 `label` 后就不需要了）。 |
| `Arc<dyn bae_ui::agent::AgentFeed>` | 外壳（`apps/bae`，基于 bae-agent） | Agent 活动记录（工具调用）和提案列表。提案的接受 / 拒绝走 `proposal.accept` / `proposal.reject` 命令。 |
| `Arc<bae_agent::AuditLog>` | 外壳 | 应用内的 MCP 服务（17，HTTP 传输）应该写进同一个日志，活动面板才能看到。 |

## 7. 输入法

`Workbench` 每帧把 `PlatformOutput::ime` 的锚点换成光标矩形（`workbench::ime_follows_caret`），拼音候选框出现在光标下方。自己画文字编辑的面板（例如合成查看器里的文字工具）设置 `PlatformOutput::ime` 时同样会被处理。文本框有焦点时，不带修饰键的快捷键和文本编辑键不会触发命令。验证报告见 `docs/workstreams/11-ui-shell.md`。

## 8. 模块对话框与拾色器

AE 的模态对话框（合成设置、纯色设置、预合成、首选项……）由各模块自己画，外壳负责挂点和模态规则。代码在 `bae_ui::dialog` 和 `bae_ui::color_picker`，模块文档里有可运行的示例。

- **注册**：`Registry<dyn DialogHost>`（id 用模块名）。`DialogHost::is_open(resources)` 说明本模块有没有打开的对话框；`DialogHost::ui(ctx, cx)` 每帧在停靠区之后调用，`cx` 和面板的 `PanelContext` 一样，`invoke_with` 的命令在本帧结束后执行。对话框只收集数值，确定时执行一条命令（一步撤销），取消不执行命令。
- **模态**：任何一个 `is_open` 为真（或欢迎窗口、拾色器打开）时，工作台不分派快捷键和面板按键；`Workbench::modal_open(resources)` / `Workspace::modal_open(resources)` 给外壳用来让原生菜单命令等待（退出除外）。
- **外观**：`dialog::window(ctx, id, 标题, |ui| …)` 画 AE 式对话框：自己的标题栏（标题写在标题栏里）、可拖动、每次打开时居中在主窗口上、不能改大小；主窗口不压暗，但点击被挡住。窗口标题栏的关闭按钮等于取消（`dialog::closed_by_title_bar`）。外壳以后支持系统子窗口时只改这个函数。
- **按钮**：`dialog::buttons(ui, ok_enabled)` 按平台顺序画确定 / 取消（Windows：确定、取消；macOS：取消、确定在最右），Enter 是确定（多行文本框里的 Enter 除外）、Esc 是取消。按键被消耗，叠在下面的对话框（例如拾色器下面的纯色设置）不会再收到。`dialog::row`（标签列 + 控件）和 `dialog::group`（带标题的分组框）是 AE 设置对话框的排版。
- **拾色器**：`color_picker::color_button(ui, id, &mut rgba, 大小, 标题, 读屏名称)` 是色块按钮，点击打开 AE 拾色器（颜色场 + 滑块，H/S/B/R/G/B 单选决定滑块编辑哪个通道，默认色相；H、S、B、R、G、B 数值，十六进制，新 / 原始颜色，仅限 Web 颜色，吸管），确定返回 `ColorEdit::Commit`，编辑中返回 `ColorEdit::Live`（面板可以实时预览），取消返回 `ColorEdit::Cancel`。`color_picker::eyedropper_button` 是色块旁边单独的吸管。颜色是工程里的直通 RGBA（0–1），数值显示 8 位（0–255）。
- **吸管**：点吸管后在窗口任意位置点击取色。实现方式是 egui 的 `ViewportCommand::Screenshot`：外壳把这一帧再离屏画一遍、回读，在下一帧以 `Event::Screenshot` 交回；不支持截图的宿主不改颜色。
- **测试**：`BAE_SMOKE_INVOKE=<动作 id>[,…]` 让无窗口冒烟测试在第一帧后执行这些动作（例如 `motion.comp.composition_settings`），配合 `BAE_SMOKE_SCREENSHOT` 截对话框。`BAE_SMOKE_SIZE=1920x1080` 指定窗口大小（点；默认 1280×720），配 `BAE_SMOKE_SCALE=2` 出 3840×2160 的截图；动作 `smoke.time{"frame":n}` 把当前合成的时间指针放到第 n 帧，截某一时刻的画面（README 的主图就是这样截的）。
- **面板截图**：`BAE_SMOKE_PANELS=<面板 id>@<宽>x<高>[,…]` 把指定的面板按给定大小并排画出来，不画整个窗口，用来对照排版（窄、宽各画一个）。`BAE_SMOKE_SCALE` 可以是小数（1.5），`BAE_LANG=zh-CN` 换语言。
- **表单式面板**（跟踪器、平滑器等）用 `bae_ui::form`：标签右对齐成一列，控件从同一条线开始，并排的按钮等宽，灰掉的颜色和 AE 一致。各面板不要自己写一套列宽和间距。

## 无障碍（accesskit）

自绘控件（`ui.interact` / `allocate_exact_size` 做的按钮、开关、标签页、拆分条、热文本）都要用 `bae_ui::Accessible`（`labeled` / `labeled_toggle` / `labeled_value`）给出标签，固定文字走 `tr`、中英文都要有；egui 自带控件自己带标签。读屏（VoiceOver、讲述人）和 Windows 上的 UI 自动化都靠这些标签找控件，验收测试 `startup::controls_have_accessibility_labels` 要求没有标签的控件不超过 10%。工具栏工具和工作区栏条目用单选按钮角色（同时只有一个处于选中状态）。

- 同一面板内同角色的可交互控件名字不能重复（#128）。重复出现的控件在标签里带上下文，用 `bae_ui::a11y::context` 以「 · 」连接，从大到小：图层（`a11y::layer`：图层 2“Solid 1”，带 AE 时间轴的图层编号，两个图层可以同名）、形状组、属性、控件，例如「图层“Solid 1” · 位置 · 时间变化秒表」「图层“Solid 1” · 位置 · X」「图层“Solid 1” · 锁定」；面板标签页上的按钮带面板名（「项目 · 关闭面板」），拆分条带两侧的面板名。`widgets::stopwatch_for` / `keyframe_nav_for` 和 `HotNumber::label` 接收这个名字。
- 每个面板的内容区是一个以面板标题命名的 accesskit 区域（Pane），读屏会报面板名；测试按它分组检查重名（`startup::interactive_widgets_have_unique_names_per_panel`，中文界面另跑一遍）。
- 输入控件（下拉框、文本框、数值框）的名字和值分开：名字来自前面的文字标签（`Response::labelled_by`，如渲染队列的「格式」「输出到」），或用 `labeled_value` 直接给出（「帧 · 开始」「源文本」）；屏幕阅读器读成「输出到：…」。
