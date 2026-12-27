# 剪辑数据模型（序列、轨道、片段、过渡、标记）

> 状态：2026-12-26 对着真的 Premiere 核对过一遍（第 0 节），当天定稿，`bae-edit` 按它写。属性的正式定义在 `crates/bae-model/src/schema.rs`。表里的“状态”一列是 11 月写的，只说明哪些名字先占着；现在按 `docs/packs.md` 的 P0–P3 做。
>
> 约定沿用 `docs/spec/data-model.md`：时间是整数 flicks，属性名用 `:` 分命名空间，单位与 Pr/AE 一致（位置用像素、缩放和不透明度用百分比、角度用度、音量用 dB）。

## 0. 2026-12-26 核对的结果

拿什么核对的：209 个公开的样例工程（两个 MIT 许可的项目带的，没有放进仓库；大多是 Premiere 存的，有几个作者改过）里实际有哪些字段；Premiere 26.0.2 打开、渲染、另存 BAE 写的工程三次（`bridges/pr/check`，`docs/interop/pr-*.md`）；再专门采样一次（`bridges/pr/sample`，1024 帧写着编号的画面和 13 个剪辑动作）。下面写“样本”的是第一种，写“渲染”“采样”的是真的 Premiere 里量的。

**改了的，请先看这几条**

| # | 原来写的 | 现在 | 依据 |
|---|---|---|---|
| 1 | 片段存 `start`、`duration`、`source_in` | 存 `anchor`、`anchor_source`、`head`、`tail`：移动、外滑、修开头、修结尾各改一个数，两个人同时做不同的事能合到一起（5.1、第 12 节） | 自己的设计；原来那三个数，修开头要改三个，和别人的波纹推移、修结尾都会撞 |
| 2 | 倒放从 `源区间末尾 − 序列一帧 × 速度` 开始 | 从 `源区间末尾 − 序列一帧` 开始，**不乘速度**；减的是序列的一帧，不是素材的（5.1.1） | 采样：四种帧率互相混用、四种速度，512 帧倒放全部对得上 |
| 3 | 倒放时关键帧的时间没写清 | 关键帧永远是源时间，倒放时播放头在源时间上往回走 | 渲染：倒放加不透明度关键帧 |
| 4 | 静帧、纯色的 `source_in` 是 0 | 可以是任何值，包括负的。Premiere 给没有长度的素材 12 小时长，从 1 小时处开始用，头上能一直往外拉 | 样本 |
| 5 | 两个片段之间的过渡存在后一个的 `transition_in`，`transition_out` 只用在后面没有片段时 | 位置不变，加 `sides`：切点两边都有片段时，也可以只作用于一边 | 样本：两边相邻、只有一边有淡出的 5 处，只有一边有淡入的 3 处 |
| 6 | 过渡存 `duration`、`alignment`、`offset` | 存 `before`、`after`（切点前后各多长），“居中”“起点切入”由界面算出来 | 样本：文件里就是起点、终点和切点；1 秒居中在 25 帧下是前 12 帧后 13 帧 |
| 7 | 多机位是序列的属性 `multicam`，机位是序号 | 是**片段**的属性；被引用的是一条普通序列；机位直接引用那条轨道 | 样本：`IsMulticam`、`SelectedTrackIndex` 在片段上，序列上没有标记 |
| 8 | 运动里没有裁剪 | 加 `crop:left/top/right/bottom` | Premiere 26 的“运动”里有这四项（脚本读出来的） |
| 9 | 音量上限 +6 dB | +15 dB | 样本：文件存的是占 +15 dB 的几分之几 |
| 10 | 只有序列的入出点 | 另有时间轴的工作区 `work_in`、`work_out`，和入出点各存各的 | 样本 |

**对的，不用动**：剪辑数据就是普通 Prim；关键帧跟着画面内容走；修掉的部分里的关键帧还留着；同步锁定、锁定、静音在轨道上；链接和编组是两回事；效果的 `AE.` 前缀；先效果，再运动，再不透明度。

**这次采样定下来的**

| 问的 | 量到的 |
|---|---|
| 不同帧率、不同速度落到哪一帧 | 正放、倒放都往下取，没有容差。5.1.1 改了，1024 帧全部一致，数存在 `bae-edit` 的测试里 |
| 片段用到素材开头之前、结尾之后 | 什么都不显示，透出下面的轨道；嵌套序列一样。原来写的“显示最后一帧”是错的 |
| 覆盖盖住一部分过渡 | 过渡缩短到片段剩下的长度，不删；片段另一头的过渡不动 |
| 切开带关键帧的片段 | 两半各有全部关键帧，不补 |
| 字幕格式在文件里 | 每种格式一条字幕轨，`Format` 和 `SubFormat` 两个数 |

**还没有证据的**，先按下文写，攒到下次采：

- 两个音量关键帧之间按倍数还是按 dB 走直线。这次的不算数：导出时我们自己补了关键帧，文件里是 18 个，不是 2 个。
- 帧定格、子混音轨在文件里怎么存：那两步没做成。
- 波纹删除、插入在界面上怎么带动别的同步轨道，切开后的两半链不链着，修剪和拖走时过渡怎么变，嵌套没有声音的序列放不放音频片段。这次是用脚本接口做的，它和界面上的动作不一样（插入不推别的轨道，修剪不管过渡，波纹删除不执行），下次改成按真的快捷键。
- 倒放的慢放片段用满整段素材时，最后一帧正好算到素材开头之前，那一帧显示什么。
- 带坡度的时间重映射上再加关键帧时，关键帧在哪个时间上。

## 1. 原则

