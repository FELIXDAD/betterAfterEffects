# 视图菜单（View）

Illustrator 2026 30.1.0（136R） · Windows 11 专业版 26200 x64 · 简体中文 · 3840 × 2160，150% · 2026-12-27

11 条实测，涉及 10 / 10 个菜单节点。已展开清单内本分支的全部菜单层级。本页记录展开和各行状态，未逐项执行菜单命令。

本次顶端为使用 CPU 查看和轮廓。旋转视图的 0 有勾。对齐点、智能参考线、对齐字形均有勾。与菜单清单中另一视图状态下的文字有出入，关联相应的切换命令。

## 实测条件

本地未保存的 1200 × 720 pt RGB 文档，画布 47.06%。测试层上有矩形、嵌套组和锁定或隐藏的路径。两矩形分别为红色 160 × 100 pt 和蓝色 100 × 140 pt，均无描边。

坐标和尺寸均为系统缩放 100% 的 px，由实测物理像素除以 1.5，保留至多两位小数。矩形为左、上、宽、高。各行矩形相对弹出菜单左上角。菜单起点和顶级点击坐标相对最大化主窗口左上角。画布缩放不影响界面读数。

- 系统菜单字体 Microsoft YaHei UI，Windows 在 144 dpi 下返回高度 18 物理 px，折合 12 px，字重 400。底色 #F9F9F9，主字 #000000，灰字 #9F9F9F，分隔线 #D7D7D7，外边 #E5E5E5。
- 每个窗口按弹出时的宽高记录。没有面板式拉宽或折叠把手。指针移到父行右边缘内 12 px，等待子菜单，再按 Esc 逐层退回。
- 中文来自本机界面。英文为对照译名，未切换语言实测。括号内字母是菜单访问键。表中的快捷键只读自实机菜单，未在本轮按键。† 表示这台电脑上被别的程序占用，没有真按过。
- [同名 JSON](menu-view.json) 按截图保存每行可见内容范围、控件矩形及状态。清单仅用于关联 ID。子菜单名、分隔线和动态库项目没有独立 ID，展开入口下的命令按行列出。

## 复测

| 编号 | 起始状态 | 操作 | 结果 | 本机截图 |
|---|---|---|---|---|
| AI-MENUVIEW-001 | 未选图稿 | 单击菜单栏 视图 (438, 16.67) | 外框 306 × 1062。共 40 行，灰显 3 行。 | menu-view.png |
| AI-MENUVIEW-002 | 未选图稿，视图 已打开 | 在父菜单内移到 屏幕模式 (292, 175.33)，悬停约 0.56 秒后检查 | 外框 209.33 × 74。共 3 行，灰显 0 行。 | menu-view-01.png |
| AI-MENUVIEW-003 | 未选图稿，视图 已打开 | 在父菜单内移到 校样设置 (292, 206)，悬停约 0.56 秒后检查 | 外框 346 × 189.33。共 7 行，灰显 0 行。 | menu-view-02.png |
| AI-MENUVIEW-004 | 未选图稿，视图 已打开 | 在父菜单内移到 旋转视图 (292, 360.67)，悬停约 0.56 秒后检查 | 外框 116.67 × 462。共 19 行，灰显 0 行。 | menu-view-03.png |
| AI-MENUVIEW-005 | 未选图稿，视图 已打开 | 在父菜单内移到 透视网格 (292, 670)，悬停约 0.56 秒后检查 | 外框 276 × 259.33。共 10 行，灰显 1 行。 | menu-view-04.png |
| AI-MENUVIEW-006 | 未选图稿，视图 ▸ 透视网格 已打开 | 在父菜单内移到 一点透视 (262, 168)，悬停约 0.56 秒后检查 | 外框 174.67 × 27.33。共 1 行，灰显 0 行。 | menu-view-04-01.png |
| AI-MENUVIEW-007 | 未选图稿，视图 ▸ 透视网格 已打开 | 在父菜单内移到 两点透视 (262, 191.33)，悬停约 0.56 秒后检查 | 外框 174.67 × 27.33。共 1 行，灰显 0 行。 | menu-view-04-02.png |
| AI-MENUVIEW-008 | 未选图稿，视图 ▸ 透视网格 已打开 | 在父菜单内移到 三点透视 (262, 214.67)，悬停约 0.56 秒后检查 | 外框 174.67 × 27.33。共 1 行，灰显 0 行。 | menu-view-04-03.png |
| AI-MENUVIEW-009 | 未选图稿，视图 已打开 | 在父菜单内移到 标尺 (292, 778)，悬停约 0.56 秒后检查 | 外框 255.33 × 81.33。共 3 行，灰显 0 行。 | menu-view-05.png |
| AI-MENUVIEW-010 | 未选图稿，视图 已打开 | 在父菜单内移到 参考线 (292, 832)，悬停约 0.56 秒后检查 | 外框 234.67 × 120.67。共 5 行，灰显 3 行。 | menu-view-06.png |
| AI-MENUVIEW-011 | 已选两个矩形 | 单击菜单栏 视图 (438, 16.67) | 外框 306 × 1062。共 40 行，灰显 3 行。勾选、灰显和名称均未见变化。 | menu-view-ab.png |

