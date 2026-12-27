# 所有工具与单列高级工具栏（All Tools and Advanced Toolbar）

Illustrator 2026 30.1.0（136R） · Windows 11 专业版 26200 x64 · 简体中文 · 3840 × 2160，150% · 2026-12-27

7 条记录。实测 6 条，1 条没看清。量到网格 89 项、列表 89 项和三段滚动。右上菜单未确认。未改工具栏配置，未试拆分和拖入移出。

坐标和尺寸均为系统缩放 100% 的 px，由实测物理像素除以 1.5，保留至多两位小数。矩形为左、上、宽、高。以各截图左上角为原点。画布缩放不影响界面读数。 [结构化数据](advanced-drawer.json) 逐状态列出原生文本框和可见内容分组。可见内容为像素边界，点击热区另测。

## 复测

| 编号 | 起始状态 | 操作 | 结果 | 清单 ID |
|---|---|---|---|---|
| AI-ALLTOOLS-001 | 未选图稿，左侧单列高级工具栏 | 点应用窗口 (24, 962) 的省略号 | 所有工具从左侧展开，左上 (44.67, 68)。网格按钮深底高亮。显示 6 组 89 个图案。 | `ai:menu/Adobe Advanced Toolbar Menu`、下表第 1 至 89 项 |
| AI-ALLTOOLS-002 | 网格页 | 点抽屉内列表按钮 (105.33, 27.33) | 图案后出现工具名。每行一个，窄缝分组。右边滚动块变短。首屏完整显示到符号旋转器。 | `ai:menu/Adobe Advanced Toolbar Menu`、下表第 1 至 34 项 |
| AI-ALLTOOLS-003 | 列表顶部 | 滚动块从 (244.67, 177.33) 向下拖 326.67 | 顶部从 Shaper 开始。文字组全部出现。底部可见上色组内的网格工具。 | `ai:menu/Adobe Advanced Toolbar Menu`、下表第 25 至 59 项 |
| AI-ALLTOOLS-004 | 列表第 2 段 | 滚动块从 (244.67, 510) 向下拖 326.67 | 文字组来到顶部。底部可见修改组内的维度工具。 | `ai:menu/Adobe Advanced Toolbar Menu`、下表第 51 至 84 项 |
| AI-ALLTOOLS-005 | 列表第 3 段 | 滚动块从 (244.67, 844) 向下拖 149.33 | 滚动块只再下移约 85.33。列表以导航组的缩放工具结束。 | `ai:menu/Adobe Advanced Toolbar Menu`、下表第 58 至 89 项 |
| AI-ALLTOOLS-006 | 列表页 | 点抽屉内网格按钮 (129.33, 28)，按 Esc | 按键后约 380 ms 前台仍为对话框类。未确认窗口内容。 | `ai:menu/Adobe Advanced Toolbar Menu` |
| AI-ALLTOOLS-007 | 列表滚回顶部后点网格按钮 | 点抽屉右上角 (246.67, 8)，再点栏内省略号 | 没看清菜单内容。随后应用异常退出，未确定触发步骤。未重试。 | `ai:menu/Adobe Advanced Toolbar Menu` |

子控件没有单列清单 ID。

## 外观

| 状态 | 宽 × 高 | 本机截图名 | 原生字段字体高度 |
|---|---|---|---|
| 网格 | 257.33 × 1317.33 | advanced-drawer.png | 没读到 |
| 列表顶部 | 257.33 × 1317.33 | advanced-drawer-list.png | 没读到 |
| 列表第 2 段 | 257.33 × 1317.33 | advanced-drawer-list2.png | 没读到 |
| 列表第 3 段 | 257.33 × 1317.33 | advanced-drawer-list3.png | 没读到 |
| 列表底部 | 257.33 × 1317.33 | advanced-drawer-list4.png | 没读到 |
| 左侧单列栏，含顶边 | 42.67 × 953.33 | advanced-tools.png | 没读到 |

