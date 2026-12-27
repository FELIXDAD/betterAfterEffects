# 对象菜单（Object）

Illustrator 2026 30.1.0（136R） · Windows 11 专业版 26200 x64 · 简体中文 · 3840 × 2160，150% · 2026-12-27

28 条实测，涉及 26 / 28 个菜单节点。未展开对象 ▸ 生成式、对象 ▸ 生成式 ▸ 生成式扩展。本页记录展开和各行状态，未逐项执行菜单命令。

未选图稿也能展开对齐，变换、排列、分布要等到双选后才在本次两种状态中变亮。剪切蒙版的末条在本次显示编辑蒙版。生成式分支未展开。

## 实测条件

本地未保存的 1200 × 720 pt RGB 文档，画布 47.06%。测试层上有矩形、嵌套组和锁定或隐藏的路径。两矩形分别为红色 160 × 100 pt 和蓝色 100 × 140 pt，均无描边。

坐标和尺寸均为系统缩放 100% 的 px，由实测物理像素除以 1.5，保留至多两位小数。矩形为左、上、宽、高。各行矩形相对弹出菜单左上角。菜单起点和顶级点击坐标相对最大化主窗口左上角。画布缩放不影响界面读数。

- 系统菜单字体 Microsoft YaHei UI，Windows 在 144 dpi 下返回高度 18 物理 px，折合 12 px，字重 400。底色 #F9F9F9，主字 #000000，灰字 #9F9F9F，分隔线 #D7D7D7，外边 #E5E5E5。
- 每个窗口按弹出时的宽高记录。没有面板式拉宽或折叠把手。指针移到父行右边缘内 12 px，等待子菜单，再按 Esc 逐层退回。
- 中文来自本机界面。英文为对照译名，未切换语言实测。括号内字母是菜单访问键。表中的快捷键只读自实机菜单，未在本轮按键。† 表示这台电脑上被别的程序占用，没有真按过。
- [同名 JSON](menu-object.json) 按截图保存每行可见内容范围、控件矩形及状态。清单仅用于关联 ID。子菜单名、分隔线和动态库项目没有独立 ID，展开入口下的命令按行列出。

## 复测

| 编号 | 起始状态 | 操作 | 结果 | 本机截图 |
|---|---|---|---|---|
| AI-MENUOBJECT-001 | 未选图稿 | 单击菜单栏 对象 (218, 16.67) | 外框 266.67 × 996。共 40 行，灰显 20 行。 | menu-object.png |
| AI-MENUOBJECT-002 | 未选图稿，对象 已打开 | 在父菜单内移到 对齐 (252.67, 60)，悬停约 0.56 秒后检查 | 外框 178 × 144。共 6 行，灰显 0 行。 | menu-object-03.png |
| AI-MENUOBJECT-003 | 未选图稿，对象 已打开 | 在父菜单内移到 切片 (252.67, 540)，悬停约 0.56 秒后检查 | 外框 188 × 266.67。共 10 行，灰显 9 行。 | menu-object-08.png |
| AI-MENUOBJECT-004 | 未选图稿，对象 已打开 | 在父菜单内移到 路径 (252.67, 570.67)，悬停约 0.56 秒后检查 | 外框 238 × 313.33。共 12 行，灰显 11 行。 | menu-object-09.png |
| AI-MENUOBJECT-005 | 未选图稿，对象 已打开 | 在父菜单内移到 形状 (252.67, 594)，悬停约 0.56 秒后检查 | 外框 165.33 × 50.67。共 2 行，灰显 2 行。 | menu-object-10.png |
| AI-MENUOBJECT-006 | 未选图稿，对象 已打开 | 在父菜单内移到 图案 (252.67, 617.33)，悬停约 0.56 秒后检查 | 外框 262 × 112。共 4 行，灰显 1 行。 | menu-object-11.png |
| AI-MENUOBJECT-007 | 未选图稿，对象 已打开 | 在父菜单内移到 缠绕 (252.67, 640.67)，悬停约 0.56 秒后检查 | 外框 133.33 × 74。共 3 行，灰显 3 行。 | menu-object-12.png |
| AI-MENUOBJECT-008 | 未选图稿，对象 已打开 | 在父菜单内移到 重复 (252.67, 664)，悬停约 0.56 秒后检查 | 外框 121.33 × 135.33。共 5 行，灰显 4 行。 | menu-object-13.png |
| AI-MENUOBJECT-009 | 未选图稿，对象 已打开 | 在父菜单内移到 路径上的对象 (252.67, 687.33)，悬停约 0.56 秒后检查 | 外框 121.33 × 74。共 3 行，灰显 2 行。 | menu-object-14.png |
| AI-MENUOBJECT-010 | 未选图稿，对象 已打开 | 在父菜单内移到 混合 (252.67, 710.67)，悬停约 0.56 秒后检查 | 外框 262 × 189.33。共 7 行，灰显 6 行。 | menu-object-15.png |
| AI-MENUOBJECT-011 | 未选图稿，对象 已打开 | 在父菜单内移到 封套扭曲 (252.67, 734)，悬停约 0.56 秒后检查 | 外框 292.67 × 189.33。共 7 行，灰显 6 行。 | menu-object-16.png |
| AI-MENUOBJECT-012 | 未选图稿，对象 已打开 | 在父菜单内移到 透视 (252.67, 757.33)，悬停约 0.56 秒后检查 | 外框 217.33 × 97.33。共 4 行，灰显 4 行。 | menu-object-17.png |
| AI-MENUOBJECT-013 | 未选图稿，对象 已打开 | 在父菜单内移到 实时上色 (252.67, 780.67)，悬停约 0.56 秒后检查 | 外框 224.67 × 135.33。共 5 行，灰显 4 行。 | menu-object-18.png |
| AI-MENUOBJECT-014 | 未选图稿，对象 已打开 | 在父菜单内移到 模型 (252.67, 804)，悬停约 0.56 秒后检查 | 外框 152.67 × 74。共 3 行，灰显 3 行。 | menu-object-19.png |
| AI-MENUOBJECT-015 | 未选图稿，对象 已打开 | 在父菜单内移到 图像描摹 (252.67, 827.33)，悬停约 0.56 秒后检查 | 外框 164.67 × 104.67。共 4 行，灰显 4 行。 | menu-object-20.png |
| AI-MENUOBJECT-016 | 未选图稿，对象 已打开 | 在父菜单内移到 文本绕排 (252.67, 850.67)，悬停约 0.56 秒后检查 | 外框 169.33 × 81.33。共 3 行，灰显 2 行。 | menu-object-21.png |
| AI-MENUOBJECT-017 | 未选图稿，对象 已打开 | 在父菜单内移到 画板 (252.67, 928)，悬停约 0.56 秒后检查 | 外框 188 × 135.33。共 5 行，灰显 4 行。 | menu-object-24.png |
| AI-MENUOBJECT-018 | 未选图稿，对象 已打开 | 在父菜单内移到 图表 (252.67, 951.33)，悬停约 0.56 秒后检查 | 外框 149.33 × 120.67。共 5 行，灰显 4 行。 | menu-object-25.png |
| AI-MENUOBJECT-019 | 已选两个矩形 | 单击菜单栏 对象 (218, 16.67) | 外框 266.67 × 996。共 40 行，灰显 5 行。变化为变换 可用、子菜单、排列 可用、子菜单、分布 可用、子菜单、编组 可用、锁定 可用、子菜单、隐藏 可用、子菜单、扩展... 可用、栅格化... 可用、创建渐变网格... 可用、创建裁切标记 可用、拼合透明度... 可用、设为像素级优化 可用、剪切蒙版 可用、子菜单、复合路径 可用、子菜单、收集以导出 可用、子菜单。 | menu-object-ab.png |
| AI-MENUOBJECT-020 | 已选两个矩形，对象 已打开 | 在父菜单内移到 变换 (252.67, 13.33)，悬停约 0.56 秒后检查 | 外框 265.33 × 212.67。共 8 行，灰显 1 行。 | menu-object-01-ab.png |
| AI-MENUOBJECT-021 | 已选两个矩形，对象 已打开 | 在父菜单内移到 排列 (252.67, 36.67)，悬停约 0.56 秒后检查 | 外框 255.33 × 128。共 5 行，灰显 0 行。 | menu-object-02-ab.png |
| AI-MENUOBJECT-022 | 已选两个矩形，对象 已打开 | 在父菜单内移到 对齐 (252.67, 60)，悬停约 0.56 秒后检查 | 外框 178 × 144。共 6 行，灰显 0 行。勾选、灰显和名称均未见变化。 | menu-object-03-ab.png |
| AI-MENUOBJECT-023 | 已选两个矩形，对象 已打开 | 在父菜单内移到 分布 (252.67, 83.33)，悬停约 0.56 秒后检查 | 外框 178.67 × 144。共 6 行，灰显 0 行。 | menu-object-04-ab.png |
| AI-MENUOBJECT-024 | 已选两个矩形，对象 已打开 | 在父菜单内移到 锁定 (252.67, 184)，悬停约 0.56 秒后检查 | 外框 214.67 × 74。共 3 行，灰显 0 行。 | menu-object-05-ab.png |
| AI-MENUOBJECT-025 | 已选两个矩形，对象 已打开 | 在父菜单内移到 隐藏 (252.67, 230.67)，悬停约 0.56 秒后检查 | 外框 214.67 × 74。共 3 行，灰显 0 行。 | menu-object-06-ab.png |
| AI-MENUOBJECT-026 | 已选两个矩形，对象 已打开 | 在父菜单内移到 剪切蒙版 (252.67, 881.33)，悬停约 0.56 秒后检查 | 外框 214 × 74。共 3 行，灰显 2 行。 | menu-object-22-ab.png |
| AI-MENUOBJECT-027 | 已选两个矩形，对象 已打开 | 在父菜单内移到 复合路径 (252.67, 904.67)，悬停约 0.56 秒后检查 | 外框 233.33 × 50.67。共 2 行，灰显 1 行。 | menu-object-23-ab.png |
| AI-MENUOBJECT-028 | 已选两个矩形，对象 已打开 | 在父菜单内移到 收集以导出 (252.67, 982)，悬停约 0.56 秒后检查 | 外框 181.33 × 50.67。共 2 行，灰显 0 行。 | menu-object-26-ab.png |

