# 技术架构

本文是所有工作流共同遵守的技术约定。要修改这里的决定，请单独开 PR 说明理由，不要在功能 PR 里顺手改。

## 1. 技术选型

| 方面 | 选择 | 理由 | 没选的方案 |
|---|---|---|---|
| 语言 | Rust（stable，edition 2024） | 原生性能、无 GC、二进制小；能编译到 Win/Mac 以及将来的 iOS/Android；多线程安全 | C++（构建复杂、内存安全靠自觉）、Electron（体积大） |
| GPU | wgpu（Metal / D3D12 / Vulkan），着色器用 WGSL | 一套代码覆盖 Mac 和 Win，将来也能上移动端；支持 compute | 分别手写 Metal 和 D3D |
| 矢量渲染 | Vello（GPU compute 的 2D 渲染器）+ kurbo | 完全在 GPU 上，适合大量矢量图层；与 wgpu 同一技术栈 | Skia（C++，体积大） |
| 文字 | parley + fontique + skrifa（与 Vello 同一生态） | 纯 Rust，支持复杂排版和可变字体 | HarfBuzz + FreeType（C 依赖） |
| 界面 | egui + egui_dock，与渲染共用同一个 wgpu 设备 | 体积极小；视口纹理零拷贝；停靠面板适合做 AE 式布局 | Qt（50MB 以上、许可问题）、Tauri/WebView（视口要跨层合成） |
| 窗口与菜单 | winit；原生菜单栏用 muda | 标准做法，体积小 | — |
| 协同数据结构 | Loro（Rust 实现的 CRDT） | 支持树、Map、List、版本向量、历史回溯、增量同步、按用户撤销 | Automerge、Yjs (yrs) |
| 表达式 | 常见写法编译成 Rust 执行，其余 QuickJS（rquickjs） | AE 表达式就是 JavaScript；QuickJS 只有约 1MB；AE 预设里 83% 的表达式（ES3 写法里 88%，含文字和表达式选择器）走编译路径，每个快 5–10 倍，结果和 QuickJS 逐项一致 | V8（几十 MB）、Boa |
| 视频编解码 | 系统框架：macOS 用 VideoToolbox / AVFoundation，Windows 用 Media Foundation；FFmpeg 作为可选的按需下载插件 | 硬件加速，且不增加安装包体积 | 内置 FFmpeg（体积和许可） |
| 图像格式 | image / zune（PNG、JPEG、WebP）、exr、psd | 纯 Rust | OpenImageIO |
| 音频 | symphonia 解码 + cpal 播放 | 纯 Rust | — |
| 色彩 | 自研 bae-color：常用变换在 GPU 上实现，并能读取 OCIO 配置的常用子集 | OpenColorIO 体积大、构建成本高 | 链接 OCIO C++ 库 |
| 协作服务 | Rust：tokio + axum + WebSocket；单文件二进制 + Docker 镜像 | 能直接跑在 NAS 上 | — |
| Agent 接口 | MCP（stdio + Streamable HTTP）。协议层（JSON-RPC）由 `bae-agent` 自己实现，rmcp 只在测试里作为客户端检查互通 | 主流 Agent（Claude、Codex 等）都支持。只用到 MCP 的工具部分，自己实现不到 300 行，比链接 rmcp 的服务层加 tokio 小约 1.4 MiB | 自定义协议；在应用里链接 rmcp（体积） |
| 插件 | 声明式 WGSL 插件 + 稳定 C ABI 原生插件（libloading 加载）+ JavaScript 脚本插件（见第 14 节） | 性能最好的路径零开销；ABI 稳定，插件不随宿主重新编译 | 只用 Rust ABI（不稳定）、只用 WASM（GPU 效果做不了零拷贝） |

**风险最大的决定是界面用 egui。** 如果到 M1 发现做不出 AE/Ai 级别的观感，或者中文输入法体验不达标，由 `ui/shell` 工作流提出替换方案。为了让替换的代价可控，界面 crate 只负责显示和交互，不保存业务状态，也不直接改数据（见第 2 节原则 1）。

## 2. 七条总原则

1. **一切修改都是命令（Command）。** 界面、快捷键、Agent、脚本、导入器、协同同步，都只能通过 `bae-model` 的命令修改工程。命令可撤销、可序列化、带作者信息。这样撤销、协同、历史、Agent 能力、宏录制天然一致。
2. **界面能做的，Agent 都能做。** 命令只能定义在不依赖界面和 GPU 的 crate 里（例如剪辑命令放在 `bae-edit`，不能放在 `bae-ui-edit`）。界面 crate 只调用命令，不定义命令。
3. **帧留在 GPU 上。** 素材解码成 GPU 纹理后，合成、效果、色彩转换、显示都在 GPU 上进行。只有导出编码、缩略图和给 Agent 的截图才回读到 CPU。
4. **默认轻量。** 不打包大型运行时；可选能力（FFmpeg、额外 LUT、示例素材）按需下载。每个新依赖都要在 PR 里写明 release 体积增加了多少。
5. **沿用 AE/Ai 的习惯。** 术语、面板、快捷键、默认值（例如 AE 默认缓动影响力 33.33%）都和 AE/Ai 保持一致。中文术语使用 Adobe 官方中文版的译名，统一记录在 `docs/glossary.md`。
6. **性能优先于兼容。** 兼容层（AE 插件、外部格式、进程外插件）只在被用到时才付出代价，不能拖慢核心路径。和性能冲突的兼容需求一律往后放。
7. **插件是核心的一部分。** 内置效果、导入导出器、命令、面板都通过同一套插件注册接口接入（见第 14 节）。第三方插件和内置功能走同样的路径，没有"二等公民"。

## 3. 模块关系