### 左侧栏

- RGB 单画板，1200 × 720 pt，画布 47.06%。窗口最大化。单列截图从应用窗口 (4, 71.33) 开始，含栏顶。默认工具栏布局以本次打开工作区为准。
- 原生工具栏区域相对应用窗口为 (5.33, 95.33, 38, 914)。最上方的双箭头在区域外。30 个按钮从上往下为清单槽位 0 至 29。实测点击点 x=24，y 从 112 起，每个按钮增加 24。首个选中底 #1F1F1F，栏背景 #323232。组右下有小三角。
- 单列栏的按钮名称和实际分组参见[分组菜单](tool-flyouts.md)、[工具双击索引](tool-double-click.md)。同组显示上次使用的图案，抽屉和分组菜单排序请分别读取。
- 单列截图底部从上到下依次是默认填色与描边、交换、重叠的填色和描边框、颜色和渐变与无、绘图模式、屏幕模式、编辑工具栏省略号、蓝色图案。省略号可见范围约 (13.33, 889.33, 14.67, 3.33)，相对单列截图。蓝色图案未点击。

### 所有工具 / All Tools

- 对照截图 all-tools.png 位于应用窗口 (53.33, 34)，外框 257.33 × 1351.33。本次控制栏可见，抽屉起点变为 (44.67, 68)，高度少 34，底边都在 y≈1385.33。两次左栏列数也不同。没有单独测试宽度拖动。
- 标题 (6, 23.33, 48, 12)。列表 / List 图案 (100, 21.33, 12.67, 14)，网格 / Grid 图案 (124, 21.33, 14, 14)。右上菜单图案 (240.67, 4, 11.33, 8.67)。顶部水平分隔线在 y≈46。右边滚动区宽约 12。
- 网格为 5 列。单格可见宽约 37.33 至 38，高约 31.33 至 32。横向步距约 43，纵向步距 37，跨类别时加大。所有单元格用 #3E3E3E 细边。栏中已有的工具在抽屉里呈灰色。
- 列表每行 x=6，宽 228，高约 29.33 至 30。相邻行步距 30，同类不同组常为 40。名称可见左缘约 38，字高约 11。自绘字体确切字号没看清。各组标题和滚动内容一起移动，顶栏及底栏固定。
- 底栏的显示 / Show 在 y≈1282。四个图案中心约在 x=101、132、163、194，按画面依次对应填色和描边、上色、绘图、屏幕模式。未点击切换。
- 未见快速钢笔和拾色器。修改组中操控变形在自由变换上方，度量在吸管上方。导航组内打印拼贴在旋转视图上方。这三对在[工具栏分组菜单](tool-flyouts.md)中顺序相反。

### 列表滚动

相邻截图用相同工具行对位。下表累计位移取重叠内容的像素差，精度约 1 px。

| 本机截图 | 滚动块顶边 y | 滚动块高度 | 内容累计上移 |
|---|---|---|---|
| advanced-drawer-list.png | 59.33 | 448.67 | 0.0 |
| advanced-drawer-list2.png | 386.0 | 448.67 | 881.33 |
| advanced-drawer-list3.png | 712.0 | 448.67 | 1762.67 |
| advanced-drawer-list4.png | 797.33 | 448.67 | 1991.33 |

### 网格与列表位置

按抽屉内顺序列出。网格框、列表框分别相对对应截图，左、上、宽、高。第 1 至 4 段按上表排序。重叠工具取先出现的完整行。JSON 的 listText、listIcon 分别给出名称和图案的可见范围。英文为对照译名。

#### 选择 / Select（6）

