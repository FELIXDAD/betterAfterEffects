# 模糊画廊输入边界

Photoshop 27.3.1 · Windows 11 专业版 26200 · 简体中文 · 2026-12-27。实测 44 条。

39 个输入框，39 个读到范围。RGB 8 位，1280 × 900 px，普通像素层 A 有蓝色矩形，矩形选区从 (120, 120) 到 (700, 460)。用菜单命令打开窗口，对应字段依次测试。点输入框，按 Ctrl+A 全选，输入后用 Tab 移走焦点。每项读回并核对原值。单击画廊顶栏的取消，返回文档。未提交到图层。

“提示”表示从越界警告直接读取两端。“双向输入”表示分别输入大正数和大负数，记录移走焦点后自动改写的值。仅测试当前选项组合与单位。初始显示值可能受本次打开状态影响。单位未标明的保留空值。

选区出血在矩形选区中测试。场景、光圈、移轴三个模式的模糊上限均为 500 像素。倾斜偏移的扭曲度为 −100% 至 100%。路径模糊速度最高 500%，锥度最高 100%。旋转模糊角度为 0° 至 360°。

光照范围上下限有联动。初始 191 至 255 时，下限框提示 0 至 254，上限框提示 192 至 255。场景模糊另用两组数核对。上限改为 230，下限最多 229。下限改为 64，上限至少 65。表中的两个端点只针对当时另一框的值。终点速度在[路径模糊](path-blur.md)中先单击右侧端点。场景、路径、旋转的聚焦框在这组测试中为空且灰显。

没看清或未量到的有场景模糊的聚焦、路径模糊的聚焦、旋转模糊的聚焦。

[blurgallery-ranges.json](blurgallery-ranges.json) 与下表同序。

