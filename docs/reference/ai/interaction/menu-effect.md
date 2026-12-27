# 效果菜单（Effect）

Illustrator 2026 30.1.0（136R） · Windows 11 专业版 26200 x64 · 简体中文 · 3840 × 2160，150% · 2026-12-27

20 条实测，涉及 19 / 19 个菜单节点。已展开清单内本分支的全部菜单层级。本页记录展开和各行状态，未逐项执行菜单命令。

有两组同名风格化，Illustrator 组含 6 项，Photoshop 组只含照亮边缘。SVG 滤镜的两个静态命令下另有文档滤镜行。具体效果窗口另见[效果索引](effects-index.md)。

## 实测条件

本地未保存的 1200 × 720 pt RGB 文档，画布 47.06%。测试层上有矩形、嵌套组和锁定或隐藏的路径。两矩形分别为红色 160 × 100 pt 和蓝色 100 × 140 pt，均无描边。

坐标和尺寸均为系统缩放 100% 的 px，由实测物理像素除以 1.5，保留至多两位小数。矩形为左、上、宽、高。各行矩形相对弹出菜单左上角。菜单起点和顶级点击坐标相对最大化主窗口左上角。画布缩放不影响界面读数。

- 系统菜单字体 Microsoft YaHei UI，Windows 在 144 dpi 下返回高度 18 物理 px，折合 12 px，字重 400。底色 #F9F9F9，主字 #000000，灰字 #9F9F9F，分隔线 #D7D7D7，外边 #E5E5E5。
- 每个窗口按弹出时的宽高记录。没有面板式拉宽或折叠把手。指针移到父行右边缘内 12 px，等待子菜单，再按 Esc 逐层退回。
- 中文来自本机界面。英文为对照译名，未切换语言实测。括号内字母是菜单访问键。表中的快捷键只读自实机菜单，未在本轮按键。† 表示这台电脑上被别的程序占用，没有真按过。
- [同名 JSON](menu-effect.json) 按截图保存每行可见内容范围、控件矩形及状态。清单仅用于关联 ID。子菜单名、分隔线和动态库项目没有独立 ID，展开入口下的命令按行列出。

## 复测

| 编号 | 起始状态 | 操作 | 结果 | 本机截图 |
|---|---|---|---|---|
| AI-MENUEFFECT-001 | 未选图稿 | 单击菜单栏 效果 (384, 16.67) | 外框 304 × 609.33。共 25 行，灰显 4 行。 | menu-effect.png |
| AI-MENUEFFECT-002 | 未选图稿，效果 已打开 | 在父菜单内移到 3D 和材质 (290, 121.33)，悬停约 0.56 秒后检查 | 外框 157.33 × 144。共 6 行，灰显 0 行。 | menu-effect-01.png |
| AI-MENUEFFECT-003 | 未选图稿，效果 ▸ 3D 和材质 已打开 | 在父菜单内移到 3D（经典） (143.33, 130)，悬停约 0.56 秒后检查 | 外框 220 × 74。共 3 行，灰显 0 行。 | menu-effect-01-01.png |
| AI-MENUEFFECT-004 | 未选图稿，效果 已打开 | 在父菜单内移到 SVG 滤镜 (290, 144.67)，悬停约 0.56 秒后检查 | 外框 192 × 478。共 20 行，灰显 0 行。 | menu-effect-02.png |
| AI-MENUEFFECT-005 | 未选图稿，效果 已打开 | 在父菜单内移到 变形 (290, 168)，悬停约 0.56 秒后检查 | 外框 150 × 354。共 15 行，灰显 0 行。 | menu-effect-03.png |
| AI-MENUEFFECT-006 | 未选图稿，效果 已打开 | 在父菜单内移到 扭曲和变换 (290, 191.33)，悬停约 0.56 秒后检查 | 外框 172.67 × 167.33。共 7 行，灰显 0 行。 | menu-effect-04.png |
| AI-MENUEFFECT-007 | 未选图稿，效果 已打开 | 在父菜单内移到 路径 (290, 261.33)，悬停约 0.56 秒后检查 | 外框 167.33 × 74。共 3 行，灰显 0 行。 | menu-effect-05.png |
| AI-MENUEFFECT-008 | 未选图稿，效果 已打开 | 在父菜单内移到 路径查找器 (290, 284.67)，悬停约 0.56 秒后检查 | 外框 176.67 × 307.33。共 13 行，灰显 0 行。 | menu-effect-06.png |
| AI-MENUEFFECT-009 | 未选图稿，效果 已打开 | 在父菜单内移到 转换为形状 (290, 308)，悬停约 0.56 秒后检查 | 外框 162.67 × 74。共 3 行，灰显 0 行。 | menu-effect-07.png |
| AI-MENUEFFECT-010 | 未选图稿，效果 已打开 | 在父菜单内移到 风格化 (290, 331.33)，悬停约 0.56 秒后检查 | 外框 151.33 × 144。共 6 行，灰显 0 行。 | menu-effect-08.png |
| AI-MENUEFFECT-011 | 未选图稿，效果 已打开 | 在父菜单内移到 像素化 (290, 408.67)，悬停约 0.56 秒后检查 | 外框 145.33 × 97.33。共 4 行，灰显 0 行。 | menu-effect-09.png |
| AI-MENUEFFECT-012 | 未选图稿，效果 已打开 | 在父菜单内移到 扭曲 (290, 432)，悬停约 0.56 秒后检查 | 外框 145.33 × 74。共 3 行，灰显 0 行。 | menu-effect-10.png |
| AI-MENUEFFECT-013 | 未选图稿，效果 已打开 | 在父菜单内移到 模糊 (290, 455.33)，悬停约 0.56 秒后检查 | 外框 145.33 × 74。共 3 行，灰显 0 行。 | menu-effect-11.png |
| AI-MENUEFFECT-014 | 未选图稿，效果 已打开 | 在父菜单内移到 画笔描边 (290, 478.67)，悬停约 0.56 秒后检查 | 外框 157.33 × 190.67。共 8 行，灰显 0 行。 | menu-effect-12.png |
| AI-MENUEFFECT-015 | 未选图稿，效果 已打开 | 在父菜单内移到 素描 (290, 502)，悬停约 0.56 秒后检查 | 外框 157.33 × 330.67。共 14 行，灰显 0 行。 | menu-effect-13.png |
| AI-MENUEFFECT-016 | 未选图稿，效果 已打开 | 在父菜单内移到 纹理 (290, 525.33)，悬停约 0.56 秒后检查 | 外框 157.33 × 144。共 6 行，灰显 0 行。 | menu-effect-14.png |
| AI-MENUEFFECT-017 | 未选图稿，效果 已打开 | 在父菜单内移到 艺术效果 (290, 548.67)，悬停约 0.56 秒后检查 | 外框 145.33 × 354。共 15 行，灰显 0 行。 | menu-effect-15.png |
| AI-MENUEFFECT-018 | 未选图稿，效果 已打开 | 在父菜单内移到 视频 (290, 572)，悬停约 0.56 秒后检查 | 外框 148 × 50.67。共 2 行，灰显 0 行。 | menu-effect-16.png |
| AI-MENUEFFECT-019 | 未选图稿，效果 已打开 | 在父菜单内移到 风格化 (290, 595.33)，悬停约 0.56 秒后检查 | 外框 145.33 × 27.33。共 1 行，灰显 0 行。 | menu-effect-17.png |
| AI-MENUEFFECT-020 | 已选两个矩形 | 单击菜单栏 效果 (384, 16.67) | 外框 304 × 609.33。共 25 行，灰显 4 行。勾选、灰显和名称均未见变化。 | menu-effect-ab.png |

