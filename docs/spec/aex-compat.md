# AE 插件兼容层设计（`.aex` / `.plugin`）

| 项 | 内容 |
|---|---|
| 工作流 | 20 `interop/aex-compat`（任务书 `docs/workstreams/20-aex-compat.md`） |
| 状态 | **P1 设计与接口预留。** 现阶段 BAE 不加载、不运行任何 AE 插件，兼容层的实现是 P3。 |
| 约束的接口 | 02 `bae-model`（效果参数、状态槽）、04 `bae-render`（渲染图）、19 `bae-plugin` / `sdk/c/bae_plugin.h`（插件宿主与 C ABI）；另涉及 01、06、11/12、15 |
| 代码 | `crates/bae-aex-host`（翻译层数据结构与纯函数，不含 FFI）、`crates/bae-aex-host/bench/roundtrip`（性能测量） |
| 详细调研 | `crates/bae-aex-host/docs/sdk-notes.md`（英文附录：逐个选择器、标志、参数类型、suite、事件，每条都注明公开 SDK 指南的出处） |
| 背景 | `docs/ARCHITECTURE.md` §14（插件体系）、§15（AE 插件兼容）；`docs/spec/plugin-architecture.md`（19 的规格，下文写作"19 规格"） |

## 0. 目的、范围和约定

**目的。** 很多 AE 用户离不开第三方效果插件。BAE 要能在以后加一个兼容层来运行它们，而不必重做核心架构。本文：

1. 根据 Adobe **公开**的 After Effects SDK 文档，说明 AE 效果插件需要宿主提供什么（§3，细节见附录）；
2. 说明兼容层怎样接到 19 的插件宿主上（§2）；
3. 把 AE 的每项能力对照 dev 上已经合并的 02/04/19 接口，分成"已能映射 / 需要预留 / 暂不考虑"（§4）；
4. 把"需要预留"的每一项写成给对应工作流的请求（§5），并与 19 已经提出的请求去重；
5. 测量在 GPU 渲染图里托管一个 CPU AE 效果的代价，说明不用 AE 插件的工程完全不受影响（§6）；
6. 列出实现兼容层之前必须确认的许可与法律问题（§7）；
7. 说明骨架 crate 的内容（§8）。

**优先级**与整个项目一致：性能第一，其次正确，再次是与 AE 的一致性。兼容只能让托管 AE 插件的那几个渲染节点变慢，不能影响别的地方。

**范围。** 效果插件（`PF_*` API）：SmartFX、旧式渲染、参数、序列数据、多帧渲染、GPU 效果、自定义界面。AEGP 通用插件只在别的插件要它的接口时启动（§3.14）。第一版兼容层不做：音频效果、AEGP 面板和菜单、Artisan（3D 渲染器）、AEIO（导入导出插件）。

**资料来源。** 只用公开资料：社区托管的 *After Effects C++ Plug-in SDK Guide*（<https://ae-plugins.docsforadobe.dev/>，内容版权归 Adobe），以及 Apple、Microsoft 和插件厂商的公开文档。附录里每条行为描述都注明出处页面；标注 *(inference)* 的是我们的工程推断，不是文档写明的行为。

**本文和代码刻意不包含的内容。** 不含 SDK 头文件文字、结构体定义、示例代码，也**不含任何 ABI 数值**（选择器编号、标志位位置、错误码数值、suite 名字符串）。`PF_Cmd_SMART_RENDER` 这类 AE 标识符只作为名字出现，用来对照公开指南。添加任何 ABI 细节之前先看 §7。

**术语。**

| 本文用语 | 含义 |
|---|---|
| 兼容层 / 宿主 | 将来的 BAE AE 插件兼容层 |
| 插件 / 效果 | 第三方 AE 效果插件 |
| 模块 | 一个插件二进制文件（Windows `.aex` 或 macOS `.plugin`），可以包含多个效果 |
| 实例 | 效果在某个图层上的一次应用，对应 BAE 的一个 `Effect` Prim |
| 世界（world） | AE 的像素缓冲区（`PF_EffectWorld`） |
| 选择器 | AE 调用插件入口函数时传的命令（`PF_Cmd_*`） |
| 序列数据 | AE 的每实例插件私有数据（sequence data），对应 BAE 的 `state` 槽 |

**编号。** `Rxx-nn`（两位数）是本文向工作流 xx 提出的请求（§5）；19 规格 §23 的请求用一位数，本文写作 `19:R04-1`。`L-nn` 是合规问题（§7）。

## 1. 设计原则

1. **只在用到的地方付出代价。** 工程里没有解析到兼容层的效果时，不存在任何 AE 代码、扫描、线程、暂存内存或同步点（§6.5）。§5 的每条预留都按节点、按 Prim 或按模块启用。
2. **翻译，不另起一套。** AE 概念映射到 BAE 本来就有的通用机制上：不透明的实例状态槽、带输入声明的 ROI 协商、CPU 节点、原生 GPU 互操作、自定义绘制区域。原生效果和 BAE 插件同样用这些机制。兼容层是架在 02/04/19 之上的翻译器，不是第二套效果系统（19 规格 §0、§9）。
3. **默认进程外运行。** 隔离崩溃，能运行其他架构的二进制，代码签名也能分开（§2.4）。只有用户明确信任的模块才进程内运行。
4. **GPU 仍然是主路径。** CPU AE 效果的像素在 GPU 上转换成插件要求的布局，直接写进可映射的内存（§6）。支持 GPU 的 AE 效果在 BAE 自己的 Metal / D3D12 设备上渲染，不经过 CPU（§3.11）。
5. **不丢用户数据。** 不能运行的 AE 效果（没安装、架构不对、崩溃、兼容层未启用）变成占位效果，保留全部参数值、关键帧、表达式和序列数据，工程导回 AE 时原样还原（19 规格 §20）。
6. **净室实现。** 只用 BAE 自己的命名和数据结构；AE 的 ABI 只出现在将来单独评审的 FFI 层里（§7、§8）。

## 2. 总体结构：兼容层怎样接到 19 的插件宿主上

### 2.1 分层

```text
 AE 工程导入（15）/ 用户在效果面板里应用效果
        │  match name（AE 效果的唯一标识，例如 "VENDOR Fancy Glow"）
        ▼
 bae_model::EffectRegistry（02）── 参数定义 EffectDef：UI、Agent、导入、占位都看它
        ▲ 注册                       效果实例 = Effect Prim：match_name、plugin:id/version、
        │                            param:NNNN 属性、state（序列数据）
 ┌──────┴───────────────────────────────────────────────────────────────┐
 │ 19 插件宿主 bae-plugin：发现、信任、加载/卸载、版本选择、占位         │
 │                                                                       │
 │   插件包 bae.aex-compat（P3，可选组件，单独分发）                     │
 │   ├─ 适配器（进程内，原生插件，bae-plugin-sdk / C ABI）               │
 │   │    · 扫描 AE 插件目录，读 PiPL（不执行插件代码）                   │
 │   │    · 每个 AE 效果动态注册一个效果贡献（R19-03）                    │
 │   │    · 把 BaeEffectVTable1 回调翻译成 AE 选择器（§2.5）              │
 │   │    · bae-aex-host 的类型和转换都在这里                            │
 │   └─ bae-aex-runner 辅助进程（每个 AE 模块一个；与 19 的              │
 │        bae-plugin-runner 共用传输层）：加载 .aex/.plugin，调用入口函数 │
 └──────┬───────────────────────────────────────────────────────────────┘
        ▼ 注册实现
 bae_render::EffectLibrary（04）── 节点调用 Arc<dyn bae_render::Effect>
        · CPU 路径：GPU 转换 → 暂存缓冲区 → 插件 → 上传 → GPU 转换（19 规格 §10.6）
        · GPU 路径：bae.gpu.native 交出 Metal / D3D12 设备和缓冲区（19 规格 §12）
```

要点：

- 对 02 来说，AE 效果就是一个普通的 `EffectDef`：`match_name` 是 AE 的 match name（逐字节保留，不像 BAE 插件那样加 `<plugin-id>/` 前缀，见 R19-03），`plugin.id` 是 `bae.aex-compat`，参数 ID 是 AE 的 disk id。转换代码是 `bae_aex_host::model::effect_def`（§8），已经对照合并的 02 类型编译和测试。
- 对 04 来说，AE 效果节点和其他效果节点没有区别，都是 `Arc<dyn bae_render::Effect>`。CPU 往返只发生在这个节点上。
- 对 19 来说，兼容层是一个原生插件。它的回调和 19 规格 §8 的效果生命周期一一对应（§2.5），19 的 C ABI 不需要为 AE 加任何专用接口。唯一的新需求是**动态贡献**：效果列表在扫描 AE 插件目录之后才知道，不能写在 manifest 里（R19-03）。

### 2.2 为什么兼容层是一个单独分发的插件包

| 方案 | 优点 | 缺点 | 结论 |
|---|---|---|---|
| **单独分发的原生插件包 `bae.aex-compat`**（与 FFmpeg 插件的做法相同） | 主安装包体积为 0；许可和法律风险与核心隔离（L-50）；可以单独发版、单独禁用；用 19 的 C ABI，正好检验 ABI 是否够用 | 需要 19 支持动态贡献（R19-03） | **采用** |
| 编译进应用的 Rust 组件（像内置效果一样直接注册） | 不需要动态贡献 | 主程序增加体积；兼容层的合规问题和主程序绑在一起；没法单独关闭下载 | 不采用 |

兼容层默认不安装、不启用。用户打开含 AE 第三方效果的工程时，这些效果先显示为占位，并提示"需要 AE 插件兼容层"；用户安装并启用后，效果按 §2.3 的顺序重新解析，工程数据不变。

### 2.3 效果解析顺序

导入 AE 工程或打开工程时，按 match name 依次查找（ARCHITECTURE §15，代码 `bae_aex_host::resolve`）：

1. **BAE 原生实现**（07 内置效果，按 15 的映射表）。
2. **已安装的 BAE 插件**：manifest 的 `ae_match_names` 声明可以替代这个 AE 效果（19 规格 §5.3）。
3. **兼容层**：已安装、已启用，找到可用的 AE 模块（架构匹配、用户已信任）。
4. **占位**：保留全部数据（19 规格 §20，`EffectStatus::MissingPlugin`）。

规则：

- Adobe 第一方效果**永远不交给兼容层**，只能走 1、2 或 4（L-30）。兼容层扫描时跳过它们，看两样：文件在 AE 自带的文件夹里（`Plug-ins` 下的 `Effects`、`Extensions`、`Format`、`Keyframe`），并且文件自己写着是 Adobe 做的（Windows 看版本信息里的公司，macOS 看 bundle 的标识）。**不能只看名字**：match name 以 `ADBE ` 开头的不全是 Adobe 的，别人从 SDK 示例改出来的插件常留着这个开头（`ADBE Checkout`、`ADBE TMR_Chromabba`、`ADBE A_Bayangan`）。AE 26.2.1 的 Windows 版里，自带的 280 多个效果和格式文件都写着公司，名字以 `ADBE ` 开头又带 PiPL 的反而只有别人的。
- 文档只记录"偏好"（自动 / 原生 / 某个 BAE 插件 / 原版 AE 插件，R02-09），不记录本机解析结果；同一个工程在不同机器上可以解析到不同实现，界面上要能看出来。
- 打开或同步一个工程**永远不会**自动加载未经用户同意的二进制（L-43）：模块没被信任时，效果先是占位，状态为"需要确认"。

### 2.4 进程模型

ARCHITECTURE §15 要求 AE 插件优先进程外运行。19 的进程外模式（19 规格 §15）对 AE 插件默认开启。§6.6 的测量说明，用共享内存放帧数据时，进程外每次调用只多约 4 µs。

**为什么默认进程外：**

| 原因 | 说明 |
|---|---|
| 崩溃隔离 | AE 插件是按"在宿主进程内运行"写的原生代码。插件崩溃、堆损坏或卡死不能带走 BAE 和未保存的协作编辑。 |
| 其他架构的二进制 | 只有单独的进程才能在 Apple Silicon 上用 Rosetta 2 运行只有 x86_64 的 `.plugin`，或在 Windows on ARM 上运行 x64 `.aex`。进程内加载要求架构与主程序相同（§3.1）。 |
| 代码签名 | 经过公证、启用 hardened runtime 和库验证的 BAE 不能加载其他开发者签名的动态库，除非加一个削弱安全性的 entitlement。让辅助进程单独带这个 entitlement，主程序保持库验证（L-36）。 |
| 许可和 DRM | 商业插件会做许可检查、联网、调用安装器的辅助程序。放在辅助进程里能限制它们看到的东西，也方便观察。 |
| 全局状态 | AE 插件按模块保存全局数据，不支持多帧渲染的插件按模块串行。一个模块一个进程正好对应。 |

**形态：**

- **隔离单位**：一个 AE 模块（二进制）一个辅助进程 `bae-aex-runner`，模块里所有效果的所有实例共用。
- **帧数据**：放在共享内存的帧槽里（`process::FrameSlot`）。帧槽按插件要求的世界布局排列、页对齐，辅助进程把这块内存直接交给插件。理想情况下 GPU 暂存缓冲区就分配在这块共享内存里（R01-02、R04-06），整个过程没有额外拷贝。
- **控制消息**：小的序列化消息，通过管道或本地套接字传递（`HostToSandbox` / `SandboxToHost`）。调用消息带选择器、实例、`in_data` 的必要字段和输入输出帧槽；返回消息带错误、`out_data` 的必要字段，以及选择器产生的扁平序列数据。
- **需要宿主状态的回调变成同步 RPC**（`CallbackKind`）：在其他时间取参数值、SmartFX 预渲染时取图层边界、渲染时取图层像素、读写工程的 suite 函数。每次约 4 µs。逐像素的 suite（迭代、采样、世界变换、填充、ANSI、颜色）在辅助进程里本地实现，不走 RPC。
- **中止和进度**：宿主可以随时发 `Abort`；插件轮询中止回调时得到"已中断"。进度通过 `Progress` 回传。
- **并发**：声明了多帧渲染线程安全的模块，辅助进程用自己的线程池并发处理多个渲染调用，每个在途调用一条控制通道；否则按模块串行（`Concurrency::SerialPerModule`）。
- **状态**：辅助进程保存"活"的序列数据，宿主只保存扁平形式，也就是 02 的 `state` 槽。辅助进程重启后，每个实例都从最近一次的扁平状态重建（`SEQUENCE_RESETUP`）。

**故障处理：**

| 事件 | 宿主行为 |
|---|---|
| 渲染时辅助进程崩溃 | 这一帧该节点直通输入并显示错误标记（19 规格 §10.10）；报告错误；辅助进程重启，所有实例从扁平状态重建（`CrashPolicy::RestartAndResetup`）。 |
| 短时间内反复崩溃 | 超过阈值后本次会话禁用该模块，效果显示为占位，参数数据全部保留（`CrashPolicy::Disable`）。 |
| 卡死 | 每个调用有看门狗。超时后先中止，再杀掉并重启辅助进程。界面调用和渲染调用的超时不同。 |
| 插件自己开窗口（Windows） | 读插件、画帧、空闲回调、更新控件用的辅助进程在一张不显示的桌面上（`bae_platform::unseen`），它们和它们起的程序开的窗口都在那里，拿不到用户桌面的前台和键盘。用户点了按钮、选项、“关于”才用用户桌面上的进程；点自绘控件、改参数先在不显示的桌面上做，真的开了窗口，就换到用户的桌面上重做一次；之后它自己要更新控件时，又回到看不见的地方。那边的窗口开着不走（消息框半秒，别的 5 秒），就当它在等人：左下角说是哪个插件、写了什么，点“打开窗口”后插件在用户的桌面上重新起一次。等人的插件不占读取的位子，也不算卡死。空闲回调里弹的也一样：BAE 不跟着停（回调在它自己的线程上），左下角照样说。看不见的桌面上有一个不显示的主窗口，给插件当它的对话框的父窗口。BAE 结束后，还在那里等人的插件 10 秒后跟着结束。环境变量 `BAE_AEX_SEEN` 让所有窗口照旧露面，查问题用。 |
| 辅助进程起不来（没有对应架构、签名问题） | 解析落到占位（`resolve::Resolution::Missing`），不丢数据。 |

**进程内模式**（`HostingMode::InProcess`）：只用于用户明确信任、且有本机架构代码的模块，省掉每次回调的 IPC。协议类型不变，只换传输方式。`HostingMode::TranslatedSandbox` 是同一个辅助进程协议在 Rosetta / x64 仿真下运行。

