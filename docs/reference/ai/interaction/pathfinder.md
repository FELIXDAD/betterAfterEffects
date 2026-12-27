# 路径查找器（Pathfinder）

Illustrator 2026 30.1.0（136R） · Windows 11 专业版 26200 x64 · 简体中文 · 3840 × 2160，150% · 2026-12-27

51 条实测。已测选区、菜单状态、十个普通按钮、四个 Alt 组合、单选和多选建立复合形状、释放、两种扩展入口及撤销。重复命令仅看名称和可用性。未测同色合并和无效选区提示。

实机截图量可见边界，原生编辑区按窗口矩形读数。坐标原点在浮窗左上，排除阴影。系统缩放从 150% 换算到 100%，所有尺寸、位置和拖量均为 px，按实测除以 1.5。画布缩放不参与换算。 [结构化数据](pathfinder.json) 另列各状态的原生输入区、横边线和可见内容分组。

## 复测

| 编号 | 起始状态 | 操作 | 结果 | 清单 ID |
|---|---|---|---|---|
| AI-PATHFINDER-001 | 单画板 RGB，1200 × 720 pt。画布 47.06%，未选图稿。 | 显示「路径查找器」面板 | 232 × 150.67。两排图案都亮。扩展按钮灰显。 | `ai:panel/AdobePathfinderPalette1`、`ai:menu/AdobePathfinderPalette1` |
| AI-PATHFINDER-002 | 平常 | 从右下角向内拖动 (-160.67, -99.33) | 232 × 150.67。外框不变。指针仍是箭头。 | `ai:panel/AdobePathfinderPalette1` |
| AI-PATHFINDER-003 | 向内拖后 | 从右下角向外拖动 (181.33, 104.67) | 232 × 150.67。外框不变。指针仍是箭头。 | `ai:panel/AdobePathfinderPalette1` |
| AI-PATHFINDER-004 | 向外拖动测试结束后 | 单击标签栏最右的菜单按钮 | 按从上到下的顺序显示下表菜单。 | `ai:panel/AdobePathfinderPalette1` |
| AI-PATHFINDER-005 | 展开 | 右击标签栏，选折叠为图标 | 116 × 111.33。组内从上到下为变换、对齐、路径查找器。三行图标中心约 x=21，y=38、66、94，图标约 15 × 15。名称从 x=38 起，字高约 11。 | `ai:panel/AdobePathfinderPalette1` |
| AI-PATHFINDER-006 | 折叠 | 单击顶条双箭头 | 面板重新展开。 | `ai:panel/AdobePathfinderPalette1` |

子控件没有单独的清单 ID，操作关联所在面板。

## 外观

| 状态 | 外框宽 × 高 | 本机截图名 | 字段文字高度 |
|---|---|---|---|
| 平常 | 232 × 150.67 | pathfinder.png | 没读到 |
| 向内拖后 | 232 × 150.67 | pathfinder-min.png | 没读到 |
| 向外拖后 | 232 × 150.67 | pathfinder-wide.png | 没读到 |
| 折叠 | 116 × 111.33 | pathfinder-fold.png | 没读到 |

外框记作 W × H。控件位置按左、上、宽、高排列。只测到文字或图案的地方，尺寸指可见内容。

- 上方三个标签依次为变换、对齐、路径查找器。活动文字 (98.67,20.67,60,10.67)，菜单 (214.67,23.33,10.67,7.33)。主体从 y≈41.33 起。
- 形状模式标题左 6，顶 48，字高约 11.33。联集、减去顶层、交集、差集四个图案各约 14 × 14，中心 y≈79.33，x≈19、55、91、127.33。扩展按钮 (151.33,69.33,74.67,20)，灰底 #393939。
- 路径查找器标题在 (6,99.33)，上下两组靠留白区分。分割、修边、合并、裁切、轮廓、减去后方对象由左向右，图案约 14 × 14，中心 y≈130.33，x≈21.33、59、95.33、133、171、209。图案亮部 #B6B6B6。

