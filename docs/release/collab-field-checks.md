# 协作实机验证清单

自动测试覆盖不到、只能在真机器上确认的协作项。发版前必须过的几条摘在 [0.2.0 发布前检查清单](checklist-0.2.0.md)的“协作实机验证”一节；这一页是完整的清单，按顺序做。用户怎么用见[用户文档](../user/collab.md)。

每一步记下：日期、机器（写“Mac”“Windows 测试机”这类说法加系统版本，不写机器名）、BAE 和 `bae-hub` 的版本或候选提交、结论（通过 / 不通过 / 受阻，附现象）。不通过的另开 issue 并链接。截图只截 BAE 的窗口。

来源：协作 epic（#737）现状盘点的“只能在实机上验证的清单”（2026-12-19）。

## A. 两台机器经 NAS（共享文件夹）

准备：

- 一台 NAS，开 SMB 共享；
- 机器 1 是 macOS，机器 2 是 Windows；另外再用两台 macOS 做一组；
- 两台都装同一个候选版；在 **首选项 ▸ 项目 ▸ 协作** 里给两边起不同的名字。

| # | 操作 | 应该看到 |
|---|---|---|
| A1 | 机器 1 新建项目，存成 `.bae` 到 NAS | 工具栏变成绿色的“已连接”；文件夹里有 `updates`、`presence`；**文件 ▸ 协作** 里只有“协作者”“活动记录”“版本历史”，没有共享、加入、停止共享、离线工作 |
| A2 | 机器 2 **文件 ▸ 打开项目...**，选同一个文件夹 | 不用做别的，两边就在一起编辑：工具栏是“已连接”加对方的头像（窗口窄时“已连接 · 1 人在线”）；**窗口 ▸ 协作者** 里列出对方的名字和颜色 |
| A3 | 两边同时改不同图层；再同时改同一图层的同一属性 | 几秒内对方看到；同一属性时状态栏出现“同时修改了……”的提示；最后两边的值一样 |
| A4 | 一边选图层、拖播放头、打开另一个合成 | 另一边的时间轴、查看器、项目面板、合成选项卡上出现对方颜色的标记，同一合成里有对方的播放头细线；点协作者面板里的名字跳过去，勾“跟随”后跟着走。截图 |
| A5 | 机器 2 关掉网络，继续改几处，再打开网络 | 断开期间状态变成“正在重连…”，标题带 `*`；恢复后补齐，状态栏提示已重新连上（不弹窗），点“查看修改”打开“离线期间的修改”窗口 |
| A6 | 机器 1 在访达里推出 NAS 卷（Windows 断开映射盘），改一处；重新挂载 | 推出后状态变成“正在重连…”，修改留在本机、标题带 `*`；重新挂载后自动连上，补发这处修改，对方看得到 |
| A7 | 用 0.1.x 存的、没有 `updates` 的项目文件夹，新版打开；再用 0.1.x 打开它 | 新版打开时建好 `updates`、`presence`，状态“已连接”；0.1.x 仍能打开 |
| A8 | 断网时改一处，直接退出 | 等几秒后问“……的部分更改可能没有同步到共享项目。关闭前要把这些更改另存为一个单独的项目吗？”，按钮是“另存为... / 不保存 / 取消”；选“取消”，项目还开着，恢复网络后修改送到 |
| A9 | **文件 ▸ 另存为...** 到 NAS 外；再改一处 | 状态栏提示“……是另一个项目。协作者仍在……中工作。”；之后的修改只进新位置，原文件夹里的人看不到 |
| A10 | **另存为...** 时选**另一个**共享过的项目文件夹覆盖（选正在共享的这个文件夹本身，就是一次普通的保存，不会被拒） | 被拒绝：“……是共享项目。替换它会删除协作者保存在其中的更改和版本。请换一个名称。” |
| A11 | 在 NAS 上去掉机器 2 对这个文件夹的写权限，机器 2 重新打开它 | 工具栏“只读”；菜单里会改项目的项是灰的；能看到机器 1 的修改 |
| A14 | 从 NAS 打开一个 `.aep` | 工具栏灰色“单人编辑”；状态栏和点开的说明里有“另存为 .bae 或 .baez 就能多人同时编辑；做完再另存为 AE 项目交给用 AE 的人。” |
| A15 | 两台机器打开 NAS 上同一个 `.baez`，各改一处；机器 1 保存，机器 2 再保存；第三台只拷 `.baez` 打开 | 两边互相看到修改；旁边多了隐藏的 `.名字.baez-team`（Windows 上是隐藏属性）；拷走的 `.baez` 里两处修改都在 |
| A12 | 两台机器用同一个客户端 ID 同时加入（把机器 1 状态目录里的 `collab-client-id` 复制到机器 2） | 第二个报“这台电脑上的另一个 BAE 已经连接了此项目。”或者连不上，而不是两边都写同一份记录。重点看 macOS 的 SMB 和 Windows 的文件锁是否互斥（spec 4.8） |
| A13 | 共享期间在第三台机器（或同一台机器的命令行）上 `bae render` 这个文件夹 | 渲染结果是大家现在改到的内容（含别人刚改的）；渲染前后用 `shasum -r` 比对文件夹，逐字节不变 |

