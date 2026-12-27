# 主菜单入口与选区对照（Main Menu Index）

Illustrator 2026 30.1.0（136R） · Windows 11 专业版 26200 x64 · 简体中文 · 3840 × 2160，150% · 2026-12-27

9 个顶层菜单，122 个菜单节点中有 111 个展开记录，11 个未展开。共 124 条实机操作，覆盖 631 个静态命令位置中的 618 个。其余 13 个位置未见对应行。

按[菜单清单](../menus.md)中的父菜单路径和清单 ID 同时匹配。静态项沿用仓库进度表的判定规则，排除脚本、工作区、预设库等动态条目。清单里的空格和大小写保留。下文的“已见”仅表示读到了对应的菜单行。命令是否执行、是否打开窗口、能否撤销要查具体步骤。

同一位置可能在不同选区下出现多次。共 822 次行读数，涉及 617 个不同 ID。每个位置的观测数组 observations 给出原编号、分表、截图状态和原生行号。行号从 1 开始并包含分隔线。原图名、行矩形和菜单坐标见分表。系统 150% 下量取的坐标均折合到 100% 的 px。

[结构化索引](menu-index.json)按清单顺序列出全部 631 个位置。另见[对话框入口](dialog-index.md)、[效果菜单](effects-index.md)、[面板](panel-index.md)和[工具双击](tool-double-click.md)。

## 顶层菜单

菜单节点数包含顶层本身。展开后又在不同选区打开同一菜单，会增加操作条数和行读数。

| 菜单 | 展开节点 / 全部 | 原操作条数 | 已见静态位置 / 全部 | 静态行读数 | 未展开节点 |
|---|---|---|---|---|---|
| [文件](menu-file.md) | 4 / 5 | 5 | 29 / 29 | 52 | 最近打开的文件 |
| [编辑](menu-edit.md) | 6 / 6 | 9 | 59 / 59 | 98 | — |
| [对象](menu-object.md) | 26 / 28 | 28 | 134 / 142 | 154 | 生成式、生成式 ▸ 生成式扩展 |
| [文字](menu-type.md) | 13 / 16 | 16 | 71 / 76 | 119 | 字体、最近使用的字体、旧版文本 |
| [选择](menu-select.md) | 3 / 3 | 5 | 41 / 41 | 73 | — |
| [效果](menu-effect.md) | 19 / 19 | 20 | 121 / 121 | 129 | — |
| [视图](menu-view.md) | 10 / 10 | 11 | 81 / 81 | 115 | — |
| [窗口](menu-window.md) | 29 / 34 | 29 | 69 / 69 | 69 | 扩展功能、图形样式库 ▸ 用户定义、画笔库 ▸ 用户定义、符号库 ▸ 用户定义、色板库 ▸ 用户定义 |
| [帮助](menu-help.md) | 1 / 1 | 1 | 13 / 13 | 13 | — |

## 区分路径和 ID

- [文件](menu-file.md)和[窗口](menu-window.md)的版本历史记录共用 `ai:menu/Adobe Version History File Menu Item`。两个顶层菜单均读到该行，没有点进服务。
- [对象](menu-object.md)下，图案与生成式里的生成图案共用 `ai:menu/GenAIConsolidatedPatterns`。只在图案菜单读到该行。生成式分支保持未展开。
- [效果](menu-effect.md)中的两组风格化路径同名。上半部见 AI-MENUEFFECT-010，下半部见 AI-MENUEFFECT-019。各自的状态和命令 ID 可分辨两组。

## 不同选区下有变化的行

172 个位置有两种或四种选区的可比记录。其中 36 个位置的灰显状态发生变化。文字菜单中，类型转换这一行还会改名。未采样的选区不在此表内。

