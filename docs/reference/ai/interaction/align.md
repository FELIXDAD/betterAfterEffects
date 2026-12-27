# 对齐（Align）

Illustrator 2026 30.1.0（136R） · Windows 11 专业版 26200 x64 · 简体中文 · 3840 × 2160，150% · 2026-12-27

67 条实测。已测选区、关键对象、显示与隐藏选项、六种对齐与六种分布、自动与指定间距、单选对齐画板和一步撤销。间距输入上下限和使用预览边界的影响还没测。

实机截图量可见边界，原生编辑区按窗口矩形读数。坐标原点在浮窗左上，排除阴影。系统缩放从 150% 换算到 100%，所有尺寸、位置和拖量均为 px，按实测除以 1.5。画布缩放不参与换算。 [结构化数据](align.json) 另列各状态的原生输入区、横边线和可见内容分组。

## 复测

| 编号 | 起始状态 | 操作 | 结果 | 清单 ID |
|---|---|---|---|---|
| AI-ALIGN-001 | 单画板 RGB，1200 × 720 pt。画布 47.06%，未选图稿。 | 显示「对齐」面板 | 241.33 × 215.33。分布间距一栏可见，面板菜单首项仍是显示选项。 | `ai:panel/AdobeAlignObjects2`、`ai:menu/AdobeAlignObjects2` |
| AI-ALIGN-002 | 平常 | 从右下角向内拖动 (-170, -164) | 241.33 × 215.33。外框不变。指针仍是箭头。 | `ai:panel/AdobeAlignObjects2` |
| AI-ALIGN-003 | 向内拖后 | 从右下角向外拖动 (181.33, 104.67) | 241.33 × 215.33。外框不变。指针仍是箭头。 | `ai:panel/AdobeAlignObjects2` |
| AI-ALIGN-004 | 向外拖动测试结束后 | 单击标签栏最右的菜单按钮 | 按从上到下的顺序显示下表菜单。 | `ai:panel/AdobeAlignObjects2` |
| AI-ALIGN-005 | 展开 | 右击标签栏，选折叠为图标 | 116 × 111.33。组内从上到下为变换、对齐、路径查找器。三行图标中心约 x=21，y=38、66、94，图标约 15 × 15。名称从 x=38 起，字高约 11。 | `ai:panel/AdobeAlignObjects2` |
| AI-ALIGN-006 | 折叠 | 单击顶条双箭头 | 面板重新展开。 | `ai:panel/AdobeAlignObjects2` |

子控件没有单独的清单 ID，操作关联所在面板。

## 外观

| 状态 | 外框宽 × 高 | 本机截图名 | 字段文字高度 |
|---|---|---|---|
| 平常 | 241.33 × 215.33 | align.png | 12 |
| 向内拖后 | 241.33 × 215.33 | align-min.png | 12 |
| 向外拖后 | 241.33 × 215.33 | align-wide.png | 12 |
| 折叠 | 116 × 111.33 | align-fold.png | 没读到 |

外框记作 W × H。控件位置按左、上、宽、高排列。只测到文字或图案的地方，尺寸指可见内容。

- 标签从左到右为变换、对齐、路径查找器。活动标签文字约 (60,20.67,24,10.67)，菜单 (224,23.33,10.67,7.33)。标题区下沿 y=40.67。
- 对齐对象标题左 6、顶约 48.67，字高约 11.33。左、中、右对齐三按钮中心 x≈18、54.67、91.33，上、中、下对齐中心 x≈150、186、222，中心 y≈79.33。图案约 18 × 18。
- 分隔线 y≈98、156，左右各留约 5.33。分布对象标题顶 106.67。上、中、下分布在左，左、中、右分布在右，中心 x 与上排基本相同，y≈137.33。
- 底部从 y≈162 至 209 由 x≈135 的竖线分栏。分布间距下先竖直再水平，图案中心 (18.67,195.33)、(48,195.33)。数值框约 (67.33,184,57.33,21.33)，含上下步进箭头，0 pt 灰显。
- 右栏对齐目标由画板、所选对象、关键对象三个图案表示，中心 x≈158、191、221，y≈195.33。三项均无深色选中底。

实测常见界面色为 #323232、#262626、#B6B6B6、#393939、#191919、#747474。原生字段字号用字体高度表示。自绘标签的确切字号没看清。

原生编辑区字体为宋体。

平常状态的原生编辑区按从上到下、从左到右排列。

(88, 187.33, 33.33, 14.67)。

## 面板菜单

同一行内按从上到下排列。每换一行，界面都有分隔线。

- 显示选项
- 取消关键对象（灰）、使用预览边界
- 对齐字形边界 ▸

## 弹出菜单实测

单画板 RGB，1200 × 720 pt，画布 47.06%，未选图稿。浮窗外框 241.33 × 215.33。按系统 150% 实测值除以 1.5，以下单位均为 100% 下的 px。点击位置和菜单起点相对浮窗左上角。行矩形相对各自菜单，依次为左、上、宽、高。

