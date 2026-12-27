# 变换（Transform）

Illustrator 2026 30.1.0（136R） · Windows 11 专业版 26200 x64 · 简体中文 · 3840 × 2160，150% · 2026-12-27

58 条实测。已测普通路径的单选、复选、描边边界、九点坐标和选中时菜单。补测了数值框、键盘及撤销。已测六种工具拖出形状后的属性。未测极大值、图案、剪切组和形状属性控件的全部联动。

实机截图量可见边界，原生编辑区按窗口矩形读数。坐标原点在浮窗左上，排除阴影。系统缩放从 150% 换算到 100%，所有尺寸、位置和拖量均为 px，按实测除以 1.5。画布缩放不参与换算。 [结构化数据](transform.json) 另列各状态的原生输入区、横边线和可见内容分组。

## 复测

| 编号 | 起始状态 | 操作 | 结果 | 清单 ID |
|---|---|---|---|---|
| AI-TRANSFORM-001 | 单画板 RGB，1200 × 720 pt。画布 47.06%，未选图稿。 | 显示「变换」面板 | 232 × 341.33。同组另有对齐、路径查找器。无对象时几何值变灰，底部两个复选框仍亮。 | `ai:panel/AdobeTransformObjects1`、`ai:menu/AdobeTransformObjects1` |
| AI-TRANSFORM-002 | 平常 | 从右下角向内拖动 (-160.67, -290) | 232 × 341.33。外框不变。指针仍是箭头。 | `ai:panel/AdobeTransformObjects1` |
| AI-TRANSFORM-003 | 向内拖后 | 从右下角向外拖动 (181.33, 104.67) | 232 × 341.33。外框不变。指针仍是箭头。 | `ai:panel/AdobeTransformObjects1` |
| AI-TRANSFORM-004 | 向外拖动测试结束后 | 单击标签栏最右的菜单按钮 | 按从上到下的顺序显示下表菜单。 | `ai:panel/AdobeTransformObjects1` |
| AI-TRANSFORM-005 | 展开 | 右击标签栏，选折叠为图标 | 116 × 111.33。组内从上到下为变换、对齐、路径查找器。三行图标中心约 x=21，y=38、66、94，图标约 15 × 15。名称从 x=38 起，字高约 11。 | `ai:panel/AdobeTransformObjects1` |
| AI-TRANSFORM-006 | 折叠 | 单击顶条双箭头 | 面板重新展开。 | `ai:panel/AdobeTransformObjects1` |

子控件没有单独的清单 ID，操作关联所在面板。

## 外观

| 状态 | 外框宽 × 高 | 本机截图名 | 字段文字高度 |
|---|---|---|---|
| 平常 | 232 × 341.33 | transform.png | 12 |
| 向内拖后 | 232 × 341.33 | transform-min.png | 12 |
| 向外拖后 | 232 × 341.33 | transform-wide.png | 12 |
| 折叠 | 116 × 111.33 | transform-fold.png | 没读到 |

外框记作 W × H。控件位置按左、上、宽、高排列。只测到文字或图案的地方，尺寸指可见内容。

- 标签从左到右为变换、对齐、路径查找器，活动标签左侧有上下箭头。标题文字约 (16.67,20.67,24,11.33)，菜单 (214.67,24,10.67,7.33)。主体由 y=42 起。
- 九点参考框 (5.33,60.67,19.33,19.33)，中心点填实。X、Y 框左 51.33，宽、高框左 138.67。各框约 58 × 21.33，行顶 46.67、72.67，均灰显 0 pt。右侧比例链约 (205.33,62,15.33,16.67)，显示断开。
- 下排旋转和倾斜框从 x=51.33、132.67 开始，顶 98.67，约 57.33 × 21.33，带下拉箭头，均灰显 0°。输入区底色 #393939。
- 分隔线从 x=5 到 226，约在 y=126、294。中段正中显示无形状属性。最下两行复选框 x=6.67、y=301.33 和 321.33，约 12 × 12。文字左 24，缩放圆角、缩放描边和效果都没勾。

实测常见界面色为 #323232、#393939、#262626、#191919、#2F2F2F、#232323。原生字段字号用字体高度表示。自绘标签的确切字号没看清。

原生编辑区字体为宋体。

平常状态的原生编辑区按从上到下、从左到右排列。

(54.67, 50, 52, 14.67)、(142, 50, 51.33, 14.67)、(54.67, 76, 52, 14.67)、(142, 76, 51.33, 14.67)、(54, 102, 33.33, 14.67)、(134.67, 102, 34, 14.67)。

## 面板菜单

同一行内按从上到下排列。每换一行，界面都有分隔线。

- 隐藏选项、创建形状时显示
- 水平翻转（灰）、垂直翻转（灰）
- 缩放描边和效果
- 仅变换对象（勾选）、仅变换图案、变换两者
- 使用符号的套版色点（勾选）

## 弹出菜单实测

单画板 RGB，1200 × 720 pt，画布 47.06%，未选图稿。浮窗外框 232 × 341.33。按系统 150% 实测值除以 1.5，以下单位均为 100% 下的 px。点击位置和菜单起点相对浮窗左上角。行矩形相对各自菜单，依次为左、上、宽、高。