## 对象 · 未选图稿

对应 AI-MENUOBJECT-001。弹出起点 (193.33, 26.67)，外框 266.67 × 996。

| 中文 | 英文对照 | 左、上、宽、高 | 状态 | 快捷键提示 | 清单 ID |
|---|---|---|---|---|---|
| 变换 (T) | Transform | 2, 2, 262.67, 23.33 | 灰显、子菜单 | — | — |
| 排列 (A) | Arrange | 2, 25.33, 262.67, 23.33 | 灰显、子菜单 | — | — |
| 对齐 (A) | Align | 2, 48.67, 262.67, 23.33 | 可用、子菜单 | — | — |
| 分布 (U) | Distribute | 2, 72, 262.67, 23.33 | 灰显、子菜单 | — | — |
| 分隔线 | — | 2, 95.33, 262.67, 7.33 | — | — | — |
| 编组 (G) | Group | 2, 102.67, 262.67, 23.33 | 灰显 | Ctrl+G | `ai:menu/group` |
| 取消编组 (U) | Ungroup | 2, 126, 262.67, 23.33 | 灰显 | Shift+Ctrl+G | `ai:menu/ungroup` |
| 取消全部编组 | Ungroup All | 2, 149.33, 262.67, 23.33 | 灰显 | Alt+Shift+G | `ai:menu/ungroupAll` |
| 锁定 (L) | Lock | 2, 172.67, 262.67, 23.33 | 灰显、子菜单 | — | — |
| 全部解锁 (K) | Unlock All | 2, 196, 262.67, 23.33 | 可用 | Alt+Ctrl+2 | `ai:menu/unlockAll` |
| 隐藏 (H) | Hide | 2, 219.33, 262.67, 23.33 | 灰显、子菜单 | — | — |
| 显示全部 | Show All | 2, 242.67, 262.67, 23.33 | 可用 | Alt+Ctrl+3 | `ai:menu/showAll` |
| 分隔线 | — | 2, 266, 262.67, 7.33 | — | — | — |
| 扩展... (X) | Expand... | 2, 273.33, 262.67, 23.33 | 灰显 | — | `ai:menu/Expand3` |
| 扩展外观 (E) | Expand Appearance | 2, 296.67, 262.67, 23.33 | 灰显 | — | `ai:menu/expandStyle` |
| 裁剪图像 (C) | Crop Image | 2, 320, 262.67, 23.33 | 灰显 | — | `ai:menu/Crop Image` |
| 栅格化... (Z) | Rasterize... | 2, 343.33, 262.67, 23.33 | 灰显 | — | `ai:menu/Rasterize 8 menu item` |
| 创建渐变网格... (D) | Create Gradient Mesh... | 2, 366.67, 262.67, 23.33 | 灰显 | — | `ai:menu/make mesh` |
| 创建对象马赛克... (J) | Create Object Mosaic... | 2, 390, 262.67, 23.33 | 灰显 | — | `ai:menu/AI Object Mosaic Plug-in4` |
| 创建裁切标记 (C) | Create Trim Marks | 2, 413.33, 262.67, 23.33 | 灰显 | — | `ai:menu/TrimMark v25` |
| 拼合透明度... (F) | Flatten Transparency... | 2, 436.67, 262.67, 23.33 | 灰显 | — | `ai:menu/Flatten Transparency` |
| 分隔线 | — | 2, 460, 262.67, 7.33 | — | — | — |
| 设为像素级优化 (M) | Make Pixel Perfect | 2, 467.33, 262.67, 23.33 | 灰显 | — | `ai:menu/Make Pixel Perfect` |
| 分隔线 | — | 2, 490.67, 262.67, 7.33 | — | — | — |
| 生成式 | Generative | 2, 498, 262.67, 23.33 | 可用、子菜单 | — | — |
| 分隔线 | — | 2, 521.33, 262.67, 7.33 | — | — | — |
| 切片 (S) | Slice | 2, 528.67, 262.67, 23.33 | 可用、子菜单 | — | — |
| 分隔线 | — | 2, 552, 262.67, 7.33 | — | — | — |
| 路径 (P) | Path | 2, 559.33, 262.67, 23.33 | 可用、子菜单 | — | — |
| 形状 (P) | Shape | 2, 582.67, 262.67, 23.33 | 可用、子菜单 | — | — |
| 图案 (E) | Pattern | 2, 606, 262.67, 23.33 | 可用、子菜单 | — | — |
| 缠绕 | Intertwine | 2, 629.33, 262.67, 23.33 | 可用、子菜单 | — | — |
| 重复 | Repeat | 2, 652.67, 262.67, 23.33 | 可用、子菜单 | — | — |
| 路径上的对象 | Objects on Path | 2, 676, 262.67, 23.33 | 可用、子菜单 | — | — |
| 混合 (B) | Blend | 2, 699.33, 262.67, 23.33 | 可用、子菜单 | — | — |
| 封套扭曲 (V) | Envelope Distort | 2, 722.67, 262.67, 23.33 | 可用、子菜单 | — | — |
| 透视 (P) | Perspective | 2, 746, 262.67, 23.33 | 可用、子菜单 | — | — |
| 实时上色 (N) | Live Paint | 2, 769.33, 262.67, 23.33 | 可用、子菜单 | — | — |
| 模型 | Mockup | 2, 792.67, 262.67, 23.33 | 可用、子菜单 | — | — |
| 图像描摹 | Image Trace | 2, 816, 262.67, 23.33 | 可用、子菜单 | — | — |
| 文本绕排 (W) | Text Wrap | 2, 839.33, 262.67, 23.33 | 可用、子菜单 | — | — |
| 分隔线 | — | 2, 862.67, 262.67, 7.33 | — | — | — |
| 剪切蒙版 (M) | Clipping Mask | 2, 870, 262.67, 23.33 | 灰显、子菜单 | — | — |
| 复合路径 (O) | Compound Path | 2, 893.33, 262.67, 23.33 | 灰显、子菜单 | — | — |
| 画板 (A) | Artboards | 2, 916.67, 262.67, 23.33 | 可用、子菜单 | — | — |
| 图表 (R) | Graph | 2, 940, 262.67, 23.33 | 可用、子菜单 | — | — |
| 分隔线 | — | 2, 963.33, 262.67, 7.33 | — | — | — |
| 收集以导出 | Collect for Export | 2, 970.67, 262.67, 23.33 | 灰显、子菜单 | — | — |

