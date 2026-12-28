# 工具名与参数约定

本页列出指南用到的全部 MCP 工具，以及它们现在的状态。来源：

- 17 `agent/api`（#20、#29、#55 已合并）：`crates/bae-agent`，服务器 `bae mcp`；
- 02 `core/doc-model`：内置命令（`docs/spec/data-model.md` 第 6 节）；
- 12 `ui/motion`（#41 已合并）：`crates/bae-motion` 的动效领域命令；21 `io/packaging`：`bae-package` 的打包命令。#55 起它们都在 `bae mcp` 里。

## 0. 命名规则

- **MCP 工具名 = 命令 ID 把 `.` 换成 `_`**：命令 `attr.set` 的工具名是 `attr_set`，`stage.describe` 是 `stage_describe`。原因：Claude 和 OpenAI 的工具名只允许 `[a-zA-Z0-9_-]`。
- 指南正文、配方、Skill 一律写 **MCP 工具名**（下划线），这是 Agent 实际看到、实际调用的名字。
- `command_batch` 的 `command` 字段既可以写命令 ID（`attr.set`），也可以写工具名（`attr_set`）。
- **参数名写错会报错**，并告诉你最像的那个名字（0.2.7 起；以前当你没写）。
- **路径以返回的为准。**工程是重新打开的，或者还有别人开着时，新建的东西路径后面会多几个字母（`/comps/title_k3x9`），免得和别人的撞上；显示名不变。
- MCP instructions（`mcp-instructions/en.md`、`zh.md`）按命令 ID 写（点号），服务器在后面附一段说明换算规则；17 的测试按点号名字检查。

状态列的含义：**可用** = `bae mcp` 里已经能调用；**未提供** = 还没有，用"替代做法"。以 `bae mcp` 实际返回的工具列表为准。

## 1. 查询类（只读）

| 工具 | 用途 | 参数 | 状态 |
|---|---|---|---|
| `stage_describe` | 工程摘要：你的身份、权限、编辑目标，工程层层叠，节点树（合成的尺寸 / 帧速率 / 时长，图层种类，有意见的属性和关键帧数量、帧范围，`LOCKED` 锁标记） | `root`（默认 `/`）、`detail`（`brief` / `normal` / `full`）、`max_chars`（默认 8000） | 可用 |
| `prim_get` | 读一个节点（JSON）：类型、哪些工程层对它有意见、每个属性的值 / 关键帧（含 `key_frames` 帧号）/ 表达式、值来自哪一层以及它覆盖了哪些层、引用、子节点、所在合成的尺寸和帧速率。效果里选了图层的参数另有 `layer_source`：读那个图层的源（1）、带蒙版（2）还是带效果和蒙版（3），写在哪个属性里，用 `attr_set` 改 | `path`、`include_defaults` | 可用 |
| `prim_find` | 按类型、图层种类、名字通配查找 | `prim_type`、`kind`、`name`（`*` `?`，匹配节点名或显示名）、`under`、`limit` | 可用 |
| `schema_get` | 内置节点类型的属性名、值类型、默认值、能否做动画、枚举选项。`attr_set` / `key_set` 之前先查 | `prim_type`（省略则列出全部） | 可用 |
| `sublayer_list` | 工程层层叠（强 → 弱）、哪些是你的 / 可写 / 提案层、你的编辑目标和权限 | — | 可用 |
| `sublayer_diff` | 一个工程层自己的全部意见（不是合成结果）。默认是你的提案层：这就是用户要审核的内容 | `sublayer` | 可用 |
| `attribute_evaluate` | 某几帧属性的最终值，和渲染时一样：关键帧插值、表达式、图层时间（入点、伸缩、时间重映射）。用数字检查动画；`prim_get` 看写入的内容 | `prim`、`attr`、`frame`（**合成帧号**，默认 0）或 `frames`（最多 600 个） | 可用。值是属性自己的值（例如父级下的位置仍是相对父级的） |
| `selection_get` | 用户在 BAE 里选中了什么：合成面板里的合成和当前帧、选中的图层、时间轴里的属性和关键帧（图层时间的帧号）、效果控件里的效果、项目面板条目 | — | 只在连接正在运行的 BAE 时有（`bae mcp --attach`）；`bae mcp` 没有用户，不提供。用户说"这个图层""这里"时先调用 |

## 2. 视觉类（消耗渲染预算）