系统菜单字体 Microsoft YaHei UI，Windows 在 144 dpi 下返回高度 18 物理 px，折合 12 px，字重 400。底色 #F9F9F9，主字 #000000，灰字 #9F9F9F，分隔线 #D7D7D7，外边 #E5E5E5。 英文为对照译名。带括号的字母记在助记键列，未按键。JSON 的 visible 另给文字、标记与分隔线的可见边界。

| 编号 | 起始状态 | 操作 | 结果 | 清单 ID |
|---|---|---|---|---|
| AI-ALIGN-007 | 对齐，未选图稿 | 单击菜单按钮 (229.33, 27.33) | 178 × 112，4 项。1 项灰显，0 项勾选。 | `ai:panel/AdobeAlignObjects2`、`ai:menu/AdobeAlignObjects2` |
| AI-ALIGN-008 | 面板菜单打开 | 在菜单内移至「对齐字形边界」 (164, 98) | 137.33 × 50.67，2 项。0 项灰显，0 项勾选。 | `ai:panel/AdobeAlignObjects2`、`ai:menu/AdobeAlignObjects2` |
| AI-ALIGN-009 | 对齐为活动标签，已收起菜单 | 右击当前标签 (69.33, 28) | 185.33 × 174.67，7 项。0 项灰显，1 项勾选。 | `ai:panel/AdobeAlignObjects2`、`ai:menu/AdobeAlignObjects2` |

### 面板菜单 / Panel Menu

本机 align-panel-menu.png。起点 (238.67, 20)，宽高 178 × 112。

| 行 | 中文 | 英文 | 状态 | 助记键 | 左、上、宽、高 |
|---|---|---|---|---|---|
| 1 | 显示选项 | Show Options | 可用 | O | 2, 2, 174, 23.33 |
| 2 | — | — | 分隔线 | — | 2, 25.33, 174, 7.33 |
| 3 | 取消关键对象 | Cancel Key Object | 灰显 | — | 2, 32.67, 174, 23.33 |
| 4 | 使用预览边界 | Use Preview Bounds | 可用 | U | 2, 56, 174, 23.33 |
| 5 | — | — | 分隔线 | — | 2, 79.33, 174, 7.33 |
| 6 | 对齐字形边界 | Align to Glyph Bounds | 可用、子菜单 | — | 2, 86.67, 174, 23.33 |

### 对齐字形边界 / Align to Glyph Bounds

本机 align-panel-menu-06.png。起点 (412.67, 104.67)，宽高 137.33 × 50.67。

| 行 | 中文 | 英文 | 状态 | 助记键 | 左、上、宽、高 |
|---|---|---|---|---|---|
| 1 | 点文本 | Point Type | 可用 | — | 2, 2, 133.33, 23.33 |
| 2 | 区域文本 | Area Type | 可用 | — | 2, 25.33, 133.33, 23.33 |

### 标签右键菜单 / Tab Menu

本机 align-tab-menu.png。起点 (69.33, 28)，宽高 185.33 × 174.67。

| 行 | 中文 | 英文 | 状态 | 助记键 | 左、上、宽、高 |
|---|---|---|---|---|---|
| 1 | 关闭 | Close | 可用 | — | 2, 2, 181.33, 23.33 |
| 2 | 关闭选项卡组 | Close Tab Group | 可用 | — | 2, 25.33, 181.33, 23.33 |
| 3 | 最小化 | Minimize | 可用 | — | 2, 48.67, 181.33, 23.33 |
| 4 | — | — | 分隔线 | — | 2, 72, 181.33, 7.33 |
| 5 | 折叠为图标 | Collapse to Icons | 可用 | — | 2, 79.33, 181.33, 23.33 |
| 6 | 自动折叠图标面板 | Auto-Collapse Iconic Panels | 可用 | — | 2, 102.67, 181.33, 23.33 |
| 7 | 自动显示隐藏面板 | Auto-Show Hidden Panels | 可用、勾选 | — | 2, 126, 181.33, 23.33 |
| 8 | 用户界面首选项... | User Interface Preferences... | 可用 | — | 2, 149.33, 181.33, 23.33 |

## 选区、关键对象和对齐依据

单画板 RGB，1200 × 720 pt。用脚本选择[测试路径](selection.md)，用鼠标切换对齐依据。浮窗 241.33 × 215.33，面板点从左上角算，系统 150% 除以 1.5 换算成 100% 的 px。画布显示 47.06%，点 A 和 B 的位置用画板左上角为原点，均用物理 px。保持系统缩放，折算到画布 100% 时乘 2.125。仅把系统缩放折算到 100% 时，A、B 的点击位置为 (156.67, 120)、(350, 120)。

