# 滤镜库参数下拉框 · Filter Gallery

Photoshop 27.3.1 · Windows 11 专业版 26200 · 简体中文 · 2026-12-27。实测 16 条。

[滤镜库](gallery-effects.md) 12 项滤镜共 16 个参数下拉框、95 行。RGB 8 位普通像素层，无选区。打开各滤镜后单击下拉箭头，核对展开前、展开时和 Esc 收起后的索引。取消退出滤镜库，历史记录不变。未改选项。英文项名为译名，JSON 从 0 计行。

所有列表左边、右边与原框对齐，上边紧贴原框下沿。100% 像素。单击坐标和 origin 相对屏幕，控件和文字边界相对列表。列表字体接口返回 NSimSun-18030，高 12 px。每行 16 px。实测边框 #0078D7，底色 #FFFFFF，选中底色 #0F64D2。选中色块右边比系统行框少 1 物理像素。首行色块高 23 物理像素，其他已选行高 24 物理像素且比行框上移 1 物理像素。JSON 的 selectedRect 单独记录色块。

[gallery-lists.json](gallery-lists.json) 与下表同序。

| 编号 | 前提 | 操作 | 结果 |
| --- | --- | --- | --- |
| PS-GALLERYLIST-001 | 喷色描边 · Sprayed Strokes，描边方向 · Stroke Direction | 单击屏幕 (2509.33, 246.0)，按 Esc 收起 | 共 4 行。展开与收起后均选第 1 行“右对角线”。 |
| PS-GALLERYLIST-002 | 玻璃 · Glass，纹理 · Texture | 单击屏幕 (2479.33, 246.0)，按 Esc 收起 | 共 4 行。展开与收起后均选第 3 行“磨砂”。 |
| PS-GALLERYLIST-003 | 半调图案 · Halftone Pattern，图案类型 · Pattern Type | 单击屏幕 (2509.33, 246.0)，按 Esc 收起 | 共 3 行。展开与收起后均选第 2 行“网点”。 |
| PS-GALLERYLIST-004 | 绘图笔 · Graphic Pen，描边方向 · Stroke Direction | 单击屏幕 (2509.33, 246.0)，按 Esc 收起 | 共 4 行。展开与收起后均选第 1 行“右对角线”。 |
| PS-GALLERYLIST-005 | 基底凸现 · Bas Relief，光照 · Light | 单击屏幕 (2509.33, 246.0)，按 Esc 收起 | 共 8 行。展开与收起后均选第 1 行“下”。 |
| PS-GALLERYLIST-006 | 石膏效果 · Plaster，光照 · Light | 单击屏幕 (2509.33, 246.0)，按 Esc 收起 | 共 8 行。展开与收起后均选第 5 行“上”。 |
| PS-GALLERYLIST-007 | 炭精笔 · Conté Crayon，纹理 · Texture | 单击屏幕 (2479.33, 246.0)，按 Esc 收起 | 共 4 行。展开与收起后均选第 3 行“画布”。 |
| PS-GALLERYLIST-008 | 炭精笔 · Conté Crayon，光照 · Light | 单击屏幕 (2492.0, 364.0)，按 Esc 收起 | 共 8 行。展开与收起后均选第 5 行“上”。 |
| PS-GALLERYLIST-009 | 颗粒 · Grain，颗粒类型 · Grain Type | 单击屏幕 (2509.33, 246.0)，按 Esc 收起 | 共 10 行。展开与收起后均选第 1 行“常规”。 |
| PS-GALLERYLIST-010 | 纹理化 · Texturizer，纹理 · Texture | 单击屏幕 (2479.33, 162.0)，按 Esc 收起 | 共 4 行。展开与收起后均选第 3 行“画布”。 |
| PS-GALLERYLIST-011 | 纹理化 · Texturizer，光照 · Light | 单击屏幕 (2492.0, 280.0)，按 Esc 收起 | 共 8 行。展开与收起后均选第 5 行“上”。 |
| PS-GALLERYLIST-012 | 粗糙蜡笔 · Rough Pastels，纹理 · Texture | 单击屏幕 (2479.33, 246.0)，按 Esc 收起 | 共 4 行。展开与收起后均选第 3 行“画布”。 |
| PS-GALLERYLIST-013 | 粗糙蜡笔 · Rough Pastels，光照 · Light | 单击屏幕 (2492.0, 364.0)，按 Esc 收起 | 共 8 行。展开与收起后均选第 1 行“下”。 |
| PS-GALLERYLIST-014 | 底纹效果 · Underpainting，纹理 · Texture | 单击屏幕 (2479.33, 246.0)，按 Esc 收起 | 共 4 行。展开与收起后均选第 3 行“画布”。 |
| PS-GALLERYLIST-015 | 底纹效果 · Underpainting，光照 · Light | 单击屏幕 (2492.0, 364.0)，按 Esc 收起 | 共 8 行。展开与收起后均选第 5 行“上”。 |
| PS-GALLERYLIST-016 | 绘画涂抹 · Paint Daubs，画笔类型 · Brush Type | 单击屏幕 (2509.33, 246.0)，按 Esc 收起 | 共 6 行。展开与收起后均选第 1 行“简单”。 |

