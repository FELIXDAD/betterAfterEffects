# vendor/wgpu-hal：为什么有这份拷贝

这里是 crates.io 上的 wgpu-hal 30.0.2（wgpu 30.0.2 用的那个版本），通过根 `Cargo.toml` 的 `[patch.crates-io]` 替换掉注册表里的 wgpu-hal。wgpu、wgpu-core、wgpu-types、naga 等其余 wgpu crate 仍然从 crates.io 来。许可证（MIT 或 Apache-2.0）见同目录的 `LICENSE.MIT` 和 `LICENSE.APACHE`。

## 为什么（#194，最早在 #154 的 CI 取证里发现）

D3D12 后端用 FXC（`d3dcompiler_47.dll`）编译着色器时，得到的是一个 `ID3DBlob`。wgpu-hal 的每个设备都有一个着色器缓存（`src/dx12/device.rs` 的 `Device::load_shader`），机制如下：

- 缓存命中时，在缓存锁内把这个 blob clone 一份返回（COM `AddRef`）。
- 调用线程建完管线后，在锁外释放这份 clone（`Release`）。
- 多个线程在同一个设备上用同一个着色器建管线时，就会同时对同一个 blob 做 `AddRef` 和 `Release`。

问题出在 FXC 的 blob（`D3DX11Core::CBuffer`）不是自由线程对象。在 runner 的 d3dcompiler_47 10.0.26100.33828 上用 cdb 反汇编：

```
D3DX11Core::CBuffer::AddRef:
  mov     eax,dword ptr [rcx+8]
  inc     eax
  mov     dword ptr [rcx+8],eax
  ret
D3DX11Core::CBuffer::Release:
  mov     r8d,dword ptr [rcx+8]
  lea     ebx,[r8-1]
  mov     dword ptr [rcx+8],ebx      ; 没有 lock 前缀
  cmp     r8d,1
  je      → delete this
```

计数不是原子的，并发时会丢失更新，blob 被提前释放或重复释放，表现为堆损坏（`STATUS_HEAP_CORRUPTION` 0xc0000374，`ntdll!RtlpLogHeapFailure` ← `ucrtbase!free_base` ← `CBuffer::Release` ← `wgpu_hal::dx12::Device::create_render_pipeline`）。CI 转储里，崩溃时另外 3 个线程正好都在同一个设备的 `load_shader` 里。

这会影响产品：BAE 在 Windows 上一律用 FXC（`bae_gpu::dx12_compiler`），应用里所有部分共用一个设备，而预览渲染器、渲染队列线程、效果预热、多个 vello 渲染器会在不同线程上编译同样的着色器。和适配器无关，真显卡上一样会发生。DXC 的 blob 是原子计数，不受影响。

## 改了什么

第一个提交是 crates.io 上 30.0.2 的原样拷贝（只去掉了 `.cargo_vcs_info.json` 和 `Cargo.lock`）。第二个提交是补丁，只有两处：

- `src/dx12/shader_compilation.rs` 的 `compile_fxc`：编译成功后，把 blob 的字节拷进 `Vec<u8>`，在编译它的线程上立即释放 blob，返回 `CompiledShader::Precompiled(bytecode)`。缓存里存的和跨线程 clone 的都是 `Vec<u8>`，不再有共享的 COM 对象。`Precompiled` 原本就用于 HLSL 直通着色器，`create_native_shader` 已经支持。
- `src/dx12/mod.rs`：`CompiledShader::Fxc` 这个变体不再被构造，加 `#[allow(dead_code)]`，保持和上游的差异最小。

代价：每个 FXC 着色器编译后多一次字节拷贝（几 KB），缓存命中时 clone 的是 `Vec<u8>` 而不是 `AddRef`。发布版体积不变。

`git log -p -- vendor/wgpu-hal` 能看到原样拷贝和补丁这两个提交。

## 验证

`crates/bae-gpu/tests/concurrent_pipelines.rs`：4 个线程在同一个设备上反复用同一个着色器建计算管线。平时的 CI 每个线程跑 50 次；崩溃复现 workflow（`.github/workflows/win-crash-repro.yml`，分支 `ci/win-crash-repro`）把次数调大，在 windows-latest（WARP + FXC）上对比去掉补丁和打上补丁两种情况，结果记在 #194。

## Windows FXC 磁盘缓存

