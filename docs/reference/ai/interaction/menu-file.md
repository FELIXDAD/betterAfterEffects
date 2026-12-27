# 文件菜单（File）

Illustrator 2026 30.1.0（136R） · Windows 11 专业版 26200 x64 · 简体中文 · 3840 × 2160，150% · 2026-12-27

5 条实测，涉及 4 / 5 个菜单节点。未展开文件 ▸ 最近打开的文件。本页记录展开和各行状态，未逐项执行菜单命令。

未保存时打包灰显。双选后只有导出所选项目由灰转亮。脚本组和颜色模式组都从文件菜单向右展开。本次 RGB 颜色有勾。未展开最近打开的文件。

## 实测条件

本地未保存的 1200 × 720 pt RGB 文档，画布 47.06%。测试层上有矩形、嵌套组和锁定或隐藏的路径。两矩形分别为红色 160 × 100 pt 和蓝色 100 × 140 pt，均无描边。

坐标和尺寸均为系统缩放 100% 的 px，由实测物理像素除以 1.5，保留至多两位小数。矩形为左、上、宽、高。各行矩形相对弹出菜单左上角。菜单起点和顶级点击坐标相对最大化主窗口左上角。画布缩放不影响界面读数。

- 系统菜单字体 Microsoft YaHei UI，Windows 在 144 dpi 下返回高度 18 物理 px，折合 12 px，字重 400。底色 #F9F9F9，主字 #000000，灰字 #9F9F9F，分隔线 #D7D7D7，外边 #E5E5E5。
- 每个窗口按弹出时的宽高记录。没有面板式拉宽或折叠把手。指针移到父行右边缘内 12 px，等待子菜单，再按 Esc 逐层退回。
- 中文来自本机界面。英文为对照译名，未切换语言实测。括号内字母是菜单访问键。表中的快捷键只读自实机菜单，未在本轮按键。† 表示这台电脑上被别的程序占用，没有真按过。
- [同名 JSON](menu-file.json) 按截图保存每行可见内容范围、控件矩形及状态。清单仅用于关联 ID。子菜单名、分隔线和动态库项目没有独立 ID，展开入口下的命令按行列出。

## 复测

| 编号 | 起始状态 | 操作 | 结果 | 本机截图 |
|---|---|---|---|---|
| AI-MENUFILE-001 | 未选图稿 | 单击菜单栏 文件 (109.33, 16.67) | 外框 294.67 × 678。共 27 行，灰显 8 行。 | menu-file.png |
| AI-MENUFILE-002 | 未选图稿，文件 已打开 | 在父菜单内移到 导出 (280.67, 448)，悬停约 0.56 秒后检查 | 外框 362 × 74。共 3 行，灰显 0 行。 | menu-file-export.png |
| AI-MENUFILE-003 | 未选图稿，文件 已打开 | 在父菜单内移到 脚本 (280.67, 525.33)，悬停约 0.56 秒后检查 | 外框 238.67 × 104.67。共 4 行，灰显 0 行。 | menu-file-03.png |
| AI-MENUFILE-004 | 未选图稿，文件 已打开 | 在父菜单内移到 文档颜色模式 (280.67, 579.33)，悬停约 0.56 秒后检查 | 外框 167.33 × 50.67。共 2 行，灰显 0 行。 | menu-file-04.png |
| AI-MENUFILE-005 | 已选两个矩形 | 单击菜单栏 文件 (109.33, 16.67) | 外框 294.67 × 678。共 27 行，灰显 7 行。变化为导出所选项目... 可用。 | menu-file-ab.png |

## 文件 · 未选图稿

对应 AI-MENUFILE-001。弹出起点 (86, 26.67)，外框 294.67 × 678。

