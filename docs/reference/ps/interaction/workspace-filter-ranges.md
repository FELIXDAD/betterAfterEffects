# 镜头、液化与消失点输入边界

Photoshop 27.3.1 · Windows 11 专业版 26200 · 简体中文 · 2026-12-27。实测 29 条。

28 个输入框，27 个从提示读到范围，另 1 个用弹出滑轨实测。RGB 8 位，1280 × 900 px，普通像素层 A 有蓝色矩形，无选区。用菜单命令打开窗口，对应字段依次测试。点输入框，按 Ctrl+A 全选，输入后用 Tab 移走焦点。每项读回并核对原值。整窗点取消。未提交到图层。

“提示”表示从越界警告直接读取两端。“双向输入”表示分别输入大正数和大负数，记录移走焦点后自动改写的值。仅测试当前选项组合与单位。初始显示值可能受本次打开状态影响。单位未标明的保留空值。

见[控件启用条件](filter-states.md)。镜头模糊的模糊焦距需先选透明度。镜头校正的网格需先勾选显示网格，另 10 个参数来自自定页。自适应广角的焦距在此样本的鱼眼模式下为 2.53 至 75.94 mm，未验证换片幅或文档尺寸后是否相同。液化压力下限为 1，密度下限为 0。消失点的角度显示 90，键入 9999 后仍为 90，没有范围提示，改测弹出滑轨，两端分别为 0 和 360。

[workspace-filter-ranges.json](workspace-filter-ranges.json) 与下表同序。

