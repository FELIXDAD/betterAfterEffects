# 滤镜库（Filter Gallery）

Illustrator 2026 30.1.0（136R） · Windows 11 专业版 26200 x64 · 简体中文 · 3840 × 2160，150% · 2026-12-27

51 条记录。实测 1 个画廊入口和 47 个指定滤镜入口，另测三条窗口尺寸操作。151 个控件的值来自本次界面，未试上下限、应用、多层叠加或撤销。仅量布局，未使用外部纹理。

坐标和尺寸均为系统缩放 100% 的 px，由实测物理像素除以 1.5，保留至多两位小数。矩形为左、上、宽、高。以各截图左上角为原点。画布缩放不影响界面读数。 [结构化数据](filter-gallery.json) 逐状态列出原生文本框和可见内容分组。可见内容为像素边界，点击热区另测。

## 复测

| 编号 | 起始状态 | 操作 | 结果 | 清单 ID |
|---|---|---|---|---|
| AI-GALLERY-001 | 红色矩形 A 已选 | 效果 ▸ 效果画廊，查看后按 Esc | 预览比例 100%。滤镜名为空，参数区和下方效果列表空白。 | `ai:effect/Live PSAdapter_plugin_GEfc`、`ai:menu/Live PSAdapter_plugin_GEfc` |
| AI-GALLERY-002 | 红色矩形 A 已选 | 效果 ▸ 扭曲 ▸ 扩散亮光，查看后按 Esc | 窗口标题为扩散亮光。粒度 6、发光量 10、清除数量 15。 | `ai:effect/Live PSAdapter_plugin_DfsG`、`ai:menu/Live PSAdapter_plugin_DfsG` |
| AI-GALLERY-003 | 红色矩形 A 已选 | 效果 ▸ 扭曲 ▸ 海洋波纹，查看后按 Esc | 窗口标题为海洋波纹。波纹大小 9、波纹幅度 9。 | `ai:effect/Live PSAdapter_plugin_OcnR`、`ai:menu/Live PSAdapter_plugin_OcnR` |
| AI-GALLERY-004 | 红色矩形 A 已选 | 效果 ▸ 扭曲 ▸ 玻璃，查看后按 Esc | 窗口标题为玻璃。扭曲度 5、平滑度 3、纹理 磨砂、缩放 100%、反相 关。 | `ai:effect/Live PSAdapter_plugin_Gls `、`ai:menu/Live PSAdapter_plugin_Gls ` |
| AI-GALLERY-005 | 红色矩形 A 已选 | 效果 ▸ 画笔描边 ▸ 喷溅，查看后按 Esc | 窗口标题为喷溅。喷色半径 10、平滑度 5。 | `ai:effect/Live PSAdapter_plugin_Spt `、`ai:menu/Live PSAdapter_plugin_Spt ` |
| AI-GALLERY-006 | 红色矩形 A 已选 | 效果 ▸ 画笔描边 ▸ 喷色描边，查看后按 Esc | 窗口标题为喷色描边。描边长度 12、喷色半径 7、描边方向 右对角线。 | `ai:effect/Live PSAdapter_plugin_SprS`、`ai:menu/Live PSAdapter_plugin_SprS` |
| AI-GALLERY-007 | 红色矩形 A 已选 | 效果 ▸ 画笔描边 ▸ 墨水轮廓，查看后按 Esc | 窗口标题为墨水轮廓。描边长度 4、深色强度 20、光照强度 10。 | `ai:effect/Live PSAdapter_plugin_InkO`、`ai:menu/Live PSAdapter_plugin_InkO` |
| AI-GALLERY-008 | 红色矩形 A 已选 | 效果 ▸ 画笔描边 ▸ 强化的边缘，查看后按 Esc | 窗口标题为强化的边缘。边缘宽度 2、边缘亮度 38、平滑度 5。 | `ai:effect/Live PSAdapter_plugin_AccE`、`ai:menu/Live PSAdapter_plugin_AccE` |
| AI-GALLERY-009 | 红色矩形 A 已选 | 效果 ▸ 画笔描边 ▸ 成角的线条，查看后按 Esc | 窗口标题为成角的线条。方向平衡 50、描边长度 15、锐化程度 3。 | `ai:effect/Live PSAdapter_plugin_AngS`、`ai:menu/Live PSAdapter_plugin_AngS` |
| AI-GALLERY-010 | 红色矩形 A 已选 | 效果 ▸ 画笔描边 ▸ 深色线条，查看后按 Esc | 窗口标题为深色线条。平衡 5、黑色强度 6、白色强度 2。 | `ai:effect/Live PSAdapter_plugin_DrkS`、`ai:menu/Live PSAdapter_plugin_DrkS` |
| AI-GALLERY-011 | 红色矩形 A 已选 | 效果 ▸ 画笔描边 ▸ 烟灰墨，查看后按 Esc | 窗口标题为烟灰墨。描边宽度 10、描边压力 2、对比度 16。 | `ai:effect/Live PSAdapter_plugin_Smie`、`ai:menu/Live PSAdapter_plugin_Smie` |
| AI-GALLERY-012 | 红色矩形 A 已选 | 效果 ▸ 画笔描边 ▸ 阴影线，查看后按 Esc | 窗口标题为阴影线。描边长度 9、锐化程度 6、强度 1。 | `ai:effect/Live PSAdapter_plugin_Crsh`、`ai:menu/Live PSAdapter_plugin_Crsh` |
| AI-GALLERY-013 | 红色矩形 A 已选 | 效果 ▸ 素描 ▸ 便条纸，查看后按 Esc | 窗口标题为便条纸。图像平衡 25、粒度 10、凸现 11。 | `ai:effect/Live PSAdapter_plugin_NtPr`、`ai:menu/Live PSAdapter_plugin_NtPr` |
| AI-GALLERY-014 | 红色矩形 A 已选 | 效果 ▸ 素描 ▸ 半调图案，查看后按 Esc | 窗口标题为半调图案。大小 1、对比度 5、图案类型 网点。 | `ai:effect/Live PSAdapter_plugin_HlfS`、`ai:menu/Live PSAdapter_plugin_HlfS` |
| AI-GALLERY-015 | 红色矩形 A 已选 | 效果 ▸ 素描 ▸ 图章，查看后按 Esc | 窗口标题为图章。明/暗平衡 25、平滑度 5。 | `ai:effect/Live PSAdapter_plugin_Stmp`、`ai:menu/Live PSAdapter_plugin_Stmp` |
| AI-GALLERY-016 | 红色矩形 A 已选 | 效果 ▸ 素描 ▸ 基底凸现，查看后按 Esc | 窗口标题为基底凸现。细节 13、平滑度 3、光照 下。 | `ai:effect/Live PSAdapter_plugin_BsRl`、`ai:menu/Live PSAdapter_plugin_BsRl` |
| AI-GALLERY-017 | 红色矩形 A 已选 | 效果 ▸ 素描 ▸ 影印，查看后按 Esc | 窗口标题为影印。细节 7、暗度 8。 | `ai:effect/Live PSAdapter_plugin_Phtc`、`ai:menu/Live PSAdapter_plugin_Phtc` |
| AI-GALLERY-018 | 红色矩形 A 已选 | 效果 ▸ 素描 ▸ 撕边，查看后按 Esc | 窗口标题为撕边。图像平衡 25、平滑度 11、对比度 17。 | `ai:effect/Live PSAdapter_plugin_TrnE`、`ai:menu/Live PSAdapter_plugin_TrnE` |
| AI-GALLERY-019 | 红色矩形 A 已选 | 效果 ▸ 素描 ▸ 水彩画纸，查看后按 Esc | 窗口标题为水彩画纸。纤维长度 15、亮度 60、对比度 80。 | `ai:effect/Live PSAdapter_plugin_WtrP`、`ai:menu/Live PSAdapter_plugin_WtrP` |
| AI-GALLERY-020 | 红色矩形 A 已选 | 效果 ▸ 素描 ▸ 炭笔，查看后按 Esc | 窗口标题为炭笔。炭笔粗细 1、细节 5、明/暗平衡 50。 | `ai:effect/Live PSAdapter_plugin_Chrc`、`ai:menu/Live PSAdapter_plugin_Chrc` |
| AI-GALLERY-021 | 红色矩形 A 已选 | 效果 ▸ 素描 ▸ 炭精笔，查看后按 Esc | 窗口标题为炭精笔。前景色阶 11、背景色阶 7、纹理 画布、缩放 100%、凸现 4、光照 上、反相 关。 | `ai:effect/Live PSAdapter_plugin_CntC`、`ai:menu/Live PSAdapter_plugin_CntC` |
| AI-GALLERY-022 | 红色矩形 A 已选 | 效果 ▸ 素描 ▸ 石膏效果，查看后按 Esc | 窗口标题为石膏效果。图像平衡 20、平滑度 2、光照 上。 | `ai:effect/Live PSAdapter_plugin_Plst`、`ai:menu/Live PSAdapter_plugin_Plst` |
| AI-GALLERY-023 | 红色矩形 A 已选 | 效果 ▸ 素描 ▸ 粉笔和炭笔，查看后按 Esc | 窗口标题为粉笔和炭笔。炭笔区 6、粉笔区 6、描边压力 1。 | `ai:effect/Live PSAdapter_plugin_ChlC`、`ai:menu/Live PSAdapter_plugin_ChlC` |
| AI-GALLERY-024 | 红色矩形 A 已选 | 效果 ▸ 素描 ▸ 绘图笔，查看后按 Esc | 窗口标题为绘图笔。描边长度 15、明/暗平衡 50、描边方向 右对角线。 | `ai:effect/Live PSAdapter_plugin_GraP`、`ai:menu/Live PSAdapter_plugin_GraP` |
| AI-GALLERY-025 | 红色矩形 A 已选 | 效果 ▸ 素描 ▸ 网状，查看后按 Esc | 窗口标题为网状。浓度 12、前景色阶 40、背景色阶 5。 | `ai:effect/Live PSAdapter_plugin_Rtcl`、`ai:menu/Live PSAdapter_plugin_Rtcl` |
| AI-GALLERY-026 | 红色矩形 A 已选 | 效果 ▸ 素描 ▸ 铬黄，查看后按 Esc | 窗口标题为铬黄渐变。细节 4、平滑度 7。 | `ai:effect/Live PSAdapter_plugin_Chrm`、`ai:menu/Live PSAdapter_plugin_Chrm` |
| AI-GALLERY-027 | 红色矩形 A 已选 | 效果 ▸ 纹理 ▸ 拼缀图，查看后按 Esc | 窗口标题为拼缀图。方形大小 4、凸现 8。 | `ai:effect/Live PSAdapter_plugin_Ptch`、`ai:menu/Live PSAdapter_plugin_Ptch` |
| AI-GALLERY-028 | 红色矩形 A 已选 | 效果 ▸ 纹理 ▸ 染色玻璃，查看后按 Esc | 窗口标题为染色玻璃。单元格大小 10、边框粗细 4、光照强度 3。 | `ai:effect/Live PSAdapter_plugin_StnG`、`ai:menu/Live PSAdapter_plugin_StnG` |
| AI-GALLERY-029 | 红色矩形 A 已选 | 效果 ▸ 纹理 ▸ 纹理化，查看后按 Esc | 窗口标题为纹理化。纹理 画布、缩放 100%、凸现 4、光照 上、反相 关。 | `ai:effect/Live PSAdapter_plugin_Txtz`、`ai:menu/Live PSAdapter_plugin_Txtz` |
| AI-GALLERY-030 | 红色矩形 A 已选 | 效果 ▸ 纹理 ▸ 颗粒，查看后按 Esc | 窗口标题为颗粒。强度 20、对比度 53、颗粒类型 常规。 | `ai:effect/Live PSAdapter_plugin_Grn `、`ai:menu/Live PSAdapter_plugin_Grn ` |
| AI-GALLERY-031 | 红色矩形 A 已选 | 效果 ▸ 纹理 ▸ 马赛克拼贴，查看后按 Esc | 窗口标题为马赛克拼贴。拼贴大小 12、缝隙宽度 3、加亮缝隙 9。 | `ai:effect/Live PSAdapter_plugin_MscT`、`ai:menu/Live PSAdapter_plugin_MscT` |
| AI-GALLERY-032 | 红色矩形 A 已选 | 效果 ▸ 纹理 ▸ 龟裂缝，查看后按 Esc | 窗口标题为龟裂缝。裂缝间距 15、裂缝深度 6、裂缝亮度 9。 | `ai:effect/Live PSAdapter_plugin_Crql`、`ai:menu/Live PSAdapter_plugin_Crql` |
| AI-GALLERY-033 | 红色矩形 A 已选 | 效果 ▸ 艺术效果 ▸ 塑料包装，查看后按 Esc | 窗口标题为塑料包装。高光强度 15、细节 9、平滑度 7。 | `ai:effect/Live PSAdapter_plugin_PlsW`、`ai:menu/Live PSAdapter_plugin_PlsW` |
| AI-GALLERY-034 | 红色矩形 A 已选 | 效果 ▸ 艺术效果 ▸ 壁画，查看后按 Esc | 窗口标题为壁画。画笔大小 2、画笔细节 8、纹理 1。 | `ai:effect/Live PSAdapter_plugin_Frsc`、`ai:menu/Live PSAdapter_plugin_Frsc` |
| AI-GALLERY-035 | 红色矩形 A 已选 | 效果 ▸ 艺术效果 ▸ 干画笔，查看后按 Esc | 窗口标题为干画笔。画笔大小 2、画笔细节 8、纹理 1。 | `ai:effect/Live PSAdapter_plugin_DryB`、`ai:menu/Live PSAdapter_plugin_DryB` |
| AI-GALLERY-036 | 红色矩形 A 已选 | 效果 ▸ 艺术效果 ▸ 底纹效果，查看后按 Esc | 窗口标题为底纹效果。画笔大小 6、纹理覆盖 16、纹理 画布、缩放 100%、凸现 4、光照 上、反相 关。 | `ai:effect/Live PSAdapter_plugin_Undr`、`ai:menu/Live PSAdapter_plugin_Undr` |
| AI-GALLERY-037 | 红色矩形 A 已选 | 效果 ▸ 艺术效果 ▸ 彩色铅笔，查看后按 Esc | 窗口标题为彩色铅笔。铅笔宽度 4、描边压力 8、纸张亮度 25。 | `ai:effect/Live PSAdapter_plugin_ClrP`、`ai:menu/Live PSAdapter_plugin_ClrP` |
| AI-GALLERY-038 | 红色矩形 A 已选 | 效果 ▸ 艺术效果 ▸ 木刻，查看后按 Esc | 窗口标题为木刻。色阶数 4、边缘简化度 4、边缘逼真度 2。 | `ai:effect/Live PSAdapter_plugin_Ct  `、`ai:menu/Live PSAdapter_plugin_Ct  ` |
| AI-GALLERY-039 | 红色矩形 A 已选 | 效果 ▸ 艺术效果 ▸ 水彩，查看后按 Esc | 窗口标题为水彩。画笔细节 9、阴影强度 1、纹理 1。 | `ai:effect/Live PSAdapter_plugin_Wtrc`、`ai:menu/Live PSAdapter_plugin_Wtrc` |
| AI-GALLERY-040 | 红色矩形 A 已选 | 效果 ▸ 艺术效果 ▸ 海报边缘，查看后按 Esc | 窗口标题为海报边缘。边缘厚度 2、边缘强度 1、海报化 2。 | `ai:effect/Live PSAdapter_plugin_PstE`、`ai:menu/Live PSAdapter_plugin_PstE` |
| AI-GALLERY-041 | 红色矩形 A 已选 | 效果 ▸ 艺术效果 ▸ 海绵，查看后按 Esc | 窗口标题为海绵。画笔大小 2、清晰度 12、平滑度 5。 | `ai:effect/Live PSAdapter_plugin_Spng`、`ai:menu/Live PSAdapter_plugin_Spng` |
| AI-GALLERY-042 | 红色矩形 A 已选 | 效果 ▸ 艺术效果 ▸ 涂抹棒，查看后按 Esc | 窗口标题为涂抹棒。描边长度 2、高光区域 0、强度 10。 | `ai:effect/Live PSAdapter_plugin_SmdS`、`ai:menu/Live PSAdapter_plugin_SmdS` |
| AI-GALLERY-043 | 红色矩形 A 已选 | 效果 ▸ 艺术效果 ▸ 粗糙蜡笔，查看后按 Esc | 窗口标题为粗糙蜡笔。描边长度 18、描边细节 5、纹理 画布、缩放 100%、凸现 20、光照 下、反相 关。 | `ai:effect/Live PSAdapter_plugin_RghP`、`ai:menu/Live PSAdapter_plugin_RghP` |
| AI-GALLERY-044 | 红色矩形 A 已选 | 效果 ▸ 艺术效果 ▸ 绘画涂抹，查看后按 Esc | 窗口标题为绘画涂抹。画笔大小 8、锐化程度 7、画笔类型 简单。 | `ai:effect/Live PSAdapter_plugin_PntD`、`ai:menu/Live PSAdapter_plugin_PntD` |
| AI-GALLERY-045 | 红色矩形 A 已选 | 效果 ▸ 艺术效果 ▸ 胶片颗粒，查看后按 Esc | 窗口标题为胶片颗粒。颗粒 4、高光区域 12、强度 4。 | `ai:effect/Live PSAdapter_plugin_FlmG`、`ai:menu/Live PSAdapter_plugin_FlmG` |
| AI-GALLERY-046 | 红色矩形 A 已选 | 效果 ▸ 艺术效果 ▸ 调色刀，查看后按 Esc | 窗口标题为调色刀。描边大小 25、描边细节 3、软化度 0。 | `ai:effect/Live PSAdapter_plugin_PltK`、`ai:menu/Live PSAdapter_plugin_PltK` |
| AI-GALLERY-047 | 红色矩形 A 已选 | 效果 ▸ 艺术效果 ▸ 霓虹灯光，查看后按 Esc | 窗口标题为霓虹灯光。发光大小 5、发光亮度 15、发光颜色 #0000FF。 | `ai:effect/Live PSAdapter_plugin_NGlw`、`ai:menu/Live PSAdapter_plugin_NGlw` |
| AI-GALLERY-048 | 红色矩形 A 已选 | 效果 ▸ 风格化 ▸ 照亮边缘，查看后按 Esc | 窗口标题为照亮边缘。边缘宽度 2、边缘亮度 6、平滑度 5。 | `ai:effect/Live PSAdapter_plugin_GlwE`、`ai:menu/Live PSAdapter_plugin_GlwE` |
| AI-GALLERY-049 | 直接从效果菜单打开效果画廊。宽 2556，高 1388。 | 从右下角内移 (−1022.67, −441.33) | 外框变为 1533.33 × 946.67。左边预览框缩小，中间类别和右侧参数列向左移。 | `ai:effect/Live PSAdapter_plugin_GEfc`、`ai:menu/Live PSAdapter_plugin_GEfc` |
| AI-GALLERY-050 | 外框 1533.33 × 946.67 | 从右下角再内移 (−860, −426.67) | 外框停在 904.67 × 582.67。预览区出现短横滚条，左下缩放仍是 100%。 | `ai:effect/Live PSAdapter_plugin_GEfc`、`ai:menu/Live PSAdapter_plugin_GEfc` |
| AI-GALLERY-051 | 外框 904.67 × 582.67 | 恢复原来窗口尺寸后按 Esc | 回到原文档，选中项仍为 A。 | `ai:effect/Live PSAdapter_plugin_GEfc`、`ai:menu/Live PSAdapter_plugin_GEfc` |

