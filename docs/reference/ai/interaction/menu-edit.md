# 编辑菜单（Edit）

Illustrator 2026 30.1.0（136R） · Windows 11 专业版 26200 x64 · 简体中文 · 3840 × 2160，150% · 2026-12-27

9 条实测，涉及 6 / 6 个菜单节点。已展开清单内本分支的全部菜单层级。本页记录展开和各行状态，未逐项执行菜单命令。

未选时，编辑颜色仍可展开，使用预设值重新着色仍可再展开。双选让剪切、复制、清除可用。未改首选项。

## 实测条件

本地未保存的 1200 × 720 pt RGB 文档，画布 47.06%。测试层上有矩形、嵌套组和锁定或隐藏的路径。两矩形分别为红色 160 × 100 pt 和蓝色 100 × 140 pt，均无描边。

坐标和尺寸均为系统缩放 100% 的 px，由实测物理像素除以 1.5，保留至多两位小数。矩形为左、上、宽、高。各行矩形相对弹出菜单左上角。菜单起点和顶级点击坐标相对最大化主窗口左上角。画布缩放不影响界面读数。

- 系统菜单字体 Microsoft YaHei UI，Windows 在 144 dpi 下返回高度 18 物理 px，折合 12 px，字重 400。底色 #F9F9F9，主字 #000000，灰字 #9F9F9F，分隔线 #D7D7D7，外边 #E5E5E5。
- 每个窗口按弹出时的宽高记录。没有面板式拉宽或折叠把手。指针移到父行右边缘内 12 px，等待子菜单，再按 Esc 逐层退回。
- 中文来自本机界面。英文为对照译名，未切换语言实测。括号内字母是菜单访问键。表中的快捷键只读自实机菜单，未在本轮按键。† 表示这台电脑上被别的程序占用，没有真按过。
- [同名 JSON](menu-edit.json) 按截图保存每行可见内容范围、控件矩形及状态。清单仅用于关联 ID。子菜单名、分隔线和动态库项目没有独立 ID，展开入口下的命令按行列出。

## 复测

| 编号 | 起始状态 | 操作 | 结果 | 本机截图 |
|---|---|---|---|---|
| AI-MENUEDIT-001 | 未选图稿 | 单击菜单栏 编辑 (164.67, 16.67) | 外框 307.33 × 676.67。共 26 行，灰显 7 行。 | menu-edit.png |
| AI-MENUEDIT-002 | 未选图稿，编辑 已打开 | 在父菜单内移到 拼写检查 (293.33, 331.33)，悬停约 0.56 秒后检查 | 外框 210.67 × 50.67。共 2 行，灰显 0 行。 | menu-edit-01.png |
| AI-MENUEDIT-003 | 未选图稿，编辑 已打开 | 在父菜单内移到 编辑颜色 (293.33, 385.33)，悬停约 0.56 秒后检查 | 外框 197.33 × 322。共 13 行，灰显 12 行。 | menu-edit-02.png |
| AI-MENUEDIT-004 | 未选图稿，编辑 ▸ 编辑颜色 已打开 | 在父菜单内移到 使用预设值重新着色 (183.33, 36.67)，悬停约 0.56 秒后检查 | 外框 137.33 × 120.67。共 5 行，灰显 5 行。 | menu-edit-02-01.png |
| AI-MENUEDIT-005 | 未选图稿，编辑 已打开 | 在父菜单内移到 我的设置 (293.33, 632)，悬停约 0.56 秒后检查 | 外框 145.33 × 50.67。共 2 行，灰显 0 行。 | menu-edit-03.png |
| AI-MENUEDIT-006 | 未选图稿，编辑 已打开 | 在父菜单内移到 首选项 (293.33, 662.67)，悬停约 0.56 秒后检查 | 外框 245.33 × 377.33。共 16 行，灰显 0 行。 | menu-edit-04.png |
| AI-MENUEDIT-007 | 已选两个矩形 | 单击菜单栏 编辑 (164.67, 16.67) | 外框 307.33 × 676.67。共 26 行，灰显 4 行。变化为剪切 可用、复制 可用、清除 可用。 | menu-edit-ab.png |
| AI-MENUEDIT-008 | 已选两个矩形，编辑 已打开 | 在父菜单内移到 编辑颜色 (293.33, 385.33)，悬停约 0.56 秒后检查 | 外框 197.33 × 322。共 13 行，灰显 1 行。变化为重新着色图稿... 可用、生成式重新着色 可用、前后混合 可用、反相颜色 可用、叠印黑色... 可用、垂直混合 可用、水平混合 可用、调整色彩平衡... 可用、调整饱和度... 可用、转换为 RGB 可用、转换为灰度 可用。 | menu-edit-02-ab.png |
| AI-MENUEDIT-009 | 已选两个矩形，编辑 ▸ 编辑颜色 已打开 | 在父菜单内移到 使用预设值重新着色 (183.33, 36.67)，悬停约 0.56 秒后检查 | 外框 137.33 × 120.67。共 5 行，灰显 0 行。变化为颜色库... 可用、单色 可用、双色 可用、三色 可用、颜色协调 可用。 | menu-edit-02-01-ab.png |

