# 删除属性 / Remove Attributes

Premiere 26.0.2.2 · Windows 11 x64 · 简体中文 · 2026-12-27。共 17 项。已测有无效果、纯视频与纯音频选区、多选混合状态、全选、部分选择、空选、确认、取消、撤消和重做。音频有附加效果和更多媒体类型待补。

各项关联 「pr:menu/edit.remove-attributes」。详见 [remove-attributes.json](remove-attributes.json)。

## 布局

视频在上，音频在下。视频属性中的运动、不透明度、时间重映射都已勾，矢量运动和未分配的蒙版变灰。音量、声道音量、声像器已勾。两组的效果列表空白，效果复选框灰且未勾。同行距 24。确定有蓝色焦点圈。

标题栏高约 30，正文汉字墨高约 11.33。标题底 #F3F3F3，正文底 #1D1D1D，焦点线 #4096F3。

屏幕 3840 × 2160，系统缩放 150%。按可见外框量取，左上为原点。换算到 100% 时除以 1.5。字号记录可见墨高，软件内部字号没看清。

## 复测

| 编号 | 初态和动作 | 结果 | 150% 宽 × 高 | 100% 宽 × 高 | 本机图名 |
|---|---|---|---|---|---|
| PR-REMOVE-ATTRIBUTES-101 | 25 fps 序列有三条视频轨、三条音频轨。播放头在 00:00:15:20，选中 V1/A1 的第二对链接片段。从编辑 › 删除属性打开。 | 无可调边框。右下角向内 2、5、9、13 物理像素（1.33、3.33、6、8.67）均未命中缩放边。只有一种实测尺寸。 | 583 × 926 | 388.67 × 617.33 | remove-attributes.png |

## 初始窗口控件

| 控件或区域 | x | y | 宽 | 高 |
|---|---:|---:|---:|---:|
| 视频属性区 | 21.33 | 56.67 | 346 | 267.33 |
| 运动 | 31.33 | 80 | 12 | 12 |
| 矢量运动 | 31.33 | 104 | 12 | 12 |
| 不透明度 | 31.33 | 128 | 12 | 12 |
| 时间重映射 | 31.33 | 152 | 12 | 12 |
| 未分配的蒙版 | 31.33 | 176 | 12 | 12 |
| 视频效果勾框 | 31.33 | 203.33 | 12 | 12 |
| 视频效果列表 | 57.33 | 226 | 300 | 88 |
| 音频属性区 | 21.33 | 340.67 | 346 | 219.33 |
| 音量 | 31.33 | 364 | 12 | 12 |
| 声道音量 | 31.33 | 388 | 12 | 12 |
| 声像器 | 31.33 | 412 | 12 | 12 |
| 音频效果勾框 | 31.33 | 439.33 | 12 | 12 |
| 音频效果列表 | 57.33 | 462 | 300 | 88 |
| 确定 | 253.33 | 572 | 53.33 | 24 |
| 取消 | 314 | 572 | 53.33 | 24 |

上表已折算到 100%。JSON 另列每张图的字形和图标范围、分隔线及主要色值。亮笔画相邻时会合并，不能据此推算点击热区。

## 两项附加效果的勾选、删除和撤消

同 PR-EFFECT-CONTROLS-120 撤消后。25 fps，播放头在 1800，选中第三对链接音视频。位置、缩放高度和不透明度有动画，另有 Gaussian Blur 和高斯模糊（旧版）。对话框左上角为原点。下文点位先给 150% 实测物理像素，〔〕内为 100% 像素。

### PR-REMOVE-ATTRIBUTES-102 视频组有两项效果

「pr:menu/edit.remove-attributes」、「pr:panel/timeline」、「pr:panel/effect-controls」

选中第三对。点编辑 › 删除属性。

效果总框可用且勾选。黑底列表内两个子项也都勾选，第一行是 Gaussian Blur，第二行是高斯模糊（旧版）。每行高约 37〔24.67〕。两行勾选中心为 (111,361)〔74,240.67〕 和 (111,399)〔74,266〕。音频没有附加效果，音频的效果框灰且未勾。确定有蓝色焦点圈。按 Esc 关闭。

