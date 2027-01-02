# Blender 界面实测

Blender 5.1.0，构建哈希 `adfe2921d5f3`，构建提交日期 2026-03-16。macOS 26.5.2。2027-01-01。出厂语言 `en_US`。没有打开窗口。

用 `blender --background --factory-startup --python` 从 bpy 读取。进程结束时不保存偏好，也不写启动文件。读到的场景物体只有 Camera、Cube、Light，用来确认这次走的是出厂启动，不是用户文件。

`label` 是出厂界面上的英文字符串。`zh` 是同一进程里把语言设为 `zh_HANS` 之后，`pgettext_iface` 的返回值。5.1.0 没有 `bpy.ops.preferences.locale_update`。翻译结果和英文相同的记为 `null`。没有打开中文界面逐项核对。

## 清单

| 文件 | 读到的内容 | 没量到 |
| --- | --- | --- |
| [panels.json](panels.json) | 11 个出厂工作区的区域类型、坐标和相对区域并集的比例；1229 个面板的空间、区域、分组、父级和 `bl_order` | 屏幕像素、顶栏和状态栏的矩形、面板在打开窗口里的实际收起状态 |
| [menus.json](menus.json) | 954 个菜单类。717 个在出厂物体模式里 `draw` 成功。3 个基类没有自己的 `draw` | 234 个菜单 `draw` 失败。预设目录没有展开 |
| [shortcuts.json](shortcuts.json) | 激活安装包自带的 Blender 键位预设后，名为 Blender 的键图：278 个键图，3863 条 | 激活前那 12 条不是完整预设。没有导出 Blender user |
| [controls.json](controls.json) | 主题 Default 的 489 个颜色和 126 个非颜色值。界面字号 11 pt。`viewport` 补了视口背景、网格、坐标轴、选中描边和导航小球 | 没有用取色器对屏幕。`theme` 里的浮点没有改成像素颜色 |

出厂启用的插件模块是 `io_anim_bvh`、`io_curve_svg`、`io_mesh_uv_layout`、`io_scene_fbx`、`io_scene_gltf2`、`cycles`、`pose_library`、`bl_pkg`。

## 工作区

后台进程里 `window.width` 和 `window.height` 都是 0。下面的矩形是 `screen.areas` 返回的坐标。11 个工作区的区域并集都是最小 x 2、最小 y 23、最大 x 1918、最大 y 1054。`ratioOfAreaBounds` 用最大 x、最大 y 当除数，没有先扣掉左下边距。顶栏和状态栏在编辑器类型里存在，但没有出现在这些 `areas` 里，宽高没确认。

宽或高为 1 的 region 按接口原样记录。是不是收起，没有在可见窗口里核对。

布局工作区的四块是：

| 区域 | ui 类型 | x | y | 宽 | 高 |
| --- | --- | --- | --- | --- | --- |
| 属性 | PROPERTIES | 1579 | 23 | 339 | 839 |
| 大纲 | OUTLINER | 1579 | 865 | 339 | 189 |
| 时间线 | TIMELINE | 2 | 23 | 1574 | 74 |
| 3D 视图 | VIEW_3D | 2 | 100 | 1574 | 954 |

工作区顺序和界面翻译：动画、合成处理、几何节点、布局、Modeling、Rendering、脚本、雕刻、着色方式、纹理绘制、UV Editing。Modeling、Rendering、UV Editing 的 `pgettext_iface` 返回了英文原文，所以 `zh` 为 `null`。

编辑器类型里还有视频序列编辑器、影片剪辑编辑器、曲线编辑器、非线性动画和偏好设置。它们不在这 11 个出厂工作区里。对应面板仍在 `panels` 里，`pollNote` 写的是出厂工作区没有这个 space。

## 面板

`order` 是类上的整数 `bl_order`，没有这个整数时为 `null`。`registrationIndex` 是 `Panel` 子类遍历顺序，不是打开侧栏后看到的顺序。同 `bl_order` 时界面上谁在前，没确认。

`poll` 是在出厂文件里找到的同类型区域上调用 `Panel.poll` 的结果：156 个为 true，298 个为 false，383 个调用失败，255 个没有对应区域，137 个在类上读不到 `poll`。失败和读不到的都不是“隐藏”。

## 菜单

