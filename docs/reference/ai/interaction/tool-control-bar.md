# 各工具的控制栏（Control panel by tool）

Illustrator 2026 30.1.0（136R） · Windows 11 专业版 26200 x64 · 简体中文 · 3840 × 2160，150% · 2026-12-27

107 条记录。89 次切换与 18 次窗口宽度变化的对照。清单 91 个工具中，快速钢笔和拾色器在当前高级工具栏没有可选按钮，见 [AI-DBL-010、064](tool-double-click.md)。本页测未选图稿时的布局和本机起始值。没有输入数值，边界、编辑焦点和图标热区尚未测。

坐标和尺寸均为系统缩放 100% 的 px，由实测物理像素除以 1.5，保留至多两位小数。矩形为左、上、宽、高。以各截图左上角为原点。画布缩放不影响界面读数。 [结构化数据](tool-control-bar.json) 逐状态列出原生文本框和可见内容分组。可见内容为像素边界，点击热区另测。

## 复测

| 编号 | 起始状态 | 操作 | 结果 | 清单 ID |
|---|---|---|---|---|
| AI-TOOLSTRIP-001 | 未选图稿，全宽 | 点(24, 112)，切到「选择」 / Selection | 状态栏核对一致。常规布局。control-tool-001.png、control-tool-001-status.png | `ai:tool/Adobe Select Tool`、`ai:menu/Adobe Advanced Toolbar Menu`、`ai:panel/drover control palette plugin` |
| AI-TOOLSTRIP-002 | 未选图稿，全宽 | 右击(24, 136)，点浮列(42, 12)，切到「直接选择」 / Direct Selection | 状态栏核对一致。常规布局。control-tool-002.png、control-tool-002-status.png | `ai:tool/Adobe Direct Select Tool`、`ai:menu/Adobe Advanced Toolbar Menu`、`ai:panel/drover control palette plugin` |
| AI-TOOLSTRIP-003 | 未选图稿，全宽 | 右击(24, 136)，点浮列(42, 36)，切到「编组选择」 / Group Selection | 状态栏核对一致。常规布局。control-tool-003.png、control-tool-003-status.png | `ai:tool/Adobe Direct Object Select Tool`、`ai:menu/Adobe Advanced Toolbar Menu`、`ai:panel/drover control palette plugin` |
| AI-TOOLSTRIP-004 | 未选图稿，全宽 | 点(24, 160)，切到「魔棒」 / Magic Wand | 状态栏核对一致。常规布局。control-tool-004.png、control-tool-004-status.png | `ai:tool/Adobe Magic Wand Tool`、`ai:menu/Adobe Advanced Toolbar Menu`、`ai:panel/AI Magic Wand`、`ai:panel/drover control palette plugin` |
| AI-TOOLSTRIP-005 | 未选图稿，全宽 | 点(24, 184)，切到「套索」 / Lasso | 状态栏核对一致。常规布局。control-tool-005.png、control-tool-005-status.png | `ai:tool/Adobe Direct Lasso Tool`、`ai:menu/Adobe Advanced Toolbar Menu`、`ai:panel/drover control palette plugin` |
| AI-TOOLSTRIP-006 | 未选图稿，全宽 | 右击(24, 208)，点浮列(42, 12)，切到「钢笔」 / Pen | 状态栏核对一致。常规布局。control-tool-006.png、control-tool-006-status.png | `ai:tool/Adobe Pen Tool`、`ai:menu/Adobe Advanced Toolbar Menu`、`ai:panel/drover control palette plugin` |
| AI-TOOLSTRIP-007 | 未选图稿，全宽 | 右击(24, 208)，点浮列(42, 36)，切到「添加锚点」 / Add Anchor Point | 状态栏核对一致。常规布局。control-tool-007.png、control-tool-007-status.png | `ai:tool/Adobe Add Anchor Point Tool`、`ai:menu/Adobe Advanced Toolbar Menu`、`ai:panel/drover control palette plugin` |
| AI-TOOLSTRIP-008 | 未选图稿，全宽 | 右击(24, 208)，点浮列(42, 60)，切到「删除锚点」 / Delete Anchor Point | 状态栏核对一致。常规布局。control-tool-008.png、control-tool-008-status.png | `ai:tool/Adobe Delete Anchor Point Tool`、`ai:menu/Adobe Advanced Toolbar Menu`、`ai:panel/drover control palette plugin` |
| AI-TOOLSTRIP-009 | 未选图稿，全宽 | 右击(24, 208)，点浮列(42, 84)，切到「锚点」 / Anchor Point | 状态栏核对一致。常规布局。control-tool-009.png、control-tool-009-status.png | `ai:tool/Adobe Anchor Point Tool`、`ai:menu/Adobe Advanced Toolbar Menu`、`ai:panel/drover control palette plugin` |
| AI-TOOLSTRIP-010 | 未选图稿，全宽 | 点(24, 232)，切到「曲率」 / Curvature | 状态栏核对一致。常规布局。control-tool-011.png、control-tool-011-status.png | `ai:tool/Adobe Curvature Tool`、`ai:menu/Adobe Advanced Toolbar Menu`、`ai:panel/drover control palette plugin` |
| AI-TOOLSTRIP-011 | 未选图稿，全宽 | 右击(24, 256)，点浮列(42, 12)，切到「文字」 / Type | 状态栏核对一致。横排布局。control-tool-012.png、control-tool-012-status.png | `ai:tool/Adobe Type Tool`、`ai:menu/Adobe Advanced Toolbar Menu`、`ai:panel/drover control palette plugin` |
| AI-TOOLSTRIP-012 | 未选图稿，全宽 | 右击(24, 256)，点浮列(42, 36)，切到「区域文字」 / Area Type | 状态栏核对一致。横排布局。control-tool-013.png、control-tool-013-status.png | `ai:tool/Adobe Area Type Tool`、`ai:menu/Adobe Advanced Toolbar Menu`、`ai:panel/drover control palette plugin` |
| AI-TOOLSTRIP-013 | 未选图稿，全宽 | 右击(24, 256)，点浮列(42, 60)，切到「路径文字」 / Type on a Path | 状态栏核对一致。横排布局。control-tool-014.png、control-tool-014-status.png | `ai:tool/Adobe Path Type Tool`、`ai:menu/Adobe Advanced Toolbar Menu`、`ai:panel/drover control palette plugin` |
| AI-TOOLSTRIP-014 | 未选图稿，全宽 | 右击(24, 256)，点浮列(42, 84)，切到「直排文字」 / Vertical Type | 状态栏核对一致。直排布局。control-tool-015.png、control-tool-015-status.png | `ai:tool/Adobe Vertical Type Tool`、`ai:menu/Adobe Advanced Toolbar Menu`、`ai:panel/drover control palette plugin` |
| AI-TOOLSTRIP-015 | 未选图稿，全宽 | 右击(24, 256)，点浮列(42, 108)，切到「直排区域文字」 / Vertical Area Type | 状态栏核对一致。直排布局。control-tool-016.png、control-tool-016-status.png | `ai:tool/Adobe Vertical Area Type Tool`、`ai:menu/Adobe Advanced Toolbar Menu`、`ai:panel/drover control palette plugin` |
| AI-TOOLSTRIP-016 | 未选图稿，全宽 | 右击(24, 256)，点浮列(42, 132)，切到「直排路径文字」 / Vertical Type on a Path | 状态栏核对一致。直排布局。control-tool-017.png、control-tool-017-status.png | `ai:tool/Adobe Vertical Path Type Tool`、`ai:menu/Adobe Advanced Toolbar Menu`、`ai:panel/drover control palette plugin` |
| AI-TOOLSTRIP-017 | 未选图稿，全宽 | 右击(24, 256)，点浮列(42, 156)，切到「修饰文字」 / Touch Type | 状态栏核对一致。横排布局。control-tool-018.png、control-tool-018-status.png | `ai:tool/Adobe Touch Type Tool`、`ai:menu/Adobe Advanced Toolbar Menu`、`ai:panel/drover control palette plugin` |
| AI-TOOLSTRIP-018 | 未选图稿，全宽 | 右击(24, 280)，点浮列(42, 12)，切到「直线段」 / Line Segment | 状态栏核对一致。常规布局。control-tool-019.png、control-tool-019-status.png | `ai:tool/Adobe Line Tool`、`ai:menu/Adobe Advanced Toolbar Menu`、`ai:panel/drover control palette plugin` |
| AI-TOOLSTRIP-019 | 未选图稿，全宽 | 右击(24, 280)，点浮列(42, 36)，切到「弧形」 / Arc | 状态栏核对一致。常规布局。control-tool-020.png、control-tool-020-status.png | `ai:tool/Adobe Arc Tool`、`ai:menu/Adobe Advanced Toolbar Menu`、`ai:panel/drover control palette plugin` |
| AI-TOOLSTRIP-020 | 未选图稿，全宽 | 右击(24, 280)，点浮列(42, 60)，切到「螺旋线」 / Spiral | 状态栏核对一致。常规布局。control-tool-021.png、control-tool-021-status.png | `ai:tool/Adobe Shape Construction Spiral Tool`、`ai:menu/Adobe Advanced Toolbar Menu`、`ai:panel/drover control palette plugin` |
| AI-TOOLSTRIP-021 | 未选图稿，全宽 | 右击(24, 280)，点浮列(42, 84)，切到「矩形网格」 / Rectangular Grid | 状态栏核对一致。常规布局。control-tool-022.png、control-tool-022-status.png | `ai:tool/Adobe Rectangular Grid Tool`、`ai:menu/Adobe Advanced Toolbar Menu`、`ai:panel/drover control palette plugin` |
| AI-TOOLSTRIP-022 | 未选图稿，全宽 | 右击(24, 280)，点浮列(42, 108)，切到「极坐标网格」 / Polar Grid | 状态栏核对一致。常规布局。control-tool-023.png、control-tool-023-status.png | `ai:tool/Adobe Polar Grid Tool`、`ai:menu/Adobe Advanced Toolbar Menu`、`ai:panel/drover control palette plugin` |
| AI-TOOLSTRIP-023 | 未选图稿，全宽 | 右击(24, 304)，点浮列(42, 12)，切到「矩形」 / Rectangle | 状态栏核对一致。常规布局。control-tool-024.png、control-tool-024-status.png | `ai:tool/Adobe Rectangle Shape Tool`、`ai:menu/Adobe Advanced Toolbar Menu`、`ai:panel/drover control palette plugin` |
| AI-TOOLSTRIP-024 | 未选图稿，全宽 | 右击(24, 304)，点浮列(42, 36)，切到「圆角矩形」 / Rounded Rectangle | 状态栏核对一致。常规布局。control-tool-025.png、control-tool-025-status.png | `ai:tool/Adobe Rounded Rectangle Tool`、`ai:menu/Adobe Advanced Toolbar Menu`、`ai:panel/drover control palette plugin` |
| AI-TOOLSTRIP-025 | 未选图稿，全宽 | 右击(24, 304)，点浮列(42, 60)，切到「椭圆」 / Ellipse | 状态栏核对一致。常规布局。control-tool-026.png、control-tool-026-status.png | `ai:tool/Adobe Ellipse Shape Tool`、`ai:menu/Adobe Advanced Toolbar Menu`、`ai:panel/drover control palette plugin` |
| AI-TOOLSTRIP-026 | 未选图稿，全宽 | 右击(24, 304)，点浮列(42, 84)，切到「多边形」 / Polygon | 状态栏核对一致。常规布局。control-tool-027.png、control-tool-027-status.png | `ai:tool/Adobe Shape Construction Regular Polygon Tool`、`ai:menu/Adobe Advanced Toolbar Menu`、`ai:panel/drover control palette plugin` |
| AI-TOOLSTRIP-027 | 未选图稿，全宽 | 右击(24, 304)，点浮列(42, 108)，切到「星形」 / Star | 状态栏核对一致。常规布局。control-tool-028.png、control-tool-028-status.png | `ai:tool/Adobe Shape Construction Star Tool`、`ai:menu/Adobe Advanced Toolbar Menu`、`ai:panel/drover control palette plugin` |
| AI-TOOLSTRIP-028 | 未选图稿，全宽 | 右击(24, 304)，点浮列(42, 132)，切到「光晕」 / Flare | 状态栏核对一致。常规布局。control-tool-029.png、control-tool-029-status.png | `ai:tool/Adobe Flare Tool`、`ai:menu/Adobe Advanced Toolbar Menu`、`ai:panel/drover control palette plugin` |
| AI-TOOLSTRIP-029 | 未选图稿，全宽 | 右击(24, 328)，点浮列(42, 12)，切到「画笔」 / Paintbrush | 状态栏核对一致。常规布局。control-tool-030.png、control-tool-030-status.png | `ai:tool/Adobe Brush Tool`、`ai:menu/Adobe Advanced Toolbar Menu`、`ai:panel/drover control palette plugin` |
| AI-TOOLSTRIP-030 | 未选图稿，全宽 | 右击(24, 328)，点浮列(42, 36)，切到「斑点画笔」 / Blob Brush | 状态栏核对一致。斑点画笔布局。control-tool-031.png、control-tool-031-status.png | `ai:tool/Adobe Blob Brush Tool`、`ai:menu/Adobe Advanced Toolbar Menu`、`ai:panel/drover control palette plugin` |
| AI-TOOLSTRIP-031 | 未选图稿，全宽 | 右击(24, 352)，点浮列(42, 12)，切到「Shaper」 / Shaper | 状态栏核对一致。常规布局。control-tool-032.png、control-tool-032-status.png | `ai:tool/Adobe Shaper Tool`、`ai:menu/Adobe Advanced Toolbar Menu`、`ai:panel/drover control palette plugin` |
| AI-TOOLSTRIP-032 | 未选图稿，全宽 | 右击(24, 352)，点浮列(42, 36)，切到「铅笔」 / Pencil | 状态栏核对一致。常规布局。control-tool-033.png、control-tool-033-status.png | `ai:tool/Adobe Freehand Tool`、`ai:menu/Adobe Advanced Toolbar Menu`、`ai:panel/drover control palette plugin` |
| AI-TOOLSTRIP-033 | 未选图稿，全宽 | 右击(24, 352)，点浮列(42, 60)，切到「平滑」 / Smooth | 状态栏核对一致。常规布局。control-tool-034.png、control-tool-034-status.png | `ai:tool/Adobe Freehand Smooth Tool`、`ai:menu/Adobe Advanced Toolbar Menu`、`ai:panel/drover control palette plugin` |
| AI-TOOLSTRIP-034 | 未选图稿，全宽 | 右击(24, 352)，点浮列(42, 84)，切到「路径橡皮擦」 / Path Eraser | 状态栏核对一致。常规布局。control-tool-035.png、control-tool-035-status.png | `ai:tool/Adobe Freehand Erase Tool`、`ai:menu/Adobe Advanced Toolbar Menu`、`ai:panel/drover control palette plugin` |
| AI-TOOLSTRIP-035 | 未选图稿，全宽 | 右击(24, 352)，点浮列(42, 108)，切到「连接」 / Join | 状态栏核对一致。常规布局。control-tool-036.png、control-tool-036-status.png | `ai:tool/Adobe Corner Join Tool`、`ai:menu/Adobe Advanced Toolbar Menu`、`ai:panel/drover control palette plugin` |
| AI-TOOLSTRIP-036 | 未选图稿，全宽 | 右击(24, 376)，点浮列(42, 12)，切到「橡皮擦」 / Eraser | 状态栏核对一致。常规布局。control-tool-037.png、control-tool-037-status.png | `ai:tool/Adobe Eraser Tool`、`ai:menu/Adobe Advanced Toolbar Menu`、`ai:panel/drover control palette plugin` |
| AI-TOOLSTRIP-037 | 未选图稿，全宽 | 右击(24, 376)，点浮列(42, 36)，切到「剪刀」 / Scissors | 状态栏核对一致。常规布局。control-tool-038.png、control-tool-038-status.png | `ai:tool/Adobe Scissors Tool`、`ai:menu/Adobe Advanced Toolbar Menu`、`ai:panel/drover control palette plugin` |
| AI-TOOLSTRIP-038 | 未选图稿，全宽 | 右击(24, 376)，点浮列(42, 60)，切到「美工刀」 / Knife | 状态栏核对一致。常规布局。control-tool-039.png、control-tool-039-status.png | `ai:tool/Adobe Knife Tool`、`ai:menu/Adobe Advanced Toolbar Menu`、`ai:panel/drover control palette plugin` |
| AI-TOOLSTRIP-039 | 未选图稿，全宽 | 右击(24, 400)，点浮列(42, 12)，切到「旋转」 / Rotate | 状态栏核对一致。常规布局。control-tool-040.png、control-tool-040-status.png | `ai:tool/Adobe Rotate Tool`、`ai:menu/Adobe Advanced Toolbar Menu`、`ai:panel/drover control palette plugin` |
| AI-TOOLSTRIP-040 | 未选图稿，全宽 | 右击(24, 400)，点浮列(42, 36)，切到「镜像」 / Reflect | 状态栏核对一致。常规布局。control-tool-041.png、control-tool-041-status.png | `ai:tool/Adobe Reflect Tool`、`ai:menu/Adobe Advanced Toolbar Menu`、`ai:panel/drover control palette plugin` |
| AI-TOOLSTRIP-041 | 未选图稿，全宽 | 右击(24, 424)，点浮列(42, 12)，切到「比例缩放」 / Scale | 状态栏核对一致。常规布局。control-tool-042.png、control-tool-042-status.png | `ai:tool/Adobe Scale Tool`、`ai:menu/Adobe Advanced Toolbar Menu`、`ai:panel/drover control palette plugin` |
| AI-TOOLSTRIP-042 | 未选图稿，全宽 | 右击(24, 424)，点浮列(42, 36)，切到「倾斜」 / Shear | 状态栏核对一致。常规布局。control-tool-043.png、control-tool-043-status.png | `ai:tool/Adobe Shear Tool`、`ai:menu/Adobe Advanced Toolbar Menu`、`ai:panel/drover control palette plugin` |
| AI-TOOLSTRIP-043 | 未选图稿，全宽 | 右击(24, 424)，点浮列(42, 60)，切到「整形」 / Reshape | 状态栏核对一致。常规布局。control-tool-044.png、control-tool-044-status.png | `ai:tool/Adobe Reshape Tool`、`ai:menu/Adobe Advanced Toolbar Menu`、`ai:panel/drover control palette plugin` |
| AI-TOOLSTRIP-044 | 未选图稿，全宽 | 右击(24, 448)，点浮列(42, 12)，切到「宽度」 / Width | 状态栏核对一致。常规布局。control-tool-045.png、control-tool-045-status.png | `ai:tool/Adobe Width Tool`、`ai:menu/Adobe Advanced Toolbar Menu`、`ai:panel/drover control palette plugin` |
| AI-TOOLSTRIP-045 | 未选图稿，全宽 | 右击(24, 448)，点浮列(42, 36)，切到「变形」 / Warp | 状态栏核对一致。常规布局。control-tool-046.png、control-tool-046-status.png | `ai:tool/Adobe Warp Tool`、`ai:menu/Adobe Advanced Toolbar Menu`、`ai:panel/drover control palette plugin` |
| AI-TOOLSTRIP-046 | 未选图稿，全宽 | 右击(24, 448)，点浮列(42, 60)，切到「旋转扭曲」 / Twirl | 状态栏核对一致。常规布局。control-tool-047.png、control-tool-047-status.png | `ai:tool/Adobe New Twirl Tool`、`ai:menu/Adobe Advanced Toolbar Menu`、`ai:panel/drover control palette plugin` |
| AI-TOOLSTRIP-047 | 未选图稿，全宽 | 右击(24, 448)，点浮列(42, 84)，切到「收缩」 / Pucker | 状态栏核对一致。常规布局。control-tool-048.png、control-tool-048-status.png | `ai:tool/Adobe Pucker Tool`、`ai:menu/Adobe Advanced Toolbar Menu`、`ai:panel/drover control palette plugin` |
| AI-TOOLSTRIP-048 | 未选图稿，全宽 | 右击(24, 448)，点浮列(42, 108)，切到「膨胀」 / Bloat | 状态栏核对一致。常规布局。control-tool-049.png、control-tool-049-status.png | `ai:tool/Adobe Bloat Tool`、`ai:menu/Adobe Advanced Toolbar Menu`、`ai:panel/drover control palette plugin` |
| AI-TOOLSTRIP-049 | 未选图稿，全宽 | 右击(24, 448)，点浮列(42, 132)，切到「扇贝」 / Scallop | 状态栏核对一致。常规布局。control-tool-050.png、control-tool-050-status.png | `ai:tool/Adobe Scallop Tool`、`ai:menu/Adobe Advanced Toolbar Menu`、`ai:panel/drover control palette plugin` |
| AI-TOOLSTRIP-050 | 未选图稿，全宽 | 右击(24, 448)，点浮列(42, 156)，切到「晶格化」 / Crystallize | 状态栏核对一致。常规布局。control-tool-051.png、control-tool-051-status.png | `ai:tool/Adobe Cyrstallize Tool`、`ai:menu/Adobe Advanced Toolbar Menu`、`ai:panel/drover control palette plugin` |
| AI-TOOLSTRIP-051 | 未选图稿，全宽 | 右击(24, 448)，点浮列(42, 180)，切到「皱褶」 / Wrinkle | 状态栏核对一致。常规布局。control-tool-052.png、control-tool-052-status.png | `ai:tool/Adobe Wrinkle Tool`、`ai:menu/Adobe Advanced Toolbar Menu`、`ai:panel/drover control palette plugin` |
| AI-TOOLSTRIP-052 | 未选图稿，全宽 | 右击(24, 472)，点浮列(42, 12)，切到「自由变换」 / Free Transform | 状态栏核对一致。常规布局。control-tool-053.png、control-tool-053-status.png | `ai:tool/Adobe Free Transform Tool`、`ai:menu/Adobe Advanced Toolbar Menu`、`ai:panel/drover control palette plugin` |
| AI-TOOLSTRIP-053 | 未选图稿，全宽 | 右击(24, 472)，点浮列(42, 36)，切到「操控变形」 / Puppet Warp | 状态栏核对一致。常规布局。control-tool-054.png、control-tool-054-status.png | `ai:tool/Adobe Puppet Warp Tool`、`ai:menu/Adobe Advanced Toolbar Menu`、`ai:panel/drover control palette plugin` |
| AI-TOOLSTRIP-054 | 未选图稿，全宽 | 右击(24, 496)，点浮列(42, 12)，切到「形状生成器」 / Shape Builder | 状态栏核对一致。常规布局。control-tool-055.png、control-tool-055-status.png | `ai:tool/Adobe Shape Builder Tool`、`ai:menu/Adobe Advanced Toolbar Menu`、`ai:panel/drover control palette plugin` |
| AI-TOOLSTRIP-055 | 未选图稿，全宽 | 右击(24, 496)，点浮列(42, 36)，切到「实时上色」 / Live Paint Bucket | 状态栏核对一致。常规布局。control-tool-056.png、control-tool-056-status.png | `ai:tool/Adobe Planar Paintbucket Tool`、`ai:menu/Adobe Advanced Toolbar Menu`、`ai:panel/drover control palette plugin` |
| AI-TOOLSTRIP-056 | 未选图稿，全宽 | 右击(24, 496)，点浮列(42, 60)，切到「实时上色选择」 / Live Paint Selection | 状态栏核对一致。常规布局。control-tool-057.png、control-tool-057-status.png | `ai:tool/Adobe Planar Face Select Tool`、`ai:menu/Adobe Advanced Toolbar Menu`、`ai:panel/drover control palette plugin` |
| AI-TOOLSTRIP-057 | 未选图稿，全宽 | 右击(24, 520)，点浮列(42, 12)，切到「透视网格」 / Perspective Grid | 状态栏核对一致。常规布局。control-tool-058.png、control-tool-058-status.png | `ai:tool/Perspective Grid Tool`、`ai:menu/Adobe Advanced Toolbar Menu`、`ai:panel/drover control palette plugin` |
| AI-TOOLSTRIP-058 | 未选图稿，全宽 | 右击(24, 520)，点浮列(42, 36)，切到「透视选区」 / Perspective Selection | 状态栏核对一致。常规布局。control-tool-059.png、control-tool-059-status.png | `ai:tool/Perspective Selection Tool`、`ai:menu/Adobe Advanced Toolbar Menu`、`ai:panel/drover control palette plugin` |
| AI-TOOLSTRIP-059 | 未选图稿，全宽 | 点(24, 544)，切到「网格」 / Mesh | 状态栏核对一致。常规布局。control-tool-060.png、control-tool-060-status.png | `ai:tool/Adobe Mesh Editing Tool`、`ai:menu/Adobe Advanced Toolbar Menu`、`ai:panel/drover control palette plugin` |
| AI-TOOLSTRIP-060 | 未选图稿，全宽 | 点(24, 568)，切到「渐变」 / Gradient | 状态栏核对一致。渐变布局。control-tool-061.png、control-tool-061-status.png | `ai:tool/Adobe Gradient Vector Tool`、`ai:menu/Adobe Advanced Toolbar Menu`、`ai:panel/Adobe Gradient Palette`、`ai:panel/drover control palette plugin` |
| AI-TOOLSTRIP-061 | 未选图稿，全宽 | 点(24, 592)，切到「维度」 / Dimension | 状态栏核对一致。常规布局。control-tool-062.png、control-tool-062-status.png | `ai:tool/Adobe Dimension Tool`、`ai:menu/Adobe Advanced Toolbar Menu`、`ai:panel/drover control palette plugin` |
| AI-TOOLSTRIP-062 | 未选图稿，全宽 | 右击(24, 616)，点浮列(42, 12)，切到「吸管」 / Eyedropper | 状态栏核对一致。常规布局。control-tool-063.png、control-tool-063-status.png | `ai:tool/Adobe Eyedropper Tool`、`ai:menu/Adobe Advanced Toolbar Menu`、`ai:panel/drover control palette plugin` |
| AI-TOOLSTRIP-063 | 未选图稿，全宽 | 右击(24, 616)，点浮列(42, 36)，切到「度量」 / Measure | 状态栏核对一致。常规布局。control-tool-065.png、control-tool-065-status.png | `ai:tool/Adobe Measure Tool`、`ai:menu/Adobe Advanced Toolbar Menu`、`ai:panel/drover control palette plugin` |
| AI-TOOLSTRIP-064 | 未选图稿，全宽 | 点(24, 640)，切到「混合」 / Blend | 状态栏核对一致。常规布局。control-tool-066.png、control-tool-066-status.png | `ai:tool/Adobe Blend Tool`、`ai:menu/Adobe Advanced Toolbar Menu`、`ai:panel/drover control palette plugin` |
| AI-TOOLSTRIP-065 | 未选图稿，全宽 | 右击(24, 664)，点浮列(42, 12)，切到「符号喷枪」 / Symbol Sprayer | 状态栏核对一致。常规布局。control-tool-067.png、control-tool-067-status.png | `ai:tool/Adobe Symbol Sprayer Tool`、`ai:menu/Adobe Advanced Toolbar Menu`、`ai:panel/drover control palette plugin` |
| AI-TOOLSTRIP-066 | 未选图稿，全宽 | 右击(24, 664)，点浮列(42, 36)，切到「符号移位器」 / Symbol Shifter | 状态栏核对一致。常规布局。control-tool-068.png、control-tool-068-status.png | `ai:tool/Adobe Symbol Shifter Tool`、`ai:menu/Adobe Advanced Toolbar Menu`、`ai:panel/drover control palette plugin` |
| AI-TOOLSTRIP-067 | 未选图稿，全宽 | 右击(24, 664)，点浮列(42, 60)，切到「符号紧缩器」 / Symbol Scruncher | 状态栏核对一致。常规布局。control-tool-069.png、control-tool-069-status.png | `ai:tool/Adobe Symbol Scruncher Tool`、`ai:menu/Adobe Advanced Toolbar Menu`、`ai:panel/drover control palette plugin` |
| AI-TOOLSTRIP-068 | 未选图稿，全宽 | 右击(24, 664)，点浮列(42, 84)，切到「符号缩放器」 / Symbol Sizer | 状态栏核对一致。常规布局。control-tool-070.png、control-tool-070-status.png | `ai:tool/Adobe Symbol Sizer Tool`、`ai:menu/Adobe Advanced Toolbar Menu`、`ai:panel/drover control palette plugin` |
| AI-TOOLSTRIP-069 | 未选图稿，全宽 | 右击(24, 664)，点浮列(42, 108)，切到「符号旋转器」 / Symbol Spinner | 状态栏核对一致。常规布局。control-tool-071.png、control-tool-071-status.png | `ai:tool/Adobe Symbol Spinner Tool`、`ai:menu/Adobe Advanced Toolbar Menu`、`ai:panel/drover control palette plugin` |
| AI-TOOLSTRIP-070 | 未选图稿，全宽 | 右击(24, 664)，点浮列(42, 132)，切到「符号着色器」 / Symbol Stainer | 状态栏核对一致。常规布局。control-tool-072.png、control-tool-072-status.png | `ai:tool/Adobe Symbol Stainer Tool`、`ai:menu/Adobe Advanced Toolbar Menu`、`ai:panel/drover control palette plugin` |
| AI-TOOLSTRIP-071 | 未选图稿，全宽 | 右击(24, 664)，点浮列(42, 156)，切到「符号滤色器」 / Symbol Screener | 状态栏核对一致。常规布局。control-tool-073.png、control-tool-073-status.png | `ai:tool/Adobe Symbol Screener Tool`、`ai:menu/Adobe Advanced Toolbar Menu`、`ai:panel/drover control palette plugin` |
| AI-TOOLSTRIP-072 | 未选图稿，全宽 | 右击(24, 664)，点浮列(42, 180)，切到「符号样式器」 / Symbol Styler | 状态栏核对一致。常规布局。control-tool-074.png、control-tool-074-status.png | `ai:tool/Adobe Symbol Styler Tool`、`ai:menu/Adobe Advanced Toolbar Menu`、`ai:panel/drover control palette plugin` |
| AI-TOOLSTRIP-073 | 未选图稿，全宽 | 右击(24, 688)，点浮列(42, 12)，切到「柱形图」 / Column Graph | 状态栏核对一致。常规布局。control-tool-075.png、control-tool-075-status.png | `ai:tool/Adobe Column Graph Tool`、`ai:menu/Adobe Advanced Toolbar Menu`、`ai:panel/drover control palette plugin` |
| AI-TOOLSTRIP-074 | 未选图稿，全宽 | 右击(24, 688)，点浮列(42, 36)，切到「堆积柱形图」 / Stacked Column Graph | 状态栏核对一致。常规布局。control-tool-076.png、control-tool-076-status.png | `ai:tool/Adobe Stacked Column Graph Tool`、`ai:menu/Adobe Advanced Toolbar Menu`、`ai:panel/drover control palette plugin` |
| AI-TOOLSTRIP-075 | 未选图稿，全宽 | 右击(24, 688)，点浮列(42, 60)，切到「条形图」 / Bar Graph | 状态栏核对一致。常规布局。control-tool-077.png、control-tool-077-status.png | `ai:tool/Adobe Bar Graph Tool`、`ai:menu/Adobe Advanced Toolbar Menu`、`ai:panel/drover control palette plugin` |
| AI-TOOLSTRIP-076 | 未选图稿，全宽 | 右击(24, 688)，点浮列(42, 84)，切到「堆积条形图」 / Stacked Bar Graph | 状态栏核对一致。常规布局。control-tool-078.png、control-tool-078-status.png | `ai:tool/Adobe Stacked Bar Graph Tool`、`ai:menu/Adobe Advanced Toolbar Menu`、`ai:panel/drover control palette plugin` |
| AI-TOOLSTRIP-077 | 未选图稿，全宽 | 右击(24, 688)，点浮列(42, 108)，切到「折线图」 / Line Graph | 状态栏核对一致。常规布局。control-tool-079.png、control-tool-079-status.png | `ai:tool/Adobe Line Graph Tool`、`ai:menu/Adobe Advanced Toolbar Menu`、`ai:panel/drover control palette plugin` |
| AI-TOOLSTRIP-078 | 未选图稿，全宽 | 右击(24, 688)，点浮列(42, 132)，切到「面积图」 / Area Graph | 状态栏核对一致。常规布局。control-tool-080.png、control-tool-080-status.png | `ai:tool/Adobe Area Graph Tool`、`ai:menu/Adobe Advanced Toolbar Menu`、`ai:panel/drover control palette plugin` |
| AI-TOOLSTRIP-079 | 未选图稿，全宽 | 右击(24, 688)，点浮列(42, 156)，切到「散点图」 / Scatter Graph | 状态栏核对一致。常规布局。control-tool-081.png、control-tool-081-status.png | `ai:tool/Adobe Scatter Graph Tool`、`ai:menu/Adobe Advanced Toolbar Menu`、`ai:panel/drover control palette plugin` |
| AI-TOOLSTRIP-080 | 未选图稿，全宽 | 右击(24, 688)，点浮列(42, 180)，切到「饼图」 / Pie Graph | 状态栏核对一致。常规布局。control-tool-082.png、control-tool-082-status.png | `ai:tool/Adobe Pie Graph Tool`、`ai:menu/Adobe Advanced Toolbar Menu`、`ai:panel/drover control palette plugin` |
| AI-TOOLSTRIP-081 | 未选图稿，全宽 | 右击(24, 688)，点浮列(42, 204)，切到「雷达图」 / Radar Graph | 状态栏核对一致。常规布局。control-tool-083.png、control-tool-083-status.png | `ai:tool/Adobe Radar Graph Tool`、`ai:menu/Adobe Advanced Toolbar Menu`、`ai:panel/drover control palette plugin` |
| AI-TOOLSTRIP-082 | 未选图稿，全宽 | 点(24, 712)，切到「画板」 / Artboard | 状态栏核对一致。画板布局。control-tool-084.png、control-tool-084-status.png | `ai:tool/Adobe Crop Tool`、`ai:menu/Adobe Advanced Toolbar Menu`、`ai:panel/drover control palette plugin` |
| AI-TOOLSTRIP-083 | 未选图稿，全宽 | 右击(24, 736)，点浮列(42, 12)，切到「切片」 / Slice | 状态栏核对一致。常规布局。control-tool-085.png、control-tool-085-status.png | `ai:tool/Adobe Slice Tool`、`ai:menu/Adobe Advanced Toolbar Menu`、`ai:panel/drover control palette plugin` |
| AI-TOOLSTRIP-084 | 未选图稿，全宽 | 右击(24, 736)，点浮列(42, 36)，切到「切片选择」 / Slice Selection | 状态栏核对一致。常规布局。control-tool-086.png、control-tool-086-status.png | `ai:tool/Adobe Slice Select Tool`、`ai:menu/Adobe Advanced Toolbar Menu`、`ai:panel/drover control palette plugin` |
| AI-TOOLSTRIP-085 | 未选图稿，全宽 | 右击(24, 760)，点浮列(42, 12)，切到「抓手」 / Hand | 状态栏核对一致。常规布局。control-tool-087.png、control-tool-087-status.png | `ai:tool/Adobe Scroll Tool`、`ai:menu/Adobe Advanced Toolbar Menu`、`ai:panel/drover control palette plugin` |
| AI-TOOLSTRIP-086 | 未选图稿，全宽 | 右击(24, 760)，点浮列(42, 36)，切到「旋转视图」 / Rotate View | 状态栏核对一致。常规布局。control-tool-088.png、control-tool-088-status.png | `ai:tool/Adobe Rotate Canvas Tool`、`ai:menu/Adobe Advanced Toolbar Menu`、`ai:panel/drover control palette plugin` |
| AI-TOOLSTRIP-087 | 未选图稿，全宽 | 右击(24, 760)，点浮列(42, 60)，切到「打印拼贴」 / Print Tiling | 状态栏核对一致。常规布局。control-tool-089.png、control-tool-089-status.png | `ai:tool/Adobe Page Tool`、`ai:menu/Adobe Advanced Toolbar Menu`、`ai:panel/drover control palette plugin` |
| AI-TOOLSTRIP-088 | 未选图稿，全宽 | 点(24, 784)，切到「路径上的对象」 / Objects on Path | 状态栏核对一致。常规布局。control-tool-090.png、control-tool-090-status.png | `ai:tool/Adobe Constraints Tool`、`ai:menu/Adobe Advanced Toolbar Menu`、`ai:panel/drover control palette plugin` |
| AI-TOOLSTRIP-089 | 未选图稿，全宽 | 点(24, 808)，切到「缩放」 / Zoom | 状态栏核对一致。常规布局。control-tool-091.png、control-tool-091-status.png | `ai:tool/Adobe Zoom Tool`、`ai:menu/Adobe Advanced Toolbar Menu`、`ai:panel/drover control palette plugin` |
| AI-TOOLSTRIP-090 | 选择工具，全宽 | 主窗改为 1520 × 1173.33 | 控制栏 1512.67 × 35.33。全宽左侧各组都保留。 | `ai:tool/Adobe Select Tool`、`ai:menu/Adobe Advanced Toolbar Menu`、`ai:panel/drover control palette plugin` |
| AI-TOOLSTRIP-091 | 选择工具，平常 | 主窗改为 653.33 × 1173.33 | 控制栏 646 × 35.33。左侧只到灰色宽度配置文件。右端四图案保留。 | `ai:tool/Adobe Select Tool`、`ai:menu/Adobe Advanced Toolbar Menu`、`ai:panel/drover control palette plugin` |
| AI-TOOLSTRIP-092 | 选择工具，窄窗 | 主窗改为 487.33 × 1173.33 | 控制栏 480 × 35.33。左侧只到空白的描边粗细框，右端四图案仍在。 | `ai:tool/Adobe Select Tool`、`ai:menu/Adobe Advanced Toolbar Menu`、`ai:panel/drover control palette plugin` |
| AI-TOOLSTRIP-093 | 文字工具，全宽 | 主窗改为 1520 × 1173.33 | 控制栏 1512.67 × 35.33。字符只剩带下划线的标签。段落对齐三钮与两个列表下拉仍在。 | `ai:tool/Adobe Type Tool`、`ai:menu/Adobe Advanced Toolbar Menu`、`ai:panel/drover control palette plugin` |
| AI-TOOLSTRIP-094 | 文字工具，平常 | 主窗改为 653.33 × 1173.33 | 控制栏 646 × 35.33。左侧只到灰色宽度配置文件。右端四图案保留。 | `ai:tool/Adobe Type Tool`、`ai:menu/Adobe Advanced Toolbar Menu`、`ai:panel/drover control palette plugin` |
| AI-TOOLSTRIP-095 | 文字工具，窄窗 | 主窗改为 487.33 × 1173.33 | 控制栏 480 × 35.33。左侧只到空白的描边粗细框，右端四图案仍在。 | `ai:tool/Adobe Type Tool`、`ai:menu/Adobe Advanced Toolbar Menu`、`ai:panel/drover control palette plugin` |
| AI-TOOLSTRIP-096 | 直排文字工具，全宽 | 主窗改为 1520 × 1173.33 | 控制栏 1512.67 × 35.33。字符只剩带下划线的标签。段落对齐三钮与两个列表下拉仍在。 | `ai:tool/Adobe Vertical Type Tool`、`ai:menu/Adobe Advanced Toolbar Menu`、`ai:panel/drover control palette plugin` |
| AI-TOOLSTRIP-097 | 直排文字工具，平常 | 主窗改为 653.33 × 1173.33 | 控制栏 646 × 35.33。左侧只到灰色宽度配置文件。右端四图案保留。 | `ai:tool/Adobe Vertical Type Tool`、`ai:menu/Adobe Advanced Toolbar Menu`、`ai:panel/drover control palette plugin` |
| AI-TOOLSTRIP-098 | 直排文字工具，窄窗 | 主窗改为 487.33 × 1173.33 | 控制栏 480 × 35.33。左侧只到空白的描边粗细框，右端四图案仍在。 | `ai:tool/Adobe Vertical Type Tool`、`ai:menu/Adobe Advanced Toolbar Menu`、`ai:panel/drover control palette plugin` |
| AI-TOOLSTRIP-099 | 斑点画笔工具，全宽 | 主窗改为 1520 × 1173.33 | 控制栏 1512.67 × 35.33。全宽左侧各组都保留。 | `ai:tool/Adobe Blob Brush Tool`、`ai:menu/Adobe Advanced Toolbar Menu`、`ai:panel/drover control palette plugin` |
| AI-TOOLSTRIP-100 | 斑点画笔工具，平常 | 主窗改为 653.33 × 1173.33 | 控制栏 646 × 35.33。左侧只到灰色宽度配置文件。右端四图案保留。 | `ai:tool/Adobe Blob Brush Tool`、`ai:menu/Adobe Advanced Toolbar Menu`、`ai:panel/drover control palette plugin` |
| AI-TOOLSTRIP-101 | 斑点画笔工具，窄窗 | 主窗改为 487.33 × 1173.33 | 控制栏 480 × 35.33。左侧只到空白的描边粗细框，右端四图案仍在。 | `ai:tool/Adobe Blob Brush Tool`、`ai:menu/Adobe Advanced Toolbar Menu`、`ai:panel/drover control palette plugin` |
| AI-TOOLSTRIP-102 | 渐变工具，全宽 | 主窗改为 1520 × 1173.33 | 控制栏 1512.67 × 35.33。全宽左侧各组都保留。 | `ai:tool/Adobe Gradient Vector Tool`、`ai:menu/Adobe Advanced Toolbar Menu`、`ai:panel/Adobe Gradient Palette`、`ai:panel/drover control palette plugin` |
| AI-TOOLSTRIP-103 | 渐变工具，平常 | 主窗改为 653.33 × 1173.33 | 控制栏 646 × 35.33。不透明度和色轮仍在，渐变类型和方法消失。 | `ai:tool/Adobe Gradient Vector Tool`、`ai:menu/Adobe Advanced Toolbar Menu`、`ai:panel/Adobe Gradient Palette`、`ai:panel/drover control palette plugin` |
| AI-TOOLSTRIP-104 | 渐变工具，窄窗 | 主窗改为 487.33 × 1173.33 | 控制栏 480 × 35.33。左侧只到空白的描边粗细框，右端四图案仍在。 | `ai:tool/Adobe Gradient Vector Tool`、`ai:menu/Adobe Advanced Toolbar Menu`、`ai:panel/Adobe Gradient Palette`、`ai:panel/drover control palette plugin` |
| AI-TOOLSTRIP-105 | 画板工具，全宽 | 主窗改为 1520 × 1173.33 | 控制栏 1512.67 × 35.33。重新排列右边的三个附加图案不见了。 | `ai:tool/Adobe Crop Tool`、`ai:menu/Adobe Advanced Toolbar Menu`、`ai:panel/drover control palette plugin` |
| AI-TOOLSTRIP-106 | 画板工具，平常 | 主窗改为 653.33 × 1173.33 | 控制栏 646 × 35.33。仅左侧画板、自定和右端四图案。 | `ai:tool/Adobe Crop Tool`、`ai:menu/Adobe Advanced Toolbar Menu`、`ai:panel/drover control palette plugin` |
| AI-TOOLSTRIP-107 | 画板工具，窄窗 | 主窗改为 487.33 × 1173.33 | 控制栏 480 × 35.33。画板、自定还在，右端仅三图案。 | `ai:tool/Adobe Crop Tool`、`ai:menu/Adobe Advanced Toolbar Menu`、`ai:panel/drover control palette plugin` |

