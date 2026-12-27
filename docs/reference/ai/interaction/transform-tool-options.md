# 选择与变换工具的双击窗口（Transform Tools）

Illustrator 2026 30.1.0（136R） · Windows 11 专业版 26200 x64 · 简体中文 · 3840 × 2160，150% · 2026-12-27

另有 5 条补充操作。双击 8 条，数值试验 22 条，均为实测。测量了选中矩形时的初值和失焦限制。未提交变换。未测图案填色、旋转中心和复制后的撤销。

- 实机在单画板 RGB 文档中双击。高级工具栏双列停靠在左边。先切到目标工具，确认高亮，再在同一按钮连续单击两次，间隔约 70 ms。模态选项用 Esc 退出。
- 以下位置和大小都是系统显示缩放 100% 的 px，用 150% 实测值除以 1.5。双击点相对应用窗口左上角。对话框内部坐标相对系统窗口外接框，含透明边缘。画布显示 47.06%，只影响画布。
- 记录的是这次打开时的初值，保留本机原有设置。参数均未提交。清单提供工具 ID 和槽位，开窗结果来自实机。

[逐条数据](transform-tool-options.json) 中的坐标按左、上、宽、高排列。

## 工具栏双击结果

| 编号 | 工具 | 起始选择 | 双击位置 | 结果 | 清单 ID |
|---|---|---|---|---|---|
| AI-DBL-001 | 选择 | 选中矩形 A | 25.33, 78.67 | 移动。 | `ai:tool/Adobe Select Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-DBL-002 | 直接选择 | 选中矩形 A | 55.33, 78.67 | 移动。 | `ai:tool/Adobe Direct Select Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-DBL-003 | 编组选择 | 选中矩形 A | 55.33, 78.67 | 移动。 | `ai:tool/Adobe Direct Object Select Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-DBL-040 | 旋转 | 选中矩形 A | 25.33, 222.67 | 旋转。 | `ai:tool/Adobe Rotate Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-DBL-041 | 镜像 | 选中矩形 A | 25.33, 222.67 | 镜像。 | `ai:tool/Adobe Reflect Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-DBL-042 | 比例缩放 | 选中矩形 A | 55.33, 222.67 | 比例缩放。 | `ai:tool/Adobe Scale Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-DBL-043 | 倾斜 | 选中矩形 A | 55.33, 222.67 | 倾斜。 | `ai:tool/Adobe Shear Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-DBL-044 | 整形 | 选中矩形 A | 55.33, 222.67 | 没看到新窗口。 | `ai:tool/Adobe Reshape Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |

## 复测条件

用无描边的 160 × 100 pt 填色矩形 A，画板左上角为原点，矩形左上 (180,140) pt。选择类三项的无选区对照见[双击索引](tool-double-click.md)末三行。整形没看到新窗。

窗口标题条高约 30，#F3F3F3 底，正文 #323232，编辑区 #262626。文字可见高度约 12。底部先预览，再一排复制、确定、取消。预览勾选，方框左 23.33，边长约 12。三个按钮左约 22、129.33、226，宽约 92，高 26，确定边框较粗。选项中的变换对象勾选、变换图案未勾，两项均灰。

## 移动（Move）

选择、直接选择、编组选择打开的是同一个移动窗口。位置组约 (22.67,59.33,295.33,173.33)。水平、垂直、距离三框 x≈91.33，宽约 96.67、高 21.33，顶 77.33、108、151.33，初值都为 0 pt。首行文字全选。分隔线 y≈140.67。角度盘 (92,182.67,34,34)，右边 0°。

开预览，水平框输入 99999 后 Tab，框中变为 16383 pt。再输入 −99999 并按 Tab，出现绘图区域不足的警告。关闭警告后对话框仍在，水平为 −16383 pt，垂直为 0 pt，距离 12219 pt，角度 180°。本机截图 tool-select-range0min.png。

取消勾选预览再测。水平、垂直失焦限在 ±16383 pt，距离在 ±12219 pt，角度在 ±360°。测试每行后先把这一行写回 0，再换下一行。末次水平垂直都回到 0 pt 时角度显示 −90°。恢复预览勾选并 Esc，核对 A 的几何边界没变。

## 旋转与镜像（Rotate / Reflect）

旋转只有角度盘和单个 0° 框。圆盘约 (92,77.33,34,34)，右侧文字已全选。盘下两项变换目标 y≈130，预览中心 y≈171。