子控件没有单列清单 ID。

## 外观

| 状态 | 宽 × 高 | 本机截图名 | 原生字段字体高度 |
|---|---|---|---|
| 效果画廊 | 2556 × 1388 | effect-063.png | 12 |
| 扩散亮光 | 2556 × 1388 | effect-068.png | 12 |
| 海洋波纹 | 2556 × 1388 | effect-069.png | 12 |
| 玻璃 | 2556 × 1388 | effect-070.png | 12 |
| 喷溅 | 2556 × 1388 | effect-074.png | 12 |
| 喷色描边 | 2556 × 1388 | effect-075.png | 12 |
| 墨水轮廓 | 2556 × 1388 | effect-076.png | 12 |
| 强化的边缘 | 2556 × 1388 | effect-077.png | 12 |
| 成角的线条 | 2556 × 1388 | effect-078.png | 12 |
| 深色线条 | 2556 × 1388 | effect-079.png | 12 |
| 烟灰墨 | 2556 × 1388 | effect-080.png | 12 |
| 阴影线 | 2556 × 1388 | effect-081.png | 12 |
| 便条纸 | 2556 × 1388 | effect-082.png | 12 |
| 半调图案 | 2556 × 1388 | effect-083.png | 12 |
| 图章 | 2556 × 1388 | effect-084.png | 12 |
| 基底凸现 | 2556 × 1388 | effect-085.png | 12 |
| 影印 | 2556 × 1388 | effect-086.png | 12 |
| 撕边 | 2556 × 1388 | effect-087.png | 12 |
| 水彩画纸 | 2556 × 1388 | effect-088.png | 12 |
| 炭笔 | 2556 × 1388 | effect-089.png | 12 |
| 炭精笔 | 2556 × 1388 | effect-090.png | 12 |
| 石膏效果 | 2556 × 1388 | effect-091.png | 12 |
| 粉笔和炭笔 | 2556 × 1388 | effect-092.png | 12 |
| 绘图笔 | 2556 × 1388 | effect-093.png | 12 |
| 网状 | 2556 × 1388 | effect-094.png | 12 |
| 铬黄 | 2556 × 1388 | effect-095.png | 12 |
| 拼缀图 | 2556 × 1388 | effect-096.png | 12 |
| 染色玻璃 | 2556 × 1388 | effect-097.png | 12 |
| 纹理化 | 2556 × 1388 | effect-098.png | 12 |
| 颗粒 | 2556 × 1388 | effect-099.png | 12 |
| 马赛克拼贴 | 2556 × 1388 | effect-100.png | 12 |
| 龟裂缝 | 2556 × 1388 | effect-101.png | 12 |
| 塑料包装 | 2556 × 1388 | effect-102.png | 12 |
| 壁画 | 2556 × 1388 | effect-103.png | 12 |
| 干画笔 | 2556 × 1388 | effect-104.png | 12 |
| 底纹效果 | 2556 × 1388 | effect-105.png | 12 |
| 彩色铅笔 | 2556 × 1388 | effect-106.png | 12 |
| 木刻 | 2556 × 1388 | effect-107.png | 12 |
| 水彩 | 2556 × 1388 | effect-108.png | 12 |
| 海报边缘 | 2556 × 1388 | effect-109.png | 12 |
| 海绵 | 2556 × 1388 | effect-110.png | 12 |
| 涂抹棒 | 2556 × 1388 | effect-111.png | 12 |
| 粗糙蜡笔 | 2556 × 1388 | effect-112.png | 12 |
| 绘画涂抹 | 2556 × 1388 | effect-113.png | 12 |
| 胶片颗粒 | 2556 × 1388 | effect-114.png | 12 |
| 调色刀 | 2556 × 1388 | effect-115.png | 12 |
| 霓虹灯光 | 2556 × 1388 | effect-116.png | 12 |
| 照亮边缘 | 2556 × 1388 | effect-119.png | 12 |
| 平常 | 1533.33 × 946.67 | effect-063-normal-size.png | 12 |
| 向内拖后 | 904.67 × 582.67 | effect-063-small.png | 12 |