实测常见界面色为 #323232、#262626、#393939、#B6B6B6、#191919、#232323。原生字段字号用字体高度表示。自绘标签的确切字号没看清。

## 面板菜单

同一行内按从上到下排列。每换一行，界面都有分隔线。

- 陷印...
- 重复路径查找器（灰）、路径查找器选项...
- 建立复合形状（灰）、释放复合形状（灰）、扩展复合形状（灰）

## 弹出菜单实测

单画板 RGB，1200 × 720 pt，画布 47.06%，未选图稿。浮窗外框 232 × 150.67。按系统 150% 实测值除以 1.5，以下单位均为 100% 下的 px。点击位置和菜单起点相对浮窗左上角。行矩形相对各自菜单，依次为左、上、宽、高。

系统菜单字体 Microsoft YaHei UI，Windows 在 144 dpi 下返回高度 18 物理 px，折合 12 px，字重 400。底色 #F9F9F9，主字 #000000，灰字 #9F9F9F，分隔线 #D7D7D7，外边 #E5E5E5。 英文为对照译名。带括号的字母记在助记键列，未按键。JSON 的 visible 另给文字、标记与分隔线的可见边界。

| 编号 | 起始状态 | 操作 | 结果 | 清单 ID |
|---|---|---|---|---|
| AI-PATHFINDER-007 | 路径查找器，未选图稿 | 单击菜单按钮 (220, 27.33) | 196.67 × 158.67，6 项。4 项灰显，0 项勾选。 | `ai:panel/AdobePathfinderPalette1`、`ai:menu/AdobePathfinderPalette1` |
| AI-PATHFINDER-008 | 路径查找器为活动标签，已收起菜单 | 右击当前标签 (128, 28) | 185.33 × 174.67，7 项。0 项灰显，1 项勾选。 | `ai:panel/AdobePathfinderPalette1`、`ai:menu/AdobePathfinderPalette1` |

### 面板菜单 / Panel Menu

本机 pathfinder-panel-menu.png。起点 (229.33, 20)，宽高 196.67 × 158.67。

| 行 | 中文 | 英文 | 状态 | 助记键 | 左、上、宽、高 |
|---|---|---|---|---|---|
| 1 | 陷印... | Trap... | 可用 | T | 2, 2, 192.67, 23.33 |
| 2 | — | — | 分隔线 | — | 2, 25.33, 192.67, 7.33 |
| 3 | 重复路径查找器 | Repeat Pathfinder | 灰显 | — | 2, 32.67, 192.67, 23.33 |
| 4 | 路径查找器选项... | Pathfinder Options... | 可用 | P | 2, 56, 192.67, 23.33 |
| 5 | — | — | 分隔线 | — | 2, 79.33, 192.67, 7.33 |
| 6 | 建立复合形状 | Make Compound Shape | 灰显 | M | 2, 86.67, 192.67, 23.33 |
| 7 | 释放复合形状 | Release Compound Shape | 灰显 | C | 2, 110, 192.67, 23.33 |
| 8 | 扩展复合形状 | Expand Compound Shape | 灰显 | E | 2, 133.33, 192.67, 23.33 |

### 标签右键菜单 / Tab Menu

本机 pathfinder-tab-menu.png。起点 (128, 28)，宽高 185.33 × 174.67。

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

## 选区与可用性

用[选择工具测试图稿](selection.md)。主面板浮窗为 232 × 150.67，点击位置从浮窗左上角计算，以系统 100% 的 px 表示。图稿和按钮分开检查。面板是否亮起按截图判断，菜单是否可用读原生菜单的禁用标志。

