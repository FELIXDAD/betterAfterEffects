# 首选项（Preferences）

Illustrator 2026 30.1.0（136R） · Windows 11 专业版 26200 x64 · 简体中文 · 3840 × 2160，150% · 2026-12-27

16 条记录。16 个分类均已实测。分类 ID 指向同页菜单项，除单列的入口外，这里测的是页内导航。只记录初始外观，Esc 退出。未试重置、链接、服务和设备变更。除参考线和网格外尚未测输入边界。

坐标和尺寸均为系统缩放 100% 的 px，由实测物理像素除以 1.5，保留至多两位小数。矩形为左、上、宽、高。以各截图左上角为原点。画布缩放不影响界面读数。 [结构化数据](preferences.json) 逐状态列出原生文本框和可见内容分组。可见内容为像素边界，点击热区另测。

## 复测

| 编号 | 起始状态 | 操作 | 结果 | 清单 ID |
|---|---|---|---|---|
| AI-PREFS-001 | 首选项，分类列表可见 | 单击左列“常规” (72, 90) | 键盘增量为 1 pt，圆角半径为 12 pt。下方两列相隔 355。 | `ai:menu/preference` |
| AI-PREFS-002 | 首选项，分类列表可见 | 单击左列“选择和锚点显示” (72, 110) | 容差显示 3 px，对齐点为 2 px。边角构件阈值 177°。 | `ai:menu/selectPref` |
| AI-PREFS-003 | 首选项，分类列表可见 | 单击左列“文字” (72, 130) | 三项增量分别为 2 pt、20/1000 em、2 pt。东亚选项开，印度语选项关。 | `ai:menu/keyboardPref` |
| AI-PREFS-004 | 首选项，分类列表可见 | 单击左列“单位” (72, 150) | 常规、描边、文字和东亚文字的单位全为点。下方按对象名称识别。 | `ai:menu/unitundoPref` |
| AI-PREFS-005 | 关闭首选项后，画布有焦点 | 从编辑 ▸ 首选项进入参考线和网格 | 网格线间隔 72 pt，次分隔线 8。焦点在间隔框，数值全选。 | `ai:menu/guidegridPref` |
| AI-PREFS-006 | 首选项，分类列表可见 | 单击左列“智能参考线” (72, 190) | 整个画布选中。下方同时可见对齐容差 4 pt 和对齐点公差 2 px。 | `ai:menu/snapPref` |
| AI-PREFS-007 | 首选项，分类列表可见 | 单击左列“切片” (72, 210) | 显示切片编号已勾选，线条为淡红色。 | `ai:menu/slicePref` |
| AI-PREFS-008 | 首选项，分类列表可见 | 单击左列“连字” (72, 230) | 默认语言为美国英语，例外列表为空，添加和删除均灰。 | `ai:menu/hyphenPref` |
| AI-PREFS-009 | 首选项，分类列表可见 | 单击左列“增效工具和暂存盘” (72, 250) | 其他增效工具文件夹已勾选。主要暂存盘已选，次要项为无。 | `ai:menu/pluginPref` |
| AI-PREFS-010 | 首选项，分类列表可见 | 单击左列“用户界面” (72, 270) | 亮度四档选最暗。UI 缩放在五个刻度的最左侧。 | `ai:menu/UIPref` |
| AI-PREFS-011 | 首选项，分类列表可见 | 单击左列“性能” (72, 290) | GPU 性能、动画缩放和实时绘图编辑均已勾选。历史记录状态 200。 | `ai:menu/GPUPerformancePref` |
| AI-PREFS-012 | 首选项，分类列表可见 | 单击左列“文件处理” (72, 310) | 恢复间隔显示 30 秒，后台存储、后台导出已勾选，最近文件数为 20。 | `ai:menu/FilePref` |
| AI-PREFS-013 | 首选项，分类列表可见 | 单击左列“剪贴板处理” (72, 330) | PDF 已勾选，AICB 未勾选。AICB 下两项都灰，第二项仍有选中圆点。 | `ai:menu/ClipboardPref` |
| AI-PREFS-014 | 首选项，分类列表可见 | 单击左列“黑色外观” (72, 350) | 屏幕和打印导出都选复色黑。下方两块示例并排。 | `ai:menu/BlackPref` |
| AI-PREFS-015 | 首选项，分类列表可见 | 单击左列“触摸工作区” (72, 370) | 两项都勾选。此处精确光标与常规页的勾选状态不同。 | `ai:menu/TouchPref` |
| AI-PREFS-016 | 首选项，分类列表可见 | 单击左列“设备” (72, 390) | 只有启用 Wacom 一个勾选项。 | `ai:menu/DevicesPref` |

