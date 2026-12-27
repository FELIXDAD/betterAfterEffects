# 文字菜单（Type）

Illustrator 2026 30.1.0（136R） · Windows 11 专业版 26200 x64 · 简体中文 · 3840 × 2160，150% · 2026-12-27

16 条实测，涉及 13 / 16 个菜单节点。未展开文字 ▸ 字体、文字 ▸ 最近使用的字体、文字 ▸ 旧版文本。本页记录展开和各行状态，未逐项执行菜单命令。

只有一个独立区域文字框时串接文本灰显，选中两个后可展开，创建可用。路径文字选中后，路径文字子菜单可展开。旧版文本始终灰显。未展开字体和最近使用的字体。

## 实测条件

本地未保存的 1200 × 720 pt RGB 文档，画布 47.06%。测试层上有矩形、嵌套组和锁定或隐藏的路径。两矩形分别为红色 160 × 100 pt 和蓝色 100 × 140 pt，均无描边。

坐标和尺寸均为系统缩放 100% 的 px，由实测物理像素除以 1.5，保留至多两位小数。矩形为左、上、宽、高。各行矩形相对弹出菜单左上角。菜单起点和顶级点击坐标相对最大化主窗口左上角。画布缩放不影响界面读数。

- 系统菜单字体 Microsoft YaHei UI，Windows 在 144 dpi 下返回高度 18 物理 px，折合 12 px，字重 400。底色 #F9F9F9，主字 #000000，灰字 #9F9F9F，分隔线 #D7D7D7，外边 #E5E5E5。
- 每个窗口按弹出时的宽高记录。没有面板式拉宽或折叠把手。指针移到父行右边缘内 12 px，等待子菜单，再按 Esc 逐层退回。
- 中文来自本机界面。英文为对照译名，未切换语言实测。括号内字母是菜单访问键。表中的快捷键只读自实机菜单，未在本轮按键。† 表示这台电脑上被别的程序占用，没有真按过。
- [同名 JSON](menu-type.json) 按截图保存每行可见内容范围、控件矩形及状态。清单仅用于关联 ID。子菜单名、分隔线和动态库项目没有独立 ID，展开入口下的命令按行列出。

## 复测

| 编号 | 起始状态 | 操作 | 结果 | 本机截图 |
|---|---|---|---|---|
| AI-MENUTYPE-001 | 未选图稿 | 单击菜单栏 文字 (274, 16.67) | 外框 373.33 × 716。共 28 行，灰显 12 行。 | menu-type.png |
| AI-MENUTYPE-002 | 未选图稿，文字 已打开 | 在父菜单内移到 大小 (359.33, 83.33)，悬停约 0.56 秒后检查 | 外框 139.33 × 384.67。共 16 行，灰显 0 行。 | menu-type-03.png |
| AI-MENUTYPE-003 | 未选图稿，文字 已打开 | 在父菜单内移到 更改大小写 (359.33, 392.67)，悬停约 0.56 秒后检查 | 外框 152 × 97.33。共 4 行，灰显 4 行。 | menu-type-06.png |
| AI-MENUTYPE-004 | 未选图稿，文字 已打开 | 在父菜单内移到 项目符号和编号 (359.33, 516.67)，悬停约 0.56 秒后检查 | 外框 161.33 × 81.33。共 3 行，灰显 3 行。 | menu-type-07.png |
| AI-MENUTYPE-005 | 未选图稿，文字 已打开 | 在父菜单内移到 插入特殊字符 (359.33, 547.33)，悬停约 0.56 秒后检查 | 外框 190.67 × 74。共 3 行，灰显 0 行。本页为分组或动态项，没有单列静态命令 ID。 | menu-type-08.png |
| AI-MENUTYPE-006 | 未选图稿，文字 ▸ 插入特殊字符 已打开 | 在父菜单内移到 符号 (176.67, 13.33)，悬停约 0.56 秒后检查 | 外框 214.67 × 167.33。共 7 行，灰显 7 行。 | menu-type-08-01.png |
| AI-MENUTYPE-007 | 未选图稿，文字 ▸ 插入特殊字符 已打开 | 在父菜单内移到 连字符和破折号 (176.67, 36.67)，悬停约 0.56 秒后检查 | 外框 242 × 81.33。共 3 行，灰显 3 行。 | menu-type-08-02.png |
| AI-MENUTYPE-008 | 未选图稿，文字 ▸ 插入特殊字符 已打开 | 在父菜单内移到 引号 (176.67, 60)，悬停约 0.56 秒后检查 | 外框 222.67 × 97.33。共 4 行，灰显 4 行。 | menu-type-08-03.png |
| AI-MENUTYPE-009 | 未选图稿，文字 已打开 | 在父菜单内移到 插入空白字符 (359.33, 570.67)，悬停约 0.56 秒后检查 | 外框 262 × 135.33。共 5 行，灰显 5 行。 | menu-type-09.png |
| AI-MENUTYPE-010 | 未选图稿，文字 已打开 | 在父菜单内移到 插入分隔符 (359.33, 594)，悬停约 0.56 秒后检查 | 外框 163.33 × 27.33。共 1 行，灰显 1 行。 | menu-type-10.png |
| AI-MENUTYPE-011 | 只选一个区域文字对象 | 单击菜单栏 文字 (274, 16.67) | 外框 373.33 × 716。共 28 行，灰显 6 行。变化为转换为点状文字 可用、区域文字选项... 可用、创建轮廓 可用、视觉边距对齐方式 可用、用占位符文本填充 可用、文字方向 可用、子菜单。 | menu-type-areasel.png |
| AI-MENUTYPE-012 | 只选一个区域文字对象，文字 已打开 | 在父菜单内移到 文字方向 (359.33, 671.33)，悬停约 0.56 秒后检查 | 外框 130.67 × 50.67。共 2 行，灰显 0 行。 | menu-type-11-areasel.png |
| AI-MENUTYPE-013 | 只选一个路径文字对象 | 单击菜单栏 文字 (274, 16.67) | 外框 373.33 × 716。共 28 行，灰显 7 行。变化为路径文字 可用、子菜单、创建轮廓 可用、视觉边距对齐方式 可用、用占位符文本填充 可用、文字方向 可用、子菜单。 | menu-type-pathsel.png |
| AI-MENUTYPE-014 | 只选一个路径文字对象，文字 已打开 | 在父菜单内移到 路径文字 (359.33, 191.33)，悬停约 0.56 秒后检查 | 外框 185.33 × 182。共 7 行，灰显 1 行。 | menu-type-04-pathsel.png |
| AI-MENUTYPE-015 | 选中两个独立区域文字对象 | 单击菜单栏 文字 (274, 16.67) | 外框 373.33 × 716。共 28 行，灰显 5 行。变化为转换为点状文字 可用、区域文字选项... 可用、串接文本 可用、子菜单、创建轮廓 可用、视觉边距对齐方式 可用、用占位符文本填充 可用、文字方向 可用、子菜单。 | menu-type-two.png |
| AI-MENUTYPE-016 | 选中两个独立区域文字对象，文字 已打开 | 在父菜单内移到 串接文本 (359.33, 292)，悬停约 0.56 秒后检查 | 外框 181.33 × 74。共 3 行，灰显 2 行。 | menu-type-05-two.png |