| 中文 | 英文对照 | 左、上、宽、高 | 状态 | 快捷键提示 | 清单 ID |
|---|---|---|---|---|---|
| 新建... (N) | New... | 2, 2, 290.67, 23.33 | 可用 | Ctrl+N | `ai:menu/new` |
| 从模板新建... (T) | New from Template... | 2, 25.33, 290.67, 23.33 | 可用 | Shift+Ctrl+N | `ai:menu/newFromTemplate` |
| 打开... (O) | Open... | 2, 48.67, 290.67, 23.33 | 可用 | Ctrl+O | `ai:menu/open` |
| 最近打开的文件 (F) | Open Recent Files | 2, 72, 290.67, 23.33 | 可用、子菜单 | — | — |
| 在 Bridge 中浏览... | Browse in Bridge... | 2, 95.33, 290.67, 23.33 | 灰显 | Alt+Ctrl+O | `ai:menu/Adobe Bridge Browse` |
| 分隔线 | — | 2, 118.67, 290.67, 7.33 | — | — | — |
| 关闭 (C) | Close | 2, 126, 290.67, 23.33 | 可用 | Ctrl+W | `ai:menu/close` |
| 关闭全部 | Close All | 2, 149.33, 290.67, 23.33 | 可用 | Alt+Ctrl+W † | `ai:menu/closeAll` |
| 存储 (S) | Save | 2, 172.67, 290.67, 23.33 | 可用 | Ctrl+S | `ai:menu/save` |
| 存储为... (A) | Save As... | 2, 196, 290.67, 23.33 | 可用 | Shift+Ctrl+S | `ai:menu/saveas` |
| 存储副本... (Y) | Save a Copy... | 2, 219.33, 290.67, 23.33 | 可用 | Alt+Ctrl+S | `ai:menu/saveacopy` |
| 存储选中的切片... | Save Selected Slices... | 2, 242.67, 290.67, 23.33 | 灰显 | — | `ai:menu/Adobe AI Save Selected Slices` |
| 版本历史记录 | Version History | 2, 266, 290.67, 23.33 | 灰显 | — | `ai:menu/Adobe Version History File Menu Item` |
| 存储为模板... | Save as Template... | 2, 289.33, 290.67, 23.33 | 可用 | — | `ai:menu/saveasTemplate` |
| 恢复 (V) | Revert | 2, 312.67, 290.67, 23.33 | 灰显 | — | `ai:menu/revert` |
| 搜索 Adobe Stock... | Search Adobe Stock... | 2, 336, 290.67, 23.33 | 可用 | — | `ai:menu/Search Adobe Stock` |
| 置入... (L) | Place... | 2, 359.33, 290.67, 23.33 | 可用 | Shift+Ctrl+P | `ai:menu/AI Place` |
| 分隔线 | — | 2, 382.67, 290.67, 7.33 | — | — | — |
| 邀请编辑... | Invite to Edit... | 2, 390, 290.67, 23.33 | 灰显 | — | `ai:menu/Invite People` |
| 共享以供审阅... | Share for Review... | 2, 413.33, 290.67, 23.33 | 灰显 | — | `ai:menu/Share For Review` |
| 导出 (E) | Export | 2, 436.67, 290.67, 23.33 | 可用、子菜单 | — | — |
| 导出所选项目... | Export Selection... | 2, 460, 290.67, 23.33 | 灰显 | — | `ai:menu/exportSelection` |
| 分隔线 | — | 2, 483.33, 290.67, 7.33 | — | — | — |
| 打包... (G) | Package... | 2, 490.67, 290.67, 23.33 | 灰显 | Alt+Shift+Ctrl+P | `ai:menu/Package Menu Item` |
| 脚本 (R) | Scripts | 2, 514, 290.67, 23.33 | 可用、子菜单 | — | — |
| 分隔线 | — | 2, 537.33, 290.67, 7.33 | — | — | — |
| 文档设置... (D) | Document Setup... | 2, 544.67, 290.67, 23.33 | 可用 | Alt+Ctrl+P † | `ai:menu/document` |
| 文档颜色模式 (M) | Document Color Mode | 2, 568, 290.67, 23.33 | 可用、子菜单 | — | — |
| 文件信息... (I) | File Info... | 2, 591.33, 290.67, 23.33 | 可用 | Alt+Shift+Ctrl+I | `ai:menu/File Info` |
| 分隔线 | — | 2, 614.67, 290.67, 7.33 | — | — | — |
| 打印... (P) | Print... | 2, 622, 290.67, 23.33 | 可用 | Ctrl+P | `ai:menu/Print` |
| 分隔线 | — | 2, 645.33, 290.67, 7.33 | — | — | — |
| 退出 (X) | Exit | 2, 652.67, 290.67, 23.33 | 可用 | Ctrl+Q | `ai:menu/quit` |

