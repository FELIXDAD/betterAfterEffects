# 09 · 实时协同与版本管理

| 项 | 内容 |
|---|---|
| 分支 | `collab/sync` |
| Orca 工作区 | `bae-09-sync` |
| 阶段 | P1 |
| 依赖 | 02 |
| 负责目录 | `crates/bae-sync/` |

## 目标

让多人（以及 Agent）同时编辑同一个工程并实时看到彼此的修改；提供完整的版本管理；不需要服务器也能在 NAS 共享目录上协作。

## 要做

- **同步协议**：以 Sublayer 为单位交换 Loro 增量；交换版本向量、按需拉取缺失部分。传输层抽象成 `Transport`，实现两种：共享目录、WebSocket（服务端在 10）。
- **共享目录模式**：
  - 每个客户端只追加写自己的 `updates/<sublayer>/<client-id>.log`，读取别人的日志后合并。
  - 定期把日志压缩进快照；多个客户端同时压缩时不能互相破坏。
  - 文件监听 + 轮询兜底（SMB 的变更通知不可靠）；断网后重连补齐。
- **在线状态**：用户名、颜色、选中的 Prim、播放头位置、正在使用的工作区；在共享目录模式下也要能用（写心跳文件）。
- **版本**：命名版本（记录所有 Sublayer 的版本向量）、分支与合并、按 Prim 的差异、回滚（以新提交的方式回滚，不改写历史）、查看任意时刻的工程（只读）。
- **建议性锁**：声明"我在改这个合成"，其他人收到提示。
- **语义冲突提示**：两个人在短时间内改同一个关键帧时，以最后写入为准，但在界面上提示并保留历史。

## 对外接口

- `SyncSession`：把 Stage 的 Sublayer 接到某个 Transport。
- `Presence` 数据流、`History` API（列表、差异、恢复、命名、分支）。

## 验收

- 测试：同一进程里模拟 N 个客户端，加入乱序、丢包、延迟，最终所有人的工程完全一致。
- 共享目录模式在模拟的 SMB 延迟（1–3 秒）下正常工作；两台机器经 NAS 实测。
- 1 小时连续编辑后，工程目录体积增长受控（压缩生效）。

## 不做

- Hub 服务端和部署（10）、协同相关的界面（11/12 调用本工作流的 API 来做）。

## 进度

- [x] 在线状态里的“正在编辑”细到图层和属性（2026-12-19，#737 协作盘点第 5 组第 1 条）：`PresenceState` 新增 `editing_props`（`[{path, attr}]`，正在拖、正在输入、刚改过 4 秒内的属性），`editing` 加上这些属性所在的图层。旧版本客户端把新字段留在 `extra` 里原样转发（有测试）。规格 6.1、6.2。
- [x] Hub 的 WebSocket 客户端传输（PR E，feature `hub`）：`HubTransport`，回环延迟中位数 2.9 ms；测试里有基于 `Relay` 的参考 Hub
- [x] 同步协议与 Transport 抽象（PR A，#14 已合并）：`Message` 二进制编码、`SyncSession`、`DocSet`、`Relay`（Hub 端逻辑）、`MemoryTransport`；规格见 `docs/spec/sync.md`
- [x] 共享目录模式（PR B）：`DirTransport`（每客户端追加日志、校验和、撕裂尾部修复、只压缩自己的日志、文件锁、基础快照也作为来源）、`ThreadedTransport`（I/O 放后台线程）、可选 `watch` feature（notify 文件监听 + 轮询兜底）、会话按文档批量导入；模拟 SMB 1–3 秒延迟下收敛；一小时编辑 `updates/` 只有 26 KB
- [x] 清理离开的客户端（spec 4.7）：默认关闭（`inactive_after: None`），用 `DirConfig::RECOMMENDED_INACTIVE_AFTER`（3 天）打开，Hub 给自己的工程目录打开了，应用等 4.8 的 NAS 实测之后再打开；别人的日志在主人离开（超过 `inactive_after` 日志、心跳都没动且锁没人持有）、并且被另一个以快照开头的日志完全包含时删除，两个完全相同的只删 ID 小的；没有容器时让自己的日志接管（向会话要快照）；过期临时文件、离开的客户端的锁文件也清掉；被误删的正在运行的客户端在下一次追加时自己修复（追加后再检查一次长度）；压缩只用包含整个日志的快照覆盖自己的日志，会话导入本轮数据后才回答快照请求
- [x] 在线状态与建议性锁（PR D）：`PresenceState`（用户、颜色、选中、播放头、工作区、`editing` 建议性锁）、心跳 + 接收方时钟判断离线、Hub 转发/新人同步/断线通知、共享目录心跳文件
- [x] 版本（PR C）：命名版本（`History`，同步的 Loro 文档 + `history.loro`）、任意版本的只读视图、按 Prim 的差异（新增/删除/修改/移动，含作者和时间）
- [x] 回滚（PR F）：`History::revert_to` / `history::revert`，以新的撤销单元恢复整个工程、一个工程层或一个 Prim 子树，不改写历史；命令 `version.revert`（`bae_sync::register_commands`）供 Agent 调用
- [x] 差异和回滚按节点身份（G0，分支与合并的前置）：`identity.rs` 的 `NodeIndex`（TreeID → 父节点、原始名、兄弟序号、spec）和 `Matching`（同一 TreeID，加"重建别名"）；`diff` 和 `revert` / `version.revert` 不再按路径匹配 Prim，镜像因并发同名新建而在客户端之间不一致时，两边算出的差异和回滚结果相同；恢复时与留下的同名兄弟冲突用旧节点自己的后缀 `<名字>_<peer>_<counter>`（按重建别名仍对上旧节点，回滚可重复执行）；`Prim` 范围也按节点判断。镜像不一致本身是 bae-model 的问题，已报给 02
- [x] 连接管理（`collab/sync-connection`，epic #737 子任务 3 的引擎部分）：`Connection`（共享目录 / Hub 目标、后台连接、断线按退避重连、401/403/404/ClientId 被占用时停下等用户处理、读写权限、状态栏状态、在线状态、`unknown_docs`、不阻塞的关闭）；Hub 握手响应带 `x-bae-access`；只读时关掉 `SessionConfig::send_data`；`DirTransport::open_read_only`；规格见 spec 第 7 节
- [x] 语义冲突提示（#737 子任务 5 的引擎部分，界面另做）：`ConflictTracker`（`conflicts.rs`，只观察不修改）。在线：按元素（值、表达式、某时间的关键帧）记住自己最近的修改，远端导入覆盖了它报 `Overridden`（含胜出作者、是否真正同时），我们胜出时报较轻的 `Kept`，Prim 被删报 `PrimRemoved`；只解码新到操作里写了相关 map 的部分，大导入不扫描整个工程。离线：`connection_lost` / `caught_up`（`SyncSession::is_caught_up` 判断补齐）给出 `MergeSummary`：保留的、被覆盖的、新建和删除的 Prim 的结果、别人改了什么（按节点身份的 `history::diff`）。Hub 和共享目录都可用。评审后补上：断开前没送出去的修改补齐时照样提示；本地事件晚于导入交给 `observe` 也不漏报；共享目录重连先重读目录再回 `Hello`，补齐分几次 pump 时 `is_caught_up` 不会提前为真；补齐中途又改了东西时 `merged` 不丢别人的修改；别人失败事务的回滚胜出时报告；自己也删了的 Prim 不算被别人删；连续冲突按 `repeat_quiet` 只报一次；空闲检查只比较 frontiers，不随记着的修改数和 peer 数增长。规格见 spec 6.4
- [x] 自动快照引擎（#737 子任务 6，spec 5.5）：检查点种类 `kind: "auto"`（旧客户端看到名为"自动快照 2026-11-27 14:30"的普通命名版本，改名即保留）；`AutoSnapshots::tick`：过了间隔且工程有变化（命名版本也算快照）才做，做了上一个的客户端做下一个、其他人晚半个间隔接手，单调时钟计时，墙钟错误既挡不住也不泛滥，空闲 `tick` 不读历史也不算版本；确定性清理 `Retention`（默认 1 小时全留、1 天内每小时、30 天内每天，按 UTC 切），并发重复按 `prev` 去重，除过期外每次删除都要有更新的快照，多个客户端同时清理不会删光；`history_list` 带 `kind`。首选项和版本历史面板待应用接（已向 11 提请求）
  - 评审后的修正：保留（改名）自动快照另存为新 ID 的命名版本，不会被并发清理删掉；清理时别人的快照按看到以来的单调时间估年龄，墙钟快的机器不会提前删别人的快照；稀疏要求同一时段里更新的快照包含它，离线的两个分支每个时段各留一个；删掉的检查点和"打开时没有检查点的工程"也算已快照，只改层叠顺序也算变化；回滚到自动快照的撤销标签不用中文的兼容名字；`history_list` 默认只列命名版本，`kind` 选 `auto` / `all`。`history.loro` 随做过的快照数增长（约 250 字节/个），压缩列在 spec 5.6
- [ ] 分支与合并
- [x] 多客户端模拟测试：4 个客户端经 Hub、20% 丢包 + 10% 重复 + 乱序延迟，编辑 150 轮后全部收敛；两端直连；Hub 重启后补齐 + 新客户端加入；协作者新建的工程层

### 2026-11-20

- PR A 已合并（#14）。给 02 的请求见 02 任务书"请求"一节：导入性能（增量镜像或批量导入）、记录提交时间、`TreeID` → 路径。02 在 PR E（#17，已合并）里实现了，`Stage` 的 `DocSet::import_batch` 已改用 `Stage::import_updates_batch`（同一轮同一层只重建一次镜像）。
- PR B（共享目录，#22）、PR C（版本，#27）已合并。PR D（在线状态，#34）、PR E（Hub WebSocket 客户端，#37）、PR F（回滚）已提交。还没做：两台机器经 NAS 实测（需要第二台机器）；清理离开的客户端的日志（心跳文件已有，规则见 spec 4.7，待实现）。

### 2026-11-26

- 10 的请求 1–4 已处理（见下面"请求"一节的说明）。
- 评审时发现的老问题：`DirTransport` 某次写日志失败后，后面的追加照样成功，日志里就有了空洞，而目录的 `Hello` 声称没有（记录的版本覆盖它之前的一切），重新挂上的会话不会补写。现在写失败后这个文档不再追加，改为请求快照把日志整个重写（spec 4.3）。
- `Transport::close()`：`ThreadedTransport` 的 `send` 只是排队，`close` 等后台线程交付完，返回还没报告的错误（spec 2.6）。
- 评审后又改了几处：
  - `HubLimits` 改为按有没有进展判断对方是否还在读（积压超过 `max_backlog` 并且 `stall_timeout` 内一个字节都没发出去才断开）。原来按积压总量（约 272 MiB）断开，读得慢的新客户端第一次同步大工程时会被断开，重连后再发同一批，永远同步不完（spec 3.1）。
  - `pump` 开头的定期 `Hello` 发不出去时也先收、先导入；`HubTransport::recv` 写失败时先读完已经收到的消息再报错（spec 2.4、3.1）。
  - 发送时某个文档出错，同一轮的其他文档照样发。原来排在后面的文档已经算作发出却没交给传输层：共享目录里它们的日志会留下空洞（spec 2.4、4.3）。
  - `HubTransport::close` 等对方确认关闭；`ThreadedTransport::close` 会关闭内层传输（原来只等队列交出去，`HubTransport` 缓冲区里剩下的随丢弃一起丢掉，`close` 却返回成功）；`DirTransport::close` 在日志落后时报错（spec 2.6、3.1、4.3）。
  - 快照请求的退避：每次翻倍（原来重写失败时又翻一倍，实际每轮 4 倍），起点不超过 60 秒，每次 `recv` 都检查（原来只在轮询目录时检查，轮询间隔 1 小时就要等 1 小时）。