子控件没有单列清单 ID。

## 外观

| 状态 | 宽 × 高 | 本机截图名 | 原生字段字体高度 |
|---|---|---|---|
| 常规，全宽 | 2552.67 × 35.33 | tool-strip-001.png | 12 |
| 常规，平常 | 1512.67 × 35.33 | tool-strip-001-regular.png | 12 |
| 常规，窄窗 | 646 × 35.33 | tool-strip-001-narrow.png | 12 |
| 常规，最小宽度 | 480 × 35.33 | tool-strip-001-limit.png | 12 |
| 横排，全宽 | 2552.67 × 35.33 | tool-strip-012.png | 12 |
| 横排，平常 | 1512.67 × 35.33 | tool-strip-012-regular.png | 12 |
| 横排，窄窗 | 646 × 35.33 | tool-strip-012-narrow.png | 12 |
| 横排，最小宽度 | 480 × 35.33 | tool-strip-012-limit.png | 12 |
| 直排，全宽 | 2552.67 × 35.33 | tool-strip-015.png | 12 |
| 直排，平常 | 1512.67 × 35.33 | tool-strip-015-regular.png | 12 |
| 直排，窄窗 | 646 × 35.33 | tool-strip-015-narrow.png | 12 |
| 直排，最小宽度 | 480 × 35.33 | tool-strip-015-limit.png | 12 |
| 斑点画笔，全宽 | 2552.67 × 35.33 | tool-strip-031.png | 12 |
| 斑点画笔，平常 | 1512.67 × 35.33 | tool-strip-031-regular.png | 12 |
| 斑点画笔，窄窗 | 646 × 35.33 | tool-strip-031-narrow.png | 12 |
| 斑点画笔，最小宽度 | 480 × 35.33 | tool-strip-031-limit.png | 12 |
| 渐变，全宽 | 2552.67 × 35.33 | tool-strip-061.png | 12 |
| 渐变，平常 | 1512.67 × 35.33 | tool-strip-061-regular.png | 12 |
| 渐变，窄窗 | 646 × 35.33 | tool-strip-061-narrow.png | 12 |
| 渐变，最小宽度 | 480 × 35.33 | tool-strip-061-limit.png | 12 |
| 画板，全宽 | 2552.67 × 35.33 | tool-strip-084.png | 12 |
| 画板，平常 | 1512.67 × 35.33 | tool-strip-084-regular.png | 12 |
| 画板，窄窗 | 646 × 35.33 | tool-strip-084-narrow.png | 没读到 |
| 画板，最小宽度 | 480 × 35.33 | tool-strip-084-limit.png | 没读到 |

