# 透明度（Transparency）

Illustrator 2026 30.1.0（136R） · Windows 11 专业版 26200 x64 · 简体中文 · 3840 × 2160，150% · 2026-12-27

38 条实测。已测展开、选择状态、输入失焦、混合值、蒙版建立与释放、剪切、反相、停用、链接菜单和撤销。未测全部混合模式、进入蒙版编辑、挖空组及拖动。

实机截图量可见边界，原生编辑区按窗口矩形读数。坐标原点在浮窗左上，排除阴影。系统缩放从 150% 换算到 100%，所有尺寸、位置和拖量均为 px，按实测除以 1.5。画布缩放不参与换算。 [结构化数据](transparency.json) 另列各状态的原生输入区、横边线和可见内容分组。

## 复测

| 编号 | 起始状态 | 操作 | 结果 | 清单 ID |
|---|---|---|---|---|
| AI-TRANSPARENCY-001 | 单画板 RGB，1200 × 720 pt。画布 47.06%，未选图稿。 | 显示「透明度」面板 | 233.33 × 147.33。上方正常、100%，下方无缩览图内容。新建蒙版的剪切默认选项在菜单中打勾，面板中的剪切框空且灰。 | `ai:panel/Adobe Transparency Palette Menu Item`、`ai:menu/Adobe Transparency Palette Menu Item` |
| AI-TRANSPARENCY-002 | 平常 | 从右下角向内拖动 (-162, -96) | 233.33 × 147.33。外框不变。指针仍是箭头。 | `ai:panel/Adobe Transparency Palette Menu Item` |
| AI-TRANSPARENCY-003 | 向内拖后 | 从右下角向外拖动 (181.33, 104.67) | 233.33 × 147.33。外框不变。指针仍是箭头。 | `ai:panel/Adobe Transparency Palette Menu Item` |
| AI-TRANSPARENCY-004 | 向外拖动测试结束后 | 单击标签栏最右的菜单按钮 | 按从上到下的顺序显示下表菜单。 | `ai:panel/Adobe Transparency Palette Menu Item` |
| AI-TRANSPARENCY-005 | 展开 | 右击标签栏，选折叠为图标 | 39.33 × 111.33。只显示描边、渐变、透明度三个图标。各中心约 x=20.67，y=37.33、65.33、94，图案边长约 17。 | `ai:panel/Adobe Transparency Palette Menu Item` |
| AI-TRANSPARENCY-006 | 折叠 | 单击顶条双箭头 | 面板重新展开。 | `ai:panel/Adobe Transparency Palette Menu Item` |

子控件没有单独的清单 ID，操作关联所在面板。

## 外观

| 状态 | 外框宽 × 高 | 本机截图名 | 字段文字高度 |
|---|---|---|---|
| 平常 | 233.33 × 147.33 | transparency.png | 12 |
| 向内拖后 | 233.33 × 147.33 | transparency-min.png | 12 |
| 向外拖后 | 233.33 × 147.33 | transparency-wide.png | 12 |
| 折叠 | 39.33 × 111.33 | transparency-fold.png | 没读到 |

外框记作 W × H。控件位置按左、上、宽、高排列。只测到文字或图案的地方，尺寸指可见内容。

- 同组标签为描边、渐变、透明度，活动标签名称起点 (102,20)，可见字高约 11.33。菜单 (216,23.33,10.67,7.33)。
- 正常混合模式下拉框 (6,46.67,85.33,20.67)，右侧倒三角。透明度标签从 x≈96.67 起。不透明度框 (157.33,46.67,69.33,20.67)，显示 100%，x≈208 后是右向展开箭头。
- 分隔线在 y≈73.33，左右各留 6。下方空白缩览区 (6,81.33,135.33,56)。制作蒙版按钮约 (144.67,79.33,72,21.33)。
- 剪切和反相蒙版均为空勾，框左 146，顶 106.67、126.67，各约 12 × 12，文字左≈162.67。制作蒙版与这两个复选框均灰。

实测常见界面色为 #323232、#262626、#2A2A2A、#393939、#191919、#2F2F2F。原生字段字号用字体高度表示。自绘标签的确切字号没看清。

原生编辑区字体为宋体。

平常状态的原生编辑区按从上到下、从左到右排列。

