# 节目监视器 / Program Monitor

Premiere 26.0.2.2 · Windows 11 x64 · 简体中文 · 2026-12-27。已测三种尺寸、菜单、按钮、编辑器、新建文本、7 个菜单落点、双侧修剪、比较视图和普通序列的多机位显示。真正多机位切换与其他细节待测。共 105 项。

原有 60 项覆盖 「pr:panel/program-monitor」、「pr:menu/window.program-monitor」。详见 [program-monitor.json](program-monitor.json)。

## 面板布局

由上至下为标签、适合窗口的 16∶9 画面、时码和缩放、时间尺、双端缩放条、传输键。画面外底色 #1D1D1D，时码墨高约 10。播放键与相邻的逐帧键中心距约 32。上边和左边各一条像素标尺，底行最左有直接操控入口。

屏幕 3840 × 2160，系统缩放 150%。表中坐标和尺寸为物理像素除以 1.5，原点在各图左上角。窄窗表量的是可见边界。字号用字形的可见高度记录，没看清软件内部字号。

## 复测

| 编号 | 初态及操作 | 结果 | 宽 × 高（100%） | 本机图名 |
|---|---|---|---|---|
| PR-PROGRAM-MONITOR-101 | 节目停在 00:00:15:20，标尺可见。激活停靠面板，读取面板组外沿。 | 画面左上 (78, 49.33)，宽 862，高 484.67。最下排有入出点和播放控制，右端是加号。 | 1010.67 × 668 | program-monitor.png |
| PR-PROGRAM-MONITOR-102 | 面板停靠，标签可见。单击标签右侧的面板菜单，按从上到下的顺序读取。 | 灰表示不可用，勾表示已选。〔〕内列出子项。 | 197.33 × 182 | program-monitor-menu.png |
| PR-PROGRAM-MONITOR-103 | 在面板菜单中选浮动面板。调宽浮窗，量取标题栏以下的客户区。 | 画面左上 (159.33, 64.67)，宽 1210.67，高 680.67。时间尺和导航条横向伸长，播放键居中。 | 1521.33 × 878.67 | program-monitor-wide.png |
| PR-PROGRAM-MONITOR-104 | 浮动面板。把客户区收至 320 × 540。 | 画面缩至 284 × 160，上下留空。中间仅剩转到入点、后退一帧、播放、前进一帧、转到出点，右端出现双箭头和加号。分辨率可见，扳手与时长未见。 | 320 × 540 | program-monitor-narrow.png |
| PR-PROGRAM-MONITOR-105 | 从窄窗开始。拖右下角越过左上角，松开。量外框。 | 外框只容下标题栏和关闭按钮。看不到面板正文。 | 39.33 × 37.33 | program-monitor-min.png |

## 窄窗控件

| 控件或区域 | x | y | 宽 | 高 |
|---|---:|---:|---:|---:|
| 标题 | 14 | 16.67 | 70.67 | 10.67 |
| 面板菜单 | 98.67 | 18.67 | 7.33 | 7.33 |
| 画面 | 22 | 155.33 | 284 | 160 |
| 当前时码 | 29.33 | 428.67 | 76 | 10 |
| 缩放选择 | 129.33 | 421.33 | 95.33 | 24 |
| 分辨率可见区域 | 235.33 | 421.33 | 82.67 | 24 |
| 时间尺 | 22 | 456 | 285.33 | 14 |
| 缩放条 | 22 | 484 | 285.33 | 13.33 |
| 退一帧 | 127.33 | 510.67 | 11.33 | 8.67 |
| 播放 | 159.33 | 510.67 | 9.33 | 8.67 |
| 进一帧 | 190 | 510.67 | 11.33 | 9.33 |
| 溢出 | 263.33 | 511.33 | 10 | 8 |
| 加号 | 282.67 | 509.33 | 11.33 | 11.33 |

## 三种宽度下的时码、标尺和底排

补量 101、103、104 三张图。每格按 x / y / 宽 / 高 排列，单位为 100% 像素，原点同各图左上角。时码、手柄和按钮取可见笔画，亮度按 RGB 最大分量大于 93、底排大于 88 计。下拉框取可见外框。时间尺的宽与下方导航条对齐。横线表示该图没有显示。

底排左侧的直接操控图形和箭头在三种宽度都保留。播放图形中心在中线右侧约 6〔4〕，加号右边缘依次余 41、40、39〔27.33、26.67、26〕。窄窗中间保留 5 个传送按钮，右侧双箭头在前，加号在后。分辨率框右边被截掉一部分，文字和箭头仍看得见。

窄窗原表把当前时码、时间尺和底排部分图形向下多算 1〔0.67〕像素，本次按原图修正。缩放条计入上缘混色行，高 20〔13.33〕，其中实色 #4B4B4B 高 19〔12.67〕。

| 控件 | 停靠 101 | 拉宽 103 | 变窄 104 |
|---|---|---|---|
| 当前时码 | 30 / 555.33 / 76 / 10 | 29.33 / 766.67 / 76 / 10 | 29.33 / 428.67 / 76 / 10 |
| 缩放选择 | 130 / 548 / 95.33 / 24 | 129.33 / 759.33 / 95.33 / 24 | 129.33 / 421.33 / 95.33 / 24 |
| 分辨率可见区域 | 772 / 548 / 86.67 / 24 | 1283.33 / 759.33 / 86.67 / 24 | 235.33 / 421.33 / 82.67 / 24 |
| 扳手 | 872 / 552.67 / 14 / 14.67 | 1383.33 / 764 / 14 / 14.67 | — |
| 持续时间 | 898.67 / 555.33 / 76.67 / 10 | 1410 / 766.67 / 76.67 / 10 | — |
| 时间尺 | 22.67 / 582.67 / 974 / 14 | 22 / 794 / 1486 / 14 | 22 / 456 / 285.33 / 14 |
| 缩放条 | 22.67 / 610.67 / 974 / 13.33 | 22 / 822 / 1486 / 13.33 | 22 / 484 / 285.33 / 13.33 |
| 左圆环 | 22.67 / 611.33 / 12 / 12.67 | 22 / 822.67 / 12 / 12.67 | 22 / 484.67 / 12 / 12.67 |
| 右圆环 | 984.67 / 611.33 / 12 / 12 | 1496 / 822.67 / 12 / 12 | 294.67 / 484.67 / 12.67 / 12.67 |
| 切换到直接操控 | 27.33 / 636 / 14.67 / 12 | 26.67 / 847.33 / 14.67 / 12 | 26.67 / 509.33 / 14.67 / 12 |
| 选择直接操控 | 54 / 639.33 / 9.33 / 6 | 53.33 / 850.67 / 9.33 / 6 | 53.33 / 512.67 / 9.33 / 6 |
| 搜索类似帧 | 294 / 634.67 / 15.33 / 15.33 | 549.33 / 846 / 15.33 / 15.33 | — |
| 添加标记 | 328.67 / 637.33 / 9.33 / 10 | 584 / 848.67 / 9.33 / 10 | — |
| 标记入点 | 364.67 / 635.33 / 4 / 13.33 | 620 / 846.67 / 4 / 13.33 | — |
| 标记出点 | 394.67 / 635.33 / 4 / 13.33 | 650 / 846.67 / 4 / 13.33 | — |
| 转到入点 | 438.67 / 635.33 / 15.33 / 13.33 | 694 / 846.67 / 15.33 / 13.33 | 93.33 / 508.67 / 15.33 / 13.33 |
| 后退一帧 | 472.67 / 636.67 / 11.33 / 9.33 | 728 / 848 / 11.33 / 9.33 | 127.33 / 510.67 / 11.33 / 8.67 |
| 播放-停止切换 | 504.67 / 636.67 / 9.33 / 9.33 | 760 / 848 / 9.33 / 9.33 | 159.33 / 510.67 / 9.33 / 8.67 |
| 前进一帧 | 535.33 / 636.67 / 11.33 / 9.33 | 790.67 / 848 / 11.33 / 9.33 | 190 / 510.67 / 11.33 / 9.33 |
| 转到出点 | 566.67 / 634.67 / 14 / 13.33 | 822 / 846 / 14 / 13.33 | 221.33 / 508.67 / 14 / 12.67 |
| 提升 | 611.33 / 635.33 / 19.33 / 12 | 866.67 / 846.67 / 19.33 / 12 | — |
| 提取 | 643.33 / 635.33 / 19.33 / 12 | 898.67 / 846.67 / 19.33 / 12 | — |
| 导出帧 | 678.67 / 635.33 / 14 / 11.33 | 934 / 846.67 / 14 / 11.33 | — |
| 比较视图 | 707.33 / 634 / 19.33 / 15.33 | 962.67 / 845.33 / 19.33 / 15.33 | — |
| 切换代理 | 743.33 / 635.33 / 12.67 / 12.67 | 998.67 / 846.67 / 12.67 / 12.67 | — |
| 溢出 | — | — | 263.33 / 511.33 / 10 / 8 |
| 按钮编辑器 | 972 / 636 / 11.33 / 11.33 | 1483.33 / 847.33 / 11.33 / 11.33 | 282.67 / 509.33 / 11.33 / 11.33 |