**GPU 效果的限制**：19 的进程外模式不支持 `bae.gpu.native`（没有共享设备，19 规格 §15.3）。第一版兼容层里，AE GPU 效果只在进程内模式走 GPU 路径；进程外时清掉"GPU 可用"，走 CPU 路径。跨进程共享 GPU 缓冲区和栅栏（R01-02）是 P3 再评估的优化。

### 2.5 生命周期对应

19 规格 §9.1 给出了 AE 选择器到 BAE 回调的完整映射，`bae_aex_host::selector::LifecycleHook` 用代码表达同一张表，测试会读取 `sdk/c/bae_plugin.h` 核对回调名（回应 19 的请求 19:R20-1）。**核对结论：19 的效果接口够用，不需要为 AE 增加专用回调。** 下表只列兼容层内部要额外处理的地方：

| BAE 回调（19） | AE 选择器 | 兼容层要做的事 |
|---|---|---|
| `global_setup` | `GLOBAL_SETUP` | 把能力标志翻译成 `BaeEffectDescription`（`caps::EffectCaps::requirements`）；检查与 PiPL 声明是否一致。 |
| `define_params` | `PARAMS_SETUP` | 参数定义经 `model::effect_def` 转成 `EffectDef`；`params[0]`（输入图层）不进定义列表。 |
| `instance_create`（EDIT，空状态） | `SEQUENCE_SETUP` | AE 效果一律声明 `STATEFUL`。 |
| `instance_create`（EDIT 或 RENDER，带状态） | `SEQUENCE_RESETUP` | 载入、粘贴、复制、远端修改时都从 `state` 字节重建。 |
| `instance_serialize` | `GET_FLATTENED_SEQUENCE_DATA` 或 `SEQUENCE_FLATTEN` | 19 约定序列化**不破坏**实例。插件支持非破坏性导出时用它；否则先 `SEQUENCE_FLATTEN`，紧接着 `SEQUENCE_RESETUP` 恢复活状态。 |
| `instance_destroy` | `SEQUENCE_SETDOWN` | — |
| `pre_render` | `SMART_PRE_RENDER`，或旧式插件的 `FRAME_SETUP` | 旧式插件没有 ROI 协商：兼容层按"整层输入"申请输入，并根据插件返回的输出尺寸和原点合成 `result_rect`。 |
| `render_cpu` | `SMART_RENDER` 或 `RENDER` | 输入、输出世界放在 04 交来的 CPU 缓冲区（或共享内存帧槽）里，布局和位深按插件声明。 |
| `render_gpu` | `SMART_RENDER_GPU` | 只在进程内模式（§2.4）。GPU 世界是线性缓冲区（BGRA、每通道 32 位浮点），兼容层用 `bae.gpu.compute` 在纹理和缓冲区之间转换（`shaders::CONVERT_WGSL`）。 |
| `release_frame_data` | `FRAME_SETDOWN`（旧式） | SmartFX 插件自己在渲染后释放帧数据，兼容层只释放自己的记录。 |
| `param_changed` | `USER_CHANGED_PARAM` | 插件在回调里改写的其他参数作为同一个命令里的操作（一个撤销步骤）。 |
| `update_params_ui` | `UPDATE_PARAMS_UI` | 只能改界面状态（隐藏、禁用、改名），不进文档。 |
| `query_dynamic_flags` | `QUERY_DYNAMIC_FLAGS` | 只接受文档允许动态变化的那几个标志。 |
| `gpu_device_setup` / `gpu_device_setdown` | `GPU_DEVICE_SETUP` / `GPU_DEVICE_SETDOWN` | 插件不返回 GPU 数据 = 在这个设备上退出 GPU 路径。 |
| `message` | `ABOUT`、`DO_DIALOG`、`COMPLETELY_GENERAL` | 分别对应 `bae.about`、`bae.options_dialog` 和插件自定义消息。 |
| `get_dependencies` | `GET_EXTERNAL_DEPENDENCIES` | 供"收集文件"和 `.baez` 打包（21）使用。 |
| `BaeArbitraryVTable1` | `ARBITRARY_CALLBACK` | 新建/释放/复制/扁平化由宿主按字节处理；插值、比较、文本转换调用插件。 |
| 保留的 `ui_event` + `bae.draw`（ABI 0.2） | `EVENT` | 自定义界面，见 §3.12。 |
| 保留的 `BAE_KIND_AUDIO_EFFECT` | `AUDIO_*` | 第一版不支持，显示为占位。 |

线程级别：支持多帧渲染的插件声明 `BAE_THREADING_CONCURRENT`（需要可写序列数据的插件，由兼容层给每个渲染线程一份私有副本）；不支持的插件声明 `BAE_THREADING_SERIAL_GLOBAL`，兼容层内部再加一把模块级的锁（同一个二进制里的多个效果共享全局数据）。代码：`caps::Concurrency::bae_threading`。

### 2.6 一帧 CPU AE 效果的数据流

```text
上游节点输出（GPU 纹理，RGBA16F 预乘，工作色彩空间）
   │ 只转换协商后的区域（ROI）
   ▼ GPU 计算着色器 CONVERT_WGSL：通道顺序、位深、取值范围（8 位 / 16 位 0–32768 / 32 位浮点）
暂存缓冲区（可映射；理想情况下就是与辅助进程共享的内存）
   │ map 读回（异步、双缓冲）
   ▼
辅助进程：插件入口函数（SMART_RENDER），就地读写世界
   │
   ▼ 上传 + GPU 转换回工作格式
下游节点
```

渲染图在 CPU 节点处把 GPU 工作拆开：插件在 CPU 上运行时，其他分支和后续帧的 GPU 工作继续提交（19 规格 §10.6，R04-05）。GPU AE 效果没有读回和上传，只有 GPU 上的格式转换（几微秒）。

## 3. SDK 调研摘要

每小节是结论性摘要，末尾注明附录 `crates/bae-aex-host/docs/sdk-notes.md` 里的详细章节（"附录 §N"），那里逐条注明公开指南的出处。

### 3.1 二进制形态、架构与打包差异

| 平台 | 形态 | 要点 |
|---|---|---|
| Windows | `.aex`：一个 DLL，只导出入口函数 | PiPL 由 Adobe 工具从 `.r` 编译成资源，属性按 macOS 字节序存放。x64 和 ARM64 是两个不同的文件。 |
| macOS | `.plugin`：一个 bundle，内含 Mach-O 可执行文件 | 可以是 arm64 + x86_64 通用二进制。PiPL 用 Rez 编译进资源。macOS 15 起 AE 拒绝加载未签名的插件。 |
| 两者 | 一个文件可以有多个 PiPL | 多个效果（以及 AEGP）可以放在同一个二进制里，所以"模块 → N 个效果"。新版 SDK 还有"代码注册"入口，运行时注册效果，不依赖 PiPL。 |

**架构**：PiPL 为每种架构写一个入口描述（macOS Intel/ARM、Windows x64/ARM64）。只有"PiPL 有该架构的入口"并且"二进制里有该架构的代码"时才能用，两者取交集。AE 从不在进程内运行其他架构的插件。BAE 的对应办法（`pipl::hosting_feasibility`）：

| BAE 进程 | 插件有 | 运行方式 |
|---|---|---|
| macOS arm64 | arm64 或通用二进制 | 本机辅助进程，或（信任时）进程内 |
| macOS arm64 | 只有 x86_64 | Rosetta 下的 x86_64 辅助进程（Apple 计划在 macOS 27 之后收缩 Rosetta 的通用支持，L-38） |
| Windows x64 | x64 | 本机 |
| Windows ARM64 | ARM64 或 ARM64X | 本机 |
| Windows ARM64 | 只有 x64 | x64 仿真下的辅助进程，只走 CPU 路径 |
| 任意 | 没有匹配的代码 | 不支持，显示为占位 |

**安装位置**：Adobe 公共插件目录（与 Premiere、Media Encoder 共享；macOS 是 `/Library/Application Support/Adobe/Common/Plug-ins/7.0/MediaCore/`，Windows 从注册表读路径）和 AE 自己的 `Plug-ins` 目录。AE 最多向下扫描 10 层，跳过名字以括号结尾的目录（以及 macOS 上以 `¬`、Windows 上以 `~` 开头的目录）。BAE 让用户自己添加扫描目录，不默认扫描 AE 安装目录里的 Adobe 第一方插件（L-30）；扫描在后台进行，不阻塞启动，结果按（路径、大小、修改时间、内容哈希、架构）缓存。

Windows 上 AE 的位置依次看：`Program Files\Adobe`，安装程序写的 `SOFTWARE\Adobe\After Effects\<版本>\InstallPath`，`App Paths\AfterFX.exe` 和 `.aep` 的打开命令（没有用安装程序装的 AE 可能只有这两样）；一个在用的都没有时，再看各个硬盘的根目录、`Adobe`、`Program Files`、`Program Files\Adobe`。AE 不跟随 Windows 的快捷方式（`.lnk`），BAE 也不；符号链接和目录联接两边都跟随。

**没能启动的插件**：按文件记在 `aex-plugins.json` 里，下次启动排在最后再试一次，因为它缺的东西（运行库、旁边的 DLL、显卡驱动）那时可能有了。三种不自己再试，等用户点“重新查找”：缺的是 BAE 没有的 suite，用户关掉了插件自己的窗口（`GLOBAL_SETUP` 返回 512），上次占满了内存。连续三次启动都崩溃的也是。Windows 说找不到模块时，runner 读插件的导入表，逐个试，写明是哪几个 DLL。

附录 §2.1、§15。

### 3.2 入口函数与命令选择器

插件只有一个入口函数（通常叫 `EffectMain`），宿主每次调用传一个命令选择器和几块数据：`in_data`（宿主提供的信息和回调）、`out_data`（插件回报的信息）、参数数组、输出世界，以及随选择器变化的 `extra`。返回值是错误码。

| 组 | 选择器 | 时机 |
|---|---|---|
| 全局 | `ABOUT`、`GLOBAL_SETUP`、`GLOBAL_SETDOWN`、`PARAMS_SETUP` | 第一次使用效果时初始化、报告版本和能力标志、定义参数；退出或卸载时释放 |
| 实例（序列） | `SEQUENCE_SETUP`、`SEQUENCE_RESETUP`、`SEQUENCE_FLATTEN`、`GET_FLATTENED_SEQUENCE_DATA`、`SEQUENCE_SETDOWN` | 应用效果、载入/复制/预合成、保存、给渲染线程传数据、删除 |
| 帧（旧式） | `FRAME_SETUP`、`RENDER`、`FRAME_SETDOWN` | 每帧；`RENDER` 只有 8/16 位 |
| 帧（SmartFX） | `SMART_PRE_RENDER`、`SMART_RENDER`、`SMART_RENDER_GPU` | 先协商区域和输入，再渲染；支持 32 位浮点和 GPU |
| GPU | `GPU_DEVICE_SETUP`、`GPU_DEVICE_SETDOWN` | 每个 GPU 设备一次 |
| 界面与消息 | `EVENT`、`USER_CHANGED_PARAM`、`UPDATE_PARAMS_UI`、`DO_DIALOG`、`ARBITRARY_CALLBACK`、`GET_EXTERNAL_DEPENDENCIES`、`COMPLETELY_GENERAL`、`QUERY_DYNAMIC_FLAGS` | 自定义界面事件、受监视参数变化、刷新参数界面、选项对话框、任意数据参数操作、外部依赖、AEGP 私有消息、动态标志 |
| 音频 | `AUDIO_SETUP`、`AUDIO_RENDER`、`AUDIO_SETDOWN` | 第一版不支持 |

宿主自己也要遵守调用顺序：先 `GLOBAL_SETUP` 再别的；实例选择器之前必须有 `SEQUENCE_SETUP` 或 `RESETUP`；每个 `RENDER` 夹在 `FRAME_SETUP` 和 `FRAME_SETDOWN` 之间；`GLOBAL_SETDOWN` 之后不能再调用。`selector::ProtocolTracker` 在测试里检查这些规则。很多选择器有"先在 PiPL 和 `GLOBAL_SETUP` 里声明对应标志，宿主才会发"的前提（附录 §3.2）。

runner 起停插件时另外守三条（2026-12-22）：

- Windows 上，载入插件之前先启动 GDI+（`gdiplus.rs`），和 AE 一样；有的插件直接用它画自己的窗口，不自己启动（Optical Flares）。
- `GLOBAL_SETUP` 失败的效果不发 `GLOBAL_SETDOWN`：它没有全局数据，发了会空指针崩溃（Cineware）。失败原因后面写明它要了哪些 BAE 没有的 suite（`ipc::NOT_PROVIDED`），界面据此用中英文提示。
- 带表达式的参数在别的时间的值：插件在 `SMART_PRE_RENDER` 里要过图层画面或任何参数的时间，加上最早那一步之前的一步，BAE 都把表达式的值算好一起给（`ParamKeys::samples`）。只在渲染中才问的，第一次用 64×64 的小图试跑一遍，记下离这一帧多远；之后每帧按同样的距离准备。仍然没有的时间给最近的值，下一帧补上，不再让整帧失败。关键帧参数不受影响，一直是按曲线算的。
- 图层参数选的图层，插件在 `SMART_PRE_RENDER` 里可以要它在别的时间的画面（模拟类插件一次要前面每一步的），BAE 按要的时间渲染好再给；画面不变的图层只传一份（`FrameContext::same`），总量超过可用内存一半时这一帧报错。图层在别的时间的位置（`AEGP_GetLayerToWorldXform`）还没有，镜头、有动画的图层属性、蒙版（`PF_CheckoutPath` 和 AEGP 蒙版流）、文字轮廓也是：都给这一帧的，不拒绝，会动的在日志里各记一次（`gaps::as_now`）。拒绝的话插件通常整帧放弃，画面上就没有效果。旧式（非 SmartFX）插件在渲染中要别的时间的画面仍然报错。
- 插件的代码载入后不再卸载，进程直接结束：各个库的退出处理函数会互相调用，先卸载的那个就成了空地址（蓝宝石）。扫描时读完参数也不发 `GLOBAL_SETDOWN`，结果传回后进程就结束。
- 用户改完一个参数（拖动只算松手那一次），声明了 `SUPERVISE` 的参数发 `USER_CHANGED_PARAM`，声明了 `SEND_UPDATE_PARAMS_UI` 的插件接着收到 `UPDATE_PARAMS_UI`（`DialogAction::Changed`、`Update`）。撤销、重置和套用预设之后只发后一个。脚本给参数设值（`setValue`、`setValueAtTime`、`setValueAtKey`、`setValuesAtTimes`、`addKey`）时，和 AE 26.2.1 一样当场发 `USER_CHANGED_PARAM`，插件答完脚本才往下走，值没变也发；时间是关键帧的时间，`setValuesAtTimes` 先按第一个关键帧发一次，再按合成的当前时间发一次；表达式、删除关键帧、复制图层不发（`ScriptApplication::parameter_set`）。播放头在图层的入点之前或出点之后，照样发。每个插件文件用一个单独的 runner 回答，最后一次之后留两分钟，不占渲染用的那个；界面不等它。插件改的参数和控件状态并入用户那一步撤销；用户在它回答之前又改过的参数，以用户的为准。旧工程和 .aep 里的效果第一次显示在效果控件里时问一次控件状态，不算用户的修改，工程也不会因此变成“未保存”。
- 不支持 Cineware（2026-12-22 用户决定）：扫描时按文件名 `Cineware_AE_*` 和 match name `CINEMA 4D Effect` 跳过，不启动 runner，不提示（`bae_model::effect::left_out`）。工程里的实例原样保留、按没有这个效果渲染，打开工程的缺失列表里不列，只有效果控件写一行“BAE 不支持 Cineware”。mocha shape（match name `ISL MochaShapeImporter`）同样处理：它要 Adobe 没有公开的 `PF AE Private Effect Suite`，没有就报 515。

启动时在后台读插件的参数（`catalog::register_installed`）不和用户抢处理器：

- 同时最多两个 runner，优先级低（macOS nice 10，Windows 低于标准）。因为别的程序可能占着处理器，载入的时限放宽到 60 秒。
- 用户播放、拖动、打字或滚动时不开始读下一个，停下 1 秒后继续（`bae_gpu::warm_up::user_is_busy`）。只移动鼠标不算。已经在读的那个会读完。
- 打开的工程用到的插件排在最前面，播放时也读，用正常优先级（`PendingRegistrations::first`）；导入 `.aep` 时要用的由读工程的线程直接读。
- 缓存里有的直接注册，不受上面限制。

