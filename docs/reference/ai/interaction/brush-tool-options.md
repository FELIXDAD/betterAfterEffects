# 画笔、斑点画笔、铅笔、平滑、橡皮擦的双击选项

Illustrator 2026 30.1.0（136R） · Windows 11 专业版 26200 x64 · 简体中文 · 3840 × 2160，150% · 2026-12-27

双击入口 5 条，八条滑条已测两端。新增 18 条输入记录。本轮补 6 条。另有 44 条随机模式和输入联动记录。未连接压感笔测试，也没有读出保真度的内部值。

- 实机在单画板 RGB 文档中双击。高级工具栏双列停靠在左边。先切到目标工具，确认高亮，再在同一按钮连续单击两次，间隔约 70 ms。模态选项用 Esc 退出。
- 以下位置和大小都是系统显示缩放 100% 的 px，用 150% 实测值除以 1.5。双击点相对应用窗口左上角。对话框内部坐标相对系统窗口外接框，含透明边缘。画布显示 47.06%，只影响画布。
- 记录的是这次打开时的初值，保留本机原有设置。工具关闭后没有提交参数。清单提供工具 ID 和槽位，开窗结果来自实机。

[逐条数据](brush-tool-options.json) 中的坐标按左、上、宽、高排列。

## 工具栏双击结果