## 编辑 · 未选图稿

对应 AI-MENUEDIT-001。弹出起点 (139.33, 26.67)，外框 307.33 × 676.67。

| 中文 | 英文对照 | 左、上、宽、高 | 状态 | 快捷键提示 | 清单 ID |
|---|---|---|---|---|---|
| 还原 (U) | Undo | 2, 2, 303.33, 23.33 | 可用 | Ctrl+Z | `ai:menu/undo` |
| 重做 (R) | Redo | 2, 25.33, 303.33, 23.33 | 灰显 | Shift+Ctrl+Z | `ai:menu/redo` |
| 分隔线 | — | 2, 48.67, 303.33, 7.33 | — | — | — |
| 剪切 (T) | Cut | 2, 56, 303.33, 23.33 | 灰显 | Ctrl+X | `ai:menu/cut` |
| 复制 (C) | Copy | 2, 79.33, 303.33, 23.33 | 灰显 | Ctrl+C | `ai:menu/copy` |
| 粘贴 (P) | Paste | 2, 102.67, 303.33, 23.33 | 可用 | Ctrl+V | `ai:menu/paste` |
| 贴在前面 (F) | Paste in Front | 2, 126, 303.33, 23.33 | 可用 | Ctrl+F | `ai:menu/pasteFront` |
| 贴在后面 (B) | Paste in Back | 2, 149.33, 303.33, 23.33 | 可用 | Ctrl+B | `ai:menu/pasteBack` |
| 就地粘贴 (S) | Paste in Place | 2, 172.67, 303.33, 23.33 | 可用 | Shift+Ctrl+V | `ai:menu/pasteInPlace` |
| 在所有画板上粘贴 (S) | Paste on All Artboards | 2, 196, 303.33, 23.33 | 可用 | Alt+Shift+Ctrl+V | `ai:menu/pasteInAllArtboard` |
| 粘贴时不包含格式 (F) | Paste without Formatting | 2, 219.33, 303.33, 23.33 | 灰显 | Alt+Ctrl+V | `ai:menu/pasteWithoutFormatting` |
| 清除 (L) | Clear | 2, 242.67, 303.33, 23.33 | 灰显 | — | `ai:menu/clear` |
| 分隔线 | — | 2, 266, 303.33, 7.33 | — | — | — |
| 查找和替换... (E) | Find and Replace... | 2, 273.33, 303.33, 23.33 | 可用 | — | `ai:menu/Find and Replace` |
| 查找下一个 (X) | Find Next | 2, 296.67, 303.33, 23.33 | 灰显 | — | `ai:menu/Find Next` |
| 拼写检查 | Spelling | 2, 320, 303.33, 23.33 | 可用、子菜单 | — | — |
| 编辑自定词典... (D) | Edit Custom Dictionary... | 2, 343.33, 303.33, 23.33 | 可用 | — | `ai:menu/Edit Custom Dictionary...` |
| 分隔线 | — | 2, 366.67, 303.33, 7.33 | — | — | — |
| 编辑颜色 | Edit Colors | 2, 374, 303.33, 23.33 | 可用、子菜单 | — | — |
| 分隔线 | — | 2, 397.33, 303.33, 7.33 | — | — | — |
| 编辑原稿 (O) | Edit Original | 2, 404.67, 303.33, 23.33 | 灰显 | — | `ai:menu/EditOriginal Menu Item` |
| 分隔线 | — | 2, 428, 303.33, 7.33 | — | — | — |
| 透明度拼合器预设... (J) | Transparency Flattener Presets... | 2, 435.33, 303.33, 23.33 | 可用 | — | `ai:menu/Transparency Presets` |
| 打印预设... (Q) | Print Presets... | 2, 458.67, 303.33, 23.33 | 可用 | — | `ai:menu/Print Presets` |
| Adobe PDF 预设... (M) | Adobe PDF Presets... | 2, 482, 303.33, 23.33 | 可用 | — | `ai:menu/PDF Presets` |
| 透视网格预设... (G) | Perspective Grid Presets... | 2, 505.33, 303.33, 23.33 | 可用 | — | `ai:menu/PerspectiveGridPresets` |
| 分隔线 | — | 2, 528.67, 303.33, 7.33 | — | — | — |
| 颜色设置... (G) | Color Settings... | 2, 536, 303.33, 23.33 | 可用 | Shift+Ctrl+K | `ai:menu/color` |
| 指定配置文件... (A) | Assign Profile... | 2, 559.33, 303.33, 23.33 | 可用 | — | `ai:menu/assignprofile` |
| 分隔线 | — | 2, 582.67, 303.33, 7.33 | — | — | — |
| 键盘快捷键... (K) | Keyboard Shortcuts... | 2, 590, 303.33, 23.33 | 可用 | Alt+Shift+Ctrl+K | `ai:menu/KBSC Menu Item` |
| 分隔线 | — | 2, 613.33, 303.33, 7.33 | — | — | — |
| 我的设置 | My Settings | 2, 620.67, 303.33, 23.33 | 可用、子菜单 | — | — |
| 分隔线 | — | 2, 644, 303.33, 7.33 | — | — | — |
| 首选项 (N) | Preferences | 2, 651.33, 303.33, 23.33 | 可用、子菜单 | — | — |

