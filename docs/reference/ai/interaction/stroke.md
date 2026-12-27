# 描边（Stroke）

Illustrator 2026 30.1.0（136R） · Windows 11 专业版 26200 x64 · 简体中文 · 3840 × 2160，150% · 2026-12-27

41 条实测。已测展开布局、选区差异、端点、边角、内外侧描边、虚线与间隙、步进、部分键盘输入、焦点与撤销。箭头菜单、配置文件、输入上下限和滚轮尚未测完。

实机截图量可见边界，原生编辑区按窗口矩形读数。坐标原点在浮窗左上，排除阴影。系统缩放从 150% 换算到 100%，所有尺寸、位置和拖量均为 px，按实测除以 1.5。画布缩放不参与换算。 [结构化数据](stroke.json) 另列各状态的原生输入区、横边线和可见内容分组。

## 复测

| 编号 | 起始状态 | 操作 | 结果 | 清单 ID |
|---|---|---|---|---|
| AI-STROKE-001 | 单画板 RGB，1200 × 720 pt。画布 47.06%，未选图稿。 | 显示「描边」面板 | 232 × 74。与渐变、透明度同组。单行，只显示粗细 1 pt。 | `ai:panel/Adobe Stroke Palette`、`ai:menu/Adobe Stroke Palette` |
| AI-STROKE-002 | 平常 | 从右下角向内拖动 (-160.67, -22.67) | 232 × 74。外框不变。指针仍是箭头。 | `ai:panel/Adobe Stroke Palette` |
| AI-STROKE-003 | 向内拖后 | 从右下角向外拖动 (181.33, 104.67) | 232 × 74。外框不变。指针仍是箭头。 | `ai:panel/Adobe Stroke Palette` |
| AI-STROKE-004 | 向外拖动测试结束后 | 单击标签栏最右的菜单按钮 | 按从上到下的顺序显示下表菜单。 | `ai:panel/Adobe Stroke Palette` |
| AI-STROKE-005 | 展开 | 右击标签栏，选折叠为图标 | 39.33 × 111.33。只显示描边、渐变、透明度三个图标。各中心约 x=20.67，y=37.33、65.33、94，图案边长约 17。 | `ai:panel/Adobe Stroke Palette` |
| AI-STROKE-006 | 折叠 | 单击顶条双箭头 | 面板重新展开。 | `ai:panel/Adobe Stroke Palette` |

子控件没有单独的清单 ID，操作关联所在面板。

## 外观

| 状态 | 外框宽 × 高 | 本机截图名 | 字段文字高度 |
|---|---|---|---|
| 平常 | 232 × 74 | stroke.png | 12 |
| 向内拖后 | 232 × 74 | stroke-min.png | 12 |
| 向外拖后 | 232 × 74 | stroke-wide.png | 12 |
| 折叠 | 39.33 × 111.33 | stroke-fold.png | 没读到 |

外框记作 W × H。控件位置按左、上、宽、高排列。只测到文字或图案的地方，尺寸指可见内容。

- 顶条约高 13.33。标签为描边、渐变、透明度，文字左边约 16.67、58、101.33，高约 11.33。描边左边有上下箭头。菜单 (214.67,24,10.67,7.33)。
- 主体从 y=42 起，只有粗细。字段标题 (6,52,30.67,11.33)。输入框外缘约 (42,47.33,87.33,20.67)，左右两段各宽约 18，分别放上下调节箭头和下拉按钮，内部两条细竖线 x=60、111。右侧留空约 102.67。
- 数值 1 pt。常规文字亮，步进箭头可见。行下方约 5.33 后是面板底边，无缩放抓手。

实测常见界面色为 #262626、#323232、#2A2A2A、#232323、#242424、#191919。原生字段字号用字体高度表示。自绘标签的确切字号没看清。

原生编辑区字体为宋体。

平常状态的原生编辑区按从上到下、从左到右排列。

(62, 50, 46.67, 14.67)。

## 面板菜单

同一行内按从上到下排列。每换一行，界面都有分隔线。

- 显示选项

## 弹出菜单实测

单画板 RGB，1200 × 720 pt，画布 47.06%，未选图稿。侧边展开面板外框 232 × 64。按系统 150% 实测值除以 1.5，以下单位均为 100% 下的 px。点击位置和菜单起点相对侧边展开面板左上角。行矩形相对各自菜单，依次为左、上、宽、高。