| 菜单 | 命令（英文为对照译名） | 实际选区、行名与可用性 | 清单 ID |
|---|---|---|---|
| 文件 | 导出所选项目... / Export Selection... | [AI-MENUFILE-001](menu-file.md) 未选图稿，灰显。[AI-MENUFILE-005](menu-file.md) 已选两个矩形，可用 | `ai:menu/exportSelection` |
| 编辑 | 剪切 / Cut | [AI-MENUEDIT-001](menu-edit.md) 未选图稿，灰显。[AI-MENUEDIT-007](menu-edit.md) 已选两个矩形，可用 | `ai:menu/cut` |
| 编辑 | 复制 / Copy | [AI-MENUEDIT-001](menu-edit.md) 未选图稿，灰显。[AI-MENUEDIT-007](menu-edit.md) 已选两个矩形，可用 | `ai:menu/copy` |
| 编辑 | 清除 / Clear | [AI-MENUEDIT-001](menu-edit.md) 未选图稿，灰显。[AI-MENUEDIT-007](menu-edit.md) 已选两个矩形，可用 | `ai:menu/clear` |
| 编辑 ▸ 编辑颜色 | 重新着色图稿... / Recolor Artwork... | [AI-MENUEDIT-003](menu-edit.md) 未选图稿，灰显。[AI-MENUEDIT-008](menu-edit.md) 已选两个矩形，可用 | `ai:menu/Recolor Art Dialog` |
| 编辑 ▸ 编辑颜色 ▸ 使用预设值重新着色 | 颜色库... / Color Library... | [AI-MENUEDIT-004](menu-edit.md) 未选图稿，灰显。[AI-MENUEDIT-009](menu-edit.md) 已选两个矩形，可用 | `ai:menu/#-2147483229` |
| 编辑 ▸ 编辑颜色 ▸ 使用预设值重新着色 | 单色 / 1 Color | [AI-MENUEDIT-004](menu-edit.md) 未选图稿，灰显。[AI-MENUEDIT-009](menu-edit.md) 已选两个矩形，可用 | `ai:menu/#-2147483228` |
| 编辑 ▸ 编辑颜色 ▸ 使用预设值重新着色 | 双色 / 2 Colors | [AI-MENUEDIT-004](menu-edit.md) 未选图稿，灰显。[AI-MENUEDIT-009](menu-edit.md) 已选两个矩形，可用 | `ai:menu/#-2147483227` |
| 编辑 ▸ 编辑颜色 ▸ 使用预设值重新着色 | 三色 / 3 Colors | [AI-MENUEDIT-004](menu-edit.md) 未选图稿，灰显。[AI-MENUEDIT-009](menu-edit.md) 已选两个矩形，可用 | `ai:menu/#-2147483226` |
| 编辑 ▸ 编辑颜色 ▸ 使用预设值重新着色 | 颜色协调 / Color Harmony | [AI-MENUEDIT-004](menu-edit.md) 未选图稿，灰显。[AI-MENUEDIT-009](menu-edit.md) 已选两个矩形，可用 | `ai:menu/#-2147483225` |
| 编辑 ▸ 编辑颜色 | 生成式重新着色 / Generative Recolor | [AI-MENUEDIT-003](menu-edit.md) 未选图稿，灰显。[AI-MENUEDIT-008](menu-edit.md) 已选两个矩形，可用 | `ai:menu/Generative Recolor Art Dialog` |
| 编辑 ▸ 编辑颜色 | 前后混合 / Blend Front to Back | [AI-MENUEDIT-003](menu-edit.md) 未选图稿，灰显。[AI-MENUEDIT-008](menu-edit.md) 已选两个矩形，可用 | `ai:menu/Colors3` |
| 编辑 ▸ 编辑颜色 | 反相颜色 / Invert Colors | [AI-MENUEDIT-003](menu-edit.md) 未选图稿，灰显。[AI-MENUEDIT-008](menu-edit.md) 已选两个矩形，可用 | `ai:menu/Colors6` |
| 编辑 ▸ 编辑颜色 | 叠印黑色... / Overprint Black... | [AI-MENUEDIT-003](menu-edit.md) 未选图稿，灰显。[AI-MENUEDIT-008](menu-edit.md) 已选两个矩形，可用 | `ai:menu/Overprint2` |
| 编辑 ▸ 编辑颜色 | 垂直混合 / Blend Vertically | [AI-MENUEDIT-003](menu-edit.md) 未选图稿，灰显。[AI-MENUEDIT-008](menu-edit.md) 已选两个矩形，可用 | `ai:menu/Colors5` |
| 编辑 ▸ 编辑颜色 | 水平混合 / Blend Horizontally | [AI-MENUEDIT-003](menu-edit.md) 未选图稿，灰显。[AI-MENUEDIT-008](menu-edit.md) 已选两个矩形，可用 | `ai:menu/Colors4` |
| 编辑 ▸ 编辑颜色 | 调整色彩平衡... / Adjust Color Balance... | [AI-MENUEDIT-003](menu-edit.md) 未选图稿，灰显。[AI-MENUEDIT-008](menu-edit.md) 已选两个矩形，可用 | `ai:menu/Adjust3` |
| 编辑 ▸ 编辑颜色 | 调整饱和度... / Saturate... | [AI-MENUEDIT-003](menu-edit.md) 未选图稿，灰显。[AI-MENUEDIT-008](menu-edit.md) 已选两个矩形，可用 | `ai:menu/Saturate3` |
| 编辑 ▸ 编辑颜色 | 转换为 RGB / Convert to RGB | [AI-MENUEDIT-003](menu-edit.md) 未选图稿，灰显。[AI-MENUEDIT-008](menu-edit.md) 已选两个矩形，可用 | `ai:menu/Colors9` |
| 编辑 ▸ 编辑颜色 | 转换为灰度 / Convert to Grayscale | [AI-MENUEDIT-003](menu-edit.md) 未选图稿，灰显。[AI-MENUEDIT-008](menu-edit.md) 已选两个矩形，可用 | `ai:menu/Colors7` |
| 对象 | 编组 / Group | [AI-MENUOBJECT-001](menu-object.md) 未选图稿，灰显。[AI-MENUOBJECT-019](menu-object.md) 已选两个矩形，可用 | `ai:menu/group` |
| 对象 | 扩展... / Expand... | [AI-MENUOBJECT-001](menu-object.md) 未选图稿，灰显。[AI-MENUOBJECT-019](menu-object.md) 已选两个矩形，可用 | `ai:menu/Expand3` |
| 对象 | 栅格化... / Rasterize... | [AI-MENUOBJECT-001](menu-object.md) 未选图稿，灰显。[AI-MENUOBJECT-019](menu-object.md) 已选两个矩形，可用 | `ai:menu/Rasterize 8 menu item` |
| 对象 | 创建渐变网格... / Create Gradient Mesh... | [AI-MENUOBJECT-001](menu-object.md) 未选图稿，灰显。[AI-MENUOBJECT-019](menu-object.md) 已选两个矩形，可用 | `ai:menu/make mesh` |
| 对象 | 创建裁切标记 / Create Trim Marks | [AI-MENUOBJECT-001](menu-object.md) 未选图稿，灰显。[AI-MENUOBJECT-019](menu-object.md) 已选两个矩形，可用 | `ai:menu/TrimMark v25` |
| 对象 | 拼合透明度... / Flatten Transparency... | [AI-MENUOBJECT-001](menu-object.md) 未选图稿，灰显。[AI-MENUOBJECT-019](menu-object.md) 已选两个矩形，可用 | `ai:menu/Flatten Transparency` |
| 对象 | 设为像素级优化 / Make Pixel Perfect | [AI-MENUOBJECT-001](menu-object.md) 未选图稿，灰显。[AI-MENUOBJECT-019](menu-object.md) 已选两个矩形，可用 | `ai:menu/Make Pixel Perfect` |
| 文字 | 类型转换 / Convert Type | [AI-MENUTYPE-001](menu-type.md) 未选图稿，类型转换，灰显。[AI-MENUTYPE-011](menu-type.md) 只选一个区域文字对象，转换为点状文字，可用。[AI-MENUTYPE-013](menu-type.md) 只选一个路径文字对象，类型转换，灰显。[AI-MENUTYPE-015](menu-type.md) 选中两个独立区域文字对象，转换为点状文字，可用 | `ai:menu/point-area` |
| 文字 | 区域文字选项... / Area Type Options... | [AI-MENUTYPE-001](menu-type.md) 未选图稿，灰显。[AI-MENUTYPE-011](menu-type.md) 只选一个区域文字对象，可用。[AI-MENUTYPE-013](menu-type.md) 只选一个路径文字对象，灰显。[AI-MENUTYPE-015](menu-type.md) 选中两个独立区域文字对象，可用 | `ai:menu/area-type-options` |
| 文字 | 创建轮廓 / Create Outlines | [AI-MENUTYPE-001](menu-type.md) 未选图稿，灰显。[AI-MENUTYPE-011](menu-type.md) 只选一个区域文字对象，可用。[AI-MENUTYPE-013](menu-type.md) 只选一个路径文字对象，可用。[AI-MENUTYPE-015](menu-type.md) 选中两个独立区域文字对象，可用 | `ai:menu/outline` |
| 文字 | 视觉边距对齐方式 / Optical Margin Alignment | [AI-MENUTYPE-001](menu-type.md) 未选图稿，灰显。[AI-MENUTYPE-011](menu-type.md) 只选一个区域文字对象，可用。[AI-MENUTYPE-013](menu-type.md) 只选一个路径文字对象，可用。[AI-MENUTYPE-015](menu-type.md) 选中两个独立区域文字对象，可用 | `ai:menu/Adobe Optical Alignment Item` |
| 文字 | 用占位符文本填充 / Fill with Placeholder Text | [AI-MENUTYPE-001](menu-type.md) 未选图稿，灰显。[AI-MENUTYPE-011](menu-type.md) 只选一个区域文字对象，可用。[AI-MENUTYPE-013](menu-type.md) 只选一个路径文字对象，可用。[AI-MENUTYPE-015](menu-type.md) 选中两个独立区域文字对象，可用 | `ai:menu/#391` |
| 选择 | 取消选择 / Deselect | [AI-MENUSELECT-001](menu-select.md) 未选图稿，灰显。[AI-MENUSELECT-004](menu-select.md) 已选两个矩形，可用 | `ai:menu/deselectall` |
| 选择 | 上方的下一个对象 / Next Object Above | [AI-MENUSELECT-001](menu-select.md) 未选图稿，灰显。[AI-MENUSELECT-004](menu-select.md) 已选两个矩形，可用 | `ai:menu/Selection Hat 8` |
| 选择 | 下方的下一个对象 / Next Object Below | [AI-MENUSELECT-001](menu-select.md) 未选图稿，灰显。[AI-MENUSELECT-004](menu-select.md) 已选两个矩形，可用 | `ai:menu/Selection Hat 9` |
| 选择 | 存储所选对象... / Save Selection... | [AI-MENUSELECT-001](menu-select.md) 未选图稿，灰显。[AI-MENUSELECT-004](menu-select.md) 已选两个矩形，可用 | `ai:menu/Selection Hat 10` |