| 编号 | 起始状态 | 操作 | 结果 | 本机截图 | 清单 ID |
|---|---|---|---|---|---|
| AI-ALIGN-010 | 选择工具 | 取消选择 | 右下三钮都无深底。分布间距 0 pt 灰显。 | align-selection-empty.png | `ai:panel/AdobeAlignObjects2`、`ai:menu/AdobeAlignObjects2` |
| AI-ALIGN-011 | 选择工具 | 单选 A | 对齐画板为深底。分布间距 0 pt 灰显。 | align-selection-single.png | `ai:panel/AdobeAlignObjects2`、`ai:menu/AdobeAlignObjects2` |
| AI-ALIGN-012 | 选择工具 | 选 A+B | 对齐所选对象为深底。分布间距 0 pt 灰显。 | align-selection-pair.png | `ai:panel/AdobeAlignObjects2`、`ai:menu/AdobeAlignObjects2` |
| AI-ALIGN-013 | 选择工具 | 选 A+B+C | 对齐所选对象为深底。分布间距 0 pt 灰显。 | align-selection-three.png | `ai:panel/AdobeAlignObjects2`、`ai:menu/AdobeAlignObjects2` |
| AI-ALIGN-014 | 选择工具 | 选外层组 | 对齐画板为深底。分布间距 0 pt 灰显。 | align-selection-group.png | `ai:panel/AdobeAlignObjects2`、`ai:menu/AdobeAlignObjects2` |
| AI-ALIGN-015 | 已选 A+B | 点 A 内部 (235, 180)，画布 100% 对应 (499.375, 382.5) | 对齐关键对象为深底。分布间距 0 pt 亮起。选区数仍为 2。 | align-selection-a-key.png | `ai:panel/AdobeAlignObjects2`、`ai:menu/AdobeAlignObjects2` |
| AI-ALIGN-016 | 刚点过 A | 点 B 内部 (525, 180)，画布 100% 对应 (1115.625, 382.5) | 对齐关键对象为深底。分布间距 0 pt 亮起。选区数仍为 2。 | align-selection-b-key.png | `ai:panel/AdobeAlignObjects2`、`ai:menu/AdobeAlignObjects2` |
| AI-ALIGN-017 | 刚点过 B | 点 B 内部 (525, 180)，画布 100% 对应 (1115.625, 382.5) | 对齐所选对象为深底。分布间距 0 pt 灰显。选区数仍为 2。 | align-selection-b-again.png | `ai:panel/AdobeAlignObjects2`、`ai:menu/AdobeAlignObjects2` |
| AI-ALIGN-018 | 已选 A+B | 点右下对齐关键对象 (221.33, 195.33) | 对齐关键对象为深底。分布间距 0 pt 亮起。选区数仍为 2。 | align-selection-click-key.png | `ai:panel/AdobeAlignObjects2`、`ai:menu/AdobeAlignObjects2` |
| AI-ALIGN-019 | 已选 A+B | 点右下对齐画板 (159.33, 195.33) | 对齐画板为深底。分布间距 0 pt 灰显。选区数仍为 2。 | align-selection-click-board.png | `ai:panel/AdobeAlignObjects2`、`ai:menu/AdobeAlignObjects2` |
| AI-ALIGN-020 | 已选 A+B | 点右下对齐所选对象 (190.67, 195.33) | 对齐所选对象为深底。分布间距 0 pt 灰显。选区数仍为 2。 | align-selection-click-pair.png | `ai:panel/AdobeAlignObjects2`、`ai:menu/AdobeAlignObjects2` |
| AI-ALIGN-021 | 单选 A | 点面板菜单 (229.33, 27.33) | 178 × 112。条目、勾选和灰显均与未选时相同。 | align-selection-single-menu.png | `ai:panel/AdobeAlignObjects2`、`ai:menu/AdobeAlignObjects2` |
| AI-ALIGN-022 | 选 A+B | 点面板菜单 (229.33, 27.33) | 178 × 112。条目、勾选和灰显均与未选时相同。 | align-selection-pair-menu.png | `ai:panel/AdobeAlignObjects2`、`ai:menu/AdobeAlignObjects2` |
| AI-ALIGN-023 | 复选后点 A | 点面板菜单 (229.33, 27.33) | 178 × 112。相对未选状态，取消关键对象可用。 | align-selection-a-key-menu.png | `ai:panel/AdobeAlignObjects2`、`ai:menu/AdobeAlignObjects2` |
| AI-ALIGN-024 | 复选后改点 B | 点面板菜单 (229.33, 27.33) | 178 × 112。相对未选状态，取消关键对象可用。 | align-selection-b-key-menu.png | `ai:panel/AdobeAlignObjects2`、`ai:menu/AdobeAlignObjects2` |
| AI-ALIGN-025 | 复选后点右下关键对象 | 点面板菜单 (229.33, 27.33) | 178 × 112。相对未选状态，取消关键对象可用。 | align-selection-click-key-menu.png | `ai:panel/AdobeAlignObjects2`、`ai:menu/AdobeAlignObjects2` |