## 面板菜单

菜单外框在 150% 下为 296 × 273，折算为 197.33 × 182。从左上角起，首项文字位于 (37.33, 8)，墨高 11.33。第 4、6 项后有分隔线。线宽 180，高 0.67。底色 #F9F9F9，普通文字 #000000。灰字 #9F9F9F。横线 #D7D7D7。

JSON 的 sample.ink100 按菜单顺序列出顶层各项的文字范围。左侧标记、快捷键、右箭头如有，分别按菜单项编号列在 leftMarkInk100、shortcutInk100、arrowInk100，编号从 1 开始。separator100 记录分隔线。各框均为 100% 下的 x、y、宽、高。

1. 关闭面板
2. 浮动面板
3. 关闭组中的其他面板（灰）
4. 面板组设置〔关闭面板组、取消面板组停靠、最大化面板组、堆叠的面板组、堆栈中的单独面板（灰）、小选项卡（勾）〕
5. 关闭
6. 全部关闭
7. 节目: 〈当前项〉（勾）

## 量尺与颜色

JSON 的 sample 按行列出文字和控件的可见范围。相邻笔画可能合在一起，不能从中推断点击区域。色值取自界面显示。停靠图包含标签栏，浮窗图从系统标题栏下缘起算，最小图含系统边框。

## 默认底排

本节为简体中文实测。监视器停止播放，使用上面相同的素材。按屏幕位置逐一悬停，读取提示并用截图核对。保留提示中的按键名，本节没有执行对应快捷键。未切换英文界面。按钮没有独立清单 ID 时只关联面板和窗口入口。

表中点位相对本机底排裁图左上角，先列 150% 物理像素，再列 100% 换算值。宽 1699（1132.67），高 76（50.67）。点位是实际悬停点，不能当作完整热区。左边的图形和下拉箭头各有提示。它们与最右的加号位于可编辑区域之外。

