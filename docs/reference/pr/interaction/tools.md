# 工具 / Tools

Premiere 26.0.2.2 · Windows 11 x64 · 简体中文 · 2026-12-27。已测外观、工具键焦点、无标签上沿、两种选轨、五种编辑工具、缩放、手形、钢笔与剃刀。图形与蒙版等工具和更多按键次序待补。共 122 项。

101 至 105 覆盖 「pr:panel/tools」、「pr:menu/window.tools」。详见 [tools.json](tools.json)。

## 面板布局

无标题文字和面板菜单按钮。选择底板 #066CE7，选中图案白色，其余图案 #B0B0B0，面板 #1D1D1D，外沿 #000000。工具中心距 32。有分组的格子右下角带三角。没有常驻字号可量。

屏幕 3840 × 2160，系统缩放 150%。表中坐标和尺寸为物理像素除以 1.5，原点在各图左上角。窄窗表量的是可见边界。字号用字形的可见高度记录，没看清软件内部字号。

## 复测

| 编号 | 初态及操作 | 结果 | 宽 × 高（100%） | 本机图名 |
|---|---|---|---|---|
| PR-TOOLS-101 | 选择工具处于活动状态。工具列停靠在项目与时间轴之间。量取停靠区，含两侧黑边。 | 由上到下是选择、向前选择轨道、波纹编辑、剃刀、外滑、钢笔、矩形、对象蒙版、手形、文字、生成式扩展。最后一个只记录外观。 | 54 × 625.33 | tools.png |
| PR-TOOLS-102 | 单列工具栏。分别按住带三角的按钮 650 ms。 | 弹出七组。右键点工具栏空白处没有看到原生菜单。个别组中第二行被提示遮住，名称和键位合并参考键位表。 | 见长按分组 | 见下表 |
| PR-TOOLS-103 | 在停靠状态下，向右拖右边界 1427 物理像素（951.33）。 | 11 项变为一排，首个蓝底左上 (24, 7.33)。右端留空，按钮间距没有按比例增加。 | 1005.33 × 625.33 | tools-wide.png |
| PR-TOOLS-104 | 从宽状态开始。拖分隔线使面板宽度为 320。 | 第一行排 9 项。文字和生成式扩展折到第二行，靠左对齐。 | 320 × 625.33 | tools-narrow.png |
| PR-TOOLS-105 | 从 320 宽开始。向左拖右边界 712 物理像素（474.67），松开。 | 停在宽 54，回到原来的一列。 | 54 × 625.33 | tools-min.png |

## 窄窗控件

| 控件或区域 | x | y | 宽 | 高 |
|---|---:|---:|---:|---:|
| 选择底板 | 13.33 | 18 | 24.67 | 24.67 |
| 向前选择轨道 | 48.67 | 24 | 19.33 | 16.67 |
| 波纹编辑 | 80 | 23.33 | 20 | 17.33 |
| 剃刀 | 114 | 23.33 | 15.33 | 15.33 |
| 外滑 | 143.33 | 23.33 | 20.67 | 17.33 |
| 钢笔 | 177.33 | 22.67 | 16 | 16 |
| 矩形 | 209.33 | 23.33 | 18.67 | 17.33 |
| 对象蒙版 | 243.33 | 22.67 | 16.67 | 17.33 |
| 手形 | 274 | 22 | 18 | 18.67 |
| 文字 | 18.67 | 55.33 | 17.33 | 17.33 |
| 生成式扩展边框 | 46 | 50.67 | 23.33 | 23.33 |

## 单列和换行位置

各列按 x / y / 宽 / 高 排列，单位为 100% 像素。以工具面板左上角为原点。取 RGB 最大分量大于 88 的可见部分，包括分组三角和选中底板。点击边界没量。生成式扩展只读位置，没有调用。

从 101 的单列图开始，选中底板左上角为 (20,27)〔13.33,18〕。变为 103 的一排后，左上角移到 (36,11)〔24,7.33〕。104 的两排从原来的 (20,27)〔13.33,18〕起排，第 10 项回到第 1 项正下方。每项取 38 × 38〔25.33 × 25.33〕的同一局部区域比对，三个宽度下 11 项均逐像素一致。105 缩回单列后整张图与 101 完全一致。

七个分组的右下角有相同的 5 × 5〔3.33 × 3.33〕亮色三角区域，实色为 #B0B0B0。单列第 2 行从 (49,104)〔32.67,69.33〕起，其他组按行号每行平移 48〔32〕。各项的 groupMarkPhysical 和 groupMark100 给出对应位置。

上表窄窗的波纹编辑图形原记宽 29〔19.33〕。按同一亮度阈值计入左端与右下角三角后，宽为 30〔20〕。长按分组小图上的工具间距小于单列原图，只核对菜单内容。弹出菜单的原始像素没量。

| 工具 | 单列 101、105 | 一排 103 | 两排 104 | 分组三角 |
|---|---|---|---|---|
| 选择工具 | 13.33 / 18 / 24.67 / 24.67 | 24 / 7.33 / 24.67 / 24.67 | 13.33 / 18 / 24.67 / 24.67 | 无 |
| 向前选择轨道工具 | 16.67 / 56 / 19.33 / 16.67 | 59.33 / 13.33 / 19.33 / 16.67 | 48.67 / 24 / 19.33 / 16.67 | 有 |
| 波纹编辑工具 | 16 / 87.33 / 20 / 17.33 | 90.67 / 12.67 / 20 / 17.33 | 80 / 23.33 / 20 / 17.33 | 有 |
| 剃刀工具 | 18 / 119.33 / 15.33 / 15.33 | 124.67 / 12.67 / 15.33 / 15.33 | 114 / 23.33 / 15.33 / 15.33 | 无 |
| 外滑工具 | 15.33 / 151.33 / 20.67 / 17.33 | 154 / 12.67 / 20.67 / 17.33 | 143.33 / 23.33 / 20.67 / 17.33 | 有 |
| 钢笔工具 | 17.33 / 182.67 / 16 / 16 | 188 / 12 / 16 / 16 | 177.33 / 22.67 / 16 / 16 | 无 |
| 矩形工具 | 17.33 / 215.33 / 18.67 / 17.33 | 220 / 12.67 / 18.67 / 17.33 | 209.33 / 23.33 / 18.67 / 17.33 | 有 |
| 对象蒙版工具 | 19.33 / 247.33 / 16.67 / 17.33 | 254 / 12.67 / 16.67 / 17.33 | 243.33 / 23.33 / 16.67 / 17.33 | 有 |
| 手形工具 | 18 / 278 / 18 / 18.67 | 284.67 / 11.33 / 18 / 18.67 | 274 / 22 / 18 / 18.67 | 有 |
| 文字工具 | 18.67 / 311.33 / 17.33 / 17.33 | 317.33 / 12.67 / 17.33 / 17.33 | 18.67 / 55.33 / 17.33 / 17.33 | 有 |
| 生成式扩展工具 | 14 / 338.67 / 23.33 / 23.33 | 344.67 / 8 / 23.33 / 23.33 | 46 / 50.67 / 23.33 / 23.33 | 无 |

## 长按分组

1. 第 2 行，向前选择轨道工具 A、向后选择轨道工具 Shift+A。图 tools-row-2.png
2. 第 3 行，波纹编辑工具 B、滚动编辑工具 N、比率拉伸工具 R、重新混合工具。图 tools-row-3.png
3. 第 5 行，外滑工具 Y、内滑工具 U。图 tools-row-5.png
4. 第 7 行，矩形工具、椭圆工具、多边形工具。图 tools-row-7.png
5. 第 8 行，对象蒙版工具、椭圆蒙版工具、矩形蒙版工具、钢笔蒙版工具。图 tools-row-8.png
6. 第 9 行，手形工具 H、缩放工具 Z。图 tools-row-9.png
7. 第 10 行，文字工具 T、垂直文字工具。图 tools-row-10.png

## 量尺与颜色

JSON 的每个 sample 按行列出亮字和控件的可见范围。相邻笔画可能合在一起，不能从中推断点击区域。色值取自界面显示。四个尺寸都在停靠状态量取，含黑边。此处最小指横向拖分隔线能达到的最窄值。

第 101 项的可见项和第 102 项的展开项对应的 pr:tool ID 逐个列在 JSON。工具清单所记 75 物理像素是去掉两侧黑边后的宽度。

## 旧规格核对

旧规格中的范围选择和对象选择在本机工具栏及默认命令表中都没见到。键位表也没有 Ctrl+Alt+G、Ctrl+Alt+O 两个默认绑定。对象蒙版工具在第 8 行，快捷键窗口把它列在未绑定项内。没有测其他系统和其他版本。

## 按键与面板焦点

同一条 25 fps 测试序列，指示器在第 50 帧。工具栏保持左侧单列。依次按下表顺序试键，每次按下后松开。第一轮点时间轴标签再开始，第二轮点节目监视器标签再开始。第二轮每次读到的焦点边框均在节目监视器。两轮得到的每张对应工具栏局部图逐像素相同。13 张局部图彼此不同，组内切换会换图案。只根据 #066CE7 实色像素量蓝底，外周抗锯齿不计入。工具栏仅截上面有按钮的部分。第三轮先切回选择工具，单击项目面板搜索框 (195,131)〔130,87.33〕，坐标相对浮窗客户区左上角。看到蓝色焦点框和插入符后再依次按键，期间不清空。最后完整输入为 vaAbnrcyuphzt，计数变为 0。按 Esc 后搜索清空，计数回到 7。下文工具位置相对停靠栏左上角。下文点位先给 150% 实测物理像素，〔〕内为 100% 像素。表格为 100% 像素。

### PR-TOOLS-106 选择工具 / V

「pr:panel/tools」、「pr:tool/selection」、「pr:panel/timeline」、「pr:panel/program-monitor」、「pr:panel/project」

前两轮当前工具为选择工具。按 V。

两轮都仍为选择工具，第 1 行蓝底。项目搜索框内追加 v，工具栏保持选择工具。

| 控件 | x | y | 宽 | 高 |
|---|---:|---:|---:|---:|
| 蓝底 | 14 | 18.67 | 23.33 | 23.33 |

本机图名为 tools-key-selection.png。尺寸 91 × 556〔60.67 × 370.67〕。

另见本机图 tools-program-selection.png、tools-focus-program.png、tools-search-selection.png、project-key-selection.png、tools-search-project.png。

### PR-TOOLS-107 向前选择轨道工具 / A

「pr:panel/tools」、「pr:tool/track-select-forward」、「pr:panel/timeline」、「pr:panel/program-monitor」、「pr:panel/project」

前两轮当前工具为选择工具。按 A。

两轮都改为向前选择轨道工具，第 2 行蓝底。项目搜索框内追加 a，工具栏保持选择工具。

| 控件 | x | y | 宽 | 高 |
|---|---:|---:|---:|---:|
| 蓝底 | 14 | 50.67 | 23.33 | 23.33 |

本机图名为 tools-key-track-select-forward.png。尺寸 91 × 556〔60.67 × 370.67〕。

另见本机图 tools-program-track-select-forward.png、tools-search-track-select-forward.png、project-key-track-select-forward.png。

### PR-TOOLS-108 向后选择轨道工具 / Shift+A

「pr:panel/tools」、「pr:tool/track-select-backward」、「pr:panel/timeline」、「pr:panel/program-monitor」、「pr:panel/project」

前两轮当前工具为向前选择轨道工具。按 Shift+A。

两轮都改为向后选择轨道工具，第 2 行蓝底。项目搜索框内追加 A，工具栏保持选择工具。

| 控件 | x | y | 宽 | 高 |
|---|---:|---:|---:|---:|
| 蓝底 | 14 | 50.67 | 23.33 | 23.33 |

本机图名为 tools-key-track-select-backward.png。尺寸 91 × 556〔60.67 × 370.67〕。

另见本机图 tools-program-track-select-backward.png、tools-search-track-select-backward.png、project-key-track-select-backward.png。

### PR-TOOLS-109 波纹编辑工具 / B

「pr:panel/tools」、「pr:tool/ripple-edit」、「pr:panel/timeline」、「pr:panel/program-monitor」、「pr:panel/project」

前两轮当前工具为向后选择轨道工具。按 B。

两轮都改为波纹编辑工具，第 3 行蓝底。项目搜索框内追加 b，工具栏保持选择工具。

| 控件 | x | y | 宽 | 高 |
|---|---:|---:|---:|---:|
| 蓝底 | 14 | 82.67 | 23.33 | 23.33 |

本机图名为 tools-key-ripple-edit.png。尺寸 91 × 556〔60.67 × 370.67〕。

另见本机图 tools-program-ripple-edit.png、tools-search-ripple-edit.png、project-key-ripple-edit.png。

### PR-TOOLS-110 滚动编辑工具 / N

「pr:panel/tools」、「pr:tool/rolling-edit」、「pr:panel/timeline」、「pr:panel/program-monitor」、「pr:panel/project」

前两轮当前工具为波纹编辑工具。按 N。

两轮都改为滚动编辑工具，第 3 行蓝底。项目搜索框内追加 n，工具栏保持选择工具。

| 控件 | x | y | 宽 | 高 |
|---|---:|---:|---:|---:|
| 蓝底 | 14 | 82.67 | 23.33 | 23.33 |

本机图名为 tools-key-rolling-edit.png。尺寸 91 × 556〔60.67 × 370.67〕。

另见本机图 tools-program-rolling-edit.png、tools-search-rolling-edit.png、project-key-rolling-edit.png。

### PR-TOOLS-111 比率拉伸工具 / R

「pr:panel/tools」、「pr:tool/rate-stretch」、「pr:panel/timeline」、「pr:panel/program-monitor」、「pr:panel/project」

