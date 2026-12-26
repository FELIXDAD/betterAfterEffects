# 直线段、弧形和两种网格的双击选项

Illustrator 2026 30.1.0（136R） · Windows 11 专业版 26200 x64 · 简体中文 · 3840 × 2160，150% · 2026-12-27

双击 5 条，数值试验 34 条，均为实测。下拉菜单内容、画布单击和拖动另测。

- 实机在单画板 RGB 文档中双击。高级工具栏双列停靠在左边。先切到目标工具，确认高亮，再在同一按钮连续单击两次，间隔约 70 ms。模态选项用 Esc 退出。
- 以下位置和大小都是系统显示缩放 100% 的 px，用 150% 实测值除以 1.5。双击点相对应用窗口左上角。对话框内部坐标相对系统窗口外接框，含透明边缘。画布显示 47.06%，只影响画布。
- 记录的是这次打开时的初值，保留本机原有设置。参数均未提交。清单提供工具 ID 和槽位，开窗结果来自实机。

[逐条数据](line-tool-options.json) 中的坐标按左、上、宽、高排列。

## 工具栏双击结果

| 编号 | 工具 | 起始选择 | 双击位置 | 结果 | 清单 ID |
|---|---|---|---|---|---|
| AI-DBL-019 | 直线段 | 未选对象 | 55.33, 150.67 | 直线段工具选项。 | `ai:tool/Adobe Line Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-DBL-020 | 弧形 | 未选对象 | 55.33, 150.67 | 弧线段工具选项。 | `ai:tool/Adobe Arc Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-DBL-021 | 螺旋线 | 未选对象 | 55.33, 150.67 | 没看到新窗口。 | `ai:tool/Adobe Shape Construction Spiral Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-DBL-022 | 矩形网格 | 未选对象 | 55.33, 150.67 | 矩形网格工具选项。 | `ai:tool/Adobe Rectangular Grid Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-DBL-023 | 极坐标网格 | 未选对象 | 55.33, 150.67 | 极坐标网格工具选项。 | `ai:tool/Adobe Polar Grid Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |

## 共用外观

标题栏高约 30，#F3F3F3 底。深色内容区 #323232，输入区 #262626，首个字段的文字被全选，白底蓝选区 #0078D4。字段名可见字高约 12，复选框边长约 12。底部确定在左，取消在右，约 92 × 26，间距约 5，确定外框较粗。螺旋线没有弹出同类对话框。

## 直线段（Line Segment）

长度 100 pt，实测失焦后限制在 1–16383 pt。长度框约 (81.33,52,96.67,21.33)。角度 45°，失焦后 0–360°，圆盘 (82,84,34,34)，右侧角度框 (122.67,91.33,58,20)。线段填色未勾 (23.33,130,12,12)。底部两按钮从 (23.33,168) 开始。

## 弧形（Arc）

X 轴长度与 Y 轴长度均为 100 pt，失焦限制各为 1–16383 pt。两框从 x≈107.33 起，顶 52、83.33，宽约 96.67、高 21.33。四角参考点 (214,52,19.33,19.33) 中左上填实。右侧有白底方形预览 (243.33,60,98,98)。

类型为开放，基线轴为 X 轴。两个下拉框顶约 114、145.33，左边和宽度跟长度框一样。斜率滑杆从 (108.67,186) 到 (284,186)，左凹右凸。数值初值 50，实测 −100 至 100。弧线填色框约 (108,217.33,12,12) 未勾。底部按钮从 (153.33,252.67) 起。

## 矩形网格与极坐标网格（Rectangular Grid / Polar Grid）

两个窗口等大，默认大小、两类分隔线、勾选项和底部按钮的位置相同。上方三个分组框左约 22.67、宽 298，顶 y≈59.33、166、282。宽、高均为 100 pt，失焦后各为 1–16383 pt，四角参考点 (166,78,19.33,19.33) 中左上填实。

每个分隔线组都有数量框和倾斜滑杆。数量初值 5，失焦后 0–999。倾斜初值 0%，失焦后 −500% 至 500%。滑杆从 x≈92 到 260.67，中心 y≈225、341。右侧数值框约 44 × 20。

矩形网格先水平再垂直分隔线。第一条滑杆左下右上，第二条左端表示左方、右端表示右方。使用外部矩形作为框架已勾，填色网格未勾。

极坐标网格先同心圆再径向分隔线。第一条左内右外，第二条左下右上。从椭圆形创建复合路径、填色网格都未勾。两窗的勾选框均在 x≈23.33、y≈399.33 和 424。底部按钮从 (133.33,460) 开始。

## 数值框越界试验

每行都在上方对应的选项窗内。点入字段，Ctrl+A 后输入指定数字，不手写单位，按 Tab 移开焦点，读取框内文字。最后用 Esc 离开对话框。实测的是失焦结果。没有测试点击确定后的二次校验，越界值回落也不能证明小数精度。

| 编号 | 工具 | 按键前 | 输入 | Tab 后 | 清单 ID |
|---|---|---|---|---|---|
| AI-LINEFIELDS-001 | 直线段 | 长度 为 100 pt | 99999 | 16383 pt | `ai:tool/Adobe Line Tool` |
| AI-LINEFIELDS-002 | 直线段 | 长度 为 16383 pt | -99 | 1 pt | `ai:tool/Adobe Line Tool` |
| AI-LINEFIELDS-003 | 直线段 | 角度 为 45° | 99999 | 360° | `ai:tool/Adobe Line Tool` |
| AI-LINEFIELDS-004 | 直线段 | 角度 为 360° | -99 | 0° | `ai:tool/Adobe Line Tool` |
| AI-LINEFIELDS-005 | 弧形 | X 轴长度 为 100 pt | 99999 | 16383 pt | `ai:tool/Adobe Arc Tool` |
| AI-LINEFIELDS-006 | 弧形 | X 轴长度 为 16383 pt | -99999 | 1 pt | `ai:tool/Adobe Arc Tool` |
| AI-LINEFIELDS-007 | 弧形 | Y 轴长度 为 100 pt | 99999 | 16383 pt | `ai:tool/Adobe Arc Tool` |
| AI-LINEFIELDS-008 | 弧形 | Y 轴长度 为 16383 pt | -99999 | 1 pt | `ai:tool/Adobe Arc Tool` |
| AI-LINEFIELDS-009 | 弧形 | 斜率 为 50 | 99999 | 100 | `ai:tool/Adobe Arc Tool` |
| AI-LINEFIELDS-010 | 弧形 | 斜率 为 100 | -99999 | -100 | `ai:tool/Adobe Arc Tool` |
| AI-LINEFIELDS-011 | 矩形网格 | 宽度 为 100 pt | 99999 | 16383 pt | `ai:tool/Adobe Rectangular Grid Tool` |
| AI-LINEFIELDS-012 | 矩形网格 | 宽度 为 16383 pt | -99999 | 1 pt | `ai:tool/Adobe Rectangular Grid Tool` |
| AI-LINEFIELDS-013 | 矩形网格 | 高度 为 100 pt | 99999 | 16383 pt | `ai:tool/Adobe Rectangular Grid Tool` |
| AI-LINEFIELDS-014 | 矩形网格 | 高度 为 16383 pt | -99999 | 1 pt | `ai:tool/Adobe Rectangular Grid Tool` |
| AI-LINEFIELDS-015 | 矩形网格 | 水平数量 为 5 | 99999 | 999 | `ai:tool/Adobe Rectangular Grid Tool` |
| AI-LINEFIELDS-016 | 矩形网格 | 水平数量 为 999 | -99999 | 0 | `ai:tool/Adobe Rectangular Grid Tool` |
| AI-LINEFIELDS-017 | 矩形网格 | 水平倾斜 为 0% | 99999 | 500% | `ai:tool/Adobe Rectangular Grid Tool` |
| AI-LINEFIELDS-018 | 矩形网格 | 水平倾斜 为 500% | -99999 | -500% | `ai:tool/Adobe Rectangular Grid Tool` |
| AI-LINEFIELDS-019 | 矩形网格 | 垂直数量 为 5 | 99999 | 999 | `ai:tool/Adobe Rectangular Grid Tool` |
| AI-LINEFIELDS-020 | 矩形网格 | 垂直数量 为 999 | -99999 | 0 | `ai:tool/Adobe Rectangular Grid Tool` |
| AI-LINEFIELDS-021 | 矩形网格 | 垂直倾斜 为 0% | 99999 | 500% | `ai:tool/Adobe Rectangular Grid Tool` |
| AI-LINEFIELDS-022 | 矩形网格 | 垂直倾斜 为 500% | -99999 | -500% | `ai:tool/Adobe Rectangular Grid Tool` |
| AI-LINEFIELDS-023 | 极坐标网格 | 宽度 为 100 pt | 99999 | 16383 pt | `ai:tool/Adobe Polar Grid Tool` |
| AI-LINEFIELDS-024 | 极坐标网格 | 宽度 为 16383 pt | -99999 | 1 pt | `ai:tool/Adobe Polar Grid Tool` |
| AI-LINEFIELDS-025 | 极坐标网格 | 高度 为 100 pt | 99999 | 16383 pt | `ai:tool/Adobe Polar Grid Tool` |
| AI-LINEFIELDS-026 | 极坐标网格 | 高度 为 16383 pt | -99999 | 1 pt | `ai:tool/Adobe Polar Grid Tool` |
| AI-LINEFIELDS-027 | 极坐标网格 | 同心圆数量 为 5 | 99999 | 999 | `ai:tool/Adobe Polar Grid Tool` |
| AI-LINEFIELDS-028 | 极坐标网格 | 同心圆数量 为 999 | -99999 | 0 | `ai:tool/Adobe Polar Grid Tool` |
| AI-LINEFIELDS-029 | 极坐标网格 | 同心圆倾斜 为 0% | 99999 | 500% | `ai:tool/Adobe Polar Grid Tool` |
| AI-LINEFIELDS-030 | 极坐标网格 | 同心圆倾斜 为 500% | -99999 | -500% | `ai:tool/Adobe Polar Grid Tool` |
| AI-LINEFIELDS-031 | 极坐标网格 | 径向数量 为 5 | 99999 | 999 | `ai:tool/Adobe Polar Grid Tool` |
| AI-LINEFIELDS-032 | 极坐标网格 | 径向数量 为 999 | -99999 | 0 | `ai:tool/Adobe Polar Grid Tool` |
| AI-LINEFIELDS-033 | 极坐标网格 | 径向倾斜 为 0% | 99999 | 500% | `ai:tool/Adobe Polar Grid Tool` |
| AI-LINEFIELDS-034 | 极坐标网格 | 径向倾斜 为 500% | -99999 | -500% | `ai:tool/Adobe Polar Grid Tool` |

## 本机截图和文本框

截图名与双击工具对应，不随文档发布。下列矩形只含原生文本编辑区，不含包围它的框线、单位标签或下拉按钮。没有读到原生框的位置用横线表示。

| 入口 | 截图名 | 宽 × 高 | 原生字号高度 | 文本编辑区 |
|---|---|---|---|---|
| 直线段 | tool-line.png | 234 × 231.33 | 13.33 | (84.67, 54, 90.67, 16)、(125.33, 93.33, 52, 15.33) |
| 弧形 | tool-arc.png | 364 × 316.67 | 13.33 | (110.67, 54, 90.67, 16)、(110.67, 85.33, 90.67, 15.33)、(293.33, 178, 44.67, 16) |
| 矩形网格 | tool-rectangular-grid.png | 344 × 523.33 | 13.33 | (94.67, 79.33, 58.67, 15.33)、(94.67, 110, 58.67, 16)、(94.67, 186, 45.33, 16)、(269.33, 217.33, 38.67, 15.33)、(94.67, 302, 45.33, 16)、(269.33, 333.33, 38.67, 15.33) |
| 极坐标网格 | tool-polar-grid.png | 344 × 523.33 | 13.33 | (94.67, 79.33, 58.67, 15.33)、(94.67, 110, 58.67, 16)、(94.67, 186, 45.33, 16)、(269.33, 217.33, 38.67, 15.33)、(94.67, 302, 45.33, 16)、(269.33, 333.33, 38.67, 15.33) |