| 编号 | 起始状态 | 操作 | 结果 | 本机截图 | 清单 ID |
|---|---|---|---|---|---|
| AI-PATHFINDER-009 | 选择工具，打开路径查找器 | 清空选区 | 两排图案亮，扩展灰显。 | pathfinder-selection-empty.png | `ai:panel/AdobePathfinderPalette1`、`ai:menu/AdobePathfinderPalette1` |
| AI-PATHFINDER-010 | 选择工具，打开路径查找器 | 单选 A | 两排图案亮，扩展灰显。面板像素与未选时相同。 | pathfinder-selection-single.png | `ai:panel/AdobePathfinderPalette1`、`ai:menu/AdobePathfinderPalette1` |
| AI-PATHFINDER-011 | 选择工具，打开路径查找器 | 选 A+B | 两排图案亮，扩展灰显。面板像素与未选时相同。 | pathfinder-selection-pair.png | `ai:panel/AdobePathfinderPalette1`、`ai:menu/AdobePathfinderPalette1` |
| AI-PATHFINDER-012 | 选择工具，打开路径查找器 | 选 A+B+C | 两排图案亮，扩展灰显。面板像素与未选时相同。 | pathfinder-selection-three.png | `ai:panel/AdobePathfinderPalette1`、`ai:menu/AdobePathfinderPalette1` |
| AI-PATHFINDER-013 | 选择工具，打开路径查找器 | 单选外层组 Outer | 两排图案亮，扩展灰显。面板像素与未选时相同。 | pathfinder-selection-group.png | `ai:panel/AdobePathfinderPalette1`、`ai:menu/AdobePathfinderPalette1` |
| AI-PATHFINDER-014 | 单选 A | 点面板菜单 (220, 27.33) | 196.67 × 158.67。相对未选状态，建立复合形状可用。 | pathfinder-selection-single-menu.png | `ai:panel/AdobePathfinderPalette1`、`ai:menu/AdobePathfinderPalette1` |
| AI-PATHFINDER-015 | 选 A+B | 点面板菜单 (220, 27.33) | 196.67 × 158.67。相对未选状态，建立复合形状可用。 | pathfinder-selection-pair-menu.png | `ai:panel/AdobePathfinderPalette1`、`ai:menu/AdobePathfinderPalette1` |

## 两个矩形相交时的十个按钮

仍用 1200 × 720 pt 画板，画布 47.06%。将上方蓝色 B 移到 (260, 180, 100, 140)，下方红色 A 留在 (180, 140, 160, 100)。位置从画板左上角算，向右、向下为正。四个数依次为左、上、宽、高，单位 pt。两者均无描边。重叠区为 (260, 180, 80, 60)。

每次先选 A+B，点按钮，再打开面板菜单读状态。收起菜单后按 Ctrl+Z 一次，核实两条原路径的位置和尺寸、文档路径数回到起点。按钮坐标相对面板，按 100% 的 px 记。两排按钮在清单内没有单独 ID。同名效果另见[效果索引](effects-index.md)。

表中组后按脚本返回顺序列子路径。除轮廓外，读到的路径均无描边。JSON 另列各点、色值、路径闭合状态、父子层级、还原与重做名称。

