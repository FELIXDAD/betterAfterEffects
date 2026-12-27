# 锐化、杂色与位移输入边界

Photoshop 27.3.1 · Windows 11 专业版 26200 · 简体中文 · 2026-12-27。实测 20 条。

18 个输入框，18 个读到范围。RGB 8 位，1280 × 900 px，普通像素层 A 有蓝色矩形，无选区。用菜单命令打开窗口，对应字段依次测试。点输入框，按 Ctrl+A 全选，输入后用 Tab 移走焦点。每项读回并核对原值。整窗用 Esc 取消。未提交到图层。

“提示”表示从越界警告直接读取两端。“双向输入”表示分别输入大正数和大负数，记录移走焦点后自动改写的值。仅测试当前选项组合与单位。初始显示值可能受本次打开状态影响。单位未标明的保留空值。

USM 锐化与智能锐化都可到 500%，前者数量从 1% 开始，后者从 0% 开始。智能锐化的角度只在“移去”选动感模糊后输入。展开阴影和高光后的六个附加框另见[智能锐化](smart-sharpen.md)。位移上限随测试画布改变，不能把一组绝对像素值用于全部文档。

[noise-ranges.json](noise-ranges.json) 与下表同序。

| 编号 | 前提 | 操作 | 结果 |
| --- | --- | --- | --- |
| PS-NOISERANGE-001 | USM 锐化，数量为 50 | 框内全选，键入 9999，按 Tab | 提示 1 至 500 %，Enter 确认后显示 500。 |
| PS-NOISERANGE-002 | USM 锐化，半径为 1.0 | 框内全选，键入 9999，按 Tab | 提示 0.1 至 1000.0 px，Enter 确认后显示 1000.0。 |
| PS-NOISERANGE-003 | USM 锐化，阈值为 0 | 框内全选，键入 9999，按 Tab | 提示 0 至 255 levels，Enter 确认后显示 255。 |
| PS-NOISERANGE-004 | 智能锐化，数量为 200 | 框内全选，键入 9999，按 Tab | 提示 0 至 500 %，Enter 确认后显示 500。 |
| PS-NOISERANGE-005 | 智能锐化，半径为 1.0 | 框内全选，键入 9999，按 Tab | 提示 0.0 至 64.0 px，Enter 确认后显示 64.0。 |
| PS-NOISERANGE-006 | 智能锐化，减少杂色为 10 | 框内全选，键入 9999，按 Tab | 提示 0 至 100 %，Enter 确认后显示 100。 |
| PS-NOISERANGE-007 | 智能锐化，角度为 0 | 框内全选，键入 9999，按 Tab | 提示 -360 至 360 °，Enter 确认后显示 360。 |
| PS-NOISERANGE-008 | 减少杂色，强度为 6 | 框内全选，键入 9999，按 Tab | 提示 0 至 10，Enter 确认后显示 10。 |
| PS-NOISERANGE-009 | 减少杂色，保留细节为 60 | 框内全选，键入 9999，按 Tab | 提示 0 至 100 %，Enter 确认后显示 100。 |
| PS-NOISERANGE-010 | 减少杂色，减少杂色为 45 | 框内全选，键入 9999，按 Tab | 提示 0 至 100 %，Enter 确认后显示 100。 |
| PS-NOISERANGE-011 | 减少杂色，锐化细节为 25 | 框内全选，键入 9999，按 Tab | 提示 0 至 100 %，Enter 确认后显示 100。 |
| PS-NOISERANGE-012 | 蒙尘与划痕，半径为 1 | 框内全选，键入 9999，按 Tab | 提示 1 至 500 px，Enter 确认后显示 500。 |
| PS-NOISERANGE-013 | 蒙尘与划痕，阈值为 0 | 框内全选，键入 9999，按 Tab | 提示 0 至 255 levels，Enter 确认后显示 255。 |
| PS-NOISERANGE-014 | 添加杂色，数量为 12.5 | 框内全选，键入 9999，按 Tab | 提示 0.10 至 400.00 %，Enter 确认后显示 400。 |
| PS-NOISERANGE-015 | 位移，水平为 0 | 框内全选，键入 9999，按 Tab | 提示 -2560 至 2560 px，Enter 确认后显示 +2560。 |
| PS-NOISERANGE-016 | 位移，垂直为 0 | 框内全选，键入 9999，按 Tab | 提示 -1800 至 1800 px，Enter 确认后显示 +1800。 |
| PS-NOISERANGE-017 | 最大值，半径为 1 | 框内全选，键入 9999，按 Tab | 提示 1 至 500 px，Enter 确认后显示 500。 |
| PS-NOISERANGE-018 | 最小值，半径为 1 | 框内全选，键入 9999，按 Tab | 提示 1 至 500 px，Enter 确认后显示 500。 |
| PS-NOISERANGE-019 | 左上角锚定，把画布扩大到 1505 × 1024 px | 滤镜 → 其它 → 位移，在水平框输入 9999，按 Tab | 提示 −3010 至 3010，确认后显示 +3010。 |
| PS-NOISERANGE-020 | 左上角锚定，把画布扩大到 1505 × 1024 px | 滤镜 → 其它 → 位移，在垂直框输入 9999，按 Tab | 提示 −2048 至 2048，确认后显示 +2048。 |