BAE 在创建 GPU 模块时将每用户缓存目录传给 `set_fxc_cache_directory`。`src/dx12/fxc_cache.rs` 管理缓存文件，`compile_fxc` 在调用系统编译器前读取字节码，成功编译后发布结果。键包含实际加载的 FXC DLL 版本资源、完整 HLSL、源文件名、入口、目标和编译标志。驱动版本不参与计算，驱动自行创建本机管线。

缓存放在 `fxc/v1`。每条记录最多 4 MiB，总容量上限 64 MiB，超限时先清理最早写入的记录。读取时核对长度、DXBC 标识及与本条记录绑定的校验值。缺失、损坏、不可读的记录会重新编译。写入先落在同目录临时文件，再原子替换。只有发布和清理持有跨进程写锁。读取和 D3DCompile 可以并行。

Windows 原生发布包还会在 `bae.exe` 同级的 `shaders/fxc/v1` 下携带合成、矢量绘制、全部效果和运动跟踪的预编译记录（`bae --bake-fxc`，`bake_fxc_into`）。首次使用时，应用先查用户缓存，再按同样的校验规则读取发布包。发布包记录的键不含 FXC 版本：每个 Windows 版本自带的 `d3dcompiler_47.dll` 都不同，含版本的话打包机以外的电脑一条也用不上；而字节码由哪个版本编出来都能用。着色器或编译参数变化时，应用会在本机编译并写入用户缓存。发布包目录始终只读。

## Metal：片元着色器直接读当前像素

正片叠底、叠加这类混合模式要知道下面是什么颜色。苹果显卡把正在画的那一小块画面放在片上内存里，片元着色器可以直接读（MSL 的 `[[color(0)]]`），不用断开绘制、不用拷贝底图。WGSL 没有这个写法，naga 30 也没有扩展。

`src/metal/device.rs` 的 `load_shader` 在 naga 生成 MSL 之后加了一处替换：片元输入 `@location(15) @interpolate(flat)` 从 `[[user(loc15), flat]]` 改成 `[[color(0)]]`。BAE 只有 `bae-render` 的合成着色器用到 15 号位置（`gpu/mod.rs` 的 `in_place`），并且只在苹果显卡上编译；其他着色器不受影响。`bae-render` 的 `exec::backdrop_tests` 逐位对比直接读和拷贝两种做法。

naga 支持 framebuffer fetch 后改用它的写法，删掉这处替换。

## Metal：命令被系统中止不算画完（#1686）

显卡卡死，或者一条命令跑太久，macOS 会中止它，还可能连同一时间排着的其他命令一起中止，不管是哪个程序的。被中止的 `MTLCommandBuffer` 状态是 `Error`，里面的内容没画（或只画了一部分）。上游把 `Completed` 和 `Error` 一样当成“完成”，画面缺一块，谁也不知道。

`src/metal/mod.rs`：

- 每次提交的全部命令缓冲都记在 `Submitted` 里。看到完成时先查一遍状态，有 `Error` 就写日志，`stopped_submissions()` 加一，然后才报告完成。所以谁等到了自己的画面，再比一次这个数，就知道中间有没有被中止的。
- `on_stopped_submission` 登记一个回调，计数之后调用。BAE 用它请求重画。

不报设备丢失：设备是好的，后面的命令照常执行，重画就行。`bae_gpu::stopped_submissions` 是给各处用的入口，测试在 `crates/bae-gpu/tests/stopped_submissions.rs`：一条命令等一个永远不来的 `MTLSharedEvent`，5 秒后系统中止它，不占显卡。

## 升级 wgpu 时

wgpu 升级时，看上游的 `wgpu-hal/src/dx12/device.rs` 的 `load_shader` 和 `shader_compilation.rs` 的 `compile_fxc`：

- 上游修复 blob 的线程安全后可以去除字节拷贝补丁。另行核对上游 #10805 的管线缓存 API 能否覆盖 FXC 冷编译，迁移后比较空缓存、重启、损坏缓存和逐像素结果。两项都由上游覆盖后再删除 vendor 替换。
- 如果还没改，把上面的补丁带到新版本的拷贝上（同样分成原样拷贝和补丁两个提交），并重跑 `concurrent_pipelines` 的压力对比。
- 如果 BAE 改用 DXC（`dxcompiler.dll`），这个补丁就不需要了。

