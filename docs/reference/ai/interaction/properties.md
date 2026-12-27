# 属性（Properties）

Illustrator 2026 30.1.0（136R） · Windows 11 专业版 26200 x64 · 简体中文 · 3840 × 2160，150% · 2026-12-27

44 条实测。已实测未选、路径、组、文字、混合对象、六种形状和常用的省略号及下拉菜单。记录了填色弹层留在屏幕上的现象。未测生成入口、手输上下限及全部按钮的执行。

实机截图量可见边界，原生编辑区按窗口矩形读数。坐标原点在浮窗左上，排除阴影。系统缩放从 150% 换算到 100%，所有尺寸、位置和拖量均为 px，按实测除以 1.5。画布缩放不参与换算。 [结构化数据](properties.json) 另列各状态的原生输入区、横边线和可见内容分组。

## 复测

| 编号 | 起始状态 | 操作 | 结果 | 清单 ID |
|---|---|---|---|---|
| AI-PROPERTIES-001 | 单画板 RGB，1200 × 720 pt。画布 47.06%，未选图稿。 | 显示「属性」面板 | 252 × 501.33。当前显示文档及首选项。面板可以竖向拉高。 | `ai:panel/Adobe Property Palette`、`ai:menu/Adobe Property Palette` |
| AI-PROPERTIES-002 | 平常 | 从右下角向内拖动 (0, -449.33) | 252 × 501.33。外框不变。指针为竖向双箭头。 | `ai:panel/Adobe Property Palette` |
| AI-PROPERTIES-003 | 向内拖后 | 从右下角向外拖动 (0, 104.67) | 252 × 606.67。指针为竖向双箭头。 | `ai:panel/Adobe Property Palette` |
| AI-PROPERTIES-004 | 展开 | 右击标签栏，选折叠为图标 | 80 × 55.33。单行，图标中心 (21,38)，名称左 38.67，高约 11.33。 | `ai:panel/Adobe Property Palette` |
| AI-PROPERTIES-005 | 折叠 | 单击顶条双箭头 | 面板重新展开。 | `ai:panel/Adobe Property Palette` |

子控件没有单独的清单 ID，操作关联所在面板。

## 外观

| 状态 | 外框宽 × 高 | 本机截图名 | 字段文字高度 |
|---|---|---|---|
| 平常 | 252 × 501.33 | properties.png | 12 |
| 向内拖后 | 252 × 501.33 | properties-min.png | 12 |
| 向外拖后 | 252 × 606.67 | properties-wide.png | 12 |
| 折叠 | 80 × 55.33 | properties-fold.png | 没读到 |

外框记作 W × H。控件位置按左、上、宽、高排列。只测到文字或图案的地方，尺寸指可见内容。

- 顶栏单标签，名称 (10.67,20.67,24,11.33)，右端没有菜单图案。未选择对象状态行从 (10.67,52) 起。主要分隔线在 y≈74、201、239、277、344、483。
- 右下角显示竖向双箭头。普通和向内拖时右边有约 12 宽的滚动列，向外拖只变高，露出快速操作。右侧控件没有横向扩展。
- 文档标题在 (10.67,86)。单位框 (86,108,114.67,21.33) 显示点。画板框 (86,137.33,74.67,20.67) 为 1，旁边两只翻页箭头灰。编辑画板按钮约 (86,166,114.67,21.33)。
- 标尺与网格、参考线、对齐选项三行图案中心分别在 y≈220、258、296，每行三列中心 x≈107.33、137.33、167.33，节距 30。图案边长约 16，选中底框约 24。第二行左、右和第三行左为深底。
- 智能参考线偏好设置按钮约 (88.67,317,150,21.33)。首选项标题从 (10.67,354.67) 起，键盘增量框约 (74,375.33,59.33,21.33)，普通截图里值空，拉高时可读到 1 pt。
- 使用预览边界、缩放圆角、缩放描边和效果三只方框左 13.33、顶约 407、431、455，大小 12 × 12，均空。文字左 29.33。
- 拉高后的快速操作标题 y≈500。文档设置、首选项两按钮单排，左 10.67 和 129.33，顶 521.33，约 108.67 × 21.33。下一行有横跨两列的生成矢量入口，仅观察。

实测常见界面色为 #323232、#262626、#2A2A2A、#3E3E3E、#1F1F1F、#191919。原生字段字号用字体高度表示。自绘标签的确切字号没看清。

原生编辑区字体为宋体。

平常状态的原生编辑区按从上到下、从左到右排列。

(88, 139.33, 51.33, 15.33)、(76.67, 377.33, 54, 15.33)。

## 弹出菜单实测

单画板 RGB，1200 × 720 pt，画布 47.06%，未选图稿。侧边展开面板外框 252 × 810。按系统 150% 实测值除以 1.5，以下单位均为 100% 下的 px。点击位置和菜单起点相对侧边展开面板左上角。行矩形相对各自菜单，依次为左、上、宽、高。

