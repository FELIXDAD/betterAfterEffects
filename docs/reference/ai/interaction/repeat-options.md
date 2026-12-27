# 重复图选项（Repeat Options）

Illustrator 2026 30.1.0（136R） · Windows 11 专业版 26200 x64 · 简体中文 · 3840 × 2160，150% · 2026-12-27

12 条实测。已测初值、输入失焦和 Esc 取消。未测径向页的空白框、确认和撤销。

坐标和尺寸均为系统缩放 100% 的 px，由实测物理像素除以 1.5，保留至多两位小数。矩形为左、上、宽、高。以各截图左上角为原点。画布缩放不影响界面读数。 [结构化数据](repeat-options.json) 逐状态列出原生文本框和可见内容分组。可见内容为像素边界，点击热区另测。

## 复测

| 编号 | 起始状态 | 操作 | 结果 | 清单 ID |
|---|---|---|---|---|
| AI-REPEAT-001 | RGB，1200 × 720 pt，画布 47.06%。选中无描边的红色矩形，160 × 100 pt | 点对象 ▸ 重复 ▸ 选项 | 打开重复图选项。数量 8，右侧框空。 | `ai:menu/Repeat Art Options` |
| AI-REPEAT-002 | 径向，对话框保持打开 | 点 (158.67,60) | 两个间距均为 10 pt。显示网格类型和翻转行、列。 | `ai:menu/Repeat Art Options` |
| AI-REPEAT-003 | 网格，对话框保持打开 | 点 (206,60) | 面板上部只留角度框，显示 90°。 | `ai:menu/Repeat Art Options` |
| AI-REPEAT-004 | 镜像，对话框保持打开 | 按 Esc | 关闭窗口，回到同一文档。 | `ai:menu/Repeat Art Options` |

子控件没有单列清单 ID。

## 外观

| 状态 | 宽 × 高 | 本机截图名 | 原生字段字体高度 |
|---|---|---|---|
| 径向 | 318 × 335.33 | repeat-options.png | 13.33 |
| 网格 | 318 × 335.33 | repeat-options-grid.png | 13.33 |
| 镜像 | 318 × 335.33 | repeat-options-mirror.png | 13.33 |

### 共用外观

- 底色 #323232。三页按钮在 (89.33,50,140,21.33)，页签宽约 46.67。当前项深底亮蓝字。
- 内容框 (27.33,71.33,264,185.33)。底部左至右是灰显的已选预览、确定、取消。
- 从普通矩形打开时的数值仅代表本次会话。

### 径向

英文为对照译名。截图和控件读数来自简体中文版。

| 控件 | 英文对照 | 左、上、宽、高 | 打开时 |
|---|---|---|---|
| 径向、网格、镜像 | Radial, Grid, Mirror | 89.33, 50, 140, 21.33 | 径向选中 |
| 数量 | Amount | 63.33, 86, 63.33, 21.33 | 8，全选 |
| 圆形示意后的数值框 | Value after circular diagram | 186.67, 86, 76, 21.33 | 空 |
| 反向重叠 | Reverse Overlap | 43.33, 128, 12, 12 | 未选 |
| 预览 | Preview | 28, 288, 12, 12 | 已选，灰显 |
| 确定 | OK | 102, 282, 92.67, 26 | 粗框 |
| 取消 | Cancel | 199.33, 282, 92.67, 26 | 可用 |

### 网格

| 控件 | 英文对照 | 左、上、宽、高 | 打开时 |
|---|---|---|---|
| 横向间距 | Horizontal spacing | 63.33, 86, 76, 21.33 | 10 pt |
| 纵向间距 | Vertical spacing | 200, 86, 76.67, 21.33 | 10 pt |
| 网格类型 | Grid Type | 202, 126.67, 74.67, 24.67 | 三选一，第一项选中 |
| 翻转行 | Flip Row | 214, 170.67, 62.67, 26.67 | 左右、上下，均未高亮 |
| 翻转列 | Flip Column | 214, 216.67, 62.67, 26.67 | 左右、上下，均未高亮 |

### 镜像

| 控件 | 英文对照 | 左、上、宽、高 | 打开时 |
|---|---|---|---|
| 镜像角度 | Mirror Angle | 63.33, 86, 63.33, 21.33 | 90°，带下拉箭头 |

## 径向页的输入和失焦

使用 1200 × 720 pt 的 RGB 画板。仅选中红色矩形 A，左上角 (180, 140) pt，160 × 100 pt，无描边。画布显示 47.06%（脚本 View.zoom = 1）。每次点框内原生编辑区中心，确认焦点后按 Ctrl+A，键入数字，再按 Tab。先读取 Tab 前的文本，再读取焦点移出后的值。最后按 Esc，仍选中 A，四个测试对象的位置和尺寸未变。

打开时 repeat-options-input.png，最后一次 Tab 后 repeat-options-input-after.png。坐标相对对话框左上角，按系统 100% 的 px 表示。