## 效果 · 未选图稿

对应 AI-MENUEFFECT-001。弹出起点 (358, 26.67)，外框 304 × 609.33。

| 中文 | 英文对照 | 左、上、宽、高 | 状态 | 快捷键提示 | 清单 ID |
|---|---|---|---|---|---|
| 应用上一个效果 | Apply Last Effect | 2, 2, 300, 23.33 | 灰显 | Shift+Ctrl+E | `ai:menu/Adobe Apply Last Effect` |
| 上一个效果 | Last Effect | 2, 25.33, 300, 23.33 | 灰显 | Alt+Shift+Ctrl+E | `ai:menu/Adobe Last Effect` |
| 分隔线 | — | 2, 48.67, 300, 7.33 | — | — | — |
| 文档栅格效果设置... (E) | Document Raster Effects Settings... | 2, 56, 300, 23.33 | 可用 | — | `ai:menu/Live Rasterize Effect Setting` |
| 分隔线 | — | 2, 79.33, 300, 7.33 | — | — | — |
| Illustrator 效果 | Illustrator Effects | 2, 86.67, 300, 23.33 | 灰显 | — | `ai:menu/#-2147483614` |
| 3D 和材质 (3) | 3D and Materials | 2, 110, 300, 23.33 | 可用、子菜单 | — | — |
| SVG 滤镜 (G) | SVG Filters | 2, 133.33, 300, 23.33 | 可用、子菜单 | — | — |
| 变形 (W) | Warp | 2, 156.67, 300, 23.33 | 可用、子菜单 | — | — |
| 扭曲和变换 (D) | Distort & Transform | 2, 180, 300, 23.33 | 可用、子菜单 | — | — |
| 栅格化... (R) | Rasterize... | 2, 203.33, 300, 23.33 | 可用 | — | `ai:menu/Live Rasterize` |
| 裁剪标记 (O) | Crop Marks | 2, 226.67, 300, 23.33 | 可用 | — | `ai:menu/Live Trim Marks` |
| 路径 (P) | Path | 2, 250, 300, 23.33 | 可用、子菜单 | — | — |
| 路径查找器 (F) | Pathfinder | 2, 273.33, 300, 23.33 | 可用、子菜单 | — | — |
| 转换为形状 (V) | Convert to Shape | 2, 296.67, 300, 23.33 | 可用、子菜单 | — | — |
| 风格化 (S) | Stylize | 2, 320, 300, 23.33 | 可用、子菜单 | — | — |
| 分隔线 | — | 2, 343.33, 300, 7.33 | — | — | — |
| Photoshop 效果 | Photoshop Effects | 2, 350.67, 300, 23.33 | 灰显 | — | `ai:menu/#-2147483626` |
| 效果画廊... | Effect Gallery... | 2, 374, 300, 23.33 | 可用 | — | `ai:menu/Live PSAdapter_plugin_GEfc` |
| 像素化 | Pixelate | 2, 397.33, 300, 23.33 | 可用、子菜单 | — | — |
| 扭曲 | Distort | 2, 420.67, 300, 23.33 | 可用、子菜单 | — | — |
| 模糊 | Blur | 2, 444, 300, 23.33 | 可用、子菜单 | — | — |
| 画笔描边 | Brush Strokes | 2, 467.33, 300, 23.33 | 可用、子菜单 | — | — |
| 素描 | Sketch | 2, 490.67, 300, 23.33 | 可用、子菜单 | — | — |
| 纹理 | Texture | 2, 514, 300, 23.33 | 可用、子菜单 | — | — |
| 艺术效果 | Artistic | 2, 537.33, 300, 23.33 | 可用、子菜单 | — | — |
| 视频 | Video | 2, 560.67, 300, 23.33 | 可用、子菜单 | — | — |
| 风格化 | Stylize | 2, 584, 300, 23.33 | 可用、子菜单 | — | — |