## 编辑 ▸ 拼写检查 · 未选图稿

对应 AI-MENUEDIT-002。弹出起点 (442.67, 344.67)，外框 210.67 × 50.67。

| 中文 | 英文对照 | 左、上、宽、高 | 状态 | 快捷键提示 | 清单 ID |
|---|---|---|---|---|---|
| 自动拼写检查 (U) | Auto Spell Check | 2, 2, 206.67, 23.33 | 可用 | — | `ai:menu/Auto Spell Check` |
| 拼写检查... (H) | Check Spelling... | 2, 25.33, 206.67, 23.33 | 可用 | Ctrl+I | `ai:menu/Check Spelling` |

## 编辑 ▸ 编辑颜色 · 未选图稿

对应 AI-MENUEDIT-003。弹出起点 (442.67, 398.67)，外框 197.33 × 322。

| 中文 | 英文对照 | 左、上、宽、高 | 状态 | 快捷键提示 | 清单 ID |
|---|---|---|---|---|---|
| 重新着色图稿... | Recolor Artwork... | 2, 2, 193.33, 23.33 | 灰显 | — | `ai:menu/Recolor Art Dialog` |
| 使用预设值重新着色 | Recolor with Preset | 2, 25.33, 193.33, 23.33 | 可用、子菜单 | — | — |
| 分隔线 | — | 2, 48.67, 193.33, 7.33 | — | — | — |
| 生成式重新着色 | Generative Recolor | 2, 56, 193.33, 23.33 | 灰显 | — | `ai:menu/Generative Recolor Art Dialog` |
| 分隔线 | — | 2, 79.33, 193.33, 7.33 | — | — | — |
| 前后混合 (F) | Blend Front to Back | 2, 86.67, 193.33, 23.33 | 灰显 | — | `ai:menu/Colors3` |
| 反相颜色 (I) | Invert Colors | 2, 110, 193.33, 23.33 | 灰显 | — | `ai:menu/Colors6` |
| 叠印黑色... (O) | Overprint Black... | 2, 133.33, 193.33, 23.33 | 灰显 | — | `ai:menu/Overprint2` |
| 垂直混合 (V) | Blend Vertically | 2, 156.67, 193.33, 23.33 | 灰显 | — | `ai:menu/Colors5` |
| 水平混合 (H) | Blend Horizontally | 2, 180, 193.33, 23.33 | 灰显 | — | `ai:menu/Colors4` |
| 调整色彩平衡... (A) | Adjust Color Balance... | 2, 203.33, 193.33, 23.33 | 灰显 | — | `ai:menu/Adjust3` |
| 调整饱和度... (S) | Saturate... | 2, 226.67, 193.33, 23.33 | 灰显 | — | `ai:menu/Saturate3` |
| 转换为 CMYK (C) | Convert to CMYK | 2, 250, 193.33, 23.33 | 灰显 | — | `ai:menu/Colors8` |
| 转换为 RGB (R) | Convert to RGB | 2, 273.33, 193.33, 23.33 | 灰显 | — | `ai:menu/Colors9` |
| 转换为灰度 (G) | Convert to Grayscale | 2, 296.67, 193.33, 23.33 | 灰显 | — | `ai:menu/Colors7` |

