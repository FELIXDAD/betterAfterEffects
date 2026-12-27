# 拼合透明度（Flatten Transparency）

Illustrator 2026 30.1.0（136R） · Windows 11 专业版 26200 x64 · 简体中文 · 3840 × 2160，150% · 2026-12-27

8 条实测。已测初值、输入失焦和 Esc 取消。未执行拼合，未存储预设。

坐标和尺寸均为系统缩放 100% 的 px，由实测物理像素除以 1.5，保留至多两位小数。矩形为左、上、宽、高。以各截图左上角为原点。画布缩放不影响界面读数。 [结构化数据](flatten-transparency.json) 逐状态列出原生文本框和可见内容分组。可见内容为像素边界，点击热区另测。

## 复测

| 编号 | 起始状态 | 操作 | 结果 | 清单 ID |
|---|---|---|---|---|
| AI-OBJFLAT-001 | RGB，1200 × 720 pt，画布 47.06%。选中无描边的红色矩形，160 × 100 pt | 点对象 ▸ 拼合透明度 | 拼合透明度，外框 452 × 472.67。中分辨率，栅格 / 矢量平衡 75，保留叠印和专色。 | `ai:menu/Flatten Transparency` |
| AI-OBJFLAT-002 | 对话框打开 | 按 Esc | 对话框关闭，回到同一文档。 | `ai:menu/Flatten Transparency` |

子控件没有单列清单 ID。

## 外观

| 状态 | 宽 × 高 | 本机截图名 | 原生字段字体高度 |
|---|---|---|---|
| 打开 | 452 × 472.67 | flatten-transparency.png | 13.33 |

### 布局

- 本次窗口没有调整大小样式。自绘文字按可见高度记，确切字号没看清。
- 常见界面色有#323232、#F3F3F3、#262626、#393939、#2A2A2A、#CDCDCD。
- 原生编辑区按上边、左边排序。(385.33, 85.33, 32, 15.33)、(184.67, 125.33, 72.67, 15.33)、(184.67, 156, 72.67, 16)。字体为宋体。
- 预设分组下沿约 290。其下两个复选框与预览左对齐。两条信息在 y 358、379 附近，提醒透明区域会影响叠印，专色拼合结果可用叠印预览检查。

### 控件

矩形量到可见边界，精度约 1 px。字段单位照界面，数值为本次打开时所见。

英文为对照译名。截图和界面读数来自简体中文版。

| 控件 | 英文对照 | 左、上、宽、高 | 打开时 |
|---|---|---|---|
| 预设 | Preset | 91.33, 52, 194, 21.33 | [ 中分辨率 ]，蓝框 |
| 栅格 / 矢量平衡 | Raster/Vector Balance | 182.67, 86.67, 193.33, 13.33 | 左栅格、右矢量 |
| 平衡值 | Balance value | 382.67, 82.67, 38, 20.67 | 75 |
| 线稿图和文本分辨率 | Line Art and Text Resolution | 182.67, 122.67, 96, 21.33 | 300 ppi |
| 渐变和网格分辨率 | Gradient and Mesh Resolution | 182.67, 154, 96, 21.33 | 150 ppi |
| 将所有文本转换为轮廓 | Convert All Text to Outlines | 33.33, 186, 12, 12 | 未选 |
| 将所有描边转换为轮廓 | Convert All Strokes to Outlines | 33.33, 210.67, 12, 12 | 已选 |
| 剪切复杂区域 | Clip Complex Regions | 33.33, 236, 12, 12 | 已选 |
| 消除栅格锯齿 | Anti-alias Rasters | 33.33, 261.33, 12, 12 | 未选 |
| 保留 Alpha 透明度 | Preserve Alpha Transparency | 23.33, 300.67, 12, 12 | 未选 |
| 保留叠印和专色 | Preserve Overprints and Spot Colors | 23.33, 325.33, 12, 12 | 已选 |
| 预览 | Preview | 23.33, 416, 12, 12 | 未选 |
| 存储预设… | Save Preset... | 99.33, 408.67, 121.33, 27.33 | 可用 |
| 确定 | OK | 241.33, 408.67, 92.67, 26 | 粗框 |
| 取消 | Cancel | 338, 408.67, 92.67, 26 | 可用 |

## 键入和失焦

沿用 001 的画板。仅选中红色矩形 A，左上角 (180, 140) pt，160 × 100 pt，无描边。画布显示 47.06%（脚本 View.zoom = 1）。每次点框内原生编辑区中心，确认焦点后按 Ctrl+A，键入数字，再按 Tab。先读取 Tab 前的文本，再读取焦点移出后的值。最后按 Esc，仍选中 A，四个测试对象的位置和尺寸未变。

打开时 flatten-transparency-input.png，最后一次 Tab 后 flatten-transparency-input-after.png。坐标相对对话框左上角，按系统 100% 的 px 表示。

从中分辨率预设开始，预览未选。平衡值从 75 变成 100 时，预设改为自定。剪切复杂区域取消勾选并灰显。平衡值变成 0 时，转换文本和转换描边也灰显，转换描边的勾选也消失。两项分辨率的越界输入均回到 9600 或 1，ppi 在框外。

本组输入失焦时均未弹出警告。

| 编号 | 起始状态 | 操作 | 结果 | 本机截图 | 清单 ID |
|---|---|---|---|---|---|
| AI-OBJFLAT-003 | 平衡值 原值 75 | 点 (401.33, 92.67)，Ctrl+A，键入 99999，按 Tab | Tab 前 99999，Tab 后 100。 | flatten-transparency-input-tab-0-99999.png | `ai:menu/Flatten Transparency` |
| AI-OBJFLAT-004 | 平衡值 原值 100 | 点 (401.33, 92.67)，Ctrl+A，键入 -99999，按 Tab | Tab 前 -99999，Tab 后 0。 | flatten-transparency-input-tab-0-minus99999.png | `ai:menu/Flatten Transparency` |
| AI-OBJFLAT-005 | 线稿图和文本分辨率 原值 300 | 点 (220.67, 132.67)，Ctrl+A，键入 99999，按 Tab | Tab 前 99999，Tab 后 9600。 | flatten-transparency-input-tab-1-99999.png | `ai:menu/Flatten Transparency` |
| AI-OBJFLAT-006 | 线稿图和文本分辨率 原值 9600 | 点 (220.67, 132.67)，Ctrl+A，键入 -99999，按 Tab | Tab 前 -99999，Tab 后 1。 | flatten-transparency-input-tab-1-minus99999.png | `ai:menu/Flatten Transparency` |
| AI-OBJFLAT-007 | 渐变和网格分辨率 原值 150 | 点 (220.67, 164)，Ctrl+A，键入 99999，按 Tab | Tab 前 99999，Tab 后 9600。 | flatten-transparency-input-tab-2-99999.png | `ai:menu/Flatten Transparency` |
| AI-OBJFLAT-008 | 渐变和网格分辨率 原值 9600 | 点 (220.67, 164)，Ctrl+A，键入 -99999，按 Tab | Tab 前 -99999，Tab 后 1。 | flatten-transparency-input-tab-2-minus99999.png | `ai:menu/Flatten Transparency` |
