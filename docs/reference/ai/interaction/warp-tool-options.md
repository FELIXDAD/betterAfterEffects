# 变形工具组的七种选项（Liquify Tools）

Illustrator 2026 30.1.0（136R） · Windows 11 专业版 26200 x64 · 简体中文 · 3840 × 2160，150% · 2026-12-27

双击入口 7 条，皱褶原有输入记录 17 条。新增 74 条输入记录。七窗均已逐框测量输入越界后的显示值。未试压感设备、变形效果和确认后的保存。

- 实机在单画板 RGB 文档中双击。高级工具栏双列停靠在左边。先切到目标工具，确认高亮，再在同一按钮连续单击两次，间隔约 70 ms。模态选项用 Esc 退出。
- 以下位置和大小都是系统显示缩放 100% 的 px，用 150% 实测值除以 1.5。双击点相对应用窗口左上角。对话框内部坐标相对系统窗口外接框，含透明边缘。画布显示 47.06%，只影响画布。
- 记录的是这次打开时的初值，保留本机原有设置。参数均未提交。清单提供工具 ID 和槽位，开窗结果来自实机。

[逐条数据](warp-tool-options.json) 中的坐标按左、上、宽、高排列。

## 工具栏双击结果

| 编号 | 工具 | 起始选择 | 双击位置 | 结果 | 清单 ID |
|---|---|---|---|---|---|
| AI-DBL-046 | 变形 | 未选对象 | 25.33, 246.67 | 变形工具选项。 | `ai:tool/Adobe Warp Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-DBL-047 | 旋转扭曲 | 未选对象 | 25.33, 246.67 | 旋转扭曲工具选项。 | `ai:tool/Adobe New Twirl Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-DBL-048 | 收缩 | 未选对象 | 25.33, 246.67 | 收缩工具选项。 | `ai:tool/Adobe Pucker Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-DBL-049 | 膨胀 | 未选对象 | 25.33, 246.67 | 膨胀工具选项。 | `ai:tool/Adobe Bloat Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-DBL-050 | 扇贝 | 未选对象 | 25.33, 246.67 | 扇贝工具选项。 | `ai:tool/Adobe Scallop Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-DBL-051 | 晶格化 | 未选对象 | 25.33, 246.67 | 晶格化工具选项。 | `ai:tool/Adobe Cyrstallize Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |
| AI-DBL-052 | 皱褶 | 未选对象 | 25.33, 246.67 | 皱褶工具选项。 | `ai:tool/Adobe Wrinkle Tool`、`ai:menu/Adobe Advanced Toolbar Menu` |

## 七个窗口共有的部分

第一组全局画笔尺寸约 (22.67,59.33,336.67,171.33)。标题栏高约 30，底 #F3F3F3，主体 #323232，未聚焦输入区 #262626。字段名可见字高约 12。

宽度、高度、角度、强度从上到下依次为 100 pt、100 pt、0°、50%。首框文字被全选。四框左 119.33、宽 106.67、高约 21，顶 77.33、108、139.33、170。旋转扭曲窗整列右移约 11.33。每框左侧上下步进，右端向下箭头。使用压感笔在其下，空且灰。

第二组从 y≈253.33 起。其后显示画笔大小都有勾，再下一行提示可用 Alt 调笔刷尺寸。底部重置、确定、取消从 x≈22.67、170.67、267.33 开始，各约 92 × 26。确定描边更粗。

## 变形、旋转扭曲、收缩、膨胀

变形、收缩、膨胀的第二组相同。细节和简化都勾选，分别为 2 和 50，右侧未显示单位。勾选方块左 33.33，边长 12，中心 y≈280、310。两滑杆 x≈120.67–292，右侧各有数值框。

旋转扭曲在这两行上面增加旋转扭曲速率，初值 40°。三条滑杆 x≈131.33–293.33，中心 y≈281、311、341。速率行没有勾选框。

## 扇贝、晶格化、皱褶

扇贝和晶格化均为复杂性 1，细节已勾、值 2。复杂性框约 (119.33,271.33,106.67,21.33)，细节滑杆 x≈120.67–292，中心 y≈312。下有三项控制画笔影响，勾选框左约 33.33，中心 y≈339.33、364、389。

扇贝的锚点空且灰，内、外切线手柄均勾。晶格化的锚点勾，内、外手柄都没勾。皱褶的锚点空但可见亮字，内、外手柄均勾。

