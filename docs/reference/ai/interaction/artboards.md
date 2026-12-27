# 画板（Artboards）

Illustrator 2026 30.1.0（136R） · Windows 11 专业版 26200 x64 · 简体中文 · 3840 × 2160，150% · 2026-12-27

38 条实测。已测列表选择、单击与双击、菜单灰显、新建、删除、上下移、拖动排序、撤销和视图中心。未测重命名、编组拖动、数字键和多画板复制。

实机截图量可见边界，原生编辑区按窗口矩形读数。坐标原点在浮窗左上，排除阴影。系统缩放从 150% 换算到 100%，所有尺寸、位置和拖量均为 px，按实测除以 1.5。画布缩放不参与换算。 [结构化数据](artboards.json) 另列各状态的原生输入区、横边线和可见内容分组。

## 复测

| 编号 | 起始状态 | 操作 | 结果 | 清单 ID |
|---|---|---|---|---|
| AI-ARTBOARDS-001 | 单画板 RGB，1200 × 720 pt。画布 47.06%，未选图稿。同组只保留画板标签。 | 显示「画板」面板 | 242 × 233.33。列表只有画板 1，行底没有高亮。 | `ai:panel/Adobe Artboard Palette`、`ai:menu/Adobe Artboard Palette` |
| AI-ARTBOARDS-002 | 平常 | 从右下角向内拖动 (-166.67, -178) | 232 × 161.33。指针显示斜向双箭头。 | `ai:panel/Adobe Artboard Palette` |
| AI-ARTBOARDS-003 | 向内拖后 | 从右下角向外拖动 (181.33, 118.67) | 413.33 × 280.67。指针显示斜向双箭头。 | `ai:panel/Adobe Artboard Palette` |
| AI-ARTBOARDS-004 | 向外拖动测试结束后 | 单击标签栏最右的菜单按钮 | 按从上到下的顺序显示下表菜单。 | `ai:panel/Adobe Artboard Palette` |
| AI-ARTBOARDS-005 | 展开 | 右击标签栏，选折叠为图标 | 39.33 × 55.33。仅剩一个画板图标，中心约 (20,38)，不显示名称。 | `ai:panel/Adobe Artboard Palette` |
| AI-ARTBOARDS-006 | 折叠 | 单击顶条双箭头 | 面板重新展开。 | `ai:panel/Adobe Artboard Palette` |

子控件没有单独的清单 ID，操作关联所在面板。

## 外观

| 状态 | 外框宽 × 高 | 本机截图名 | 字段文字高度 |
|---|---|---|---|
| 平常 | 242 × 233.33 | artboards.png | 没读到 |
| 向内拖后 | 232 × 161.33 | artboards-min.png | 没读到 |
| 向外拖后 | 413.33 × 280.67 | artboards-wide.png | 没读到 |
| 折叠 | 39.33 × 55.33 | artboards-fold.png | 没读到 |

外框记作 W × H。控件位置按左、上、宽、高排列。只测到文字或图案的地方，尺寸指可见内容。

- 本次先关掉同组的图层标签。顶条约 12.67 高，标签区高约 28.67。文字 (10.67,20.67,24,10.67)，菜单 (W−17.33,23.33,10.67,7.33)。
- 列表 (6,46,W−12,H−84)。首行高约 20，行下双线 y=66、66.67，颜色依次为 #383838、#3E3E3E。列界线在 x=47、73、W−38。
- 编号 1 从 (12.67,52.67) 开始，画板名称从 (79.33,52.67) 开始，文字高约 11.33。右侧画板图案 (W−31.33,49.33,14.67,12)。拖宽后名称列加宽，编号列不动。
- 左下重新排列图案 (12,H−28.67,14,16)。右下依次为上移、下移、新建和删除，中心距右约 112.67、86.67、59.67、34.67，高约 11.33，中心 y=H−19.67。只有新建是亮色。

实测常见界面色为 #323232、#262626、#383838、#191919、#3E3E3E、#212121。原生字段字号用字体高度表示。自绘标签的确切字号没看清。

## 面板菜单

004 在浮窗拉宽后记录。007 是另一张侧边菜单。复制、重命名、画板选项的灰显有差别。后文另用行底颜色和活动画板编号记录当时的选择。

