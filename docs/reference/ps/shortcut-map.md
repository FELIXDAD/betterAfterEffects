# Photoshop 默认键位对照

Photoshop 27.3.1，Windows 11，简体中文。来源为键盘快捷键窗口导出的 Photoshop 默认值摘要、七种状态的菜单树、工具栏和工具组实测记录。旧版还原与旧版通道均未勾选。

本页列出有绑定的行和容易混淆的同名项。空绑定保存在 [快捷键表](shortcuts.json)。行号前缀为 `ps:shortcut/`，菜单与工具 ID 的前缀分别为 `ps:menu/` 和 `ps:tool/`。[菜单](menus.json)和[工具](tools.json)的 shortcutRef 回指摘要行号。表中键位是显示值。实际按键结果需查看单独用例，尚未逐项测试焦点与输入框差异。

## 四张表

| 表 | 总行数 | 有绑定 | 键位数（含重复） | 无绑定 |
| --- | --- | --- | --- | --- |
| 应用程序菜单 | 701 | 98 | 106 | 603 |
| 面板菜单 | 421 | 8 | 8 | 413 |
| 工具 | 103 | 78 | 78 | 25 |
| 任务空间 | 39 | 32 | 32 | 7 |

## 应用程序菜单

按完整菜单路径和命令名核对。菜单树的 keys 只显示首个键，摘要另列八组第二键。例如放大的两个绑定是 `Ctrl++` 和 `Ctrl+=`。前者末尾的加号是键名。摘要与菜单的差别也见下方同名和变名表。