前两轮当前工具为滚动编辑工具。按 R。

两轮都改为比率拉伸工具，第 3 行蓝底。项目搜索框内追加 r，工具栏保持选择工具。

| 控件 | x | y | 宽 | 高 |
|---|---:|---:|---:|---:|
| 蓝底 | 14 | 82.67 | 23.33 | 23.33 |

本机图名为 tools-key-rate-stretch.png。尺寸 91 × 556〔60.67 × 370.67〕。

另见本机图 tools-program-rate-stretch.png、tools-search-rate-stretch.png、project-key-rate-stretch.png。

### PR-TOOLS-112 剃刀工具 / C

「pr:panel/tools」、「pr:tool/razor」、「pr:panel/timeline」、「pr:panel/program-monitor」、「pr:panel/project」

前两轮当前工具为比率拉伸工具。按 C。

两轮都改为剃刀工具，第 4 行蓝底。项目搜索框内追加 c，工具栏保持选择工具。

| 控件 | x | y | 宽 | 高 |
|---|---:|---:|---:|---:|
| 蓝底 | 14 | 114.67 | 23.33 | 23.33 |

本机图名为 tools-key-razor.png。尺寸 91 × 556〔60.67 × 370.67〕。

另见本机图 tools-program-razor.png、tools-search-razor.png、project-key-razor.png。

### PR-TOOLS-113 外滑工具 / Y

「pr:panel/tools」、「pr:tool/slip」、「pr:panel/timeline」、「pr:panel/program-monitor」、「pr:panel/project」

前两轮当前工具为剃刀工具。按 Y。

两轮都改为外滑工具，第 5 行蓝底。项目搜索框内追加 y，工具栏保持选择工具。

| 控件 | x | y | 宽 | 高 |
|---|---:|---:|---:|---:|
| 蓝底 | 14 | 146.67 | 23.33 | 23.33 |

本机图名为 tools-key-slip.png。尺寸 91 × 556〔60.67 × 370.67〕。

另见本机图 tools-program-slip.png、tools-search-slip.png、project-key-slip.png。

### PR-TOOLS-114 内滑工具 / U

「pr:panel/tools」、「pr:tool/slide」、「pr:panel/timeline」、「pr:panel/program-monitor」、「pr:panel/project」

前两轮当前工具为外滑工具。按 U。

两轮都改为内滑工具，第 5 行蓝底。项目搜索框内追加 u，工具栏保持选择工具。

| 控件 | x | y | 宽 | 高 |
|---|---:|---:|---:|---:|
| 蓝底 | 14 | 146.67 | 23.33 | 23.33 |

本机图名为 tools-key-slide.png。尺寸 91 × 556〔60.67 × 370.67〕。

另见本机图 tools-program-slide.png、tools-search-slide.png、project-key-slide.png。

### PR-TOOLS-115 钢笔工具 / P

「pr:panel/tools」、「pr:tool/pen」、「pr:panel/timeline」、「pr:panel/program-monitor」、「pr:panel/project」

前两轮当前工具为内滑工具。按 P。

两轮都改为钢笔工具，第 6 行蓝底。项目搜索框内追加 p，工具栏保持选择工具。

| 控件 | x | y | 宽 | 高 |
|---|---:|---:|---:|---:|
| 蓝底 | 14 | 178.67 | 23.33 | 23.33 |

本机图名为 tools-key-pen.png。尺寸 91 × 556〔60.67 × 370.67〕。

另见本机图 tools-program-pen.png、tools-search-pen.png、project-key-pen.png。

### PR-TOOLS-116 手形工具 / H

「pr:panel/tools」、「pr:tool/hand」、「pr:panel/timeline」、「pr:panel/program-monitor」、「pr:panel/project」

前两轮当前工具为钢笔工具。按 H。

两轮都改为手形工具，第 9 行蓝底。项目搜索框内追加 h，工具栏保持选择工具。

| 控件 | x | y | 宽 | 高 |
|---|---:|---:|---:|---:|
| 蓝底 | 14 | 274.67 | 23.33 | 23.33 |

本机图名为 tools-key-hand.png。尺寸 91 × 556〔60.67 × 370.67〕。

另见本机图 tools-program-hand.png、tools-search-hand.png、project-key-hand.png。

### PR-TOOLS-117 缩放工具 / Z

「pr:panel/tools」、「pr:tool/zoom」、「pr:panel/timeline」、「pr:panel/program-monitor」、「pr:panel/project」

前两轮当前工具为手形工具。按 Z。

两轮都改为缩放工具，第 9 行蓝底。项目搜索框内追加 z，工具栏保持选择工具。

| 控件 | x | y | 宽 | 高 |
|---|---:|---:|---:|---:|
| 蓝底 | 14 | 274.67 | 23.33 | 23.33 |

本机图名为 tools-key-zoom.png。尺寸 91 × 556〔60.67 × 370.67〕。

另见本机图 tools-program-zoom.png、tools-search-zoom.png、project-key-zoom.png。

### PR-TOOLS-118 文字工具 / T

「pr:panel/tools」、「pr:tool/type」、「pr:panel/timeline」、「pr:panel/program-monitor」、「pr:panel/project」

前两轮当前工具为缩放工具。按 T。

两轮都改为文字工具，第 10 行蓝底。项目搜索框内追加 t，工具栏保持选择工具。

| 控件 | x | y | 宽 | 高 |
|---|---:|---:|---:|---:|
| 蓝底 | 14 | 306.67 | 23.33 | 23.33 |

本机图名为 tools-key-type.png。尺寸 91 × 556〔60.67 × 370.67〕。

另见本机图 tools-program-type.png、tools-search-type.png、project-key-type.png、tools-search-project-after.png。

### PR-TOOLS-119 字幕页没有字幕时点击灰色搜索区

「pr:panel/tools」、「pr:panel/text」、「pr:tool/selection」、「pr:tool/track-select-forward」

时间轴已撤销最后一条字幕轨。文本面板仍在字幕页，搜索区灰显。单击面板内 (141,118)〔94,78.67〕。先按 V，再按 A。

没有看见输入光标或搜索框的蓝色焦点环，未输入字母。V 后仍是选择工具，A 后切到向前选择轨道工具。只点搜索区不保证已进入文字输入。

本机图名为 tools-input-track-select-forward.png。尺寸 91 × 556〔60.67 × 370.67〕。

另见本机图 text-search-tools-start.png、tools-input-selection.png、text-key-selection.png、text-key-track-select-forward.png、text-search-tools-after.png。

## 无标签时的上沿

视频序列已打开。工具独立停靠在下半部，没有标签。面板外沿左上在屏幕 (742,1120)〔494.67,746.67〕。以该点为原点。下文点位先给 150% 实测物理像素，〔〕内为 100% 像素。表格为 100% 像素。

### PR-TOOLS-120 顶部静止和悬停

「pr:panel/tools」

宽 81〔54〕。焦点在别处。先移走指针。沿中线 x 40〔26.67〕从 y 2〔1.33〕往下移。在 7、15、22〔4.67、10、14.67〕各停约 0.8 秒。

顶端有 3〔2〕厚黑边 #000000。内部先是 24〔16〕高的整块 #1D1D1D，直到第一枚工具蓝底。没有看到单独的横条、圆点或凸起把手。三张悬停图和初始图逐像素一致。y 2〔1.33〕为上下调尺寸指针，y 4〔2.67〕已恢复普通箭头。

| 控件 | x | y | 宽 | 高 |
|---|---:|---:|---:|---:|
| 黑色上沿 | 0 | 0 | 54 | 2 |
| 顶部空白 | 2 | 2 | 50 | 16 |

本机图名为 tools-b-top-idle.png。尺寸 81 × 110〔54 × 73.33〕。

另见本机图 tools-b-top-y7.png、tools-b-top-y15.png、tools-b-top-y22.png、tools-b-top-y32.png、tools-b-hover-strip.png。

### PR-TOOLS-121 有焦点时的上沿

「pr:panel/tools」

独立停靠，无标签。点顶部空白 (40,15)〔26.67,10〕 后移走指针，再停回原处约半秒。

焦点框顶部是 #4096F3，厚 1〔0.67〕。该蓝线沿两边继续向下，没有额外的把手。悬停前后截图一致。

| 控件 | x | y | 宽 | 高 |
|---|---:|---:|---:|---:|
| 焦点蓝线 | 2 | 2 | 50 | 0.67 |

本机图名为 tools-b-focus.png。尺寸 81 × 134〔54 × 89.33〕。

另见本机图 tools-b-focusover.png。

### PR-TOOLS-122 按住顶部空白下拖

「pr:panel/tools」

面板已经有焦点。在 (40,15)〔26.67,10〕 按住左键约 0.37 秒，下拖至 (40,50)〔26.67,33.33〕。先按 Esc 再松鼠标。

按住时截图与仅有焦点时一致。拖动途中没有看到独立把手、浮窗或者停靠预览。松手后面板仍在原位。此处未试拖出面板。

本机图名为 tools-b-topdown.png。尺寸 81 × 134〔54 × 89.33〕。

另见本机图 tools-b-grab.png、tools-b-release.png。

## 向前、向后选择轨道工具

时间轴有焦点。25 fps，四对链接音视频在 V1、A1 无缝排列。第 1 至 4 对的起点分别是 0、800、1600、2400，尾部边界为 3200。V1、A1 为目标，未锁定。V2 空。每次单击后播放头仍在 967，未写入序列入出点。位置以时间轴面板左上角为原点。两次切换工具前后均检查了工具栏选中行。下文点位先给 150% 实测物理像素，〔〕内为 100% 像素。

123 至 130 开着链接选择。131 至 138 点时间轴 (135,98)〔90,65.33〕 关掉链接选择，打开序列菜单核对勾已消失。测完点回，核对菜单恢复勾选。用 Shift+A 激活向后选择工具后先把组合键全部松开。文中 Shift 单击是之后另外按住的 Shift。

### PR-TOOLS-123 向前选择，点第二段画面

「pr:panel/tools」、「pr:tool/track-select-forward」、「pr:panel/timeline」、「pr:menu/sequence.linked-selection」

点空白取消选择，按 A。单击 (789,474)〔526,316〕。

有白框的段号为 V1 2、3、4，A1 2、3、4。第二段本身也在内。

本机图名为 timeline-b-fstv.png。尺寸 1945 × 938〔1296.67 × 625.33〕。

另见本机图 tools-c-forward.png。

### PR-TOOLS-124 向前选择，点第三段声音

「pr:panel/tools」、「pr:tool/track-select-forward」、「pr:panel/timeline」、「pr:menu/sequence.linked-selection」

保留 123 的白框。单击 (1161,592)〔774,394.67〕。

有白框的段号为 V1 3、4，A1 3、4。两轨的第二段都失去白框。

本机图名为 timeline-b-fsta.png。尺寸 1945 × 938〔1296.67 × 625.33〕。

### PR-TOOLS-125 向前选择，Shift 点第二段画面

「pr:panel/tools」、「pr:tool/track-select-forward」、「pr:panel/timeline」、「pr:menu/sequence.linked-selection」

保留 124 的白框。按住 Shift 单击 (789,474)〔526,316〕，再松开 Shift。

有白框的段号为 V1 2、3、4，A1 2、3、4。链接声音仍被一起选中。按住 Shift 后指针改变，松开后恢复。

本机图名为 timeline-b-fstshift.png。尺寸 1945 × 938〔1296.67 × 625.33〕。

### PR-TOOLS-126 向前选择，点 V2 空白

「pr:panel/tools」、「pr:tool/track-select-forward」、「pr:panel/timeline」、「pr:menu/sequence.linked-selection」

保留 125 的白框。单击 (789,368)〔526,245.33〕。

有白框的段号为 V1 2、3、4，A1 2、3、4。V2 为空。这一次点空处前后相同，见关闭链接后换位置的对照。

本机图名为 timeline-b-fstempty.png。尺寸 1945 × 938〔1296.67 × 625.33〕。

### PR-TOOLS-127 向后选择，点第三段画面

「pr:panel/tools」、「pr:tool/track-select-backward」、「pr:panel/timeline」、「pr:menu/sequence.linked-selection」

按 Shift+A 切到向后选择轨道工具，松开两个键。单击 (1161,474)〔774,316〕。

有白框的段号为 V1 1、2、3，A1 1、2、3。只留下第三对及其左边的片段。

本机图名为 timeline-b-bstv.png。尺寸 1945 × 938〔1296.67 × 625.33〕。

另见本机图 tools-c-backward.png。

### PR-TOOLS-128 向后选择，点第二段声音

「pr:panel/tools」、「pr:tool/track-select-backward」、「pr:panel/timeline」、「pr:menu/sequence.linked-selection」

保留 127 的白框。单击 (789,592)〔526,394.67〕。

有白框的段号为 V1 1、2，A1 1、2。两轨第三段均失去白框。

本机图名为 timeline-b-bsta.png。尺寸 1945 × 938〔1296.67 × 625.33〕。

### PR-TOOLS-129 向后选择，Shift 点第三段声音

「pr:panel/tools」、「pr:tool/track-select-backward」、「pr:panel/timeline」、「pr:menu/sequence.linked-selection」

保留 128 的白框。按住 Shift 单击 (1161,592)〔774,394.67〕，再松开 Shift。

有白框的段号为 V1 1、2、3，A1 1、2、3。链接画面也被选中。按住 Shift 后指针改变，松开后恢复。

本机图名为 timeline-b-bstshift.png。尺寸 1945 × 938〔1296.67 × 625.33〕。

### PR-TOOLS-130 向后选择，点 V2 空白

「pr:panel/tools」、「pr:tool/track-select-backward」、「pr:panel/timeline」、「pr:menu/sequence.linked-selection」