| 序号 | 中文 | 英文 | 网格框 | 列表段 | 列表框 | 清单 ID |
|---|---|---|---|---|---|---|
| 1 | 选择工具 | Selection Tool | 6, 82, 38, 32 | 1 | 6, 79.33, 228, 29.33 | `ai:tool/Adobe Select Tool` |
| 2 | 直接选择工具 | Direct Selection Tool | 49.33, 82, 37.33, 32 | 1 | 6, 119.33, 228, 29.33 | `ai:tool/Adobe Direct Select Tool` |
| 3 | 编组选择工具 | Group Selection Tool | 92, 82, 38, 32 | 1 | 6, 149.33, 228, 29.33 | `ai:tool/Adobe Direct Object Select Tool` |
| 4 | 魔棒工具 | Magic Wand Tool | 135.33, 82, 37.33, 32 | 1 | 6, 189.33, 228, 29.33 | `ai:tool/Adobe Magic Wand Tool` |
| 5 | 画板工具 | Artboard Tool | 178, 82, 38, 32 | 1 | 6, 229.33, 228, 29.33 | `ai:tool/Adobe Crop Tool` |
| 6 | 套索工具 | Lasso Tool | 6, 119.33, 38, 31.33 | 1 | 6, 269.33, 228, 29.33 | `ai:tool/Adobe Direct Lasso Tool` |

#### 绘制 / Draw（44）

