# 时间轴 / Timelines

Premiere 26.0.2.2 · Windows 11 x64 · 简体中文 · 2026-12-27。共 178 项。已测外观、按键、轨道头、片段、字幕、菜单、图形、标记、时码、过渡、音量插值、目标轨、锁定、输出、启用、链接、编组和间隙。轻移及更多拖动组合待测。

101 至 105 覆盖 「pr:panel/timeline」、「pr:menu/window.timelines」。详见 [timeline.json](timeline.json)。

## 面板布局

左列是时码、六个工具入口和轨道头。右列从上到下为标尺、视频、音频、混合轨和水平导航条。灰色 #303030 的音视频分隔带高约 5.33。轨道中心距约 41。时间码墨高约 10，轨号约 8。启用的源修补和目标轨为蓝色。

屏幕 3840 × 2160，系统缩放 150%。表中坐标和尺寸为物理像素除以 1.5，原点在各图左上角。窄窗表量的是可见边界。字号用字形的可见高度记录，没看清软件内部字号。

## 复测

| 编号 | 初态及操作 | 结果 | 宽 × 高（100%） | 本机图名 |
|---|---|---|---|---|
| PR-TIMELINE-101 | 自制序列，三视频轨、三音频轨及混合轨。源监视器中有一条链接音视频。激活停靠面板，读取面板组外沿。 | V1/A1 源修补和目标都亮。轨道头有锁、目标、同步锁定。视频再有眼睛，音频再有静音、独奏、录音。音视频分隔带 y=340。 | 1296.67 × 625.33 | timeline.png |
| PR-TIMELINE-102 | 面板停靠，标签可见。单击标签右侧的面板菜单，按从上到下的顺序读取。 | 灰表示不可用，勾表示已选。〔〕内列出子项。 | 209.33 × 577.33 | timeline-menu.png |
| PR-TIMELINE-103 | 在面板菜单中选浮动面板。调宽浮窗，量取标题栏以下的客户区。 | 左列宽度保持约 206，视频向上排，音频向下排。右侧两段竖缩放条各有两个圆柄。底部导航条 y=852。 | 1521.33 × 878.67 | timeline-wide.png |
| PR-TIMELINE-104 | 浮动面板。把客户区收至 320 × 540。 | 左列保持原宽，片段名变为省略号，时间尺刻度被截断。工具栏六项仍在，视频和音频上下分隔带 y=305.33。 | 320 × 540 | timeline-narrow.png |
| PR-TIMELINE-105 | 从窄窗开始。拖右下角越过左上角，松开。量外框。 | 外框只容下标题栏和关闭按钮。看不到面板正文。 | 39.33 × 37.33 | timeline-min.png |

## 窄窗控件

| 控件或区域 | x | y | 宽 | 高 |
|---|---:|---:|---:|---:|
| 序列名 | 48.67 | 18 | 35.33 | 8 |
| 菜单 | 94.67 | 18.67 | 7.33 | 7.33 |
| 当前时码 | 19.33 | 51.33 | 76 | 10 |
| 序列嵌套开关 | 14 | 69.33 | 24 | 24 |
| 吸附 | 46 | 69.33 | 24 | 24 |
| 链接选择 | 78 | 69.33 | 24 | 24 |
| 标记 | 118.67 | 78 | 6.67 | 8.67 |
| 显示设置 | 147.33 | 74.67 | 14 | 14.67 |
| 字幕 | 178 | 77.33 | 16 | 9.33 |
| 源 V1 | 14 | 265.33 | 24 | 40 |
| 目标 V1 | 62 | 265.33 | 24 | 40 |
| 源 A1 | 14 | 310.67 | 24 | 39.33 |
| 目标 A1 | 62 | 310.67 | 24 | 39.33 |
| 视频竖向条 | 290.67 | 105.33 | 12.67 | 196.67 |
| 音频竖向条 | 290.67 | 310 | 12.67 | 200 |
| 底部导航条 | 12.67 | 514 | 283.33 | 13.33 |

## 面板菜单

菜单外框在 150% 下为 314 × 866，折算为 209.33 × 577.33。从左上角起，首项文字位于 (37.33, 8)，墨高 11.33。第 5、12、15、19、22 项后有分隔线。线宽 192，高 0.67。底色 #F9F9F9，普通文字 #000000。灰字 #9F9F9F。横线 #D7D7D7。

JSON 的 sample.ink100 按菜单顺序列出顶层各项的文字范围。左侧标记、快捷键、右箭头如有，分别按菜单项编号列在 leftMarkInk100、shortcutInk100、arrowInk100，编号从 1 开始。separator100 记录分隔线。各框均为 100% 下的 x、y、宽、高。

1. 关闭面板
2. 浮动面板
3. 关闭组中的其他面板（灰）
4. 关闭其他时间轴面板（灰）
5. 面板组设置〔关闭面板组、取消面板组停靠、最大化面板组、堆叠的面板组、堆栈中的单独面板（灰）、小选项卡（勾）〕
6. 工作区域栏
7. 显示音频时间单位
8. 音频波形使用标签颜色（勾）
9. 调整的音频波形（勾）
10. 对数波形缩放（勾）
11. 时间标尺数字（勾）
12. 开始时间...
13. 视频头和视频尾缩览图
14. 视频头缩览图（勾）
15. 连续视频缩览图
16. 从序列创建预设...
17. 在项目中显示序列
18. 链接媒体...（灰）
19. 设为脱机...
20. 多机位音频跟随视频
21. 从上至下的多机位选择
22. 多机位跟随嵌套设置
23. 标签〔Violet、Iris、Caribbean、Lavender、Cerulean、Forest（勾）、Rose、Mango、Purple、Blue、Teal、Magenta、Tan、Green、Brown、Yellow〕

## 量尺与颜色

JSON 的 sample 按行列出文字和控件的可见范围。相邻笔画可能合在一起，不能从中推断点击区域。色值取自界面显示。停靠图包含标签栏，浮窗图从系统标题栏下缘起算，最小图含系统边框。

## 剪辑复测

25 fps。V1 和 A1 放一对 1600 帧链接视音频。在 395、793 帧用 Ctrl+K 切成甲 [0,395)、乙 [395,793)、丙 [793,1600)。区间含起点、不含终点。选择工具、吸附、链接选择项开启。此时约 11.5 物理像素/秒（7.67）。时间轴外沿在屏幕 (823,1120) 至 (2768,2058)，折算后 (548.67,746.67) 至 (1845.33,1372)。以下按键、拖动在实机执行。片段边界、源入点与链接关系由保存的自制项目复核。

本节先列屏幕物理像素，括号中给出 100% 换算值。每个分支做完单独撤销，回到相同初态再试。

### PR-TIMELINE-001 选择工具靠近编辑点

「pr:panel/timeline」、「pr:tool/selection」、「pr:menu/edit.undo」、「pr:menu/sequence.add-edit」、「pr:menu/sequence.linked-selection」

播放头移开。V1 名称行 y=1581（1054）。底图暗缝在 x=1313（875.33）。

从 x=1287 扫到 1341（858 至 894），逐物理像素移动。再按住 Ctrl 扫过同一接缝。两侧分别单击，Ctrl 在中间单击。另测普通左拖和 Ctrl 右拖。

普通指针在 x=1302–1315（868–876.67）变成红色出点修剪，x=1316–1333（877.33–888.67）变成红色入点修剪。两段分别含 14 和 18 个物理像素（9.33 和 12）。更外侧仍是选择。不能按暗缝正中平分。此阈值只在上述缩放和高度测过。

按住 Ctrl，x=1302–1309（868–872.67）是黄色波纹出点，1310–1321（873.33–880.67）是红色双向滚动，1322–1333（881.33–888.67）是黄色波纹入点。单击普通区只亮相应一侧的红边，Ctrl 单击中央双边亮红。链接的 A1 与 V1 同步显示。

从 x=1309 拖到 1273（872.67 到 848.67），甲的终点变 317，乙仍从 395 开始。按住 Ctrl 从 1314 拖到 1350（876 到 900），双方切点一起移至 473，乙的源入点也变为 473。两次各拖 36 物理像素（24），松手后红边消失。各一次 Ctrl+Z 恢复。编辑菜单只显示撤消和快捷键，没显示动作名。

本机图名为 timeline-pointer.png、timeline-left.png、timeline-right.png、timeline-ctrl.png、timeline-trimmed.png、timeline-rolled.png。

### PR-TIMELINE-002 跨轨、插入和复制

「pr:panel/timeline」、「pr:tool/selection」、「pr:menu/edit.undo」、「pr:menu/sequence.snap-in-timeline」、「pr:menu/sequence.linked-selection」

在三段之上放一条独立 V2 [328,1135)，源入点 793。用 (971,1532)〔647.33,1021.33〕切换 V2 同步锁定。每种拖法分别在开、关下做一次。

把乙从 (1390,1583) 竖直拖到 y=1461〔926.67,1055.33 到 974〕。另两次从甲 (1200,1583)〔800,1055.33〕水平拖至 x=1465（976.67），分别在拖动中按下 Ctrl 或 Alt，再拖至 1564（1042.67），先松鼠标后松键。总位移 364（242.67）。

竖拖 122（81.33）后，乙视频到 V3，仍占 [395,793)。音频留在 A1，与 V3 的乙仍链接。V2 在两种状态下都不动。

Ctrl 插入吸到 793。V1/A1 原处留空，乙仍在 [395,793)，甲到 [793,1188)，丙到 [1188,1995)。开同步锁时，V2 切成 [328,793) 与 [1188,1530)，源入点分别为 793、1258。关时 V2 完整不动。

Alt 复制也落到 793。原甲仍有白色选框。副本的 V1/A1 单独链接，占 [793,1188)。丙只剩 [1188,1600)，源入点 1188。V2 在两种状态都不变。六种变化各一次 Ctrl+Z 回到原轨道和时段。

本机图名为 timeline-syncon.png、timeline-syncoff.png、timeline-trackon.png、timeline-trackoff.png、timeline-inserton.png、timeline-insertoff.png、timeline-duplicateon.png、timeline-duplicateoff.png。

### PR-TIMELINE-003 波纹删除遇到上层完整覆盖

「pr:panel/timeline」、「pr:tool/selection」、「pr:menu/edit.undo」、「pr:menu/edit.ripple-delete」

同上。V2 从乙之前一直覆盖到乙之后。选中乙及链接音频，点击位置 (1400,1584)〔933.33,1056〕。

V2 开同步锁时先点编辑里的波纹删除。复原后直接按 Shift+Delete。再关 V2 同步锁，按 Shift+Delete。

菜单命令可用。三次结果相同。乙的 V1 与 A1 一起消失，丙向前 398 帧，占 [395,1202)，源入点仍是 793。V2 保持一整段 [328,1135)，没有切开或位移。各一次 Ctrl+Z 恢复。本条未测上层只占删除区间的一部分或只留短缺口的情形。

本机图名为 timeline-ripplemenu.png、timeline-rippleon.png、timeline-rippleoff.png。


### PR-TIMELINE-004 切开后链接到哪一半

「pr:panel/timeline」、「pr:tool/razor」、「pr:tool/selection」、「pr:menu/sequence.add-edit」、「pr:menu/sequence.linked-selection」、「pr:menu/edit.undo」

布局已改。时间轴外沿 (459,1120) 至 (2638,2058)，折算后 (306,746.67) 至 (1758.67,1372)。吸附、链接选择开启。V1/A1 均为目标。播放头在第 1250 帧，无片段选框。丙仍是 [793,1600) 的一对链接视音频。

用剃刀单击 V1 的 (1343,1591)〔895.33,1060.67〕，换回选择工具。单击左段视频 (1245,1592)〔830,1061.33〕，再单击右段音频 (1423,1664)〔948.67,1109.33〕。撤销。重置播放头到 1250，改按 Ctrl+K，再点相同的两处。

两次都在 1250 同时切开 V1、A1。切完没有选框。左侧 [793,1250) 是一组，右侧 [1250,1600) 是另一组。点左视频只有左侧一对出现白框，点右音频则白框移到右侧一对。保存后两对的链接组号不同。V2 未动。编辑菜单显示“撤消”，各按一次 Ctrl+Z 还原。

本机图名为 timeline-cut-base.png、timeline-razor-cut.png、timeline-razor-left.png、timeline-razor-right.png、timeline-add-edit-cut.png、timeline-add-edit-left.png、timeline-add-edit-right.png。

### PR-TIMELINE-005 正放、倒放与末尾重播

「pr:panel/timeline」、「pr:panel/program-monitor」

同上布局。25 fps，原序列 [0,1600)，入出点清空，时间轴有焦点，英文输入。这里的 J、K、L、空格对应快捷键表中的应用程序命令，主菜单没有独立条目。

从第 25 帧起连续点 L 七次，用 K 停止。从 1575 起改点 J。以空格正常播放和单按 L、J 校对。另从 800 按住 K，点按 L。再按住 L 约 4 秒，先松 L 再松 K。另一轮把 L 换成 J。最后从 1585 按空格等播完，再按一次空格。

L 正放，连续七下测到约 1、2、4、8、16、32、32 倍。第二组按键间隔约 0.90、0.75、0.75、0.68、0.55、0.48、0.47 秒，随后 K。按播放头位移对秒表时间拟合，各段约 0.99、1.97、3.97、7.99、15.80、32.01、31.98 倍。未观察到 3 倍档。K 停在当前位置。

J 倒放。前四下约为 1、2、4、8 倍。第五、六下在一组里实测约为 25、100 倍。第七下在前两组已触及序列头，最后一组缩短间隔后与第六下的位移速率接近。高档位暂作观测值，不能据此定死档位。这是带切点和 V2 的短序列，空格和 L 的单倍播放在一组 4 秒样本只走了 67 和 68 帧。首轮负载下的速度与按键档位有差异。

按住 K 点 L，800 到 801。点 J，800 到 799。再按住 L 约 4 秒到 817，按住 J 约 4 秒到 779。松开字母即停止，仍按住 K 时和随后松开 K 后时码不再变化。能确认连续慢放，准确倍率没量准。

正放到尾，末帧图像为 1599，指示器停在边界 1600，节目监视器全黑，时码 00:01:04:00。再按空格从开头重播。约 0.42 秒后读到第 10 帧，随后按 K 停在第 21 帧。播放和停止不改变片段边界。

测量方法为采集时间轴蓝色指示器的横坐标和高精度经过时间。每秒约 11.475 物理像素（7.65）。时码图由上至下为初值、各段末尾及停播读数。慢放图依次为初值、点按、持续按住时每秒、松方向字母、再松 K。以上只验证时间轴焦点，补充规格 PR-MON-005。

本机图名为 timeline-shuttle-l.png、timeline-shuttle-j.png、timeline-shuttle-baseline.png、timeline-shuttle-rj.png、timeline-shuttle-rl.png、timeline-shuttle-j-final.png、timeline-shuttle-kl.png、timeline-shuttle-kj.png、timeline-edge.png、timeline-end.png、timeline-restart.png。

### PR-TIMELINE-006 剪辑音量关键帧之间的实测增益

「pr:panel/timeline」、「pr:panel/effect-controls」、「pr:menu/file.export.media」、「pr:menu/edit.undo」

自制 1000 Hz 恒定音，48000 Hz 双声道，峰值约 −55 dBFS。A1 第一段 [0,395)，初始级别 0.0 dB，秒表灰。

选中第一段，在第 125 帧打开效果控件的音量组，单击级别秒表 (91,893)〔60.67,595.33〕。到第 325 帧，单击 (447,895)〔298,596.67〕输入 −18，按 Enter。保留两个默认菱形关键帧。Ctrl+M，选波形音频，导出整个序列。分别使用 16 位与 32 位浮点。

实测中点是 −6.983 dB。若按线性振幅插值，中点应为 −4.991 dB。若按 dB 插值，中点应为 −9 dB。两条直线都不符合这次默认曲线。规格 PR-KF-009 中先按 dB 线性插值的暂定值与这次结果有差异。

取同一位置的源和输出各 1920 个采样点，即中心前后各 20 ms。逐声道算输出与输入的均方根之比 g，再算 20 log₁₀(g)。两声道一致。32 位浮点导出共 3072000 对样本。下表的两列直线预测都换成了 dB。

| 秒 | 进度 t | 实测倍数 | 实测 dB | 振幅直线 dB | 分贝直线 dB |
|---:|---:|---:|---:|---:|---:|
| 5 | 0 | 1.0 | 0.0 | 0.0 | 0 |
| 6 | 0.125 | 0.839033 | -1.52442 | -1.00501 | -2.25 |
| 7 | 0.25 | 0.693506 | -3.179 | -2.14172 | -4.5 |
| 8 | 0.375 | 0.563121 | -4.98797 | -3.4499 | -6.75 |
| 9 | 0.5 | 0.447553 | -6.98312 | -4.99066 | -9.0 |
| 10 | 0.625 | 0.346449 | -9.20722 | -6.86495 | -11.25 |
| 11 | 0.75 | 0.259426 | -11.71972 | -9.25825 | -13.5 |
| 12 | 0.875 | 0.186065 | -14.60672 | -12.57288 | -15.75 |
| 13 | 1 | 0.126163 | -17.98136 | -18.0 | -18 |