保留 129 的白框。单击 (1161,368)〔774,245.33〕。

有白框的段号为 V1 1、2、3，A1 1、2、3。本次选区不变，点 V2 前后均只到第三段。

本机图名为 timeline-b-bstempty.png。尺寸 1945 × 938〔1296.67 × 625.33〕。

### PR-TOOLS-131 向前选择，Shift 限在 V1

「pr:panel/tools」、「pr:tool/track-select-forward」、「pr:panel/timeline」、「pr:menu/sequence.linked-selection」

关闭链接选择，取消白框，按 A。按住 Shift 单击 (789,474)〔526,316〕，再松开 Shift。

有白框的段号为 V1 2、3、4，A1 无。声音轨没有白框。对照 125。按住 Shift 后指针改变，松开后恢复。

本机图名为 timeline-b-fsolo.png。尺寸 1945 × 938〔1296.67 × 625.33〕。

### PR-TOOLS-132 向前选择，普通单击 A1

「pr:panel/tools」、「pr:tool/track-select-forward」、「pr:panel/timeline」、「pr:menu/sequence.linked-selection」

仍关着链接选择，保留 131 的白框。单击 (1161,592)〔774,394.67〕。

有白框的段号为 V1 3、4，A1 3、4。两轨都从第三段开始选，第二段失去白框。

本机图名为 timeline-b-fsoloav.png。尺寸 1945 × 938〔1296.67 × 625.33〕。

### PR-TOOLS-133 向前选择，Shift 点空轨

「pr:panel/tools」、「pr:tool/track-select-forward」、「pr:panel/timeline」、「pr:menu/sequence.linked-selection」

保留 132 的白框。按住 Shift 单击 (789,368)〔526,245.33〕，再松开 Shift。

有白框的段号为 V1 无，A1 无。原白框全部消失。按住 Shift 后指针改变，松开后恢复。

本机图名为 timeline-b-fsoloempty.png。尺寸 1945 × 938〔1296.67 × 625.33〕。

### PR-TOOLS-134 向前选择，普通单击空轨

「pr:panel/tools」、「pr:tool/track-select-forward」、「pr:panel/timeline」、「pr:menu/sequence.linked-selection」

V2 为空，各轨没有白框。单击 (1161,368)〔774,245.33〕。

有白框的段号为 V1 3、4，A1 3、4。虽然按在空轨，V1、A1 都从第三段开始选。

本机图名为 timeline-b-fsoloemptyall.png。尺寸 1945 × 938〔1296.67 × 625.33〕。

### PR-TOOLS-135 向后选择，Shift 限在 A1

「pr:panel/tools」、「pr:tool/track-select-backward」、「pr:panel/timeline」、「pr:menu/sequence.linked-selection」

按 Shift+A 切换为向后选择，松开两键。按住 Shift 单击 (1161,592)〔774,394.67〕，再松开 Shift。

有白框的段号为 V1 无，A1 1、2、3。只选中第三段声音及前面的声音。对照 129。按住 Shift 后指针改变，松开后恢复。

本机图名为 timeline-b-bsolo.png。尺寸 1945 × 938〔1296.67 × 625.33〕。

### PR-TOOLS-136 向后选择，普通单击 V1

「pr:panel/tools」、「pr:tool/track-select-backward」、「pr:panel/timeline」、「pr:menu/sequence.linked-selection」

仍关着链接选择，保留 135 的白框。单击 (789,474)〔526,316〕。

有白框的段号为 V1 1、2，A1 1、2。画面、声音均选到第二段。

本机图名为 timeline-b-bsoloav.png。尺寸 1945 × 938〔1296.67 × 625.33〕。

### PR-TOOLS-137 向后选择，Shift 点空轨

「pr:panel/tools」、「pr:tool/track-select-backward」、「pr:panel/timeline」、「pr:menu/sequence.linked-selection」

保留 136 的白框。按住 Shift 单击 (1161,368)〔774,245.33〕，再松开 Shift。

有白框的段号为 V1 无，A1 无。原白框全部消失。按住 Shift 后指针改变，松开后恢复。

本机图名为 timeline-b-bsoloempty.png。尺寸 1945 × 938〔1296.67 × 625.33〕。

### PR-TOOLS-138 向后选择，普通单击空轨

「pr:panel/tools」、「pr:tool/track-select-backward」、「pr:panel/timeline」、「pr:menu/sequence.linked-selection」

V2 为空，各轨没有白框。单击 (789,368)〔526,245.33〕。

有白框的段号为 V1 1、2，A1 1、2。空轨上的横坐标决定两轨都选到第二段。点回链接选择，按 A 再按 V 恢复原工具，保存后四对片段和原始区间一致。

本机图名为 timeline-b-bsoloemptyall.png。尺寸 1945 × 938〔1296.67 × 625.33〕。

另见本机图 tools-c-pointer.png。

## 选择轨道时拖动鼠标

时间轴面板为坐标原点。沿用 123 的四对链接片段，吸附、同步锁定、链接选择开，标尺每 800 帧约 360〔240〕像素。播放头固定在第 967 帧。每次都从原来的四对开始，向前工具在 V1 第二段 (789,474)〔526,316〕 按下，向后工具在 V1 第三段 (1161,474)〔774,316〕 按下。下文点位先给 150% 实测物理像素，〔〕内为 100% 像素。

### PR-TOOLS-139 把第二对及后面所有片段向右拖

「pr:panel/tools」、「pr:tool/track-select-forward」、「pr:panel/timeline」、「pr:menu/sequence.linked-selection」、「pr:menu/sequence.snap-in-timeline」、「pr:menu/edit.undo」

使用向前选择轨道工具。右移 23〔15.33〕像素，停一下。继续到总位移 45〔30〕像素，松开。

提示从 +00:00:02:03 到 +00:00:04:00。第一对不动，第 2 至 4 对均右移 100 帧，起点为 900、1700、2500。V1、A1 都空出 [800,900)，末端延长至 3300。第二至第四对白框保留，撤销后白框消失。编辑菜单写撤消。Ctrl+Z 一次恢复。

本机图名为 timeline-b-fwdrag1.png。尺寸 1945 × 938〔1296.67 × 625.33〕。

另见本机图 timeline-b-fwdrag1drag.png、timeline-b-fwdrag1to.png、timeline-b-fwdrag1undo.png。

### PR-TOOLS-140 拖动中按 Esc

「pr:panel/tools」、「pr:tool/track-select-forward」、「pr:panel/timeline」、「pr:menu/sequence.linked-selection」、「pr:menu/sequence.snap-in-timeline」

使用向前选择轨道工具。同方向拖到 45〔30〕像素。保持左键按下，按 Esc 再松鼠标。

还没松开鼠标时，指针已从拖动状态回到向前选轨状态。松手后四对区间不变，第二到第四对仍有白框。

本机图名为 timeline-b-fwcancel.png。尺寸 1945 × 938〔1296.67 × 625.33〕。

另见本机图 timeline-b-fwcanceldrag.png、timeline-b-fwcancelto.png、timeline-b-fwcancelesc.png。

### PR-TOOLS-141 选区已经顶到序列起点

「pr:panel/tools」、「pr:tool/track-select-backward」、「pr:panel/timeline」、「pr:menu/sequence.linked-selection」、「pr:menu/sequence.snap-in-timeline」

使用向后选择轨道工具。向左拖 45〔30〕像素后松开。

前三对出现白框。第一对左端仍为 0，四对片段都没有移动。

本机图名为 timeline-b-bwdrag1.png。尺寸 1945 × 938〔1296.67 × 625.33〕。

另见本机图 timeline-b-bwdrag1drag.png、timeline-b-bwdrag1to.png。

### PR-TOOLS-142 向前选择，拖动中切换 Shift

「pr:panel/tools」、「pr:tool/track-select-forward」、「pr:panel/timeline」、「pr:menu/sequence.linked-selection」、「pr:menu/sequence.snap-in-timeline」、「pr:menu/edit.undo」

使用向前选择轨道工具。先向右拖 23〔15.33〕像素，再按住 Shift，继续向右拖到总位移 45〔30〕。松开 Shift，继续到 63〔42〕后松开鼠标。

按修饰键前提示 +00:00:02:03。按住后提示回到 +00:00:00:00，预览回原位。松开后又能横移。最终提示 +00:00:06:17，第二段起点吸到 967。第二到第四对均右移 167 帧，第一对不动。末尾到 3367。编辑菜单写撤消。Ctrl+Z 一次恢复。

本机图名为 timeline-b-fwshift.png。尺寸 1945 × 938〔1296.67 × 625.33〕。

另见本机图 timeline-b-fwshiftdrag.png、timeline-b-fwshiftheld.png、timeline-b-fwshiftreleased.png、timeline-b-fwshiftundo.png。

### PR-TOOLS-143 向前选择，拖动中切换 Alt

「pr:panel/tools」、「pr:tool/track-select-forward」、「pr:panel/timeline」、「pr:menu/sequence.linked-selection」、「pr:menu/sequence.snap-in-timeline」、「pr:menu/edit.undo」

使用向前选择轨道工具。先向右拖 23〔15.33〕像素，再按住 Alt，继续向右拖到总位移 45〔30〕。松开 Alt，继续到 63〔42〕后松开鼠标。

按修饰键前提示 +00:00:02:03。按住时提示 +00:00:04:00。按下和松开时未测到指针变化。此处先松键，不能据此判断一直按到放下是否复制。最终提示 +00:00:06:17，第二段起点吸到 967。第二到第四对均右移 167 帧，第一对不动。末尾到 3367。编辑菜单写撤消。Ctrl+Z 一次恢复。

本机图名为 timeline-b-fwalt.png。尺寸 1945 × 938〔1296.67 × 625.33〕。

另见本机图 timeline-b-fwaltdrag.png、timeline-b-fwaltheld.png、timeline-b-fwaltreleased.png、timeline-b-fwaltundo.png。

### PR-TOOLS-144 向前选择，拖动中切换 Ctrl

「pr:panel/tools」、「pr:tool/track-select-forward」、「pr:panel/timeline」、「pr:menu/sequence.linked-selection」、「pr:menu/sequence.snap-in-timeline」、「pr:menu/edit.undo」

使用向前选择轨道工具。先向右拖 23〔15.33〕像素，再按住 Ctrl，继续向右拖到总位移 45〔30〕。松开 Ctrl，继续到 63〔42〕后松开鼠标。

按修饰键前提示 +00:00:02:03。按住时指针改变，插入位置出现竖虚线和多轨三角标，提示 +00:00:04:00。松键后指针和预览恢复普通拖动。最终提示 +00:00:06:17，第二段起点吸到 967。第二到第四对均右移 167 帧，第一对不动。末尾到 3367。编辑菜单写撤消。Ctrl+Z 一次恢复。

本机图名为 timeline-b-fwctrl.png。尺寸 1945 × 938〔1296.67 × 625.33〕。

另见本机图 timeline-b-fwctrldrag.png、timeline-b-fwctrlheld.png、timeline-b-fwctrlreleased.png、timeline-b-fwctrlundo.png。

### PR-TOOLS-145 向后选择，拖动中切换 Shift

「pr:panel/tools」、「pr:tool/track-select-backward」、「pr:panel/timeline」、「pr:menu/sequence.linked-selection」、「pr:menu/sequence.snap-in-timeline」、「pr:menu/edit.undo」

使用向后选择轨道工具。先向右拖 23〔15.33〕像素，再按住 Shift，继续向右拖到总位移 45〔30〕。松开 Shift，继续到 63〔42〕后松开鼠标。

按修饰键前提示 +00:00:02:03。按住后提示回到 +00:00:00:00，预览回原位。松开后又能横移。最终提示 +00:00:06:17，第二段起点吸到 967。前三对起点为 167、967、1767。第四对缩为 [2567,3200)，源入点变为 967。编辑菜单写撤消。Ctrl+Z 一次恢复。

本机图名为 timeline-b-bwshift.png。尺寸 1945 × 938〔1296.67 × 625.33〕。

另见本机图 timeline-b-bwshiftdrag.png、timeline-b-bwshiftheld.png、timeline-b-bwshiftreleased.png、timeline-b-bwshiftundo.png。

### PR-TOOLS-146 向后选择，拖动中切换 Alt

「pr:panel/tools」、「pr:tool/track-select-backward」、「pr:panel/timeline」、「pr:menu/sequence.linked-selection」、「pr:menu/sequence.snap-in-timeline」、「pr:menu/edit.undo」

使用向后选择轨道工具。先向右拖 23〔15.33〕像素，再按住 Alt，继续向右拖到总位移 45〔30〕。松开 Alt，继续到 63〔42〕后松开鼠标。

按修饰键前提示 +00:00:02:03。按住时提示 +00:00:04:00。按下和松开时未测到指针变化。此处先松键，不能据此判断一直按到放下是否复制。最终提示 +00:00:06:17，第二段起点吸到 967。前三对起点为 167、967、1767。第四对缩为 [2567,3200)，源入点变为 967。编辑菜单写撤消。Ctrl+Z 一次恢复。

本机图名为 timeline-b-bwalt.png。尺寸 1945 × 938〔1296.67 × 625.33〕。

另见本机图 timeline-b-bwaltdrag.png、timeline-b-bwaltheld.png、timeline-b-bwaltreleased.png、timeline-b-bwaltundo.png。

### PR-TOOLS-147 向后选择，拖动中切换 Ctrl

「pr:panel/tools」、「pr:tool/track-select-backward」、「pr:panel/timeline」、「pr:menu/sequence.linked-selection」、「pr:menu/sequence.snap-in-timeline」、「pr:menu/edit.undo」

使用向后选择轨道工具。先向右拖 23〔15.33〕像素，再按住 Ctrl，继续向右拖到总位移 45〔30〕。松开 Ctrl，继续到 63〔42〕后松开鼠标。

