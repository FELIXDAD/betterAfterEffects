# 图层（Layers）

Illustrator 2026 30.1.0（136R） · Windows 11 专业版 26200 x64 · 简体中文 · 3840 × 2160，150% · 2026-12-27

71 条实测。已测列表高亮、目标圈、选区列、隐藏与锁定、嵌套组、拖动排序、复制、Esc 和撤销。未测过滤、重命名、跨层拖动、快捷键焦点与全部菜单命令。

实机截图量可见边界，原生编辑区按窗口矩形读数。坐标原点在浮窗左上，排除阴影。系统缩放从 150% 换算到 100%，所有尺寸、位置和拖量均为 px，按实测除以 1.5。画布缩放不参与换算。 [结构化数据](layers.json) 另列各状态的原生输入区、横边线和可见内容分组。

## 复测

| 编号 | 起始状态 | 操作 | 结果 | 清单 ID |
|---|---|---|---|---|
| AI-LAYERS-001 | 单画板 RGB，1200 × 720 pt。画布 47.06%，未选图稿。 | 显示「图层」面板 | 242 × 234。同组有画板。两层，上层可见且活动，下层隐藏。 | `ai:panel/AdobeLayerPalette1`、`ai:menu/AdobeLayerPalette1` |
| AI-LAYERS-002 | 平常 | 从右下角向内拖动 (-166.67, -178.67) | 232 × 203.33。指针显示斜向双箭头。 | `ai:panel/AdobeLayerPalette1` |
| AI-LAYERS-003 | 向内拖后 | 从右下角向外拖动 (181.33, 104.67) | 413.33 × 308.67。指针显示斜向双箭头。 | `ai:panel/AdobeLayerPalette1` |
| AI-LAYERS-004 | 向外拖动测试结束后 | 单击标签栏最右的菜单按钮 | 按从上到下的顺序显示下表菜单。 | `ai:panel/AdobeLayerPalette1` |
| AI-LAYERS-005 | 展开 | 右击标签栏，选折叠为图标 | 39.33 × 83.33。图层、画板两个图标自上而下，中心约 (20,38)、(20,66)，不显示标签字。 | `ai:panel/AdobeLayerPalette1` |
| AI-LAYERS-006 | 折叠 | 单击顶条双箭头 | 面板重新展开。 | `ai:panel/AdobeLayerPalette1` |

子控件没有单独的清单 ID，操作关联所在面板。

## 外观

| 状态 | 外框宽 × 高 | 本机截图名 | 字段文字高度 |
|---|---|---|---|
| 平常 | 242 × 234 | layers.png | 13.33 |
| 向内拖后 | 232 × 203.33 | layers-min.png | 13.33 |
| 向外拖后 | 413.33 × 308.67 | layers-wide.png | 13.33 |
| 折叠 | 39.33 × 83.33 | layers-fold.png | 没读到 |

外框记作 W × H。控件位置按左、上、宽、高排列。只测到文字或图案的地方，尺寸指可见内容。

- 顶条高约 13.33。活动标签文字 (10.67,21.33,24.67,10.67)，画板文字左边 53.33。菜单 (W−17.33,24,10.67,7.33)。
- 搜索框左上 (12,51.33)，宽约 W−48，高 24。放大镜 (18.67,56.67,11.33,11.33)。过滤漏斗距右 12，顶 56，大小 13.33 × 14.67。搜索占位文字高 12。
- 列表左右留约 6。上边线 y=82，下边线 y=H−28.67。行高约 21。活动层底色 #374E63，另一层 #323232，分框线 #3E3E3E。
- 首行中心 y=94。可见性和锁定两列各宽约 21。层色条左 49.33、宽 3.33，折叠箭头中心 x=63，预览方块 (78.67,85.33,18,18)，层名左 101.33，目标圈中心距右 32。拉宽只增加名称一段的宽度。
- 底栏中心约 y=H−18。左 6 显示图层计数，窄时只剩省略号，平常显示数字加省略号，拉宽后显示 2 图层。右侧依次为框角、出框箭头、定位、重叠方块、新建子图层、新建图层、删除。图案约 12 × 12，中心距约 26，末项中心离右 34。定位为灰。前两项的工具提示没看清。

实测常见界面色为 #323232、#262626、#374E63、#3E3E3E、#383838、#191919。原生字段字号用字体高度表示。自绘标签的确切字号没看清。

原生编辑区字体为宋体。

平常状态的原生编辑区按从上到下、从左到右排列。

(38.67, 55.33, 152.67, 15.33)。