1. **剪辑数据就是普通的 Prim。** 序列、轨道、片段、过渡、标记都在同一个工程的 Prim 树里，和动效的合成、图层并列，享有同样的分层、协同、撤销、Agent 能力。没有单独的"剪辑工程"。
2. **命令参数自带上下文。** Pr 里插入、覆盖、粘贴、匹配帧的结果取决于轨道定位、源修补、播放头这些界面状态。BAE 的命令不读界面状态：目标轨道、源修补、时间点都是命令参数，由 `bae-ui-edit` 从当前界面状态填好再调用。这样 Agent 和脚本调用时结果确定、可复现。
3. **编辑点对齐帧。** 视频剪辑的编辑点（入点、出点、开始位置）吸附到序列帧边界（`FrameRate::frame_to_time`）。音频剪辑默认也按帧，打开"显示音频时间单位"后可以按采样编辑（flicks 能整除 44.1/48/96 kHz 的采样间隔）。
4. **在 #66 上扩展。** #66（11 月写的 `bae-edit`，提交 fdf88efba，没有合过）的 Prim 布局和命令 ID 保留。片段的时间属性（5.1）和过渡（第 6 节）改掉；这些名字现在没有别的代码用到，已有的工程里也没有，改名不用迁移。
5. **一个动作只改它要改的那个数。** 属性的划分照着用户的动作来，两个人同时做不同的动作，合起来就是两个都做了（第 12 节）。

## 2. Prim 布局

```
/                                   Project
  <任意文件夹>/                      Folder（= Pr 的素材箱 Bin，和 AE 的项目文件夹是同一种东西）
    <asset>                          Asset：素材、静帧、纯色、调整图层、生成器、子剪辑
      markers/<m>                    Marker：剪辑标记（源时间）
      effects/<fx>                   Effect：主剪辑效果（作用于所有使用它的片段）
    <comp>                           Comp：动效合成，可以直接作为片段来源
  sequences/                         #66 的默认位置；序列也可以放在任意文件夹里
    <seq>                            Sequence
      video, video_1, …              Track（track_kind = video），按子节点顺序依次是 V1、V2 …
        <clip>                       Clip
          effects/<fx>               Effect：片段效果，子节点顺序 = 渲染顺序
          masks/<m>                  Mask：不透明度蒙版
          transition_in              Transition：片段开头的过渡（第 6 节）
          transition_out             Transition：片段结尾的过渡
      audio, audio_1, …              Track（track_kind = audio），依次是 A1、A2 …；片段结构同上
      <caption track>                Track（track_kind = caption），以后
      <submix>                       Track（track_kind = submix），以后
      master                         Track（track_kind = master），主声道，M4（M1 预留类型）
      markers/<m>                    Marker：序列标记（序列时间）
      graphics/<g>                   Comp：这条序列里的文字、形状图形（第 5.5 节）
```

- **轨道编号来自位置**（#66 的做法）：Prim 名是 `video`、`video_1` 这类不带序号含义的名字，V1/V2 由子节点顺序决定。在中间插入轨道不需要给别的轨道改名，协同时也不会因改名冲突。视频轨在音频轨之前；V1 在画面最下层，编号大的盖在上面。
- **片段是轨道的子节点。** 片段换轨道 = `move_prim`；同一轨道里按开始时间排，子节点顺序只在两个片段重叠时用（第 12 节）。
- **合成和序列互相能放。** 片段的 `source` 可以是合成；合成里图层的 `source` 也可以是序列，和预合成一样用：图层时间就是序列时间，画面和声音都有。两种引用算同一张图，命令检查不能绕回自己，求值最多 16 层。
- 显示名一律是 `name` 属性，不是 Prim 名（data-model.md 第 1 节）。

## 3. Sequence

| 属性 | 类型 | 默认 | 说明 | 状态 |
|---|---|---|---|---|
| `name` | string | | | 已有 |
| `frame_rate` | frame_rate | 24/1 | 时基 | 已有 |
| `width` / `height` | int | 1920 / 1080 | 帧大小 | 已有 |
| `mark_in` / `mark_out` | time | 无 | 序列入点 / 出点（出点不含） | #66，**M1 预留** |
| `work_in` / `work_out` | time | 无 = 整条 | 时间轴的工作区，渲染预览用；和入出点无关 | P1 |
| `pixel_aspect` | float | 1.0 | 像素长宽比 | **M1 预留** |
| `field_order` | enum `progressive \| upper \| lower` | progressive | 场序 | M4 |
| `audio_sample_rate` | int | 48000 | 音频采样率 | **M1 预留** |
| `audio:master_format` | enum `stereo \| 5.1 \| multichannel \| mono` | stereo | 主声道类型 | **M1 预留** |
| `audio:master_channels` | int | 2 | 多声道主轨的声道数 | M4 |
| `start_timecode` | time | 0 | 序列开始时间码（Pr 默认 00:00:00:00，广播常用 01:00:00:00） | **M1 预留** |
| `timecode_display` | enum `ndf \| df \| frames \| feet_16 \| feet_35` | 按帧率 | 时间显示格式（29.97/59.94 默认丢帧） | M4 |
| `audio:time_display` | enum `samples \| milliseconds` | samples | “显示音频时间单位”打开时用哪种 | M4 |
| `color:working_space` | string | 空 = 跟工程 | 序列工作色彩空间（06 的色彩空间 id） | M4 |
| `render:max_bit_depth` / `render:max_quality` | bool | false | 最大位深 / 最高渲染品质 | M4 |
| `preview:format` | string | 空 | 预览文件格式（08 的编码预设 id） | M4 |

序列预设（Pr 的 `.sqpreset`）在 BAE 里是一份属性值的集合，放在 `bae-edit` 的内置数据里，不是 Prim。

## 4. Track

