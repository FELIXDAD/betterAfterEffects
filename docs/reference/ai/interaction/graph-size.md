# 图表（Graph）

Illustrator 2026 30.1.0（136R） · Windows 11 专业版 26200 x64 · 简体中文 · 3840 × 2160，150% · 2026-12-27

14 条记录。实测画板单击、初始控件和 Esc 退出。另测数值超限。未测确定后的构造结果和撤销。

坐标和尺寸均为系统缩放 100% 的 px，由实测物理像素除以 1.5，保留至多两位小数。矩形为左、上、宽、高。以各截图左上角为原点。画布缩放不影响界面读数。 [结构化数据](graph-size.json) 逐状态列出原生文本框和可见内容分组。可见内容为像素边界，点击热区另测。

## 复测

| 编号 | 起始状态 | 操作 | 结果 | 清单 ID |
|---|---|---|---|---|
| AI-GRAPHDRAW-001 | 单画板 RGB，1200 × 720 pt，画布 47.06%，没有选择。用柱形图工具 | 在画板空白处单击。相对应用左上 (1212.67,686) | 打开「图表」。宽高各 100 pt，断链。 | `ai:tool/Adobe Column Graph Tool` |
| AI-GRAPHDRAW-002 | 初次打开，未改值 | 按 Esc | 窗口关闭，未选中对象，路径数仍为 9。 | `ai:tool/Adobe Column Graph Tool` |
| AI-GRAPHDRAW-003 | 在原点位再单击打开，「宽度」显示 100 pt | 点该框，Ctrl+A，输入 99999，按 Tab | 框中显示 16383 pt。 | `ai:tool/Adobe Column Graph Tool` |
| AI-GRAPHDRAW-004 | 「宽度」显示 16383 pt | 点该框，Ctrl+A，输入 -1，按 Tab | 框中显示 0 pt。 | `ai:tool/Adobe Column Graph Tool` |
| AI-GRAPHDRAW-005 | 「高度」显示 100 pt | 点该框，Ctrl+A，输入 99999，按 Tab | 框中显示 16383 pt。 | `ai:tool/Adobe Column Graph Tool` |
| AI-GRAPHDRAW-006 | 「高度」显示 16383 pt | 点该框，Ctrl+A，输入 -1，按 Tab | 框中显示 0 pt。 | `ai:tool/Adobe Column Graph Tool` |
| AI-GRAPHDRAW-007 | 相同画布，未选对象，切换到堆积柱形图工具 | 单击 (1212.67,686)，查看后按 Esc | 同样出现图表窗口，宽高均为 100 pt，断链。没有产生路径。 | `ai:tool/Adobe Stacked Column Graph Tool` |
| AI-GRAPHDRAW-008 | 相同画布，未选对象，切换到条形图工具 | 单击 (1212.67,686)，查看后按 Esc | 同样出现图表窗口，宽高均为 100 pt，断链。没有产生路径。 | `ai:tool/Adobe Bar Graph Tool` |
| AI-GRAPHDRAW-009 | 相同画布，未选对象，切换到堆积条形图工具 | 单击 (1212.67,686)，查看后按 Esc | 同样出现图表窗口，宽高均为 100 pt，断链。没有产生路径。 | `ai:tool/Adobe Stacked Bar Graph Tool` |
| AI-GRAPHDRAW-010 | 相同画布，未选对象，切换到折线图工具 | 单击 (1212.67,686)，查看后按 Esc | 同样出现图表窗口，宽高均为 100 pt，断链。没有产生路径。 | `ai:tool/Adobe Line Graph Tool` |
| AI-GRAPHDRAW-011 | 相同画布，未选对象，切换到面积图工具 | 单击 (1212.67,686)，查看后按 Esc | 同样出现图表窗口，宽高均为 100 pt，断链。没有产生路径。 | `ai:tool/Adobe Area Graph Tool` |
| AI-GRAPHDRAW-012 | 相同画布，未选对象，切换到散点图工具 | 单击 (1212.67,686)，查看后按 Esc | 同样出现图表窗口，宽高均为 100 pt，断链。没有产生路径。 | `ai:tool/Adobe Scatter Graph Tool` |
| AI-GRAPHDRAW-013 | 相同画布，未选对象，切换到饼图工具 | 单击 (1212.67,686)，查看后按 Esc | 同样出现图表窗口，宽高均为 100 pt，断链。没有产生路径。 | `ai:tool/Adobe Pie Graph Tool` |
| AI-GRAPHDRAW-014 | 相同画布，未选对象，切换到雷达图工具 | 单击 (1212.67,686)，查看后按 Esc | 同样出现图表窗口，宽高均为 100 pt，断链。没有产生路径。 | `ai:tool/Adobe Radar Graph Tool` |

子控件没有单列清单 ID。

## 外观

| 状态 | 宽 × 高 | 本机截图名 | 原生字段字体高度 |
|---|---|---|---|
| 画板单击 | 236.67 × 189.33 | graph-1-size.png | 13.33 |

