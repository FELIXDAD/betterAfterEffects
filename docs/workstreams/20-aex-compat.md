# 20 · AE 插件兼容（预留）

| 项 | 内容 |
|---|---|
| 分支 | `interop/aex-compat` |
| Orca 工作区 | `bae-20-aex-compat` |
| 阶段 | P1 只做设计与接口预留；兼容层实现是 P3 |
| 依赖 | 02、04、19 |
| 负责目录 | `crates/bae-aex-host/`、`docs/spec/aex-compat.md` |

## 目标

现在就把"将来能运行 AE 插件"需要的底层能力想清楚，并确保 02（效果参数模型）、04（渲染图）、19（插件接口）的设计不会挡路。现阶段不要求能运行任何 .aex。背景见 `docs/ARCHITECTURE.md` 第 15 节。

## 要做（现阶段）

- **调研**：基于 Adobe 公开的 AE SDK 文档，整理效果插件和 AEGP 插件的工作方式：入口与命令选择器、PiPL 资源、参数类型与标志、像素世界（PF_EffectWorld）与位深、SmartFX、序列数据、图层 checkout、多帧渲染线程安全、GPU 渲染、自定义界面（Drawbot / 事件）、常用 suite 列表、macOS .plugin 与 Windows .aex 的打包差异。写入 `docs/spec/aex-compat.md`。
- **差距评审**：逐项对照 02/04/19 的接口，列出"已能映射 / 需要预留 / 暂不考虑"，并把需要预留的点作为请求写进对应任务书的"请求"一节。
- **骨架**：`crates/bae-aex-host` 只放接口和数据结构的翻译层设计（不含 Adobe 头文件、不加载任何插件），编译通过即可。
- **性能评估**：估算 CPU 往返（GPU→CPU→插件→GPU）对单个效果节点的耗时，说明不会影响不使用 AE 插件的工程。
- **合规评估**：列出实现兼容层需要确认的许可与法律问题，供以后决策。

## 验收

- `docs/spec/aex-compat.md` 覆盖上面的调研项，并有完整的映射表。
- 02/04/19 的负责人确认已收到并处理预留请求。

## 不做

- 现阶段不加载、不运行任何 AE 插件；不分发 Adobe SDK 头文件或代码。

## 进度

- [x] SDK 调研文档（PR 2）：`docs/spec/aex-compat.md`（中文设计文档）§3 按任务书列出的每一项做了摘要；逐条带出处的英文细节在附录 `crates/bae-aex-host/docs/sdk-notes.md`。
- [x] 对 02/04/19 的差距评审与请求（PR 2）：规格 §4 是对照 dev 上已合并接口的完整映射表（已能映射 / 需要预留 / 暂不考虑），§5 是请求，已与 19 提过的请求去重。已在 02、04、19、06、12、15 的任务书"请求"一节留言。19 的 R20-1 已回复（映射核对无误）。
  - 主要结论：19 的效果接口足以承载 AE 效果；需要现在预留的是 19 的动态贡献（R19-03，兼容层扫描后才知道有哪些效果）和辅助进程界面能力（R19-06）、02 的参数模型补全和引用语义（R02-01、R02-07）、04 的按需拉取输入且不死锁（R04-05）、06 的工作色彩空间描述（R06-01、R06-02）、12 的两个界面位置（R12-01、R12-02）。
- [x] crates/bae-aex-host 骨架（PR 1，#52 已合并）：只有数据结构和纯函数，不加载任何插件、没有 FFI、没有 Adobe 头文件或 ABI 数值。
  - 已加入工作区，继承工作区的 package 字段和 lints；不被 `apps/bae` 依赖，release 体积增加 0。
  - `selector::LifecycleHook` 按 19 的 C 回调名（`BaeEffectVTable1`）一一对应，测试直接读取 `sdk/c/bae_plugin.h` 核对，19 的接口有增减时测试会失败（回应 19 的请求 R20-1）。
  - `caps::Concurrency` 对应 `BAE_THREADING_*`。
  - 新增 `model` 模块：把 AE 的参数和效果描述转换成已合并的 `bae_model::EffectDef`，02 目前表达不了的地方列为 `ModelGap`，并注明由哪条预留请求解决。
  - `bench/roundtrip`：GPU↔CPU 往返基准（独立 package，wgpu 不进入主工作区）。
- [x] 性能与合规评估（PR 2）：规格 §6（实测 M1 Pro：1080p 8 位 CPU 往返 1.4 ms，统一内存零拷贝 1.1 ms；进程外每次调用约 4 µs；不用 AE 插件的工程零代价）和 §7（L-01–L-52 问题清单与 G0–G5 决策关卡）。
- 分阶段计划见规格 §9：P1（本轮）→ P2 各工作流处理预留请求 → P3a 可行性验证 → P3b A 级原型 → P3c/P3d → 合规关卡全部通过后才公开发布。
- [x] P3b 第一批（2026-12-07，用户把 AE 插件兼容列为最大的事）：
  - 合规：规格 §7.11 记下用户的决定，G1、G2 放行。ABI 取自 `after-effects-sys` 0.4.0 自带的绑定，不下载 SDK，不提交 SDK 文件。
  - `crates/bae-aex-runner`：独立的辅助进程。它按插件的 PiPL 加载 `.plugin` / `.aex`，像 AE 一样依次调用 GLOBAL_SETUP、PARAMS_SETUP、SEQUENCE_SETUP、FRAME_SETUP、RENDER（8 / 16 位）和各个 SETDOWN。已提供句柄（回调和 Handle Suite）、World Suite、iterate / iterate16、add_param，并把参数定义转换成 `ParamDescriptor`。
  - `bae-aex-host::binary`：不执行代码，直接读 PiPL（macOS 的 `.rsrc` 和 Windows DLL 的资源）。
  - `bae-aex-host::ipc`：辅助进程的协议（Describe / Load / Render / Forget）和客户端。stdio 上走 JSON，帧放在共享内存里，加看门狗：读插件 30 s、渲染 10 s 没有回应就视为崩溃，停掉辅助进程。
  - `crates/bae-ipc`：把 19 的消息分帧和共享内存从 `bae-plugin` 搬出来，两边共用。
  - 测试：用 `after-effects` 仓库的 `simplest` 示例跑通（进程内、经辅助进程各一遍，8 位和 16 位都测了），用 `BAE_AEX_TEST_PLUGINS` 指定放示例插件的文件夹（`Simplest.plugin`、`SDKNoise.plugin`……）。
- [x] P3b 第二批（2026-12-08）：AE 插件进入 BAE。
  - `bae-aex-host::scan`：扫描两个平台的 MediaCore 目录和最新一版 AE 的 Plug-ins 目录，再加 `BAE_AEX_PLUGIN_PATH`。规则照 AE：括号命名的文件夹跳过；同一匹配名取版本最高的；没有本机架构代码的插件记下原因；AE 安装目录里 `ADBE` 开头的效果交给 BAE 自己的实现。
  - 新的 `crates/bae-aex`：启动时在后台扫描，用辅助进程读出每个插件的参数（按文件大小和修改时间缓存在 `aex-plugins.json`，读失败的也记下，不会每次启动都重试），再像 BAE 自己的效果一样注册进效果注册表（ID 经 `registry_id` 转义）。BAE 自己已实现的效果优先。命令行（`bae render`、`bae mcp`）会等注册完再开始。
  - `AexEffect`：渲染时 GPU 读回 → 转成 AE 的 8/16 位 ARGB（预乘）→ 经辅助进程渲染 → 转回工作格式并上传。传入下采样比例和点参数的换算；工程是 16/32 位时，支持深色彩的插件拿到 16 位。
  - 崩溃处理：辅助进程崩溃或超时，这一帧原样透出，状态栏提示（沿用 19 的 Notices），下一帧重启辅助进程；一分钟内崩溃三次就停用该效果；载入失败也提示并停用。
  - 「效果」菜单：AE 目录里已有的效果，注册后自动变成可用；目录里没有的插件效果（BAE 插件、AE 插件都算）按它的分类加进对应子菜单，跟着效果注册表实时更新。「效果和预设」面板本来就列注册表里的插件效果。
  - 打包：`cargo xtask dist` 一起构建 `bae-aex-runner`，macOS 放在 `BAE.app/Contents/MacOS/`（一起签名），Windows 放在 zip 里 `bae.exe` 旁边；BAE 在自己旁边找它（或用 `BAE_AEX_RUNNER` 指定）。
  - 辅助进程补齐了 ANSI 回调（数学函数、sprintf/strcpy）、`get_platform_data`、`register_ui`、Effect UI Suite，从 Info.plist 读可执行文件名；其他回调都换成"未提供"的占位并记日志，不再是空指针。
  - 实测：
    - AE 26 自带的第三方插件（CycoreFX、Keylight、Mocha shape，共 78 个）全部能通过全局设置和参数设置。
    - 在应用里扫描 AE 的目录：79 个效果 BAE 已有原生实现；注册上的是 Mocha AE 和 mocha shape；Cineware 卡住（它要连 Cinema 4D，看门狗 30 s 后停掉）；Cryptomatte 全局设置失败（BAE 有自己的）。
    - 用 `bae mcp` 在真实渲染管线里给白色纯色层加 simplest：不透明度 50% 时得 127，25% 时得 63，和插件自己的算法一致。