(158.67, 49.33, 46.67, 14.67)。

## 面板菜单

同一行内按从上到下排列。每换一行，界面都有分隔线。

- 隐藏缩览图、显示选项
- 建立不透明蒙版（灰）、释放不透明蒙版（灰）
- 停用不透明蒙版（灰）、取消链接不透明蒙版（灰）
- 新建不透明蒙版为剪切蒙版（勾选）、新建不透明蒙版为反相蒙版
- 页面隔离混合、页面挖空组

## 弹出菜单实测

单画板 RGB，1200 × 720 pt，画布 47.06%，未选图稿。侧边展开面板外框 233.33 × 137.33。按系统 150% 实测值除以 1.5，以下单位均为 100% 下的 px。点击位置和菜单起点相对侧边展开面板左上角。行矩形相对各自菜单，依次为左、上、宽、高。

系统菜单字体 Microsoft YaHei UI，Windows 在 144 dpi 下返回高度 18 物理 px，折合 12 px，字重 400。底色 #F9F9F9，主字 #000000，灰字 #9F9F9F，分隔线 #D7D7D7，外边 #E5E5E5。 英文为对照译名。带括号的字母记在助记键列，未按键。JSON 的 visible 另给文字、标记与分隔线的可见边界。

| 编号 | 起始状态 | 操作 | 结果 | 清单 ID |
|---|---|---|---|---|
| AI-TRANSPARENCY-007 | 透明度，未选图稿 | 单击菜单按钮 (221.33, 17.33) | 251.33 × 266.67，10 项。4 项灰显，1 项勾选。 | `ai:panel/Adobe Transparency Palette Menu Item`、`ai:menu/Adobe Transparency Palette Menu Item` |
| AI-TRANSPARENCY-008 | 透明度为活动标签，已收起菜单 | 右击当前标签 (116.67, 17.33) | 185.33 × 128，5 项。0 项灰显，1 项勾选。 | `ai:panel/Adobe Transparency Palette Menu Item`、`ai:menu/Adobe Transparency Palette Menu Item` |

### 面板菜单 / Panel Menu

本机 transparency-panel-menu.png。起点 (-38.67, 10.67)，宽高 251.33 × 266.67。

| 行 | 中文 | 英文 | 状态 | 助记键 | 左、上、宽、高 |
|---|---|---|---|---|---|
| 1 | 隐藏缩览图 | Hide Thumbnails | 可用 | T | 2, 2, 247.33, 23.33 |
| 2 | 显示选项 | Show Options | 可用 | O | 2, 25.33, 247.33, 23.33 |
| 3 | — | — | 分隔线 | — | 2, 48.67, 247.33, 7.33 |
| 4 | 建立不透明蒙版 | Make Opacity Mask | 灰显 | M | 2, 56, 247.33, 23.33 |
| 5 | 释放不透明蒙版 | Release Opacity Mask | 灰显 | R | 2, 79.33, 247.33, 23.33 |
| 6 | — | — | 分隔线 | — | 2, 102.67, 247.33, 7.33 |
| 7 | 停用不透明蒙版 | Disable Opacity Mask | 灰显 | A | 2, 110, 247.33, 23.33 |
| 8 | 取消链接不透明蒙版 | Unlink Opacity Mask | 灰显 | L | 2, 133.33, 247.33, 23.33 |
| 9 | — | — | 分隔线 | — | 2, 156.67, 247.33, 7.33 |
| 10 | 新建不透明蒙版为剪切蒙版 | New Opacity Masks Are Clipping | 可用、勾选 | C | 2, 164, 247.33, 23.33 |
| 11 | 新建不透明蒙版为反相蒙版 | New Opacity Masks Are Inverted | 可用 | N | 2, 187.33, 247.33, 23.33 |
| 12 | — | — | 分隔线 | — | 2, 210.67, 247.33, 7.33 |
| 13 | 页面隔离混合 | Page Isolates Blending | 可用 | I | 2, 218, 247.33, 23.33 |
| 14 | 页面挖空组 | Page Knockout Group | 可用 | K | 2, 241.33, 247.33, 23.33 |

### 标签右键菜单 / Tab Menu