| 编号 | 前提 | 操作 | 结果 |
| --- | --- | --- | --- |
| PS-WORKSPACEFILTERRANGE-001 | 自适应广角，鱼眼，初始焦距 15.00 mm，裁剪因子 1.00，缩放为 100 | 框内全选，键入 9999，按 Tab | 提示 50 至 150 %，Enter 确认后显示 150。 |
| PS-WORKSPACEFILTERRANGE-002 | 自适应广角，鱼眼，初始焦距 15.00 mm，裁剪因子 1.00，焦距为 15.00 | 框内全选，键入 9999，按 Tab | 提示 2.53 至 75.94 mm，Enter 确认后显示 75.94。 |
| PS-WORKSPACEFILTERRANGE-003 | 自适应广角，鱼眼，初始焦距 15.00 mm，裁剪因子 1.00，裁剪因子为 1.00 | 框内全选，键入 9999，按 Tab | 提示 0.10 至 10.00，Enter 确认后显示 10.00。 |
| PS-WORKSPACEFILTERRANGE-004 | 镜头模糊，深度映射的源选透明度，模糊焦距为 0 | 框内全选，键入 9999，按 Tab | 提示 0 至 255，Enter 确认后显示 255。 |
| PS-WORKSPACEFILTERRANGE-005 | 镜头模糊，半径为 15 | 框内全选，键入 9999，按 Tab | 切换焦点前读到 999。提示 0 至 100，Enter 确认后显示 100。 |
| PS-WORKSPACEFILTERRANGE-006 | 镜头模糊，叶片弯度为 0 | 框内全选，键入 9999，按 Tab | 切换焦点前读到 999。提示 0 至 100，Enter 确认后显示 100。 |
| PS-WORKSPACEFILTERRANGE-007 | 镜头模糊，旋转为 0 | 框内全选，键入 9999，按 Tab | 切换焦点前读到 999。提示 0 至 360，Enter 确认后显示 360。 |
| PS-WORKSPACEFILTERRANGE-008 | 镜头模糊，亮度为 0 | 框内全选，键入 9999，按 Tab | 提示 0 至 100，Enter 确认后显示 100。 |
| PS-WORKSPACEFILTERRANGE-009 | 镜头模糊，阈值为 255 | 框内全选，键入 9999，按 Tab | 切换焦点前读到 999。提示 0 至 255，Enter 确认后显示 255。 |
| PS-WORKSPACEFILTERRANGE-010 | 镜头模糊，数量为 0 | 框内全选，键入 9999，按 Tab | 切换焦点前读到 999。提示 0 至 100，Enter 确认后显示 100。 |
| PS-WORKSPACEFILTERRANGE-011 | 镜头校正，勾选显示网格，网格大小为 64 | 框内全选，键入 99999，按 Tab | 提示 8 至 256，Enter 确认后显示 256。 |
| PS-WORKSPACEFILTERRANGE-012 | 镜头校正，镜头校正的自定页，移去扭曲为 0.00 | 框内全选，键入 99999，按 Tab | 提示 -100.00 至 +100.00，Enter 确认后显示 +100.00。 |
| PS-WORKSPACEFILTERRANGE-013 | 镜头校正，镜头校正的自定页，修复红/青边为 0.00 | 框内全选，键入 99999，按 Tab | 提示 -100.00 至 +100.00，Enter 确认后显示 +100.00。 |
| PS-WORKSPACEFILTERRANGE-014 | 镜头校正，镜头校正的自定页，修复绿/洋红边为 0.00 | 框内全选，键入 99999，按 Tab | 提示 -100.00 至 +100.00，Enter 确认后显示 +100.00。 |
| PS-WORKSPACEFILTERRANGE-015 | 镜头校正，镜头校正的自定页，修复蓝/黄边为 0.00 | 框内全选，键入 99999，按 Tab | 提示 -100.00 至 +100.00，Enter 确认后显示 +100.00。 |
| PS-WORKSPACEFILTERRANGE-016 | 镜头校正，镜头校正的自定页，数量为 0 | 框内全选，键入 99999，按 Tab | 切换焦点前读到 9999。提示 -100 至 +100，Enter 确认后显示 +100。 |
| PS-WORKSPACEFILTERRANGE-017 | 镜头校正，镜头校正的自定页，中点为 +50 | 框内全选，键入 99999，按 Tab | 提示 0 至 +100，Enter 确认后显示 +100。 |
| PS-WORKSPACEFILTERRANGE-018 | 镜头校正，镜头校正的自定页，垂直透视为 0 | 框内全选，键入 99999，按 Tab | 切换焦点前读到 999。提示 -100 至 +100，Enter 确认后显示 +100。 |
| PS-WORKSPACEFILTERRANGE-019 | 镜头校正，镜头校正的自定页，水平透视为 0 | 框内全选，键入 99999，按 Tab | 切换焦点前读到 9999。提示 -100 至 +100，Enter 确认后显示 +100。 |
| PS-WORKSPACEFILTERRANGE-020 | 镜头校正，镜头校正的自定页，角度为 0.00 | 框内全选，键入 99999，按 Tab | 提示 -360.00 至 360.00 °，Enter 确认后显示 360.00。 |
| PS-WORKSPACEFILTERRANGE-021 | 镜头校正，镜头校正的自定页，比例为 100 | 框内全选，键入 99999，按 Tab | 切换焦点前读到 9999。提示 50 至 150 %，Enter 确认后显示 150。 |
| PS-WORKSPACEFILTERRANGE-022 | 液化，大小为 100 | 框内全选，键入 999999，按 Tab | 提示 1 至 15000，Enter 确认后显示 15000。 |
| PS-WORKSPACEFILTERRANGE-023 | 液化，密度为 50 | 框内全选，键入 999999，按 Tab | 提示 0 至 100，Enter 确认后显示 100。 |
| PS-WORKSPACEFILTERRANGE-024 | 液化，压力为 100 | 框内全选，键入 999999，按 Tab | 提示 1 至 100，Enter 确认后显示 100。 |
| PS-WORKSPACEFILTERRANGE-025 | 液化，左侧第 4 个工具，速率为 80 | 框内全选，键入 9999，按 Tab | 提示 0 至 100，Enter 确认后显示 100。 |
| PS-WORKSPACEFILTERRANGE-026 | 液化，勾选显示网格及显示背景，背景不透明度为 50 | 框内全选，键入 9999，按 Tab | 提示 0 至 100，Enter 确认后显示 100。 |
| PS-WORKSPACEFILTERRANGE-027 | 消失点，网格大小为 100 | 框内全选，键入 999999，按 Tab | 提示 1 至 1000，Enter 确认后显示 1000。 |
| PS-WORKSPACEFILTERRANGE-028 | 消失点，Ctrl 拖出相邻平面，角度为 90 | 框内全选，键入 9999，按 Tab | 切换焦点前读到 90。没有范围弹窗，离开后显示 90。 |
| PS-WORKSPACEFILTERRANGE-029 | 消失点，按 PS-FILTERSTATE-006 和 007 建立相邻平面，当前角度 90 | 点角度右侧箭头。在屏幕 y=116，从 x=528 左拖 10 px，再从 x=682 右拖 10 px | 左端显示 0，右端显示 360。两次松手后滑块均位于左边。取消退出，历史记录未增加。 |

覆盖 `ps:filter/filter-d487`、`ps:menu/filter-d487`、`ps:filter/filter-d519`、`ps:menu/filter-d519`、`ps:filter/filter-d489`、`ps:menu/filter-d489`、`ps:filter/filter-d490`、`ps:menu/filter-d490`、`ps:filter/filter-d491`、`ps:menu/filter-d491`。

## 范围速查