系统菜单字体 Microsoft YaHei UI，Windows 在 144 dpi 下返回高度 18 物理 px，折合 12 px，字重 400。底色 #F9F9F9，主字 #000000，灰字 #9F9F9F，分隔线 #D7D7D7，外边 #E5E5E5。 英文为对照译名。带括号的字母记在助记键列，未按键。JSON 的 visible 另给文字、标记与分隔线的可见边界。

| 编号 | 起始状态 | 操作 | 结果 | 清单 ID |
|---|---|---|---|---|
| AI-PROPERTIES-006 | 属性为活动标签，右上未见菜单图案 | 右击当前标签 (22, 17.33) | 185.33 × 128，5 项。0 项灰显，1 项勾选。 | `ai:panel/Adobe Property Palette`、`ai:menu/Adobe Property Palette` |

### 标签右键菜单 / Tab Menu

本机 properties-tab-menu.png。起点 (22, 17.33)，宽高 185.33 × 128。

| 行 | 中文 | 英文 | 状态 | 助记键 | 左、上、宽、高 |
|---|---|---|---|---|---|
| 1 | 关闭 | Close | 可用 | — | 2, 2, 181.33, 23.33 |
| 2 | 关闭选项卡组 | Close Tab Group | 可用 | — | 2, 25.33, 181.33, 23.33 |
| 3 | — | — | 分隔线 | — | 2, 48.67, 181.33, 7.33 |
| 4 | 自动折叠图标面板 | Auto-Collapse Iconic Panels | 可用 | — | 2, 56, 181.33, 23.33 |
| 5 | 自动显示隐藏面板 | Auto-Show Hidden Panels | 可用、勾选 | — | 2, 79.33, 181.33, 23.33 |
| 6 | 用户界面首选项... | User Interface Preferences... | 可用 | — | 2, 102.67, 181.33, 23.33 |

## 改变选区

属性从右侧展开，顶栏另有库标签，外框 252 × 810。缩放仍按 150% 除以 1.5 换算，除路径几何外均为 100% 的 px。用脚本选择[普通路径和嵌套组](selection.md)。点文字设为 Label，24 pt，插入点按文档坐标 (803, 421) pt。未打开库或生成入口。

形状用真实工具创建。画布 47.06%，从画板白色区域左上角算起，在 (134, 282) 按下，向右下拖 (184, 72) 物理 px。系统 100% 对应起点 (89.33, 188)、位移 (122.67, 48)。保持系统 150%，单把画布折算到 100% 时，起点 (284.75, 599.25)、位移 (391, 153) 物理 px。六种形状分别核对了路径几何和撤销。

| 编号 | 起始状态 | 操作 | 结果 | 本机截图 | 清单 ID |
|---|---|---|---|---|---|
| AI-PROPERTIES-007 | 选择工具 | 单选 A | 路径。红填色，无描边。显示对齐。快速操作有四排。 | properties-selection-path.png | `ai:panel/Adobe Property Palette`、`ai:menu/Adobe Property Palette` |
| AI-PROPERTIES-008 | 选择工具 | 选 A 和 B | 路径。填色问号，描边无。多出路径查找器，快速操作可编组。 | properties-selection-two.png | `ai:panel/Adobe Property Palette`、`ai:menu/Adobe Property Palette` |
| AI-PROPERTIES-009 | 选择工具 | 单选 D | 路径。无填色，黑色描边 2 pt。快速操作与 A 相同。 | properties-selection-stroke.png | `ai:panel/Adobe Property Palette`、`ai:menu/Adobe Property Palette` |
| AI-PROPERTIES-010 | 选择工具 | 选 A 和 D | 路径。填色为问号，描边四角出现小问号，宽度留空。类型仍显示路径。 | properties-selection-mixed.png | `ai:panel/Adobe Property Palette`、`ai:menu/Adobe Property Palette` |
| AI-PROPERTIES-011 | 选择工具 | 选外层组 | 编组。填色问号，描边无。快速操作可以取消编组，仍有路径查找器。 | properties-selection-group.png | `ai:panel/Adobe Property Palette`、`ai:menu/Adobe Property Palette` |
| AI-PROPERTIES-012 | 选择工具 | 只选 24 pt 点文字 Label | 文字。黑填色，无描边。出现字符、段落、项目符号和编号。底部快速操作未显示全。 | properties-selection-type.png | `ai:panel/Adobe Property Palette`、`ai:menu/Adobe Property Palette` |
| AI-PROPERTIES-013 | 选择工具 | 选文字和 A | 混合对象。填色问号，描边无。字符和段落消失。可选编组、建立剪切蒙版。 | properties-selection-typemix.png | `ai:panel/Adobe Property Palette`、`ai:menu/Adobe Property Palette` |
| AI-PROPERTIES-014 | 未选图稿 | 用矩形工具按本节起点和位移拖动 | 矩形。有扩展形状，底部另见生成矢量。还原矩形，Ctrl+Z 一次移除。 | properties-selection-rectangle.png | `ai:panel/Adobe Property Palette`、`ai:menu/Adobe Property Palette`、`ai:tool/Adobe Rectangle Shape Tool`、`ai:menu/undo` |
| AI-PROPERTIES-015 | 未选图稿 | 用圆角矩形工具按本节起点和位移拖动 | 矩形。名称和快速操作均与矩形相同。没有四角半径框。还原圆角矩形，Ctrl+Z 一次移除。 | properties-selection-rounded.png | `ai:panel/Adobe Property Palette`、`ai:menu/Adobe Property Palette`、`ai:tool/Adobe Rounded Rectangle Tool`、`ai:menu/undo` |
| AI-PROPERTIES-016 | 未选图稿 | 用椭圆工具按本节起点和位移拖动 | 椭圆。有扩展形状，没有两只饼图角度框。还原椭圆，Ctrl+Z 一次移除。 | properties-selection-ellipse.png | `ai:panel/Adobe Property Palette`、`ai:menu/Adobe Property Palette`、`ai:tool/Adobe Ellipse Shape Tool`、`ai:menu/undo` |
| AI-PROPERTIES-017 | 未选图稿 | 用多边形工具按本节起点和位移拖动 | 多边形。有扩展形状，没有边数框。还原多边形，Ctrl+Z 一次移除。 | properties-selection-polygon.png | `ai:panel/Adobe Property Palette`、`ai:menu/Adobe Property Palette`、`ai:tool/Adobe Shape Construction Regular Polygon Tool`、`ai:menu/undo` |
| AI-PROPERTIES-018 | 未选图稿 | 用星形工具按本节起点和位移拖动 | 星形。有扩展形状，没有点数框和半径框。还原星形，Ctrl+Z 一次移除。 | properties-selection-star.png | `ai:panel/Adobe Property Palette`、`ai:menu/Adobe Property Palette`、`ai:tool/Adobe Shape Construction Star Tool`、`ai:menu/undo` |
| AI-PROPERTIES-019 | 未选图稿 | 用直线段工具按本节起点和位移拖动 | 直线。填色、描边均无。快速操作停在启动全局编辑。还原直线段，Ctrl+Z 一次移除。 | properties-selection-line.png | `ai:panel/Adobe Property Palette`、`ai:menu/Adobe Property Palette`、`ai:tool/Adobe Line Tool`、`ai:menu/undo` |