## 读图和复测条件

- 单画板 1200 × 720 pt，RGB，起始画布 47.06%。高级工具栏单列，控制在顶部。工具按钮的点位以主窗为原点，浮列点位以右键工具组为原点。其余坐标以控制栏外框为原点。英文列是对照译名。
- 截图序号沿用[工具双击去向](tool-double-click.md)的顺序。每次切换都读取图稿选区，并与先前同一工具的状态栏文字像素逐一核对。度量位于吸管组可见第二行。
- 每行先列控制栏图，再列状态栏图。例如 control-tool-001.png 从控制栏左上取 2552.67 × 34.67。control-tool-001-status.png 为核对工具名称的区域。逐像素比较前者，共 6 种结果。另以每种的代表工具测四个窗口宽度，tool-strip 图片包含底边，栏高 35.33。
- 主窗 2560 和 1520 宽时，控制栏起点 (4, 34)。主窗 653.33 和 487.33 宽时起点 (4, 55.33)。487.33 来自主窗给系统的最小宽度，实测此时控制栏宽 480。控件消失的精确临界宽度没看清。
- 底色 #323232，字段底 #262626。顶部 y=0.67 和下部 y=34 的横线为 #2D2D2D。读到的原生编辑框为宋体，高 12。自绘标签的字号没看清。右侧菜单图案距栏右缘 29.33 起。文档设置与首选项相隔约 5.33。
- JSON 的 states 按工具编号和宽度分组，controls 给各组的矩形。框和图案外缘取整到物理像素。星形图案只量可见位置，功能未试。
- [控制面板记录](control.md)另列选中一个或两个对象后的差异、隐藏方式和右端菜单。

