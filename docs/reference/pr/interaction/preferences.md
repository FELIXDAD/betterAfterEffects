# 首选项 / Preferences

Premiere 26.0.2.2 · Windows 11 x64 · 简体中文 · 2026-12-27。共 24 项。查看左栏 20 项中的 16 页。AI 模型、云媒体下载、协作、媒体分析与转录未进。原有 16 条是当前配置。新增标签预设实测仅在窗口内预览，点取消退出并复核原配置。

各项关联 「pr:menu/edit.preferences.general」、「pr:menu/edit.preferences.appearance」、「pr:menu/edit.preferences.audio」、「pr:menu/edit.preferences.audio-hardware」、「pr:menu/edit.preferences.auto-save」、「pr:menu/edit.preferences.color」、「pr:menu/edit.preferences.control-surface」、「pr:menu/edit.preferences.graphics」、「pr:menu/edit.preferences.labels」、「pr:menu/edit.preferences.media」、「pr:menu/edit.preferences.media-cache」、「pr:menu/edit.preferences.memory」、「pr:menu/edit.preferences.playback」、「pr:menu/edit.preferences.plugins」、「pr:menu/edit.preferences.timeline」、「pr:menu/edit.preferences.trim」。详见 [preferences.json](preferences.json)。

## 布局

常规页左侧是 20 行分类，步距 24。右侧启动时显示主页，打开项目时显示打开对话框。素材箱双击在当前处打开，另两个下拉框为新选项卡和新窗口。项目双击打开新选项卡，配合 Alt 打开新窗口。下方九个勾框都开，丰富提示向右缩进 20。帮助与重置在左下，确定与取消在右下。

标题栏高约 30，正文汉字墨高约 11.33。标题底 #F3F3F3，正文底 #1D1D1D，焦点线 #4096F3。

屏幕 3840 × 2160，系统缩放 150%。按可见外框量取，左上为原点。换算到 100% 时除以 1.5。字号记录可见墨高，软件内部字号没看清。

## 复测