## 视图 · 未选图稿

对应 AI-MENUVIEW-001。弹出起点 (413.33, 26.67)，外框 306 × 1062。

| 中文 | 英文对照 | 左、上、宽、高 | 状态 | 快捷键提示 | 清单 ID |
|---|---|---|---|---|---|
| 使用 CPU 查看 (V) | Preview on CPU | 2, 2, 302, 23.33 | 可用 | Ctrl+E | `ai:menu/OpenGLCompositorPreview` |
| 轮廓 (O) | Outline | 2, 25.33, 302, 23.33 | 可用 | Ctrl+Y | `ai:menu/preview` |
| 分隔线 | — | 2, 48.67, 302, 7.33 | — | — | — |
| 叠印预览 (V) | Overprint Preview | 2, 56, 302, 23.33 | 可用 | Alt+Shift+Ctrl+Y | `ai:menu/ink` |
| 像素预览 (X) | Pixel Preview | 2, 79.33, 302, 23.33 | 可用 | Alt+Ctrl+Y | `ai:menu/raster` |
| 裁切视图 (M) | Trim View | 2, 102.67, 302, 23.33 | 可用 | — | `ai:menu/#396` |
| 分隔线 | — | 2, 126, 302, 7.33 | — | — | — |
| 显示文稿模式 (S) | Presentation Mode | 2, 133.33, 302, 23.33 | 可用 | — | `ai:menu/#397` |
| 分隔线 | — | 2, 156.67, 302, 7.33 | — | — | — |
| 屏幕模式 | Screen Mode | 2, 164, 302, 23.33 | 可用、子菜单 | — | — |
| 分隔线 | — | 2, 187.33, 302, 7.33 | — | — | — |
| 校样设置 (F) | Proof Setup | 2, 194.67, 302, 23.33 | 可用、子菜单 | — | — |
| 校样颜色 (C) | Proof Colors | 2, 218, 302, 23.33 | 可用 | — | `ai:menu/proofColors` |
| 分隔线 | — | 2, 241.33, 302, 7.33 | — | — | — |
| 放大 (Z) | Zoom In | 2, 248.67, 302, 23.33 | 可用 | Ctrl++ | `ai:menu/zoomin` |
| 缩小 (M) | Zoom Out | 2, 272, 302, 23.33 | 可用 | Ctrl+- | `ai:menu/zoomout` |
| 画板适合窗口大小 (W) | Fit Artboard in Window | 2, 295.33, 302, 23.33 | 可用 | Ctrl+0 | `ai:menu/fitin` |
| 全部适合窗口大小 (L) | Fit All in Window | 2, 318.67, 302, 23.33 | 可用 | Alt+Ctrl+0 | `ai:menu/fitall` |
| 分隔线 | — | 2, 342, 302, 7.33 | — | — | — |
| 旋转视图 | Rotate View | 2, 349.33, 302, 23.33 | 可用、子菜单 | — | — |
| 重置旋转视图 | Reset Rotate View | 2, 372.67, 302, 23.33 | 灰显 | Shift+Ctrl+1 | `ai:menu/resetRotationView` |
| 针对所选对象旋转视图 | Rotate View to Selection | 2, 396, 302, 23.33 | 灰显 | — | `ai:menu/#415` |
| 分隔线 | — | 2, 419.33, 302, 7.33 | — | — | — |
| 显示切片 (S) | Show Slices | 2, 426.67, 302, 23.33 | 可用 | — | `ai:menu/AISlice Feedback Menu` |
| 锁定切片 (K) | Lock Slices | 2, 450, 302, 23.33 | 可用 | — | `ai:menu/AISlice Lock Menu` |
| 隐藏定界框 (J) | Hide Bounding Box | 2, 473.33, 302, 23.33 | 可用 | Shift+Ctrl+B † | `ai:menu/AI Bounding Box Toggle` |
| 显示透明度网格 (Y) | Show Transparency Grid | 2, 496.67, 302, 23.33 | 可用 | Shift+Ctrl+D | `ai:menu/TransparencyGrid Menu Item` |
| 分隔线 | — | 2, 520, 302, 7.33 | — | — | — |
| 实际大小 (E) | Actual Size | 2, 527.33, 302, 23.33 | 可用 | Ctrl+1 | `ai:menu/actualsize` |
| 显示实时上色间隙 | Show Live Paint Gaps | 2, 550.67, 302, 23.33 | 可用 | — | `ai:menu/Show Gaps Planet X` |
| 分隔线 | — | 2, 574, 302, 7.33 | — | — | — |
| 隐藏渐变批注者 | Hide Gradient Annotator | 2, 581.33, 302, 23.33 | 可用 | Alt+Ctrl+G | `ai:menu/Gradient Feedback` |
| 隐藏边角构件 (W) | Hide Corner Widget | 2, 604.67, 302, 23.33 | 可用 | — | `ai:menu/Live Corner Annotator` |
| 隐藏边缘 (D) | Hide Edges | 2, 628, 302, 23.33 | 可用 | Ctrl+H | `ai:menu/edge` |
| 分隔线 | — | 2, 651.33, 302, 7.33 | — | — | — |
| 透视网格 (P) | Perspective Grid | 2, 658.67, 302, 23.33 | 可用、子菜单 | — | — |
| 隐藏画板 (B) | Hide Artboards | 2, 682, 302, 23.33 | 可用 | Shift+Ctrl+H | `ai:menu/artboard` |
| 显示打印拼贴 (T) | Show Print Tiling | 2, 705.33, 302, 23.33 | 可用 | — | `ai:menu/pagetiling` |
| 分隔线 | — | 2, 728.67, 302, 7.33 | — | — | — |
| 隐藏模板 (L) | Hide Template | 2, 736, 302, 23.33 | 灰显 | Shift+Ctrl+W † | `ai:menu/showtemplate` |
| 分隔线 | — | 2, 759.33, 302, 7.33 | — | — | — |
| 标尺 (R) | Rulers | 2, 766.67, 302, 23.33 | 可用、子菜单 | — | — |
| 隐藏文本串接 (H) | Hide Text Threads | 2, 790, 302, 23.33 | 可用 | Shift+Ctrl+Y | `ai:menu/textthreads` |
| 分隔线 | — | 2, 813.33, 302, 7.33 | — | — | — |
| 参考线 (U) | Guides | 2, 820.67, 302, 23.33 | 可用、子菜单 | — | — |
| 显示网格 (G) | Show Grid | 2, 844, 302, 23.33 | 可用 | Ctrl+" | `ai:menu/showgrid` |
| 分隔线 | — | 2, 867.33, 302, 7.33 | — | — | — |
| 对齐网格 | Snap to Grid | 2, 874.67, 302, 23.33 | 可用 | Shift+Ctrl+" | `ai:menu/snapgrid` |
| 对齐像素 (S) | Snap to Pixel | 2, 898, 302, 23.33 | 可用 | — | `ai:menu/#353` |
| 分隔线 | — | 2, 921.33, 302, 7.33 | — | — | — |
| 对齐点 (N) | Snap to Point | 2, 928.67, 302, 23.33 | 可用、勾选 | Alt+Ctrl+" | `ai:menu/snappoint` |
| 分隔线 | — | 2, 952, 302, 7.33 | — | — | — |
| 智能参考线 | Smart Guides | 2, 959.33, 302, 23.33 | 可用、勾选 | Ctrl+U | `ai:menu/Snapomatic on-off menu item` |
| 对齐字形 | Snap to Glyph | 2, 982.67, 302, 23.33 | 可用、勾选 | — | `ai:menu/#411` |
| 分隔线 | — | 2, 1006, 302, 7.33 | — | — | — |
| 新建视图... (I) | New View... | 2, 1013.33, 302, 23.33 | 可用 | — | `ai:menu/newview` |
| 编辑视图... | Edit Views... | 2, 1036.67, 302, 23.33 | 可用 | — | `ai:menu/editview` |

