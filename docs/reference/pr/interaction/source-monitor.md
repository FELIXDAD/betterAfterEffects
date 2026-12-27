# 源监视器 / Source Monitor

Premiere 26.0.2.2 · Windows 11 x64 · 简体中文 · 2026-12-27。已实测三种尺寸、菜单、底排及按钮编辑器、三组三点插入与覆盖、四点长度不同时的五项插入与覆盖、6 个菜单落点、匹配帧和反转匹配帧。其余交互待测。共 82 项。

下列外观与按钮项覆盖 「pr:panel/source-monitor」、「pr:menu/window.source-monitor」。详见 [source-monitor.json](source-monitor.json)。

## 面板布局

由上至下为标签、适合窗口的 16∶9 画面、时码和缩放、时间尺、双端缩放条、传输键。画面外底色 #1D1D1D，时码墨高约 10。播放键与相邻的逐帧键中心距约 32。缩放和分辨率之间多出仅拖视频和仅拖音频两个手柄。

屏幕 3840 × 2160，系统缩放 150%。表中坐标和尺寸为物理像素除以 1.5，原点在各图左上角。窄窗表量的是可见边界。字号用字形的可见高度记录，没看清软件内部字号。

## 复测

| 编号 | 初态及操作 | 结果 | 宽 × 高（100%） | 本机图名 |
|---|---|---|---|---|
| PR-SOURCE-MONITOR-101 | 双击项目中的源视频，停在 00:00:00:00。激活停靠面板，读取面板组外沿。 | 画面左上 (55.33, 49.33)，宽 862，高 484.67。最下排有入出点和播放控制，右端是加号。 | 965.33 × 668 | source-monitor.png |
| PR-SOURCE-MONITOR-102 | 面板停靠，标签可见。单击标签右侧的面板菜单，按从上到下的顺序读取。 | 灰表示不可用，勾表示已选。〔〕内列出子项。 | 197.33 × 182 | source-monitor-menu.png |
| PR-SOURCE-MONITOR-103 | 在面板菜单中选浮动面板。调宽浮窗，量取标题栏以下的客户区。 | 画面左上 (159.33, 64.67)，宽 1210.67，高 680.67。时间尺和导航条横向伸长，播放键居中。 | 1521.33 × 878.67 | source-monitor-wide.png |
| PR-SOURCE-MONITOR-104 | 浮动面板。把客户区收至 320 × 540。 | 画面缩至 284 × 160，上下留空。中间仅剩转到入点、后退一帧、播放、前进一帧、转到出点，右端出现双箭头和加号。两个拖动手柄还在，右侧分辨率只露开头。 | 320 × 540 | source-monitor-narrow.png |
| PR-SOURCE-MONITOR-105 | 从窄窗开始。拖右下角越过左上角，松开。量外框。 | 外框只容下标题栏和关闭按钮。看不到面板正文。 | 39.33 × 37.33 | source-monitor-min.png |

## 窄窗控件

| 控件或区域 | x | y | 宽 | 高 |
|---|---:|---:|---:|---:|
| 标题 | 13.33 | 16.67 | 84 | 10.67 |
| 面板菜单 | 110.67 | 18.67 | 7.33 | 7.33 |
| 画面 | 22 | 155.33 | 284 | 160 |
| 当前时码 | 29.33 | 428.67 | 76 | 10 |
| 缩放选择 | 129.33 | 421.33 | 95.33 | 24 |
| 仅拖视频 | 236 | 426 | 12 | 13.33 |
| 时间尺 | 22 | 456 | 285.33 | 14 |
| 缩放条 | 22 | 484 | 285.33 | 13.33 |
| 退一帧 | 127.33 | 510.67 | 11.33 | 8.67 |
| 播放 | 159.33 | 510.67 | 9.33 | 8.67 |
| 进一帧 | 190 | 510.67 | 11.33 | 9.33 |
| 溢出 | 263.33 | 511.33 | 10 | 8 |
| 加号 | 282.67 | 509.33 | 11.33 | 11.33 |

## 三种宽度下的时码、标尺和底排

补量 101、103、104 三张图。每格按 x / y / 宽 / 高 排列，单位为 100% 像素，原点同各图左上角。时码、手柄和按钮取可见笔画，亮度按 RGB 最大分量大于 93、底排大于 88 计。下拉框取可见外框。时间尺的宽与下方导航条对齐。横线表示该图没有显示。

停靠图宽 1448〔965.33〕，播放图形的中心在 x=760〔506.67〕，比面板中线靠右 36〔24〕。加号右边缘只余 10〔6.67〕。宽窗与窄窗的播放图形都在中线右侧 6〔4〕，加号右边缘余 40〔26.67〕和 39〔26〕。在默认底排一节另有宽 1159、1539〔772.67、1026〕的停靠图。两次加号右边缘也分别余 10 和 41〔6.67、27.33〕。1448 宽图只量了位置，加号能否点击没测。

窄窗原表把当前时码、时间尺和底排部分图形向下多算 1〔0.67〕像素，本次按原图修正。缩放条计入上缘混色行，高 20〔13.33〕，其中实色 #4B4B4B 高 19〔12.67〕。仅拖视频手柄的 y 同样上移 1〔0.67〕。

| 控件 | 停靠 101 | 拉宽 103 | 变窄 104 |
|---|---|---|---|
| 当前时码 | 29.33 / 555.33 / 76 / 10 | 29.33 / 766.67 / 76 / 10 | 29.33 / 428.67 / 76 / 10 |
| 缩放选择 | 129.33 / 548 / 95.33 / 24 | 129.33 / 759.33 / 95.33 / 24 | 129.33 / 421.33 / 95.33 / 24 |
| 仅拖视频 | 454 / 552.67 / 12 / 13.33 | 732 / 764 / 12 / 13.33 | 236 / 426 / 12 / 13.33 |
| 仅拖音频 | 484.67 / 556 / 14 / 8.67 | 762.67 / 767.33 / 14 / 8.67 | 266.67 / 429.33 / 14 / 8.67 |
| 分辨率可见区域 | 727.33 / 548 / 86.67 / 24 | 1283.33 / 759.33 / 86.67 / 24 | 291.33 / 421.33 / 26.67 / 24 |
| 扳手 | 827.33 / 552.67 / 14 / 14.67 | 1383.33 / 764 / 14 / 14.67 | — |
| 持续时间 | 854 / 555.33 / 76.67 / 10 | 1410 / 766.67 / 76.67 / 10 | — |
| 时间尺 | 22 / 582.67 / 930 / 14 | 22 / 794 / 1486 / 14 | 22 / 456 / 285.33 / 14 |
| 缩放条 | 22 / 610.67 / 930 / 13.33 | 22 / 822 / 1486 / 13.33 | 22 / 484 / 285.33 / 13.33 |
| 左圆环 | 22 / 611.33 / 12 / 12.67 | 22 / 822.67 / 12 / 12.67 | 22 / 484.67 / 12 / 12.67 |
| 右圆环 | 940 / 611.33 / 12 / 12 | 1496 / 822.67 / 12 / 12 | 294.67 / 484.67 / 12.67 / 12.67 |
| 搜索类似帧 | 291.33 / 634.67 / 15.33 / 15.33 | 549.33 / 846 / 15.33 / 15.33 | — |
| 添加标记 | 326 / 637.33 / 9.33 / 10 | 584 / 848.67 / 9.33 / 10 | — |
| 标记入点 | 362 / 635.33 / 4 / 13.33 | 620 / 846.67 / 4 / 13.33 | — |
| 标记出点 | 392 / 635.33 / 4 / 13.33 | 650 / 846.67 / 4 / 13.33 | — |
| 转到入点 | 436 / 635.33 / 15.33 / 13.33 | 694 / 846.67 / 15.33 / 13.33 | 93.33 / 508.67 / 15.33 / 13.33 |
| 后退一帧 | 470 / 636.67 / 11.33 / 9.33 | 728 / 848 / 11.33 / 9.33 | 127.33 / 510.67 / 11.33 / 8.67 |
| 播放-停止切换 | 502 / 636.67 / 9.33 / 9.33 | 760 / 848 / 9.33 / 9.33 | 159.33 / 510.67 / 9.33 / 8.67 |
| 前进一帧 | 532.67 / 636.67 / 11.33 / 9.33 | 790.67 / 848 / 11.33 / 9.33 | 190 / 510.67 / 11.33 / 9.33 |
| 转到出点 | 564 / 634.67 / 14 / 13.33 | 822 / 846 / 14 / 13.33 | 221.33 / 508.67 / 14 / 12.67 |
| 插入 | 608.67 / 635.33 / 19.33 / 12 | 866.67 / 846.67 / 19.33 / 12 | — |
| 覆盖 | 640.67 / 635.33 / 19.33 / 12 | 898.67 / 846.67 / 19.33 / 12 | — |
| 导出帧 | 676 / 635.33 / 14 / 11.33 | 934 / 846.67 / 14 / 11.33 | — |
| 切换代理 | 708.67 / 635.33 / 12.67 / 12.67 | 966.67 / 846.67 / 12.67 / 12.67 | — |
| 溢出 | — | — | 263.33 / 511.33 / 10 / 8 |
| 按钮编辑器 | 947.33 / 636 / 11.33 / 11.33 | 1483.33 / 847.33 / 11.33 / 11.33 | 282.67 / 509.33 / 11.33 / 11.33 |

