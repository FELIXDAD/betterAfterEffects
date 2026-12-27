# 像素化、波浪和油画输入边界

Photoshop 27.3.1 · Windows 11 专业版 26200 · 简体中文 · 2026-12-27。实测 20 条。

20 个输入框，20 个读到范围。RGB 8 位，1280 × 900 px，普通像素层 A 有蓝色矩形，无选区。用菜单命令打开窗口，对应字段依次测试。点输入框，按 Ctrl+A 全选，输入后用 Tab 移走焦点。每项读回并核对原值。整窗用 Esc 取消。未提交到图层。

“提示”表示从越界警告直接读取两端。“双向输入”表示分别输入大正数和大负数，记录移走焦点后自动改写的值。仅测试当前选项组合与单位。初始显示值可能受本次打开状态影响。单位未标明的保留空值。

彩色半调四个通道的网角范围相同。点状化与晶格化的单元格大小均为 3 至 300。波浪的最小波长、最小波幅允许 1 至 998，最大波长、最大波幅允许 2 至 999。单框合法时的联动另见[波浪的成对数值框](wave-pair.md)。油画保持光照开启。描边样式和缩放最低为 0.1，描边清洁度、硬毛刷细节、闪亮最低为 0.0。

[pixel-ranges.json](pixel-ranges.json) 与下表同序。

| 编号 | 前提 | 操作 | 结果 |
| --- | --- | --- | --- |
| PS-PIXELRANGE-001 | 彩色半调，最大半径为 8 | 框内全选，键入 9999，按 Tab | 提示 4 至 127 px，Enter 确认后显示 127。 |
| PS-PIXELRANGE-002 | 彩色半调，通道1为 108 | 框内全选，键入 9999，按 Tab | 提示 -360 至 360 °，Enter 确认后显示 360。 |
| PS-PIXELRANGE-003 | 彩色半调，通道2为 162 | 框内全选，键入 9999，按 Tab | 提示 -360 至 360 °，Enter 确认后显示 360。 |
| PS-PIXELRANGE-004 | 彩色半调，通道3为 90 | 框内全选，键入 9999，按 Tab | 提示 -360 至 360 °，Enter 确认后显示 360。 |
| PS-PIXELRANGE-005 | 彩色半调，通道4为 45 | 框内全选，键入 9999，按 Tab | 提示 -360 至 360 °，Enter 确认后显示 360。 |
| PS-PIXELRANGE-006 | 点状化，单元格大小为 5 | 框内全选，键入 9999，按 Tab | 提示 3 至 300，Enter 确认后显示 300。 |
| PS-PIXELRANGE-007 | 晶格化，单元格大小为 10 | 框内全选，键入 9999，按 Tab | 提示 3 至 300，Enter 确认后显示 300。 |
| PS-PIXELRANGE-008 | 波浪，生成器数为 5 | 框内全选，键入 9999，按 Tab | 提示 1 至 999，Enter 确认后显示 999。 |
| PS-PIXELRANGE-009 | 波浪，最小波长为 10 | 框内全选，键入 9999，按 Tab | 提示 1 至 998，Enter 确认后显示 998。焦点仍在原框，相邻最大值仍为 120。 |
| PS-PIXELRANGE-010 | 波浪，最大波长为 120 | 框内全选，键入 9999，按 Tab | 提示 2 至 999，Enter 确认后显示 999。 |
| PS-PIXELRANGE-011 | 波浪，最小波幅为 5 | 框内全选，键入 9999，按 Tab | 提示 1 至 998，Enter 确认后显示 998。焦点仍在原框，相邻最大值仍为 35。 |
| PS-PIXELRANGE-012 | 波浪，最大波幅为 35 | 框内全选，键入 9999，按 Tab | 提示 2 至 999，Enter 确认后显示 999。 |
| PS-PIXELRANGE-013 | 波浪，水平比例为 100 | 框内全选，键入 9999，按 Tab | 提示 1 至 100 %，Enter 确认后显示 100。 |
| PS-PIXELRANGE-014 | 波浪，垂直比例为 100 | 框内全选，键入 9999，按 Tab | 提示 1 至 100 %，Enter 确认后显示 100。 |
| PS-PIXELRANGE-015 | 油画，描边样式为 4.0 | 框内全选，键入 9999，按 Tab | 提示 0.1 至 10.0，Enter 确认后显示 10.0。 |
| PS-PIXELRANGE-016 | 油画，描边清洁度为 2.3 | 框内全选，键入 9999，按 Tab | 提示 0.0 至 10.0，Enter 确认后显示 10.0。 |
| PS-PIXELRANGE-017 | 油画，缩放为 0.8 | 框内全选，键入 9999，按 Tab | 提示 0.1 至 10.0，Enter 确认后显示 10.0。 |
| PS-PIXELRANGE-018 | 油画，硬毛刷细节为 10.0 | 框内全选，键入 9999，按 Tab | 提示 0.0 至 10.0，Enter 确认后显示 10.0。 |
| PS-PIXELRANGE-019 | 油画，角度为 -60 | 框内全选，键入 9999，按 Tab | 提示 -360 至 360 °，Enter 确认后显示 360。 |
| PS-PIXELRANGE-020 | 油画，闪亮为 1.3 | 框内全选，键入 9999，按 Tab | 提示 0.0 至 10.0，Enter 确认后显示 10.0。 |