## 文件 ▸ 导出 · 未选图稿

对应 AI-MENUFILE-002。弹出起点 (376.67, 461.33)，外框 362 × 74。

| 中文 | 英文对照 | 左、上、宽、高 | 状态 | 快捷键提示 | 清单 ID |
|---|---|---|---|---|---|
| 导出为多种屏幕所用格式... | Export for Screens... | 2, 2, 358, 23.33 | 可用 | Alt+Ctrl+E | `ai:menu/exportForScreens` |
| 导出为... | Export As... | 2, 25.33, 358, 23.33 | 可用 | — | `ai:menu/export` |
| 存储为 Web 所用格式（旧版）... | Save for Web (Legacy)... | 2, 48.67, 358, 23.33 | 可用 | Alt+Shift+Ctrl+S | `ai:menu/Adobe AI Save For Web` |

## 文件 ▸ 脚本 · 未选图稿

对应 AI-MENUFILE-003。弹出起点 (376.67, 538.67)，外框 238.67 × 104.67。

| 中文 | 英文对照 | 左、上、宽、高 | 状态 | 快捷键提示 | 清单 ID |
|---|---|---|---|---|---|
| 图像描摹 | Image Trace | 2, 2, 234.67, 23.33 | 可用 | — | — |
| 将文档存储为 PDF | Save Document as PDF | 2, 25.33, 234.67, 23.33 | 可用 | — | — |
| 将文档存储为 SVG | Save Document as SVG | 2, 48.67, 234.67, 23.33 | 可用 | — | — |
| 分隔线 | — | 2, 72, 234.67, 7.33 | — | — | — |
| 其它脚本... | Other Script... | 2, 79.33, 234.67, 23.33 | 可用 | Ctrl+F12 | `ai:menu/ai_browse_for_script` |

## 文件 ▸ 文档颜色模式 · 未选图稿

对应 AI-MENUFILE-004。弹出起点 (376.67, 592.67)，外框 167.33 × 50.67。

| 中文 | 英文对照 | 左、上、宽、高 | 状态 | 快捷键提示 | 清单 ID |
|---|---|---|---|---|---|
| CMYK 颜色 (C) | CMYK Color | 2, 2, 163.33, 23.33 | 可用 | — | `ai:menu/doc-color-cmyk` |
| RGB 颜色 (R) | RGB Color | 2, 25.33, 163.33, 23.33 | 可用、勾选 | — | `ai:menu/doc-color-rgb` |

## 文件 · 已选两个矩形

对应 AI-MENUFILE-005。弹出起点 (86, 26.67)，外框 294.67 × 678。