## 面板菜单

菜单外框在 150% 下为 296 × 273，折算为 197.33 × 182。从左上角起，首项文字位于 (37.33, 8)，墨高 11.33。第 4、6 项后有分隔线。线宽 180，高 0.67。底色 #F9F9F9，普通文字 #000000。灰字 #9F9F9F。横线 #D7D7D7。

JSON 的 sample.ink100 按菜单顺序列出顶层各项的文字范围。左侧标记、快捷键、右箭头如有，分别按菜单项编号列在 leftMarkInk100、shortcutInk100、arrowInk100，编号从 1 开始。separator100 记录分隔线。各框均为 100% 下的 x、y、宽、高。

1. 关闭面板
2. 浮动面板
3. 关闭组中的其他面板（灰）
4. 面板组设置〔关闭面板组、取消面板组停靠、最大化面板组、堆叠的面板组、堆栈中的单独面板（灰）、小选项卡（勾）〕
5. 关闭
6. 全部关闭
7. 源: 〈当前项〉（勾）

## 量尺与颜色

JSON 的 sample 按行列出文字和控件的可见范围。相邻笔画可能合在一起，不能从中推断点击区域。色值取自界面显示。停靠图包含标签栏，浮窗图从系统标题栏下缘起算，最小图含系统边框。

## 默认底排

本节为简体中文实测。监视器停止播放，使用上面相同的素材。按屏幕位置逐一悬停，读取提示并用截图核对。保留提示中的按键名，本节没有执行对应快捷键。未切换英文界面。按钮没有独立清单 ID 时只关联面板和窗口入口。

表中点位相对本机底排裁图左上角，先列 150% 物理像素，再列 100% 换算值。宽 1159（772.67），高 76（50.67）。点位是实际悬停点，不能当作完整热区。加号在此宽度下可见。悬停 x=1140、1138（760、758.67）没看到提示，在后一点单击没弹窗。将右分隔线向右拖 380（253.33），宽变为 1539（1026）后，加号出现提示并能打开。末行坐标使用拉宽图。没测出变化的临界宽度。

| 编号 | 左起 | 悬停提示 | 点位 150% | 点位 100% |
|---|---:|---|---|---|
| PR-SOURCE-MONITOR-106 | 1 | 搜索类似帧 | 303, 38 | 202, 25.33 |
| PR-SOURCE-MONITOR-107 | 2 | 添加标记 (M) | 351, 38 | 234, 25.33 |
| PR-SOURCE-MONITOR-108 | 3 | 标记入点 (I) | 401, 38 | 267.33, 25.33 |
| PR-SOURCE-MONITOR-109 | 4 | 标记出点 (O) | 446, 38 | 297.33, 25.33 |
| PR-SOURCE-MONITOR-110 | 5 | 转到入点 (Shift+I) | 520, 38 | 346.67, 25.33 |
| PR-SOURCE-MONITOR-111 | 6 | 后退一帧 (左侧) | 568, 37 | 378.67, 24.67 |
| PR-SOURCE-MONITOR-112 | 7 | 播放-停止切换 (空格键) | 615, 37 | 410, 24.67 |
| PR-SOURCE-MONITOR-113 | 8 | 前进一帧 (右侧) | 662, 37 | 441.33, 24.67 |
| PR-SOURCE-MONITOR-114 | 9 | 转到出点 (Shift+O) | 710, 37 | 473.33, 24.67 |
| PR-SOURCE-MONITOR-115 | 10 | 插入 (,) | 782, 37 | 521.33, 24.67 |
| PR-SOURCE-MONITOR-116 | 11 | 覆盖 (.) | 830, 37 | 553.33, 24.67 |
| PR-SOURCE-MONITOR-117 | 12 | 导出帧 (Ctrl+Shift+E) | 879, 36 | 586, 24 |
| PR-SOURCE-MONITOR-118 | 13 | 切换代理 | 926, 37 | 617.33, 24.67 |
| PR-SOURCE-MONITOR-119 | 14 | 按钮编辑器 | 1489, 37 | 992.67, 24.67 |

本机图名为 source-monitor-transport.png、source-monitor-transport-tips.png、source-monitor-wide-transport.png。

## 按钮编辑器

PR-SOURCE-MONITOR-200　单击最右边的加号。弹出按钮编辑器，宽高 645 × 333（430 × 222）。右下角没有可拖动的大小调整边框。

面板底色 #1D1D1D，图形 #B0B0B0，标题墨高约 11.33。工具从左到右、从上到下排列。列距 78（52），行距 54（36）。y=269（179.33）处有 2（1.33）厚的 #111111 分隔线。左下是重置布局。右下确定为蓝底 #066CE7，取消为描边，两者各 80 × 36（53.33 × 24）。下表行列从 1 起，默认位置对应上表。横线表示不在默认底排。点位相对弹窗左上。

按 RGB 最大分量大于 88 量图形的可见范围，不包含周围留白。图形框列写 x、y、宽、高，单位为 100% 像素。按钮的完整点击范围没量。第一行第 1 列和第 2 列的图形各宽 5〔3.33〕像素。第四行第 5、6 列是空白，空格框放在第 7 列。确定与取消外框间距 14〔9.33〕，取消右边和窗口右边之间余 15〔10〕。重置布局的底色为 #0E0E0E。