## 文字 · 未选图稿

对应 AI-MENUTYPE-001。弹出起点 (250, 26.67)，外框 373.33 × 716。

| 中文 | 英文对照 | 左、上、宽、高 | 状态 | 快捷键提示 | 清单 ID |
|---|---|---|---|---|---|
| Adobe Fonts 提供更多字体与功能... (D) | More Fonts and Features from Adobe Fonts... | 2, 2, 369.33, 23.33 | 可用 | — | `ai:menu/Browse Typekit Fonts Menu IllustratorUI` |
| 字体 (F) | Font | 2, 25.33, 369.33, 23.33 | 可用、子菜单 | — | — |
| 最近使用的字体 (R) | Recent Fonts | 2, 48.67, 369.33, 23.33 | 可用、子菜单 | — | — |
| 大小 (Z) | Size | 2, 72, 369.33, 23.33 | 可用、子菜单 | — | — |
| 分隔线 | — | 2, 95.33, 369.33, 7.33 | — | — | — |
| 字形 (G) | Glyphs | 2, 102.67, 369.33, 23.33 | 可用 | — | `ai:menu/alternate glyph palette plugin` |
| 分隔线 | — | 2, 126, 369.33, 7.33 | — | — | — |
| 类型转换 (V) | Convert Type | 2, 133.33, 369.33, 23.33 | 灰显 | — | `ai:menu/point-area` |
| 区域文字选项... (A) | Area Type Options... | 2, 156.67, 369.33, 23.33 | 灰显 | — | `ai:menu/area-type-options` |
| 路径文字 (P) | Type on a Path | 2, 180, 369.33, 23.33 | 灰显、子菜单 | — | — |
| 分隔线 | — | 2, 203.33, 369.33, 7.33 | — | — | — |
| 复合字体... (I) | Composite Fonts... | 2, 210.67, 369.33, 23.33 | 可用 | — | `ai:menu/#-2147483634` |
| 避头尾法则设置... (K) | Kinsoku Shori Settings... | 2, 234, 369.33, 23.33 | 可用 | — | `ai:menu/#-2147482999` |
| 标点挤压设置... (J) | Mojikumi Settings... | 2, 257.33, 369.33, 23.33 | 可用 | — | `ai:menu/#-2147483627` |
| 串接文本 (T) | Threaded Text | 2, 280.67, 369.33, 23.33 | 灰显、子菜单 | — | — |
| 分隔线 | — | 2, 304, 369.33, 7.33 | — | — | — |
| 适合标题 (H) | Fit Headline | 2, 311.33, 369.33, 23.33 | 灰显 | — | `ai:menu/fitHeadline` |
| 解决缺失字体... | Resolve Missing Fonts... | 2, 334.67, 369.33, 23.33 | 灰显 | — | `ai:menu/Adobe IllustratorUI Resolve Missing Font` |
| 查找/替换字体... (N) | Find/Replace Font... | 2, 358, 369.33, 23.33 | 可用 | — | `ai:menu/Adobe Illustrator Find Font Menu Item` |
| 更改大小写 (C) | Change Case | 2, 381.33, 369.33, 23.33 | 可用、子菜单 | — | — |
| 智能标点... (U) | Smart Punctuation... | 2, 404.67, 369.33, 23.33 | 可用 | — | `ai:menu/Adobe Illustrator Smart Punctuation Menu Item` |
| 创建轮廓 (O) | Create Outlines | 2, 428, 369.33, 23.33 | 灰显 | Shift+Ctrl+O | `ai:menu/outline` |
| 视觉边距对齐方式 (M) | Optical Margin Alignment | 2, 451.33, 369.33, 23.33 | 灰显 | — | `ai:menu/Adobe Optical Alignment Item` |
| Retype | Retype | 2, 474.67, 369.33, 23.33 | 灰显 | — | `ai:menu/#456` |
| 分隔线 | — | 2, 498, 369.33, 7.33 | — | — | — |
| 项目符号和编号 | Bullets and Numbering | 2, 505.33, 369.33, 23.33 | 可用、子菜单 | — | — |
| 分隔线 | — | 2, 528.67, 369.33, 7.33 | — | — | — |
| 插入特殊字符 (I) | Insert Special Character | 2, 536, 369.33, 23.33 | 可用、子菜单 | — | — |
| 插入空白字符 (W) | Insert White Space | 2, 559.33, 369.33, 23.33 | 可用、子菜单 | — | — |
| 插入分隔符 (B) | Insert Break Character | 2, 582.67, 369.33, 23.33 | 可用、子菜单 | — | — |
| 用占位符文本填充 | Fill with Placeholder Text | 2, 606, 369.33, 23.33 | 灰显 | — | `ai:menu/#391` |
| 分隔线 | — | 2, 629.33, 369.33, 7.33 | — | — | — |
| 显示隐藏字符 (S) | Show Hidden Characters | 2, 636.67, 369.33, 23.33 | 可用 | Alt+Ctrl+I | `ai:menu/showHiddenChar` |
| 文字方向 (Y) | Type Orientation | 2, 660, 369.33, 23.33 | 灰显、子菜单 | — | — |
| 分隔线 | — | 2, 683.33, 369.33, 7.33 | — | — | — |
| 旧版文本 (L) | Legacy Text | 2, 690.67, 369.33, 23.33 | 灰显、子菜单 | — | — |

