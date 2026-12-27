# 选区选项栏范围 · Options

Photoshop 27.3.1 · Windows 11 专业版 26200 · 简体中文 · 2026-12-27。实测 13 条。

10 种工具，13 个数值框，13 次读到范围提示。文档见[选项栏](options.md)的同尺寸 RGB 8 位样本。本轮选中有蓝色矩形的像素层 A，无选区。点入对应输入框，Ctrl+A 全选。每项确认后重新输入原数值或核对已相同的值。未重置工具。前值是这次实机显示，未核实出厂默认值。

范围直接读越界提示。上下限保留提示的小数位。标“整数”表示弹窗明确要求整数。上限后的显示取确认后的输入框。没有逐个试下限、小数步长、换单位或混合单位。英文名为对照译名，未切换英文界面。

[option-limits-select.json](option-limits-select.json) 与下表同序。

| 编号 | 前提 | 操作 | 结果 |
| --- | --- | --- | --- |
| PS-LIMITSELECT-001 | 矩形选框工具，羽化为 0 像素 | 在框内全选，键入 9999999，按 Enter | 提示 0.0–1000.0 px。按 Enter 确认后显示 1000 像素。 |
| PS-LIMITSELECT-002 | 椭圆选框工具，羽化为 0 像素 | 在框内全选，键入 9999999，按 Enter | 提示 0.0–1000.0 px。按 Enter 确认后显示 1000 像素。 |
| PS-LIMITSELECT-003 | 单行选框工具，羽化为 0 像素 | 在框内全选，键入 9999999，按 Enter | 提示 0.0–1000.0 px。按 Enter 确认后显示 1000 像素。 |
| PS-LIMITSELECT-004 | 单列选框工具，羽化为 0 像素 | 在框内全选，键入 9999999，按 Enter | 提示 0.0–1000.0 px。按 Enter 确认后显示 1000 像素。 |
| PS-LIMITSELECT-005 | 选区画笔工具，不透明度为 100% | 在框内全选，键入 9999999，按 Enter | 提示 1–100 %，整数。按 Enter 确认后显示 100%。 |
| PS-LIMITSELECT-006 | 套索工具，羽化为 0 像素 | 在框内全选，键入 9999999，按 Enter | 提示 0.0–1000.0 px。按 Enter 确认后显示 1000 像素。 |
| PS-LIMITSELECT-007 | 多边形套索工具，羽化为 0 像素 | 在框内全选，键入 9999999，按 Enter | 提示 0.0–1000.0 px。按 Enter 确认后显示 1000 像素。 |
| PS-LIMITSELECT-008 | 磁性套索工具，羽化为 0 像素 | 在框内全选，键入 9999999，按 Enter | 提示 0.0–1000.0 px。按 Enter 确认后显示 1000 像素。 |
| PS-LIMITSELECT-009 | 磁性套索工具，宽度为 10 像素 | 在框内全选，键入 9999999，按 Enter | 提示 1–256 px，整数。按 Enter 确认后显示 256 像素。 |
| PS-LIMITSELECT-010 | 磁性套索工具，对比度为 10% | 在框内全选，键入 9999999，按 Enter | 提示 1–100 %，整数。按 Enter 确认后显示 100%。 |
| PS-LIMITSELECT-011 | 磁性套索工具，频率为 57 | 在框内全选，键入 9999999，按 Enter | 提示 0–100，整数。按 Enter 确认后显示 100。 |
| PS-LIMITSELECT-012 | 快速选择工具，角度为 0° | 在框内全选，键入 9999999，按 Enter | 提示 -180–180 °，整数。按 Enter 确认后显示 180°。 |
| PS-LIMITSELECT-013 | 魔棒工具，容差为 32 | 在框内全选，键入 9999999，按 Enter | 提示 0–255，整数。按 Enter 确认后显示 255。 |

覆盖 `ps:tool/marqueeRectTool`、`ps:panel/static.options`、`ps:tool/marqueeEllipTool`、`ps:tool/marqueeSingleRowTool`、`ps:tool/marqueeSingleColumnTool`、`ps:tool/selectionBrushTool`、`ps:tool/lassoTool`、`ps:tool/polySelTool`、`ps:tool/magneticLassoTool`、`ps:tool/quickSelectTool`、`ps:tool/magicWandTool`。

## 提示和确认后的值

| 编号 | 工具 | 字段 | 提示范围 | 显示 | 本机提示截图 |
| --- | --- | --- | --- | --- | --- |
| PS-LIMITSELECT-001 | Rectangular Marquee | Feather | 0.0–1000.0 px | 1000 像素 | limit-marqueeRectTool-1.png |
| PS-LIMITSELECT-002 | Elliptical Marquee | Feather | 0.0–1000.0 px | 1000 像素 | limit-marqueeEllipTool-1.png |
| PS-LIMITSELECT-003 | Single Row Marquee | Feather | 0.0–1000.0 px | 1000 像素 | limit-marqueeSingleRowTool-1.png |
| PS-LIMITSELECT-004 | Single Column Marquee | Feather | 0.0–1000.0 px | 1000 像素 | limit-marqueeSingleColumnTool-1.png |
| PS-LIMITSELECT-005 | Selection Brush | Opacity | 1–100 %，整数 | 100% | limit-selectionBrushTool-1.png |
| PS-LIMITSELECT-006 | Lasso | Feather | 0.0–1000.0 px | 1000 像素 | limit-lassoTool-1.png |
| PS-LIMITSELECT-007 | Polygonal Lasso | Feather | 0.0–1000.0 px | 1000 像素 | limit-polySelTool-1.png |
| PS-LIMITSELECT-008 | Magnetic Lasso | Feather | 0.0–1000.0 px | 1000 像素 | limit-magneticLassoTool-1.png |
| PS-LIMITSELECT-009 | Magnetic Lasso | Width | 1–256 px，整数 | 256 像素 | limit-magneticLassoTool-2.png |
| PS-LIMITSELECT-010 | Magnetic Lasso | Contrast | 1–100 %，整数 | 100% | limit-magneticLassoTool-3.png |
| PS-LIMITSELECT-011 | Magnetic Lasso | Frequency | 0–100，整数 | 100 | limit-magneticLassoTool-4.png |
| PS-LIMITSELECT-012 | Quick Selection | Angle | -180–180 °，整数 | 180° | limit-quickSelectTool-1.png |
| PS-LIMITSELECT-013 | Magic Wand | Tolerance | 0–255，整数 | 255 | limit-magicWandTool-1.png |

## 警告窗口

原点为各自弹窗左上角。144 DPI 换算到 100%。由左至右为警告图标和文字，下方只有确定。每张弹窗的尺寸、颜色、字高和控件矩形见 JSON 的 layout。确认后的选项栏截图在 afterView，文件名以 -post.png 结尾。弹窗不能据此判定最窄或最宽尺寸。下面列第一张弹窗的控件。

| 种类 | 控件 | 左、上、宽、高（100% px） | 启用 | 字号（px） |
| --- | --- | --- | --- | --- |
| Static | 警告图标 | 17.33, 40.0, 32.0, 32.0 | 是 | 没看清 |
| Static | 范围说明 | 64.0, 40.0, 272.67, 30.0 | 是 | 12.0 |
| Button | 确定 | 139.33, 88.0, 84.0, 22.0 | 是 | 12.0 |
