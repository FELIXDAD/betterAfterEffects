# CI 分档

负责：01 `core/foundation`。CI 分快、全两档。PR 更新时运行快检查。dev、main 和版本标签触发完整检查。合并脚本（`tools/merge-train`）按下面的检查名判断能不能合并。

## 检查名和触发条件

| 检查名（GitHub check run 的 `name`） | 工作流 | 什么时候跑 |
|---|---|---|
| `fast / Windows x64`（macOS 只在 full 里跑） | `.github/workflows/ci-fast.yml` | PR 的 opened、synchronize（推送、update-branch）、reopened、ready_for_review（草稿转正）。草稿不跑，加标签不触发 |
| `full / macOS arm64`、`full / Windows x64` | `.github/workflows/ci.yml` | 推送到 dev、main 或 `v*` 标签，或手动运行完整检查 |
| `package / macOS arm64`、`package / Windows x64` | `.github/workflows/ci.yml` | 手动运行并选择 `packages_only`，或推送 `v*` 标签（标签打在全量通过的提交上，不再跑一遍测试）。生成 DMG 与 Windows ZIP |
| `window / paste_keys`、`window / press_keys`、`window / use_mouse` | `.github/workflows/ci.yml` | 出安装包的那两种运行，安装包编好以后。拿包里的 `bae.exe` 开真窗口，真的按键、真的用鼠标（`tools/windows/README.md`）：粘贴，最常用的 25 个快捷键，最常用的 23 件鼠标操作。三台机器同时跑，约 10 分钟 |
| `window-full / us`、`window-full / pinyin` | `.github/workflows/window-full.yml` | 只有手动运行，大版本前跑一次。填出安装包那次运行的编号，按全部快捷键：美式键盘在时间轴和合成面板各一遍，微软拼音开着一遍，约 40 分钟 |

- 快检查每次都会出结论：没有改到任何 crate 的 PR（纯文档等）也会跑这个 job，只是跳过编译，结论是 success，不会是 skipped。
- 合并脚本以 PR 当前 head 的最新快检查为准，只有 success 才进入合并队列。新推送或 update-branch 会触发新的快检查，取代上一次运行。
- 合入 dev 后，合并脚本检查完整 CI。dev/main 的完整检查写入构建缓存。
- PR 有合并冲突时 GitHub 不触发 pull_request 运行，head 上就没有检查。

## 快检查（目标约 5 分钟）

只在 Windows 上跑：
1. `changes` job（ubuntu）用 `tools/ci/affected.py` 算出要测哪些 crate，结果是三种之一：
   - `none`：没有改到任何 crate，比如只改了 `docs/` 里没人读的文件、根目录的 `.md`、`tools/ae` 这类脚本。快检查跳过编译。
   - `crates`：只测改到的 crate，以及（用 `cargo metadata` 算出的）所有直接或间接依赖它们的 crate，正常、dev、build 依赖都算。
   - `full`：改了根 `Cargo.toml`、`Cargo.lock`、`rust-toolchain.toml` 等根目录的配置，或者 `.github/`、`.cargo/`、`xtask/`、`vendor/`，或者 `crates/`、`apps/`、`services/` 下不属于现有成员的路径（新增、删除、改名 crate），就测整个工作区。
2. 整个工作区的 `clippy --all-targets`、第 1 步算出的测试。测试不跑验收套件（`crates/bae-shell/src/acceptance`，测试名以 `acceptance::` 开头，在 macOS runner 上约 3 分钟），验收套件在全量里跑。Windows 上测试不开 D3D12 调试层（全量里另有一遍开调试层的）。

**测试里有 `bae-effects` 时拆成三份同时跑。** 一台机器跑完整个工作区要 69 分钟，只测受影响的 21 个 crate 也要 59 分钟（2026-12-23），时限是 60 分钟；其中 `bae-effects` 的测试占 34 分钟。三份是：效果测试里最慢的几个程序、其余的效果测试、别的要测的 crate 加整个工作区的 `clippy`。名单在 `tools/ci/affected.py` 的 `SLOW_EFFECT_TESTS`，不在名单里的归第二份，不会漏。三份的检查名后面带 “effects 1 of 2” 这类字样，都通过后由 `whole` 报出合并脚本等的 `fast / Windows x64`；有一份被取消（GitHub 没有机器）时 `whole` 不跑，合并脚本过 10 分钟会让检查重新开始。不测 `bae-effects` 的 PR 还是一份。