子控件没有单列清单 ID。

## 外观

| 状态 | 宽 × 高 | 本机截图名 | 原生字段字体高度 |
|---|---|---|---|
| 常规 | 764.67 × 788.67 | preferences-general.png | 13.33 |
| 选择和锚点显示 | 764.67 × 788.67 | preferences-selection-anchors.png | 13.33 |
| 文字 | 764.67 × 788.67 | preferences-type.png | 13.33 |
| 单位 | 764.67 × 788.67 | preferences-units.png | 13.33 |
| 参考线和网格 | 764.67 × 788.67 | preferences-guides-grid.png | 13.33 |
| 智能参考线 | 764.67 × 788.67 | preferences-smart-guides.png | 13.33 |
| 切片 | 764.67 × 788.67 | preferences-slices.png | 13.33 |
| 连字 | 764.67 × 788.67 | preferences-hyphenation.png | 13.33 |
| 增效工具和暂存盘 | 764.67 × 788.67 | preferences-plugins-scratch.png | 13.33 |
| 用户界面 | 764.67 × 788.67 | preferences-interface.png | 13.33 |
| 性能 | 764.67 × 788.67 | preferences-performance.png | 13.33 |
| 文件处理 | 764.67 × 788.67 | preferences-file-handling.png | 13.33 |
| 剪贴板处理 | 764.67 × 788.67 | preferences-clipboard.png | 13.33 |
| 黑色外观 | 764.67 × 788.67 | preferences-black.png | 13.33 |
| 触摸工作区 | 764.67 × 788.67 | preferences-touch.png | 13.33 |
| 设备 | 764.67 × 788.67 | preferences-devices.png | 13.33 |

### 共用外框

- 外框 764.67 × 788.67。无可调大小的窗口样式，无折叠按钮。标题区高 30、底色 #F3F3F3。内容底 #323232。输入区 #262626，标题下边线 y=72，从 x=157.33 至 727.33。
- 搜索框 (22.67, 52, 114.67, 22)。原生文字区 (49.33, 55.33, 72.67, 15.33)。分类列表 (22.67, 79.33, 114.67, 623.33)。首行中心 y=90，节距 20，文字左边约 28.67。选中行底色 #374E63。
- 右边页标题从 (157.33, 54) 起。分组外框跨度通常为 570。复选框 12 见方，文字起点比框左边多约 17。下拉框和数值框高约 20.67。原生编辑区字号按字体高度 13.33 记。自绘标签可见汉字高约 12，实际字号没看清。
- 确定 (553.33, 726, 92, 26)，外圈较粗。取消 (650.67, 726, 91.33, 26)，间隙 5.34。共用按钮不随页变化。

### 各页控件

矩形取可见外边，精度约 1 px。方框的开、关指是否打勾。记录的是本次打开时的值。未重置用户设置，不能据此断定出厂值。

#### 1　常规

两列复选框中心节距 25。两道横线在 y=187.33 和 560。生成式按钮相关项只读勾选。

英文为对照译名。截图和控件读数来自简体中文版。

