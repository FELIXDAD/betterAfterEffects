# Photoshop 菜单展开状态对照

Photoshop 27.3.1，Windows 11，简体中文，144 DPI。按实际展开的菜单逐行记录。此处只记录展开状态，操作与按键另见对应实测记录。

共 91 张弹出菜单，1306 个非分隔行，含子菜单入口。其中 1303 行有清单 ID，覆盖 782 条命令中的 707 条。另外三行属于临时工作区和第三方扩展。27 行可用且勾选，9 行灰显且勾选，勾选与可用性独立记录。

可表示可用，灰表示灰显，✓ 表示已勾选。— 表示本状态未取得这一行，不能据此判为隐藏。未记表示未记录状态。子菜单入口的状态与子菜单是否实际展开分开记录。ID 省略 `ps:menu/`。英文名来自菜单接口，标 † 的是中文界面对照译名，标 ‡ 的只列校样色版。

[菜单清单](menus.json) 的 states 记录动作管理器在七个样本中的返回值。本页对应 popupCases，值是实际打开菜单的用例号。标题随状态变化时，表内列清单短名，各次显示名查对应 JSON 的 controls。

## 复现时注意

- 选择普通像素层，滤镜的火焰、图片框、树在动作管理器中禁用，在展开的 Windows 菜单中可用。未执行这三项。
- 清单的 multi 选中 A 与空层 B。弹层的 threePixels 选中 A 和两份错位副本。前者分布菜单及八个命令禁用，后者都可用。两个样本的选择内容也不同。
- 选择点文字时已结束文字编辑。智能对象列使用三层合成的智能对象，智能滤镜列使用普通层转成的智能对象并添加一次反相。双形状层列同时选中两个矩形。

## 各菜单入口

| 菜单 | 命令总数 | 展开时见到的命令数 | 子菜单未展开 |
| --- | ---: | ---: | --- |
| [文件](interaction/menu-file.md) | 66 | 60 | 最近打开文件 |
| [编辑](interaction/menu-edit.md) | 89 | 81 | 选择性粘贴 |
| [图像](interaction/menu-image.md) | 64 | 63 | — |
| [图层](interaction/menu-layer.md) | 177 | 175 | — |
| [文字](interaction/menu-type.md) | 68 | 65 | — |
| [选择](interaction/menu-select.md) | 24 | 24 | — |
| [滤镜](interaction/menu-filter.md) | 129 | 77 | 画笔描边、素描、纹理、艺术效果 |
| [视图](interaction/menu-view.md) | 81 | 81 | — |
| [增效工具](interaction/menu-plugins.md) | 1 | 1 | — |
| [窗口](interaction/menu-window.md) | 69 | 67 | — |
| [帮助](interaction/menu-help.md) | 14 | 13 | — |

## 文件 · File

位置、尺寸和复现步骤见 [文件](interaction/menu-file.md)。

| ID | 菜单项 | 英文 | 无文档 | 像素层 | 矩形选区 | 三像素层 | 点文字 | 智能对象 | 双形状层 | 智能滤镜 |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| file-group-2100 | 子菜单 · 最近打开文件 | Open Recent | 灰 | 灰 | — | — | — | — | — | — |
| file-group-1600 | 子菜单 · 导出 | Export | 可 | 可 | — | — | — | — | — | — |
| file-group-1650 | 子菜单 · 自动 | Automate | 可 | 可 | — | — | — | — | — | — |
| file-group-1675 | 子菜单 · 脚本 | Scripts | 可 | 可 | — | — | — | — | — | — |
| file-group-1500 | 子菜单 · 导入 | Import | 可 | 可 | — | — | — | — | — | — |
| file-10 | 新建... | New | 可 | 可 | — | — | — | — | — | — |
| file-11 | 新建 OpenColorIO... | New OpenColorIO | — | — | — | — | — | — | — | — |
| file-20 | 打开... | Open | 可 | 可 | — | — | — | — | — | — |
| file-1520 | 在 Bridge 中浏览... | Browse in Bridge | 可 | 可 | — | — | — | — | — | — |
| file-21 | 打开为... | Open As | 可 | 可 | — | — | — | — | — | — |
| file-22 | 打开为智能对象... | Open as Smart Object | 可 | 可 | — | — | — | — | — | — |
| file-24 | 打开为 OpenColorIO... | Open as OpenColorIO | — | — | — | — | — | — | — | — |
| file-2103 | 最近打开文件 → 清除最近的文件列表 | Clear Recent File List | — | — | — | — | — | — | — | — |
| file-31 | 关闭 | Close | 灰 | 可 | — | — | — | — | — | — |
| file-37 | 关闭全部 | Close All | 灰 | 可 | — | — | — | — | — | — |
| file-46 | 关闭其它 | Close Others | 灰 | 灰 | — | — | — | — | — | — |
| file-1530 | 关闭并转到 Bridge... | Close and Go to Bridge | 灰 | 可 | — | — | — | — | — | — |
| file-30 | 存储 | Save | 灰 | 可 | — | — | — | — | — | — |
| file-32 | 存储为... | Save As | 灰 | 可 | — | — | — | — | — | — |
| file-33 | 存储副本... | Save a Copy | 灰 | 可 | — | — | — | — | — | — |
| file-34 | 恢复 | Revert | 灰 | 灰 | — | — | — | — | — | — |
| file-5967 | 邀请参与编辑... | Invite to Edit | — | — | — | — | — | — | — | — |
| file-5966 | 共享以供审阅 | Share for Review | — | — | — | — | — | — | — | — |
| file-3444 | 导出 → 快速导出为 PNG | Quick Export as PNG † | — | 可 | — | — | — | — | — | — |
| file-3443 | 导出 → 导出为... | Export As | — | 可 | — | — | — | — | — | — |
| file-2332 | 导出 → 导出首选项... | Export Preferences | — | 可 | — | — | — | — | — | — |
| file-1695 | 导出 → 存储为 Web 所用格式... | Save for Web | — | 可 | — | — | — | — | — | — |
| file-d745 | 导出 → 画板至文件... | Artboards to Files † | — | 灰 | — | — | — | — | — | — |
| file-d746 | 导出 → 将画板导出到 PDF... | Artboards to PDF † | — | 灰 | — | — | — | — | — | — |
| file-d747 | 导出 → 将图层导出到文件... | Layers to Files † | — | 可 | — | — | — | — | — | — |
| file-d748 | 导出 → 将图层复合导出到 PDF... | Layer Comps to PDF † | — | 灰 | — | — | — | — | — | — |
| file-d749 | 导出 → 图层复合导出到文件... | Layer Comps to Files † | — | 灰 | — | — | — | — | — | — |
| file-d750 | 导出 → 颜色查找表... | Color Lookup Tables † | — | 可 | — | — | — | — | — | — |
| file-7806 | 导出 → 数据组作为文件... | Data Sets as Files | — | 灰 | — | — | — | — | — | — |
| file-d641 | 导出 → 路径到 Illustrator... | Paths to Illustrator | — | 可 | — | — | — | — | — | — |
| file-d642 | 导出 → 渲染视频... | Render Video | — | 可 | — | — | — | — | — | — |
| file-5959 | 邀请... | Invite | — | — | — | — | — | — | — | — |
| file-15201 | 搜索 Adobe Stock... | Search Adobe Stock | 可 | 可 | — | — | — | — | — | — |
| file-15202 | 搜索 Adobe Express 模板... | Search Adobe Express Templates | 可 | 可 | — | — | — | — | — | — |
| file-1032 | 置入嵌入对象... | Place Embedded | 灰 | 可 | — | — | — | — | — | — |
| file-3090 | 置入链接的智能对象... | Place Linked | 灰 | 可 | — | — | — | — | — | — |
| file-30900 | 置入免费的 Adobe Stock 图像… | Place Free Adobe Stock Images | 灰 | 可 | — | — | — | — | — | — |
| file-3092 | 打包… | Package | 灰 | 灰 | — | — | — | — | — | — |
| file-1180 | 自动 → 批处理... | Batch | — | 可 | — | — | — | — | — | — |
| file-1696 | 自动 → PDF 演示文稿... | PDF Presentation | — | 可 | — | — | — | — | — | — |
| file-1169 | 自动 → 创建快捷批处理... | Create Droplet | — | 可 | — | — | — | — | — | — |
| file-3098 | 自动 → 生成器插件 | Generator Plugins | — | 灰 | — | — | — | — | — | — |
| file-d728 | 自动 → 裁剪并拉直照片 | Crop and Straighten Photos | — | 可 | — | — | — | — | — | — |
| file-d729 | 自动 → 联系表 II... | Contact Sheet II † | — | 可 | — | — | — | — | — | — |
| file-d730 | 自动 → Photomerge... | Photomerge † | — | 可 | — | — | — | — | — | — |
| file-d731 | 自动 → 合并到 HDR Pro... | Merge to HDR Pro † | — | 可 | — | — | — | — | — | — |
| file-d732 | 自动 → 镜头校正... | Lens Correction † | — | 可 | — | — | — | — | — | — |
| file-d733 | 自动 → 条件模式更改... | Conditional Mode Change † | — | 可 | — | — | — | — | — | — |
| file-d734 | 自动 → 限制图像... | Fit Image † | — | 可 | — | — | — | — | — | — |
| file-d737 | 脚本 → 图像处理器... | Image Processor † | — | 可 | — | — | — | — | — | — |
| file-d738 | 脚本 → 删除所有空图层 | Delete All Empty Layers † | — | 可 | — | — | — | — | — | — |
| file-d739 | 脚本 → 拼合所有蒙版 | Flatten All Masks † | — | 可 | — | — | — | — | — | — |
| file-d740 | 脚本 → 拼合所有图层效果 | Flatten All Layer Effects † | — | 可 | — | — | — | — | — | — |
| file-d741 | 脚本 → 脚本事件管理器... | Script Events Manager † | — | 可 | — | — | — | — | — | — |
| file-d742 | 脚本 → 将文件载入堆栈... | Load Files into Stack † | — | 可 | — | — | — | — | — | — |
| file-d743 | 脚本 → 统计... | Statistics † | — | 可 | — | — | — | — | — | — |
| file-d744 | 脚本 → 载入多个 DICOM 文件... | Load Multiple DICOM Files † | — | 可 | — | — | — | — | — | — |
| file-1676 | 脚本 → 浏览... | Browse | — | 可 | — | — | — | — | — | — |
| file-7805 | 导入 → 变量数据组... | Variable Data Sets | — | 灰 | — | — | — | — | — | — |
| file-6362 | 导入 → 视频帧到图层... | Video Frames to Layers | — | 可 | — | — | — | — | — | — |
| file-d467 | 导入 → 注释... | Notes | — | 可 | — | — | — | — | — | — |
| file-d766 | 导入 → WIA 支持... | WIA Support | — | 可 | — | — | — | — | — | — |
| file-1137 | 文件简介... | File Info | 灰 | 可 | — | — | — | — | — | — |
| file-2101 | 打印... | Print | 灰 | 可 | — | — | — | — | — | — |
| file-177 | 打印一份 | Print One Copy | 灰 | 可 | — | — | — | — | — | — |
| file-36 | 退出 | Exit | 可 | 可 | — | — | — | — | — | — |

## 编辑 · Edit

位置、尺寸和复现步骤见 [编辑](interaction/menu-edit.md)。