```
                     apps/bae（桌面应用）→ bae-shell（外壳：窗口、文件、协作、组装）
     ┌──────────────┬──────────────┼──────────────┬───────────────┬──────────────────┐
 bae-ui-motion  bae-ui-design  bae-ui-edit   bae-agent (MCP)  bae-interop-ae / bae-interop-ai
     │              │              │              │               │
     └──────┬───────┴──────┬───────┘              │               │
         bae-ui（外壳、停靠、主题、快捷键、通用控件）  │               │
            │                                     │               │
            ▼                                     ▼               ▼
  ══════════════════════ 命令总线：Command / CommandRegistry ══════════════════════
     领域命令：bae-motion（动效）  bae-storyboard（分镜/设计）  bae-edit（剪辑）
            │
         bae-model（Stage / Sublayer / Prim / Attribute / 撤销 / 工程文件）
            │                         │
         bae-anim（关键帧求值、表达式）  bae-sync（CRDT 同步、在线状态、历史）──► services/bae-hub（NAS）
            │
         bae-render（渲染图、合成、缓存）
            ├── bae-vector / bae-text（Vello 矢量、排版）
            ├── bae-effects（WGSL 效果库）
            ├── bae-color（色彩管理）
            └── bae-media（解码、编码、图像格式）
         bae-gpu（wgpu 设备、表面、能力检测）    bae-platform（路径、日志、崩溃、单实例）
```

依赖规则：

- 依赖只能向下。界面依赖模型和渲染；渲染不依赖界面；模型不依赖渲染和 GPU。
- `bae-model`、`bae-anim`、`bae-sync` 以及各领域命令 crate，必须能在没有 GPU、没有窗口的环境（服务器、CI、将来的移动端）下编译运行。
- `apps/bae` 只有入口，组装在 `bae-shell` 里。每个功能 crate 是一个应用模块（`AppModule`），在 `build(&mut AppBuilder)` 里注册命令、面板、工作区、导入器等，这样多人开发时不会一直冲突同一个文件。
- 这些注册表同时也是插件宿主（`bae-plugin`）的注册目标：第三方插件在运行时注册到同一批注册表里，可以加载和卸载。内部的"应用模块"和面向用户的"插件"是两个概念，代码命名不要混用。

## 4. 工程数据模型（USD 式分层）

借用 USD 的概念，但自己实现（OpenUSD 太大，不引入）。

### 4.1 概念

| 概念 | 含义 | 在 AE/Ai 里大致对应 |
|---|---|---|
| Stage | 打开的工程，所有工程层合成后的结果 | 整个工程 |
| Sublayer（工程层） | 一组"意见"（opinion）的集合，是可以单独保存、单独同步的单元 | 无 |
| Layer Stack | 工程层的强弱顺序，强层的意见覆盖弱层 | 无 |
| Edit Target | 当前的编辑写进哪个工程层 | 无 |
| Prim | 工程里的节点，用路径定位，例如 `/comps/main/layers/title` | 合成、图层、画板、分镜格、序列、素材 |
| Attribute | Prim 上的属性：静态值、关键帧曲线或表达式 | 位置、不透明度、填充颜色…… |
| Reference | 一个 Prim 引用另一个 Prim，可以跨工程文件 | 预合成、链接的 Ai 文件 |

**命名约定：** AE 的"图层（Layer）"在我们的模型里是一种 Prim，类型名 `Layer`。USD 意义上的层统一叫 **Sublayer**，界面上叫"工程层"。代码和文档都按这个区分，不要混用。

### 4.2 Prim 类型（初版，由 `core/doc-model` 定稿）

- `Project`、`Folder`
- `Comp`：合成，包含尺寸、帧率、时长、背景色、工作区范围
- `Layer`：合成里的图层，种类有 `Shape | Text | Solid | Footage | Null | Camera | Light | Adjustment | PreComp | Audio`
- 形状内容：`ShapeGroup`、`Path`、`Fill`、`Stroke`、`GradientFill` 以及各种形状操作器，同时对齐 AE 形状图层和 Ai 的路径模型
- `Mask`、`Effect`：图层下的子 Prim，带参数属性
- `Artboard`：画板，Ai 风格的静态矢量画面，可以被合成引用
- `Board` / `Panel`：分镜表 / 分镜格（画面引用、时长、台词、动作、镜头说明）
- `Shot`：镜头，把分镜格、动效合成、剪辑片段串起来的 ID
- `Sequence` / `Track` / `Clip`：剪辑序列
- `Asset`：素材，包含文件引用、元数据、色彩空间、代理

### 4.3 一个工程的层叠示例

```
强 ┌ session            本机临时状态（预览开关、独奏），不保存
   │ agent/claude-01    Agent 的提案层，等人审核
   │ anim/shot010       动效 A 的层
   │ anim/shot020       动效 B 的层
   │ edit               剪辑的层
   │ storyboard         分镜的层
   │ design/assets      设计资产（角色、Logo，来自 Ai）
弱 └ root               工程设置
```

- 每个人默认编辑自己岗位的层。同一层也可以多人同时编辑，由 CRDT 合并。
- 界面上每个属性都能显示"这个值来自哪一层"，也可以把覆盖下推、合并到更弱的层（类似 USD 的 flatten）。
- 设计师在 `design/assets` 层改了角色，引用这个角色的所有动效合成实时更新。

### 4.4 时间

- 统一用整数时间单位 flicks（1 秒 = 705,600,000），所有常见帧率（23.976、24、25、29.97、30、50、59.94、60、120）的每一帧都能被整除表示，不会有浮点误差。
- 界面显示时按合成帧率换算成帧号或时码，与 AE 一致。

### 4.5 命令与事件