按修饰键前提示 +00:00:02:03。按住时指针改变，插入位置出现竖虚线和多轨三角标，提示 +00:00:04:00。松键后指针和预览恢复普通拖动。最终提示 +00:00:06:17，第二段起点吸到 967。前三对起点为 167、967、1767。第四对缩为 [2567,3200)，源入点变为 967。编辑菜单写撤消。Ctrl+Z 一次恢复。

本机图名为 timeline-b-bwctrl.png。尺寸 1945 × 938〔1296.67 × 625.33〕。

另见本机图 timeline-b-bwctrldrag.png、timeline-b-bwctrlheld.png、timeline-b-bwctrlreleased.png、timeline-b-bwctrlundo.png。

## 波纹编辑、滚动编辑和比率拉伸

25 fps，链接选择、吸附、同步锁定开。V1、A1 为目标，四对片段在序列上依次为 [0,800)、[800,1600)、[1600,2400)、[2400,3200)。源入点依次为 0、800、0、800，源共 1600 帧。播放头保持在 967。拖动前均恢复原来的四对。坐标原点为时间轴面板左上角。监视器里的大数字是自制源帧号，左、右画面分别读出点前一帧和入点那帧。下文点位先给 150% 实测物理像素，〔〕内为 100% 像素。

### PR-TOOLS-148 波纹编辑，缩短左段尾部

「pr:panel/tools」、「pr:tool/ripple-edit」、「pr:panel/timeline」、「pr:panel/program-monitor」、「pr:menu/sequence.linked-selection」、「pr:menu/edit.undo」

工具键为 B，播放头在 967。从 (1022,474)〔681.33,316〕 向左拖 45〔30〕像素到 (977,474)〔651.33,316〕。按住约半秒读画面，再松开。

切点左侧亮黄 #FFBA00。提示 −00:00:04:00，时长 00:00:28:00。节目监视器左 1499、右 0。第二对缩为 [800,1500)。第三对仍从源 0 开始，在序列上移到 [1500,2300)，第四对也提前 100 帧。尾部到 3100。编辑菜单写撤消。Ctrl+Z 一次恢复。

本机图名为 timeline-b-ripout.png。尺寸 1945 × 938〔1296.67 × 625.33〕。

另见本机图 timeline-b-ripoutdrag.png、program-monitor-c-ripoutdrag.png、tools-c-ripple.png、timeline-b-ripoutundo.png。

### PR-TOOLS-149 波纹编辑，去掉右段开头

「pr:panel/tools」、「pr:tool/ripple-edit」、「pr:panel/timeline」、「pr:panel/program-monitor」、「pr:menu/sequence.linked-selection」、「pr:menu/edit.undo」

工具键为 B，播放头在 967。从 (1037,474)〔691.33,316〕 向右拖 45〔30〕像素到 (1082,474)〔721.33,316〕。按住约半秒读画面，再松开。

切点右侧亮黄。提示 +00:00:04:00，时长 00:00:28:00。监视器左 1599、右 100。第二对不动，第三对的序列起点仍为 1600，源入点改成 100，结束边界变成 2300。第四对提前 100 帧。尾部到 3100。编辑菜单写撤消。Ctrl+Z 一次恢复。

本机图名为 timeline-b-ripin.png。尺寸 1945 × 938〔1296.67 × 625.33〕。

另见本机图 timeline-b-ripindrag.png、program-monitor-c-ripindrag.png、timeline-b-ripinundo.png。

### PR-TOOLS-150 滚动编辑，共用切点右移

「pr:panel/tools」、「pr:tool/rolling-edit」、「pr:panel/timeline」、「pr:panel/program-monitor」、「pr:menu/sequence.linked-selection」、「pr:menu/edit.undo」

工具键为 N，播放头在 967。从 (669,474)〔446,316〕 向右拖 45〔30〕像素到 (714,474)〔476,316〕。按住约半秒读画面，再松开。

切点两侧都亮红 #FF0000。提示 +00:00:04:00，左右时长分别为 00:00:36:00、00:00:28:00。监视器左 899、右 900。第一对延到 900。第二对的序列起点和源入点同时从 800 变成 900，结束边界仍为 1600。后两对不动。编辑菜单写撤消。Ctrl+Z 一次恢复。

本机图名为 timeline-b-rollok.png。尺寸 1945 × 938〔1296.67 × 625.33〕。

另见本机图 timeline-b-rollokdrag.png、program-monitor-c-rollokdrag.png、tools-c-rolling.png、timeline-b-rollokundo.png。

### PR-TOOLS-151 滚动编辑，左段已用到源尾

「pr:panel/tools」、「pr:tool/rolling-edit」、「pr:panel/timeline」、「pr:panel/program-monitor」、「pr:menu/sequence.linked-selection」

工具键为 N，播放头在 967。从 (1029,474)〔686,316〕 向右拖 45〔30〕像素到 (1074,474)〔716,316〕。按住约半秒读画面，再松开。

两侧红边停在 1600。时间差为零，两个时长都是 00:00:32:00，旁边提示视频已达素材限制。监视器左 1599、右 0。松手后 V1 和 A1 的四个区间和源入点都没变。未按撤销。

本机图名为 timeline-b-rollstop.png。尺寸 1945 × 938〔1296.67 × 625.33〕。

另见本机图 timeline-b-rollstopdrag.png、program-monitor-c-rollstopdrag.png。

### PR-TOOLS-152 缩短第二段并保留素材范围

「pr:panel/tools」、「pr:tool/rate-stretch」、「pr:panel/timeline」、「pr:panel/program-monitor」、「pr:menu/sequence.linked-selection」、「pr:menu/edit.undo」

工具键为 R，播放头在 967。从 (1022,474)〔681.33,316〕 向左拖 45〔30〕像素到 (977,474)〔651.33,316〕。按住约半秒读画面，再松开。

提示 −00:00:04:00，时长 00:00:28:00。节目监视器保留单画面 967。第二对缩到 [800,1500)，仍有白框。视频名称旁出现 114.29%。保存后视频和声音速度均为 1.1428571428571428 倍。第三对不动，留下 [1500,1600) 的空白，序列仍长 3200 帧。编辑菜单写撤消。Ctrl+Z 一次恢复。

本机图名为 timeline-b-rateshort.png。尺寸 1945 × 938〔1296.67 × 625.33〕。

另见本机图 timeline-b-rateshortdrag.png、program-monitor-c-rateshortdrag.png、tools-c-stretch.png、timeline-b-rateshortundo.png。

## 外滑 / Slip 和内滑 / Slide

沿用 148 的四对片段、面板原点和标尺缩放。每次从未修剪状态开始。拖动时节目监视器下方出现两个大时码，按 25 fps 换算为源帧号。画面上方还显示小图。部分大图相互遮挡，没看清的数字不从工程反推。下列 JSON 的 previewSourceFrames 按下方两列时码从左到右换算。下文点位先给 150% 实测物理像素，〔〕内为 100% 像素。

### PR-TOOLS-153 外滑，第二段右拖

「pr:panel/tools」、「pr:tool/slip」、「pr:panel/timeline」、「pr:panel/program-monitor」、「pr:menu/sequence.linked-selection」、「pr:menu/edit.undo」

工具键为 Y，播放头在 967。从 (789,474)〔526,316〕 向右拖 45〔30〕像素到 (834,474)〔556,316〕。按住约半秒读画面，再松开。

拖动提示 +00:00:04:00。节目监视器上方两侧小图分别是 799 和 0。下方时码 00:00:28:00、00:00:59:24。第二对保留 [800,1600) 和白框，源入点从 800 减到 700，使用源 [700,1500)。相邻片段不动。编辑菜单写撤消。Ctrl+Z 一次恢复。

本机图名为 timeline-b-slip2r.png。尺寸 1945 × 938〔1296.67 × 625.33〕。

另见本机图 timeline-b-slip2rdrag.png、program-monitor-c-slip2rdrag.png、tools-c-slip.png、timeline-b-slip2rundo.png。

### PR-TOOLS-154 外滑，第二段已用到源尾

「pr:panel/tools」、「pr:tool/slip」、「pr:panel/timeline」、「pr:panel/program-monitor」、「pr:menu/sequence.linked-selection」

工具键为 Y，播放头在 967。从 (789,474)〔526,316〕 向左拖 45〔30〕像素到 (744,474)〔496,316〕。按住约半秒读画面，再松开。

拖动提示为零。下方时码 00:00:32:00、00:01:03:24。第二对均有白框，源入点仍是 800，所有区间未变。未按撤销。

本机图名为 timeline-b-slip2l.png。尺寸 1945 × 938〔1296.67 × 625.33〕。

另见本机图 timeline-b-slip2ldrag.png、program-monitor-c-slip2ldrag.png。

### PR-TOOLS-155 外滑，第三段左拖

「pr:panel/tools」、「pr:tool/slip」、「pr:panel/timeline」、「pr:panel/program-monitor」、「pr:menu/sequence.linked-selection」、「pr:menu/edit.undo」

工具键为 Y，播放头在 967。从 (1161,474)〔774,316〕 向左拖 45〔30〕像素到 (1116,474)〔744,316〕。按住约半秒读画面，再松开。

提示 −00:00:04:00。上方两侧小图显示 1599 和 800。下方时码 00:00:04:00、00:00:35:24。第三对保留 [1600,2400)，源入点从 0 加到 100，使用源 [100,900)。相邻片段不动。编辑菜单写撤消。Ctrl+Z 一次恢复。

本机图名为 timeline-b-slip3l.png。尺寸 1945 × 938〔1296.67 × 625.33〕。

另见本机图 timeline-b-slip3ldrag.png、program-monitor-c-slip3ldrag.png、timeline-b-slip3lundo.png。

### PR-TOOLS-156 内滑，第二段右拖

「pr:panel/tools」、「pr:tool/slide」、「pr:panel/timeline」、「pr:panel/program-monitor」、「pr:menu/sequence.linked-selection」、「pr:menu/edit.undo」

工具键为 U，播放头在 967。从 (789,474)〔526,316〕 向右拖 45〔30〕像素到 (834,474)〔556,316〕。按住约半秒读画面，再松开。

提示 +00:00:04:00。下方时码 00:00:35:24、00:00:04:00，分别对应左邻段末帧、右邻段首帧。第二对移到 [900,1700)，源入点仍是 800。第一对延长到 900，第三对从 1700 开始，源入点 100。序列总长不变。编辑菜单写撤消。Ctrl+Z 一次恢复。

本机图名为 timeline-b-slide2r.png。尺寸 1945 × 938〔1296.67 × 625.33〕。

另见本机图 timeline-b-slide2rdrag.png、program-monitor-c-slide2rdrag.png、tools-c-slide.png、timeline-b-slide2rundo.png。

### PR-TOOLS-157 内滑，右邻段无可前伸的素材

「pr:panel/tools」、「pr:tool/slide」、「pr:panel/timeline」、「pr:panel/program-monitor」、「pr:menu/sequence.linked-selection」

工具键为 U，播放头在 967。从 (789,474)〔526,316〕 向左拖 45〔30〕像素到 (744,474)〔496,316〕。按住约半秒读画面，再松开。

提示为零。下方时码 00:00:31:24、00:00:00:00。第三段的源入点已经是 0。第二对仍有白框。四对区间和源入点均未变，未按撤销。

本机图名为 timeline-b-slide2l.png。尺寸 1945 × 938〔1296.67 × 625.33〕。

另见本机图 timeline-b-slide2ldrag.png、program-monitor-c-slide2ldrag.png。

### PR-TOOLS-158 内滑，第三段左拖

「pr:panel/tools」、「pr:tool/slide」、「pr:panel/timeline」、「pr:panel/program-monitor」、「pr:menu/sequence.linked-selection」、「pr:menu/edit.undo」

工具键为 U，播放头在 967。从 (1161,474)〔774,316〕 向左拖 45〔30〕像素到 (1116,474)〔744,316〕。按住约半秒读画面，再松开。

下方时码 00:00:59:24、00:00:28:00。第三对移到 [1500,2300)，源入点仍为 0。第二对缩到 [800,1500)，第四对从 2300 开始，源入点从 800 减到 700，尾端仍是 3200。编辑菜单写撤消。Ctrl+Z 一次恢复。

本机图名为 timeline-b-slide3l.png。尺寸 1945 × 938〔1296.67 × 625.33〕。

另见本机图 timeline-b-slide3ldrag.png、program-monitor-c-slide3ldrag.png、timeline-b-slide3lundo.png。

## 左键按住时按 Esc

四对片段和播放头同 148。从 V1 起拖，左键不放，停约半秒读预览，再按 Esc，最后松开左键。坐标从时间轴面板左上角算。下文点位先给 150% 实测物理像素，〔〕内为 100% 像素。

### PR-TOOLS-159 波纹编辑中取消

「pr:panel/tools」、「pr:tool/ripple-edit」、「pr:panel/timeline」、「pr:panel/program-monitor」

按 B 使用波纹编辑工具，原始位置同 148。从 (1022,474)〔681.33,316〕 向左拖 45〔30〕像素，按 Esc 后松开左键。

没有保留拖动预览的变化。四对的序列区间、源入点和链接关系不变。没有写入变速值。播放头仍在 967，未见片段白框。没有再按 Ctrl+Z。

本机图名为 timeline-b-ripesc.png。尺寸 1945 × 938〔1296.67 × 625.33〕。

另见本机图 timeline-b-ripescdrag.png、program-monitor-c-ripescdrag.png。

### PR-TOOLS-160 滚动编辑中取消

「pr:panel/tools」、「pr:tool/rolling-edit」、「pr:panel/timeline」、「pr:panel/program-monitor」

