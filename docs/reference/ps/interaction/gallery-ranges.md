# 滤镜库滑块范围 · Filter Gallery

Photoshop 27.3.1 · Windows 11 专业版 26200 · 简体中文 · 2026-12-27。实测 129 条。

在 [滤镜库参数](gallery-effects.md) 同一组 47 项中实测全部 129 个滑块。用 1280 × 900 的 RGB 8 位文档，普通像素层，无选区。每个滤镜刚选中时逐项读数，均与首次记录一致。下拉项、复选框和手输越界时的行为另计。未标单位的数值按界面原样记录。

屏幕 3840 × 2160，缩放 150%，滤镜库左上角在屏幕 (3, 3)。以下操作给出屏幕物理像素。每项先按从上到下的顺序，在各自 y 从 x=3467 向左拖 13 px。整组读完再按同样顺序从表中给定位置向右拖 13 px。每次松开读数并与同组操作结束后的读数核对。两端均未发现后调的滑块改变先前的值。每批点取消退出，活动图层、历史状态及步骤总数不变。

粗糙蜡笔的缩放初测停在 199%，截图中滑块比右端少走 2 个物理像素。改从 x=3768 向右拖后显示 200%，取后一次。喷色描边的喷色半径、阴影线的强度、彩色铅笔的纸张亮度也复测到贴边，读数分别仍为 25、3、50。

[gallery-ranges.json](gallery-ranges.json) 与下表同序。