- `Op`：最小的修改单元，如 SetAttr、SetKeyframe、RemoveKeyframe、CreatePrim、DeletePrim、MovePrim、Reorder、SetReference。可以序列化成 JSON。
- `Command`：有名字、有参数 JSON Schema、会做参数校验，执行后产生一组 Op，作为一个撤销单元；带 `author`（用户或 Agent 的 ID）。
- `CommandRegistry`：所有命令都注册在这里。`bae-agent` 直接把它暴露成 MCP 工具；菜单和快捷键也绑定到命令 ID。
- 撤销按作者区分：只撤销自己的修改，不撤销协作者的修改。
- `StageEvent`：每次修改后发出，包含受影响的 Prim 路径和时间范围，渲染缓存据此精确失效。

### 4.6 工程文件格式（单个文件）

```
MyFilm.bae                              一个 zip
  project.json                          工程清单：层叠顺序、工程设置、格式版本
  sublayers/
    root.loro                           每个工程层一个 Loro 快照（二进制）
    anim-shot010.loro
  history.loro、branches/               命名版本和分支
  assets/、fonts/                       放进工程里的素材和字体（可选；也可以只引用外部路径）
.MyFilm.bae-team/                       有人打开着时才有的隐藏文件夹：每个人追加写的增量日志、在线状态
```

- 工程就是一个文件：双击打开，拷贝、备份、发给别人都只管这一个（用户 12-22 定；以前的 `.bae` 是目录，访达和资源管理器里点进去是一堆文件）。
- 增量同步仍然只传改动的部分：打开期间的修改写在旁边的隐藏文件夹里，最后一个人关闭时写进文件，隐藏文件夹随之删掉（`docs/spec/sync.md` 4.10）。
- 旧的 `.bae` 目录照常能打开、能一起编辑，第一次保存时（没有别人开着）变成一个文件。
- `bae export-json` 可以把任意工程层导出成可读的 JSON，用于调试、对比差异和给 Agent 阅读。
- `.baez` 是同样的文件，区别是素材都在里面，用于交接和归档（见第 16 节）。
- 素材引用同时记录相对路径、原始绝对路径和文件指纹（见第 16 节）。
- 插件定义的效果、图层类型等数据带插件 ID 和版本。插件缺失时保留原始数据并显示占位，重新装上插件或导回 AE 时不丢失任何参数。

## 5. 渲染管线

```
Stage ──► bae-anim 在时间 t 求值 ──► EvaluatedComp（这一帧所有图层的最终变换和参数）
      ──► bae-render 构建渲染图（图层、预合成、效果、调整图层、遮罩、轨道遮罩、混合模式、运动模糊；
          每个图层按 AE 的顺序：源 → 蒙版 → 效果从上到下 → 变换 → 轨道遮罩 / 混合）
      ──► GPU 执行（Vello 矢量 / 纹理采样 / WGSL 效果 / 色彩变换）
      ──► 显示到视口，或交给编码器导出
```

- 工作缓冲默认 RGBA16F（半精度浮点），可选 32 位浮点；8 位只用于显示和导出。
- 缓存键是 (Prim, 时间, 参数哈希)，由 StageEvent 精确失效。查看器支持自动、全、半、三分之一、四分之一和自定义横纵步长。渲染图的 ROI 以当前网格的纹素为单位，图层位置、变换和显示区域始终以合成或图层的原始像素为单位。独立横纵步长在 GPU 显示转换时按预乘覆盖率采样，两个步长都进入查看器缓存键。
- 渲染、界面和命令通过 `bae_model::effect::effects_in_comp_space` 判断效果坐标系。MCP 的 `prim_get` 返回 `point_space`，脚本的效果组提供 `pointSpace`。形状和文字为 `composition`，其他图层为 `layer`。蒙版顶点始终保存在图层坐标系里，查看器和效果读取时再投影。
- 文字和形状先按图层与父级的变换连续栅格化，再应用效果。内置效果和插件都以合成左上角为原点、合成尺寸为图层大小，点参数使用原始合成像素。残影等读取其他时刻的效果使用那个时刻的变换。局部滤镜可以省去透明外边距，仍以合成坐标工作。重复边缘像素时，图形边界不包括栅格化预留的透明像素。图层样式、轨道遮罩、不透明度和混合仍在效果之后处理。
- **与 AE 结果一致：** 同时支持 AE 默认的非线性混合和"线性化工作空间"两种模式，否则导入的 AE 工程颜色会对不上。
- 导出时 GPU→CPU 回读使用异步双缓冲，不阻塞渲染。
- 无窗口渲染：`bae render <工程> --comp main`，用于 CI、Agent 和渲染农场。

## 6. 色彩管理

- 工作空间：sRGB（非线性，兼容 AE 默认）、线性 sRGB、ACEScg、线性 Rec.2020、Display P3。
- 素材输入色彩空间：自动识别，也可以手动指定。常见 Log 曲线（S-Log3、LogC3/4、V-Log、Canon Log 等）分批支持。
- 显示：读取系统的显示器色彩空间；HDR 预览支持 macOS EDR 和 Windows Advanced Color。
- OCIO：读取 OCIO 配置的常用子集（矩阵、传递函数、1D/3D LUT、ACES 内置变换），在 GPU 上执行，不链接 OpenColorIO 库。
- 界面上显示的颜色（如拾色器）也要经过显示变换，保证看到的颜色一致。

## 7. 协同与版本管理

### 两种协同模式

1. **共享目录模式（不需要服务器）。** 工程目录放在 NAS 的 SMB/NFS 共享上。每个客户端只往自己的 `updates/<sublayer>/<client-id>.log` 追加增量，读取别人的日志后合并；CRDT 保证不会冲突。监听文件变化，同时用轮询兜底（SMB 的变更通知不可靠）。延迟在秒级。
2. **Hub 模式（实时）。** `services/bae-hub` 运行在 NAS 或服务器上（Docker）。客户端通过 WebSocket 同步增量和在线状态（谁在线、谁选中了什么、播放头在哪）。延迟在毫秒级。Hub 同时负责素材存储（内容寻址、去重、断点续传）、历史快照，以及可选的代理生成。

