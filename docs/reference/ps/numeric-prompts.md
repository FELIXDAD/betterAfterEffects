# 数值越界提示的两种窗口

Photoshop 27.3.1，Windows 11，简体中文，144 DPI。本表汇总已有的工具选项、调整、滤镜和面板输入记录。只统计有范围说明窗口的截图。自动截断、滑块端点和没有弹窗的输入仍在各自的记录里。

共 340 次弹窗、28 种窗口尺寸、29 组控件布局。分组号只用于查表。每个样本保留原操作编号和本机截图名。[JSON](numeric-prompts.json) 包含每个控件的中英文名、矩形、启用状态和系统字体，以及每条提示中两行文字的可见范围。

## 控件位置

- 高 191 物理像素的窗口有 284 个。系统报告 Tahoma 12 px。图标和说明都从 y = 40 px 开始。确定按钮顶边 y = 88 px，宽 84、高 22 px。
- 高 260 物理像素的窗口有 56 个。系统报告 Microsoft YaHei UI 11.33 px。图标和说明均从 y = 56.67 px 开始。确定按钮顶边 y = 126 px，宽 83.33、高 26.67 px。
- 特殊模糊的两个样本与部分扭曲、像素化滤镜同为 427 × 260 物理像素。特殊模糊的确定按钮在 x = 176 px，另 11 个样本在 x = 174 px。只看窗口宽高会漏掉这个差别。

矩形为左、上、宽、高，以本机截图左上角为原点，折算到 100%。字体按系统 lfHeight 的绝对值折算，中文替补字形没看清。说明框内按与白底任一通道相差至少 10 级的像素逐行测量，不收录说明原文。

| 组 | 物理宽 × 高 | 图标 | 说明框 | 确定 | 次数 |
| --- | --- | --- | --- | --- | ---: |
| PS-WARN-01 | 491 × 191 | 17.33, 40.0, 32.0, 32.0 | 64.0, 40.0, 246.0, 30.0 | 125.33, 88.0, 84.0, 22.0 | 3 |
| PS-WARN-02 | 502 × 191 | 17.33, 40.0, 32.0, 32.0 | 64.0, 40.0, 252.67, 30.0 | 129.33, 88.0, 84.0, 22.0 | 9 |
| PS-WARN-03 | 506 × 191 | 17.33, 40.0, 32.0, 32.0 | 64.0, 40.0, 256.0, 30.0 | 130.0, 88.0, 84.0, 22.0 | 7 |
| PS-WARN-04 | 512 × 191 | 17.33, 40.0, 32.0, 32.0 | 64.0, 40.0, 260.0, 30.0 | 132.0, 88.0, 84.0, 22.0 | 47 |
| PS-WARN-05 | 515 × 191 | 17.33, 40.0, 32.0, 32.0 | 64.0, 40.0, 262.0, 30.0 | 133.33, 88.0, 84.0, 22.0 | 3 |
| PS-WARN-06 | 517 × 191 | 17.33, 40.0, 32.0, 32.0 | 64.0, 40.0, 262.67, 30.0 | 134.0, 88.0, 84.0, 22.0 | 11 |
| PS-WARN-07 | 518 × 191 | 17.33, 40.0, 32.0, 32.0 | 64.0, 40.0, 264.0, 30.0 | 134.0, 88.0, 84.0, 22.0 | 1 |
| PS-WARN-08 | 523 × 191 | 17.33, 40.0, 32.0, 32.0 | 64.0, 40.0, 266.67, 30.0 | 136.0, 88.0, 84.0, 22.0 | 18 |
| PS-WARN-09 | 524 × 191 | 17.33, 40.0, 32.0, 32.0 | 64.0, 40.0, 268.0, 30.0 | 136.0, 88.0, 84.0, 22.0 | 5 |
| PS-WARN-10 | 527 × 191 | 17.33, 40.0, 32.0, 32.0 | 64.0, 40.0, 270.0, 30.0 | 137.33, 88.0, 84.0, 22.0 | 6 |
| PS-WARN-11 | 532 × 191 | 17.33, 40.0, 32.0, 32.0 | 64.0, 40.0, 272.67, 30.0 | 139.33, 88.0, 84.0, 22.0 | 8 |
| PS-WARN-12 | 533 × 191 | 17.33, 40.0, 32.0, 32.0 | 64.0, 40.0, 274.0, 30.0 | 139.33, 88.0, 84.0, 22.0 | 27 |
| PS-WARN-13 | 536 × 191 | 17.33, 40.0, 32.0, 32.0 | 64.0, 40.0, 276.0, 30.0 | 140.0, 88.0, 84.0, 22.0 | 1 |
| PS-WARN-14 | 538 × 191 | 17.33, 40.0, 32.0, 32.0 | 64.0, 40.0, 276.67, 30.0 | 141.33, 88.0, 84.0, 22.0 | 18 |
| PS-WARN-15 | 539 × 191 | 17.33, 40.0, 32.0, 32.0 | 64.0, 40.0, 278.0, 30.0 | 141.33, 88.0, 84.0, 22.0 | 39 |
| PS-WARN-16 | 542 × 191 | 17.33, 40.0, 32.0, 32.0 | 64.0, 40.0, 280.0, 30.0 | 142.0, 88.0, 84.0, 22.0 | 9 |
| PS-WARN-17 | 547 × 191 | 17.33, 40.0, 32.0, 32.0 | 64.0, 40.0, 282.67, 30.0 | 144.0, 88.0, 84.0, 22.0 | 2 |
| PS-WARN-18 | 548 × 191 | 17.33, 40.0, 32.0, 32.0 | 64.0, 40.0, 284.0, 30.0 | 144.0, 88.0, 84.0, 22.0 | 70 |
| PS-WARN-19 | 390 × 260 | 30.67, 56.67, 32.0, 32.0 | 70.67, 56.67, 148.67, 32.67 | 150.67, 126.0, 83.33, 26.67 | 3 |
| PS-WARN-20 | 400 × 260 | 30.67, 56.67, 32.0, 32.0 | 70.67, 56.67, 155.33, 32.67 | 157.33, 126.0, 83.33, 26.67 | 25 |
| PS-WARN-21 | 410 × 260 | 30.67, 56.67, 32.0, 32.0 | 70.67, 56.67, 162.0, 32.67 | 164.0, 126.0, 83.33, 26.67 | 3 |
| PS-WARN-22 | 412 × 260 | 30.67, 56.67, 32.0, 32.0 | 70.67, 56.67, 163.33, 32.67 | 166.0, 126.0, 83.33, 26.67 | 1 |
| PS-WARN-23 | 420 × 260 | 30.67, 56.67, 32.0, 32.0 | 70.67, 56.67, 168.67, 32.67 | 170.67, 126.0, 83.33, 26.67 | 1 |
| PS-WARN-24 | 427 × 260 | 30.67, 56.67, 32.0, 32.0 | 70.67, 56.67, 173.33, 32.67 | 174.0, 126.0, 83.33, 26.67 | 11 |
| PS-WARN-25 | 427 × 260 | 30.67, 56.67, 32.0, 32.0 | 70.67, 56.67, 173.33, 32.67 | 176.0, 126.0, 83.33, 26.67 | 2 |
| PS-WARN-26 | 437 × 260 | 30.67, 56.67, 32.0, 32.0 | 70.67, 56.67, 180.0, 32.67 | 182.67, 126.0, 83.33, 26.67 | 2 |
| PS-WARN-27 | 440 × 260 | 30.67, 56.67, 32.0, 32.0 | 70.67, 56.67, 182.0, 32.67 | 184.0, 126.0, 83.33, 26.67 | 3 |
| PS-WARN-28 | 475 × 260 | 30.67, 56.67, 32.0, 32.0 | 70.67, 56.67, 205.33, 32.67 | 207.33, 126.0, 83.33, 26.67 | 1 |
| PS-WARN-29 | 487 × 260 | 30.67, 56.67, 32.0, 32.0 | 70.67, 56.67, 213.33, 32.67 | 216.0, 126.0, 83.33, 26.67 | 4 |

## 可见文字与取色

有 337 张图可以分出两行。另有 3 张未能在系统说明框内分离两行，只用系统位置，文字可见范围记为 null。标题栏颜色在物理 x = 窗口宽度除以二向下取整、y = 23 处读取。能分出两行的截图中，337 张读到 #F3F3F3。另列没分出两行的截图，不用它们推断稳定状态下的颜色。

- [PS-LIMITCANVAS-010](interaction/option-limits-canvas.md) · limit-typeVerticalCreateMaskTool-1.png · #F6F6F6
- [PS-LIMITERASE-016](interaction/option-limits-erase.md) · limit-smudgeTool-2.png · #F4F4F4
- [PS-LIMITCANVAS-003](interaction/option-limits-canvas.md) · limit-cropTool-1.png · #F4F4F4

## 操作用例

每条编号链接到操作记录。原值、输入、确认方式和确认后的值按原记录核对。范围提示没有标明来源字段的样本，只计入窗口外观。