## 面板菜单

同一行内按从上到下排列。每换一行，界面都有分隔线。

- 新建图层...、新建子图层...、复制当前层、删除当前层、删除隐藏图层
- 当前层的选项...
- 建立剪切蒙版、进入隔离模式、退出隔离模式（灰）
- 定位对象（灰）
- 合并所选图层（灰）、拼合图稿、收集到新图层中
- 释放到图层(顺序)、释放到图层(累积)、反向顺序（灰）
- 模板、显示所有图层、轮廓化其它图层、锁定其它图层
- 粘贴时记住图层
- 面板选项...

## 弹出菜单实测

单画板 RGB，1200 × 720 pt，画布 47.06%，未选图稿。侧边展开面板外框 272 × 501.33。按系统 150% 实测值除以 1.5，以下单位均为 100% 下的 px。点击位置和菜单起点相对侧边展开面板左上角。行矩形相对各自菜单，依次为左、上、宽、高。

系统菜单字体 Microsoft YaHei UI，Windows 在 144 dpi 下返回高度 18 物理 px，折合 12 px，字重 400。底色 #F9F9F9，主字 #000000，灰字 #9F9F9F，分隔线 #D7D7D7，外边 #E5E5E5。 英文为对照译名。带括号的字母记在助记键列，未按键。JSON 的 visible 另给文字、标记与分隔线的可见边界。

| 编号 | 起始状态 | 操作 | 结果 | 清单 ID |
|---|---|---|---|---|
| AI-LAYERS-007 | 图层，未选图稿 | 单击菜单按钮 (260, 17.33) | 199.33 × 576，22 项。4 项灰显，0 项勾选。 | `ai:panel/AdobeLayerPalette1`、`ai:menu/AdobeLayerPalette1` |
| AI-LAYERS-008 | 图层为活动标签，已收起菜单 | 右击当前标签 (22, 17.33) | 185.33 × 128，5 项。0 项灰显，1 项勾选。 | `ai:panel/AdobeLayerPalette1`、`ai:menu/AdobeLayerPalette1` |

### 面板菜单 / Panel Menu

本机 layers-panel-menu.png。起点 (52, 10.67)，宽高 199.33 × 576。

| 行 | 中文 | 英文 | 状态 | 助记键 | 左、上、宽、高 |
|---|---|---|---|---|---|
| 1 | 新建图层... | New Layer... | 可用 | N | 2, 2, 195.33, 23.33 |
| 2 | 新建子图层... | New Sublayer... | 可用 | B | 2, 25.33, 195.33, 23.33 |
| 3 | 复制当前层 | Duplicate Current Layer | 可用 | C | 2, 48.67, 195.33, 23.33 |
| 4 | 删除当前层 | Delete Current Layer | 可用 | D | 2, 72, 195.33, 23.33 |
| 5 | 删除隐藏图层 | Delete Hidden Layers | 可用 | A | 2, 95.33, 195.33, 23.33 |
| 6 | — | — | 分隔线 | — | 2, 118.67, 195.33, 7.33 |
| 7 | 当前层的选项... | Options for Current Layer... | 可用 | O | 2, 126, 195.33, 23.33 |
| 8 | — | — | 分隔线 | — | 2, 149.33, 195.33, 7.33 |
| 9 | 建立剪切蒙版 | Make Clipping Mask | 可用 | S | 2, 156.67, 195.33, 23.33 |
| 10 | 进入隔离模式 | Enter Isolation Mode | 可用 | I | 2, 180, 195.33, 23.33 |
| 11 | 退出隔离模式 | Exit Isolation Mode | 灰显 | X | 2, 203.33, 195.33, 23.33 |
| 12 | — | — | 分隔线 | — | 2, 226.67, 195.33, 7.33 |
| 13 | 定位对象 | Locate Object | 灰显 | E | 2, 234, 195.33, 23.33 |
| 14 | — | — | 分隔线 | — | 2, 257.33, 195.33, 7.33 |
| 15 | 合并所选图层 | Merge Selected | 灰显 | M | 2, 264.67, 195.33, 23.33 |
| 16 | 拼合图稿 | Flatten Artwork | 可用 | F | 2, 288, 195.33, 23.33 |
| 17 | 收集到新图层中 | Collect in New Layer | 可用 | W | 2, 311.33, 195.33, 23.33 |
| 18 | — | — | 分隔线 | — | 2, 334.67, 195.33, 7.33 |
| 19 | 释放到图层(顺序) | Release to Layers (Sequence) | 可用 | Q | 2, 342, 195.33, 23.33 |
| 20 | 释放到图层(累积) | Release to Layers (Build) | 可用 | Y | 2, 365.33, 195.33, 23.33 |
| 21 | 反向顺序 | Reverse Order | 灰显 | V | 2, 388.67, 195.33, 23.33 |
| 22 | — | — | 分隔线 | — | 2, 412, 195.33, 7.33 |
| 23 | 模板 | Template | 可用 | T | 2, 419.33, 195.33, 23.33 |
| 24 | 显示所有图层 | Show All Layers | 可用 | H | 2, 442.67, 195.33, 23.33 |
| 25 | 轮廓化其它图层 | Outline Others | 可用 | U | 2, 466, 195.33, 23.33 |
| 26 | 锁定其它图层 | Lock Others | 可用 | L | 2, 489.33, 195.33, 23.33 |
| 27 | — | — | 分隔线 | — | 2, 512.67, 195.33, 7.33 |
| 28 | 粘贴时记住图层 | Paste Remembers Layers | 可用 | R | 2, 520, 195.33, 23.33 |
| 29 | — | — | 分隔线 | — | 2, 543.33, 195.33, 7.33 |
| 30 | 面板选项... | Panel Options... | 可用 | P | 2, 550.67, 195.33, 23.33 |