| 属性 | 类型 | 默认 | 说明 | 状态 |
|---|---|---|---|---|
| `name` | string | 空 | 空时界面显示 V1/A1 | 已有 |
| `track_kind` | enum `video \| audio \| caption \| submix \| master` | video | 后三种是新增 | 已有（**M1 扩展枚举**） |
| `muted` | bool | false | 音频轨静音（M） | 已有 |
| `enabled` | bool | true | 视频轨"切换轨道输出"（眼睛） | #66 |
| `solo` | bool | false | 音频轨独奏（S） | #66 |
| `locked` | bool | false | 锁定：不能编辑，但照常播放 | #66 |
| `sync_lock` | bool | true | 同步锁定（Pr 新建轨道默认打开） | **M1 预留** |
| `audio:channel_format` | enum `standard \| mono \| stereo \| 5.1 \| adaptive` | standard | 音频轨类型；标准轨能放单声道和立体声剪辑 | **M1 预留** |
| `audio:level` | float（dB，可动画） | 0 | 轨道音量（音轨混合器推子，关键帧 = 轨道自动化） | M4 |
| `audio:pan` | float（−100…100，可动画） | 0 | 轨道声像 / 平衡 | M4 |
| `audio:output` | prim_ref | 空 = 主声道 | 输出到哪个子混合轨或主轨 | 以后 |
| `audio:automation_mode` | enum `off \| read \| latch \| touch \| write` | read | 音轨混合器自动化模式 | 以后 |
| `caption:format` | enum `subtitle \| cea608 \| cea708 \| teletext \| op42 \| op47` | subtitle | 字幕轨格式 | 以后 |
| `caption:language` | string | 空 | 语言，如 `en-us` | 以后 |
| `caption:style` | text_document | | 整条轨道的样式；单条字幕可以有自己的，盖过它 | 以后 |

- 轨道下可以有 `effects/`（轨道效果，Effect 加 `pre_fader` 属性区分推子前/后）、`sends/`（发送），都在 M4 之后。
- **不进工程的状态**：轨道定位（target）、源修补（source patching）、轨道高度、展开状态、播放头、当前工具。它们是 `bae-ui-edit` 的视图状态（随工作区布局保存，见 `docs/spec/ui-shell.md` 第 2 节 `save_state`），命令通过参数接收（原则 2）。Premiere 把它们存在工程里（每条序列、每条轨道各一份），打开 `.prproj` 时拿来当初始的视图状态。

## 5. Clip

### 5.1 位置与来源

片段的时间用四个数存，一个动作对应一个：

| 属性 | 类型 | 默认 | 说明 |
|---|---|---|---|
| `anchor` | time | 0 | 锚点在序列里的时间。刚放上去的片段，锚点就是它的开头 |
| `anchor_source` | time | 0 | 锚点处显示的源时间。可以是负的 |
| `head` | time | 0 | 从锚点往后多久开始。修掉开头变大，往外拉可以变负 |
| `tail` | time | 1 s | 从锚点往后多久结束（不含） |

开始 = `anchor + head`，结束 = `anchor + tail`。没修过的片段 `head` 是 0，看起来就是“开始、源入点、长度”。

| 动作 | 改什么 |
|---|---|
| 移动、波纹推移、插入时往后推 | `anchor` |
| 外滑 | `anchor_source` |
| 修剪开头 / 结尾 | `head` / `tail` |
| 滚动 | 前一个的 `tail`，后一个的 `head` |
| 内滑 | 自己的 `anchor`，前一个的 `tail`，后一个的 `head` |
| 剃刀 | 前半的 `tail`；后半是一份拷贝，只有 `head` 不同，关键帧和效果不用动。一刀切开的画面和声音，后半换一个新的 `link`，还是一对 |
| 速度、倒放 | 先把锚点挪到开头，再改 `speed`、`reverse`、`anchor_source`、`tail` |

其余属性：

| 属性 | 类型 | 默认 | 说明 | 状态 |
|---|---|---|---|---|
| `source` | prim_ref | | Asset、Comp（动效合成，实时引用）、Sequence（嵌套）、Panel（分镜格，动态分镜用，#68）、BAI 的 Drawing、Artboard、ArtLayer（见 5.5）。没有来源的片段只用于字幕项 | 已有 |
| `speed` | float（%，不可动画） | 100 | 恒定速度，必须 > 0 | 已有 |
| `reverse` | bool | false | 倒放 | **M1 预留** |
| `shot` | prim_ref | | 所属镜头 | 已有 |
| `name` | string | 来源名 | | #66 |
| `enabled` | bool | true | 启用 / 禁用（Shift+Cmd+E），禁用的片段不渲染不发声 | **M1 预留** |
| `label` | int | 跟来源 | 标签颜色（与 AE 的 16 色标签同一套） | M4 |
| `link` | string | 空 | 链接组 ID，相同的非空值互相链接。一组可以有多个音频片段（样本里最多 1 个视频 + 8 个音频） | #66 |
| `group` | string | 空 | 编组 ID（Cmd+G），与链接独立 | **M1 预留** |
| `source_channels` | int list | 全部 | 音频片段使用来源的哪几个声道。多声道素材按“声道组”拆成几个链接着的音频片段，每个写自己的声道 | **M1 预留** |

**源时间换算**（`bae-edit::query` 提供，渲染和播放共用，别处不许自己算）：

- `r = speed / 100`，倒放时取负。**片段时间** `τ(t) = anchor_source + (t − anchor) × r`。
- 没有时间重映射时，源时间就是 τ；打开时，源时间 = `time:remap(τ)`（5.3）。
- 倒放的片段，锚点在开头时 `anchor_source` 是源区间的末尾**减去序列的一帧**，不管速度和素材自己的帧率。
- 编辑点都在序列的帧上：命令只按整帧改 `anchor`、`head`、`tail`，外滑只碰 `anchor_source`，合并以后也还在帧上。
- 素材开头之前、结尾之后什么都不显示，透出下面的轨道（静帧和生成器没有长度限制），界面用斜纹标出。只有过渡需要的那几帧不够时才重复边上的一帧（第 6 节）。

**和 `.prproj` 的对应**：正放 `InPoint = τ(开始)`、`OutPoint = τ(结束)`，都是源时间，不除速度；倒放时两个都从素材**末尾**往回量（`InPoint = 素材长 − 源区间末尾`）。Premiere 的脚本接口读出来的 `inPoint` 是除过速度的，和文件不一样。

### 5.1.1 落到哪一帧

一条规则，写在 `bae-edit::query` 一处；渲染、播放、波形、缩略图、导出都调它，谁也不许自己取整。