| 控件 | 英文对照 | 左、上、宽、高 | 打开时 |
|---|---|---|---|
| 键盘增量 | Keyboard Increment | 242.67, 88, 70.67, 20.67 | 1 pt |
| 约束角度 | Constrain Angle | 242.67, 119.33, 57.33, 20.67 | 0° |
| 圆角半径 | Corner Radius | 242.67, 150, 57.33, 20.67 | 12 pt |
| 停用自动添加或删除 | Disable Auto Add/Delete | 158.67, 204, 12, 12 | 关 |
| 使用精确光标 | Use Precise Cursors | 158.67, 229.33, 12, 12 | 关 |
| 工具提示 | Show Tool Tips | 158.67, 254, 12, 12 | 开 |
| 详细工具提示 | Show Rich Tool Tips | 158.67, 279.33, 12, 12 | 开 |
| 显示/隐藏标尺 | Show / Hide Rulers | 158.67, 304, 12, 12 | 关 |
| 消除锯齿图稿 | Anti-aliased Artwork | 158.67, 329.33, 12, 12 | 开 |
| 选择相同色调百分比 | Select Same Tint Percentage | 158.67, 354, 12, 12 | 关 |
| 无文档时显示主屏幕 | Show Home Screen When No Documents Are Open | 158.67, 379.33, 12, 12 | 开 |
| 旧版新建界面 | Legacy New Document interface | 158.67, 404, 12, 12 | 关 |
| 100%显示打印大小 | Show Print Size at 100% | 158.67, 429.33, 12, 12 | 开 |
| 旧版文件追加转换 | Append conversion to legacy files | 158.67, 454, 12, 12 | 开 |
| 启动时显示兼容性问题 | Show compatibility issues at startup | 158.67, 479.33, 12, 12 | 开 |
| 出血区打印出血按钮 | Print bleed button in bleed area | 158.67, 504, 12, 12 | 开 |
| 触摸板强制捏合缩放 | Force pinch zoom on touchpad | 158.67, 529.33, 12, 12 | 关 |
| 双击以隔离 | Double Click to Isolate | 513.33, 204, 12, 12 | 开 |
| 日式裁剪标记 | Japanese Crop Marks | 513.33, 229.33, 12, 12 | 关 |
| 变换图案拼贴 | Transform Pattern Tiles | 513.33, 254, 12, 12 | 开 |
| 缩放圆角 | Scale Corners | 513.33, 279.33, 12, 12 | 关 |
| 缩放描边和效果 | Scale Strokes & Effects | 513.33, 304, 12, 12 | 关 |
| 内容识别默认设置 | Content-aware defaults | 513.33, 329.33, 12, 12 | 开 |
| 导入PDF保持比例 | Preserve proportions when importing PDF | 513.33, 354, 12, 12 | 关 |
| 鼠标滚轮缩放 | Zoom with Mouse Wheel | 513.33, 379.33, 12, 12 | 关 |
| 触控板手势旋转视图 | Rotate view with trackpad gestures | 513.33, 404, 12, 12 | 开 |
| 预览边界 | Use Preview Bounds | 513.33, 429.33, 12, 12 | 关 |
| 颜色取样环 | Color sampling ring | 513.33, 454, 12, 12 | 开 |
| 重置所有警告对话框 | Reset All Warning Dialogs | 311.33, 576, 166, 20.67 | 按钮 |
| 重置首选项 | Reset Preferences | 487.33, 576, 85.33, 20.67 | 按钮 |

#### 2　选择和锚点显示

这两个 px 是字段单位，和外框坐标换算无关。

