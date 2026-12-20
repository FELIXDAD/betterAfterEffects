# bae-package：工程与素材打包

工作流 21。设计依据：`docs/ARCHITECTURE.md` 第 16 节、`docs/spec/project-format.md` 第 3、5 节。

不依赖 GPU、窗口和平台 API，命令可以在无界面环境（Agent、CI、Hub）里运行。

## 能做什么

| 功能 | 接口 | 命令 |
|---|---|---|
| 检查素材：哪些用到、哪些没用到、哪些缺失、用了哪些字体 | `scan`、`collect::collect` | `package.scan` |
| 打包成单文件 `.baez` | `pack` | `package.pack`；命令行 `bae pack` |
| 收集文件到文件夹（AE 的"收集文件"） | `collect_files` | `package.collect` |
| 解包成普通 `.bae` 目录 | `unpack` | `package.unpack` |
| 直接打开 `.baez`，素材从包内读取 | `open_project`、`PackageReader` | — |
| 重新链接一个素材，并按同样的目录关系找回其他缺失素材 | `plan_relink` | `asset.relink` |
| 一次设置多个素材的文件引用（一个撤销步骤） | `commands::write_asset_file` | `asset.set_files` |

## 素材收集

- 遍历工程里所有 `Asset` Prim。收集某个 Prim 的属性（静态值或关键帧）用 `asset_ref` / `prim_ref` 指向的素材，例如图层的 `source`、剪辑片段的 `source`。
- 启用的表达式直接调用 `footage("文件名")` 时也算用到该素材，调用 `comp("合成名")` 时递归收集合成。按显示名称匹配，未设置时用 Prim 名，同名取遍历顺序中的第一项。无法从表达式确定使用时段，直接被 `footage` 引用的素材保留完整文件或全部序列帧。
- 静态扫描只识别单引号或双引号包围的单个字面量参数，不执行表达式，不判断分支是否运行或函数是否被同名变量遮蔽。变量、拼接、模板字符串和别名调用可能漏收。交接前请核对扫描报告，必要时改用字面量并重新扫描。
- 不指定范围时，整个工程里的合成、图层、片段都算（对应 AE"收集文件"的"所有合成"）。
- 指定范围（`roots`，通常是选中的合成）时，只算这些合成以及它们引用的预合成，递归到底。
- 同时记录文字图层用到的字体（PostScript 名）和引用的其他工程（跨工程引用不会被打进包里，报告里会提示）。

## 查找素材文件

依次查找，先找到先用：

1. 工程是从 `.baez` 直接打开的：包内的 `assets/…` 条目；
2. 相对工程的路径（`file:relative`）；
3. 原始绝对路径（`file:original`）；
4. 依次套用路径映射（工程里的 `path_mappings` 加上调用方给的），例如 `Z:/` → `/Volumes/NAS/`、`//server/share/` → `/Volumes/share/`；
5. 在工程目录和搜索目录里按文件名 + 指纹（大小，记录了哈希时还要哈希一致）查找；
6. 缺失。

**重新链接**：用户找到一个缺失素材后，`asset.relink` 用新旧两条路径相同的尾部推出目录映射（如 `Z:/` → `/Volumes/NAS/`），再用这个映射和"同一个文件夹"两种方式找回其他缺失素材，全部写入作为一个撤销步骤，并返回推出的映射（可以加进工程的路径映射）和仍然缺失的素材。

## 打包