- [x] P3b 第三批（2026-12-08）：SmartFX 和 32 位。
  - 辅助进程像 AE 一样给 SmartFX 效果发 SMART_PRE_RENDER 和 SMART_RENDER：
    - `checkout_layer` 交出整个输入；图层参数默认是效果自己的图层时同样交出输入，设为"无"时没有像素。
    - 输出世界按插件报的结果范围给；插件声明会返回额外像素时（RETURNS_EXTRA_PIXELS）给出整个结果范围，再把请求的部分拷进输出。
    - `checkout_param` 给出当前帧的参数。插件要别的时间的参数或像素时，渲染失败并说明 BAE 还不提供。
  - 新增 suite 和回调：
    - Effect Sequence Data Suite。
    - Iterate 8 / 16 / Float v2。
    - World Transform 的 copy 和 copy_hq：尺寸不同时缩放，分别用最近邻和双线性。
    - Fill Matte Suite 和 fill / fill16 回调。
  - 32 位：工程是 32 bpc、插件支持浮点（必须同时是 SmartFX）时，帧用 32 位浮点 ARGB，比白更亮的值能保留。
  - 输出范围扩展（发光一类效果要用）：
    - 协议新增 `Bounds` 请求，`Frame` 带上输入原点和输出矩形，坐标都用 AE 渲染比例下的图层像素，和 BAE 效果的 ROI、bounds 用同一套单位。
    - `AexEffect::output_bounds` 先问插件的结果范围，再按请求的 ROI 渲染；`required_input` 给整个输入，与 AE 一致。
  - 测试示例放进 `BAE_AEX_TEST_PLUGINS` 文件夹：
    - SDK_Noise：8 / 16 / 32 位都能渲染，32 位工程里亮度 2.0 原样通过。
    - Resizer：结果范围超出图层，边框是插件的颜色，图层原样留在里面。
    - 另有一个测试把文件夹里每个示例按默认值在它支持的每种位深各渲染一遍。
  - `bae-aex-runner try <插件>`：载入插件里的每个效果，按默认值在它支持的每种位深各渲染一帧 64×64 灰图，打印结果。辅助进程没提供的 suite 和回调打印到 stderr。在别的机器上排查真实插件时，只需要回传文字。
    - AE 自带的 Mocha AE：在 SEQUENCE_SETUP 失败，之前要过 AEGP Stream、Keyframe、Dynamic Stream、Comp 和 PF Color Settings。
    - mocha shape：要 PF AE Private Effect Suite。
  - 还没做：Paramarama 要 PF_CONVOLVE，Supervisor 要 AEGP Utility / App / Param Utils，等真实插件用到时再补。不是 SmartFX 的老式扩展缓冲（FRAME_SETUP 改输出尺寸）也还没做。
- [x] P3b 第四批（2026-12-08）：Windows 上能找到插件，Mocha AE 能载入，插件的自定义数据能用。
  - 修复 Windows 上一个 PiPL 都读不到（5090 实测 found=0）：rc.exe 把资源类型 "PiPL" 存成 "PIPL"，现在不分大小写比较。测试用 llvm-rc + lld-link 编出的真实结构 `.aex`（`crates/bae-aex-host/tests/data`）。
  - AE 一定会提供的 AEGP suite（Stream、Keyframe、Dynamic Stream、Comp、Utility、Layer、Effect、PF Interface 等 36 个）和 PF Color Settings 都提供给插件。其中还没实现的函数一律报"未提供"（日志里写明 suite 名和函数序号）并返回错误。
    - AE 自带的 Mocha AE 能通过各项设置，8 / 16 / 32 位都能渲染。没有跟踪数据时原样输出图层，和 AE 里空的 Mocha AE 一样。
    - 渲染时它会问效果所在的图层、图层的入点和时长、图层所在的合成，以及工作色彩空间（是否用 OCIO，工作空间的近似 gamma）。这些现在都有真实的回答：
      - BAE 把图层的起点、入点、出点和时间伸缩，以及工作空间是否线性，随每帧传给辅助进程。为此 `EffectParams` 新增了 `layer_out`（图层出点）。
      - AEGP_GetEffectLayer、GetLayerParentComp、GetLayerInPoint、GetLayerDuration（图层时间和合成时间两种模式）。
      - Color Settings 的 IsOCIOColorManagementUsed（否）、GetNewWorkingSpaceColorProfile、GetColorProfileApproximateGamma（线性时是 1.0，否则是 2.2）、DisposeColorProfile。
      - 现在 `try` 跑 Mocha AE，没有任何"未提供"。
    - 注意：suite 的版本号不是结构体的编号。例如 Mocha 要的 Layer v14 是 AEGP_LayerSuite8，Comp v21 是 AEGP_CompSuite10，Color Settings v6 是 AEGP_ColorSettingsSuite5。
  - 自定义数据参数（PF_Param_ARBITRARY_DATA）：
    - 描述插件时，用插件自己的 FLATTEN 把默认值存成 BAE 的 bytes 参数默认值。
    - 渲染时用 UNFLATTEN 交给插件，帧结束后用 DISPOSE 释放。
    - 读 `.aep` 时，BAE 不认识的自定义数据（`aRbp`，例如 Mocha AE 的跟踪数据）原样存成该参数的 bytes，不再只列为"未读取"。
    - 协议里这部分数据用 base64 传（复用 bae-model 的 `base64_bytes`）。
  - 打开工程时，读工程的线程直接取已注册的效果。缺少定义时，按 matchName 查 PiPL 清单，只加载或等待对应的插件文件。同一文件的多个效果共用一次注册，其他插件继续在后台加载。清单里没有的效果仍保留为占位效果。File ▸ Import 在界面线程上执行，不等待。
  - 补齐常用的 PF 工具回调：
    - 采样：utils 里的 subpixel / area（8、16 位）和 begin / end_sampling，以及 Sampling 8 / 16 / Float suite。像素中心在整数坐标上，双线性采样，图外按透明处理。
    - premultiply；get_pixel_data8 / 16；iterate_lut；iterate_generic（按顺序逐次调用）。
    - iterate_origin 和 iterate_origin_non_clip_src（8、16、浮点）。
    - 同时修了一个越界：源图比目标小时，以前的 iterate 会读到源图外面；现在像 AE 一样跳过（non_clip 则给透明像素）。
  - 测试示例新增 ColorGrid（自定义数据）：默认值展开后，第一个格子是橙色；改成蓝色后，辅助进程和 BAE 的 GPU 渲染里那个格子都变蓝。