| 工具 | 用途 | 参数 | 状态 |
|---|---|---|---|
| `render_frame` | 渲染一帧，返回 PNG | `comp`、`frame`（**帧号**，从 0 开始）、`scale`（`1` / `0.5` 默认 / `0.25`，长边最多 2048 px） | 可用 |
| `render_contact_sheet` | 多帧缩略图拼成一张图，每格左上角标帧号 | `comp`、`frames`（帧号列表）或 `start` / `end` / `step`、`columns`（默认 4）、`thumb_width`（默认 320） | 可用 |

**注意：** 04 的渲染器接入之前，渲染结果是占位图，返回结果里标 `placeholder: true`。看到占位图时，不能用它判断画面，要在汇报里说明"画面没有经过渲染检查"，并用 `prim_get` 核对数值。

## 3. 修改类：内置命令（02）

| 意图 | 工具名与主要参数 | Agent 能不能用 | 状态 |
|---|---|---|---|
| 创建节点 | `prim_create`：`path`、`prim_type`、`index` | 能 | 可用 |
| 删除节点及子树 | `prim_delete` | 只用于自己创建的节点（见下） | 可用 |
| 移动 / 重排 / 改名 | `prim_move` | 只用于自己创建的节点 | 可用 |
| 改名 | `prim_rename` | 只用于自己创建的节点 | 可用 |
| 设置静态值 | `attr_set`：`path`、`attr`、`value` | 能 | 可用 |
| 清除编辑目标层对某个属性的意见，露出弱层的值 | `attr_clear`：`path`、`attr` | 能。撤回自己的覆盖就用它 | 可用 |
| 增改关键帧 | `key_set`：`path`、`attr`、`time`、`keyframe` | 能 | 可用 |
| 删除关键帧 | `key_remove` | 能 | 可用 |
| 设置、停用或删除表达式 | `attr_set_expression` | 能 | 可用 |
| 设置引用（预合成、引用设计资产） | `prim_set_references` | 能 | 可用 |
| 新建工程层 | `sublayer_create` | 不用 | 可用 |
| 切换编辑目标 | `sublayer_set_edit_target` | **不用**（会话开始时就是自己的提案层） | 可用 |
| 下推覆盖 / 合并工程层 | `opinion_move` / `sublayer_merge` | 不用，这是人审核时的操作 | 可用 |
| 把被更强的层盖住的修改移进那一层（界面上的“改在那一层”） | `opinion_move_up` | 不用，这是用户的操作 | 可用 |
| 接受 / 拒绝提案、对提议后被改过的属性改用提议的值 | `proposal_accept` / `proposal_reject` / `proposal_use_proposed`（17） | **不用**，这是用户的决定 | 可用 |

**删除、移动、改名是命名空间操作。** `prim_delete`、`prim_move`、`prim_rename` 作用于层叠里**所有**在该路径上有意见的工程层——对别人定义的节点做这三个操作，就是在改别人的层。Agent 只对自己在提案层里新建（`def`）的节点使用它们；需要从画面里去掉别人的节点、或改别人节点的名字时，先问用户。（权限是"只写自己的层"时，服务器会在写入前拒绝这类调用。）

**在强层里改弱层定义的节点**时，命令会自动在编辑目标层补一个 `over`（只覆盖、不定义），再写属性。这就是 Agent 在提案层里"覆盖"别人的值的机制。

**节点名和显示名不同。** 节点名是路径的一段（字母含中文、数字、`_`、`-`）；界面上的图层名是属性 `name`，可以重复、带空格。`comp_create`、`layer_create` 的 `name` 参数同时决定两者。

## 4. 修改类：动效领域命令（12，bae-motion）

`bae mcp` 从应用的模块注册表收集这些命令（#55），12 以后新增的命令也会自动出现。时间参数的写法见第 7 节。