覆盖 `ps:filter/filter-d571`、`ps:menu/filter-d571`、`ps:filter/filter-d572`、`ps:menu/filter-d572`、`ps:filter/filter-d573`、`ps:menu/filter-d573`、`ps:filter/filter-d526`、`ps:menu/filter-d526`、`ps:filter/filter-d501`、`ps:menu/filter-d501`。

## 范围速查

| 英文 | 窗口 | 数值框 | 下限 | 上限 | 单位 | 依据 | 编号 |
| --- | --- | --- | --- | --- | --- | --- | --- |
| Color Halftone | 彩色半调 | 最大半径 | 4 | 127 | px | 提示 | PS-PIXELRANGE-001 |
| Color Halftone | 彩色半调 | 通道1 | -360 | 360 | ° | 提示 | PS-PIXELRANGE-002 |
| Color Halftone | 彩色半调 | 通道2 | -360 | 360 | ° | 提示 | PS-PIXELRANGE-003 |
| Color Halftone | 彩色半调 | 通道3 | -360 | 360 | ° | 提示 | PS-PIXELRANGE-004 |
| Color Halftone | 彩色半调 | 通道4 | -360 | 360 | ° | 提示 | PS-PIXELRANGE-005 |
| Pointillize | 点状化 | 单元格大小 | 3 | 300 | — | 提示 | PS-PIXELRANGE-006 |
| Crystallize | 晶格化 | 单元格大小 | 3 | 300 | — | 提示 | PS-PIXELRANGE-007 |
| Wave | 波浪 | 生成器数 | 1 | 999 | — | 提示 | PS-PIXELRANGE-008 |
| Wave | 波浪 | 最小波长 | 1 | 998 | — | 提示 | PS-PIXELRANGE-009 |
| Wave | 波浪 | 最大波长 | 2 | 999 | — | 提示 | PS-PIXELRANGE-010 |
| Wave | 波浪 | 最小波幅 | 1 | 998 | — | 提示 | PS-PIXELRANGE-011 |
| Wave | 波浪 | 最大波幅 | 2 | 999 | — | 提示 | PS-PIXELRANGE-012 |
| Wave | 波浪 | 水平比例 | 1 | 100 | % | 提示 | PS-PIXELRANGE-013 |
| Wave | 波浪 | 垂直比例 | 1 | 100 | % | 提示 | PS-PIXELRANGE-014 |
| Oil Paint | 油画 | 描边样式 | 0.1 | 10.0 | — | 提示 | PS-PIXELRANGE-015 |
| Oil Paint | 油画 | 描边清洁度 | 0.0 | 10.0 | — | 提示 | PS-PIXELRANGE-016 |
| Oil Paint | 油画 | 缩放 | 0.1 | 10.0 | — | 提示 | PS-PIXELRANGE-017 |
| Oil Paint | 油画 | 硬毛刷细节 | 0.0 | 10.0 | — | 提示 | PS-PIXELRANGE-018 |
| Oil Paint | 油画 | 角度 | -360 | 360 | ° | 提示 | PS-PIXELRANGE-019 |
| Oil Paint | 油画 | 闪亮 | 0.0 | 10.0 | — | 提示 | PS-PIXELRANGE-020 |

每条记录的 screenshot 是按 Tab 并处理提示后、恢复数值前的本机窗口截图。提示框另见 prompt，提示区的字体、颜色和 100% 布局在 layout。