- [x] P3b 第五批（2026-12-08）：5090 实测之后补的 suite。
  - 5090 的结果：Windows 上 387 个插件全部认出（Sapphire、CycoreFX、Deep Glow 2、AI Relight、Mocha、FilmConvert、用户自己的 FMT 插件等），Mocha AE 在 Windows 上 8 / 16 / 32 位都能渲染。Deep Glow 2 和 AI Relight 在 SMART_PRE_RENDER 失败，原因是缺下面这些。
  - 辅助进程的 AEGP 部分拆到 `aegp.rs`。按插件要的版本号选表：同一个 suite 不同版本的函数顺序可能不同，例如 Utility v11 和 v13 的第 7 个函数不一样。每个 suite 的每个版本第一次被要时记一行日志，这样存根报出的序号能对上结构体。
  - 新增：
    - Persistent Data v3 / v4：插件的首选项按 section 和 key 存，读不到时先存入默认值再返回，和 AE 一样。只在这次运行期间保留。
    - Utility v11 / v13：ReportInfo（写日志）、静默错误、撤销组（空操作）、RegisterWithAEGP。
    - PF AE App Suite v6：界面颜色、个人信息（空）、PF_IsRenderEngine（否）。
    - AEGP_GetLayerFlags：图层开着、效果开着，调整图层和 3D 图层照 BAE 的设置。为此 `EffectParams` 新增 `layer_adjustment` 和 `layer_3d`，协议里的 `LayerTimes` 改名为 `LayerInfo`。
    - AEGP_GetNewEffectForEffect、AEGP_DisposeEffect、AEGP_GetEffectParamUnionByIndex（读正在渲染的这一帧的参数）。
    - get_platform_data 的 0（主窗口：没有，给空）和 1、2（插件路径的窄字符串）。
  - Windows 测试用的 `.aex` 改成和 Deep Glow 2 一样的真实布局：字符串的补齐算在 length 里，eINF 两个字节，补齐在 length 后面。
- [x] P3b 第六批（2026-12-09）：5090 实测之后的修复。
  - 参数 id 照 AE 原样保留，负数也照用（after-effects 这类框架用名字的哈希当 id），按 32 位存键；和前面参数撞号的（常见的是分组结束沿用分组开始的 id）给一个空闲的键。FilmConvert、Deep Glow 2、AI Relight 因此能注册。`.aep` 导入的参数号也接受负数和任意位数。
  - SmartFX 插件可以拿到本图层在别的时间点的像素：预渲染时记下它要的时间点，BAE 先渲出来，随这一帧交给插件。
  - 新增：Layer Suite 的 GetLayerMaskedBounds、ConvertLayerToCompTime；Comp Suite 的 GetCompBGColor；Utility v7；Register v6 的空闲回调（接受注册，但不会调用）；PF Pixel Data Suite。
  - Windows 上加载插件时，也在插件自己的目录里找它依赖的 DLL；失败时写出系统给的原因。Sapphire 仍然报 126，等 5090 的依赖信息。
  - BAE 放开 runner 时，先让它做 setdown（最多 2 秒），之后才杀掉。
  - `try` 现在还会：
    - 检查 BAE 是否注册这个效果；
    - 把插件要的其他时间点的帧也给它；
    - setdown 最多等 5 秒。
- [x] P3b 第七批（2026-12-09）：5090 任务 M 之后的修复。
  - Layer Suite 的 GetLayerToWorldXform（Deep Glow 2 要）：BAE 每帧把图层到合成的矩阵随帧发过去（`LayerInfo.to_world`，来自渲染器的 scene），只回答这一帧的时间。
  - Layer Suite 的 GetLayerObjectType（Deep Glow 2 在 InitParams 里要）、IsLayer3D / 2D、IsVideoActive、GetLayerStretch、GetLayerID：渲染器的效果帧新增 `LayerKind`（素材、文字、形状、3D 模型），随帧发过去；图层 id 取图层路径的哈希。
  - Stream Suite 的效果参数流（FMT Liquid Glass 要）：GetEffectNumParamStreams、GetNewEffectStreamByIndex、DisposeStream、GetStreamType、GetNewStreamValue、DisposeStreamValue、DuplicateStreamRef、GetUniqueStreamID。值取正在渲染的这一帧的参数，点换算成全分辨率的图层像素；别的时间点不给。
  - World Transform Suite 的 transfer_rect 和 composite_rect（Deep Glow 2 渲染时只差这一个）：把源图的一块按传递模式合成到目标图的 (x, y) 处。分离式的混合模式照 AE 的图层模式算（正常、相加、相乘、屏幕、叠加、柔光、强光、变暗、变亮、差值、排除、颜色减淡/加深、线性加深/光、点光、相减、相除），也支持背后、复制、预乘相加。不透明度、遮罩（alpha 或亮度、可反转）、直通 alpha 的源和只改 RGB 都照 SDK 的定义，按行在多核上算。没实现的模式会报出来。
  - Windows 上插件给的文字（参数名等）不是 UTF-8 时，按系统的 ANSI 代码页解码，和 AE 一样，例如中文 Windows 上的 GBK。Deep Glow 2 的中文参数名以前是乱码。
  - `try` 打出载入、每种位深渲染和 setdown 各花了多久（Mocha Pro 的 try 要 121 秒，看时间花在哪）。
  - `bae-aex-runner try --discover <插件>`：没实现的套件函数和回调不报错，返回 PF_Err_NONE，把 SDK 签名里的输出指针清零。每个函数第一次被调时记一行（套件、版本、序号、函数名），最后列出全部函数和调用次数。AE 有、runner 没有的套件，在这个模式下给备用的桩表（最多 12 个）。函数表由 `gen/suite_table.py` 从 after-effects-sys 的绑定生成（`src/suite_table.rs`）。只用于 try，应用里不开。
  - Windows：runner 把最新 AE 的 Support Files 放到 PATH 最前面，插件按「自己的目录 → 系统目录 → PATH」找依赖（Sapphire 的加载器要 AE 目录里的 libmmd.dll）。
  - runner 在插件 setdown 之后直接结束进程，不再跑插件库的退出清理（Mocha Pro 的 try 挂在这里）。
  - FilmConvert 和 AE 的差别：5090 上 AE 的测试工程是 32 bpc，BAE 的是 8 bpc，两边设置不同。BAE 这边的底图和原样输出的插件都对得上，等两边位深对齐后重测。
- [x] 插件性能（2026-12-09，领导给的清单，每项一个 PR，附 4K 8/16/32 位前后数据）：
  - iterate suite 和 PF_Iterate_Generic 分行带用全部核心（#922，SDK_Noise 4K：8 位 26.9 → 6.7 ms）。
  - 一帧插件效果的读回和格式转换：BAE 的像素和 AE 的 ARGB 之间的转换按行并行，输入直接转进共享内存，输出直接从共享内存转出，省掉两次整帧拷贝。SDK_Noise 4K 整帧（读回、转换、runner、上传）：8 位 61–65 → 26–28 ms，16 位 73–75 → 28–31 ms，32 位 61–64 → 26–28 ms。转换以前占一帧的三分之二。
  - 多帧并行（MFR）：声明了 PF_OutFlag2_SUPPORTS_THREADED_RENDERING 的插件，在导出和 RAM 预览时提前算后面几帧，每帧一个 runner，同时算，按帧序取结果。
    - 调用方通过 `CompFrames::next_times` 给出接下来要渲的时间：导出给出 job 里的后 8 帧，RAM 预览和空闲缓存按帧长往后预测 8 帧。图层（`EffectParams::ahead`）只在被渲染的合成本身、这一帧的时间上看得到，别的时间和嵌套合成里看不到，所以不会连环预读。
    - 插件效果为这些时间声明“本效果之前的图层”（layer_dependencies）和参数（parameter_sample_times），GPU 先渲出来，再读回、转换，交给空闲的 runner 在线程里算。
    - 取结果时，参数、输入和图层信息都要和这一帧的对上，覆盖范围也要够，否则丢弃，计数并写调试日志（"N used, M discarded"）。
    - 预读的帧不知道图层在那一刻的矩阵：插件要问就报错，这个插件从此不再预读。
    - runner 池的大小 = min(核数/2, 内存GB/8, 4)，在途帧（输入加输出）不超过内存的 1/16。本机（10 核、16 GB）是 2 个。
    - 4K 导出 20 帧（release，本机，2 个 runner）：每帧 40 ms 的测试插件 8/16/32 bpc 从 1569/1476/1829 ms 降到 828/848/1125 ms；SDK_Noise（每帧约 7 ms）从 782/729/1196 ms 降到 624/761/1123 ms。没有帧被丢弃。预读的帧和单独渲染的同一帧逐像素一致（关键帧动画的 Fill 加 Slow Copy）。
