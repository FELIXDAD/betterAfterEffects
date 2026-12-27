# 高级工具栏双击索引（Advanced Toolbar）

Illustrator 2026 30.1.0（136R） · Windows 11 专业版 26200 x64 · 简体中文 · 3840 × 2160，150% · 2026-12-27

清单 91 项，在工具栏上实际双击了 89 项。按主表的起始选择，52 项开对话框，2 项显示面板，2 项改变视图，33 项没看到新窗口。另测 3 条无选区对照。剩余 2 项在这套界面中未见，双击结果未知。

[逐项数据](tool-double-click.json) 包含本机截图文件名、双击坐标、工具 ID 和入口分类。

文末有[52 个开窗入口的尺寸和字段](#开窗尺寸和编辑区)及[越界输入结果](#输入与失焦读数)。英文为对照译名。可见工具的译名沿用[所有工具抽屉](advanced-drawer.md)。单列工具栏按钮位置、工具状态和控制栏见[各工具的控制栏](tool-control-bar.md)。

## 读表和复测

- 单画板 RGB，1200 × 720 pt。矩形 A 是 160 × 100 pt 的普通闭合路径，无描边。未选择对象时，选择、直接选择、编组选择都没出现移动窗口。选中 A 后再试，三个都能打开移动。
- 使用左侧双列高级工具栏。先激活目标工具，再在已高亮的按钮上双击，两次单击间隔约 70 ms。点位为相对应用窗口左上角的 px，实测系统缩放 150%，下表已除以 1.5 折算至 100%。画布通常为 47.06%，画布缩放不改变工具栏坐标。
- 槽位和键位来自本机清单。槽号从 0 开始，小数点后是组内序号。不带小数的是该组首项。快捷键列仅供定位，不代表逐键实测。开窗结论来自实际双击。前九项也用脚本切换当前工具，最终双击均落在工具栏。对话框用 Esc 退出，没有确认更改。
- 没看到新窗口指观察期内未见新对话框或浮动面板。未排除工具状态、辅助图形或视图的变化。双击工具按钮和用工具点画布是两种操作，不能用本表推断后者。
- 按下工具栏下方省略号，所有工具抽屉的网格里可数到选择 6、绘制 44、文字 7、上色 5、修改 23、导航 4 个按钮。钢笔组只显示钢笔、添加锚点、删除锚点、锚点。吸管组只有吸管、度量。清单的快速钢笔和拾色器没显示在对应组中。度量在这台机器上是组内第二项。
- 入口名称按中文状态栏。维度工具在对话框标题里叫尺寸工具。清单的 Adobe Constraints Tool 对应路径上的对象。度量首次选用还出现了面积导览，导览和双击后的首选项分开记录。
- 清单没有独立的工具栏双击事件 ID。表中每项均关联高级工具栏菜单和相应工具。选项窗分表复用主表编号。此索引只判断入口和开窗结果，字段边界以分表的明确实测记录为准。

## 91 个清单入口

| 编号 | 槽 | 工具及英文对照 | 清单键位 | 开始 | 双击点 | 结果 | 清单 ID |
|---|---|---|---|---|---|---|---|
| AI-DBL-001 | 0 | 选择 / Selection Tool | V | 选中矩形 A | 25.33, 78.67 | 移动。 [分表](transform-tool-options.md) | `ai:tool/Adobe Select Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-DBL-002 | 1 | 直接选择 / Direct Selection Tool | A | 选中矩形 A | 55.33, 78.67 | 移动。 [分表](transform-tool-options.md) | `ai:tool/Adobe Direct Select Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-DBL-003 | 1.1 | 编组选择 / Group Selection Tool | — | 选中矩形 A | 55.33, 78.67 | 移动。 [分表](transform-tool-options.md) | `ai:tool/Adobe Direct Object Select Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-DBL-004 | 2 | 魔棒 / Magic Wand Tool | Y | 未选对象 | 25.33, 102.67 | 显示魔棒浮面板。 [分表](magic-wand.md) | `ai:tool/Adobe Magic Wand Tool`、`ai:menu/Adobe Advanced Toolbar Menu`、`ai:panel/AI Magic Wand` |
| AI-DBL-005 | 3 | 套索 / Lasso Tool | Q | 未选对象 | 55.33, 102.67 | 没看到新窗口。 | `ai:tool/Adobe Direct Lasso Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-DBL-006 | 4 | 钢笔 / Pen Tool | P | 未选对象 | 25.33, 126.67 | 没看到新窗口。 | `ai:tool/Adobe Pen Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-DBL-007 | 4.1 | 添加锚点 / Add Anchor Point Tool | + | 未选对象 | 25.33, 126.67 | 没看到新窗口。 | `ai:tool/Adobe Add Anchor Point Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-DBL-008 | 4.2 | 删除锚点 / Delete Anchor Point Tool | - | 未选对象 | 25.33, 126.67 | 没看到新窗口。 | `ai:tool/Adobe Delete Anchor Point Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-DBL-009 | 4.3 | 锚点 / Anchor Point Tool | Shift+C | 未选对象 | 25.33, 126.67 | 没看到新窗口。 | `ai:tool/Adobe Anchor Point Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-DBL-010 | 4.4 | 快速钢笔 / Quick Pen Tool | Shift+Q | 未选对象 | — | 本机未见该项，未双击。 | `ai:tool/Adobe Quick Pen Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-DBL-011 | 5 | 曲率 / Curvature Tool | Shift+~ | 未选对象 | 55.33, 126.67 | 没看到新窗口。 | `ai:tool/Adobe Curvature Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-DBL-012 | 6 | 文字 / Type Tool | T | 未选对象 | 25.33, 150.67 | 没看到新窗口。 | `ai:tool/Adobe Type Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-DBL-013 | 6.1 | 区域文字 / Area Type Tool | — | 未选对象 | 25.33, 150.67 | 没看到新窗口。 | `ai:tool/Adobe Area Type Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-DBL-014 | 6.2 | 路径文字 / Type on a Path Tool | — | 未选对象 | 25.33, 150.67 | 没看到新窗口。 | `ai:tool/Adobe Path Type Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-DBL-015 | 6.3 | 直排文字 / Vertical Type Tool | — | 未选对象 | 25.33, 150.67 | 没看到新窗口。 | `ai:tool/Adobe Vertical Type Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-DBL-016 | 6.4 | 直排区域文字 / Vertical Area Type Tool | — | 未选对象 | 25.33, 150.67 | 没看到新窗口。 | `ai:tool/Adobe Vertical Area Type Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-DBL-017 | 6.5 | 直排路径文字 / Vertical Type on a Path Tool | — | 未选对象 | 25.33, 150.67 | 没看到新窗口。 | `ai:tool/Adobe Vertical Path Type Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-DBL-018 | 6.6 | 修饰文字 / Touch Type Tool | Shift+T | 未选对象 | 25.33, 150.67 | 没看到新窗口。 | `ai:tool/Adobe Touch Type Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-DBL-019 | 7 | 直线段 / Line Segment Tool | \ | 未选对象 | 55.33, 150.67 | 直线段工具选项。 [分表](line-tool-options.md) | `ai:tool/Adobe Line Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-DBL-020 | 7.1 | 弧形 / Arc Tool | — | 未选对象 | 55.33, 150.67 | 弧线段工具选项。 [分表](line-tool-options.md) | `ai:tool/Adobe Arc Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-DBL-021 | 7.2 | 螺旋线 / Spiral Tool | — | 未选对象 | 55.33, 150.67 | 没看到新窗口。 [分表](line-tool-options.md) | `ai:tool/Adobe Shape Construction Spiral Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-DBL-022 | 7.3 | 矩形网格 / Rectangular Grid Tool | — | 未选对象 | 55.33, 150.67 | 矩形网格工具选项。 [分表](line-tool-options.md) | `ai:tool/Adobe Rectangular Grid Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-DBL-023 | 7.4 | 极坐标网格 / Polar Grid Tool | — | 未选对象 | 55.33, 150.67 | 极坐标网格工具选项。 [分表](line-tool-options.md) | `ai:tool/Adobe Polar Grid Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-DBL-024 | 8 | 矩形 / Rectangle Tool | M | 未选对象 | 25.33, 174.67 | 没看到新窗口。 | `ai:tool/Adobe Rectangle Shape Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-DBL-025 | 8.1 | 圆角矩形 / Rounded Rectangle Tool | — | 未选对象 | 25.33, 174.67 | 没看到新窗口。 | `ai:tool/Adobe Rounded Rectangle Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-DBL-026 | 8.2 | 椭圆 / Ellipse Tool | L | 未选对象 | 25.33, 174.67 | 没看到新窗口。 | `ai:tool/Adobe Ellipse Shape Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-DBL-027 | 8.3 | 多边形 / Polygon Tool | — | 未选对象 | 25.33, 174.67 | 没看到新窗口。 | `ai:tool/Adobe Shape Construction Regular Polygon Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-DBL-028 | 8.4 | 星形 / Star Tool | — | 未选对象 | 25.33, 174.67 | 没看到新窗口。 | `ai:tool/Adobe Shape Construction Star Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-DBL-029 | 8.5 | 光晕 / Flare Tool | — | 未选对象 | 25.33, 174.67 | 光晕工具选项。 [分表](flare-tool-options.md) | `ai:tool/Adobe Flare Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-DBL-030 | 9 | 画笔 / Paintbrush Tool | B | 未选对象 | 55.33, 174.67 | 画笔工具选项。 [分表](brush-tool-options.md) | `ai:tool/Adobe Brush Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-DBL-031 | 9.1 | 斑点画笔 / Blob Brush Tool | Shift+B | 未选对象 | 55.33, 174.67 | 斑点画笔工具选项。 [分表](brush-tool-options.md) | `ai:tool/Adobe Blob Brush Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-DBL-032 | 10 | Shaper / Shaper Tool | Shift+N | 未选对象 | 25.33, 198.67 | 没看到新窗口。 | `ai:tool/Adobe Shaper Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-DBL-033 | 10.1 | 铅笔 / Pencil Tool | N | 未选对象 | 25.33, 198.67 | 铅笔工具选项。 [分表](brush-tool-options.md) | `ai:tool/Adobe Freehand Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-DBL-034 | 10.2 | 平滑 / Smooth Tool | — | 未选对象 | 25.33, 198.67 | 平滑工具选项。 [分表](brush-tool-options.md) | `ai:tool/Adobe Freehand Smooth Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-DBL-035 | 10.3 | 路径橡皮擦 / Path Eraser Tool | — | 未选对象 | 25.33, 198.67 | 没看到新窗口。 | `ai:tool/Adobe Freehand Erase Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-DBL-036 | 10.4 | 连接 / Join Tool | — | 未选对象 | 25.33, 198.67 | 没看到新窗口。 | `ai:tool/Adobe Corner Join Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-DBL-037 | 11 | 橡皮擦 / Eraser Tool | Shift+E | 未选对象 | 55.33, 198.67 | 橡皮擦工具选项。 [分表](brush-tool-options.md) | `ai:tool/Adobe Eraser Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-DBL-038 | 11.1 | 剪刀 / Scissors Tool | C | 未选对象 | 55.33, 198.67 | 没看到新窗口。 | `ai:tool/Adobe Scissors Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-DBL-039 | 11.2 | 美工刀 / Knife Tool | — | 未选对象 | 55.33, 198.67 | 没看到新窗口。 | `ai:tool/Adobe Knife Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-DBL-040 | 12 | 旋转 / Rotate Tool | R | 选中矩形 A | 25.33, 222.67 | 旋转。 [分表](transform-tool-options.md) | `ai:tool/Adobe Rotate Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-DBL-041 | 12.1 | 镜像 / Reflect Tool | O | 选中矩形 A | 25.33, 222.67 | 镜像。 [分表](transform-tool-options.md) | `ai:tool/Adobe Reflect Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-DBL-042 | 13 | 比例缩放 / Scale Tool | S | 选中矩形 A | 55.33, 222.67 | 比例缩放。 [分表](transform-tool-options.md) | `ai:tool/Adobe Scale Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-DBL-043 | 13.1 | 倾斜 / Shear Tool | — | 选中矩形 A | 55.33, 222.67 | 倾斜。 [分表](transform-tool-options.md) | `ai:tool/Adobe Shear Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-DBL-044 | 13.2 | 整形 / Reshape Tool | — | 选中矩形 A | 55.33, 222.67 | 没看到新窗口。 [分表](transform-tool-options.md) | `ai:tool/Adobe Reshape Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-DBL-045 | 14 | 宽度 / Width Tool | Shift+W | 未选对象 | 25.33, 246.67 | 没看到新窗口。 | `ai:tool/Adobe Width Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-DBL-046 | 14.1 | 变形 / Warp Tool | Shift+R | 未选对象 | 25.33, 246.67 | 变形工具选项。 [分表](warp-tool-options.md) | `ai:tool/Adobe Warp Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-DBL-047 | 14.2 | 旋转扭曲 / Twirl Tool | — | 未选对象 | 25.33, 246.67 | 旋转扭曲工具选项。 [分表](warp-tool-options.md) | `ai:tool/Adobe New Twirl Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-DBL-048 | 14.3 | 收缩 / Pucker Tool | — | 未选对象 | 25.33, 246.67 | 收缩工具选项。 [分表](warp-tool-options.md) | `ai:tool/Adobe Pucker Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-DBL-049 | 14.4 | 膨胀 / Bloat Tool | — | 未选对象 | 25.33, 246.67 | 膨胀工具选项。 [分表](warp-tool-options.md) | `ai:tool/Adobe Bloat Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-DBL-050 | 14.5 | 扇贝 / Scallop Tool | — | 未选对象 | 25.33, 246.67 | 扇贝工具选项。 [分表](warp-tool-options.md) | `ai:tool/Adobe Scallop Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-DBL-051 | 14.6 | 晶格化 / Crystallize Tool | — | 未选对象 | 25.33, 246.67 | 晶格化工具选项。 [分表](warp-tool-options.md) | `ai:tool/Adobe Cyrstallize Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-DBL-052 | 14.7 | 皱褶 / Wrinkle Tool | — | 未选对象 | 25.33, 246.67 | 皱褶工具选项。 [分表](warp-tool-options.md) | `ai:tool/Adobe Wrinkle Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-DBL-053 | 15 | 自由变换 / Free Transform Tool | E | 未选对象 | 55.33, 246.67 | 没看到新窗口。 | `ai:tool/Adobe Free Transform Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-DBL-054 | 15.1 | 操控变形 / Puppet Warp Tool | — | 未选对象 | 55.33, 246.67 | 没看到新窗口。 | `ai:tool/Adobe Puppet Warp Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-DBL-055 | 16 | 形状生成器 / Shape Builder Tool | Shift+M | 未选对象 | 25.33, 270.67 | 形状生成器工具选项。 [分表](shape-builder-options.md) | `ai:tool/Adobe Shape Builder Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-DBL-056 | 16.1 | 实时上色 / Live Paint Bucket Tool | K | 未选对象 | 25.33, 270.67 | 实时上色工具选项。 [分表](live-paint-options.md) | `ai:tool/Adobe Planar Paintbucket Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-DBL-057 | 16.2 | 实时上色选择 / Live Paint Selection Tool | Shift+L | 未选对象 | 25.33, 270.67 | 实时上色选择选项。 [分表](live-paint-options.md) | `ai:tool/Adobe Planar Face Select Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-DBL-058 | 17 | 透视网格 / Perspective Grid Tool | Shift+P | 未选对象 | 55.33, 270.67 | 透视网格选项。 [分表](perspective-grid-options.md) | `ai:tool/Perspective Grid Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-DBL-059 | 17.1 | 透视选区 / Perspective Selection Tool | Shift+V | 未选对象 | 55.33, 270.67 | 透视网格选项。 [分表](perspective-grid-options.md) | `ai:tool/Perspective Selection Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-DBL-060 | 18 | 网格 / Mesh Tool | U | 未选对象 | 25.33, 294.67 | 没看到新窗口。 | `ai:tool/Adobe Mesh Editing Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-DBL-061 | 19 | 渐变 / Gradient Tool | G | 未选对象 | 55.33, 294.67 | 显示渐变浮面板。 [分表](gradient.md) | `ai:tool/Adobe Gradient Vector Tool`、`ai:menu/Adobe Advanced Toolbar Menu`、`ai:panel/Adobe Gradient Palette` |
| AI-DBL-062 | 20 | 维度 / Dimension Tool | — | 未选对象 | 25.33, 318.67 | 尺寸工具选项。 [分表](dimension-tool-options.md) | `ai:tool/Adobe Dimension Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-DBL-063 | 21 | 吸管 / Eyedropper Tool | I | 未选对象 | 55.33, 318.67 | 吸管选项。 [分表](eyedropper-options.md) | `ai:tool/Adobe Eyedropper Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-DBL-064 | 21.1 | 拾色器 / Color Picker Tool | — | 未选对象 | — | 本机未见该项，未双击。 | `ai:tool/Adobe Color Picker Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-DBL-065 | 21.2 | 度量 / Measure Tool | — | 未选对象 | 55.33, 318.67 | 首选项直接定位到参考线和网格，网格线间隔被全选。 [分表](preferences-guides-grid.md) | `ai:tool/Adobe Measure Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-DBL-066 | 22 | 混合 / Blend Tool | W | 未选对象 | 25.33, 342.67 | 混合选项。 [分表](blend-options.md) | `ai:tool/Adobe Blend Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-DBL-067 | 23 | 符号喷枪 / Symbol Sprayer Tool | Shift+S | 未选对象 | 55.33, 342.67 | 符号工具选项。 [分表](symbol-tool-options.md) | `ai:tool/Adobe Symbol Sprayer Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-DBL-068 | 23.1 | 符号移位器 / Symbol Shifter Tool | — | 未选对象 | 55.33, 342.67 | 符号工具选项。 [分表](symbol-tool-options.md) | `ai:tool/Adobe Symbol Shifter Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-DBL-069 | 23.2 | 符号紧缩器 / Symbol Scruncher Tool | — | 未选对象 | 55.33, 342.67 | 符号工具选项。 [分表](symbol-tool-options.md) | `ai:tool/Adobe Symbol Scruncher Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-DBL-070 | 23.3 | 符号缩放器 / Symbol Sizer Tool | — | 未选对象 | 55.33, 342.67 | 符号工具选项。 [分表](symbol-tool-options.md) | `ai:tool/Adobe Symbol Sizer Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-DBL-071 | 23.4 | 符号旋转器 / Symbol Spinner Tool | — | 未选对象 | 55.33, 342.67 | 符号工具选项。 [分表](symbol-tool-options.md) | `ai:tool/Adobe Symbol Spinner Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-DBL-072 | 23.5 | 符号着色器 / Symbol Stainer Tool | — | 未选对象 | 55.33, 342.67 | 符号工具选项。 [分表](symbol-tool-options.md) | `ai:tool/Adobe Symbol Stainer Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-DBL-073 | 23.6 | 符号滤色器 / Symbol Screener Tool | — | 未选对象 | 55.33, 342.67 | 符号工具选项。 [分表](symbol-tool-options.md) | `ai:tool/Adobe Symbol Screener Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-DBL-074 | 23.7 | 符号样式器 / Symbol Styler Tool | — | 未选对象 | 55.33, 342.67 | 符号工具选项。 [分表](symbol-tool-options.md) | `ai:tool/Adobe Symbol Styler Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-DBL-075 | 24 | 柱形图 / Column Graph Tool | J | 未选对象 | 25.33, 366.67 | 图表类型。 [分表](graph-type.md) | `ai:tool/Adobe Column Graph Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-DBL-076 | 24.1 | 堆积柱形图 / Stacked Column Graph Tool | — | 未选对象 | 25.33, 366.67 | 图表类型。 [分表](graph-type.md) | `ai:tool/Adobe Stacked Column Graph Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-DBL-077 | 24.2 | 条形图 / Bar Graph Tool | — | 未选对象 | 25.33, 366.67 | 图表类型。 [分表](graph-type.md) | `ai:tool/Adobe Bar Graph Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-DBL-078 | 24.3 | 堆积条形图 / Stacked Bar Graph Tool | — | 未选对象 | 25.33, 366.67 | 图表类型。 [分表](graph-type.md) | `ai:tool/Adobe Stacked Bar Graph Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-DBL-079 | 24.4 | 折线图 / Line Graph Tool | — | 未选对象 | 25.33, 366.67 | 图表类型。 [分表](graph-type.md) | `ai:tool/Adobe Line Graph Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-DBL-080 | 24.5 | 面积图 / Area Graph Tool | — | 未选对象 | 25.33, 366.67 | 图表类型。 [分表](graph-type.md) | `ai:tool/Adobe Area Graph Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-DBL-081 | 24.6 | 散点图 / Scatter Graph Tool | — | 未选对象 | 25.33, 366.67 | 图表类型。 [分表](graph-type.md) | `ai:tool/Adobe Scatter Graph Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-DBL-082 | 24.7 | 饼图 / Pie Graph Tool | — | 未选对象 | 25.33, 366.67 | 图表类型。 [分表](graph-type.md) | `ai:tool/Adobe Pie Graph Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-DBL-083 | 24.8 | 雷达图 / Radar Graph Tool | — | 未选对象 | 25.33, 366.67 | 图表类型。 [分表](graph-type.md) | `ai:tool/Adobe Radar Graph Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-DBL-084 | 25 | 画板 / Artboard Tool | Shift+O | 未选对象 | 55.33, 366.67 | 画板选项，画板名称被全选。 [分表](artboard-options.md) | `ai:tool/Adobe Crop Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-DBL-085 | 26 | 切片 / Slice Tool | Shift+K | 未选对象 | 25.33, 390.67 | 没看到新窗口。 | `ai:tool/Adobe Slice Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-DBL-086 | 26.1 | 切片选择 / Slice Selection Tool | — | 未选对象 | 25.33, 390.67 | 没看到新窗口。 | `ai:tool/Adobe Slice Select Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-DBL-087 | 27 | 抓手 / Hand Tool | H | 未选对象 | 55.33, 390.67 | 画板居中适合窗口。47.06% → 123.76%，脚本缩放值 1 → 2.63。 | `ai:tool/Adobe Scroll Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-DBL-088 | 27.1 | 旋转视图 / Rotate View Tool | Shift+H | 未选对象 | 55.33, 390.67 | 没看到新窗口。 | `ai:tool/Adobe Rotate Canvas Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-DBL-089 | 27.2 | 打印拼贴 / Print Tiling Tool | — | 未选对象 | 55.33, 390.67 | 没看到新窗口。 | `ai:tool/Adobe Page Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-DBL-090 | 28 | 路径上的对象 / Objects on Path Tool | — | 未选对象 | 25.33, 414.67 | 路径上的对象工具选项，九点框居中、角度 0°。 [分表](objects-on-path-options.md) | `ai:tool/Adobe Constraints Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-DBL-091 | 29 | 缩放 / Zoom Tool | Z | 抓手双击后，画布 123.76% | 55.33, 414.67 | 回到实际大小。123.76% → 100%，脚本缩放值 2.63 → 2.125。 | `ai:tool/Adobe Zoom Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |

## 20 个工具的双击与画板单击对照

画布 47.06%，未选对象。在画板白色区域单击，与双击工具栏按钮分别实测。按画板左上角起算，落点 (400, 330) 物理 px。系统 150% 折算到 100% 为 (266.67, 220) px。只把画布换到 100% 而保留系统缩放时，折算为 (850, 701.25) 物理 px。两列沿用原有编号，未增加双击次数。

- 螺旋线、矩形、圆角矩形、椭圆、多边形和星形双击没有新窗口，单击画板会打开尺寸窗口。
- 直线段、弧形、两种网格和光晕有同名选项窗口。弧形两张图右上方的方块不同。光晕预览在双击时灰显未选，画板单击时已选。
- 九个图表工具双击进入图表类型，画板单击进入宽高窗口。

| 工具 | 工具栏双击 | 画板单击 | 画板窗口 | 工具 ID |
|---|---|---|---|---|
| 直线段 / Line Segment Tool | AI-DBL-019 直线段工具选项。 | [AI-LINEDRAW-001](line-segment-size.md) | 直线段工具选项 / Line Segment Tool Options | `ai:tool/Adobe Line Tool` |
| 弧形 / Arc Tool | AI-DBL-020 弧线段工具选项。 | [AI-ARCDRAW-001](arc-size.md) | 弧线段工具选项 / Arc Segment Tool Options | `ai:tool/Adobe Arc Tool` |
| 螺旋线 / Spiral Tool | AI-DBL-021 没看到新窗口。 | [AI-SPIRALDRAW-001](spiral-size.md) | 螺旋线 / Spiral | `ai:tool/Adobe Shape Construction Spiral Tool` |
| 矩形网格 / Rectangular Grid Tool | AI-DBL-022 矩形网格工具选项。 | [AI-RECTGRIDDRAW-001](rectangular-grid-size.md) | 矩形网格工具选项 / Rectangular Grid Tool Options | `ai:tool/Adobe Rectangular Grid Tool` |
| 极坐标网格 / Polar Grid Tool | AI-DBL-023 极坐标网格工具选项。 | [AI-POLARGRIDDRAW-001](polar-grid-size.md) | 极坐标网格工具选项 / Polar Grid Tool Options | `ai:tool/Adobe Polar Grid Tool` |
| 矩形 / Rectangle Tool | AI-DBL-024 没看到新窗口。 | [AI-RECTDRAW-001](rectangle-size.md) | 矩形 / Rectangle | `ai:tool/Adobe Rectangle Shape Tool` |
| 圆角矩形 / Rounded Rectangle Tool | AI-DBL-025 没看到新窗口。 | [AI-ROUNDDRAW-001](rounded-rectangle-size.md) | 圆角矩形 / Rounded Rectangle | `ai:tool/Adobe Rounded Rectangle Tool` |
| 椭圆 / Ellipse Tool | AI-DBL-026 没看到新窗口。 | [AI-ELLIPSEDRAW-001](ellipse-size.md) | 椭圆 / Ellipse | `ai:tool/Adobe Ellipse Shape Tool` |
| 多边形 / Polygon Tool | AI-DBL-027 没看到新窗口。 | [AI-POLYDRAW-001](polygon-size.md) | 多边形 / Polygon | `ai:tool/Adobe Shape Construction Regular Polygon Tool` |
| 星形 / Star Tool | AI-DBL-028 没看到新窗口。 | [AI-STARDRAW-001](star-size.md) | 星形 / Star | `ai:tool/Adobe Shape Construction Star Tool` |
| 光晕 / Flare Tool | AI-DBL-029 光晕工具选项。 | [AI-FLAREDRAW-001](flare-size.md) | 光晕工具选项 / Flare Tool Options | `ai:tool/Adobe Flare Tool` |
| 柱形图 / Column Graph Tool | AI-DBL-075 图表类型。 | [AI-GRAPHDRAW-001](graph-size.md) | 图表 / Graph | `ai:tool/Adobe Column Graph Tool` |
| 堆积柱形图 / Stacked Column Graph Tool | AI-DBL-076 图表类型。 | [AI-GRAPHDRAW-007](graph-size.md) | 图表 / Graph | `ai:tool/Adobe Stacked Column Graph Tool` |
| 条形图 / Bar Graph Tool | AI-DBL-077 图表类型。 | [AI-GRAPHDRAW-008](graph-size.md) | 图表 / Graph | `ai:tool/Adobe Bar Graph Tool` |
| 堆积条形图 / Stacked Bar Graph Tool | AI-DBL-078 图表类型。 | [AI-GRAPHDRAW-009](graph-size.md) | 图表 / Graph | `ai:tool/Adobe Stacked Bar Graph Tool` |
| 折线图 / Line Graph Tool | AI-DBL-079 图表类型。 | [AI-GRAPHDRAW-010](graph-size.md) | 图表 / Graph | `ai:tool/Adobe Line Graph Tool` |
| 面积图 / Area Graph Tool | AI-DBL-080 图表类型。 | [AI-GRAPHDRAW-011](graph-size.md) | 图表 / Graph | `ai:tool/Adobe Area Graph Tool` |
| 散点图 / Scatter Graph Tool | AI-DBL-081 图表类型。 | [AI-GRAPHDRAW-012](graph-size.md) | 图表 / Graph | `ai:tool/Adobe Scatter Graph Tool` |
| 饼图 / Pie Graph Tool | AI-DBL-082 图表类型。 | [AI-GRAPHDRAW-013](graph-size.md) | 图表 / Graph | `ai:tool/Adobe Pie Graph Tool` |
| 雷达图 / Radar Graph Tool | AI-DBL-083 图表类型。 | [AI-GRAPHDRAW-014](graph-size.md) | 图表 / Graph | `ai:tool/Adobe Radar Graph Tool` |

## 选择工具的空选区对照

| 编号 | 槽 | 工具及英文对照 | 清单键位 | 开始 | 双击点 | 结果 | 清单 ID |
|---|---|---|---|---|---|---|---|
| AI-DBL-092 | 0 | 选择 / Selection Tool | — | 未选对象 | 25.33, 78.67 | 没看到新窗口。 | `ai:tool/Adobe Select Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-DBL-093 | 1 | 直接选择 / Direct Selection Tool | — | 未选对象 | 55.33, 78.67 | 没看到新窗口。 | `ai:tool/Adobe Direct Select Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-DBL-094 | 1.1 | 编组选择 / Group Selection Tool | — | 未选对象 | 55.33, 78.67 | 没看到新窗口。 | `ai:tool/Adobe Direct Object Select Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |

## 开窗尺寸和编辑区

按入口编号末三位检索。尺寸来自选项窗本机截图和分表，单位为系统 100% 的 px。没有打开英文界面。原生框数只数该截图状态下读到的编辑区，滑块、复选框和自绘部件不计。只有切换方式后才出现的字段可能不在首屏。表内用短横线表示这一页没有读到原生框。每个工具的清单 ID 和复测条件沿用上方同编号行。

| 序 | 工具 | 窗口 / 对照译名 | 宽 × 高 | 原生框数 | 本机截图 |
|---|---|---|---|---|---|
| 001 | 选择 | [移动 / Move](transform-tool-options.md) | 340.67 × 418.67 | 4 | tool-select.png |
| 002 | 直接选择 | [移动 / Move](transform-tool-options.md) | 340.67 × 418.67 | 4 | tool-direct-select.png |
| 003 | 编组选择 | [移动 / Move](transform-tool-options.md) | 340.67 × 418.67 | 4 | tool-direct-object-select.png |
| 019 | 直线段 | [直线段工具选项 / Line Segment Tool Options](line-tool-options.md) | 234 × 231.33 | 2 | tool-line.png |
| 020 | 弧形 | [弧线段工具选项 / Arc Segment Tool Options](line-tool-options.md) | 364 × 316.67 | 3 | tool-arc.png |
| 022 | 矩形网格 | [矩形网格工具选项 / Rectangular Grid Tool Options](line-tool-options.md) | 344 × 523.33 | 6 | tool-rectangular-grid.png |
| 023 | 极坐标网格 | [极坐标网格工具选项 / Polar Grid Tool Options](line-tool-options.md) | 344 × 523.33 | 6 | tool-polar-grid.png |
| 029 | 光晕 | [光晕工具选项 / Flare Tool Options](flare-tool-options.md) | 438.67 × 444.67 | 12 | tool-flare.png |
| 030 | 画笔 | [画笔工具选项 / Paintbrush Tool Options](brush-tool-options.md) | 356.67 × 351.33 | 1 | tool-brush.png |
| 031 | 斑点画笔 | [斑点画笔工具选项 / Blob Brush Tool Options](brush-tool-options.md) | 530.67 × 506.67 | 6 | tool-blob-brush.png |
| 033 | 铅笔 | [铅笔工具选项 / Pencil Tool Options](brush-tool-options.md) | 374 × 459.33 | 2 | tool-freehand.png |
| 034 | 平滑 | [平滑工具选项 / Smooth Tool Options](brush-tool-options.md) | 336 × 201.33 | — | tool-freehand-smooth.png |
| 037 | 橡皮擦 | [橡皮擦工具选项 / Eraser Tool Options](brush-tool-options.md) | 510.67 × 354.67 | 6 | tool-eraser.png |
| 040 | 旋转 | [旋转 / Rotate](transform-tool-options.md) | 340.67 × 264.67 | 1 | tool-rotate.png |
| 041 | 镜像 | [镜像 / Reflect](transform-tool-options.md) | 340.67 × 369.33 | 1 | tool-reflect.png |
| 042 | 比例缩放 | [比例缩放 / Scale](transform-tool-options.md) | 340.67 × 435.33 | 3 | tool-scale.png |
| 043 | 倾斜 | [倾斜 / Shear](transform-tool-options.md) | 340.67 × 414.67 | 2 | tool-shear.png |
| 046 | 变形 | [变形工具选项 / Warp Tool Options](warp-tool-options.md) | 382 × 501.33 | 6 | tool-warp.png |
| 047 | 旋转扭曲 | [旋转扭曲工具选项 / Twirl Tool Options](warp-tool-options.md) | 382 × 531.33 | 7 | tool-new-twirl.png |
| 048 | 收缩 | [收缩工具选项 / Pucker Tool Options](warp-tool-options.md) | 382 × 501.33 | 6 | tool-pucker.png |
| 049 | 膨胀 | [膨胀工具选项 / Bloat Tool Options](warp-tool-options.md) | 382 × 501.33 | 6 | tool-bloat.png |
| 050 | 扇贝 | [扇贝工具选项 / Scallop Tool Options](warp-tool-options.md) | 382 × 577.33 | 6 | tool-scallop.png |
| 051 | 晶格化 | [晶格化工具选项 / Crystallize Tool Options](warp-tool-options.md) | 382 × 577.33 | 6 | tool-cyrstallize.png |
| 052 | 皱褶 | [皱褶工具选项 / Wrinkle Tool Options](warp-tool-options.md) | 382 × 639.33 | 8 | tool-wrinkle.png |
| 055 | 形状生成器 | [形状生成器工具选项 / Shape Builder Tool Options](shape-builder-options.md) | 384.67 × 626.67 | 1 | tool-shape-builder.png |
| 056 | 实时上色 | [实时上色工具选项 / Live Paint Bucket Tool Options](live-paint-options.md) | 346 × 324.67 | 1 | tool-planar-paintbucket.png |
| 057 | 实时上色选择 | [实时上色选择选项 / Live Paint Selection Options](live-paint-options.md) | 284.67 × 299.33 | 1 | tool-planar-face-select.png |
| 058 | 透视网格 | [透视网格选项 / Perspective Grid Options](perspective-grid-options.md) | 234 × 352.67 | — | tool-perspective-grid.png |
| 059 | 透视选区 | [透视网格选项 / Perspective Grid Options](perspective-grid-options.md) | 234 × 352.67 | — | tool-perspective-selection.png |
| 062 | 维度 | [尺寸工具选项 / Dimension Tool Options](dimension-tool-options.md) | 460 × 609.33 | 7 | tool-dimension.png |
| 063 | 吸管 | [吸管选项 / Eyedropper Options](eyedropper-options.md) | 488.67 × 518.67 | — | tool-eyedropper.png |
| 065 | 度量 | [首选项 / Preferences](preferences-guides-grid.md) | 764.67 × 788.67 | 3 | tool-measure.png |
| 066 | 混合 | [混合选项 / Blend Options](blend-options.md) | 320.67 × 206.67 | — | tool-blend.png |
| 067 | 符号喷枪 | [符号工具选项 / Symbolism Tools Options](symbol-tool-options.md) | 452 × 420.67 | 3 | tool-symbol-sprayer.png |
| 068 | 符号移位器 | [符号工具选项 / Symbolism Tools Options](symbol-tool-options.md) | 452 × 420.67 | 3 | tool-symbol-shifter.png |
| 069 | 符号紧缩器 | [符号工具选项 / Symbolism Tools Options](symbol-tool-options.md) | 452 × 420.67 | 3 | tool-symbol-scruncher.png |
| 070 | 符号缩放器 | [符号工具选项 / Symbolism Tools Options](symbol-tool-options.md) | 452 × 420.67 | 3 | tool-symbol-sizer.png |
| 071 | 符号旋转器 | [符号工具选项 / Symbolism Tools Options](symbol-tool-options.md) | 452 × 420.67 | 3 | tool-symbol-spinner.png |
| 072 | 符号着色器 | [符号工具选项 / Symbolism Tools Options](symbol-tool-options.md) | 452 × 420.67 | 3 | tool-symbol-stainer.png |
| 073 | 符号滤色器 | [符号工具选项 / Symbolism Tools Options](symbol-tool-options.md) | 452 × 420.67 | 3 | tool-symbol-screener.png |
| 074 | 符号样式器 | [符号工具选项 / Symbolism Tools Options](symbol-tool-options.md) | 452 × 420.67 | 3 | tool-symbol-styler.png |
| 075 | 柱形图 | [图表类型 / Graph Type](graph-type.md) | 528.67 × 501.33 | 2 | tool-column-graph.png |
| 076 | 堆积柱形图 | [图表类型 / Graph Type](graph-type.md) | 528.67 × 501.33 | 2 | tool-stacked-column-graph.png |
| 077 | 条形图 | [图表类型 / Graph Type](graph-type.md) | 528.67 × 501.33 | 2 | tool-bar-graph.png |
| 078 | 堆积条形图 | [图表类型 / Graph Type](graph-type.md) | 528.67 × 501.33 | 2 | tool-stacked-bar-graph.png |
| 079 | 折线图 | [图表类型 / Graph Type](graph-type.md) | 528.67 × 501.33 | 1 | tool-line-graph.png |
| 080 | 面积图 | [图表类型 / Graph Type](graph-type.md) | 528.67 × 501.33 | — | tool-area-graph.png |
| 081 | 散点图 | [图表类型 / Graph Type](graph-type.md) | 528.67 × 501.33 | 1 | tool-scatter-graph.png |
| 082 | 饼图 | [图表类型 / Graph Type](graph-type.md) | 528.67 × 501.33 | — | tool-pie-graph.png |
| 083 | 雷达图 | [图表类型 / Graph Type](graph-type.md) | 528.67 × 501.33 | 1 | tool-radar-graph.png |
| 084 | 画板 | [画板选项 / Artboard Options](artboard-options.md) | 418 × 647.33 | 6 | tool-crop.png |
| 090 | 路径上的对象 | [路径上的对象工具选项 / Objects on Path Tool Options](objects-on-path-options.md) | 356 × 171.33 | 1 | tool-constraints.png |

## 输入与失焦读数

下表把各分表中明确记录了字段名、初值和输入值的 289 次数字输入按工具和字段合成 144 行。原编号可回查输入顺序、前置选项、警告和截图。左侧初值取该组的首位读数。先测试大数再输入较小值的行，第二次操作可能从前一次的结果开始。排序保持分表原顺序。没有新增双击或键盘测试。

- 表内箭头左侧是键入内容，右侧是操作后的显示值。输入被截断、自动换算或回到原值时，仅凭此表无法确定真实边界。符号工具的密度可能带入上一页，初值只代表当时的页面。
- 移动窗口按选择工具归类。度量进入首选项，数值试验按参考线和网格的菜单入口记录。未把同一窗口的测量分别算在其他工具名下。
- 模式切换、联动数值、非数字选项和滑块端点仍见各分表，包括[画笔随机变化量](brush-tool-options.md)、[图表轴范围](graph-type.md)、[符号喷枪六个下拉](symbol-tool-options.md)和[尺寸箭头](dimension-tool-options.md)。

| 序 | 工具 | 字段 | 初值 | 输入 → 结果 | 分表原编号 |
|---|---|---|---|---|---|
| 001 | [选择](transform-tool-options.md) | 水平 / Horizontal | 0 pt | 99999 → 16383 pt、-99999 → -16383 pt | AI-TRANSFORMFIELDS-001、AI-TRANSFORMFIELDS-002 |
| 001 | [选择](transform-tool-options.md) | 垂直 / Vertical | 0 pt | 99999 → 16383 pt、-99999 → -16383 pt | AI-TRANSFORMFIELDS-003、AI-TRANSFORMFIELDS-004 |
| 001 | [选择](transform-tool-options.md) | 距离 / Distance | 0 pt | 99999 → 12219 pt、-99999 → -12219 pt | AI-TRANSFORMFIELDS-005、AI-TRANSFORMFIELDS-006 |
| 001 | [选择](transform-tool-options.md) | 角度 / Angle | 0° | 99999 → 360°、-99999 → -360° | AI-TRANSFORMFIELDS-007、AI-TRANSFORMFIELDS-008 |
| 019 | [直线段](line-tool-options.md) | 长度 / Length | 100 pt | 99999 → 16383 pt、-99 → 1 pt | AI-LINEFIELDS-001、AI-LINEFIELDS-002 |
| 019 | [直线段](line-tool-options.md) | 角度 / Angle | 45° | 99999 → 360°、-99 → 0° | AI-LINEFIELDS-003、AI-LINEFIELDS-004 |
| 020 | [弧形](line-tool-options.md) | X 轴长度 / Length X-Axis | 100 pt | 99999 → 16383 pt、-99999 → 1 pt | AI-LINEFIELDS-005、AI-LINEFIELDS-006 |
| 020 | [弧形](line-tool-options.md) | Y 轴长度 / Length Y-Axis | 100 pt | 99999 → 16383 pt、-99999 → 1 pt | AI-LINEFIELDS-007、AI-LINEFIELDS-008 |
| 020 | [弧形](line-tool-options.md) | 斜率 / Slope | 50 | 99999 → 100、-99999 → -100 | AI-LINEFIELDS-009、AI-LINEFIELDS-010 |
| 022 | [矩形网格](line-tool-options.md) | 宽度 / Width | 100 pt | 99999 → 16383 pt、-99999 → 1 pt | AI-LINEFIELDS-011、AI-LINEFIELDS-012 |
| 022 | [矩形网格](line-tool-options.md) | 高度 / Height | 100 pt | 99999 → 16383 pt、-99999 → 1 pt | AI-LINEFIELDS-013、AI-LINEFIELDS-014 |
| 022 | [矩形网格](line-tool-options.md) | 水平数量 / Horizontal Dividers | 5 | 99999 → 999、-99999 → 0 | AI-LINEFIELDS-015、AI-LINEFIELDS-016 |
| 022 | [矩形网格](line-tool-options.md) | 水平倾斜 / Horizontal Skew | 0% | 99999 → 500%、-99999 → -500% | AI-LINEFIELDS-017、AI-LINEFIELDS-018 |
| 022 | [矩形网格](line-tool-options.md) | 垂直数量 / Vertical Dividers | 5 | 99999 → 999、-99999 → 0 | AI-LINEFIELDS-019、AI-LINEFIELDS-020 |
| 022 | [矩形网格](line-tool-options.md) | 垂直倾斜 / Vertical Skew | 0% | 99999 → 500%、-99999 → -500% | AI-LINEFIELDS-021、AI-LINEFIELDS-022 |
| 023 | [极坐标网格](line-tool-options.md) | 宽度 / Width | 100 pt | 99999 → 16383 pt、-99999 → 1 pt | AI-LINEFIELDS-023、AI-LINEFIELDS-024 |
| 023 | [极坐标网格](line-tool-options.md) | 高度 / Height | 100 pt | 99999 → 16383 pt、-99999 → 1 pt | AI-LINEFIELDS-025、AI-LINEFIELDS-026 |
| 023 | [极坐标网格](line-tool-options.md) | 同心圆数量 / Concentric Dividers | 5 | 99999 → 999、-99999 → 0 | AI-LINEFIELDS-027、AI-LINEFIELDS-028 |
| 023 | [极坐标网格](line-tool-options.md) | 同心圆倾斜 / Concentric Skew | 0% | 99999 → 500%、-99999 → -500% | AI-LINEFIELDS-029、AI-LINEFIELDS-030 |
| 023 | [极坐标网格](line-tool-options.md) | 径向数量 / Radial Dividers | 5 | 99999 → 999、-99999 → 0 | AI-LINEFIELDS-031、AI-LINEFIELDS-032 |
| 023 | [极坐标网格](line-tool-options.md) | 径向倾斜 / Radial Skew | 0% | 99999 → 500%、-99999 → -500% | AI-LINEFIELDS-033、AI-LINEFIELDS-034 |
| 029 | [光晕](flare-tool-options.md) | 居中直径 / Center Diameter | 100 pt | 99999 → 1000 pt、-99999 → 1 pt | AI-FLARE-001、AI-FLARE-002 |
| 029 | [光晕](flare-tool-options.md) | 光晕增大 / Halo Growth | 20% | 99999 → 300%、-99999 → 0% | AI-FLARE-003、AI-FLARE-004 |
| 029 | [光晕](flare-tool-options.md) | 居中不透明度 / Center Opacity | 50% | 99999 → 100%、-99999 → 0% | AI-FLARE-005、AI-FLARE-006 |
| 029 | [光晕](flare-tool-options.md) | 光晕模糊度 / Halo Fuzziness | 50% | 99999 → 100%、-99999 → 0% | AI-FLARE-007、AI-FLARE-008 |
| 029 | [光晕](flare-tool-options.md) | 居中亮度 / Center Brightness | 30% | 99999 → 100%、-99999 → 0% | AI-FLARE-009、AI-FLARE-010 |
| 029 | [光晕](flare-tool-options.md) | 射线数量 / Rays Number | 15 | 99999 → 50、-99999 → 0 | AI-FLARE-011、AI-FLARE-012 |
| 029 | [光晕](flare-tool-options.md) | 环形路径 / Rings Path | 300 pt | 99999 → 1000 pt、-99999 → 0 pt | AI-FLARE-013、AI-FLARE-014 |
| 029 | [光晕](flare-tool-options.md) | 射线最长 / Rays Longest | 300% | 99999 → 1000%、-99999 → 0% | AI-FLARE-015、AI-FLARE-016 |
| 029 | [光晕](flare-tool-options.md) | 环形数量 / Rings Number | 10 | 99999 → 50、-99999 → 0 | AI-FLARE-017、AI-FLARE-018 |
| 029 | [光晕](flare-tool-options.md) | 射线模糊度 / Rays Fuzziness | 100% | 99999 → 100%、-99999 → 0% | AI-FLARE-019、AI-FLARE-020 |
| 029 | [光晕](flare-tool-options.md) | 环形最大 / Rings Largest | 50% | 99999 → 250%、-99999 → 0% | AI-FLARE-021、AI-FLARE-022 |
| 029 | [光晕](flare-tool-options.md) | 环形方向 / Rings Direction | 45° | 99999 → 359°、-99999 → 0° | AI-FLARE-023、AI-FLARE-024 |
| 030 | [画笔](brush-tool-options.md) | 范围 / Within | 12 px | 99999 → 20 px、-99999 → 2 px | AI-BRUSHINPUT-001、AI-BRUSHINPUT-002 |
| 031 | [斑点画笔](brush-tool-options.md) | 大小 / Size | 10 pt | 99999 → 1296 pt、-99999 → 1 pt | AI-BRUSHINPUT-003、AI-BRUSHINPUT-004 |
| 031 | [斑点画笔](brush-tool-options.md) | 角度 / Angle | 0° | 99999 → 180°、-99999 → -180° | AI-BRUSHINPUT-005、AI-BRUSHINPUT-006 |
| 031 | [斑点画笔](brush-tool-options.md) | 圆度 / Roundness | 100% | 99999 → 100%、-99999 → 0% | AI-BRUSHINPUT-007、AI-BRUSHINPUT-008 |
| 033 | [铅笔](brush-tool-options.md) | 闭合距离 / Close paths within | 15 px | 99999 → 20 px、-99999 → 0 px | AI-BRUSHINPUT-009、AI-BRUSHINPUT-010 |
| 033 | [铅笔](brush-tool-options.md) | 范围 / Within | 6 px | 99999 → 20 px、-99999 → 0 px | AI-BRUSHINPUT-011、AI-BRUSHINPUT-012 |
| 037 | [橡皮擦](brush-tool-options.md) | 角度 / Angle | 0° | 99999 → 180°、-99999 → -180° | AI-BRUSHINPUT-013、AI-BRUSHINPUT-014 |
| 037 | [橡皮擦](brush-tool-options.md) | 圆度 / Roundness | 100% | 99999 → 100%、-99999 → 0% | AI-BRUSHINPUT-015、AI-BRUSHINPUT-016 |
| 037 | [橡皮擦](brush-tool-options.md) | 大小 / Size | 10 pt | 99999 → 1296 pt、-99999 → 0 pt | AI-BRUSHINPUT-017、AI-BRUSHINPUT-018 |
| 040 | [旋转](transform-tool-options.md) | 角度 / Angle | 0° | 99999 → 360°、-99999 → -360° | AI-TRANSFORMFIELDS-009、AI-TRANSFORMFIELDS-010 |
| 041 | [镜像](transform-tool-options.md) | 角度 / Angle | 90° | 99999 → 360°、-99999 → -360° | AI-TRANSFORMFIELDS-011、AI-TRANSFORMFIELDS-012 |
| 042 | [比例缩放](transform-tool-options.md) | 等比 / Uniform | 100% | 99999 → 20000%、-99999 → -20000% | AI-TRANSFORMFIELDS-013、AI-TRANSFORMFIELDS-014 |
| 042 | [比例缩放](transform-tool-options.md) | 水平 / Horizontal | 100% | 99999 → 20000%、-99999 → -20000% | AI-TRANSFORMFIELDS-015、AI-TRANSFORMFIELDS-016 |
| 042 | [比例缩放](transform-tool-options.md) | 垂直 / Vertical | 100% | 99999 → 20000%、-99999 → -20000% | AI-TRANSFORMFIELDS-017、AI-TRANSFORMFIELDS-018 |
| 043 | [倾斜](transform-tool-options.md) | 倾斜角度 / Shear Angle | 0° | 99999 → 360°、-99999 → -360° | AI-TRANSFORMFIELDS-019、AI-TRANSFORMFIELDS-020 |
| 043 | [倾斜](transform-tool-options.md) | 轴角度 / Axis Angle | 0° | 99999 → 360°、-99999 → -360° | AI-TRANSFORMFIELDS-021、AI-TRANSFORMFIELDS-022 |
| 046 | [变形](warp-tool-options.md) | 宽度 / Width | 100 pt | 99999 → 1000 pt、-99999 → 1 pt | AI-WARPINPUT-001、AI-WARPINPUT-002 |
| 046 | [变形](warp-tool-options.md) | 高度 / Height | 100 pt | 99999 → 1000 pt、-99999 → 1 pt | AI-WARPINPUT-003、AI-WARPINPUT-004 |
| 046 | [变形](warp-tool-options.md) | 角度 / Angle | 0° | 99999 → 360°、-99999 → -360° | AI-WARPINPUT-005、AI-WARPINPUT-006 |
| 046 | [变形](warp-tool-options.md) | 强度 / Intensity | 50% | 99999 → 100%、-99999 → 1% | AI-WARPINPUT-007、AI-WARPINPUT-008 |
| 046 | [变形](warp-tool-options.md) | 细节 / Detail | 2 | 99999 → 10、-99999 → 1 | AI-WARPINPUT-009、AI-WARPINPUT-010 |
| 046 | [变形](warp-tool-options.md) | 简化 / Simplify | 50 | 99999 → 100、-99999 → 0.2 | AI-WARPINPUT-011、AI-WARPINPUT-012 |
| 047 | [旋转扭曲](warp-tool-options.md) | 宽度 / Width | 100 pt | 99999 → 1000 pt、-99999 → 1 pt | AI-WARPINPUT-013、AI-WARPINPUT-014 |
| 047 | [旋转扭曲](warp-tool-options.md) | 高度 / Height | 100 pt | 99999 → 1000 pt、-99999 → 1 pt | AI-WARPINPUT-015、AI-WARPINPUT-016 |
| 047 | [旋转扭曲](warp-tool-options.md) | 角度 / Angle | 0° | 99999 → 360°、-99999 → -360° | AI-WARPINPUT-017、AI-WARPINPUT-018 |
| 047 | [旋转扭曲](warp-tool-options.md) | 强度 / Intensity | 50% | 99999 → 100%、-99999 → 1% | AI-WARPINPUT-019、AI-WARPINPUT-020 |
| 047 | [旋转扭曲](warp-tool-options.md) | 旋转扭曲速率 / Twirl Rate | 40° | 99999 → 180°、-99999 → -180° | AI-WARPINPUT-021、AI-WARPINPUT-022 |
| 047 | [旋转扭曲](warp-tool-options.md) | 细节 / Detail | 2 | 99999 → 10、-99999 → 1 | AI-WARPINPUT-023、AI-WARPINPUT-024 |
| 047 | [旋转扭曲](warp-tool-options.md) | 简化 / Simplify | 50 | 99999 → 100、-99999 → 0.2 | AI-WARPINPUT-025、AI-WARPINPUT-026 |
| 048 | [收缩](warp-tool-options.md) | 宽度 / Width | 100 pt | 99999 → 1000 pt、-99999 → 1 pt | AI-WARPINPUT-027、AI-WARPINPUT-028 |
| 048 | [收缩](warp-tool-options.md) | 高度 / Height | 100 pt | 99999 → 1000 pt、-99999 → 1 pt | AI-WARPINPUT-029、AI-WARPINPUT-030 |
| 048 | [收缩](warp-tool-options.md) | 角度 / Angle | 0° | 99999 → 360°、-99999 → -360° | AI-WARPINPUT-031、AI-WARPINPUT-032 |
| 048 | [收缩](warp-tool-options.md) | 强度 / Intensity | 50% | 99999 → 100%、-99999 → 1% | AI-WARPINPUT-033、AI-WARPINPUT-034 |
| 048 | [收缩](warp-tool-options.md) | 细节 / Detail | 2 | 99999 → 10、-99999 → 1 | AI-WARPINPUT-035、AI-WARPINPUT-036 |
| 048 | [收缩](warp-tool-options.md) | 简化 / Simplify | 50 | 99999 → 100、-99999 → 0.2 | AI-WARPINPUT-037、AI-WARPINPUT-038 |
| 049 | [膨胀](warp-tool-options.md) | 宽度 / Width | 100 pt | 99999 → 1000 pt、-99999 → 1 pt | AI-WARPINPUT-039、AI-WARPINPUT-040 |
| 049 | [膨胀](warp-tool-options.md) | 高度 / Height | 100 pt | 99999 → 1000 pt、-99999 → 1 pt | AI-WARPINPUT-041、AI-WARPINPUT-042 |
| 049 | [膨胀](warp-tool-options.md) | 角度 / Angle | 0° | 99999 → 360°、-99999 → -360° | AI-WARPINPUT-043、AI-WARPINPUT-044 |
| 049 | [膨胀](warp-tool-options.md) | 强度 / Intensity | 50% | 99999 → 100%、-99999 → 1% | AI-WARPINPUT-045、AI-WARPINPUT-046 |
| 049 | [膨胀](warp-tool-options.md) | 细节 / Detail | 2 | 99999 → 10、-99999 → 1 | AI-WARPINPUT-047、AI-WARPINPUT-048 |
| 049 | [膨胀](warp-tool-options.md) | 简化 / Simplify | 50 | 99999 → 100、-99999 → 0.2 | AI-WARPINPUT-049、AI-WARPINPUT-050 |
| 050 | [扇贝](warp-tool-options.md) | 宽度 / Width | 100 pt | 99999 → 1000 pt、-99999 → 1 pt | AI-WARPINPUT-051、AI-WARPINPUT-052 |
| 050 | [扇贝](warp-tool-options.md) | 高度 / Height | 100 pt | 99999 → 1000 pt、-99999 → 1 pt | AI-WARPINPUT-053、AI-WARPINPUT-054 |
| 050 | [扇贝](warp-tool-options.md) | 角度 / Angle | 0° | 99999 → 360°、-99999 → -360° | AI-WARPINPUT-055、AI-WARPINPUT-056 |
| 050 | [扇贝](warp-tool-options.md) | 强度 / Intensity | 50% | 99999 → 100%、-99999 → 1% | AI-WARPINPUT-057、AI-WARPINPUT-058 |
| 050 | [扇贝](warp-tool-options.md) | 复杂性 / Complexity | 1 | 99999 → 15、-99999 → 0 | AI-WARPINPUT-059、AI-WARPINPUT-060 |
| 050 | [扇贝](warp-tool-options.md) | 细节 / Detail | 2 | 99999 → 10、-99999 → 1 | AI-WARPINPUT-061、AI-WARPINPUT-062 |
| 051 | [晶格化](warp-tool-options.md) | 宽度 / Width | 100 pt | 99999 → 1000 pt、-99999 → 1 pt | AI-WARPINPUT-063、AI-WARPINPUT-064 |
| 051 | [晶格化](warp-tool-options.md) | 高度 / Height | 100 pt | 99999 → 1000 pt、-99999 → 1 pt | AI-WARPINPUT-065、AI-WARPINPUT-066 |
| 051 | [晶格化](warp-tool-options.md) | 角度 / Angle | 0° | 99999 → 360°、-99999 → -360° | AI-WARPINPUT-067、AI-WARPINPUT-068 |
| 051 | [晶格化](warp-tool-options.md) | 强度 / Intensity | 50% | 99999 → 100%、-99999 → 1% | AI-WARPINPUT-069、AI-WARPINPUT-070 |
| 051 | [晶格化](warp-tool-options.md) | 复杂性 / Complexity | 1 | 99999 → 15、-99999 → 0 | AI-WARPINPUT-071、AI-WARPINPUT-072 |
| 051 | [晶格化](warp-tool-options.md) | 细节 / Detail | 2 | 99999 → 10、-99999 → 1 | AI-WARPINPUT-073、AI-WARPINPUT-074 |
| 052 | [皱褶](warp-tool-options.md) | 宽度 / Width | 100 pt | 99999 → 1000 pt、-99 → 1 pt | AI-WRINKLE-001、AI-WRINKLE-002 |
| 052 | [皱褶](warp-tool-options.md) | 高度 / Height | 100 pt | 99999 → 1000 pt、-99 → 1 pt | AI-WRINKLE-003、AI-WRINKLE-004 |
| 052 | [皱褶](warp-tool-options.md) | 角度 / Angle | 0° | 99999 → 360°、-99 → -99°、-99999 → -360° | AI-WRINKLE-005、AI-WRINKLE-006、AI-WRINKLE-007 |
| 052 | [皱褶](warp-tool-options.md) | 强度 / Intensity | 50% | 99999 → 100%、-99 → 1% | AI-WRINKLE-008、AI-WRINKLE-009 |
| 052 | [皱褶](warp-tool-options.md) | 水平 / Horizontal | 0% | 99999 → 100%、-99 → 0% | AI-WRINKLE-010、AI-WRINKLE-011 |
| 052 | [皱褶](warp-tool-options.md) | 垂直 / Vertical | 100% | 99999 → 100%、-99 → 0% | AI-WRINKLE-012、AI-WRINKLE-013 |
| 052 | [皱褶](warp-tool-options.md) | 复杂性 / Complexity | 1 | 99999 → 15、-99 → 0 | AI-WRINKLE-014、AI-WRINKLE-015 |
| 052 | [皱褶](warp-tool-options.md) | 细节 / Detail | 2 | 99999 → 10、-99 → 1 | AI-WRINKLE-016、AI-WRINKLE-017 |
| 055 | [形状生成器](shape-builder-options.md) | 自定间隙长度 / Custom Gap Length | 3 pt | 99999 → 72 pt、-99999 → 0.01 pt | AI-GAP-001、AI-GAP-002 |
| 056 | [实时上色](live-paint-options.md) | 突出显示宽度 / Highlight Width | 4 pt | 99999 → 72 pt、-99999 → 1 pt | AI-LIVEPAINT-001、AI-LIVEPAINT-002 |
| 057 | [实时上色选择](live-paint-options.md) | 突出显示宽度 / Highlight Width | 4 pt | 99999 → 72 pt、-99999 → 1 pt | AI-LIVEPAINT-003、AI-LIVEPAINT-004 |
| 062 | [维度](dimension-tool-options.md) | 尺寸线粗细 / Dimension Line Weight | 1 pt | 99999 → 1000 pt、-99999 → 0.001 pt | AI-DIMENSION-001、AI-DIMENSION-002 |
| 062 | [维度](dimension-tool-options.md) | 箭头缩放 / Arrow Scale | 100% | 99999 → 1000%、-99999 → 1% | AI-DIMENSION-003、AI-DIMENSION-004 |
| 062 | [维度](dimension-tool-options.md) | 延伸线粗细 / Extension Line Weight | 0.5 pt | 99999 → 1000 pt、-99999 → 0.001 pt | AI-DIMENSION-005、AI-DIMENSION-006 |
| 062 | [维度](dimension-tool-options.md) | 延伸线位移 / Extension Line Offset | 5 pt | 99999 → 1000 pt、-99999 → 0 pt | AI-DIMENSION-007、AI-DIMENSION-008 |
| 062 | [维度](dimension-tool-options.md) | 延伸长度 / Extension Length | 9 pt | 99999 → 1000 pt、-99999 → 0.01 pt | AI-DIMENSION-009、AI-DIMENSION-010 |
| 062 | [维度](dimension-tool-options.md) | 字体大小 / Font Size | 14 pt | 99999 → 1000 pt、-99999 → 0.1 pt | AI-DIMENSION-011、AI-DIMENSION-012 |
| 062 | [维度](dimension-tool-options.md) | 文本位移 / Text Offset | 9 pt | 99999 → 1000 pt、-99999 → 0.1 pt | AI-DIMENSION-013、AI-DIMENSION-014 |
| 065 | [度量](preferences-guides-grid.md) | 网格线间隔 / Gridline Every | 72 pt | 99999 → 1000 pt、0 → 0.01 pt | AI-GRIDPREF-001、AI-GRIDPREF-002 |
| 065 | [度量](preferences-guides-grid.md) | 次分隔线 / Subdivisions | 8 | 99999 → 1000、0 → 1 | AI-GRIDPREF-003、AI-GRIDPREF-004 |
| 066 | [混合](blend-options.md) | 指定的步数 / Specified Steps | 8 | 99999 → 1000、-99999 → 1 | AI-BLEND-001、AI-BLEND-002 |
| 066 | [混合](blend-options.md) | 指定的距离 / Specified Distance | 4 pt | 99999 → 1000 pt、-99999 → 0.1 pt | AI-BLEND-003、AI-BLEND-004 |
| 068 | [符号移位器](symbol-tool-options.md) | 直径 / Diameter | 200 pt | 99999 → 999 pt、-99999 → 1 pt | AI-SYMINPUT-001、AI-SYMINPUT-002 |
| 068 | [符号移位器](symbol-tool-options.md) | 强度 / Intensity | 8 | 99999 → 10、-99999 → 1 | AI-SYMINPUT-003、AI-SYMINPUT-004 |
| 068 | [符号移位器](symbol-tool-options.md) | 符号组密度 / Symbol Set Density | 5 | 99999 → 10、-99999 → 1 | AI-SYMINPUT-005、AI-SYMINPUT-006 |
| 069 | [符号紧缩器](symbol-tool-options.md) | 直径 / Diameter | 200 pt | 99999 → 999 pt、-99999 → 1 pt | AI-SYMINPUT-007、AI-SYMINPUT-008 |
| 069 | [符号紧缩器](symbol-tool-options.md) | 强度 / Intensity | 8 | 99999 → 10、-99999 → 1 | AI-SYMINPUT-009、AI-SYMINPUT-010 |
| 069 | [符号紧缩器](symbol-tool-options.md) | 符号组密度 / Symbol Set Density | 1 | 99999 → 10、-99999 → 1 | AI-SYMINPUT-011、AI-SYMINPUT-012 |
| 070 | [符号缩放器](symbol-tool-options.md) | 直径 / Diameter | 200 pt | 99999 → 999 pt、-99999 → 1 pt | AI-SYMINPUT-013、AI-SYMINPUT-014 |
| 070 | [符号缩放器](symbol-tool-options.md) | 强度 / Intensity | 8 | 99999 → 10、-99999 → 1 | AI-SYMINPUT-015、AI-SYMINPUT-016 |
| 070 | [符号缩放器](symbol-tool-options.md) | 符号组密度 / Symbol Set Density | 1 | 99999 → 10、-99999 → 1 | AI-SYMINPUT-017、AI-SYMINPUT-018 |
| 071 | [符号旋转器](symbol-tool-options.md) | 直径 / Diameter | 200 pt | 99999 → 999 pt、-99999 → 1 pt | AI-SYMINPUT-019、AI-SYMINPUT-020 |
| 071 | [符号旋转器](symbol-tool-options.md) | 强度 / Intensity | 8 | 99999 → 10、-99999 → 1 | AI-SYMINPUT-021、AI-SYMINPUT-022 |
| 071 | [符号旋转器](symbol-tool-options.md) | 符号组密度 / Symbol Set Density | 1 | 99999 → 10、-99999 → 1 | AI-SYMINPUT-023、AI-SYMINPUT-024 |
| 072 | [符号着色器](symbol-tool-options.md) | 直径 / Diameter | 200 pt | 99999 → 999 pt、-99999 → 1 pt | AI-SYMINPUT-025、AI-SYMINPUT-026 |
| 072 | [符号着色器](symbol-tool-options.md) | 强度 / Intensity | 8 | 99999 → 10、-99999 → 1 | AI-SYMINPUT-027、AI-SYMINPUT-028 |
| 072 | [符号着色器](symbol-tool-options.md) | 符号组密度 / Symbol Set Density | 1 | 99999 → 10、-99999 → 1 | AI-SYMINPUT-029、AI-SYMINPUT-030 |
| 073 | [符号滤色器](symbol-tool-options.md) | 直径 / Diameter | 200 pt | 99999 → 999 pt、-99999 → 1 pt | AI-SYMINPUT-031、AI-SYMINPUT-032 |
| 073 | [符号滤色器](symbol-tool-options.md) | 强度 / Intensity | 8 | 99999 → 10、-99999 → 1 | AI-SYMINPUT-033、AI-SYMINPUT-034 |
| 073 | [符号滤色器](symbol-tool-options.md) | 符号组密度 / Symbol Set Density | 1 | 99999 → 10、-99999 → 1 | AI-SYMINPUT-035、AI-SYMINPUT-036 |
| 074 | [符号样式器](symbol-tool-options.md) | 直径 / Diameter | 200 pt | 99999 → 999 pt、-99999 → 1 pt | AI-SYMINPUT-037、AI-SYMINPUT-038 |
| 074 | [符号样式器](symbol-tool-options.md) | 强度 / Intensity | 8 | 99999 → 10、-99999 → 1 | AI-SYMINPUT-039、AI-SYMINPUT-040 |
| 074 | [符号样式器](symbol-tool-options.md) | 符号组密度 / Symbol Set Density | 1 | 99999 → 10、-99999 → 1 | AI-SYMINPUT-041、AI-SYMINPUT-042 |
| 076 | [堆积柱形图](graph-type.md) | 列宽 / Column Width | 90% | 99999 → 1000%、-99999 → 1% | AI-GRAPHINPUT-001、AI-GRAPHINPUT-002 |
| 076 | [堆积柱形图](graph-type.md) | 簇宽度 / Cluster Width | 80% | 99999 → 1000%、-99999 → 1% | AI-GRAPHINPUT-003、AI-GRAPHINPUT-004 |
| 077 | [条形图](graph-type.md) | 条形宽度 / Bar Width | 90% | 99999 → 1000%、-99999 → 1% | AI-GRAPHINPUT-005、AI-GRAPHINPUT-006 |
| 077 | [条形图](graph-type.md) | 簇宽度 / Cluster Width | 80% | 99999 → 1000%、-99999 → 1% | AI-GRAPHINPUT-007、AI-GRAPHINPUT-008 |
| 078 | [堆积条形图](graph-type.md) | 条形宽度 / Bar Width | 90% | 99999 → 1000%、-99999 → 1% | AI-GRAPHINPUT-009、AI-GRAPHINPUT-010 |
| 078 | [堆积条形图](graph-type.md) | 簇宽度 / Cluster Width | 80% | 99999 → 1000%、-99999 → 1% | AI-GRAPHINPUT-011、AI-GRAPHINPUT-012 |
| 079 | [折线图](graph-type.md) | 线宽 / Line Weight | 3 pt | 99999 → 100 pt、-99999 → 0 pt | AI-GRAPHINPUT-013、AI-GRAPHINPUT-014 |
| 081 | [散点图](graph-type.md) | 线宽 / Line Weight | 3 pt | 99999 → 100 pt、-99999 → 0 pt | AI-GRAPHINPUT-015、AI-GRAPHINPUT-016 |
| 083 | [雷达图](graph-type.md) | 线宽 / Line Weight | 3 pt | 99999 → 100 pt、-99999 → 0 pt | AI-GRAPHINPUT-017、AI-GRAPHINPUT-018 |
| 084 | [画板](artboard-options.md) | 宽度 / Width | 1200 pt | 99999 → 画布边界警告，回到 1200 pt、0 → 1 pt | AI-ARTBOARDFIELDS-001、AI-ARTBOARDFIELDS-002 |
| 084 | [画板](artboard-options.md) | X | 600 pt | 99999 → 画布边界警告，回到 600 pt、-99999 → 两次警告，回到 600 pt | AI-ARTBOARDFIELDS-003、AI-ARTBOARDFIELDS-004 |
| 084 | [画板](artboard-options.md) | 高度 / Height | 720 pt | 99999 → 画布边界警告，回到 720 pt、0 → 1 pt | AI-ARTBOARDFIELDS-005、AI-ARTBOARDFIELDS-006 |
| 084 | [画板](artboard-options.md) | Y | -360 pt | 99999 → 画布边界警告，回到 -360 pt、-99999 → 两次警告，回到 -360 pt | AI-ARTBOARDFIELDS-007、AI-ARTBOARDFIELDS-008 |
| 084 | [画板](artboard-options.md) | 视频标尺像素长宽比 / Video Ruler Pixel Aspect Ratio | 1 | 99999 → 100、0 → 0.01 | AI-ARTBOARDFIELDS-009、AI-ARTBOARDFIELDS-010 |
| 090 | [路径上的对象](objects-on-path-options.md) | 角度 / Angle | 0° | 99999 → 360°、-99999 → -360° | AI-PATHOBJECT-001、AI-PATHOBJECT-002 |
