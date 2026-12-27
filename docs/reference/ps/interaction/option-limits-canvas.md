# 画板、裁剪、文字与旋转视图选项栏范围 · Options

Photoshop 27.3.1 · Windows 11 专业版 26200 · 简体中文 · 2026-12-27。实测 14 条。

8 种工具，12 个数值框，12 次读到范围提示。文档见[选项栏](options.md)的同尺寸 RGB 8 位样本。本轮选中有蓝色矩形的像素层 A，无选区。点入对应输入框，Ctrl+A 全选。每项确认后重新输入原数值或核对已相同的值。未重置工具。前值是这次实机显示，未核实出厂默认值。

范围直接读越界提示。上下限保留提示的小数位。标“整数”表示弹窗明确要求整数。上限后的显示取确认后的输入框。没有逐个试下限、小数步长、换单位或混合单位。英文名为对照译名，未切换英文界面。

普通裁剪用比例，透视裁剪按当前单位输入。空框测试后按 Tab 离开，读取显示，再单击选项栏清除。普通裁剪的宽度框输入了七个 9，发完最后一个键时回读只见一个 9。按 Tab 后出现越界提示，确认后读到 300000。清除后用 Esc 取消裁剪预览，没有提交到文档。

[option-limits-canvas.json](option-limits-canvas.json) 与下表同序。

| 编号 | 前提 | 操作 | 结果 |
| --- | --- | --- | --- |
| PS-LIMITCANVAS-001 | 画板工具，宽度为 750 像素 | 在框内全选，键入 9999999，按 Enter | 提示 1.00–32000.00 px。按 Enter 确认后显示 32000 像素。 |
| PS-LIMITCANVAS-002 | 画板工具，高度为 1334 像素 | 在框内全选，键入 9999999，按 Enter | 提示 1.00–32000.00 px。按 Enter 确认后显示 32000 像素。 |
| PS-LIMITCANVAS-003 | 裁剪工具，宽为 空 | 在框内全选，键入 9999999，按 Tab | 提示 1.000–300000.000。按 Enter 确认后显示 300000。 |
| PS-LIMITCANVAS-004 | 裁剪工具，高为 空 | 在框内全选，键入 9999999，按 Tab | 提示 1.000–300000.000。按 Enter 确认后显示 300000。 |
| PS-LIMITCANVAS-005 | 透视裁剪工具，宽为 空 | 在框内全选，键入 9999999，按 Tab | 提示 1.000–300000.000 px。按 Enter 确认后显示 300000 像素。 |
| PS-LIMITCANVAS-006 | 透视裁剪工具，高为 空 | 在框内全选，键入 9999999，按 Tab | 提示 1.000–300000.000 px。按 Enter 确认后显示 300000 像素。 |
| PS-LIMITCANVAS-007 | 透视裁剪工具，分辨率为 空 | 在框内全选，键入 9999999，按 Tab | 提示 1.000–29999.999 ppi。按 Enter 确认后显示 29999.999。 |
| PS-LIMITCANVAS-008 | 横排文字工具，字号为 50 点 | 在框内全选，键入 9999999，按 Enter | 提示 0.01–1296.00 pt。按 Enter 确认后显示 1296 点。 |
| PS-LIMITCANVAS-009 | 直排文字工具，字号为 50 点 | 在框内全选，键入 9999999，按 Enter | 提示 0.01–1296.00 pt。按 Enter 确认后显示 1296 点。 |
| PS-LIMITCANVAS-010 | 直排文字蒙版工具，字号为 50 点 | 在框内全选，键入 9999999，按 Enter | 提示 0.01–1296.00 pt。按 Enter 确认后显示 1296 点。 |
| PS-LIMITCANVAS-011 | 横排文字蒙版工具，字号为 50 点 | 在框内全选，键入 9999999，按 Enter | 提示 0.01–1296.00 pt。按 Enter 确认后显示 1296 点。 |
| PS-LIMITCANVAS-012 | 旋转视图工具，旋转角度为 0° | 在框内全选，键入 9999999，按 Enter | 提示 -180–180 °，整数。按 Enter 确认后显示 180°。 |
| PS-LIMITCANVAS-013 | 普通裁剪比例的高度框已确认越界提示 | 单击选项栏“清除” | 宽和高都空了。右边的取消和提交按钮仍可见。 |
| PS-LIMITCANVAS-014 | 宽、高已清空，右边有取消和提交按钮 | 按 Esc | 取消和提交按钮消失，复位图标变暗。 |