本机 transparency-tab-menu.png。起点 (116.67, 17.33)，宽高 185.33 × 128。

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

| 控件 | 英文对照 | 测量区域 | 左、上、宽、高 | 初始显示 | 原生编辑区 |
|---|---|---|---|---|---|
| 混合模式 | Blending Mode | 外框 | 6, 46.67, 85.33, 20.67 | 正常 | — |
| 不透明度 | Opacity | 外框 | 157.33, 46.67, 69.33, 20.67 | 100% | 158.67, 49.33, 46.67, 14.67 |
| 展开不透明度 | Show opacity slider | 图案 | 214, 52.67, 4.67, 8 | 亮 | — |
| 缩览区 | Thumbnail area | 外框 | 6, 81.33, 135.33, 56 | 空 | — |
| 制作蒙版 | Make Mask | 外框 | 144.67, 79.33, 72, 21.33 | 灰显 | — |
| 剪切 | Clip | 外框 | 146, 106.67, 12, 12 | 灰显，未勾 | — |
| 反相蒙版 | Invert Mask | 外框 | 146, 126.67, 12, 12 | 灰显，未勾 | — |

## 右侧面板和选择状态

使用[选择工具图稿](selection.md)，另有两块空画板。A 为红色无描边矩形，D 是无填色、描边 2 pt 的矩形。两者混合模式均为正常。画布脚本缩放系数 1.89，折合约 88.94%。点击位置相对右侧透明度面板左上角，按系统 100% 的 px 表示，已将实测 150% 的位置除以 1.5。

| 编号 | 起始状态 | 操作 | 结果 | 本机截图 | 清单 ID |
|---|---|---|---|---|---|
| AI-TRANSPARENCY-009 | 单选 A，描边面板已展开 | 点同组透明度标签 (119.33, 16.67) | 面板 233.33 × 137.33。左缩览图显示红色矩形，右边是无蒙版图案。制作蒙版可用。 | transparency-selection-single.png | `ai:panel/Adobe Transparency Palette Menu Item`、`ai:menu/Adobe Transparency Palette Menu Item` |
| AI-TRANSPARENCY-010 | 单选 A | 点菜单 (221.33, 17.33)，选择显示选项 | 宽度不变，高度增加 46.67 到 184。下方出现三个未勾选的框。 | transparency-selection-more.png | `ai:panel/Adobe Transparency Palette Menu Item`、`ai:menu/Adobe Transparency Palette Menu Item` |
| AI-TRANSPARENCY-011 | 展开选项，单选 A | 点面板菜单 (221.33, 17.33) | 显示选项改为隐藏选项。建立不透明蒙版可用，释放、停用和取消链接仍灰显。 | transparency-selection-more-menu.png | `ai:panel/Adobe Transparency Palette Menu Item`、`ai:menu/Adobe Transparency Palette Menu Item` |
| AI-TRANSPARENCY-012 | 单选 A，选项展开 | 清空选区 | 缩览区留空，制作蒙版变灰。不透明度保留 100%。 | transparency-selection-empty.png | `ai:panel/Adobe Transparency Palette Menu Item`、`ai:menu/Adobe Transparency Palette Menu Item` |
| AI-TRANSPARENCY-013 | 无选区 | 同时选 A 和 D | 左侧缩览图中上方为 A，下方为 D。制作蒙版可用。不透明度显示 100%。 | transparency-selection-pair.png | `ai:panel/Adobe Transparency Palette Menu Item`、`ai:menu/Adobe Transparency Palette Menu Item` |
| AI-TRANSPARENCY-014 | 已选 A 和 D | 改为只选 D | 缩览图只保留无填色的矩形。制作蒙版可用。 | transparency-selection-stroke.png | `ai:panel/Adobe Transparency Palette Menu Item`、`ai:menu/Adobe Transparency Palette Menu Item` |
| AI-TRANSPARENCY-015 | 单选 D | 改为只选 A | 面板恢复到展开选项后的单选 A 状态。 | transparency-selection-single-return.png | `ai:panel/Adobe Transparency Palette Menu Item`、`ai:menu/Adobe Transparency Palette Menu Item` |

### 展开后的控件

单选 A。矩形为可见边线，复选框只量方框。英文为对照译名。两条深灰分隔线在 y 64 和 136.67，颜色均为 #2A2A2A。

