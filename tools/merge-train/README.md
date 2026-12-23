# 合并脚本与进度看板（merge-train）

两个跑在协调人的 Mac 上的 launchd 任务，不依赖任何 AI 会话。2026-12-19 起跑在新的协调用 Mac 上，之前跑在 MacMiniM4 上（已卸载）。**两台机器上的合并脚本不能同时运行**，换机办法见下面“换机”。

- **合并脚本** `com.bae.merge-train`：常驻，每分钟看一次。领导审完 PR 后打 `merge-ready` 标签，脚本按打标签的先后一个一个合进 `dev`。合什么由领导决定，脚本只负责执行。
- **进度看板** `com.bae.progress-board`：每 10 分钟改写置顶 issue「BAE 进度看板」的正文。

只用系统自带的 `/usr/bin/python3`（3.9）和 bash，另外需要已经登录的 `gh`、`orca`，以及 `cargo`（只在重新生成 Cargo.lock 时用）。这几个程序在哪个目录由 `install.sh` 按本机实际情况查出来写进 launchd 任务的 `PATH`，见“安装”。

## 文件

| 文件 | 作用 |
|---|---|
| `merge_train.py` | 主程序：`run`（合并）、`board`（看板）、`setup`（建标签）、`pause`、`resume`、`status` |
| `config.toml` | 仓库、必需检查名、标签名、路径、超时 |
| `leaders.toml` | 领导地址和“哪个 PR 归哪位领导”的规则 |
| `launchd/*.plist` | launchd 模板，`install.sh` 填好路径后装到 `~/Library/LaunchAgents` |
| `install.sh` / `uninstall.sh` | 安装 / 卸载 |
| `test_merge_train.py` | 离线测试（GitHub、orca 用 mock，git 用临时仓库） |

## 合并规则

队列：所有打了 `merge-ready`、还开着的 PR，按最后一次打这个标签的时间排序（GitHub timeline 的 labeled 事件）。脚本一次只处理排在最前面的那个（队首），它合并或出队以后才轮到下一个；唯一的例外见下面的“插队”。

对队首的 PR：

1. Draft、目标分支不是 `dev`：出队并通知。
2. GitHub 显示 `CONFLICTING`：在独立的工作树 `~/Library/Caches/bae-merge-train/work` 里把 `dev` 合进 PR head。
   - 只有 `Cargo.lock` 冲突：取 `dev` 的 `Cargo.lock`，运行 `cargo metadata` 让 cargo 重新生成（不手改），提交推送到 PR 分支，然后等 CI。
   - 冲突的文件全是工作流的进度文档 `docs/workstreams/*.md`（可以同时有 `Cargo.lock`，照上一条处理）：两边各往进度一节加了一段的，两边都留。
     - 判断：每个这样的文件，拿合并基点和两边逐行比，两边都只有新增的行、没有删掉或改动的行，才自动合。两边都新建了这个文件时，基点按空文件算。
     - 合并方法：`git merge-file --union`，同一处两边都加了的，`dev` 的在前、PR 的在后。合出来的文件里有冲突标记就不算。
     - 任何一边删了或改了行（包括一边改了一行、另一边紧挨着加了一行），或者一边删了这个文件，都算真正的冲突，照下一条出队。
     - 提交说明写明自动合了哪些文件（`merge-train: merge dev into <分支>, keep both sides' additions to <文件>`），然后推送、等 CI。
     - 以前这类冲突每次都退回，一天里退回了 5 次（#1081、#1086、#1108、#1129、#1132），每次多一轮 rebase 和 CI。
   - 还有别的文件冲突：出队，通知负责 agent 和领导。
