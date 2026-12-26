# 选择工具和选择菜单（Selection）

Illustrator 2026 30.1.0（136R） · Windows 11 专业版 26200 x64 · 简体中文 · 3840 × 2160，150% · 2026-12-27

共 64 条，实测 64 条。本机 Ctrl+Shift+A 被占用。未测无文档、多画板、文字编辑焦点和连续按住方向键。定界框、吸附、隔离另测。

实机用 Windows 键鼠操作。用 Illustrator 脚本创建测试图形，读取选区、锚点和几何框。用菜单文字和画面核对界面状态。清单只用于关联 ID。 最后一节只用 executeMenuCommand 调用真实菜单命令，起始选择由脚本设置。该节未核对键盘焦点和撤销。 [同名 JSON](selection.json) 含逐条清单 ID。

## 复测条件

- 新建单画板 RGB 文档，1200 × 720 pt。以下坐标以画板左上角为原点，向右、向下为正。矩形用左、上、宽、高表示。拖量用屏幕物理 px，几何读数用 pt。
- 视图中心在画板中心，脚本 View.zoom = 1，窗口显示 47.06%。用 A 的 160 × 100 pt 对应屏幕 160 × 100 px 校准。本机这个视图下，鼠标坐标和画板坐标相差一个固定的原点偏移。
- 同层矩形用普通闭合路径。除 D 外，均有填色、无描边。A 红 (180,140,160,100)，B 蓝 (480,140,100,140)，C 与 A 同色 (710,140,160,100)。D 无填色、黑色描边 2 pt，路径框 (180,390,160,100)。
- E 绿 (480,390,90,100)，F 蓝 (600,390,90,100)，G 紫 (720,390,90,100)。先把 E、F 编为 Inner，再把 Inner 和 G 编为 Outer。锁定 L (940,140,80,100)，隐藏 H (940,390,80,100)，两者与 A 同色。
- 另用 Ctrl+1 切到 100%，测得 View.zoom = 2.125，A 宽 340 物理 px。下表的 100% 列按原点不变、每 pt 乘 2.125 折算，按各行从左到右列出坐标或位移，保留小数。折算只用于定位，未在 100% 重测吸附或命中范围。系统缩放保持 150%。
- 100% 下左上和宽高的物理 px 分别为 A (382.5,297.5,340,212.5)，B (1020,297.5,212.5,297.5)，C (1508.75,297.5,340,212.5)，D (382.5,828.75,340,212.5)，E (1020,828.75,191.25,212.5)，F (1275,828.75,191.25,212.5)，G (1530,828.75,191.25,212.5)，L (1997.5,297.5,170,212.5)，H (1997.5,828.75,170,212.5)。
- 初始显示定界框和边缘。智能参考线和对齐点开启，对齐网格、对齐像素关闭。下表每行按起始状态单独准备。
- 选择工具（Selection Tool，V）在画布上操作。移动组各条均从 A 内部 (245,185) 起拖，先松鼠标再松仍按住的修饰键。尺寸不含描边。

## 关键结果

- Shift 起拖要区分按下时的选区。未选中时能约束到 45°。已经选中 A 时从内部按 Shift 起拖，A 被移出选区。拖到一半再按 Shift 仍能约束移动。
- Alt 在拖动中途按下并保持到松鼠标就能复制。松鼠标前释放 Alt，结果是移动。撤销菜单分别显示复制和移动。
- 普通全选跳过隐藏和锁定对象。「同一图层上的所有对象」把二者列入选区，也把隐藏对象的位置算进定界框。
- 右击不会自动用指针下的对象替换选区。判断菜单内容时先看当前选区。

清单中没有独立 ID 的操作包括加选和减选、框选、右键菜单差异、拖动中切换修饰键、方向键微移。表内关联所属工具或面板。

## 单击和框选