### 变换和外观的共用区域

| 选区 | X | Y | 宽 | 高 | 旋转 | 描边框 |
|---|---|---|---|---|---|---|
| 单选 A | 260 pt | -530 pt | 160 pt | 100 pt | 0° | 空 |
| 选 A 和 B | 380 pt | -510 pt | 400 pt | 140 pt | 0° | 空 |
| 单选 D | 260 pt | -280 pt | 160 pt | 100 pt | 0° | 2 pt |
| 选 A 和 D | 260 pt | -405 pt | 160 pt | 350 pt | 0° | 空 |
| 选外层组 | 645 pt | -280 pt | 330 pt | 100 pt | 0° | 空 |
| 只选 24 pt 点文字 Label | 828.0674 pt | -428.5122 pt | 50.1348 pt | 27.2158 pt | 0° | 空 |
| 选文字和 A | 516.5674 pt | -497.4521 pt | 673.1348 pt | 165.0957 pt | 0° | 空 |
| 矩形工具 | 218.5 pt | -405.75 pt | 167 pt | 68.5 pt | 0° | 空 |
| 圆角矩形工具 | 218.5 pt | -405.75 pt | 167 pt | 68.5 pt | 0° | 空 |
| 椭圆工具 | 218.5 pt | -405.75 pt | 167 pt | 68.5 pt | 0° | 空 |
| 多边形工具 | 135 pt | -440 pt | 334 pt | 357.7525 pt | 277.698° | 空 |
| 星形工具 | 130.8154 pt | -426.7918 pt | 342.3691 pt | 333.5719 pt | 247.698° | 空 |
| 直线段工具 | 218.5 pt | -405.75 pt | 167 pt | 68.5 pt | 337.698° | 空 |

- 左边界 x≈10.67。顶栏下类型文字 y≈42，第一条分隔线 y=64。变换 / Transform 位于 y≈76，九点框 (10.67, 108.67, 19.33, 19.33)。X 和 Y 编辑区在左列，宽高在右列。两列左边为 60 和 157.33，两行顶边为 97.33 和 123.33，大小 50 × 15.33。右边的比例链均断开。
- 旋转框 (55.33, 149.33, 32.67, 15.33)。水平翻转、垂直翻转图案中心约在 (158, 158.67)、(182.67, 158.67)。变换分区下边为 188.67。与[变换面板](transform.md)上方坐标和旋转数值逐项相同。
- 外观 / Appearance 至 y=360.67。填色 / Fill、描边 / Stroke、不透明度 / Opacity 图案左边约 10.67，中心高度约 233.33、262.67、291.33。三只图案边长约 17。描边宽度编辑区 (122, 254, 28.67, 16)。不透明度编辑区 (104, 283.33, 46.67, 15.33)，13 项均为 100%。下方 fx 图案始于 (8, 321.33)。
- 除纯文字外，对齐 / Align 在 y=360.67 至 444。对齐依据在左，随后六只按钮中心 x≈59、89.33、119.33、149.33、179.33、210，y≈408。复选和编组在 y=444 至 518 增加路径查找器 / Pathfinder。四个形状模式中心约为 (23.33, 490.67)、(54.67, 490.67)、(85.33, 490.67)、(116.67, 490.67)，右侧扩展为灰色。