覆盖 `ps:filter/filter-d507`、`ps:menu/filter-d507`、`ps:menu/filter-d486`、`ps:filter/filter-d528`、`ps:menu/filter-d528`、`ps:filter/filter-d548`、`ps:menu/filter-d548`、`ps:filter/filter-d552`、`ps:menu/filter-d552`、`ps:filter/filter-d553`、`ps:menu/filter-d553`、`ps:filter/filter-d554`、`ps:menu/filter-d554`、`ps:filter/filter-d558`、`ps:menu/filter-d558`、`ps:filter/filter-d564`、`ps:menu/filter-d564`、`ps:filter/filter-d568`、`ps:menu/filter-d568`、`ps:filter/filter-d585`、`ps:menu/filter-d585`、`ps:filter/filter-d586`、`ps:menu/filter-d586`、`ps:filter/filter-d591`、`ps:menu/filter-d591`。

## 展开顺序

✓ 表示初始选中。玻璃和炭精笔的“纹理”都选中第三行，文本各为磨砂和画布。

| 编号 | 滤镜与字段 | 宽 × 高（px） | 自上而下 |
| --- | --- | --- | --- |
| PS-GALLERYLIST-001 | 喷色描边 · 描边方向 | 131.33 × 65.33 | ✓ 右对角线、水平、左对角线、垂直 |
| PS-GALLERYLIST-002 | 玻璃 · 纹理 | 120.0 × 65.33 | 块状、画布、✓ 磨砂、小镜头 |
| PS-GALLERYLIST-003 | 半调图案 · 图案类型 | 131.33 × 49.33 | 圆形、✓ 网点、直线 |
| PS-GALLERYLIST-004 | 绘图笔 · 描边方向 | 131.33 × 65.33 | ✓ 右对角线、水平、左对角线、垂直 |
| PS-GALLERYLIST-005 | 基底凸现 · 光照 | 155.33 × 129.33 | ✓ 下、左下、左、左上、上、右上、右、右下 |
| PS-GALLERYLIST-006 | 石膏效果 · 光照 | 155.33 × 129.33 | 下、左下、左、左上、✓ 上、右上、右、右下 |
| PS-GALLERYLIST-007 | 炭精笔 · 纹理 | 120.0 × 65.33 | 砖形、粗麻布、✓ 画布、砂岩 |
| PS-GALLERYLIST-008 | 炭精笔 · 光照 | 120.0 × 129.33 | 下、左下、左、左上、✓ 上、右上、右、右下 |
| PS-GALLERYLIST-009 | 颗粒 · 颗粒类型 | 131.33 × 161.33 | ✓ 常规、柔和、喷洒、结块、强反差、扩大、点刻、水平、垂直、斑点 |
| PS-GALLERYLIST-010 | 纹理化 · 纹理 | 120.0 × 65.33 | 砖形、粗麻布、✓ 画布、砂岩 |
| PS-GALLERYLIST-011 | 纹理化 · 光照 | 120.0 × 129.33 | 下、左下、左、左上、✓ 上、右上、右、右下 |
| PS-GALLERYLIST-012 | 粗糙蜡笔 · 纹理 | 120.0 × 65.33 | 砖形、粗麻布、✓ 画布、砂岩 |
| PS-GALLERYLIST-013 | 粗糙蜡笔 · 光照 | 120.0 × 129.33 | ✓ 下、左下、左、左上、上、右上、右、右下 |
| PS-GALLERYLIST-014 | 底纹效果 · 纹理 | 120.0 × 65.33 | 砖形、粗麻布、✓ 画布、砂岩 |
| PS-GALLERYLIST-015 | 底纹效果 · 光照 | 120.0 × 129.33 | 下、左下、左、左上、✓ 上、右上、右、右下 |
| PS-GALLERYLIST-016 | 绘画涂抹 · 画笔类型 | 131.33 × 97.33 | ✓ 简单、未处理光照、未处理深色、宽锐化、宽模糊、火花 |
