# Photoshop 界面与操作实测

Photoshop 27.3.1，Windows 11 专业版 26200，简体中文，3840 × 2160，144 DPI。2026-12-27。用基本功能工作区建立 BAE-check 副本。测试文档为 1280 × 900 px、72 ppi、RGB 8 位、白色背景。数据描述这次实测，未验证的地方留空。

## 清单

| 文件 | 本轮读到的内容 | 还要核对 |
| --- | --- | --- |
| [menus.json](menus.json) | 11 个顶层菜单，按父路径和命令号区分出 782 项。包括条件出现、隐藏和动态项 | 其他文档类型、位深和工作模式，部分英文名 |
| [tools.json](tools.json) | 110 个工具标识。23 个位置上有 72 项，含编辑工具栏入口。其余含专用工作区工具。[选项栏](interaction/options.md) 已量 70 种工具的可见项 | 同组弹出顺序、出厂默认值与上下限 |
| [panels.json](panels.json) | 去掉第三方扩展后，47 个面板标识，另列画布 HUD 和上下文任务栏 | 面板菜单实测见各面板记录 |
| [shortcuts.json](shortcuts.json) | 快捷键窗口的摘要。应用程序菜单 701 行，面板菜单 421 行，工具 103 行，任务空间 39 行。保留无绑定行 | contextual 收录画笔输入。其他焦点差别待核 |
| [filters.json](filters.json) | 123 个滤镜入口、23 个图像调整。隐藏项和工作区入口也在内。上次滤镜和转换为智能滤镜单列在菜单 | 参数、单位、范围和初始值 |

- 对照键由 `ps:menu/`、`ps:tool/`、`ps:panel/` 或 `ps:filter/` 加上文件内的 `id` 组成。快捷键表使用 `ps:shortcut/`。当前进度脚本只读取 AI 和 PR。
- `scope: excluded` 表示网络生成、云文档或 Adobe 服务。只记录入口，未启动这些功能。清单不收录第三方插件、用户预设内容、最近文件和用户工作区名。
- `label` 是中文短名称，`en` 是动作管理器的英文名。六个校样选项用 `plateEn` 记录色版。缺英文名的动态项留空。负命令号是本次会话的动态编号，跨版本先按路径和名称复核。
- 菜单的 `keys` 是文档打开后的菜单提示。快捷键表来自“编辑 → 键盘快捷键 → Photoshop 默认值 → 摘要”。旧版还原、旧版通道均未勾选。多组绑定按显示次序保留，修饰键统一写成 Ctrl、Alt、Shift。表中有键位不代表已经按过。`occupied` 中的组合被别的程序占用，没有真按过。Camera Raw 滤镜的 Ctrl+Shift+A 属于这一类。
- 工具的 `group` 按单列工具栏的实测纵坐标排列。组内先按快捷键窗口的工具次序列出。工具的 `options` 依界面从左到右排列，`initialText` 只表示本次切换工具时所见的值。`null` 表示未测或不适用。`activeInGroup` 表示该次会话的组内代表工具。面板的 `visible` 是首次创建文档后的读取值，`shortcuts` 只索引键表中对应的命令。它不能代表完整的面板菜单。
- 实测数据不含截图。中文界面的截图只在实测机保留，文件名见各记录。颜色取屏幕 sRGB 字节值。尺寸在 100% 下用实测物理像素除以 1.5，保留两位小数。矩形均写作左、上、宽、高，右下边界不计入。字号仅在系统返回字体度量时标出。

## 怎样从清单找到操作