- 三只对齐依据按钮从左到右为对齐画板 / Align to Artboard、对齐所选对象 / Align to Selection、对齐关键对象 / Align to Key Object。活动底色 #1F1F1F，其余位置 #323232。分布间距 / Distribute Spacing 未激活时为灰底 #393939，文字很暗。原生编辑框在灰显和亮起时均报告启用。这里只记录可见状态。
- 在 A+B 选区内依次点 A、B、B 后，编辑菜单的还原和重做两行与点击前一致。间距框颜色从亮回到暗。关键对象模式下，取消关键对象菜单从灰色变为可用。各面板菜单的文字、状态和位置按各自截图另列在 JSON。

### 显示和隐藏选项

首先选中 A+B 打开面板菜单。三个步骤连续进行。菜单显示、几何大小和当前可见内容分别记录。

| 编号 | 起始状态 | 操作 | 结果 | 本机截图 | 清单 ID |
|---|---|---|---|---|---|
| AI-ALIGN-026 | 初开，已有第三排，选 A+B | 打开面板菜单，点首项显示选项 | 尺寸仍为 241.33 × 215.33。与初始复选截图逐像素相同。 | align-selection-options1.png | `ai:panel/AdobeAlignObjects2`、`ai:menu/AdobeAlignObjects2` |
| AI-ALIGN-027 | 执行显示选项后 | 点面板菜单 (229.33, 27.33) | 178 × 112。相对未选状态，显示选项改为隐藏选项。 | align-selection-options1-menu.png | `ai:panel/AdobeAlignObjects2`、`ai:menu/AdobeAlignObjects2` |
| AI-ALIGN-028 | 刚执行显示选项 | 打开面板菜单，点首项隐藏选项 | 高度降至 157.33。分布间距和三只对齐依据按钮整排消失。 | align-selection-options2.png | `ai:panel/AdobeAlignObjects2`、`ai:menu/AdobeAlignObjects2` |
| AI-ALIGN-029 | 执行隐藏选项后 | 点面板菜单 (229.33, 27.33) | 178 × 112。条目、勾选和灰显均与未选时相同。 | align-selection-options2-menu.png | `ai:panel/AdobeAlignObjects2`、`ai:menu/AdobeAlignObjects2` |
| AI-ALIGN-030 | 第三排隐藏 | 打开面板菜单，点首项显示选项 | 恢复到 241.33 × 215.33，显示第三排，间距为 0 pt。 | align-selection-options3.png | `ai:panel/AdobeAlignObjects2`、`ai:menu/AdobeAlignObjects2` |
| AI-ALIGN-031 | 执行显示选项后 | 点面板菜单 (229.33, 27.33) | 178 × 112。相对未选状态，显示选项改为隐藏选项。 | align-selection-options3-menu.png | `ai:panel/AdobeAlignObjects2`、`ai:menu/AdobeAlignObjects2` |

从完整状态收起第三排后，实测高度差为 87 物理 px，即 58 px。从折叠内容恢复后，间距编辑区从 (88, 188, 33.33, 14.67) 变成 (88, 187.33, 33.33, 14.67)，外框大小不变。这个 1 物理 px 的位置差同样出现在菜单起点。

## 对齐、分布和间距

每条先恢复 A (180, 140, 160, 100)、B (480, 140, 100, 140)、C (710, 140, 160, 100)、D (180, 390, 160, 100)。单位 pt，按画板左、上、宽、高排列。先清空选区，再选指定对象，保持使用预览边界未勾。面板截图记录点击后的按钮状态，路径坐标由脚本回读。结果逐个列左和上，尺寸和未选中的路径均未改变。位置改变时读编辑菜单后按 Ctrl+Z 一次，并核对四条路径。

