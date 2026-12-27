# 新建段落样式（New Paragraph Style）

Illustrator 2026 30.1.0（136R） · Windows 11 专业版 26200 x64 · 简体中文 · 3840 × 2160，150% · 2026-12-27

15 条记录。已测可见控件与页面切换。未读到窗口调整大小样式。未写入样式，未展开下拉列表、试输数值或测试应用与撤销。“数字”子页未展开。 取可见边界，精度约 1 px。自绘文字精确字号没看清。

坐标和尺寸均为系统缩放 100% 的 px，由实测物理像素除以 1.5，保留至多两位小数。矩形为左、上、宽、高。以各截图左上角为原点。画布缩放不影响界面读数。 [结构化数据](new-paragraph-style.json) 逐状态列出原生文本框和可见内容分组。可见内容为像素边界，点击热区另测。

## 复测

| 编号 | 起始状态 | 操作 | 结果 | 清单 ID |
|---|---|---|---|---|
| AI-NEWPARASTYLE-001 | RGB，1200 × 720 pt，画布 47.06%。选中无描边的红色矩形，160 × 100 pt | 点窗口 ▸ 文字 ▸ 段落样式 ▸ 面板菜单 ▸ 新建段落样式 | 样式名全选，预览已勾，重置面板灰显。摘要有滚动条。 | `ai:panel/Adobe Paragraph Styles Palette`、`ai:menu/Adobe Paragraph Styles Palette` |
| AI-NEWPARASTYLE-002 | 常规，对话框保持打开 | 按 Esc 后从原入口重开，点左栏 (52.67, 117.33) | 大小和行距均为空。下划线、删除线和标准垂直罗马对齐方式均显示横杠。 | `ai:panel/Adobe Paragraph Styles Palette`、`ai:menu/Adobe Paragraph Styles Palette` |
| AI-NEWPARASTYLE-003 | 基本字符格式，对话框保持打开 | 点左栏 (52.67, 139.33) | 右边相邻两行在中文界面都显示“字后加空格”。两行具体作用没看清。 | `ai:panel/Adobe Paragraph Styles Palette`、`ai:menu/Adobe Paragraph Styles Palette` |
| AI-NEWPARASTYLE-004 | 高级字符格式，对话框保持打开 | 点左栏 (52.67, 161.33) | 对齐方式下拉框下方有 5 个空白微调框，未显示单位。 | `ai:panel/Adobe Paragraph Styles Palette`、`ai:menu/Adobe Paragraph Styles Palette` |
| AI-NEWPARASTYLE-005 | 缩进和间距，对话框保持打开 | 点左栏 (52.67, 183.33) | 第一个定位按钮选中，X 显示 0 pt，重复与全部清除灰显。 | `ai:panel/Adobe Paragraph Styles Palette`、`ai:menu/Adobe Paragraph Styles Palette` |
| AI-NEWPARASTYLE-006 | 制表符，对话框保持打开 | 点左栏 (52.67, 205.33) | 右侧只出现书写器与罗马式悬挂标点。 | `ai:panel/Adobe Paragraph Styles Palette`、`ai:menu/Adobe Paragraph Styles Palette` |
| AI-NEWPARASTYLE-007 | 排版，对话框保持打开 | 点左栏 (52.67, 227.33) | 连字为横杠，组内数值与滑杆均灰显，底部方框为空。 | `ai:panel/Adobe Paragraph Styles Palette`、`ai:menu/Adobe Paragraph Styles Palette` |
| AI-NEWPARASTYLE-008 | 连字，对话框保持打开 | 点左栏 (52.67, 249.33) | 三个间距各有三列。自动行距和单字对齐放在下方。全部留空。 | `ai:panel/Adobe Paragraph Styles Palette`、`ai:menu/Adobe Paragraph Styles Palette` |
| AI-NEWPARASTYLE-009 | 字距调整，对话框保持打开 | 点左栏 (52.67, 271.33) | 默认在项目符号页。第一枚有蓝边，位置区灰显。 | `ai:panel/Adobe Paragraph Styles Palette`、`ai:menu/Adobe Paragraph Styles Palette` |
| AI-NEWPARASTYLE-010 | 项目符号和编号，对话框保持打开 | 点左栏 (52.67, 293.33) | 填色与描边都显示问号。色调有读数，但呈灰色。 | `ai:panel/Adobe Paragraph Styles Palette`、`ai:menu/Adobe Paragraph Styles Palette` |
| AI-NEWPARASTYLE-011 | 字符颜色，对话框保持打开 | 点左栏 (52.67, 315.33) | 上部两个下拉框为空。两列共 11 项方框均显示横杠。 | `ai:panel/Adobe Paragraph Styles Palette`、`ai:menu/Adobe Paragraph Styles Palette` |
| AI-NEWPARASTYLE-012 | OpenType 功能，对话框保持打开 | 点左栏 (52.67, 337.33) | 主开关为横杠，下方两个偏移框都灰显。 | `ai:panel/Adobe Paragraph Styles Palette`、`ai:menu/Adobe Paragraph Styles Palette` |
| AI-NEWPARASTYLE-013 | 直排内横排，对话框保持打开 | 点左栏 (52.67, 359.33) | 五个下拉框均空。禁止断字为横杠。 | `ai:panel/Adobe Paragraph Styles Palette`、`ai:menu/Adobe Paragraph Styles Palette` |
| AI-NEWPARASTYLE-014 | 中文排版设置，对话框保持打开 | 点左栏 (52.67, 381.33) | 主开关为横杠。其余字段均为空且灰显。 | `ai:panel/Adobe Paragraph Styles Palette`、`ai:menu/Adobe Paragraph Styles Palette` |
| AI-NEWPARASTYLE-015 | 分行缩排，对话框保持打开 | 按 Esc | 关闭窗口，回到同一文档。 | `ai:panel/Adobe Paragraph Styles Palette`、`ai:menu/Adobe Paragraph Styles Palette` |

