# 高级工具栏双击索引（Advanced Toolbar）

Illustrator 2026 30.1.0（136R） · Windows 11 专业版 26200 x64 · 简体中文 · 3840 × 2160，150% · 2026-12-27

清单 91 项，在工具栏上实际双击了 89 项。按主表的起始选择，52 项开对话框，2 项显示面板，2 项改变视图，33 项没看到新窗口。另测 3 条无选区对照。剩余 2 项在这套界面中未见，双击结果未知。

[逐项数据](tool-double-click.json) 包含本机截图文件名、双击坐标、工具 ID 和入口分类。

## 读表和复测

- 单画板 RGB，1200 × 720 pt。矩形 A 是 160 × 100 pt 的普通闭合路径，无描边。未选择对象时，选择、直接选择、编组选择都没出现移动窗口。选中 A 后再试，三个都能打开移动。
- 使用左侧双列高级工具栏。先激活目标工具，再在已高亮的按钮上双击，两次单击间隔约 70 ms。点位为相对应用窗口左上角的 px，实测系统缩放 150%，下表已除以 1.5 折算至 100%。画布通常为 47.06%，画布缩放不改变工具栏坐标。
- 槽位和键位来自本机清单。槽号从 0 开始，小数点后是组内序号。不带小数的是该组首项。快捷键列仅供定位，不代表逐键实测。开窗结论来自实际双击。前九项也用脚本切换当前工具，最终双击均落在工具栏。对话框用 Esc 退出，没有确认更改。
- 没看到新窗口指观察期内未见新对话框或浮动面板。未排除工具状态、辅助图形或视图的变化。双击工具按钮和用工具点画布是两种操作，不能用本表推断后者。
- 按下工具栏下方省略号，所有工具抽屉的网格里可数到选择 6、绘制 44、文字 7、上色 5、修改 23、导航 4 个按钮。钢笔组只显示钢笔、添加锚点、删除锚点、锚点。吸管组只有吸管、度量。清单的快速钢笔和拾色器没显示在对应组中。度量在这台机器上是组内第二项。
- 入口名称按中文状态栏。维度工具在对话框标题里叫尺寸工具。清单的 Adobe Constraints Tool 对应路径上的对象。度量首次选用还出现了面积导览，导览和双击后的首选项分开记录。
- 清单没有独立的工具栏双击事件 ID。表中每项均关联高级工具栏菜单和相应工具。选项窗分表复用主表编号。此索引只判断入口和开窗结果，字段边界以分表的明确实测记录为准。

## 91 个清单入口

