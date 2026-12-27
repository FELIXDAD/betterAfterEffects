# 文档设置（Document Setup）

Illustrator 2026 30.1.0（136R） · Windows 11 专业版 26200 x64 · 简体中文 · 3840 × 2160，150% · 2026-12-27

21 条实测。已测初值、输入失焦和 Esc 取消。常规页出血测了链条闭合状态。未测断开链条、确认与撤销。

坐标和尺寸均为系统缩放 100% 的 px，由实测物理像素除以 1.5，保留至多两位小数。矩形为左、上、宽、高。以各截图左上角为原点。画布缩放不影响界面读数。 [结构化数据](document-setup.json) 逐状态列出原生文本框和可见内容分组。可见内容为像素边界，点击热区另测。

## 复测

| 编号 | 起始状态 | 操作 | 结果 | 清单 ID |
|---|---|---|---|---|
| AI-DOCSET-001 | 1200 × 720 pt RGB，画布 47.06%，未选图稿 | 点文件 ▸ 文档设置 | 四个出血框全为 0 pt，链条闭合。 | `ai:menu/document` |
| AI-DOCSET-002 | 常规，对话框保持打开 | 点文字标签 (276, 62.67) | 外框不变。上标和下标的大小、位置两列均为 58.3% 和 33.3%。 | `ai:menu/document` |
| AI-DOCSET-003 | 文字，对话框保持打开 | 按 Esc | 关闭窗口，回到同一文档。 | `ai:menu/document` |

子控件没有单列清单 ID。

## 外观

| 状态 | 宽 × 高 | 本机截图名 | 原生字段字体高度 |
|---|---|---|---|
| 常规 | 502 × 502.67 | document-setup.png | 13.33 |
| 文字 | 502 × 502.67 | document-setup-type.png | 13.33 |

### 共用外观

- 标题高 30，底 #F3F3F3。主体 #323232，字段 #262626。页签共用一个组框，活动签底深、字蓝。中文可见字高约 12。
- 出血框左边每隔 88 排一项，微调箭头在左。透明度组选项标题下分隔线约 y=239.33。下方两个按钮间距 4.67。

### 常规

英文为对照译名。截图和控件读数来自简体中文版。

| 控件 | 英文对照 | 左、上、宽、高 | 打开时 |
|---|---|---|---|
| 常规标签 | General tab | 204.67, 52, 46, 20.67 | 选中 |
| 文字标签 | Type tab | 250.67, 52, 46.67, 20.67 | 未选 |
| 页框 | Page frame | 22.67, 62, 456.67, 355.33 | 两页共用 |
| 单位 | Units | 91.33, 82.67, 103.33, 21.33 | pt，蓝色框 |
| 编辑画板 | Edit Artboards | 368, 82.67, 101.33, 21.33 | 按钮 |
| 上出血 | Top bleed | 91.33, 130.67, 82.67, 20 | 0 pt |
| 下出血 | Bottom bleed | 179.33, 130.67, 82.67, 20 | 0 pt |
| 左出血 | Left bleed | 267.33, 130.67, 82.67, 20 | 0 pt |
| 右出血 | Right bleed | 355.33, 130.67, 82.67, 20 | 0 pt |
| 联动 | Link values | 444, 126.67, 24.67, 25.33 | 闭合链条 |
| 轮廓模式显示图像 | Show Images in Outline Mode | 33.33, 163.33, 12, 12 | 关 |
| 突出显示替代字形 | Highlight Substituted Glyphs | 33.33, 188, 12, 12 | 关 |
| 网格大小 | Grid Size | 117.33, 260, 117.33, 21.33 | 中 |
| 网格颜色 | Grid Colors | 117.33, 291.33, 117.33, 20.67 | 浅色 |
| 网格色块一 | First grid swatch | 298.67, 270, 40.67, 26.67 | #FFFFFF |
| 网格色块二 | Second grid swatch | 298.67, 309.33, 40.67, 26.67 | #CCCCCC |
| 网格预览 | Grid preview | 351.33, 270, 64, 64 | 灰白相间 |
| 模拟彩纸 | Simulate Colored Paper | 33.33, 326, 12, 12 | 关 |
| 预设 | Preset | 117.33, 356, 136, 21.33 | 中分辨率 |
| 自定 | Custom | 263.33, 356, 95.33, 21.33 | 按钮 |
| 输出时放弃白色叠印 | Discard White Overprint in Output | 33.33, 388, 12, 12 | 开 |
| 确定 | OK | 290, 439.33, 92.67, 26 | 粗描边 |
| 取消 | Cancel | 387.33, 439.33, 92, 26 | 细描边 |

### 文字