## 效果 ▸ 3D 和材质 · 未选图稿

对应 AI-MENUEFFECT-002。弹出起点 (658, 134.67)，外框 157.33 × 144。

| 中文 | 英文对照 | 左、上、宽、高 | 状态 | 快捷键提示 | 清单 ID |
|---|---|---|---|---|---|
| 凸出和斜角... | Extrude & Bevel... | 2, 2, 153.33, 23.33 | 可用 | — | `ai:menu/Live Adobe Geometry3D Extrude` |
| 绕转... | Revolve... | 2, 25.33, 153.33, 23.33 | 可用 | — | `ai:menu/Live Adobe Geometry3D Revolve` |
| 膨胀... | Inflate... | 2, 48.67, 153.33, 23.33 | 可用 | — | `ai:menu/Live Adobe Geometry3D Inflate` |
| 旋转... | Rotate... | 2, 72, 153.33, 23.33 | 可用 | — | `ai:menu/Live Adobe Geometry3D Rotate` |
| 材质... | Materials... | 2, 95.33, 153.33, 23.33 | 可用 | — | `ai:menu/Live Adobe Geometry3D Materials` |
| 3D（经典） | 3D (Classic) | 2, 118.67, 153.33, 23.33 | 可用、子菜单 | — | — |

## 效果 ▸ 3D 和材质 ▸ 3D（经典） · 未选图稿

对应 AI-MENUEFFECT-003。弹出起点 (811.33, 251.33)，外框 220 × 74。

| 中文 | 英文对照 | 左、上、宽、高 | 状态 | 快捷键提示 | 清单 ID |
|---|---|---|---|---|---|
| 凸出和斜角（经典）... (E) | Extrude & Bevel (Classic)... | 2, 2, 216, 23.33 | 可用 | — | `ai:menu/Live 3DExtrude` |
| 绕转（经典）... (R) | Revolve (Classic)... | 2, 25.33, 216, 23.33 | 可用 | — | `ai:menu/Live 3DRevolve` |
| 旋转（经典）... (O) | Rotate (Classic)... | 2, 48.67, 216, 23.33 | 可用 | — | `ai:menu/Live 3DRotate` |

## 效果 ▸ SVG 滤镜 · 未选图稿

对应 AI-MENUEFFECT-004。弹出起点 (658, 158)，外框 192 × 478。

| 中文 | 英文对照 | 左、上、宽、高 | 状态 | 快捷键提示 | 清单 ID |
|---|---|---|---|---|---|
| 应用 SVG 滤镜... (A) | Apply SVG Filter... | 2, 2, 188, 23.33 | 可用 | — | `ai:menu/Live SVG Filters` |
| 导入 SVG 滤镜... (I) | Import SVG Filter... | 2, 25.33, 188, 23.33 | 可用 | — | `ai:menu/SVG Filter Import` |
| 分隔线 | — | 2, 48.67, 188, 7.33 | — | — | — |
| 文档滤镜 1 | Document filter 1 | 2, 56, 188, 23.33 | 可用 | — | — |
| 文档滤镜 2 | Document filter 2 | 2, 79.33, 188, 23.33 | 可用 | — | — |
| 文档滤镜 3 | Document filter 3 | 2, 102.67, 188, 23.33 | 可用 | — | — |
| 文档滤镜 4 | Document filter 4 | 2, 126, 188, 23.33 | 可用 | — | — |
| 文档滤镜 5 | Document filter 5 | 2, 149.33, 188, 23.33 | 可用 | — | — |
| 文档滤镜 6 | Document filter 6 | 2, 172.67, 188, 23.33 | 可用 | — | — |
| 文档滤镜 7 | Document filter 7 | 2, 196, 188, 23.33 | 可用 | — | — |
| 文档滤镜 8 | Document filter 8 | 2, 219.33, 188, 23.33 | 可用 | — | — |
| 文档滤镜 9 | Document filter 9 | 2, 242.67, 188, 23.33 | 可用 | — | — |
| 文档滤镜 10 | Document filter 10 | 2, 266, 188, 23.33 | 可用 | — | — |
| 文档滤镜 11 | Document filter 11 | 2, 289.33, 188, 23.33 | 可用 | — | — |
| 文档滤镜 12 | Document filter 12 | 2, 312.67, 188, 23.33 | 可用 | — | — |
| 文档滤镜 13 | Document filter 13 | 2, 336, 188, 23.33 | 可用 | — | — |
| 文档滤镜 14 | Document filter 14 | 2, 359.33, 188, 23.33 | 可用 | — | — |
| 文档滤镜 15 | Document filter 15 | 2, 382.67, 188, 23.33 | 可用 | — | — |
| 文档滤镜 16 | Document filter 16 | 2, 406, 188, 23.33 | 可用 | — | — |
| 文档滤镜 17 | Document filter 17 | 2, 429.33, 188, 23.33 | 可用 | — | — |
| 文档滤镜 18 | Document filter 18 | 2, 452.67, 188, 23.33 | 可用 | — | — |