| 意图 | 工具名 | 主要参数 | 状态 |
|---|---|---|---|
| 新建合成（同时建 `layers` 文件夹，默认放在 `/comps`） | `comp_create` | `name`、`width`、`height`、`fps`、`duration`（默认 10 秒）、`bg_color`（RGBA 0–1） | 可用 |
| 设置工作区域 / 修剪合成到工作区域 | `comp_set_work_area` / `comp_trim_to_work_area` | `comp`、`start`、`end` | 可用 |
| 导入素材 | `item_import` | `files`（`[{"path": "完整路径"}]`；图片序列写其中一帧，加 `"attrs": {"kind": {"type": "enum", "value": "sequence"}}`）、`comp`（同时放进这个合成）、`create_comp`（按素材建合成）。大小、时长、帧率、声音、透明由 BAE 读文件得到，读不了就报错 | 可用（0.2.6 和更早的版本只写路径会得到 1×1 的空壳，用 `script_run` 里的 `importFile`） |
| 新建文件夹 | `folder_create` | `name`、`parent` | 可用 |
| 新建图层 | `layer_create` | `comp`、`kind`（`shape` / `text` / `solid` / `null` / `camera` / `light` / `adjustment` / `pre_comp` / `footage` / `audio`）、`name`、`source`、`index`（0 = 最上）、`color`、`size`、`text`、`font_size`、`shape`（`rect` / `ellipse` / `star`）、`position`、`start`（合成时间） | 可用 |
| 调整图层顺序 / 复制 / 拆分 | `layer_reorder` / `layer_duplicate` / `layer_split` | `layers`、`index` / `time` | 可用 |
| 设置入点、出点 | `layer_trim` | `layers`、`in_point`、`out_point`（合成时间） | 可用 |
| 设置父级（默认保持屏幕位置不变） | `layer_set_parent` | `layers`、`parent`、`keep_transform`、`time` | 可用 |
| 秒表开 / 关 | `attr_set_animated` | `path`、`attr`、`animated`、`time` | 可用 |
| 在某个时间改值（有关键帧就加 / 改关键帧，没有就改静态值） | `attr_set_at` | `path`、`attr`、`time`、`value` | 可用 |
| 缓动 / 缓入 / 缓出（F9 / Shift+F9 / Ctrl+Shift+F9） | `key_ease` | `keys`（`[{path, attr, time}]`）、`mode`（`easy_ease` / `ease_in` / `ease_out`）、`influence`（默认 33.33） | 可用 |
| 关键帧插值、切换定格 | `key_set_interpolation` | `keys`、`interp_in`、`interp_out`（`linear` / `bezier` / `hold`） | 可用 |
| 移动 / 删除 / 时间反向 / 粘贴关键帧 | `key_move` / `key_delete` / `key_reverse` / `key_paste` | `keys`、`delta`…… | 可用 |
| 预合成 | `layer_precompose` | `layers`、`name`、`mode`（`move` 默认 / `leave`）、`adjust_duration` | 可用 |
| 添加合成标记 / 图层标记 | `marker_add` | `owner`（合成或图层）、`time`（或 `comp_time`）、`comment`、`duration` | 可用 |
| 新建文本图层，可设对齐 | `text_create` | `comp`、`text`、`position`（第一行基线的位置）、`font`、`font_size`、`fill_color`、`justification`（`left` / `center` / `right`）、`name` | 可用 |
| 给文本图层添加动画制作工具（逐字、逐词） | `text_create_animator` | `layer`、`name`；带一个叫 `range` 的范围选择器。要动的属性用 `attr_set` 写在它上面（`animator:position`、`animator:opacity`……），选择器的 `shape`、`offset` 写在 `<它>/range` 上，见下面的例子 | 可用 |
| 轨道遮罩 | `layer_set_track_matte` | `layers`、`matte`（`alpha` / `luma` / …）、`source`（当遮罩的图层） | 可用 |
| 图层开关（运动模糊等） | `layer_set_attr` | `layers`、`attr`（`motion_blur`……）、`value`、`enable_comp_switch`（合成的总开关一起开） | 可用 |
| 把 Illustrator / PDF 素材变成形状图层 | `layer_create_shapes_from_vector` | `layers` | 可用。文字、剪切蒙版和图层名不会带过来 |
| 运行 AE 脚本 | `script_run` | `source`、`name`；脚本里还能用 `bae.commands.invoke(命令 ID, 参数)` 调上面这些命令 | 可用 |
| 新建跟踪器 / 改它的方式和目标 / 把结果写到目标上 | `tracker_create` / `tracker_configure` / `tracker_apply` | `layer`、`center`（素材像素）/ `tracker`、`values` / `tracker`、`axes`（`xy` / `x` / `y`） | 可用 |
| 开始分析：跟踪点、蒙版、三维摄像机、画面稳定 | `track_start` | `targets`、`frame`（合成帧号）、`direction`（`forward` / `backward` / `both`）、`method`（只有蒙版用） | 可用，没有窗口也能用。立即返回 `job` |
| 问进度；算完就写进工程（一步，能撤销） | `track_status` | `job`、`wait_seconds`（默认 20） | 可用。`done` 时带每一帧的可信度 |
| 停下分析 | `track_cancel` | `job`、`keep`（留下已经算好的帧） | 可用 |