## 对象 ▸ 对齐 · 未选图稿

对应 AI-MENUOBJECT-002。弹出起点 (456, 73.33)，外框 178 × 144。

| 中文 | 英文对照 | 左、上、宽、高 | 状态 | 快捷键提示 | 清单 ID |
|---|---|---|---|---|---|
| 水平左对齐 (L) | Horizontal Align Left | 2, 2, 174, 23.33 | 可用 | — | `ai:menu/Horizontal Align Left` |
| 水平居中对齐 (C) | Horizontal Align Center | 2, 25.33, 174, 23.33 | 可用 | — | `ai:menu/Horizontal Align Center` |
| 水平右对齐 (R) | Horizontal Align Right | 2, 48.67, 174, 23.33 | 可用 | — | `ai:menu/Horizontal Align Right` |
| 垂直顶对齐 (T) | Vertical Align Top | 2, 72, 174, 23.33 | 可用 | — | `ai:menu/Vertical Align Top` |
| 垂直居中对齐 (A) | Vertical Align Center | 2, 95.33, 174, 23.33 | 可用 | — | `ai:menu/Vertical Align Center` |
| 垂直底对齐 (B) | Vertical Align Bottom | 2, 118.67, 174, 23.33 | 可用 | — | `ai:menu/Vertical Align Bottom` |

## 对象 ▸ 切片 · 未选图稿

对应 AI-MENUOBJECT-003。弹出起点 (456, 553.33)，外框 188 × 266.67。

| 中文 | 英文对照 | 左、上、宽、高 | 状态 | 快捷键提示 | 清单 ID |
|---|---|---|---|---|---|
| 建立 (M) | Make | 2, 2, 184, 23.33 | 灰显 | — | `ai:menu/AISlice Make Slice` |
| 释放 (R) | Release | 2, 25.33, 184, 23.33 | 灰显 | — | `ai:menu/AISlice Release Slice` |
| 分隔线 | — | 2, 48.67, 184, 7.33 | — | — | — |
| 从参考线创建 (G) | Create from Guides | 2, 56, 184, 23.33 | 灰显 | — | `ai:menu/AISlice Create from Guides` |
| 从所选对象创建 (S) | Create from Selection | 2, 79.33, 184, 23.33 | 灰显 | — | `ai:menu/AISlice Create from Selection` |
| 分隔线 | — | 2, 102.67, 184, 7.33 | — | — | — |
| 复制切片 (D) | Duplicate Slice | 2, 110, 184, 23.33 | 灰显 | — | `ai:menu/AISlice Duplicate` |
| 组合切片 (B) | Combine Slices | 2, 133.33, 184, 23.33 | 灰显 | — | `ai:menu/AISlice Combine` |
| 划分切片... (V) | Divide Slices... | 2, 156.67, 184, 23.33 | 灰显 | — | `ai:menu/AISlice Divide` |
| 全部删除 (A) | Delete All | 2, 180, 184, 23.33 | 灰显 | — | `ai:menu/AISlice Delete All Slices` |
| 分隔线 | — | 2, 203.33, 184, 7.33 | — | — | — |
| 切片选项... (O) | Slice Options... | 2, 210.67, 184, 23.33 | 灰显 | — | `ai:menu/AISlice Slice Options` |
| 分隔线 | — | 2, 234, 184, 7.33 | — | — | — |
| 剪切到画板 (C) | Clip to Artboard | 2, 241.33, 184, 23.33 | 可用、勾选 | — | `ai:menu/AISlice Clip to Artboard` |

