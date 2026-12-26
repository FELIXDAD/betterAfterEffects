# 螺旋线（Spiral）

Illustrator 2026 30.1.0（136R） · Windows 11 专业版 26200 x64 · 简体中文 · 3840 × 2160，150% · 2026-12-27

8 条记录。实测画板单击、初始控件和 Esc 退出。另测数值超限。未测确定后的构造结果和撤销。

坐标和尺寸均为系统缩放 100% 的 px，由实测物理像素除以 1.5，保留至多两位小数。矩形为左、上、宽、高。以各截图左上角为原点。画布缩放不影响界面读数。 [结构化数据](spiral-size.json) 逐状态列出原生文本框和可见内容分组。可见内容为像素边界，点击热区另测。

## 复测

| 编号 | 起始状态 | 操作 | 结果 | 清单 ID |
|---|---|---|---|---|
| AI-SPIRALDRAW-001 | 单画板 RGB，1200 × 720 pt，画布 47.06%，没有选择。用螺旋线工具 | 在画板空白处单击。相对应用左上 (1212.67,686) | 打开「螺旋线」。半径 50 pt，衰减 80%，焦点在段数 10。 | `ai:tool/Adobe Shape Construction Spiral Tool` |
| AI-SPIRALDRAW-002 | 初次打开，未改值 | 按 Esc | 窗口关闭，未选中对象，路径数仍为 9。 | `ai:tool/Adobe Shape Construction Spiral Tool` |
| AI-SPIRALDRAW-003 | 在原点位再单击打开，「半径」显示 50 pt | 点该框，Ctrl+A，输入 99999，按 Tab | 框中显示 8191.5 pt。 | `ai:tool/Adobe Shape Construction Spiral Tool` |
| AI-SPIRALDRAW-004 | 「半径」显示 8191.5 pt | 点该框，Ctrl+A，输入 -1，按 Tab | 框中显示 5 pt。 | `ai:tool/Adobe Shape Construction Spiral Tool` |
| AI-SPIRALDRAW-005 | 「衰减」显示 80% | 点该框，Ctrl+A，输入 99999，按 Tab | 框中显示 150%。 | `ai:tool/Adobe Shape Construction Spiral Tool` |
| AI-SPIRALDRAW-006 | 「衰减」显示 150% | 点该框，Ctrl+A，输入 -1，按 Tab | 框中显示 5%。 | `ai:tool/Adobe Shape Construction Spiral Tool` |
| AI-SPIRALDRAW-007 | 「段数」显示 10 | 点该框，Ctrl+A，输入 99999，按 Tab | 框中显示 1000。 | `ai:tool/Adobe Shape Construction Spiral Tool` |
| AI-SPIRALDRAW-008 | 「段数」显示 1000 | 点该框，Ctrl+A，输入 -1，按 Tab | 框中显示 2。 | `ai:tool/Adobe Shape Construction Spiral Tool` |

子控件没有单列清单 ID。

## 外观

| 状态 | 宽 × 高 | 本机截图名 | 原生字段字体高度 |
|---|---|---|---|
| 画板单击 | 234 × 304.67 | spiral-size.png | 13.33 |

- 单击相对画板白色内区左上 (266.67,220)。此处给出的是换算到显示缩放 100% 的屏幕像素。画板文档坐标和 pt 不参与换算。
- 系统标题条高约 30，窗口无调整大小样式。原生编辑区字体为宋体，自绘标签可见高度约 12。确切字号没看清。
- 常见色为#323232、#F3F3F3、#262626、#1F1F1F、#FCFCFC、#CDCDCD。
- 前三框左 81.33，纵向步距约 43。样式两格各宽约 38。半径试出 5 至 8191.5 pt，衰减 5% 至 150%，段数 2 至 1000。双击工具栏的结果见[直线段工具组](line-tool-options.md)。

| 控件 | 左、上、宽、高 | 初始显示 |
|---|---|---|
| 半径 | 81.33, 52, 91.33, 21.33 | 50 pt |
| 衰减 | 81.33, 94.67, 71.33, 21.33 | 80% |
| 段数 | 81.33, 138, 76, 21.33 | 10，全选，带上下箭头 |
| 样式 | 81.33, 180.67, 77.33, 38.67 | 两种方向，左项选中 |
| 确定 | 23.33, 240.67, 92.67, 26 | 粗框 |
| 取消 | 120, 240.67, 92.67, 26 | 可用 |

## 输入失焦

再次单击同一点打开。按下表顺序逐项全选并键入，按 Tab 读回。最后按 Esc 关闭，没提交形状。只列实际显示的值。未逐个检查临界值附近的步进。
