# 无参数窗口的滤镜和调整 · Immediate Commands

Photoshop 27.3.1 · Windows 11 专业版 26200 · 简体中文 · 2026-12-27。实测 16 条。

实测菜单是否进入需要确认的参数窗口。两层 RGB 8 位测试副本，1280 × 900，普通像素层覆盖全画布，无选区。每次下发命令后等 1.48 秒，核对前台窗口、文档、当前层和活动历史项，然后回到同一初始历史项。未测滤镜算法、智能对象和再次执行。短暂的进度窗可能未被采到。

[direct-filters.json](direct-filters.json) 与下表同序。

| 编号 | 前提 | 操作 | 结果 |
| --- | --- | --- | --- |
| PS-DIRECT-001 | 活动历史项为复制图像，普通像素层激活 | 图像 → 调整 → 反相 / Invert | 没有等待输入的对话框。历史项变为“反相”。活动层和层数不变。 |
| PS-DIRECT-002 | 活动历史项为复制图像，普通像素层激活 | 图像 → 调整 → 去色 / Desaturate | 没有等待输入的对话框。历史项变为“去色”。活动层和层数不变。 |
| PS-DIRECT-003 | 活动历史项为复制图像，普通像素层激活 | 滤镜 → 风格化 → 查找边缘 / Find Edges | 没有等待输入的对话框。历史项变为“查找边缘”。活动层和层数不变。 |
| PS-DIRECT-004 | 活动历史项为复制图像，普通像素层激活 | 滤镜 → 风格化 → 曝光过度 / Solarize | 没有等待输入的对话框。历史项变为“曝光过度”。活动层和层数不变。 |
| PS-DIRECT-005 | 活动历史项为复制图像，普通像素层激活 | 滤镜 → 模糊 → 进一步模糊 / Blur More | 没有等待输入的对话框。历史项变为“进一步模糊”。活动层和层数不变。 |
| PS-DIRECT-006 | 活动历史项为复制图像，普通像素层激活 | 滤镜 → 模糊 → 模糊 / Blur | 没有等待输入的对话框。历史项变为“模糊”。活动层和层数不变。 |
| PS-DIRECT-007 | 活动历史项为复制图像，普通像素层激活 | 滤镜 → 模糊 → 平均 / Average | 没有等待输入的对话框。历史项变为“平均”。活动层和层数不变。 |
| PS-DIRECT-008 | 活动历史项为复制图像，普通像素层激活 | 滤镜 → 锐化 → 进一步锐化 / Sharpen More | 没有等待输入的对话框。历史项变为“进一步锐化”。活动层和层数不变。 |
| PS-DIRECT-009 | 活动历史项为复制图像，普通像素层激活 | 滤镜 → 锐化 → 锐化 / Sharpen | 没有等待输入的对话框。历史项变为“锐化”。活动层和层数不变。 |
| PS-DIRECT-010 | 活动历史项为复制图像，普通像素层激活 | 滤镜 → 锐化 → 锐化边缘 / Sharpen Edges | 没有等待输入的对话框。历史项变为“锐化边缘”。活动层和层数不变。 |
| PS-DIRECT-011 | 活动历史项为复制图像，普通像素层激活 | 滤镜 → 视频 → NTSC 颜色 / NTSC Colors | 没有等待输入的对话框。历史项变为“NTSC 颜色”。活动层和层数不变。 |
| PS-DIRECT-012 | 活动历史项为复制图像，普通像素层激活 | 滤镜 → 像素化 → 彩块化 / Facet | 没有等待输入的对话框。历史项变为“彩块化”。活动层和层数不变。 |
| PS-DIRECT-013 | 活动历史项为复制图像，普通像素层激活 | 滤镜 → 像素化 → 碎片 / Fragment | 没有等待输入的对话框。历史项变为“碎片”。活动层和层数不变。 |
| PS-DIRECT-014 | 活动历史项为复制图像，普通像素层激活 | 滤镜 → 渲染 → 分层云彩 / Difference Clouds | 没有等待输入的对话框。历史项变为“分层云彩”。活动层和层数不变。 |
| PS-DIRECT-015 | 活动历史项为复制图像，普通像素层激活 | 滤镜 → 渲染 → 云彩 / Clouds | 没有等待输入的对话框。历史项变为“云彩”。活动层和层数不变。 |
| PS-DIRECT-016 | 活动历史项为复制图像，普通像素层激活 | 滤镜 → 杂色 → 去斑 / Despeckle | 没有等待输入的对话框。历史项变为“去斑”。活动层和层数不变。 |

覆盖 `ps:menu/image-1701`、`ps:filter/image-1701`、`ps:menu/image-1809`、`ps:filter/image-1809`、`ps:menu/filter-d493`、`ps:filter/filter-d493`、`ps:menu/filter-d499`、`ps:filter/filter-d499`、`ps:menu/filter-d517`、`ps:filter/filter-d517`、`ps:menu/filter-d520`、`ps:filter/filter-d520`、`ps:menu/filter-d521`、`ps:filter/filter-d521`、`ps:menu/filter-d540`、`ps:filter/filter-d540`、`ps:menu/filter-d541`、`ps:filter/filter-d541`、`ps:menu/filter-d542`、`ps:filter/filter-d542`、`ps:menu/filter-d545`、`ps:filter/filter-d545`、`ps:menu/filter-d570`、`ps:filter/filter-d570`、`ps:menu/filter-d575`、`ps:filter/filter-d575`、`ps:menu/filter-d578`、`ps:filter/filter-d578`、`ps:menu/filter-d581`、`ps:filter/filter-d581`、`ps:menu/filter-d601`、`ps:filter/filter-d601`。
