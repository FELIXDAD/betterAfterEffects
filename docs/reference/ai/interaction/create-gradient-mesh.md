# 创建渐变网格（Create Gradient Mesh）

Illustrator 2026 30.1.0（136R） · Windows 11 专业版 26200 x64 · 简体中文 · 3840 × 2160，150% · 2026-12-27

9 条实测。已测初值、输入失焦和 Esc 取消。未测确定后的结果与撤销。

坐标和尺寸均为系统缩放 100% 的 px，由实测物理像素除以 1.5，保留至多两位小数。矩形为左、上、宽、高。以各截图左上角为原点。画布缩放不影响界面读数。 [结构化数据](create-gradient-mesh.json) 逐状态列出原生文本框和可见内容分组。可见内容为像素边界，点击热区另测。

## 复测

| 编号 | 起始状态 | 操作 | 结果 | 清单 ID |
|---|---|---|---|---|
| AI-CREATEMESH-001 | RGB，1200 × 720 pt，画布 47.06%。选中无描边的红色矩形，160 × 100 pt | 点对象 ▸ 创建渐变网格 | 创建渐变网格，外框 320.67 × 251.33。4 行 4 列，外观为平淡色，预览打开。 | `ai:menu/make mesh` |
| AI-CREATEMESH-002 | 对话框打开 | 按 Esc | 对话框关闭，回到同一文档。 | `ai:menu/make mesh` |

子控件没有单列清单 ID。

## 外观

| 状态 | 宽 × 高 | 本机截图名 | 原生字段字体高度 |
|---|---|---|---|
| 打开 | 320.67 × 251.33 | create-gradient-mesh.png | 13.33 |

### 布局

- 本次窗口没有调整大小样式。自绘文字按可见高度记，确切字号没看清。
- 常见界面色有#323232、#F3F3F3、#262626、#2A2A2A、#FCFCFC、#CDCDCD。
- 原生编辑区按上边、左边排序。(84.67, 54, 45.33, 16)、(84.67, 85.33, 45.33, 15.33)、(84.67, 147.33, 51.33, 15.33)。字体为宋体。
- 四行输入区均左对齐在 81.33，行距约 31。

### 控件

矩形量到可见边界，精度约 1 px。字段单位照界面，数值为本次打开时所见。

英文为对照译名。截图和界面读数来自简体中文版。

| 控件 | 英文对照 | 左、上、宽、高 | 打开时 |
|---|---|---|---|
| 行数 | Rows | 81.33, 52, 52, 21.33 | 4，全选 |
| 列数 | Columns | 81.33, 82.67, 52, 21.33 | 4 |
| 外观 | Appearance | 81.33, 114, 77.33, 21.33 | 平淡色 |
| 高光 | Highlight | 81.33, 144.67, 58, 21.33 | 100% |
| 预览 | Preview | 23.33, 194, 12, 12 | 已选 |
| 确定 | OK | 109.33, 188, 92.67, 26 | 粗框 |
| 取消 | Cancel | 206, 188, 92.67, 26 | 可用 |

## 键入和失焦

沿用 001 的画板。仅选中红色矩形 A，左上角 (180, 140) pt，160 × 100 pt，无描边。画布显示 47.06%（脚本 View.zoom = 1）。每次点框内原生编辑区中心，确认焦点后按 Ctrl+A，键入数字，再按 Tab。先读取 Tab 前的文本，再读取焦点移出后的值。最后按 Esc，仍选中 A，四个测试对象的位置和尺寸未变。

打开时 create-gradient-mesh-input.png，最后一次 Tab 后 create-gradient-mesh-input-after.png。坐标相对对话框左上角，按系统 100% 的 px 表示。

外观保持平淡色。行列初值与封套网格相同，都是 4。行列越界时分别回到 50 或 1。高光初值为 100%，失焦后显示 100% 或 0%。

本组输入失焦时均未弹出警告。

| 编号 | 起始状态 | 操作 | 结果 | 本机截图 | 清单 ID |
|---|---|---|---|---|---|
| AI-CREATEMESH-003 | 预览已勾选 | 点预览 (29.33, 200) | 勾选消失。以下输入期间保持未选。 | create-gradient-mesh-input-no-preview.png | `ai:menu/make mesh` |
| AI-CREATEMESH-004 | 行数 原值 4 | 点 (107.33, 62)，Ctrl+A，键入 99999，按 Tab | Tab 前 99999，Tab 后 50。 | create-gradient-mesh-input-tab-0-99999.png | `ai:menu/make mesh` |
| AI-CREATEMESH-005 | 行数 原值 50 | 点 (107.33, 62)，Ctrl+A，键入 -99999，按 Tab | Tab 前 -99999，Tab 后 1。 | create-gradient-mesh-input-tab-0-minus99999.png | `ai:menu/make mesh` |
| AI-CREATEMESH-006 | 列数 原值 4 | 点 (107.33, 92.67)，Ctrl+A，键入 99999，按 Tab | Tab 前 99999，Tab 后 50。 | create-gradient-mesh-input-tab-1-99999.png | `ai:menu/make mesh` |
| AI-CREATEMESH-007 | 列数 原值 50 | 点 (107.33, 92.67)，Ctrl+A，键入 -99999，按 Tab | Tab 前 -99999，Tab 后 1。 | create-gradient-mesh-input-tab-1-minus99999.png | `ai:menu/make mesh` |
| AI-CREATEMESH-008 | 高光 原值 100% | 点 (110, 154.67)，Ctrl+A，键入 99999，按 Tab | Tab 前 99999，Tab 后 100%。 | create-gradient-mesh-input-tab-2-99999.png | `ai:menu/make mesh` |
| AI-CREATEMESH-009 | 高光 原值 100% | 点 (110, 154.67)，Ctrl+A，键入 -99999，按 Tab | Tab 前 -99999，Tab 后 0%。 | create-gradient-mesh-input-tab-2-minus99999.png | `ai:menu/make mesh` |
