# 编组选择工具（Group Selection）

Illustrator 2026 30.1.0（136R） · Windows 11 专业版 26200 x64 · 简体中文 · 3840 × 2160，150% · 2026-12-27

共 28 条，实测 28 条。工具由脚本按清单 ID 切换，状态栏已核对。未测工具栏长按、输入框焦点和无文档状态。

实机用 Windows 键鼠操作。用 Illustrator 脚本创建测试图形，读取选区、锚点和几何框。用菜单文字和画面核对界面状态。清单只用于关联 ID。 [同名 JSON](group-selection.json) 含逐条清单 ID。

## 复测条件

- 新建单画板 RGB 文档，1200 × 720 pt。以下坐标以画板左上角为原点，向右、向下为正。矩形用左、上、宽、高表示。拖量用屏幕物理 px，几何读数用 pt。
- 视图中心在画板中心，脚本 View.zoom = 1，窗口显示 47.06%。用 A 的 160 × 100 pt 对应屏幕 160 × 100 px 校准。本机这个视图下，鼠标坐标和画板坐标相差一个固定的原点偏移。
- 同层矩形用普通闭合路径。除 D 外，均有填色、无描边。A 红 (180,140,160,100)，B 蓝 (480,140,100,140)，C 与 A 同色 (710,140,160,100)。D 无填色、黑色描边 2 pt，路径框 (180,390,160,100)。
- E 绿 (480,390,90,100)，F 蓝 (600,390,90,100)，G 紫 (720,390,90,100)。先把 E、F 编为 Inner，再把 Inner 和 G 编为 Outer。锁定 L (940,140,80,100)，隐藏 H (940,390,80,100)，两者与 A 同色。
- 另用 Ctrl+1 切到 100%，测得 View.zoom = 2.125，A 宽 340 物理 px。下表的 100% 列按原点不变、每 pt 乘 2.125 折算，按各行从左到右列出坐标或位移，保留小数。折算只用于定位，未在 100% 重测吸附或命中范围。系统缩放保持 150%。
- 100% 下左上和宽高的物理 px 分别为 A (382.5,297.5,340,212.5)，B (1020,297.5,212.5,297.5)，C (1508.75,297.5,340,212.5)，D (382.5,828.75,340,212.5)，E (1020,828.75,191.25,212.5)，F (1275,828.75,191.25,212.5)，G (1530,828.75,191.25,212.5)，L (1997.5,297.5,170,212.5)，H (1997.5,828.75,170,212.5)。
- 初始显示定界框和边缘。智能参考线和对齐点开启，对齐网格、对齐像素关闭。下表每行按起始状态单独准备。
- 拖动从 E 的 (526,445) 起。中途按住指从约 1/3 处按到松鼠标。中途按下并释放指只在中间 1/3 的距离内按住该键。

## 关键结果

- 单击同一个成员，选区从路径逐层扩大到最外层。改点另一个成员会改选该成员。
- Shift 可从已选组内单独减去一个成员。选齐子组时，脚本返回子组名称。
- 框选只要碰到路径的一部分，就能选中整条路径。

清单中没有独立 ID 的操作包括重复单击逐层扩大选区、修饰键中途变化。表内关联所属工具或面板。

## 由内到外

| 编号 | 起始状态 | 操作 | 结果 | 100% 折算 (px) | 撤销 | 清单 ID |
|---|---|---|---|---|---|---|
| AI-GROUP-001 | 未选，状态栏显示编组选择 | 单击 E (526,430) | 只选 E，四点全选。 | (1117.75,913.75) | 未单独核对 | `ai:tool/Adobe Direct Object Select Tool` |
| AI-GROUP-002 | 选 E | 隔 610 ms 以上再点 E 的同一位置 | 选 Inner，含 E、F。 | — | 未单独核对 | `ai:tool/Adobe Direct Object Select Tool` |
| AI-GROUP-003 | 选 Inner | 隔 610 ms 以上再点同一位置 | 选 Outer，含 E、F、G。 | — | 未单独核对 | `ai:tool/Adobe Direct Object Select Tool` |
| AI-GROUP-004 | 选 Outer | 隔 610 ms 以上再点同一位置 | 仍选 Outer。 | — | 未单独核对 | `ai:tool/Adobe Direct Object Select Tool` |
| AI-GROUP-005 | 未选 | 单击 E (516,433) | 只选 E。 | (1096.5,920.125) | 未单独核对 | `ai:tool/Adobe Direct Object Select Tool` |
| AI-GROUP-006 | 只选 E | 改点同组的 F (643,462) | 选区改为 F，E 落选。 | (1366.375,981.75) | 未单独核对 | `ai:tool/Adobe Direct Object Select Tool` |
| AI-GROUP-007 | 只选 F | 改点 G (746,435) | 只选 G。 | (1585.25,924.375) | 未单独核对 | `ai:tool/Adobe Direct Object Select Tool` |
| AI-GROUP-008 | 选 Inner | 右击 F (650,458) 后按 Esc | 仍选 Inner。隔离选定的组、取消编组可用。裁剪图像和透视灰显。没有取消全部编组。 | (1381.25,973.25) | 未单独核对 | `ai:tool/Adobe Direct Object Select Tool` |

## 单击与框选

