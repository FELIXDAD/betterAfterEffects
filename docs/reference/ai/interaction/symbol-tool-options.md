# 符号工具选项（Symbolism Tools Options）

Illustrator 2026 30.1.0（136R） · Windows 11 专业版 26200 x64 · 简体中文 · 3840 × 2160，150% · 2026-12-27

双击入口 8 条。新增 42 条输入记录和 4 条跨窗口复测。本轮补 6 条。另测 13 条页内切换和方法菜单。已逐页测三项输入边界和六个可用的方法菜单。未测压感和切换文档后的保留行为。

- 实机在单画板 RGB 文档中双击。高级工具栏双列停靠在左边。先切到目标工具，确认高亮，再在同一按钮连续单击两次，间隔约 70 ms。模态选项用 Esc 退出。
- 以下位置和大小都是系统显示缩放 100% 的 px，用 150% 实测值除以 1.5。双击点相对应用窗口左上角。对话框内部坐标相对系统窗口外接框，含透明边缘。画布显示 47.06%，只影响画布。
- 记录的是这次打开时的初值，保留本机原有设置。工具关闭后没有提交参数。清单提供工具 ID 和槽位，开窗结果来自实机。

[逐条数据](symbol-tool-options.json) 中的坐标按左、上、宽、高排列。

## 工具栏双击结果

| 编号 | 工具 | 起始选择 | 双击位置 | 结果 | 清单 ID |
|---|---|---|---|---|---|
| AI-DBL-067 | 符号喷枪 | 未选对象 | 55.33, 342.67 | 符号工具选项，第 1 页。方法灰显。紧缩、大小、旋转、滤色、染色、样式六项均为平均。 | `ai:tool/Adobe Symbol Sprayer Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-DBL-068 | 符号移位器 | 未选对象 | 55.33, 342.67 | 符号工具选项，第 2 页。方法灰显。中央只有移位提示，没有六项下拉框。 | `ai:tool/Adobe Symbol Shifter Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-DBL-069 | 符号紧缩器 | 未选对象 | 55.33, 342.67 | 符号工具选项，第 3 页。方法可选。中央只有紧缩提示。 | `ai:tool/Adobe Symbol Scruncher Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-DBL-070 | 符号缩放器 | 未选对象 | 55.33, 342.67 | 符号工具选项，第 4 页。方法可选。等比缩放、调整大小影响密度均勾选。 | `ai:tool/Adobe Symbol Sizer Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-DBL-071 | 符号旋转器 | 未选对象 | 55.33, 342.67 | 符号工具选项，第 5 页。方法可选。中央显示快捷键说明区，没有额外开关。 | `ai:tool/Adobe Symbol Spinner Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-DBL-072 | 符号着色器 | 未选对象 | 55.33, 342.67 | 符号工具选项，第 6 页。方法可选。中央显示染色提示。 | `ai:tool/Adobe Symbol Stainer Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-DBL-073 | 符号滤色器 | 未选对象 | 55.33, 342.67 | 符号工具选项，第 7 页。方法可选。中央显示透明度提示。 | `ai:tool/Adobe Symbol Screener Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-DBL-074 | 符号样式器 | 未选对象 | 55.33, 342.67 | 符号工具选项，第 8 页。方法可选。中央显示样式提示。 | `ai:tool/Adobe Symbol Styler Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |

## 共同布局

对话框为 452 × 420.67。八个入口的窗口大小一样，选中页和下面的内容不同。首轮八张截图的上方数值相同。测过密度后再开，密度会保留，见末节。