### 快速操作 / Quick Actions

左右两列起点 x=10.67、129.33，宽约 108.67。跨列按钮宽约 227.33。边框为 #525252。下表按从上到下列出整排按钮，斜杠分隔同一排的左右按钮。启动全局编辑的下拉按钮另占最右约 22。

| 选区 | 逐排顶边 y | 按钮顺序 |
|---|---|---|
| A、D 分别单选 | 483.33, 514, 545.33, 576 | 偏移路径/重新着色 → 对齐像素网格/排列 → 启动全局编辑 → 生成式形状填充 |
| A+B、A+D | 557.33, 588, 619.33, 650 | 偏移路径/编组 → 重新着色 → 生成式形状填充 → 生成式扩展 |
| 外层组 | 557.33, 588, 619.33, 650, 681.33 | 偏移路径/取消编组 → 重新着色 → 启动全局编辑 → 生成式形状填充 → 生成式扩展 |
| 文字和 A | 557.33, 588, 619.33, 650 | 编组/重新着色 → 对齐像素网格/建立剪切蒙版 → Retype → 生成式扩展 |
| 矩形、圆角矩形 | 483.33, 514, 545.33, 576, 607.33, 638 | 偏移路径/扩展形状 → 排列/对齐像素网格 → 重新着色 → 启动全局编辑 → 生成式形状填充 → 生成矢量 |
| 椭圆、多边形、星形 | 483.33, 514, 545.33, 576, 607.33 | 偏移路径/扩展形状 → 排列/对齐像素网格 → 重新着色 → 启动全局编辑 → 生成式形状填充 |
| 直线 | 483.33, 514, 545.33, 576 | 偏移路径/扩展形状 → 排列/对齐像素网格 → 重新着色 → 启动全局编辑 |

按钮高约 20.67，竖向间隙约 10 到 10.67。中英文对照和每个矩形见 JSON。对齐像素网格和排列在工具创建的形状上互换顺序。文字另见下节。

### 选中点文字 / Point Type


| 编号 | 起始状态 | 操作 | 结果 | 本机截图 | 清单 ID |
|---|---|---|---|---|---|
| AI-PROPERTIES-020 | 点文字，滚动列位于顶端 | 指向右侧滚动列 (243.33, 594.67)，向下滚一格 | 编辑区整体上移 17.33。露出完整的创建轮廓和排列。向上滚一格回到原位置。 | properties-selection-type-down.png | `ai:panel/Adobe Property Palette`、`ai:menu/Adobe Property Palette` |

- 字符 / Character 在 y=360.67 至 516.67。字体为 Adobe 宋体 Std，字形为短横线。两个下拉框左 10.67，宽 220，高约 20.67。字号 24 pt，行距 (28.8 pt)。字偶间距自动，字距 0。四个编辑区左缘为 52 和 168.67，两排顶缘为 449.33 和 475.33。
- 段落 / Paragraph 至 y=600。七只按钮在 y≈564，中心 x≈23.33 到 210，左对齐深底。项目符号和编号 / Bullets and Numbering 至 y=666，两只图案和各自的下拉箭头位于左边。对齐至 y=748.67。快速操作首排顶边 788，滚一格后为 770.67。
- 首排为创建轮廓 / Create Outlines 和排列 / Arrange。右侧滚动列占 x≈239 到 251。所有文本操作针对选中整个文字对象的状态，未进入插入光标编辑。

## 省略号、下拉和快捷入口

点击及弹出位置均相对属性左上角，允许超出边框。各弹层中控件的坐标相对该层左上角。面板打开后移开指针读数。外观和填色的关闭行为单列。其余弹层查看后用 Esc 收回。填色之后的 fx 另在同版本、同一尺寸的测试文档中打开。菜单命令仅核对可见状态和名称，未执行。