### 标签右键菜单 / Tab Menu

本机 layers-tab-menu.png。起点 (22, 17.33)，宽高 185.33 × 128。

| 行 | 中文 | 英文 | 状态 | 助记键 | 左、上、宽、高 |
|---|---|---|---|---|---|
| 1 | 关闭 | Close | 可用 | — | 2, 2, 181.33, 23.33 |
| 2 | 关闭选项卡组 | Close Tab Group | 可用 | — | 2, 25.33, 181.33, 23.33 |
| 3 | — | — | 分隔线 | — | 2, 48.67, 181.33, 7.33 |
| 4 | 自动折叠图标面板 | Auto-Collapse Iconic Panels | 可用 | — | 2, 56, 181.33, 23.33 |
| 5 | 自动显示隐藏面板 | Auto-Show Hidden Panels | 可用、勾选 | — | 2, 79.33, 181.33, 23.33 |
| 6 | 用户界面首选项... | User Interface Preferences... | 可用 | — | 2, 102.67, 181.33, 23.33 |

## 右侧面板里的行与画布选区

使用[选择工具图稿](selection.md)。RGB，1200 × 720 pt，画布 47.06%。上层 Test 从上往下为隐藏的 H、锁定的 L、外层组 Outer、D、C、B、A。下层隐藏。Outer 内为 G 和内层组 Inner，Inner 内为 F、E。

面板外框 272 × 501.33。点击位置相对面板左上角，单位为系统 100% 的 px，已将 150% 实测值除以 1.5。最上层行中心 y 约 84，往下每行约 21。眼睛、锁、目标圈和选区列中心 x 分别约为 16、36.67、240、253.33。蓝底 #374E63 表示列表高亮。右侧红方块内色为 #FF4F4F。

用脚本建立指定选区。每步把指针移出面板，读取文档选区及各项的锁定、隐藏和选择状态，再与本机图中的行底色、目标圈和红方块对照。