### 窗口布局

- 实测 RGB 1200 × 720 pt 单画板，选择 160 × 100 pt 的红色矩形路径 A。主文档缩放 47.06%。滤镜库的 100% 是独立的预览比例。每项都从效果菜单进入，读取后按 Esc 返回。
- 大窗宽 2556，高 1388，标题高 30。左侧预览外框约 (13.33, 36, 1988, 1338.67)，深灰底 #2B2B2B。红色矩形周围有棋盘格。底边依次是减、加、百分比下拉框和水平滚条。
- 中栏边界 x≈2007.33 至 2271.33。风格化、画笔描边、扭曲、素描、纹理、艺术效果从上往下排列。直接进入时全合起，行高 22，第一行字顶约 42.67。指定效果进入时对应类别展开，下面有缩略项。
- 右侧上方折叠图案约 (2284, 43.33, 14.67, 14)。确定按钮原生范围 (2308.67, 42, 206.67, 26)，取消在 y=76。滤镜下拉 (2298.67, 118, 200, 20)。参数区底 #323232。
- 普通滑块行的标签约从 x=2310 起。首个输入区 (2456.67, 151.33, 50, 14)，可见外框约 (2454, 148, 56, 20)。第二、三行分别向下移 42、84。底色 #292929，轨道 #555555，轨道宽约 204.67，高约 3.33。原生输入区和下拉框字体 NSimSun-18030，高 12。
- 纹理小组和下拉框采用不同的行距。玻璃、炭精笔、纹理化、底纹效果、粗糙蜡笔都带纹理选择和反相框，纹理框右侧还有小菜单。霓虹灯光第三项为蓝色方块。各项精确原生区域见 JSON 的 controls。
- 右下效果叠放列表起于约 (2285.33, 431.33)，选中行底色 #474747，左端有可见性按钮。底部是添加和删除。直接进入效果画廊，列表为空。从具体效果进入时列表首行显示效果名。
- 三种宽度里，确定和取消左边始终距右边 247.33。滤镜名下拉距右边 257.33。预览竖滚条距右边 573.33，中间分类竖滚条距右边 301.33，均宽 16。最窄时预览横滚条从 x=248.67 开始，仅宽 82.67。
- 效果菜单有上下两个“风格化”。照亮边缘位于下半部的 Photoshop 效果区。素描菜单写“铬黄”，进入后标题和滤镜列表写“铬黄渐变”。