| 编号 | 初态和动作 | 结果 | 150% 宽 × 高 | 100% 宽 × 高 | 本机图名 |
|---|---|---|---|---|---|
| PR-PREFERENCES-101 | 25 fps 序列有三条视频轨、三条音频轨。播放头在 00:00:15:20，选中 V1/A1 的第二对链接片段。从编辑 › 首选项 › 常规打开。 | 无可调边框。右下角向内 2、5、9、13 物理像素（1.33、3.33、6、8.67）均未命中缩放边。只有一种实测尺寸。 | 1395 × 1094 | 930 × 729.33 | preferences.png |
| PR-PREFERENCES-102 | 首选项已打开。点左栏第 2 项外观。 | 外观有最暗、深色、浅色三块示意图。本机最暗被白色边框圈起。无障碍色彩对比度开关在下方，当前关。 | 1395 × 1094 | 930 × 729.33 | preferences-appearance.png |
| PR-PREFERENCES-103 | 首选项已打开。点左栏第 4 项音频。 | 自动匹配时间 1.000 秒，5.1 混音为前置加后置环绕，大幅音量调整 6 dB。接着九个开关依次开、开、开、关、开、关、关、开、关。自动关键帧优化中线性细化开，最小时间间隔关，20 毫秒灰。编辑后文件位置选原始媒体旁边。 | 1395 × 1094 | 930 × 729.33 | preferences-audio.png |
| PR-PREFERENCES-104 | 首选项已打开。点左栏第 5 项音频硬件。 | 设备类型、默认输入、默认输出、时钟、等待时间、采样率从上到下排列。等待时间 40 毫秒，采样率 44100 Hz。设置按钮在分隔线下。底部是输出映射，两行端口各有左右声道选择。 | 1395 × 1094 | 930 × 729.33 | preferences-hardware.png |
| PR-PREFERENCES-105 | 首选项已打开。点左栏第 6 项自动保存。 | 本地自动保存开，间隔 5 分钟，最多 10 个项目版本，同时保存当前项目已勾。上方本地组与下方协作组分开。未操作云端、团队或浏览入口。 | 1395 × 1094 | 930 × 729.33 | preferences-auto-save.png |
| PR-PREFERENCES-106 | 首选项已打开。点左栏第 9 项颜色。 | 上方显示颜色设置组中显示色彩管理和扩展动态范围监控都没勾。下方提示其他参数在 Lumetri 颜色的设置页。 | 1395 × 1094 | 930 × 729.33 | preferences-color.png |
| PR-PREFERENCES-107 | 首选项已打开。点左栏第 10 项操纵面板。 | 设备类型表是空的。右下编辑、添加、移除三项中，仅添加亮。 | 1395 × 1094 | 930 × 729.33 | preferences-control-surface.png |
| PR-PREFERENCES-108 | 首选项已打开。点左栏第 11 项图形。 | 文本、形状、隐藏字幕三组。合字和智能引用开，印地语数字关。段落从左至右，文本与形状都是斜接、限制 2.5、平头。字体字段在文本组底部。隐藏字幕仅限等宽字体已勾。 | 1395 × 1094 | 930 × 729.33 | preferences-graphics.png |
| PR-PREFERENCES-109 | 首选项已打开。点左栏第 12 项标签。 | 左侧 16 行名称和色块，色块 60 × 24，行距 36。右侧八个默认类别。下方标签颜色预设标为已修改，本页颜色不应当成出厂值。详见下表。 | 1395 × 1094 | 930 × 729.33 | preferences-labels.png |
| PR-PREFERENCES-110 | 首选项已打开。点左栏第 13 项媒体。 | 前四行依次为 25.00 fps、使用媒体源、从 0 开始、无缩放。导入时包含字幕开，启用代理关。生成文件自动刷新开，间隔 60 秒。底部硬件加速解码和编码都开。 | 1395 × 1094 | 930 × 729.33 | preferences-media.png |
| PR-PREFERENCES-111 | 首选项已打开。点左栏第 15 项媒体缓存。 | 文件位置和数据库位置分组。管理区有三种清理策略。按时间清理旁显示 90 天，按大小清理选中且显示 43 GB。未按删除或浏览。 | 1395 × 1094 | 930 × 729.33 | preferences-cache.png |
| PR-PREFERENCES-112 | 首选项已打开。点左栏第 16 项内存。 | 总量、保留给其他应用、可供多款应用使用的内存分三行。中间的保留值为蓝色，单位 GB。其余空间留空。 | 1395 × 1094 | 930 × 729.33 | preferences-memory.png |
| PR-PREFERENCES-113 | 首选项已打开。点左栏第 17 项回放。 | 预卷 3 秒，过卷 2 秒，多帧 5 帧。暂停编码队列和外部传输勾选。主音频设备和偏移在上，回放设备列表在下，列表为设备、视频流、偏移、音频流、设置五列。后台停用视频输出已勾。 | 1395 × 1094 | 930 × 729.33 | preferences-playback.png |
| PR-PREFERENCES-114 | 首选项已打开。点左栏第 18 项增效工具。 | UXP 增效工具一组，开发人员模式未勾，下方说明改变将在重新启动后生效。 | 1395 × 1094 | 930 × 729.33 | preferences-plugins.png |
| PR-PREFERENCES-115 | 首选项已打开。点左栏第 19 项时间轴。 | 视频过渡 25 帧，音频过渡 1.00 秒，静帧 5.00 秒。自动滚屏为页面滚动，鼠标滚动为水平。四类默认音频轨道均选使用文件。下方八项中第 3、5、6、8 项勾选，包括播到末尾后再播放时回到开头。这是设置读数，播放行为另测。 | 1395 × 1094 | 930 × 729.33 | preferences-timeline.png |
| PR-PREFERENCES-116 | 首选项已打开。点左栏第 20 项修剪。 | 大修剪偏移分两行，分别为 5 帧、100 音频时间单位。无修饰键选择滚动和波纹修剪关。允许当前工具改变已选编辑点的修剪类型开。移动重叠剪辑关，子项灰。最下方循环选项关。 | 1395 × 1094 | 930 × 729.33 | preferences-trim.png |