| 控件 | 左、上、宽、高 (px) | 打开时 |
|---|---|---|
| 直径 (D) | 120, 52, 71.33, 21.33 | 200 pt，文字全选 |
| 方法 (M) | 120, 82.67, 90.67, 21.33 | 用户定义。前两页灰显 |
| 强度 (I) | 120, 114, 71.33, 21.33 | 8，无单位 |
| 强度右侧下拉框 | 201.33, 114, 77.33, 21.33 | 固定，灰显 |
| 符号组密度 (S) | 120, 145, 71.33, 21.33 | 5，无单位 |
| 工具切换栏 | 111.33, 176, 230.67, 24 | 八格，按上表顺序排列。选中格底色变深 |
| 工具选项区 | 22.67, 188, 407.33, 122 | 工具切换栏跨在上边线上 |
| 显示画笔大小和强度 (B) | 23.33, 321.33, 12, 12 | 勾选 |
| 确定 | 241.33, 356.67, 92, 26.67 | 默认按钮，加粗边框 |
| 取消 | 338, 356.67, 92, 26.67 | 细边框 |

在第 1 页依次全选各输入框的内容，键入 99999 后按 Tab，再全选并键入 -99 后按 Tab。直径改为 999 pt、1 pt。强度改为 10、1。符号组密度改为 10、1。未弹出提示。Esc 退出。

第 1 页六个下拉框排成两列。左列从上到下是紧缩、大小、旋转，右列是滤色、染色、样式。左边界分别为 91.33 和 330，三行上沿为 211.33、242.67、273.33，每个约 90 × 21。第 4 页勾选框左边界为 33.33，上沿为 210.67、236，尺寸都是 12 × 12。

面板底色 #323232，输入框 #262626，文字选中底色 #0078D7，未选中勾选框的描边和勾选块可见灰色 #999999。上部四行间距约 31。标签可见字高约 12，原生输入框字高按窗口读取。

## 本机截图和文本框

截图名与双击工具对应，不随文档发布。下列矩形只含原生文本编辑区，不含包围它的框线、单位标签或下拉按钮。没有读到原生框的位置用横线表示。

| 入口 | 截图名 | 宽 × 高 | 原生字号高度 | 文本编辑区 |
|---|---|---|---|---|
| 符号喷枪 | tool-symbol-sprayer.png | 452 × 420.67 | 13.33 | (123.33, 54, 64.67, 16)、(123.33, 116, 64.67, 16)、(123.33, 147.33, 64.67, 15.33) |
| 符号移位器 | tool-symbol-shifter.png | 452 × 420.67 | 13.33 | (123.33, 54, 64.67, 16)、(123.33, 116, 64.67, 16)、(123.33, 147.33, 64.67, 15.33) |
| 符号紧缩器 | tool-symbol-scruncher.png | 452 × 420.67 | 13.33 | (123.33, 54, 64.67, 16)、(123.33, 116, 64.67, 16)、(123.33, 147.33, 64.67, 15.33) |
| 符号缩放器 | tool-symbol-sizer.png | 452 × 420.67 | 13.33 | (123.33, 54, 64.67, 16)、(123.33, 116, 64.67, 16)、(123.33, 147.33, 64.67, 15.33) |
| 符号旋转器 | tool-symbol-spinner.png | 452 × 420.67 | 13.33 | (123.33, 54, 64.67, 16)、(123.33, 116, 64.67, 16)、(123.33, 147.33, 64.67, 15.33) |
| 符号着色器 | tool-symbol-stainer.png | 452 × 420.67 | 13.33 | (123.33, 54, 64.67, 16)、(123.33, 116, 64.67, 16)、(123.33, 147.33, 64.67, 15.33) |
| 符号滤色器 | tool-symbol-screener.png | 452 × 420.67 | 13.33 | (123.33, 54, 64.67, 16)、(123.33, 116, 64.67, 16)、(123.33, 147.33, 64.67, 15.33) |
| 符号样式器 | tool-symbol-styler.png | 452 × 420.67 | 13.33 | (123.33, 54, 64.67, 16)、(123.33, 116, 64.67, 16)、(123.33, 147.33, 64.67, 15.33) |

## 键入越界值后按 Tab

本组另用单列高级工具栏。画布 47.06%，未选图稿。切到目标工具后双击同一按钮。下表双击点相对主窗，字段点击点相对选项窗左上角。两者均为系统 100% 的 px，由 150% 实测值除以 1.5。英文为对照译名。