系统菜单字体 Microsoft YaHei UI，Windows 在 144 dpi 下返回高度 18 物理 px，折合 12 px，字重 400。底色 #F9F9F9，主字 #000000，灰字 #9F9F9F，分隔线 #D7D7D7，外边 #E5E5E5。 英文为对照译名。带括号的字母记在助记键列，未按键。JSON 的 visible 另给文字、标记与分隔线的可见边界。

| 编号 | 起始状态 | 操作 | 结果 | 清单 ID |
|---|---|---|---|---|
| AI-STROKE-007 | 描边，未选图稿 | 单击菜单按钮 (220, 17.33) | 137.33 × 27.33，1 项。0 项灰显，0 项勾选。 | `ai:panel/Adobe Stroke Palette`、`ai:menu/Adobe Stroke Palette` |
| AI-STROKE-008 | 描边为活动标签，已收起菜单 | 右击当前标签 (24.67, 17.33) | 185.33 × 128，5 项。0 项灰显，1 项勾选。 | `ai:panel/Adobe Stroke Palette`、`ai:menu/Adobe Stroke Palette` |

### 面板菜单 / Panel Menu

本机 stroke-panel-menu.png。起点 (74, 10.67)，宽高 137.33 × 27.33。

| 行 | 中文 | 英文 | 状态 | 助记键 | 左、上、宽、高 |
|---|---|---|---|---|---|
| 1 | 显示选项 | Show Options | 可用 | — | 2, 2, 133.33, 23.33 |

### 标签右键菜单 / Tab Menu

本机 stroke-tab-menu.png。起点 (24.67, 17.33)，宽高 185.33 × 128。

| 行 | 中文 | 英文 | 状态 | 助记键 | 左、上、宽、高 |
|---|---|---|---|---|---|
| 1 | 关闭 | Close | 可用 | — | 2, 2, 181.33, 23.33 |
| 2 | 关闭选项卡组 | Close Tab Group | 可用 | — | 2, 25.33, 181.33, 23.33 |
| 3 | — | — | 分隔线 | — | 2, 48.67, 181.33, 7.33 |
| 4 | 自动折叠图标面板 | Auto-Collapse Iconic Panels | 可用 | — | 2, 56, 181.33, 23.33 |
| 5 | 自动显示隐藏面板 | Auto-Show Hidden Panels | 可用、勾选 | — | 2, 79.33, 181.33, 23.33 |
| 6 | 用户界面首选项... | User Interface Preferences... | 可用 | — | 2, 102.67, 181.33, 23.33 |

## 控件定位

矩形从浮窗左上角起算，依次为左、上、宽、高。外框取边线，图案和文字取可见内容。系统 150% 换算至 100%，单位 px。英文为对照译名。仅凭图形不能确定功能的控件，按外观和次序区分。

- 未选对象，向内和向外拖动右下角后，三张面板截图的尺寸、逐像素颜色和原生文本区位置都相同。下表同时适用于平常、向内拖后和向外拖后。
- 三张图都只显示粗细这一行。两个步进箭头分开量可见范围。没有在这三张图里展开完整选项。

| 控件 | 英文对照 | 测量区域 | 左、上、宽、高 | 初始显示 | 原生编辑区 |
|---|---|---|---|---|---|
| 粗细 | Weight | 外框 | 42, 47.33, 87.33, 20.67 | 1 pt | 62, 50, 46.67, 14.67 |
| 上调 | Increase | 图案 | 47.33, 50, 8, 4.67 | 亮 | — |
| 下调 | Decrease | 图案 | 47.33, 60.67, 8, 4 | 亮 | — |
| 粗细下拉 | Weight menu | 图案 | 115.33, 55.33, 8, 4.67 | 亮 | — |

## 展开选项和选择状态

右侧面板内操作。沿用[选择工具图稿](selection.md)，加了两块空画板。原画板上的 A 是红色无描边矩形，D 是无填色的闭合矩形，描边 2 pt。画布脚本缩放系数 1.89，折合约 88.94%。面板的位置与尺寸按系统 100% 的 px 表示，实测 150% 除以 1.5。坐标原点是侧边面板左上角。

