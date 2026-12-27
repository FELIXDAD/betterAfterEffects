# 边缘、模糊与像素化输入边界

Photoshop 27.3.1 · Windows 11 专业版 26200 · 简体中文 · 2026-12-27。实测 14 条。

14 个输入框，14 个读到范围。RGB 8 位，1280 × 900 px，普通像素层 A 有蓝色矩形，无选区。用菜单命令打开窗口，对应字段依次测试。点输入框，按 Ctrl+A 全选，输入后用 Tab 移走焦点。每项读回并核对原值。整窗用 Esc 取消。未提交到图层。

“提示”表示从越界警告直接读取两端。“双向输入”表示分别输入大正数和大负数，记录移走焦点后自动改写的值。仅测试当前选项组合与单位。初始显示值可能受本次打开状态影响。单位未标明的保留空值。

浮雕效果和动感模糊的角度都接受 −360 至 360 的整数。表面模糊阈值最低 2。形状模糊半径最低 5 px。高斯模糊和高反差保留半径均为 0.1 至 1000.0 px。马赛克的大小框后显示“方形”，没有标 px。

[blur-ranges.json](blur-ranges.json) 与下表同序。

| 编号 | 前提 | 操作 | 结果 |
| --- | --- | --- | --- |
| PS-BLURRANGE-001 | 等高线，色阶为 128 | 框内全选，键入 9999，按 Tab | 提示 0 至 255，Enter 确认后显示 255。 |
| PS-BLURRANGE-002 | 浮雕效果，角度为 135 | 框内全选，键入 9999，按 Tab | 提示 -360 至 360 °，Enter 确认后显示 360。 |
| PS-BLURRANGE-003 | 浮雕效果，高度为 3 | 框内全选，键入 9999，按 Tab | 提示 1 至 100 px，Enter 确认后显示 100。 |
| PS-BLURRANGE-004 | 浮雕效果，数量为 100 | 框内全选，键入 9999，按 Tab | 提示 1 至 500 %，Enter 确认后显示 500。 |
| PS-BLURRANGE-005 | 表面模糊，半径为 5 | 框内全选，键入 9999，按 Tab | 提示 1 至 100 px，Enter 确认后显示 100。 |
| PS-BLURRANGE-006 | 表面模糊，阈值为 15 | 框内全选，键入 9999，按 Tab | 提示 2 至 255 levels，Enter 确认后显示 255。 |
| PS-BLURRANGE-007 | 动感模糊，角度为 0 | 框内全选，键入 9999，按 Tab | 提示 -360 至 360 °，Enter 确认后显示 360。 |
| PS-BLURRANGE-008 | 动感模糊，距离为 10 | 框内全选，键入 9999，按 Tab | 提示 1 至 2000 px，Enter 确认后显示 2000。 |
| PS-BLURRANGE-009 | 方框模糊，半径为 10 | 框内全选，键入 9999，按 Tab | 提示 1 至 2000 px，Enter 确认后显示 2000。 |
| PS-BLURRANGE-010 | 高斯模糊，半径为 1.0 | 框内全选，键入 9999，按 Tab | 提示 0.1 至 1000.0 px，Enter 确认后显示 1000.0。 |
| PS-BLURRANGE-011 | 形状模糊，半径为 10 | 框内全选，键入 9999，按 Tab | 提示 5 至 1000 px，Enter 确认后显示 1000。 |
| PS-BLURRANGE-012 | 马赛克，单元格大小为 8 | 框内全选，键入 9999，按 Tab | 提示 2 至 200，Enter 确认后显示 200。 |
| PS-BLURRANGE-013 | 中间值，半径为 1 | 框内全选，键入 9999，按 Tab | 提示 1 至 500 px，Enter 确认后显示 500。 |
| PS-BLURRANGE-014 | 高反差保留，半径为 10.0 | 框内全选，键入 9999，按 Tab | 提示 0.1 至 1000.0 px，Enter 确认后显示 1000.0。 |

覆盖 `ps:filter/filter-d494`、`ps:menu/filter-d494`、`ps:filter/filter-d496`、`ps:menu/filter-d496`、`ps:filter/filter-d513`、`ps:menu/filter-d513`、`ps:filter/filter-d514`、`ps:menu/filter-d514`、`ps:filter/filter-d515`、`ps:menu/filter-d515`、`ps:filter/filter-d516`、`ps:menu/filter-d516`、`ps:filter/filter-d523`、`ps:menu/filter-d523`、`ps:filter/filter-d574`、`ps:menu/filter-d574`、`ps:filter/filter-d603`、`ps:menu/filter-d603`、`ps:filter/filter-d606`、`ps:menu/filter-d606`。

## 范围速查

| 英文 | 窗口 | 数值框 | 下限 | 上限 | 单位 | 依据 | 编号 |
| --- | --- | --- | --- | --- | --- | --- | --- |
| Trace Contour | 等高线 | 色阶 | 0 | 255 | — | 提示 | PS-BLURRANGE-001 |
| Emboss | 浮雕效果 | 角度 | -360 | 360 | ° | 提示 | PS-BLURRANGE-002 |
| Emboss | 浮雕效果 | 高度 | 1 | 100 | px | 提示 | PS-BLURRANGE-003 |
| Emboss | 浮雕效果 | 数量 | 1 | 500 | % | 提示 | PS-BLURRANGE-004 |
| Surface Blur | 表面模糊 | 半径 | 1 | 100 | px | 提示 | PS-BLURRANGE-005 |
| Surface Blur | 表面模糊 | 阈值 | 2 | 255 | levels | 提示 | PS-BLURRANGE-006 |
| Motion Blur | 动感模糊 | 角度 | -360 | 360 | ° | 提示 | PS-BLURRANGE-007 |
| Motion Blur | 动感模糊 | 距离 | 1 | 2000 | px | 提示 | PS-BLURRANGE-008 |
| Box Blur | 方框模糊 | 半径 | 1 | 2000 | px | 提示 | PS-BLURRANGE-009 |
| Gaussian Blur | 高斯模糊 | 半径 | 0.1 | 1000.0 | px | 提示 | PS-BLURRANGE-010 |
| Shape Blur | 形状模糊 | 半径 | 5 | 1000 | px | 提示 | PS-BLURRANGE-011 |
| Mosaic | 马赛克 | 单元格大小 | 2 | 200 | — | 提示 | PS-BLURRANGE-012 |
| Median | 中间值 | 半径 | 1 | 500 | px | 提示 | PS-BLURRANGE-013 |
| High Pass | 高反差保留 | 半径 | 0.1 | 1000.0 | px | 提示 | PS-BLURRANGE-014 |

每条记录的 screenshot 是按 Tab 并处理提示后、恢复数值前的本机窗口截图。提示框另见 prompt，提示区的字体、颜色和 100% 布局在 layout。