## 效果 ▸ 变形 · 未选图稿

对应 AI-MENUEFFECT-005。弹出起点 (658, 181.33)，外框 150 × 354。

| 中文 | 英文对照 | 左、上、宽、高 | 状态 | 快捷键提示 | 清单 ID |
|---|---|---|---|---|---|
| 弧形... (A) | Arc... | 2, 2, 146, 23.33 | 可用 | — | `ai:menu/Live Deform Arc` |
| 下弧形... (L) | Arc Lower... | 2, 25.33, 146, 23.33 | 可用 | — | `ai:menu/Live Deform Arc Lower` |
| 上弧形... (U) | Arc Upper... | 2, 48.67, 146, 23.33 | 可用 | — | `ai:menu/Live Deform Arc Upper` |
| 拱形... (H) | Arch... | 2, 72, 146, 23.33 | 可用 | — | `ai:menu/Live Deform Arch` |
| 凸出... (B) | Bulge... | 2, 95.33, 146, 23.33 | 可用 | — | `ai:menu/Live Deform Bulge` |
| 凹壳... (O) | Shell Lower... | 2, 118.67, 146, 23.33 | 可用 | — | `ai:menu/Live Deform Shell Lower` |
| 凸壳... (P) | Shell Upper... | 2, 142, 146, 23.33 | 可用 | — | `ai:menu/Live Deform Shell Upper` |
| 旗形... (G) | Flag... | 2, 165.33, 146, 23.33 | 可用 | — | `ai:menu/Live Deform Flag` |
| 波形... (W) | Wave... | 2, 188.67, 146, 23.33 | 可用 | — | `ai:menu/Live Deform Wave` |
| 鱼形... (F) | Fish... | 2, 212, 146, 23.33 | 可用 | — | `ai:menu/Live Deform Fish` |
| 上升... (R) | Rise... | 2, 235.33, 146, 23.33 | 可用 | — | `ai:menu/Live Deform Rise` |
| 鱼眼... (Y) | Fisheye... | 2, 258.67, 146, 23.33 | 可用 | — | `ai:menu/Live Deform Fisheye` |
| 膨胀... (I) | Inflate... | 2, 282, 146, 23.33 | 可用 | — | `ai:menu/Live Deform Inflate` |
| 挤压... (S) | Squeeze... | 2, 305.33, 146, 23.33 | 可用 | — | `ai:menu/Live Deform Squeeze` |
| 扭转... (T) | Twist... | 2, 328.67, 146, 23.33 | 可用 | — | `ai:menu/Live Deform Twist` |

## 效果 ▸ 扭曲和变换 · 未选图稿

对应 AI-MENUEFFECT-006。弹出起点 (658, 204.67)，外框 172.67 × 167.33。

| 中文 | 英文对照 | 左、上、宽、高 | 状态 | 快捷键提示 | 清单 ID |
|---|---|---|---|---|---|
| 变换... (T) | Transform... | 2, 2, 168.67, 23.33 | 可用 | — | `ai:menu/Live Transform` |
| 扭拧... (K) | Tweak... | 2, 25.33, 168.67, 23.33 | 可用 | — | `ai:menu/Live Scribble and Tweak` |
| 扭转... (W) | Twist... | 2, 48.67, 168.67, 23.33 | 可用 | — | `ai:menu/Live Twist` |
| 收缩和膨胀... (P) | Pucker & Bloat... | 2, 72, 168.67, 23.33 | 可用 | — | `ai:menu/Live Pucker & Bloat` |
| 波纹效果... (Z) | Zig Zag... | 2, 95.33, 168.67, 23.33 | 可用 | — | `ai:menu/Live Zig Zag` |
| 粗糙化... (R) | Roughen... | 2, 118.67, 168.67, 23.33 | 可用 | — | `ai:menu/Live Roughen` |
| 自由扭曲... (F) | Free Distort... | 2, 142, 168.67, 23.33 | 可用 | — | `ai:menu/Live Free Distort` |

## 效果 ▸ 路径 · 未选图稿

对应 AI-MENUEFFECT-007。弹出起点 (658, 274.67)，外框 167.33 × 74。

| 中文 | 英文对照 | 左、上、宽、高 | 状态 | 快捷键提示 | 清单 ID |
|---|---|---|---|---|---|
| 偏移路径... (P) | Offset Path... | 2, 2, 163.33, 23.33 | 可用 | — | `ai:menu/Live Offset Path` |
| 轮廓化对象 (O) | Outline Object | 2, 25.33, 163.33, 23.33 | 可用 | — | `ai:menu/Live Outline Object` |
| 轮廓化描边 (S) | Outline Stroke | 2, 48.67, 163.33, 23.33 | 可用 | — | `ai:menu/Live Outline Stroke` |