按 N 使用滚动编辑工具，原始位置同 150。从 (669,474)〔446,316〕 向右拖 45〔30〕像素，按 Esc 后松开左键。

没有保留拖动预览的变化。四对的序列区间、源入点和链接关系不变。没有写入变速值。播放头仍在 967，未见片段白框。没有再按 Ctrl+Z。

本机图名为 timeline-b-rollesc.png。尺寸 1945 × 938〔1296.67 × 625.33〕。

另见本机图 timeline-b-rollescdrag.png、program-monitor-c-rollescdrag.png。

### PR-TOOLS-161 比率拉伸中取消

「pr:panel/tools」、「pr:tool/rate-stretch」、「pr:panel/timeline」、「pr:panel/program-monitor」

按 R 使用比率拉伸工具，原始位置同 152。从 (1022,474)〔681.33,316〕 向左拖 45〔30〕像素，按 Esc 后松开左键。

没有保留拖动预览的变化。四对的序列区间、源入点和链接关系不变。没有写入变速值。播放头仍在 967，未见片段白框。没有再按 Ctrl+Z。

本机图名为 timeline-b-rateesc.png。尺寸 1945 × 938〔1296.67 × 625.33〕。

另见本机图 timeline-b-rateescdrag.png、program-monitor-c-rateescdrag.png。

### PR-TOOLS-162 外滑中取消

「pr:panel/tools」、「pr:tool/slip」、「pr:panel/timeline」、「pr:panel/program-monitor」

按 Y 使用外滑工具，原始位置同 153。从 (789,474)〔526,316〕 向右拖 45〔30〕像素，按 Esc 后松开左键。

没有保留拖动预览的变化。四对的序列区间、源入点和链接关系不变。没有写入变速值。播放头仍在 967，未见片段白框。没有再按 Ctrl+Z。

本机图名为 timeline-b-slipesc.png。尺寸 1945 × 938〔1296.67 × 625.33〕。

另见本机图 timeline-b-slipescdrag.png、program-monitor-c-slipescdrag.png。

### PR-TOOLS-163 内滑中取消

「pr:panel/tools」、「pr:tool/slide」、「pr:panel/timeline」、「pr:panel/program-monitor」

按 U 使用内滑工具，原始位置同 156。从 (789,474)〔526,316〕 向右拖 45〔30〕像素，按 Esc 后松开左键。

没有保留拖动预览的变化。四对的序列区间、源入点和链接关系不变。没有写入变速值。播放头仍在 967，未见片段白框。没有再按 Ctrl+Z。

本机图名为 timeline-b-slideesc.png。尺寸 1945 × 938〔1296.67 × 625.33〕。

另见本机图 timeline-b-slideescdrag.png、program-monitor-c-slideescdrag.png。

## 五种编辑工具在拖动中切换修饰键

初态、序列和坐标原点同 148。播放头在 967。每次先按住左键拖动，再按下一个修饰键，松开该键后继续拖动，最后放开鼠标。每一行都从原四对重新开始，横向总位移均为 63〔42〕。对比三处停顿的提示、指针和最终保存值。没有验证按键早于鼠标或一直按到鼠标松开的组合。下文点位先给 150% 实测物理像素，〔〕内为 100% 像素。

### PR-TOOLS-164 波纹编辑中按下再松开 Shift

「pr:panel/tools」、「pr:tool/ripple-edit」、「pr:panel/timeline」、「pr:menu/edit.undo」

工具键 B。从 (661,474)〔440.67,316〕 右拖 23〔15.33〕像素。按住 Shift 继续到总位移 45〔30〕，松开 Shift 后拖到 63〔42〕，松开左键。

三处位移提示依次为 +50、+100、+140 帧。三个阶段的指针读数相同。第一对延长到 940，后面三对整体右移 140 帧，末尾到 3340。V1、A1 同步变化。编辑菜单写撤消。按一次 Ctrl+Z 恢复。

本机图名为 timeline-b-modbshift.png。尺寸 1945 × 938〔1296.67 × 625.33〕。

另见本机图 timeline-b-modbshiftdrag.png、timeline-b-modbshiftheld.png、timeline-b-modbshiftreleased.png、timeline-b-modbshiftundo.png。

### PR-TOOLS-165 波纹编辑中按下再松开 Alt

「pr:panel/tools」、「pr:tool/ripple-edit」、「pr:panel/timeline」、「pr:menu/edit.undo」

工具键 B。从 (661,474)〔440.67,316〕 右拖 23〔15.33〕像素。按住 Alt 继续到总位移 45〔30〕，松开 Alt 后拖到 63〔42〕，松开左键。

三处位移提示依次为 +50、+100、+140 帧。三个阶段的指针读数相同。第一对延长到 940，后面三对整体右移 140 帧，末尾到 3340。V1、A1 同步变化。编辑菜单写撤消。按一次 Ctrl+Z 恢复。

本机图名为 timeline-b-modbalt.png。尺寸 1945 × 938〔1296.67 × 625.33〕。

另见本机图 timeline-b-modbaltdrag.png、timeline-b-modbaltheld.png、timeline-b-modbaltreleased.png、timeline-b-modbaltundo.png。

### PR-TOOLS-166 波纹编辑中按下再松开 Ctrl

「pr:panel/tools」、「pr:tool/ripple-edit」、「pr:panel/timeline」、「pr:menu/edit.undo」

工具键 B。从 (661,474)〔440.67,316〕 右拖 23〔15.33〕像素。按住 Ctrl 继续到总位移 45〔30〕，松开 Ctrl 后拖到 63〔42〕，松开左键。

三处位移提示依次为 +50、+100、+140 帧。三个阶段的指针读数相同。第一对延长到 940，后面三对整体右移 140 帧，末尾到 3340。V1、A1 同步变化。编辑菜单写撤消。按一次 Ctrl+Z 恢复。

本机图名为 timeline-b-modbctrl.png。尺寸 1945 × 938〔1296.67 × 625.33〕。

另见本机图 timeline-b-modbctrldrag.png、timeline-b-modbctrlheld.png、timeline-b-modbctrlreleased.png、timeline-b-modbctrlundo.png。

### PR-TOOLS-167 滚动编辑中按下再松开 Shift

「pr:panel/tools」、「pr:tool/rolling-edit」、「pr:panel/timeline」、「pr:menu/edit.undo」

工具键 N。从 (669,474)〔446,316〕 右拖 23〔15.33〕像素。按住 Shift 继续到总位移 45〔30〕，松开 Shift 后拖到 63〔42〕，松开左键。

三处位移提示依次为 +53、+100、+140 帧。三个阶段的指针读数相同。第一、二对的切点到 940，第二对源入点为 940，序列尾部仍为 3200。V1、A1 同步变化。编辑菜单写撤消。按一次 Ctrl+Z 恢复。

本机图名为 timeline-b-modnshift.png。尺寸 1945 × 938〔1296.67 × 625.33〕。

另见本机图 timeline-b-modnshiftdrag.png、timeline-b-modnshiftheld.png、timeline-b-modnshiftreleased.png、timeline-b-modnshiftundo.png。

### PR-TOOLS-168 滚动编辑中按下再松开 Alt

「pr:panel/tools」、「pr:tool/rolling-edit」、「pr:panel/timeline」、「pr:menu/edit.undo」

工具键 N。从 (669,474)〔446,316〕 右拖 23〔15.33〕像素。按住 Alt 继续到总位移 45〔30〕，松开 Alt 后拖到 63〔42〕，松开左键。

三处位移提示依次为 +53、+100、+140 帧。三个阶段的指针读数相同。第一、二对的切点到 940，第二对源入点为 940，序列尾部仍为 3200。V1、A1 同步变化。编辑菜单写撤消。按一次 Ctrl+Z 恢复。

本机图名为 timeline-b-modnalt.png。尺寸 1945 × 938〔1296.67 × 625.33〕。

另见本机图 timeline-b-modnaltdrag.png、timeline-b-modnaltheld.png、timeline-b-modnaltreleased.png、timeline-b-modnaltundo.png。

### PR-TOOLS-169 滚动编辑中按下再松开 Ctrl

「pr:panel/tools」、「pr:tool/rolling-edit」、「pr:panel/timeline」、「pr:menu/edit.undo」

工具键 N。从 (669,474)〔446,316〕 右拖 23〔15.33〕像素。按住 Ctrl 继续到总位移 45〔30〕，松开 Ctrl 后拖到 63〔42〕，松开左键。

三处位移提示依次为 +53、+100、+140 帧。三个阶段的指针读数相同。第一、二对的切点到 940，第二对源入点为 940，序列尾部仍为 3200。V1、A1 同步变化。编辑菜单写撤消。按一次 Ctrl+Z 恢复。

本机图名为 timeline-b-modnctrl.png。尺寸 1945 × 938〔1296.67 × 625.33〕。

另见本机图 timeline-b-modnctrldrag.png、timeline-b-modnctrlheld.png、timeline-b-modnctrlreleased.png、timeline-b-modnctrlundo.png。

### PR-TOOLS-170 比率拉伸中按下再松开 Shift

「pr:panel/tools」、「pr:tool/rate-stretch」、「pr:panel/timeline」、「pr:menu/edit.undo」

工具键 R。从 (1396,474)〔930.67,316〕 右拖 23〔15.33〕像素。按住 Shift 继续到总位移 45〔30〕，松开 Shift 后拖到 63〔42〕，松开左键。

三处位移提示依次为 +50、+100、+140 帧。三个阶段的指针读数相同。第四对变成 [2540,3200)，源入点为 800。拖动末尾缩略图内一度显示 660，松手后回到 800，视频名旁显示 121.21%。V1、A1 同步变化。编辑菜单写撤消。按一次 Ctrl+Z 恢复。

本机图名为 timeline-b-modrshift.png。尺寸 1945 × 938〔1296.67 × 625.33〕。

另见本机图 timeline-b-modrshiftdrag.png、timeline-b-modrshiftheld.png、timeline-b-modrshiftreleased.png、timeline-b-modrshiftundo.png。

### PR-TOOLS-171 比率拉伸中按下再松开 Alt

「pr:panel/tools」、「pr:tool/rate-stretch」、「pr:panel/timeline」、「pr:menu/edit.undo」

工具键 R。从 (1396,474)〔930.67,316〕 右拖 23〔15.33〕像素。按住 Alt 继续到总位移 45〔30〕，松开 Alt 后拖到 63〔42〕，松开左键。

三处位移提示依次为 +50、+100、+140 帧。三个阶段的指针读数相同。第四对变成 [2540,3200)，源入点为 800。拖动末尾缩略图内一度显示 660，松手后回到 800，视频名旁显示 121.21%。V1、A1 同步变化。编辑菜单写撤消。按一次 Ctrl+Z 恢复。

本机图名为 timeline-b-modralt.png。尺寸 1945 × 938〔1296.67 × 625.33〕。

另见本机图 timeline-b-modraltdrag.png、timeline-b-modraltheld.png、timeline-b-modraltreleased.png、timeline-b-modraltundo.png。

### PR-TOOLS-172 比率拉伸中按下再松开 Ctrl

「pr:panel/tools」、「pr:tool/rate-stretch」、「pr:panel/timeline」、「pr:menu/edit.undo」

工具键 R。从 (1396,474)〔930.67,316〕 右拖 23〔15.33〕像素。按住 Ctrl 继续到总位移 45〔30〕，松开 Ctrl 后拖到 63〔42〕，松开左键。

三处位移提示依次为 +50、+100、+140 帧。三个阶段的指针读数相同。第四对变成 [2540,3200)，源入点为 800。拖动末尾缩略图内一度显示 660，松手后回到 800，视频名旁显示 121.21%。V1、A1 同步变化。编辑菜单写撤消。按一次 Ctrl+Z 恢复。

本机图名为 timeline-b-modrctrl.png。尺寸 1945 × 938〔1296.67 × 625.33〕。

另见本机图 timeline-b-modrctrldrag.png、timeline-b-modrctrlheld.png、timeline-b-modrctrlreleased.png、timeline-b-modrctrlundo.png。

### PR-TOOLS-173 外滑中按下再松开 Shift

「pr:panel/tools」、「pr:tool/slip」、「pr:panel/timeline」、「pr:menu/edit.undo」

工具键 Y。从 (789,474)〔526,316〕 右拖 23〔15.33〕像素。按住 Shift 继续到总位移 45〔30〕，松开 Shift 后拖到 63〔42〕，松开左键。

三处位移提示依次为 +53、+100、+140 帧。三个阶段的指针读数相同。第二对的区间仍是 [800,1600)，源入点从 800 变成 660。V1、A1 同步变化。编辑菜单写撤消。按一次 Ctrl+Z 恢复。

本机图名为 timeline-b-modyshift.png。尺寸 1945 × 938〔1296.67 × 625.33〕。

另见本机图 timeline-b-modyshiftdrag.png、timeline-b-modyshiftheld.png、timeline-b-modyshiftreleased.png、timeline-b-modyshiftundo.png。

### PR-TOOLS-174 外滑中按下再松开 Alt

「pr:panel/tools」、「pr:tool/slip」、「pr:panel/timeline」、「pr:menu/edit.undo」

工具键 Y。从 (789,474)〔526,316〕 右拖 23〔15.33〕像素。按住 Alt 继续到总位移 45〔30〕，松开 Alt 后拖到 63〔42〕，松开左键。

三处位移提示依次为 +53、+100、+140 帧。三个阶段的指针读数相同。第二对的区间仍是 [800,1600)，源入点从 800 变成 660。V1、A1 同步变化。编辑菜单写撤消。按一次 Ctrl+Z 恢复。

本机图名为 timeline-b-modyalt.png。尺寸 1945 × 938〔1296.67 × 625.33〕。