| 编号 | 起始状态 | 操作 | 结果 | 本机截图 | 清单 ID |
|---|---|---|---|---|---|
| AI-STROKE-009 | 没有选中对象 | 从窗口菜单打开描边 | 面板 232 × 64。只有粗细一行，本次粗细为空。 | stroke-selection-compact.png | `ai:panel/Adobe Stroke Palette`、`ai:menu/Adobe Stroke Palette` |
| AI-STROKE-010 | 面板只显示粗细 | 单选 D | 粗细变为 2 pt。 | stroke-selection-compact-d.png | `ai:panel/Adobe Stroke Palette`、`ai:menu/Adobe Stroke Palette` |
| AI-STROKE-011 | D 已选 | 点面板菜单 (220, 17.33)，选择显示选项 | 宽度仍为 232，高度从 64 增至 350。原生编辑区从 1 个增至 10 个。 | stroke-selection-expanded-d.png | `ai:panel/Adobe Stroke Palette`、`ai:menu/Adobe Stroke Palette` |
| AI-STROKE-012 | 展开选项后 | 点面板菜单 (220, 17.33) | 菜单只有隐藏选项一项，可用。 | stroke-selection-expanded-menu.png | `ai:panel/Adobe Stroke Palette`、`ai:menu/Adobe Stroke Palette` |
| AI-STROKE-013 | 单选 D 后 | 清空选区 | 粗细保留 2 pt。与单选 D 时面板像素相同。 | stroke-selection-expanded-none.png | `ai:panel/Adobe Stroke Palette`、`ai:menu/Adobe Stroke Palette` |
| AI-STROKE-014 | 无选区 | 单选无描边的 A | 粗细和限制均空。端点、边角和对齐描边三排均灰显。 | stroke-selection-expanded-a.png | `ai:panel/Adobe Stroke Palette`、`ai:menu/Adobe Stroke Palette` |
| AI-STROKE-015 | 单选 A | 同时选 A 与 D | 粗细和限制仍空。端点和边角变亮，均未见单项高亮。对齐描边仍灰显，虚线框是短横。 | stroke-selection-expanded-ad.png | `ai:panel/Adobe Stroke Palette`、`ai:menu/Adobe Stroke Palette` |
| AI-STROKE-016 | 选中 A 与 D | 改为只选 D | 恢复 2 pt、限制 10、居中描边及实线。 | stroke-selection-return-d.png | `ai:panel/Adobe Stroke Palette`、`ai:menu/Adobe Stroke Palette` |

### 展开后的控件

单选 D，尚未开启虚线。下表按可见边线或图案量，精度约 1 px。三条分隔线在 y 144.67、220、314，颜色 #2A2A2A。底色 #323232，原生字段字体高度为 12 px。英文为对照译名，未确认用途的图案按位置描述。