| 编号 | 前提 | 操作 | 结果 |
| --- | --- | --- | --- |
| PS-GALLERYLIMIT-001 | 照亮边缘 · Glowing Edges，边缘宽度 2 | y=268，x=3467 左拖 13 px，x=3765 右拖 13 px | 左端 1，右端 14。 |
| PS-GALLERYLIMIT-002 | 照亮边缘 · Glowing Edges，边缘亮度 6 | y=331，x=3467 左拖 13 px，x=3765 右拖 13 px | 左端 0，右端 20。 |
| PS-GALLERYLIMIT-003 | 照亮边缘 · Glowing Edges，平滑度 5 | y=394，x=3467 左拖 13 px，x=3765 右拖 13 px | 左端 1，右端 15。 |
| PS-GALLERYLIMIT-004 | 成角的线条 · Angled Strokes，方向平衡 50 | y=268，x=3467 左拖 13 px，x=3765 右拖 13 px | 左端 0，右端 100。 |
| PS-GALLERYLIMIT-005 | 成角的线条 · Angled Strokes，描边长度 15 | y=331，x=3467 左拖 13 px，x=3765 右拖 13 px | 左端 3，右端 50。 |
| PS-GALLERYLIMIT-006 | 成角的线条 · Angled Strokes，锐化程度 3 | y=394，x=3467 左拖 13 px，x=3765 右拖 13 px | 左端 0，右端 10。 |
| PS-GALLERYLIMIT-007 | 墨水轮廓 · Ink Outlines，描边长度 4 | y=268，x=3467 左拖 13 px，x=3765 右拖 13 px | 左端 1，右端 50。 |
| PS-GALLERYLIMIT-008 | 墨水轮廓 · Ink Outlines，深色强度 20 | y=331，x=3467 左拖 13 px，x=3765 右拖 13 px | 左端 0，右端 50。 |
| PS-GALLERYLIMIT-009 | 墨水轮廓 · Ink Outlines，光照强度 10 | y=394，x=3467 左拖 13 px，x=3765 右拖 13 px | 左端 0，右端 50。 |
| PS-GALLERYLIMIT-010 | 喷溅 · Spatter，喷色半径 10 | y=268，x=3467 左拖 13 px，x=3765 右拖 13 px | 左端 0，右端 25。 |
| PS-GALLERYLIMIT-011 | 喷溅 · Spatter，平滑度 5 | y=331，x=3467 左拖 13 px，x=3765 右拖 13 px | 左端 1，右端 15。 |
| PS-GALLERYLIMIT-012 | 喷色描边 · Sprayed Strokes，描边长度 12 | y=268，x=3467 左拖 13 px，x=3768 右拖 13 px | 左端 0，右端 20。 |
| PS-GALLERYLIMIT-013 | 喷色描边 · Sprayed Strokes，喷色半径 7 | y=331，x=3467 左拖 13 px，x=3768 右拖 13 px | 左端 0，右端 25。 |
| PS-GALLERYLIMIT-014 | 强化的边缘 · Accented Edges，边缘宽度 2 | y=268，x=3467 左拖 13 px，x=3765 右拖 13 px | 左端 1，右端 14。 |
| PS-GALLERYLIMIT-015 | 强化的边缘 · Accented Edges，边缘亮度 38 | y=331，x=3467 左拖 13 px，x=3765 右拖 13 px | 左端 0，右端 50。 |
| PS-GALLERYLIMIT-016 | 强化的边缘 · Accented Edges，平滑度 5 | y=394，x=3467 左拖 13 px，x=3765 右拖 13 px | 左端 1，右端 15。 |
| PS-GALLERYLIMIT-017 | 深色线条 · Dark Strokes，平衡 5 | y=268，x=3467 左拖 13 px，x=3765 右拖 13 px | 左端 0，右端 10。 |
| PS-GALLERYLIMIT-018 | 深色线条 · Dark Strokes，黑色强度 6 | y=331，x=3467 左拖 13 px，x=3765 右拖 13 px | 左端 0，右端 10。 |
| PS-GALLERYLIMIT-019 | 深色线条 · Dark Strokes，白色强度 2 | y=394，x=3467 左拖 13 px，x=3765 右拖 13 px | 左端 0，右端 10。 |
| PS-GALLERYLIMIT-020 | 烟灰墨 · Sumi-e，描边宽度 10 | y=268，x=3467 左拖 13 px，x=3765 右拖 13 px | 左端 3，右端 15。 |
| PS-GALLERYLIMIT-021 | 烟灰墨 · Sumi-e，描边压力 2 | y=331，x=3467 左拖 13 px，x=3765 右拖 13 px | 左端 0，右端 15。 |
| PS-GALLERYLIMIT-022 | 烟灰墨 · Sumi-e，对比度 16 | y=394，x=3467 左拖 13 px，x=3765 右拖 13 px | 左端 0，右端 40。 |
| PS-GALLERYLIMIT-023 | 阴影线 · Crosshatch，描边长度 9 | y=268，x=3467 左拖 13 px，x=3768 右拖 13 px | 左端 3，右端 50。 |
| PS-GALLERYLIMIT-024 | 阴影线 · Crosshatch，锐化程度 6 | y=331，x=3467 左拖 13 px，x=3768 右拖 13 px | 左端 0，右端 20。 |
| PS-GALLERYLIMIT-025 | 阴影线 · Crosshatch，强度 1 | y=394，x=3467 左拖 13 px，x=3768 右拖 13 px | 左端 1，右端 3。 |
| PS-GALLERYLIMIT-026 | 玻璃 · Glass，扭曲度 5 | y=268，x=3467 左拖 13 px，x=3765 右拖 13 px | 左端 0，右端 20。 |
| PS-GALLERYLIMIT-027 | 玻璃 · Glass，平滑度 3 | y=331，x=3467 左拖 13 px，x=3765 右拖 13 px | 左端 1，右端 15。 |
| PS-GALLERYLIMIT-028 | 玻璃 · Glass，缩放 100% | y=445，x=3467 左拖 13 px，x=3765 右拖 13 px | 左端 50%，右端 200%。 |
| PS-GALLERYLIMIT-029 | 海洋波纹 · Ocean Ripple，波纹大小 9 | y=268，x=3467 左拖 13 px，x=3765 右拖 13 px | 左端 1，右端 15。 |
| PS-GALLERYLIMIT-030 | 海洋波纹 · Ocean Ripple，波纹幅度 9 | y=331，x=3467 左拖 13 px，x=3765 右拖 13 px | 左端 0，右端 20。 |
| PS-GALLERYLIMIT-031 | 扩散亮光 · Diffuse Glow，粒度 6 | y=268，x=3467 左拖 13 px，x=3765 右拖 13 px | 左端 0，右端 10。 |
| PS-GALLERYLIMIT-032 | 扩散亮光 · Diffuse Glow，发光量 10 | y=331，x=3467 左拖 13 px，x=3765 右拖 13 px | 左端 0，右端 20。 |
| PS-GALLERYLIMIT-033 | 扩散亮光 · Diffuse Glow，清除数量 15 | y=394，x=3467 左拖 13 px，x=3765 右拖 13 px | 左端 0，右端 20。 |
| PS-GALLERYLIMIT-034 | 半调图案 · Halftone Pattern，大小 1 | y=268，x=3467 左拖 13 px，x=3765 右拖 13 px | 左端 1，右端 12。 |
| PS-GALLERYLIMIT-035 | 半调图案 · Halftone Pattern，对比度 5 | y=331，x=3467 左拖 13 px，x=3765 右拖 13 px | 左端 0，右端 50。 |
| PS-GALLERYLIMIT-036 | 便条纸 · Note Paper，图像平衡 25 | y=268，x=3467 左拖 13 px，x=3765 右拖 13 px | 左端 0，右端 50。 |
| PS-GALLERYLIMIT-037 | 便条纸 · Note Paper，粒度 10 | y=331，x=3467 左拖 13 px，x=3765 右拖 13 px | 左端 0，右端 20。 |
| PS-GALLERYLIMIT-038 | 便条纸 · Note Paper，凸现 11 | y=394，x=3467 左拖 13 px，x=3765 右拖 13 px | 左端 0，右端 25。 |
| PS-GALLERYLIMIT-039 | 粉笔和炭笔 · Chalk  Charcoal，炭笔区 6 | y=268，x=3467 左拖 13 px，x=3765 右拖 13 px | 左端 0，右端 20。 |
| PS-GALLERYLIMIT-040 | 粉笔和炭笔 · Chalk  Charcoal，粉笔区 6 | y=331，x=3467 左拖 13 px，x=3765 右拖 13 px | 左端 0，右端 20。 |
| PS-GALLERYLIMIT-041 | 粉笔和炭笔 · Chalk  Charcoal，描边压力 1 | y=394，x=3467 左拖 13 px，x=3765 右拖 13 px | 左端 0，右端 5。 |
| PS-GALLERYLIMIT-042 | 铬黄渐变 · Chrome，细节 4 | y=268，x=3467 左拖 13 px，x=3765 右拖 13 px | 左端 0，右端 10。 |
| PS-GALLERYLIMIT-043 | 铬黄渐变 · Chrome，平滑度 7 | y=331，x=3467 左拖 13 px，x=3765 右拖 13 px | 左端 0，右端 10。 |
| PS-GALLERYLIMIT-044 | 绘图笔 · Graphic Pen，描边长度 15 | y=268，x=3467 左拖 13 px，x=3765 右拖 13 px | 左端 1，右端 15。 |
| PS-GALLERYLIMIT-045 | 绘图笔 · Graphic Pen，明/暗平衡 50 | y=331，x=3467 左拖 13 px，x=3765 右拖 13 px | 左端 0，右端 100。 |
| PS-GALLERYLIMIT-046 | 基底凸现 · Bas Relief，细节 13 | y=268，x=3467 左拖 13 px，x=3765 右拖 13 px | 左端 1，右端 15。 |
| PS-GALLERYLIMIT-047 | 基底凸现 · Bas Relief，平滑度 3 | y=331，x=3467 左拖 13 px，x=3765 右拖 13 px | 左端 1，右端 15。 |
| PS-GALLERYLIMIT-048 | 石膏效果 · Plaster，图像平衡 20 | y=268，x=3467 左拖 13 px，x=3765 右拖 13 px | 左端 0，右端 50。 |
| PS-GALLERYLIMIT-049 | 石膏效果 · Plaster，平滑度 2 | y=331，x=3467 左拖 13 px，x=3765 右拖 13 px | 左端 1，右端 15。 |
| PS-GALLERYLIMIT-050 | 水彩画纸 · Water Paper，纤维长度 15 | y=268，x=3467 左拖 13 px，x=3765 右拖 13 px | 左端 3，右端 50。 |
| PS-GALLERYLIMIT-051 | 水彩画纸 · Water Paper，亮度 60 | y=331，x=3467 左拖 13 px，x=3765 右拖 13 px | 左端 0，右端 100。 |
| PS-GALLERYLIMIT-052 | 水彩画纸 · Water Paper，对比度 80 | y=394，x=3467 左拖 13 px，x=3765 右拖 13 px | 左端 0，右端 100。 |
| PS-GALLERYLIMIT-053 | 撕边 · Torn Edges，图像平衡 25 | y=268，x=3467 左拖 13 px，x=3765 右拖 13 px | 左端 0，右端 50。 |
| PS-GALLERYLIMIT-054 | 撕边 · Torn Edges，平滑度 11 | y=331，x=3467 左拖 13 px，x=3765 右拖 13 px | 左端 1，右端 15。 |
| PS-GALLERYLIMIT-055 | 撕边 · Torn Edges，对比度 17 | y=394，x=3467 左拖 13 px，x=3765 右拖 13 px | 左端 1，右端 25。 |
| PS-GALLERYLIMIT-056 | 炭笔 · Charcoal，炭笔粗细 1 | y=268，x=3467 左拖 13 px，x=3765 右拖 13 px | 左端 1，右端 7。 |
| PS-GALLERYLIMIT-057 | 炭笔 · Charcoal，细节 5 | y=331，x=3467 左拖 13 px，x=3765 右拖 13 px | 左端 0，右端 5。 |
| PS-GALLERYLIMIT-058 | 炭笔 · Charcoal，明/暗平衡 50 | y=394，x=3467 左拖 13 px，x=3765 右拖 13 px | 左端 0，右端 100。 |
| PS-GALLERYLIMIT-059 | 炭精笔 · Conté Crayon，前景色阶 11 | y=268，x=3467 左拖 13 px，x=3765 右拖 13 px | 左端 1，右端 15。 |
| PS-GALLERYLIMIT-060 | 炭精笔 · Conté Crayon，背景色阶 7 | y=331，x=3467 左拖 13 px，x=3765 右拖 13 px | 左端 1，右端 15。 |
| PS-GALLERYLIMIT-061 | 炭精笔 · Conté Crayon，缩放 100% | y=445，x=3467 左拖 13 px，x=3765 右拖 13 px | 左端 50%，右端 200%。 |
| PS-GALLERYLIMIT-062 | 炭精笔 · Conté Crayon，凸现 4 | y=508，x=3467 左拖 13 px，x=3765 右拖 13 px | 左端 0，右端 50。 |
| PS-GALLERYLIMIT-063 | 图章 · Stamp，明/暗平衡 25 | y=268，x=3467 左拖 13 px，x=3765 右拖 13 px | 左端 0，右端 50。 |
| PS-GALLERYLIMIT-064 | 图章 · Stamp，平滑度 5 | y=331，x=3467 左拖 13 px，x=3765 右拖 13 px | 左端 1，右端 50。 |
| PS-GALLERYLIMIT-065 | 网状 · Reticulation，密度 12 | y=268，x=3467 左拖 13 px，x=3765 右拖 13 px | 左端 0，右端 50。 |
| PS-GALLERYLIMIT-066 | 网状 · Reticulation，前景色阶 40 | y=331，x=3467 左拖 13 px，x=3765 右拖 13 px | 左端 0，右端 50。 |
| PS-GALLERYLIMIT-067 | 网状 · Reticulation，背景色阶 5 | y=394，x=3467 左拖 13 px，x=3765 右拖 13 px | 左端 0，右端 50。 |
| PS-GALLERYLIMIT-068 | 影印 · Photocopy，细节 7 | y=268，x=3467 左拖 13 px，x=3765 右拖 13 px | 左端 1，右端 24。 |
| PS-GALLERYLIMIT-069 | 影印 · Photocopy，暗度 8 | y=331，x=3467 左拖 13 px，x=3765 右拖 13 px | 左端 1，右端 50。 |
| PS-GALLERYLIMIT-070 | 龟裂缝 · Craquelure，裂缝间距 15 | y=268，x=3467 左拖 13 px，x=3765 右拖 13 px | 左端 2，右端 100。 |
| PS-GALLERYLIMIT-071 | 龟裂缝 · Craquelure，裂缝深度 6 | y=331，x=3467 左拖 13 px，x=3765 右拖 13 px | 左端 0，右端 10。 |
| PS-GALLERYLIMIT-072 | 龟裂缝 · Craquelure，裂缝亮度 9 | y=394，x=3467 左拖 13 px，x=3765 右拖 13 px | 左端 0，右端 10。 |
| PS-GALLERYLIMIT-073 | 颗粒 · Grain，强度 40 | y=268，x=3467 左拖 13 px，x=3765 右拖 13 px | 左端 0，右端 100。 |
| PS-GALLERYLIMIT-074 | 颗粒 · Grain，对比度 50 | y=331，x=3467 左拖 13 px，x=3765 右拖 13 px | 左端 0，右端 100。 |
| PS-GALLERYLIMIT-075 | 马赛克拼贴 · Mosaic Tiles，拼贴大小 12 | y=268，x=3467 左拖 13 px，x=3765 右拖 13 px | 左端 2，右端 100。 |
| PS-GALLERYLIMIT-076 | 马赛克拼贴 · Mosaic Tiles，缝隙宽度 3 | y=331，x=3467 左拖 13 px，x=3765 右拖 13 px | 左端 1，右端 15。 |
| PS-GALLERYLIMIT-077 | 马赛克拼贴 · Mosaic Tiles，加亮缝隙 9 | y=394，x=3467 左拖 13 px，x=3765 右拖 13 px | 左端 0，右端 10。 |
| PS-GALLERYLIMIT-078 | 拼缀图 · Patchwork，方形大小 4 | y=268，x=3467 左拖 13 px，x=3765 右拖 13 px | 左端 0，右端 10。 |
| PS-GALLERYLIMIT-079 | 拼缀图 · Patchwork，凸现 8 | y=331，x=3467 左拖 13 px，x=3765 右拖 13 px | 左端 0，右端 25。 |
| PS-GALLERYLIMIT-080 | 染色玻璃 · Stained Glass，单元格大小 10 | y=268，x=3467 左拖 13 px，x=3765 右拖 13 px | 左端 2，右端 50。 |
| PS-GALLERYLIMIT-081 | 染色玻璃 · Stained Glass，边框粗细 4 | y=331，x=3467 左拖 13 px，x=3765 右拖 13 px | 左端 1，右端 20。 |
| PS-GALLERYLIMIT-082 | 染色玻璃 · Stained Glass，光照强度 3 | y=394，x=3467 左拖 13 px，x=3765 右拖 13 px | 左端 0，右端 10。 |
| PS-GALLERYLIMIT-083 | 纹理化 · Texturizer，缩放 100% | y=319，x=3467 左拖 13 px，x=3765 右拖 13 px | 左端 50%，右端 200%。 |
| PS-GALLERYLIMIT-084 | 纹理化 · Texturizer，凸现 4 | y=382，x=3467 左拖 13 px，x=3765 右拖 13 px | 左端 0，右端 50。 |
| PS-GALLERYLIMIT-085 | 壁画 · Fresco，画笔大小 2 | y=268，x=3467 左拖 13 px，x=3765 右拖 13 px | 左端 0，右端 10。 |
| PS-GALLERYLIMIT-086 | 壁画 · Fresco，画笔细节 8 | y=331，x=3467 左拖 13 px，x=3765 右拖 13 px | 左端 0，右端 10。 |
| PS-GALLERYLIMIT-087 | 壁画 · Fresco，纹理 1 | y=394，x=3467 左拖 13 px，x=3765 右拖 13 px | 左端 1，右端 3。 |
| PS-GALLERYLIMIT-088 | 彩色铅笔 · Colored Pencil，铅笔宽度 4 | y=268，x=3467 左拖 13 px，x=3768 右拖 13 px | 左端 1，右端 24。 |
| PS-GALLERYLIMIT-089 | 彩色铅笔 · Colored Pencil，描边压力 8 | y=331，x=3467 左拖 13 px，x=3768 右拖 13 px | 左端 0，右端 15。 |
| PS-GALLERYLIMIT-090 | 彩色铅笔 · Colored Pencil，纸张亮度 25 | y=394，x=3467 左拖 13 px，x=3768 右拖 13 px | 左端 0，右端 50。 |
| PS-GALLERYLIMIT-091 | 粗糙蜡笔 · Rough Pastels，描边长度 6 | y=268，x=3467 左拖 13 px，x=3768 右拖 13 px | 左端 0，右端 40。 |
| PS-GALLERYLIMIT-092 | 粗糙蜡笔 · Rough Pastels，描边细节 4 | y=331，x=3467 左拖 13 px，x=3768 右拖 13 px | 左端 1，右端 20。 |
| PS-GALLERYLIMIT-093 | 粗糙蜡笔 · Rough Pastels，缩放 100% | y=445，x=3467 左拖 13 px，x=3768 右拖 13 px | 左端 50%，右端 200%。 |
| PS-GALLERYLIMIT-094 | 粗糙蜡笔 · Rough Pastels，凸现 20 | y=508，x=3467 左拖 13 px，x=3768 右拖 13 px | 左端 0，右端 50。 |
| PS-GALLERYLIMIT-095 | 底纹效果 · Underpainting，画笔大小 6 | y=268，x=3467 左拖 13 px，x=3765 右拖 13 px | 左端 0，右端 40。 |
| PS-GALLERYLIMIT-096 | 底纹效果 · Underpainting，纹理覆盖 16 | y=331，x=3467 左拖 13 px，x=3765 右拖 13 px | 左端 0，右端 40。 |
| PS-GALLERYLIMIT-097 | 底纹效果 · Underpainting，缩放 100% | y=445，x=3467 左拖 13 px，x=3765 右拖 13 px | 左端 50%，右端 200%。 |
| PS-GALLERYLIMIT-098 | 底纹效果 · Underpainting，凸现 4 | y=508，x=3467 左拖 13 px，x=3765 右拖 13 px | 左端 0，右端 50。 |
| PS-GALLERYLIMIT-099 | 调色刀 · Palette Knife，描边大小 25 | y=268，x=3467 左拖 13 px，x=3768 右拖 13 px | 左端 1，右端 50。 |
| PS-GALLERYLIMIT-100 | 调色刀 · Palette Knife，描边细节 3 | y=331，x=3467 左拖 13 px，x=3768 右拖 13 px | 左端 1，右端 3。 |
| PS-GALLERYLIMIT-101 | 调色刀 · Palette Knife，软化度 0 | y=394，x=3467 左拖 13 px，x=3768 右拖 13 px | 左端 0，右端 10。 |
| PS-GALLERYLIMIT-102 | 干画笔 · Dry Brush，画笔大小 2 | y=268，x=3467 左拖 13 px，x=3768 右拖 13 px | 左端 0，右端 10。 |
| PS-GALLERYLIMIT-103 | 干画笔 · Dry Brush，画笔细节 8 | y=331，x=3467 左拖 13 px，x=3768 右拖 13 px | 左端 0，右端 10。 |
| PS-GALLERYLIMIT-104 | 干画笔 · Dry Brush，纹理 1 | y=394，x=3467 左拖 13 px，x=3768 右拖 13 px | 左端 1，右端 3。 |
| PS-GALLERYLIMIT-105 | 海报边缘 · Poster Edges，边缘厚度 2 | y=268，x=3467 左拖 13 px，x=3768 右拖 13 px | 左端 0，右端 10。 |
| PS-GALLERYLIMIT-106 | 海报边缘 · Poster Edges，边缘强度 1 | y=331，x=3467 左拖 13 px，x=3768 右拖 13 px | 左端 0，右端 10。 |
| PS-GALLERYLIMIT-107 | 海报边缘 · Poster Edges，海报化 2 | y=394，x=3467 左拖 13 px，x=3768 右拖 13 px | 左端 0，右端 6。 |
| PS-GALLERYLIMIT-108 | 海绵 · Sponge，画笔大小 2 | y=268，x=3467 左拖 13 px，x=3768 右拖 13 px | 左端 0，右端 10。 |
| PS-GALLERYLIMIT-109 | 海绵 · Sponge，清晰度 12 | y=331，x=3467 左拖 13 px，x=3768 右拖 13 px | 左端 0，右端 25。 |
| PS-GALLERYLIMIT-110 | 海绵 · Sponge，平滑度 5 | y=394，x=3467 左拖 13 px，x=3768 右拖 13 px | 左端 1，右端 15。 |
| PS-GALLERYLIMIT-111 | 绘画涂抹 · Paint Daubs，画笔大小 8 | y=268，x=3467 左拖 13 px，x=3768 右拖 13 px | 左端 1，右端 50。 |
| PS-GALLERYLIMIT-112 | 绘画涂抹 · Paint Daubs，锐化程度 7 | y=331，x=3467 左拖 13 px，x=3768 右拖 13 px | 左端 0，右端 40。 |
| PS-GALLERYLIMIT-113 | 胶片颗粒 · Film Grain，颗粒 4 | y=268，x=3467 左拖 13 px，x=3768 右拖 13 px | 左端 0，右端 20。 |
| PS-GALLERYLIMIT-114 | 胶片颗粒 · Film Grain，高光区域 0 | y=331，x=3467 左拖 13 px，x=3768 右拖 13 px | 左端 0，右端 20。 |
| PS-GALLERYLIMIT-115 | 胶片颗粒 · Film Grain，强度 10 | y=394，x=3467 左拖 13 px，x=3768 右拖 13 px | 左端 0，右端 10。 |
| PS-GALLERYLIMIT-116 | 木刻 · Cutout，色阶数 4 | y=268，x=3467 左拖 13 px，x=3768 右拖 13 px | 左端 2，右端 8。 |
| PS-GALLERYLIMIT-117 | 木刻 · Cutout，边缘简化度 4 | y=331，x=3467 左拖 13 px，x=3768 右拖 13 px | 左端 0，右端 10。 |
| PS-GALLERYLIMIT-118 | 木刻 · Cutout，边缘逼真度 2 | y=394，x=3467 左拖 13 px，x=3768 右拖 13 px | 左端 1，右端 3。 |
| PS-GALLERYLIMIT-119 | 霓虹灯光 · Neon Glow，发光大小 5 | y=268，x=3467 左拖 13 px，x=3768 右拖 13 px | 左端 -24，右端 24。 |
| PS-GALLERYLIMIT-120 | 霓虹灯光 · Neon Glow，发光亮度 15 | y=331，x=3467 左拖 13 px，x=3768 右拖 13 px | 左端 0，右端 50。 |
| PS-GALLERYLIMIT-121 | 水彩 · Watercolor，画笔细节 9 | y=268，x=3467 左拖 13 px，x=3768 右拖 13 px | 左端 1，右端 14。 |
| PS-GALLERYLIMIT-122 | 水彩 · Watercolor，阴影强度 1 | y=331，x=3467 左拖 13 px，x=3768 右拖 13 px | 左端 0，右端 10。 |
| PS-GALLERYLIMIT-123 | 水彩 · Watercolor，纹理 1 | y=394，x=3467 左拖 13 px，x=3768 右拖 13 px | 左端 1，右端 3。 |
| PS-GALLERYLIMIT-124 | 塑料包装 · Plastic Wrap，高光强度 15 | y=268，x=3467 左拖 13 px，x=3768 右拖 13 px | 左端 0，右端 20。 |
| PS-GALLERYLIMIT-125 | 塑料包装 · Plastic Wrap，细节 9 | y=331，x=3467 左拖 13 px，x=3768 右拖 13 px | 左端 1，右端 15。 |
| PS-GALLERYLIMIT-126 | 塑料包装 · Plastic Wrap，平滑度 7 | y=394，x=3467 左拖 13 px，x=3768 右拖 13 px | 左端 1，右端 15。 |
| PS-GALLERYLIMIT-127 | 涂抹棒 · Smudge Stick，描边长度 2 | y=268，x=3467 左拖 13 px，x=3768 右拖 13 px | 左端 0，右端 10。 |
| PS-GALLERYLIMIT-128 | 涂抹棒 · Smudge Stick，高光区域 0 | y=331，x=3467 左拖 13 px，x=3768 右拖 13 px | 左端 0，右端 20。 |
| PS-GALLERYLIMIT-129 | 涂抹棒 · Smudge Stick，强度 10 | y=394，x=3467 左拖 13 px，x=3768 右拖 13 px | 左端 0，右端 10。 |