5 和 13 秒的窗口跨过端点。3 秒和 14 秒的稳定读数分别为 0 和 −18 dB。把播放头停到 175、225、275 帧，效果控件分别显示 −3.2、−7.0、−11.7 dB。16 位 WAV 对同一低电平源测得中点 −7.20 dB、14 秒 −18.62 dB，故表中使用浮点结果。

编辑菜单显示“撤消”。从导出页返回后按一次 Ctrl+Z，325 帧的点消失，125 帧的点和蓝色秒表仍在，级别回到 0.0 dB。再撤销一次，125 帧的点和秒表蓝色一起消失。保存后核对关键帧个数为 2、1、0。

单例拟合。取 g₀、g₁ 为两端的线性倍数，令 n = 2.2333。近似式 ((1−t)·g₀^(1/n) + t·g₁^(1/n))^n 在本例的第 126 至 324 帧逐帧对照，最大绝对偏差 0.00043 dB。083 的 0 到 −40 dB 支持这一近似。084 的 +6 到 −12 dB 跨过 0 dB，直接套用会产生约 1 dB 的中点误差。分段估算见 084。

本机图名为 timeline-volume-keys.png。

控件和导出图见 effect-controls-audio-closed.png、effect-controls-audio-open.png、effect-controls-level-first.png、effect-controls-level-second.png、effect-controls-level-175.png、effect-controls-level-225.png、effect-controls-level-275.png、export-media-wave-options.png、export-media-wave-hi.png、effect-controls-level-undo1.png、effect-controls-level-undo2.png。


### PR-TIMELINE-007 连续按 J 第五至第七下的倒放速度

「pr:panel/timeline」、「pr:panel/program-monitor」、「pr:menu/file.new.sequence-from-clip」

自制 1920 × 1080、25 fps、10 分钟视频，逐帧编码，画面包含帧号，音频为 48 kHz 立体声静音。在项目面板选中它，再从文件 › 新建 › 来自剪辑的序列创建序列。仅有 V1/A1 一对 [0,15000) 的链接片段，未添加效果或转场。时间轴有焦点，未打入出点。这是 PR-TIMELINE-005 的长序列补测。另两套软件的取样脚本没有在操作，后台仍有负载。

从第 14750 帧（00:09:50:00）开始，连续点按七次 J。前四下每隔约 0.5 秒，后面每档留约 1.9 秒。按 K 停。另从第 7500 帧按空格正放约 4 秒，再按 K。两种各做三次。表中次数按各类操作分别编号，第二次空格与第二次 J 相隔约 7 分钟。

取时间轴左上角蓝色时码和高精度秒表。各段去掉最初 0.30 秒，从下一次采样读到末次。首尾倍率为两帧号之差的绝对值除以 25，再除以实测秒数。拟合倍率为区间内帧号对秒表时间的最小二乘斜率绝对值除以 25。CPU 是对应整段按键期间的整机利用率。图名带 bounds 的按行记录表中起帧与止帧。

三次都向前面的帧倒退。第六下明显加速，第七下未见稳定的进一步加速。按 K 后最后读到的帧依次为 7196、7263、7226。

| 第几次 | 按键 | 起帧 | 止帧 | 经过秒数 | 首尾倍率 | 拟合倍率 | 整机 CPU % |
|---:|---|---:|---:|---:|---:|---:|---:|
| 1 | 空格 | 7506 | 7571 | 3.66715 | 0.709 | 0.6913 | 36.5 |
| 1 | J × 5 | 14532 | 13856 | 1.62455 | 16.6446 | 17.2697 | 42.5 |
| 1 | J × 6 | 13310 | 10627 | 1.5432 | 69.5439 | 68.4128 | 42.5 |
| 1 | J × 7 | 10001 | 7397 | 1.54162 | 67.5653 | 68.3474 | 42.5 |
| 2 | 空格 | 7506 | 7567 | 3.70139 | 0.6592 | 0.6865 | 28.0 |
| 2 | J × 5 | 14552 | 13820 | 1.62202 | 18.0516 | 17.5443 | 39.6 |
| 2 | J × 6 | 13486 | 10719 | 1.54161 | 71.7952 | 76.644 | 39.6 |
| 2 | J × 7 | 10065 | 7374 | 1.54749 | 69.5579 | 66.8635 | 39.6 |
| 3 | 空格 | 7506 | 7567 | 3.71585 | 0.6566 | 0.6853 | 35.7 |
| 3 | J × 5 | 14520 | 13825 | 1.62412 | 17.1169 | 17.2861 | 40.8 |
| 3 | J × 6 | 13309 | 10639 | 1.54189 | 69.2655 | 68.65 | 40.8 |
| 3 | J × 7 | 10020 | 7498 | 1.54079 | 65.4728 | 68.3717 | 40.8 |

空格正放也慢于实时。以各组三次拟合倍率中位数相除，第五、六、七下分别为 17.2861、68.6500、68.3474 除以 0.6865，约为空格的 25.18、100.00、99.56 倍。第二次第六下单次读数与拟合直线相差最多约 424 帧。实测快慢有波动，软件标称速度没量准。

本机图名为 timeline-clock-reference.png、timeline-clock-program.png、timeline-clock-1-space.png、timeline-clock-1-space-bounds.png、timeline-clock-1-j.png、timeline-clock-1-j-bounds.png、timeline-clock-2-space.png、timeline-clock-2-space-bounds.png、timeline-clock-2-j.png、timeline-clock-2-j-bounds.png、timeline-clock-3-space.png、timeline-clock-3-space-bounds.png、timeline-clock-3-j.png、timeline-clock-3-j-bounds.png。

### PR-TIMELINE-008 先按住 K 再持续按住 L 或 J

「pr:panel/timeline」、「pr:panel/program-monitor」、「pr:menu/file.new.sequence-from-clip」

自制 1920 × 1080、25 fps、10 分钟视频，逐帧编码，画面包含帧号，音频为 48 kHz 立体声静音。在项目面板选中它，再从文件 › 新建 › 来自剪辑的序列创建序列。仅有 V1/A1 一对 [0,15000) 的链接片段，未添加效果或转场。时间轴有焦点，未打入出点。速度对照用 PR-TIMELINE-007 的三次空格正放。

每次回到第 7500 帧。按住 K，再按住 L 约 10.1 秒。松 L，约 0.45 秒后松 K。再等 0.33 秒。将 L 换成 J，两个方向各三次。

取时间轴左上角蓝色时码和高精度秒表。各段去掉最初 0.30 秒，从下一次采样读到末次。首尾倍率为两帧号之差的绝对值除以 25，再除以实测秒数。拟合倍率为区间内帧号对秒表时间的最小二乘斜率绝对值除以 25。CPU 是对应整段按键期间的整机利用率。图名带 bounds 的按行记录表中起帧与止帧。

按住 L 持续正放，按住 J 持续倒放。松方向字母后第一笔读数与按住期间末笔相差 0 或 1 帧。松 K 后未继续播放。最后分别停在 7542、7542、7541 和 7459、7459、7460。

| 第几次 | 按键 | 起帧 | 止帧 | 经过秒数 | 首尾倍率 | 拟合倍率 | 整机 CPU % |
|---:|---|---:|---:|---:|---:|---:|---:|
| 1 | K + L | 7500 | 7541 | 9.76511 | 0.1679 | 0.169 | 35.6 |
| 1 | K + J | 7500 | 7459 | 9.74151 | 0.1684 | 0.1697 | 39.9 |
| 2 | K + L | 7500 | 7541 | 9.7487 | 0.1682 | 0.1693 | 33.7 |
| 2 | K + J | 7500 | 7460 | 9.75028 | 0.1641 | 0.1686 | 32.3 |
| 3 | K + L | 7500 | 7541 | 9.73612 | 0.1684 | 0.1692 | 37.4 |
| 3 | K + J | 7500 | 7460 | 9.75118 | 0.1641 | 0.1692 | 41.8 |

两个方向三次拟合倍率中位数都是 0.1692。除以空格的 0.6865，均约为正常播放的 0.2465 倍，即接近四分之一。精确标称速度没量准。点按一帧的情况另见 PR-TIMELINE-005。

本机图名为 timeline-clock-1-kl.png、timeline-clock-1-kl-bounds.png、timeline-clock-1-kj.png、timeline-clock-1-kj-bounds.png、timeline-clock-2-kl.png、timeline-clock-2-kl-bounds.png、timeline-clock-2-kj.png、timeline-clock-2-kj-bounds.png、timeline-clock-3-kl.png、timeline-clock-3-kl-bounds.png、timeline-clock-3-kj.png、timeline-clock-3-kj-bounds.png。

## 手动字幕与 C1 轨道

960 × 540、25 fps 短序列。播放头在第 50 帧。局部图从时间轴面板左上角开始。坐标相对面板左上角，菜单尺寸单列。下文点位先给 150% 实测物理像素，〔〕内为 100% 像素。表格为 100% 像素。

### PR-TIMELINE-009 加入第一条字幕轨

「pr:panel/timeline」、「pr:menu/sequence.captions.add-new-caption-track」

三个视频轨和三个音频轨，无字幕，无剪辑选中。从序列 › 字幕 › 添加新字幕轨道展开格式，按 Esc 关列表。保留字幕、无样式。点确定。

格式列表从上到下为澳大利亚“OP-47”、CEA-608、CEA-708、EBU 字幕、字幕（勾）、图文电视。列表宽 300〔200〕，行距 36〔24〕。

时间轴标尺下出现 C1，位于视频轨上方。从左到右为锁、轨号、同步锁定图形、眼睛、字幕名称。轨道头下方出现分隔带。当前没有字幕块。视频和音频片段未切开，播放头仍为 00:00:02:00。

| 控件 | x | y | 宽 | 高 |
|---|---:|---:|---:|---:|
| C1 轨道头 | 2.67 | 86 | 204 | 24 |
| 锁 | 46 | 91.33 | 10.67 | 12.67 |
| 轨号 | 68.67 | 94 | 11.33 | 8 |
| 同步锁定图形 | 92.67 | 92.67 | 12 | 9.33 |
| 眼睛 | 116 | 94 | 12.67 | 8.67 |
| 字幕名称 | 139.33 | 92 | 22.67 | 11.33 |
| 分隔带 | 2.67 | 110 | 852 | 5.33 |

本机图名为 timeline-caption-track.png。尺寸 1282 × 660〔854.67 × 440〕。

另见本机图 caption-track.png、caption-track-formats.png。

### PR-TIMELINE-010 空轨道头右键

「pr:panel/timeline」、「pr:menu/sequence.captions.add-new-caption-track」

C1 为空。右击轨名 (221,148)〔147.33,98.67〕。

翻译字幕灰显，添加和删除单个轨道均可用。轨道设置在最后。按 Esc 退出。未调用翻译。

1. 重命名
2. 添加单个轨道
3. 删除单个轨道
4. 翻译字幕...（灰）
5. 删除轨道...
6. 打开“文本”面板
7. 轨道设置...

本机图名为 timeline-caption-header-menu.png。尺寸 256 × 295〔170.67 × 196.67〕。

### PR-TIMELINE-011 在播放指示器处添加字幕

「pr:panel/timeline」、「pr:menu/sequence.captions.add-caption-at-playhead」、「pr:panel/program-monitor」、「pr:panel/properties」

播放头在 50，C1 为空且未锁定。打开序列 › 字幕。菜单中显示所有字幕轨道带圆点。单击在播放指示器处添加字幕。

C1 新增一块棕色字幕，带白色选框。第 50 帧起，第 125 帧止（不含），一共 75 帧，即 3 秒。项目中字幕片段由 0 变 1。播放头未动。节目监视器的画面底部显示新建字幕，属性计数 1/1。相同位置新建文字图形的 125 帧结果见 PR-PROGRAM-MONITOR-401。

菜单列出 Ctrl+Alt+C。此条通过菜单执行，未按该组合键。

| 控件 | x | y | 宽 | 高 |
|---|---:|---:|---:|---:|
| 字幕片段含选框 | 222 | 86 | 21.33 | 24 |

本机图名为 timeline-caption-after.png。尺寸 1282 × 660〔854.67 × 440〕。

另见本机图 timeline-caption-submenu.png、program-monitor-caption.png、properties-caption-created.png。

### PR-TIMELINE-012 有字幕后再次右击轨名

「pr:panel/timeline」、「pr:menu/sequence.captions.add-caption-at-playhead」

C1 含一段字幕。右击轨名 (221,148)〔147.33,98.67〕。再选择末项轨道设置。

翻译字幕由灰转黑，其余行顺序保持。轨道设置窗口有合字和印地语数字，按 Esc 不改。未调用翻译。

本机图名为 timeline-caption-header-used.png。尺寸 256 × 295〔170.67 × 196.67〕。

另见本机图 caption-settings.png。

### PR-TIMELINE-013 字幕片段内右击

「pr:panel/timeline」、「pr:menu/sequence.captions.add-caption-at-playhead」

C1 仅有一段字幕，片段在当前缩放下宽约 32〔21.33〕。在片段内 (347,147)〔231.33,98〕 和 (352,151)〔234.67,100.67〕 两处右击。第二次先单击序列标签。

约 0.4 秒和 1.1 秒后均没看见右键菜单。只确定这两个位置、这个缩放下的结果。

本机图名为 timeline-caption-context-absent.png。尺寸 1282 × 660〔854.67 × 440〕。

### PR-TIMELINE-014 撤销字幕，再撤销轨道

「pr:panel/timeline」、「pr:menu/sequence.captions.add-caption-at-playhead」、「pr:menu/sequence.captions.add-new-caption-track」、「pr:menu/edit.undo」

上一条字幕仍在，已取消轨道设置和 Sidecar 设置。把焦点交给时间轴。打开编辑看命令名，按 Esc 返回，按一次 Ctrl+Z。再看一次编辑菜单，按 Esc 返回，再按一次 Ctrl+Z。

编辑菜单两次均显示撤消。第一步取消字幕片段，C1 仍在。第二步移除 C1。分别保存并核对，自制项目内字幕轨和字幕片段个数从 (1,1) 到 (1,0)，再到 (0,0)。V1、V2 和 A1 保留原有切点。

本机图名为 timeline-caption-undo-1.png。尺寸 1282 × 660〔854.67 × 440〕。

另见本机图 timeline-caption-undo-2.png。

## 标尺、轨道头、片段和扳手菜单

25 fps 短序列。播放头第 50 帧，无入出点、无字幕。V1/A1 甲、乙、丙三对链接片段，V2 有独立视频 [328,1135)。吸附和链接选择开，V1/A1 源修补与目标均亮。坐标相对时间轴左上角。基准图为 timeline-context-reference.png。每项只展开菜单，按 Esc 关，再看保留的选择。灰表示不可用，勾表示选中，〔菜单项〕为原生子菜单读数，未逐个执行。清单没有单列的右键和扳手命令以面板 ID 关联。下文点位先给 150% 实测物理像素，〔〕内为 100% 像素。表格为 100% 像素。

### PR-TIMELINE-015 标尺空白处

「pr:panel/timeline」、「pr:menu/markers.mark-in」、「pr:menu/markers.mark-out」、「pr:menu/markers.add-marker」、「pr:menu/markers.edit-marker」

无片段选择。右击(627,108)〔418,72〕。

显示 19 个命令。标记选择、清除入出点三项、清除所选的标记和编辑标记灰。时间标尺数字已勾，显示音频时间单位未勾。关闭后播放头仍在第 50 帧。

1. 标记入点
2. 标记出点
3. 标记剪辑
4. 标记选择（灰）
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
19. 时间标尺数字（勾）

本机图名为 timeline-context-ruler.png。尺寸 308 × 748〔205.33 × 498.67〕。

另见本机图 timeline-context-ruler-after.png、timeline-context-reference.png。

顶层第 4、6、9、12、14、15、17 项后有分隔线。

### PR-TIMELINE-016 播放头蓝色手柄

「pr:panel/timeline」、「pr:menu/markers.mark-in」、「pr:menu/markers.mark-out」、「pr:menu/markers.add-marker」、「pr:menu/markers.edit-marker」

与 015 同一状态。右击(333,117)〔222,78〕。

19 项的顺序、勾和灰与 015 相同。关闭后没有新选择，播放头、片段、标记位置无变化。

1. 标记入点
2. 标记出点
3. 标记剪辑
4. 标记选择（灰）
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
19. 时间标尺数字（勾）

本机图名为 timeline-context-indicator.png。尺寸 308 × 748〔205.33 × 498.67〕。

另见本机图 timeline-context-indicator-after.png。

顶层第 4、6、9、12、14、15、17 项后有分隔线。

### PR-TIMELINE-017 标尺上已有标记

「pr:panel/timeline」、「pr:menu/markers.mark-in」、「pr:menu/markers.mark-out」、「pr:menu/markers.add-marker」、「pr:menu/markers.edit-marker」