1. **永远从锚点直接算，不逐帧累加。** `τ = anchor_source ± (t − anchor) × speed / 100`，只在最后取整一次，取到最近的 flick（1/705,600,000 秒）。所以速度除不尽时，不管片段多长，误差都不超过半个 flick。
2. **往下取**：素材的第 `k` 帧管 `[k, k+1)` 这一段，τ 落在哪一段就是哪一帧；正好在边界上算后一帧，正好在半帧上还是前一帧。50 帧的序列里放 25 帧的素材，每帧显示两次。
3. **倒放也往下取**，只是起点不同：锚点上是源区间末尾减去序列的一帧。所以 50% 倒放时第一帧只显示一次，后面每帧两次；60 帧的素材在 25 帧的序列里，倒放从倒数第 3 帧开始。
4. **没有容差**：33.33% 走三帧是 0.9999 帧，还是第 0 帧，Premiere 也是。只留 1 个 flick，给第 1 条和存的时候的取整。
5. 合成和嵌套序列先落到它们自己的帧，再求值。声音不落帧，按采样连续取。
6. 帧的边界用有理数算（23.976 是 24000/1001），不用小数。

BAE 动效合成的图层，素材帧率和合成不一样时还没有用这条规则；等 0.3 稳一点再看 AE 是不是也这样。

测试：23.976、25、29.97、60 的素材放进这四种序列（16 种），速度 100%、50%、200%、33.33%、33.333…%、90.5%，正放和倒放，每种从头走到尾，和精确分数比；另外和真的 Premiere 26.0.2 显示的 1024 帧逐帧比（`tests/premiere.rs`）。

### 5.2 运动、不透明度、音量（Pr 的固有效果）

Pr 每个视频片段都有"运动""不透明度""时间重映射"，音频片段都有"音量""声道音量""声像器"。BAE 把它们存成片段属性（和 AE 图层的 `transform:*` 同一套命名，渲染端可以把视频片段当成素材图层处理），不是 Effect Prim：

| 属性 | 类型 | 默认 | Pr 对应 | 状态 |
|---|---|---|---|---|
| `transform:position` | vec2（px，可动画） | 序列中心 | 运动 > 位置 | **M1 预留名字**，M4 实现 |
| `transform:scale` | vec2（%，可动画） | 100,100 | 运动 > 缩放 / 缩放宽度 | 同上 |
| `transform:uniform_scale` | bool | true | 运动 > 等比缩放 | 同上 |
| `transform:rotation` | float（度，可动画） | 0 | 运动 > 旋转 | 同上 |
| `transform:anchor_point` | vec2（px，可动画） | 来源中心 | 运动 > 锚点 | 同上 |
| `transform:anti_flicker` | float（可动画） | 0 | 运动 > 防闪烁滤镜 | M4 |
| `crop:left` / `crop:top` / `crop:right` / `crop:bottom` | float（%，可动画） | 0 | 运动 > 裁剪（26 起） | M4 |
| `transform:opacity` | float（%，可动画） | 100 | 不透明度 > 不透明度 | 同上 |
| `blend_mode` | enum（同 Layer 的混合模式 token） | normal | 不透明度 > 混合模式 | M4 |
| `fit` | enum `none \| scale_to_frame` | none | “缩放为帧大小”：改变片段的固有尺寸。“设为帧大小”只是一条命令，算好缩放值写进去 | M4 |
| `audio:gain` | float（dB，不可动画） | 0 | 音频增益（G），在音量之前，和音量分开存 | M4 |
| `audio:level` | float（dB，可动画） | 0 | 音量 > 级别，最大 +15。先按倍数插值，量过再定（第 0 节） | **M1 预留名字**，M4 实现 |
| `audio:channel_levels` | float_list（dB，可动画） | 0… | 声道音量 | M4 |
| `audio:pan` | float（−100…100，可动画） | 0 | 声像器 > 平衡 | M4 |

- 位置和锚点在 BAE 里是像素；Premiere 的文件里是序列（位置）和素材（锚点）大小的几分之几。所以改序列大小、换成不同尺寸的素材时，命令要按比例换算，不然画面会跑。
- **渲染顺序与 Pr 一致：** 先按 `effects/` 的顺序做标准效果，最后做运动和不透明度（Pr 的固有效果在标准效果之后渲染，所以 Pr 用户需要"效果之后再变换"时会改用"变换"效果）。
- 不透明度蒙版是片段下的 `Mask` Prim，沿用 schema 里 Mask 的属性（`path`、`feather`、`opacity`、`expansion`、`inverted`）。Pr 的蒙版没有相加/相减模式，多个蒙版取并集；`mode` 固定写 `add`。蒙版跟踪（逐帧路径关键帧）M4 以后。

### 5.3 速度、时间重映射、帧定格

| 属性 | 类型 | 默认 | 说明 | 状态 |
|---|---|---|---|---|
| `frame_interp` | enum `frame_sampling \| frame_blend \| optical_flow` | frame_sampling | 时间插值 | M4 |
| `maintain_pitch` | bool | false | 变速时保持音调 | M4 |
| `time:remap_enabled` | bool | false | 时间重映射开关 | 以后（**M1 预留名字**） |
| `time:remap` | time（可动画） | | 片段时间 τ → 源时间（与 AE 时间重映射同一种表达，Premiere 的文件里也是这两列）；Pr 界面上的"速度百分比 + 速度坡度"由 `bae-ui-edit` 换算显示 | 以后（**M1 预留名字**） |
| `frame_hold` | enum `none \| in \| out \| time` | none | 帧定格选项：`in`、`out` 跟着片段的头尾走，`time` 时取 `frame_hold:time`（源时间）。只定住来源的画面，关键帧和效果照走；声音不看它 | 已有；存进 `.prproj` 的样子还没量 |

### 5.4 效果

- `effects/` 下的 `Effect` Prim 与 AE 图层效果完全同一种（`match_name`、`param:NNNN`、`state`，data-model.md 第 11 节），用同一个 `EffectRegistry`。07 为 AE 实现的效果直接可以用在剪辑里。
- Pr 里从 AE 移植来的效果 matchName 是 `AE.` 加 AE 的 matchName（例如 `AE.ADBE Gaussian Blur 2`）。导入 Pr 工程或 XML 时去掉 `AE.` 前缀就能对上 BAE 的 AE 效果；Pr 独有的效果（Lumetri、极致键、变形稳定器……）另建对照表（见 effects-transitions.md 附录）。
- 主剪辑效果放在来源（Asset）的 `effects/` 下，渲染时排在片段效果之前，所有使用这个来源的片段都受影响。