## DX12：显卡落后时不再往后排画面

都在 `src/dx12/mod.rs`。

**上游是什么样。**窗口每画一次，`acquire_texture` 先等交换链空出一张图（`WaitForSingleObject`，最多等调用方给的时间，wgpu-core 给 1 秒）。30.0.2 只看等的时候有没有出错，不看等到没有：等不到也照样拿下一张去画、去提交。Vulkan 和 Metal 在这种情况下返回 `SurfaceError::Timeout`，trait 的说明也是这么写的。

**为什么改。**显卡一直忙的时候，这样每秒多排一张，没有上限：窗口显示的东西越来越旧，内存一直涨，预览渲染也被它挤着等。在没有显卡的 GitHub Windows 机器上看到的：开机预热时一直操作，6 分钟以后窗口显示的是 4 分钟以前的画面，内存每 80 秒多 512 MB。有显卡时，连续忙超过 1 秒的重合成也一样。

**改了什么。**

- 等不到就返回 `SurfaceError::Timeout`。这一张不画，窗口先处理输入，马上再来一次，显卡空了画的就是最新的样子（`bae_gpu::WindowSurface::behind`，等的时间见 `vendor/wgpu-core/BAE-PATCH.md`）。
- `SwapChain::free`：等到了、但没有呈现的图（`discard_texture`），下一次不用再等。系统只在呈现完以后才说“空了一张”，不记下来的话，这个名额就永远少一个，少两个以后窗口再也画不了。上游不看等的结果，所以碰不到。
- `Surface::do_not_wait_once`：显卡已经没有活、系统还是一秒没说哪张图空着（没见过，防万一），下一次照上游的做法不等就画，不让窗口停住。

验证：`crates/bae-gpu/tests/surface_callbacks.rs` 的 `a_window_leaves_out_what_a_busy_gpu_cannot_show` 和 `a_frame_given_back_is_there_for_the_next_picture`（只在 Windows 上跑）。

## DX12：显存最多用到系统给的 95%

BAE 建设备时开了 `memory_budget_thresholds.for_resource_creation = 95`（`crates/bae-gpu/src/context.rs`）：再要就超过系统给这个程序的 95% 时，建贴图和缓冲直接报“显存不够”，不再真的去要。以前没有这道线：一个 32 位、开了色彩管理的工程，一帧里要了 26 GB，24 GB 的显卡驱动卡死，Windows 蓝屏。

上游每建一个资源都问一次系统还剩多少，一帧几百个资源，问的时间和画几笔差不多。改了什么：

- `src/dx12/suballocation.rs` 的 `Gate`：记住上一次问到的数，加上之后要的。10 毫秒内、而且用了不到一半时，不再问。快满的时候每次都问。
- 系统给的数是 0（软件显卡不报）时不拦，否则在那上面什么都建不出来。

报“显存不够”以后怎么办，在 `crates/bae-render/src/renderer.rs` 的 `render`：把留着备用的全还掉，每次少画一半，最多试四次；还不行就停下来，说清是谁占着显存。

16 MB 以下的缓冲不过这道线（`SMALL_BUFFER`）。`create_buffer_init` 这种建好就要写的缓冲，被拒时 wgpu 不是报错，是直接结束程序；而且判断时要加上一整块 128 MB，几百字节的参数也会被拒。假装 2 GB 的卡播放一个大工程，因此两次都崩了。贴图照旧拦着，真正占地方的是它们。

## DX12：显卡快满时，显存一小块一小块地要

上游一次向系统要 128 到 256 MB 的一大块，再从里面切给各张贴图。一大块里只要还有一张在用，整块都不还：4K60 的导出实际用 1.5 GB，占着 2.9 GB。别的程序占满显卡时，Windows 会把这种大块整个挪到电脑内存里，BAE 之后新要的贴图又落进这些块里，一帧从 0.06 秒变成 10 秒。

改在 `src/dx12/suballocation.rs`：`Allocator` 多了一个每块 32 MB 的分配器（更大的贴图单独一块），`small_memory_blocks(true)` 以后新要的都从它那里来，用完马上还。每块记着自己是谁的，来回切换也还得对。平时仍用大块，因为小块每次重新要更慢。什么时候切换见 `crates/bae-media/src/memory.rs` 的 `small_blocks`。