本机图名为 remove-attributes-c-effects.png。尺寸 583 × 926〔388.67 × 617.33〕。

另见本机图 timeline-b-eoldlast.png、effect-controls-c-eoldlast.png。

### PR-REMOVE-ATTRIBUTES-103 关闭视频效果总框

「pr:menu/edit.remove-attributes」

重新打开，两个子项均已选。点 (56,314)〔37.33,209.33〕。

两个子项的勾都消失，名称和勾框还在。总框外有蓝色焦点圈。运动、不透明度、时间重映射与音频三项仍有勾。

本机图名为 remove-attributes-c-unall.png。尺寸 583 × 926〔388.67 × 617.33〕。

### PR-REMOVE-ATTRIBUTES-104 重新打开总框

「pr:menu/edit.remove-attributes」

接 103。点 (56,314)〔37.33,209.33〕。

两行重新同时勾选，其他勾选不变。

本机图名为 remove-attributes-c-reall.png。尺寸 583 × 926〔388.67 × 617.33〕。

### PR-REMOVE-ATTRIBUTES-105 只取消旧版效果

「pr:menu/edit.remove-attributes」

接 104。点 (111,399)〔74,266〕。

第二行勾消失，第一行保留。总框变成中间一条短横线，蓝色焦点圈移到第二行。

本机图名为 remove-attributes-c-justg.png。尺寸 583 × 926〔388.67 × 617.33〕。

### PR-REMOVE-ATTRIBUTES-106 只删除当前版 Gaussian Blur

「pr:menu/edit.remove-attributes」、「pr:panel/effect-controls」、「pr:menu/edit.undo」

接 105。点 x=56〔37.33〕、y=129、201、237、555、591、627〔86、134、158、370、394、418〕取消三个视频属性和三个音频属性。按 Enter。

对话框关闭。第三段只少了 Gaussian Blur。运动、不透明度与高斯模糊（旧版）的关键帧时间、值和其他静态设置均未变。编辑菜单显示撤消。一次 Ctrl+Z 恢复 Gaussian Blur 的两点和全部静态设置。

本机图名为 remove-attributes-c-single.png。尺寸 583 × 926〔388.67 × 617.33〕。

另见本机图 effect-controls-c-eremovedsingle.png、effect-controls-c-eremovedsingleundo.png。

### PR-REMOVE-ATTRIBUTES-107 再次打开时检查上次的选择

「pr:menu/edit.remove-attributes」

接 106 撤消后，选区不变。再点编辑 › 删除属性。

视频组前三个可用的基本属性、两个视频效果和音频组三个基本属性都重新勾选。上次只选一个效果的设置没有保留。按 Esc 关闭。

本机图名为 remove-attributes-c-reopen.png。尺寸 583 × 926〔388.67 × 617.33〕。

### PR-REMOVE-ATTRIBUTES-108 只选音频

「pr:menu/edit.remove-attributes」、「pr:panel/timeline」

时间轴 V1、A1 链接选择开。先点空白，再按住 Alt 单击第三段 A1。松开键，点编辑 › 删除属性。

视频组仍占上半部，所有框灰且无勾，两个视频效果都不列出。音频组的音量、声道音量和声像器都勾选。按 Esc 关闭。

本机图名为 remove-attributes-c-aud.png。尺寸 583 × 926〔388.67 × 617.33〕。

另见本机图 timeline-b-rmaudio.png。

### PR-REMOVE-ATTRIBUTES-109 只选视频

「pr:menu/edit.remove-attributes」、「pr:panel/timeline」

同 108。清空选择，按住 Alt 点第三段 V1。松开键，点编辑 › 删除属性。

视频组运动、不透明度、时间重映射、效果和两个子项全部勾选。音频组仍在，框都灰且未勾。按 Esc 关闭。

本机图名为 remove-attributes-c-vid.png。尺寸 583 × 926〔388.67 × 617.33〕。

另见本机图 timeline-b-rmvideo.png。

### PR-REMOVE-ATTRIBUTES-110 多选的片段只有一个带效果

「pr:menu/edit.remove-attributes」、「pr:panel/timeline」

第三对有两个附加视频效果，第四对没有。点第三段视频，按住 Shift 点第四段视频，松开 Shift。点编辑 › 删除属性。