## 文字 ▸ 大小 · 未选图稿

对应 AI-MENUTYPE-002。弹出起点 (619.33, 96.67)，外框 139.33 × 384.67。

| 中文 | 英文对照 | 左、上、宽、高 | 状态 | 快捷键提示 | 清单 ID |
|---|---|---|---|---|---|
| 其它... (O) | Other... | 2, 2, 135.33, 23.33 | 可用 | — | `ai:menu/#1936292367` |
| 分隔线 | — | 2, 25.33, 135.33, 7.33 | — | — | — |
| 6 pt | 6 pt | 2, 32.67, 135.33, 23.33 | 可用 | — | `ai:menu/#1936292352` |
| 7 pt | 7 pt | 2, 56, 135.33, 23.33 | 可用 | — | `ai:menu/#1936292353` |
| 8 pt | 8 pt | 2, 79.33, 135.33, 23.33 | 可用 | — | `ai:menu/#1936292354` |
| 9 pt | 9 pt | 2, 102.67, 135.33, 23.33 | 可用 | — | `ai:menu/#1936292355` |
| 10 pt | 10 pt | 2, 126, 135.33, 23.33 | 可用 | — | `ai:menu/#1936292356` |
| 11 pt | 11 pt | 2, 149.33, 135.33, 23.33 | 可用 | — | `ai:menu/#1936292357` |
| 12 pt | 12 pt | 2, 172.67, 135.33, 23.33 | 可用、勾选 | — | `ai:menu/#1936292358` |
| 14 pt | 14 pt | 2, 196, 135.33, 23.33 | 可用 | — | `ai:menu/#1936292359` |
| 18 pt | 18 pt | 2, 219.33, 135.33, 23.33 | 可用 | — | `ai:menu/#1936292360` |
| 21 pt | 21 pt | 2, 242.67, 135.33, 23.33 | 可用 | — | `ai:menu/#1936292361` |
| 24 pt | 24 pt | 2, 266, 135.33, 23.33 | 可用 | — | `ai:menu/#1936292362` |
| 36 pt | 36 pt | 2, 289.33, 135.33, 23.33 | 可用 | — | `ai:menu/#1936292363` |
| 48 pt | 48 pt | 2, 312.67, 135.33, 23.33 | 可用 | — | `ai:menu/#1936292364` |
| 60 pt | 60 pt | 2, 336, 135.33, 23.33 | 可用 | — | `ai:menu/#1936292365` |
| 72 pt | 72 pt | 2, 359.33, 135.33, 23.33 | 可用 | — | `ai:menu/#1936292366` |

## 文字 ▸ 更改大小写 · 未选图稿

对应 AI-MENUTYPE-003。弹出起点 (619.33, 406)，外框 152 × 97.33。

| 中文 | 英文对照 | 左、上、宽、高 | 状态 | 快捷键提示 | 清单 ID |
|---|---|---|---|---|---|
| 大写 (U) | UPPERCASE | 2, 2, 148, 23.33 | 灰显 | — | `ai:menu/UpperCase Change Case Item` |
| 小写 (L) | lowercase | 2, 25.33, 148, 23.33 | 灰显 | — | `ai:menu/LowerCase Change Case Item` |
| 词首大写 (T) | Title Case | 2, 48.67, 148, 23.33 | 灰显 | — | `ai:menu/Title Case Change Case Item` |
| 句首大写 (S) | Sentence case | 2, 72, 148, 23.33 | 灰显 | — | `ai:menu/Sentence case Change Case Item` |