## 对象 ▸ 路径 · 未选图稿

对应 AI-MENUOBJECT-004。弹出起点 (456, 584)，外框 238 × 313.33。

| 中文 | 英文对照 | 左、上、宽、高 | 状态 | 快捷键提示 | 清单 ID |
|---|---|---|---|---|---|
| 连接 (J) | Join | 2, 2, 234, 23.33 | 灰显 | Ctrl+J | `ai:menu/join` |
| 平均... (V) | Average... | 2, 25.33, 234, 23.33 | 灰显 | Alt+Ctrl+J | `ai:menu/average` |
| 分隔线 | — | 2, 48.67, 234, 7.33 | — | — | — |
| 轮廓化描边 (U) | Outline Stroke | 2, 56, 234, 23.33 | 灰显 | — | `ai:menu/OffsetPath v22` |
| 偏移路径... (O) | Offset Path... | 2, 79.33, 234, 23.33 | 灰显 | — | `ai:menu/OffsetPath v23` |
| 反转路径方向 (E) | Reverse Path Direction | 2, 102.67, 234, 23.33 | 灰显 | — | `ai:menu/Reverse Path Direction` |
| 分隔线 | — | 2, 126, 234, 7.33 | — | — | — |
| 简化... (M) | Simplify... | 2, 133.33, 234, 23.33 | 灰显 | — | `ai:menu/simplify menu item` |
| 平滑... | Smooth... | 2, 156.67, 234, 23.33 | 灰显 | — | `ai:menu/smooth menu item` |
| 添加锚点 (A) | Add Anchor Points | 2, 180, 234, 23.33 | 灰显 | — | `ai:menu/Add Anchor Points2` |
| 移去锚点 (R) | Remove Anchor Points | 2, 203.33, 234, 23.33 | 灰显 | — | `ai:menu/Remove Anchor Points menu` |
| 分割下方对象 (D) | Divide Objects Below | 2, 226.67, 234, 23.33 | 灰显 | — | `ai:menu/Knife Tool2` |
| 分隔线 | — | 2, 250, 234, 7.33 | — | — | — |
| 分割为网格... (S) | Split Into Grid... | 2, 257.33, 234, 23.33 | 灰显 | — | `ai:menu/Rows and Columns....` |
| 分隔线 | — | 2, 280.67, 234, 7.33 | — | — | — |
| 清理... (C) | Clean Up... | 2, 288, 234, 23.33 | 可用 | — | `ai:menu/cleanup menu item` |

## 对象 ▸ 形状 · 未选图稿

对应 AI-MENUOBJECT-005。弹出起点 (456, 607.33)，外框 165.33 × 50.67。

| 中文 | 英文对照 | 左、上、宽、高 | 状态 | 快捷键提示 | 清单 ID |
|---|---|---|---|---|---|
| 转换为形状 (C) | Convert to Shape | 2, 2, 161.33, 23.33 | 灰显 | — | `ai:menu/Convert to Shape` |
| 扩展形状 (E) | Expand Shape | 2, 25.33, 161.33, 23.33 | 灰显 | — | `ai:menu/Expand Shape` |

## 对象 ▸ 图案 · 未选图稿

对应 AI-MENUOBJECT-006。弹出起点 (456, 630.67)，外框 262 × 112。

| 中文 | 英文对照 | 左、上、宽、高 | 状态 | 快捷键提示 | 清单 ID |
|---|---|---|---|---|---|
| 建立 (M) | Make | 2, 2, 258, 23.33 | 可用 | — | `ai:menu/Adobe Make Pattern` |
| 分隔线 | — | 2, 25.33, 258, 7.33 | — | — | — |
| 编辑图案 (P) | Edit Pattern | 2, 32.67, 258, 23.33 | 灰显 | Shift+Ctrl+F8 | `ai:menu/Adobe Edit Pattern` |
| 拼贴边缘颜色... (T) | Tile Edge Color... | 2, 56, 258, 23.33 | 可用 | — | `ai:menu/Adobe Pattern Tile Color` |
| 分隔线 | — | 2, 79.33, 258, 7.33 | — | — | — |
| 生成图案 | Generate Patterns | 2, 86.67, 258, 23.33 | 可用 | — | `ai:menu/GenAIConsolidatedPatterns` |

## 对象 ▸ 缠绕 · 未选图稿

对应 AI-MENUOBJECT-007。弹出起点 (456, 654)，外框 133.33 × 74。

| 中文 | 英文对照 | 左、上、宽、高 | 状态 | 快捷键提示 | 清单 ID |
|---|---|---|---|---|---|
| 建立 (M) | Make | 2, 2, 129.33, 23.33 | 灰显 | — | `ai:menu/Partial Rearrange Make` |
| 释放 (R) | Release | 2, 25.33, 129.33, 23.33 | 灰显 | — | `ai:menu/Partial Rearrange Release` |
| 编辑 (E) | Edit | 2, 48.67, 129.33, 23.33 | 灰显 | — | `ai:menu/Partial Rearrange Edit` |

## 对象 ▸ 重复 · 未选图稿

对应 AI-MENUOBJECT-008。弹出起点 (456, 677.33)，外框 121.33 × 135.33。

| 中文 | 英文对照 | 左、上、宽、高 | 状态 | 快捷键提示 | 清单 ID |
|---|---|---|---|---|---|
| 径向 | Radial | 2, 2, 117.33, 23.33 | 灰显 | — | `ai:menu/Make Radial Repeat` |
| 网格 | Grid | 2, 25.33, 117.33, 23.33 | 灰显 | — | `ai:menu/Make Grid Repeat` |
| 镜像 | Mirror | 2, 48.67, 117.33, 23.33 | 灰显 | — | `ai:menu/Make Symmetry Repeat` |
| 分隔线 | — | 2, 72, 117.33, 7.33 | — | — | — |
| 释放 | Release | 2, 79.33, 117.33, 23.33 | 灰显 | — | `ai:menu/Release Repeat Art` |
| 选项... | Options... | 2, 102.67, 117.33, 23.33 | 可用 | — | `ai:menu/Repeat Art Options` |
| 分隔线 | — | 2, 126, 117.33, 7.33 | — | — | — |

## 对象 ▸ 路径上的对象 · 未选图稿

对应 AI-MENUOBJECT-009。弹出起点 (456, 700.67)，外框 121.33 × 74。

