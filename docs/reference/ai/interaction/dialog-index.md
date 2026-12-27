# 对话框入口索引（Dialog Index）

Illustrator 2026 30.1.0（136R） · Windows 11 专业版 26200 x64 · 简体中文 · 3840 × 2160，150% · 2026-12-27

主菜单 125 个非效果省略号入口，107 个已找到实机记录，18 个未执行。面板菜单基准状态中另有 74 个省略号入口，已从面板执行 68 个，余 6 个。

按入口计数。一个入口可能出现多个窗口，也可能只激活面板或切换到画布操作。每一行链接到对应实测步骤，沿用原编号。每份记录开头列出已测和未测范围。首次显示、确认、取消、撤销和输入边界分别记录。仅测首次显示的窗口仍需补齐后续操作。

- [结构化索引](dialog-index.json)逐项列出完整编号、入口 ID 和同名记录。未执行的入口没有操作编号。
- 另见[面板](panel-index.md)、[工具栏双击](tool-double-click.md)及[效果](effects-index.md)。单击画板打开的尺寸窗口等见文末。
- 位置和尺寸按系统缩放 100% 的 px 表示。缩放、截图名和坐标原点见各记录。

## 主菜单

按[菜单清单](../menus.md)的次序取末尾有三个英文句点的命令，排除效果分支。表内的起止编号共用同一前缀。首选项按同一个窗口内的分类切换验证，未逐个重开所有顶层入口。系统文件窗口只检查界面和取消。