## 文字 ▸ 项目符号和编号 · 未选图稿

对应 AI-MENUTYPE-004。弹出起点 (619.33, 530)，外框 161.33 × 81.33。

| 中文 | 英文对照 | 左、上、宽、高 | 状态 | 快捷键提示 | 清单 ID |
|---|---|---|---|---|---|
| 应用项目符号 | Apply Bullets | 2, 2, 157.33, 23.33 | 灰显 | — | `ai:menu/#440` |
| 应用编号 | Apply Numbering | 2, 25.33, 157.33, 23.33 | 灰显 | — | `ai:menu/#441` |
| 分隔线 | — | 2, 48.67, 157.33, 7.33 | — | — | — |
| 转换为文本 | Convert to Text | 2, 56, 157.33, 23.33 | 灰显 | — | `ai:menu/convert list style to text` |

## 文字 ▸ 插入特殊字符 · 未选图稿

对应 AI-MENUTYPE-005。弹出起点 (619.33, 560.67)，外框 190.67 × 74。

| 中文 | 英文对照 | 左、上、宽、高 | 状态 | 快捷键提示 | 清单 ID |
|---|---|---|---|---|---|
| 符号 (S) | Symbols | 2, 2, 186.67, 23.33 | 可用、子菜单 | — | — |
| 连字符和破折号 (H) | Hyphens and Dashes | 2, 25.33, 186.67, 23.33 | 可用、子菜单 | — | — |
| 引号 (Q) | Quotation Marks | 2, 48.67, 186.67, 23.33 | 可用、子菜单 | — | — |

## 文字 ▸ 插入特殊字符 ▸ 符号 · 未选图稿

对应 AI-MENUTYPE-006。弹出起点 (806, 560.67)，外框 214.67 × 167.33。

| 中文 | 英文对照 | 左、上、宽、高 | 状态 | 快捷键提示 | 清单 ID |
|---|---|---|---|---|---|
| 项目符号 (B) | Bullet Character | 2, 2, 210.67, 23.33 | 灰显 | Alt+8 † | `ai:menu/~bullet` |
| 版权符号 (C) | Copyright Symbol | 2, 25.33, 210.67, 23.33 | 灰显 | Alt+G | `ai:menu/~copyright` |
| 省略号 (E) | Ellipsis | 2, 48.67, 210.67, 23.33 | 灰显 | Alt+; | `ai:menu/~ellipsis` |
| 段落符号 (P) | Paragraph Symbol | 2, 72, 210.67, 23.33 | 灰显 | Alt+7 † | `ai:menu/~paragraphSymbol` |
| 注册商标符号 (R) | Registered Trademark Symbol | 2, 95.33, 210.67, 23.33 | 灰显 | Alt+R | `ai:menu/~registeredTrademark` |
| 分节符 (S) | Section Symbol | 2, 118.67, 210.67, 23.33 | 灰显 | Alt+6 † | `ai:menu/~sectionSymbol` |
| 商标符号 (T) | Trademark Symbol | 2, 142, 210.67, 23.33 | 灰显 | Alt+2 † | `ai:menu/~trademarkSymbol` |

## 文字 ▸ 插入特殊字符 ▸ 连字符和破折号 · 未选图稿

对应 AI-MENUTYPE-007。弹出起点 (806, 584)，外框 242 × 81.33。

| 中文 | 英文对照 | 左、上、宽、高 | 状态 | 快捷键提示 | 清单 ID |
|---|---|---|---|---|---|
| 全角破折号 (M) | Em Dash | 2, 2, 238, 23.33 | 灰显 | Alt+Shift+- | `ai:menu/~emDash` |
| 半角破折号 (N) | En Dash | 2, 25.33, 238, 23.33 | 灰显 | Alt+- | `ai:menu/~enDash` |
| 分隔线 | — | 2, 48.67, 238, 7.33 | — | — | — |
| 自由连字符 (D) | Discretionary Hyphen | 2, 56, 238, 23.33 | 灰显 | Shift+Ctrl+- | `ai:menu/~discretionaryHyphen` |

## 文字 ▸ 插入特殊字符 ▸ 引号 · 未选图稿

对应 AI-MENUTYPE-008。弹出起点 (806, 607.33)，外框 222.67 × 97.33。

| 中文 | 英文对照 | 左、上、宽、高 | 状态 | 快捷键提示 | 清单 ID |
|---|---|---|---|---|---|
| 左双引号 (D) | Left Double Quotation Mark | 2, 2, 218.67, 23.33 | 灰显 | Alt+[ | `ai:menu/~doubleLeftQuote` |
| 右双引号 (R) | Right Double Quotation Mark | 2, 25.33, 218.67, 23.33 | 灰显 | Alt+Shift+[ | `ai:menu/~doubleRightQuote` |
| 左单引号 (S) | Left Single Quotation Mark | 2, 48.67, 218.67, 23.33 | 灰显 | Alt+] | `ai:menu/~singleLeftQuote` |
| 右单引号 (Q) | Right Single Quotation Mark | 2, 72, 218.67, 23.33 | 灰显 | Alt+Shift+] | `ai:menu/~singleRightQuote` |