| 编号 | 起始状态 | 操作 | 结果 | 本机截图 | 清单 ID |
|---|---|---|---|---|---|
| AI-PATHFINDER-016 | 相交的 A+B | 单击联集 / Unite (18.67, 79.33) | 蓝色填充，闭合 8 点 (180, 140, 180, 180)。扩展灰显。还原相加。 | pathfinder-selection-button1.png | `ai:panel/AdobePathfinderPalette1`、`ai:menu/AdobePathfinderPalette1`、`ai:menu/undo` |
| AI-PATHFINDER-017 | 相交的 A+B | 单击减去顶层 / Minus Front (54.67, 79.33) | 红色填充，闭合 6 点 (180, 140, 160, 100)。扩展灰显。还原相减。 | pathfinder-selection-button2.png | `ai:panel/AdobePathfinderPalette1`、`ai:menu/AdobePathfinderPalette1`、`ai:menu/undo` |
| AI-PATHFINDER-018 | 相交的 A+B | 单击交集 / Intersect (90.67, 79.33) | 蓝色填充，闭合 4 点 (260, 180, 80, 60)。扩展灰显。还原交集。 | pathfinder-selection-button3.png | `ai:panel/AdobePathfinderPalette1`、`ai:menu/AdobePathfinderPalette1`、`ai:menu/undo` |
| AI-PATHFINDER-019 | 相交的 A+B | 单击差集 / Exclude (127.33, 79.33) | 组(180, 140, 180, 180) / 蓝色填充，闭合 6 点 (260, 180, 100, 140) / 蓝色填充，闭合 6 点 (180, 140, 160, 100)。扩展灰显。还原差集。 | pathfinder-selection-button4.png | `ai:panel/AdobePathfinderPalette1`、`ai:menu/AdobePathfinderPalette1`、`ai:menu/undo` |
| AI-PATHFINDER-020 | 相交的 A+B | 单击分割 / Divide (21.33, 130.67) | 组(180, 140, 180, 180) / 蓝色填充，闭合 4 点 (260, 180, 80, 60) / 蓝色填充，闭合 6 点 (260, 180, 100, 140) / 红色填充，闭合 6 点 (180, 140, 160, 100)。扩展灰显。还原分割。 | pathfinder-selection-button5.png | `ai:panel/AdobePathfinderPalette1`、`ai:menu/AdobePathfinderPalette1`、`ai:menu/undo` |
| AI-PATHFINDER-021 | 相交的 A+B | 单击修边 / Trim (59.33, 130.67) | 组(180, 140, 180, 180) / 蓝色填充，闭合 6 点 (260, 180, 100, 140) / 红色填充，闭合 6 点 (180, 140, 160, 100)。扩展灰显。还原修边。 | pathfinder-selection-button6.png | `ai:panel/AdobePathfinderPalette1`、`ai:menu/AdobePathfinderPalette1`、`ai:menu/undo` |
| AI-PATHFINDER-022 | 相交的 A+B | 单击合并 / Merge (96, 130.67) | 组(180, 140, 180, 180) / 蓝色填充，闭合 6 点 (260, 180, 100, 140) / 红色填充，闭合 6 点 (180, 140, 160, 100)。扩展灰显。还原合并。 | pathfinder-selection-button7.png | `ai:panel/AdobePathfinderPalette1`、`ai:menu/AdobePathfinderPalette1`、`ai:menu/undo` |
| AI-PATHFINDER-023 | 相交的 A+B | 单击裁切 / Crop (133.33, 130.67) | 组(260, 180, 100, 140) / 红色填充，闭合 4 点 (260, 180, 80, 60) / 无填色，闭合 6 点 (260, 180, 100, 140)。扩展灰显。还原裁切。 | pathfinder-selection-button8.png | `ai:panel/AdobePathfinderPalette1`、`ai:menu/AdobePathfinderPalette1`、`ai:menu/undo` |
| AI-PATHFINDER-024 | 相交的 A+B | 单击轮廓 / Outline (171.33, 130.67) | 组(180, 140, 180, 180) / 无填色、蓝色描边，开放 5 点 (260, 180, 100, 140) / 无填色、蓝色描边，开放 3 点 (260, 180, 80, 60) / 无填色、红色描边，开放 5 点 (180, 140, 160, 100) / 无填色、蓝色描边，开放 3 点 (260, 180, 80, 60)。扩展灰显。还原轮廓。 | pathfinder-selection-button9.png | `ai:panel/AdobePathfinderPalette1`、`ai:menu/AdobePathfinderPalette1`、`ai:menu/undo` |
| AI-PATHFINDER-025 | 相交的 A+B | 单击减去后方对象 / Minus Back (209.33, 130.67) | 蓝色填充，闭合 6 点 (260, 180, 100, 140)。扩展灰显。还原减去后方对象。 | pathfinder-selection-button10.png | `ai:panel/AdobePathfinderPalette1`、`ai:menu/AdobePathfinderPalette1`、`ai:menu/undo` |

