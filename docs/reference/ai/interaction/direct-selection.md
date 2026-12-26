# 直接选择工具（Direct Selection）

Illustrator 2026 30.1.0（136R） · Windows 11 专业版 26200 x64 · 简体中文 · 3840 × 2160，150% · 2026-12-27

共 34 条，实测 34 条。未测开放曲线的方向柄、文字输入焦点和无文档状态。

实机用 Windows 键鼠操作。用 Illustrator 脚本创建测试图形，读取选区、锚点和几何框。用菜单文字和画面核对界面状态。清单只用于关联 ID。 [同名 JSON](direct-selection.json) 含逐条清单 ID。

## 复测条件

- 新建单画板 RGB 文档，1200 × 720 pt。以下坐标以画板左上角为原点，向右、向下为正。矩形用左、上、宽、高表示。拖量用屏幕物理 px，几何读数用 pt。
- 视图中心在画板中心，脚本 View.zoom = 1，窗口显示 47.06%。用 A 的 160 × 100 pt 对应屏幕 160 × 100 px 校准。本机这个视图下，鼠标坐标和画板坐标相差一个固定的原点偏移。
- 同层矩形用普通闭合路径。除 D 外，均有填色、无描边。A 红 (180,140,160,100)，B 蓝 (480,140,100,140)，C 与 A 同色 (710,140,160,100)。D 无填色、黑色描边 2 pt，路径框 (180,390,160,100)。
- E 绿 (480,390,90,100)，F 蓝 (600,390,90,100)，G 紫 (720,390,90,100)。先把 E、F 编为 Inner，再把 Inner 和 G 编为 Outer。锁定 L (940,140,80,100)，隐藏 H (940,390,80,100)，两者与 A 同色。
- 初始显示定界框和边缘。智能参考线和对齐点开启，对齐网格、对齐像素关闭。下表每行按起始状态单独准备。
- 每条矩形按左下、左上、右上、右下的顺序读四个 PathPoint.selected。A 表示锚点选中，L 或 R 表示左或右方向柄选中，N 表示未选。字母是脚本读数的缩写。
- 拖动组中的左上点是 A 的 (180,140)。在拖动中按住修饰键时，先松鼠标再松键。智能参考线和对齐点均开，鼠标终点与锚点实际落点分别记录。

## 关键结果

- 点上边只选中线段。随后拖动这条边，两个端点一起移动。点填色则选整条闭合路径。
- 单点起拖时在途中按住 Alt，会得到由该点和两个相邻点组成的开放路径。提前释放 Alt，结果又变成移动一个点。
- 从未选中的左上点起拖时，Esc 后松手仍提交移动。撤销一次可以还原。

清单中没有独立 ID 的操作包括锚点命中范围、单段拖动、拖动中切换修饰键。表内关联所属工具或面板。

## 选点、选边、选整条路径