两种模式使用同一套同步协议。Hub 不可用时可以退回共享目录模式。

### 版本

- 自动历史：每个命令都是 CRDT 里的一次修改，可以回到任意时刻。
- 命名版本（Checkpoint）：记录所有工程层的版本向量，例如"给客户的第 1 版"。
- 分支：从某个版本分出一条线（例如客户修改的 A/B 方案），之后可以合并回来。
- 差异：按 Prim 列出改了什么、谁改的，并在时间轴上标出来。
- 锁（可选，仅作提示）：可以声明"我在改这个合成"，其他人会看到提示，但不会被强制阻止。

### 素材

- 素材按内容哈希存储，同一个素材整个团队只存一份。
- 远程素材在本地有缓存（LRU，大小可设）；大视频自动用代理预览。

## 8. 界面

- egui + egui_dock：所有面板都能停靠、拖动、组合成标签组，与 AE 一致。
- 工作区预设（用户可以自定义并保存）：
  - **分镜**（Ai 式）：左边工具栏，中间画板/分镜格画布，右边图层、属性、外观、对齐面板，下方分镜条。
  - **动效**（AE 式）：左边项目面板，中间合成查看器，下方时间轴（图层开关列、父级、属性展开、图表编辑器），右边效果和预设、效果控件、字符、段落面板。
  - **剪辑**：源监视器和节目监视器，下方多轨序列。
  - **审阅**：大播放器、批注、版本对比。
  - **Agent**：Agent 的对话和活动记录、提案审核。
- 快捷键按工作区切换：动效工作区用 AE 键位（U、P/S/R/T、J/K、Alt+[ / ] 等），分镜工作区用 Ai 键位（V、A、P、Shift+M 等）。
- 主题：默认深灰色，色值、字号、间距贴近 AE/Ai；图标自己绘制。
- 中英文界面。中文术语按 Adobe 官方中文版译名。
- 不内置中文字体（体积太大），界面使用系统字体（苹方、微软雅黑）。

### 界面流畅优先

界面线程只做输入和绘制，不等渲染、解码、表达式求值、缓存、磁盘或网络。每一帧都要在一次刷新（60 Hz 下约 16 毫秒）内画完，工程再大也一样：

- 渲染、解码、预读和缓存放在后台线程，界面只取已经做好的结果。预览跟不上时降分辨率或跳帧，不让界面等。
- 面板里由工程算出来的东西（时间轴的行、属性树、菜单状态、快捷键文字）按依赖缓存，只在工程版本或相关界面状态变化时重算，不要每帧从头遍历全部图层。
- 后台线程读工程时不要长时间占着工程的锁。需要整份工程时，从后台自己的副本里取，界面线程只交出文档句柄和版本号。
- 首次使用才编译或加载的东西（着色器、字体、解码器）放到后台预热，第一次用到时界面不等。用户以后才可能用到的（跟踪、内容识别填充、全部效果的着色器）排在后面，播放和拖动时让路（`WarmUp::waits`、`warm_up::give_way`）。
- 新面板、新功能都要在重工程上量过界面帧时间：`apps/bae` 验收里的 `ui_frame_times_on_a_heavy_project`（200 个图层，含视频、文字、形状、效果和表达式），量拖时间指针、滚动、点选、菜单、拖动图层、方向键微移、撤销和展开属性的 p50/p99。

## 9. AE / Ai 互转

### After Effects

- **导入主路径：** 在 AE 里运行的 ExtendScript 导出脚本（`bridges/ae/`）把工程导出成 BAE 交换格式（JSON + 收集的素材）。ExtendScript 在所有 AE 版本都能用。
- **没有 AE 时：** 直接读取 .aep（RIFX 二进制，靠逆向资料，只读，尽力而为）。
- **导出回 AE：** 生成 .jsx 脚本，在 AE 里运行即可重建工程（最可靠）。之后再评估直接写 .aepx（AE 的 XML 工程格式）。
- **Lottie**（bodymovin JSON）导入导出，作为公开、有文档的通道。
- 维护一张"AE 功能 → BAE 支持程度"的对照表：`docs/interop/ae-mapping.md`。

### Illustrator

- .ai 文件默认内嵌 PDF（"创建 PDF 兼容文件"默认开启）：解析 PDF 得到路径、填充、描边、渐变、文字和画板。
- 在 Ai 里运行的导出脚本（`bridges/ai/`）可以拿到更完整的信息：图层名、编组、画板名、外观。
- **剪贴板：** 在 Ai 里复制，在 BAE 里粘贴，得到可编辑的矢量（读取剪贴板里的 PDF/SVG 数据）。
- 导出：SVG、PDF（Ai 能直接以可编辑矢量打开），以及导回 Ai 的 .jsx 重建脚本。

## 10. Agent 接入

- `bae-agent` 内置 MCP 服务器：
  - stdio：本地 Agent 直接启动 `bae mcp`。
  - Streamable HTTP：连接正在运行的桌面应用或 Hub。
- MCP 工具由 CommandRegistry 自动生成（名字、描述、参数 Schema 都来自命令定义），另外提供查询和视觉类工具：
  - `stage.describe`：给 Agent 看的工程摘要
  - `prim.get`、`prim.find`、`selection.get`
  - `render.frame`：返回 PNG，让 Agent 看到画面
  - `render.contact_sheet`：多帧缩略图拼成一张图，用来检查动画节奏
- Agent 作为协作者加入工程：有名字和在线状态；默认写入自己的提案层 `agent/<name>`，用户在 Agent 工作区里逐条接受、拒绝，或者整体合并。
- 权限分三级：只读 / 只写自己的层 / 可写任意层。另有渲染预算和速率限制，所有操作都有审计记录。
- 无界面模式 `bae --headless`，用于批处理和 CI。
- 操作规范写在 `docs/agent-guide/`，同时打包成 Agent Skill（`skills/bae-animation/`）；MCP 服务器的 instructions 里放精简版。