| 摘要行号 | 菜单 ID | 摘要路径 | 菜单英文名 | 菜单提示 | 摘要另列 | 备注 |
| --- | --- | --- | --- | --- | --- | --- |
| application-001 | file-10 | 文件 → 新建... | New | `Ctrl+N` | — | — |
| application-002 | file-20 | 文件 → 打开... | Open | `Ctrl+O` | — | — |
| application-003 | file-1520 | 文件 → 在 Bridge 中浏览... | Browse in Bridge | `Ctrl+Alt+O` | `Ctrl+Shift+O` | — |
| application-004 | file-21 | 文件 → 打开为... | Open As | `Ctrl+Alt+Shift+O` | — | — |
| application-007 | file-31 | 文件 → 关闭 | Close | `Ctrl+W` | — | — |
| application-008 | file-37 | 文件 → 关闭全部 | Close All | `Ctrl+Alt+W` | — | 被别的程序占用，没有真按过 |
| application-009 | file-46 | 文件 → 关闭其它 | Close Others | `Ctrl+Alt+P` | — | 被别的程序占用，没有真按过 |
| application-010 | file-1530 | 文件 → 关闭并转到 Bridge... | Close and Go to Bridge | `Ctrl+Shift+W` | — | 被别的程序占用，没有真按过 |
| application-011 | file-30 | 文件 → 存储 | Save | `Ctrl+S` | — | — |
| application-012 | file-32 | 文件 → 存储为... | Save As | `Ctrl+Shift+S` | — | — |
| application-013 | file-33 | 文件 → 存储副本... | Save a Copy | `Ctrl+Alt+S` | — | — |
| application-014 | file-34 | 文件 → 恢复 | Revert | `F12` | — | 被别的程序占用，没有真按过 |
| application-016 | file-3443 | 文件 → 导出 → 导出为... | Export As | `Ctrl+Alt+Shift+W` | — | — |
| application-018 | file-1695 | 文件 → 导出 → 存储为 Web 所用格式... | Save for Web | `Ctrl+Alt+Shift+S` | — | — |
| application-057 | file-1137 | 文件 → 文件简介... | File Info | `Ctrl+Alt+Shift+I` | — | — |
| application-058 | file-2101 | 文件 → 打印... | Print | `Ctrl+P` | — | — |
| application-059 | file-177 | 文件 → 打印一份 | Print One Copy | `Ctrl+Alt+Shift+P` | — | — |
| application-060 | file-36 | 文件 → 退出 | Exit | `Ctrl+Q` | — | — |
| application-061 | edit-101 | 编辑 → 还原 | Undo | `Ctrl+Z` | — | — |
| application-062 | edit-132 | 编辑 → 重做 | Redo | `Ctrl+Shift+Z` | — | — |
| application-063 | edit-133 | 编辑 → 切换最终状态 | Toggle Last State | `Ctrl+Alt+Z` | — | — |
| application-064 | edit-1154 | 编辑 → 渐隐... | Fade | `Ctrl+Shift+F` | — | — |
| application-065 | edit-103 | 编辑 → 剪切 | Cut | `Ctrl+X` | `F2` | — |
| application-066 | edit-104 | 编辑 → 拷贝 | Copy | `Ctrl+C` | `F3` | — |
| application-067 | edit-1107 | 编辑 → 合并拷贝 | Copy Merged | `Ctrl+Shift+C` | — | — |
| application-068 | edit-105 | 编辑 → 粘贴 | Paste | `Ctrl+V` | `F4` | — |
| application-070 | edit-1297 | 编辑 → 选择性粘贴 → 原位粘贴 | Paste in Place | `Ctrl+Shift+V` | — | — |
| application-071 | edit-1040 | 编辑 → 选择性粘贴 → 贴入 | Paste Into | `Ctrl+Alt+Shift+V` | — | — |
| application-074 | edit-5957 | 编辑 → 搜索 | Search | `Ctrl+F` | — | — |
| application-077 | edit-1042 | 编辑 → 填充... | Fill | `Shift+F5` | — | — |
| application-082 | edit-2220 | 编辑 → 内容识别缩放 | Content-Aware Scale | `Ctrl+Alt+Shift+C` | — | — |
| application-085 | edit-2207 | 编辑 → 自由变换 | Free Transform | `Ctrl+T` | — | — |
| application-086 | edit-2217 | 编辑 → 变换 → 再次 | Again | `Ctrl+Shift+T` | — | — |
| application-119 | edit-2344 | 编辑 → 颜色设置... | Color Settings | `Ctrl+Shift+K` | — | — |
| application-123 | edit-5980 | 编辑 → 键盘快捷键... | Keyboard Shortcuts | `Ctrl+Alt+Shift+K` | — | — |
| application-124 | edit-5982 | 编辑 → 菜单... | Menus | `Ctrl+Alt+Shift+M` | — | — |
| application-126 | edit-2311 | 编辑 → 首选项 → 常规... | General | `Ctrl+K` | — | — |
| application-159 | image-1801 | 图像 → 调整 → 色阶... | Levels | `Ctrl+L` | — | — |
| application-160 | image-1802 | 图像 → 调整 → 曲线... | Curves | `Ctrl+M` | — | — |
| application-163 | image-1805 | 图像 → 调整 → 色相/饱和度... | Hue/Saturation | `Ctrl+U` | — | — |
| application-164 | image-1804 | 图像 → 调整 → 色彩平衡... | Color Balance | `Ctrl+B` | — | — |
| application-165 | image-1824 | 图像 → 调整 → 黑白... | Black  White | `Ctrl+Alt+Shift+B` | — | — |
| application-169 | image-1701 | 图像 → 调整 → 反相 | Invert | `Ctrl+I` | — | — |
| application-176 | image-1809 | 图像 → 调整 → 去色 | Desaturate | `Ctrl+Shift+U` | — | — |
| application-180 | image-1808 | 图像 → 自动色调 | Auto Tone | `Ctrl+Shift+L` | — | — |
| application-181 | image-1810 | 图像 → 自动对比度 | Auto Contrast | `Ctrl+Alt+Shift+L` | — | — |
| application-182 | image-1817 | 图像 → 自动颜色 | Auto Color | `Ctrl+Shift+B` | — | 被别的程序占用，没有真按过 |
| application-183 | image-1030 | 图像 → 图像大小... | Image Size | `Ctrl+Alt+I` | — | — |
| application-184 | image-1776 | 图像 → 生成式放大... | Generative Upscale | `Ctrl+Alt+Shift+U` | — | 仅记入口 |
| application-185 | image-1031 | 图像 → 画布大小... | Canvas Size | `Ctrl+Alt+C` | — | — |
| application-209 | layer-1099 | 图层 → 新建 → 图层... | Layer | `Ctrl+Shift+N` | — | — |
| application-218 | layer-2970 | 图层 → 新建 → 通过拷贝的图层 | Layer Via Copy | `Ctrl+J` | — | — |
| application-219 | layer-2971 | 图层 → 新建 → 通过剪切的图层 | Layer Via Cut | `Ctrl+Shift+J` | — | — |
| application-225 | layer-3446 | 图层 → 快速导出为 PNG | Quick Export As PNG | `Ctrl+Shift+'` | — | — |
| application-226 | layer-3447 | 图层 → 导出为... | Export As | `Ctrl+Alt+Shift+'` | — | — |
| application-288 | layer-2972 | 图层 → 创建/释放剪贴蒙版 | Create Clipping Mask | `Ctrl+Alt+G` | — | — |
| application-342 | layer-2958 | 图层 → 图层编组 | Group Layers | `Ctrl+G` | — | — |
| application-343 | layer-2959 | 图层 → 取消图层编组 | Ungroup Layers | `Ctrl+Shift+G` | — | — |
| application-344 | layer-1114 | 图层 → 隐藏图层 | Hide Layers | `Ctrl+,` | — | — |
| application-345 | layer-2711 | 图层 → 排列 → 置为顶层 | Bring to Front | `Ctrl+Shift+]` | — | — |
| application-346 | layer-2712 | 图层 → 排列 → 前移一层 | Bring Forward | `Ctrl+]` | — | — |
| application-347 | layer-2713 | 图层 → 排列 → 后移一层 | Send Backward | `Ctrl+[` | — | — |
| application-348 | layer-2714 | 图层 → 排列 → 置为底层 | Send to Back | `Ctrl+Shift+[` | — | — |
| application-368 | layer-2957 | 图层 → 锁定图层... | Lock Layers | `Ctrl+/` | — | — |
| application-371 | layer-1166 | 图层 → 合并图层 | Merge Layers | `Ctrl+E` | — | — |
| application-372 | layer-1139 | 图层 → 合并可见图层 | Merge Visible | `Ctrl+Shift+E` | — | — |
| application-443 | select-1017 | 选择 → 全部 | All | `Ctrl+A` | — | — |
| application-444 | select-1016 | 选择 → 取消选择 | Deselect | `Ctrl+D` | — | — |
| application-445 | select-1943 | 选择 → 重新选择 | Reselect | `Ctrl+Shift+D` | — | — |
| application-446 | select-1018 | 选择 → 反选 | Inverse | `Ctrl+Shift+I` | `Shift+F7` | — |
| application-447 | select-2962 | 选择 → 所有图层 | All Layers | `Ctrl+Alt+A` | — | — |
| application-449 | select-2982 | 选择 → 查找图层 | Find Layers | `Ctrl+Alt+Shift+F` | — | — |
| application-455 | select-1115 | 选择 → 选择并遮住... | Select and Mask | `Ctrl+Alt+R` | — | — |
| application-460 | select-1036 | 选择 → 修改 → 羽化... | Feather | `Shift+F6` | — | — |
| application-467 | filter-1019 | 滤镜 → 上次滤镜操作 | Last Filter | `Ctrl+Alt+F` | — | — |
| application-471 | filter-d487 | 滤镜 → 自适应广角... | Adaptive Wide Angle | `Ctrl+Alt+Shift+A` | — | — |
| application-472 | filter-d488 | 滤镜 → Camera Raw 滤镜... | Camera Raw Filter | `Ctrl+Shift+A` | — | 被别的程序占用，没有真按过 |
| application-475 | filter-d489 | 滤镜 → 镜头校正... | Lens Correction | `Ctrl+Shift+R` | — | — |
| application-476 | filter-d490 | 滤镜 → 液化... | Liquify | `Ctrl+Shift+X` | — | — |
| application-477 | filter-d491 | 滤镜 → 消失点... | Vanishing Point | `Ctrl+Alt+V` | — | — |
| application-556 | view-1105 | 视图 → 校样颜色 | Proof Colors | `Ctrl+Y` | — | — |
| application-557 | view-1106 | 视图 → 色域警告 | Gamut Warning | `Ctrl+Shift+Y` | — | — |
| application-571 | view-1004 | 视图 → 放大 | Zoom In | `Ctrl++` | `Ctrl+=` | — |
| application-572 | view-1005 | 视图 → 缩小 | Zoom Out | `Ctrl+-` | — | — |
| application-573 | view-1192 | 视图 → 按屏幕大小缩放 | Fit on Screen | `Ctrl+0` | — | — |
| application-576 | view-1190 | 视图 → 100% | 100% | `Ctrl+1` | `Ctrl+Alt+0` | — |
| application-585 | view-3500 | 视图 → 显示额外内容 | Extras | `Ctrl+H` | — | — |
| application-588 | view-3502 | 视图 → 显示 → 目标路径 | Target Path | `Ctrl+Shift+H` | — | — |
| application-589 | view-3504 | 视图 → 显示 → 网格 | Grid | `Ctrl+'` | — | — |
| application-590 | view-3503 | 视图 → 显示 → 参考线 | Guides | `Ctrl+;` | — | — |
| application-605 | view-1002 | 视图 → 标尺 | Rulers | `Ctrl+R` | — | — |
| application-606 | view-3520 | 视图 → 对齐 | Snap | `Ctrl+Shift+;` | — | — |
| application-615 | view-2940 | 视图 → 参考线 → 锁定参考线 | Lock Guides | `Ctrl+Alt+;` | — | — |
| application-660 | window-1170 | 窗口 → 动作 | Actions | `Alt+F9` | `F9` | — |
| application-666 | window-1025 | 窗口 → 画笔设置 | Brush Settings | `F5` | — | — |
| application-677 | window-1098 | 窗口 → 图层 | Layers | `F7` | — | — |
| application-679 | window-1055 | 窗口 → 信息 | Info | `F8` | — | — |
| application-681 | window-1046 | 窗口 → 颜色 | Color | `F6` | — | — |