### 逐效果的参数

每组沿用上表的入口编号。下表列原生控件矩形，含外框的字段和滑轨分别见 JSON 的 field 与 track。矩形单位为系统缩放 100% 的 px。初值来自进入该页时的实测，没有把它当作上下限。

英文为对照译名。截图和控件读数来自简体中文版。

| 入口编号 | 效果 | 控件 | 英文对照 | 初值 | 原生控件左、上、宽、高 | 是否可用 |
|---|---|---|---|---|---|---|
| AI-GALLERY-002 | 扩散亮光 | 粒度 | Graininess | 6 | 2456.67, 151.33, 50, 14 | 是 |
| AI-GALLERY-002 | 扩散亮光 | 发光量 | Glow Amount | 10 | 2456.67, 193.33, 50, 14 | 是 |
| AI-GALLERY-002 | 扩散亮光 | 清除数量 | Clear Amount | 15 | 2456.67, 235.33, 50, 14 | 是 |
| AI-GALLERY-003 | 海洋波纹 | 波纹大小 | Ripple Size | 9 | 2456.67, 151.33, 50, 14 | 是 |
| AI-GALLERY-003 | 海洋波纹 | 波纹幅度 | Ripple Magnitude | 9 | 2456.67, 193.33, 50, 14 | 是 |
| AI-GALLERY-004 | 玻璃 | 扭曲度 | Distortion | 5 | 2456.67, 151.33, 50, 14 | 是 |
| AI-GALLERY-004 | 玻璃 | 平滑度 | Smoothness | 3 | 2456.67, 193.33, 50, 14 | 是 |
| AI-GALLERY-004 | 玻璃 | 纹理 | Texture | 磨砂 | 2364.67, 234, 120, 20 | 是 |
| AI-GALLERY-004 | 玻璃 | 缩放 | Scaling | 100% | 2440.67, 269.33, 50, 14 | 是 |
| AI-GALLERY-004 | 玻璃 | 反相 | Invert | 关 | 2309.33, 308, 69.33, 16 | 是 |
| AI-GALLERY-005 | 喷溅 | 喷色半径 | Spray Radius | 10 | 2456.67, 151.33, 50, 14 | 是 |
| AI-GALLERY-005 | 喷溅 | 平滑度 | Smoothness | 5 | 2456.67, 193.33, 50, 14 | 是 |
| AI-GALLERY-006 | 喷色描边 | 描边长度 | Stroke Length | 12 | 2456.67, 151.33, 50, 14 | 是 |
| AI-GALLERY-006 | 喷色描边 | 喷色半径 | Spray Radius | 7 | 2456.67, 193.33, 50, 14 | 是 |
| AI-GALLERY-006 | 喷色描边 | 描边方向 | Stroke Direction | 右对角线 | 2383.33, 234, 131.33, 20 | 是 |
| AI-GALLERY-007 | 墨水轮廓 | 描边长度 | Stroke Length | 4 | 2456.67, 151.33, 50, 14 | 是 |
| AI-GALLERY-007 | 墨水轮廓 | 深色强度 | Dark Intensity | 20 | 2456.67, 193.33, 50, 14 | 是 |
| AI-GALLERY-007 | 墨水轮廓 | 光照强度 | Light Intensity | 10 | 2456.67, 235.33, 50, 14 | 是 |
| AI-GALLERY-008 | 强化的边缘 | 边缘宽度 | Edge Width | 2 | 2456.67, 151.33, 50, 14 | 是 |
| AI-GALLERY-008 | 强化的边缘 | 边缘亮度 | Edge Brightness | 38 | 2456.67, 193.33, 50, 14 | 是 |
| AI-GALLERY-008 | 强化的边缘 | 平滑度 | Smoothness | 5 | 2456.67, 235.33, 50, 14 | 是 |
| AI-GALLERY-009 | 成角的线条 | 方向平衡 | Direction Balance | 50 | 2456.67, 151.33, 50, 14 | 是 |
| AI-GALLERY-009 | 成角的线条 | 描边长度 | Stroke Length | 15 | 2456.67, 193.33, 50, 14 | 是 |
| AI-GALLERY-009 | 成角的线条 | 锐化程度 | Sharpness | 3 | 2456.67, 235.33, 50, 14 | 是 |
| AI-GALLERY-010 | 深色线条 | 平衡 | Balance | 5 | 2456.67, 151.33, 50, 14 | 是 |
| AI-GALLERY-010 | 深色线条 | 黑色强度 | Black Intensity | 6 | 2456.67, 193.33, 50, 14 | 是 |
| AI-GALLERY-010 | 深色线条 | 白色强度 | White Intensity | 2 | 2456.67, 235.33, 50, 14 | 是 |
| AI-GALLERY-011 | 烟灰墨 | 描边宽度 | Stroke Width | 10 | 2456.67, 151.33, 50, 14 | 是 |
| AI-GALLERY-011 | 烟灰墨 | 描边压力 | Stroke Pressure | 2 | 2456.67, 193.33, 50, 14 | 是 |
| AI-GALLERY-011 | 烟灰墨 | 对比度 | Contrast | 16 | 2456.67, 235.33, 50, 14 | 是 |
| AI-GALLERY-012 | 阴影线 | 描边长度 | Stroke Length | 9 | 2456.67, 151.33, 50, 14 | 是 |
| AI-GALLERY-012 | 阴影线 | 锐化程度 | Sharpness | 6 | 2456.67, 193.33, 50, 14 | 是 |
| AI-GALLERY-012 | 阴影线 | 强度 | Intensity | 1 | 2456.67, 235.33, 50, 14 | 是 |
| AI-GALLERY-013 | 便条纸 | 图像平衡 | Image Balance | 25 | 2456.67, 151.33, 50, 14 | 是 |
| AI-GALLERY-013 | 便条纸 | 粒度 | Graininess | 10 | 2456.67, 193.33, 50, 14 | 是 |
| AI-GALLERY-013 | 便条纸 | 凸现 | Relief | 11 | 2456.67, 235.33, 50, 14 | 是 |
| AI-GALLERY-014 | 半调图案 | 大小 | Size | 1 | 2456.67, 151.33, 50, 14 | 是 |
| AI-GALLERY-014 | 半调图案 | 对比度 | Contrast | 5 | 2456.67, 193.33, 50, 14 | 是 |
| AI-GALLERY-014 | 半调图案 | 图案类型 | Pattern Type | 网点 | 2383.33, 234, 131.33, 20 | 是 |
| AI-GALLERY-015 | 图章 | 明/暗平衡 | Light / Dark Balance | 25 | 2456.67, 151.33, 50, 14 | 是 |
| AI-GALLERY-015 | 图章 | 平滑度 | Smoothness | 5 | 2456.67, 193.33, 50, 14 | 是 |
| AI-GALLERY-016 | 基底凸现 | 细节 | Detail | 13 | 2456.67, 151.33, 50, 14 | 是 |
| AI-GALLERY-016 | 基底凸现 | 平滑度 | Smoothness | 3 | 2456.67, 193.33, 50, 14 | 是 |
| AI-GALLERY-016 | 基底凸现 | 光照 | Light | 下 | 2359.33, 234, 155.33, 20 | 是 |
| AI-GALLERY-017 | 影印 | 细节 | Detail | 7 | 2456.67, 151.33, 50, 14 | 是 |
| AI-GALLERY-017 | 影印 | 暗度 | Darkness | 8 | 2456.67, 193.33, 50, 14 | 是 |
| AI-GALLERY-018 | 撕边 | 图像平衡 | Image Balance | 25 | 2456.67, 151.33, 50, 14 | 是 |
| AI-GALLERY-018 | 撕边 | 平滑度 | Smoothness | 11 | 2456.67, 193.33, 50, 14 | 是 |
| AI-GALLERY-018 | 撕边 | 对比度 | Contrast | 17 | 2456.67, 235.33, 50, 14 | 是 |
| AI-GALLERY-019 | 水彩画纸 | 纤维长度 | Fiber Length | 15 | 2456.67, 151.33, 50, 14 | 是 |
| AI-GALLERY-019 | 水彩画纸 | 亮度 | Brightness | 60 | 2456.67, 193.33, 50, 14 | 是 |
| AI-GALLERY-019 | 水彩画纸 | 对比度 | Contrast | 80 | 2456.67, 235.33, 50, 14 | 是 |
| AI-GALLERY-020 | 炭笔 | 炭笔粗细 | Charcoal Thickness | 1 | 2456.67, 151.33, 50, 14 | 是 |
| AI-GALLERY-020 | 炭笔 | 细节 | Detail | 5 | 2456.67, 193.33, 50, 14 | 是 |
| AI-GALLERY-020 | 炭笔 | 明/暗平衡 | Light / Dark Balance | 50 | 2456.67, 235.33, 50, 14 | 是 |
| AI-GALLERY-021 | 炭精笔 | 前景色阶 | Foreground Level | 11 | 2456.67, 151.33, 50, 14 | 是 |
| AI-GALLERY-021 | 炭精笔 | 背景色阶 | Background Level | 7 | 2456.67, 193.33, 50, 14 | 是 |
| AI-GALLERY-021 | 炭精笔 | 纹理 | Texture | 画布 | 2364.67, 234, 120, 20 | 是 |
| AI-GALLERY-021 | 炭精笔 | 缩放 | Scaling | 100% | 2440.67, 269.33, 50, 14 | 是 |
| AI-GALLERY-021 | 炭精笔 | 凸现 | Relief | 4 | 2440.67, 311.33, 50, 14 | 是 |
| AI-GALLERY-021 | 炭精笔 | 光照 | Light | 上 | 2377.33, 352, 120, 20 | 是 |
| AI-GALLERY-021 | 炭精笔 | 反相 | Invert | 关 | 2309.33, 384, 69.33, 16 | 是 |
| AI-GALLERY-022 | 石膏效果 | 图像平衡 | Image Balance | 20 | 2456.67, 151.33, 50, 14 | 是 |
| AI-GALLERY-022 | 石膏效果 | 平滑度 | Smoothness | 2 | 2456.67, 193.33, 50, 14 | 是 |
| AI-GALLERY-022 | 石膏效果 | 光照 | Light | 上 | 2359.33, 234, 155.33, 20 | 是 |
| AI-GALLERY-023 | 粉笔和炭笔 | 炭笔区 | Charcoal Area | 6 | 2456.67, 151.33, 50, 14 | 是 |
| AI-GALLERY-023 | 粉笔和炭笔 | 粉笔区 | Chalk Area | 6 | 2456.67, 193.33, 50, 14 | 是 |
| AI-GALLERY-023 | 粉笔和炭笔 | 描边压力 | Stroke Pressure | 1 | 2456.67, 235.33, 50, 14 | 是 |
| AI-GALLERY-024 | 绘图笔 | 描边长度 | Stroke Length | 15 | 2456.67, 151.33, 50, 14 | 是 |
| AI-GALLERY-024 | 绘图笔 | 明/暗平衡 | Light / Dark Balance | 50 | 2456.67, 193.33, 50, 14 | 是 |
| AI-GALLERY-024 | 绘图笔 | 描边方向 | Stroke Direction | 右对角线 | 2383.33, 234, 131.33, 20 | 是 |
| AI-GALLERY-025 | 网状 | 浓度 | Density | 12 | 2456.67, 151.33, 50, 14 | 是 |
| AI-GALLERY-025 | 网状 | 前景色阶 | Foreground Level | 40 | 2456.67, 193.33, 50, 14 | 是 |
| AI-GALLERY-025 | 网状 | 背景色阶 | Background Level | 5 | 2456.67, 235.33, 50, 14 | 是 |
| AI-GALLERY-026 | 铬黄 | 细节 | Detail | 4 | 2456.67, 151.33, 50, 14 | 是 |
| AI-GALLERY-026 | 铬黄 | 平滑度 | Smoothness | 7 | 2456.67, 193.33, 50, 14 | 是 |
| AI-GALLERY-027 | 拼缀图 | 方形大小 | Square Size | 4 | 2456.67, 151.33, 50, 14 | 是 |
| AI-GALLERY-027 | 拼缀图 | 凸现 | Relief | 8 | 2456.67, 193.33, 50, 14 | 是 |
| AI-GALLERY-028 | 染色玻璃 | 单元格大小 | Cell Size | 10 | 2456.67, 151.33, 50, 14 | 是 |
| AI-GALLERY-028 | 染色玻璃 | 边框粗细 | Border Thickness | 4 | 2456.67, 193.33, 50, 14 | 是 |
| AI-GALLERY-028 | 染色玻璃 | 光照强度 | Light Intensity | 3 | 2456.67, 235.33, 50, 14 | 是 |
| AI-GALLERY-029 | 纹理化 | 纹理 | Texture | 画布 | 2364.67, 150, 120, 20 | 是 |
| AI-GALLERY-029 | 纹理化 | 缩放 | Scaling | 100% | 2440.67, 185.33, 50, 14 | 是 |
| AI-GALLERY-029 | 纹理化 | 凸现 | Relief | 4 | 2440.67, 227.33, 50, 14 | 是 |
| AI-GALLERY-029 | 纹理化 | 光照 | Light | 上 | 2377.33, 268, 120, 20 | 是 |
| AI-GALLERY-029 | 纹理化 | 反相 | Invert | 关 | 2309.33, 300, 69.33, 16 | 是 |
| AI-GALLERY-030 | 颗粒 | 强度 | Intensity | 20 | 2456.67, 151.33, 50, 14 | 是 |
| AI-GALLERY-030 | 颗粒 | 对比度 | Contrast | 53 | 2456.67, 193.33, 50, 14 | 是 |
| AI-GALLERY-030 | 颗粒 | 颗粒类型 | Grain Type | 常规 | 2383.33, 234, 131.33, 20 | 是 |
| AI-GALLERY-031 | 马赛克拼贴 | 拼贴大小 | Tile Size | 12 | 2456.67, 151.33, 50, 14 | 是 |
| AI-GALLERY-031 | 马赛克拼贴 | 缝隙宽度 | Grout Width | 3 | 2456.67, 193.33, 50, 14 | 是 |
| AI-GALLERY-031 | 马赛克拼贴 | 加亮缝隙 | Lighten Grout | 9 | 2456.67, 235.33, 50, 14 | 是 |
| AI-GALLERY-032 | 龟裂缝 | 裂缝间距 | Crack Spacing | 15 | 2456.67, 151.33, 50, 14 | 是 |
| AI-GALLERY-032 | 龟裂缝 | 裂缝深度 | Crack Depth | 6 | 2456.67, 193.33, 50, 14 | 是 |
| AI-GALLERY-032 | 龟裂缝 | 裂缝亮度 | Crack Brightness | 9 | 2456.67, 235.33, 50, 14 | 是 |
| AI-GALLERY-033 | 塑料包装 | 高光强度 | Highlight Intensity | 15 | 2456.67, 151.33, 50, 14 | 是 |
| AI-GALLERY-033 | 塑料包装 | 细节 | Detail | 9 | 2456.67, 193.33, 50, 14 | 是 |
| AI-GALLERY-033 | 塑料包装 | 平滑度 | Smoothness | 7 | 2456.67, 235.33, 50, 14 | 是 |
| AI-GALLERY-034 | 壁画 | 画笔大小 | Brush Size | 2 | 2456.67, 151.33, 50, 14 | 是 |
| AI-GALLERY-034 | 壁画 | 画笔细节 | Brush Detail | 8 | 2456.67, 193.33, 50, 14 | 是 |
| AI-GALLERY-034 | 壁画 | 纹理 | Texture | 1 | 2456.67, 235.33, 50, 14 | 是 |
| AI-GALLERY-035 | 干画笔 | 画笔大小 | Brush Size | 2 | 2456.67, 151.33, 50, 14 | 是 |
| AI-GALLERY-035 | 干画笔 | 画笔细节 | Brush Detail | 8 | 2456.67, 193.33, 50, 14 | 是 |
| AI-GALLERY-035 | 干画笔 | 纹理 | Texture | 1 | 2456.67, 235.33, 50, 14 | 是 |
| AI-GALLERY-036 | 底纹效果 | 画笔大小 | Brush Size | 6 | 2456.67, 151.33, 50, 14 | 是 |
| AI-GALLERY-036 | 底纹效果 | 纹理覆盖 | Texture Coverage | 16 | 2456.67, 193.33, 50, 14 | 是 |
| AI-GALLERY-036 | 底纹效果 | 纹理 | Texture | 画布 | 2364.67, 234, 120, 20 | 是 |
| AI-GALLERY-036 | 底纹效果 | 缩放 | Scaling | 100% | 2440.67, 269.33, 50, 14 | 是 |
| AI-GALLERY-036 | 底纹效果 | 凸现 | Relief | 4 | 2440.67, 311.33, 50, 14 | 是 |
| AI-GALLERY-036 | 底纹效果 | 光照 | Light | 上 | 2377.33, 352, 120, 20 | 是 |
| AI-GALLERY-036 | 底纹效果 | 反相 | Invert | 关 | 2309.33, 384, 69.33, 16 | 是 |
| AI-GALLERY-037 | 彩色铅笔 | 铅笔宽度 | Pencil Width | 4 | 2456.67, 151.33, 50, 14 | 是 |
| AI-GALLERY-037 | 彩色铅笔 | 描边压力 | Stroke Pressure | 8 | 2456.67, 193.33, 50, 14 | 是 |
| AI-GALLERY-037 | 彩色铅笔 | 纸张亮度 | Paper Brightness | 25 | 2456.67, 235.33, 50, 14 | 是 |
| AI-GALLERY-038 | 木刻 | 色阶数 | Number of Levels | 4 | 2456.67, 151.33, 50, 14 | 是 |
| AI-GALLERY-038 | 木刻 | 边缘简化度 | Edge Simplicity | 4 | 2456.67, 193.33, 50, 14 | 是 |
| AI-GALLERY-038 | 木刻 | 边缘逼真度 | Edge Fidelity | 2 | 2456.67, 235.33, 50, 14 | 是 |
| AI-GALLERY-039 | 水彩 | 画笔细节 | Brush Detail | 9 | 2456.67, 151.33, 50, 14 | 是 |
| AI-GALLERY-039 | 水彩 | 阴影强度 | Shadow Intensity | 1 | 2456.67, 193.33, 50, 14 | 是 |
| AI-GALLERY-039 | 水彩 | 纹理 | Texture | 1 | 2456.67, 235.33, 50, 14 | 是 |
| AI-GALLERY-040 | 海报边缘 | 边缘厚度 | Edge Thickness | 2 | 2456.67, 151.33, 50, 14 | 是 |
| AI-GALLERY-040 | 海报边缘 | 边缘强度 | Edge Intensity | 1 | 2456.67, 193.33, 50, 14 | 是 |
| AI-GALLERY-040 | 海报边缘 | 海报化 | Posterization | 2 | 2456.67, 235.33, 50, 14 | 是 |
| AI-GALLERY-041 | 海绵 | 画笔大小 | Brush Size | 2 | 2456.67, 151.33, 50, 14 | 是 |
| AI-GALLERY-041 | 海绵 | 清晰度 | Sharpness | 12 | 2456.67, 193.33, 50, 14 | 是 |
| AI-GALLERY-041 | 海绵 | 平滑度 | Smoothness | 5 | 2456.67, 235.33, 50, 14 | 是 |
| AI-GALLERY-042 | 涂抹棒 | 描边长度 | Stroke Length | 2 | 2456.67, 151.33, 50, 14 | 是 |
| AI-GALLERY-042 | 涂抹棒 | 高光区域 | Highlight Area | 0 | 2456.67, 193.33, 50, 14 | 是 |
| AI-GALLERY-042 | 涂抹棒 | 强度 | Intensity | 10 | 2456.67, 235.33, 50, 14 | 是 |
| AI-GALLERY-043 | 粗糙蜡笔 | 描边长度 | Stroke Length | 18 | 2456.67, 151.33, 50, 14 | 是 |
| AI-GALLERY-043 | 粗糙蜡笔 | 描边细节 | Stroke Detail | 5 | 2456.67, 193.33, 50, 14 | 是 |
| AI-GALLERY-043 | 粗糙蜡笔 | 纹理 | Texture | 画布 | 2364.67, 234, 120, 20 | 是 |
| AI-GALLERY-043 | 粗糙蜡笔 | 缩放 | Scaling | 100% | 2440.67, 269.33, 50, 14 | 是 |
| AI-GALLERY-043 | 粗糙蜡笔 | 凸现 | Relief | 20 | 2440.67, 311.33, 50, 14 | 是 |
| AI-GALLERY-043 | 粗糙蜡笔 | 光照 | Light | 下 | 2377.33, 352, 120, 20 | 是 |
| AI-GALLERY-043 | 粗糙蜡笔 | 反相 | Invert | 关 | 2309.33, 384, 69.33, 16 | 是 |
| AI-GALLERY-044 | 绘画涂抹 | 画笔大小 | Brush Size | 8 | 2456.67, 151.33, 50, 14 | 是 |
| AI-GALLERY-044 | 绘画涂抹 | 锐化程度 | Sharpness | 7 | 2456.67, 193.33, 50, 14 | 是 |
| AI-GALLERY-044 | 绘画涂抹 | 画笔类型 | Brush Type | 简单 | 2383.33, 234, 131.33, 20 | 是 |
| AI-GALLERY-045 | 胶片颗粒 | 颗粒 | Grain | 4 | 2456.67, 151.33, 50, 14 | 是 |
| AI-GALLERY-045 | 胶片颗粒 | 高光区域 | Highlight Area | 12 | 2456.67, 193.33, 50, 14 | 是 |
| AI-GALLERY-045 | 胶片颗粒 | 强度 | Intensity | 4 | 2456.67, 235.33, 50, 14 | 是 |
| AI-GALLERY-046 | 调色刀 | 描边大小 | Stroke Size | 25 | 2456.67, 151.33, 50, 14 | 是 |
| AI-GALLERY-046 | 调色刀 | 描边细节 | Stroke Detail | 3 | 2456.67, 193.33, 50, 14 | 是 |
| AI-GALLERY-046 | 调色刀 | 软化度 | Softness | 0 | 2456.67, 235.33, 50, 14 | 是 |
| AI-GALLERY-047 | 霓虹灯光 | 发光大小 | Glow Size | 5 | 2456.67, 151.33, 50, 14 | 是 |
| AI-GALLERY-047 | 霓虹灯光 | 发光亮度 | Glow Brightness | 15 | 2456.67, 193.33, 50, 14 | 是 |
| AI-GALLERY-047 | 霓虹灯光 | 发光颜色 | Glow Color | #0000FF | 2377.33, 234, 32, 32 | 是 |
| AI-GALLERY-048 | 照亮边缘 | 边缘宽度 | Edge Width | 2 | 2456.67, 151.33, 50, 14 | 是 |
| AI-GALLERY-048 | 照亮边缘 | 边缘亮度 | Edge Brightness | 6 | 2456.67, 193.33, 50, 14 | 是 |
| AI-GALLERY-048 | 照亮边缘 | 平滑度 | Smoothness | 5 | 2456.67, 235.33, 50, 14 | 是 |