| 组 | 操作用例 | 本机截图 | 第一行文字 | 第二行文字 |
| --- | --- | --- | --- | --- |
| PS-WARN-01 | [PS-LIMITRETOUCH-005](interaction/option-limits-retouch.md) | limit-magicStampTool-2.png | 64.67, 41.33, 230.67, 12.0 | 64.0, 56.0, 17.33, 12.0 |
| PS-WARN-01 | [PS-LIMITRETOUCH-006](interaction/option-limits-retouch.md) | limit-patchSelection-1.png | 64.67, 42.0, 232.67, 11.33 | 64.0, 56.67, 16.67, 11.33 |
| PS-WARN-01 | [PS-LIMITRETOUCH-007](interaction/option-limits-retouch.md) | limit-recomposeSelection-1.png | 64.67, 42.0, 232.67, 11.33 | 64.0, 56.67, 16.67, 11.33 |
| PS-WARN-02 | [PS-PLAYBACKOPTIONS-004](interaction/actions-playback.md) | limit-actions-playback-8.png | 65.33, 41.33, 234.0, 12.0 | 64.67, 56.0, 16.67, 11.33 |
| PS-WARN-02 | [PS-NOISERANGE-008](interaction/noise-ranges.md) | range-reduce-noise-1.png | 64.67, 42.0, 239.33, 11.33 | 64.0, 56.67, 16.67, 11.33 |
| PS-WARN-02 | [PS-LIMITRETOUCH-001](interaction/option-limits-retouch.md) | limit-countTool-1.png | 64.67, 42.0, 239.33, 11.33 | 64.0, 56.67, 16.67, 11.33 |
| PS-WARN-02 | [PS-LIMITRETOUCH-002](interaction/option-limits-retouch.md) | limit-countTool-2.png | 65.33, 41.33, 234.67, 12.0 | 64.67, 56.0, 16.67, 11.33 |
| PS-WARN-02 | [PS-LIMITRETOUCH-008](interaction/option-limits-retouch.md) | limit-recomposeSelection-2.png | 64.67, 42.0, 239.33, 11.33 | 64.0, 56.67, 16.67, 11.33 |
| PS-WARN-02 | [PS-LIMITSHAPE-022](interaction/option-limits-shape.md) | limit-StarTool-4.png | 64.67, 41.33, 238.67, 12.0 | 64.0, 56.0, 17.33, 12.0 |
| PS-WARN-02 | [PS-PARAHYPHEN-005](interaction/paragraph-hyphen.md) | limit-paragraph-hyphen-7.png | 64.67, 42.0, 239.33, 11.33 | 64.0, 56.67, 16.67, 11.33 |
| PS-WARN-02 | [PS-PARAHYPHEN-006](interaction/paragraph-hyphen.md) | limit-paragraph-hyphen-10.png | 64.67, 42.0, 239.33, 11.33 | 64.0, 56.67, 16.67, 11.33 |
| PS-WARN-02 | [PS-PARAHYPHEN-007](interaction/paragraph-hyphen.md) | limit-paragraph-hyphen-13.png | 64.67, 42.0, 238.67, 11.33 | 64.0, 56.0, 17.33, 12.0 |
| PS-WARN-03 | [PS-BLURGALLERYRANGE-002](interaction/blurgallery-ranges.md) | range-field-blur-3.png | 64.67, 42.0, 254.0, 11.33 | 64.0, 56.67, 64.67, 11.33 |
| PS-WARN-03 | [PS-BLURGALLERYRANGE-014](interaction/blurgallery-ranges.md) | range-iris-blur-3.png | 64.67, 42.0, 254.0, 11.33 | 64.0, 56.67, 64.67, 11.33 |
| PS-WARN-03 | [PS-BLURGALLERYRANGE-021](interaction/blurgallery-ranges.md) | range-tilt-shift-3.png | 64.67, 42.0, 254.0, 11.33 | 64.0, 56.67, 64.67, 11.33 |
| PS-WARN-03 | [PS-LIMITPAINT-025](interaction/option-limits-paint.md) | limit-artBrushTool-2.png | 64.67, 42.0, 254.0, 11.33 | 64.0, 56.67, 64.67, 11.33 |
| PS-WARN-03 | [PS-LIMITSELECT-009](interaction/option-limits-select.md) | limit-magneticLassoTool-2.png | 64.67, 42.0, 254.0, 11.33 | 64.0, 56.67, 64.67, 11.33 |
| PS-WARN-03 | [PS-PARAHYPHEN-008](interaction/paragraph-hyphen.md) | limit-paragraph-hyphen-16.png | 64.67, 41.33, 252.0, 12.0 | 64.0, 56.0, 64.67, 12.0 |
| PS-WARN-03 | [PS-SELECTANDMASKLIMIT-003](interaction/select-and-mask-limits.md) | range-select-and-mask-3.png | 64.67, 41.33, 252.0, 12.0 | 64.0, 56.0, 64.67, 12.0 |
| PS-WARN-04 | [PS-BLURRANGE-001](interaction/blur-ranges.md) | range-trace-contour-1.png | 64.67, 42.0, 246.0, 11.33 | 64.0, 56.67, 16.67, 11.33 |
| PS-WARN-04 | [PS-BLURRANGE-003](interaction/blur-ranges.md) | range-emboss-2.png | 64.67, 42.0, 246.0, 11.33 | 64.0, 56.67, 16.67, 11.33 |
| PS-WARN-04 | [PS-BLURRANGE-004](interaction/blur-ranges.md) | range-emboss-3.png | 64.67, 42.0, 246.0, 11.33 | 64.0, 56.67, 16.67, 11.33 |
| PS-WARN-04 | [PS-BLURRANGE-005](interaction/blur-ranges.md) | range-surface-blur-1.png | 64.67, 42.0, 246.0, 11.33 | 64.0, 56.67, 16.67, 11.33 |
| PS-WARN-04 | [PS-BLURRANGE-006](interaction/blur-ranges.md) | range-surface-blur-2.png | 64.67, 42.0, 246.0, 11.33 | 64.0, 56.67, 16.67, 11.33 |
| PS-WARN-04 | [PS-BLURRANGE-012](interaction/blur-ranges.md) | range-mosaic-1.png | 64.67, 42.0, 246.0, 11.33 | 64.0, 56.67, 16.67, 11.33 |
| PS-WARN-04 | [PS-BLURRANGE-013](interaction/blur-ranges.md) | range-median-1.png | 64.67, 42.0, 246.0, 11.33 | 64.0, 56.67, 16.67, 11.33 |
| PS-WARN-04 | [PS-BLURGALLERYRANGE-005](interaction/blurgallery-ranges.md) | range-field-blur-6.png | 64.67, 42.0, 246.0, 11.33 | 64.0, 56.67, 16.67, 11.33 |
| PS-WARN-04 | [PS-BLURGALLERYRANGE-017](interaction/blurgallery-ranges.md) | range-iris-blur-6.png | 64.67, 42.0, 246.0, 11.33 | 64.0, 56.67, 16.67, 11.33 |
| PS-WARN-04 | [PS-BLURGALLERYRANGE-025](interaction/blurgallery-ranges.md) | range-tilt-shift-7.png | 64.67, 42.0, 246.0, 11.33 | 64.0, 56.67, 16.67, 11.33 |
| PS-WARN-04 | [PS-BLURGALLERYRANGE-032](interaction/blurgallery-ranges.md) | range-path-blur-motion-7.png | 64.67, 41.33, 245.33, 12.0 | 64.0, 56.0, 17.33, 12.0 |
| PS-WARN-04 | [PS-BLURGALLERYRANGE-040](interaction/blurgallery-ranges.md) | range-field-blur-linked-6.png | 64.67, 42.0, 246.0, 11.33 | 64.0, 56.67, 16.67, 11.33 |
| PS-WARN-04 | [PS-NEWCHANNEL-003](interaction/channel-new.md) | limit-channel-new-7.png | 64.67, 42.0, 246.0, 11.33 | 64.0, 56.67, 16.67, 11.33 |
| PS-WARN-04 | [PS-ADJUSTCOLORRANGE-019](interaction/color-ranges.md) | range-threshold-1.png | 64.67, 42.0, 246.0, 11.33 | 64.0, 56.67, 16.67, 11.33 |
| PS-WARN-04 | [PS-HDRRANGE-001](interaction/hdr-ranges.md) | range-hdr-toning-1.png | 64.67, 41.33, 244.67, 12.0 | 64.0, 56.0, 17.33, 12.0 |
| PS-WARN-04 | [PS-MATCHRANGE-001](interaction/match-ranges.md) | range-match-color-1.png | 64.67, 42.0, 246.0, 11.33 | 64.0, 56.67, 16.67, 11.33 |
| PS-WARN-04 | [PS-MATCHRANGE-002](interaction/match-ranges.md) | range-match-color-2.png | 64.67, 42.0, 246.0, 11.33 | 64.0, 56.67, 16.67, 11.33 |
| PS-WARN-04 | [PS-MATCHRANGE-003](interaction/match-ranges.md) | range-match-color-3.png | 64.67, 42.0, 246.0, 11.33 | 64.0, 56.67, 16.67, 11.33 |
| PS-WARN-04 | [PS-MATCHRANGE-004](interaction/match-ranges.md) | range-replace-color-1.png | 64.67, 42.0, 246.0, 11.33 | 64.0, 56.67, 16.67, 11.33 |
| PS-WARN-04 | [PS-NOISERANGE-001](interaction/noise-ranges.md) | range-unsharp-mask-1.png | 64.67, 42.0, 246.0, 11.33 | 64.0, 56.67, 16.67, 11.33 |
| PS-WARN-04 | [PS-NOISERANGE-003](interaction/noise-ranges.md) | range-unsharp-mask-3.png | 64.67, 42.0, 246.0, 11.33 | 64.0, 56.67, 16.67, 11.33 |
| PS-WARN-04 | [PS-NOISERANGE-004](interaction/noise-ranges.md) | range-smart-sharpen-1.png | 64.67, 42.0, 246.0, 11.33 | 64.0, 56.67, 16.67, 11.33 |
| PS-WARN-04 | [PS-NOISERANGE-006](interaction/noise-ranges.md) | range-smart-sharpen-3.png | 64.67, 42.0, 246.0, 11.33 | 64.0, 56.67, 16.67, 11.33 |
| PS-WARN-04 | [PS-NOISERANGE-009](interaction/noise-ranges.md) | range-reduce-noise-2.png | 64.67, 42.0, 246.0, 11.33 | 64.0, 56.67, 16.67, 11.33 |
| PS-WARN-04 | [PS-NOISERANGE-010](interaction/noise-ranges.md) | range-reduce-noise-3.png | 64.67, 42.0, 246.0, 11.33 | 64.0, 56.67, 16.67, 11.33 |
| PS-WARN-04 | [PS-NOISERANGE-011](interaction/noise-ranges.md) | range-reduce-noise-4.png | 64.67, 42.0, 246.0, 11.33 | 64.0, 56.67, 16.67, 11.33 |
| PS-WARN-04 | [PS-NOISERANGE-012](interaction/noise-ranges.md) | range-dust-scratches-1.png | 64.67, 42.0, 246.0, 11.33 | 64.0, 56.67, 16.67, 11.33 |
| PS-WARN-04 | [PS-NOISERANGE-013](interaction/noise-ranges.md) | range-dust-scratches-2.png | 64.67, 42.0, 246.0, 11.33 | 64.0, 56.67, 16.67, 11.33 |
| PS-WARN-04 | [PS-NOISERANGE-017](interaction/noise-ranges.md) | range-maximum-1.png | 64.67, 42.0, 246.0, 11.33 | 64.0, 56.67, 16.67, 11.33 |
| PS-WARN-04 | [PS-NOISERANGE-018](interaction/noise-ranges.md) | range-minimum-1.png | 64.67, 42.0, 246.0, 11.33 | 64.0, 56.67, 16.67, 11.33 |
| PS-WARN-04 | [PS-LIMITERASE-007](interaction/option-limits-erase.md) | limit-magicEraserTool-1.png | 64.67, 42.0, 246.0, 11.33 | 64.0, 56.67, 16.67, 11.33 |
| PS-WARN-04 | [PS-LIMITERASE-010](interaction/option-limits-erase.md) | limit-bucketTool-2.png | 64.67, 42.0, 246.0, 11.33 | 64.0, 56.67, 16.67, 11.33 |
| PS-WARN-04 | [PS-LIMITSELECT-011](interaction/option-limits-select.md) | limit-magneticLassoTool-4.png | 64.67, 41.33, 244.67, 12.0 | 64.0, 56.0, 17.33, 12.0 |
| PS-WARN-04 | [PS-LIMITSELECT-013](interaction/option-limits-select.md) | limit-magicWandTool-1.png | 64.67, 41.33, 244.0, 12.0 | 64.0, 56.0, 17.33, 12.0 |
| PS-WARN-04 | [PS-LIMITSHAPE-017](interaction/option-limits-shape.md) | limit-polygonTool-4.png | 64.67, 42.0, 246.0, 11.33 | 64.0, 56.67, 16.67, 11.33 |
| PS-WARN-04 | [PS-SELECTANDMASKLIMIT-004](interaction/select-and-mask-limits.md) | range-select-and-mask-4.png | 64.67, 42.0, 246.0, 11.33 | 64.0, 56.67, 16.67, 11.33 |
| PS-WARN-04 | [PS-SMARTSHARPEN-009](interaction/smart-sharpen.md) | range-smart-extra-1.png | 64.67, 42.0, 246.0, 11.33 | 64.0, 56.67, 16.67, 11.33 |
| PS-WARN-04 | [PS-SMARTSHARPEN-010](interaction/smart-sharpen.md) | range-smart-extra-2.png | 64.67, 42.0, 246.0, 11.33 | 64.0, 56.67, 16.67, 11.33 |
| PS-WARN-04 | [PS-SMARTSHARPEN-011](interaction/smart-sharpen.md) | range-smart-extra-3.png | 64.67, 41.33, 245.33, 12.0 | 64.0, 56.0, 17.33, 12.0 |
| PS-WARN-04 | [PS-SMARTSHARPEN-012](interaction/smart-sharpen.md) | range-smart-extra-4.png | 64.67, 42.0, 246.0, 11.33 | 64.0, 56.67, 16.67, 11.33 |
| PS-WARN-04 | [PS-SMARTSHARPEN-013](interaction/smart-sharpen.md) | range-smart-extra-5.png | 64.67, 42.0, 246.0, 11.33 | 64.0, 56.67, 16.67, 11.33 |
| PS-WARN-04 | [PS-SMARTSHARPEN-014](interaction/smart-sharpen.md) | range-smart-extra-6.png | 64.67, 42.0, 246.0, 11.33 | 64.0, 56.67, 16.67, 11.33 |
| PS-WARN-04 | [PS-NEWSPOT-003](interaction/spot-channel-new.md) | limit-spot-channel-new-6.png | 64.67, 42.0, 246.0, 11.33 | 64.0, 56.67, 16.67, 11.33 |
| PS-WARN-04 | [PS-TONALRANGE-005](interaction/tonal-ranges.md) | range-levels-1.png | 64.67, 42.0, 246.0, 11.33 | 64.0, 56.67, 16.67, 11.33 |
| PS-WARN-04 | [PS-TONALRANGE-007](interaction/tonal-ranges.md) | range-levels-3.png | 64.67, 42.0, 246.0, 11.33 | 64.0, 56.67, 16.67, 11.33 |
| PS-WARN-04 | [PS-TONALRANGE-008](interaction/tonal-ranges.md) | range-levels-4.png | 64.67, 42.0, 246.0, 11.33 | 64.0, 56.67, 16.67, 11.33 |
| PS-WARN-04 | [PS-TONALRANGE-009](interaction/tonal-ranges.md) | range-levels-5.png | 64.67, 42.0, 246.0, 11.33 | 64.0, 56.67, 16.67, 11.33 |
| PS-WARN-05 | [PS-BLURGALLERYRANGE-042](interaction/blurgallery-ranges.md) | _blur-stop-0.png | 64.0, 42.0, 260.0, 11.33 | 64.0, 56.67, 64.67, 11.33 |
| PS-WARN-05 | [PS-BLURGALLERYRANGE-043](interaction/blurgallery-ranges.md) | _blur-stop-same.png | 64.0, 42.0, 260.0, 11.33 | 64.0, 56.67, 64.67, 11.33 |
| PS-WARN-05 | [PS-BLURGALLERYRANGE-044](interaction/blurgallery-ranges.md) | _blur-stop-noise.png | 64.0, 42.0, 260.0, 11.33 | 64.0, 56.67, 64.67, 11.33 |
| PS-WARN-06 | [PS-BLURGALLERYRANGE-030](interaction/blurgallery-ranges.md) | range-path-blur-5.png | 64.67, 42.0, 260.67, 11.33 | 64.0, 56.67, 64.67, 11.33 |
| PS-WARN-06 | [PS-NOISERANGE-005](interaction/noise-ranges.md) | range-smart-sharpen-2.png | 64.67, 42.0, 259.33, 11.33 | 64.67, 56.67, 28.0, 11.33 |
| PS-WARN-06 | [PS-LIMITCANVAS-008](interaction/option-limits-canvas.md) | limit-typeCreateOrEditTool-1.png | 65.33, 41.33, 252.0, 12.0 | 64.67, 56.0, 64.0, 11.33 |
| PS-WARN-06 | [PS-LIMITCANVAS-009](interaction/option-limits-canvas.md) | limit-typeVerticalCreateOrEditTool-1.png | 64.67, 42.0, 257.33, 11.33 | 64.0, 56.0, 64.67, 12.0 |
| PS-WARN-06 | [PS-LIMITCANVAS-010](interaction/option-limits-canvas.md) | limit-typeVerticalCreateMaskTool-1.png | 没看清 | 没看清 |
| PS-WARN-06 | [PS-LIMITCANVAS-011](interaction/option-limits-canvas.md) | limit-typeCreateMaskTool-1.png | 64.67, 42.0, 258.0, 11.33 | 64.0, 56.67, 64.67, 11.33 |
| PS-WARN-06 | [PS-PIXELRANGE-015](interaction/pixel-ranges.md) | range-oil-paint-1.png | 64.67, 42.0, 259.33, 11.33 | 64.67, 56.67, 28.0, 11.33 |
| PS-WARN-06 | [PS-PIXELRANGE-016](interaction/pixel-ranges.md) | range-oil-paint-2.png | 64.67, 42.0, 259.33, 11.33 | 64.67, 56.67, 28.0, 11.33 |
| PS-WARN-06 | [PS-PIXELRANGE-017](interaction/pixel-ranges.md) | range-oil-paint-3.png | 64.67, 42.0, 259.33, 11.33 | 64.67, 56.67, 28.0, 11.33 |
| PS-WARN-06 | [PS-PIXELRANGE-018](interaction/pixel-ranges.md) | range-oil-paint-4.png | 64.67, 42.0, 259.33, 11.33 | 64.67, 56.67, 28.0, 11.33 |
| PS-WARN-06 | [PS-PIXELRANGE-020](interaction/pixel-ranges.md) | range-oil-paint-6.png | 64.67, 42.0, 259.33, 11.33 | 64.67, 56.67, 28.0, 11.33 |
| PS-WARN-07 | [PS-PARAJUSTIFY-006](interaction/paragraph-justify.md) | limit-paragraph-justify-10.png | 64.67, 42.0, 262.0, 11.33 | 64.0, 56.67, 28.67, 11.33 |
| PS-WARN-08 | [PS-BLURRANGE-008](interaction/blur-ranges.md) | range-motion-blur-2.png | 64.67, 42.0, 252.67, 11.33 | 64.0, 56.67, 16.67, 11.33 |
| PS-WARN-08 | [PS-BLURRANGE-009](interaction/blur-ranges.md) | range-box-blur-1.png | 64.67, 42.0, 252.67, 11.33 | 64.0, 56.67, 16.67, 11.33 |
| PS-WARN-08 | [PS-BLURRANGE-011](interaction/blur-ranges.md) | range-shape-blur-1.png | 64.67, 41.33, 250.67, 12.0 | 64.0, 56.0, 17.33, 12.0 |
| PS-WARN-08 | [PS-BLURGALLERYRANGE-041](interaction/blurgallery-ranges.md) | range-field-blur-linked-7.png | 64.67, 42.0, 252.67, 11.33 | 64.0, 56.67, 16.67, 11.33 |
| PS-WARN-08 | [PS-CONTENTAWAREFILLLIMIT-001](interaction/content-aware-fill-limits.md) | range-content-aware-fill-overlay-1.png | 64.67, 42.0, 252.67, 11.33 | 64.0, 56.67, 16.67, 11.33 |
| PS-WARN-08 | [PS-CONTENTAWAREFILLLIMIT-003](interaction/content-aware-fill-limits.md) | range-content-aware-fill-overlay-3.png | 64.67, 42.0, 264.0, 11.33 | 64.0, 56.67, 28.67, 11.33 |
| PS-WARN-08 | [PS-CUSTOMRANGE-026](interaction/custom-ranges.md) | range-custom-filter-26.png | 64.67, 41.33, 252.0, 12.0 | 64.0, 56.0, 17.33, 12.0 |
| PS-WARN-08 | [PS-LIMITCANVAS-005](interaction/option-limits-canvas.md) | limit-perspectiveCropTool-1.png | 64.67, 42.0, 248.67, 11.33 | 64.0, 56.0, 124.67, 12.0 |
| PS-WARN-08 | [PS-LIMITCANVAS-006](interaction/option-limits-canvas.md) | limit-perspectiveCropTool-2.png | 64.67, 42.0, 248.67, 11.33 | 64.0, 56.67, 124.67, 11.33 |
| PS-WARN-08 | [PS-LIMITSHAPE-002](interaction/option-limits-shape.md) | limit-framedGroupTool-2.png | 64.67, 41.33, 247.33, 12.0 | 64.0, 56.0, 124.0, 12.0 |
| PS-WARN-08 | [PS-LIMITSHAPE-006](interaction/option-limits-shape.md) | limit-rectangleTool-4.png | 64.67, 41.33, 248.0, 12.0 | 64.0, 56.0, 124.67, 12.0 |
| PS-WARN-08 | [PS-LIMITSHAPE-013](interaction/option-limits-shape.md) | limit-triangleTool-4.png | 66.0, 41.33, 241.33, 11.33 | 65.33, 55.33, 121.33, 12.0 |
| PS-WARN-08 | [PS-LIMITSHAPE-018](interaction/option-limits-shape.md) | limit-polygonTool-5.png | 64.67, 42.0, 248.67, 11.33 | 64.0, 56.67, 124.67, 11.33 |
| PS-WARN-08 | [PS-LIMITSHAPE-023](interaction/option-limits-shape.md) | limit-StarTool-5.png | 64.67, 42.0, 248.67, 11.33 | 64.0, 56.67, 124.67, 11.33 |
| PS-WARN-08 | [PS-LIMITSHAPE-024](interaction/option-limits-shape.md) | limit-StarTool-6.png | 64.67, 42.0, 248.67, 11.33 | 64.0, 56.67, 124.67, 11.33 |
| PS-WARN-08 | [PS-PARAJUSTIFY-004](interaction/paragraph-justify.md) | limit-paragraph-justify-7.png | 65.33, 41.33, 260.67, 12.0 | 64.67, 56.0, 28.67, 12.0 |
| PS-WARN-08 | [PS-PARAJUSTIFY-009](interaction/paragraph-justify.md) | limit-paragraph-justify-14.png | 64.67, 42.0, 264.0, 11.33 | 64.0, 56.67, 28.67, 11.33 |
| PS-WARN-08 | [PS-SELECTANDMASKLIMIT-001](interaction/select-and-mask-limits.md) | range-select-and-mask-1.png | 64.67, 42.0, 252.67, 11.33 | 64.0, 56.67, 16.67, 11.33 |
| PS-WARN-09 | [PS-CUSTOMRANGE-027](interaction/custom-ranges.md) | range-custom-filter-27.png | 64.67, 42.0, 264.67, 11.33 | 64.0, 56.67, 28.67, 11.33 |
| PS-WARN-09 | [PS-NOISERANGE-015](interaction/noise-ranges.md) | range-offset-1.png | 64.67, 42.0, 264.67, 11.33 | 64.0, 56.67, 28.67, 11.33 |
| PS-WARN-09 | [PS-NOISERANGE-016](interaction/noise-ranges.md) | range-offset-2.png | 64.67, 42.0, 264.67, 11.33 | 64.0, 56.67, 28.67, 11.33 |
| PS-WARN-09 | [PS-NOISERANGE-019](interaction/noise-ranges.md) | range-offset-wide-1.png | 64.67, 42.0, 264.67, 11.33 | 64.0, 56.67, 28.67, 11.33 |
| PS-WARN-09 | [PS-NOISERANGE-020](interaction/noise-ranges.md) | range-offset-wide-2.png | 64.67, 42.0, 264.67, 11.33 | 64.0, 56.67, 28.67, 11.33 |
| PS-WARN-10 | [PS-HDRRANGE-002](interaction/hdr-ranges.md) | range-hdr-toning-2.png | 64.67, 42.0, 266.0, 11.33 | 64.67, 56.67, 28.0, 11.33 |
| PS-WARN-10 | [PS-HDRRANGE-003](interaction/hdr-ranges.md) | range-hdr-toning-3.png | 64.67, 42.0, 266.0, 11.33 | 64.67, 56.67, 28.0, 11.33 |
| PS-WARN-10 | [PS-LIMITCANVAS-001](interaction/option-limits-canvas.md) | limit-artboardTool-1.png | 64.67, 41.33, 262.67, 12.0 | 64.0, 56.0, 88.67, 12.0 |
| PS-WARN-10 | [PS-LIMITCANVAS-002](interaction/option-limits-canvas.md) | limit-artboardTool-2.png | 64.67, 42.0, 264.0, 11.33 | 64.0, 56.67, 88.67, 11.33 |
| PS-WARN-10 | [PS-PARAJUSTIFY-007](interaction/paragraph-justify.md) | limit-paragraph-justify-11.png | 64.67, 42.0, 256.67, 11.33 | 64.0, 56.67, 16.67, 11.33 |
| PS-WARN-10 | [PS-TONALRANGE-006](interaction/tonal-ranges.md) | range-levels-2.png | 64.67, 41.33, 265.33, 12.0 | 64.67, 56.0, 28.67, 12.0 |
| PS-WARN-11 | [PS-LIMITSELECT-001](interaction/option-limits-select.md) | limit-marqueeRectTool-1.png | 64.67, 42.0, 268.67, 11.33 | 64.0, 56.67, 64.67, 11.33 |
| PS-WARN-11 | [PS-LIMITSELECT-002](interaction/option-limits-select.md) | limit-marqueeEllipTool-1.png | 64.67, 42.0, 268.67, 11.33 | 64.0, 56.67, 64.67, 11.33 |
| PS-WARN-11 | [PS-LIMITSELECT-003](interaction/option-limits-select.md) | limit-marqueeSingleRowTool-1.png | 64.67, 42.0, 268.67, 11.33 | 64.0, 56.0, 64.67, 12.0 |
| PS-WARN-11 | [PS-LIMITSELECT-004](interaction/option-limits-select.md) | limit-marqueeSingleColumnTool-1.png | 64.67, 42.0, 268.67, 11.33 | 64.0, 56.67, 64.67, 11.33 |
| PS-WARN-11 | [PS-LIMITSELECT-006](interaction/option-limits-select.md) | limit-lassoTool-1.png | 64.67, 41.33, 268.0, 12.0 | 64.0, 56.0, 64.67, 12.0 |
| PS-WARN-11 | [PS-LIMITSELECT-007](interaction/option-limits-select.md) | limit-polySelTool-1.png | 66.0, 41.33, 259.33, 11.33 | 66.0, 55.33, 62.67, 11.33 |
| PS-WARN-11 | [PS-LIMITSELECT-008](interaction/option-limits-select.md) | limit-magneticLassoTool-1.png | 64.67, 42.0, 268.67, 11.33 | 64.0, 56.67, 64.67, 11.33 |
| PS-WARN-11 | [PS-SELECTANDMASKLIMIT-005](interaction/select-and-mask-limits.md) | range-select-and-mask-5.png | 65.33, 41.33, 264.0, 12.0 | 64.67, 56.0, 64.0, 11.33 |
| PS-WARN-12 | [PS-BLURGALLERYRANGE-006](interaction/blurgallery-ranges.md) | range-field-blur-7.png | 64.67, 42.0, 259.33, 11.33 | 64.0, 56.0, 17.33, 12.0 |
| PS-WARN-12 | [PS-BLURGALLERYRANGE-018](interaction/blurgallery-ranges.md) | range-iris-blur-7.png | 64.67, 42.0, 259.33, 11.33 | 64.0, 56.67, 16.67, 11.33 |
| PS-WARN-12 | [PS-BLURGALLERYRANGE-026](interaction/blurgallery-ranges.md) | range-tilt-shift-8.png | 64.67, 42.0, 259.33, 11.33 | 64.0, 56.67, 16.67, 11.33 |
| PS-WARN-12 | [PS-HDRRANGE-004](interaction/hdr-ranges.md) | range-hdr-toning-4.png | 64.67, 42.0, 270.67, 11.33 | 64.67, 56.67, 28.0, 11.33 |
| PS-WARN-12 | [PS-LIMITCANVAS-012](interaction/option-limits-canvas.md) | limit-rotateTool-1.png | 64.67, 42.0, 270.0, 11.33 | 64.0, 56.67, 28.67, 11.33 |
| PS-WARN-12 | [PS-LIMITERASE-004](interaction/option-limits-erase.md) | limit-eraserTool-4.png | 64.67, 42.0, 270.0, 11.33 | 64.0, 56.67, 28.67, 11.33 |
| PS-WARN-12 | [PS-LIMITERASE-006](interaction/option-limits-erase.md) | limit-backgroundEraserTool-2.png | 64.67, 42.0, 270.0, 11.33 | 64.0, 56.67, 28.67, 11.33 |
| PS-WARN-12 | [PS-LIMITERASE-012](interaction/option-limits-erase.md) | limit-blurTool-2.png | 64.67, 42.0, 270.0, 11.33 | 64.0, 56.67, 28.67, 11.33 |
| PS-WARN-12 | [PS-LIMITERASE-014](interaction/option-limits-erase.md) | limit-sharpenTool-2.png | 66.0, 41.33, 261.33, 11.33 | 65.33, 55.33, 28.67, 11.33 |
| PS-WARN-12 | [PS-LIMITERASE-016](interaction/option-limits-erase.md) | limit-smudgeTool-2.png | 没看清 | 没看清 |
| PS-WARN-12 | [PS-LIMITERASE-020](interaction/option-limits-erase.md) | limit-dodgeTool-2.png | 65.33, 41.33, 264.67, 12.0 | 64.67, 56.0, 28.67, 11.33 |
| PS-WARN-12 | [PS-LIMITERASE-022](interaction/option-limits-erase.md) | limit-burnInTool-2.png | 64.67, 41.33, 269.33, 12.0 | 64.0, 56.0, 29.33, 12.0 |
| PS-WARN-12 | [PS-LIMITERASE-024](interaction/option-limits-erase.md) | limit-saturationTool-2.png | 64.67, 42.0, 270.0, 11.33 | 64.0, 56.67, 28.67, 11.33 |
| PS-WARN-12 | [PS-LIMITPAINT-003](interaction/option-limits-paint.md) | limit-paintbrushTool-3.png | 64.67, 42.0, 270.0, 11.33 | 64.0, 56.67, 28.67, 11.33 |
| PS-WARN-12 | [PS-LIMITPAINT-006](interaction/option-limits-paint.md) | limit-pencilTool-3.png | 64.67, 42.0, 270.0, 11.33 | 64.0, 56.67, 28.67, 11.33 |
| PS-WARN-12 | [PS-LIMITPAINT-008](interaction/option-limits-paint.md) | limit-colorReplacementBrushTool-2.png | 65.33, 41.33, 266.67, 12.0 | 64.67, 56.0, 28.67, 12.0 |
| PS-WARN-12 | [PS-LIMITPAINT-014](interaction/option-limits-paint.md) | limit-wetBrushTool-6.png | 65.33, 41.33, 266.0, 12.0 | 64.67, 56.0, 28.67, 12.0 |
| PS-WARN-12 | [PS-LIMITPAINT-017](interaction/option-limits-paint.md) | limit-cloneStampTool-3.png | 64.67, 42.0, 270.0, 11.33 | 64.0, 56.0, 28.67, 12.0 |
| PS-WARN-12 | [PS-LIMITPAINT-020](interaction/option-limits-paint.md) | limit-patternStampTool-3.png | 64.67, 42.0, 269.33, 11.33 | 64.0, 56.0, 29.33, 12.0 |
| PS-WARN-12 | [PS-LIMITPAINT-023](interaction/option-limits-paint.md) | limit-historyBrushTool-3.png | 64.67, 42.0, 270.0, 11.33 | 64.0, 56.67, 28.67, 11.33 |
| PS-WARN-12 | [PS-LIMITPAINT-027](interaction/option-limits-paint.md) | limit-artBrushTool-4.png | 64.67, 42.0, 270.0, 11.33 | 64.0, 56.67, 28.67, 11.33 |
| PS-WARN-12 | [PS-LIMITRETOUCH-003](interaction/option-limits-retouch.md) | limit-spotHealingBrushTool-1.png | 64.67, 41.33, 269.33, 12.0 | 64.0, 56.0, 29.33, 12.0 |
| PS-WARN-12 | [PS-LIMITRETOUCH-004](interaction/option-limits-retouch.md) | limit-magicStampTool-1.png | 64.67, 41.33, 268.67, 12.0 | 64.67, 56.0, 28.67, 12.0 |
| PS-WARN-12 | [PS-LIMITSELECT-012](interaction/option-limits-select.md) | limit-quickSelectTool-1.png | 64.67, 42.0, 270.0, 11.33 | 64.0, 56.67, 28.67, 11.33 |
| PS-WARN-12 | [PS-PARAJUSTIFY-005](interaction/paragraph-justify.md) | limit-paragraph-justify-8.png | 64.67, 41.33, 268.0, 12.0 | 64.67, 56.0, 28.67, 12.0 |
| PS-WARN-12 | [PS-PARAJUSTIFY-010](interaction/paragraph-justify.md) | limit-paragraph-justify-15.png | 64.67, 42.0, 270.67, 11.33 | 64.0, 56.67, 28.67, 11.33 |
| PS-WARN-12 | [PS-PARAJUSTIFY-011](interaction/paragraph-justify.md) | limit-paragraph-justify-16.png | 64.67, 42.0, 270.0, 11.33 | 64.0, 56.0, 29.33, 12.0 |
| PS-WARN-13 | [PS-LIMITCANVAS-007](interaction/option-limits-canvas.md) | limit-perspectiveCropTool-3.png | 64.67, 42.0, 270.0, 11.33 | 64.0, 56.67, 64.67, 11.33 |
| PS-WARN-14 | [PS-BLURRANGE-010](interaction/blur-ranges.md) | range-gaussian-blur-1.png | 64.67, 42.0, 272.67, 11.33 | 64.67, 56.67, 28.0, 11.33 |
| PS-WARN-14 | [PS-BLURRANGE-014](interaction/blur-ranges.md) | range-high-pass-1.png | 64.67, 42.0, 272.67, 11.33 | 64.67, 56.67, 28.0, 11.33 |
| PS-WARN-14 | [PS-NOISERANGE-002](interaction/noise-ranges.md) | range-unsharp-mask-2.png | 64.67, 42.0, 272.67, 11.33 | 64.67, 56.67, 28.0, 11.33 |
| PS-WARN-14 | [PS-LIMITSHAPE-004](interaction/option-limits-shape.md) | limit-rectangleTool-2.png | 64.67, 42.0, 270.67, 11.33 | 64.0, 56.67, 88.67, 11.33 |
| PS-WARN-14 | [PS-LIMITSHAPE-005](interaction/option-limits-shape.md) | limit-rectangleTool-3.png | 64.67, 42.0, 270.67, 11.33 | 64.0, 56.0, 88.67, 12.0 |
| PS-WARN-14 | [PS-LIMITSHAPE-008](interaction/option-limits-shape.md) | limit-ellipseTool-2.png | 64.67, 41.33, 270.0, 12.0 | 64.0, 56.0, 88.67, 12.0 |
| PS-WARN-14 | [PS-LIMITSHAPE-009](interaction/option-limits-shape.md) | limit-ellipseTool-3.png | 64.67, 42.0, 270.67, 11.33 | 64.0, 56.67, 88.67, 11.33 |
| PS-WARN-14 | [PS-LIMITSHAPE-011](interaction/option-limits-shape.md) | limit-triangleTool-2.png | 64.67, 42.0, 270.67, 11.33 | 64.0, 56.67, 88.67, 11.33 |
| PS-WARN-14 | [PS-LIMITSHAPE-012](interaction/option-limits-shape.md) | limit-triangleTool-3.png | 65.33, 41.33, 266.0, 12.0 | 64.67, 56.0, 87.33, 11.33 |
| PS-WARN-14 | [PS-LIMITSHAPE-015](interaction/option-limits-shape.md) | limit-polygonTool-2.png | 65.33, 41.33, 266.0, 12.0 | 64.67, 56.0, 87.33, 11.33 |
| PS-WARN-14 | [PS-LIMITSHAPE-016](interaction/option-limits-shape.md) | limit-polygonTool-3.png | 64.67, 41.33, 268.67, 12.0 | 64.67, 56.0, 88.0, 12.0 |
| PS-WARN-14 | [PS-LIMITSHAPE-020](interaction/option-limits-shape.md) | limit-StarTool-2.png | 65.33, 41.33, 267.33, 12.0 | 64.67, 56.0, 88.0, 12.0 |
| PS-WARN-14 | [PS-LIMITSHAPE-021](interaction/option-limits-shape.md) | limit-StarTool-3.png | 64.67, 41.33, 270.0, 12.0 | 64.0, 56.0, 88.67, 12.0 |
| PS-WARN-14 | [PS-LIMITSHAPE-026](interaction/option-limits-shape.md) | limit-lineTool-2.png | 64.67, 42.0, 270.67, 11.33 | 64.0, 56.67, 88.67, 11.33 |
| PS-WARN-14 | [PS-LIMITSHAPE-027](interaction/option-limits-shape.md) | limit-lineTool-3.png | 64.67, 42.0, 270.67, 11.33 | 64.0, 56.67, 88.67, 11.33 |
| PS-WARN-14 | [PS-LIMITSHAPE-028](interaction/option-limits-shape.md) | limit-lineTool-4.png | 64.67, 42.0, 270.67, 11.33 | 64.0, 56.67, 88.67, 11.33 |
| PS-WARN-14 | [PS-LIMITSHAPE-030](interaction/option-limits-shape.md) | limit-customShapeTool-2.png | 64.67, 42.0, 270.67, 11.33 | 64.0, 56.67, 88.67, 11.33 |
| PS-WARN-14 | [PS-LIMITSHAPE-031](interaction/option-limits-shape.md) | limit-customShapeTool-3.png | 64.67, 42.0, 270.67, 11.33 | 64.0, 56.67, 88.67, 11.33 |
| PS-WARN-15 | [PS-BLURRANGE-002](interaction/blur-ranges.md) | range-emboss-1.png | 64.67, 42.0, 264.0, 11.33 | 64.0, 56.67, 16.67, 11.33 |
| PS-WARN-15 | [PS-BLURRANGE-007](interaction/blur-ranges.md) | range-motion-blur-1.png | 64.67, 42.0, 264.0, 11.33 | 64.0, 56.67, 16.67, 11.33 |
| PS-WARN-15 | [PS-BLURGALLERYRANGE-022](interaction/blurgallery-ranges.md) | range-tilt-shift-4.png | 64.67, 42.0, 275.33, 11.33 | 64.0, 56.67, 28.67, 11.33 |
| PS-WARN-15 | [PS-CUSTOMRANGE-001](interaction/custom-ranges.md) | range-custom-filter-1.png | 64.67, 42.0, 264.0, 11.33 | 64.0, 56.67, 16.67, 11.33 |
| PS-WARN-15 | [PS-CUSTOMRANGE-002](interaction/custom-ranges.md) | range-custom-filter-2.png | 64.67, 42.0, 264.0, 11.33 | 64.0, 56.67, 16.67, 11.33 |
| PS-WARN-15 | [PS-CUSTOMRANGE-003](interaction/custom-ranges.md) | range-custom-filter-3.png | 64.67, 42.0, 264.0, 11.33 | 64.0, 56.67, 16.67, 11.33 |
| PS-WARN-15 | [PS-CUSTOMRANGE-004](interaction/custom-ranges.md) | range-custom-filter-4.png | 64.67, 42.0, 264.0, 11.33 | 64.0, 56.67, 16.67, 11.33 |
| PS-WARN-15 | [PS-CUSTOMRANGE-005](interaction/custom-ranges.md) | range-custom-filter-5.png | 64.67, 42.0, 264.0, 11.33 | 64.0, 56.67, 16.67, 11.33 |
| PS-WARN-15 | [PS-CUSTOMRANGE-006](interaction/custom-ranges.md) | range-custom-filter-6.png | 64.67, 42.0, 264.0, 11.33 | 64.0, 56.67, 16.67, 11.33 |
| PS-WARN-15 | [PS-CUSTOMRANGE-007](interaction/custom-ranges.md) | range-custom-filter-7.png | 64.67, 42.0, 264.0, 11.33 | 64.0, 56.67, 16.67, 11.33 |
| PS-WARN-15 | [PS-CUSTOMRANGE-008](interaction/custom-ranges.md) | range-custom-filter-8.png | 64.67, 42.0, 264.0, 11.33 | 64.0, 56.67, 16.67, 11.33 |
| PS-WARN-15 | [PS-CUSTOMRANGE-009](interaction/custom-ranges.md) | range-custom-filter-9.png | 64.67, 42.0, 264.0, 11.33 | 64.0, 56.67, 16.67, 11.33 |
| PS-WARN-15 | [PS-CUSTOMRANGE-010](interaction/custom-ranges.md) | range-custom-filter-10.png | 64.67, 42.0, 264.0, 11.33 | 64.0, 56.67, 16.67, 11.33 |
| PS-WARN-15 | [PS-CUSTOMRANGE-011](interaction/custom-ranges.md) | range-custom-filter-11.png | 64.67, 42.0, 264.0, 11.33 | 64.0, 56.67, 16.67, 11.33 |
| PS-WARN-15 | [PS-CUSTOMRANGE-012](interaction/custom-ranges.md) | range-custom-filter-12.png | 64.67, 42.0, 264.0, 11.33 | 64.0, 56.67, 16.67, 11.33 |
| PS-WARN-15 | [PS-CUSTOMRANGE-013](interaction/custom-ranges.md) | range-custom-filter-13.png | 64.67, 42.0, 264.0, 11.33 | 64.0, 56.67, 16.67, 11.33 |
| PS-WARN-15 | [PS-CUSTOMRANGE-014](interaction/custom-ranges.md) | range-custom-filter-14.png | 64.67, 42.0, 264.0, 11.33 | 64.0, 56.67, 16.67, 11.33 |
| PS-WARN-15 | [PS-CUSTOMRANGE-015](interaction/custom-ranges.md) | range-custom-filter-15.png | 64.67, 42.0, 264.0, 11.33 | 64.0, 56.0, 17.33, 12.0 |
| PS-WARN-15 | [PS-CUSTOMRANGE-016](interaction/custom-ranges.md) | range-custom-filter-16.png | 64.67, 41.33, 262.67, 12.0 | 64.0, 56.0, 17.33, 12.0 |
| PS-WARN-15 | [PS-CUSTOMRANGE-017](interaction/custom-ranges.md) | range-custom-filter-17.png | 64.67, 42.0, 263.33, 11.33 | 64.0, 56.0, 17.33, 12.0 |
| PS-WARN-15 | [PS-CUSTOMRANGE-018](interaction/custom-ranges.md) | range-custom-filter-18.png | 64.67, 41.33, 262.67, 12.0 | 64.0, 56.0, 17.33, 12.0 |
| PS-WARN-15 | [PS-CUSTOMRANGE-019](interaction/custom-ranges.md) | range-custom-filter-19.png | 64.67, 42.0, 264.0, 11.33 | 64.0, 56.67, 16.67, 11.33 |
| PS-WARN-15 | [PS-CUSTOMRANGE-020](interaction/custom-ranges.md) | range-custom-filter-20.png | 64.67, 42.0, 264.0, 11.33 | 64.0, 56.67, 16.67, 11.33 |
| PS-WARN-15 | [PS-CUSTOMRANGE-021](interaction/custom-ranges.md) | range-custom-filter-21.png | 64.67, 42.0, 264.0, 11.33 | 64.0, 56.67, 16.67, 11.33 |
| PS-WARN-15 | [PS-CUSTOMRANGE-022](interaction/custom-ranges.md) | range-custom-filter-22.png | 64.67, 42.0, 264.0, 11.33 | 64.0, 56.67, 16.67, 11.33 |
| PS-WARN-15 | [PS-CUSTOMRANGE-023](interaction/custom-ranges.md) | range-custom-filter-23.png | 64.67, 41.33, 263.33, 12.0 | 64.0, 56.0, 17.33, 12.0 |
| PS-WARN-15 | [PS-CUSTOMRANGE-024](interaction/custom-ranges.md) | range-custom-filter-24.png | 64.67, 42.0, 264.0, 11.33 | 64.0, 56.67, 16.67, 11.33 |
| PS-WARN-15 | [PS-CUSTOMRANGE-025](interaction/custom-ranges.md) | range-custom-filter-25.png | 64.67, 42.0, 264.0, 11.33 | 64.0, 56.67, 16.67, 11.33 |
| PS-WARN-15 | [PS-HDRRANGE-005](interaction/hdr-ranges.md) | range-hdr-toning-5.png | 64.67, 42.0, 264.0, 11.33 | 64.0, 56.67, 16.67, 11.33 |
| PS-WARN-15 | [PS-HDRRANGE-006](interaction/hdr-ranges.md) | range-hdr-toning-6.png | 64.67, 42.0, 264.0, 11.33 | 64.0, 56.67, 16.67, 11.33 |
| PS-WARN-15 | [PS-HDRRANGE-007](interaction/hdr-ranges.md) | range-hdr-toning-7.png | 64.67, 42.0, 264.0, 11.33 | 64.0, 56.67, 16.67, 11.33 |
| PS-WARN-15 | [PS-HDRRANGE-008](interaction/hdr-ranges.md) | range-hdr-toning-8.png | 64.67, 42.0, 264.0, 11.33 | 64.0, 56.67, 16.67, 11.33 |
| PS-WARN-15 | [PS-HDRRANGE-009](interaction/hdr-ranges.md) | range-hdr-toning-9.png | 64.67, 42.0, 264.0, 11.33 | 64.0, 56.67, 16.67, 11.33 |
| PS-WARN-15 | [PS-MATCHRANGE-005](interaction/match-ranges.md) | range-replace-color-2.png | 64.67, 41.33, 263.33, 12.0 | 64.0, 56.0, 17.33, 12.0 |
| PS-WARN-15 | [PS-MATCHRANGE-006](interaction/match-ranges.md) | range-replace-color-3.png | 64.67, 42.0, 264.0, 11.33 | 64.0, 56.67, 16.67, 11.33 |
| PS-WARN-15 | [PS-MATCHRANGE-007](interaction/match-ranges.md) | range-replace-color-4.png | 64.67, 42.0, 264.0, 11.33 | 64.0, 56.67, 16.67, 11.33 |
| PS-WARN-15 | [PS-NOISERANGE-007](interaction/noise-ranges.md) | range-smart-sharpen-4.png | 64.67, 42.0, 264.0, 11.33 | 64.0, 56.67, 16.67, 11.33 |
| PS-WARN-15 | [PS-PIXELRANGE-019](interaction/pixel-ranges.md) | range-oil-paint-5.png | 64.67, 42.0, 264.0, 11.33 | 64.0, 56.67, 16.67, 11.33 |
| PS-WARN-15 | [PS-SELECTANDMASKLIMIT-007](interaction/select-and-mask-limits.md) | range-select-and-mask-7.png | 64.67, 42.0, 275.33, 11.33 | 64.0, 56.67, 28.67, 11.33 |
| PS-WARN-16 | [PS-BLURGALLERYRANGE-039](interaction/blurgallery-ranges.md) | range-spin-blur-3.png | 66.0, 41.33, 256.0, 11.33 | 66.0, 55.33, 16.0, 11.33 |
| PS-WARN-16 | [PS-LIMITSHAPE-001](interaction/option-limits-shape.md) | limit-framedGroupTool-1.png | 65.33, 41.33, 271.33, 12.0 | 64.67, 56.0, 64.0, 12.0 |
| PS-WARN-16 | [PS-LIMITSHAPE-003](interaction/option-limits-shape.md) | limit-rectangleTool-1.png | 64.67, 42.0, 275.33, 11.33 | 64.0, 56.67, 64.67, 11.33 |
| PS-WARN-16 | [PS-LIMITSHAPE-007](interaction/option-limits-shape.md) | limit-ellipseTool-1.png | 64.67, 41.33, 273.33, 12.0 | 64.67, 56.0, 64.0, 12.0 |
| PS-WARN-16 | [PS-LIMITSHAPE-010](interaction/option-limits-shape.md) | limit-triangleTool-1.png | 64.67, 41.33, 274.67, 12.0 | 64.0, 56.0, 64.67, 12.0 |
| PS-WARN-16 | [PS-LIMITSHAPE-014](interaction/option-limits-shape.md) | limit-polygonTool-1.png | 64.67, 42.0, 275.33, 11.33 | 64.0, 56.67, 64.67, 11.33 |
| PS-WARN-16 | [PS-LIMITSHAPE-019](interaction/option-limits-shape.md) | limit-StarTool-1.png | 64.67, 42.0, 275.33, 11.33 | 64.0, 56.67, 64.67, 11.33 |
| PS-WARN-16 | [PS-LIMITSHAPE-025](interaction/option-limits-shape.md) | limit-lineTool-1.png | 64.67, 42.0, 275.33, 11.33 | 64.0, 56.67, 64.67, 11.33 |
| PS-WARN-16 | [PS-LIMITSHAPE-029](interaction/option-limits-shape.md) | limit-customShapeTool-1.png | 65.33, 41.33, 271.33, 12.0 | 64.67, 56.0, 64.0, 12.0 |
| PS-WARN-17 | [PS-LIMITCANVAS-003](interaction/option-limits-canvas.md) | limit-cropTool-1.png | 没看清 | 没看清 |
| PS-WARN-17 | [PS-LIMITCANVAS-004](interaction/option-limits-canvas.md) | limit-cropTool-2.png | 64.67, 42.0, 276.67, 11.33 | 64.0, 56.67, 40.67, 11.33 |
| PS-WARN-18 | [PS-BLURGALLERYRANGE-001](interaction/blurgallery-ranges.md) | range-field-blur-1.png | 64.67, 42.0, 270.0, 11.33 | 64.0, 56.67, 16.67, 11.33 |
| PS-WARN-18 | [PS-BLURGALLERYRANGE-003](interaction/blurgallery-ranges.md) | range-field-blur-4.png | 64.67, 42.0, 270.0, 11.33 | 64.0, 56.67, 16.67, 11.33 |
| PS-WARN-18 | [PS-BLURGALLERYRANGE-004](interaction/blurgallery-ranges.md) | range-field-blur-5.png | 64.67, 42.0, 270.0, 11.33 | 64.0, 56.67, 16.67, 11.33 |
| PS-WARN-18 | [PS-BLURGALLERYRANGE-007](interaction/blurgallery-ranges.md) | range-field-blur-noise-4.png | 64.67, 42.0, 279.33, 11.33 | 64.67, 56.67, 28.0, 11.33 |
| PS-WARN-18 | [PS-BLURGALLERYRANGE-008](interaction/blurgallery-ranges.md) | range-field-blur-noise-5.png | 64.67, 42.0, 270.0, 11.33 | 64.0, 56.67, 16.67, 11.33 |
| PS-WARN-18 | [PS-BLURGALLERYRANGE-009](interaction/blurgallery-ranges.md) | range-field-blur-noise-6.png | 64.67, 42.0, 270.0, 11.33 | 64.0, 56.67, 16.67, 11.33 |
| PS-WARN-18 | [PS-BLURGALLERYRANGE-010](interaction/blurgallery-ranges.md) | range-field-blur-noise-7.png | 64.67, 42.0, 270.0, 11.33 | 64.0, 56.67, 16.67, 11.33 |
| PS-WARN-18 | [PS-BLURGALLERYRANGE-011](interaction/blurgallery-ranges.md) | range-field-blur-noise-8.png | 64.67, 42.0, 270.0, 11.33 | 64.0, 56.67, 16.67, 11.33 |
| PS-WARN-18 | [PS-BLURGALLERYRANGE-012](interaction/blurgallery-ranges.md) | range-iris-blur-1.png | 64.67, 42.0, 270.0, 11.33 | 64.0, 56.67, 16.67, 11.33 |
| PS-WARN-18 | [PS-BLURGALLERYRANGE-013](interaction/blurgallery-ranges.md) | range-iris-blur-2.png | 64.67, 42.0, 270.0, 11.33 | 64.0, 56.67, 16.67, 11.33 |
| PS-WARN-18 | [PS-BLURGALLERYRANGE-015](interaction/blurgallery-ranges.md) | range-iris-blur-4.png | 64.67, 42.0, 270.0, 11.33 | 64.0, 56.67, 16.67, 11.33 |
| PS-WARN-18 | [PS-BLURGALLERYRANGE-016](interaction/blurgallery-ranges.md) | range-iris-blur-5.png | 64.67, 42.0, 270.0, 11.33 | 64.0, 56.67, 16.67, 11.33 |
| PS-WARN-18 | [PS-BLURGALLERYRANGE-019](interaction/blurgallery-ranges.md) | range-tilt-shift-1.png | 64.67, 41.33, 269.33, 12.0 | 64.0, 56.0, 17.33, 12.0 |
| PS-WARN-18 | [PS-BLURGALLERYRANGE-020](interaction/blurgallery-ranges.md) | range-tilt-shift-2.png | 64.67, 42.0, 270.0, 11.33 | 64.0, 56.67, 16.67, 11.33 |
| PS-WARN-18 | [PS-BLURGALLERYRANGE-023](interaction/blurgallery-ranges.md) | range-tilt-shift-5.png | 64.67, 42.0, 270.0, 11.33 | 64.0, 56.67, 16.67, 11.33 |
| PS-WARN-18 | [PS-BLURGALLERYRANGE-024](interaction/blurgallery-ranges.md) | range-tilt-shift-6.png | 64.67, 41.33, 268.67, 12.0 | 64.0, 56.0, 17.33, 12.0 |
| PS-WARN-18 | [PS-BLURGALLERYRANGE-027](interaction/blurgallery-ranges.md) | range-path-blur-1.png | 64.67, 42.0, 270.0, 11.33 | 64.0, 56.67, 16.67, 11.33 |
| PS-WARN-18 | [PS-BLURGALLERYRANGE-028](interaction/blurgallery-ranges.md) | range-path-blur-3.png | 64.67, 42.0, 270.0, 11.33 | 64.0, 56.67, 16.67, 11.33 |
| PS-WARN-18 | [PS-BLURGALLERYRANGE-029](interaction/blurgallery-ranges.md) | range-path-blur-4.png | 64.67, 42.0, 270.0, 11.33 | 64.0, 56.67, 16.67, 11.33 |
| PS-WARN-18 | [PS-BLURGALLERYRANGE-031](interaction/blurgallery-ranges.md) | range-path-blur-motion-6.png | 64.67, 42.0, 270.0, 11.33 | 64.0, 56.67, 16.67, 11.33 |
| PS-WARN-18 | [PS-BLURGALLERYRANGE-033](interaction/blurgallery-ranges.md) | range-path-blur-noise-6.png | 64.67, 41.33, 278.0, 12.0 | 64.67, 56.0, 28.67, 12.0 |
| PS-WARN-18 | [PS-BLURGALLERYRANGE-034](interaction/blurgallery-ranges.md) | range-path-blur-noise-7.png | 64.67, 41.33, 268.0, 12.0 | 64.67, 56.0, 16.67, 12.0 |
| PS-WARN-18 | [PS-BLURGALLERYRANGE-035](interaction/blurgallery-ranges.md) | range-path-blur-noise-8.png | 64.67, 42.0, 270.0, 11.33 | 64.0, 56.67, 17.33, 11.33 |
| PS-WARN-18 | [PS-BLURGALLERYRANGE-036](interaction/blurgallery-ranges.md) | range-path-blur-noise-9.png | 64.67, 42.0, 270.0, 11.33 | 64.0, 56.67, 16.67, 11.33 |
| PS-WARN-18 | [PS-BLURGALLERYRANGE-037](interaction/blurgallery-ranges.md) | range-path-blur-noise-10.png | 64.67, 42.0, 270.0, 11.33 | 64.0, 56.67, 16.67, 11.33 |
| PS-WARN-18 | [PS-BLURGALLERYRANGE-038](interaction/blurgallery-ranges.md) | range-spin-blur-1.png | 65.33, 41.33, 266.0, 12.0 | 64.67, 56.0, 16.67, 12.0 |
| PS-WARN-18 | [PS-CONTENTAWAREFILLLIMIT-002](interaction/content-aware-fill-limits.md) | range-content-aware-fill-overlay-2.png | 64.67, 42.0, 270.0, 11.33 | 64.0, 56.67, 16.67, 11.33 |
| PS-WARN-18 | [PS-NOISERANGE-014](interaction/noise-ranges.md) | range-add-noise-1.png | 64.67, 42.0, 279.33, 11.33 | 64.67, 56.67, 28.0, 11.33 |
| PS-WARN-18 | [PS-LIMITERASE-001](interaction/option-limits-erase.md) | limit-eraserTool-1.png | 65.33, 41.33, 264.67, 12.0 | 64.67, 56.0, 17.33, 11.33 |
| PS-WARN-18 | [PS-LIMITERASE-002](interaction/option-limits-erase.md) | limit-eraserTool-2.png | 64.67, 42.0, 270.0, 11.33 | 64.0, 56.67, 16.67, 11.33 |
| PS-WARN-18 | [PS-LIMITERASE-003](interaction/option-limits-erase.md) | limit-eraserTool-3.png | 64.67, 41.33, 269.33, 12.0 | 64.0, 56.0, 17.33, 12.0 |
| PS-WARN-18 | [PS-LIMITERASE-005](interaction/option-limits-erase.md) | limit-backgroundEraserTool-1.png | 64.67, 42.0, 270.0, 11.33 | 64.0, 56.67, 16.67, 11.33 |
| PS-WARN-18 | [PS-LIMITERASE-008](interaction/option-limits-erase.md) | limit-magicEraserTool-2.png | 64.67, 41.33, 268.0, 12.0 | 64.67, 56.0, 16.67, 12.0 |
| PS-WARN-18 | [PS-LIMITERASE-009](interaction/option-limits-erase.md) | limit-bucketTool-1.png | 65.33, 41.33, 266.0, 12.0 | 64.67, 56.0, 16.67, 12.0 |
| PS-WARN-18 | [PS-LIMITERASE-011](interaction/option-limits-erase.md) | limit-blurTool-1.png | 64.67, 41.33, 269.33, 12.0 | 64.0, 56.0, 17.33, 12.0 |
| PS-WARN-18 | [PS-LIMITERASE-013](interaction/option-limits-erase.md) | limit-sharpenTool-1.png | 64.67, 42.0, 270.0, 11.33 | 64.0, 56.67, 16.67, 11.33 |
| PS-WARN-18 | [PS-LIMITERASE-015](interaction/option-limits-erase.md) | limit-smudgeTool-1.png | 64.67, 41.33, 268.67, 12.0 | 64.0, 56.0, 17.33, 12.0 |
| PS-WARN-18 | [PS-LIMITERASE-017](interaction/option-limits-erase.md) | limit-adjustmentBrushTool-1.png | 64.67, 41.33, 269.33, 12.0 | 64.0, 56.0, 17.33, 12.0 |
| PS-WARN-18 | [PS-LIMITERASE-018](interaction/option-limits-erase.md) | limit-adjustmentBrushTool-2.png | 64.67, 42.0, 270.0, 11.33 | 64.0, 56.67, 16.67, 11.33 |
| PS-WARN-18 | [PS-LIMITERASE-019](interaction/option-limits-erase.md) | limit-dodgeTool-1.png | 64.67, 42.0, 270.0, 11.33 | 64.0, 56.67, 17.33, 11.33 |
| PS-WARN-18 | [PS-LIMITERASE-021](interaction/option-limits-erase.md) | limit-burnInTool-1.png | 64.67, 42.0, 270.0, 11.33 | 64.0, 56.67, 16.67, 11.33 |
| PS-WARN-18 | [PS-LIMITERASE-023](interaction/option-limits-erase.md) | limit-saturationTool-1.png | 64.67, 42.0, 270.0, 11.33 | 64.0, 56.67, 16.67, 11.33 |
| PS-WARN-18 | [PS-LIMITPAINT-001](interaction/option-limits-paint.md) | limit-paintbrushTool-1.png | 64.67, 42.0, 270.0, 11.33 | 64.0, 56.67, 16.67, 11.33 |
| PS-WARN-18 | [PS-LIMITPAINT-002](interaction/option-limits-paint.md) | limit-paintbrushTool-2.png | 64.67, 41.33, 268.0, 12.0 | 64.0, 56.0, 17.33, 12.0 |
| PS-WARN-18 | [PS-LIMITPAINT-004](interaction/option-limits-paint.md) | limit-pencilTool-1.png | 65.33, 41.33, 265.33, 12.0 | 64.67, 56.0, 17.33, 11.33 |
| PS-WARN-18 | [PS-LIMITPAINT-005](interaction/option-limits-paint.md) | limit-pencilTool-2.png | 65.33, 41.33, 266.0, 12.0 | 64.67, 56.0, 16.67, 11.33 |
| PS-WARN-18 | [PS-LIMITPAINT-007](interaction/option-limits-paint.md) | limit-colorReplacementBrushTool-1.png | 64.67, 42.0, 270.0, 11.33 | 64.0, 56.0, 17.33, 12.0 |
| PS-WARN-18 | [PS-LIMITPAINT-009](interaction/option-limits-paint.md) | limit-wetBrushTool-1.png | 64.67, 41.33, 269.33, 12.0 | 64.0, 56.0, 17.33, 12.0 |
| PS-WARN-18 | [PS-LIMITPAINT-010](interaction/option-limits-paint.md) | limit-wetBrushTool-2.png | 64.67, 42.0, 270.0, 11.33 | 64.0, 56.67, 16.67, 11.33 |
| PS-WARN-18 | [PS-LIMITPAINT-011](interaction/option-limits-paint.md) | limit-wetBrushTool-3.png | 64.67, 41.33, 268.0, 12.0 | 64.67, 56.0, 16.67, 12.0 |
| PS-WARN-18 | [PS-LIMITPAINT-012](interaction/option-limits-paint.md) | limit-wetBrushTool-4.png | 64.67, 41.33, 269.33, 12.0 | 64.0, 56.0, 17.33, 12.0 |
| PS-WARN-18 | [PS-LIMITPAINT-013](interaction/option-limits-paint.md) | limit-wetBrushTool-5.png | 64.67, 42.0, 270.0, 11.33 | 64.0, 56.67, 16.67, 11.33 |
| PS-WARN-18 | [PS-LIMITPAINT-015](interaction/option-limits-paint.md) | limit-cloneStampTool-1.png | 64.67, 41.33, 268.67, 12.0 | 64.0, 56.0, 17.33, 12.0 |
| PS-WARN-18 | [PS-LIMITPAINT-016](interaction/option-limits-paint.md) | limit-cloneStampTool-2.png | 64.67, 42.0, 270.0, 11.33 | 64.0, 56.67, 16.67, 11.33 |
| PS-WARN-18 | [PS-LIMITPAINT-018](interaction/option-limits-paint.md) | limit-patternStampTool-1.png | 65.33, 41.33, 265.33, 12.0 | 64.67, 56.0, 17.33, 11.33 |
| PS-WARN-18 | [PS-LIMITPAINT-019](interaction/option-limits-paint.md) | limit-patternStampTool-2.png | 64.67, 42.0, 270.0, 11.33 | 64.0, 56.67, 16.67, 11.33 |
| PS-WARN-18 | [PS-LIMITPAINT-021](interaction/option-limits-paint.md) | limit-historyBrushTool-1.png | 64.67, 41.33, 268.67, 12.0 | 64.0, 56.0, 17.33, 12.0 |
| PS-WARN-18 | [PS-LIMITPAINT-022](interaction/option-limits-paint.md) | limit-historyBrushTool-2.png | 64.67, 41.33, 269.33, 12.0 | 64.0, 56.0, 17.33, 12.0 |
| PS-WARN-18 | [PS-LIMITPAINT-024](interaction/option-limits-paint.md) | limit-artBrushTool-1.png | 64.67, 42.0, 270.0, 11.33 | 64.0, 56.67, 16.67, 11.33 |
| PS-WARN-18 | [PS-LIMITPAINT-026](interaction/option-limits-paint.md) | limit-artBrushTool-3.png | 64.67, 41.33, 268.67, 12.0 | 64.0, 56.0, 17.33, 12.0 |
| PS-WARN-18 | [PS-LIMITRETOUCH-009](interaction/option-limits-retouch.md) | limit-redEyeTool-1.png | 64.67, 42.0, 270.0, 11.33 | 64.0, 56.67, 16.67, 11.33 |
| PS-WARN-18 | [PS-LIMITRETOUCH-010](interaction/option-limits-retouch.md) | limit-redEyeTool-2.png | 64.67, 42.0, 270.0, 11.33 | 64.0, 56.67, 16.67, 11.33 |
| PS-WARN-18 | [PS-LIMITSELECT-005](interaction/option-limits-select.md) | limit-selectionBrushTool-1.png | 64.67, 42.0, 270.0, 11.33 | 64.0, 56.67, 16.67, 11.33 |
| PS-WARN-18 | [PS-LIMITSELECT-010](interaction/option-limits-select.md) | limit-magneticLassoTool-3.png | 64.67, 42.0, 270.0, 11.33 | 64.0, 56.67, 16.67, 11.33 |
| PS-WARN-18 | [PS-PARAJUSTIFY-003](interaction/paragraph-justify.md) | limit-paragraph-justify-6.png | 64.67, 42.0, 270.0, 11.33 | 64.0, 56.67, 16.67, 11.33 |
| PS-WARN-18 | [PS-PARAJUSTIFY-008](interaction/paragraph-justify.md) | limit-paragraph-justify-12.png | 64.67, 42.0, 270.0, 11.33 | 64.0, 56.67, 16.67, 11.33 |
| PS-WARN-18 | [PS-PARAJUSTIFY-012](interaction/paragraph-justify.md) | limit-paragraph-justify-18.png | 66.0, 41.33, 262.67, 12.0 | 65.33, 56.0, 16.67, 11.33 |
| PS-WARN-18 | [PS-SELECTANDMASKLIMIT-002](interaction/select-and-mask-limits.md) | range-select-and-mask-2.png | 64.67, 42.0, 270.0, 11.33 | 64.0, 56.67, 16.67, 11.33 |
| PS-WARN-18 | [PS-SELECTANDMASKLIMIT-006](interaction/select-and-mask-limits.md) | range-select-and-mask-6.png | 64.67, 42.0, 270.0, 11.33 | 64.0, 56.67, 16.67, 11.33 |
| PS-WARN-18 | [PS-SELECTANDMASKLIMIT-008](interaction/select-and-mask-limits.md) | range-select-and-mask-output-8.png | 64.67, 42.0, 270.0, 11.33 | 64.0, 56.67, 16.67, 11.33 |
| PS-WARN-19 | [PS-DISTORTRANGE-001](interaction/distort-ranges.md) | range-tiles-1.png | 70.67, 59.33, 139.33, 10.67 | 71.33, 74.67, 94.0, 10.67 |
| PS-WARN-19 | [PS-DISTORTRANGE-002](interaction/distort-ranges.md) | range-tiles-2.png | 70.67, 59.33, 139.33, 10.67 | 71.33, 74.67, 94.0, 10.67 |
| PS-WARN-19 | [PS-DISTORTRANGE-012](interaction/distort-ranges.md) | range-zigzag-2.png | 70.67, 59.33, 139.33, 10.67 | 71.33, 74.67, 94.0, 10.67 |
| PS-WARN-20 | [PS-DISTORTRANGE-003](interaction/distort-ranges.md) | range-extrude-1.png | 70.67, 59.33, 146.0, 10.67 | 71.33, 74.67, 94.0, 10.67 |
| PS-WARN-20 | [PS-DISTORTRANGE-004](interaction/distort-ranges.md) | range-extrude-2.png | 70.67, 59.33, 146.0, 10.67 | 71.33, 74.67, 94.0, 10.67 |
| PS-WARN-20 | [PS-DISTORTRANGE-005](interaction/distort-ranges.md) | range-radial-blur-1.png | 70.67, 59.33, 146.0, 10.67 | 71.33, 74.67, 94.0, 10.67 |
| PS-WARN-20 | [PS-PIXELRANGE-001](interaction/pixel-ranges.md) | range-color-halftone-1.png | 70.67, 59.33, 146.0, 10.67 | 71.33, 74.67, 94.0, 10.67 |
| PS-WARN-20 | [PS-PIXELRANGE-006](interaction/pixel-ranges.md) | range-pointillize-1.png | 70.67, 59.33, 146.0, 10.67 | 71.33, 74.67, 94.0, 10.67 |
| PS-WARN-20 | [PS-PIXELRANGE-007](interaction/pixel-ranges.md) | range-crystallize-1.png | 70.67, 59.33, 146.0, 10.67 | 71.33, 74.67, 94.0, 10.67 |
| PS-WARN-20 | [PS-PIXELRANGE-008](interaction/pixel-ranges.md) | range-wave-1.png | 70.67, 59.33, 146.0, 10.67 | 71.33, 74.67, 94.0, 10.67 |
| PS-WARN-20 | [PS-PIXELRANGE-009](interaction/pixel-ranges.md) | range-wave-2.png | 70.67, 59.33, 146.0, 10.67 | 71.33, 74.67, 94.0, 10.67 |
| PS-WARN-20 | [PS-PIXELRANGE-010](interaction/pixel-ranges.md) | range-wave-3.png | 70.67, 59.33, 146.0, 10.67 | 71.33, 74.67, 94.0, 10.67 |
| PS-WARN-20 | [PS-PIXELRANGE-011](interaction/pixel-ranges.md) | range-wave-4.png | 70.67, 59.33, 146.0, 10.67 | 71.33, 74.67, 94.0, 10.67 |
| PS-WARN-20 | [PS-PIXELRANGE-012](interaction/pixel-ranges.md) | range-wave-5.png | 70.67, 59.33, 146.0, 10.67 | 71.33, 74.67, 94.0, 10.67 |
| PS-WARN-20 | [PS-PIXELRANGE-013](interaction/pixel-ranges.md) | range-wave-6.png | 70.67, 59.33, 146.0, 10.67 | 71.33, 74.67, 94.0, 10.67 |
| PS-WARN-20 | [PS-PIXELRANGE-014](interaction/pixel-ranges.md) | range-wave-7.png | 70.67, 59.33, 146.0, 10.67 | 71.33, 74.67, 94.0, 10.67 |
| PS-WARN-20 | [PS-WORKSPACEFILTERRANGE-004](interaction/workspace-filter-ranges.md) | range-lens-blur-1.png | 70.67, 59.33, 146.0, 10.67 | 71.33, 74.67, 94.0, 10.67 |
| PS-WARN-20 | [PS-WORKSPACEFILTERRANGE-005](interaction/workspace-filter-ranges.md) | range-lens-blur-2.png | 70.67, 58.67, 142.0, 11.33 | 70.67, 74.0, 92.0, 10.67 |
| PS-WARN-20 | [PS-WORKSPACEFILTERRANGE-006](interaction/workspace-filter-ranges.md) | range-lens-blur-3.png | 70.67, 59.33, 145.33, 10.67 | 71.33, 74.0, 94.0, 11.33 |
| PS-WARN-20 | [PS-WORKSPACEFILTERRANGE-007](interaction/workspace-filter-ranges.md) | range-lens-blur-4.png | 70.67, 58.67, 142.0, 11.33 | 70.67, 74.0, 92.0, 10.67 |
| PS-WARN-20 | [PS-WORKSPACEFILTERRANGE-008](interaction/workspace-filter-ranges.md) | range-lens-blur-5.png | 70.67, 59.33, 146.0, 10.67 | 71.33, 74.67, 94.0, 10.67 |
| PS-WARN-20 | [PS-WORKSPACEFILTERRANGE-009](interaction/workspace-filter-ranges.md) | range-lens-blur-6.png | 70.67, 58.67, 145.33, 11.33 | 71.33, 74.0, 93.33, 11.33 |
| PS-WARN-20 | [PS-WORKSPACEFILTERRANGE-010](interaction/workspace-filter-ranges.md) | range-lens-blur-7.png | 70.67, 59.33, 146.0, 10.67 | 71.33, 74.67, 94.0, 10.67 |
| PS-WARN-20 | [PS-WORKSPACEFILTERRANGE-011](interaction/workspace-filter-ranges.md) | range-lens-correction-1.png | 70.67, 59.33, 146.0, 10.67 | 71.33, 74.67, 94.0, 10.67 |
| PS-WARN-20 | [PS-WORKSPACEFILTERRANGE-023](interaction/workspace-filter-ranges.md) | range-liquify-2.png | 70.67, 59.33, 146.0, 10.67 | 71.33, 74.67, 94.0, 10.67 |
| PS-WARN-20 | [PS-WORKSPACEFILTERRANGE-024](interaction/workspace-filter-ranges.md) | range-liquify-3.png | 70.67, 59.33, 146.0, 10.67 | 71.33, 74.67, 94.0, 10.67 |
| PS-WARN-20 | [PS-WORKSPACEFILTERRANGE-025](interaction/workspace-filter-ranges.md) | range-liquify-4.png | 70.67, 59.33, 146.0, 10.67 | 71.33, 74.67, 94.0, 10.67 |
| PS-WARN-20 | [PS-WORKSPACEFILTERRANGE-026](interaction/workspace-filter-ranges.md) | range-liquify-5.png | 70.67, 59.33, 146.0, 10.67 | 71.33, 74.67, 94.0, 10.67 |
| PS-WARN-21 | [PS-WORKSPACEFILTERRANGE-001](interaction/workspace-filter-ranges.md) | range-adaptive-wide-angle-1.png | 70.67, 59.33, 152.67, 10.67 | 71.33, 74.67, 94.0, 10.67 |
| PS-WARN-21 | [PS-WORKSPACEFILTERRANGE-021](interaction/workspace-filter-ranges.md) | range-lens-correction-11.png | 70.67, 59.33, 152.67, 10.67 | 71.33, 74.67, 94.0, 10.67 |
| PS-WARN-21 | [PS-WORKSPACEFILTERRANGE-027](interaction/workspace-filter-ranges.md) | range-vanishing-point-1.png | 70.67, 59.33, 152.67, 10.67 | 71.33, 74.67, 94.0, 10.67 |
| PS-WARN-22 | [PS-WORKSPACEFILTERRANGE-017](interaction/workspace-filter-ranges.md) | range-lens-correction-7.png | 70.67, 59.33, 154.67, 10.67 | 71.33, 74.0, 94.0, 11.33 |
| PS-WARN-23 | [PS-WORKSPACEFILTERRANGE-022](interaction/workspace-filter-ranges.md) | range-liquify-1.png | 70.67, 59.33, 159.33, 10.67 | 71.33, 74.67, 94.0, 10.67 |
| PS-WARN-24 | [PS-DISTORTRANGE-008](interaction/distort-ranges.md) | range-ripple-1.png | 70.67, 59.33, 164.0, 10.67 | 71.33, 74.67, 94.0, 10.67 |
| PS-WARN-24 | [PS-DISTORTRANGE-009](interaction/distort-ranges.md) | range-pinch-1.png | 70.67, 59.33, 164.0, 10.67 | 71.33, 74.67, 94.0, 10.67 |
| PS-WARN-24 | [PS-DISTORTRANGE-010](interaction/distort-ranges.md) | range-spherize-1.png | 70.67, 59.33, 164.0, 10.67 | 71.33, 74.67, 94.0, 10.67 |
| PS-WARN-24 | [PS-DISTORTRANGE-011](interaction/distort-ranges.md) | range-zigzag-1.png | 70.67, 59.33, 164.0, 10.67 | 71.33, 74.67, 94.0, 10.67 |
| PS-WARN-24 | [PS-DISTORTRANGE-013](interaction/distort-ranges.md) | range-twirl-1.png | 70.67, 59.33, 164.0, 10.67 | 71.33, 74.67, 94.0, 10.67 |
| PS-WARN-24 | [PS-DISTORTRANGE-014](interaction/distort-ranges.md) | range-displace-1.png | 70.67, 59.33, 164.0, 10.67 | 71.33, 74.67, 94.0, 10.67 |
| PS-WARN-24 | [PS-DISTORTRANGE-015](interaction/distort-ranges.md) | range-displace-2.png | 70.67, 59.33, 164.0, 10.67 | 71.33, 74.67, 94.0, 10.67 |
| PS-WARN-24 | [PS-PIXELRANGE-002](interaction/pixel-ranges.md) | range-color-halftone-2.png | 70.67, 59.33, 164.0, 10.67 | 71.33, 74.67, 94.0, 10.67 |
| PS-WARN-24 | [PS-PIXELRANGE-003](interaction/pixel-ranges.md) | range-color-halftone-3.png | 70.67, 59.33, 164.0, 10.67 | 71.33, 74.67, 94.0, 10.67 |
| PS-WARN-24 | [PS-PIXELRANGE-004](interaction/pixel-ranges.md) | range-color-halftone-4.png | 70.67, 59.33, 164.0, 10.67 | 71.33, 74.67, 94.0, 10.67 |
| PS-WARN-24 | [PS-PIXELRANGE-005](interaction/pixel-ranges.md) | range-color-halftone-5.png | 70.67, 59.33, 164.0, 10.67 | 71.33, 74.67, 94.0, 10.67 |
| PS-WARN-25 | [PS-DISTORTRANGE-006](interaction/distort-ranges.md) | range-smart-blur-1.png | 70.67, 59.33, 164.67, 10.67 | 71.33, 74.67, 94.0, 10.67 |
| PS-WARN-25 | [PS-DISTORTRANGE-007](interaction/distort-ranges.md) | range-smart-blur-2.png | 70.67, 59.33, 164.67, 10.67 | 71.33, 74.67, 94.0, 10.67 |
| PS-WARN-26 | [PS-WORKSPACEFILTERRANGE-002](interaction/workspace-filter-ranges.md) | range-adaptive-wide-angle-2.png | 70.67, 59.33, 171.33, 10.67 | 71.33, 74.67, 94.0, 10.67 |
| PS-WARN-26 | [PS-WORKSPACEFILTERRANGE-003](interaction/workspace-filter-ranges.md) | range-adaptive-wide-angle-3.png | 70.67, 59.33, 171.33, 10.67 | 71.33, 74.67, 94.0, 10.67 |
| PS-WARN-27 | [PS-WORKSPACEFILTERRANGE-016](interaction/workspace-filter-ranges.md) | range-lens-correction-6.png | 70.67, 59.33, 172.67, 10.67 | 71.33, 74.67, 94.0, 10.67 |
| PS-WARN-27 | [PS-WORKSPACEFILTERRANGE-018](interaction/workspace-filter-ranges.md) | range-lens-correction-8.png | 70.67, 59.33, 172.67, 10.67 | 71.33, 74.67, 94.0, 10.67 |
| PS-WARN-27 | [PS-WORKSPACEFILTERRANGE-019](interaction/workspace-filter-ranges.md) | range-lens-correction-9.png | 70.67, 59.33, 172.67, 10.67 | 71.33, 74.67, 94.0, 10.67 |
| PS-WARN-28 | [PS-WORKSPACEFILTERRANGE-020](interaction/workspace-filter-ranges.md) | range-lens-correction-10.png | 70.67, 59.33, 196.0, 10.67 | 71.33, 74.67, 94.0, 10.67 |
| PS-WARN-29 | [PS-WORKSPACEFILTERRANGE-012](interaction/workspace-filter-ranges.md) | range-lens-correction-2.png | 70.67, 59.33, 204.67, 10.67 | 71.33, 74.67, 94.0, 10.67 |
| PS-WARN-29 | [PS-WORKSPACEFILTERRANGE-013](interaction/workspace-filter-ranges.md) | range-lens-correction-3.png | 70.67, 59.33, 204.67, 10.67 | 71.33, 74.67, 94.0, 10.67 |
| PS-WARN-29 | [PS-WORKSPACEFILTERRANGE-014](interaction/workspace-filter-ranges.md) | range-lens-correction-4.png | 70.67, 59.33, 204.67, 10.67 | 71.33, 74.67, 94.0, 10.67 |
| PS-WARN-29 | [PS-WORKSPACEFILTERRANGE-015](interaction/workspace-filter-ranges.md) | range-lens-correction-5.png | 70.67, 59.33, 204.67, 10.67 | 71.33, 74.67, 94.0, 10.67 |