### 同名和变名

末尾的省略号、括号内助记数字、无文档时的标题和图层开关的合并写法分别核对。“显示 → 网格”出现两次，按同一路径下的实际绑定区分 Grid 和 Mesh。“上次滤镜操作”对应有键位的命令，四个同名隐藏项没有关联该行。

| 摘要行号 | 摘要路径 | 菜单实测名 | 菜单英文名 | 默认键 | 菜单 ID |
| --- | --- | --- | --- | --- | --- |
| application-099 | 编辑 → 变换 → 旋转 180 度 | 旋转 180 度(1) | Rotate 180° | — | edit-2208 |
| application-100 | 编辑 → 变换 → 顺时针旋转 90 度 | 顺时针旋转 90 度(9) | Rotate 90° Clockwise | — | edit-2209 |
| application-101 | 编辑 → 变换 → 逆时针旋转 90 度 | 逆时针旋转 90 度(0) | Rotate 90° Counter Clockwise | — | edit-2210 |
| application-149 | 图像 → 模式 → 索引颜色 | 索引颜色... | Indexed Color | — | image-1009 |
| application-186 | 图像 → 图像旋转 → 180 度 | 180 度(1) | 180° | — | image-2993 |
| application-187 | 图像 → 图像旋转 → 顺时针 90 度 | 顺时针 90 度(9) | 90° Clockwise | — | image-2991 |
| application-188 | 图像 → 图像旋转 → 逆时针 90 度 | 逆时针 90 度(0) | 90° Counter Clockwise | — | image-2992 |
| application-210 | 图层 → 新建 → 背景 | 背景图层... | Layer from Background | — | layer-1942 |
| application-222 | 图层 → 复制图层（组）... | 复制图层... | Duplicate Layer | — | layer-1135 |
| application-223 | 图层 → 删除 → 删除图层（组） | 图层 | Layer | — | layer-1100 |
| application-244 | 图层 → 图层样式 → 显示/隐藏所有效果 | 隐藏所有效果 | Hide All Effects | — | layer-1306 |
| application-280 | 图层 → 图层蒙版 → 启用/禁用图层蒙版 | 启用 | Enable | — | layer-1159 |
| application-281 | 图层 → 图层蒙版 → 链接/取消链接图层蒙版 | 链接 | Link | — | layer-5085 |
| application-286 | 图层 → 矢量蒙版 → 启用/禁用矢量蒙版 | 启用 | Enable | — | layer-1959 |
| application-287 | 图层 → 矢量蒙版 → 链接/取消链接矢量蒙版 | 链接 | Link | — | layer-2109 |
| application-288 | 图层 → 创建/释放剪贴蒙版 | 创建剪贴蒙版 | Create Clipping Mask | `Ctrl+Alt+G` | layer-2972 |
| application-337 | 图层 → 栅格化 → 3D | 3D(3) | 3D | — | layer-3553 |
| application-369 | 图层 → 链接/取消链接图层 | 链接图层 | Link Layers | — | layer-2961 |
| application-467 | 滤镜 → 上次滤镜操作 | 上次滤镜操作 | Last Filter | `Ctrl+Alt+F` | filter-1019 |
| application-589 | 视图 → 显示 → 网格 | 网格 | Grid | `Ctrl+'` | view-3504 |
| application-600 | 视图 → 显示 → 网格 | 网格 | Mesh | — | view-3517 |
| application-644 | 窗口 → 排列 → 新建窗口 | 为 “{document}” 新建窗口 | New Window for {document} | — | window-1001 |