- 清单中每个 `observations` 名称都有 `interaction/<名称>.md` 和同名 JSON。先看每条的开始状态和操作，再比对结果。多个文件可能涉及同一 ID，例如图层既有[面板外观](interaction/layers.md)，也有[剪贴](interaction/clipping.md)、[叠加多个样式](interaction/layer-style-order.md)和[混合数值](interaction/blend-modes.md)。有记录只表示覆盖了其中一部分。
- [工作区](interaction/workspace.md)、[单列和双列工具栏](interaction/toolbar.md)、[画笔设置](interaction/brush-settings.md)、[画笔键鼠](interaction/brush-tool.md)、[圆笔断面](interaction/brush-profile.md)均在实机核对。键表的 `contextual` 是手动实测的组合键鼠，`cases` 指向实际操作。它独立于快捷键窗口导出的四表。
- 滤镜与调整的 `parameters` 先按打开时可见的数值框排列。`initialText` 保留当前显示的小数位和空框，空值不按 0 处理。单位仅在能确认时填写。未测上下限为 `null`。下拉框、开关和自绘控件见对应记录。比如[色阶](interaction/levels.md)、[液化](interaction/liquify.md)、[Camera Raw](interaction/camera-raw-filter.md)。
- 面板菜单在各同名文件的 `menuGroups` 里。分组之间有分隔线。布尔值表示这次打开时是否可用、选中或带下一级。单独展开子菜单、焦点和拖放仍需逐项测。

## 怎样判断菜单什么时候变灰

`states` 和文件开头的 `stateOrder` 一一对应。`on` 可用，`off` 灰显，`hidden` 不显示，`null` 表示这条路径在该次读取中不存在。不同状态的标题变化见 `titles`。这里记录每条命令自己的标志，打开子菜单还要求父项可用。

| 状态 | 复现条件 |
| --- | --- |
| empty | 无文档，主屏幕 |
| bg | 仅白色背景层 |
| pixel | 背景上新增像素层 A。在 (220,180) 到 (760,560) 填充 #4979AA，取消选择 |
| selection | 在 A 上选取 (340,230) 到 (790,610) |
| locked | 取消选区，对 A 全部锁定 |
| hidden | 解除锁定，隐藏 A，仍选中 A |
| multi | 显示 A，新增空层 B，同时选中 A 和 B |

例如 `ps:menu/layer-1166` 在单个可见像素层上显示“向下合并”，多选时显示“合并图层”。单独选中隐藏或全锁的 A 时该项变灰。选中矩形后，图像调整里的色调均化会多出省略号。

## 外观记录

每份记录的 `cases` 按操作编号排列，`covers` 反查清单。外观数据在 `layout` 数组里。每项 `screenshot` 对应本机中文界面截图的文件名，仓库只含测量数据。

- `sizePx` 是实际截图宽高，`originPx` 是有记录时的屏幕物理坐标。
- `size` 和 `rect` 都已按 144 DPI 折算为 100% 像素。矩形次序为左、上、宽、高。原点取截图左上角。不同尺寸分别量取，不能只按比例拉伸。
- `controls` 为系统控件，`ink` 为可见图文边界。工具选项栏按工具另存 `native` 和 `options`。可见边界、命中范围、勾选状态和系统的启用状态是不同数据。

运行 `python tools/ps/check_layouts.py docs/reference/ps` 核对外观记录的尺寸和编号。加上 `--shots <截图目录>` 会在本机逐张核对原图像素尺寸。

## 复采

用 [snapshot.jsx](../../../tools/ps/snapshot.jsx) 的 `snapshot(outputFile)` 从 COM 读取动作管理器。按上表分别保存七份同名 JSON。把快捷键窗口导出的摘要命名为 `bindings.html`。原始文件只留在本机私有临时目录。执行 `python tools/ps/inventory.py <输入目录> <新建的审核目录>`，逐项检查动态名称、用户信息和数量后再提交。工作区副本里的设置和截图不随仓库发布。

审核基础清单后，运行 `python tools/ps/links.py docs/reference/ps`，从已复核的记录建立双向索引并补充空白数值参数。静态采集不会生成手工标注和键鼠记录。用 `python tools/ps/links.py docs/reference/ps --check` 检查重号、缺少对应清单 ID 和漏更新的索引。