同一行内按从上到下排列。每换一行，界面都有分隔线。

- 新建画板、复制画板（灰）、删除画板（灰）、重命名（灰）
- 删除空画板
- 转换为画板（灰）、画板选项...（灰）
- 重新排列...（灰）

## 弹出菜单实测

单画板 RGB，1200 × 720 pt，画布 47.06%，未选图稿。侧边展开面板外框 242 × 224。按系统 150% 实测值除以 1.5，以下单位均为 100% 下的 px。点击位置和菜单起点相对侧边展开面板左上角。行矩形相对各自菜单，依次为左、上、宽、高。

系统菜单字体 Microsoft YaHei UI，Windows 在 144 dpi 下返回高度 18 物理 px，折合 12 px，字重 400。底色 #F9F9F9，主字 #000000，灰字 #9F9F9F，分隔线 #D7D7D7，外边 #E5E5E5。 英文为对照译名。带括号的字母记在助记键列，未按键。JSON 的 visible 另给文字、标记与分隔线的可见边界。

| 编号 | 起始状态 | 操作 | 结果 | 清单 ID |
|---|---|---|---|---|
| AI-ARTBOARDS-007 | 画板，未选图稿 | 单击菜单按钮 (230, 17.33) | 155.33 × 212.67，8 项。3 项灰显，0 项勾选。 | `ai:panel/Adobe Artboard Palette`、`ai:menu/Adobe Artboard Palette` |
| AI-ARTBOARDS-008 | 画板为活动标签，已收起菜单 | 右击当前标签 (132.67, 17.33) | 185.33 × 128，5 项。0 项灰显，1 项勾选。 | `ai:panel/Adobe Artboard Palette`、`ai:menu/Adobe Artboard Palette` |

### 面板菜单 / Panel Menu

本机 artboards-panel-menu.png。起点 (66, 10.67)，宽高 155.33 × 212.67。

| 行 | 中文 | 英文 | 状态 | 助记键 | 左、上、宽、高 |
|---|---|---|---|---|---|
| 1 | 新建画板 | New Artboard | 可用 | N | 2, 2, 151.33, 23.33 |
| 2 | 复制画板 | Duplicate Artboards | 可用 | — | 2, 25.33, 151.33, 23.33 |
| 3 | 删除画板 | Delete Artboards | 灰显 | — | 2, 48.67, 151.33, 23.33 |
| 4 | 重命名 | Rename | 可用 | — | 2, 72, 151.33, 23.33 |
| 5 | — | — | 分隔线 | — | 2, 95.33, 151.33, 7.33 |
| 6 | 删除空画板 | Delete Empty Artboards | 可用 | — | 2, 102.67, 151.33, 23.33 |
| 7 | — | — | 分隔线 | — | 2, 126, 151.33, 7.33 |
| 8 | 转换为画板 | Convert to Artboards | 灰显 | — | 2, 133.33, 151.33, 23.33 |
| 9 | 画板选项... | Artboard Options... | 可用 | — | 2, 156.67, 151.33, 23.33 |
| 10 | — | — | 分隔线 | — | 2, 180, 151.33, 7.33 |
| 11 | 重新排列... | Rearrange... | 灰显 | — | 2, 187.33, 151.33, 23.33 |

### 标签右键菜单 / Tab Menu

本机 artboards-tab-menu.png。起点 (132.67, 17.33)，宽高 185.33 × 128。

| 行 | 中文 | 英文 | 状态 | 助记键 | 左、上、宽、高 |
|---|---|---|---|---|---|
| 1 | 关闭 | Close | 可用 | — | 2, 2, 181.33, 23.33 |
| 2 | 关闭选项卡组 | Close Tab Group | 可用 | — | 2, 25.33, 181.33, 23.33 |
| 3 | — | — | 分隔线 | — | 2, 48.67, 181.33, 7.33 |
| 4 | 自动折叠图标面板 | Auto-Collapse Iconic Panels | 可用 | — | 2, 56, 181.33, 23.33 |
| 5 | 自动显示隐藏面板 | Auto-Show Hidden Panels | 可用、勾选 | — | 2, 79.33, 181.33, 23.33 |
| 6 | 用户界面首选项... | User Interface Preferences... | 可用 | — | 2, 102.67, 181.33, 23.33 |