| 控件 | 英文对照 | 左、上、宽、高 | 单选 D |
|---|---|---|---|
| 粗细 | Weight | 65.33, 36.67, 83.33, 22 | 2 pt |
| 平头端点 | Butt Cap | 65.33, 62.67, 22.67, 22 | 选中 |
| 圆头端点 | Round Cap | 88, 62.67, 22.67, 22 | 可用 |
| 突出端点 | Projecting Cap | 110.67, 62.67, 22.67, 22 | 可用 |
| 斜接连接 | Miter Join | 65.33, 90, 22.67, 22 | 选中 |
| 圆角连接 | Round Join | 88, 90, 22.67, 22 | 可用 |
| 斜角连接 | Bevel Join | 110.67, 90, 22.67, 22 | 可用 |
| 使描边居中 | Align Stroke to Center | 65.33, 116.67, 22.67, 22 | 选中 |
| 使描边内侧对齐 | Align Stroke to Inside | 88, 116.67, 22.67, 22 | 可用 |
| 使描边外侧对齐 | Align Stroke to Outside | 110.67, 116.67, 22.67, 22 | 可用 |
| 限制 | Miter Limit | 177.33, 90, 39.33, 22 | 10，倍数 |
| 虚线 | Dashed Line | 6.67, 156, 12, 12 | 未选 |
| 左侧虚线图案 | Left dash option | 148.67, 150.67, 38.67, 22 | 灰显 |
| 右侧虚线图案 | Right dash option | 187.33, 150.67, 38.67, 22 | 灰显 |
| 虚线 1 | Dash 1 | 5.33, 178, 34, 21.33 | 空，灰显 |
| 间隙 1 | Gap 1 | 42.67, 178, 34, 21.33 | 空，灰显 |
| 虚线 2 | Dash 2 | 79.33, 178, 34, 21.33 | 空，灰显 |
| 间隙 2 | Gap 2 | 116.67, 178, 34, 21.33 | 空，灰显 |
| 虚线 3 | Dash 3 | 153.33, 178, 34, 21.33 | 空，灰显 |
| 间隙 3 | Gap 3 | 190.67, 178, 34, 21.33 | 空，灰显 |
| 起点箭头 | Start Arrowhead | 65.33, 226.67, 57.33, 22 | 横线 |
| 终点箭头 | End Arrowhead | 128.67, 226.67, 56.67, 22 | 横线 |
| 交换箭头 | Swap Arrowheads | 206.67, 232, 13.33, 12 | 灰显 |
| 起点缩放 | Start Scale | 65.33, 256.67, 57.33, 22 | 100%，灰显 |
| 终点缩放 | End Scale | 128.67, 256.67, 56.67, 22 | 100%，灰显 |
| 链接缩放 | Link Scales | 204.67, 259.33, 16.67, 18 | 断开，灰显 |
| 对齐左项 | Left arrowhead alignment | 65.33, 286, 22.67, 22 | 灰显 |
| 对齐右项 | Right arrowhead alignment | 88, 286, 23.33, 22 | 灰显 |
| 配置文件 | Profile | 65.33, 320.67, 107.33, 22 | 等比 |
| 左侧翻转图案 | Left flip control | 182, 326, 14, 11.33 | 灰显 |
| 右侧翻转图案 | Right flip control | 206.67, 324.67, 12.67, 13.33 | 灰显 |

## 端点、边角、对齐与步进

每行从同一个 D 开始。D 的几何边界为 (180, 390, 160, 100) pt。四个数依次为左、上、宽、高。脚本读到的居中描边可见外框为 (179, 389, 162, 102) pt。每次单击后查看编辑菜单，再按一次 Ctrl+Z，均从还原描边变为重做描边，描边属性与可见边界均复原。

| 编号 | 起始状态 | 操作 | 结果 | 本机截图 | 清单 ID |
|---|---|---|---|---|---|
| AI-STROKE-017 | D，2 pt 居中实线 | 点圆头端点 (99.33, 74) | 脚本记为 ROUNDENDCAP，闭合矩形的可见外框不变。 | stroke-selection-round-cap.png | `ai:panel/Adobe Stroke Palette`、`ai:menu/Adobe Stroke Palette`、`ai:menu/undo` |
| AI-STROKE-018 | D，2 pt 居中实线 | 点突出端点 (122, 74) | 脚本记为 PROJECTINGENDCAP，可见外框不变。 | stroke-selection-project-cap.png | `ai:panel/Adobe Stroke Palette`、`ai:menu/Adobe Stroke Palette`、`ai:menu/undo` |
| AI-STROKE-019 | D，2 pt 居中实线 | 点圆角连接 (99.33, 100.67) | 限制框空白、灰显。脚本仍读到限制值 10。 | stroke-selection-round-join.png | `ai:panel/Adobe Stroke Palette`、`ai:menu/Adobe Stroke Palette`、`ai:menu/undo` |
| AI-STROKE-020 | D，2 pt 居中实线 | 点斜角连接 (122, 100.67) | 限制框空白、灰显。脚本仍读到限制值 10。 | stroke-selection-bevel-join.png | `ai:panel/Adobe Stroke Palette`、`ai:menu/Adobe Stroke Palette`、`ai:menu/undo` |
| AI-STROKE-021 | D，2 pt 居中实线 | 点使描边内侧对齐 (99.33, 127.33) | 可见外框为 (180, 390, 160, 100) pt。 | stroke-selection-inside.png | `ai:panel/Adobe Stroke Palette`、`ai:menu/Adobe Stroke Palette`、`ai:menu/undo` |
| AI-STROKE-022 | D，2 pt 居中实线 | 点使描边外侧对齐 (122, 127.33) | 可见外框为 (178, 388, 164, 104) pt。 | stroke-selection-outside.png | `ai:panel/Adobe Stroke Palette`、`ai:menu/Adobe Stroke Palette`、`ai:menu/undo` |
| AI-STROKE-023 | D，2 pt 居中实线 | 点粗细上调 (74, 42) | 变成 3 pt。可见宽高 163 × 103 pt。 | stroke-selection-increase.png | `ai:panel/Adobe Stroke Palette`、`ai:menu/Adobe Stroke Palette`、`ai:menu/undo` |
| AI-STROKE-024 | D，2 pt 居中实线 | 点粗细下调 (74, 52.67) | 变成 1 pt。可见宽高 161 × 101 pt。 | stroke-selection-decrease.png | `ai:panel/Adobe Stroke Palette`、`ai:menu/Adobe Stroke Palette`、`ai:menu/undo` |