系统菜单字体 Microsoft YaHei UI，Windows 在 144 dpi 下返回高度 18 物理 px，折合 12 px，字重 400。底色 #F9F9F9，主字 #000000，灰字 #9F9F9F，分隔线 #D7D7D7，外边 #E5E5E5。 英文为对照译名。带括号的字母记在助记键列，未按键。JSON 的 visible 另给文字、标记与分隔线的可见边界。

| 编号 | 起始状态 | 操作 | 结果 | 清单 ID |
|---|---|---|---|---|
| AI-TRANSFORM-007 | 变换，未选图稿 | 单击菜单按钮 (220, 27.33) | 213.33 × 243.33，9 项。2 项灰显，2 项勾选。 | `ai:panel/AdobeTransformObjects1`、`ai:menu/AdobeTransformObjects1` |
| AI-TRANSFORM-008 | 变换为活动标签，已收起菜单 | 右击当前标签 (30, 28) | 185.33 × 174.67，7 项。0 项灰显，1 项勾选。 | `ai:panel/AdobeTransformObjects1`、`ai:menu/AdobeTransformObjects1` |

### 面板菜单 / Panel Menu

本机 transform-panel-menu.png。起点 (229.33, 20.67)，宽高 213.33 × 243.33。

| 行 | 中文 | 英文 | 状态 | 助记键 | 左、上、宽、高 |
|---|---|---|---|---|---|
| 1 | 隐藏选项 | Hide Options | 可用 | O | 2, 2, 209.33, 23.33 |
| 2 | 创建形状时显示 | Show on Shape Creation | 可用 | C | 2, 25.33, 209.33, 23.33 |
| 3 | — | — | 分隔线 | — | 2, 48.67, 209.33, 7.33 |
| 4 | 水平翻转 | Flip Horizontal | 灰显 | H | 2, 56, 209.33, 23.33 |
| 5 | 垂直翻转 | Flip Vertical | 灰显 | V | 2, 79.33, 209.33, 23.33 |
| 6 | — | — | 分隔线 | — | 2, 102.67, 209.33, 7.33 |
| 7 | 缩放描边和效果 | Scale Strokes and Effects | 可用 | S | 2, 110, 209.33, 23.33 |
| 8 | — | — | 分隔线 | — | 2, 133.33, 209.33, 7.33 |
| 9 | 仅变换对象 | Transform Object Only | 可用、勾选 | O | 2, 140.67, 209.33, 23.33 |
| 10 | 仅变换图案 | Transform Pattern Only | 可用 | P | 2, 164, 209.33, 23.33 |
| 11 | 变换两者 | Transform Both | 可用 | B | 2, 187.33, 209.33, 23.33 |
| 12 | — | — | 分隔线 | — | 2, 210.67, 209.33, 7.33 |
| 13 | 使用符号的套版色点 | Use Registration Point for Symbol | 可用、勾选 | R | 2, 218, 209.33, 23.33 |

### 标签右键菜单 / Tab Menu

本机 transform-tab-menu.png。起点 (30, 28)，宽高 185.33 × 174.67。

| 行 | 中文 | 英文 | 状态 | 助记键 | 左、上、宽、高 |
|---|---|---|---|---|---|
| 1 | 关闭 | Close | 可用 | — | 2, 2, 181.33, 23.33 |
| 2 | 关闭选项卡组 | Close Tab Group | 可用 | — | 2, 25.33, 181.33, 23.33 |
| 3 | 最小化 | Minimize | 可用 | — | 2, 48.67, 181.33, 23.33 |
| 4 | — | — | 分隔线 | — | 2, 72, 181.33, 7.33 |
| 5 | 折叠为图标 | Collapse to Icons | 可用 | — | 2, 79.33, 181.33, 23.33 |
| 6 | 自动折叠图标面板 | Auto-Collapse Iconic Panels | 可用 | — | 2, 102.67, 181.33, 23.33 |
| 7 | 自动显示隐藏面板 | Auto-Show Hidden Panels | 可用、勾选 | — | 2, 126, 181.33, 23.33 |
| 8 | 用户界面首选项... | User Interface Preferences... | 可用 | — | 2, 149.33, 181.33, 23.33 |

## 选择状态和九点参考框

另在 232 × 341.33 的浮窗实测。单画板 RGB，1200 × 720 pt，画布 47.06%。点击点从浮窗左上角量，系统 150% 除以 1.5 换算到 100%。画布几何使用 pt。A 为无描边红色路径，B 为无描边蓝色路径，D 无填色，描边 2 pt。三者均为普通矩形路径，见[选择工具样本](selection.md)。与实时形状分开记录。