| 编号 | 起始状态 | 操作 | 结果 | 本机截图 | 清单 ID |
|---|---|---|---|---|---|
| AI-ALIGN-032 | 选 A+B+D | 点水平左对齐 (18, 79.33) | A(180, 140)、B(180, 140)、D(180, 390)。还原对齐。一次撤销恢复。 | align-selection-align-abd1.png | `ai:panel/AdobeAlignObjects2`、`ai:menu/AdobeAlignObjects2`、`ai:menu/Horizontal Align Left`、`ai:menu/undo` |
| AI-ALIGN-033 | 选 A+B+D | 点水平居中对齐 (54.67, 79.33) | A(270, 140)、B(300, 140)、D(270, 390)。还原对齐。一次撤销恢复。 | align-selection-align-abd2.png | `ai:panel/AdobeAlignObjects2`、`ai:menu/AdobeAlignObjects2`、`ai:menu/Horizontal Align Center`、`ai:menu/undo` |
| AI-ALIGN-034 | 选 A+B+D | 点水平右对齐 (91.33, 79.33) | A(420, 140)、B(480, 140)、D(420, 390)。还原对齐。一次撤销恢复。 | align-selection-align-abd3.png | `ai:panel/AdobeAlignObjects2`、`ai:menu/AdobeAlignObjects2`、`ai:menu/Horizontal Align Right`、`ai:menu/undo` |
| AI-ALIGN-035 | 选 A+B+D | 点垂直顶对齐 (150, 79.33) | A(180, 140)、B(480, 140)、D(180, 140)。还原对齐。一次撤销恢复。 | align-selection-align-abd4.png | `ai:panel/AdobeAlignObjects2`、`ai:menu/AdobeAlignObjects2`、`ai:menu/Vertical Align Top`、`ai:menu/undo` |
| AI-ALIGN-036 | 选 A+B+D | 点垂直居中对齐 (187.33, 79.33) | A(180, 230)、B(480, 210)、D(180, 230)。还原对齐。一次撤销恢复。 | align-selection-align-abd5.png | `ai:panel/AdobeAlignObjects2`、`ai:menu/AdobeAlignObjects2`、`ai:menu/Vertical Align Center`、`ai:menu/undo` |
| AI-ALIGN-037 | 选 A+B+D | 点垂直底对齐 (222.67, 79.33) | A(180, 390)、B(480, 350)、D(180, 390)。还原对齐。一次撤销恢复。 | align-selection-align-abd6.png | `ai:panel/AdobeAlignObjects2`、`ai:menu/AdobeAlignObjects2`、`ai:menu/Vertical Align Bottom`、`ai:menu/undo` |
| AI-ALIGN-038 | 选 A+B | 点水平左对齐 (18, 79.33) | A(180, 140)、B(180, 140)。还原对齐。一次撤销恢复。 | align-selection-align-ab1.png | `ai:panel/AdobeAlignObjects2`、`ai:menu/AdobeAlignObjects2`、`ai:menu/Horizontal Align Left`、`ai:menu/undo` |
| AI-ALIGN-039 | 选 A+B | 点水平居中对齐 (54.67, 79.33) | A(315, 140)、B(345, 140)。还原对齐。一次撤销恢复。 | align-selection-align-ab2.png | `ai:panel/AdobeAlignObjects2`、`ai:menu/AdobeAlignObjects2`、`ai:menu/Horizontal Align Center`、`ai:menu/undo` |
| AI-ALIGN-040 | 选 A+B | 点水平右对齐 (91.33, 79.33) | A(420, 140)、B(480, 140)。还原对齐。一次撤销恢复。 | align-selection-align-ab3.png | `ai:panel/AdobeAlignObjects2`、`ai:menu/AdobeAlignObjects2`、`ai:menu/Horizontal Align Right`、`ai:menu/undo` |
| AI-ALIGN-041 | 选 A+B+D | 点垂直顶分布 (18, 137.33) | A(180, 265)、B(480, 140)、D(180, 390)。还原对齐。一次撤销恢复。 | align-selection-distribute-abd1.png | `ai:panel/AdobeAlignObjects2`、`ai:menu/AdobeAlignObjects2`、`ai:menu/Vertical Distribute Top`、`ai:menu/undo` |
| AI-ALIGN-042 | 选 A+B+D | 点垂直居中分布 (54.67, 137.33) | A(180, 275)、B(480, 140)、D(180, 390)。还原对齐。一次撤销恢复。 | align-selection-distribute-abd2.png | `ai:panel/AdobeAlignObjects2`、`ai:menu/AdobeAlignObjects2`、`ai:menu/Vertical Distribute Center`、`ai:menu/undo` |
| AI-ALIGN-043 | 选 A+B+D | 点垂直底分布 (91.33, 137.33) | A(180, 285)、B(480, 140)、D(180, 390)。还原对齐。一次撤销恢复。 | align-selection-distribute-abd3.png | `ai:panel/AdobeAlignObjects2`、`ai:menu/AdobeAlignObjects2`、`ai:menu/Vertical Distribute Bottom`、`ai:menu/undo` |
| AI-ALIGN-044 | 选 A+B+C | 点水平左分布 (150, 137.33) | A(180, 140)、B(445, 140)、C(710, 140)。还原对齐。一次撤销恢复。 | align-selection-distribute-abc4.png | `ai:panel/AdobeAlignObjects2`、`ai:menu/AdobeAlignObjects2`、`ai:menu/Horizontal Distribute Left`、`ai:menu/undo` |
| AI-ALIGN-045 | 选 A+B+C | 点水平居中分布 (187.33, 137.33) | A(180, 140)、B(475, 140)、C(710, 140)。还原对齐。一次撤销恢复。 | align-selection-distribute-abc5.png | `ai:panel/AdobeAlignObjects2`、`ai:menu/AdobeAlignObjects2`、`ai:menu/Horizontal Distribute Center`、`ai:menu/undo` |
| AI-ALIGN-046 | 选 A+B+C | 点水平右分布 (222.67, 137.33) | A(180, 140)、B(505, 140)、C(710, 140)。还原对齐。一次撤销恢复。 | align-selection-distribute-abc6.png | `ai:panel/AdobeAlignObjects2`、`ai:menu/AdobeAlignObjects2`、`ai:menu/Horizontal Distribute Right`、`ai:menu/undo` |
| AI-ALIGN-047 | 选 A+B+C | 点水平分布间距 (48.67, 195.33) | A(180, 140)、B(475, 140)、C(710, 140)。还原对齐。一次撤销恢复。 | align-selection-spacing-h.png | `ai:panel/AdobeAlignObjects2`、`ai:menu/AdobeAlignObjects2`、`ai:menu/undo` |
| AI-ALIGN-048 | 选 A+B+D | 点垂直分布间距 (18.67, 195.33) | A(180, 285)、B(480, 140)、D(180, 390)。还原对齐。一次撤销恢复。 | align-selection-spacing-v.png | `ai:panel/AdobeAlignObjects2`、`ai:menu/AdobeAlignObjects2`、`ai:menu/undo` |
| AI-ALIGN-049 | 选 A+B | 先点关键对象 (221.33, 195.33)，再点水平左对齐 (18, 79.33) | A(480, 140)、B(480, 140)。还原对齐。一次撤销恢复。 | align-selection-key-left.png | `ai:panel/AdobeAlignObjects2`、`ai:menu/AdobeAlignObjects2`、`ai:menu/Horizontal Align Left`、`ai:menu/undo` |
| AI-ALIGN-050 | 选 A+B | 先点 A 内部（同上），再点水平左对齐 (18, 79.33) | A(180, 140)、B(180, 140)。还原对齐。一次撤销恢复。 | align-selection-key-a-left.png | `ai:panel/AdobeAlignObjects2`、`ai:menu/AdobeAlignObjects2`、`ai:menu/Horizontal Align Left`、`ai:menu/undo` |
| AI-ALIGN-051 | 选 A+B | 先点 B 内部（同上），再点水平左对齐 (18, 79.33) | A(480, 140)、B(480, 140)。还原对齐。一次撤销恢复。 | align-selection-key-b-left.png | `ai:panel/AdobeAlignObjects2`、`ai:menu/AdobeAlignObjects2`、`ai:menu/Horizontal Align Left`、`ai:menu/undo` |
| AI-ALIGN-052 | 选 B+A | 先点关键对象 (221.33, 195.33)，再点水平左对齐 (18, 79.33) | A(480, 140)、B(480, 140)。还原对齐。一次撤销恢复。 | align-selection-key-left-reverse.png | `ai:panel/AdobeAlignObjects2`、`ai:menu/AdobeAlignObjects2`、`ai:menu/Horizontal Align Left`、`ai:menu/undo` |
| AI-ALIGN-053 | 选 C+B+A | 先点关键对象 (221.33, 195.33)，再点水平左对齐 (18, 79.33) | A(710, 140)、B(710, 140)、C(710, 140)。还原对齐。一次撤销恢复。 | align-selection-key-left-cba.png | `ai:panel/AdobeAlignObjects2`、`ai:menu/AdobeAlignObjects2`、`ai:menu/Horizontal Align Left`、`ai:menu/undo` |

