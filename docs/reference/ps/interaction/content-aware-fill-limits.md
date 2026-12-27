# 内容识别填充 · Content-Aware Fill · 输入范围

Photoshop 27.3.1 · Windows 11 专业版 26200 · 简体中文 · 2026-12-27。实测 3 条。

RGB 8 位，1280 × 900，普通像素层 A，有蓝色矩形，矩形选区 (120, 120) 至 (700, 460)。打开专用工作区，点可用数值框。原值逐个读回，最后点取消，不把结果应用到图层。下限、上限来自越界提示。JSON 的截图名分别对应提示和回车后的界面。英文为对照译名。

[content-aware-fill-limits.json](content-aware-fill-limits.json) 与下表同序。

| 编号 | 前提 | 操作 | 结果 |
| --- | --- | --- | --- |
| PS-CONTENTAWAREFILLLIMIT-001 | 展开叠加选项，笔尖大小为 108 | 单击输入框，通过系统编辑框消息全选并核对选区，输入 99999，按 Tab | 提示 1 至 5000，Enter 后为 5000。 |
| PS-CONTENTAWAREFILLLIMIT-002 | 展开叠加选项，叠加不透明度为 50% | 单击输入框，通过系统编辑框消息全选并核对选区，输入 99999，按 Tab | 提示 0 至 100，Enter 后为 100%。 |
| PS-CONTENTAWAREFILLLIMIT-003 | 展开叠加选项，预览缩放为 98% | 单击输入框，通过系统编辑框消息全选并核对选区，输入 99999，按 Tab | 提示 9 至 3200，Enter 后为 3200%。 |

覆盖 `ps:menu/edit-1510`、`ps:panel/static.patchmatch`、`ps:panel/static.patchmatchfillpreview`、`ps:tool/patchMatchSamplingBrushTool`。

## 范围速查

| 编号 | 控件 | 英文对照 | 初始 | 下限 | 上限 | 单位 |
| --- | --- | --- | --- | --- | --- | --- |
| PS-CONTENTAWAREFILLLIMIT-001 | 笔尖大小 | Brush Size | 108 | 1 | 5000 | — |
| PS-CONTENTAWAREFILLLIMIT-002 | 叠加不透明度 | Overlay Opacity | 50% | 0 | 100 | % |
| PS-CONTENTAWAREFILLLIMIT-003 | 预览缩放 | Preview Zoom | 98% | 9 | 3200 | % |