### 常规布局

全宽逐项量取，共有 79 个工具在本例显示这组内容。调整宽度使用选择工具。

| 控件或图案 | 位置与大小 | 初始显示 |
|---|---|---|
| 拖动点 / Grip | (2, 8, 6, 18.67) | — |
| 对象类型 / Object Type | (15.33, 10.67, 60, 11.33) | 未选择对象 |
| 填色 / Fill | (113.33, 7.33, 37.33, 20) | 黑 |
| 描边色 / Stroke Color | (157.33, 7.33, 37.33, 20) | 无 |
| 描边 / Stroke | (207.33, 10.67, 33.33, 14.67) | 下划线 |
| 粗细 / Weight | (245.33, 6.67, 80.67, 21.33) | 空 |
| 宽度配置文件 / Width Profile | (331.33, 6.67, 108.67, 21.33) | 灰 |
| 画笔 / Brush | (446, 6.67, 105.33, 21.33) | 3 点圆形 |
| 不透明度 / Opacity | (558.67, 6.67, 131.33, 21.33) | 100% |
| 样式 / Style | (695.33, 6.67, 77.33, 21.33) | 浅灰样块 |
| 文档设置 / Document Setup | (785.33, 7.33, 68, 20) | — |
| 首选项 / Preferences | (858.67, 7.33, 67.33, 20) | — |
| 相同内容下拉 / Select Similar | (936, 8, 30.67, 18.67) | — |
| 星形标记 / Sparkle | (991.33, 8, 16, 17.33) | 未点 |
| 四向标记 / Cross | (2428, 8.67, 15.33, 15.33) | 灰 |
| 磁铁 / Magnet | (2455.33, 10, 14, 14) | — |
| 弧形磁铁及下拉 / Snap menu | (2480, 10, 21.33, 13.33) | — |
| 控制栏菜单 / Panel menu | (2523.33, 13.33, 11.33, 8.67) | — |

