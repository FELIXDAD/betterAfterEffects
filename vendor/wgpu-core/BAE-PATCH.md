# vendor/wgpu-core：为什么有这份拷贝

这里是 crates.io 上的 wgpu-core 30.0.2（wgpu 30.0.2 用的那个版本），通过根 `Cargo.toml` 的 `[patch.crates-io]` 替换掉注册表里的 wgpu-core。许可证（MIT 或 Apache-2.0）见同目录的 `LICENSE.MIT` 和 `LICENSE.APACHE`。

## 为什么

`src/device/resource.rs` 的 `Device::configure_surface`（窗口打开、改大小、换呈现方式时调用）先等显卡空闲，同时把所有已经完成的回调（`on_submitted_work_done`、`map_async`）收到手里，等锁都放开后再执行。如果这时另一个线程又提交了工作，它返回 `GpuWaitTimeout`；这条路直接离开，收来的回调一个都没执行就丢掉了。

BAE 里所有线程共用一个设备，后台预览、预热、导出随时在提交，窗口又随时会重新配置，所以会碰到。`bae_gpu::WindowSurface` 会重试配置，第二次通常成功，日志里看不到任何错误，但等着那些回调的线程永远等下去：

- 后台预览的提交线程（`bae-render` 的 `exec/submitter.rs`）不再往前走，预览停在旧画面，继续编辑也不恢复，要重开窗口。三个窗口开同一个 300 层工程、一边开一边有人改位置，114 个窗口里有 5 个出现。
- 导出、缓存、跟踪的读回，以及 `GpuContext::wait_idle`，也可能一直等。

## 改了什么

第一个提交是 crates.io 上 30.0.2 的原样拷贝（只去掉了 `Cargo.lock`）。第二个提交是补丁，只有这一个函数：`user_callbacks` 移到块外面声明，出错离开时同样执行 `user_callbacks.fire()`。成功的路径没有变。

`git log -p -- vendor/wgpu-core` 能看到原样拷贝和补丁这两个提交。

## 验证

`crates/bae-gpu/tests/surface_callbacks.rs`：两个线程不停提交并登记回调，同时反复配置画面，最后每个回调都要执行过。

## 升级 wgpu 时

看上游 `wgpu-core/src/device/resource.rs` 的 `configure_surface`：出错返回之前如果已经会执行 `user_callbacks`，就删掉这份拷贝；否则把补丁带到新版本的拷贝上。`surface_callbacks` 测试留着。