## 列表选择与视图中心

仍用 1200 × 720 pt 的 RGB 测试文档，未选图稿。点右侧画板标签，面板 272 × 501.33。坐标相对面板左上角，均为系统 100% 的 px，已把 150% 的实测值除以 1.5。行底蓝色 #374E63、普通行 #323232。底栏上移、下移、新建和删除图案的最亮灰度为 #B6B6B6，常见灰显为 #565656。上移或下移后刚变灰的箭头读到 #686868。

画板位置和视图中心以原始画板左上角为原点，向右、向下为正，单位 pt。画布开始显示 47.06%，脚本缩放系数为 1。双击后的百分比按[选择工具的校准](selection.md)用系数除以 2.125 换算。操作均在面板内，图稿位置不参与点击坐标的折算。

| 编号 | 起始状态 | 操作 | 结果 | 本机截图 | 清单 ID |
|---|---|---|---|---|---|
| AI-ARTBOARDS-009 | 单画板，刚从图层标签切过来 | 点画板标签 (133.33, 17.33) | 活动画板为 1，列表没有蓝底行。底栏右侧只亮新建。 | artboards-selection-first.png | `ai:panel/Adobe Artboard Palette`、`ai:menu/Adobe Artboard Palette` |
| AI-ARTBOARDS-010 | 画板 1 活动，列表没有蓝底行 | 点第一行编号区 (25.33, 48) | 第一行出现蓝底，底栏右侧仍然只亮新建。 | artboards-selection-row-one.png | `ai:panel/Adobe Artboard Palette`、`ai:menu/Adobe Artboard Palette` |
| AI-ARTBOARDS-011 | 只有一块画板，第一行为蓝底 | 点面板菜单 (260, 17.33) | 共 8 项。删除画板、转换为画板、重新排列...灰显，其余可用。 | artboards-selection-row-one-menu.png | `ai:panel/Adobe Artboard Palette`、`ai:menu/Adobe Artboard Palette` |
| AI-ARTBOARDS-012 | 第一行蓝底 | 点底栏新建 (212, 482) | 在右侧新建画板 2，左上 (1220, 0)，宽高 1200 × 720。视图中心移至 (1820, 360)。第二行为蓝底，上移、删除亮起。还原新建画板。 | artboards-selection-new-two.png | `ai:panel/Adobe Artboard Palette`、`ai:menu/Adobe Artboard Palette` |
| AI-ARTBOARDS-013 | 第二行蓝底 | 点面板菜单 (260, 17.33) | 共 8 项。转换为画板灰显，其余可用。 | artboards-selection-new-two-menu.png | `ai:panel/Adobe Artboard Palette`、`ai:menu/Adobe Artboard Palette` |
| AI-ARTBOARDS-014 | 第二行蓝底 | 再点新建 (212, 482) | 画板 3 左上 (2440, 0)，视图中心移至 (3040, 360)。三块尺寸相同，左右相邻间隔 20 pt。第三行蓝底。还原新建画板。 | artboards-selection-new-third.png | `ai:panel/Adobe Artboard Palette`、`ai:menu/Adobe Artboard Palette` |
| AI-ARTBOARDS-015 | 第三行蓝底 | 单击第一行编号区 (25.33, 48) | 只有第一行蓝底。活动画板变为 1，视图仍在第三块中心。上移灰显，下移可用。 | artboards-selection-back-first.png | `ai:panel/Adobe Artboard Palette`、`ai:menu/Adobe Artboard Palette` |
| AI-ARTBOARDS-016 | 第一行蓝底 | Ctrl+点第三行编号区 (25.33, 90) | 第一、三行为蓝底，活动画板为 3。上下移动都变灰，删除仍亮。 | artboards-selection-ctrl-third.png | `ai:panel/Adobe Artboard Palette`、`ai:menu/Adobe Artboard Palette` |
| AI-ARTBOARDS-017 | 第一和第三行蓝底 | 点面板菜单 (260, 17.33) | 共 8 项。转换为画板灰显，其余可用。 | artboards-selection-ctrl-third-menu.png | `ai:panel/Adobe Artboard Palette`、`ai:menu/Adobe Artboard Palette` |
| AI-ARTBOARDS-018 | 第一、三行蓝底 | Shift+点第二行编号区 (25.33, 69.33) | 三行都为蓝底，活动画板为 2。上下移动与删除均灰显。 | artboards-selection-shift-second.png | `ai:panel/Adobe Artboard Palette`、`ai:menu/Adobe Artboard Palette` |
| AI-ARTBOARDS-019 | 三行均为蓝底 | 单击第二行编号区 (25.33, 69.33) | 只留第二行蓝底，四个按钮全亮。视图中心仍是 (3040, 360)。 | artboards-selection-single-two.png | `ai:panel/Adobe Artboard Palette`、`ai:menu/Adobe Artboard Palette` |
| AI-ARTBOARDS-020 | 第二行蓝底，视图在第三块中心 | 双击第一行编号区，两击间隔约 70 ms (25.33, 48) | 第一行蓝底，活动画板为 1。视图中心回到 (600, 360)，缩放系数变为 1.89，折合约 88.94%。 | artboards-selection-double-first.png | `ai:panel/Adobe Artboard Palette`、`ai:menu/Adobe Artboard Palette` |