子控件没有单列清单 ID。

## 外观

| 状态 | 宽 × 高 | 本机截图名 | 原生字段字体高度 |
|---|---|---|---|
| 常规 | 658.67 × 476.67 | new-paragraph-style.png | 13.33 |
| 基本字符格式 | 658.67 × 476.67 | new-paragraph-style-basic.png | 13.33 |
| 高级字符格式 | 658.67 × 476.67 | new-paragraph-style-advanced.png | 13.33 |
| 缩进和间距 | 658.67 × 476.67 | new-paragraph-style-indents.png | 13.33 |
| 制表符 | 658.67 × 476.67 | new-paragraph-style-tabs.png | 13.33 |
| 排版 | 658.67 × 476.67 | new-paragraph-style-composition.png | 13.33 |
| 连字 | 658.67 × 476.67 | new-paragraph-style-hyphenation.png | 13.33 |
| 字距调整 | 658.67 × 476.67 | new-paragraph-style-justification.png | 13.33 |
| 项目符号和编号 | 658.67 × 476.67 | new-paragraph-style-bullets.png | 13.33 |
| 字符颜色 | 658.67 × 476.67 | new-paragraph-style-color.png | 13.33 |
| OpenType 功能 | 658.67 × 476.67 | new-paragraph-style-opentype.png | 13.33 |
| 直排内横排 | 658.67 × 476.67 | new-paragraph-style-tate.png | 13.33 |
| 中文排版设置 | 658.67 × 476.67 | new-paragraph-style-cjk.png | 13.33 |
| 分行缩排 | 658.67 × 476.67 | new-paragraph-style-warichu.png | 13.33 |

### 共用外观

- 从[段落样式](paragraph-styles.md)面板菜单进入。窗口各页共用名称框、类别、预览和三个底部按钮。
- 内底 #323232，空白编辑框深底 #262626。类别行中心距 22。右栏从 x 131.33 起，页标题下横线 y 110，长约 505.33。
- 数字框为空时，按空白复测。方框区分横杠、勾选和无标记。没有对空值推断属性。

### 常规

英文为对照译名。截图和控件读数来自简体中文版。

| 控件 | 英文对照 | 左、上、宽、高 | 打开时 |
|---|---|---|---|
| 样式名称 | Style Name | 131.33, 52, 221.33, 21.33 | 段落样式1，全选 |
| 类别 | Category | 22, 82.67, 99.33, 310.67 | 14 项，当前显示常规 |
| 样式设置 | Style Settings | 131.33, 122, 178, 14.67 | [ 正常段落样式 ] + |
| 摘要 | Summary | 131.33, 146, 505.33, 219.33 | 类别列表，右侧有滚动条 |
| 预览 | Preview | 23.33, 416.67, 12, 12 | 已选 |
| 重置面板 | Reset Panel | 340, 413.33, 92.67, 26 | 灰显 |
| 确定 | OK | 447.33, 412.67, 92.67, 26 | 粗框 |
| 取消 | Cancel | 544, 412.67, 92.67, 26 | 可用 |