## 初始窗口控件

| 控件或区域 | x | y | 宽 | 高 |
|---|---:|---:|---:|---:|
| 分类列表 | 21.33 | 50 | 210 | 622 |
| 1 常规 | 23.33 | 51.33 | 206 | 24 |
| 2 外观 | 23.33 | 75.33 | 206 | 24 |
| 3 AI 模型 | 23.33 | 99.33 | 206 | 24 |
| 4 音频 | 23.33 | 123.33 | 206 | 24 |
| 5 音频硬件 | 23.33 | 147.33 | 206 | 24 |
| 6 自动保存 | 23.33 | 171.33 | 206 | 24 |
| 7 云媒体下载 | 23.33 | 195.33 | 206 | 24 |
| 8 协作 | 23.33 | 219.33 | 206 | 24 |
| 9 颜色 | 23.33 | 243.33 | 206 | 24 |
| 10 操纵面板 | 23.33 | 267.33 | 206 | 24 |
| 11 图形 | 23.33 | 291.33 | 206 | 24 |
| 12 标签 | 23.33 | 315.33 | 206 | 24 |
| 13 媒体 | 23.33 | 339.33 | 206 | 24 |
| 14 媒体分析与转录 | 23.33 | 363.33 | 206 | 24 |
| 15 媒体缓存 | 23.33 | 387.33 | 206 | 24 |
| 16 内存 | 23.33 | 411.33 | 206 | 24 |
| 17 回放 | 23.33 | 435.33 | 206 | 24 |
| 18 增效工具 | 23.33 | 459.33 | 206 | 24 |
| 19 时间轴 | 23.33 | 483.33 | 206 | 24 |
| 20 修剪 | 23.33 | 507.33 | 206 | 24 |
| 启动 | 325.33 | 50 | 140 | 24 |
| 打开项目 | 325.33 | 86 | 140 | 24 |
| 素材箱组 | 251.33 | 128.67 | 657.33 | 123.33 |
| 双击素材箱 | 325.33 | 146 | 140 | 24 |
| 组合双击 | 325.33 | 182 | 140 | 24 |
| Alt 双击素材箱 | 325.33 | 218 | 140 | 24 |
| 项目组 | 251.33 | 270.67 | 657.33 | 87.33 |
| 双击项目 | 325.33 | 288 | 140 | 24 |
| Alt 双击项目 | 325.33 | 324 | 140 | 24 |
| 事件指示器 | 251.33 | 376 | 12 | 12 |
| 工具提示 | 251.33 | 400 | 12 | 12 |
| 丰富提示 | 271.33 | 424 | 12 | 12 |
| 工作区重置警告 | 251.33 | 448 | 12 | 12 |
| 项目加载错误 | 251.33 | 472 | 12 | 12 |
| 兼容性 | 251.33 | 496 | 12 | 12 |
| 标签前缀 | 251.33 | 520 | 12 | 12 |
| 跟踪器预览 | 251.33 | 544 | 12 | 12 |
| GPU 界面渲染 | 251.33 | 568 | 12 | 12 |
| 帮助 | 21.33 | 684 | 42 | 24 |
| 重置 | 75.33 | 684 | 60 | 24 |
| 确定 | 794 | 684 | 53.33 | 24 |
| 取消 | 855.33 | 684 | 53.33 | 24 |

上表已折算到 100%。JSON 另列每张图的字形和图标范围、分隔线及主要色值。亮笔画相邻时会合并，不能据此推算点击热区。