| 中文 | 英文对照 | 左、上、宽、高 | 状态 | 快捷键提示 | 清单 ID |
|---|---|---|---|---|---|
| 新建... (N) | New... | 2, 2, 290.67, 23.33 | 可用 | Ctrl+N | `ai:menu/new` |
| 从模板新建... (T) | New from Template... | 2, 25.33, 290.67, 23.33 | 可用 | Shift+Ctrl+N | `ai:menu/newFromTemplate` |
| 打开... (O) | Open... | 2, 48.67, 290.67, 23.33 | 可用 | Ctrl+O | `ai:menu/open` |
| 最近打开的文件 (F) | Open Recent Files | 2, 72, 290.67, 23.33 | 可用、子菜单 | — | — |
| 在 Bridge 中浏览... | Browse in Bridge... | 2, 95.33, 290.67, 23.33 | 灰显 | Alt+Ctrl+O | `ai:menu/Adobe Bridge Browse` |
| 分隔线 | — | 2, 118.67, 290.67, 7.33 | — | — | — |
| 关闭 (C) | Close | 2, 126, 290.67, 23.33 | 可用 | Ctrl+W | `ai:menu/close` |
| 关闭全部 | Close All | 2, 149.33, 290.67, 23.33 | 可用 | Alt+Ctrl+W † | `ai:menu/closeAll` |
| 存储 (S) | Save | 2, 172.67, 290.67, 23.33 | 可用 | Ctrl+S | `ai:menu/save` |
| 存储为... (A) | Save As... | 2, 196, 290.67, 23.33 | 可用 | Shift+Ctrl+S | `ai:menu/saveas` |
| 存储副本... (Y) | Save a Copy... | 2, 219.33, 290.67, 23.33 | 可用 | Alt+Ctrl+S | `ai:menu/saveacopy` |
| 存储选中的切片... | Save Selected Slices... | 2, 242.67, 290.67, 23.33 | 灰显 | — | `ai:menu/Adobe AI Save Selected Slices` |
| 版本历史记录 | Version History | 2, 266, 290.67, 23.33 | 灰显 | — | `ai:menu/Adobe Version History File Menu Item` |
| 存储为模板... | Save as Template... | 2, 289.33, 290.67, 23.33 | 可用 | — | `ai:menu/saveasTemplate` |
| 恢复 (V) | Revert | 2, 312.67, 290.67, 23.33 | 灰显 | — | `ai:menu/revert` |
| 搜索 Adobe Stock... | Search Adobe Stock... | 2, 336, 290.67, 23.33 | 可用 | — | `ai:menu/Search Adobe Stock` |
| 置入... (L) | Place... | 2, 359.33, 290.67, 23.33 | 可用 | Shift+Ctrl+P | `ai:menu/AI Place` |
| 分隔线 | — | 2, 382.67, 290.67, 7.33 | — | — | — |
| 邀请编辑... | Invite to Edit... | 2, 390, 290.67, 23.33 | 灰显 | — | `ai:menu/Invite People` |
| 共享以供审阅... | Share for Review... | 2, 413.33, 290.67, 23.33 | 灰显 | — | `ai:menu/Share For Review` |
| 导出 (E) | Export | 2, 436.67, 290.67, 23.33 | 可用、子菜单 | — | — |
| 导出所选项目... | Export Selection... | 2, 460, 290.67, 23.33 | 可用 | — | `ai:menu/exportSelection` |
| 分隔线 | — | 2, 483.33, 290.67, 7.33 | — | — | — |
| 打包... (G) | Package... | 2, 490.67, 290.67, 23.33 | 灰显 | Alt+Shift+Ctrl+P | `ai:menu/Package Menu Item` |
| 脚本 (R) | Scripts | 2, 514, 290.67, 23.33 | 可用、子菜单 | — | — |
| 分隔线 | — | 2, 537.33, 290.67, 7.33 | — | — | — |
| 文档设置... (D) | Document Setup... | 2, 544.67, 290.67, 23.33 | 可用 | Alt+Ctrl+P † | `ai:menu/document` |
| 文档颜色模式 (M) | Document Color Mode | 2, 568, 290.67, 23.33 | 可用、子菜单 | — | — |
| 文件信息... (I) | File Info... | 2, 591.33, 290.67, 23.33 | 可用 | Alt+Shift+Ctrl+I | `ai:menu/File Info` |
| 分隔线 | — | 2, 614.67, 290.67, 7.33 | — | — | — |
| 打印... (P) | Print... | 2, 622, 290.67, 23.33 | 可用 | Ctrl+P | `ai:menu/Print` |
| 分隔线 | — | 2, 645.33, 290.67, 7.33 | — | — | — |
| 退出 (X) | Exit | 2, 652.67, 290.67, 23.33 | 可用 | Ctrl+Q | `ai:menu/quit` |