- [x] FMT 原生插件（2026-12-09）：
  - 插件参数有 AE 的 match name：`<效果 match name>-<四位参数 id>`（C 的 `%04d`，负数是 `-042`），例如 `com.rimlight.glyph-flow-0006`。脚本按 match name 能找到参数，导出 .aep 也用得上。
  - AEGP Compute Cache Suite：Swarm Builder 在 GLOBAL_SETUP 里注册缓存类，以前因此载入失败。
    - 值按插件的 generate_key 对号，没有才调用 compute（在锁外算，算的时候也能用缓存）。
    - CheckoutCached 没有就报 A_Err_NOT_IN_CACHE_OR_COMPUTE_PENDING。
    - 收据持有值，交回后可以回收。超过 512 MiB 删掉最旧的、没人持有的值。注销类时全部删掉。
- [x] 插件的图层参数（2026-12-09；Liquid Glass 的背景图层、置换图一类都要）：
  - 图层参数设成别的图层时，值是那个图层的 id（`ParamValue::Layer`）。BAE 把那个图层（带遮罩和效果，AE 给插件的图层参数一直如此）在这一帧时间的像素随帧发过去（`OtherFrame::param`）。
  - runner 里拿到这一层的方式：
    - SmartFX 的 checkout_layer(参数序号) 拿到它；
    - PF_CHECKOUT_PARAM 拿到带像素的图层定义；
    - 参数流的值是它的 layer_id。
  - 设成本图层、或没设且默认是“本图层”时，给效果的输入。
  - 别的时间的图层参数像素还没有（会报出来）。有这种参数的插件暂不预读（MFR）。
  - PF Channel Suite：BAE 的图层没有附加通道，数量给 0。SDK 的 Checkout 示例因此能跑。
- [x] Sapphire（2026-12-09，5090 任务 T 之后）：
  - `PF_InData.total_time` 以前是 0。Sapphire 按它数总帧数，打出 "global_total_frames is 0" 后崩溃。现在填图层时长。
  - PF ANSI Suite（和 `utils->ansi` 同一组 C 库函数）。
  - "AEGP Mask Suite"（PF_MaskSuite）有存根表，调到会报出来。
  - 发现模式不再给只有 Premiere 才提供的套件（PF Utility、Source Settings、Transition、Background Frame）桩表：AE 不提供，插件拿到会走 Premiere 的路径。
- [x] 宿主工具函数（插件性能清单第 3 项的一部分，2026-12-09）：PF_BLEND、PF_CONVOLVE、PF_TRANSFORM_WORLD，`utils` 里的 transfer_rect / composite_rect，PF Interface 的 ConvertEffectToCompTime。都按行在多核上算。
  - transform_world：按 AE 的矩阵约定（行向量，平移在最后一行，可以是透视的）。多个矩阵（运动模糊）取平均。src2dst 时先求逆。低质量用最近点，否则双线性。合成走和 transfer_rect 同一套模式、不透明度和遮罩。
  - convolve：1D（横或竖）和 2D。核是 long、fixed 或 char。NORMALIZED 时按类型的单位（65536，char 是 255）；否则除以核的和。边外透明或延伸边缘像素。整数世界截断到 0–1。
  - Paramarama 示例以前缺 convolve，现在普通模式就能渲。
  - gaussian_kernel 和 premultiply_color 还没做：AE 的公式还没核实。
- [x] 只渲要的那一块（插件性能清单第 5 项，2026-12-09）：
  - SmartFX 插件的 `required_input` 带着要的输出范围做一次 SMART_PRE_RENDER，插件 checkout 自己图层时给的范围就是它要的输入。渲染器只渲那一块，读回、转换、共享内存也都只有那一块。
  - 输出覆盖了整个输入时不问（全帧导出不多一次调用）。非 SmartFX 插件照 AE 拿整个输入。
  - 4K 合成取 960×540 的区域，导出 20 帧（SDK_Noise，release，本机）：8/16/32 bpc 从 213–244/216–227/366–373 ms 降到 77/87–94/105 ms。全帧没有变化。
- [x] 插件在 GPU 上渲染，第 1 步（2026-12-09；默认关，`BAE_AEX_GPU=1` 打开，在 5090 上量过比 CPU 快才默认打开）：
  - runner 自己开一个设备：macOS 用 Metal；Windows 用 CUDA，运行时加载显卡驱动自带的 nvcuda.dll，不链接也不打包 CUDA SDK。DirectX 12 还没做。
  - 提供 PF GPU Device Suite：设备信息（Metal 给 device 和 command queue；CUDA 给 device、primary context 和 stream）、设备内存和主机内存、GPU 世界（只有 PF_PixelFormat_GPU_BGRA128，行字节数 = 宽 × 16）。
  - 插件声明了 SUPPORTS_GPU_RENDER_F32 时，第一次 32 bpc 渲染前调 GPU_DEVICE_SETUP；插件在返回的 out_flags2 里再声明一次才走 GPU。SMART_PRE_RENDER 告诉插件框架；插件回 GPU_RENDER_POSSIBLE 时，把这一帧的输入、其他帧和输出各拷一份到 GPU 世界（ARGB → BGRA），调 SMART_RENDER_GPU，再读回输出。卸载插件时调 GPU_DEVICE_SETDOWN。
  - GPU 渲染失败时（设备打不开、SMART_RENDER_GPU 报错）这一帧在 CPU 上重渲，日志里记一行，整帧不失败。
  - 第 2 步（零拷贝，直接用 BAE 的 wgpu 设备）要先和 K 商量 bae-gpu 的 as_hal。
  - 5090 的结果（12-09，任务 X）：
    - scan 里标了 GPU 的只有 AI Relight 和 FMT Thermal Map。Deep Glow 2 用自己的 OpenGL，不走 AE 的 GPU 框架。
    - Thermal Map：CUDA 比 CPU 快 1.86 倍。
    - AI Relight：开 GPU 反而慢，只有 CPU 的 0.29 倍（每帧 832 ms）。
    - 每个 runner 多占约 614 MiB 显存。
  - 在 GPU 上渲染的插件不再提前渲染，只用一个 runner：每个 runner 会各开一个设备上下文（CUDA 下约 600 MiB），GPU 本来就是忙的。
  - 本机测试插件（Metal 计算着色器把 B 设成 1）：32 bpc 走 GPU，结果和 CPU 一样；插件的 GPU 渲染报错时退回 CPU，结果相同。
- [x] 插件查找和渲染合成里的其他图层（2026-12-09；FMT Liquid Glass 取背景就是这样做的，Element 3D 一类插件也用）：
  - BAE 随每帧发送合成的图层表：从上到下，包括 id、入出点、伸缩、调整图层、3D、类型、位置，以及效果的 match name。只有 AE 插件效果会要这张表（`Effect::uses_comp_layers`）。
  - Layer suite 新增 GetCompNumLayers、GetCompLayerByIndex、GetLayerIndex（0 是最上面）和 GetLayerFromLayerID。Effect suite 新增 GetLayerNumEffects 和 GetLayerEffectByIndex。其他图层的边界目前不知道，问到时报“不支持”。
  - Layer Render Options suite v1/v2：NewFromLayer、NewFromUpstreamOfEffect、NewFromDownstreamOfEffect，以及时间、位深、分辨率、蒙版模式。Render suite v4/v5：RenderAndCheckoutLayerFrame、CheckinFrame、GetReceiptWorld、GetRenderedRegion。World suite v2/v3。
  - 流程照 ROI 和其他时间的做法：BAE 只问边界时（SMART_PRE_RENDER），runner 记下插件要的图层渲染，回执里没有 world。BAE 用已有的图层依赖把它渲出来（图层加蒙版和前 N 个效果；调整图层在效果之前就是它下面的合成），随帧发过去。正式渲染时插件拿到的 world 按它要的位深转换，要求 STRAIGHT 时转成直通 alpha。BAE 没发的渲染、分辨率和这一帧不同的渲染、绕着自己效果的渲染，都报“不支持”。
  - 测试插件（不在仓库里）照 Liquid Glass 的取法：按 id 找到下一层，取它的第 1 个效果，在效果之前渲 32 bpc、直通 alpha。下一层是调整图层时拿到下面的红色，是纯色层时拿到纯色本身（它的反相效果之前）。8/16/32 bpc 都对。