| 编号 | 起始状态 | 操作 | 结果 | 100% 折算 (px) | 撤销 | 清单 ID |
|---|---|---|---|---|---|---|
| AI-GROUP-009 | 未选 | 单击 L (980,178) | 不选锁定对象。 | (2082.5,378.25) | 未单独核对 | `ai:tool/Adobe Direct Object Select Tool` |
| AI-GROUP-010 | 未选 | 单击 H 所在位置 (952,412) | 不选隐藏对象。 | (2023,875.5) | 未单独核对 | `ai:tool/Adobe Direct Object Select Tool` |
| AI-GROUP-011 | 未选 | 单击 D 空心处 (245,431) | 选区为空。 | (520.625,915.875) | 未单独核对 | `ai:tool/Adobe Direct Object Select Tool` |
| AI-GROUP-012 | 未选 | 单击 D 的左边 (180,433) | 选整条 D，四点全选。 | (382.5,920.125) | 未单独核对 | `ai:tool/Adobe Direct Object Select Tool` |
| AI-GROUP-013 | 选 D | 单击 A 左上点 (180,140) | 选整条 A，四点全选。 | (382.5,297.5) | 未单独核对 | `ai:tool/Adobe Direct Object Select Tool` |
| AI-GROUP-014 | 选 A | Shift 单击 E (522,442) | 选 E、A。 | (1109.25,939.25) | 未单独核对 | `ai:tool/Adobe Direct Object Select Tool` |
| AI-GROUP-015 | 选 E、A | Shift 单击 F (645,432) | 选 Inner 和 A。Inner 的两条路径都已选。 | (1370.625,918) | 未单独核对 | `ai:tool/Adobe Direct Object Select Tool` |
| AI-GROUP-016 | 选 Inner 和 A | Shift 单击 E (522,442) | 选 F 和 A。E 单独落选。 | (1109.25,939.25) | 未单独核对 | `ai:tool/Adobe Direct Object Select Tool` |
| AI-GROUP-017 | 选 F 和 A | Ctrl 单击 G (753,441) | 改选整个 Outer。 | (1600.125,937.125) | 未单独核对 | `ai:tool/Adobe Direct Object Select Tool`、`ai:tool/Adobe Select Tool` |
| AI-GROUP-018 | 选 Outer | 从 (102,99) 框到 (203,167) | 只碰到 A 左上角，选 A 全部四点。 | (216.75,210.375) → (431.375,354.875) | 未单独核对 | `ai:tool/Adobe Direct Object Select Tool` |
| AI-GROUP-019 | 选 A | 从 (434,314) 框到 (630,528) | 完整覆盖 E，仅碰到 F 左侧。选中 Inner，E、F 的四点各自全选。 | (922.25,667.25) → (1338.75,1122) | 未单独核对 | `ai:tool/Adobe Direct Object Select Tool` |

## 键盘与拖动

| 编号 | 起始状态 | 操作 | 结果 | 100% 折算 (px) | 撤销 | 清单 ID |
|---|---|---|---|---|---|---|
| AI-GROUP-020 | 选 Inner | 按 Shift+→ | E、F 左上从 (480,390)、(600,390) 变为 (490,390)、(610,390)。 | (1020,828.75) → (1275,828.75) → (1041.25,828.75) → (1296.25,828.75) | 还原移动，一步 | `ai:tool/Adobe Direct Object Select Tool`、`ai:menu/undo` |
| AI-GROUP-021 | 未选 | 从 E 内拖 (+48,+31) | 只选 E。左上到 (530,421)，宽高不变。 | (+102,+65.875) → (1126.25,894.625) | 还原移动，一步 | `ai:tool/Adobe Direct Object Select Tool`、`ai:menu/undo` |
| AI-GROUP-022 | 未选 | 拖 (+48,+31)，中途按住 Shift | 只选 E。左上到 (519.5,429.5)，两轴各移 39.5。 | (+102,+65.875) → (1103.9375,912.6875) | 还原移动，一步 | `ai:tool/Adobe Direct Object Select Tool`、`ai:menu/undo` |
| AI-GROUP-023 | 未选 | 拖 (+48,+31)，中途按住 Alt | 路径数 9 → 10。选中 E 的副本，左上 (525,421)。 | (+102,+65.875) → (1115.625,894.625) | 还原复制，一步 | `ai:tool/Adobe Direct Object Select Tool`、`ai:menu/undo` |
| AI-GROUP-024 | 未选 | 拖 (+48,+31)，中途按住 Ctrl | 只选 E。左上到 (528,421)。 | (+102,+65.875) → (1122,894.625) | 还原移动，一步 | `ai:tool/Adobe Direct Object Select Tool`、`ai:menu/undo` |
| AI-GROUP-025 | 未选 | 拖 (+48,+31)，松手前按 Esc | E 被选中，左上仍在 (480,390)。 | (+102,+65.875) → (1020,828.75) | 没有新增移动，原来的重做移动仍可用 | `ai:tool/Adobe Direct Object Select Tool` |
| AI-GROUP-026 | 未选 | 拖 (+61,+38)，中途按下并释放 Shift | E 左上变为 (541,428)。 | (+129.625,+80.75) → (1149.625,909.5) | 还原移动，一步 | `ai:tool/Adobe Direct Object Select Tool`、`ai:menu/undo` |
| AI-GROUP-027 | 未选 | 拖 (+61,+38)，中途按下并释放 Alt | E 左上变为 (541,428)，共 9 条路径。 | (+129.625,+80.75) → (1149.625,909.5) | 还原移动，一步 | `ai:tool/Adobe Direct Object Select Tool`、`ai:menu/undo` |
| AI-GROUP-028 | 未选 | 拖 (+61,+38)，中途按下并释放 Ctrl | E 左上变为 (541,428)。 | (+129.625,+80.75) → (1149.625,909.5) | 还原移动，一步 | `ai:tool/Adobe Direct Object Select Tool`、`ai:menu/undo` |