## 标签页原配置（已修改）

本机已修改的配置。取色块内部颜色，不含灰边。首块左上角 (403.33, 74.67)。

| 标签 | 色样 | 对应类型 |
|---|---|---|
| Violet | #3E0AAE | 视频 |
| Iris | #004B67 | 影片 |
| Caribbean | #2A5507 | 音频 |
| Lavender | #751187 | 静止图像 |
| Cerulean | #05555B | — |
| Forest | #3D4A00 | 序列 |
| Rose | #8C0235 | 动态链接 |
| Mango | #893A04 | 素材箱、字幕 |
| Purple | #6100B7 | — |
| Blue | #122D9A | — |
| Teal | #014E45 | — |
| Magenta | #840D58 | — |
| Tan | #6F5A45 | — |
| Green | #0D5D27 | — |
| Brown | #5D3B06 | — |
| Yellow | #6F6619 | — |

## 标签 / Labels 内置预设

从编辑 › 首选项 › 标签直接打开。切换预设后逐行点色块，读拾色器的 RGB，并对照十六进制值。退出拾色器，最后点首选项的取消。原始界面配置保留在上节。坐标以窗口可见外沿左上角为原点。下文点位先给 150% 实测物理像素，〔〕内为 100% 像素。

预设中的标签名可能重复。按预设内 1 至 16 的行号查找，RGB 取拾色器中 R、G、B 三个整数，另核对十六进制。素材分配读取本机选择该预设后右侧八个下拉里的勾。没有重置本机首选项，未测全新用户配置。

### PR-PREFERENCES-117 标签颜色预设 / Label Color Presets

「pr:menu/edit.preferences.labels」

标签页打开，当前是默认（修改）。点标签颜色预设 (1086,938)〔724,625.33〕。

四行依次为默认（修改）、经典、充满活力、可编辑。第一行有勾。行中心在下拉框内 y=24、60、96、132〔16、40、64、88〕。只从下拉选择。没有按旁边的重置、保存、导入或删除。

本机图名为 preferences-c-lpreset.png。尺寸 300 × 156〔200 × 104〕。

另见本机图 preferences-c-lorig.png。

### PR-PREFERENCES-118 标签默认值 / Label Defaults

「pr:menu/edit.preferences.labels」

首选项仍为本机修改过的状态。点影片（音频和视频）右侧 (1085,132)〔723.33,88〕。

右侧按八种素材逐行选择。影片下拉列出本页的 16 个标签，Iris 有勾。顺序与左侧色块相同。行距 36〔24〕。按 Esc 收起，没有选新值。

本机图名为 preferences-c-lassign.png。尺寸 210 × 588〔140 × 392〕。

### PR-PREFERENCES-119 经典的 16 个标签和素材分配

「pr:menu/edit.preferences.labels」

标签页处于默认（修改）。打开预设列表，点列表内 (150,60)〔100,40〕。逐个点色块中心 x=651〔434〕，第一个 y=129〔86〕，以后每行向下 54〔36〕。每次读数后按 Esc 退出拾色器。

16 个色块中心与拾色器 RGB 逐项相同。第 1、9 行同名为紫色。视频的勾在第 1 行。按预设内的行号区分。

本机图名为 preferences-c-lp-classic.png。尺寸 1395 × 1094〔930 × 729.33〕。

另见本机图 preferences-c-menu-classic.png、preferences-c-pick-classic-01.png、preferences-c-pick-classic-02.png、preferences-c-pick-classic-03.png、preferences-c-pick-classic-04.png、preferences-c-pick-classic-05.png、preferences-c-pick-classic-06.png、preferences-c-pick-classic-07.png、preferences-c-pick-classic-08.png、preferences-c-pick-classic-09.png、preferences-c-pick-classic-10.png、preferences-c-pick-classic-11.png、preferences-c-pick-classic-12.png、preferences-c-pick-classic-13.png、preferences-c-pick-classic-14.png、preferences-c-pick-classic-15.png、preferences-c-pick-classic-16.png。

