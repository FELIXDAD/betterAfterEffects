# 不弹窗的效果命令（Effects without a Dialog）

Illustrator 2026 30.1.0（136R） · Windows 11 专业版 26200 x64 · 简体中文 · 3840 × 2160，150% · 2026-12-27

17 个入口，逐条记录执行和还原。共 34 条实测。无独立选项窗，不测浮窗尺寸。未核对所有选择类型和实际像素结果。 [结构化记录](effects-without-dialog.json)

## 准备

- 单画板 RGB 1200 × 720 pt，画布 47.06%，高级工具栏。文档里有九条路径。使用选择工具的对象选择状态，绘图没有焦点输入框。
- 路径 A 为红色闭合矩形，160 × 100 pt，无描边。D 同尺寸，无填色，黑描边 2 pt。组包含三条不同填色的 90 × 100 pt 矩形，前两条另有内层编组。三个矩形在一行，左右间距各 30 pt。
- 本表验证弹窗、菜单、对象结构和一次还原。读数用点击前后的脚本对象选择、锚点、几何边界与路径总数。显示轮廓或渲染像素的变化不在这组读数内。菜单项上有快捷键不表示实按过。

## 实测要点

- 第一次进入效果菜单时，应用上一个效果、上一个效果均灰。执行轮廓化对象，两行都换名。还原后它们仍保留刚才的效果名，能再次执行。
- 以轮廓化对象为上次效果时，点第一行和点第二行都不弹窗。这里没有用带参数的上次效果验证第二行。
- 同一个路径查找器命令在效果菜单顶两行和编辑菜单使用不同粒度的名字。效果菜单保留具体操作，编辑菜单用路径查找器。
- 每条都只用一次 Ctrl+Z。还原后重做从灰变亮，重做项名称见表。

## 操作表