| 编号 | 起始状态 | 操作 | 结果 | 100% 折算 (px) | 撤销 | 清单 ID |
|---|---|---|---|---|---|---|
| AI-SELECT-001 | 画布有焦点，未选 | 按 V，单击 (260,190) | 只选 A。四个锚点全选，显示四角和四边中点共八个方形手柄。 | (552.5,403.75) | 后续加选后仍可重做上一次移动 | `ai:tool/Adobe Select Tool` |
| AI-SELECT-002 | 选 A | Shift 单击 B (530,210) | B、A 同时选中，脚本按 B、A 的顺序返回。 | (1126.25,446.25) | 编辑菜单仍可重做移动 | `ai:tool/Adobe Select Tool` |
| AI-SELECT-003 | 选 A、B | Shift 单击 A (250,190) | 只剩 B。 | (531.25,403.75) | 未单独核对 | `ai:tool/Adobe Select Tool` |
| AI-SELECT-004 | 选 B | 单击空白 (98,109) | 选区为空。 | (208.25,231.625) | 未单独核对 | `ai:tool/Adobe Select Tool` |
| AI-SELECT-005 | 未选 | 单击锁定的 L (980,200) | 选区为空。 | (2082.5,425) | 未单独核对 | `ai:tool/Adobe Select Tool` |
| AI-SELECT-006 | 未选 | 单击隐藏的 H 所在位置 (970,422) | 选区为空。 | (2061.25,896.75) | 未单独核对 | `ai:tool/Adobe Select Tool` |
| AI-SELECT-007 | 未选 | 单击 D 的内部 (241,434) | 没有选中 D。 | (512.125,922.25) | 未单独核对 | `ai:tool/Adobe Select Tool` |
| AI-SELECT-008 | 未选 | 单击 D 左边线 (180,444) | 选中整条 D，四点全选。 | (382.5,943.5) | 未单独核对 | `ai:tool/Adobe Select Tool` |
| AI-SELECT-009 | 选 D | 单击 E 的填色 (530,430) | 选区只列 Outer。E、F、G 的锚点都选中，D 取消。 | (1126.25,913.75) | 未单独核对 | `ai:tool/Adobe Select Tool` |
| AI-SELECT-010 | 选 Outer | 从 (130,90) 向右下框到 (200,161) | 框只盖住 A 左上角，结果只选 A 整体。Outer 取消。 | (276.25,191.25) → (425,342.125) | 未单独核对 | `ai:tool/Adobe Select Tool` |
| AI-SELECT-011 | 选 A | Shift 从 (420,100) 框到 (500,280) | 框只盖住 B 左侧 20 px，选区变为 A、B。 | (892.5,212.5) → (1062.5,595) | 未单独核对 | `ai:tool/Adobe Select Tool` |
| AI-SELECT-012 | 选 A、B | Shift 从 (920,285) 向左上框到 (698,120) | 加选 C，A、B 仍选中。 | (1955,605.625) → (1483.25,255) | 未单独核对 | `ai:tool/Adobe Select Tool` |
| AI-SELECT-013 | 选 A、B、C | 从 (130,320) 框到 (1050,550) | 改选 D 和 Outer，跳过隐藏的 H。 | (276.25,680) → (2231.25,1168.75) | 未单独核对 | `ai:tool/Adobe Select Tool` |
| AI-SELECT-014 | 选 D 和 Outer | 按 Ctrl+A | 选区为 Outer、D、C、B、A。共五个顶层对象、七条路径，L、H 都不在内。 | — | 编辑菜单仍可重做移动 | `ai:tool/Adobe Select Tool`、`ai:menu/selectall` |
| AI-SELECT-015 | 选 A | 点「选择 → 取消选择」 | 选区为空。键位表列 Ctrl+Shift+A，本机该键被外部程序占用，未验证快捷键在 Illustrator 内的行为。 | — | 未单独核对 | `ai:tool/Adobe Select Tool`、`ai:menu/deselectall` |
| AI-SELECT-016 | 已结束重新选择，选中 Outer、C、B、A，未在拖动 | 按 Esc | 四个对象仍选中。 | — | 未单独核对 | `ai:tool/Adobe Select Tool` |
| AI-SELECT-017 | 选 Outer、C、B、A | 单击空白 (70,110) | 选区为空。 | (148.75,233.75) | 未单独核对 | `ai:tool/Adobe Select Tool` |

## 命中范围和选区切换