镜像的轴组有水平、垂直、角度三个单选，中心 x≈39.33、y≈85.33、113.33、150.67。垂直选中，角度 90°，圆盘左 110、顶 133.33。旋转和镜像的角度框实测都可到 ±360°。

## 比例缩放与倾斜（Scale / Shear）

比例缩放初始等比，100% 全选。不等比未选，下方水平、垂直各 100%。单选中心 x≈39.33、y≈87.33、115.33。输入框左 109.33，宽约 64.67。缩放圆角、比例缩放描边和效果两框左 33.33、顶约 241.33、266，均未勾。

三个百分比字段都能收回到 ±20000%。把等比改到 −20000% 后，点入水平时也读到 −20000%。表内按键前的数值按测试顺序读取。

倾斜最上方为倾斜角度，0° 全选，圆盘 (108,52.67,34,34)。轴组在下方，有水平、垂直、角度三项，中心约 x=39.33、y=135.33、160.67、195.33。水平选中，轴角度显示 0°。倾斜角和轴角两个框失焦后均限在 ±360°。

系统窗口样式中，选择、旋转、镜像、比例缩放、倾斜对应的对话框都没有尺寸调整边框和最小化、最大化按钮。

## 数值框越界试验

每行都在上方对应的选项窗内。点入字段，Ctrl+A 后输入指定数字，不手写单位，按 Tab 移开焦点，读取框内文字。最后用 Esc 离开对话框。实测的是失焦结果。没有测试点击确定后的二次校验，越界值回落也不能证明小数精度。

| 编号 | 工具 | 按键前 | 输入 | Tab 后 | 清单 ID |
|---|---|---|---|---|---|
| AI-TRANSFORMFIELDS-001 | 选择 | 关闭预览，水平 为 -16383 pt | 99999 | 16383 pt | `ai:tool/Adobe Select Tool` |
| AI-TRANSFORMFIELDS-002 | 选择 | 关闭预览，水平 为 16383 pt | -99999 | -16383 pt | `ai:tool/Adobe Select Tool` |
| AI-TRANSFORMFIELDS-003 | 选择 | 关闭预览，垂直 为 0 pt | 99999 | 16383 pt | `ai:tool/Adobe Select Tool` |
| AI-TRANSFORMFIELDS-004 | 选择 | 关闭预览，垂直 为 16383 pt | -99999 | -16383 pt | `ai:tool/Adobe Select Tool` |
| AI-TRANSFORMFIELDS-005 | 选择 | 关闭预览，距离 为 0 pt | 99999 | 12219 pt | `ai:tool/Adobe Select Tool` |
| AI-TRANSFORMFIELDS-006 | 选择 | 关闭预览，距离 为 12219 pt | -99999 | -12219 pt | `ai:tool/Adobe Select Tool` |
| AI-TRANSFORMFIELDS-007 | 选择 | 关闭预览，角度 为 0° | 99999 | 360° | `ai:tool/Adobe Select Tool` |
| AI-TRANSFORMFIELDS-008 | 选择 | 关闭预览，角度 为 360° | -99999 | -360° | `ai:tool/Adobe Select Tool` |
| AI-TRANSFORMFIELDS-009 | 旋转 | 角度 为 0° | 99999 | 360° | `ai:tool/Adobe Rotate Tool` |
| AI-TRANSFORMFIELDS-010 | 旋转 | 角度 为 360° | -99999 | -360° | `ai:tool/Adobe Rotate Tool` |
| AI-TRANSFORMFIELDS-011 | 镜像 | 角度 为 90° | 99999 | 360° | `ai:tool/Adobe Reflect Tool` |
| AI-TRANSFORMFIELDS-012 | 镜像 | 角度 为 360° | -99999 | -360° | `ai:tool/Adobe Reflect Tool` |
| AI-TRANSFORMFIELDS-013 | 比例缩放 | 等比 为 100% | 99999 | 20000% | `ai:tool/Adobe Scale Tool` |
| AI-TRANSFORMFIELDS-014 | 比例缩放 | 等比 为 20000% | -99999 | -20000% | `ai:tool/Adobe Scale Tool` |
| AI-TRANSFORMFIELDS-015 | 比例缩放 | 水平 为 -20000% | 99999 | 20000% | `ai:tool/Adobe Scale Tool` |
| AI-TRANSFORMFIELDS-016 | 比例缩放 | 水平 为 20000% | -99999 | -20000% | `ai:tool/Adobe Scale Tool` |
| AI-TRANSFORMFIELDS-017 | 比例缩放 | 垂直 为 -20000% | 99999 | 20000% | `ai:tool/Adobe Scale Tool` |
| AI-TRANSFORMFIELDS-018 | 比例缩放 | 垂直 为 20000% | -99999 | -20000% | `ai:tool/Adobe Scale Tool` |
| AI-TRANSFORMFIELDS-019 | 倾斜 | 倾斜角度 为 0° | 99999 | 360° | `ai:tool/Adobe Shear Tool` |
| AI-TRANSFORMFIELDS-020 | 倾斜 | 倾斜角度 为 360° | -99999 | -360° | `ai:tool/Adobe Shear Tool` |
| AI-TRANSFORMFIELDS-021 | 倾斜 | 轴角度 为 0° | 99999 | 360° | `ai:tool/Adobe Shear Tool` |
| AI-TRANSFORMFIELDS-022 | 倾斜 | 轴角度 为 360° | -99999 | -360° | `ai:tool/Adobe Shear Tool` |