| 序 | 入口 | 结果或限制 | 对应实测 | 清单 ID |
|---|---|---|---|---|
| 1 | 文件 ▸ 新建... | 新建及更多设置 | [新建文档](new-document.md) AI-NEWDOC-001 至 015、[更多设置](new-document-more.md) AI-NEWMORE-001 至 005 | `ai:menu/new` |
| 2 | 文件 ▸ 从模板新建... | 系统文件窗口 | [从模板新建](new-from-template.md) AI-TEMPLATE-001 至 006 | `ai:menu/newFromTemplate` |
| 3 | 文件 ▸ 打开... | 系统文件窗口 | [打开](open-file.md) AI-OPENFILE-001 至 005 | `ai:menu/open` |
| 4 | 文件 ▸ 在 Bridge 中浏览... | 未执行。外部应用入口 | — | `ai:menu/Adobe Bridge Browse` |
| 5 | 文件 ▸ 存储为... | 系统文件窗口 | [存储为](save-as.md) AI-SAVEAS-001 至 005 | `ai:menu/saveas` |
| 6 | 文件 ▸ 存储副本... | 系统文件窗口 | [存储副本](save-a-copy.md) AI-SAVECOPY-001 至 005 | `ai:menu/saveacopy` |
| 7 | 文件 ▸ 存储选中的切片... | 系统文件窗口 | [存储选中的切片](save-selected-slices.md) AI-SAVESLICES-001 至 005 | `ai:menu/Adobe AI Save Selected Slices` |
| 8 | 文件 ▸ 存储为模板... | 系统文件窗口 | [存储为模板](save-as-template.md) AI-SAVETEMPLATE-001 至 005 | `ai:menu/saveasTemplate` |
| 9 | 文件 ▸ 搜索 Adobe Stock... | 未执行。Adobe Stock | — | `ai:menu/Search Adobe Stock` |
| 10 | 文件 ▸ 置入... | 系统文件窗口 | [置入](place.md) AI-PLACE-001 至 006 | `ai:menu/AI Place` |
| 11 | 文件 ▸ 邀请编辑... | 未执行。协同编辑 | — | `ai:menu/Invite People` |
| 12 | 文件 ▸ 共享以供审阅... | 未执行。云端审阅 | — | `ai:menu/Share For Review` |
| 13 | 文件 ▸ 导出 ▸ 导出为多种屏幕所用格式... | 导出窗口，画板和资源两页 | [导出为多种屏幕所用格式](export-for-screens.md) AI-SCREENS-001 至 009 | `ai:menu/exportForScreens` |
| 14 | 文件 ▸ 导出 ▸ 导出为... | 系统文件窗口 | [导出为](export-as.md) AI-EXPORTAS-001 至 005 | `ai:menu/export` |
| 15 | 文件 ▸ 导出 ▸ 存储为 Web 所用格式（旧版）... | 窗口 | [存储为 Web 所用格式（旧版）](save-for-web.md) AI-SAVEWEB-001 至 006 | `ai:menu/Adobe AI Save For Web` |
| 16 | 文件 ▸ 导出所选项目... | 导出窗口，定位至资源 | [导出所选项目](export-selection.md) AI-EXPORTSEL-001 至 003 | `ai:menu/exportSelection` |
| 17 | 文件 ▸ 打包... | 未存时灰显，本地 SVG 可打开 | [打包](package.md) AI-PACKAGE-001 至 003 | `ai:menu/Package Menu Item` |
| 18 | 文件 ▸ 脚本 ▸ 其它脚本... | 系统文件窗口 | [其它脚本](other-script.md) AI-OTHERSCRIPT-001 至 006 | `ai:menu/ai_browse_for_script` |
| 19 | 文件 ▸ 文档设置... | 窗口 | [文档设置](document-setup.md) AI-DOCSET-001 至 003 | `ai:menu/document` |
| 20 | 文件 ▸ 文件信息... | 文件信息，已看 12 页中的 10 页 | [文件信息](file-info.md) AI-FILEINFO-001 至 014 | `ai:menu/File Info` |
| 21 | 文件 ▸ 打印... | 打印窗口，未打印 | [打印](print.md) AI-PRINT-001 至 008 | `ai:menu/Print` |
| 22 | 编辑 ▸ 查找和替换... | 窗口 | [查找和替换](find-and-replace.md) AI-FINDTEXT-001 至 002 | `ai:menu/Find and Replace` |
| 23 | 编辑 ▸ 拼写检查 ▸ 拼写检查... | 窗口 | [拼写检查](check-spelling.md) AI-SPELL-001 至 003 | `ai:menu/Check Spelling` |
| 24 | 编辑 ▸ 编辑自定词典... | 窗口 | [编辑自定词典](custom-dictionary.md) AI-DICT-001 至 002 | `ai:menu/Edit Custom Dictionary...` |
| 25 | 编辑 ▸ 编辑颜色 ▸ 重新着色图稿... | 重新着色及高级选项 | [重新着色图稿浮动区](recolor-artwork.md) AI-RECOLOR-001 至 003、[重新着色图稿 · 高级选项](recolor-artwork-advanced.md) AI-RECOLORADV-001 至 005 | `ai:menu/Recolor Art Dialog` |
| 26 | 编辑 ▸ 编辑颜色 ▸ 使用预设值重新着色 ▸ 颜色库... | 窗口 | [颜色库与重新着色图稿](color-library.md) AI-COLORLIB-001 至 003 | `ai:menu/#-2147483229` |
| 27 | 编辑 ▸ 编辑颜色 ▸ 叠印黑色... | 窗口 | [叠印黑色](overprint-black.md) AI-OVERBLACK-001 至 002 | `ai:menu/Overprint2` |
| 28 | 编辑 ▸ 编辑颜色 ▸ 调整色彩平衡... | 窗口 | [调整颜色](adjust-color-balance.md) AI-ADJUSTCOLOR-001 至 002 | `ai:menu/Adjust3` |
| 29 | 编辑 ▸ 编辑颜色 ▸ 调整饱和度... | 窗口 | [饱和度](saturate.md) AI-SATURATE-001 至 002 | `ai:menu/Saturate3` |
| 30 | 编辑 ▸ 透明度拼合器预设... | 窗口 | [透明度拼合器预设](flattener-presets.md) AI-FLATPRESETS-001 至 002 | `ai:menu/Transparency Presets` |
| 31 | 编辑 ▸ 打印预设... | 窗口 | [打印预设](print-presets.md) AI-PRINTPRESETS-001 至 002 | `ai:menu/Print Presets` |
| 32 | 编辑 ▸ Adobe PDF 预设... | 窗口 | [Adobe PDF 预设](pdf-presets.md) AI-PDFPRESETS-001 至 002 | `ai:menu/PDF Presets` |
| 33 | 编辑 ▸ 透视网格预设... | 窗口 | [透视网格预设](perspective-grid-presets.md) AI-GRIDPRESETS-001 至 002 | `ai:menu/PerspectiveGridPresets` |
| 34 | 编辑 ▸ 颜色设置... | 窗口 | [颜色设置](color-settings.md) AI-COLORSET-001 至 003 | `ai:menu/color` |
| 35 | 编辑 ▸ 指定配置文件... | 窗口 | [指定配置文件](assign-profile.md) AI-PROFILE-001 至 002 | `ai:menu/assignprofile` |
| 36 | 编辑 ▸ 键盘快捷键... | 窗口 | [键盘快捷键](keyboard-shortcuts.md) AI-KEYS-001 至 002 | `ai:menu/KBSC Menu Item` |
| 37 | 编辑 ▸ 我的设置 ▸ 导出设置... | 系统文件窗口 | [导出设置](export-settings.md) AI-EXPORTPREFS-001 至 005 | `ai:menu/#339` |
| 38 | 编辑 ▸ 我的设置 ▸ 导入设置... | 只到覆盖设置的警告，已取消 | [导入设置](import-settings.md) AI-IMPORTPREFS-001 至 002 | `ai:menu/#340` |
| 39 | 编辑 ▸ 首选项 ▸ 常规... | 首选项页内切换 | [首选项](preferences.md) AI-PREFS-001 | `ai:menu/preference` |
| 40 | 编辑 ▸ 首选项 ▸ 选择和锚点显示... | 首选项页内切换 | [首选项](preferences.md) AI-PREFS-002 | `ai:menu/selectPref` |
| 41 | 编辑 ▸ 首选项 ▸ 文字... | 首选项页内切换 | [首选项](preferences.md) AI-PREFS-003 | `ai:menu/keyboardPref` |
| 42 | 编辑 ▸ 首选项 ▸ 单位... | 首选项页内切换 | [首选项](preferences.md) AI-PREFS-004 | `ai:menu/unitundoPref` |
| 43 | 编辑 ▸ 首选项 ▸ 参考线和网格... | 页内切换。另测度量工具双击 | [首选项](preferences.md) AI-PREFS-005、[首选项 · 参考线和网格](preferences-guides-grid.md) AI-GRIDPREF-001 至 004、AI-GRIDPAGE-001 至 003 | `ai:menu/guidegridPref` |
| 44 | 编辑 ▸ 首选项 ▸ 智能参考线... | 首选项页内切换 | [首选项](preferences.md) AI-PREFS-006 | `ai:menu/snapPref` |
| 45 | 编辑 ▸ 首选项 ▸ 切片... | 首选项页内切换 | [首选项](preferences.md) AI-PREFS-007 | `ai:menu/slicePref` |
| 46 | 编辑 ▸ 首选项 ▸ 连字... | 首选项页内切换 | [首选项](preferences.md) AI-PREFS-008 | `ai:menu/hyphenPref` |
| 47 | 编辑 ▸ 首选项 ▸ 增效工具和暂存盘... | 首选项页内切换 | [首选项](preferences.md) AI-PREFS-009 | `ai:menu/pluginPref` |
| 48 | 编辑 ▸ 首选项 ▸ 用户界面... | 首选项页内切换 | [首选项](preferences.md) AI-PREFS-010 | `ai:menu/UIPref` |
| 49 | 编辑 ▸ 首选项 ▸ 性能... | 首选项页内切换 | [首选项](preferences.md) AI-PREFS-011 | `ai:menu/GPUPerformancePref` |
| 50 | 编辑 ▸ 首选项 ▸ 文件处理... | 首选项页内切换 | [首选项](preferences.md) AI-PREFS-012 | `ai:menu/FilePref` |
| 51 | 编辑 ▸ 首选项 ▸ 剪贴板处理... | 首选项页内切换 | [首选项](preferences.md) AI-PREFS-013 | `ai:menu/ClipboardPref` |
| 52 | 编辑 ▸ 首选项 ▸ 黑色外观... | 首选项页内切换 | [首选项](preferences.md) AI-PREFS-014 | `ai:menu/BlackPref` |
| 53 | 编辑 ▸ 首选项 ▸ 设备... | 首选项页内切换 | [首选项](preferences.md) AI-PREFS-016 | `ai:menu/DevicesPref` |
| 54 | 编辑 ▸ 首选项 ▸ 触摸工作区... | 首选项页内切换 | [首选项](preferences.md) AI-PREFS-015 | `ai:menu/TouchPref` |
| 55 | 对象 ▸ 变换 ▸ 移动... | 窗口 | [移动](move.md) AI-MOVE-001 至 002 | `ai:menu/transformmove` |
| 56 | 对象 ▸ 变换 ▸ 旋转... | 窗口 | [旋转](rotate.md) AI-ROTATE-001 至 002 | `ai:menu/transformrotate` |
| 57 | 对象 ▸ 变换 ▸ 镜像... | 窗口 | [镜像](reflect.md) AI-REFLECT-001 至 002 | `ai:menu/transformreflect` |
| 58 | 对象 ▸ 变换 ▸ 缩放... | 窗口 | [比例缩放](scale.md) AI-SCALE-001 至 002 | `ai:menu/transformscale` |
| 59 | 对象 ▸ 变换 ▸ 倾斜... | 窗口 | [倾斜](shear.md) AI-SHEAR-001 至 002 | `ai:menu/transformshear` |
| 60 | 对象 ▸ 变换 ▸ 分别变换... | 窗口 | [分别变换](transform-each.md) AI-EACH-001 至 002 | `ai:menu/Transform3` |
| 61 | 对象 ▸ 扩展... | 窗口 | [扩展](expand.md) AI-EXPAND-001 至 003 | `ai:menu/Expand3` |
| 62 | 对象 ▸ 栅格化... | 窗口 | [栅格化](rasterize-object.md) AI-OBJRASTER-001 至 002 | `ai:menu/Rasterize 8 menu item` |
| 63 | 对象 ▸ 创建渐变网格... | 窗口 | [创建渐变网格](create-gradient-mesh.md) AI-CREATEMESH-001 至 002 | `ai:menu/make mesh` |
| 64 | 对象 ▸ 创建对象马赛克... | 窗口 | [创建对象马赛克](create-object-mosaic.md) AI-MOSAIC-001 至 003 | `ai:menu/AI Object Mosaic Plug-in4` |
| 65 | 对象 ▸ 拼合透明度... | 窗口 | [拼合透明度](flatten-transparency.md) AI-OBJFLAT-001 至 002 | `ai:menu/Flatten Transparency` |
| 66 | 对象 ▸ 生成式 ▸ 生成矢量... | 未执行。生成式功能 | — | `ai:menu/GenAIConsolidatedGenerateVectors` |
| 67 | 对象 ▸ 切片 ▸ 划分切片... | 窗口 | [划分切片](divide-slice.md) AI-DIVIDESLICE-001 至 003、AI-DIVIDESLICE-005 | `ai:menu/AISlice Divide` |
| 68 | 对象 ▸ 切片 ▸ 切片选项... | 窗口 | [切片选项](slice-options.md) AI-SLICEOPTS-003 至 005 | `ai:menu/AISlice Slice Options` |
| 69 | 对象 ▸ 路径 ▸ 平均... | 窗口 | [平均](average.md) AI-AVERAGE-001 至 002 | `ai:menu/average` |
| 70 | 对象 ▸ 路径 ▸ 偏移路径... | 窗口 | [偏移路径](offset-path.md) AI-OBJOFFSET-001 至 002 | `ai:menu/OffsetPath v23` |
| 71 | 对象 ▸ 路径 ▸ 简化... | 浮动条，齿轮开进一步选项 | [简化浮动条](simplify.md) AI-SIMPLIFY-001 至 004、[简化](simplify-options.md) AI-SIMPLIFYOPT-001 至 004 | `ai:menu/simplify menu item` |
| 72 | 对象 ▸ 路径 ▸ 平滑... | 画布浮动条 | [平滑浮动条](smooth.md) AI-SMOOTHBAR-001 至 004 | `ai:menu/smooth menu item` |
| 73 | 对象 ▸ 路径 ▸ 分割为网格... | 窗口 | [分割为网格](split-into-grid.md) AI-SPLITGRID-001 至 002 | `ai:menu/Rows and Columns....` |
| 74 | 对象 ▸ 路径 ▸ 清理... | 窗口 | [清理](clean-up.md) AI-CLEANUP-001 至 002 | `ai:menu/cleanup menu item` |
| 75 | 对象 ▸ 图案 ▸ 拼贴边缘颜色... | 窗口 | [图案拼贴边缘颜色](tile-edge-color.md) AI-TILEEDGE-001 至 002 | `ai:menu/Adobe Pattern Tile Color` |
| 76 | 对象 ▸ 重复 ▸ 选项... | 窗口 | [重复图选项](repeat-options.md) AI-REPEAT-001 至 004 | `ai:menu/Repeat Art Options` |
| 77 | 对象 ▸ 路径上的对象 ▸ 附加... | 画布等待选路径。另一个浮层内容没看清 | [路径上的对象 · 附加](objects-on-path-attach.md) AI-ATTACHPATH-001 至 004 | `ai:menu/Attach Objects on Path` |
| 78 | 对象 ▸ 路径上的对象 ▸ 选项... | 窗口 | [路径上的对象工具选项](objects-on-path.md) AI-OBJPATH-001 至 002 | `ai:menu/Options Objects on Path` |
| 79 | 对象 ▸ 混合 ▸ 混合选项... | 窗口 | [混合选项](blend-options-menu.md) AI-MENUBLEND-001 至 002 | `ai:menu/Path Blend Options` |
| 80 | 对象 ▸ 封套扭曲 ▸ 用变形建立... | 窗口 | [变形选项](make-with-warp.md) AI-ENVWARP-001 至 002 | `ai:menu/Make Warp` |
| 81 | 对象 ▸ 封套扭曲 ▸ 用网格建立... | 窗口 | [封套网格](make-with-mesh.md) AI-ENVMESH-001 至 002 | `ai:menu/Create Envelope Grid` |
| 82 | 对象 ▸ 封套扭曲 ▸ 封套选项... | 窗口 | [封套选项](envelope-options.md) AI-ENVOPT-001 至 002 | `ai:menu/Envelope Options` |
| 83 | 对象 ▸ 实时上色 ▸ 间隙选项... | 窗口 | [间隙选项](gap-options.md) AI-PAINTGAP-001 至 002 | `ai:menu/Planet X Options` |
| 84 | 对象 ▸ 文本绕排 ▸ 文本绕排选项... | 窗口 | [文本绕排选项](text-wrap-options.md) AI-WRAPTEXT-001 至 002 | `ai:menu/Text Wrap Options...` |
| 85 | 对象 ▸ 图表 ▸ 类型... | 窗口 | [图表类型](graph-type-menu.md) AI-MENUGRAPH-001 至 002 | `ai:menu/setGraphStyle` |
| 86 | 对象 ▸ 图表 ▸ 数据... | 非模态数据表，见第 7 条 | [图表数据](graph-data.md) AI-GRAPHDATA-002 至 008 | `ai:menu/editGraphData` |
| 87 | 对象 ▸ 图表 ▸ 设计... | 设计及重命名 | [图表设计](graph-design.md) AI-GRAPHDESIGN-001 至 007、[图表设计 · 重命名](graph-rename-design.md) AI-GRAPHRENAME-001 至 002 | `ai:menu/graphDesigns` |
| 88 | 对象 ▸ 图表 ▸ 柱形图... | 窗口 | [图表列](graph-column.md) AI-GRAPHCOLUMN-001 至 003 | `ai:menu/setBarDesign` |
| 89 | 对象 ▸ 图表 ▸ 标记... | 窗口 | [图表标记](graph-marker.md) AI-GRAPHMARKER-001 至 003 | `ai:menu/setIconDesign` |
| 90 | 文字 ▸ Adobe Fonts 提供更多字体与功能... | 未执行。在线字体服务 | — | `ai:menu/Browse Typekit Fonts Menu IllustratorUI` |
| 91 | 文字 ▸ 大小 ▸ 其它... | 浮出字符面板，未见单独窗口 | [文字大小的其它入口](type-other-size.md) AI-OTHERSIZE-001 至 002 | `ai:menu/#1936292367` |
| 92 | 文字 ▸ 区域文字选项... | 窗口 | [区域文字选项](area-type-options.md) AI-AREATYPE-001 至 003 | `ai:menu/area-type-options` |
| 93 | 文字 ▸ 路径文字 ▸ 路径文字选项... | 窗口 | [路径文字选项](type-on-a-path-options.md) AI-PATHTYPE-001 至 003 | `ai:menu/typeOnPathOptions` |
| 94 | 文字 ▸ 复合字体... | 窗口 | [复合字体](composite-fonts.md) AI-COMPFONT-001 至 006 | `ai:menu/#-2147483634` |
| 95 | 文字 ▸ 避头尾法则设置... | 窗口 | [避头尾法则设置](kinsoku-settings.md) AI-KINSOKU-001 至 002 | `ai:menu/#-2147482999` |
| 96 | 文字 ▸ 标点挤压设置... | 窗口 | [标点挤压设置](mojikumi-settings.md) AI-MOJIKUMI-001 至 005 | `ai:menu/#-2147483627` |
| 97 | 文字 ▸ 解决缺失字体... | 未执行。缺失字体场景和在线字体流程未验证 | — | `ai:menu/Adobe IllustratorUI Resolve Missing Font` |
| 98 | 文字 ▸ 查找/替换字体... | 窗口 | [查找/替换字体](find-replace-font.md) AI-FINDFONT-001 至 005 | `ai:menu/Adobe Illustrator Find Font Menu Item` |
| 99 | 文字 ▸ 智能标点... | 窗口 | [智能标点](smart-punctuation.md) AI-SMARTPUNCT-001 至 002 | `ai:menu/Adobe Illustrator Smart Punctuation Menu Item` |
| 100 | 选择 ▸ 存储所选对象... | 窗口 | [存储所选对象](save-selection.md) AI-SAVESELECT-001 至 002 | `ai:menu/Selection Hat 10` |
| 101 | 选择 ▸ 编辑所选对象... | 窗口 | [编辑所选对象](edit-selection.md) AI-EDITSELECT-001 至 003 | `ai:menu/Selection Hat 11` |
| 102 | 视图 ▸ 校样设置 ▸ 自定... | 窗口 | [校样设置](custom-proof.md) AI-PROOF-001 至 002 | `ai:menu/proof-custom` |
| 103 | 视图 ▸ 透视网格 ▸ 定义网格... | 窗口 | [定义透视网格](define-grid.md) AI-DEFINEGRID-001 至 002 | `ai:menu/Define Perspective Grid` |
| 104 | 视图 ▸ 透视网格 ▸ 将网格存储为预设... | 窗口 | [将网格存储为预设](save-grid-as-preset.md) AI-SAVEGRID-001 至 002 | `ai:menu/Save Perspective Grid as Preset` |
| 105 | 视图 ▸ 新建视图... | 窗口 | [新建视图](new-view.md) AI-NEWVIEW-001 至 002 | `ai:menu/newview` |
| 106 | 视图 ▸ 编辑视图... | 窗口 | [编辑视图](edit-views.md) AI-EDITVIEWS-001 至 002 | `ai:menu/editview` |
| 107 | 窗口 ▸ 查找有关 Exchange 的扩展功能... | 未执行。在线扩展服务 | — | `ai:menu/Browse Add-Ons Menu` |
| 108 | 窗口 ▸ 工作区 ▸ 新建工作区... | 窗口 | [新建工作区](new-workspace.md) AI-NEWWORK-001 至 002 | `ai:menu/Adobe New Workspace` |
| 109 | 窗口 ▸ 工作区 ▸ 管理工作区... | 窗口 | [管理工作区](manage-workspaces.md) AI-MANAGEWORK-001 至 002 | `ai:menu/Adobe Manage Workspace` |
| 110 | 窗口 ▸ 工具栏 ▸ 新建工具栏... | 窗口 | [新建工具栏](new-toolbar.md) AI-NEWTOOLBAR-001 至 002 | `ai:menu/New Tools Panel` |
| 111 | 窗口 ▸ 工具栏 ▸ 管理工具栏... | 窗口 | [管理工具栏](manage-toolbars.md) AI-MANAGETOOLBAR-001 至 002 | `ai:menu/Manage Tools Panel` |
| 112 | 窗口 ▸ 图形样式库 ▸ 其它库... | 系统文件窗口 | [其它图形样式库](other-graphic-styles.md) AI-STYLELIB-001 至 006 | `ai:menu/Adobe Art Style Plugin Other libraries menu item` |
| 113 | 窗口 ▸ 画笔库 ▸ 其它库... | 系统文件窗口 | [其它画笔库](other-brush-library.md) AI-BRUSHLIB-001 至 006 | `ai:menu/AdobeBrushMgrUI Other libraries menu item` |
| 114 | 窗口 ▸ 符号库 ▸ 其它库... | 系统文件窗口 | [其它符号库](other-symbol-library.md) AI-SYMBOLLIB-001 至 006 | `ai:menu/Adobe Symbol Palette Plugin Other libraries menu item` |
| 115 | 窗口 ▸ 色板库 ▸ 其它库... | 系统文件窗口 | [其它色板库](other-swatch-library.md) AI-SWATCHLIB-001 至 006 | `ai:menu/AdobeSwatch_ Other libraries menu item` |
| 116 | 帮助 ▸ Illustrator 帮助... | 未执行。帮助服务 | — | `ai:menu/helpcontent` |
| 117 | 帮助 ▸ 教程... | 未执行。教程 | — | `ai:menu/#204` |
| 118 | 帮助 ▸ 新增功能... | 未执行。新增功能 | — | `ai:menu/whatsNewContent` |
| 119 | 帮助 ▸ 提交错误/功能请求... | 未执行。反馈服务 | — | `ai:menu/wishform` |
| 120 | 帮助 ▸ 系统信息... | 未执行。系统信息含本机数据 | — | `ai:menu/systemInfo` |
| 121 | 帮助 ▸ 关于 Illustrator... | 未执行。未采集关于和授权信息 | — | `ai:menu/about` |
| 122 | 帮助 ▸ 系统兼容性报告... | 未执行。未采集本机兼容性报告 | — | `ai:menu/#414` |
| 123 | 帮助 ▸ 管理我的帐户... | 未执行。账户管理 | — | `ai:menu/#-2147483644` |
| 124 | 帮助 ▸ 登录... | 未执行。登录 | — | `ai:menu/#-2147483643` |
| 125 | 帮助 ▸ 更新... | 未执行。更新 | — | `ai:menu/Updates...` |