第 225 帧的绿色标记未选中，播放头在第 50 帧。右击(412,74)〔274.67,49.33〕。

落点在绿色标记上，本次仍得到标尺的 19 项。编辑标记和清除所选的标记均灰。Esc 后未见标记选中或播放头跳转。

1. 标记入点
2. 标记出点
3. 标记剪辑
4. 标记选择（灰）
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
19. 时间标尺数字（勾）

本机图名为 timeline-context-marker.png。尺寸 308 × 748〔205.33 × 498.67〕。

另见本机图 timeline-context-marker-after.png。

顶层第 4、6、9、12、14、15、17 项后有分隔线。

### PR-TIMELINE-018 V1 轨道头空白处

「pr:panel/timeline」、「pr:menu/sequence.add-tracks」、「pr:menu/sequence.delete-tracks」

三个视频轨道和三个音频轨道均未锁。右击(226,469)〔150.67,312.67〕。

共有 12 项。重命名、添加音频子混合轨道、轨道输出通道分配、画外音录制设置灰。添加和删除单个轨道、打开添加轨道和删除轨道对话框均可用。

1. 重命名（灰）
2. 添加单个轨道
3. 添加音频子混合轨道（灰）
4. 删除单个轨道
5. 添加轨道...
6. 删除轨道...
7. 将所有目标视频轨道切换为轨道输出
8. 将所有目标音轨切换为静音
9. 将所有目标音轨切换为独奏
10. 轨道输出通道分配...（灰）
11. 画外音录制设置...（灰）
12. 自定义...

本机图名为 timeline-context-video-header.png。尺寸 422 × 492〔281.33 × 328〕。

另见本机图 timeline-context-video-header-after.png。

顶层第 1、4、6、9、10、11 项后有分隔线。

### PR-TIMELINE-019 A1 轨道头

「pr:panel/timeline」、「pr:menu/sequence.add-tracks」、「pr:menu/sequence.delete-tracks」

同一时间轴。右击(222,545)〔148,363.33〕。

与 018 相同的 12 项。添加音频子混合轨道、画外音录制设置现在可用。重命名和轨道输出通道分配仍灰。没有触发录音。

1. 重命名（灰）
2. 添加单个轨道
3. 添加音频子混合轨道
4. 删除单个轨道
5. 添加轨道...
6. 删除轨道...
7. 将所有目标视频轨道切换为轨道输出
8. 将所有目标音轨切换为静音
9. 将所有目标音轨切换为独奏
10. 轨道输出通道分配...（灰）
11. 画外音录制设置...
12. 自定义...

本机图名为 timeline-context-audio-header.png。尺寸 422 × 492〔281.33 × 328〕。

另见本机图 timeline-context-audio-header-after.png。

顶层第 1、4、6、9、10、11 项后有分隔线。

### PR-TIMELINE-020 V1 左列源修补

「pr:panel/timeline」、「pr:panel/source-monitor」

源监视器已载入有声音的本地视频，V1 源修补亮。右击(36,475)〔24,316.67〕。

11 项。添加轨道以匹配源灰，嵌套源序列和分配源 V1 带勾。可存储或管理源分配预设。

1. 切换所有源
2. 将所有源设置为间隙
3. 向上移动所有源
4. 向下移动所有源
5. 添加轨道以匹配源（灰）
6. 默认源分配
7. 保存预设...
8. 管理预设...
9. 间隙
10. 嵌套源序列（勾）
11. 分配源 V1（勾）

本机图名为 timeline-context-vpatch.png。尺寸 296 × 435〔197.33 × 290〕。

另见本机图 timeline-context-vpatch-after.png。

顶层第 4、5、8、9 项后有分隔线。

### PR-TIMELINE-021 V1 目标轨

「pr:panel/timeline」

紧邻源修补的第二列 V1 亮。右击(111,475)〔74,316.67〕。

只有四项，前三项控制所有目标，分隔线下是目标跟随插入和覆盖，未勾。没有源分配和间隙命令。

1. 切换所有目标
2. 向上移动所有目标
3. 向下移动所有目标
4. 目标跟随插入和覆盖

本机图名为 timeline-context-vtarg.png。尺寸 296 × 157〔197.33 × 104.67〕。

另见本机图 timeline-context-vtarg-after.png。

顶层第 3 项后有分隔线。

### PR-TIMELINE-022 A1 左列源修补

「pr:panel/timeline」、「pr:panel/source-monitor」

A1 源修补亮。右击(39,546)〔26,364〕。

与 020 一样有 11 项。最后一项的中文实际为分配资源 A1，带勾。嵌套源序列带勾。

1. 切换所有源
2. 将所有源设置为间隙
3. 向上移动所有源
4. 向下移动所有源
5. 添加轨道以匹配源（灰）
6. 默认源分配
7. 保存预设...
8. 管理预设...
9. 间隙
10. 嵌套源序列（勾）
11. 分配资源 A1（勾）

本机图名为 timeline-context-apatch.png。尺寸 296 × 435〔197.33 × 290〕。

另见本机图 timeline-context-apatch-after.png。

顶层第 4、5、8、9 项后有分隔线。

### PR-TIMELINE-023 A1 目标轨

「pr:panel/timeline」

第二列 A1 亮。右击(107,547)〔71.33,364.67〕。

四项的顺序、可用情况与 021 一致。关闭后 V1/A1 仍都亮。

1. 切换所有目标
2. 向上移动所有目标
3. 向下移动所有目标
4. 目标跟随插入和覆盖

本机图名为 timeline-context-atarg.png。尺寸 296 × 157〔197.33 × 104.67〕。

另见本机图 timeline-context-atarg-after.png。

顶层第 3 项后有分隔线。

### PR-TIMELINE-024 V1 片尾之后

「pr:panel/timeline」

无选择。V1 最后一段结束于 1600。右击(1129,473)〔752.67,315.33〕。

右击片尾以后的空白。约 0.57 秒后未看到弹出菜单，也未出现浅色间隙选块。

本机图名为 timeline-context-vempty-after.png。尺寸 1282 × 660〔854.67 × 440〕。

### PR-TIMELINE-025 V2 第一段前的间隙

「pr:panel/timeline」、「pr:menu/edit.ripple-delete」

V2 第 0 至 327 帧为空，底下有完整 V1/A1。右击(418,406)〔278.67,270.67〕。

仅显示波纹删除，灰。按 Esc 后菜单消失，V2 从序列开头到该段前的整个间隙仍为浅灰 #E2E2E2。

1. 波纹删除（灰）

本机图名为 timeline-context-vgap.png。尺寸 206 × 41〔137.33 × 27.33〕。

另见本机图 timeline-context-vgap-after.png。

### PR-TIMELINE-026 A1 片尾之后

「pr:panel/timeline」

先清空上一项的选择。右击(1133,547)〔755.33,364.67〕。

右击 A1 最后一段以后的空白。约 0.57 秒后未看到弹出菜单或间隙选择。

本机图名为 timeline-context-aempty-after.png。尺寸 1282 × 660〔854.67 × 440〕。

### PR-TIMELINE-027 链接片段的视频一侧

「pr:panel/timeline」、「pr:menu/sequence.linked-selection」、「pr:menu/edit.ripple-delete」、「pr:menu/clip.speed-duration」

清空选择，V1/A1 的乙为 [395,793)。右击(586,460)〔390.67,306.67〕。

顶层 48 项。启用有勾，取消链接和波纹删除可用。显示剪辑关键帧下有运动、不透明度、时间重映射、添加效果，不透明度带勾。Esc 后 V1 和 A1 的乙均保留白框，甲丙和 V2 无白框。

1. 剪切
2. 复制
3. 粘贴属性...（灰）
4. 删除属性...
5. 清除
6. 波纹删除
7. 编辑原始
8. 在 Adobe Audition 中编辑剪辑
9. 许可...（灰）
10. 使用 After Effects 合成替换
11. 使用剪辑替换〔从源监视器(S)、从源监视器，匹配帧(M)、从素材箱(B)〕
12. 渲染和替换...
13. 恢复未渲染的内容（灰）
14. 从源剪辑恢复字幕（灰）
15. 启用（勾）
16. 取消链接
17. 编组（灰）
18. 取消编组（灰）
19. 同步（灰）
20. 合并剪辑...（灰）
21. 嵌套...
22. 制作子序列
23. 多机位（灰）〔启用（灰）、拼合（灰）〕
24. 标签〔选择标签组(S)、Violet、Iris（勾）、Caribbean、Lavender、Cerulean、Forest、Rose、Mango、Purple、Blue、Teal、Magenta、Tan、Green、Brown、Yellow〕
25. 速度/持续时间...
26. 场景编辑检测...
27. 忽略转录文本
28. 音频增益...
29. 音频声道...
30. 自动标记音频类型
31. 启用增强语音
32. 帧定格选项...
33. 添加帧定格
34. 插入帧定格分段
35. 场选项...
36. 时间插值〔帧采样（勾）、帧混合、光流法〕
37. 缩放为帧大小
38. 贴合帧
39. 填充帧
40. 调整图层
41. 链接媒体...（灰）
42. 设为脱机...
43. 重命名...
44. 制作子剪辑...
45. 在项目中显示
46. 在资源管理器中显示...
47. 查找 Adobe Stock 音频
48. 显示剪辑关键帧〔运动〔位置、缩放、等比缩放、旋转、锚点、防闪烁滤镜、裁剪左侧、裁剪顶部、裁剪右侧、裁剪底部〕、不透明度〔不透明度（勾）〕、时间重映射〔速度〕、添加效果...〕

本机图名为 timeline-context-avclip.png。尺寸 390 × 1796〔260 × 1197.33〕。

另见本机图 timeline-context-avclip-after.png。

顶层第 6、14、23、24、26、27、31、40、42、47 项后有分隔线。

### PR-TIMELINE-028 单独的视频片段

「pr:panel/timeline」、「pr:menu/sequence.linked-selection」、「pr:menu/edit.ripple-delete」、「pr:menu/clip.speed-duration」

清空选择。V2 独立视频下有 V1/A1。右击(691,400)〔460.67,266.67〕。

顶层 42 项。波纹删除、取消链接、导出为动态图形模板均灰。没有音频增益、音频声道等音频项。Esc 后只有 V2 出现白框。

1. 剪切
2. 复制
3. 粘贴属性...（灰）
4. 删除属性...
5. 清除
6. 波纹删除（灰）
7. 编辑原始
8. 在 Adobe Photoshop 中编辑（灰）
9. 许可...（灰）
10. 使用 After Effects 合成替换
11. 使用剪辑替换〔从源监视器(S)、从源监视器，匹配帧(M)、从素材箱(B)〕
12. 渲染和替换...
13. 恢复未渲染的内容（灰）
14. 从源剪辑恢复字幕（灰）
15. 导出为动态图形模板...（灰）
16. 启用（勾）
17. 取消链接（灰）
18. 编组（灰）
19. 取消编组（灰）
20. 同步（灰）
21. 合并剪辑...（灰）
22. 嵌套...
23. 制作子序列
24. 多机位（灰）〔启用（灰）、拼合（灰）〕
25. 标签〔选择标签组(S)、Violet、Iris（勾）、Caribbean、Lavender、Cerulean、Forest、Rose、Mango、Purple、Blue、Teal、Magenta、Tan、Green、Brown、Yellow〕
26. 速度/持续时间...
27. 场景编辑检测...
28. 帧定格选项...
29. 添加帧定格
30. 插入帧定格分段
31. 场选项...
32. 时间插值〔帧采样（勾）、帧混合、光流法〕
33. 缩放为帧大小
34. 贴合帧
35. 填充帧
36. 调整图层
37. 链接媒体...（灰）
38. 设为脱机...
39. 重命名...
40. 在项目中显示
41. 在资源管理器中显示...
42. 显示剪辑关键帧〔运动〔位置、缩放、等比缩放、旋转、锚点、防闪烁滤镜、裁剪左侧、裁剪顶部、裁剪右侧、裁剪底部〕、不透明度〔不透明度（勾）〕、时间重映射〔速度〕、添加效果...〕

本机图名为 timeline-context-vclip.png。尺寸 372 × 1564〔248 × 1042.67〕。

另见本机图 timeline-context-vclip-after.png。

顶层第 6、15、24、25、27、36、38、41 项后有分隔线。

### PR-TIMELINE-029 同一链接片段的音频一侧

「pr:panel/timeline」、「pr:menu/sequence.linked-selection」、「pr:menu/edit.ripple-delete」、「pr:menu/clip.speed-duration」、「pr:menu/clip.audio-options.audio-gain」

清空选择，右击 A1 的乙。右击(593,540)〔395.33,360〕。

同样 48 项。前 47 项连同子菜单及勾灰与 027 相同。最后一项显示剪辑关键帧的子菜单换成音量、通道音量、声像器和添加效果。音量下的级别带勾。Esc 后 V1 和 A1 的乙都保留白框。

1. 剪切
2. 复制
3. 粘贴属性...（灰）
4. 删除属性...
5. 清除
6. 波纹删除
7. 编辑原始
8. 在 Adobe Audition 中编辑剪辑
9. 许可...（灰）
10. 使用 After Effects 合成替换
11. 使用剪辑替换〔从源监视器(S)、从源监视器，匹配帧(M)、从素材箱(B)〕
12. 渲染和替换...
13. 恢复未渲染的内容（灰）
14. 从源剪辑恢复字幕（灰）
15. 启用（勾）
16. 取消链接
17. 编组（灰）
18. 取消编组（灰）
19. 同步（灰）
20. 合并剪辑...（灰）
21. 嵌套...
22. 制作子序列
23. 多机位（灰）〔启用（灰）、拼合（灰）〕
24. 标签〔选择标签组(S)、Violet、Iris（勾）、Caribbean、Lavender、Cerulean、Forest、Rose、Mango、Purple、Blue、Teal、Magenta、Tan、Green、Brown、Yellow〕
25. 速度/持续时间...
26. 场景编辑检测...
27. 忽略转录文本
28. 音频增益...
29. 音频声道...
30. 自动标记音频类型
31. 启用增强语音
32. 帧定格选项...
33. 添加帧定格
34. 插入帧定格分段
35. 场选项...
36. 时间插值〔帧采样（勾）、帧混合、光流法〕
37. 缩放为帧大小
38. 贴合帧
39. 填充帧
40. 调整图层
41. 链接媒体...（灰）
42. 设为脱机...
43. 重命名...
44. 制作子剪辑...
45. 在项目中显示
46. 在资源管理器中显示...
47. 查找 Adobe Stock 音频
48. 显示剪辑关键帧〔音量〔静音、级别（勾）〕、通道音量〔旁路、左侧、右侧〕、声像器〔平衡〕、添加效果...〕

本机图名为 timeline-context-aclip.png。尺寸 390 × 1796〔260 × 1197.33〕。

另见本机图 timeline-context-aclip-after.png。

顶层第 6、14、23、24、26、27、31、40、42、47 项后有分隔线。

### PR-TIMELINE-030 编辑点左侧

「pr:panel/timeline」、「pr:tool/selection」、「pr:menu/sequence.linked-selection」

清空选择。V1/A1 第 395 帧为同一素材的连续切点。右击(491,460)〔327.33,306.67〕。

五个修剪和滚动命令均灰。应用默认过渡和通过编辑连接可用。按 Esc 后 V1 和 A1 都在切点左侧保留红色括号，没有片段白框。

1. 波纹修剪入点（灰）
2. 波纹修剪出点（灰）
3. 滚动编辑（灰）
4. 修剪入点（灰）
5. 修剪出点（灰）
6. 应用默认过渡
7. 通过编辑连接

本机图名为 timeline-context-editpoint.png。尺寸 242 × 262〔161.33 × 174.67〕。

另见本机图 timeline-context-editpoint-after.png。

顶层第 5 项后有分隔线。

### PR-TIMELINE-031 扳手菜单

「pr:panel/timeline」

保留前一项的红色括号。左击(232,99)〔154.67,66〕。

顶层 23 项。视频名称、视频和音频关键帧、音频波形已勾，音频名称未勾。最后两项分别进入视频头与音频头的自定义。Esc 后时间轴编辑点仍选中。

1. 显示源剪辑名称和标签
2. 显示视频缩览图（勾）
3. 显示视频关键帧（勾）
4. 显示视频名称（勾）
5. 在小轨道上显示音频剪辑标题
6. 显示音频波形（勾）
7. 显示音频关键帧（勾）
8. 显示音频名称
9. 显示音频类型徽章（勾）
10. 显示剪辑标记（勾）
11. 显示重复帧标记
12. 显示直通编辑点
13. 显示效果徽章（勾）
14. 显示代理徽章（勾）
15. 显示 AI 生成的标签（勾）
16. 显示序列标签颜色（勾）
17. 在修剪期间合成预览（勾）
18. 最小化所有轨道
19. 展开所有轨道
20. 存储预设...
21. 管理预设...
22. 自定义视频头...
23. 自定义音频头...

本机图名为 timeline-context-tools.png。尺寸 368 × 877〔245.33 × 584.67〕。