| 编号 | 起始状态 | 操作 | 结果 | 本机截图 | 清单 ID |
|---|---|---|---|---|---|
| AI-PROPERTIES-021 | A | 点变换的省略号 (224.67, 178.67) | 从 (3.33, 186.67) 弹出 232 × 142。X 的 260 pt 自动全选。按 Esc 收回，焦点回到属性。 | properties-more-transform.png | `ai:panel/Adobe Property Palette`、`ai:menu/Adobe Property Palette`、`ai:panel/AdobeTransformObjects1` |
| AI-PROPERTIES-022 | A | 点外观的省略号 (219.33, 350.67) | 从 (-30, 262.67) 展开 242 × 182。出现外观、图形样式两个标签。按 Esc 后仍显示。点双箭头收回。 | properties-more-appearance.png | `ai:panel/Adobe Property Palette`、`ai:menu/Adobe Property Palette`、`ai:panel/Style Palette` |
| AI-PROPERTIES-023 | A | 点对齐的省略号 (224.67, 434) | 从 (-6.67, 442) 弹出 242 × 184。对齐画板处于深底。关键对象变灰。间距框 0 pt 灰显。 | properties-more-align.png | `ai:panel/Adobe Property Palette`、`ai:menu/Adobe Property Palette`、`ai:panel/AdobeAlignObjects2` |
| AI-PROPERTIES-024 | A+B | 点对齐的省略号 (224.67, 434) | 从 (-6.67, 442) 弹出 242 × 184。深底移到对齐所选对象。最右图案变亮。间距框仍灰。 | properties-more-align-two.png | `ai:panel/Adobe Property Palette`、`ai:menu/Adobe Property Palette`、`ai:panel/AdobeAlignObjects2` |
| AI-PROPERTIES-025 | A | 点对齐依据下拉 (35.33, 408) | 从 (10.67, 421.33) 弹出 112 × 66.67。对齐画板打勾，关键对象灰显。 | properties-more-relative.png | `ai:panel/Adobe Property Palette`、`ai:menu/Adobe Property Palette`、`ai:panel/AdobeAlignObjects2` |
| AI-PROPERTIES-026 | A+B | 点对齐依据下拉 (34.67, 408.67) | 从 (10.67, 421.33) 弹出 112 × 66.67。对齐所选对象打勾，三行都可用。 | properties-more-relative-two.png | `ai:panel/Adobe Property Palette`、`ai:menu/Adobe Property Palette`、`ai:panel/AdobeAlignObjects2` |
| AI-PROPERTIES-027 | A+B | 点路径查找器的省略号 (224.67, 506) | 从 (3.33, 514) 弹出 232 × 120。上排四个形状模式。扩展灰显。下排六个路径查找器按钮。 | properties-more-pathfinder.png | `ai:panel/Adobe Property Palette`、`ai:menu/Adobe Property Palette`、`ai:panel/AdobePathfinderPalette1` |
| AI-PROPERTIES-028 | A | 点排列 / Arrange (183.33, 523.33) | 从 (122, 524) 弹出 173.33 × 120.67。置于顶层、前移一层、后移一层、置于底层、发送至当前图层。五项都可用。未显示快捷键。 | properties-more-arrange.png | `ai:panel/Adobe Property Palette`、`ai:menu/Adobe Property Palette`、`ai:menu/sendToFront`、`ai:menu/sendForward`、`ai:menu/sendBackward`、`ai:menu/sendToBack`、`ai:menu/Selection Hat 2` |
| AI-PROPERTIES-029 | A | 点启动全局编辑右端箭头 (225.33, 556) | 从 (5.33, 565.33) 弹出 232 × 190。外观、大小未勾。已选所有画板，范围灰显。包含画布上的对象已勾。 | properties-more-global.png | `ai:panel/Adobe Property Palette`、`ai:menu/Adobe Property Palette`、`ai:menu/SmartEdit Menu Item` |
| AI-PROPERTIES-030 | 点文字 | 点字符省略号 (224, 506.67) | 从 (3.33, 514.67) 弹出 232 × 377.33。字体名全选。两只缩放框均显示 100%。 | properties-more-character.png | `ai:panel/Adobe Property Palette`、`ai:menu/Adobe Property Palette`、`ai:panel/internal palettes posing as plug-in menus-character` |
| AI-PROPERTIES-031 | 点文字 | 点段落省略号 (224, 590) | 从 (1.33, 598) 弹出 234 × 264。左对齐深底，左缩进框的 0 pt 全选。 | properties-more-paragraph.png | `ai:panel/Adobe Property Palette`、`ai:menu/Adobe Property Palette`、`ai:panel/internal palettes posing as plug-in menus-paragraph` |
| AI-PROPERTIES-032 | D | 点描边文字 (56.67, 262.67) | 从 (-139.33, 271.33) 弹出 232 × 320。粗细 2 pt 全选，限制 10，虚线未勾，配置文件等比。 | properties-more-stroke-edit.png | `ai:panel/Adobe Property Palette`、`ai:menu/Adobe Property Palette`、`ai:panel/Adobe Stroke Palette` |
| AI-PROPERTIES-033 | D | 点不透明度文字 (77.33, 291.33) | 从 (-141.33, 300.67) 弹出 234 × 164。正常，100% 全选。制作蒙版可用。 | properties-more-opacity.png | `ai:panel/Adobe Property Palette`、`ai:menu/Adobe Property Palette`、`ai:panel/Adobe Transparency Palette Menu Item` |
| AI-PROPERTIES-034 | D | 点描边框右箭头 (162.67, 262.67) | 从 (152.67, 272) 弹出 82 × 484.67。共 22 行。第 5 行 2 pt 为蓝字，左侧打勾。 | properties-more-stroke-width.png | `ai:panel/Adobe Property Palette`、`ai:menu/Adobe Property Palette`、`ai:panel/Adobe Stroke Palette` |
| AI-PROPERTIES-035 | D | 点不透明度框右箭头 (162.67, 290) | 从 (70.67, 302) 弹出 100 × 28。仅一条横滑轨。蓝色圆柄靠右。 | properties-more-opacity-slider.png | `ai:panel/Adobe Property Palette`、`ai:menu/Adobe Property Palette`、`ai:panel/Adobe Transparency Palette Menu Item` |
| AI-PROPERTIES-036 | A | 点填色色块 (19.33, 233.33) | 从 (-211.33, 242) 弹出 240 × 238。左上红色样本。右端有列表图案。按 Esc 后仍能看到色板。 | properties-more-fill.png | `ai:panel/Adobe Property Palette`、`ai:menu/Adobe Property Palette`、`ai:panel/Adobe Swatches Menu Item` |
| AI-PROPERTIES-037 | 填色色板仍打开 | 点属性对象名称右侧空白处 (162, 50.67) | 面板仍在。两次捕获的色板区域逐像素相同。 | properties-more-fill-after.png | `ai:panel/Adobe Property Palette`、`ai:menu/Adobe Property Palette`、`ai:panel/Adobe Swatches Menu Item` |
| AI-PROPERTIES-038 | 色板仍打开 | 再次点原填色色块 (19.33, 233.33) | 1.1 秒后同一弹层仍在，焦点回到此层。只按窗口标识和焦点判断，图取点击前。 | properties-more-fill-after.png | `ai:panel/Adobe Property Palette`、`ai:menu/Adobe Property Palette`、`ai:panel/Adobe Swatches Menu Item` |
| AI-PROPERTIES-039 | A 仍处于选中状态，色板已打开 | 点画板空白 (903, 617)，画布 47.06%，物理 px | 选区为零。色板区域像素完全相同。系统 100% 对应 (602, 411.33)，单把画布换到 100% 对应 (1918.88, 1311.13) 物理 px。 | properties-more-fill-after.png | `ai:panel/Adobe Property Palette`、`ai:menu/Adobe Property Palette`、`ai:panel/Adobe Swatches Menu Item` |
| AI-PROPERTIES-040 | 无选区，色板仍在 | 点属性顶栏双箭头 (240, 17.33) | 属性收起。色板仍在。将焦点切回色板按 Esc，仍可见。 | properties-more-fill-collapsed.png | `ai:panel/Adobe Property Palette`、`ai:menu/Adobe Property Palette`、`ai:panel/Adobe Swatches Menu Item` |
| AI-PROPERTIES-041 | 属性已收起 | 给色板窗口发正常关闭请求 | 色板窗口仍在。按窗口可见状态核对，图取操作前。 | properties-more-fill-collapsed.png | `ai:panel/Adobe Property Palette`、`ai:menu/Adobe Property Palette`、`ai:panel/Adobe Swatches Menu Item` |
| AI-PROPERTIES-042 | 只打开测试文档 | 不保存，关闭测试文档 | 文档数归零。同一个色板窗口仍可见。没有截取起始页。图取关闭文档前。 | properties-more-fill-collapsed.png | `ai:panel/Adobe Property Palette`、`ai:menu/Adobe Property Palette`、`ai:panel/Adobe Swatches Menu Item` |
| AI-PROPERTIES-043 | 零文档，仍有色板 | 重新建立同样的 1200 × 720 pt 测试文档 | 同一色板窗口仍在。随后关闭测试文档并正常退出应用。图取此前的同一弹层。 | properties-more-fill-collapsed.png | `ai:panel/Adobe Property Palette`、`ai:menu/Adobe Property Palette`、`ai:panel/Adobe Swatches Menu Item` |
| AI-PROPERTIES-044 | A，重新打开属性 | 点 fx / Effects (13.33, 328.67) | 从 (1.33, 338) 弹出 178.67 × 524.67。两组灰色标题，17 行带子菜单，3 行直接命令。右端只显示子菜单箭头。 | properties-more-effects.png | `ai:panel/Adobe Property Palette`、`ai:menu/Adobe Property Palette`、`ai:menu/#-2147483614`、`ai:menu/Live Rasterize`、`ai:menu/Live Trim Marks`、`ai:menu/#-2147483626`、`ai:menu/Live PSAdapter_plugin_GEfc` |