| 编号 | 起始状态 | 操作 | 结果 | 本机截图 | 清单 ID |
|---|---|---|---|---|---|
| AI-LAYERS-009 | Test 收起 | 清空选区 | 上层为蓝底，目标圈单圈。两层均无红方块。底栏定位对象灰显。 | layers-selection-empty.png | `ai:panel/AdobeLayerPalette1`、`ai:menu/AdobeLayerPalette1` |
| AI-LAYERS-010 | Test 收起 | 单选 A | Test 仍是单圈，右侧出现小红方块，定位对象亮起。 | layers-selection-single.png | `ai:panel/AdobeLayerPalette1`、`ai:menu/AdobeLayerPalette1` |
| AI-LAYERS-011 | 已选 A | 改选 A+B | 选区增加到两个。收起状态下整张面板与单选 A 相同。 | layers-selection-pair.png | `ai:panel/AdobeLayerPalette1`、`ai:menu/AdobeLayerPalette1` |
| AI-LAYERS-012 | 已选 A+B | 改为只选无填色的 D | 选区只剩 D。面板与单选 A 相同。 | layers-selection-stroke.png | `ai:panel/AdobeLayerPalette1`、`ai:menu/AdobeLayerPalette1` |
| AI-LAYERS-013 | 清空选区，Test 收起 | 点 Test 的展开箭头 (63.33, 83.33) | 七个直接子项可见。H 没有眼睛，L 有锁。外层组仍收起。 | layers-selection-expand.png | `ai:panel/AdobeLayerPalette1`、`ai:menu/AdobeLayerPalette1` |
| AI-LAYERS-014 | Test 展开 | 单选 A | Test 为蓝底，右侧有小红方块。A 为双圈和大红方块。 | layers-selection-single-open.png | `ai:panel/AdobeLayerPalette1`、`ai:menu/AdobeLayerPalette1` |
| AI-LAYERS-015 | Test 展开，已选 A | 改选 A+B | B 也出现双圈和大红方块。两条路径所在行均无蓝底。 | layers-selection-pair-open.png | `ai:panel/AdobeLayerPalette1`、`ai:menu/AdobeLayerPalette1` |
| AI-LAYERS-016 | Test 展开，已选 A+B | 点面板菜单 (260, 17.33) | 199.33 × 576。相对未选状态，定位对象可用。 | layers-selection-pair-menu.png | `ai:panel/AdobeLayerPalette1`、`ai:menu/AdobeLayerPalette1` |
| AI-LAYERS-017 | Test 展开，已选 A+B | 清空选区 | 行次序保持，双圈和红方块消失。 | layers-selection-none-open.png | `ai:panel/AdobeLayerPalette1`、`ai:menu/AdobeLayerPalette1` |

## 名称、目标圈和选区列

下面连续操作，先选列表行，再选对象。Shift 与 Ctrl 都在按下鼠标前按住，松开鼠标后松开。

| 编号 | 起始状态 | 操作 | 结果 | 本机截图 | 清单 ID |
|---|---|---|---|---|---|
| AI-LAYERS-018 | Test 为蓝底，无选区 | 点 A 名称 (132.67, 231.33) | 蓝底移到 A。文档选区仍为空。 | layers-selection-name-a.png | `ai:panel/AdobeLayerPalette1`、`ai:menu/AdobeLayerPalette1` |
| AI-LAYERS-019 | A 为蓝底 | Ctrl+点 C 名称 (128.67, 188.67) | C、A 为蓝底，中间的 B 没亮。文档选区为空。 | layers-selection-name-ctrl-c.png | `ai:panel/AdobeLayerPalette1`、`ai:menu/AdobeLayerPalette1` |
| AI-LAYERS-020 | C、A 为蓝底 | Shift+点 D 名称 (129.33, 168) | D、C、A 为蓝底，B 仍没亮。文档选区为空。 | layers-selection-name-shift-d.png | `ai:panel/AdobeLayerPalette1`、`ai:menu/AdobeLayerPalette1` |
| AI-LAYERS-021 | D、C、A 为蓝底 | 右击 A 名称 (127.33, 230.67) | 没有读到原生右键菜单。原来的三行仍为蓝底，文档选区为空。 | layers-selection-after-context.png | `ai:panel/AdobeLayerPalette1`、`ai:menu/AdobeLayerPalette1` |
| AI-LAYERS-022 | D、C、A 为蓝底 | 点 A 目标圈 (240, 231.33) | 文档只选 A。A 显示双圈和红方块，三行蓝底不变。 | layers-selection-target-a.png | `ai:panel/AdobeLayerPalette1`、`ai:menu/AdobeLayerPalette1` |
| AI-LAYERS-023 | 文档只选 A | Shift+点 B 目标圈 (240, 210) | 文档选 B、A。B 的行底仍是灰色。 | layers-selection-target-b-shift.png | `ai:panel/AdobeLayerPalette1`、`ai:menu/AdobeLayerPalette1` |
| AI-LAYERS-024 | 文档选 B、A | 点 C 的选区列 (254, 188.67) | 改为只选 C，双圈和红方块转到 C。 | layers-selection-marker-c.png | `ai:panel/AdobeLayerPalette1`、`ai:menu/AdobeLayerPalette1` |
| AI-LAYERS-025 | 文档只选 C | Shift+点 D 的选区列 (254, 168) | 文档选 D、C。蓝底仍在 D、C、A。 | layers-selection-marker-d-shift.png | `ai:panel/AdobeLayerPalette1`、`ai:menu/AdobeLayerPalette1` |
| AI-LAYERS-026 | 文档选 D、C | 点锁定的 L 的目标圈 (240, 125.33) | 原有选区清空。L 仍锁定，单圈。 | layers-selection-target-locked.png | `ai:panel/AdobeLayerPalette1`、`ai:menu/AdobeLayerPalette1` |
| AI-LAYERS-027 | 无选区 | 点 L 的选区列 (254, 125.33) | L 仍锁定，未选中。 | layers-selection-marker-locked.png | `ai:panel/AdobeLayerPalette1`、`ai:menu/AdobeLayerPalette1` |
| AI-LAYERS-028 | 无选区 | 点隐藏的 H 的选区列 (254, 104.67) | H 仍隐藏，未选中。 | layers-selection-marker-hidden.png | `ai:panel/AdobeLayerPalette1`、`ai:menu/AdobeLayerPalette1` |
| AI-LAYERS-029 | 无选区 | 点 H 的目标圈 (240, 104.67) | H 仍隐藏，未选中。 | layers-selection-target-hidden.png | `ai:panel/AdobeLayerPalette1`、`ai:menu/AdobeLayerPalette1` |