| ID | 菜单项 | 英文 | 无文档 | 像素层 | 矩形选区 | 三像素层 | 点文字 | 智能对象 | 双形状层 | 智能滤镜 |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| edit-group-1298 | 子菜单 · 选择性粘贴 | Paste Special | 灰 | 灰 | — | — | — | — | — | — |
| edit-group-2200 | 子菜单 · 变换 | Transform | 灰 | 可 | — | — | — | — | — | — |
| edit-group-2910 | 子菜单 · 清理 | Purge | 可 | 可 | — | — | — | — | — | — |
| edit-group-2448 | 子菜单 · 预设 | Presets | 可 | 可 | — | — | — | — | — | — |
| edit-group-2300 | 子菜单 · 首选项 | Preferences | 可 | 可 | — | — | — | — | — | — |
| edit-101 | 还原 | Undo | 灰 | 可 | — | — | — | — | — | — |
| edit-132 | 重做 | Redo | 灰 | 灰 | — | — | — | — | — | — |
| edit-133 | 切换最终状态 | Toggle Last State | 灰 | 可 | — | — | — | — | — | — |
| edit-1962 | 前进一步 | Step Forward | — | — | — | — | — | — | — | — |
| edit-1961 | 后退一步 | Step Backward | — | — | — | — | — | — | — | — |
| edit-1154 | 渐隐... | Fade | 灰 | 灰 | — | — | — | — | — | — |
| edit-103 | 剪切 | Cut | 灰 | 灰 | — | — | — | — | — | — |
| edit-104 | 拷贝 | Copy | 灰 | 可 | — | — | — | — | — | — |
| edit-1107 | 合并拷贝 | Copy Merged | 灰 | 灰 | — | — | — | — | — | — |
| edit-105 | 粘贴 | Paste | 灰 | 灰 | — | — | — | — | — | — |
| edit-9143 | 选择性粘贴 → 粘贴且不使用任何格式 | Paste without Formatting | — | — | — | — | — | — | — | — |
| edit-1297 | 选择性粘贴 → 原位粘贴 | Paste in Place | — | — | — | — | — | — | — | — |
| edit-1040 | 选择性粘贴 → 贴入 | Paste Into | — | — | — | — | — | — | — | — |
| edit-5068 | 选择性粘贴 → 外部粘贴 | Paste Outside | — | — | — | — | — | — | — | — |
| edit-106 | 清除 | Clear | 灰 | 灰 | — | — | — | — | — | — |
| edit-5957 | 搜索 | Search | 可 | 可 | — | — | — | — | — | — |
| edit-3392 | 拼写检查... | Check Spelling | 灰 | 可 | — | — | — | — | — | — |
| edit-3393 | 查找和替换文本... | Find and Replace Text | 灰 | 可 | — | — | — | — | — | — |
| edit-1042 | 填充... | Fill | 灰 | 可 | — | — | — | — | — | — |
| edit-1043 | 描边... | Stroke | 灰 | 可 | — | — | — | — | — | — |
| edit-1510 | 内容识别填充... | Content-Aware Fill | 灰 | 灰 | — | — | — | — | — | — |
| edit-1750 | 生成式填充... | Generative Fill | 灰 | 灰 | — | — | — | — | — | — |
| edit-1771 | 生成图像... | Generate Image | 灰 | 灰 | — | — | — | — | — | — |
| edit-2220 | 内容识别缩放 | Content-Aware Scale | 灰 | 可 | — | — | — | — | — | — |
| edit-2221 | 操控变形 | Puppet Warp | 灰 | 可 | — | — | — | — | — | — |
| edit-17001 | 透视变形 | Perspective Warp | 灰 | 可 | — | — | — | — | — | — |
| edit-2207 | 自由变换 | Free Transform | 灰 | 可 | — | — | — | — | — | — |
| edit-2217 | 变换 → 再次 | Again | — | 灰 | — | — | — | — | — | — |
| edit-2201 | 变换 → 缩放 | Scale | — | 可 | — | — | — | — | — | — |
| edit-2205 | 变换 → 旋转 | Rotate | — | 可 | — | — | — | — | — | — |
| edit-2202 | 变换 → 斜切 | Skew | — | 可 | — | — | — | — | — | — |
| edit-2204 | 变换 → 扭曲 | Distort | — | 可 | — | — | — | — | — | — |
| edit-2203 | 变换 → 透视 | Perspective | — | 可 | — | — | — | — | — | — |
| edit-2219 | 变换 → 变形 | Warp | — | 可 | — | — | — | — | — | — |
| edit-2250 | 变换 → 水平拆分变形 | Split Warp Horizontally | — | 灰 | — | — | — | — | — | — |
| edit-2251 | 变换 → 垂直拆分变形 | Split Warp Vertically | — | 灰 | — | — | — | — | — | — |
| edit-2252 | 变换 → 交叉拆分变形 | Split Warp Crosswise | — | 灰 | — | — | — | — | — | — |
| edit-2253 | 变换 → 移去变形拆分 | Remove Warp Split | — | 灰 | — | — | — | — | — | — |
| edit-2255 | 变换 → 转换变形锚点 | Convert warp anchor point | — | 灰 | — | — | — | — | — | — |
| edit-2254 | 变换 → 切换参考线 | Toggle Guides | — | 灰 | — | — | — | — | — | — |
| edit-2208 | 变换 → 旋转 180 度(1) | Rotate 180° | — | 可 | — | — | — | — | — | — |
| edit-2209 | 变换 → 顺时针旋转 90 度(9) | Rotate 90° Clockwise | — | 可 | — | — | — | — | — | — |
| edit-2210 | 变换 → 逆时针旋转 90 度(0) | Rotate 90° Counter Clockwise | — | 可 | — | — | — | — | — | — |
| edit-2211 | 变换 → 水平翻转 | Flip Horizontal | — | 可 | — | — | — | — | — | — |
| edit-2212 | 变换 → 垂直翻转 | Flip Vertical | — | 可 | — | — | — | — | — | — |
| edit-25070 | 旋转对象 | Rotate object | 灰 | 灰 | — | — | — | — | — | — |
| edit-1237 | 自动对齐图层... | Auto-Align Layers | 灰 | 灰 | — | — | — | — | — | — |
| edit-1238 | 自动混合图层... | Auto-Blend Layers | 灰 | 灰 | — | — | — | — | — | — |
| edit-2260 | 天空替换... | Sky Replacement | 灰 | 可 | — | — | — | — | — | — |
| edit-1029 | 定义画笔预设... | Define Brush Preset | 灰 | 可 | — | — | — | — | — | — |
| edit-1038 | 定义图案... | Define Pattern | 灰 | 可 | — | — | — | — | — | — |
| edit-5624 | 定义自定形状... | Define Custom Shape | 灰 | 灰 | — | — | — | — | — | — |
| edit-2911 | 清理 → 还原 | Undo | — | — | — | — | — | — | — | — |
| edit-2912 | 清理 → 剪贴板 | Clipboard | — | 灰 | — | — | — | — | — | — |
| edit-2361 | 清理 → 历史记录 | Histories | — | 可 | — | — | — | — | — | — |
| edit-2915 | 清理 → 全部 | All | — | 可 | — | — | — | — | — | — |
| edit-2920 | 清理 → 视频高速缓存 | Video Cache | — | 可 | — | — | — | — | — | — |
| edit-1215 | Adobe PDF 预设... | Adobe PDF Presets | 可 | 可 | — | — | — | — | — | — |
| edit-1214 | 预设 → 预设管理器... | Preset Manager | — | 可 | — | — | — | — | — | — |
| edit-1211 | 预设 → 迁移预设 | Migrate Presets | — | 可 | — | — | — | — | — | — |
| edit-1613 | 远程连接... | Remote Connections | 可 | 可 | — | — | — | — | — | — |
| edit-2344 | 颜色设置... | Color Settings | 可 | 可 | — | — | — | — | — | — |
| edit-2345 | OpenColorIO 设置... | OpenColorIO Settings | 可 | 可 | — | — | — | — | — | — |
| edit-1212 | 指定配置文件... | Assign Profile | 灰 | 可 | — | — | — | — | — | — |
| edit-1213 | 转换为配置文件... | Convert to Profile | 灰 | 可 | — | — | — | — | — | — |
| edit-3820 | 转换为 OpenColorIO... | Convert to OpenColorIO | — | — | — | — | — | — | — | — |
| edit-5980 | 键盘快捷键... | Keyboard Shortcuts | 可 | 可 | — | — | — | — | — | — |
| edit-5982 | 菜单... | Menus | 可 | 可 | — | — | — | — | — | — |
| edit-5983 | 工具栏... | Toolbar | 可 | 可 | — | — | — | — | — | — |
| edit-2311 | 首选项 → 常规... | General | — | 可 | — | — | — | — | — | — |
| edit-2323 | 首选项 → 界面... | Interface | — | 可 | — | — | — | — | — | — |
| edit-2331 | 首选项 → 工作区... | Workspace | — | 可 | — | — | — | — | — | — |
| edit-2337 | 首选项 → 通知... | Notifications | — | 可 | — | — | — | — | — | — |
| edit-2330 | 首选项 → 工具... | Tools | — | 可 | — | — | — | — | — | — |
| edit-2329 | 首选项 → 历史记录... | History | — | 可 | — | — | — | — | — | — |
| edit-2317 | 首选项 → 文件处理... | File Handling | — | 可 | — | — | — | — | — | — |
| edit-2332 | 首选项 → 导出... | Export | — | 可 | — | — | — | — | — | — |
| edit-2304 | 首选项 → 性能... | Performance | — | 可 | — | — | — | — | — | — |
| edit-2335 | 首选项 → 图像处理... | Image Processing | — | 可 | — | — | — | — | — | — |
| edit-2328 | 首选项 → 暂存盘... | Scratch Disks | — | 可 | — | — | — | — | — | — |
| edit-2312 | 首选项 → 光标... | Cursors | — | 可 | — | — | — | — | — | — |
| edit-2313 | 首选项 → 透明度与色域... | Transparency  Gamut | — | 可 | — | — | — | — | — | — |
| edit-2314 | 首选项 → 单位与标尺... | Units  Rulers | — | 可 | — | — | — | — | — | — |
| edit-2315 | 首选项 → 参考线、网格和切片... | Guides, Grid  Slices | — | 可 | — | — | — | — | — | — |
| edit-2316 | 首选项 → 增效工具... | Plugins | — | 可 | — | — | — | — | — | — |
| edit-2322 | 首选项 → 文字... | Type | — | 可 | — | — | — | — | — | — |
| edit-2333 | 首选项 → 增强型控件... | Enhanced Controls | — | 灰 | — | — | — | — | — | — |
| edit-2327 | 首选项 → 技术预览... | Technology Previews | — | 可 | — | — | — | — | — | — |
| edit-2324 | 首选项 → Camera Raw... | Camera Raw | — | 可 | — | — | — | — | — | — |

## 图像 · Image

位置、尺寸和复现步骤见 [图像](interaction/menu-image.md)。

| ID | 菜单项 | 英文 | 无文档 | 像素层 | 矩形选区 | 三像素层 | 点文字 | 智能对象 | 双形状层 | 智能滤镜 |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| image-group-1165 | 子菜单 · 模式 | Mode | 灰 | 可 | — | — | — | — | — | — |
| image-group-1800 | 子菜单 · 调整 | Adjustments | 灰 | 可 | — | — | — | — | — | — |
| image-group-2990 | 子菜单 · 图像旋转 | Image Rotation | 灰 | 可 | — | — | — | — | — | — |
| image-group-7801 | 子菜单 · 变量 | Variables | 灰 | 可 | — | — | — | — | — | — |
| image-group-2821 | 子菜单 · 分析 | Analysis | 可 | 可 | — | — | — | — | — | — |
| image-group-2840 | 子菜单 · 设置测量比例 | Set Measurement Scale | — | 可 | — | — | — | — | — | — |
| image-group-2850 | 子菜单 · 选择数据点 | Select Data Points | — | 可 | — | — | — | — | — | — |
| image-1006 | 模式 → 位图 | Bitmap | — | 灰 | — | — | — | — | — | — |
| image-1007 | 模式 → 灰度 | Grayscale | — | 可 | — | — | — | — | — | — |
| image-1008 | 模式 → 双色调 | Duotone | — | 灰 | — | — | — | — | — | — |
| image-1009 | 模式 → 索引颜色... | Indexed Color | — | 可 | — | — | — | — | — | — |
| image-1010 | 模式 → RGB 颜色 | RGB Color | — | 可✓ | — | — | — | — | — | — |
| image-1011 | 模式 → CMYK 颜色 | CMYK Color | — | 可 | — | — | — | — | — | — |
| image-1052 | 模式 → Lab 颜色 | Lab Color | — | 可 | — | — | — | — | — | — |
| image-1014 | 模式 → 多通道 | Multichannel | — | 可 | — | — | — | — | — | — |
| image-1161 | 模式 → 8 位/通道 | 8 Bits/Channel | — | 可✓ | — | — | — | — | — | — |
| image-1162 | 模式 → 16 位/通道 | 16 Bits/Channel | — | 可 | — | — | — | — | — | — |
| image-1206 | 模式 → 32 位/通道 | 32 Bits/Channel | — | 可 | — | — | — | — | — | — |
| image-1045 | 模式 → 颜色表... | Color Table | — | 灰 | — | — | — | — | — | — |
| image-1803 | 调整 → 亮度/对比度... | Brightness/Contrast | — | 可 | — | — | — | — | — | — |
| image-1801 | 调整 → 色阶... | Levels | — | 可 | — | — | — | — | — | — |
| image-1802 | 调整 → 曲线... | Curves | — | 可 | — | — | — | — | — | — |
| image-3067 | 调整 → 曝光度... | Exposure | — | 可 | — | — | — | — | — | — |
| image-1827 | 调整 → 自然饱和度... | Vibrance | — | 可 | — | — | — | — | — | — |
| image-1805 | 调整 → 色相/饱和度... | Hue/Saturation | — | 可 | — | — | — | — | — | — |
| image-1804 | 调整 → 色彩平衡... | Color Balance | — | 可 | — | — | — | — | — | — |
| image-1824 | 调整 → 黑白... | Black  White | — | 可 | — | — | — | — | — | — |
| image-3063 | 调整 → 照片滤镜... | Photo Filter | — | 可 | — | — | — | — | — | — |
| image-3056 | 调整 → 通道混合器... | Channel Mixer | — | 可 | — | — | — | — | — | — |
| image-3066 | 调整 → 颜色查找... | Color Lookup | — | 可 | — | — | — | — | — | — |
| image-3099 | 调整 → OpenColorIO 变换... | OpenColorIO Transform | — | — | — | — | — | — | — | — |
| image-1701 | 调整 → 反相 | Invert | — | 可 | — | — | — | — | — | — |
| image-1704 | 调整 → 色调分离... | Posterize | — | 可 | — | — | — | — | — | — |
| image-1703 | 调整 → 阈值... | Threshold | — | 可 | — | — | — | — | — | — |
| image-3062 | 调整 → 渐变映射... | Gradient Map | — | 可 | — | — | — | — | — | — |
| image-1807 | 调整 → 可选颜色... | Selective Color | — | 可 | — | — | — | — | — | — |
| image-3065 | 调整 → 阴影/高光... | Shadows/Highlights | — | 可 | — | — | — | — | — | — |
| image-d485 | 调整 → HDR 色调... | HDR Toning | — | 可 | — | — | — | — | — | — |
| image-1809 | 调整 → 去色 | Desaturate | — | 可 | — | — | — | — | — | — |
| image-1822 | 调整 → 匹配颜色... | Match Color | — | 可 | — | — | — | — | — | — |
| image-1806 | 调整 → 替换颜色... | Replace Color | — | 可 | — | — | — | — | — | — |
| image-1702 | 调整 → 色调均化 | Equalize | — | 可 | — | — | — | — | — | — |
| image-1808 | 自动色调 | Auto Tone | 灰 | 可 | — | — | — | — | — | — |
| image-1810 | 自动对比度 | Auto Contrast | 灰 | 可 | — | — | — | — | — | — |
| image-1817 | 自动颜色 | Auto Color | 灰 | 可 | — | — | — | — | — | — |
| image-1030 | 图像大小... | Image Size | 灰 | 可 | — | — | — | — | — | — |
| image-1776 | 生成式放大... | Generative Upscale | 灰 | 灰 | — | — | — | — | — | — |
| image-1031 | 画布大小... | Canvas Size | 灰 | 可 | — | — | — | — | — | — |
| image-2993 | 图像旋转 → 180 度(1) | 180° | — | 可 | — | — | — | — | — | — |
| image-2991 | 图像旋转 → 顺时针 90 度(9) | 90° Clockwise | — | 可 | — | — | — | — | — | — |
| image-2992 | 图像旋转 → 逆时针 90 度(0) | 90° Counter Clockwise | — | 可 | — | — | — | — | — | — |
| image-2994 | 图像旋转 → 任意角度... | Arbitrary | — | 可 | — | — | — | — | — | — |
| image-2996 | 图像旋转 → 水平翻转画布 | Flip Canvas Horizontal | — | 可 | — | — | — | — | — | — |
| image-2997 | 图像旋转 → 垂直翻转画布 | Flip Canvas Vertical | — | 可 | — | — | — | — | — | — |
| image-1044 | 裁剪 | Crop | 灰 | 灰 | — | — | — | — | — | — |
| image-1080 | 裁切... | Trim | 灰 | 可 | — | — | — | — | — | — |
| image-1081 | 显示全部 | Reveal All | 灰 | 可 | — | — | — | — | — | — |
| image-1134 | 复制... | Duplicate | 灰 | 可 | — | — | — | — | — | — |
| image-1153 | 应用图像... | Apply Image | 灰 | 可 | — | — | — | — | — | — |
| image-1900 | 计算... | Calculations | 灰 | 可 | — | — | — | — | — | — |
| image-7802 | 变量 → 定义... | Define | — | 可 | — | — | — | — | — | — |
| image-7803 | 变量 → 数据组... | Data Sets | — | 灰 | — | — | — | — | — | — |
| image-7800 | 应用数据组... | Apply Data Set | 灰 | 灰 | — | — | — | — | — | — |
| image-1093 | 陷印... | Trap | 灰 | 灰 | — | — | — | — | — | — |
| image-2841 | 分析 → 设置测量比例 → 默认值 | Default | — | 可✓ | — | — | — | — | — | — |
| image-2842 | 分析 → 设置测量比例 → 自定... | Custom | — | 可 | — | — | — | — | — | — |
| image-2851 | 分析 → 选择数据点 → 自定... | Custom | — | 可✓ | — | — | — | — | — | — |
| image-2860 | 分析 → 记录测量 | Record Measurements | — | 灰 | — | — | — | — | — | — |
| image-2820 | 分析 → 标尺工具 | Ruler Tool | — | 可 | — | — | — | — | — | — |
| image-7900 | 分析 → 计数工具 | Count Tool | — | 可 | — | — | — | — | — | — |
| image-2830 | 分析 → 置入比例标记... | Place Scale Marker | — | 可 | — | — | — | — | — | — |