- 变换弹层。九点定位器 (6, 30, 19.33, 19.33)。X、Y 编辑区左缘 55.33，宽、高左缘 142。两排顶边 19.33、45.33。旋转和倾斜均 0°。分隔线 y≈95。下方缩放圆角、缩放描边和效果各有一只 12 × 12 空框。右上有列表图案。没有独立标题栏。
- 外观面板。路径在首行，红色样本在左。下方依次是描边无、填色红和不透明度默认值。前两行有眼睛和展开箭头。底边六个按钮，右侧新建和删除为灰色。另见[外观](appearance.md)。
- 对齐弹层。对齐对象 / Align Objects 在第一排，分布对象 / Distribute Objects 在第二排。图案中心 y≈49、107，x≈18、54.67、91.33、150.67、187.33、223.33。左下分布间距 / Distribute Spacing，右下对齐依据 / Align To。分隔线在 y≈68、126。对齐依据下拉独立打开为三行，文字约从 x=21.33 开始。
- 路径查找器弹层。形状模式 / Shape Modes 图案中心 x≈19、55.33、91、128，y≈49。扩展 / Expand (152, 38.67, 74, 20.67)。下排图案中心 x≈22、59、96、133、171、209，y≈100。图案与[路径查找器](pathfinder.md)对照。
- 排列菜单。五行宽均 169.33，高 23.33，从 (2, 2) 起。底色 #F9F9F9，黑字。全局编辑选项顶部有结果 / Results 一行。匹配 / Match 的外观和大小为空框，左缘 6.67。下方选中选择 / Select，画板下拉框 (80, 117.33, 86, 20.67)。范围 / Range 框为空，包含画布上的对象 / Include Objects on Canvas 为蓝色勾选。
- 字符弹层宽 232，顶端两行字体和字形。字号和行距、垂直和水平缩放、字偶间距和字距三排文本框左 x≈47.33、165.33，顶 y=78、104、130。再往下依次为字符前后间距相关设置、基线偏移 0 pt、旋转 0°、六只字形样式按钮、英语（美国）、锐利。对齐字形在最下方，六只按钮中间分组。完整字段与缩放前后位置见 JSON。
- 段落弹层最上七只对齐按钮，下一排是两种列表。左右缩进、首行缩进、段前和段后间距均为 0 pt。编辑区列左 x≈47.33、165.33，行顶 y≈95.33、121.33、154。避头尾集和标点挤压集均为无，连字未勾。
- 描边弹层的端点、边角、对齐描边各有三只图案，左起第一只为深底。虚线选项下六框空且灰显。箭头两端均无，缩放各为 100% 且灰显，链断开。两种对齐选项与底部翻转按钮灰显。
- 描边粗细菜单不同于描边弹层。每行步距 22，依次为 0.25、0.5、0.75、1、2、3、4、5、6、7、8、9、10、12、14、16、18、20、40、60、80、100 pt。实测为预设数值，手输上下限没测。
- 不透明度弹层两张预览框分别显示路径和无蒙版。剪切、反相蒙版灰显。隔离混合、挖空组、不透明度和蒙版用于定义挖空形状均为空框。小滑轨宽 100，高 28，滑柄中心约 (86, 14)，直径约 12。