| 控件 | x | y | 宽 | 高 |
|---|---:|---:|---:|---:|
| 标题 | 10.67 | 12 | 58.67 | 11.33 |
| 分隔线 | 1.33 | 179.33 | 427.33 | 1.33 |
| 重置布局 | 10 | 192 | 73.33 | 24 |
| 确定 | 304 | 192 | 53.33 | 24 |
| 取消 | 366.67 | 192 | 53.33 | 24 |

| 编号 | 行 / 列 | 悬停提示 | 默认位置 | 点位 150% | 点位 100% | 图形框 100% |
|---|---|---|---|---|---|---|
| PR-SOURCE-MONITOR-201 | 1 / 1 | 标记入点 (I) | 3 | 49, 77 | 32.67, 51.33 | 32.67, 44.67, 3.33, 13.33 |
| PR-SOURCE-MONITOR-202 | 1 / 2 | 标记出点 (O) | 4 | 127, 77 | 84.67, 51.33 | 82, 44.67, 3.33, 13.33 |
| PR-SOURCE-MONITOR-203 | 1 / 3 | 清除入点 (Ctrl+Shift+I) | — | 205, 77 | 136.67, 51.33 | 130, 44.67, 10, 13.33 |
| PR-SOURCE-MONITOR-204 | 1 / 4 | 清除出点 (Ctrl+Shift+O) | — | 283, 77 | 188.67, 51.33 | 186, 44.67, 10, 13.33 |
| PR-SOURCE-MONITOR-205 | 1 / 5 | 转到入点 (Shift+I) | 5 | 361, 77 | 240.67, 51.33 | 234.67, 44.67, 14.67, 13.33 |
| PR-SOURCE-MONITOR-206 | 1 / 6 | 转到出点 (Shift+O) | 9 | 439, 77 | 292.67, 51.33 | 286, 44.67, 13.33, 13.33 |
| PR-SOURCE-MONITOR-207 | 1 / 7 | 从入点到出点播放视频 | — | 517, 77 | 344.67, 51.33 | 336.67, 44.67, 16.67, 13.33 |
| PR-SOURCE-MONITOR-208 | 2 / 1 | 添加标记 (M) | 2 | 49, 131 | 32.67, 87.33 | 28, 82.67, 9.33, 10 |
| PR-SOURCE-MONITOR-209 | 2 / 2 | 转到下一标记 (Shift+M) | — | 127, 131 | 84.67, 87.33 | 76, 82.67, 18, 9.33 |
| PR-SOURCE-MONITOR-210 | 2 / 3 | 转到上一标记 (Ctrl+Shift+M) | — | 205, 131 | 136.67, 87.33 | 128, 82.67, 18, 9.33 |
| PR-SOURCE-MONITOR-211 | 2 / 4 | 后退一帧 (左侧) | 6 | 283, 131 | 188.67, 87.33 | 184, 82.67, 11.33, 9.33 |
| PR-SOURCE-MONITOR-212 | 2 / 5 | 前进一帧 (右侧) | 8 | 361, 131 | 240.67, 87.33 | 234.67, 82.67, 11.33, 9.33 |
| PR-SOURCE-MONITOR-213 | 2 / 6 | 播放-停止切换 (空格键) | 7 | 439, 131 | 292.67, 87.33 | 288, 82.67, 9.33, 9.33 |
| PR-SOURCE-MONITOR-214 | 2 / 7 | 播放邻近区域 (Shift+K) | — | 517, 131 | 344.67, 87.33 | 336, 80, 16.67, 12.67 |
| PR-SOURCE-MONITOR-215 | 3 / 1 | 循环播放 | — | 49, 185 | 32.67, 123.33 | 24.67, 116.67, 15.33, 13.33 |
| PR-SOURCE-MONITOR-216 | 3 / 2 | 插入 (,) | 10 | 127, 185 | 84.67, 123.33 | 74.67, 116.67, 19.33, 12.67 |
| PR-SOURCE-MONITOR-217 | 3 / 3 | 覆盖 (.) | 11 | 205, 185 | 136.67, 123.33 | 126.67, 116.67, 19.33, 12.67 |
| PR-SOURCE-MONITOR-218 | 3 / 4 | 安全边距 | — | 283, 185 | 188.67, 123.33 | 180, 116.67, 18, 14.67 |
| PR-SOURCE-MONITOR-219 | 3 / 5 | 导出帧 (Ctrl+Shift+E) | 12 | 361, 185 | 240.67, 123.33 | 234, 118, 14, 11.33 |
| PR-SOURCE-MONITOR-220 | 3 / 6 | 切换代理 | 13 | 439, 185 | 292.67, 123.33 | 286.67, 118, 12.67, 12 |
| PR-SOURCE-MONITOR-221 | 3 / 7 | 切换多机位视图 (Shift+0) | — | 517, 185 | 344.67, 123.33 | 336, 119.33, 18, 9.33 |
| PR-SOURCE-MONITOR-222 | 4 / 1 | 绑定源与节目 | — | 49, 239 | 32.67, 159.33 | 22, 152, 21.33, 14.67 |
| PR-SOURCE-MONITOR-223 | 4 / 2 | 切换 VR 视频显示 | — | 127, 239 | 84.67, 159.33 | 77.33, 152.67, 15.33, 14.67 |
| PR-SOURCE-MONITOR-224 | 4 / 3 | 强制媒体刷新 | — | 205, 239 | 136.67, 159.33 | 130.67, 152.67, 14, 14.67 |
| PR-SOURCE-MONITOR-225 | 4 / 4 | 搜索类似帧 | 1 | 283, 239 | 188.67, 159.33 | 182, 152.67, 14.67, 15.33 |
| PR-SOURCE-MONITOR-226 | 4 / 7 | 空格 | 两处间隔 | 517, 241 | 344.67, 160.67 | 340, 148, 10, 24.67 |

本机图名为 source-monitor-button-editor.png、source-monitor-button-editor-tips.png。

### PR-SOURCE-MONITOR-300 默认排列核验

点左下的重置布局，核对蓝框内的预览，点取消。编辑器有 25 个功能按钮，默认摆放 13 个。另有一个空格件，默认放在标记出点后和转到出点后。重置前后的底排预览像素一致。取消后保留原排列。关闭编辑器后空格只保留间距。若把空格件也算入，编辑器内共 26 项。

本机图名为 source-monitor-button-preview.png、source-monitor-button-defaults.png、source-monitor-button-reset.png、source-monitor-button-cancel.png。

## 三点与四点编辑

25 fps，源和原序列各 1600 帧，从第 0 帧起算。本文的“出”是按按钮时的画面帧，包含这一帧。写入范围用 [入,出+1) 表示。JSON 的范围与结束边界也采用此约定。例如源入 250、出 299 是 00:00:10:00 至 00:00:11:24，共 50 帧。

每项都从相同原序列开始。时间轴上无片段被选中，V1、A1 源修补和目标轨道为蓝色。V1/A1 自 793 至 1600 为一对链接片段，V2 在 1135 结束。用监视器底排按钮打点，未给出的点通过标记菜单清除。序列播放头另外移到 1100，源播放头移到 275。源监视器有焦点。

实测时拿画面和保存后的测试项目核对。读每条轨道的首尾边界、源范围、链接分组和两个播放头。每次操作后单独撤销一次，核对轨道和时段恢复。编辑菜单只显示“撤消”，没有列出动作名。每项的第一张图是初态，第二张是操作后，截图保留两监视器底部与时间轴上半部。