## 眼睛、锁和整层选择

隐藏和锁定分别从已选 A 开始。每次单击后查看编辑菜单，随后关掉菜单。

| 编号 | 起始状态 | 操作 | 结果 | 本机截图 | 清单 ID |
|---|---|---|---|---|---|
| AI-LAYERS-030 | 三行蓝底，无选区 | 点 B 名称 (129.33, 209.33) | 蓝底只留在 B，文档仍未选择对象。 | layers-selection-row-b.png | `ai:panel/AdobeLayerPalette1`、`ai:menu/AdobeLayerPalette1` |
| AI-LAYERS-031 | B 为蓝底 | 单选 A | 文档选 A，B 仍为蓝底。 | layers-selection-selected-before-eye.png | `ai:panel/AdobeLayerPalette1`、`ai:menu/AdobeLayerPalette1` |
| AI-LAYERS-032 | 单选 A | 点 A 的眼睛 (16, 230.67) | 眼睛消失，A 隐藏，选区清空。还原图层面板选项。 | layers-selection-eye-a.png | `ai:panel/AdobeLayerPalette1`、`ai:menu/AdobeLayerPalette1` |
| AI-LAYERS-033 | A 隐藏 | 再点同一位置 (16, 230.67) | 眼睛恢复，A 可见。选区仍为空。还原图层面板选项。 | layers-selection-restore-eye-a.png | `ai:panel/AdobeLayerPalette1`、`ai:menu/AdobeLayerPalette1` |
| AI-LAYERS-034 | A 恢复可见 | 重新单选 A | A 的双圈和红方块恢复。 | layers-selection-selected-before-lock.png | `ai:panel/AdobeLayerPalette1`、`ai:menu/AdobeLayerPalette1` |
| AI-LAYERS-035 | 单选 A | 点 A 的锁定列 (36.67, 230.67) | 锁出现，A 被锁定，选区清空。还原图层面板选项。 | layers-selection-lock-a.png | `ai:panel/AdobeLayerPalette1`、`ai:menu/AdobeLayerPalette1` |
| AI-LAYERS-036 | A 锁定 | 再点同一位置 (36.67, 230.67) | 锁消失，A 已解锁。选区仍为空。还原图层面板选项。 | layers-selection-unlock-a.png | `ai:panel/AdobeLayerPalette1`、`ai:menu/AdobeLayerPalette1` |
| AI-LAYERS-037 | 无选区，L 锁定，H 隐藏 | 点 Test 的目标圈 (240, 83.33) | 选中 Outer 及 D、C、B、A。五行均有双圈和大红方块，Test 为单圈和小红方块。H、L 未选。 | layers-selection-target-first-layer.png | `ai:panel/AdobeLayerPalette1`、`ai:menu/AdobeLayerPalette1` |
| AI-LAYERS-038 | 已用整层目标圈选中五项 | 点 Test 的选区列 (254, 83.33) | 文档选区变成七项。H、L 也有双圈和红方块。H 仍隐藏，L 仍锁定。Test 的红方块变大。 | layers-selection-marker-first-layer.png | `ai:panel/AdobeLayerPalette1`、`ai:menu/AdobeLayerPalette1` |
| AI-LAYERS-039 | 文档选区为七项 | 点 Outer 目标圈 (240, 146.67) | 文档只选 Outer。H 和 L 不再选中。 | layers-selection-target-outer.png | `ai:panel/AdobeLayerPalette1`、`ai:menu/AdobeLayerPalette1` |
| AI-LAYERS-040 | Outer 收起并已选中 | 点 Outer 展开箭头 (86, 146.67) | 出现 G 和 Inner，均有红方块。双圈只在 Outer，文档选区仍只有 Outer。 | layers-selection-open-outer.png | `ai:panel/AdobeLayerPalette1`、`ai:menu/AdobeLayerPalette1` |

