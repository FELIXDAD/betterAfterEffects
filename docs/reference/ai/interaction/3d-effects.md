# 3D 和材质的五个效果入口（3D and Materials Effects）

Illustrator 2026 30.1.0（136R） · Windows 11 专业版 26200 x64 · 简体中文 · 3840 × 2160，150% · 2026-12-27

10 条记录。实测五项的初始面板、菜单变名和一次撤销。未测下滚区、参数范围和渲染输出。未访问在线资源。

坐标和尺寸均为系统缩放 100% 的 px，由实测物理像素除以 1.5，保留至多两位小数。矩形为左、上、宽、高。以各截图左上角为原点。画布缩放不影响界面读数。 [结构化数据](3d-effects.json) 逐状态列出原生文本框和可见内容分组。可见内容为像素边界，点击热区另测。

## 复测

| 编号 | 起始状态 | 操作 | 结果 | 清单 ID |
|---|---|---|---|---|
| AI-FX3D-001 | 1200 × 720 pt RGB，画布 47.06%。选中红色 160 × 100 pt 矩形，3D 面板关闭 | 点效果 ▸ 3D 和材质 ▸ 凸出和斜角... | 直接打开 3D 和材质浮窗。对象页选凸出，深度 50 pt，斜角关。效果菜单前两行变为「应用“凸出和斜角”、凸出和斜角...」。编辑菜单出现还原“3D 和材质”。 | `ai:effect/Live Adobe Geometry3D Extrude`、`ai:menu/Live Adobe Geometry3D Extrude`、`ai:panel/Adobe 3D Panel`、`ai:menu/undo` |
| AI-FX3D-002 | 凸出和斜角刚打开，未改参数 | 右击标签关闭选项卡组，按一次 Ctrl+Z | 重做项变为“3D 和材质”。矩形仍选中，路径的四个锚点和 160 × 100 pt 尺寸不变。 | `ai:effect/Live Adobe Geometry3D Extrude`、`ai:menu/Live Adobe Geometry3D Extrude`、`ai:panel/Adobe 3D Panel`、`ai:menu/undo`、`ai:menu/redo` |
| AI-FX3D-003 | 1200 × 720 pt RGB，画布 47.06%。选中红色 160 × 100 pt 矩形，3D 面板关闭 | 点效果 ▸ 3D 和材质 ▸ 绕转... | 直接打开 3D 和材质浮窗。对象页选绕转，360°，从左边偏移 0 pt。效果菜单前两行变为「应用“绕转”、绕转...」。编辑菜单出现还原“3D 和材质”。 | `ai:effect/Live Adobe Geometry3D Revolve`、`ai:menu/Live Adobe Geometry3D Revolve`、`ai:panel/Adobe 3D Panel`、`ai:menu/undo` |
| AI-FX3D-004 | 绕转刚打开，未改参数 | 右击标签关闭选项卡组，按一次 Ctrl+Z | 重做项变为“3D 和材质”。矩形仍选中，路径的四个锚点和 160 × 100 pt 尺寸不变。 | `ai:effect/Live Adobe Geometry3D Revolve`、`ai:menu/Live Adobe Geometry3D Revolve`、`ai:panel/Adobe 3D Panel`、`ai:menu/undo`、`ai:menu/redo` |
| AI-FX3D-005 | 1200 × 720 pt RGB，画布 47.06%。选中红色 160 × 100 pt 矩形，3D 面板关闭 | 点效果 ▸ 3D 和材质 ▸ 膨胀... | 直接打开 3D 和材质浮窗。对象页选膨胀，深度 10 pt，体积 100%。效果菜单前两行变为「应用“膨胀”、膨胀...」。编辑菜单出现还原“3D 和材质”。 | `ai:effect/Live Adobe Geometry3D Inflate`、`ai:menu/Live Adobe Geometry3D Inflate`、`ai:panel/Adobe 3D Panel`、`ai:menu/undo` |
| AI-FX3D-006 | 膨胀刚打开，未改参数 | 右击标签关闭选项卡组，按一次 Ctrl+Z | 重做项变为“3D 和材质”。矩形仍选中，路径的四个锚点和 160 × 100 pt 尺寸不变。 | `ai:effect/Live Adobe Geometry3D Inflate`、`ai:menu/Live Adobe Geometry3D Inflate`、`ai:panel/Adobe 3D Panel`、`ai:menu/undo`、`ai:menu/redo` |
| AI-FX3D-007 | 1200 × 720 pt RGB，画布 47.06%。选中红色 160 × 100 pt 矩形，3D 面板关闭 | 点效果 ▸ 3D 和材质 ▸ 旋转... | 直接打开 3D 和材质浮窗。对象页选平面，旋转区已展开，端点和斜角灰显。效果菜单前两行变为「应用“旋转”、旋转...」。编辑菜单出现还原“3D 和材质”。 | `ai:effect/Live Adobe Geometry3D Rotate`、`ai:menu/Live Adobe Geometry3D Rotate`、`ai:panel/Adobe 3D Panel`、`ai:menu/undo` |
| AI-FX3D-008 | 旋转刚打开，未改参数 | 右击标签关闭选项卡组，按一次 Ctrl+Z | 重做项变为“3D 和材质”。矩形仍选中，路径的四个锚点和 160 × 100 pt 尺寸不变。 | `ai:effect/Live Adobe Geometry3D Rotate`、`ai:menu/Live Adobe Geometry3D Rotate`、`ai:panel/Adobe 3D Panel`、`ai:menu/undo`、`ai:menu/redo` |
| AI-FX3D-009 | 1200 × 720 pt RGB，画布 47.06%。选中红色 160 × 100 pt 矩形，3D 面板关闭 | 点效果 ▸ 3D 和材质 ▸ 材质... | 直接打开 3D 和材质浮窗。直接到材质页。属性列表选中默认材质。效果菜单前两行变为「应用“材质”、材质...」。编辑菜单出现还原“3D 和材质”。 | `ai:effect/Live Adobe Geometry3D Materials`、`ai:menu/Live Adobe Geometry3D Materials`、`ai:panel/Adobe 3D Panel`、`ai:menu/undo` |
| AI-FX3D-010 | 材质刚打开，未改参数 | 右击标签关闭选项卡组，按一次 Ctrl+Z | 重做项变为“3D 和材质”。矩形仍选中，路径的四个锚点和 160 × 100 pt 尺寸不变。 | `ai:effect/Live Adobe Geometry3D Materials`、`ai:menu/Live Adobe Geometry3D Materials`、`ai:panel/Adobe 3D Panel`、`ai:menu/undo`、`ai:menu/redo` |