| 控件 | 英文对照 | 左、上、宽、高 | 打开时 |
|---|---|---|---|
| 选择 | Selection | 157.33, 95.33, 570, 154 | 分组 |
| 容差 | Tolerance | 226.67, 113.33, 44.67, 20.67 | 3 px |
| 对齐点 | Snap to Point | 448, 117.33, 12, 12 | 开 |
| 对齐点数值 | Snap to point value | 529.33, 113.33, 44.67, 20.67 | 2 px |
| 选择并解锁画布对象和画板 | Select and unlock objects and artboards on canvas | 168.67, 145.33, 12, 12 | 关 |
| 选择及形状工具显示锚点 | Show anchors with selection and shape tools | 168.67, 170, 12, 12 | 关 |
| 段整形约束拖移 | Constrain segment reshaping | 168.67, 195.33, 12, 12 | 关 |
| 移动锁定和隐藏的带画板图稿 | Move Locked and Hidden Artwork with Artboard | 168.67, 220, 12, 12 | 关 |
| 仅按路径选择 | Object Selection by Path Only | 448, 145.33, 12, 12 | 关 |
| 仅选择选框内对象 | Select only objects enclosed by marquee | 448, 170, 12, 12 | 关 |
| Ctrl单击选择下方对象 | Ctrl-click to select objects behind | 448, 195.33, 12, 12 | 开 |
| 缩放至选区 | Zoom to Selection | 448, 220, 12, 12 | 开 |
| 锚点、手柄和定界框显示 | Anchor, handle and bounding box display | 157.33, 271.33, 570, 198.67 | 分组 |
| 大小滑块 | Size slider | 206, 290, 179.33, 12 | 四个刻度，默认在最左 |
| 手柄样式 | Handle style | 232.67, 323.33, 48.67, 24 | 左实心选中，右空心 |
| 移过时突出显示锚点 | Highlight Anchors on Mouse Over | 168.67, 358, 12, 12 | 开 |
| 选择多个锚点显示手柄 | Show Handles for Multiple Selected Anchors | 168.67, 383.33, 12, 12 | 关 |
| 超过角度隐藏边角构件 | Hide Corner Widget Above Angle | 168.67, 411.33, 12, 12 | 开 |
| 角度 | Angle | 373.33, 407.33, 70, 20.67 | 177° |
| 钢笔橡皮筋 | Pen Tool Rubber Band | 310.67, 439.33, 12, 12 | 开 |
| 曲率橡皮筋 | Curvature Tool Rubber Band | 405.33, 439.33, 12, 12 | 开 |
| 画板显示 | Artboard display | 157.33, 492.67, 570, 78.67 | 分组 |
| 显示画板名称 | Show Artboard Names | 168.67, 511.33, 12, 12 | 开 |
| 高光颜色 | Highlight Color | 258.67, 535.33, 129.33, 20.67 | 黑色 |
| 色样 | Color sample | 398, 534.67, 21.33, 21.33 | #000000 |
| 描边宽度 | Stroke Width | 571.33, 535.33, 68, 20.67 | 1 |

#### 3　文字

| 控件 | 英文对照 | 左、上、宽、高 | 打开时 |
|---|---|---|---|
| 大小 / 行距 | Size / Leading | 255.33, 88, 57.33, 20.67 | 2 pt |
| 字距调整 | Character spacing | 255.33, 119.33, 57.33, 20.67 | 20/1000 em |
| 基线偏移 | Baseline Shift | 255.33, 150, 57.33, 20.67 | 2 pt |
| 语言选项 | Language Options | 157.33, 193.33, 570, 72.67 | 分组 |
| 东亚文字选项 | East Asian Options | 168.67, 212, 12, 12 | 开 |
| 印度语选项 | Indic Options | 168.67, 237.33, 12, 12 | 关 |
| 仅按路径选择文字 | Type Object Selection by Path Only | 158.67, 282, 12, 12 | 关 |
| 英文字体名称 | Show Font Names in English | 158.67, 312, 12, 12 | 关 |
| 新区域文字自动调整大小 | Auto Size New Area Type | 158.67, 343.33, 12, 12 | 关 |
| 菜单内字体预览 | Font Preview in Menus | 158.67, 373.33, 12, 12 | 开 |
| 最近使用的字体 | Recent Fonts | 158.67, 401.33, 12, 12 | 开 |
| 发现更多启用日文字体 | Japanese fonts in Find More | 158.67, 429.33, 12, 12 | 关 |
| 丢失字形保护 | Missing Glyph Protection | 158.67, 460, 12, 12 | 开 |
| 非拉丁文本内联输入 | Inline Input for Non-Latin Text | 158.67, 490, 12, 12 | 开 |
| 突出显示替代字体 | Highlight Substituted Fonts | 158.67, 520, 12, 12 | 开 |
| 新文字填占位符 | Fill New Type Objects with Placeholder Text | 158.67, 550, 12, 12 | 开 |
| 显示字符替代字 | Show Character Alternates | 158.67, 580, 12, 12 | 开 |
| 输入时自动生成项目符号和编号列表 | Automatic bullets and numbering while typing | 158.67, 610, 12, 12 | 开 |
| 最近字体数量 | Recent font count | 325.33, 397.33, 68, 20.67 | 10 |