另见本机图 timeline-context-tools-after.png。

顶层第 1、4、9、16、17、21 项后有分隔线。

## 图形片段白框与导出命令

沿用节目监视器第 401 项的水平文字图形。25 fps，V2 图形 [50,175)，播放头在第 50 帧。使用时间轴区域左上角为原点。下文点位先给 150% 实测物理像素，〔〕内为 100% 像素。表格为 100% 像素。

### PR-TIMELINE-032 没有图形片段白框

「pr:panel/timeline」、「pr:menu/graphics-and-titles.upgrade-to-source-graphic」、「pr:menu/graphics-and-titles.export-as-motion-graphics-template」

先点 V3 空白 (761,347)〔507.33,231.33〕。点 V2 图形下半部 (351,425)〔234,283.33〕，再展开图形和标题菜单。

V2 的紫色条下方为黑色缩略图。未见片段白框，升级为源图、导出为动态图形模板均灰。点选时的工具没看清。此例不能单独判定缩略图的点击规则。

本机图名为 graphics-select.png。尺寸 1282 × 660〔854.67 × 440〕。

另见本机图 graphics-title-menu.png。

### PR-TIMELINE-033 撤销后重做文字图形

「pr:panel/timeline」、「pr:menu/edit.redo」、「pr:tool/selection」

已用 Ctrl+Z 撤销新建文字，项目中 [50,175) 的图形消失。时间轴有焦点。按 Ctrl+Shift+Z，保存项目并按 V。

项目里 V2 [50,175) 恢复，重新出现紫色图形，未见白框。这张时间轴局部图与 032 逐像素相同。

本机图名为 graphics-redo.png。尺寸 1282 × 660〔854.67 × 440〕。

另见本机图 graphics-undone.png。

### PR-TIMELINE-034 选择工具点紫色条

「pr:panel/timeline」、「pr:menu/graphics-and-titles.upgrade-to-source-graphic」、「pr:menu/graphics-and-titles.export-as-motion-graphics-template」、「pr:tool/selection」

保持 033。点图形上半部 (347,403)〔231.33,268.67〕。再打开图形和标题菜单。

白框圈住 V2 整段，V1、A1 无白框。与 032 的菜单截图相比，只有升级为源图、导出为动态图形模板这两行由灰变黑。点击导出为动态图形模板可开名称窗口，Esc 取消。

本机图名为 graphics-picked.png。尺寸 1282 × 660〔854.67 × 440〕。

另见本机图 graphics-selected-menu.png、graphic-export.png。

### PR-TIMELINE-035 取消图形对话框后撤销

「pr:panel/timeline」、「pr:menu/edit.undo」

取消模板窗口，继续查看并取消文字、图形和样式相关对话框，未确认修改。点时间轴标签，按一次 Ctrl+Z，保存后核对片段区间。

V2 的文字图形消失，项目中不再有 [50,175) 这段图形。后面的独立视频及 V1/A1 仍在原处。

本机图名为 graphics-after-undo.png。尺寸 1282 × 660〔854.67 × 440〕。

## 单独瞄准 V1、片段标记、轨道高度和时码

新建本地项目。自制的 960 × 540 视频，25 fps、1600 帧，立体声。序列只有 V1、A1 各一段，均为 [0,1600)，两者互链。三条视频轨、三条音频轨和一条混合轨均未锁定，链接选择和吸附开。时间轴左上为屏幕 (823,1120)〔548.67,746.67〕，下文点位相对时间轴。清单未单列的轨道按钮和面板级按键关联时间轴 ID。下文点位先给 150% 实测物理像素，〔〕内为 100% 像素。表格为 100% 像素。

### PR-TIMELINE-036 只将 V1 作为目标轨道

「pr:panel/timeline」、「pr:menu/sequence.add-edit」、「pr:menu/sequence.linked-selection」、「pr:menu/edit.undo」

第 500 帧，没有片段白框。新序列的 V1、A1、A2、A3 目标按钮均蓝。依次点 x 112〔74.67〕、y 670、609、548〔446.67、406、365.33〕的 A3、A2、A1 目标按钮。只剩 V1 蓝，按 Ctrl+K。

只切 V1。左段为 [0,500)，右段为 [500,1600)。A1 仍是一整段 [0,1600)。保存后核对链接组，左段与整段声音还在同一组，右段没有链接。播放头仍在 500。编辑菜单写撤消，Ctrl+Z 一次恢复原来的链接片段。再点亮 A1，A2、A3 保持关。

本机图名为 timeline-b-konlyv1.png。尺寸 1945 × 938〔1296.67 × 625.33〕。

另见本机图 timeline-b-alltargets.png、timeline-b-v1target.png、timeline-b-krestored.png。

### PR-TIMELINE-037 对选中片段按 M

「pr:panel/timeline」、「pr:panel/markers」、「pr:menu/markers.add-marker」、「pr:menu/markers.edit-marker」、「pr:tool/selection」

V1、A1 互链，播放头第 500 帧。用选择工具点视频 (455,463)〔303.33,308.67〕，两段都有白框。保持时间轴焦点，切到英文输入，按 M。

V1 与 A1 底边同时出现绿色标记，时间标尺没有标记。保存核对，源视频、源音频和时间轴片段引用同一组标记，仅有一个标记项。序列没有这个标记。白框和播放头位置不变。先前中文输入状态下按 M 没看到标记，切到英文输入后再测。

本机图名为 timeline-b-mmfirst.png。尺寸 1945 × 938〔1296.67 × 625.33〕。

另见本机图 timeline-b-mselected.png、timeline-b-mfirst.png、timeline-b-msecond.png、markers-b-clip.png。

### PR-TIMELINE-038 同一帧再按 M

「pr:panel/timeline」、「pr:panel/markers」、「pr:menu/markers.add-marker」、「pr:menu/markers.edit-marker」

保持 037 的白框和标记，播放头在第 500 帧。保存后仍在时间轴上，英文输入状态下再按 M。

打开标记窗口，标题和灰色时间字段显示 00:00:20:00。名称为空且获得焦点，持续时间为 00:00:00:00。选注释和第一个绿色色块。按 Esc 关窗，片段标记仍保留。窗口完整尺寸与控件见[片段标记](clip-marker.md)。

本机图名为 timeline-b-mmfirst.png。尺寸 1945 × 938〔1296.67 × 625.33〕。

另见本机图 clip-marker.png。

### PR-TIMELINE-039 空选时按 M

「pr:panel/timeline」、「pr:panel/markers」、「pr:menu/markers.add-marker」、「pr:menu/markers.edit-marker」

V1 和 A1 上共用一个第 500 帧的片段标记。点上方空白 (677,372)〔451.33,248〕。时码跳到第 750 帧，英文输入下按 M，保存。跳回第 50 帧，移开鼠标。

第 750 帧的标记画在时间标尺上。片段第 500 帧的标记仍在。项目中序列和素材分别有一组标记，每组一个。面板同时显示第 500、750 帧的两行，详见[标记面板](markers.md)。

本机图名为 timeline-b-markstwo.png。尺寸 1945 × 938〔1296.67 × 625.33〕。

另见本机图 markers-b-both.png。

### PR-TIMELINE-040 独奏亮色

「pr:panel/timeline」

A1 高约 61.5〔41〕，M 和 S 均关。点 S (220,548)〔146.67,365.33〕。

A1 的 S 亮黄 #E9C700。纯色外沿约 36 × 35〔24 × 23.33〕。再点同一处关闭。

| 控件 | x | y | 宽 | 高 |
|---|---:|---:|---:|---:|
| A1 独奏亮底 | 134.67 | 353.33 | 24 | 23.33 |

本机图名为 timeline-b-solo.png。尺寸 1945 × 938〔1296.67 × 625.33〕。

### PR-TIMELINE-041 静音亮色

「pr:panel/timeline」

独奏已关闭。点 M (184,548)〔122.67,365.33〕。

A1 的 M 亮绿 #67DEA8。再点同一处关闭，M 与 S 的有色背景都消失。

| 控件 | x | y | 宽 | 高 |
|---|---:|---:|---:|---:|
| A1 静音亮底 | 110.67 | 353.33 | 24 | 23.33 |

本机图名为 timeline-b-mute.png。尺寸 1945 × 938〔1296.67 × 625.33〕。

另见本机图 timeline-b-smoff.png。

### PR-TIMELINE-042 展开所有轨道

「pr:panel/timeline」

时间轴有焦点。初始相邻分隔线上沿间距交替为 61 和 62〔约 41〕。按 Shift+=。另从右侧缩放条拉满的状态按同一组合键，保存核对。

三条视频、三条音频与混合轨的轨高字段均为 65。实际分隔线步距 97 或 98〔平均 65〕，含分隔线。视频分隔线 y 为 217、315、412、510〔144.67、210、274.67、340〕，音频轨间分隔线为 613、711、808〔408.67、474、538.67〕。轨道头多一行名称。

本机图名为 timeline-b-saved-expand.png。尺寸 1945 × 938〔1296.67 × 625.33〕。

另见本机图 timeline-b-expanded.png。

### PR-TIMELINE-043 最小化所有轨道

「pr:panel/timeline」

展开后，时间轴有焦点。英文输入状态下按 Shift+-。

含混合轨在内的七条轨均记录为 17。分隔线步距为 25 或 26〔平均 17〕。视频分隔线 y 为 433、459、484、510〔288.67、306、322.67、340〕，音频轨间为 541、567、592〔360.67、378、394.67〕。音视频分隔带仍为 y 510 到 518〔340 到 345.33〕。首次在中文输入状态下按组合键，0.48 秒后仍显示展开状态。

本机图名为 timeline-b-min-en.png。尺寸 1945 × 938〔1296.67 × 625.33〕。

另见本机图 timeline-b-minimal.png、timeline-b-minreturn.png。

### PR-TIMELINE-044 竖向缩放条的上限

「pr:panel/timeline」

所有轨道高度 17。拖右边视频条上圆柄，从 (1909,144)〔1272.67,96〕 下拉至 (1909,501)〔1272.67,334〕。再拖音频条下圆柄，从 (1909,883)〔1272.67,588.67〕 上拉到 (1909,526)〔1272.67,350.67〕。

视口只够露出 V1 与 A1 的一部分。保存后读到三条视频、三条音频和混合轨的轨高字段均为 476〔按缩放折算成物理高度约 714〕。实际圆柄在视频 y 463、496〔308.67、330.67〕，音频 y 533、565〔355.33、376.67〕附近停下。上限只证实于此面板尺寸和轨数。

本机图名为 timeline-b-saved-max.png。尺寸 1945 × 938〔1296.67 × 625.33〕。

另见本机图 timeline-b-vbar-max.png、timeline-b-abar-max.png。

### PR-TIMELINE-045 时码右拖

「pr:panel/timeline」

第 500 帧，时码为 00:00:20:00，片段未选。在时码 (87,60)〔58,40〕 按住左键约 0.16 秒，水平逐段拖动，每一站停约 0.19 秒。读数为相对按下点的累计位移→相对第 500 帧的帧差。

1〔0.67〕→0，2〔1.33〕→0，3〔2〕→0，4〔2.67〕→0，5〔3.33〕→0，6〔4〕→0，7〔4.67〕→0，8〔5.33〕→0，9〔6〕→0，10〔6.67〕→0，12〔8〕→0，15〔10〕→1，20〔13.33〕→5，30〔20〕→11，45〔30〕→21，60〔40〕→31，90〔60〕→51。松开后保存核对，播放头在第 551 帧。拖至 12〔8〕仍未动。30 到 90〔20 到 60〕这段走 40 帧。

本机图名为 timeline-b-right90.png。尺寸 133 × 42〔88.67 × 28〕。

另见本机图 timeline-b-right1.png、timeline-b-right2.png、timeline-b-right3.png、timeline-b-right4.png、timeline-b-right5.png、timeline-b-right6.png、timeline-b-right7.png、timeline-b-right8.png、timeline-b-right9.png、timeline-b-right10.png、timeline-b-right12.png、timeline-b-right15.png、timeline-b-right20.png、timeline-b-right30.png、timeline-b-right45.png、timeline-b-right60.png。

### PR-TIMELINE-046 时码左拖

「pr:panel/timeline」

第 500 帧，时码为 00:00:20:00，片段未选。在时码 (87,60)〔58,40〕 按住左键约 0.16 秒，水平逐段拖动，每一站停约 0.19 秒。读数为相对按下点的累计位移→相对第 500 帧的帧差。

-2〔-1.33〕→0，-5〔-3.33〕→-1，-6〔-4〕→-2，-7〔-4.67〕→-2，-8〔-5.33〕→-3，-10〔-6.67〕→-4，-15〔-10〕→-8，-30〔-20〕→-18，-60〔-40〕→-38。松开后保存核对，播放头在第 462 帧。左移 5〔3.33〕首见减 1 帧。30 到 60〔20 到 40〕这段减 20 帧。

本机图名为 timeline-b-left-60.png。尺寸 133 × 42〔88.67 × 28〕。

另见本机图 timeline-b-left-2.png、timeline-b-left-5.png、timeline-b-left-6.png、timeline-b-left-7.png、timeline-b-left-8.png、timeline-b-left-10.png、timeline-b-left-15.png、timeline-b-left-30.png。

### PR-TIMELINE-047 逐像素复查

「pr:panel/timeline」

第 500 帧，时码为 00:00:20:00，片段未选。在时码 (87,60)〔58,40〕 按住左键约 0.16 秒，水平逐段拖动，每一站停约 0.19 秒。读数为相对按下点的累计位移→相对第 500 帧的帧差。

2〔1.33〕→1，5〔3.33〕→3，8〔5.33〕→5，11〔7.33〕→7，12〔8〕→7，13〔8.67〕→8，14〔9.33〕→9，15〔10〕→9，16〔10.67〕→10，17〔11.33〕→11，18〔12〕→11，19〔12.67〕→12，20〔13.33〕→13，21〔14〕→13，22〔14.67〕→14，23〔15.33〕→15，24〔16〕→15，25〔16.67〕→16，26〔17.33〕→17，27〔18〕→17，28〔18.67〕→18，29〔19.33〕→19，30〔20〕→19，60〔40〕→39。松开后保存核对，播放头在第 539 帧。第二次向右拖仅 2〔1.33〕就加了 1 帧。三次拖动进入稳定段都约为每 1.5〔1〕像素一帧，逐点可见一帧占一或两个物理像素。起拖阈值没量准。

本机图名为 timeline-b-fine60.png。尺寸 133 × 42〔88.67 × 28〕。

另见本机图 timeline-b-fine2.png、timeline-b-fine5.png、timeline-b-fine8.png、timeline-b-fine11.png、timeline-b-fine12.png、timeline-b-fine13.png、timeline-b-fine14.png、timeline-b-fine15.png、timeline-b-fine16.png、timeline-b-fine17.png、timeline-b-fine18.png、timeline-b-fine19.png、timeline-b-fine20.png、timeline-b-fine21.png、timeline-b-fine22.png、timeline-b-fine23.png、timeline-b-fine24.png、timeline-b-fine25.png、timeline-b-fine26.png、timeline-b-fine27.png、timeline-b-fine28.png、timeline-b-fine29.png、timeline-b-fine30.png。

### PR-TIMELINE-048 焦点在时间轴，主键区输入数字

「pr:panel/timeline」

第 500 帧。英文输入。单击时间轴标签 (97,21)〔64.67,14〕，不点时码。按主键区 1、2、3，间隔约 0.13 秒。

时码仍为蓝色 00:00:20:00。没有白色输入框。按 Esc 后保存，仍为第 500 帧。中文输入下另试同样的数字，输入后也未见白框。

本机图名为 timeline-b-latin123-typed.png。尺寸 1945 × 938〔1296.67 × 625.33〕。

另见本机图 timeline-b-direct123.png。

### PR-TIMELINE-049 小键盘数字和 Tab

「pr:panel/timeline」

同上。依次按小键盘 1、2、3。重新从第 500 帧做一次，输入后按 Tab。

直接弹出白底输入框，左侧蓝字 123。Tab 关闭白框，扳手出现蓝色焦点框，时码退回 00:00:20:00，保存仍为第 500 帧。另一次用主键区 Enter，约 0.42 秒时屏显第 11 帧，保存读到 15，不能据此确定提交目标。

| 控件 | x | y | 宽 | 高 |
|---|---:|---:|---:|---:|
| 时码输入框 | 19.33 | 26.67 | 168 | 23.33 |

本机图名为 timeline-b-pad123-typed.png。尺寸 1945 × 938〔1296.67 × 625.33〕。

另见本机图 timeline-b-padtab.png、timeline-b-tabafter.png、timeline-b-pad123-ok.png。

### PR-TIMELINE-050 不足一秒的持续时间

「pr:panel/timeline」、「pr:panel/program-monitor」、「pr:menu/markers.mark-in」、「pr:menu/markers.mark-out」

清空序列入出点，英文输入。将时间轴时码设为第 12 帧，按 I。再设为第 19 帧，按 O。