| 中文 | 英文对照 | 左、上、宽、高 | 状态 | 快捷键提示 | 清单 ID |
|---|---|---|---|---|---|
| 附加... | Attach... | 2, 2, 117.33, 23.33 | 灰显 | — | `ai:menu/Attach Objects on Path` |
| 选项... | Options... | 2, 25.33, 117.33, 23.33 | 可用 | — | `ai:menu/Options Objects on Path` |
| 展开 | Expand | 2, 48.67, 117.33, 23.33 | 灰显 | — | `ai:menu/Expand Objects on Path` |

## 对象 ▸ 混合 · 未选图稿

对应 AI-MENUOBJECT-010。弹出起点 (456, 724)，外框 262 × 189.33。

| 中文 | 英文对照 | 左、上、宽、高 | 状态 | 快捷键提示 | 清单 ID |
|---|---|---|---|---|---|
| 建立 (M) | Make | 2, 2, 258, 23.33 | 灰显 | Alt+Ctrl+B | `ai:menu/Path Blend Make` |
| 释放 (R) | Release | 2, 25.33, 258, 23.33 | 灰显 | Alt+Shift+Ctrl+B | `ai:menu/Path Blend Release` |
| 分隔线 | — | 2, 48.67, 258, 7.33 | — | — | — |
| 混合选项... (O) | Blend Options... | 2, 56, 258, 23.33 | 可用 | — | `ai:menu/Path Blend Options` |
| 分隔线 | — | 2, 79.33, 258, 7.33 | — | — | — |
| 扩展 (E) | Expand | 2, 86.67, 258, 23.33 | 灰显 | — | `ai:menu/Path Blend Expand` |
| 分隔线 | — | 2, 110, 258, 7.33 | — | — | — |
| 替换混合轴 (S) | Replace Spine | 2, 117.33, 258, 23.33 | 灰显 | — | `ai:menu/Path Blend Replace Spine` |
| 反向混合轴 (V) | Reverse Spine | 2, 140.67, 258, 23.33 | 灰显 | — | `ai:menu/Path Blend Reverse Spine` |
| 反向堆叠 (F) | Reverse Front to Back | 2, 164, 258, 23.33 | 灰显 | — | `ai:menu/Path Blend Reverse Stack` |

## 对象 ▸ 封套扭曲 · 未选图稿

对应 AI-MENUOBJECT-011。弹出起点 (456, 747.33)，外框 292.67 × 189.33。

| 中文 | 英文对照 | 左、上、宽、高 | 状态 | 快捷键提示 | 清单 ID |
|---|---|---|---|---|---|
| 用变形建立... (W) | Make with Warp... | 2, 2, 288.67, 23.33 | 灰显 | Alt+Shift+Ctrl+W | `ai:menu/Make Warp` |
| 用网格建立... (M) | Make with Mesh... | 2, 25.33, 288.67, 23.33 | 灰显 | Alt+Ctrl+M | `ai:menu/Create Envelope Grid` |
| 用顶层对象建立 (T) | Make with Top Object | 2, 48.67, 288.67, 23.33 | 灰显 | Alt+Ctrl+C | `ai:menu/Make Envelope` |
| 释放 (R) | Release | 2, 72, 288.67, 23.33 | 灰显 | — | `ai:menu/Release Envelope` |
| 分隔线 | — | 2, 95.33, 288.67, 7.33 | — | — | — |
| 封套选项... (O) | Envelope Options... | 2, 102.67, 288.67, 23.33 | 可用 | — | `ai:menu/Envelope Options` |
| 分隔线 | — | 2, 126, 288.67, 7.33 | — | — | — |
| 扩展 (X) | Expand | 2, 133.33, 288.67, 23.33 | 灰显 | — | `ai:menu/Expand Envelope` |
| 分隔线 | — | 2, 156.67, 288.67, 7.33 | — | — | — |
| 编辑内容 (E) | Edit Contents | 2, 164, 288.67, 23.33 | 灰显 | — | `ai:menu/Edit Envelope Contents` |

## 对象 ▸ 透视 · 未选图稿

对应 AI-MENUOBJECT-012。弹出起点 (456, 770.67)，外框 217.33 × 97.33。

| 中文 | 英文对照 | 左、上、宽、高 | 状态 | 快捷键提示 | 清单 ID |
|---|---|---|---|---|---|
| 附加到现用平面 (A) | Attach to Active Plane | 2, 2, 213.33, 23.33 | 灰显 | — | `ai:menu/Attach to Active Plane` |
| 通过透视释放 (R) | Release with Perspective | 2, 25.33, 213.33, 23.33 | 灰显 | — | `ai:menu/Release with Perspective` |
| 移动平面以匹配对象 (M) | Move Plane to Match Object | 2, 48.67, 213.33, 23.33 | 灰显 | — | `ai:menu/Show Object Grid Plane` |
| 编辑文本 (E) | Edit Text | 2, 72, 213.33, 23.33 | 灰显 | — | `ai:menu/Edit Original Object` |

## 对象 ▸ 实时上色 · 未选图稿

对应 AI-MENUOBJECT-013。弹出起点 (456, 794)，外框 224.67 × 135.33。

| 中文 | 英文对照 | 左、上、宽、高 | 状态 | 快捷键提示 | 清单 ID |
|---|---|---|---|---|---|
| 建立 (A) | Make | 2, 2, 220.67, 23.33 | 灰显 | Alt+Ctrl+X | `ai:menu/Make Planet X` |
| 合并 (M) | Merge | 2, 25.33, 220.67, 23.33 | 灰显 | — | `ai:menu/Marge Planet X` |
| 释放 (R) | Release | 2, 48.67, 220.67, 23.33 | 灰显 | — | `ai:menu/Release Planet X` |
| 分隔线 | — | 2, 72, 220.67, 7.33 | — | — | — |
| 间隙选项... (G) | Gap Options... | 2, 79.33, 220.67, 23.33 | 可用 | — | `ai:menu/Planet X Options` |
| 分隔线 | — | 2, 102.67, 220.67, 7.33 | — | — | — |
| 扩展 (E) | Expand | 2, 110, 220.67, 23.33 | 灰显 | — | `ai:menu/Expand Planet X` |

## 对象 ▸ 模型 · 未选图稿

对应 AI-MENUOBJECT-014。弹出起点 (456, 817.33)，外框 152.67 × 74。

| 中文 | 英文对照 | 左、上、宽、高 | 状态 | 快捷键提示 | 清单 ID |
|---|---|---|---|---|---|
| 预览模型 (P) | Preview Mockup | 2, 2, 148.67, 23.33 | 灰显 | — | `ai:menu/Make Vector Edge` |
| 释放 (R) | Release | 2, 25.33, 148.67, 23.33 | 灰显 | — | `ai:menu/Release Vector Edge` |
| 编辑 (E) | Edit | 2, 48.67, 148.67, 23.33 | 灰显 | — | `ai:menu/Edit Vector Edge` |

