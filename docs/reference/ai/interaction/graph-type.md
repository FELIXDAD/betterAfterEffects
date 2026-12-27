# 图表类型（Graph Type）

Illustrator 2026 30.1.0（136R） · Windows 11 专业版 26200 x64 · 简体中文 · 3840 × 2160，150% · 2026-12-27

原表 9 条双击入口。新增 18 条输入记录和 3 次启用线宽。补测 25 条。已测九个首屏、柱形图两种轴、散点图下侧轴、轴和饼图下拉框、刻度和宽度等数值。未测保存、前后缀长度、其他类型的全部组合。数据表另见图表数据。

- 实机在单画板 RGB 文档中双击。高级工具栏双列停靠在左边。先切到目标工具，确认高亮，再在同一按钮连续单击两次，间隔约 70 ms。模态选项用 Esc 退出。
- 以下位置和大小都是系统显示缩放 100% 的 px，用 150% 实测值除以 1.5。双击点相对应用窗口左上角。对话框内部坐标相对系统窗口外接框，含透明边缘。画布显示 47.06%，只影响画布。
- 记录的是这次打开时的初值，保留本机原有设置。工具关闭后没有提交参数。清单提供工具 ID 和槽位，开窗结果来自实机。

[逐条数据](graph-type.json) 中的坐标按左、上、宽、高排列。

## 工具栏双击结果

