# 选择菜单（Select）

Illustrator 2026 30.1.0（136R） · Windows 11 专业版 26200 x64 · 简体中文 · 3840 × 2160，150% · 2026-12-27

5 条实测，涉及 3 / 3 个菜单节点。已展开清单内本分支的全部菜单层级。本页记录展开和各行状态，未逐项执行菜单命令。

空选仍能展开相同和对象。双选时取消选择、上下邻近对象和存储所选对象变亮，相同组内的状态未变。

## 实测条件

本地未保存的 1200 × 720 pt RGB 文档，画布 47.06%。测试层上有矩形、嵌套组和锁定或隐藏的路径。两矩形分别为红色 160 × 100 pt 和蓝色 100 × 140 pt，均无描边。

坐标和尺寸均为系统缩放 100% 的 px，由实测物理像素除以 1.5，保留至多两位小数。矩形为左、上、宽、高。各行矩形相对弹出菜单左上角。菜单起点和顶级点击坐标相对最大化主窗口左上角。画布缩放不影响界面读数。

- 系统菜单字体 Microsoft YaHei UI，Windows 在 144 dpi 下返回高度 18 物理 px，折合 12 px，字重 400。底色 #F9F9F9，主字 #000000，灰字 #9F9F9F，分隔线 #D7D7D7，外边 #E5E5E5。
- 每个窗口按弹出时的宽高记录。没有面板式拉宽或折叠把手。指针移到父行右边缘内 12 px，等待子菜单，再按 Esc 逐层退回。
- 中文来自本机界面。英文为对照译名，未切换语言实测。括号内字母是菜单访问键。表中的快捷键只读自实机菜单，未在本轮按键。† 表示这台电脑上被别的程序占用，没有真按过。
- [同名 JSON](menu-select.json) 按截图保存每行可见内容范围、控件矩形及状态。清单仅用于关联 ID。子菜单名、分隔线和动态库项目没有独立 ID，展开入口下的命令按行列出。

## 复测

| 编号 | 起始状态 | 操作 | 结果 | 本机截图 |
|---|---|---|---|---|
| AI-MENUSELECT-001 | 未选图稿 | 单击菜单栏 选择 (330, 16.67) | 外框 299.33 × 329.33。共 13 行，灰显 8 行。 | menu-select.png |
| AI-MENUSELECT-002 | 未选图稿，选择 已打开 | 在父菜单内移到 相同 (285.33, 191.33)，悬停约 0.56 秒后检查 | 外框 229.33 × 501.33。共 21 行，灰显 7 行。 | menu-select-01.png |
| AI-MENUSELECT-003 | 未选图稿，选择 已打开 | 在父菜单内移到 对象 (285.33, 214.67)，悬停约 0.56 秒后检查 | 外框 226 × 228.67。共 9 行，灰显 2 行。 | menu-select-02.png |
| AI-MENUSELECT-004 | 已选两个矩形 | 单击菜单栏 选择 (330, 16.67) | 外框 299.33 × 329.33。共 13 行，灰显 4 行。变化为取消选择 可用、上方的下一个对象 可用、下方的下一个对象 可用、存储所选对象... 可用。 | menu-select-ab.png |
| AI-MENUSELECT-005 | 已选两个矩形，选择 已打开 | 在父菜单内移到 相同 (285.33, 191.33)，悬停约 0.56 秒后检查 | 外框 229.33 × 501.33。共 21 行，灰显 7 行。勾选、灰显和名称均未见变化。 | menu-select-01-ab.png |

## 选择 · 未选图稿

对应 AI-MENUSELECT-001。弹出起点 (304, 26.67)，外框 299.33 × 329.33。