- 清理离开的客户端的日志已实现（spec 4.7，分支 `collab/sync-log-cleanup`）。还没做：两台机器经 NAS 实测。
- 评审后修正：压缩只用包含整个自己日志的快照覆盖日志，否则追加（重启后第一轮清理就"接管"时，会话还没导入自己日志的记录，旧实现会用从已保存工程导出的快照覆盖日志、丢掉没保存的修改和它所容纳的别人的操作）；会话在本轮导入之后才回答 `SnapshotRequest`；锁探测以读写方式打开（NFS）；时间按服务器时钟；日志摘要增量读取，容器检查不再整个重读；先读离开的客户端的日志。
- 第二轮评审后修正（spec 2.4、4.3、4.7、6.2）：
  - 会话把本轮已经取出的 `SnapshotRequest` 全部回答，收消息出错或某个回答发不出去也一样（原来后面的请求被丢掉，共享目录每次压缩只请求一次，那个日志就不再压缩；修复请求丢了，日志会一直是一条新客户端导入不了的增量）。传输层也不再依赖每个回答都到：日志被删或被换掉后的修复走"写失败之后"的流程（发现的那条增量不单独写，不再追加，按退避重复请求；原来只写这一条增量，日志声称有它没有的操作，会话断开后谁也不补）；压缩请求没有回答时，日志长一倍再请求。
  - 第一次扫描漏掉的自己的日志（列目录出错），在写之前先读回来；读不了就不写。原来下一次追加或压缩会在它上面新建文件，丢掉没保存的修改和它代替被删日志保存的别人的操作。
  - 锁探测改用只读句柄拿共享锁（只要读权限；NFS 上也和排它锁冲突），打不开时记在 `last_error`；`open` 等锁 2 秒（原来 200 毫秒，比经 VPN 删除一个日志时持锁的时间短）；心跳文件的检查放在拿锁之前，持锁期间只看一眼日志、删除。
  - 心跳文件超过一天才删，这个"一天"按服务器时钟算。
  - 两个清理者真正交错的单元测试（原来的集成测试里一个清理者先删完了）。
  - 修了 PR1 和清理分支交叉时漏掉的测试编译错误（`Client::collide`）。
- 写清理的压力测试时发现一个可能属于 02 的问题（还没转给 02）：几个客户端并发创建同名的 Prim 后，两个客户端的 Loro 版本向量完全相同，镜像（`to_trees`）里的命名却不同（一个叫 `shared`，另一个叫 `shared_<peer>_<counter>`），大约每 5 次出现 1 次。猜测和"本地操作增量更新镜像、远端导入整体重建"有关，未确认。同步本身已经收敛，只是看到的路径不同；关掉清理也一样出现。已修：每一步提交后按兄弟顺序重新定名，撤销按节点找 Prim（`docs/spec/sync.md` 5.3），压力测试和多进程测试恢复了同名创建。
- 连接管理（`collab/sync-connection`，叠在 `collab/sync-hub-requests` 上）：`bae_sync::Connection`，应用（11）和 Agent 在持有 Stage 的线程上每帧 `pump`，连接、握手、丢弃断开的链路、关闭都在后台线程（spec 第 7 节）。
  - Hub 拒绝握手改为 `SyncError::HubRefused { status, message }`；握手响应带 `x-bae-access`（`HubTransport::accept_granting` / `access()`），10 的 Hub 已经发送。
  - 只读：会话不发任何文档数据（原来是 `SessionConfig::read_only`，合并 #808 后统一成 dev 的 `SessionConfig::send_data`）；`DirTransport::open_read_only`（`updates/` 不可写的共享目录，什么都不写）。
  - 顺带修了一个老问题：重连后 `reset()` 没有重新发布自己的在线状态，而且 Hub 替断开的连接发"离开"用的序号正好是重连后的下一条，别人要等下一次心跳（5 秒）才重新看到我们。现在 `reset()` 立即重新发布、跳过那个序号、清空旧的在线列表（spec 6.2）。
  - 还发现一个竞争：丢弃或关闭共享目录的连接后立即重新分享同一个目录，旧链路还没放开文件锁，新连接报 `ClientIdInUse`。现在本进程正在放开的链路按"目录 + `ClientId`"登记，连接线程先等它们放开；其他情况这个错误持续 2 秒以上才算要用户处理的失败。
  - 评审后补的（spec 7.2、7.4、7.7）：连接中 `close` 或丢弃时，连接线程做好的链路也在后台线程丢弃；断线后交给链路、对方没确认的修改算 `unsynced`（`SyncSession::forget_unconfirmed`），退出时会提示；Hub 静默 20 秒（`hub_idle_timeout`）算断开；共享目录 I/O 卡住超过 `io_stall` 时交出去的修改算 `unsynced`（`ThreadedTransport::stalled`）；`retry()` 不连接不能用的 URL；`wake` 只在后台线程调用；闹钟不会丢掉之后的唤醒；`Debug` 不打印 URL 里的 `?token=`；Hub 地址解析出多个时逐个尝试、IPv4 优先；`Access` 移到 `transport.rs`。
  - 合并 dev（#782、#783 已合并）：只读打开的 `DirTransport` 不清理（spec 4.5、4.7）：不压缩、不接管、不删任何文件（过期的心跳文件也不删），也不写探测服务器时钟的临时文件（`a_folder_opened_read_only_cleans_nothing_up`）。`SnapshotRequest` 照 #783 在本轮导入之后回答，只读会话不回答；回答的快照和增量一样记为"可能还在路上"（2.4）。`open` 现在自己等锁 2 秒（`lock_client`），所以另一个进程占着同一个 `ClientId` 时，连接管理要大约 4.5 秒（两次各等 2 秒的尝试，中间退避 0.5 秒）才报 `ClientIdInUse`。
  - 合并 dev（#789、#808）：#808 的 `SessionConfig::send_data` 和本分支的 `read_only` 意思相同，只留 `send_data`（已经在 dev 里发布）。`Connection` 在对方只给 `Read` 时关掉它，配置里设成 `false` 的一直不发。不发的数据、被流量控制挡下的文档都没交给传输，不记为"在路上"（`documents_held_back_are_not_on_their_way`）。`ThreadedTransport` 的积压（#808）和本分支的 `stalled()` 合在一个 `Backlog` 里。Hub 握手按权限给上限（`client_limits`）并带 `x-bae-access`；只读令牌的 `Connection` 在 Hub 只读上限 64 KiB、本地改了 256 KiB 时也不被断开。
  - #798 评审跟进 1（spec 7.5）：`DirTransport::open` 报 `PermissionDenied` 不再直接算只读（Windows/SMB 上"等待删除"的锁文件也是这个错误）：再在 `updates/` 里建、删一个探测文件，建不了才只读，建得了就当普通失败重试。只读的共享目录链路每隔 `Backoff::failed_retry` 再探测一次，能写了就重新连接（可写）。
  - #798 评审跟进 2（spec 7.3、7.4）：连接超过 `ConnectionConfig::unresponsive_after`（默认 10 秒）还没在线时，状态是新的 `ConnectionState::Unresponsive { since }`（NAS 卡在打开、扫描或等旧链路放开时不再一直显示"连接中"）；连接线程照样等，闹钟按时唤醒一次。
  - 合并 #808 后的评审跟进（spec 2.4、3.1、4.1、7.4、7.5、7.7、7.8）：`close` 把 `flush` 导出的数据交给关闭线程按 `max_backlog` 发（一次全交给链路时，大工程刚分享就关闭会超过 Hub 链路的 `max_unsent`，关闭失败）；Hub 的连接超过 2 × `hub_timeout` 加 1 秒才算 `Unresponsive`（以前每次超时重试都在 `Offline` 前闪一下）；锁文件连续 3 次被拒而目录能写时改为只读加入，只读链路的定期探测也看锁文件能不能打开（以前只读的锁文件让连接一直离线）；可写打开时删掉自己留下的探测文件（清理默认关闭，以前说"清理会删"不对）；规格 2.4 第 4 步和 3.1 改成：重发由"在路上"记录挡住，流量控制管积压，`a_slow_reader_is_not_flooded_by_its_own_hellos` 要求发出不到 1.25 倍；Hub README 写明握手用 `client_limits`。
  - 合并 dev（#791、#806）（spec 2.4、4.1、4.3、4.5、6.4、7.4、7.5、7.8）：#791 的 `remove_leftovers`（拿到锁才删自己的 `<client-id>.tmp-*`，`updates/**` 和 `presence/`）和本分支的 `remove_own_probes`（只删 `updates/` 下的，不论有没有拿到锁）做的是同一件事，只留前者；写权限探测的文件名（`write_probe_path`）就是它删的那种，单元测试 `our_leftover_probe_files_are_removed_on_open` 覆盖。#806 的 `is_caught_up` / `remote_versions` 改读对方确认过的版本（`confirmed`），不读含"在路上"部分的 `remote`：问的是对方有的我们是否都导入了，两者结果相同（我们发出的本来就在本地版本里），确认过的这份不依赖这一点。断线（`forget_unconfirmed`）之后、下一次 `reset` 之前它还按旧链路回答，所以接在 `Connection` 上时先看 `is_online()`（spec 6.4 写了怎么接，Hub 测试 `the_offline_summary_comes_once_the_new_link_caught_up` 走了一遍断开、两边离线修改、重连补齐、汇总）。共享目录收到会话的 `Hello` 立刻重读目录（#806）对只读打开同样适用。

- 同一台机器上的多进程回环测试（epic #737 子任务 7 第一部分，`collab/sync-multiprocess-tests`）：客户端是测试程序自己再启动一次，不另外发布程序。
  - Hub 模式（`services/bae-hub/tests/multiprocess.rs`）：真实的 `bae-hub` 进程，杀掉后在同一个数据目录和端口重启；客户端进程被杀后用同一个 `ClientId` 从保存的状态或从头重启；一个会断线、会延迟的代理。
  - 共享目录（`crates/bae-sync/tests/multiprocess_dir.rs`）：4 个进程，编辑中途被杀（测试补上写到一半留下的半条记录和压缩临时文件；新进程先等着锁，再杀旧进程），同一个 `ClientId` 重启后继续；目录大小不超过压缩阈值。
  - 默认测试各约 3 秒，长时间测试在 `--ignored` 里。说明见 spec 3.1、4.6。
  - 评审后：子进程每轮合并排队的唤醒、落后时不追赶编辑（原来一轮只取一条消息，机器忙时唤醒堆在父进程的命令前面，命令 30 秒等不到回答，共享目录的长时间测试每次都这样失败）；测试客户端不定期发 `Hello`，`SyncSession::reset` 失效时测试会失败；Hub 被杀后单独靠磁盘恢复、离线保存后重启、截掉半条记录、等锁这几处原来不管实现对不对都能通过，现在分别检查；`bae-hub` 由一个随测试进程退出的子进程启动，测试进程死掉时不再留下 Hub。
  - 测出的问题：进程在压缩（或写在线状态心跳）时写完临时文件、改名之前被杀，临时文件永远留在目录里，每次在这个时候崩溃就多一个（macOS 上压缩的 `F_FULLFSYNC` 慢，这个窗口不小）。现在 `DirTransport::open` 拿到锁之后删除自己的 `<client-id>.tmp-*`（spec 4.3，回归测试 `temporary_files_of_a_dead_session_are_removed`）。Hub 的工程目录用的是同一份代码。
  - 合并 dev（#782、#783）后：`DirTransport::open` 删自己的临时文件，和 4.7 清理按时间删任何人过期的临时文件并存。前者启动时拿到锁就删、不论新旧，只删自己的；后者要等超过 `inactive_after`（默认 3 天），而且要有客户端在清理（上面"永远留在目录里"是 4.7 合并之前的情况）。两者用同一个目录遍历，删掉的都算进 `DirStats::stale_files_removed`；`lock_client` 现在同时告诉 `open` 是否真的拿到了锁。
  - 合并后跑测试时共享目录的多进程测试失败过一次（约 40 次里 2 次）：90 秒内不收敛，所有进程版本相同、没有没发出去的修改，只有一个进程（被杀后先等锁再启动的那个）的指纹不同。就是上面"并发创建同名的 Prim 后镜像里的命名不同"的问题，不是同步出错。现在这个测试和清理的压力测试一样不并发创建同名的 Prim（`random_edit_with(.., false)`），不收敛时的报错里写出各进程的版本是否相同。Hub 的多进程测试本来就不创建同名的 Prim。
  - 同一个测试在 3 个并行跑的压力下还出现过"先等锁再启动的进程重启后没有压缩过"（30 次里 2 次）：它接手的日志的阈值是上次快照的两倍；大概因为合并 dev 后 `open` 遇到锁被占用先重试 2 秒，旧进程多编辑 2 秒，快照更大；机器忙时同样的 900 次编辑合并成更少的字节，到不了阈值。现在重启后的进程一直编辑到压缩过为止再停（同样的压力下 30 次都通过）。

### 2026-11-27（#782、#783 评审的跟进）

