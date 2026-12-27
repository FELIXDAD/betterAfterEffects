# 橡皮擦、填充与明暗调整选项栏范围 · Options

Photoshop 27.3.1 · Windows 11 专业版 26200 · 简体中文 · 2026-12-27。实测 24 条。

11 种工具，24 个数值框，24 次读到范围提示。文档见[选项栏](options.md)的同尺寸 RGB 8 位样本。本轮选中有蓝色矩形的像素层 A，无选区。点入对应输入框，Ctrl+A 全选。每项确认后重新输入原数值或核对已相同的值。未重置工具。前值是这次实机显示，未核实出厂默认值。

范围直接读越界提示。上下限保留提示的小数位。标“整数”表示弹窗明确要求整数。上限后的显示取确认后的输入框。没有逐个试下限、小数步长、换单位或混合单位。英文名为对照译名，未切换英文界面。

[option-limits-erase.json](option-limits-erase.json) 与下表同序。

| 编号 | 前提 | 操作 | 结果 |
| --- | --- | --- | --- |
| PS-LIMITERASE-001 | 橡皮擦工具，不透明度为 100% | 在框内全选，键入 9999999，按 Enter | 提示 1–100 %，整数。按 Enter 确认后显示 100%。 |
| PS-LIMITERASE-002 | 橡皮擦工具，流量为 100% | 在框内全选，键入 9999999，按 Enter | 提示 1–100 %，整数。按 Enter 确认后显示 100%。 |
| PS-LIMITERASE-003 | 橡皮擦工具，平滑为 0% | 在框内全选，键入 9999999，按 Enter | 提示 0–100 %，整数。按 Enter 确认后显示 100%。 |
| PS-LIMITERASE-004 | 橡皮擦工具，角度为 0° | 在框内全选，键入 9999999，按 Enter | 提示 -180–180 °，整数。按 Enter 确认后显示 180°。 |
| PS-LIMITERASE-005 | 背景橡皮擦工具，容差为 50% | 在框内全选，键入 9999999，按 Enter | 提示 1–100 %，整数。按 Enter 确认后显示 100%。 |
| PS-LIMITERASE-006 | 背景橡皮擦工具，角度为 0° | 在框内全选，键入 9999999，按 Enter | 提示 -180–180 °，整数。按 Enter 确认后显示 180°。 |
| PS-LIMITERASE-007 | 魔术橡皮擦工具，容差为 32 | 在框内全选，键入 9999999，按 Enter | 提示 0–255，整数。按 Enter 确认后显示 255。 |
| PS-LIMITERASE-008 | 魔术橡皮擦工具，不透明度为 100% | 在框内全选，键入 9999999，按 Enter | 提示 1–100 %，整数。按 Enter 确认后显示 100%。 |
| PS-LIMITERASE-009 | 油漆桶工具，不透明度为 100% | 在框内全选，键入 9999999，按 Enter | 提示 1–100 %，整数。按 Enter 确认后显示 100%。 |
| PS-LIMITERASE-010 | 油漆桶工具，容差为 32 | 在框内全选，键入 9999999，按 Enter | 提示 0–255，整数。按 Enter 确认后显示 255。 |
| PS-LIMITERASE-011 | 模糊工具，强度为 50% | 在框内全选，键入 9999999，按 Enter | 提示 1–100 %，整数。按 Enter 确认后显示 100%。 |
| PS-LIMITERASE-012 | 模糊工具，角度为 0° | 在框内全选，键入 9999999，按 Enter | 提示 -180–180 °，整数。按 Enter 确认后显示 180°。 |
| PS-LIMITERASE-013 | 锐化工具，强度为 50% | 在框内全选，键入 9999999，按 Enter | 提示 1–100 %，整数。按 Enter 确认后显示 100%。 |
| PS-LIMITERASE-014 | 锐化工具，角度为 0° | 在框内全选，键入 9999999，按 Enter | 提示 -180–180 °，整数。按 Enter 确认后显示 180°。 |
| PS-LIMITERASE-015 | 涂抹工具，强度为 50% | 在框内全选，键入 9999999，按 Enter | 提示 1–100 %，整数。按 Enter 确认后显示 100%。 |
| PS-LIMITERASE-016 | 涂抹工具，角度为 0° | 在框内全选，键入 9999999，按 Enter | 提示 -180–180 °，整数。按 Enter 确认后显示 180°。 |
| PS-LIMITERASE-017 | 调整画笔工具，不透明度为 100% | 在框内全选，键入 9999999，按 Enter | 提示 1–100 %，整数。按 Enter 确认后显示 100%。 |
| PS-LIMITERASE-018 | 调整画笔工具，流量为 100% | 在框内全选，键入 9999999，按 Enter | 提示 1–100 %，整数。按 Enter 确认后显示 100%。 |
| PS-LIMITERASE-019 | 减淡工具，曝光度为 50% | 在框内全选，键入 9999999，按 Enter | 提示 1–100 %，整数。按 Enter 确认后显示 100%。 |
| PS-LIMITERASE-020 | 减淡工具，角度为 0° | 在框内全选，键入 9999999，按 Enter | 提示 -180–180 °，整数。按 Enter 确认后显示 180°。 |
| PS-LIMITERASE-021 | 加深工具，曝光度为 50% | 在框内全选，键入 9999999，按 Enter | 提示 1–100 %，整数。按 Enter 确认后显示 100%。 |
| PS-LIMITERASE-022 | 加深工具，角度为 0° | 在框内全选，键入 9999999，按 Enter | 提示 -180–180 °，整数。按 Enter 确认后显示 180°。 |
| PS-LIMITERASE-023 | 海绵工具，流量为 50% | 在框内全选，键入 9999999，按 Enter | 提示 1–100 %，整数。按 Enter 确认后显示 100%。 |
| PS-LIMITERASE-024 | 海绵工具，角度为 0° | 在框内全选，键入 9999999，按 Enter | 提示 -180–180 °，整数。按 Enter 确认后显示 180°。 |

