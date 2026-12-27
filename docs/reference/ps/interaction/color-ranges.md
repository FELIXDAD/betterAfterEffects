# 颜色与通道输入边界

Photoshop 27.3.1 · Windows 11 专业版 26200 · 简体中文 · 2026-12-27。实测 31 条。

16 个输入框，16 个读到范围。RGB 8 位，1280 × 900 px，普通像素层 A 有蓝色矩形，无选区。用菜单命令打开窗口，对应字段依次测试。点输入框，按 Ctrl+A 全选，输入后用 Tab 移走焦点。每项读回并核对原值。整窗用 Esc 取消。未提交到图层。

“提示”表示从越界警告直接读取两端。“双向输入”表示分别输入大正数和大负数，记录移走焦点后自动改写的值。仅测试当前选项组合与单位。初始显示值可能受本次打开状态影响。单位未标明的保留空值。

色彩平衡用中间调。通道混合器的菜单与窗口用字不同，窗口写“通道混和器”。选红色输出，单色关闭。把红改到 200，绿、蓝、常量保持 0，总计变成 200% 并出现三角警告。红、绿、蓝为 100、0、0 时，把常量改到 200，总计仍为 100%，没有三角警告。各输入框未单独标出单位。

[color-ranges.json](color-ranges.json) 与下表同序。

| 编号 | 前提 | 操作 | 结果 |
| --- | --- | --- | --- |
| PS-ADJUSTCOLORRANGE-001 | 色彩平衡，青转红为 0 | 框内全选，键入 9999，按 Tab | 没有范围弹窗，离开后显示 +100。 |
| PS-ADJUSTCOLORRANGE-002 | 色彩平衡，青转红为 0 | 框内全选，键入 -9999，按 Tab | 没有范围弹窗，离开后显示 -100。 |
| PS-ADJUSTCOLORRANGE-003 | 色彩平衡，洋红转绿为 0 | 框内全选，键入 9999，按 Tab | 没有范围弹窗，离开后显示 +100。 |
| PS-ADJUSTCOLORRANGE-004 | 色彩平衡，洋红转绿为 0 | 框内全选，键入 -9999，按 Tab | 没有范围弹窗，离开后显示 -100。 |
| PS-ADJUSTCOLORRANGE-005 | 色彩平衡，黄转蓝为 0 | 框内全选，键入 9999，按 Tab | 没有范围弹窗，离开后显示 +100。 |
| PS-ADJUSTCOLORRANGE-006 | 色彩平衡，黄转蓝为 0 | 框内全选，键入 -9999，按 Tab | 没有范围弹窗，离开后显示 -100。 |
| PS-ADJUSTCOLORRANGE-007 | 照片滤镜，浓度为 25% | 框内全选，键入 9999，按 Tab | 没有范围弹窗，离开后显示 100%。 |
| PS-ADJUSTCOLORRANGE-008 | 照片滤镜，浓度为 25% | 框内全选，键入 -9999，按 Tab | 没有范围弹窗，离开后显示 0%。 |
| PS-ADJUSTCOLORRANGE-009 | 通道混合器，红为 100 | 框内全选，键入 9999，按 Tab | 没有范围弹窗，离开后显示 200。 |
| PS-ADJUSTCOLORRANGE-010 | 通道混合器，红为 100 | 框内全选，键入 -9999，按 Tab | 没有范围弹窗，离开后显示 -200。 |
| PS-ADJUSTCOLORRANGE-011 | 通道混合器，绿为 0 | 框内全选，键入 9999，按 Tab | 没有范围弹窗，离开后显示 200。 |
| PS-ADJUSTCOLORRANGE-012 | 通道混合器，绿为 0 | 框内全选，键入 -9999，按 Tab | 没有范围弹窗，离开后显示 -200。 |
| PS-ADJUSTCOLORRANGE-013 | 通道混合器，蓝为 0 | 框内全选，键入 9999，按 Tab | 没有范围弹窗，离开后显示 200。 |
| PS-ADJUSTCOLORRANGE-014 | 通道混合器，蓝为 0 | 框内全选，键入 -9999，按 Tab | 没有范围弹窗，离开后显示 -200。 |
| PS-ADJUSTCOLORRANGE-015 | 通道混合器，常量为 0 | 框内全选，键入 9999，按 Tab | 没有范围弹窗，离开后显示 200。 |
| PS-ADJUSTCOLORRANGE-016 | 通道混合器，常量为 0 | 框内全选，键入 -9999，按 Tab | 没有范围弹窗，离开后显示 -200。 |
| PS-ADJUSTCOLORRANGE-017 | 色调分离，色阶为 4 | 框内全选，键入 9999，按 Tab | 没有范围弹窗，离开后显示 255。 |
| PS-ADJUSTCOLORRANGE-018 | 色调分离，色阶为 4 | 框内全选，键入 -9999，按 Tab | 没有范围弹窗，离开后显示 2。 |
| PS-ADJUSTCOLORRANGE-019 | 阈值，阈值色阶为 128 | 框内全选，键入 9999，按 Tab | 提示 1 至 255，Enter 确认后显示 255。 |
| PS-ADJUSTCOLORRANGE-020 | 可选颜色，青为 0% | 框内全选，键入 9999，按 Tab | 没有范围弹窗，离开后显示 +100%。 |
| PS-ADJUSTCOLORRANGE-021 | 可选颜色，青为 0% | 框内全选，键入 -9999，按 Tab | 没有范围弹窗，离开后显示 -100%。 |
| PS-ADJUSTCOLORRANGE-022 | 可选颜色，洋红为 0% | 框内全选，键入 9999，按 Tab | 没有范围弹窗，离开后显示 +100%。 |
| PS-ADJUSTCOLORRANGE-023 | 可选颜色，洋红为 0% | 框内全选，键入 -9999，按 Tab | 没有范围弹窗，离开后显示 -100%。 |
| PS-ADJUSTCOLORRANGE-024 | 可选颜色，黄为 0% | 框内全选，键入 9999，按 Tab | 没有范围弹窗，离开后显示 +100%。 |
| PS-ADJUSTCOLORRANGE-025 | 可选颜色，黄为 0% | 框内全选，键入 -9999，按 Tab | 没有范围弹窗，离开后显示 -100%。 |
| PS-ADJUSTCOLORRANGE-026 | 可选颜色，黑为 0% | 框内全选，键入 9999，按 Tab | 没有范围弹窗，离开后显示 +100%。 |
| PS-ADJUSTCOLORRANGE-027 | 可选颜色，黑为 0% | 框内全选，键入 -9999，按 Tab | 没有范围弹窗，离开后显示 -100%。 |
| PS-ADJUSTCOLORRANGE-028 | 阴影/高光，阴影为 35% | 框内全选，键入 9999，按 Tab | 没有范围弹窗，离开后显示 100%。 |
| PS-ADJUSTCOLORRANGE-029 | 阴影/高光，阴影为 35% | 框内全选，键入 -9999，按 Tab | 没有范围弹窗，离开后显示 0%。 |
| PS-ADJUSTCOLORRANGE-030 | 阴影/高光，高光为 0% | 框内全选，键入 9999，按 Tab | 没有范围弹窗，离开后显示 100%。 |
| PS-ADJUSTCOLORRANGE-031 | 阴影/高光，高光为 0% | 框内全选，键入 -9999，按 Tab | 没有范围弹窗，离开后显示 0%。 |