- **Hub 内存上限**（spec 2.4、3.1）：
  - 原来 Hub 连接的写缓冲没有上限，只在对方停滞时断开；读得慢的客户端每 5 秒一个 `Hello`，Relay 就把它缺的全部再排一份。
  - 现在 `Transport::backlog()`（默认 0；`HubTransport` 是写缓冲，`ThreadedTransport` 是队列加内层传输，`PeerLink` 转发）配合 `SessionConfig::max_backlog`（默认 16 MiB）做流量控制：积压超过时不发文档数据，清空后从停下的文档接着发；一条消息不管多大，积压低于上限时都能发出去。
  - `HubLimits` 拆出 `max_incoming`（接收上限），新增硬上限 `max_unsent`（默认 528 MiB，超过就断开）。
  - 读得慢的客户端经 Relay 拿 20 MiB 的工程：最多积压约 3 MiB（没有流量控制时 50–60 MiB）。spec 3.1 写明了真实的上限。
  - 和 #798（`Hello` 带确认）互相独立，合起来时各管各的：流量控制管排队多少，确认管不重发还在路上的。
- **清理（spec 4.7）**：每次轮询最多花 `cleanup_budget`（默认 50 ms），一轮可以分几次轮询做完，从停下的地方接着做，日志每次最多读 8 MiB；每轮最多接管 `absorb_per_pass`（默认 1）个文档，避免一次 `pump` 在界面线程上导出几十个快照。
- **更新的格式版本的日志**（spec 4.3）：自己的不改名、不重写、不追加，这个文档什么都不写（`last_error` 说明，`close` 报错）；自己的日志里有读不懂的记录时只追加、不用快照覆盖；别人的照旧不删。
- **清理默认关闭**：Hub 给自己的工程目录打开；应用等 4.8 的 NAS 实测之后再打开。
- 文档：`DirTransport::open` 可能阻塞最多 2 秒（锁被占用时重试），要在后台线程调用（rustdoc、spec 2.6）；压力测试的 `collide: false` 加了 TODO（同名 Prim 的问题已在 #737 上报给 02）。
- 评审这些跟进时又修了：
  - **只读会话**：`SessionConfig::send_data = false` 时不发任何文档数据（增量、快照回答、`flush` 都不发），`Hello`、在线状态、接收照常（spec 2.4 第 5 步）。应用用只读令牌连 Hub 时设它；Hub 对只读连接的接收上限从 1 MiB 改成 16 MiB（10）。
  - **清理卡住**：分块读摘要时，一条坏记录（校验和或长度不对）后面还有 8 MiB 以上，或者大于 8 MiB 的日志文件头用不了（坏的、更新的格式），每次都从同一个地方重读，这一轮清理永远做不完，时间上限为无限时 `poll` 不返回。现在读到这种地方摘要就到此为止、算不完整，和一次读完的结果一样（spec 4.7）。
  - **唤醒**：`ThreadedTransport` 以前只在积压撑过后台线程一整轮时才在清空后叫醒；最常见的"发一个大文档、其余暂停、一轮就写完"反而叫不醒。现在 `backlog()` 报告过大于 0 就记下，清空时叫醒（spec 2.6）。
  - 慢读者测试的发送量上限放宽到 3 倍工程大小：流量控制看不到系统套接字缓冲，缓冲大的平台（Windows、macOS 的自动调整）上正确的代码也会超过原来的 2 倍。
  - Hub 的清理开关和每个连接的 `max_backlog` 加了单元测试（10）。

### 2026-11-27（#789、#791、#798、#806、#808 评审的跟进，`collab/sync-review-followups-2`）

- **冲突提示（#806）**（spec 6.4）：
  - `ConflictTracker::caught_up` 自己先对补齐进来的内容做一次检查，再算汇总，返回 `CaughtUp { notices, summary }`，调用顺序不会再错（以前先汇总后检查时，断开前没送出去的修改漏报冲突）。出错时离线标记保留，这次检查的提示留到下一次检查返回。
  - `cancel_offline()` 和 `ConflictConfig::catch_up_timeout`（默认不超时，从补齐开始、不从断开时算）：补齐一直完不成（导入失败、Loro 挂起缺依赖的操作）时，在线提示不再永远静默。
  - 评审后（`catch_up_timeout`）：补齐到一半链路又断了、应用再次调用 `connection_lost` 时，计时作废，判断"别人的操作到来"也改从这一次断开时的版本算，下一条链路补齐时重新开始。以前保留第一次的计时：Wi-Fi 时断时续之后再离线一小时，重连后的第一次检查就去掉标记，那一小时没有汇总；离线时每帧检查也会在 30 秒后去掉。离线时加进层栈的、带别人历史的工程层也不再开始计时（从第一次看到它的检查算起）。原来的超时测试在离线期间也检查，现在能分出"从补齐开始"和"从第一次检查开始"（`an_interrupted_catch_up_restarts_the_timeout`、`a_layer_added_offline_does_not_start_the_catch_up_timeout`）。
  - 离线合并汇总要导出、导入旧版本快照（每个变了的工程层最多 3 个，加上 `history::diff` 的 2 个），文档写明不要在界面线程上算；`caught_up_detached` / `DetachedMerge` 在调用线程上只做检查、钉住工程（`Stage::snapshot_reader`，只复制句柄），汇总在后台线程上算，结果和在原 Stage 上算的相同。
  - 给 02 的请求（02 任务书"请求"一节）：公开存储布局的名字或解析辅助函数（`ops.rs` 现在是抄的）、明确的回滚标记（现在靠 `rollback: ` 标签前缀）、导入结果带上"有挂起的操作"（可选）。
- **流量控制和清理（#808）**（spec 2.4、2.6、4.3、4.7、7.3）：
  - 自己的日志是更新的格式版本（降级）的文档：`DirTransport::not_written()`，`Transport::notes()`（`LinkNotes { last_error, not_written }`，`ThreadedTransport` 在每次调用内层传输后按 `notes_seq` 复制），`Connection::link_notes()` 给界面显示，这些文档上的修改算作没同步（状态和 `Closing::unsynced`）。Hub 加载工程时打 warn、`/v1/projects` 列出（10）。
  - 会话每次 `pump` 最多回答 `SessionConfig::max_snapshots_per_pump`（默认 2）个快照请求，其余留到之后的 `pump`（不丢、同一个文档只留一个、`reset` 时丢掉）；`Connection` 有没回答的请求时由闹钟立即再唤醒。
  - 评审后：只留会回答的请求（自己有的文档、`send_data`），对方（包括只读的 Hub 客户端）发多少，队列都不超过文档数（以前每轮收 256 个、只回答 2 个，不存在的文档的请求越积越多，去重越来越慢，拖慢工程的整个 Relay 线程）；`flush`（`Connection::close`、Hub 卸载和退出前的 `Relay::flush`）回答所有还在等的请求（以前关闭时最多再回答 2 个，其余丢掉，共享目录没等到修复快照，日志一直落后）。唤醒测试去掉了 `io_stall`、`unresponsive_after` 的闹钟（以前它们每 5、10 秒叫醒一次，去掉修复测试也通过）。Hub 加载时的 warn 由测试在加载线程上抓日志检查（`RelayThread::start`；以前测试只看 `/v1/projects`，去掉加载时的检查也通过）。
  - 文档：50 ms 的清理时间不是硬上限（列目录、stat、删临时文件、锁文件不计时，每次至少读一块）；含读不懂记录的自己的日志永远不压缩，每长到 4 倍就追加一份快照（只在降级后）。
  - Hub 的 `max_backlog_mib = 0` 和其他上限一样拒绝启动（10）。
- **多进程测试（#791）**（spec 3.1）：丢弃 `Proc` 时先关标准输入、给 5 秒自己退出再杀，等 `listening` 超时的 Hub 启动不再留下 Hub 进程（新测试强制走这条路径）；杀 Hub 的测试一直编辑到重连之后再叫停（原来 400 次编辑在忙的机器上可能不够）；同一端口重启时并行测试抢到端口的极小概率写在注释里。默认测试现在 5 个，本机约 2.3 秒（1 个 CPU 约 6 秒）。
- **按节点身份的回滚（#789）**（spec 5.3、5.4）：按 Prim 回滚时父节点已经不在、又不在范围里，报 `SyncError::RevertParentGone`，指出要先回滚的最上层祖先，什么都不改；`version.revert` 的说明写明按范围回滚会连带删掉移出范围的 Prim 下后来新建的子节点（可撤销）；补了规则 (b) 配对手动重建的同名同类型 Prim 的例子和测试。
- **连接管理（#798 跟进 3、4）**（spec 7.5、7.9）：不发 `x-bae-access` 的旧 Hub（0.0.1）在连接线程上再 `GET /v1/status` 查权限，只读令牌也变成 `Read`；接入应用的注意事项（`wake` 不能只接 `request_repaint`、按 `Failure` 显示本地化文字、汇总放到后台线程）写进 spec 7.9 和 11 任务书的请求。
- 体积（#808 的跟进）：`bae-hub` release 单文件（Linux x86_64，glibc）#798 分支 5,347,512 字节 → 本分支 5,363,624 字节，+15.7 KiB。应用经 `bae-agent` 只用到 bae-sync 的版本和 `version.*` 命令（不开 `hub`、`watch`），本分支里能到达的只有 `history.rs`、`commands.rs`、`error.rs` 的改动；连接管理、冲突提示、Hub 客户端都不链接进应用。
- 没做：
  - 应用的 `cargo xtask size`：`apps/bae` 在 Linux 上编译不过（`rfd` 只是 macOS、Windows 上的依赖，`shell/mod.rs` 却直接用它；不是本分支的改动），这里量不了，以 CI full tier 的 "Release size budget"（Windows、macOS）为准。
  - `remove_leftovers` 那一遍列目录并进第一次扫描（#791 的可选项）：会把删除从 `open` 挪到第一次 `recv`，契约、文档和测试都要改，只省一次列目录，而 `open` 本来就在后台线程上。
  - 按范围回滚时把移出范围的后来新建的子节点留在原处：先把它们移出要删的 Prim，可移到哪里都不是它们原来的位置，只写了说明。
- 以后（性能，不急）：每次 `diff` / `revert` 都为整个工程层的两个版本各建一份 `NodeIndex`（`Prim` 范围的回滚也是全量建），开销和以前按路径遍历同一量级。界面要实时显示差异时，缓存当前版本的 `NodeIndex`（按 Loro frontiers 失效）。

### 2026-11-27（一条消息放不下的文档，`collab/sync-too-large`）