## 编辑 ▸ 编辑颜色 ▸ 使用预设值重新着色 · 未选图稿

对应 AI-MENUEDIT-004。弹出起点 (636, 422)，外框 137.33 × 120.67。

| 中文 | 英文对照 | 左、上、宽、高 | 状态 | 快捷键提示 | 清单 ID |
|---|---|---|---|---|---|
| 颜色库... | Color Library... | 2, 2, 133.33, 23.33 | 灰显 | — | `ai:menu/#-2147483229` |
| 单色 | 1 Color | 2, 25.33, 133.33, 23.33 | 灰显 | — | `ai:menu/#-2147483228` |
| 双色 | 2 Colors | 2, 48.67, 133.33, 23.33 | 灰显 | — | `ai:menu/#-2147483227` |
| 三色 | 3 Colors | 2, 72, 133.33, 23.33 | 灰显 | — | `ai:menu/#-2147483226` |
| 颜色协调 | Color Harmony | 2, 95.33, 133.33, 23.33 | 灰显 | — | `ai:menu/#-2147483225` |

## 编辑 ▸ 我的设置 · 未选图稿

对应 AI-MENUEDIT-005。弹出起点 (442.67, 645.33)，外框 145.33 × 50.67。

| 中文 | 英文对照 | 左、上、宽、高 | 状态 | 快捷键提示 | 清单 ID |
|---|---|---|---|---|---|
| 导出设置... | Export Settings... | 2, 2, 141.33, 23.33 | 可用 | — | `ai:menu/#339` |
| 导入设置... | Import Settings... | 2, 25.33, 141.33, 23.33 | 可用 | — | `ai:menu/#340` |

## 编辑 ▸ 首选项 · 未选图稿

对应 AI-MENUEDIT-006。弹出起点 (442.67, 676)，外框 245.33 × 377.33。

| 中文 | 英文对照 | 左、上、宽、高 | 状态 | 快捷键提示 | 清单 ID |
|---|---|---|---|---|---|
| 常规... (G) | General... | 2, 2, 241.33, 23.33 | 可用 | Ctrl+K | `ai:menu/preference` |
| 选择和锚点显示... (A) | Selection & Anchor Display... | 2, 25.33, 241.33, 23.33 | 可用 | — | `ai:menu/selectPref` |
| 文字... (T) | Type... | 2, 48.67, 241.33, 23.33 | 可用 | — | `ai:menu/keyboardPref` |
| 单位... (U) | Units... | 2, 72, 241.33, 23.33 | 可用 | — | `ai:menu/unitundoPref` |
| 参考线和网格... (R) | Guides & Grid... | 2, 95.33, 241.33, 23.33 | 可用 | — | `ai:menu/guidegridPref` |
| 智能参考线... (S) | Smart Guides... | 2, 118.67, 241.33, 23.33 | 可用 | — | `ai:menu/snapPref` |
| 切片... (S) | Slices... | 2, 142, 241.33, 23.33 | 可用 | — | `ai:menu/slicePref` |
| 连字... | Hyphenation... | 2, 165.33, 241.33, 23.33 | 可用 | — | `ai:menu/hyphenPref` |
| 增效工具和暂存盘... (P) | Plug-ins & Scratch Disks... | 2, 188.67, 241.33, 23.33 | 可用 | — | `ai:menu/pluginPref` |
| 用户界面... (I) | User Interface... | 2, 212, 241.33, 23.33 | 可用 | — | `ai:menu/UIPref` |
| 性能... (P) | Performance... | 2, 235.33, 241.33, 23.33 | 可用 | — | `ai:menu/GPUPerformancePref` |
| 文件处理... (F) | File Handling... | 2, 258.67, 241.33, 23.33 | 可用 | — | `ai:menu/FilePref` |
| 剪贴板处理... (C) | Clipboard Handling... | 2, 282, 241.33, 23.33 | 可用 | — | `ai:menu/ClipboardPref` |
| 黑色外观... (B) | Appearance of Black... | 2, 305.33, 241.33, 23.33 | 可用 | — | `ai:menu/BlackPref` |
| 设备... (D) | Devices... | 2, 328.67, 241.33, 23.33 | 可用 | — | `ai:menu/DevicesPref` |
| 触摸工作区... (W) | Touch Workspace... | 2, 352, 241.33, 23.33 | 可用 | — | `ai:menu/TouchPref` |