## 11. 体积预算与性能基准

### 体积预算

| 项目 | 上限 |
|---|---|
| macOS arm64 应用包（解压后） | 40 MB |
| Windows x64 程序及依赖（解压后） | 52 MB（2026-11-23 从 40 MB 调整，要装得下 50 MB 的可执行文件） |
| 安装包（压缩后） | 20 MB |
| bae-hub 二进制 | 15 MB |
| M0 阶段应用本体 | 15 MB |
| M1 起应用本体（可执行文件） | 30 MB（2026-11-20 调整：模型、MCP、界面、音频、渲染陆续接入；上面的应用包和安装包上限不变） |
| M1 和 0.0.1 期间应用本体（可执行文件） | 32 MB（2026-11-21 临时放宽，见下面的说明；已被下一行取代） |
| 0.0.1 之后应用本体（可执行文件） | Windows 50 MB，macOS 38 MB（2026-11-23 用户放宽，见下面的说明） |

- release 配置：`lto = "fat"`、`codegen-units = 1`、`strip = true`；性能热点 crate 用 `opt-level = 3`，界面等冷 crate 可以单独设成 `opt-level = "s"`。
- 不打包：Chromium/CEF、Node.js、Qt、FFmpeg、OpenColorIO、OpenUSD、中文字体。
- **2026-12-02 用户决定支持 AE 的 CEP 扩展面板**（“CEP 也要支持吧……让 bae 能用上很多 ae 用户常用的 ae 插件和脚本”）。CEP 面板用操作系统自带的 WebView：macOS 用 WKWebView，Windows 用 WebView2（Win10/11 自带的 Evergreen 运行时）。可以用 `wry` 这一层封装，但不打包任何浏览器内核。WebView 只在用户打开 CEP 面板时创建，启动和不用 CEP 的用户不受影响。视口、时间轴等主体界面仍然是 egui。
  - `evalScript` 走 `bae-script` 的 ExtendScript 引擎。
  - 面板常用的 Node 内置模块（fs、path、os、child_process、events、buffer、stream、zlib 等）由一层小的兼容脚本提供，文件和进程操作经 IPC 交给 Rust，不带 Node.js 运行时。
  - 体积增量照上面 0.3 MiB 的规矩写明。
- CI 在每个 PR 上输出体积报告，超出预算直接失败。提高预算需要单独的 PR 并说明理由。
- **单个 PR 让可执行文件增加超过 0.3 MiB 时**（任一平台，以 CI 的体积报告为准，和目标分支比），PR 描述里要写明为什么需要这么多，以及已经做过哪些去浪费的措施（去掉重复依赖和没用到的 feature、冷路径 crate 用 `opt-level = "s"`、数据压缩后嵌入、用系统已有的库代替新依赖等）。
- **2026-11-21 的临时放宽（30 → 32 MB）**：体积清理（#89）、改用系统字体（#149）都已做完，这一轮的 PR 也都用了冷路径 `opt-level = "s"`、压缩嵌入数据、不加依赖。剩下的增长来自真实的新功能：AE 一致性 P0（首选项、工具、图表编辑器、菜单、对话框、蒙版）和效果库接入，预计合完约 30.3–31 MB。当时计划只在 M1 和 0.0.1 期间有效，0.0.1 之后做 `panic = "abort"` 回到 30 MB 以下；这个计划已被下面 2026-11-23 的决定取代。
- **2026-11-23 的放宽（Windows 32 → 50 MB，macOS 32 → 38 MB）**：用户原话：“可以进一步放宽，放进 50M 先，但是也不代表你们可以浪费体积”。macOS 的可执行文件一直约是 Windows 的 0.75 倍（MSVC 的 unwind 表更大；0.0.1：macOS 23.31 MB，Windows 31.07 MB），按这个比例给 38 MB，免得 macOS 先于 Windows 卡住，同时仍在 macOS 应用包 40 MB 以内。这是上限，不是目标，不浪费的规矩照旧：单个 PR 增加超过 0.3 MiB 要写明理由和去掉了哪些浪费（上一条）；PR 照常报 `cargo xtask size` 的结果；`panic = "abort"`（Windows 约 -7.1 MB，macOS 约 -3.2 MB，前提见 `docs/spec/dependencies.md` 第 9 节）和按 `cargo bloat` 清理大块仍在 0.0.1 之后的队列里，做完后按实测重新评估预算。
- **2026-12-02 做完 `panic = "abort"`**（加上 bae-interop-ae、bae-package、bae-sync 改用 `opt-level = "s"`）：Windows `bae.exe` 约 52.5 → 35.5 MiB（本机 cargo-xwin 前后对比，期间 dev 还合进了新功能；CI 用 MSVC 链接，通常再小约 1.3 MiB），macOS 约 37.1 → 30.4 MiB。panic hook 在进程结束前先写崩溃报告，再把打开的工程另存一份恢复副本（`crates/bae-shell/src/emergency.rs`，放在自动保存文件夹，名为“<工程名> crash recovery.bae”）；处理外部数据的线程启动、网络长度等改成返回错误；原生插件仍是单独的二进制，用自己的 `panic = "unwind"`。CI 用 `BAE_DEBUG_PANIC` 在两个平台的 release 程序上各验证一次。预算上限（Windows 50 MB、macOS 38 MB）不变。