另见本机图 timeline-b-modyaltdrag.png、timeline-b-modyaltheld.png、timeline-b-modyaltreleased.png、timeline-b-modyaltundo.png。

### PR-TOOLS-175 外滑中按下再松开 Ctrl

「pr:panel/tools」、「pr:tool/slip」、「pr:panel/timeline」、「pr:menu/edit.undo」

工具键 Y。从 (789,474)〔526,316〕 右拖 23〔15.33〕像素。按住 Ctrl 继续到总位移 45〔30〕，松开 Ctrl 后拖到 63〔42〕，松开左键。

三处位移提示依次为 +53、+100、+140 帧。三个阶段的指针读数相同。第二对的区间仍是 [800,1600)，源入点从 800 变成 660。V1、A1 同步变化。编辑菜单写撤消。按一次 Ctrl+Z 恢复。

本机图名为 timeline-b-modyctrl.png。尺寸 1945 × 938〔1296.67 × 625.33〕。

另见本机图 timeline-b-modyctrldrag.png、timeline-b-modyctrlheld.png、timeline-b-modyctrlreleased.png、timeline-b-modyctrlundo.png。

### PR-TOOLS-176 内滑中按下再松开 Shift

「pr:panel/tools」、「pr:tool/slide」、「pr:panel/timeline」、「pr:menu/edit.undo」

工具键 U。从 (789,474)〔526,316〕 右拖 23〔15.33〕像素。按住 Shift 继续到总位移 45〔30〕，松开 Shift 后拖到 63〔42〕，松开左键。

三处位移提示依次为 +53、+100、+140 帧。三个阶段的指针读数相同。第二对移到 [940,1740)，源入点为 800。第一对终点到 940，第三对源入点变为 140。V1、A1 同步变化。编辑菜单写撤消。按一次 Ctrl+Z 恢复。

本机图名为 timeline-b-modushift.png。尺寸 1945 × 938〔1296.67 × 625.33〕。

另见本机图 timeline-b-modushiftdrag.png、timeline-b-modushiftheld.png、timeline-b-modushiftreleased.png、timeline-b-modushiftundo.png。

### PR-TOOLS-177 内滑中按下再松开 Alt

「pr:panel/tools」、「pr:tool/slide」、「pr:panel/timeline」、「pr:menu/edit.undo」

工具键 U。从 (789,474)〔526,316〕 右拖 23〔15.33〕像素。按住 Alt 继续到总位移 45〔30〕，松开 Alt 后拖到 63〔42〕，松开左键。

三处位移提示依次为 +53、+100、+140 帧。三个阶段的指针读数相同。第二对移到 [940,1740)，源入点为 800。第一对终点到 940，第三对源入点变为 140。V1、A1 同步变化。编辑菜单写撤消。按一次 Ctrl+Z 恢复。

本机图名为 timeline-b-modualt.png。尺寸 1945 × 938〔1296.67 × 625.33〕。

另见本机图 timeline-b-modualtdrag.png、timeline-b-modualtheld.png、timeline-b-modualtreleased.png、timeline-b-modualtundo.png。

### PR-TOOLS-178 内滑中按下再松开 Ctrl

「pr:panel/tools」、「pr:tool/slide」、「pr:panel/timeline」、「pr:menu/edit.undo」

工具键 U。从 (789,474)〔526,316〕 右拖 23〔15.33〕像素。按住 Ctrl 继续到总位移 45〔30〕，松开 Ctrl 后拖到 63〔42〕，松开左键。

三处位移提示依次为 +53、+100、+140 帧。三个阶段的指针读数相同。第二对移到 [940,1740)，源入点为 800。第一对终点到 940，第三对源入点变为 140。V1、A1 同步变化。编辑菜单写撤消。按一次 Ctrl+Z 恢复。

本机图名为 timeline-b-moductrl.png。尺寸 1945 × 938〔1296.67 × 625.33〕。

另见本机图 timeline-b-moductrldrag.png、timeline-b-moductrlheld.png、timeline-b-moductrlreleased.png、timeline-b-moductrlundo.png。

## 时间轴的缩放工具和手形工具

沿用 123 的四对链接片段。25 fps，播放头在 967，时间轴面板左上角为原点。各项连续操作，每次松开鼠标后保存，读取视图左端时间和水平比例。左端时间换成帧数保留三位，允许帧间值。修正 179 至 187 的蓝线读数。原记录取到抗锯齿边缘，现按 y=345〔230〕处的 #4096F3 实色列，八处各差 1〔0.67〕像素。底部两端圆环按 y=910〔606.67〕的亮边取中心。下文点位先给 150% 实测物理像素，〔〕内为 100% 像素。

### PR-TOOLS-179 缩放工具 / Zoom Tool

「pr:panel/tools」、「pr:tool/zoom」、「pr:panel/timeline」

序列适合面板宽度。按 Z。

第 9 行选中缩放工具。视图左端在 0 帧。每个物理像素对应 2.224539 帧，每个 100% 像素对应 3.336809 帧。播放头实色线 x=744〔496〕。底部左右圆环中心的 x 约为 29〔19.33〕、742〔494.67〕。

本机图名为 timeline-b-zoom0.png。尺寸 1945 × 938〔1296.67 × 625.33〕。

另见本机图 tools-c-zoom.png。

### PR-TOOLS-180 单击 V1 放大

「pr:panel/tools」、「pr:tool/zoom」、「pr:panel/timeline」

接 179。点 (993,464)〔662,309.33〕。

每帧占的宽度加倍。原来点下的位置和播放头线都没有固定在原 x。视图左端在 630.657 帧。每个物理像素对应 1.11227 帧，每个 100% 像素对应 1.668405 帧。播放头实色线 x=612〔408〕。底部左右圆环中心的 x 约为 82〔54.67〕、553〔368.67〕。

本机图名为 timeline-b-zoomin.png。尺寸 1945 × 938〔1296.67 × 625.33〕。

### PR-TOOLS-181 按 Alt 单击缩小

「pr:panel/tools」、「pr:tool/zoom」、「pr:panel/timeline」

接 180。按住 Alt，单击 (993,464)〔662,309.33〕，松开 Alt。

回到 179 的比例和可见范围。视图左端在 0 帧。每个物理像素对应 2.224539 帧，每个 100% 像素对应 3.336809 帧。播放头实色线 x=744〔496〕。底部左右圆环中心的 x 约为 29〔19.33〕、742〔494.67〕。

本机图名为 timeline-b-zoomalt.png。尺寸 1945 × 938〔1296.67 × 625.33〕。

### PR-TOOLS-182 从空轨框到 V1

「pr:panel/tools」、「pr:tool/zoom」、「pr:panel/timeline」

接 181。从 (725,320)〔483.33,213.33〕 拖到 (950,320)〔633.33,213.33〕，再到 (1175,450)〔783.33,300〕，松开鼠标。

框的可见范围为 x=725–1176〔483.33–784〕、y=319–451〔212.67–300.67〕。空轨内底色从 #1D1D1D 变为 #2D4054。松手后框消失，每帧占宽约为原来 3.55 倍，音视频轨道高度保持不变。视图左端在 924.296 帧。每个物理像素对应 0.62722 帧，每个 100% 像素对应 0.94083 帧。播放头实色线 x=378〔252〕。底部左右圆环中心的 x 约为 111〔74〕、444〔296〕。

本机图名为 timeline-b-zoombox.png。尺寸 1945 × 938〔1296.67 × 625.33〕。

另见本机图 timeline-b-zoomboxdrag.png。

### PR-TOOLS-183 手形工具 / Hand Tool

「pr:panel/tools」、「pr:tool/hand」、「pr:panel/timeline」

接 182。按 H。

第 9 行换成手形工具，比例和可见范围不变。视图左端在 924.296 帧。每个物理像素对应 0.62722 帧，每个 100% 像素对应 0.94083 帧。播放头实色线 x=378〔252〕。底部左右圆环中心的 x 约为 111〔74〕、444〔296〕。

本机图名为 timeline-b-hand0.png。尺寸 1945 × 938〔1296.67 × 625.33〕。

另见本机图 tools-c-hand.png。

### PR-TOOLS-184 手形向左拖

「pr:panel/tools」、「pr:tool/hand」、「pr:panel/timeline」

接 183。从 (1030,458)〔686.67,305.33〕 左拖 150〔100〕像素。

内容向左移。左端时间增加 94.083 帧。视图左端在 1018.379 帧。每个物理像素对应 0.62722 帧，每个 100% 像素对应 0.94083 帧。播放头线移出左侧。底部左右圆环中心的 x 约为 119〔79.33〕、452〔301.33〕。

本机图名为 timeline-b-handleft.png。尺寸 1945 × 938〔1296.67 × 625.33〕。

另见本机图 timeline-b-handleftdrag.png。

### PR-TOOLS-185 平移中按 Esc

「pr:panel/tools」、「pr:tool/hand」、「pr:panel/timeline」

接 184。从 (880,458)〔586.67,305.33〕 右拖 140〔93.33〕像素。按 Esc，再松开鼠标。

按 Esc 前后圆环位置相同。保留了向右平移，左端时间减少约 87.497 帧。视图左端在 930.882 帧。每个物理像素对应 0.62722 帧，每个 100% 像素对应 0.94083 帧。播放头实色线 x=367〔244.67〕。底部左右圆环中心的 x 约为 111〔74〕、445〔296.67〕。

本机图名为 timeline-b-handesc.png。尺寸 1945 × 938〔1296.67 × 625.33〕。

另见本机图 timeline-b-handescdrag.png。

### PR-TOOLS-186 手形向右下拖

「pr:panel/tools」、「pr:tool/hand」、「pr:panel/timeline」

接 185。从 (1020,458)〔680,305.33〕 向右 50〔33.33〕像素，再到 (1120,539)〔746.67,359.33〕。

画面向右移。轨道都能放下，视频、音频的垂直滚动值都仍为 0，分界仍在一半。没测轨道超高时的垂直滚动。视图左端在 867.846 帧。每个物理像素对应 0.62722 帧，每个 100% 像素对应 0.94083 帧。播放头实色线 x=468〔312〕。底部左右圆环中心的 x 约为 106〔70.67〕、439〔292.67〕。

本机图名为 timeline-b-handdiag.png。尺寸 1945 × 938〔1296.67 × 625.33〕。

另见本机图 timeline-b-handdiagdrag.png。

### PR-TOOLS-187 从局部回到全序列

「pr:panel/tools」、「pr:tool/selection」、「pr:panel/timeline」

接 186。按 V，再按反斜杠键。

恢复 179 的范围。四对片段的起止、源入点和链接关系都未变。视图左端在 0 帧。每个物理像素对应 2.224539 帧，每个 100% 像素对应 3.336809 帧。播放头实色线 x=744〔496〕。底部左右圆环中心的 x 约为 29〔19.33〕、742〔494.67〕。

本机图名为 timeline-b-zoomfit.png。尺寸 1945 × 938〔1296.67 × 625.33〕。

## 钢笔工具 / Pen Tool 在音量线和不透明度线上的命中

沿用 123 的时间轴，原点为面板左上角。V1、A1 的第四对从序列 2400 帧、源 800 帧开始。25 fps。按 P，工具栏第 6 行选中。播放头一直在 967。保存后按源时间加 1600 换算序列帧，保留到小数点后六位。时码提示只显示整帧。下文点位先给 150% 实测物理像素，〔〕内为 100% 像素。

### PR-TOOLS-188 点A1 音量线

「pr:panel/tools」、「pr:tool/pen」、「pr:panel/timeline」、「pr:menu/edit.undo」

第四对未选中，没有关键帧。点 (1590,562)〔1060,374.67〕。

第四对视频和音频同时出现白框。只有A1 音量线多出一个蓝色菱形。源 1246.298227 帧，序列 2846.298227 帧，值为 0 dB。编辑菜单写撤消。一次 Ctrl+Z 移除新点，第四对仍有白框。

本机图名为 timeline-b-apline.png。尺寸 1945 × 938〔1296.67 × 625.33〕。

另见本机图 timeline-b-aplineundo.png、tools-c-pen.png。

### PR-TOOLS-189 点V1 不透明度线

「pr:panel/tools」、「pr:tool/pen」、「pr:panel/timeline」、「pr:menu/edit.undo」

接 188 撤消后。点 (1590,437)〔1060,291.33〕。

第四对视频和音频同时出现白框。只有V1 不透明度线多出一个蓝色菱形。源 1246.298227 帧，序列 2846.298227 帧，值为 100%。编辑菜单写撤消。一次 Ctrl+Z 移除新点，第四对仍有白框。

本机图名为 timeline-b-vpup.png。尺寸 1945 × 938〔1296.67 × 625.33〕。

另见本机图 timeline-b-vpupundo.png。

### PR-TOOLS-190 点A1 音量线下方

「pr:panel/tools」、「pr:tool/pen」、「pr:panel/timeline」

第四对已选中，没有关键帧。点 (1590,593)〔1060,395.33〕。

比线低 31〔20.67〕像素。指针与在线上时不同。第四对仍有白框，音量与不透明度都没有新增关键帧。

本机图名为 timeline-b-aplow.png。尺寸 1945 × 938〔1296.67 × 625.33〕。

### PR-TOOLS-191 点V1 不透明度线下方

「pr:panel/tools」、「pr:tool/pen」、「pr:panel/timeline」

第四对已选中，没有关键帧。点 (1590,482)〔1060,321.33〕。

比线低 45〔30〕像素。指针与在线上时不同。第四对仍有白框，音量与不透明度都没有新增关键帧。

本机图名为 timeline-b-vplow.png。尺寸 1945 × 938〔1296.67 × 625.33〕。

