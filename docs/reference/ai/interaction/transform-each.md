# 分别变换（Transform Each）

Illustrator 2026 30.1.0（136R） · Windows 11 专业版 26200 x64 · 简体中文 · 3840 × 2160，150% · 2026-12-27

13 条实测。已测初值、输入失焦和 Esc 取消。未测确定后的结果与撤销。

坐标和尺寸均为系统缩放 100% 的 px，由实测物理像素除以 1.5，保留至多两位小数。矩形为左、上、宽、高。以各截图左上角为原点。画布缩放不影响界面读数。 [结构化数据](transform-each.json) 逐状态列出原生文本框和可见内容分组。可见内容为像素边界，点击热区另测。

## 复测

| 编号 | 起始状态 | 操作 | 结果 | 清单 ID |
|---|---|---|---|---|
| AI-EACH-001 | RGB，1200 × 720 pt，画布 47.06%。选中无描边的红色矩形，160 × 100 pt | 点对象 ▸ 变换 ▸ 分别变换 | 分别变换，外框 432.67 × 621.33。水平和垂直缩放均为 100%，链接断开，参考点在中心。 | `ai:menu/Transform3` |
| AI-EACH-002 | 对话框打开 | 按 Esc | 对话框关闭，回到同一文档。 | `ai:menu/Transform3` |

子控件没有单列清单 ID。

## 外观

| 状态 | 宽 × 高 | 本机截图名 | 原生字段字体高度 |
|---|---|---|---|
| 打开 | 432.67 × 621.33 | transform-each.png | 13.33 |

### 布局

- 本次窗口没有调整大小样式。自绘文字按可见高度记，确切字号没看清。
- 常见界面色有#323232、#F3F3F3、#262626、#2A2A2A、#2E2E2E、#FCFCFC。
- 原生编辑区按上边、左边排序。(249.33, 79.33, 70.67, 15.33)、(249.33, 114, 70.67, 16)、(269.33, 189.33, 70.67, 15.33)、(269.33, 224, 70.67, 16)、(135.33, 307.33, 52, 15.33)。字体为宋体。
- 缩放、移动、旋转、选项四框左 22.67，右 410。上边约 59.33、169.33、279.33、370。缩放滑杆 x 92 至 240，移动滑杆 x 92 至 260。选项左右列相距 216，参考点上方横线在 y 489。预览与复制在同一行。

### 控件

矩形量到可见边界，精度约 1 px。字段单位照界面，数值为本次打开时所见。

英文为对照译名。截图和控件读数来自简体中文版。

| 控件 | 英文对照 | 左、上、宽、高 | 打开时 |
|---|---|---|---|
| 水平缩放 | Horizontal scale | 246, 76.67, 77.33, 20.67 | 100%，全选 |
| 垂直缩放 | Vertical scale | 246, 112, 77.33, 20 | 100% |
| 约束比例 | Constrain Proportions | 368, 96, 16.67, 16.67 | 断链 |
| 水平移动 | Horizontal move | 266, 186.67, 77.33, 20.67 | 0 pt |
| 垂直移动 | Vertical move | 266, 222, 77.33, 20 | 0 pt |
| 旋转盘 | Rotation dial | 91.33, 297.33, 34.67, 34.67 | 向右 |
| 角度 | Angle | 132, 304.67, 58.67, 20 | 0° |
| 变换对象 | Transform Objects | 33.33, 388.67, 12, 12 | 已选 |
| 变换图案 | Transform Patterns | 33.33, 413.33, 12, 12 | 未选 |
| 缩放描边和效果 | Scale Strokes & Effects | 33.33, 438.67, 12, 12 | 未选 |
| 缩放圆角 | Scale Corners | 33.33, 464, 12, 12 | 未选 |
| 镜像 X | Reflect X | 249.33, 388.67, 12, 12 | 未选 |
| 镜像 Y | Reflect Y | 249.33, 413.33, 12, 12 | 未选 |
| 随机 | Random | 249.33, 438.67, 12, 12 | 未选 |
| 参考点 | Reference Point | 32, 500, 19.33, 19.33 | 九点，中心选中 |
| 预览 | Preview | 23.33, 564, 12, 12 | 已选 |
| 复制 | Copy | 109.33, 558, 92, 26 | 可用 |
| 确定 | OK | 221.33, 558, 92, 26 | 粗框 |
| 取消 | Cancel | 318, 558, 92, 26 | 可用 |

