# 音频仪表 / Audio Meters

Premiere 26.0.2.2 · Windows 11 x64 · 简体中文 · 2026-12-27。外观 5 项，输出、低电平渐变与停播 8 项，无标签上沿 3 项。高于 −30 dBFS 未量，等能静音。其他仪表模式与交互待测。共 16 项。

101 至 105 覆盖 「pr:panel/audio-meters」、「pr:menu/window.audio-meters」。详见 [audio-meters.json](audio-meters.json)。

## 面板布局

无标签和面板菜单按钮。右键菜单勾选颜色渐变、单独位置、60 dB 范围和动态峰值。面板 #1D1D1D，声道底 #000000，静止时下沿有 #FFFF00 细线。刻度数字墨高 8，每 3 dB 间距约 27.33。

屏幕 3840 × 2160，系统缩放 150%。表中坐标和尺寸为物理像素除以 1.5，原点在各图左上角。窄窗表量的是可见边界。字号用字形的可见高度记录，没看清软件内部字号。

## 复测

| 编号 | 初态及操作 | 结果 | 宽 × 高（100%） | 本机图名 |
|---|---|---|---|---|
| PR-AUDIO-METERS-101 | 立体声序列停播，仪表停靠在时间轴右侧。量取停靠区，含两侧黑边。 | 双声道并排。0 在顶部，向下依次到 −57，最低处标 dB。各声道下方有一个 S。 | 130.67 × 625.33 | audio-meters.png |
| PR-AUDIO-METERS-102 | 仪表停靠。在声道内右击。屏幕坐标 (2825, 1610)，折算为 (1883.33, 1073.33)。 | 由上至下见右键菜单。灰、勾表示不可用、选中。 | 161.33 × 352.67 | audio-meters-menu.png |
| PR-AUDIO-METERS-103 | 在停靠状态下，向左拖左边界 1448 物理像素（965.33），以实际停下的位置计宽。 | 改成双声道上下排。S 移到左边。刻度在下方，向右递增，0 在最右。 | 1022.67 × 625.33 | audio-meters-wide.png |
| PR-AUDIO-METERS-104 | 从宽状态开始。拖分隔线使面板宽度为 320。 | 仍为双列，沿右侧标 dB。两个 S 的中心距约 133。 | 320 × 625.33 | audio-meters-narrow.png |
| PR-AUDIO-METERS-105 | 从 320 宽开始。向右拖左边界 676 物理像素（450.67），松开。 | 停在宽 54，刻度和单位消失，细长的两列仍各有一个 S。 | 54 × 625.33 | audio-meters-min.png |

## 窄窗控件

| 控件或区域 | x | y | 宽 | 高 |
|---|---:|---:|---:|---:|
| 左侧峰值格 | 16 | 29.33 | 131.33 | 8 |
| 右侧峰值格 | 148.67 | 29.33 | 132 | 8 |
| 左声道 | 16 | 38.67 | 131.33 | 550 |
| 右声道 | 148.67 | 38.67 | 132 | 550 |
| 0 与刻度 | 281.33 | 36.67 | 14 | 8 |
| −57 与刻度 | 281.33 | 557.33 | 24 | 8 |
| 底线 | 16 | 587.33 | 264.67 | 1.33 |
| dB | 289.33 | 580 | 10.67 | 8 |
| 左 S | 79.33 | 599.33 | 4.67 | 7.33 |
| 右 S | 212 | 599.33 | 5.33 | 7.33 |

## 右键菜单

菜单外框在 150% 下为 242 × 529，折算为 161.33 × 352.67。从左上角起，首项文字位于 (37.33, 8)，墨高 11.33。第 3、6、12 项后有分隔线。线宽 144，高 0.67。底色 #F9F9F9，普通文字 #000000。灰字 #9F9F9F。横线 #D7D7D7。

JSON 的 sample.ink100 按菜单顺序列出顶层各项的文字范围。左侧标记、快捷键、右箭头如有，分别按菜单项编号列在 leftMarkInk100、shortcutInk100、arrowInk100，编号从 1 开始。separator100 记录分隔线。各框均为 100% 下的 x、y、宽、高。