## 图层 · Layer

位置、尺寸和复现步骤见 [图层](interaction/menu-layer.md)。

| ID | 菜单项 | 英文 | 无文档 | 像素层 | 矩形选区 | 三像素层 | 点文字 | 智能对象 | 双形状层 | 智能滤镜 |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| layer-group-2400 | 子菜单 · 新建 | New | 灰 | 可 | 可 | 可 | 可 | 可 | 可 | 可 |
| layer-group-2401 | 子菜单 · 删除 | Delete | 灰 | 可 | 可 | 可 | 可 | 可 | 可 | 可 |
| layer-group-1309 | 子菜单 · 图层样式 | Layer Style | 可 | 可 | 可 | 可 | 可 | 可 | 可 | 可 |
| layer-group-1397 | 子菜单 · 智能滤镜 | Smart Filter | 灰 | 灰 | 灰 | 灰 | 灰 | 灰 | 灰 | 可 |
| layer-group-2979 | 子菜单 · 新建填充图层 | New Fill Layer | 灰 | 可 | 可 | 可 | 可 | 可 | 可 | 可 |
| layer-group-2978 | 子菜单 · 新建调整图层 | New Adjustment Layer | 灰 | 可 | 可 | 可 | 可 | 可 | 可 | 可 |
| layer-group-1290 | 子菜单 · 图层蒙版 | Layer Mask | 灰 | 可 | 可 | 灰 | 可 | 可 | 灰 | 可 |
| layer-group-1291 | 子菜单 · 矢量蒙版 | Vector Mask | 灰 | 可 | 可 | 灰 | 可 | 可 | 灰 | 可 |
| layer-group-3560 | 子菜单 · 智能对象 | Smart Objects | 灰 | 可 | 可 | 可 | 可 | 可 | 可 | 可 |
| layer-group-6433 | 子菜单 · 堆栈模式 | Stack Mode | — | 灰 | — | — | — | 可 | — | — |
| layer-group-6350 | 子菜单 · 视频图层 | Video Layers | 灰 | 可 | 可 | 可 | 可 | 可 | 可 | 可 |
| layer-group-3540 | 子菜单 · 栅格化 | Rasterize | 灰 | 灰 | 灰 | 灰 | 可 | 可 | 可 | 可 |
| layer-group-2710 | 子菜单 · 排列 | Arrange | 灰 | 灰 | 灰 | 可 | 可 | 灰 | 可 | 灰 |
| layer-group-3408 | 子菜单 · 合并形状 | Combine Shapes | 灰 | 灰 | 灰 | 灰 | 灰 | 灰 | 可 | 灰 |
| layer-group-1230 | 子菜单 · 对齐 | Align | 灰 | 灰 | 可 | 可 | 灰 | 灰 | 可 | 灰 |
| layer-group-1240 | 子菜单 · 分布 | Distribute | 灰 | 灰 | 灰 | 可 | 灰 | 灰 | 灰 | 灰 |
| layer-group-2700 | 子菜单 · 修边 | Matting | 灰 | 可 | 灰 | 灰 | 灰 | 灰 | 灰 | 灰 |
| layer-1099 | 新建 → 图层... | Layer | — | 可 | — | — | — | — | — | — |
| layer-1942 | 新建 → 背景图层... | Layer from Background | — | 可 | — | — | — | — | — | — |
| layer-2976 | 新建 → 组... | Group | — | 可 | — | — | — | — | — | — |
| layer-2956 | 新建 → 从图层建立组... | Group from Layers | — | 可 | — | — | — | — | — | — |
| layer-9220 | 新建 → 画板... | Artboard | — | 可 | — | — | — | — | — | — |
| layer-9221 | 新建 → 来自图层组的画板 | Artboard from Group | — | 灰 | — | — | — | — | — | — |
| layer-9222 | 新建 → 来自图层的画板... | Artboard from Layers | — | 可 | — | — | — | — | — | — |
| layer-9252 | 新建 → 来自图层的画框... | Frame from Layers | — | 可 | — | — | — | — | — | — |
| layer-9255 | 新建 → 转换为图框 | Convert to Frame | — | 灰 | — | — | — | — | — | — |
| layer-2970 | 新建 → 通过拷贝的图层 | Layer Via Copy | — | 可 | — | — | — | — | — | — |
| layer-2971 | 新建 → 通过剪切的图层 | Layer Via Cut | — | 灰 | — | — | — | — | — | — |
| layer-3439 | 复制 CSS | Copy CSS | 灰 | 可 | 可 | 灰 | 可 | 灰 | 灰 | 灰 |
| layer-3438 | 复制 SVG | Copy SVG | 灰 | 可 | 可 | 灰 | 可 | 灰 | 灰 | 灰 |
| layer-1135 | 复制图层... | Duplicate Layer | 灰 | 可 | 可 | 可 | 可 | 可 | 可 | 可 |
| layer-1100 | 删除 → 图层 | Layer | — | 可 | — | — | — | — | — | — |
| layer-2951 | 删除 → 隐藏图层 | Hidden Layers | — | 灰 | — | — | — | — | — | — |
| layer-3446 | 快速导出为 PNG | Quick Export As PNG | 灰 | 可 | 可 | 可 | 可 | 可 | 可 | 可 |
| layer-3447 | 导出为... | Export As | 灰 | 可 | 可 | 可 | 可 | 可 | 可 | 可 |
| layer-2983 | 重命名图层... | Rename Layer | 灰 | 可 | 可 | 可 | 可 | 可 | 可 | 可 |
| layer-1331 | 图层样式 → 混合选项... | Blending Options | — | 可 | — | — | — | — | — | — |
| layer-1305 | 图层样式 → 斜面和浮雕... | Bevel  Emboss | — | 可 | — | — | — | — | — | — |
| layer-1313 | 图层样式 → 描边... | Stroke | — | 可 | — | — | — | — | — | — |
| layer-1302 | 图层样式 → 内阴影... | Inner Shadow | — | 可 | — | — | — | — | — | — |
| layer-1304 | 图层样式 → 内发光... | Inner Glow | — | 可 | — | — | — | — | — | — |
| layer-1312 | 图层样式 → 光泽... | Satin | — | 可 | — | — | — | — | — | — |
| layer-1335 | 图层样式 → 颜色叠加... | Color Overlay | — | 可 | — | — | — | — | — | — |
| layer-1336 | 图层样式 → 渐变叠加... | Gradient Overlay | — | 可 | — | — | — | — | — | — |
| layer-1337 | 图层样式 → 图案叠加... | Pattern Overlay | — | 可 | — | — | — | — | — | — |
| layer-1303 | 图层样式 → 外发光... | Outer Glow | — | 可 | — | — | — | — | — | — |
| layer-1301 | 图层样式 → 投影... | Drop Shadow | — | 可 | — | — | — | — | — | — |
| layer-1314 | 图层样式 → 拷贝图层样式 | Copy Layer Style | — | 灰 | — | — | — | — | — | — |
| layer-1315 | 图层样式 → 粘贴图层样式 | Paste Layer Style | — | 灰 | — | — | — | — | — | — |
| layer-1348 | 图层样式 → 清除禁用的图层样式 | Clear Disabled Layer Styles | — | — | — | — | — | — | — | — |
| layer-1339 | 图层样式 → 清除图层样式 | Clear Layer Style | — | 灰 | — | — | — | — | — | — |
| layer-1307 | 图层样式 → 全局光... | Global Light | — | 可 | — | — | — | — | — | — |
| layer-1308 | 图层样式 → 创建图层 | Create Layers | — | 灰 | — | — | — | — | — | — |
| layer-1306 | 图层样式 → 隐藏所有效果 | Hide All Effects | — | 可 | — | — | — | — | — | — |
| layer-1327 | 图层样式 → 缩放效果... | Scale Effects | — | 灰 | — | — | — | — | — | — |
| layer-2769 | 智能滤镜 → 停用智能滤镜 | Disable Smart Filters | — | — | — | — | — | — | — | 可 |
| layer-5226 | 智能滤镜 → 删除滤镜蒙版 | Delete Filter Mask | — | — | — | — | — | — | — | 可 |
| layer-3076 | 智能滤镜 → 停用滤镜蒙版 | Disable Filter Mask | — | — | — | — | — | — | — | 可 |
| layer-2770 | 智能滤镜 → 清除智能滤镜 | Clear Smart Filters | — | — | — | — | — | — | — | 可 |
| layer-6300 | 新建填充图层 → 纯色... | Solid Color | — | 可 | — | — | — | — | — | — |
| layer-6301 | 新建填充图层 → 渐变... | Gradient | — | 可 | — | — | — | — | — | — |
| layer-6302 | 新建填充图层 → 图案... | Pattern | — | 可 | — | — | — | — | — | — |
| layer-3085 | 新建调整图层 → 颜色和自然饱和度… | Color and vibrance | — | 可 | — | — | — | — | — | — |
| layer-6651 | 新建调整图层 → 清晰度和去除薄雾… | Clarity and dehaze | — | 可 | — | — | — | — | — | — |
| layer-6652 | 新建调整图层 → 颗粒… | Grain | — | 可 | — | — | — | — | — | — |
| layer-6306 | 新建调整图层 → 亮度/对比度... | Brightness/Contrast | — | 可 | — | — | — | — | — | — |
| layer-6303 | 新建调整图层 → 色阶... | Levels | — | 可 | — | — | — | — | — | — |
| layer-6304 | 新建调整图层 → 曲线... | Curves | — | 可 | — | — | — | — | — | — |
| layer-3083 | 新建调整图层 → 曝光度... | Exposure | — | 可 | — | — | — | — | — | — |
| layer-6308 | 新建调整图层 → 色相/饱和度... | Hue/Saturation | — | 可 | — | — | — | — | — | — |
| layer-6305 | 新建调整图层 → 色彩平衡... | Color Balance | — | 可 | — | — | — | — | — | — |
| layer-6348 | 新建调整图层 → 黑白... | Black  White | — | 可 | — | — | — | — | — | — |
| layer-6312 | 新建调整图层 → 照片滤镜... | Photo Filter | — | 可 | — | — | — | — | — | — |
| layer-6310 | 新建调整图层 → 通道混合器... | Channel Mixer | — | 可 | — | — | — | — | — | — |
| layer-6337 | 新建调整图层 → 颜色查找... | Color Lookup | — | 可 | — | — | — | — | — | — |
| layer-6309 | 新建调整图层 → 可选颜色... | Selective Color | — | 可 | — | — | — | — | — | — |
| layer-6650 | 新建调整图层 → OpenColorIO 变换... | OpenColorIO Transform | — | — | — | — | — | — | — | — |
| layer-6313 | 新建调整图层 → 反相... | Invert | — | 可 | — | — | — | — | — | — |
| layer-6315 | 新建调整图层 → 色调分离... | Posterize | — | 可 | — | — | — | — | — | — |
| layer-6314 | 新建调整图层 → 阈值... | Threshold | — | 可 | — | — | — | — | — | — |
| layer-6311 | 新建调整图层 → 渐变映射... | Gradient Map | — | 可 | — | — | — | — | — | — |
| layer-11600 | 协调 | Harmonize | 灰 | 灰 | 灰 | 灰 | 灰 | 灰 | 灰 | 灰 |
| layer-1103 | 图层内容选项... | Layer Content Options | 灰 | 灰 | 灰 | 灰 | 灰 | 灰 | 灰 | 灰 |
| layer-1157 | 图层蒙版 → 显示全部 | Reveal All | — | 可 | — | — | — | — | — | — |
| layer-1156 | 图层蒙版 → 隐藏全部 | Hide All | — | 可 | — | — | — | — | — | — |
| layer-1158 | 图层蒙版 → 显示选区 | Reveal Selection | — | 灰 | — | — | — | — | — | — |
| layer-1168 | 图层蒙版 → 隐藏选区 | Hide Selection | — | 灰 | — | — | — | — | — | — |
| layer-1292 | 图层蒙版 → 从透明区域 | From Transparency | — | 可 | — | — | — | — | — | — |
| layer-5059 | 图层蒙版 → 删除 | Delete | — | 灰 | — | — | — | — | — | — |
| layer-5095 | 图层蒙版 → 应用 | Apply | — | 灰 | — | — | — | — | — | — |
| layer-1159 | 图层蒙版 → 启用 | Enable | — | 灰 | — | — | — | — | — | — |
| layer-5085 | 图层蒙版 → 链接 | Link | — | 灰 | — | — | — | — | — | — |
| layer-1954 | 矢量蒙版 → 显示全部 | Reveal All | — | 可 | — | — | — | — | — | — |
| layer-1953 | 矢量蒙版 → 隐藏全部 | Hide All | — | 可 | — | — | — | — | — | — |
| layer-1955 | 矢量蒙版 → 当前路径 | Current Path | — | 灰 | — | — | — | — | — | — |
| layer-1956 | 矢量蒙版 → 删除 | Delete | — | 灰 | — | — | — | — | — | — |
| layer-1959 | 矢量蒙版 → 启用 | Enable | — | 灰 | — | — | — | — | — | — |
| layer-2109 | 矢量蒙版 → 链接 | Link | — | 灰 | — | — | — | — | — | — |
| layer-2972 | 创建剪贴蒙版 | Create Clipping Mask | 灰 | 可 | 可 | 可 | 可 | 可 | 可 | 可 |
| layer-22100 | 遮住所有对象 | Mask All Objects | 灰 | 可 | 可 | 灰 | 可 | 可 | 灰 | 可 |
| layer-2980 | 智能对象 → 转换为智能对象 | Convert to Smart Object | — | 可 | — | — | — | 可 | — | — |
| layer-2981 | 智能对象 → 通过拷贝新建智能对象 | New Smart Object via Copy | — | 灰 | — | — | — | 可 | — | — |
| layer-3091 | 智能对象 → 在资源管理器中显示 | Reveal in Explorer | — | 灰 | — | — | — | 灰 | — | — |
| layer-6342 | 智能对象 → 更新修改的内容 | Update Modified Content | — | 灰 | — | — | — | 灰 | — | — |
| layer-6343 | 智能对象 → 更新所有修改的内容 | Update All Modified Content | — | 可 | — | — | — | 可 | — | — |
| layer-6332 | 智能对象 → 编辑内容 | Edit Contents | — | 灰 | — | — | — | 可 | — | — |
| layer-6347 | 智能对象 → 复位变换 | Reset Transform | — | 灰 | — | — | — | 可 | — | — |
| layer-6340 | 智能对象 → 重新链接到文件... | Relink to File | — | 灰 | — | — | — | 可 | — | — |
| layer-6341 | 智能对象 → 重新链接到库图形... | Relink to Library Graphic | — | 灰 | — | — | — | 可 | — | — |
| layer-6333 | 智能对象 → 替换内容... | Replace Contents | — | 灰 | — | — | — | 可 | — | — |
| layer-6334 | 智能对象 → 导出内容... | Export Contents | — | 灰 | — | — | — | 可 | — | — |
| layer-6345 | 智能对象 → 嵌入链接的智能对象 | Embed Linked | — | 灰 | — | — | — | 灰 | — | — |
| layer-6346 | 智能对象 → 嵌入所有链接的智能对象 | Embed All Linked | — | 可 | — | — | — | 可 | — | — |
| layer-6339 | 智能对象 → 转换为链接对象... | Convert to Linked | — | 可 | — | — | — | 可 | — | — |
| layer-21000 | 智能对象 → 转换为图层 | Convert to Layers | — | 灰 | — | — | — | 可 | — | — |
| layer-6432 | 智能对象 → 堆栈模式 → 无 | None | — | — | — | — | — | 灰 | — | — |
| layer-d468 | 智能对象 → 堆栈模式 → 标准偏差 | Standard Deviation | — | — | — | — | — | 可 | — | — |
| layer-d469 | 智能对象 → 堆栈模式 → 范围 | Range | — | — | — | — | — | 可 | — | — |
| layer-d470 | 智能对象 → 堆栈模式 → 方差 | Variance | — | — | — | — | — | 可 | — | — |
| layer-d471 | 智能对象 → 堆栈模式 → 峰度 | Kurtosis | — | — | — | — | — | 可 | — | — |
| layer-d472 | 智能对象 → 堆栈模式 → 偏度 | Skewness | — | — | — | — | — | 可 | — | — |
| layer-d473 | 智能对象 → 堆栈模式 → 平均值 | Mean | — | — | — | — | — | 可 | — | — |
| layer-d474 | 智能对象 → 堆栈模式 → 熵 | Entropy | — | — | — | — | — | 可 | — | — |
| layer-d475 | 智能对象 → 堆栈模式 → 中间值 | Median | — | — | — | — | — | 可 | — | — |
| layer-d476 | 智能对象 → 堆栈模式 → 总和 | Summation | — | — | — | — | — | 可 | — | — |
| layer-d477 | 智能对象 → 堆栈模式 → 最大值 | Maximum | — | — | — | — | — | 可 | — | — |
| layer-d478 | 智能对象 → 堆栈模式 → 最小值 | Minimum | — | — | — | — | — | 可 | — | — |
| layer-3549-smart-objects | 智能对象 → 栅格化 | Rasterize | — | 灰 | — | — | — | 可 | — | — |
| layer-6351 | 视频图层 → 从文件新建视频图层... | New Video Layer from File | — | 可 | — | — | — | — | — | — |
| layer-6352 | 视频图层 → 新建空白视频图层 | New Blank Video Layer | — | 可 | — | — | — | — | — | — |
| layer-6353 | 视频图层 → 插入空白帧 | Insert Blank Frame | — | 灰 | — | — | — | — | — | — |
| layer-6354 | 视频图层 → 复制帧 | Duplicate Frame | — | 灰 | — | — | — | — | — | — |
| layer-6355 | 视频图层 → 删除帧 | Delete Frame | — | 灰 | — | — | — | — | — | — |
| layer-6357 | 视频图层 → 替换素材... | Replace Footage | — | 灰 | — | — | — | — | — | — |
| layer-6356 | 视频图层 → 解释素材... | Interpret Footage | — | 灰 | — | — | — | — | — | — |
| layer-6358 | 视频图层 → 显示已改变的视频 | Show Altered Video | — | 灰 | — | — | — | — | — | — |
| layer-6360 | 视频图层 → 恢复帧 | Restore Frame | — | 灰 | — | — | — | — | — | — |
| layer-6361 | 视频图层 → 恢复所有帧 | Restore All Frames | — | 灰 | — | — | — | — | — | — |
| layer-6363 | 视频图层 → 重新载入帧 | Reload Frame | — | 灰 | — | — | — | — | — | — |
| layer-3555 | 视频图层 → 栅格化 | Rasterize | — | 灰 | — | — | — | — | — | — |
| layer-3542 | 栅格化 → 文字 | Type | — | — | — | — | 可 | — | — | — |
| layer-3541 | 栅格化 → 形状 | Shape | — | — | — | — | 灰 | — | — | — |
| layer-3544 | 栅格化 → 填充内容 | Fill Content | — | — | — | — | 灰 | — | — | — |
| layer-1957 | 栅格化 → 矢量蒙版 | Vector Mask | — | — | — | — | 灰 | — | — | — |
| layer-3549-rasterize | 栅格化 → 智能对象 | Smart Object | — | — | — | — | 灰 | — | — | — |
| layer-3561 | 栅格化 → 生成式 | Generative | — | — | — | — | 灰 | — | — | — |
| layer-3551 | 栅格化 → 视频 | Video | — | — | — | — | 灰 | — | — | — |
| layer-3553 | 栅格化 → 3D(3) | 3D | — | — | — | — | 灰 | — | — | — |
| layer-3557 | 栅格化 → 图层样式 | Layer Style | — | — | — | — | 灰 | — | — | — |
| layer-3547 | 栅格化 → 图层 | Layer | — | — | — | — | 可 | — | — | — |
| layer-3545 | 栅格化 → 所有图层 | All Layers | — | — | — | — | 可 | — | — | — |
| layer-5217 | 新建基于图层的切片 | New Layer Based Slice | 灰 | 可 | 可 | 可 | 可 | 可 | 可 | 可 |
| layer-2958 | 图层编组 | Group Layers | 灰 | 可 | 可 | 可 | 可 | 可 | 可 | 可 |
| layer-2959 | 取消图层编组 | Ungroup Layers | 灰 | 灰 | 灰 | 灰 | 灰 | 灰 | 灰 | 灰 |
| layer-1114 | 隐藏图层 | Hide Layers | 灰 | 可 | 可 | 可 | 可 | 可 | 可 | 可 |
| layer-2711 | 排列 → 置为顶层 | Bring to Front | — | — | — | 可 | — | — | — | — |
| layer-2712 | 排列 → 前移一层 | Bring Forward | — | — | — | 灰 | — | — | — | — |
| layer-2713 | 排列 → 后移一层 | Send Backward | — | — | — | 可 | — | — | — | — |
| layer-2714 | 排列 → 置为底层 | Send to Back | — | — | — | 灰 | — | — | — | — |
| layer-2715 | 排列 → 反向 | Reverse | — | — | — | 可 | — | — | — | — |
| layer-3409 | 合并形状 → 统一形状 | Unite Shapes | — | — | — | — | — | — | 可 | — |
| layer-3410 | 合并形状 → 减去顶层形状 | Subtract Front Shape | — | — | — | — | — | — | 可 | — |
| layer-3411 | 合并形状 → 统一重叠处形状 | Unite Shapes at Overlap | — | — | — | — | — | — | 可 | — |
| layer-3412 | 合并形状 → 减去重叠处形状 | Subtract Shapes at Overlap | — | — | — | — | — | — | 可 | — |
| layer-1231-align | 对齐 → 顶边 | Top Edges | — | — | — | 可 | — | — | — | — |
| layer-1233-align | 对齐 → 垂直居中 | Vertical Centers | — | — | — | 可 | — | — | — | — |
| layer-1232-align | 对齐 → 底边 | Bottom Edges | — | — | — | 可 | — | — | — | — |
| layer-1234-align | 对齐 → 左边 | Left Edges | — | — | — | 可 | — | — | — | — |
| layer-1236-align | 对齐 → 水平居中 | Horizontal Centers | — | — | — | 可 | — | — | — | — |
| layer-1235-align | 对齐 → 右边 | Right Edges | — | — | — | 可 | — | — | — | — |
| layer-1241 | 分布 → 顶边 | Top Edges | — | — | — | 可 | — | — | — | — |
| layer-1243 | 分布 → 垂直居中 | Vertical Centers | — | — | — | 可 | — | — | — | — |
| layer-1242 | 分布 → 底边 | Bottom Edges | — | — | — | 可 | — | — | — | — |
| layer-1245 | 分布 → 左边 | Left Edges | — | — | — | 可 | — | — | — | — |
| layer-1247 | 分布 → 水平居中 | Horizontal Centers | — | — | — | 可 | — | — | — | — |
| layer-1246 | 分布 → 右边 | Right Edges | — | — | — | 可 | — | — | — | — |
| layer-1249 | 分布 → 水平 | Horizontally | — | — | — | 可 | — | — | — | — |
| layer-1239 | 分布 → 垂直 | Vertically | — | — | — | 可 | — | — | — | — |
| layer-2957 | 锁定图层... | Lock Layers | 灰 | 可 | 可 | 可 | 可 | 可 | 可 | 可 |
| layer-2961 | 链接图层 | Link Layers | 灰 | 灰 | 灰 | 可 | 灰 | 灰 | 可 | 灰 |
| layer-2960 | 选择链接图层 | Select Linked Layers | 灰 | 灰 | 灰 | 灰 | 灰 | 灰 | 灰 | 灰 |
| layer-1166 | 合并图层 | Merge Layers | 灰 | 可 | 可 | 可 | 可 | 可 | 可 | 可 |
| layer-1139 | 合并可见图层 | Merge Visible | 灰 | 可 | 可 | 可 | 可 | 可 | 可 | 可 |
| layer-1141 | 拼合图像 | Flatten Image | 灰 | 可 | 可 | 可 | 可 | 可 | 可 | 可 |
| layer-1295 | 修边 → 颜色净化... | Color Decontaminate | — | 灰 | — | — | — | — | — | — |
| layer-1037 | 修边 → 去边... | Defringe | — | 可 | — | — | — | — | — | — |
| layer-2701 | 修边 → 移去黑色杂边 | Remove Black Matte | — | 可 | — | — | — | — | — | — |
| layer-2703 | 修边 → 移去白色杂边 | Remove White Matte | — | 可 | — | — | — | — | — | — |
| layer-1231-align-layers-to-selection | 将图层与选区对齐 → 顶边 | Top Edges | — | — | 可 | — | — | — | — | — |
| layer-1233-align-layers-to-selection | 将图层与选区对齐 → 垂直居中 | Vertical Centers | — | — | 可 | — | — | — | — | — |
| layer-1232-align-layers-to-selection | 将图层与选区对齐 → 底边 | Bottom Edges | — | — | 可 | — | — | — | — | — |
| layer-1234-align-layers-to-selection | 将图层与选区对齐 → 左边 | Left Edges | — | — | 可 | — | — | — | — | — |
| layer-1236-align-layers-to-selection | 将图层与选区对齐 → 水平居中 | Horizontal Centers | — | — | 可 | — | — | — | — | — |
| layer-1235-align-layers-to-selection | 将图层与选区对齐 → 右边 | Right Edges | — | — | 可 | — | — | — | — | — |

