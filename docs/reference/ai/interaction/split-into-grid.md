# 分割为网格（Split Into Grid）

Illustrator 2026 30.1.0（136R） · Windows 11 专业版 26200 x64 · 简体中文 · 3840 × 2160，150% · 2026-12-27

14 条实测。已测初值、输入失焦和 Esc 取消。未测数值框的其他边界、添加参考线、确认和撤销。

坐标和尺寸均为系统缩放 100% 的 px，由实测物理像素除以 1.5，保留至多两位小数。矩形为左、上、宽、高。以各截图左上角为原点。画布缩放不影响界面读数。 [结构化数据](split-into-grid.json) 逐状态列出原生文本框和可见内容分组。可见内容为像素边界，点击热区另测。

## 复测

| 编号 | 起始状态 | 操作 | 结果 | 清单 ID |
|---|---|---|---|---|
| AI-SPLITGRID-001 | RGB，1200 × 720 pt，画布 47.06%。选中无描边的红色矩形，160 × 100 pt | 点对象 ▸ 路径 ▸ 分割为网格 | 分割为网格，外框 448.67 × 316.67。1 行 1 列。尺寸和间距灰显，总计可编辑。 | `ai:menu/Rows and Columns....` |
| AI-SPLITGRID-002 | 对话框打开 | 按 Esc | 对话框关闭，回到同一文档。 | `ai:menu/Rows and Columns....` |

子控件没有单列清单 ID。

## 外观

| 状态 | 宽 × 高 | 本机截图名 | 原生字段字体高度 |
|---|---|---|---|
| 打开 | 448.67 × 316.67 | split-into-grid.png | 13.33 |

### 布局

- 本次窗口没有调整大小样式。自绘文字按可见高度记，确切字号没看清。
- 常见界面色有#323232、#F3F3F3、#393939、#262626、#2A2A2A、#FCFCFC。
- 原生编辑区按上边、左边排序。(124.67, 79.33, 85.33, 15.33)、(327.33, 79.33, 86, 15.33)、(124.67, 110, 85.33, 16)、(327.33, 110, 86, 16)、(124.67, 141.33, 85.33, 15.33)、(327.33, 141.33, 86, 15.33)、(124.67, 172, 85.33, 16)、(327.33, 172, 86, 16)。字体为宋体。
- 行框 (22.67,59.33,200.67,146.67)，列框 (238.67,59.33,187.33,146.67)。各框左端为一对上下调节箭头，宽约 18.67。

### 控件

矩形量到可见边界，精度约 1 px。字段单位照界面，数值为本次打开时所见。

英文为对照译名。截图和界面读数来自简体中文版。

| 控件 | 英文对照 | 左、上、宽、高 | 打开时 |
|---|---|---|---|
| 行数量 | Number of rows | 104, 76.67, 109.33, 21.33 | 1，全选 |
| 行高度 | Row height | 104, 108, 109.33, 21.33 | 100 pt，灰显 |
| 行栏间距 | Row gutter | 104, 138.67, 109.33, 21.33 | 12 pt，灰显 |
| 行总计 | Total row height | 104, 170, 109.33, 21.33 | 100 pt |
| 列数量 | Number of columns | 307.33, 76.67, 109.33, 21.33 | 1 |
| 列宽度 | Column width | 307.33, 108, 109.33, 21.33 | 160 pt，灰显 |
| 列间距 | Column gutter | 307.33, 138.67, 109.33, 21.33 | 12 pt，灰显 |
| 列总计 | Total column width | 307.33, 170, 109.33, 21.33 | 160 pt |
| 添加参考线 | Add Guides | 23.33, 216.67, 12, 12 | 未选 |
| 预览 | Preview | 23.33, 258.67, 12, 12 | 未选 |
| 确定 | OK | 237.33, 252.67, 92.67, 26 | 粗框 |
| 取消 | Cancel | 334, 252.67, 92.67, 26 | 可用 |

## 键入和失焦

沿用 001 的画板。仅选中红色矩形 A，左上角 (180, 140) pt，160 × 100 pt，无描边。画布显示 47.06%（脚本 View.zoom = 1）。每次点框内原生编辑区中心，确认焦点后按 Ctrl+A，键入数字，再按 Tab。先读取 Tab 前的文本，再读取焦点移出后的值。最后按 Esc，仍选中 A，四个测试对象的位置和尺寸未变。

打开时 split-into-grid-input.png，最后一次 Tab 后 split-into-grid-input-after.png。坐标相对对话框左上角，按系统 100% 的 px 表示。

从 1 行 1 列开始，预览和添加参考线均未选。行数、列数分别越界后回到 1000 或 1。接着设成 3 行 4 列。总高 100 pt、总宽 160 pt 时，将单格高度改成 80 pt、宽度改成 45 pt，按 Tab 后又回到 33.3333 pt 和 40 pt。

本组输入失焦时均未弹出警告。