- **2026-12-20 体积清理**（macOS 离 38 MiB 上限只剩约 0.5 MiB；上限不变，分几个 PR，每个一类措施，数字以 CI 的 `packages_only` 运行为准）。第一批，没有取舍的：脚本宿主 JS 和效果着色器共用的 WGSL 文件只嵌一份；bae-cep 改用已经链接的 sha1 / sha2 0.11；冷路径（ExtendScript 引擎、版本历史面板、winit、AccessKit、symphonia）用 `opt-level = "s"`（bae-interop-ai 和 bae-interop-psd 用 `"s"` 反而变大，没加）。同一基线上 macOS 39,389,408 → 38,663,216 字节（37.56 → 36.87 MiB），Windows 46,117,376 → 45,299,200 字节（43.98 → 43.20 MiB）。后面三批（#1153、#1157、#1162）：嵌入的 WGSL 去掉注释和缩进（vello 的着色器一起）；`apps/bae` 本身用 `opt-level = "s"`，覆盖表里另写 `strip = true`（给可执行文件自己的包写覆盖会把 strip 复位）；嵌入的 JS 压缩后存放，`bae_ui::dialog` 的布局只编译一份。四批合入后，dev `92e6b809c` 上 macOS 35,774,816 字节（34.12 MiB），Windows 42,172,416 字节（40.22 MiB）；比清理开始时的 dev `781a4dccb`（macOS 39,174,144 字节 37.36 MiB，Windows 45,888,512 字节 43.76 MiB）分别少 3.24 MiB 和 3.54 MiB，其间 dev 还合入了新功能。量过的取舍写在 `docs/perf.md`：`apps/bae` 用 `"s"` 后界面帧时间多 0–5%，symphonia 用 `"s"` 后整段解码 AAC 慢约 8%。没做的：exr 的两张零表（只能改第三方源码，已提给上游）、release 去掉 debug 日志、命令参数 schema 改成构建时生成。以后每个 PR 的体积仍按上面的规则看：以 CI 的体积报告为准，单个 PR 增加超过 0.3 MiB 要写理由和已经去掉的浪费。
- **2026-12-22 macOS 38 → 40 MiB**（应用包 40 → 42 MiB，只在报告里提示；Windows 上限不变）：0.2 的功能合完后 macOS 是 37.73 MiB（本机 `cargo xtask size`），离上限 0.27 MiB，发布前的修复可能让打包直接失败。从 12-20 清理完的 34.12 MiB 起多了 3.6 MiB。其间合进来的大功能（没有逐项量过各占多少）：操控、绘画、基本图形、摄像机跟踪和 Roto 重写、自绘插件控件、`.aep` 的 71 种素材格式等；没有加新的运行时。38 MiB 当时是按“macOS 约为 Windows 的 0.75 倍”折算的，现在实际是 0.85 倍（37.73 / 44.45 MiB）；40 MiB 仍在用户给的 50 MB 以内。这仍是上限，不是目标：0.2 之后按 `cargo bloat` 再清一轮（12-20 那轮四批省了 3.24 MiB），新加的冷路径 crate 用 `opt-level = "s"`。
- **2026-12-23 macOS 40 → 42 MiB**（应用包 42 → 44 MiB，只在报告里提示；Windows 上限不变）：`apps/bae` 从 `opt-level = "s"` 改成 2。`lto = "fat"` 时，各个 crate 先不做循环的向量化，留到链接时把整个程序一起优化，用的是可执行文件自己那个包的级别。12-20 改成 `"s"` 以后，**所有** crate 的热点循环都没有用上向量指令，不只是界面；0.2.0 也是这样发布的。当时只量了界面的帧时间（多 0–5%），没有量导出和解码。改成 2 以后约多 1.4 MiB，每帧的处理器用时：4K EXR 序列少 17%，200 个文字图层少 10%，200 个预合成少 12%（和 0.2.0 比，M6）。3 和 2 一样快，再大 1 MiB。标了 `"s"` 的冷路径 crate 不变，它们的函数仍按体积优化。以后调这个级别，要同时量导出、解码和播放。

### 性能基准（由 `render/compositor` 建立，CI 记录趋势）

- **B1 动效图形：** 1080p30，10 秒，50 个形状图层 + 10 个文字图层 + 模糊和发光。
- **B2 素材合成：** 4K ProRes 素材 + 调色 + 遮罩。
- **B3 压力测试：** 500 个图层，多层预合成嵌套。
- 指标：预览帧率、最终渲染耗时（与 AE 同机对比）、显存占用、冷启动时间。参考硬件：Apple M1 和 RTX 3060 级别的 Windows 机器。

## 12. 平台

- macOS 12 及以上，Apple Silicon 优先，兼容 Intel。按架构分别打包，不做 universal 包（体积会翻倍）。
- Windows 10 21H2 及以上 / Windows 11，x64，D3D12。D3D12 的着色器编译器固定用 FXC（Windows 自带的 `d3dcompiler_47.dll`，`bae_gpu::dx12_compiler`），不用 wgpu 默认的 `Auto`：`Auto` 会加载 `PATH` 上第一个 `dxcompiler.dll`，别的软件装的旧版 DXC 会在编译时让进程崩溃（0xc000001d）。`WGPU_DX12_COMPILER` 仍可覆盖，用于测试。随应用发布 DXC 会增加安装包体积，以后按着色器性能需要再评估。
- 将来的 iOS/Android：`bae-model`、`bae-anim`、`bae-sync`、`bae-render`、`bae-color` 不能依赖桌面专属 API。平台相关代码只能放在 `bae-platform`、`bae-gpu` 和 `bae-media` 的平台模块里。

## 13. 目录结构