| 编号 | 起始状态 | 操作 | 结果 | 撤销 | 清单 ID |
|---|---|---|---|---|---|
| AI-DIRECT-001 | 未选，画布有焦点 | 按 A，单击 (180,140) | 状态栏为直接选择。A 左上点实心，另三点空心。仅左上角显示圆角小圆点。四点状态 RALN。 | 未单独核对 | `ai:tool/Adobe Direct Select Tool` |
| AI-DIRECT-002 | A 左上点选中 | Shift 单击右下点 (340,240) | 左上、右下两点选中，LALA。 | 未单独核对 | `ai:tool/Adobe Direct Select Tool` |
| AI-DIRECT-003 | A 左上、右下已选 | Shift 单击左上点 | 只剩右下，LNRA。 | 原还原项保留 | `ai:tool/Adobe Direct Select Tool` |
| AI-DIRECT-004 | 只选 A 右下 | 单击 (112,100) | 清空选区。 | 未单独核对 | `ai:tool/Adobe Direct Select Tool` |
| AI-DIRECT-005 | 未选 | 单击上边 (235,140) | 选中上边，四角空心，状态 NRLN。两端各有一个方向柄被选。 | 未单独核对 | `ai:tool/Adobe Direct Select Tool` |
| AI-DIRECT-006 | 只选上边 | 单击填色 (223,203) | 四点变实心，AAAA，四角各有圆角小圆点。 | 未单独核对 | `ai:tool/Adobe Direct Select Tool` |
| AI-DIRECT-007 | 选 A 整条 | 单击 E 填色 (550,438) | 只选 E，四点 AAAA。 | 未单独核对 | `ai:tool/Adobe Direct Select Tool` |
| AI-DIRECT-008 | 已选 E | Shift 单击 F 填色 (622,432) | 脚本只返回 Inner，E 和 F 都是 AAAA。G 未选。 | 未单独核对 | `ai:tool/Adobe Direct Select Tool` |
| AI-DIRECT-009 | 选 Inner | 从 (150,109) 框到 (206,169) | 只选 A 左上角，RALN。 | 未单独核对 | `ai:tool/Adobe Direct Select Tool` |
| AI-DIRECT-010 | 只选 A 左上 | Shift 从 (424,115) 框到 (513,186) | A、B 各选中左上角，两条都是 RALN。 | 未单独核对 | `ai:tool/Adobe Direct Select Tool` |
| AI-DIRECT-011 | A、B 各选中左上角 | Shift 从 (151,111) 框到 (214,164) | 移除 A 的左上角，只保留 B 左上角。 | 未单独核对 | `ai:tool/Adobe Direct Select Tool` |
| AI-DIRECT-012 | 只选 B 左上 | 从 (395,322) 框到 (627,519) | 选 E 全部点和 F 左侧两点。返回 F、E，F 为 AALR，E 为 AAAA。 | 原还原项保留 | `ai:tool/Adobe Direct Select Tool` |
| AI-DIRECT-013 | 未选 | 单击锁定的 L (980,217) | 没有选区。 | 未单独核对 | `ai:tool/Adobe Direct Select Tool` |
| AI-DIRECT-014 | 未选 | 单击隐藏的 H 所在位置 (977,468) | 没有选区。 | 未单独核对 | `ai:tool/Adobe Direct Select Tool` |
| AI-DIRECT-015 | 未选 | 单击 D 内部 (256,444) | 没有选区。 | 未单独核对 | `ai:tool/Adobe Direct Select Tool` |
| AI-DIRECT-016 | 未选 | 单击 D 左边 (180,421) | D 为 RLNN，没有实心锚点。 | 未单独核对 | `ai:tool/Adobe Direct Select Tool` |
| AI-DIRECT-017 | 未选，每次在空白处清除上次结果 | 沿 y = 140，从 A 左上角向左偏 3、4、5、6、7、8 px 分别单击 | 3 和 4 px 得到 RALN。5 至 8 px 落空，4 和 5 px 间指针句柄改变，图案没看清。 | 未单独核对 | `ai:tool/Adobe Direct Select Tool` |
| AI-DIRECT-018 | 只选 A 右下角 | 右击 (280,199)，再按 Esc | 保持 LNRA。设为像素级优化、透视灰显。隔离选中的路径、编组、连接、平均、简化、平滑和建立参考线可用。 | 未单独核对 | `ai:tool/Adobe Direct Select Tool` |

## 直接拖动