| 控件 | 英文对照 | 左、上、宽、高 | 显示 |
|---|---|---|---|
| 混合模式 | Blending Mode | 5.33, 36.67, 86.67, 22 | 正常 |
| 不透明度 | Opacity | 156.67, 36.67, 70, 22 | 100% |
| 图稿缩览图 | Artwork thumbnail | 8.67, 74.67, 50, 50.67 | 红色矩形 |
| 蒙版缩览图 | Mask thumbnail | 88, 75.33, 50, 50 | 无蒙版图案 |
| 制作蒙版 | Make Mask | 144.67, 70, 72, 21.33 | 可用 |
| 剪切 | Clip | 144.67, 96.67, 12.67, 12.67 | 未选，灰显 |
| 反相蒙版 | Invert Mask | 144.67, 116.67, 12.67, 12.67 | 未选，灰显 |
| 隔离混合 | Isolate Blending | 6.67, 144, 12, 12 | 未选 |
| 挖空组 | Knockout Group | 77.33, 144, 12, 12 | 未选 |
| 不透明度和蒙版用来定义挖空形状 | Opacity and Mask Define Knockout Shape | 6.67, 164, 12, 12 | 未选 |

## 数值框与混合值

不透明度框内的文本和对象的实际属性分别读取。每次单击编辑区确认键盘焦点，按 Ctrl+A 后输入。画布对象的选区切换由脚本完成。

| 编号 | 起始状态 | 操作 | 结果 | 本机截图 | 清单 ID |
|---|---|---|---|---|---|
| AI-TRANSPARENCY-016 | 单选 A，100% | 点 (182, 47.33)，Ctrl+A，键入 40，按 Enter | 按 Enter 前对象已是 40%，框内文本为 40。按 Enter 后显示 40%。编辑菜单为还原不透明度。 | transparency-selection-forty.png | `ai:panel/Adobe Transparency Palette Menu Item`、`ai:menu/Adobe Transparency Palette Menu Item` |
| AI-TRANSPARENCY-017 | A 为 40%，D 为 100% | 把 D 加入选区 | 框内显示 0%。对象回读仍为 D 100%、A 40%。 | transparency-selection-mixed.png | `ai:panel/Adobe Transparency Palette Menu Item`、`ai:menu/Adobe Transparency Palette Menu Item` |
| AI-TRANSPARENCY-018 | A、D 混合选区 | 先用脚本改为只选 A，再按 Ctrl+Z 一次 | 回到 A、D 选区，框内仍是 0%。A 仍为 40%，D 仍为 100%。这一步包含脚本切换选区，不能据此判断输入 40 的单独撤销步数。 | transparency-selection-mixed-after-undo.png | `ai:panel/Adobe Transparency Palette Menu Item`、`ai:menu/Adobe Transparency Palette Menu Item` |

### 只选 A 时按键

把 A 的不透明度恢复为 100%，保持单选。分别读退出编辑前后的对象属性和框内文本。除输入 120 外，每项均按一次 Ctrl+Z，回到 100%。菜单依次显示还原不透明度、重做不透明度。