| 编号 | 起始状态 | 操作 | 结果 | 100% 折算 (px) | 撤销 | 清单 ID |
|---|---|---|---|---|---|---|
| AI-SELECT-018 | 未选，指针在 D 左侧，y = 432 | 每次清空选区，再从路径中心线向左偏 2、4、5、6、8、10、12 px 分别单击 | 2、4 px 选中 D，5、6、8、10、12 px 落空。4 和 5 px 处的系统指针句柄不同，具体图形没看清。只测了左侧，距离包含 1 px 半描边。 | — | 未单独核对 | `ai:tool/Adobe Select Tool` |
| AI-SELECT-019 | 选 A | Ctrl 单击 E (522,425) | 只选中 E，四点全选。没有选中 Inner 或 Outer。 | (1109.25,903.125) | 未单独核对 | `ai:tool/Adobe Select Tool`、`ai:tool/Adobe Direct Select Tool` |
| AI-SELECT-020 | 选 A、B | 按住 Shift，从 (421,116) 框到 (593,302) | B 从选区移除，只剩 A。 | (894.625,246.5) → (1260.125,641.75) | 未单独核对 | `ai:tool/Adobe Select Tool` |
| AI-SELECT-021 | 未选，单画板 | 按 Ctrl+Alt+A | 选中 Outer、D、C、B、A。选择菜单里的启动全局编辑灰显，存储所选对象可点。 | — | 未单独核对 | `ai:tool/Adobe Select Tool`、`ai:menu/selectallinartboard` |
| AI-SELECT-022 | 选 B，A、B、C 从下到上排列 | 点「选择 → 上方的下一个对象」 | 只选 C。 | — | 编辑菜单出现撤消选择，步数未测 | `ai:tool/Adobe Select Tool`、`ai:menu/Selection Hat 8` |
| AI-SELECT-023 | 选 C | 点「选择 → 下方的下一个对象」 | 只选 B。 | — | 编辑菜单出现撤消选择，步数未测 | `ai:tool/Adobe Select Tool`、`ai:menu/Selection Hat 9` |
| AI-SELECT-024 | 选 B | 点「选择 → 反向」 | 选 Outer、D、C、A。跳过 L、H。 | — | 未单独核对 | `ai:tool/Adobe Select Tool`、`ai:menu/Inverse menu item` |
| AI-SELECT-025 | 未选 | 按 ← | 选区仍为空。 | — | 未单独核对 | `ai:tool/Adobe Select Tool` |

## 根据属性选择与重新选择

| 编号 | 起始状态 | 操作 | 结果 | 100% 折算 (px) | 撤销 | 清单 ID |
|---|---|---|---|---|---|---|
| AI-SELECT-026 | 选 A | 点「选择 → 相同 → 填充颜色」 | 选 A 和 C。L、H 同色但不加入。 | — | 还原选择相同的填充颜色，Ctrl+Z 一次只剩 A | `ai:tool/Adobe Select Tool`、`ai:menu/Find Fill Color menu item`、`ai:menu/undo` |
| AI-SELECT-027 | 用上条得到 A、C，再单击空白 (116,81) 清空 | 按 Ctrl+6 | 重新选中 A、C。 | (246.5,172.125) | 仍显示还原选择相同的填充颜色 | `ai:tool/Adobe Select Tool`、`ai:menu/Find Reselect menu item` |
| AI-SELECT-028 | 用相同填充颜色选过 A、C，再单击 B (518,164) | 按 Ctrl+6 | 只选 B。 | (1100.75,348.5) | 仍显示还原选择相同的填充颜色 | `ai:tool/Adobe Select Tool`、`ai:menu/Find Reselect menu item` |
| AI-SELECT-029 | 接上条。单击 A (238,202)，点「选择 → 取消选择」，回读为空 | 点「选择 → 重新选择」 | 选 A、C，超过最后一次单击选中的范围。 | (505.75,429.25) | 仍显示还原选择相同的填充颜色 | `ai:tool/Adobe Select Tool`、`ai:menu/Find Reselect menu item`、`ai:menu/deselectall` |
| AI-SELECT-030 | 只选 B | 点「选择 → 对象 → 同一图层上的所有对象」 | 选区列 H、L、Outer、D、C、B、A。H.hidden、L.locked 仍为真，二者 selected 也为真。定界框包括 H 的位置，画布仍看不到 H 的填色。 | — | 仍显示还原选择相同的填充颜色 | `ai:tool/Adobe Select Tool`、`ai:menu/Selection Hat 3` |
| AI-SELECT-031 | 接上条 | 单击空白 (88,65) | H、L 的 selected 都变为假，隐藏和锁定标志不变。 | (187,138.125) | 未单独核对 | `ai:tool/Adobe Select Tool` |

## 移动和复制