### 5.5 特殊片段

| 种类 | 来源 | 说明 |
|---|---|---|
| 调整图层 | Asset `kind = adjustment` | 对它下面所有轨道的合成结果做效果，和 AE 调整图层同语义 |
| 彩条和色调、黑场视频、透明视频、通用倒计时片头 | Asset `kind = generator`，`generator:type` 区分 | 由 `bae-effects` 的生成器渲染，没有长度限制 |
| 颜色遮罩 | Asset `kind = solid` | 复用纯色 |
| 文字和形状图形（Pr 的图形剪辑） | 序列 `graphics/` 下的 Comp | **BAE 的做法：图形剪辑就是一个内嵌的小动效合成。** 在剪辑工作区用文字工具（T）创建时，`bae-edit` 新建这个 Comp 并放一个片段引用它；基本图形面板编辑它的图层；需要复杂动画时直接在动效工作区打开同一个 Comp。Pr 要在 AE 里做 .mogrt 再导回来，BAE 不需要中间文件 |
| 嵌套序列 | Sequence | 不能直接或间接引用自己，经过合成也不行（命令检查，求值时最多 16 层，和 data-model.md 的引用深度一致） |
| 动效合成 | Comp | τ 就是合成时间；合成改了，片段的长度不变，超出合成长度的部分是空的 |
| 合并剪辑 | 各自的 Asset | Premiere 存成一条看不见的序列，放到时间轴上以后就是几个链接着的普通片段。BAE 一样，不另设种类 |
| BAI 的图 | Drawing（整份文档）、Artboard（一块画板）、ArtLayer（一个顶层图层），见 [draw-model.md](../draw-model.md) | 和静帧一样没有长度限制；矢量，按序列的分辨率和片段的缩放来画，放大不糊；文档改了当时就变，不出中间文件 |
| 分镜格 | Panel | 动态分镜（13 的 `board.make_animatic`）生成的片段；画面取分镜格当前的图（已升级为动效的镜头取 Shot 的合成，`bae_storyboard::query::panel_picture`），长度不受限制，和静帧一样 |
| 多机位片段 | 多机位源序列 | 第 8 节 |
| 字幕项 | 无来源，在 caption 轨上 | `caption:text`、`caption:style`，以后 |

**合成和嵌套序列的声音。** 拖上时间线得到一个视频片段和一个音频片段，`source` 都是同一个合成（或序列），用 `link` 链着，和一段带声音的素材一样。

- 只要画面：只放视频片段；只要声音：只放音频片段，来源还是那个合成。由命令的源修补参数决定（`patch` 里没有 A1 就不放声音），不另设属性。
- 以后只删其中一个，另一个照样在；音频片段可以单独挪，画面和声音各走各的。
- 合成里没有声音时还放不放音频片段，照 Premiere 放嵌套序列的做法，**量过再定**；在那之前不放。
- 音频片段取的是合成混好的立体声；合成改了，当时就变。

### 5.5.1 `.prproj` 里读不懂的

位置照留，名字打开时列出来，**原文存在 `pr:raw`**（字节，zlib 压缩），存回 `.prproj` 时原样写回去：

| 存在哪 | 是什么 |
|---|---|
| Asset（`kind = generator`） | Premiere 自己生成的：图形、彩条、倒计时…… |
| Effect | BAE 没有的效果；带蒙版的；参数里有读不懂的数据的（Lumetri 的曲线、文字图形的内容）。能全部读懂的不存 |
| Transition | BAE 没有的过渡；BAE 有、但里面有没画出来的设置的（边框、描边、拉伸、色差……，见 `bae-interop-edit` 的 `transitions.rs`） |
| Track | 整条轨道的效果；字幕轨是整条轨道，下面的片段只有起止时间，没有来源 |
| Sequence | 序列自己的效果 |

解开是一小段 XML：`<raw version="45" of="12 13">`，里面是这些对象和它们引用到的全部对象，一字不改；`version` 是工程的版本号，`of` 是主体的编号。素材、别的序列、项目面板里的条目只留编号，不带进来。长的数据在文件里只写一次、别处只写哈希，所以末尾用 `<binary hash="…">` 补全，每一段自己就是完整的。

改了参数以后存回去：写新的值，原文里别的部分照旧。

### 5.6 片段时间与关键帧时间基准（M1 必须定下来）

**片段上属性（运动、不透明度、音量、效果参数、蒙版）的关键帧时间就是 5.1 的片段时间 τ，也就是没有经过时间重映射的源时间。**

- 修剪、移动、外滑、剃刀都不碰关键帧：画面内容在哪，关键帧就在哪。外滑时关键帧跟着内容走，不跟着片段走。
- 变速不碰关键帧：时间轴上看着伸缩了，存的数不变。两倍速片段里源时间 0.8 秒处的关键帧就写 0.8 秒。
- 倒放不碰关键帧：播放时 τ 往回走，先遇到后面的关键帧。
- 剃刀两边各有全部关键帧，看不见的也留着，切点处不用补关键帧，两半接起来和切之前完全一样。
- 静帧、纯色、生成器也用同一个式子。`anchor_source` 可以是任何值：切开一个带关键帧的静帧，后半的 τ 接着前半走；从 `.prproj` 来的，照文件写（通常从 3600 秒开始）。
- 序列标记用序列时间；剪辑标记用来源的源时间（存在来源上，所有实例共享）。
- 过渡参数不做关键帧，过渡进度由位置决定。

渲染 100%、200%、50% 速度、倒放、嵌套这几种，都和 Premiere 的画面对过。

## 6. Transition

片段的子 Prim：

```
<clip>/transition_in    Transition
<clip>/transition_out   Transition
```