```
apps/bae/                桌面应用入口、图标和版本信息
apps/bai/ apps/bpr/ apps/bps/   BAI、BPR、BPS 单独打开时的入口
crates/
  bae-shell/             桌面程序共用的外壳：窗口、菜单、文件、文档和协作、历史、MCP、首选项；也在这里组装各模块
  bae-platform/          路径、日志、崩溃、单实例、命令行
  bae-gpu/               wgpu 设备、表面、能力检测
  bae-model/             Stage / Sublayer / Prim / 命令 / 撤销 / 工程文件
  bae-anim/              关键帧求值、表达式
  bae-render/            渲染图、合成、缓存、效果框架
  bae-vector/ bae-text/  矢量与文字
  bae-color/             色彩管理
  bae-effects/           内置效果
  bae-media/             媒体编解码
  bae-sync/              协同同步、历史
  bae-motion/            动效领域命令（预合成、关键帧助手……）
  bae-storyboard/        分镜/设计领域命令
  bae-edit/              剪辑领域命令
  bae-catalog/           AE 的菜单命令、快捷键和效果清单，各对应哪个动作
  bae-host/              打开和存盘、出错时怎么说；有没有窗口的程序都用它
  bae-update/            自己更新：查新版、下载、验签名、换文件、退回旧版
  bae-delta/             差分包：从装着的旧版拼出新版，逐个文件核对；做差分包的部分只给 xtask 用
  bae-import/            认素材：一个文件是什么、多大、多长、有没有 Alpha
  bae-actions/           请求应用做的事：执行命令、选文件；有没有界面都用它
  bae-i18n/              中英文对照表，有没有界面都用它
  bae-ui/                界面外壳、主题、通用控件、快捷键
  bae-ui-motion/ bae-ui-design/ bae-ui-edit/   三个工作区的界面
  bae-ui-panels/      几个工作区共用的面板；工种自己的事由各工种回答（项目面板：ProjectSide、ItemKind）
  bae-interop-ae/ bae-interop-ai/              AE / Ai 互转
  bae-agent/             MCP 服务器与 Agent 会话
  bae-plugin/            插件宿主：清单、发现、加载、注册、能力协商
  bae-plugin-sdk/        给插件作者的 Rust SDK（封装稳定 C ABI）
  bae-package/           工程打包、素材收集、视频裁片
  bae-aex-host/          （预留）AE 插件兼容层，现阶段只有设计和接口
sdk/c/                   插件 C ABI 头文件 bae_plugin.h 与示例
plugins/                 官方示例插件
services/bae-hub/        协作服务
bridges/ae/ bridges/ai/  在 AE / Ai 里运行的 ExtendScript 脚本
deploy/                  Docker 与 NAS 部署
docs/                    文档；docs/workstreams/ 是各工作流的任务书；docs/plugins/ 是插件开发文档
skills/                  打包给 Agent 的操作规范
tools/ xtask/            构建、体积检查、基准等工具
```

## 14. 插件体系

目标：内置功能和第三方功能走同一套扩展接口；性能敏感的插件没有额外开销。

### 插件能扩展什么

- 效果、生成器、转场（参数定义 + GPU 或 CPU 实现）
- 形状操作器、文字选择器（后续）
- 导入器、导出器、编解码器
- 命令：自动出现在菜单、快捷键设置和 Agent 的 MCP 工具里
- 面板和工作区（界面插件）
- 表达式函数库
- 自动化脚本

### 三种实现形态

| 形态 | 内容 | 适合 | 性能 |
|---|---|---|---|
| 声明式 GPU 插件（首选） | 清单 + WGSL 着色器 + 参数定义，不执行任意本地代码 | 大部分效果、生成器、转场 | 与内置效果完全同一条路径，零额外开销；跨平台、安全 |
| 原生插件 | 动态库（.dylib / .dll），通过稳定的 C ABI（`sdk/c/bae_plugin.h`，`bae-plugin-sdk` 提供 Rust 封装）接入 | CPU 计算、复杂逻辑、编解码、导入导出、需要原生 GPU 互操作的效果 | 进程内直接调用；可以拿到原生 Metal / D3D12 设备和纹理句柄，零拷贝 |
| 脚本插件 | JavaScript（QuickJS，与表达式引擎共用），API 尽量对齐 AE 脚本（ExtendScript）的对象模型 | 自动化、批处理、简单面板 | 不进入逐帧渲染路径 |

WASM 作为沙箱化的跨平台 CPU 插件形态，后续再评估。

### 关键约定

- **清单**（`bae-plugin.toml`）：插件 ID、版本、SDK/ABI 版本、类型、入口、需要的权限、支持的平台。
- **ABI 稳定**：C ABI 采用"套件（suite）+ 版本号 + 能力协商"的方式（与 AE 的 PICA suite、OpenFX 的思路一致）。新功能加新套件，旧插件不需要重新编译。
- **内置功能也是插件**：内置效果、导入导出器通过同一注册接口注册，保证接口够用。
- **渲染调度**：效果插件在渲染图里与内置节点同等调度。参数控制类效果可声明没有像素输出，保留表达式和界面所需的注册信息，渲染图跳过该节点。图层参数可在当前合成帧请求同一合成的源图层纹理，取样在图层空间进行。路径类效果可声明读取图层原始蒙版路径，依赖历史参数的效果可声明求值时间。渲染图用对应输入生成缓存键。插件要声明：需要的输入区域（ROI）、是否线程安全、是否支持 GPU、支持哪些位深。不线程安全的插件由宿主串行调用。
- **稳定性**：betterAfterEffects 默认在独立的 `bae plugin runner` 进程运行原生插件，通过共享内存传帧。随应用安装或来自系统目录的插件可在清单中指定 `in-process`。用户也可显式信任某个插件并允许它在进程内运行。进程内插件崩溃会影响主程序。见插件规格决策 D16。
- **运行时加载**：注册表支持在启动后加载和卸载插件，不需要重启应用。
- **分发**：`.baeplugin`（zip）包；插件目录分用户级、系统级、工程内三级。签名、插件市场以后再定。
- **文档**：`docs/plugins/`（开发指南、API 参考、示例插件）。
- **许可**：插件是否开源、采用什么许可、接口规范的最终形式，暂未确定。

## 15. AE 插件兼容（预留）

现阶段只做架构预留和调研，不要求首版运行 AE 插件。下表从 AE 效果插件（Windows .aex、macOS .plugin）需要宿主提供的能力，倒推我们现在就要留好的设计：