| 编号 | 起始状态 | 操作 | 结果 | 100% 折算 (px) | 撤销 | 清单 ID |
|---|---|---|---|---|---|---|
| AI-SELECT-032 | 选 A | 按 → 一次 | A 左上变为 (181,140)，大小不变。 | (384.625,297.5) | 还原移动，Ctrl+Z 一次回原位 | `ai:tool/Adobe Select Tool`、`ai:menu/undo` |
| AI-SELECT-033 | 选 A | 按 Shift+↓ 一次 | A 左上变为 (180,150)。 | (382.5,318.75) | 还原移动，一步。随后显示重做移动 | `ai:tool/Adobe Select Tool`、`ai:menu/undo` |
| AI-SELECT-034 | 选 A | 拖 (+92,+38) | 左上 (272,180)。横移 92，纵移 40。 | (+195.5,+80.75) → (578,382.5) | 还原移动，一步 | `ai:tool/Adobe Select Tool`、`ai:menu/undo` |
| AI-SELECT-035 | 未选 | 按住 Shift，拖 (+108,+23) | 左上 (288,140)，只沿水平方向移动。 | (+229.5,+48.875) → (612,297.5) | 还原移动，一步 | `ai:tool/Adobe Select Tool`、`ai:menu/undo` |
| AI-SELECT-036 | 先单击 A (244,170) 选中 | 按住 Shift，拖 (+107,+28) | A 取消选择，左上仍为 (180,140)，总数 9。松手后不再选中任何对象。 | (518.5,361.25) → (+227.375,+59.5) → (382.5,297.5) | 未单独核对 | `ai:tool/Adobe Select Tool` |
| AI-SELECT-037 | 未选 | 按住 Shift，拖 (+90,+72) | 左上 (260.5,220.5)，两轴各增加 80.5。 | (+191.25,+153) → (553.5625,468.5625) | 还原移动，一步 | `ai:tool/Adobe Select Tool`、`ai:menu/undo` |
| AI-SELECT-038 | 未选 | 按住 Shift，拖 (+22,+103) | 左上 (180,240)，只沿竖直方向移动 100。 | (+46.75,+218.875) → (382.5,510) | 还原移动，一步 | `ai:tool/Adobe Select Tool`、`ai:menu/undo` |
| AI-SELECT-039 | 选 A | 拖 (+106,+28)，约 1/3 处按住 Shift | 左上 (286,140)，纵移为 0。 | (+225.25,+59.5) → (607.75,297.5) | 还原移动，一步 | `ai:tool/Adobe Select Tool`、`ai:menu/undo` |
| AI-SELECT-040 | 选 A | 拖 (+105,+31)，中间 1/3 按住 Shift，松开后继续拖 | 左上 (285,171)，最终两轴均自由移动。 | (+223.125,+65.875) → (605.625,363.375) | 还原移动，一步 | `ai:tool/Adobe Select Tool`、`ai:menu/undo` |
| AI-SELECT-041 | 选 A | 按住 Alt，拖 (+100,+57) | 路径总数 9 → 10。只选中左上为 (280,197) 的 A。 | (+212.5,+121.125) → (595,418.625) | 还原复制，一步 | `ai:tool/Adobe Select Tool`、`ai:menu/undo` |
| AI-SELECT-042 | 选 A | 拖 (+123,+78)，约 1/3 处按住 Alt | 总数变为 10，只选中左上为 (303,218) 的副本。 | (+261.375,+165.75) → (643.875,463.25) | 还原复制，一步 | `ai:tool/Adobe Select Tool`、`ai:menu/undo` |
| AI-SELECT-043 | 选 A | 拖 (+111,+63)，中间 1/3 按住 Alt，松开后继续拖 | 总数仍为 9，A 移到 (291,203)。 | (+235.875,+133.875) → (618.375,431.375) | 还原移动，一步 | `ai:tool/Adobe Select Tool`、`ai:menu/undo` |
| AI-SELECT-044 | 选 A | 拖 (+104,+59)，约 1/3 处按住 Ctrl | 总数仍为 9，A 移到 (284,199)。 | (+221,+125.375) → (603.5,422.875) | 还原移动，一步 | `ai:tool/Adobe Select Tool`、`ai:menu/undo` |
| AI-SELECT-045 | 选 A | 拖 (+113,+28)，中间 1/3 按住 Ctrl，松开后继续拖 | A 移到 (293,168)，原宽高不变。 | (+240.125,+59.5) → (622.625,357) | 还原移动，一步 | `ai:tool/Adobe Select Tool`、`ai:menu/undo` |
| AI-SELECT-046 | 选 A | 拖 (+119,+56)，按住鼠标按 Esc，再松鼠标 | 仍选 A，左上回到 (180,140)，共 9 条路径。 | (+252.875,+119) → (382.5,297.5) | 未出现还原移动 | `ai:tool/Adobe Select Tool` |
| AI-SELECT-047 | 未选 | 拖 (+102,+76)，约 1/3 处同时按住 Alt 和 Shift | 原件留在 (180,140)，选中副本 (269.5,229.5)。两轴各移 89.5。 | (+216.75,+161.5) → (382.5,297.5) → (572.6875,487.6875) | 还原复制，一步 | `ai:tool/Adobe Select Tool`、`ai:menu/undo` |
| AI-SELECT-048 | 选 A | 按 ↓、←、Shift+↑，每次松键后读数 | 左上依次为 (180,141)、(179,141)、(179,131)。 | (382.5,299.625) → (380.375,299.625) → (380.375,278.375) | 还原移动，按三次 Ctrl+Z 逐步倒回 (179,141)、(180,141)、(180,140) | `ai:tool/Adobe Select Tool`、`ai:menu/undo`、`ai:menu/redo` |