### 横排布局

全宽逐项量取，共有 4 个工具在本例显示这组内容。调整宽度使用文字工具。

| 控件或图案 | 位置与大小 | 初始显示 |
|---|---|---|
| 拖动点 / Grip | (2, 8, 6, 18.67) | — |
| 对象类型 / Object Type | (15.33, 10.67, 60, 11.33) | 未选择对象 |
| 填色 / Fill | (113.33, 7.33, 37.33, 20) | 黑 |
| 描边色 / Stroke Color | (157.33, 7.33, 37.33, 20) | 无 |
| 描边 / Stroke | (207.33, 10.67, 33.33, 14.67) | 下划线 |
| 粗细 / Weight | (245.33, 6.67, 80.67, 21.33) | 空 |
| 宽度配置文件 / Width Profile | (331.33, 6.67, 108.67, 21.33) | 灰 |
| 画笔 / Brush | (446, 6.67, 105.33, 21.33) | 3 点圆形 |
| 不透明度 / Opacity | (558.67, 6.67, 131.33, 21.33) | 100% |
| 样式 / Style | (695.33, 6.67, 77.33, 21.33) | 浅灰样块 |
| 字符 / Character | (787.33, 10.67, 33.33, 14.67) | 下划线 |
| 字体 / Font Family | (825.33, 6.67, 173.33, 21.33) | Adobe 宋体 Std |
| 字形 / Font Style | (1004.67, 6.67, 92, 21.33) | – |
| 字号 / Font Size | (1101.33, 6.67, 80.67, 21.33) | 12 pt |
| 段落 / Paragraph | (1189.33, 11.33, 33.33, 14) | 下划线 |
| 左齐 / Left | (1228, 5.33, 24.67, 24) | 已选 |
| 居中 / Center | (1252.67, 5.33, 24.67, 24) | 未选 |
| 右齐 / Right | (1277.33, 5.33, 24.67, 24) | 未选 |
| 项目符号 / Bullets | (1312.67, 9.33, 29.33, 15.33) | 带下拉 |
| 编号 / Numbering | (1349.33, 9.33, 29.33, 15.33) | 带下拉 |
| 文档设置 / Document Setup | (1392.67, 7.33, 68, 20) | — |
| 首选项 / Preferences | (1466, 7.33, 67.33, 20) | — |
| 相同内容下拉 / Select Similar | (1543.33, 8, 30.67, 18.67) | — |
| 星形标记 / Sparkle | (1598.67, 8, 16, 17.33) | 未点 |
| 四向标记 / Cross | (2428, 8.67, 15.33, 15.33) | 灰 |
| 磁铁 / Magnet | (2455.33, 10, 14, 14) | — |
| 弧形磁铁及下拉 / Snap menu | (2480, 10, 21.33, 13.33) | — |
| 控制栏菜单 / Panel menu | (2523.33, 13.33, 11.33, 8.67) | — |