## 编辑 · 已选两个矩形

对应 AI-MENUEDIT-007。弹出起点 (139.33, 26.67)，外框 307.33 × 676.67。

| 中文 | 英文对照 | 左、上、宽、高 | 状态 | 快捷键提示 | 清单 ID |
|---|---|---|---|---|---|
| 还原 (U) | Undo | 2, 2, 303.33, 23.33 | 可用 | Ctrl+Z | `ai:menu/undo` |
| 重做 (R) | Redo | 2, 25.33, 303.33, 23.33 | 灰显 | Shift+Ctrl+Z | `ai:menu/redo` |
| 分隔线 | — | 2, 48.67, 303.33, 7.33 | — | — | — |
| 剪切 (T) | Cut | 2, 56, 303.33, 23.33 | 可用 | Ctrl+X | `ai:menu/cut` |
| 复制 (C) | Copy | 2, 79.33, 303.33, 23.33 | 可用 | Ctrl+C | `ai:menu/copy` |
| 粘贴 (P) | Paste | 2, 102.67, 303.33, 23.33 | 可用 | Ctrl+V | `ai:menu/paste` |
| 贴在前面 (F) | Paste in Front | 2, 126, 303.33, 23.33 | 可用 | Ctrl+F | `ai:menu/pasteFront` |
| 贴在后面 (B) | Paste in Back | 2, 149.33, 303.33, 23.33 | 可用 | Ctrl+B | `ai:menu/pasteBack` |
| 就地粘贴 (S) | Paste in Place | 2, 172.67, 303.33, 23.33 | 可用 | Shift+Ctrl+V | `ai:menu/pasteInPlace` |
| 在所有画板上粘贴 (S) | Paste on All Artboards | 2, 196, 303.33, 23.33 | 可用 | Alt+Shift+Ctrl+V | `ai:menu/pasteInAllArtboard` |
| 粘贴时不包含格式 (F) | Paste without Formatting | 2, 219.33, 303.33, 23.33 | 灰显 | Alt+Ctrl+V | `ai:menu/pasteWithoutFormatting` |
| 清除 (L) | Clear | 2, 242.67, 303.33, 23.33 | 可用 | — | `ai:menu/clear` |
| 分隔线 | — | 2, 266, 303.33, 7.33 | — | — | — |
| 查找和替换... (E) | Find and Replace... | 2, 273.33, 303.33, 23.33 | 可用 | — | `ai:menu/Find and Replace` |
| 查找下一个 (X) | Find Next | 2, 296.67, 303.33, 23.33 | 灰显 | — | `ai:menu/Find Next` |
| 拼写检查 | Spelling | 2, 320, 303.33, 23.33 | 可用、子菜单 | — | — |
| 编辑自定词典... (D) | Edit Custom Dictionary... | 2, 343.33, 303.33, 23.33 | 可用 | — | `ai:menu/Edit Custom Dictionary...` |
| 分隔线 | — | 2, 366.67, 303.33, 7.33 | — | — | — |
| 编辑颜色 | Edit Colors | 2, 374, 303.33, 23.33 | 可用、子菜单 | — | — |
| 分隔线 | — | 2, 397.33, 303.33, 7.33 | — | — | — |
| 编辑原稿 (O) | Edit Original | 2, 404.67, 303.33, 23.33 | 灰显 | — | `ai:menu/EditOriginal Menu Item` |
| 分隔线 | — | 2, 428, 303.33, 7.33 | — | — | — |
| 透明度拼合器预设... (J) | Transparency Flattener Presets... | 2, 435.33, 303.33, 23.33 | 可用 | — | `ai:menu/Transparency Presets` |
| 打印预设... (Q) | Print Presets... | 2, 458.67, 303.33, 23.33 | 可用 | — | `ai:menu/Print Presets` |
| Adobe PDF 预设... (M) | Adobe PDF Presets... | 2, 482, 303.33, 23.33 | 可用 | — | `ai:menu/PDF Presets` |
| 透视网格预设... (G) | Perspective Grid Presets... | 2, 505.33, 303.33, 23.33 | 可用 | — | `ai:menu/PerspectiveGridPresets` |
| 分隔线 | — | 2, 528.67, 303.33, 7.33 | — | — | — |
| 颜色设置... (G) | Color Settings... | 2, 536, 303.33, 23.33 | 可用 | Shift+Ctrl+K | `ai:menu/color` |
| 指定配置文件... (A) | Assign Profile... | 2, 559.33, 303.33, 23.33 | 可用 | — | `ai:menu/assignprofile` |
| 分隔线 | — | 2, 582.67, 303.33, 7.33 | — | — | — |
| 键盘快捷键... (K) | Keyboard Shortcuts... | 2, 590, 303.33, 23.33 | 可用 | Alt+Shift+Ctrl+K | `ai:menu/KBSC Menu Item` |
| 分隔线 | — | 2, 613.33, 303.33, 7.33 | — | — | — |
| 我的设置 | My Settings | 2, 620.67, 303.33, 23.33 | 可用、子菜单 | — | — |
| 分隔线 | — | 2, 644, 303.33, 7.33 | — | — | — |
| 首选项 (N) | Preferences | 2, 651.33, 303.33, 23.33 | 可用、子菜单 | — | — |

