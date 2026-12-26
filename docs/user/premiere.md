# 和 Premiere 来回

不用渲中间文件再导来导去：Premiere 的序列能直接变成 BAE 的合成，BAE 的合成能导出成 Premiere 打开的时间线。不需要装 Premiere。

## 从 Premiere 到 BAE

**文件 ▸ 导入 ▸ 导入 Adobe Premiere 项目...** 选 `.prproj`。也可以直接把文件拖进项目面板。DaVinci Resolve、Final Cut Pro 7 导出的 XML 和 OpenTimelineIO（`.otio`）一样能选。

里面有几条序列时，先选要哪一条，要不要带声音。

- 片段变成图层，位置、缩放、旋转、不透明度、速度、音量和它们的关键帧都在。
- 交叉溶解变成不透明度关键帧；嵌套序列变成预合成；动态链接的 AE 合成直接打开那个 `.aep`。
- 素材找不到时照常重新链接。
- 没带过来的内容，导入完会列出来。常见的有：Premiere 里打的字和字幕、推拉擦除一类的过渡、音频效果。这些过渡的位置留了图层标记。

## 从 BAE 到 Premiere

打开要导出的合成，**文件 ▸ 导出 ▸ 导出 Adobe Premiere 项目...**，存成 `.xml`、`.otio` 或 `.prproj`，在 Premiere 里“文件 ▸ 导入”它。

- 只是摆了位置、裁了长短、变了速度的素材，还是用原来的文件，在 Premiere 里能接着剪。
- 做了动效的图层（文字、形状、效果、蒙版、缓动……）渲成带透明的视频，放在原来的位置。文件在旁边的“Main.xml Media”这样的文件夹里（`Main.xml` 是导出的文件名）：Mac 上是 ProRes 4444，Windows 上是 QuickTime 动画。不动的画面只渲一张图。
- 挨在一起的几个要渲的图层合成一个视频，不会一层一个。调整图层会影响下面所有图层，所以连下面的一起渲。

三种格式选哪个：

| | `.xml` | `.otio` | `.prproj` |
| --- | --- | --- | --- |
| 位置、缩放、旋转、不透明度 | 能带，带直线和定格的关键帧 | 不能带，这些图层会渲成视频 | 能带，缓动和弯的路径也带 |
| 混合模式、音量 | 能带常用的 | 不能带 | 都能带 |
| 谁能打开 | Premiere、DaVinci Resolve | 新版 Premiere、DaVinci Resolve | Premiere |

`.prproj` 是新加的，还没有在 Premiere 里逐项验过。不确定就选 `.xml`。