- **一条消息放不下的文档**（spec 2.4 第 3 步、2.6、3、3.1、7.3、7.7；移植自 #760）：
  - 原来一个文档的增量超过 Hub 链路的 `max_message`（默认 256 MiB）时，`ThreadedTransport` 把它放进队列，后台线程发送失败，整条链路断开；`Connection` 重连后，会话又导出同一个几百 MiB 的增量、又失败，一直循环，别的文档也同步不了。Hub 一侧也一样：发给某个客户端的工程层太大时，Relay 断开这个客户端。
  - 现在传输层可以说出自己的上限（`Transport::max_message_size()`：`HubTransport` 是发送上限；`ThreadedTransport` 在 `spawn` 时读内层的；`Box`、`PeerLink` 转发）。超过上限时 `send` 直接返回 `SyncError::MessageTooLarge`（文档、大小、上限），什么都不发，链路照常。会话只跳过这个文档：报一次错，不算发出、不算在路上，`unsynced` 和新的 `too_large(docs)` 列出它；其他文档照发，流量控制的轮转照常往下走。
  - 按 #760 的做法记下增量由哪些 peer 的操作组成：只有对方拿到了其中某个 peer 更多的操作，或者 `reset()` 之后，才再试。本地修改、协作者的修改只会让增量变大，不重试。快照回答放不下时，这条链路上不再回答这个文档的快照请求（快照一般只会变大）。`Connection::close` 的 `flush` 也按链路的上限检查，放不下的文档留在 `Closing::unsynced()` 里，关闭结果不因它出错。
  - **握手时说出接收上限**：Hub 的配置比客户端小（`max_message_mib` 配小了、只读连接的 16 MiB）时，原来客户端照发，Hub 断开链路，客户端重连后再发，一直循环。现在握手的请求和响应都带 `x-bae-max-incoming`（`MAX_INCOMING_HEADER`，这一端的 `max_incoming`），`HubTransport` 的发送上限取自己的 `max_message` 和对方说的值中较小的（`peer_max_incoming()`），放不下的文档按上面的规则只跳过。没有这个头、值不对时照旧，新旧版本两个方向都兼容。测试 `each_side_sends_at_most_what_the_other_takes`、`a_client_skips_what_a_hub_with_a_smaller_limit_would_not_take`（去掉这个头时失败：Hub 断开链路）、`peers_that_do_not_say_keep_the_old_limits`（旧 Hub 是直接用的 tungstenite），bae-hub 的 `read_only_connections_cannot_send_large_messages` 跟着改。
  - 审查后补：放不下的文档换成同一个 key 下的新文档时（删掉工程层再新建），原来的记录只看旧文档的 peer，新文档哪怕很小也要等重连才发，`too_large` 还一直列着它。现在记录里也存下当时的本地版本，本地版本不再包含它就当是另一个文档，马上再试；快照的记录也一样；文档从 `docs` 里删掉时记录一起删掉（`a_document_replaced_under_the_same_key_is_sent`）。
  - 审查后补：收的一方原来不知道少了哪个文档。Hub 对新加入的客户端跳过一个放不下的工程层时，只在 Hub 的日志里记一条；客户端的状态是在线、没有未同步，`is_caught_up` 整条链路都为假，等它的离线合并汇总一直不来。现在 `SyncSession::behind(docs)`、`Connection::behind(docs)`（只在在线时）列出对方确认有、本地还没有全的文档，界面在线时可以把列着的显示成"还没收到"（第四轮审查后改了建议，见下）。`is_caught_up` 改为用它；`ConflictTracker` 的 `catch_up_timeout`、`cancel_offline` 的说明里加上这种情况（spec 2.4"补齐"、6.4、7.3；测试 `documents_the_remote_has_more_of_are_listed_while_online`，`tests/too_large.rs` 和 bae-hub 的 `a_document_too_large_for_one_client_does_not_drop_its_link` 检查 `behind`）。
  - #760 里"对方拒收的文档"（`NewerLogVersion`）没有移植：更新的格式版本的日志现在由 `DirTransport::not_written`、`LinkNotes` 处理。
  - 测试（去掉对应的修复时都失败）：`tests/too_large.rs`（移植并补充：另一个文档照常同步、不算在路上、本地修改不重试、快照请求只导出一次）、会话的 `a_document_that_does_not_fit_is_skipped_and_reported_once`、`ThreadedTransport` 的 `a_message_over_the_limit_fails_at_once_and_the_link_goes_on`、`Connection` 的 `a_document_that_does_not_fit_stays_unsynced_and_closing_lists_it`、`tests/hub.rs` 的 `a_document_over_the_message_limit_is_skipped_and_the_link_stays`、bae-hub 的 `a_document_too_large_for_one_client_does_not_drop_its_link`。
  - 第二轮审查后改：每次发送时删掉已不在 `docs` 里的文档的记录，原来对每条记录在文档列表里线性查找，很多文档同时放不下时每次 `pump` 要花"文档数 × 记录数"（文档多 8 倍慢 50 多倍）；现在先建一次集合（`many_documents_that_do_not_fit_do_not_make_pumps_quadratic`，去掉修复时失败）。`MessageTooLarge`、`Transport::max_message_size` 和 spec 2.4 原来说放不下的消息一律只跳过、`pump` 不报错，其实只对文档数据成立：`Hello`、在线状态放不下时 `pump` 当链路出错返回它（`doc` 为空），`Connection` 按退避重连，`Relay` 断开；行为不改，文档写明（第三轮审查后在线状态改为跳过，见下）。`ConnectionOutcome::errors`、`ConnectionStatus::unsynced`、`Closing::unsynced` 的说明补上放不下的文档，spec 7.9 加一条给界面的提示。spec 2.4 里"没有记录时快照导出 21 次"改成 10 次（测试只发 10 个请求；21 是两种记录都去掉时的报错次数）。
  - 第三轮审查（六个角度各查一遍，每条再由两个人分别反驳和追踪代码）后改：
    - **在线状态放不下不再断开**：选中、`editing` 很长而链路收得少（比如 Hub 对只读连接的上限设得很小）时，原来 `pump` 当链路出错返回，`Connection` 重连后又发同一个在线状态，选中不变就一直连不上；Relay 转发别人的在线状态时也会断开收的一方。现在和文档数据一样只跳过：报一次错，心跳不再发，变了再试；Relay 每个发送者报一次（`a_hello_that_does_not_fit_fails_the_pump_and_presence_is_skipped`、`a_presence_that_does_not_fit_is_skipped_by_the_relay`，去掉修复时失败）。只有 `Hello` 放不下仍算链路出错。
    - **共享目录的上限（没有改，记成待办）**：一条日志记录超过 1 GiB 时所有读者都停在那里（当成坏记录），超过 4 GiB 时记录的长度字段放不下、后台线程 panic，这是原来就有的问题。第三轮先给 `DirTransport` 加了 1 GiB 的上限、像 Hub 链路一样跳过，第四轮审查发现跳过不对：共享目录只为压缩、接管和修复要快照，修复用的快照跳过了，日志就一直缺修改，状态还显示已同步；Hub 存盘那边也报不准。所以去掉了，spec 4.2 写成已知问题：要么支持分成几条记录的快照，要么在 `LinkNotes` 里报告一直缺修改的日志，另外设计。第五轮审查发现 Hub 也会遇到（Hub 的工程目录压缩时同样把整个工程层写成一条快照，不受链路 256 MiB 的限制）：一个工程层压缩写的快照（全部历史加当前状态）超过 1 GiB 时，Hub 重启或卸载后再加载时会把自己的日志截掉、这个工程层就没了，超过 4 GiB 时存盘线程 panic，到 5 秒后重开之前整个工程都不存盘，重开后可能很快又 panic。都是原来就有的问题，spec 4.2 和 bae-hub README 照实写了，留给后续的 PR。
    - 文档改正："每个文档、每条链路只报一次"不对：再试（对方从别的途径拿到一部分、文档换了）仍放不下时会再报，快照回答也单独报；现在照实写，并加了"拿到一部分、仍放不下时再试一次、再报一次"的测试。快照回答放不下时不在 `too_large`、`unsynced` 里。`behind` 原来建议"列了一分钟就显示没有收到"，可慢链路上第一次同步大工程本来就要列好几分钟，现在建议按有没有进展判断（spec 2.4"补齐"、7.3）。spec 2.6：`ThreadedTransport::send` 在关闭之后还会返回 `Closed`。spec 3：放不下不断开只说文档数据和在线状态，`Hello` 仍会断开。不认识 `x-bae-max-incoming` 的旧客户端才"每次都被断开"（`send_data`、`read_only_max_incoming` 的说明、spec 2.4 第 5 步）。
    - 测试补强："别的快照请求照常回答"原来先改了那个文档，靠普通增量也能通过，现在数快照导出、看对方确实收到；换文档的测试检查快照记录被删掉；Hub 一侧 `HubTransport::send` 按客户端说的上限检查（原来只测了读出的值）。
  - 第四轮审查（检查第三轮的修复，再按补漏的角度查一遍）后改：
    - 我们的在线状态放不下时，界面原来只能拿到一次报错（变了的仍放不下不再报，放得下了也没有通知），文档却让界面"按状态显示"。现在有 `SyncSession::presence_too_large()`、`Connection::presence_too_large()`，它变化时 `ConnectionStatus::generation` 也变（`a_presence_that_does_not_fit_keeps_the_link_and_is_shown`）。
    - Relay：一个客户端离开时，别的连接对它"在线状态放不下"的记录一起删掉，它回来后再放不下会再报；新连接一上来收到所有人的在线状态这条路也有测试了。`reset()` 清掉标记这一点原来测不出来，测试改成标记还在时重连。
    - 文档：`behind` 不再建议"多久没进展就算没有收到"（`bytes_received` 按整条消息算，一个大工程层传完之前一直不变）；快照"只会变大"改成"一般只会变大"（快照里有当前状态，删掉、覆盖的值会让它变小），并写明快照请求只来自共享目录；`ThreadedTransport::send` 只在内层 `recv` 报了 `Closed`（或 `close()`）之后返回 `Closed`；重连之后会再报一次放不下；spec 2.4、3 里两句挪错了位置的话放回去。
  - 第五轮审查后改：Relay 在一个客户端断开时，即使它的在线状态已经过期（没有"离开"要发），也清掉别的连接对它的记录；重连的测试不再依赖真实时间（新会话的在线状态序号按墙钟起，原来要两次 `join` 之间隔够 10 ms，release 下可能不够），改为先等别人记着的"离开"过期，并加了"先没动静、再断开"的情形。文档：`presence_too_large` 为真时别人看到的是我们最后一次发出去的（旧的选中），过期后才看不到；它变化时 `generation` 也变（spec 7.3）；BAE 客户端不经 Hub 发快照请求，但协议允许、Relay 照常回答；`ThreadedTransport` 的后台线程内层 panic 时也结束；spec 4.2 的已知问题写全（主人重新打开时截掉、读者反复重读、Hub 也会遇到）。
  - 第六轮审查（只查第五轮的修复）：代码没有新问题；已知问题的写法又改了几处（Hub 卸载后再加载也会截掉；普通共享目录里只丢只在这个日志里的内容，Hub 上整个工程层都没了；超过 4 GiB 时 panic 之后到重开之前 Hub 整个工程都不存盘，重开后可能马上又 panic）。
  - 第七轮审查（只查第六轮改的文档）：问题的条件改成"一条记录超过 1 GiB"（压缩写的快照是全部历史加当前状态，历史还不到 1 GiB 时就可能超过），"整个工程都不存盘"改成只在 panic 到重开之间。

### 2026-11-28（写的一方守 1 GiB 的记录上限，`collab/dir-record-limit`）