## 展开嵌套组和 Alt 单击

文档选区只列最外面的选中项。组内的 F、E 可以同时被标为已选。右侧色块是视觉状态，不能直接拿色块数当作选区项数。

| 编号 | 起始状态 | 操作 | 结果 | 本机截图 | 清单 ID |
|---|---|---|---|---|---|
| AI-LAYERS-041 | 已选 Outer，Inner 收起 | 点 Inner 展开箭头 (106.67, 188.67) | Inner 下出现 F、E。文档选区仍为 Outer，双圈只在 Outer。 | layers-selection-open-inner.png | `ai:panel/AdobeLayerPalette1`、`ai:menu/AdobeLayerPalette1` |
| AI-LAYERS-042 | 内外两组均展开 | 点 Inner 的目标圈 (240, 188.67) | 文档只选 Inner。双圈移到 Inner。Test、Outer 为小红方块，Inner、F、E 为大红方块。 | layers-selection-target-inner.png | `ai:panel/AdobeLayerPalette1`、`ai:menu/AdobeLayerPalette1` |
| AI-LAYERS-043 | 只选 Inner | 点 Inner 的选区列 (254, 188.67) | 选区仍为 Inner，F、E 的红方块保留。 | layers-selection-marker-inner.png | `ai:panel/AdobeLayerPalette1`、`ai:menu/AdobeLayerPalette1` |
| AI-LAYERS-044 | 只选 Inner | 点 Outer 的目标圈 (240, 146.67) | 选区改为 Outer，G 也出现红方块。 | layers-selection-target-outer-nested.png | `ai:panel/AdobeLayerPalette1`、`ai:menu/AdobeLayerPalette1` |
| AI-LAYERS-045 | 选中 Outer，两组展开 | 点 Outer 展开箭头 (85.33, 146.67) | Outer 收起，内层四行不再可见。选区保持。 | layers-selection-close-outer.png | `ai:panel/AdobeLayerPalette1`、`ai:menu/AdobeLayerPalette1` |
| AI-LAYERS-046 | Outer 收起且选中 | 清空文档选区 | 红方块和双圈消失，B 的行底仍为蓝色。 | layers-selection-deselected.png | `ai:panel/AdobeLayerPalette1`、`ai:menu/AdobeLayerPalette1` |
| AI-LAYERS-047 | 从无选区开始，B 行为蓝底 | 点 Test 的选区列 (253.33, 83.33) | 七个直接子项均选中，包括 H、L。B 保持蓝底。 | layers-selection-marker-layer-empty.png | `ai:panel/AdobeLayerPalette1`、`ai:menu/AdobeLayerPalette1` |
| AI-LAYERS-048 | 清空选区 | Alt+点 Test 名称 (125.33, 83.33) | Test 行变成蓝底。文档选中七项，包括仍隐藏的 H 和仍锁定的 L。 | layers-selection-alt-layer-name.png | `ai:panel/AdobeLayerPalette1`、`ai:menu/AdobeLayerPalette1` |
| AI-LAYERS-049 | 清空选区 | Alt+点 Outer 名称 (138.67, 146) | Outer 行变成蓝底。文档只选 Outer。 | layers-selection-alt-outer-name.png | `ai:panel/AdobeLayerPalette1`、`ai:menu/AdobeLayerPalette1` |
| AI-LAYERS-050 | 清空选区，Outer 行为蓝底 | 点 Test 展开箭头 (63.33, 83.33) | Test 收起。蓝底没有转到上层。 | layers-selection-close-layer.png | `ai:panel/AdobeLayerPalette1`、`ai:menu/AdobeLayerPalette1` |
| AI-LAYERS-051 | Test 收起，Outer 先前已收起 | Alt+点 Test 展开箭头 (63.33, 83.33) | 只显示 Test 的七个直接子项。Outer 依旧收起。没有蓝底行。 | layers-selection-open-all.png | `ai:panel/AdobeLayerPalette1`、`ai:menu/AdobeLayerPalette1` |

对照整层的两种点位。目标圈选中五个可见且未锁定的直接子项。选区列从空选区或已有这五项开始，结果均为七项。H 的眼睛仍为空，L 的锁仍在。此处选区按脚本回读和面板图示记录，未对 H、L 做变换。