视频效果总框有勾，两个子项均为横线。运动、不透明度、时间重映射和三项基本音频属性都已勾选。按 Esc 关闭。

本机图名为 remove-attributes-c-multi.png。尺寸 583 × 926〔388.67 × 617.33〕。

另见本机图 timeline-b-rmmulti.png。

### PR-REMOVE-ATTRIBUTES-111 一个属性也不选

「pr:menu/edit.remove-attributes」、「pr:panel/effect-controls」

只选第三对，打开删除属性。先取消运动、不透明度、时间重映射和视频效果总框。再取消音量、声道音量、声像器。按 Enter。

没有勾选项时确定仍为蓝色。窗口关闭。四个视频属性组中保存的关键帧和静态值不变。是否增加空撤消步没看清。

本机图名为 remove-attributes-c-blank.png。尺寸 583 × 926〔388.67 × 617.33〕。

另见本机图 timeline-b-rmone.png、effect-controls-c-eremovedblank.png。

### PR-REMOVE-ATTRIBUTES-112 保留全选并确定

「pr:menu/edit.remove-attributes」、「pr:panel/effect-controls」、「pr:menu/edit.undo」、「pr:menu/edit.redo」

接 111。重新打开，保持默认勾选，点确定 (415,876)〔276.67,584〕。

附加的两组模糊全部移除。运动和不透明度回到默认状态，两个组里的点全消失。与点效果标题行的重置结果不同，见 PR-EFFECT-CONTROLS-110、113。按一次 Ctrl+Z 恢复两组模糊、运动和不透明度的关键帧与静态值。按 Ctrl+Shift+Z 再移除。

本机图名为 remove-attributes-c-entire.png。尺寸 583 × 926〔388.67 × 617.33〕。

另见本机图 effect-controls-c-eremovedtotal.png、effect-controls-c-eremovedtotalundo.png、effect-controls-c-eremovedtotalredo.png。

### PR-REMOVE-ATTRIBUTES-113 第一次点混合状态的子项

「pr:menu/edit.remove-attributes」

恢复 110 的两对选择。在 967 帧打开删除属性。效果总框为勾，两个子项均为横线。点 (111,361)〔74,240.67〕。

第一行变空，第二行仍是横线。总框由勾变成横线。

本机图名为 remove-attributes-c-mixfirst.png。尺寸 583 × 926〔388.67 × 617.33〕。

另见本机图 timeline-b-rmmix.png。

### PR-REMOVE-ATTRIBUTES-114 第二次点同一子项

「pr:menu/edit.remove-attributes」

接 113。点 (111,361)〔74,240.67〕。

第一行回到横线。两个子项都是横线时，总框重新显示勾。

本机图名为 remove-attributes-c-mixsecond.png。尺寸 583 × 926〔388.67 × 617.33〕。

### PR-REMOVE-ATTRIBUTES-115 第三次点同一子项

「pr:menu/edit.remove-attributes」

接 114。点 (111,361)〔74,240.67〕。

第一行又变空，第二行仍是横线。总框显示横线。

本机图名为 remove-attributes-c-mixthird.png。尺寸 583 × 926〔388.67 × 617.33〕。

### PR-REMOVE-ATTRIBUTES-116 从混合状态点效果总框

「pr:menu/edit.remove-attributes」

接 115。点 (56,314)〔37.33,209.33〕。

总框和两个子项都变成完整的勾。焦点圈移到总框。

本机图名为 remove-attributes-c-mixparent.png。尺寸 583 × 926〔388.67 × 617.33〕。

### PR-REMOVE-ATTRIBUTES-117 从全勾状态清空并取消

「pr:menu/edit.remove-attributes」、「pr:menu/edit.redo」

接 116。再点总框 (56,314)〔37.33,209.33〕。点取消 (510,874)〔340,582.67〕。

总框和两行子项都变空。取消后，两组附加效果和运动、不透明度的各项仍在。按 Ctrl+Shift+Z 仍能重做 112 的删除操作。

本机图名为 remove-attributes-c-mixparent2.png。尺寸 583 × 926〔388.67 × 617.33〕。

另见本机图 effect-controls-c-ermixcancel.png、effect-controls-c-ermixdone.png。