## 文字 ▸ 插入空白字符 · 未选图稿

对应 AI-MENUTYPE-009。弹出起点 (619.33, 584)，外框 262 × 135.33。

| 中文 | 英文对照 | 左、上、宽、高 | 状态 | 快捷键提示 | 清单 ID |
|---|---|---|---|---|---|
| 全角空格 (M) | Em Space | 2, 2, 258, 23.33 | 灰显 | Shift+Ctrl+M | `ai:menu/~emSpace` |
| 半角空格 (N) | En Space | 2, 25.33, 258, 23.33 | 灰显 | Shift+Ctrl+N | `ai:menu/~enSpace` |
| 分隔线 | — | 2, 48.67, 258, 7.33 | — | — | — |
| 不间断空格 | No-Break Space | 2, 56, 258, 23.33 | 灰显 | — | `ai:menu/#472` |
| 分隔线 | — | 2, 79.33, 258, 7.33 | — | — | — |
| 微间隔 (H) | Hair Space | 2, 86.67, 258, 23.33 | 灰显 | — | `ai:menu/~hairSpace` |
| 窄间隔 (T) | Thin Space | 2, 110, 258, 23.33 | 灰显 | Alt+Shift+Ctrl+M | `ai:menu/~thinSpace` |

## 文字 ▸ 插入分隔符 · 未选图稿

对应 AI-MENUTYPE-010。弹出起点 (619.33, 607.33)，外框 163.33 × 27.33。

| 中文 | 英文对照 | 左、上、宽、高 | 状态 | 快捷键提示 | 清单 ID |
|---|---|---|---|---|---|
| 强制换行符 (L) | Forced Line Break | 2, 2, 159.33, 23.33 | 灰显 | — | `ai:menu/~forcedLineBreak` |

## 文字 · 只选一个区域文字对象

对应 AI-MENUTYPE-011。弹出起点 (250, 26.67)，外框 373.33 × 716。

| 中文 | 英文对照 | 左、上、宽、高 | 状态 | 快捷键提示 | 清单 ID |
|---|---|---|---|---|---|
| Adobe Fonts 提供更多字体与功能... (D) | More Fonts and Features from Adobe Fonts... | 2, 2, 369.33, 23.33 | 可用 | — | `ai:menu/Browse Typekit Fonts Menu IllustratorUI` |
| 字体 (F) | Font | 2, 25.33, 369.33, 23.33 | 可用、子菜单 | — | — |
| 最近使用的字体 (R) | Recent Fonts | 2, 48.67, 369.33, 23.33 | 可用、子菜单 | — | — |
| 大小 (Z) | Size | 2, 72, 369.33, 23.33 | 可用、子菜单 | — | — |
| 分隔线 | — | 2, 95.33, 369.33, 7.33 | — | — | — |
| 字形 (G) | Glyphs | 2, 102.67, 369.33, 23.33 | 可用 | — | `ai:menu/alternate glyph palette plugin` |
| 分隔线 | — | 2, 126, 369.33, 7.33 | — | — | — |
| 转换为点状文字 (V) | Convert to Point Type | 2, 133.33, 369.33, 23.33 | 可用 | — | `ai:menu/point-area` |
| 区域文字选项... (A) | Area Type Options... | 2, 156.67, 369.33, 23.33 | 可用 | — | `ai:menu/area-type-options` |
| 路径文字 (P) | Type on a Path | 2, 180, 369.33, 23.33 | 灰显、子菜单 | — | — |
| 分隔线 | — | 2, 203.33, 369.33, 7.33 | — | — | — |
| 复合字体... (I) | Composite Fonts... | 2, 210.67, 369.33, 23.33 | 可用 | — | `ai:menu/#-2147483634` |
| 避头尾法则设置... (K) | Kinsoku Shori Settings... | 2, 234, 369.33, 23.33 | 可用 | — | `ai:menu/#-2147482999` |
| 标点挤压设置... (J) | Mojikumi Settings... | 2, 257.33, 369.33, 23.33 | 可用 | — | `ai:menu/#-2147483627` |
| 串接文本 (T) | Threaded Text | 2, 280.67, 369.33, 23.33 | 灰显、子菜单 | — | — |
| 分隔线 | — | 2, 304, 369.33, 7.33 | — | — | — |
| 适合标题 (H) | Fit Headline | 2, 311.33, 369.33, 23.33 | 灰显 | — | `ai:menu/fitHeadline` |
| 解决缺失字体... | Resolve Missing Fonts... | 2, 334.67, 369.33, 23.33 | 灰显 | — | `ai:menu/Adobe IllustratorUI Resolve Missing Font` |
| 查找/替换字体... (N) | Find/Replace Font... | 2, 358, 369.33, 23.33 | 可用 | — | `ai:menu/Adobe Illustrator Find Font Menu Item` |
| 更改大小写 (C) | Change Case | 2, 381.33, 369.33, 23.33 | 可用、子菜单 | — | — |
| 智能标点... (U) | Smart Punctuation... | 2, 404.67, 369.33, 23.33 | 可用 | — | `ai:menu/Adobe Illustrator Smart Punctuation Menu Item` |
| 创建轮廓 (O) | Create Outlines | 2, 428, 369.33, 23.33 | 可用 | Shift+Ctrl+O | `ai:menu/outline` |
| 视觉边距对齐方式 (M) | Optical Margin Alignment | 2, 451.33, 369.33, 23.33 | 可用 | — | `ai:menu/Adobe Optical Alignment Item` |
| Retype | Retype | 2, 474.67, 369.33, 23.33 | 灰显 | — | `ai:menu/#456` |
| 分隔线 | — | 2, 498, 369.33, 7.33 | — | — | — |
| 项目符号和编号 | Bullets and Numbering | 2, 505.33, 369.33, 23.33 | 可用、子菜单 | — | — |
| 分隔线 | — | 2, 528.67, 369.33, 7.33 | — | — | — |
| 插入特殊字符 (I) | Insert Special Character | 2, 536, 369.33, 23.33 | 可用、子菜单 | — | — |
| 插入空白字符 (W) | Insert White Space | 2, 559.33, 369.33, 23.33 | 可用、子菜单 | — | — |
| 插入分隔符 (B) | Insert Break Character | 2, 582.67, 369.33, 23.33 | 可用、子菜单 | — | — |
| 用占位符文本填充 | Fill with Placeholder Text | 2, 606, 369.33, 23.33 | 可用 | — | `ai:menu/#391` |
| 分隔线 | — | 2, 629.33, 369.33, 7.33 | — | — | — |
| 显示隐藏字符 (S) | Show Hidden Characters | 2, 636.67, 369.33, 23.33 | 可用 | Alt+Ctrl+I | `ai:menu/showHiddenChar` |
| 文字方向 (Y) | Type Orientation | 2, 660, 369.33, 23.33 | 可用、子菜单 | — | — |
| 分隔线 | — | 2, 683.33, 369.33, 7.33 | — | — | — |
| 旧版文本 (L) | Legacy Text | 2, 690.67, 369.33, 23.33 | 灰显、子菜单 | — | — |