依次点入各框，核对文本框焦点，按 Ctrl+A 后输入，不带单位。失焦前读回键入的全部字符，再按 Tab 读回显示值。各框先试正数，再试负数。未弹出提示。最后按 Esc 取消整个窗口。结果适用于本次失焦，不推断提交后精度。

其余七个入口的三项失焦范围与喷枪相同。直径 1 至 999 pt，强度和符号组密度均为 1 至 10。移位器本次从密度 5 开始。紧缩器至样式器依次再开时密度为 1，跨窗口对照见末节。

| 工具 | 双击点 | 打开时截图 | 最后一次 Tab 后截图 |
|---|---|---|---|
| 符号移位器 | 24, 664 | tool-symbol-shifter-input.png | tool-symbol-shifter-input-after.png |
| 符号紧缩器 | 24, 664 | tool-symbol-scruncher-input.png | tool-symbol-scruncher-input-after.png |
| 符号缩放器 | 24, 664 | tool-symbol-sizer-input.png | tool-symbol-sizer-input-after.png |
| 符号旋转器 | 24, 664 | tool-symbol-spinner-input.png | tool-symbol-spinner-input-after.png |
| 符号着色器 | 24, 664 | tool-symbol-stainer-input.png | tool-symbol-stainer-input-after.png |
| 符号滤色器 | 24, 664 | tool-symbol-screener-input.png | tool-symbol-screener-input-after.png |
| 符号样式器 | 24, 664 | tool-symbol-styler-input.png | tool-symbol-styler-input-after.png |

| 工具 | 字段 | 点击点 | 打开时 | 输入 99999 后 | 输入 −99999 后 |
|---|---|---|---|---|---|
| 符号移位器 | 直径 / Diameter | 155.33, 62 | 200 pt | 999 pt | 1 pt |
| 符号移位器 | 强度 / Intensity | 155.33, 124 | 8 | 10 | 1 |
| 符号移位器 | 符号组密度 / Symbol Set Density | 155.33, 154.67 | 5 | 10 | 1 |
| 符号紧缩器 | 直径 / Diameter | 155.33, 62 | 200 pt | 999 pt | 1 pt |
| 符号紧缩器 | 强度 / Intensity | 155.33, 124 | 8 | 10 | 1 |
| 符号紧缩器 | 符号组密度 / Symbol Set Density | 155.33, 154.67 | 1 | 10 | 1 |
| 符号缩放器 | 直径 / Diameter | 155.33, 62 | 200 pt | 999 pt | 1 pt |
| 符号缩放器 | 强度 / Intensity | 155.33, 124 | 8 | 10 | 1 |
| 符号缩放器 | 符号组密度 / Symbol Set Density | 155.33, 154.67 | 1 | 10 | 1 |
| 符号旋转器 | 直径 / Diameter | 155.33, 62 | 200 pt | 999 pt | 1 pt |
| 符号旋转器 | 强度 / Intensity | 155.33, 124 | 8 | 10 | 1 |
| 符号旋转器 | 符号组密度 / Symbol Set Density | 155.33, 154.67 | 1 | 10 | 1 |
| 符号着色器 | 直径 / Diameter | 155.33, 62 | 200 pt | 999 pt | 1 pt |
| 符号着色器 | 强度 / Intensity | 155.33, 124 | 8 | 10 | 1 |
| 符号着色器 | 符号组密度 / Symbol Set Density | 155.33, 154.67 | 1 | 10 | 1 |
| 符号滤色器 | 直径 / Diameter | 155.33, 62 | 200 pt | 999 pt | 1 pt |
| 符号滤色器 | 强度 / Intensity | 155.33, 124 | 8 | 10 | 1 |
| 符号滤色器 | 符号组密度 / Symbol Set Density | 155.33, 154.67 | 1 | 10 | 1 |
| 符号样式器 | 直径 / Diameter | 155.33, 62 | 200 pt | 999 pt | 1 pt |
| 符号样式器 | 强度 / Intensity | 155.33, 124 | 8 | 10 | 1 |
| 符号样式器 | 符号组密度 / Symbol Set Density | 155.33, 154.67 | 1 | 10 | 1 |