## 对象 ▸ 图像描摹 · 未选图稿

对应 AI-MENUOBJECT-015。弹出起点 (456, 840.67)，外框 164.67 × 104.67。

| 中文 | 英文对照 | 左、上、宽、高 | 状态 | 快捷键提示 | 清单 ID |
|---|---|---|---|---|---|
| 建立 (M) | Make | 2, 2, 160.67, 23.33 | 灰显 | — | `ai:menu/Make Image Tracing` |
| 建立并扩展 (K) | Make and Expand | 2, 25.33, 160.67, 23.33 | 灰显 | — | `ai:menu/Make and Expand Image Tracing` |
| 释放 (R) | Release | 2, 48.67, 160.67, 23.33 | 灰显 | — | `ai:menu/Release Image Tracing` |
| 分隔线 | — | 2, 72, 160.67, 7.33 | — | — | — |
| 扩展 (E) | Expand | 2, 79.33, 160.67, 23.33 | 灰显 | — | `ai:menu/Expand Image Tracing` |

## 对象 ▸ 文本绕排 · 未选图稿

对应 AI-MENUOBJECT-016。弹出起点 (456, 864)，外框 169.33 × 81.33。

| 中文 | 英文对照 | 左、上、宽、高 | 状态 | 快捷键提示 | 清单 ID |
|---|---|---|---|---|---|
| 建立 | Make | 2, 2, 165.33, 23.33 | 灰显 | — | `ai:menu/Make Text Wrap` |
| 释放 | Release | 2, 25.33, 165.33, 23.33 | 灰显 | — | `ai:menu/Release Text Wrap` |
| 分隔线 | — | 2, 48.67, 165.33, 7.33 | — | — | — |
| 文本绕排选项... | Text Wrap Options... | 2, 56, 165.33, 23.33 | 可用 | — | `ai:menu/Text Wrap Options...` |

## 对象 ▸ 画板 · 未选图稿

对应 AI-MENUOBJECT-017。弹出起点 (456, 941.33)，外框 188 × 135.33。

| 中文 | 英文对照 | 左、上、宽、高 | 状态 | 快捷键提示 | 清单 ID |
|---|---|---|---|---|---|
| 转换为画板 (C) | Convert to Artboards | 2, 2, 184, 23.33 | 灰显 | — | `ai:menu/setCropMarks` |
| 分隔线 | — | 2, 25.33, 184, 7.33 | — | — | — |
| 重新排列画板 (E) | Rearrange Artboards | 2, 32.67, 184, 23.33 | 灰显 | — | `ai:menu/ReArrange Artboards` |
| 分隔线 | — | 2, 56, 184, 7.33 | — | — | — |
| 适合图稿边界 (B) | Fit to Artwork Bounds | 2, 63.33, 184, 23.33 | 可用 | — | `ai:menu/Fit Artboard to artwork bounds` |
| 切换方向 | Switch Orientation | 2, 86.67, 184, 23.33 | 灰显 | — | `ai:menu/Switch Orientation` |
| 适合选中的图稿 (S) | Fit to Selected Art | 2, 110, 184, 23.33 | 灰显 | — | `ai:menu/Fit Artboard to selected Art` |

## 对象 ▸ 图表 · 未选图稿

对应 AI-MENUOBJECT-018。弹出起点 (456, 964.67)，外框 149.33 × 120.67。

| 中文 | 英文对照 | 左、上、宽、高 | 状态 | 快捷键提示 | 清单 ID |
|---|---|---|---|---|---|
| 类型... (T) | Type... | 2, 2, 145.33, 23.33 | 可用 | — | `ai:menu/setGraphStyle` |
| 数据... (D) | Data... | 2, 25.33, 145.33, 23.33 | 灰显 | — | `ai:menu/editGraphData` |
| 设计... (E) | Design... | 2, 48.67, 145.33, 23.33 | 灰显 | — | `ai:menu/graphDesigns` |
| 柱形图... (C) | Column... | 2, 72, 145.33, 23.33 | 灰显 | — | `ai:menu/setBarDesign` |
| 标记... (M) | Marker... | 2, 95.33, 145.33, 23.33 | 灰显 | — | `ai:menu/setIconDesign` |

## 对象 · 已选两个矩形

对应 AI-MENUOBJECT-019。弹出起点 (193.33, 26.67)，外框 266.67 × 996。

