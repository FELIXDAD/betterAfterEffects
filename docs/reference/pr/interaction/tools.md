# 工具 / Tools

Premiere 26.0.2.2 · Windows 11 x64 · 简体中文 · 2026-12-27。已测外观、13 个工具键的三种焦点和无标签上沿。各工具的拖动与修饰键待测。共 22 项。

101 至 105 覆盖 「pr:panel/tools」、「pr:menu/window.tools」。详见 [tools.json](tools.json)。

## 面板布局

无标题文字和面板菜单按钮。选择底板 #066CE7，选中图案白色，其余图案 #B0B0B0，面板 #1D1D1D，外沿 #000000。工具中心距 32。有分组的格子右下角带三角。没有常驻字号可量。

屏幕 3840 × 2160，系统缩放 150%。表中坐标和尺寸为物理像素除以 1.5，原点在各图左上角。窄窗表量的是可见边界。字号用字形的可见高度记录，没看清软件内部字号。

## 复测

| 编号 | 初态及操作 | 结果 | 宽 × 高（100%） | 本机图名 |
|---|---|---|---|---|
| PR-TOOLS-101 | 选择工具处于活动状态。工具列停靠在项目与时间轴之间。量取停靠区，含两侧黑边。 | 由上到下是选择、向前选择轨道、波纹编辑、剃刀、外滑、钢笔、矩形、对象蒙版、手形、文字、生成式扩展。最后一个只记录外观。 | 54 × 625.33 | tools.png |
| PR-TOOLS-102 | 单列工具栏。分别按住带三角的按钮 650 ms。 | 弹出七组。右键点工具栏空白处没有看到原生菜单。个别组中第二行被提示遮住，名称和键位合并参考键位表。 | 见长按分组 | 见下表 |
| PR-TOOLS-103 | 在停靠状态下，向右拖右边界 1427 物理像素（951.33）。 | 11 项变为一排，首个蓝底左上约 (24, 8)。右端留空，按钮间距没有按比例增加。 | 1005.33 × 625.33 | tools-wide.png |
| PR-TOOLS-104 | 从宽状态开始。拖分隔线使面板宽度为 320。 | 第一行排 9 项。文字和生成式扩展折到第二行，靠左对齐。 | 320 × 625.33 | tools-narrow.png |
| PR-TOOLS-105 | 从 320 宽开始。向左拖右边界 712 物理像素（474.67），松开。 | 停在宽 54，回到原来的一列。 | 54 × 625.33 | tools-min.png |

## 窄窗控件

| 控件或区域 | x | y | 宽 | 高 |
|---|---:|---:|---:|---:|
| 选择底板 | 13.33 | 18 | 24.67 | 24.67 |
| 向前选择轨道 | 48.67 | 24 | 19.33 | 16.67 |
| 波纹编辑 | 80 | 23.33 | 19.33 | 17.33 |
| 剃刀 | 114 | 23.33 | 15.33 | 15.33 |
| 外滑 | 143.33 | 23.33 | 20.67 | 17.33 |
| 钢笔 | 177.33 | 22.67 | 16 | 16 |
| 矩形 | 209.33 | 23.33 | 18.67 | 17.33 |
| 对象蒙版 | 243.33 | 22.67 | 16.67 | 17.33 |
| 手形 | 274 | 22 | 18 | 18.67 |
| 文字 | 18.67 | 55.33 | 17.33 | 17.33 |
| 生成式扩展边框 | 46 | 50.67 | 23.33 | 23.33 |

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