- [x] Windows 实机验证 FMT Liquid Glass（2026-12-15）。脚本可读写并保存图层注释，重复同步时复用同一个背景取样层。二维文字和形状上的 SmartFX 在实际引用其他图层时按合成坐标取样，以完整图层尺寸作为参考。SmartFX 的二维文字、形状边界向外取整，边界为空时采用输入的全分辨率尺寸。MCP 快照刷新沿用 #977。验证了 1280×720 彩条上的圆形折射和 4K Deep Glow 2 的 30 帧预读，后者复用 29 帧、丢弃 0 帧。
- [x] 插件的空闲时间和 AEGP_ExecuteScript（2026-12-14；FMT Liquid Glass 靠它在下面建背景层）：
  - 插件注册的空闲回调（AEGP_RegisterIdleHook）现在会被调用。BAE 在界面线程的空闲时，给要了空闲时间的插件发送当前合成和工程的时间戳；只在它们变了以后才发。插件正在渲染时跳过，下一次再给，界面不会等渲染。
  - 回调里的 AEGP_ExecuteScript 通过 runner 交给 BAE，在 ExtendScript 的 main 引擎里运行，和 AE 一样，也和 CEP 的 evalScript 走同一条路。结果和错误按 AE 的格式放进 MemHandle（UTF-8，或者平台编码），alert 照常显示。
  - 脚本改了工程后，BAE 把新的时间戳一起返回。插件随后再取时间戳（AEGP_GetCurrentTimestamp）时拿到的是新的，所以不会因为自己的改动再跑一次。
  - 补上了 Memory suite v1、Item suite 的 GetActiveItem / GetItemType、Render suite 的 GetCurrentTimestamp。不在空闲时间里调用 ExecuteScript 会报“不支持”（AE 也只在主线程上执行）。
  - 测试插件（不在仓库里）照 FMT 的做法：当前合成或时间戳一变，就运行脚本，只建一次叫 Tap 的调整图层。在独立的 BAE 实例里打开合成后，脚本只运行了一次，Tap 建好了，结果文本也传回了插件。
- [x] Windows 实装 Sapphire S_Glow 在普通和发现模式都能渲染 8、16、32 位。Swarm Builder 在 SEQUENCE_SETUP 可读到图层类型和调整层标记。
- [ ] Swarm Builder 的调整层已能通过初始化，预渲染还需要从合成取得项目和尺寸。请求兼容层补齐对应的 Comp 和 Item 接口。
- [x] 插件的帧不再经过 CPU 拷贝（零拷贝第 1 部分，2026-12-15；用户 12-14：性能第一）：
  - runner 的帧内存直接包成 GPU 缓冲区（`bae-gpu` 新增 `external.rs`：Metal 用 newBufferWithBytesNoCopy，D3D12 用帧内存的文件映射打开堆再放一个缓冲区）。
  - 输入、图层参数的图层、其他时间的帧、插件要的图层渲染，都由计算着色器从纹理直接写成 AE 的像素（8 位、16 位白为 32768、32 位浮点，预乘），写进帧内存；插件渲完后，计算着色器直接从帧内存读进输出纹理。读回、CPU 转换、上传的中转拷贝都没有了，原来的 CPU 转换（convert.rs）删掉。
  - 帧内存里每段从 16 KiB 对齐的位置开始（`FrameLayout`，两边共用），GPU 可以按段绑定，以后 runner 也能把每段单独包成 Metal 缓冲区。帧内存变大重建前，先等 GPU 做完还在读旧内存的工作。
  - 提前渲染的帧：输出留在它那个 runner 的帧内存里，取用时直接由 GPU 读出；在这之前那个 runner 不接别的帧。
  - 着色器在启动时预热编译（warm-up “AE plug-in frames”）。
  - 4K SDK_Noise 一帧（release，本机 M4，中位数）：8/16/32 bpc 从 26.6/24.3/23.3 ms 降到 5.3/6.8/9.7 ms，剩下的主要是插件本身和进程间通信。8 位结果和以前差一个半精度浮点的最低位（GPU 存 Rgba16Float 时舍入不同），远小于 8 位的精度。
  - 回落路径（领导 12-15 要求）：启动预热时探测一次——把一个像素经 GPU 转换直接写进一小块帧内存再读回来；成功就用上面的直接路径，失败（外部内存导不进来）就记一条警告，改走回落：GPU 照样转换，但写进普通 GPU 缓冲区，再用一次拷贝（经映射缓冲区，多核并行）送到帧内存，读出也是一次拷贝进 GPU 缓冲区；CPU 转换不恢复。`BAE_AEX_STAGED=1` 强制走回落，方便在 Mac 上测。同一个 4K 帧走回落：8/16/32 bpc 8.4/13.4/21.8 ms，仍比原来的 CPU 路径快；回落时每个 runner 多占三份帧内存大小的 GPU/系统内存。
  - Windows 5090 D v2 实测通过。D3D12 文件映射堆可以直接用作存储缓冲区。4K 8 位 SDK_Noise 导出 16 帧，含预读和写盘的平均耗时从 92.44 降至 46.59 ms/帧。第 0、7、15 帧与原输出逐通道一致。设置 `BAE_AEX_STAGED=1` 时有复制提示，8 帧正常。此设备没有触发自动回落。
- [x] 宿主给插件的状态按 SDK 补齐（2026-12-15，领导要求；起因是 FilmConvert 颗粒在 Windows 上和 AE 对不上）：
  - SEQUENCE_SETUP 时 in_data 给出图层的宽高、time_step/time_scale 和 total_time，AEGP 的 GetEffectLayer 在这一步也能取到效果所在的图层。
  - 渲染时 in_data 的 width/height 改成图层的全分辨率尺寸（SDK：源图层的尺寸，不受降采样影响），不再是输入缓冲区的尺寸。
  - AEGP 补上 GetCompFramerate（Comp 套件各版本的槽位不同，按版本给表）和 GetLayerOffset。
  - 每帧的 SMART_PRE_RENDER 从 4 次减到 1 次：每个实例记住最近一次预渲染，同样的输入（时间、参数值、输入和请求的区域、位深、合成图层）再问时直接给出结果。渲染时，如果这次预渲染只取了当前时刻的输入层，就直接用它和它的预渲染数据。原来求边界的预渲染不释放插件的预渲染数据，每帧漏三份，也一起修了。
  - 测试插件 InData Probe（草稿区，不提交）：把每次命令拿到的 PF_InData 全部字段、渲染请求、world 和 AEGP 图层信息写进临时目录的日志，用来和 AE 对比。Windows 版已发到 5090。
- [x] SDK 套件按完整函数表补齐，第 1 批（2026-12-15，领导要求：用户强调多适配插件）：
  - PF Param Utils 套件 v2（SDK 的 PF_ParamUtilsSuite1，含三个旧的状态函数）和 v3 的全部函数。FMT 的 FluidText、Fluid 以前在 SMART_PRE_RENDER 拿不到这个套件就失败。
    - 状态（GetCurrentState / AreStatesIdentical）：每个参数按它在整条时间线上的内容算哈希：静态值、关键帧，或者（表达式、图层参数、输入层）文档状态。所以没有修改时逐帧相同，模拟类插件的缓存能一直用；任何可能改变输入的修改都会让状态变。状态里也有实例 id，两个实例不会共用缓存。CHECK_ALL、CHECK_ALL_EXCEPT_LAYER_PARAMS、CHECK_ALL_HONOR_EXCLUDE（跳过 EXCLUDE_FROM_HAVE_INPUTS_CHANGED）都照 SDK。
    - 关键帧（GetKeyframeCount、FindKeyframeTime 四个方向、CheckoutKeyframe、KeyIndexToTime、IsIdenticalCheckout）来自工程：渲染器的 `CompFrames` 新增 `parameter_keys` 和 `document`（`Stage::revision`），效果用 `Effect::parameter_keys` 要求，经 `EffectParams` 交给 AexEffect，再随每次渲染和求边界发给 runner。关键帧计入节点的缓存键，文档状态不计入。
    - UpdateParamUI 接受调用；BAE 的效果控件还不接收插件改的界面。
  - 预乘回调：FillMatte 套件的 premultiply、premultiply_color/16/float，以及 utils 的 premultiply_color/16，全平台按 SDK 实现（带底色预乘：c·a + 底色·(1−a)，以及反过来）。5090 PR #989 为 Deep Glow 2 写的特判不再需要。
  - 渲染器建图时（求边界、ROI）效果也知道是 16 位工程（`EffectFrame.sixteen_bpc`）；以前只有渲染时知道，16 位工程里求边界按 8 位问插件，预渲染因此每帧多一次。
  - 单独渲染的效果（没有图层）in_data 宽高用输入的尺寸。