附录 §2.2、§3、§4。

### 3.3 PiPL 资源

PiPL 是一份属性列表，宿主**不执行插件代码**就能读出：种类（效果 / AEGP / …）、显示名、分类、match name、各架构的入口函数名、效果版本、构建所用的 API 规格版本、两组全局能力标志，以及新版 SDK 的支持网址、搜索关键词和简短说明。PiPL 里的能力标志必须与 `GLOBAL_SETUP` 时插件设置的一致。

有的插件（Continuum 的 63 个）PiPL 里长度写得不对，照长度一项项读会读歪，AE 却认得。BAE 先照长度严格读；读不通，或者缺种类、名字、匹配名、入口时，再按每一项开头的厂商标记（`8BIM`）重新对齐读一遍（`bae_aex_host::binary::read_pipl`）。取到的名字不可打印就算读不出来。没有匹配名或匹配名是空的，AE 26.2.1 启动时弹错误窗口，BAE 不列出，日志里写原因。

match name 是效果的永久身份：7 位 ASCII，逐字节比较，不做大小写或 Unicode 归一化；`ADBE ` 前缀本来留给 Adobe，但别人的插件也有用的（§2.3）。工程里保存的就是它。

BAE 用法：扫描时只解析 PiPL，生成 `pipl::PluginDescriptor`，可以在不加载任何代码的情况下列出效果；真正加载发生在用户第一次使用、并且已信任该模块时。

附录 §2.3–§2.6。

### 3.4 能力标志

插件在 `GLOBAL_SETUP` 时用两组标志声明能力，其中一部分可以通过 `QUERY_DYNAMIC_FLAGS` 按参数状态动态改变。和宿主设计关系最大的几类：

| 类别 | 标志（公开名称） | 对宿主意味着什么 |
|---|---|---|
| 渲染模型 | `SUPPORTS_SMART_RENDER`、`DEEP_COLOR_AWARE`、`FLOAT_COLOR_AWARE` | SmartFX 还是旧式；支持 16 位、32 位 |
| 区域 | `PIX_INDEPENDENT`、`I_EXPAND_BUFFER`、`I_SHRINK_BUFFER`、`REVEALS_ZERO_ALPHA` | 能否分块、输出能否超出输入、能否裁掉透明区域 |
| 时间 | `NON_PARAM_VARY`、`WIDE_TIME_INPUT`、`I_USE_SHUTTER_ANGLE` | 缓存能否跨时间复用；要不要在其他时间取输入 |
| 场景 | `I_USE_3D_CAMERA`、`I_USE_3D_LIGHTS` | 缓存键要包含摄像机、灯光 |
| 线程 | `SUPPORTS_THREADED_RENDERING`、`MUTABLE_RENDER_SEQUENCE_DATA_SLOWER` | 能否多帧并行；渲染时要不要可写的序列数据 |
| GPU | `SUPPORTS_GPU_RENDER_F32`、`SUPPORTS_DIRECTX_RENDERING` | 有 GPU 路径；Windows 上支持 DirectX |
| 界面 | `CUSTOM_UI`、`SEND_UPDATE_PARAMS_UI`、`I_DO_DIALOG` | 自定义绘制、参数界面刷新、选项对话框 |
| 其他 | `I_HAVE_EXTERNAL_DEPENDENCIES`、`SUPPORTS_QUERY_DYNAMIC_FLAGS` | 外部文件；动态标志 |

逐项映射到 19 的 `BAE_EFFECT_FLAG_*` 见 19 规格 §9.2；推导出的渲染节点需求见 `caps::EffectCaps::requirements`。附录 §2.7–§2.9。

### 3.5 参数类型与标志

参数在 `PARAMS_SETUP` 里逐个定义，`params[0]` 永远是效果所在图层（输入）。每个参数有类型、名字（最多 31 字节）、行为标志、界面标志、可选的自定义界面尺寸，以及一个**稳定的 disk id**：插件升级时调整参数顺序也不会让旧工程错位（如果第一个参数的 id 是 0，AE 给所有参数按 1、2、3… 编号）。同一个 id 给了两次时，AE 工程里第二个参数的编号是 id + 1000（AE 26.2.1 实测，Deep Glow 2 有三个这样的参数）；给第三次、或 id + 1000 已被占用时 AE 怎么编没有测过，BAE 再往后加 1000。

| AE 类型 | 值 | BAE（`bae_model::ParamKind`） |
|---|---|---|
| 图层 | 引用同一合成里的图层（或"无"、"本图层"），像素要另外 checkout | `Layer` |
| 整数滑块 / 定点数滑块 / 浮点滑块 | 有效范围和滑块范围分开；显示精度、百分比或像素显示 | `Slider`（`integer` 区分） |
| 角度 | 度，可以多圈 | `Angle` |
| 复选框 | 只能保持插值 | `Checkbox` |
| 颜色 | 8 位 RGB；另有浮点（HDR）读写 suite | `Color` |
| 点 / 3D 点 | 图层像素；默认值按图层尺寸的比例给出 | `Point` / `Point3d` |
| 弹出菜单 | 从 1 开始的序号；`(-` 是分隔线，也占一个序号 | `Popup` |
| 参数组开始 / 结束 | 可折叠的分组，可嵌套 | `GroupStart` / `GroupEnd` |
| 任意数据 | 插件定义的字节；插值、比较、文本转换由插件实现 | `ArbitraryData` |
| 路径 | 引用本图层的一个蒙版 | `Path` |
| 按钮 | 没有值，按下等于一次受监视的修改 | `Button` |
| 无数据 | 只占位，通常配合自定义界面 | **没有对应**（R02-01） |

重要标志：`CANNOT_TIME_VARY`（不能设关键帧）、`CANNOT_INTERP`（只能保持插值）、`SUPERVISE`（值变化时通知插件）、`START_COLLAPSED`、`USE_VALUE_FOR_OLD_PROJECTS`（参数出现之前保存的工程用另一个值），界面标志 `TOPIC` / `CONTROL`（自绘标题行 / 控件区）、`STD_CONTROL_ONLY`（标准控件但没有关键帧数据流）、`INVISIBLE`、`DISABLED`。隐藏、禁用、改名可以在运行时通过参数界面更新改变，这些是界面状态，不进文档。

逐项转换和差距见 §4.3 和 `bae_aex_host::model`。附录 §5。

### 3.6 像素世界与位深

AE 的像素世界（`PF_EffectWorld`）是 CPU 内存里的打包缓冲区：宽、高、行字节数（rowbytes，可能有填充）、像素格式、原点和降采样信息。

| 位深 | 通道 | 取值范围 | 备注 |
|---|---|---|---|
| 8 位 | ARGB，每通道 1 字节 | 0–255 | — |
| 16 位 | ARGB，每通道 2 字节 | **0–32768**（不是 0–65535） | AE 特有的"15 位 + 1"范围 |
| 32 位浮点 | ARGB，每通道 4 字节 | 0.0–1.0，可以超出（HDR） | 只有 SmartFX 插件能拿到 |

- **通道顺序是 ARGB**，BAE 的工作纹理是 RGBA。GPU 世界（`SMART_RENDER_GPU`）则是线性缓冲区，BGRA、每通道 32 位浮点（"BGRA128"）。
- **预乘 alpha**：AE 的世界是预乘的，插件需要时自己去预乘。透明像素的 RGB 默认可以被清零，除非插件声明 `REVEALS_ZERO_ALPHA` 或请求保留。
- **色彩空间**：插件看到的是工程的工作色彩空间里的编码值（可能是非线性的 sRGB，也可能是线性化的），宿主不替插件转换。所以 BAE 要能告诉插件当前工作空间是什么（R06-01），而且只在插件需要不同编码时才插入转换（R06-02）。
- **位深协商**：插件按标志声明支持哪些位深，宿主选一个。BAE 的选择规则（`caps::EffectCaps::preferred_cpu_depth`）：在 16 位浮点的工作图里，支持 32 位的插件给 32 位（无损），否则给 16 位，再否则 8 位。需要精确 16 位链路的用户要开 RGBA32F 工作模式（04 已支持 `WorkFormat::Rgba32Float`）。
- **宿主要提供的图像服务**：分配世界、逐像素迭代（多线程）、采样、合成和混合、填充、颜色转换等 suite。这些都在辅助进程里本地实现（§2.4）。

转换代码：`pixel`（CPU 参考实现，逐位测试）和 `shaders::CONVERT_WGSL`（GPU 实现，与 CPU 参考逐位一致）。附录 §6、§11.8。

### 3.7 SmartFX

SmartFX 把一帧分成两步：

1. **预渲染**（`SMART_PRE_RENDER`）：宿主给出请求区域；插件对每个要读的输入调用 `checkout_layer`（指定图层、时间、区域），宿主**不渲染**，只回报这个输入能提供的区域和边界；插件返回自己会输出的区域（result rect）、任何请求下的最大输出区域（max result rect）、是否需要 GPU，以及可选的帧数据。预渲染可以被调用多次、也可能不跟随渲染（宿主只想知道边界时）。
2. **渲染**（`SMART_RENDER` / `SMART_RENDER_GPU`）：插件按需调用 `checkout_layer_pixels` 拿到输入像素，写输出。没被取用的输入可以不渲染。

插件还可以往缓存键里混入自己的数据（GUID mix-in），用于输出依赖参数以外状态的情况。

BAE 对应：04 的渲染图本来就是"请求区域 → 结果区域"的协商（`bae_render::Effect::input_roi` / `output_bounds`），19 的 `pre_render` + `checkout_input` 与 SmartFX 几乎一一对应（19 规格 §8.7、§10.2）。代码：`smart::PreRenderSession` / `SmartRenderSession`。附录 §7。

**时间单位和 AE 相同**（`ae_time_base`，2026-12-22）：整数帧率一帧 1024 份，23.976、29.97、59.94 帧一秒 23976 份，和 AE 工程里 `cdta` 写的一样。插件拿时间数字算随机数，单位不同，粒子的位置就不同：CC Particle World 换成这套单位后和 AE 逐像素一致。

### 3.8 序列数据（global / sequence / frame）

| 数据 | 生命周期 | BAE |
|---|---|---|
| 全局数据 | 每个效果一份，`GLOBAL_SETUP` 到 `GLOBAL_SETDOWN` | 19 的 `global` |
| 序列数据 | 每个实例一份。内存里是"活"的形式（可以有指针）；保存、复制、给渲染线程时扁平化成与平台无关的字节 | 02 `Effect` Prim 的 `state` 属性（不透明字节）+ 19 的实例 |
| 帧数据 | 一次渲染请求内 | 19 的 `frame_data` |

关键规则：

- 扁平形式必须与字节序、平台无关，宿主不解析它；它随工程保存，也随协同同步（02 的 `state` 是整体替换的字节值）。
- `SEQUENCE_FLATTEN` 允许插件破坏活状态（之后宿主会再发 `RESETUP`）；`GET_FLATTENED_SEQUENCE_DATA` 不破坏。19 约定序列化不破坏，兼容层负责补上差别（§2.5）。
- `RESETUP` 的时机：载入工程、复制效果、预合成、效果移到其他图层、粘贴；在 BAE 里还加上"协同时远端改了 `state`"和"辅助进程重启"。
- 多帧渲染时，渲染线程拿到的是只读的序列数据（AE 用 `PF_EffectSequenceDataSuite1` 提供）；声明 `MUTABLE_RENDER_SEQUENCE_DATA_SLOWER` 的插件每个渲染线程拿一份可写副本，渲染完丢弃。

代码：`sequence::StateBlob`、`RestoreCause`、`RenderStateAccess`。附录 §9。

实现（2026-12-22，`host/kept.rs`）：

- 求值时，插件渲染的效果多一个保留的参数 `STATE_PARAM`，值就是 `state`，所以它自动进渲染和缓存的键。BAE 自己实现的效果没有，不花时间。
- 随 `FrameContext::kept` 发给辅助进程，每个实例只发一次，之后只发编号。编号变了（撤销、另一个面板改了）就把实例关掉，用新的数据 `SEQUENCE_RESETUP` 重建。`RESETUP` 报错时当作新效果。
- 设置窗口、按钮、`USER_CHANGED_PARAM`、点击和拖动之后，取一次扁平数据，和之前的不同就作为 `state` 的修改交回去，和参数修改同一步撤销。只画、只悬停、只问显示哪些控件时不取。
- 支持 `GET_FLATTENED_SEQUENCE_DATA` 的插件用它；只会 `SEQUENCE_FLATTEN` 的，扁平化以后马上 `RESETUP`，而且拖动途中不做，松开时才做，因为插件可能在 `continue_refcon` 里留着指向活数据的指针。
- 效果还没有 `state`、插件又改了参数时，连同当时的扁平数据一起存：有的插件用里面的编号认自己的外部数据。

### 3.9 图层 checkout 与其他时间的参数

- **图层参数的像素**：插件通过 checkout 取另一个图层（或本图层）在任意时间的画面。默认取"应用蒙版和效果之后、变换之前"的结果，也可以只取图层源。取到的画面在那个图层自己的坐标系里。
- **其他时间的参数值**：`PF_CHECKOUT_PARAM` 可以取任意参数在任意时间的值（例如做时间平滑的效果），用完要 check in。需要 `WIDE_TIME_INPUT` 声明，缓存才能正确失效。
- **"输入是否变化"查询**：插件可以问宿主"某段时间内输入有没有变"（`PF_HaveInputsChangedOverTimeSpan` 一类），用来决定能否复用自己的缓存。
- **重入**：checkout 会让宿主去渲染上游，上游可能又是同一个模块的另一个实例。宿主必须允许这种重入，不能因此死锁（R04-05）。

BAE 对应：19 的 `checkout_input`（`BAE_INPUT_PARAM_LAYER`、`BAE_INPUT_FLAG_WITHOUT_EFFECTS`、任意 `time`）和 `checkout_param`；19 规格 §10.3 的依赖记录负责缓存失效。附录 §8。

### 3.10 多帧渲染与线程安全

AE 22 起支持多帧并行渲染（MFR）。插件用 `SUPPORTS_THREADED_RENDERING` 声明线程安全；没有声明的插件，AE 把它的调用串行化。规则要点：

- 渲染选择器可能在多个线程上同时调用；`GLOBAL_SETUP` / `SETDOWN` 在主线程上独占执行。
- 渲染线程上序列数据只读（或每线程私有副本，见 §3.8）。
- 插件在渲染线程上调用 AEGP suite 有限制，读写工程的函数不能在渲染线程用。
- AE 提供线程安全的"计算缓存"（`AEGP_ComputeCacheSuite1`），供插件缓存昂贵的中间结果（例如粒子模拟的状态）。

BAE 对应：19 的三级线程（`SERIAL_GLOBAL` / `SERIAL_INSTANCE` / `CONCURRENT`，19 规格 §10.5、§13）加兼容层内部的模块锁（§2.5）；计算缓存以后用 04 的缓存预算实现（R04-16，P3）。附录 §10。

### 3.11 GPU 渲染

- 插件在 `GPU_DEVICE_SETUP` 时按框架初始化：macOS 是 Metal（旧版还有 OpenCL），Windows 是 CUDA 或 DirectX 12（DirectX 需要单独的标志）。插件可以对某个设备返回"不支持"，退回 CPU。
- 预渲染时宿主告诉插件计划用哪个框架；插件可以清掉"GPU 可用"强制 CPU。
- `SMART_RENDER_GPU` 的输入输出是**设备上的线性缓冲区**（不是纹理），格式固定为 BGRA、每通道 32 位浮点，带行字节数。插件通过 `PF_GPUDeviceSuite1` 拿设备、上下文、命令队列等原生对象，在宿主的队列上提交自己的工作。
- 宿主要负责同步：插件编码前，宿主的待提交工作要先提交；插件提交后，宿主的后续工作要等它完成。

BAE 对应：19 的 `bae.gpu.native`（19 规格 §12）交出 wgpu 底下的 Metal / D3D12 设备、队列和资源句柄，01 的 `bae-gpu` 负责实现（19:R01-3）。兼容层用 GPU 计算着色器在 BAE 的 RGBA16F 纹理和 AE 的 BGRA128 线性缓冲区之间转换（几微秒）。**CUDA 和 OpenCL 第一版不支持**：Windows 上只有声明 DirectX 的插件走 GPU，其余走 CPU（CUDA 互操作由 19 规格 §12.5 留作可选 suite）。代码：`gpu::GpuFramework`、`GpuWorldDesc`、`interop_route`。附录 §11。

### 3.12 自定义界面（事件与 Drawbot）

