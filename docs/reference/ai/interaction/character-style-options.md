# 字符样式选项（Character Style Options）

Illustrator 2026 30.1.0（136R） · Windows 11 专业版 26200 x64 · 简体中文 · 3840 × 2160，150% · 2026-12-27

8 条记录。已测可见控件与页面切换。未读到窗口调整大小样式。只看内置正常样式，未改动参数、未确认写入。未测试用户自建样式及输入边界。 取可见边界，精度约 1 px。自绘文字精确字号没看清。

坐标和尺寸均为系统缩放 100% 的 px，由实测物理像素除以 1.5，保留至多两位小数。矩形为左、上、宽、高。以各截图左上角为原点。画布缩放不影响界面读数。 [结构化数据](character-style-options.json) 逐状态列出原生文本框和可见内容分组。可见内容为像素边界，点击热区另测。

## 复测

| 编号 | 起始状态 | 操作 | 结果 | 清单 ID |
|---|---|---|---|---|
| AI-CHAROPTIONS-001 | 单画板 RGB，1200 × 720 pt，画布 47.06%，未选对象。面板当前项为正常字符样式 | 点窗口 ▸ 文字 ▸ 字符样式 ▸ 面板菜单 ▸ 字符样式选项 | 名称为正常字符样式。上方没有可见名称输入框。基本字符格式展开，显示字号、行距和对齐信息。 | `ai:panel/Character Styles`、`ai:menu/Character Styles` |
| AI-CHAROPTIONS-002 | 常规，对话框保持打开 | 点左栏 (52.67, 117.33) | 大小 12 pt，行距自动，字距调整 0。标准垂直罗马对齐方式已选。 | `ai:panel/Character Styles`、`ai:menu/Character Styles` |
| AI-CHAROPTIONS-003 | 基本字符格式，对话框保持打开 | 点左栏 (52.67, 139.33) | 水平和垂直缩放 100%。两行都标字后加空格，值都是自动。 | `ai:panel/Character Styles`、`ai:menu/Character Styles` |
| AI-CHAROPTIONS-004 | 高级字符格式，对话框保持打开 | 点左栏 (52.67, 161.33) | 填色黑，描边无。叠印填色可用。 | `ai:panel/Character Styles`、`ai:menu/Character Styles` |
| AI-CHAROPTIONS-005 | 字符颜色，对话框保持打开 | 点左栏 (52.67, 183.33) | 标准连字、上下文替代字已选，另外九项未选。 | `ai:panel/Character Styles`、`ai:menu/Character Styles` |
| AI-CHAROPTIONS-006 | OpenType 功能，对话框保持打开 | 点左栏 (52.67, 205.33) | 未启用。两个灰色偏移框都为 0 pt。 | `ai:panel/Character Styles`、`ai:menu/Character Styles` |
| AI-CHAROPTIONS-007 | 直排内横排，对话框保持打开 | 点左栏 (52.67, 227.33) | 未启用。行数 2，大小 50%，首行和末行最少字符数均为 2。 | `ai:panel/Character Styles`、`ai:menu/Character Styles` |
| AI-CHAROPTIONS-008 | 分行缩排，对话框保持打开 | 按 Esc | 关闭窗口，回到同一文档。 | `ai:panel/Character Styles`、`ai:menu/Character Styles` |

子控件没有单列清单 ID。

## 外观

| 状态 | 宽 × 高 | 本机截图名 | 原生字段字体高度 |
|---|---|---|---|
| 常规 | 658.67 × 476.67 | character-style-options.png | 没读到 |
| 基本字符格式 | 658.67 × 476.67 | character-style-options-basic.png | 13.33 |
| 高级字符格式 | 658.67 × 476.67 | character-style-options-advanced.png | 13.33 |
| 字符颜色 | 658.67 × 476.67 | character-style-options-color.png | 13.33 |
| OpenType 功能 | 658.67 × 476.67 | character-style-options-opentype.png | 没读到 |
| 直排内横排 | 658.67 × 476.67 | character-style-options-tate.png | 13.33 |
| 分行缩排 | 658.67 × 476.67 | character-style-options-warichu.png | 13.33 |