3. 必需检查（`config.toml` 的 `[checks]`）：现在 `pr_full = false`，PR 上只看快检查 `fast / Windows x64`；全量不在 PR 上跑，合进 dev 以后由下面的“兜底”检查。按名字取当前 head 上最新的一条 check run，只有 `success` 算通过。
   - 有失败（`failure`、`timed_out` 等），或者别的检查失败：出队，在 PR 上评论失败的检查和链接，通知负责 agent 和领导。
   - `cancelled` 不算失败：它通常是 concurrency 取消了旧的运行，或者被 GitHub 那边取消，不是测试没过。脚本先等 `cancel_grace_minutes`（2 分钟），看同一个 head 上会不会有新的运行接上；没有的话就重跑那个 job（`POST /actions/jobs/<id>/rerun`；同一次运行的其他 job 还在跑时 GitHub 不让重跑，下一轮再试）。同一个检查在同一个 head 上被取消 `max_cancellations`（2）次，才出队并通知。head 变了，计数清零。
     - GitHub 因为没有空闲的 runner 取消的 job（注解里写着 `The job was not acquired by Runner …`；macOS arm64 runner 紧张时，排队 15 分钟左右就会这样）不计入次数，一直重跑，直到 `ci_timeout_minutes` 超时。
   - 缺失、还在跑、`skipped`：等。快检查每次推送都会出结论（纯文档的 PR 也是 success），缺失一般是 CI 还没跑到。`skipped` 只在 `pr_full = true`、打标签前全量被跳过时出现，重跑也还是 `skipped`（重跑沿用原来的事件，那时还没有标签），所以它由下面“主动触发 CI”那条处理。超过 `ci_timeout_minutes`（150 分钟）还没结果，按失败处理。
   - 只有缺失或 `skipped`、没有任何检查在排队或在跑，持续 `missing_nudge_minutes`（10 分钟）：说明 CI 不会自己来了，比如 head 是 CI 改名之前推的。这时脚本主动触发一次：PR 落后 dev 就 `gh pr update-branch`；已经包含最新 dev 就往 PR 分支推一个空提交（`merge-train: retrigger CI …`）。同一个 head 只触发一次。
4. PR 和 `dev` 在“PR head 与 dev 的 merge-base”之后的改动有关联时，运行 `gh pr update-branch`，等新 head 的必需检查（现在就是快检查）。有关联指下面任一种：
   - **改了同样的文件**（PR 一侧不算 `Cargo.lock`；dev 一侧不算 `Cargo.lock` 和 `docs/`）。两边都没改文件时重叠为空，不会误判。
   - **改到的 crate 有依赖关系**：同一个 crate，或者一个是另一个的上游 / 下游（间接依赖也算）。比如 #303 改了 `bae-render` 的 `LayerDependency`，#299 在 `bae-effects` 里直接构造这个结构体。两边没有共同的文件，各自都绿，但合在一起 dev 就编译不过了。
     - 文件属于哪个 crate、crate 之间的依赖，复用 CI 快检查的 `tools/ci/affected.py`：依赖用 dev 检出上的 `cargo metadata --no-deps` 算，每个 dev 提交算一次（约 0.2 秒）。
     - `.github/`、`Cargo.lock`、不属于任何 crate 的文档和 `tools/` 不算；但被 crate 源码用字符串引用的文件（比如 `include_str!` 读的 `docs/ui/…`）算作那个 crate 的改动。
     - 根目录的 `Cargo.toml`、工具链文件、`vendor/`、`xtask/` 算作影响所有 crate。
     - 依赖关系算不出来时（比如找不到 cargo），当作有关联，宁可多 update-branch 一次。update-branch 以后 dev 一侧没有新改动，就不会再判，不会循环。
5. `mergeable` 是 `UNKNOWN`（GitHub 刚合完别的 PR 时常见）：等一会儿再查，超过 20 分钟才算失败。
6. 都满足：`gh pr merge --match-head-commit <head>` 直接合并。代码 PR 用 merge commit；参考数据 PR（标签 `reference-data` 或分支前缀 `ref/`）用 squash。合完给对应领导发一行：PR 号、标题、dev 新提交号。

兜底：每一轮都看 `dev` 最新提交的全量检查。如果是红的，就暂停整个队列，通知 `leaders.toml` 里 `pause_notify` 列出的领导。同一个红提交只暂停一次。等修复合进 dev、dev 最新提交的全量检查全部变绿，脚本就**自动恢复**，并给这几位领导各发一行。只有脚本因为 dev 红了自己加的暂停才会自动恢复；人为的暂停（`pause` 命令）不会。

dev 上的全量 job 被取消时（dev 的运行不会被 concurrency 取消，通常是没分到 runner），dev 就没有任何 CI 结果，红了也发现不了。所以脚本会重跑那个 job，再被取消就再重跑，直到有真正的结果（同样先等 2 分钟；同一次运行里还有 job 在跑时下一轮再试）。