| 编号 | 工具 | 按键前 | 操作 | 结果 | 清单 ID |
|---|---|---|---|---|---|
| AI-SYMINPUT-001 | 符号移位器 | 直径 200 pt | 全选，输入 99999，按 Tab | 999 pt | `ai:tool/Adobe Symbol Shifter Tool` |
| AI-SYMINPUT-002 | 符号移位器 | 直径 999 pt | 全选，输入 -99999，按 Tab | 1 pt | `ai:tool/Adobe Symbol Shifter Tool` |
| AI-SYMINPUT-003 | 符号移位器 | 强度 8 | 全选，输入 99999，按 Tab | 10 | `ai:tool/Adobe Symbol Shifter Tool` |
| AI-SYMINPUT-004 | 符号移位器 | 强度 10 | 全选，输入 -99999，按 Tab | 1 | `ai:tool/Adobe Symbol Shifter Tool` |
| AI-SYMINPUT-005 | 符号移位器 | 符号组密度 5 | 全选，输入 99999，按 Tab | 10 | `ai:tool/Adobe Symbol Shifter Tool` |
| AI-SYMINPUT-006 | 符号移位器 | 符号组密度 10 | 全选，输入 -99999，按 Tab | 1 | `ai:tool/Adobe Symbol Shifter Tool` |
| AI-SYMINPUT-007 | 符号紧缩器 | 直径 200 pt | 全选，输入 99999，按 Tab | 999 pt | `ai:tool/Adobe Symbol Scruncher Tool` |
| AI-SYMINPUT-008 | 符号紧缩器 | 直径 999 pt | 全选，输入 -99999，按 Tab | 1 pt | `ai:tool/Adobe Symbol Scruncher Tool` |
| AI-SYMINPUT-009 | 符号紧缩器 | 强度 8 | 全选，输入 99999，按 Tab | 10 | `ai:tool/Adobe Symbol Scruncher Tool` |
| AI-SYMINPUT-010 | 符号紧缩器 | 强度 10 | 全选，输入 -99999，按 Tab | 1 | `ai:tool/Adobe Symbol Scruncher Tool` |
| AI-SYMINPUT-011 | 符号紧缩器 | 符号组密度 1 | 全选，输入 99999，按 Tab | 10 | `ai:tool/Adobe Symbol Scruncher Tool` |
| AI-SYMINPUT-012 | 符号紧缩器 | 符号组密度 10 | 全选，输入 -99999，按 Tab | 1 | `ai:tool/Adobe Symbol Scruncher Tool` |
| AI-SYMINPUT-013 | 符号缩放器 | 直径 200 pt | 全选，输入 99999，按 Tab | 999 pt | `ai:tool/Adobe Symbol Sizer Tool` |
| AI-SYMINPUT-014 | 符号缩放器 | 直径 999 pt | 全选，输入 -99999，按 Tab | 1 pt | `ai:tool/Adobe Symbol Sizer Tool` |
| AI-SYMINPUT-015 | 符号缩放器 | 强度 8 | 全选，输入 99999，按 Tab | 10 | `ai:tool/Adobe Symbol Sizer Tool` |
| AI-SYMINPUT-016 | 符号缩放器 | 强度 10 | 全选，输入 -99999，按 Tab | 1 | `ai:tool/Adobe Symbol Sizer Tool` |
| AI-SYMINPUT-017 | 符号缩放器 | 符号组密度 1 | 全选，输入 99999，按 Tab | 10 | `ai:tool/Adobe Symbol Sizer Tool` |
| AI-SYMINPUT-018 | 符号缩放器 | 符号组密度 10 | 全选，输入 -99999，按 Tab | 1 | `ai:tool/Adobe Symbol Sizer Tool` |
| AI-SYMINPUT-019 | 符号旋转器 | 直径 200 pt | 全选，输入 99999，按 Tab | 999 pt | `ai:tool/Adobe Symbol Spinner Tool` |
| AI-SYMINPUT-020 | 符号旋转器 | 直径 999 pt | 全选，输入 -99999，按 Tab | 1 pt | `ai:tool/Adobe Symbol Spinner Tool` |
| AI-SYMINPUT-021 | 符号旋转器 | 强度 8 | 全选，输入 99999，按 Tab | 10 | `ai:tool/Adobe Symbol Spinner Tool` |
| AI-SYMINPUT-022 | 符号旋转器 | 强度 10 | 全选，输入 -99999，按 Tab | 1 | `ai:tool/Adobe Symbol Spinner Tool` |
| AI-SYMINPUT-023 | 符号旋转器 | 符号组密度 1 | 全选，输入 99999，按 Tab | 10 | `ai:tool/Adobe Symbol Spinner Tool` |
| AI-SYMINPUT-024 | 符号旋转器 | 符号组密度 10 | 全选，输入 -99999，按 Tab | 1 | `ai:tool/Adobe Symbol Spinner Tool` |
| AI-SYMINPUT-025 | 符号着色器 | 直径 200 pt | 全选，输入 99999，按 Tab | 999 pt | `ai:tool/Adobe Symbol Stainer Tool` |
| AI-SYMINPUT-026 | 符号着色器 | 直径 999 pt | 全选，输入 -99999，按 Tab | 1 pt | `ai:tool/Adobe Symbol Stainer Tool` |
| AI-SYMINPUT-027 | 符号着色器 | 强度 8 | 全选，输入 99999，按 Tab | 10 | `ai:tool/Adobe Symbol Stainer Tool` |
| AI-SYMINPUT-028 | 符号着色器 | 强度 10 | 全选，输入 -99999，按 Tab | 1 | `ai:tool/Adobe Symbol Stainer Tool` |
| AI-SYMINPUT-029 | 符号着色器 | 符号组密度 1 | 全选，输入 99999，按 Tab | 10 | `ai:tool/Adobe Symbol Stainer Tool` |
| AI-SYMINPUT-030 | 符号着色器 | 符号组密度 10 | 全选，输入 -99999，按 Tab | 1 | `ai:tool/Adobe Symbol Stainer Tool` |
| AI-SYMINPUT-031 | 符号滤色器 | 直径 200 pt | 全选，输入 99999，按 Tab | 999 pt | `ai:tool/Adobe Symbol Screener Tool` |
| AI-SYMINPUT-032 | 符号滤色器 | 直径 999 pt | 全选，输入 -99999，按 Tab | 1 pt | `ai:tool/Adobe Symbol Screener Tool` |
| AI-SYMINPUT-033 | 符号滤色器 | 强度 8 | 全选，输入 99999，按 Tab | 10 | `ai:tool/Adobe Symbol Screener Tool` |
| AI-SYMINPUT-034 | 符号滤色器 | 强度 10 | 全选，输入 -99999，按 Tab | 1 | `ai:tool/Adobe Symbol Screener Tool` |
| AI-SYMINPUT-035 | 符号滤色器 | 符号组密度 1 | 全选，输入 99999，按 Tab | 10 | `ai:tool/Adobe Symbol Screener Tool` |
| AI-SYMINPUT-036 | 符号滤色器 | 符号组密度 10 | 全选，输入 -99999，按 Tab | 1 | `ai:tool/Adobe Symbol Screener Tool` |
| AI-SYMINPUT-037 | 符号样式器 | 直径 200 pt | 全选，输入 99999，按 Tab | 999 pt | `ai:tool/Adobe Symbol Styler Tool` |
| AI-SYMINPUT-038 | 符号样式器 | 直径 999 pt | 全选，输入 -99999，按 Tab | 1 pt | `ai:tool/Adobe Symbol Styler Tool` |
| AI-SYMINPUT-039 | 符号样式器 | 强度 8 | 全选，输入 99999，按 Tab | 10 | `ai:tool/Adobe Symbol Styler Tool` |
| AI-SYMINPUT-040 | 符号样式器 | 强度 10 | 全选，输入 -99999，按 Tab | 1 | `ai:tool/Adobe Symbol Styler Tool` |
| AI-SYMINPUT-041 | 符号样式器 | 符号组密度 1 | 全选，输入 99999，按 Tab | 10 | `ai:tool/Adobe Symbol Styler Tool` |
| AI-SYMINPUT-042 | 符号样式器 | 符号组密度 10 | 全选，输入 -99999，按 Tab | 1 | `ai:tool/Adobe Symbol Styler Tool` |