## 面板菜单

有绑定的八行全部来自图层面板。按相同键位列出应用程序菜单行，用于核对两个入口。当前图层类型、选区和面板焦点仍会影响命令状态。

| 摘要行号 | 面板菜单 | 默认键 | 同键行号 | 应用程序菜单 |
| --- | --- | --- | --- | --- |
| panels-288 | 图层 → 新建图层... | `Ctrl+Shift+N` | application-209 | 图层 → 新建 → 图层... |
| panels-293 | 图层 → 取消图层编组 | `Ctrl+Shift+G` | application-343 | 图层 → 取消图层编组 |
| panels-298 | 图层 → 快速导出为 PNG | `Ctrl+Shift+'` | application-225 | 图层 → 快速导出为 PNG |
| panels-299 | 图层 → 导出为... | `Ctrl+Alt+Shift+'` | application-226 | 图层 → 导出为... |
| panels-309 | 图层 → 锁定图层... | `Ctrl+/` | application-368 | 图层 → 锁定图层... |
| panels-317 | 图层 → 创建/释放剪贴蒙版 | `Ctrl+Alt+G` | application-288 | 图层 → 创建/释放剪贴蒙版 |
| panels-320 | 图层 → 合并图层 | `Ctrl+E` | application-371 | 图层 → 合并图层 |
| panels-321 | 图层 → 合并可见图层 | `Ctrl+Shift+E` | application-372 | 图层 → 合并可见图层 |