#### 4　单位

| 控件 | 英文对照 | 左、上、宽、高 | 打开时 |
|---|---|---|---|
| 常规 | General | 248.67, 88, 67.33, 20.67 | 点 |
| 描边 | Stroke | 248.67, 119.33, 67.33, 20.67 | 点 |
| 文字 | Type | 248.67, 150, 67.33, 20.67 | 点 |
| 东亚文字 | East Asian Type | 248.67, 181.33, 67.33, 20.67 | 点 |
| 无单位数字按点计 | Treat unitless numbers as points | 249.33, 218, 12, 12 | 关，灰 |
| 对象名称 | Object Name | 250, 248.67, 12, 12 | 选中 |
| XML ID | XML ID | 352.67, 248.67, 12, 12 | 未选 |

#### 5　参考线和网格

[参考线和网格的两个入口、各字段范围](preferences-guides-grid.md)。

| 控件 | 英文对照 | 左、上、宽、高 | 打开时 |
|---|---|---|---|
| 参考线 | Guides | 157.33, 95.33, 570, 84.67 | 分组 |
| 网格 | Grid | 157.33, 202.67, 570, 196.67 | 分组 |
| 参考线颜色 | Guide color | 265.33, 113.33, 130, 20.67 | 青色 |
| 参考线样式 | Guide style | 265.33, 144.67, 130, 20.67 | 直线 |
| 网格颜色 | Grid Colors | 265.33, 220.67, 130, 20.67 | 自定 |
| 网格样式 | Grid style | 265.33, 251.33, 130, 20.67 | 直线 |
| 色样 | Color sample | 405.33, 112.67, 21.33, 21.33 | #4AFFFF |
| 色样 | Color sample | 405.33, 220, 21.33, 21.33 | #CCCCCC |
| 网格线间隔 | Gridline Every | 265.33, 282, 58, 20.67 | 72 pt |
| 次分隔线 | Subdivisions | 265.33, 313.33, 58, 20.67 | 8 |
| 网格置后 | Grids in Back | 266.67, 345.33, 12, 12 | 关 |
| 600%以上显示像素网格 | Show pixel grid at 600% and above | 266.67, 370, 12, 12 | 开 |

#### 6　智能参考线