## 文字 ▸ 文字方向 · 只选一个区域文字对象

对应 AI-MENUTYPE-012。弹出起点 (619.33, 684.67)，外框 130.67 × 50.67。

| 中文 | 英文对照 | 左、上、宽、高 | 状态 | 快捷键提示 | 清单 ID |
|---|---|---|---|---|---|
| 水平 (H) | Horizontal | 2, 2, 126.67, 23.33 | 可用、勾选 | — | `ai:menu/type-horizontal` |
| 垂直 (V) | Vertical | 2, 25.33, 126.67, 23.33 | 可用 | — | `ai:menu/type-vertical` |

## 文字 · 只选一个路径文字对象

对应 AI-MENUTYPE-013。弹出起点 (250, 26.67)，外框 373.33 × 716。

| 中文 | 英文对照 | 左、上、宽、高 | 状态 | 快捷键提示 | 清单 ID |
|---|---|---|---|---|---|
| Adobe Fonts 提供更多字体与功能... (D) | More Fonts and Features from Adobe Fonts... | 2, 2, 369.33, 23.33 | 可用 | — | `ai:menu/Browse Typekit Fonts Menu IllustratorUI` |
| 字体 (F) | Font | 2, 25.33, 369.33, 23.33 | 可用、子菜单 | — | — |
| 最近使用的字体 (R) | Recent Fonts | 2, 48.67, 369.33, 23.33 | 可用、子菜单 | — | — |
| 大小 (Z) | Size | 2, 72, 369.33, 23.33 | 可用、子菜单 | — | — |
| 分隔线 | — | 2, 95.33, 369.33, 7.33 | — | — | — |
| 字形 (G) | Glyphs | 2, 102.67, 369.33, 23.33 | 可用 | — | `ai:menu/alternate glyph palette plugin` |
| 分隔线 | — | 2, 126, 369.33, 7.33 | — | — | — |
| 类型转换 (V) | Convert Type | 2, 133.33, 369.33, 23.33 | 灰显 | — | `ai:menu/point-area` |
| 区域文字选项... (A) | Area Type Options... | 2, 156.67, 369.33, 23.33 | 灰显 | — | `ai:menu/area-type-options` |
| 路径文字 (P) | Type on a Path | 2, 180, 369.33, 23.33 | 可用、子菜单 | — | — |
| 分隔线 | — | 2, 203.33, 369.33, 7.33 | — | — | — |
| 复合字体... (I) | Composite Fonts... | 2, 210.67, 369.33, 23.33 | 可用 | — | `ai:menu/#-2147483634` |
| 避头尾法则设置... (K) | Kinsoku Shori Settings... | 2, 234, 369.33, 23.33 | 可用 | — | `ai:menu/#-2147482999` |
| 标点挤压设置... (J) | Mojikumi Settings... | 2, 257.33, 369.33, 23.33 | 可用 | — | `ai:menu/#-2147483627` |
| 串接文本 (T) | Threaded Text | 2, 280.67, 369.33, 23.33 | 灰显、子菜单 | — | — |
| 分隔线 | — | 2, 304, 369.33, 7.33 | — | — | — |
| 适合标题 (H) | Fit Headline | 2, 311.33, 369.33, 23.33 | 灰显 | — | `ai:menu/fitHeadline` |
| 解决缺失字体... | Resolve Missing Fonts... | 2, 334.67, 369.33, 23.33 | 灰显 | — | `ai:menu/Adobe IllustratorUI Resolve Missing Font` |
| 查找/替换字体... (N) | Find/Replace Font... | 2, 358, 369.33, 23.33 | 可用 | — | `ai:menu/Adobe Illustrator Find Font Menu Item` |
| 更改大小写 (C) | Change Case | 2, 381.33, 369.33, 23.33 | 可用、子菜单 | — | — |
| 智能标点... (U) | Smart Punctuation... | 2, 404.67, 369.33, 23.33 | 可用 | — | `ai:menu/Adobe Illustrator Smart Punctuation Menu Item` |
| 创建轮廓 (O) | Create Outlines | 2, 428, 369.33, 23.33 | 可用 | Shift+Ctrl+O | `ai:menu/outline` |
| 视觉边距对齐方式 (M) | Optical Margin Alignment | 2, 451.33, 369.33, 23.33 | 可用 | — | `ai:menu/Adobe Optical Alignment Item` |
| Retype | Retype | 2, 474.67, 369.33, 23.33 | 灰显 | — | `ai:menu/#456` |
| 分隔线 | — | 2, 498, 369.33, 7.33 | — | — | — |
| 项目符号和编号 | Bullets and Numbering | 2, 505.33, 369.33, 23.33 | 可用、子菜单 | — | — |
| 分隔线 | — | 2, 528.67, 369.33, 7.33 | — | — | — |
| 插入特殊字符 (I) | Insert Special Character | 2, 536, 369.33, 23.33 | 可用、子菜单 | — | — |
| 插入空白字符 (W) | Insert White Space | 2, 559.33, 369.33, 23.33 | 可用、子菜单 | — | — |
| 插入分隔符 (B) | Insert Break Character | 2, 582.67, 369.33, 23.33 | 可用、子菜单 | — | — |
| 用占位符文本填充 | Fill with Placeholder Text | 2, 606, 369.33, 23.33 | 可用 | — | `ai:menu/#391` |
| 分隔线 | — | 2, 629.33, 369.33, 7.33 | — | — | — |
| 显示隐藏字符 (S) | Show Hidden Characters | 2, 636.67, 369.33, 23.33 | 可用 | Alt+Ctrl+I | `ai:menu/showHiddenChar` |
| 文字方向 (Y) | Type Orientation | 2, 660, 369.33, 23.33 | 可用、子菜单 | — | — |
| 分隔线 | — | 2, 683.33, 369.33, 7.33 | — | — | — |
| 旧版文本 (L) | Legacy Text | 2, 690.67, 369.33, 23.33 | 灰显、子菜单 | — | — |