1. 重置指示器
2. 显示峰谷
3. 显示颜色渐变（勾）
4. 单独位置（勾）
5. 监听单声道（灰）
6. 监听立体声对（灰）
7. 120 dB 范围
8. 96 dB 范围
9. 72 dB 范围
10. 60 dB 范围（勾）
11. 48 dB 范围
12. 24 dB 范围
13. 动态峰值（勾）
14. 静态峰值

## 量尺与颜色

JSON 的 sample 按行列出文字和控件的可见范围。相邻笔画可能合在一起，不能从中推断点击区域。色值取自界面显示。四个尺寸都在停靠状态量取，含黑边。此处最小指横向拖分隔线能达到的最窄值。

## 低电平渐变与停播回落

自制 48 kHz、24 位双声道同相测试音。1 kHz 正弦从 −68 dBFS 渐入。每 2 秒进入下一档，档间按分贝连续上升 0.8 秒，每档保持约 1.2 秒。最后一档峰值 −30.01 dBFS，此后静音。用源监视器播放。仪表左上位于屏幕 (2768,1120)〔1845.33,746.67〕，保持 60 dB 范围、颜色渐变和动态峰值。每条读左 x 50〔33.33〕和右 x 106〔70.67〕的竖列。下文点位先给 150% 实测物理像素，〔〕内为 100% 像素。表格为 100% 像素。

左列主体 x 24 到 78〔16 到 52〕，右列主体 x 80 到 135〔53.33 到 90〕，中隔 x 79〔52.67〕。读数取峰值黄线下第一行纯绿色条，避开抗锯齿。条内同一高度的颜色随高度渐变。接近底部时没有足够的绿条可读。按监视器时码对齐各档。播放和屏幕采集同开时，播放头和墙钟不同步。

| 编号末三位 | 试音峰值 | 源秒数与帧 | 纯黄线 y（100%） | 绿条首行 y（100%） | 首行颜色 |
|---|---:|---:|---:|---:|---|
| 107 | −60 dBFS | 01:02 | 587.33 | 无 | 没看清 |
| 108 | −54 dBFS | 03:03 | 532.67 | 533.33 | #379A46 |
| 109 | −48 dBFS | 05:03 | 477.33 | 478.67 | #37A746 |
| 110 | −42 dBFS | 07:01 | 423.33 | 424.67 | #37B546 |
| 111 | −36 dBFS | 09:01 | 368.67 | 369.33 | #37C346 |
| 112 | −30.01 dBFS | 11:02 | 313.33 | 314.67 | #37D046 |

### PR-AUDIO-METERS-106 测试前的范围检查

「pr:panel/audio-meters」、「pr:menu/edit.preferences.audio-hardware」

源监视器未播放。在首选项的音频硬件页展开默认输出，查看是否有无输出或无设备一项。按 Esc 收起，退出首选项。

当前设备类型的列表仅有系统默认与设备选项。未改输出设备与系统音量。只用已核对峰值不高于 −30 dBFS 的自制信号。静止时左右仅下沿有黄线。

本机图名为 audio-meters-b-low-idle.png。尺寸 196 × 938〔130.67 × 625.33〕。

另见本机图 preferences-b-audio.png。

### PR-AUDIO-METERS-107 峰值 −60 dBFS

「pr:panel/audio-meters」、「pr:panel/source-monitor」

源监视器从 0 连续播放同一条测试音。在 00:00:01:02 取仪表图，读这一档的峰线和绿色条。

左右一致。纯黄峰线 #FFFF00 在 y 881〔587.33〕。本档看不到独立的绿条，不能从黄线推出 −60 dBFS 的绿色值。

本机图名为 audio-meters-b-step60.png。尺寸 196 × 938〔130.67 × 625.33〕。

另见本机图 source-monitor-b-step60.png。

### PR-AUDIO-METERS-108 峰值 −54 dBFS