- [x] SDK 套件第 2 批（2026-12-15）：
  - AEGP Comp 套件全表（各版本按 SDK 结构体里的函数名排槽位）。
    - 取值函数都从 BAE 发来的合成信息回答：渲染时是效果所在的合成，空闲时是当前合成。信息由渲染器的 `CompFrames::comp_facts`（`bae_render::eval::comp_facts`）给出，计入节点缓存键。涵盖 GetCompFromItem/GetItemFromComp、降采样、背景色、标志、帧率、快门角度/相位和帧范围、运动模糊采样数和自适应上限、工作区、显示起始时间、帧时长、最近使用的合成、丢帧显示。
    - 设置函数（降采样、背景色、帧率、运动模糊采样、工作区、显示起始、时长、像素宽高比、尺寸、丢帧）在空闲钩子里经 BAE 脚本作用于当前合成；渲染中按 AE 的做法拒绝。
    - 新建图层、合成，以及选择集合相关的函数（CreateSolid/Camera/Light/Null/Text/BoxText/Vector、CreateComp、DuplicateComp、GetNewCollectionFromCompSelection、SetSelection、ReorderCompSelection、GetNewCompMarkerStream）仍是报告型桩：需要空闲时的图层和项目句柄，下一步做。显示图层名/混合模式列的两个设置函数，BAE 没有对应的脚本属性，也是桩。
  - PF Path Query 和 Path Data 套件全平台：效果所在图层的蒙版（渲染器按 `path_dependencies` 给出，求边界、ROI、渲染时都一样），顶点切线为相对值；线段长度按采样表求，弧长取点和一阶导数。只能取当前时刻的路径。
  - PF Batch Sampling 套件全平台：begin/end_sampling 可用；AE 自己的批量采样函数签名不公开，get_batch_func/16 明确报不支持，插件改走 Sampling 套件。#980 只在 Windows 上给的三个空表删掉了。
  - 生成的 `suite_table.rs` 修正：bindgen 在冒号后换行、或文档里带方括号的字段以前被漏掉，后面的槽位名全部错位（例如 Comp 套件第 28 个槽位是 GetCompDisplayStartTime，以前报成 SetCompDisplayStartTime）。现在和 SDK 结构体的字段数一致。
  - 每个实例保留最近 4 次预渲染，求边界和渲染之间插进来的依赖查询不再把结果挤掉。带蒙版的图层每帧 2 次 PRE_RENDER：多的一次是按整个图层问依赖，因为 BAE 把带蒙版图层的输入裁到了蒙版范围。
- [x] SDK 套件第 3 批（2026-12-15，领导排第一：Saber、Element 这类插件靠它）：
  - AEGP Stream 套件全表（各版本按函数名排槽位）。流分三类：效果参数、图层属性、图层的蒙版。
    - 图层属性由渲染器读出（`CompFrames::layer_properties`：变换、摄像机、灯光、材质，按图层类型），随合成图层一起发给 runner，计入缓存键。取的是表达式之前的值。
    - 名称（英文）、单位、范围和空间标志、是否随时间变化、可用插值、表达式文字都按 SDK 回答。
    - 参数在其他时刻的值：没有动画、正好在关键帧上、或在定格关键帧之后时直接给出；其他情况（关键帧之间插值、有表达式）明确报不支持。
    - 渲染中改值或改表达式按 AE 的做法拒绝。
  - AEGP Layer Mask 套件和 Mask Outline 套件全表：效果所在图层的蒙版，包括反转、模式、ID、羽化衰减、不透明度、羽化、扩展和可变羽化点。蒙版路径由流的值持有一份副本，顶点和羽化点可以照 AE 的方式修改。蒙版颜色、锁定和 RotoBezier 还没发送，明确报不支持；读取别的图层的蒙版也还不支持。
- [x] 图层 ID 改成 AE 的小整数（2026-12-16，领导要求）：
  - 每个图层有持久属性 `ae_id`。`bae-model` 在提交事务时，给这一步新建或恢复、还没有 ID 或与别的图层重复（复制、粘贴）的图层分配下一个号；号在整个工程里递增，和 AE 一样，删掉的图层撤销后号不变。只给在当前编辑目标里新建的图层分配，从别的子层或引用组合进来的图层不分配。
  - 读取 .aep 时保留 AE 原来的图层 ID，插件数据和脚本里对图层的引用都还成立。
  - 脚本的 `Layer.id`（以及 `layerByID`）和 AEGP 的 `GetLayerID`、图层参数的值都读这个属性，三者一致。还没有 ID 的旧工程图层仍用原来的哈希值。
  - 实测：测试插件通过 AEGP 读到的图层 ID 从 4095646577 变成 1。
  - 协作（领导要求）：两人同时在共享工程里新建图层，会各自分到同一个号。合并后读取时按确定的规则解决（`Stage::ae_ids`）：节点较早的（先比节点计数，再比 peer）保留这个号，其余按同样顺序取当前最大号之后的号。每台机器从同一状态得出同样结果，不产生新的编辑；之后新建的图层排在这些号后面。BAE 内部一律用路径引用图层（父子关系、图层参数、表达式），`ae_id` 只对外：脚本、AEGP 和 .aep。测试：两个 stage 互换更新后，两边的 ID 一致且不同。
- [x] 空闲时的图层和合成句柄（2026-12-16，领导排的第 2 项）：
  - AEGP Layer 套件改为全表（各版本按函数名排槽位）。渲染时照旧从 BAE 发来的图层信息回答；插件在空闲钩子里拿到的图层句柄是"空闲图层"：时间、类型、标志、序号、标签由 BAE 脚本读出（合成的当前时间当作这一帧的时间），所以渲染时能用的取值函数空闲时同样能用。
  - 空闲时新增：图层名和源名称（UTF-16 句柄，第 6 版之前的定长缓冲区）、改名、改开关（显示、独奏、消隐、锁定、运动模糊、调整图层、3D）、入点和时长、起始时间、时间伸缩、排序、父级、删除、复制、标签、轨道遮罩（查询、设置、移除）、是否真的显示（考虑其他图层的独奏）、当前选中的唯一图层、源素材 ID、把合成加为图层（并检查不能套进自己）。
  - Comp 套件的新建函数全部可用：纯色、摄像机、灯光、空对象、文字（点文字和段落文字，可选是否选中）、形状图层、新合成、复制合成。第 7 版起名字是 UTF-16，之前按系统代码页。渲染中按 AE 的做法拒绝。
  - 选择集合：Collection 套件第 2 版全表；GetNewCollectionFromCompSelection、SetSelection、ReorderCompSelection 可用（BAE 的选择只有图层）。
  - 空闲时任何合成句柄都能取值：当前合成在工程没变时用 BAE 给的信息，其他合成或工程改过以后经脚本读出，按工程时间戳缓存。
  - 项目条目（合成、文件夹、素材）也有 AE 的小整数 ID，和图层共用一个计数（`ae_id`，规则同图层，包括协作时的重号处理）；.aep 导入保留 AE 原来的条目 ID。脚本的 `item.id`、`itemByID`、`Layer.id` 和插件看到的 ID 由同一个函数给出（`Stage::persistent_id`）：没有 `ae_id` 的旧图层和条目用节点哈希，限制在 AE 的 31 位以内。以前脚本的条目 ID 是 53 位哈希，插件拿到的合成 ID 是另一套路径哈希，两边对不上，插件在空闲时找不到合成。
  - 图层和条目在创建的那一刻就有 ID（和 AE 一样），同一个脚本里接着读到的就是它最终的 ID；以前要等这一步结束才编号，脚本当中读到的是哈希，结束后变了。ID 缓存也不再只按工程版本：一步当中有改动就重新算。复制出来的图层仍在这一步结束时改成新号。
  - 文字图层的两个新建函数按版本有三种签名（第 9 版加"是否选中"，第 12 版加方向），分别对应；选择集合从第 4 版起才是 Collection2，之前的版本不登记；第 1 版的新建纯色没有时长参数，不登记。
  - Mac 实测（测试插件 Idle Layers，用 after-effects crate 的 CompSuite11 / LayerSuite7，在空闲钩子里只调 AEGP，不跑脚本）：新建空对象得到 ID 5，读回名称、源名称"Null 1"、序号 0、标志（空对象、显示、效果）、所属合成都对；改名生效；新建选中的文字图层得到 ID 7 并排在最上面，合成里也是选中状态。
  - 修正：第 2 批里有几个 Comp 套件设置函数（降采样、运动模糊采样和上限、工作区、显示起始、丢帧）写的脚本属性 BAE 脚本里没有，以前报成功但什么都没改。现在 BAE 脚本的 CompItem 补上了 AE 的这些属性（`resolutionFactor`、`shutterAngle`/`shutterPhase`、`motionBlurSamplesPerFrame`、`motionBlurAdaptiveSampleLimit`、`motionBlur`、`frameBlending`、`draft3d`、`hideShyLayers`、`preserveNestedResolution`、`dropFrame`，以及可写的 `workAreaStart`/`workAreaDuration`/`displayStartTime`），脚本也能用。设置函数也不再只能改当前合成。
  - 空闲时的合成句柄是项目条目句柄，以前 GetNewWorkingSpaceColorProfile 会把它当成渲染时的句柄去读；现在明确报"空闲时还不提供"。
  - 还没做：空闲图层的流（取值、改值）、GetNewCompMarkerStream（要 Marker 套件）、图层的质量、采样质量和混合模式（BAE 脚本还没有对应属性）、空闲时的图层变换矩阵、文件夹和素材条目句柄。