节目监视器右侧持续时间完整显示 00:00:00:08，出点帧算在内。时、分、秒均保留两位 0。左侧当前时间为 00:00:00:19。

本机图名为 timeline-b-shortmarked.png。尺寸 1945 × 938〔1296.67 × 625.33〕。

另见本机图 program-monitor-b-shortmarked.png。

## 粘贴的选中状态和跨切点过渡

25 fps，V1、A1 有两对互链片段，区间为 [0,800)、[800,1600)，分别取同一个源的前半和后半。V1、A1 为目标，两轨同步锁定、链接选择与吸附开启。没有序列入出点。时间轴左上在屏幕 (823,1120)〔548.67,746.67〕。区间右端不含。过渡范围和片段位置由保存后的新项目核对，范围按最近帧记。处在当前缩放下截取的拖动提示单独列出。下文点位先给 150% 实测物理像素，〔〕内为 100% 像素。表格为 100% 像素。

### PR-TIMELINE-051 复制两段后在片尾粘贴

「pr:panel/timeline」、「pr:menu/edit.copy」、「pr:menu/edit.paste」、「pr:tool/selection」、「pr:menu/edit.undo」

播放头在第 1600 帧。从 V2 空白 (426,367)〔284,244.67〕 拖到 V1 (837,478)〔558,318.67〕 框选两段。按 Ctrl+C。点空白 (711,353)〔474,235.33〕 取消选中，按 Ctrl+V。

粘贴出两对新的链接片段 [1600,2400)、[2400,3200)。两对新片段在 V1、A1 都有白框，两对原片段都没白框。新片段各自互链，各自源入点为 0、800。播放头停在尾后边界第 3200 帧。编辑菜单中撤消、清除、波纹删除均亮，重做灰。

本机图名为 timeline-b-pairpaste.png。尺寸 1945 × 938〔1296.67 × 625.33〕。

另见本机图 timeline-b-pairsel.png、timeline-b-pairbefore.png。

### PR-TIMELINE-052 媒体不足时按 Esc

「pr:panel/timeline」、「pr:menu/sequence.apply-video-transition」、「pr:menu/edit.undo」

沿用 051。第 1600 帧处，左片段已用到源尾，右片段从源首帧开始。点空白 (705,346)〔470,230.67〕 清空选择，将播放头放在 1600。按 Ctrl+D，加默认视频过渡。在[媒体不足提示](transition-handles.md)上按 Esc。

提示消失，但 V1 已加上 [1588,1613) 的交叉溶解，切点前 12 帧、后 13 帧。A1 没有增加过渡。播放头仍在 1600。按一次 Ctrl+Z 移除过渡。

本机图名为 timeline-b-notenoughesc.png。尺寸 1945 × 938〔1296.67 × 625.33〕。

另见本机图 timeline-b-notenough.png、transition-handles.png。

### PR-TIMELINE-053 媒体不足时点确定

「pr:panel/timeline」、「pr:menu/sequence.apply-video-transition」、「pr:menu/edit.undo」

撤销刚才的过渡，原四段保留。仍在 1600 按 Ctrl+D，这次点提示右下的确定。

同样写入 V1 的 [1588,1613)。两次保存的起止点与对齐值完全一致。提示只有一个确定按钮。Ctrl+Z 一次也能移除。

本机图名为 timeline-b-acceptWarning.png。尺寸 1945 × 938〔1296.67 × 625.33〕。

另见本机图 timeline-b-acceptUndo.png、transition-handles-ok.png。

### PR-TIMELINE-054 只复制带跨切点过渡的左段

「pr:panel/timeline」、「pr:menu/edit.copy」、「pr:menu/edit.paste」、「pr:tool/selection」、「pr:menu/sequence.apply-video-transition」、「pr:menu/edit.undo」

把播放头移到第 800 帧，Ctrl+D 在 V1 加入 [788,813) 的交叉溶解，没有弹窗。将播放头移到 3200。点左段 (509,461)〔339.33,307.33〕，只选中第一对互链音视频。Ctrl+C 后点空白 (872,353)〔581.33,235.33〕，再按 Ctrl+V。

新片段 [3200,4000) 的音视频均有白框，播放头到 4000。整个序列仍只有原切点上的一处视频过渡。新片段没有过渡，源入点为 0。一次 Ctrl+Z 移除新片段，播放头回到 3200，原过渡保留。

本机图名为 timeline-b-singlePaste.png。尺寸 1945 × 938〔1296.67 × 625.33〕。

另见本机图 timeline-b-validCross.png、timeline-b-singleCross.png。

### PR-TIMELINE-055 过渡两端的鼠标指针

「pr:panel/timeline」、「pr:tool/selection」

撤销 054 后，播放头移回 800。连按四次主键区加号所在键放大，约 7.35〔4.90〕像素一帧。沿 y 477〔318〕每次 1〔0.67〕物理像素横移，分别扫两端。

过渡两侧画有相向三角和边框，顶部写 Cross Dissolve。x 1021〔680.67〕仍是普通箭头，1022 至 1035〔681.33 至 690〕为左边修剪指针。1189 至 1204〔792.67 至 802.67〕为右边修剪指针，1205〔803.33〕恢复箭头。这组只测外侧边界，内侧还没量完。

本机图名为 timeline-b-edges.png。尺寸 1945 × 938〔1296.67 × 625.33〕。

另见本机图 timeline-b-crossZoom.png。

### PR-TIMELINE-056 向内拖左端

「pr:panel/timeline」、「pr:menu/sequence.apply-video-transition」、「pr:menu/edit.undo」、「pr:tool/selection」

居中过渡 [788,813)，25 帧，切点 800。从 (1023,477)〔682,318〕 拖到 (1060,477)〔706.67,318〕，右移 37〔24.67〕，不按修饰键。

拖动提示为 +00:00:00:04，持续时间 00:00:00:15。松开保存，过渡 [793,808)，左端右移 5 帧，右端左移 5 帧，长 15 帧。左右两段和音频都没有移动。播放头在 800。编辑菜单写撤消，Ctrl+Z 一次恢复。

本机图名为 timeline-b-trleft.png。尺寸 1945 × 938〔1296.67 × 625.33〕。

另见本机图 timeline-b-trleftmoving.png。

### PR-TIMELINE-057 向外拖右端

「pr:panel/timeline」、「pr:menu/sequence.apply-video-transition」、「pr:menu/edit.undo」、「pr:tool/selection」

恢复到 [788,813)。从 (1200,477)〔800,318〕 拖到 (1237,477)〔824.67,318〕，同样右移 37〔24.67〕。

提示为 +00:00:00:04，持续时间 00:00:01:09。松开保存，过渡 [783,818)，左端左移 5 帧，右端右移 5 帧，实际约 35 帧。拖动中的时长提示比按保存范围算出的时长少 1 帧。切点和播放头都仍在 800。Ctrl+Z 一次恢复。

本机图名为 timeline-b-trright.png。尺寸 1945 × 938〔1296.67 × 625.33〕。

另见本机图 timeline-b-trrightmoving.png。

## 短片段两边的过渡

25 fps，切点在 800。选择工具，V1/A1 为目标。用同一段连续素材再切出一段短片段，切点两侧有足够的源画面。没有片段白框。默认视频过渡是 25 帧的交叉溶解。所有区间都不含右边界，按最接近的整数帧记。JSON 另列保存的起止和切点偏移，单位为帧。以时间轴左上为原点。下文点位先给 150% 实测物理像素，〔〕内为 100% 像素。表格为 100% 像素。 拖动坐标以时间轴左上角为原点。

### PR-TIMELINE-058 10 帧片段，先加头部过渡

「pr:panel/timeline」、「pr:menu/sequence.apply-video-transition」、「pr:menu/edit.undo」、「pr:menu/sequence.add-edit」

V1、A1 在 800 已切开。移到 810 按 Ctrl+K，得到中段 [800,810)。再回到 800，按 Ctrl+D。

没有弹窗。V1 新过渡范围约 [788,810)，长 22 帧。前一段占 12 帧，中段只够用 10 帧。原片段边界不变。

本机图名为 timeline-b-tinyfirst.png。尺寸 1945 × 938〔1296.67 × 625.33〕。

另见本机图 timeline-b-shortgap.png。

### PR-TIMELINE-059 再加尾部过渡

「pr:panel/timeline」、「pr:menu/sequence.apply-video-transition」、「pr:menu/edit.undo」

中段已被头部过渡覆盖。移到 810 按 Ctrl+D。

原过渡 [788,810) 不动。新过渡为 [810,823)，只占后段 13 帧。Ctrl+Z 一次仅移除新过渡，再按一次移除原过渡。

本机图名为 timeline-b-tinysecond.png。尺寸 1945 × 938〔1296.67 × 625.33〕。

### PR-TIMELINE-060 10 帧片段，先加尾部过渡

「pr:panel/timeline」、「pr:menu/sequence.apply-video-transition」、「pr:menu/edit.undo」

撤销两处过渡，保留中段 [800,810)。在 810 按 Ctrl+D。

先加的过渡约 [800,823)，长 23 帧，向左只占中段 10 帧，向右占后段 13 帧。

本机图名为 timeline-b-tinyrev1.png。尺寸 1945 × 938〔1296.67 × 625.33〕。

### PR-TIMELINE-061 再加头部过渡

「pr:panel/timeline」、「pr:menu/sequence.apply-video-transition」、「pr:menu/edit.undo」

尾部过渡已占完整中段。在 800 按 Ctrl+D。

原过渡仍为 [800,823)，后加的头部过渡为 [788,800)，只占前段 12 帧。这组调换了先后顺序，仍由新过渡缩短。Ctrl+Z 每次撤销一个。

本机图名为 timeline-b-tinyrev2.png。尺寸 1945 × 938〔1296.67 × 625.33〕。

### PR-TIMELINE-062 换成 20 帧中段

「pr:panel/timeline」、「pr:menu/sequence.apply-video-transition」、「pr:menu/edit.undo」、「pr:menu/sequence.add-edit」

依次撤销新增的两处过渡和 810 的切分。在 820 按 Ctrl+K，回到 800 按 Ctrl+D。

中段是 [800,820)。虽然短于默认过渡的 25 帧，跨切点的两侧都放得下各自那部分。V1 写入完整 [788,813)。

本机图名为 timeline-b-midfirst.png。尺寸 1945 × 938〔1296.67 × 625.33〕。

### PR-TIMELINE-063 两处默认过渡只重叠一部分

「pr:panel/timeline」、「pr:menu/sequence.apply-video-transition」、「pr:menu/edit.undo」

头部过渡已占中段前 13 帧。到 820 按 Ctrl+D。移到 840，避开过渡再看。

第一处仍为 [788,813)。新过渡为 [814,833)，长 19 帧。两者之间留出约一帧的窄缝。保存的边界分别约为 813.00000027、814.00000024 帧。没有把剩下的 7 帧全部填满。

本机图名为 timeline-b-midsecond.png。尺寸 1945 × 938〔1296.67 × 625.33〕。

另见本机图 timeline-b-midboth.png。

### PR-TIMELINE-064 延长左边的过渡

「pr:panel/timeline」、「pr:menu/sequence.apply-video-transition」、「pr:menu/edit.undo」、「pr:tool/selection」

过渡为 [788,813) 和 [814,833)，播放头 840。把第一处的右端从 (1200,477)〔800,318〕 向右拖 62〔41.33〕到 (1262,477)〔841.33,318〕。

第一处只延长到 [787,814)，两端各延长约一帧，右端停在相邻过渡的左端。第二处保持 [814,833)，没有被推走。Ctrl+Z 一次复原。

本机图名为 timeline-b-meetleft.png。尺寸 1945 × 938〔1296.67 × 625.33〕。

另见本机图 timeline-b-meetleftmoving.png。

### PR-TIMELINE-065 延长右边的过渡

「pr:panel/timeline」、「pr:menu/sequence.apply-video-transition」、「pr:menu/edit.undo」、「pr:tool/selection」

恢复上述一帧空隙。把第二处的左端从 (1215,477)〔810,318〕 向左拖 62〔41.33〕到 (1153,477)〔768.67,318〕。

第二处只延长到 [813,834)，左端与第一处右端相接。第一处仍为 [788,813)。Ctrl+Z 一次复原。

本机图名为 timeline-b-meetright.png。尺寸 1945 × 938〔1296.67 × 625.33〕。

另见本机图 timeline-b-meetrightmoving.png。

### PR-TIMELINE-066 片尾只剩一段 20 帧的短片段

「pr:panel/timeline」、「pr:menu/sequence.apply-video-transition」、「pr:menu/edit.undo」、「pr:menu/edit.copy」、「pr:menu/edit.paste」

依次撤销过渡，保留 [800,820)。复制这对音视频，按 End 到尾部粘贴，得到 [3200,3220)。取消选择，跳到末端 3220，按 Ctrl+D。保存后把播放头退到 3200。

V1 只在片尾加单边交叉溶解，范围为 [3200,3220)，正好占满 20 帧。工程里只有出片段一侧，没有入片段。没有弹媒体不足提示，没有压到前一片段。序列总长仍为 3220 帧。

本机图名为 timeline-b-endonly.png。尺寸 1945 × 938〔1296.67 × 625.33〕。

另见本机图 timeline-b-midplain.png、timeline-b-tailselect.png、timeline-b-tailpaste.png、timeline-b-atend.png、timeline-b-endaway.png。

## 按键移动播放头和序列尾部边界

25 fps。时间轴面板有焦点，无选中项，不在输入框内。按反斜杠缩放到序列。V1、A1 为目标轨，四对链接片段首尾相接，切点在 800、1600、2400，最后一帧画面是 3199。其余轨道为空。以序列首帧为 0，每次按键后核对左上角时码和项目保存的位置。下文点位先给 150% 实测物理像素，〔〕内为 100% 像素。表格为 100% 像素。

### PR-TIMELINE-067 Right 从第 967 帧开始

「pr:panel/timeline」

播放头位于 00:00:38:17。按一次 Right。

到 00:00:38:18，第 968 帧。向前走 1 帧。

本机图名为 timeline-b-nav1.png。尺寸 1945 × 138〔1296.67 × 92〕。

另见本机图 timeline-b-fit4.png。

### PR-TIMELINE-068 Shift+Right 从第 968 帧开始

「pr:panel/timeline」

播放头位于 00:00:38:18。按一次 Shift+Right。

到 00:00:38:23，第 973 帧。向前走 5 帧。

本机图名为 timeline-b-nav2.png。尺寸 1945 × 138〔1296.67 × 92〕。

### PR-TIMELINE-069 Left 从第 973 帧开始

「pr:panel/timeline」

播放头位于 00:00:38:23。按一次 Left。

到 00:00:38:22，第 972 帧。退 1 帧。

本机图名为 timeline-b-nav3.png。尺寸 1945 × 138〔1296.67 × 92〕。

### PR-TIMELINE-070 Shift+Left 从第 972 帧开始

「pr:panel/timeline」

播放头位于 00:00:38:22。按一次 Shift+Left。

到 00:00:38:17，第 967 帧。退 5 帧，回到最初的位置。

本机图名为 timeline-b-nav4.png。尺寸 1945 × 138〔1296.67 × 92〕。

### PR-TIMELINE-071 Down 从第 967 帧开始

「pr:panel/timeline」

播放头位于 00:00:38:17。按一次 Down。

到 00:01:04:00，第 1600 帧。跳到第二个切点。

本机图名为 timeline-b-nav5.png。尺寸 1945 × 138〔1296.67 × 92〕。

### PR-TIMELINE-072 Up 从第 1600 帧开始

「pr:panel/timeline」

播放头位于 00:01:04:00。按一次 Up。

到 00:00:32:00，第 800 帧。当前切点不计，跳到前一个切点。

本机图名为 timeline-b-nav6.png。尺寸 1945 × 138〔1296.67 × 92〕。

### PR-TIMELINE-073 Shift+Up 从第 800 帧开始

「pr:panel/timeline」

播放头位于 00:00:32:00。按一次 Shift+Up。

到 00:00:00:00，第 0 帧。跳到序列开头。这组各轨的切点重合，没法区分非目标轨。

本机图名为 timeline-b-nav7.png。尺寸 1945 × 138〔1296.67 × 92〕。

### PR-TIMELINE-074 Shift+Down 从第 0 帧开始

「pr:panel/timeline」

播放头位于 00:00:00:00。按一次 Shift+Down。

到 00:00:32:00，第 800 帧。从头跳到第一个切点。

本机图名为 timeline-b-nav8.png。尺寸 1945 × 138〔1296.67 × 92〕。

### PR-TIMELINE-075 Home 从第 800 帧开始

「pr:panel/timeline」

播放头位于 00:00:32:00。按一次 Home。

到 00:00:00:00，第 0 帧。回到序列开头。

本机图名为 timeline-b-nav9.png。尺寸 1945 × 138〔1296.67 × 92〕。

### PR-TIMELINE-076 Left 从第 0 帧开始

「pr:panel/timeline」

播放头位于 00:00:00:00。按一次 Left。

到 00:00:00:00，第 0 帧。停在 0，不能继续往前退。