| 属性 | 类型 | 默认 | 说明 |
|---|---|---|---|
| `match_name` | string | | 过渡种类。用 Premiere 自己的名字，去掉开头的 `AE.`，和效果一个规矩：`AE_Impact_Dissolve`、`ADBE Cross Dissolve New`、`AE_Impact_Dip_To_Black`、`Constant Power` … 画面的过渡单独一张表，和同名的 AE 效果不混：列表和参数在 `Registry<TransitionInfo>`，画的在 `EffectLibrary::transition`；怎么给它两张图和进度见 `bae_render::effect::TransitionAt` |
| `before` / `after` | time | 各一半，零头给后面 | 切点之前、之后各多长。界面上的“中心切入、起点切入、终点切入、自定义起点”由这两个数算出来 |
| `sides` | enum `both \| own` | both | `both`：切点两边都参与。`own`：只作用于自己这个片段，另一边照常显示 |
| `start_percent` / `end_percent` | float | 0 / 100 | 效果控件里的“开始”“结束” |
| `reverse` | bool | false | 反向 |
| `param:NNNN` | | | 过渡参数（边框宽度、颜色、方向、缓入缓出……），和效果参数同一套，编号也是 Premiere 的 |
| `fade:shape` / `fade:value` | enum / float | | 音频的“自定义淡化”：曲线种类和弯的程度 |
| `plugin:id` / `plugin:version` / `state` | | | 插件过渡，和 Effect 相同 |

**名字：**

1. 同一个过渡的新旧两版各是各的名字，画面也各照各的：Premiere 26 新版的渐隐为黑（`AE_Impact_Dip_To_Black`）先慢后快，旧版（`ADBE Dip To Black`）匀速。BPR 里新加时用 Premiere 26 默认的那一版。
2. BAE 自己独有的过渡才用 `bae.` 开头。
3. 不认识的名字照样存着、照样写回 `.prproj`，画面上按交叉溶解代替，打开时列出来。

**进度：** （t − 起点）÷ 长度。过渡的第一帧是 0，最后一帧不到 1（1 秒、25 帧时是 24/25），曲线归过渡自己。1 秒的交叉溶解，新旧两版，第一帧、中间、最后一帧都和 Premiere 26 的画面对过。

**归属规则：** 两个相邻片段 A（前）和 B（后）之间的过渡只存一份，存在 **B 的 `transition_in`**，`sides = both`。Premiere 也只有一份，A 的结尾和 B 的开头指向同一个。`transition_out` 只用于单侧过渡：后面是空白，或者后面有片段但只要 A 自己淡出（`sides = own`）。B 被移走、前面变成空白时，它的 `transition_in` 自然变成单侧过渡（从透明/静音渐入）。A 的 `transition_out` 和 B 的 `sides = both` 同时在（两个人同时加的），按 B 的画。Pr 在拖走片段后过渡的具体去留待核，但这条规则保证数据不会重复、不会悬空。

**为什么是子 Prim：** 过渡要带参数（推、擦除的方向，渐隐的颜色）和插件状态，属性前缀放不下；子 Prim 可以直接复用 Effect 的参数机制、插件缺失占位、协同按属性合并。

**被盖住一部分时：** 过渡不会比它所在的片段长：片段剩 0.2 秒，切点之后就只有 0.2 秒，进度按缩短后的长度走。存的 `before`、`after` 不改，片段拉回来过渡也恢复。

**手柄不足：** 过渡需要 A 在切点之后、B 在切点之前有多余的源媒体。不够时 Pr 提示"媒体不足。此过渡将包含重复的帧"并用定格帧补，BAE 一样处理，求值结果里标出重复帧的区间，界面画斜纹。用脚本加时 Premiere 不问，直接把过渡缩到有素材的范围（样本：只剩 3 帧余量时，那一边就只有 3 帧），所以命令带参数 `when_short: repeat | shorten`。

## 7. Marker

沿用 schema 里的 `Marker`（`time`、`duration`、`comment`、`chapter`、`url`、`frame_target`、`cue_point_name`、`label`、`protected_region`），补充：

| 属性 | 类型 | 默认 | 说明 |
|---|---|---|---|
| `name` | string | 空 | Pr 标记有名称和注释两个字段 |
| `marker:type` | enum `comment \| chapter \| segmentation \| web_link \| flash_cue` | comment | Pr 的标记类型 |
| `marker:cue_points` | string | 空 | Flash 提示点的键和值，JSON |

- `label` 用 Pr 的 8 种标记颜色（绿、红、紫、橙、黄、白、蓝、青；默认绿色），按序号存。Premiere 的文件里直接写颜色值，默认的绿色不写。
- 序列标记在 `/sequences/<seq>/markers/`，时间是序列时间；剪辑标记在来源的 `markers/` 下，时间是源时间。
- "波纹序列标记"（Pr 标记菜单里的开关）打开时，波纹类命令把受影响区间之后的序列标记一起移动。开关是用户偏好，命令参数 `ripple_markers` 显式传入（原则 2）。

## 8. 多机位（P2，现在只定名字）

多机位的“源序列”就是一条普通序列，每个视频轨是一个机位，轨道的 `name` 是机位名。是不是多机位，写在引用它的**片段**上：

| 属性（Clip） | 类型 | 默认 | 说明 |
|---|---|---|---|
| `multicam` | bool | false | 右键“多机位 ▸ 启用” |
| `multicam:angle` | prim_ref | 最下面的视频轨 | 用哪条轨道的画面。存引用，不存序号：别人在源序列里插一条轨道，机位不会错 |
| `multicam:audio_angle` | prim_ref | 空 = 整条序列的声音 | 切换音频机位时用 |

- 切换机位 = 在播放头处切开，后半改 `multicam:angle`。
- “拼合”（Flatten）= 把每个多机位片段替换成对应机位轨上的原始片段。

## 9. 不同前端的预留（Pr / 达芬奇 / Final Cut Pro）

底层模型是 Pr 式的"轨道 + 绝对时间"。另外两种前端需要的差异只在行为层，模型只预留两个属性：

