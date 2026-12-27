# Photoshop 外观索引

Photoshop 27.3.1，Windows 11，简体中文，144 DPI。所有坐标以原图像素除以 1.5 换算到 100%。

共 359 对记录、2253 条用例。350 对包含 layout 数组，共 1524 张已量布局。面板清单 49 项，其中 8 项属服务或联网入口。其余 41 项中，37 项已有实测关联。关联数不表示操作已全部覆盖。

顶层位置和取色见 [工作区](interaction/workspace.md)，此记录用 areas 存放矩形。

## 面板入口

入口状态取自普通像素层、无选区时的窗口菜单。没有固定菜单项的面板，可能只在特定任务空间出现。

| 中文名或接口名 | ID | 入口 | 记录 |
| --- | --- | --- | --- |
| 工具 | `static.toolbar` | 可用 | [background-color](interaction/background-color.md)、[foreground-color](interaction/foreground-color.md)、[tool-groups](interaction/tool-groups.md)、[toolbar](interaction/toolbar.md)、[workspace](interaction/workspace.md) |
| 选项 | `static.options` | 可用 | [option-limits-canvas](interaction/option-limits-canvas.md)、[option-limits-erase](interaction/option-limits-erase.md)、[option-limits-paint](interaction/option-limits-paint.md)、[option-limits-retouch](interaction/option-limits-retouch.md)、[option-limits-select](interaction/option-limits-select.md)、[option-limits-shape](interaction/option-limits-shape.md)、[option-lists](interaction/option-lists.md)、[options](interaction/options.md)、[workspace](interaction/workspace.md) |
| 动作 | `static.actions` | 可用 | [action-new](interaction/action-new.md)、[action-set-new](interaction/action-set-new.md)、[actions](interaction/actions.md)、[actions-playback](interaction/actions-playback.md) |
| 渐变 | `static.gradients` | 可用 | [gradient-group-new](interaction/gradient-group-new.md)、[gradient-preset-new](interaction/gradient-preset-new.md)、[gradients](interaction/gradients.md) |
| 样式 | `static.styles` | 可用 | [style-group-new](interaction/style-group-new.md)、[styles](interaction/styles.md) |
| 色板 | `static.swatches` | 可用 | [swatch-group-new](interaction/swatch-group-new.md)、[swatch-new](interaction/swatch-new.md)、[swatches](interaction/swatches.md) |
| 图案 | `static.patterns` | 可用 | [pattern-group-new](interaction/pattern-group-new.md)、[pattern-new](interaction/pattern-new.md)、[patterns](interaction/patterns.md) |
| 直方图 | `static.histogram` | 可用 | [histogram](interaction/histogram.md) |
| 信息 | `static.info` | 可用 | [info](interaction/info.md)、[info-options](interaction/info-options.md) |
| 路径 | `static.paths` | 可用 | [path-new](interaction/path-new.md)、[paths](interaction/paths.md)、[paths-options](interaction/paths-options.md) |
| 形状 | `static.customshapes` | 可用 | [shape-group-new](interaction/shape-group-new.md)、[shapes](interaction/shapes.md) |
| 工具预设 | `static.toolpresets` | 可用 | [tool-preset-new](interaction/tool-preset-new.md)、[tool-presets](interaction/tool-presets.md) |
| 颜色 | `static.picker` | 可用 | [background-color](interaction/background-color.md)、[color](interaction/color.md)、[foreground-color](interaction/foreground-color.md)、[gallery-controls](interaction/gallery-controls.md)、[workspace](interaction/workspace.md) |
| 通道 | `static.channels` | 可用 | [channel-new](interaction/channel-new.md)、[channels](interaction/channels.md)、[channels-options](interaction/channels-options.md)、[spot-channel-new](interaction/spot-channel-new.md) |
| 图层 | `static.layers` | 可用 | [blend-modes](interaction/blend-modes.md)、[clipping](interaction/clipping.md)、[decontaminate](interaction/decontaminate.md)、[layer-style](interaction/layer-style.md)、[layer-style-order](interaction/layer-style-order.md)、[layers](interaction/layers.md)、[layers-options](interaction/layers-options.md)、[rename-layer](interaction/rename-layer.md)、[workspace](interaction/workspace.md) |
| 图层复合 | `static.comps` | 可用 | [comp-new](interaction/comp-new.md)、[layer-comps](interaction/layer-comps.md) |
| 时间轴 | `static.animation` | 可用 | [timeline](interaction/timeline.md)、[timeline-options](interaction/timeline-options.md) |
| 仿制源 | `static.clonesource` | 可用 | [clone-source](interaction/clone-source.md) |
| 测量记录 | `static.measurement` | 可用 | [measurement-log](interaction/measurement-log.md) |
| Transmute Sandbox | `static.transmutesandbox` | 未对应 | 未测 |
| 历史记录 | `static.history` | 可用 | [history](interaction/history.md)、[history-options](interaction/history-options.md)、[history-snapshot](interaction/history-snapshot.md) |
| 导航器 | `static.navigator` | 可用 | [navigator](interaction/navigator.md)、[navigator-options](interaction/navigator-options.md) |
| 预览 | `static.patchmatchfillpreview` | 未对应 | [content-aware-fill](interaction/content-aware-fill.md)、[content-aware-fill-limits](interaction/content-aware-fill-limits.md) |
| 字符 | `static.textcharacter` | 可用 | [character](interaction/character.md) |
| 段落 | `static.textparagraph` | 可用 | [paragraph](interaction/paragraph.md)、[paragraph-hyphen](interaction/paragraph-hyphen.md)、[paragraph-justify](interaction/paragraph-justify.md) |
| 字符样式 | `static.textcharstyle` | 可用 | [character-styles](interaction/character-styles.md) |
| 段落样式 | `static.textparastyle` | 可用 | [paragraph-style-options](interaction/paragraph-style-options.md)、[paragraph-styles](interaction/paragraph-styles.md) |
| 字形 | `static.textglyphspanel` | 可用 | [glyphs](interaction/glyphs.md) |
| 注释 | `static.annotation` | 可用 | [notes](interaction/notes.md) |
| 属性 | `static.properties` | 可用 | [properties](interaction/properties.md)、[properties-adjustments](interaction/properties-adjustments.md)、[properties-artboard](interaction/properties-artboard.md)、[properties-mask](interaction/properties-mask.md)、[properties-multi](interaction/properties-multi.md)、[properties-pixel](interaction/properties-pixel.md)、[properties-shape](interaction/properties-shape.md)、[properties-smart-object](interaction/properties-smart-object.md)、[properties-type](interaction/properties-type.md)、[workspace](interaction/workspace.md) |
| Content Credentials (Beta) | `dynamic.uxp/com.adobe.cai.uxp/panel` | 隐藏 | 仅记入口 |
| 库 | `dynamic.uxp/com.adobe.cclibrariespanel/ccLibrariesPanel` | 可用 | 仅记入口 |
| 注释 | `dynamic.uxp/com.adobe.ccx.comments-webview/ccx-comments-uxp-webview` | 未对应 | 仅记入口 |
| Invite to Edit | `dynamic.uxp/com.adobe.ccx.sharesheet/invite` | 未对应 | 仅记入口 |
| Share for Review | `dynamic.uxp/com.adobe.ccx.sharesheet/review` | 未对应 | 仅记入口 |
| 版本历史记录 | `dynamic.uxp/com.adobe.ccx.timeline/ccxTimeline` | 未对应 | 仅记入口 |
| 材质 | `dynamic.uxp/com.adobe.photoshop-material-filters/substanceMaterialPanel` | 可用 | [materials](interaction/materials.md)、[parametric-properties](interaction/parametric-properties.md) |
| 参数滤镜 | `dynamic.uxp/com.adobe.photoshop-material-filters/substanceFilterPanel` | 未对应 | 未测 |
| 参数属性 | `dynamic.uxp/com.adobe.photoshop-material-filters/substancePropertiesPanel` | 未对应 | [parametric-properties](interaction/parametric-properties.md) |
| 调整 | `static.create` | 可用 | [adjustments](interaction/adjustments.md) |
| 插件 | `dynamic.uxp/com.adobe.pluginspanel/pluginsPanel` | 未对应 | 仅记入口 |
| 画笔设置 | `static.brushstyler` | 可用 | [brush-profile](interaction/brush-profile.md)、[brush-settings](interaction/brush-settings.md) |
| 画笔 | `static.brushpresets` | 可用 | [brush-group-new](interaction/brush-group-new.md)、[brushes](interaction/brushes.md) |
| OpenColorIO | `static.ocio` | 隐藏 | 未测 |
| 属性 | `static.smartbrush` | 未对应 | [select-and-mask](interaction/select-and-mask.md)、[select-and-mask-limits](interaction/select-and-mask-limits.md) |
| 内容识别填充 | `static.patchmatch` | 未对应 | [content-aware-fill](interaction/content-aware-fill.md)、[content-aware-fill-limits](interaction/content-aware-fill-limits.md) |
| 库 | `dynamic.swf.csxs.com.adobe.DesignLibraries.angular` | 可用 | 仅记入口 |
| 上下文任务栏 | `contextual-task-bar` | 可用 | [contextual-task-bar](interaction/contextual-task-bar.md)、[transform-options](interaction/transform-options.md) |
| 画布 HUD | `canvas-hud` | 灰显 | 未测 |