出队就是脚本去掉 `merge-ready` 标签。修好以后，由领导重新打标签。

**插队**：队首已经等了 `skip_ahead_after_minutes`（30 分钟）还没合（在等 CI、等 mergeable 或等 update-branch 之后的 CI），脚本就按打标签的顺序往后看，把第一个此刻已经可以合并（满足上面第 6 条：检查全绿、无重叠、MERGEABLE）、**并且和队首没有关联**（既没有改同样的文件，也没有有依赖关系的 crate，规则同第 4 条）的 PR 先合掉。和队首有关联的 PR 不插队，照样排在队首后面：它先合进去的话，队首又得 update-branch、重跑一遍全量，可能一直合不进去（#271 就出现过）。队首保持原位。对后面的 PR，脚本只做“合并”这一个动作，不会去 update-branch、修冲突或让它出队，这些都等它排到队首再做。

## 通知谁

- **负责 agent**：在 `orca worktree ps --json` 里按 PR 分支找对应的工作树，本机和 `config.toml` 里 `orca_environments` 列出的配对机器（`5090D2`、`MacMiniM4`，名字以协调人 Mac 上 `orca host list` 显示的为准）都找；取最近活动的那个 agent。远端的 agent 发消息时自动加 `--on <机器名>`。
  - 每台机器给仓库起的名字不一样（协调人 Mac 上叫 `betterAfterEffects`，两台配对机器上叫 `betterAfterEffect`），所以 `orca_repo` 写成列表，哪个名字都算。
  - 每次调用 orca 最多等 `orca_timeout_seconds`（60 秒）。配对机器关机或连不上时，这台机器上的工作树就跳过，日志里记一行，脚本照常跑。
- **领导**：按 `leaders.toml` 的 `rules` 从上往下匹配，第一条匹配的生效，都不匹配就用 `default`。可以按机器（`host`）、分支前缀、工作树名前缀、标签来匹配。
- 脚本发消息用 `orca orchestration send --from merge-train`。不在 agent 终端里运行时必须带 `--from`，否则 orca 报 `no_active_sender_terminal`；`merge-train` 只是发件人标签。

## 安装（由协调人做）

```bash
tools/merge-train/install.sh --print-path # 先看 launchd 任务会拿到的 PATH，以及 gh、orca、cargo、git 各自找到哪个
tools/merge-train/install.sh --dry-run    # 先干跑
tools/merge-train/install.sh              # 看过干跑日志以后，改成真跑
launchctl kickstart -k gui/$(id -u)/com.bae.merge-train      # 当场跑一轮（看板换成 com.bae.progress-board）
```

`install.sh` 要在能找到 `gh`、`orca`、`git`（还有 `cargo`）的终端里运行。launchd 启动任务时 `PATH` 几乎是空的，而各台机器的程序放的位置不一样（Homebrew 可能在 `/opt/homebrew`、`/usr/local` 或用户目录下的 `~/homebrew`，orca 在 `/Applications/Orca.app/Contents/Resources/bin`），所以 `install.sh` 先取当前终端里这几个程序所在的目录，再接上常用的默认目录，写进 plist 的 `PATH`。`gh`、`orca`、`git` 有一个找不到就停下来报错；找不到 `cargo` 只警告。

脚本自己做的提交（催 CI 的空提交、把 dev 合进 PR 分支的提交、重新生成的 `Cargo.lock`）用 `config.toml` 里的 `commit_name` 和 `commit_email` 作为作者和提交者，每次提交时用 `git -c` 传进去，不依赖这台机器的全局 git 配置，也不依赖运行用 clone 的配置，所以安装时不用另外设 git 身份。没有身份时 git 会用“用户名@主机名”顶替，仓库是公开的，这会把机器信息写进历史。

`install.sh` 做这些事：

1. 建立运行用的独立完整 clone：`~/Library/Application Support/bae-merge-train/repo`。它分离 HEAD，跟踪 `origin/dev`；冲突修复用的工作树也从这个 clone 建，放在 `~/Library/Caches/bae-merge-train/work`，用独立的 `CARGO_TARGET_DIR`。
   - **为什么不放在 `~/Documents`**：macOS 的隐私保护不允许 launchd 后台任务读“文稿”文件夹，会报 `Operation not permitted`，任务以退出码 2 退出。主仓库的工作树也不行，因为工作树的 `.git` 对象库还在 `~/Documents` 下。所以用放在 `~/Library` 下的独立 clone，不需要申请“完全磁盘访问权限”。
   - 如果 `runner_dir` 是旧版本留下的工作树，`install.sh` 会停下来，提示先 `git worktree remove`。