### 直排布局

全宽逐项量取，共有 3 个工具在本例显示这组内容。调整宽度使用直排文字工具。

| 控件或图案 | 位置与大小 | 初始显示 |
|---|---|---|
| 拖动点 / Grip | (2, 8, 6, 18.67) | — |
| 对象类型 / Object Type | (15.33, 10.67, 60, 11.33) | 未选择对象 |
| 填色 / Fill | (113.33, 7.33, 37.33, 20) | 黑 |
| 描边色 / Stroke Color | (157.33, 7.33, 37.33, 20) | 无 |
| 描边 / Stroke | (207.33, 10.67, 33.33, 14.67) | 下划线 |
| 粗细 / Weight | (245.33, 6.67, 80.67, 21.33) | 空 |
| 宽度配置文件 / Width Profile | (331.33, 6.67, 108.67, 21.33) | 灰 |
| 画笔 / Brush | (446, 6.67, 105.33, 21.33) | 3 点圆形 |
| 不透明度 / Opacity | (558.67, 6.67, 131.33, 21.33) | 100% |
| 样式 / Style | (695.33, 6.67, 77.33, 21.33) | 浅灰样块 |
| 字符 / Character | (787.33, 10.67, 33.33, 14.67) | 下划线 |
| 字体 / Font Family | (825.33, 6.67, 173.33, 21.33) | Adobe 宋体 Std |
| 字形 / Font Style | (1004.67, 6.67, 92, 21.33) | – |
| 字号 / Font Size | (1101.33, 6.67, 80.67, 21.33) | 12 pt |
| 段落 / Paragraph | (1189.33, 11.33, 33.33, 14) | 下划线 |
| 顶对齐 / Top | (1228, 5.33, 24.67, 24) | 已选 |
| 居中 / Center | (1252.67, 5.33, 24.67, 24) | 未选 |
| 底对齐 / Bottom | (1277.33, 5.33, 24.67, 24) | 未选 |
| 项目符号 / Bullets | (1312.67, 9.33, 29.33, 15.33) | 带下拉 |
| 编号 / Numbering | (1349.33, 9.33, 29.33, 15.33) | 带下拉 |
| 文档设置 / Document Setup | (1392.67, 7.33, 68, 20) | — |
| 首选项 / Preferences | (1466, 7.33, 67.33, 20) | — |
| 相同内容下拉 / Select Similar | (1543.33, 8, 30.67, 18.67) | — |
| 星形标记 / Sparkle | (1598.67, 8, 16, 17.33) | 未点 |
| 四向标记 / Cross | (2428, 8.67, 15.33, 15.33) | 灰 |
| 磁铁 / Magnet | (2455.33, 10, 14, 14) | — |
| 弧形磁铁及下拉 / Snap menu | (2480, 10, 21.33, 13.33) | — |
| 控制栏菜单 / Panel menu | (2523.33, 13.33, 11.33, 8.67) | — |