## 文字 · Type

位置、尺寸和复现步骤见 [文字](interaction/menu-type.md)。

| ID | 菜单项 | 英文 | 无文档 | 像素层 | 矩形选区 | 三像素层 | 点文字 | 智能对象 | 双形状层 | 智能滤镜 |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| type-group-9116 | 子菜单 · 面板 | Panels | 可 | 可 | — | — | 可 | — | — | — |
| type-group-9081 | 子菜单 · 消除锯齿 | Anti-Alias | 灰 | 灰 | — | — | 可 | — | — | — |
| type-group-9117 | 子菜单 · 文本排列方向 | Orientation | 灰 | 灰 | — | — | 可 | — | — | — |
| type-group-9070 | 子菜单 · OpenType | OpenType | 灰 | 灰 | — | — | 可 | — | — | — |
| type-group-22117 | 子菜单 · 转换为动态文本 | Convert to Dynamic Text | 灰 | 灰 | — | — | 可 | — | — | — |
| type-group-9115 | 子菜单 · 字体预览大小 | Font Preview Size | 可 | 可 | — | — | 可 | — | — | — |
| type-group-9118 | 子菜单 · 语言选项 | Language Options | 可 | 可 | — | — | 可 | — | — | — |
| type-1522 | 来自 Adobe Fonts 的更多字体... | More from Adobe Fonts | 灰 | 灰 | — | — | 灰 | — | — | — |
| type-3300 | 面板 → 字符面板 | Character Panel | — | 可 | — | — | — | — | — | — |
| type-3350 | 面板 → 段落面板 | Paragraph Panel | — | 可 | — | — | — | — | — | — |
| type-9068 | 面板 → 字形面板 | Glyphs Panel | — | 可 | — | — | — | — | — | — |
| type-9066 | 面板 → 字符样式面板 | Character Styles Panel | — | 可 | — | — | — | — | — | — |
| type-9067 | 面板 → 段落样式面板 | Paragraph Styles Panel | — | 可 | — | — | — | — | — | — |
| type-3370 | 消除锯齿 → 无 | None | — | — | — | — | 可 | — | — | — |
| type-3374 | 消除锯齿 → 锐利 | Sharp | — | — | — | — | 可 | — | — | — |
| type-3371 | 消除锯齿 → 犀利 | Crisp | — | — | — | — | 可✓ | — | — | — |
| type-3372 | 消除锯齿 → 浑厚 | Strong | — | — | — | — | 可 | — | — | — |
| type-3373 | 消除锯齿 → 平滑 | Smooth | — | — | — | — | 可 | — | — | — |
| type-3375 | 消除锯齿 → Windows LCD | Windows LCD | — | — | — | — | 可 | — | — | — |
| type-3376 | 消除锯齿 → Windows | Windows | — | — | — | — | 可 | — | — | — |
| type-1223 | 文本排列方向 → 横排 | Horizontal | — | — | — | — | 可✓ | — | — | — |
| type-1224 | 文本排列方向 → 竖排 | Vertical | — | — | — | — | 可 | — | — | — |
| type-3309 | OpenType → 标准连字 | Standard Ligatures | — | — | — | — | 灰✓ | — | — | — |
| type-3338 | OpenType → 上下文替代字 | Contextual Alternates | — | — | — | — | 灰 | — | — | — |
| type-3339 | OpenType → 自由连字 | Discretionary Ligatures | — | — | — | — | 可 | — | — | — |
| type-3334 | OpenType → 花饰字 | Swash | — | — | — | — | 灰 | — | — | — |
| type-3310 | OpenType → 旧样式 | Oldstyle | — | — | — | — | 灰 | — | — | — |
| type-3340 | OpenType → 文体替代字 | Stylistic Alternates | — | — | — | — | 灰 | — | — | — |
| type-3341 | OpenType → 标题替代字 | Titling Alternates | — | — | — | — | 灰 | — | — | — |
| type-3342 | OpenType → 装饰字 | Ornaments | — | — | — | — | 灰 | — | — | — |
| type-3343 | OpenType → 序数字 | Ordinals | — | — | — | — | 灰 | — | — | — |
| type-3344 | OpenType → 分数字 | Fractions | — | — | — | — | 灰 | — | — | — |
| type-9086 | OpenType → 对齐替代字 | Justification Alternates | — | — | — | — | 灰 | — | — | — |
| type-3345 | OpenType → 日语 78 | Japanese 78 | — | — | — | — | 灰 | — | — | — |
| type-3346 | OpenType → 日语专家 | Japanese Expert | — | — | — | — | 灰 | — | — | — |
| type-3347 | OpenType → 传统日语 | Japanese Traditional | — | — | — | — | 可 | — | — | — |
| type-3327 | OpenType → 等比公制字 | Proportional Metrics | — | — | — | — | 灰✓ | — | — | — |
| type-3348 | OpenType → 假名 | Kana | — | — | — | — | 灰 | — | — | — |
| type-3349 | OpenType → 罗马斜体字 | Roman Italics | — | — | — | — | 灰 | — | — | — |
| type-1228 | 创建工作路径 | Create Work Path | 灰 | 灰 | — | — | 可 | — | — | — |
| type-1229 | 转换为形状 | Convert to Shape | 灰 | 灰 | — | — | 可 | — | — | — |
| type-3542 | 栅格化文字图层 | Rasterize Type Layer | 灰 | 灰 | — | — | 可 | — | — | — |
| type-3382 | 转换文本形状类型 | Convert Text Shape Type | 灰 | 灰 | — | — | 可 | — | — | — |
| type-22102 | 转换为动态文本 → 块 | Block | — | — | — | — | 可 | — | — | — |
| type-22112 | 转换为动态文本 → 圆形 | Circle | — | — | — | — | — | — | — | — |
| type-22113 | 转换为动态文本 → 拱形 | Arch | — | — | — | — | — | — | — | — |
| type-22114 | 转换为动态文本 → 领结 | Bow | — | — | — | — | — | — | — | — |
| type-2218 | 文字变形... | Warp Text | 灰 | 灰 | — | — | 可 | — | — | — |
| type-9123 | 匹配字体... | Match Font | 灰 | 可 | — | — | 可 | — | — | — |
| type-9109 | 字体预览大小 → 无 | None | — | 可 | — | — | — | — | — | — |
| type-9110 | 字体预览大小 → 小 | Small | — | 可 | — | — | — | — | — | — |
| type-9111 | 字体预览大小 → 中 | Medium | — | 可 | — | — | — | — | — | — |
| type-9112 | 字体预览大小 → 大 | Large | — | 可✓ | — | — | — | — | — | — |
| type-9113 | 字体预览大小 → 特大 | Extra Large | — | 可 | — | — | — | — | — | — |
| type-9114 | 字体预览大小 → 超大 | Huge | — | 可 | — | — | — | — | — | — |
| type-9100 | 语言选项 → 默认功能 | Default Features | — | 可 | — | — | — | — | — | — |
| type-9101 | 语言选项 → 东亚语言功能 | East Asian Features | — | 可✓ | — | — | — | — | — | — |
| type-9102 | 语言选项 → 中东语言功能 | Middle Eastern Features | — | 可 | — | — | — | — | — | — |
| type-9130 | 语言选项 → 标准垂直罗马对齐方式 | Standard Vertical Roman Alignment | — | 灰 | — | — | — | — | — | — |
| type-9131 | 语言选项 → 直排内横排 | Tate-chu-yoko | — | 灰 | — | — | — | — | — | — |
| type-9132 | 语言选项 → 顶到顶行距 | Top-to-Top Leading | — | 灰✓ | — | — | — | — | — | — |
| type-9133 | 语言选项 → 底到底行距 | Bottom-to-Bottom Leading | — | 灰 | — | — | — | — | — | — |
| type-3451 | 语言选项 → 阿拉伯语数字 (从左到右) - 123% | LTR Arabic Digits - 123% | — | 灰✓ | — | — | — | — | — | — |
| type-3459 | 语言选项 → 阿拉伯语数字 (从右到左) - %123 | RTL Arabic Digits - %123 | — | 灰 | — | — | — | — | — | — |
| type-3453 | 语言选项 → 印地语数字 | Hindi Digits | — | 灰 | — | — | — | — | — | — |
| type-3452 | 语言选项 → 波斯语数字 | Farsi Digits | — | 灰 | — | — | — | — | — | — |
| type-9137 | 语言选项 → Kashidas | Kashidas | — | 灰 | — | — | — | — | — | — |
| type-9138 | 语言选项 → 默认方向 | Default Direction | — | 灰 | — | — | — | — | — | — |
| type-9139 | 语言选项 → 自左向右字符方向 | Left-to-Right Character Direction | — | 灰 | — | — | — | — | — | — |
| type-9140 | 语言选项 → 自右向左字符方向 | Right-to-Left Character Direction | — | 灰 | — | — | — | — | — | — |
| type-3390 | 更新所有文字图层 | Update All Text Layers | 灰 | 可 | — | — | 可 | — | — | — |
| type-9087 | 管理缺失字体 | Manage Missing Fonts | 灰 | 可 | — | — | 可 | — | — | — |
| type-9119 | 粘贴 Lorem Ipsum | Paste Lorem Ipsum | 灰 | 灰 | — | — | 灰 | — | — | — |
| type-9121 | 载入默认文字样式 | Load Default Type Styles | 灰 | 可 | — | — | 可 | — | — | — |
| type-9122 | 存储默认文字样式 | Save Default Type Styles | 灰 | 可 | — | — | 可 | — | — | — |