| 编号 | 起始选择 | 操作 | 结果 | 清单 ID |
|---|---|---|---|---|
| AI-FXNOW-001 | 选中红色路径 A | 点效果 ▸ 路径 ▸ 轮廓化对象 | 不弹窗。效果菜单顶两行变成应用“轮廓化对象”、轮廓化对象。编辑菜单为还原“轮廓化对象”。 | `ai:effect/Live Outline Object`、`ai:menu/Live Outline Object` |
| AI-FXNOW-002 | 执行上条命令后 | 按 Ctrl+Z 一次 | 重做可用，显示重做“轮廓化对象”。选择和路径几何读数与执行前相同。 | `ai:effect/Live Outline Object`、`ai:menu/Live Outline Object`、`ai:menu/undo`、`ai:menu/redo` |
| AI-FXNOW-003 | 选中红色路径 A，上次为轮廓化对象 | 点效果 ▸ 应用“轮廓化对象” | 不弹窗。效果菜单顶两行变成应用“轮廓化对象”、轮廓化对象。编辑菜单为还原“轮廓化对象”。 | `ai:effect/Adobe Apply Last Effect`、`ai:menu/Adobe Apply Last Effect` |
| AI-FXNOW-004 | 执行上条命令后 | 按 Ctrl+Z 一次 | 重做可用，显示重做“轮廓化对象”。选择和路径几何读数与执行前相同。 | `ai:effect/Adobe Apply Last Effect`、`ai:menu/Adobe Apply Last Effect`、`ai:menu/undo`、`ai:menu/redo` |
| AI-FXNOW-005 | 选中红色路径 A，上次为轮廓化对象 | 点效果 ▸ 轮廓化对象 | 不弹窗。效果菜单顶两行变成应用“轮廓化对象”、轮廓化对象。编辑菜单为还原“轮廓化对象”。 | `ai:effect/Adobe Last Effect`、`ai:menu/Adobe Last Effect` |
| AI-FXNOW-006 | 执行上条命令后 | 按 Ctrl+Z 一次 | 重做可用，显示重做“轮廓化对象”。选择和路径几何读数与执行前相同。 | `ai:effect/Adobe Last Effect`、`ai:menu/Adobe Last Effect`、`ai:menu/undo`、`ai:menu/redo` |
| AI-FXNOW-007 | 选中描边路径 D | 点效果 ▸ 路径 ▸ 轮廓化描边 | 不弹窗。效果菜单顶两行变成应用“轮廓化描边”、轮廓化描边。编辑菜单为还原“轮廓化描边”。 | `ai:effect/Live Outline Stroke`、`ai:menu/Live Outline Stroke` |
| AI-FXNOW-008 | 执行上条命令后 | 按 Ctrl+Z 一次 | 重做可用，显示重做“轮廓化描边”。选择和路径几何读数与执行前相同。 | `ai:effect/Live Outline Stroke`、`ai:menu/Live Outline Stroke`、`ai:menu/undo`、`ai:menu/redo` |
| AI-FXNOW-009 | 选中红色路径 A | 点效果 ▸ 裁剪标记 | 不弹窗。效果菜单顶两行变成应用“裁剪标记”、裁剪标记。编辑菜单为还原“裁剪标记”。 | `ai:effect/Live Trim Marks`、`ai:menu/Live Trim Marks` |
| AI-FXNOW-010 | 执行上条命令后 | 按 Ctrl+Z 一次 | 重做可用，显示重做“裁剪标记”。选择和路径几何读数与执行前相同。 | `ai:effect/Live Trim Marks`、`ai:menu/Live Trim Marks`、`ai:menu/undo`、`ai:menu/redo` |
| AI-FXNOW-011 | 选中红色路径 A | 点效果 ▸ 视频 ▸ NTSC 颜色 | 不弹窗。效果菜单顶两行变成应用“NTSC 颜色”、NTSC 颜色。编辑菜单为还原“NTSC 颜色”。 | `ai:effect/Live PSAdapter_plugin_NTSC`、`ai:menu/Live PSAdapter_plugin_NTSC` |
| AI-FXNOW-012 | 执行上条命令后 | 按 Ctrl+Z 一次 | 重做可用，显示重做“NTSC 颜色”。选择和路径几何读数与执行前相同。 | `ai:effect/Live PSAdapter_plugin_NTSC`、`ai:menu/Live PSAdapter_plugin_NTSC`、`ai:menu/undo`、`ai:menu/redo` |
| AI-FXNOW-013 | 选中外层组 | 点效果 ▸ 路径查找器 ▸ 相加 | 不弹窗。效果菜单顶两行变成应用“相加”、相加。编辑菜单为还原“路径查找器”。 | `ai:effect/Live Pathfinder Add`、`ai:menu/Live Pathfinder Add` |
| AI-FXNOW-014 | 执行上条命令后 | 按 Ctrl+Z 一次 | 重做可用，显示重做“路径查找器”。选择和路径几何读数与执行前相同。 | `ai:effect/Live Pathfinder Add`、`ai:menu/Live Pathfinder Add`、`ai:menu/undo`、`ai:menu/redo` |
| AI-FXNOW-015 | 选中外层组 | 点效果 ▸ 路径查找器 ▸ 交集 | 不弹窗。效果菜单顶两行变成应用“交集”、交集。编辑菜单为还原“路径查找器”。 | `ai:effect/Live Pathfinder Intersect`、`ai:menu/Live Pathfinder Intersect` |
| AI-FXNOW-016 | 执行上条命令后 | 按 Ctrl+Z 一次 | 重做可用，显示重做“路径查找器”。选择和路径几何读数与执行前相同。 | `ai:effect/Live Pathfinder Intersect`、`ai:menu/Live Pathfinder Intersect`、`ai:menu/undo`、`ai:menu/redo` |
| AI-FXNOW-017 | 选中外层组 | 点效果 ▸ 路径查找器 ▸ 差集 | 不弹窗。效果菜单顶两行变成应用“差集”、差集。编辑菜单为还原“路径查找器”。 | `ai:effect/Live Pathfinder Exclude`、`ai:menu/Live Pathfinder Exclude` |
| AI-FXNOW-018 | 执行上条命令后 | 按 Ctrl+Z 一次 | 重做可用，显示重做“路径查找器”。选择和路径几何读数与执行前相同。 | `ai:effect/Live Pathfinder Exclude`、`ai:menu/Live Pathfinder Exclude`、`ai:menu/undo`、`ai:menu/redo` |
| AI-FXNOW-019 | 选中外层组 | 点效果 ▸ 路径查找器 ▸ 相减 | 不弹窗。效果菜单顶两行变成应用“相减”、相减。编辑菜单为还原“路径查找器”。 | `ai:effect/Live Pathfinder Subtract`、`ai:menu/Live Pathfinder Subtract` |
| AI-FXNOW-020 | 执行上条命令后 | 按 Ctrl+Z 一次 | 重做可用，显示重做“路径查找器”。选择和路径几何读数与执行前相同。 | `ai:effect/Live Pathfinder Subtract`、`ai:menu/Live Pathfinder Subtract`、`ai:menu/undo`、`ai:menu/redo` |
| AI-FXNOW-021 | 选中外层组 | 点效果 ▸ 路径查找器 ▸ 减去后方对象 | 不弹窗。效果菜单顶两行变成应用“减去后方对象”、减去后方对象。编辑菜单为还原“路径查找器”。 | `ai:effect/Live Pathfinder Minus Back`、`ai:menu/Live Pathfinder Minus Back` |
| AI-FXNOW-022 | 执行上条命令后 | 按 Ctrl+Z 一次 | 重做可用，显示重做“路径查找器”。选择和路径几何读数与执行前相同。 | `ai:effect/Live Pathfinder Minus Back`、`ai:menu/Live Pathfinder Minus Back`、`ai:menu/undo`、`ai:menu/redo` |
| AI-FXNOW-023 | 选中外层组 | 点效果 ▸ 路径查找器 ▸ 分割 | 不弹窗。效果菜单顶两行变成应用“分割”、分割。编辑菜单为还原“路径查找器”。 | `ai:effect/Live Pathfinder Divide`、`ai:menu/Live Pathfinder Divide` |
| AI-FXNOW-024 | 执行上条命令后 | 按 Ctrl+Z 一次 | 重做可用，显示重做“路径查找器”。选择和路径几何读数与执行前相同。 | `ai:effect/Live Pathfinder Divide`、`ai:menu/Live Pathfinder Divide`、`ai:menu/undo`、`ai:menu/redo` |
| AI-FXNOW-025 | 选中外层组 | 点效果 ▸ 路径查找器 ▸ 修边 | 不弹窗。效果菜单顶两行变成应用“修边”、修边。编辑菜单为还原“路径查找器”。 | `ai:effect/Live Pathfinder Trim`、`ai:menu/Live Pathfinder Trim` |
| AI-FXNOW-026 | 执行上条命令后 | 按 Ctrl+Z 一次 | 重做可用，显示重做“路径查找器”。选择和路径几何读数与执行前相同。 | `ai:effect/Live Pathfinder Trim`、`ai:menu/Live Pathfinder Trim`、`ai:menu/undo`、`ai:menu/redo` |
| AI-FXNOW-027 | 选中外层组 | 点效果 ▸ 路径查找器 ▸ 合并 | 不弹窗。效果菜单顶两行变成应用“合并”、合并。编辑菜单为还原“路径查找器”。 | `ai:effect/Live Pathfinder Merge`、`ai:menu/Live Pathfinder Merge` |
| AI-FXNOW-028 | 执行上条命令后 | 按 Ctrl+Z 一次 | 重做可用，显示重做“路径查找器”。选择和路径几何读数与执行前相同。 | `ai:effect/Live Pathfinder Merge`、`ai:menu/Live Pathfinder Merge`、`ai:menu/undo`、`ai:menu/redo` |
| AI-FXNOW-029 | 选中外层组 | 点效果 ▸ 路径查找器 ▸ 裁剪 | 不弹窗。效果菜单顶两行变成应用“裁剪”、裁剪。编辑菜单为还原“路径查找器”。 | `ai:effect/Live Pathfinder Crop`、`ai:menu/Live Pathfinder Crop` |
| AI-FXNOW-030 | 执行上条命令后 | 按 Ctrl+Z 一次 | 重做可用，显示重做“路径查找器”。选择和路径几何读数与执行前相同。 | `ai:effect/Live Pathfinder Crop`、`ai:menu/Live Pathfinder Crop`、`ai:menu/undo`、`ai:menu/redo` |
| AI-FXNOW-031 | 选中外层组 | 点效果 ▸ 路径查找器 ▸ 轮廓 | 不弹窗。效果菜单顶两行变成应用“轮廓”、轮廓。编辑菜单为还原“路径查找器”。 | `ai:effect/Live Pathfinder Outline`、`ai:menu/Live Pathfinder Outline` |
| AI-FXNOW-032 | 执行上条命令后 | 按 Ctrl+Z 一次 | 重做可用，显示重做“路径查找器”。选择和路径几何读数与执行前相同。 | `ai:effect/Live Pathfinder Outline`、`ai:menu/Live Pathfinder Outline`、`ai:menu/undo`、`ai:menu/redo` |
| AI-FXNOW-033 | 选中外层组 | 点效果 ▸ 路径查找器 ▸ 实色混合 | 不弹窗。效果菜单顶两行变成应用“实色混合”、实色混合。编辑菜单为还原“路径查找器”。 | `ai:effect/Live Pathfinder Hard Mix`、`ai:menu/Live Pathfinder Hard Mix` |
| AI-FXNOW-034 | 执行上条命令后 | 按 Ctrl+Z 一次 | 重做可用，显示重做“路径查找器”。选择和路径几何读数与执行前相同。 | `ai:effect/Live Pathfinder Hard Mix`、`ai:menu/Live Pathfinder Hard Mix`、`ai:menu/undo`、`ai:menu/redo` |