### 编辑区名称和数值

弹层编辑区以各自弹层的左上角为原点。四列依次为左、上、宽、高。数值为空时仍保留位置，灰显不表示最小值。英文为控件对照译名。

| 入口 | 编辑区 | 左、上、宽、高 | 打开时的值 |
|---|---|---|---|
| 变换 | X | 55.33, 19.33, 51.33, 14.67 | 260 pt |
| 变换 | 宽 / Width | 142, 19.33, 52, 14.67 | 160 pt |
| 变换 | Y | 55.33, 45.33, 51.33, 14.67 | -530 pt |
| 变换 | 高 / Height | 142, 45.33, 52, 14.67 | 100 pt |
| 变换 | 旋转 / Rotate | 54, 71.33, 34, 14.67 | 0° |
| 变换 | 倾斜 / Shear | 135.33, 71.33, 33.33, 14.67 | 0° |
| 对齐 | 分布间距 / Distribute Spacing | 88, 157.33, 34, 14.67 | 0 pt |
| 全局编辑选项 | 范围 / Range | 84, 146, 78.67, 14.67 | 空 |
| 字符 | 字体 / Font Family | 9.33, 19.33, 180.67, 14.67 | Adobe 宋体 Std |
| 字符 | 字号 / Font Size | 47.33, 78, 39.33, 14.67 | 24 pt |
| 字符 | 行距 / Leading | 165.33, 78, 39.33, 14.67 | (28.8 pt) |
| 字符 | 垂直缩放 / Vertical Scale | 47.33, 104, 39.33, 14.67 | 100% |
| 字符 | 水平缩放 / Horizontal Scale | 165.33, 104, 39.33, 14.67 | 100% |
| 字符 | 字偶间距 / Kerning | 47.33, 130, 39.33, 14.67 | 自动 |
| 字符 | 字距 / Letter Spacing | 165.33, 130, 39.33, 14.67 | 0 |
| 字符 | 字符间距百分比 / Tsume | 47.33, 163.33, 39.33, 14.67 | 0% |
| 字符 | 基线偏移 / Baseline Shift | 47.33, 222, 39.33, 14.67 | 0 pt |
| 字符 | 旋转 / Character Rotation | 165.33, 222, 39.33, 14.67 | 0° |
| 段落 | 左缩进 / Left Indent | 47.33, 95.33, 59.33, 14.67 | 0 pt |
| 段落 | 右缩进 / Right Indent | 165.33, 95.33, 59.33, 14.67 | 0 pt |
| 段落 | 首行缩进 / First Line Indent | 47.33, 121.33, 59.33, 14.67 | 0 pt |
| 段落 | 段前间距 / Space Before | 47.33, 154, 59.33, 14.67 | 0 pt |
| 段落 | 段后间距 / Space After | 165.33, 154, 59.33, 14.67 | 0 pt |
| 描边 | 粗细 / Weight | 86, 9.33, 46.67, 14.67 | 2 pt |
| 描边 | 限制 / Miter Limit | 181.33, 62, 32.67, 14.67 | 10 |
| 描边 | 虚线 / Dash 1 | 9.33, 150, 27.33, 14.67 | 空 |
| 描边 | 间隙 / Gap 1 | 46, 150, 28, 14.67 | 空 |
| 描边 | 虚线 / Dash 2 | 83.33, 150, 27.33, 14.67 | 空 |
| 描边 | 间隙 / Gap 2 | 120, 150, 28, 14.67 | 空 |
| 描边 | 虚线 / Dash 3 | 157.33, 150, 27.33, 14.67 | 空 |
| 描边 | 间隙 / Gap 3 | 194, 150, 28, 14.67 | 空 |
| 描边 | 起点缩放 / Start Scale | 86, 229.33, 34, 14.67 | 100% |
| 描边 | 终点缩放 / End Scale | 149.33, 229.33, 33.33, 14.67 | 100% |
| 不透明度 | 不透明度 / Opacity | 159.33, 19.33, 46.67, 14.67 | 100% |

