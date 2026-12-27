# 计数与修复选项栏范围 · Options

Photoshop 27.3.1 · Windows 11 专业版 26200 · 简体中文 · 2026-12-27。实测 10 条。

6 种工具，10 个数值框，10 次读到范围提示。文档见[选项栏](options.md)的同尺寸 RGB 8 位样本。本轮选中有蓝色矩形的像素层 A，无选区。点入对应输入框，Ctrl+A 全选。每项确认后重新输入原数值或核对已相同的值。未重置工具。前值是这次实机显示，未核实出厂默认值。

范围直接读越界提示。上下限保留提示的小数位。标“整数”表示弹窗明确要求整数。上限后的显示取确认后的输入框。没有逐个试下限、小数步长、换单位或混合单位。英文名为对照译名，未切换英文界面。

计数工具在没有计数点时也会记历史。标记大小从 2 到 10 再回到 2，历史新增两次“设置计数标记大小”。标签大小从 8 到 72 再回到 8，另增两次“设置计数字体大小”。已将测试文档回到操作前的历史状态。

[option-limits-retouch.json](option-limits-retouch.json) 与下表同序。

| 编号 | 前提 | 操作 | 结果 |
| --- | --- | --- | --- |
| PS-LIMITRETOUCH-001 | 计数工具，标记大小为 2 | 在框内全选，键入 9999999，按 Enter | 提示 1–10，整数。按 Enter 确认后显示 10。 |
| PS-LIMITRETOUCH-002 | 计数工具，标签大小为 8 | 在框内全选，键入 9999999，按 Enter | 提示 8–72，整数。按 Enter 确认后显示 72。 |
| PS-LIMITRETOUCH-003 | 污点修复画笔工具，角度为 0° | 在框内全选，键入 9999999，按 Enter | 提示 -180–180 °，整数。按 Enter 确认后显示 180°。 |
| PS-LIMITRETOUCH-004 | 修复画笔工具，角度为 0° | 在框内全选，键入 9999999，按 Enter | 提示 -180–180 °，整数。按 Enter 确认后显示 180°。 |
| PS-LIMITRETOUCH-005 | 修复画笔工具，扩散为 5 | 在框内全选，键入 9999999，按 Enter | 提示 1–7，整数。按 Enter 确认后显示 7。 |
| PS-LIMITRETOUCH-006 | 修补工具，扩散为 5 | 在框内全选，键入 9999999，按 Enter | 提示 1–7，整数。按 Enter 确认后显示 7。 |
| PS-LIMITRETOUCH-007 | 内容感知移动工具，结构为 4 | 在框内全选，键入 9999999，按 Enter | 提示 1–7，整数。按 Enter 确认后显示 7。 |
| PS-LIMITRETOUCH-008 | 内容感知移动工具，颜色为 0 | 在框内全选，键入 9999999，按 Enter | 提示 0–10，整数。按 Enter 确认后显示 10。 |
| PS-LIMITRETOUCH-009 | 红眼工具，瞳孔大小为 50% | 在框内全选，键入 9999999，按 Enter | 提示 1–100 %，整数。按 Enter 确认后显示 100%。 |
| PS-LIMITRETOUCH-010 | 红眼工具，变暗量为 50% | 在框内全选，键入 9999999，按 Enter | 提示 1–100 %，整数。按 Enter 确认后显示 100%。 |

覆盖 `ps:tool/countTool`、`ps:panel/static.options`、`ps:tool/spotHealingBrushTool`、`ps:tool/magicStampTool`、`ps:tool/patchSelection`、`ps:tool/recomposeSelection`、`ps:tool/redEyeTool`。

## 提示和确认后的值

| 编号 | 工具 | 字段 | 提示范围 | 显示 | 本机提示截图 |
| --- | --- | --- | --- | --- | --- |
| PS-LIMITRETOUCH-001 | Count | Marker Size | 1–10，整数 | 10 | limit-countTool-1.png |
| PS-LIMITRETOUCH-002 | Count | Label Size | 8–72，整数 | 72 | limit-countTool-2.png |
| PS-LIMITRETOUCH-003 | Spot Healing Brush | Angle | -180–180 °，整数 | 180° | limit-spotHealingBrushTool-1.png |
| PS-LIMITRETOUCH-004 | Healing Brush | Angle | -180–180 °，整数 | 180° | limit-magicStampTool-1.png |
| PS-LIMITRETOUCH-005 | Healing Brush | Diffusion | 1–7，整数 | 7 | limit-magicStampTool-2.png |
| PS-LIMITRETOUCH-006 | Patch | Diffusion | 1–7，整数 | 7 | limit-patchSelection-1.png |
| PS-LIMITRETOUCH-007 | Content-Aware Move | Structure | 1–7，整数 | 7 | limit-recomposeSelection-1.png |
| PS-LIMITRETOUCH-008 | Content-Aware Move | Color | 0–10，整数 | 10 | limit-recomposeSelection-2.png |
| PS-LIMITRETOUCH-009 | Red Eye | Pupil Size | 1–100 %，整数 | 100% | limit-redEyeTool-1.png |
| PS-LIMITRETOUCH-010 | Red Eye | Darken Amount | 1–100 %，整数 | 100% | limit-redEyeTool-2.png |

## 警告窗口

原点为各自弹窗左上角。144 DPI 换算到 100%。由左至右为警告图标和文字，下方只有确定。每张弹窗的尺寸、颜色、字高和控件矩形见 JSON 的 layout。确认后的选项栏截图在 afterView，文件名以 -post.png 结尾。弹窗不能据此判定最窄或最宽尺寸。下面列第一张弹窗的控件。

| 种类 | 控件 | 左、上、宽、高（100% px） | 启用 | 字号（px） |
| --- | --- | --- | --- | --- |
| Static | 警告图标 | 17.33, 40.0, 32.0, 32.0 | 是 | 没看清 |
| Static | 范围说明 | 64.0, 40.0, 252.67, 30.0 | 是 | 12.0 |
| Button | 确定 | 129.33, 88.0, 84.0, 22.0 | 是 | 12.0 |