## 按 Esc 后切换符号工具

首次逐页只读时，八个工具的密度框都显示 5。本轮依次从移位器测到样式器，每页在密度为 1 时按 Esc。紧缩器至样式器再打开时密度已为 1。下表是同一文档内切换工具的结果，跨文档和重启未测。双击点按单列工具栏计算。

| 编号 | 起始状态 | 操作 | 结果 | 本机截图 | 清单 ID |
|---|---|---|---|---|---|
| AI-SYMCANCEL-001 | 移位器打开时直径 200 pt、强度 8、密度 5。三项都已用 Tab 移到下限 1 | 按 Esc，切到紧缩器，双击 (24, 664) | 直径回到 200 pt，强度回到 8。密度仍为 1。 | tool-symbol-shifter-input-after.png、tool-symbol-scruncher-input.png | `ai:tool/Adobe Symbol Shifter Tool`、`ai:tool/Adobe Symbol Scruncher Tool` |
| AI-SYMCANCEL-002 | 样式器三个数值都已移到下限后按 Esc，暂时切回选择工具 | 切到喷枪，双击 (24, 664) | 直径 200 pt、强度 8，密度仍为 1。 | tool-symbol-sprayer-recheck.png | `ai:tool/Adobe Symbol Styler Tool`、`ai:tool/Adobe Symbol Sprayer Tool` |
| AI-SYMCANCEL-003 | 喷枪的密度框为 1 | 点框心 (155.33, 154.67)，Ctrl+A 后键入 5，按 Tab | 密度显示 5。 | tool-symbol-sprayer-recheck-five.png | `ai:tool/Adobe Symbol Sprayer Tool` |
| AI-SYMCANCEL-004 | 喷枪密度框为 5 | 按 Esc，切到移位器，双击 (24, 664) | 密度恢复为 5，直径 200 pt，强度 8。最后按 Esc 退出。 | tool-symbol-shifter-recheck.png | `ai:tool/Adobe Symbol Sprayer Tool`、`ai:tool/Adobe Symbol Shifter Tool` |