## 窗口、面板及其他布局

布局数按 JSON 的 layout 逐张统计，包含不同页签和状态。最小、拉宽列仅计截图名以 -min、-wide 结尾的布局。0 表示没有该后缀的记录，不能据此断定宽度固定。菜单列只统计同一份记录中 menuGroups 的一级命令，不含分隔线。属性面板分状态记录的菜单见 [调整属性](interaction/properties-adjustments.md)。

| 记录 | 用例 | 布局 | 最小 | 拉宽 | 菜单 |
| --- | ---: | ---: | ---: | ---: | ---: |
| [新建动作](interaction/action-new.md) | 2 | 1 | 0 | 0 | — |
| [新建组](interaction/action-set-new.md) | 2 | 1 | 0 | 0 | — |
| [回放选项](interaction/actions-playback.md) | 4 | 3 | 0 | 0 | — |
| [动作](interaction/actions.md) | 5 | 4 | 1 | 1 | 31 |
| [自适应广角](interaction/adaptive-wide-angle.md) | 4 | 3 | 1 | 0 | — |
| [添加杂色](interaction/add-noise.md) | 2 | 1 | 0 | 0 | — |
| [调整](interaction/adjustments.md) | 5 | 4 | 1 | 1 | 34 |
| [应用数据组](interaction/apply-data-set.md) | 2 | 1 | 0 | 0 | — |
| [应用图像](interaction/apply-image.md) | 2 | 1 | 0 | 0 | — |
| [从图层新建画板](interaction/artboard-from-layers.md) | 2 | 1 | 0 | 0 | — |
| [画板至文件](interaction/artboards-to-files.md) | 2 | 1 | 0 | 0 | — |
| [将画板导出到 PDF](interaction/artboards-to-pdf.md) | 2 | 1 | 0 | 0 | — |
| [指定配置文件](interaction/assign-profile.md) | 2 | 1 | 0 | 0 | — |
| [自动对齐图层](interaction/auto-align.md) | 2 | 1 | 0 | 0 | — |
| [自动混合图层](interaction/auto-blend.md) | 2 | 1 | 0 | 0 | — |
| [镜头校正](interaction/auto-lens-correction.md) | 2 | 1 | 0 | 0 | — |
| [AVIF 选项](interaction/avif-options.md) | 2 | 1 | 0 | 0 | — |
| [拾色器（背景色）](interaction/background-color.md) | 2 | 1 | 0 | 0 | — |
| [批处理](interaction/batch.md) | 2 | 1 | 0 | 0 | — |
| [位图](interaction/bitmap.md) | 2 | 1 | 0 | 0 | — |
| [黑白](interaction/black-white.md) | 2 | 1 | 0 | 0 | — |
| [边缘、模糊与像素化输入边界](interaction/blur-ranges.md) | 14 | 14 | 0 | 0 | — |
| [模糊画廊输入边界](interaction/blurgallery-ranges.md) | 44 | 44 | 0 | 0 | — |
| [BMP 选项](interaction/bmp-options.md) | 2 | 1 | 0 | 0 | — |
| [边界选区](interaction/border.md) | 2 | 1 | 0 | 0 | — |
| [方框模糊](interaction/box-blur.md) | 2 | 1 | 0 | 0 | — |
| [亮度/对比度](interaction/brightness-contrast.md) | 2 | 1 | 0 | 0 | — |
| [浏览](interaction/browse-scripts.md) | 4 | 3 | 1 | 1 | — |
| [新建画笔组（组名称）](interaction/brush-group-new.md) | 2 | 1 | 0 | 0 | — |
| [画笔设置](interaction/brush-settings.md) | 78 | 18 | 1 | 1 | 6 |
| [画笔](interaction/brushes.md) | 5 | 5 | 1 | 1 | 18 |
| [计算](interaction/calculations.md) | 2 | 1 | 0 | 0 | — |
| [Camera Raw 滤镜](interaction/camera-raw-filter.md) | 5 | 3 | 1 | 0 | — |
| [Camera Raw 首选项](interaction/camera-raw-preferences.md) | 7 | 6 | 0 | 0 | — |
| [画布大小](interaction/canvas-size.md) | 2 | 1 | 0 | 0 | — |
| [通道混和器](interaction/channel-mixer.md) | 2 | 1 | 0 | 0 | — |
| [新建通道](interaction/channel-new.md) | 3 | 2 | 0 | 0 | — |
| [通道面板选项](interaction/channels-options.md) | 2 | 1 | 0 | 0 | — |
| [通道](interaction/channels.md) | 5 | 5 | 1 | 1 | 11 |
| [字符样式](interaction/character-styles.md) | 5 | 4 | 1 | 1 | 12 |
| [字符](interaction/character.md) | 15 | 12 | 0 | 0 | 20 |
| [仿制源](interaction/clone-source.md) | 11 | 9 | 0 | 0 | 13 |
| [色彩平衡](interaction/color-balance.md) | 2 | 1 | 0 | 0 | — |
| [彩色半调](interaction/color-halftone.md) | 2 | 1 | 0 | 0 | — |
| [颜色查找](interaction/color-lookup.md) | 2 | 1 | 0 | 0 | — |
| [颜色范围](interaction/color-range.md) | 2 | 1 | 0 | 0 | — |
| [颜色与通道输入边界](interaction/color-ranges.md) | 31 | 1 | 0 | 0 | — |
| [颜色设置](interaction/color-settings.md) | 2 | 1 | 0 | 0 | — |
| [颜色表](interaction/color-table.md) | 2 | 1 | 0 | 0 | — |
| [颜色](interaction/color.md) | 5 | 4 | 1 | 1 | 18 |
| [新建图层复合](interaction/comp-new.md) | 2 | 1 | 0 | 0 | — |
| [图层复合导出到文件](interaction/comps-to-files.md) | 2 | 1 | 0 | 0 | — |
| [将图层复合导出到 PDF（未保存）](interaction/comps-to-pdf-unsaved.md) | 2 | 1 | 0 | 0 | — |
| [将图层复合导出到 PDF](interaction/comps-to-pdf.md) | 2 | 1 | 0 | 0 | — |
| [条件模式更改](interaction/conditional-mode-change.md) | 2 | 1 | 0 | 0 | — |
| [联系表 II](interaction/contact-sheet.md) | 2 | 1 | 0 | 0 | — |
| [内容识别填充](interaction/content-aware-fill-limits.md) | 3 | 3 | 0 | 0 | — |
| [内容识别填充](interaction/content-aware-fill.md) | 7 | 6 | 0 | 0 | — |
| [上下文任务栏](interaction/contextual-task-bar.md) | 3 | 3 | 0 | 0 | — |
| [收缩选区](interaction/contract.md) | 2 | 1 | 0 | 0 | — |
| [转换为配置文件](interaction/convert-profile.md) | 2 | 1 | 0 | 0 | — |
| [转换为链接对象](interaction/convert-to-linked.md) | 4 | 3 | 1 | 1 | — |
| [创建快捷批处理](interaction/create-droplet.md) | 2 | 1 | 0 | 0 | — |
| [晶格化](interaction/crystallize.md) | 2 | 1 | 0 | 0 | — |
| [曲线](interaction/curves.md) | 2 | 1 | 0 | 0 | — |
| [存储像素长宽比](interaction/custom-aspect.md) | 2 | 1 | 0 | 0 | — |
| [自定](interaction/custom-filter.md) | 2 | 1 | 0 | 0 | — |
| [自定校样条件](interaction/custom-proof.md) | 2 | 1 | 0 | 0 | — |
| [自定滤镜输入边界](interaction/custom-ranges.md) | 27 | 27 | 0 | 0 | — |
| [自定义工具栏](interaction/customize-toolbar.md) | 4 | 3 | 1 | 1 | — |
| [数据组作为文件](interaction/data-sets-to-files.md) | 2 | 1 | 0 | 0 | — |
| [数据组](interaction/data-sets.md) | 4 | 3 | 1 | 1 | — |
| [逐行](interaction/de-interlace.md) | 2 | 1 | 0 | 0 | — |
| [颜色净化](interaction/decontaminate.md) | 3 | 2 | 0 | 0 | — |
| [画笔名称](interaction/define-brush.md) | 2 | 1 | 0 | 0 | — |
| [图案名称](interaction/define-pattern.md) | 2 | 1 | 0 | 0 | — |
| [定义自定形状](interaction/define-shape.md) | 2 | 1 | 0 | 0 | — |
| [去边](interaction/defringe.md) | 2 | 1 | 0 | 0 | — |
| [载入多个 DICOM 文件](interaction/dicom-files.md) | 4 | 3 | 1 | 1 | — |
| [扩散](interaction/diffuse.md) | 2 | 1 | 0 | 0 | — |
| [置换](interaction/displace.md) | 2 | 1 | 0 | 0 | — |
| [扭曲、拼贴、凸出与模糊输入边界](interaction/distort-ranges.md) | 15 | 15 | 0 | 0 | — |
| [文档标签和排列](interaction/document-tabs.md) | 13 | 13 | 0 | 0 | — |
| [双色调选项](interaction/duotone.md) | 2 | 1 | 0 | 0 | — |
| [复制图像](interaction/duplicate-image.md) | 2 | 1 | 0 | 0 | — |
| [复制图层](interaction/duplicate-layer.md) | 2 | 1 | 0 | 0 | — |
| [蒙尘与划痕](interaction/dust-scratches.md) | 2 | 1 | 0 | 0 | — |
| [浮雕效果](interaction/emboss.md) | 2 | 1 | 0 | 0 | — |
| [EPS 选项](interaction/eps-options.md) | 2 | 1 | 0 | 0 | — |
| [色调均化](interaction/equalize.md) | 3 | 2 | 0 | 0 | — |
| [扩展选区](interaction/expand.md) | 2 | 1 | 0 | 0 | — |
| [导出为](interaction/export-as.md) | 4 | 3 | 1 | 1 | — |
| [导出内容](interaction/export-contents.md) | 4 | 3 | 1 | 1 | — |
| [将图层导出到文件](interaction/export-layers.md) | 2 | 1 | 0 | 0 | — |
| [颜色查找表](interaction/export-lookup.md) | 2 | 1 | 0 | 0 | — |
| [曝光度](interaction/exposure.md) | 2 | 1 | 0 | 0 | — |
| [凸出](interaction/extrude.md) | 2 | 1 | 0 | 0 | — |
| [渐隐](interaction/fade.md) | 2 | 1 | 0 | 0 | — |
| [羽化选区](interaction/feather.md) | 2 | 1 | 0 | 0 | — |
| [纤维](interaction/fibers.md) | 2 | 1 | 0 | 0 | — |
| [场景模糊](interaction/field-blur.md) | 7 | 6 | 1 | 1 | — |
| [文件简介](interaction/file-info.md) | 14 | 13 | 1 | 1 | — |
| [渐变填充](interaction/fill-gradient.md) | 2 | 1 | 0 | 0 | — |
| [图案填充](interaction/fill-pattern.md) | 2 | 1 | 0 | 0 | — |
| [拾色器（纯色）](interaction/fill-solid.md) | 2 | 1 | 0 | 0 | — |
| [填充](interaction/fill.md) | 2 | 1 | 0 | 0 | — |
| [滤镜库](interaction/filter-gallery.md) | 4 | 3 | 1 | 0 | — |
| [滤镜与调整的下拉框](interaction/filter-lists.md) | 12 | 12 | 0 | 0 | — |
| [大窗口滤镜的控件启用条件](interaction/filter-states.md) | 7 | 7 | 0 | 0 | — |
| [查找和替换文本](interaction/find-replace-text.md) | 2 | 1 | 0 | 0 | — |
| [限制图像](interaction/fit-image.md) | 2 | 1 | 0 | 0 | — |
| [焦点区域](interaction/focus-area.md) | 2 | 1 | 0 | 0 | — |
| [拾色器（前景色）](interaction/foreground-color.md) | 2 | 1 | 0 | 0 | — |
| [将图框添加到图层](interaction/frame-from-layers.md) | 2 | 1 | 0 | 0 | — |
| [滤镜库](interaction/gallery-controls.md) | 6 | 7 | 0 | 0 | — |
| [滤镜库参数](interaction/gallery-effects.md) | 48 | 47 | 0 | 0 | — |
| [滤镜库参数下拉框](interaction/gallery-lists.md) | 16 | 16 | 0 | 0 | — |
| [滤镜库滑块范围](interaction/gallery-ranges.md) | 129 | 94 | 0 | 0 | — |
| [高斯模糊](interaction/gaussian-blur.md) | 2 | 1 | 0 | 0 | — |
| [GIF 存储选项](interaction/gif-options.md) | 2 | 1 | 0 | 0 | — |
| [全局光](interaction/global-light.md) | 2 | 1 | 0 | 0 | — |
| [字形](interaction/glyphs.md) | 5 | 4 | 1 | 1 | 5 |
| [GPU 兼容性](interaction/gpu-compatibility.md) | 4 | 3 | 1 | 1 | — |
| [渐变编辑器](interaction/gradient-editor.md) | 4 | 3 | 1 | 1 | — |
| [新建渐变组（组名称）](interaction/gradient-group-new.md) | 2 | 1 | 0 | 0 | — |
| [渐变映射](interaction/gradient-map.md) | 2 | 1 | 0 | 0 | — |
| [新建渐变预设（渐变编辑器）](interaction/gradient-preset-new.md) | 2 | 1 | 0 | 0 | — |
| [渐变](interaction/gradients.md) | 5 | 4 | 1 | 1 | 17 |
| [从图层建立组](interaction/group-from-layers.md) | 2 | 1 | 0 | 0 | — |
| [从 32 位转为 16 位时的 HDR 色调](interaction/hdr-conversion.md) | 2 | 1 | 0 | 0 | — |
| [HDR 色调输入边界](interaction/hdr-ranges.md) | 9 | 9 | 0 | 0 | — |
| [HDR 色调](interaction/hdr-toning.md) | 2 | 1 | 0 | 0 | — |
| [高反差保留](interaction/high-pass.md) | 2 | 1 | 0 | 0 | — |
| [直方图](interaction/histogram.md) | 5 | 4 | 1 | 1 | 8 |
| [历史记录选项](interaction/history-options.md) | 2 | 1 | 0 | 0 | — |
| [新建快照](interaction/history-snapshot.md) | 3 | 2 | 0 | 0 | — |
| [历史记录](interaction/history.md) | 5 | 4 | 1 | 1 | 9 |
| [主屏幕](interaction/home.md) | 3 | 3 | 1 | 0 | — |
| [HSB/HSL 参数](interaction/hsb-hsl.md) | 2 | 1 | 0 | 0 | — |
| [色相/饱和度](interaction/hue-saturation.md) | 2 | 1 | 0 | 0 | — |
| [图像处理器](interaction/image-processor.md) | 2 | 1 | 0 | 0 | — |
| [图像大小](interaction/image-size.md) | 4 | 3 | 1 | 1 | — |
| [导入数据组](interaction/import-data-sets.md) | 2 | 1 | 0 | 0 | — |
| [注释](interaction/import-notes.md) | 4 | 3 | 1 | 1 | — |
| [视频帧到图层](interaction/import-video.md) | 4 | 3 | 1 | 1 | — |
| [索引颜色](interaction/indexed-color.md) | 2 | 1 | 0 | 0 | — |
| [信息面板选项](interaction/info-options.md) | 5 | 4 | 0 | 0 | — |
| [信息](interaction/info.md) | 5 | 4 | 1 | 1 | 4 |
| [解释素材](interaction/interpret-footage.md) | 2 | 1 | 0 | 0 | — |
| [光圈模糊](interaction/iris-blur.md) | 4 | 3 | 1 | 1 | — |
| [JPEG 2000 选项](interaction/jpeg2000-options.md) | 2 | 1 | 0 | 0 | — |
| [JPEGXL 选项](interaction/jxl-options.md) | 2 | 1 | 0 | 0 | — |
| [键盘快捷键和菜单](interaction/keyboard-shortcuts.md) | 5 | 3 | 1 | 1 | — |
| [图层复合](interaction/layer-comps.md) | 5 | 5 | 1 | 1 | 16 |
| [图层内容选项（纯色）](interaction/layer-contents.md) | 2 | 1 | 0 | 0 | — |
| [导出为](interaction/layer-export-as.md) | 4 | 3 | 1 | 1 | — |
| [背景图层](interaction/layer-from-background.md) | 2 | 1 | 0 | 0 | — |
| [图层样式](interaction/layer-style.md) | 15 | 14 | 0 | 0 | — |
| [图层面板选项](interaction/layers-options.md) | 2 | 1 | 0 | 0 | — |
| [图层](interaction/layers.md) | 7 | 7 | 1 | 1 | 15 |
| [镜头模糊](interaction/lens-blur.md) | 4 | 3 | 1 | 0 | — |
| [镜头校正](interaction/lens-correction.md) | 5 | 4 | 1 | 0 | — |
| [镜头滤镜与液化的下拉框](interaction/lens-filter-lists.md) | 5 | 5 | 0 | 0 | — |
| [镜头光晕](interaction/lens-flare.md) | 2 | 1 | 0 | 0 | — |
| [色阶](interaction/levels.md) | 2 | 1 | 0 | 0 | — |
| [液化](interaction/liquify.md) | 4 | 3 | 1 | 0 | — |
| [载入选区](interaction/load-selection.md) | 2 | 1 | 0 | 0 | — |
| [载入图层](interaction/load-stack.md) | 2 | 1 | 0 | 0 | — |
| [锁定图层](interaction/lock-layers.md) | 2 | 1 | 0 | 0 | — |
| [匹配颜色](interaction/match-color.md) | 2 | 1 | 0 | 0 | — |
| [匹配颜色、替换颜色和黑白输入边界](interaction/match-ranges.md) | 24 | 8 | 0 | 0 | — |
| [材质](interaction/materials.md) | 5 | 3 | 1 | 1 | — |
| [最大值](interaction/maximum.md) | 2 | 1 | 0 | 0 | — |
| [测量记录](interaction/measurement-log.md) | 8 | 7 | 1 | 1 | 10 |
| [选择数据点](interaction/measurement-points.md) | 4 | 3 | 1 | 1 | — |
| [测量比例](interaction/measurement-scale.md) | 2 | 1 | 0 | 0 | — |
| [中间值](interaction/median.md) | 2 | 1 | 0 | 0 | — |
| [编辑菜单](interaction/menu-edit.md) | 6 | 6 | 0 | 0 | — |
| [文件菜单](interaction/menu-file.md) | 6 | 6 | 0 | 0 | — |
| [滤镜菜单](interaction/menu-filter.md) | 12 | 12 | 0 | 0 | — |
| [帮助菜单](interaction/menu-help.md) | 3 | 3 | 0 | 0 | — |
| [图像菜单](interaction/menu-image.md) | 9 | 9 | 0 | 0 | — |
| [图层菜单](interaction/menu-layer.md) | 27 | 27 | 0 | 0 | — |
| [增效工具菜单](interaction/menu-plugins.md) | 2 | 2 | 0 | 0 | — |
| [选择菜单](interaction/menu-select.md) | 4 | 4 | 0 | 0 | — |
| [文字菜单](interaction/menu-type.md) | 10 | 10 | 0 | 0 | — |
| [视图菜单](interaction/menu-view.md) | 8 | 8 | 0 | 0 | — |
| [窗口菜单](interaction/menu-window.md) | 4 | 4 | 0 | 0 | — |
| [键盘快捷键和菜单](interaction/menus.md) | 4 | 3 | 1 | 1 | — |
| [合并到 HDR Pro](interaction/merge-hdr.md) | 2 | 1 | 0 | 0 | — |
| [铜版雕刻](interaction/mezzotint.md) | 2 | 1 | 0 | 0 | — |
| [最小值](interaction/minimum.md) | 2 | 1 | 0 | 0 | — |
| [马赛克](interaction/mosaic.md) | 2 | 1 | 0 | 0 | — |
| [动感模糊](interaction/motion-blur.md) | 2 | 1 | 0 | 0 | — |
| [导航器](interaction/navigator-options.md) | 3 | 2 | 0 | 0 | — |
| [导航器](interaction/navigator.md) | 5 | 4 | 1 | 1 | 3 |
| [新建填充或调整图层](interaction/new-adjustment.md) | 21 | 21 | 0 | 0 | — |
| [新建画板](interaction/new-artboard.md) | 2 | 1 | 0 | 0 | — |
| [新建文档](interaction/new-document.md) | 4 | 3 | 1 | 1 | — |
| [新建组](interaction/new-group.md) | 2 | 1 | 0 | 0 | — |
| [新建参考线版面](interaction/new-guide-layout.md) | 2 | 1 | 0 | 0 | — |
| [新参考线](interaction/new-guide.md) | 2 | 1 | 0 | 0 | — |
| [新建图层](interaction/new-layer.md) | 2 | 1 | 0 | 0 | — |
| [从文件新建视频图层](interaction/new-video-layer.md) | 4 | 3 | 1 | 1 | — |
| [新建工作区](interaction/new-workspace.md) | 2 | 1 | 0 | 0 | — |
| [锐化、杂色与位移输入边界](interaction/noise-ranges.md) | 20 | 20 | 0 | 0 | — |
| [注释](interaction/notes.md) | 5 | 4 | 1 | 1 | 2 |
| [OpenColorIO 设置](interaction/ocio-settings.md) | 2 | 1 | 0 | 0 | — |
| [位移](interaction/offset.md) | 2 | 1 | 0 | 0 | — |
| [油画](interaction/oil-paint.md) | 2 | 1 | 0 | 0 | — |
| [打开为](interaction/open-as.md) | 4 | 3 | 1 | 1 | — |
| [打开为智能对象](interaction/open-smart-object.md) | 4 | 3 | 1 | 1 | — |
| [打开](interaction/open.md) | 4 | 3 | 1 | 1 | — |
| [画板、裁剪、文字与旋转视图选项栏范围](interaction/option-limits-canvas.md) | 14 | 14 | 0 | 0 | — |
| [橡皮擦、填充与明暗调整选项栏范围](interaction/option-limits-erase.md) | 24 | 24 | 0 | 0 | — |
| [绘画与图章选项栏范围](interaction/option-limits-paint.md) | 27 | 27 | 0 | 0 | — |
| [计数与修复选项栏范围](interaction/option-limits-retouch.md) | 10 | 10 | 0 | 0 | — |
| [选区选项栏范围](interaction/option-limits-select.md) | 13 | 13 | 0 | 0 | — |
| [形状与图框选项栏范围](interaction/option-limits-shape.md) | 31 | 31 | 0 | 0 | — |
| [选项栏下拉列表](interaction/option-lists.md) | 56 | 56 | 0 | 0 | — |
| [选项栏](interaction/options.md) | 70 | 70 | 0 | 0 | — |
| [连字符连接](interaction/paragraph-hyphen.md) | 8 | 7 | 0 | 0 | — |
| [对齐](interaction/paragraph-justify.md) | 12 | 11 | 0 | 0 | — |
| [段落样式选项](interaction/paragraph-style-options.md) | 13 | 12 | 0 | 0 | — |
| [段落样式](interaction/paragraph-styles.md) | 5 | 4 | 1 | 1 | 12 |
| [段落](interaction/paragraph.md) | 14 | 11 | 0 | 0 | 17 |
| [参数属性](interaction/parametric-properties.md) | 5 | 3 | 1 | 1 | — |
| [路径模糊](interaction/path-blur.md) | 10 | 9 | 1 | 1 | — |
| [新建路径](interaction/path-new.md) | 2 | 1 | 0 | 0 | — |
| [路径面板选项](interaction/paths-options.md) | 2 | 1 | 0 | 0 | — |
| [路径到 Illustrator](interaction/paths-to-illustrator.md) | 2 | 1 | 0 | 0 | — |
| [路径](interaction/paths.md) | 5 | 4 | 1 | 1 | 13 |
| [新建图案组（组名称）](interaction/pattern-group-new.md) | 2 | 1 | 0 | 0 | — |
| [新建图案预设（图案名称）](interaction/pattern-new.md) | 2 | 1 | 0 | 0 | — |
| [图案](interaction/patterns.md) | 5 | 4 | 1 | 1 | 17 |
| [PDF 演示文稿](interaction/pdf-presentation.md) | 2 | 1 | 0 | 0 | — |
| [Adobe PDF 预设](interaction/pdf-presets.md) | 2 | 1 | 0 | 0 | — |
| [照片滤镜](interaction/photo-filter.md) | 2 | 1 | 0 | 0 | — |
| [Photomerge](interaction/photomerge.md) | 2 | 1 | 0 | 0 | — |
| [挤压](interaction/pinch.md) | 2 | 1 | 0 | 0 | — |
| [像素化、波浪和油画输入边界](interaction/pixel-ranges.md) | 20 | 20 | 0 | 0 | — |
| [置入嵌入对象](interaction/place-embedded.md) | 4 | 3 | 1 | 1 | — |
| [置入链接的智能对象](interaction/place-linked.md) | 4 | 3 | 1 | 1 | — |
| [PNG 格式选项](interaction/png-options.md) | 2 | 1 | 0 | 0 | — |
| [点状化](interaction/pointillize.md) | 2 | 1 | 0 | 0 | — |
| [极坐标](interaction/polar-coordinates.md) | 2 | 1 | 0 | 0 | — |
| [色调分离](interaction/posterize.md) | 2 | 1 | 0 | 0 | — |
| [首选项](interaction/preferences-cursors.md) | 2 | 1 | 0 | 0 | — |
| [首选项](interaction/preferences-export.md) | 2 | 1 | 0 | 0 | — |
| [首选项](interaction/preferences-file-handling.md) | 2 | 1 | 0 | 0 | — |
| [首选项](interaction/preferences-general.md) | 2 | 1 | 0 | 0 | — |
| [首选项](interaction/preferences-guides-grid-slices.md) | 2 | 1 | 0 | 0 | — |
| [首选项](interaction/preferences-history-log.md) | 2 | 1 | 0 | 0 | — |
| [首选项](interaction/preferences-image-processing.md) | 2 | 1 | 0 | 0 | — |
| [首选项](interaction/preferences-interface.md) | 2 | 1 | 0 | 0 | — |
| [首选项](interaction/preferences-notifications.md) | 2 | 1 | 0 | 0 | — |
| [首选项](interaction/preferences-performance.md) | 2 | 1 | 0 | 0 | — |
| [首选项](interaction/preferences-plug-ins.md) | 2 | 1 | 0 | 0 | — |
| [首选项](interaction/preferences-scratch-disks.md) | 2 | 1 | 0 | 0 | — |
| [首选项](interaction/preferences-technology-previews.md) | 2 | 1 | 0 | 0 | — |
| [首选项](interaction/preferences-tools.md) | 2 | 1 | 0 | 0 | — |
| [首选项](interaction/preferences-transparency-gamut.md) | 2 | 1 | 0 | 0 | — |
| [首选项](interaction/preferences-type.md) | 2 | 1 | 0 | 0 | — |
| [首选项](interaction/preferences-units-rulers.md) | 2 | 1 | 0 | 0 | — |
| [首选项](interaction/preferences-workspace.md) | 2 | 1 | 0 | 0 | — |
| [预设管理器](interaction/preset-manager.md) | 4 | 3 | 1 | 1 | — |
| [32 位预览选项](interaction/preview-32bit.md) | 2 | 1 | 0 | 0 | — |
| [打印](interaction/print.md) | 4 | 3 | 1 | 1 | — |
| [属性面板](interaction/properties-adjustments.md) | 72 | 72 | 18 | 18 | — |
| [画板属性](interaction/properties-artboard.md) | 4 | 4 | 1 | 1 | — |
| [属性面板](interaction/properties-mask.md) | 4 | 4 | 1 | 1 | — |
| [多选像素图层属性](interaction/properties-multi.md) | 1 | 1 | 0 | 0 | — |
| [属性面板](interaction/properties-pixel.md) | 3 | 3 | 1 | 1 | — |
| [形状属性](interaction/properties-shape.md) | 4 | 3 | 1 | 1 | — |
| [属性面板](interaction/properties-smart-object.md) | 8 | 8 | 2 | 2 | — |
| [属性面板](interaction/properties-type.md) | 4 | 4 | 1 | 1 | — |
| [属性](interaction/properties.md) | 5 | 4 | 1 | 1 | 2 |
| [Photoshop 格式选项](interaction/psd-options.md) | 2 | 1 | 0 | 0 | — |
| [径向模糊](interaction/radial-blur.md) | 2 | 1 | 0 | 0 | — |
| [Photoshop Raw 选项](interaction/raw-options.md) | 2 | 1 | 0 | 0 | — |
| [减少杂色](interaction/reduce-noise.md) | 2 | 1 | 0 | 0 | — |
| [重新链接到文件](interaction/relink-to-file.md) | 4 | 3 | 1 | 1 | — |
| [重命名图层](interaction/rename-layer.md) | 2 | 2 | 0 | 0 | — |
| [渲染视频](interaction/render-video.md) | 2 | 1 | 0 | 0 | — |
| [替换颜色](interaction/replace-color.md) | 2 | 1 | 0 | 0 | — |
| [替换内容](interaction/replace-contents.md) | 4 | 3 | 1 | 1 | — |
| [替换素材](interaction/replace-footage.md) | 4 | 3 | 1 | 1 | — |
| [波纹](interaction/ripple.md) | 2 | 1 | 0 | 0 | — |
| [旋转画布](interaction/rotate-canvas.md) | 2 | 1 | 0 | 0 | — |
| [存储为](interaction/save-as.md) | 4 | 3 | 1 | 1 | — |
| [存储副本](interaction/save-copy.md) | 4 | 3 | 1 | 1 | — |
| [存储为 Web 所用格式](interaction/save-for-web.md) | 4 | 3 | 1 | 1 | — |
| [存储选区](interaction/save-selection.md) | 2 | 1 | 0 | 0 | — |
| [缩放图层效果](interaction/scale-effects.md) | 2 | 1 | 0 | 0 | — |
| [测量比例标记](interaction/scale-marker.md) | 2 | 1 | 0 | 0 | — |
| [脚本事件管理器](interaction/script-events.md) | 2 | 1 | 0 | 0 | — |
| [选择并遮住](interaction/select-and-mask-limits.md) | 9 | 9 | 0 | 0 | — |
| [选择并遮住](interaction/select-and-mask.md) | 4 | 3 | 0 | 0 | — |
| [可选颜色](interaction/selective-color.md) | 2 | 1 | 0 | 0 | — |
| [阴影/高光](interaction/shadows-highlights.md) | 2 | 1 | 0 | 0 | — |
| [形状模糊](interaction/shape-blur.md) | 2 | 1 | 0 | 0 | — |
| [新建形状组（组名称）](interaction/shape-group-new.md) | 2 | 1 | 0 | 0 | — |
| [形状](interaction/shapes.md) | 5 | 5 | 1 | 1 | 16 |
| [切变](interaction/shear.md) | 2 | 1 | 0 | 0 | — |
| [显示额外选项](interaction/show-extras.md) | 2 | 1 | 0 | 0 | — |
| [特殊模糊](interaction/smart-blur.md) | 2 | 1 | 0 | 0 | — |
| [智能锐化](interaction/smart-sharpen.md) | 14 | 13 | 1 | 1 | — |
| [平滑选区](interaction/smooth.md) | 2 | 1 | 0 | 0 | — |
| [拼写检查](interaction/spell-check.md) | 2 | 1 | 0 | 0 | — |
| [球面化](interaction/spherize.md) | 2 | 1 | 0 | 0 | — |
| [旋转模糊](interaction/spin-blur.md) | 4 | 3 | 1 | 1 | — |
| [新建专色通道](interaction/spot-channel-new.md) | 3 | 2 | 0 | 0 | — |
| [图像统计](interaction/statistics.md) | 2 | 1 | 0 | 0 | — |
| [状态栏](interaction/status-bar.md) | 2 | 2 | 0 | 0 | — |
| [描边](interaction/stroke.md) | 2 | 1 | 0 | 0 | — |
| [新建样式组（组名称）](interaction/style-group-new.md) | 2 | 1 | 0 | 0 | — |
| [样式](interaction/styles.md) | 5 | 4 | 1 | 1 | 17 |
| [表面模糊](interaction/surface-blur.md) | 2 | 1 | 0 | 0 | — |
| [新建色板组（组名称）](interaction/swatch-group-new.md) | 2 | 1 | 0 | 0 | — |
| [新建色板预设（色板名称）](interaction/swatch-new.md) | 2 | 1 | 0 | 0 | — |
| [色板](interaction/swatches.md) | 5 | 4 | 1 | 1 | 18 |
| [Targa 选项](interaction/targa-options.md) | 2 | 1 | 0 | 0 | — |
| [阈值](interaction/threshold.md) | 2 | 1 | 0 | 0 | — |
| [TIFF 选项](interaction/tiff-options.md) | 2 | 1 | 0 | 0 | — |
| [拼贴](interaction/tiles.md) | 2 | 1 | 0 | 0 | — |
| [移轴模糊](interaction/tilt-shift.md) | 4 | 3 | 1 | 1 | — |
| [动画面板选项](interaction/timeline-options.md) | 2 | 1 | 0 | 0 | — |
| [时间轴](interaction/timeline.md) | 7 | 6 | 1 | 1 | 21 |
| [亮度、色阶、曝光与饱和度输入边界](interaction/tonal-ranges.md) | 21 | 5 | 0 | 0 | — |
| [工具组弹层](interaction/tool-groups.md) | 23 | 20 | 0 | 0 | — |
| [新建工具预设](interaction/tool-preset-new.md) | 2 | 1 | 0 | 0 | — |
| [工具预设](interaction/tool-presets.md) | 5 | 4 | 1 | 1 | 22 |
| [工具栏](interaction/toolbar.md) | 3 | 2 | 0 | 0 | — |
| [等高线](interaction/trace-contour.md) | 2 | 1 | 0 | 0 | — |
| [变换选项栏](interaction/transform-options.md) | 10 | 10 | 0 | 0 | — |
| [陷印](interaction/trap.md) | 2 | 1 | 0 | 0 | — |
| [裁切](interaction/trim.md) | 2 | 1 | 0 | 0 | — |
| [旋转扭曲](interaction/twirl.md) | 2 | 1 | 0 | 0 | — |
| [USM 锐化](interaction/unsharp-mask.md) | 2 | 1 | 0 | 0 | — |
| [消失点](interaction/vanishing-point.md) | 4 | 3 | 1 | 0 | — |
| [定义变量与新建数据组](interaction/variables-visibility.md) | 3 | 3 | 0 | 0 | — |
| [变量](interaction/variables.md) | 4 | 3 | 1 | 1 | — |
| [自然饱和度](interaction/vibrance.md) | 2 | 1 | 0 | 0 | — |
| [文字变形](interaction/warp-text.md) | 2 | 1 | 0 | 0 | — |
| [波浪](interaction/wave.md) | 2 | 1 | 0 | 0 | — |
| [WebP 选项](interaction/webp-options.md) | 2 | 1 | 0 | 0 | — |
| [风](interaction/wind.md) | 2 | 1 | 0 | 0 | — |
| [镜头、液化与消失点输入边界](interaction/workspace-filter-ranges.md) | 29 | 30 | 0 | 0 | — |
| [键盘快捷键和菜单](interaction/workspace-keyboard.md) | 4 | 3 | 1 | 1 | — |
| [水波](interaction/zigzag.md) | 2 | 1 | 0 | 0 | — |