本机图名为 timeline-b-nav10.png。尺寸 1945 × 138〔1296.67 × 92〕。

### PR-TIMELINE-077 End 从第 0 帧开始

「pr:panel/timeline」

播放头位于 00:00:00:00。按一次 End。

到 00:02:08:00，第 3200 帧。落在最后一帧画面之后一帧。

本机图名为 timeline-b-nav11.png。尺寸 1945 × 138〔1296.67 × 92〕。

### PR-TIMELINE-078 Right 从第 3200 帧开始

「pr:panel/timeline」

播放头位于 00:02:08:00。按一次 Right。

到 00:02:08:01，第 3201 帧。越过序列尾部，仍能走 1 帧。

本机图名为 timeline-b-nav12.png。尺寸 1945 × 138〔1296.67 × 92〕。

### PR-TIMELINE-079 Shift+Right 从第 3201 帧开始

「pr:panel/timeline」

播放头位于 00:02:08:01。按一次 Shift+Right。

到 00:02:08:06，第 3206 帧。在尾外继续走 5 帧。

本机图名为 timeline-b-nav13.png。尺寸 1945 × 138〔1296.67 × 92〕。

### PR-TIMELINE-080 End 从第 3206 帧开始

「pr:panel/timeline」

播放头位于 00:02:08:06。按一次 End。

到 00:02:08:00，第 3200 帧。从尾外回到尾部边界。

本机图名为 timeline-b-nav14.png。尺寸 1945 × 138〔1296.67 × 92〕。

### PR-TIMELINE-081 Shift+Left 从第 3200 帧开始

「pr:panel/timeline」

播放头位于 00:02:08:00。按一次 Shift+Left。

到 00:02:07:20，第 3195 帧。退 5 帧至最后一段内。

本机图名为 timeline-b-nav15.png。尺寸 1945 × 138〔1296.67 × 92〕。

### PR-TIMELINE-082 Up 从第 3195 帧开始

「pr:panel/timeline」

播放头位于 00:02:07:20。按一次 Up。

到 00:01:36:00，第 2400 帧。跳到最后一段的起点。

本机图名为 timeline-b-nav16.png。尺寸 1945 × 138〔1296.67 × 92〕。

另见本机图 timeline-b-navend.png。

## 默认剪辑音量的两组补测

复核 006 的近似式。使用同一个自制 1 kHz 恒定音源，48 kHz 立体声，峰值约 −55 dBFS。25 fps，序列帧从 0 起，区间右端不含。第一个片段和第二个片段依次使用源的前后半，源帧号等于序列帧号。点位以屏幕左上角为原点。下文点位先给 150% 实测物理像素，〔〕内为 100% 像素。表格为 100% 像素。

在效果控件展开音量 / Volume。单击级别 / Level 的秒表 (91,893)〔60.67,595.33〕。改值时单击 (554,894)〔369.33,596〕，Ctrl+A，输入数字后按 Enter。保留默认的两个菱形关键帧。点时间轴空白取消选择，用 I、O 标出 125 帧，Ctrl+M。范围选源入点/出点，格式为波形音频，48 kHz、立体声、32 位浮点。每次只导出一段 5 秒 WAV。每段 240000 对采样，关键帧对应从 0 起算的样本 23040 和 215040。

固定 006 的 n = 2.2333，不再拟合。端点 dB 数为 d₀、d₁，振幅倍数 gᵢ = 10^(dᵢ/20)。预测 G(t) = ((1−t)·g₀^(1/n) + t·g₁^(1/n))^n。t 是两个关键帧之间的时间比例。表中预测值都换算成 dB。

实测值沿用 006 的 40 ms 窗。对每个内部帧 f，在源和输出分别取 [f×1920−960, f×1920+960) 的样本，输出端先减去导出入点对应的样本数。算输出与源的均方根比 g，再算 20 log₁₀(g)。检查中间 99 帧，不把跨端点的窗口算进误差。

表中“中心预测”直接使用中心帧时刻的 G。另算“同窗预测”，即逐采样用 G 乘源，再按实测窗口取均方根比。后者能区分帧内音量变化和公式偏差。两个声道逐窗相同。

### PR-TIMELINE-083 0 到 −40 dB

「pr:panel/timeline」、「pr:panel/effect-controls」、「pr:menu/file.export.media」

选中 V1、A1 的第 1 对链接片段 [0,800)，初始级别为 0.0 dB。在第 25 帧打开秒表，保留 0 dB。到第 125 帧设为 −40 dB。第 13 帧按 I，第 137 帧按 O，导出 [13,138)。返回后选回这一段，在第 75 帧看级别。

中点实测 −11.12301 dB，中心预测 −11.12325 dB。效果控件显示 −11.1 dB。第 20 和第 130 帧的稳定电平为 0、−40 dB。最大绝对偏差按中心预测为 0.012336 dB（第 124 帧），按同窗预测为 0.000802 dB（第 124 帧）。

| 序列帧 | t | 实测倍数 | 实测 dB | 中心预测 | 同窗预测 | 振幅直线 | 分贝直线 |
|---:|---:|---:|---:|---:|---:|---:|---:|
| 26 | 0.01 | 0.9806505 | -0.16971 | -0.17005 | -0.16984 | -0.08642 | -0.4 |
| 35 | 0.1 | 0.8155208 | -1.7713 | -1.77158 | -1.77132 | -0.9055 | -4.0 |
| 50 | 0.25 | 0.5771098 | -4.77483 | -4.77503 | -4.77468 | -2.46987 | -10.0 |
| 75 | 0.5 | 0.2778752 | -11.12301 | -11.12325 | -11.12257 | -5.93417 | -20.0 |
| 100 | 0.75 | 0.0931068 | -20.62037 | -20.62158 | -20.61979 | -11.78446 | -30.0 |
| 115 | 0.9 | 0.032135 | -29.86043 | -29.86482 | -29.86019 | -19.25147 | -36.0 |
| 124 | 0.99 | 0.0116142 | -38.70023 | -38.71257 | -38.70104 | -34.02294 | -39.6 |

此例支持 006。尾端变化快，帧中心和同窗预测在第 124 帧相差约 0.0115 dB。

本机图名为 timeline-b-cgain040.png。尺寸 1945 × 938〔1296.67 × 625.33〕。

另见本机图 timeline-b-cgain040range.png、export-media-cgain040.png、effect-controls-cgain040a.png、effect-controls-cgain040b.png、effect-controls-cgain040read.png。

### PR-TIMELINE-084 +6 到 −12 dB

「pr:panel/timeline」、「pr:panel/effect-controls」、「pr:menu/file.export.media」

选中 V1、A1 的第 2 对链接片段 [800,1600)，初始级别为 0.0 dB。在第 825 帧打开秒表，把第一个点改为 +6 dB。到第 925 帧设为 −12 dB。第 813 帧按 I，第 937 帧按 O，导出 [813,938)。返回后选回这一段，在第 875 帧看级别。

中点实测 −1.99262 dB，中心预测 −0.98304 dB。效果控件显示 −2.0 dB。第 820 和第 930 帧的稳定电平为 6、−12 dB。最大绝对偏差按中心预测为 1.171751 dB（第 857 帧），按同窗预测为 1.171908 dB（第 857 帧）。

| 序列帧 | t | 实测倍数 | 实测 dB | 中心预测 | 同窗预测 | 振幅直线 | 分贝直线 |
|---:|---:|---:|---:|---:|---:|---:|---:|
| 826 | 0.01 | 1.9519299 | 5.80928 | 5.88236 | 5.88246 | 5.92374 | 5.82 |
| 835 | 0.1 | 1.6157573 | 4.16752 | 4.79018 | 4.7903 | 5.20551 | 4.2 |
| 850 | 0.25 | 1.2171283 | 1.70673 | 2.82102 | 2.82116 | 3.85828 | 1.5 |
| 875 | 0.5 | 0.7950031 | -1.99262 | -0.98304 | -0.98283 | 1.00934 | -3.0 |
| 900 | 0.75 | 0.4809601 | -6.35782 | -5.7197 | -5.71935 | -3.25825 | -7.5 |
| 915 | 0.9 | 0.333324 | -9.54267 | -9.2396 | -9.23911 | -7.42005 | -10.2 |
| 924 | 0.99 | 0.2588468 | -11.73915 | -11.7056 | -11.70496 | -11.41693 | -11.82 |

此例推翻了对所有端点直接套用 006 的假设。和 006 同样下降 18 dB，但把它的中点 −6.98312 dB 整体加 6 dB，会比实测高约 1.01 dB。

**过 0 dB 的实测细节**。以 WAV 首样本为 0。逐样本与源对齐，左右声道在 [92864,93676) 连续 812 个采样时刻与源完全相等，约 16.92 ms。区间中 778 个源样本非零，余下的零样本本身不能判断增益。相邻两点 92863、93676 的增益分别为 +0.02996、−0.03005 dB。

**由这次读数推算的近似式**。正增益一侧可围绕 0 dB 镜像处理。令 D = 20 × 2.2333，x(d) = sign(d) × (1 − 10^(−|d|/D))。先算 x = (1−t)·x(d₀) + t·x(d₁)，再算 d = −sign(x) × D × log₁₀(1−|x|)。令 sign(0) = 0。两端均不高于 0 dB 时，式子化为 006。

这条分段式的中心预测在第 875 帧为 −1.99284 dB。仍按 99 帧同窗比较，最大偏差 0.002790 dB，在第 862 帧。若再将逐样本预测中 |d| < 0.03 的部分置为 0 dB，最大偏差降为 0.000192 dB。预计相等区间比实测早 4 个采样开始。阈值和分段式均为本例估算，未确认是软件内部实现。上升段、全正增益、静音端点、手调曲线和轨道音量待测。

本机图名为 timeline-b-cgain612.png。尺寸 1945 × 938〔1296.67 × 625.33〕。

另见本机图 timeline-b-cgain612range.png、export-media-cgain612.png、effect-controls-cgain612a.png、effect-controls-cgain612b.png、effect-controls-cgain612read.png。

## 在播放头处选择、按所选片段跳转

沿用 067 的四对链接片段，依次占 [0,800)、[800,1600)、[1600,2400)、[2400,3200)。V1 和 A1 是目标轨，链接选择开启。时间轴有焦点，未编辑文字。点击坐标相对于面板左上角。区间右端不含，白框由片段上下边沿核对。101 至 105 已用于面板布局，操作号从 100 续到 106。下文点位先给 150% 实测物理像素，〔〕内为 100% 像素。表格为 100% 像素。

### PR-TIMELINE-085 选播放头下的剪辑

「pr:panel/timeline」

第 967 帧，点 V2 空白取消选择。按一次 D。

只有第二对音视频出现白框，播放头不动。

本机图名为 timeline-b-dnone.png。尺寸 1945 × 938〔1296.67 × 625.33〕。

### PR-TIMELINE-086 再按 D

「pr:panel/timeline」

仍在第 967 帧，第二对已有白框。按一次 D。

第二对保留白框。再次按键没有取消选择。

本机图名为 timeline-b-drepeat.png。尺寸 1945 × 938〔1296.67 × 625.33〕。

### PR-TIMELINE-087 从段内选下一段

「pr:panel/timeline」

第 967 帧，点空白清除白框。按一次 Ctrl+Down。

跳到 1600，选中第三对。

本机图名为 timeline-b-ctrlsel0.png。尺寸 1945 × 938〔1296.67 × 625.33〕。

### PR-TIMELINE-088 从段头选下一段

「pr:panel/timeline」

第三对选中，播放头在它的第一帧 1600。按一次 Ctrl+Down。

跳到 2400，白框移至第四对。

本机图名为 timeline-b-ctrlsel1.png。尺寸 1945 × 938〔1296.67 × 625.33〕。

### PR-TIMELINE-089 从段头选上一段

「pr:panel/timeline」

选中第四对，播放头在 2400。按一次 Ctrl+Up。

跳到 1600，白框移至第三对。

本机图名为 timeline-b-ctrlsel2.png。尺寸 1945 × 938〔1296.67 × 625.33〕。

### PR-TIMELINE-090 已在所选片段首帧

「pr:panel/timeline」

选中第三对，播放头在 1600。按一次 Shift+Home。

仍在 1600，仍选第三对。

本机图名为 timeline-b-ctrlsel3.png。尺寸 1945 × 938〔1296.67 × 625.33〕。

### PR-TIMELINE-091 所选片段的最后一帧

「pr:panel/timeline」

选中第三对，播放头在 1600。按一次 Shift+End。

跳到 2399，距下一段起点还差一帧。第三对白框保留。

本机图名为 timeline-b-ctrlsel4.png。尺寸 1945 × 938〔1296.67 × 625.33〕。

### PR-TIMELINE-092 从中间到最后一帧

「pr:panel/timeline」

取消选择，回到 967，单击 V1 (789,474)〔526,316〕 选中第二对。按一次 Shift+End。

播放头到 1599，第二对白框保留。

本机图名为 timeline-b-onlyend.png。尺寸 1945 × 938〔1296.67 × 625.33〕。

### PR-TIMELINE-093 从尾帧回到首帧

「pr:panel/timeline」

仍选中第二对，播放头在 1599。按一次 Shift+Home。

播放头到 800，第二对白框保留。

本机图名为 timeline-b-onlyhome.png。尺寸 1945 × 938〔1296.67 × 625.33〕。

### PR-TIMELINE-094 跨过一段追加选择

「pr:panel/timeline」、「pr:tool/selection」

第二对已选，播放头在 800。按住 Shift 点 V1 第四段 (1512,474)〔1008,316〕，再松开 Shift。

第二和第四对都有白框，中间第三对没有。播放头不动。

本机图名为 timeline-b-multi0.png。尺寸 1945 × 938〔1296.67 × 625.33〕。

### PR-TIMELINE-095 跳到多选范围末帧

「pr:panel/timeline」

第二、第四对已选，播放头在 800。按一次 Shift+End。

停在最右所选片段的最后一帧 3199。两对白框保留。End 单独按下时到 3200，见 077。

本机图名为 timeline-b-multiend.png。尺寸 1945 × 938〔1296.67 × 625.33〕。

### PR-TIMELINE-096 跳到多选范围首帧

「pr:panel/timeline」

第二、第四对已选，播放头在 3199。按一次 Shift+Home。

停在最左所选片段的第一帧 800。两对白框保留。

本机图名为 timeline-b-multihome.png。尺寸 1945 × 938〔1296.67 × 625.33〕。

### PR-TIMELINE-097 以播放头位置替换多选

「pr:panel/timeline」

选中第二、第四对，输入时码跳到两者之间的第 1800 帧。按一次 D。

只有第三对出现白框，第二和第四对失去白框，播放头不动。

本机图名为 timeline-b-multiselectd.png。尺寸 1945 × 938〔1296.67 × 625.33〕。

### PR-TIMELINE-098 播放头在切点

「pr:panel/timeline」

取消选择，跳到 800。按一次 D。

选中右侧第二对，左侧第一对没有白框。播放头不动。

本机图名为 timeline-b-dseam.png。尺寸 1945 × 938〔1296.67 × 625.33〕。

### PR-TIMELINE-099 在切点标记剪辑

「pr:panel/timeline」、「pr:menu/markers.mark-clip」

第 800 帧，第二对选中，没有序列入出点。按一次 X。

序列入点为 800，出点包含第 1599 帧，保存范围 [800,1600)。白框、播放头不动。

本机图名为 timeline-b-xseam.png。尺寸 1945 × 938〔1296.67 × 625.33〕。

### PR-TIMELINE-100 尾部边界没有剪辑

「pr:panel/timeline」

清除入出点和选择，跳到 3200。按一次 D。

没有白框。播放头仍在 3200。

本机图名为 timeline-b-dend.png。尺寸 1945 × 938〔1296.67 × 625.33〕。

### PR-TIMELINE-106 尾部边界标记剪辑

「pr:panel/timeline」、「pr:menu/markers.mark-clip」

第 3200 帧，无选中片段，没有序列入出点。按一次 X。

没有写入入点或出点，也未选中末段，播放头不动。

本机图名为 timeline-b-xend.png。尺寸 1945 × 938〔1296.67 × 625.33〕。

## 目标轨和非目标轨的切点

沿用 085 的四对链接片段。除特别说明外，V1、A1 均解锁，其他轨为空且不是目标。以时间轴面板左上角为原点，V1 目标按钮点 (110,447)〔73.33,298〕，A1 点 (110,546)〔73.33,364〕。区间右端不含。JSON 的 trackItems 按轨列出每段的序列起点、序列结束边界、源入点、链接组号。组号只在同一次保存内比较。下文点位先给 150% 实测物理像素，〔〕内为 100% 像素。表格为 100% 像素。

### PR-TIMELINE-107 只开 V1 时选播放头下的剪辑

「pr:panel/timeline」

点 A1 关掉它的目标按钮。第 967 帧，无白框。按一次 D。

只有第二段视频有白框，链接的音频没有白框。播放头不动。

本机图名为 timeline-b-vonlyd.png。尺寸 1945 × 938〔1296.67 × 625.33〕。