| 控件 | 英文对照 | 左、上、宽、高 | 打开时 |
|---|---|---|---|
| 显示选项 | Display Options | 157.33, 95.33, 570, 245.33 | 分组 |
| 对象参考线 | Object Guides | 272, 113.33, 130, 20.67 | 洋红色 |
| 对象色样 | Object swatch | 412, 112.67, 21.33, 21.33 | #FF4AFF |
| 对齐参考线 | Alignment Guides | 168.67, 145.33, 12, 12 | 开 |
| 几何参考线 | Geometry Guides | 168.67, 170, 12, 12 | 开 |
| 对象突出显示 | Object Highlighting | 168.67, 195.33, 12, 12 | 开 |
| 变换工具 | Transform Tools | 168.67, 220, 12, 12 | 关 |
| 显示距离参考线 | Show Distance Guides | 168.67, 245.33, 12, 12 | 开 |
| 参考标签 | Anchor Labels | 444.67, 144, 12, 12 | 开 |
| 度量标签 | Measurement Labels | 444.67, 169.33, 12, 12 | 开 |
| 间距参考线 | Spacing Guides | 444.67, 194, 12, 12 | 开 |
| 结构参考线 | Construction Guides | 444.67, 219.33, 12, 12 | 关 |
| 对齐字形 | Snap to Glyph | 243.33, 269.33, 130, 20.67 | 自定 |
| 字形色样 | Glyph swatch | 383.33, 268.67, 21.33, 21.33 | #6ECD4B |
| 高级设置 | Advanced settings | 169.33, 304, 52, 14 | 带下划线 |
| 角度组合 | Angle set | 463.33, 243.33, 136, 20.67 | 90° 和 45° 角 |
| 角度格 1 | Angle 1 | 463.33, 274, 58, 20.67 | 0 |
| 角度格 2 | Angle 2 | 531.33, 274, 58, 20.67 | 45 |
| 角度格 3 | Angle 3 | 599.33, 274, 58, 20.67 | 90 |
| 角度格 4 | Angle 4 | 463.33, 305.33, 58, 20.67 | 135 |
| 角度格 5 | Angle 5 | 531.33, 305.33, 58, 20.67 | 空 |
| 角度格 6 | Angle 6 | 599.33, 305.33, 58, 20.67 | 空 |
| 方向预览 | Orientation preview | 666.67, 273.33, 51.33, 51.33 | 十字和两条对角线 |
| 限制对齐 | Limit alignment | 157.33, 363.33, 570, 98 | 分组 |
| 整个画布 | Entire Canvas | 236.67, 382.67, 12.67, 12.67 | 选中 |
| 现用画板 | Active Artboard | 236.67, 407.33, 12.67, 12.67 | 未选 |
| 仅对齐到隔离对象 | Align only to isolated objects | 168.67, 432, 12, 12 | 关 |
| 对齐容差 | Snapping Tolerance | 242.67, 530, 57.33, 20.67 | 4 pt |
| 对齐点公差 | Snap to point tolerance | 548.67, 530, 44.67, 20.67 | 2 px |
| 共享反馈 | Share Feedback | 159.33, 659.33, 52.67, 14 | 未点 |

#### 7　切片

| 控件 | 英文对照 | 左、上、宽、高 | 打开时 |
|---|---|---|---|
| 显示切片编号 | Show Slice Numbers | 158.67, 89.33, 12, 12 | 开 |
| 线条颜色 | Line Color | 242.67, 118.67, 129.33, 20.67 | 淡红色 |
| 色样 | Color sample | 382, 118, 21.33, 21.33 | #FF4A4A |

#### 8　连字

| 控件 | 英文对照 | 左、上、宽、高 | 打开时 |
|---|---|---|---|
| 默认语言 | Default Language | 242.67, 88, 250, 20.67 | 英语（美国） |
| 连字例外项 | Hyphenation Exceptions | 157.33, 150, 570, 90 | 空 |
| 新建项 | New Entry | 242.67, 255.33, 484.67, 20.67 | 空 |
| 添加 | Add | 567.33, 291.33, 75.33, 20.67 | 灰 |
| 删除 | Delete | 652, 291.33, 75.33, 20.67 | 灰 |

#### 9　增效工具和暂存盘

路径和卷名不收录。

| 控件 | 英文对照 | 左、上、宽、高 | 打开时 |
|---|---|---|---|
| 其他增效工具文件夹 | Additional Plug-ins Folder | 157.33, 95.33, 570, 68.67 | 分组 |
| 启用 | Enable | 168.67, 89.33, 12, 12 | 开 |
| 路径显示 | Path display | 167.33, 119.33, 174, 10.67 | 已填写 |
| 选取 | Choose | 622.67, 113.33, 94.67, 20.67 | 按钮 |
| 暂存盘 | Scratch Disks | 157.33, 186, 570, 85.33 | 分组 |
| 主要 | Primary | 226.67, 204.67, 133.33, 20.67 | 已选 |
| 次要 | Secondary | 226.67, 235.33, 133.33, 20.67 | 无 |

#### 10　用户界面

