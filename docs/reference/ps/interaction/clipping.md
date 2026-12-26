# 剪贴组中改变底层和插层

Photoshop 27.3.1 · Windows 11 专业版 26200 · 简体中文 · 2026-12-27。实测 9 条。

每条独立建立 96 × 64 的 RGB 8 位文档。由上到下列出，＊是剪贴标志，关表示该层自身的眼睛关闭。Floor 是白色普通层，Base 是 x 从 24 到 71 的深灰竖条，A 是 y 从 8 到 23 的红条，B 是 y 从 40 到 55 的蓝条。New 是 x 从 8 到 87、y 从 26 到 37 的绿条。

[clipping.json](clipping.json) 与下表同序。

| 编号 | 前提 | 操作 | 结果 |
| --- | --- | --- | --- |
| PS-CLIP-001 | 四层均可见 | 先剪贴 A，再剪贴 B | B＊ → A＊ → Base → Floor。活动层 B。红蓝条只在 x 为 24 至 71 处可见。 |
| PS-CLIP-002 | B＊ → A＊ → Base → Floor | 关闭 Base 的可见性 | B＊ → A＊ → Base（关） → Floor。活动层 Base。A 和 B 自身仍开眼，画面中两条色带均消失。 |
| PS-CLIP-003 | B＊ → A＊ → Base → Floor | 删除 Base | B → A → Floor。活动层 Floor。A 和 B 的色带延伸至两侧。 |
| PS-CLIP-004 | B＊ → A＊ → Base → Floor | 将 Base 移到 Floor 下方 | B → A → Floor → Base。活动层 Base。A 和 B 不再剪贴到任何层。 |
| PS-CLIP-005 | B＊ → A＊ → Base → Floor | 选 Base 后在它上面新建 New，填充中段 | New＊ → B＊ → A＊ → Base → Floor。活动层 New。artLayers.add 在组顶新建，自动剪贴。 |
| PS-CLIP-006 | B＊ → A＊ → Base → Floor | 选 A 后在它上面新建 New，填充中段 | New＊ → B＊ → A＊ → Base → Floor。活动层 New。即使原先选中 A，新层仍在组顶。 |
| PS-CLIP-007 | B＊ → A＊ → Base → Floor | 将 Base 移到 B 上方 | Base → B → A → Floor。活动层 Base。A、B 不再剪贴。Base 挡住色带中段。 |
| PS-CLIP-008 | B＊ → A＊ → Base → Floor | 新建独立的 New 并移动到 A 与 Base 之间 | B＊ → A＊ → New＊ → Base → Floor。活动层 New。New 自动变成剪贴层，两侧绿条不可见。 |
| PS-CLIP-009 | B＊ → A＊ → Base → Floor | 新建独立的 New 并移动到 B 与 A 之间 | B＊ → New＊ → A＊ → Base → Floor。活动层 New。New 和原有两层均保持剪贴结构，未分组。 |

覆盖 `ps:panel/static.layers`、`ps:menu/layer-2972`、`ps:menu/layer-1114`、`ps:menu/layer-1100`、`ps:menu/layer-2713`、`ps:menu/layer-2711`。

用 [clipping.jsx](../../../../tools/ps/clipping.jsx) 调用图层接口。每次都将 grouped、visible 与 PSD 每层的剪贴和可见标志逐层核对。JSON 的 layers 按名称、剪贴标志、自身可见标志记录。pixels 逐行记录 x、y 和合成颜色。历史条数含建图步骤，不推断鼠标拖放的撤销步数。
