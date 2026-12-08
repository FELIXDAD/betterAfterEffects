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
  - 测试：用 `after-effects` 仓库的 `simplest` 示例跑通（进程内、经辅助进程各一遍，8 位和 16 位都测了），用 `BAE_AEX_TEST_PLUGIN` 指定插件。
- [ ] 下一批：扫描插件目录（两个平台的 MediaCore 和 AE Plug-ins 目录，加首选项里的文件夹）；按 PiPL 的分类把效果放进「效果」菜单和「效果和预设」面板；参数接进效果控件（关键帧、表达式）；效果节点经辅助进程渲染（GPU 读回再上传）；插件崩溃时像 AE 一样提示并停用这个效果。
- [ ] 之后：SmartFX 与 32 位；自定义界面（PF_Cmd_EVENT）；.aep 导入时还原为插件效果；按 5090 统计的用量逐个测真实插件（Mocha、BSKLQRLHT、Deep Glow、Unmult、rg shadow）。

## 请求（其他工作流在这里留言）