| 编号 | 起始状态 | 操作 | 结果 | 本机截图 | 清单 ID |
|---|---|---|---|---|---|
| AI-SPLITGRID-003 | 行数量 原值 1 | 点 (167.33, 86.67)，Ctrl+A，键入 99999，按 Tab | Tab 前 99999，Tab 后 1000。行高度从 100 pt 变为 0.1 pt，行栏间距从 12 pt 变为 0 pt。 | split-into-grid-input-tab-0-99999.png | `ai:menu/Rows and Columns....` |
| AI-SPLITGRID-004 | 行数量 原值 1000 | 点 (167.33, 86.67)，Ctrl+A，键入 -99999，按 Tab | Tab 前 -99999，Tab 后 1。行高度从 0.1 pt 变为 100 pt。 | split-into-grid-input-tab-0-minus99999.png | `ai:menu/Rows and Columns....` |
| AI-SPLITGRID-005 | 列数量 原值 1 | 点 (370, 86.67)，Ctrl+A，键入 99999，按 Tab | Tab 前 99999，Tab 后 1000。列宽度从 160 pt 变为 0.16 pt，列间距从 12 pt 变为 0 pt。 | split-into-grid-input-tab-1-99999.png | `ai:menu/Rows and Columns....` |
| AI-SPLITGRID-006 | 列数量 原值 1000 | 点 (370, 86.67)，Ctrl+A，键入 -99999，按 Tab | Tab 前 -99999，Tab 后 1。列宽度从 0.16 pt 变为 160 pt。 | split-into-grid-input-tab-1-minus99999.png | `ai:menu/Rows and Columns....` |
| AI-SPLITGRID-007 | 行数量 原值 1 | 点 (167.33, 86.67)，Ctrl+A，键入 3，按 Tab | Tab 前 3，Tab 后 3。行高度从 100 pt 变为 33.3333 pt。 | split-into-grid-input-tab-0-3.png | `ai:menu/Rows and Columns....` |
| AI-SPLITGRID-008 | 列数量 原值 1 | 点 (370, 86.67)，Ctrl+A，键入 4，按 Tab | Tab 前 4，Tab 后 4。列宽度从 160 pt 变为 40 pt，行栏间距从 0 pt 变为 0.0001 pt。 | split-into-grid-input-tab-1-4.png | `ai:menu/Rows and Columns....` |
| AI-SPLITGRID-009 | 行高度 原值 33.3333 pt | 点 (167.33, 118)，Ctrl+A，键入 80，按 Tab | Tab 前 80，Tab 后 33.3333 pt。 | split-into-grid-input-tab-2-80.png | `ai:menu/Rows and Columns....` |
| AI-SPLITGRID-010 | 列宽度 原值 40 pt | 点 (370, 118)，Ctrl+A，键入 45，按 Tab | Tab 前 45，Tab 后 40 pt。 | split-into-grid-input-tab-3-45.png | `ai:menu/Rows and Columns....` |
| AI-SPLITGRID-011 | 行栏间距 原值 0.0001 pt | 点 (167.33, 148.67)，Ctrl+A，键入 6，按 Tab | Tab 前 6，Tab 后 6 pt。行高度从 33.3333 pt 变为 29.3333 pt。 | split-into-grid-input-tab-4-6.png | `ai:menu/Rows and Columns....` |
| AI-SPLITGRID-012 | 列间距 原值 0 pt | 点 (370, 148.67)，Ctrl+A，键入 9，按 Tab | Tab 前 9，Tab 后 9 pt。列宽度从 40 pt 变为 33.25 pt。 | split-into-grid-input-tab-5-9.png | `ai:menu/Rows and Columns....` |
| AI-SPLITGRID-013 | 行总计 原值 100 pt | 点 (167.33, 180)，Ctrl+A，键入 120，按 Tab | Tab 前 120，Tab 后 120 pt。行数量从 3 变为 1，行高度从 29.3333 pt 变为 120 pt，行栏间距从 6 pt 变为 0.4985 pt。 | split-into-grid-input-tab-6-120.png | `ai:menu/Rows and Columns....` |
| AI-SPLITGRID-014 | 列总计 原值 160 pt | 点 (370, 180)，Ctrl+A，键入 200，按 Tab | Tab 前 200，Tab 后 200 pt。列数量从 4 变为 1，列宽度从 33.25 pt 变为 200 pt，列间距从 9 pt 变为 0 pt。 | split-into-grid-input-tab-7-200.png | `ai:menu/Rows and Columns....` |

把两项间距改为 6 pt 和 9 pt，单格高度与宽度变成 29.3333 pt 和 33.25 pt。随后只改总高，对应行数退回 1，行高度和行栏间距灰显。灰显的行栏间距仍显示 0.4985 pt。再改总宽，列数也退回 1，列宽度和间距灰显。两个总计框仍能编辑。以上数字按表中操作顺序读取，未推算其他尺寸时的间距规则。