## 下拉菜单实测

单画板 RGB，未选图稿，画布显示 47.06%。切到目标工具，再双击当前按钮。工具栏点击点从应用窗口左上量。弹出位置及打开下拉的点从对话框左上量，分隔线相对下拉菜单。系统 150% 除以 1.5 后均为 100% 的 px。每次看完一项按 Esc 收起，退出对话框也用 Esc。

| 编号 | 工具 | 起始状态 | 操作 | 结果 | 清单 ID |
|---|---|---|---|---|---|
| AI-SPRAYERMENU-001 | 符号喷枪 | 打开符号喷枪工具选项 | 点紧缩下拉 (172, 221.33) | 2 项。平均 打勾。 | `ai:tool/Adobe Symbol Sprayer Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-SPRAYERMENU-002 | 符号喷枪 | 打开符号喷枪工具选项 | 点大小下拉 (172, 252) | 2 项。平均 打勾。 | `ai:tool/Adobe Symbol Sprayer Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-SPRAYERMENU-003 | 符号喷枪 | 打开符号喷枪工具选项 | 点旋转下拉 (172, 282.67) | 2 项。平均 打勾。 | `ai:tool/Adobe Symbol Sprayer Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-SPRAYERMENU-004 | 符号喷枪 | 打开符号喷枪工具选项 | 点滤色下拉 (410, 221.33) | 2 项。平均 打勾。 | `ai:tool/Adobe Symbol Sprayer Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-SPRAYERMENU-005 | 符号喷枪 | 打开符号喷枪工具选项 | 点染色下拉 (410, 252) | 2 项。平均 打勾。 | `ai:tool/Adobe Symbol Sprayer Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-SPRAYERMENU-006 | 符号喷枪 | 打开符号喷枪工具选项 | 点样式下拉 (410, 282.67) | 2 项。平均 打勾。 | `ai:tool/Adobe Symbol Sprayer Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |

菜单项按画面顺序列出。英文为对照译名。JSON 另列各项文字相对菜单左上角的可见范围。

### 符号喷枪工具

单列高级工具栏双击点 (24, 664)。窗口见 tool-symbol-sprayer-menus.png。

**紧缩 / Scrunch**

tool-symbol-sprayer-menus-scrunch.png。起点 (91.33, 232)，宽高 90 × 44.67。平均 / Average（勾选）、用户定义 / User Defined。

**大小 / Size**

tool-symbol-sprayer-menus-size.png。起点 (91.33, 263.33)，宽高 90 × 44。平均 / Average（勾选）、用户定义 / User Defined。

**旋转 / Spin**

tool-symbol-sprayer-menus-spin.png。起点 (91.33, 294)，宽高 90 × 44.67。平均 / Average（勾选）、用户定义 / User Defined。

**滤色 / Screen**

tool-symbol-sprayer-menus-screen.png。起点 (330.67, 232)，宽高 90.67 × 44.67。平均 / Average（勾选）、用户定义 / User Defined。

**染色 / Stain**

tool-symbol-sprayer-menus-stain.png。起点 (330.67, 263.33)，宽高 90.67 × 44。平均 / Average（勾选）、用户定义 / User Defined。

**样式 / Style**

tool-symbol-sprayer-menus-style.png。起点 (330.67, 294)，宽高 90.67 × 44.67。平均 / Average（勾选）、用户定义 / User Defined。

- 直径 200 pt，强度 8，符号组密度 5。上方方法显示用户定义，字段灰显。强度右侧固定也灰显。下半部六个菜单都可以打开，均勾选平均。
- 两列下拉底色 #323232，边线 #3E3E3E。每行步距 22，第一行蓝字。只展开和收起，未切换到用户定义。

## 切换符号工具后展开方法

从单列工具栏双击符号喷枪，本次是在同一窗口切页。每个页面先核对深色选中格，再展开方法。下拉关闭用 Esc。以下点击点相对选项窗口左上。系统 150% 已按 100% 折算，画布 47.06%。