2. 运行 `merge_train.py setup`，建好四个标签：`merge-ready`、`merge-train-paused`、`blocked`、`reference-data`。
3. 把两个 plist 装进 `~/Library/LaunchAgents`，用 `launchctl bootstrap` 启动。开机登录后自动运行；合并脚本退出或崩溃后 30 秒内由 launchd 拉起。

合并脚本每一轮都会 `git fetch`。运行用的 clone 切到 `runner_ref`（默认 `origin/dev`）以后，如果 `merge_train.py`、`config.toml` 或 `leaders.toml` 变了，脚本会自己退出，由 launchd 用新版本重启。所以改配置只要走 PR 合进 dev。`runner_ref` 上还没有这个脚本时，clone 停在当前版本不动。`--ref <ref>` 可以让 clone 先检出别的 ref（比如还没合并的分支），用来试新版本。clone 只会向前跟：当前提交还没进 `runner_ref` 时就停在原地，等这个分支合进 dev 后再自动跟到 `origin/dev`。

`--no-board` 只装合并脚本，不装看板。

干跑（`--dry-run`）时脚本照常读取所有数据、做判断，但不合并、不 update-branch、不推送、不评论、不改标签、不发消息，只在日志里写 `DRY-RUN would: …`。同一个 PR 的判断不变就不重复写。看板在干跑时照常更新，队列状态显示“干跑”。

## 卸载

```bash
tools/merge-train/uninstall.sh
```

这会停掉并删除两个 launchd 任务。运行用的 clone、状态目录和日志会留下，要删就手动删（clone 在状态目录里面）：

```bash
rm -rf ~/Library/Caches/bae-merge-train "$HOME/Library/Application Support/bae-merge-train"
```

## 暂停和恢复

满足下面任一条件，队列就暂停：

- 暂停文件 `~/Library/Application Support/bae-merge-train/PAUSED` 存在（文件内容就是暂停原因）；
- 看板 issue 上有 `merge-train-paused` 标签。不在协调人 Mac 上的人可以在 GitHub 上打这个标签来暂停，去掉标签就恢复。

```bash
R="$HOME/Library/Application Support/bae-merge-train/repo/tools/merge-train"
python3 "$R/merge_train.py" pause --reason "等 #123 先合"   # 暂停：写暂停文件，给看板 issue 打标签
python3 "$R/merge_train.py" resume                         # 恢复：删暂停文件，去掉标签
python3 "$R/merge_train.py" status                         # 看队列和每个 PR 当前的判断
```

dev CI 变红时，脚本会自己暂停：写暂停文件，给看板 issue 打标签，再写一个标记文件 `AUTO_PAUSED`，里面是红的那个提交。dev 最新提交的全量检查全部变绿后，脚本会自动删掉这三样并通知领导，不用手动 `resume`。

- 人为暂停（`pause` 命令）会清掉 `AUTO_PAUSED`，所以人为暂停只能人来恢复。即使原来是自动暂停，再运行一次 `pause` 也就变成了人为暂停。
- 想在 dev 变绿之前提前恢复，就运行 `resume`。`resume` 会记下当前 dev 提交，这个提交的红灯不会再触发暂停，下一个红提交才会。
- 有人在 GitHub 上手动给看板 issue 打 `merge-train-paused` 时，如果当时正处在自动暂停中，脚本分不出这个标签是人打的，dev 变绿后会一并去掉。要确保不被自动恢复，请用 `pause` 命令。

想彻底停掉进程，用 `launchctl bootout gui/$(id -u)/com.bae.merge-train`。重新启动就再跑一次 `install.sh`。

## 换机

合并脚本和看板同一时间只能在一台机器上跑：两台都跑的话，同一个 PR 会被两边各处理一遍，看板也会被两边轮流改写。换机的顺序：

