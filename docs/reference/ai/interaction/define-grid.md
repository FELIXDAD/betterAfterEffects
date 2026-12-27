# 定义透视网格（Define Perspective Grid）

Illustrator 2026 30.1.0（136R） · Windows 11 专业版 26200 x64 · 简体中文 · 3840 × 2160，150% · 2026-12-27

13 条实测。已测初值、输入失焦和 Esc 取消。未测三点透视、保存预设与确认后的结果。

坐标和尺寸均为系统缩放 100% 的 px，由实测物理像素除以 1.5，保留至多两位小数。矩形为左、上、宽、高。以各截图左上角为原点。画布缩放不影响界面读数。 [结构化数据](define-grid.json) 逐状态列出原生文本框和可见内容分组。可见内容为像素边界，点击热区另测。

## 复测

| 编号 | 起始状态 | 操作 | 结果 | 清单 ID |
|---|---|---|---|---|
| AI-DEFINEGRID-001 | RGB，1200 × 720 pt，画布 47.06%。选中无描边的红色矩形，160 × 100 pt | 点视图 ▸ 透视网格 ▸ 定义网格 | 定义透视网格，外框 400.67 × 655.33。自定、两点透视、单位磅、缩放 1∶1。 | `ai:menu/Define Perspective Grid` |
| AI-DEFINEGRID-002 | 对话框打开 | 按 Esc | 对话框关闭，回到同一文档。 | `ai:menu/Define Perspective Grid` |
| AI-DEFINEGRID-003 | 未显示透视网格，刚取消定义网格 | 展开视图 ▸ 透视网格 | 将网格存储为预设灰显。 | `ai:menu/Save Perspective Grid as Preset` |

子控件没有单列清单 ID。

## 外观

| 状态 | 宽 × 高 | 本机截图名 | 原生字段字体高度 |
|---|---|---|---|
| 打开 | 400.67 × 655.33 | define-grid.png | 13.33 |

### 布局

- 本次窗口没有调整大小样式。自绘文字按可见高度记，确切字号没看清。
- 常见界面色有#323232、#2A2A2A、#F3F3F3、#393939、#262626、#3E3E3E。
- 原生编辑区按上边、左边排序。(133.33, 206, 72, 16)、(133.33, 275.33, 72, 15.33)、(133.33, 306, 72, 16)、(133.33, 337.33, 72, 15.33)、(169.33, 368, 72, 16)、(293.33, 368, 72, 16)、(333.33, 537.33, 32, 15.33)。字体为宋体。
- 两分组上沿 y 93.33、424。y 262 横线以上有当前缩放比例说明。色值取色块内部，白边不计。未显示网格时，视图 ▸ 透视网格 ▸ 将网格存储为预设为灰，未点击。

### 控件

矩形量到可见边界，精度约 1 px。字段单位照界面，数值为本次打开时所见。

英文为对照译名。截图和界面读数来自简体中文版。

| 控件 | 英文对照 | 左、上、宽、高 | 打开时 |
|---|---|---|---|
| 预设 | Preset | 130, 52, 162.67, 21.33 | 自定，蓝框 |
| 存储预设 | Save preset | 307.33, 58, 14.67, 12 | 图形按钮，未点 |
| 类型 | Type | 130, 110.67, 238.67, 21.33 | 两点透视 |
| 单位 | Units | 130, 142, 238.67, 21.33 | 磅 |
| 缩放 | Scale | 130, 172.67, 238.67, 21.33 | 1∶1 |
| 网格线间隔 | Gridline Every | 130, 204, 78.67, 21.33 | 30 pt |
| 视角 | Viewing Angle | 130, 272.67, 78.67, 21.33 | 45° |
| 视距 | Viewing Distance | 130, 304, 78.67, 21.33 | 480 pt |
| 水平高度 | Horizon Height | 130, 334.67, 78.67, 21.33 | 250 pt |
| 第三个消失点 X | Third vanishing point X | 166, 366, 78.67, 21.33 | 空、灰显 |
| 第三个消失点 Y | Third vanishing point Y | 290, 366, 78.67, 21.33 | 空、灰显 |
| 左侧网格 | Left Grid | 130, 442, 130.67, 21.33 | 自定… |
| 右侧网格 | Right Grid | 130, 472.67, 130.67, 21.33 | 自定… |
| 水平网格 | Horizontal Grid | 130, 504, 130.67, 21.33 | 自定… |
| 左侧色块 | Left swatch | 270, 442, 21.33, 21.33 | #1966E5 |
| 右侧色块 | Right swatch | 270, 472.67, 21.33, 21.33 | #FF7F00 |
| 水平色块 | Horizontal swatch | 270, 504, 21.33, 21.33 | #7FB27F |
| 不透明度滑杆 | Opacity slider | 131.33, 538.67, 193.33, 12.67 | 居中 |
| 不透明度 | Opacity | 330, 534.67, 38.67, 20.67 | 50% |
| 确定 | OK | 189.33, 592, 92.67, 26 | 粗框 |
| 取消 | Cancel | 286, 592, 92.67, 26 | 可用 |

