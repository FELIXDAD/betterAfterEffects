# 格式设置（Format Settings）

Illustrator 2026 30.1.0（136R） · Windows 11 专业版 26200 x64 · 简体中文 · 3840 × 2160，150% · 2026-12-27

7 条记录。已测可见控件与页面切换。未读到窗口调整大小样式。未点存储设置，未导出图稿，未测各格式的下拉列表和数值范围。 取可见边界，精度约 1 px。自绘文字精确字号没看清。

坐标和尺寸均为系统缩放 100% 的 px，由实测物理像素除以 1.5，保留至多两位小数。矩形为左、上、宽、高。以各截图左上角为原点。画布缩放不影响界面读数。 [结构化数据](format-settings.json) 逐状态列出原生文本框和可见内容分组。可见内容为像素边界，点击热区另测。

## 复测

| 编号 | 起始状态 | 操作 | 结果 | 清单 ID |
|---|---|---|---|---|
| AI-ASSETFMT-001 | RGB，1200 × 720 pt，画布 47.06%。选中无描边的红色矩形，160 × 100 pt | 点窗口 ▸ 资源导出 ▸ 面板菜单 ▸ 格式设置 | 左边五种格式。最初右侧空白，未见已选行。 | `ai:panel/Adobe SmartExport Panel Menu Item`、`ai:menu/Adobe SmartExport Panel Menu Item` |
| AI-ASSETFMT-002 | 初次打开，对话框保持打开 | 按 Esc 后从原入口重开，点左列 (41.33, 64) | 默认 256 色，交错关，透明开。杂边灰显。 | `ai:panel/Adobe SmartExport Panel Menu Item`、`ai:menu/Adobe SmartExport Panel Menu Item` |
| AI-ASSETFMT-003 | PNG 8，对话框保持打开 | 点左列 (41.33, 86) | 样式内部 CSS，字体 SVG，响应已选。 | `ai:panel/Adobe SmartExport Panel Menu Item`、`ai:menu/Adobe SmartExport Panel Menu Item` |
| AI-ASSETFMT-004 | SVG，对话框保持打开 | 点左列 (41.33, 108) | 仅一个预设下拉框和提示。 | `ai:panel/Adobe SmartExport Panel Menu Item`、`ai:menu/Adobe SmartExport Panel Menu Item` |
| AI-ASSETFMT-005 | PDF，对话框保持打开 | 点左列 (41.33, 130) | 版本 Illustrator 2020，嵌入 ICC 配置文件和使用压缩已选。 | `ai:panel/Adobe SmartExport Panel Menu Item`、`ai:menu/Adobe SmartExport Panel Menu Item` |
| AI-ASSETFMT-006 | AI，对话框保持打开 | 点左列 (41.33, 152) | 版本 Illustrator 2020 EPS，预览为透明的 TIFF。 | `ai:panel/Adobe SmartExport Panel Menu Item`、`ai:menu/Adobe SmartExport Panel Menu Item` |
| AI-ASSETFMT-007 | EPS，对话框保持打开 | 按 Esc | 关闭窗口，回到同一文档。 | `ai:panel/Adobe SmartExport Panel Menu Item`、`ai:menu/Adobe SmartExport Panel Menu Item` |

子控件没有单列清单 ID。

## 外观

| 状态 | 宽 × 高 | 本机截图名 | 原生字段字体高度 |
|---|---|---|---|
| 初次打开 | 606.67 × 747.33 | format-settings.png | 没读到 |
| PNG 8 | 606.67 × 747.33 | format-settings-png8.png | 13.33 |
| SVG | 606.67 × 747.33 | format-settings-svg.png | 13.33 |
| PDF | 606.67 × 747.33 | format-settings-pdf.png | 没读到 |
| AI | 606.67 × 747.33 | format-settings-ai.png | 13.33 |
| EPS | 606.67 × 747.33 | format-settings-eps.png | 没读到 |

### 共用外观

- 从[资源导出](asset-export.md)的面板菜单进入。分项没有单列清单 ID。
- 左侧列表从 (22,52) 到 (115.33,662)。中心间距 22。右侧内容左约 135.33。按钮底距约 37.33。
- 面板底色 #323232，框线 #3E3E3E，数值框 #262626。切换格式不改变外框尺寸。

### 初次打开

英文为对照译名。截图和控件读数来自简体中文版。

| 控件 | 英文对照 | 左、上、宽、高 | 打开时 |
|---|---|---|---|
| 格式列表 | Format list | 22, 52, 93.33, 610 | PNG 8、SVG、PDF、AI、EPS，蓝框，未见行高亮 |
| 存储设置 | Save Settings | 395.33, 684, 92, 26 | 粗框，未点 |
| 取消 | Cancel | 492, 684, 92.67, 26 | 可用 |

### PNG 8