| 序号 | 中文 | 英文 | 网格框 | 列表段 | 列表框 | 清单 ID |
|---|---|---|---|---|---|---|
| 7 | 钢笔工具 | Pen Tool | 6, 206, 38, 32 | 1 | 6, 349.33, 228, 29.33 | `ai:tool/Adobe Pen Tool` |
| 8 | 添加锚点工具 | Add Anchor Point Tool | 49.33, 206, 37.33, 32 | 1 | 6, 379.33, 228, 29.33 | `ai:tool/Adobe Add Anchor Point Tool` |
| 9 | 删除锚点工具 | Delete Anchor Point Tool | 92, 206, 38, 32 | 1 | 6, 409.33, 228, 29.33 | `ai:tool/Adobe Delete Anchor Point Tool` |
| 10 | 锚点工具 | Anchor Point Tool | 135.33, 206, 37.33, 32 | 1 | 6, 439.33, 228, 29.33 | `ai:tool/Adobe Anchor Point Tool` |
| 11 | 曲率工具 | Curvature Tool | 178, 206, 38, 32 | 1 | 6, 479.33, 228, 29.33 | `ai:tool/Adobe Curvature Tool` |
| 12 | 直线段工具 | Line Segment Tool | 6, 243.33, 38, 31.33 | 1 | 6, 519.33, 228, 29.33 | `ai:tool/Adobe Line Tool` |
| 13 | 弧形工具 | Arc Tool | 49.33, 243.33, 37.33, 31.33 | 1 | 6, 549.33, 228, 29.33 | `ai:tool/Adobe Arc Tool` |
| 14 | 螺旋线工具 | Spiral Tool | 92, 243.33, 38, 31.33 | 1 | 6, 579.33, 228, 29.33 | `ai:tool/Adobe Shape Construction Spiral Tool` |
| 15 | 矩形网格工具 | Rectangular Grid Tool | 135.33, 243.33, 37.33, 31.33 | 1 | 6, 609.33, 228, 29.33 | `ai:tool/Adobe Rectangular Grid Tool` |
| 16 | 极坐标网格工具 | Polar Grid Tool | 178, 243.33, 38, 31.33 | 1 | 6, 639.33, 228, 29.33 | `ai:tool/Adobe Polar Grid Tool` |
| 17 | 矩形工具 | Rectangle Tool | 6, 280, 38, 32 | 1 | 6, 679.33, 228, 29.33 | `ai:tool/Adobe Rectangle Shape Tool` |
| 18 | 圆角矩形工具 | Rounded Rectangle Tool | 49.33, 280, 37.33, 32 | 1 | 6, 709.33, 228, 29.33 | `ai:tool/Adobe Rounded Rectangle Tool` |
| 19 | 椭圆工具 | Ellipse Tool | 92, 280, 38, 32 | 1 | 6, 739.33, 228, 29.33 | `ai:tool/Adobe Ellipse Shape Tool` |
| 20 | 多边形工具 | Polygon Tool | 135.33, 280, 37.33, 32 | 1 | 6, 769.33, 228, 29.33 | `ai:tool/Adobe Shape Construction Regular Polygon Tool` |
| 21 | 星形工具 | Star Tool | 178, 280, 38, 32 | 1 | 6, 799.33, 228, 29.33 | `ai:tool/Adobe Shape Construction Star Tool` |
| 22 | 光晕工具 | Flare Tool | 6, 317.33, 38, 31.33 | 1 | 6, 829.33, 228, 29.33 | `ai:tool/Adobe Flare Tool` |
| 23 | 画笔工具 | Paintbrush Tool | 49.33, 317.33, 37.33, 31.33 | 1 | 6, 869.33, 228, 29.33 | `ai:tool/Adobe Brush Tool` |
| 24 | 斑点画笔工具 | Blob Brush Tool | 92, 317.33, 38, 31.33 | 1 | 6, 899.33, 228, 29.33 | `ai:tool/Adobe Blob Brush Tool` |
| 25 | Shaper 工具 | Shaper Tool | 135.33, 317.33, 37.33, 31.33 | 1 | 6, 939.33, 228, 29.33 | `ai:tool/Adobe Shaper Tool` |
| 26 | 铅笔工具 | Pencil Tool | 178, 317.33, 38, 31.33 | 1 | 6, 969.33, 228, 29.33 | `ai:tool/Adobe Freehand Tool` |
| 27 | 平滑工具 | Smooth Tool | 6, 354, 38, 32 | 1 | 6, 999.33, 228, 29.33 | `ai:tool/Adobe Freehand Smooth Tool` |
| 28 | 路径橡皮擦工具 | Path Eraser Tool | 49.33, 354, 37.33, 32 | 1 | 6, 1029.33, 228, 29.33 | `ai:tool/Adobe Freehand Erase Tool` |
| 29 | 连接工具 | Join Tool | 92, 354, 38, 32 | 1 | 6, 1059.33, 228, 29.33 | `ai:tool/Adobe Corner Join Tool` |
| 30 | 符号喷枪工具 | Symbol Sprayer Tool | 135.33, 354, 37.33, 32 | 1 | 6, 1099.33, 228, 29.33 | `ai:tool/Adobe Symbol Sprayer Tool` |
| 31 | 符号移位器工具 | Symbol Shifter Tool | 178, 354, 38, 32 | 1 | 6, 1129.33, 228, 29.33 | `ai:tool/Adobe Symbol Shifter Tool` |
| 32 | 符号紧缩器工具 | Symbol Scruncher Tool | 6, 391.33, 38, 31.33 | 1 | 6, 1159.33, 228, 29.33 | `ai:tool/Adobe Symbol Scruncher Tool` |
| 33 | 符号缩放器工具 | Symbol Sizer Tool | 49.33, 391.33, 37.33, 31.33 | 1 | 6, 1189.33, 228, 29.33 | `ai:tool/Adobe Symbol Sizer Tool` |
| 34 | 符号旋转器工具 | Symbol Spinner Tool | 92, 391.33, 38, 31.33 | 1 | 6, 1219.33, 228, 29.33 | `ai:tool/Adobe Symbol Spinner Tool` |
| 35 | 符号着色器工具 | Symbol Stainer Tool | 135.33, 391.33, 37.33, 31.33 | 2 | 6, 368, 228, 29.33 | `ai:tool/Adobe Symbol Stainer Tool` |
| 36 | 符号滤色器工具 | Symbol Screener Tool | 178, 391.33, 38, 31.33 | 2 | 6, 398, 228, 29.33 | `ai:tool/Adobe Symbol Screener Tool` |
| 37 | 符号样式器工具 | Symbol Styler Tool | 6, 428, 38, 32 | 2 | 6, 428, 228, 29.33 | `ai:tool/Adobe Symbol Styler Tool` |
| 38 | 柱形图工具 | Column Graph Tool | 49.33, 428, 37.33, 32 | 2 | 6, 468, 228, 29.33 | `ai:tool/Adobe Column Graph Tool` |
| 39 | 堆积柱形图工具 | Stacked Column Graph Tool | 92, 428, 38, 32 | 2 | 6, 498, 228, 29.33 | `ai:tool/Adobe Stacked Column Graph Tool` |
| 40 | 条形图工具 | Bar Graph Tool | 135.33, 428, 37.33, 32 | 2 | 6, 528, 228, 29.33 | `ai:tool/Adobe Bar Graph Tool` |
| 41 | 堆积条形图工具 | Stacked Bar Graph Tool | 178, 428, 38, 32 | 2 | 6, 558, 228, 29.33 | `ai:tool/Adobe Stacked Bar Graph Tool` |
| 42 | 折线图工具 | Line Graph Tool | 6, 465.33, 38, 31.33 | 2 | 6, 588, 228, 29.33 | `ai:tool/Adobe Line Graph Tool` |
| 43 | 面积图工具 | Area Graph Tool | 49.33, 465.33, 37.33, 31.33 | 2 | 6, 618, 228, 29.33 | `ai:tool/Adobe Area Graph Tool` |
| 44 | 散点图工具 | Scatter Graph Tool | 92, 465.33, 38, 31.33 | 2 | 6, 648, 228, 29.33 | `ai:tool/Adobe Scatter Graph Tool` |
| 45 | 饼图工具 | Pie Graph Tool | 135.33, 465.33, 37.33, 31.33 | 2 | 6, 678, 228, 29.33 | `ai:tool/Adobe Pie Graph Tool` |
| 46 | 雷达图工具 | Radar Graph Tool | 178, 465.33, 38, 31.33 | 2 | 6, 708, 228, 29.33 | `ai:tool/Adobe Radar Graph Tool` |
| 47 | 切片工具 | Slice Tool | 6, 502, 38, 32 | 2 | 6, 748, 228, 29.33 | `ai:tool/Adobe Slice Tool` |
| 48 | 切片选择工具 | Slice Selection Tool | 49.33, 502, 37.33, 32 | 2 | 6, 778, 228, 29.33 | `ai:tool/Adobe Slice Select Tool` |
| 49 | 透视网格工具 | Perspective Grid Tool | 92, 502, 38, 32 | 2 | 6, 818, 228, 29.33 | `ai:tool/Perspective Grid Tool` |
| 50 | 透视选区工具 | Perspective Selection Tool | 135.33, 502, 37.33, 32 | 2 | 6, 848, 228, 29.33 | `ai:tool/Perspective Selection Tool` |