| 中文 | 英文对照 | 左、上、宽、高 | 状态 | 快捷键提示 | 清单 ID |
|---|---|---|---|---|---|
| 变换 (T) | Transform | 2, 2, 262.67, 23.33 | 可用、子菜单 | — | — |
| 排列 (A) | Arrange | 2, 25.33, 262.67, 23.33 | 可用、子菜单 | — | — |
| 对齐 (A) | Align | 2, 48.67, 262.67, 23.33 | 可用、子菜单 | — | — |
| 分布 (U) | Distribute | 2, 72, 262.67, 23.33 | 可用、子菜单 | — | — |
| 分隔线 | — | 2, 95.33, 262.67, 7.33 | — | — | — |
| 编组 (G) | Group | 2, 102.67, 262.67, 23.33 | 可用 | Ctrl+G | `ai:menu/group` |
| 取消编组 (U) | Ungroup | 2, 126, 262.67, 23.33 | 灰显 | Shift+Ctrl+G | `ai:menu/ungroup` |
| 取消全部编组 | Ungroup All | 2, 149.33, 262.67, 23.33 | 灰显 | Alt+Shift+G | `ai:menu/ungroupAll` |
| 锁定 (L) | Lock | 2, 172.67, 262.67, 23.33 | 可用、子菜单 | — | — |
| 全部解锁 (K) | Unlock All | 2, 196, 262.67, 23.33 | 可用 | Alt+Ctrl+2 | `ai:menu/unlockAll` |
| 隐藏 (H) | Hide | 2, 219.33, 262.67, 23.33 | 可用、子菜单 | — | — |
| 显示全部 | Show All | 2, 242.67, 262.67, 23.33 | 可用 | Alt+Ctrl+3 | `ai:menu/showAll` |
| 分隔线 | — | 2, 266, 262.67, 7.33 | — | — | — |
| 扩展... (X) | Expand... | 2, 273.33, 262.67, 23.33 | 可用 | — | `ai:menu/Expand3` |
| 扩展外观 (E) | Expand Appearance | 2, 296.67, 262.67, 23.33 | 灰显 | — | `ai:menu/expandStyle` |
| 裁剪图像 (C) | Crop Image | 2, 320, 262.67, 23.33 | 灰显 | — | `ai:menu/Crop Image` |
| 栅格化... (Z) | Rasterize... | 2, 343.33, 262.67, 23.33 | 可用 | — | `ai:menu/Rasterize 8 menu item` |
| 创建渐变网格... (D) | Create Gradient Mesh... | 2, 366.67, 262.67, 23.33 | 可用 | — | `ai:menu/make mesh` |
| 创建对象马赛克... (J) | Create Object Mosaic... | 2, 390, 262.67, 23.33 | 灰显 | — | `ai:menu/AI Object Mosaic Plug-in4` |
| 创建裁切标记 (C) | Create Trim Marks | 2, 413.33, 262.67, 23.33 | 可用 | — | `ai:menu/TrimMark v25` |
| 拼合透明度... (F) | Flatten Transparency... | 2, 436.67, 262.67, 23.33 | 可用 | — | `ai:menu/Flatten Transparency` |
| 分隔线 | — | 2, 460, 262.67, 7.33 | — | — | — |
| 设为像素级优化 (M) | Make Pixel Perfect | 2, 467.33, 262.67, 23.33 | 可用 | — | `ai:menu/Make Pixel Perfect` |
| 分隔线 | — | 2, 490.67, 262.67, 7.33 | — | — | — |
| 生成式 | Generative | 2, 498, 262.67, 23.33 | 可用、子菜单 | — | — |
| 分隔线 | — | 2, 521.33, 262.67, 7.33 | — | — | — |
| 切片 (S) | Slice | 2, 528.67, 262.67, 23.33 | 可用、子菜单 | — | — |
| 分隔线 | — | 2, 552, 262.67, 7.33 | — | — | — |
| 路径 (P) | Path | 2, 559.33, 262.67, 23.33 | 可用、子菜单 | — | — |
| 形状 (P) | Shape | 2, 582.67, 262.67, 23.33 | 可用、子菜单 | — | — |
| 图案 (E) | Pattern | 2, 606, 262.67, 23.33 | 可用、子菜单 | — | — |
| 缠绕 | Intertwine | 2, 629.33, 262.67, 23.33 | 可用、子菜单 | — | — |
| 重复 | Repeat | 2, 652.67, 262.67, 23.33 | 可用、子菜单 | — | — |
| 路径上的对象 | Objects on Path | 2, 676, 262.67, 23.33 | 可用、子菜单 | — | — |
| 混合 (B) | Blend | 2, 699.33, 262.67, 23.33 | 可用、子菜单 | — | — |
| 封套扭曲 (V) | Envelope Distort | 2, 722.67, 262.67, 23.33 | 可用、子菜单 | — | — |
| 透视 (P) | Perspective | 2, 746, 262.67, 23.33 | 可用、子菜单 | — | — |
| 实时上色 (N) | Live Paint | 2, 769.33, 262.67, 23.33 | 可用、子菜单 | — | — |
| 模型 | Mockup | 2, 792.67, 262.67, 23.33 | 可用、子菜单 | — | — |
| 图像描摹 | Image Trace | 2, 816, 262.67, 23.33 | 可用、子菜单 | — | — |
| 文本绕排 (W) | Text Wrap | 2, 839.33, 262.67, 23.33 | 可用、子菜单 | — | — |
| 分隔线 | — | 2, 862.67, 262.67, 7.33 | — | — | — |
| 剪切蒙版 (M) | Clipping Mask | 2, 870, 262.67, 23.33 | 可用、子菜单 | — | — |
| 复合路径 (O) | Compound Path | 2, 893.33, 262.67, 23.33 | 可用、子菜单 | — | — |
| 画板 (A) | Artboards | 2, 916.67, 262.67, 23.33 | 可用、子菜单 | — | — |
| 图表 (R) | Graph | 2, 940, 262.67, 23.33 | 可用、子菜单 | — | — |
| 分隔线 | — | 2, 963.33, 262.67, 7.33 | — | — | — |
| 收集以导出 | Collect for Export | 2, 970.67, 262.67, 23.33 | 可用、子菜单 | — | — |

## 对象 ▸ 变换 · 已选两个矩形

对应 AI-MENUOBJECT-020。弹出起点 (456, 26.67)，外框 265.33 × 212.67。

| 中文 | 英文对照 | 左、上、宽、高 | 状态 | 快捷键提示 | 清单 ID |
|---|---|---|---|---|---|
| 再次变换 (T) | Transform Again | 2, 2, 261.33, 23.33 | 灰显 | Ctrl+D | `ai:menu/transformagain` |
| 分隔线 | — | 2, 25.33, 261.33, 7.33 | — | — | — |
| 移动... (M) | Move... | 2, 32.67, 261.33, 23.33 | 可用 | Shift+Ctrl+M | `ai:menu/transformmove` |
| 旋转... (R) | Rotate... | 2, 56, 261.33, 23.33 | 可用 | — | `ai:menu/transformrotate` |
| 镜像... (E) | Reflect... | 2, 79.33, 261.33, 23.33 | 可用 | — | `ai:menu/transformreflect` |
| 缩放... (S) | Scale... | 2, 102.67, 261.33, 23.33 | 可用 | — | `ai:menu/transformscale` |
| 倾斜... (H) | Shear... | 2, 126, 261.33, 23.33 | 可用 | — | `ai:menu/transformshear` |
| 分隔线 | — | 2, 149.33, 261.33, 7.33 | — | — | — |
| 分别变换... (N) | Transform Each... | 2, 156.67, 261.33, 23.33 | 可用 | Alt+Shift+Ctrl+D | `ai:menu/Transform3` |
| 分隔线 | — | 2, 180, 261.33, 7.33 | — | — | — |
| 重置定界框 (B) | Reset Bounding Box | 2, 187.33, 261.33, 23.33 | 可用 | — | `ai:menu/AI Reset Bounding Box` |

## 对象 ▸ 排列 · 已选两个矩形

对应 AI-MENUOBJECT-021。弹出起点 (456, 50)，外框 255.33 × 128。