### 共用外观

- 从[字符样式](character-styles.md)的面板菜单打开。系统标题栏高 30，内底 #323232。左列分类中心距 22。右区从 x 131.33 起，标题分隔线 y 110。
- 与[新建字符样式](new-character-style.md)对照，正常样式已有字体、字号、颜色和 OpenType 勾选。常规页的对齐方式摘要还说明直排时按全角字框居中。

### 常规

英文为对照译名。截图和控件读数来自简体中文版。

| 控件 | 英文对照 | 左、上、宽、高 | 打开时 |
|---|---|---|---|
| 样式名称 | Style Name | 68.67, 56.67, 163.33, 14.67 | 正常字符样式，文字标签 |
| 分类 | Category | 22, 82.67, 99.33, 310.67 | 7 项，蓝框 |
| 样式设置 | Style Settings | 131.33, 146, 505.33, 219.33 | 明细可展开，右侧有滚动条 |
| 预览 | Preview | 23.33, 416.67, 12, 12 | 已选 |
| 重置面板 | Reset Panel | 340, 413.33, 92.67, 26 | 灰显 |
| 确定 | OK | 447.33, 412.67, 92.67, 26 | 粗框 |
| 取消 | Cancel | 544, 412.67, 92.67, 26 | 可用 |

### 基本字符格式

| 控件 | 英文对照 | 左、上、宽、高 | 打开时 |
|---|---|---|---|
| 字体系列 | Font Family | 242.67, 121.33, 166, 20.67 | Adobe 宋体 Std L |
| 字体样式 | Font Style | 242.67, 152, 166, 20.67 | 短横 |
| 大小 | Size | 242.67, 183.33, 166, 20.67 | 12 pt |
| 字偶间距调整 | Kerning | 242.67, 214, 166, 20.67 | 自动 |
| 下划线 | Underline | 504, 122, 12, 12 | 未选 |
| 删除线 | Strikethrough | 504, 148, 12, 12 | 未选 |
| 行距 | Leading | 503.33, 183.33, 132.67, 21.33 | 自动 |
| 字距调整 | Character spacing | 503.33, 215.33, 132.67, 22 | 0 |
| 大小写 | Case | 242.67, 260, 159.33, 21.33 | 正常 |
| 位置 | Position | 503.33, 260, 83.33, 21.33 | 正常 |
| 对齐方式 | Alignment | 242.67, 291.33, 159.33, 20.67 | 罗马字基线，框内后段被裁 |
| 标准垂直罗马对齐方式 | Standard Vertical Roman Alignment | 406, 292, 12, 12 | 已选 |

### 高级字符格式

| 控件 | 英文对照 | 左、上、宽、高 | 打开时 |
|---|---|---|---|
| 水平缩放 | Horizontal scale | 216.67, 121.33, 132.67, 20.67 | 100% |
| 垂直缩放 | Vertical scale | 216.67, 152, 132.67, 20.67 | 100% |
| 基线偏移 | Baseline Shift | 216.67, 183.33, 132.67, 20.67 | 0 pt |
| 字符旋转 | Character Rotation | 216.67, 214, 132.67, 20.67 | 0° |
| 比例间距 | Proportional Spacing | 437.33, 121.33, 132.67, 20.67 | 0% |
| 字后加空格（上） | Space above character | 437.33, 152, 132.67, 20.67 | 自动 |
| 字后加空格（下） | Space below character | 437.33, 183.33, 132.67, 20.67 | 自动 |
| 替代字形 | Alternate Glyphs | 216.67, 267.33, 167.33, 20.67 | 默认格式 |
| 语言 | Language | 216.67, 298, 249.33, 20.67 | 英语（美国） |

