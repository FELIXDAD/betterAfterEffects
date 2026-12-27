# 形状与图框选项栏范围 · Options

Photoshop 27.3.1 · Windows 11 专业版 26200 · 简体中文 · 2026-12-27。实测 31 条。

8 种工具，31 个数值框，31 次读到范围提示。文档见[选项栏](options.md)的同尺寸 RGB 8 位样本。本轮选中有蓝色矩形的像素层 A，无选区。点入对应输入框，Ctrl+A 全选。每项确认后重新输入原数值或核对已相同的值。未重置工具。前值是这次实机显示，未核实出厂默认值。

范围直接读越界提示。上下限保留提示的小数位。标“整数”表示弹窗明确要求整数。上限后的显示取确认后的输入框。没有逐个试下限、小数步长、换单位或混合单位。英文名为对照译名，未切换英文界面。

W、H 是新形状的尺寸框。两者原值均为 0 像素，改框时未画形状。图框测试保持矩形。多边形和星形的个数上限不同。量取的是界面允许输入的数值，未验证超大新形状最终会保留多少。

[option-limits-shape.json](option-limits-shape.json) 与下表同序。

| 编号 | 前提 | 操作 | 结果 |
| --- | --- | --- | --- |
| PS-LIMITSHAPE-001 | 图框工具，粗细为 1 像素 | 在框内全选，键入 9999999，按 Enter | 提示 0.00–288.00 px。按 Enter 确认后显示 288 像素。 |
| PS-LIMITSHAPE-002 | 图框工具，圆角为 0 像素 | 在框内全选，键入 9999999，按 Enter | 提示 0.000–150000.000 px。按 Enter 确认后显示 150000 像素。 |
| PS-LIMITSHAPE-003 | 矩形工具，描边宽为 1 像素 | 在框内全选，键入 9999999，按 Enter | 提示 0.00–288.00 px。按 Enter 确认后显示 288 像素。 |
| PS-LIMITSHAPE-004 | 矩形工具，W为 0 像素 | 在框内全选，键入 9999999，按 Enter | 提示 0.00–300000.00 px。按 Enter 确认后显示 300000 像素。 |
| PS-LIMITSHAPE-005 | 矩形工具，H为 0 像素 | 在框内全选，键入 9999999，按 Enter | 提示 0.00–300000.00 px。按 Enter 确认后显示 300000 像素。 |
| PS-LIMITSHAPE-006 | 矩形工具，圆角为 0 像素 | 在框内全选，键入 9999999，按 Enter | 提示 0.000–150000.000 px。按 Enter 确认后显示 150000 像素。 |
| PS-LIMITSHAPE-007 | 椭圆工具，描边宽为 1 像素 | 在框内全选，键入 9999999，按 Enter | 提示 0.00–288.00 px。按 Enter 确认后显示 288 像素。 |
| PS-LIMITSHAPE-008 | 椭圆工具，W为 0 像素 | 在框内全选，键入 9999999，按 Enter | 提示 0.00–300000.00 px。按 Enter 确认后显示 300000 像素。 |
| PS-LIMITSHAPE-009 | 椭圆工具，H为 0 像素 | 在框内全选，键入 9999999，按 Enter | 提示 0.00–300000.00 px。按 Enter 确认后显示 300000 像素。 |
| PS-LIMITSHAPE-010 | 三角形工具，描边宽为 1 像素 | 在框内全选，键入 9999999，按 Enter | 提示 0.00–288.00 px。按 Enter 确认后显示 288 像素。 |
| PS-LIMITSHAPE-011 | 三角形工具，W为 0 像素 | 在框内全选，键入 9999999，按 Enter | 提示 0.00–300000.00 px。按 Enter 确认后显示 300000 像素。 |
| PS-LIMITSHAPE-012 | 三角形工具，H为 0 像素 | 在框内全选，键入 9999999，按 Enter | 提示 0.00–300000.00 px。按 Enter 确认后显示 300000 像素。 |
| PS-LIMITSHAPE-013 | 三角形工具，圆角为 0 像素 | 在框内全选，键入 9999999，按 Enter | 提示 0.000–150000.000 px。按 Enter 确认后显示 150000 像素。 |
| PS-LIMITSHAPE-014 | 多边形工具，描边宽为 1 像素 | 在框内全选，键入 9999999，按 Enter | 提示 0.00–288.00 px。按 Enter 确认后显示 288 像素。 |
| PS-LIMITSHAPE-015 | 多边形工具，W为 0 像素 | 在框内全选，键入 9999999，按 Enter | 提示 0.00–300000.00 px。按 Enter 确认后显示 300000 像素。 |
| PS-LIMITSHAPE-016 | 多边形工具，H为 0 像素 | 在框内全选，键入 9999999，按 Enter | 提示 0.00–300000.00 px。按 Enter 确认后显示 300000 像素。 |
| PS-LIMITSHAPE-017 | 多边形工具，边数为 5 | 在框内全选，键入 9999999，按 Enter | 提示 3–100，整数。按 Enter 确认后显示 100。 |
| PS-LIMITSHAPE-018 | 多边形工具，圆角为 0 像素 | 在框内全选，键入 9999999，按 Enter | 提示 0.000–150000.000 px。按 Enter 确认后显示 150000 像素。 |
| PS-LIMITSHAPE-019 | 星形工具，描边宽为 1 像素 | 在框内全选，键入 9999999，按 Enter | 提示 0.00–288.00 px。按 Enter 确认后显示 288 像素。 |
| PS-LIMITSHAPE-020 | 星形工具，W为 0 像素 | 在框内全选，键入 9999999，按 Enter | 提示 0.00–300000.00 px。按 Enter 确认后显示 300000 像素。 |
| PS-LIMITSHAPE-021 | 星形工具，H为 0 像素 | 在框内全选，键入 9999999，按 Enter | 提示 0.00–300000.00 px。按 Enter 确认后显示 300000 像素。 |
| PS-LIMITSHAPE-022 | 星形工具，角数为 5 | 在框内全选，键入 9999999，按 Enter | 提示 3–20，整数。按 Enter 确认后显示 20。 |
| PS-LIMITSHAPE-023 | 星形工具，外圆角为 0 像素 | 在框内全选，键入 9999999，按 Enter | 提示 0.000–150000.000 px。按 Enter 确认后显示 150000 像素。 |
| PS-LIMITSHAPE-024 | 星形工具，内圆角为 0 像素 | 在框内全选，键入 9999999，按 Enter | 提示 0.000–150000.000 px。按 Enter 确认后显示 150000 像素。 |
| PS-LIMITSHAPE-025 | 直线工具，描边宽为 1 像素 | 在框内全选，键入 9999999，按 Enter | 提示 0.00–288.00 px。按 Enter 确认后显示 288 像素。 |
| PS-LIMITSHAPE-026 | 直线工具，W为 0 像素 | 在框内全选，键入 9999999，按 Enter | 提示 0.00–300000.00 px。按 Enter 确认后显示 300000 像素。 |
| PS-LIMITSHAPE-027 | 直线工具，H为 0 像素 | 在框内全选，键入 9999999，按 Enter | 提示 0.00–300000.00 px。按 Enter 确认后显示 300000 像素。 |
| PS-LIMITSHAPE-028 | 直线工具，粗细值为 1 像素 | 在框内全选，键入 9999999，按 Enter | 提示 0.000–1000.000 px。按 Enter 确认后显示 1000 像素。 |
| PS-LIMITSHAPE-029 | 自定形状工具，描边宽为 1 像素 | 在框内全选，键入 9999999，按 Enter | 提示 0.00–288.00 px。按 Enter 确认后显示 288 像素。 |
| PS-LIMITSHAPE-030 | 自定形状工具，W为 0 像素 | 在框内全选，键入 9999999，按 Enter | 提示 0.00–300000.00 px。按 Enter 确认后显示 300000 像素。 |
| PS-LIMITSHAPE-031 | 自定形状工具，H为 0 像素 | 在框内全选，键入 9999999，按 Enter | 提示 0.00–300000.00 px。按 Enter 确认后显示 300000 像素。 |

