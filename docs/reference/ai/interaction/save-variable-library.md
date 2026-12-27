# 存储变量库（Save Variable Library）

Illustrator 2026 30.1.0（136R） · Windows 11 专业版 26200 x64 · 简体中文 · 3840 × 2160，150% · 2026-12-27

5 条记录。实测入口、初始值、拖到最小、放大、恢复和取消。没有打开、写入或执行文件，未测提交和文件操作错误。

坐标和尺寸均为系统缩放 100% 的 px，由实测物理像素除以 1.5，保留至多两位小数。矩形为左、上、宽、高。以各截图左上角为原点。画布缩放不影响界面读数。 [结构化数据](save-variable-library.json) 逐状态列出原生文本框和可见内容分组。可见内容为像素边界，点击热区另测。

## 复测

| 编号 | 起始状态 | 操作 | 结果 | 清单 ID |
|---|---|---|---|---|
| AI-SAVEVARIABLES-001 | 单画板 RGB，1200 × 720 pt，画布 47.06%。有一个绑定 A 可见性的变量 VisibleA 和一个数据组 VisibleSet。未选图稿，单击面板首行 (69.33, 101.33) | 点窗口 ▸ 变量 ▸ 面板菜单 ▸ 存储变量库 | 系统窗口「存储变量库」。格式为「XML (*.xml)」，主按钮为「保存」。 | `ai:panel/Adobe Variables Palette Menu Item`、`ai:menu/Adobe Variables Palette Menu Item` |
| AI-SAVEVARIABLES-002 | 原尺寸 | 从 (1193.33, 713.33) 拖右下角，位移 (-1010, -602.67) | 外框 625.33 × 196。目录和列表折叠。 | `ai:panel/Adobe Variables Palette Menu Item`、`ai:menu/Adobe Variables Palette Menu Item` |
| AI-SAVEVARIABLES-003 | 向内拖到底后 | 从 (618.67, 189.33) 拖右下角，位移 (854.67, 680) | 外框 1480 × 876。 | `ai:panel/Adobe Variables Palette Menu Item`、`ai:menu/Adobe Variables Palette Menu Item` |
| AI-SAVEVARIABLES-004 | 拉宽并加高后 | 从 (1473.33, 869.33) 拖右下角，位移 (-280, -156) | 外框 1200 × 720。 | `ai:panel/Adobe Variables Palette Menu Item`、`ai:menu/Adobe Variables Palette Menu Item` |
| AI-SAVEVARIABLES-005 | 恢复原宽高，不动文件名和类型 | 按 Esc | 关闭窗口，返回文档。 | `ai:panel/Adobe Variables Palette Menu Item`、`ai:menu/Adobe Variables Palette Menu Item` |

子控件没有单列清单 ID。

## 外观

| 状态 | 宽 × 高 | 本机截图名 | 原生字段字体高度 |
|---|---|---|---|
| 普通 | 1200 × 720 | save-variable-library.png | 12 |
| 向内拖到底 | 625.33 × 196 | save-variable-library-min.png | 12 |
| 拉宽并加高 | 1480 × 876 | save-variable-library-wide.png | 12 |

- 只记录系统控件和本次文件类型。省略地址、文件列表内容、搜索文字和文件名。尺寸是窗口矩形，包含系统透明边界。
- 文件名使用 Microsoft YaHei UI，高 12。底栏 #383838，按钮底 #333333，亮字 #FFFFFF。右侧按钮宽 88、高 26，间距 12。
- [面板记录](variables.md)列出菜单位置。此子命令没有独立清单 ID。

### 普通

英文为对照译名。截图和控件读数来自简体中文版。

| 控件 | 英文对照 | 左、上、宽、高 | 打开时 |
|---|---|---|---|
| 地址栏 | Address bar | 145.33, 30, 829.33, 46.67 | 内容略 |
| 向上 | Up | 108.67, 34.67, 36.67, 36.67 | 导航区 |
| 前进、后退 | Forward and Back | 7.33, 36, 101.33, 34 | 导航区 |
| 搜索 | Search | 981.33, 36, 204, 36 | 内容略 |
| 目录树 | Folder tree | 9.33, 110.67, 154, 436 | 内容略 |
| 文件列表 | File list | 167.33, 110.67, 1025.33, 436 | 内容略 |
| 文件名 | File name | 132.67, 558.67, 1054.67, 21.33 | 预填并全选 |
| 文件类型 | File type | 132.67, 582, 1054.67, 21.33 | XML (*.xml) |
| 保存 | Save | 986.67, 669.33, 88, 26 | 未点 |
| 取消 | Cancel | 1086.67, 669.33, 88, 26 | 用 Esc 退出 |
| 文件夹区 | Folder area | 14, 674, 86.67, 21.33 | 隐藏文件夹 |

### 向内拖到底

| 控件 | 英文对照 | 左、上、宽、高 | 打开时 |
|---|---|---|---|
| 地址栏 | Address bar | 145.33, 30, 254.67, 46.67 | 内容略 |
| 向上 | Up | 108.67, 34.67, 36.67, 36.67 | 导航区 |
| 前进、后退 | Forward and Back | 7.33, 36, 101.33, 34 | 导航区 |
| 搜索 | Search | 406.67, 36, 204, 36 | 内容略 |
| 文件名 | File name | 132.67, 85.33, 480, 21.33 | 预填并全选 |
| 文件类型 | File type | 132.67, 100.67, 480, 21.33 | XML (*.xml) |
| 保存 | Save | 412, 145.33, 88, 26 | 未点 |
| 取消 | Cancel | 512, 145.33, 88, 26 | 用 Esc 退出 |
| 文件夹区 | Folder area | 14, 150, 102, 21.33 | 浏览文件夹 |

### 拉宽并加高

| 控件 | 英文对照 | 左、上、宽、高 | 打开时 |
|---|---|---|---|
| 地址栏 | Address bar | 145.33, 30, 1109.33, 46.67 | 内容略 |
| 向上 | Up | 108.67, 34.67, 36.67, 36.67 | 导航区 |
| 前进、后退 | Forward and Back | 7.33, 36, 101.33, 34 | 导航区 |
| 搜索 | Search | 1261.33, 36, 204, 36 | 内容略 |
| 目录树 | Folder tree | 9.33, 110.67, 154, 592 | 内容略 |
| 文件列表 | File list | 167.33, 110.67, 1305.33, 592 | 内容略 |
| 文件名 | File name | 132.67, 714.67, 1334.67, 21.33 | 预填并全选 |
| 文件类型 | File type | 132.67, 738, 1334.67, 21.33 | XML (*.xml) |
| 保存 | Save | 1266.67, 825.33, 88, 26 | 未点 |
| 取消 | Cancel | 1366.67, 825.33, 88, 26 | 用 Esc 退出 |
| 文件夹区 | Folder area | 14, 830, 86.67, 21.33 | 隐藏文件夹 |