## 效果 ▸ 路径查找器 · 未选图稿

对应 AI-MENUEFFECT-008。弹出起点 (658, 298)，外框 176.67 × 307.33。

| 中文 | 英文对照 | 左、上、宽、高 | 状态 | 快捷键提示 | 清单 ID |
|---|---|---|---|---|---|
| 相加 (A) | Add | 2, 2, 172.67, 23.33 | 可用 | — | `ai:menu/Live Pathfinder Add` |
| 交集 (I) | Intersect | 2, 25.33, 172.67, 23.33 | 可用 | — | `ai:menu/Live Pathfinder Intersect` |
| 差集 (E) | Exclude | 2, 48.67, 172.67, 23.33 | 可用 | — | `ai:menu/Live Pathfinder Exclude` |
| 相减 (U) | Subtract | 2, 72, 172.67, 23.33 | 可用 | — | `ai:menu/Live Pathfinder Subtract` |
| 减去后方对象 (B) | Minus Back | 2, 95.33, 172.67, 23.33 | 可用 | — | `ai:menu/Live Pathfinder Minus Back` |
| 分割 (D) | Divide | 2, 118.67, 172.67, 23.33 | 可用 | — | `ai:menu/Live Pathfinder Divide` |
| 修边 (T) | Trim | 2, 142, 172.67, 23.33 | 可用 | — | `ai:menu/Live Pathfinder Trim` |
| 合并 (M) | Merge | 2, 165.33, 172.67, 23.33 | 可用 | — | `ai:menu/Live Pathfinder Merge` |
| 裁剪 (C) | Crop | 2, 188.67, 172.67, 23.33 | 可用 | — | `ai:menu/Live Pathfinder Crop` |
| 轮廓 (O) | Outline | 2, 212, 172.67, 23.33 | 可用 | — | `ai:menu/Live Pathfinder Outline` |
| 实色混合 (H) | Hard Mix | 2, 235.33, 172.67, 23.33 | 可用 | — | `ai:menu/Live Pathfinder Hard Mix` |
| 透明混合... (S) | Soft Mix... | 2, 258.67, 172.67, 23.33 | 可用 | — | `ai:menu/Live Pathfinder Soft Mix` |
| 陷印... (P) | Trap... | 2, 282, 172.67, 23.33 | 可用 | — | `ai:menu/Live Pathfinder Trap` |

## 效果 ▸ 转换为形状 · 未选图稿

对应 AI-MENUEFFECT-009。弹出起点 (658, 321.33)，外框 162.67 × 74。

| 中文 | 英文对照 | 左、上、宽、高 | 状态 | 快捷键提示 | 清单 ID |
|---|---|---|---|---|---|
| 矩形... (R) | Rectangle... | 2, 2, 158.67, 23.33 | 可用 | — | `ai:menu/Live Rectangle` |
| 圆角矩形... (D) | Rounded Rectangle... | 2, 25.33, 158.67, 23.33 | 可用 | — | `ai:menu/Live Rounded Rectangle` |
| 椭圆... (E) | Ellipse... | 2, 48.67, 158.67, 23.33 | 可用 | — | `ai:menu/Live Ellipse` |

## 效果 ▸ 风格化 · 未选图稿

对应 AI-MENUEFFECT-010。弹出起点 (658, 344.67)，外框 151.33 × 144。

| 中文 | 英文对照 | 左、上、宽、高 | 状态 | 快捷键提示 | 清单 ID |
|---|---|---|---|---|---|
| 内发光... (I) | Inner Glow... | 2, 2, 147.33, 23.33 | 可用 | — | `ai:menu/Live Inner Glow` |
| 圆角... (R) | Round Corners... | 2, 25.33, 147.33, 23.33 | 可用 | — | `ai:menu/Live Adobe Round Corners` |
| 外发光... (O) | Outer Glow... | 2, 48.67, 147.33, 23.33 | 可用 | — | `ai:menu/Live Outer Glow` |
| 投影... (D) | Drop Shadow... | 2, 72, 147.33, 23.33 | 可用 | — | `ai:menu/Live Adobe Drop Shadow` |
| 涂抹... (B) | Scribble... | 2, 95.33, 147.33, 23.33 | 可用 | — | `ai:menu/Live Scribble Fill` |
| 羽化... (F) | Feather... | 2, 118.67, 147.33, 23.33 | 可用 | — | `ai:menu/Live Feather` |

## 效果 ▸ 像素化 · 未选图稿

对应 AI-MENUEFFECT-011。弹出起点 (658, 422)，外框 145.33 × 97.33。

| 中文 | 英文对照 | 左、上、宽、高 | 状态 | 快捷键提示 | 清单 ID |
|---|---|---|---|---|---|
| 彩色半调... | Color Halftone... | 2, 2, 141.33, 23.33 | 可用 | — | `ai:menu/Live PSAdapter_plugin_ClrH` |
| 晶格化... | Crystallize... | 2, 25.33, 141.33, 23.33 | 可用 | — | `ai:menu/Live PSAdapter_plugin_Crst` |
| 点状化... | Pointillize... | 2, 48.67, 141.33, 23.33 | 可用 | — | `ai:menu/Live PSAdapter_plugin_Pntl` |
| 铜版雕刻... | Mezzotint... | 2, 72, 141.33, 23.33 | 可用 | — | `ai:menu/Live PSAdapter_plugin_Mztn` |