| 中文 | 英文对照 | 左、上、宽、高 | 状态 | 快捷键提示 | 清单 ID |
|---|---|---|---|---|---|
| 全部 (A) | All | 2, 2, 295.33, 23.33 | 可用 | Ctrl+A | `ai:menu/selectall` |
| 现用画板上的全部对象 (L) | All on Active Artboard | 2, 25.33, 295.33, 23.33 | 可用 | Alt+Ctrl+A | `ai:menu/selectallinartboard` |
| 取消选择 (D) | Deselect | 2, 48.67, 295.33, 23.33 | 灰显 | Shift+Ctrl+A † | `ai:menu/deselectall` |
| 重新选择 (R) | Reselect | 2, 72, 295.33, 23.33 | 灰显 | Ctrl+6 | `ai:menu/Find Reselect menu item` |
| 反向 (I) | Inverse | 2, 95.33, 295.33, 23.33 | 可用 | — | `ai:menu/Inverse menu item` |
| 分隔线 | — | 2, 118.67, 295.33, 7.33 | — | — | — |
| 上方的下一个对象 (V) | Next Object Above | 2, 126, 295.33, 23.33 | 灰显 | Alt+Ctrl+] | `ai:menu/Selection Hat 8` |
| 下方的下一个对象 (B) | Next Object Below | 2, 149.33, 295.33, 23.33 | 灰显 | Alt+Ctrl+[ | `ai:menu/Selection Hat 9` |
| 分隔线 | — | 2, 172.67, 295.33, 7.33 | — | — | — |
| 相同 (M) | Same | 2, 180, 295.33, 23.33 | 可用、子菜单 | — | — |
| 对象 (O) | Object | 2, 203.33, 295.33, 23.33 | 可用、子菜单 | — | — |
| 启动全局编辑 | Start Global Edit | 2, 226.67, 295.33, 23.33 | 灰显 | — | `ai:menu/SmartEdit Menu Item` |
| 分隔线 | — | 2, 250, 295.33, 7.33 | — | — | — |
| 存储所选对象... (S) | Save Selection... | 2, 257.33, 295.33, 23.33 | 灰显 | — | `ai:menu/Selection Hat 10` |
| 编辑所选对象... (E) | Edit Selection... | 2, 280.67, 295.33, 23.33 | 灰显 | — | `ai:menu/Selection Hat 11` |
| 更新选区 (U) | Update Selection | 2, 304, 295.33, 23.33 | 灰显 | — | `ai:menu/Selection Hat 14` |

## 选择 ▸ 相同 · 未选图稿

对应 AI-MENUSELECT-002。弹出起点 (599.33, 204.67)，外框 229.33 × 501.33。

| 中文 | 英文对照 | 左、上、宽、高 | 状态 | 快捷键提示 | 清单 ID |
|---|---|---|---|---|---|
| 形状和文本 (S) | Shape and Text | 2, 2, 225.33, 23.33 | 灰显 | — | `ai:menu/#-2147483477` |
| 外观 (A) | Appearance | 2, 25.33, 225.33, 23.33 | 可用 | — | `ai:menu/Find Appearance menu item` |
| 外观属性 (B) | Appearance Attribute | 2, 48.67, 225.33, 23.33 | 灰显 | — | `ai:menu/Find Appearance Attributes menu item` |
| 混合模式 (B) | Blending Mode | 2, 72, 225.33, 23.33 | 可用 | — | `ai:menu/Find Blending Mode menu item` |
| 填色和描边 (R) | Fill & Stroke | 2, 95.33, 225.33, 23.33 | 可用 | — | `ai:menu/Find Fill & Stroke menu item` |
| 填充颜色 (F) | Fill Color | 2, 118.67, 225.33, 23.33 | 可用 | — | `ai:menu/Find Fill Color menu item` |
| 不透明度 (O) | Opacity | 2, 142, 225.33, 23.33 | 可用 | — | `ai:menu/Find Opacity menu item` |
| 描边颜色 (S) | Stroke Color | 2, 165.33, 225.33, 23.33 | 可用 | — | `ai:menu/Find Stroke Color menu item` |
| 描边粗细 (W) | Stroke Weight | 2, 188.67, 225.33, 23.33 | 可用 | — | `ai:menu/Find Stroke Weight menu item` |
| 图形样式 (T) | Graphic Style | 2, 212, 225.33, 23.33 | 灰显 | — | `ai:menu/Find Style menu item` |
| 形状 (P) | Shape | 2, 235.33, 225.33, 23.33 | 灰显 | — | `ai:menu/Find Live Shape menu item` |
| 符号实例 (I) | Symbol Instance | 2, 258.67, 225.33, 23.33 | 灰显 | — | `ai:menu/Find Symbol Instance menu item` |
| 链接块系列 (L) | Link Block Series | 2, 282, 225.33, 23.33 | 灰显 | — | `ai:menu/Find Link Block Series menu item` |
| 分隔线 | — | 2, 305.33, 225.33, 7.33 | — | — | — |
| 文本 (T) | Text | 2, 312.67, 225.33, 23.33 | 灰显 | — | `ai:menu/#-2147483476` |
| 字体系列 (N) | Font Family | 2, 336, 225.33, 23.33 | 可用 | — | `ai:menu/Find Text Font Family menu item` |
| 字体系列和样式 (T) | Font Family & Style | 2, 359.33, 225.33, 23.33 | 可用 | — | `ai:menu/Find Text Font Family Style menu item` |
| 字体系列、样式和大小 (M) | Font Family, Style & Size | 2, 382.67, 225.33, 23.33 | 可用 | — | `ai:menu/Find Text Font Family Style Size menu item` |
| 字体大小 (Z) | Font Size | 2, 406, 225.33, 23.33 | 可用 | — | `ai:menu/Find Text Font Size menu item` |
| 文本填充颜色 (E) | Text Fill Color | 2, 429.33, 225.33, 23.33 | 可用 | — | `ai:menu/Find Text Fill Color menu item` |
| 文本描边颜色 (X) | Text Stroke Color | 2, 452.67, 225.33, 23.33 | 可用 | — | `ai:menu/Find Text Stroke Color menu item` |
| 文本填充和描边颜色 (K) | Text Fill & Stroke Color | 2, 476, 225.33, 23.33 | 可用 | — | `ai:menu/Find Text Fill Stroke Color menu item` |

## 选择 ▸ 对象 · 未选图稿

对应 AI-MENUSELECT-003。弹出起点 (599.33, 228)，外框 226 × 228.67。

| 中文 | 英文对照 | 左、上、宽、高 | 状态 | 快捷键提示 | 清单 ID |
|---|---|---|---|---|---|
| 同一图层上的所有对象 (A) | All on Same Layers | 2, 2, 222, 23.33 | 灰显 | — | `ai:menu/Selection Hat 3` |
| 方向手柄 (D) | Direction Handles | 2, 25.33, 222, 23.33 | 灰显 | — | `ai:menu/Selection Hat 1` |
| 分隔线 | — | 2, 48.67, 222, 7.33 | — | — | — |
| 毛刷画笔描边 | Bristle Brush Strokes | 2, 56, 222, 23.33 | 可用 | — | `ai:menu/Bristle Brush Strokes menu item` |
| 画笔描边 (B) | Brush Strokes | 2, 79.33, 222, 23.33 | 可用 | — | `ai:menu/Brush Strokes menu item` |
| 剪切蒙版 (C) | Clipping Masks | 2, 102.67, 222, 23.33 | 可用 | — | `ai:menu/Clipping Masks menu item` |
| 游离点 (S) | Stray Points | 2, 126, 222, 23.33 | 可用 | — | `ai:menu/Stray Points menu item` |
| 分隔线 | — | 2, 149.33, 222, 7.33 | — | — | — |
| 所有文本对象 (A) | All Text Objects | 2, 156.67, 222, 23.33 | 可用 | — | `ai:menu/Text Objects menu item` |
| 点状文字对象 (P) | Point Type Objects | 2, 180, 222, 23.33 | 可用 | — | `ai:menu/Point Text Objects menu item` |
| 区域文字对象 (A) | Area Type Objects | 2, 203.33, 222, 23.33 | 可用 | — | `ai:menu/Area Text Objects menu item` |

## 选择 · 已选两个矩形

对应 AI-MENUSELECT-004。弹出起点 (304, 26.67)，外框 299.33 × 329.33。

| 中文 | 英文对照 | 左、上、宽、高 | 状态 | 快捷键提示 | 清单 ID |
|---|---|---|---|---|---|
| 全部 (A) | All | 2, 2, 295.33, 23.33 | 可用 | Ctrl+A | `ai:menu/selectall` |
| 现用画板上的全部对象 (L) | All on Active Artboard | 2, 25.33, 295.33, 23.33 | 可用 | Alt+Ctrl+A | `ai:menu/selectallinartboard` |
| 取消选择 (D) | Deselect | 2, 48.67, 295.33, 23.33 | 可用 | Shift+Ctrl+A † | `ai:menu/deselectall` |
| 重新选择 (R) | Reselect | 2, 72, 295.33, 23.33 | 灰显 | Ctrl+6 | `ai:menu/Find Reselect menu item` |
| 反向 (I) | Inverse | 2, 95.33, 295.33, 23.33 | 可用 | — | `ai:menu/Inverse menu item` |
| 分隔线 | — | 2, 118.67, 295.33, 7.33 | — | — | — |
| 上方的下一个对象 (V) | Next Object Above | 2, 126, 295.33, 23.33 | 可用 | Alt+Ctrl+] | `ai:menu/Selection Hat 8` |
| 下方的下一个对象 (B) | Next Object Below | 2, 149.33, 295.33, 23.33 | 可用 | Alt+Ctrl+[ | `ai:menu/Selection Hat 9` |
| 分隔线 | — | 2, 172.67, 295.33, 7.33 | — | — | — |
| 相同 (M) | Same | 2, 180, 295.33, 23.33 | 可用、子菜单 | — | — |
| 对象 (O) | Object | 2, 203.33, 295.33, 23.33 | 可用、子菜单 | — | — |
| 启动全局编辑 | Start Global Edit | 2, 226.67, 295.33, 23.33 | 灰显 | — | `ai:menu/SmartEdit Menu Item` |
| 分隔线 | — | 2, 250, 295.33, 7.33 | — | — | — |
| 存储所选对象... (S) | Save Selection... | 2, 257.33, 295.33, 23.33 | 可用 | — | `ai:menu/Selection Hat 10` |
| 编辑所选对象... (E) | Edit Selection... | 2, 280.67, 295.33, 23.33 | 灰显 | — | `ai:menu/Selection Hat 11` |
| 更新选区 (U) | Update Selection | 2, 304, 295.33, 23.33 | 灰显 | — | `ai:menu/Selection Hat 14` |

## 选择 ▸ 相同 · 已选两个矩形

对应 AI-MENUSELECT-005。弹出起点 (599.33, 204.67)，外框 229.33 × 501.33。

| 中文 | 英文对照 | 左、上、宽、高 | 状态 | 快捷键提示 | 清单 ID |
|---|---|---|---|---|---|
| 形状和文本 (S) | Shape and Text | 2, 2, 225.33, 23.33 | 灰显 | — | `ai:menu/#-2147483477` |
| 外观 (A) | Appearance | 2, 25.33, 225.33, 23.33 | 可用 | — | `ai:menu/Find Appearance menu item` |
| 外观属性 (B) | Appearance Attribute | 2, 48.67, 225.33, 23.33 | 灰显 | — | `ai:menu/Find Appearance Attributes menu item` |
| 混合模式 (B) | Blending Mode | 2, 72, 225.33, 23.33 | 可用 | — | `ai:menu/Find Blending Mode menu item` |
| 填色和描边 (R) | Fill & Stroke | 2, 95.33, 225.33, 23.33 | 可用 | — | `ai:menu/Find Fill & Stroke menu item` |
| 填充颜色 (F) | Fill Color | 2, 118.67, 225.33, 23.33 | 可用 | — | `ai:menu/Find Fill Color menu item` |
| 不透明度 (O) | Opacity | 2, 142, 225.33, 23.33 | 可用 | — | `ai:menu/Find Opacity menu item` |
| 描边颜色 (S) | Stroke Color | 2, 165.33, 225.33, 23.33 | 可用 | — | `ai:menu/Find Stroke Color menu item` |
| 描边粗细 (W) | Stroke Weight | 2, 188.67, 225.33, 23.33 | 可用 | — | `ai:menu/Find Stroke Weight menu item` |
| 图形样式 (T) | Graphic Style | 2, 212, 225.33, 23.33 | 灰显 | — | `ai:menu/Find Style menu item` |
| 形状 (P) | Shape | 2, 235.33, 225.33, 23.33 | 灰显 | — | `ai:menu/Find Live Shape menu item` |
| 符号实例 (I) | Symbol Instance | 2, 258.67, 225.33, 23.33 | 灰显 | — | `ai:menu/Find Symbol Instance menu item` |
| 链接块系列 (L) | Link Block Series | 2, 282, 225.33, 23.33 | 灰显 | — | `ai:menu/Find Link Block Series menu item` |
| 分隔线 | — | 2, 305.33, 225.33, 7.33 | — | — | — |
| 文本 (T) | Text | 2, 312.67, 225.33, 23.33 | 灰显 | — | `ai:menu/#-2147483476` |
| 字体系列 (N) | Font Family | 2, 336, 225.33, 23.33 | 可用 | — | `ai:menu/Find Text Font Family menu item` |
| 字体系列和样式 (T) | Font Family & Style | 2, 359.33, 225.33, 23.33 | 可用 | — | `ai:menu/Find Text Font Family Style menu item` |
| 字体系列、样式和大小 (M) | Font Family, Style & Size | 2, 382.67, 225.33, 23.33 | 可用 | — | `ai:menu/Find Text Font Family Style Size menu item` |
| 字体大小 (Z) | Font Size | 2, 406, 225.33, 23.33 | 可用 | — | `ai:menu/Find Text Font Size menu item` |
| 文本填充颜色 (E) | Text Fill Color | 2, 429.33, 225.33, 23.33 | 可用 | — | `ai:menu/Find Text Fill Color menu item` |
| 文本描边颜色 (X) | Text Stroke Color | 2, 452.67, 225.33, 23.33 | 可用 | — | `ai:menu/Find Text Stroke Color menu item` |
| 文本填充和描边颜色 (K) | Text Fill & Stroke Color | 2, 476, 225.33, 23.33 | 可用 | — | `ai:menu/Find Text Fill Stroke Color menu item` |