| 控件 | 英文对照 | 左、上、宽、高 | 打开时 |
|---|---|---|---|
| 使用弯引号 | Use Typographer’s Quotes | 33.33, 84, 12, 12 | 开 |
| 语言 | Language | 143.33, 108, 250, 21.33 | 英语（美国） |
| 双引号 | Double Quotes | 143.33, 139.33, 108, 20.67 | 左右双弯引号 |
| 单引号 | Single Quotes | 333.33, 139.33, 68, 20.67 | 左右单弯引号 |
| 上标大小 | Superscript size | 143.33, 186, 64.67, 20.67 | 58.3% |
| 上标位置 | Superscript position | 223.33, 186, 64.67, 20.67 | 33.3% |
| 下标大小 | Subscript size | 143.33, 217.33, 64.67, 20.67 | 58.3% |
| 下标位置 | Subscript position | 223.33, 217.33, 64.67, 20.67 | 33.3% |
| 小型大写字母 | Small Caps | 143.33, 248, 64.67, 20.67 | 70% |
| 导出 | Export | 143.33, 279.33, 142, 20.67 | 保留文本可编辑性 |

## 常规页出血的输入和失焦

使用 1200 × 720 pt 的 RGB 画板。仅选中红色矩形 A，左上角 (180, 140) pt，160 × 100 pt，无描边。画布显示 47.06%（脚本 View.zoom = 1）。每次点框内原生编辑区中心，确认焦点后按 Ctrl+A，键入数字，再按 Tab。先读取 Tab 前的文本，再读取焦点移出后的值。最后按 Esc，仍选中 A，四个测试对象的位置和尺寸未变。

打开时 document-setup-input.png，最后一次 Tab 后 document-setup-input-after.png。坐标相对对话框左上角，按系统 100% 的 px 表示。

四个框均以 0 pt 开始，链条保持闭合。无论在哪一个方向输入，按 Tab 后四个框都显示相同的值。正向越界回到 1728 pt，负向越界回到 0 pt。

本组输入失焦时均未弹出警告。

| 编号 | 起始状态 | 操作 | 结果 | 本机截图 | 清单 ID |
|---|---|---|---|---|---|
| AI-DOCSET-004 | 上出血 原值 0 pt | 点 (141.33, 140)，Ctrl+A，键入 99999，按 Tab | Tab 前 99999，Tab 后 1728 pt。下出血从 0 pt 变为 1728 pt，左出血从 0 pt 变为 1728 pt，右出血从 0 pt 变为 1728 pt。 | document-setup-input-tab-0-99999.png | `ai:menu/document` |
| AI-DOCSET-005 | 上出血 原值 1728 pt | 点 (141.33, 140)，Ctrl+A，键入 -99999，按 Tab | Tab 前 -99999，Tab 后 0 pt。下出血从 1728 pt 变为 0 pt，左出血从 1728 pt 变为 0 pt，右出血从 1728 pt 变为 0 pt。 | document-setup-input-tab-0-minus99999.png | `ai:menu/document` |
| AI-DOCSET-006 | 下出血 原值 0 pt | 点 (229.33, 140)，Ctrl+A，键入 99999，按 Tab | Tab 前 99999，Tab 后 1728 pt。上出血从 0 pt 变为 1728 pt，左出血从 0 pt 变为 1728 pt，右出血从 0 pt 变为 1728 pt。 | document-setup-input-tab-1-99999.png | `ai:menu/document` |
| AI-DOCSET-007 | 下出血 原值 1728 pt | 点 (229.33, 140)，Ctrl+A，键入 -99999，按 Tab | Tab 前 -99999，Tab 后 0 pt。上出血从 1728 pt 变为 0 pt，左出血从 1728 pt 变为 0 pt，右出血从 1728 pt 变为 0 pt。 | document-setup-input-tab-1-minus99999.png | `ai:menu/document` |
| AI-DOCSET-008 | 左出血 原值 0 pt | 点 (317.33, 140)，Ctrl+A，键入 99999，按 Tab | Tab 前 99999，Tab 后 1728 pt。上出血从 0 pt 变为 1728 pt，下出血从 0 pt 变为 1728 pt，右出血从 0 pt 变为 1728 pt。 | document-setup-input-tab-2-99999.png | `ai:menu/document` |
| AI-DOCSET-009 | 左出血 原值 1728 pt | 点 (317.33, 140)，Ctrl+A，键入 -99999，按 Tab | Tab 前 -99999，Tab 后 0 pt。上出血从 1728 pt 变为 0 pt，下出血从 1728 pt 变为 0 pt，右出血从 1728 pt 变为 0 pt。 | document-setup-input-tab-2-minus99999.png | `ai:menu/document` |
| AI-DOCSET-010 | 右出血 原值 0 pt | 点 (405.33, 140)，Ctrl+A，键入 99999，按 Tab | Tab 前 99999，Tab 后 1728 pt。上出血从 0 pt 变为 1728 pt，下出血从 0 pt 变为 1728 pt，左出血从 0 pt 变为 1728 pt。 | document-setup-input-tab-3-99999.png | `ai:menu/document` |
| AI-DOCSET-011 | 右出血 原值 1728 pt | 点 (405.33, 140)，Ctrl+A，键入 -99999，按 Tab | Tab 前 -99999，Tab 后 0 pt。上出血从 1728 pt 变为 0 pt，下出血从 1728 pt 变为 0 pt，左出血从 1728 pt 变为 0 pt。 | document-setup-input-tab-3-minus99999.png | `ai:menu/document` |