## 效果 ▸ 扭曲 · 未选图稿

对应 AI-MENUEFFECT-012。弹出起点 (658, 445.33)，外框 145.33 × 74。

| 中文 | 英文对照 | 左、上、宽、高 | 状态 | 快捷键提示 | 清单 ID |
|---|---|---|---|---|---|
| 扩散亮光... | Diffuse Glow... | 2, 2, 141.33, 23.33 | 可用 | — | `ai:menu/Live PSAdapter_plugin_DfsG` |
| 海洋波纹... | Ocean Ripple... | 2, 25.33, 141.33, 23.33 | 可用 | — | `ai:menu/Live PSAdapter_plugin_OcnR` |
| 玻璃... | Glass... | 2, 48.67, 141.33, 23.33 | 可用 | — | `ai:menu/Live PSAdapter_plugin_Gls ` |

## 效果 ▸ 模糊 · 未选图稿

对应 AI-MENUEFFECT-013。弹出起点 (658, 468.67)，外框 145.33 × 74。

| 中文 | 英文对照 | 左、上、宽、高 | 状态 | 快捷键提示 | 清单 ID |
|---|---|---|---|---|---|
| 径向模糊... | Radial Blur... | 2, 2, 141.33, 23.33 | 可用 | — | `ai:menu/Live PSAdapter_plugin_RdlB` |
| 特殊模糊... | Smart Blur... | 2, 25.33, 141.33, 23.33 | 可用 | — | `ai:menu/Live PSAdapter_plugin_SmrB` |
| 高斯模糊... | Gaussian Blur... | 2, 48.67, 141.33, 23.33 | 可用 | — | `ai:menu/Live Adobe PSL Gaussian Blur` |

## 效果 ▸ 画笔描边 · 未选图稿

对应 AI-MENUEFFECT-014。弹出起点 (658, 492)，外框 157.33 × 190.67。

| 中文 | 英文对照 | 左、上、宽、高 | 状态 | 快捷键提示 | 清单 ID |
|---|---|---|---|---|---|
| 喷溅... | Spatter... | 2, 2, 153.33, 23.33 | 可用 | — | `ai:menu/Live PSAdapter_plugin_Spt ` |
| 喷色描边... | Sprayed Strokes... | 2, 25.33, 153.33, 23.33 | 可用 | — | `ai:menu/Live PSAdapter_plugin_SprS` |
| 墨水轮廓... | Ink Outlines... | 2, 48.67, 153.33, 23.33 | 可用 | — | `ai:menu/Live PSAdapter_plugin_InkO` |
| 强化的边缘... | Accented Edges... | 2, 72, 153.33, 23.33 | 可用 | — | `ai:menu/Live PSAdapter_plugin_AccE` |
| 成角的线条... | Angled Strokes... | 2, 95.33, 153.33, 23.33 | 可用 | — | `ai:menu/Live PSAdapter_plugin_AngS` |
| 深色线条... | Dark Strokes... | 2, 118.67, 153.33, 23.33 | 可用 | — | `ai:menu/Live PSAdapter_plugin_DrkS` |
| 烟灰墨... | Sumi-e... | 2, 142, 153.33, 23.33 | 可用 | — | `ai:menu/Live PSAdapter_plugin_Smie` |
| 阴影线... | Crosshatch... | 2, 165.33, 153.33, 23.33 | 可用 | — | `ai:menu/Live PSAdapter_plugin_Crsh` |

## 效果 ▸ 素描 · 未选图稿

对应 AI-MENUEFFECT-015。弹出起点 (658, 515.33)，外框 157.33 × 330.67。

| 中文 | 英文对照 | 左、上、宽、高 | 状态 | 快捷键提示 | 清单 ID |
|---|---|---|---|---|---|
| 便条纸... | Note Paper... | 2, 2, 153.33, 23.33 | 可用 | — | `ai:menu/Live PSAdapter_plugin_NtPr` |
| 半调图案... | Halftone Pattern... | 2, 25.33, 153.33, 23.33 | 可用 | — | `ai:menu/Live PSAdapter_plugin_HlfS` |
| 图章... | Stamp... | 2, 48.67, 153.33, 23.33 | 可用 | — | `ai:menu/Live PSAdapter_plugin_Stmp` |
| 基底凸现... | Bas Relief... | 2, 72, 153.33, 23.33 | 可用 | — | `ai:menu/Live PSAdapter_plugin_BsRl` |
| 影印... | Photocopy... | 2, 95.33, 153.33, 23.33 | 可用 | — | `ai:menu/Live PSAdapter_plugin_Phtc` |
| 撕边... | Torn Edges... | 2, 118.67, 153.33, 23.33 | 可用 | — | `ai:menu/Live PSAdapter_plugin_TrnE` |
| 水彩画纸... | Water Paper... | 2, 142, 153.33, 23.33 | 可用 | — | `ai:menu/Live PSAdapter_plugin_WtrP` |
| 炭笔... | Charcoal... | 2, 165.33, 153.33, 23.33 | 可用 | — | `ai:menu/Live PSAdapter_plugin_Chrc` |
| 炭精笔... | Conté Crayon... | 2, 188.67, 153.33, 23.33 | 可用 | — | `ai:menu/Live PSAdapter_plugin_CntC` |
| 石膏效果... | Plaster... | 2, 212, 153.33, 23.33 | 可用 | — | `ai:menu/Live PSAdapter_plugin_Plst` |
| 粉笔和炭笔... | Chalk & Charcoal... | 2, 235.33, 153.33, 23.33 | 可用 | — | `ai:menu/Live PSAdapter_plugin_ChlC` |
| 绘图笔... | Graphic Pen... | 2, 258.67, 153.33, 23.33 | 可用 | — | `ai:menu/Live PSAdapter_plugin_GraP` |
| 网状... | Reticulation... | 2, 282, 153.33, 23.33 | 可用 | — | `ai:menu/Live PSAdapter_plugin_Rtcl` |
| 铬黄... | Chrome... | 2, 305.33, 153.33, 23.33 | 可用 | — | `ai:menu/Live PSAdapter_plugin_Chrm` |