- `.baez` 是 zip：`project.json` 和工程层数据压缩存放；素材放在 `assets/` 下、**不压缩**（可以直接定位读取），大文件用 zip64。
- 包内的工程是一份副本：被打包素材的 `file:relative` 改成 `assets/…`；原始路径、大小、修改时间、哈希保留，用于追溯。**原工程和原始素材文件不做任何修改**（有测试检查内容和修改时间）。
- 素材在包里的名字：普通文件放在 `assets/<文件名>`，重名时加 `_2`、`_3`；图片序列放在 `assets/<序列名>/`，保留原帧文件名。多个素材引用同一个文件时只打包一次。
- 图片序列默认打包它的全部帧；开启裁片时只打包用到的帧。
- 选项（`PackOptions`）：
  - `roots`：打包范围，空表示整个工程；
  - `include_unused`：是否也打包没用到的素材（默认是）。不打包时这些素材保留原来的外部引用；
  - `fail_on_missing`：有缺失素材时直接失败（默认否：照常打包并在报告里列出）；
  - `search_dirs`、`path_mappings`：额外的搜索目录和路径映射；
  - `fonts`：`record`（默认，只记录字体名）或 `embed`（许可允许时把字体文件放进包里，见下节「字体」）；
  - `project_only`：只收集工程，不带任何素材（AE「无（仅项目）」）；`reduce`：包内工程只保留范围内的合成和它们用到的素材（AE「减少项目」）；
  - `trim`：视频裁片（见下节）。`None` 时打包完整文件。
- 输出已存在时默认拒绝（可以选择覆盖）；不允许输出到工程自身或任何素材文件上。"收集文件"和"解包"的目标目录必须不存在或为空。

## 视频裁片

`PackOptions::trim = Some(TrimOptions { handles, handle_frames, mode, codec })`：影片和图片序列只打包工程用到的那一段（Pr「整合并转码」+「包含过渡帧」）。

- **用到的时间段**（`usage`）：每个合成都按完整时长看（包里的每个合成都要能单独打开），嵌套合成被时间重映射采到时长之外的部分也算（递归）。图层在入点和出点之间用到它的源：没有时间重映射时按伸缩换算（`layerTime = (compTime − start) × 100 / stretch`）；有时间重映射时逐合成帧求值（关键帧和表达式，与渲染器一致）。两边各多留 2 个合成帧（运动模糊、帧混合）。同一素材被多处使用时取所有用法的并集外包。
- **看不清就不裁**：素材有不是图层源的使用者（故事板、剪辑、插件属性）、素材循环播放、图层从不显示、时间重映射无法求值时，打包完整文件。
- **余量**：`handles`（时间）+ `handle_frames`（按素材自己的帧率，默认 30 fps），再夹在 `[0, 素材时长]` 内。
- **影片**由应用注入的 `ClipTrimmer` 裁剪（`install_clip_trimmer`，或 `PackSource::with_trimmer`）；桌面应用用 08 的 `bae_media` 裁片器：macOS 用 AVFoundation，Windows 用 Media Foundation。默认按关键帧组直拷（无损，起止扩到最近的关键帧）；`Reencode` 精确到帧重编码（macOS 用 ProRes 写 `.mov`，Windows 用 H.264）。裁出的文件不比原文件小时打包原文件。没有裁片器或格式不支持时打包完整文件并给出警告。
- **图片序列**只复制用到的帧文件。
- **重新链接**：包内素材的 `file:trim_start` 记下裁出文件第一帧对应的素材时间，读取时用 `AssetFile::file_time(item_time) = item_time − trim_start`；素材本身的时长、入出点、时间重映射、关键帧都不变，所以包内工程与原工程逐帧一致。指纹换成裁出文件的。设置了 `trim_start` 时，解析器不会回退到原始路径（时间对不上）。
- **报告**：每个裁过的素材有 `trim`（起止时间、是否直拷、原文件字节数），统计里有 `trimmed` 和 `untrimmed_bytes`（不裁时的字节数）。