## 连续设置三组虚线和间隙

下表连续操作。每次点框、按 Ctrl+A、键入整数并按 Enter，检查面板和选中对象的虚线数组。表中序列按虚线、间隙交替排列，单位 pt。最后连续撤销六次。每次按 Ctrl+Z 都回到前一行的描边属性，六次后恢复实线。每次命令均显示还原描边和重做描边。

| 编号 | 起始状态 | 操作 | 结果 | 本机截图 | 清单 ID |
|---|---|---|---|---|---|
| AI-STROKE-025 | D，2 pt 居中实线 | 点虚线框 (12, 162) | 虚线框勾选，六个框变亮，第一框为 12 pt，其余空白。右侧虚线图案高亮。对象数组只有 12。 | stroke-selection-dash-on.png | `ai:panel/Adobe Stroke Palette`、`ai:menu/Adobe Stroke Palette`、`ai:menu/undo` |
| AI-STROKE-026 | 间隙 1 为空 | 点 (59.33, 188.67)，Ctrl+A，输入 7，按 Enter | 显示 7 pt。序列为 12、7。 | stroke-selection-gap-1.png | `ai:panel/Adobe Stroke Palette`、`ai:menu/Adobe Stroke Palette`、`ai:menu/undo` |
| AI-STROKE-027 | 虚线 2 为空 | 点 (96.67, 188.67)，Ctrl+A，输入 4，按 Enter | 显示 4 pt。序列为 12、7、4。 | stroke-selection-dash-2.png | `ai:panel/Adobe Stroke Palette`、`ai:menu/Adobe Stroke Palette`、`ai:menu/undo` |
| AI-STROKE-028 | 间隙 2 为空 | 点 (133.33, 188.67)，Ctrl+A，输入 2，按 Enter | 显示 2 pt。序列为 12、7、4、2。 | stroke-selection-gap-2.png | `ai:panel/Adobe Stroke Palette`、`ai:menu/Adobe Stroke Palette`、`ai:menu/undo` |
| AI-STROKE-029 | 虚线 3 为空 | 点 (170.67, 188.67)，Ctrl+A，输入 8，按 Enter | 显示 8 pt。序列为 12、7、4、2、8。 | stroke-selection-dash-3.png | `ai:panel/Adobe Stroke Palette`、`ai:menu/Adobe Stroke Palette`、`ai:menu/undo` |
| AI-STROKE-030 | 间隙 3 为空 | 点 (207.33, 188.67)，Ctrl+A，输入 5，按 Enter | 显示 5 pt。序列为 12、7、4、2、8、5。 | stroke-selection-gap-3.png | `ai:panel/Adobe Stroke Palette`、`ai:menu/Adobe Stroke Palette`、`ai:menu/undo` |

## 输入、算式和焦点

每次重新以 D 的 2 pt 居中实线开始。单击指定编辑区，按 Ctrl+A。031 至 033 读取提交前的文本与提交后的描边属性。034 至 041 还在退出编辑前读取一次对象的描边。Tab 进入下一个编辑区后按 Enter 离开，不改第二个值。除最后一行外，每次都能以一次 Ctrl+Z 还原描边，重做名称均为重做描边。