- 单击相对画板白色内区左上 (266.67,220)。此处给出的是换算到显示缩放 100% 的屏幕像素。画板文档坐标和 pt 不参与换算。
- 系统标题条高约 30，窗口无调整大小样式。原生编辑区字体为宋体，自绘标签可见高度约 12。确切字号没看清。
- 常见色为#323232、#F3F3F3、#262626、#FCFCFC、#CDCDCD、#0078D4。
- 九种图表工具在画板单击，均先显示宽高。双击工具栏则见[图表类型](graph-type.md)。仅用柱形图测输入，两框输入 −1 失焦后都显示 0 pt。

英文为对照译名。截图和界面读数来自简体中文版。

| 控件 | 英文对照 | 左、上、宽、高 | 初始显示 |
|---|---|---|---|
| 宽度 | Width | 81.33, 52, 97.33, 21.33 | 100 pt，全选 |
| 高度 | Height | 81.33, 82.67, 97.33, 21.33 | 100 pt |
| 约束比例 | Constrain Proportions | 194, 70, 15.33, 16.67 | 断链 |
| 确定 | OK | 25.33, 126, 92.67, 26 | 粗框 |
| 取消 | Cancel | 122, 126, 92.67, 26 | 可用 |

## 输入失焦

再次单击同一点打开。按下表顺序逐项全选并键入，按 Tab 读回。最后按 Esc 关闭，没提交形状。只列实际显示的值。未逐个检查临界值附近的步进。

### 其余八个入口

- 堆积柱形图工具另见 graph-2-size.png。
- 条形图工具另见 graph-3-size.png。
- 堆积条形图工具另见 graph-4-size.png。
- 折线图工具另见 graph-5-size.png。
- 面积图工具另见 graph-6-size.png。
- 散点图工具另见 graph-7-size.png。
- 饼图工具另见 graph-8-size.png。
- 雷达图工具另见 graph-9-size.png。

## 单击画板与双击工具的区别

画布 47.06%，系统 150%。应用左上角起算的物理点为 (1819, 1029)，画板白色内区起算为 (400, 330)。按系统 100% 折算，分别为 (1212.67, 686) 和 (266.67, 220)。若只把画布换到 100%，保留系统缩放，按 2.125 倍换算，画板内为 (850, 701.25) 物理 px。该值为换算值。

九种图表工具在画板单击时都出现图表宽高窗口，双击各自的工具按钮时都进入图表类型。柱形图工具试过宽高越界，其他八种只核对初值与 Esc。

双击见[工具栏记录](tool-double-click.md)。下面并列两个入口原有的编号。

| 工具 | 画板单击 | 本机截图 | 工具双击 | 结果 | 本机截图 | 清单 ID |
|---|---|---|---|---|---|---|
| 柱形图 / Column Graph Tool | AI-GRAPHDRAW-001 | graph-1-size.png | AI-DBL-075 | 图表类型。 | tool-column-graph.png | `ai:tool/Adobe Column Graph Tool` |
| 堆积柱形图 / Stacked Column Graph Tool | AI-GRAPHDRAW-007 | graph-2-size.png | AI-DBL-076 | 图表类型。 | tool-stacked-column-graph.png | `ai:tool/Adobe Stacked Column Graph Tool` |
| 条形图 / Bar Graph Tool | AI-GRAPHDRAW-008 | graph-3-size.png | AI-DBL-077 | 图表类型。 | tool-bar-graph.png | `ai:tool/Adobe Bar Graph Tool` |
| 堆积条形图 / Stacked Bar Graph Tool | AI-GRAPHDRAW-009 | graph-4-size.png | AI-DBL-078 | 图表类型。 | tool-stacked-bar-graph.png | `ai:tool/Adobe Stacked Bar Graph Tool` |
| 折线图 / Line Graph Tool | AI-GRAPHDRAW-010 | graph-5-size.png | AI-DBL-079 | 图表类型。 | tool-line-graph.png | `ai:tool/Adobe Line Graph Tool` |
| 面积图 / Area Graph Tool | AI-GRAPHDRAW-011 | graph-6-size.png | AI-DBL-080 | 图表类型。 | tool-area-graph.png | `ai:tool/Adobe Area Graph Tool` |
| 散点图 / Scatter Graph Tool | AI-GRAPHDRAW-012 | graph-7-size.png | AI-DBL-081 | 图表类型。 | tool-scatter-graph.png | `ai:tool/Adobe Scatter Graph Tool` |
| 饼图 / Pie Graph Tool | AI-GRAPHDRAW-013 | graph-8-size.png | AI-DBL-082 | 图表类型。 | tool-pie-graph.png | `ai:tool/Adobe Pie Graph Tool` |
| 雷达图 / Radar Graph Tool | AI-GRAPHDRAW-014 | graph-9-size.png | AI-DBL-083 | 图表类型。 | tool-radar-graph.png | `ai:tool/Adobe Radar Graph Tool` |