## 工具

按工具栏组和可见中文名对应。相同字母可对应同组多个工具。没有普通工具栏组号的专用工具不参与此处匹配。其余命令包括颜色、屏幕模式、画笔和图层边界等操作。工具和任务空间英文为对照译名。逗号、句点和两个尖括号所在四行仅保留中文读数，实际切换目标没看清。

方括号各出现两次。画笔状态下，减小、增加直径和硬度见[画笔实按 001–004](interaction/brush-tool.md)。摘要把 Shift 加左右方括号写成 `{` 和 `}`。图层边界两行的生效条件还没测。

| 摘要行号 | 组 | 工具或命令 | 工具英文名 | 默认键 | 工具 ID |
| --- | --- | --- | --- | --- | --- |
| tools-001 | 1 | 移动工具 | Move Tool | `V` | moveTool |
| tools-002 | 1 | 画板工具 | Artboard Tool | `V` | artboardTool |
| tools-003 | 2 | 矩形选框工具 | Rectangular Marquee Tool | `M` | marqueeRectTool |
| tools-004 | 2 | 椭圆选框工具 | Elliptical Marquee Tool | `M` | marqueeEllipTool |
| tools-005 | 2 | 单行选框工具 | Single Row Marquee Tool | — | marqueeSingleRowTool |
| tools-006 | 2 | 单列选框工具 | Single Column Marquee Tool | — | marqueeSingleColumnTool |
| tools-007 | 3 | 选区画笔工具 | Selection Brush Tool | `L` | selectionBrushTool |
| tools-008 | 3 | 套索工具 | Lasso Tool | `L` | lassoTool |
| tools-009 | 3 | 多边形套索工具 | Polygonal Lasso Tool | `L` | polySelTool |
| tools-010 | 3 | 磁性套索工具 | Magnetic Lasso Tool | `L` | magneticLassoTool |
| tools-011 | 4 | 对象选择工具 | Object Selection Tool | `W` | magicLassoTool |
| tools-012 | 4 | 快速选择工具 | Quick Selection Tool | `W` | quickSelectTool |
| tools-013 | 4 | 魔棒工具 | Magic Wand Tool | `W` | magicWandTool |
| tools-014 | 5 | 裁剪工具 | Crop Tool | `C` | cropTool |
| tools-015 | 5 | 透视裁剪工具 | Perspective Crop Tool | `C` | perspectiveCropTool |
| tools-016 | 5 | 切片工具 | Slice Tool | `C` | sliceTool |
| tools-017 | 5 | 切片选择工具 | Slice Select Tool | `C` | sliceSelectTool |
| tools-018 | 6 | 图框工具 | Frame Tool | `K` | framedGroupTool |
| tools-019 | 7 | 吸管工具 | Eyedropper Tool | `I` | eyedropperTool |
| tools-020 | 7 | 颜色取样器工具 | Color Sampler Tool | `I` | colorSamplerTool |
| tools-021 | 7 | 标尺工具 | Ruler Tool | `I` | rulerTool |
| tools-022 | 7 | 注释工具 | Note Tool | `I` | textAnnotTool |
| tools-023 | 7 | 计数工具 | Count Tool | `I` | countTool |
| tools-024 | 8 | 污点修复画笔工具 | Spot Healing Brush Tool | `J` | spotHealingBrushTool |
| tools-025 | 8 | 移除工具 | Remove Tool | `J` | removeTool |
| tools-026 | 8 | 修复画笔工具 | Healing Brush Tool | `J` | magicStampTool |
| tools-027 | 8 | 修补工具 | Patch Tool | `J` | patchSelection |
| tools-028 | 8 | 内容感知移动工具 | Content-Aware Move Tool | `J` | recomposeSelection |
| tools-029 | 8 | 红眼工具 | Red Eye Tool | `J` | redEyeTool |
| tools-030 | 9 | 画笔工具 | Brush Tool | `B` | paintbrushTool |
| tools-031 | 9 | 铅笔工具 | Pencil Tool | `B` | pencilTool |
| tools-032 | 9 | 颜色替换工具 | Color Replacement Tool | `B` | colorReplacementBrushTool |
| tools-033 | 9 | 混合器画笔工具 | Mixer Brush Tool | `B` | wetBrushTool |
| tools-034 | 10 | 仿制图章工具 | Clone Stamp Tool | `S` | cloneStampTool |
| tools-035 | 10 | 图案图章工具 | Pattern Stamp Tool | `S` | patternStampTool |
| tools-036 | 11 | 历史记录画笔工具 | History Brush Tool | `Y` | historyBrushTool |
| tools-037 | 11 | 历史记录艺术画笔工具 | Art History Brush Tool | `Y` | artBrushTool |
| tools-038 | 12 | 橡皮擦工具 | Eraser Tool | `E` | eraserTool |
| tools-039 | 12 | 背景橡皮擦工具 | Background Eraser Tool | `E` | backgroundEraserTool |
| tools-040 | 12 | 魔术橡皮擦工具 | Magic Eraser Tool | `E` | magicEraserTool |
| tools-041 | 13 | 渐变工具 | Gradient Tool | `G` | gradientTool |
| tools-042 | 13 | 油漆桶工具 | Paint Bucket Tool | `G` | bucketTool |
| tools-043 | 14 | 模糊工具 | Blur Tool | — | blurTool |
| tools-044 | 14 | 锐化工具 | Sharpen Tool | — | sharpenTool |
| tools-045 | 14 | 涂抹工具 | Smudge Tool | — | smudgeTool |
| tools-046 | 15 | 调整画笔工具 | Adjustment Brush Tool | — | adjustmentBrushTool |
| tools-047 | 16 | 减淡工具 | Dodge Tool | `O` | dodgeTool |
| tools-048 | 16 | 加深工具 | Burn Tool | `O` | burnInTool |
| tools-049 | 16 | 海绵工具 | Sponge Tool | `O` | saturationTool |
| tools-050 | 17 | 钢笔工具 | Pen Tool | `P` | penTool |
| tools-051 | 17 | 自由钢笔工具 | Freeform Pen Tool | `P` | freeformPenTool |
| tools-052 | 17 | 弯度钢笔工具 | Curvature Pen Tool | `P` | curvaturePenTool |
| tools-053 | 17 | 添加锚点工具 | Add Anchor Point Tool | — | addKnotTool |
| tools-054 | 17 | 删除锚点工具 | Delete Anchor Point Tool | — | deleteKnotTool |
| tools-055 | 17 | 转换点工具 | Convert Point Tool | — | convertKnotTool |
| tools-056 | 18 | 横排文字工具 | Horizontal Type Tool | `T` | typeCreateOrEditTool |
| tools-057 | 18 | 直排文字工具 | Vertical Type Tool | `T` | typeVerticalCreateOrEditTool |
| tools-058 | 18 | 直排文字蒙版工具 | Vertical Type Mask Tool | `T` | typeVerticalCreateMaskTool |
| tools-059 | 18 | 横排文字蒙版工具 | Horizontal Type Mask Tool | `T` | typeCreateMaskTool |
| tools-060 | 19 | 路径选择工具 | Path Selection Tool | `A` | pathComponentSelectTool |
| tools-061 | 19 | 直接选择工具 | Direct Selection Tool | `A` | directSelectTool |
| tools-062 | 20 | 矩形工具 | Rectangle Tool | `U` | rectangleTool |
| tools-063 | 20 | 椭圆工具 | Ellipse Tool | `U` | ellipseTool |
| tools-064 | 20 | 三角形工具 | Triangle Tool | `U` | triangleTool |
| tools-065 | 20 | 多边形工具 | Polygon Tool | `U` | polygonTool |
| tools-066 | 20 | 星形工具 | Star Tool | `U` | StarTool |
| tools-067 | 20 | 直线工具 | Line Tool | `U` | lineTool |
| tools-068 | 20 | 自定形状工具 | Custom Shape Tool | `U` | customShapeTool |
| tools-069 | 21 | 抓手工具 | Hand Tool | `H` | handTool |
| tools-070 | 21 | 旋转视图工具 | Rotate View Tool | `R` | rotateTool |
| tools-071 | 22 | 缩放工具 | Zoom Tool | `Z` | zoomTool |
| tools-073 | — | 默认前景色/背景色 | Default Foreground/Background Colors | `D` | — |
| tools-074 | — | 前景色/背景色互换 | Swap Foreground and Background Colors | `X` | — |
| tools-075 | — | 切换标准/快速蒙版模式 | Toggle Standard/Quick Mask Mode | `Q` | — |
| tools-076 | — | 切换屏幕模式 | Cycle Screen Modes | `F` | — |
| tools-077 | — | 切换保留透明区域 | Toggle Preserve Transparency | `/` | — |
| tools-078 | — | 减小画笔大小 | Decrease Brush Size | `[` | — |
| tools-079 | — | 增加画笔大小 | Increase Brush Size | `]` | — |
| tools-080 | — | 减小画笔硬度 | Decrease Brush Hardness | `{` | — |
| tools-081 | — | 增加画笔硬度 | Increase Brush Hardness | `}` | — |
| tools-082 | — | 渐细画笔 | 没看清 | `,` | — |
| tools-083 | — | 渐粗画笔 | 没看清 | `.` | — |
| tools-084 | — | 最细画笔 | 没看清 | `<` | — |
| tools-085 | — | 最粗画笔 | 没看清 | `>` | — |
| tools-100 | — | 切换预览模式 | Toggle Preview Mode | `N` | — |
| tools-102 | — | 显示上一个图层边界 | Show Previous Layer Bounds | `]` | — |
| tools-103 | — | 显示下一个图层边界 | Show Next Layer Bounds | `[` | — |