覆盖 `ps:filter/filter-d502`、`ps:menu/filter-d502`、`ps:menu/filter-d486`、`ps:filter/filter-d504`、`ps:menu/filter-d504`、`ps:filter/filter-d505`、`ps:menu/filter-d505`、`ps:filter/filter-d506`、`ps:menu/filter-d506`、`ps:filter/filter-d507`、`ps:menu/filter-d507`、`ps:filter/filter-d508`、`ps:menu/filter-d508`、`ps:filter/filter-d509`、`ps:menu/filter-d509`、`ps:filter/filter-d510`、`ps:menu/filter-d510`、`ps:filter/filter-d511`、`ps:menu/filter-d511`、`ps:filter/filter-d528`、`ps:menu/filter-d528`、`ps:filter/filter-d529`、`ps:menu/filter-d529`、`ps:filter/filter-d532`、`ps:menu/filter-d532`、`ps:filter/filter-d548`、`ps:menu/filter-d548`、`ps:filter/filter-d549`、`ps:menu/filter-d549`、`ps:filter/filter-d550`、`ps:menu/filter-d550`、`ps:filter/filter-d551`、`ps:menu/filter-d551`、`ps:filter/filter-d552`、`ps:menu/filter-d552`、`ps:filter/filter-d553`、`ps:menu/filter-d553`、`ps:filter/filter-d554`、`ps:menu/filter-d554`、`ps:filter/filter-d555`、`ps:menu/filter-d555`、`ps:filter/filter-d556`、`ps:menu/filter-d556`、`ps:filter/filter-d557`、`ps:menu/filter-d557`、`ps:filter/filter-d558`、`ps:menu/filter-d558`、`ps:filter/filter-d559`、`ps:menu/filter-d559`、`ps:filter/filter-d560`、`ps:menu/filter-d560`、`ps:filter/filter-d561`、`ps:menu/filter-d561`、`ps:filter/filter-d563`、`ps:menu/filter-d563`、`ps:filter/filter-d564`、`ps:menu/filter-d564`、`ps:filter/filter-d565`、`ps:menu/filter-d565`、`ps:filter/filter-d566`、`ps:menu/filter-d566`、`ps:filter/filter-d567`、`ps:menu/filter-d567`、`ps:filter/filter-d568`、`ps:menu/filter-d568`、`ps:filter/filter-d583`、`ps:menu/filter-d583`、`ps:filter/filter-d584`、`ps:menu/filter-d584`、`ps:filter/filter-d585`、`ps:menu/filter-d585`、`ps:filter/filter-d586`、`ps:menu/filter-d586`、`ps:filter/filter-d587`、`ps:menu/filter-d587`、`ps:filter/filter-d588`、`ps:menu/filter-d588`、`ps:filter/filter-d589`、`ps:menu/filter-d589`、`ps:filter/filter-d590`、`ps:menu/filter-d590`、`ps:filter/filter-d591`、`ps:menu/filter-d591`、`ps:filter/filter-d592`、`ps:menu/filter-d592`、`ps:filter/filter-d593`、`ps:menu/filter-d593`、`ps:filter/filter-d594`、`ps:menu/filter-d594`、`ps:filter/filter-d595`、`ps:menu/filter-d595`、`ps:filter/filter-d596`、`ps:menu/filter-d596`、`ps:filter/filter-d597`、`ps:menu/filter-d597`。