覆盖 `ps:tool/framedGroupTool`、`ps:panel/static.options`、`ps:tool/rectangleTool`、`ps:tool/ellipseTool`、`ps:tool/triangleTool`、`ps:tool/polygonTool`、`ps:tool/StarTool`、`ps:tool/lineTool`、`ps:tool/customShapeTool`。

## 提示和确认后的值

| 编号 | 工具 | 字段 | 提示范围 | 显示 | 本机提示截图 |
| --- | --- | --- | --- | --- | --- |
| PS-LIMITSHAPE-001 | Frame | Stroke Width | 0.00–288.00 px | 288 像素 | limit-framedGroupTool-1.png |
| PS-LIMITSHAPE-002 | Frame | Corner Radius | 0.000–150000.000 px | 150000 像素 | limit-framedGroupTool-2.png |
| PS-LIMITSHAPE-003 | Rectangle | Stroke Width | 0.00–288.00 px | 288 像素 | limit-rectangleTool-1.png |
| PS-LIMITSHAPE-004 | Rectangle | Width | 0.00–300000.00 px | 300000 像素 | limit-rectangleTool-2.png |
| PS-LIMITSHAPE-005 | Rectangle | Height | 0.00–300000.00 px | 300000 像素 | limit-rectangleTool-3.png |
| PS-LIMITSHAPE-006 | Rectangle | Corner Radius | 0.000–150000.000 px | 150000 像素 | limit-rectangleTool-4.png |
| PS-LIMITSHAPE-007 | Ellipse | Stroke Width | 0.00–288.00 px | 288 像素 | limit-ellipseTool-1.png |
| PS-LIMITSHAPE-008 | Ellipse | Width | 0.00–300000.00 px | 300000 像素 | limit-ellipseTool-2.png |
| PS-LIMITSHAPE-009 | Ellipse | Height | 0.00–300000.00 px | 300000 像素 | limit-ellipseTool-3.png |
| PS-LIMITSHAPE-010 | Triangle | Stroke Width | 0.00–288.00 px | 288 像素 | limit-triangleTool-1.png |
| PS-LIMITSHAPE-011 | Triangle | Width | 0.00–300000.00 px | 300000 像素 | limit-triangleTool-2.png |
| PS-LIMITSHAPE-012 | Triangle | Height | 0.00–300000.00 px | 300000 像素 | limit-triangleTool-3.png |
| PS-LIMITSHAPE-013 | Triangle | Corner Radius | 0.000–150000.000 px | 150000 像素 | limit-triangleTool-4.png |
| PS-LIMITSHAPE-014 | Polygon | Stroke Width | 0.00–288.00 px | 288 像素 | limit-polygonTool-1.png |
| PS-LIMITSHAPE-015 | Polygon | Width | 0.00–300000.00 px | 300000 像素 | limit-polygonTool-2.png |
| PS-LIMITSHAPE-016 | Polygon | Height | 0.00–300000.00 px | 300000 像素 | limit-polygonTool-3.png |
| PS-LIMITSHAPE-017 | Polygon | Sides | 3–100，整数 | 100 | limit-polygonTool-4.png |
| PS-LIMITSHAPE-018 | Polygon | Corner Radius | 0.000–150000.000 px | 150000 像素 | limit-polygonTool-5.png |
| PS-LIMITSHAPE-019 | Star | Stroke Width | 0.00–288.00 px | 288 像素 | limit-StarTool-1.png |
| PS-LIMITSHAPE-020 | Star | Width | 0.00–300000.00 px | 300000 像素 | limit-StarTool-2.png |
| PS-LIMITSHAPE-021 | Star | Height | 0.00–300000.00 px | 300000 像素 | limit-StarTool-3.png |
| PS-LIMITSHAPE-022 | Star | Points | 3–20，整数 | 20 | limit-StarTool-4.png |
| PS-LIMITSHAPE-023 | Star | Outer Radius | 0.000–150000.000 px | 150000 像素 | limit-StarTool-5.png |
| PS-LIMITSHAPE-024 | Star | Inner Radius | 0.000–150000.000 px | 150000 像素 | limit-StarTool-6.png |
| PS-LIMITSHAPE-025 | Line | Stroke Width | 0.00–288.00 px | 288 像素 | limit-lineTool-1.png |
| PS-LIMITSHAPE-026 | Line | Width | 0.00–300000.00 px | 300000 像素 | limit-lineTool-2.png |
| PS-LIMITSHAPE-027 | Line | Height | 0.00–300000.00 px | 300000 像素 | limit-lineTool-3.png |
| PS-LIMITSHAPE-028 | Line | Weight | 0.000–1000.000 px | 1000 像素 | limit-lineTool-4.png |
| PS-LIMITSHAPE-029 | Custom Shape | Stroke Width | 0.00–288.00 px | 288 像素 | limit-customShapeTool-1.png |
| PS-LIMITSHAPE-030 | Custom Shape | Width | 0.00–300000.00 px | 300000 像素 | limit-customShapeTool-2.png |
| PS-LIMITSHAPE-031 | Custom Shape | Height | 0.00–300000.00 px | 300000 像素 | limit-customShapeTool-3.png |

## 警告窗口

原点为各自弹窗左上角。144 DPI 换算到 100%。由左至右为警告图标和文字，下方只有确定。每张弹窗的尺寸、颜色、字高和控件矩形见 JSON 的 layout。确认后的选项栏截图在 afterView，文件名以 -post.png 结尾。弹窗不能据此判定最窄或最宽尺寸。下面列第一张弹窗的控件。

| 种类 | 控件 | 左、上、宽、高（100% px） | 启用 | 字号（px） |
| --- | --- | --- | --- | --- |
| Static | 警告图标 | 17.33, 40.0, 32.0, 32.0 | 是 | 没看清 |
| Static | 范围说明 | 64.0, 40.0, 280.0, 30.0 | 是 | 12.0 |
| Button | 确定 | 142.0, 88.0, 84.0, 22.0 | 是 | 12.0 |
