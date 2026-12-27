# 匹配颜色、替换颜色和黑白输入边界

Photoshop 27.3.1 · Windows 11 专业版 26200 · 简体中文 · 2026-12-27。实测 24 条。

15 个输入框，15 个读到范围。RGB 8 位，1280 × 900 px，普通像素层 A 有蓝色矩形，无选区。用菜单命令打开窗口，对应字段依次测试。点输入框，按 Ctrl+A 全选，输入后用 Tab 移走焦点。每项读回并核对原值。整窗用 Esc 取消。未提交到图层。

“提示”表示从越界警告直接读取两端。“双向输入”表示分别输入大正数和大负数，记录移走焦点后自动改写的值。仅测试当前选项组合与单位。初始显示值可能受本次打开状态影响。单位未标明的保留空值。

匹配颜色未选来源文档。替换颜色保持初始的选区预览。黑白的六个颜色分量在未勾色调的状态测试，色相和饱和度只在勾选色调后测试。

[match-ranges.json](match-ranges.json) 与下表同序。

| 编号 | 前提 | 操作 | 结果 |
| --- | --- | --- | --- |
| PS-MATCHRANGE-001 | 匹配颜色，明亮度为 100 | 框内全选，键入 9999，按 Tab | 提示 1 至 200，Enter 确认后显示 200。 |
| PS-MATCHRANGE-002 | 匹配颜色，颜色强度为 100 | 框内全选，键入 9999，按 Tab | 提示 1 至 200，Enter 确认后显示 200。 |
| PS-MATCHRANGE-003 | 匹配颜色，渐隐为 0 | 框内全选，键入 9999，按 Tab | 提示 0 至 100，Enter 确认后显示 100。 |
| PS-MATCHRANGE-004 | 替换颜色，颜色容差为 40 | 框内全选，键入 9999，按 Tab | 提示 0 至 200，Enter 确认后显示 200。 |
| PS-MATCHRANGE-005 | 替换颜色，色相为 0 | 框内全选，键入 9999，按 Tab | 提示 -180 至 180，Enter 确认后显示 +180。 |
| PS-MATCHRANGE-006 | 替换颜色，饱和度为 0 | 框内全选，键入 9999，按 Tab | 提示 -100 至 100，Enter 确认后显示 +100。 |
| PS-MATCHRANGE-007 | 替换颜色，明度为 0 | 框内全选，键入 9999，按 Tab | 提示 -100 至 100，Enter 确认后显示 +100。 |
| PS-MATCHRANGE-008 | 黑白，红为 40% | 框内全选，键入 9999，按 Tab | 没有范围弹窗，离开后显示 300%。 |
| PS-MATCHRANGE-009 | 黑白，红为 40% | 框内全选，键入 -9999，按 Tab | 没有范围弹窗，离开后显示 -200%。 |
| PS-MATCHRANGE-010 | 黑白，黄为 60% | 框内全选，键入 9999，按 Tab | 没有范围弹窗，离开后显示 300%。 |
| PS-MATCHRANGE-011 | 黑白，黄为 60% | 框内全选，键入 -9999，按 Tab | 没有范围弹窗，离开后显示 -200%。 |
| PS-MATCHRANGE-012 | 黑白，绿为 40% | 框内全选，键入 9999，按 Tab | 没有范围弹窗，离开后显示 300%。 |
| PS-MATCHRANGE-013 | 黑白，绿为 40% | 框内全选，键入 -9999，按 Tab | 没有范围弹窗，离开后显示 -200%。 |
| PS-MATCHRANGE-014 | 黑白，青为 60% | 框内全选，键入 9999，按 Tab | 没有范围弹窗，离开后显示 300%。 |
| PS-MATCHRANGE-015 | 黑白，青为 60% | 框内全选，键入 -9999，按 Tab | 没有范围弹窗，离开后显示 -200%。 |
| PS-MATCHRANGE-016 | 黑白，蓝为 20% | 框内全选，键入 9999，按 Tab | 没有范围弹窗，离开后显示 300%。 |
| PS-MATCHRANGE-017 | 黑白，蓝为 20% | 框内全选，键入 -9999，按 Tab | 没有范围弹窗，离开后显示 -200%。 |
| PS-MATCHRANGE-018 | 黑白，洋红为 80% | 框内全选，键入 9999，按 Tab | 没有范围弹窗，离开后显示 300%。 |
| PS-MATCHRANGE-019 | 黑白，洋红为 80% | 框内全选，键入 -9999，按 Tab | 没有范围弹窗，离开后显示 -200%。 |
| PS-MATCHRANGE-020 | 黑白，色相为 42° | 框内全选，键入 9999，按 Tab | 没有范围弹窗，离开后显示 359°。 |
| PS-MATCHRANGE-021 | 黑白，色相为 42° | 框内全选，键入 -9999，按 Tab | 没有范围弹窗，离开后显示 0°。 |
| PS-MATCHRANGE-022 | 黑白，饱和度为 20% | 框内全选，键入 9999，按 Tab | 没有范围弹窗，离开后显示 100%。 |
| PS-MATCHRANGE-023 | 黑白，饱和度为 20% | 框内全选，键入 -9999，按 Tab | 没有范围弹窗，离开后显示 0%。 |
| PS-MATCHRANGE-024 | 黑白窗口，色调未勾选 | 单击窗口内 (33.33, 428) 的色调框 | 色相和饱和度同时转亮，初始为 42° 和 20%。样本中心颜色 #E0D3B4。八个输入框位置不变。 |