共同关联 「pr:panel/source-monitor」、「pr:panel/program-monitor」、「pr:panel/timeline」、「pr:menu/markers.mark-in」、「pr:menu/markers.mark-out」、「pr:menu/edit.undo」。插入另关联 「pr:menu/clip.insert」，覆盖另关联 「pr:menu/clip.overwrite」。

### 三点编辑

源监视器有焦点时，中文标点输入下按一次逗号，菜单可用，轨道、标记和时码均未变。切到英文输入后执行下列按键。各次回到原输入状态。此差异只在本次环境观察到。

| 编号 | 标记 | 按键 | 取源 | 写入 | 序列播放头 | 序列总帧数 |
|---|---|---|---|---|---:|---:|
| PR-SOURCE-MONITOR-301 | 源入250、出299，序列入1250。 | 逗号插入 | [250,300) | [1250,1300) | 1300 | 1650 |
| PR-SOURCE-MONITOR-302 | 源入250、出299，序列入1250。 | 句号覆盖 | [250,300) | [1250,1300) | 1300 | 1600 |
| PR-SOURCE-MONITOR-303 | 源入250、出299，序列出1324。 | 逗号插入 | [250,300) | [1275,1325) | 1325 | 1650 |
| PR-SOURCE-MONITOR-304 | 源入250、出299，序列出1324。 | 句号覆盖 | [250,300) | [1275,1325) | 1325 | 1600 |
| PR-SOURCE-MONITOR-305 | 源入250，序列入1250、出1324。 | 逗号插入 | [250,325) | [1250,1325) | 1325 | 1675 |
| PR-SOURCE-MONITOR-306 | 源入250，序列入1250、出1324。 | 句号覆盖 | [250,325) | [1250,1325) | 1325 | 1600 |

只标序列出点时，从它后面的边界往前数 50 帧。只标源入点时，按序列长度取 75 帧，不给源补出点。插入使原尾段向后移动，覆盖保留后段原来的绝对位置。

### 四点长度不等

源入 250、出 299，序列入 1250、出 1324。单击底排覆盖。弹出[适合剪辑](fit-clip.md)，提示源比目标短。每次打开第五项均已选，“总是使用此选择”未勾。每次只点一个单选项，再点确定。选项本身没有独立清单 ID。

| 编号 | 选项 | 实取源 | 写入 | 写入帧数 | 序列播放头 |
|---|---|---|---|---:|---:|
| PR-SOURCE-MONITOR-307 | 更改剪辑速度（适合填充） | [250,300) | [1250,1325) | 75 | 1325 |
| PR-SOURCE-MONITOR-308 | 忽略源入点 | [225,300) | [1250,1325) | 75 | 1325 |
| PR-SOURCE-MONITOR-309 | 忽略源出点 | [250,325) | [1250,1325) | 75 | 1325 |
| PR-SOURCE-MONITOR-310 | 忽略序列入点 | [250,300) | [1275,1325) | 50 | 1325 |
| PR-SOURCE-MONITOR-311 | 忽略序列出点 | [250,300) | [1250,1300) | 50 | 1300 |

更改剪辑速度时，保存后的音频和视频速度均为 0.6666666865，源边界仍是 [250,300)。其余四项以原速取片。五次覆盖后序列都为 1600 帧。

### 编辑后状态

以上各项都清空了序列入出点，序列播放头停在新片段结束边界。源监视器保留原有标记，源播放头仍在 275。V1 和 A1 新写入的两段互相链接，时间轴上没有片段选框。无论选择忽略哪一点，都只影响本次实际取片与写入范围。上表补充规格 PR-MON-009 和 PR-MON-010。这组没有测源段长于目标或时长相同。

| 编号 | 本机图名 |
|---|---|
| PR-SOURCE-MONITOR-301 | source-monitor-301-before.png、source-monitor-301.png |
| PR-SOURCE-MONITOR-302 | source-monitor-302-before.png、source-monitor-302.png |
| PR-SOURCE-MONITOR-303 | source-monitor-303-before.png、source-monitor-303.png |
| PR-SOURCE-MONITOR-304 | source-monitor-304-before.png、source-monitor-304.png |
| PR-SOURCE-MONITOR-305 | source-monitor-305-before.png、source-monitor-305.png |
| PR-SOURCE-MONITOR-306 | source-monitor-306-before.png、source-monitor-306.png |
| PR-SOURCE-MONITOR-307 | source-monitor-307-before.png、source-monitor-307.png、fit-clip-307.png、fit-clip.png |
| PR-SOURCE-MONITOR-308 | source-monitor-308-before.png、source-monitor-308.png、fit-clip-308.png、fit-clip-308-open.png |
| PR-SOURCE-MONITOR-309 | source-monitor-309-before.png、source-monitor-309.png、fit-clip-309.png、fit-clip-309-open.png |
| PR-SOURCE-MONITOR-310 | source-monitor-310-before.png、source-monitor-310.png、fit-clip-310.png、fit-clip-310-open.png |
| PR-SOURCE-MONITOR-311 | source-monitor-311-before.png、source-monitor-311.png、fit-clip-311.png、fit-clip-311-open.png |

### 已选中的旧片段

另测同样的源入 250、出 299 与序列入 1250。预先单击 V1 第一段，屏幕物理坐标 (850,1591)，100% 为 (566.67,1060.67)。确认 [0,395) 上的 V1/A1 同时出现白框。再把焦点交给源监视器。旧片段完全在写入区间之外。

PR-SOURCE-MONITOR-312　先选中 [0,395) 的 V1/A1。再将焦点交给源监视器，按逗号插入。取源 [250,300)。写入 [1250,1300) 共 50 帧，序列长 1650 帧。序列播放头到 1300（00:00:52:00）。序列入出点清空。源标记不变，源播放头仍在 275。旧片段及链接音频保留选框，新写的片段没有选框。本机图名为 source-monitor-312-before.png、source-monitor-312.png。

PR-SOURCE-MONITOR-313　先选中 [0,395) 的 V1/A1。再将焦点交给源监视器，按句号覆盖。取源 [250,300)。写入 [1250,1300) 共 50 帧，序列长 1600 帧。序列播放头到 1300（00:00:52:00）。序列入出点清空。源标记不变，源播放头仍在 275。旧片段及链接音频保留选框，新写的片段没有选框。本机图名为 source-monitor-313-before.png、source-monitor-313.png。

## 画面、标尺、底排和扳手的菜单

自制 960 × 540 视频带音频，25 fps，1600 帧。无入出点，右侧时长 00:01:04:00。源停在第 0 帧，时间码 00:00:00:00，无源标记。面板 1159 × 1002〔772.67 × 668〕。取面板左上为点击原点。菜单以各自窗口左上为原点。只展开查看，Esc 收起。勾表示选中，灰表示不可用，〔〕内列出子菜单。清单中没有单列的命令关联面板 ID。下文点位先给 150% 实测物理像素，〔〕内为 100% 像素。表格为 100% 像素。

画面、标尺和扳手弹出浅色菜单。底色 #F9F9F9，字色 #000000，灰项 #9F9F9F。第一行文字从 x 56〔37.33〕附近开始，常见汉字墨高 17 至 18〔11.33 至 12〕。同组相邻行起点通常差 35〔23.33〕。组间横线 #D7D7D7，高 1〔0.67〕。放大率和回放分辨率弹出深色列表，底色 #1D1D1D，边框 #4B4B4B。这几项菜单在 JSON 的 ink100 按顺序列出各行文字范围，不含左侧勾、圆点和右侧箭头。