### PR-TOOLS-192 A1 音量线与关键帧的指针范围

「pr:panel/tools」、「pr:tool/pen」、「pr:panel/timeline」

第四对未选中，没有关键帧。以 (1590,562)〔1060,374.67〕 为中心从上至下逐像素扫 ±12〔8〕。点 (1550,562)〔1033.33,374.67〕 加点，再过 (1551,563)〔1034,375.33〕 各扫上下、左右 ±12〔8〕。

线上指针的 y 为 555 至 573〔370 至 382〕，两侧相邻一像素的指针都不同。新增点落在序列 2759.541189 帧。蓝色 #4096F3 实色部分外框 6 × 8〔4 × 5.33〕，另有深色描边。悬停到点上指针再次改变。横扫命中 x=1540 至 1560〔1026.67 至 1040〕，竖扫命中 y=555 至 572〔370 至 381.33〕。只量两条截线，没有推定四角。指针图样没看清。

本机图名为 timeline-b-apmake.png。尺寸 1945 × 938〔1296.67 × 625.33〕。

另见本机图 timeline-b-apmakeundo.png。

### PR-TOOLS-193 V1 不透明度线与关键帧的指针范围

「pr:panel/tools」、「pr:tool/pen」、「pr:panel/timeline」

第四对未选中，没有关键帧。以 (1590,437)〔1060,291.33〕 为中心从上至下逐像素扫 ±12〔8〕。点 (1550,437)〔1033.33,291.33〕 加点，再过 (1551,438)〔1034,292〕 各扫上下、左右 ±12〔8〕。

线上指针的 y 为 429 至 447〔286 至 298〕，两侧相邻一像素的指针都不同。新增点落在序列 2759.541189 帧。蓝色 #4096F3 实色部分外框 6 × 8〔4 × 5.33〕，另有深色描边。悬停到点上指针再次改变。横扫命中 x=1540 至 1560〔1026.67 至 1040〕，竖扫命中 y=429 至 446〔286 至 297.33〕。只量两条截线，没有推定四角。指针图样没看清。

本机图名为 timeline-b-vpmake.png。尺寸 1945 × 938〔1296.67 × 625.33〕。

另见本机图 timeline-b-vpmakeundo.png。

## 钢笔按住菱形后再按键

各项重新从 192 或 193 的点开始。起点在序列 2759.541189 帧，音量 0 dB，不透明度 100%。按住左键，先移到相对位移 (15,4)〔10,2.67〕，中途停在 (30,12)〔20,8〕，最后到 (45,21)〔30,14〕。提示出现在片段下方。中途记录灰色 #B0B0B0 菱形相对于原点的位移。拖动中的指针形状没看清。

### PR-TOOLS-194 音量关键帧拖动 / 不按键

「pr:panel/tools」、「pr:tool/pen」、「pr:panel/timeline」、「pr:menu/edit.undo」

接 192。从 (1551,563)〔1034,375.33〕 按下。依次移到相对起点 (15,4)〔10,2.67〕、(30,12)〔20,8〕、(45,21)〔30,14〕。到终点放开鼠标。

中途菱形移动 (30,12)〔20,8〕，提示为「00:01:53:01 −7.1 dB」。最后松手前显示 00:01:54:09 和 −14.9 dB。点变蓝，两条片段都有白框。源 1259.645464 帧，序列 2859.645464 帧，保存值为 −14.915256 dB。编辑菜单写撤消。一次 Ctrl+Z 恢复点的时间和值。

本机图名为 timeline-b-apmoveplain.png。尺寸 1945 × 938〔1296.67 × 625.33〕。

另见本机图 timeline-b-apmoveplainmid.png、timeline-b-apmoveplainend.png、timeline-b-apmoveplainundo.png。

### PR-TOOLS-195 音量关键帧拖动 / Shift

「pr:panel/tools」、「pr:tool/pen」、「pr:panel/timeline」、「pr:menu/edit.undo」

接 192。从 (1551,563)〔1034,375.33〕 按下。依次移到相对起点 (15,4)〔10,2.67〕、(30,12)〔20,8〕、(45,21)〔30,14〕。第一段后按住 Shift，到中途停点松开该键，继续拖动。到终点放开鼠标。

中途菱形移动 (30,0)〔20,0〕，提示为「00:01:53:01」。最后松手前显示 00:01:54:09 和 −14.9 dB。点变蓝，两条片段都有白框。源 1259.645464 帧，序列 2859.645464 帧，保存值为 −14.915256 dB。编辑菜单写撤消。一次 Ctrl+Z 恢复点的时间和值。

本机图名为 timeline-b-apmoveshift.png。尺寸 1945 × 938〔1296.67 × 625.33〕。

另见本机图 timeline-b-apmoveshiftmid.png、timeline-b-apmoveshiftend.png、timeline-b-apmoveshiftundo.png。

### PR-TOOLS-196 音量关键帧拖动 / Alt

「pr:panel/tools」、「pr:tool/pen」、「pr:panel/timeline」、「pr:menu/edit.undo」

接 192。从 (1551,563)〔1034,375.33〕 按下。依次移到相对起点 (15,4)〔10,2.67〕、(30,12)〔20,8〕、(45,21)〔30,14〕。第一段后按住 Alt，到中途停点松开该键，继续拖动。到终点放开鼠标。

中途菱形移动 (15,10)〔10,6.67〕，提示为「−5.8 dB」。最后松手前显示 00:01:54:09 和 −14.9 dB。点变蓝，两条片段都有白框。源 1259.645464 帧，序列 2859.645464 帧，保存值为 −14.915256 dB。编辑菜单写撤消。一次 Ctrl+Z 恢复点的时间和值。

本机图名为 timeline-b-apmovealt.png。尺寸 1945 × 938〔1296.67 × 625.33〕。

另见本机图 timeline-b-apmovealtmid.png、timeline-b-apmovealtend.png、timeline-b-apmovealtundo.png。

### PR-TOOLS-197 音量关键帧拖动 / Ctrl

「pr:panel/tools」、「pr:tool/pen」、「pr:panel/timeline」、「pr:menu/edit.undo」

接 192。从 (1551,563)〔1034,375.33〕 按下。依次移到相对起点 (15,4)〔10,2.67〕、(30,12)〔20,8〕、(45,21)〔30,14〕。第一段后按住 Ctrl，到中途停点松开该键，继续拖动。到终点放开鼠标。

中途菱形移动 (15,6)〔10,4〕，提示为「−2.7 dB」。最后松手前显示 00:01:54:09 和 −14.9 dB。点变蓝，两条片段都有白框。源 1259.645464 帧，序列 2859.645464 帧，保存值为 −14.915256 dB。编辑菜单写撤消。一次 Ctrl+Z 恢复点的时间和值。

本机图名为 timeline-b-apmovectrl.png。尺寸 1945 × 938〔1296.67 × 625.33〕。

另见本机图 timeline-b-apmovectrlmid.png、timeline-b-apmovectrlend.png、timeline-b-apmovectrlundo.png。

### PR-TOOLS-198 音量关键帧拖动 / Esc

「pr:panel/tools」、「pr:tool/pen」、「pr:panel/timeline」、「pr:menu/edit.undo」

接 192。从 (1551,563)〔1034,375.33〕 按下。依次移到相对起点 (15,4)〔10,2.67〕、(30,12)〔20,8〕、(45,21)〔30,14〕。到终点按 Esc，再放开鼠标。

中途菱形移动 (30,12)〔20,8〕，提示为「00:01:53:01 −7.1 dB」。最后松手前显示 00:01:54:09 和 −14.9 dB。点回到起始位置与原值，菱形变灰。两条片段的白框都消失。此后一次 Ctrl+Z 撤消最初加点。

本机图名为 timeline-b-apmoveesc.png。尺寸 1945 × 938〔1296.67 × 625.33〕。

另见本机图 timeline-b-apmoveescmid.png、timeline-b-apmoveescend.png。

### PR-TOOLS-199 不透明度关键帧拖动 / 不按键

「pr:panel/tools」、「pr:tool/pen」、「pr:panel/timeline」、「pr:menu/edit.undo」

接 193。从 (1551,438)〔1034,292〕 按下。依次移到相对起点 (15,4)〔10,2.67〕、(30,12)〔20,8〕、(45,21)〔30,14〕。到终点放开鼠标。

中途菱形移动 (30,12)〔20,8〕，提示为「00:01:53:01 80」。最后松手前显示 00:01:54:09 和 65。点变蓝，两条片段都有白框。源 1259.645464 帧，序列 2859.645464 帧，保存值为 65%。编辑菜单写撤消。一次 Ctrl+Z 恢复点的时间和值。

本机图名为 timeline-b-vpmoveplain.png。尺寸 1945 × 938〔1296.67 × 625.33〕。

另见本机图 timeline-b-vpmoveplainmid.png、timeline-b-vpmoveplainend.png、timeline-b-vpmoveplainundo.png。

### PR-TOOLS-200 不透明度关键帧拖动 / Shift

「pr:panel/tools」、「pr:tool/pen」、「pr:panel/timeline」、「pr:menu/edit.undo」

接 193。从 (1551,438)〔1034,292〕 按下。依次移到相对起点 (15,4)〔10,2.67〕、(30,12)〔20,8〕、(45,21)〔30,14〕。第一段后按住 Shift，到中途停点松开该键，继续拖动。到终点放开鼠标。

中途菱形移动 (30,0)〔20,0〕，提示为「00:01:53:01」。最后松手前显示 00:01:54:09 和 65。点变蓝，两条片段都有白框。源 1259.645464 帧，序列 2859.645464 帧，保存值为 65%。编辑菜单写撤消。一次 Ctrl+Z 恢复点的时间和值。

本机图名为 timeline-b-vpmoveshift.png。尺寸 1945 × 938〔1296.67 × 625.33〕。

另见本机图 timeline-b-vpmoveshiftmid.png、timeline-b-vpmoveshiftend.png、timeline-b-vpmoveshiftundo.png。

### PR-TOOLS-201 不透明度关键帧拖动 / Alt

「pr:panel/tools」、「pr:tool/pen」、「pr:panel/timeline」、「pr:menu/edit.undo」

接 193。从 (1551,438)〔1034,292〕 按下。依次移到相对起点 (15,4)〔10,2.67〕、(30,12)〔20,8〕、(45,21)〔30,14〕。第一段后按住 Alt，到中途停点松开该键，继续拖动。到终点放开鼠标。

中途菱形移动 (15,8)〔10,5.33〕，提示为「87.5」。最后松手前显示 00:01:54:09 和 65。点变蓝，两条片段都有白框。源 1259.645464 帧，序列 2859.645464 帧，保存值为 65%。编辑菜单写撤消。一次 Ctrl+Z 恢复点的时间和值。

本机图名为 timeline-b-vpmovealt.png。尺寸 1945 × 938〔1296.67 × 625.33〕。

另见本机图 timeline-b-vpmovealtmid.png、timeline-b-vpmovealtend.png、timeline-b-vpmovealtundo.png。

### PR-TOOLS-202 不透明度关键帧拖动 / Ctrl

「pr:panel/tools」、「pr:tool/pen」、「pr:panel/timeline」、「pr:menu/edit.undo」

接 193。从 (1551,438)〔1034,292〕 按下。依次移到相对起点 (15,4)〔10,2.67〕、(30,12)〔20,8〕、(45,21)〔30,14〕。第一段后按住 Ctrl，到中途停点松开该键，继续拖动。到终点放开鼠标。

中途菱形移动 (15,6)〔10,4〕，提示为「92」。最后松手前显示 00:01:54:09 和 65。点变蓝，两条片段都有白框。源 1259.645464 帧，序列 2859.645464 帧，保存值为 65%。编辑菜单写撤消。一次 Ctrl+Z 恢复点的时间和值。

本机图名为 timeline-b-vpmovectrl.png。尺寸 1945 × 938〔1296.67 × 625.33〕。

另见本机图 timeline-b-vpmovectrlmid.png、timeline-b-vpmovectrlend.png、timeline-b-vpmovectrlundo.png。

### PR-TOOLS-203 不透明度关键帧拖动 / Esc

「pr:panel/tools」、「pr:tool/pen」、「pr:panel/timeline」、「pr:menu/edit.undo」

接 193。从 (1551,438)〔1034,292〕 按下。依次移到相对起点 (15,4)〔10,2.67〕、(30,12)〔20,8〕、(45,21)〔30,14〕。到终点按 Esc，再放开鼠标。

中途菱形移动 (30,12)〔20,8〕，提示为「00:01:53:01 80」。最后松手前显示 00:01:54:09 和 65。点回到起始位置与原值，菱形变灰。两条片段的白框都消失。此后一次 Ctrl+Z 撤消最初加点。

本机图名为 timeline-b-vpmoveesc.png。尺寸 1945 × 938〔1296.67 × 625.33〕。

另见本机图 timeline-b-vpmoveescmid.png、timeline-b-vpmoveescend.png。

## 剃刀工具 / Razor Tool 的落点、按键与吸附

同 123 的四对链接片段。V1、A1 为目标，V2 为空，吸附和链接选择打开。按 C，工具栏第 4 行变蓝。每次从未选中的四对开始，播放头在序列 967 帧，实色线 x=744〔496〕。各次切开后播放头都没动，片段均无白框。时间轴左上角为原点。下文点位先给 150% 实测物理像素，〔〕内为 100% 像素。

### PR-TOOLS-204 在视频上切开链接片段

「pr:panel/tools」、「pr:tool/razor」、「pr:panel/timeline」、「pr:menu/edit.undo」

V1 第三段内。点 (1161,474)〔774,316〕。