桌面应用的「文件 > 依赖项 > 收集文件...」和 AE 26 的对话框一样（收集源文件：全部 / 对于所有合成 / 对于选定合成 / 对于队列合成 / 无（仅项目），仅生成报告，减少项目，注释，完成时显示；收集时有进度和取消）。BAE 自己的「文件 > 依赖项 > 打包项目...」放 AE 没有的选项：收集源文件（同上，不含「无」）、减少项目、「整合并修剪」（「包含过渡帧: N 帧」「转码（精确到帧）」）、存储为「单个包 (.baez)」或「项目文件夹 (.bae)」，同样有进度和取消。「转码（精确到帧）」会以高码率（约 0.5 bit/像素）重新编码画面，只留用到的帧，画面有肉眼难辨的有损差异；不勾时按关键帧组原样复制，逐帧和原片一致。裁出来的文件不比原文件小时（短素材或码率很低的素材重新编码）改为打包整个原文件，并给出 `trim_not_smaller` 警告。命令行：`bae pack Film.bae --trim --handles 30 [--reencode]`。

## 字体

文本图层用到的字体（PostScript 名）由应用注入的 `FontFinder` 找到字体文件（`install_font_finder`，或 `PackSource::with_font_finder`；桌面应用用排版引擎的字体列表，和渲染用的是同一份）。被打包的工程本身是包（`.baez` 或收集出来的文件夹）时，先用包里 `fonts/` 下的字体（按字体文件 `name` 表里的 PostScript 名匹配），再找已安装的。

- `fonts: embed` 时，字体文件放进包的 `fonts/`（同名加 `_2`；一个 `.ttc` 里用到几个字形也只放一次），前提是：
  - 许可允许：读字体自己的 `OS/2.fsType`（PDF 嵌入字体的通行做法），「可安装」和「可编辑」才放；「受限」「仅预览和打印」「仅位图」不放；没有 `OS/2` 表的老字体也不放。
  - 不是操作系统自带的字体（macOS `/System/Library`、Windows `%WINDIR%\Fonts`、Linux `/usr/share/fonts`）：系统字体的许可只覆盖那台系统。
- 报告里每个字体有状态：`embedded`（已放进包）、`recorded`（只记名字）、`not_embeddable`（许可不允许）、`system`（系统字体）、`missing`（这台机器没装）。有缺失字体时给出 `missing_fonts` 警告（不论是否打包字体）；有没放进包的字体时给出 `fonts_not_embedded` 警告。
- 打开包：`OpenedProject::font_data()` 返回包里 `fonts/` 下的字体数据；桌面应用打开工程时交给 `bae_text::add_project_fonts`，此后排版先用包里的字体（同名字体系列优先于已安装的）。
- 命令行：`bae pack Film.bae --embed-fonts`。「打包项目」对话框里是「收集字体」（默认开），有缺失字体时显示「项目具有缺失字体。」，打包后的警告里列出没放进包的字体。

## 直接打开 `.baez`

`open_project(path)` 打开 `.bae` 目录或 `.baez` 文件，返回工程和 `AssetLocator`。`locate` 得到素材位置：

- `AssetLocation::Packaged { entry }`：在包内。`PackageReader::entry` 给出字节偏移和长度（素材不压缩，就是 `.baez` 文件里的一段）；`open_entry` 返回可 `Read + Seek` 的读取器；需要文件路径的解码器用 `materialize` 解出到缓存目录。
- `AssetLocation::File { path, via }`：在磁盘上，以及是怎么找到的。

## 报告

`PackageReport`（可以序列化成 JSON）：每个素材的状态（已打包 / 缺失 / 未用到而排除 / 无文件）、来源位置、在包里的路径、文件数和字节数、裁片信息；用到的字体；引用的其他工程；警告（带稳定的 `code`，界面据此做中英文提示）；统计（素材数、打包文件数、素材字节数、工程数据字节数、输出大小）。

## 打包后的 `project.json`

包内工程的 `project.json` 保留原工程清单的其他字段（路径映射、桌面应用保存的视图 `view` 等；命令只拿到工程层时从 `project` 位置读清单，`read_manifest`），并多一个 `package` 字段，记录打包工具版本、用到的字体、是否裁片、打包范围：

```json
"package": { "tool": "bae-package 0.1.0", "fonts": ["Inter-Regular"], "trimmed": false }
```

旧版本程序会原样保留这个字段。