- 联集采用 B 的蓝色。减去顶层留下 A 的红色。差集得到一个组，两条路径都变成蓝色。
- 两条路径颜色不同时，修边与合并均得到一蓝一红两条 6 点路径。该结果只适用于本组图稿。
- 裁切只看到重叠区的红色，但选中组的尺寸为 100 × 140 pt。组里还保留一条没有填色和描边的 6 点闭合路径。
- 轮廓产生四条开放路径。三蓝一红，脚本回读四条线宽都是 0 pt。

## 按住 Alt 点形状模式

保持同一组相交矩形，按下 Alt，按下并松开鼠标左键，再松开 Alt。脚本对四次结果均返回 PluginItem。表中数值为这个对象的几何边界。未测量其可见着色范围。

| 编号 | 起始状态 | 操作 | 结果 | 本机截图 | 清单 ID |
|---|---|---|---|---|---|
| AI-PATHFINDER-026 | 相交的 A+B | 按住 Alt 单击联集 / Unite (18.67, 79.33) | 复合形状(180, 140, 180, 180)。扩展亮起。还原相加。 | pathfinder-selection-alt1.png | `ai:panel/AdobePathfinderPalette1`、`ai:menu/AdobePathfinderPalette1`、`ai:menu/undo` |
| AI-PATHFINDER-027 | 相交的 A+B | 按住 Alt 单击减去顶层 / Minus Front (54.67, 79.33) | 复合形状(180, 140, 180, 180)。扩展亮起。还原相减。 | pathfinder-selection-alt2.png | `ai:panel/AdobePathfinderPalette1`、`ai:menu/AdobePathfinderPalette1`、`ai:menu/undo` |
| AI-PATHFINDER-028 | 相交的 A+B | 按住 Alt 单击交集 / Intersect (90.67, 79.33) | 复合形状(180, 140, 180, 180)。扩展亮起。还原交集。 | pathfinder-selection-alt3.png | `ai:panel/AdobePathfinderPalette1`、`ai:menu/AdobePathfinderPalette1`、`ai:menu/undo` |
| AI-PATHFINDER-029 | 相交的 A+B | 按住 Alt 单击差集 / Exclude (127.33, 79.33) | 复合形状(180, 140, 180, 180)。扩展亮起。还原差集。 | pathfinder-selection-alt4.png | `ai:panel/AdobePathfinderPalette1`、`ai:menu/AdobePathfinderPalette1`、`ai:menu/undo` |

四次结果的外框均覆盖原始两条路径的总范围。Alt+交集回读 180 × 180 pt，直接点交集为 80 × 60 pt。扩展按钮可用时，底色为 #323232，按钮轮廓有 #525252。

## 点按钮后再查看面板菜单

面板菜单中第二个命令随上一步改变。按钮上叫联集、减去顶层，菜单里用相加、相减。以下各行在对应操作后、撤销前读取。陷印和路径查找器选项始终可用。