## 选择 · Select

位置、尺寸和复现步骤见 [选择](interaction/menu-select.md)。

| ID | 菜单项 | 英文 | 无文档 | 像素层 | 矩形选区 | 三像素层 | 点文字 | 智能对象 | 双形状层 | 智能滤镜 |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| select-group-2600 | 子菜单 · 修改 | Modify | 灰 | 灰 | 可 | — | — | — | — | — |
| select-1017 | 全部 | All | 灰 | 可 | 可 | — | — | — | — | — |
| select-1016 | 取消选择 | Deselect | 灰 | 灰 | 可 | — | — | — | — | — |
| select-1943 | 重新选择 | Reselect | 灰 | 可 | 灰 | — | — | — | — | — |
| select-1018 | 反选 | Inverse | 灰 | 灰 | 可 | — | — | — | — | — |
| select-2962 | 所有图层 | All Layers | 灰 | 可 | 可 | — | — | — | — | — |
| select-2963 | 取消选择图层 | Deselect Layers | 灰 | 可 | 可 | — | — | — | — | — |
| select-2982 | 查找图层 | Find Layers | 灰 | 可 | 可 | — | — | — | — | — |
| select-2986 | 隔离图层 | Isolate Layers | 灰 | 可 | 可 | — | — | — | — | — |
| select-1152 | 颜色范围... | Color Range | 灰 | 可 | 可 | — | — | — | — | — |
| select-1460 | 焦点区域... | Focus Area | 灰 | 可 | 可 | — | — | — | — | — |
| select-1461 | 主体 | Subject | 灰 | 可 | 可 | — | — | — | — | — |
| select-1462 | 天空 | Sky | 灰 | 可 | 可 | — | — | — | — | — |
| select-1115 | 选择并遮住... | Select and Mask | 灰 | 可 | 可 | — | — | — | — | — |
| select-1035 | 修改 → 边界... | Border | — | — | 可 | — | — | — | — | — |
| select-1108 | 修改 → 平滑... | Smooth | — | — | 可 | — | — | — | — | — |
| select-1109 | 修改 → 扩展... | Expand | — | — | 可 | — | — | — | — | — |
| select-1110 | 修改 → 收缩... | Contract | — | — | 可 | — | — | — | — | — |
| select-1036 | 修改 → 羽化... | Feather | — | — | 可 | — | — | — | — | — |
| select-1033 | 扩大选取 | Grow | 灰 | 灰 | 可 | — | — | — | — | — |
| select-1034 | 选取相似 | Similar | 灰 | 灰 | 可 | — | — | — | — | — |
| select-1971 | 变换选区 | Transform Selection | 灰 | 灰 | 可 | — | — | — | — | — |
| select-5069 | 在快速蒙版模式下编辑 | Edit in Quick Mask Mode | 灰 | 可 | 可 | — | — | — | — | — |
| select-1200 | 载入选区... | Load Selection | 灰 | 可 | 可 | — | — | — | — | — |
| select-1281 | 存储选区... | Save Selection | 灰 | 灰 | 可 | — | — | — | — | — |