| 编号 | 工具 | 起始选择 | 双击位置 | 结果 | 清单 ID |
|---|---|---|---|---|---|
| AI-DBL-075 | 柱形图 | 未选对象 | 25.33, 366.67 | 图表类型，第 1 格高亮。数值轴在左侧。列宽 90%，簇宽度 80%。 | `ai:tool/Adobe Column Graph Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-DBL-076 | 堆积柱形图 | 未选对象 | 25.33, 366.67 | 图表类型，第 2 格高亮。数值轴在左侧。列宽 90%，簇宽度 80%。 | `ai:tool/Adobe Stacked Column Graph Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-DBL-077 | 条形图 | 未选对象 | 25.33, 366.67 | 图表类型，第 3 格高亮。数值轴在下侧。条形宽度 90%，簇宽度 80%。 | `ai:tool/Adobe Bar Graph Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-DBL-078 | 堆积条形图 | 未选对象 | 25.33, 366.67 | 图表类型，第 4 格高亮。数值轴在下侧。条形宽度 90%，簇宽度 80%。 | `ai:tool/Adobe Stacked Bar Graph Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-DBL-079 | 折线图 | 未选对象 | 25.33, 366.67 | 图表类型，第 5 格高亮。数值轴在左侧。标记数据点、连接数据点已勾选。线段边到边跨 X 轴、绘制填充线未勾选。线宽 3 pt 灰显。 | `ai:tool/Adobe Line Graph Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-DBL-080 | 面积图 | 未选对象 | 25.33, 366.67 | 图表类型，第 6 格高亮。数值轴在左侧。选项区只有提示。 | `ai:tool/Adobe Area Graph Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-DBL-081 | 散点图 | 未选对象 | 25.33, 366.67 | 图表类型，第 7 格高亮。数值轴在左侧。标记数据点、连接数据点已勾选。没有跨 X 轴开关。绘制填充线未勾选，线宽 3 pt 灰显。 | `ai:tool/Adobe Scatter Graph Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-DBL-082 | 饼图 | 未选对象 | 25.33, 366.67 | 图表类型，第 8 格高亮。图表选项下拉框灰显，数值轴和两项前后顺序开关消失。图例为标准图例，排序为无，位置为比例。 | `ai:tool/Adobe Pie Graph Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-DBL-083 | 雷达图 | 未选对象 | 25.33, 366.67 | 图表类型，第 9 格高亮。数值轴一栏改为每侧都有轴的说明。选项区与折线图相同。 | `ai:tool/Adobe Radar Graph Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |

## 共同布局

九个窗口的外接框均为 528.67 × 501.33。顶端是浅色系统标题，内容底色 #323232。图表类型选择栏有九个按钮，按上表顺序排列。切换类型时，样式和选项区保持原位置。

| 控件 | 左、上、宽、高 (px) | 初值 |
|---|---|---|
| 顶部下拉框 | 32, 52, 90, 21.33 | 图表选项，饼图灰显 |
| 类型框 | 32.67, 90, 463.33, 90 | 标题压在上边线 |
| 第一个类型按钮 | 110, 108, 29.33, 26 | 后续每格水平间距约 35，按入口高亮 |
| 数值轴 (X) | 233.33, 144, 134, 21.33 | 位置随类型变化，见上表 |
| 样式框 | 32.67, 202, 463.33, 72.67 | 两列两行 |
| 添加投影 (D) | 43.33, 221.33, 12, 12 | 未勾选 |
| 在顶部添加图例 (L) | 43.33, 246, 12, 12 | 未勾选 |
| 第一行在前 (R) | 264.67, 221.33, 12, 12 | 未勾选，饼图不显示 |
| 第一列在前 (C) | 264.67, 246, 12, 12 | 勾选，饼图不显示 |
| 选项框 | 32.67, 297.33, 463.33, 103.33 | 见下表 |
| 确定 | 317.33, 438, 92, 26 | 默认按钮 |
| 取消 | 414, 438, 92.67, 26 | 常规描边 |

## 下部选项区

| 适用类型 | 控件 | 左、上、宽、高 (px) |
|---|---|---|
| 柱形和条形，含堆积 | 列宽或条形宽度 | 127.33, 324.67, 64.67, 20 |
| 同上 | 簇宽度 | 127.33, 355.33, 64.67, 20 |
| 折线、散点、雷达 | 标记数据点 | 43.33, 316, 12, 12 |
| 同上 | 连接数据点 | 264.67, 316, 12, 12 |
| 仅折线、雷达 | 线段边到边跨 X 轴 | 43.33, 341.33, 12, 12 |
| 折线、散点、雷达 | 绘制填充线 | 264.67, 341.33, 12, 12 |
| 同上 | 线宽 | 263.33, 365.33, 65.33, 20.67 |
| 饼图 | 图例 | 101.33, 324.67, 90, 20 |
| 饼图 | 排序 | 260.67, 324.67, 76.67, 20 |
| 饼图 | 位置 | 101.33, 355.33, 68, 20.67 |

单测柱形图。在列宽和簇宽度两框分别全选后键入 99999，按 Tab，两个框都变成 1000%。分别全选后键入 -99，按 Tab，两框都回到 1%。关闭前按 Esc，没有提交更改。

标签可见字高约 12。普通数字框底色 #262626，灰显框 #393939。相邻分组的上边线和上一框下边线间距约 22。

## 本机截图和文本框

截图名与双击工具对应，不随文档发布。下列矩形只含原生文本编辑区，不含包围它的框线、单位标签或下拉按钮。没有读到原生框的位置用横线表示。

| 入口 | 截图名 | 宽 × 高 | 原生字号高度 | 文本编辑区 |
|---|---|---|---|---|
| 柱形图 | tool-column-graph.png | 528.67 × 501.33 | 13.33 | (130.67, 326, 58.67, 16)、(130.67, 357.33, 58.67, 15.33) |
| 堆积柱形图 | tool-stacked-column-graph.png | 528.67 × 501.33 | 13.33 | (130.67, 326, 58.67, 16)、(130.67, 357.33, 58.67, 15.33) |
| 条形图 | tool-bar-graph.png | 528.67 × 501.33 | 13.33 | (130.67, 326, 58.67, 16)、(130.67, 357.33, 58.67, 15.33) |
| 堆积条形图 | tool-stacked-bar-graph.png | 528.67 × 501.33 | 13.33 | (130.67, 326, 58.67, 16)、(130.67, 357.33, 58.67, 15.33) |
| 折线图 | tool-line-graph.png | 528.67 × 501.33 | 13.33 | (266.67, 367.33, 58.67, 15.33) |
| 面积图 | tool-area-graph.png | 528.67 × 501.33 | — | — |
| 散点图 | tool-scatter-graph.png | 528.67 × 501.33 | 13.33 | (266.67, 367.33, 58.67, 15.33) |
| 饼图 | tool-pie-graph.png | 528.67 × 501.33 | — | — |
| 雷达图 | tool-radar-graph.png | 528.67 × 501.33 | 13.33 | (266.67, 367.33, 58.67, 15.33) |

## 键入越界值后按 Tab

堆积柱形、条形和堆积条形的输入前图沿用首轮完整截图。首次准备测折线图时，窗口仍高亮第 4 格堆积条形图，原因没看清。按实际高亮按钮进入第 5 格才读到线宽 3 pt。三张线宽截图取自类型核对后，双击点只用于打开图表窗口。

本组另用单列高级工具栏。画布 47.06%，未选图稿。切到目标工具后双击同一按钮。下表双击点相对主窗，字段点击点相对选项窗左上角。两者均为系统 100% 的 px，由 150% 实测值除以 1.5。英文为对照译名。

依次点入各框，核对文本框焦点，按 Ctrl+A 后输入，不带单位。失焦前读回键入的全部字符，再按 Tab 读回显示值。各框先试正数，再试负数。未弹出提示。最后按 Esc 取消整个窗口。结果适用于本次失焦，不推断提交后精度。

堆积柱形、条形、堆积条形的两框都在 1% 至 1000% 之间，与柱形一致。折线、散点和雷达的线宽原为 3 pt，勾选绘制填充线后可编辑，输入越界回到 0 或 100 pt。面积和饼图的图表选项页未见数值输入框。

| 工具 | 双击点 | 输入前截图 | 最后一次 Tab 后截图 |
|---|---|---|---|
| 堆积柱形图 | 24, 688 | tool-stacked-column-graph.png | tool-stacked-column-graph-input-after.png |
| 条形图 | 24, 688 | tool-bar-graph.png | tool-bar-graph-input-after.png |
| 堆积条形图 | 24, 688 | tool-stacked-bar-graph.png | tool-stacked-bar-graph-input-after.png |
| 折线图 | 24, 688 | tool-line-graph-input-confirmed.png | tool-line-graph-input-after.png |
| 散点图 | 24, 688 | tool-scatter-graph-input-confirmed.png | tool-scatter-graph-input-after.png |
| 雷达图 | 24, 688 | tool-radar-graph-input-confirmed.png | tool-radar-graph-input-after.png |

| 工具 | 字段 | 点击点 | 打开时 | 输入 99999 后 | 输入 −99999 后 |
|---|---|---|---|---|---|
| 堆积柱形图 | 列宽 / Column Width | 160, 334 | 90% | 1000% | 1% |
| 堆积柱形图 | 簇宽度 / Cluster Width | 160, 364.67 | 80% | 1000% | 1% |
| 条形图 | 条形宽度 / Bar Width | 160, 334 | 90% | 1000% | 1% |
| 条形图 | 簇宽度 / Cluster Width | 160, 364.67 | 80% | 1000% | 1% |
| 堆积条形图 | 条形宽度 / Bar Width | 160, 334 | 90% | 1000% | 1% |
| 堆积条形图 | 簇宽度 / Cluster Width | 160, 364.67 | 80% | 1000% | 1% |
| 折线图 | 线宽 / Line Weight | 296, 374.67 | 3 pt | 100 pt | 0 pt |
| 散点图 | 线宽 / Line Weight | 296, 374.67 | 3 pt | 100 pt | 0 pt |
| 雷达图 | 线宽 / Line Weight | 296, 374.67 | 3 pt | 100 pt | 0 pt |

| 编号 | 工具 | 按键前 | 操作 | 结果 | 清单 ID |
|---|---|---|---|---|---|
| AI-GRAPHINPUT-001 | 堆积柱形图 | 列宽 90% | 全选，输入 99999，按 Tab | 1000% | `ai:tool/Adobe Stacked Column Graph Tool` |
| AI-GRAPHINPUT-002 | 堆积柱形图 | 列宽 1000% | 全选，输入 -99999，按 Tab | 1% | `ai:tool/Adobe Stacked Column Graph Tool` |
| AI-GRAPHINPUT-003 | 堆积柱形图 | 簇宽度 80% | 全选，输入 99999，按 Tab | 1000% | `ai:tool/Adobe Stacked Column Graph Tool` |
| AI-GRAPHINPUT-004 | 堆积柱形图 | 簇宽度 1000% | 全选，输入 -99999，按 Tab | 1% | `ai:tool/Adobe Stacked Column Graph Tool` |
| AI-GRAPHINPUT-005 | 条形图 | 条形宽度 90% | 全选，输入 99999，按 Tab | 1000% | `ai:tool/Adobe Bar Graph Tool` |
| AI-GRAPHINPUT-006 | 条形图 | 条形宽度 1000% | 全选，输入 -99999，按 Tab | 1% | `ai:tool/Adobe Bar Graph Tool` |
| AI-GRAPHINPUT-007 | 条形图 | 簇宽度 80% | 全选，输入 99999，按 Tab | 1000% | `ai:tool/Adobe Bar Graph Tool` |
| AI-GRAPHINPUT-008 | 条形图 | 簇宽度 1000% | 全选，输入 -99999，按 Tab | 1% | `ai:tool/Adobe Bar Graph Tool` |
| AI-GRAPHINPUT-009 | 堆积条形图 | 条形宽度 90% | 全选，输入 99999，按 Tab | 1000% | `ai:tool/Adobe Stacked Bar Graph Tool` |
| AI-GRAPHINPUT-010 | 堆积条形图 | 条形宽度 1000% | 全选，输入 -99999，按 Tab | 1% | `ai:tool/Adobe Stacked Bar Graph Tool` |
| AI-GRAPHINPUT-011 | 堆积条形图 | 簇宽度 80% | 全选，输入 99999，按 Tab | 1000% | `ai:tool/Adobe Stacked Bar Graph Tool` |
| AI-GRAPHINPUT-012 | 堆积条形图 | 簇宽度 1000% | 全选，输入 -99999，按 Tab | 1% | `ai:tool/Adobe Stacked Bar Graph Tool` |
| AI-GRAPHINPUT-013 | 折线图 | 线宽 3 pt | 全选，输入 99999，按 Tab | 100 pt | `ai:tool/Adobe Line Graph Tool` |
| AI-GRAPHINPUT-014 | 折线图 | 线宽 100 pt | 全选，输入 -99999，按 Tab | 0 pt | `ai:tool/Adobe Line Graph Tool` |
| AI-GRAPHINPUT-015 | 散点图 | 线宽 3 pt | 全选，输入 99999，按 Tab | 100 pt | `ai:tool/Adobe Scatter Graph Tool` |
| AI-GRAPHINPUT-016 | 散点图 | 线宽 100 pt | 全选，输入 -99999，按 Tab | 0 pt | `ai:tool/Adobe Scatter Graph Tool` |
| AI-GRAPHINPUT-017 | 雷达图 | 线宽 3 pt | 全选，输入 99999，按 Tab | 100 pt | `ai:tool/Adobe Radar Graph Tool` |
| AI-GRAPHINPUT-018 | 雷达图 | 线宽 100 pt | 全选，输入 -99999，按 Tab | 0 pt | `ai:tool/Adobe Radar Graph Tool` |

### 启用线宽

先勾选绘制填充线，再试线宽的正负极值。点击点相对对话框外框。

| 编号 | 工具 | 起始状态 | 操作 | 结果 | 本机截图 | 清单 ID |
|---|---|---|---|---|---|---|
| AI-GRAPHENABLE-001 | 折线图 | 第 4 格高亮，点类型栏 (264, 120.67) 切到第 5 格。未选绘制填充线，线宽框灰显 | 点绘制填充线 / Draw Filled Lines (270, 346.67) | 线宽框可编辑，仍显示 3 pt。 | tool-line-graph-input-line-active.png | `ai:tool/Adobe Line Graph Tool` |
| AI-GRAPHENABLE-002 | 散点图 | 打开后已高亮第 7 格。未选绘制填充线，线宽框灰显 | 点绘制填充线 / Draw Filled Lines (270, 346.67) | 线宽框可编辑，仍显示 3 pt。 | tool-scatter-graph-input-line-active.png | `ai:tool/Adobe Scatter Graph Tool` |
| AI-GRAPHENABLE-003 | 雷达图 | 打开后已高亮第 9 格。未选绘制填充线，线宽框灰显 | 点绘制填充线 / Draw Filled Lines (270, 346.67) | 线宽框可编辑，仍显示 3 pt。 | tool-radar-graph-input-line-active.png | `ai:tool/Adobe Radar Graph Tool` |

## 轴与下拉框

本组在未选图稿时实测。换用左侧单列高级工具栏，先激活图表工具，再双击 (24, 688)。图表类型窗口 528.67 × 501.33。下表位置从对话框左上量，已按系统 150% 除以 1.5，画布 47.06%。下拉菜单单击打开，未选择项目的菜单用 Esc 收起。最后按 Esc 离开窗口。

| 编号 | 工具 | 起始状态 | 操作 | 结果 | 清单 ID |
|---|---|---|---|---|---|
| AI-GRAPHAXIS-001 | 柱形图 | 图表选项页 | 点页签选择 (112, 62.67) | 图表选项（勾选）、数值轴、类别轴。 | `ai:tool/Adobe Column Graph Tool` |
| AI-GRAPHAXIS-002 | 柱形图 | 顶端下拉展开 | 点第二行 (78, 106) | 数值轴。忽略计算出的值未勾选。最小值 0、最大值 1、刻度 5，三栏灰显。 | `ai:tool/Adobe Column Graph Tool` |
| AI-GRAPHAXIS-003 | 柱形图 | 数值轴 | 再展开，点第三行 (78, 128) | 类别轴只有刻度线一组。长度短，绘制 0，在标签之间绘制刻度线已勾选。 | `ai:tool/Adobe Column Graph Tool` |
| AI-GRAPHAXIS-004 | 柱形图 | 图表选项页 | 点数值轴 (356.67, 156) | 位于左侧（勾选）、位于右侧、位于两侧。 | `ai:tool/Adobe Column Graph Tool` |
| AI-GRAPHAXIS-005 | 柱形图 | 类别轴页 | 点长度 (160, 118) | 无、短（勾选）、全宽。 | `ai:tool/Adobe Column Graph Tool` |
| AI-GRAPHAXIS-006 | 柱形图 | 类别轴，绘制为 0 | 全选，输入 99999，按 Tab | 1000。 | `ai:tool/Adobe Column Graph Tool` |
| AI-GRAPHAXIS-007 | 柱形图 | 类别轴，绘制为 1000 | 全选，输入 -99，按 Tab | 0。 | `ai:tool/Adobe Column Graph Tool` |
| AI-GRAPHAXIS-008 | 柱形图 | 数值轴页 | 点长度 (172.67, 215.33) | 无、短（勾选）、全宽。 | `ai:tool/Adobe Column Graph Tool` |
| AI-GRAPHAXIS-009 | 柱形图 | 数值轴页，灰显的三栏为 0、1、5 | 点忽略计算出的值 (48.67, 114) | 三栏变亮，显示 −1、0、1。绘制仍为 0。 | `ai:tool/Adobe Column Graph Tool` |
| AI-GRAPHAXIS-010 | 柱形图 | 数值轴手动模式，绘制为 0 | 全选，输入 99999，按 Tab | 1000。 | `ai:tool/Adobe Column Graph Tool` |
| AI-GRAPHAXIS-011 | 柱形图 | 数值轴手动模式，绘制为 1000 | 全选，输入 -99，按 Tab | 0。 | `ai:tool/Adobe Column Graph Tool` |
| AI-GRAPHAXIS-012 | 柱形图 | 数值轴手动模式，刻度为 1 | 全选，输入 99999，按 Tab | 1000。 | `ai:tool/Adobe Column Graph Tool` |
| AI-GRAPHAXIS-013 | 柱形图 | 数值轴手动模式，刻度为 1000 | 全选，输入 -99，按 Tab | 1。 | `ai:tool/Adobe Column Graph Tool` |
| AI-GRAPHAXIS-014 | 柱形图 | 数值轴手动模式，最小值为 -1 | 全选，输入 -99999999999，按 Tab | 最小值和最大值变为 -2147483、0。 | `ai:tool/Adobe Column Graph Tool` |
| AI-GRAPHAXIS-015 | 柱形图 | 数值轴手动模式，最小值为 -2147483 | 全选，输入 10，按 Tab | 最小值和最大值变为 10、11。 | `ai:tool/Adobe Column Graph Tool` |
| AI-GRAPHAXIS-016 | 柱形图 | 数值轴手动模式，最大值为 11 | 全选，输入 99999999999，按 Tab | 最小值和最大值变为 10、2147483。 | `ai:tool/Adobe Column Graph Tool` |
| AI-GRAPHAXIS-017 | 柱形图 | 数值轴手动模式，最大值为 2147483 | 全选，输入 -10，按 Tab | 最小值和最大值变为 -11、-10。 | `ai:tool/Adobe Column Graph Tool` |
| AI-GRAPHAXIS-018 | 条形图 | 图表选项页 | 点数值轴 (356.67, 156) | 位于上侧、位于下侧（勾选）、位于两侧。 | `ai:tool/Adobe Bar Graph Tool` |
| AI-GRAPHAXIS-019 | 饼图 | 从条形图点第 8 格，饼图 | 点图例 (181.33, 336) | 无图例、标准图例（勾选）、楔形图例。 | `ai:tool/Adobe Pie Graph Tool` |
| AI-GRAPHAXIS-020 | 饼图 | 图表选项页 | 点排序 (327.33, 336) | 全部、第一个、无（勾选）。 | `ai:tool/Adobe Pie Graph Tool` |
| AI-GRAPHAXIS-021 | 饼图 | 图表选项页 | 点位置 (159.33, 365.33) | 比例（勾选）、相等、堆积。 | `ai:tool/Adobe Pie Graph Tool` |
| AI-GRAPHAXIS-022 | 散点图 | 从饼图点第 7 格，散点图 | 点页签选择 (112, 62.67) | 图表选项（勾选）、数值轴、下侧轴。 | `ai:tool/Adobe Scatter Graph Tool` |
| AI-GRAPHAXIS-023 | 雷达图 | 从散点图点第 9 格，雷达图 | 点页签选择 (112, 62.67) | 图表选项（勾选）、数值轴。 | `ai:tool/Adobe Radar Graph Tool` |
| AI-GRAPHAXIS-024 | 散点图 | 重新打开散点图选项，展开顶端下拉 | 点第三行 (78, 128) | 下侧轴也有刻度值、刻度线和添加标签。最小值 0、最大值 1、刻度 5，三栏灰显。六个原生文本区与柱形图数值轴的位置和尺寸一致。 | `ai:tool/Adobe Scatter Graph Tool` |
| AI-GRAPHAXIS-025 | 散点图 | 下侧轴页 | 点忽略计算出的值 (49.33, 114.67) | 最小值、最大值和刻度均启用，三栏变成 −1、0、1。绘制仍为 0，前缀和后缀为空。 | `ai:tool/Adobe Scatter Graph Tool` |

### 下拉菜单边界

下拉底色 #323232，单行步距 22。选中项左侧打勾，文字是蓝色。JSON 给出每项相对下拉框的文字矩形。英文为对照译名。

| 工具 | 下拉框 | 英文项，按画面顺序 | 左、上、宽、高 | 本机截图 |
|---|---|---|---|---|
| 柱形图 | 页签选择 / Page | Graph Options、Value Axis、Category Axis | 32.67, 73.33, 90.67, 66 | graph-axis-choice.png |
| 柱形图 | 数值轴 / Value Axis | Left Side、Right Side、Both Sides | 233.33, 165.33, 134, 66 | graph-axis-side.png |
| 柱形图 | 长度 / Length | None、Short、Full Width | 101.33, 129.33, 68, 66 | graph-category-length.png |
| 柱形图 | 长度 / Length | None、Short、Full Width | 114.67, 225.33, 68.67, 66 | graph-value-length.png |
| 条形图 | 数值轴 / Value Axis | Top Side、Bottom Side、Both Sides | 233.33, 165.33, 134, 66 | graph-bar-side.png |
| 饼图 | 图例 / Legend | No Legend、Standard Legend、Legends in Wedges | 101.33, 345.33, 90, 66 | graph-pie-legend.png |
| 饼图 | 排序 / Sort | All、First、None | 260.67, 345.33, 78, 66 | graph-pie-sort.png |
| 饼图 | 位置 / Position | Ratio、Even、Stacked | 101.33, 376, 68, 66.67 | graph-pie-position.png |
| 散点图 | 页签选择 / Page | Graph Options、Value Axis、Bottom Axis | 32.67, 73.33, 90.67, 66 | graph-scatter-choice.png |
| 雷达图 | 页签选择 / Page | Graph Options、Value Axis | 32.67, 73.33, 90.67, 44 | graph-radar-choice.png |

### 轴页面

轴页的原生文本区域用宋体，字体高度 13.33。编辑框外底 #262626，主体底 #323232。复选框约 12 × 12。下列文本区按左、上、宽、高排列。

| 页 | 控件 | 矩形 | 初值和变化 |
|---|---|---|---|
| 数值轴 | 忽略计算出的值 / Override Calculated Values | 43.33, 108.67, 12, 12 | 未勾选。打开后下方三框可改。 |
| 数值轴 | 长度 / Length | 114.67, 204, 68, 21.33 | 短 |
| 数值轴 | 最小值 / Min | 117.33, 135.33, 72, 15.33 | 0，勾选后 −1 |
| 数值轴 | 最大值 / Max | 277.33, 135.33, 72, 15.33 | 1，勾选后 0 |
| 数值轴 | 刻度 / Divisions | 424.67, 135.33, 58.67, 15.33 | 5，勾选后 1。实测 1 至 1000 |
| 数值轴 | 绘制 / Draw | 117.33, 237.33, 58.67, 15.33 | 0。实测 0 至 1000 个刻度线 / 刻度 |
| 数值轴 | 前缀 / Prefix | 118.67, 308, 57.33, 16 | 空 |
| 数值轴 | 后缀 / Suffix | 118.67, 339.33, 57.33, 15.33 | 空 |
| 类别轴 | 长度 / Length | 101.33, 108, 68, 21.33 | 短 |
| 类别轴 | 绘制 / Draw | 104.67, 141.33, 58.67, 15.33 | 0。实测 0 至 1000 个刻度线 / 刻度 |
| 类别轴 | 在标签之间绘制刻度线 / Draw Tick Marks Between Labels | 102, 170.67, 12, 12 | 已勾选 |

- 数值轴的刻度值 / Tick Values、刻度线 / Tick Marks、添加标签 / Add Labels 分组左缘 x≈32.67，右缘 x≈496。各组上下边约在 y=90 至 168.67、186 至 270.67、288 至 372.67。类别轴只保留刻度线框，y≈90 至 199.33。
- 初始页见 graph-value.png、graph-category.png。勾选后见 graph-value-manual.png。末次联动见 graph-value-after.png。输入 −99999999999 和 99999999999，离开框后分别显示 −2147483 和 2147483。这是本次大数输入的回读值，未逐位验证小数边界。
- 刻度为 1 时，向上改最小值并越过最大值，另一栏会自动调高。反过来也会自动调低。两次调整在按 Tab 前已经能读到，Tab 后保持。未测其他刻度下的联动步距。
- 散点图下侧轴的两个状态见 graph-bottom.png 和 graph-bottom-manual.png。只有下拉框标题与柱形图数值轴不同，六个文本框的位置见上表。