## B. Windows

| # | 操作 | 应该看到 |
|---|---|---|
| B1 | A1–A9 在 Windows 上各做一遍，分别用 UNC 路径（`\\nas\share\proj.bae`）和映射盘符（`Z:\proj.bae`） | 和 A 一样 |
| B2 | 一个 BAE 退出后马上用同一个 `BAE_HOME` 再打开同一个共享项目 | 不会误判成只读；重试后连上（#798 跟进 1） |
| B3 | 在资源管理器里把共享文件夹改名 | 状态变成无响应或重试，不会在原路径重建一个空文件夹（#901） |

## C. Hub

| # | 操作 | 应该看到 |
|---|---|---|
| C1 | 按 [`deploy/README.md`](../../deploy/README.md) 在 NAS 的 Docker 里部署 `bae-hub`，建一个可写令牌、一个只读令牌 | `curl http://<NAS 地址>:7341/healthz` 返回 `ok` |
| C2 | 机器 1 **文件 ▸ 协作 ▸ 共享项目到 Hub...**；机器 2 **加入 Hub 上的项目...** | 内容到齐；素材显示为缺失（预期，已写进用户文档）；项目有两部分以上时，叠放顺序是否和机器 1 一样（记下结果） |
| C3 | 只读令牌加入 | “已共享（只读）”，菜单里会改项目的项是灰的 |
| C4 | 重启 Hub 容器 | 两边自动重连，期间的修改补齐 |
| C5 | 删一个分支，然后观察 Hub 的网络流量 5 分钟 | 不会一直重发那个分支（0.2.0 必修第 2 条，修好之前预期会重发） |

## D. 真实的旧版程序

| # | 操作 | 应该看到 |
|---|---|---|
| D1 | 旧 Hub、新 BAE：用 v0.1.x 的 `bae-hub`，新 BAE 新建分支 | 先问“这个 Hub 版本太旧……仍要新建分支吗？”；工具栏“已共享 · 分支不同步”；主线照常同步（#1101） |
| D2 | 新 Hub、旧 BAE：v0.1.x 的 BAE 连新 Hub，用一个超过上限的部分（把 Hub 的 `max_message_mib` 调小） | 旧 BAE 显示连接失败、重连，而不是一直绿着（#1107） |
| D3 | 新旧 BAE 共用一个共享文件夹 | 旧版看到的内容正确；新版写的分支目录旧版跳过、不报错；旧版不压缩的记录不会被它截断（spec 4.2 已知问题） |
| D4 | 新版用过的 Hub 数据目录换回旧版 Hub | 和部署说明里“不要降级”的警告对得上 |

## E. 大数据

| # | 操作 | 应该看到 |
|---|---|---|
| E1 | 一部分超过 256 MiB 的项目经 Hub 共享 | 只跳过这一部分，提示“部分修改过大，无法同步”，其余照常；记下界面卡了多久（#1110） |
| E2 | 一部分超过 1 GiB 的项目经共享文件夹共享 | 提示过大，关闭时提示没同步；记下界面卡了多久 |

## 记录