- [x] 渲染时其他图层的信息（2026-12-16，FMT Swarm Builder / Real Screen 渲染时会问）：
  - 渲染器给效果的合成图层多带一份信息（`SceneLayer` 的混合模式、保留基础透明度、轨道遮罩、显示开关和是否激活，以及 `CompFrames::layer_facts` 从工程读出的名称、父级、标签、各个开关、帧混合、自动定向、品质、采样和源条目），随合成图层一起发给 runner（`CompLayer.facts`）。
  - Layer 套件渲染时可答：名称和源名称、转换模式（BAE 的混合模式按 AE 的 PF_Xfer 对应，舞动溶解带随机标志，保留基础透明度对应 PRESERVE_ALPHA，并带轨道遮罩类型）、轨道遮罩图层、是否被当作遮罩、父级、标签、品质、采样品质、是否真的显示、源条目和源条目 ID；图层标志改为按工程里的开关给全（以前只有显示、效果、调整、3D）。空闲图层的转换模式经脚本读出。
  - Item 套件改为全表按函数名排槽位：类型（纯色也是素材，和 AE 一样）、ID、标志（视频、音频、静帧）、名称（第 8 版起 UTF-16）、尺寸、像素宽高比、时长；合成条目从合成信息回答，图层的源条目从 BAE 发来的信息回答。
- [x] 效果摄像机（2026-12-16，FMT Real Screen 用）：
  - PF Interface 套件的 GetEffectCamera：按 AE 的规则取合成的活动摄像机（最上面、开着、在时间范围内的摄像机图层），没有时为空；GetEffectCameraMatrix 给出摄像机矩阵、到成像平面的距离（缩放）和合成尺寸，没有摄像机时是 AE 的默认摄像机（36 mm 胶片上的 50 mm 镜头，位于合成中心前方"缩放"距离处）。
  - AEGP Camera 套件：GetCameraType（摄像机图层是透视摄像机）、GetDefaultCameraDistanceToImagePlane（宽 × 像素宽高比 × 50/36）。
  - 摄像机和灯光图层发给插件的世界矩阵改为它们自己的（摄像机朝向目标点；`RenderLayer.world_3d`）。以前没有像素的图层退回二维变换，摄像机的 z 丢了。摄像机、灯光图层的对象类型也按 AE 报。
  - 实测（bae mcp + InData Probe，三维纯色层）：没有摄像机时得到默认摄像机 (160, 90, −444.44)、距离 444.44；加一个摄像机图层后得到它的 ID 和 (160, 90, −444.44)（新摄像机在 AE 里的默认位置）。
- [x] 空闲图层的流（2026-12-16）：插件在空闲时拿到的图层，变换属性的流（锚点、位置、缩放、X/Y/Z 旋转、方向、不透明度）可以经 BAE 脚本取值（任意时间，表达式前后都可）、改值、读写表达式和表达式开关，以及问是否随时间变化；名称、单位、类型、范围、可用插值和渲染时一样。摄像机、灯光、材质的流在空闲时还不提供（BAE 脚本没有这些属性组），明确报"空闲时还不提供"。渲染中改值、改表达式仍按 AE 的做法拒绝。Stream 套件第 5 版起表达式是 UTF-16，之前按系统代码页。
  - Mac 实测（Idle Layers 测试插件）：新建空对象的位置读到 (64, 32, 0)（合成中心）；设表达式 "[100, 50]" 后读到 (100, 50, 0)，表达式前仍是 (64, 32, 0)。
- [x] 插件调用日志开关 `BAE_AEX_TRACE=1`（2026-12-16，查 Deep Glow 2 整帧全白，不按插件名特判）：runner 在错误输出（BAE 的日志）里逐行记下每个命令的 in_data 关键字段、输出世界和返回值（含 out_flags/out_flags2），每帧渲染后输入和输出世界每个通道的最小、最大、平均值和全白不透明像素的比例，以及每次调用宿主像素工具（iterate、copy、fill、transform_world、blend、convolve、transfer_rect、composite_rect、预乘、checkout）和 GPU 设备套件时的参数和世界格式。关掉时不计算任何东西。
- [x] AE 插件比在 AE 里慢的原因（2026-12-19，用户反馈；测量方法和数字见 `docs/perf.md` 第 7 节，脚本 `tools/aex-perf/`）：
  - 稳定状态每帧和 AE 持平：插件调用本身一样快，宿主每帧另外约 1.5 ms。差在每次渲染的固定开销：每个 runner 进程的第一帧，插件都要重新做一次性的工作（蓝宝石在这里编译 Metal 计算管线，每个进程 60–600 ms），一次渲染起 3 个 runner。
  - 修复：提前渲染用的 runner 同时在后台启动，每个先在自己的实例上渲染一帧 64×64 预热，渲染线程不再等它们启动或预热。启动不了或者预热时死掉的，这个插件不再提前渲染。输出不变。
  - 计时：`--log bae_aex::timing=debug`（每帧各段）、`BAE_AEX_TIMING=1`（runner 里每个命令）；`BAE_AEX_RUNNERS` 设提前渲染的 runner 数（测量用）。
  - 还没解决：效果自己的 runner 第一帧仍要预热（命令行每次渲染都要）；蓝宝石在 runner 里不接受 AE 的 GPU 路径（`GPU_DEVICE_SETUP` 返回不支持）。Point 参数的默认位置已在下一条修好。
- [x] 点参数的默认位置和 AE 一致（2026-12-19）：插件的 `PF_ADD_POINT` 默认值是图层尺寸的百分比，现在进了效果定义（比例默认值，`ParamFlags::relative_default`，02 的 R02-9），加效果、重置效果时写入“比例 × 图层尺寸”（图层的源尺寸，没有源的图层用合成尺寸；缩放和像素宽高比不影响图层像素）。以前加的、没有存值的点，渲染时按图层范围换算，半分辨率、四分之一分辨率按 AE 的降采样给插件。S_Streaks、S_LensFlare、S_ZapTo、S_WarpChroma 默认参数第 0、15、29 帧和 AE 逐像素一致（数字见 `docs/perf.md` 第 7 节）。`ModelGap::RelativePointDefault` 去掉了。
  - 发现但没改：缩放过的图层半分辨率渲染时，插件效果第 0、1 帧只画出一部分（修复前后一样）。