| 编号 | 左起 | 悬停提示 | 点位 150% | 点位 100% |
|---|---:|---|---|---|
| PR-PROGRAM-MONITOR-106 | 1 | 切换到直接操控 | 52, 38 | 34.67, 25.33 |
| PR-PROGRAM-MONITOR-107 | 2 | 选择直接操控 | 88, 38 | 58.67, 25.33 |
| PR-PROGRAM-MONITOR-108 | 3 | 搜索类似帧 | 544, 38 | 362.67, 25.33 |
| PR-PROGRAM-MONITOR-109 | 4 | 添加标记 (M) | 591, 38 | 394, 25.33 |
| PR-PROGRAM-MONITOR-110 | 5 | 标记入点 (I) | 641, 38 | 427.33, 25.33 |
| PR-PROGRAM-MONITOR-111 | 6 | 标记出点 (O) | 687, 38 | 458, 25.33 |
| PR-PROGRAM-MONITOR-112 | 7 | 转到入点 (Shift+I) | 761, 38 | 507.33, 25.33 |
| PR-PROGRAM-MONITOR-113 | 8 | 后退一帧 (左侧) | 809, 37 | 539.33, 24.67 |
| PR-PROGRAM-MONITOR-114 | 9 | 播放-停止切换 (空格键) | 856, 37 | 570.67, 24.67 |
| PR-PROGRAM-MONITOR-115 | 10 | 前进一帧 (右侧) | 902, 37 | 601.33, 24.67 |
| PR-PROGRAM-MONITOR-116 | 11 | 转到出点 (Shift+O) | 951, 37 | 634, 24.67 |
| PR-PROGRAM-MONITOR-117 | 12 | 提升 (;) | 1023, 37 | 682, 24.67 |
| PR-PROGRAM-MONITOR-118 | 13 | 提取 (') | 1071, 37 | 714, 24.67 |
| PR-PROGRAM-MONITOR-119 | 14 | 导出帧 (Ctrl+Shift+E) | 1119, 36 | 746, 24 |
| PR-PROGRAM-MONITOR-120 | 15 | 比较视图 | 1167, 37 | 778, 24.67 |
| PR-PROGRAM-MONITOR-121 | 16 | 切换代理 | 1216, 37 | 810.67, 24.67 |
| PR-PROGRAM-MONITOR-122 | 17 | 按钮编辑器 | 1649, 37 | 1099.33, 24.67 |

本机图名为 program-monitor-transport.png、program-monitor-transport-tips.png。

## 按钮编辑器

PR-PROGRAM-MONITOR-200　单击最右边的加号。弹出按钮编辑器，宽高 723 × 387（482 × 258）。右下角没有可拖动的大小调整边框。

面板底色 #1D1D1D，图形 #B0B0B0，标题墨高约 11.33。工具从左到右、从上到下排列。列距 78（52），行距 54（36）。y=323（215.33）处有 2（1.33）厚的 #111111 分隔线。左下是重置布局。右下确定为蓝底 #066CE7，取消为描边，两者各 80 × 36（53.33 × 24）。下表行列从 1 起，默认位置对应上表。横线表示不在默认底排。点位相对弹窗左上。

按 RGB 最大分量大于 88 量图形的可见范围，不包含周围留白。图形框列写 x、y、宽、高，单位为 100% 像素。按钮的完整点击范围没量。第一行第 1 列和第 2 列的图形各宽 5〔3.33〕像素。第三行第 6 列的多机位录制圆点中心为 #EE4331。第四行第 9 列和第五行前 8 列为空白。空格框单独在第五行最右。确定与取消外框间距 14〔9.33〕，取消右边和窗口右边之间余 15〔10〕。重置布局的底色为 #0E0E0E。

| 控件 | x | y | 宽 | 高 |
|---|---:|---:|---:|---:|
| 标题 | 10.67 | 12 | 58.67 | 11.33 |
| 分隔线 | 1.33 | 215.33 | 479.33 | 1.33 |
| 重置布局 | 10 | 228 | 73.33 | 24 |
| 确定 | 356 | 228 | 53.33 | 24 |
| 取消 | 418.67 | 228 | 53.33 | 24 |

| 编号 | 行 / 列 | 悬停提示 | 默认位置 | 点位 150% | 点位 100% | 图形框 100% |
|---|---|---|---|---|---|---|
| PR-PROGRAM-MONITOR-201 | 1 / 1 | 标记入点 (I) | 5 | 49, 77 | 32.67, 51.33 | 32.67, 44.67, 3.33, 13.33 |
| PR-PROGRAM-MONITOR-202 | 1 / 2 | 标记出点 (O) | 6 | 127, 77 | 84.67, 51.33 | 82, 44.67, 3.33, 13.33 |
| PR-PROGRAM-MONITOR-203 | 1 / 3 | 清除入点 (Ctrl+Shift+I) | — | 205, 77 | 136.67, 51.33 | 130, 44.67, 10, 13.33 |
| PR-PROGRAM-MONITOR-204 | 1 / 4 | 清除出点 (Ctrl+Shift+O) | — | 283, 77 | 188.67, 51.33 | 186, 44.67, 10, 13.33 |
| PR-PROGRAM-MONITOR-205 | 1 / 5 | 转到入点 (Shift+I) | 7 | 361, 77 | 240.67, 51.33 | 234.67, 44.67, 14.67, 13.33 |
| PR-PROGRAM-MONITOR-206 | 1 / 6 | 转到出点 (Shift+O) | 11 | 439, 77 | 292.67, 51.33 | 286, 44.67, 13.33, 13.33 |
| PR-PROGRAM-MONITOR-207 | 1 / 7 | 转到下一个编辑点 (向下) | — | 517, 77 | 344.67, 51.33 | 338, 44.67, 14, 13.33 |
| PR-PROGRAM-MONITOR-208 | 1 / 8 | 转到上一个编辑点 (向上) | — | 595, 77 | 396.67, 51.33 | 390, 44.67, 14, 13.33 |
| PR-PROGRAM-MONITOR-209 | 1 / 9 | 从入点到出点播放视频 | — | 673, 77 | 448.67, 51.33 | 440.67, 44.67, 16.67, 13.33 |
| PR-PROGRAM-MONITOR-210 | 2 / 1 | 添加标记 (M) | 4 | 49, 131 | 32.67, 87.33 | 28, 82.67, 9.33, 10 |
| PR-PROGRAM-MONITOR-211 | 2 / 2 | 转到下一标记 (Shift+M) | — | 127, 131 | 84.67, 87.33 | 76, 82.67, 18, 9.33 |
| PR-PROGRAM-MONITOR-212 | 2 / 3 | 转到上一标记 (Ctrl+Shift+M) | — | 205, 131 | 136.67, 87.33 | 128, 82.67, 18, 9.33 |
| PR-PROGRAM-MONITOR-213 | 2 / 4 | 后退一帧 (左侧) | 8 | 283, 131 | 188.67, 87.33 | 184, 82.67, 11.33, 9.33 |
| PR-PROGRAM-MONITOR-214 | 2 / 5 | 前进一帧 (右侧) | 10 | 361, 131 | 240.67, 87.33 | 234.67, 82.67, 11.33, 9.33 |
| PR-PROGRAM-MONITOR-215 | 2 / 6 | 播放-停止切换 (空格键) | 9 | 439, 131 | 292.67, 87.33 | 288, 82.67, 9.33, 9.33 |
| PR-PROGRAM-MONITOR-216 | 2 / 7 | 播放邻近区域 (Shift+K) | — | 517, 131 | 344.67, 87.33 | 336, 80, 16.67, 12.67 |
| PR-PROGRAM-MONITOR-217 | 2 / 8 | 循环播放 | — | 595, 131 | 396.67, 87.33 | 388.67, 80.67, 15.33, 13.33 |
| PR-PROGRAM-MONITOR-218 | 2 / 9 | 插入 (,) | — | 673, 131 | 448.67, 87.33 | 438.67, 80.67, 19.33, 12.67 |
| PR-PROGRAM-MONITOR-219 | 3 / 1 | 覆盖 (.) | — | 49, 185 | 32.67, 123.33 | 22.67, 116.67, 19.33, 12.67 |
| PR-PROGRAM-MONITOR-220 | 3 / 2 | 提升 (;) | 12 | 127, 185 | 84.67, 123.33 | 74.67, 116.67, 19.33, 12.67 |
| PR-PROGRAM-MONITOR-221 | 3 / 3 | 提取 (') | 13 | 205, 185 | 136.67, 123.33 | 126.67, 116.67, 19.33, 12.67 |
| PR-PROGRAM-MONITOR-222 | 3 / 4 | 安全边距 | — | 283, 185 | 188.67, 123.33 | 180, 116.67, 18, 14.67 |
| PR-PROGRAM-MONITOR-223 | 3 / 5 | 导出帧 (Ctrl+Shift+E) | 14 | 361, 185 | 240.67, 123.33 | 234, 118, 14, 11.33 |
| PR-PROGRAM-MONITOR-224 | 3 / 6 | 多机位录制开/关 (0) | — | 439, 185 | 292.67, 123.33 | 288, 118.67, 10, 10.67 |
| PR-PROGRAM-MONITOR-225 | 3 / 7 | 切换多机位视图 (Shift+0) | — | 517, 185 | 344.67, 123.33 | 336, 119.33, 18, 9.33 |
| PR-PROGRAM-MONITOR-226 | 3 / 8 | 还原裁剪会话 | — | 595, 185 | 396.67, 123.33 | 390, 120.67, 14, 9.33 |
| PR-PROGRAM-MONITOR-227 | 3 / 9 | 切换代理 | 16 | 673, 185 | 448.67, 123.33 | 442.67, 118, 12.67, 12 |
| PR-PROGRAM-MONITOR-228 | 4 / 1 | 全局 FX 静音 | — | 49, 239 | 32.67, 159.33 | 28, 154.67, 10, 12 |
| PR-PROGRAM-MONITOR-229 | 4 / 2 | 显示标尺 (Ctrl+R) | — | 127, 239 | 84.67, 159.33 | 78, 152.67, 14, 14.67 |
| PR-PROGRAM-MONITOR-230 | 4 / 3 | 显示参考线 (Ctrl+;) | — | 205, 239 | 136.67, 159.33 | 130, 153.33, 14, 13.33 |
| PR-PROGRAM-MONITOR-231 | 4 / 4 | 在节目监视器中对齐 (Ctrl+Shift+;) | — | 283, 239 | 188.67, 159.33 | 180, 152.67, 18, 14.67 |
| PR-PROGRAM-MONITOR-232 | 4 / 5 | 比较视图 | 15 | 361, 239 | 240.67, 159.33 | 230.67, 152, 19.33, 15.33 |
| PR-PROGRAM-MONITOR-233 | 4 / 6 | 绑定源与节目 | — | 439, 239 | 292.67, 159.33 | 282, 152, 21.33, 14.67 |
| PR-PROGRAM-MONITOR-234 | 4 / 7 | 切换 VR 视频显示 | — | 517, 239 | 344.67, 159.33 | 337.33, 152.67, 15.33, 14.67 |
| PR-PROGRAM-MONITOR-235 | 4 / 8 | 搜索类似帧 | 3 | 595, 239 | 396.67, 159.33 | 390, 152.67, 14.67, 15.33 |
| PR-PROGRAM-MONITOR-236 | 5 / 9 | 空格 | 两处间隔 | 673, 295 | 448.67, 196.67 | 444, 184, 10, 24.67 |

本机图名为 program-monitor-button-editor.png、program-monitor-button-editor-tips.png。

### PR-PROGRAM-MONITOR-300 默认排列核验

点左下的重置布局，核对蓝框内的预览，点取消。编辑器有 35 个功能按钮，默认摆放 14 个。另有一个空格件，默认放在标记出点后和转到出点后。重置前后的底排预览像素一致。取消后保留原排列。关闭编辑器后空格只保留间距。若把空格件也算入，编辑器内共 36 项。

本机图名为 program-monitor-button-preview.png、program-monitor-button-defaults.png、program-monitor-button-reset.png、program-monitor-button-cancel.png。


### PR-PROGRAM-MONITOR-401 新建文本图层的起点与默认长度

「pr:panel/program-monitor」、「pr:panel/timeline」、「pr:menu/graphics-and-titles.new-layer.text」、「pr:menu/edit.undo」

自制 960 × 540 序列，第 50 帧。V1 有视频，V2 此处空，再往后第 328 帧有另一段素材。所有片段均未选中。链接选择开。从图形和标题菜单选新建图层 › 文本，保留占位文字。查看节目监视器和时间轴，在测试项目中保存后核对起止帧。取消字体窗口，无其他内容编辑，按一次 Ctrl+Z。

V2 立即出现一个带白框的紫色图形，区间 [50,175)，125 帧，播放头仍在 50。V1 与 A1 没有被切开。节目监视器里文字为白色，蓝色外框有 8 个圆形控制点。图像外侧还能看到选框，文字在画面右边界被截断。

以节目监视器外沿左上为原点。当前画面的右边界约为 x=1483〔988.67〕。文本选框左右控制点的中心约为 x=855、1641〔570、1094〕，上下中心为 y=315、446〔210、297.33〕。左下附近的十字圆环中心为 (855,428)〔570,285.33〕。前者为 150% 物理像素，〔〕内为换算后的 100% 像素。

编辑菜单显示撤消。只撤销一步，V2 的新图形消失。保存后项目中的视频片段由 6 个回到 5 个，包含另一条序列中的一个测试片段。

本机图名为 graphics-before.png、graphics-layer.png、graphics-after.png、graphics-undone.png。

## 画面、标尺、底排和扳手的菜单

自制 960 × 540 视频带音频，25 fps，1600 帧。无入出点，右侧时长 00:01:04:00。序列第 50 帧，时间码 00:00:02:00。第 225、380 帧有标记。面板 1699 × 1002〔1132.67 × 668〕。取面板左上为点击原点。菜单以各自窗口左上为原点。只展开查看，Esc 收起。勾表示选中，灰表示不可用，〔〕内列出子菜单。清单中没有单列的命令关联面板 ID。下文点位先给 150% 实测物理像素，〔〕内为 100% 像素。表格为 100% 像素。

画面、标尺和扳手弹出浅色菜单。底色 #F9F9F9，字色 #000000，灰项 #9F9F9F。第一行文字从 x 56〔37.33〕附近开始，常见汉字墨高 17 至 18〔11.33 至 12〕。同组相邻行起点通常差 35〔23.33〕。组间横线 #D7D7D7，高 1〔0.67〕。放大率和回放分辨率弹出深色列表，底色 #1D1D1D，边框 #4B4B4B。这几项菜单在 JSON 的 ink100 按顺序列出各行文字范围，不含左侧勾、圆点和右侧箭头。

### PR-PROGRAM-MONITOR-501 画面内部

<details>
<summary>关联清单中的 49 个 ID</summary>

- 「pr:panel/program-monitor」
- 「pr:menu/sequence.lift」
- 「pr:menu/sequence.extract」
- 「pr:menu/markers.mark-in」
- 「pr:menu/markers.mark-out」
- 「pr:menu/markers.mark-clip」
- 「pr:menu/markers.mark-selection」
- 「pr:menu/markers.go-to-in」
- 「pr:menu/markers.go-to-out」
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
- 「pr:menu/view.display-mode.comparison-view」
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

适合，合成视频。右击 (730,435)〔486.67,290〕。

顶层 35 项。提升、提取和清除入出点均灰。显示模式选合成视频，多机位和比较视图可用。末尾四项多机位命令都灰，其中显示多机位预览监视器仍带勾。

1. 提升（灰）
2. 提取（灰）
3. 标记入点
4. 标记出点
5. 标记剪辑
6. 标记选择（灰）
7. 转到入点
8. 转到出点
9. 清除入点（灰）
10. 清除出点（灰）
11. 清除入点和出点(N)（灰）
12. 添加标记
13. 转到下一个标记
14. 转到上一个标记
15. 清除所选的标记（灰）
16. 清除标记
17. 编辑标记...（灰）
18. 添加章节标记...
19. 添加 Flash 提示标记...
20. 搜索类似帧
21. 场（灰）〔显示第一个场（灰）、显示第二个场（灰）、显示双场（灰）〕
22. 回放分辨率〔完整（勾）、1/2、1/4（灰）、1/8（灰）、1/16（灰）〕
23. 暂停分辨率〔完整（勾）、1/2、1/4（灰）、1/8（灰）、1/16（灰）〕
24. 高品质回放
25. 显示模式〔合成视频（勾）、Alpha、红色、绿色、蓝色、多机位、比较视图〕
26. VR 视频（灰）〔启用（灰）、显示控件（灰）（勾）、轨道头戴式显示器（灰）、设置...（灰）〕
27. Adobe 沉浸式环境（灰）
28. 监视器多声道模拟立体声
29. 放大率〔适合（勾）、10%、25%、50%、75%、100%、150%、200%、400%、800%、1600%〕
30. 安全边距
31. 叠加
32. 多机位音频跟随视频（灰）
33. 从上至下的多机位选择（灰）
34. 显示多机位预览监视器（灰）（勾）
35. 自动调整多机位回放质量（灰）

本机图名为 program-monitor-context-video.png。尺寸 332 × 1396〔221.33 × 930.67〕。

另见本机图 program-monitor-context-reference.png。

顶层第 2、6、8、11、14、16、17、19、20、21、24、25、28、29、31 项后有分隔线。

### PR-PROGRAM-MONITOR-502 画面左侧空白

<details>
<summary>关联清单中的 49 个 ID</summary>

- 「pr:panel/program-monitor」
- 「pr:menu/sequence.lift」
- 「pr:menu/sequence.extract」
- 「pr:menu/markers.mark-in」
- 「pr:menu/markers.mark-out」
- 「pr:menu/markers.mark-clip」
- 「pr:menu/markers.mark-selection」
- 「pr:menu/markers.go-to-in」
- 「pr:menu/markers.go-to-out」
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
- 「pr:menu/view.display-mode.comparison-view」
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

画面从 x 228〔152〕开始，左侧为深灰区域。右击 (97,399)〔64.67,266〕。

35 项的顺序、子项、勾选和灰显均与 501 一致。菜单外框尺寸也相同。

1. 提升（灰）
2. 提取（灰）
3. 标记入点
4. 标记出点
5. 标记剪辑
6. 标记选择（灰）
7. 转到入点
8. 转到出点
9. 清除入点（灰）
10. 清除出点（灰）
11. 清除入点和出点(N)（灰）
12. 添加标记
13. 转到下一个标记
14. 转到上一个标记
15. 清除所选的标记（灰）
16. 清除标记
17. 编辑标记...（灰）
18. 添加章节标记...
19. 添加 Flash 提示标记...
20. 搜索类似帧
21. 场（灰）〔显示第一个场（灰）、显示第二个场（灰）、显示双场（灰）〕
22. 回放分辨率〔完整（勾）、1/2、1/4（灰）、1/8（灰）、1/16（灰）〕
23. 暂停分辨率〔完整（勾）、1/2、1/4（灰）、1/8（灰）、1/16（灰）〕
24. 高品质回放
25. 显示模式〔合成视频（勾）、Alpha、红色、绿色、蓝色、多机位、比较视图〕
26. VR 视频（灰）〔启用（灰）、显示控件（灰）（勾）、轨道头戴式显示器（灰）、设置...（灰）〕
27. Adobe 沉浸式环境（灰）
28. 监视器多声道模拟立体声
29. 放大率〔适合（勾）、10%、25%、50%、75%、100%、150%、200%、400%、800%、1600%〕
30. 安全边距
31. 叠加
32. 多机位音频跟随视频（灰）
33. 从上至下的多机位选择（灰）
34. 显示多机位预览监视器（灰）（勾）
35. 自动调整多机位回放质量（灰）

本机图名为 program-monitor-context-letterbox.png。尺寸 332 × 1396〔221.33 × 930.67〕。

顶层第 2、6、8、11、14、16、17、19、20、21、24、25、28、29、31 项后有分隔线。

### PR-PROGRAM-MONITOR-503 放大率

<details>
<summary>关联清单中的 12 个 ID</summary>

- 「pr:panel/program-monitor」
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

当前为适合。单击 (317,820)〔211.33,546.67〕。

适合带勾，下有分隔线。依次为 10%、25%、50%、75%、100%、150%、200%、400%、800%、1600%，均可选。百分比行距 36〔24〕。列表右上角有一小块停留提示，未遮住项目文字。

本机图名为 program-monitor-context-scale.png。尺寸 145 × 420〔96.67 × 280〕。

### PR-PROGRAM-MONITOR-504 回放分辨率

<details>
<summary>关联清单中的 6 个 ID</summary>

- 「pr:panel/program-monitor」
- 「pr:menu/view.playback-resolution.full」
- 「pr:menu/view.playback-resolution.half」
- 「pr:menu/view.playback-resolution.quarter」
- 「pr:menu/view.playback-resolution.eighth」
- 「pr:menu/view.playback-resolution.sixteenth」

</details>

当前为完整。单击 (1450,819)〔966.67,546〕。

五项依次为完整、1/2、1/4、1/8、1/16。完整带勾，1/2 可用，后三项灰。画面右键和扳手菜单中的回放及暂停分辨率也显示同样的勾和灰。

本机图名为 program-monitor-context-resolution.png。尺寸 132 × 192〔88 × 128〕。

### PR-PROGRAM-MONITOR-505 扳手

<details>
<summary>关联清单中的 6 个 ID</summary>

- 「pr:panel/program-monitor」
- 「pr:menu/view.playback-resolution.full」
- 「pr:menu/view.playback-resolution.half」
- 「pr:menu/view.playback-resolution.quarter」
- 「pr:menu/view.playback-resolution.eighth」
- 「pr:menu/view.playback-resolution.sixteenth」

</details>、「pr:menu/view.paused-resolution.full」、「pr:menu/view.paused-resolution.half」、「pr:menu/view.paused-resolution.quarter」、「pr:menu/view.paused-resolution.eighth」、「pr:menu/view.paused-resolution.sixteenth」、「pr:menu/view.high-quality-playback」、「pr:menu/view.display-mode.composite-video」、「pr:menu/view.display-mode.alpha」、「pr:menu/view.display-mode.red」、「pr:menu/view.display-mode.green」、「pr:menu/view.display-mode.blue」、「pr:menu/view.display-mode.multi-camera」、「pr:menu/view.display-mode.comparison-view」、「pr:menu/view.show-rulers」、「pr:menu/view.show-guides」、「pr:menu/view.clear-guides」、「pr:menu/view.snap-in-program-monitor」

监视器暂停。单击 (1501,819)〔1000.67,546〕。

顶层 38 项。合成视频、编辑期间时间码叠加、启用传送、显示传送控件、显示标记、显示标尺、显示参考线带勾。比较视图可用。叠加未勾，叠加设置仍可展开，自定义叠加带勾。

1. 绑定源与节目
2. 合成视频（勾）
3. RGBA 通道〔Alpha、红色、绿色、蓝色〕
4. 多机位
5. 比较视图
6. VR 视频（灰）〔启用（灰）、显示控件（灰）（勾）、设置...（灰）〕
7. 监视器多声道模拟立体声
8. 显示第一个场（灰）
9. 显示第二个场（灰）
10. 显示双场（灰）
11. 回放分辨率〔完整（勾）、1/2、1/4（灰）、1/8（灰）、1/16（灰）〕
12. 暂停分辨率〔完整（勾）、1/2、1/4（灰）、1/8（灰）、1/16（灰）〕
13. 高品质回放
14. 编辑期间时间码叠加（勾）
15. 启用传送（勾）
16. 循环
17. 显示传送控件（勾）
18. 显示滚动条
19. 显示音频时间单位
20. 显示标记（勾）
21. 显示丢帧指示器
22. 时间标尺数字
23. 在回放过程中显示直接操控
24. 安全边距
25. 透明网格
26. 全局 FX 静音
27. 显示标尺（勾）
28. 显示参考线（勾）
29. 清除参考线
30. 在节目监视器中对齐
31. 多机位音频跟随视频（灰）
32. 从上至下的多机位选择（灰）
33. 显示多机位预览监视器（灰）（勾）
34. 自动调整多机位回放质量（灰）
35. 传送多机位视图（灰）
36. 编辑摄像机...（灰）
37. 叠加
38. 叠加设置〔设置...、编辑叠加、V1 仅叠加、自定义叠加（勾）〕

本机图名为 program-monitor-context-wrench.png。尺寸 350 × 1457〔233.33 × 971.33〕。

另见本机图 program-monitor-context-overlays.png、program-monitor-overlays.png。

顶层第 1、5、7、10、13、15、16、26、29、30、36 项后有分隔线。

### PR-PROGRAM-MONITOR-506 时间标尺空白处

<details>
<summary>关联清单中的 18 个 ID</summary>

- 「pr:panel/program-monitor」
- 「pr:menu/markers.mark-in」
- 「pr:menu/markers.mark-out」
- 「pr:menu/markers.mark-clip」
- 「pr:menu/markers.mark-selection」
- 「pr:menu/markers.go-to-in」
- 「pr:menu/markers.go-to-out」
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

播放头未覆盖点击位置。右击 (394,885)〔262.67,590〕。

顶层 20 项。标记剪辑可用，标记选择项灰。上一标记、下一标记、清除标记可用。清除所选的标记、编辑标记灰。显示标记勾选，显示音频时间单位和时间标尺数字未勾。

1. 标记入点
2. 标记出点
3. 标记剪辑
4. 标记选择项（灰）
5. 转到入点
6. 转到出点
7. 清除入点（灰）
8. 清除出点（灰）
9. 清除入点和出点（灰）
10. 添加标记
11. 转到下一个标记
12. 转到上一个标记
13. 清除所选的标记（灰）
14. 清除标记
15. 编辑标记...（灰）
16. 添加章节标记...
17. 添加 Flash 提示标记...
18. 显示音频时间单位
19. 显示标记（勾）
20. 时间标尺数字

本机图名为 program-monitor-context-ruler.png。尺寸 308 × 783〔205.33 × 522〕。

顶层第 4、6、9、12、14、15、17 项后有分隔线。

### PR-PROGRAM-MONITOR-507 传送按钮左侧空白

「pr:panel/program-monitor」

传送控件已显示。右击 (317,965)〔211.33,643.33〕。

约 0.51 秒后未看到菜单。面板内截图与 501 的起始图逐像素一致，播放头仍在原处。

本机图名为 program-monitor-context-transport.png。尺寸 1699 × 1002〔1132.67 × 668〕。

## 按钮编辑器的溢出和焦点

新建本地项目，节目监视器左上为屏幕 (1448,118)〔965.33,78.67〕。拖监视器间的分隔线，从屏幕 (1448,705)〔965.33,470〕 到 (1968,705)〔1312,470〕。右端仍在屏幕 x 2964〔1976〕。预览图从屏幕 (1968,945)〔1312,630〕 量。弹出编辑器左上为屏幕 (2048,624)〔1365.33,416〕。未改快捷键。下文点位先给 150% 实测物理像素，〔〕内为 100% 像素。表格为 100% 像素。

### PR-PROGRAM-MONITOR-301 一排预览的尺寸

「pr:panel/program-monitor」

节目监视器宽 996〔664〕，播放头在第 50 帧。点预览图坐标 (947,136)〔631.33,90.67〕 的加号。

按钮编辑器在上，底排换成蓝框预览。框内第一排有 14 个功能按钮和两处空格。按钮中心纵坐标约 97〔64.67〕。下半空白。固定的加号仍在框外右侧。

| 控件 | x | y | 宽 | 高 |
|---|---:|---:|---:|---:|
| 蓝框外沿 | 73.33 | 51.33 | 525.33 | 52.67 |

本机图名为 program-monitor-b-layout0.png。尺寸 996 × 175〔664 × 116.67〕。

另见本机图 program-monitor-b-bef.png、program-monitor-b-narrow.png、program-monitor-b-button-open.png。

### PR-PROGRAM-MONITOR-302 清除入点拖入第一排

「pr:panel/program-monitor」

承接上一项，编辑器开着。从编辑器 (205,77)〔136.67,51.33〕 将清除入点拖到预览 (186,97)〔124,64.67〕，松开。

最左端搜索类似帧向左让出一个按钮位。清除入点放到它和添加标记之间。可见 15 个功能按钮，另有两处空格，没有双箭头。

本机图名为 program-monitor-b-layout1.png。尺寸 996 × 175〔664 × 116.67〕。

### PR-PROGRAM-MONITOR-303 清除出点拖入第一排

「pr:panel/program-monitor」

承接上一项，编辑器开着。从编辑器 (283,77)〔188.67,51.33〕 将清除出点拖到预览 (186,97)〔124,64.67〕，松开。

加号左侧出现双箭头。可见的第一项变成清除入点，第二项是清除出点。原来的搜索类似帧从预览消失。可见按钮总数没有增加，下排仍空。

本机图名为 program-monitor-b-layout2.png。尺寸 996 × 175〔664 × 116.67〕。

### PR-PROGRAM-MONITOR-304 转到下一个编辑点拖入第一排

「pr:panel/program-monitor」

承接上一项，编辑器开着。从编辑器 (517,77)〔344.67,51.33〕 将转到下一个编辑点拖到预览 (186,97)〔124,64.67〕，松开。

可见首项变成清除出点，其右是新拖入的按钮。双箭头还在。

本机图名为 program-monitor-b-layout3.png。尺寸 996 × 175〔664 × 116.67〕。

### PR-PROGRAM-MONITOR-305 转到上一个编辑点拖入第一排

「pr:panel/program-monitor」

承接上一项，编辑器开着。从编辑器 (595,77)〔396.67,51.33〕 将转到上一个编辑点拖到预览 (186,97)〔124,64.67〕，松开。

最左两项为转到下一个编辑点、转到上一个编辑点。两个清除按钮均已移出可见行。四次拖放都没有自动换到下排。

本机图名为 program-monitor-b-layout4.png。尺寸 996 × 175〔664 × 116.67〕。

### PR-PROGRAM-MONITOR-306 编辑器开着时点击其他面板

「pr:panel/program-monitor」、「pr:panel/timeline」

预览已溢出。点时间轴空白，屏幕 (1454,1460)〔969.33,973.33〕。再次激活编辑器后，点时间轴标尺，屏幕 (1490,1233)〔993.33,822〕。

两次主窗口均能取得前台，编辑器和预览都留在原位。时间轴时码及按钮变暗。点标尺前后，时间轴上部的 1945 × 210〔1296.67 × 140〕区域逐像素相同，播放头仍是 00:00:02:00。没有看到时间轴执行跳转。

本机图名为 program-monitor-b-stillopen.png。尺寸 996 × 503〔664 × 335.33〕。

另见本机图 program-monitor-b-outside.png、program-monitor-b-opentl.png、program-monitor-b-tlclick.png。

### PR-PROGRAM-MONITOR-307 双箭头内的顺序

「pr:panel/program-monitor」

重新激活编辑器，预览第一排溢出三项。点预览 (918,116)〔612,77.33〕。

弹出 261 × 121〔174 × 80.67〕的菜单。依次是搜索类似帧、清除入点、清除出点。后两项右侧带 Ctrl+Shift+I、Ctrl+Shift+O。按 Esc 只收起菜单。

本机图名为 program-monitor-b-chevron.png。尺寸 261 × 121〔174 × 80.67〕。

### PR-PROGRAM-MONITOR-308 取消时丢弃预览

「pr:panel/program-monitor」

弹出菜单已收起。点编辑器 (668,361)〔445.33,240.67〕 的取消。

编辑器和蓝框都消失。底排还原到测试前，双箭头消失。对比同宽时预览图 y 107 到 163〔71.33 到 108.67〕，逐像素一致。再将分隔线拖回原处。

本机图名为 program-monitor-b-after.png。尺寸 996 × 175〔664 × 116.67〕。

## 修剪监视器 / Trim Monitor

新项目，25 fps，序列长 1600 帧，只有一对从 0 开始的链接片段。V1、A1 已瞄准。工具为选择。以节目监视器左上为原点。正常宽度时该点在屏幕 (1448,118)〔965.33,78.67〕。时间轴左上为屏幕 (823,1120)〔548.67,746.67〕。下文点位先给 150% 实测物理像素，〔〕内为 100% 像素。表格为 100% 像素。

### PR-PROGRAM-MONITOR-601 从切点之前进入修剪

「pr:panel/program-monitor」、「pr:panel/timeline」、「pr:menu/sequence.trim-edit」、「pr:menu/sequence.add-edit」

时间轴上在第 800 帧按 Ctrl+K，V1、A1 都切开。把播放头移到第 797 帧，保持时间轴焦点，用英文输入按 Shift+T。

播放头跳到第 800 帧，节目监视器改成双画面。左侧显示切点前一帧 799，右侧为切点后的第一帧 800。大时码分别是 00:00:31:24 和 00:00:32:00。两个画面上下都有青线。时间轴切点两侧的 V1 和 A1 均有红线，时间轴仍是焦点。节目监视器下方的右侧读数从 00:01:04:00 变为 00:01:04:01，保存核对，两轨末端均仍为 1600。

本机图名为 program-monitor-b-trimstart.png。尺寸 1516 × 1002〔1010.67 × 668〕。

另见本机图 timeline-b-trimtarget.png、program-monitor-b-pretrim.png、timeline-b-trimstart.png。

### PR-PROGRAM-MONITOR-602 双画面的大小与五个按钮

「pr:panel/program-monitor」、「pr:panel/timeline」、「pr:menu/sequence.trim-edit」、「pr:menu/sequence.apply-default-transitions-to-selection」

面板宽 1516〔1010.67〕，高 1002〔668〕。测黑色画区、两侧图像与覆盖时码的可见边界。依次将鼠标停在五个控件中心。

左右画面紧贴，青线横跨双画面。时码白字墨高约 66〔44〕，测试画面为 #2F4562，时码底为 #1C293B。按钮灰底 #6A6A6A。按钮左右的累计帧差起始都显示 0。自左至右悬停为大幅向后修剪 Ctrl+Shift+←、向后修剪 Ctrl+←、应用默认过渡到选择项 Shift+D、向前修剪 Ctrl+→、大幅向前修剪 Ctrl+Shift+→。只读提示，未按这些组合键。

| 控件 | x | y | 宽 | 高 |
|---|---:|---:|---:|---:|
| 黑色画区 | 22.67 | 49.33 | 973.33 | 474.67 |
| 出点图像含边线 | 22.67 | 126 | 486.67 | 280 |
| 入点图像含边线 | 509.33 | 126 | 486.67 | 280 |
| 左时码底 | 90 | 332 | 352 | 71.33 |
| 右时码底 | 576.67 | 332 | 352 | 71.33 |
| −5 | 385.33 | 410 | 53.33 | 23.33 |
| −1 | 443.33 | 410 | 40 | 23.33 |
| 默认过渡图形 | 502.67 | 415.33 | 12 | 12 |
| +1 | 533.33 | 410 | 40 | 23.33 |
| +5 | 578.67 | 410 | 53.33 | 23.33 |

本机图名为 program-monitor-b-trim.png。尺寸 1516 × 1002〔1010.67 × 668〕。

另见本机图 program-monitor-b-tresume.png、timeline-b-trimresized.png。

### PR-PROGRAM-MONITOR-603 拉宽后

「pr:panel/program-monitor」、「pr:panel/timeline」、「pr:menu/sequence.trim-edit」

分隔线在屏幕 x 1448〔965.33〕。按住分隔线，屏幕 y 705〔470〕，向左拖 734〔489.33〕。

面板宽到 2250〔1500〕。双画面横向扩大，时码白字墨高约 99〔66〕。五个修剪按钮一起下移，大小基本不变。

| 控件 | x | y | 宽 | 高 |
|---|---:|---:|---:|---:|
| 双画面含边线 | 22.67 | 58 | 1463.33 | 417.33 |
| 左时码底 | 124 | 365.33 | 528.67 | 106.67 |
| 右时码底 | 855.33 | 365.33 | 528.67 | 106.67 |
| −5 | 630.67 | 479.33 | 53.33 | 23.33 |
| −1 | 688.67 | 479.33 | 40 | 23.33 |
| 默认过渡图形 | 748 | 484.67 | 12 | 12 |
| +1 | 778.67 | 479.33 | 40 | 23.33 |
| +5 | 824 | 479.33 | 53.33 | 23.33 |

本机图名为 program-monitor-b-trim-wide.png。尺寸 2250 × 1002〔1500 × 668〕。

### PR-PROGRAM-MONITOR-604 窄至单画面

「pr:panel/program-monitor」、「pr:panel/timeline」、「pr:menu/sequence.trim-edit」

面板宽 2250〔1500〕。把屏幕 x 714〔476〕的分隔线向右拖到 2800〔1866.67〕。

面板宽 164〔109.33〕。只见 799 和 00:00:31:24，右边画面没显示。中间是默认过渡图形，−1、+1 的圆角底板分别被两边截断。底排只见双箭头和加号。

本机图名为 program-monitor-b-trim-min.png。尺寸 164 × 1002〔109.33 × 668〕。

### PR-PROGRAM-MONITOR-605 停靠宽度下限

「pr:panel/program-monitor」、「pr:panel/timeline」、「pr:menu/sequence.trim-edit」

恢复宽 1516〔1010.67〕。再次拖左分隔线，从屏幕 x 1448〔965.33〕拖到 2947〔1964.67〕。

分隔线止于 2883〔1922〕，宽 81〔54〕。画区横向只剩约 25〔16.67〕，大时码、下方时码和修剪控件都被裁切。底部两枚导航圆柄相交。恢复正常宽度后仍在双侧修剪。

本机图名为 program-monitor-b-trim-edge.png。尺寸 81 × 1002〔54 × 668〕。

### PR-PROGRAM-MONITOR-606 向前修剪一帧

「pr:panel/program-monitor」、「pr:panel/timeline」、「pr:menu/sequence.trim-edit」

切点 800。左右显示 799、800，帧差均为 0。点 +1 (830,632)〔553.33,421.33〕。

V1 和 A1 切点同时到 801。左段为 [0,801)，右段为 [801,1600)，右段源入点也到 801。播放头为 801，左右显示 800、801，帧差都变为 +1。

本机图名为 program-monitor-b-tplus.png。尺寸 1516 × 1002〔1010.67 × 668〕。

另见本机图 timeline-b-tplus.png。

### PR-PROGRAM-MONITOR-607 向后修剪五帧

「pr:panel/program-monitor」、「pr:panel/timeline」、「pr:menu/sequence.trim-edit」

承接上项，切点 801。点 −5 (618,632)〔412,421.33〕。

两轨切点和播放头均变为 796。右段源入点 796。画面为 795、796。两侧累计差都显示 −4，仍以最初的 800 为基准。序列总帧数不变。

本机图名为 program-monitor-b-tminus.png。尺寸 1516 × 1002〔1010.67 × 668〕。

另见本机图 timeline-b-tminus.png。

### PR-PROGRAM-MONITOR-608 焦点在节目监视器时按 Esc

「pr:panel/program-monitor」、「pr:panel/timeline」、「pr:menu/sequence.trim-edit」

切点 796，按钮刚被点击。按 Esc，等待约 0.73 秒。

节目监视器仍有焦点，双画面和两个 −4 仍可见。时间轴上 V1、A1 两侧红线仍在。保存后切点和播放头还是 796。

本机图名为 program-monitor-b-tesc.png。尺寸 1516 × 1002〔1010.67 × 668〕。

另见本机图 timeline-b-tesc.png。

### PR-PROGRAM-MONITOR-609 点时间轴空白退出

「pr:panel/program-monitor」、「pr:panel/timeline」、「pr:menu/sequence.trim-edit」

仍处于修剪界面。点时间轴内的 (655,335)〔436.67,223.33〕，等约 0.63 秒。

时间轴重新获得焦点，节目监视器恢复单画面。双大时码、累计差和五个修剪按钮消失。切点仍在第 796 帧。

本机图名为 program-monitor-b-tclear.png。尺寸 1516 × 1002〔1010.67 × 668〕。

另见本机图 timeline-b-tclear.png。

### PR-PROGRAM-MONITOR-610 撤销 −5

「pr:panel/program-monitor」、「pr:panel/timeline」、「pr:menu/sequence.trim-edit」、「pr:menu/edit.undo」

已退出修剪模式，时间轴有焦点。打开编辑菜单，收起后按 Ctrl+Z。

菜单中只写撤消，撤消亮，重做灰。一次撤销使两轨切点由 796 恢复到 801。播放头留在 796。

本机图名为 timeline-b-undo5.png。尺寸 1945 × 938〔1296.67 × 625.33〕。

### PR-PROGRAM-MONITOR-611 撤销 +1

「pr:panel/program-monitor」、「pr:panel/timeline」、「pr:menu/sequence.trim-edit」、「pr:menu/edit.undo」、「pr:menu/edit.redo」

两轨切点在 801。再次打开编辑菜单，收起后再按 Ctrl+Z。

撤消和重做均亮。切点由 801 回到 800。播放头仍是 796。两次按钮单击各占一步。

本机图名为 timeline-b-undo1.png。尺寸 1945 × 938〔1296.67 × 625.33〕。

## 比较视图和多机位视图

新项目，25 fps，V1、A1 各为 [0,800)、[800,1600) 两段，使用同一份自制素材。播放头在 824。还未创建多机位源序列。坐标以节目监视器为原点，通常左上为屏幕 (1448,118)〔965.33,78.67〕。各按钮没有单列菜单编号，按所属视图记。下文点位先给 150% 实测物理像素，〔〕内为 100% 像素。表格为 100% 像素。

### PR-PROGRAM-MONITOR-701 打开比较视图

「pr:panel/program-monitor」、「pr:menu/view.display-mode.comparison-view」

正常宽度 1516〔1010.67〕，播放头停在第 824 帧。点底排比较视图 (1076,963)〔717.33,642〕。

左侧为参考帧 0，右侧当前帧 824，图像上方分别标参考、当前。参考位置显示 00:00:00:00，左下当前时间为 00:00:32:24。参考滑杆在左画面下，蓝色圆柄 #4096F3。默认并排，按钮底变亮。

| 控件 | x | y | 宽 | 高 |
|---|---:|---:|---:|---:|
| 参考标签 | 23.33 | 120 | 22.67 | 11.33 |
| 当前标签 | 973.33 | 120 | 21.33 | 11.33 |
| 参考画面 | 22.67 | 147.33 | 486.67 | 274 |
| 当前画面 | 509.33 | 147.33 | 486.67 | 274 |
| 参考圆柄 | 24.67 | 426.67 | 12 | 12.67 |
| 转到上一个编辑点 | 191.33 | 446.67 | 14.67 | 13.33 |
| 参考位置 | 226 | 450.67 | 56.67 | 8 |
| 转到下一个编辑点 | 309.33 | 446.67 | 14.67 | 13.33 |
| 镜头或帧比较 | 134.67 | 538 | 13.33 | 14.67 |
| 并排底板 | 449.33 | 534 | 24 | 24 |
| 垂直拆分 | 486.67 | 540 | 14 | 11.33 |
| 水平拆分 | 518.67 | 540 | 14 | 11.33 |
| 换边 | 840.67 | 541.33 | 12 | 8.67 |

本机图名为 program-monitor-b-compare.png。尺寸 1516 × 1002〔1010.67 × 668〕。

另见本机图 program-monitor-b-compareoff.png、program-monitor-b-compareback.png。

### PR-PROGRAM-MONITOR-702 加宽后的参考滑杆

「pr:panel/program-monitor」、「pr:menu/view.display-mode.comparison-view」

并排。屏幕 y 705〔470〕，将左分隔线从 x 1448〔965.33〕拖到 714〔476〕。

宽 2250〔1500〕。左、右各宽 1032〔688〕，高 580〔386.67〕。参考标签和圆柄向左对齐到画面边缘，参考位置在左图下方。

| 控件 | x | y | 宽 | 高 |
|---|---:|---:|---:|---:|
| 双图可见区 | 66 | 91.33 | 1376 | 386.67 |
| 参考标签 | 66 | 64 | 23.33 | 11.33 |
| 当前标签 | 1419.33 | 64 | 22 | 11.33 |
| 参考位置 | 370 | 508 | 56.67 | 8 |

本机图名为 program-monitor-b-compare-wide.png。尺寸 2250 × 1002〔1500 × 668〕。

### PR-PROGRAM-MONITOR-703 窄至只显示参考

「pr:panel/program-monitor」、「pr:menu/view.display-mode.comparison-view」

承接上一项。把分隔线拖到屏幕 x 2800〔1866.67〕。

宽 164〔109.33〕。图像仅见 0，参考、当前两个标签都留着。参考位置从左边截断。底排只见双箭头与加号。

| 控件 | x | y | 宽 | 高 |
|---|---:|---:|---:|---:|
| 参考图 | 22.67 | 265.33 | 72 | 38.67 |

本机图名为 program-monitor-b-compare-min.png。尺寸 164 × 1002〔109.33 × 668〕。

### PR-PROGRAM-MONITOR-704 最窄时的标签

「pr:panel/program-monitor」、「pr:menu/view.display-mode.comparison-view」

恢复原宽，关掉比较再打开。拖分隔线到屏幕 x 2947〔1964.67〕。

宽度下限为 81〔54〕。参考与当前标签重叠。参考位置、下方时码和双箭头均被截。拉回正常宽度后两帧又并排可见。

本机图名为 program-monitor-b-compare-edge.png。尺寸 81 × 1002〔54 × 668〕。

另见本机图 program-monitor-b-compareend.png。

### PR-PROGRAM-MONITOR-705 参考帧跳到下一切点

「pr:panel/program-monitor」、「pr:menu/view.display-mode.comparison-view」

参考 0，当前 824。点参考位置右侧 (475,681)〔316.67,454〕。

左侧显示第 800 帧，参考位置为 00:00:32:00。当前帧仍是 824。

本机图名为 program-monitor-b-comparenext.png。尺寸 1516 × 1002〔1010.67 × 668〕。

### PR-PROGRAM-MONITOR-706 参考帧跳到上一切点

「pr:panel/program-monitor」、「pr:menu/view.display-mode.comparison-view」

参考 800。点参考位置左侧 (297,681)〔198,454〕。

左侧回到 0，当前帧仍为 824。

本机图名为 program-monitor-b-compareprev.png。尺寸 1516 × 1002〔1010.67 × 668〕。

### PR-PROGRAM-MONITOR-707 拖参考滑杆

「pr:panel/program-monitor」、「pr:menu/view.display-mode.comparison-view」

参考 0。将圆柄从 (46,649)〔30.67,432.67〕 水平右拖到 (223,649)〔148.67,432.67〕，松开后约 0.6 秒读图。

圆柄已向右移。左图和参考位置仍显示 0，未看到它们跟随圆柄更新。

本机图名为 program-monitor-b-comparedrag.png。尺寸 1516 × 1002〔1010.67 × 668〕。

### PR-PROGRAM-MONITOR-708 垂直拆分

「pr:panel/program-monitor」、「pr:menu/view.display-mode.comparison-view」

当前并排。点 (741,819)〔494,546〕。

单画框左半显示参考，右半显示当前。两个帧号沿中间竖线被切开。参考控制移到画框左下。

| 控件 | x | y | 宽 | 高 |
|---|---:|---:|---:|---:|
| 拆分画框 | 164.67 | 91.33 | 688 | 386.67 |
| 参考位置 | 296.67 | 508 | 57.33 | 8 |

本机图名为 program-monitor-b-comparevertical.png。尺寸 1516 × 1002〔1010.67 × 668〕。

### PR-PROGRAM-MONITOR-709 换边

「pr:panel/program-monitor」、「pr:menu/view.display-mode.comparison-view」

垂直拆分。点 (1270,819)〔846.67,546〕。

当前在左，参考在右。参考时间读数水平右移 516〔344〕。

本机图名为 program-monitor-b-comparereverse.png。尺寸 1516 × 1002〔1010.67 × 668〕。

### PR-PROGRAM-MONITOR-710 水平拆分

「pr:panel/program-monitor」、「pr:menu/view.display-mode.comparison-view」

已换边。点 (788,819)〔525.33,546〕。

上侧为当前，下侧为参考。参考滑杆在画面右下，标签在左下。

本机图名为 program-monitor-b-comparehorizontal.png。尺寸 1516 × 1002〔1010.67 × 668〕。

### PR-PROGRAM-MONITOR-711 上下交换

「pr:panel/program-monitor」、「pr:menu/view.display-mode.comparison-view」

水平拆分。再点换边 (1270,819)〔846.67,546〕。

参考变到上侧，滑杆与参考位置移到画面右上。下方变为当前。

| 控件 | x | y | 宽 | 高 |
|---|---:|---:|---:|---:|
| 参考位置 | 640.67 | 52 | 57.33 | 8 |

本机图名为 program-monitor-b-compareunreverse.png。尺寸 1516 × 1002〔1010.67 × 668〕。

### PR-PROGRAM-MONITOR-712 回到并排

「pr:panel/program-monitor」、「pr:menu/view.display-mode.comparison-view」

参考在上。点 (692,819)〔461.33,546〕。

参考回左，当前回右，恢复两个完整的画面。

本机图名为 program-monitor-b-compareside.png。尺寸 1516 × 1002〔1010.67 × 668〕。

### PR-PROGRAM-MONITOR-713 镜头或帧比较

「pr:panel/program-monitor」、「pr:menu/view.display-mode.comparison-view」

并排。点 (212,819)〔141.33,546〕，约 0.56 秒后读图。

标题切成之前、之后。左侧为黑，右侧显示 824。参考滑杆、时码及两侧跳转按钮都不见了。未核实左侧在延时后是否出现画面。

本机图名为 program-monitor-b-compareframe.png。尺寸 1516 × 1002〔1010.67 × 668〕。

### PR-PROGRAM-MONITOR-714 回到镜头比较

「pr:panel/program-monitor」、「pr:menu/view.display-mode.comparison-view」

标题为之前和之后。再点 (212,819)〔141.33,546〕。

标题恢复参考和当前，左图 0，右图 824。滑杆回最左。按底排比较视图退出，保存后播放头仍为 824。

本机图名为 program-monitor-b-comparereturn.png。尺寸 1516 × 1002〔1010.67 × 668〕。

另见本机图 program-monitor-b-compareclosed.png。

### PR-PROGRAM-MONITOR-721 普通序列打开多机位

「pr:panel/program-monitor」、「pr:menu/view.display-mode.multi-camera」

比较视图已关。节目监视器有焦点。英文输入，按 Shift+0。

左右两个画面都显示第 824 帧。左侧适合下拉位置变成第 1 页，左右翻页箭头为灰色。下方完整、扳手、持续时间、传送控件都还在。

| 控件 | x | y | 宽 | 高 |
|---|---:|---:|---:|---:|
| 并排画面 | 22.67 | 147.33 | 973.33 | 274 |

本机图名为 program-monitor-b-multicam.png。尺寸 1516 × 1002〔1010.67 × 668〕。

### PR-PROGRAM-MONITOR-722 拉宽多机位

「pr:panel/program-monitor」、「pr:menu/view.display-mode.multi-camera」

双图均为 824。同 702，分隔线移到屏幕 x 714〔476〕。

画面放大，左右仍显示 824。第 1 页和下方时码留在原处。

| 控件 | x | y | 宽 | 高 |
|---|---:|---:|---:|---:|
| 并排画面 | 22.67 | 79.33 | 1463.33 | 410.67 |

本机图名为 program-monitor-b-multicam-wide.png。尺寸 2250 × 1002〔1500 × 668〕。

### PR-PROGRAM-MONITOR-723 窄窗多机位

「pr:panel/program-monitor」、「pr:menu/view.display-mode.multi-camera」

维持多机位。同 703，把分隔线移到屏幕 x 2800〔1866.67〕。

宽 164〔109.33〕，只见一幅编号 824 的图像，翻页控制消失，底排只见双箭头和加号。

本机图名为 program-monitor-b-multicam-min.png。尺寸 164 × 1002〔109.33 × 668〕。

### PR-PROGRAM-MONITOR-724 最窄及退出

「pr:panel/program-monitor」、「pr:menu/view.display-mode.multi-camera」

从窄窗回到原宽。同 704 拖至下限。再恢复原宽并让节目监视器获得焦点，按 Shift+0。

最窄为 81〔54〕，画面只剩一截，编号看不清。恢复后再按键，回到普通单画面，标尺与适合控件重新出现。

本机图名为 program-monitor-b-multicam-edge.png。尺寸 81 × 1002〔54 × 668〕。

另见本机图 program-monitor-b-multicam-off.png。