### 基本字符格式

| 控件 | 英文对照 | 左、上、宽、高 | 打开时 |
|---|---|---|---|
| 字体系列 | Font Family | 242.67, 121.33, 166, 20.67 | 空 |
| 字体样式 | Font Style | 242.67, 152, 166, 20.67 | 空 |
| 大小 | Size | 242.67, 183.33, 166, 20.67 | 空 |
| 字偶间距调整 | Kerning | 242.67, 214, 166, 20.67 | 空 |
| 下划线 | Underline | 504, 122, 12, 12 | 横杠 |
| 删除线 | Strikethrough | 504, 148, 12, 12 | 横杠 |
| 行距 | Leading | 503.33, 183.33, 132.67, 21.33 | 空 |
| 字距调整 | Character spacing | 503.33, 215.33, 132.67, 22 | 空 |
| 大小写 | Case | 242.67, 260, 159.33, 21.33 | 空 |
| 位置 | Position | 503.33, 260, 93.33, 21.33 | 空 |
| 对齐方式 | Alignment | 242.67, 291.33, 159.33, 20.67 | 空 |
| 标准垂直罗马对齐方式 | Standard Vertical Roman Alignment | 406, 292, 12, 12 | 横杠 |

### 高级字符格式

| 控件 | 英文对照 | 左、上、宽、高 | 打开时 |
|---|---|---|---|
| 水平缩放 | Horizontal scale | 216.67, 121.33, 132.67, 20.67 | 空 |
| 垂直缩放 | Vertical scale | 216.67, 152, 132.67, 20.67 | 空 |
| 基线偏移 | Baseline Shift | 216.67, 183.33, 132.67, 20.67 | 空 |
| 字符旋转 | Character Rotation | 216.67, 214, 132.67, 20.67 | 空 |
| 比例间距 | Proportional Spacing | 437.33, 121.33, 132.67, 20.67 | 空 |
| 字后加空格（上） | Space above character | 437.33, 152, 132.67, 20.67 | 空 |
| 字后加空格（下） | Space below character | 437.33, 183.33, 132.67, 20.67 | 空 |
| 替代字形 | Alternate Glyphs | 216.67, 267.33, 167.33, 20.67 | 空 |
| 语言 | Language | 216.67, 298, 249.33, 20.67 | 空 |

### 缩进和间距

| 控件 | 英文对照 | 左、上、宽、高 | 打开时 |
|---|---|---|---|
| 对齐方式 | Alignment | 216.67, 121.33, 114.67, 20.67 | 空 |
| 左缩进 | Left Indent | 216.67, 152, 114.67, 20.67 | 空 |
| 首行缩进 | First Line Indent | 216.67, 183.33, 114.67, 20.67 | 空 |
| 右缩进 | Right Indent | 216.67, 214, 114.67, 20.67 | 空 |
| 段前间距 | Space Before | 216.67, 245.33, 114.67, 20.67 | 空 |
| 段后间距 | Space After | 216.67, 276, 114.67, 20.67 | 空 |

### 制表符

| 控件 | 英文对照 | 左、上、宽、高 | 打开时 |
|---|---|---|---|
| 制表符方向 1 至 4 | Tab alignment 1–4 | 131.33, 121.33, 125.33, 23.33 | 第一枚深底，中心距约 34 px |
| 标尺 | Ruler | 131.33, 154.67, 400, 26.67 | 标数 0 至 360，每隔 36 标数 |
| 标尺滚动条 | Ruler scrollbar | 131.33, 181.33, 400, 16 | 滑块靠左 |
| X | X | 216.67, 207.33, 96.67, 20.67 | 0 pt |
| 重复 | Repeat | 323.33, 207.33, 75.33, 20.67 | 灰显 |
| 全部清除 | Clear All | 408, 207.33, 101.33, 20.67 | 灰显 |
| 前导符 | Leader | 216.67, 238, 64.67, 20.67 | 空 |
| 对齐位置 | Align On | 216.67, 268.67, 64.67, 21.33 | 点号，灰显 |