| 编号 | 起始状态 | 操作 | 结果 | 本机截图 | 清单 ID |
|---|---|---|---|---|---|
| AI-TRANSPARENCY-019 | 单选 A，100% | 点 (182, 47.33)，Ctrl+A，键入 65，按 Esc | 按 Esc 前对象已是 65%。Esc 后框内显示 65%，对象仍为 65%。 | transparency-selection-escape.png | `ai:panel/Adobe Transparency Palette Menu Item`、`ai:menu/Adobe Transparency Palette Menu Item`、`ai:menu/undo` |
| AI-TRANSPARENCY-020 | 单选 A，100% | 点 (182, 47.33)，Ctrl+A，按 ↓，再按 Enter | 方向键把对象和输入框切到 99%，Enter 后保持。 | transparency-selection-down.png | `ai:panel/Adobe Transparency Palette Menu Item`、`ai:menu/Adobe Transparency Palette Menu Item`、`ai:menu/undo` |
| AI-TRANSPARENCY-021 | 单选 A，100% | 点 (182, 47.33)，Ctrl+A，按 Shift+↓，再按 Enter | 立即降到 90%，Enter 后保持。 | transparency-selection-shift-down.png | `ai:panel/Adobe Transparency Palette Menu Item`、`ai:menu/Adobe Transparency Palette Menu Item`、`ai:menu/undo` |
| AI-TRANSPARENCY-022 | 单选 A，100% | 点 (182, 47.33)，Ctrl+A，键入 120，按 Enter | 按 Enter 前框内为 120，对象为 100%。按 Enter 后显示 100%。编辑菜单显示还原不透明度，未测这一步能否单独撤销。 | transparency-selection-high.png | `ai:panel/Adobe Transparency Palette Menu Item`、`ai:menu/Adobe Transparency Palette Menu Item` |
| AI-TRANSPARENCY-023 | 单选 A，100% | 点 (182, 47.33)，Ctrl+A，键入 63.5，按 Enter | 按 Enter 前，框内是 63.5，脚本读到 64%。按 Enter 后，框内显示 64%，对象属性为 63.5%。 | transparency-selection-decimal.png | `ai:panel/Adobe Transparency Palette Menu Item`、`ai:menu/Adobe Transparency Palette Menu Item`、`ai:menu/undo` |

## 建立、修改和释放不透明蒙版

A 在下，D 在上。两者都恢复为 100% 不透明度，边界分别是 (180, 140, 160, 100) 和 (180, 390, 160, 100) pt，两者没有相交。按文档路径集合读取数量。数量变少时另查蒙版缩览图和释放结果。

制作蒙版按钮在面板上。其它菜单命令先点面板右上角 (221.33, 17.33)。下表标注“菜单内”的点以弹出菜单左上角为原点。

| 编号 | 起始状态 | 操作 | 结果 | 本机截图 | 清单 ID |
|---|---|---|---|---|---|
| AI-TRANSPARENCY-024 | A、D 均为 100% | 同时选择 D 与 A | 左图为两个矩形，右侧未见独立蒙版缩览图。制作蒙版可用。 | transparency-selection-mask-start.png | `ai:panel/Adobe Transparency Palette Menu Item`、`ai:menu/Adobe Transparency Palette Menu Item` |
| AI-TRANSPARENCY-025 | 上方 D、下方 A 均已选 | 点制作蒙版 (178, 80) | 按钮变为释放。图稿缩览图有蓝框，右侧出现蒙版缩览图，两图之间是链条。剪切已勾选，反相蒙版未选。文档从 9 条路径变为 8 条，选区只有 A。还原建立不透明蒙版。 | transparency-selection-mask-made.png | `ai:panel/Adobe Transparency Palette Menu Item`、`ai:menu/Adobe Transparency Palette Menu Item` |
| AI-TRANSPARENCY-026 | 制作蒙版后 | 点面板菜单 (221.33, 17.33) | 建立不透明蒙版灰显。释放、停用、取消链接不透明蒙版均可用。 | transparency-selection-mask-made-menu.png | `ai:panel/Adobe Transparency Palette Menu Item`、`ai:menu/Adobe Transparency Palette Menu Item` |
| AI-TRANSPARENCY-027 | 蒙版已建立，剪切已选，反相未选 | 点剪切 (150.67, 102.67) | 勾选消失。右图原先的黑色背景变成浅色，可见 D 的轮廓。还原不透明蒙版剪切。按 Ctrl+Z 一次，恢复原选区和路径数。 | transparency-selection-clip.png | `ai:panel/Adobe Transparency Palette Menu Item`、`ai:menu/Adobe Transparency Palette Menu Item`、`ai:menu/undo` |
| AI-TRANSPARENCY-028 | 蒙版已建立，剪切已选，反相未选 | 点反相蒙版 (150.67, 123.33) | 反相蒙版勾选，剪切仍勾选。还原不透明蒙版反相。按 Ctrl+Z 一次，恢复原选区和路径数。 | transparency-selection-invert.png | `ai:panel/Adobe Transparency Palette Menu Item`、`ai:menu/Adobe Transparency Palette Menu Item`、`ai:menu/undo` |
| AI-TRANSPARENCY-029 | 刚撤销反相 | 菜单内点释放不透明蒙版 (125.33, 90.67) | 路径数量恢复到 9。选区重新包含 D 与 A，两个外框均与建立前相同。按钮变回制作蒙版，链条消失。还原释放不透明蒙版。 | transparency-selection-release.png | `ai:panel/Adobe Transparency Palette Menu Item`、`ai:menu/Adobe Transparency Palette Menu Item` |
| AI-TRANSPARENCY-030 | 释放后 | 点面板菜单 (221.33, 17.33) | 建立不透明蒙版恢复可用。释放、停用与取消链接均灰显。 | transparency-selection-release-menu.png | `ai:panel/Adobe Transparency Palette Menu Item`、`ai:menu/Adobe Transparency Palette Menu Item` |