| 编号 | 起始状态 | 操作 | 结果 | 本机截图 | 清单 ID |
|---|---|---|---|---|---|
| AI-TRANSFORM-009 | 中心参考点 | 单选 A，打开变换 | X=260 pt，Y=-530 pt，宽 160 pt，高 100 pt。无形状属性。 | transform-selection-single.png | `ai:panel/AdobeTransformObjects1`、`ai:menu/AdobeTransformObjects1` |
| AI-TRANSFORM-010 | 中心参考点 | 同时选 A 和 B | X=380 pt，Y=-510 pt，宽 400 pt，高 140 pt。显示两条路径的整体范围。 | transform-selection-pair.png | `ai:panel/AdobeTransformObjects1`、`ai:menu/AdobeTransformObjects1` |
| AI-TRANSFORM-011 | 中心参考点 | 只选 D | X=260 pt，Y=-280 pt，宽 160 pt，高 100 pt。宽高与几何路径一致，未加上 2 pt 的描边。 | transform-selection-stroke.png | `ai:panel/AdobeTransformObjects1`、`ai:menu/AdobeTransformObjects1` |
| AI-TRANSFORM-012 | 中心参考点 | 取消选择 | X=0 pt，Y=0 pt，宽 0 pt，高 0 pt。各字段灰显。 | transform-selection-none.png | `ai:panel/AdobeTransformObjects1`、`ai:menu/AdobeTransformObjects1` |
| AI-TRANSFORM-013 | 仅选 A，中心点 | 点左上 (8, 63.33) | X=180 pt，Y=-580 pt，宽 160 pt，高 100 pt。 | transform-selection-ref1.png | `ai:panel/AdobeTransformObjects1`、`ai:menu/AdobeTransformObjects1` |
| AI-TRANSFORM-014 | 仅选 A，左上点 | 点上中 (14.67, 63.33) | X=260 pt，Y=-580 pt，宽 160 pt，高 100 pt。 | transform-selection-ref2.png | `ai:panel/AdobeTransformObjects1`、`ai:menu/AdobeTransformObjects1` |
| AI-TRANSFORM-015 | 仅选 A，上中点 | 点右上 (21.33, 63.33) | X=340 pt，Y=-580 pt，宽 160 pt，高 100 pt。 | transform-selection-ref3.png | `ai:panel/AdobeTransformObjects1`、`ai:menu/AdobeTransformObjects1` |
| AI-TRANSFORM-016 | 仅选 A，右上点 | 点右中 (21.33, 70) | X=340 pt，Y=-530 pt，宽 160 pt，高 100 pt。 | transform-selection-ref6.png | `ai:panel/AdobeTransformObjects1`、`ai:menu/AdobeTransformObjects1` |
| AI-TRANSFORM-017 | 仅选 A，右中点 | 点右下 (21.33, 76.67) | X=340 pt，Y=-480 pt，宽 160 pt，高 100 pt。 | transform-selection-ref9.png | `ai:panel/AdobeTransformObjects1`、`ai:menu/AdobeTransformObjects1` |
| AI-TRANSFORM-018 | 仅选 A，右下点 | 点下中 (14.67, 76.67) | X=260 pt，Y=-480 pt，宽 160 pt，高 100 pt。 | transform-selection-ref8.png | `ai:panel/AdobeTransformObjects1`、`ai:menu/AdobeTransformObjects1` |
| AI-TRANSFORM-019 | 仅选 A，下中点 | 点左下 (8, 76.67) | X=180 pt，Y=-480 pt，宽 160 pt，高 100 pt。 | transform-selection-ref7.png | `ai:panel/AdobeTransformObjects1`、`ai:menu/AdobeTransformObjects1` |
| AI-TRANSFORM-020 | 仅选 A，左下点 | 点左中 (8, 70) | X=180 pt，Y=-530 pt，宽 160 pt，高 100 pt。 | transform-selection-ref4.png | `ai:panel/AdobeTransformObjects1`、`ai:menu/AdobeTransformObjects1` |
| AI-TRANSFORM-021 | 仅选 A，左中点 | 点中心 (14.67, 70) | X=260 pt，Y=-530 pt，宽 160 pt，高 100 pt。 | transform-selection-ref5.png | `ai:panel/AdobeTransformObjects1`、`ai:menu/AdobeTransformObjects1` |
| AI-TRANSFORM-022 | 仅选 A，中心参考点 | 展开旋转 (98, 109.33) | 0、30、60、90、120、150、180、210、240、270、300、330。无勾选或度数符号。 | transform-selection-angle.png | `ai:panel/AdobeTransformObjects1`、`ai:menu/AdobeTransformObjects1` |
| AI-TRANSFORM-023 | 仅选 A，中心参考点 | 展开倾斜 (179.33, 109.33) | -60、-45、-30、-20、-10、0、10、20、30、45、60。无勾选或度数符号。 | transform-selection-shear.png | `ai:panel/AdobeTransformObjects1`、`ai:menu/AdobeTransformObjects1` |
| AI-TRANSFORM-024 | 仅选 A | 点菜单 (220, 27.33) | 第 4 行水平翻转、第 5 行垂直翻转均可用。其他行的启用情况不变。 | transform-selection-menu.png | `ai:panel/AdobeTransformObjects1`、`ai:menu/AdobeTransformObjects1` |

- 四种选择均显示旋转 0°、倾斜 0°。选择 A 时的中心读数与[画板选项中适合选中的图稿](artboard-options.md)一致。点击九点参考框只改 X 和 Y 的显示。回读的几何没有变化，编辑菜单的还原和重做两行与点击前相同。
- 旋转和倾斜菜单分别从 (90, 119.33)、(170.67, 119.33) 开始。宽高分别为 64.67 × 264、64 × 242。两组数字均为右对齐，每行步距 22。没有勾选，也没有灰显项。
- 选中 A 时，变换面板菜单仍为 213.33 × 243.33。九项都可用。仅变换对象、使用符号的套版色点仍勾选。各行的文字和按钮位置见 JSON。