逐字升起（`<L>` 是文本图层的路径，30 fps 下第 4 到第 34 帧）：

```json
{"tool": "command_batch", "args": {"label": "标题：逐字进场", "commands": [
  {"command": "text_create_animator", "params": {"layer": "<L>", "name": "in"}},
  {"command": "attr_set", "params": {"path": "<L>/animators/in", "attr": "animator:position", "value": {"type": "vec3", "value": [0, 40, 0]}}},
  {"command": "attr_set", "params": {"path": "<L>/animators/in", "attr": "animator:opacity", "value": {"type": "float", "value": 0}}},
  {"command": "attr_set", "params": {"path": "<L>/animators/in/range", "attr": "shape", "value": {"type": "enum", "value": "ramp_up"}}},
  {"command": "key_set", "params": {"path": "<L>/animators/in/range", "attr": "offset", "time": "4f", "keyframe": {"value": {"type": "float", "value": -100}}}},
  {"command": "key_set", "params": {"path": "<L>/animators/in/range", "attr": "offset", "time": "34f", "keyframe": {"value": {"type": "float", "value": 100}}}},
  {"command": "key_ease", "params": {"mode": "ease_in", "influence": 80, "keys": [{"path": "<L>/animators/in/range", "attr": "offset", "time": "34f"}]}}
]}}
```

跟踪的完整做法见 [把图或字挂到实拍上](recipes/hang-on-footage.md)。

`key_ease` 只设影响、速度固定为 0，正好覆盖指南的缓动预设（见 [03 动画规范](03-animation.md) 2.4）。`key_delete` 和 02 的 `key_remove` 的区别：删光关键帧时 `key_delete` 会关掉秒表并保留当前值。

## 5. 事务：`command_batch`

17 没有提供 `transaction.begin` / `commit` / `abort`，改为一次调用提交一批命令：

```json
{"tool": "command_batch", "args": {
  "label": "标题出场：入场动画与错帧",
  "commands": [
    {"command": "key_set", "params": {"...": "..."}},
    {"command": "key_ease", "params": {"...": "..."}}
  ]}}
```

- 一次 `command_batch` = 一个撤销单元 = 用户审核时的一条修改，`label` 进历史和审计。
- **全部成功或全部不生效**：任何一条命令失败或无权限，整批都不应用，不需要"回滚"。
- 指南里说的"一个事务"就是一次 `command_batch` 调用（单独调用一个修改类工具也算一个事务）。

**返回里有 `adjusted` 时要看。**给的数超过 AE 允许的范围、要取整，或者用不了（例如位置的负速度），BAE 用最接近的那个，并在 `adjusted` 里逐条说明，例如 `font_size 1556 is above the limit of 1296: 1296 was used (/comps/…/title)`。各属性的范围用 `schema_get` 查（`range`）。效果的参数（`param:NNNN`）也这样，按那个效果自己的范围，插件按它报的；插件没报范围的参数不查，原样存下。

## 6. 工程层、历史与提案

| 意图 | 工具名 | 状态 |
|---|---|---|
| 列出工程层、编辑目标、权限 | `sublayer_list` | 可用 |
| 查看自己提案层里的全部改动 | `sublayer_diff` | 可用 |
| 撤销 / 重做自己的上一步 | `history_undo` / `history_redo` | 可用 |
| 保存、列出、比较、回到命名版本 | `history_checkpoint` / `history_list` / `history_diff` / `history_revert` | 可用 |
| 填写提案说明 | `proposal_describe` | **未提供**。替代：把提案说明（模板见 [05 协作礼仪](05-collaboration.md)）写在给用户的回复里 |
| 在节点上留批注 | `comment_add` | **未提供**。替代：在回复里写批注内容（节点路径 +【建议】【原因】【建议值】【影响】），请用户转达或决定 |

## 7. 参数格式

### 时间

命令里的每个时间参数（`key_set` 的 `time`、`comp_create` 的 `duration`、`layer_create` 的 `start`、`layer_trim` 的入出点、`key_move` 的 `delta`、`key_ease` 里 `keys[].time`，以及 `attr_set` 里 `{"type": "time", ...}` 的值）都接受下面几种写法，`bae mcp` 在执行前换算成 flicks（#55）：

| 写法 | 例子 | 说明 |
|---|---|---|
| 帧号字符串 | `"12f"`（也可以 `"f12"`） | **指南推荐的写法**，好读、不容易和 flicks 混淆 |
| 帧号对象 | `{"frame": 12}` | 和上一种等价 |
| 时码 | `"0:00:00:12"`，也可以 `MM:SS:FF`、`SS:FF` | 帧位前用 `;` 表示丢帧时码（29.97 / 59.94） |
| 整数 | `282240000` | **整数是 flicks**，不是帧号（1 秒 = 705,600,000） |