| 序号 | 界面名 | R | G | B | 十六进制 | 标签默认值 |
|---:|---|---:|---:|---:|---|---|
| 1 | 紫色 | 166 | 144 | 224 | #A690E0 | 视频 |
| 2 | 光圈 | 114 | 154 | 204 | #729ACC | 影片（音频和视频） |
| 3 | 加勒比海蓝色 | 41 | 214 | 152 | #29D698 | 音频 |
| 4 | 淡紫色 | 227 | 132 | 227 | #E384E3 | 静止图像 |
| 5 | 天蓝色 | 47 | 191 | 222 | #2FBFDE | — |
| 6 | 森林绿色 | 81 | 184 | 88 | #51B858 | 序列 |
| 7 | 玫瑰红 | 247 | 111 | 164 | #F76FA4 | Adobe Dynamic Link |
| 8 | 芒果黄色 | 237 | 166 | 59 | #EDA63B | 素材箱、字幕 |
| 9 | 紫色 | 151 | 0 | 151 | #970097 | — |
| 10 | 蓝色 | 60 | 60 | 255 | #3C3CFF | — |
| 11 | 深青色 | 0 | 128 | 128 | #008080 | — |
| 12 | 洋红色 | 231 | 50 | 231 | #E732E7 | — |
| 13 | 棕黄色 | 206 | 193 | 149 | #CEC195 | — |
| 14 | 绿色 | 29 | 112 | 33 | #1D7021 | — |
| 15 | 棕色 | 139 | 69 | 19 | #8B4513 | — |
| 16 | 黄色 | 226 | 226 | 100 | #E2E264 | — |

按影片、视频、音频、静止图像、序列、动态链接、素材箱、字幕顺序，打开各下拉，按勾所在行复核。行号从 1 起，为 2、1、3、4、6、7、8、8。本机图为 preferences-c-assign-classicrows-1.png、preferences-c-assign-classicrows-2.png、preferences-c-assign-classicrows-3.png、preferences-c-assign-classicrows-4.png、preferences-c-assign-classicrows-5.png、preferences-c-assign-classicrows-6.png、preferences-c-assign-classicrows-7.png、preferences-c-assign-classicrows-8.png。

### PR-PREFERENCES-120 取消并复核 经典

「pr:menu/edit.preferences.labels」

接上一项。点首选项的取消 (1322,1045)〔881.33,696.67〕，再从编辑菜单重开标签页，截图后再次取消。

显示默认（修改）。逐像素对比左侧名称、16 个色块、右侧八类分配和当前预设文字，四区均无差异。

本机图名为 preferences-c-lafter-classic.png。尺寸 1395 × 1094〔930 × 729.33〕。

另见本机图 preferences-c-lbefore-classic.png、preferences-c-lcurrent-classic.png。

另一次只核对八项分配，取消后重开仍一致。图为 preferences-c-lp-classicrows.png、preferences-c-lafter-classicrows.png。

### PR-PREFERENCES-121 充满活力的 16 个标签和素材分配

「pr:menu/edit.preferences.labels」

标签页处于默认（修改）。打开预设列表，点列表内 (150,96)〔100,64〕。逐个点色块中心 x=651〔434〕，第一个 y=129〔86〕，以后每行向下 54〔36〕。每次读数后按 Esc 退出拾色器。

16 个色块中心与拾色器 RGB 逐项相同。

本机图名为 preferences-c-lp-vibrant.png。尺寸 1395 × 1094〔930 × 729.33〕。