## 文字 ▸ 路径文字 · 只选一个路径文字对象

对应 AI-MENUTYPE-014。弹出起点 (619.33, 204.67)，外框 185.33 × 182。

| 中文 | 英文对照 | 左、上、宽、高 | 状态 | 快捷键提示 | 清单 ID |
|---|---|---|---|---|---|
| 彩虹效果 | Rainbow | 2, 2, 181.33, 23.33 | 可用、勾选 | — | `ai:menu/Rainbow` |
| 倾斜效果 | Skew | 2, 25.33, 181.33, 23.33 | 可用 | — | `ai:menu/Skew` |
| 3D 带状效果 | 3D Ribbon | 2, 48.67, 181.33, 23.33 | 可用 | — | `ai:menu/3D ribbon` |
| 阶梯效果 | Stair Step | 2, 72, 181.33, 23.33 | 可用 | — | `ai:menu/Stair Step` |
| 重力效果 | Gravity | 2, 95.33, 181.33, 23.33 | 可用 | — | `ai:menu/Gravity` |
| 分隔线 | — | 2, 118.67, 181.33, 7.33 | — | — | — |
| 路径文字选项... | Type on a Path Options... | 2, 126, 181.33, 23.33 | 可用 | — | `ai:menu/typeOnPathOptions` |
| 分隔线 | — | 2, 149.33, 181.33, 7.33 | — | — | — |
| 更新旧版路径文字 | Update Legacy Type on a Path | 2, 156.67, 181.33, 23.33 | 灰显 | — | `ai:menu/updateLegacyTOP` |

## 文字 · 选中两个独立区域文字对象

对应 AI-MENUTYPE-015。弹出起点 (250, 26.67)，外框 373.33 × 716。