- 插件可以在效果控件面板里自绘参数的标题行或控件区，也可以在合成查看器和图层查看器里画控制手柄（叠加层）。
- 宿主通过 `EVENT` 选择器发送事件：打开 / 关闭绘制上下文、绘制、点击、拖动（最后一次表示松开）、按键、调整光标、鼠标离开、空闲；插件返回是否处理、是否需要重绘、是否要改参数。
- 绘制通过 Drawbot：一套与平台无关的 2D 绘图 suite（路径、画笔、填充、文字、图像、裁剪、变换）。插件**不会**拿到原生窗口。
- 坐标换算回调把图层坐标、合成坐标和查看器坐标互相转换（考虑缩放、平移、降采样、像素宽高比）。

BAE 现在做了效果控件里的控件区、合成面板和图层面板里的手柄（`bae_aex_host::ui`、`bae-aex-runner` 的 `host/events.rs` 和 `drawbot.rs`、`bae-ui-motion` 的 `effects/plugin_ui.rs`）：

- 控件画在参数行下面，从面板左边 47 pt 到右边，高度用插件报的 `ui_height`。没有名字的参数（标志、一排按钮）不画参数行。坐标以控件左上角为原点，`current_frame` 就是控件的大小；`GetTransformToScreenScale` 是屏幕每点几个像素。
- Drawbot 的画笔、路径、文字、图像、裁剪、变换全部录成 `DrawCmd`，传回来由 `vello_cpu` 画成一张图。插件拿到的对象只是编号，编造的或释放过的编号返回错误，不会崩溃。文字用系统界面字体；图像支持全部八种像素排列。
- 事件：第一次显示时 `NEW_CONTEXT`，之后 `DRAW`、`DO_CLICK`（带第几次点击和修饰键）、`DRAG`（插件要求 `send_drag` 时，松开那次带 `last_time`），不再显示时 `CLOSE_CONTEXT`。`continue_refcon` 从点击带到拖动。和 `USER_CHANGED_PARAM` 用同一个常驻 runner，上下文和序列数据按效果保留（最近 8 个），所以插件记得选中了什么。
- 值变了、面板宽度或屏幕缩放变了才重画；每次事件之后也重画。播放时不重画，和 AE 一样。拖动时只发最新的位置。
- 插件改的参数是用户的修改：从按下到松开是一步撤销。
- `PF_AppColorPickerDialog` 打开 BAE 的拾色器。插件自己开的窗口（例如输入数字）会放到最前，关掉后回到 BAE。
- 画面上的手柄（`viewer/plugin_handles.rs`）。合成面板：选中的图层里选中的效果，登记了 `PF_CustomEFlag_COMP` 的才问。图层面板：“视图”菜单里选的那个效果，登记了 `PF_CustomEFlag_LAYER` 的才问，`w_type` 是 `PF_Window_LAYER`。两个面板的上下文、和效果控件的，都分开。
  - 坐标是面板里的点，画面的左上角是 0, 0，和 AE 26.2.1 一样；`PF_EventExtra` 里效果控件信息的位置放的是面板的矩形（`PF_ItemWindowInfo`），也一样。
  - `layer_to_comp`、`source_to_frame` 等逐点换算按面板现在的缩放和位置给，3D 图层经过摄像机，是精确的。图层面板里 `source_to_frame` 直接从图层到面板，`layer_to_comp` 返回的仍是合成里的位置，和 AE 26.2.1 一样（实测）。
  - `get_layer2comp_xform`、`get_comp2layer_xform` 给的是图层中心处最贴近的平面矩阵，不带透视：蓝宝石拿到矩阵只相乘，不做透视除法，给它完整的透视，手柄会偏得更多。AE 26.2.1 自己给三维图层的矩阵不理会旋转和摄像机，只有平移（实测），所以这类手柄在 AE 里对不上画面，BAE 对得上。插件按平面画好以后，由 `lens.rs` 把它画的东西移到摄像机看到的位置，指针反过来换算，所以除不除透视，手柄都对得上。这台 Mac 上 303 个有自绘界面的效果，用矩阵的 136 个，逐点问的 2 个，两样都用的没有；两样都用的插件不移。
  - 只把有内容的那一块画成图。指针在画出来的东西 5 pt 以内按下，归插件；其他地方照旧归工具。BAE 自己的效果点十字在上面时，十字优先。平移、缩放时手柄先跟着画面走，插件重画好再换上。播放时不画；“视图选项”里关掉“效果控件”也不画。
  - 蓝宝石登记了图层面板，但在那里什么也不画，也不问宿主任何事。
- 还没有：`KEYDOWN`、`IDLE`、控件里取图层像素、异步管理器（`PF_GetContextAsyncManager`）。附录 §12。

### 3.13 常用 suite

AE 的服务通过 suite 提供：按名字和版本获取的函数表，旧版本永远保留。效果插件常用的有：

| 类别 | suite（公开名称） | 兼容层实现位置 |
|---|---|---|
| 内存与世界 | `PF_HandleSuite1`、`PF_WorldSuite2`、`PF_PixelDataSuite1` | 辅助进程本地 |
| 逐像素 | `PF_Iterate8/16/FloatSuite1`、`PF_Sampling*Suite1`、`PF_WorldTransformSuite1`、`PF_FillMatteSuite2`、`PF_ColorCallbacksSuite`、`PF_ANSICallbackSuite1` | 辅助进程本地，用 19 的 `parallel_for` 线程池 |
| 参数 | `PF_ParamUtilSuite3`、`PF_ColorParamSuite1`、`PF_PointParamSuite1`、`PF_AngleParamSuite1`、`PF_PathQuerySuite1` / `PF_PathDataSuite` | 读值本地；写值和蒙版路径走 RPC |
| 序列数据与缓存 | `PF_EffectSequenceDataSuite1`、`AEGP_ComputeCacheSuite1` | 本地 / P3 |
| GPU | `PF_GPUDeviceSuite1` | 进程内适配器（`bae.gpu.native`） |
| 界面 | `PF_EffectCustomUISuite1`、`PF_EffectCustomUIOverlayThemeSuite1`、Drawbot 各 suite、`PF_AppSuite` | 显示列表录制；主题和光标走 RPC |
| 应用 | `PF_AdvAppSuite2`、`PF_AdvTimeSuite4`、`PF_AdvItemSuite1` | RPC，部分不支持 |
| 插件常"借用"的 AEGP suite | 图层、合成、摄像机、灯光、流和关键帧、工具函数 | 只读部分走 RPC（需要 19 的 `bae.scene`）；写工程的部分第一版不支持 |

`suites::SuiteKey` / `negotiate` 记录了每个 suite 的分级（必须 / 应该 / 不支持）。附录 §13。

### 3.14 AEGP 通用插件（概述）

AEGP 不是效果，而是"插件版的脚本"：注册菜单命令、创建面板、读写整个工程（项目、合成、图层、关键帧、渲染队列）、执行 ExtendScript。它的接口面最大，又深度依赖 AE 的数据模型和界面。**第一版兼容层不支持 AEGP 自己的菜单和面板**；同样功能在 BAE 里用命令系统和脚本插件实现（ARCHITECTURE §14）。只读的那部分 AEGP 调用（效果插件读取摄像机、灯光、图层名等）作为效果兼容的一部分处理（§3.13 最后一行）。附录 §14。

**插件之间互相提供接口**是例外，已经支持。同一家的几个效果常常共用一个通用插件：它启动时把自己的接口登记进“SP Suites Suite”，效果再按“名字 + 版本”来要，要不到就不启动（日志里 Stardust 的 17 个文件都是这样）。

- AE：所有插件在一个进程里，通用插件都先于效果启动，效果要的时候已经在了。
- BAE：每个效果一个进程。效果要一个 AE 和 BAE 都没有的接口时，当场在它自己的进程里启动提供的那个通用插件，再把接口给它（`bae_aex_host::general`、`bae-aex-runner` 的 `general.rs`）。找谁：程序里有这个名字的通用插件才算，离提问的插件最近的先试；启动了却没登记的，换下一个。没人要的通用插件不启动。每个文件只读一次，把里面带“suite”的字符串记下来，和插件的说明存在一起，文件没变就不再读；一个进程里同一个名字只问一次。
- 通用插件启动时崩了或不回来，只停要它的那个进程；下一个进程不再启动它，效果照“没有这个接口”处理。别的插件不受影响，BAE 也不会崩。
- 每个进程里是各自的一份。所以它的空闲钩子不运行（AE 里只有一份，这里每个效果一份，都运行就会重复改工程），它登记的菜单命令、面板、文件格式、3D 渲染器和“关于”文字都收下但不显示；拒绝的话，有的插件（Stardust 1.6.0）就不再登记自己的接口，共用它的效果全都装不上。几个效果靠它的内存传数据的，还传不了；靠互相调用传的可以，见下。
- 效果在启动时也能问“一共装了哪些效果”（`AEGP_GetNumInstalledEffects`、`AEGP_GetNextInstalledEffect`），回答里有 BAE 自己的和所有找到的插件。
- 用 OCIO 的工程，插件问得到是哪套配置、文件在哪、工作色彩空间叫什么（`PF Color Settings Suite` 的 6 个 OCIO 函数），按 AE 26.2.1 的回答来（用自己写的小插件问的）：没用 OCIO 时配置也有名字（ACES 1.2），没有工作空间时名字是空的，“效果认得色彩空间”总是否；工作空间的 ICC 描述总是 Rec.709 Gamma 2.4。文件优先给本机 AE 的那份（ACES 1.2 的查找表在它旁边），没装 AE 就把 BAE 自带的写到临时文件夹。显示色彩空间 BAE 一律答“没有”（AE 里没选过时也这样答）。
- 给插件的窄字符（`A_char`）是系统的编码：Windows 上是 ANSI 代码页，Mac 上是 UTF-8；接口里写明 `utf8_` 的（match name）才是 UTF-8。名字太长时在一个字的末尾截断；插件自己的路径（`get_platform_data`）有系统编码写不出来的字、或者超过 259 字节时，给 Windows 的短文件名（8.3），打得开同一个文件；磁盘不存短文件名的，写不出来的字给“?”（不给长得像的字母）、太长的截短，都返回成功，日志里写一句。Continuum 按自己的文件名认效果（#2524）。工程名（`AEGP_GetProjectName`）给的是 UTF-8：在 Mac 上量过，Windows 上没有。

**同一个图层上的效果互相调用**（`AEGP_EffectCallGeneric`）也支持。例子是 Stardust：发射器、粒子这些节点各是一个效果，主效果每帧先看自己是图层上的第几个效果，再挨个找到节点，把一个指针交给它，让它把自己的设置填进去。

- AE：都在一个进程里，指针直接能用。
- BAE：每个效果一个进程，指针过不去。所以被叫的那个插件在叫它的进程里也载入一份，BAE 把它的参数、关键帧和插件自己存的数据一起送过去（`FrameContext::beside`，`bae-aex-runner` 的 `host/beside.rs`）；它答的和它自己画的时候是同一套数值。第一次有人叫时，那一帧重画一遍，之后每帧都带着；从来不叫别人的插件没有任何多余的工作。
- 只能叫 AE 插件；叫到 BAE 自己画的效果时报错误。

### 3.15 第三方插件的实际依赖与兼容分级

| 级别 | 插件特征 | 宿主需要 | 例子（类型） |
|---|---|---|---|
| A：独立 CPU 效果 | 标准参数；旧式或 SmartFX CPU 渲染，8/16/32 位；没有自定义界面 | PiPL 扫描、核心选择器、参数模型、序列数据、逐像素 suite | 大量调色、模糊、风格化插件 |
| B：交互 / 有状态 | A + 自定义控件和查看器手柄、任意数据参数、选项对话框、许可激活界面、计算缓存 | Drawbot 等价物、事件路由、模态会话、计算缓存 | 跟踪、调色轮、粒子 |
| C：宿主 GPU | B + 在宿主提供的 Metal / CUDA / DirectX 缓冲区上渲染 | 原生设备句柄、按设备初始化 | 大型 GPU 效果套件 |
| D：感知场景 | C + 读取摄像机、灯光、图层列表、合成设置 | 只读场景 API 和依赖跟踪 | 3D 粒子、自带渲染器的插件 |
| 不做 | 只有 AEGP 的工具、AEIO、Artisan、ExtendScript 工具 | — | — |

建议的实现顺序是 A → B → D → C（C 的不少厂商有 OFX 版本，可以先用 BAE 原生插件替代）。哪些级别值得做，要在 P3 前用真实工程统计验证（§10 问题 Q5）。此外插件还依赖一些 API 之外的宿主行为：宿主名和版本（`appl_id`，涉及合规，L-12）、插件目录位置、许可服务器、AE 的 UI 字体等。附录 §16。

### 3.16 全表：AE 给插件的每一样，BAE 有没有、和 AE 量过没有

[`plugin-interface.tsv`](../reference/ae/plugin-interface.tsv) 是总表：接口里的每一样（suite 的每个函数、回调、命令、参数类型和标志、`out_flags`、事件、传来传去的结构里的每个字段）一行，写明 BAE 怎么回应（做了、一半、和 AE 不同、假装成功、没做、AE 自己也不给）、代码在哪、有没有测试、和 AE 26.2.1 比过没有。[`aex-interface.tsv`](aex-interface.tsv) 只有 AE 的名字，分到每个版本，SDK 不换就不变。

2026-12-27 的条数（1697 条，和 AE 26.2.1 比过的 387 条）：

| 类 | 做了 | 一半 | 和 AE 不同 | 假装成功 | 没做 | AE 也不给 |
|---|---|---|---|---|---|---|
| suite 函数（最新版本） | 496 | 120 | 7 | 26 | 349 | 68 |
| 命令 | 21 | 4 | | | 4 | |
| 参数类型和标志 | 39 | 1 | | 1 | 2 | |
| `out_flags`、`out_flags2`、`in_flags` | 46 | | | 7 | 5 | |
| 事件 | 8 | | | | 8 | |
| 回调 | 136 | 2 | 1 | | 1 | |
| 结构字段 | 235 | | | | 78 | |
| 其余 | 20 | 4 | | | 8 | |
| 合计 | 1001 | 131 | 8 | 34 | 455 | 68 |

- 改了函数，就改 `gen/answers.tsv` 里它那一行（回应不完整的才要写），再按 `gen/table.py` 文件头上的三步重做总表。
- 用户发来日志时，`gen/from_log.py <日志>` 把里面“要了没有的”对到总表上：是哪个插件、要的是哪一样、现在是什么状态。
- **考官。**`examples/examiner` 是自己写的一个插件，把接口里问得到的都问一遍，答案一行一条写进文件；`tools/aex-examiner/run.py` 让它在 AE 里（macOS，不开窗口）和 BAE 里各问一次，场景是同一个脚本 `scene.js`。AE 26.2.1 的答案存在 `tests/examiner/ae-26.2.1.tsv`，以后只重跑 BAE：`run.py bae` 问脚本里和画帧时的，`run.py used` 问“用户改了参数”时的（那时插件能跑脚本、能改工程），`run.py diff` 说哪里不一样。看过、决定不改的写在 `known.tsv`，每条一句原因，`diff` 单独数。
- 考官量出来、文档里没有的几条规矩：画帧时改工程一律答“工程现在不许改”（`A_Err_CONST_PROJECT_MODIFICATION`），用户在点插件时才许改，改完当场读得到；`SEQUENCE_SETUP` 时已经问得到合成和里面的图层；问别的时间的镜头、图层、蒙版、文字，答的是那个时间的；同一个图层永远是同一个句柄；没有合成打开时，时间写成空的字。
- `crates/bae-aex-runner/gen/interface.py` 生成 `aex-interface.tsv`，另写一份带“BAE 有没有”（`yes`、`no`；`no suite` 是整个 suite 都不给）和“结果写在哪”两列的到 `target/aex-interface-bae.tsv`，用法写在文件头上。加函数、改函数都不用动表。
- 量过的手工记在 `gen/measured.tsv`：量一条记一条，按字母顺序放，写明 AE 的规则在哪里。测试 `what_was_compared_is_there` 会查名字对不对、BAE 是不是真有。
- 字段、标志、命令的“有”只看代码里用没用到这个名字，偏宽；以探针插件量的为准。
- AE（26.2.1）只给它有的 suite 和版本：用自己的探针插件问遍接口里的每个名字和第 1 到 40 版，AE 给的写在 `crates/bae-aex-runner/src/ae_suites.rs`，BAE 照这张表给，多一个少一个都不行（测试 `suites_are_given_as_ae_gives_them`）。不给时的错误码是 `S!Fd`。表里有而 BAE 还没有函数的 suite 也给：插件拿得到，只有真的调用那个函数时才得到“没有这个回调”，日志里有函数名。Premiere 才有的几个（`PF Utility Suite`、`PF Source Settings Suite`、`PF Transition Suite`、`PF Background Frame Suite`）和 `PF Pixel Format Suite`、`PF Cache On Load Suite` 在 AE 里不给，BAE 也不给。

