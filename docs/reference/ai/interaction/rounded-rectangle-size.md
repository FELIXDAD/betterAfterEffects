# 圆角矩形（Rounded Rectangle）

Illustrator 2026 30.1.0（136R） · Windows 11 专业版 26200 x64 · 简体中文 · 3840 × 2160，150% · 2026-12-27

8 条记录。实测画板单击、初始控件和 Esc 退出。另测数值超限。未测确定后的构造结果和撤销。

坐标和尺寸均为系统缩放 100% 的 px，由实测物理像素除以 1.5，保留至多两位小数。矩形为左、上、宽、高。以各截图左上角为原点。画布缩放不影响界面读数。 [结构化数据](rounded-rectangle-size.json) 逐状态列出原生文本框和可见内容分组。可见内容为像素边界，点击热区另测。

## 复测

| 编号 | 起始状态 | 操作 | 结果 | 清单 ID |
|---|---|---|---|---|
| AI-ROUNDDRAW-001 | 单画板 RGB，1200 × 720 pt，画布 47.06%，没有选择。用圆角矩形工具 | 在画板空白处单击。相对应用左上 (1212.67,686) | 打开「圆角矩形」。100 × 100 pt，圆角半径 12 pt。 | `ai:tool/Adobe Rounded Rectangle Tool` |
| AI-ROUNDDRAW-002 | 初次打开，未改值 | 按 Esc | 窗口关闭，未选中对象，路径数仍为 9。 | `ai:tool/Adobe Rounded Rectangle Tool` |
| AI-ROUNDDRAW-003 | 在原点位再单击打开，「宽度」显示 100 pt | 点该框，Ctrl+A，输入 99999，按 Tab | 框中显示 16383 pt。 | `ai:tool/Adobe Rounded Rectangle Tool` |
| AI-ROUNDDRAW-004 | 「宽度」显示 16383 pt | 点该框，Ctrl+A，输入 -1，按 Tab | 框中显示 0.0001 pt。 | `ai:tool/Adobe Rounded Rectangle Tool` |
| AI-ROUNDDRAW-005 | 「高度」显示 100 pt | 点该框，Ctrl+A，输入 99999，按 Tab | 框中显示 16383 pt。 | `ai:tool/Adobe Rounded Rectangle Tool` |
| AI-ROUNDDRAW-006 | 「高度」显示 16383 pt | 点该框，Ctrl+A，输入 -1，按 Tab | 框中显示 0.0001 pt。 | `ai:tool/Adobe Rounded Rectangle Tool` |
| AI-ROUNDDRAW-007 | 「圆角半径」显示 12 pt | 点该框，Ctrl+A，输入 99999，按 Tab | 框中显示 8191.5 pt。 | `ai:tool/Adobe Rounded Rectangle Tool` |
| AI-ROUNDDRAW-008 | 「圆角半径」显示 8191.5 pt | 点该框，Ctrl+A，输入 -1，按 Tab | 框中显示 0 pt。 | `ai:tool/Adobe Rounded Rectangle Tool` |

子控件没有单列清单 ID。

## 外观

| 状态 | 宽 × 高 | 本机截图名 | 原生字段字体高度 |
|---|---|---|---|
| 画板单击 | 262.67 × 220.67 | rounded-rectangle-size.png | 13.33 |

- 单击相对画板白色内区左上 (266.67,220)。此处给出的是换算到显示缩放 100% 的屏幕像素。画板文档坐标和 pt 不参与换算。
- 系统标题条高约 30，窗口无调整大小样式。原生编辑区字体为宋体，自绘标签可见高度约 12。确切字号没看清。
- 常见色为#323232、#F3F3F3、#262626、#FCFCFC、#CDCDCD、#0078D4。
- 三个输入框左 107.33，纵向步距约 31。宽高下限读数 0.0001 pt。两者刚改到该值时，圆角仍可输入，99999 失焦后显示 8191.5 pt，−1 变为 0 pt。未确认绘制。

英文为对照译名。截图和界面读数来自简体中文版。

| 控件 | 英文对照 | 左、上、宽、高 | 初始显示 |
|---|---|---|---|
| 宽度 | Width | 107.33, 52, 97.33, 21.33 | 100 pt，全选 |
| 高度 | Height | 107.33, 82.67, 97.33, 21.33 | 100 pt |
| 约束比例 | Constrain Proportions | 220, 70, 15.33, 16.67 | 断链 |
| 圆角半径 | Corner Radius | 107.33, 114, 97.33, 21.33 | 12 pt |
| 确定 | OK | 51.33, 156.67, 92.67, 26 | 粗框 |
| 取消 | Cancel | 148, 156.67, 92.67, 26 | 可用 |

## 输入失焦

再次单击同一点打开。按下表顺序逐项全选并键入，按 Tab 读回。最后按 Esc 关闭，没提交形状。只列实际显示的值。未逐个检查临界值附近的步进。

## 单击画板与双击工具的区别

画布 47.06%，系统 150%。应用左上角起算的物理点为 (1819, 1029)，画板白色内区起算为 (400, 330)。按系统 100% 折算，分别为 (1212.67, 686) 和 (266.67, 220)。若只把画布换到 100%，保留系统缩放，按 2.125 倍换算，画板内为 (850, 701.25) 物理 px。该值为换算值。

双击工具按钮时未见新窗口。在画板空白处单击时出现本页的尺寸窗口。

双击见[工具栏记录](tool-double-click.md)。下面并列两个入口原有的编号。

| 工具 | 画板单击 | 本机截图 | 工具双击 | 结果 | 本机截图 | 清单 ID |
|---|---|---|---|---|---|---|
| 圆角矩形 / Rounded Rectangle Tool | AI-ROUNDDRAW-001 | rounded-rectangle-size.png | AI-DBL-025 | 没看到新窗口。 | tool-rounded-rectangle-after.png | `ai:tool/Adobe Rounded Rectangle Tool` |