皱褶把水平和垂直放在复杂性前。三框左 119.33、顶 271.33、302.67、333.33，分别 0%、100%、1。细节 2，勾选，滑杆中心 y=374。下方三项勾选框中心 y≈401.33、426、451.33。

皱褶实测失焦范围为宽高各 1–1000 pt、角度 −360° 至 360°、强度 1–100%、水平和垂直各 0–100%、复杂性 0–15、细节 1–10。初次输入 −99° 原值保留，再打开输入 −99999 才触到 −360°。

系统窗口样式中，皱褶对应的对话框都没有尺寸调整边框和最小化、最大化按钮。

## 数值框越界试验

每行都在上方对应的选项窗内。点入字段，Ctrl+A 后输入指定数字，不手写单位，按 Tab 移开焦点，读取框内文字。最后用 Esc 离开对话框。实测的是失焦结果。没有测试点击确定后的二次校验，越界值回落也不能证明小数精度。

| 编号 | 工具 | 按键前 | 输入 | Tab 后 | 清单 ID |
|---|---|---|---|---|---|
| AI-WRINKLE-001 | 皱褶 | 宽度 为 100 pt | 99999 | 1000 pt | `ai:tool/Adobe Wrinkle Tool` |
| AI-WRINKLE-002 | 皱褶 | 宽度 为 1000 pt | -99 | 1 pt | `ai:tool/Adobe Wrinkle Tool` |
| AI-WRINKLE-003 | 皱褶 | 高度 为 100 pt | 99999 | 1000 pt | `ai:tool/Adobe Wrinkle Tool` |
| AI-WRINKLE-004 | 皱褶 | 高度 为 1000 pt | -99 | 1 pt | `ai:tool/Adobe Wrinkle Tool` |
| AI-WRINKLE-005 | 皱褶 | 角度 为 0° | 99999 | 360° | `ai:tool/Adobe Wrinkle Tool` |
| AI-WRINKLE-006 | 皱褶 | 角度 为 360° | -99 | -99° | `ai:tool/Adobe Wrinkle Tool` |
| AI-WRINKLE-007 | 皱褶 | 角度 为 0° | -99999 | -360° | `ai:tool/Adobe Wrinkle Tool` |
| AI-WRINKLE-008 | 皱褶 | 强度 为 50% | 99999 | 100% | `ai:tool/Adobe Wrinkle Tool` |
| AI-WRINKLE-009 | 皱褶 | 强度 为 100% | -99 | 1% | `ai:tool/Adobe Wrinkle Tool` |
| AI-WRINKLE-010 | 皱褶 | 水平 为 0% | 99999 | 100% | `ai:tool/Adobe Wrinkle Tool` |
| AI-WRINKLE-011 | 皱褶 | 水平 为 100% | -99 | 0% | `ai:tool/Adobe Wrinkle Tool` |
| AI-WRINKLE-012 | 皱褶 | 垂直 为 100% | 99999 | 100% | `ai:tool/Adobe Wrinkle Tool` |
| AI-WRINKLE-013 | 皱褶 | 垂直 为 100% | -99 | 0% | `ai:tool/Adobe Wrinkle Tool` |
| AI-WRINKLE-014 | 皱褶 | 复杂性 为 1 | 99999 | 15 | `ai:tool/Adobe Wrinkle Tool` |
| AI-WRINKLE-015 | 皱褶 | 复杂性 为 15 | -99 | 0 | `ai:tool/Adobe Wrinkle Tool` |
| AI-WRINKLE-016 | 皱褶 | 细节 为 2 | 99999 | 10 | `ai:tool/Adobe Wrinkle Tool` |
| AI-WRINKLE-017 | 皱褶 | 细节 为 10 | -99 | 1 | `ai:tool/Adobe Wrinkle Tool` |

## 本机截图和文本框

截图名与双击工具对应，不随文档发布。下列矩形只含原生文本编辑区，不含包围它的框线、单位标签或下拉按钮。没有读到原生框的位置用横线表示。