## 排序、删除和新建后的视图

编号列会随排序改变。下表用名称末尾的数字标识画板。例如 2、1、3 表示名称依次为画板 2、画板 1、画板 3。画板 1 有图稿，另外两块为空。以下操作的画布缩放系数保持 1.89。

| 编号 | 起始状态 | 操作 | 结果 | 本机截图 | 清单 ID |
|---|---|---|---|---|---|
| AI-ARTBOARDS-021 | 次序 1、2、3，视图在画板 1 中心 | 单击第二行编号区 (25.33, 68.67) | 画板 2 为活动画板，只有第二行蓝底。视图中心保持 (600, 360)。 | artboards-selection-for-up.png | `ai:panel/Adobe Artboard Palette`、`ai:menu/Adobe Artboard Palette` |
| AI-ARTBOARDS-022 | 单选画板 2 | 单击底栏上移 (159.33, 482) | 次序变成 2、1、3。画板 2 为第一行，左上仍是 (1220, 0)。还原重新计数画板。 | artboards-selection-move-up.png | `ai:panel/Adobe Artboard Palette`、`ai:menu/Adobe Artboard Palette` |
| AI-ARTBOARDS-023 | 上移后 | 按 Ctrl+Z 一次 | 恢复 1、2、3，第二行蓝底，画板 2 活动。编辑菜单为重做重新计数画板。 | artboards-selection-move-up-undo.png | `ai:panel/Adobe Artboard Palette`、`ai:menu/Adobe Artboard Palette`、`ai:menu/undo` |
| AI-ARTBOARDS-024 | 次序 1、2、3，视图在画板 1 中心 | 单击第二行编号区 (25.33, 68.67) | 画板 2 为活动画板，只有第二行蓝底。视图中心保持 (600, 360)。 | artboards-selection-for-down.png | `ai:panel/Adobe Artboard Palette`、`ai:menu/Adobe Artboard Palette` |
| AI-ARTBOARDS-025 | 单选画板 2 | 单击底栏下移 (185.33, 482) | 次序变成 1、3、2。画板 2 为第三行，左上仍是 (1220, 0)。还原重新计数画板。 | artboards-selection-move-down.png | `ai:panel/Adobe Artboard Palette`、`ai:menu/Adobe Artboard Palette` |
| AI-ARTBOARDS-026 | 下移后 | 按 Ctrl+Z 一次 | 恢复 1、2、3，第二行蓝底，画板 2 活动。编辑菜单为重做重新计数画板。 | artboards-selection-move-down-undo.png | `ai:panel/Adobe Artboard Palette`、`ai:menu/Adobe Artboard Palette`、`ai:menu/undo` |
| AI-ARTBOARDS-027 | 次序 1、2、3，视图在画板 1 中心 | 单击第二行编号区 (25.33, 68.67) | 画板 2 为活动画板，只有第二行蓝底。视图中心保持 (600, 360)。 | artboards-selection-for-delete.png | `ai:panel/Adobe Artboard Palette`、`ai:menu/Adobe Artboard Palette` |
| AI-ARTBOARDS-028 | 单选画板 2 | 单击底栏删除 (237.33, 482) | 剩下 1、3。画板 1 活动。原画板 3 的位置仍是 (2440, 0)。还原删除画板。 | artboards-selection-delete-two.png | `ai:panel/Adobe Artboard Palette`、`ai:menu/Adobe Artboard Palette` |
| AI-ARTBOARDS-029 | 删除后 | 按 Ctrl+Z 一次 | 恢复 1、2、3，第二行蓝底，画板 2 活动。编辑菜单为重做删除画板。 | artboards-selection-delete-two-undo.png | `ai:panel/Adobe Artboard Palette`、`ai:menu/Adobe Artboard Palette`、`ai:menu/undo` |
| AI-ARTBOARDS-030 | 刚撤销删除画板 | 点第一行编号区 (25.33, 48) | 第一行蓝底。 | artboards-selection-first-before-insert.png | `ai:panel/Adobe Artboard Palette`、`ai:menu/Adobe Artboard Palette` |
| AI-ARTBOARDS-031 | 单选画板 1 | 点新建 (212, 482) | 列表变成 1、4、2、3。画板 4 在第二行，左上 (3660, 0)，位于画布最右。视图中心变成 (4260, 360)。还原新建画板。 | artboards-selection-insert.png | `ai:panel/Adobe Artboard Palette`、`ai:menu/Adobe Artboard Palette` |
| AI-ARTBOARDS-032 | 已插入画板 4 | 按 Ctrl+Z 一次 | 只剩 1、2、3，画板 1 活动。视图中心仍为 (4260, 360)。编辑菜单为重做新建画板。 | artboards-selection-insert-undo.png | `ai:panel/Adobe Artboard Palette`、`ai:menu/Adobe Artboard Palette`、`ai:menu/undo` |
| AI-ARTBOARDS-033 | 视图在已移除的画板 4 的中心 | 单击第二行编号区 (25.33, 68.67) | 画板 2 活动。视图仍未移回。 | artboards-selection-two-again.png | `ai:panel/Adobe Artboard Palette`、`ai:menu/Adobe Artboard Palette` |
| AI-ARTBOARDS-034 | 第二行蓝底 | 右击第二行编号区 (23.33, 68.67) | 没有读到原生弹出菜单。高亮、活动画板和视图中心均未变。 | artboards-selection-two-right.png | `ai:panel/Adobe Artboard Palette`、`ai:menu/Adobe Artboard Palette` |