## 数值框和撤销

每条都从 A 的原始路径框 (180, 140, 160, 100) pt 开始。参考点居中，比例链断开。几何按画板左上角量，依次为左、上、宽、高。X、Y 是面板原文数值，Y 的零点与图稿几何表不同。编辑时先点文本区。Ctrl+A 只用于选中文本。提交后回读图稿和焦点，再从编辑菜单核对还原项。

| 编号 | 起始状态 | 操作 | 结果 | 本机截图 | 清单 ID |
|---|---|---|---|---|---|
| AI-TRANSFORM-025 | 宽=160 pt，中心参考点 | 点 (167.33, 57.33)，Ctrl+A，输入 200，Enter | 宽=200 pt。几何 (160, 140, 200, 100)。焦点回主窗口。按最后一个键前路径未动。还原缩放，Ctrl+Z 一次恢复。 | transform-selection-width-enter.png | `ai:panel/AdobeTransformObjects1`、`ai:menu/AdobeTransformObjects1`、`ai:menu/undo` |
| AI-TRANSFORM-026 | X=260 pt，中心参考点 | 点 (80.67, 57.33)，Ctrl+A，输入 300，Esc | X=300 pt。几何 (220, 140, 160, 100)。焦点回主窗口。按最后一个键前路径未动。还原移动，Ctrl+Z 一次恢复。 | transform-selection-x-escape.png | `ai:panel/AdobeTransformObjects1`、`ai:menu/AdobeTransformObjects1`、`ai:menu/undo` |
| AI-TRANSFORM-027 | X=260 pt，中心参考点 | 点 (80.67, 57.33)，Ctrl+A，输入 320，Tab | X=320 pt。几何 (240, 140, 160, 100)。焦点到Y。按最后一个键前路径未动。还原移动，Ctrl+Z 一次恢复。 | transform-selection-x-tab.png | `ai:panel/AdobeTransformObjects1`、`ai:menu/AdobeTransformObjects1`、`ai:menu/undo` |
| AI-TRANSFORM-028 | 宽=160 pt，中心参考点 | 点 (167.33, 57.33)，Ctrl+A，输入 160+40，Enter | 宽=200 pt。几何 (160, 140, 200, 100)。焦点回主窗口。按最后一个键前路径未动。还原缩放，Ctrl+Z 一次恢复。 | transform-selection-width-formula.png | `ai:panel/AdobeTransformObjects1`、`ai:menu/AdobeTransformObjects1`、`ai:menu/undo` |
| AI-TRANSFORM-029 | 宽=160 pt，中心参考点 | 点 (167.33, 57.33)，Ctrl+A，输入 180，Esc | 宽=180 pt。几何 (170, 140, 180, 100)。焦点回主窗口。按最后一个键前路径未动。还原缩放，Ctrl+Z 一次恢复。 | transform-selection-width-escape.png | `ai:panel/AdobeTransformObjects1`、`ai:menu/AdobeTransformObjects1`、`ai:menu/undo` |
| AI-TRANSFORM-030 | X=260 pt，中心参考点 | 点 (80.67, 57.33)，Ctrl+A，↑，Enter | X=261 pt。几何 (181, 140, 160, 100)。焦点回主窗口。还原移动，Ctrl+Z 一次恢复。 | transform-selection-x-up.png | `ai:panel/AdobeTransformObjects1`、`ai:menu/AdobeTransformObjects1`、`ai:menu/undo` |
| AI-TRANSFORM-031 | X=260 pt，中心参考点 | 点 (80.67, 57.33)，Ctrl+A，Shift+↑，Enter | X=270 pt。几何 (190, 140, 160, 100)。焦点回主窗口。还原移动，Ctrl+Z 一次恢复。 | transform-selection-x-shiftup.png | `ai:panel/AdobeTransformObjects1`、`ai:menu/AdobeTransformObjects1`、`ai:menu/undo` |
| AI-TRANSFORM-032 | X=260 pt，中心参考点 | 点 (80.67, 57.33)，Ctrl+A，↓，Enter | X=259 pt。几何 (179, 140, 160, 100)。焦点回主窗口。还原移动，Ctrl+Z 一次恢复。 | transform-selection-x-down.png | `ai:panel/AdobeTransformObjects1`、`ai:menu/AdobeTransformObjects1`、`ai:menu/undo` |
| AI-TRANSFORM-033 | 宽=160 pt，中心参考点 | 点 (167.33, 57.33)，Ctrl+A，Shift+↓，Enter | 宽=150 pt。几何 (185, 140, 150, 100)。焦点回主窗口。还原缩放，Ctrl+Z 一次恢复。 | transform-selection-w-shiftdown.png | `ai:panel/AdobeTransformObjects1`、`ai:menu/AdobeTransformObjects1`、`ai:menu/undo` |
| AI-TRANSFORM-034 | X=260 pt，中心参考点 | 点 (80.67, 57.33)，Ctrl+A，输入 260.5，Enter | X=260.5 pt。几何 (180.5, 140, 160, 100)。焦点回主窗口。按最后一个键前路径未动。还原移动，Ctrl+Z 一次恢复。 | transform-selection-x-half.png | `ai:panel/AdobeTransformObjects1`、`ai:menu/AdobeTransformObjects1`、`ai:menu/undo` |
| AI-TRANSFORM-035 | 宽=160 pt，中心参考点 | 点 (167.33, 57.33)，Ctrl+A，输入 160，Tab | 宽=160 pt。几何 (180, 140, 160, 100)。焦点到高。 | transform-selection-width-tab.png | `ai:panel/AdobeTransformObjects1`、`ai:menu/AdobeTransformObjects1` |
| AI-TRANSFORM-036 | X=260 pt，焦点在主窗口 | 指向 X (80.67, 57.33)，向上滚一格 | 刚滚动时 X=261 pt，几何 (181, 140, 160, 100)。还原移动，Ctrl+Z 一次恢复。 | transform-selection-x-wheel.png | `ai:panel/AdobeTransformObjects1`、`ai:menu/AdobeTransformObjects1`、`ai:menu/undo` |
| AI-TRANSFORM-037 | X=260 pt，焦点在主窗口 | 点击 X (80.67, 57.33)，向上滚一格，再按 Enter | 刚滚动时 X=261 pt，几何 (181, 140, 160, 100)。Enter 后 X=261 pt。还原移动，Ctrl+Z 一次恢复。 | transform-selection-x-wheel-focus.png | `ai:panel/AdobeTransformObjects1`、`ai:menu/AdobeTransformObjects1`、`ai:menu/undo` |
| AI-TRANSFORM-038 | X=260 pt，焦点在主窗口 | 点击 X (80.67, 57.33)，按住 Shift 向下滚一格，再按 Enter | 刚滚动时 X=250 pt，几何 (170, 140, 160, 100)。Enter 后 X=250 pt。还原移动，Ctrl+Z 一次恢复。 | transform-selection-x-wheel-shift.png | `ai:panel/AdobeTransformObjects1`、`ai:menu/AdobeTransformObjects1`、`ai:menu/undo` |
| AI-TRANSFORM-039 | X=260 pt，中心参考点 | 点 (80.67, 57.33)，Ctrl+A，输入 260，Shift+Tab | X=260 pt。几何 (180, 140, 160, 100)。焦点到倾斜。 | transform-selection-x-shifttab.png | `ai:panel/AdobeTransformObjects1`、`ai:menu/AdobeTransformObjects1` |
| AI-TRANSFORM-040 | 高=100 pt，中心参考点 | 点 (167.33, 83.33)，Ctrl+A，输入 100，Tab | 高=100 pt。几何 (180, 140, 160, 100)。焦点到旋转。 | transform-selection-height-tab.png | `ai:panel/AdobeTransformObjects1`、`ai:menu/AdobeTransformObjects1` |
| AI-TRANSFORM-041 | Y=-530 pt，中心参考点 | 点 (80.67, 83.33)，Ctrl+A，输入 −530，Tab | Y=-530 pt。几何 (180, 140, 160, 100)。焦点到宽。 | transform-selection-y-tab.png | `ai:panel/AdobeTransformObjects1`、`ai:menu/AdobeTransformObjects1` |
| AI-TRANSFORM-042 | 旋转=0°，中心参考点 | 点 (70.67, 109.33)，Ctrl+A，输入 0，Tab | 旋转=0°。几何 (180, 140, 160, 100)。焦点到倾斜。 | transform-selection-angle-tab.png | `ai:panel/AdobeTransformObjects1`、`ai:menu/AdobeTransformObjects1` |
| AI-TRANSFORM-043 | 倾斜=0°，中心参考点 | 点 (151.33, 109.33)，Ctrl+A，输入 0，Tab | 倾斜=0°。几何 (180, 140, 160, 100)。焦点到X。 | transform-selection-shear-tab.png | `ai:panel/AdobeTransformObjects1`、`ai:menu/AdobeTransformObjects1` |
| AI-TRANSFORM-044 | X=260 pt，中心参考点 | 点 (80.67, 57.33)，Ctrl+A，输入 1in，Enter | X=72 pt。几何 (-8, 140, 160, 100)。焦点回主窗口。按最后一个键前路径未动。还原移动，Ctrl+Z 一次恢复。 | transform-selection-x-inch.png | `ai:panel/AdobeTransformObjects1`、`ai:menu/AdobeTransformObjects1`、`ai:menu/undo` |
| AI-TRANSFORM-045 | 宽=160 pt，中心参考点 | 点 (167.33, 57.33)，Ctrl+A，输入 25.4mm，Enter | 宽=72 pt。几何 (224, 140, 72, 100)。焦点回主窗口。按最后一个键前路径未动。还原缩放，Ctrl+Z 一次恢复。 | transform-selection-w-mm.png | `ai:panel/AdobeTransformObjects1`、`ai:menu/AdobeTransformObjects1`、`ai:menu/undo` |
| AI-TRANSFORM-046 | 宽=160 pt，中心参考点 | 点 (167.33, 57.33)，Ctrl+A，输入 2.54cm，Enter | 宽=72 pt。几何 (224, 140, 72, 100)。焦点回主窗口。按最后一个键前路径未动。还原缩放，Ctrl+Z 一次恢复。 | transform-selection-w-cm.png | `ai:panel/AdobeTransformObjects1`、`ai:menu/AdobeTransformObjects1`、`ai:menu/undo` |
| AI-TRANSFORM-047 | 宽=160 pt，中心参考点 | 点 (167.33, 57.33)，Ctrl+A，输入 160/2，Enter | 宽=80 pt。几何 (220, 140, 80, 100)。焦点回主窗口。按最后一个键前路径未动。还原缩放，Ctrl+Z 一次恢复。 | transform-selection-w-division.png | `ai:panel/AdobeTransformObjects1`、`ai:menu/AdobeTransformObjects1`、`ai:menu/undo` |
| AI-TRANSFORM-048 | 宽=160 pt，中心参考点 | 点 (167.33, 57.33)，Ctrl+A，输入 123.456789，Enter | 宽=123.4568 pt。几何 (198.27161, 140, 123.45679, 100)。焦点回主窗口。按最后一个键前路径未动。还原缩放，Ctrl+Z 一次恢复。 | transform-selection-w-precision.png | `ai:panel/AdobeTransformObjects1`、`ai:menu/AdobeTransformObjects1`、`ai:menu/undo` |
| AI-TRANSFORM-049 | X=260 pt，中心参考点 | 点 (80.67, 57.33)，Ctrl+A，Backspace 清空，Enter | X=260 pt。几何 (180, 140, 160, 100)。焦点回主窗口。 | transform-selection-x-empty.png | `ai:panel/AdobeTransformObjects1`、`ai:menu/AdobeTransformObjects1` |
| AI-TRANSFORM-050 | X=260 pt，中心参考点 | 点 (80.67, 57.33)，Ctrl+A，输入 --.，Enter | X=260 pt。几何 (180, 140, 160, 100)。焦点回主窗口。 | transform-selection-x-invalid.png | `ai:panel/AdobeTransformObjects1`、`ai:menu/AdobeTransformObjects1` |
| AI-TRANSFORM-051 | 选 A，焦点在主窗口 | 从 X 标签 (40.67, 56.67) 向右拖 32，松开 | X 仍为 260 pt。路径框未变。焦点在编辑框。指针形状没看清。 | transform-selection-x-drag.png | `ai:panel/AdobeTransformObjects1`、`ai:menu/AdobeTransformObjects1` |
| AI-TRANSFORM-052 | 选 A，焦点在主窗口 | 从宽 标签 (119.33, 56.67) 向右拖 32，松开 | 宽 仍为 160 pt。路径框未变。焦点在编辑框。指针是箭头。 | transform-selection-width-drag.png | `ai:panel/AdobeTransformObjects1`、`ai:menu/AdobeTransformObjects1` |