#### 文字 / Type（7）

| 序号 | 中文 | 英文 | 网格框 | 列表段 | 列表框 | 清单 ID |
|---|---|---|---|---|---|---|
| 51 | 文字工具 | Type Tool | 6, 589.33, 38, 31.33 | 2 | 6, 928, 228, 29.33 | `ai:tool/Adobe Type Tool` |
| 52 | 区域文字工具 | Area Type Tool | 49.33, 589.33, 37.33, 31.33 | 2 | 6, 958, 228, 29.33 | `ai:tool/Adobe Area Type Tool` |
| 53 | 路径文字工具 | Type on a Path Tool | 92, 589.33, 38, 31.33 | 2 | 6, 988, 228, 29.33 | `ai:tool/Adobe Path Type Tool` |
| 54 | 直排文字工具 | Vertical Type Tool | 135.33, 589.33, 37.33, 31.33 | 2 | 6, 1018, 228, 29.33 | `ai:tool/Adobe Vertical Type Tool` |
| 55 | 直排区域文字工具 | Vertical Area Type Tool | 178, 589.33, 38, 31.33 | 2 | 6, 1048, 228, 29.33 | `ai:tool/Adobe Vertical Area Type Tool` |
| 56 | 直排路径文字工具 | Vertical Type on a Path Tool | 6, 626, 38, 32 | 2 | 6, 1078, 228, 29.33 | `ai:tool/Adobe Vertical Path Type Tool` |
| 57 | 修饰文字工具 | Touch Type Tool | 49.33, 626, 37.33, 32 | 2 | 6, 1108, 228, 29.33 | `ai:tool/Adobe Touch Type Tool` |