覆盖 `ps:tool/artboardTool`、`ps:panel/static.options`、`ps:tool/cropTool`、`ps:tool/perspectiveCropTool`、`ps:tool/typeCreateOrEditTool`、`ps:tool/typeVerticalCreateOrEditTool`、`ps:tool/typeVerticalCreateMaskTool`、`ps:tool/typeCreateMaskTool`、`ps:tool/rotateTool`。

## 提示和确认后的值

| 编号 | 工具 | 字段 | 提示范围 | 显示 | 本机提示截图 |
| --- | --- | --- | --- | --- | --- |
| PS-LIMITCANVAS-001 | Artboard | Width | 1.00–32000.00 px | 32000 像素 | limit-artboardTool-1.png |
| PS-LIMITCANVAS-002 | Artboard | Height | 1.00–32000.00 px | 32000 像素 | limit-artboardTool-2.png |
| PS-LIMITCANVAS-003 | Crop | Width | 1.000–300000.000 | 300000 | limit-cropTool-1.png |
| PS-LIMITCANVAS-004 | Crop | Height | 1.000–300000.000 | 300000 | limit-cropTool-2.png |
| PS-LIMITCANVAS-005 | Perspective Crop | Width | 1.000–300000.000 px | 300000 像素 | limit-perspectiveCropTool-1.png |
| PS-LIMITCANVAS-006 | Perspective Crop | Height | 1.000–300000.000 px | 300000 像素 | limit-perspectiveCropTool-2.png |
| PS-LIMITCANVAS-007 | Perspective Crop | Resolution | 1.000–29999.999 ppi | 29999.999 | limit-perspectiveCropTool-3.png |
| PS-LIMITCANVAS-008 | Horizontal Type | Font Size | 0.01–1296.00 pt | 1296 点 | limit-typeCreateOrEditTool-1.png |
| PS-LIMITCANVAS-009 | Vertical Type | Font Size | 0.01–1296.00 pt | 1296 点 | limit-typeVerticalCreateOrEditTool-1.png |
| PS-LIMITCANVAS-010 | Vertical Type Mask | Font Size | 0.01–1296.00 pt | 1296 点 | limit-typeVerticalCreateMaskTool-1.png |
| PS-LIMITCANVAS-011 | Horizontal Type Mask | Font Size | 0.01–1296.00 pt | 1296 点 | limit-typeCreateMaskTool-1.png |
| PS-LIMITCANVAS-012 | Rotate View | Rotation Angle | -180–180 °，整数 | 180° | limit-rotateTool-1.png |

## 警告窗口

原点为各自弹窗左上角。144 DPI 换算到 100%。由左至右为警告图标和文字，下方只有确定。每张弹窗的尺寸、颜色、字高和控件矩形见 JSON 的 layout。确认后的选项栏截图在 afterView，文件名以 -post.png 结尾。弹窗不能据此判定最窄或最宽尺寸。下面列第一张弹窗的控件。

| 种类 | 控件 | 左、上、宽、高（100% px） | 启用 | 字号（px） |
| --- | --- | --- | --- | --- |
| Static | 警告图标 | 17.33, 40.0, 32.0, 32.0 | 是 | 没看清 |
| Static | 范围说明 | 64.0, 40.0, 270.0, 30.0 | 是 | 12.0 |
| Button | 确定 | 137.33, 88.0, 84.0, 22.0 | 是 | 12.0 |

## 清除与取消

坐标从选项栏左上角起算。右侧图标只量可见边界。透视裁剪分辨率单位取自选项栏的像素/英寸。

| 编号 | 本机截图 | 右侧可见图标 |
| --- | --- | --- |
| PS-LIMITCANVAS-013 | limit-cropTool-cleared.png | 复位、取消、提交 |
| PS-LIMITCANVAS-014 | limit-cropTool-cancel.png | 复位 |