- X 和宽度两栏输入有效数字后按 Esc，数据都已生效。焦点回到主窗口。X 输入后按 Tab，焦点移到 Y。路径发生变化时按 Ctrl+Z 恢复，再测下一条。
- 区分输入过程和最后一步。JSON 中 beforeBox 是最后一个按键前读到的几何，boxAtExit 是按键后立即读到的几何。坐标和大小的单位为 pt。
- 正向 Tab 顺序为 X → Y → 宽 → 高 → 旋转 → 倾斜 → X。在 X 按 Shift+Tab 到倾斜。
- 在 X 中按 ↑ 或 ↓ 后立即移动 1 pt。Shift+↑ 立即增加 10 pt。宽度用 Shift+↓ 立即减 10 pt。按 Enter 前已能读到变化。只把指针放在 X 框内，滚轮向上滚一格也会移动 1 pt。
- 英寸、毫米和厘米的后缀用 Unicode 输入事件送入原生编辑框。1in、25.4mm 和 2.54cm 都显示为 72 pt。输入 123.456789，界面显示 123.4568 pt。路径宽度回读到五位小数是 123.45679 pt。
- X 留空和输入 `--.` 后按 Enter 都恢复 260 pt，没有出现弹窗。编辑菜单仍显示还原和重做缩放。

