# 绘画与图章选项栏范围 · Options

Photoshop 27.3.1 · Windows 11 专业版 26200 · 简体中文 · 2026-12-27。实测 27 条。

8 种工具，27 个数值框，27 次读到范围提示。文档见[选项栏](options.md)的同尺寸 RGB 8 位样本。本轮选中有蓝色矩形的像素层 A，无选区。点入对应输入框，Ctrl+A 全选。每项确认后重新输入原数值或核对已相同的值。未重置工具。前值是这次实机显示，未核实出厂默认值。

范围直接读越界提示。上下限保留提示的小数位。标“整数”表示弹窗明确要求整数。上限后的显示取确认后的输入框。没有逐个试下限、小数步长、换单位或混合单位。英文名为对照译名，未切换英文界面。

[option-limits-paint.json](option-limits-paint.json) 与下表同序。

| 编号 | 前提 | 操作 | 结果 |
| --- | --- | --- | --- |
| PS-LIMITPAINT-001 | 画笔工具，不透明度为 100% | 在框内全选，键入 9999999，按 Enter | 提示 1–100 %，整数。按 Enter 确认后显示 100%。 |
| PS-LIMITPAINT-002 | 画笔工具，流量为 100% | 在框内全选，键入 9999999，按 Enter | 提示 1–100 %，整数。按 Enter 确认后显示 100%。 |
| PS-LIMITPAINT-003 | 画笔工具，角度为 0° | 在框内全选，键入 9999999，按 Enter | 提示 -180–180 °，整数。按 Enter 确认后显示 180°。 |
| PS-LIMITPAINT-004 | 铅笔工具，不透明度为 100% | 在框内全选，键入 9999999，按 Enter | 提示 1–100 %，整数。按 Enter 确认后显示 100%。 |
| PS-LIMITPAINT-005 | 铅笔工具，平滑为 10% | 在框内全选，键入 9999999，按 Enter | 提示 0–100 %，整数。按 Enter 确认后显示 100%。 |
| PS-LIMITPAINT-006 | 铅笔工具，角度值为 0° | 在框内全选，键入 9999999，按 Enter | 提示 -180–180 °，整数。按 Enter 确认后显示 180°。 |
| PS-LIMITPAINT-007 | 颜色替换工具，容差为 30% | 在框内全选，键入 9999999，按 Enter | 提示 1–100 %，整数。按 Enter 确认后显示 100%。 |
| PS-LIMITPAINT-008 | 颜色替换工具，角度为 0° | 在框内全选，键入 9999999，按 Enter | 提示 -180–180 °，整数。按 Enter 确认后显示 180°。 |
| PS-LIMITPAINT-009 | 混合器画笔工具，潮湿为 80% | 在框内全选，键入 9999999，按 Enter | 提示 0–100 %，整数。按 Enter 确认后显示 100%。 |
| PS-LIMITPAINT-010 | 混合器画笔工具，载入为 75% | 在框内全选，键入 9999999，按 Enter | 提示 1–100 %，整数。按 Enter 确认后显示 100%。 |
| PS-LIMITPAINT-011 | 混合器画笔工具，混合为 90% | 在框内全选，键入 9999999，按 Enter | 提示 0–100 %，整数。按 Enter 确认后显示 100%。 |
| PS-LIMITPAINT-012 | 混合器画笔工具，流量为 100% | 在框内全选，键入 9999999，按 Enter | 提示 1–100 %，整数。按 Enter 确认后显示 100%。 |
| PS-LIMITPAINT-013 | 混合器画笔工具，平滑为 10% | 在框内全选，键入 9999999，按 Enter | 提示 0–100 %，整数。按 Enter 确认后显示 100%。 |
| PS-LIMITPAINT-014 | 混合器画笔工具，角度为 0° | 在框内全选，键入 9999999，按 Enter | 提示 -180–180 °，整数。按 Enter 确认后显示 180°。 |
| PS-LIMITPAINT-015 | 仿制图章工具，不透明度为 100% | 在框内全选，键入 9999999，按 Enter | 提示 1–100 %，整数。按 Enter 确认后显示 100%。 |
| PS-LIMITPAINT-016 | 仿制图章工具，流量为 100% | 在框内全选，键入 9999999，按 Enter | 提示 1–100 %，整数。按 Enter 确认后显示 100%。 |
| PS-LIMITPAINT-017 | 仿制图章工具，角度为 0° | 在框内全选，键入 9999999，按 Enter | 提示 -180–180 °，整数。按 Enter 确认后显示 180°。 |
| PS-LIMITPAINT-018 | 图案图章工具，不透明度为 100% | 在框内全选，键入 9999999，按 Enter | 提示 1–100 %，整数。按 Enter 确认后显示 100%。 |
| PS-LIMITPAINT-019 | 图案图章工具，流量为 100% | 在框内全选，键入 9999999，按 Enter | 提示 1–100 %，整数。按 Enter 确认后显示 100%。 |
| PS-LIMITPAINT-020 | 图案图章工具，角度为 0° | 在框内全选，键入 9999999，按 Enter | 提示 -180–180 °，整数。按 Enter 确认后显示 180°。 |
| PS-LIMITPAINT-021 | 历史记录画笔工具，不透明度为 100% | 在框内全选，键入 9999999，按 Enter | 提示 1–100 %，整数。按 Enter 确认后显示 100%。 |
| PS-LIMITPAINT-022 | 历史记录画笔工具，流量为 100% | 在框内全选，键入 9999999，按 Enter | 提示 1–100 %，整数。按 Enter 确认后显示 100%。 |
| PS-LIMITPAINT-023 | 历史记录画笔工具，角度为 0° | 在框内全选，键入 9999999，按 Enter | 提示 -180–180 °，整数。按 Enter 确认后显示 180°。 |
| PS-LIMITPAINT-024 | 历史记录艺术画笔工具，不透明度为 100% | 在框内全选，键入 9999999，按 Enter | 提示 1–100 %，整数。按 Enter 确认后显示 100%。 |
| PS-LIMITPAINT-025 | 历史记录艺术画笔工具，区域为 50 像素 | 在框内全选，键入 9999999，按 Enter | 提示 0–500 px，整数。按 Enter 确认后显示 500 像素。 |
| PS-LIMITPAINT-026 | 历史记录艺术画笔工具，容差为 0% | 在框内全选，键入 9999999，按 Enter | 提示 0–100 %，整数。按 Enter 确认后显示 100%。 |
| PS-LIMITPAINT-027 | 历史记录艺术画笔工具，角度为 0° | 在框内全选，键入 9999999，按 Enter | 提示 -180–180 °，整数。按 Enter 确认后显示 180°。 |