- **共享目录不再写超过 1 GiB 的记录**（spec 4.2、4.3；三步方案的第一步，"安全底线"）：
  - `encode_record` 先比长度，超过就返回错误，不复制，也不 panic。以前超过 4 GiB 时 `expect` 直接 panic，1 GiB 到 4 GiB 之间照样写成一条读者读不了的记录。上限是 `DirConfig::record_limit`（`#[doc(hidden)]`，默认 1 GiB，只给测试调小）。
  - 超过上限的增量不写，按写失败之后处理：立即向会话要快照（`DirStats::oversized_updates`）。
  - 超过上限的快照不写，也不返回错误（返回错误会断开链路，Hub 每 5 秒重开一次存盘链路）。修复用的：这个文档进入 `TooLarge`，不再要快照，之后的增量不写，`close()` 返回错误；放得下的快照来了照样写。压缩、接管用的：日志完整，照常追加，不再为压缩、接管要快照，作为 `not_compacted` 报告。这个版本还不能把快照分成几条记录。
  - 在线状态超过上限：不写，记在 `last_error` 里，返回成功。
  - `LinkNotes::not_written` 带上原因（`NotWritten`：`NewerFormat`、`TooLarge`、`Rewriting`），新增 `not_compacted`。这几个列表有文档进出时 `notes_seq` 都变，`ThreadedTransport` 才会复制。顺带修了原来就有的问题：日志在等快照重写时（被删、被截短、被换掉之后），会话已经把发出的修改算作送达，状态显示已同步；现在列为 `Rewriting`，`Connection` 算作没同步，`Closing` 也列出它。
  - 测试（`record_limit` 调成 64 KiB，去掉对应的修复时都失败）：`dir.rs` 的 6 个单元测试（增量太大、修复快照太大、压缩快照太大、接管快照太大、`encode_record` 和在线状态、正好等于上限的快照照旧写成一条记录）、`tests/shared_dir.rs` 的 `what_a_threaded_folder_link_does_not_write_reaches_its_notes`、`tests/connection.rs` 的 `a_log_that_cannot_be_written_yet_is_unsynced`、Hub 的 `a_change_over_the_store_record_limit_is_reported_not_saved`。
  - 还没做（之后的 PR）：把太大的快照分成几条记录；旧版本写下的超过 1 GiB 的记录（读者仍停在那里，主人下次打开时仍截掉，spec 4.2 的已知问题）；流式读。
  - 审查后改：
    - 日志落后（`Rewriting` 或 `TooLarge`）之后，同一个 ID 的新版本把它换成新格式的日志（锁不起作用时）：`found_newer` 原来清掉这两个状态，却没记下"发过的修改没写"，`close()` 就返回成功了。现在仍返回错误（`edits_missing_from_a_log_found_newer_still_fail_the_close`）。
    - 补了测试：`TooLarge` 的文档不为接管要快照；一个文档只按一个原因列出（`a_departed_log_of_a_too_large_document_is_not_taken_over`、`a_document_is_listed_for_one_reason_at_a_time`）。去掉对应的那一行都失败。
    - 新增 `Relay::close_peer_with_notes`：关闭一个对方，并返回它关闭之后的 notes。`ThreadedTransport` 的最后几次写在关闭时才做，之前读的 notes 里没有它们的结果；Hub 卸载时按这个报告没保存的文档（10 的进度）。
    - 文档：`not_compacted` 原来说"这条链路上一直保留""不再要快照"，其实修复照样要快照，写进放得下的快照就清除；"超过时什么都不复制"只对增量和快照成立；`Rewriting` 以前并非什么都不报告（`close()` 会报错）；原因说明里"一次修改超过上限"改成"增量"。
    - **对 11 的请求**：11 任务书"请求"一节里 09 留的第 2 条说 `link_notes().not_written` 不为空时提示"请用新版本打开"，那是按原因区分之前写的。现在要按 `NotWritten` 的原因提示（spec 7.9：`NewerFormat` 提示用新版本打开，`TooLarge` 提示工程层太大、存不进共享目录，`Rewriting` 不单独提示；文档是 `@history` 时按同样的原因提示，把"工程层"换成"版本历史"；`not_compacted` 只是提示，修改照常保存，不能说存不进去；`NotWritten` 是 `#[non_exhaustive]`，`match` 要有兜底分支）。11 的任务书不归 09 管，这里没改。
  - 第二轮审查后改：
    - 日志被同一个 ID 的新版本换成新格式之后，修复用的快照又超过上限：原来列为 `TooLarge`，这条链路上再没人看那个文件，真正的原因（要用新版本打开）一直不报告。现在 `snapshot_too_large` 先看一眼文件头，是新版本的就列为 `NewerFormat`，`close()` 仍返回错误（`a_repair_snapshot_over_the_limit_still_finds_a_newer_log`）。
    - 补了测试：只改列表、不设 `last_error` 的变化（日志被删之后的 `Rewriting`，放得下的快照清掉 `TooLarge` 或 `not_compacted`）也让 `notes_seq` 变，经 `ThreadedTransport` 也传到它的 notes；`TooLarge` 的文档又来一份超过上限的快照；`not_compacted` 的文档修复用的快照也放不下。去掉对应的那一行都失败。删了不可能失败的断言（`notes()` 和它所依据的列表比，等到复制之后再比 `notes_seq`）。`dir.rs` 测试里的 `largest_record` 只读日志和在线状态文件：Windows 上锁文件整个被锁住，别的句柄读不了。
    - 文档：`LinkNotes::not_compacted` 写清离开列表的几种情况；`Connection::link_notes` 补回"新格式、发过修改的文档关闭也失败"；`Closing::try_result` 写清共享目录关闭的错误和成功各说明什么。spec 4.2、4.3 补了已知问题和代价：Loro 导不出的快照（操作历史或当前状态超过 4 GiB），文档一直是 `Rewriting`，最长每 60 秒导出一遍再失败；`TooLarge` 的文档之后每有新文档，会话都把它缺的整段增量再导出一遍。
  - 第三轮审查后改：
    - **放不下的压缩、接管快照会丢修改**：会话回答快照请求时导出整个文档，并把快照的版本算作送达；两次 `pump` 之间的修改（共享目录的 `min_send_interval` 300 ms，Hub 存盘也是）只随快照送出。快照超过上限不写时，这些修改不在任何文件里，下一条增量却声称有它们，读的一方停在那里，`close()` 照样成功。现在会话回答快照请求之前先把这个文档还没发的修改作为增量发出（`a_snapshot_answer_goes_after_the_documents_unsent_ops`，`tests/shared_dir.rs` 的 `edits_made_before_a_compaction_snapshot_over_the_limit_are_not_lost`：30 次修改、每次修改后 `pump` 一次，以前第二个客户端只读到前 5 次）。`DirTransport` 另加一道保险：放不下的压缩、接管快照带着目录没有的修改时，按写失败处理（`Rewriting`，修复用的也放不下就是 `TooLarge`，`close()` 失败），不再当作日志完整（`a_snapshot_over_the_limit_with_edits_in_no_file_rewrites_the_log`）。`a_departed_log_is_not_taken_over_with_a_snapshot_over_the_limit` 原来先丢掉 v2 的快照、再手动补发 v1→v2 的增量，真正的会话不会这样做，改成快照只含目录已有的。
    - `Connection` 原来只要状态是未同步就每 `min_send_interval`（共享目录 300 ms）唤醒一次应用：链路一直不写某个文档时（`TooLarge`，或者 Loro 导不出快照、一直 `Rewriting`），整条链路期间每 300 ms 唤醒、`pump` 一次，其实什么都没推迟。现在只在会话推迟了修改时才这样唤醒（`a_document_that_cannot_be_written_does_not_keep_waking_the_app`：第五轮起关掉定时器，3 秒里最多唤醒 3 次，以前约 10 次）。为了链路的 notes 变了（开始重写、重写完、写不进去）时状态照样马上变，`ThreadedTransport` 的 I/O 线程在 notes 变了的那一轮结束时也调用 `on_receive`（`changed_notes_wake_the_stage_thread`）。11 把 `wake` 接到"请求重画"上的话，notes 变化时会多一次重画。
    - 文档：`DirTransport::close` 原来说下一个会话会把缺的修改写进去；增量超过上限之后缺的就是那段增量本身，新链路通常也以 `TooLarge` 结束，现在照实写。spec 4.2 那段"以前写的一方不检查"在 Markdown 里被并进了"在线状态"那一条，加了空行。spec 3、4.5 的摘要跟上（`close_peer_with_notes`，超过上限的不写）。
    - 不改：`DirTransport` 删日志、截短之后修复时仍不设 `last_error`（`what_a_threaded_folder_link_does_not_write_reaches_its_notes` 靠它检查只改列表的变化也让 `notes_seq` 变）；Hub 那边改成只在 `last_error` 说的是列出的文档时才带上（10 的进度）。
  - 第四轮审查后改：
    - 第三轮加的 notes 唤醒按 `notes_seq` 算：共享目录里有一个一直读不了的日志时，每次轮询都把同一个错误再设一遍，`notes_seq` 每次都变，空闲的应用每次轮询（默认每秒）被叫醒一次。现在 `ThreadedTransport` 比较 notes 本身，没变就不复制、不叫醒，自己的 `notes_seq` 也不变；同一个测试也覆盖了在 `recv` 里变的 notes（`notes_changed_in_a_receive_wake_once_and_the_same_notes_never`；以前只测了 `send` 里变的）。不改 `DirTransport::set_error`：快照太大的几处靠它让 `notes_seq` 变。
    - 第三轮把定时唤醒限在会话推迟的修改之后，卡住的共享目录链路恢复时没人叫醒应用：交出去的修改在卡住期间显示为未同步，I/O 回来以后要等下一次心跳（最多 5 秒）才恢复（以前每 300 ms 看一次）。现在 `Connection` 用 `ThreadedTransport::stuck(io_stall)` 判断卡住，它让 I/O 线程在这次卡住结束的那一轮叫醒应用，卡住期间不定时唤醒（`the_end_of_a_stall_wakes_the_app`：只在被叫醒时 `pump`，心跳一小时，卡住结束后被叫醒、恢复；以前等不到）。
    - 会话回答快照请求之前先发的那条增量（第三轮加的）可能让日志超过压缩阈值、甚至长一倍，共享目录就再要一次快照，会话又导出一整份（超过上限的快照白导出一遍）。现在请求之后的第一条增量不为压缩要快照，"长了一倍"从它之后算（压缩和接管都测了，`the_update_sent_before_a_snapshot_answer_asks_for_no_other`；`a_lost_compaction_request_is_asked_again_once_the_log_doubled` 跟着改：丢了的请求从那条增量之后长一倍再要）。
    - `DirTransport::close` 为没写的修改返回的错误改成 `SyncError::not_written` 构造的，`SyncError::is_not_written()` 能把它和读写失败分开（文字不变）。Hub 卸载时据此区分最后一次写失败（磁盘）和存盘链路不写的修改（10 的进度）。
    - 补了测试：回答快照之前发的增量失败（不是因为太大）时返回那个错误、不再发这个文档的快照（`a_failed_update_before_a_snapshot_answer_is_returned_without_the_snapshot`）。
    - 文档：`ConnectionConfig::wake`、spec 7.2 和 7.9 列全叫醒的时机（notes 变了、显示过的卡住结束）；`Closing::unsynced` 和 spec 7.7 写清它按调用 `close()` 时的 notes 算，关闭线程最后几次写才没写进去的只在关闭的错误里。
    - 之后只改了测试（忙的机器上偶尔失败）：记录上限的几个测试数修复请求时直接看队列（`queued_requests`），不再 `recv`，免得把 100 ms 后的再次请求也数进去，最后过 800 ms 再看一次；`a_document_that_cannot_be_written_does_not_keep_waking_the_app` 关掉在线状态心跳和定期全读，只要求 3 秒里最多唤醒 3 次（和空闲时比的话，两段时间里机器各有多忙决定了结果）；`the_end_of_a_stall_wakes_the_app` 去掉"2 秒内恢复"，等唤醒的期限放到 30 秒，它只限制忙的机器多久送到一次唤醒（大约三分之一的失败其实是下面第五轮修的闹钟问题）。Hub 的测试见 10 的进度。
  - 第五轮审查后改：
    - 增量超过上限之后（或者放不下的压缩、接管快照带着目录没有的修改之后）要修复用的快照，原来按写失败的退避再要：应用里 1 秒后就再要，而这份快照至少和那段增量一样大，1 GiB 时导出要好几秒（在界面线程上），第一份回答还没到，第二份就又导出一遍、白白丢掉，界面卡两三次。现在这种情况下 60 秒后才再要（`a_repair_after_a_record_too_large_is_not_asked_for_again_soon`）。
    - 目录处理会话的 `Hello` 时就回答，排在它后面的写还没做；会话把回答当作全部，把这些修改合在一起重发。合起来超过上限时，原来日志明明什么都不缺，也去重写（`Rewriting`，快照也放不下就 `TooLarge`，之后这条链路上的修改都不写）。现在只有日志已经有的操作的超过上限的增量直接丢掉（`an_update_over_the_limit_the_log_already_holds_is_not_rewritten`；`tests/shared_dir.rs` 的 `what_a_threaded_folder_link_does_not_write_reaches_its_notes` 跟着改成每条太大的增量都带新的修改）。重发里还有新修改、合起来超过上限的仍会重写，spec 4.3 写成已知问题：要目录的回答说明它回答的是哪个 `Hello`，会话才能把之后发的算作在路上，改的是会话的协议，留给之后的 PR。
    - `Connection::pump` 问过 `stuck` 之后、`schedule` 读 `stalled()` 之前才到 `io_stall` 的卡住，原来既不显示为卡住，也不定闹钟（只在还没到 `io_stall` 时定），要等下一次心跳；闹钟还从 `pump` 开始时算，早了一次 `pump` 的时间，下一次 `pump` 正好落在边界上。`the_end_of_a_stall_wakes_the_app` 在忙的机器上大约三分之一失败就是这个。现在闹钟定在消息开始等的时刻加 `io_stall`（`a_stall_that_reaches_io_stall_during_a_pump_wakes_the_app`；那个测试加 6 个忙循环跑 30 次都过）。
    - `ThreadedTransport` 的 I/O 线程原来在一轮结束时才为卡住结束、发送改变了 notes 叫醒应用，在这一轮的读之后：卡住之后第一次读马上轮询共享目录，刚恢复的共享目录可能又要好一会儿。现在这一轮的发送都交出去之后就叫醒，读之前（`what_the_sends_changed_wakes_before_the_next_read`）。
    - 写新日志时（压缩、修复）才发现自己的日志被新版本换成了新格式的：原来 `send` 返回一个普通的 I/O 错误，`ThreadedTransport` 的链路因此断开，关闭时也先返回它，Hub 卸载时就当成数据目录写不进去。现在和一开始就发现时一样不返回错误，关闭返回没写的错误（`a_newer_log_a_write_finds_is_not_a_failed_write`；`a_newer_log_that_appears_underneath_us_is_not_replaced` 和 `a_document_is_listed_for_one_reason_at_a_time` 跟着改）。
    - 补了测试：日志之前什么都不缺、写新日志时才发现新格式的，`close()` 也失败（`a_document_is_listed_for_one_reason_at_a_time`；第一轮改了 `found_newer` 之后，`write_fresh` 自己的那一行去掉也没有测试失败）。
    - 文档：`Closing::unsynced`、`DirTransport::close`、spec 7.7 写清关闭的错误说的是哪一个没写的日志（有写失败时是它的，否则按文档 ID 顺序，可能是已经列出的文档）；`SyncError::is_not_written` 写清只有 `ThreadedTransport` 的 `close` 返回它遇到的第一个错误；`ThreadedTransport::stuck` 和 spec 2.6 写清没有消息在等时总是假；spec 4.7 写清为接管要快照之后的第一条增量算作为压缩要过；spec 4.2 补上降级的问题（旧版本把不压缩的日志压缩成超过 1 GiB 的一条记录，之后截掉）；spec 里描述这个 PR 中间状态的"以前"去掉了。
  - 第六轮审查后改：
    - 压缩用的快照放不下（`not_compacted`）的文档，日志之后因为别的原因落后（被删、被截短、被换掉）时，修复用的快照原来按写失败的退避再要（应用里没有回答时在第一次之后 1 秒、2 秒、4 秒……），而这份快照不会比压缩用的小，第一份回答之前再要的每个请求都是又一次超过上限的白导出。现在立即要一次，之后每 60 秒一次，和增量超过上限之后一样（`a_not_compacted_log_that_falls_behind_is_not_asked_for_again_soon`）。`fell_behind` 直接带上怎么再要（`Repair`），不再由 `large_repair` 事后改。
    - 为压缩或接管要过快照之后，会话回答之前先发的那条增量超过上限时，原来立即要修复用的快照；紧跟着的回答已经重写了日志（或者放不下、成了 `TooLarge`），这个请求还在队列里，会话又导出一整份（放得下时日志又重写一遍）。现在这时不立即要，回答没来时 60 秒后再要（`an_update_over_the_limit_before_a_snapshot_answer_asks_for_no_other`；`a_repair_after_a_record_too_large_is_not_asked_for_again_soon` 的增量那一种跟着改成没有在等的回答）。
    - 补了测试：60 秒到了再要之后，下一次也等 60 秒（`a_repair_after_a_record_too_large_is_not_asked_for_again_soon`；这个间隔来自 `fell_behind` 新建条目时的 `first`，`rerequest_behind` 翻倍后也不超过 60 秒；原来 `large_repair` 里设 60 秒的那一行去掉也没有测试失败）；卡住的链路一直卡着时不反复唤醒应用（`the_end_of_a_stall_wakes_the_app` 数了唤醒次数；去掉 `due > now` 时半秒里唤醒一万多次，原来没有测试失败）；第一次写某个文档的增量时才发现新格式的日志，`send` 不报错、`close()` 返回没写的错误（`a_newer_log_the_first_update_finds_is_not_a_failed_write`，靠 `write_fresh` 里新加的测试接缝；原来只测了快照）。
    - 文档：`DirConfig::record_limit`、`DirStats::oversized_updates` 写清只有日志已经有的操作的超过上限的增量直接丢掉、不计数；spec 7.3、7.9 和上面对 11 的请求补上 `not_written`、`not_compacted` 里也可能有 `@history`，不是工程层（当时写成不论原因都显示"版本历史太大"，第七轮改成按原因提示）。
  - 第七轮审查后改：
    - 为接管要快照的文档自己还没有日志时（只有离开的客户端写过它），"回答紧跟着来"原来记在自己的日志上，没有日志就记不下：回答之前先发的那条增量超过上限时立即要修复用的快照，会话又导出一整份。现在记在传输层上（`awaited`），没有日志也记得（`an_update_over_the_limit_before_a_takeover_answer_asks_for_no_other`）。
    - 日志正在重写的文档，清理不再为接管要快照：修复用的快照已经要了（或者紧跟着就来），它包含会话有的一切，同样能接管；原来清理再要一次，会话多导出一整份（日志因为超过上限的增量或快照而重写时，这一份多半也超过上限）（`a_log_being_rewritten_asks_to_take_no_departed_log_over`）。
    - 显示过的卡住结束时，卡住期间又排进来了消息（卡到显示出来时一般至少有一次在线状态心跳）的话，I/O 线程把交出第一条当作新的等待开始，不叫醒应用，要等下一轮交出其余的，那已经在卡住之后第一次读之后。现在交出一条消息就算这次卡住结束（`what_the_sends_changed_wakes_before_the_next_read` 加了这种情况）。
    - 补了测试：快照回答到了就不再等它（压缩用的快照放不下之后，增量超过上限立即要修复用的快照，`a_document_is_listed_for_one_reason_at_a_time`；去掉清掉等待的那一行原来没有测试失败）。
    - `fell_behind` 里第六轮留下、再也走不到的一段（`Large`、`Awaited` 遇上已经在等重写的条目）删掉，改成 `debug_assert`。
    - 文档：spec 4.3 原来说目录回答之前的重发只在 `hello_interval` 为 `None` 时发生，其实是因为目录的 `Hello` 不带 `ack`，与 `hello_interval` 无关；spec 7.3、7.9 和上面对 11 的请求原来让 `@history` 不论原因都显示"版本历史太大"，`not_compacted` 里的也说存不进去，现在按原因提示，`not_compacted` 说修改照常保存；spec 2.6 和 `ThreadedTransport` 的说明写清卡住结束是又交出一条消息；spec 4.7 写清正在重写的不接管；`NotWritten::Rewriting` 的说明重新换行。Hub 的见 10 的进度。
  - 第八轮审查后改（只改了测试和文档）：
    - `what_the_sends_changed_wakes_before_the_next_read` 里卡住期间又排进一条消息的情形，原来靠卡住 20 ms 来保证 I/O 线程已经在发第一条；I/O 线程这段时间一直没轮到 CPU 的话（CPU 配额受限的 CI 上会这样），两条进了同一轮，测试 10 秒后失败。现在测试用的传输告诉测试它开始发了，测试等到这一刻才排第二条。测试还检查卡住结束只叫醒一次：交出消息时不清掉"显示过卡住"的标记的话，之后每次交出都叫醒应用，原来没有测试失败。
    - 文档：`DirTransport::awaited`、`oversized` 的注释和 spec 4.3、4.7 原来说"要快照之后的第一条增量"结束等待，其实是第一条写进去、或者带着日志没有的操作而超过上限的增量；只有已有操作被丢掉的重发、日志正在重写时照收不写的、写失败的都不算。`OwnLog::snapshot_requested` 补上为接管要快照之后的第一条增量也移动它。`Behind` 的注释原来说第一个请求立即发、之后退避，现在指向 `Repair`（等着回答时 60 秒后才要，快照太大时每 60 秒一次）。spec 7.2 原来说卡住结束以前要等下一次心跳：那是 Hub 链路，共享目录链路以前只要未同步就每 300 ms 唤醒一次；`Connection::held_back` 和 spec 7.2 补上流量控制推迟的修改也每 `min_send_interval` 唤醒一次。spec 4.3 写清新链路上为接管要快照要等那些客户端算作离开（4.7）。
  - 第九轮审查后改（只改了文档）：
    - 修复用的快照什么时候再要：`Repair::Soon` 的注释和 spec 4.3 原来说第一次之后隔一个轮询间隔再要、之后每次翻倍；其实没有回答时第二次和第一次等的一样长（第一次之后 1、2、4、8……个轮询间隔），只有每次回答都来了、重写又失败时才每次翻倍（从失败起等）。现在两种都写清；三个测试的注释和上面第六轮那条说的是没有回答时，原来写成 1、3、7。
    - spec 4.2 的摘要原来说超过上限的增量都像写失败之后一样要快照重写；现在写清只有日志已有操作的丢掉，修复用的快照没有回答时 60 秒后才再要，回答紧跟着来时不立即要。
    - `Connection::held_back` 和 spec 7.2 原来说流量控制推迟的修改每 `min_send_interval` 唤醒一次；只有共享目录链路（`min_send_interval` 不为 0）这样，Hub 链路等 I/O 线程在积压降到 0 时唤醒、收到消息，或者下一次 `Hello` 和心跳。
    - spec 4.3 原来说新链路上为接管要快照是在第一轮清理；那只是最早，每轮最多接管一个文档（按文档 ID 的顺序），一轮要先读完离开的客户端的日志、可能分好几次轮询，链路关闭时没做完的一轮作废。spec 4.7 补上一轮没做完时链路关闭就作废；接管那一条原来说日志正在重写时再要的那份多半超过上限，只有因为超过上限的增量或快照而重写时才是这样。
  - 第十轮审查后改：
    - 清理跳过正在重写的文档时，`absorbed` 不动、不占这一轮的接管名额，原来没有测试：把这个判断挪到记下 `absorbed` 或者名额之后，所有测试照样通过。现在两个测试分别检查修复用的快照没有包含离开的日志时之后的轮次照样要（`a_departed_log_skipped_during_a_rewrite_is_asked_for_later`），和跳过的文档后面的文档这一轮就要（`a_log_being_rewritten_leaves_the_takeover_to_the_next_document`）；两种挪法各让至少一个失败。
    - 文档：`Behind` 的注释还留着第九轮改掉的说法（写失败之后"从轮询间隔起翻倍"），现在只指向 `Repair`，字段补上说明；`Repair::Awaited` 补上之后每 60 秒一次。spec 4.3、4.7 原来说接管"按文档的顺序"，现在写清是文档 ID 的顺序（字符串顺序，不是层叠顺序）。spec 4.7 原来只说链路关闭时没做完的一轮作废：现在写清已经做完的文档不受影响，而一条链路上读不完某个文档的日志的话，它和排在后面的文档一直清理不了。Hub 的见 10 的进度。
    - 文档：第三轮让快照回答先把这个文档对方缺的修改作为一条增量发出，这条增量和快照一样不受流量控制，被流量控制推迟的修改也在里面，所以一次回答可能是两条消息。`SessionConfig::max_backlog`、`HubLimits::max_unsent` 和 `max_unsent_for`、spec 2.4 第 4 步和 3.1 原来按一次回答一条消息说（"留出一条快照回答"），现在写清：被暂停的连接上对方要一次快照就可能超过 Hub 默认的 `max_unsent`、被断开。BAE 客户端不向 Hub 要快照，只有别的客户端会这样；不改代码：让这条增量等流量控制的话，共享目录不写的快照就又会带着没在任何文件里的修改（第三轮修的问题），整个回答等流量控制则要改会话的协议行为。