## 视图 ▸ 屏幕模式 · 未选图稿

对应 AI-MENUVIEW-002。弹出起点 (715.33, 188.67)，外框 209.33 × 74。

| 中文 | 英文对照 | 左、上、宽、高 | 状态 | 快捷键提示 | 清单 ID |
|---|---|---|---|---|---|
| 正常屏幕模式 | Normal Screen Mode | 2, 2, 205.33, 23.33 | 可用、勾选 | — | `ai:menu/#404` |
| 带有菜单栏的全屏模式 | Full Screen Mode with Menu Bar | 2, 25.33, 205.33, 23.33 | 可用 | — | `ai:menu/#405` |
| 全屏模式 | Full Screen Mode | 2, 48.67, 205.33, 23.33 | 可用 | — | `ai:menu/#406` |

## 视图 ▸ 校样设置 · 未选图稿

对应 AI-MENUVIEW-003。弹出起点 (715.33, 219.33)，外框 346 × 189.33。

| 中文 | 英文对照 | 左、上、宽、高 | 状态 | 快捷键提示 | 清单 ID |
|---|---|---|---|---|---|
| 工作中的 CMYK，后接配置名 (W) | Current CMYK Profile | 2, 2, 342, 23.33 | 可用、勾选 | — | `ai:menu/proof-document` |
| 分隔线 | — | 2, 25.33, 342, 7.33 | — | — | — |
| 旧版 Macintosh RGB（灰度系数 1.8） (L) | Legacy Macintosh RGB (Gamma 1.8) | 2, 32.67, 342, 23.33 | 可用 | — | `ai:menu/proof-mac-rgb` |
| Internet 标准 RGB (sRGB) (I) | Internet Standard RGB (sRGB) | 2, 56, 342, 23.33 | 可用 | — | `ai:menu/proof-win-rgb` |
| 显示器 RGB (R) | Monitor RGB | 2, 79.33, 342, 23.33 | 可用 | — | `ai:menu/proof-monitor-rgb` |
| 分隔线 | — | 2, 102.67, 342, 7.33 | — | — | — |
| 色盲 - 红色色盲类型 | Color Blindness – Protanopia-type | 2, 110, 342, 23.33 | 可用 | — | `ai:menu/proof-colorblindp` |
| 色盲 - 绿色色盲类型 | Color Blindness – Deuteranopia-type | 2, 133.33, 342, 23.33 | 可用 | — | `ai:menu/proof-colorblindd` |
| 分隔线 | — | 2, 156.67, 342, 7.33 | — | — | — |
| 自定... (C) | Customize... | 2, 164, 342, 23.33 | 可用 | — | `ai:menu/proof-custom` |