- [x] 界面里的交互速度（2026-12-19，用户：预览播放和拖参数慢，S_WarpChroma、S_Glow；数字见 `docs/perf.md` 第 7 节）：默认设置下播放和拖参数 BAE 不比 AE 慢。修了两处：查看器播放线程的求值器改参数后不作废，插件提前渲染的帧全被丢掉还占 GPU（4K 完整分辨率播放 7.7 → 13.9–17.7 fps，AE 11.8）；输入分辨率和画面不同时插件只画出一部分（按输入的分辨率换算要画的区域）。
- [x] 交互的默认值（2026-12-19，数字见 `docs/perf.md` 第 7 节）：快速预览默认自适应分辨率（查看器保存用户选的模式）；预览内存缓存默认可占物理内存四分之一（系统至少留 2 GiB，用户设过保留内存的不变），4K 三秒循环第二遍起 30 fps（原来 16–17 fps）；打开项目时按顺序后台预热当前合成里 AE 插件自己的 runner（可用内存少于 2 GiB 不启动）。4K 完整分辨率拖动的“按下到第一帧”主要是拖动阈值（BAE 6 像素，AE 至少 7 像素），上一轮“AE 330 ms”是控件出现的时间，已更正。
- [x] 慢帧不再 10 秒就被停掉（2026-12-19）：先等 10 秒，之后只要 runner 还在用 CPU 就等（30 秒里低于 1 % 才算卡死，最多 10 分钟，拿不到 CPU 时间时 2 分钟）；预览的帧过了 10 秒没人要了（参数、时间、合成变了或播放停了）就停掉 runner 放弃，不算崩溃，导出照旧等；合成里有 AE 插件时，查看器原本在界面线程上直接渲染的帧（通道、曝光、感兴趣区域、渲染时间列、其他 3D 视图）也交给后台线程，界面不等插件。
- [x] runner 的数量和内存（2026-12-19，数字见 `docs/perf.md` 第 7 节）：提前渲染的 runner 共用一份内存预算（物理内存八分之一，每个按帧的 8 倍、至少 64 MiB 计，可用内存少于 2 GiB 不再启动，借不到就在自己的 runner 里渲染、不等）；提前渲染的 runner 空闲 30 秒（包括占着没被取走的帧的）、效果自己的 runner 30 分钟不用（内存不够时 5 分钟）就停掉，用户回来时在后台再预热。十个蓝宝石效果的合成停下后 runner 从 32 个降到 11 个，播放 15.0 → 18.6 fps；停 10 分钟回来第一下 643 ms（5 分钟回收时 5935 ms）。
- [x] 插件渲染失败不再“报告成功”（2026-12-20，#1179）：插件某一帧失败（插件报错、runner 崩溃或被禁用）时，这一帧仍显示没有这个效果的图层，但会记下效果和原因；导出把它们按效果和原因汇总成带帧号的警告（`ExportReport::failed_effects`），`bae render` 的 JSON 报告列出 `failed_effects`，退出码是 2。没人要了而放弃的预览帧不算。
- [x] 插件参数的 AE 种类进效果定义（2026-12-20，[interface] `ParamFlags::ae_type`）：插件宿主记下每个参数声明的 `PF_Param_*`（定点 / 浮点 / 整数滑块、无数据参数），读 .aep 时也记下 AE 写的种类，写 .aep 时先用它。带 AE 插件效果的项目以前根本存不成 .aep（`plugin:id`、`plugin:version` 被当成写不了），现在能存；S_Glow、S_WarpChroma 的定点滑块、颜色、复选框、弹出菜单、点在 AE 26.2.1 里读回全部一致。
- [ ] 下一批：文字轮廓（Text Layer 套件）和 Dynamic Stream（Swarm Builder 用）；.aep 里扁平化的序列数据；零拷贝第 2 步；首选项里加插件文件夹；Options 按钮（DO_DIALOG）；其他时间的参数和像素；按 5090 的 try 结果补 suite。
- [x] Windows 的 PF_PlatData_RES_DLLINSTANCE 返回当前 AEX 的资源模块句柄。独立测试插件在 GLOBAL_SETUP 和 RENDER 均验证了句柄归属。L3tt3rM4pp3r2 可以加载，之后仍缺 Item 套件的尺寸和像素长宽比查询。Keylight 仍缺 ColorParamSuite。
- [x] 插件崩溃时说出在哪里（2026-12-20，#1061：L3tt3rM4pp3r2、Pixel Sorter 4 在 Windows 上访问冲突，故障点不明）：runner 崩溃时在错误输出（BAE 的日志）里记一行，写明 Windows 异常或信号、读写的地址、出错的模块和偏移，以及插件当时在做什么（`GLOBAL_SETUP`、`SMART_RENDER`、载入、空闲钩子）。再记一行栈，是模块加偏移，最多 16 帧：Windows x64 按模块的展开表，macOS 按帧指针。之后照原样结束，BAE 看到的退出不变。BAE 这边的错误也写明 runner 怎么结束的，例如 `the plug-in crashed (access violation, 0xC0000005)`、`(SIGSEGV)`。偏移可以对照插件或 runner 的符号找到函数（macOS 用 `atos -l`）。
  ```text
  bae-aex-runner: crashed during SMART_RENDER: access violation (0xC0000005) reading 0x10 at Effect.aex+0x1a2b3
  bae-aex-runner: stack: Effect.aex+0x1a2b3 < Effect.aex+0x4410 < bae-aex-runner.exe+0x2f00
  ```
- [x] 插件要了什么没拿到（2026-12-20，#1061：Swarm Builder、mocha shape 报 515，FMT Metallic Paint 报 517；515 就是 `PF_Err_INVALID_CALLBACK`，即 runner 给没实现的回调的回答）：日志里每种只记一次，带上插件当时在做的命令。三种情况：
  - 没给的 suite：写出名字和版本。BAE 不认识这个版本时，写出它认识哪些版本（after-effects-sys 里有结构的版本）。
  - 没实现的回调：写出 suite 和序号，以及插件拿到的版本里这个位置的函数名，例如 `callback not provided: AEGP Item Suite #16 (AEGP_GetItemDimensions) during SMART_RENDER`。
  - runner 的函数拒绝了调用：写出代码位置和错误号，例如 `refused a call from the plug-in (aegp/items.rs:120, error 516)`。
- [x] suite 的版本（同一天，对照 SDK 的结构逐个查过 runner 给出的 suite）：
  - PF World Suite v1 的 `new_world` 参数和 v2 不同，以前给的是 v2 的表，v1 的插件会把世界指针当成像素格式读，现在 v1 有自己的表。
  - AEGP Effect Suite 的 `AEGP_DisposeEffect` 在 v1、v2 是第 8 位，v3 起是第 7 位，以前所有版本都按 v1 摆。v3 到 v5 的插件释放效果时拿到 515，调 `AEGP_ApplyEffect` 时跑到释放函数。
  - Effect、Utility、PF AE App 三个 suite 改为按 SDK 每个版本的函数名摆位置，Utility v1、v2、v4 和 App v5、v6（版本号 7 和 1）以前都没有，App 补了 `PF_AppGetLanguage`（`en_US`）。
  - 新给的 suite：PF Color、Color16、ColorFloat（RGB 与 HLS、YIQ 互转，亮度、色相、明度、饱和度），`in_data->utils->colorCB` 以前是未实现的回调，现在也给出同样的函数；PF PointParamSuite、AngleParamSuite（点和角度参数的浮点值）；PF Cache On Load Suite（无事可做）；PF AE Adv Item Suite（时间移动、强制重渲染都不需要做，效果是否启用答“是”）。8 位的换算按 SDK 文档；16 位按 0–32768，浮点按 0–1，这两种文档没写，是推断。
- [ ] 之后：自定义界面（PF_Cmd_EVENT）；.aep 导入时还原为插件效果；按 5090 统计的用量逐个测真实插件（Mocha、BSKLQRLHT、Deep Glow、Unmult、rg shadow）。

## 请求（其他工作流在这里留言）