### 3.17 插件慢的时候：先找瓶颈，修不了再由 BAE 画

加上一个插件，整个合成都慢下来，按这个顺序处理：

1. **先量是谁慢。** 同一个合成量三次（4K，写明机器）：不加、加上、加上但画面不动。拆成插件自己算的、来回搬画面的、排队等的、别的图层因为它多等的。多出来的时间明显大于插件自己算的，就是 BAE 的问题。
2. **先修 BAE 的。** 只修通用的路，不按插件名字修：别的图层不跟着等，画面留在显卡上，没变的用缓存，插件能同时算几帧就同时算几帧。
3. **慢在插件自己，才考虑由 BAE 画。** 常用又慢、能做得像的才做，做之前由负责人定。

由 BAE 画的都在一张表里：`bae_aex::catalog::REPLACEMENTS`。一行写明哪个效果、换成 BAE 的哪个、哪个首选项能换回去。参数怎么对，由画它的那个效果自己说（`Effect::stand_in`）：按插件自己的参数编号和类型对，编号对不上时才按英文名字（`bae_effects` 的 `plugin_controls`），所以翻译过的插件也对得上；哪些用法不换，也由它说（`Effect::resolve_alias_by_keys`，返回“画不了”，那个图层就由原插件画）。同一家的几个效果可以共用一个首选项。现在有两条：Deep Glow（[deep-glow.md](../effects/deep-glow.md)）和 LaForge 的 Crates Long Shadow（[laforge.md](../effects/laforge.md)）。加一条的条件：

- 装了原插件才换。首选项里能换回去，更新记录里写明。
- 参数、关键帧、表达式都认；遇到没做的参数或用法，用回原插件，不许画错。
- 和原插件平均差 3 级以内，随机的只要像；4K 每帧 4 毫秒以内为目标，写明机器。
- 只看公开文档和它画出来的图，算法自己写；不拆它的程序，不抄代码和着色器。
- 工程里存的始终是原插件：名字、参数、关键帧和它自己的数据。存回 `.aep`，在 AE 里照常打开、渲染。

## 4. 映射表与差距评审

逐项对照 dev 上**已经合并**的接口：02 `bae_model`（`EffectDef`、`ParamKind`、`ParamFlags`、`Effect` Prim 的 `state` 等属性）、04 `bae_render`（`Effect` trait、`RenderRequest`、`WorkFormat`）、19 `sdk/c/bae_plugin.h`（`BaeEffectVTable1`、`BaeRenderInfo`、`BaePreRenderArgs/Result`、`checkout_input`）和 19 规格。

- ✅ **已能映射**：现有接口（或 19 规格里已定、已提请求的设计）可以直接表达，兼容层只做翻译。
- 🟡 **需要预留**：现在就要在接口里留出位置，否则以后要改核心 trait、持久化格式或调度模型。对应 §5 的请求。
- ⛔ **暂不考虑**：第一版兼容层不做，效果仍然可以加载（缺少的部分降级）或显示为占位。

### 4.1 识别、注册与发现

| AE 能力 | BAE 对应 | 状态 | 请求 |
|---|---|---|---|
| match name 作为效果身份，逐字节保留 | `EffectDef::match_name`、`Effect` Prim 的 `match_name` 属性 | ✅ | R15-01（导入时不改写） |
| 效果版本、API 规格版本 | `plugin:version` 属性（`model::version_string`） | ✅ | — |
| 一个模块多个效果；扫描后才知道有哪些效果 | 19 要求原生插件导出的贡献与 manifest 静态列表一致（19 规格 §7.2） | 🟡 | **R19-03**（动态贡献） |
| 不执行代码就能列出效果（PiPL） | 19 的扫描缓存（19 规格 §6.2）；兼容层自己解析 PiPL | ✅ | — |
| 按 match name 选择实现，第三方效果缺失时占位 | `EffectStatus::MissingPlugin`、19 规格 §20、`resolve::resolve` | ✅ | R02-06（占位用的显示名缓存 = 19:R02-3） |
| 用户对每个效果的实现偏好（原生 / BAE 插件 / 原版） | 无 | 🟡 | R02-09（P3） |
| 架构不匹配的二进制、签名、信任 | 19 的信任与权限（19 规格 §21）；`pipl::hosting_feasibility` | 🟡 | R19-08、R01-05 |

### 4.2 生命周期

| AE 能力 | BAE 对应 | 状态 | 请求 |
|---|---|---|---|
| 全部效果选择器 | `BaeEffectVTable1` 的 17 个回调 + `BaeArbitraryVTable1`（§2.5；`selector` 测试核对头文件） | ✅ | — |
| 非破坏 / 破坏性扁平化的差别 | 兼容层内部补齐（§2.5） | ✅ | — |
| 旧式渲染（`FRAME_SETUP` 改输出尺寸和原点） | 兼容层合成 `pre_render` 结果；`result_rect` 可以超出输入 | ✅ | — |
| 预渲染只求边界、不跟随渲染 | 19 规格 §8.7 没写明 | 🟡 | R04-01（补充说明） |
| 自定义界面事件 `EVENT` | 效果控件里的控件区、合成面板里的手柄 ✅（§3.12）；图层面板还没有 | 🟡 | R19-05、R12-02 |
| 音频选择器 | 保留的 `BAE_KIND_AUDIO_EFFECT` | ⛔ | — |
| 辅助进程重启后重新初始化 | 19 规格 §15.5：全局重新 setup，实例从状态字节重建 | ✅ | — |

### 4.3 参数（对照 `bae_model::ParamKind` / `ParamFlags`，由 `model` 模块逐项检查）

| AE 能力 | BAE 对应 | 状态 | 请求 |
|---|---|---|---|
| 滑块（整数、定点、浮点）、角度、复选框、颜色、点、3D 点、弹出菜单、参数组、任意数据、路径、按钮、图层 | `ParamKind` 对应变体；值类型由 `ParamKind::value_type` 给出 | ✅ | — |
| 稳定的 disk id；值按 id 存储；未知 id 保留 | `EffectParamDef::id`、`param:NNNN` 属性、`check_param` 接受未知参数 | ✅ | — |
| 弹出菜单从 1 开始、分隔线占序号 | `Popup { options }` + 1 起的 `Int`；分隔线以 `(-` 保留在选项里 | ✅ | — |
| 任意数据参数的插值、比较、文本转换由插件实现 | 19:R02-5（插值钩子）、`BaeArbitraryVTable1` | ✅ | — |
| 无数据行（`NO_DATA`） | 没有对应类型，暂用"自绘按钮"占位 | 🟡 | R02-01 |
| 只能保持插值（`CANNOT_INTERP`）用于数值参数 | `ParamFlags` 没有此标志 | 🟡 | R02-01 |
| 参数出现之前保存的工程用另一个值（`USE_VALUE_FOR_OLD_PROJECTS`） | `EffectParamDef` 只有一个 `default` | 🟡 | R02-01 |
| 未来新增的参数类型原样往返 | `ParamKind` 是封闭枚举，未知 `kind` 反序列化失败 | 🟡 | R02-01 |
| 点参数默认值按图层尺寸比例 | 19:R02-9 | ✅（已由 19 提出） | — |
| 图层参数默认"本图层"与"无"要区分；蒙版参数默认第几个蒙版；目标删除后变"无" | `ParamFlags::default_ref`（-1 本图层，n 第 n 个蒙版，0 无）；没有值 = 默认，空字符串 = 选了"无" | ✅ | R02-07 |
| 不能设关键帧、受监视、默认折叠、隐藏、禁用、自绘 | `cannot_animate` / `cannot_time_vary`、`supervise`、`collapsed`、`hidden`、`disabled`、`custom_ui` | ✅ | — |
| 运行时隐藏、禁用、改名（界面状态，不进文档） | 19 的 `update_params_ui` + `set_ui`（19 规格 §8.5） | ✅ | — |
| 受监视参数变化时插件改写其他参数（一个撤销步骤） | 19:R02-4（`EffectLogic` 钩子） | ✅（已由 19 提出） | — |
| 只有界面、没有关键帧流的标准控件（`STD_CONTROL_ONLY`）、复选框和按钮旁的文字、自绘区尺寸 | 无 | 🟡 | R02-05、R12-01（P3） |
| 分隔线、单选按钮样式、"不擦除背景"等外观标志 | 无 | ⛔ | — |

### 4.4 实例状态（序列数据）

| AE 能力 | BAE 对应 | 状态 | 请求 |
|---|---|---|---|
| 扁平序列数据随工程保存、随复制和预合成复制 | `Effect` Prim 的 `state`（`Bytes`，不透明）；`.aep`、`.ffx` 里是 `sdat`，读写都原样 | ✅ | R02-03（补充语义） |
| 写入状态的插件版本 | 19:R02-1 的 `state_plugin_version`（尚未合并） | ✅（已由 19 提出） | — |
| 协同时整体替换、不合并 | 02 的值是整体写入的属性；需要写明"永不按字节合并" | 🟡 | R02-03 |
| 远端修改、撤销、复制、预合成时通知兼容层重建实例 | 19:R02-7（事件细到 effect Prim / param / state） | 🟡 | R02-11（补充复制和预合成的来源信息） |
| 渲染线程上只读的状态 / 每线程私有副本 | 19 的 RENDER 实例（不可变、按状态版本共享，19 规格 §8.3） | ✅ | — |

### 4.5 渲染请求与区域协商

| AE 能力 | BAE 对应 | 状态 | 请求 |
|---|---|---|---|
| 当前时间、时间步长、时间刻度 | `BaeRenderInfo.time` / `time_step`（flicks）；`time::AeTimeBase` 精确换算 | ✅ | — |
| 图层总时长 | `BaeRenderInfo.layer_duration` | ✅ | — |
| 降采样（x、y 分开的有理数）、像素宽高比 | `downsample_x/y`、`pixel_aspect` | ✅ | — |
| 品质、快门角度和相位 | `quality`、`shutter_angle/phase`；图层 `quality` / `motion_blur`、合成 `shutter_*` 属性已在 02 | ✅ | — |
| 场（field） | BAE 只渲染逐行帧 | ⛔ | — |
| SmartFX 预渲染：请求区域 → 输入声明 → 结果区域、最大结果区域 | `pre_render` + `checkout_input`（19 规格 §8.7、§10.2）；04 的 `input_roi` / `output_bounds` | ✅ | 19:R04-1 |
| 在其他时间、从其他图层取输入；只取图层源 | `BaeInputRequest.time`、`BAE_INPUT_PARAM_LAYER`、`BAE_INPUT_FLAG_WITHOUT_EFFECTS` | ✅ | — |
| 其他时间的参数值 | `checkout_param`、`WIDE_TIME_INPUT` | ✅ | — |
| 渲染时才按需拉取输入、重入同一模块不死锁 | 19:R04-2 只写了"在 CPU 节点处拆开 GPU 工作" | 🟡 | **R04-05** |
| 插件往缓存键里混入额外字节（GUID mix-in） | `BaePreRenderResult` 没有对应字段（结构体可扩展） | 🟡 | R19-02 + R04-08（P3） |
| "输入在一段时间内是否变化"查询 | 无 | 🟡 | R04-10、R02-12（P3） |
| 动态能力标志 | `query_dynamic_flags`（19 规格 §8.6） | ✅ | — |

### 4.6 像素格式与 CPU 节点

| AE 能力 | BAE 对应 | 状态 | 请求 |
|---|---|---|---|
| ARGB 8 位、16 位（0–32768）、32 位浮点；预乘；行字节数 | 19 的 `BaePixelFormat` 组合（含 `ARGB_U16_15BIT_PREMUL`）；19 规格 §10.6 | ✅ | 19:R04-2 |
| 转换在 GPU 上做，只转换协商区域 | 19:R04-2；兼容层提供 `CONVERT_WGSL` 和测量（§6） | ✅ | — |
| 16/32 位插件无损往返 | `WorkFormat::Rgba32Float` | ✅ | — |
| 工作色彩空间的描述（线性化与否、ICC / OCIO） | `BaeRenderInfo.color_space` 只有枚举 | 🟡 | **R06-01** |
| 缓冲区保持工作空间编码，只在需要时转换 | 06/04 的约定 | 🟡 | **R06-02** |
| 透明像素保留 RGB | `BAE_PRERENDER_ARG_PRESERVE_RGB_OF_ZERO_ALPHA` | ✅ | — |
| 插件内存计入缓存预算、内存不足单独处理 | 无 | 🟡 | R04-13（P3） |

### 4.7 线程、缓存与错误

| AE 能力 | BAE 对应 | 状态 | 请求 |
|---|---|---|---|
| 多帧渲染线程安全声明；不安全的串行 | `BAE_THREADING_*`（`caps::Concurrency::bae_threading`）+ 兼容层模块锁 | ✅ | — |
| 中止、进度 | `is_aborted`、进度汇总（19 规格 §8.7、19:R04-3） | ✅ | — |
| 缓存键包含参数、状态、时间、降采样、快门、摄像机灯光 | 19 规格 §10.4、19:R04-5 | ✅ | — |
| 节点失败时直通输入并标记，导出前检查 | 19 规格 §10.10、19:R04-9 | ✅ | — |
| 带水印 / 试用版输出的标记 | 无 | 🟡 | R04-17（P3） |
| 计算缓存（`AEGP_ComputeCacheSuite1`） | 无 | ⛔（P3 再评估） | R04-16 |
| 错误消息（含成功时附带的提示）、报告策略 | 19 的 `BaeStatus` + 诊断（19 规格 §16） | ✅ | — |

### 4.8 GPU

| AE 能力 | BAE 对应 | 状态 | 请求 |
|---|---|---|---|
| 每设备初始化 / 退出 | `gpu_device_setup` / `gpu_device_setdown` | ✅ | — |
| Metal、DirectX 12 原生设备、队列、缓冲区句柄 | `bae.gpu.native`（19 规格 §12）、19:R01-3、19:R04-7 | ✅（已由 19 提出） | — |
| GPU 世界：BGRA128 线性缓冲区 | 兼容层用 `bae.gpu.compute` 在纹理和缓冲区之间转换 | ✅ | — |
| 宿主与插件之间的队列同步 | 19 规格 §12.3 的 begin/end 作用域 | ✅ | — |
| GPU 失败时退回 CPU | `BAE_STATUS_FALLBACK`（19 规格 §8.7 第 7 条） | ✅ | — |
| CUDA、OpenCL | 19 规格 §12.5 留作可选 suite | ⛔ | — |
| 进程外的 GPU 效果 | 19 规格 §15.3 不支持 | ⛔（P3 评估 R01-02） | — |

### 4.9 界面、场景与其他

效果控件通过 `motion.effect.aex_dialog` 传递效果路径、合成时间和动作。只有插件声明为受监视且可用的按钮才能触发 `USER_CHANGED_PARAM`。面板使用参数的磁盘 ID，调用前换算为插件当前的参数序号。“选项”调用 `DO_DIALOG`，“关于”调用 `ABOUT`。

每次交互独占一个辅助进程。宿主在后台读取点击时的工程快照，按插件请求的时间渲染该效果之前的图层，包含蒙版和前序效果。文字和形状图层使用变换后的合成画面，预览、蒙版和点参数都按合成坐标计算。窗口打开期间不计渲染超时。插件关闭后，宿主用一次 `attr.set_many` 写入参数和按磁盘 ID 索引的 `aex:controls`，后者记录名称、菜单、按钮文字和显示状态。撤消、重做和重置一起处理这些数据。其他图层或参数的编辑不影响写入。若同一参数也被修改，宿主写入插件值并提示冲突，撤消恢复写入前的值。效果或图层已删除时提示未写入，锁定与只读检查沿用编辑命令。