### 2026-12-18 协作功能合并

合并 #864、#865 和 #901。桌面端恢复在线时要求共享目录仍有 `updates/`。在线时若收取尚未完成，工具栏会提示等待 Hub 发送修改。超出 Hub 消息或共享目录记录上限的本地修改会单独提示，避免和需要新版 BAE 的情况混淆。接收方无法判断是传输慢还是 Hub 跳过了文档，超大消息分块仍待实现。

### 2026-12-19 两条偶尔失败的测试（`sync/steady-lost-link-test`）

- `edits_a_lost_link_did_not_confirm_stay_unsynced`（macOS 的 CI 失败过一次）：测试在"还没 `pump` 就关闭"那一轮等"挂断之后应用被叫醒一次"，叫醒也可能来自刚交出去的修改离开队列、或者假 Hub 晚到的消息，这时链路还没发现断开，`close` 不列没确认的修改。本机加负载 300 次失败 1～4 次。产品代码没有问题（spec 7.7 第 3 步）：这时关闭的结果是错误。现在这一轮断言关闭的结果是错误；"I/O 线程已经报告断开、还没 `pump` 取到时 `close` 照样列出"挪到单元测试 `close_lists_edits_a_lost_link_reported_before_any_pump_saw_it`，等的是 I/O 线程读到错误之后的第一次唤醒，是确定的。假 Hub 挂断改成不发关闭帧（像崩溃那样）：原来挂断时发关闭帧，挂断后马上关闭的话 300 次里 83 次关闭成功。这是 Hub 自己关闭连接和我们关闭同时发生时的一个真实空档，记在 spec 7.10（后来由 `sync/hub-reads-before-closing` 做完，见 spec 3、3.1）。
- `a_stall_that_reaches_io_stall_during_a_pump_wakes_the_app`（机器忙时偶尔失败）：卡住原来由交出修改的那次 `pump` 开始，这次 `pump` 被挂起 200 ms 以上就自己看到了卡住。现在卡住由测试自己往链路里放一条消息开始，直到闹钟都没有 `pump`；心跳、"连接没响应"的闹钟设成一小时，`min_send_interval` 为 0，叫醒只能来自要测的那个闹钟。

### 2026-12-19 停止共享、另存为、退出不丢修改（`collab/no-lost-edits`，#737 A–D、F、G、J，#892 第 1、2 条）

- 应用里关闭的每条链路都由 `Document` 保留到关完（`document/links.rs`），不再丢掉。关闭出错时提示用户；如果是当前项目自己的链路，项目变成“未保存”，直到再保存一次。
- 链路关闭后按 `Closing::unsynced()` 判断：没送到的工程层让项目保持未保存，没送到的 `@history` 让版本保持未保存，两者分开判断。离线时做的修改在停止共享后也还是未保存。
- 共享目录里的项目另存到别处（另存为、递增保存、另存为 `.aep`、覆盖别的项目）以后离开共享：旧链路关闭，之后的修改只进新位置。Hub 上的项目和存回原文件夹不受影响。
- 另存为不能替换共享过的文件夹（有 `updates/` 的），保存面板或脚本已经确认“替换”也一样。
- 共享项目在退出、关闭、打开、新建之前先关闭链路，最多等 5 秒（退出时所有链路共用这一个期限）。还有修改可能没送到、或者链路还在写时，问“另存为 / 不保存 / 取消”；取消后链路重新连上。退出时别的项目的链路还在写，问“仍然退出 / 取消”。
- 新加 `crates/bae-shell/src/sharing_safety.rs`：验收测试和相关的测试。