三道分隔线 y 约为 138、260 和 367。预览区右缘和下缘裁断。

| 控件 | 英文对照 | 左、上、宽、高 | 打开时 |
|---|---|---|---|
| 亮度 1 | Brightness 1 | 226.67, 91.33, 26, 26 | #323232，选中 |
| 亮度 2 | Brightness 2 | 259.33, 91.33, 26, 26 | #535353 |
| 亮度 3 | Brightness 3 | 292.67, 91.33, 26, 26 | #B8B8B8 |
| 亮度 4 | Brightness 4 | 325.33, 91.33, 26, 26 | #F0F0F0 |
| 画布匹配亮度 | Match canvas to brightness | 234.67, 155.33, 12.67, 12.67 | 选中 |
| 画布白色 | White canvas | 234.67, 180.67, 12.67, 12.67 | 未选 |
| 共享按钮匹配亮度 | Match Share button to brightness | 234.67, 205.33, 12.67, 12.67 | 选中 |
| 共享按钮蓝色 | Blue Share button | 234.67, 230.67, 12.67, 12.67 | 未选 |
| 自动折叠图标面板 | Auto-Collapse Iconic Panels | 158.67, 277.33, 12, 12 | 关 |
| 以选项卡打开文档 | Open Documents as Tabs | 158.67, 307.33, 12, 12 | 开 |
| 大选项卡 | Large Tabs | 158.67, 337.33, 12, 12 | 开 |
| UI 缩放 | UI Scaling | 234.67, 384, 180, 12.67 | 小，五档 |
| 预览 | Preview | 446.67, 417.33, 210.67, 127.33 | 局部示意 |
| 按比例缩放光标 | Scale Cursor Proportionately | 173.33, 478, 12, 12 | 开 |
| 滚动按钮在两端 | Scroll buttons at both ends | 223.33, 560.67, 12.67, 12.67 | 选中 |
| 滚动按钮一起 | Group scroll buttons | 223.33, 585.33, 12.67, 12.67 | 未选 |

#### 11　性能

GPU 详情区可见供应商、设备、版本和内存总量四行，行距约 25。不记录设备信息。

| 控件 | 英文对照 | 左、上、宽、高 | 打开时 |
|---|---|---|---|
| GPU 性能 | GPU Performance | 157.33, 95.33, 570, 171.33 | 分组 |
| 兼容性状态 | Compatibility status | 167.33, 117.33, 96.67, 12 | 可用 |
| 更多信息 | More Info | 642.67, 116.67, 74.67, 13.33 | 未点 |
| GPU 性能开关 | GPU Performance checkbox | 168.67, 142, 12, 12 | 开 |
| 动画缩放 | Animated Zoom | 198.67, 167.33, 12, 12 | 开 |
| GPU 详细信息 | GPU Details | 157.33, 289.33, 570, 163.33 | 分组 |
| 详情列表 | Details list | 167.33, 307.33, 550, 100 | 有竖滚条 |
| 显示系统信息 | Show System Info | 167.33, 417.33, 98, 20.67 | 未点 |
| 其他 | Other | 157.33, 475.33, 570, 91.33 | 分组 |
| 历史记录状态 | History States | 262, 493.33, 67.33, 20.67 | 200 |
| 实时绘图和编辑 | Real-Time Drawing and Editing | 168.67, 537.33, 12, 12 | 开 |

#### 12　文件处理

最近文件数旁标出 0 到 30，未输入越界值。路径和最近文件名不收录。