### PR-SOURCE-MONITOR-501 画面内部

<details>
<summary>关联清单中的 62 个 ID</summary>

- 「pr:panel/source-monitor」
- 「pr:menu/clip.multi-camera.enable」
- 「pr:menu/clip.rename」
- 「pr:menu/clip.insert」
- 「pr:menu/clip.overwrite」
- 「pr:menu/clip.speed-duration」
- 「pr:menu/clip.audio-options.audio-gain」
- 「pr:menu/clip.make-subclip」
- 「pr:menu/clip.edit-subclip」
- 「pr:menu/sequence.make-subsequence」
- 「pr:menu/markers.mark-in」
- 「pr:menu/markers.mark-out」
- 「pr:menu/markers.mark-split.video-in」
- 「pr:menu/markers.mark-split.video-out」
- 「pr:menu/markers.mark-split.audio-in」
- 「pr:menu/markers.mark-split.audio-out」
- 「pr:menu/markers.go-to-in」
- 「pr:menu/markers.go-to-out」
- 「pr:menu/markers.go-to-split.video-in」
- 「pr:menu/markers.go-to-split.video-out」
- 「pr:menu/markers.go-to-split.audio-in」
- 「pr:menu/markers.go-to-split.audio-out」
- 「pr:menu/markers.clear-in」
- 「pr:menu/markers.clear-out」
- 「pr:menu/markers.clear-in-and-out」
- 「pr:menu/markers.add-marker」
- 「pr:menu/markers.go-to-next-marker」
- 「pr:menu/markers.go-to-previous-marker」
- 「pr:menu/markers.clear-selected-marker」
- 「pr:menu/markers.clear-markers」
- 「pr:menu/markers.edit-marker」
- 「pr:menu/markers.add-chapter-marker」
- 「pr:menu/markers.add-flash-cue-marker」
- 「pr:menu/view.playback-resolution.full」
- 「pr:menu/view.playback-resolution.half」
- 「pr:menu/view.playback-resolution.quarter」
- 「pr:menu/view.playback-resolution.eighth」
- 「pr:menu/view.playback-resolution.sixteenth」
- 「pr:menu/view.paused-resolution.full」
- 「pr:menu/view.paused-resolution.half」
- 「pr:menu/view.paused-resolution.quarter」
- 「pr:menu/view.paused-resolution.eighth」
- 「pr:menu/view.paused-resolution.sixteenth」
- 「pr:menu/view.high-quality-playback」
- 「pr:menu/view.display-mode.composite-video」
- 「pr:menu/view.display-mode.alpha」
- 「pr:menu/view.display-mode.red」
- 「pr:menu/view.display-mode.green」
- 「pr:menu/view.display-mode.blue」
- 「pr:menu/view.display-mode.multi-camera」
- 「pr:menu/view.display-mode.audio-waveform」
- 「pr:menu/view.magnification.fit」
- 「pr:menu/view.magnification.10」
- 「pr:menu/view.magnification.25」
- 「pr:menu/view.magnification.50」
- 「pr:menu/view.magnification.75」
- 「pr:menu/view.magnification.100」
- 「pr:menu/view.magnification.150」
- 「pr:menu/view.magnification.200」
- 「pr:menu/view.magnification.400」
- 「pr:menu/view.magnification.800」
- 「pr:menu/view.magnification.1600」

</details>

适合，合成视频。右击 (504,435)〔336,290〕。

顶层 41 项。插入、覆盖、速度/持续时间、音频增益、制作和编辑子剪辑可用，制作子序列灰。显示模式中有音频波形，多机位灰。底部叠加设置只列设置一项。

1. 多机位（灰）〔启用（灰）、切换相机音频（灰）〕
2. 媒体文件属性
3. 重命名
4. 在项目中显示
5. 插入
6. 覆盖
7. 速度/持续时间...
8. 音频增益...
9. 制作子剪辑...
10. 编辑子剪辑...
11. 制作子序列（灰）
12. 搜索类似帧
13. 标记入点
14. 标记出点
15. 标记拆分〔视频入点、视频出点、音频入点、音频出点〕
16. 转到入点
17. 转到出点
18. 转到拆分（灰）〔视频入点（灰）、视频出点（灰）、音频入点（灰）、音频出点（灰）〕
19. 清除入点（灰）
20. 清除出点（灰）
21. 清除入点和出点(N)（灰）
22. 添加标记
23. 转到下一个标记（灰）
24. 转到上一个标记（灰）
25. 清除所选的标记（灰）
26. 清除标记（灰）
27. 编辑标记...（灰）
28. 添加章节标记...
29. 添加 Flash 提示标记...
30. 场（灰）〔显示第一个场（灰）、显示第二个场（灰）、显示双场（灰）〕
31. 回放分辨率〔完整（勾）、1/2、1/4（灰）、1/8（灰）、1/16（灰）〕
32. 暂停分辨率〔完整（勾）、1/2、1/4（灰）、1/8（灰）、1/16（灰）〕
33. 高品质回放
34. 显示模式〔合成视频（勾）、音频波形、Alpha、红色、绿色、蓝色、多机位（灰）〕
35. VR 视频（灰）〔启用（灰）、显示控件（灰）（勾）、轨道头戴式显示器（灰）、设置...（灰）〕
36. Adobe 沉浸式环境（灰）
37. 监视器多声道模拟立体声
38. 放大率〔适合（勾）、10%、25%、50%、75%、100%、150%、200%、400%、800%、1600%〕
39. 安全边距
40. 叠加
41. 叠加设置〔设置...〕

本机图名为 source-monitor-context-video.png。尺寸 332 × 1661〔221.33 × 1107.33〕。

另见本机图 source-monitor-context-reference.png。

顶层第 1、4、6、7、8、10、11、12、15、18、21、24、26、27、29、30、33、34、37、38 项后有分隔线。

### PR-SOURCE-MONITOR-502 放大率

<details>
<summary>关联清单中的 12 个 ID</summary>

- 「pr:panel/source-monitor」
- 「pr:menu/view.magnification.fit」
- 「pr:menu/view.magnification.10」
- 「pr:menu/view.magnification.25」
- 「pr:menu/view.magnification.50」
- 「pr:menu/view.magnification.75」
- 「pr:menu/view.magnification.100」
- 「pr:menu/view.magnification.150」
- 「pr:menu/view.magnification.200」
- 「pr:menu/view.magnification.400」
- 「pr:menu/view.magnification.800」
- 「pr:menu/view.magnification.1600」

</details>

当前为适合。单击 (317,840)〔211.33,560〕。

适合带勾，下有分隔线。依次为 10%、25%、50%、75%、100%、150%、200%、400%、800%、1600%，均可选。百分比行距 36〔24〕。列表右上角有一小块停留提示，未遮住项目文字。

本机图名为 source-monitor-context-scale.png。尺寸 145 × 420〔96.67 × 280〕。

### PR-SOURCE-MONITOR-503 回放分辨率

<details>
<summary>关联清单中的 6 个 ID</summary>

- 「pr:panel/source-monitor」
- 「pr:menu/view.playback-resolution.full」
- 「pr:menu/view.playback-resolution.half」
- 「pr:menu/view.playback-resolution.quarter」
- 「pr:menu/view.playback-resolution.eighth」
- 「pr:menu/view.playback-resolution.sixteenth」

