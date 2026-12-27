# 扭曲、拼贴、凸出与模糊输入边界

Photoshop 27.3.1 · Windows 11 专业版 26200 · 简体中文 · 2026-12-27。实测 15 条。

15 个输入框，15 个读到范围。RGB 8 位，1280 × 900 px，普通像素层 A 有蓝色矩形，无选区。用菜单命令打开窗口，对应字段依次测试。点输入框，按 Ctrl+A 全选，输入后用 Tab 移走焦点。每项读回并核对原值。整窗用 Esc 取消。未提交到图层。

“提示”表示从越界警告直接读取两端。“双向输入”表示分别输入大正数和大负数，记录移走焦点后自动改写的值。仅测试当前选项组合与单位。初始显示值可能受本次打开状态影响。单位未标明的保留空值。

拼贴数与最大位移均从 1 到 99，只有后者标百分比。凸出的大小至少 2 px，深度至少 1。特殊模糊的半径与阈值都保留一位小数。波纹的数量、旋转扭曲的角度和置换的两项比例均允许 −999 至 999。置换停在参数窗口，未确认载入置换图。

[distort-ranges.json](distort-ranges.json) 与下表同序。

| 编号 | 前提 | 操作 | 结果 |
| --- | --- | --- | --- |
| PS-DISTORTRANGE-001 | 拼贴，拼贴数为 10 | 框内全选，键入 9999，按 Tab | 提示 1 至 99，Enter 确认后显示 99。 |
| PS-DISTORTRANGE-002 | 拼贴，最大位移为 10 | 框内全选，键入 9999，按 Tab | 提示 1 至 99 %，Enter 确认后显示 99。 |
| PS-DISTORTRANGE-003 | 凸出，大小为 30 | 框内全选，键入 9999，按 Tab | 提示 2 至 255 px，Enter 确认后显示 255。 |
| PS-DISTORTRANGE-004 | 凸出，深度为 30 | 框内全选，键入 9999，按 Tab | 提示 1 至 255，Enter 确认后显示 255。 |
| PS-DISTORTRANGE-005 | 径向模糊，数量为 10 | 框内全选，键入 9999，按 Tab | 提示 1 至 100，Enter 确认后显示 100。 |
| PS-DISTORTRANGE-006 | 特殊模糊，半径为 3.0 | 框内全选，键入 9999，按 Tab | 提示 0.1 至 100.0，Enter 确认后显示 100.0。 |
| PS-DISTORTRANGE-007 | 特殊模糊，阈值为 25.0 | 框内全选，键入 9999，按 Tab | 提示 0.1 至 100.0，Enter 确认后显示 100.0。 |
| PS-DISTORTRANGE-008 | 波纹，数量为 100 | 框内全选，键入 9999，按 Tab | 提示 -999 至 999 %，Enter 确认后显示 999。 |
| PS-DISTORTRANGE-009 | 挤压，数量为 50 | 框内全选，键入 9999，按 Tab | 提示 -100 至 100 %，Enter 确认后显示 100。 |
| PS-DISTORTRANGE-010 | 球面化，数量为 100 | 框内全选，键入 9999，按 Tab | 提示 -100 至 100 %，Enter 确认后显示 100。 |
| PS-DISTORTRANGE-011 | 水波，数量为 10 | 框内全选，键入 9999，按 Tab | 提示 -100 至 100，Enter 确认后显示 100。 |
| PS-DISTORTRANGE-012 | 水波，起伏为 5 | 框内全选，键入 9999，按 Tab | 提示 0 至 20，Enter 确认后显示 20。 |
| PS-DISTORTRANGE-013 | 旋转扭曲，角度为 50 | 框内全选，键入 9999，按 Tab | 提示 -999 至 999 °，Enter 确认后显示 999。 |
| PS-DISTORTRANGE-014 | 置换，水平比例为 10 | 框内全选，键入 9999，按 Tab | 提示 -999 至 999，Enter 确认后显示 999。 |
| PS-DISTORTRANGE-015 | 置换，垂直比例为 10 | 框内全选，键入 9999，按 Tab | 提示 -999 至 999，Enter 确认后显示 999。 |

覆盖 `ps:filter/filter-d498`、`ps:menu/filter-d498`、`ps:filter/filter-d500`、`ps:menu/filter-d500`、`ps:filter/filter-d518`、`ps:menu/filter-d518`、`ps:filter/filter-d522`、`ps:menu/filter-d522`、`ps:filter/filter-d527`、`ps:menu/filter-d527`、`ps:filter/filter-d531`、`ps:menu/filter-d531`、`ps:filter/filter-d534`、`ps:menu/filter-d534`、`ps:filter/filter-d535`、`ps:menu/filter-d535`、`ps:filter/filter-d536`、`ps:menu/filter-d536`、`ps:filter/filter-d537`、`ps:menu/filter-d537`。

## 范围速查

| 英文 | 窗口 | 数值框 | 下限 | 上限 | 单位 | 依据 | 编号 |
| --- | --- | --- | --- | --- | --- | --- | --- |
| Tiles | 拼贴 | 拼贴数 | 1 | 99 | — | 提示 | PS-DISTORTRANGE-001 |
| Tiles | 拼贴 | 最大位移 | 1 | 99 | % | 提示 | PS-DISTORTRANGE-002 |
| Extrude | 凸出 | 大小 | 2 | 255 | px | 提示 | PS-DISTORTRANGE-003 |
| Extrude | 凸出 | 深度 | 1 | 255 | — | 提示 | PS-DISTORTRANGE-004 |
| Radial Blur | 径向模糊 | 数量 | 1 | 100 | — | 提示 | PS-DISTORTRANGE-005 |
| Smart Blur | 特殊模糊 | 半径 | 0.1 | 100.0 | — | 提示 | PS-DISTORTRANGE-006 |
| Smart Blur | 特殊模糊 | 阈值 | 0.1 | 100.0 | — | 提示 | PS-DISTORTRANGE-007 |
| Ripple | 波纹 | 数量 | -999 | 999 | % | 提示 | PS-DISTORTRANGE-008 |
| Pinch | 挤压 | 数量 | -100 | 100 | % | 提示 | PS-DISTORTRANGE-009 |
| Spherize | 球面化 | 数量 | -100 | 100 | % | 提示 | PS-DISTORTRANGE-010 |
| ZigZag | 水波 | 数量 | -100 | 100 | — | 提示 | PS-DISTORTRANGE-011 |
| ZigZag | 水波 | 起伏 | 0 | 20 | — | 提示 | PS-DISTORTRANGE-012 |
| Twirl | 旋转扭曲 | 角度 | -999 | 999 | ° | 提示 | PS-DISTORTRANGE-013 |
| Displace | 置换 | 水平比例 | -999 | 999 | — | 提示 | PS-DISTORTRANGE-014 |
| Displace | 置换 | 垂直比例 | -999 | 999 | — | 提示 | PS-DISTORTRANGE-015 |

每条记录的 screenshot 是按 Tab 并处理提示后、恢复数值前的本机窗口截图。提示框另见 prompt，提示区的字体、颜色和 100% 布局在 layout。