| 编号 | 起始状态 | 操作 | 结果 | 撤销 | 清单 ID |
|---|---|---|---|---|---|
| AI-DIRECT-019 | 未选 | 从左上点拖到 (213,156) | 左上点落在 (210.5,154.5)，其余三点不动。 | 还原移动，一步 | `ai:tool/Adobe Direct Select Tool`、`ai:menu/undo` |
| AI-DIRECT-020 | 未选 | 从左上点拖到 (226,166)，1/3 处按住 Shift | 只移左上点到 (213.5,173.5)，X、Y 同增 33.5。 | 还原移动，一步 | `ai:tool/Adobe Direct Select Tool`、`ai:menu/undo` |
| AI-DIRECT-021 | 未选 | 从左上点拖到 (214,159)，中间 1/3 按 Shift 再释放 | 左上点到 (212.5,158.5)。 | 还原移动，一步 | `ai:tool/Adobe Direct Select Tool`、`ai:menu/undo` |
| AI-DIRECT-022 | 未选 | 从左上点拖到 (224,162)，1/3 处按住 Ctrl | 只移左上点到 (220.5,160.5)。 | 还原移动，一步 | `ai:tool/Adobe Direct Select Tool`、`ai:menu/undo` |
| AI-DIRECT-023 | 未选 | 从左上点拖到 (211,158)，中间 1/3 按 Ctrl 再释放 | 只移左上点到 (210.5,157.5)。 | 还原移动，一步 | `ai:tool/Adobe Direct Select Tool`、`ai:menu/undo` |
| AI-DIRECT-024 | 未选 | 从左上点拖到 (240,170)，松鼠标前按 Esc，等 380 ms 再松开 | 拖动提示仍在。松手后左上点为 (240.5,170.5)。本次 Esc 没有取消锚点移动。 | 还原移动，一步 | `ai:tool/Adobe Direct Select Tool`、`ai:menu/undo` |
| AI-DIRECT-025 | 未选 | 从上边 (254,140) 拖到 (293,179) | 上边两点变为 (215,175.5) 和 (375,175.5)，底边不变。仍为 NRLN。 | 还原移动，一步 | `ai:tool/Adobe Direct Select Tool`、`ai:menu/undo` |
| AI-DIRECT-026 | 未选 | 从内部 (214,169) 拖到 (252,223) | 整条路径移到 (218,190)，宽高 160 × 100，AAAA。 | 还原移动，一步 | `ai:tool/Adobe Direct Select Tool`、`ai:menu/undo` |
| AI-DIRECT-027 | 未选 | 从左上点拖到 (251,199)，1/3 处按住 Alt | 原 A 仍闭合，四点且未选。新增开放路径，依次为 (180,240)、(244.5,190)、(340,140)。仅选中副本，三个点全选。 | 还原复制，一步 | `ai:tool/Adobe Direct Select Tool`、`ai:menu/undo` |
| AI-DIRECT-028 | 未选 | 从左上点拖到 (218,166)，中间 1/3 按 Alt 再释放 | 总数仍为 9。仅移动左上点到 (216.5,165.5)。 | 还原移动，一步 | `ai:tool/Adobe Direct Select Tool`、`ai:menu/undo` |
| AI-DIRECT-029 | 先点 (240,199) 选 A 全部锚点 | 从左上点拖到 (233,179) | 整条路径移到 (233.5,180)，宽高不变。 | 还原移动，一步 | `ai:tool/Adobe Direct Select Tool`、`ai:menu/undo` |
| AI-DIRECT-030 | 只选 A 左上 | 按 → | 左上点变为 (181,140)，另外三点不动。 | 还原移动，一步 | `ai:tool/Adobe Direct Select Tool`、`ai:menu/undo` |
| AI-DIRECT-031 | 接上条 | 按 Shift+↓ | 左上点到 (181,150)。先撤销回 (181,140)，再撤销回 (180,140)。 | 还原移动，本次一步 | `ai:tool/Adobe Direct Select Tool`、`ai:menu/undo` |

## 临时编组选择

| 编号 | 起始状态 | 操作 | 结果 | 撤销 | 清单 ID |
|---|---|---|---|---|---|
| AI-DIRECT-032 | 未选 | Alt 单击 (530,432) | 选 E 全部点。 | 未单独核对 | `ai:tool/Adobe Direct Select Tool`、`ai:tool/Adobe Direct Object Select Tool` |
| AI-DIRECT-033 | 上一步选 E，隔 610 ms 以上 | 再次 Alt 单击同一点 | 选 Inner，E、F 全选。 | 未单独核对 | `ai:tool/Adobe Direct Select Tool`、`ai:tool/Adobe Direct Object Select Tool` |
| AI-DIRECT-034 | 已选 Inner，隔 610 ms 以上 | 再次 Alt 单击同一点 | 选 Outer，E、F、G 全选。 | 未单独核对 | `ai:tool/Adobe Direct Select Tool`、`ai:tool/Adobe Direct Object Select Tool` |