| AE 能力 | BAE 对应 | 状态 | 请求 |
|---|---|---|---|
| 效果控件里的自绘区域 | 11/12 的效果控件面板 | 🟡 | R12-01 |
| 查看器叠加层和手柄、坐标换算 | 12 的合成 / 图层查看器 | 🟡 | R12-02 |
| Drawbot 绘图 | `ui::DisplayList` → 19 的 `bae.draw` | 🟡 | R19-05 |
| 插件按钮、选项和关于 | 效果控件触发独立辅助进程，Windows 传入 BAE 主窗口，macOS 在辅助进程主线程激活 AppKit | Windows 已接入，macOS 待实测 | R19-06、R11-01 |
| 许可激活窗口 | 未验证 | 🟡 | R19-06、R11-01（P3） |
| 读取摄像机、灯光、合成设置 | 19 计划的 `bae.scene` suite（19 规格 §14.2） | ✅（已由 19 计划） | — |
| 读写工程的 AEGP 调用 | 命令系统 / 脚本 API | ⛔ | — |
| 外部依赖（文件、字体）用于打包 | `get_dependencies`（19 规格 §8.9）→ 21 | ✅ | — |
| 宿主身份（`appl_id`） | 合规问题，不是技术问题 | ⛔（等 L-12） | — |

### 4.10 小结

- **19 的效果接口已经足以承载 AE 效果**：选择器、能力标志、请求字段、区域协商、checkout、像素格式、线程级别、GPU 互操作都能直接映射。19 规格 §9 的映射表经 `bae-aex-host` 的测试核对无误。
- 真正需要现在预留的只有少数几处：**动态贡献（R19-03）**、**参数模型的几处补全（R02-01、R02-07）**、**渲染时按需拉取输入且不死锁（R04-05）**、**工作色彩空间描述（R06-01、R06-02）**、**辅助进程的界面能力（R19-06）**，以及 12 的两个界面位置（R12-01、R12-02）。
- 其余差距或者 19 已经提出，或者可以等到 P3 再加（结构体都带 `struct_size`，suite 带版本号，加字段不破坏兼容）。

## 5. 预留请求

每条请求说明要加"什么"（类型、字段、标志、钩子或保证）和语义，不规定实现方式。时机：

- **现在**：接口形状现在就要允许，以后再改就得改核心 trait、持久化格式或调度模型。
- **P3**：等兼容层实现时再做，但现在的设计不能把它堵死。

19 已经提出的同类请求不再重复，只写增量。所有请求都按节点、Prim 或模块启用，不用 AE 插件的工程没有任何代价。已在对应任务书的"请求"一节留言（02、04、19、06、12、15），请负责人回复"接受 / 修改后接受 / 拒绝（理由）"。

### 5.1 给 02 doc-model（`crates/bae-model`）

| 编号 | 请求 | 时机 |
|---|---|---|
| R02-01 | **参数模型补全。** ① 增加没有值的参数类型（AE `NO_DATA`，通常配合自绘界面），占一个序号；② `ParamFlags` 增加"只能保持插值"（AE `CANNOT_INTERP`，用于数值参数）；③ `EffectParamDef` 可选的"旧工程值"：工程里缺少这个参数时用它而不是 `default`（AE `USE_VALUE_FOR_OLD_PROJECTS`）；④ 未知的 `kind` 能原样往返（例如保留原始 JSON），不让新版插件的工程在旧版 BAE 里打不开。`bae_aex_host::model::ModelGap` 的 `NoDataKind`、`HoldOnlyFlag`、`OldProjectValue` 对应 ①②③。 | 现在 |
| R02-03 | **状态槽语义（`state` 已合并，补充约定）。** 整体写入、整体替换，协同时最后写入者获胜、永不按字节合并；复制效果、复制图层、预合成、`.baez` 打包、导入时原样复制；占位时原样保留。19:R02-1 的 `state_plugin_version` 一并加上。 | 现在（只是约定） |
| R02-05 | **只有界面的参数值**（P3）：`STD_CONTROL_ONLY` 控件的当前值、复选框和按钮旁的文字。持久化定义和每实例的界面状态分开存放；界面状态不进撤销、不同步。 | P3 |
| R02-06 | **占位信息**：效果缺失时用于显示的名字和分类缓存，即 19:R02-3 的定义快照。match name 逐字节保存，不做大小写或 Unicode 归一化。 | 与 19:R02-3 一起 |
| R02-07 | **引用型参数的语义。** 图层参数的值要能区分"无"、"本图层"（复制效果或图层后仍指向新的本图层）和"某个图层"；蒙版参数引用同图层的一个蒙版。重命名、重排后引用不变；目标被删除时解析为"无"，不报错。目前 `ParamKind::Layer` 的文档写的是"none = this layer / none"，请明确。 | 现在 |
| R02-09 | **实现偏好**：每个效果实例可选地记录"自动 / 原生 / 某个 BAE 插件 / 原版 AE 插件"，工程级可以按 match name 设默认值。只记录偏好，不记录本机解析结果。 | P3 |
| R02-11 | **事件来源**：在 19:R02-7 的基础上，复制（带来源 Prim）、预合成（效果移到新合成）、撤销恢复被删除的 Prim（同一个 Prim ID）要能分辨，兼容层据此决定是否发 `SEQUENCE_RESETUP`。 | 现在 |
| R02-12 | **每个属性的变化戳**：廉价的单调版本号或内容哈希，04 用它回答"这段时间内输入是否变化"，不用真的渲染。 | P3 |

已由 02 合并、无需再提：稳定参数 ID 与 `param:NNNN`（原 R02-02）、不透明 `state` 字节、`EffectStatus::MissingPlugin`、图层品质 / 采样 / 运动模糊和合成位深 / 快门（原 R02-10）。已由 19 提出、20 附议：19:R02-1、19:R02-3、19:R02-4（原 R02-08）、19:R02-5（原 R02-04）、19:R02-7、19:R02-9。

### 5.2 给 04 compositor（`crates/bae-render`）

| 编号 | 请求 | 时机 |
|---|---|---|
| R04-01 | **预渲染可以只求边界。** 在 19:R04-1 的基础上写明：节点的 `pre_render` 可能被调用多次，也可能只为求边界（不跟随渲染），结果可以丢弃；每次计划最多执行一次渲染。 | 现在（只是约定） |
| R04-05 | **CPU 节点渲染时按需拉取输入，且不会死锁。** 预渲染声明的输入在渲染时才真正渲染（`get_input_*` 时拉取，声明了却没取用的不渲染）；插件节点在工作线程里阻塞等待上游时，那个线程可以就地执行上游子图（或线程池补一个线程），保证线程池被插件节点占满时不会死锁。上游可能又是同一个模块的另一个实例（重入）。 | 现在 |
| R04-06 | **节点自带暂存内存**：CPU 节点可以提供自己的暂存内存（与辅助进程共享的内存，经 R01-02 导入为 GPU 缓冲区），省掉进程外的两次拷贝（§6.6）。 | P3（不要堵死） |
| R04-08 | **缓存键可以附加节点提供的字节**（AE GUID mix-in），与 19 在 `BaePreRenderResult` 里加字段配合。 | P3 |
| R04-10 | **"输入是否变化"查询**：给定节点和时间范围，回答上游是否有变化（用 R02-12），不渲染。 | P3 |
| R04-13 | **内存记账**：插件分配的世界、句柄、暂存缓冲区计入 CPU/GPU 缓存预算，可以要求同步回收；内存不足是独立的错误类别，触发清缓存和重试，不弹错误。 | P3 |
| R04-16 | **非像素缓存条目**：注册缓存类、单飞计算、按大小计入同一预算、由所有者回收（对应 AE 计算缓存）。 | P3 |
| R04-17 | **节点输出质量状态**：失败、带水印、降级，导出前可以检查。 | P3 |

**验收请求**：带 CPU 节点机制编译和不带时，B1–B3 基准的帧时间应在噪声范围内相同（§6.5；与 19:R04-10 的 `cpu_node_roundtrip` 基准一起）。

已由 04 合并：`WorkFormat::Rgba32Float`（原 R04-03）。已由 19 提出、20 附议：19:R04-1（原 R04-01 主体）、19:R04-2（原 R04-02，20 提供转换着色器和测量）、19:R04-3（原 R04-07）、19:R04-4 / R04-11（原 R04-09）、19:R04-5（原 R04-08 主体）、19:R04-7（原 R04-04）、19:R04-9。原 R04-11、R04-12、R04-15 由 19 规格 §8.6、§9.1、§8.3 覆盖。

### 5.3 给 19 plugins（`crates/bae-plugin`、`sdk/c/bae_plugin.h`）

| 编号 | 请求 | 时机 |
|---|---|---|
| R19-03 | **动态贡献。** 一个插件可以在加载后按运行时发现的结果注册和注销任意数量的效果贡献，不必在 manifest 里静态列出（manifest 声明 `dynamic_contributions = true` 一类开关）。这些贡献同样参与 19 规格 §6.4 的版本选择、§20 的占位、插件管理器显示和工程插件锁（锁里按 match name 记录）。发现过程可以在后台、甚至在辅助进程里异步完成，结果进扫描缓存。兼容层靠它把扫描到的 AE 效果注册进来（§2.1）。**match name 例外**：19 约定插件效果的 match name 是 `<plugin-id>/<effect-id>`，兼容层注册的却是 AE 原始 match name（不加前缀）。原因：15 导入的第三方效果本来就以 AE match name 存在工程里（没有实现时是占位），兼容层注册同名定义后占位直接变成可用效果，文档一个字节都不用改，导回 AE 也不用转换。请 19 的 id 规则允许第一方插件 `bae.aex-compat` 注册这种名字。注销沿用现有的 `EffectRegistry::unregister_plugin("bae.aex-compat")`。 | 现在（定方向；可以作为 0.x 的增量 ABI） |
| R19-02 | **结构体扩展位**：`BaePreRenderResult` 将来增加"缓存键附加字节"（R04-08）；`BaeStatus` 之外允许"成功但附带提示消息"（AE 在成功时也可以返回提示文字）。现在只要求这两个结构体保持可扩展。 | P3 |
| R19-05 | **自定义界面（ABI 0.2）**：`ui_event` 与 `bae.draw` 定稿时参考 `bae_aex_host::ui`：事件类型（上下文开关、绘制、点击、拖动、按键、调整光标、鼠标离开、空闲）、上下文（效果控件的标题 / 控件区、合成查看器、图层查看器）、结果（已处理、保持捕获、重绘区域、光标、参数修改提议）、与后端无关的显示列表（保存/恢复、变换、裁剪、填充/描边路径、文字、图像）。 | 现在（ABI 0.2 设计时） |
| R19-06 | **辅助进程能力**：兼容层的 `bae-aex-runner` 复用 19 的进程外传输层（共享内存帧槽、控制消息、回调 RPC）。在 19 规格 §15.2 的基础上需要：插件任意线程发起的同步回调；回调未返回时宿主可以再调用辅助进程（嵌套）；每个辅助进程多个在途调用；辅助进程有主线程消息循环，能显示插件自己的模态窗口（选项、许可激活），父窗口是 BAE 主窗口，模态期间宿主暂停对该实例的编辑并排队渲染。 | 现在（形状），P3（实现） |
| R19-08 | **没有 manifest 的模块的信任策略**：AE 模块没有 `bae-plugin.toml`，信任记录要能按二进制摘要、签名身份、架构和来源目录记录；打开或同步工程永远不会自动加载未经同意的二进制，而是进入"需要确认"状态。 | 现在（数据形状），P3（界面） |

已由 19 覆盖、无需再提：原 R19-01（生命周期，`selector` 测试核对）、R19-04（GPU 互操作，19 规格 §12）、R19-07（能力与线程，`caps` 测试核对）、R19-09（`parallel_for`）、R19-10（重启后重新初始化，19 规格 §15.5）。19 的请求 19:R20-1 已完成（§2.5）。

### 5.4 给 01、06、11/12、15

| 编号 | 负责 | 请求 | 时机 |
|---|---|---|---|
| R01-02 | 01 | **共享内存与外部内存**：把（共享的）主机内存导入为 GPU 缓冲区（Metal `newBufferWithBytesNoCopy`、D3D12 `OpenExistingHeapFromAddress`），以及跨进程可导出的缓冲区和栅栏。用于进程外零拷贝（§6.6）和进程外 GPU 效果。 | P3（不要堵死） |
| R01-05 | 01 | **辅助程序的打包与签名**：按架构打包辅助可执行文件（macOS arm64，以及 Rosetta 还在时的 x86_64；Windows x64 和 ARM64），只有辅助程序带"允许加载其他开发者代码"的 entitlement，主程序保持库验证。与 19:R01-8 一起。 | P3 |
| R06-01 | 06 | **可查询的工作色彩空间描述**：原色、白点、传递函数、是否线性化、"用 1.0 gamma 混合"、是否启用色彩管理、ICC 配置文件字节、OCIO 来源（配置、工作空间、显示/视图）。渲染节点和兼容层都能读到；颜色参数值能无损转换到这个编码。 | 现在 |
| R06-02 | 06（+04） | **缓冲区保持工作空间自己的编码**（包括 AE 默认的非线性 sRGB）；"用 1.0 gamma 混合"是混合操作的选项，不是在节点之间重新编码缓冲区。06 提供 GPU 片段（带零 alpha 保护的去预乘 → 传递函数 / 矩阵 → 重新预乘），只在 CPU 节点需要不同编码时由 04 插入。 | 现在 |
| R11-01 | 11 | **线程安全的消息中心**：任何线程都能提交（效果实例、级别、文字、是否模态）；交互时显示，播放、后台渲染和命令行时只记日志。 | P3 |
| R11-02 | 11 | **命名光标、主题查询、信息面板输出**。 | P3 |
| R12-01 | 12 | **效果控件里的自绘区域**：一行参数可以由效果绘制标题区和 / 或控件区，全宽、高度由效果设置且可变，坐标是面板坐标，支持鼠标捕获和键盘焦点。 | 现在（留位置） |
| R12-02 | 12 | **查看器叠加层与视图变换**：合成和图层查看器在画面上方为选中的效果回放显示列表、转发事件（拖动时捕获、键盘焦点、悬停、离开），并提供视图变换快照（面板像素 ↔ 合成 / 图层像素，含缩放、平移、降采样、像素宽高比、设备缩放）。 | 现在（留位置） |
| R12-03 | 12 | **效果元数据展示**：隐藏但可解析的旧效果、"已弃用"分组、徽标（GPU、非线程安全、水印、BAE 里支持有限）、支持网址、说明和搜索关键词、"关于"和"选项…"按钮。 | P3 |
| R15-01 | 15 | **match name 逐字节保留，区分第一方**：导入时不改写 match name；`ADBE ` 前缀的效果只走 15 的原生映射表，永远不交给兼容层；其余原样交给解析器，并记录 AE 显示名供占位使用。 | 现在 |
| R15-02 | 15 | **导入时保留原始 AE 效果数据**：原 match name、插件版本、按参数 ID 的原始值和关键帧、任意数据值、以及保存的扁平序列数据（写进 `state`）——即使效果映射到了 BAE 原生实现也保留，方便以后切换实现和导回 AE。导入报告标出拿不到序列数据的效果（例如通过 ExtendScript 导出时读不到）。 | 现在 |

01 的原 R01-01、R01-03 已由 19:R01-3、19:R04-7 覆盖；R01-04（辅助进程的平台原语）由 19 的 `bae-plugin-runner` 一并解决。

## 6. 性能评估

性能是 BAE 的第一优先级，所以兼容层只有一条预算规则：**AE 插件只能在托管它的渲染节点上花时间。** 本节测量这种节点在插件自身计算之外增加的代价，并说明不用 AE 插件的工程为什么完全不受影响。

### 6.1 一个 CPU AE 节点给 GPU 渲染图增加了什么

BAE 的工作缓冲区是 GPU 上的预乘 RGBA16F 纹理（可选 RGBA32F）。CPU AE 效果要的是主机内存里的打包 ARGB 世界（8/16/32 位）。所以托管它要插入三步：

1. **编码 + 读回**：把输入区域转换成 AE 世界的布局，并让 CPU 能读到。
2. **插件调用**：插件读输入世界、写输出世界。
3. **上传 + 解码**：让 GPU 能读到输出世界，再转换回工作纹理。

测了三种做法：

| 做法 | 编码 / 解码在哪里运行 | 跨总线的字节 | 用途 |
|---|---|---|---|
| **GPU 转换**（推荐，19:R04-2） | GPU 计算着色器（`crates/bae-aex-host/src/shaders/convert.wgsl`）直接写进按 AE 世界布局排列的可映射缓冲区，插件就地读写映射内存 | 每个方向正好一个世界 | 设计目标 |
| GPU 转换，**统一内存零拷贝** | 同上，但计算着色器直接写可映射缓冲区（`wgpu::Features::MAPPABLE_PRIMARY_BUFFERS`），省掉一次缓冲区之间的拷贝 | 同上，少一次 GPU 拷贝 | Apple Silicon、集成显卡 |
| CPU 转换（对照） | 先原样读回 RGBA16F，再在 CPU 上转换（`pixel::{encode,decode}_parallel`） | 每个方向一张半精度纹理 | 只作基线 |

