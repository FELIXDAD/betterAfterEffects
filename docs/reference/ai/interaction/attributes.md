# 特性（Attributes）

Illustrator 2026 30.1.0（136R） · Windows 11 专业版 26200 x64 · 简体中文 · 3840 × 2160，150% · 2026-12-27

8 条实测。本轮测外观。尚未逐项验证菜单执行、输入边界、快捷键焦点和撤销。

实机截图量可见边界，原生编辑区按窗口矩形读数。坐标原点在浮窗左上，排除阴影。系统缩放从 150% 换算到 100%，所有尺寸、位置和拖量均为 px，按实测除以 1.5。画布缩放不参与换算。 [结构化数据](attributes.json) 另列各状态的原生输入区、横边线和可见内容分组。

## 复测

| 编号 | 起始状态 | 操作 | 结果 | 清单 ID |
|---|---|---|---|---|
| AI-ATTRIBUTES-001 | 单画板 RGB，1200 × 720 pt。画布 47.06%，未选图稿。 | 显示「特性」面板 | 232 × 88.67。面板处于紧凑状态，当前绘图属性有填色、无描边。 | `ai:panel/internal palettes posing as plug-in menus-attributes`、`ai:menu/internal palettes posing as plug-in menus-attributes` |
| AI-ATTRIBUTES-002 | 平常 | 从右下角向内拖动 (-160.67, -37.33) | 232 × 88.67。外框不变。指针仍是箭头。 | `ai:panel/internal palettes posing as plug-in menus-attributes` |
| AI-ATTRIBUTES-003 | 向内拖后 | 从右下角向外拖动 (181.33, 104.67) | 232 × 88.67。外框不变。指针仍是箭头。 | `ai:panel/internal palettes posing as plug-in menus-attributes` |
| AI-ATTRIBUTES-004 | 向外拖动测试结束后 | 单击标签栏最右的菜单按钮 | 按从上到下的顺序显示下表菜单。 | `ai:panel/internal palettes posing as plug-in menus-attributes` |
| AI-ATTRIBUTES-005 | 展开 | 右击标签栏，选折叠为图标 | 104 × 83.33。文档信息、特性自上而下排列。图标中心约 (20.67,38)、(20.67,66)，名称起于 x≈38.67，字高约 11.33。 | `ai:panel/internal palettes posing as plug-in menus-attributes` |
| AI-ATTRIBUTES-006 | 折叠 | 单击顶条双箭头 | 面板重新展开。 | `ai:panel/internal palettes posing as plug-in menus-attributes` |

子控件没有单独的清单 ID，操作关联所在面板。

## 外观

| 状态 | 外框宽 × 高 | 本机截图名 | 字段文字高度 |
|---|---|---|---|
| 平常 | 232 × 88.67 | attributes.png | 没读到 |
| 向内拖后 | 232 × 88.67 | attributes-min.png | 没读到 |
| 向外拖后 | 232 × 88.67 | attributes-wide.png | 没读到 |
| 折叠 | 104 × 83.33 | attributes-fold.png | 没读到 |

外框记作 W × H。控件位置按左、上、宽、高排列。只测到文字或图案的地方，尺寸指可见内容。

- 标签区先文档信息，后特性。活动标题左侧有上下小箭头，文字约 (84.67,20,24,11.33)。菜单 (214.67,23.33,10.67,7.33)。
- 主体从 y≈41.33 起。两只复选框在 (6.67,47.33)、(6.67,67.33)，边长各 12。文字从 x≈24 起，行距 20。叠印填充亮，叠印描边灰。两项都空。
- 标题区与内容区靠深浅底色分隔。两项之间无横线，底边在 y≈87.33，右边留空。缩放尝试没有露出更多字段。

实测常见界面色为 #323232、#262626、#191919、#232323、#242424、#1B1B1B。原生字段字号用字体高度表示。自绘标签的确切字号没看清。

## 面板菜单

同一行内按从上到下排列。每换一行，界面都有分隔线。

- 显示全部、显示注释（灰）

## 弹出菜单实测

单画板 RGB，1200 × 720 pt，画布 47.06%，未选图稿。浮窗外框 232 × 88.67。按系统 150% 实测值除以 1.5，以下单位均为 100% 下的 px。点击位置和菜单起点相对浮窗左上角。行矩形相对各自菜单，依次为左、上、宽、高。

系统菜单字体 Microsoft YaHei UI，Windows 在 144 dpi 下返回高度 18 物理 px，折合 12 px，字重 400。底色 #F9F9F9，主字 #000000，灰字 #9F9F9F，分隔线 #D7D7D7，外边 #E5E5E5。 英文为对照译名。带括号的字母记在助记键列，未按键。JSON 的 visible 另给文字、标记与分隔线的可见边界。

| 编号 | 起始状态 | 操作 | 结果 | 清单 ID |
|---|---|---|---|---|
| AI-ATTRIBUTES-007 | 特性，未选图稿 | 单击菜单按钮 (220, 27.33) | 155.33 × 50.67，2 项。1 项灰显，0 项勾选。 | `ai:panel/internal palettes posing as plug-in menus-attributes`、`ai:menu/internal palettes posing as plug-in menus-attributes` |
| AI-ATTRIBUTES-008 | 特性为活动标签，已收起菜单 | 右击当前标签 (93.33, 28) | 185.33 × 174.67，7 项。0 项灰显，1 项勾选。 | `ai:panel/internal palettes posing as plug-in menus-attributes`、`ai:menu/internal palettes posing as plug-in menus-attributes` |

### 面板菜单 / Panel Menu

本机 attributes-panel-menu.png。起点 (229.33, 20)，宽高 155.33 × 50.67。

| 行 | 中文 | 英文 | 状态 | 助记键 | 左、上、宽、高 |
|---|---|---|---|---|---|
| 1 | 显示全部 | Show All | 可用 | S | 2, 2, 151.33, 23.33 |
| 2 | 显示注释 | Show Note | 灰显 | N | 2, 25.33, 151.33, 23.33 |

### 标签右键菜单 / Tab Menu

本机 attributes-tab-menu.png。起点 (93.33, 28)，宽高 185.33 × 174.67。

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

## 控件定位

矩形从浮窗左上角起算，依次为左、上、宽、高。外框取边线，图案和文字取可见内容。系统 150% 换算至 100%，单位 px。英文为对照译名。仅凭图形不能确定功能的控件，按外观和次序区分。

- 未选对象，向内和向外拖动右下角后，三张面板截图的尺寸、逐像素颜色和原生文本区位置都相同。下表同时适用于平常、向内拖后和向外拖后。

| 控件 | 英文对照 | 测量区域 | 左、上、宽、高 | 初始显示 | 原生编辑区 |
|---|---|---|---|---|---|
| 叠印填充 | Overprint Fill | 外框 | 6.67, 47.33, 12, 12 | 亮，未勾 | — |
| 叠印描边 | Overprint Stroke | 外框 | 6.67, 67.33, 12, 12 | 灰显，未勾 | — |