覆盖 `ps:tool/paintbrushTool`、`ps:panel/static.options`、`ps:tool/pencilTool`、`ps:tool/colorReplacementBrushTool`、`ps:tool/wetBrushTool`、`ps:tool/cloneStampTool`、`ps:tool/patternStampTool`、`ps:tool/historyBrushTool`、`ps:tool/artBrushTool`。

## 提示和确认后的值

| 编号 | 工具 | 字段 | 提示范围 | 显示 | 本机提示截图 |
| --- | --- | --- | --- | --- | --- |
| PS-LIMITPAINT-001 | Brush | Opacity | 1–100 %，整数 | 100% | limit-paintbrushTool-1.png |
| PS-LIMITPAINT-002 | Brush | Flow | 1–100 %，整数 | 100% | limit-paintbrushTool-2.png |
| PS-LIMITPAINT-003 | Brush | Angle | -180–180 °，整数 | 180° | limit-paintbrushTool-3.png |
| PS-LIMITPAINT-004 | Pencil | Opacity | 1–100 %，整数 | 100% | limit-pencilTool-1.png |
| PS-LIMITPAINT-005 | Pencil | Smoothing | 0–100 %，整数 | 100% | limit-pencilTool-2.png |
| PS-LIMITPAINT-006 | Pencil | Angle | -180–180 °，整数 | 180° | limit-pencilTool-3.png |
| PS-LIMITPAINT-007 | Color Replacement | Tolerance | 1–100 %，整数 | 100% | limit-colorReplacementBrushTool-1.png |
| PS-LIMITPAINT-008 | Color Replacement | Angle | -180–180 °，整数 | 180° | limit-colorReplacementBrushTool-2.png |
| PS-LIMITPAINT-009 | Mixer Brush | Wet | 0–100 %，整数 | 100% | limit-wetBrushTool-1.png |
| PS-LIMITPAINT-010 | Mixer Brush | Load | 1–100 %，整数 | 100% | limit-wetBrushTool-2.png |
| PS-LIMITPAINT-011 | Mixer Brush | Mix | 0–100 %，整数 | 100% | limit-wetBrushTool-3.png |
| PS-LIMITPAINT-012 | Mixer Brush | Flow | 1–100 %，整数 | 100% | limit-wetBrushTool-4.png |
| PS-LIMITPAINT-013 | Mixer Brush | Smoothing | 0–100 %，整数 | 100% | limit-wetBrushTool-5.png |
| PS-LIMITPAINT-014 | Mixer Brush | Angle | -180–180 °，整数 | 180° | limit-wetBrushTool-6.png |
| PS-LIMITPAINT-015 | Clone Stamp | Opacity | 1–100 %，整数 | 100% | limit-cloneStampTool-1.png |
| PS-LIMITPAINT-016 | Clone Stamp | Flow | 1–100 %，整数 | 100% | limit-cloneStampTool-2.png |
| PS-LIMITPAINT-017 | Clone Stamp | Angle | -180–180 °，整数 | 180° | limit-cloneStampTool-3.png |
| PS-LIMITPAINT-018 | Pattern Stamp | Opacity | 1–100 %，整数 | 100% | limit-patternStampTool-1.png |
| PS-LIMITPAINT-019 | Pattern Stamp | Flow | 1–100 %，整数 | 100% | limit-patternStampTool-2.png |
| PS-LIMITPAINT-020 | Pattern Stamp | Angle | -180–180 °，整数 | 180° | limit-patternStampTool-3.png |
| PS-LIMITPAINT-021 | History Brush | Opacity | 1–100 %，整数 | 100% | limit-historyBrushTool-1.png |
| PS-LIMITPAINT-022 | History Brush | Flow | 1–100 %，整数 | 100% | limit-historyBrushTool-2.png |
| PS-LIMITPAINT-023 | History Brush | Angle | -180–180 °，整数 | 180° | limit-historyBrushTool-3.png |
| PS-LIMITPAINT-024 | Art History Brush | Opacity | 1–100 %，整数 | 100% | limit-artBrushTool-1.png |
| PS-LIMITPAINT-025 | Art History Brush | Area | 0–500 px，整数 | 500 像素 | limit-artBrushTool-2.png |
| PS-LIMITPAINT-026 | Art History Brush | Tolerance | 0–100 %，整数 | 100% | limit-artBrushTool-3.png |
| PS-LIMITPAINT-027 | Art History Brush | Angle | -180–180 °，整数 | 180° | limit-artBrushTool-4.png |

## 警告窗口

原点为各自弹窗左上角。144 DPI 换算到 100%。由左至右为警告图标和文字，下方只有确定。每张弹窗的尺寸、颜色、字高和控件矩形见 JSON 的 layout。确认后的选项栏截图在 afterView，文件名以 -post.png 结尾。弹窗不能据此判定最窄或最宽尺寸。下面列第一张弹窗的控件。

| 种类 | 控件 | 左、上、宽、高（100% px） | 启用 | 字号（px） |
| --- | --- | --- | --- | --- |
| Static | 警告图标 | 17.33, 40.0, 32.0, 32.0 | 是 | 没看清 |
| Static | 范围说明 | 64.0, 40.0, 284.0, 30.0 | 是 | 12.0 |
| Button | 确定 | 144.0, 88.0, 84.0, 22.0 | 是 | 12.0 |