#### 上色 / Paint（5）

| 序号 | 中文 | 英文 | 网格框 | 列表段 | 列表框 | 清单 ID |
|---|---|---|---|---|---|---|
| 58 | 渐变工具 | Gradient Tool | 6, 713.33, 38, 31.33 | 2 | 6, 1188, 228, 29.33 | `ai:tool/Adobe Gradient Vector Tool` |
| 59 | 网格工具 | Mesh Tool | 49.33, 713.33, 37.33, 31.33 | 2 | 6, 1228, 228, 29.33 | `ai:tool/Adobe Mesh Editing Tool` |
| 60 | 形状生成器工具 | Shape Builder Tool | 92, 713.33, 38, 31.33 | 3 | 6, 386.67, 228, 29.33 | `ai:tool/Adobe Shape Builder Tool` |
| 61 | 实时上色工具 | Live Paint Bucket Tool | 135.33, 713.33, 37.33, 31.33 | 3 | 6, 416.67, 228, 29.33 | `ai:tool/Adobe Planar Paintbucket Tool` |
| 62 | 实时上色选择工具 | Live Paint Selection Tool | 178, 713.33, 38, 31.33 | 3 | 6, 446.67, 228, 29.33 | `ai:tool/Adobe Planar Face Select Tool` |

#### 修改 / Modify（23）