| 入口 | 截图名 | 宽 × 高 | 原生字号高度 | 文本编辑区 |
|---|---|---|---|---|
| 变形 | tool-warp.png | 382 × 501.33 | 13.33 | (139.33, 79.33, 66, 15.33)、(139.33, 110, 66, 16)、(139.33, 141.33, 66, 15.33)、(139.33, 172, 66, 16)、(301.33, 273.33, 44.67, 15.33)、(301.33, 303.33, 44.67, 15.33) |
| 旋转扭曲 | tool-new-twirl.png | 382 × 531.33 | 13.33 | (150.67, 79.33, 65.33, 15.33)、(150.67, 110, 65.33, 16)、(150.67, 141.33, 65.33, 15.33)、(150.67, 172, 65.33, 16)、(302.67, 273.33, 44.67, 15.33)、(302.67, 303.33, 44.67, 15.33)、(302.67, 333.33, 44.67, 15.33) |
| 收缩 | tool-pucker.png | 382 × 501.33 | 13.33 | (139.33, 79.33, 66, 15.33)、(139.33, 110, 66, 16)、(139.33, 141.33, 66, 15.33)、(139.33, 172, 66, 16)、(301.33, 273.33, 44.67, 15.33)、(301.33, 303.33, 44.67, 15.33) |
| 膨胀 | tool-bloat.png | 382 × 501.33 | 13.33 | (139.33, 79.33, 66, 15.33)、(139.33, 110, 66, 16)、(139.33, 141.33, 66, 15.33)、(139.33, 172, 66, 16)、(301.33, 273.33, 44.67, 15.33)、(301.33, 303.33, 44.67, 15.33) |
| 扇贝 | tool-scallop.png | 382 × 577.33 | 13.33 | (139.33, 79.33, 66, 15.33)、(139.33, 110, 66, 16)、(139.33, 141.33, 66, 15.33)、(139.33, 172, 66, 16)、(139.33, 273.33, 66, 15.33)、(301.33, 304, 44.67, 16) |
| 晶格化 | tool-cyrstallize.png | 382 × 577.33 | 13.33 | (139.33, 79.33, 66, 15.33)、(139.33, 110, 66, 16)、(139.33, 141.33, 66, 15.33)、(139.33, 172, 66, 16)、(139.33, 273.33, 66, 15.33)、(301.33, 304, 44.67, 16) |
| 皱褶 | tool-wrinkle.png | 382 × 639.33 | 13.33 | (139.33, 79.33, 66, 15.33)、(139.33, 110, 66, 16)、(139.33, 141.33, 66, 15.33)、(139.33, 172, 66, 16)、(139.33, 273.33, 66, 15.33)、(139.33, 304, 66, 16)、(139.33, 335.33, 66, 15.33)、(301.33, 366, 44.67, 16) |

## 键入越界值后按 Tab

变形和膨胀两张输入前截图取自首轮双击。补测打开时的窗口尚未绘完，以编辑框实读值核对原图。输入后截图均取自本轮。

本组另用单列高级工具栏。画布 47.06%，未选图稿。切到目标工具后双击同一按钮。下表双击点相对主窗，字段点击点相对选项窗左上角。两者均为系统 100% 的 px，由 150% 实测值除以 1.5。英文为对照译名。

依次点入各框，核对文本框焦点，按 Ctrl+A 后输入，不带单位。失焦前读回键入的全部字符，再按 Tab 读回显示值。各框先试正数，再试负数。未弹出提示。最后按 Esc 取消整个窗口。结果适用于本次失焦，不推断提交后精度。

变形、旋转扭曲、收缩、膨胀的简化为 0.2 到 100。扇贝与晶格化的复杂性为 0 到 15。六窗细节都为 1 到 10。六窗全局画笔宽、高均为 1 到 1000 pt，角度 −360° 至 360°，强度 1% 至 100%。旋转扭曲速率单独限制在 −180° 至 180°。

| 工具 | 双击点 | 打开时截图 | 最后一次 Tab 后截图 |
|---|---|---|---|
| 变形 | 24, 448 | tool-warp.png | tool-warp-input-after.png |
| 旋转扭曲 | 24, 448 | tool-new-twirl-input.png | tool-new-twirl-input-after.png |
| 收缩 | 24, 448 | tool-pucker-input.png | tool-pucker-input-after.png |
| 膨胀 | 24, 448 | tool-bloat.png | tool-bloat-input-after.png |
| 扇贝 | 24, 448 | tool-scallop-input.png | tool-scallop-input-after.png |
| 晶格化 | 24, 448 | tool-cyrstallize-input.png | tool-cyrstallize-input-after.png |