## 本机截图

每张取屏幕 (3415, 160) 起的 402 物理像素宽区域。JSON 内 rect 是滑轨和滑块的可见范围，thumbX 是横向亮部左缘到右缘外一像素。两者相对裁图左上角，折算为 100% 像素。核验脚本见 [gallery_ranges.py](../../../../tools/ps/gallery_ranges.py)。

| 滤镜 | 点入时的值 | 左端、右端 |
| --- | --- | --- |
| 照亮边缘 · Glowing Edges | 边缘宽度 2、边缘亮度 6、平滑度 5 | limits-gallery-1-01-low.png、limits-gallery-1-01-high.png |
| 成角的线条 · Angled Strokes | 方向平衡 50、描边长度 15、锐化程度 3 | limits-gallery-2-01-low.png、limits-gallery-2-01-high.png |
| 墨水轮廓 · Ink Outlines | 描边长度 4、深色强度 20、光照强度 10 | limits-gallery-2-02-low.png、limits-gallery-2-02-high.png |
| 喷溅 · Spatter | 喷色半径 10、平滑度 5 | limits-gallery-2-03-low.png、limits-gallery-2-03-high.png |
| 喷色描边 · Sprayed Strokes | 描边长度 12、喷色半径 7 | confirm-gallery-2-04-low.png、confirm-gallery-2-04-high.png |
| 强化的边缘 · Accented Edges | 边缘宽度 2、边缘亮度 38、平滑度 5 | limits-gallery-2-05-low.png、limits-gallery-2-05-high.png |
| 深色线条 · Dark Strokes | 平衡 5、黑色强度 6、白色强度 2 | limits-gallery-2-06-low.png、limits-gallery-2-06-high.png |
| 烟灰墨 · Sumi-e | 描边宽度 10、描边压力 2、对比度 16 | limits-gallery-2-07-low.png、limits-gallery-2-07-high.png |
| 阴影线 · Crosshatch | 描边长度 9、锐化程度 6、强度 1 | confirm-gallery-2-08-low.png、confirm-gallery-2-08-high.png |
| 玻璃 · Glass | 扭曲度 5、平滑度 3、缩放 100 | limits-gallery-3-01-low.png、limits-gallery-3-01-high.png |
| 海洋波纹 · Ocean Ripple | 波纹大小 9、波纹幅度 9 | limits-gallery-3-02-low.png、limits-gallery-3-02-high.png |
| 扩散亮光 · Diffuse Glow | 粒度 6、发光量 10、清除数量 15 | limits-gallery-3-03-low.png、limits-gallery-3-03-high.png |
| 半调图案 · Halftone Pattern | 大小 1、对比度 5 | limits-gallery-4-01-low.png、limits-gallery-4-01-high.png |
| 便条纸 · Note Paper | 图像平衡 25、粒度 10、凸现 11 | limits-gallery-4-02-low.png、limits-gallery-4-02-high.png |
| 粉笔和炭笔 · Chalk  Charcoal | 炭笔区 6、粉笔区 6、描边压力 1 | limits-gallery-4-03-low.png、limits-gallery-4-03-high.png |
| 铬黄渐变 · Chrome | 细节 4、平滑度 7 | limits-gallery-4-04-low.png、limits-gallery-4-04-high.png |
| 绘图笔 · Graphic Pen | 描边长度 15、明/暗平衡 50 | limits-gallery-4-05-low.png、limits-gallery-4-05-high.png |
| 基底凸现 · Bas Relief | 细节 13、平滑度 3 | limits-gallery-4-06-low.png、limits-gallery-4-06-high.png |
| 石膏效果 · Plaster | 图像平衡 20、平滑度 2 | limits-gallery-4-07-low.png、limits-gallery-4-07-high.png |
| 水彩画纸 · Water Paper | 纤维长度 15、亮度 60、对比度 80 | limits-gallery-4-08-low.png、limits-gallery-4-08-high.png |
| 撕边 · Torn Edges | 图像平衡 25、平滑度 11、对比度 17 | limits-gallery-4-09-low.png、limits-gallery-4-09-high.png |
| 炭笔 · Charcoal | 炭笔粗细 1、细节 5、明/暗平衡 50 | limits-gallery-4-10-low.png、limits-gallery-4-10-high.png |
| 炭精笔 · Conté Crayon | 前景色阶 11、背景色阶 7、缩放 100、凸现 4 | limits-gallery-4-11-low.png、limits-gallery-4-11-high.png |
| 图章 · Stamp | 明/暗平衡 25、平滑度 5 | limits-gallery-4-12-low.png、limits-gallery-4-12-high.png |
| 网状 · Reticulation | 密度 12、前景色阶 40、背景色阶 5 | limits-gallery-4-13-low.png、limits-gallery-4-13-high.png |
| 影印 · Photocopy | 细节 7、暗度 8 | limits-gallery-4-14-low.png、limits-gallery-4-14-high.png |
| 龟裂缝 · Craquelure | 裂缝间距 15、裂缝深度 6、裂缝亮度 9 | limits-gallery-5-01-low.png、limits-gallery-5-01-high.png |
| 颗粒 · Grain | 强度 40、对比度 50 | limits-gallery-5-02-low.png、limits-gallery-5-02-high.png |
| 马赛克拼贴 · Mosaic Tiles | 拼贴大小 12、缝隙宽度 3、加亮缝隙 9 | limits-gallery-5-03-low.png、limits-gallery-5-03-high.png |
| 拼缀图 · Patchwork | 方形大小 4、凸现 8 | limits-gallery-5-04-low.png、limits-gallery-5-04-high.png |
| 染色玻璃 · Stained Glass | 单元格大小 10、边框粗细 4、光照强度 3 | limits-gallery-5-05-low.png、limits-gallery-5-05-high.png |
| 纹理化 · Texturizer | 缩放 100、凸现 4 | limits-gallery-5-06-low.png、limits-gallery-5-06-high.png |
| 壁画 · Fresco | 画笔大小 2、画笔细节 8、纹理 1 | limits-gallery-6-01-low.png、limits-gallery-6-01-high.png |
| 彩色铅笔 · Colored Pencil | 铅笔宽度 4、描边压力 8、纸张亮度 25 | confirm-gallery-6-02-low.png、confirm-gallery-6-02-high.png |
| 粗糙蜡笔 · Rough Pastels | 描边长度 6、描边细节 4、缩放 100、凸现 20 | confirm-gallery-6-03-low.png、confirm-gallery-6-03-high.png |
| 底纹效果 · Underpainting | 画笔大小 6、纹理覆盖 16、缩放 100、凸现 4 | limits-gallery-6-04-low.png、limits-gallery-6-04-high.png |
| 调色刀 · Palette Knife | 描边大小 25、描边细节 3、软化度 0 | limits-gallery-6-05-low.png、limits-gallery-6-05-high.png |
| 干画笔 · Dry Brush | 画笔大小 2、画笔细节 8、纹理 1 | limits-gallery-6-06-low.png、limits-gallery-6-06-high.png |
| 海报边缘 · Poster Edges | 边缘厚度 2、边缘强度 1、海报化 2 | limits-gallery-6-07-low.png、limits-gallery-6-07-high.png |
| 海绵 · Sponge | 画笔大小 2、清晰度 12、平滑度 5 | limits-gallery-6-08-low.png、limits-gallery-6-08-high.png |
| 绘画涂抹 · Paint Daubs | 画笔大小 8、锐化程度 7 | limits-gallery-6-09-low.png、limits-gallery-6-09-high.png |
| 胶片颗粒 · Film Grain | 颗粒 4、高光区域 0、强度 10 | limits-gallery-6-10-low.png、limits-gallery-6-10-high.png |
| 木刻 · Cutout | 色阶数 4、边缘简化度 4、边缘逼真度 2 | limits-gallery-6-11-low.png、limits-gallery-6-11-high.png |
| 霓虹灯光 · Neon Glow | 发光大小 5、发光亮度 15 | limits-gallery-6-12-low.png、limits-gallery-6-12-high.png |
| 水彩 · Watercolor | 画笔细节 9、阴影强度 1、纹理 1 | limits-gallery-6-13-low.png、limits-gallery-6-13-high.png |
| 塑料包装 · Plastic Wrap | 高光强度 15、细节 9、平滑度 7 | limits-gallery-6-14-low.png、limits-gallery-6-14-high.png |
| 涂抹棒 · Smudge Stick | 描边长度 2、高光区域 0、强度 10 | limits-gallery-6-15-low.png、limits-gallery-6-15-high.png |