| 序号 | 中文 | 英文 | 网格框 | 列表段 | 列表框 | 清单 ID |
|---|---|---|---|---|---|---|
| 63 | 旋转工具 | Rotate Tool | 6, 800, 38, 32 | 3 | 6, 526.67, 228, 29.33 | `ai:tool/Adobe Rotate Tool` |
| 64 | 镜像工具 | Reflect Tool | 49.33, 800, 37.33, 32 | 3 | 6, 556.67, 228, 29.33 | `ai:tool/Adobe Reflect Tool` |
| 65 | 比例缩放工具 | Scale Tool | 92, 800, 38, 32 | 3 | 6, 596.67, 228, 29.33 | `ai:tool/Adobe Scale Tool` |
| 66 | 倾斜工具 | Shear Tool | 135.33, 800, 37.33, 32 | 3 | 6, 626.67, 228, 29.33 | `ai:tool/Adobe Shear Tool` |
| 67 | 整形工具 | Reshape Tool | 178, 800, 38, 32 | 3 | 6, 656.67, 228, 29.33 | `ai:tool/Adobe Reshape Tool` |
| 68 | 宽度工具 | Width Tool | 6, 837.33, 38, 31.33 | 3 | 6, 696.67, 228, 29.33 | `ai:tool/Adobe Width Tool` |
| 69 | 变形工具 | Warp Tool | 49.33, 837.33, 37.33, 31.33 | 3 | 6, 726.67, 228, 29.33 | `ai:tool/Adobe Warp Tool` |
| 70 | 旋转扭曲工具 | Twirl Tool | 92, 837.33, 38, 31.33 | 3 | 6, 756.67, 228, 29.33 | `ai:tool/Adobe New Twirl Tool` |
| 71 | 收缩工具 | Pucker Tool | 135.33, 837.33, 37.33, 31.33 | 3 | 6, 786.67, 228, 29.33 | `ai:tool/Adobe Pucker Tool` |
| 72 | 膨胀工具 | Bloat Tool | 178, 837.33, 38, 31.33 | 3 | 6, 816.67, 228, 29.33 | `ai:tool/Adobe Bloat Tool` |
| 73 | 扇贝工具 | Scallop Tool | 6, 874, 38, 32 | 3 | 6, 846.67, 228, 29.33 | `ai:tool/Adobe Scallop Tool` |
| 74 | 晶格化工具 | Crystallize Tool | 49.33, 874, 37.33, 32 | 3 | 6, 876.67, 228, 29.33 | `ai:tool/Adobe Cyrstallize Tool` |
| 75 | 皱褶工具 | Wrinkle Tool | 92, 874, 38, 32 | 3 | 6, 906.67, 228, 29.33 | `ai:tool/Adobe Wrinkle Tool` |
| 76 | 操控变形工具 | Puppet Warp Tool | 135.33, 874, 37.33, 32 | 3 | 6, 946.67, 228, 29.33 | `ai:tool/Adobe Puppet Warp Tool` |
| 77 | 自由变换工具 | Free Transform Tool | 178, 874, 38, 32 | 3 | 6, 976.67, 228, 29.33 | `ai:tool/Adobe Free Transform Tool` |
| 78 | 度量工具 | Measure Tool | 6, 911.33, 38, 31.33 | 3 | 6, 1016.67, 228, 29.33 | `ai:tool/Adobe Measure Tool` |
| 79 | 吸管工具 | Eyedropper Tool | 49.33, 911.33, 37.33, 31.33 | 3 | 6, 1046.67, 228, 29.33 | `ai:tool/Adobe Eyedropper Tool` |
| 80 | 混合工具 | Blend Tool | 92, 911.33, 38, 31.33 | 3 | 6, 1086.67, 228, 29.33 | `ai:tool/Adobe Blend Tool` |
| 81 | 橡皮擦工具 | Eraser Tool | 135.33, 911.33, 37.33, 31.33 | 3 | 6, 1126.67, 228, 29.33 | `ai:tool/Adobe Eraser Tool` |
| 82 | 剪刀工具 | Scissors Tool | 178, 911.33, 38, 31.33 | 3 | 6, 1156.67, 228, 29.33 | `ai:tool/Adobe Scissors Tool` |
| 83 | 美工刀工具 | Knife Tool | 6, 948, 38, 32 | 3 | 6, 1186.67, 228, 29.33 | `ai:tool/Adobe Knife Tool` |
| 84 | 维度工具 | Dimension Tool | 49.33, 948, 37.33, 32 | 3 | 6, 1226.67, 228, 29.33 | `ai:tool/Adobe Dimension Tool` |
| 85 | 路径上的对象 | Objects on Path Tool | 92, 948, 38, 32 | 4 | 6, 1038, 228, 30 | `ai:tool/Adobe Constraints Tool` |

#### 导航 / Navigate（4）

| 序号 | 中文 | 英文 | 网格框 | 列表段 | 列表框 | 清单 ID |
|---|---|---|---|---|---|---|
| 86 | 抓手工具 | Hand Tool | 6, 1035.33, 38, 31.33 | 4 | 6, 1118, 228, 30 | `ai:tool/Adobe Scroll Tool` |
| 87 | 打印拼贴工具 | Print Tiling Tool | 49.33, 1035.33, 37.33, 31.33 | 4 | 6, 1148, 228, 30 | `ai:tool/Adobe Page Tool` |
| 88 | 旋转视图工具 | Rotate View Tool | 92, 1035.33, 38, 31.33 | 4 | 6, 1178, 228, 30 | `ai:tool/Adobe Rotate Canvas Tool` |
| 89 | 缩放工具 | Zoom Tool | 135.33, 1035.33, 37.33, 31.33 | 4 | 6, 1218, 228, 30 | `ai:tool/Adobe Zoom Tool` |