| 工具 | 字段 | 点击点 | 打开时 | 输入 99999 后 | 输入 −99999 后 |
|---|---|---|---|---|---|
| 变形 | 宽度 / Width | 172, 86.67 | 100 pt | 1000 pt | 1 pt |
| 变形 | 高度 / Height | 172, 118 | 100 pt | 1000 pt | 1 pt |
| 变形 | 角度 / Angle | 172, 148.67 | 0° | 360° | -360° |
| 变形 | 强度 / Intensity | 172, 180 | 50% | 100% | 1% |
| 变形 | 细节 / Detail | 323.33, 280.67 | 2 | 10 | 1 |
| 变形 | 简化 / Simplify | 323.33, 310.67 | 50 | 100 | 0.2 |
| 旋转扭曲 | 宽度 / Width | 183.33, 86.67 | 100 pt | 1000 pt | 1 pt |
| 旋转扭曲 | 高度 / Height | 183.33, 118 | 100 pt | 1000 pt | 1 pt |
| 旋转扭曲 | 角度 / Angle | 183.33, 148.67 | 0° | 360° | -360° |
| 旋转扭曲 | 强度 / Intensity | 183.33, 180 | 50% | 100% | 1% |
| 旋转扭曲 | 旋转扭曲速率 / Twirl Rate | 324.67, 280.67 | 40° | 180° | -180° |
| 旋转扭曲 | 细节 / Detail | 324.67, 310.67 | 2 | 10 | 1 |
| 旋转扭曲 | 简化 / Simplify | 324.67, 340.67 | 50 | 100 | 0.2 |
| 收缩 | 宽度 / Width | 172, 86.67 | 100 pt | 1000 pt | 1 pt |
| 收缩 | 高度 / Height | 172, 118 | 100 pt | 1000 pt | 1 pt |
| 收缩 | 角度 / Angle | 172, 148.67 | 0° | 360° | -360° |
| 收缩 | 强度 / Intensity | 172, 180 | 50% | 100% | 1% |
| 收缩 | 细节 / Detail | 323.33, 280.67 | 2 | 10 | 1 |
| 收缩 | 简化 / Simplify | 323.33, 310.67 | 50 | 100 | 0.2 |
| 膨胀 | 宽度 / Width | 172, 86.67 | 100 pt | 1000 pt | 1 pt |
| 膨胀 | 高度 / Height | 172, 118 | 100 pt | 1000 pt | 1 pt |
| 膨胀 | 角度 / Angle | 172, 148.67 | 0° | 360° | -360° |
| 膨胀 | 强度 / Intensity | 172, 180 | 50% | 100% | 1% |
| 膨胀 | 细节 / Detail | 323.33, 280.67 | 2 | 10 | 1 |
| 膨胀 | 简化 / Simplify | 323.33, 310.67 | 50 | 100 | 0.2 |
| 扇贝 | 宽度 / Width | 172, 86.67 | 100 pt | 1000 pt | 1 pt |
| 扇贝 | 高度 / Height | 172, 118 | 100 pt | 1000 pt | 1 pt |
| 扇贝 | 角度 / Angle | 172, 148.67 | 0° | 360° | -360° |
| 扇贝 | 强度 / Intensity | 172, 180 | 50% | 100% | 1% |
| 扇贝 | 复杂性 / Complexity | 172, 280.67 | 1 | 15 | 0 |
| 扇贝 | 细节 / Detail | 323.33, 312 | 2 | 10 | 1 |
| 晶格化 | 宽度 / Width | 172, 86.67 | 100 pt | 1000 pt | 1 pt |
| 晶格化 | 高度 / Height | 172, 118 | 100 pt | 1000 pt | 1 pt |
| 晶格化 | 角度 / Angle | 172, 148.67 | 0° | 360° | -360° |
| 晶格化 | 强度 / Intensity | 172, 180 | 50% | 100% | 1% |
| 晶格化 | 复杂性 / Complexity | 172, 280.67 | 1 | 15 | 0 |
| 晶格化 | 细节 / Detail | 323.33, 312 | 2 | 10 | 1 |