### 2026-12-19 只读的共享成员不能改项目（`collab/read-only-members`，#737 E，#892 第 4 条）

- 链路的权限是 `Read` 时（Hub 的只读令牌、写不了的共享文件夹），应用按 spec 7.5 禁止修改：
  - 命令在全部拒绝写入的事务里运行（`transact_guarded`）。只读的命令和只看不改的脚本照常运行；要写的命令返回 `Outcome::ReadOnly`，状态栏说明原因。撤销、重做直接拒绝。
  - 命名版本和分支不能新建、重命名、删除、恢复、合并。查看版本、切换分支照常。
  - 不做自动快照。
  - MCP agent 也改不了：`bae-agent` 的 `UserSide` 加了 `read_only`（接口改动），编辑、撤销、重做、保存版本都会被拒。
- 离线工作、重新连接时沿用上一次知道的权限；`Unknown` 按 spec 算可写。
- 新加 `crates/bae-shell/src/sharing_read_only.rs`，`agent_host` 里加了 agent 的测试。

### 2026-12-19 旧 Hub 不发分支时的状态；分支第一次传输（`sync/old-hub-branch-status`）

- 对方是 v0.1.x 的 Hub（协议 1）时，会话从不发分支文档，`SyncSession::unsynced` 却拿分支自己的键去比，这样的 Hub 永远没有它：工程里只要有分支（改没改过），状态一直是"正在同步"，应用每次关闭都当作有没保存的修改。现在对这样的对方，分支文档和对方手里同一工程层的主线文档比：分支用自己的 peer 写，改过的分支照样算没同步（修改只在本机），没改过的、合并进主线之后的，主线同步了就不算。新增 `SyncSession::withholds_branches()`、`ConnectionStatus::branches_withheld`（界面提示 Hub 太旧，11 另做）；`Connection` 不再为这些分支的修改定 `min_send_interval` 的闹钟。
- 写明分支第一次传给 Hub、写进共享目录时带着基点之前的全部历史：历史超过链路上限的工程层，主线照常同步，分支一建就同步不了（Hub：跳过、`too_large`；共享目录：`TooLarge`、关闭报错）。行为没改，加了测试；只传基点之后的操作、不重复存历史记在 spec 5.7"还没做"。

### 2026-12-19 删掉的分支不再让共享目录的关闭报错（`sync/close-skips-docs-not-held`）

- 共享目录里一个分支的日志写不进去（写失败后在重写、修复用的快照太大、新格式的日志）时把这个分支删掉，原来 `link_notes` 在这条链路结束之前一直列着它，每次关闭都为它的日志报错，状态却显示已同步。现在 `Connection` 按 `DocSet` 筛链路的 notes（离线时也筛），关闭前用新的 `Transport::set_held_docs` 告诉链路会话还持有哪些文档，`DirTransport::close` 只为这些文档报错。链路对日志知道的照样记着：文档回来时照旧报错、照旧修复。快照请求不改（会话没有这个文档时直接丢掉）。

### 2026-12-19 Hub 关停时先读完客户端发来的（`sync/hub-reads-before-closing`）

- Hub 关停时原来最后 `pump` 一次就断开所有连接：之后才到的修改没人读；客户端恰好同时在关闭的话，把 Hub 的关闭帧当成对自己的回应，关闭报成功，修改却丢了（原 spec 7.10）。现在 Hub 先对每个客户端 `Relay::start_closing`（新的 `Transport::start_closing`，`HubTransport` 发关闭帧、之后的发送丢掉、照常读到对方的关闭帧为止），接着 `pump`，直到客户端都回应了或者过了 2 秒，再写盘、关工程目录；多个工程同时关停。不改协议，任何版本的客户端都回应；旧 Hub 仍有这个空档。另一种办法（关闭前发 `Hello` 等 `ack`）要改协议或者关闭多等最长 5 秒，没选，比较写在 spec 3.1。

### 2026-12-19 导不出来的文档不再反复导出（`sync/no-repeated-failed-exports`，#1056）

- `DocSet` 导出增量或快照失败（Loro 编码不了超过 4 GiB 的内容）时，会话记住这个文档和当时的版本：增量要等对方有了更多它缺的操作、或者文档被换掉才再试，快照要等文档被换掉，换一条链路也不清掉。以前增量每次发送（共享目录每 300 ms）都在界面线程上把整个文档编码一遍再失败，修复用的快照每 60 秒一次。导不出来的增量也列在 `too_large(docs)` 里。spec 2.4 第 3 步、4.2。

### 2026-12-19 #1056 审查跟进（`collab/1056-followups`）

- 会话：一次 pump 里第二个放不下的导出之后停下（流量控制打开时），放不下的文档不再一次全部导出（Hub P2-1）。`Hello` 放不下改为 `Failure::LimitTooSmall`，不再一直“N 秒后重试”（Hub P2-4，接口改动）。`Hello`、在线状态、快照请求的 `encoded_len` 按字段算，不再整条编码（Hub nit-1）。
- 应用：补齐超时 90 秒、在线 90 秒仍没补齐时 `cancel_offline`（Hub P2-2）；在线状态放不下时提示（Hub P2-3）；工具栏保留链路状态，附加提示，版本历史过大单独说，“等待 Hub”持续 3 秒才显示（共享目录 nit-4、nit-5）；分享时 `updates/` 在辅助线程上建，界面最多等 200 毫秒，打开项目时“是否共享过”在读取线程上判断，没有 `project.json` 的目录（空挂载点）不建（共享目录 P2-2）；这些状态加了测试（共享目录 P2-3）。
- 文档：`deploy/README.md` 写明升级 Hub 时也要升级客户端（Hub P2-5）。
- 不在这一批：心跳的“检查 `updates/`、建 `presence/`”竞态（共享目录 nit-1）由做同步的工作流接着做；导不出来的文档（共享目录 P2-1）见上一条（#1106），旧版客户端连新 Hub 的处理见 #1107。

### 2026-12-19 心跳不再建 `presence/`（`sync/presence-dir-race`，#1056 nit-1）

- 写在线状态心跳时原来先检查文件夹还在、再建 `presence/`：检查刚通过、共享恰好卸载时，会在留下的空挂载点里建出 `presence/`。现在只在 `DirTransport::open` 时建，心跳不建；`presence/` 被删掉时这次写失败，重连时再建。spec 4.3。

### 2026-12-19 超过记录上限的增量直接列为太大（`sync/oversized-update-too-large`，#1106 的后续）

- 共享目录收到超过记录上限（1 GiB）的增量、日志因此缺了它时，不再向会话要修复用的快照，立即列为 `NotWritten::TooLarge`（`size` 是这段增量的大小）：快照包含这段增量，至少一样大，同样放不下。以前会话在界面线程（Hub 是 Relay 线程）上把这个文档整个导出一遍，放不下才列为 `TooLarge`；现在每条链路上超过 1 GiB 的导出从两次（增量、快照）变成一次。为压缩或接管要过快照、回答还没来时也一样，回答放得下照样重写日志、清除 `TooLarge`；`Repair::Awaited` 删掉。只有日志已有操作的增量照旧丢掉。spec 4.2、4.3、"分支第一次传输"。Hub 的报告和文档跟着改（见 10）。

### 2026-12-19 共享项目连同日志一起只读打开（`sync/read-with-logs`，#737 应用审查的设计问题）

- 共享期间没人保存，文件夹里的基础快照停在开始共享时，之后的修改都在 `updates/` 的日志里。原来 `bae render`、`bae export-json`、`bae pack`、`bae mcp`、`bae --headless` 只读基础快照，静默输出旧内容。
- 新增 `bae_sync::read_logs`（接口改动）：读完基础快照之后，把所有人的日志（工程层、`@history`、分支）合进来，只读一次，不写、不加锁。读的同时有人改写或接管日志时会再读，保证读到一致的状态，否则返回能重试的 `SyncError::FolderBusy`；有新格式的日志时返回 `SyncError::NewerLog`。
- 上面五个命令都改用它（`collab::read_shared`；`bae render` 经 bae-render 的 `ProjectOpener` 资源）。应用里正常打开并加入共享的路径不变。
- spec 4.9。

### 2026-12-19 协作的用户文档和实机验证清单（`docs/user-collab`）

- 写了 [`docs/user/collab.md`](../user/collab.md)（中文用户文档）和 [`docs/user/README.md`](../user/README.md)（用户文档目录）。
- 完整的实机验证清单在 [`docs/release/collab-field-checks.md`](../release/collab-field-checks.md)。发版前必须过的五项（共享文件夹两人互改、离线再联机、停止共享和退出时的询问、只读成员、Hub 加入）写进了 [0.2.0 发布前检查清单](../release/checklist-0.2.0.md)的“协作实机验证”。
- Hub 对话框和菜单的中文改成“项目”：“共享项目到 Hub...”“加入 Hub 上的项目...”“项目:”，和术语表一致，原来是“工程”。
- 第 2 步（共享期间刷新基础快照）合入后，删掉用户文档“已知的限制”里命令行读到旧内容那一条，实机清单的 A13 改成必做。

### 2026-12-19 删掉的分支从 Hub 和共享目录离开（`sync/deleted-branches-leave`）

- 经 Hub 删掉一个分支以后，Hub 原来一直留着它的文档（`MemDocs` 没有删除），客户端的 `Hello` 不列它，Hub 每个 `Hello` 周期都把整个分支文档给每个客户端再发一遍，重启后又从工程目录加载回来。共享目录里删掉的分支的日志，规格说由 4.7 清理，其实清理把它们当普通日志接管，一直删不掉。
- 现在（接口改动）：
  - `History::is_deleted_branch` 分得清删掉的和还没听说的分支；
  - `DocSet::retired`：会话不提供、不导入、不算没同步，并告诉传输层忘掉它（`Transport::forget`）；
  - Hub 的 `MemDocs::drop_retired`：丢掉它，之后再来也不建；
  - 共享目录：删掉自己的日志，不再读别人的；离开的客户端的由清理原样删掉，不接管。
- 小处：spec 2.3 的协议版本写成 2；`watch` 也监视工程目录本身，后来才建的 `branches/`、`sublayers/` 在建出来后的那次轮询里加进监视。spec 2.3、4.4、4.7、5.7。

### 2026-12-19 用户文档跟上 #1123、#1125（`docs/user-collab-2`）

- “已知的限制”：命令行工具和 `--headless` 现在连同大家的修改一起读共享文件夹（#1123，spec 4.9），只剩旧版本的 BAE 读到旧内容；别人新加的一部分（如 Agent 的提案）在共享文件夹里也排在最底下（#1125，修好后由同步这边改这一条）。实机清单 A13 去掉“合入以后”。
- 补了三张截图：“文件 ▸ 协作”菜单、“共享项目到 Hub”对话框、协作者面板。
### 2026-12-19 对方的提案层加在层叠最强的一端（`sync/proposal-layers-on-top`，#1125）

- Agent 在自己的机器上新建提案层 `agent/…` 时加在最强一端；同步到协作者那里时，应用和 `read_logs` 原来把它和别的工程层一样加在最弱一端，提案被 root 盖住，命令行渲染也没有提案。先写测试复现了（Bob 那里的层叠是 `[root, agent/claude]`）。
- 现在用新增的 `bae_sync::arriving_sublayer_index`（接口改动）：提案层加在最强一端，多个提案层按 ID 排，几台机器结果相同；其他工程层仍在最弱一端。应用加入共享的路径和 `read_logs` 都用它。spec 2.5、4.9。
### 2026-12-19 版本历史里恢复单个图层（`collab/restore-one-layer`）

- 版本历史详情里每个那个版本里有的图层（之后被删的也算）多了“恢复这个图层...”（行尾按钮和右键菜单），问过之后用 `bae_sync::history::revert` 加 `RevertScope::Prim` 只恢复这个图层，一步撤消（“恢复图层“名字””），共享时和别的修改一样同步。只读时按钮和“恢复...”都灰掉，文档本身也拒绝。
- 用户文档去掉“版本历史只能恢复整个项目”这条限制，“版本”一节说明怎么用。

### 2026-12-19 工具栏上的协作者头像（`collab/avatars`）