另见本机图 preferences-c-menu-vibrant.png、preferences-c-pick-vibrant-01.png、preferences-c-pick-vibrant-02.png、preferences-c-pick-vibrant-03.png、preferences-c-pick-vibrant-04.png、preferences-c-pick-vibrant-05.png、preferences-c-pick-vibrant-06.png、preferences-c-pick-vibrant-07.png、preferences-c-pick-vibrant-08.png、preferences-c-pick-vibrant-09.png、preferences-c-pick-vibrant-10.png、preferences-c-pick-vibrant-11.png、preferences-c-pick-vibrant-12.png、preferences-c-pick-vibrant-13.png、preferences-c-pick-vibrant-14.png、preferences-c-pick-vibrant-15.png、preferences-c-pick-vibrant-16.png。

| 序号 | 界面名 | R | G | B | 十六进制 | 标签默认值 |
|---:|---|---:|---:|---:|---|---|
| 1 | 紫色 | 211 | 65 | 213 | #D341D5 | 视频 |
| 2 | 蓝色 | 64 | 150 | 243 | #4096F3 | 影片（音频和视频） |
| 3 | 绿色 | 13 | 171 | 37 | #0DAB25 | 音频 |
| 4 | 粉红色 | 252 | 124 | 173 | #FC7CAD | 静止图像 |
| 5 | 深蓝色 | 0 | 78 | 166 | #004EA6 | — |
| 6 | 深绿色 | 0 | 95 | 15 | #005F0F | 序列 |
| 7 | 深粉色 | 209 | 43 | 114 | #D12B72 | Adobe Dynamic Link |
| 8 | 橙色 | 249 | 137 | 23 | #F98917 | 素材箱、字幕 |
| 9 | 深紫色 | 146 | 0 | 147 | #920093 | — |
| 10 | 灰色 | 176 | 176 | 176 | #B0B0B0 | — |
| 11 | 红色 | 238 | 67 | 49 | #EE4331 | — |
| 12 | 深黄色 | 180 | 144 | 0 | #B49000 | — |
| 13 | 深灰色 | 75 | 75 | 75 | #4B4B4B | — |
| 14 | 深红色 | 167 | 0 | 0 | #A70000 | — |
| 15 | 深橙色 | 186 | 82 | 0 | #BA5200 | — |
| 16 | 黄色 | 247 | 216 | 4 | #F7D804 | — |

按影片、视频、音频、静止图像、序列、动态链接、素材箱、字幕顺序，打开各下拉，按勾所在行复核。行号从 1 起，为 2、1、3、4、6、7、8、8。本机图为 preferences-c-assign-vibrant-1.png、preferences-c-assign-vibrant-2.png、preferences-c-assign-vibrant-3.png、preferences-c-assign-vibrant-4.png、preferences-c-assign-vibrant-5.png、preferences-c-assign-vibrant-6.png、preferences-c-assign-vibrant-7.png、preferences-c-assign-vibrant-8.png。

### PR-PREFERENCES-122 取消并复核 充满活力

「pr:menu/edit.preferences.labels」

接上一项。点首选项的取消 (1322,1045)〔881.33,696.67〕，再从编辑菜单重开标签页，截图后再次取消。

显示默认（修改）。逐像素对比左侧名称、16 个色块、右侧八类分配和当前预设文字，四区均无差异。

本机图名为 preferences-c-lafter-vibrant.png。尺寸 1395 × 1094〔930 × 729.33〕。

另见本机图 preferences-c-lbefore-vibrant.png、preferences-c-lcurrent-vibrant.png。

### PR-PREFERENCES-123 可编辑的 16 个标签和素材分配

「pr:menu/edit.preferences.labels」

标签页处于默认（修改）。打开预设列表，点列表内 (150,132)〔100,88〕。逐个点色块中心 x=651〔434〕，第一个 y=129〔86〕，以后每行向下 54〔36〕。每次读数后按 Esc 退出拾色器。

16 个色块中心与拾色器 RGB 逐项相同。第 4、6 行都叫字幕，且与第 3 行 GFX 同色。字幕类别的勾在第 6 行。影片和视频都勾第 1 行。第 8、15 行也同色。