| 编号 | 起始状态 | 操作 | 结果 | 本机截图 | 清单 ID |
|---|---|---|---|---|---|
| AI-PATHFINDER-030 | 联集后 | 点面板菜单 (220, 27.33) | 196.67 × 158.67。重复相加可用。建立复合形状可用，释放和扩展均灰显。 | pathfinder-selection-button1-menu.png | `ai:panel/AdobePathfinderPalette1`、`ai:menu/AdobePathfinderPalette1` |
| AI-PATHFINDER-031 | 减去顶层后 | 点面板菜单 (220, 27.33) | 196.67 × 158.67。重复相减可用。建立复合形状可用，释放和扩展均灰显。 | pathfinder-selection-button2-menu.png | `ai:panel/AdobePathfinderPalette1`、`ai:menu/AdobePathfinderPalette1` |
| AI-PATHFINDER-032 | 交集后 | 点面板菜单 (220, 27.33) | 196.67 × 158.67。重复交集可用。建立复合形状可用，释放和扩展均灰显。 | pathfinder-selection-button3-menu.png | `ai:panel/AdobePathfinderPalette1`、`ai:menu/AdobePathfinderPalette1` |
| AI-PATHFINDER-033 | 差集后 | 点面板菜单 (220, 27.33) | 196.67 × 158.67。重复差集可用。建立复合形状可用，释放和扩展均灰显。 | pathfinder-selection-button4-menu.png | `ai:panel/AdobePathfinderPalette1`、`ai:menu/AdobePathfinderPalette1` |
| AI-PATHFINDER-034 | 分割后 | 点面板菜单 (220, 27.33) | 196.67 × 158.67。重复分割可用。建立复合形状可用，释放和扩展均灰显。 | pathfinder-selection-button5-menu.png | `ai:panel/AdobePathfinderPalette1`、`ai:menu/AdobePathfinderPalette1` |
| AI-PATHFINDER-035 | 修边后 | 点面板菜单 (220, 27.33) | 196.67 × 158.67。重复修边可用。建立复合形状可用，释放和扩展均灰显。 | pathfinder-selection-button6-menu.png | `ai:panel/AdobePathfinderPalette1`、`ai:menu/AdobePathfinderPalette1` |
| AI-PATHFINDER-036 | 合并后 | 点面板菜单 (220, 27.33) | 196.67 × 158.67。重复合并可用。建立复合形状可用，释放和扩展均灰显。 | pathfinder-selection-button7-menu.png | `ai:panel/AdobePathfinderPalette1`、`ai:menu/AdobePathfinderPalette1` |
| AI-PATHFINDER-037 | 裁切后 | 点面板菜单 (220, 27.33) | 196.67 × 158.67。重复裁切可用。建立复合形状可用，释放和扩展均灰显。 | pathfinder-selection-button8-menu.png | `ai:panel/AdobePathfinderPalette1`、`ai:menu/AdobePathfinderPalette1` |
| AI-PATHFINDER-038 | 轮廓后 | 点面板菜单 (220, 27.33) | 196.67 × 158.67。重复轮廓可用。建立复合形状可用，释放和扩展均灰显。 | pathfinder-selection-button9-menu.png | `ai:panel/AdobePathfinderPalette1`、`ai:menu/AdobePathfinderPalette1` |
| AI-PATHFINDER-039 | 减去后方对象后 | 点面板菜单 (220, 27.33) | 196.67 × 158.67。重复减去后方对象可用。建立复合形状可用，释放和扩展均灰显。 | pathfinder-selection-button10-menu.png | `ai:panel/AdobePathfinderPalette1`、`ai:menu/AdobePathfinderPalette1` |
| AI-PATHFINDER-040 | Alt+联集后 | 点面板菜单 (220, 27.33) | 196.67 × 158.67。重复相加可用。建立、释放、扩展复合形状都可用。 | pathfinder-selection-alt1-menu.png | `ai:panel/AdobePathfinderPalette1`、`ai:menu/AdobePathfinderPalette1` |
| AI-PATHFINDER-041 | Alt+减去顶层后 | 点面板菜单 (220, 27.33) | 196.67 × 158.67。重复相减可用。建立、释放、扩展复合形状都可用。 | pathfinder-selection-alt2-menu.png | `ai:panel/AdobePathfinderPalette1`、`ai:menu/AdobePathfinderPalette1` |
| AI-PATHFINDER-042 | Alt+交集后 | 点面板菜单 (220, 27.33) | 196.67 × 158.67。重复交集可用。建立、释放、扩展复合形状都可用。 | pathfinder-selection-alt3-menu.png | `ai:panel/AdobePathfinderPalette1`、`ai:menu/AdobePathfinderPalette1` |
| AI-PATHFINDER-043 | Alt+差集后 | 点面板菜单 (220, 27.33) | 196.67 × 158.67。重复差集可用。建立、释放、扩展复合形状都可用。 | pathfinder-selection-alt4-menu.png | `ai:panel/AdobePathfinderPalette1`、`ai:menu/AdobePathfinderPalette1` |