## 滤镜 · Filter

位置、尺寸和复现步骤见 [滤镜](interaction/menu-filter.md)。

| ID | 菜单项 | 英文 | 无文档 | 像素层 | 矩形选区 | 三像素层 | 点文字 | 智能对象 | 双形状层 | 智能滤镜 |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| filter-group-d492 | 子菜单 · 风格化 | Stylize | 灰 | 可 | — | — | — | — | — | — |
| filter-group-d503 | 子菜单 · 画笔描边 | Brush Strokes | — | — | — | — | — | — | — | — |
| filter-group-d512 | 子菜单 · 模糊 | Blur | 灰 | 可 | — | — | — | — | — | — |
| filter-group-d524 | 子菜单 · 模糊画廊 | Blur Gallery | 灰 | 可 | — | — | — | — | — | — |
| filter-group-d525 | 子菜单 · 扭曲 | Distort | 灰 | 可 | — | — | — | — | — | — |
| filter-group-d538 | 子菜单 · 锐化 | Sharpen | 灰 | 可 | — | — | — | — | — | — |
| filter-group-d544 | 子菜单 · 视频 | Video | 灰 | 可 | — | — | — | — | — | — |
| filter-group-d547 | 子菜单 · 素描 | Sketch | — | — | — | — | — | — | — | — |
| filter-group-d562 | 子菜单 · 纹理 | Texture | — | — | — | — | — | — | — | — |
| filter-group-d569 | 子菜单 · 像素化 | Pixelate | 灰 | 可 | — | — | — | — | — | — |
| filter-group-d577 | 子菜单 · 渲染 | Render | 灰 | 可 | — | — | — | — | — | — |
| filter-group-d582 | 子菜单 · 艺术效果 | Artistic | — | — | — | — | — | — | — | — |
| filter-group-d598 | 子菜单 · 杂色 | Noise | 灰 | 可 | — | — | — | — | — | — |
| filter-group-d604 | 子菜单 · 其它 | Other | 灰 | 可 | — | — | — | — | — | — |
| filter-1019 | 上次滤镜操作 | Last Filter | 灰 | 灰 | — | — | — | — | — | — |
| filter-23150 | 上次滤镜操作 | Last Filter | — | — | — | — | — | — | — | — |
| filter-23151 | 上次滤镜操作 | Last Filter | — | — | — | — | — | — | — | — |
| filter-23152 | 上次滤镜操作 | Last Filter | — | — | — | — | — | — | — | — |
| filter-23153 | 上次滤镜操作 | Last Filter | — | — | — | — | — | — | — | — |
| filter-6440 | 转换为智能滤镜 | Convert for Smart Filters | 灰 | 可 | — | — | — | — | — | — |
| filter-8820 | Neural Filters... | Neural Filters | 灰 | 灰 | — | — | — | — | — | — |
| filter-7789 | 参数滤镜... | Parametric Filters | — | — | — | — | — | — | — | — |
| filter-d486 | 滤镜库... | Filter Gallery | 灰 | 可 | — | — | — | — | — | — |
| filter-d487 | 自适应广角... | Adaptive Wide Angle | 灰 | 可 | — | — | — | — | — | — |
| filter-d488 | Camera Raw 滤镜... | Camera Raw Filter | 灰 | 可 | — | — | — | — | — | — |
| filter-1777 | AI 降噪… | AI Denoise | 灰 | 可 | — | — | — | — | — | — |
| filter-1778 | AI 锐化… | AI Sharpen | 灰 | 可 | — | — | — | — | — | — |
| filter-d489 | 镜头校正... | Lens Correction | 灰 | 可 | — | — | — | — | — | — |
| filter-d490 | 液化... | Liquify | 灰 | 可 | — | — | — | — | — | — |
| filter-d491 | 消失点... | Vanishing Point | 灰 | 可 | — | — | — | — | — | — |
| filter-d493 | 风格化 → 查找边缘 | Find Edges | — | 可 | — | — | — | — | — | — |
| filter-d494 | 风格化 → 等高线... | Trace Contour | — | 可 | — | — | — | — | — | — |
| filter-d495 | 风格化 → 风... | Wind | — | 可 | — | — | — | — | — | — |
| filter-d496 | 风格化 → 浮雕效果... | Emboss | — | 可 | — | — | — | — | — | — |
| filter-d497 | 风格化 → 扩散... | Diffuse | — | 可 | — | — | — | — | — | — |
| filter-d498 | 风格化 → 拼贴... | Tiles | — | 可 | — | — | — | — | — | — |
| filter-d499 | 风格化 → 曝光过度 | Solarize | — | 可 | — | — | — | — | — | — |
| filter-d500 | 风格化 → 凸出... | Extrude | — | 可 | — | — | — | — | — | — |
| filter-d501 | 风格化 → 油画... | Oil Paint | — | 可 | — | — | — | — | — | — |
| filter-d502 | 风格化 → 照亮边缘... | Glowing Edges | — | — | — | — | — | — | — | — |
| filter-d504 | 画笔描边 → 成角的线条... | Angled Strokes | — | — | — | — | — | — | — | — |
| filter-d505 | 画笔描边 → 墨水轮廓... | Ink Outlines | — | — | — | — | — | — | — | — |
| filter-d506 | 画笔描边 → 喷溅... | Spatter | — | — | — | — | — | — | — | — |
| filter-d507 | 画笔描边 → 喷色描边... | Sprayed Strokes | — | — | — | — | — | — | — | — |
| filter-d508 | 画笔描边 → 强化的边缘... | Accented Edges | — | — | — | — | — | — | — | — |
| filter-d509 | 画笔描边 → 深色线条... | Dark Strokes | — | — | — | — | — | — | — | — |
| filter-d510 | 画笔描边 → 烟灰墨... | Sumi-e | — | — | — | — | — | — | — | — |
| filter-d511 | 画笔描边 → 阴影线... | Crosshatch | — | — | — | — | — | — | — | — |
| filter-d513 | 模糊 → 表面模糊... | Surface Blur | — | 可 | — | — | — | — | — | — |
| filter-d514 | 模糊 → 动感模糊... | Motion Blur | — | 可 | — | — | — | — | — | — |
| filter-d515 | 模糊 → 方框模糊... | Box Blur | — | 可 | — | — | — | — | — | — |
| filter-d516 | 模糊 → 高斯模糊... | Gaussian Blur | — | 可 | — | — | — | — | — | — |
| filter-d517 | 模糊 → 进一步模糊 | Blur More | — | 可 | — | — | — | — | — | — |
| filter-d518 | 模糊 → 径向模糊... | Radial Blur | — | 可 | — | — | — | — | — | — |
| filter-d519 | 模糊 → 镜头模糊... | Lens Blur | — | 可 | — | — | — | — | — | — |
| filter-d520 | 模糊 → 模糊 | Blur | — | 可 | — | — | — | — | — | — |
| filter-d521 | 模糊 → 平均 | Average | — | 可 | — | — | — | — | — | — |
| filter-d522 | 模糊 → 特殊模糊... | Smart Blur | — | 可 | — | — | — | — | — | — |
| filter-d523 | 模糊 → 形状模糊... | Shape Blur | — | 可 | — | — | — | — | — | — |
| filter-2225 | 模糊画廊 → 场景模糊... | Field Blur | — | 可 | — | — | — | — | — | — |
| filter-2224 | 模糊画廊 → 光圈模糊... | Iris Blur | — | 可 | — | — | — | — | — | — |
| filter-2226 | 模糊画廊 → 移轴模糊... | Tilt-Shift | — | 可 | — | — | — | — | — | — |
| filter-2227 | 模糊画廊 → 路径模糊... | Path Blur | — | 可 | — | — | — | — | — | — |
| filter-2229 | 模糊画廊 → 旋转模糊... | Spin Blur | — | 可 | — | — | — | — | — | — |
| filter-d526 | 扭曲 → 波浪... | Wave | — | 可 | — | — | — | — | — | — |
| filter-d527 | 扭曲 → 波纹... | Ripple | — | 可 | — | — | — | — | — | — |
| filter-d528 | 扭曲 → 玻璃... | Glass | — | — | — | — | — | — | — | — |
| filter-d529 | 扭曲 → 海洋波纹... | Ocean Ripple | — | — | — | — | — | — | — | — |
| filter-d530 | 扭曲 → 极坐标... | Polar Coordinates | — | 可 | — | — | — | — | — | — |
| filter-d531 | 扭曲 → 挤压... | Pinch | — | 可 | — | — | — | — | — | — |
| filter-d532 | 扭曲 → 扩散亮光... | Diffuse Glow | — | — | — | — | — | — | — | — |
| filter-d533 | 扭曲 → 切变... | Shear | — | 可 | — | — | — | — | — | — |
| filter-d534 | 扭曲 → 球面化... | Spherize | — | 可 | — | — | — | — | — | — |
| filter-d535 | 扭曲 → 水波... | ZigZag | — | 可 | — | — | — | — | — | — |
| filter-d536 | 扭曲 → 旋转扭曲... | Twirl | — | 可 | — | — | — | — | — | — |
| filter-d537 | 扭曲 → 置换... | Displace | — | 可 | — | — | — | — | — | — |
| filter-d539 | 锐化 → USM 锐化... | Unsharp Mask | — | 可 | — | — | — | — | — | — |
| filter-d540 | 锐化 → 进一步锐化 | Sharpen More | — | 可 | — | — | — | — | — | — |
| filter-d541 | 锐化 → 锐化 | Sharpen | — | 可 | — | — | — | — | — | — |
| filter-d542 | 锐化 → 锐化边缘 | Sharpen Edges | — | 可 | — | — | — | — | — | — |
| filter-d543 | 锐化 → 智能锐化... | Smart Sharpen | — | 可 | — | — | — | — | — | — |
| filter-d545 | 视频 → NTSC 颜色 | NTSC Colors | — | 可 | — | — | — | — | — | — |
| filter-d546 | 视频 → 逐行... | De-Interlace | — | 可 | — | — | — | — | — | — |
| filter-d548 | 素描 → 半调图案... | Halftone Pattern | — | — | — | — | — | — | — | — |
| filter-d549 | 素描 → 便条纸... | Note Paper | — | — | — | — | — | — | — | — |
| filter-d550 | 素描 → 粉笔和炭笔... | Chalk  Charcoal | — | — | — | — | — | — | — | — |
| filter-d551 | 素描 → 铬黄... | Chrome | — | — | — | — | — | — | — | — |
| filter-d552 | 素描 → 绘图笔... | Graphic Pen | — | — | — | — | — | — | — | — |
| filter-d553 | 素描 → 基底凸现... | Bas Relief | — | — | — | — | — | — | — | — |
| filter-d554 | 素描 → 石膏效果... | Plaster | — | — | — | — | — | — | — | — |
| filter-d555 | 素描 → 水彩画纸... | Water Paper | — | — | — | — | — | — | — | — |
| filter-d556 | 素描 → 撕边... | Torn Edges | — | — | — | — | — | — | — | — |
| filter-d557 | 素描 → 炭笔... | Charcoal | — | — | — | — | — | — | — | — |
| filter-d558 | 素描 → 炭精笔... | Conté Crayon | — | — | — | — | — | — | — | — |
| filter-d559 | 素描 → 图章... | Stamp | — | — | — | — | — | — | — | — |
| filter-d560 | 素描 → 网状... | Reticulation | — | — | — | — | — | — | — | — |
| filter-d561 | 素描 → 影印... | Photocopy | — | — | — | — | — | — | — | — |
| filter-d563 | 纹理 → 龟裂缝... | Craquelure | — | — | — | — | — | — | — | — |
| filter-d564 | 纹理 → 颗粒... | Grain | — | — | — | — | — | — | — | — |
| filter-d565 | 纹理 → 马赛克拼贴... | Mosaic Tiles | — | — | — | — | — | — | — | — |
| filter-d566 | 纹理 → 拼缀图... | Patchwork | — | — | — | — | — | — | — | — |
| filter-d567 | 纹理 → 染色玻璃... | Stained Glass | — | — | — | — | — | — | — | — |
| filter-d568 | 纹理 → 纹理化... | Texturizer | — | — | — | — | — | — | — | — |
| filter-d570 | 像素化 → 彩块化 | Facet | — | 可 | — | — | — | — | — | — |
| filter-d571 | 像素化 → 彩色半调... | Color Halftone | — | 可 | — | — | — | — | — | — |
| filter-d572 | 像素化 → 点状化... | Pointillize | — | 可 | — | — | — | — | — | — |
| filter-d573 | 像素化 → 晶格化... | Crystallize | — | 可 | — | — | — | — | — | — |
| filter-d574 | 像素化 → 马赛克... | Mosaic | — | 可 | — | — | — | — | — | — |
| filter-d575 | 像素化 → 碎片 | Fragment | — | 可 | — | — | — | — | — | — |
| filter-d576 | 像素化 → 铜版雕刻... | Mezzotint | — | 可 | — | — | — | — | — | — |
| filter-2231 | 渲染 → 火焰... | Flame | — | 可 | — | — | — | — | — | — |
| filter-2232 | 渲染 → 图片框... | Picture Frame | — | 可 | — | — | — | — | — | — |
| filter-2233 | 渲染 → 树... | Tree | — | 可 | — | — | — | — | — | — |
| filter-d578 | 渲染 → 分层云彩 | Difference Clouds | — | 可 | — | — | — | — | — | — |
| filter-d579 | 渲染 → 镜头光晕... | Lens Flare | — | 可 | — | — | — | — | — | — |
| filter-d580 | 渲染 → 纤维... | Fibers | — | 可 | — | — | — | — | — | — |
| filter-d581 | 渲染 → 云彩 | Clouds | — | 可 | — | — | — | — | — | — |
| filter-d583 | 艺术效果 → 壁画... | Fresco | — | — | — | — | — | — | — | — |
| filter-d584 | 艺术效果 → 彩色铅笔... | Colored Pencil | — | — | — | — | — | — | — | — |
| filter-d585 | 艺术效果 → 粗糙蜡笔... | Rough Pastels | — | — | — | — | — | — | — | — |
| filter-d586 | 艺术效果 → 底纹效果... | Underpainting | — | — | — | — | — | — | — | — |
| filter-d587 | 艺术效果 → 调色刀... | Palette Knife | — | — | — | — | — | — | — | — |
| filter-d588 | 艺术效果 → 干画笔... | Dry Brush | — | — | — | — | — | — | — | — |
| filter-d589 | 艺术效果 → 海报边缘... | Poster Edges | — | — | — | — | — | — | — | — |
| filter-d590 | 艺术效果 → 海绵... | Sponge | — | — | — | — | — | — | — | — |
| filter-d591 | 艺术效果 → 绘画涂抹... | Paint Daubs | — | — | — | — | — | — | — | — |
| filter-d592 | 艺术效果 → 胶片颗粒... | Film Grain | — | — | — | — | — | — | — | — |
| filter-d593 | 艺术效果 → 木刻... | Cutout | — | — | — | — | — | — | — | — |
| filter-d594 | 艺术效果 → 霓虹灯光... | Neon Glow | — | — | — | — | — | — | — | — |
| filter-d595 | 艺术效果 → 水彩... | Watercolor | — | — | — | — | — | — | — | — |
| filter-d596 | 艺术效果 → 塑料包装... | Plastic Wrap | — | — | — | — | — | — | — | — |
| filter-d597 | 艺术效果 → 涂抹棒... | Smudge Stick | — | — | — | — | — | — | — | — |
| filter-d599 | 杂色 → 减少杂色... | Reduce Noise | — | 可 | — | — | — | — | — | — |
| filter-d600 | 杂色 → 蒙尘与划痕... | Dust  Scratches | — | 可 | — | — | — | — | — | — |
| filter-d601 | 杂色 → 去斑 | Despeckle | — | 可 | — | — | — | — | — | — |
| filter-d602 | 杂色 → 添加杂色... | Add Noise | — | 可 | — | — | — | — | — | — |
| filter-d603 | 杂色 → 中间值... | Median | — | 可 | — | — | — | — | — | — |
| filter-d605 | 其它 → HSB/HSL | HSB/HSL | — | 可 | — | — | — | — | — | — |
| filter-d606 | 其它 → 高反差保留... | High Pass | — | 可 | — | — | — | — | — | — |
| filter-d607 | 其它 → 位移... | Offset | — | 可 | — | — | — | — | — | — |
| filter-d608 | 其它 → 自定... | Custom | — | 可 | — | — | — | — | — | — |
| filter-d609 | 其它 → 最大值... | Maximum | — | 可 | — | — | — | — | — | — |
| filter-d610 | 其它 → 最小值... | Minimum | — | 可 | — | — | — | — | — | — |

