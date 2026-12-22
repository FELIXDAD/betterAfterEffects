# BAE 0.2.0 发布前检查清单

发布负责人对最终候选版本逐项确认。所有记录指向同一个候选提交；候选换了，受影响的记录重做。

这份清单写于 2026-12-19，对照的是 `dev` 的 `04a277706`。之后合入的改动、查到的新状态，直接改这里。

## 候选版本

- [ ] **版本号**。`dev` 上 Cargo 工作区的版本还是 0.1.0：0.1.1 的版本号只在发布分支上改过（提交 `9ae433b16`），没有回到 `dev`。冻结前开一个 PR，把根 `Cargo.toml` 里 `[workspace.package]` 的 `version` 改成 0.2.0，按 `9ae433b16` 的做法一起更新 `Cargo.lock` 和 `plugins/examples/duotone-rs/Cargo.lock`，并把 CHANGELOG 的“0.2.0（未发布）”改成 `[0.2.0] - 发布日期`。改完后，“关于 BAE”显示 0.2.0，macOS 的两个 Bundle 版本是 0.2.0，Windows 的文件版本和产品版本是 0.2.0.0。后两项由 `CI full` 的 “Windows executable version” 和 “macOS bundle version and signature” 两步检查。
- [ ] **更新记录和发布说明**。核对 [CHANGELOG](../../CHANGELOG.md) 的 0.2.0 一节，补上最后一批改动和已知问题。核对用 `git log --merges v0.1.1..<候选提交>`（v0.1.1 不在 `dev` 上，它只比 v0.1.0 多了 #793 的修复和版本号）和 `gh pr list --base dev --state merged --search "merged:>=2026-11-27" --limit 1000`。照 [0.1.0 发布说明](../releases/0.1.0.md) 的写法写 `docs/releases/0.2.0.md`。
- [ ] **完整 CI**。候选提交上 `CI full` 的 `full / macOS arm64` 和 `full / Windows x64` 都是 success，记下运行链接。PR 上只跑 `CI fast`（只有 Windows），不能代替。手动运行 `CI full` 并勾选 `packages_only` 时作业名是 `package / …`，只用来试包。[CI full 运行记录](https://github.com/FELIXDAD/betterAfterEffects/actions/workflows/ci.yml)
- [ ] **P0 清零**。见下面“P0 和 0.2.0 必修”。
- [ ] **看板完成度**。网页看板的当前里程碑是 0.2.0（`tools/progress-web/board.json`，清单在 `milestones-0.2.0.tsv`：用户实测 bug 10 项、0.1.0 留下的 7 项、M2 交接与协同 4 项，共 21 项）。记下完成项数、总项数和阻塞项。[网页看板](https://board.rimlight.studio/)（要登录）· [BAE 进度看板 issue](https://github.com/FELIXDAD/betterAfterEffects/issues/250)
- [ ] **双平台冒烟**。用同一次 `CI full` 运行的 DMG 和 ZIP，按 [0.2.0 冒烟清单](smoke-0.2.0.md) 在 Apple Silicon Mac 和 Windows x64 上各走一遍，结果填在冒烟清单里，链接填到下表。
- [ ] **Windows 实机验证**。下面“Windows 实机验证”一节每一项都有结论。
- [ ] **协作实机验证**。下面“协作实机验证”一节每一项都有结论。
- [ ] **包与体积**。下载两个平台的构件，检查下面“发布包”表里的内容、第三方许可证、签名状态和各自的 `size-report.json`。可执行文件的上限是 macOS 38 MiB、Windows 50 MiB（[体积预算](../../tools/size-budget/budget.toml)），压缩包的目标 20 MiB 不强制。截至 12-19 的参考：macOS 可执行文件 37.03 MiB，离上限只剩 0.97 MiB（#1055）；Windows 可执行文件 43.19 MiB，ZIP 20.25 MiB（#1046）。

| 测试平台 | 候选包 / 来源运行 | 测试员、日期 | 冒烟结果与记录链接 |
| --- | --- | --- | --- |
| Apple Silicon Mac | 待填 | 待填 | 待测 |
| Windows x64 | 待填 | 待填 | 待测 |

## P0 和 0.2.0 必修

2026-12-19 14:19（UTC）用下面两条命令查开着的 P0：

```sh
gh issue list --state open --search "P0 in:title" --limit 200
gh issue list --state open --label P0 --limit 200
```

仓库里没有 `P0` 标签（`gh label list` 查不到），P0 写在标题里，所以第二条总是空的。查到 1 个：

| issue | 卡在哪里 |
| --- | --- |
| [#366](https://github.com/FELIXDAD/betterAfterEffects/issues/366) P0 性能：100 个形状图层 + 旋转表达式 `time*1000`，预览比 AE 卡 | 根因（形状渲染器每层每帧重建）由 #386 在 2026-11-25 修掉，合入后在 Windows 测试机上复测过：4K 100 层 1.33 → 281.66 fps，1000 层 0.11 → 32.37 fps（[`docs/perf.md`](../perf.md) 的“Vello 常驻后的复测”）。还没做的是在同一台机器上和 AE 对比，以及在 0.2.0 的候选版本上重量。卡在 Windows 测试机暂时没有可用的 agent，见下面 Windows 一节。 |

标题不带 P0、但定为 0.2.0 必修的：

| issue | 现在的情况 |
| --- | --- |
| [#1060](https://github.com/FELIXDAD/betterAfterEffects/issues/1060) 保存、自动保存和撤销的数据完整性 | 会丢数据的三条由 #1063 修掉，`bae mcp` 一侧的版本历史由 #1065 修掉。桌面端版本历史或分支信息读不出来时会覆盖、删除的问题在 #1069 修，自动保存和恢复副本在 #1070 修，两个 PR 都还开着。 |

发版前再用上面的命令查一次，把日期和结果更新到这里；结果为零时写明“0 个”。

## Windows 实机验证

下面这些只能在 Windows 实机上确认，发版前每一项都要有结论。原来那个 Windows 测试通道 issue 描述的是旧做法，已经不用；Windows 上的验证都记在这一节。2026-12-19 起 Windows 测试机暂时没有可用的 agent，这一节全部待测。

- 测应用行为的项，用候选版本那次 `CI full` 运行里 `bae-x86_64-pc-windows-msvc` 构件中的 ZIP。要跑 cargo 测试或基准的项，在 Windows 测试机上从同一个候选提交构建，保持默认的 D3D12 后端。
- 每一项填：日期、机器（写“Windows 测试机”加显卡和系统版本，不写机器名）、候选提交或 CI 运行、结论（通过 / 不通过 / 受阻，附现象）、记录链接（在对应 issue 或 PR 里留评论，把评论链接填进来）。不通过的另开 issue 并链接。

| 项目 | 怎么验，什么算通过 | 日期 | 机器 | 候选 | 结论 | 记录链接 |
| --- | --- | --- | --- | --- | --- | --- |
| [#869](https://github.com/FELIXDAD/betterAfterEffects/issues/869) ProRes 4444 素材导出 | 按 #869 的步骤生成 ProRes 4444 和 H.264 两段纯红视频，各放进一个单层合成，导出第 0 帧的 8 位带 Alpha TIFF。两段的中心像素都是 (254,0,0,255)，和 AE 26 一致。再放一个读不出来的视频（例如截断的文件），查看器和导出里是 AE 式的彩条，项目面板和时间轴标出这个素材，不再静默输出透明帧。相关：#993（Windows 用 BAE 自己的 ProRes 解码器）、提交 `b45157209`。 | | | | | |
| [#537](https://github.com/FELIXDAD/betterAfterEffects/issues/537) 第一次 Alt+小键盘 * | 冷启动 BAE，选一个图层，第一次按 Alt+小键盘 * 就弹出「图层标记」对话框，不是直接加普通标记。冷启动做 3 次。修复提交 `a680404b6` 从 0.1.0 起就在，一直没在 Windows 上确认。 | | | | | |
| [#366](https://github.com/FELIXDAD/betterAfterEffects/issues/366) Windows 上的数字 | 在候选提交上跑 [`docs/perf.md`](../perf.md) 第 6 节的 4K 形状播放基准（`cargo test --release -p bae-ui-motion --lib tests::playback_4k::playback_4k -- --exact --ignored --nocapture`）和 `BAE_BENCH_4K=1 cargo bench -p bae-vector --bench shapes`；同一台机器上用 AE 26 预览同样的 100 层和 1000 层合成。通过：100 层稳定 60 fps 以上，1000 层明显比 AE 流畅（#366 定的目标）。结果写回 `docs/perf.md` 和 #366。 | | | | | |
| [#1037](https://github.com/FELIXDAD/betterAfterEffects/issues/1037) 的 D3D12 部分 | `cargo test -p bae-effects --test ae_golden -- --exact matches_after_effects --nocapture --test-threads=1`。通过：`blinds`（百叶窗）和 `usage1_lv_out_inverted`（色阶输出反转）都在上限以内，其余用例也全部通过。#1030 在 D3D12 上把色阶的平均差从 0.176 降到 0.091（上限 0.1，见 #1055），合入后还没在 Windows 测试机上重跑；百叶窗在 #1037 之后没有改过。Metal 部分在 Mac 上另测。 | | | | | |
| [#1061](https://github.com/FELIXDAD/betterAfterEffects/issues/1061) 14 款第三方插件 | 在装有这些插件的 Windows 测试机上，按 #1061 的清单逐项复测，在 #1061 里逐项勾选或写明还剩什么。其中 #1033（插件取自己资源 DLL 的句柄）要用 L3tt3rM4pp3r2 和 KeylightPro 做完整渲染。 | | | | | |
| [#1046](https://github.com/FELIXDAD/betterAfterEffects/pull/1046) 菜单栏 | 标题栏和菜单配色（已随 #1055 合入）：BAE 设为最暗和浅色时，系统在深色、浅色之间来回切换，再在首选项里切换外观后点取消，标题栏、菜单和面板的深浅始终一致。扫描插件时保留菜单栏（#1046 剩下的提交，合入后才测）：打开 CEP 面板、让 BAE 启动时扫描 AE 效果，期间菜单栏不重挂，工具栏和面板不上下跳动，效果菜单的项数完整。 | | | | | |
| [#302](https://github.com/FELIXDAD/betterAfterEffects/issues/302) Media Foundation 的错误归类 | 还没做（#302 剩下的第一项），先要在 Windows 上实现。验证：渲染队列用 Media Foundation 写 MP4 / MOV 时，磁盘满（可以用一个很小的虚拟磁盘）和没有权限，提示都按界面语言说明原因并写出文件名，系统原文只记在渲染日志里，和 macOS、图片序列一样（#1067）。 | | | | | |

## 协作实机验证

协作的自动测试都在同一台机器上跑，没有在真的 NAS、两台机器之间验证过。下面五项发版前必须过，用候选版本那次 `CI full` 的安装包，两台机器（一台 Mac、一台 Windows 最好）装同一个候选版，在 **首选项 ▸ 项目 ▸ 协作** 里给两边起不同的名字。完整的清单（NAS 卡住、Windows 路径、旧版本、大数据）见[协作实机验证清单](collab-field-checks.md)，用户文档见[协作](../user/collab.md)。

每一项填：日期、机器（不写机器名）、候选提交或 CI 运行、结论（通过 / 不通过 / 受阻，附现象）、记录链接。不通过的另开 issue 并链接。

| 项目 | 怎么验，什么算通过 | 日期 | 机器 | 候选 | 结论 | 记录链接 |
| --- | --- | --- | --- | --- | --- | --- |
| 共享文件夹两人互改 | 机器 1 新建项目，存成 `.bae` 到 NAS 的共享文件夹，**文件 ▸ 协作 ▸ 共享项目到文件夹...**；机器 2 **文件 ▸ 协作 ▸ 加入共享项目...** 选同一个文件夹。两边各改不同图层，再同时改同一个属性。通过：两边工具栏都是“已共享 · 1 人在线”；几秒内看到对方的修改；同一个属性时状态栏有“同时修改了……”的提示，最后两边的值一样；**窗口 ▸ 协作者** 里有对方的名字和颜色，对方选中的图层在时间轴和查看器里带对方的颜色。 | | | | | |
| 离线再联机 | 接上一项。机器 2 **文件 ▸ 协作 ▸ 离线工作**，改几处；机器 1 同时也改几处，其中一处和机器 2 改同一个属性。机器 2 再选一次“离线工作”回到联机。再做一次：机器 2 直接断开网络改几处，再接上。通过：离线时机器 2 标题带 `*`、工具栏“正在离线工作”（断网时是“……无响应”或“……N 秒后重试”）；回到联机后两边内容一样，状态栏提示已重新连上（不弹窗），点“查看修改”打开“离线期间的修改”窗口，写清哪些保留、哪些被替换；断网那次自动重连，不用手动操作。 | | | | | |
| 停止共享和退出时的询问 | 机器 2 断开网络，改一处，选 **文件 ▸ 协作 ▸ 停止共享**；再连回去重新加入，断网改一处后直接退出。通过：停止共享时提示“部分更改没有同步到共享项目……”，标题仍带 `*`；退出时几秒后问“……关闭前要把这些更改另存为一个单独的项目吗？”，按钮是“另存为... / 不保存 / 取消”；选“取消”项目还开着，接回网络后修改送到，再退出不问；没改过的共享项目退出时什么都不问。 | | | | | |
| 只读成员 | 在 NAS 上去掉机器 2 对这个文件夹的写权限，机器 2 重新打开它（有 Hub 时再用只读令牌加入一次）。通过：工具栏“已共享（只读）”，点开有“此共享项目只能查看……”；菜单里会改项目的项是灰的，撤消、保存版本、新建分支都做不了；机器 1 的修改照样实时出现；只读一方退出时不问任何问题。 | | | | | |
| Hub 加入 | 按 [`deploy/README.md`](../../deploy/README.md) 在 NAS 上部署 `bae-hub`。机器 1 **文件 ▸ 协作 ▸ 共享项目到 Hub...**，填地址、项目名、可写令牌；机器 2 **加入 Hub 上的项目...**。两边互改，然后重启 Hub 容器。通过：机器 2 拿到全部内容（素材显示为缺失是预期，用户文档写明了）；修改几乎马上到对方；重启 Hub 期间两边显示重试，Hub 起来后自动重连，期间的修改补齐；令牌填错时显示红色的“服务器不接受此令牌。” | | | | | |

## 发布包

在候选分支上手动运行 `CI full` 并勾选 `packages_only`，可以得到和打标签时同样格式的试包。在对应平台本地也可以运行 `cargo xtask size --json size-report.json`，再运行 `cargo xtask dist --no-build`，安装文件在工作树的 `target/dist/`。

| 构件 | 检查 |
| --- | --- |
| `BAE-0.2.0-aarch64-macos.dmg` | 从映像复制出 `BAE.app`，检查可执行权限、Info.plist 的版本和整个应用的 ad-hoc 签名。这一版仍然没有 Developer ID 签名和公证，发布说明里写明第一次怎么打开。 |
| `BAE-0.2.0-x86_64-windows.zip` | 解压，检查 `bae.exe` 的版本资源、产品名和能否启动，检查 LICENSE 和 ThirdPartyNotices。 |

## 正式发布

冻结时间和发布时间由领导定，定了以后写在这里。

- [ ] 冻结后取第一个 `CI full` 全绿、并且上面各项都已勾上的 `dev` 提交作为候选，由负责人在这个提交上打标签 `v0.2.0` 并推送。标签触发两个平台的 `CI full`，其中 “Match release tag to the application version” 检查标签和版本号一致，两个 `bae-<target>` 构件里有 DMG 和 ZIP。
- [ ] 标签的 CI 成功后，负责人用 `gh release create` 建正式发布：中文发布说明，附这次运行两个 `bae-<target>` 构件里的 DMG 和 ZIP，以及 `SHA256SUMS.txt`（以前几版都附了，仓库里没有生成它的脚本，用 `shasum -a 256` 生成）。确认公开附件能下载、文件名和版本正确，把发布链接填回看板。
- [ ] 把 `dev` 合进 `main`（`docs/WORKSTREAMS.md`“合并规则”：到里程碑时合）。