## 视图 ▸ 旋转视图 · 未选图稿

对应 AI-MENUVIEW-004。弹出起点 (715.33, 374)，外框 116.67 × 462。

| 中文 | 英文对照 | 左、上、宽、高 | 状态 | 快捷键提示 | 清单 ID |
|---|---|---|---|---|---|
| 180 | 180 | 2, 2, 112.67, 23.33 | 可用 | — | `ai:menu/#417` |
| 150 | 150 | 2, 25.33, 112.67, 23.33 | 可用 | — | `ai:menu/#418` |
| 135 | 135 | 2, 48.67, 112.67, 23.33 | 可用 | — | `ai:menu/#419` |
| 120 | 120 | 2, 72, 112.67, 23.33 | 可用 | — | `ai:menu/#420` |
| 90 | 90 | 2, 95.33, 112.67, 23.33 | 可用 | — | `ai:menu/#421` |
| 60 | 60 | 2, 118.67, 112.67, 23.33 | 可用 | — | `ai:menu/#422` |
| 45 | 45 | 2, 142, 112.67, 23.33 | 可用 | — | `ai:menu/#423` |
| 30 | 30 | 2, 165.33, 112.67, 23.33 | 可用 | — | `ai:menu/#424` |
| 15 | 15 | 2, 188.67, 112.67, 23.33 | 可用 | — | `ai:menu/#425` |
| 分隔线 | — | 2, 212, 112.67, 7.33 | — | — | — |
| 0 | 0 | 2, 219.33, 112.67, 23.33 | 可用、勾选 | — | `ai:menu/#426` |
| 分隔线 | — | 2, 242.67, 112.67, 7.33 | — | — | — |
| -15 | -15 | 2, 250, 112.67, 23.33 | 可用 | — | `ai:menu/#427` |
| -30 | -30 | 2, 273.33, 112.67, 23.33 | 可用 | — | `ai:menu/#428` |
| -45 | -45 | 2, 296.67, 112.67, 23.33 | 可用 | — | `ai:menu/#429` |
| -60 | -60 | 2, 320, 112.67, 23.33 | 可用 | — | `ai:menu/#430` |
| -90 | -90 | 2, 343.33, 112.67, 23.33 | 可用 | — | `ai:menu/#431` |
| -120 | -120 | 2, 366.67, 112.67, 23.33 | 可用 | — | `ai:menu/#432` |
| -135 | -135 | 2, 390, 112.67, 23.33 | 可用 | — | `ai:menu/#433` |
| -150 | -150 | 2, 413.33, 112.67, 23.33 | 可用 | — | `ai:menu/#434` |
| -180 | -180 | 2, 436.67, 112.67, 23.33 | 可用 | — | `ai:menu/#435` |