## 效果 ▸ 纹理 · 未选图稿

对应 AI-MENUEFFECT-016。弹出起点 (658, 538.67)，外框 157.33 × 144。

| 中文 | 英文对照 | 左、上、宽、高 | 状态 | 快捷键提示 | 清单 ID |
|---|---|---|---|---|---|
| 拼缀图... | Patchwork... | 2, 2, 153.33, 23.33 | 可用 | — | `ai:menu/Live PSAdapter_plugin_Ptch` |
| 染色玻璃... | Stained Glass... | 2, 25.33, 153.33, 23.33 | 可用 | — | `ai:menu/Live PSAdapter_plugin_StnG` |
| 纹理化... | Texturizer... | 2, 48.67, 153.33, 23.33 | 可用 | — | `ai:menu/Live PSAdapter_plugin_Txtz` |
| 颗粒... | Grain... | 2, 72, 153.33, 23.33 | 可用 | — | `ai:menu/Live PSAdapter_plugin_Grn ` |
| 马赛克拼贴... | Mosaic Tiles... | 2, 95.33, 153.33, 23.33 | 可用 | — | `ai:menu/Live PSAdapter_plugin_MscT` |
| 龟裂缝... | Craquelure... | 2, 118.67, 153.33, 23.33 | 可用 | — | `ai:menu/Live PSAdapter_plugin_Crql` |

## 效果 ▸ 艺术效果 · 未选图稿

对应 AI-MENUEFFECT-017。弹出起点 (658, 562)，外框 145.33 × 354。

| 中文 | 英文对照 | 左、上、宽、高 | 状态 | 快捷键提示 | 清单 ID |
|---|---|---|---|---|---|
| 塑料包装... | Plastic Wrap... | 2, 2, 141.33, 23.33 | 可用 | — | `ai:menu/Live PSAdapter_plugin_PlsW` |
| 壁画... | Fresco... | 2, 25.33, 141.33, 23.33 | 可用 | — | `ai:menu/Live PSAdapter_plugin_Frsc` |
| 干画笔... | Dry Brush... | 2, 48.67, 141.33, 23.33 | 可用 | — | `ai:menu/Live PSAdapter_plugin_DryB` |
| 底纹效果... | Underpainting... | 2, 72, 141.33, 23.33 | 可用 | — | `ai:menu/Live PSAdapter_plugin_Undr` |
| 彩色铅笔... | Colored Pencil... | 2, 95.33, 141.33, 23.33 | 可用 | — | `ai:menu/Live PSAdapter_plugin_ClrP` |
| 木刻... | Cutout... | 2, 118.67, 141.33, 23.33 | 可用 | — | `ai:menu/Live PSAdapter_plugin_Ct  ` |
| 水彩... | Watercolor... | 2, 142, 141.33, 23.33 | 可用 | — | `ai:menu/Live PSAdapter_plugin_Wtrc` |
| 海报边缘... | Poster Edges... | 2, 165.33, 141.33, 23.33 | 可用 | — | `ai:menu/Live PSAdapter_plugin_PstE` |
| 海绵... | Sponge... | 2, 188.67, 141.33, 23.33 | 可用 | — | `ai:menu/Live PSAdapter_plugin_Spng` |
| 涂抹棒... | Smudge Stick... | 2, 212, 141.33, 23.33 | 可用 | — | `ai:menu/Live PSAdapter_plugin_SmdS` |
| 粗糙蜡笔... | Rough Pastels... | 2, 235.33, 141.33, 23.33 | 可用 | — | `ai:menu/Live PSAdapter_plugin_RghP` |
| 绘画涂抹... | Paint Daubs... | 2, 258.67, 141.33, 23.33 | 可用 | — | `ai:menu/Live PSAdapter_plugin_PntD` |
| 胶片颗粒... | Film Grain... | 2, 282, 141.33, 23.33 | 可用 | — | `ai:menu/Live PSAdapter_plugin_FlmG` |
| 调色刀... | Palette Knife... | 2, 305.33, 141.33, 23.33 | 可用 | — | `ai:menu/Live PSAdapter_plugin_PltK` |
| 霓虹灯光... | Neon Glow... | 2, 328.67, 141.33, 23.33 | 可用 | — | `ai:menu/Live PSAdapter_plugin_NGlw` |