1. 新机器上改好配置（`orca_environments` 用新机器上 `orca host list` 的名字，`orca_repo` 加上新机器上的仓库名，`leaders.toml` 的领导地址），只做离线测试和 `merge_train.py run --once --dry-run`、`board --dry-run`，不运行 `install.sh`（`install.sh --dry-run` 也会真的改写看板）。
2. 旧机器上运行 `uninstall.sh`，确认 `launchctl print gui/$(id -u)/com.bae.merge-train` 和 `com.bae.progress-board` 都查不到了。
3. 新机器上运行 `install.sh`。新配置还没合进 `dev` 时加 `--ref origin/<分支>`，合进去以后脚本自己跟到 `origin/dev`。

状态文件不用搬：新机器第一轮会自己找到看板 issue、重建队列。“最近合并”列表从空开始。看板上的时间按运行机器的时区显示（标题行里写着时区）。

## 日志和状态

- 日志：`~/Library/Logs/bae-merge-train.log`。两个任务都写这里，用 `[train]`、`[board]` 区分。查看：`tail -f ~/Library/Logs/bae-merge-train.log`。
- 状态：`~/Library/Application Support/bae-merge-train/state.json`，记录队列、每个 PR 的当前判断、最近合并和看板 issue 号。删掉它没有关系，脚本会重建。
- launchd 状态：`launchctl print gui/$(id -u)/com.bae.merge-train`。

## 进度看板

- 标题「BAE 进度看板」。第一次运行时脚本自动创建这个 issue 并置顶（`gh issue pin`），之后每 10 分钟改写正文。
- 正文内容：
  - dev 的 CI 状态；
  - 合并队列（顺序、每个 PR 当前的判断）和队列状态（运行中 / 暂停及原因 / 干跑 / 脚本没在跑）；
  - 每个工作树一行：最新的 agent 会话和状态、分支、开着的 PR（Draft / Ready）和检查结果、最近一次提交时间、卡住原因、Orca 卡片备注。在干活或开着 PR 的排在前面，空闲的折叠起来；
  - 没有对应工作树的 PR。
- **卡住**：给 PR 打 `blocked` 标签，再发一条以 `blocked: 原因` 或 `卡住：原因` 开头的评论，看板会显示这个原因。
- **进度总览**：放在看板最上面，是正文里 `<!-- handoff:start -->` 和 `<!-- handoff:end -->` 之间的内容，脚本改写时原样保留。领导每一轮直接在 GitHub 上编辑这一段，用用户看得懂的话写各部分做到哪了、谁在做什么、有哪些待决定的事。合并队列、Agent、PR 这些自动生成的技术明细折叠在它下面。其他部分会被覆盖，不要改。
- 看板只用 GitHub 和 orca 的数据，不往仓库提交任何文件。

## 检查名

必需检查写在 `config.toml` 的 `[checks]`，以 `.github/workflows/ci-fast.yml` 和 `ci.yml` 为准，和 CI 分档（分支 `build/ci-tiers`）约定一致：

- `fast = ["fast / Windows x64"]`：每次推送 PR 都跑（macOS 只在 full 里跑，2026-11-24 起）。
- `full = ["full / macOS arm64", "full / Windows x64"]`：`ci.yml` 只在推送到 dev、main 和版本标签时跑（另可手动运行），不在 PR 上跑。脚本用它判断 dev 是不是红了（上面的“兜底”）。`pr_full = false`（2026-11-24 起）：PR 不等全量，只等快检查；改成 `true` 的话，PR 上永远等不到全量的结果。

CI 改了 job 名字时，只需要改 `config.toml`。

## 测试

```bash
python3 tools/merge-train/test_merge_train.py
python3 tools/merge-train/merge_train.py run --once --dry-run            # 用真实 GitHub 数据干跑一轮
python3 tools/merge-train/merge_train.py run --once --dry-run --simulate 185 --ignore-draft
                                                                         # 把 #185 当作已打标签、非 Draft
python3 tools/merge-train/merge_train.py board --dry-run                 # 把看板正文打印到终端
```

在还没装运行用 clone 的机器上干跑时，脚本用当前检出代替它：PR head 取到当前仓库的 `refs/merge-train/pr-<号>`，遇到冲突的 PR 时还会把 `~/Library/Caches/bae-merge-train/work` 建成当前仓库的工作树。干跑完用 `git worktree remove --force ~/Library/Caches/bae-merge-train/work` 和 `git update-ref -d refs/merge-train/pr-<号>` 清掉。