| 控件 | 英文对照 | 左、上、宽、高 | 打开时 |
|---|---|---|---|
| 消除锯齿 | Anti-alias | 220, 52, 181.33, 21.33 | 优化文字（提示） |
| 颜色 | Color | 220, 88, 81.33, 21.33 | 256 |
| 交错 | Interlaced | 221.33, 124.67, 12, 12 | 未选 |
| 透明 | Transparent | 221.33, 158, 12, 12 | 已选 |
| 杂边 | Matte | 313.33, 154, 95.33, 21.33 | 白色，灰显 |
| 杂边色块 | Matte swatch | 418, 156.67, 15.33, 15.33 | 灰显 |

### SVG

| 控件 | 英文对照 | 左、上、宽、高 | 打开时 |
|---|---|---|---|
| 样式 | Style | 210, 52, 116.67, 21.33 | 内部 CSS |
| 字体 | Font | 210, 82.67, 116.67, 21.33 | SVG |
| 图像 | Images | 210, 114, 68.67, 21.33 | 保留 |
| 对象 ID | Object IDs | 210, 144.67, 116.67, 21.33 | 图层名称 |
| 小数 | Decimal Places | 210, 176, 97.33, 21.33 | 2 |
| 缩小 | Minify | 211.33, 208, 12, 12 | 未选 |
| 响应 | Responsive | 265.33, 208, 12, 12 | 已选 |

### PDF

| 控件 | 英文对照 | 左、上、宽、高 | 打开时 |
|---|---|---|---|
| Adobe PDF 预设 | Adobe PDF Preset | 269.33, 50, 290, 21.33 | 最小文件大小（PDF 1.6） |
| 信息 | Information | 146, 82, 374.67, 14.67 | 预设可到编辑菜单维护 |

### AI

| 控件 | 英文对照 | 左、上、宽、高 | 打开时 |
|---|---|---|---|
| 版本 | Version | 164, 52, 181.33, 21.33 | Illustrator 2020 |
| 嵌入字体子集阈值 | Font subsetting threshold | 204, 138, 66, 21.33 | 100%，灰显 |
| 创建 PDF 兼容文件 | Create PDF Compatible File | 146, 206, 12, 12 | 未选 |
| 包含链接文件 | Include Linked Files | 146, 230.67, 12, 12 | 未选 |
| 嵌入 ICC 配置文件 | Embed ICC Profiles | 146, 256, 12, 12 | 已选 |
| 使用压缩 | Use Compression | 146, 281.33, 12, 12 | 已选 |
| 保留路径，放弃透明度 | Preserve Paths and Discard Transparency | 146, 340.67, 13.33, 13.33 | 灰显 |
| 保留外观和叠印 | Preserve Appearance and Overprints | 146, 366, 13.33, 13.33 | 灰显 |
| 预设 | Preset | 204, 390, 136.67, 21.33 | 自定，灰显 |
| 自定… | Custom... | 350, 390, 95.33, 21.33 | 灰显 |
| 警告区 | Warnings | 135.33, 450, 408, 75.33 | 空 |

### EPS

| 控件 | 英文对照 | 左、上、宽、高 | 打开时 |
|---|---|---|---|
| 版本 | Version | 220, 52, 181.33, 21.33 | Illustrator 2020 EPS |
| 预览格式 | Preview format | 220, 102.67, 133.33, 21.33 | TIFF（8 位颜色） |
| 透明 | Transparent | 221.33, 135.33, 12.67, 12.67 | 已选 |
| 不透明 | Opaque | 298, 135.33, 13.33, 13.33 | 未选 |
| 叠印 | Overprints | 204, 178.67, 134.67, 21.33 | 保留 |
| 预设 | Preset | 204, 232, 186.67, 21.33 | 自定 |
| 自定… | Custom... | 400, 232, 96, 21.33 | 可用 |
| 为其它应用程序嵌入字体 | Embed Fonts for Other Applications | 146, 298.67, 12, 12 | 已选 |
| 包含链接文件 | Include Linked Files | 146, 324, 12, 12 | 已选 |
| 包含文档缩览图 | Include Document Thumbnails | 146, 349.33, 12, 12 | 已选 |
| 在 RGB 文件中包含 CMYK PostScript | Include CMYK PostScript in RGB Files | 146, 374, 12, 12 | 已选 |
| 兼容渐变和渐变网格打印 | Compatible Gradient and Gradient Mesh Printing | 146, 399.33, 12, 12 | 未选 |
| 使用打印机的默认网屏 | Use Printer’s Default Screen | 146, 424.67, 12, 12 | 未选，灰显 |
| Adobe PostScript | Adobe PostScript | 285.33, 448.67, 90.67, 21.33 | 语言级 2 |
| 警告区 | Warnings | 135.33, 509.33, 408, 74.67 | 说明字体嵌入受许可限制，关闭后字形显示可能改变 |