- **按哪个帧速率换算：** 先看参数里的 `fps` / `frame_rate`；没给时用这两个参数的默认值（例如 `comp_create` 默认 30）；都没有时，用参数里第一个节点路径所在合成的帧速率。同一个 `command_batch` 里，前面的命令刚建好的合成，后面的命令就能按它的帧速率换算。找不到帧速率时会报错。
- **时间基准是参数自己的：** 合成时间（入出点、工作区域、`layer_create` 的 `start`）是合成帧；图层属性的关键帧是**图层帧**，和 `prim_get` 返回的 `key_frames` 一致。图层从 0 开始、时间伸缩 100%（默认）时，图层帧就等于合成帧。没有特别需要时不要改图层的 `start_time`，否则关键帧帧号要减去图层的起点。
- **渲染工具**（`render_frame` 的 `frame`、`render_contact_sheet` 的 `frames` / `start` / `end`）本来就是帧号，写整数。
- 不要写 `"time": 12` 想表示第 12 帧：整数会被当成 12 flicks，关键帧会挤在第 0 帧附近。

### 值

02 的值是带类型标签的 JSON：

```json
{"type": "float", "value": 100.0}
{"type": "vec3", "value": [960.0, 510.0, 0.0]}
{"type": "color", "value": [1.0, 1.0, 1.0, 1.0]}
```

图层的 `transform:position`、`transform:anchor_point`、`transform:scale` 是 **vec3**（2D 图层 z 写 0；缩放 z 写 100）；`transform:opacity`、`transform:rotation` 是 float。形状内容里的变换是 vec2。不确定时用 `schema_get`。

### 关键帧

```json
{"value": {"type": "vec3", "value": [960.0, 510.0, 0.0]},
 "interp_in": "bezier", "interp_out": "bezier",
 "ease_in": [{"speed": 0.0, "influence": 80.0}],
 "ease_out": [{"speed": 0.0, "influence": 33.333}]}
```

- **插值默认是 `linear`。** 只写 `ease_in` / `ease_out` 而不把对应一侧设成 `bezier`，缓动不会生效。
- 缓动每个维度一组：位置等空间属性一组；缩放等非空间多维属性按维度各一组。
- 推荐做法：`key_set` 只写值（线性），再用 `key_ease` 按预设设缓动——`key_ease` 自动设 Bezier、速度 0，并按维度展开。两步放在同一个 `command_batch` 里。

### 常用属性名

| 属性 | 说明 |
|---|---|
| `name` | 显示名 |
| `transform:position` / `transform:scale` / `transform:rotation` / `transform:opacity` / `transform:anchor_point` | 图层变换 |
| `start_time` / `in_point` / `out_point` | 图层在合成里的起点、入点、出点（合成时间） |
| `parent` | 父级 |
| `motion_blur` | 图层的运动模糊开关 |
| `track_matte` / `track_matte_layer` | 轨道遮罩模式（`alpha` / `luma` / …）和遮罩图层 |
| `text:source` | 文本内容（TextDocument） |

完整列表用 `schema_get`。

## 8. 分镜领域命令（13，bae-storyboard）

**未提供**（13 现阶段只做框架）。名字按意图推测：`board_create`、`panel_create`、`panel_update`、`board_make_animatic`、`panel_promote_to_comp`。

## 9. 交接与打包

| 意图 | 工具名 | 状态 |
|---|---|---|
| 导出给 AE（`.jsx` 重建脚本 + 素材 + 导出报告） | `interop_export_ae` | **未提供**（15，推测名） |
| 扫描、打包、收集、解包素材，重新链接 | `package_scan` / `package_pack` / `package_collect` / `package_unpack` / `asset_relink` / `asset_set_files` | 可用（21）。`project` 参数省略即可，服务器自动填入当前工程 |

## 10. 还请 17 考虑

- `proposal_describe`、`comment_add`（`attribute_evaluate`、`selection_get`、`history_list` 已提供）。
- 把本指南作为 MCP 资源暴露（如 `bae://agent-guide/03-animation`）。
- 关键帧时间也能按"相对合成开始的帧号"写（需要 02 / 12 先在命令 Schema 里标明哪些参数是关键帧时间）；在那之前按图层帧写，见第 7 节。