## 用菜单建立、用按钮扩展、用菜单释放

仍用相交的 A+B。第一个坐标相对面板左上，菜单内的坐标相对菜单左上。点扩展按钮不经过菜单。菜单各条命令的英文名见前表。

| 编号 | 起始状态 | 操作 | 结果 | 本机截图 | 清单 ID |
|---|---|---|---|---|---|
| AI-PATHFINDER-044 | 相交的 A+B，已撤销 Alt+差集 | 点面板菜单 (220, 27.33)，再点建立复合形状 (98, 98) | 一个 PluginItem，外框 (180, 140, 180, 180)。还原建立复合形状。按钮亮度没看清。附后续菜单图。 | pathfinder-selection-compound-menu.png | `ai:panel/AdobePathfinderPalette1`、`ai:menu/AdobePathfinderPalette1` |
| AI-PATHFINDER-045 | 菜单建立复合形状后 | 点面板菜单 (220, 27.33) | 196.67 × 158.67。重复差集可用。建立、释放、扩展复合形状都可用。 | pathfinder-selection-compound-menu.png | `ai:panel/AdobePathfinderPalette1`、`ai:menu/AdobePathfinderPalette1` |
| AI-PATHFINDER-046 | 菜单建立的复合形状 | 单击扩展 / Expand (186.67, 79.33) | 蓝色填充，闭合 8 点 (180, 140, 180, 180)。扩展灰显。还原扩展复合形状。 | pathfinder-selection-expand.png | `ai:panel/AdobePathfinderPalette1`、`ai:menu/AdobePathfinderPalette1`、`ai:menu/undo` |
| AI-PATHFINDER-047 | 一次撤销扩展，复合形状已选中 | 点面板菜单 (220, 27.33)，再点释放复合形状 (98, 121.33) | 蓝色填充，闭合 4 点 (260, 180, 100, 140) / 红色填充，闭合 4 点 (180, 140, 160, 100)。扩展灰显。还原释放复合形状。 | pathfinder-selection-release.png | `ai:panel/AdobePathfinderPalette1`、`ai:menu/AdobePathfinderPalette1`、`ai:menu/undo` |

- 044 的面板截图主体空白，不能据此判断扩展按钮的底色。其后打开的菜单可读，且 046 点击面板上的扩展按钮确实生效。
- 从菜单建立复合形状后，重复命令仍显示先前的重复差集。释放和扩展均可用。
- 扩展后的填色、8 个锚点及其顺序，和同一图稿直接联集的结果相同。释放后，蓝、红两条路径分别恢复各自的 4 个锚点与填色。
- 扩展和释放各按一次 Ctrl+Z，脚本两次都读回一个 PluginItem，几何边界为 (180, 140, 180, 180)。建立步骤的撤销另见下表。
- 参数窗口分别见[路径查找器选项](pathfinder-options.md)与[陷印](trap.md)。

## 控件定位

矩形从浮窗左上角起算，依次为左、上、宽、高。外框取边线，图案取可见内容。系统 150% 换算至 100%，单位 px。英文为对照译名。仅凭图形不能确定功能的控件，按外观和次序区分。

- 未选对象，向内和向外拖动右下角后，三张面板截图的尺寸、逐像素颜色和原生文本区位置都相同。下表同时适用于平常、向内拖后和向外拖后。
- 未选图稿时，图案区仍有 #B6B6B6 的亮点。两排按钮和扩展按钮的结果见 016 至 029、046。