| 编号 | 前提 | 操作 | 结果 |
| --- | --- | --- | --- |
| PS-BLURGALLERYRANGE-001 | 场景模糊，选区出血为 0% | 框内全选，键入 9999，按 Tab | 切换焦点前读到 9。提示 0 至 100 %，Enter 确认后显示 100%。 |
| PS-BLURGALLERYRANGE-002 | 场景模糊，模糊为 15 像素 | 框内全选，键入 9999，按 Tab | 提示 0 至 500 px，Enter 确认后显示 500 像素。 |
| PS-BLURGALLERYRANGE-003 | 场景模糊，光源散景为 0% | 框内全选，键入 9999，按 Tab | 提示 0 至 100 %，Enter 确认后显示 100%。 |
| PS-BLURGALLERYRANGE-004 | 场景模糊，散景颜色为 0% | 框内全选，键入 9999，按 Tab | 提示 0 至 100 %，Enter 确认后显示 100%。 |
| PS-BLURGALLERYRANGE-005 | 场景模糊，光照范围上限 255，范围下限为 191 | 框内全选，键入 9999，按 Tab | 提示 0 至 254 levels，Enter 确认后显示 254。 |
| PS-BLURGALLERYRANGE-006 | 场景模糊，光照范围下限 191，范围上限为 255 | 框内全选，键入 9999，按 Tab | 提示 192 至 255 levels，Enter 确认后显示 255。 |
| PS-BLURGALLERYRANGE-007 | 场景模糊，杂色页，类型为颗粒，数量为 0.00% | 框内全选，键入 9999，按 Tab | 提示 0.00 至 100.00 %，Enter 确认后显示 100.00%。 |
| PS-BLURGALLERYRANGE-008 | 场景模糊，杂色页，类型为颗粒，大小为 25% | 框内全选，键入 9999，按 Tab | 提示 0 至 100 %，Enter 确认后显示 100%。 |
| PS-BLURGALLERYRANGE-009 | 场景模糊，杂色页，类型为颗粒，粗糙度为 50% | 框内全选，键入 9999，按 Tab | 提示 0 至 100 %，Enter 确认后显示 100%。 |
| PS-BLURGALLERYRANGE-010 | 场景模糊，杂色页，类型为颗粒，颜色为 0% | 框内全选，键入 9999，按 Tab | 提示 0 至 100 %，Enter 确认后显示 100%。 |
| PS-BLURGALLERYRANGE-011 | 场景模糊，杂色页，类型为颗粒，高光为 100% | 框内全选，键入 9999，按 Tab | 提示 0 至 100 %，Enter 确认后显示 100%。 |
| PS-BLURGALLERYRANGE-012 | 光圈模糊，选区出血为 0% | 框内全选，键入 9999，按 Tab | 提示 0 至 100 %，Enter 确认后显示 100%。 |
| PS-BLURGALLERYRANGE-013 | 光圈模糊，聚焦为 100% | 框内全选，键入 9999，按 Tab | 提示 0 至 100 %，Enter 确认后显示 100%。 |
| PS-BLURGALLERYRANGE-014 | 光圈模糊，模糊为 15 像素 | 框内全选，键入 9999，按 Tab | 提示 0 至 500 px，Enter 确认后显示 500 像素。 |
| PS-BLURGALLERYRANGE-015 | 光圈模糊，光源散景为 0% | 框内全选，键入 9999，按 Tab | 提示 0 至 100 %，Enter 确认后显示 100%。 |
| PS-BLURGALLERYRANGE-016 | 光圈模糊，散景颜色为 0% | 框内全选，键入 9999，按 Tab | 提示 0 至 100 %，Enter 确认后显示 100%。 |
| PS-BLURGALLERYRANGE-017 | 光圈模糊，光照范围上限 255，范围下限为 191 | 框内全选，键入 9999，按 Tab | 提示 0 至 254 levels，Enter 确认后显示 254。 |
| PS-BLURGALLERYRANGE-018 | 光圈模糊，光照范围下限 191，范围上限为 255 | 框内全选，键入 9999，按 Tab | 提示 192 至 255 levels，Enter 确认后显示 255。 |
| PS-BLURGALLERYRANGE-019 | 移轴模糊，选区出血为 0% | 框内全选，键入 9999，按 Tab | 提示 0 至 100 %，Enter 确认后显示 100%。 |
| PS-BLURGALLERYRANGE-020 | 移轴模糊，聚焦为 100% | 框内全选，键入 9999，按 Tab | 提示 0 至 100 %，Enter 确认后显示 100%。 |
| PS-BLURGALLERYRANGE-021 | 移轴模糊，模糊为 15 像素 | 框内全选，键入 9999，按 Tab | 提示 0 至 500 px，Enter 确认后显示 500 像素。 |
| PS-BLURGALLERYRANGE-022 | 移轴模糊，扭曲度为 0% | 框内全选，键入 9999，按 Tab | 提示 -100 至 100 %，Enter 确认后显示 100%。 |
| PS-BLURGALLERYRANGE-023 | 移轴模糊，光源散景为 0% | 框内全选，键入 9999，按 Tab | 提示 0 至 100 %，Enter 确认后显示 100%。 |
| PS-BLURGALLERYRANGE-024 | 移轴模糊，散景颜色为 0% | 框内全选，键入 9999，按 Tab | 提示 0 至 100 %，Enter 确认后显示 100%。 |
| PS-BLURGALLERYRANGE-025 | 移轴模糊，光照范围上限 255，范围下限为 191 | 框内全选，键入 9999，按 Tab | 提示 0 至 254 levels，Enter 确认后显示 254。 |
| PS-BLURGALLERYRANGE-026 | 移轴模糊，光照范围下限 191，范围上限为 255 | 框内全选，键入 9999，按 Tab | 提示 192 至 255 levels，Enter 确认后显示 255。 |
| PS-BLURGALLERYRANGE-027 | 路径模糊，选区出血为 0% | 框内全选，键入 9999，按 Tab | 提示 0 至 100 %，Enter 确认后显示 100%。 |
| PS-BLURGALLERYRANGE-028 | 路径模糊，速度为 50% | 框内全选，键入 9999，按 Tab | 提示 0 至 500 %，Enter 确认后显示 500%。 |
| PS-BLURGALLERYRANGE-029 | 路径模糊，锥度为 0% | 框内全选，键入 9999，按 Tab | 提示 0 至 100 %，Enter 确认后显示 100%。 |
| PS-BLURGALLERYRANGE-030 | 路径模糊，右侧路径端点选中，终点速度为 51 像素 | 框内全选，键入 99999，按 Tab | 提示 0 至 2000 px，Enter 确认后显示 2000 像素。 |
| PS-BLURGALLERYRANGE-031 | 路径模糊，动感效果页，闪光灯强度为 0% | 框内全选，键入 9999，按 Tab | 提示 0 至 100 %，Enter 确认后显示 100%。 |
| PS-BLURGALLERYRANGE-032 | 路径模糊，动感效果页，闪光灯闪光为 4 | 框内全选，键入 9999，按 Tab | 提示 1 至 100，Enter 确认后显示 100。 |
| PS-BLURGALLERYRANGE-033 | 路径模糊，杂色页，类型为颗粒，数量为 0.00% | 框内全选，键入 9999，按 Tab | 提示 0.00 至 100.00 %，Enter 确认后显示 100.00%。 |
| PS-BLURGALLERYRANGE-034 | 路径模糊，杂色页，类型为颗粒，大小为 25% | 框内全选，键入 9999，按 Tab | 提示 0 至 100 %，Enter 确认后显示 100%。 |
| PS-BLURGALLERYRANGE-035 | 路径模糊，杂色页，类型为颗粒，粗糙度为 50% | 框内全选，键入 9999，按 Tab | 提示 0 至 100 %，Enter 确认后显示 100%。 |
| PS-BLURGALLERYRANGE-036 | 路径模糊，杂色页，类型为颗粒，颜色为 0% | 框内全选，键入 9999，按 Tab | 提示 0 至 100 %，Enter 确认后显示 100%。 |
| PS-BLURGALLERYRANGE-037 | 路径模糊，杂色页，类型为颗粒，高光为 100% | 框内全选，键入 9999，按 Tab | 提示 0 至 100 %，Enter 确认后显示 100%。 |
| PS-BLURGALLERYRANGE-038 | 旋转模糊，选区出血为 0% | 框内全选，键入 9999，按 Tab | 提示 0 至 100 %，Enter 确认后显示 100%。 |
| PS-BLURGALLERYRANGE-039 | 旋转模糊，模糊角度为 30° | 框内全选，键入 9999，按 Tab | 提示 0 至 360 °，Enter 确认后显示 360°。 |
| PS-BLURGALLERYRANGE-040 | 场景模糊，范围上限设为 230 | 在范围下限输入 9999，按 Tab | 提示 0 至 229。回车后为 229。两框恢复到 191 和 255。 |
| PS-BLURGALLERYRANGE-041 | 场景模糊，范围下限设为 64 | 在范围上限输入 9999，按 Tab | 提示 65 至 255。回车后为 255。两框恢复到 191 和 255。 |
| PS-BLURGALLERYRANGE-042 | 路径模糊，效果页当前不适用，光照范围不可见 | 切至动感效果，尝试进入强度框 | 重新切回窗口时，已出现要求整数 192 至 255 的提示。提示没有标控件名，来源没看清。未把它计作闪光灯的输入范围。 |
| PS-BLURGALLERYRANGE-043 | 路径模糊，效果页当前不适用，光照范围不可见 | 在动感效果测完两个框并恢复原值，点击效果，再尝试取消 | 重新切回窗口时，已出现要求整数 192 至 255 的提示。提示没有标控件名，来源没看清。未把它计作闪光灯的输入范围。 |
| PS-BLURGALLERYRANGE-044 | 路径模糊，效果页当前不适用，光照范围不可见 | 切至杂色标签，准备展开模糊类型 | 重新切回窗口时，已出现要求整数 192 至 255 的提示。提示没有标控件名，来源没看清。未把它计作闪光灯的输入范围。 |