## 停用、取消链接与逐步撤销

从上表释放后的状态继续。每次撤销都重读路径集合和选区。撤销释放、停用及取消链接后的三张图与第一次制作蒙版后的图逐像素相同。

| 编号 | 起始状态 | 操作 | 结果 | 本机截图 | 清单 ID |
|---|---|---|---|---|---|
| AI-TRANSPARENCY-031 | D、A 已选，蒙版已释放 | 按一次 Ctrl+Z | 恢复蒙版，选区回到 A，路径数回到 8。编辑菜单为重做释放不透明蒙版。 | transparency-selection-release-undo.png | `ai:panel/Adobe Transparency Palette Menu Item`、`ai:menu/Adobe Transparency Palette Menu Item`、`ai:menu/undo` |
| AI-TRANSPARENCY-032 | 已恢复蒙版 | 菜单内点停用不透明蒙版 (125.33, 121.33) | 右侧缩览图出现 #A90000 的红叉。链条和释放按钮仍在。路径数仍为 8，只有 A 被选中。还原停用不透明蒙版。 | transparency-selection-disable.png | `ai:panel/Adobe Transparency Palette Menu Item`、`ai:menu/Adobe Transparency Palette Menu Item` |
| AI-TRANSPARENCY-033 | 蒙版已停用 | 点面板菜单 (221.33, 17.33) | 原停用一行变为启用不透明蒙版，释放和取消链接仍可用。 | transparency-selection-disable-menu.png | `ai:panel/Adobe Transparency Palette Menu Item`、`ai:menu/Adobe Transparency Palette Menu Item` |
| AI-TRANSPARENCY-034 | 蒙版已停用 | 按一次 Ctrl+Z | 红叉消失。编辑菜单为重做停用不透明蒙版。 | transparency-selection-disable-undo.png | `ai:panel/Adobe Transparency Palette Menu Item`、`ai:menu/Adobe Transparency Palette Menu Item`、`ai:menu/undo` |
| AI-TRANSPARENCY-035 | 蒙版已启用，显示白色链条 | 菜单内点取消链接不透明蒙版 (125.33, 144.67) | 两图之间变成带斜线的灰链条。蒙版缩览图保留。还原取消链接不透明蒙版。 | transparency-selection-unlink.png | `ai:panel/Adobe Transparency Palette Menu Item`、`ai:menu/Adobe Transparency Palette Menu Item` |
| AI-TRANSPARENCY-036 | 刚取消链接 | 点面板菜单 (221.33, 17.33) | 原取消链接一行变为链接不透明蒙版，释放和停用仍可用。 | transparency-selection-unlink-menu.png | `ai:panel/Adobe Transparency Palette Menu Item`、`ai:menu/Adobe Transparency Palette Menu Item` |
| AI-TRANSPARENCY-037 | 蒙版没有链接 | 按一次 Ctrl+Z | 恢复白色链条。编辑菜单为重做取消链接不透明蒙版。 | transparency-selection-unlink-undo.png | `ai:panel/Adobe Transparency Palette Menu Item`、`ai:menu/Adobe Transparency Palette Menu Item`、`ai:menu/undo` |
| AI-TRANSPARENCY-038 | 仍为第一次建立的蒙版 | 按一次 Ctrl+Z | 回到建立前的 D、A 双选和 9 条路径。编辑菜单为重做建立不透明蒙版。 | transparency-selection-mask-made-undo.png | `ai:panel/Adobe Transparency Palette Menu Item`、`ai:menu/Adobe Transparency Palette Menu Item`、`ai:menu/undo` |