### 可从读数复核的差别

- 选 A+B 后水平居中，A 和 B 的中心都在 x=395。初始中心为 260 和 530，平均值为 395。两条路径外框合在一起的中心是 380。
- 选 A+B+D 后水平居中，目标中心为 (260 + 530 + 260) ÷ 3 = 350。垂直居中时为 (190 + 210 + 440) ÷ 3 = 280。初始整体外框的中心为 (380, 315)。以上三例都与路径中心的算术平均值相符，未推及文字或剪切组。
- A+B+C 用左、中、右三种水平分布，B 左边分别移到 445、475、505。自动水平分布间距时 B 左边也是 475。两侧间距均为 135 pt。
- A、B 起初顶边相同。A+B+D 做垂直顶、居中、底分布，三次都移动了 A，顶边分别落在 265、275、285。自动垂直分布间距时 A 顶边落在 285，两侧空隙均为 5 pt。这里只用了这一组相同顶边的样本。
- 点右下角的关键对象按钮，再点水平左对齐。脚本分别按 A→B 和 B→A 加选，两次都保持 B 不动。按 C→B→A 加选，保持 C 不动。手动指定 A 或 B 为关键对象时，以点中的那一条为准。仅记录这三种选入次序，不推断其他图层的规则。
- 上表 22 条对齐和分布操作都显示还原对齐。Ctrl+Z 一次后，菜单显示重做对齐。

## 关键对象和指定间距 / Distribute Spacing

沿用上表四条路径。A、B 的画布点击位置见 015 和 016。每对先选中指定路径，再单击其中一条设为关键对象。按 Enter 后读面板原生输入框和路径位置。点分布按钮后再次读数，再按一次 Ctrl+Z。每组都检查四条路径回到原位。间距框与两个分布间距按钮没有独立清单 ID。