| 编号 | 槽 | 工具 | 清单键位 | 开始 | 双击点 | 结果 | 清单 ID |
|---|---|---|---|---|---|---|---|
| AI-DBL-001 | 0 | 选择 | V | 选中矩形 A | 25.33, 78.67 | 移动。 [分表](transform-tool-options.md) | `ai:tool/Adobe Select Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-DBL-002 | 1 | 直接选择 | A | 选中矩形 A | 55.33, 78.67 | 移动。 [分表](transform-tool-options.md) | `ai:tool/Adobe Direct Select Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-DBL-003 | 1.1 | 编组选择 | — | 选中矩形 A | 55.33, 78.67 | 移动。 [分表](transform-tool-options.md) | `ai:tool/Adobe Direct Object Select Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-DBL-004 | 2 | 魔棒 | Y | 未选对象 | 25.33, 102.67 | 显示魔棒浮面板。 [分表](magic-wand.md) | `ai:tool/Adobe Magic Wand Tool`、`ai:menu/Adobe Advanced Toolbar Menu`、`ai:panel/AI Magic Wand` |
| AI-DBL-005 | 3 | 套索 | Q | 未选对象 | 55.33, 102.67 | 没看到新窗口。 | `ai:tool/Adobe Direct Lasso Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-DBL-006 | 4 | 钢笔 | P | 未选对象 | 25.33, 126.67 | 没看到新窗口。 | `ai:tool/Adobe Pen Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-DBL-007 | 4.1 | 添加锚点 | + | 未选对象 | 25.33, 126.67 | 没看到新窗口。 | `ai:tool/Adobe Add Anchor Point Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-DBL-008 | 4.2 | 删除锚点 | - | 未选对象 | 25.33, 126.67 | 没看到新窗口。 | `ai:tool/Adobe Delete Anchor Point Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-DBL-009 | 4.3 | 锚点 | Shift+C | 未选对象 | 25.33, 126.67 | 没看到新窗口。 | `ai:tool/Adobe Anchor Point Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-DBL-010 | 4.4 | 快速钢笔 | Shift+Q | 未选对象 | — | 本机未见该项，未双击。 | `ai:tool/Adobe Quick Pen Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-DBL-011 | 5 | 曲率 | Shift+~ | 未选对象 | 55.33, 126.67 | 没看到新窗口。 | `ai:tool/Adobe Curvature Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-DBL-012 | 6 | 文字 | T | 未选对象 | 25.33, 150.67 | 没看到新窗口。 | `ai:tool/Adobe Type Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-DBL-013 | 6.1 | 区域文字 | — | 未选对象 | 25.33, 150.67 | 没看到新窗口。 | `ai:tool/Adobe Area Type Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-DBL-014 | 6.2 | 路径文字 | — | 未选对象 | 25.33, 150.67 | 没看到新窗口。 | `ai:tool/Adobe Path Type Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-DBL-015 | 6.3 | 直排文字 | — | 未选对象 | 25.33, 150.67 | 没看到新窗口。 | `ai:tool/Adobe Vertical Type Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-DBL-016 | 6.4 | 直排区域文字 | — | 未选对象 | 25.33, 150.67 | 没看到新窗口。 | `ai:tool/Adobe Vertical Area Type Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-DBL-017 | 6.5 | 直排路径文字 | — | 未选对象 | 25.33, 150.67 | 没看到新窗口。 | `ai:tool/Adobe Vertical Path Type Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-DBL-018 | 6.6 | 修饰文字 | Shift+T | 未选对象 | 25.33, 150.67 | 没看到新窗口。 | `ai:tool/Adobe Touch Type Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-DBL-019 | 7 | 直线段 | \ | 未选对象 | 55.33, 150.67 | 直线段工具选项。 [分表](line-tool-options.md) | `ai:tool/Adobe Line Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-DBL-020 | 7.1 | 弧形 | — | 未选对象 | 55.33, 150.67 | 弧线段工具选项。 [分表](line-tool-options.md) | `ai:tool/Adobe Arc Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-DBL-021 | 7.2 | 螺旋线 | — | 未选对象 | 55.33, 150.67 | 没看到新窗口。 [分表](line-tool-options.md) | `ai:tool/Adobe Shape Construction Spiral Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-DBL-022 | 7.3 | 矩形网格 | — | 未选对象 | 55.33, 150.67 | 矩形网格工具选项。 [分表](line-tool-options.md) | `ai:tool/Adobe Rectangular Grid Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-DBL-023 | 7.4 | 极坐标网格 | — | 未选对象 | 55.33, 150.67 | 极坐标网格工具选项。 [分表](line-tool-options.md) | `ai:tool/Adobe Polar Grid Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-DBL-024 | 8 | 矩形 | M | 未选对象 | 25.33, 174.67 | 没看到新窗口。 | `ai:tool/Adobe Rectangle Shape Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-DBL-025 | 8.1 | 圆角矩形 | — | 未选对象 | 25.33, 174.67 | 没看到新窗口。 | `ai:tool/Adobe Rounded Rectangle Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-DBL-026 | 8.2 | 椭圆 | L | 未选对象 | 25.33, 174.67 | 没看到新窗口。 | `ai:tool/Adobe Ellipse Shape Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-DBL-027 | 8.3 | 多边形 | — | 未选对象 | 25.33, 174.67 | 没看到新窗口。 | `ai:tool/Adobe Shape Construction Regular Polygon Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-DBL-028 | 8.4 | 星形 | — | 未选对象 | 25.33, 174.67 | 没看到新窗口。 | `ai:tool/Adobe Shape Construction Star Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-DBL-029 | 8.5 | 光晕 | — | 未选对象 | 25.33, 174.67 | 光晕工具选项。 [分表](flare-tool-options.md) | `ai:tool/Adobe Flare Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-DBL-030 | 9 | 画笔 | B | 未选对象 | 55.33, 174.67 | 画笔工具选项。 [分表](brush-tool-options.md) | `ai:tool/Adobe Brush Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-DBL-031 | 9.1 | 斑点画笔 | Shift+B | 未选对象 | 55.33, 174.67 | 斑点画笔工具选项。 [分表](brush-tool-options.md) | `ai:tool/Adobe Blob Brush Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-DBL-032 | 10 | Shaper | Shift+N | 未选对象 | 25.33, 198.67 | 没看到新窗口。 | `ai:tool/Adobe Shaper Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-DBL-033 | 10.1 | 铅笔 | N | 未选对象 | 25.33, 198.67 | 铅笔工具选项。 [分表](brush-tool-options.md) | `ai:tool/Adobe Freehand Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-DBL-034 | 10.2 | 平滑 | — | 未选对象 | 25.33, 198.67 | 平滑工具选项。 [分表](brush-tool-options.md) | `ai:tool/Adobe Freehand Smooth Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-DBL-035 | 10.3 | 路径橡皮擦 | — | 未选对象 | 25.33, 198.67 | 没看到新窗口。 | `ai:tool/Adobe Freehand Erase Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-DBL-036 | 10.4 | 连接 | — | 未选对象 | 25.33, 198.67 | 没看到新窗口。 | `ai:tool/Adobe Corner Join Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-DBL-037 | 11 | 橡皮擦 | Shift+E | 未选对象 | 55.33, 198.67 | 橡皮擦工具选项。 [分表](brush-tool-options.md) | `ai:tool/Adobe Eraser Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-DBL-038 | 11.1 | 剪刀 | C | 未选对象 | 55.33, 198.67 | 没看到新窗口。 | `ai:tool/Adobe Scissors Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-DBL-039 | 11.2 | 美工刀 | — | 未选对象 | 55.33, 198.67 | 没看到新窗口。 | `ai:tool/Adobe Knife Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-DBL-040 | 12 | 旋转 | R | 选中矩形 A | 25.33, 222.67 | 旋转。 [分表](transform-tool-options.md) | `ai:tool/Adobe Rotate Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-DBL-041 | 12.1 | 镜像 | O | 选中矩形 A | 25.33, 222.67 | 镜像。 [分表](transform-tool-options.md) | `ai:tool/Adobe Reflect Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-DBL-042 | 13 | 比例缩放 | S | 选中矩形 A | 55.33, 222.67 | 比例缩放。 [分表](transform-tool-options.md) | `ai:tool/Adobe Scale Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-DBL-043 | 13.1 | 倾斜 | — | 选中矩形 A | 55.33, 222.67 | 倾斜。 [分表](transform-tool-options.md) | `ai:tool/Adobe Shear Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-DBL-044 | 13.2 | 整形 | — | 选中矩形 A | 55.33, 222.67 | 没看到新窗口。 [分表](transform-tool-options.md) | `ai:tool/Adobe Reshape Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-DBL-045 | 14 | 宽度 | Shift+W | 未选对象 | 25.33, 246.67 | 没看到新窗口。 | `ai:tool/Adobe Width Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-DBL-046 | 14.1 | 变形 | Shift+R | 未选对象 | 25.33, 246.67 | 变形工具选项。 [分表](warp-tool-options.md) | `ai:tool/Adobe Warp Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-DBL-047 | 14.2 | 旋转扭曲 | — | 未选对象 | 25.33, 246.67 | 旋转扭曲工具选项。 [分表](warp-tool-options.md) | `ai:tool/Adobe New Twirl Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-DBL-048 | 14.3 | 收缩 | — | 未选对象 | 25.33, 246.67 | 收缩工具选项。 [分表](warp-tool-options.md) | `ai:tool/Adobe Pucker Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-DBL-049 | 14.4 | 膨胀 | — | 未选对象 | 25.33, 246.67 | 膨胀工具选项。 [分表](warp-tool-options.md) | `ai:tool/Adobe Bloat Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-DBL-050 | 14.5 | 扇贝 | — | 未选对象 | 25.33, 246.67 | 扇贝工具选项。 [分表](warp-tool-options.md) | `ai:tool/Adobe Scallop Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-DBL-051 | 14.6 | 晶格化 | — | 未选对象 | 25.33, 246.67 | 晶格化工具选项。 [分表](warp-tool-options.md) | `ai:tool/Adobe Cyrstallize Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-DBL-052 | 14.7 | 皱褶 | — | 未选对象 | 25.33, 246.67 | 皱褶工具选项。 [分表](warp-tool-options.md) | `ai:tool/Adobe Wrinkle Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-DBL-053 | 15 | 自由变换 | E | 未选对象 | 55.33, 246.67 | 没看到新窗口。 | `ai:tool/Adobe Free Transform Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-DBL-054 | 15.1 | 操控变形 | — | 未选对象 | 55.33, 246.67 | 没看到新窗口。 | `ai:tool/Adobe Puppet Warp Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-DBL-055 | 16 | 形状生成器 | Shift+M | 未选对象 | 25.33, 270.67 | 形状生成器工具选项。 [分表](shape-builder-options.md) | `ai:tool/Adobe Shape Builder Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-DBL-056 | 16.1 | 实时上色 | K | 未选对象 | 25.33, 270.67 | 实时上色工具选项。 [分表](live-paint-options.md) | `ai:tool/Adobe Planar Paintbucket Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-DBL-057 | 16.2 | 实时上色选择 | Shift+L | 未选对象 | 25.33, 270.67 | 实时上色选择选项。 [分表](live-paint-options.md) | `ai:tool/Adobe Planar Face Select Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-DBL-058 | 17 | 透视网格 | Shift+P | 未选对象 | 55.33, 270.67 | 透视网格选项。 [分表](perspective-grid-options.md) | `ai:tool/Perspective Grid Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-DBL-059 | 17.1 | 透视选区 | Shift+V | 未选对象 | 55.33, 270.67 | 透视网格选项。 [分表](perspective-grid-options.md) | `ai:tool/Perspective Selection Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-DBL-060 | 18 | 网格 | U | 未选对象 | 25.33, 294.67 | 没看到新窗口。 | `ai:tool/Adobe Mesh Editing Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-DBL-061 | 19 | 渐变 | G | 未选对象 | 55.33, 294.67 | 显示渐变浮面板。 [分表](gradient.md) | `ai:tool/Adobe Gradient Vector Tool`、`ai:menu/Adobe Advanced Toolbar Menu`、`ai:panel/Adobe Gradient Palette` |
| AI-DBL-062 | 20 | 维度 | — | 未选对象 | 25.33, 318.67 | 尺寸工具选项。 [分表](dimension-tool-options.md) | `ai:tool/Adobe Dimension Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-DBL-063 | 21 | 吸管 | I | 未选对象 | 55.33, 318.67 | 吸管选项。 [分表](eyedropper-options.md) | `ai:tool/Adobe Eyedropper Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-DBL-064 | 21.1 | 拾色器 | — | 未选对象 | — | 本机未见该项，未双击。 | `ai:tool/Adobe Color Picker Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-DBL-065 | 21.2 | 度量 | — | 未选对象 | 55.33, 318.67 | 首选项直接定位到参考线和网格，网格线间隔被全选。 [分表](preferences-guides-grid.md) | `ai:tool/Adobe Measure Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-DBL-066 | 22 | 混合 | W | 未选对象 | 25.33, 342.67 | 混合选项。 [分表](blend-options.md) | `ai:tool/Adobe Blend Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-DBL-067 | 23 | 符号喷枪 | Shift+S | 未选对象 | 55.33, 342.67 | 符号工具选项。 [分表](symbol-tool-options.md) | `ai:tool/Adobe Symbol Sprayer Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-DBL-068 | 23.1 | 符号移位器 | — | 未选对象 | 55.33, 342.67 | 符号工具选项。 [分表](symbol-tool-options.md) | `ai:tool/Adobe Symbol Shifter Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-DBL-069 | 23.2 | 符号紧缩器 | — | 未选对象 | 55.33, 342.67 | 符号工具选项。 [分表](symbol-tool-options.md) | `ai:tool/Adobe Symbol Scruncher Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-DBL-070 | 23.3 | 符号缩放器 | — | 未选对象 | 55.33, 342.67 | 符号工具选项。 [分表](symbol-tool-options.md) | `ai:tool/Adobe Symbol Sizer Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-DBL-071 | 23.4 | 符号旋转器 | — | 未选对象 | 55.33, 342.67 | 符号工具选项。 [分表](symbol-tool-options.md) | `ai:tool/Adobe Symbol Spinner Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-DBL-072 | 23.5 | 符号着色器 | — | 未选对象 | 55.33, 342.67 | 符号工具选项。 [分表](symbol-tool-options.md) | `ai:tool/Adobe Symbol Stainer Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-DBL-073 | 23.6 | 符号滤色器 | — | 未选对象 | 55.33, 342.67 | 符号工具选项。 [分表](symbol-tool-options.md) | `ai:tool/Adobe Symbol Screener Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-DBL-074 | 23.7 | 符号样式器 | — | 未选对象 | 55.33, 342.67 | 符号工具选项。 [分表](symbol-tool-options.md) | `ai:tool/Adobe Symbol Styler Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-DBL-075 | 24 | 柱形图 | J | 未选对象 | 25.33, 366.67 | 图表类型。 [分表](graph-type.md) | `ai:tool/Adobe Column Graph Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-DBL-076 | 24.1 | 堆积柱形图 | — | 未选对象 | 25.33, 366.67 | 图表类型。 [分表](graph-type.md) | `ai:tool/Adobe Stacked Column Graph Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-DBL-077 | 24.2 | 条形图 | — | 未选对象 | 25.33, 366.67 | 图表类型。 [分表](graph-type.md) | `ai:tool/Adobe Bar Graph Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-DBL-078 | 24.3 | 堆积条形图 | — | 未选对象 | 25.33, 366.67 | 图表类型。 [分表](graph-type.md) | `ai:tool/Adobe Stacked Bar Graph Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-DBL-079 | 24.4 | 折线图 | — | 未选对象 | 25.33, 366.67 | 图表类型。 [分表](graph-type.md) | `ai:tool/Adobe Line Graph Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-DBL-080 | 24.5 | 面积图 | — | 未选对象 | 25.33, 366.67 | 图表类型。 [分表](graph-type.md) | `ai:tool/Adobe Area Graph Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-DBL-081 | 24.6 | 散点图 | — | 未选对象 | 25.33, 366.67 | 图表类型。 [分表](graph-type.md) | `ai:tool/Adobe Scatter Graph Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-DBL-082 | 24.7 | 饼图 | — | 未选对象 | 25.33, 366.67 | 图表类型。 [分表](graph-type.md) | `ai:tool/Adobe Pie Graph Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-DBL-083 | 24.8 | 雷达图 | — | 未选对象 | 25.33, 366.67 | 图表类型。 [分表](graph-type.md) | `ai:tool/Adobe Radar Graph Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-DBL-084 | 25 | 画板 | Shift+O | 未选对象 | 55.33, 366.67 | 画板选项，画板名称被全选。 [分表](artboard-options.md) | `ai:tool/Adobe Crop Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-DBL-085 | 26 | 切片 | Shift+K | 未选对象 | 25.33, 390.67 | 没看到新窗口。 | `ai:tool/Adobe Slice Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-DBL-086 | 26.1 | 切片选择 | — | 未选对象 | 25.33, 390.67 | 没看到新窗口。 | `ai:tool/Adobe Slice Select Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-DBL-087 | 27 | 抓手 | H | 未选对象 | 55.33, 390.67 | 画板居中适合窗口。47.06% → 123.76%，脚本缩放值 1 → 2.63。 | `ai:tool/Adobe Scroll Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-DBL-088 | 27.1 | 旋转视图 | Shift+H | 未选对象 | 55.33, 390.67 | 没看到新窗口。 | `ai:tool/Adobe Rotate Canvas Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-DBL-089 | 27.2 | 打印拼贴 | — | 未选对象 | 55.33, 390.67 | 没看到新窗口。 | `ai:tool/Adobe Page Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-DBL-090 | 28 | 路径上的对象 | — | 未选对象 | 25.33, 414.67 | 路径上的对象工具选项，九点框居中、角度 0°。 [分表](objects-on-path-options.md) | `ai:tool/Adobe Constraints Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-DBL-091 | 29 | 缩放 | Z | 抓手双击后，画布 123.76% | 55.33, 414.67 | 回到实际大小。123.76% → 100%，脚本缩放值 2.63 → 2.125。 | `ai:tool/Adobe Zoom Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |

## 选择工具的空选区对照

| 编号 | 槽 | 工具 | 清单键位 | 开始 | 双击点 | 结果 | 清单 ID |
|---|---|---|---|---|---|---|---|
| AI-DBL-092 | 0 | 选择 | — | 未选对象 | 25.33, 78.67 | 没看到新窗口。 | `ai:tool/Adobe Select Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-DBL-093 | 1 | 直接选择 | — | 未选对象 | 55.33, 78.67 | 没看到新窗口。 | `ai:tool/Adobe Direct Select Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-DBL-094 | 1.1 | 编组选择 | — | 未选对象 | 55.33, 78.67 | 没看到新窗口。 | `ai:tool/Adobe Direct Object Select Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