## 任务空间

按所在任务空间读键位。B 在选择并遮住中对应画笔，在内容识别填充中对应取样画笔。Neural Filters 只记录键表，未进入服务。

| 摘要行号 | 任务空间与命令 | 英文对照 | 默认键 |
| --- | --- | --- | --- |
| taskspaces-001 | 选择并遮住 → 工具 → 快速选择工具 | Quick Selection Tool | `W` |
| taskspaces-002 | 选择并遮住 → 工具 → 调整边缘画笔工具 | Refine Edge Brush Tool | `R` |
| taskspaces-003 | 选择并遮住 → 工具 → 画笔工具 | Brush Tool | `B` |
| taskspaces-004 | 选择并遮住 → 工具 → 对象选择工具 | Object Selection Tool | `W` |
| taskspaces-005 | 选择并遮住 → 工具 → 套索工具 | Lasso Tool | `L` |
| taskspaces-006 | 选择并遮住 → 工具 → 多边形套索工具 | Polygonal Lasso Tool | `L` |
| taskspaces-007 | 选择并遮住 → 工具 → 抓手工具 | Hand Tool | `H` |
| taskspaces-008 | 选择并遮住 → 工具 → 缩放工具 | Zoom Tool | `Z` |
| taskspaces-009 | 选择并遮住 → 属性和工具选项 → 循环切换工具模式 | Cycle Tool Modes | `E` |
| taskspaces-010 | 选择并遮住 → 属性和工具选项 → 显示边缘 | Show Edge | `J` |
| taskspaces-011 | 选择并遮住 → 属性和工具选项 → 显示原稿 | Show Original | `P` |
| taskspaces-012 | 选择并遮住 → 属性和工具选项 → 高品质预览 | High Quality Preview | — |
| taskspaces-013 | 选择并遮住 → 属性和工具选项 → 循环切换视图模式 | Cycle View Modes | `F` |
| taskspaces-014 | 选择并遮住 → 属性和工具选项 → 停用视图 | Disable View | `X` |
| taskspaces-015 | 选择并遮住 → 属性和工具选项 → 闪烁虚线 | Marching Ants | `M` |
| taskspaces-016 | 选择并遮住 → 属性和工具选项 → 叠加 | Overlay | `V` |
| taskspaces-017 | 选择并遮住 → 属性和工具选项 → 黑底 | On Black | `A` |
| taskspaces-018 | 选择并遮住 → 属性和工具选项 → 白底 | On White | `T` |
| taskspaces-019 | 选择并遮住 → 属性和工具选项 → 黑白 | Black & White | `K` |
| taskspaces-020 | 选择并遮住 → 属性和工具选项 → 图层 | On Layers | `Y` |
| taskspaces-021 | 选择并遮住 → 属性和工具选项 → 洋葱皮 | Onion Skin | `O` |
| taskspaces-022 | 选择并遮住 → 属性和工具选项 → 智能半径 | Smart Radius | — |
| taskspaces-023 | 选择并遮住 → 属性和工具选项 → 净化颜色 | Decontaminate Colors | — |
| taskspaces-024 | 内容识别填充 → 工具 → 取样画笔工具 | Sampling Brush Tool | `B` |
| taskspaces-025 | 内容识别填充 → 工具 → 套索工具 | Lasso Tool | `L` |
| taskspaces-026 | 内容识别填充 → 工具 → 多边形套索工具 | Polygonal Lasso Tool | `L` |
| taskspaces-027 | 内容识别填充 → 工具 → 对齐工具 | Alignment Tool | `A` |
| taskspaces-028 | 内容识别填充 → 工具 → 抓手工具 | Hand Tool | `H` |
| taskspaces-029 | 内容识别填充 → 工具 → 缩放工具 | Zoom Tool | `Z` |
| taskspaces-030 | 内容识别填充 → 属性和工具选项 → 循环切换工具模式 | Cycle Tool Modes | `E` |
| taskspaces-031 | 内容识别填充 → 属性和工具选项 → 显示取样区域 | Show Sampling Area | — |
| taskspaces-032 | 内容识别填充 → 属性和工具选项 → 对所有图层取样 | Sample All Layers | — |
| taskspaces-033 | 内容识别填充 → 属性和工具选项 → 缩放 | Scale | — |
| taskspaces-034 | 内容识别填充 → 属性和工具选项 → 镜像 | Mirror | — |
| taskspaces-035 | Neural Filters → 工具 → 抓手工具 | Hand Tool | `H` |
| taskspaces-036 | Neural Filters → 工具 → 缩放工具 | Zoom Tool | `Z` |
| taskspaces-037 | Neural Filters → 工具 → 取样画笔工具 | Sampling Brush Tool | `S` |
| taskspaces-038 | Neural Filters → 工具 → 选区画笔工具 | Selection Brush Tool | `B` |
| taskspaces-039 | Neural Filters → 工具 → 选区移除画笔工具 | Selection Removal Brush Tool | `E` |