## 用工具拖出形状

每项从同一画板开始。视图显示 47.06%，脚本读到缩放 1。以画板白色区域左上角为原点，按下位置 (134, 282)，向右 184、向下 72 物理 px，松开。屏幕缩放 150% 换算为 100% 的位置为 (89.33, 188)，位移 (122.67, 48)。保持屏幕缩放、单把画布换算为 100% 时，位置 (284.75, 599.25)，位移 (391, 153) 物理 px。比例来自[选择工具的校准](selection.md)。

鼠标位移与落下的形状尺寸分列。矩形、圆角矩形、椭圆、直线段的路径框均为 (135, 280, 167, 68.5) pt。未单独排除吸附影响。脚本读取的对象类型均为 PathItem。用编辑菜单读还原名称，按一次 Ctrl+Z 后路径数从 10 回到 9，选区为空。

| 编号 | 起始状态 | 操作 | 结果 | 本机截图 | 清单 ID |
|---|---|---|---|---|---|
| AI-TRANSFORM-053 | 未选图稿，9 条路径 | 选矩形 / Rectangle，按本节起点和位移拖动 | X=218.5 pt，Y=-405.75 pt，宽 167 pt，高 68.5 pt。上栏旋转 0°。4 个锚点。还原矩形，Ctrl+Z 一次移除。 | transform-selection-rectangle.png | `ai:panel/AdobeTransformObjects1`、`ai:menu/AdobeTransformObjects1`、`ai:tool/Adobe Rectangle Shape Tool`、`ai:menu/undo` |
| AI-TRANSFORM-054 | 未选图稿，9 条路径 | 选圆角矩形 / Rounded Rectangle，按本节起点和位移拖动 | X=218.5 pt，Y=-405.75 pt，宽 167 pt，高 68.5 pt。上栏旋转 0°。8 个锚点。还原圆角矩形，Ctrl+Z 一次移除。 | transform-selection-rounded.png | `ai:panel/AdobeTransformObjects1`、`ai:menu/AdobeTransformObjects1`、`ai:tool/Adobe Rounded Rectangle Tool`、`ai:menu/undo` |
| AI-TRANSFORM-055 | 未选图稿，9 条路径 | 选椭圆 / Ellipse，按本节起点和位移拖动 | X=218.5 pt，Y=-405.75 pt，宽 167 pt，高 68.5 pt。上栏旋转 0°。4 个锚点。还原椭圆，Ctrl+Z 一次移除。 | transform-selection-ellipse.png | `ai:panel/AdobeTransformObjects1`、`ai:menu/AdobeTransformObjects1`、`ai:tool/Adobe Ellipse Shape Tool`、`ai:menu/undo` |
| AI-TRANSFORM-056 | 未选图稿，9 条路径 | 选多边形 / Polygon，按本节起点和位移拖动 | X=135 pt，Y=-440 pt，宽 334 pt，高 357.7525 pt。上栏旋转 277.698°。6 个锚点。还原多边形，Ctrl+Z 一次移除。 | transform-selection-polygon.png | `ai:panel/AdobeTransformObjects1`、`ai:menu/AdobeTransformObjects1`、`ai:tool/Adobe Shape Construction Regular Polygon Tool`、`ai:menu/undo` |
| AI-TRANSFORM-057 | 未选图稿，9 条路径 | 选星形 / Star，按本节起点和位移拖动 | X=130.8154 pt，Y=-426.7918 pt，宽 342.3691 pt，高 333.5719 pt。上栏旋转 247.698°。10 个锚点。还原星形，Ctrl+Z 一次移除。 | transform-selection-star.png | `ai:panel/AdobeTransformObjects1`、`ai:menu/AdobeTransformObjects1`、`ai:tool/Adobe Shape Construction Star Tool`、`ai:menu/undo` |
| AI-TRANSFORM-058 | 未选图稿，9 条路径 | 选直线段 / Line Segment，按本节起点和位移拖动 | X=218.5 pt，Y=-405.75 pt，宽 167 pt，高 68.5 pt。上栏旋转 337.698°。2 个锚点。还原直线段，Ctrl+Z 一次移除。 | transform-selection-line.png | `ai:panel/AdobeTransformObjects1`、`ai:menu/AdobeTransformObjects1`、`ai:tool/Adobe Line Tool`、`ai:menu/undo` |