## 已标记占用的菜单快捷键

按各分表采集时的占用标记汇总。每个组合只列第一次出现的状态，修饰键顺序照菜单。下列组合在这台电脑上被别的程序占用，没有真按过。其它组合是否实按见对应的操作记录。

| 位置 | 菜单行 | 显示键位 | 操作编号 | 清单 ID |
|---|---|---|---|---|
| 文件 | 关闭全部 | `Alt+Ctrl+W` | [AI-MENUFILE-001](menu-file.md) | `ai:menu/closeAll` |
| 文件 | 文档设置... | `Alt+Ctrl+P` | [AI-MENUFILE-001](menu-file.md) | `ai:menu/document` |
| 文字 ▸ 插入特殊字符 ▸ 符号 | 项目符号 | `Alt+8` | [AI-MENUTYPE-006](menu-type.md) | `ai:menu/~bullet` |
| 文字 ▸ 插入特殊字符 ▸ 符号 | 段落符号 | `Alt+7` | [AI-MENUTYPE-006](menu-type.md) | `ai:menu/~paragraphSymbol` |
| 文字 ▸ 插入特殊字符 ▸ 符号 | 分节符 | `Alt+6` | [AI-MENUTYPE-006](menu-type.md) | `ai:menu/~sectionSymbol` |
| 文字 ▸ 插入特殊字符 ▸ 符号 | 商标符号 | `Alt+2` | [AI-MENUTYPE-006](menu-type.md) | `ai:menu/~trademarkSymbol` |
| 选择 | 取消选择 | `Shift+Ctrl+A` | [AI-MENUSELECT-001](menu-select.md) | `ai:menu/deselectall` |
| 视图 | 隐藏定界框 | `Shift+Ctrl+B` | [AI-MENUVIEW-001](menu-view.md) | `ai:menu/AI Bounding Box Toggle` |
| 视图 | 隐藏模板 | `Shift+Ctrl+W` | [AI-MENUVIEW-001](menu-view.md) | `ai:menu/showtemplate` |