## 面板菜单

取各面板首次记录的菜单文字。灰显列描述该次打开时的状态。有些命令需要先选一行、一个图稿对象或一个缩览图才可用。面板内的命令没有独立清单 ID，表中使用所在面板 ID。未覆盖仅在其他选择状态才出现的命令。

| 面板 | 命令 | 初见灰显 | 状态 | 对应实测 | 清单 ID |
|---|---|---|---|---|---|
| [动作](actions.md) | 新建动作... | 否 | 实测 | [新建动作](new-action.md) AI-NEWACTION-001 至 002 | `ai:panel/Adobe Action Palette` |
| [动作](actions.md) | 新建动作集... | 否 | 实测 | [新建动作集](new-action-set.md) AI-NEWACTIONSET-001 至 002 | `ai:panel/Adobe Action Palette` |
| [动作](actions.md) | 再次记录... | 是 | 未执行。未改动作集或启动录制 | — | `ai:panel/Adobe Action Palette` |
| [动作](actions.md) | 插入菜单项... | 是 | 实测，选内置动作后打开并取消 | [插入菜单项](insert-menu-item.md) AI-INSERTMENUITEM-001 至 002 | `ai:panel/Adobe Action Palette` |
| [动作](actions.md) | 插入停止... | 是 | 实测，选内置动作后打开并取消 | [记录停止](insert-stop.md) AI-INSERTSTOP-001 至 002 | `ai:panel/Adobe Action Palette` |
| [动作](actions.md) | 选择对象... | 是 | 实测，选内置动作后打开并取消 | [设置选择对象](action-select-object.md) AI-ACTIONSELECT-001 至 002 | `ai:panel/Adobe Action Palette` |
| [动作](actions.md) | 动作选项... | 是 | 实测，选内置动作后打开并取消 | [动作选项](action-options.md) AI-ACTIONOPTIONS-001 至 002 | `ai:panel/Adobe Action Palette` |
| [动作](actions.md) | 回放选项... | 否 | 实测 | [回放选项](playback-options.md) AI-PLAYBACKOPT-001 至 002 | `ai:panel/Adobe Action Palette` |
| [动作](actions.md) | 载入动作... | 否 | 实测 | [载入动作](load-actions.md) AI-LOADACTIONS-001 至 005 | `ai:panel/Adobe Action Palette` |
| [动作](actions.md) | 替换动作... | 否 | 未执行。未改动作集或启动录制 | — | `ai:panel/Adobe Action Palette` |
| [动作](actions.md) | 存储动作... | 是 | 实测，选内置动作集后打开并取消 | [存储动作](save-actions.md) AI-SAVEACTIONS-001 至 005 | `ai:panel/Adobe Action Palette` |
| [动作](actions.md) | 批处理... | 否 | 实测 | [批处理](batch.md) AI-BATCH-001 至 002 | `ai:panel/Adobe Action Palette` |
| [画板](artboards.md) | 画板选项... | 是 | 实测 | [画板选项](artboard-panel-options.md) AI-ABPANELOPT-001 至 002 | `ai:panel/Adobe Artboard Palette` |
| [画板](artboards.md) | 重新排列... | 是 | 实测 | [重新排列](artboards-rearrange.md) AI-ABREARRANGE-001 至 002 | `ai:panel/Adobe Artboard Palette` |
| [资源导出](asset-export.md) | 格式设置... | 否 | 实测 | [格式设置](format-settings.md) AI-ASSETFMT-001 至 007 | `ai:panel/Adobe SmartExport Panel Menu Item` |
| [画笔](brushes.md) | 新建画笔... | 否 | 实测，含五种画笔 | [新建画笔](new-brush.md) AI-NEWBRUSH-001 至 002、[艺术画笔选项](art-brush-options.md) AI-ARTBRUSH-001 至 003、[毛刷画笔选项](bristle-brush-options.md) AI-BRISTLE-001 至 003、[书法画笔选项](calligraphic-brush-options.md) AI-CALLIGRAPHIC-001 至 003、[图案画笔选项](pattern-brush-options.md) AI-PATTERNBRUSH-001 至 003、[散点画笔选项](scatter-brush-options.md) AI-SCATTER-001 至 003 | `ai:panel/Adobe BrushManager Menu Item` |
| [画笔](brushes.md) | 所选对象的选项... | 是 | 实测 | [描边选项（书法画笔）](selected-brush-options.md) AI-BRUSHSTROKE-001 至 004 | `ai:panel/Adobe BrushManager Menu Item` |
| [画笔](brushes.md) | 画笔选项... | 是 | 实测 | [书法画笔选项](brush-options.md) AI-BRUSHOPTIONS-001 至 002 | `ai:panel/Adobe BrushManager Menu Item` |
| [画笔](brushes.md) | 存储画笔库... | 否 | 实测 | [存储画笔库](save-brush-library.md) AI-BRUSHSAVE-001 至 005 | `ai:panel/Adobe BrushManager Menu Item` |
| [字符样式](character-styles.md) | 新建字符样式... | 否 | 实测 | [新建字符样式](new-character-style.md) AI-NEWCHARSTYLE-001 至 008 | `ai:panel/Character Styles` |
| [字符样式](character-styles.md) | 字符样式选项... | 否 | 实测 | [字符样式选项](character-style-options.md) AI-CHAROPTIONS-001 至 008 | `ai:panel/Character Styles` |
| [字符样式](character-styles.md) | 载入字符样式... | 否 | 实测 | [载入字符样式](load-character-styles.md) AI-LOADCHAR-001 至 005 | `ai:panel/Character Styles` |
| [字符样式](character-styles.md) | 载入所有样式... | 否 | 实测 | [字符样式 · 载入所有样式](load-all-character-styles.md) AI-CHARLOADALL-001 至 005 | `ai:panel/Character Styles` |
| [字符](character.md) | 直排内横排设置... | 否 | 实测 | [直排内横排设置](tate-chu-yoko.md) AI-TATECHU-001 至 002 | `ai:panel/internal palettes posing as plug-in menus-character` |
| [字符](character.md) | 分行缩排设置... | 否 | 实测 | [分行缩排设置](warichu.md) AI-WARICHU-001 至 002 | `ai:panel/internal palettes posing as plug-in menus-character` |
| [颜色参考](color-guide.md) | 编辑颜色... | 否 | 实测 | [编辑颜色](edit-colors.md) AI-GUIDEEDIT-001 至 002 | `ai:panel/Adobe Harmony Palette` |
| [颜色参考](color-guide.md) | 颜色参考选项... | 否 | 实测 | [颜色参考选项](color-guide-options.md) AI-GUIDEOPT-001 至 002 | `ai:panel/Adobe Harmony Palette` |
| [颜色](color.md) | 创建新色板... | 否 | 实测 | [新建色板](color-create-swatch.md) AI-COLORNEWSWATCH-001 至 002 | `ai:panel/Adobe Color Palette` |
| [CSS 属性（已弃用）](css-properties.md) | 导出所选 CSS... | 是 | 实测 | [导出所选 CSS](export-selected-css.md) AI-EXPORTCSSSEL-001 至 005 | `ai:panel/CSS Menu Item` |
| [CSS 属性（已弃用）](css-properties.md) | 全部导出... | 否 | 实测 | [CSS 属性 · 全部导出](export-all-css.md) AI-ALLCSS-001 至 005 | `ai:panel/CSS Menu Item` |
| [CSS 属性（已弃用）](css-properties.md) | 导出选项... | 否 | 实测 | [CSS 导出选项](css-export-options.md) AI-CSSOPT-001 至 002 | `ai:panel/CSS Menu Item` |
| [文档信息](document-info.md) | 存储... | 否 | 实测 | [文档信息 · 存储](save-document-info.md) AI-SAVEDOCINFO-001 至 005 | `ai:panel/DocInfo1` |
| [拼合器预览](flattener-preview.md) | 存储透明度拼合器预设... | 否 | 实测 | [存储透明度拼合器预设](save-flattener-preset.md) AI-FLATTENSAVE-001 至 002 | `ai:panel/Adobe Flattening Preview` |
| [图形样式](graphic-styles.md) | 新建图形样式... | 否 | 实测 | [图形样式选项](new-graphic-style.md) AI-NEWGRAPHIC-001 至 002 | `ai:panel/Adobe Style Palette` |
| [图形样式](graphic-styles.md) | 图形样式选项... | 是 | 实测 | [图形样式选项](graphic-style-options.md) AI-GSOPTIONS-001 至 002 | `ai:panel/Adobe Style Palette` |
| [图形样式](graphic-styles.md) | 存储图形样式库... | 否 | 实测 | [存储图形样式库](save-graphic-style-library.md) AI-STYLESAVE-001 至 005 | `ai:panel/Adobe Style Palette` |
| [图层](layers.md) | 新建图层... | 否 | 实测 | [图层选项](new-layer.md) AI-NEWLAYER-001 至 002 | `ai:panel/AdobeLayerPalette1` |
| [图层](layers.md) | 新建子图层... | 否 | 实测 | [图层选项](new-sublayer.md) AI-NEWSUBLAYER-001 至 002 | `ai:panel/AdobeLayerPalette1` |
| [图层](layers.md) | 当前层的选项... | 否 | 实测 | [图层选项](layer-options.md) AI-LAYEROPT-001 至 002 | `ai:panel/AdobeLayerPalette1` |
| [图层](layers.md) | 面板选项... | 否 | 实测 | [图层面板选项](layers-panel-options.md) AI-LAYERSPANEL-001 至 002 | `ai:panel/AdobeLayerPalette1` |
| [链接](links.md) | 从 CC 库重新链接... | 是 | 未执行。在线服务或外部应用 | — | `ai:panel/Adobe LinkPalette Menu Item` |
| [链接](links.md) | 重新链接... | 是 | 实测 | [重新链接](relink.md) AI-RELINK-001 至 005 | `ai:panel/Adobe LinkPalette Menu Item` |
| [链接](links.md) | 授权图像... | 是 | 未执行。在线服务或外部应用 | — | `ai:panel/Adobe LinkPalette Menu Item` |
| [链接](links.md) | 置入选项... | 是 | 实测 | [置入选项](placement-options.md) AI-PLACEMENT-001 至 002 | `ai:panel/Adobe LinkPalette Menu Item` |
| [链接](links.md) | 在 Bridge 中显示... | 是 | 未执行。在线服务或外部应用 | — | `ai:panel/Adobe LinkPalette Menu Item` |
| [链接](links.md) | 显示在资源管理器中... | 是 | 未执行。在线服务或外部应用 | — | `ai:panel/Adobe LinkPalette Menu Item` |
| [链接](links.md) | 链接文件信息... | 是 | 带 XMP 的本地 JPEG 可打开。去掉 XMP 后灰显 | [链接文件信息](link-file-info.md) AI-LINKFILEINFO-001 至 007 | `ai:panel/Adobe LinkPalette Menu Item` |
| [链接](links.md) | 面板选项... | 否 | 实测 | [链接面板选项](links-panel-options.md) AI-LINKSOPT-001 至 002 | `ai:panel/Adobe LinkPalette Menu Item` |
| [导航器](navigator.md) | 面板选项... | 否 | 实测 | [面板选项](navigator-panel-options.md) AI-NAVOPT-001 至 002 | `ai:panel/AdobeNavigator` |
| [段落样式](paragraph-styles.md) | 新建段落样式... | 否 | 实测 | [新建段落样式](new-paragraph-style.md) AI-NEWPARASTYLE-001 至 015 | `ai:panel/Adobe Paragraph Styles Palette` |
| [段落样式](paragraph-styles.md) | 段落样式选项... | 否 | 实测 | [段落样式选项](paragraph-style-options.md) AI-PARAOPTIONS-001 至 015 | `ai:panel/Adobe Paragraph Styles Palette` |
| [段落样式](paragraph-styles.md) | 载入段落样式... | 否 | 实测 | [载入段落样式](load-paragraph-styles.md) AI-LOADPARA-001 至 005 | `ai:panel/Adobe Paragraph Styles Palette` |
| [段落样式](paragraph-styles.md) | 载入所有样式... | 否 | 实测 | [段落样式 · 载入所有样式](load-all-paragraph-styles.md) AI-PARALOADALL-001 至 005 | `ai:panel/Adobe Paragraph Styles Palette` |
| [段落](paragraph.md) | 字距调整... | 否 | 实测 | [字距调整](justification.md) AI-JUSTIFY-001 至 002 | `ai:panel/internal palettes posing as plug-in menus-paragraph` |
| [段落](paragraph.md) | 连字... | 否 | 实测 | [连字](hyphenation.md) AI-HYPHEN-001 至 002 | `ai:panel/internal palettes posing as plug-in menus-paragraph` |
| [路径查找器](pathfinder.md) | 陷印... | 否 | 实测 | [路径查找器陷印](trap.md) AI-PATHTRAP-001 至 002 | `ai:panel/AdobePathfinderPalette1` |
| [路径查找器](pathfinder.md) | 路径查找器选项... | 否 | 实测 | [路径查找器选项](pathfinder-options.md) AI-PATHFINDEROPT-001 至 002 | `ai:panel/AdobePathfinderPalette1` |
| [图案选项](pattern-options.md) | 拼贴边缘颜色... | 否 | 实测 | [图案拼贴边缘颜色](pattern-edge-color.md) AI-PATTERNEDGE-001 至 002 | `ai:panel/Adobe Pattern Panel Toggle` |
| [SVG 交互](svg-interactivity.md) | JavaScript 文件... | 否 | 实测 | [JavaScript 文件](javascript-files.md) AI-SVGJS-001 至 002 | `ai:panel/Adobe SVG Interactivity Palette` |
| [色板](swatches.md) | 新建色板... | 否 | 实测 | [新建色板](new-swatch.md) AI-NEWSWATCH-001 至 002 | `ai:panel/Adobe Swatches Menu Item` |
| [色板](swatches.md) | 新建色板组... | 否 | 实测 | [新建色板组](new-swatch-group.md) AI-NEWSWATCHGROUP-001 至 002 | `ai:panel/Adobe Swatches Menu Item` |
| [色板](swatches.md) | 创建色板信息... (新建) | 是 | 实测 | [创建色板信息](swatch-info.md) AI-SWATCHINFO-001 至 002 | `ai:panel/Adobe Swatches Menu Item` |
| [色板](swatches.md) | 色板选项... | 是 | 实测 | [色板选项](swatch-options.md) AI-SWATCHOPTIONS-001 至 002 | `ai:panel/Adobe Swatches Menu Item` |
| [色板](swatches.md) | 专色... | 否 | 实测 | [专色选项](spot-colors.md) AI-SPOTOPT-001 至 002 | `ai:panel/Adobe Swatches Menu Item` |
| [色板](swatches.md) | 将色板库存储为 ASE... | 否 | 实测 | [将色板库存储为 ASE](save-swatch-library-ase.md) AI-SWATCHASE-001 至 005 | `ai:panel/Adobe Swatches Menu Item` |
| [色板](swatches.md) | 将色板库存储为 AI... | 否 | 实测 | [将色板库存储为 AI](save-swatch-library-ai.md) AI-SWATCHAI-001 至 005 | `ai:panel/Adobe Swatches Menu Item` |
| [符号](symbols.md) | 新建符号... | 是 | 实测 | [符号选项](new-symbol.md) AI-NEWSYMBOL-001 至 002 | `ai:panel/Adobe Symbol Palette` |
| [符号](symbols.md) | 符号选项... | 是 | 实测 | [符号选项](symbol-options.md) AI-SYMBOLOPTIONS-001 至 002 | `ai:panel/Adobe Symbol Palette` |
| [符号](symbols.md) | 存储符号库... | 否 | 实测 | [存储符号库](save-symbol-library.md) AI-SYMBOLSAVE-001 至 005 | `ai:panel/Adobe Symbol Palette` |
| [变量](variables.md) | 新建变量... | 否 | 实测 | [变量选项](new-variable.md) AI-NEWVARIABLE-001 至 002 | `ai:panel/Adobe Variables Palette Menu Item` |
| [变量](variables.md) | 变量选项... | 是 | 实测 | [变量选项](variable-options.md) AI-VARIABLEOPTIONS-001 至 002 | `ai:panel/Adobe Variables Palette Menu Item` |
| [变量](variables.md) | 载入变量库... | 否 | 实测 | [载入变量库](load-variable-library.md) AI-LOADVARS-001 至 005 | `ai:panel/Adobe Variables Palette Menu Item` |
| [变量](variables.md) | 存储变量库... | 是 | 实测 | [存储变量库](save-variable-library.md) AI-SAVEVARIABLES-001 至 005 | `ai:panel/Adobe Variables Palette Menu Item` |
| [变量](variables.md) | 重命名数据组... | 是 | 实测 | [重命名数据组](rename-dataset.md) AI-RENAMESET-001 至 002 | `ai:panel/Adobe Variables Palette Menu Item` |

