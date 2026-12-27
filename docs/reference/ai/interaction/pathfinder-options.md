# 路径查找器选项（Pathfinder Options）

Illustrator 2026 30.1.0（136R） · Windows 11 专业版 26200 x64 · 简体中文 · 3840 × 2160，150% · 2026-12-27

4 条实测。已测打开、初值、输入失焦与 Esc 取消。未验证提交结果、撤销及复选框联动。

坐标和尺寸均为系统缩放 100% 的 px，由实测物理像素除以 1.5，保留至多两位小数。矩形为左、上、宽、高。以各截图左上角为原点。画布缩放不影响界面读数。 [结构化数据](pathfinder-options.json) 逐状态列出原生文本框和可见内容分组。可见内容为像素边界，点击热区另测。

## 复测

| 编号 | 起始状态 | 操作 | 结果 | 清单 ID |
|---|---|---|---|---|
| AI-PATHFINDEROPT-001 | RGB，1200 × 720 pt，画布 47.06%。选中无描边的红色矩形，160 × 100 pt | 点窗口 ▸ 路径查找器 ▸ 面板菜单 ▸ 路径查找器选项 | 路径查找器选项，外框 346 × 208.67。精度为 0.0283 pt，两个复选框均未选。 | `ai:panel/AdobePathfinderPalette1`、`ai:menu/AdobePathfinderPalette1` |
| AI-PATHFINDEROPT-002 | 对话框打开 | 按 Esc | 对话框关闭，回到同一文档。 | `ai:panel/AdobePathfinderPalette1`、`ai:menu/AdobePathfinderPalette1` |

子控件没有单列清单 ID。

## 外观

| 状态 | 宽 × 高 | 本机截图名 | 原生字段字体高度 |
|---|---|---|---|
| 打开 | 346 × 208.67 | pathfinder-options.png | 13.33 |

### 布局

- 本次窗口没有调整大小样式。自绘文字按可见高度记，确切字号没看清。
- 常见界面色有#323232、#F3F3F3、#CDCDCD、#0078D4、#FCFCFC、#808080。
- 原生编辑区按上边、左边排序。(84.67, 54, 64.67, 16)。字体为宋体。
- 入口见[路径查找器面板](pathfinder.md)。点标签栏右端的面板菜单。菜单中的该条命令没有单独的清单 ID。
- 复选框上下间距约 25。底部最左是默认值，右侧为确定和取消。

### 控件

矩形量到可见边界，精度约 1 px。字段单位照界面，数值为本次打开时所见。

英文为对照译名。截图和控件读数来自简体中文版。

| 控件 | 英文对照 | 左、上、宽、高 | 打开时 |
|---|---|---|---|
| 精度 | Precision | 81.33, 52, 71.33, 21.33 | 0.0283 pt，全选 |
| 删除冗余点 | Remove Redundant Points | 23.33, 84, 12, 12 | 未选 |
| 分割和轮廓将删除未上色图稿 | Divide and Outline Will Remove Unpainted Artwork | 23.33, 108.67, 12, 12 | 未选 |
| 默认值 | Defaults | 22, 144.67, 92.67, 26 | 可用，未点 |
| 确定 | OK | 134, 144.67, 92.67, 26 | 粗框 |
| 取消 | Cancel | 231.33, 144.67, 92.67, 26 | 可用 |

## 键入和失焦

用 1200 × 720 pt 的 RGB 测试图稿，画布 47.06%。单选 160 × 100 pt 的矩形 A，从路径查找器打开面板菜单。面板菜单中点 (98, 67.33) 打开。点各编辑区中心，确认焦点后按 Ctrl+A，输入不带单位的数字。按 Tab 前后均读原生字段。先试正数，再试负数。每次失焦都没有警告。最后按 Esc 退出。坐标均由系统 150% 除以 1.5，原点分别为菜单、对话框左上角。

打开时 pathfinder-options-input.png，最后一次 Tab 后 pathfinder-options-input-after.png。下表限于本次输入和失焦。

默认显示 0.0283 pt。输入 99999 后移出焦点，改成 100 pt。接着输入 -99999，变成 0.001 pt。两个结果都自动加上 pt。

| 编号 | 起始状态 | 操作 | 结果 | 清单 ID |
|---|---|---|---|---|
| AI-PATHFINDEROPT-003 | 精度 原值 0.0283 pt | 点 (116.67, 62)，Ctrl+A，输入 99999，按 Tab | Tab 前 99999，Tab 后 100 pt。 | `ai:panel/AdobePathfinderPalette1`、`ai:menu/AdobePathfinderPalette1` |
| AI-PATHFINDEROPT-004 | 精度 原值 100 pt | 点 (116.67, 62)，Ctrl+A，输入 -99999，按 Tab | Tab 前 -99999，Tab 后 0.001 pt。 | `ai:panel/AdobePathfinderPalette1`、`ai:menu/AdobePathfinderPalette1` |
