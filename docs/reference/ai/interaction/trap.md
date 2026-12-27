# 路径查找器陷印（Pathfinder Trap）

Illustrator 2026 30.1.0（136R） · Windows 11 专业版 26200 x64 · 简体中文 · 3840 × 2160，150% · 2026-12-27

8 条实测。已测打开、初值、输入失焦与 Esc 取消。未验证提交结果、撤销及复选框联动。

坐标和尺寸均为系统缩放 100% 的 px，由实测物理像素除以 1.5，保留至多两位小数。矩形为左、上、宽、高。以各截图左上角为原点。画布缩放不影响界面读数。 [结构化数据](trap.json) 逐状态列出原生文本框和可见内容分组。可见内容为像素边界，点击热区另测。

## 复测

| 编号 | 起始状态 | 操作 | 结果 | 清单 ID |
|---|---|---|---|---|
| AI-PATHTRAP-001 | 画布 47.06%，1200 × 720 pt RGB，选中红蓝两个不相交的实色矩形 | 点窗口 ▸ 路径查找器 ▸ 面板菜单 ▸ 陷印 | 路径查找器陷印，外框 346 × 355.33。粗细 0.25 pt 全选，高度 / 宽度 100%，色调减淡 40%。 | `ai:panel/AdobePathfinderPalette1`、`ai:menu/AdobePathfinderPalette1` |
| AI-PATHTRAP-002 | 对话框打开 | 按 Esc | 对话框关闭，回到同一文档。 | `ai:panel/AdobePathfinderPalette1`、`ai:menu/AdobePathfinderPalette1` |

子控件没有单列清单 ID。

## 外观

| 状态 | 宽 × 高 | 本机截图名 | 原生字段字体高度 |
|---|---|---|---|
| 打开 | 346 × 355.33 | trap.png | 13.33 |

### 布局

- 本次窗口没有调整大小样式。自绘文字按可见高度记，确切字号没看清。
- 常见界面色有#323232、#F3F3F3、#262626、#2A2A2A、#2E2E2E、#CDCDCD。
- 原生编辑区按上边、左边排序。(133.33, 79.33, 52, 15.33)、(133.33, 110, 52, 16)、(133.33, 141.33, 52, 15.33)。字体为宋体。
- 入口见[路径查找器面板](pathfinder.md)。点标签栏右端的面板菜单。菜单中的该条命令没有单独的清单 ID。
- 设置组和选项组左边均为 x 22.67。数值行中心距 31.33 左右，两个复选框相隔约 25.33。窗口下方没有预览框。

### 控件

矩形量到可见边界，精度约 1 px。字段单位照界面，数值为本次打开时所见。

英文为对照译名。截图和控件读数来自简体中文版。

| 控件 | 英文对照 | 左、上、宽、高 | 打开时 |
|---|---|---|---|
| 设置组 | Settings | 22.67, 59.33, 301.33, 115.33 | 三个数字框 |
| 粗细 | Thickness | 130.67, 76.67, 58, 21.33 | 0.25，pt 在框外 |
| 高度 / 宽度 | Height / Width | 130.67, 108, 58, 21.33 | 100% |
| 色调减淡 | Tint Reduction | 130.67, 139.33, 58, 20.67 | 40% |
| 选项组 | Options | 22.67, 197.33, 301.33, 72.67 | 两个复选框 |
| 印刷色陷印 | Traps with Process Color | 33.33, 216, 12, 12 | 未选 |
| 反向陷印 | Reverse Traps | 33.33, 241.33, 12, 12 | 未选 |
| 默认值 | Defaults | 22, 292, 92.67, 26 | 左下角 |
| 确定 | OK | 135.33, 292, 92.67, 26 | 粗框 |
| 取消 | Cancel | 232, 292, 92.67, 26 | 可用 |

## 键入和失焦

用 1200 × 720 pt 的 RGB 测试图稿，画布 47.06%。选 A 和 B 两个无描边矩形，从路径查找器打开面板菜单。面板菜单中点 (98, 13.33) 打开。点各编辑区中心，确认焦点后按 Ctrl+A，输入不带单位的数字。按 Tab 前后均读原生字段。先试正数，再试负数。每次失焦都没有警告。最后按 Esc 退出。坐标均由系统 150% 除以 1.5，原点分别为菜单、对话框左上角。

打开时 trap-input.png，最后一次 Tab 后 trap-input-after.png。下表限于本次输入和失焦。

失焦后，粗细落在 0.01 与 5000 两端，pt 标在框外。高度 / 宽度落在 25% 与 400% 两端。色调减淡落在 0% 与 100% 两端。两个百分比框会补回百分号。

| 编号 | 起始状态 | 操作 | 结果 | 清单 ID |
|---|---|---|---|---|
| AI-PATHTRAP-003 | 粗细 原值 0.25 | 点 (159.33, 86.67)，Ctrl+A，输入 99999，按 Tab | Tab 前 99999，Tab 后 5000。 | `ai:panel/AdobePathfinderPalette1`、`ai:menu/AdobePathfinderPalette1` |
| AI-PATHTRAP-004 | 粗细 原值 5000 | 点 (159.33, 86.67)，Ctrl+A，输入 -99999，按 Tab | Tab 前 -99999，Tab 后 0.01。 | `ai:panel/AdobePathfinderPalette1`、`ai:menu/AdobePathfinderPalette1` |
| AI-PATHTRAP-005 | 高度 / 宽度 原值 100% | 点 (159.33, 118)，Ctrl+A，输入 99999，按 Tab | Tab 前 99999，Tab 后 400%。 | `ai:panel/AdobePathfinderPalette1`、`ai:menu/AdobePathfinderPalette1` |
| AI-PATHTRAP-006 | 高度 / 宽度 原值 400% | 点 (159.33, 118)，Ctrl+A，输入 -99999，按 Tab | Tab 前 -99999，Tab 后 25%。 | `ai:panel/AdobePathfinderPalette1`、`ai:menu/AdobePathfinderPalette1` |
| AI-PATHTRAP-007 | 色调减淡 原值 40% | 点 (159.33, 148.67)，Ctrl+A，输入 99999，按 Tab | Tab 前 99999，Tab 后 100%。 | `ai:panel/AdobePathfinderPalette1`、`ai:menu/AdobePathfinderPalette1` |
| AI-PATHTRAP-008 | 色调减淡 原值 100% | 点 (159.33, 148.67)，Ctrl+A，输入 -99999，按 Tab | Tab 前 -99999，Tab 后 0%。 | `ai:panel/AdobePathfinderPalette1`、`ai:menu/AdobePathfinderPalette1` |