| 前端 | 差异 | 模型需要 |
|---|---|---|
| Premiere | 默认 | 无 |
| 达芬奇 | 布局、键位、修剪工具的交互不同，模型相同 | 无 |
| Final Cut Pro | 磁性时间线：主故事情节没有空隙（相当于 V1 上总是波纹编辑）；连接片段跟着主故事情节里的片段移动 | 片段属性 `anchor:clip`（prim_ref，连接到哪个主片段）、`anchor:offset`（time）——以后实现，名字先留 |

前端预设 = 工作区布局 + 键位表 + 工具行为参数（例如"拖动默认波纹"），注册方式见 14 任务书。

## 10. 序列求值接口（bae-edit，纯数据）

渲染、播放、缩略图、Agent 看图都要回答"序列在时刻 t 由什么组成"。这件事归 `bae-edit`（不依赖 GPU），渲染归 `bae-render`：

```rust
// bae-edit（示意，命名以实现为准）
pub struct SequenceFrame {
    pub video: Vec<VideoItem>,   // 从下到上（V1 在前），已排除禁用片段、关闭输出的轨道
    pub audio: Vec<AudioItem>,   // 已处理静音、独奏
}
pub struct VideoItem {
    pub clip: PrimPath,
    pub track_index: usize,
    pub source: ClipSource,       // Asset / Comp / Sequence（嵌套，递归求值）/ Panel / Generator / Adjustment
    pub source_time: Time,        // 第 5.1 节的换算结果
    pub clip_time: Time,          // τ，关键帧用的时间（5.1、5.6）
    pub repeated_frame: bool,     // 媒体不足、用定格帧补
    pub transition: Option<TransitionState>, // 在过渡区间内：种类、进度 0..1、另一侧的片段
}
pub fn frame_at(stage: &Stage, seq: &PrimPath, t: Time) -> SequenceFrame;
pub fn segments(stage: &Stage, seq: &PrimPath, range: TimeRange) -> Vec<Segment>; // 组成不变的区间，给播放调度和缓存键
pub fn used_source_ranges(stage: &Stage, seq: &PrimPath) -> Vec<(PrimPath, TimeRange)>; // 给 21 打包裁片
```

**画面怎么来的**（2026-12-26 写成）：

1. `bae-anim`（`eval/sequence.rs`）按 `Timeline::frame_at` 把此刻看得见的片段各变成一个图层，最上面的轨道排第一，交给原来画合成的那条路。序列因此和合成一样能当来源：序列放进序列、合成放进序列、序列放进合成，预览、缓存、导出都不另写。只算屏幕上的片段，和一共有多少片段无关。
2. 片段自己的规矩也在那里：关键帧用源时间；没写位置时在画面正中；蒙版在效果之后（合成的图层是之前）；调整图层盖住下面所有轨道。
3. 过渡是有两个输入的效果（`bae-render::effect::TransitionAt`）：`bae-render/src/sequence.rs` 把两边各画成一张满画幅的图，混合模式用先走的那个片段的。BAE 没有的过渡先按交叉溶解画。

声音同样由 `Timeline` 说哪段什么时候响，`bae-media/src/mix/clips.rs` 混。

## 11. 命令约定

#66 的命令 ID 保留（`sequence.*`、`track.*`、`clip.*`、`marks.set`）。所有剪辑命令遵守：

- **显式目标：** 需要轨道定位的命令接收 `targets: { video: [track…], audio: [track…] }`；插入、覆盖接收源修补 `patch: { "V1": track, "A1": track, … }`；时间点（播放头）作为参数传入。
- **同步锁定：** 插入和波纹类命令按轨道的 `sync_lock` 处理没有被定位的轨道（在相同位置插入空白或一起移动），参数 `sync_lock: bool`（默认 true）可以整体关闭。
- **帧对齐：** 命令把输入时间吸附到帧，并在输出里返回实际使用的时间。
- **波纹合拢时几条轨道一起动：** 同步锁定的轨道上，后面的内容前移同样多；哪条轨道的空位不够，大家都只移到它能移的位置，画面和声音不会错开。从空隙开头或更早就开始的片段（比如一直铺着的音乐）不动，也不挡别人。Premiere 在空位不够时怎么做待核。
- **碰到尽头停住：** 修剪、外滑到素材尽头或相邻片段就停，返回实际走了多少，不报错。
- **预演（dry run）：** 拖动修剪、拖动片段时界面需要实时预览而不产生撤销步骤；Agent 也需要"先看结果再执行"。先在 `Draft`（草稿）上算出剪完是什么样，`Plan` 是为此要写的东西；界面拖动时显示 `Plan::on(时间线)`，命令把同一个 `Plan` 写进工程。两边不会不一样，有测试比着。
- **一个命令一个撤销单元：** 例如插入同时移动后面的片段、推开同步锁定的轨道，都在一个事务里。

## 12. 协同（M2）

合并的规则：同一个属性，后写的赢；不同的属性，两个都留。所以结果只看两个人改的是不是同一个数。

| 两个人同时做 | 结果 | 原来的存法 |
|---|---|---|
| 一个波纹删除前面的片段，一个修后面某个片段的开头 | 都生效：整体前移，那个片段也修短了 | 开始时间二选一：那个片段掉队，或者修掉的画面错位 |
| 一个移动片段，一个修它的头或尾 | 都生效 | 同上 |
| 一个修开头，一个修结尾 | 都生效 | 长度二选一，另一头的位置就错了 |
| 一个外滑，一个移动或修剪 | 都生效 | 和修开头会撞 |
| 一个改效果、关键帧、音量，一个随便怎么剪 | 都生效，关键帧不用动 | 一样 |
| 都移动同一个片段，或都修同一头 | 后写的赢 | 一样 |
| 在不同的地方切开同一个片段 | 后半部分有两份，重叠；内容和时间都一样，画面、声音不变 | 一样 |
| 一个删除，一个在改 | 删掉 | 一样 |
| 都往同一处放片段 | 重叠，见下 | 一样 |
| 两个波纹编辑，推移的量不同 | 后面的片段一起按其中一个推，之间不乱，少推的那一段留成空隙。要做到这点，命令按时间顺序写、每个片段只写 `anchor` 一个数 | 一样 |