覆盖 `ps:filter/filter-2225`、`ps:menu/filter-2225`、`ps:tool/BlurGalleryTool`、`ps:filter/filter-2224`、`ps:menu/filter-2224`、`ps:filter/filter-2226`、`ps:menu/filter-2226`、`ps:filter/filter-2227`、`ps:menu/filter-2227`、`ps:filter/filter-2229`、`ps:menu/filter-2229`。

## 范围速查

| 英文 | 窗口 | 数值框 | 下限 | 上限 | 单位 | 依据 | 编号 |
| --- | --- | --- | --- | --- | --- | --- | --- |
| Field Blur | 场景模糊 | 选区出血 | 0 | 100 | % | 提示 | PS-BLURGALLERYRANGE-001 |
| Field Blur | 场景模糊 | 模糊 | 0 | 500 | px | 提示 | PS-BLURGALLERYRANGE-002 |
| Field Blur | 场景模糊 | 光源散景 | 0 | 100 | % | 提示 | PS-BLURGALLERYRANGE-003 |
| Field Blur | 场景模糊 | 散景颜色 | 0 | 100 | % | 提示 | PS-BLURGALLERYRANGE-004 |
| Field Blur | 场景模糊 | 范围下限 | 0 | 254 | levels | 提示 | PS-BLURGALLERYRANGE-005 |
| Field Blur | 场景模糊 | 范围上限 | 192 | 255 | levels | 提示 | PS-BLURGALLERYRANGE-006 |
| Field Blur | 场景模糊 | 数量 | 0.0 | 100.0 | % | 提示 | PS-BLURGALLERYRANGE-007 |
| Field Blur | 场景模糊 | 大小 | 0 | 100 | % | 提示 | PS-BLURGALLERYRANGE-008 |
| Field Blur | 场景模糊 | 粗糙度 | 0 | 100 | % | 提示 | PS-BLURGALLERYRANGE-009 |
| Field Blur | 场景模糊 | 颜色 | 0 | 100 | % | 提示 | PS-BLURGALLERYRANGE-010 |
| Field Blur | 场景模糊 | 高光 | 0 | 100 | % | 提示 | PS-BLURGALLERYRANGE-011 |
| Iris Blur | 光圈模糊 | 选区出血 | 0 | 100 | % | 提示 | PS-BLURGALLERYRANGE-012 |
| Iris Blur | 光圈模糊 | 聚焦 | 0 | 100 | % | 提示 | PS-BLURGALLERYRANGE-013 |
| Iris Blur | 光圈模糊 | 模糊 | 0 | 500 | px | 提示 | PS-BLURGALLERYRANGE-014 |
| Iris Blur | 光圈模糊 | 光源散景 | 0 | 100 | % | 提示 | PS-BLURGALLERYRANGE-015 |
| Iris Blur | 光圈模糊 | 散景颜色 | 0 | 100 | % | 提示 | PS-BLURGALLERYRANGE-016 |
| Iris Blur | 光圈模糊 | 范围下限 | 0 | 254 | levels | 提示 | PS-BLURGALLERYRANGE-017 |
| Iris Blur | 光圈模糊 | 范围上限 | 192 | 255 | levels | 提示 | PS-BLURGALLERYRANGE-018 |
| Tilt-Shift | 移轴模糊 | 选区出血 | 0 | 100 | % | 提示 | PS-BLURGALLERYRANGE-019 |
| Tilt-Shift | 移轴模糊 | 聚焦 | 0 | 100 | % | 提示 | PS-BLURGALLERYRANGE-020 |
| Tilt-Shift | 移轴模糊 | 模糊 | 0 | 500 | px | 提示 | PS-BLURGALLERYRANGE-021 |
| Tilt-Shift | 移轴模糊 | 扭曲度 | -100 | 100 | % | 提示 | PS-BLURGALLERYRANGE-022 |
| Tilt-Shift | 移轴模糊 | 光源散景 | 0 | 100 | % | 提示 | PS-BLURGALLERYRANGE-023 |
| Tilt-Shift | 移轴模糊 | 散景颜色 | 0 | 100 | % | 提示 | PS-BLURGALLERYRANGE-024 |
| Tilt-Shift | 移轴模糊 | 范围下限 | 0 | 254 | levels | 提示 | PS-BLURGALLERYRANGE-025 |
| Tilt-Shift | 移轴模糊 | 范围上限 | 192 | 255 | levels | 提示 | PS-BLURGALLERYRANGE-026 |
| Path Blur | 路径模糊 | 选区出血 | 0 | 100 | % | 提示 | PS-BLURGALLERYRANGE-027 |
| Path Blur | 路径模糊 | 速度 | 0 | 500 | % | 提示 | PS-BLURGALLERYRANGE-028 |
| Path Blur | 路径模糊 | 锥度 | 0 | 100 | % | 提示 | PS-BLURGALLERYRANGE-029 |
| Path Blur | 路径模糊 | 终点速度 | 0 | 2000 | px | 提示 | PS-BLURGALLERYRANGE-030 |
| Path Blur | 路径模糊 | 闪光灯强度 | 0 | 100 | % | 提示 | PS-BLURGALLERYRANGE-031 |
| Path Blur | 路径模糊 | 闪光灯闪光 | 1 | 100 | — | 提示 | PS-BLURGALLERYRANGE-032 |
| Path Blur | 路径模糊 | 数量 | 0.0 | 100.0 | % | 提示 | PS-BLURGALLERYRANGE-033 |
| Path Blur | 路径模糊 | 大小 | 0 | 100 | % | 提示 | PS-BLURGALLERYRANGE-034 |
| Path Blur | 路径模糊 | 粗糙度 | 0 | 100 | % | 提示 | PS-BLURGALLERYRANGE-035 |
| Path Blur | 路径模糊 | 颜色 | 0 | 100 | % | 提示 | PS-BLURGALLERYRANGE-036 |
| Path Blur | 路径模糊 | 高光 | 0 | 100 | % | 提示 | PS-BLURGALLERYRANGE-037 |
| Spin Blur | 旋转模糊 | 选区出血 | 0 | 100 | % | 提示 | PS-BLURGALLERYRANGE-038 |
| Spin Blur | 旋转模糊 | 模糊角度 | 0 | 360 | ° | 提示 | PS-BLURGALLERYRANGE-039 |

每条记录的 screenshot 是按 Tab 并处理提示后、恢复数值前的本机窗口截图。提示框另见 prompt，提示区的字体、颜色和 100% 布局在 layout。

路径模糊的三次附加提示见最后三条。均为原文含义的简述。没有确认这两个提示和隐藏的光照范围字段有无关系。