### 字符颜色

| 控件 | 英文对照 | 左、上、宽、高 | 打开时 |
|---|---|---|---|
| 填色 | Fill | 131.33, 121.33, 36, 36 | 黑色，在前 |
| 描边 | Stroke | 149.33, 139.33, 36, 36 | 无 |
| 交换填色和描边 | Swap Fill and Stroke | 176, 122, 12, 12 | 箭头 |
| 默认填色和描边 | Default Fill and Stroke | 131.33, 162, 12.67, 12.67 | 白底黑边 |
| 色板列表 | Swatch list | 195.33, 121.33, 300, 150 | 黑色行蓝底选中 |
| 色调 | Tint | 190, 280.67, 133.33, 21.33 | 0%，灰显 |
| 粗细 | Thickness | 190, 312, 84.67, 21.33 | 1 pt，灰显 |
| 叠印填色 | Overprint Fill | 334, 284.67, 12, 12 | 未选 |
| 叠印描边 | Overprint Stroke | 334, 316, 12, 12 | 未选，灰显 |

### OpenType 功能

| 控件 | 英文对照 | 左、上、宽、高 | 打开时 |
|---|---|---|---|
| 数字 | Figures | 190, 121.33, 195.33, 20.67 | 默认数字 |
| 位置 | Position | 190, 152, 195.33, 20.67 | 默认位置 |
| 标准连字 | Standard Ligatures | 132, 184, 12, 12 | 已选 |
| 上下文替代字 | Contextual Alternates | 132, 209.33, 12, 12 | 已选 |
| 自由连字 | Discretionary Ligatures | 132, 234, 12, 12 | 未选 |
| 花饰字 | Swash | 132, 258.67, 12, 12 | 未选 |
| 文体替代字 | Stylistic Alternates | 132, 284, 12, 12 | 未选 |
| 标题替代字 | Titling Alternates | 132, 309.33, 12, 12 | 未选 |
| 序数字 | Ordinals | 238, 184, 12, 12 | 未选 |
| 分数字 | Fractions | 238, 209.33, 12, 12 | 未选 |
| 使用等比公制字 | Use Proportional Metrics | 238, 234, 12, 12 | 未选 |
| 使用水平或垂直样式字 | Use Horizontal or Vertical Alternates | 238, 258.67, 12, 12 | 未选 |
| 罗马斜体字 | Roman Italics | 238, 284, 12, 12 | 未选 |
| 风格组合 | Stylistic Sets | 208.67, 336.67, 41.33, 12 | 列表符号和短横线 |

### 直排内横排

| 控件 | 英文对照 | 左、上、宽、高 | 打开时 |
|---|---|---|---|
| 直排内横排 | Tate-chu-yoko | 194, 122, 12, 12 | 未选 |
| 上 / 下 | Up / Down | 193.33, 146, 133.33, 21.33 | 0 pt，灰显 |
| 左 / 右 | Left / Right | 193.33, 176.67, 133.33, 21.33 | 0 pt，灰显 |

### 分行缩排

| 控件 | 英文对照 | 左、上、宽、高 | 打开时 |
|---|---|---|---|
| 分行缩排 | Warichu | 207.33, 122, 12, 12 | 未选 |
| 行数 | Lines | 206, 146, 88.67, 21.33 | 2，灰显 |
| 大小 | Size | 343.33, 146, 88, 21.33 | 50%，灰显 |
| 行距 | Leading | 206, 176.67, 89.33, 21.33 | 0 pt，灰显 |
| 对齐方式 | Alignment | 206, 208, 116.67, 20.67 | 默认对齐方式，灰显 |
| 首行最少字符数 | Minimum characters on first line | 245.33, 264, 133.33, 21.33 | 2，灰显 |
| 末行最少字符数 | Minimum characters on last line | 245.33, 294.67, 133.33, 21.33 | 2，灰显 |