### 填色色板在收起后的状态

- 色板宽 240，高 238。左上样本约 (6.67, 16.67, 28.67, 28.67)。上方四个标签从 (65.33, 16) 起，步距约 28。第一项为深底。右上有列表图案。最近使用的颜色一排始于 (7.33, 77.33)，色板磁贴从 (7.33, 125.33) 起，步距 14。底部依次可见库、箭头、网格下拉、列表、文件夹、新建和删除图案。未取用最近颜色或库的内容。
- 本轮填色弹层与其他弹层的收起行为不同。Esc 后色板仍在。测量间切换过应用并恢复过前台，未排除焦点切换的影响。只记录这一轮可见状态。后几项在没有新截图时使用先前的色板图示意，逐项说明依据。
- 选色、选项页切换和另一个描边色块暂未测。

### fx 菜单

以下是属性面板内部的一级菜单。两组风格化对应不同子菜单。这里没有应用上一个效果、上一个效果和文档栅格效果设置。主菜单各级另见[效果菜单](menu-effect.md)。

| 中文 | 英文 | 状态 | 左、上、宽、高 |
|---|---|---|---|
| Illustrator 效果 | Illustrator Effects | 灰色标题 | 2, 2, 174.67, 23.33 |
| 3D 和材质 | 3D and Materials | 子菜单 | 2, 25.33, 174.67, 23.33 |
| SVG 滤镜 | SVG Filters | 子菜单 | 2, 48.67, 174.67, 23.33 |
| 变形 | Warp | 子菜单 | 2, 72, 174.67, 23.33 |
| 扭曲和变换 | Distort & Transform | 子菜单 | 2, 95.33, 174.67, 23.33 |
| 栅格化... | Rasterize... | 可用 | 2, 118.67, 174.67, 23.33 |
| 裁剪标记 | Crop Marks | 可用 | 2, 142, 174.67, 23.33 |
| 路径 | Path | 子菜单 | 2, 165.33, 174.67, 23.33 |
| 路径查找器 | Pathfinder | 子菜单 | 2, 188.67, 174.67, 23.33 |
| 转换为形状 | Convert to Shape | 子菜单 | 2, 212, 174.67, 23.33 |
| 风格化 | Stylize | 子菜单 | 2, 235.33, 174.67, 23.33 |
| — | — | 分隔线 | 2, 258.67, 174.67, 7.33 |
| Photoshop 效果 | Photoshop Effects | 灰色标题 | 2, 266, 174.67, 23.33 |
| 效果画廊... | Effect Gallery... | 可用 | 2, 289.33, 174.67, 23.33 |
| 像素化 | Pixelate | 子菜单 | 2, 312.67, 174.67, 23.33 |
| 扭曲 | Distort | 子菜单 | 2, 336, 174.67, 23.33 |
| 模糊 | Blur | 子菜单 | 2, 359.33, 174.67, 23.33 |
| 画笔描边 | Brush Strokes | 子菜单 | 2, 382.67, 174.67, 23.33 |
| 素描 | Sketch | 子菜单 | 2, 406, 174.67, 23.33 |
| 纹理 | Texture | 子菜单 | 2, 429.33, 174.67, 23.33 |
| 艺术效果 | Artistic | 子菜单 | 2, 452.67, 174.67, 23.33 |
| 视频 | Video | 子菜单 | 2, 476, 174.67, 23.33 |
| 风格化 | Stylize | 子菜单 | 2, 499.33, 174.67, 23.33 |