## 右键菜单

| 编号 | 起始状态 | 操作 | 结果 | 100% 折算 (px) | 撤销 | 清单 ID |
|---|---|---|---|---|---|---|
| AI-SELECT-049 | 未选 | 右击空白 (135,110)，查看后 Esc | 剪切、复制、对齐字形和导出所选项目灰显。可用放大、缩小、显示标尺、显示网格、隐藏参考线、锁定参考线、选择子菜单和轮廓。 | (286.875,233.75) | 未单独核对 | `ai:tool/Adobe Select Tool` |
| AI-SELECT-050 | 未选 | 右击 A (233,171)，再按 Esc | 没有自动选 A。菜单和空白处相同。 | (495.125,363.375) | 未单独核对 | `ai:tool/Adobe Select Tool` |
| AI-SELECT-051 | 未选 | 右击 E (523,440)，再按 Esc | 没有选中 E 或 Outer。菜单和空白处相同。 | (1111.375,935) | 未单独核对 | `ai:tool/Adobe Select Tool` |
| AI-SELECT-052 | 选 A | 右击 B (508,202)，再按 Esc | 仍只选 A。出现隔离选中的路径、编组、连接、平均、简化、平滑、建立剪切蒙版、建立复合路径、建立参考线。透视灰显。变换、排列、选择和导出所选项目可用。 | (1079.5,429.25) | 未单独核对 | `ai:tool/Adobe Select Tool` |
| AI-SELECT-053 | 选 A、B | 右击空白 (135,124)，再按 Esc | 两者仍选中。与单路径相比，隔离选中的路径和对齐字形消失，平滑下方出现路径上的对象。 | (286.875,263.5) | 未单独核对 | `ai:tool/Adobe Select Tool` |
| AI-SELECT-054 | 选 Outer | 右击 E (530,431)，再按 Esc | 仍选 Outer。裁剪图像灰显，隔离选定的组、取消编组、取消全部编组、简化和平滑可用。没有单路径的连接、平均和建立复合路径。 | (1126.25,915.875) | 未单独核对 | `ai:tool/Adobe Select Tool` |

## 脚本调用菜单命令

| 编号 | 起始状态 | 操作 | 结果 | 100% 折算 (px) | 撤销 | 清单 ID |
|---|---|---|---|---|---|---|
| AI-SELECT-055 | 只选 A | 调用「相同 → 填色和描边」 | A、C。锁定 L 和隐藏 H 没有入选。 | — | 未单独核对 | `ai:menu/Find Fill & Stroke menu item` |
| AI-SELECT-056 | 只选 A | 调用「相同 → 外观」 | A、C。 | — | 未单独核对 | `ai:menu/Find Appearance menu item` |
| AI-SELECT-057 | 只选 A | 调用「相同 → 外观属性」 | Outer、D、C、B、A，包含不同填色的 B 和只有描边的 D。 | — | 未单独核对 | `ai:menu/Find Appearance Attributes menu item` |
| AI-SELECT-058 | 只选 A | 调用「相同 → 混合模式」 | Outer、D、C、B、A。 | — | 未单独核对 | `ai:menu/Find Blending Mode menu item` |
| AI-SELECT-059 | 只选 A | 调用「相同 → 不透明度」 | Outer、D、C、B、A。 | — | 未单独核对 | `ai:menu/Find Opacity menu item` |
| AI-SELECT-060 | 只选 A | 调用「相同 → 描边颜色」 | Outer、C、B、A。它们没有描边，D 落选。 | — | 未单独核对 | `ai:menu/Find Stroke Color menu item` |
| AI-SELECT-061 | 只选 A | 调用「相同 → 描边粗细」 | Outer、C、B、A。D 落选。 | — | 未单独核对 | `ai:menu/Find Stroke Weight menu item` |
| AI-SELECT-062 | 只选 D | 调用「相同 → 描边粗细」 | 仍只选 D。 | — | 未单独核对 | `ai:menu/Find Stroke Weight menu item` |
| AI-SELECT-063 | 只选 A | 调用「相同 → 图形样式」 | 仍只选 A。 | — | 未单独核对 | `ai:menu/Find Style menu item` |
| AI-SELECT-064 | 选 A、B | 调用「反向」 | 选区变为 Outer、D、C。 | — | 未单独核对 | `ai:menu/Inverse menu item` |