## 未见原生菜单行的静态位置

以下只按清单列出。生成式分支没有打开，旧版文本在本次文档状态下未能展开。最近文件、字体、扩展功能和用户定义库等未展开节点另见上表。

| 父菜单 | 清单名称 | 清单 ID |
|---|---|---|
| 对象 ▸ 生成式 | 生成矢量... | `ai:menu/GenAIConsolidatedGenerateVectors` |
| 对象 ▸ 生成式 | 生成式形状填充… | `ai:menu/GenAIConsolidatedShapeFill` |
| 对象 ▸ 生成式 ▸ 生成式扩展 | 建立 | `ai:menu/Gen Expand Object Make` |
| 对象 ▸ 生成式 ▸ 生成式扩展 | 合并 | `ai:menu/Gen Expand Object Combine` |
| 对象 ▸ 生成式 | 打印出血 | `ai:menu/GenAIConsolidatedBleed` |
| 对象 ▸ 生成式 | 生成式重新着色 | `ai:menu/GenAIConsolidatedRecolor` |
| 对象 ▸ 生成式 | 生成图案 | `ai:menu/GenAIConsolidatedPatterns` |
| 对象 ▸ 生成式 | 生成历史记录 | `ai:menu/GenAIConsolidatedVariations` |
| 文字 ▸ 旧版文本 | 更新所有旧版文本 | `ai:menu/convertlegacyText` |
| 文字 ▸ 旧版文本 | 更新所选的旧版文本 | `ai:menu/convertlegacyText1` |
| 文字 ▸ 旧版文本 | 隐藏副本 | `ai:menu/convertlegacyText2` |
| 文字 ▸ 旧版文本 | 删除副本 | `ai:menu/convertlegacyText3` |
| 文字 ▸ 旧版文本 | 选择副本 | `ai:menu/convertlegacyText4` |