### 下半部的形状属性

分隔线在 y≈126 和 294。标题从 (10.67, 138.67) 附近开始。原生编辑区按上到下、左到右列出，坐标以面板左上角为原点。长数值显示不全时用编辑框读数。中英文用作控件对照。

| 形状 | 控件 | 编辑区 | 读数 |
|---|---|---|---|
| 矩形 / Rectangle | 矩形宽度 / Rectangle Width | 40.67, 162, 52, 14.67 | 167 pt |
| 矩形 / Rectangle | 矩形高度 / Rectangle Height | 134.67, 162, 52, 14.67 | 68.5 pt |
| 矩形 / Rectangle | 角度 / Angle | 40, 191.33, 33.33, 14.67 | 0° |
| 矩形 / Rectangle | 左上角 / Top Left | 58, 219.33, 33.33, 14.67 | 0 pt |
| 矩形 / Rectangle | 右上角 / Top Right | 152, 219.33, 33.33, 14.67 | 0 pt |
| 矩形 / Rectangle | 左下角 / Bottom Left | 58, 250, 33.33, 14.67 | 0 pt |
| 矩形 / Rectangle | 右下角 / Bottom Right | 152, 250, 33.33, 14.67 | 0 pt |
| 圆角矩形 / Rounded Rectangle | 矩形宽度 / Rectangle Width | 40.67, 162, 52, 14.67 | 167 pt |
| 圆角矩形 / Rounded Rectangle | 矩形高度 / Rectangle Height | 134.67, 162, 52, 14.67 | 68.5 pt |
| 圆角矩形 / Rounded Rectangle | 角度 / Angle | 40, 191.33, 33.33, 14.67 | 0° |
| 圆角矩形 / Rounded Rectangle | 左上角 / Top Left | 58, 219.33, 33.33, 14.67 | 12 pt |
| 圆角矩形 / Rounded Rectangle | 右上角 / Top Right | 152, 219.33, 33.33, 14.67 | 12 pt |
| 圆角矩形 / Rounded Rectangle | 左下角 / Bottom Left | 58, 250, 33.33, 14.67 | 12 pt |
| 圆角矩形 / Rounded Rectangle | 右下角 / Bottom Right | 152, 250, 33.33, 14.67 | 12 pt |
| 椭圆 / Ellipse | 椭圆宽度 / Ellipse Width | 34.67, 162, 52, 14.67 | 167 pt |
| 椭圆 / Ellipse | 椭圆高度 / Ellipse Height | 128.67, 162, 52, 14.67 | 68.5 pt |
| 椭圆 / Ellipse | 角度 / Angle | 34, 191.33, 33.33, 14.67 | 0° |
| 椭圆 / Ellipse | 饼图起始角 / Pie Start Angle | 34, 219.33, 33.33, 14.67 | 0° |
| 椭圆 / Ellipse | 饼图结束角 / Pie End Angle | 128, 219.33, 33.33, 14.67 | 0° |
| 多边形 / Polygon | 边数 / Sides | 184, 160, 33.33, 14.67 | 6 |
| 多边形 / Polygon | 角度 / Angle | 34, 186, 33.33, 14.67 | 277.7° |
| 多边形 / Polygon | 圆角半径 / Corner Radius | 184, 186, 33.33, 14.67 | 0 pt |
| 多边形 / Polygon | 左侧尺寸 / Left Size | 34.67, 217.33, 52, 14.67 | 180.5028 pt |
| 多边形 / Polygon | 右侧尺寸 / Right Size | 166, 217.33, 51.33, 14.67 | 180.5028 pt |
| 星形 / Star | 角点数 / Points | 184, 160, 33.33, 14.67 | 5 |
| 星形 / Star | 角度 / Angle | 34, 186, 33.33, 14.67 | 337.7° |
| 星形 / Star | 半径 1 / Radius 1 | 32.67, 212, 52, 14.67 | 180.5028 pt |
| 星形 / Star | 半径 2 / Radius 2 | 138, 212, 51.33, 14.67 | 68.9459 pt |
| 星形 / Star | 左侧半径 / Left Radius | 32.67, 238, 52, 14.67 | 0 pt |
| 星形 / Star | 右侧半径 / Right Radius | 138.67, 238, 52, 14.67 | 0 pt |
| 直线段 / Line Segment | 长度 / Length | 34.67, 160, 52, 14.67 | 180.5028 pt |
| 直线段 / Line Segment | 角度 / Angle | 34, 186, 33.33, 14.67 | -22.302° |