每一项来自对 `Menu.draw` 的调用。只在编辑模式、雕刻模式或其他编辑器上下文里才画出来的项，这次没有。节点类菜单失败，多半是因为默认上下文里没有节点空间。曾试过换到对应区域再画，后台进程崩溃，那次结果没有采用。

子菜单没有传入 `text` 时，用目标菜单的 `bl_label` 补上，并写 `textFrom`。预设菜单和 `path_menu` 不扫描目录，避免把本机路径或预设名写进来，条目记为未展开。

`poll` 是出厂物体模式下该操作符的 `poll`，不能当成每个编辑器里的灰显。

## 快捷键

出厂后台刚启动时，名为 Blender 的键图有 106 个键图、12 条条目。用 bpy 调用 `preferences.keyconfig_activate` 载入安装包里的 Blender 预设之后，是 278 个键图、3863 条。导出的是这个名为 Blender 的键图。

`chord` 只在 `any` 为 false，且 ctrl、alt、shift、oskey 都是 0 或 1 时才写。顺序是 Ctrl、Alt、Shift、OS，然后是非 NONE 的 `keyModifier`，然后是 `type`。`value` 不是 PRESS 或 ANY 时放在最后。否则 `chord` 为 `null`，以原始字段为准。OS 是 oskey 的记号。macOS 菜单上它显示成哪个符号，没有逐条对照。

窗口键图里 `wm.save_mainfile` 的 S 键有四条：OS S、Ctrl S、Alt OS S、Ctrl Alt S。

## 颜色和字号

主题名是 Default。`rgba` 是主题里的浮点，四舍五入到 6 位小数。没有做色彩空间转换，也没有对屏幕取色。

出厂 `ui_styles`：`panel_title`、`widget`、`tooltip` 的 points 都是 11，RNA 给出的范围是 6 到 32。`panel_title` 的 shadow 是 3，另外两个是 1。`ui_scale` 是 1.0，`ui_line_width` 是 AUTO。屏幕上的像素字号没量。

## 视口

`theme` 里仍是浮点。`viewport` 把这次要的几项乘 255 后四舍五入，得到 byte。这不是屏幕取色，也不是色彩空间转换。

出厂背景类型是 Single Color。单色用的是 `high_gradient`，界面名 Gradient High/Off，浮点 0.239216，byte (61, 61, 61)。Gradient Low 是 0.188235，byte (48, 48, 48)，单色时不用它做平涂。

网格和主网格的 RGB 都是 0.329412，byte (84, 84, 84)。网格 alpha 0.501961，byte 128。主网格 alpha 是 1。坐标轴 X (255, 51, 82)，Y (139, 220, 0)，Z (40, 144, 255)，W (237, 186, 24)。

物体选中描边是 `object_selected` (237, 87, 0)。活动物体是 `object_active` (255, 160, 40)。描边宽度 `outline_width` 载入后是 1，单位 PIXEL，硬范围 1 到 5。RNA 自己的 default 是 0。编辑模式选中边是另一个颜色，`edge_select` (255, 153, 0)。

导航小球的直径来自 `gizmo_size_navigate_v3d`，出厂 80 像素，`scale_basis` 是 40。离可见区域右上角的边距是未缩放的 10 像素。旋转小球显示时，中心再往里收 `UI_SCALE_FAC * 50`。出厂 `mini_axis_type` 是 GIZMO。`mini_axis_size` 的 25 是 Simple Axes 的尺寸，不是这个小球。变换控件的 `gizmo_size` 是 75，也不是这个小球。出厂 `ui_scale` 是 1.0。已经打开的窗口没有读它的缩放，屏幕上的点没确认。234 个没画出来的菜单没有改。

## 已知缺口

- 没有对已经打开的窗口取样，所以没有鼠标悬停、拖动一像素的变化、焦点和灰显外观。导航小球的屏幕坐标没确认。
- 中文只来自界面翻译函数。编辑器类型 EMPTY 的英文名 Empty 译成了“空物体”，和物体类型重名，界面上是否这样显示没确认。着色方式等同理，只表示翻译函数的返回值。
- 234 个菜单和所有未展开的预设目录，条目都没确认。
- 非物体模式、视频序列编辑器、影片剪辑编辑器、曲线编辑器、非线性动画、偏好设置这些默认工作区里没有的编辑器，只记录了注册信息，没有在对应上下文里重画菜单。