- 共享状态左边，每个在线的人一个带他颜色的圆，写名字的第一个字；超过 5 个时最后一个写“+N”（点了打开协作者面板）。悬停和读屏给名字和位置（和协作者面板同一句），点一下跳过去（`presence.go_to`，motion 模块里和面板点人同一个 `jump`）。没共享、没别人时什么都不画；有头像时状态只写“已共享”（人数由头像和“+N”表达，弹窗里仍有人数）；窗口窄时圆变少、合进“+N”，放不下一个就不画、状态写回“已共享 · N 人在线”，工具不让位。
- `ToolbarBadge::ui` 多了 `stage` 参数（接口改动，唯一的实现在 `apps/bae`）。
- 用户文档去掉“标题栏没有协作者头像”这条限制，加了说明和截图。
### 2026-12-20 提示和汇总里写显示名字（`collab/display-names`，#1158）

- 冲突提示、“离线期间的修改”、版本历史和历史面板写的是账户名，不是对方在首选项里填的名字。现在（接口改动）：历史文档新增根 map `names`（`History::names`、`name_of`、`set_name`），每个人在共享、在线、可以写时把自己的名字写一次，留空就删掉，写者胜；只读成员不写。`Collaborator` 多了 `author`；显示统一走 `bae_ui::history::author_label_named`（历史里的名字 → 在线状态里的名字 → 账户名），`notice_text` 多了 `names` 参数。旧版不认识 `names`，照常同步、原样保留。spec 2.5。

### 2026-12-20 大的压缩和接管快照等用户空闲（`sync/defer-large-exports`，#1110 的缓解）

- 共享目录要压缩自己的日志、或接管离开的客户端的日志时，会话在界面线程上导出整份快照；200 MB 的工程层一次约 1 秒。现在日志超过 16 MiB 的，这类请求等用户 2 秒没有输入、不在播放时再发，最多推迟 60 秒（新增 `bae_sync::Activity`、`DirConfig::activity` 等，接口改动；应用在输入和播放时更新它）。修复用的快照照旧立即要；Hub 不受影响。会话内部没动。#1110 里记了量到的数字和三种根治做法，放到 0.2.0 之后。spec 4.3。

### 2026-12-19 从 Hub 加入时拿到共享的人的层叠顺序和路径映射（`sync/hub-join-stack`）

- Hub 上没有 `project.json`，从 Hub 加入的人原来按工程层到达的顺序叠，也没有路径映射，多个工程层时合成结果可能和共享的人不同。
- 现在（接口改动）：历史文档新增根 map `layout`（`History::layout`、`set_layout`、`Layout`）。经 Hub 共享的人自己的层叠或路径映射变了就发布一次（共享文件夹不发布，加入的人有 `project.json`）；用 加入 Hub 项目… 加入的（`Document::join_hub`）等 `layout` 到了就照它排一次（`follow_layout`），之后到的工程层放到它排的位置（`arriving_sublayer_index_in`），路径映射为空时用它的。之后各机器的层叠仍是自己的，共享的人再调整，下一个加入的人才拿到。
- 只读成员、离线时不发布；还没有 `layout` 时加入的人不照它排，自己也不发布。旧版 BAE 和旧版 Hub 不认识 `layout`，照常同步、原样保留。spec 2.5。

### 2026-12-20 Windows 上自己的日志被别的程序短暂占着时等一下再写（`hub/flaky-store-test`）

- Hub 测试 `a_change_over_the_store_record_limit_is_reported_not_saved` 在 Windows CI 上偶尔失败：测试删掉 Hub 的日志后，下一次写被拒绝访问（os error 5），Hub 报“项目目录失败”、停止存盘。链路只在写的那一刻开着自己的日志，同一个进程里的删除碰不到开着的句柄；拒绝来自外部程序（杀毒、索引）短暂占着日志或改名前的临时文件。用户机器上一样会发生，所以修产品，不改测试。
- 自己日志的打开、截断、改名在 Windows 上遇到共享冲突、锁冲突，或被拒绝访问而日志的位置上是能写的文件时，最多重试 2 秒，到时间还不行照旧报错并写明等了多久（spec 4.3）；位置上是目录或只读文件时照旧马上报错。重试在链路自己的线程上，不占界面线程。新加只在 Windows 上跑的测试（不共享写、不共享删、删掉后还开着、占得更久、永久拒绝五种）。翻了最近 120 次失败的 CI，`bae-hub`、`bae-sync` 里没有别的这类失败。
### 2026-12-20 Hub 地址不写端口时按 7341 连（`collab/hub-default-port`）

- Hub 对话框地址栏的提示原来是 `100.64.0.1:7878`，照着填连不上；改成 `192.168.1.20:7341`。地址里不写端口时原来按 ws:// 的 80 连，现在按 Hub 的默认端口 7341（`document::hub_address`），也去掉多余的空格、`ws://` 和结尾的 `/`，裸 IPv6 加方括号。用户文档和截图跟着改。

### 2026-12-20 只差大小写的 ID、Windows 设备名（`sync/id-collisions`，spec 4.1，接口改动）

- 先测了现状：同一台机器上 `fx/Ä` 和 `fx/ä` 能同时建（只按 ASCII 比），存盘后共用一个文件，一层的内容永久丢失（v0.0.1 起就有）；两台机器同时建 `agent/Claude` 和 `agent/claude` 时，一方的日志每写一次就被当成损坏挪开，修改不在任何文件里；`con`、`nul` 都是合法 ID。
- 现在按“规范化后不分大小写”比较：新建时拒绝，设备名也拒绝（客户端 ID 同样）；已经存在的不丢数据：日志按文件头读，后到的文档不写并说明原因，应用提示一次，`read_logs` 跳过并列出，打开项目只载入一次并提示。Agent 新建的提案层 ID 一律小写。剩下的限制写进了用户文档。

### 2026-12-20 共享期间新建的工程层在每个人那里叠在同一个位置（`sync/new-layer-placement`）

- 以前别人新建的工程层到了本地排在最下面（提案层在最上面），改的东西可能被原有的内容盖住。现在创建者在历史文档的根 map `placements` 里记下它的位置（紧挨着的上一层、下一层、Lamport 编号），别人按 RGA 的插入规则放：层叠原本相同时，无论先后、分几次收到，最后都一样，也和创建者的一样；两人同时在同一处各建一层，编号大的在上面（spec 2.5）。
- 工程层比位置先到时先按老规则放，位置到了再移过去。命令行读共享文件夹时也按记录放。
- 旧版 BAE、旧版 Hub 不认识这个 map，照常同步、原样保留；旧版建的工程层没有记录，照老规则放。测试：真实共享文件夹和真实 Hub 各一条（建在最上面、建在中间、两人同时各建一层），bae-sync 的单元测试和历史文档测试，Hub 上不读这个 map 的客户端。发布说明里的这条已知问题删掉，使用说明“已知的限制”改成只剩旧版本 BAE 新建的部分。

### 2026-12-20 别人第一次写某个工程层时，Mac 上不再晚约 10 秒才读到（`dir/first-log-by-path`，#1222）

- 原因：共享目录靠列 `updates/` 发现别人新建的日志，macOS 的 SMB 客户端按缓存列目录，要等目录的属性缓存过期（目录距上次修改时间的十分之一，2–30 秒）。往已有日志追加不受影响。按路径每秒去试也不行：smbfs 会缓存“没有这个文件”。
- 现在在线状态文件在第一条记录后面多一条，列出自己有日志的文档；新建日志后马上重写一次。读者按路径直接打开这些日志。旧版本只读第一条，照旧。没有 SMB 环境实测，用测试钩子模拟列表缓存（spec 6.2）。

### 2026-12-20 SMB 上别人的日志读到零字节时下轮再读，macOS 不经缓存读（`dir/smb-zero-reads`，#1242、#1251）

- macOS 的 SMB 客户端拿缓存页回答普通读取，别人追加的数据读成零，几十秒才刷新；读到的末尾没解析完时又记下了文件的长度和时间，文件不变就不再读。现在 macOS 上用 `F_NOCACHE` 打开别人的日志（链路、清理、只读读取），没解析完的末尾下轮从停下的位置再读。零字节不当成记录，也不判坏日志（spec 4.4）。没有 SMB 环境实测，测试模拟“长度先到、数据后到、文件时间不变”。
- #1251（停写后约 144 秒才追平）是同一个原因：停写后日志长度不变，Mac 普通读取在一份主层日志里读到成段的零，绕过缓存读是完整的；链路停在零的地方，要等缓存刷新。和轮询间隔、退避、一次读多少、压缩无关。模拟 SMB 延迟的测试加了“零先到、数据后到”的情况，关掉整读：旧做法不收敛，现在停止编辑后约 0.4 秒收敛（不缩放约 3.2 秒）。

### 2026-12-20 应用打开共享文件夹里离开的协作者日志清理（`collab/clean-departed-logs`，#737 最后一项）

- spec 4.8 原来写“NAS 实测后再打开”。两台机器经 NAS 的复测和压力测试做过之后，应用的共享文件夹链路默认 `inactive_after` 3 天（和 Hub 一样），“首选项 › 项目 › 协作”里能改天数或关掉；改了对新的链路生效。测试：真实共享文件夹上一人离开、文件超过期限后被另一人的链路接管并删掉，他回来修改都在、能接着改。

## 请求（其他工作流在这里留言）

### 来自 10 hub-nas（2026-11-20）

bae-hub 已经直接建立在 `Relay` + `HubTransport::accept` 上（PR #47），协议没有改动，测试里的客户端就是 `HubTransport::connect` + `ThreadedTransport`。约定见 `services/bae-hub/README.md`：

- **地址**：`ws://<主机>:7341/projects/<工程 ID>`，端口沿用 spec 3.1 的例子。工程 ID 1–64 个 ASCII 字母、数字、`_`、`-`。
- **鉴权与路由**：
  - 鉴权和路由由 Hub 在握手前自己做，支持多个令牌、只读/可写、限定工程。
  - 之后调用 `accept(stream, None)` 完成握手。
  - 拒绝时返回 401 / 403 / 404 / 400，`connect` 报的错误里带状态码。
  - 客户端想知道自己是不是只读，可以 `GET /v1/status`（带令牌），看返回里的 `access`。
- **超时**：Hub 60 秒没收到客户端任何消息就断开，所以客户端会话的 `hello_interval` 不要设成 `None`。

请求（按重要程度）：

> 2026-11-26 zjzcoder（C 多人协作）：1–3 已在 `collab/sync-hub-requests` 处理，Hub 的 `PeerLink` 绕行已去掉；4 已做：`Relay::connect_with` / `peer_config` 按连接设置会话，`Relay::flush` / `SyncSession::flush` 不管 `min_send_interval` 立即发出，`Relay::close_peer` 等传输交付完并报告错误；Hub 的存盘连接默认 300 ms 最多写一次、不发定期 `Hello`，最后一个客户端断开时、卸载 / 退出前都先 `flush`（spec 第 3 节）。

1. **`SyncSession::pump_at` 在传输出错时丢掉本轮已收到的数据（会丢修改）。**
   - 现象：`transport.recv()?` 直接返回错误，本轮已经放进 `incoming` 的 `Updates` 没有导入。客户端发完最后几条修改马上断开时，Hub 收到了修改和关闭帧，但修改没有导入；而客户端的会话已经认为 Hub 有了这些修改。只有这个客户端以后重连，才会补发。
   - 复现：`services/bae-hub/tests/hub.rs` 的 `idle_projects_are_unloaded_and_reloaded`，去掉 `src/link.rs` 里的绕行就会超时。
   - 建议：遇到传输错误时先 `import` 已经收到的，再返回错误。Hub 现在在 `PeerLink` 里绕开了：出错时先返回 `Ok(None)`，下一次再报错。客户端一侧同样受影响，只是影响较小（重连后会补齐）。
2. **WebSocket 消息大小上限。** `HubTransport` 用的是 tungstenite 的默认 `WebSocketConfig`：单帧最大 16 MiB，单条消息最大 64 MiB。tungstenite 发送时不会自动分片，所以一个工程层的快照或首次上传超过 16 MiB 时会被对方拒绝，连接断开，重连后又是同一条消息，会一直卡住。建议 `accept` / `connect` 把 `max_frame_size` 设成和 `max_message_size` 一样大（比如 256 MiB），或者让调用方传入配置。
3. **写缓冲上限**（不急）。`send` 遇到 `WouldBlock` 时把数据留在 tungstenite 的写缓冲里，默认没有上限。一个只发不收的客户端会让 Hub 的内存一直涨，Hub 只能等 60 秒超时。如果能设 `max_write_buffer_size`，满了返回错误，Relay 就会马上断开它。
4. **按连接设置 `SessionConfig`**（不急，优化）。比如 `Relay::connect_with(transport, config)`：Hub 想给存盘用的对端（`DirTransport`）单独设 `min_send_interval` 为几百毫秒，拖动时少写几次盘。不影响正确性。