| 编号 | 工具 | 起始选择 | 双击位置 | 结果 | 清单 ID |
|---|---|---|---|---|---|
| AI-DBL-030 | 画笔 | 未选对象 | 55.33, 174.67 | 画笔工具选项。保真度在中间。范围 12 px。 | `ai:tool/Adobe Brush Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-DBL-031 | 斑点画笔 | 未选对象 | 55.33, 174.67 | 斑点画笔工具选项。大小 10 pt，角度 0°，圆度 100%。 | `ai:tool/Adobe Blob Brush Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-DBL-033 | 铅笔 | 未选对象 | 25.33, 198.67 | 铅笔工具选项。闭合距离 15 px，编辑范围 6 px。 | `ai:tool/Adobe Freehand Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-DBL-034 | 平滑 | 未选对象 | 25.33, 198.67 | 平滑工具选项。只有保真度滑条和底部按钮。 | `ai:tool/Adobe Freehand Smooth Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-DBL-037 | 橡皮擦 | 未选对象 | 55.33, 198.67 | 橡皮擦工具选项。角度 0°，圆度 100%，大小 10 pt。 | `ai:tool/Adobe Eraser Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |

## 滑条两端

在选项窗内按住滑条，先拖过左端，再拖过右端。保持按下时分别读取文本框。用 Esc 关闭窗口。此处为滑条端点。手输后按 Tab 的结果见末节，按确定时的校验未测。

| 工具 | 控件 | 初值 | 左端 | 右端 |
|---|---|---|---|---|
| 画笔 | 范围 | 12 px | 2 px | 20 px |
| 斑点画笔 | 大小 | 10 pt | 1 pt | 1296 pt |
| 斑点画笔 | 角度 | 0° | -180° | 180° |
| 斑点画笔 | 圆度 | 100% | 0% | 100% |
| 铅笔 | 范围 | 6 px | 0 px | 20 px |
| 橡皮擦 | 角度 | 0° | -180° | 180° |
| 橡皮擦 | 圆度 | 100% | 0% | 100% |
| 橡皮擦 | 大小 | 10 pt | 0 pt | 1296 pt |

## 画笔、铅笔、平滑

三个窗口的保真度滑条左边为精确，右边为平滑。滑条有五个标记，初始圆点停在正中央，界面没显示数字。标签可见字高约 12。控件矩形以下均为左、上、宽、高。方框的位置只计勾选块，跟随文字在右侧。

| 对话框 | 控件 | 位置和尺寸 (px) | 初值 |
|---|---|---|---|
| 画笔 | 保真度 | 33.33, 78, 290, 12 | 中间 |
| 画笔 | 填充新画笔描边 | 33.33, 157.33, 12, 12 | 关 |
| 画笔 | 保持选定 | 33.33, 182, 12, 12 | 关 |
| 画笔 | 编辑所选路径 | 33.33, 207.33, 12, 12 | 开 |
| 画笔 | 范围滑条、输入框 | 92, 234.67, 148, 12 和 246, 230.67, 51.33, 20.67 | 12 px |
| 铅笔 | 保真度 | 33.33, 78, 307.33, 12 | 中间 |
| 铅笔 | 填充新铅笔描边 | 33.33, 157.33, 12, 12 | 关 |
| 铅笔 | 保持选定 | 33.33, 182, 12, 12 | 开 |
| 铅笔 | Alt 键切换到平滑工具 | 33.33, 207.33, 12, 12 | 关 |
| 铅笔 | 终点靠近时闭合路径 | 33.33, 235.33, 12, 12 | 开，右侧输入框 15 px |
| 铅笔 | 编辑所选路径 | 33.33, 262.67, 12, 12 | 开 |
| 铅笔 | 范围滑条、输入框 | 92, 291.33, 148, 12 和 259.33, 287.33, 44.67, 20.67 | 6 px |
| 铅笔 | 实时预览 | 33.33, 319.33, 12, 12 | 开，后面有信息按钮 |
| 铅笔 | 实时调整曲线 | 53.33, 345.33, 12, 12 | 关，比上一行缩进 20 |
| 平滑 | 保真度 | 33.33, 78, 269.33, 12 | 中间 |

画笔、铅笔、平滑的按钮行上沿依次为 288、396、138。重置都在 x = 22，确定依次在 x = 145.33、162、124，取消在 x = 242、259.33、221.33。按钮约 92 × 26，确定描边较粗。

## 斑点画笔和橡皮擦

斑点画笔上方有两个未选的复选框。保持选定、仅与选区合并的左边界都在 23.33，上沿各为 53.33、78，大小 12 × 12。保真度滑条从 x = 33.33 到 497.33，中心 y = 146，停在中间。橡皮擦没有这一段。

| 对话框 | 控件 | 位置和尺寸 (px) |
|---|---|---|
| 斑点画笔 | 左侧笔形预览、右侧三点预览 | 124.67, 241.33, 71.33, 72 和 206, 241.33, 200, 72 |
| 橡皮擦 | 左侧笔形预览、右侧三点预览 | 114.67, 68, 71.33, 72 和 196.67, 68, 200, 72 |
| 斑点画笔 | 大小、角度、圆度三行中心 y | 333、364、395 |
| 橡皮擦 | 角度、圆度、大小三行中心 y | 172、215.33、258 |
| 斑点画笔 | 从左到右滑条、值、控制方式、变量的 x | 92、221.33、276.67、422 |
| 橡皮擦 | 从左到右滑条、值、控制方式、变化的 x | 82、211.33、266.67、412 |

两窗的三行都有约 123.33 × 12 的滑条、45 × 20 的值框、76.67 × 21 的下拉和 76.67 × 21 的灰显框。控制方式都是固定。大小、角度、圆度的变化初值分别为 0 pt、0°、0%。斑点画笔底下只有确定、取消，左上角各为 (319.33,443.33)、(416,443.33)。橡皮擦另有重置，三个按钮左上角依次为 (22,290.67)、(299.33,290.67)、(396,290.67)。

窗口内容底色 #323232，数值框 #262626。预览底色 #FFFFFF，轮廓和中央点 #000000，两侧点为浅灰。分组边线约 1 px。

## 本机截图和文本框

截图名与双击工具对应，不随文档发布。下列矩形只含原生文本编辑区，不含包围它的框线、单位标签或下拉按钮。没有读到原生框的位置用横线表示。

| 入口 | 截图名 | 宽 × 高 | 原生字号高度 | 文本编辑区 |
|---|---|---|---|---|
| 画笔 | tool-brush.png | 356.67 × 351.33 | 13.33 | (249.33, 233.33, 44.67, 15.33) |
| 斑点画笔 | tool-blob-brush.png | 530.67 × 506.67 | 13.33 | (224.67, 325.33, 38.67, 15.33)、(424.67, 325.33, 52.67, 15.33)、(224.67, 356, 38.67, 16)、(424.67, 356, 52.67, 16)、(224.67, 387.33, 38.67, 15.33)、(424.67, 387.33, 52.67, 15.33) |
| 铅笔 | tool-freehand.png | 374 × 459.33 | 13.33 | (262.67, 233.33, 38.67, 15.33)、(262.67, 289.33, 38.67, 15.33) |
| 平滑 | tool-freehand-smooth.png | 336 × 201.33 | — | — |
| 橡皮擦 | tool-eraser.png | 510.67 × 354.67 | 13.33 | (214.67, 164, 38.67, 16)、(414.67, 164, 52.67, 16)、(214.67, 207.33, 38.67, 15.33)、(414.67, 207.33, 52.67, 15.33)、(214.67, 250, 38.67, 16)、(414.67, 250, 52.67, 16) |

## 键入越界值后按 Tab

本组另用单列高级工具栏。画布 47.06%，未选图稿。切到目标工具后双击同一按钮。下表双击点相对主窗，字段点击点相对选项窗左上角。两者均为系统 100% 的 px，由 150% 实测值除以 1.5。英文为对照译名。

依次点入各框，核对文本框焦点，按 Ctrl+A 后输入，不带单位。失焦前读回键入的全部字符，再按 Tab 读回显示值。各框先试正数，再试负数。未弹出提示。最后按 Esc 取消整个窗口。结果适用于本次失焦，不推断提交后精度。

画笔范围下限为 2 px。铅笔的闭合距离和编辑范围下限都是 0 px，三框上限同为 20 px。斑点画笔大小下限 1 pt，橡皮擦最小显示 0 pt。两窗角度都回到 ±180°，圆度均在 0% 至 100% 内。八项可拖数值的失焦结果和原滑条端点一致。

| 工具 | 双击点 | 打开时截图 | 最后一次 Tab 后截图 |
|---|---|---|---|
| 画笔 | 24, 328 | tool-brush-input.png | tool-brush-input-after.png |
| 斑点画笔 | 24, 328 | tool-blob-brush-input.png | tool-blob-brush-input-after.png |
| 铅笔 | 24, 352 | tool-freehand-input.png | tool-freehand-input-after.png |
| 橡皮擦 | 24, 376 | tool-eraser-input.png | tool-eraser-input-after.png |

| 工具 | 字段 | 点击点 | 打开时 | 输入 99999 后 | 输入 −99999 后 |
|---|---|---|---|---|---|
| 画笔 | 范围 / Within | 271.33, 240.67 | 12 px | 20 px | 2 px |
| 斑点画笔 | 大小 / Size | 244, 332.67 | 10 pt | 1296 pt | 1 pt |
| 斑点画笔 | 角度 / Angle | 244, 364 | 0° | 180° | -180° |
| 斑点画笔 | 圆度 / Roundness | 244, 394.67 | 100% | 100% | 0% |
| 铅笔 | 闭合距离 / Close paths within | 282, 240.67 | 15 px | 20 px | 0 px |
| 铅笔 | 范围 / Within | 282, 296.67 | 6 px | 20 px | 0 px |
| 橡皮擦 | 角度 / Angle | 234, 172 | 0° | 180° | -180° |
| 橡皮擦 | 圆度 / Roundness | 234, 214.67 | 100% | 100% | 0% |
| 橡皮擦 | 大小 / Size | 234, 258 | 10 pt | 1296 pt | 0 pt |

| 编号 | 工具 | 按键前 | 操作 | 结果 | 清单 ID |
|---|---|---|---|---|---|
| AI-BRUSHINPUT-001 | 画笔 | 范围 12 px | 全选，输入 99999，按 Tab | 20 px | `ai:tool/Adobe Brush Tool` |
| AI-BRUSHINPUT-002 | 画笔 | 范围 20 px | 全选，输入 -99999，按 Tab | 2 px | `ai:tool/Adobe Brush Tool` |
| AI-BRUSHINPUT-003 | 斑点画笔 | 大小 10 pt | 全选，输入 99999，按 Tab | 1296 pt | `ai:tool/Adobe Blob Brush Tool` |
| AI-BRUSHINPUT-004 | 斑点画笔 | 大小 1296 pt | 全选，输入 -99999，按 Tab | 1 pt | `ai:tool/Adobe Blob Brush Tool` |
| AI-BRUSHINPUT-005 | 斑点画笔 | 角度 0° | 全选，输入 99999，按 Tab | 180° | `ai:tool/Adobe Blob Brush Tool` |
| AI-BRUSHINPUT-006 | 斑点画笔 | 角度 180° | 全选，输入 -99999，按 Tab | -180° | `ai:tool/Adobe Blob Brush Tool` |
| AI-BRUSHINPUT-007 | 斑点画笔 | 圆度 100% | 全选，输入 99999，按 Tab | 100% | `ai:tool/Adobe Blob Brush Tool` |
| AI-BRUSHINPUT-008 | 斑点画笔 | 圆度 100% | 全选，输入 -99999，按 Tab | 0% | `ai:tool/Adobe Blob Brush Tool` |
| AI-BRUSHINPUT-009 | 铅笔 | 闭合距离 15 px | 全选，输入 99999，按 Tab | 20 px | `ai:tool/Adobe Freehand Tool` |
| AI-BRUSHINPUT-010 | 铅笔 | 闭合距离 20 px | 全选，输入 -99999，按 Tab | 0 px | `ai:tool/Adobe Freehand Tool` |
| AI-BRUSHINPUT-011 | 铅笔 | 范围 6 px | 全选，输入 99999，按 Tab | 20 px | `ai:tool/Adobe Freehand Tool` |
| AI-BRUSHINPUT-012 | 铅笔 | 范围 20 px | 全选，输入 -99999，按 Tab | 0 px | `ai:tool/Adobe Freehand Tool` |
| AI-BRUSHINPUT-013 | 橡皮擦 | 角度 0° | 全选，输入 99999，按 Tab | 180° | `ai:tool/Adobe Eraser Tool` |
| AI-BRUSHINPUT-014 | 橡皮擦 | 角度 180° | 全选，输入 -99999，按 Tab | -180° | `ai:tool/Adobe Eraser Tool` |
| AI-BRUSHINPUT-015 | 橡皮擦 | 圆度 100% | 全选，输入 99999，按 Tab | 100% | `ai:tool/Adobe Eraser Tool` |
| AI-BRUSHINPUT-016 | 橡皮擦 | 圆度 100% | 全选，输入 -99999，按 Tab | 0% | `ai:tool/Adobe Eraser Tool` |
| AI-BRUSHINPUT-017 | 橡皮擦 | 大小 10 pt | 全选，输入 99999，按 Tab | 1296 pt | `ai:tool/Adobe Eraser Tool` |
| AI-BRUSHINPUT-018 | 橡皮擦 | 大小 1296 pt | 全选，输入 -99999，按 Tab | 0 pt | `ai:tool/Adobe Eraser Tool` |

## 下拉菜单实测

单画板 RGB，未选图稿，画布显示 47.06%。切到目标工具，再双击当前按钮。工具栏点击点从应用窗口左上量。弹出位置及打开下拉的点从对话框左上量，分隔线相对下拉菜单。系统 150% 除以 1.5 后均为 100% 的 px。每次看完一项按 Esc 收起，退出对话框也用 Esc。

| 编号 | 工具 | 起始状态 | 操作 | 结果 | 清单 ID |
|---|---|---|---|---|---|
| AI-BRUSHMENU-001 | 斑点画笔 | 打开斑点画笔工具选项 | 点大小下拉 (343.33, 333.33) | 7 项。固定 打勾。灰显 5 项。 | `ai:tool/Adobe Blob Brush Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-BRUSHMENU-002 | 斑点画笔 | 打开斑点画笔工具选项 | 点角度下拉 (343.33, 364) | 7 项。固定 打勾。灰显 5 项。 | `ai:tool/Adobe Blob Brush Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-BRUSHMENU-003 | 斑点画笔 | 打开斑点画笔工具选项 | 点圆度下拉 (343.33, 395.33) | 7 项。固定 打勾。灰显 5 项。 | `ai:tool/Adobe Blob Brush Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-BRUSHMENU-004 | 橡皮擦 | 打开橡皮擦工具选项 | 点角度下拉 (333.33, 171.33) | 7 项。固定 打勾。灰显 5 项。 | `ai:tool/Adobe Eraser Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-BRUSHMENU-005 | 橡皮擦 | 打开橡皮擦工具选项 | 点圆度下拉 (333.33, 216) | 7 项。固定 打勾。灰显 5 项。 | `ai:tool/Adobe Eraser Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-BRUSHMENU-006 | 橡皮擦 | 打开橡皮擦工具选项 | 点大小下拉 (333.33, 259.33) | 7 项。固定 打勾。灰显 5 项。 | `ai:tool/Adobe Eraser Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |

菜单项按画面顺序列出。英文为对照译名。JSON 另列各项文字相对菜单左上角的可见范围。

### 斑点画笔工具

单列高级工具栏双击点 (24, 328)。窗口见 tool-blob-brush-menus.png。

**大小 / Size**

tool-blob-brush-menus-size.png。起点 (276.67, 344)，宽高 78 × 154.67。固定 / Fixed（勾选）、随机 / Random、压力 / Pressure（灰）、光笔轮 / Stylus Wheel（灰）、倾斜 / Tilt（灰）、方位 / Bearing（灰）、旋转 / Rotation（灰）。

**角度 / Angle**

tool-blob-brush-menus-angle.png。起点 (276.67, 375.33)，宽高 78 × 154。固定 / Fixed（勾选）、随机 / Random、压力 / Pressure（灰）、光笔轮 / Stylus Wheel（灰）、倾斜 / Tilt（灰）、方位 / Bearing（灰）、旋转 / Rotation（灰）。

**圆度 / Roundness**

tool-blob-brush-menus-roundness.png。起点 (276.67, 406)，宽高 78 × 154.67。固定 / Fixed（勾选）、随机 / Random、压力 / Pressure（灰）、光笔轮 / Stylus Wheel（灰）、倾斜 / Tilt（灰）、方位 / Bearing（灰）、旋转 / Rotation（灰）。

### 橡皮擦工具

单列高级工具栏双击点 (24, 376)。窗口见 tool-eraser-menus.png。

**角度 / Angle**

tool-eraser-menus-angle.png。起点 (266.67, 183.33)，宽高 78 × 154。固定 / Fixed（勾选）、随机 / Random、压力 / Pressure（灰）、光笔轮 / Stylus Wheel（灰）、倾斜 / Tilt（灰）、方位 / Bearing（灰）、旋转 / Rotation（灰）。

**圆度 / Roundness**

tool-eraser-menus-roundness.png。起点 (266.67, 226)，宽高 78 × 154.67。固定 / Fixed（勾选）、随机 / Random、压力 / Pressure（灰）、光笔轮 / Stylus Wheel（灰）、倾斜 / Tilt（灰）、方位 / Bearing（灰）、旋转 / Rotation（灰）。

**大小 / Size**

tool-eraser-menus-size.png。起点 (266.67, 269.33)，宽高 78 × 154。固定 / Fixed（勾选）、随机 / Random、压力 / Pressure（灰）、光笔轮 / Stylus Wheel（灰）、倾斜 / Tilt（灰）、方位 / Bearing（灰）、旋转 / Rotation（灰）。

- 斑点画笔右列标题为变量 / Variation，橡皮擦为变化 / Variation。每列下拉菜单都有七项，每行步距 22。蓝字项最亮像素 #46A0F5，普通字 #CDCDCD，灰显字 #525252。压感相关选项的灰显状态只代表这台机器。
- 斑点画笔的固定和随机模式对照图为 tool-blob-brush-menus-random.png、tool-blob-brush-menus-maxima.png、tool-blob-brush-menus-fixed.png、tool-blob-brush-menus-upper.png、tool-blob-brush-menus-fixed-upper.png。
- 橡皮擦的固定和随机模式对照图为 tool-eraser-menus-random.png、tool-eraser-menus-maxima.png、tool-eraser-menus-fixed.png、tool-eraser-menus-upper.png、tool-eraser-menus-fixed-upper.png。

## 随机模式和主值联动

选项窗分别重新打开。点同一模式控件，再点第二行随机。以下坐标从选项窗左上量，单位仍是系统 100% 下的 px。选中输入框后按 Ctrl+A，键入表中数值，再按 Tab。每次换一组基准前先回到初始状态。斑点画笔的大小和角度初值试验后，另开一次窗口测圆度和其他基准。

| 编号 | 工具 | 起始状态 | 操作 | 结果 | 清单 ID |
|---|---|---|---|---|---|
| AI-BRUSHRANDOM-001 | 斑点画笔 | 大小 10 pt，模式固定 | 展开模式，点随机 (318.67, 376.67) | 大小变量亮起，显示 0 pt。 | `ai:tool/Adobe Blob Brush Tool` |
| AI-BRUSHRANDOM-002 | 斑点画笔 | 角度 0°，模式固定 | 展开模式，点随机 (318.67, 408) | 角度变量亮起，显示 0°。 | `ai:tool/Adobe Blob Brush Tool` |
| AI-BRUSHRANDOM-003 | 斑点画笔 | 圆度 100%，模式固定 | 展开模式，点随机 (318.67, 438.67) | 圆度变量仍为灰色，显示 0%。 | `ai:tool/Adobe Blob Brush Tool` |
| AI-BRUSHRANDOM-004 | 斑点画笔 | 第一组，大小 10 pt，变量 0 pt | 大小变量输入 99999，按 Tab | 大小变量 10 pt。 | `ai:tool/Adobe Blob Brush Tool` |
| AI-BRUSHRANDOM-005 | 斑点画笔 | 第一组，大小 10 pt，变量 10 pt | 大小变量输入 -99，按 Tab | 大小变量 0 pt。 | `ai:tool/Adobe Blob Brush Tool` |
| AI-BRUSHRANDOM-006 | 斑点画笔 | 第一组，角度 0°，变量 0° | 角度变量输入 99999，按 Tab | 角度变量 180°。 | `ai:tool/Adobe Blob Brush Tool` |
| AI-BRUSHRANDOM-007 | 斑点画笔 | 第一组，角度 0°，变量 180° | 角度变量输入 -99，按 Tab | 角度变量 0°。 | `ai:tool/Adobe Blob Brush Tool` |
| AI-BRUSHRANDOM-008 | 斑点画笔 | 第一组，圆度 100%，变量 0% | 圆度输入 50，按 Tab | 圆度 50%。变量可输入。 | `ai:tool/Adobe Blob Brush Tool` |
| AI-BRUSHRANDOM-009 | 斑点画笔 | 第一组，圆度 50%，变量 0% | 圆度变量输入 99999，按 Tab | 圆度变量 50%。 | `ai:tool/Adobe Blob Brush Tool` |
| AI-BRUSHRANDOM-010 | 斑点画笔 | 第一组，圆度 50%，变量 50% | 圆度变量输入 -99，按 Tab | 圆度变量 0%。 | `ai:tool/Adobe Blob Brush Tool` |
| AI-BRUSHRANDOM-011 | 斑点画笔 | 第一组，圆度 50%，变量 0% | 圆度输入 20，按 Tab | 圆度 20%。变量可输入。 | `ai:tool/Adobe Blob Brush Tool` |
| AI-BRUSHRANDOM-012 | 斑点画笔 | 第一组，圆度 20%，变量 0% | 圆度变量输入 99999，按 Tab | 圆度变量 20%。 | `ai:tool/Adobe Blob Brush Tool` |
| AI-BRUSHRANDOM-013 | 斑点画笔 | 第一组，大小 10 pt，变量 0 pt | 大小输入 34，按 Tab | 大小 34 pt。变量可输入。 | `ai:tool/Adobe Blob Brush Tool` |
| AI-BRUSHRANDOM-014 | 斑点画笔 | 第一组，大小 34 pt，变量 0 pt | 大小变量输入 99999，按 Tab | 大小变量 34 pt。 | `ai:tool/Adobe Blob Brush Tool` |
| AI-BRUSHRANDOM-015 | 斑点画笔 | 第一组，角度 0°，变量 0° | 角度输入 45，按 Tab | 角度 45°。变量可输入。 | `ai:tool/Adobe Blob Brush Tool` |
| AI-BRUSHRANDOM-016 | 斑点画笔 | 第一组，角度 45°，变量 0° | 角度变量输入 99999，按 Tab | 角度变量 180°。 | `ai:tool/Adobe Blob Brush Tool` |
| AI-BRUSHRANDOM-017 | 斑点画笔 | 第二组，圆度 100%，变量 0% | 圆度输入 80，按 Tab | 圆度 80%。变量可输入。 | `ai:tool/Adobe Blob Brush Tool` |
| AI-BRUSHRANDOM-018 | 斑点画笔 | 第二组，圆度 80%，变量 0% | 圆度变量输入 99999，按 Tab | 圆度变量 20%。 | `ai:tool/Adobe Blob Brush Tool` |
| AI-BRUSHRANDOM-019 | 斑点画笔 | 第二组，大小 10 pt，变量 0 pt | 大小输入 1200，按 Tab | 大小 1200 pt。变量可输入。 | `ai:tool/Adobe Blob Brush Tool` |
| AI-BRUSHRANDOM-020 | 斑点画笔 | 第二组，大小 1200 pt，变量 0 pt | 大小变量输入 99999，按 Tab | 大小变量 96 pt。 | `ai:tool/Adobe Blob Brush Tool` |
| AI-BRUSHRANDOM-021 | 斑点画笔 | 第二组，角度 0°，变量 0° | 角度输入 -175，按 Tab | 角度 -175°。变量可输入。 | `ai:tool/Adobe Blob Brush Tool` |
| AI-BRUSHRANDOM-022 | 斑点画笔 | 第二组，角度 -175°，变量 0° | 角度变量输入 99999，按 Tab | 角度变量 180°。 | `ai:tool/Adobe Blob Brush Tool` |
| AI-BRUSHRANDOM-023 | 橡皮擦 | 角度 0°，模式固定 | 展开模式，点随机 (308.67, 216) | 角度变化亮起，显示 0°。 | `ai:tool/Adobe Eraser Tool` |
| AI-BRUSHRANDOM-024 | 橡皮擦 | 圆度 100%，模式固定 | 展开模式，点随机 (308.67, 258.67) | 圆度变化仍为灰色，显示 0%。 | `ai:tool/Adobe Eraser Tool` |
| AI-BRUSHRANDOM-025 | 橡皮擦 | 大小 10 pt，模式固定 | 展开模式，点随机 (308.67, 302) | 大小变化亮起，显示 0 pt。 | `ai:tool/Adobe Eraser Tool` |
| AI-BRUSHRANDOM-026 | 橡皮擦 | 第一组，角度 0°，变化 0° | 角度变化输入 99999，按 Tab | 角度变化 180°。 | `ai:tool/Adobe Eraser Tool` |
| AI-BRUSHRANDOM-027 | 橡皮擦 | 第一组，角度 0°，变化 180° | 角度变化输入 -99，按 Tab | 角度变化 0°。 | `ai:tool/Adobe Eraser Tool` |
| AI-BRUSHRANDOM-028 | 橡皮擦 | 第一组，大小 10 pt，变化 0 pt | 大小变化输入 99999，按 Tab | 大小变化 10 pt。 | `ai:tool/Adobe Eraser Tool` |
| AI-BRUSHRANDOM-029 | 橡皮擦 | 第一组，大小 10 pt，变化 10 pt | 大小变化输入 -99，按 Tab | 大小变化 0 pt。 | `ai:tool/Adobe Eraser Tool` |
| AI-BRUSHRANDOM-030 | 橡皮擦 | 第一组，圆度 100%，变化 0% | 圆度输入 50，按 Tab | 圆度 50%。变化可输入。 | `ai:tool/Adobe Eraser Tool` |
| AI-BRUSHRANDOM-031 | 橡皮擦 | 第一组，圆度 50%，变化 0% | 圆度变化输入 99999，按 Tab | 圆度变化 50%。 | `ai:tool/Adobe Eraser Tool` |
| AI-BRUSHRANDOM-032 | 橡皮擦 | 第一组，圆度 50%，变化 50% | 圆度变化输入 -99，按 Tab | 圆度变化 0%。 | `ai:tool/Adobe Eraser Tool` |
| AI-BRUSHRANDOM-033 | 橡皮擦 | 第一组，圆度 50%，变化 0% | 圆度输入 20，按 Tab | 圆度 20%。变化可输入。 | `ai:tool/Adobe Eraser Tool` |
| AI-BRUSHRANDOM-034 | 橡皮擦 | 第一组，圆度 20%，变化 0% | 圆度变化输入 99999，按 Tab | 圆度变化 20%。 | `ai:tool/Adobe Eraser Tool` |
| AI-BRUSHRANDOM-035 | 橡皮擦 | 第一组，大小 10 pt，变化 0 pt | 大小输入 34，按 Tab | 大小 34 pt。变化可输入。 | `ai:tool/Adobe Eraser Tool` |
| AI-BRUSHRANDOM-036 | 橡皮擦 | 第一组，大小 34 pt，变化 0 pt | 大小变化输入 99999，按 Tab | 大小变化 34 pt。 | `ai:tool/Adobe Eraser Tool` |
| AI-BRUSHRANDOM-037 | 橡皮擦 | 第一组，角度 0°，变化 0° | 角度输入 45，按 Tab | 角度 45°。变化可输入。 | `ai:tool/Adobe Eraser Tool` |
| AI-BRUSHRANDOM-038 | 橡皮擦 | 第一组，角度 45°，变化 0° | 角度变化输入 99999，按 Tab | 角度变化 180°。 | `ai:tool/Adobe Eraser Tool` |
| AI-BRUSHRANDOM-039 | 橡皮擦 | 第二组，圆度 100%，变化 0% | 圆度输入 80，按 Tab | 圆度 80%。变化可输入。 | `ai:tool/Adobe Eraser Tool` |
| AI-BRUSHRANDOM-040 | 橡皮擦 | 第二组，圆度 80%，变化 0% | 圆度变化输入 99999，按 Tab | 圆度变化 20%。 | `ai:tool/Adobe Eraser Tool` |
| AI-BRUSHRANDOM-041 | 橡皮擦 | 第二组，大小 10 pt，变化 0 pt | 大小输入 1200，按 Tab | 大小 1200 pt。变化可输入。 | `ai:tool/Adobe Eraser Tool` |
| AI-BRUSHRANDOM-042 | 橡皮擦 | 第二组，大小 1200 pt，变化 0 pt | 大小变化输入 99999，按 Tab | 大小变化 96 pt。 | `ai:tool/Adobe Eraser Tool` |
| AI-BRUSHRANDOM-043 | 橡皮擦 | 第二组，角度 0°，变化 0° | 角度输入 -175，按 Tab | 角度 -175°。变化可输入。 | `ai:tool/Adobe Eraser Tool` |
| AI-BRUSHRANDOM-044 | 橡皮擦 | 第二组，角度 -175°，变化 0° | 角度变化输入 99999，按 Tab | 角度变化 180°。 | `ai:tool/Adobe Eraser Tool` |

- 两个窗口给出相同的测试结果。大小为 10、34、1200 pt 时，变量或变化最多显示 10、34、96 pt。圆度为 20%、50%、80% 时，最多显示 20%、50%、20%。圆度为 100% 时随机已选中，右框仍灰显为 0%。
- 角度为 0°、45°、−175° 时，输入大数都回到 180°。三个变化框可编辑时输入 −99，分别回到 0 pt、0% 和 0°。只列实测基准，其他基准没有逐个试。
- 两组完成后各将变化量设回零，主值设回 10 pt、0°、100%，再改回固定。复读初值一致，用 Esc 退出。