</details>

当前为完整。单击 (911,840)〔607.33,560〕。

五项依次为完整、1/2、1/4、1/8、1/16。完整带勾，1/2 可用，后三项灰。画面右键和扳手菜单中的回放及暂停分辨率也显示同样的勾和灰。

本机图名为 source-monitor-context-resolution.png。尺寸 131 × 192〔87.33 × 128〕。

### PR-SOURCE-MONITOR-504 扳手

<details>
<summary>关联清单中的 6 个 ID</summary>

- 「pr:panel/source-monitor」
- 「pr:menu/view.playback-resolution.full」
- 「pr:menu/view.playback-resolution.half」
- 「pr:menu/view.playback-resolution.quarter」
- 「pr:menu/view.playback-resolution.eighth」
- 「pr:menu/view.playback-resolution.sixteenth」

</details>、「pr:menu/view.paused-resolution.full」、「pr:menu/view.paused-resolution.half」、「pr:menu/view.paused-resolution.quarter」、「pr:menu/view.paused-resolution.eighth」、「pr:menu/view.paused-resolution.sixteenth」、「pr:menu/view.high-quality-playback」、「pr:menu/view.display-mode.composite-video」、「pr:menu/view.display-mode.alpha」、「pr:menu/view.display-mode.red」、「pr:menu/view.display-mode.green」、「pr:menu/view.display-mode.blue」、「pr:menu/view.display-mode.multi-camera」、「pr:menu/view.display-mode.audio-waveform」

监视器暂停。单击 (961,840)〔640.67,560〕。

顶层 27 项。在时间轴中打开序列、多机位、编辑摄像机灰。可选音频波形。监视器色彩管理下选中绑定到活动序列色彩管理。叠加设置下有设置和三个预设，自定义叠加带勾。

1. 绑定源与节目
2. 在时间轴中打开序列（灰）
3. 合成视频（勾）
4. 音频波形
5. RGBA 通道〔Alpha、红色、绿色、蓝色〕
6. 多机位（灰）
7. VR 视频（灰）〔启用（灰）、显示控件（灰）（勾）、设置...（灰）〕
8. 监视器多声道模拟立体声
9. 显示第一个场（灰）
10. 显示第二个场（灰）
11. 显示双场（灰）
12. 回放分辨率〔完整（勾）、1/2、1/4（灰）、1/8（灰）、1/16（灰）〕
13. 暂停分辨率〔完整（勾）、1/2、1/4（灰）、1/8（灰）、1/16（灰）〕
14. 高品质回放
15. 监视器色彩管理〔绑定到活动序列色彩管理（勾）、将宽色域源媒体显示为 Log 媒体、在扩展动态范围内显示源〕
16. 循环
17. 显示传送控件（勾）
18. 显示滚动条
19. 显示音频时间单位
20. 显示标记（勾）
21. 显示丢帧指示器
22. 时间标尺数字
23. 安全边距
24. 透明网格
25. 编辑摄像机...（灰）
26. 叠加
27. 叠加设置〔设置...、编辑叠加、V1 仅叠加、自定义叠加（勾）〕

本机图名为 source-monitor-context-wrench.png。尺寸 332 × 1050〔221.33 × 700〕。

另见本机图 source-monitor-context-overlays.png、source-monitor-overlays.png。

顶层第 2、6、8、11、14、15、16、24、25 项后有分隔线。

### PR-SOURCE-MONITOR-505 时间标尺空白处

<details>
<summary>关联清单中的 24 个 ID</summary>

- 「pr:panel/source-monitor」
- 「pr:menu/markers.mark-in」
- 「pr:menu/markers.mark-out」
- 「pr:menu/markers.mark-split.video-in」
- 「pr:menu/markers.mark-split.video-out」
- 「pr:menu/markers.mark-split.audio-in」
- 「pr:menu/markers.mark-split.audio-out」
- 「pr:menu/markers.go-to-in」
- 「pr:menu/markers.go-to-out」
- 「pr:menu/markers.go-to-split.video-in」
- 「pr:menu/markers.go-to-split.video-out」
- 「pr:menu/markers.go-to-split.audio-in」
- 「pr:menu/markers.go-to-split.audio-out」
- 「pr:menu/markers.clear-in」
- 「pr:menu/markers.clear-out」
- 「pr:menu/markers.clear-in-and-out」
- 「pr:menu/markers.add-marker」
- 「pr:menu/markers.go-to-next-marker」
- 「pr:menu/markers.go-to-previous-marker」
- 「pr:menu/markers.clear-selected-marker」
- 「pr:menu/markers.clear-markers」
- 「pr:menu/markers.edit-marker」
- 「pr:menu/markers.add-chapter-marker」
- 「pr:menu/markers.add-flash-cue-marker」

</details>

播放头未覆盖点击位置。右击 (394,884)〔262.67,589.33〕。

顶层 20 项。标记拆分可选视频入点、视频出点、音频入点、音频出点。转到拆分和四个子项都灰，转到上一或下一标记、清除标记均灰。显示标记勾选，显示音频时间单位和时间标尺数字未勾。

1. 标记入点
2. 标记出点
3. 标记拆分〔视频入点、视频出点、音频入点、音频出点〕
4. 转到入点
5. 转到出点
6. 转到拆分（灰）〔视频入点（灰）、视频出点（灰）、音频入点（灰）、音频出点（灰）〕
7. 清除入点（灰）
8. 清除出点（灰）
9. 清除入点和出点(N)（灰）
10. 添加标记
11. 转到下一个标记（灰）
12. 转到上一个标记（灰）
13. 清除所选的标记（灰）
14. 清除标记（灰）
15. 编辑标记...（灰）
16. 添加章节标记...
17. 添加 Flash 提示标记...
18. 显示音频时间单位
19. 显示标记（勾）
20. 时间标尺数字

本机图名为 source-monitor-context-ruler.png。尺寸 308 × 783〔205.33 × 522〕。

顶层第 3、6、9、12、14、15、17 项后有分隔线。

### PR-SOURCE-MONITOR-506 传送按钮左侧空白

「pr:panel/source-monitor」

传送控件已显示。右击 (164,965)〔109.33,643.33〕。

约 0.51 秒后未看到菜单。面板内截图与 501 的起始图逐像素一致，播放头仍在原处。

本机图名为 source-monitor-context-transport.png。尺寸 1159 × 1002〔772.67 × 668〕。

## 四点编辑，插入长度不相同

另建本地项目。25 fps，源素材与原序列均为 1600 帧。V1、A1 各有一整段互链片段，二轨均已修补、瞄准、同步锁定。时间轴没有片段白框。源和序列用同一份自制素材。下文区间不含右边界，出点显示帧比右边界少 1。下文点位先给 150% 实测物理像素，〔〕内为 100% 像素。表格为 100% 像素。

源入 250、出 299，播放头 275。序列入 1250、出 1324，播放头 1100。每次先保存并核对两组入出点。点源监视器底排插入。五次都出现[适合剪辑](fit-clip.md)，第五项“忽略序列出点”默认选中，“总是使用此选择”未勾。下面单选项和确定按钮点位以窗口可见左上角为原点。