悬停时 #066CE7 竖线在 y=414–510〔276–340〕 和 y=518–614〔345.33–409.33〕，中间断开。两轨在 1892 帧切开。左半段互链，右半段互链，右半段源入点为 292。编辑菜单写撤消。按一次 Ctrl+Z 恢复原区间和链接。

本机图名为 timeline-b-raznone.png。尺寸 1945 × 938〔1296.67 × 625.33〕。

另见本机图 timeline-b-raznonehover.png、timeline-b-raznoneundo.png、tools-c-razor.png。

### PR-TOOLS-205 按住 Shift 切

「pr:panel/tools」、「pr:tool/razor」、「pr:panel/timeline」、「pr:menu/edit.undo」

V1 第三段内。先按 Shift，点 (1161,474)〔774,316〕，松开 Shift。

指针变了，蓝线贯穿轨道区 y=129–897〔86–598〕。两轨在 1892 帧切开。左半段互链，右半段互链，右半段源入点为 292。编辑菜单写撤消。按一次 Ctrl+Z 恢复原区间和链接。

本机图名为 timeline-b-razshift.png。尺寸 1945 × 938〔1296.67 × 625.33〕。

另见本机图 timeline-b-razshifthover.png、timeline-b-razshiftundo.png。

### PR-TOOLS-206 先按 Alt 切视频

「pr:panel/tools」、「pr:tool/razor」、「pr:panel/timeline」、「pr:menu/edit.undo」

V1 第三段内。按住 Alt 点 (1161,474)〔774,316〕。

指针读数不变，蓝线只在 y=414–510〔276–340〕。V1 切在 1892。A1 保持 [1600,2400)，与左半视频互链。右半视频无链接，源入点 292。编辑菜单写撤消。按一次 Ctrl+Z 恢复原区间和链接。

本机图名为 timeline-b-razalt.png。尺寸 1945 × 938〔1296.67 × 625.33〕。

另见本机图 timeline-b-razalthover.png、timeline-b-razaltundo.png。

### PR-TOOLS-207 先按 Alt 切音频

「pr:panel/tools」、「pr:tool/razor」、「pr:panel/timeline」、「pr:menu/edit.undo」

A1 第三段内。按住 Alt 点 (1161,593)〔774,395.33〕。

蓝线只在 y=518–614〔345.33–409.33〕。A1 切在 1892。V1 保持 [1600,2400)，与左半音频互链。右半音频无链接，源入点 292。编辑菜单写撤消。按一次 Ctrl+Z 恢复原区间和链接。

本机图名为 timeline-b-razaudio.png。尺寸 1945 × 938〔1296.67 × 625.33〕。

另见本机图 timeline-b-razaudiohover.png、timeline-b-razaudioundo.png。

### PR-TOOLS-208 先按 Ctrl 切视频

「pr:panel/tools」、「pr:tool/razor」、「pr:panel/timeline」、「pr:menu/edit.undo」

V1 第三段内。按住 Ctrl 点 (1161,474)〔774,316〕。

指针没有改变。蓝线覆盖范围和 204 相同。两轨在 1892 帧切开。左半段互链，右半段互链，右半段源入点为 292。编辑菜单写撤消。按一次 Ctrl+Z 恢复原区间和链接。

本机图名为 timeline-b-razctrl.png。尺寸 1945 × 938〔1296.67 × 625.33〕。

另见本机图 timeline-b-razctrlhover.png、timeline-b-razctrlundo.png。

### PR-TOOLS-209 点空白视频轨

「pr:panel/tools」、「pr:tool/razor」、「pr:panel/timeline」

V2 未放片段。点 (1161,358)〔774,238.67〕。

空白处的指针与片段上不同。四对不变。

本机图名为 timeline-b-razblank.png。尺寸 1945 × 938〔1296.67 × 625.33〕。

另见本机图 timeline-b-razblankhover.png。

### PR-TOOLS-210 按住 Shift 点空白视频轨

「pr:panel/tools」、「pr:tool/razor」、「pr:panel/timeline」、「pr:menu/edit.undo」

V2 未放片段。按住 Shift 点 (1161,358)〔774,238.67〕。

指针和 205 相同，出现贯穿 y=129–897〔86–598〕 的蓝线。V2 仍为空。两轨在 1892 帧切开。左半段互链，右半段互链，右半段源入点为 292。编辑菜单写撤消。按一次 Ctrl+Z 恢复原区间和链接。

本机图名为 timeline-b-razempty.png。尺寸 1945 × 938〔1296.67 × 625.33〕。

另见本机图 timeline-b-razemptyhover.png、timeline-b-razemptyundo.png。

### PR-TOOLS-211 点已有切点

「pr:panel/tools」、「pr:tool/razor」、「pr:panel/timeline」

第二与第三段之间。点 (1029,474)〔686,316〕。

没有产生额外的切点或零长度片段。

本机图名为 timeline-b-razcut.png。尺寸 1945 × 938〔1296.67 × 625.33〕。

另见本机图 timeline-b-razcuthover.png。

### PR-TOOLS-212 剃刀按下后右拖

「pr:panel/tools」、「pr:tool/razor」、「pr:panel/timeline」、「pr:menu/edit.undo」

V1 第三段内。在 (1161,474)〔774,316〕 按下。向右拖 30〔20〕像素。继续右拖到总位移 90〔60〕像素。松开鼠标。

拖动中已经在按下处看到切点。松手处没有再切一刀。两轨在 1892 帧切开。左半段互链，右半段互链，右半段源入点为 292。编辑菜单写撤消。按一次 Ctrl+Z 恢复原区间和链接。

本机图名为 timeline-b-razdragnone.png。尺寸 1945 × 938〔1296.67 × 625.33〕。

另见本机图 timeline-b-razdragnonehover.png、timeline-b-razdragnonedrag.png、timeline-b-razdragnoneundo.png。

### PR-TOOLS-213 剃刀按下后右拖 / Shift

「pr:panel/tools」、「pr:tool/razor」、「pr:panel/timeline」、「pr:menu/edit.undo」

V1 第三段内。在 (1161,474)〔774,316〕 按下。向右拖 30〔20〕像素。按住 Shift 拖到总位移 60〔40〕，松开该键。继续右拖到总位移 90〔60〕像素。松开鼠标。

拖动中已经在按下处看到切点。按键时指针改变，蓝线贯穿轨道区，松键后指针恢复。松手处没有再切一刀。两轨在 1892 帧切开。左半段互链，右半段互链，右半段源入点为 292。编辑菜单写撤消。按一次 Ctrl+Z 恢复原区间和链接。

本机图名为 timeline-b-razdragshift.png。尺寸 1945 × 938〔1296.67 × 625.33〕。

另见本机图 timeline-b-razdragshifthover.png、timeline-b-razdragshiftheld.png、timeline-b-razdragshiftdrag.png、timeline-b-razdragshiftundo.png。

### PR-TOOLS-214 剃刀按下后右拖 / Alt

「pr:panel/tools」、「pr:tool/razor」、「pr:panel/timeline」、「pr:menu/edit.undo」

V1 第三段内。在 (1161,474)〔774,316〕 按下。向右拖 30〔20〕像素。按住 Alt 拖到总位移 60〔40〕，松开该键。继续右拖到总位移 90〔60〕像素。松开鼠标。

拖动中已经在按下处看到切点。按键前后指针相同。松手处没有再切一刀。两轨在 1892 帧切开。左半段互链，右半段互链，右半段源入点为 292。编辑菜单写撤消。按一次 Ctrl+Z 恢复原区间和链接。

本机图名为 timeline-b-razdragalt.png。尺寸 1945 × 938〔1296.67 × 625.33〕。

另见本机图 timeline-b-razdragalthover.png、timeline-b-razdragaltheld.png、timeline-b-razdragaltdrag.png、timeline-b-razdragaltundo.png。

### PR-TOOLS-215 剃刀按下后右拖 / Ctrl

「pr:panel/tools」、「pr:tool/razor」、「pr:panel/timeline」、「pr:menu/edit.undo」

V1 第三段内。在 (1161,474)〔774,316〕 按下。向右拖 30〔20〕像素。按住 Ctrl 拖到总位移 60〔40〕，松开该键。继续右拖到总位移 90〔60〕像素。松开鼠标。

拖动中已经在按下处看到切点。按键前后指针相同。松手处没有再切一刀。两轨在 1892 帧切开。左半段互链，右半段互链，右半段源入点为 292。编辑菜单写撤消。按一次 Ctrl+Z 恢复原区间和链接。

本机图名为 timeline-b-razdragctrl.png。尺寸 1945 × 938〔1296.67 × 625.33〕。

另见本机图 timeline-b-razdragctrlhover.png、timeline-b-razdragctrlheld.png、timeline-b-razdragctrldrag.png、timeline-b-razdragctrlundo.png。

### PR-TOOLS-216 剃刀按下后右拖 / Esc

「pr:panel/tools」、「pr:tool/razor」、「pr:panel/timeline」、「pr:menu/edit.undo」

V1 第三段内。在 (1161,474)〔774,316〕 按下。向右拖 30〔20〕像素。继续右拖到总位移 90〔60〕像素。按 Esc 后松开鼠标。

拖动中已经在按下处看到切点。Esc 没有撤回原切点。松手处没有再切一刀。两轨在 1892 帧切开。左半段互链，右半段互链，右半段源入点为 292。编辑菜单写撤消。按一次 Ctrl+Z 恢复原区间和链接。

本机图名为 timeline-b-razescape.png。尺寸 1945 × 938〔1296.67 × 625.33〕。

另见本机图 timeline-b-razescapehover.png、timeline-b-razescapedrag.png、timeline-b-razescapeundo.png。

## 剃刀在播放头附近的吸附

从 x=716 至 772〔477.33 至 514.67〕逐像素横扫，y=474〔316〕。在 A1 的 y=593〔395.33〕对照 x=744〔496〕处的颜色。指针 x=733 至 756〔488.67 至 504〕时，预览线贴在播放头，实色由 #4096F3 变为 #FAFAFA。相对实色播放头线是左 11〔7.33〕至右 12〔8〕像素。以下各点均实际切开、保存、撤消。此范围只对应本次缩放比例和位置。

### PR-TOOLS-217 相对播放头 0〔0〕像素

「pr:panel/tools」、「pr:tool/razor」、「pr:panel/timeline」、「pr:menu/edit.undo」

第二段内。点 (744,474)〔496,316〕。

吸附，切在播放头。V1、A1 各多一个切点，位置均为 967 帧。编辑菜单写撤消。按一次 Ctrl+Z 恢复原区间和链接。

本机图名为 timeline-b-raznear.png。尺寸 1945 × 938〔1296.67 × 625.33〕。

另见本机图 timeline-b-raznearhover.png、timeline-b-raznearundo.png。

### PR-TOOLS-218 相对播放头 8〔5.33〕像素

「pr:panel/tools」、「pr:tool/razor」、「pr:panel/timeline」、「pr:menu/edit.undo」

第二段内。点 (752,474)〔501.33,316〕。

吸附，切在播放头。V1、A1 各多一个切点，位置均为 967 帧。编辑菜单写撤消。按一次 Ctrl+Z 恢复原区间和链接。

本机图名为 timeline-b-razfar.png。尺寸 1945 × 938〔1296.67 × 625.33〕。

另见本机图 timeline-b-razfarhover.png、timeline-b-razfarundo.png。

### PR-TOOLS-219 相对播放头 -12〔-8〕像素

「pr:panel/tools」、「pr:tool/razor」、「pr:panel/timeline」、「pr:menu/edit.undo」

第二段内。点 (732,474)〔488,316〕。

脱离吸附。V1、A1 各多一个切点，位置均为 938 帧。编辑菜单写撤消。按一次 Ctrl+Z 恢复原区间和链接。

本机图名为 timeline-b-razsnap732.png。尺寸 1945 × 938〔1296.67 × 625.33〕。

另见本机图 timeline-b-razsnap732hover.png、timeline-b-razsnap732undo.png。

### PR-TOOLS-220 相对播放头 -11〔-7.33〕像素

「pr:panel/tools」、「pr:tool/razor」、「pr:panel/timeline」、「pr:menu/edit.undo」

第二段内。点 (733,474)〔488.67,316〕。

吸附，切在播放头。V1、A1 各多一个切点，位置均为 967 帧。编辑菜单写撤消。按一次 Ctrl+Z 恢复原区间和链接。

本机图名为 timeline-b-razsnap733.png。尺寸 1945 × 938〔1296.67 × 625.33〕。

另见本机图 timeline-b-razsnap733hover.png、timeline-b-razsnap733undo.png。

### PR-TOOLS-221 相对播放头 12〔8〕像素

「pr:panel/tools」、「pr:tool/razor」、「pr:panel/timeline」、「pr:menu/edit.undo」

第二段内。点 (756,474)〔504,316〕。

吸附，切在播放头。V1、A1 各多一个切点，位置均为 967 帧。编辑菜单写撤消。按一次 Ctrl+Z 恢复原区间和链接。

本机图名为 timeline-b-razsnap756.png。尺寸 1945 × 938〔1296.67 × 625.33〕。

另见本机图 timeline-b-razsnap756hover.png、timeline-b-razsnap756undo.png。

### PR-TOOLS-222 相对播放头 13〔8.67〕像素

「pr:panel/tools」、「pr:tool/razor」、「pr:panel/timeline」、「pr:menu/edit.undo」

第二段内。点 (757,474)〔504.67,316〕。

脱离吸附。V1、A1 各多一个切点，位置均为 994 帧。编辑菜单写撤消。按一次 Ctrl+Z 恢复原区间和链接。

本机图名为 timeline-b-razsnap757.png。尺寸 1945 × 938〔1296.67 × 625.33〕。

另见本机图 timeline-b-razsnap757hover.png、timeline-b-razsnap757undo.png。
