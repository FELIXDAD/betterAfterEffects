# 链接文件信息（Link File Info）

Illustrator 2026 30.1.0（136R） · Windows 11 专业版 26200 x64 · 简体中文 · 3840 × 2160，150% · 2026-12-27

7 条记录。已测基本页、最小尺寸、拉宽、原始数据页和退出。未打开 AEM、模板及在线入口。未写入元数据，未测其余页、焦点和确认。

坐标和尺寸均为系统缩放 100% 的 px，由实测物理像素除以 1.5，保留至多两位小数。矩形为左、上、宽、高。以各截图左上角为原点。画布缩放不影响界面读数。 [结构化数据](link-file-info.json) 逐状态列出原生文本框和可见内容分组。可见内容为像素边界，点击热区另测。

## 复测

| 编号 | 起始状态 | 操作 | 结果 | 清单 ID |
|---|---|---|---|---|
| AI-LINKFILEINFO-001 | 单画板 RGB，1200 × 720 pt，画布 47.06%。选中含 XMP 标题的本地 JPEG。 | 链接面板右上角 ▸ 链接文件信息 | 标题栏显示带扩展名的文件名。基本页文档标题是样本中的 Sample。 | `ai:panel/Adobe LinkPalette Menu Item`、`ai:menu/Adobe LinkPalette Menu Item` |
| AI-LINKFILEINFO-002 | 基本页 | 从右下 (648, 510.67) 拖动 (−464.67, −400) | 外框仍为 654.67 × 517.33。 | `ai:panel/Adobe LinkPalette Menu Item`、`ai:menu/Adobe LinkPalette Menu Item` |
| AI-LINKFILEINFO-003 | 向内拖后 | 从右下 (648, 510.67) 拖动 (280, 156) | 外框 934.67 × 673.33。右侧文本框增宽 280。露出完整版权信息 URL、创建日期、修改日期和应用程序。 | `ai:panel/Adobe LinkPalette Menu Item`、`ai:menu/Adobe LinkPalette Menu Item` |
| AI-LINKFILEINFO-004 | 向外拖后 | 从右下 (928, 666.67) 拖动 (−280, −156) | 恢复 654.67 × 517.33。 | `ai:panel/Adobe LinkPalette Menu Item`、`ai:menu/Adobe LinkPalette Menu Item` |
| AI-LINKFILEINFO-005 | 基本页，恢复原宽高 | 点原始数据 (62, 300.67) | 右侧出现搜索框和 XML 内容区，内容区有水平、垂直滚动条。 | `ai:panel/Adobe LinkPalette Menu Item`、`ai:menu/Adobe LinkPalette Menu Item` |
| AI-LINKFILEINFO-006 | 原始数据页 | 点基本 (61.33, 58.67) | 回到首屏，标题保持 Sample。 | `ai:panel/Adobe LinkPalette Menu Item`、`ai:menu/Adobe LinkPalette Menu Item` |
| AI-LINKFILEINFO-007 | 基本页 | 按 Esc | 窗口关闭，回到原文档。链接图仍在。 | `ai:panel/Adobe LinkPalette Menu Item`、`ai:menu/Adobe LinkPalette Menu Item` |

子控件没有单列清单 ID。

## 外观

| 状态 | 宽 × 高 | 本机截图名 | 原生字段字体高度 |
|---|---|---|---|
| 基本 | 654.67 × 517.33 | link-file-info.png | 13.33 |
| 向内拖后 | 654.67 × 517.33 | link-file-info-min.png | 13.33 |
| 向外拖后 | 934.67 × 673.33 | link-file-info-wide.png | 13.33 |
| 原始数据 | 654.67 × 517.33 | link-file-info-raw.png | 13.33 |
| 回到基本 | 654.67 × 517.33 | link-file-info-back.png | 13.33 |

### 入口和布局

- 入口见[链接面板](links.md)。该项在空列表和去掉 XMP 的 JPEG 上均灰显。与[文件 ▸ 文件信息](file-info.md)分开实测。标题栏显示链接图的文件名，文档标题取自链接图。
- 标题栏约高 30，#F3F3F3。窗口主体 #323232，字段底 #262626，细框 #3E3E3E，活动项底 #374E63。原生字段字体为宋体，读到高度 13.33 px。
- 左栏约 (23.33, 46, 130, 405.33)。从上到下为基本 / Basic、摄像机数据 / Camera Data、原点 / Origin、IPTC、IPTC 扩展 / IPTC Extension、GPS 数据 / GPS Data、音频数据 / Audio Data、视频数据 / Video Data、Photoshop、DICOM、AEM 属性 / AEM Properties、原始数据 / Raw Data。首行中心 y≈58，行距 22。
- 基本页的内容区从 x≈173.33 开始。字段外框从 x≈283.33 开始，单行约高 19.33。右侧滚动条从 (625.33, 46) 开始，宽约 12。分隔线 y≈373。
- 底栏 y≈478，高 21.33。首选项 / Preferences (173.33, 478, 80, 21.33)，模板文件夹 / Template Folder (265.33, 478, 94, 21.33)。确定 / OK (459.33, 478, 80, 21.33) 为加粗外框，取消 / Cancel (551.33, 478, 80, 21.33)。拉宽后，左两项随底边下移，右两项跟随右下角。
- 原始数据页的搜索图案在输入框左端。搜索输入区 (320.67, 47.33, 291.33, 15.33)，下方内容区 (177.33, 72, 446.67, 378)。未复制或修改内容。

### 基本页字段

表中是原生文本区。按系统读取的只读样式与屏幕灰度分别记录，未试写。末行在原宽高下被内容区裁掉，拉宽加高后可见。

| 中文 | 英文 | 显示 | 左、上、宽、高 | 拉宽后的宽度 | 只读样式 |
|---|---|---|---|---|---|
| 文档标题 | Document Title | Sample | 287.33, 47.33, 324.67, 15.33 | 604.67 | 有 |
| 作者 | Author | 空 | 287.33, 73.33, 324.67, 15.33 | 604.67 | 有 |
| 作者头衔 | Author Title | 空 | 287.33, 126, 324.67, 16 | 604.67 | 有 |
| 描述 | Description | 空 | 287.33, 152, 324.67, 50 | 604.67 | 有 |
| 描述编辑器 | Description Writer | 空 | 287.33, 245.33, 324.67, 15.33 | 604.67 | 有 |
| 关键字 | Keywords | 空 | 287.33, 271.33, 324.67, 49.33 | 604.67 | 有 |
| 版权公告 | Copyright Notice | 空 | 287.33, 410, 324.67, 50 | 604.67 | 有 |
| 版权信息 URL | Copyright Info URL | 空 | 287.33, 477.33, 302.67, 15.33 | 582.67 | 无 |

- 描述和关键字有右侧滚动条及底边中央短线。作者和关键字下方各有一行分隔符提示。
- 描述下方的分级 / Rating 显示五颗空星。可见区域约 (283.33, 218, 114, 17.33)。版权状态 / Copyright Status 在 (283.33, 380.67, 103.33, 21.33)，未知，灰显。版权信息 URL 一行连同右箭头也灰显。
- 拉宽后下方只读行依次为创建日期 / Date Created、修改日期 / Date Modified、应用程序 / Application，文字顶边 y≈523.33、550、576.67。下方格式 / Format 一行只看到一部分。英文为控件对照译名。