### 6.2 测量方法

- 基准程序：`crates/bae-aex-host/bench/roundtrip`（独立 package，有自己的工作区，wgpu 不进入 `bae-aex-host` 的依赖）。运行：`cargo run --release --manifest-path crates/bae-aex-host/bench/roundtrip/Cargo.toml`（加 `-- --quick` 做冒烟测试）。
- "插件"是从输入世界到输出世界的直通 `memcpy`，也就是最便宜的效果。任何真实效果都在此之上增加自己的计算；而任何要碰每个像素的效果至少也要付出这一次拷贝。
- 计时是每帧的墙钟时间，包括命令提交和 GPU→CPU→GPU 的同步。1080p 取 25 帧、2160p 取 12 帧的中位数（预热 2 帧），括号里是 p90。
- 同一次运行里检查正确性：WGSL 编码器在每种位深下与 CPU 参考实现逐位一致；"世界 → GPU 解码 → 编码"在每种位深下都能精确还原世界。（8 位时 GPU 解码到 `rgba16float` 可能与 CPU 参考差 1 个半精度 ulp，因为 Metal 写存储纹理时的 float→half 舍入不总是"就近取偶"；这不影响往返结果。）
- 机器：Apple M1 Pro（10 核 CPU：8 性能核 + 2 能效核；16 核 GPU），16 GB 统一内存，macOS（Darwin 25.2），wgpu 30.0.2 / Metal，Rust 1.100 release 构建。测量时机器上还有其他构建在跑（负载约 3.5），所以数字偏保守。

### 6.3 结果（每帧毫秒，中位数（p90））

| 画面 | 位深 | 世界大小 | **GPU 转换合计** | 读回 + 映射 | 插件 memcpy | 上传 + 解码 | **统一内存零拷贝合计** | CPU 转换合计（10 线程） | CPU 转换合计（1 线程） |
|---|---|---|---|---|---|---|---|---|---|
| 1080p | 8 位 | 8.3 MB | **1.42**（1.46） | 0.58 | 0.22 | 0.62 | **1.10**（1.15） | 7.79（7.94） | 23.31 |
| 1080p | 16 位 | 16.6 MB | **1.76**（1.86） | 0.70 | 0.34 | 0.72 | **1.27**（1.32） | 8.13（8.46） | 23.72 |
| 1080p | 32 位 | 33.2 MB | **2.91**（3.21） | 1.10 | 0.74 | 1.08 | **1.98**（2.03） | 7.65（8.18） | 17.74 |
| 2160p | 8 位 | 33.2 MB | **3.95**（4.08） | 1.51 | 0.78 | 1.68 | **2.84**（2.88） | 29.59（36.88） | 88.67 |
| 2160p | 16 位 | 66.4 MB | **5.49**（5.74） | 1.93 | 1.50 | 2.05 | **3.48**（3.53） | 29.84（30.81） | 92.85 |
| 2160p | 32 位 | 132.7 MB | **9.95**（10.34） | 3.47 | 3.01 | 3.45 | **6.64**（6.81） | 26.77（27.49） | 67.84 |

单是 CPU 上的转换（10 线程）在 1080p 8 位就要 1.7 + 2.3 ms，2160p 8 位要 6.9 + 9.0 ms（编码 + 解码），比整个 GPU 转换往返还慢。

### 6.4 解读

- **瓶颈不是总线，是 CPU 转换。** GPU 转换路径每个方向只搬一次世界，在这台机器上有效带宽约 35–40 GB/s，转换本身在 GPU 上只要几微秒。CPU 转换即使用满所有核也慢 5–7 倍，单线程慢 15–23 倍。**所以转换必须在 GPU 上做**（19:R04-2）。
- **占一帧预算的比例**（GPU 转换，不含插件自身计算）：1080p 8 位约 1.4 ms（30 fps 帧预算的 4%，60 fps 的 8.5%）；1080p 32 位约 2.9 ms；2160p 8 位约 4 ms；2160p 32 位约 10 ms。统一内存零拷贝再省 25–35%。
- **位深的选择很重要。** 32 位世界是 8 位的 4 倍字节。BAE 给每个插件"在工程工作精度下无损的最小位深"（`EffectCaps::preferred_cpu_depth`，§3.6）。
- **ROI 让一切变小。** SmartFX 效果只请求需要的区域（§3.7）。转换着色器接受原点和尺寸（`ConvertParams`），代价随请求面积变化，而不是随图层大小。04 要把协商后的区域传下去，而不是转换整个图层。
- **延迟与吞吐。** CPU 节点是一个 GPU→CPU 同步点。如果调度器同步等待它，GPU 和 CPU 时间相加；如果 CPU 节点异步运行（插件运行时继续提交其他图层、内存预览或导出的下一帧的 GPU 工作，R04-05），吞吐变成 `max(GPU, CPU)`，只有交互延迟还是两者之和。
- **独立显卡（Windows）——估算，未实测。** PCIe 4.0 ×16（实际约 20–25 GB/s）上传输部分约为 2 × 世界大小 / 22 GB/s：1080p 8 位约 0.8 ms，2160p 32 位约 12 ms，再加上与上面相近的提交和同步开销。PCIe 3.0 约翻倍。零拷贝变体不适用于独立显卡。等 04 的基准环境就绪后在 Windows 参考机（RTX 3060 级）上实测；基准程序不用改就能在 Windows（`dx12`）上编译。
- **真实代价以插件自身为主。** 直通 `memcpy` 是下限。任何至少读写每个像素一次的效果，自身代码的开销都比这大（例如可分离模糊至少两遍）。所以宿主开销只占 CPU 效果总代价的一小部分，而支持 GPU 的 AE 效果完全没有这部分开销。

### 6.5 不用 AE 插件的工程没有任何代价

这是设计保证，由三处共同保证：

1. **构建与链接。** 兼容层是单独分发的插件包（§2.2），主程序不链接任何 AE 相关代码。P1 阶段 `bae-aex-host` 不被 `apps/bae` 依赖，release 体积增加为 **0**。
2. **解析。** 效果按 §2.3 的顺序解析，兼容层只处理没有其他实现认领、且用户已启用兼容层的 match name。在那之前不加载、不扫描任何东西；扫描在后台进行，不在启动路径上。
3. **渲染图。** CPU 节点、暂存缓冲区、映射和 CPU↔GPU 栅栏只为需要它们的节点存在（19:R04-2）。没有 CPU 节点的渲染图不分配暂存内存、不读回、没有额外同步点。每个节点的调度开销是一次按节点种类的分派，所有节点本来就要付。**给 04 的验收请求**：带与不带 CPU 节点机制编译，B1–B3 的帧时间在测量噪声内相同。

### 6.6 进程外托管的代价

同一个基准还测了把插件放进辅助进程的额外开销（§2.4）。辅助进程映射一块共享内存文件，用管道通知：

| 画面 | 位深 | IPC 往返（µs，中位数 / p90） | 拷进共享内存（ms） | 拷出共享内存（ms） |
|---|---|---|---|---|
| 1080p | 8 位 | 4.3 / 11.5 | 0.20 | 0.26 |
| 1080p | 16 位 | 3.5 / 3.7 | 0.38 | 0.42 |
| 1080p | 32 位 | 4.2 / 5.1 | 0.74 | 0.75 |
| 2160p | 8 位 | 3.5 / 4.1 | 0.74 | 0.74 |
| 2160p | 16 位 | 3.9 / 6.3 | 1.54 | 1.52 |
| 2160p | 32 位 | 3.9 / 7.5 | 3.01 | 2.99 |

- **通知开销可以忽略**：一次调用约 4 µs。即使一个效果每帧做几十次宿主回调（其他时间的参数、图层 checkout、读工程的 suite 调用），加起来也远小于 1 ms。
- **额外拷贝可以避免。** 朴素做法把映射的 GPU 暂存缓冲区拷进共享内存再拷回来（1080p 8 位多 0.5 ms，2160p 32 位多 6 ms）。如果 GPU 暂存缓冲区直接分配在共享内存里，插件进程读写的就是 GPU 拷贝的那块内存，进程外只多 IPC 的开销。这需要 GPU 层能导入主机内存：Metal `newBufferWithBytesNoCopy`（页对齐的共享内存）、D3D12 `ID3D12Device3::OpenExistingHeapFromAddress`、Vulkan `VK_EXT_external_memory_host`，即 R01-02 和 R04-06。在 Apple Silicon 上这样做，进程外和进程内一样快。
- **建议**：默认进程外（崩溃隔离、其他架构、签名分离，§2.4）。只对用户明确信任的模块提供进程内模式，主要是为回调很多的效果省掉每次约 4 µs。

### 6.7 小结

| 场景 | 每个 AE 节点每帧增加的代价（不含插件自身计算） |
|---|---|
| 不用 AE 插件的工程 | **0**（不加载、没有 CPU 节点、没有同步点） |
| 在匹配框架（Metal / D3D12）上运行的 GPU AE 效果 | 只有 GPU 上 RGBA16F ↔ BGRA128 的转换：几微秒；没有 CPU 传输 |
| CPU AE 效果，1080p，Apple Silicon（统一内存零拷贝） | 1.1 ms（8 位）– 2.0 ms（32 位） |
| CPU AE 效果，2160p，Apple Silicon（统一内存零拷贝） | 2.8 ms（8 位）– 6.6 ms（32 位） |
| CPU AE 效果，独立显卡（估算） | 约 1 ms（1080p 8 位）– 约 15 ms（2160p 32 位） |
| + 进程外，共享暂存内存（R01-02、R04-06） | 每次调用 / 回调 + 约 4 µs |
| + 进程外，朴素的额外拷贝 | + 0.5 ms（1080p 8 位）– 6 ms（2160p 32 位） |

## 7. 合规评估

这是一份**在任何 P3 工作（加载、链接或模仿 AE 效果 ABI）之前**必须回答的问题清单，只列问题，不下结论。负责：**法务** = 法律顾问（按美国 / 欧盟 / 中国区分），**工程**，**产品**（产品与品牌），**安全**，**发布**（发布工程）。每条的理由和需要收集的证据（含链接）见附录 §21。

### 7.1 Adobe SDK 与开发者条款

| 编号 | 问题 | 负责 |
|---|---|---|
| L-01 | AE SDK 现在受哪份条款约束：2023 版《Adobe Developer Terms of Use》、SDK 自带的许可文件，还是两者？ | 法务 |
| L-02 | 条款是否允许用头文件或示例来做一个**宿主**？条款把许可范围限定为"与 Adobe 软件配合使用的开发者软件"，运行第三方插件的宿主很可能不在其中。 | 法务 |
| L-03 | SDK 材料能否再分发？条款只允许以目标代码形式随获批的开发者软件分发，禁止拆分和再许可。BAE 是开源的（Apache-2.0），分发的就是源码。 | 法务 |
| L-04 | 条款禁止逆向工程（包括监视输入输出来重建系统），并要求行使法定互操作权利之前先问 Adobe。BAE 要不要发这个请求？它是否约束接受过条款的人？ | 法务 |
| L-05 | 条款禁止把开发者工具和开源软件结合到迫使其公开源码的程度。只要有任何 SDK 衍生物进入 Apache-2.0 仓库，就有风险吗？ | 法务、工程 |
| L-06 | 接受条款（例如为了测试 BAE 自己的 AE 端插件）是否附带对 BAE 自身知识产权的不主张条款？ | 法务 |
| L-07 | 主要资料来源是社区托管、注明"仅供教育用途"、内容版权归 Adobe 的指南。把它转述进本文和附录是否可以？引用要不要进一步限制？ | 法务 |

### 7.2 净室流程

| 编号 | 问题 | 负责 |
|---|---|---|
| L-10 | 团队划分：规格组只读公开指南和厂商文档，用 BAE 自己的术语写规格；实现组只读这份规格；两组都没有读过 Adobe 头文件或示例，也没有接受开发者条款。 | 法务、工程 |
| L-11 | **ABI 数值**（选择器编号、标志位、结构体布局、错误码、suite 名和版本）从哪里来？选项：(a) 头文件（触及 L-02/L-03）；(b) 观察已获许可的插件二进制（逆向，取决于 L-04 和各地法律）；(c) 按条款先问 Adobe；(d) 第三方的干净文档。没有这些数值 P3 的 FFI 层做不出来；骨架 crate 刻意一个都没有。 | 法务、工程 |
| L-12 | 宿主身份：BAE 能否报告 AE 的 `appl_id` 或类似 AE 的 API 版本，让插件走 AE 的代码路径？可能涉及冒充、违反插件 EULA、规避技术措施（L-17）；如实报告 BAE 身份又可能让插件拒绝运行。 | 法务、产品 |
| L-13 | 在文档里用 `PF_*`、`AEGP_*` 这类短标识符做交叉引用是否可以？BAE 的公开 API 要不要完全避开它们？ | 法务 |
| L-14 | 测试素材：能否用商业插件测试？试用许可是否允许在非 Adobe 宿主里测试？ | 法务、工程 |

### 7.3 版权与互操作（分地区）

| 编号 | 问题 | 负责 |
|---|---|---|
| L-15 | **美国**：Google v. Oracle 的合理使用推理是否覆盖重新实现插件 API 的宿主端？其他互操作判例是否适用？ | 法务（美） |
| L-16 | **欧盟**：计算机程序指令 2009/24/EC 第 6 条（为互操作而反编译）、第 5(3) 条（使用中观察、研究、测试）、第 8 条（与之冲突的合同条款无效）是否适用？SAS v WPL 认为功能、编程语言和数据格式不受保护。 | 法务（欧） |
| L-17 | **美国 DMCA §1201**：如果插件的宿主检查或许可检查算技术保护措施，报告伪造身份是否构成规避？§1201(f) 的互操作例外是否覆盖？ | 法务（美） |
| L-18 | **中国**：《计算机软件保护条例》第 6 条（不保护思想、处理过程、操作方法）和第 17 条（为学习研究软件设计思想和原理的使用）；有没有明确的为互操作反编译的例外？与反不正当竞争法、商业秘密的关系？ | 法务（中） |
| L-19 | 适用哪国法律：Adobe 条款、各插件 EULA、用户所在地。 | 法务 |

### 7.4 商标与命名

| 编号 | 问题 | 负责 |
|---|---|---|
| L-20 | 能否说"兼容 Adobe After Effects 插件"？Adobe 的商标指南只允许真实、不引起混淆的指称性用语，要求完整产品名和归属声明。 | 法务、产品 |
| L-21 | 仓库和代号是 **"betterAfterEffects"**。Adobe 的指南禁止在产品名、公司名、域名里使用 Adobe 商标或近似名称。公开发布前，内部代号、仓库名或任何公开产物要不要改名？（`bae-` 前缀本身是中性的。） | 法务、产品 |
| L-22 | 界面上能否用"AE"这个缩写？能否向用户显示 `.aex`？ | 法务、产品 |
| L-23 | 插件托管界面里必须避开 Adobe 图标、标志和专有的 UI 字体（指南说该字体不许插件界面使用）。 | 工程、产品 |
| L-24 | 在效果浏览器和兼容列表里显示第三方产品名是否属于指称性合理使用？需不需要"厂商未背书"的声明？ | 法务、产品 |

### 7.5 专利（只标记）

| 编号 | 问题 | 负责 |
|---|---|---|
| L-25 | 两阶段渲染与输入区域协商（SmartFX）、带每线程状态的多帧渲染、计算缓存、GPU 效果设备初始化，有没有 Adobe 或第三方专利？粗略搜索没找到，但这**不是**排查结论。ROI 协商也是 BAE 原生的设计（04），所以不只是兼容层的问题。 | 法务 |
| L-26 | 插件厂商有没有专利会因 BAE *托管*（而不是运行）其效果而被牵涉？ | 法务 |

### 7.6 第三方插件 EULA、激活与反篡改