## 视图 · View

位置、尺寸和复现步骤见 [视图](interaction/menu-view.md)。

| ID | 菜单项 | 英文 | 无文档 | 像素层 | 矩形选区 | 三像素层 | 点文字 | 智能对象 | 双形状层 | 智能滤镜 |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| view-group-2800 | 子菜单 · 校样设置 | Proof Setup | 可 | 可 | — | — | — | — | — | — |
| view-group-1201 | 子菜单 · 像素长宽比 | Pixel Aspect Ratio | 灰 | 可 | — | — | — | — | — | — |
| view-group-5990 | 子菜单 · 屏幕模式 | Screen Mode | 可 | 可 | — | — | — | — | — | — |
| view-group-3509 | 子菜单 · 显示 | Show | 可 | 可 | — | — | — | — | — | — |
| view-group-3529 | 子菜单 · 对齐到 | Snap To | 灰 | 可 | — | — | — | — | — | — |
| view-group-22005 | 子菜单 · 参考线 | Guides | 灰 | 可 | — | — | — | — | — | — |
| view-2802 | 校样设置 → 自定... | Custom | — | 可 | — | — | — | — | — | — |
| view-2803 | 校样设置 → 工作中的 CMYK | CMYK ‡ | — | 可✓ | — | — | — | — | — | — |
| view-2804 | 校样设置 → 工作中的青版 | Cyan Plate ‡ | — | 可 | — | — | — | — | — | — |
| view-2805 | 校样设置 → 工作中的洋红版 | Magenta Plate ‡ | — | 可 | — | — | — | — | — | — |
| view-2806 | 校样设置 → 工作中的黄版 | Yellow Plate ‡ | — | 可 | — | — | — | — | — | — |
| view-2807 | 校样设置 → 工作中的黑版 | Black Plate ‡ | — | 可 | — | — | — | — | — | — |
| view-2808 | 校样设置 → 工作中的 CMY 版 | CMY Plates ‡ | — | 可 | — | — | — | — | — | — |
| view-2809 | 校样设置 → 旧版 Macintosh RGB (Gamma 1.8) | Legacy Macintosh RGB (Gamma 1.8) | — | 可 | — | — | — | — | — | — |
| view-2810 | 校样设置 → Internet 标准 RGB (sRGB) | Internet Standard RGB (sRGB) | — | 可 | — | — | — | — | — | — |
| view-2811 | 校样设置 → 显示器 RGB | Monitor RGB | — | 可 | — | — | — | — | — | — |
| view-2815 | 校样设置 → 色盲 - 红色盲型 | Color Blindness - Protanopia-type | — | 可 | — | — | — | — | — | — |
| view-2816 | 校样设置 → 色盲 - 绿色盲型 | Color Blindness - Deuteranopia-type | — | 可 | — | — | — | — | — | — |
| view-1105 | 校样颜色 | Proof Colors | 灰 | 可 | — | — | — | — | — | — |
| view-1106 | 色域警告 | Gamut Warning | 灰 | 可 | — | — | — | — | — | — |
| view-1202 | 像素长宽比 → 自定像素长宽比... | Custom Pixel Aspect Ratio | — | 可 | — | — | — | — | — | — |
| view-1203 | 像素长宽比 → 删除像素长宽比... | Delete Pixel Aspect Ratio | — | 可 | — | — | — | — | — | — |
| view-1204 | 像素长宽比 → 复位像素长宽比... | Reset Pixel Aspect Ratios | — | 可 | — | — | — | — | — | — |
| view-1205 | 像素长宽比 → 方形 | Square | — | 可✓ | — | — | — | — | — | — |
| view-d677 | 像素长宽比 → D1/DV NTSC(0.91) | D1/DV NTSC (0.91) † | — | 可 | — | — | — | — | — | — |
| view-d676 | 像素长宽比 → D1/DV PAL(1.09) | D1/DV PAL (1.09) † | — | 可 | — | — | — | — | — | — |
| view-d675 | 像素长宽比 → D1/DV NTSC 宽银幕(1.21) | D1/DV NTSC Widescreen (1.21) † | — | 可 | — | — | — | — | — | — |
| view-d674 | 像素长宽比 → HDV 1080/DVCPRO HD 720(1.33) | HDV 1080/DVCPRO HD 720 (1.33) † | — | 可 | — | — | — | — | — | — |
| view-d673 | 像素长宽比 → D1/DV PAL 宽银幕(1.46) | D1/DV PAL Widescreen (1.46) † | — | 可 | — | — | — | — | — | — |
| view-d672 | 像素长宽比 → 变形 2:1(2) | Anamorphic 2:1 (2) † | — | 可 | — | — | — | — | — | — |
| view-d671 | 像素长宽比 → DVCPRO HD 1080(1.5) | DVCPRO HD 1080 (1.5) † | — | 可 | — | — | — | — | — | — |
| view-1112 | 像素长宽比校正 | Pixel Aspect Ratio Correction | 灰 | 灰 | — | — | — | — | — | — |
| view-6400 | 32 位预览选项... | 32-bit Preview Options | 灰 | 灰 | — | — | — | — | — | — |
| view-1004 | 放大 | Zoom In | 灰 | 可 | — | — | — | — | — | — |
| view-1005 | 缩小 | Zoom Out | 灰 | 可 | — | — | — | — | — | — |
| view-1192 | 按屏幕大小缩放 | Fit on Screen | 灰 | 可 | — | — | — | — | — | — |
| view-21001 | 按屏幕大小缩放图层 | Fit Layer(s) on Screen | 灰 | 可 | — | — | — | — | — | — |
| view-1195 | 按屏幕大小缩放画板 | Fit Artboard on Screen | 灰 | 灰 | — | — | — | — | — | — |
| view-1190 | 100% | 100% | 灰 | 可 | — | — | — | — | — | — |
| view-1299 | 200% | 200% | 灰 | 可 | — | — | — | — | — | — |
| view-1191 | 打印尺寸 | Print Size | 灰 | 可 | — | — | — | — | — | — |
| view-1217 | 实际大小 | Actual Size | 灰 | 可 | — | — | — | — | — | — |
| view-1284 | 水平翻转 | Flip Horizontal | 灰 | 可 | — | — | — | — | — | — |
| view-1285 | 图案预览 | Pattern Preview | 灰 | 可 | — | — | — | — | — | — |
| view-5991 | 屏幕模式 → 标准屏幕模式 | Standard Screen Mode | — | 可✓ | — | — | — | — | — | — |
| view-5992 | 屏幕模式 → 带有菜单栏的全屏模式 | Full Screen Mode With Menu Bar | — | 可 | — | — | — | — | — | — |
| view-5993 | 屏幕模式 → 全屏模式 | Full Screen Mode | — | 可 | — | — | — | — | — | — |
| view-3500 | 显示额外内容 | Extras | 灰 | 可✓ | — | — | — | — | — | — |
| view-3512 | 显示 → 图层边缘 | Layer Edges | — | 可 | — | — | — | — | — | — |
| view-3501 | 显示 → 选区边缘 | Selection Edges | — | 灰 | — | — | — | — | — | — |
| view-3502 | 显示 → 目标路径 | Target Path | — | 灰 | — | — | — | — | — | — |
| view-3504 | 显示 → 网格 | Grid | — | 可 | — | — | — | — | — | — |
| view-3503 | 显示 → 参考线 | Guides | — | 灰 | — | — | — | — | — | — |
| view-3536 | 显示 → 画布参考线 | Canvas Guides | — | 灰✓ | — | — | — | — | — | — |
| view-3533 | 显示 → 画板参考线 | Artboard Guides | — | 灰✓ | — | — | — | — | — | — |
| view-3535 | 显示 → 画板名称 | Artboard Names | — | 灰✓ | — | — | — | — | — | — |
| view-3513 | 显示 → 数量 | Count | — | 灰 | — | — | — | — | — | — |
| view-3511 | 显示 → 智能参考线 | Smart Guides | — | 可✓ | — | — | — | — | — | — |
| view-3505 | 显示 → 切片 | Slices | — | 可 | — | — | — | — | — | — |
| view-3506 | 显示 → 注释 | Notes | — | 灰 | — | — | — | — | — | — |
| view-3514 | 显示 → 像素网格 | Pixel Grid | — | 可✓ | — | — | — | — | — | — |
| view-3532 | 显示 → 图案预览拼贴边界 | Pattern Preview Tile Bounds | — | 灰 | — | — | — | — | — | — |
| view-3517 | 显示 → 网格 | Mesh | — | 灰 | — | — | — | — | — | — |
| view-3585 | 显示 → 编辑图钉 | Edit Pins | — | 灰 | — | — | — | — | — | — |
| view-3507 | 显示 → 全部 | All | — | 可 | — | — | — | — | — | — |
| view-3508 | 显示 → 无 | None | — | 可 | — | — | — | — | — | — |
| view-3510 | 显示 → 显示额外选项... | Show Extras Options | — | 可 | — | — | — | — | — | — |
| view-1002 | 标尺 | Rulers | 灰 | 可 | — | — | — | — | — | — |
| view-3520 | 对齐 | Snap | 灰 | 可✓ | — | — | — | — | — | — |
| view-3521 | 对齐到 → 参考线 | Guides | — | 可✓ | — | — | — | — | — | — |
| view-3522 | 对齐到 → 网格 | Grid | — | 灰✓ | — | — | — | — | — | — |
| view-3530 | 对齐到 → 图层 | Layers | — | 可✓ | — | — | — | — | — | — |
| view-3523 | 对齐到 → 切片 | Slices | — | 灰✓ | — | — | — | — | — | — |
| view-3524 | 对齐到 → 文档边界 | Document Bounds | — | 可✓ | — | — | — | — | — | — |
| view-3527 | 对齐到 → 全部 | All | — | 灰 | — | — | — | — | — | — |
| view-3528 | 对齐到 → 无 | None | — | 可 | — | — | — | — | — | — |
| view-22003 | 参考线 → 编辑所选参考线 | Edit Selected Guides | — | 灰 | — | — | — | — | — | — |
| view-2940 | 参考线 → 锁定参考线 | Lock Guides | — | 可 | — | — | — | — | — | — |
| view-2950 | 参考线 → 清除参考线 | Clear Guides | — | 灰 | — | — | — | — | — | — |
| view-22004 | 参考线 → 清除所选参考线 | Clear Selected Guides | — | 灰 | — | — | — | — | — | — |
| view-2952 | 参考线 → 清除所选画板参考线 | Clear Selected Artboard Guides | — | 灰 | — | — | — | — | — | — |
| view-2953 | 参考线 → 清除画布参考线 | Clear Canvas Guides | — | 灰 | — | — | — | — | — | — |
| view-5613 | 参考线 → 新建参考线... | New Guide | — | 可 | — | — | — | — | — | — |
| view-5614 | 参考线 → 新建参考线版面... | New Guide Layout | — | 可 | — | — | — | — | — | — |
| view-5615 | 参考线 → 通过形状新建参考线 | New Guides From Shape | — | 可 | — | — | — | — | — | — |
| view-2967 | 锁定切片 | Lock Slices | 灰 | 可 | — | — | — | — | — | — |
| view-2969 | 清除切片 | Clear Slices | 灰 | 灰 | — | — | — | — | — | — |