子控件没有单列清单 ID。

## 外观

| 状态 | 宽 × 高 | 本机截图名 | 原生字段字体高度 |
|---|---|---|---|
| 凸出和斜角 | 242 × 501.33 | effect-004.png | 12 |
| 绕转 | 242 × 501.33 | effect-005.png | 12 |
| 膨胀 | 242 × 501.33 | effect-006.png | 12 |
| 旋转 | 242 × 501.33 | effect-007.png | 12 |
| 材质 | 242 × 501.33 | effect-008.png | 没读到 |

- 面板本身的伸缩和折叠见[3D 和材质](3d-and-materials.md)。这里记录从效果菜单进入的首屏。
- 底色 #323232，数值框 #262626，边线 #3E3E3E。对象、材质、光照三页文字中心约 (28.67,66)、(75.33,66)、(122.67,66)。自绘字高约 11，确切字号没看清。原生数字框为宋体，高 12。
- 对象页四个按钮依次为平面、凸出、绕转、膨胀。左边为 20.67、72.67、126.67、182，上 122.67，约 31.33 × 32。深色框标出选中项。
- 常规参数名左 20.67，滑杆从 27.33 延伸到约 160.67，右侧并列数值框。纵向步距约 49。内容在 y 约 455.33 处截断。JSON 仅保留此线以上的原生输入框。底部反馈行固定。

英文为对照译名。截图和控件读数来自简体中文版。

| 入口 | 首屏控件 | 英文对照 | 左、上、宽、高 | 初始显示 |
|---|---|---|---|---|
| 凸出和斜角 | 深度 | Depth | 166.67, 207.33, 54, 20 | 50 pt |
| 凸出和斜角 | 扭转 | Twist | 166.67, 256.67, 54, 20 | 0° |
| 凸出和斜角 | 锥度 | Taper | 166.67, 305.33, 54, 20 | 100% |
| 凸出和斜角 | 端点 | Cap | 166.67, 335.33, 49.33, 24 | 左项选中 |
| 凸出和斜角 | 斜角 | Bevel | 189.33, 392, 26.67, 14.67 | 关闭，区段折叠 |
| 凸出和斜角 | 旋转 | Rotation | 10, 447.33, 37.33, 8 | 展开，仅见标题 |
| 绕转 | 绕转角度 | Revolve Angle | 166.67, 207.33, 54, 20 | 360° |
| 绕转 | 扭转 | Twist | 166.67, 256.67, 54, 20 | 0° |
| 绕转 | 锥度 | Taper | 166.67, 305.33, 54, 20 | 100% |
| 绕转 | 位移 | Offset | 166.67, 354.67, 54, 20 | 0 pt |
| 绕转 | 偏移方向相对于 | Offset From | 20.67, 405.33, 68, 21.33 | 左边 |
| 绕转 | 端点 | Cap | 166.67, 436, 49.33, 19.33 | 左项选中，下沿被截断 |
| 膨胀 | 深度 | Depth | 166.67, 207.33, 54, 20 | 10 pt |
| 膨胀 | 扭转 | Twist | 166.67, 256.67, 54, 20 | 0° |
| 膨胀 | 锥度 | Taper | 166.67, 305.33, 54, 20 | 100% |
| 膨胀 | 体积 | Volume | 166.67, 354.67, 54, 20 | 100% |
| 膨胀 | 两侧膨胀 | Inflate Both Sides | 21.33, 385.33, 12, 12 | 未选 |
| 膨胀 | 端点 | Cap | 166.67, 409.33, 49.33, 24 | 左项选中 |
| 旋转 | 端点 | Cap | 166.67, 198, 49.33, 24.67 | 灰显 |
| 旋转 | 斜角 | Bevel | 189.33, 255.33, 26.67, 14.67 | 折叠、灰显 |
| 旋转 | 旋转预设 | Rotation Presets | 20.67, 368, 104, 21.33 | 离轴 - 前方 |
| 旋转 | X | X | 146.67, 399.33, 54, 20 | −18° |
| 旋转 | Y | Y | 146.67, 429.33, 54, 20 | −26° |
| 材质 | 材质 / 图形 | Materials / Graphics | 10.67, 91.33, 93.33, 21.33 | 材质选中 |
| 材质 | 所有材质和图形 | All Materials and Graphics | 10, 131.33, 102.67, 14.67 | 展开 |
| 材质 | 基本材质 | Base Materials | 16, 190.67, 64.67, 62.67 | 首个球体缩略图有蓝框，底部被裁 |
| 材质 | 资源按钮行 | Resource buttons | 14, 266.67, 209.33, 16 | 右侧为添加和灰显删除 |
| 材质 | 属性 | Properties | 10, 319.33, 38, 13.33 | 展开 |
| 材质 | 已用材质 | Applied Materials | 14, 359.33, 199.33, 26.67 | 默认，行底色 #374E63 |