| 编号 | 起始状态 | 操作 | 结果 | 本机截图 | 清单 ID |
|---|---|---|---|---|---|
| AI-SYMMETHOD-001 | 喷枪页 | 点第 3 格 (183.33, 187.33) | 符号紧缩器高亮。方法可用，显示用户定义。 | tool-symbol-sprayer-menus-symbol3.png | `ai:tool/Adobe Symbol Sprayer Tool`、`ai:tool/Adobe Symbol Scruncher Tool` |
| AI-SYMMETHOD-002 | 符号紧缩器页 | 点方法 (200.67, 92.67) | 平均、用户定义、随机。中间项蓝字，左侧打勾。 | tool-symbol-sprayer-menus-symbol3-method.png | `ai:tool/Adobe Symbol Sprayer Tool`、`ai:tool/Adobe Symbol Scruncher Tool` |
| AI-SYMMETHOD-003 | 符号紧缩器页 | 点第 4 格 (212, 187.33) | 符号缩放器高亮。方法可用，显示用户定义。 | tool-symbol-sprayer-menus-symbol4.png | `ai:tool/Adobe Symbol Sprayer Tool`、`ai:tool/Adobe Symbol Sizer Tool` |
| AI-SYMMETHOD-004 | 符号缩放器页 | 点方法 (200.67, 92.67) | 平均、用户定义、随机。中间项蓝字，左侧打勾。 | tool-symbol-sprayer-menus-symbol4-method.png | `ai:tool/Adobe Symbol Sprayer Tool`、`ai:tool/Adobe Symbol Sizer Tool` |
| AI-SYMMETHOD-005 | 符号缩放器页 | 点第 5 格 (241.33, 187.33) | 符号旋转器高亮。方法可用，显示用户定义。 | tool-symbol-sprayer-menus-symbol5.png | `ai:tool/Adobe Symbol Sprayer Tool`、`ai:tool/Adobe Symbol Spinner Tool` |
| AI-SYMMETHOD-006 | 符号旋转器页 | 点方法 (200.67, 92.67) | 平均、用户定义、随机。中间项蓝字，左侧打勾。 | tool-symbol-sprayer-menus-symbol5-method.png | `ai:tool/Adobe Symbol Sprayer Tool`、`ai:tool/Adobe Symbol Spinner Tool` |
| AI-SYMMETHOD-007 | 符号旋转器页 | 点第 6 格 (270.67, 187.33) | 符号着色器高亮。方法可用，显示用户定义。 | tool-symbol-sprayer-menus-symbol6.png | `ai:tool/Adobe Symbol Sprayer Tool`、`ai:tool/Adobe Symbol Stainer Tool` |
| AI-SYMMETHOD-008 | 符号着色器页 | 点方法 (200.67, 92.67) | 平均、用户定义、随机。中间项蓝字，左侧打勾。 | tool-symbol-sprayer-menus-symbol6-method.png | `ai:tool/Adobe Symbol Sprayer Tool`、`ai:tool/Adobe Symbol Stainer Tool` |
| AI-SYMMETHOD-009 | 符号着色器页 | 点第 7 格 (299.33, 187.33) | 符号滤色器高亮。方法可用，显示用户定义。 | tool-symbol-sprayer-menus-symbol7.png | `ai:tool/Adobe Symbol Sprayer Tool`、`ai:tool/Adobe Symbol Screener Tool` |
| AI-SYMMETHOD-010 | 符号滤色器页 | 点方法 (200.67, 92.67) | 平均、用户定义、随机。中间项蓝字，左侧打勾。 | tool-symbol-sprayer-menus-symbol7-method.png | `ai:tool/Adobe Symbol Sprayer Tool`、`ai:tool/Adobe Symbol Screener Tool` |
| AI-SYMMETHOD-011 | 符号滤色器页 | 点第 8 格 (328, 187.33) | 符号样式器高亮。方法可用，显示用户定义。 | tool-symbol-sprayer-menus-symbol8.png | `ai:tool/Adobe Symbol Sprayer Tool`、`ai:tool/Adobe Symbol Styler Tool` |
| AI-SYMMETHOD-012 | 符号样式器页 | 点方法 (200.67, 92.67) | 平均、用户定义、随机。中间项蓝字，左侧打勾。 | tool-symbol-sprayer-menus-symbol8-method.png | `ai:tool/Adobe Symbol Sprayer Tool`、`ai:tool/Adobe Symbol Styler Tool` |
| AI-SYMMETHOD-013 | 符号样式器页 | 点第一格 (125.33, 187.33) | 喷枪页重新高亮。方法灰显，下半部六项恢复显示。 | tool-symbol-sprayer-menus-returned.png | `ai:tool/Adobe Symbol Sprayer Tool` |

- 全部六个方法 / Method 菜单都在 (120.67, 104) 展开，外框 90.67 × 66.67。三个选项按顺序为平均 / Average、用户定义 / User Defined、随机 / Random，步距 22。逐张比较，弹出区像素相同。
- 切页期间直径 200 pt、强度 8、符号组密度 5 都没有变化。上方方法菜单有三项，喷枪页下方六个属性菜单只有两项。回到喷枪页后用 Esc 关闭。