| 项 | 日期 | 机器 | 版本 / 候选 | 结论 | 记录链接 |
|---|---|---|---|---|---|
| A1 | 2026-12-20 | Mac（macOS 26.5.2）、Windows 测试机（Windows 11 25H2，26200.6899） | [92e6b809c](https://github.com/FELIXDAD/betterAfterEffects/actions/runs/50565163784) | 不通过。Mac 直存 SMB 只留下空的 sublayers 目录，工程层临时文件同步报错 45。本地保存再复制、打开后可共享，绿点及 updates、presence 齐全。 | [#1188](https://github.com/FELIXDAD/betterAfterEffects/issues/1188#issuecomment-7879427046) |
| A2 | 2026-12-20 | Mac（macOS 26.5.2）、Windows 测试机（Windows 11 25H2，26200.6899） | [92e6b809c](https://github.com/FELIXDAD/betterAfterEffects/actions/runs/50565163784) | 通过。Windows 从协作菜单加入，双方各见一个头像。Mac 重开后确认黄色「Win 测试」，Windows 显示浅绿色「Mac 测试」。 | [协作者](../test-reports/collab-field-nas-1220/a4-mac.png) |
| A3 | 2026-12-20 | Mac（macOS 26.5.2）、Windows 测试机（Windows 11 25H2，26200.6899） | [92e6b809c](https://github.com/FELIXDAD/betterAfterEffects/actions/runs/50565163784) | 不通过。Mac 首次改动后协作日志报错 45，Windows 收不到 63% 和 38%。首次两端最终均为 Windows 写入的 47% 和 72%。映射盘复测时 Mac 出现同时修改提示，显示账户名（#1158）。 | [#1193](https://github.com/FELIXDAD/betterAfterEffects/issues/1193) · [重试](../test-reports/collab-field-nas-1220/a3-retry.png) |
| A4 | 2026-12-20 | Mac（macOS 26.5.2）、Windows 测试机（Windows 11 25H2，26200.6899） | [92e6b809c](https://github.com/FELIXDAD/betterAfterEffects/actions/runs/50565163784) | 通过。双方均见图层边框、时间轴细线、项目和合成标签圆点。点名字分别跳到第 92、189 帧。勾选跟随后能切换合成，Mac 跟回第 46 帧。 | [Mac](../test-reports/collab-field-nas-1220/a4-mac.png) · [Windows](../test-reports/collab-field-nas-1220/a4-win.png) |
| A5 | 2026-12-20 | Mac（macOS 26.5.2）、Windows 测试机（Windows 11 25H2，26200.6899） | [92e6b809c](https://github.com/FELIXDAD/betterAfterEffects/actions/runs/50565163784) | 受阻。Windows 删除 UNC 连接后仍显示绿色，Mac 读到 49% 和 67%，映射盘要求强制关闭文件，未确认。 | — |
| A6 | 2026-12-20 | Mac（macOS 26.5.2）、Windows 测试机（Windows 11 25H2，26200.6899） | [92e6b809c](https://github.com/FELIXDAD/betterAfterEffects/actions/runs/50565163784) | 受阻。Mac 执行非强制卸载返回 1，卷仍挂载，无法验证重挂后的补发。 | — |
| A7 | 2026-12-20 | Mac（macOS 26.5.2）、Windows 测试机（Windows 11 25H2，26200.6899） | [92e6b809c](https://github.com/FELIXDAD/betterAfterEffects/actions/runs/50565163784) | 受阻。未能实际断开 SMB。补测应用内离线，改动后停止共享，两端均提示有修改未送达，标题保留星号。 | [停止共享](../test-reports/collab-field-nas-1220/a7-offline.png) |
| A8 | 2026-12-20 | Mac（macOS 26.5.2）、Windows 测试机（Windows 11 25H2，26200.6899） | [92e6b809c](https://github.com/FELIXDAD/betterAfterEffects/actions/runs/50565163784) | 受阻。Mac 在发送失败时退出，出现另存为、不保存和取消。取消后保留 54%。Windows 在应用内离线时修改，取消退出再联机，Mac 收到 68%。未验证实断补发。 | [退出提示](../test-reports/collab-field-nas-1220/a8-cancel.png) |
| A9 | 2026-12-20 | Mac（macOS 26.5.2）、Windows 测试机（Windows 11 25H2，26200.6899） | [92e6b809c](https://github.com/FELIXDAD/betterAfterEffects/actions/runs/50565163784) | 通过。两端另存到本机均提示新项目未共享。副本分别改为 81% 和 83% 后，对端原项目仍为 49% 和 68%。 | — |
| A10 | 2026-12-20 | Mac（macOS 26.5.2）、Windows 测试机（Windows 11 25H2，26200.6899） | [92e6b809c](https://github.com/FELIXDAD/betterAfterEffects/actions/runs/50565163784) | 通过。双方另存时选择覆盖另一个共享过的项目，均被拒绝并提示换名。Mac 目标 5 个文件的 SHA-256 均未变。 | — |
| A11 | 2026-12-20 | Mac（macOS 26.5.2）、Windows 测试机（Windows 11 25H2，26200.6899） | [92e6b809c](https://github.com/FELIXDAD/betterAfterEffects/actions/runs/50565163784) | 受阻。要 NAS 管理员，未调整写权限。 | — |
| A12 | 2026-12-20 | Mac（macOS 26.5.2）、Windows 测试机（Windows 11 25H2，26200.6899） | [92e6b809c](https://github.com/FELIXDAD/betterAfterEffects/actions/runs/50565163784) | 通过。Mac 保持在线时，Windows 换用相同客户端 ID 后红灯提示已有另一个 BAE 连接。恢复原 ID 后能加入并写入。 | — |
| A13 | 2026-12-20 | Mac（macOS 26.5.2）、Windows 测试机（Windows 11 25H2，26200.6899） | [92e6b809c](https://github.com/FELIXDAD/betterAfterEffects/actions/runs/50565163784) | 通过。Mac 命令行渲染第 0 帧，两层中心像素的 Alpha 为 125 和 92，对应 49% 和 Windows 刚改的 36%。首轮有一份更新日志变化，未确认写入方。同步稳定后连测两次，换成 41% 和 74% 后再测一次（Alpha 105 和 189），三次前后各 9 个文件的 SHA-256 均一致。 | — |
| B1 | 2026-12-20 | Mac（macOS 26.5.2）、Windows 测试机（Windows 11 25H2，26200.6899） | [92e6b809c](https://github.com/FELIXDAD/betterAfterEffects/actions/runs/50565163784) | 不通过。Windows 在 UNC 和映射盘均能直存共享、加入、跳转跟随和另存隔离。两条路径都复现 A3 单向同步，映射盘复测最终为 41% 和 74%。A5–A8 实断受阻，应用内恢复后 Mac 收到 77%，未收到副本的 88%。 | [#1193](https://github.com/FELIXDAD/betterAfterEffects/issues/1193) |
| B2 | 2026-12-20 | Mac（macOS 26.5.2）、Windows 测试机（Windows 11 25H2，26200.6899） | [92e6b809c](https://github.com/FELIXDAD/betterAfterEffects/actions/runs/50565163784) | 通过。Windows 退出约 38 毫秒后，用同一 BAE_HOME 重新启动并打开映射盘项目，绿点 Shared，未误判只读，读回 41% 和 77%。 | — |
| B3 | 2026-12-20 | Mac（macOS 26.5.2）、Windows 测试机（Windows 11 25H2，26200.6899） | [92e6b809c](https://github.com/FELIXDAD/betterAfterEffects/actions/runs/50565163784) | 受阻。Windows 资源管理器提示文件夹正在使用，已取消改名，无法观察重试或原路径是否被重建。 | — |
| A1 | 2026-12-20 | Mac（macOS 26.5.2）、Windows 测试机（Windows 11 25H2，26200.6899） | [9f45131f3](https://github.com/FELIXDAD/betterAfterEffects/commit/9f45131f37572838dd8b1a8c5c89f475f8fe0499) · 双端本地调试版 | 通过。Mac 将新项目直接存到 NAS 上的 SMB 共享，开始共享后亮绿灯，生成 updates 和 presence。Windows 通过 UNC 和映射盘分别直存、共享并重开成功。 | [#1188](https://github.com/FELIXDAD/betterAfterEffects/issues/1188) · [Mac 直存后共享](../test-reports/collab-field-nas-retest/a1-mac.png) |
| A2 | 2026-12-20 | Mac（macOS 26.5.2）、Windows 测试机（Windows 11 25H2，26200.6899） | [9f45131f3](https://github.com/FELIXDAD/betterAfterEffects/commit/9f45131f37572838dd8b1a8c5c89f475f8fe0499) · 双端本地调试版 | 通过。Windows 分别从 UNC 和映射盘加入 Mac 的项目。双方均见绿色 Shared 和一个头像，Mac 显示棕色「Win 测试」，Windows 显示粉色「Mac 测试」。 | — |
| A3 | 2026-12-20 | Mac（macOS 26.5.2）、Windows 测试机（Windows 11 25H2，26200.6899） | [9f45131f3](https://github.com/FELIXDAD/betterAfterEffects/commit/9f45131f37572838dd8b1a8c5c89f475f8fe0499) · 双端本地调试版 | 不通过。首次经 UNC 分别改两层，Windows 约 1 秒后读到 63% 和 72%，Mac 本机修改 9 秒后仍读到 63% 和 100%，下一次采样才读到 72%。复核两端均为 58% 和 64%。Mac 始终绿灯，Windows 能收到 Mac 的修改。双方连续修改同一层的不透明度时，提示中分别显示「Win 测试」和「Mac 测试」，最终均为 83%。 | [#1222](https://github.com/FELIXDAD/betterAfterEffects/issues/1222) · [#1193](https://github.com/FELIXDAD/betterAfterEffects/issues/1193) · [同时修改提示](../test-reports/collab-field-nas-retest/a3-mac.png) |
| A5 | 2026-12-20 | Mac（macOS 26.5.2）、Windows 测试机（Windows 11 25H2，26200.6899） | [9f45131f3](https://github.com/FELIXDAD/betterAfterEffects/commit/9f45131f37572838dd8b1a8c5c89f475f8fe0499) · 双端本地调试版 | 通过。Windows 断开映射盘约 0.44 秒后提示重试，离线改为 71% 再改为 69%，标题带星号。重连约 1.37 秒后星号消失，1.47 秒后绿灯并汇总 1 项，Mac 约 3 秒后读到 69%。无明显卡顿，窗口响应最慢 12 毫秒。 | — |
| A6 | 2026-12-20 | Mac（macOS 26.5.2）、Windows 测试机（Windows 11 25H2，26200.6899） | [9f45131f3](https://github.com/FELIXDAD/betterAfterEffects/commit/9f45131f37572838dd8b1a8c5c89f475f8fe0499) · 双端本地调试版 | Mac 受阻。测试目录内仅测试 BAE 持有文件，Finder 仍占用同一共享卷，未强制卸载。Windows 通过。断开映射盘约 0.44 秒后提示重试，改为 79% 后标题带星号。重连约 3.38 秒后星号消失，3.40 秒后绿灯，Mac 约 6 秒后首次读到 79%。无明显卡顿，窗口响应最慢 5 毫秒。 | — |
| A7 | 2026-12-20 | Mac（macOS 26.5.2）、Windows 测试机（Windows 11 25H2，26200.6899） | [9f45131f3](https://github.com/FELIXDAD/betterAfterEffects/commit/9f45131f37572838dd8b1a8c5c89f475f8fe0499) · 双端本地调试版 | Mac 因 Finder 占用共享卷受阻。Windows 通过。断开映射盘约 0.20 秒后提示重试，改为 29% 后停止共享，出现未送达警告。重连后本机仍为 29%，标题带星号，未补发。Mac 一直显示 69%，Windows 重开项目后也读到 69%。无明显卡顿，窗口响应最慢 7 毫秒。 | — |
| A8 | 2026-12-20 | Mac（macOS 26.5.2）、Windows 测试机（Windows 11 25H2，26200.6899） | [9f45131f3](https://github.com/FELIXDAD/betterAfterEffects/commit/9f45131f37572838dd8b1a8c5c89f475f8fe0499) · 双端本地调试版 | Mac 因 Finder 占用共享卷受阻。Windows 通过。断开映射盘约 0.39 秒后提示重试，改为 84% 后标题带星号。退出时出现另存为、不保存和取消，取消后项目仍开着。重连约 0.50 秒后星号消失，0.61 秒后绿灯并汇总 1 项，Mac 约 2 至 3 秒后读到 84%。无明显卡顿，窗口响应最慢 7 毫秒。 | — |
| B1 | 2026-12-20 | Mac（macOS 26.5.2）、Windows 测试机（Windows 11 25H2，26200.6899） | [9f45131f3](https://github.com/FELIXDAD/betterAfterEffects/commit/9f45131f37572838dd8b1a8c5c89f475f8fe0499) · 双端本地调试版 | 不通过。本次仅测 A1–A3。UNC 首轮异层编辑延迟见 A3，映射盘通过。两种路径均能直存、重开、加入和双向编辑。映射盘异层编辑后双方均读到 55% 和 74%。双方连续修改同一属性时，两端提示均显示协作名，UNC 最终为 83%，映射盘为 93%。 | [#1222](https://github.com/FELIXDAD/betterAfterEffects/issues/1222) |
| 压力测试 · 交叉编辑 | 2026-12-20 | Mac（macOS 26.5.2）、Windows 测试机（Windows 11 25H2，26200.6899） | [e9c9eedf0](https://github.com/FELIXDAD/betterAfterEffects/commit/e9c9eedf02450ad48530aa42ae62096c6676c690) · 双端本地调试版 | 不通过。两端各用两个后台 MCP 会话持续 20 分钟。主循环成功写入请求共 9,129 次（Mac 4,967，Windows 4,162）。互删正在编辑的图层后，继续改该层会报目标不存在。另一次删除已改名、设父级并加样式的原层返回成功，稍后两端仍读到原层和样式。单独再试 5 次未复现。 | [#1244](https://github.com/FELIXDAD/betterAfterEffects/issues/1244) |
| 压力测试 · 效果与关键帧 | 2026-12-20 | Mac（macOS 26.5.2）、Windows 测试机（Windows 11 25H2，26200.6899） | [e9c9eedf0](https://github.com/FELIXDAD/betterAfterEffects/commit/e9c9eedf02450ad48530aa42ae62096c6676c690) · 双端本地调试版 | 通过。双方都做了图层增删、复制、调序、预合成、合成设置变更及关键帧增删移动。测试了高斯模糊、发光、色阶、曲线、分形杂色、湍流置换、投影和两种图层样式。Windows 给 S_Blur、S_Glow、Deep Glow 2 打键，Mac 读到这三个效果及第 0、30、60 帧的键。 | — |
| 压力测试 · Agent 提案 | 2026-12-20 | Mac（macOS 26.5.2）、Windows 测试机（Windows 11 25H2，26200.6899） | [e9c9eedf0](https://github.com/FELIXDAD/betterAfterEffects/commit/e9c9eedf02450ad48530aa42ae62096c6676c690) · 双端本地调试版 | 不通过。独立会话显式切到各自提案层。Mac 完成 75 轮，Windows 完成 67 轮，各接受、拒绝一次。新图层和效果留在提案层，但一次创建提案的批次也修改了主层无关合成的 ae_id。两端均见该值从 423 变成 545。 | [#1249](https://github.com/FELIXDAD/betterAfterEffects/issues/1249) |
| 压力测试 · 单层恢复 | 2026-12-20 | Mac（macOS 26.5.2）、Windows 测试机（Windows 11 25H2，26200.6899） | [e9c9eedf0](https://github.com/FELIXDAD/betterAfterEffects/commit/e9c9eedf02450ad48530aa42ae62096c6676c690) · 双端本地调试版 | 不通过。双方各存 5 个命名版本，两轮找回已删图层、恢复对方正在编辑的图层，再撤消和重做。恢复后对方仍能继续写入，已被回退的键无法再移动或删除。Windows 第二轮恢复两层时窗口分别无响应 2.519 和 2.555 秒。Mac 读取旧版单层一次可新增 2,046 条相同告警。 | [#1248](https://github.com/FELIXDAD/betterAfterEffects/issues/1248) · [#1239](https://github.com/FELIXDAD/betterAfterEffects/issues/1239) |
| 压力测试 · 整版恢复 | 2026-12-20 | Mac（macOS 26.5.2）、Windows 测试机（Windows 11 25H2，26200.6899） | [e9c9eedf0](https://github.com/FELIXDAD/betterAfterEffects/commit/e9c9eedf02450ad48530aa42ae62096c6676c690) · 双端本地调试版 | 本机恢复、撤消和重做生效，跨机同步不通过。Mac 两轮主合成层数为 64→6→64→6 和 103→53→103→53，两轮撤消均与操作前逐节点一致，重做均与恢复后相同。Windows 观察第二轮为 108→58→109→59。Windows 自己第二轮为 81→46→83→48，撤消和重做时各多收到两个 Mac 提案图层及其效果。 | [#1242](https://github.com/FELIXDAD/betterAfterEffects/issues/1242) · [#1251](https://github.com/FELIXDAD/betterAfterEffects/issues/1251) |
| 压力测试 · 同步与响应 | 2026-12-20 | Mac（macOS 26.5.2）、Windows 测试机（Windows 11 25H2，26200.6899） | [e9c9eedf0](https://github.com/FELIXDAD/betterAfterEffects/commit/e9c9eedf02450ad48530aa42ae62096c6676c690) · 双端本地调试版 | 不通过。Windows 恢复的图层约 45 秒后才出现在 Mac，另一个提案图层约 61 秒后才出现。两端主程序均未崩溃。Mac 的 2,356 次 MCP 探测最慢 171 毫秒，未直接测窗口响应。Windows 的 17,346 次窗口采样中有两段无响应超过 2 秒。后台压测未检查工具栏颜色和弹窗。 | [#1242](https://github.com/FELIXDAD/betterAfterEffects/issues/1242) · [#1248](https://github.com/FELIXDAD/betterAfterEffects/issues/1248) |
| 压力测试 · 离线工作 | 2026-12-20 | Mac（macOS 26.5.2）、Windows 测试机（Windows 11 25H2，26200.6899） | [e9c9eedf0](https://github.com/FELIXDAD/betterAfterEffects/commit/e9c9eedf02450ad48530aa42ae62096c6676c690) · 双端本地调试版 | 受阻。两端仅用后台 MCP，工具列表没有离线开关，命令批次不识别 `collab.offline`。未操作菜单或断网。 | — |
| 压力测试 · 更新日志 | 2026-12-20 | Mac（macOS 26.5.2）、Windows 测试机（Windows 11 25H2，26200.6899） | [e9c9eedf0](https://github.com/FELIXDAD/betterAfterEffects/commit/e9c9eedf02450ad48530aa42ae62096c6676c690) · 双端本地调试版 | 双方读数相同。开始前有 6 个日志，共 71,463 字节。停写约 31 秒时有 8 个，共 5,086,053 字节。停写约 120 秒时仍为 8 个，仅历史日志增加 615 字节。两份零字节锁文件不计入日志数。 | — |
| 压力测试 · 停写后核对 | 2026-12-20 | Mac（macOS 26.5.2）、Windows 测试机（Windows 11 25H2，26200.6899） | [e9c9eedf0](https://github.com/FELIXDAD/betterAfterEffects/commit/e9c9eedf02450ad48530aa42ae62096c6676c690) · 双端本地调试版 | 不通过。双方停写 30 秒后，主合成在 Mac 有 78 层、61 个效果、142 个键，在 Windows 有 92 层、70 个效果、156 个键。第 0、30、60 帧分别有 45,061、45,699、44,792 个像素不同。120 秒时各端节点仍与首轮相同。Mac 普通读取与绕过缓存读取同一主层日志，有 427,989 字节不同。 | [#1251](https://github.com/FELIXDAD/betterAfterEffects/issues/1251) |
| 压力测试 · 追平后复核 | 2026-12-20 | Mac（macOS 26.5.2）、Windows 测试机（Windows 11 25H2，26200.6899） | [e9c9eedf0](https://github.com/FELIXDAD/betterAfterEffects/commit/e9c9eedf02450ad48530aa42ae62096c6676c690) · 双端本地调试版 | 结构一致，逐像素核对不通过。停写约 144 秒后 Mac 追平。两端 331 个节点逐项相同，21 个合成共 118 层、87 个效果、177 个键，层序、父级及预合成来源一致。Mac 重渲染 640 × 360 的第 0、30、60 帧，仍分别有 1,563、1,584、1,896 个像素与 Windows 不同。RGB 单通道最大差 1，Alpha 相同。两端独立核对结果相同。 | [#1251](https://github.com/FELIXDAD/betterAfterEffects/issues/1251) · [#1252](https://github.com/FELIXDAD/betterAfterEffects/issues/1252) |