仅编辑数量。初值为 8，两次输入后分别回到 100 和 1。圆形示意右侧的框保持空白。

本组输入失焦时均未弹出警告。

| 编号 | 起始状态 | 操作 | 结果 | 本机截图 | 清单 ID |
|---|---|---|---|---|---|
| AI-REPEAT-005 | 数量 原值 8 | 点 (103.33, 96)，Ctrl+A，键入 99999，按 Tab | Tab 前 99999，Tab 后 100。 | repeat-options-input-tab-0-99999.png | `ai:menu/Repeat Art Options` |
| AI-REPEAT-006 | 数量 原值 100 | 点 (103.33, 96)，Ctrl+A，键入 -99999，按 Tab | Tab 前 -99999，Tab 后 1。 | repeat-options-input-tab-0-minus99999.png | `ai:menu/Repeat Art Options` |

## 网格页的输入和失焦

重新打开对话框，点 (158.67, 60) 切换至网格页。使用 1200 × 720 pt 的 RGB 画板。仅选中红色矩形 A，左上角 (180, 140) pt，160 × 100 pt，无描边。画布显示 47.06%（脚本 View.zoom = 1）。每次点框内原生编辑区中心，确认焦点后按 Ctrl+A，键入数字，再按 Tab。先读取 Tab 前的文本，再读取焦点移出后的值。最后按 Esc，仍选中 A，四个测试对象的位置和尺寸未变。

打开时 repeat-options-grid-input.png，最后一次 Tab 后 repeat-options-grid-input-after.png。坐标相对对话框左上角，按系统 100% 的 px 表示。

横向间距和纵向间距初值均为 10 pt。分别输入大数后，两项都能保留正负 16383 pt。

本组输入失焦时均未弹出警告。

| 编号 | 起始状态 | 操作 | 结果 | 本机截图 | 清单 ID |
|---|---|---|---|---|---|
| AI-REPEAT-007 | 横向间距 原值 10 pt | 点 (109.33, 96)，Ctrl+A，键入 99999，按 Tab | Tab 前 99999，Tab 后 16383 pt。 | repeat-options-grid-input-tab-0-99999.png | `ai:menu/Repeat Art Options` |
| AI-REPEAT-008 | 横向间距 原值 16383 pt | 点 (109.33, 96)，Ctrl+A，键入 -99999，按 Tab | Tab 前 -99999，Tab 后 -16383 pt。 | repeat-options-grid-input-tab-0-minus99999.png | `ai:menu/Repeat Art Options` |
| AI-REPEAT-009 | 纵向间距 原值 10 pt | 点 (246.67, 96)，Ctrl+A，键入 99999，按 Tab | Tab 前 99999，Tab 后 16383 pt。 | repeat-options-grid-input-tab-1-99999.png | `ai:menu/Repeat Art Options` |
| AI-REPEAT-010 | 纵向间距 原值 16383 pt | 点 (246.67, 96)，Ctrl+A，键入 -99999，按 Tab | Tab 前 -99999，Tab 后 -16383 pt。 | repeat-options-grid-input-tab-1-minus99999.png | `ai:menu/Repeat Art Options` |

## 镜像页的输入和失焦

重新打开对话框，点 (206, 60) 切换至镜像页。使用 1200 × 720 pt 的 RGB 画板。仅选中红色矩形 A，左上角 (180, 140) pt，160 × 100 pt，无描边。画布显示 47.06%（脚本 View.zoom = 1）。每次点框内原生编辑区中心，确认焦点后按 Ctrl+A，键入数字，再按 Tab。先读取 Tab 前的文本，再读取焦点移出后的值。最后按 Esc，仍选中 A，四个测试对象的位置和尺寸未变。

打开时 repeat-options-mirror-input.png，最后一次 Tab 后 repeat-options-mirror-input-after.png。坐标相对对话框左上角，按系统 100% 的 px 表示。

角度初值为 90°。键入 99999 后显示 360°。接着键入 -99999，回到 0°。同样输入负数时，分别变换的角度框可显示 -360°。

本组输入失焦时均未弹出警告。

| 编号 | 起始状态 | 操作 | 结果 | 本机截图 | 清单 ID |
|---|---|---|---|---|---|
| AI-REPEAT-011 | 镜像角度 原值 90° | 点 (85.33, 96)，Ctrl+A，键入 99999，按 Tab | Tab 前 99999，Tab 后 360°。 | repeat-options-mirror-input-tab-0-99999.png | `ai:menu/Repeat Art Options` |
| AI-REPEAT-012 | 镜像角度 原值 360° | 点 (85.33, 96)，Ctrl+A，键入 -99999，按 Tab | Tab 前 -99999，Tab 后 0°。 | repeat-options-mirror-input-tab-0-minus99999.png | `ai:menu/Repeat Art Options` |