| 编号 | 起始状态 | 操作 | 结果 | 本机截图 | 清单 ID |
|---|---|---|---|---|---|
| AI-ALIGN-054 | 选 A+B+C，点 A 设为关键对象，框内 0 pt | 点间距框 (104.67, 195.33)，Ctrl+A 后输入 24，按 Enter | 读回 24 pt。位置不变。还原与重做两行不变。 | align-selection-ha24-value.png | `ai:panel/AdobeAlignObjects2`、`ai:menu/AdobeAlignObjects2` |
| AI-ALIGN-055 | 选 A+B+C，点 A 设为关键对象，间距 24 pt | 点水平分布间距 (48.67, 195.33) | A(180, 140)、B(364, 140)、C(488, 140)。两个间距均为 24 pt。还原对齐。一次撤销恢复。 | align-selection-ha24.png | `ai:panel/AdobeAlignObjects2`、`ai:menu/AdobeAlignObjects2`、`ai:menu/undo` |
| AI-ALIGN-056 | 选 A+B+C，点 B 设为关键对象，框内 24 pt | 点间距框 (104.67, 195.33)，Ctrl+A 后输入 24，按 Enter | 读回 24 pt。位置不变。还原与重做两行不变。 | align-selection-hb24-value.png | `ai:panel/AdobeAlignObjects2`、`ai:menu/AdobeAlignObjects2` |
| AI-ALIGN-057 | 选 A+B+C，点 B 设为关键对象，间距 24 pt | 点水平分布间距 (48.67, 195.33) | A(296, 140)、B(480, 140)、C(604, 140)。两个间距均为 24 pt。还原对齐。一次撤销恢复。 | align-selection-hb24.png | `ai:panel/AdobeAlignObjects2`、`ai:menu/AdobeAlignObjects2`、`ai:menu/undo` |
| AI-ALIGN-058 | 选 A+D，点 A 设为关键对象，框内 24 pt | 点间距框 (104.67, 195.33)，Ctrl+A 后输入 16，按 Enter | 读回 16 pt。位置不变。还原与重做两行不变。 | align-selection-va16-value.png | `ai:panel/AdobeAlignObjects2`、`ai:menu/AdobeAlignObjects2` |
| AI-ALIGN-059 | 选 A+D，点 A 设为关键对象，间距 16 pt | 点垂直分布间距 (18.67, 195.33) | A(180, 140)、D(180, 256)。间距为 16 pt。还原对齐。一次撤销恢复。 | align-selection-va16.png | `ai:panel/AdobeAlignObjects2`、`ai:menu/AdobeAlignObjects2`、`ai:menu/undo` |
| AI-ALIGN-060 | 选 A+B，点 A 设为关键对象，框内 16 pt | 点间距框 (104.67, 195.33)，Ctrl+A 后输入 -20，按 Enter | 读回 -20 pt。位置不变。还原与重做两行不变。 | align-selection-ha-negative-value.png | `ai:panel/AdobeAlignObjects2`、`ai:menu/AdobeAlignObjects2` |
| AI-ALIGN-061 | 选 A+B，点 A 设为关键对象，间距 -20 pt | 点水平分布间距 (48.67, 195.33) | A(180, 140)、B(320, 140)。重叠 20 pt。还原对齐。一次撤销恢复。 | align-selection-ha-negative.png | `ai:panel/AdobeAlignObjects2`、`ai:menu/AdobeAlignObjects2`、`ai:menu/undo` |

- 从第一组撤销后，改选关键对象 B，间距仍为 24 pt。下一组从水平切到垂直时也读到 24 pt。选区变化和撤销均未把这里的值重置为 0。
- 输入 −20 时可见单位右端被截，原生框读回 −20 pt。A 右边在 x=340，B 左边在 x=320。最后选 A+B，指定 A，输入 0 并按 Enter，确认读回 0 pt。

## 单选对齐画板 / Align to Artboard

每次先清空选区，再单选 A，右下方画板按钮自动亮起。画板宽高 1200 × 720 pt，A 宽高 160 × 100 pt，初始左上角 (180, 140)。结果坐标以画板左上角为原点。