## 隐藏、锁定、排序与撤销

保持 Test 展开，Outer 收起，文档选区为空。每次修改后各按一次 Ctrl+Z，检查对象的可见性、锁、上下次序和编辑菜单。

| 编号 | 起始状态 | 操作 | 结果 | 本机截图 | 清单 ID |
|---|---|---|---|---|---|
| AI-LAYERS-052 | B 可见 | 点 B 的眼睛 (16, 210) | B 隐藏，旁边的眼睛消失。还原图层面板选项。 | layers-selection-eye-b.png | `ai:panel/AdobeLayerPalette1`、`ai:menu/AdobeLayerPalette1` |
| AI-LAYERS-053 | B 已隐藏 | 按 Ctrl+Z 一次 | B 恢复可见。编辑菜单为重做图层面板选项。 | layers-selection-eye-b-undo.png | `ai:panel/AdobeLayerPalette1`、`ai:menu/AdobeLayerPalette1`、`ai:menu/undo` |
| AI-LAYERS-054 | C 未锁定 | 点 C 的锁定列 (37.33, 188.67) | C 锁定。还原图层面板选项。 | layers-selection-lock-c.png | `ai:panel/AdobeLayerPalette1`、`ai:menu/AdobeLayerPalette1` |
| AI-LAYERS-055 | C 已锁定 | 按 Ctrl+Z 一次 | C 恢复未锁定。编辑菜单为重做图层面板选项。 | layers-selection-lock-c-undo.png | `ai:panel/AdobeLayerPalette1`、`ai:menu/AdobeLayerPalette1`、`ai:menu/undo` |
| AI-LAYERS-056 | A 在 B 下方 | 点 A 名称右侧的空位 (143.33, 231.33) | 只有 A 行为蓝底。文档选区为空。 | layers-selection-select-a-row.png | `ai:panel/AdobeLayerPalette1`、`ai:menu/AdobeLayerPalette1` |
| AI-LAYERS-057 | A 为蓝底，次序为 D、C、B、A | 在 A 行按下，拖至 C 上缘后松开。终点 (147.33, 178.67)，位移 (-0.67, -52)，起点 (148, 230.67) | 次序变为 D、A、C、B。蓝底随 A 上移，文档选区仍空。还原重新排序。 | layers-selection-reorder-above-c.png | `ai:panel/AdobeLayerPalette1`、`ai:menu/AdobeLayerPalette1` |
| AI-LAYERS-058 | A 已移到 C 上方 | 按 Ctrl+Z 一次 | 恢复 D、C、B、A。蓝底消失。编辑菜单为重做重新排序。 | layers-selection-reorder-above-c-undo.png | `ai:panel/AdobeLayerPalette1`、`ai:menu/AdobeLayerPalette1`、`ai:menu/undo` |

## 拖到一半按修饰键，再决定何时松开

每次恢复 D、C、B、A 的次序，先点 (148, 230.67) 让 A 行出现蓝底。再从同一点按下左键，拖至 (147.33, 178.67)。按修饰键的位置为 (148, 212.67)。提前松开的组在 (147.33, 196) 松键，随后继续拖到终点。保持的组等鼠标松开后再松键。Esc 组全程不按修饰键，到终点后按 Esc 再松开鼠标。