| 控件 | 英文对照 | 测量区域 | 左、上、宽、高 | 初始显示 | 原生编辑区 |
|---|---|---|---|---|---|
| 联集 | Unite | 图案 | 12, 72.67, 14, 14 | 亮 | — |
| 减去顶层 | Minus Front | 图案 | 48, 72.67, 14, 14 | 亮 | — |
| 交集 | Intersect | 图案 | 84, 72.67, 14, 14 | 亮 | — |
| 差集 | Exclude | 图案 | 120.67, 72.67, 14, 14 | 亮 | — |
| 扩展 | Expand | 外框 | 151.33, 69.33, 74.67, 20 | 灰显 | — |
| 分割 | Divide | 图案 | 14.67, 123.33, 14, 14 | 亮 | — |
| 修边 | Trim | 图案 | 52, 123.33, 14, 14 | 亮 | — |
| 合并 | Merge | 图案 | 88.67, 123.33, 14, 14 | 亮 | — |
| 裁切 | Crop | 图案 | 126, 123.33, 14, 14 | 亮 | — |
| 轮廓 | Outline | 图案 | 164, 123.33, 14, 14 | 亮 | — |
| 减去后方对象 | Minus Back | 图案 | 202, 123.33, 14, 14 | 亮 | — |

## 单个矩形建立与菜单扩展

沿用 044 的相交矩形。选择 A 时保留未选的 B。单选建立后先查看面板菜单，再撤销建立。多选建立后从菜单扩展，再逐步撤销扩展和建立。

| 编号 | 起始状态 | 操作 | 结果 | 本机截图 | 清单 ID |
|---|---|---|---|---|---|
| AI-PATHFINDER-048 | 撤销扩展和建立后，只选 A | 点面板菜单 (220, 27.33)，再点建立复合形状 (98, 98) | 复合形状(180, 140, 160, 100)。扩展亮起。还原建立复合形状。 | pathfinder-selection-make-one.png | `ai:panel/AdobePathfinderPalette1`、`ai:menu/AdobePathfinderPalette1`、`ai:menu/undo` |
| AI-PATHFINDER-049 | 只用 A 建立复合形状后 | 点面板菜单 (220, 27.33) | 196.67 × 158.67。重复差集可用。建立、释放、扩展复合形状都可用。 | pathfinder-selection-make-one-menu.png | `ai:panel/AdobePathfinderPalette1`、`ai:menu/AdobePathfinderPalette1` |
| AI-PATHFINDER-050 | 恢复 044 的相交矩形，重选 A+B | 点面板菜单 (220, 27.33)，再点建立复合形状 (98, 98) | 复合形状(180, 140, 180, 180)。扩展亮起。还原建立复合形状。 | pathfinder-selection-both-2.png | `ai:panel/AdobePathfinderPalette1`、`ai:menu/AdobePathfinderPalette1`、`ai:menu/undo` |
| AI-PATHFINDER-051 | 050 的复合形状 | 点面板菜单 (220, 27.33)，再点扩展复合形状 (98, 144.67) | 蓝色填充，闭合 8 点 (180, 140, 180, 180)。扩展灰显。还原扩展复合形状。 | pathfinder-selection-menu-expand.png | `ai:panel/AdobePathfinderPalette1`、`ai:menu/AdobePathfinderPalette1`、`ai:menu/undo` |

- 048 只用 A 建立。外框与 A 相同。此时释放和扩展都可用，重复命令沿用先前的差集。
- 050 与 044 同样从菜单建立，050 的截图能看清扩展按钮。051 用菜单扩展，046 用面板按钮扩展。两次回读的填色、描边、闭合状态、8 个锚点和顺序均相同。
- 从 051 按一次 Ctrl+Z，读回一个复合形状。再按一次，A 和 B 回到各自的初始外框。编辑菜单显示重做建立复合形状。