### 斑点画笔布局

全宽逐项量取，共有 1 个工具在本例显示这组内容。调整宽度使用斑点画笔工具。

| 控件或图案 | 位置与大小 | 初始显示 |
|---|---|---|
| 拖动点 / Grip | (2, 8, 6, 18.67) | — |
| 对象类型 / Object Type | (15.33, 10.67, 60, 11.33) | 未选择对象 |
| 填色 / Fill | (113.33, 7.33, 37.33, 20) | 黑 |
| 描边色 / Stroke Color | (157.33, 7.33, 37.33, 20) | 无 |
| 描边 / Stroke | (207.33, 10.67, 33.33, 14.67) | 下划线 |
| 粗细 / Weight | (245.33, 6.67, 80.67, 21.33) | 空 |
| 宽度配置文件 / Width Profile | (331.33, 6.67, 108.67, 21.33) | 灰 |
| 画笔 / Brush | (446, 6.67, 105.33, 21.33) | 基本 |
| 不透明度 / Opacity | (558.67, 6.67, 131.33, 21.33) | 100% |
| 样式 / Style | (695.33, 6.67, 77.33, 21.33) | 浅灰样块 |
| 文档设置 / Document Setup | (785.33, 7.33, 68, 20) | — |
| 首选项 / Preferences | (858.67, 7.33, 67.33, 20) | — |
| 相同内容下拉 / Select Similar | (936, 8, 30.67, 18.67) | — |
| 星形标记 / Sparkle | (991.33, 8, 16, 17.33) | 未点 |
| 四向标记 / Cross | (2428, 8.67, 15.33, 15.33) | 灰 |
| 磁铁 / Magnet | (2455.33, 10, 14, 14) | — |
| 弧形磁铁及下拉 / Snap menu | (2480, 10, 21.33, 13.33) | — |
| 控制栏菜单 / Panel menu | (2523.33, 13.33, 11.33, 8.67) | — |

