# vendor/wgpu-core：为什么有这份拷贝

这里是 crates.io 上的 wgpu-core 30.0.2（wgpu 30.0.2 用的那个版本），通过根 `Cargo.toml` 的 `[patch.crates-io]` 替换掉注册表里的 wgpu-core。许可证（MIT 或 Apache-2.0）见同目录的 `LICENSE.MIT` 和 `LICENSE.APACHE`。

## 为什么

`src/device/resource.rs` 的 `Device::configure_surface`（窗口打开、改大小、换呈现方式时调用）先等显卡空闲，同时把所有已经完成的回调（`on_submitted_work_done`、`map_async`）收到手里，等锁都放开后再执行。如果这时另一个线程又提交了工作，它返回 `GpuWaitTimeout`；这条路直接离开，收来的回调一个都没执行就丢掉了。

BAE 里所有线程共用一个设备，后台预览、预热、导出随时在提交，窗口又随时会重新配置，所以会碰到，等着那些回调的线程永远等下去：

- 后台预览的提交线程（`bae-render` 的 `exec/submitter.rs`）不再往前走，预览停在旧画面，继续编辑也不恢复，要重开窗口。三个窗口开同一个 300 层工程、一边开一边有人改位置，114 个窗口里有 5 个出现。
- 导出、缓存、跟踪的读回，以及 `GpuContext::wait_idle`，也可能一直等。

第二处：`src/device/queue.rs` 的 `Queue::submit`。新建的缓冲区和贴图里没写过的部分，由第一次用到它的提交清零。提交先定好清哪些、排好资源状态，最后才去拿待写入的数据（`write_buffer`、`write_texture`），中间没有锁。另一个线程正好在这个空档里写，写的内容会排在清零前面执行，然后被清掉。BAE 渲一帧时一边录后面的图层、一边由别的线程提交前面的，新进程（或导出）的第一帧几百次里有一次少几个图层。

第三处：`src/device/resource.rs` 的 `Device::poll` 等显卡（`PollType::Wait`）时，一直占着 `snatchable_lock` 的读锁。窗口刷新（`present`）和删贴图、缓冲区（`destroy`）要这把锁的写锁，只能等到显卡做完；写锁一排队，后面所有线程要读锁的调用（录命令、提交、映射）也跟着排队。BAE 里等显卡的有 AE 插件的读回、Windows 上的解码和编码、分段画的大画面：它们等一帧，界面就停一帧。

第四处：还是 `configure_surface`。它要等设备上所有的活做完，而且等完时只要别的线程又提交过，就算配置失败，这个窗口在下次配置成功以前没有画面可画。播放时后台一直在提交，边播放边改窗口大小就会接连失败很多次，界面停住半秒以上（拖窗口 30 秒停 8 次，最长 688 毫秒）。

## 改了什么

第一个提交是 crates.io 上 30.0.2 的原样拷贝（只去掉了 `Cargo.lock`），后面的提交是补丁：

- `configure_surface`：`user_callbacks` 移到块外面声明，出错离开时同样执行 `user_callbacks.fire()`。成功的路径没有变。
- `Queue::submit`：`pending_writes` 的锁提前到处理命令缓冲区之前拿。空档里来的写入等这次提交交出去，排进下一次。

- `Device::maintain`（`poll` 和 `configure_surface` 用）：先等显卡，等完再拿读锁。等的时候只用到设备和栅栏，这两样和设备同生死；等完以后处理已完成的提交、映射，照旧在锁里。显卡还在用的贴图不靠这把锁保住：`Texture::destroy` 把它挂在最后用到它的那次提交上（`LifetimeTracker::schedule_resource_destruction`），栅栏走过那次提交以后 `triage_submissions` 才释放；提交交给显卡和登记到 `LifetimeTracker` 之间一直占着读锁，删贴图插不进来。

- `configure_surface`：Metal 上不等显卡。`CAMetalLayer` 的大小、格式这些属性只管下一张画面，正在画、正在显示的画面由 Metal 自己留着。其他平台照旧等，但只等到调用时已经提交的活：这个窗口以前的画面只可能被这些活用到；等的时候别的线程又提交的，不再算失败。

- `src/present.rs` 的 `FRAME_TIMEOUT_MS`：Windows 上从 1000 改成 50 毫秒，其他平台不变。这是窗口画之前最多等显卡多久，等的时候界面线程什么都做不了。Windows 上等不到就先去处理输入再来（`vendor/wgpu-hal/BAE-PATCH.md` 的“DX12：显卡落后时不再往后排画面”）。50 毫秒比 24 Hz 的屏幕刷新一次还长一点，显卡跟得上时不会白等。

`git log -p -- vendor/wgpu-core` 能看到原样拷贝和每个补丁。

## 验证

- `crates/bae-gpu/tests/surface_callbacks.rs`：两个线程不停提交并登记回调，同时反复配置画面，最后每个回调都要执行过（Mac 上配置画面已经不收回调，这一条只在 Windows 上还管用）。另一个测试在两个线程不停提交时改 60 次大小，每次都要配置成功、拿到新大小的画面并画上去；不改时在 M4 上 60 次有 55 次失败。
- `crates/bae-gpu/tests/late_writes.rs`：一个线程第一次提交新缓冲区，同时另一个线程写后面的部分，写的都要在。没有补丁时 300 轮里有 286 轮丢。
- `crates/bae-gpu/tests/waits.rs`：显卡读一张贴图约 0.25 秒，一个线程等它，另一个线程这时删掉这张贴图，马上新建几张同样大小、内容不同的。删的那个线程不用跟着等；显卡读完以前 wgpu 一直留着这张贴图，读完就放；读到的一直是原来的内容。跑 30 轮。只比内容看不出提前释放（显卡按顺序做，新贴图要等旧活做完才写），所以直接看它还在不在：把上面第三处说的“挂到提交上”改成立刻释放，测试第一轮就失败。

## 升级 wgpu 时

看上游 `wgpu-core/src/device/resource.rs` 的 `configure_surface` 出错返回之前是不是已经会执行 `user_callbacks`，`device/queue.rs` 的 `submit` 是不是在处理命令缓冲区之前就锁住 `pending_writes`，`Device::poll` 是不是等完显卡才拿 `snatchable_lock`（2026-12-23 的 trunk 还没有），改窗口大小（trunk 已挪到 `instance.rs` 的 `Surface::configure`）时 Metal 是不是不再等显卡（2026-12-23 的 trunk：别的线程提交已经不算失败，但仍然等整个设备）。四处都改好了就删掉这份拷贝；否则把没改的补丁带到新版本的拷贝上。三个测试都留着。