## 视图 ▸ 透视网格 · 未选图稿

对应 AI-MENUVIEW-005。弹出起点 (715.33, 683.33)，外框 276 × 259.33。

| 中文 | 英文对照 | 左、上、宽、高 | 状态 | 快捷键提示 | 清单 ID |
|---|---|---|---|---|---|
| 显示网格 (G) | Show Grid | 2, 2, 272, 23.33 | 可用 | Shift+Ctrl+I | `ai:menu/Show Perspective Grid` |
| 显示标尺 (R) | Show Rulers | 2, 25.33, 272, 23.33 | 可用 | — | `ai:menu/Show Ruler` |
| 对齐网格 (N) | Snap to Grid | 2, 48.67, 272, 23.33 | 可用、勾选 | — | `ai:menu/Snap to Grid` |
| 锁定网格 (K) | Lock Grid | 2, 72, 272, 23.33 | 可用 | — | `ai:menu/Lock Perspective Grid` |
| 锁定站点 (S) | Lock Station Point | 2, 95.33, 272, 23.33 | 可用 | — | `ai:menu/Lock Station Point` |
| 分隔线 | — | 2, 118.67, 272, 7.33 | — | — | — |
| 定义网格... (D) | Define Grid... | 2, 126, 272, 23.33 | 可用 | — | `ai:menu/Define Perspective Grid` |
| 分隔线 | — | 2, 149.33, 272, 7.33 | — | — | — |
| 一点透视 (O) | One Point Perspective | 2, 156.67, 272, 23.33 | 可用、子菜单 | — | — |
| 两点透视 (T) | Two Point Perspective | 2, 180, 272, 23.33 | 可用、子菜单 | — | — |
| 三点透视 (H) | Three Point Perspective | 2, 203.33, 272, 23.33 | 可用、子菜单 | — | — |
| 分隔线 | — | 2, 226.67, 272, 7.33 | — | — | — |
| 将网格存储为预设... (P) | Save Grid as Preset... | 2, 234, 272, 23.33 | 灰显 | — | `ai:menu/Save Perspective Grid as Preset` |