| 编号 | 起始状态 | 操作 | 结果 | 本机截图 | 清单 ID |
|---|---|---|---|---|---|
| AI-LAYERS-059 | A 为蓝底，文档选区为空 | 拖动，到终点按 Esc 再松开鼠标。终点 (147.33, 178.67)，位移 (-0.67, -52)，起点 (148, 230.67) | 仍为 D、C、B、A。A 仍为蓝底。没有新增排序，重做重新排序仍可用。 | layers-selection-cancel-drag.png | `ai:panel/AdobeLayerPalette1`、`ai:menu/AdobeLayerPalette1` |
| AI-LAYERS-060 | A 为蓝底，文档选区为空 | 拖动中按下 Shift，保持至松开鼠标。终点 (147.33, 178.67)，位移 (-0.67, -52)，起点 (148, 230.67) | 变为 D、A、C、B。路径总数仍为 9。A 保持蓝底。还原重新排序。 | layers-selection-shift-mid.png | `ai:panel/AdobeLayerPalette1`、`ai:menu/AdobeLayerPalette1` |
| AI-LAYERS-061 | A 位于 C 上方 | 按 Ctrl+Z 一次 | 恢复 D、C、B、A，路径总数 9。编辑菜单为重做重新排序。 | layers-selection-shift-mid-undo.png | `ai:panel/AdobeLayerPalette1`、`ai:menu/AdobeLayerPalette1`、`ai:menu/undo` |
| AI-LAYERS-062 | A 为蓝底，文档选区为空 | 拖动中按下 Ctrl，保持至松开鼠标。终点 (147.33, 178.67)，位移 (-0.67, -52)，起点 (148, 230.67) | 变为 D、A、C、B。路径总数仍为 9。A 保持蓝底。还原重新排序。 | layers-selection-ctrl-mid.png | `ai:panel/AdobeLayerPalette1`、`ai:menu/AdobeLayerPalette1` |
| AI-LAYERS-063 | A 位于 C 上方 | 按 Ctrl+Z 一次 | 恢复 D、C、B、A，路径总数 9。编辑菜单为重做重新排序。 | layers-selection-ctrl-mid-undo.png | `ai:panel/AdobeLayerPalette1`、`ai:menu/AdobeLayerPalette1`、`ai:menu/undo` |
| AI-LAYERS-064 | A 为蓝底，文档选区为空 | 拖动中按下 Alt，保持至松开鼠标。终点 (147.33, 178.67)，位移 (-0.67, -52)，起点 (148, 230.67) | C 上方和原位置各有一个 A。文档路径总数从 9 变成 10。没有蓝底。还原复制。 | layers-selection-alt-mid.png | `ai:panel/AdobeLayerPalette1`、`ai:menu/AdobeLayerPalette1` |
| AI-LAYERS-065 | C 上方和末尾各有一个 A | 按 Ctrl+Z 一次 | 恢复 D、C、B、A，路径总数 9。编辑菜单为重做复制。 | layers-selection-alt-mid-undo.png | `ai:panel/AdobeLayerPalette1`、`ai:menu/AdobeLayerPalette1`、`ai:menu/undo` |
| AI-LAYERS-066 | A 为蓝底，文档选区为空 | 拖动中按下 Alt，提前松键。终点 (147.33, 178.67)，位移 (-0.67, -52)，起点 (148, 230.67) | 变为 D、A、C、B。路径总数仍为 9。A 保持蓝底。还原重新排序。 | layers-selection-alt-release.png | `ai:panel/AdobeLayerPalette1`、`ai:menu/AdobeLayerPalette1` |
| AI-LAYERS-067 | A 位于 C 上方 | 按 Ctrl+Z 一次 | 恢复 D、C、B、A，路径总数 9。编辑菜单为重做重新排序。 | layers-selection-alt-release-undo.png | `ai:panel/AdobeLayerPalette1`、`ai:menu/AdobeLayerPalette1`、`ai:menu/undo` |
| AI-LAYERS-068 | A 为蓝底，文档选区为空 | 拖动中按下 Shift，提前松键。终点 (147.33, 178.67)，位移 (-0.67, -52)，起点 (148, 230.67) | 变为 D、A、C、B。路径总数仍为 9。A 保持蓝底。还原重新排序。 | layers-selection-shift-release.png | `ai:panel/AdobeLayerPalette1`、`ai:menu/AdobeLayerPalette1` |
| AI-LAYERS-069 | A 位于 C 上方 | 按 Ctrl+Z 一次 | 恢复 D、C、B、A，路径总数 9。编辑菜单为重做重新排序。 | layers-selection-shift-release-undo.png | `ai:panel/AdobeLayerPalette1`、`ai:menu/AdobeLayerPalette1`、`ai:menu/undo` |
| AI-LAYERS-070 | A 为蓝底，文档选区为空 | 拖动中按下 Ctrl，提前松键。终点 (147.33, 178.67)，位移 (-0.67, -52)，起点 (148, 230.67) | 变为 D、A、C、B。路径总数仍为 9。A 保持蓝底。还原重新排序。 | layers-selection-ctrl-release.png | `ai:panel/AdobeLayerPalette1`、`ai:menu/AdobeLayerPalette1` |
| AI-LAYERS-071 | A 位于 C 上方 | 按 Ctrl+Z 一次 | 恢复 D、C、B、A，路径总数 9。编辑菜单为重做重新排序。 | layers-selection-ctrl-release-undo.png | `ai:panel/AdobeLayerPalette1`、`ai:menu/AdobeLayerPalette1`、`ai:menu/undo` |

按住 Alt 到放开鼠标才发生复制。Alt 提前松开、Shift 与 Ctrl 的两种时序都得到同一排序。只比较松开后的状态，拖动途中的指针图案和插入线尚未量。
