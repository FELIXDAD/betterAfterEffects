# 两次展开面板菜单的差异

Photoshop 27.3.1，Windows 11，简体中文，144 DPI。每次都从菜单自己的左上角量，只比较第一级菜单的 RGB 像素。第一次在白色背景层文档中展开。测量记录和时间轴首次只记录了面板状态，文档条件没记全。第二次选中普通像素层 A，无选区。这些差别来自两次实测，未单独排除文档其他条件或菜单位置的影响。

共 29 对。第一次 407 个命令行、137 条分隔线，第二次 419 个命令行、142 条分隔线。其中 23 对像素完全相同，1 对命令数量不同，2 对有灰显变化，3 对只有勾的位置不同。

两列数字依次为命令数 / 分隔线数 / 灰显数 / 勾选数。带箭头的父项算一条命令。灰显和勾选分别计数。点击面板名可查完整菜单行序和用例。同名 JSON 中的 menuGroups 为首次菜单，第二次的系统行边界按用例号查 layout。首次实测到的文字边界不代表鼠标可点范围。

| 面板 | 首次编号 | 首次 | 第二次编号 | 第二次 | 对比 |
| --- | --- | --- | --- | --- | --- |
| [画笔 · Brushes](interaction/brushes.md) | PS-BRUSHES-004 | 18 / 8 / 4 / 5 | PS-BRUSHES-005 | 18 / 8 / 4 / 5 | 画笔描边的勾下移 2 物理像素 |
| [通道 · Channels](interaction/channels.md) | PS-CHANNELS-004 | 11 / 5 / 5 / 0 | PS-CHANNELS-005 | 11 / 5 / 6 / 0 | 分离通道变灰 |
| [仿制源 · Clone Source](interaction/clone-source.md) | PS-CLONESOURCE-002 | 13 / 3 / 1 / 3 | PS-CLONESOURCE-011 | 13 / 3 / 1 / 3 | 源1的勾下移 2 物理像素、剪切到画笔笔尖的勾下移 2 物理像素 |
| [图层复合 · Layer Comps](interaction/layer-comps.md) | PS-LAYERCOMPS-004 | 16 / 4 / 14 / 0 | PS-LAYERCOMPS-005 | 16 / 4 / 13 / 0 | 新建图层复合可用 |
| [图层 · Layers](interaction/layers.md) | PS-LAYERS-004 | 15 / 6 / 0 / 0 | PS-LAYERS-005 | 27 / 11 / 0 / 0 | 共有 14 项，首次独有 1 项，第二次独有 13 项 |
| [形状 · Shapes](interaction/shapes.md) | PS-SHAPES-004 | 16 / 6 / 3 / 3 | PS-SHAPES-005 | 16 / 6 / 3 / 3 | 大缩览图的勾上移 2 物理像素、显示最近使用的项目的勾上移 2 物理像素 |
| [动作 · Actions](interaction/actions.md) | PS-ACTIONS-004 | 31 / 6 / 11 / 0 | PS-ACTIONS-005 | 31 / 6 / 11 / 0 | 逐像素相同 |
| [调整 · Adjustments](interaction/adjustments.md) | PS-ADJUSTMENTS-004 | 34 / 10 / 0 / 3 | PS-ADJUSTMENTS-005 | 34 / 10 / 0 / 3 | 逐像素相同 |
| [画笔设置 · Brush Settings](interaction/brush-settings.md) | PS-BRUSHSETTINGS-004 | 6 / 2 / 4 / 0 | PS-BRUSHSETTINGS-078 | 6 / 2 / 4 / 0 | 逐像素相同 |
| [字符样式 · Character Styles](interaction/character-styles.md) | PS-CHARACTERSTYLES-004 | 12 / 4 / 5 / 0 | PS-CHARACTERSTYLES-005 | 12 / 4 / 5 / 0 | 逐像素相同 |
| [字符 · Character](interaction/character.md) | PS-CHARACTER-002 | 20 / 8 / 2 / 1 | PS-CHARACTER-012 | 20 / 8 / 2 / 1 | 逐像素相同 |
| [颜色 · Color](interaction/color.md) | PS-COLOR-004 | 18 / 4 / 0 / 1 | PS-COLOR-005 | 18 / 4 / 0 / 1 | 逐像素相同 |
| [字形 · Glyphs](interaction/glyphs.md) | PS-GLYPHS-004 | 5 / 2 / 1 / 1 | PS-GLYPHS-005 | 5 / 2 / 1 / 1 | 逐像素相同 |
| [渐变 · Gradients](interaction/gradients.md) | PS-GRADIENTS-004 | 17 / 6 / 3 / 3 | PS-GRADIENTS-005 | 17 / 6 / 3 / 3 | 逐像素相同 |
| [直方图 · Histogram](interaction/histogram.md) | PS-HISTOGRAM-004 | 8 / 3 / 2 / 2 | PS-HISTOGRAM-005 | 8 / 3 / 2 / 2 | 逐像素相同 |
| [历史记录 · History](interaction/history.md) | PS-HISTORY-004 | 9 / 4 / 1 / 0 | PS-HISTORY-005 | 9 / 4 / 1 / 0 | 逐像素相同 |
| [信息 · Info](interaction/info.md) | PS-INFO-004 | 4 / 1 / 1 / 1 | PS-INFO-005 | 4 / 1 / 1 / 1 | 逐像素相同 |
| [测量记录 · Measurement Log](interaction/measurement-log.md) | PS-MEASUREMENTLOG-005 | 10 / 3 / 5 / 1 | PS-MEASUREMENTLOG-006 | 10 / 3 / 5 / 1 | 逐像素相同 |
| [导航器 · Navigator](interaction/navigator.md) | PS-NAVIGATOR-004 | 3 / 1 / 0 / 0 | PS-NAVIGATOR-005 | 3 / 1 / 0 / 0 | 逐像素相同 |
| [注释 · Notes](interaction/notes.md) | PS-NOTES-004 | 2 / 0 / 0 / 0 | PS-NOTES-005 | 2 / 0 / 0 / 0 | 逐像素相同 |
| [段落样式 · Paragraph Styles](interaction/paragraph-styles.md) | PS-PARAGRAPHSTYLES-004 | 12 / 4 / 4 / 0 | PS-PARAGRAPHSTYLES-005 | 12 / 4 / 4 / 0 | 逐像素相同 |
| [段落 · Paragraph](interaction/paragraph.md) | PS-PARAGRAPH-002 | 17 / 8 / 0 / 4 | PS-PARAGRAPH-012 | 17 / 8 / 0 / 4 | 逐像素相同 |
| [路径 · Paths](interaction/paths.md) | PS-PATHS-004 | 13 / 6 / 9 / 0 | PS-PATHS-005 | 13 / 6 / 9 / 0 | 逐像素相同 |
| [图案 · Patterns](interaction/patterns.md) | PS-PATTERNS-004 | 17 / 6 / 3 / 3 | PS-PATTERNS-005 | 17 / 6 / 3 / 3 | 逐像素相同 |
| [属性 · Properties](interaction/properties.md) | PS-PROPERTIES-004 | 2 / 0 / 0 / 0 | PS-PROPERTIES-005 | 2 / 0 / 0 / 0 | 逐像素相同 |
| [样式 · Styles](interaction/styles.md) | PS-STYLES-004 | 17 / 6 / 4 / 3 | PS-STYLES-005 | 17 / 6 / 4 / 3 | 逐像素相同 |
| [色板 · Swatches](interaction/swatches.md) | PS-SWATCHES-004 | 18 / 6 / 4 / 3 | PS-SWATCHES-005 | 18 / 6 / 4 / 3 | 逐像素相同 |
| [时间轴 · Timeline](interaction/timeline.md) | PS-TIMELINE-005 | 21 / 6 / 13 / 1 | PS-TIMELINE-006 | 21 / 6 / 13 / 1 | 逐像素相同 |
| [工具预设 · Tool Presets](interaction/tool-presets.md) | PS-TOOLPRESETS-004 | 22 / 9 / 4 / 3 | PS-TOOLPRESETS-005 | 22 / 9 / 4 / 3 | 逐像素相同 |