| 编号 | 选项 | 取源 | 写入区间 | 插入帧数 | 序列播放头 | 总帧数 |
|---|---|---|---|---:|---:|---:|
| PR-SOURCE-MONITOR-314 | 更改剪辑速度（适合填充） | [250,300) | [1250,1325) | 75 | 1325 | 1675 |
| PR-SOURCE-MONITOR-315 | 忽略源入点 | [225,300) | [1250,1325) | 75 | 1325 | 1675 |
| PR-SOURCE-MONITOR-316 | 忽略源出点 | [250,325) | [1250,1325) | 75 | 1325 | 1675 |
| PR-SOURCE-MONITOR-317 | 忽略序列入点 | [250,300) | [1275,1325) | 50 | 1325 | 1650 |
| PR-SOURCE-MONITOR-318 | 忽略序列出点 | [250,300) | [1250,1300) | 50 | 1300 | 1650 |

### PR-SOURCE-MONITOR-314 更改剪辑速度（适合填充）

「pr:panel/source-monitor」、「pr:panel/program-monitor」、「pr:panel/timeline」、「pr:menu/clip.insert」、「pr:menu/markers.mark-in」、「pr:menu/markers.mark-out」、「pr:menu/edit.undo」

恢复整段并重设四点，源长 50 帧，序列标记长 75 帧。点插入。在窗口内点 (56,165)〔37.33,110〕，再点确定 (292,433)〔194.67,288.67〕。

取源 [250,300)。音视频的播放速度均约 66.67%。两轨插入 [1250,1325)，原来从第 1250 帧起的内容后移 75 帧，序列总长 1675 帧。播放头停在第 1325 帧，序列入出点清空。源入出点仍为 250、299，源播放头仍在 275。前段、插入段、后段各自音画互链。按一次 Ctrl+Z，V1/A1 恢复成一整段。

本机图名为 source-monitor-b-i0.png。尺寸 2964 × 839〔1976 × 559.33〕。

另见本机图 source-monitor-b-i0pre.png、fit-clip-b-i0open.png、fit-clip-b-i0.png。

### PR-SOURCE-MONITOR-315 忽略源入点

「pr:panel/source-monitor」、「pr:panel/program-monitor」、「pr:panel/timeline」、「pr:menu/clip.insert」、「pr:menu/markers.mark-in」、「pr:menu/markers.mark-out」、「pr:menu/edit.undo」

恢复整段并重设四点，源长 50 帧，序列标记长 75 帧。点插入。在窗口内点 (56,201)〔37.33,134〕，再点确定 (292,433)〔194.67,288.67〕。

取源 [225,300)。音视频均按原速。两轨插入 [1250,1325)，原来从第 1250 帧起的内容后移 75 帧，序列总长 1675 帧。播放头停在第 1325 帧，序列入出点清空。源入出点仍为 250、299，源播放头仍在 275。前段、插入段、后段各自音画互链。按一次 Ctrl+Z，V1/A1 恢复成一整段。

本机图名为 source-monitor-b-i1.png。尺寸 2964 × 839〔1976 × 559.33〕。

另见本机图 source-monitor-b-i1pre.png、fit-clip-b-i1open.png、fit-clip-b-i1.png。

### PR-SOURCE-MONITOR-316 忽略源出点

「pr:panel/source-monitor」、「pr:panel/program-monitor」、「pr:panel/timeline」、「pr:menu/clip.insert」、「pr:menu/markers.mark-in」、「pr:menu/markers.mark-out」、「pr:menu/edit.undo」

恢复整段并重设四点，源长 50 帧，序列标记长 75 帧。点插入。在窗口内点 (56,237)〔37.33,158〕，再点确定 (292,433)〔194.67,288.67〕。

取源 [250,325)。音视频均按原速。两轨插入 [1250,1325)，原来从第 1250 帧起的内容后移 75 帧，序列总长 1675 帧。播放头停在第 1325 帧，序列入出点清空。源入出点仍为 250、299，源播放头仍在 275。前段、插入段、后段各自音画互链。按一次 Ctrl+Z，V1/A1 恢复成一整段。

本机图名为 source-monitor-b-i2.png。尺寸 2964 × 839〔1976 × 559.33〕。

另见本机图 source-monitor-b-i2pre.png、fit-clip-b-i2open.png、fit-clip-b-i2.png。

### PR-SOURCE-MONITOR-317 忽略序列入点

「pr:panel/source-monitor」、「pr:panel/program-monitor」、「pr:panel/timeline」、「pr:menu/clip.insert」、「pr:menu/markers.mark-in」、「pr:menu/markers.mark-out」、「pr:menu/edit.undo」

恢复整段并重设四点，源长 50 帧，序列标记长 75 帧。点插入。在窗口内点 (56,273)〔37.33,182〕，再点确定 (292,433)〔194.67,288.67〕。

取源 [250,300)。音视频均按原速。两轨插入 [1275,1325)，原来从第 1275 帧起的内容后移 50 帧，序列总长 1650 帧。播放头停在第 1325 帧，序列入出点清空。源入出点仍为 250、299，源播放头仍在 275。前段、插入段、后段各自音画互链。按一次 Ctrl+Z，V1/A1 恢复成一整段。

本机图名为 source-monitor-b-i3.png。尺寸 2964 × 839〔1976 × 559.33〕。

另见本机图 source-monitor-b-i3pre.png、fit-clip-b-i3open.png、fit-clip-b-i3.png。

### PR-SOURCE-MONITOR-318 忽略序列出点

「pr:panel/source-monitor」、「pr:panel/program-monitor」、「pr:panel/timeline」、「pr:menu/clip.insert」、「pr:menu/markers.mark-in」、「pr:menu/markers.mark-out」、「pr:menu/edit.undo」

恢复整段并重设四点，源长 50 帧，序列标记长 75 帧。点插入。在窗口内点 (56,309)〔37.33,206〕，再点确定 (292,433)〔194.67,288.67〕。

取源 [250,300)。音视频均按原速。两轨插入 [1250,1300)，原来从第 1250 帧起的内容后移 50 帧，序列总长 1650 帧。播放头停在第 1300 帧，序列入出点清空。源入出点仍为 250、299，源播放头仍在 275。前段、插入段、后段各自音画互链。按一次 Ctrl+Z，V1/A1 恢复成一整段。

本机图名为 source-monitor-b-i4.png。尺寸 2964 × 839〔1976 × 559.33〕。

另见本机图 source-monitor-b-i4pre.png、fit-clip-b-i4open.png、fit-clip-b-i4.png。

## 匹配帧与反转匹配帧 / Match Frame and Reverse Match Frame

自制 25 fps 逐帧编号素材，共 1600 帧。时间轴放两遍，每遍在源第 800 帧切开。V1、A1 从左到右为四对互链片段，每段 800 帧，源入点依次为 0、800、0、800。帧从 0 数，区间右端不含。链接选择开启。默认 V1 和 A1 均为目标轨，无选中项。按 F 前时间轴有焦点。源范围由源标尺灰带、时长和切点核对，序列帧另由保存值核对。只测了同一素材重复使用，未测多层遮挡。下文点位先给 150% 实测物理像素，〔〕内为 100% 像素。

### PR-SOURCE-MONITOR-319 匹配第二段中的帧

「pr:panel/source-monitor」、「pr:menu/sequence.match-frame」、「pr:panel/timeline」、「pr:panel/program-monitor」

播放头在第二段内第 967 帧。按一次 F。

焦点移到源监视器，显示源第 967 帧（00:00:38:17）。源标尺高亮 [800,1600)，时长 00:00:32:00。序列仍在 967。源高亮从中间切点开始，持续至素材尾。