| 英文 | 窗口 | 数值框 | 下限 | 上限 | 单位 | 依据 | 编号 |
| --- | --- | --- | --- | --- | --- | --- | --- |
| Adaptive Wide Angle | 自适应广角 | 缩放 | 50 | 150 | % | 提示 | PS-WORKSPACEFILTERRANGE-001 |
| Adaptive Wide Angle | 自适应广角 | 焦距 | 2.53 | 75.94 | mm | 提示 | PS-WORKSPACEFILTERRANGE-002 |
| Adaptive Wide Angle | 自适应广角 | 裁剪因子 | 0.1 | 10.0 | — | 提示 | PS-WORKSPACEFILTERRANGE-003 |
| Lens Blur | 镜头模糊 | 模糊焦距 | 0 | 255 | — | 提示 | PS-WORKSPACEFILTERRANGE-004 |
| Lens Blur | 镜头模糊 | 半径 | 0 | 100 | — | 提示 | PS-WORKSPACEFILTERRANGE-005 |
| Lens Blur | 镜头模糊 | 叶片弯度 | 0 | 100 | — | 提示 | PS-WORKSPACEFILTERRANGE-006 |
| Lens Blur | 镜头模糊 | 旋转 | 0 | 360 | — | 提示 | PS-WORKSPACEFILTERRANGE-007 |
| Lens Blur | 镜头模糊 | 亮度 | 0 | 100 | — | 提示 | PS-WORKSPACEFILTERRANGE-008 |
| Lens Blur | 镜头模糊 | 阈值 | 0 | 255 | — | 提示 | PS-WORKSPACEFILTERRANGE-009 |
| Lens Blur | 镜头模糊 | 数量 | 0 | 100 | — | 提示 | PS-WORKSPACEFILTERRANGE-010 |
| Lens Correction | 镜头校正 | 网格大小 | 8 | 256 | — | 提示 | PS-WORKSPACEFILTERRANGE-011 |
| Lens Correction | 镜头校正 | 移去扭曲 | -100.0 | 100.0 | — | 提示 | PS-WORKSPACEFILTERRANGE-012 |
| Lens Correction | 镜头校正 | 修复红/青边 | -100.0 | 100.0 | — | 提示 | PS-WORKSPACEFILTERRANGE-013 |
| Lens Correction | 镜头校正 | 修复绿/洋红边 | -100.0 | 100.0 | — | 提示 | PS-WORKSPACEFILTERRANGE-014 |
| Lens Correction | 镜头校正 | 修复蓝/黄边 | -100.0 | 100.0 | — | 提示 | PS-WORKSPACEFILTERRANGE-015 |
| Lens Correction | 镜头校正 | 数量 | -100 | 100 | — | 提示 | PS-WORKSPACEFILTERRANGE-016 |
| Lens Correction | 镜头校正 | 中点 | 0 | 100 | — | 提示 | PS-WORKSPACEFILTERRANGE-017 |
| Lens Correction | 镜头校正 | 垂直透视 | -100 | 100 | — | 提示 | PS-WORKSPACEFILTERRANGE-018 |
| Lens Correction | 镜头校正 | 水平透视 | -100 | 100 | — | 提示 | PS-WORKSPACEFILTERRANGE-019 |
| Lens Correction | 镜头校正 | 角度 | -360.0 | 360.0 | ° | 提示 | PS-WORKSPACEFILTERRANGE-020 |
| Lens Correction | 镜头校正 | 比例 | 50 | 150 | % | 提示 | PS-WORKSPACEFILTERRANGE-021 |
| Liquify | 液化 | 大小 | 1 | 15000 | — | 提示 | PS-WORKSPACEFILTERRANGE-022 |
| Liquify | 液化 | 密度 | 0 | 100 | — | 提示 | PS-WORKSPACEFILTERRANGE-023 |
| Liquify | 液化 | 压力 | 1 | 100 | — | 提示 | PS-WORKSPACEFILTERRANGE-024 |
| Liquify | 液化 | 速率 | 0 | 100 | — | 提示 | PS-WORKSPACEFILTERRANGE-025 |
| Liquify | 液化 | 背景不透明度 | 0 | 100 | — | 提示 | PS-WORKSPACEFILTERRANGE-026 |
| Vanishing Point | 消失点 | 网格大小 | 1 | 1000 | — | 提示 | PS-WORKSPACEFILTERRANGE-027 |
| Vanishing Point | 消失点 | 角度 | 0 | 360 | — | 滑轨 | PS-WORKSPACEFILTERRANGE-029 |

各键入用例的 screenshot 是按 Tab 并处理提示后、恢复数值前的本机窗口截图。提示框另见 prompt，提示区的字体、颜色和 100% 布局在 layout。

## 消失点的角度滑轨

先按[启用条件](filter-states.md)从矩形右边拖出相邻平面。点击和拖动坐标用屏幕物理像素。角度框没有显示度数符号。弹层在 (515, 96)，179 × 32 物理像素。边框 #262626，背景 #323232，滑轨 #575757。以 (150, 46) 为裁图原点，JSON 中的矩形折算为 100% 像素。

| 读数 | 松手后滑块亮部的水平物理像素范围（相对裁图，含两端） | 本机截图 |
| --- | --- | --- |
| 90 | 410 至 422 | vanishing-angle-popup.png |
| 0 | 373 至 385 | vanishing-angle-low.png |
| 360 | 373 至 385 | vanishing-angle-high.png |