- **重叠时谁盖谁**：看合并以后轨道的子节点顺序，靠后的盖住靠前的。这个顺序由 Loro 的树决定，只和大家各做了什么有关，和谁的修改先到无关；两台电脑收齐同样的修改，顺序一定相同，播放和导出也就相同。两个人同时放时，谁在上面没有先后的意思，只保证大家看到的一样。界面给重叠的片段加冲突标记，`clip.resolve_overlaps` 按“覆盖”修好，修完就和顺序无关了。
- 一个人自己剪不会留下重叠：每个命令写之前先按“覆盖”让出位置。
- 上表每一行写成 `bae-edit` 的测试：两份工程各做一个动作，按两种先后合并，结果必须一样，且等于表里写的；重叠的几行连子节点顺序和盖住的结果一起比。
- 波纹类编辑仍然建议先打招呼：打开序列编辑时广播“我在剪这条序列”，其他人看到提示（ARCHITECTURE 第 7 节的“锁（提示）”）。Pr 的团队项目按序列加锁。
- 剪辑岗位默认写自己的工程层 `edit`（ARCHITECTURE 4.3），动效的层改合成内容，剪辑层改序列，互不覆盖。
- **入出点**（协调人定的默认方向，2026-11-20）：序列的 `mark_in` / `mark_out` 是文档数据，参与同步；源监视器的入出点是每个用户的本地状态，不同步（存放位置 M2 定，例如 `session` 工程层或面板视图状态）。

## 13. 已经进 schema 的

下面的名字在 `crates/bae-model/src/schema.rs`，以后再改要迁移工程。表里其余的（帧定格、字幕、自动化、预览格式……）等量过或者用到时再加，加名字不用迁移：

1. 第 2 节的 Prim 布局（含 `markers/`、`effects/`、`masks/`、`graphics/` 子文件夹名）。
2. Track 的 `track_kind` 枚举包含 `caption`、`submix`、`master`；`sync_lock`、`audio:channel_format`。
3. Clip 的 `anchor`、`anchor_source`、`head`、`tail`（换掉 `start`、`source_in`、`duration`），`reverse`、`enabled`、`group`、`source_channels`、`multicam*`，以及固有效果、时间重映射的属性名（第 5.2、5.3 节，先只定名字）。
4. Sequence 的 `pixel_aspect`、`audio_sample_rate`、`audio:master_format`、`start_timecode`、`mark_in` / `mark_out`、`work_in` / `work_out`。
5. Transition 子 Prim 和归属规则（第 6 节）。
6. 片段时间与关键帧时间基准（第 5.6 节）。
7. 命令约定：显式目标、源修补、同步锁定参数、`Draft` / `Plan` 预演（第 11 节）。
8. 序列求值接口的形状（第 10 节）。
9. Asset 的 `kind` 增加 `adjustment`、`generator`（`generator:type`）、`subclip`（`subclip:of`、`subclip:in`、`subclip:out`）。代理文件属性（`proxy:file:*`，见 proxy-render-export.md）做代理时再加。源监视器入出点不进 schema（第 12 节）。

## 14. 大时间线

一条 5000 个片段、20 条轨道的序列（每条 250 个，视频和音频链接着），在 M6 和 5090 上量。写完 `bae-edit` 的查询和第一批命令就量，不等界面。

| 动作 | 目标 | M6 | 5090 那台 | 说明 |
|---|---|---|---|---|
| 从 `.bae` 打开到能查询 | 300 毫秒 | 18 毫秒 | 40 毫秒 | |
| `frame_at`，随便一个时刻 | 0.1 毫秒 | 0.0005 毫秒 | 0.0009 毫秒 | 每条轨道一个按时间排好的表，改了哪条轨道只重排哪条 |
| 波纹推移全部片段（各写一个 `anchor`） | 50 毫秒 | 30 毫秒 | **83–98 毫秒，超** | 一个撤销步骤 |
| 撤销这一步 | 50 毫秒 | 23 毫秒 | **61–94 毫秒，超** | |
| 收到别人的同样一步 | 50 毫秒 | 45–60 毫秒 | **145–170 毫秒，超** | 大部分是 Loro 合并；修改本身 410 KB |
| 拖动时预演一次（不写），波纹推移全部 | 4 毫秒 | 2.1 毫秒 | 3.1 毫秒 | |
| 拖动时预演一次，全选移动 | 4 毫秒 | 3.0 毫秒 | **7.3 毫秒，超** | |
| 修一个片段 | | 0.06 毫秒 | 0.08–0.6 毫秒 | |

时间轴面板自己花的时间（不算显卡），同样 5000 个片段、20 条轨道，全部在画面里，面板 1600 × 900：

| 一帧 | 时间 | 最慢的一帧 |
|---|---|---|
| 什么都不动 | 2.2 毫秒 | 2.4 毫秒 |
| 拖着选中的一半（2500 个，对齐打开） | 7.6 毫秒 | 10.3 毫秒 |
| 框选，框到全部 | 2.8 毫秒 | 3.4 毫秒 |
| 放大到每个片段 8.5 个点宽，满屏波形（10 条声音轨道，约 1670 个） | 3.4 毫秒 | 3.6 毫秒 |
| 放大到 40 个点宽（约 350 个波形） | 4.1 毫秒 | 4.4 毫秒 |

2026-12-26 在 GitHub 的 Linux 虚拟机上量的，比 M6 慢。程序：`cargo run --release -p bae-ui-edit --example timeline_frames`。拖着的那一帧大部分是算草稿；不动鼠标就不重算。

超了的都是一次动 5000 个片段的极端情况，存法不改（领导 2026-12-26 定），但有一条必须做到，界面照这个写：

- **收别人的修改不卡界面**：在后台合并，合好一次换上去。
- **写自己的那一步超过一帧时**，界面先显示草稿（`Plan::on`），写完再换成工程里的。

都是 2026-12-26 量的。5000 个片段都放在两条轨道上，数字差不多。M6 上量的时候还有别的编译在跑（负载 11–24）。程序：`cargo run --release -p bae-edit --example big_timeline`。