本机图名为 preferences-c-lp-editable.png。尺寸 1395 × 1094〔930 × 729.33〕。

另见本机图 preferences-c-menu-editable.png、preferences-c-pick-editable-01.png、preferences-c-pick-editable-02.png、preferences-c-pick-editable-03.png、preferences-c-pick-editable-04.png、preferences-c-pick-editable-05.png、preferences-c-pick-editable-06.png、preferences-c-pick-editable-07.png、preferences-c-pick-editable-08.png、preferences-c-pick-editable-09.png、preferences-c-pick-editable-10.png、preferences-c-pick-editable-11.png、preferences-c-pick-editable-12.png、preferences-c-pick-editable-13.png、preferences-c-pick-editable-14.png、preferences-c-pick-editable-15.png、preferences-c-pick-editable-16.png。

| 序号 | 界面名 | R | G | B | 十六进制 | 标签默认值 |
|---:|---|---:|---:|---:|---|---|
| 1 | 视频 | 163 | 145 | 219 | #A391DB | 影片（音频和视频）、视频 |
| 2 | 音频/对话 | 123 | 153 | 200 | #7B99C8 | 音频 |
| 3 | GFX | 70 | 185 | 20 | #46B914 | 静止图像 |
| 4 | 字幕 | 70 | 185 | 20 | #46B914 | — |
| 5 | 素材库视频片段 | 9 | 195 | 182 | #09C3B6 | — |
| 6 | 字幕 | 70 | 185 | 20 | #46B914 | 字幕 |
| 7 | Dynamic Link | 183 | 192 | 53 | #B7C035 | Adobe Dynamic Link |
| 8 | VFX | 194 | 54 | 196 | #C236C4 | — |
| 9 | 序列 | 195 | 172 | 86 | #C3AC56 | 序列 |
| 10 | SFX | 206 | 209 | 41 | #CED129 | — |
| 11 | ADR | 236 | 164 | 30 | #ECA41E | — |
| 12 | 音乐 | 74 | 103 | 214 | #4A67D6 | — |
| 13 | 分数 | 242 | 133 | 133 | #F28585 | — |
| 14 | 混合 - 立体声 | 1 | 193 | 129 | #01C181 | — |
| 15 | 混合 - 5.1 | 194 | 54 | 196 | #C236C4 | — |
| 16 | 素材箱 | 150 | 169 | 213 | #96A9D5 | 素材箱 |

按影片、视频、音频、静止图像、序列、动态链接、素材箱、字幕顺序，打开各下拉，按勾所在行复核。行号从 1 起，为 1、1、2、3、9、7、16、6。本机图为 preferences-c-assign-editable-1.png、preferences-c-assign-editable-2.png、preferences-c-assign-editable-3.png、preferences-c-assign-editable-4.png、preferences-c-assign-editable-5.png、preferences-c-assign-editable-6.png、preferences-c-assign-editable-7.png、preferences-c-assign-editable-8.png。

### PR-PREFERENCES-124 取消并复核 可编辑

「pr:menu/edit.preferences.labels」

接上一项。点首选项的取消 (1322,1045)〔881.33,696.67〕，再从编辑菜单重开标签页，截图后再次取消。

显示默认（修改）。逐像素对比左侧名称、16 个色块、右侧八类分配和当前预设文字，四区均无差异。

本机图名为 preferences-c-lafter-editable.png。尺寸 1395 × 1094〔930 × 729.33〕。

另见本机图 preferences-c-lbefore-editable.png、preferences-c-lcurrent-editable.png。

## 预设与原配置的边界

切到经典或可编辑后，再打开颜色预设列表，首行仍为默认（修改）。图为 preferences-c-listafter-classicrows.png、preferences-c-listafter-editable.png。只读到三套可直接选择的内置预设。此下拉未提供另一份未修改的默认项。PR-PREFERENCES-109 的色样只描述本机原配置。