| 编号 | 起始状态 | 操作 | 结果 | 本机截图 | 清单 ID |
|---|---|---|---|---|---|
| AI-ALIGN-062 | 选 A | 点水平左对齐 (18, 79.33) | A(0, 140)。还原对齐。一次撤销恢复。 | align-selection-align-a1.png | `ai:panel/AdobeAlignObjects2`、`ai:menu/AdobeAlignObjects2`、`ai:menu/Horizontal Align Left`、`ai:menu/undo` |
| AI-ALIGN-063 | 选 A | 点水平居中对齐 (54.67, 79.33) | A(520, 140)。还原对齐。一次撤销恢复。 | align-selection-align-a2.png | `ai:panel/AdobeAlignObjects2`、`ai:menu/AdobeAlignObjects2`、`ai:menu/Horizontal Align Center`、`ai:menu/undo` |
| AI-ALIGN-064 | 选 A | 点水平右对齐 (91.33, 79.33) | A(1040, 140)。还原对齐。一次撤销恢复。 | align-selection-align-a3.png | `ai:panel/AdobeAlignObjects2`、`ai:menu/AdobeAlignObjects2`、`ai:menu/Horizontal Align Right`、`ai:menu/undo` |
| AI-ALIGN-065 | 选 A | 点垂直顶对齐 (150, 79.33) | A(180, 0)。还原对齐。一次撤销恢复。 | align-selection-align-a4.png | `ai:panel/AdobeAlignObjects2`、`ai:menu/AdobeAlignObjects2`、`ai:menu/Vertical Align Top`、`ai:menu/undo` |
| AI-ALIGN-066 | 选 A | 点垂直居中对齐 (187.33, 79.33) | A(180, 310)。还原对齐。一次撤销恢复。 | align-selection-align-a5.png | `ai:panel/AdobeAlignObjects2`、`ai:menu/AdobeAlignObjects2`、`ai:menu/Vertical Align Center`、`ai:menu/undo` |
| AI-ALIGN-067 | 选 A | 点垂直底对齐 (222.67, 79.33) | A(180, 620)。还原对齐。一次撤销恢复。 | align-selection-align-a6.png | `ai:panel/AdobeAlignObjects2`、`ai:menu/AdobeAlignObjects2`、`ai:menu/Vertical Align Bottom`、`ai:menu/undo` |

## 控件定位

矩形从浮窗左上角起算，依次为左、上、宽、高。外框取边线，图案取可见内容。系统 150% 换算至 100%，单位 px。英文为对照译名。仅凭图形不能确定功能的控件，按外观和次序区分。

- 未选对象，向内和向外拖动右下角后，三张面板截图的尺寸、逐像素颜色和原生文本区位置都相同。下表同时适用于平常、向内拖后和向外拖后。
- 与 010 的空选区截图比较，主体相差 1 个物理 px 的纵向偏移，校正后像素相同。三项对齐依据都没有 #1F1F1F 选中底。
- 前十二个按钮的命令 ID 见 JSON 的 menuId。操作表记鼠标落点。下表记图案边界，两者用途不同。

| 控件 | 英文对照 | 测量区域 | 左、上、宽、高 | 初始显示 | 原生编辑区 |
|---|---|---|---|---|---|
| 水平左对齐 | Horizontal Align Left | 图案 | 10.67, 70.67, 15.33, 18 | 亮 | — |
| 水平居中对齐 | Horizontal Align Center | 图案 | 48, 70.67, 13.33, 18 | 亮 | — |
| 水平右对齐 | Horizontal Align Right | 图案 | 84, 70.67, 15.33, 18 | 亮 | — |
| 垂直顶对齐 | Vertical Align Top | 图案 | 140.67, 71.33, 18, 15.33 | 亮 | — |
| 垂直居中对齐 | Vertical Align Center | 图案 | 176.67, 72.67, 18, 13.33 | 亮 | — |
| 垂直底对齐 | Vertical Align Bottom | 图案 | 212.67, 72.67, 18, 15.33 | 亮 | — |
| 垂直顶分布 | Vertical Distribute Top | 图案 | 10, 129.33, 18, 16.67 | 亮 | — |
| 垂直居中分布 | Vertical Distribute Center | 图案 | 46, 130.67, 18, 14 | 亮 | — |
| 垂直底分布 | Vertical Distribute Bottom | 图案 | 82, 129.33, 18, 16.67 | 亮 | — |
| 水平左分布 | Horizontal Distribute Left | 图案 | 141.33, 128.67, 16.67, 18 | 亮 | — |
| 水平居中分布 | Horizontal Distribute Center | 图案 | 178.67, 128.67, 14, 18 | 亮 | — |
| 水平右分布 | Horizontal Distribute Right | 图案 | 213.33, 128.67, 16.67, 18 | 亮 | — |
| 垂直分布间距 | Vertical Distribute Space | 图案 | 10, 188.67, 17.33, 14 | 亮 | — |
| 水平分布间距 | Horizontal Distribute Space | 图案 | 42.67, 186.67, 14, 17.33 | 亮 | — |
| 分布间距值 | Distribute Spacing | 外框 | 67.33, 184, 57.33, 21.33 | 0 pt，灰显 | 88, 187.33, 33.33, 14.67 |
| 对齐画板 | Align to Artboard | 图案 | 151.33, 187.33, 13.33, 13.33 | 无深色选中底 | — |
| 对齐所选对象 | Align to Selection | 图案 | 184, 188.67, 14, 14 | 无深色选中底 | — |
| 对齐关键对象 | Align to Key Object | 图案 | 214.67, 188.67, 14, 14 | 无深色选中底 | — |
