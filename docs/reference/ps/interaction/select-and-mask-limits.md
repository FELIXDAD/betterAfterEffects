# 选择并遮住 · Select and Mask · 输入范围

Photoshop 27.3.1 · Windows 11 专业版 26200 · 简体中文 · 2026-12-27。实测 9 条。

RGB 8 位，1280 × 900，普通像素层 A，有蓝色矩形，矩形选区 (120, 120) 至 (700, 460)。打开专用工作区，点可用数值框。原值逐个读回，最后点取消，不把结果应用到图层。下限、上限来自越界提示。JSON 的截图名分别对应提示和回车后的界面。英文为对照译名。

笔尖大小初始为 13。这次按 Ctrl+A 后再键入 99999，失焦前读到 1399999。另一次 Home 后按 Shift+End，系统回报起止位置均为 2。两次均未观测到全选。其他数值框用系统消息 EM_SETSEL 选择全部输入内容，并由 EM_GETSEL 核对后再键入。不能用这些数据判断其他框按 Ctrl+A 的效果。

[select-and-mask-limits.json](select-and-mask-limits.json) 与下表同序。

| 编号 | 前提 | 操作 | 结果 |
| --- | --- | --- | --- |
| PS-SELECTANDMASKLIMIT-001 | 笔尖大小为 13 | 单击输入框，按 Ctrl+A，输入 99999，按 Tab | 移焦前读数为 1399999。提示 1 至 5000，Enter 后为 5000。 |
| PS-SELECTANDMASKLIMIT-002 | 透明度为 20% | 单击输入框，通过系统编辑框消息全选并核对选区，输入 99999，按 Tab | 提示 0 至 100，Enter 后为 100%。 |
| PS-SELECTANDMASKLIMIT-003 | 半径为 0 像素 | 单击输入框，通过系统编辑框消息全选并核对选区，输入 99999，按 Tab | 提示 0 至 250，Enter 后为 250 像素。 |
| PS-SELECTANDMASKLIMIT-004 | 平滑为 0 | 单击输入框，通过系统编辑框消息全选并核对选区，输入 99999，按 Tab | 提示 0 至 100，Enter 后为 100。 |
| PS-SELECTANDMASKLIMIT-005 | 羽化为 0.0 像素 | 单击输入框，通过系统编辑框消息全选并核对选区，输入 99999，按 Tab | 提示 0.0 至 1000.0，Enter 后为 1000.0 像素。 |
| PS-SELECTANDMASKLIMIT-006 | 对比度为 0% | 单击输入框，通过系统编辑框消息全选并核对选区，输入 99999，按 Tab | 提示 0 至 100，Enter 后为 100%。 |
| PS-SELECTANDMASKLIMIT-007 | 移动边缘为 0% | 单击输入框，通过系统编辑框消息全选并核对选区，输入 99999，按 Tab | 提示 -100 至 100，Enter 后为 +100%。 |
| PS-SELECTANDMASKLIMIT-008 | 展开输出设置并勾选净化颜色，数量为 100% | 单击输入框，通过系统编辑框消息全选并核对选区，输入 9999，按 Tab | 提示 0 至 100，Enter 后为 100%。 |
| PS-SELECTANDMASKLIMIT-009 | 输出设置展开，净化颜色未勾，数量为空且灰显，输出到选区 | 单击屏幕物理位置 (3460, 1386) 的净化颜色 | 数量启用并显示 100%，输出到变成新建带有图层蒙版的图层。两控件位置不变。 |

覆盖 `ps:menu/select-1115`、`ps:panel/static.smartbrush`、`ps:tool/selectionLabSmartBrushTool`。

## 范围速查

| 编号 | 控件 | 英文对照 | 初始 | 下限 | 上限 | 单位 |
| --- | --- | --- | --- | --- | --- | --- |
| PS-SELECTANDMASKLIMIT-001 | 笔尖大小 | Brush Size | 13 | 1 | 5000 | — |
| PS-SELECTANDMASKLIMIT-002 | 透明度 | Transparency | 20% | 0 | 100 | % |
| PS-SELECTANDMASKLIMIT-003 | 半径 | Radius | 0 像素 | 0 | 250 | px |
| PS-SELECTANDMASKLIMIT-004 | 平滑 | Smooth | 0 | 0 | 100 | — |
| PS-SELECTANDMASKLIMIT-005 | 羽化 | Feather | 0.0 像素 | 0.0 | 1000.0 | px |
| PS-SELECTANDMASKLIMIT-006 | 对比度 | Contrast | 0% | 0 | 100 | % |
| PS-SELECTANDMASKLIMIT-007 | 移动边缘 | Shift Edge | 0% | -100 | 100 | % |
| PS-SELECTANDMASKLIMIT-008 | 数量 | Amount | 100% | 0 | 100 | % |

净化颜色 · Decontaminate Colors 的当前状态见 select-mask-clean.png。JSON 保留数量与输出框的外观、勾选框和滑块边界。
