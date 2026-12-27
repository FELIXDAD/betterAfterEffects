# Photoshop 界面与操作实测

Photoshop 27.3.1，Windows 11 专业版 26200，简体中文，3840 × 2160，144 DPI。2026-12-27。用基本功能工作区建立 BAE-check 副本。测试文档为 1280 × 900 px、72 ppi、RGB 8 位、白色背景。数据描述这次实测，未验证的地方留空。

## 从外观开始核对

[外观索引](appearance.md) 按面板 ID 和窗口名列出用例、截图尺寸状态和菜单条数。工作区的顶层矩形与色值另见 [基本功能工作区](interaction/workspace.md)。各记录的版本、语言和样本状态以本页及对应文件为准。第一轮先核对能直接看到的控件，后续还要逐项验证焦点、拖动、按键、撤销和输入边界。

| 要对照的部分 | 实测入口 |
| --- | --- |
| 快捷键 | [默认键位对照](shortcut-map.md)、[快捷键窗口](interaction/keyboard-shortcuts.md)、[菜单页](interaction/menus.md)、[自定义工具栏](interaction/customize-toolbar.md)、[画笔实按](interaction/brush-tool.md) |
| 菜单状态 | [展开状态对照](menu-states.md)按 8 种实测条件列出可用、灰显和勾选，关联每次展开的用例号 |
| 面板菜单 | [两次展开面板菜单的差异](panel-menus.md)对照 29 个面板的命令增减、灰显和勾选标记位置 |
| 数值输入 | [越界提示](numeric-prompts.md)按图标、说明框和确定按钮的实测位置分组，链接到原输入用例 |
| 窗口与工具栏 | [无文档主屏幕](interaction/home.md)、[文档标签与排列](interaction/document-tabs.md)、[右击工具组](interaction/tool-groups.md)、[选项栏](interaction/options.md)、[变换选项栏](interaction/transform-options.md) |
| 菜单弹窗 | [文件](interaction/menu-file.md)、[编辑](interaction/menu-edit.md)、[图像](interaction/menu-image.md)、[图层](interaction/menu-layer.md)、[文字](interaction/menu-type.md)、[选择](interaction/menu-select.md)、[滤镜](interaction/menu-filter.md)、[视图](interaction/menu-view.md)、[增效工具](interaction/menu-plugins.md)、[窗口](interaction/menu-window.md)、[帮助](interaction/menu-help.md) |
| 图层与属性 | [图层面板](interaction/layers.md)、[行内重命名](interaction/rename-layer.md)、[图层样式](interaction/layer-style.md)、[像素](interaction/properties-pixel.md)、[形状](interaction/properties-shape.md)、[画板](interaction/properties-artboard.md)、[蒙版](interaction/properties-mask.md)、[18 种调整](interaction/properties-adjustments.md) |
| 图像处理 | [滤镜库 47 项](interaction/gallery-effects.md)、[液化网格与消失点平面](interaction/filter-states.md)、[直接生成历史项的 16 个命令](interaction/direct-filters.md)、[渐变编辑器](interaction/gradient-editor.md)、[颜色净化](interaction/decontaminate.md)、[色调均化](interaction/equalize.md) |
| 系统文件窗口 | [17 个入口的尺寸与排列](file-windows.md)对照初开、拉宽、最小三档，标明首屏绘制不全与控件重叠的位置 |
| 文件与输出 | [存储副本](interaction/save-copy.md)、[PNG](interaction/png-options.md)、[TIFF](interaction/tiff-options.md)、[GIF](interaction/gif-options.md)、[WebP](interaction/webp-options.md)、[JPEG 2000](interaction/jpeg2000-options.md)、[渲染视频](interaction/render-video.md)、[数据组](interaction/data-sets.md) |

### 已知缺口