## 文字页的输入和失焦

重新打开对话框，点 (276, 62.67) 切换至文字页。使用 1200 × 720 pt 的 RGB 画板。仅选中红色矩形 A，左上角 (180, 140) pt，160 × 100 pt，无描边。画布显示 47.06%（脚本 View.zoom = 1）。每次点框内原生编辑区中心，确认焦点后按 Ctrl+A，键入数字，再按 Tab。先读取 Tab 前的文本，再读取焦点移出后的值。最后按 Esc，仍选中 A，四个测试对象的位置和尺寸未变。

打开时 document-setup-type-input.png，最后一次 Tab 后 document-setup-type-input-after.png。坐标相对对话框左上角，按系统 100% 的 px 表示。

上标与下标的大小从 58.3、位置从 33.3 开始，小型大写字母从 70 开始。百分号在框外。五项输入后分别回到 100 或 0，其余四项没有跟随变化。

本组输入失焦时均未弹出警告。

| 编号 | 起始状态 | 操作 | 结果 | 本机截图 | 清单 ID |
|---|---|---|---|---|---|
| AI-DOCSET-012 | 上标大小 原值 58.3 | 点 (176, 196)，Ctrl+A，键入 99999，按 Tab | Tab 前 99999，Tab 后 100。 | document-setup-type-input-tab-0-99999.png | `ai:menu/document` |
| AI-DOCSET-013 | 上标大小 原值 100 | 点 (176, 196)，Ctrl+A，键入 -99999，按 Tab | Tab 前 -99999，Tab 后 0。 | document-setup-type-input-tab-0-minus99999.png | `ai:menu/document` |
| AI-DOCSET-014 | 上标位置 原值 33.3 | 点 (256, 196)，Ctrl+A，键入 99999，按 Tab | Tab 前 99999，Tab 后 100。 | document-setup-type-input-tab-1-99999.png | `ai:menu/document` |
| AI-DOCSET-015 | 上标位置 原值 100 | 点 (256, 196)，Ctrl+A，键入 -99999，按 Tab | Tab 前 -99999，Tab 后 0。 | document-setup-type-input-tab-1-minus99999.png | `ai:menu/document` |
| AI-DOCSET-016 | 下标大小 原值 58.3 | 点 (176, 226.67)，Ctrl+A，键入 99999，按 Tab | Tab 前 99999，Tab 后 100。 | document-setup-type-input-tab-2-99999.png | `ai:menu/document` |
| AI-DOCSET-017 | 下标大小 原值 100 | 点 (176, 226.67)，Ctrl+A，键入 -99999，按 Tab | Tab 前 -99999，Tab 后 0。 | document-setup-type-input-tab-2-minus99999.png | `ai:menu/document` |
| AI-DOCSET-018 | 下标位置 原值 33.3 | 点 (256, 226.67)，Ctrl+A，键入 99999，按 Tab | Tab 前 99999，Tab 后 100。 | document-setup-type-input-tab-3-99999.png | `ai:menu/document` |
| AI-DOCSET-019 | 下标位置 原值 100 | 点 (256, 226.67)，Ctrl+A，键入 -99999，按 Tab | Tab 前 -99999，Tab 后 0。 | document-setup-type-input-tab-3-minus99999.png | `ai:menu/document` |
| AI-DOCSET-020 | 小型大写字母 原值 70 | 点 (176, 258)，Ctrl+A，键入 99999，按 Tab | Tab 前 99999，Tab 后 100。 | document-setup-type-input-tab-4-99999.png | `ai:menu/document` |
| AI-DOCSET-021 | 小型大写字母 原值 100 | 点 (176, 258)，Ctrl+A，键入 -99999，按 Tab | Tab 前 -99999，Tab 后 0。 | document-setup-type-input-tab-4-minus99999.png | `ai:menu/document` |