## 效果 ▸ 视频 · 未选图稿

对应 AI-MENUEFFECT-018。弹出起点 (658, 585.33)，外框 148 × 50.67。

| 中文 | 英文对照 | 左、上、宽、高 | 状态 | 快捷键提示 | 清单 ID |
|---|---|---|---|---|---|
| NTSC 颜色 | NTSC Colors | 2, 2, 144, 23.33 | 可用 | — | `ai:menu/Live PSAdapter_plugin_NTSC` |
| 逐行... | De-Interlace... | 2, 25.33, 144, 23.33 | 可用 | — | `ai:menu/Live PSAdapter_plugin_Dntr` |

## 效果 ▸ 风格化 · 未选图稿

对应 AI-MENUEFFECT-019。弹出起点 (658, 608.67)，外框 145.33 × 27.33。

| 中文 | 英文对照 | 左、上、宽、高 | 状态 | 快捷键提示 | 清单 ID |
|---|---|---|---|---|---|
| 照亮边缘... | Glowing Edges... | 2, 2, 141.33, 23.33 | 可用 | — | `ai:menu/Live PSAdapter_plugin_GlwE` |

## 效果 · 已选两个矩形

对应 AI-MENUEFFECT-020。弹出起点 (358, 26.67)，外框 304 × 609.33。

| 中文 | 英文对照 | 左、上、宽、高 | 状态 | 快捷键提示 | 清单 ID |
|---|---|---|---|---|---|
| 应用上一个效果 | Apply Last Effect | 2, 2, 300, 23.33 | 灰显 | Shift+Ctrl+E | `ai:menu/Adobe Apply Last Effect` |
| 上一个效果 | Last Effect | 2, 25.33, 300, 23.33 | 灰显 | Alt+Shift+Ctrl+E | `ai:menu/Adobe Last Effect` |
| 分隔线 | — | 2, 48.67, 300, 7.33 | — | — | — |
| 文档栅格效果设置... (E) | Document Raster Effects Settings... | 2, 56, 300, 23.33 | 可用 | — | `ai:menu/Live Rasterize Effect Setting` |
| 分隔线 | — | 2, 79.33, 300, 7.33 | — | — | — |
| Illustrator 效果 | Illustrator Effects | 2, 86.67, 300, 23.33 | 灰显 | — | `ai:menu/#-2147483614` |
| 3D 和材质 (3) | 3D and Materials | 2, 110, 300, 23.33 | 可用、子菜单 | — | — |
| SVG 滤镜 (G) | SVG Filters | 2, 133.33, 300, 23.33 | 可用、子菜单 | — | — |
| 变形 (W) | Warp | 2, 156.67, 300, 23.33 | 可用、子菜单 | — | — |
| 扭曲和变换 (D) | Distort & Transform | 2, 180, 300, 23.33 | 可用、子菜单 | — | — |
| 栅格化... (R) | Rasterize... | 2, 203.33, 300, 23.33 | 可用 | — | `ai:menu/Live Rasterize` |
| 裁剪标记 (O) | Crop Marks | 2, 226.67, 300, 23.33 | 可用 | — | `ai:menu/Live Trim Marks` |
| 路径 (P) | Path | 2, 250, 300, 23.33 | 可用、子菜单 | — | — |
| 路径查找器 (F) | Pathfinder | 2, 273.33, 300, 23.33 | 可用、子菜单 | — | — |
| 转换为形状 (V) | Convert to Shape | 2, 296.67, 300, 23.33 | 可用、子菜单 | — | — |
| 风格化 (S) | Stylize | 2, 320, 300, 23.33 | 可用、子菜单 | — | — |
| 分隔线 | — | 2, 343.33, 300, 7.33 | — | — | — |
| Photoshop 效果 | Photoshop Effects | 2, 350.67, 300, 23.33 | 灰显 | — | `ai:menu/#-2147483626` |
| 效果画廊... | Effect Gallery... | 2, 374, 300, 23.33 | 可用 | — | `ai:menu/Live PSAdapter_plugin_GEfc` |
| 像素化 | Pixelate | 2, 397.33, 300, 23.33 | 可用、子菜单 | — | — |
| 扭曲 | Distort | 2, 420.67, 300, 23.33 | 可用、子菜单 | — | — |
| 模糊 | Blur | 2, 444, 300, 23.33 | 可用、子菜单 | — | — |
| 画笔描边 | Brush Strokes | 2, 467.33, 300, 23.33 | 可用、子菜单 | — | — |
| 素描 | Sketch | 2, 490.67, 300, 23.33 | 可用、子菜单 | — | — |
| 纹理 | Texture | 2, 514, 300, 23.33 | 可用、子菜单 | — | — |
| 艺术效果 | Artistic | 2, 537.33, 300, 23.33 | 可用、子菜单 | — | — |
| 视频 | Video | 2, 560.67, 300, 23.33 | 可用、子菜单 | — | — |
| 风格化 | Stylize | 2, 584, 300, 23.33 | 可用、子菜单 | — | — |
