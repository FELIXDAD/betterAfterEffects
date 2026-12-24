# 给开发 Agent 的规则

开始工作前必须读：

1. `docs/VISION.md`：要做什么、为什么
2. `docs/ARCHITECTURE.md`：技术选型和全体共同遵守的约定
3. `docs/WORKSTREAMS.md`：工作流划分、依赖、领取和合并流程
4. 领导派给你的任务说明；它涉及哪个工作流，就读对应的 `docs/workstreams/NN-*.md`（按要改的目录找）

## 基本规则

- 只修改任务书里"负责目录"中的文件。确实需要改别人的目录（包括根 `Cargo.toml`、`apps/bae`）时，改动尽量小，并在 PR 里说明原因。
- 所有对工程数据的修改都通过 `bae-model` 的 Command。不要在界面或其他 crate 里直接改数据。
- 命令只能定义在不依赖界面和 GPU 的 crate 里。界面 crate 只调用命令。
- `bae-model`、`bae-anim`、`bae-sync` 和各领域命令 crate 不能依赖 GPU、窗口或平台 API。
- 新增依赖前先看有没有已经在用的同类库；PR 里写明 release 体积增加了多少（`cargo xtask size` 的结果）。单个 PR 让可执行文件增加超过 0.3 MiB 时，还要写明理由和已经做过的去浪费措施（见 `docs/ARCHITECTURE.md` 第 11 节）。不允许打包 Chromium/CEF、Node.js、Qt、静态链接的 FFmpeg、OpenColorIO、OpenUSD 这类大型运行时。唯一例外是 AE 的 CEP 扩展面板：用操作系统自带的 WebView（macOS WKWebView、Windows WebView2），不打包，只在打开 CEP 面板时加载（见 `docs/ARCHITECTURE.md` 第 11 节）。
- 代码、标识符、代码注释用英文。面向用户的文档用中文；界面文字走 i18n，中英文都要有。
- 不复制 Adobe 的图标、图片、示例工程、SDK 代码或头文件（无论来自 AE、Ai、Pr 安装包、Adobe 网站还是其他地方），不用 Adobe 的应用图标、启动画面和标志。唯一例外：Adobe 以 Apache-2.0 开源发布的 Spectrum 1 图标（`@adobe/spectrum-css-workflow-icons` 1.5.4、`@adobe/react-spectrum-ui` 1.2.1），只用 `tools/icons/fetch_spectrum.py` 获取，许可证文件见 `assets/icons/spectrum/`。许可证全文、版权声明和 NOTICE 随仓库提交，也随安装包发布。可以参考公开文档、脚本 API 文档和界面布局。
- 不提交大于 1MB 的二进制文件。测试素材尽量用脚本生成。

## 分支与提交

- 你的分支见任务书。分支从 `dev` 拉出，PR 也回到 `dev`。
- 提交信息格式：`<领域>: <做了什么>`，例如 `render: add track matte pass`。
- 经常 `git fetch origin && git rebase origin/dev`。
- 不要 force push 到 `dev` 或 `main`。
- 仓库是公开的：本机路径里的用户名、电脑名、私人邮箱、编译产物都不许提交。每个 clone 装一次推送前的检查，它会拦下来：
  `cp tools/git/pre-push tools/git/prepush-check.sh "$(git rev-parse --git-common-dir)/hooks/"`。提交时写出文件名，不用 `git add -A`。

## 构建与测试

- 需要 Rust 工具链（用 rustup 安装，版本见 `rust-toolchain.toml`）。
- Cargo 工作区由 01 `core/foundation` 建立。在它合并之前，其他分支可以先创建自己的 crate；工作区会通过 `crates/*` 通配自动包含进来。
- 提交前运行：`cargo fmt`、改到的 crate 的 `cargo clippy -p <crate> --all-targets -- -D warnings`，和改到的功能对应的测试（`cargo test -p <crate> --test <文件>` 或 `cargo test -p <crate> <名字>`）。
- 测试的规矩（所有 agent 都要照做，派子任务时也写进任务说明）：
  - 同一个测试、同一个测量最多做三遍。三遍还说不清，就写明说不清，不再加跑。
  - 平时只单独测改到的功能，不跑全量测试（整个工作区、Windows 全量、整套场景普查都算）。
  - 全量测试只在阶段节点跑一次，比如发布的候选版，由领导安排。
  - AE 的结果永远一样：图、数值、时间量一次就存下来，以后只重跑 BAE 来比。
- 涉及渲染效果的改动，PR 里附上改动前后的截图或基准数据。
- 多个工作树不要共用同一个编译目录。cargo 给工作区 crate 的编译单元命名时不含工作树路径，又按文件时间判断要不要重编：一个工作树的源文件比另一个工作树的编译产物旧时，cargo 直接复用那份产物，测试跑的不是自己的代码（cargo 1.100.1 上复现过）。
  每个工作树用自己的 `target/`，或者在仓库外的 cargo 配置里设 `build.build-dir = "{workspace-root}/target"`；这样 `CARGO_TARGET_DIR` 可以共用，它只放最终产物。

## 同步进度

- 任务由领导通过 Orca 派发（`orca orchestration`）。worker 只在派给它的工作树和分支里做；要领导决定的事用 `orca orchestration ask` 问，做完发一次 `worker_done`。
- 进度看置顶 issue「BAE 进度看板」（自动生成）；领导每一轮更新看板正文最上面的“进度总览”。PR 审完由领导打 `merge-ready`，合并脚本执行（见 `docs/WORKSTREAMS.md`“协同流程”）。
- 在 Orca 工作区卡片上更新状态和备注（看板会显示）：
  `orca worktree set --worktree active --workspace-status in-progress --comment "当前进度" --json`
- 在任务书末尾的"进度"一节记录已完成、受阻和对其他工作流的请求。