本机图名为 source-monitor-c-match2.png。尺寸 1448 × 1002〔965.33 × 668〕。

另见本机图 timeline-b-match2.png、program-monitor-c-match2.png。

### PR-SOURCE-MONITOR-320 匹配相邻两次使用的分界帧

「pr:panel/source-monitor」、「pr:menu/sequence.match-frame」、「pr:panel/timeline」、「pr:panel/program-monitor」

源中原来显示第 967 帧。序列到第二、三段的切点 1600。按一次 F。

焦点移到源监视器，显示源第 0 帧（00:00:00:00）。源标尺高亮 [0,800)，时长 00:00:32:00。序列仍在 1600。命中右侧的第三段，源高亮移至前半段。

本机图名为 source-monitor-c-matchboundary.png。尺寸 1448 × 1002〔965.33 × 668〕。

另见本机图 timeline-b-matchboundary.png、program-monitor-c-matchboundary.png。

### PR-SOURCE-MONITOR-321 匹配第三段中的帧

「pr:panel/source-monitor」、「pr:menu/sequence.match-frame」、「pr:panel/timeline」、「pr:panel/program-monitor」

序列第 1867 帧，距第三段起点 267 帧。按一次 F。

焦点移到源监视器，显示源第 267 帧（00:00:10:17）。源标尺高亮 [0,800)，时长 00:00:32:00。序列仍在 1867。

本机图名为 source-monitor-c-match3.png。尺寸 1448 × 1002〔965.33 × 668〕。

另见本机图 timeline-b-match3.png、program-monitor-c-match3.png。

### PR-SOURCE-MONITOR-322 匹配序列的最后一帧

「pr:panel/source-monitor」、「pr:menu/sequence.match-frame」、「pr:panel/timeline」、「pr:panel/program-monitor」

序列第 3199 帧。按一次 F。

焦点移到源监视器，显示源第 1599 帧（00:01:03:24）。源标尺高亮 [800,1600)，时长 00:00:32:00。序列仍在 3199。

本机图名为 source-monitor-c-match4.png。尺寸 1448 × 1002〔965.33 × 668〕。

另见本机图 timeline-b-match4.png、program-monitor-c-match4.png。

### PR-SOURCE-MONITOR-323 序列片尾之后

「pr:panel/source-monitor」、「pr:menu/sequence.match-frame」、「pr:panel/timeline」、「pr:panel/program-monitor」

接上条，移到尾界 3200，播放头下没有片段。按一次 F。

焦点留在时间轴。源监视器仍显示源第 1599 帧（00:01:03:24）。源标尺高亮 [800,1600)，时长 00:00:32:00。序列仍在 3200。画面、范围与上条相同。

本机图名为 source-monitor-c-matchend.png。尺寸 1448 × 1002〔965.33 × 668〕。

另见本机图 timeline-b-matchend.png、program-monitor-c-matchend.png。

### PR-SOURCE-MONITOR-324 选中另一段再匹配

「pr:panel/source-monitor」、「pr:menu/sequence.match-frame」、「pr:panel/timeline」、「pr:panel/program-monitor」

播放头在第三段的 1800。点时间轴 V1 的 (886,474)〔590.67,316〕 选中第二对。按一次 F。

焦点移到源监视器，显示源第 200 帧（00:00:08:00）。源标尺高亮 [0,800)，时长 00:00:32:00。序列仍在 1800。白框保留在第二对。匹配使用第三段。

本机图名为 source-monitor-c-matchselect.png。尺寸 1448 × 1002〔965.33 × 668〕。

另见本机图 timeline-b-matchselect.png、program-monitor-c-matchselect.png。

### PR-SOURCE-MONITOR-325 仅音频轨为目标

「pr:panel/source-monitor」、「pr:menu/sequence.match-frame」、「pr:panel/timeline」、「pr:panel/program-monitor」

清空选择。仅 A1 目标按钮亮，序列第 1900 帧。按一次 F。

焦点移到源监视器，显示源第 300 帧（00:00:12:00）。源标尺高亮 [0,800)，时长 00:00:32:00。序列仍在 1900。源仍显示编号视频。

本机图名为 source-monitor-c-matchonlya.png。尺寸 1448 × 1002〔965.33 × 668〕。

另见本机图 timeline-b-matchonlya.png、program-monitor-c-matchonlya.png。

### PR-SOURCE-MONITOR-326 仅视频轨为目标

「pr:panel/source-monitor」、「pr:menu/sequence.match-frame」、「pr:panel/timeline」、「pr:panel/program-monitor」

仅 V1 目标按钮亮，序列第 2000 帧。按一次 F。

焦点移到源监视器，显示源第 400 帧（00:00:16:00）。源标尺高亮 [0,800)，时长 00:00:32:00。序列仍在 2000。

本机图名为 source-monitor-c-matchonlyv.png。尺寸 1448 × 1002〔965.33 × 668〕。

另见本机图 timeline-b-matchonlyv.png、program-monitor-c-matchonlyv.png。

### PR-SOURCE-MONITOR-327 全部目标按钮关闭

「pr:panel/source-monitor」、「pr:menu/sequence.match-frame」、「pr:panel/timeline」、「pr:panel/program-monitor」

V1、A1 目标按钮都灰，序列第 2100 帧。按一次 F。

焦点移到源监视器，显示源第 500 帧（00:00:20:00）。源标尺高亮 [0,800)，时长 00:00:32:00。序列仍在 2100。两个按钮仍灰。

本机图名为 source-monitor-c-matchnone.png。尺寸 1448 × 1002〔965.33 × 668〕。

另见本机图 timeline-b-matchnone.png、program-monitor-c-matchnone.png。

### PR-SOURCE-MONITOR-328 反转匹配到后一次使用

「pr:panel/source-monitor」、「pr:menu/sequence.reverse-match-frame」、「pr:panel/timeline」、「pr:panel/program-monitor」

重新点亮 V1、A1。在序列第 1800 帧按 F，源显示第 200 帧。点源监视器时码 (92,820)〔61.33,546.67〕，全选后输入 00001017 并回车。核对源第 267 帧、序列仍为 1800。按一次 Shift+R。

序列播放头跳到第 1867 帧（00:01:14:17）。源仍为第 267 帧，源范围仍是 [0,800)，焦点留在源监视器。这次到第三段。

本机图名为 source-monitor-c-mfirst267.png。尺寸 1448 × 1002〔965.33 × 668〕。

另见本机图 timeline-b-mfirst267.png、program-monitor-c-mfirst267.png、source-monitor-c-mbefore267.png、program-monitor-c-mbefore267.png。

### PR-SOURCE-MONITOR-329 再按一次反转匹配

「pr:panel/source-monitor」、「pr:menu/sequence.reverse-match-frame」、「pr:panel/timeline」、「pr:panel/program-monitor」

接上条，序列第 1867 帧。源第 267 帧，未点其他面板。按一次 Shift+R。

序列播放头跳到第 267 帧（00:00:10:17）。源仍为第 267 帧，源范围仍是 [0,800)，焦点留在源监视器。这次到第一段，两次命中相距 1600 帧。

本机图名为 source-monitor-c-msecond267.png。尺寸 1448 × 1002〔965.33 × 668〕。

另见本机图 timeline-b-msecond267.png、program-monitor-c-msecond267.png。