覆盖 `ps:filter/filter-d539`、`ps:menu/filter-d539`、`ps:filter/filter-d543`、`ps:menu/filter-d543`、`ps:filter/filter-d599`、`ps:menu/filter-d599`、`ps:filter/filter-d600`、`ps:menu/filter-d600`、`ps:filter/filter-d602`、`ps:menu/filter-d602`、`ps:filter/filter-d607`、`ps:menu/filter-d607`、`ps:filter/filter-d609`、`ps:menu/filter-d609`、`ps:filter/filter-d610`、`ps:menu/filter-d610`。

## 范围速查

| 英文 | 窗口 | 数值框 | 下限 | 上限 | 单位 | 依据 | 编号 |
| --- | --- | --- | --- | --- | --- | --- | --- |
| Unsharp Mask | USM 锐化 | 数量 | 1 | 500 | % | 提示 | PS-NOISERANGE-001 |
| Unsharp Mask | USM 锐化 | 半径 | 0.1 | 1000.0 | px | 提示 | PS-NOISERANGE-002 |
| Unsharp Mask | USM 锐化 | 阈值 | 0 | 255 | levels | 提示 | PS-NOISERANGE-003 |
| Smart Sharpen | 智能锐化 | 数量 | 0 | 500 | % | 提示 | PS-NOISERANGE-004 |
| Smart Sharpen | 智能锐化 | 半径 | 0.0 | 64.0 | px | 提示 | PS-NOISERANGE-005 |
| Smart Sharpen | 智能锐化 | 减少杂色 | 0 | 100 | % | 提示 | PS-NOISERANGE-006 |
| Smart Sharpen | 智能锐化 | 角度 | -360 | 360 | ° | 提示 | PS-NOISERANGE-007 |
| Reduce Noise | 减少杂色 | 强度 | 0 | 10 | — | 提示 | PS-NOISERANGE-008 |
| Reduce Noise | 减少杂色 | 保留细节 | 0 | 100 | % | 提示 | PS-NOISERANGE-009 |
| Reduce Noise | 减少杂色 | 减少杂色 | 0 | 100 | % | 提示 | PS-NOISERANGE-010 |
| Reduce Noise | 减少杂色 | 锐化细节 | 0 | 100 | % | 提示 | PS-NOISERANGE-011 |
| Dust  Scratches | 蒙尘与划痕 | 半径 | 1 | 500 | px | 提示 | PS-NOISERANGE-012 |
| Dust  Scratches | 蒙尘与划痕 | 阈值 | 0 | 255 | levels | 提示 | PS-NOISERANGE-013 |
| Add Noise | 添加杂色 | 数量 | 0.1 | 400.0 | % | 提示 | PS-NOISERANGE-014 |
| Offset | 位移 | 水平 | -2560 | 2560 | px | 提示 | PS-NOISERANGE-015 |
| Offset | 位移 | 垂直 | -1800 | 1800 | px | 提示 | PS-NOISERANGE-016 |
| Maximum | 最大值 | 半径 | 1 | 500 | px | 提示 | PS-NOISERANGE-017 |
| Minimum | 最小值 | 半径 | 1 | 500 | px | 提示 | PS-NOISERANGE-018 |

每条记录的 screenshot 是按 Tab 并处理提示后、恢复数值前的本机窗口截图。提示框另见 prompt，提示区的字体、颜色和 100% 布局在 layout。

## 位移与画布大小

最小值和最大值都受画布影响。1280 × 900 时水平为 ±2560、垂直为 ±1800。仍选像素层 A，只把画布向右下扩大到 1505 × 1024，分别读到 ±3010 和 ±2048。两组都与对应边长的两倍相符。未验证超大文档。测试后已退回原画布。