## 视图 ▸ 透视网格 ▸ 一点透视 · 未选图稿

对应 AI-MENUVIEW-006。弹出起点 (987.33, 838)，外框 174.67 × 27.33。

| 中文 | 英文对照 | 左、上、宽、高 | 状态 | 快捷键提示 | 清单 ID |
|---|---|---|---|---|---|
| [一点-正常视图] | One Point – Normal View | 2, 2, 170.67, 23.33 | 可用 | — | `ai:menu/XOnePointX[1P-Normal View]` |

## 视图 ▸ 透视网格 ▸ 两点透视 · 未选图稿

对应 AI-MENUVIEW-007。弹出起点 (987.33, 861.33)，外框 174.67 × 27.33。

| 中文 | 英文对照 | 左、上、宽、高 | 状态 | 快捷键提示 | 清单 ID |
|---|---|---|---|---|---|
| [两点-正常视图] | Two Point – Normal View | 2, 2, 170.67, 23.33 | 可用 | — | `ai:menu/XTwoPointX[2P-Normal View]` |

## 视图 ▸ 透视网格 ▸ 三点透视 · 未选图稿

对应 AI-MENUVIEW-008。弹出起点 (987.33, 884.67)，外框 174.67 × 27.33。

| 中文 | 英文对照 | 左、上、宽、高 | 状态 | 快捷键提示 | 清单 ID |
|---|---|---|---|---|---|
| [三点-正常视图] | Three Point – Normal View | 2, 2, 170.67, 23.33 | 可用 | — | `ai:menu/XThreePointX[3P-Normal View]` |

## 视图 ▸ 标尺 · 未选图稿

对应 AI-MENUVIEW-009。弹出起点 (715.33, 791.33)，外框 255.33 × 81.33。

| 中文 | 英文对照 | 左、上、宽、高 | 状态 | 快捷键提示 | 清单 ID |
|---|---|---|---|---|---|
| 显示标尺 (S) | Show Rulers | 2, 2, 251.33, 23.33 | 可用 | Ctrl+R | `ai:menu/ruler` |
| 更改为画板标尺 (C) | Change to Artboard Rulers | 2, 25.33, 251.33, 23.33 | 可用 | Alt+Ctrl+R | `ai:menu/rulerCoordinateSystem` |
| 分隔线 | — | 2, 48.67, 251.33, 7.33 | — | — | — |
| 显示视频标尺 (V) | Show Video Rulers | 2, 56, 251.33, 23.33 | 可用 | — | `ai:menu/videoruler` |

## 视图 ▸ 参考线 · 未选图稿

对应 AI-MENUVIEW-010。弹出起点 (715.33, 845.33)，外框 234.67 × 120.67。

| 中文 | 英文对照 | 左、上、宽、高 | 状态 | 快捷键提示 | 清单 ID |
|---|---|---|---|---|---|
| 隐藏参考线 (U) | Hide Guides | 2, 2, 230.67, 23.33 | 可用 | Ctrl+; | `ai:menu/showguide` |
| 锁定参考线 (K) | Lock Guides | 2, 25.33, 230.67, 23.33 | 可用 | Alt+Ctrl+; | `ai:menu/lockguide` |
| 建立参考线 (M) | Make Guides | 2, 48.67, 230.67, 23.33 | 灰显 | Ctrl+5 | `ai:menu/makeguide` |
| 释放参考线 (L) | Release Guides | 2, 72, 230.67, 23.33 | 灰显 | Alt+Ctrl+5 | `ai:menu/releaseguide` |
| 清除参考线 (C) | Clear Guides | 2, 95.33, 230.67, 23.33 | 灰显 | — | `ai:menu/clearguide` |