覆盖 `ps:tool/eraserTool`、`ps:panel/static.options`、`ps:tool/backgroundEraserTool`、`ps:tool/magicEraserTool`、`ps:tool/bucketTool`、`ps:tool/blurTool`、`ps:tool/sharpenTool`、`ps:tool/smudgeTool`、`ps:tool/adjustmentBrushTool`、`ps:tool/dodgeTool`、`ps:tool/burnInTool`、`ps:tool/saturationTool`。

## 提示和确认后的值

| 编号 | 工具 | 字段 | 提示范围 | 显示 | 本机提示截图 |
| --- | --- | --- | --- | --- | --- |
| PS-LIMITERASE-001 | Eraser | Opacity | 1–100 %，整数 | 100% | limit-eraserTool-1.png |
| PS-LIMITERASE-002 | Eraser | Flow | 1–100 %，整数 | 100% | limit-eraserTool-2.png |
| PS-LIMITERASE-003 | Eraser | Smoothing | 0–100 %，整数 | 100% | limit-eraserTool-3.png |
| PS-LIMITERASE-004 | Eraser | Angle | -180–180 °，整数 | 180° | limit-eraserTool-4.png |
| PS-LIMITERASE-005 | Background Eraser | Tolerance | 1–100 %，整数 | 100% | limit-backgroundEraserTool-1.png |
| PS-LIMITERASE-006 | Background Eraser | Angle | -180–180 °，整数 | 180° | limit-backgroundEraserTool-2.png |
| PS-LIMITERASE-007 | Magic Eraser | Tolerance | 0–255，整数 | 255 | limit-magicEraserTool-1.png |
| PS-LIMITERASE-008 | Magic Eraser | Opacity | 1–100 %，整数 | 100% | limit-magicEraserTool-2.png |
| PS-LIMITERASE-009 | Paint Bucket | Opacity | 1–100 %，整数 | 100% | limit-bucketTool-1.png |
| PS-LIMITERASE-010 | Paint Bucket | Tolerance | 0–255，整数 | 255 | limit-bucketTool-2.png |
| PS-LIMITERASE-011 | Blur | Strength | 1–100 %，整数 | 100% | limit-blurTool-1.png |
| PS-LIMITERASE-012 | Blur | Angle | -180–180 °，整数 | 180° | limit-blurTool-2.png |
| PS-LIMITERASE-013 | Sharpen | Strength | 1–100 %，整数 | 100% | limit-sharpenTool-1.png |
| PS-LIMITERASE-014 | Sharpen | Angle | -180–180 °，整数 | 180° | limit-sharpenTool-2.png |
| PS-LIMITERASE-015 | Smudge | Strength | 1–100 %，整数 | 100% | limit-smudgeTool-1.png |
| PS-LIMITERASE-016 | Smudge | Angle | -180–180 °，整数 | 180° | limit-smudgeTool-2.png |
| PS-LIMITERASE-017 | Adjustment Brush | Opacity | 1–100 %，整数 | 100% | limit-adjustmentBrushTool-1.png |
| PS-LIMITERASE-018 | Adjustment Brush | Flow | 1–100 %，整数 | 100% | limit-adjustmentBrushTool-2.png |
| PS-LIMITERASE-019 | Dodge | Exposure | 1–100 %，整数 | 100% | limit-dodgeTool-1.png |
| PS-LIMITERASE-020 | Dodge | Angle | -180–180 °，整数 | 180° | limit-dodgeTool-2.png |
| PS-LIMITERASE-021 | Burn | Exposure | 1–100 %，整数 | 100% | limit-burnInTool-1.png |
| PS-LIMITERASE-022 | Burn | Angle | -180–180 °，整数 | 180° | limit-burnInTool-2.png |
| PS-LIMITERASE-023 | Sponge | Flow | 1–100 %，整数 | 100% | limit-saturationTool-1.png |
| PS-LIMITERASE-024 | Sponge | Angle | -180–180 °，整数 | 180° | limit-saturationTool-2.png |

## 警告窗口

原点为各自弹窗左上角。144 DPI 换算到 100%。由左至右为警告图标和文字，下方只有确定。每张弹窗的尺寸、颜色、字高和控件矩形见 JSON 的 layout。确认后的选项栏截图在 afterView，文件名以 -post.png 结尾。弹窗不能据此判定最窄或最宽尺寸。下面列第一张弹窗的控件。

| 种类 | 控件 | 左、上、宽、高（100% px） | 启用 | 字号（px） |
| --- | --- | --- | --- | --- |
| Static | 警告图标 | 17.33, 40.0, 32.0, 32.0 | 是 | 没看清 |
| Static | 范围说明 | 64.0, 40.0, 284.0, 30.0 | 是 | 12.0 |
| Button | 确定 | 144.0, 88.0, 84.0, 22.0 | 是 | 12.0 |