| 控件 | 英文对照 | 左、上、宽、高 | 打开时 |
|---|---|---|---|
| 文件存储选项 | File Save Options | 157.33, 95.33, 570, 222.67 | 分组 |
| 自动存储恢复数据 | Automatically save recovery data | 168.67, 114, 12, 12 | 开 |
| 时间间隔 | Interval | 633.33, 113.33, 84, 20.67 | 30 秒 |
| 文件夹 | Folder | 184.67, 149.33, 233.33, 11.33 | 已填写 |
| 选取 | Choose | 622.67, 144, 94.67, 20.67 | 未点 |
| 复杂文档关闭数据恢复 | Turn off data recovery for complex documents | 168.67, 176, 12, 12 | 开 |
| 后台存储 | Save in Background | 168.67, 202, 12, 12 | 开 |
| 后台导出 | Export in Background | 261.33, 202, 12, 12 | 开 |
| 文件 | Files | 157.33, 340, 570, 210 | 分组 |
| 最近文件数 | Recent file count | 398.67, 358.67, 44.67, 20.67 | 20 |
| 优化低速网络打开和保存 | Optimize opening and saving on slow networks | 168.67, 390, 12, 12 | 开 |
| 链接EPS低分辨率替代文件 | Low-resolution proxy for linked EPS | 168.67, 415.33, 12, 12 | 关 |
| 像素预览位图消锯齿 | Anti-alias bitmaps in Pixel Preview | 168.67, 465.33, 12, 12 | 关 |
| 编辑原稿用系统默认值 | Use system default for Edit Original | 168.67, 521.33, 12, 12 | 关 |
| 更新链接 | Update Links | 398.67, 489.33, 102.67, 20.67 | 修改时提问 |
| 字体 | Font | 157.33, 572.67, 570, 47.33 | 分组 |
| 自动激活 Adobe Fonts | Auto-activate Adobe Fonts | 168.67, 591.33, 12, 12 | 关 |

#### 13　剪贴板处理

| 控件 | 英文对照 | 左、上、宽、高 | 打开时 |
|---|---|---|---|
| 剪贴板 | Clipboard | 157.33, 95.33, 570, 147.33 | 分组 |
| 复制含SVG代码 | Include SVG code on copy | 227.33, 114, 12, 12 | 关 |
| 退出时PDF | PDF on exit | 227.33, 139.33, 12, 12 | 开 |
| 退出时AICB | AICB on exit | 227.33, 164, 12, 12 | 关 |
| 保留路径 | Preserve Paths | 252.67, 189.33, 12.67, 12.67 | 未选，灰 |
| 保留外观和叠印 | Preserve Appearance and Overprints | 252.67, 214.67, 12.67, 12.67 | 选中，灰 |
| 粘贴时 | When pasting | 157.33, 265.33, 570, 48 | 分组 |
| 粘贴文本不含格式 | Paste Text Without Formatting | 168.67, 284, 12, 12 | 关 |

#### 14　黑色外观

两块预览各有白底、色块和文字。色值取自色块中心。

| 控件 | 英文对照 | 左、上、宽、高 | 打开时 |
|---|---|---|---|
| RGB 和灰度设备上的黑色选项 | Black on RGB and grayscale devices | 157.33, 95.33, 570, 195.33 | 分组 |
| 屏幕显示 | On Screen | 265.33, 113.33, 180.67, 20.67 | 全部显示为复色黑 |
| 打印 / 导出 | Printing / Export | 265.33, 144.67, 180.67, 20.67 | 全部输出为复色黑 |
| 100K 黑色示例 | 100 K black sample | 171.33, 198, 220, 74 | #404041 |
| 复色黑示例 | Rich black sample | 451.33, 198, 220, 74 | #000000 |
| 说明 | Description | 157.33, 313.33, 570, 82.67 | 分组 |

#### 15　触摸工作区

| 控件 | 英文对照 | 左、上、宽、高 | 打开时 |
|---|---|---|---|
| 键盘分离时切换到触摸工作区 | Switch to touch workspace when keyboard detaches | 158.67, 89.33, 12, 12 | 开 |
| 使用精确光标 | Use Precise Cursors | 158.67, 119.33, 12, 12 | 开 |
| 更多信息 | More Info | 159.33, 152, 74.67, 13.33 | 未点 |

#### 16　设备

| 控件 | 英文对照 | 左、上、宽、高 | 打开时 |
|---|---|---|---|
| 启用 Wacom | Enable Wacom | 158.67, 89.33, 12, 12 | 开 |