- 矩形和圆角矩形都显示矩形属性。第一排宽高之间和四个角中间各有一只闭合链，约 (101.33, 157.33, 25.33, 25.33) 和 (101.33, 229.33, 25.33, 25.33)。四角为 0 时是点线样式，12 pt 时是圆弧。
- 椭圆属性的宽高链闭合，饼图两角度之间的链断开。最下方三个图案的中心约在 (20, 257.33)、(42.67, 257.33)、(65.33, 257.33)。
- 多边形和星的数量滑块轨道从 x≈34.67 到 162.67，高度中心 y≈166。多边形为 6 时圆心 x≈60.67，星为 5 时 x≈44.67。多边形下方两尺寸相等，哪项随边长变化没看清。星的两只圆角框均为零，两框之间的链闭合。两框各对应哪一组角未测。
- 星的上栏旋转为 247.698°，下栏为 337.7°。直线上栏为 337.698°，下栏为 −22.302°。两栏的数字需要分别读取。

## 控件定位

矩形从浮窗左上角起算，依次为左、上、宽、高。外框取边线，图案和文字取可见内容。系统 150% 换算至 100%，单位 px。英文为对照译名。仅凭图形不能确定功能的控件，按外观和次序区分。

- 未选对象，向内和向外拖动右下角后，三张面板截图的尺寸、逐像素颜色和原生文本区位置都相同。下表同时适用于平常、向内拖后和向外拖后。
- 本表只量空选区。框内文字和九点参考框的选中状态随选区变化，见本页选区测试。

| 控件 | 英文对照 | 测量区域 | 左、上、宽、高 | 初始显示 | 原生编辑区 |
|---|---|---|---|---|---|
| 参考点 | Reference Point | 外框 | 5.33, 60.67, 19.33, 19.33 | 中心填实 | — |
| X | X | 外框 | 51.33, 46.67, 58, 21.33 | 灰显，0 pt | 54.67, 50, 52, 14.67 |
| 宽 | Width | 外框 | 138.67, 46.67, 58, 21.33 | 灰显，0 pt | 142, 50, 51.33, 14.67 |
| Y | Y | 外框 | 51.33, 72.67, 58, 21.33 | 灰显，0 pt | 54.67, 76, 52, 14.67 |
| 高 | Height | 外框 | 138.67, 72.67, 58, 21.33 | 灰显，0 pt | 142, 76, 51.33, 14.67 |
| 旋转 | Rotate | 外框 | 51.33, 98.67, 57.33, 21.33 | 灰显，0° | 54, 102, 33.33, 14.67 |
| 倾斜 | Shear | 外框 | 132.67, 98.67, 57.33, 21.33 | 灰显，0° | 134.67, 102, 34, 14.67 |
| 约束比例 | Constrain Proportions | 图案 | 205.33, 62, 15.33, 16.67 | 断开 | — |
| 形状属性提示 | Shape properties message | 文字 | 85.33, 204, 58.67, 11.33 | 无形状属性 | — |
| 缩放圆角 | Scale Corners | 外框 | 6.67, 301.33, 12, 12 | 未勾 | — |
| 缩放描边和效果 | Scale Strokes & Effects | 外框 | 6.67, 321.33, 12, 12 | 未勾 | — |