| 编号 | 工具 | 按键前 | 操作 | 结果 | 清单 ID |
|---|---|---|---|---|---|
| AI-WARPINPUT-001 | 变形 | 宽度 100 pt | 全选，输入 99999，按 Tab | 1000 pt | `ai:tool/Adobe Warp Tool` |
| AI-WARPINPUT-002 | 变形 | 宽度 1000 pt | 全选，输入 -99999，按 Tab | 1 pt | `ai:tool/Adobe Warp Tool` |
| AI-WARPINPUT-003 | 变形 | 高度 100 pt | 全选，输入 99999，按 Tab | 1000 pt | `ai:tool/Adobe Warp Tool` |
| AI-WARPINPUT-004 | 变形 | 高度 1000 pt | 全选，输入 -99999，按 Tab | 1 pt | `ai:tool/Adobe Warp Tool` |
| AI-WARPINPUT-005 | 变形 | 角度 0° | 全选，输入 99999，按 Tab | 360° | `ai:tool/Adobe Warp Tool` |
| AI-WARPINPUT-006 | 变形 | 角度 360° | 全选，输入 -99999，按 Tab | -360° | `ai:tool/Adobe Warp Tool` |
| AI-WARPINPUT-007 | 变形 | 强度 50% | 全选，输入 99999，按 Tab | 100% | `ai:tool/Adobe Warp Tool` |
| AI-WARPINPUT-008 | 变形 | 强度 100% | 全选，输入 -99999，按 Tab | 1% | `ai:tool/Adobe Warp Tool` |
| AI-WARPINPUT-009 | 变形 | 细节 2 | 全选，输入 99999，按 Tab | 10 | `ai:tool/Adobe Warp Tool` |
| AI-WARPINPUT-010 | 变形 | 细节 10 | 全选，输入 -99999，按 Tab | 1 | `ai:tool/Adobe Warp Tool` |
| AI-WARPINPUT-011 | 变形 | 简化 50 | 全选，输入 99999，按 Tab | 100 | `ai:tool/Adobe Warp Tool` |
| AI-WARPINPUT-012 | 变形 | 简化 100 | 全选，输入 -99999，按 Tab | 0.2 | `ai:tool/Adobe Warp Tool` |
| AI-WARPINPUT-013 | 旋转扭曲 | 宽度 100 pt | 全选，输入 99999，按 Tab | 1000 pt | `ai:tool/Adobe New Twirl Tool` |
| AI-WARPINPUT-014 | 旋转扭曲 | 宽度 1000 pt | 全选，输入 -99999，按 Tab | 1 pt | `ai:tool/Adobe New Twirl Tool` |
| AI-WARPINPUT-015 | 旋转扭曲 | 高度 100 pt | 全选，输入 99999，按 Tab | 1000 pt | `ai:tool/Adobe New Twirl Tool` |
| AI-WARPINPUT-016 | 旋转扭曲 | 高度 1000 pt | 全选，输入 -99999，按 Tab | 1 pt | `ai:tool/Adobe New Twirl Tool` |
| AI-WARPINPUT-017 | 旋转扭曲 | 角度 0° | 全选，输入 99999，按 Tab | 360° | `ai:tool/Adobe New Twirl Tool` |
| AI-WARPINPUT-018 | 旋转扭曲 | 角度 360° | 全选，输入 -99999，按 Tab | -360° | `ai:tool/Adobe New Twirl Tool` |
| AI-WARPINPUT-019 | 旋转扭曲 | 强度 50% | 全选，输入 99999，按 Tab | 100% | `ai:tool/Adobe New Twirl Tool` |
| AI-WARPINPUT-020 | 旋转扭曲 | 强度 100% | 全选，输入 -99999，按 Tab | 1% | `ai:tool/Adobe New Twirl Tool` |
| AI-WARPINPUT-021 | 旋转扭曲 | 旋转扭曲速率 40° | 全选，输入 99999，按 Tab | 180° | `ai:tool/Adobe New Twirl Tool` |
| AI-WARPINPUT-022 | 旋转扭曲 | 旋转扭曲速率 180° | 全选，输入 -99999，按 Tab | -180° | `ai:tool/Adobe New Twirl Tool` |
| AI-WARPINPUT-023 | 旋转扭曲 | 细节 2 | 全选，输入 99999，按 Tab | 10 | `ai:tool/Adobe New Twirl Tool` |
| AI-WARPINPUT-024 | 旋转扭曲 | 细节 10 | 全选，输入 -99999，按 Tab | 1 | `ai:tool/Adobe New Twirl Tool` |
| AI-WARPINPUT-025 | 旋转扭曲 | 简化 50 | 全选，输入 99999，按 Tab | 100 | `ai:tool/Adobe New Twirl Tool` |
| AI-WARPINPUT-026 | 旋转扭曲 | 简化 100 | 全选，输入 -99999，按 Tab | 0.2 | `ai:tool/Adobe New Twirl Tool` |
| AI-WARPINPUT-027 | 收缩 | 宽度 100 pt | 全选，输入 99999，按 Tab | 1000 pt | `ai:tool/Adobe Pucker Tool` |
| AI-WARPINPUT-028 | 收缩 | 宽度 1000 pt | 全选，输入 -99999，按 Tab | 1 pt | `ai:tool/Adobe Pucker Tool` |
| AI-WARPINPUT-029 | 收缩 | 高度 100 pt | 全选，输入 99999，按 Tab | 1000 pt | `ai:tool/Adobe Pucker Tool` |
| AI-WARPINPUT-030 | 收缩 | 高度 1000 pt | 全选，输入 -99999，按 Tab | 1 pt | `ai:tool/Adobe Pucker Tool` |
| AI-WARPINPUT-031 | 收缩 | 角度 0° | 全选，输入 99999，按 Tab | 360° | `ai:tool/Adobe Pucker Tool` |
| AI-WARPINPUT-032 | 收缩 | 角度 360° | 全选，输入 -99999，按 Tab | -360° | `ai:tool/Adobe Pucker Tool` |
| AI-WARPINPUT-033 | 收缩 | 强度 50% | 全选，输入 99999，按 Tab | 100% | `ai:tool/Adobe Pucker Tool` |
| AI-WARPINPUT-034 | 收缩 | 强度 100% | 全选，输入 -99999，按 Tab | 1% | `ai:tool/Adobe Pucker Tool` |
| AI-WARPINPUT-035 | 收缩 | 细节 2 | 全选，输入 99999，按 Tab | 10 | `ai:tool/Adobe Pucker Tool` |
| AI-WARPINPUT-036 | 收缩 | 细节 10 | 全选，输入 -99999，按 Tab | 1 | `ai:tool/Adobe Pucker Tool` |
| AI-WARPINPUT-037 | 收缩 | 简化 50 | 全选，输入 99999，按 Tab | 100 | `ai:tool/Adobe Pucker Tool` |
| AI-WARPINPUT-038 | 收缩 | 简化 100 | 全选，输入 -99999，按 Tab | 0.2 | `ai:tool/Adobe Pucker Tool` |
| AI-WARPINPUT-039 | 膨胀 | 宽度 100 pt | 全选，输入 99999，按 Tab | 1000 pt | `ai:tool/Adobe Bloat Tool` |
| AI-WARPINPUT-040 | 膨胀 | 宽度 1000 pt | 全选，输入 -99999，按 Tab | 1 pt | `ai:tool/Adobe Bloat Tool` |
| AI-WARPINPUT-041 | 膨胀 | 高度 100 pt | 全选，输入 99999，按 Tab | 1000 pt | `ai:tool/Adobe Bloat Tool` |
| AI-WARPINPUT-042 | 膨胀 | 高度 1000 pt | 全选，输入 -99999，按 Tab | 1 pt | `ai:tool/Adobe Bloat Tool` |
| AI-WARPINPUT-043 | 膨胀 | 角度 0° | 全选，输入 99999，按 Tab | 360° | `ai:tool/Adobe Bloat Tool` |
| AI-WARPINPUT-044 | 膨胀 | 角度 360° | 全选，输入 -99999，按 Tab | -360° | `ai:tool/Adobe Bloat Tool` |
| AI-WARPINPUT-045 | 膨胀 | 强度 50% | 全选，输入 99999，按 Tab | 100% | `ai:tool/Adobe Bloat Tool` |
| AI-WARPINPUT-046 | 膨胀 | 强度 100% | 全选，输入 -99999，按 Tab | 1% | `ai:tool/Adobe Bloat Tool` |
| AI-WARPINPUT-047 | 膨胀 | 细节 2 | 全选，输入 99999，按 Tab | 10 | `ai:tool/Adobe Bloat Tool` |
| AI-WARPINPUT-048 | 膨胀 | 细节 10 | 全选，输入 -99999，按 Tab | 1 | `ai:tool/Adobe Bloat Tool` |
| AI-WARPINPUT-049 | 膨胀 | 简化 50 | 全选，输入 99999，按 Tab | 100 | `ai:tool/Adobe Bloat Tool` |
| AI-WARPINPUT-050 | 膨胀 | 简化 100 | 全选，输入 -99999，按 Tab | 0.2 | `ai:tool/Adobe Bloat Tool` |
| AI-WARPINPUT-051 | 扇贝 | 宽度 100 pt | 全选，输入 99999，按 Tab | 1000 pt | `ai:tool/Adobe Scallop Tool` |
| AI-WARPINPUT-052 | 扇贝 | 宽度 1000 pt | 全选，输入 -99999，按 Tab | 1 pt | `ai:tool/Adobe Scallop Tool` |
| AI-WARPINPUT-053 | 扇贝 | 高度 100 pt | 全选，输入 99999，按 Tab | 1000 pt | `ai:tool/Adobe Scallop Tool` |
| AI-WARPINPUT-054 | 扇贝 | 高度 1000 pt | 全选，输入 -99999，按 Tab | 1 pt | `ai:tool/Adobe Scallop Tool` |
| AI-WARPINPUT-055 | 扇贝 | 角度 0° | 全选，输入 99999，按 Tab | 360° | `ai:tool/Adobe Scallop Tool` |
| AI-WARPINPUT-056 | 扇贝 | 角度 360° | 全选，输入 -99999，按 Tab | -360° | `ai:tool/Adobe Scallop Tool` |
| AI-WARPINPUT-057 | 扇贝 | 强度 50% | 全选，输入 99999，按 Tab | 100% | `ai:tool/Adobe Scallop Tool` |
| AI-WARPINPUT-058 | 扇贝 | 强度 100% | 全选，输入 -99999，按 Tab | 1% | `ai:tool/Adobe Scallop Tool` |
| AI-WARPINPUT-059 | 扇贝 | 复杂性 1 | 全选，输入 99999，按 Tab | 15 | `ai:tool/Adobe Scallop Tool` |
| AI-WARPINPUT-060 | 扇贝 | 复杂性 15 | 全选，输入 -99999，按 Tab | 0 | `ai:tool/Adobe Scallop Tool` |
| AI-WARPINPUT-061 | 扇贝 | 细节 2 | 全选，输入 99999，按 Tab | 10 | `ai:tool/Adobe Scallop Tool` |
| AI-WARPINPUT-062 | 扇贝 | 细节 10 | 全选，输入 -99999，按 Tab | 1 | `ai:tool/Adobe Scallop Tool` |
| AI-WARPINPUT-063 | 晶格化 | 宽度 100 pt | 全选，输入 99999，按 Tab | 1000 pt | `ai:tool/Adobe Cyrstallize Tool` |
| AI-WARPINPUT-064 | 晶格化 | 宽度 1000 pt | 全选，输入 -99999，按 Tab | 1 pt | `ai:tool/Adobe Cyrstallize Tool` |
| AI-WARPINPUT-065 | 晶格化 | 高度 100 pt | 全选，输入 99999，按 Tab | 1000 pt | `ai:tool/Adobe Cyrstallize Tool` |
| AI-WARPINPUT-066 | 晶格化 | 高度 1000 pt | 全选，输入 -99999，按 Tab | 1 pt | `ai:tool/Adobe Cyrstallize Tool` |
| AI-WARPINPUT-067 | 晶格化 | 角度 0° | 全选，输入 99999，按 Tab | 360° | `ai:tool/Adobe Cyrstallize Tool` |
| AI-WARPINPUT-068 | 晶格化 | 角度 360° | 全选，输入 -99999，按 Tab | -360° | `ai:tool/Adobe Cyrstallize Tool` |
| AI-WARPINPUT-069 | 晶格化 | 强度 50% | 全选，输入 99999，按 Tab | 100% | `ai:tool/Adobe Cyrstallize Tool` |
| AI-WARPINPUT-070 | 晶格化 | 强度 100% | 全选，输入 -99999，按 Tab | 1% | `ai:tool/Adobe Cyrstallize Tool` |
| AI-WARPINPUT-071 | 晶格化 | 复杂性 1 | 全选，输入 99999，按 Tab | 15 | `ai:tool/Adobe Cyrstallize Tool` |
| AI-WARPINPUT-072 | 晶格化 | 复杂性 15 | 全选，输入 -99999，按 Tab | 0 | `ai:tool/Adobe Cyrstallize Tool` |
| AI-WARPINPUT-073 | 晶格化 | 细节 2 | 全选，输入 99999，按 Tab | 10 | `ai:tool/Adobe Cyrstallize Tool` |
| AI-WARPINPUT-074 | 晶格化 | 细节 10 | 全选，输入 -99999，按 Tab | 1 | `ai:tool/Adobe Cyrstallize Tool` |