### 排版

| 控件 | 英文对照 | 左、上、宽、高 | 打开时 |
|---|---|---|---|
| 书写器 | Composer | 183.33, 121.33, 167.33, 20.67 | 空 |
| 罗马式悬挂标点 | Roman Hanging Punctuation | 132, 152.67, 12, 12 | 横杠 |

### 连字

| 控件 | 英文对照 | 左、上、宽、高 | 打开时 |
|---|---|---|---|
| 连字 | Hyphenate | 142, 122, 12, 12 | 横杠 |
| 单词长度超过 | Words Longer Than | 252, 146, 115.33, 21.33 | 空，灰显，字母数 |
| 断开前 | After First | 252, 176.67, 115.33, 21.33 | 空，灰显，字母数 |
| 断开后 | Before Last | 252, 208, 115.33, 21.33 | 空，灰显，字母数 |
| 连字符限制 | Hyphen Limit | 252, 238.67, 115.33, 21.33 | 空，灰显，连字符数 |
| 连字区 | Hyphenation Zone | 252, 270, 115.33, 21.33 | 空，灰显，未显示单位 |
| 间距与连字符取舍 | Spacing and hyphenation balance | 253.33, 306.67, 198, 2.67 | 灰显，滑块没看清 |
| 连字大写的单词 | Hyphenate Capitalized Words | 253.33, 336, 12, 12 | 未选，灰显 |

### 字距调整

| 控件 | 英文对照 | 左、上、宽、高 | 打开时 |
|---|---|---|---|
| 单词间距 · 最小值 | Minimum word spacing | 216.67, 146, 96.67, 20.67 | 空 |
| 单词间距 · 所需值 | Desired word spacing | 323.33, 146, 96.67, 20.67 | 空 |
| 单词间距 · 最大值 | Maximum word spacing | 430.67, 146, 96.67, 20.67 | 空 |
| 字母间距 · 最小值 | Minimum letter spacing | 216.67, 177.33, 96.67, 20.67 | 空 |
| 字母间距 · 所需值 | Desired letter spacing | 323.33, 177.33, 96.67, 20.67 | 空 |
| 字母间距 · 最大值 | Maximum letter spacing | 430.67, 177.33, 96.67, 20.67 | 空 |
| 字形间距 · 最小值 | Minimum glyph spacing | 216.67, 208, 96.67, 20.67 | 空 |
| 字形间距 · 所需值 | Desired glyph spacing | 323.33, 208, 96.67, 20.67 | 空 |
| 字形间距 · 最大值 | Maximum glyph spacing | 430.67, 208, 96.67, 20.67 | 空 |
| 自动行距 | Auto Leading | 216.67, 251.33, 96.67, 20.67 | 空 |
| 单字对齐 | Single Word Justification | 216.67, 282, 94, 21.33 | 空 |

### 项目符号和编号

| 控件 | 英文对照 | 左、上、宽、高 | 打开时 |
|---|---|---|---|
| 项目符号 | Bullets | 131.33, 92.67, 52, 16.67 | 下划线 |
| 数字 | Figures | 204, 92.67, 26.67, 13.33 | 未选 |
| 色阶 | Level | 141.33, 150, 89.33, 21.33 | 空，灰显 |
| 无 | None | 260, 150, 32, 32 | 蓝框 |
| 实心圆 | Solid circle | 296, 150, 32, 32 | 浅色底 |
| 短横 | Dash | 332, 150, 32, 32 | 浅色底 |
| 空心圆 | Hollow circle | 368, 150, 32, 32 | 浅色底 |
| 方块 | Square | 404, 150, 32, 32 | 浅色底 |
| 对齐方式 | Alignment | 141.33, 292.67, 95.33, 21.33 | 空，灰显 |
| 左缩进 | Left Indent | 283.33, 292.67, 96, 21.33 | 空，灰显 |
| 首行缩进 | First Line Indent | 426, 292.67, 96.67, 21.33 | 空，灰显 |

### 字符颜色