- 在七个初始状态中，OpenColorIO 面板与变换、参数滤镜的菜单入口隐藏。画布 HUD 灰显。Transmute Sandbox 仅在面板接口中出现，没找到对应窗口菜单。未变更首选项去开启这些入口。
- 火焰、图片框、树在七个初始状态和矩形工作路径下，动作管理器均返回禁用。实际展开[滤镜菜单](interaction/menu-filter.md)时，普通像素层上三项均显示黑字，Windows 菜单也报告可用。未执行这三项。Neural Filters、AI 降噪、AI 锐化、天空替换、匹配字体均未启动。后几项的联网或模型依赖没验证。
- 打包与增强型控件在初始状态均灰显。未采远程连接、系统信息、关于页面、联机帮助、外部应用、扫描仪和清除用户设置类确认窗口。Adobe 服务及云文档只记入口。
- 存储副本的普通 JPEG 格式选项没看清。三次尝试中未获得可信的 JPEG 选项窗口，有一次仍然进入 [Photoshop 格式选项](interaction/psd-options.md)。JPEG 2000、JPEG XL 各有独立窗口，不能代用。文件格式的后续确认、部分二级面板及错误提示仍需补测。
- 各布局的最窄宽度可能受同列面板限制。没有标明测得上限、下限的数值只表示当前样本。未取得系统字体信息的自绘文字只量可见边界。图标区只给位置、大小和状态，不提供原图。

## 清单

| 文件 | 本轮读到的内容 | 还要核对 |
| --- | --- | --- |
| [menus.json](menus.json) | 11 个顶层菜单、65 个子菜单，另按父路径和命令号区分 782 项命令。包括条件出现、隐藏和动态项 | 其他文档类型、位深和工作模式，部分英文名 |
| [tools.json](tools.json) | 110 个工具标识。23 个位置上有 72 项，含编辑工具栏入口。其余含专用工作区工具。[选项栏](interaction/options.md) 已量 70 种工具的可见项 | 右击组内顺序已核。已核 117 个启用的数值框的提示范围，另有 [56 个下拉列表](interaction/option-lists.md) 的行序和选中状态。长按、出厂默认值与条件启用项待测 |
| [panels.json](panels.json) | 去掉第三方扩展后，47 个面板标识，另列画布 HUD 和上下文任务栏 | 面板菜单实测见各面板记录 |
| [shortcuts.json](shortcuts.json) | 快捷键窗口的摘要。应用程序菜单 701 行，面板菜单 421 行，工具 103 行，任务空间 39 行。保留无绑定行 | contextual 收录画笔输入。其他焦点差别待核 |
| [filters.json](filters.json) | 123 个滤镜入口、23 个图像调整。隐藏项和工作区入口也在内。上次滤镜和转换为智能滤镜单列在菜单 | 参数、单位、范围和初始值 |

- 对照键由 `ps:menu/`、`ps:tool/`、`ps:panel/` 或 `ps:filter/` 加上文件内的 `id` 组成。快捷键表使用 `ps:shortcut/`。当前进度脚本只读取 AI 和 PR。
- `scope: excluded` 表示网络生成、云文档或 Adobe 服务。只记录入口，未启动这些功能。清单不收录第三方插件、用户预设内容、最近文件和用户工作区名。
- 菜单清单的 `label` 是中文短名称，`en` 优先用动作管理器的英文名。34 个未返回英文名的动态项沿用菜单实测记录的对照译名，标记 `enSource: translation`。六个校样选项用 `plateEn` 记录色版。负命令号是本次会话的动态编号，跨版本先按路径和名称复核。
- `popupCases` 按截图的样本标记关联实际展开菜单的用例。用例号在对应面板的 `cases` 中，按 `screenshot` 找到同一次的 `layout`。未见到某一行时不推断其显示状态。动作管理器的 `multi` 选中两层，菜单截图的 `threePixels` 选中三个错位像素层，分开对照。
- 工具和面板的 `enSource` 标出英文名称来源。`menu` 来自动作管理器的窗口菜单，`panel` 是中文界面中原本显示的英文名，`translation` 为中文名称的对照译名。未切换英文界面。8 个专用工具未返回名称，只留工具标识。
- 工具选项和滤镜参数的 `en` 为对照译名，来源见清单顶部的 `source.fieldEnSource`。按工具或滤镜区分同名字段。例如渐变工具的“对称”对应 Reflected，画笔工具里的同名入口对应 Symmetry。只有图标而没看清名称的，沿用对形状的简短描述，不推断功能。
- 菜单的 `keys` 是文档打开后的菜单提示。快捷键表来自“编辑 → 键盘快捷键 → Photoshop 默认值 → 摘要”。旧版还原、旧版通道均未勾选。多组绑定按显示次序保留，修饰键统一写成 Ctrl、Alt、Shift。表中有键位不代表已经按过。`occupied` 中的组合被别的程序占用，没有真按过。Camera Raw 滤镜的 Ctrl+Shift+A 属于这一类。
- 工具的 `group` 按单列工具栏的实测纵坐标排列。组内先按快捷键窗口的工具次序列出，再逐组与右击弹层核对。工具的 `options` 依界面从左到右排列，`initialText` 只表示本次切换工具时所见的值。`null` 表示未测或不适用。`activeInGroup` 表示该次会话的组内代表工具。面板的 `visible` 是首次创建文档后的读取值，`shortcuts` 只索引键表中对应的命令。它不能代表完整的面板菜单。
- 实测数据不含截图。中文界面的截图只在实测机保留，文件名见各记录。颜色取屏幕 sRGB 字节值。尺寸在 100% 下用实测物理像素除以 1.5，保留两位小数。矩形均写作左、上、宽、高，右下边界不计入。字号仅在系统返回字体度量时标出。