「pr:panel/audio-meters」、「pr:panel/source-monitor」

源监视器从 0 连续播放同一条测试音。在 00:00:03:03 取仪表图，读这一档的峰线和绿色条。

左右一致。纯黄峰线 #FFFF00 在 y 799〔532.67〕。其下首行纯色条 y 800〔533.33〕为 #379A46，底部 y 881〔587.33〕为 #378C46。

本机图名为 audio-meters-b-step54.png。尺寸 196 × 938〔130.67 × 625.33〕。

另见本机图 source-monitor-b-step54.png。

### PR-AUDIO-METERS-109 峰值 −48 dBFS

「pr:panel/audio-meters」、「pr:panel/source-monitor」

源监视器从 0 连续播放同一条测试音。在 00:00:05:03 取仪表图，读这一档的峰线和绿色条。

左右一致。纯黄峰线 #FFFF00 在 y 716〔477.33〕。其下首行纯色条 y 718〔478.67〕为 #37A746，底部 y 881〔587.33〕为 #378C46。

本机图名为 audio-meters-b-step48.png。尺寸 196 × 938〔130.67 × 625.33〕。

另见本机图 source-monitor-b-step48.png。

### PR-AUDIO-METERS-110 峰值 −42 dBFS

「pr:panel/audio-meters」、「pr:panel/source-monitor」

源监视器从 0 连续播放同一条测试音。在 00:00:07:01 取仪表图，读这一档的峰线和绿色条。

左右一致。纯黄峰线 #FFFF00 在 y 635〔423.33〕。其下首行纯色条 y 637〔424.67〕为 #37B546，底部 y 881〔587.33〕为 #378C46。

本机图名为 audio-meters-b-step42.png。尺寸 196 × 938〔130.67 × 625.33〕。

另见本机图 source-monitor-b-step42.png。

### PR-AUDIO-METERS-111 峰值 −36 dBFS

「pr:panel/audio-meters」、「pr:panel/source-monitor」

源监视器从 0 连续播放同一条测试音。在 00:00:09:01 取仪表图，读这一档的峰线和绿色条。

左右一致。纯黄峰线 #FFFF00 在 y 553〔368.67〕。其下首行纯色条 y 554〔369.33〕为 #37C346，底部 y 881〔587.33〕为 #378C46。

本机图名为 audio-meters-b-step36.png。尺寸 196 × 938〔130.67 × 625.33〕。

另见本机图 source-monitor-b-step36.png。

### PR-AUDIO-METERS-112 峰值 −30.01 dBFS

「pr:panel/audio-meters」、「pr:panel/source-monitor」

源监视器从 0 连续播放同一条测试音。在 00:00:11:02 取仪表图，读这一档的峰线和绿色条。

左右一致。纯黄峰线 #FFFF00 在 y 470〔313.33〕。其下首行纯色条 y 472〔314.67〕为 #37D046，底部 y 881〔587.33〕为 #378C46。

本机图名为 audio-meters-b-step30.png。尺寸 196 × 938〔130.67 × 625.33〕。

另见本机图 source-monitor-b-step30.png。

### PR-AUDIO-METERS-113 播放中按空格停止

「pr:panel/audio-meters」、「pr:panel/source-monitor」

最后一档仍有信号。按键前绿条顶部约在 y 472〔314.67〕，黄线 y 470〔313.33〕。在源监视器按空格停播。以发出按键前的时刻为零，记录后续每次采集开始和结束时间。

停在 00:00:11:13。首张停播图采于 37.42 至 48.31 ms，已经只剩 y 881、882〔587.33、588〕的底线。共 71 次采样，直到约 1.51 秒都没有再次抬起。只能确定本次不迟于 48.31 ms 到底。没看清中间过程，无法给出每秒多少分贝。这个结果只对应按空格停止，播放信号自行变小另测。

本机图名为 audio-meters-b-stepstop0.png。尺寸 196 × 938〔130.67 × 625.33〕。