覆盖 `ps:filter/image-1804`、`ps:menu/image-1804`、`ps:filter/image-3063`、`ps:menu/image-3063`、`ps:filter/image-3056`、`ps:menu/image-3056`、`ps:filter/image-1704`、`ps:menu/image-1704`、`ps:filter/image-1703`、`ps:menu/image-1703`、`ps:filter/image-1807`、`ps:menu/image-1807`、`ps:filter/image-3065`、`ps:menu/image-3065`。

## 范围速查

| 英文 | 窗口 | 数值框 | 下限 | 上限 | 单位 | 依据 | 编号 |
| --- | --- | --- | --- | --- | --- | --- | --- |
| Color Balance | 色彩平衡 | 青转红 | -100 | 100 | — | 双向输入 | PS-ADJUSTCOLORRANGE-001、PS-ADJUSTCOLORRANGE-002 |
| Color Balance | 色彩平衡 | 洋红转绿 | -100 | 100 | — | 双向输入 | PS-ADJUSTCOLORRANGE-003、PS-ADJUSTCOLORRANGE-004 |
| Color Balance | 色彩平衡 | 黄转蓝 | -100 | 100 | — | 双向输入 | PS-ADJUSTCOLORRANGE-005、PS-ADJUSTCOLORRANGE-006 |
| Photo Filter | 照片滤镜 | 浓度 | 0 | 100 | % | 双向输入 | PS-ADJUSTCOLORRANGE-007、PS-ADJUSTCOLORRANGE-008 |
| Channel Mixer | 通道混合器 | 红 | -200 | 200 | — | 双向输入 | PS-ADJUSTCOLORRANGE-009、PS-ADJUSTCOLORRANGE-010 |
| Channel Mixer | 通道混合器 | 绿 | -200 | 200 | — | 双向输入 | PS-ADJUSTCOLORRANGE-011、PS-ADJUSTCOLORRANGE-012 |
| Channel Mixer | 通道混合器 | 蓝 | -200 | 200 | — | 双向输入 | PS-ADJUSTCOLORRANGE-013、PS-ADJUSTCOLORRANGE-014 |
| Channel Mixer | 通道混合器 | 常量 | -200 | 200 | — | 双向输入 | PS-ADJUSTCOLORRANGE-015、PS-ADJUSTCOLORRANGE-016 |
| Posterize | 色调分离 | 色阶 | 2 | 255 | — | 双向输入 | PS-ADJUSTCOLORRANGE-017、PS-ADJUSTCOLORRANGE-018 |
| Threshold | 阈值 | 阈值色阶 | 1 | 255 | — | 提示 | PS-ADJUSTCOLORRANGE-019 |
| Selective Color | 可选颜色 | 青 | -100 | 100 | % | 双向输入 | PS-ADJUSTCOLORRANGE-020、PS-ADJUSTCOLORRANGE-021 |
| Selective Color | 可选颜色 | 洋红 | -100 | 100 | % | 双向输入 | PS-ADJUSTCOLORRANGE-022、PS-ADJUSTCOLORRANGE-023 |
| Selective Color | 可选颜色 | 黄 | -100 | 100 | % | 双向输入 | PS-ADJUSTCOLORRANGE-024、PS-ADJUSTCOLORRANGE-025 |
| Selective Color | 可选颜色 | 黑 | -100 | 100 | % | 双向输入 | PS-ADJUSTCOLORRANGE-026、PS-ADJUSTCOLORRANGE-027 |
| Shadows/Highlights | 阴影/高光 | 阴影 | 0 | 100 | % | 双向输入 | PS-ADJUSTCOLORRANGE-028、PS-ADJUSTCOLORRANGE-029 |
| Shadows/Highlights | 阴影/高光 | 高光 | 0 | 100 | % | 双向输入 | PS-ADJUSTCOLORRANGE-030、PS-ADJUSTCOLORRANGE-031 |

每条记录的 screenshot 是按 Tab 并处理提示后、恢复数值前的本机窗口截图。提示框另见 prompt，提示区的字体、颜色和 100% 布局在 layout。