### 渐变布局

全宽逐项量取，共有 1 个工具在本例显示这组内容。调整宽度使用渐变工具。

| 控件或图案 | 位置与大小 | 初始显示 |
|---|---|---|
| 拖动点 / Grip | (2, 8, 6, 18.67) | — |
| 对象类型 / Object Type | (15.33, 10.67, 60, 11.33) | 未选择对象 |
| 填色 / Fill | (113.33, 7.33, 37.33, 20) | 黑 |
| 描边色 / Stroke Color | (157.33, 7.33, 37.33, 20) | 无 |
| 描边 / Stroke | (207.33, 10.67, 33.33, 14.67) | 下划线 |
| 粗细 / Weight | (245.33, 6.67, 80.67, 21.33) | 空 |
| 不透明度 / Opacity | (333.33, 6.67, 132, 21.33) | 100% |
| 色轮 / Color Wheel | (482, 8.67, 16.67, 16.67) | — |
| 渐变类型 / Gradient Type | (515.33, 10.67, 55.33, 12) | — |
| 线性 / Linear | (578.67, 5.33, 24.67, 24) | — |
| 径向 / Radial | (603.33, 5.33, 24.67, 24) | — |
| 任意形状 / Freeform | (628, 5.33, 24.67, 24) | — |
| 新功能点 / Dot | (657.33, 14, 6, 6) | 蓝 |
| 方法 / Method | (669.33, 6.67, 121.33, 21.33) | 空，灰 |
| 星形标记 / Sparkle | (813.33, 8, 16.67, 17.33) | 未点 |
| 四向标记 / Cross | (2428, 8.67, 15.33, 15.33) | 灰 |
| 磁铁 / Magnet | (2455.33, 10, 14, 14) | — |
| 弧形磁铁及下拉 / Snap menu | (2480, 10, 21.33, 13.33) | — |
| 控制栏菜单 / Panel menu | (2523.33, 13.33, 11.33, 8.67) | — |

### 画板布局

全宽逐项量取，共有 1 个工具在本例显示这组内容。调整宽度使用画板工具。

| 控件或图案 | 位置与大小 | 初始显示 |
|---|---|---|
| 拖动点 / Grip | (2, 8, 6, 18.67) | — |
| 对象类型 / Object Type | (16, 10.67, 23.33, 11.33) | 画板 |
| 预设 / Preset | (112.67, 6.67, 259.33, 21.33) | 自定 |
| 纵向 / Portrait | (377.33, 5.33, 24.67, 24) | 未选 |
| 横向 / Landscape | (402, 5.33, 24, 24) | 已选 |
| 填充 / Fill | (436.67, 6.67, 145.33, 21.33) | 透明（默认） |
| 填充色 / Fill Color | (592, 6.67, 20.67, 20.67) | 无 |
| 新建画板 / New Artboard | (626, 10.67, 11.33, 11.33) | 加号 |
| 删除画板 / Delete Artboard | (658.67, 10, 10.67, 12) | 灰 |
| 名称 / Name | (683.33, 6.67, 120.67, 21.33) | 画板 1 |
| 随画板移动或复制图稿 / Move or Copy Artwork with Artboard | (810, 4.67, 25.33, 24.67) | 深底 |
| 缩放图稿 / Scale Artwork | (846.67, 8.67, 18, 16.67) | 浅色图案 |
| 画板选项 / Artboard Options | (880, 8.67, 16.67, 16.67) | — |
| 参考点 / Reference Point | (906, 7.33, 19.33, 20) | 中点 |
| X | (935.33, 6.67, 72.67, 21.33) | 600 pt |
| Y | (1018, 6.67, 73.33, 21.33) | −360 pt |
| 宽 / Width | (1097.33, 6.67, 80.67, 21.33) | 1200 pt |
| 约束比例 / Constrain Proportions | (1188, 10.67, 14.67, 12.67) | 断链 |
| 高 / Height | (1212.67, 6.67, 80.67, 21.33) | 720 pt |
| 重新排列 / Rearrange | (1299.33, 6.67, 79.33, 20.67) | 灰，蓝点 |
| 虚线框下拉 / Frame menu | (1397.33, 10, 23.33, 14) | 灰 |
| 星形标记一 / Sparkle 1 | (1450.67, 8, 16, 17.33) | 未点 |
| 星形标记二 / Sparkle 2 | (1484.67, 8, 18, 16) | 蓝点，未点 |
| 四向标记 / Cross | (2428, 8.67, 15.33, 15.33) | 亮 |
| 磁铁 / Magnet | (2455.33, 10, 14, 14) | — |
| 弧形磁铁及下拉 / Snap menu | (2480, 10, 21.33, 13.33) | — |
| 控制栏菜单 / Panel menu | (2523.33, 13.33, 11.33, 8.67) | — |