另见本机图 audio-meters-b-steppre.png、source-monitor-b-stepend.png、audio-meters-b-stepstop1.png、audio-meters-b-stepstop2.png、audio-meters-b-stepstop3.png、audio-meters-b-stepstop4.png、audio-meters-b-stepstop5.png、audio-meters-b-stepstop6.png、audio-meters-b-stepstop7.png、audio-meters-b-stepstop8.png、audio-meters-b-stepstop9.png、audio-meters-b-stepstop10.png、audio-meters-b-stepstop11.png、audio-meters-b-stepstop12.png、audio-meters-b-stepstop13.png、audio-meters-b-stepstop14.png、audio-meters-b-stepstop16.png、audio-meters-b-stepstop20.png、audio-meters-b-stepstop24.png、audio-meters-b-stepstop28.png、audio-meters-b-stepstop32.png、audio-meters-b-stepstop36.png、audio-meters-b-stepstop40.png、audio-meters-b-stepstop44.png、audio-meters-b-stepstop48.png、audio-meters-b-stepstop52.png、audio-meters-b-stepstop56.png、audio-meters-b-stepstop60.png、audio-meters-b-stepstop64.png、audio-meters-b-stepstop68.png。

## 无标签时的上沿

视频序列已打开。音频仪表独立停靠在下半部，没有标签。面板外沿左上在屏幕 (2768,1120)〔1845.33,746.67〕。以该点为原点。下文点位先给 150% 实测物理像素，〔〕内为 100% 像素。表格为 100% 像素。

### PR-AUDIO-METERS-114 顶部静止和悬停

「pr:panel/audio-meters」

宽 196〔130.67〕。焦点在别处。先移走指针。沿中线 x 98〔65.33〕从 y 2〔1.33〕往下移。在 7、15、22〔4.67、10、14.67〕各停约 0.8 秒。

顶端有 3〔2〕厚黑边 #000000。内部先是 39〔26〕高的整块 #1D1D1D，直到黑色声道框。没有看到单独的横条、圆点或凸起把手。三张悬停图和初始图逐像素一致。y 2〔1.33〕为上下调尺寸指针，y 4〔2.67〕已恢复普通箭头。

| 控件 | x | y | 宽 | 高 |
|---|---:|---:|---:|---:|
| 黑色上沿 | 0 | 0 | 130.67 | 2 |
| 顶部空白 | 2 | 2 | 126.67 | 26 |

本机图名为 audio-meters-b-top-idle.png。尺寸 196 × 110〔130.67 × 73.33〕。

另见本机图 audio-meters-b-top-y7.png、audio-meters-b-top-y15.png、audio-meters-b-top-y22.png、audio-meters-b-top-y32.png、audio-meters-b-hover-strip.png。

### PR-AUDIO-METERS-115 有焦点时的上沿

「pr:panel/audio-meters」

独立停靠，无标签。点顶部空白 (98,15)〔65.33,10〕 后移走指针，再停回原处约半秒。

焦点框顶部是 #4096F3，厚 1〔0.67〕。该蓝线沿两边继续向下，没有额外的把手。悬停前后截图一致。

| 控件 | x | y | 宽 | 高 |
|---|---:|---:|---:|---:|
| 焦点蓝线 | 2 | 2 | 126.67 | 0.67 |

本机图名为 audio-meters-b-focus.png。尺寸 196 × 134〔130.67 × 89.33〕。

另见本机图 audio-meters-b-focusover.png。

### PR-AUDIO-METERS-116 按住顶部空白下拖

「pr:panel/audio-meters」

面板已经有焦点。在 (98,15)〔65.33,10〕 按住左键约 0.37 秒，下拖至 (98,50)〔65.33,33.33〕。先按 Esc 再松鼠标。

按住时截图与仅有焦点时一致。拖动途中没有看到独立把手、浮窗或者停靠预览。松手后面板仍在原位。此处未试拖出面板。

本机图名为 audio-meters-b-topdown.png。尺寸 196 × 134〔130.67 × 89.33〕。

另见本机图 audio-meters-b-grab.png、audio-meters-b-release.png。