## 增效工具 · Plugins

位置、尺寸和复现步骤见 [增效工具](interaction/menu-plugins.md)。

| ID | 菜单项 | 英文 | 无文档 | 像素层 | 矩形选区 | 三像素层 | 点文字 | 智能对象 | 双形状层 | 智能滤镜 |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| plugins-1429 | 增效工具面板 | Plugins Panel | 可 | 可 | — | — | — | — | — | — |

## 窗口 · Window

位置、尺寸和复现步骤见 [窗口](interaction/menu-window.md)。

| ID | 菜单项 | 英文 | 无文档 | 像素层 | 矩形选区 | 三像素层 | 点文字 | 智能对象 | 双形状层 | 智能滤镜 |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| window-group-5114 | 子菜单 · 排列 | Arrange | 灰 | 可 | — | — | — | — | — | — |
| window-group-5113 | 子菜单 · 工作区 | Workspace | 可 | 可 | — | — | — | — | — | — |
| window-5933 | 排列 → 全部垂直拼贴 | Tile All Vertically | — | 可 | — | — | — | — | — | — |
| window-5934 | 排列 → 全部水平拼贴 | Tile All Horizontally | — | 可 | — | — | — | — | — | — |
| window-5935 | 排列 → 双联水平 | 2-up Horizontal | — | 灰 | — | — | — | — | — | — |
| window-5936 | 排列 → 双联垂直 | 2-up Vertical | — | 灰 | — | — | — | — | — | — |
| window-5937 | 排列 → 三联水平 | 3-up Horizontal | — | 灰 | — | — | — | — | — | — |
| window-5938 | 排列 → 三联垂直 | 3-up Vertical | — | 灰 | — | — | — | — | — | — |
| window-5939 | 排列 → 三联堆积 | 3-up Stacked | — | 灰 | — | — | — | — | — | — |
| window-5940 | 排列 → 四联 | 4-up | — | 灰 | — | — | — | — | — | — |
| window-5941 | 排列 → 六联 | 6-up | — | 灰 | — | — | — | — | — | — |
| window-5998 | 排列 → 将所有内容合并到选项卡中 | Consolidate All to Tabs | — | 可 | — | — | — | — | — | — |
| window-5930 | 排列 → 层叠 | Cascade | — | 灰 | — | — | — | — | — | — |
| window-5931 | 排列 → 平铺 | Tile | — | 可 | — | — | — | — | — | — |
| window-5996 | 排列 → 在窗口中浮动 | Float in Window | — | 可 | — | — | — | — | — | — |
| window-5997 | 排列 → 使所有内容在窗口中浮动 | Float All in Windows | — | 可 | — | — | — | — | — | — |
| window-5960 | 排列 → 匹配缩放 | Match Zoom | — | 可 | — | — | — | — | — | — |
| window-5962 | 排列 → 匹配位置 | Match Location | — | 可 | — | — | — | — | — | — |
| window-5963 | 排列 → 匹配旋转 | Match Rotation | — | 可 | — | — | — | — | — | — |
| window-5964 | 排列 → 全部匹配 | Match All | — | 可 | — | — | — | — | — | — |
| window-1001 | 排列 → 为 “{document}” 新建窗口 | New Window for {document} | — | 可 | — | — | — | — | — | — |
| window-5634 | 工作区 → 基本功能（默认） | Essentials (Default) | — | 可 | — | — | — | — | — | — |
| window-d753 | 工作区 → 图形和 Web | Graphic and Web | — | 可 | — | — | — | — | — | — |
| window-d754 | 工作区 → 动感 | Motion | — | 可 | — | — | — | — | — | — |
| window-d755 | 工作区 → 绘画 | Painting | — | 可 | — | — | — | — | — | — |
| window-d756 | 工作区 → 摄影 | Photography | — | 可 | — | — | — | — | — | — |
| window-5117 | 工作区 → 复位{workspace} | Reset {workspace} | — | 可 | — | — | — | — | — | — |
| window-5115 | 工作区 → 新建工作区... | New Workspace | — | 可 | — | — | — | — | — | — |
| window-5116 | 工作区 → 删除工作区... | Delete Workspace | — | 可 | — | — | — | — | — | — |
| window-5981 | 工作区 → 键盘快捷键和菜单... | Keyboard Shortcuts  Menus | — | 可 | — | — | — | — | — | — |
| window-2939 | 工作区 → 锁定工作区 | Lock Workspace | — | 可 | — | — | — | — | — | — |
| window-15200 | 在 Exchange 上查找扩展（旧版）… | Find Extensions on Exchange (legacy) | 可 | 可 | — | — | — | — | — | — |
| window-1358 | 扩展（旧版） | Extensions (legacy) | 灰 | 灰 | — | — | — | — | — | — |
| window-7785 | Content Credentials (Beta) | Content Credentials (Beta) | — | — | — | — | — | — | — | — |
| window-2346 | OpenColorIO | OpenColorIO | — | — | — | — | — | — | — | — |
| window-7788 | 材质 | Materials | 可 | 可 | — | — | — | — | — | — |
| window-2880 | 测量记录 | Measurement Log | 可 | 可 | — | — | — | — | — | — |
| window-1163 | 导航器 | Navigator | 可 | 可 | — | — | — | — | — | — |
| window-6479 | 调整 | Adjustments | 可 | 可 | — | — | — | — | — | — |
| window-1170 | 动作 | Actions | 可 | 可 | — | — | — | — | — | — |
| window-3350 | 段落 | Paragraph | 可 | 可 | — | — | — | — | — | — |
| window-9067 | 段落样式 | Paragraph Styles | 可 | 可 | — | — | — | — | — | — |
| window-1058 | 仿制源 | Clone Source | 可 | 可 | — | — | — | — | — | — |
| window-4210 | 工具预设 | Tool Presets | 可 | 可 | — | — | — | — | — | — |
| window-1396 | 画笔 | Brushes | 可 | 可 | — | — | — | — | — | — |
| window-1025 | 画笔设置 | Brush Settings | 可 | 可 | — | — | — | — | — | — |
| window-8022 | 画布 HUD | Canvas HUD | 灰 | 灰 | — | — | — | — | — | — |
| window-7763 | 渐变 | Gradients | 可 | 可 | — | — | — | — | — | — |
| window-d875 | 库 | Libraries † | 可 | 可 | — | — | — | — | — | — |
| window-1199 | 历史记录 | History | 可 | 可 | — | — | — | — | — | — |
| window-1065 | 路径 | Paths | 可 | 可 | — | — | — | — | — | — |
| window-1119 | 色板 | Swatches | 可 | 可 | — | — | — | — | — | — |
| window-1188 | 时间轴 | Timeline | 可 | 可 | — | — | — | — | — | — |
| window-6478 | 属性 | Properties | 可 | 可✓ | — | — | — | — | — | — |
| window-1021 | 通道 | Channels | 可 | 可 | — | — | — | — | — | — |
| window-7767 | 图案 | Patterns | 可 | 可 | — | — | — | — | — | — |
| window-1098 | 图层 | Layers | 可 | 可✓ | — | — | — | — | — | — |
| window-1167 | 图层复合 | Layer Comps | 可 | 可 | — | — | — | — | — | — |
| window-1055 | 信息 | Info | 可 | 可 | — | — | — | — | — | — |
| window-7772 | 形状 | Shapes | 可 | 可 | — | — | — | — | — | — |
| window-1046 | 颜色 | Color | 可 | 可✓ | — | — | — | — | — | — |
| window-3187 | 样式 | Styles | 可 | 可 | — | — | — | — | — | — |
| window-1382 | 直方图 | Histogram | 可 | 可 | — | — | — | — | — | — |
| window-1355 | 注释 | Notes | 可 | 可 | — | — | — | — | — | — |
| window-3300 | 字符 | Character | 可 | 可 | — | — | — | — | — | — |
| window-9066 | 字符样式 | Character Styles | 可 | 可 | — | — | — | — | — | — |
| window-9068 | 字形 | Glyphs | 可 | 可 | — | — | — | — | — | — |
| window-1111 | 选项 | Options | 可 | 可✓ | — | — | — | — | — | — |
| window-1194 | 工具 | Tools | 可 | 可✓ | — | — | — | — | — | — |
| window-9600 | 上下文任务栏 | Contextual Task Bar | 可✓ | 可✓ | — | — | — | — | — | — |
| window-d914 | 1 {document} | 1 {document} † | — | 可✓ | — | — | — | — | — | — |

## 帮助 · Help

位置、尺寸和复现步骤见 [帮助](interaction/menu-help.md)。

| ID | 菜单项 | 英文 | 无文档 | 像素层 | 矩形选区 | 三像素层 | 点文字 | 智能对象 | 双形状层 | 智能滤镜 |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| help-group-1400 | 子菜单 · 关于增效工具 | About Plugins | 可 | 可 | — | — | — | — | — | — |
| help-1990 | 主页... | Home | — | — | — | — | — | — | — | — |
| help-5956 | Photoshop 帮助(H)... | Photoshop Help | 可 | 可 | — | — | — | — | — | — |
| help-15203 | 实操教程... | Hands-on Tutorials | 可 | 可 | — | — | — | — | — | — |
| help-15204 | 新增功能... | What's New | 可 | 可 | — | — | — | — | — | — |
| help-1 | 关于 Photoshop... | About Photoshop | 可 | 可 | — | — | — | — | — | — |
| help-d751 | 关于增效工具 → Camera Raw... | Camera Raw † | — | 可 | — | — | — | — | — | — |
| help-d752 | 关于增效工具 → Substance 3D Viewer... | Substance 3D Viewer † | — | 可 | — | — | — | — | — | — |
| help-15004 | 系统信息... | System Info | 可 | 可 | — | — | — | — | — | — |
| help-15009 | GPU 兼容性... | GPU Compatibility | 可 | 可 | — | — | — | — | — | — |
| help-15019 | 详细了解生成式积分 | Learn more about generative credits | 可 | 可 | — | — | — | — | — | — |
| help-15020 | Adobe 生成式 AI 用户指南 | Adobe generative AI user guidelines | 可 | 可 | — | — | — | — | — | — |
| help-d764 | 管理我的帐户... | Manage My Account † | 灰 | 灰 | — | — | — | — | — | — |
| help-d765 | 登录... | Sign In † | 未记 | 未记 | — | — | — | — | — | — |
| help-4002 | 更新... | Updates | 未记 | 未记 | — | — | — | — | — | — |
