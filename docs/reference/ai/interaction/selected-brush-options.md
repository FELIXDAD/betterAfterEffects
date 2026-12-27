# 描边选项（书法画笔）（Stroke Options · Calligraphic Brush）

Illustrator 2026 30.1.0（136R） · Windows 11 专业版 26200 x64 · 简体中文 · 3840 × 2160，150% · 2026-12-27

4 条记录。已测打开、布局和退出。应用画笔的撤销已测，未测修改描边参数后提交。 取可见边界，精度约 1 px。未测确认、非法输入和键盘焦点。

坐标和尺寸均为系统缩放 100% 的 px，由实测物理像素除以 1.5，保留至多两位小数。矩形为左、上、宽、高。以各截图左上角为原点。画布缩放不影响界面读数。 [结构化数据](selected-brush-options.json) 逐状态列出原生文本框和可见内容分组。可见内容为像素边界，点击热区另测。

## 复测

| 编号 | 起始状态 | 操作 | 结果 | 清单 ID |
|---|---|---|---|---|
| AI-BRUSHSTROKE-001 | 1200 × 720 pt RGB，画布 47.06%。选中无填色、黑描边矩形，160 × 100 pt | 在画笔浮窗 (22.67, 60) 单击第一支圆形画笔 | 首枚缩览图外有深框，面板菜单中所选对象的选项和画笔选项均亮。几何框未变，编辑菜单显示还原应用书法画笔。 | `ai:panel/Adobe BrushManager Menu Item`、`ai:menu/Adobe BrushManager Menu Item`、`ai:menu/undo` |
| AI-BRUSHSTROKE-002 | 保持矩形选中 | 点画笔面板菜单中的所选对象的选项 | 标题为描边选项(书法画笔)。角度 0° 全选，预览未勾选。 | `ai:panel/Adobe BrushManager Menu Item`、`ai:menu/Adobe BrushManager Menu Item` |
| AI-BRUSHSTROKE-003 | 窗口打开 | 按 Esc | 回到文档，矩形仍选中。 | `ai:panel/Adobe BrushManager Menu Item`、`ai:menu/Adobe BrushManager Menu Item` |
| AI-BRUSHSTROKE-004 | 关闭画笔选项卡组后 | 按 Ctrl+Z 一次 | 编辑菜单变为重做应用书法画笔。矩形四点位置都没动。 | `ai:panel/Adobe BrushManager Menu Item`、`ai:menu/Adobe BrushManager Menu Item`、`ai:menu/undo`、`ai:menu/redo` |

子控件没有单列清单 ID。

## 外观

| 状态 | 宽 × 高 | 本机截图名 | 原生字段字体高度 |
|---|---|---|---|
| 打开 | 518 × 364.67 | selected-brush-options.png | 13.33 |

### 布局

- 面板入口见[画笔](brushes.md)，选中后见本机 brushes-applied.png。子命令没有独立 ID。
- 与[画笔选项](brush-options.md)对照，编辑所选对象时没有画笔名称，底行多出预览框。窗口宽度相同，高度减少约 42.67。三行变量框都灰显，行中心距约 43。
- 未见调整大小样式。标题栏高 30。
- 原生编辑区字体为宋体。常见色为#323232、#FFFFFF、#F3F3F3、#393939、#2A2A2A、#262626。自绘标签的确切字号没看清。

### 打开

英文为对照译名。截图和控件读数来自简体中文版。

| 控件 | 英文对照 | 左、上、宽、高 | 打开时 |
|---|---|---|---|
| 笔尖方向与形状 | Tip orientation and shape | 118.67, 77.33, 72, 72 | 正圆，轴线向右 |
| 笔尖预览 | Tip preview | 200.67, 78, 199.33, 72 | 一黑两灰的三点示意 |
| 角度滑块 | Angle slider | 82, 176, 124, 13.33 | 居中 |
| 角度 | Angle | 211.33, 172, 52, 21.33 | 0°，全选 |
| 角度控制 | Angle control | 273.33, 172, 77.33, 21.33 | 固定 |
| 角度变量 | Angle variation | 418.67, 172, 76.67, 21.33 | 0°，灰显 |
| 圆度滑块 | Roundness slider | 82, 219.33, 124, 13.33 | 最右 |
| 圆度 | Roundness | 211.33, 215.33, 52, 21.33 | 100% |
| 圆度控制 | Roundness control | 273.33, 215.33, 77.33, 21.33 | 固定 |
| 圆度变量 | Roundness variation | 418.67, 215.33, 76.67, 21.33 | 0%，灰显 |
| 大小滑块 | Size slider | 82, 262, 124, 13.33 | 靠左 |
| 大小 | Size | 211.33, 258, 52, 21.33 | 3 pt |
| 大小控制 | Size control | 273.33, 258, 77.33, 21.33 | 固定 |
| 大小变量 | Size variation | 418.67, 258, 76.67, 21.33 | 0 pt，灰显 |
| 预览 | Preview | 23.33, 307.33, 12, 12 | 未选 |
| 确定 | OK | 307.33, 301.33, 92.67, 26 | 粗框 |
| 取消 | Cancel | 404, 301.33, 92.67, 26 | 可用 |