## 编辑 ▸ 编辑颜色 · 已选两个矩形

对应 AI-MENUEDIT-008。弹出起点 (442.67, 398.67)，外框 197.33 × 322。

| 中文 | 英文对照 | 左、上、宽、高 | 状态 | 快捷键提示 | 清单 ID |
|---|---|---|---|---|---|
| 重新着色图稿... | Recolor Artwork... | 2, 2, 193.33, 23.33 | 可用 | — | `ai:menu/Recolor Art Dialog` |
| 使用预设值重新着色 | Recolor with Preset | 2, 25.33, 193.33, 23.33 | 可用、子菜单 | — | — |
| 分隔线 | — | 2, 48.67, 193.33, 7.33 | — | — | — |
| 生成式重新着色 | Generative Recolor | 2, 56, 193.33, 23.33 | 可用 | — | `ai:menu/Generative Recolor Art Dialog` |
| 分隔线 | — | 2, 79.33, 193.33, 7.33 | — | — | — |
| 前后混合 (F) | Blend Front to Back | 2, 86.67, 193.33, 23.33 | 可用 | — | `ai:menu/Colors3` |
| 反相颜色 (I) | Invert Colors | 2, 110, 193.33, 23.33 | 可用 | — | `ai:menu/Colors6` |
| 叠印黑色... (O) | Overprint Black... | 2, 133.33, 193.33, 23.33 | 可用 | — | `ai:menu/Overprint2` |
| 垂直混合 (V) | Blend Vertically | 2, 156.67, 193.33, 23.33 | 可用 | — | `ai:menu/Colors5` |
| 水平混合 (H) | Blend Horizontally | 2, 180, 193.33, 23.33 | 可用 | — | `ai:menu/Colors4` |
| 调整色彩平衡... (A) | Adjust Color Balance... | 2, 203.33, 193.33, 23.33 | 可用 | — | `ai:menu/Adjust3` |
| 调整饱和度... (S) | Saturate... | 2, 226.67, 193.33, 23.33 | 可用 | — | `ai:menu/Saturate3` |
| 转换为 CMYK (C) | Convert to CMYK | 2, 250, 193.33, 23.33 | 灰显 | — | `ai:menu/Colors8` |
| 转换为 RGB (R) | Convert to RGB | 2, 273.33, 193.33, 23.33 | 可用 | — | `ai:menu/Colors9` |
| 转换为灰度 (G) | Convert to Grayscale | 2, 296.67, 193.33, 23.33 | 可用 | — | `ai:menu/Colors7` |

## 编辑 ▸ 编辑颜色 ▸ 使用预设值重新着色 · 已选两个矩形

对应 AI-MENUEDIT-009。弹出起点 (636, 422)，外框 137.33 × 120.67。

| 中文 | 英文对照 | 左、上、宽、高 | 状态 | 快捷键提示 | 清单 ID |
|---|---|---|---|---|---|
| 颜色库... | Color Library... | 2, 2, 133.33, 23.33 | 可用 | — | `ai:menu/#-2147483229` |
| 单色 | 1 Color | 2, 25.33, 133.33, 23.33 | 可用 | — | `ai:menu/#-2147483228` |
| 双色 | 2 Colors | 2, 48.67, 133.33, 23.33 | 可用 | — | `ai:menu/#-2147483227` |
| 三色 | 3 Colors | 2, 72, 133.33, 23.33 | 可用 | — | `ai:menu/#-2147483226` |
| 颜色协调 | Color Harmony | 2, 95.33, 133.33, 23.33 | 可用 | — | `ai:menu/#-2147483225` |
