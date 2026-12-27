# 图形属性 / Graphics Properties

Premiere 26.0.2.2 · Windows 11 x64 · 简体中文 · 2026-12-27。外观实测 4 项。各菜单只展开后按 Esc 返回。未改设置。

各项关联 「pr:panel/properties」、「pr:menu/graphics-and-titles.new-layer.text」。详见 [properties-graphic-appearance-options.json](properties-graphic-appearance-options.json)。

## 布局

描边样式在上，背景样式在下。外观面板中描边和背景均未勾选，此处三个下拉框仍能打开。线段连接默认斜接连接，线段端点默认平头端点。斜接限制以蓝字显示 2.5。填充模式默认所有线段。

标题栏约高 30，标题栏底色 #F3F3F3，正文 #1D1D1D。普通正文汉字墨高约 11.33。

屏幕 3840 × 2160，系统缩放 150%。按可见外框量取，左上为原点。换算到 100% 时除以 1.5。字号记录可见墨高，软件内部字号没看清。

## 复测

| 编号 | 初态和动作 | 结果 | 150% 宽 × 高 | 100% 宽 × 高 | 本机图名 |
|---|---|---|---|---|---|
| PR-PROPERTIES-GRAPHIC-APPEARANCE-OPTIONS-101 | 自制 960 × 540 序列。在时间轴选中含一层横排文字的图形，再在属性面板点选该图层。点外观组右侧的扳手。 | 无可调边框。右下角向内 2、5、9、13 物理像素（1.33、3.33、6、8.67）均未命中缩放边。只有一种实测尺寸。 | 405 × 473 | 270 × 315.33 | properties-graphic-appearance-options.png |
| PR-PROPERTIES-GRAPHIC-APPEARANCE-OPTIONS-102 | 保持初值。展开线段连接。 | 从上到下为斜接连接（勾）、圆头连接、斜面连接。 | 211 × 120 | 140.67 × 80 | properties-graphic-appearance-options-join.png |
| PR-PROPERTIES-GRAPHIC-APPEARANCE-OPTIONS-103 | 关闭前一个列表。展开线段端点。 | 从上到下为平头端点（勾）、圆头端点、方头端点。 | 211 × 120 | 140.67 × 80 | properties-graphic-appearance-options-cap.png |
| PR-PROPERTIES-GRAPHIC-APPEARANCE-OPTIONS-104 | 关闭前一个列表。展开填充模式。 | 从上到下为所有线段（勾）、每条线段。 | 211 × 84 | 140.67 × 56 | properties-graphic-appearance-options-mode.png |

## 初始窗口控件

| 控件或区域 | x | y | 宽 | 高 |
|---|---:|---:|---:|---:|
| 描边样式组 | 21.33 | 57.33 | 227.33 | 122.67 |
| 线段连接 | 98.67 | 74 | 140 | 24 |
| 线段端点 | 98.67 | 110 | 140 | 24 |
| 斜接限制 | 95.33 | 154 | 17.33 | 8 |
| 背景样式组 | 21.33 | 199.33 | 227.33 | 50.67 |
| 填充模式 | 98.67 | 216 | 140 | 24 |
| 确定 | 134 | 270 | 53.33 | 24 |
| 取消 | 195.33 | 270 | 53.33 | 24 |

上表已折算到 100%。JSON 另列每张图的字形和图标范围、分隔线及主要色值。亮笔画相邻时会合并，不能据此推算点击热区。