覆盖 `ps:filter/image-1822`、`ps:menu/image-1822`、`ps:filter/image-1806`、`ps:menu/image-1806`、`ps:filter/image-1824`、`ps:menu/image-1824`。

## 范围速查

| 英文 | 窗口 | 数值框 | 下限 | 上限 | 单位 | 依据 | 编号 |
| --- | --- | --- | --- | --- | --- | --- | --- |
| Match Color | 匹配颜色 | 明亮度 | 1 | 200 | — | 提示 | PS-MATCHRANGE-001 |
| Match Color | 匹配颜色 | 颜色强度 | 1 | 200 | — | 提示 | PS-MATCHRANGE-002 |
| Match Color | 匹配颜色 | 渐隐 | 0 | 100 | — | 提示 | PS-MATCHRANGE-003 |
| Replace Color | 替换颜色 | 颜色容差 | 0 | 200 | — | 提示 | PS-MATCHRANGE-004 |
| Replace Color | 替换颜色 | 色相 | -180 | 180 | — | 提示 | PS-MATCHRANGE-005 |
| Replace Color | 替换颜色 | 饱和度 | -100 | 100 | — | 提示 | PS-MATCHRANGE-006 |
| Replace Color | 替换颜色 | 明度 | -100 | 100 | — | 提示 | PS-MATCHRANGE-007 |
| Black & White | 黑白 | 红 | -200 | 300 | % | 双向输入 | PS-MATCHRANGE-008、PS-MATCHRANGE-009 |
| Black & White | 黑白 | 黄 | -200 | 300 | % | 双向输入 | PS-MATCHRANGE-010、PS-MATCHRANGE-011 |
| Black & White | 黑白 | 绿 | -200 | 300 | % | 双向输入 | PS-MATCHRANGE-012、PS-MATCHRANGE-013 |
| Black & White | 黑白 | 青 | -200 | 300 | % | 双向输入 | PS-MATCHRANGE-014、PS-MATCHRANGE-015 |
| Black & White | 黑白 | 蓝 | -200 | 300 | % | 双向输入 | PS-MATCHRANGE-016、PS-MATCHRANGE-017 |
| Black & White | 黑白 | 洋红 | -200 | 300 | % | 双向输入 | PS-MATCHRANGE-018、PS-MATCHRANGE-019 |
| Black & White | 黑白 | 色相 | 0 | 359 | ° | 双向输入 | PS-MATCHRANGE-020、PS-MATCHRANGE-021 |
| Black & White | 黑白 | 饱和度 | 0 | 100 | % | 双向输入 | PS-MATCHRANGE-022、PS-MATCHRANGE-023 |

每条记录的 screenshot 是按 Tab 并处理提示后、恢复数值前的本机窗口截图。提示框另见 prompt，提示区的字体、颜色和 100% 布局在 layout。

色调开启后另见 black-white-tint-ready.png。色相和饱和度的框在未勾时已能被系统枚举，灰显与可编辑性另按界面及实际输入区分。