| AE 插件需要的能力 | 我们预留的设计 |
|---|---|
| 入口函数 `EffectMain(cmd, in_data, out_data, params, output, extra)`，按命令选择器调用（ABOUT、GLOBAL_SETUP、PARAMS_SETUP、SEQUENCE_SETUP / RESETUP / FLATTEN / SETDOWN、RENDER、SMART_PRE_RENDER / SMART_RENDER、USER_CHANGED_PARAM、UPDATE_PARAMS_UI、EVENT、GPU_DEVICE_SETUP、SMART_RENDER_GPU 等） | 我们效果接口的生命周期（全局初始化、实例创建、参数定义、预渲染 / 渲染、参数变化回调、状态序列化、销毁）与之一一对应，将来的 `bae-aex-host` 只做翻译 |
| 参数类型：滑块、浮点滑块、角度、复选框、颜色、点、3D 点、弹出菜单、图层、参数组、任意数据、路径（遮罩引用）、按钮 | `bae-model` 的效果参数类型是 AE 参数类型的超集；参数有稳定的数字 ID（对应 AE 的 disk ID）；支持"任意数据"二进制参数；支持参数标志（隐藏、禁用、监视变化、不可动画等） |
| 像素格式：ARGB 8 位、16 位（取值 0–32768）、32 位浮点；预乘 alpha；行跨度 | 渲染图支持"CPU 节点"：GPU 纹理与 CPU 缓冲区之间的异步转换，包括通道顺序、位深、取值范围和预乘方式 |
| SmartFX：预渲染阶段声明需要的输入区域，渲染阶段按需取输入 | 渲染图本身就按"请求区域（ROI）→ 结果区域"协商，可以直接映射 |
| 在任意时间取其他图层的画面（图层参数 checkout） | 效果可以声明对其他图层、其他时间的依赖，渲染图负责调度 |
| 序列数据（sequence data）随工程保存 | 效果实例有一个不透明的状态数据槽，存进工程层，随协同同步 |
| 降采样因子、像素宽高比、时间（time / time_step / time_scale） | 渲染请求携带这些信息；时间可以从 flicks 精确换算 |
| 多帧渲染（MFR）的线程安全声明 | 插件声明线程安全性，不安全的插件串行调用 |
| GPU 渲染（Metal、DirectX 12、CUDA、OpenCL） | 通过 wgpu-hal 暴露原生 Metal / D3D12 设备和纹理句柄 |
| 自定义界面（效果控件面板里的自绘控件、合成查看器里的手柄，Drawbot） | 效果控件面板预留"自定义绘制区域"接口；合成查看器预留插件叠加层和鼠标事件 |
| AEGP 通用插件（菜单、面板、访问和修改工程） | 映射到命令系统和脚本 API。范围最大，最后考虑 |
| 平台：Windows 的 .aex 是 DLL；macOS 的 .plugin 是 bundle，Apple Silicon 上需要原生 arm64 版本 | 兼容层按平台分别实现 |

原则：

- 兼容层是可选模块，只在工程用到 AE 插件时加载，不影响核心性能。CPU 往返的性能损失只发生在该插件节点上。
- AE 插件优先考虑进程外运行，避免插件崩溃带走整个应用。
- 导入 AE 工程时，第三方效果按 matchName 依次匹配：BAE 原生实现 → 已安装的 BAE 插件 → 兼容层 → 保留为"缺失效果"占位。占位保留全部参数数据，导回 AE 时原样还原。
- 合规：仓库不分发 Adobe SDK 的头文件或代码；兼容层的实现方式和许可合规性在动手前单独评估。

## 16. 工程与素材打包

### 素材引用（不打包时的默认方式）

- 每个素材同时记录：相对工程文件的路径、原始绝对路径、文件指纹（大小、修改时间，可选内容哈希）。
- 打开工程时依次查找：相对路径 → 原始绝对路径 → 在工程目录和最近的搜索目录里按文件名 + 指纹查找 → 标记为缺失并提供"重新链接"。重新链接一个素材后，自动用同样的目录关系找回其他缺失素材。这是 AE、Premiere、Blender 的通行做法。
- 路径统一用 `/` 分隔存储。支持团队配置的"路径映射规则"（例如 Windows 的 `Z:\` 对应 macOS 的 `/Volumes/NAS`），方便在 NAS 上跨平台协作。

### 单文件打包（`.baez`）

- `.baez` = 工程 + 所有用到的素材，完全自包含。接收者可以直接打开，也可以解包成普通的工程目录。
- 另存为 `.baez` 就带齐所有素材和允许打包的字体，之后每次保存补上新的；缺的列出来。“打包项目”另外提供裁片、只打包用到的素材等选项，并且不带编辑历史。
- 容器用 zip（大文件使用 zip64）。媒体文件以"存储"方式放入、不压缩，可以直接定位读取，不需要先解压；工程数据压缩存放。
- 打包选项：
  - 只打包用到的素材（项目里没用到的素材可以排除）。
  - **视频裁片**（可选，较耗时）：只导出时间线上实际用到的区间，减小体积。以下细节后续确定，接口先留好参数：前后余量、是否重新编码（优先按关键帧边界无损直拷，对不齐时扩展到最近的关键帧，或者转码成中间编码）、变速和时间重映射（按实际取样到的源时间范围计算）、嵌套合成（递归求并集）、同一素材多处使用（合并重叠区间）。
  - 裁片只生成新文件放进包里，包内工程的引用改为指向新文件并加上时间偏移；**原始素材和原工程不做任何修改**。
  - 图片序列只打包用到的帧。
  - 字体可选打包（注意字体许可），否则只记录字体名和回退字体。
- 打包完成后生成报告：缺失素材、体积统计、裁片结果。
- 另外提供"收集文件到文件夹"（对应 AE 的"收集文件"），输出一个文件夹：一个 `.bae`，素材在旁边的 `assets/` 里。