| 编号 | 起始状态 | 操作 | 结果 | 本机截图 | 清单 ID |
|---|---|---|---|---|---|
| AI-STROKE-031 | 粗细 2 pt | 点粗细 (109.33, 47.33)，Ctrl+A，键入 9，按 Esc | 粗细变为 9 pt。编辑菜单显示还原描边。 | stroke-selection-width-esc.png | `ai:panel/Adobe Stroke Palette`、`ai:menu/Adobe Stroke Palette`、`ai:menu/undo` |
| AI-STROKE-032 | 粗细 2 pt | 点粗细 (109.33, 47.33)，Ctrl+A，键入 3+4，按 Enter | 计算后显示 7 pt，对象宽度属性为 7 pt。 | stroke-selection-width-arithmetic.png | `ai:panel/Adobe Stroke Palette`、`ai:menu/Adobe Stroke Palette`、`ai:menu/undo` |
| AI-STROKE-033 | 限制 10 | 点限制 (196.67, 100.67)，Ctrl+A，键入 6，按 Enter | 限制变为 6，粗细不变。 | stroke-selection-miter-enter.png | `ai:panel/Adobe Stroke Palette`、`ai:menu/Adobe Stroke Palette`、`ai:menu/undo` |
| AI-STROKE-034 | 粗细 2 pt | 点粗细 (109.33, 47.33)，Ctrl+A，键入 6，按 Esc | Esc 前对象仍为 2 pt。Esc 后编辑区失焦，对象变为 6 pt。 | stroke-selection-esc-six.png | `ai:panel/Adobe Stroke Palette`、`ai:menu/Adobe Stroke Palette`、`ai:menu/undo` |
| AI-STROKE-035 | 粗细 2 pt | 点粗细 (109.33, 47.33)，Ctrl+A，键入 5，按 Tab | Tab 前对象仍为 2 pt。Tab 后变为 5 pt，焦点移到限制框。 | stroke-selection-enter-tab.png | `ai:panel/Adobe Stroke Palette`、`ai:menu/Adobe Stroke Palette`、`ai:menu/undo` |
| AI-STROKE-036 | 粗细 2 pt | 点粗细 (109.33, 47.33)，Ctrl+A，按 ↑，再按 Enter | 按 ↑ 后立即显示 3 pt，对象也是 3 pt。Enter 后保持。 | stroke-selection-one-up.png | `ai:panel/Adobe Stroke Palette`、`ai:menu/Adobe Stroke Palette`、`ai:menu/undo` |
| AI-STROKE-037 | 粗细 2 pt | 点粗细 (109.33, 47.33)，Ctrl+A，按 ↓，再按 Enter | 按 ↓ 后立即显示 1 pt，对象也是 1 pt。Enter 后保持。 | stroke-selection-one-down.png | `ai:panel/Adobe Stroke Palette`、`ai:menu/Adobe Stroke Palette`、`ai:menu/undo` |
| AI-STROKE-038 | 粗细 2 pt | 点粗细 (109.33, 47.33)，Ctrl+A，按 Shift+↑，再按 Enter | 按 Shift+↑ 后从 2 pt 跳到 10 pt，Enter 后仍为 10 pt。 | stroke-selection-large-up.png | `ai:panel/Adobe Stroke Palette`、`ai:menu/Adobe Stroke Palette`、`ai:menu/undo` |
| AI-STROKE-039 | 粗细 2 pt | 点粗细 (109.33, 47.33)，Ctrl+A，键入 1in，按 Enter | 提交前对象仍为 2 pt。提交后显示 72 pt。 | stroke-selection-measurement.png | `ai:panel/Adobe Stroke Palette`、`ai:menu/Adobe Stroke Palette`、`ai:menu/undo` |
| AI-STROKE-040 | 粗细 2 pt | 点粗细 (109.33, 47.33)，Ctrl+A，键入 .5，按 Enter | 提交前对象仍为 2 pt。提交后显示 0.5 pt。 | stroke-selection-decimal.png | `ai:panel/Adobe Stroke Palette`、`ai:menu/Adobe Stroke Palette`、`ai:menu/undo` |
| AI-STROKE-041 | 粗细 2 pt | 点粗细 (109.33, 47.33)，Ctrl+A，按 Shift+↓，再按 Enter | 按 Shift+↓ 时框内为空，脚本读到描边关闭。Enter 后描边重新启用，仍为 2 pt。编辑菜单显示还原描边，未测此项的撤销步数。 | stroke-selection-large-down.png | `ai:panel/Adobe Stroke Palette`、`ai:menu/Adobe Stroke Palette` |

普通方向键和 Shift+方向键只从 2 pt 这一档起测。未据此推定其他档位的跳转规则。本次面板里的粗细框直接接收了以 Esc 结束的输入。