## 怎样从清单找到操作

- 清单中每个 `observations` 名称都有 `interaction/<名称>.md` 和同名 JSON。先看每条的开始状态和操作，再比对结果。多个文件可能涉及同一 ID，例如图层既有[面板外观](interaction/layers.md)，也有[剪贴](interaction/clipping.md)、[叠加多个样式](interaction/layer-style-order.md)和[混合数值](interaction/blend-modes.md)。有记录只表示覆盖了其中一部分。
- [工作区](interaction/workspace.md)、[单列和双列工具栏](interaction/toolbar.md)、[画笔设置](interaction/brush-settings.md)、[画笔键鼠](interaction/brush-tool.md)、[圆笔断面](interaction/brush-profile.md)均在实机核对。键表的 `contextual` 是手动实测的组合键鼠，`cases` 指向实际操作。它独立于快捷键窗口导出的四表。
- 滤镜与调整的 `parameters` 先按打开时可见的数值框排列。`initialText` 保留当前显示的小数位和空框，空值不按 0 处理。单位仅在能确认时填写。未测上下限为 `null`。下拉框、开关和自绘控件见对应记录。比如[色阶](interaction/levels.md)、[液化](interaction/liquify.md)、[Camera Raw](interaction/camera-raw-filter.md)。
- 面板菜单的 `menuGroups` 记录初次打开的分组。普通像素层状态下另量了 29 个面板菜单和 10 个可展开的子菜单，共 470 个命令项和 147 条分隔线。找 `layout` 中截图名以 `popup-` 开头的记录。每行保留系统矩形与可见内容边界。勾选和灰显分别存放。329 项通过 `shortcutRef` 对上快捷键表的 `panels` 行，尚未逐项按键。
- `nativeCommand` 是这次菜单弹出的命令号。子菜单使用上级截图名和从零起算的行号，行号包括分隔线。没有创建时间轴时，“转到”等六行仍画灰色箭头，`arrow` 为真，系统未返回可展开的分支，`submenu` 为假。操作用例中的 `sourceCase` 可回查打开该窗口时的面板菜单。

## 面板菜单和选项窗口

图层面板在只有背景层时显示 15 项，选中普通像素层 A 后显示 27 项。两种状态均保留，不能只看其中一份。字符、段落和仿制源另测了拖出标签、向内外拖动边缘、双击收起、重新展开和折成图标。外窗与内容区的高度分开记录。

| 面板 | 从面板打开的窗口 |
| --- | --- |
| [图层](interaction/layers.md)、[时间轴](interaction/timeline.md) | [图层面板选项](interaction/layers-options.md)、[动画面板选项](interaction/timeline-options.md) |
| [通道](interaction/channels.md)、[路径](interaction/paths.md) | [通道面板选项](interaction/channels-options.md)、[新建通道](interaction/channel-new.md)、[新建专色通道](interaction/spot-channel-new.md)、[路径面板选项](interaction/paths-options.md)、[新建路径](interaction/path-new.md) |
| [历史记录](interaction/history.md)、[图层复合](interaction/layer-comps.md) | [历史记录选项](interaction/history-options.md)、[新建快照](interaction/history-snapshot.md)、[新建图层复合](interaction/comp-new.md) |
| [动作](interaction/actions.md) | [新建组](interaction/action-set-new.md)、[回放选项](interaction/actions-playback.md) |
| [信息](interaction/info.md)、[导航器](interaction/navigator.md) | [信息面板选项](interaction/info-options.md)、[显示框颜色](interaction/navigator-options.md) |
| [段落样式](interaction/paragraph-styles.md) | [段落样式选项的七页和五个列表](interaction/paragraph-style-options.md) |
| [段落](interaction/paragraph.md) | [对齐的十个输入框和联动](interaction/paragraph-justify.md)、[连字符连接的开关和五个输入范围](interaction/paragraph-hyphen.md) |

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