### PR-TIMELINE-108 只选视频后选下一段

「pr:panel/timeline」

仍只有 V1 是目标，第 967 帧，白框只在第二段视频上。按一次 Ctrl+Down。

跳到第三段起点 1600。第三段视频和声音都有白框，A1 目标按钮仍灰。

本机图名为 timeline-b-vonlynext.png。尺寸 1945 × 938〔1296.67 × 625.33〕。

### PR-TIMELINE-109 仅 V1 是目标时切所有轨道

「pr:panel/timeline」、「pr:menu/sequence.add-edit-to-all-tracks」、「pr:menu/edit.undo」

V1 亮，A1 灰。清空选择，播放头放在 2000。按 Ctrl+Shift+K。

V1、A1 同时在 2000 切开。左右两对各自互链，[1600,2000) 和 [2000,2400) 的源入点分别是 0 和 400。对照 036，Ctrl+K 在只开 V1 时不会切声音。一次 Ctrl+Z 恢复原来的四对链接片段。

本机图名为 timeline-b-vonlycut.png。尺寸 1945 × 938〔1296.67 × 625.33〕。

另见本机图 timeline-b-vonlycutundo.png。

### PR-TIMELINE-110 关掉全部目标后按 D

「pr:panel/timeline」

再点 V1，所有目标按钮都灰。第 967 帧，无白框。按一次 D。

第二对音视频都有白框。两轨的目标按钮保持灰色。播放头不动。

本机图名为 timeline-b-zerod.png。尺寸 1945 × 938〔1296.67 × 625.33〕。

### PR-TIMELINE-111 关掉全部目标后标记剪辑

「pr:panel/timeline」、「pr:menu/markers.mark-clip」

所有目标按钮都灰，第 967 帧，第二对已选。按一次 X。

写入序列区间 [800,1600)，白框保持，播放头留在 967。

本机图名为 timeline-b-zerox.png。尺寸 1945 × 938〔1296.67 × 625.33〕。

### PR-TIMELINE-112 关掉全部目标后按下方向键

「pr:panel/timeline」

清除入出点和选择。目标全关，播放头在 967。按一次 Down。

跳到 1600，未选中任何片段。

本机图名为 timeline-b-zerodown.png。尺寸 1945 × 938〔1296.67 × 625.33〕。

### PR-TIMELINE-113 关掉全部目标后跳到任意轨道切点

「pr:panel/timeline」

仍无目标，回到 967。按一次 Shift+Down。

同样跳到 1600，没有白框。

本机图名为 timeline-b-zeroany.png。尺寸 1945 × 938〔1296.67 × 625.33〕。

### PR-TIMELINE-114 没有目标轨时切所有轨道

「pr:panel/timeline」、「pr:menu/sequence.add-edit-to-all-tracks」、「pr:menu/edit.undo」

所有目标按钮保持灰色。清空选择，播放头放在 2000。按 Ctrl+Shift+K。

音视频均切开。切点两侧各为独立的链接对，和 109 完全相同。一次 Ctrl+Z 恢复原来的四对链接片段。

本机图名为 timeline-b-zerocut.png。尺寸 1945 × 938〔1296.67 × 625.33〕。

另见本机图 timeline-b-zerocutundo.png。

### PR-TIMELINE-115 只开 A1 时按 D

「pr:panel/timeline」

只点亮 A1 目标按钮，第 967 帧，无白框。按一次 D。

白框仅在第二段声音上，视频未选中。播放头不动。

本机图名为 timeline-b-aonlyd.png。尺寸 1945 × 938〔1296.67 × 625.33〕。

### PR-TIMELINE-116 只选声音后选上一段

「pr:panel/timeline」

A1 是唯一目标，第二段声音有白框，播放头在 967。按一次 Ctrl+Up。

跳到 0，第一段视频和声音均有白框。V1 目标按钮仍灰。

本机图名为 timeline-b-aonlyprev.png。尺寸 1945 × 938〔1296.67 × 625.33〕。

### PR-TIMELINE-117 全部目标关闭时的 Ctrl+K

「pr:panel/timeline」、「pr:menu/sequence.add-edit」、「pr:menu/edit.undo」

把 V1、A1 都关掉，目标列没有蓝色按钮。清空选择，播放头放在 2000。按 Ctrl+K。

两轨都在 2000 切开，左右两对分别链接。和 114 的 Ctrl+Shift+K 得到同一组区间。一次 Ctrl+Z 恢复原来的四对链接片段。

本机图名为 timeline-b-zerok.png。尺寸 1945 × 938〔1296.67 × 625.33〕。

另见本机图 timeline-b-zerokundo.png。

### PR-TIMELINE-118 只开 V1，制造一个声音轨上没有的切点

「pr:panel/timeline」、「pr:menu/sequence.add-edit」

恢复到四对片段。只打开 V1 目标，播放头在 2000，无选中项。按 Ctrl+K。

画面分成 [1600,2000) 与 [2000,2400)。声音仍是 [1600,2400)，只与左画面链接。右画面没有链接。保留此切点继续测 119 至 124。

本机图名为 timeline-b-onek.png。尺寸 1945 × 938〔1296.67 × 625.33〕。

### PR-TIMELINE-119 越过非目标视频切点

「pr:panel/timeline」

把 V1 目标关掉，只打开 A1。播放头在 1890，未选择片段。按一次 Down。

跳到 2400，略过只在画面上的 2000。

本机图名为 timeline-b-aedge.png。尺寸 1945 × 938〔1296.67 × 625.33〕。

### PR-TIMELINE-120 前进到任意轨切点

「pr:panel/timeline」

仍只有 A1 是目标，播放头回到 1890。按一次 Shift+Down。

停在 2000，命中 V1 的切点。

本机图名为 timeline-b-anyedge.png。尺寸 1945 × 938〔1296.67 × 625.33〕。

### PR-TIMELINE-121 倒退时越过非目标视频切点

「pr:panel/timeline」

仍只有 A1 是目标，播放头在 2100。按一次 Up。

退到 1600，略过 2000。

本机图名为 timeline-b-aback.png。尺寸 1945 × 938〔1296.67 × 625.33〕。

### PR-TIMELINE-122 倒退到任意轨切点

「pr:panel/timeline」

仍只有 A1 是目标，播放头回到 2100。按一次 Shift+Up。

退到 2000，命中 V1 切点。

本机图名为 timeline-b-anyback.png。尺寸 1945 × 938〔1296.67 × 625.33〕。

### PR-TIMELINE-123 只按声音的范围标记

「pr:panel/timeline」、「pr:menu/markers.mark-clip」

第 2100 帧，无白框。仅 A1 是目标。声音从 1600 开始，右侧画面从 2000 开始。按一次 X。

入点 1600，出点包含 2399，得到整段声音的范围。播放头不动，无白框。

本机图名为 timeline-b-ashortx.png。尺寸 1945 × 938〔1296.67 × 625.33〕。

### PR-TIMELINE-124 两轨起点不同时标记

「pr:panel/timeline」、「pr:menu/markers.mark-clip」、「pr:menu/markers.clear-in-and-out」

用标记菜单清除入点和出点，再打开 V1 目标。V1 和 A1 均为目标，播放头仍放在 2100。按一次 X。

范围 [2000,2400)，左端比 123 晚 400 帧。未自动选中片段。本例只区分起点，两个右端相同。

本机图名为 timeline-b-bothshortx.png。尺寸 1945 × 938〔1296.67 × 625.33〕。

### PR-TIMELINE-125 撤销序列标记和切点，第 1 步

「pr:panel/timeline」、「pr:menu/edit.undo」、「pr:menu/markers.clear-in-and-out」

124 后从标记菜单清除入点和出点，把播放头放到 2000。按 Ctrl+Z 一次。

撤销清除，恢复 [2000,2400)。视频切点保留。播放头仍在 2000。

本机图名为 timeline-b-onekundo.png。尺寸 1945 × 938〔1296.67 × 625.33〕。

### PR-TIMELINE-126 撤销序列标记和切点，第 2 步

「pr:panel/timeline」、「pr:menu/edit.undo」、「pr:menu/markers.mark-clip」

仍有 [2000,2400)。展开编辑菜单，看到“撤消”，收起菜单。按 Ctrl+Z 一次。

撤销 124 的 X。入点和出点一起消失。视频切点保留。播放头仍在 2000。

本机图名为 timeline-b-undoiostep2.png。尺寸 1945 × 938〔1296.67 × 625.33〕。

### PR-TIMELINE-127 撤销序列标记和切点，第 3 步

「pr:panel/timeline」、「pr:menu/edit.undo」、「pr:menu/markers.clear-in-and-out」

两点均空。展开编辑菜单，看到“撤消”，收起菜单。按 Ctrl+Z 一次。

撤销 124 之前的清除，恢复 123 的 [1600,2400)。视频切点保留。播放头仍在 2000。

本机图名为 timeline-b-undoiostep3.png。尺寸 1945 × 938〔1296.67 × 625.33〕。

### PR-TIMELINE-128 撤销序列标记和切点，第 4 步

「pr:panel/timeline」、「pr:menu/edit.undo」、「pr:menu/markers.mark-clip」

仍有 [1600,2400)。展开编辑菜单，看到“撤消”，收起菜单。按 Ctrl+Z 一次。

撤销 123 的 X。两点再次一起消失。视频切点保留。播放头仍在 2000。

本机图名为 timeline-b-undoiostep4.png。尺寸 1945 × 938〔1296.67 × 625.33〕。

### PR-TIMELINE-129 撤销序列标记和切点，第 5 步

「pr:panel/timeline」、「pr:menu/edit.undo」、「pr:menu/sequence.add-edit」

入出点均空，V1 在 2000 仍有切点。展开编辑菜单，看到“撤消”，收起菜单。按 Ctrl+Z 一次。

撤销 118 的 Ctrl+K。画面接回 [1600,2400)，重新与整段声音链接。两次标记剪辑、两次清除和一次切分各占一步。目标轨切换和移动播放头没有插入额外的撤销步骤。播放头仍在 2000。

本机图名为 timeline-b-undoiostep5.png。尺寸 1945 × 938〔1296.67 × 625.33〕。

## 锁定声音轨与关闭视频输出

沿用 085 的四对链接片段。目标 V1、A1 都亮，链接选择开启，焦点在时间轴。点位以面板左上角为原点。下文点位先给 150% 实测物理像素，〔〕内为 100% 像素。表格为 100% 像素。

### PR-TIMELINE-130 选中链接对以后锁定 A1

「pr:panel/timeline」、「pr:tool/selection」、「pr:menu/sequence.linked-selection」

第 967 帧，点 V1 的第二段 (789,474)〔526,316〕，音视频都有白框。点 A1 开锁图标 (77,564)〔51.33,376〕。

A1 白框消失，V1 白框保留。A1 目标按钮仍是蓝底，轨号变暗。闭锁图标底色 #4B4B4B，按钮区域约 36 × 37〔24 × 24.67〕。片段上出现向右上倾斜的线。深青底 #004B67 上，线芯 #4A4A4A，横向每 12〔8〕像素重复。播放头不动。

| 控件 | x | y | 宽 | 高 |
|---|---:|---:|---:|---:|
| A1 锁定前后变化区 | 38.67 | 364.67 | 24 | 24.67 |

本机图名为 timeline-b-alock.png。尺寸 1945 × 938〔1296.67 × 625.33〕。

### PR-TIMELINE-131 在链接声音被锁时单击视频

「pr:panel/timeline」、「pr:tool/selection」、「pr:menu/sequence.linked-selection」

清除选择，A1 仍锁定。单击 V1 第二段 (789,474)〔526,316〕。

第二段视频有白框，锁住的声音不跟选。

本机图名为 timeline-b-alockvideoclick.png。尺寸 1945 × 938〔1296.67 × 625.33〕。

### PR-TIMELINE-132 单击锁定片段

「pr:panel/timeline」、「pr:tool/selection」、「pr:menu/sequence.linked-selection」

保留第二段视频白框。单击 A1 第二段内的斜线区 (891,595)〔594,396.67〕。

视频白框也消失。没有选中 A1 片段。

本机图名为 timeline-b-alockaudioclick.png。尺寸 1945 × 938〔1296.67 × 625.33〕。

### PR-TIMELINE-133 锁定后按 D

「pr:panel/timeline」

A1 已锁，V1、A1 目标都蓝。第 967 帧，无白框。按一次 D。

只有第二段视频出现白框。

本机图名为 timeline-b-alockd.png。尺寸 1945 × 938〔1296.67 × 625.33〕。

### PR-TIMELINE-134 锁定后全选

「pr:panel/timeline」、「pr:menu/edit.select-all」

A1 仍锁，第二段视频有白框。按一次 Ctrl+A。

V1 四段都有白框，A1 四段均无白框。

本机图名为 timeline-b-alockall.png。尺寸 1945 × 938〔1296.67 × 625.33〕。

### PR-TIMELINE-135 锁定轨和切所有轨道

「pr:panel/timeline」、「pr:menu/sequence.add-edit-to-all-tracks」、「pr:menu/edit.undo」

锁定 A1，V1 和 A1 都是目标。清空选择，播放头放在 2000。按 Ctrl+Shift+K。

仅 V1 切开，整段 A1 保持 [1600,2400)。V1 左段仍与 A1 链接，右段无链接。一次 Ctrl+Z 恢复原来的四对链接片段。

本机图名为 timeline-b-alockk.png。尺寸 1945 × 938〔1296.67 × 625.33〕。

另见本机图 timeline-b-alockkundo.png。

### PR-TIMELINE-136 解锁 A1

「pr:panel/timeline」

撤销切分，回到 967，无白框。再次点击 A1 锁 (77,564)〔51.33,376〕。

斜线消失，按钮恢复开锁，两个目标都亮，没有自动选中片段。

本机图名为 timeline-b-aunlock.png。尺寸 1945 × 938〔1296.67 × 625.33〕。

### PR-TIMELINE-137 关闭 V1 输出

「pr:panel/timeline」

第 967 帧，无选择，V1、A1 都解锁。点 V1 的眼睛 (183,461)〔122,307.33〕。

图标变成带斜线的眼睛，按钮有灰底。轨上视频仍可见，片段区与重新打开输出后的截图一致。没有锁定斜线或白框，目标 V1 仍蓝。

| 控件 | x | y | 宽 | 高 |
|---|---:|---:|---:|---:|
| V1 输出开关变化区 | 110.67 | 284 | 24 | 24 |

本机图名为 timeline-b-vhide.png。尺寸 1945 × 938〔1296.67 × 625.33〕。

### PR-TIMELINE-138 选中关闭输出的视频

「pr:panel/timeline」、「pr:tool/selection」、「pr:menu/sequence.linked-selection」

V1 输出关闭，其余同 137。点第二段视频 (789,474)〔526,316〕。

第二对音视频都有白框。

本机图名为 timeline-b-hiddenclick.png。尺寸 1945 × 938〔1296.67 × 625.33〕。

### PR-TIMELINE-139 输出关闭后按 D

「pr:panel/timeline」

清空选择，V1 输出仍关闭，播放头在 967。按一次 D。

第二段视频和声音同时出现白框。

本机图名为 timeline-b-vhided.png。尺寸 1945 × 938〔1296.67 × 625.33〕。

### PR-TIMELINE-140 关闭画面输出后切开

「pr:panel/timeline」、「pr:menu/sequence.add-edit」、「pr:menu/edit.undo」

V1 输出关闭，两轨都是目标。清空选择，播放头放在 2000。按 Ctrl+K。

音视频均切开，切点两侧各自成对链接。一次 Ctrl+Z 恢复原来的四对链接片段。

本机图名为 timeline-b-vhidek.png。尺寸 1945 × 938〔1296.67 × 625.33〕。

另见本机图 timeline-b-vhidekundo.png。

### PR-TIMELINE-141 重新打开轨道输出

「pr:panel/timeline」

撤销切分，回到第 967 帧。再点一次 V1 眼睛 (183,461)〔122,307.33〕。

眼睛图标的斜线和灰底消失，轨上仍为原来的四段，无选中项。

本机图名为 timeline-b-vshow.png。尺寸 1945 × 938〔1296.67 × 625.33〕。

## 取消链接、重新链接和撤销

V1、A1 是目标轨，未锁定，链接选择开启。第 967 帧，第二段占 [800,1600)。剪辑菜单与保存后的链接组逐次核对。原点在时间轴面板左上角。下文点位先给 150% 实测物理像素，〔〕内为 100% 像素。表格为 100% 像素。

### PR-TIMELINE-142 从选中的视频解除链接

「pr:panel/timeline」、「pr:menu/clip.link」、「pr:menu/sequence.linked-selection」

点 V1 第二段 (789,474)〔526,316〕，整对有白框。剪辑菜单中取消链接可用，编组、取消编组灰。按一次 Ctrl+L。

两段的链接组均清空。视频保留白框，声音白框消失。两段位置、源入点和播放头不动。此时剪辑菜单仍写取消链接，但已灰。