## 键入和失焦

沿用 001 的画板。仅选中红色矩形 A，左上角 (180, 140) pt，160 × 100 pt，无描边。画布显示 47.06%（脚本 View.zoom = 1）。每次点框内原生编辑区中心，确认焦点后按 Ctrl+A，键入数字，再按 Tab。先读取 Tab 前的文本，再读取焦点移出后的值。最后按 Esc，仍选中 A，四个测试对象的位置和尺寸未变。

打开时 define-grid-input.png，最后一次 Tab 后 define-grid-input-after.png。坐标相对对话框左上角，按系统 100% 的 px 表示。

保持两点透视、磅和 1∶1 缩放。网格线间隔与视距的上限读数同为 16383 pt，下限分别为 5 pt 和 1 pt。水平高度能保留负值，两个端点是 ±16383 pt。视角落在 1° 到 89°，不透明度落在 0% 到 100%。第三个消失点的两个框均灰显，未输入。

本组输入失焦时均未弹出警告。

| 编号 | 起始状态 | 操作 | 结果 | 本机截图 | 清单 ID |
|---|---|---|---|---|---|
| AI-DEFINEGRID-004 | 网格线间隔 原值 30 pt | 点 (169.33, 214)，Ctrl+A，键入 99999，按 Tab | Tab 前 99999，Tab 后 16383 pt。 | define-grid-input-tab-0-99999.png | `ai:menu/Define Perspective Grid` |
| AI-DEFINEGRID-005 | 网格线间隔 原值 16383 pt | 点 (169.33, 214)，Ctrl+A，键入 -99999，按 Tab | Tab 前 -99999，Tab 后 5 pt。 | define-grid-input-tab-0-minus99999.png | `ai:menu/Define Perspective Grid` |
| AI-DEFINEGRID-006 | 视角 原值 45° | 点 (169.33, 282.67)，Ctrl+A，键入 99999，按 Tab | Tab 前 99999，Tab 后 89°。 | define-grid-input-tab-1-99999.png | `ai:menu/Define Perspective Grid` |
| AI-DEFINEGRID-007 | 视角 原值 89° | 点 (169.33, 282.67)，Ctrl+A，键入 -99999，按 Tab | Tab 前 -99999，Tab 后 1°。 | define-grid-input-tab-1-minus99999.png | `ai:menu/Define Perspective Grid` |
| AI-DEFINEGRID-008 | 视距 原值 480 pt | 点 (169.33, 314)，Ctrl+A，键入 99999，按 Tab | Tab 前 99999，Tab 后 16383 pt。 | define-grid-input-tab-2-99999.png | `ai:menu/Define Perspective Grid` |
| AI-DEFINEGRID-009 | 视距 原值 16383 pt | 点 (169.33, 314)，Ctrl+A，键入 -99999，按 Tab | Tab 前 -99999，Tab 后 1 pt。 | define-grid-input-tab-2-minus99999.png | `ai:menu/Define Perspective Grid` |
| AI-DEFINEGRID-010 | 水平高度 原值 250 pt | 点 (169.33, 344.67)，Ctrl+A，键入 99999，按 Tab | Tab 前 99999，Tab 后 16383 pt。 | define-grid-input-tab-3-99999.png | `ai:menu/Define Perspective Grid` |
| AI-DEFINEGRID-011 | 水平高度 原值 16383 pt | 点 (169.33, 344.67)，Ctrl+A，键入 -99999，按 Tab | Tab 前 -99999，Tab 后 -16383 pt。 | define-grid-input-tab-3-minus99999.png | `ai:menu/Define Perspective Grid` |
| AI-DEFINEGRID-012 | 不透明度 原值 50% | 点 (349.33, 544.67)，Ctrl+A，键入 99999，按 Tab | Tab 前 99999，Tab 后 100%。 | define-grid-input-tab-6-99999.png | `ai:menu/Define Perspective Grid` |
| AI-DEFINEGRID-013 | 不透明度 原值 100% | 点 (349.33, 544.67)，Ctrl+A，键入 -99999，按 Tab | Tab 前 -99999，Tab 后 0%。 | define-grid-input-tab-6-minus99999.png | `ai:menu/Define Perspective Grid` |