菜单组另列在 `groups`，用 `parent` 串接上一级 ID，顶层按实际菜单栏从左至右排列。组和命令各有独立状态。例如普通像素层上 `ps:menu/layer-group-1230` 显示“将图层与选区对齐”，多选图层时显示“对齐”。标题差别在 `labelByState` 和 `enByState` 中。

菜单外观共 91 个展开状态、1,635 行，含分隔线。11 个主菜单都量了无文档和普通像素层两种状态。65 个子菜单量了 59 个，余下“最近打开文件”和“选择性粘贴”灰显，四个滤镜组隐藏。展开记录按菜单组引用清单，单行用 `controls[].menu` 对应命令或下级组。行的 `enabled`、`checked` 来自当时的 Windows 弹窗。清单的 `states` 来自 Photoshop 动作管理器。勾选和灰显可以同时存在，界面对照优先用同状态下的弹窗数据。

例如 `ps:menu/layer-1166` 在单个可见像素层上显示“向下合并”，多选时显示“合并图层”。单独选中隐藏或全锁的 A 时该项变灰。选中矩形后，图像调整里的色调均化会多出省略号。

## 数值范围和下拉项

在 `tools.json` 的 `options` 与 `filters.json` 的 `parameters` 中，`rangeCase` 指向范围实测编号，`listCase` 指向下拉框实测编号。用编号查同页的 `cases`。上下限随条件变化时还要看 `when` 和 `fixturePx`。初始显示、可键入的字符、移焦后显示、滑轨端点分别核对。原框灰显时先按记录启用。

滤镜和调整的 398 个参数中，349 个有范围记录，35 个有下拉框记录，另有 6 个用 `controlCase` 指向开关或色块。其余 8 个仍缺有效边界。色相和明度三次未能稳定输入，三种模糊的聚焦框灰显，镜头光晕和纤维未继续测试渲染。

| 部分 | 实测记录 |
| --- | --- |
| 工具选项栏 | [选区](interaction/option-limits-select.md)、[修复](interaction/option-limits-retouch.md)、[绘画](interaction/option-limits-paint.md)、[擦除与明暗](interaction/option-limits-erase.md)、[形状](interaction/option-limits-shape.md)、[画板、文字与视图](interaction/option-limits-canvas.md)、[下拉框](interaction/option-lists.md) |
| 图像调整 | [影调](interaction/tonal-ranges.md)、[色彩](interaction/color-ranges.md)、[匹配、替换颜色和黑白](interaction/match-ranges.md) |
| 滤镜库 | [初值](interaction/gallery-effects.md)、[129 个滑块](interaction/gallery-ranges.md)、[16 个下拉框](interaction/gallery-lists.md)、[反相和发光颜色](interaction/gallery-controls.md) |
| 专用工作区 | [选择并遮住](interaction/select-and-mask.md)、[内容识别填充](interaction/content-aware-fill.md)、[模糊画廊](interaction/blurgallery-ranges.md)、[路径模糊下拉框](interaction/path-blur.md)、[HDR 色调](interaction/hdr-ranges.md) |
| 常规滤镜 | [模糊和边缘](interaction/blur-ranges.md)、[锐化、杂色和位移](interaction/noise-ranges.md)、[扭曲和拼贴](interaction/distort-ranges.md)、[像素化和油画](interaction/pixel-ranges.md)、[波浪联动](interaction/wave-pair.md)、[自定矩阵](interaction/custom-ranges.md)、[滤镜与调整的下拉框](interaction/filter-lists.md) |
| 镜头、液化与消失点 | [启用条件](interaction/filter-states.md)、[数值框](interaction/workspace-filter-ranges.md)、[下拉框](interaction/lens-filter-lists.md) |