## 摘要外的画笔操作

以下用例在画笔工具下实际操作过。两位数保留按键顺序，具体初始值、时间间隔和结果见[画笔键鼠](interaction/brush-tool.md)。

| 行号 | 操作 | 实测键鼠 | 用例 |
| --- | --- | --- | --- |
| brush-opacity | 画笔不透明度 | `1`、`0`、`3`、`00`、`27` | PS-BRUSHTOOL-005、PS-BRUSHTOOL-006、PS-BRUSHTOOL-007、PS-BRUSHTOOL-008、PS-BRUSHTOOL-009 |
| brush-flow | 画笔流量 | `Shift+4`、`Shift+0` | PS-BRUSHTOOL-010、PS-BRUSHTOOL-011 |
| brush-sample | 临时取前景色 | `Alt+左键` | PS-BRUSHTOOL-012 |
| brush-line | 连接上一点 | `Shift+左键` | PS-BRUSHTOOL-013、PS-BRUSHTOOL-014 |
| brush-diameter | 拖动调整直径 | `Alt+右键横拖` | PS-BRUSHTOOL-017、PS-BRUSHTOOL-018 |
| brush-hardness | 拖动调整硬度 | `Alt+右键纵拖` | PS-BRUSHTOOL-019、PS-BRUSHTOOL-020 |