## 拖动编号列

仍为 1、2、3 的次序。开始时视图停在 (4260, 360)。

| 编号 | 起始状态 | 操作 | 结果 | 本机截图 | 清单 ID |
|---|---|---|---|---|---|
| AI-ARTBOARDS-035 | 第二行蓝底 | 单击第三行编号区 (23.33, 90) | 第三行蓝底，活动画板变成 3。视图不动。 | artboards-selection-drag-start.png | `ai:panel/Adobe Artboard Palette`、`ai:menu/Adobe Artboard Palette` |
| AI-ARTBOARDS-036 | 第三行蓝底 | 按住左键拖到 (25.33, 39.33)，向上 49.33，起点 (25.33, 88.67) | 次序变为 3、1、2。画板 3 移到第一行，仍在 (2440, 0)。还原重新计数画板。 | artboards-selection-drag.png | `ai:panel/Adobe Artboard Palette`、`ai:menu/Adobe Artboard Palette` |
| AI-ARTBOARDS-037 | 画板 3 位于第一行 | 按 Ctrl+Z 一次 | 恢复 1、2、3，第三行蓝底，视图中心不变。编辑菜单为重做重新计数画板。 | artboards-selection-drag-undo.png | `ai:panel/Adobe Artboard Palette`、`ai:menu/Adobe Artboard Palette`、`ai:menu/undo` |
| AI-ARTBOARDS-038 | 第三行蓝底 | 双击第一行编号区 (25.33, 48) | 画板 1 活动。视图中心变为 (600, 360)，缩放系数仍为 1.89。 | artboards-selection-back-to-art.png | `ai:panel/Adobe Artboard Palette`、`ai:menu/Adobe Artboard Palette` |

上移、下移、拖动都改了列表编号。这三次操作前后，逐块检查名称与画板矩形，画布位置和尺寸均相同。新建时检查到了两个独立的次序。新行跟在当前行后面，画布上的新画板放在已有三块的右边。