| 中文 | 英文对照 | 左、上、宽、高 | 状态 | 快捷键提示 | 清单 ID |
|---|---|---|---|---|---|
| 置于顶层 (F) | Bring to Front | 2, 2, 251.33, 23.33 | 可用 | Shift+Ctrl+] | `ai:menu/sendToFront` |
| 前移一层 (O) | Bring Forward | 2, 25.33, 251.33, 23.33 | 可用 | Ctrl+] | `ai:menu/sendForward` |
| 后移一层 (B) | Send Backward | 2, 48.67, 251.33, 23.33 | 可用 | Ctrl+[ | `ai:menu/sendBackward` |
| 置于底层 (A) | Send to Back | 2, 72, 251.33, 23.33 | 可用 | Shift+Ctrl+[ | `ai:menu/sendToBack` |
| 分隔线 | — | 2, 95.33, 251.33, 7.33 | — | — | — |
| 发送至当前图层 (L) | Send to Current Layer | 2, 102.67, 251.33, 23.33 | 可用 | — | `ai:menu/Selection Hat 2` |

## 对象 ▸ 对齐 · 已选两个矩形

对应 AI-MENUOBJECT-022。弹出起点 (456, 73.33)，外框 178 × 144。

| 中文 | 英文对照 | 左、上、宽、高 | 状态 | 快捷键提示 | 清单 ID |
|---|---|---|---|---|---|
| 水平左对齐 (L) | Horizontal Align Left | 2, 2, 174, 23.33 | 可用 | — | `ai:menu/Horizontal Align Left` |
| 水平居中对齐 (C) | Horizontal Align Center | 2, 25.33, 174, 23.33 | 可用 | — | `ai:menu/Horizontal Align Center` |
| 水平右对齐 (R) | Horizontal Align Right | 2, 48.67, 174, 23.33 | 可用 | — | `ai:menu/Horizontal Align Right` |
| 垂直顶对齐 (T) | Vertical Align Top | 2, 72, 174, 23.33 | 可用 | — | `ai:menu/Vertical Align Top` |
| 垂直居中对齐 (A) | Vertical Align Center | 2, 95.33, 174, 23.33 | 可用 | — | `ai:menu/Vertical Align Center` |
| 垂直底对齐 (B) | Vertical Align Bottom | 2, 118.67, 174, 23.33 | 可用 | — | `ai:menu/Vertical Align Bottom` |

## 对象 ▸ 分布 · 已选两个矩形

对应 AI-MENUOBJECT-023。弹出起点 (456, 96.67)，外框 178.67 × 144。

| 中文 | 英文对照 | 左、上、宽、高 | 状态 | 快捷键提示 | 清单 ID |
|---|---|---|---|---|---|
| 垂直顶分布 (T) | Vertical Distribute Top | 2, 2, 174.67, 23.33 | 可用 | — | `ai:menu/Vertical Distribute Top` |
| 垂直居中分布 (D) | Vertical Distribute Center | 2, 25.33, 174.67, 23.33 | 可用 | — | `ai:menu/Vertical Distribute Center` |
| 垂直底分布 (B) | Vertical Distribute Bottom | 2, 48.67, 174.67, 23.33 | 可用 | — | `ai:menu/Vertical Distribute Bottom` |
| 水平左分布 (L) | Horizontal Distribute Left | 2, 72, 174.67, 23.33 | 可用 | — | `ai:menu/Horizontal Distribute Left` |
| 水平居中分布 (C) | Horizontal Distribute Center | 2, 95.33, 174.67, 23.33 | 可用 | — | `ai:menu/Horizontal Distribute Center` |
| 水平右分布 (R) | Horizontal Distribute Right | 2, 118.67, 174.67, 23.33 | 可用 | — | `ai:menu/Horizontal Distribute Right` |

## 对象 ▸ 锁定 · 已选两个矩形

对应 AI-MENUOBJECT-024。弹出起点 (456, 197.33)，外框 214.67 × 74。

| 中文 | 英文对照 | 左、上、宽、高 | 状态 | 快捷键提示 | 清单 ID |
|---|---|---|---|---|---|
| 所选对象 | Selection | 2, 2, 210.67, 23.33 | 可用 | Ctrl+2 | `ai:menu/lock` |
| 上方所有图稿 (A) | All Artwork Above | 2, 25.33, 210.67, 23.33 | 可用 | — | `ai:menu/Selection Hat 5` |
| 其它图层 (O) | Other Layers | 2, 48.67, 210.67, 23.33 | 可用 | — | `ai:menu/Selection Hat 7` |

## 对象 ▸ 隐藏 · 已选两个矩形

对应 AI-MENUOBJECT-025。弹出起点 (456, 244)，外框 214.67 × 74。

| 中文 | 英文对照 | 左、上、宽、高 | 状态 | 快捷键提示 | 清单 ID |
|---|---|---|---|---|---|
| 所选对象 | Selection | 2, 2, 210.67, 23.33 | 可用 | Ctrl+3 | `ai:menu/hide` |
| 上方所有图稿 (A) | All Artwork Above | 2, 25.33, 210.67, 23.33 | 可用 | — | `ai:menu/Selection Hat 4` |
| 其它图层 (O) | Other Layers | 2, 48.67, 210.67, 23.33 | 可用 | — | `ai:menu/Selection Hat 6` |

## 对象 ▸ 剪切蒙版 · 已选两个矩形

对应 AI-MENUOBJECT-026。弹出起点 (456, 894.67)，外框 214 × 74。

| 中文 | 英文对照 | 左、上、宽、高 | 状态 | 快捷键提示 | 清单 ID |
|---|---|---|---|---|---|
| 建立 (M) | Make | 2, 2, 210, 23.33 | 可用 | Ctrl+7 | `ai:menu/makeMask` |
| 释放 (R) | Release | 2, 25.33, 210, 23.33 | 灰显 | Alt+Ctrl+7 | `ai:menu/releaseMask` |
| 编辑蒙版 (E) | Edit Mask | 2, 48.67, 210, 23.33 | 灰显 | — | `ai:menu/editMask` |

## 对象 ▸ 复合路径 · 已选两个矩形

对应 AI-MENUOBJECT-027。弹出起点 (456, 918)，外框 233.33 × 50.67。

| 中文 | 英文对照 | 左、上、宽、高 | 状态 | 快捷键提示 | 清单 ID |
|---|---|---|---|---|---|
| 建立 (M) | Make | 2, 2, 229.33, 23.33 | 可用 | Ctrl+8 | `ai:menu/compoundPath` |
| 释放 (R) | Release | 2, 25.33, 229.33, 23.33 | 灰显 | Alt+Shift+Ctrl+8 | `ai:menu/noCompoundPath` |

## 对象 ▸ 收集以导出 · 已选两个矩形

对应 AI-MENUOBJECT-028。弹出起点 (456, 995.33)，外框 181.33 × 50.67。

| 中文 | 英文对照 | 左、上、宽、高 | 状态 | 快捷键提示 | 清单 ID |
|---|---|---|---|---|---|
| 作为单个资源 (S) | As Single Asset | 2, 2, 177.33, 23.33 | 可用 | — | `ai:menu/#393` |
| 作为多个资源 (M) | As Multiple Assets | 2, 25.33, 177.33, 23.33 | 可用 | — | `ai:menu/#394` |
