# 效果菜单的 119 个入口（Effects）

Illustrator 2026 30.1.0（136R） · Windows 11 专业版 26200 x64 · 简体中文 · 3840 × 2160，150% · 2026-12-27

按效果清单顺序列出实机入口。索引只统计菜单去向，有关默认值、坐标、撤销和未测项见各页。所有截图仅在采集机保存。 [结构化数据](effects-index.json)

## 读表

- 首两行跟随最近使用的效果变名。这里以轮廓化对象为上一个效果，未弹出设置窗口。
- 上半部和下半部各有一组风格化。照亮边缘来自下半部，进入滤镜库。
- 同名的效果和对象命令保留不同的清单 ID。部分 ID 的尾部含空格，JSON 中保留原样。

| 序号 | 菜单路径 | 去向 | 实测编号 | 清单 ID |
|---|---|---|---|---|
| 1 | 效果 ▸ 应用上一个效果 | [无选项窗](effects-without-dialog.md) | AI-FXNOW-003、AI-FXNOW-004 | `ai:effect/Adobe Apply Last Effect`、`ai:menu/Adobe Apply Last Effect` |
| 2 | 效果 ▸ 上一个效果 | [无选项窗](effects-without-dialog.md) | AI-FXNOW-005、AI-FXNOW-006 | `ai:effect/Adobe Last Effect`、`ai:menu/Adobe Last Effect` |
| 3 | 效果 ▸ 文档栅格效果设置... | [选项窗](document-raster-effects-settings.md) | AI-RASTERSET-001、AI-RASTERSET-002 | `ai:effect/Live Rasterize Effect Setting`、`ai:menu/Live Rasterize Effect Setting` |
| 4 | 效果 ▸ 3D 和材质 ▸ 凸出和斜角... | [3D 和材质面板](3d-effects.md) | AI-FX3D-001、AI-FX3D-002 | `ai:effect/Live Adobe Geometry3D Extrude`、`ai:menu/Live Adobe Geometry3D Extrude` |
| 5 | 效果 ▸ 3D 和材质 ▸ 绕转... | [3D 和材质面板](3d-effects.md) | AI-FX3D-003、AI-FX3D-004 | `ai:effect/Live Adobe Geometry3D Revolve`、`ai:menu/Live Adobe Geometry3D Revolve` |
| 6 | 效果 ▸ 3D 和材质 ▸ 膨胀... | [3D 和材质面板](3d-effects.md) | AI-FX3D-005、AI-FX3D-006 | `ai:effect/Live Adobe Geometry3D Inflate`、`ai:menu/Live Adobe Geometry3D Inflate` |
| 7 | 效果 ▸ 3D 和材质 ▸ 旋转... | [3D 和材质面板](3d-effects.md) | AI-FX3D-007、AI-FX3D-008 | `ai:effect/Live Adobe Geometry3D Rotate`、`ai:menu/Live Adobe Geometry3D Rotate` |
| 8 | 效果 ▸ 3D 和材质 ▸ 材质... | [3D 和材质面板](3d-effects.md) | AI-FX3D-009、AI-FX3D-010 | `ai:effect/Live Adobe Geometry3D Materials`、`ai:menu/Live Adobe Geometry3D Materials` |
| 9 | 效果 ▸ 3D 和材质 ▸ 3D（经典） ▸ 凸出和斜角（经典）... | [选项窗](extrude-and-bevel-classic.md) | AI-EXTRUDE3D-001、AI-EXTRUDE3D-002、AI-EXTRUDE3D-003 | `ai:effect/Live 3DExtrude`、`ai:menu/Live 3DExtrude` |
| 10 | 效果 ▸ 3D 和材质 ▸ 3D（经典） ▸ 绕转（经典）... | [选项窗](revolve-classic.md) | AI-REVOLVE3D-001、AI-REVOLVE3D-002、AI-REVOLVE3D-003 | `ai:effect/Live 3DRevolve`、`ai:menu/Live 3DRevolve` |
| 11 | 效果 ▸ 3D 和材质 ▸ 3D（经典） ▸ 旋转（经典）... | [选项窗](rotate-classic.md) | AI-ROTATE3D-001、AI-ROTATE3D-002、AI-ROTATE3D-003 | `ai:effect/Live 3DRotate`、`ai:menu/Live 3DRotate` |
| 12 | 效果 ▸ SVG 滤镜 ▸ 应用 SVG 滤镜... | [选项窗](apply-svg-filter.md) | AI-FXSVG-001、AI-FXSVG-002 | `ai:effect/Live SVG Filters`、`ai:menu/Live SVG Filters` |
| 13 | 效果 ▸ SVG 滤镜 ▸ 导入 SVG 滤镜... | [本地文件选择器](import-svg-filter.md) | AI-IMPORTSVG-001、AI-IMPORTSVG-002 | `ai:effect/SVG Filter Import`、`ai:menu/SVG Filter Import` |
| 14 | 效果 ▸ 变形 ▸ 弧形... | [选项窗](warp-options.md) | AI-WARPOPT-001 | `ai:effect/Live Deform Arc`、`ai:menu/Live Deform Arc` |
| 15 | 效果 ▸ 变形 ▸ 下弧形... | [选项窗](warp-options.md) | AI-WARPOPT-002 | `ai:effect/Live Deform Arc Lower`、`ai:menu/Live Deform Arc Lower` |
| 16 | 效果 ▸ 变形 ▸ 上弧形... | [选项窗](warp-options.md) | AI-WARPOPT-003 | `ai:effect/Live Deform Arc Upper`、`ai:menu/Live Deform Arc Upper` |
| 17 | 效果 ▸ 变形 ▸ 拱形... | [选项窗](warp-options.md) | AI-WARPOPT-004 | `ai:effect/Live Deform Arch`、`ai:menu/Live Deform Arch` |
| 18 | 效果 ▸ 变形 ▸ 凸出... | [选项窗](warp-options.md) | AI-WARPOPT-005 | `ai:effect/Live Deform Bulge`、`ai:menu/Live Deform Bulge` |
| 19 | 效果 ▸ 变形 ▸ 凹壳... | [选项窗](warp-options.md) | AI-WARPOPT-006 | `ai:effect/Live Deform Shell Lower`、`ai:menu/Live Deform Shell Lower` |
| 20 | 效果 ▸ 变形 ▸ 凸壳... | [选项窗](warp-options.md) | AI-WARPOPT-007 | `ai:effect/Live Deform Shell Upper`、`ai:menu/Live Deform Shell Upper` |
| 21 | 效果 ▸ 变形 ▸ 旗形... | [选项窗](warp-options.md) | AI-WARPOPT-008 | `ai:effect/Live Deform Flag`、`ai:menu/Live Deform Flag` |
| 22 | 效果 ▸ 变形 ▸ 波形... | [选项窗](warp-options.md) | AI-WARPOPT-009 | `ai:effect/Live Deform Wave`、`ai:menu/Live Deform Wave` |
| 23 | 效果 ▸ 变形 ▸ 鱼形... | [选项窗](warp-options.md) | AI-WARPOPT-010 | `ai:effect/Live Deform Fish`、`ai:menu/Live Deform Fish` |
| 24 | 效果 ▸ 变形 ▸ 上升... | [选项窗](warp-options.md) | AI-WARPOPT-011 | `ai:effect/Live Deform Rise`、`ai:menu/Live Deform Rise` |
| 25 | 效果 ▸ 变形 ▸ 鱼眼... | [选项窗](warp-options.md) | AI-WARPOPT-012 | `ai:effect/Live Deform Fisheye`、`ai:menu/Live Deform Fisheye` |
| 26 | 效果 ▸ 变形 ▸ 膨胀... | [选项窗](warp-options.md) | AI-WARPOPT-013 | `ai:effect/Live Deform Inflate`、`ai:menu/Live Deform Inflate` |
| 27 | 效果 ▸ 变形 ▸ 挤压... | [选项窗](warp-options.md) | AI-WARPOPT-014 | `ai:effect/Live Deform Squeeze`、`ai:menu/Live Deform Squeeze` |
| 28 | 效果 ▸ 变形 ▸ 扭转... | [选项窗](warp-options.md) | AI-WARPOPT-015 | `ai:effect/Live Deform Twist`、`ai:menu/Live Deform Twist` |
| 29 | 效果 ▸ 扭曲和变换 ▸ 变换... | [选项窗](transform-effect.md) | AI-FXTRANSFORM-001、AI-FXTRANSFORM-002 | `ai:effect/Live Transform`、`ai:menu/Live Transform` |
| 30 | 效果 ▸ 扭曲和变换 ▸ 扭拧... | [选项窗](tweak-effect.md) | AI-FXTWEAK-001、AI-FXTWEAK-002 | `ai:effect/Live Scribble and Tweak`、`ai:menu/Live Scribble and Tweak` |
| 31 | 效果 ▸ 扭曲和变换 ▸ 扭转... | [选项窗](twist-effect.md) | AI-FXTWIST-001、AI-FXTWIST-002 | `ai:effect/Live Twist`、`ai:menu/Live Twist` |
| 32 | 效果 ▸ 扭曲和变换 ▸ 收缩和膨胀... | [选项窗](pucker-and-bloat.md) | AI-FXPUCKER-001、AI-FXPUCKER-002 | `ai:effect/Live Pucker & Bloat`、`ai:menu/Live Pucker & Bloat` |
| 33 | 效果 ▸ 扭曲和变换 ▸ 波纹效果... | [选项窗](zig-zag.md) | AI-FXZIGZAG-001、AI-FXZIGZAG-002 | `ai:effect/Live Zig Zag`、`ai:menu/Live Zig Zag` |
| 34 | 效果 ▸ 扭曲和变换 ▸ 粗糙化... | [选项窗](roughen-effect.md) | AI-FXROUGH-001、AI-FXROUGH-002 | `ai:effect/Live Roughen`、`ai:menu/Live Roughen` |
| 35 | 效果 ▸ 扭曲和变换 ▸ 自由扭曲... | [选项窗](free-distort.md) | AI-FXFREEDISTORT-001、AI-FXFREEDISTORT-002 | `ai:effect/Live Free Distort`、`ai:menu/Live Free Distort` |
| 36 | 效果 ▸ 路径 ▸ 偏移路径... | [选项窗](offset-path-effect.md) | AI-FXOFFSET-001、AI-FXOFFSET-002 | `ai:effect/Live Offset Path`、`ai:menu/Live Offset Path` |
| 37 | 效果 ▸ 路径 ▸ 轮廓化对象 | [无选项窗](effects-without-dialog.md) | AI-FXNOW-001、AI-FXNOW-002 | `ai:effect/Live Outline Object`、`ai:menu/Live Outline Object` |
| 38 | 效果 ▸ 路径 ▸ 轮廓化描边 | [无选项窗](effects-without-dialog.md) | AI-FXNOW-007、AI-FXNOW-008 | `ai:effect/Live Outline Stroke`、`ai:menu/Live Outline Stroke` |
| 39 | 效果 ▸ 路径查找器 ▸ 相加 | [无选项窗](effects-without-dialog.md) | AI-FXNOW-013、AI-FXNOW-014 | `ai:effect/Live Pathfinder Add`、`ai:menu/Live Pathfinder Add` |
| 40 | 效果 ▸ 路径查找器 ▸ 交集 | [无选项窗](effects-without-dialog.md) | AI-FXNOW-015、AI-FXNOW-016 | `ai:effect/Live Pathfinder Intersect`、`ai:menu/Live Pathfinder Intersect` |
| 41 | 效果 ▸ 路径查找器 ▸ 差集 | [无选项窗](effects-without-dialog.md) | AI-FXNOW-017、AI-FXNOW-018 | `ai:effect/Live Pathfinder Exclude`、`ai:menu/Live Pathfinder Exclude` |
| 42 | 效果 ▸ 路径查找器 ▸ 相减 | [无选项窗](effects-without-dialog.md) | AI-FXNOW-019、AI-FXNOW-020 | `ai:effect/Live Pathfinder Subtract`、`ai:menu/Live Pathfinder Subtract` |
| 43 | 效果 ▸ 路径查找器 ▸ 减去后方对象 | [无选项窗](effects-without-dialog.md) | AI-FXNOW-021、AI-FXNOW-022 | `ai:effect/Live Pathfinder Minus Back`、`ai:menu/Live Pathfinder Minus Back` |
| 44 | 效果 ▸ 路径查找器 ▸ 分割 | [无选项窗](effects-without-dialog.md) | AI-FXNOW-023、AI-FXNOW-024 | `ai:effect/Live Pathfinder Divide`、`ai:menu/Live Pathfinder Divide` |
| 45 | 效果 ▸ 路径查找器 ▸ 修边 | [无选项窗](effects-without-dialog.md) | AI-FXNOW-025、AI-FXNOW-026 | `ai:effect/Live Pathfinder Trim`、`ai:menu/Live Pathfinder Trim` |
| 46 | 效果 ▸ 路径查找器 ▸ 合并 | [无选项窗](effects-without-dialog.md) | AI-FXNOW-027、AI-FXNOW-028 | `ai:effect/Live Pathfinder Merge`、`ai:menu/Live Pathfinder Merge` |
| 47 | 效果 ▸ 路径查找器 ▸ 裁剪 | [无选项窗](effects-without-dialog.md) | AI-FXNOW-029、AI-FXNOW-030 | `ai:effect/Live Pathfinder Crop`、`ai:menu/Live Pathfinder Crop` |
| 48 | 效果 ▸ 路径查找器 ▸ 轮廓 | [无选项窗](effects-without-dialog.md) | AI-FXNOW-031、AI-FXNOW-032 | `ai:effect/Live Pathfinder Outline`、`ai:menu/Live Pathfinder Outline` |
| 49 | 效果 ▸ 路径查找器 ▸ 实色混合 | [无选项窗](effects-without-dialog.md) | AI-FXNOW-033、AI-FXNOW-034 | `ai:effect/Live Pathfinder Hard Mix`、`ai:menu/Live Pathfinder Hard Mix` |
| 50 | 效果 ▸ 路径查找器 ▸ 透明混合... | [选项窗](pathfinder-options.md) | AI-FXPATH-001、AI-FXPATH-002 | `ai:effect/Live Pathfinder Soft Mix`、`ai:menu/Live Pathfinder Soft Mix` |
| 51 | 效果 ▸ 路径查找器 ▸ 陷印... | [选项窗](pathfinder-options.md) | AI-FXPATH-003、AI-FXPATH-004 | `ai:effect/Live Pathfinder Trap`、`ai:menu/Live Pathfinder Trap` |
| 52 | 效果 ▸ 转换为形状 ▸ 矩形... | [选项窗](convert-to-shape.md) | AI-CONVERTSHAPE-001 | `ai:effect/Live Rectangle`、`ai:menu/Live Rectangle` |
| 53 | 效果 ▸ 转换为形状 ▸ 圆角矩形... | [选项窗](convert-to-shape.md) | AI-CONVERTSHAPE-002 | `ai:effect/Live Rounded Rectangle`、`ai:menu/Live Rounded Rectangle` |
| 54 | 效果 ▸ 转换为形状 ▸ 椭圆... | [选项窗](convert-to-shape.md) | AI-CONVERTSHAPE-003 | `ai:effect/Live Ellipse`、`ai:menu/Live Ellipse` |
| 55 | 效果 ▸ 风格化 ▸ 内发光... | [选项窗](inner-glow.md) | AI-FXINNER-001、AI-FXINNER-002 | `ai:effect/Live Inner Glow`、`ai:menu/Live Inner Glow` |
| 56 | 效果 ▸ 风格化 ▸ 圆角... | [选项窗](round-corners-effect.md) | AI-FXROUND-001、AI-FXROUND-002 | `ai:effect/Live Adobe Round Corners`、`ai:menu/Live Adobe Round Corners` |
| 57 | 效果 ▸ 风格化 ▸ 外发光... | [选项窗](outer-glow.md) | AI-FXOUTER-001、AI-FXOUTER-002 | `ai:effect/Live Outer Glow`、`ai:menu/Live Outer Glow` |
| 58 | 效果 ▸ 风格化 ▸ 投影... | [选项窗](drop-shadow.md) | AI-FXSHADOW-001、AI-FXSHADOW-002 | `ai:effect/Live Adobe Drop Shadow`、`ai:menu/Live Adobe Drop Shadow` |
| 59 | 效果 ▸ 风格化 ▸ 涂抹... | [选项窗](scribble-options.md) | AI-FXSCRIBBLE-001、AI-FXSCRIBBLE-002 | `ai:effect/Live Scribble Fill`、`ai:menu/Live Scribble Fill` |
| 60 | 效果 ▸ 风格化 ▸ 羽化... | [选项窗](feather-effect.md) | AI-FXFEATHER-001、AI-FXFEATHER-002 | `ai:effect/Live Feather`、`ai:menu/Live Feather` |
| 61 | 效果 ▸ 栅格化... | [选项窗](rasterize-effect.md) | AI-FXRASTER-001、AI-FXRASTER-002 | `ai:effect/Live Rasterize`、`ai:menu/Live Rasterize` |
| 62 | 效果 ▸ 裁剪标记 | [无选项窗](effects-without-dialog.md) | AI-FXNOW-009、AI-FXNOW-010 | `ai:effect/Live Trim Marks`、`ai:menu/Live Trim Marks` |
| 63 | 效果 ▸ 效果画廊... | [滤镜库](filter-gallery.md) | AI-GALLERY-001、AI-GALLERY-049、AI-GALLERY-050、AI-GALLERY-051 | `ai:effect/Live PSAdapter_plugin_GEfc`、`ai:menu/Live PSAdapter_plugin_GEfc` |
| 64 | 效果 ▸ 像素化 ▸ 彩色半调... | [选项窗](color-halftone.md) | AI-FXHALFTONE-001、AI-FXHALFTONE-002 | `ai:effect/Live PSAdapter_plugin_ClrH`、`ai:menu/Live PSAdapter_plugin_ClrH` |
| 65 | 效果 ▸ 像素化 ▸ 晶格化... | [选项窗](crystallize.md) | AI-FXCRYSTAL-001、AI-FXCRYSTAL-002 | `ai:effect/Live PSAdapter_plugin_Crst`、`ai:menu/Live PSAdapter_plugin_Crst` |
| 66 | 效果 ▸ 像素化 ▸ 点状化... | [选项窗](pointillize.md) | AI-FXPOINT-001、AI-FXPOINT-002 | `ai:effect/Live PSAdapter_plugin_Pntl`、`ai:menu/Live PSAdapter_plugin_Pntl` |
| 67 | 效果 ▸ 像素化 ▸ 铜版雕刻... | [选项窗](mezzotint.md) | AI-FXMEZZO-001、AI-FXMEZZO-002 | `ai:effect/Live PSAdapter_plugin_Mztn`、`ai:menu/Live PSAdapter_plugin_Mztn` |
| 68 | 效果 ▸ 扭曲 ▸ 扩散亮光... | [滤镜库](filter-gallery.md) | AI-GALLERY-002 | `ai:effect/Live PSAdapter_plugin_DfsG`、`ai:menu/Live PSAdapter_plugin_DfsG` |
| 69 | 效果 ▸ 扭曲 ▸ 海洋波纹... | [滤镜库](filter-gallery.md) | AI-GALLERY-003 | `ai:effect/Live PSAdapter_plugin_OcnR`、`ai:menu/Live PSAdapter_plugin_OcnR` |
| 70 | 效果 ▸ 扭曲 ▸ 玻璃... | [滤镜库](filter-gallery.md) | AI-GALLERY-004 | `ai:effect/Live PSAdapter_plugin_Gls `、`ai:menu/Live PSAdapter_plugin_Gls ` |
| 71 | 效果 ▸ 模糊 ▸ 径向模糊... | [选项窗](radial-blur.md) | AI-FXRADIAL-001、AI-FXRADIAL-002 | `ai:effect/Live PSAdapter_plugin_RdlB`、`ai:menu/Live PSAdapter_plugin_RdlB` |
| 72 | 效果 ▸ 模糊 ▸ 特殊模糊... | [选项窗](smart-blur.md) | AI-FXSMART-001、AI-FXSMART-002 | `ai:effect/Live PSAdapter_plugin_SmrB`、`ai:menu/Live PSAdapter_plugin_SmrB` |
| 73 | 效果 ▸ 模糊 ▸ 高斯模糊... | [选项窗](gaussian-blur.md) | AI-FXGAUSS-001、AI-FXGAUSS-002 | `ai:effect/Live Adobe PSL Gaussian Blur`、`ai:menu/Live Adobe PSL Gaussian Blur` |
| 74 | 效果 ▸ 画笔描边 ▸ 喷溅... | [滤镜库](filter-gallery.md) | AI-GALLERY-005 | `ai:effect/Live PSAdapter_plugin_Spt `、`ai:menu/Live PSAdapter_plugin_Spt ` |
| 75 | 效果 ▸ 画笔描边 ▸ 喷色描边... | [滤镜库](filter-gallery.md) | AI-GALLERY-006 | `ai:effect/Live PSAdapter_plugin_SprS`、`ai:menu/Live PSAdapter_plugin_SprS` |
| 76 | 效果 ▸ 画笔描边 ▸ 墨水轮廓... | [滤镜库](filter-gallery.md) | AI-GALLERY-007 | `ai:effect/Live PSAdapter_plugin_InkO`、`ai:menu/Live PSAdapter_plugin_InkO` |
| 77 | 效果 ▸ 画笔描边 ▸ 强化的边缘... | [滤镜库](filter-gallery.md) | AI-GALLERY-008 | `ai:effect/Live PSAdapter_plugin_AccE`、`ai:menu/Live PSAdapter_plugin_AccE` |
| 78 | 效果 ▸ 画笔描边 ▸ 成角的线条... | [滤镜库](filter-gallery.md) | AI-GALLERY-009 | `ai:effect/Live PSAdapter_plugin_AngS`、`ai:menu/Live PSAdapter_plugin_AngS` |
| 79 | 效果 ▸ 画笔描边 ▸ 深色线条... | [滤镜库](filter-gallery.md) | AI-GALLERY-010 | `ai:effect/Live PSAdapter_plugin_DrkS`、`ai:menu/Live PSAdapter_plugin_DrkS` |
| 80 | 效果 ▸ 画笔描边 ▸ 烟灰墨... | [滤镜库](filter-gallery.md) | AI-GALLERY-011 | `ai:effect/Live PSAdapter_plugin_Smie`、`ai:menu/Live PSAdapter_plugin_Smie` |
| 81 | 效果 ▸ 画笔描边 ▸ 阴影线... | [滤镜库](filter-gallery.md) | AI-GALLERY-012 | `ai:effect/Live PSAdapter_plugin_Crsh`、`ai:menu/Live PSAdapter_plugin_Crsh` |
| 82 | 效果 ▸ 素描 ▸ 便条纸... | [滤镜库](filter-gallery.md) | AI-GALLERY-013 | `ai:effect/Live PSAdapter_plugin_NtPr`、`ai:menu/Live PSAdapter_plugin_NtPr` |
| 83 | 效果 ▸ 素描 ▸ 半调图案... | [滤镜库](filter-gallery.md) | AI-GALLERY-014 | `ai:effect/Live PSAdapter_plugin_HlfS`、`ai:menu/Live PSAdapter_plugin_HlfS` |
| 84 | 效果 ▸ 素描 ▸ 图章... | [滤镜库](filter-gallery.md) | AI-GALLERY-015 | `ai:effect/Live PSAdapter_plugin_Stmp`、`ai:menu/Live PSAdapter_plugin_Stmp` |
| 85 | 效果 ▸ 素描 ▸ 基底凸现... | [滤镜库](filter-gallery.md) | AI-GALLERY-016 | `ai:effect/Live PSAdapter_plugin_BsRl`、`ai:menu/Live PSAdapter_plugin_BsRl` |
| 86 | 效果 ▸ 素描 ▸ 影印... | [滤镜库](filter-gallery.md) | AI-GALLERY-017 | `ai:effect/Live PSAdapter_plugin_Phtc`、`ai:menu/Live PSAdapter_plugin_Phtc` |
| 87 | 效果 ▸ 素描 ▸ 撕边... | [滤镜库](filter-gallery.md) | AI-GALLERY-018 | `ai:effect/Live PSAdapter_plugin_TrnE`、`ai:menu/Live PSAdapter_plugin_TrnE` |
| 88 | 效果 ▸ 素描 ▸ 水彩画纸... | [滤镜库](filter-gallery.md) | AI-GALLERY-019 | `ai:effect/Live PSAdapter_plugin_WtrP`、`ai:menu/Live PSAdapter_plugin_WtrP` |
| 89 | 效果 ▸ 素描 ▸ 炭笔... | [滤镜库](filter-gallery.md) | AI-GALLERY-020 | `ai:effect/Live PSAdapter_plugin_Chrc`、`ai:menu/Live PSAdapter_plugin_Chrc` |
| 90 | 效果 ▸ 素描 ▸ 炭精笔... | [滤镜库](filter-gallery.md) | AI-GALLERY-021 | `ai:effect/Live PSAdapter_plugin_CntC`、`ai:menu/Live PSAdapter_plugin_CntC` |
| 91 | 效果 ▸ 素描 ▸ 石膏效果... | [滤镜库](filter-gallery.md) | AI-GALLERY-022 | `ai:effect/Live PSAdapter_plugin_Plst`、`ai:menu/Live PSAdapter_plugin_Plst` |
| 92 | 效果 ▸ 素描 ▸ 粉笔和炭笔... | [滤镜库](filter-gallery.md) | AI-GALLERY-023 | `ai:effect/Live PSAdapter_plugin_ChlC`、`ai:menu/Live PSAdapter_plugin_ChlC` |
| 93 | 效果 ▸ 素描 ▸ 绘图笔... | [滤镜库](filter-gallery.md) | AI-GALLERY-024 | `ai:effect/Live PSAdapter_plugin_GraP`、`ai:menu/Live PSAdapter_plugin_GraP` |
| 94 | 效果 ▸ 素描 ▸ 网状... | [滤镜库](filter-gallery.md) | AI-GALLERY-025 | `ai:effect/Live PSAdapter_plugin_Rtcl`、`ai:menu/Live PSAdapter_plugin_Rtcl` |
| 95 | 效果 ▸ 素描 ▸ 铬黄... | [滤镜库](filter-gallery.md) | AI-GALLERY-026 | `ai:effect/Live PSAdapter_plugin_Chrm`、`ai:menu/Live PSAdapter_plugin_Chrm` |
| 96 | 效果 ▸ 纹理 ▸ 拼缀图... | [滤镜库](filter-gallery.md) | AI-GALLERY-027 | `ai:effect/Live PSAdapter_plugin_Ptch`、`ai:menu/Live PSAdapter_plugin_Ptch` |
| 97 | 效果 ▸ 纹理 ▸ 染色玻璃... | [滤镜库](filter-gallery.md) | AI-GALLERY-028 | `ai:effect/Live PSAdapter_plugin_StnG`、`ai:menu/Live PSAdapter_plugin_StnG` |
| 98 | 效果 ▸ 纹理 ▸ 纹理化... | [滤镜库](filter-gallery.md) | AI-GALLERY-029 | `ai:effect/Live PSAdapter_plugin_Txtz`、`ai:menu/Live PSAdapter_plugin_Txtz` |
| 99 | 效果 ▸ 纹理 ▸ 颗粒... | [滤镜库](filter-gallery.md) | AI-GALLERY-030 | `ai:effect/Live PSAdapter_plugin_Grn `、`ai:menu/Live PSAdapter_plugin_Grn ` |
| 100 | 效果 ▸ 纹理 ▸ 马赛克拼贴... | [滤镜库](filter-gallery.md) | AI-GALLERY-031 | `ai:effect/Live PSAdapter_plugin_MscT`、`ai:menu/Live PSAdapter_plugin_MscT` |
| 101 | 效果 ▸ 纹理 ▸ 龟裂缝... | [滤镜库](filter-gallery.md) | AI-GALLERY-032 | `ai:effect/Live PSAdapter_plugin_Crql`、`ai:menu/Live PSAdapter_plugin_Crql` |
| 102 | 效果 ▸ 艺术效果 ▸ 塑料包装... | [滤镜库](filter-gallery.md) | AI-GALLERY-033 | `ai:effect/Live PSAdapter_plugin_PlsW`、`ai:menu/Live PSAdapter_plugin_PlsW` |
| 103 | 效果 ▸ 艺术效果 ▸ 壁画... | [滤镜库](filter-gallery.md) | AI-GALLERY-034 | `ai:effect/Live PSAdapter_plugin_Frsc`、`ai:menu/Live PSAdapter_plugin_Frsc` |
| 104 | 效果 ▸ 艺术效果 ▸ 干画笔... | [滤镜库](filter-gallery.md) | AI-GALLERY-035 | `ai:effect/Live PSAdapter_plugin_DryB`、`ai:menu/Live PSAdapter_plugin_DryB` |
| 105 | 效果 ▸ 艺术效果 ▸ 底纹效果... | [滤镜库](filter-gallery.md) | AI-GALLERY-036 | `ai:effect/Live PSAdapter_plugin_Undr`、`ai:menu/Live PSAdapter_plugin_Undr` |
| 106 | 效果 ▸ 艺术效果 ▸ 彩色铅笔... | [滤镜库](filter-gallery.md) | AI-GALLERY-037 | `ai:effect/Live PSAdapter_plugin_ClrP`、`ai:menu/Live PSAdapter_plugin_ClrP` |
| 107 | 效果 ▸ 艺术效果 ▸ 木刻... | [滤镜库](filter-gallery.md) | AI-GALLERY-038 | `ai:effect/Live PSAdapter_plugin_Ct  `、`ai:menu/Live PSAdapter_plugin_Ct  ` |
| 108 | 效果 ▸ 艺术效果 ▸ 水彩... | [滤镜库](filter-gallery.md) | AI-GALLERY-039 | `ai:effect/Live PSAdapter_plugin_Wtrc`、`ai:menu/Live PSAdapter_plugin_Wtrc` |
| 109 | 效果 ▸ 艺术效果 ▸ 海报边缘... | [滤镜库](filter-gallery.md) | AI-GALLERY-040 | `ai:effect/Live PSAdapter_plugin_PstE`、`ai:menu/Live PSAdapter_plugin_PstE` |
| 110 | 效果 ▸ 艺术效果 ▸ 海绵... | [滤镜库](filter-gallery.md) | AI-GALLERY-041 | `ai:effect/Live PSAdapter_plugin_Spng`、`ai:menu/Live PSAdapter_plugin_Spng` |
| 111 | 效果 ▸ 艺术效果 ▸ 涂抹棒... | [滤镜库](filter-gallery.md) | AI-GALLERY-042 | `ai:effect/Live PSAdapter_plugin_SmdS`、`ai:menu/Live PSAdapter_plugin_SmdS` |
| 112 | 效果 ▸ 艺术效果 ▸ 粗糙蜡笔... | [滤镜库](filter-gallery.md) | AI-GALLERY-043 | `ai:effect/Live PSAdapter_plugin_RghP`、`ai:menu/Live PSAdapter_plugin_RghP` |
| 113 | 效果 ▸ 艺术效果 ▸ 绘画涂抹... | [滤镜库](filter-gallery.md) | AI-GALLERY-044 | `ai:effect/Live PSAdapter_plugin_PntD`、`ai:menu/Live PSAdapter_plugin_PntD` |
| 114 | 效果 ▸ 艺术效果 ▸ 胶片颗粒... | [滤镜库](filter-gallery.md) | AI-GALLERY-045 | `ai:effect/Live PSAdapter_plugin_FlmG`、`ai:menu/Live PSAdapter_plugin_FlmG` |
| 115 | 效果 ▸ 艺术效果 ▸ 调色刀... | [滤镜库](filter-gallery.md) | AI-GALLERY-046 | `ai:effect/Live PSAdapter_plugin_PltK`、`ai:menu/Live PSAdapter_plugin_PltK` |
| 116 | 效果 ▸ 艺术效果 ▸ 霓虹灯光... | [滤镜库](filter-gallery.md) | AI-GALLERY-047 | `ai:effect/Live PSAdapter_plugin_NGlw`、`ai:menu/Live PSAdapter_plugin_NGlw` |
| 117 | 效果 ▸ 视频 ▸ NTSC 颜色 | [无选项窗](effects-without-dialog.md) | AI-FXNOW-011、AI-FXNOW-012 | `ai:effect/Live PSAdapter_plugin_NTSC`、`ai:menu/Live PSAdapter_plugin_NTSC` |
| 118 | 效果 ▸ 视频 ▸ 逐行... | [选项窗](de-interlace.md) | AI-FXDEINT-001、AI-FXDEINT-002 | `ai:effect/Live PSAdapter_plugin_Dntr`、`ai:menu/Live PSAdapter_plugin_Dntr` |
| 119 | 效果 ▸ 风格化 ▸ 照亮边缘... | [滤镜库](filter-gallery.md) | AI-GALLERY-048 | `ai:effect/Live PSAdapter_plugin_GlwE`、`ai:menu/Live PSAdapter_plugin_GlwE` |