## 其他入口

下列记录供按操作查找。没有额外计入前两表。

- [重新排列](rearrange-artboards.md) AI-REARRANGE-001 至 002。点对象 ▸ 画板 ▸ 重新排列画板。
- [画板选项](artboard-options.md) AI-DBL-084、AI-ARTBOARDFIELDS-001 至 010。在高级工具栏双击画板工具 (55.33, 366.67)。
- [拾色器](color-picker.md) AI-PICKER-001 至 005。在高级工具栏双击填色方块，距主窗口左上 (27.33, 450)。
- [脚本置入警告](place-unsupported.md) AI-PLACEWARNING-001 至 004。脚本向文档的 placedItems 集合添加对象，把 file 指向本地生成的 120 × 96 SVG，图中只有一个矩形。
- [矩形](rectangle-size.md) AI-RECTDRAW-001 至 006。在画板空白处单击。相对应用左上 (1212.67,686)。
- [圆角矩形](rounded-rectangle-size.md) AI-ROUNDDRAW-001 至 008。在画板空白处单击。相对应用左上 (1212.67,686)。
- [椭圆](ellipse-size.md) AI-ELLIPSEDRAW-001 至 006。在画板空白处单击。相对应用左上 (1212.67,686)。
- [多边形](polygon-size.md) AI-POLYDRAW-001 至 006。在画板空白处单击。相对应用左上 (1212.67,686)。
- [星形](star-size.md) AI-STARDRAW-001 至 008。在画板空白处单击。相对应用左上 (1212.67,686)。
- [光晕工具选项](flare-size.md) AI-FLAREDRAW-001 至 002。在画板空白处单击。相对应用左上 (1212.67,686)。
- [直线段工具选项](line-segment-size.md) AI-LINEDRAW-001 至 002。在画板空白处单击。相对应用左上 (1212.67,686)。
- [弧线段工具选项](arc-size.md) AI-ARCDRAW-001 至 002。在画板空白处单击。相对应用左上 (1212.67,686)。
- [螺旋线](spiral-size.md) AI-SPIRALDRAW-001 至 008。在画板空白处单击。相对应用左上 (1212.67,686)。
- [矩形网格工具选项](rectangular-grid-size.md) AI-RECTGRIDDRAW-001 至 002。在画板空白处单击。相对应用左上 (1212.67,686)。
- [极坐标网格工具选项](polar-grid-size.md) AI-POLARGRIDDRAW-001 至 002。在画板空白处单击。相对应用左上 (1212.67,686)。
- [图表](graph-size.md) AI-GRAPHDRAW-001 至 014。在画板空白处单击。相对应用左上 (1212.67,686)。
- [动作集选项](action-set-options.md) AI-ACTIONSETOPTIONS-001 至 002。选中动作集后替代动作选项。