| 中文 | 英文对照 | 左、上、宽、高 | 状态 | 快捷键提示 | 清单 ID |
|---|---|---|---|---|---|
| Adobe Fonts 提供更多字体与功能... (D) | More Fonts and Features from Adobe Fonts... | 2, 2, 369.33, 23.33 | 可用 | — | `ai:menu/Browse Typekit Fonts Menu IllustratorUI` |
| 字体 (F) | Font | 2, 25.33, 369.33, 23.33 | 可用、子菜单 | — | — |
| 最近使用的字体 (R) | Recent Fonts | 2, 48.67, 369.33, 23.33 | 可用、子菜单 | — | — |
| 大小 (Z) | Size | 2, 72, 369.33, 23.33 | 可用、子菜单 | — | — |
| 分隔线 | — | 2, 95.33, 369.33, 7.33 | — | — | — |
| 字形 (G) | Glyphs | 2, 102.67, 369.33, 23.33 | 可用 | — | `ai:menu/alternate glyph palette plugin` |
| 分隔线 | — | 2, 126, 369.33, 7.33 | — | — | — |
| 转换为点状文字 (V) | Convert to Point Type | 2, 133.33, 369.33, 23.33 | 可用 | — | `ai:menu/point-area` |
| 区域文字选项... (A) | Area Type Options... | 2, 156.67, 369.33, 23.33 | 可用 | — | `ai:menu/area-type-options` |
| 路径文字 (P) | Type on a Path | 2, 180, 369.33, 23.33 | 灰显、子菜单 | — | — |
| 分隔线 | — | 2, 203.33, 369.33, 7.33 | — | — | — |
| 复合字体... (I) | Composite Fonts... | 2, 210.67, 369.33, 23.33 | 可用 | — | `ai:menu/#-2147483634` |
| 避头尾法则设置... (K) | Kinsoku Shori Settings... | 2, 234, 369.33, 23.33 | 可用 | — | `ai:menu/#-2147482999` |
| 标点挤压设置... (J) | Mojikumi Settings... | 2, 257.33, 369.33, 23.33 | 可用 | — | `ai:menu/#-2147483627` |
| 串接文本 (T) | Threaded Text | 2, 280.67, 369.33, 23.33 | 可用、子菜单 | — | — |
| 分隔线 | — | 2, 304, 369.33, 7.33 | — | — | — |
| 适合标题 (H) | Fit Headline | 2, 311.33, 369.33, 23.33 | 灰显 | — | `ai:menu/fitHeadline` |
| 解决缺失字体... | Resolve Missing Fonts... | 2, 334.67, 369.33, 23.33 | 灰显 | — | `ai:menu/Adobe IllustratorUI Resolve Missing Font` |
| 查找/替换字体... (N) | Find/Replace Font... | 2, 358, 369.33, 23.33 | 可用 | — | `ai:menu/Adobe Illustrator Find Font Menu Item` |
| 更改大小写 (C) | Change Case | 2, 381.33, 369.33, 23.33 | 可用、子菜单 | — | — |
| 智能标点... (U) | Smart Punctuation... | 2, 404.67, 369.33, 23.33 | 可用 | — | `ai:menu/Adobe Illustrator Smart Punctuation Menu Item` |
| 创建轮廓 (O) | Create Outlines | 2, 428, 369.33, 23.33 | 可用 | Shift+Ctrl+O | `ai:menu/outline` |
| 视觉边距对齐方式 (M) | Optical Margin Alignment | 2, 451.33, 369.33, 23.33 | 可用 | — | `ai:menu/Adobe Optical Alignment Item` |
| Retype | Retype | 2, 474.67, 369.33, 23.33 | 灰显 | — | `ai:menu/#456` |
| 分隔线 | — | 2, 498, 369.33, 7.33 | — | — | — |
| 项目符号和编号 | Bullets and Numbering | 2, 505.33, 369.33, 23.33 | 可用、子菜单 | — | — |
| 分隔线 | — | 2, 528.67, 369.33, 7.33 | — | — | — |
| 插入特殊字符 (I) | Insert Special Character | 2, 536, 369.33, 23.33 | 可用、子菜单 | — | — |
| 插入空白字符 (W) | Insert White Space | 2, 559.33, 369.33, 23.33 | 可用、子菜单 | — | — |
| 插入分隔符 (B) | Insert Break Character | 2, 582.67, 369.33, 23.33 | 可用、子菜单 | — | — |
| 用占位符文本填充 | Fill with Placeholder Text | 2, 606, 369.33, 23.33 | 可用 | — | `ai:menu/#391` |
| 分隔线 | — | 2, 629.33, 369.33, 7.33 | — | — | — |
| 显示隐藏字符 (S) | Show Hidden Characters | 2, 636.67, 369.33, 23.33 | 可用 | Alt+Ctrl+I | `ai:menu/showHiddenChar` |
| 文字方向 (Y) | Type Orientation | 2, 660, 369.33, 23.33 | 可用、子菜单 | — | — |
| 分隔线 | — | 2, 683.33, 369.33, 7.33 | — | — | — |
| 旧版文本 (L) | Legacy Text | 2, 690.67, 369.33, 23.33 | 灰显、子菜单 | — | — |

## 文字 ▸ 串接文本 · 选中两个独立区域文字对象

对应 AI-MENUTYPE-016。弹出起点 (619.33, 305.33)，外框 181.33 × 74。

| 中文 | 英文对照 | 左、上、宽、高 | 状态 | 快捷键提示 | 清单 ID |
|---|---|---|---|---|---|
| 创建 (C) | Create | 2, 2, 177.33, 23.33 | 可用 | — | `ai:menu/threadTextCreate` |
| 释放所选文字 (R) | Release Selection | 2, 25.33, 177.33, 23.33 | 灰显 | — | `ai:menu/releaseThreadedTextSelection` |
| 移去串接文字 (M) | Remove Threading | 2, 48.67, 177.33, 23.33 | 灰显 | — | `ai:menu/removeThreading` |