| 控件 | 英文对照 | 左、上、宽、高 | 打开时 |
|---|---|---|---|
| 填色 | Fill | 131.33, 121.33, 36, 36 | 问号，在前 |
| 描边 | Stroke | 149.33, 139.33, 36, 36 | 问号，部分被挡 |
| 交换填色和描边 | Swap Fill and Stroke | 176, 122, 12, 12 | 箭头 |
| 默认填色和描边 | Default Fill and Stroke | 131.33, 162, 12.67, 12.67 | 白底黑边 |
| 色板列表 | Swatch list | 195.33, 121.33, 300, 150 | 从无、套版色、白、黑起，行距约 19 px |
| 色调 | Tint | 190, 280.67, 133.33, 21.33 | 0%，灰显 |
| 粗细 | Thickness | 190, 312, 84.67, 21.33 | 空，灰显 |
| 叠印填色 | Overprint Fill | 334, 284.67, 12, 12 | 横杠，灰显 |
| 叠印描边 | Overprint Stroke | 334, 316, 12, 12 | 横杠，灰显 |

### OpenType 功能

| 控件 | 英文对照 | 左、上、宽、高 | 打开时 |
|---|---|---|---|
| 数字 | Figures | 190, 121.33, 195.33, 20.67 | 空 |
| 位置 | Position | 190, 152, 195.33, 20.67 | 空 |
| 标准连字 | Standard Ligatures | 132, 184, 12, 12 | 横杠 |
| 上下文替代字 | Contextual Alternates | 132, 209.33, 12, 12 | 横杠 |
| 自由连字 | Discretionary Ligatures | 132, 234, 12, 12 | 横杠 |
| 花饰字 | Swash | 132, 258.67, 12, 12 | 横杠 |
| 文体替代字 | Stylistic Alternates | 132, 284, 12, 12 | 横杠 |
| 标题替代字 | Titling Alternates | 132, 309.33, 12, 12 | 横杠 |
| 序数字 | Ordinals | 238, 184, 12, 12 | 横杠 |
| 分数字 | Fractions | 238, 209.33, 12, 12 | 横杠 |
| 使用等比公制字 | Use Proportional Metrics | 238, 234, 12, 12 | 横杠 |
| 使用水平或垂直样式字 | Use Horizontal or Vertical Alternates | 238, 258.67, 12, 12 | 横杠 |
| 罗马斜体字 | Roman Italics | 238, 284, 12, 12 | 横杠 |
| 风格组合 | Stylistic Sets | 208.67, 336.67, 41.33, 12 | 列表符号和短横线 |

### 直排内横排

| 控件 | 英文对照 | 左、上、宽、高 | 打开时 |
|---|---|---|---|
| 直排内横排 | Tate-chu-yoko | 194, 122, 12, 12 | 横杠 |
| 上 / 下 | Up / Down | 193.33, 146, 133.33, 21.33 | 空，灰显 |
| 左 / 右 | Left / Right | 193.33, 176.67, 133.33, 21.33 | 空，灰显 |

### 中文排版设置

| 控件 | 英文对照 | 左、上、宽、高 | 打开时 |
|---|---|---|---|
| 避头尾集 | Kinsoku set | 222.67, 121.33, 213.33, 20.67 | 空 |
| 避头尾类型 | Kinsoku Type | 222.67, 152, 213.33, 20.67 | 空 |
| 中文标点溢出 | Burasagari | 222.67, 183.33, 213.33, 20.67 | 空 |
| 标点挤压 | Mojikumi | 222.67, 239.33, 213.33, 20.67 | 空 |
| 行距 | Leading | 222.67, 270, 213.33, 20.67 | 空 |
| 禁止断字 | No Break | 223.33, 214.67, 12, 12 | 横杠 |

### 分行缩排

| 控件 | 英文对照 | 左、上、宽、高 | 打开时 |
|---|---|---|---|
| 分行缩排 | Warichu | 207.33, 122, 12, 12 | 横杠 |
| 行数 | Lines | 206, 146, 88.67, 21.33 | 空，灰显 |
| 大小 | Size | 343.33, 146, 88, 21.33 | 空，灰显 |
| 行距 | Leading | 206, 176.67, 89.33, 21.33 | 空，灰显 |
| 对齐方式 | Alignment | 206, 208, 116.67, 20.67 | 空，灰显 |
| 首行最少字符数 | Minimum characters on first line | 245.33, 264, 133.33, 21.33 | 空，灰显 |
| 末行最少字符数 | Minimum characters on last line | 245.33, 294.67, 133.33, 21.33 | 空，灰显 |