## 本机截图和文本框

截图名与双击工具对应，不随文档发布。下列矩形只含原生文本编辑区，不含包围它的框线、单位标签或下拉按钮。没有读到原生框的位置用横线表示。

| 入口 | 截图名 | 宽 × 高 | 原生字号高度 | 文本编辑区 |
|---|---|---|---|---|
| 选择 | tool-select.png | 340.67 × 418.67 | 13.33 | (94.67, 79.33, 90.67, 15.33)、(94.67, 110, 90.67, 16)、(94.67, 153.33, 90.67, 15.33)、(135.33, 192, 52, 16) |
| 直接选择 | tool-direct-select.png | 340.67 × 418.67 | 13.33 | (94.67, 79.33, 90.67, 15.33)、(94.67, 110, 90.67, 16)、(94.67, 153.33, 90.67, 15.33)、(135.33, 192, 52, 16) |
| 编组选择 | tool-direct-object-select.png | 340.67 × 418.67 | 13.33 | (94.67, 79.33, 90.67, 15.33)、(94.67, 110, 90.67, 16)、(94.67, 153.33, 90.67, 15.33)、(135.33, 192, 52, 16) |
| 旋转 | tool-rotate.png | 340.67 × 264.67 | 13.33 | (135.33, 87.33, 52, 15.33) |
| 镜像 | tool-reflect.png | 340.67 × 369.33 | 13.33 | (153.33, 143.33, 52, 15.33) |
| 比例缩放 | tool-scale.png | 340.67 × 435.33 | 13.33 | (112.67, 79.33, 58.67, 15.33)、(112.67, 135.33, 58.67, 15.33)、(112.67, 166, 58.67, 16) |
| 倾斜 | tool-shear.png | 340.67 × 414.67 | 13.33 | (151.33, 62, 52, 16)、(153.33, 188, 52, 16) |

## 补充操作

| 编号 | 开始 | 操作 | 结果 | 清单 ID |
|---|---|---|---|---|
| AI-MOVEWARN-001 | 选中 A。双击选择工具，预览勾选。 | 在水平框中全选，输入 99999，按 Tab。 | 显示 16383 pt。 | `ai:tool/Adobe Select Tool` |
| AI-MOVEWARN-002 | 同一窗口，预览勾选。 | 再次全选水平值，输入 −99999，按 Tab。 | 警告提示对象将越出绘图区域。关掉警告后水平 −16383 pt、垂直 0 pt、距离 12219 pt、角度 180°。 | `ai:tool/Adobe Select Tool` |
| AI-MOVEWARN-003 | 仍在移动窗。 | 点预览方框取消勾选。 | 保持当前字段值，后续按表中数值试验执行。 | `ai:tool/Adobe Select Tool` |
| AI-MOVEWARN-004 | 数值试验后水平仍显示 −12219 pt。 | 将水平改回 0，按 Tab。 | 水平、垂直、距离均为 0 pt，角度 −90°。 | `ai:tool/Adobe Select Tool` |
| AI-MOVEWARN-005 | 三项长度都是 0 pt。 | 勾回预览，按 Esc。 | 对话框关闭，A 的左、上、宽、高仍为 180、140、160、100 pt。 | `ai:tool/Adobe Select Tool` |