| 编号 | 问题 | 负责 |
|---|---|---|
| L-30 | BAE 要不要扫描或加载 Adobe 自己的插件目录？那里也有 **Adobe 第一方 `.aex` 效果**，受 AE EULA 约束。（当前设计：永远不交给兼容层，§2.3。） | 法务、工程 |
| L-31 | 各主要插件的 EULA 是否限定宿主程序、机器数或席位、只渲染使用（例如 `aerender` 专用许可）、或禁止预渲染成素材？ | 法务 |
| L-32 | 每个模块一个辅助进程、辅助进程重启，会不会多占浮动席位或重新触发激活？BAE 的命令行或 NAS 渲染算不算"只渲染"使用？ | 工程、法务 |
| L-33 | BAE 的隔离、共享内存世界或系统调用过滤会不会触发插件的反篡改检测？会不会被认为是篡改？ | 工程、法务 |
| L-34 | 声称支持某插件之前，要不要先取得主要厂商的书面许可或合作？ | 产品、法务 |
| L-35 | 通过托管插件加载的厂商内容包（预设、3D 模型、LUT），其内容许可是否限定只能在 AE 里用？ | 法务 |

### 7.7 代码签名、公证与系统策略

| 编号 | 问题 | 负责 |
|---|---|---|
| L-36 | macOS hardened runtime 禁止加载其他 Team ID 的代码。是否只让单独的辅助程序带 `disable-library-validation`，主程序保持库验证？ | 发布、安全 |
| L-37 | macOS 15 起不加载未签名插件。BAE 是否永远不对用户的插件做临时签名或重签名（改动第三方二进制可能涉及 EULA 和反篡改）？ | 法务、发布 |
| L-38 | 用 Rosetta 托管只有 Intel 版本的插件是否值得做（Apple 计划在 macOS 27 之后收缩 Rosetta）？ | 产品、工程 |
| L-39 | Windows 的 Smart App Control 或 WDAC 策略会不会阻止辅助进程加载未签名的 `.aex`？应用商店渠道是否禁止加载第三方原生代码？ | 发布 |

### 7.8 用户数据与隐私

| 编号 | 问题 | 负责 |
|---|---|---|
| L-41 | 宿主序列号和注册信息（用户名、单位、序列号）返回什么？把个人信息交给第三方代码涉及 GDPR / 个人信息保护法。默认返回不可识别的占位值。 | 法务、工程 |
| L-42 | 插件会联网（激活、更新检查、遥测）。BAE 是否要告知、按模块允许或阻止联网、记录日志？第三方代码在 BAE 里发起的跨境传输如何处理？ | 法务、安全 |
| L-43 | 打开共享或协作工程不能导致 BAE 未经同意加载原生代码。按二进制的信任记录（R19-08）够不够？ | 安全 |
| L-44 | 辅助进程的崩溃报告包含第三方代码和内存（可能含用户素材和许可令牌），能否上传给 BAE 或转给厂商？ | 法务、安全 |

### 7.9 责任、安全与支持

| 编号 | 问题 | 负责 |
|---|---|---|
| L-45 | 托管的插件崩溃、损坏工程或渲染错误时谁负责？需要什么免责声明？ | 法务、产品 |
| L-46 | 进程外托管是**安全**边界还是只是**稳定性**边界？没有系统沙箱时，插件仍有用户的全部权限；加系统沙箱又可能破坏许可（L-32）。 | 安全 |
| L-47 | 插件报告输出带水印或是试用版时，导出是否要警告或阻止？否则用户可能交付带水印的成片，BAE 也可能被指去除水印。 | 产品、工程 |

### 7.10 BAE 兼容层自身的开源许可

| 编号 | 问题 | 负责 |
|---|---|---|
| L-50 | 兼容层能否和 BAE 其余部分一样用 Apache-2.0？还是作为单独许可、单独分发的可选组件（§2.2 的设计已经按单独分发准备）？ | 法务、产品 |
| L-51 | 贡献者来源：P3 代码的贡献者是否需要 CLA / DCO，外加"没看过 Adobe SDK 头文件和示例、没接受开发者条款"的声明？ | 法务 |
| L-52 | 本文和 crate 文档本身能否以 Apache-2.0 发布（与 L-07 相关）？ | 法务 |

### 7.11 决策关卡

| 关卡 | 解锁的工程步骤 | 必须先回答 |
|---|---|---|
| G0：现在（P1） | 用 BAE 术语写文档和骨架 crate（没有 ABI 数值、没有头文件） | L-07、L-13、L-21、L-52；CI 保持 L-05 的仓库卫生 |
| G1 | 任何贡献者为 BAE 的工作阅读 AE SDK 头文件或示例、接受开发者条款 | L-01–L-04、L-06、L-10、L-51 |
| G2 | 获取 ABI 数值；编写 P3 的 FFI 层 | L-11、L-15–L-19 |
| G3 | 在实验室加载第三方插件（测试） | L-14、L-30、L-31、L-33、L-36、L-37 |
| G4 | 决定报告什么宿主身份 | L-12、L-17、L-34 |
| G5 | 公开发布兼容层或做任何"兼容"声明 | L-20、L-22、L-23、L-25、L-32、L-38–L-47、L-50 |

**决定（2026-12-02 用户决定，2026-12-07 记录）：G1、G2 已放行。** 用户原话："可以读 Adobe SDK，我是开源的也不盈利没关系。"

- G1：开发者可以为兼容层阅读 AE SDK 的头文件和示例。
- G2：ABI（选择器编号、结构体布局、标志位、错误码、suite 名字）一律来自 crates.io 上的 `after-effects-sys` 0.4.0。它自带由 AE SDK 25.6 生成的 `bindings_macos.rs` / `bindings_win.rs`，许可是 Apache-2.0 / BSD-3-Clause / MIT / Zlib。没设 `AESDK_ROOT` 时直接用这两份绑定，不需要下载 SDK。
- 仓库和安装包里都不放 SDK 文件（头文件、示例、PDF）。不点任何 Adobe 登录；真要下载 SDK，由用户自己下。
- 只有辅助进程 `bae-aex-runner` 依赖这份绑定。`bae-aex-host` 仍用 BAE 自己的命名，但为了不执行代码就能扫描插件，可以写 PiPL 的属性键。
- G3：2026-12-07 用户把"尽可能像在 AE 里一样原生使用 AE 插件（.aex / .plugin）"列为最大的事。按这个要求，在开发机和 5090 上加载用户装的第三方插件做测试，插件都放在进程外运行。G4、G5 仍待回答。

### 7.12 当前 P1 的做法（交给法务的事实，不是结论）

| 做法 | 位置 | 相关问题 |
|---|---|---|
| 仓库里没有 Adobe 头文件、示例或二进制；不加载、不链接任何东西 | `crates/bae-aex-host/src/lib.rs`（状态与规则 3）；ARCHITECTURE §15 "合规" | L-03、L-05 |
| 没有 ABI 数值：选择器编号、标志位、错误码、suite 名都刻意不写 | crate 规则 3；本文的写作规则 | L-11 |
| SDK 标识符只在文档和注释里作交叉引用；类型用 BAE 命名，与 AE 结构体布局不兼容 | crate 规则 2 | L-13 |
| 事实来自公开指南（社区版本，© Adobe），转述并逐页注明出处 | 本文、附录 | L-07、L-52 |
| `#![forbid(unsafe_code)]`，没有 FFI | `crates/bae-aex-host` | L-11 |
| 仓库许可是 Apache-2.0 | 根 `Cargo.toml` | L-05、L-50 |
| 工作名称里含 "AfterEffect" | 仓库名和 Orca 工作区名 | L-21 |

## 8. `bae-aex-host` 骨架

`crates/bae-aex-host` 只放翻译层的**数据结构和纯转换函数**。它不加载任何东西、不链接任何 Adobe 的东西，没有 FFI，没有 `unsafe`（`#![forbid(unsafe_code)]`），唯一的依赖是 `bae-model`（02，无 GPU），用来在编译期核对参数映射。

### 8.1 构建与测试

```sh
cargo test   -p bae-aex-host
cargo clippy -p bae-aex-host --all-targets -- -D warnings
# GPU 往返基准（独立 package，有自己的工作区；wgpu =30.0.2）：
cargo run --release --manifest-path crates/bae-aex-host/bench/roundtrip/Cargo.toml [-- --quick]
```

### 8.2 设计规则

1. **只在用到的地方付出代价。** 不用 AE 插件的工程的渲染热路径上，碰不到这里的任何东西（§6.5）。
2. **BAE 自己的命名。** 每个类型都由 BAE 命名和设计。AE 标识符只出现在文档里，作为对照公开指南的交叉引用。没有任何结构体与 AE 结构体布局兼容；P3 的 FFI 层负责转换。
3. **ABI 只在辅助进程里。** 选择器编号、标志位位置、错误码数值、结构体布局和 suite 名字只出现在 `bae-aex-runner` 里，取自 `after-effects-sys` 的绑定（§7.11 的决定）。本 crate 只写不执行代码就能扫描插件所需的 PiPL 属性键。
4. **纯函数、可测试。** 转换（时间、定点数、像素、标志 → 渲染需求、协议顺序、参数 → `EffectDef`）都是带单元测试的纯函数。
5. **与 19 的接口自动核对。** `selector` 和 `caps` 的测试读取 `sdk/c/bae_plugin.h`，回调名和线程级别对不上时测试失败。

### 8.3 模块

| 模块 | AE 概念（本文章节） | 主要类型 / 函数 | BAE 对应（请求） |
|---|---|---|---|
| `pipl` | PiPL、match name、版本、入口（§3.1、§3.3） | `PluginDescriptor`、`MatchName`、`hosting_feasibility` | 19 注册表（R19-03）、Prim 上的效果身份 |
| `selector` | 命令选择器、调用顺序（§3.2） | `Selector`、`SelectorInfo`、`LifecycleHook`、`ProtocolTracker` | `BaeEffectVTable1`（§2.5） |
| `caps` | 能力标志（§3.4） | `EffectCaps`、`NodeRequirements`、`Concurrency`、`BaeThreading` | 19 的标志与线程级别、04 的节点需求 |
| `params` | 参数定义与标志（§3.5） | `ParamDescriptor`、`ParamKind`、`BaeParamMapping`、`validate_param_list`、`ArbOp` | 02 参数模型 |
| `model` | （转换） | `effect_def`、`param_def`、`ModelGap`、`COMPAT_PLUGIN_ID` | `bae_model::EffectDef`（R02-01、R02-07） |
| `time` | 时间字段（§4.5） | `AeTimeBase`、flicks 换算 | `BaeRenderInfo.time` |
| `geometry` | 矩形、有理数缩放、16.16 定点数 | `LRect`、`RationalScale`、`Fixed` | 渲染请求 |
| `pixel` | 像素世界、8/16/32 位（§3.6） | `WorldDesc`、`PixelDepth`、`encode` / `decode`（含并行版本）、`FloatPolicy` | 19:R04-2 的 CPU 节点 |
| `shaders` | （BAE 的 GPU 转换） | `CONVERT_WGSL`、`ConvertParams` | 19:R04-2 |
| `smart` | SmartFX、checkout（§3.7、§3.9） | `PreRenderSession`、`RenderPlan`、`SmartRenderSession`、`CacheKeyMixer` | `pre_render` / `checkout_input`（R04-01、R04-05） |
| `sequence` | 全局 / 序列 / 帧数据（§3.8） | `StateBlob`、`RestoreCause`、`RenderStateAccess` | 02 `state`（R02-03、R02-11） |
| `gpu` | GPU 框架、BGRA128 世界（§3.11） | `GpuFramework`、`NativeDeviceHandles`、`GpuWorldDesc`、`interop_route` | `bae.gpu.native` |
| `ui` | 事件、自定义界面、Drawbot（§3.12） | `UiEvent`、`UiWindow`、`DisplayList`、`DrawCmd` | `ui_event` / `bae.draw`（R19-05、R12-01、R12-02） |
| `suites` | suite（§3.13） | `SuiteKey`、`SuiteInfo`、`Tier`、`negotiate` | 19 的版本化 suite |
| `process` | （宿主的选择，§2.4） | `HostingMode`、`FrameSlot`、`HostToSandbox`、`SandboxToHost`、`CallbackKind`、`crash_policy` | 19 进程外模式（R19-06）、01（R01-02） |
| `resolve` | 导入时按 match name 解析（§2.3） | `Resolution`、`EffectProviders`、`resolve` | 19 注册表、02 占位、15 导入 |
| `error` | 错误类别 | `PluginError` | 19 的 `BaeStatus` 与诊断 |

### 8.4 已知与指南不一致之处（P3 开工时修正）

附录在各节末尾逐条核对了骨架与公开指南（附录 §2.12、§3.9、§5.15、§6.14、§13.6、§15.8、§16.9）。主要的几处：几个选择器的线程归属写成了"渲染线程"，指南说是界面线程；`MatchName` 应只接受 7 位 ASCII，并识别 `ADBE ` 前缀；一个模块应能有多个描述（多 PiPL）；`ParamDescriptor` 的 disk id 回退规则应按整个列表（第一个 id 为 0 时整体编号）；图层参数应带"取哪一级结果"（源 / 蒙版后 / 效果后）；能力标志应区分静态和动态。这些都不影响 02/04/19 的接口，只影响兼容层内部，留到 P3 实现时一并修正。

## 9. 分阶段计划

| 阶段 | 里程碑 | 内容 | 前提 |
|---|---|---|---|
| **P1（现在，0.0.1）** | M1 | 本文；`bae-aex-host` 骨架（数据结构、纯转换、与 19 C ABI 的自动核对、`EffectDef` 转换）；GPU 往返基准；对 02/04/19/06/12/15 的预留请求 | 合规关卡 G0 |
| **P2（随各工作流推进）** | M1–M2 | 各负责人处理 §5 中标为"现在"的请求：02 的参数模型补全和引用语义、04 的按需拉取与不死锁、06 的工作空间描述、19 的动态贡献和辅助进程能力形状、12 的界面位置。20 跟进核对，接口变化时更新骨架和测试。 | — |
| **P3a：可行性验证** | M3 | 用公开资料完成 PiPL 静态解析（不执行代码）和扫描缓存；用真实工程统计第三方效果的使用情况，确定先做哪一级（§3.15，§10 Q5）；向法务提交附录 §21.13 的证据包 | G1 |
| **P3b：A 级原型** | M3 | 单独分发的插件包 `bae.aex-compat`：适配器 + `bae-aex-runner` 辅助进程；SmartFX 与旧式 CPU 渲染、参数、序列数据、多帧渲染、逐像素 suite；只在实验室用获准的插件测试 | G2、G3 |
| **P3c：B / D 级** | M3 之后 | 自定义界面（ABI 0.2 的 `ui_event` / `bae.draw`）、选项与许可窗口、计算缓存、只读场景 API（`bae.scene`） | 19 ABI 0.2 |
| **P3d：C 级（GPU）** | 视需要 | 进程内 Metal / D3D12 GPU 效果；评估跨进程 GPU 共享（R01-02） | 用户信任模型定稿 |
| **公开发布** | — | 只有在 G4、G5 回答完、并有经过测试的兼容列表之后，才能公开发布兼容层或做"兼容"声明 | G4、G5 |

每个阶段都遵守 §1 的原则：不用 AE 插件的工程没有任何代价；数据永不丢失；在合规关卡回答之前不越界。

## 10. 未决问题

| # | 问题 | 何时需要回答 |
|---|---|---|
| Q1 | BAE 报告什么宿主身份（`appl_id`、API 版本）？如实报告可能让插件关闭功能，冒充 AE 有合规风险（L-12、L-17）。 | P3a |
| Q2 | 第一方 Adobe 效果在导入时一律走原生映射，如果某个效果 BAE 没有原生实现，是否允许用户手动指向 AE 安装目录里的第一方二进制？当前答案：不允许（L-30）。 | P3a |
| Q3 | 兼容层插件包的许可与分发渠道（L-50）：与主程序同仓库同许可，还是单独仓库单独许可？ | P3a |
| Q4 | 自定义界面的显示列表与 19 的 `bae.draw` 是同一种格式，还是兼容层内部转换？倾向同一种（R19-05）。 | 19 设计 ABI 0.2 时 |
| Q5 | 真实工程里第三方效果的使用分布：哪些插件、哪一级（§3.15）最常用？需要可选的工程扫描或用户调查。 | P3a |
| Q6 | Windows 上 CUDA 效果占比多大？如果很高，是否要实现 19 规格 §12.5 的 CUDA 互操作 suite？ | P3d |
| Q7 | 只有 Intel 版本的 macOS 插件是否值得用 Rosetta 托管（L-38）？ | P3b |
| Q8 | 进程外是否要加系统沙箱（会不会破坏插件许可，L-32、L-46）？ | P3b |
| Q9 | 插件内存和 AE 计算缓存怎么计入 04 的缓存预算（R04-13、R04-16）？ | P3c |