例如液化初始工具的速率框灰显为 0。单击左侧第 4 个工具后速率为 80，输入范围为 0 至 100。波浪的最小波长改成 500 后按 Tab，最大波长从 120 改成 501。若键入 9999 并确认范围提示，焦点还在原框，两个值暂为 998 和 120。

## 外观记录

每份记录的 `cases` 按操作编号排列，`covers` 反查清单。外观数据在 `layout` 数组里。每项 `screenshot` 对应本机中文界面截图的文件名，仓库只含测量数据。

- `sizePx` 是实际截图宽高，`originPx` 是有记录时的屏幕物理坐标。
- `size` 和 `rect` 都已按 144 DPI 折算为 100% 像素。矩形次序为左、上、宽、高。原点取截图左上角。不同尺寸分别量取，不能只按比例拉伸。
- `controls` 为系统控件，`ink` 为可见图文边界。工具选项栏按工具另存 `native` 和 `options`。可见边界、命中范围、勾选状态和系统的启用状态是不同数据。
- 对话框的 `en` 和 `displayEn` 分别是控件和显示值的对照译名。实测界面为简体中文。`display` 记录该状态下的读数，`checked` 记录勾选或单选状态。图层样式的页级 `checked` 列出左侧已启用的效果。输入框的 `maxLength` 是系统返回的长度限制，数值范围另看 `minimum` 和 `maximum`。
- 截图名以 `panel-choice-` 开头的下拉框按系统行序保留分隔线。`rect` 为系统行矩形，`background` 为行底色，`highlightRect` 单独量出选中项的色带。以 [段落样式](interaction/paragraph-style-options.md) 的语言列表为例，行高 17.33 px，高亮为 18 px。虚线框和当前选中项可以分开出现。

运行 `python tools/ps/check_layouts.py docs/reference/ps` 核对同名文档、用例编号和外观尺寸。加上 `--shots <截图目录>` 会查找所有截图引用，并逐张核对 layout 中原图的像素尺寸。更新双向索引后运行 `python tools/ps/appearance.py docs/reference/ps` 生成外观索引。加上 `--check` 只检查有无遗漏。

在保留原图的本机运行 `python tools/ps/prompt_layout.py docs/reference/ps --shots <截图目录> --check`，逐张核对越界提示中的控件布局、标题栏取色和两行文字边界。去掉 `--check` 可更新汇总表和 JSON。

运行 `python tools/ps/panel_menus.py docs/reference/ps --shots <截图目录> --check`，核对两批面板菜单的行序、灰显和勾选差异。去掉 `--check` 更新面板菜单对照表。

## 复采

在已获前台的 Photoshop 内展开菜单或下拉框，再调用 [menu_layout.py](../../../tools/ps/menu_layout.py)。`read_popup` 接收菜单窗口句柄和进程号，返回每行的屏幕边界、命令号和状态。`read_combo_popup` 接收组合框句柄和进程号，返回输入框与弹出列表的屏幕边界、从零起算的选中行、行数、相对列表左上角的行边界和字体度量。两者返回的原始边界均为物理像素，次序为左、上、右、下。它们不发送按键，也不读取菜单文字。自绘列表的项目名和分隔线要对本机截图逐行标注。关闭列表后重查选中行。

离线调用 `project_combo_popup(capture, image, reviewed)`。依次传入 `read_combo_popup` 的返回值、同次采集的列表原图、按行复核的中英文短名二元组。分隔线占一项，传 `None`。图片尺寸、行数或选中行与原始数据不符时先复核。行被裁掉时另采可见部分，不能按行高补出看不见的内容。

用 [snapshot.jsx](../../../tools/ps/snapshot.jsx) 的 `snapshot(outputFile)` 从 COM 读取动作管理器。按上表分别保存七份同名 JSON。把快捷键窗口导出的摘要命名为 `bindings.html`。原始文件只留在本机私有临时目录。执行 `python tools/ps/inventory.py <输入目录> <新建的审核目录>`，逐项检查动态名称、用户信息和数量后再提交。工作区副本里的设置和截图不随仓库发布。

审核基础清单后，运行 `python tools/ps/links.py docs/reference/ps`，从已复核的记录建立双向索引并补充空白数值参数。静态采集不会生成手工标注和键鼠记录。用 `python tools/ps/links.py docs/reference/ps --check` 检查重号、缺少对应清单 ID 和漏更新的索引。