本机图名为 timeline-b-unlink.png。尺寸 1945 × 938〔1296.67 × 625.33〕。

### PR-TIMELINE-143 再选失去链接的画面

「pr:panel/timeline」、「pr:menu/clip.link」、「pr:menu/sequence.linked-selection」、「pr:tool/selection」

沿用 142。点空白，再点 V1 第二段 (789,474)〔526,316〕。

重新选中视频，声音没有白框。取消链接仍灰。

本机图名为 timeline-b-unlinkclick.png。尺寸 1945 × 938〔1296.67 × 625.33〕。

### PR-TIMELINE-144 重新链接同一段声音

「pr:panel/timeline」、「pr:menu/clip.link」、「pr:menu/sequence.linked-selection」、「pr:menu/clip.group」

按住 Shift 点下方第二段声音 (789,593)〔526,395.33〕。松开 Shift。剪辑菜单里链接、编组可用，取消编组灰。按一次 Ctrl+L。

画面、声音都有白框，重新归入同一个链接组。菜单变为取消链接，编组灰。

本机图名为 timeline-b-relink.png。尺寸 1945 × 938〔1296.67 × 625.33〕。

### PR-TIMELINE-145 从声音选回链接对

「pr:panel/timeline」、「pr:menu/clip.link」、「pr:menu/sequence.linked-selection」、「pr:tool/selection」

保持刚才的链接关系。点空白，再点 A1 第二段 (789,593)〔526,395.33〕。

画面和声音都选中。

本机图名为 timeline-b-linkclick.png。尺寸 1945 × 938〔1296.67 × 625.33〕。

### PR-TIMELINE-146 撤销刚才的重新链接

「pr:panel/timeline」、「pr:menu/clip.link」、「pr:menu/sequence.linked-selection」、「pr:menu/edit.undo」

两段均有白框，编辑菜单写撤消。按一次 Ctrl+Z。

两段依旧都有白框。保存后两段均没有链接组，重新链接只占一步撤销。这时只看白框无法判断还是否链接。

本机图名为 timeline-b-linkundo.png。尺寸 1945 × 938〔1296.67 × 625.33〕。

### PR-TIMELINE-147 再撤销最初的取消链接

「pr:panel/timeline」、「pr:menu/clip.link」、「pr:menu/sequence.linked-selection」、「pr:menu/edit.undo」

两段有白框，链接组为空。按一次 Ctrl+Z。

第二对恢复到原来的同一链接组。四对片段的区间、源入点与链接关系和 142 前一致。

本机图名为 timeline-b-unlinkundo.png。尺寸 1945 × 938〔1296.67 × 625.33〕。

## 禁用片段和跨段编组

沿用 085 的四对链接片段，第 967 帧。输出开启，轨道未锁定，链接选择和 V1、A1 目标都开。点位以时间轴面板左上角为原点。下文点位先给 150% 实测物理像素，〔〕内为 100% 像素。表格为 100% 像素。

### PR-TIMELINE-148 关闭一对片段的启用勾选

「pr:panel/timeline」、「pr:menu/clip.enable」

英文输入，点第二段视频 (789,474)〔526,316〕 选中整对。剪辑 › 启用有勾。按一次 Shift+E。

勾消失，视频和声音都变暗，二者仍有白框。视频、音频的静音标志均写入。选中状态下视频和声音各取 x 951〔634〕、y 471、561〔314、374〕。底色均从 #005576 变成 #00222F。轨道输出和链接关系不变。

本机图名为 timeline-b-flipenable.png。尺寸 1945 × 938〔1296.67 × 625.33〕。

### PR-TIMELINE-149 点禁用片段

「pr:panel/timeline」、「pr:menu/clip.enable」、「pr:tool/selection」

保持第二对禁用。点空白，再点第二段视频 (789,474)〔526,316〕。

两段仍可选中，启用无勾，取消链接可用。

本机图名为 timeline-b-offclick.png。尺寸 1945 × 938〔1296.67 × 625.33〕。

### PR-TIMELINE-150 撤销禁用

「pr:panel/timeline」、「pr:menu/clip.enable」、「pr:menu/edit.undo」

第二对仍有白框，编辑菜单写撤消。按一次 Ctrl+Z。

两段一起恢复原底色，启用重新有勾。保存后两个静音标志均消失。

本机图名为 timeline-b-flipundo.png。尺寸 1945 × 938〔1296.67 × 625.33〕。

### PR-TIMELINE-151 两对不相邻片段的菜单

「pr:panel/timeline」、「pr:menu/clip.group」、「pr:menu/clip.ungroup」、「pr:tool/selection」

没有白框。点第二段视频 (789,474)〔526,316〕，再按 Shift 点第四段视频 (1512,474)〔1008,316〕。

第二、第四对都选中。剪辑菜单中编组可用，取消编组灰。

本机图名为 timeline-b-groupbase.png。尺寸 1945 × 938〔1296.67 × 625.33〕。

### PR-TIMELINE-152 编组两对链接片段

「pr:panel/timeline」、「pr:menu/clip.group」、「pr:menu/clip.ungroup」

保持 151 的选择。按一次 Ctrl+G。

四个片段保留白框。编组变灰，取消编组可用。原来的两对音视频仍各自链接，第三对未加入。

本机图名为 timeline-b-groupapply.png。尺寸 1945 × 938〔1296.67 × 625.33〕。

### PR-TIMELINE-153 单击组内的一个成员

「pr:panel/timeline」、「pr:menu/clip.group」、「pr:menu/clip.ungroup」、「pr:tool/selection」

保留编组。点空白，再点第二段视频 (789,474)〔526,316〕。

第二和第四对一起有白框。第三对仍没有白框。

本机图名为 timeline-b-groupclick.png。尺寸 1945 × 938〔1296.67 × 625.33〕。

### PR-TIMELINE-154 越过编组和链接单选视频

「pr:panel/timeline」、「pr:menu/clip.group」、「pr:menu/clip.ungroup」、「pr:tool/selection」、「pr:menu/clip.link」

仍为同一组，先点空白。按住 Alt 点第四段视频 (1512,474)〔1008,316〕 后松开 Alt。

只有第四段视频有白框，声音和第二对都不跟选。剪辑菜单中取消链接灰，取消编组仍可用。

本机图名为 timeline-b-groupalt.png。尺寸 1945 × 938〔1296.67 × 625.33〕。

### PR-TIMELINE-155 解除编组

「pr:panel/timeline」、「pr:menu/clip.group」、「pr:menu/clip.ungroup」

点空白，再单击第四段视频，选回整组。按一次 Ctrl+Shift+G。

原组的四个片段仍有白框。编组变可用，取消编组灰。

本机图名为 timeline-b-groupremove.png。尺寸 1945 × 938〔1296.67 × 625.33〕。

### PR-TIMELINE-156 取消编组后点击同一处

「pr:panel/timeline」、「pr:menu/clip.group」、「pr:menu/clip.ungroup」、「pr:tool/selection」

保持解除编组后的片段位置。点空白，再点第四段视频 (1512,474)〔1008,316〕。

仅第四对有白框，声音仍跟选。

本机图名为 timeline-b-groupafter.png。尺寸 1945 × 938〔1296.67 × 625.33〕。

### PR-TIMELINE-157 撤销解除编组

「pr:panel/timeline」、「pr:menu/clip.group」、「pr:menu/clip.ungroup」、「pr:menu/edit.undo」

只有第四对有白框。编辑菜单写撤消。按一次 Ctrl+Z。

取消编组恢复可用，但现有白框只在第四对上。

本机图名为 timeline-b-groupundo.png。尺寸 1945 × 938〔1296.67 × 625.33〕。

### PR-TIMELINE-158 确认组已恢复

「pr:panel/timeline」、「pr:menu/clip.group」、「pr:menu/clip.ungroup」、「pr:tool/selection」

刚撤销解除编组。点空白，再点第二段视频 (789,474)〔526,316〕。

第二、第四对又同时选中。

本机图名为 timeline-b-groupcheck.png。尺寸 1945 × 938〔1296.67 × 625.33〕。

### PR-TIMELINE-159 再撤销最初的编组

「pr:panel/timeline」、「pr:menu/clip.group」、「pr:menu/clip.ungroup」、「pr:menu/edit.undo」

第二、第四对已选。按一次 Ctrl+Z。

两对仍有白框。保存后的片段起止点、源入点和链接组回到编组前。

本机图名为 timeline-b-groupundoend.png。尺寸 1945 × 938〔1296.67 × 625.33〕。

## 视频与音频的间隙长度不同

起点与 085 相同。两条轨道都启用、未锁、同步锁定开，V1、A1 都是目标，播放头在 450。区间右端不含。点位以时间轴面板左上角为原点。下文点位先给 150% 实测物理像素，〔〕内为 100% 像素。表格为 100% 像素。

### PR-TIMELINE-160 选择要单独移除的视频

「pr:panel/timeline」、「pr:tool/selection」

没有选中项，第二对仍链接。按住 Alt 点第二段视频 (789,474)〔526,316〕，再松开 Alt。

只有 V1 第二段出现白框。

本机图名为 timeline-b-gjustv.png。尺寸 1945 × 938〔1296.67 × 625.33〕。

### PR-TIMELINE-161 只删第二段画面

「pr:panel/timeline」、「pr:menu/edit.clear」

V1 第二段有白框。按 Delete。

只移除画面。V1 留下 [800,1600) 的间隙，A1 原位保留第二段，失去链接。后段不动。

本机图名为 timeline-b-gremovev.png。尺寸 1945 × 938〔1296.67 × 625.33〕。

### PR-TIMELINE-162 删除第三对

「pr:panel/timeline」、「pr:menu/edit.clear」

留着 161 的间隙。点第三段视频 (1161,474)〔774,316〕 后按 Delete。

第三段画面和声音一起消失。V1 空 [800,2400)，A1 空 [1600,2400)。最后一对仍从 2400 开始。

本机图名为 timeline-b-gremoveav.png。尺寸 1945 × 938〔1296.67 × 625.33〕。

### PR-TIMELINE-163 序列 的下一处间隙

「pr:panel/timeline」、「pr:menu/sequence.go-to-gap.next-in-sequence」

两轨都是目标。无白框，从 450 开始。按 Shift+;，执行序列 › 转到间隔 › 序列中下一段。

到 1600，即两轨共同空出的区间的左端。没有选中片段。

本机图名为 timeline-b-gseqright.png。尺寸 1945 × 938〔1296.67 × 625.33〕。

### PR-TIMELINE-164 序列 的上一处间隙

「pr:panel/timeline」、「pr:menu/sequence.go-to-gap.previous-in-sequence」

两轨都是目标。无白框，从 2690 开始。按 Ctrl+Shift+;，执行序列 › 转到间隔 › 序列中上一段。

到 1600，即两轨共同空出的区间的左端。没有选中片段。

本机图名为 timeline-b-gseqleft.png。尺寸 1945 × 938〔1296.67 × 625.33〕。

### PR-TIMELINE-165 V1 的下一处间隙

「pr:panel/timeline」、「pr:menu/sequence.go-to-gap.next-in-track」

只点亮目标 V1。无白框，从 450 开始。点序列 › 转到间隔 › 轨道中下一段。

到 800，即V1 空白区间的左端。没有选中片段。

本机图名为 timeline-b-gvright.png。尺寸 1945 × 938〔1296.67 × 625.33〕。

### PR-TIMELINE-166 V1 的上一处间隙

「pr:panel/timeline」、「pr:menu/sequence.go-to-gap.previous-in-track」

只点亮目标 V1。无白框，从 2690 开始。点序列 › 转到间隔 › 轨道中上一段。

到 800，即V1 空白区间的左端。没有选中片段。

本机图名为 timeline-b-gvleft.png。尺寸 1945 × 938〔1296.67 × 625.33〕。

### PR-TIMELINE-167 A1 的下一处间隙

「pr:panel/timeline」、「pr:menu/sequence.go-to-gap.next-in-track」

只点亮目标 A1。无白框，从 450 开始。点序列 › 转到间隔 › 轨道中下一段。

到 1600，即A1 空白区间的左端。没有选中片段。

本机图名为 timeline-b-garight.png。尺寸 1945 × 938〔1296.67 × 625.33〕。

### PR-TIMELINE-168 A1 的上一处间隙

「pr:panel/timeline」、「pr:menu/sequence.go-to-gap.previous-in-track」

只点亮目标 A1。无白框，从 2690 开始。点序列 › 转到间隔 › 轨道中上一段。

到 1600，即A1 空白区间的左端。没有选中片段。

本机图名为 timeline-b-galeft.png。尺寸 1945 × 938〔1296.67 × 625.33〕。

### PR-TIMELINE-169 封闭不同长度的间隙

「pr:panel/timeline」、「pr:menu/sequence.close-gap」

恢复 V1、A1 目标。取消选择，回到第 450 帧。点序列 › 封闭间隙。

两轨最后一对从 [2400,3200) 前移到 [1600,2400)，源入点仍为 800。只有两轨共同空出的 800 帧被去掉。V1 还空 [800,1600)，下方的声音没有移动。播放头仍在 450。

本机图名为 timeline-b-gclose.png。尺寸 1945 × 938〔1296.67 × 625.33〕。

### PR-TIMELINE-170 撤销封闭间隙

「pr:panel/timeline」、「pr:menu/edit.undo」

保持 169 的两轨状态。编辑菜单写撤消。按 Ctrl+Z。

最后一对回到 2400。V1 与 A1 的间隙均恢复。

本机图名为 timeline-b-gundo.png。尺寸 1945 × 938〔1296.67 × 625.33〕。

### PR-TIMELINE-171 选中 V1 的空白

「pr:panel/timeline」

两轨间隙都在，播放头在 450。单击 V1 空白 (789,474)〔526,316〕。

只有 V1 的 [800,2400) 由 #1D1D1D 变为 #E2E2E2，另一轨空白不变。播放头不动。

| 控件 | x | y | 宽 | 高 |
|---|---:|---:|---:|---:|
| 间隙亮区 | 446 | 276 | 479.33 | 64 |

本机图名为 timeline-b-ggapclick.png。尺寸 1945 × 938〔1296.67 × 625.33〕。

### PR-TIMELINE-172 对选中间隙按 Delete

「pr:panel/timeline」、「pr:menu/edit.clear」

仅 V1 的空白变亮。按 Delete。

最后一对左移 800 帧，落在 [1600,2400)。V1 仍空 [800,1600)，下方有声音。与 169 的片段起止点相同。

本机图名为 timeline-b-ggapdel.png。尺寸 1945 × 938〔1296.67 × 625.33〕。

### PR-TIMELINE-173 撤销从 V1 删除间隙

「pr:panel/timeline」、「pr:menu/edit.undo」

接上一步。按 Ctrl+Z 一次。

最后一对回到 2400，两条间隙均恢复。

本机图名为 timeline-b-ggapdelundo.png。尺寸 1945 × 938〔1296.67 × 625.33〕。

### PR-TIMELINE-174 选中 A1 的空白

「pr:panel/timeline」

两轨间隙都在，播放头在 450。单击 A1 空白 (1161,592)〔774,394.67〕。

只有 A1 的 [1600,2400) 由 #1D1D1D 变为 #E2E2E2，另一轨空白不变。播放头不动。

| 控件 | x | y | 宽 | 高 |
|---|---:|---:|---:|---:|
| 间隙亮区 | 686 | 345.33 | 239.33 | 63.33 |

本机图名为 timeline-b-gsclick.png。尺寸 1945 × 938〔1296.67 × 625.33〕。

### PR-TIMELINE-175 对选中间隙按 Delete

「pr:panel/timeline」、「pr:menu/edit.clear」

仅 A1 的空白变亮。按 Delete。

最后一对左移 800 帧，落在 [1600,2400)。A1 已无间隙，V1 仍空 [800,1600)。与 169 的片段起止点相同。

本机图名为 timeline-b-gsdel.png。尺寸 1945 × 938〔1296.67 × 625.33〕。

### PR-TIMELINE-176 撤销从 A1 删除间隙

「pr:panel/timeline」、「pr:menu/edit.undo」

接上一步。按 Ctrl+Z 一次。

最后一对回到 2400，两条间隙均恢复。

本机图名为 timeline-b-gsdelundo.png。尺寸 1945 × 938〔1296.67 × 625.33〕。

### PR-TIMELINE-177 再撤销删除第三对

「pr:panel/timeline」、「pr:menu/edit.undo」

取消选择，保留两条间隙。按 Ctrl+Z 一次。

第三对回到 [1600,2400)。V1 还空 [800,1600)，A1 已连续。

本机图名为 timeline-b-gundoav.png。尺寸 1945 × 938〔1296.67 × 625.33〕。

### PR-TIMELINE-178 最后撤销单独删除画面

「pr:panel/timeline」、「pr:menu/edit.undo」

第二段只剩声音。再按 Ctrl+Z。

V1 第二段回到原位、恢复和下方声音的链接。回到最初的四对连续片段。

本机图名为 timeline-b-gundov.png。尺寸 1945 × 938〔1296.67 × 625.33〕。
