# 画板选项（Artboard Options）

Illustrator 2026 30.1.0（136R） · Windows 11 专业版 26200 x64 · 简体中文 · 3840 × 2160，150% · 2026-12-27

双击 1 条，数值试验 10 条，均为实测。本轮补 2 条。另测 6 条预设滚动和选择对照、14 条参考点及宽高操作。已测宽高下限和四个字段的越界回退。未确证最大画板尺寸、可移动范围和确认后的撤销。

- 实机在单画板 RGB 文档中双击。高级工具栏双列停靠在左边。先切到目标工具，确认高亮，再在同一按钮连续单击两次，间隔约 70 ms。模态选项用 Esc 退出。
- 以下位置和大小都是系统显示缩放 100% 的 px，用 150% 实测值除以 1.5。双击点相对应用窗口左上角。对话框内部坐标相对系统窗口外接框，含透明边缘。画布显示 47.06%，只影响画布。
- 记录的是这次打开时的初值，保留本机原有设置。参数均未提交。清单提供工具 ID 和槽位，开窗结果来自实机。

[逐条数据](artboard-options.json) 中的坐标按左、上、宽、高排列。

## 工具栏双击结果

| 编号 | 工具 | 起始选择 | 双击位置 | 结果 | 清单 ID |
|---|---|---|---|---|---|
| AI-DBL-084 | 画板 | 未选对象 | 55.33, 366.67 | 画板选项，画板名称被全选。 | `ai:tool/Adobe Crop Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |

## 名称与预设

标题条高约 30、底色 #F3F3F3。正文 #323232，组边 #2A2A2A，输入框 #262626，标签实际字高约 12。名称外框约 (91.33,52,304.67,21.33)。画板 1 初始全选。预设下拉 (91.33,88,290,21.33)，当前自定。

首组从 (22.67,98) 到 (396,220)。宽高框左 91.33，X、Y 框左 302.67，顶 119.33、150.67，大小约 84 × 20.67。宽 1200 pt、高 720 pt，比例链断开。中部九点参考框 (237.33,134.67,19.33,19.33) 中心填实，X = 600 pt、Y = −360 pt。这里保留窗口显示的符号。

方向按钮组约 (91.33,181.33,48.67,24)，横向选中。填充下拉 (263.33,181.33,94.67,20.67)，文字以透明开头，后面被裁。右边的色块有红斜线。

## 显示、全局和按钮

显示组 y≈242.67–370.67。显示中心标记、显示十字线、显示视频安全区域均未勾。方框 x=33.33，顶约 260.67、286、311.33，各约 12 × 12。视频标尺像素长宽比 (182.67,335.33,83.33,20.67) 为 1，失焦限制 0.01–100。

全局组 y≈393.33–466。渐隐画板之外的区域 (33.33,412) 已勾，拖动时更新 (53.33,437.33) 缩进一级也已勾。下方信息框标明画板号 1，并提示 Alt 拖动可复制。

底栏三个按钮左约 100、207.33、304，顶 584，约 92 × 26。单画板时删除灰，确定外框加粗，取消亮。

## 越界和退出

每项在单画板状态下测。宽、高分别输入 0 后均变 1 pt。录完下限即写回原值，再测下一项。99999 输入宽、高、X、Y，出现画布边界警告，关闭警告后该项回原值。

X、Y 各输入 −99999，先提示图形会被移出绘图区域，再提示画板越过画布边界。关完两次后恢复原坐标。这两项依赖文档内的图形与画布边界。

本机警告截图为 tool-crop-range1max.png 至 tool-crop-range4max.png，负向移动时首个提示为 tool-crop-range2min.png 和 tool-crop-range4min.png。Esc 离开后画板仍为 1200 × 720 pt，测试矩形的几何边界不变。

系统窗口样式中，画板对应的对话框都没有尺寸调整边框和最小化、最大化按钮。

## 数值框越界试验

每行都在上方对应的选项窗内。点入字段，Ctrl+A 后输入指定数字，不手写单位，按 Tab 移开焦点，读取框内文字。最后用 Esc 离开对话框。出现边界警告时先关闭提示。实测的是失焦结果。没有测试点击确定后的二次校验，越界值回落也不能证明小数精度。

| 编号 | 工具 | 按键前 | 输入 | Tab 后 | 清单 ID |
|---|---|---|---|---|---|
| AI-ARTBOARDFIELDS-001 | 画板 | 宽度 为 1200 pt | 99999 | 画布边界警告，回到 1200 pt | `ai:tool/Adobe Crop Tool` |
| AI-ARTBOARDFIELDS-002 | 画板 | 宽度 为 1200 pt | 0 | 1 pt | `ai:tool/Adobe Crop Tool` |
| AI-ARTBOARDFIELDS-003 | 画板 | X 为 600 pt | 99999 | 画布边界警告，回到 600 pt | `ai:tool/Adobe Crop Tool` |
| AI-ARTBOARDFIELDS-004 | 画板 | X 为 600 pt | -99999 | 两次警告，回到 600 pt | `ai:tool/Adobe Crop Tool` |
| AI-ARTBOARDFIELDS-005 | 画板 | 高度 为 720 pt | 99999 | 画布边界警告，回到 720 pt | `ai:tool/Adobe Crop Tool` |
| AI-ARTBOARDFIELDS-006 | 画板 | 高度 为 720 pt | 0 | 1 pt | `ai:tool/Adobe Crop Tool` |
| AI-ARTBOARDFIELDS-007 | 画板 | Y 为 -360 pt | 99999 | 画布边界警告，回到 -360 pt | `ai:tool/Adobe Crop Tool` |
| AI-ARTBOARDFIELDS-008 | 画板 | Y 为 -360 pt | -99999 | 两次警告，回到 -360 pt | `ai:tool/Adobe Crop Tool` |
| AI-ARTBOARDFIELDS-009 | 画板 | 视频标尺像素长宽比 为 1 | 99999 | 100 | `ai:tool/Adobe Crop Tool` |
| AI-ARTBOARDFIELDS-010 | 画板 | 视频标尺像素长宽比 为 100 | 0 | 0.01 | `ai:tool/Adobe Crop Tool` |

## 本机截图和文本框

截图名与双击工具对应，不随文档发布。下列矩形只含原生文本编辑区，不含包围它的框线、单位标签或下拉按钮。没有读到原生框的位置用横线表示。

| 入口 | 截图名 | 宽 × 高 | 原生字号高度 | 文本编辑区 |
|---|---|---|---|---|
| 画板 | tool-crop.png | 418 × 647.33 | 13.33 | (95.33, 54, 298, 16)、(94.67, 121.33, 77.33, 15.33)、(305.33, 121.33, 78, 15.33)、(94.67, 152, 77.33, 16)、(305.33, 152, 78, 16)、(185.33, 337.33, 78, 15.33) |

## 下拉菜单实测

单画板 RGB，未选图稿，画布显示 47.06%。切到目标工具，再双击当前按钮。工具栏点击点从应用窗口左上量。弹出位置及打开下拉的点从对话框左上量，分隔线相对下拉菜单。系统 150% 除以 1.5 后均为 100% 的 px。每次看完一项按 Esc 收起，退出对话框也用 Esc。

| 编号 | 工具 | 起始状态 | 操作 | 结果 | 清单 ID |
|---|---|---|---|---|---|
| AI-BOARDMENU-001 | 画板 | 打开画板选项 | 点填充下拉 (348.67, 192) | 4 项。透明（默认） 打勾。 | `ai:tool/Adobe Crop Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-BOARDMENU-002 | 画板 | 打开画板选项 | 点预设下拉 (372, 96.67) | 共 120 项。自定带勾，适合选中的图稿灰显。 | `ai:tool/Adobe Crop Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |

菜单项按画面顺序列出。英文为对照译名。JSON 另列各项文字相对菜单左上角的可见范围。

### 画板工具

单列高级工具栏双击点 (24, 712)。窗口见 tool-crop-menus.png。

**填充 / Fill**

tool-crop-menus-fill.png。起点 (263.33, 202)，宽高 112 × 94。白色 / White、黑色 / Black、透明（默认） / Transparent (Default)（勾选）、其他... / Other...。 分隔线 y=68。

**预设 / Preset**

tool-crop-menus-presets.png。起点 (91.33, 109.33)，宽高 290 × 910.67。开头为自定，下方两项为按图稿定界，再下方是设备与不同尺寸预设。完整顺序见下表。

- 填充菜单显示完整的透明（默认），未选择其他颜色。两处菜单都用 #323232 底色、#3E3E3E 外框，选中项为蓝色。

### 预设滚动

滚动块拖量及坐标均相对下拉框。四次截图均从画板选项窗口 (91.33, 109.33) 开始，外框 290 × 910.67。右缘的滚动块高 303.33，初始顶边 y=12。相邻截图按相同条目衔接。

| 编号 | 起始状态 | 操作 | 结果 | 本机截图 | 清单 ID |
|---|---|---|---|---|---|
| AI-BOARDPRESET-001 | 未选图稿，接上一屏 | 从 (283.33, 163.33) 下拖 226.67 | 滚动块顶边 y=238.67。完整名称从 iPad Pro 到 广告 - 半页。 | tool-crop-menus-presets2.png | `ai:tool/Adobe Crop Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-BOARDPRESET-002 | 未选图稿，接上一屏 | 从 (283.33, 390) 下拖 226.67 | 滚动块顶边 y=464.67。完整名称从 B3 到 Pinterest 封面。 | tool-crop-menus-presets3.png | `ai:tool/Adobe Crop Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-BOARDPRESET-003 | 未选图稿，接上一屏 | 从 (283.33, 616) 下拖 226.67 | 滚动块顶边 y=596.0。完整名称从 中号收藏夹图标 到 电影 (4K)。 | tool-crop-menus-presets4.png | `ai:tool/Adobe Crop Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-BOARDPRESET-004 | 另一次先选无描边矩形 A，再双击画板 | 展开预设 (372, 96.67) | 选择工具切换到画板工具后仍能读到 A。适合选中的图稿变亮。 | tool-crop-menus-selected-presets.png | `ai:tool/Adobe Crop Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-BOARDPRESET-005 | 菜单可用，图稿 A 左上 (180, 140) pt，宽高 160 × 100 pt | 在下拉框点第三行 (97.33, 54.67) | 预设仍显示自定，宽 160 pt、高 100 pt。参考点为中心，X=260 pt、Y=−530 pt。 | tool-crop-menus-fit.png | `ai:tool/Adobe Crop Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-BOARDPRESET-006 | 选中图稿的尺寸已回填 | 按 Esc 关闭 | 画板仍为 1200 × 720 pt，图稿 A 位置和宽高未变。 | — | `ai:tool/Adobe Crop Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |

### 120 项名称及位置

从自定开始计数，包含两个适合图稿命令。各段对应的本机图依次为 tool-crop-menus-presets.png、tool-crop-menus-presets2.png、tool-crop-menus-presets3.png、tool-crop-menus-presets4.png。只要第一段里能读全就用第一段，否则取下一个完整的画面。文字范围相对所在段的菜单左上角。条目一般间隔 22，插入分隔线时多约 5。条目本身没有单独的清单 ID。

| 行 | 中文界面 | 英文对照 | 段 | 名称可见范围 |
|---|---|---|---|---|
| 1 | 自定 | Custom | 1 | 24, 6, 21.33, 11.33 |
| 2 | 适合图稿边界 | Fit to Artwork Bounds | 1 | 22, 28, 72, 11.33 |
| 3 | 适合选中的图稿 | Fit to Selected Art | 1 | 22.67, 50, 82.67, 11.33 |
| 4 | iPhone X | 同左 | 1 | 22.67, 78.67, 47.33, 8.67 |
| 5 | iPhone 16/15/15Pro/14 Pro | 同左 | 1 | 22.67, 99.33, 149.33, 10 |
| 6 | iPhone 12/12 Pro/13/13 Pro/14 | 同左 | 1 | 22.67, 121.33, 173.33, 10 |
| 7 | iPad Pro 12.9 | 同左 | 1 | 22.67, 144, 77.33, 8.67 |
| 8 | iPad Pro 11.0 | 同左 | 1 | 22.67, 166, 77.33, 8.67 |
| 9 | Google Play Store App Icon | 同左 | 1 | 22, 188, 156, 10 |
| 10 | Apple App Store App Icon | 同左 | 1 | 21.33, 210, 144.67, 10 |
| 11 | iPhone 15 Pro Max/15 Plus/14 Pro Max | 同左 | 1 | 22.67, 231.33, 215.33, 10 |
| 12 | iPhone 14 Plus/13 Pro Max/ 12 Pro Max | 同左 | 1 | 22.67, 253.33, 221.33, 10 |
| 13 | iPhone 11 Pro Max/ XS Max | 同左 | 1 | 22.67, 275.33, 149.33, 10 |
| 14 | Apple Watch 41mm | 同左 | 1 | 21.33, 298, 97.33, 10 |
| 15 | Apple Watch 45mm | 同左 | 1 | 21.33, 320, 97.33, 10 |
| 16 | Apple Watch 40mm | 同左 | 1 | 21.33, 342, 97.33, 10 |
| 17 | Apple Watch 44mm | 同左 | 1 | 21.33, 364.67, 97.33, 10 |
| 18 | iPhone 11 | 同左 | 1 | 22.67, 386.67, 52.67, 8.67 |
| 19 | iPhone 11 Pro | 同左 | 1 | 22.67, 408.67, 77.33, 8.67 |
| 20 | Google pixel/Pixel 2 | 同左 | 1 | 22, 430, 120, 10.67 |
| 21 | Google pixel XL/Pixel 2 XL | 同左 | 1 | 22, 452, 156, 10.67 |
| 22 | iOS iPhone App Icon | 同左 | 1 | 22.67, 474.67, 113.33, 10 |
| 23 | iOS iPad Pro App Icon | 同左 | 1 | 22.67, 496.67, 125.33, 10 |
| 24 | iOS iPad App Icon | 同左 | 1 | 22.67, 518.67, 101.33, 10 |
| 25 | MacOS 512 App Icon | 同左 | 1 | 21.33, 540.67, 108.67, 10 |
| 26 | MacOS 256 App Icon | 同左 | 1 | 21.33, 562.67, 108.67, 10 |
| 27 | MacOS 128 App Icon | 同左 | 1 | 21.33, 584.67, 108.67, 10 |
| 28 | MacOS 32 App Icon | 同左 | 1 | 21.33, 606.67, 102.67, 10 |
| 29 | MacOS 16 App Icon | 同左 | 1 | 21.33, 628.67, 102.67, 10 |
| 30 | iPhone 8/7/6 Plus | 同左 | 1 | 22.67, 650, 101.33, 10 |
| 31 | iPhone 8/7/6 | 同左 | 1 | 22.67, 672, 71.33, 10 |
| 32 | iPad Pro | 同左 | 1 | 22.67, 694.67, 47.33, 8.67 |
| 33 | iPad Retina | 同左 | 1 | 22.67, 716.67, 65.33, 8.67 |
| 34 | iPad | 同左 | 1 | 22.67, 738.67, 23.33, 8.67 |
| 35 | Samsung S8 | 同左 | 1 | 22, 760.67, 60, 10 |
| 36 | Surface Pro 4 | 同左 | 1 | 22, 782.67, 78, 8.67 |
| 37 | Surface Pro 3 | 同左 | 1 | 22, 804.67, 78, 8.67 |
| 38 | Apple Watch 38mm | 同左 | 1 | 21.33, 826.67, 97.33, 10 |
| 39 | Apple Watch 42mm | 同左 | 1 | 21.33, 848.67, 97.33, 10 |
| 40 | Nexus 7 (2013) | 同左 | 1 | 21.33, 870, 82.67, 10.67 |
| 41 | 640 x 480 (VGA) | 同左 | 1 | 22, 896.67, 88, 10.67 |
| 42 | 800 x 600 (SVGA) | 同左 | 2 | 22, 236, 94, 10.67 |
| 43 | 960 x 560 | 同左 | 2 | 22, 259.33, 54, 8 |
| 44 | 1024 x 768 (XGA) | 同左 | 2 | 22.67, 280, 93.33, 10.67 |
| 45 | 1280 x 800 | 同左 | 2 | 22.67, 303.33, 59.33, 8 |
| 46 | 1600 x 900 | 同左 | 2 | 22.67, 325.33, 59.33, 8 |
| 47 | 4K | 同左 | 2 | 22, 346.67, 12.67, 8.67 |
| 48 | 信纸 | Letter | 2 | 22, 372, 24, 11.33 |
| 49 | 法律 | Legal | 2 | 22, 394, 24, 11.33 |
| 50 | Tabloid | 同左 | 2 | 22, 417.33, 42, 8.67 |
| 51 | A4 | 同左 | 2 | 21.33, 439.33, 12.67, 8.67 |
| 52 | A3 | 同左 | 2 | 21.33, 462, 12.67, 8 |
| 53 | B5 | 同左 | 2 | 21.33, 484, 12.67, 8 |
| 54 | B4 | 同左 | 2 | 21.33, 505.33, 12.67, 8.67 |
| 55 | A5 | 同左 | 2 | 21.33, 528, 12.67, 8 |
| 56 | 宣传单和小册子 | Flyer and Brochure | 2 | 22, 548, 84, 11.33 |
| 57 | 邀请函常用大小 | Common Invitation Size | 2 | 22, 570, 83.33, 11.33 |
| 58 | 名片 | Business Card | 2 | 22, 592, 23.33, 11.33 |
| 59 | B6 | 同左 | 2 | 21.33, 616, 12.67, 8 |
| 60 | A6 | 同左 | 2 | 21.33, 638, 12.67, 8 |
| 61 | A2 | 同左 | 2 | 21.33, 660, 12.67, 8 |
| 62 | A1 | 同左 | 2 | 21.33, 682, 12, 8 |
| 63 | B3 | 同左 | 2 | 21.33, 704, 12.67, 8 |
| 64 | B2 | 同左 | 2 | 21.33, 726, 12.67, 8 |
| 65 | B1 | 同左 | 2 | 21.33, 748, 12, 8 |
| 66 | DL | 同左 | 2 | 21.33, 770, 12.67, 8 |
| 67 | C4 | 同左 | 2 | 22, 791.33, 12, 8.67 |
| 68 | C5 | 同左 | 2 | 22, 814, 12, 8 |
| 69 | C6 | 同左 | 2 | 22, 836, 12, 8 |
| 70 | C3 | 同左 | 2 | 22, 858, 12, 8 |
| 71 | 广告 - 半页 | Ad - Half Page | 2 | 22, 883.33, 65.33, 11.33 |
| 72 | 广告 - 宽摩天大楼 | Ad - Wide Skyscraper | 3 | 22, 222.67, 102, 11.33 |
| 73 | 广告 - 移动横幅 | Ad - Mobile Banner | 3 | 22, 244.67, 90, 11.33 |
| 74 | 广告 - 排行榜 | Ad - Leaderboard | 3 | 22, 266.67, 78, 11.33 |
| 75 | 广告 - 大矩形 | Ad - Large Rectangle | 3 | 22, 288.67, 78, 11.33 |
| 76 | 广告 - 中等矩形 | Ad - Medium Rectangle | 3 | 22, 310.67, 90, 11.33 |
| 77 | 方形徽标 | Square Logo | 3 | 22, 332.67, 48, 11.33 |
| 78 | 电子邮件标题 | Email Header | 3 | 23.33, 354.67, 70.67, 11.33 |
| 79 | 小号收藏夹图标 | Small Favicon | 3 | 22, 376.67, 84, 11.33 |
| 80 | 中号收藏夹图标 | Medium Favicon | 3 | 22.67, 398.67, 83.33, 11.33 |
| 81 | 大号收藏夹图标 | Large Favicon | 3 | 22, 420.67, 84, 11.33 |
| 82 | 标准横幅徽标 | Standard Banner Logo | 3 | 22, 442.67, 72, 11.33 |
| 83 | 导航栏徽标 | Navigation Bar Logo | 3 | 22, 464.67, 60, 11.33 |
| 84 | 宽横幅徽标 | Wide Banner Logo | 3 | 22.67, 486.67, 59.33, 11.33 |
| 85 | Instagram 轮播帖 | Instagram Carousel | 3 | 22.67, 513.33, 95.33, 11.33 |
| 86 | Facebook 帖子 | Facebook Post | 3 | 21.33, 535.33, 78.67, 11.33 |
| 87 | YouTube 缩略图 | YouTube Thumbnail | 3 | 22, 557.33, 83.33, 11.33 |
| 88 | Pinterest 图钉 | Pinterest Pin | 3 | 22, 579.33, 84, 11.33 |
| 89 | LinkedIn 方形帖子 | LinkedIn Square Post | 3 | 22, 601.33, 102, 11.33 |
| 90 | LinkedIn 纵向帖子 | LinkedIn Portrait Post | 3 | 22, 623.33, 102, 11.33 |
| 91 | Instagram 纵向帖子 | Instagram Portrait Post | 3 | 22.67, 645.33, 107.33, 11.33 |
| 92 | Instagram 横向帖子 | Instagram Landscape Post | 3 | 22.67, 667.33, 107.33, 11.33 |
| 93 | Instagram 故事 | Instagram Story | 3 | 22.67, 689.33, 83.33, 11.33 |
| 94 | X (Twitter) 帖子 | X (Twitter) Post | 3 | 22, 711.33, 96, 11.33 |
| 95 | Facebook 封面 | Facebook Cover | 3 | 21.33, 733.33, 78.67, 11.33 |
| 96 | Facebook 配置文件 | Facebook Profile | 3 | 21.33, 755.33, 102.67, 11.33 |
| 97 | Instagram 配置文件 | Instagram Profile | 3 | 22.67, 777.33, 107.33, 11.33 |
| 98 | YouTube 横幅 | YouTube Banner | 3 | 22, 799.33, 72, 11.33 |
| 99 | YouTube 配置文件 | YouTube Profile | 3 | 22, 821.33, 96, 11.33 |
| 100 | X (Twitter) 个人资料 | X (Twitter) Profile | 3 | 22, 843.33, 120, 11.33 |
| 101 | X (Twitter) 标题 | X (Twitter) Header | 3 | 22, 865.33, 96, 11.33 |
| 102 | Pinterest 封面 | Pinterest Cover | 3 | 22, 887.33, 84, 11.33 |
| 103 | Pinterest 配置文件 | Pinterest Profile | 4 | 22, 516, 108, 11.33 |
| 104 | LinkedIn 配置文件 | LinkedIn Profile | 4 | 22, 538, 102, 11.33 |
| 105 | LinkedIn 横幅 | LinkedIn Banner | 4 | 22, 560, 78, 11.33 |
| 106 | NTSC DV | 同左 | 4 | 21.33, 588.67, 42.67, 8.67 |
| 107 | NTSC DV 宽银幕 | NTSC DV Widescreen | 4 | 21.33, 609.33, 84.67, 11.33 |
| 108 | NTSC D1 | 同左 | 4 | 21.33, 632.67, 42, 8.67 |
| 109 | NTSC D1 宽银幕 | NTSC D1 Widescreen | 4 | 21.33, 653.33, 84.67, 11.33 |
| 110 | PAL D1/DV | 同左 | 4 | 22, 676, 54, 10 |
| 111 | PAL D1/DV 宽银幕 | PAL D1/DV Widescreen | 4 | 22, 697.33, 96, 11.33 |
| 112 | HDV/HDTV 720 | 同左 | 4 | 21.33, 720, 72.67, 10 |
| 113 | HDV 1080 | 同左 | 4 | 21.33, 743.33, 48.67, 8 |
| 114 | DVCPRO HD 720 | 同左 | 4 | 21.33, 765.33, 78.67, 8 |
| 115 | DVCPRO HD 1080 | 同左 | 4 | 21.33, 787.33, 84.67, 8 |
| 116 | HDTV 1080 | 同左 | 4 | 21.33, 809.33, 54.67, 8 |
| 117 | Cineon Half | 同左 | 4 | 22, 830.67, 66, 8.67 |
| 118 | Cineon Full | 同左 | 4 | 22, 852.67, 65.33, 8.67 |
| 119 | 胶片 (2K) | Film (2K) | 4 | 22, 873.33, 52, 11.33 |
| 120 | 电影 (4K) | Film (4K) | 4 | 23.33, 895.33, 50.67, 11.33 |

## 九点参考框、方向和约束宽高

另一次用未选图稿的 1200 × 720 pt 画板。点击位置均相对画板选项窗口左上，宽、高和坐标是窗口读到的 pt。下表按实际点击次序。

| 编号 | 起始状态 | 操作 | 结果 | 本机截图 | 清单 ID |
|---|---|---|---|---|---|
| AI-BOARDREF-001 | 参考点在中心 | 点左上 (240, 137.33) | X=0 pt，Y=-720 pt。宽高不变。 | tool-crop-menus-ref1.png | `ai:tool/Adobe Crop Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-BOARDREF-002 | 参考点在左上 | 点上中 (246.67, 137.33) | X=600 pt，Y=-720 pt。宽高不变。 | tool-crop-menus-ref2.png | `ai:tool/Adobe Crop Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-BOARDREF-003 | 参考点在上中 | 点右上 (253.33, 137.33) | X=1200 pt，Y=-720 pt。宽高不变。 | tool-crop-menus-ref3.png | `ai:tool/Adobe Crop Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-BOARDREF-004 | 参考点在右上 | 点右中 (253.33, 144) | X=1200 pt，Y=-360 pt。宽高不变。 | tool-crop-menus-ref6.png | `ai:tool/Adobe Crop Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-BOARDREF-005 | 参考点在右中 | 点右下 (253.33, 150.67) | X=1200 pt，Y=0 pt。宽高不变。 | tool-crop-menus-ref9.png | `ai:tool/Adobe Crop Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-BOARDREF-006 | 参考点在右下 | 点下中 (246.67, 150.67) | X=600 pt，Y=0 pt。宽高不变。 | tool-crop-menus-ref8.png | `ai:tool/Adobe Crop Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-BOARDREF-007 | 参考点在下中 | 点左下 (240, 150.67) | X=0 pt，Y=0 pt。宽高不变。 | tool-crop-menus-ref7.png | `ai:tool/Adobe Crop Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-BOARDREF-008 | 参考点在左下 | 点左中 (240, 144) | X=0 pt，Y=-360 pt。宽高不变。 | tool-crop-menus-ref4.png | `ai:tool/Adobe Crop Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-BOARDREF-009 | 参考点在左中 | 点中心 (246.67, 144) | X=600 pt，Y=-360 pt。宽高不变。 | tool-crop-menus-ref5.png | `ai:tool/Adobe Crop Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-BOARDREF-010 | 中心点，横向 | 点纵向 (103.33, 192.67) | 宽 720 pt，高 1200 pt。X=600 pt、Y=−360 pt。 | tool-crop-menus-portrait.png | `ai:tool/Adobe Crop Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-BOARDREF-011 | 中心点，纵向 | 点横向 (128, 192.67) | 宽高恢复 1200 × 720 pt。中心坐标不动。 | tool-crop-menus-landscape.png | `ai:tool/Adobe Crop Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-BOARDREF-012 | 链接断开 | 点链形图案 (194.67, 144) | 链竖直闭合，外框变蓝。宽高不变。 | tool-crop-menus-linked.png | `ai:tool/Adobe Crop Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-BOARDREF-013 | 链接已闭合 | 点宽度，Ctrl+A 后输入 600，按 Tab | 宽 600 pt，高随之改成 360 pt，X=600 pt、Y=−360 pt。 | tool-crop-menus-linked-width.png | `ai:tool/Adobe Crop Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-BOARDREF-014 | 链接已闭合，宽 600 pt | 将宽改回 1200，按 Tab，再点链形图案 | 恢复 1200 × 720 pt，链断开。按 Esc 后画板及 A 的几何仍为原值。 | tool-crop-menus-restored.png | `ai:tool/Adobe Crop Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |

- 九点框的左、中、右三列分别读到 X=0、600、1200 pt。上、中、下三排分别读到 Y=−720、−360、0 pt。九个点都实际点击并读取。左上、右下两张图可核对实心点与坐标的对应关系。
- 横竖向切换只在参考点居中时试过。以上输入均未点确定。