## 视图 · 已选两个矩形

对应 AI-MENUVIEW-011。弹出起点 (413.33, 26.67)，外框 306 × 1062。

| 中文 | 英文对照 | 左、上、宽、高 | 状态 | 快捷键提示 | 清单 ID |
|---|---|---|---|---|---|
| 使用 CPU 查看 (V) | Preview on CPU | 2, 2, 302, 23.33 | 可用 | Ctrl+E | `ai:menu/OpenGLCompositorPreview` |
| 轮廓 (O) | Outline | 2, 25.33, 302, 23.33 | 可用 | Ctrl+Y | `ai:menu/preview` |
| 分隔线 | — | 2, 48.67, 302, 7.33 | — | — | — |
| 叠印预览 (V) | Overprint Preview | 2, 56, 302, 23.33 | 可用 | Alt+Shift+Ctrl+Y | `ai:menu/ink` |
| 像素预览 (X) | Pixel Preview | 2, 79.33, 302, 23.33 | 可用 | Alt+Ctrl+Y | `ai:menu/raster` |
| 裁切视图 (M) | Trim View | 2, 102.67, 302, 23.33 | 可用 | — | `ai:menu/#396` |
| 分隔线 | — | 2, 126, 302, 7.33 | — | — | — |
| 显示文稿模式 (S) | Presentation Mode | 2, 133.33, 302, 23.33 | 可用 | — | `ai:menu/#397` |
| 分隔线 | — | 2, 156.67, 302, 7.33 | — | — | — |
| 屏幕模式 | Screen Mode | 2, 164, 302, 23.33 | 可用、子菜单 | — | — |
| 分隔线 | — | 2, 187.33, 302, 7.33 | — | — | — |
| 校样设置 (F) | Proof Setup | 2, 194.67, 302, 23.33 | 可用、子菜单 | — | — |
| 校样颜色 (C) | Proof Colors | 2, 218, 302, 23.33 | 可用 | — | `ai:menu/proofColors` |
| 分隔线 | — | 2, 241.33, 302, 7.33 | — | — | — |
| 放大 (Z) | Zoom In | 2, 248.67, 302, 23.33 | 可用 | Ctrl++ | `ai:menu/zoomin` |
| 缩小 (M) | Zoom Out | 2, 272, 302, 23.33 | 可用 | Ctrl+- | `ai:menu/zoomout` |
| 画板适合窗口大小 (W) | Fit Artboard in Window | 2, 295.33, 302, 23.33 | 可用 | Ctrl+0 | `ai:menu/fitin` |
| 全部适合窗口大小 (L) | Fit All in Window | 2, 318.67, 302, 23.33 | 可用 | Alt+Ctrl+0 | `ai:menu/fitall` |
| 分隔线 | — | 2, 342, 302, 7.33 | — | — | — |
| 旋转视图 | Rotate View | 2, 349.33, 302, 23.33 | 可用、子菜单 | — | — |
| 重置旋转视图 | Reset Rotate View | 2, 372.67, 302, 23.33 | 灰显 | Shift+Ctrl+1 | `ai:menu/resetRotationView` |
| 针对所选对象旋转视图 | Rotate View to Selection | 2, 396, 302, 23.33 | 灰显 | — | `ai:menu/#415` |
| 分隔线 | — | 2, 419.33, 302, 7.33 | — | — | — |
| 显示切片 (S) | Show Slices | 2, 426.67, 302, 23.33 | 可用 | — | `ai:menu/AISlice Feedback Menu` |
| 锁定切片 (K) | Lock Slices | 2, 450, 302, 23.33 | 可用 | — | `ai:menu/AISlice Lock Menu` |
| 隐藏定界框 (J) | Hide Bounding Box | 2, 473.33, 302, 23.33 | 可用 | Shift+Ctrl+B † | `ai:menu/AI Bounding Box Toggle` |
| 显示透明度网格 (Y) | Show Transparency Grid | 2, 496.67, 302, 23.33 | 可用 | Shift+Ctrl+D | `ai:menu/TransparencyGrid Menu Item` |
| 分隔线 | — | 2, 520, 302, 7.33 | — | — | — |
| 实际大小 (E) | Actual Size | 2, 527.33, 302, 23.33 | 可用 | Ctrl+1 | `ai:menu/actualsize` |
| 显示实时上色间隙 | Show Live Paint Gaps | 2, 550.67, 302, 23.33 | 可用 | — | `ai:menu/Show Gaps Planet X` |
| 分隔线 | — | 2, 574, 302, 7.33 | — | — | — |
| 隐藏渐变批注者 | Hide Gradient Annotator | 2, 581.33, 302, 23.33 | 可用 | Alt+Ctrl+G | `ai:menu/Gradient Feedback` |
| 隐藏边角构件 (W) | Hide Corner Widget | 2, 604.67, 302, 23.33 | 可用 | — | `ai:menu/Live Corner Annotator` |
| 隐藏边缘 (D) | Hide Edges | 2, 628, 302, 23.33 | 可用 | Ctrl+H | `ai:menu/edge` |
| 分隔线 | — | 2, 651.33, 302, 7.33 | — | — | — |
| 透视网格 (P) | Perspective Grid | 2, 658.67, 302, 23.33 | 可用、子菜单 | — | — |
| 隐藏画板 (B) | Hide Artboards | 2, 682, 302, 23.33 | 可用 | Shift+Ctrl+H | `ai:menu/artboard` |
| 显示打印拼贴 (T) | Show Print Tiling | 2, 705.33, 302, 23.33 | 可用 | — | `ai:menu/pagetiling` |
| 分隔线 | — | 2, 728.67, 302, 7.33 | — | — | — |
| 隐藏模板 (L) | Hide Template | 2, 736, 302, 23.33 | 灰显 | Shift+Ctrl+W † | `ai:menu/showtemplate` |
| 分隔线 | — | 2, 759.33, 302, 7.33 | — | — | — |
| 标尺 (R) | Rulers | 2, 766.67, 302, 23.33 | 可用、子菜单 | — | — |
| 隐藏文本串接 (H) | Hide Text Threads | 2, 790, 302, 23.33 | 可用 | Shift+Ctrl+Y | `ai:menu/textthreads` |
| 分隔线 | — | 2, 813.33, 302, 7.33 | — | — | — |
| 参考线 (U) | Guides | 2, 820.67, 302, 23.33 | 可用、子菜单 | — | — |
| 显示网格 (G) | Show Grid | 2, 844, 302, 23.33 | 可用 | Ctrl+" | `ai:menu/showgrid` |
| 分隔线 | — | 2, 867.33, 302, 7.33 | — | — | — |
| 对齐网格 | Snap to Grid | 2, 874.67, 302, 23.33 | 可用 | Shift+Ctrl+" | `ai:menu/snapgrid` |
| 对齐像素 (S) | Snap to Pixel | 2, 898, 302, 23.33 | 可用 | — | `ai:menu/#353` |
| 分隔线 | — | 2, 921.33, 302, 7.33 | — | — | — |
| 对齐点 (N) | Snap to Point | 2, 928.67, 302, 23.33 | 可用、勾选 | Alt+Ctrl+" | `ai:menu/snappoint` |
| 分隔线 | — | 2, 952, 302, 7.33 | — | — | — |
| 智能参考线 | Smart Guides | 2, 959.33, 302, 23.33 | 可用、勾选 | Ctrl+U | `ai:menu/Snapomatic on-off menu item` |
| 对齐字形 | Snap to Glyph | 2, 982.67, 302, 23.33 | 可用、勾选 | — | `ai:menu/#411` |
| 分隔线 | — | 2, 1006, 302, 7.33 | — | — | — |
| 新建视图... (I) | New View... | 2, 1013.33, 302, 23.33 | 可用 | — | `ai:menu/newview` |
| 编辑视图... | Edit Views... | 2, 1036.67, 302, 23.33 | 可用 | — | `ai:menu/editview` |