## 键入和失焦

沿用 001 的画板。仅选中红色矩形 A，左上角 (180, 140) pt，160 × 100 pt，无描边。画布显示 47.06%（脚本 View.zoom = 1）。每次点框内原生编辑区中心，确认焦点后按 Ctrl+A，键入数字，再按 Tab。先读取 Tab 前的文本，再读取焦点移出后的值。最后按 Esc，仍选中 A，四个测试对象的位置和尺寸未变。

打开时 transform-each-input.png，最后一次 Tab 后 transform-each-input-after.png。坐标相对对话框左上角，按系统 100% 的 px 表示。

约束比例保持断开。水平和垂直缩放各从 100% 开始，失焦后显示 4000% 或 -4000%。两项移动从 0 pt 开始，显示 4000 pt 或 -4000 pt。角度显示 360° 或 -360°，没有折回 0°。

本组输入失焦时均未弹出警告。

| 编号 | 起始状态 | 操作 | 结果 | 本机截图 | 清单 ID |
|---|---|---|---|---|---|
| AI-EACH-003 | 预览已勾选 | 点预览 (29.33, 570) | 勾选消失。以下输入期间保持未选。 | transform-each-input-no-preview.png | `ai:menu/Transform3` |
| AI-EACH-004 | 水平缩放 原值 100% | 点 (284.67, 86.67)，Ctrl+A，键入 99999，按 Tab | Tab 前 99999，Tab 后 4000%。 | transform-each-input-tab-0-99999.png | `ai:menu/Transform3` |
| AI-EACH-005 | 水平缩放 原值 4000% | 点 (284.67, 86.67)，Ctrl+A，键入 -99999，按 Tab | Tab 前 -99999，Tab 后 -4000%。 | transform-each-input-tab-0-minus99999.png | `ai:menu/Transform3` |
| AI-EACH-006 | 垂直缩放 原值 100% | 点 (284.67, 122)，Ctrl+A，键入 99999，按 Tab | Tab 前 99999，Tab 后 4000%。 | transform-each-input-tab-1-99999.png | `ai:menu/Transform3` |
| AI-EACH-007 | 垂直缩放 原值 4000% | 点 (284.67, 122)，Ctrl+A，键入 -99999，按 Tab | Tab 前 -99999，Tab 后 -4000%。 | transform-each-input-tab-1-minus99999.png | `ai:menu/Transform3` |
| AI-EACH-008 | 水平移动 原值 0 pt | 点 (304.67, 196.67)，Ctrl+A，键入 99999，按 Tab | Tab 前 99999，Tab 后 4000 pt。 | transform-each-input-tab-2-99999.png | `ai:menu/Transform3` |
| AI-EACH-009 | 水平移动 原值 4000 pt | 点 (304.67, 196.67)，Ctrl+A，键入 -99999，按 Tab | Tab 前 -99999，Tab 后 -4000 pt。 | transform-each-input-tab-2-minus99999.png | `ai:menu/Transform3` |
| AI-EACH-010 | 垂直移动 原值 0 pt | 点 (304.67, 232)，Ctrl+A，键入 99999，按 Tab | Tab 前 99999，Tab 后 4000 pt。 | transform-each-input-tab-3-99999.png | `ai:menu/Transform3` |
| AI-EACH-011 | 垂直移动 原值 4000 pt | 点 (304.67, 232)，Ctrl+A，键入 -99999，按 Tab | Tab 前 -99999，Tab 后 -4000 pt。 | transform-each-input-tab-3-minus99999.png | `ai:menu/Transform3` |
| AI-EACH-012 | 角度 原值 0° | 点 (161.33, 314.67)，Ctrl+A，键入 99999，按 Tab | Tab 前 99999，Tab 后 360°。 | transform-each-input-tab-4-99999.png | `ai:menu/Transform3` |
| AI-EACH-013 | 角度 原值 360° | 点 (161.33, 314.67)，Ctrl+A，键入 -99999，按 Tab | Tab 前 -99999，Tab 后 -360°。 | transform-each-input-tab-4-minus99999.png | `ai:menu/Transform3` |