**代码读的文档不算纯文档。** crate 源码里的字符串字面量提到的仓库路径（`include_str!("../../../../docs/reference/ae/menus.json")`、`concat!(env!("CARGO_MANIFEST_DIR"), "/../../docs/ui/ae-commands.md")`）改了，就当作那个 crate 改了。例如改 `docs/agent-guide/mcp-instructions/` 会测 `bae-agent` 和它的下游，改 `tools/size-budget/budget.toml` 会测 `xtask`。只认字符串里带 `/` 的路径，单独的 `"tools"`、`"docs"` 这种词不算。

缓存：两档都用 `Swatinem/rust-cache`（固定版本），按平台共用一份缓存。只有 dev/main 上的全量会保存，PR 只恢复。

单独测一部分 crate 时，cargo 按这几个 crate 重新做特性合并，和整个工作区一起编译时的特性可能不同，一部分依赖会重新编译。这是用 `-p` 只测改到的 crate 的代价；快检查的耗时见引入分档的 PR。

## 全量

`ci.yml` 里原来的全部检查：fmt、clippy、工作区测试、Windows 上开 D3D12 调试层再跑一遍（WARP，单独一台机器同时跑）、几个界面 crate 逐个单独测、只有一个 wgpu、只有一套字体栈、release 体积预算（`cargo xtask size`）、无窗口冒烟、打包、macOS 签名检查、上传安装包和体积报告。

macOS 上测试步骤失败时，另把测试开始后系统写下的崩溃报告（`~/Library/Logs/DiagnosticReports/*.ips`，含被信号杀掉的测试进程每个线程的栈）上传为产物 `crash-reports-<target>-attempt-<n>`。这两步不改变任何步骤的成败。

## 先在 Linux 上过 clippy

Windows 和 macOS 的机器少，排队久。改完先在 `ubuntu-latest` 上跑一遍，过了再占它们：

```
sudo apt-get update && sudo apt-get install -y libasound2-dev libudev-dev libxkbcommon-dev libwayland-dev libgtk-3-dev libxdo-dev libfontconfig1-dev
cargo clippy --workspace --exclude bae --exclude bae-shell --exclude bae-aex-runner --all-targets --locked -- -D warnings
```

`bae`、`bae-shell`（用到 `wry`、`rfd`）和 `bae-aex-runner` 只能在 Windows 和 macOS 上编译，上面这句查不到它们，也查不到 `#[cfg(windows)]`、`#[cfg(target_os = "macos")]` 里的代码；用下面的办法查。只在这两个系统上用到的函数要加条件编译，不然 Linux 上会报没用到。

### 只给 Windows、macOS 的代码，也能在 Linux 上查

clippy 只查不链接，所以换个目标就行，不需要苹果的开发包，也不需要 Windows 的。有些依赖的编译脚本要编 C 或 Objective-C，让它们用 `tools/ci/no_cc.sh`：它什么都不编，只生成空的输出文件。

```
rustup target add aarch64-apple-darwin x86_64-pc-windows-msvc
for t in aarch64_apple_darwin x86_64_pc_windows_msvc; do for v in CC CXX AR RANLIB; do export "${v}_$t=$PWD/tools/ci/no_cc.sh"; done; done
mkdir -p /tmp/no-sdk; export SDKROOT=/tmp/no-sdk MACOSX_DEPLOYMENT_TARGET=11.0
cargo clippy --keep-going --locked --target aarch64-apple-darwin -p bae-shell --all-targets --no-deps -- -D warnings
cargo clippy --keep-going --locked --target x86_64-pc-windows-msvc -p bae-shell --all-targets --no-deps -- -D warnings
```

- 能查出：类型、调用、借用、条件编译和 clippy 的全部规则，测试代码也在内。
- 查不出：链接错误、系统里有没有那个函数、运行起来对不对。测试跑不了，画面和鼠标要在真机上看。
- 改了好几个 crate 时把它们都写上（`-p`）。去掉 `-D warnings` 先跑一遍，能一次列出所有问题：带着它时，前一个 crate 有一句警告就停，后面的都查不到。

## 改 CI 的规矩

改 `.github/` 要在 PR 里写明原因（AGENTS.md）。改检查名或触发条件时，同时改本文和 `tools/merge-train` 的配置。
