# 尺寸工具选项（Dimension Tool Options）

Illustrator 2026 30.1.0（136R） · Windows 11 专业版 26200 x64 · 简体中文 · 3840 × 2160，150% · 2026-12-27

双击 1 条，数值试验 14 条，均为实测。本轮补 8 条。另有 6 条箭头列表滚动。已测七个数值字段的失焦结果、八个下拉及 40 个箭头样式。未打开字体系列列表或外部反馈，未测切换标注方向和保存。

- 实机在单画板 RGB 文档中双击。高级工具栏双列停靠在左边。先切到目标工具，确认高亮，再在同一按钮连续单击两次，间隔约 70 ms。模态选项用 Esc 退出。
- 以下位置和大小都是系统显示缩放 100% 的 px，用 150% 实测值除以 1.5。双击点相对应用窗口左上角。对话框内部坐标相对系统窗口外接框，含透明边缘。画布显示 47.06%，只影响画布。
- 记录的是这次打开时的初值，保留本机原有设置。参数均未提交。清单提供工具 ID 和槽位，开窗结果来自实机。

[逐条数据](dimension-tool-options.json) 中的坐标按左、上、宽、高排列。

## 工具栏双击结果

| 编号 | 工具 | 起始选择 | 双击位置 | 结果 | 清单 ID |
|---|---|---|---|---|---|
| AI-DBL-062 | 维度 | 未选对象 | 25.33, 318.67 | 尺寸工具选项。 | `ai:tool/Adobe Dimension Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |

## 单位与缩放

中文状态栏显示维度工具，双击后标题是尺寸工具选项。标题条高约 30、底色 #F3F3F3，主体 #323232。四组框的左边约 27.33，宽约 405.33。

第一组从 y≈57.33 至 142。单位、精度、缩放三下拉框左上分别 (102.67,75.33)、(274.67,75.33)、(274.67,106.67)，大小约 107.33 × 20.67。依次为文档单位、0.00、1:1。隐藏单位 (103.33,107.33,12,12) 未勾。

## 尺寸线与延伸线

尺寸线组 y≈154.67–241.33。左上线条粗细 1 pt（失焦 0.001–1000 pt）。右侧线条类型 (317.33,172,73.33,24)，实、虚、点三项，实线选中。颜色格 (401.33,172,21.33,21.33)，中心 #231815。

箭头样式框约 (128.67,206.67,54,20)，预览为实心三角带线。右侧箭头缩放 100%（1–1000%）。

延伸线组 y≈254.67–366.67。线粗细 0.5 pt（0.001–1000 pt）。线条类型约 (304.67,272,73.33,24)，同样选实线。右侧色块 (388,272,21.33,21.33)。下一排位移 5 pt（0–1000 pt）、延伸 9 pt（0.01–1000 pt）。隐藏延伸线 (178.67,338,12,12) 未勾。

## 尺寸文本与底部

文本组 y≈379.33–528.67。字体系列和字体样式下拉框左 128.67，顶约 397.33、428.67，宽 146.67、高 20.67，本次 Myriad Pro、Regular。字体大小 14 pt（0.1–1000 pt），右侧独立色块 (258,458.67,21.33,21.33)。

位置栏两组按钮，约 (128.67,490.67,48.67,23.33)、(187.33,490.67,73.33,23.33)。左组两项中第一项选中，右组三项中间一项选中。位移 9 pt（0.1–1000 pt）。

左下有反馈链接，未点击。重置、保存、取消顶约 556，左约 27.33、244、341.33，大小约 92 × 26。保存为蓝底按钮。

系统窗口样式中，维度对应的对话框都没有尺寸调整边框和最小化、最大化按钮。

## 数值框越界试验

每行都在上方对应的选项窗内。点入字段，Ctrl+A 后输入指定数字，不手写单位，按 Tab 移开焦点，读取框内文字。最后用 Esc 离开对话框。实测的是失焦结果。没有测试点击确定后的二次校验，越界值回落也不能证明小数精度。

| 编号 | 工具 | 按键前 | 输入 | Tab 后 | 清单 ID |
|---|---|---|---|---|---|
| AI-DIMENSION-001 | 维度 | 尺寸线粗细 为 1 pt | 99999 | 1000 pt | `ai:tool/Adobe Dimension Tool` |
| AI-DIMENSION-002 | 维度 | 尺寸线粗细 为 1000 pt | -99999 | 0.001 pt | `ai:tool/Adobe Dimension Tool` |
| AI-DIMENSION-003 | 维度 | 箭头缩放 为 100% | 99999 | 1000% | `ai:tool/Adobe Dimension Tool` |
| AI-DIMENSION-004 | 维度 | 箭头缩放 为 1000% | -99999 | 1% | `ai:tool/Adobe Dimension Tool` |
| AI-DIMENSION-005 | 维度 | 延伸线粗细 为 0.5 pt | 99999 | 1000 pt | `ai:tool/Adobe Dimension Tool` |
| AI-DIMENSION-006 | 维度 | 延伸线粗细 为 1000 pt | -99999 | 0.001 pt | `ai:tool/Adobe Dimension Tool` |
| AI-DIMENSION-007 | 维度 | 延伸线位移 为 5 pt | 99999 | 1000 pt | `ai:tool/Adobe Dimension Tool` |
| AI-DIMENSION-008 | 维度 | 延伸线位移 为 1000 pt | -99999 | 0 pt | `ai:tool/Adobe Dimension Tool` |
| AI-DIMENSION-009 | 维度 | 延伸长度 为 9 pt | 99999 | 1000 pt | `ai:tool/Adobe Dimension Tool` |
| AI-DIMENSION-010 | 维度 | 延伸长度 为 1000 pt | -99999 | 0.01 pt | `ai:tool/Adobe Dimension Tool` |
| AI-DIMENSION-011 | 维度 | 字体大小 为 14 pt | 99999 | 1000 pt | `ai:tool/Adobe Dimension Tool` |
| AI-DIMENSION-012 | 维度 | 字体大小 为 1000 pt | -99999 | 0.1 pt | `ai:tool/Adobe Dimension Tool` |
| AI-DIMENSION-013 | 维度 | 文本位移 为 9 pt | 99999 | 1000 pt | `ai:tool/Adobe Dimension Tool` |
| AI-DIMENSION-014 | 维度 | 文本位移 为 1000 pt | -99999 | 0.1 pt | `ai:tool/Adobe Dimension Tool` |

## 本机截图和文本框

截图名与双击工具对应，不随文档发布。下列矩形只含原生文本编辑区，不含包围它的框线、单位标签或下拉按钮。没有读到原生框的位置用横线表示。

| 入口 | 截图名 | 宽 × 高 | 原生字号高度 | 文本编辑区 |
|---|---|---|---|---|
| 维度 | tool-dimension.png | 460 × 609.33 | 13.33 | (148.67, 174, 46.67, 16)、(337.33, 208, 46.67, 16)、(135.33, 274, 46.67, 16)、(135.33, 308, 46.67, 16)、(324.67, 308, 46.67, 16)、(148.67, 461.33, 78.67, 15.33)、(356.67, 492, 46.67, 16) |

## 下拉菜单实测

单画板 RGB，未选图稿，画布显示 47.06%。切到目标工具，再双击当前按钮。工具栏点击点从应用窗口左上量。弹出位置及打开下拉的点从对话框左上量，分隔线相对下拉菜单。系统 150% 除以 1.5 后均为 100% 的 px。每次看完一项按 Esc 收起，退出对话框也用 Esc。

| 编号 | 工具 | 起始状态 | 操作 | 结果 | 清单 ID |
|---|---|---|---|---|---|
| AI-DIMMENU-001 | 维度 | 打开尺寸工具选项 | 点单位下拉 (201.33, 86) | 12 项。文档单位 打勾。 | `ai:tool/Adobe Dimension Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-DIMMENU-002 | 维度 | 打开尺寸工具选项 | 点精度下拉 (372, 84) | 7 项。0.00 打勾。 | `ai:tool/Adobe Dimension Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-DIMMENU-003 | 维度 | 打开尺寸工具选项 | 点缩放下拉 (372, 114.67) | 18 项。1:1 打勾。 | `ai:tool/Adobe Dimension Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-DIMMENU-004 | 维度 | 打开尺寸工具选项 | 点尺寸线粗细下拉 (206.67, 183.33) | 22 项。1 pt 打勾。 | `ai:tool/Adobe Dimension Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-DIMMENU-005 | 维度 | 打开尺寸工具选项 | 点箭头样式下拉 (173.33, 216.67) | 先见箭头 7 至 15。箭头 7 有黑色选框。 | `ai:tool/Adobe Dimension Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-DIMMENU-006 | 维度 | 打开尺寸工具选项 | 点延伸线粗细下拉 (192.67, 281.33) | 22 项。0.5 pt 打勾。 | `ai:tool/Adobe Dimension Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-DIMMENU-007 | 维度 | 打开尺寸工具选项 | 点字体样式下拉 (264.67, 438.67) | 1 项。Regular 打勾。 | `ai:tool/Adobe Dimension Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-DIMMENU-008 | 维度 | 打开尺寸工具选项 | 点字体大小下拉 (238, 468) | 15 项。14 pt 打勾。 | `ai:tool/Adobe Dimension Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |

菜单项按画面顺序列出。英文为对照译名。JSON 另列各项文字相对菜单左上角的可见范围。

### 维度工具

单列高级工具栏双击点 (24, 592)。窗口见 tool-dimension-menus.png。

**单位 / Units**

tool-dimension-menus-unit.png。起点 (102.67, 96)，宽高 108.67 × 270。文档单位 / Document Units（勾选）、像素 / Pixels、点 / Points、派卡 / Picas、英寸 / Inches、英尺 / Feet、英尺和英寸 / Feet and Inches、码 / Yards、毫米 / Millimeters、厘米 / Centimeters、米 / Meters、Ha。 分隔线 y=24。

**精度 / Precision**

tool-dimension-menus-precision.png。起点 (274.67, 96)，宽高 108.67 × 160。0、0.0、0.00（勾选）、0.000、0’–0”、0’–0 1/2”、0’–0 1/4”。 分隔线 y=90。

**缩放 / Scale**

tool-dimension-menus-scale.png。起点 (274.67, 127.33)，宽高 108.67 × 401.33。1:1（勾选）、1:2、1:4、1:5、1:8、1:10、1:16、1:20、1:30、1:40、1:50、1:100、2:1、4:1、8:1、10:1、100:2、自定 / Custom。 分隔线 y=376。

**尺寸线粗细 / Dimension Line Weight**

tool-dimension-menus-dim-weight.png。起点 (197.33, 192)，宽高 82 × 484.67。0.25 pt、0.5 pt、0.75 pt、1 pt（勾选）、2 pt、3 pt、4 pt、5 pt、6 pt、7 pt、8 pt、9 pt、10 pt、12 pt、14 pt、16 pt、18 pt、20 pt、40 pt、60 pt、80 pt、100 pt。

**箭头样式 / Arrowhead**

tool-dimension-menus-arrow.png。起点 (11.33, 227.33)，宽高 172 × 292。左侧图案，右侧名称。灰白底 #E3E3E3，黑字。见下方滚动记录。

**延伸线粗细 / Extension Line Weight**

tool-dimension-menus-ext-weight.png。起点 (184.67, 292)，宽高 82.67 × 484.67。0.25 pt、0.5 pt（勾选）、0.75 pt、1 pt、2 pt、3 pt、4 pt、5 pt、6 pt、7 pt、8 pt、9 pt、10 pt、12 pt、14 pt、16 pt、18 pt、20 pt、40 pt、60 pt、80 pt、100 pt。

**字体样式 / Font Style**

tool-dimension-menus-font-style.png。起点 (128.67, 449.33)，宽高 148 × 22。Regular（勾选）。

**字体大小 / Font Size**

tool-dimension-menus-font-size.png。起点 (229.33, 479.33)，宽高 70 × 330。6 pt、7 pt、8 pt、9 pt、10 pt、11 pt、12 pt、14 pt（勾选）、18 pt、21 pt、24 pt、36 pt、48 pt、60 pt、72 pt。

- 普通下拉 #323232 底，#3E3E3E 边。每项步距 22，当前项用蓝色文字和左侧勾。尺寸线与延伸线各列出 22 个粗细预设，菜单预设与输入边界分开记录。
- 缩放菜单中，10:1 下一项在这台机器上显示为 100:2。没有将它约分。字体样式基于当前 Myriad Pro，菜单只见 Regular。

### 箭头样式滚动

起点改为箭头样式弹窗左上角。先点箭头样式，再沿右侧竖向滚动块拖动，未选择新的箭头。只计可以辨认出完整名称的行。下表保留重叠行。

| 编号 | 起始状态 | 操作 | 结果 | 本机截图 | 清单 ID |
|---|---|---|---|---|---|
| AI-DIMARROW-001 | 打开样式，箭头 7 在首行 | 从 (158.67, 92) 竖拖 -66.67 | [无] 至 箭头 8。滚动块顶边 y=19.33。 | tool-dimension-menus-arrows0.png | `ai:tool/Adobe Dimension Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-DIMARROW-002 | 接上一行 | 从 (158.67, 47.33) 竖拖 41.33 | 箭头 7 至 箭头 14。滚动块顶边 y=60.0。 | tool-dimension-menus-arrows1.png | `ai:tool/Adobe Dimension Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-DIMARROW-003 | 接上一行 | 从 (158.67, 88) 竖拖 41.33 | 箭头 13 至 箭头 21。滚动块顶边 y=102.0。 | tool-dimension-menus-arrows2.png | `ai:tool/Adobe Dimension Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-DIMARROW-004 | 接上一行 | 从 (158.67, 130) 竖拖 41.33 | 箭头 20 至 箭头 27。滚动块顶边 y=143.33。 | tool-dimension-menus-arrows3.png | `ai:tool/Adobe Dimension Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-DIMARROW-005 | 接上一行 | 从 (158.67, 171.33) 竖拖 41.33 | 箭头 26 至 箭头 34。滚动块顶边 y=184.0。 | tool-dimension-menus-arrows4.png | `ai:tool/Adobe Dimension Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-DIMARROW-006 | 接上一行 | 从 (158.67, 212) 竖拖 42.0 | 箭头 31 至 箭头 39。滚动块顶边 y=217.33。 | tool-dimension-menus-arrows5.png | `ai:tool/Adobe Dimension Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |

- 滚动到头共 40 项。首项为 [无] / [None]，以下是箭头 / Arrow 1 至 39。每行步距 31，标识文字左缘约 x=75.33，字高约 11.33。滚动块高约 56.67。初始选中的 7 号在顶部图的第八行。
- 1 至 20 是不同端头。21 至 26 依次是实心和空心的圆、方、三角两组。27 是端线，28 至 32 是折角和多重箭头，33、34 是剪刀，35 至 38 是手形，39 为星芒。图案另见本机截图。
