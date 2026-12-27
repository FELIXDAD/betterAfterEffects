# 协同同步与版本（bae-sync）

> 负责：09 `collab/sync`。代码：`crates/bae-sync`。架构依据：`docs/ARCHITECTURE.md` 第 4.6、7 节。
> 状态：第 1–3 节（协议、会话、Hub 中继）PR A 已合并；第 4 节（共享目录）PR B；第 5 节（命名版本、只读视图、按 Prim 差异）PR C 已合并；第 6 节（在线状态、建议性锁）PR D；Hub 的 WebSocket 传输（3.1）PR E；回滚（5.4）PR F；冲突提示与离线合并汇总（6.4）；第 7 节（连接管理）`collab/sync-connection`。分支与合并 5.7（引擎）。

## 1. 概念

| 类型 | 说明 |
|---|---|
| `DocKey` | 同步的单位：一个工程层（`SublayerId`），或工程历史 `@history`（命名版本等）。`@` 不会出现在工程层 ID 里，所以不会冲突。 |
| `Message` | 协议消息，所有传输方式通用（见第 2 节）。 |
| `Transport` | 把消息送到"对方"：共享目录、Hub，或另一个客户端。`send` / `recv` 都不能阻塞。 |
| `DocSet` | 会话读写的一组文档。`Stage` 实现了它（各工程层）；`MemDocs` 是 Hub 用的纯 Loro 文档集合。 |
| `SyncSession` | 把一个 `DocSet` 和一个远端保持同步。和传输方式无关。 |
| `Relay` | Hub 端逻辑（不含网络）：每个连上的客户端一个会话，共用一份 `MemDocs`。10 hub-nas 用 WebSocket 包一层即可。 |
| `Connection` | 应用和 Agent 用来分享或加入工程的连接管理（第 7 节）：后台连接、断线重连、读写权限、状态、关闭。 |
| `ClientId` | 一个正在运行的客户端（应用实例、Agent 进程、Hub）。1–64 个 ASCII 字母、数字、`_`、`-`，可以直接当文件名。同时运行的会话必须用不同的 ID；应用建议每个安装固定一个（跨次启动继续写同一个日志），Agent 用自己的。 |

远端导入一律走 `Stage::import_updates`：发出 `origin = remote` 的 `StageEvent`，不进任何撤销栈。

**删除和同时的移动**（#1244）：Loro 的可移动树按"后写者胜"合并，移动也算，而且移动不一定是谁有意做的。两个客户端同时在同一处插入的兄弟节点分数索引相同；之后谁往它们中间插入或移动，Loro 都会给后面那几个重新分配位置，每个是一次移动操作。这样的移动如果比别人同时的删除晚，被删的 Prim 就连同下面的一切回来了，两端都看得到，删除的那一方却已经报告成功。所以：

- 我们删掉的 Prim，被导入的、不知道这次删除的移动带回原来的父节点下（重新分配位置，或者调整顺序），`Stage::import_updates` 当场再删一次。这是一个新的删除操作，提交信息和第一次相同（作者、步骤），不进撤销栈，`StageEvent` 里不出现这个 Prim；下一次 pump 像本地修改一样发出去，各端随之一致。对方那边它在收到第二次删除时消失；对方刚改过它的话，收到 `PrimRemoved` 提示（6.4）。
- 只认这个客户端自己的删除，并且是这次打开工程层以来的（最多记最近 16384 个）。由做删除的客户端执行：它离线期间别人做的移动，等它重新连上、导入时处理。
- 仍按 Loro 合并的有两种：别人同时把它移到另一个父节点下（移动胜出，离线汇总里是 `RemovalUndone`）；别人看到删除之后又把它带回来（回滚到删除之前）。同时的属性修改本来就随删除一起消失（删除胜出，改的人收到 `PrimRemoved`）。分支合并（5.7）在副本上导入，不做这一步。
- 验证（`crates/bae-model/tests/sync_support.rs`）：同时插在同一处的两个兄弟，一方删掉其中一个，另一方不知道、往它们中间插入，两端最后都没有它，第二次删除的提交信息和第一次相同（`a_delete_stays_when_someone_inserts_next_to_the_prim_at_once`）；不知道删除的调整顺序同样（`a_reorder_made_without_seeing_a_delete_does_not_undo_it`）；移到别的文件夹的仍然胜出（`a_move_elsewhere_still_wins_over_a_delete_made_at_once`）。

## 2. 协议

### 2.1 版本向量的含义

每条带数据的消息都附带 `version`，意思是"发送方拥有这个版本之前的全部操作"。所以：

- 接收方如果已经拥有 `version` 里的全部操作，可以跳过这条数据不导入（省掉重建镜像的开销）；
- 收到之后，接收方知道"对方至少有 `version`"。

### 2.2 消息

| 消息 | 字段 | 含义 |
|---|---|---|
| `Hello` | `protocol`、`client`、`versions: [(DocKey, 版本向量)]`、`seq`、`ack` | "我有这些。" 连接时发，之后定期发。没列出的文档视为空。`seq`：发送方 `Hello` 的编号（从 1 起递增，不编号时为 0）；`ack`：发送方收到的接收方最大的 `seq`（0：还没收到），`versions` 包括接收方在那个 `Hello` 之前发来、发送方导入了的数据；没有 `ack` 时 `versions` 就是全部实情（见 2.4）。 |
| `Updates` | `doc`、`version`、`data` | 一段 Loro 增量；`version` 是发送方在导出这段增量时的版本。 |
| `SnapshotRequest` | `doc` | 请对方发一份完整快照（共享目录模式用它压缩自己的日志）。 |
| `Snapshot` | `doc`、`version`、`data` | 完整 Loro 快照（含历史）。导入方式与 `Updates` 相同。 |
| `Presence` | `client`、`seq`、`ttl_ms`、`state` | 在线状态（第 6 节），不进任何文档的历史。`state` 是 `PresenceState` 的 JSON，`None` 表示离开。 |

### 2.3 二进制编码

一条消息 = 1 字节类型 + 字段。字符串和字节串前面是 LEB128 长度；版本向量用 Loro 的 `VersionVector::encode()`，作为字节串写入。

```text
Hello            0x01  protocol:varint  client:str  n:varint  n × (doc:str  vv:bytes)  seq:varint  ack:varint
Updates          0x02  doc:str  vv:bytes  data:bytes
SnapshotRequest  0x03  doc:str
Snapshot         0x04  doc:str  vv:bytes  data:bytes
Presence         0x05  client:str  seq:varint  ttl_ms:varint  (0x00 | 0x01 state:bytes)
```

- `Hello` 的 `ack` 没有时写 0，否则写 `ack + 1`。旧版本不写 `seq`、`ack`，解码为 `seq = 0`、没有 `ack`。
- 当前协议版本 `PROTOCOL_VERSION = 2`（加了分支，见 5.7；0.1.x 是 1）。以后只以兼容的方式扩展：新字段追加在已有字段之后（旧版本解码时忽略多出来的字节），新消息用新的类型字节（旧版本收到未知类型时跳过，`SyncError::UnknownMessage`）。
- Hub 模式一条消息就是一个 WebSocket 二进制帧；共享目录模式见第 4 节的记录格式。

### 2.4 会话规则（`SyncSession`）

会话为每个文档记住"远端已知拥有的版本"（`remote`）。每次 `pump`：

1. 第一次，或距离上次超过 `hello_interval`，或本地出现了新文档：发 `Hello`（列出本地所有文档的版本）。
2. 处理收到的消息（每次最多 `max_messages_per_pump` 条，避免卡住持有 Stage 的线程）：
   - `Hello`：用对方的版本**替换**（不是合并）`remote`。替换是为了对方丢了数据时能重新补发；CRDT 导入是幂等的。只有一个例外：我们在对方 `ack` 的那个 `Hello` 之后发出的数据，对方写这个 `Hello` 时可能还在路上，不退回。否则慢链路上一次比 `Hello` 间隔还长的大传输（新客户端加入大工程、上传大工程层）每隔 5 秒就被整个重新排一遍队，副本越积越多（`tests/convergence.rs` 的 `a_large_transfer_over_a_slow_link_is_sent_once`：50 kB/s 上传、下载 1 MB 各只发一份，以前上传发了 5 份；客户端另有一个文档导入不了、或者传输途中才把它加进来，也只发一份）。
     - 前提是那个 `Hello` 之前发的都到了。会话按文档、按我们的每个 `Hello` 记下它之后最后一次发送时的本地版本。对方 `ack` 了 `k`：拿我们 `Hello` `k` 之前的最后一次发送和对方的版本比，包含了，就去掉 `k` 之前的记录，`k` 之后的照旧算在路上；没包含，说明丢了（或者导入不了、乱序的链路还没送到），这个文档整个替换，对方缺的全部重发。只记最后一次发送不行：版本向量表示不了空洞，最后一次发送的版本盖住了丢掉的那次，只要一直在发（拖动），丢的部分就永远不会重发，对方因为缺依赖把之后的增量一直挂起，我们这边还报告全部已同步（`a_lost_update_is_sent_again_while_the_document_keeps_changing`：每 100 ms 改一次，一次丢包在 3 个 `Hello` 间隔内补上，直连、经 Hub 都是；`a_large_paste_during_a_drag_over_a_slow_link_is_sent_once`：拖动中、我们的 `Hello` 前后粘贴 1 MB，只发一份）。
     - 对方第一次列出的文档（应用刚加进层叠的工程层）：它没有这个文档时我们发的被它丢掉了，所以整个替换，马上重发；除非它的版本包含我们对这个文档的第一次发送（Hub 收到时就建了这个文档，之后发的还在路上，`a_new_document_filled_right_after_it_was_created_is_sent_once`：新建工程层后马上放进 1 MB，只发一份）。会话为此单独记下第一次发送。对方导入失败的数据不在它的版本里，下一次比对时重发，只影响这一个文档。
     - 不带 `ack` 的 `Hello`（旧版本、共享目录）照旧整个替换。`hello_interval = None` 的会话也是：对方的 `Hello` 确认不到我们之后的 `Hello`，丢了的就永远不会重发，所以什么都不算在路上（传输超过对方 `Hello` 间隔就会重发）。
   - `Updates` / `Snapshot`：`remote[doc]` 并入 `version`；本地已经包含 `version` 就跳过，否则导入。本地没有这个文档时不导入，在 `PumpOutcome::unknown_docs` 里报告（见 2.5）。
   - **大的增量分几次导入**（`SessionConfig::import_budget`，默认不分；应用每次 `pump` 前设：用户在播放、拖动、打字或滚动时 2 ms，停下 1 秒以后 8 ms）：收到的数据先排队，每次 `pump` 只导入大约这么长时间的量，剩下的留给后面几次（`SyncSession::is_importing` 为真时 `Connection` 马上再唤醒）。Loro 的增量由变更块组成，每块单独也是一份有效的增量，但 Loro 写的一块约 60 层，导入一块就要 4 ms；所以链路自己的线程收到后先把它改写成每块最多 128 个操作（约 5 层，`Message::in_small_blocks`，内容不变，`ThreadedTransport` 和共享文件夹的即时读取都做），界面线程上 `bae_model::UpdateParts` 再按块切开；一次导入多少个操作按上几次的速度和剩下的时间算，至少一块，最多每毫秒 128 个（建图层、删图层的速度；拖动的快几倍，但说明不了接下来的要多久）。按操作数、不按字节算：几百个相似的图层压缩后只有十几 KB，每字节要花的时间却是拖动的增量的好几倍，按字节算会一次全部导入，停 20 毫秒以上。协作者一次粘贴几百层时，中间几帧看到的是已经读到的部分，某一层可能先出现、属性晚一两帧才到。还没导入的不算收到：`Hello` 的 `ack` 停在上次全部导入时，`is_caught_up` 为假，快照请求等全部导入以后再答。链路出错、关闭之前一次导入剩下的全部。快照切不开；文档里已经有内容时（按链路线程见过的上一个 `Hello` 和发出去的增量判断），链路线程把它的全部变更改写成同样的增量再交出来，已经有的块原样保留，导入时 Loro 比较一下就跳过；判断过时了也不丢内容，因为什么都没去掉。第一次加入时文档是空的，仍然一次导入快照，那样快得多（`a_large_update_is_imported_over_several_pumps`、`a_snapshot_of_a_document_that_has_something_comes_as_an_update`）。
   - `SnapshotRequest`：记下来，等本轮收到的数据都导入之后再导出快照发回去（同一个文档一轮只答一次）。这样快照包含请求之前收到的一切：共享目录在交付自己日志里的记录之后才可能请求（启动时、重新交付时），并用这份快照覆盖自己的日志（4.3）。回答之前先把这个文档对方还不知道有的操作作为增量发出去（不管 `min_send_interval`），所以快照里没有只随它送出的修改：共享目录不写超过一条记录上限的快照（4.3"太大的消息"），会话却把快照带着的修改算作送达；否则两次 `pump` 之间的修改只随快照送出，就不在任何文件里，之后的增量还声称有它们（`a_snapshot_answer_goes_after_the_documents_unsent_ops`）。已经取出来的请求总是全部回答：本轮收消息时出错、或者前面某个回答发不出去（比如这个文档的日志写不了），后面的照样回答，最后返回第一个错误。它们已经不在传输层的队列里了，丢掉就再没人回答（`snapshot_requests_taken_before_a_failure_are_answered`、`a_failed_snapshot_answer_does_not_hold_back_other_documents`）。**每次 `pump` 最多回答 `SessionConfig::max_snapshots_per_pump` 个（默认 2，至少 1）**：每个回答都要在持有 Stage 的线程上导出整个文档，NAS 抖一下、很多文档同时写失败时，修复请求和压缩请求会集中在同一轮，以前一次 `pump` 全部导出，界面会卡住。没有消息上限、又有自己线程的链路（共享目录）连一个都不在这里导出：会话把文档句柄交给 `Transport::send_snapshot_of`，工作线程轮到它时才导出（`a_snapshot_is_exported_on_the_worker_in_its_turn`），内容至少是交出去那一刻的，可能多一些后来的修改；会话只把它前面那条增量算作送达，因为导出可能失败，失败显示在链路状态里。其余的留在会话里（按到达顺序，同一个文档只留一个），之后的 `pump` 接着回答，不丢；`pending_snapshot_requests()` 不为 0 时应尽快再 `pump`（`Connection` 由闹钟线程立即唤醒，和收满 `max_messages_per_pump` 一样）。晚一两轮回答的快照包含的只会更多。只留会回答的请求：自己没有的文档、没有 `send_data` 时本来就不回答，直接丢掉（本轮导入之后才判断，本轮刚到的文档算有）。所以队列里每个文档最多一个，对方发多少都不会无限增长：Hub 的只读客户端也能要快照，以前它每轮发 256 个不存在的文档的请求，队列每轮多 254 个，去重越来越慢，拖慢这个工程的整个 Relay 线程（`snapshot_requests_that_would_not_be_answered_are_not_kept`）。`flush()`（关闭链路前，`Connection::close`、Hub 卸载和退出前的 `Relay::flush`）回答所有还在等的请求，不管 `max_snapshots_per_pump`：之后链路就关了，没回答的修复请求让共享目录的日志一直落后（`flush_answers_every_waiting_snapshot_request`、`close_answers_every_waiting_snapshot_request`）。`reset()` 丢掉旧链路还没回答的请求：新链路需要什么会自己再要（`snapshot_requests_are_answered_a_few_per_pump`、`snapshot_requests_left_for_later_wake_the_next_pump`）。快照一条消息放不下时见第 3 步。
3. 对每个本地文档，如果 `remote[doc]` 不包含本地版本，导出 `remote[doc]` 之后的增量发出去，并把本地版本并入 `remote[doc]`。距离上次发送不到 `min_send_interval` 时这一步推迟到之后的 `pump`（共享目录模式用几百毫秒，避免拖动时每秒几十次 SMB 追加；Hub 模式为 0）。被推迟的部分只有之后的 `pump` 才会发出，所以关闭连接前（最后一次 `pump` 之后）要调用 `SyncSession::flush`：不管 `min_send_interval`（也不管下面的 `max_backlog`），立即把对方缺的发出去（不收消息，也不发 `Hello` 和在线状态）。`Connection::close` 把 `flush` 的结果交给关闭线程，按下面的 `max_backlog` 一条条发（7.7）。
   - **一条消息放不下**：传输层可以限制一条消息的大小（`Transport::max_message_size()`；Hub 链路是 `HubLimits::max_message`，对方在握手时说收得更少就取对方的，3.1；默认不限，共享目录也不限，见 4.2）。超过上限的消息 `send` 直接返回 `SyncError::MessageTooLarge`（带文档、大小和上限），什么都没发，链路照常能用。会话只跳过这个文档：错误放进 `PumpOutcome::errors`；增量的本地版本不并入 `remote[doc]`，也不记为在路上，所以 `unsynced` 照样列出它，`too_large(docs)` 单独列出这类文档（快照回答不列，见下面）；其他文档照发，`pump` 不因此返回错误。以前 Hub 链路在这里整条断开：`Connection` 重连，会话又导出同一个几百 MiB 的增量，又失败，一直循环，别的文档也同步不了。
   - **导不出来**：`DocSet` 导出增量或快照失败（Loro 编码不了那么多，4.2"Loro 导不出的快照"）时，报一次错（`PumpOutcome::errors`），会话记住这个文档和当时的版本，之后不再导出：增量要等对方有了它缺的那些 peer 的更多操作、或者文档被换掉才再试（和上面放不下的记录一样），快照要等文档被换掉（快照只会变大）。`reset()` 也不清掉它们：换一条链路不会让它变小。共享目录写不进去的增量（超过一条日志记录，`LinkNotes::updates_too_large`）也这样记：下一条链路还是同一个目录，上限是固定的 1 GiB。每次导出都要在持有 `Stage` 的线程上先把整个文档编码一遍才失败，以前增量每次发送（共享目录每 300 ms）都再试一次，快照每次请求都再试一次。导不出来的增量也在 `too_large(docs)` 里，照样算没同步（`a_document_that_cannot_be_exported_is_not_tried_again`、`a_snapshot_that_cannot_be_exported_is_not_tried_again`）。
   - 分支文档第一次发给自己不 fork 的对方（Hub、共享目录）时是从空版本起的增量：基点之前的全部历史加上分支自己的操作（5.7"分支第一次传输"）。所以主线上一直同步得好好的工程层，它的分支可能放不下，`too_large(docs)` 列出分支的这个工程层。
   - 在线状态放不下（选中、`editing` 的列表很长，链路又收得很少，比如只读连接的上限设得很小）也只跳过：报一次错（`doc` 为空），心跳不再发；在线状态变了再试，仍放不下不再报，中间发出去过一次之后再放不下才再报；`reset()` 之后重新开始。对方看到的是我们最后一次发出去的在线状态，过期（`presence_ttl`）之后就看不到我们。`presence_too_large()`（`SyncSession`、`Connection`）说它现在是不是这样，界面按它提示，不按报错。以前 `pump` 当链路出错返回它：`Connection` 重连后又发同一个在线状态，又断开，选中不变就一直连不上。Relay 转发别人的在线状态时也一样（新连接一上来收到的所有人的在线状态也是）：发不给某个连接的，只对这个连接跳过，每个发送者报一次，直到这个发送者的又能发过去、或者它离开（`a_presence_that_does_not_fit_is_skipped_by_the_relay`）。
   - 一次 pump 里放不下的导出也算流量控制的账（#1056）：流量控制打开时（`max_backlog` 有值），第二个放不下的文档导出之后这次 pump 就停下（`held_back` 加一），下一次 pump 从下一个文档接着。以前放不下的导出不交给链路、积压不涨，一次 pump 会把所有放不下的文档都导出一遍：对方在握手里报一个很小的接收上限、又一个字节都不读时，Hub 上这个工程的 Relay 线程会在一次 pump 里把每个工程层缺的全部历史都导出、丢掉，其他连接都要等（`exports_that_do_not_fit_count_against_flow_control`：20 个放不下的文档，每次 pump 至多两个）。`flush`（关闭时）不受流量控制，照旧。
   - 只有 `Hello` 放不下时跳不过去，没有它链路没法用：`pump` 照传输出错返回这个错误（`doc` 为空），`Relay` 断开这个连接；`Connection` 把它当作重试也没用的失败（`Failure::LimitTooSmall`，按 `failed_retry` 才再试，#1056），应用提示“Hub 对这个连接的消息上限太小”，不再显示“连不上，N 秒后重试”。只有链路收的上限比一个 `Hello` 还小时才会这样（`Hello` 随文档数和编辑过它们的会话数增长，比如只读连接的上限设得太小，3.1）（`a_hello_that_does_not_fit_fails_the_pump_and_presence_is_skipped`）。
   - 会话还记下这段增量由哪些 peer（Loro 的 `PeerID`，每个编辑端一个）的操作组成：本地有、对方没有的 peer，以及对方当时有到哪里。之后这个文档只在三种情况下再试：对方的版本里这些 peer 中某一个的操作变多了（对方从别的途径拿到了一部分，比如共享目录、Hub 的另一个客户端）；新链路收的上限比放不下的那一条大（`reset()` 不清记录，只看上限：网络不稳、一直断线重连时，不会每次都在持有 `Stage` 的线程上再导出一遍，#1056）；本地的文档换了一个（同一个 key 下删掉工程层再新建：新文档是另一段历史，它的版本不包含记下时的本地版本，所以会话还记下了那时的本地版本）。再试仍放不下时再报一次错（Hub 再记一条 warn），并按这一次重新记下。其他变化都只会让增量变大：本地的新修改、对方从协作者那里收到的修改、对方丢了数据。所以本地或协作者一直在改这个文档时，也不会每次都再导出几百 MiB、再失败、再报一次错（Hub 每次都写日志）。这个检查在第 4 步的流量控制之前，跳过的文档不会挡住其他文档。文档换了之后 `too_large(docs)` 不再列出它；文档从 `docs` 里删掉时，它的记录在下一次发送时删掉（按集合查哪些文档还在：很多文档同时放不下时，逐条在文档列表里找每次 `pump` 要花"文档数 × 记录数"，`many_documents_that_do_not_fit_do_not_make_pumps_quadratic`：文档多 8 倍，以前慢 50 多倍）。以前只看 peer：换成的新文档哪怕只有几个字节，也要等到重连才发，界面还一直说它太大。
   - 快照回答放不下时也只报错，不算发出，也不列在 `too_large(docs)` 和 `unsynced` 里（对方要快照时通常什么都有了，比如共享目录要压缩）。快照是全部历史加上当前状态，一般只会变大（删掉、覆盖的值释放的状态比之后加的操作还多时才变小），所以之后对这个文档的快照请求不再回答（也不留着），链路收的上限变大、或者文档换了之后才再试，不在每次请求时都再导出整个文档。BAE 自己的快照请求只来自共享目录（压缩、接管、修复，4.3），BAE 客户端不经 Hub 链路发；但协议允许，Relay 照常回答（第 2 步：Hub 的只读客户端也能要快照）。
   - 验证：`tests/too_large.rs`（上限 64 KiB 的模拟链路）：一个文档有 256 KiB 的增量要发，对方连续改了这个文档 20 次：只导出、报错一次（没有这条记录时 22 次），另一个文档照常同步；它不算在路上（对方确认了我们的 `Hello` 之后仍在 `unsynced` 里），对方的 `is_caught_up` 为假；本地再改也不重试；对方的 `behind` 一直列出这个文档；`reset()` 三次、上限没变就不再导出，上限大了一点才再试一次；共享目录的见 `an_update_too_large_for_a_folder_is_not_exported_on_every_link`（真的目录，重连三次，只导出一次）；对方从别的途径只拿到一部分、剩下的仍放不下时，再试一次、再报一次，之后不再试；对方从别的途径拿到全部数据后，之后的修改照常发过去。对方连续 10 次要这个文档的快照：只导出一次（没有这条记录时 10 次，每次都导出），别的文档的快照请求照常回答、送到。会话的单元测试 `a_document_that_does_not_fit_is_skipped_and_reported_once`：流量控制照常轮到后面的文档，`flush` 也不再导出它。`a_document_replaced_under_the_same_key_is_sent`：放不下的文档在两次 pump 之间换成一个小的（同一个 key），下一次 pump 就发出去，`too_large` 不再列出它，它的快照请求照常回答；先删掉、pump 一次、再新建也一样，删掉时两种记录都清掉。
4. **流量控制**（`SessionConfig::max_backlog`，默认 16 MiB，和 `HubLimits::max_backlog` 一样）：传输层报告交给它、还没发出去的字节数（`Transport::backlog()`：Hub 连接写缓冲里等对方读的，`ThreadedTransport` 队列里后台线程还没交给内层传输的；默认实现返回 0，`send` 返回前就做完 I/O 的传输不用管）。第 3 步每发一个文档之前看一眼：超过 `max_backlog` 就停下，这一轮不再发任何文档的数据（照常收消息、发 `Hello`、在线状态、回答快照请求；回答时先把这个文档对方还缺的修改作为一条增量发出，被流量控制推迟的也在内，所以一次回答可能是两条消息），积压降下来之后从停下的那个文档接着发，每个文档都轮得到。因为是发之前检查，积压低于上限时一条消息不管多大都能发出去（新客户端第一次同步一个很大的工程层），所以不算快照回答的话，最多积压 `max_backlog` 加一条消息。它管的是内存：没有它，对方缺的一次全排进写缓冲（新客户端经 VPN 加入 200 MB 的工程，NAS 那边就先排 200 MB）。对方的 `Hello` 带 `ack` 时，还在路上的数据由第 2 步的"在路上"记录挡住，对方的 `Hello`（每 5 秒一次；慢链路上一次大传输比这长）不会让我们再排一份，有没有流量控制都一样（3.1 的 `a_slow_reader_is_not_flooded_by_its_own_hellos`：关掉流量控制时积压约 16 MiB，发出的仍是一份）。对方的 `Hello` 不带 `ack`（旧版本），或者我们的 `hello_interval = None`（没有"在路上"的记录）时，对方每个 `Hello` 都让我们把它还没收完的全部再排一份；流量控制把这限制在每次积压清空最多一次（积压清空时还在路上的那部分可能再发一次），而不是每个 `Hello` 一次。`SyncStats::held_back` 记暂停的次数；`None` 关闭流量控制。
5. **不发数据**（`SessionConfig::send_data = false`，默认 `true`；只读）：第 3 步和快照请求的回答都不做，`flush` 也什么都不发；`Hello`、在线状态、收消息照常。用在不能写的连接上：只读令牌的 Hub 连接（握手响应 `x-bae-access: read`，3.1；`GET /v1/status` 返回 `"access": "read"`）、这个用户写不了的共享目录（`DirTransport::open_read_only`，4.5）。`Connection` 按对方给的权限自动设置（7.5）。Hub 反正丢弃只读连接发来的数据，而且只收它们不太大的消息（3.1）：不这样设的话，查看者本地的修改会在 Hub 每个 `Hello` 之后、每次重连之后再导出、再发一遍；一个文档里超过 Hub 对只读连接的上限时，新版本的客户端从握手知道这个上限，只跳过这个文档（第 3 步），不认识 `x-bae-max-incoming` 的旧客户端每次都被断开。本地修改留在本地，`unsynced` 照样列出它们；什么都没交给传输，所以也没有"在路上"的记录，对方确认了我们的 `Hello` 也不会把它们算作已同步（`a_session_without_send_data_only_receives`）。被第 4 步挡下的文档同样没交给传输、不算在路上：对方确认我们的 `Hello` 后照样缺它们，积压降下来就发（`documents_held_back_are_not_on_their_way`）。

在收到对方第一个 `Hello` 之前不发任何数据（不知道对方有什么，全量发送太浪费）。

**丢包、重复、乱序、延迟**：重复和乱序由 CRDT 吸收（依赖缺失的操作 Loro 会挂起，等依赖到了再应用）。丢包由定期 `Hello` 修复：对方的 `Hello` 让我们知道它实际有什么，缺的会重新发（发出之后对方又确认了我们的一个 `Hello` 时，所以两边都要定期发 `Hello`）。断线重连时调用 `SyncSession::reset()`。验证：`tests/convergence.rs` 的 `random_schedules_converge_while_edits_go_on`，随机调度（Hub 或直连、2–4 个节点、丢包、重复、乱序、重连、后加进来的文档、导入失败、没有定期 `Hello` 的节点）在网络变好之后，大家继续编辑的同时，坏网络期间丢的在几个 `Hello` 间隔内补齐，停下后一致。默认跑 24 个调度，`BAE_SYNC_STRESS_SEEDS=n` 跑 n 个。

**交给链路的和对方确认的**：`remote` 包含已经交给传输、可能还在路上的部分（决定发什么）。会话另外记一份对方确认过的版本：对方最近一次 `Hello`，加上之后它发来的数据。链路断了，交给它的消息可能没送到：`SyncSession::forget_unconfirmed()` 把 `remote` 退回确认过的那份，`unsynced` 于是包括交出去、但对方没确认的修改（`Connection` 断线时调用，7.4）。

**传输出错**：`pump` 收消息时遇到传输错误，先把本轮出错前已经收到的数据导入，再返回错误（导入不需要连接；对方已经认为这些数据送到了，不导入就会丢修改，例如客户端发完最后几条修改马上断开）。本轮开头的定期 `Hello` 发不出去时也一样：照样先收、先导入，再返回错误。导入的事件照常通过 `Stage::subscribe` 发出，只是 `PumpOutcome` 随错误一起丢掉。`Relay` 有连接出错时多转一轮，让这些数据在同一次 `pump` 里转给其他连接。

发送时某个文档出错，其他文档照样发：它们已经算作发出（并入了 `remote`），而传输层可能只是这一条失败（共享目录里某个文档的日志写不进去），跳过它们就会留下没人补发的空洞（4.3）。全部发完再返回第一个错误。文档数据、在线状态一条消息放不下（`MessageTooLarge`）不算出错，也不算发出；`Hello` 放不下算链路出错。见第 3 步。

**补齐**：`SyncSession::is_caught_up(docs)`：对方在上次 `reset` 之后说过 `Hello`，并且它列出的、`docs` 里有的每个文档，本地版本都包含对方确认拥有的版本（`remote_versions()`：上面"确认过的"那份，它最近一次 `Hello` 加上之后它发来的数据；不含 `remote` 里我们交给链路、可能还在路上的部分）。问的是"对方有的我们是否都导入了"，我们发出去的本来就在本地版本里，用哪份结果都一样，用确认过的这份是不依赖这一点。本地没有的文档（`unknown_docs`）不等。重连之后它第一次为真，就是调用 `ConflictTracker::caught_up` 的时机（6.4）。链路断开（`forget_unconfirmed`）之后、下一次 `reset` 之前，它还按旧链路回答：用 `Connection` 时只在 `is_online()` 时看它（6.4）。

`SyncSession::behind(docs)` 列出它在等的文档：对方确认有、本地版本还不包含的（`docs` 里没有的不算）。通常是还在路上（第一次同步、对方的流量控制压着），到了就从列表里去掉。这可能和整个传输一样长：对方一个文档接一个文档地发，一个大工程层是一条消息（200 MB 经 10 Mbit/s 约 3 分钟），所以慢链路上第一次同步大工程时，文档会列好几分钟。一直列着的文档，可能这条链路上不会来了，原因只有对方知道：这个文档的修改一条消息发不下（第 3 步，比如 Hub 发给这个客户端的工程层超过上限：Hub 只跳过它、只在自己的日志里记一条，这一边收不到任何通知），对方发来的这里导入失败（`PumpOutcome::errors`），或者 Loro 因为缺依赖把操作挂起。这时 `is_caught_up` 整条链路都为假；`Connection` 的状态照样是在线、`unsynced` 为假（那说的是本地的修改）。这一边分不出这些和传输慢。所以界面在线时把列着的文档显示成"还没收到"（`Connection::behind`，7.3）。"没有进展"最多只是提示：`SyncStats::bytes_received` 要一整条消息到了才增加，一个大工程层是一条消息，整个传输期间它都不变（最长 Hub 的 `max_message` 256 MiB 除以链路速度：5 Mbit/s 约 7 分钟）。真正跳过了哪个文档只有 Hub 知道，记在它的日志里。等 `is_caught_up` 再调 `ConflictTracker::caught_up` 的，不能无限等（6.4"补齐一直完不成"）。

### 2.5 别人新建的工程层

工程层的层叠顺序在 `project.json` 里，不在 CRDT 里，所以协作者新建的工程层不会自动出现在本地层叠中。会话收到本地没有的文档时只报告（`unknown_docs`），由应用决定插到层叠的什么位置（`bae_sync::add_arriving_sublayers`，应用每次 pump 之后和 `read_logs`（4.9）都用它）。

**共享期间新建的工程层：记下位置，别人照着放**（`History::placements`、`History::place`、`Placement`）。

- **记录**：历史文档的根 map `placements`，工程层 ID → 它在创建者层叠里的位置（JSON：`above` 是紧挨在它上面的工程层，没有就是在最上面；`below` 是紧挨在它下面的；`seq` 是编号）。每个工程层只记一次。编号比记录时已知的所有编号都大（Lamport 时钟）。和命名版本一样不进撤销栈。
- **谁记、什么时候记**：
  - 应用在每次 pump 之前，把上次以来本机新建的工程层的位置记下来（`Document::record_placements`），和这次 pump 一起发出。“本机新建的”指开始共享或切回主线时层叠里没有、也不是别人那里来的。
  - 一次记几个时从强到弱记（`bae_sync::places_to_record`），每个都在紧挨着它上面的那个之下。
  - 只在主线上记（分支的层叠是它自己的，5.7）。要在线、可以写：只读成员新建的工程层不会发出去。离线时新建的，回到在线后按那时的位置记。共享文件夹和 Hub 都记：这条和一次普通修改一样，交给连接以后就不算未保存（`sublayers_made_while_sharing_a_folder_stack_the_same_for_both` 里两边都回到没有未保存修改）。
- **放**：收到别人的新工程层时，有记录就按记录放（`placed_index`）：
  - 放在 `above` 的正下方（没有 `above` 时放在最上面），越过那里编号比它大的（ID 一起比）。`above` 不在本地层叠里时，放在 `below` 的正上方，同样越过编号比它大的。两个都不在，按下面的老规则。
  - 同一次收到几个时，按编号从小到大放，后建的（知道前一个的）放在前一个之后。
  - 这是可复制增长数组（RGA）的插入规则：几台机器层叠原本相同、收到同样的几个新工程层，无论先后、分几次收到，最后的层叠都一样，也和创建者的一样。创建者记的编号比它知道的都大，所以创建者自己的层叠就是这个结果。
  - 两人同时在同一处各建一层，编号大的（编号相同时 ID 大的）在上面。
  - 验证：`a_recorded_place_puts_the_sublayer_where_its_creator_has_it`、`sublayers_made_at_once_end_in_the_same_order_everywhere`。应用层用真实共享文件夹和真实 Hub 各测一次（`sublayers_made_while_sharing_a_folder_stack_the_same_for_both`、`sublayers_made_while_sharing_through_a_hub_stack_the_same_for_both`）：一层建在最上面，一层建在两层中间，再两人同时各建一层，两边的层叠和合成结果都一样。命令行读共享文件夹（4.9）得到的层叠也一样：`collab::read_shared` 没有拿到历史文档时自己读文件夹里的。
- **工程层先到、位置后到**：历史文档可能比工程层晚到。这时先按老规则放，记下它还没有位置（`Placing::unplaced`），位置到了以后移过去（`a_sublayer_whose_place_comes_later_moves_there`）。旧版 BAE 建的工程层不会有记录，一直按老规则放。
- **老规则**（没有记录：旧版 BAE 建的，或者共享以前就有的；`bae_sync::arriving_sublayer_index`）：
  - 一般的工程层加在最弱的一端。
  - Agent 的提案层（`agent/…`，`SublayerId::is_agent_proposal`）加在最强的一端，和提议的那台机器上一样，提案的值才盖得住 root。最强一端已经有提案层时按 ID 排序，几台机器各自收到别人的提案层后，顺序相同（`a_collaborators_proposal_layer_arrives_on_top`，`proposal_layers_arrive_on_top_by_id_others_below`）。新版 BAE 建的提案层也记位置，按记录放；提案层建在最上面，放下来也在最上面。
  - 以前提案层也加在最弱的一端，在协作者那里被 root 盖住，命令行渲染也没有提案，只有提议的那台机器看得到（#1125）。以前别的工程层到了对方那里排在最下面，它改的东西可能被原有的内容盖住，两边看到的结果不同。
- **不做的**：层叠顺序整体同步（`project.json` 进 CRDT）。各台机器的层叠仍是各自的：只有新工程层放在哪里跟着创建者，别人以后调整顺序不跟着变。
- **新旧共存**：协议版本不变。旧版 BAE 和旧版 Hub 不认识 `placements`，照常同步和保存历史文档（Loro 原样保留不认识的根容器），不记也不读，别人的新工程层照老规则放（`services/bae-hub/tests/branches.rs` 的 `a_client_that_does_not_know_placements_syncs_as_before`）。没有 `placements` 的旧历史文档读出空（`placements_are_recorded_once_and_read_back_everywhere`）。

**从 Hub 加入时的层叠顺序和路径映射**（`History::layout`，`Layout`）。

共享文件夹的加入者打开文件夹里的 `project.json`，有共享的人保存时的层叠顺序和路径映射；Hub 上没有 `project.json`，从 Hub 加入的人以前只能按工程层到达的顺序叠，也没有路径映射，多个工程层时合成结果可能和共享的人不同。现在：

- **发布**：历史文档的根 map `layout` 存一份层叠顺序（`stack`，ID 的 JSON 数组，最强在前）和路径映射（`path_mappings`，JSON），写者胜。经 Hub 共享、在主线上的人，自己的层叠或路径映射变了就发布一次（共享文件夹不发布：加入的人打开文件夹里的 `project.json` 就有；文件夹只在回答我们的 `Hello` 时说它有什么，发布的这条要到下次重连才算对方确认，期间项目会显示为有未保存的修改，Hub 每几秒就确认）（`History::set_layout`，和命名版本一样不进撤销栈）：开始共享时一次，之后每次自己调整顺序、新建或删掉工程层、改路径映射时。别人新建的工程层到了本地、被加进层叠，不算自己的变化，不发布。只读成员不发布。
- **加入**：用 文件 ▸ 协作 ▸ 加入 Hub 项目… 加入的（新建的空项目，`Document::join_hub`），等历史文档里有了 `layout`，就照它排已有的工程层（`bae_sync::follow_layout`），路径映射为空时用它的；之后到的工程层放到它排的位置（`arriving_sublayer_index_in`），它没列的按上面的规则（有位置记录的按记录）。照它排一次之后，本机的层叠就是本机的：共享的人之后再调整，加入的人不跟着变，下一次加入时才一致。还没有 `layout`（只有旧版 BAE 共享过的项目）时，不照它排，自己也不发布，以免盖掉之后别人发布的。
- **为什么只在加入时取一次**：层叠是每个客户端自己的（本节开头），自动快照"有没有变化"也按本机自己的层叠判断（5.5）；一直跟着别人的顺序走要改这条原则，没有做。
- **新旧共存**：协议版本不变。旧版 BAE 和旧版 Hub 不认识 `layout`，照常同步和保存历史文档（Loro 原样保留不认识的根容器），自己不发布也不照它排（`a_client_that_does_not_know_the_layout_joins_as_before`）。
- **验证**：
  - `apps/bae` 的 `joining_through_a_hub_takes_the_sharers_stack_and_path_mappings`：真实的 Hub，共享的人有三个工程层（含一个提案层）且调过顺序，还设了路径映射。加入的人的层叠顺序、合成出来的值、路径映射都和共享的人一样；共享的人再调整顺序，之后加入的人拿到新的顺序，先加入的人不变。
  - `tests/history.rs` 的 `a_published_layout_is_read_back_everywhere`：存盘、加载、同步之后都一样；发布同样的内容不写新操作。
  - `docs.rs` 的 `a_published_layout_places_and_orders_sublayers`。应用把它加进 Stage 后（`Stage::insert_sublayer`），会话下一次 `pump` 会因为"出现新文档"发 `Hello`，远端随即把内容补过来。

**协作者的显示名字**（`History::names`、`set_name`，#1158）。

提示和汇总以前写的是作者的账户名（`user:` 后面那段），不是对方在首选项里填的名字。现在：

- **记录**：历史文档的根 map `names`，作者 ID → 显示名字，写者胜。每个人在共享、在线、可以写的时候，首选项里的名字和 map 里记的不一样就写一次自己的那一条（`Document::publish_name`，pump 之前，和 `layout` 一样随这次 pump 发出）；名字留空就删掉自己的那一条。每条连接、每次改名只核对一次：同一个人在两台电脑上填了两个名字，不会来回改写，后写的留下。不分主线和分支（历史文档是整个项目的）。共享文件夹和 Hub 都写：它只是一次普通修改，交给连接以后就不算未保存（`the_names_people_go_by_reach_the_others` 里两边都回到没有未保存修改）。只读成员不写（`a_read_only_member_writes_no_name`）。
- **显示**：`bae_ui::history::author_label_named` 统一决定怎么叫一个人：自己是“你”，Agent（`agent:` 开头）照旧；别人按 历史文档里记的名字 → 在线状态里的名字（`Collaborator::author` 对上 `PresenceState::user`）→ 账户名 的顺序（`crate::collab::author_names`，外壳把结果放在 `AuthorNames` 资源里，每次 pump 和在线名单变化时更新）。状态栏的冲突提示、“离线期间的修改”、版本历史的作者列和详情、历史面板都用它。Agent 接手和提案的提示只写 Agent 的名字（来自提案层的 ID），没有人名。
- **新旧共存**：协议版本不变。旧版 BAE 和旧版 Hub 不认识 `names`，照常同步和保存（Loro 原样保留不认识的根容器），自己不写也不读，照旧显示账户名；没有 `names` 的旧历史文档照常读（`names_are_written_by_their_authors_and_reach_the_others`）。

### 2.6 线程

`SyncSession::pump` 在持有 `Stage` 的线程上调用，不做阻塞 I/O。共享目录、网络的 I/O 由传输层放在后台线程里做，通过队列交给会话：`ThreadedTransport::spawn(内层传输, tick, on_receive)` 把任何会阻塞的传输搬到后台线程，收到消息后调用 `on_receive`（接到"请求重绘 / 尽快 pump"上）。

`ThreadedTransport` 的 `send` 只是放进队列，内层传输发送失败要等之后的 `recv` 才报告。内层传输的失败里只有一种在 `send` 里直接返回：消息超过内层传输的 `max_message_size()`（`spawn` 时读一次）时，`send` 返回 `MessageTooLarge`，不放进队列，也不计入 `backlog()`。以前它进了队列，后台线程发送失败，再从 `recv` 报告，会话当成链路断了（`a_message_over_the_limit_fails_at_once_and_the_link_goes_on`）。另外，`close()` 之后或后台线程已经结束时，`send` 返回 `Closed`：链路已经断了。后台线程在内层 `recv` 报了 `Closed`（比如对方关闭了连接，`recv` 也报告它）或内层传输 panic 时结束（程序错误；这时 `recv` 只报 `Closed`，panic 信息在日志里）；别的接收错误不结束后台线程。它的 `backlog()` 是队列里还没交给内层传输的字节数加上内层传输自己的积压（后台线程每轮更新一次）；`backlog()` 报告过大于 0 之后，队列和内层传输都清空时，后台线程也调用一次 `on_receive`（在清空它的那一轮结束时，最晚再晚一个 `tick`），让因为积压暂停发送的会话（2.4 第 4 步）接着发。以前只在积压撑过后台线程一整轮时才叫醒：最常见的情况（发出一个大文档，其余的暂停，后台线程一轮就写完）反而叫不醒，只靠 `on_receive` 来 pump 的应用要等到别的事触发 pump 才接着发（`a_session_held_back_by_the_queue_is_woken_when_it_drained`）。内层传输自己的积压（`HubTransport` 的写缓冲）要降到 0 才叫醒，不是降到 `max_backlog` 以下就叫；应用定时的 pump 会更早接着发。`Transport::close()` 等后台线程把队列里的消息都交给内层传输，再关闭内层传输（调用它的 `close`），然后返回 `recv` 还没报告的第一个错误。关闭前想知道最后几条有没有送到，就调用 `close`。丢弃时同样会等队列交给内层传输，但不关闭内层传输（直接丢弃），也看不到错误。`close` 的默认实现什么都不做，只适合 `send` 返回前就做完 I/O 的传输；`HubTransport` 等对方确认关闭（3.1），`DirTransport` 还有日志落后时报错（4.3）。

会阻塞的不只是收发：`DirTransport::open` 要在共享目录上建目录（第一次加入时）、拿锁，锁被占用时最多重试 2 秒（4.7 的清理删别人的文件时会短暂拿住对方的锁）才报 `ClientIdInUse`；`HubTransport::connect` 最多等 `timeout`。两者都要在后台线程上调用（比如之后运行 `ThreadedTransport` 的那个线程），不要在界面线程上。

`ThreadedTransport::stalled()`：队列里有消息、后台线程却一条都没交给内层传输的时长（没有消息在等时为 0）。它很长，说明后台线程卡在一次读写里（NAS 不响应），交出去的消息还没上路（7.4）。`stuck(after)`：消息等了至少 `after`（有消息在等时就是 `stalled() >= after`；没有消息在等时总是假，`after` 为 0 也一样），为真时还让后台线程在这次卡住结束（它又交出了一条消息；卡住期间又排进来的消息从这时起重新算等了多久，卡到显示出来时一般至少有一次在线状态心跳）之后调用 `on_receive`，在这一轮发完、接着读之前（卡住之后的第一次读马上轮询共享目录，刚恢复的共享目录可能又要好一会儿）：把链路显示成卡住的一方不用按时 `pump` 也看得到它结束（`Connection` 用它判断 `io_stall`，7.4；`what_the_sends_changed_wakes_before_the_next_read`）。

`Transport::notes()`（`LinkNotes`）：传输层绕过了、没有让链路失败的问题，给界面显示：`last_error`（最近一次跳过的问题，例如读不了的日志、网络抖动；之后的问题替换它，问题过去了也不清除，所以按"上一次的问题"显示）和 `not_written`（收下修改却不写、或者还没写的文档和原因，4.3）和 `not_compacted`（快照太大、所以不压缩的文档，只是提示，4.3）。默认没有；`DirTransport` 有。`Transport::notes_seq()` 是一个计数，`notes()` 可能变化时就变：`ThreadedTransport` 的后台线程在每次调用内层传输之后比较它（一次整数比较），变了才复制，在把这次调用收到的消息交出去之前，所以共享目录第一次扫描发现的情况在它的 `Hello` 到达时已经能看到。复制之后它也调用 `on_receive`（和收到消息一样：发送改变的，在这一轮的发送都交出去之后、接着读之前；读改变的，在这一轮结束时），所以没有消息、只有 notes 变了时，下一次 `pump` 也看得到，应用不用为此按时 `pump`（`changed_notes_wake_the_stage_thread`）。变没变看的是 notes 本身：内层的 `notes_seq` 变了、notes 却和复制过的一样时（共享目录里有一个读不了的日志时，每次轮询都把同一个错误再设一遍），不复制，它自己的 `notes_seq` 不变，也不叫醒：空闲的应用不会每次轮询（默认每秒）都被叫醒一次（`notes_changed_in_a_receive_wake_once_and_the_same_notes_never`）。`Connection::link_notes()`（7.3）和 Hub（`Relay::peer_notes`，10）读它。

`Transport::set_held_docs(docs)`：会话还持有的文档（`DocSet::doc_keys()`）。`Connection::close` 在最后一次 `pump` 之前给（7.7）。`ThreadedTransport` 把它和消息放在同一个队列里，按顺序交给内层传输：在它之前发的之后，在之后发的和关闭之前；它不是消息，不算积压，也不算卡住；关闭之后给的不管（`held_docs_reach_the_inner_transport_in_order_with_the_messages`）。默认什么都不做，共享目录只在 `close()` 里用它（4.3）；从来没给过时所有文档都算（Hub 的存盘链路不给）。

同一轮 `pump` 里同一个文档收到的多条数据合并成一批导入（`DocSet::import_batch`），`Stage` 只重建一次镜像、只发一个事件。

## 3. Hub 中继（`Relay`）

- `Relay` 持有一份 `MemDocs`（每个文档一个 Loro 文档，收到未知文档时自动创建），每个连接一个 `SyncSession`。一个客户端发来的增量导入后，其他客户端的会话在下一轮 `pump` 时发现本地版本变了，就把对方缺的部分发过去。
- `Relay::pump` 在同一次调用里最多循环 4 轮，让一个客户端的修改在一次调用内转发给其他人。
- Hub 用 `MemDocs::load` 恢复持久化的快照，用 `docs().export_snapshot` 保存。Hub 重启丢了数据也没关系：客户端重连后对方 `Hello` 里版本变小，客户端会把缺的重新上传。
- 传输出错的连接会被断开（`RelayOutcome::disconnected`）。文档数据（增量、快照回答）和在线状态一条消息放不下不算传输出错（2.4 第 3 步）：Relay 只对这个连接跳过这个文档（或某个发送者的在线状态），错误在 `RelayOutcome::errors` 里，连接不断。比如工程层是一点点改大的，超过了 Hub 的 `max_message`，新加入的客户端缺整段：以前 Relay 一发就断开它，它重连后又被断开，别的工程层也拿不到。Hub（10）为此写一条 warn：跳过时一次，再试仍放不下时再一次（2.4 第 3 步）。`Hello` 放不下仍算传输出错，断开这个连接（只在客户端说它收的比 Hub 的 `Hello` 还少时发生）。例外是没说自己收多少的客户端（握手里没有 `x-bae-max-incoming`，3.1：比这个改动早的版本）：它没有 `behind`，看不出缺了什么，工程层被跳过时链路照样在线、徽章是绿的，这个工程层却一直不更新。所以 Hub（`services/bae-hub` 的 `PeerLink`）对它照旧断开连接，和以前一样，客户端显示链路失败、重连（`a_document_too_large_drops_only_a_client_too_old_to_show_it`）。说了自己收多少的客户端照旧只跳过。
- **Hub 关停时先读完客户端发来的**：`Relay::start_closing(handle)` 让一个连接的传输开始关闭（`Transport::start_closing`，3.1）：不再给它发任何东西，`pump` 照常导入、转发、写盘它发来的，直到它也关闭，那时它在 `disconnected` 里（`Closed`）。Hub（10）关停时，对每个客户端都先这样做，再接着 `pump`，直到每个客户端都回应了，或者过了 2 秒（`CLIENTS_CLOSE_WAIT`：客户端一般一个往返就回应，不回应的是死链路，照旧断开）。然后才最后一次 `pump`、`flush`、关工程目录。多个工程同时关停，各自的等待不累加。卸载空闲工程时已经没有客户端，不用等。以前 Hub 关停时最后 `pump` 一次就断开所有连接：最后一次 `pump` 之后才到的修改没人读；客户端恰好同时在关闭连接的话，会把 Hub 的关闭帧当成对自己的回应，关闭报成功，而那几条修改其实丢了。现在客户端在看到 Hub 要走之前发的，Hub 都读到、写进工程目录（`services/bae-hub` 的 `a_shutdown_reads_what_clients_sent_until_they_answer`：一条只在 Hub 最后一次普通读取之后才到的修改，关停之后在工程目录里；不回应的客户端也只多等 2 秒，它送到的照样写进去）。
- **按连接设置会话**：`Relay::connect` 给每个连接同样的设置（`Relay::peer_config()`：Relay 自己的 `ClientId` 和 `hello_interval`，其他为默认值）。`Relay::connect_with(transport, config)` 给某个连接单独设置，一般从 `peer_config()` 改起。`config.client` 一律换成 Relay 自己的 ID（Relay 对所有连接都是同一个客户端，各会话也靠它认出自己的在线状态）。
  - Hub（10）给每个客户端连接的会话设 `max_backlog` = 连接的 `HubLimits::max_backlog`（`HubConfig::limits`，`hub.toml` 的 `[limits]`）。
  - Hub 用它接工程目录（`DirTransport`）：`min_send_interval` 默认 300 ms（`HubConfig::store_send_interval`）、`hello_interval = None`（4.5 的推荐设置）。客户端照常每次 `pump` 立即收到修改，只是写盘合并了：测试里 100 步的拖动，`hub.log` 从 101 条记录降到 3 条。最后一个客户端断开时 Hub 立即 `Relay::flush()`：没人在编辑，合并没有意义，而没有连接时的轮询间隔（500 ms）比写盘间隔长。
  - 有连接设了 `min_send_interval` 时，丢弃 Relay 之前要先 `pump` 再 `Relay::flush()`（对每个连接调用 `SyncSession::flush`），否则被推迟的最后几次修改永远发不出去。`Relay::close_peer(handle)` 先让这个连接的传输把已经发出的消息交付完（`Transport::close`，见 2.6）并返回出错情况，再断开它。Hub 卸载工程、退出时都这样做：`pump`、`flush`、对工程目录 `close_peer_with_notes`（`close_peer` 加上关闭之后的 `Transport::notes`），按关闭之后的 notes 报告哪些文档的修改没保存、为什么（4.3"Hub 的报告"），没有可列的文档时只记最后几次写盘失败。
  - 验证：`tests/convergence.rs` 的 `a_peer_with_its_own_session_settings`（单独的发送间隔和 `Hello` 间隔生效、`flush` 立即发出、`ClientId` 用 Relay 的）和 `closing_a_threaded_peer_reports_its_last_writes`（`close` 返回前队列里的消息都已交付；最后一次 `pump` 之后才失败的写由 `close_peer` 报告）；`services/bae-hub/tests/hub.rs` 里把写盘间隔设成 1 分钟，拖动只能靠 `flush` 写出：拖动后立即退出 Hub（客户端还连着）、最后一个客户端断开（工程不卸载）、工程被卸载，三种情况重新加载后每一步都在。

### 3.1 WebSocket 传输（PR E，feature `hub`）

- `HubTransport::connect(url, token, timeout)`：`url` 形如 `ws://nas.local:7341/projects/<工程>`，路径和查询参数怎么选工程由 Hub（10）决定；`token` 作为 `Authorization: Bearer <token>` 发送。Hub 用 HTTP 错误拒绝握手时返回 `SyncError::HubRefused { status, message }`（`message` 是 Hub 返回的 `{"error": …}`，没随响应头一起收到时是状态码的标准说明），`Connection` 据此区分要用户处理的失败（7.4）。暂时只支持 `ws://`（局域网），`wss://` 报错。主机名解析出的每个地址都试，IPv4 优先（Hub 默认只监听 `0.0.0.0`，而 `localhost`、`nas.local` 常常先解析出 IPv6 地址），`timeout` 在剩下的地址之间平分。
- **读写权限**：Hub 在握手响应里带 `x-bae-access: read|write`（`ACCESS_HEADER`）。服务端用 `HubTransport::accept_granting(stream, token, limits, access)` 发出，客户端用 `HubTransport::access()` 读出；没有这个头（旧 Hub、`accept` / `accept_with`）是 `Access::Unknown`；`Connection` 这时再用同一个令牌 `GET /v1/status` 问一次（7.5）。
- **接收上限**：握手的请求和响应都带 `x-bae-max-incoming: <字节数>`（`MAX_INCOMING_HEADER`），是这一端的 `max_incoming`（下面的"上限"）。另一端发送时用自己的 `max_message` 和它中较小的那个（`HubTransport::max_message_size()`；对方说的值用 `peer_max_incoming()` 读出）。所以 Hub 配了更小的 `max_message_mib`、只读连接的上限更小、以后默认值变了时，客户端自己跳过放不下的文档（2.4 第 3 步），不再发出去、被 Hub 断开、重连后再发，一直循环；Hub 也不会给客户端发它收不下的消息。没有这个头、或者值不是正整数（旧版本）时照旧：发送上限就是自己的 `max_message`。旧版本不认识这个头，直接忽略，所以新旧两个方向都兼容。连接后用 `set_limits` 调小 `max_incoming` 不会告诉对方。
- 一条协议消息就是一个 WebSocket **二进制帧**；文本帧、ping/pong 忽略（pong 自动回复）；解码失败或未知类型的帧跳过；收到 close 帧或连接断开返回 `SyncError::Closed`。
- 握手后套接字是非阻塞的，`send` 写不完的部分留在缓冲区，在之后的 `recv` 里继续发。`recv` 继续发时写失败（比如对方发完最后一条就断开，我们还在给它发东西，连接被重置），先把已经收到的消息读完，再报告错误：对方认为它们已经送到了。这只是尽力而为：Windows 收到重置时会丢掉还没读的数据，所以客户端结束时要调用 `close`（等对方确认关闭，见下）。应用里套一层 `ThreadedTransport`：`ThreadedTransport::spawn(HubTransport::connect(..)?, Duration::from_millis(2), 请求重绘)`。
- **上限**（`HubLimits`，每个连接一份；`connect_with` / `accept_with` / `set_limits` 可改）：
  - `max_message`：本端发送的单条协议消息的上限，默认 256 MiB。消息不分片，所以对方要能收下这么大的一帧（tungstenite 默认单帧 16 MiB，超过 16 MiB 的工程层快照会被对方拒收、断线、重连后再发同一条，一直卡住）。对方在握手时说了它的上限（`x-bae-max-incoming`，见上）时，按两者中较小的发。发送超过上限的消息时 `send` 直接返回 `MessageTooLarge`，不发出去，也不排队，链路照常能用；会话只跳过这个文档，其他文档照发（2.4 第 3 步）。
  - `max_incoming`：接受对方的单条消息（也是单帧）的上限，默认也是 256 MiB；对方的 `max_message` 不能比它大。超过时读到帧头就报错、断开连接，不会先把整条收进内存。握手时告诉对方，新版本的对方不会发更大的消息；不说的旧版本，它的 `max_message` 不能比这里大。Hub 对只读连接默认只收 16 MiB（`HubConfig::read_only_max_incoming`，10），只读令牌不能让 Hub 收下和可写连接一样大的消息。只读客户端的会话应该设 `send_data = false`（2.4 第 5 步），只发 `Hello`、在线状态和快照请求，不受这个上限影响（对方的 `max_message` 不能比 `max_incoming` 大，说的是会发出去的消息）。上限不能太小：`Hello` 里每个文档一个版本向量，每个（文档，Loro peer）大约 11 字节，每次编辑会话都会给它编辑过的文档加一个 peer（1 MiB 大约 9.5 万对）；不知道自己只读的客户端还会发本地的修改，超过上限就每次连上都被断开、重连、再被断开（`viewers_with_large_local_edits_stay_connected`）；新版本的客户端从握手知道这个上限，放不下的修改、在线状态自己跳过，不会被断开；但 `Hello` 本身放不下时连不上（会话的 `pump` 返回 `MessageTooLarge`，`Connection` 报 `Failure::LimitTooSmall`，2.4 第 3 步）。
  - `max_backlog`：流量控制。会话在积压超过它时不发文档数据（2.4 第 4 步，Relay 的每个会话都这样），所以读得慢的对方那里最多积压 `max_backlog` 加一条消息，再加上这期间的 `Hello`、在线状态和快照回答（都很小，或者很少；一次快照回答可能是一条增量加快照，2.4 第 4 步）。它同时是"对方不再读"的判断：积压超过 `max_backlog`（默认 16 MiB）、并且 `stall_timeout`（默认 30 秒）内一个字节都没发出去，`send` / `recv` 报错（"peer is not reading"），`Relay` 随即断开这个连接。只要对方还在读，积压多少都不断开（低于下面的硬上限时）：一个大工程层就要积压这么多，按积压量断开的话，重连后又是同一条，永远同步不完。
  - `max_unsent`：硬上限，默认 528 MiB（`HubLimits::max_unsent_for`：两条 `max_message` 加 `max_backlog`）。哪一次 `send` 会让积压超过它，这次就失败，之后这个连接一直失败（`Relay` 断开它）。积压为 0 时不超过 `max_message` 的消息总能发出去。它至少要有 `max_message + max_backlog`：被流量控制暂停的会话可能合法地留下这么多（最好留出一条快照回答，就是默认的算法）；这样守流量控制的会话到不了它，它挡的是不守的发送（反复发快照请求、关掉了流量控制的会话）。快照回答不受流量控制，而且可能是两条消息（先是对方缺的修改，包括被流量控制推迟的，作为一条增量，再是快照，2.4 第 4 步）：被暂停时对方要一次快照，就可能超过默认的上限、被断开。BAE 客户端不向 Hub 要快照（只有共享目录的传输层向自己的会话要），只有别的客户端会这样。Hub 的 `[limits]` 不写 `max_unsent_mib` 时按 `max_unsent_for` 跟着另外两个算，写得比 `max_message + max_backlog` 小、或者 `max_message` 超过客户端能收的 256 MiB 时拒绝启动（10，`limits_fit_together`）。
  - 所以每个连接写缓冲占的内存：正常最多 `max_backlog` 加一条消息（默认最坏 16 + 256 MiB，工程层越小越少），无论如何不超过 `max_unsent`（`max_unsent` 不小于 `max_message` 时；积压为 0 时一条消息总能发出去）。（系统的套接字缓冲另算，由系统限制。）之前写缓冲没有上限、只在停滞时断开，而读得慢的客户端每 5 秒一个 `Hello` 就让 Relay 把它缺的再排一份：经 VPN 加入一个 200 MB 的工程，NAS 每 5 秒多排约 200 MB，很快内存不够。
- **静默**：`set_idle_timeout(Some(时长))` 之后，这么久一个字节都没收到，`recv` 就报错（"nothing received"）。对方断电、VPN 或 Wi-Fi 断开时不会有重置，TCP 可能要很多分钟才发现，我们发的东西一直堆在内核缓冲区里。大消息只要字节还在到就不算静默。默认不开；`Connection` 默认 20 秒（Hub 每 5 秒给每个客户端发 `Hello`）。Hub 一侧给每个客户端设 60 秒（`PeerLink`，`HubConfig::peer_timeout`），同样按字节算：上传一条很大的消息超过 60 秒也不会被断开。只报告一次，之后 `recv` 返回 `SyncError::Closed`（`ThreadedTransport` 的后台线程就此结束，不会每个 tick 都报一次、唤醒一次）。
- `close()`：把缓冲区里剩下的消息和 close 帧发完，然后一直读（读到的丢掉），直到对方回应 close：这时对方已经读完我们发的一切，本端也没有没读的数据，关掉套接字不会重置连接（重置可能丢掉对方还没读的数据）。`stall_timeout` 内一个字节都没发出去就放弃，返回错误。丢弃 `HubTransport` 时只做一次不阻塞的关闭，不保证送到。
- `start_closing()`（`Transport::start_closing`，Hub 关停前对每个客户端调用，见第 3 节）：把关闭帧排进去（套接字收得下就马上发出，其余在之后的 `recv` 里发），之后的 `send` 丢掉，`recv` 照常交出对方在看到我们的关闭帧之前发的东西，直到对方的关闭帧到了才报 `Closed`（对方的回应，或者对方自己的关闭和我们的交叉）。WebSocket 按顺序交付，所以这时对方在它之前发的都读到了；tungstenite 在我们先发了关闭帧之后仍然交出数据帧。链路已经出错时返回假、什么都不做；默认的 `Transport::start_closing` 返回假。客户端在 Hub 关停的同时关闭连接时，它的关闭照样成功（Hub 的关闭帧回应了它的），Hub 也读到了它最后发的（`a_hub_going_away_reads_the_edits_of_a_client_closing_at_the_same_time`）；没在关闭的客户端把 Hub 的关闭帧当作链路关了（离线，之后重连），丢弃链路时回应，Hub 读到它之前发的（`a_hub_going_away_reads_the_edits_of_a_client_until_it_answers`）。
- **兼容**：不改协议。回应关闭帧是 WebSocket 自己的关闭握手，任何版本的客户端都会回应（`HubTransport` 收到关闭帧报 `Closed`，丢弃时回应），所以新 Hub 对旧客户端一样有效。旧 Hub（这个改动之前的，包括 v0.1.x）关停时照旧最后 `pump` 一次就断开：这时客户端在 Hub 关停的同时关闭，关闭成功也不保证 Hub 读到了最后几条。另一种办法是客户端关闭前发一个带 `seq` 的 `Hello`，等 Hub 的 `ack` 覆盖它再关：会话不立即回应 `Hello`（只按 `hello_interval` 发，Hub 是 5 秒），所以要么关闭多等最长 5 秒（应用退出时所有链路一共只等 5 秒），要么改协议让 Hub 马上回，旧 Hub 一样做不到；而且 Hub 也得先读完才能回，所以没选它。
- 断线后：重新 `connect`，换掉传输，调用 `SyncSession::reset()`；双方 `Hello` 之后自动补齐（Hub 丢了数据也能补回去）。
- `HubTransport::accept(tcp_stream, token)` 是服务端一侧，给测试和简单工具用：`tests/hub.rs` 里用 `Relay` + `accept` 写了一个几十行的阻塞式参考 Hub。
- 验证（`cargo test -p bae-sync --features hub`）：3 个客户端经真实 WebSocket（回环）随机编辑后收敛、在线状态可见；一次修改从一个客户端经 Hub 到另一个客户端的延迟中位数 2.9 ms（最大 5.3 ms）；错误或缺失的 token 被拒（401）；Hub 重启并丢失全部数据后，客户端发现断线、离线继续编辑、重连新 Hub 后收敛，新加入的客户端拿到完整工程。对方读得慢（每 25 ms 读一条）时，一次发出的 10 条 3 MiB 消息全部送到，积压远超 `max_backlog` 也不断开；完全不读的对方在 `stall_timeout` 后被断开；积压超过 `max_unsent` 时连接失败，之后一直失败（`no_more_than_max_unsent_waits`）；读得慢的新客户端（每 100 ms 读一条 2 MiB 的消息，每次都发一个带 `ack` 的 `Hello`）经 `Relay` 拿到 20 MiB 的工程：Relay 那边最多积压约 3 MiB，文档数据正好发出一份；关掉流量控制时积压约 16 MiB（其余在系统套接字缓冲里，测试失败在积压上），发出的仍是一份，因为重发由 2.4 第 2 步的"在路上"记录挡住（`a_slow_reader_is_not_flooded_by_its_own_hellos`，积压超过 `max_backlog` 加一条消息、发出超过 1.25 倍都算失败。没有这些记录时，关掉流量控制发出五六倍、积压 50–60 MiB；开着时 Linux 上约 1.4 倍：积压清空时还在套接字缓冲里的部分再发一次，缓冲更大的平台更多）；对方发完最后一条就重置连接时（我们还在给它发 40 MiB），那一条照样读到；`ThreadedTransport(HubTransport)` 的 `close` 返回时，最后一条 20 MiB 的消息已经送到；握手响应里的权限 `read`、`write` 原样读出，不发时为 `Unknown`（`tests/hub.rs`）。超过 `max_message` 的消息 `send` 返回 `MessageTooLarge`，之后的小消息照常送到（`messages_larger_than_one_default_frame_get_through`）；`ThreadedTransport(HubTransport)` 的客户端（上限设成 64 KiB）有一个 256 KiB 的修改：只报一次错，另一个工程层照常同步，链路不断（`a_document_over_the_message_limit_is_skipped_and_the_link_stays`；以前链路在后台线程上失败）。真实 Hub 一侧见 `services/bae-hub/tests/hub.rs` 的 `a_document_too_large_for_one_client_does_not_drop_its_link`。握手的接收上限：两边各自读出对方的值，发送上限取较小的（`each_side_sends_at_most_what_the_other_takes`）；Hub 的上限是 64 KiB、客户端用默认设置时，客户端自己跳过 256 KiB 的修改、只报一次错，另一个工程层照常同步，链路不断（`a_client_skips_what_a_hub_with_a_smaller_limit_would_not_take`；没有这个头时客户端发出去，Hub 断开链路）；不发这个头的旧 Hub（直接用 tungstenite，上限 64 KiB）照旧按客户端自己的 `max_message` 发，旧 Hub 收到 128 KiB 时报错；旧客户端照旧按 Hub 自己的 `max_message` 收（`peers_that_do_not_say_keep_the_old_limits`）。只读连接见 `services/bae-hub/tests/hub.rs` 的 `read_only_connections_cannot_send_large_messages`。
- **多进程验证**（`services/bae-hub/tests/multiprocess.rs`）：真实的 `bae-hub` 程序和每个客户端各占一个进程，经本机回环的真实套接字同步。客户端用应用自己的代码（`HubTransport` + `ThreadedTransport` + `SyncSession`），是测试程序自己再启动一次（只运行 `mp_child` 这个入口，靠环境变量 `BAE_MP_ROLE` 区分；不另外发布程序），父进程经标准输入输出发命令、收结果（`crates/bae-sync/tests/common/procs.rs`）。进程用 `Child::kill` 杀掉：Windows 上是 `TerminateProcess`，Unix 上是 `SIGKILL`，进程里什么清理都不做。子进程在标准输入关闭时退出；`bae-hub` 也由这样一个子进程启动和杀掉，它退出前先杀掉 Hub，所以测试进程自己死掉（CI 超时、abort）时不留下占着端口和数据目录的进程。测试失败（panic）时丢弃的子进程也先关标准输入、给它 5 秒自己退出，之后才杀：以前直接杀，等 `listening` 超时的启动里，Hub 还没交给 `Hub`、守护它的子进程被直接杀掉，来不及先杀 Hub，Hub 就一直占着端口和数据目录（`a_hub_start_that_times_out_leaves_no_hub_running`：Hub 起来了但不报 `listening`，超时后它的端口不再接受连接，同一个数据目录马上能再起一个 Hub）。子进程的主循环每一轮把排队的唤醒合并成一次处理，落后时也不追赶编辑进度，所以机器很忙时父进程的命令照样很快得到回答。
  - 测试客户端不定期发 `Hello`（应用会发）：重连后只有 `SyncSession::reset` 让双方交换版本，`reset` 不起作用时测试就失败，而不是被下一次定期 `Hello` 掩盖。
  - 3 个客户端进程随机编辑后收敛，和最后加入的新客户端一致。
  - 编辑中途杀掉 Hub 进程：客户端发现断线，离线继续编辑；在同一个数据目录和端口重新启动 Hub 后重连（新连接 + `SyncSession::reset`）并收敛。客户端一直编辑，重连之后再各编辑至少 20 次才叫停（以前每个客户端只排了 400 次编辑，机器很忙时杀掉 Hub 时可能剩不到要求的 20 次离线编辑，要等满 90 秒才失败）。Hub 在同一端口重启：旧 Hub 死后、新 Hub 起来之前，同一个测试程序里并行的其他测试绑定端口 0 时，系统有极小的可能正好分到这个端口，重启就会重试满 60 秒后失败（代码里有注释）。Hub 没来得及写盘的部分由客户端重新上传，任何客户端的修改都不丢。之后客户端全部退出，Hub 的磁盘成了唯一的副本：等日志里的版本包含全部修改后再杀掉 Hub、重新启动，新客户端单独从它拿到完整工程；数据目录里没有残留的临时文件或改名留着排查的日志。
  - 编辑中途杀掉客户端进程，用同一个 `ClientId` 重新启动：一个从它之前保存的状态开始，一个从基础工程开始。从保存的状态开始的那个之前一直离线编辑（它的 Hub 地址不应答），所以保存的修改别处都没有，只能靠重启后上传。两个都追上进度并继续编辑；已经经过 Hub 的修改、保存过的修改都在（保存之后还没发出去的修改随进程一起丢失）。
  - 客户端和 Hub 之间放一个故障代理（测试进程里的线程）：每个连接活 50–500 ms 后被切断，有时切在一帧中间；每段数据在两个方向上随机延迟 0–15 ms。每个客户端都要重连好几次，故障停止后收敛，不丢修改。TCP 连接内部不会丢失、重复、乱序，所以这一层能出现的故障就是断线和延迟；单条消息的丢失、重复、乱序已经在 `crates/bae-sync/tests/convergence.rs`（`SimNet`）里在进程内验证。
  - 默认的 5 个测试（不算 `mp_child` 入口）并行共约 2.3 秒（本机 debug，4 个 CPU；只用 1 个 CPU 时约 6 秒），等待都用轮询加期限，期限按慢的 CI 机器放宽。`--ignored` 的长时间测试 `soak_hub_and_client_kills_with_a_faulty_network`（`BAE_MP_SOAK_SECS`，默认 60 秒）随机杀 Hub、杀客户端、开关故障。

## 4. 共享目录模式（PR B）

工程目录放在 NAS 的 SMB/NFS 共享上，不需要服务器。

### 4.1 目录

```text
MyFilm.bae/
  sublayers/<工程层>.loro            基础快照（Project::save 写，02 负责）
  updates/<文档>/<client-id>.log     每个客户端只追加写自己的日志
  updates/<client-id>.lock           会话期间持有的建议性文件锁（尽力而为）
  updates/<client-id>.tmp-*          写权限探测（7.5）、服务器时钟探测（4.7）的临时文件（建好马上删；删不掉的、进程在这期间被杀留下的，主人下次启动拿到锁时删掉，4.3；过期的 4.7 清理）
  updates/<文档>/<client-id>.tmp-*   重写日志时的临时文件（写到一半崩溃会留下；主人下次启动时删掉自己的，4.3；过期的 4.7 清理）
  presence/<client-id>.presence      在线状态心跳文件（第 6 节）
  history.loro                       工程历史（第 5 节，History::save 写）
```

`<文档>` 是工程层 ID（`/` 变成子目录，`anim/shot010` → `updates/anim/shot010/`），或 `@history`。

目录名和文件名直接用 ID。ID 区分大小写，但 macOS（APFS 默认）、Windows 和多数 SMB 共享上的文件名不区分大小写，macOS 还不区分 Unicode 规范化形式（`é` 的合成写法和分解写法、日文浊音假名的两种写法）：这样的两个工程层 ID（比如 `agent/Claude` 和 `agent/claude`、`fx/Ä` 和 `fx/ä`）在那里是同一个文件、同一个目录。`con`、`nul`、`com1` 这类 Windows 设备名（不分大小写，带扩展名也算）在 Windows 上不是普通文件。规则（接口改动，`sync/id-collisions`）：

- **怎么比**：`SublayerId::file_key`，先分解、转小写、再合成（`unicode-normalization`）。只用来比较：ID 本身的写法不变，磁盘上的文件名也不改（0.2.0 不改磁盘格式）。
- **新建时拒绝**：`Stage::create_sublayer`（命令 `sublayer.create`）拒绝和已有工程层 `file_key` 相同的 ID（`ModelError::SublayerExists`，报已有的那个），也拒绝任何一段是设备名的 ID（`ModelError::DeviceName`）。从别处来的（`Stage::insert_sublayer`：加载、协作者新建的）只查前一条，设备名照收：拒绝会丢它的修改。`ClientId::new` 拒绝设备名；只差大小写的两个客户端 ID 在不区分大小写的文件系统上是同一个锁文件，第二个会话照旧拿不到锁（7.4），清理也不分大小写（4.7）。Agent 的提案层 ID 一律小写（`agent/<名字小写>`，名字和作者 ID 照原样）：两台机器上叫 `Claude` 和 `claude` 的 Agent 共用一个提案层，不再新建两个互相冲突的。已有的提案层不动：Agent 写入时用 `file_key` 相同的已有工程层（旧版本建的 `agent/Claude`），“自己的层”的权限也不分大小写。
- **已经存在的**（旧版本存下的，两台机器同时新建的）不丢数据，并告诉用户：
  - 共享文件夹：日志属于文件头里写的文档。目录的写法和文件头只差大小写或规范化形式时（目录是另一种写法的文档先建的），它仍是那个文档的日志：别人照读，自己的照样接着写，不再当成损坏挪开（以前每写一次就挪开一次，这个文档的修改不在任何文件里）。一个写入者（应用的链路、Hub 存盘）不把两个文档写进同一个文件：日志先在的那个保留，后到的不写，列为 `NotWritten::SameFiles`，`last_error` 写明原因，`close` 失败；会话 `forget` 它时不删那个文件（那是另一个文档的日志）。
  - 应用：协作者的这种工程层不加进层叠，提示一次“协作者的工程层……没有显示”（`SharingNotice::SameFiles`），以前只有一条日志警告。
  - `read_logs`：跳过这个层，列在 `LogsRead::not_added`（和它冲突的那个层一起），命令行写警告；以前整个读取失败。
  - 打开项目：清单里和前面某个层 `file_key` 相同的层不载入（`Project::skipped_sublayers`，应用提示“工程层……没有打开”）；以前 `.bae` 文件夹里两个层读的是同一个文件。存盘时清单不再列它，但它的文件不删（Linux 上的 `.bae` 文件夹、`.baez` 里它是单独一份）。
- **剩下的限制**：两台机器同时新建了这样的两个层时，各自只看到自己的；各自存盘到共享文件夹时 `sublayers/<id>.loro` 是同一个文件，后存的盖掉先存的（修改还在各自的日志里）。基础快照里没有它属于哪个文档，存盘时分不出来。

### 4.2 日志格式

```text
log     := record*
record  := len:u32 LE   sum:8 字节   payload[len]
sum     := BLAKE3(payload) 的前 8 字节
```

- 一条记录最长 1 GiB：读者把更长的当成坏记录，在那里停下。写的一方也守这个上限：新写的每条记录都不超过 1 GiB（`DirConfig::record_limit`，默认 1 GiB，只给测试调小；比较的是消息编码后的长度 `Message::encoded_len`：增量和快照先比长度，超过时不复制它们的数据；在线状态很小，先编码再比）。超过的消息不写，也不返回错误（4.3"太大的消息"）：
  - 增量：只有自己的日志已经有的操作时丢掉就是，什么都不缺。否则日志从此缺这段增量；重写日志用的快照包含它，至少一样大，同样放不下，所以不要快照：这个文档的修改在这条链路上不再写（`NotWritten::TooLarge`），`close()` 返回错误（4.3"太大的消息"）。
  - 快照：这个版本还不能把一份快照分成几条记录。压缩或接管用的快照不写，这个文档不再压缩，日志随编辑一直变长（`not_compacted`）；修复用的快照不写，这个日志在这条链路上修复不了，这个文档的修改不再写（`NotWritten::TooLarge`），`close()` 返回错误。
  - 在线状态：不写，记在 `last_error` 里。

  以前写的一方不检查：超过 1 GiB 的增量或快照照样写成一条记录，超过 4 GiB 时长度字段放不下，写的线程 panic。现在不会 panic（Loro 导不出的快照见下面的已知问题）。
- **已知问题（待办）：旧版本写下的超过 1 GiB 的记录。** 读者仍停在这条记录上，它和之后的记录都读不到，日志每变一次都从这里把剩下的部分再读一遍。主人下次打开这个目录时（重启；Hub 还有卸载后再加载，默认 10 分钟没人连接就卸载）仍把它当成写坏的尾巴（4.3），连同之后的记录一起截掉，只记在 `DirStats::repairs`。只在这个日志里的内容就没了：普通共享目录里还有 `sublayers/` 里上次保存的和别人的日志；Hub 的工程目录只有 Hub 自己的日志，整个工程层就从 Hub 上没了，客户端补传的是它的全部历史，超过 256 MiB 发不下（2.4 第 3 步）。留给之后的 PR。降级也会写出这种记录：本版本之前的 BAE 和 bae-hub 仍把超过 1 GiB 的快照写成一条记录（超过 4 GiB 时写的线程 panic），也照样接手本版本的日志（格式版本相同）。本版本因为快照太大而不压缩（`not_compacted`）的日志早已超过压缩阈值，换回旧版本后，旧版本第一次修改时一般就要快照压缩它，写成这样一条记录，下次打开时连同之后的记录截掉。所以有这种日志的目录不要降级（Hub 的数据目录尤其如此：截掉的就是整个工程层）；共享目录里写的各方（每个客户端 ID）都升级之后，这个上限才对整个目录成立。
- **Loro 导不出的快照。** 一个工程层的快照里，操作历史或当前状态那部分超过 4 GiB 时，Loro 导不出快照（先把整份快照编码完，最后才报错）。这时修复用的快照（日志被删、写失败之后要的）永远来不了：会话报一次错、不回答，传输层收不到快照，这个文档一直列为 `Rewriting`，不会变成 `TooLarge`，`close()` 返回错误。传输层照旧按退避再要（最长每 60 秒一次），但会话记住了这个文档在这个版本导不出快照（2.4 第 3 步"导不出来"），之后的请求不导出、也不留，换一条链路也一样，只有这个文档被换掉（同一个键下删掉再新建）才再试。以前每次请求都在持有 `Stage` 的线程上（Hub 是这个工程的 Relay 线程）把这个工程层整个编码一遍再失败，Hub 每次记一条 warn（"skipped a message"）；导不出的增量更糟，共享目录的会话每 300 ms 就再试一次。以前同样大的增量会让写的线程 panic。

- 第一条记录是文件头，payload 是 UTF-8 JSON：

  ```json
  {"format": "bae.sync.log", "version": 1, "doc": "anim/shot010", "client": "felix-mbp", "generation": "9f3c…"}
  ```

  `generation` 是随机值，日志每被重写（压缩）一次就换一个。
- 之后每条记录的 payload 是一条编码后的 `Updates` 或 `Snapshot` 消息（第 2.3 节），读者跳过其他类型。

### 4.3 写（只有日志的主人写）

- 追加：整条记录一次 `write` 写入，然后关闭文件（不逐条 `fsync`：关闭时数据交给 SMB 服务器；崩溃留下的半条记录下次启动时截掉；修改本身还在会话的文档里）。压缩重写的新文件（自己日志的第一次写入也是）先同步到磁盘再改名：用 `bae_model::durable::sync_file`，macOS 上先 `F_FULLFSYNC`，文件系统不支持时（macOS 的 SMB 客户端回 `ENOTSUP`，#1188、#1193）退回 `fsync`；连 `fsync` 也不支持时照样写（数据已经交给服务器），只在第一次退回时记一条日志；真正的写盘错误照旧报错（`a_share_without_a_full_sync_compacts_the_log`）。写之前检查文件长度是否等于自己记的长度（日志的位置上不是普通文件、比如是个目录时，算写失败：目录的长度没有意义，Windows 上是 0，APFS 上是 64 加每项 32，ext4 上是 4096，不能拿来比）：更长且文件头没变，说明上次写了一半，先截掉；文件不见了或文件头变了，就像下面的"写失败之后"一样处理（修复）：向会话要一份完整快照，在快照把日志重写之前什么都不写，请求丢了按退避再要（`a_repair_is_asked_for_until_a_snapshot_arrives`）。这条记录本身也不单独写：它的版本是写入者的整个版本，只有它的日志会声称有自己没有的操作，谁都不会再补发，新加入的客户端也导入不了；快照没来会话就断开了，重新挂上的会话会把目录缺的都写进去（`a_repair_whose_snapshot_never_comes_claims_nothing`）。写完用新打开的句柄再看一眼文件长度：文件不见了或变短了（被 4.7 的清理误删），同样按修复处理。Windows 上被删的文件还有别人开着时，名字留在目录里（"等待删除"），直到最后一个句柄关掉：`fs::metadata` 这时退回去读目录项、照样成功，打开它却被拒绝访问，所以用打开来看，拒绝访问也算不见了。Windows 上自己日志的这几步（看长度、打开来追加、截断、重写前读文件头、改名换上新文件）遇到共享冲突（32）、锁冲突（33），或者被拒绝访问而日志的位置上是个能写的文件时，最多重试 2 秒再报错（`transient`）。日志的位置上是目录或只读文件时，拒绝访问不会自己消失，照旧马上报错（`a_log_refused_for_good_fails_at_once`）。会自己消失的情况：被删的日志等别人关掉句柄、名字消失；杀毒软件、备份或索引程序不共享地开着日志或刚写好的临时文件时，等它关掉。2 秒后还被拒就照旧报错，错误里写明等了多久；别的错误不重试。以前第一次被拒就算写失败：Hub 报项目目录失败、停止存盘，5 秒后重开链路，把整个项目目录重读一遍（CI 上偶尔发生过）；应用的共享文件夹链路断开，按退避重连。等待阻塞的是链路自己的线程：应用和 Hub 里的 `DirTransport` 都套在 `ThreadedTransport` 里，不在界面线程或 Hub 的转发线程上。Mac 上对应的是“忙”（`EBUSY`：共享上的文件正被一台 Windows 电脑开着），同样重试；其他错误不重试（`a_log_another_program_holds_for_a_moment_is_waited_for`、`a_log_held_for_longer_fails_saying_how_long_it_waited`、`a_log_refused_for_good_fails_at_once`，只在 Windows 上跑）。读回自己的日志（链路打开文件夹时，以及第一次写之前）也一样等。等了 2 秒还被占着的（`LinkNotes::unread`），每隔 1 秒再读，不等轮询间隔（Hub 里是 60 秒），每次只试一下、不再等 2 秒，别的文档的修改不用跟着等；第一次扫描里有这样的日志时，文件夹的 `Hello` 等它读完才发，因为 `Hello` 表示文件夹里的都给了。Hub 收到 `Hello` 才让人加入，所以加入的人会等；一直等到加载时限（60 秒）还读不了，Hub 拒绝这次连接并写明原因，客户端自己会再连，不会拿到缺了修改的工程（`a_log_held_for_a_moment_is_read_when_the_folder_opens`、`who_joins_waits_for_a_log_another_program_holds`、`a_project_with_a_log_it_cannot_read_is_not_served`）。
- **没读回来的自己的日志不能覆盖**：启动后的第一次扫描可能漏掉自己的日志（列目录时网络出错等，只记在 `last_error` 里）。在下一次轮询读回它之前，会话要写这个文档（追加，或者压缩、接管的快照）时，先把它读回来再写（和启动时一样交给会话、截掉半条记录）；读不了就不写，按写失败处理。所以不会在没读过的自己的日志上新建文件，丢掉里面没保存的修改，或者 4.7 里它代替被删日志保存的别人的操作（`an_own_log_the_first_scan_missed_is_not_replaced`、`an_own_log_the_first_scan_missed_is_read_back_before_writing`）。
- **写失败之后**：会话分不出一次写是否真的成功（`ThreadedTransport` 的 `send` 只是排队），已经把这些操作算作目录有了，下一条增量从它们之后开始。接着追加就会留下空洞：每条记录的版本覆盖它之前的一切，目录的 `Hello` 报的是并集，谁都不会再补发缺的部分。所以某个文档的日志写失败（追加或压缩）后，传输层不再给它追加任何东西，而是发 `SnapshotRequest`，等会话发来的快照把整个日志重写（和压缩一样）。第一次立即要；重写也失败、或者请求随着会话一起丢了，就再要：没有回答时在第一次请求之后 1、2、4、8……个轮询间隔（至少 100 ms）的时刻再要；回答来了、重写又失败时，从失败起等一个轮询间隔，之后每次失败等的翻倍；两次之间最长 60 秒（每次 `recv` 都检查，不等下一次轮询目录）：会话每次都要在持有 `Stage` 的线程上导出整个快照，目录断开时不能每次 `pump` 都导出一遍（`a_stalled_log_is_not_snapshotted_on_every_pump`）。会话没来得及回答就断开了（Hub 出错后丢掉存盘连接）也不要紧：日志声称的版本就是它真有的，下一个打开目录的会话会把缺的写进去。在这之前，这期间的修改只在会话的文档里：`not_written` 列出这个文档（原因 `Rewriting`，见下面的"报告"），还有日志落后时 `DirTransport::close()` 返回错误。
- **写入不建工程目录和 `updates/`**：新建日志（文档第一次写、压缩、修复）时缺的目录只在已有的 `updates/` 下面一级一级建（`anim/shot010`：先 `updates/anim`，再 `updates/anim/shot010`，用 `create_dir`，已经有了不算错，有的文件系统（NFS）对已有的目录报"没有权限"也一样）；在线状态文件先做 4.4 的检查（`updates/` 还在），再写进 `DirTransport::open` 建好的 `presence/`，不建它，所以文件夹原处留下的空目录（卸载后的挂载点）里也不写心跳文件：写进去的文件下次挂载时被盖住，还让真的文件夹搬不回原处。以前检查之后还建一次 `presence/`：检查刚通过、共享恰好在这一刻卸载的话，就在留下的空目录里建出 `presence/`、写进心跳文件。现在 `presence/` 被删掉时这次写失败（链路失败），重连时 `open` 再建（`a_heartbeat_does_not_make_the_presence_folder`）。`updates/` 或工程目录不在了（NAS 共享断开、文件夹被改名或移走）就是 `NotFound`，按写失败处理（上一条），链路失败（4.4）。以前用 `create_dir_all`，文件夹消失后、下一次轮询之前的写入（最长一个 `poll_interval`）会在本地重新建出工程目录和 `updates/`，把日志写在没人读的地方：之后的检查通过，链路一直在线、已同步，`close()` 也返回成功，这次修改再也不会送出去；建出来的目录还让真的文件夹搬不回原处。只有第一次加入时的 `DirTransport::open` 在已有的工程目录里建 `updates/` 和 `presence/`（7.4）（`an_edit_after_the_folder_went_away_fails_and_creates_nothing`、`a_first_log_after_the_folder_went_away_creates_nothing`、`a_snapshot_after_the_folder_went_away_creates_nothing`、`presence_after_the_folder_went_away_creates_nothing`）。
- 启动时主人也像读别人的日志一样读一遍自己的日志（里面可能有还没存进 `sublayers/*.loro` 的修改），并截掉末尾写了一半的记录。文件头都读不出来的日志改名为 `<client-id>.corrupt-<随机>` 留着排查，下次写入时新建。
- **更新的格式版本的日志不碰**：文件头完整、校验和对、`format` 是本格式，但 `version` 大于本版本的 `LOG_VERSION`（同一个客户端 ID 先用新版本运行过，现在降级了），不是"读不出来"：有了 4.7 以后，自己的日志可能是别人已删日志里那些操作唯一的容器，改名的话这些操作就从目录里"消失"了。所以这样的日志不读、不改名、不重写、不追加，这个文档什么都不写（会话发来的修改照收不误，只是不写进去；`last_error` 说明原因，`close()` 返回错误：这些修改没写进目录，新版本的客户端会写）。不会为它要修复用的快照，也不接管别人的日志到它上面。这些文档由 `DirTransport::not_written()` 列出（原因 `NewerFormat`；第一次扫描读到自己的日志之后，或者第一次写这个文档时发现），也在 `Transport::notes()`（2.6）里：应用用 `Connection::link_notes()` 显示（7.3），它们的修改算作没同步（状态的 `unsynced`、`Closing::unsynced`）；Hub 加载工程后打一条 warn（工程 ID 和这些文档），`/v1/projects` 的 `not_saved` 也列出它们（10）。Hub 选择警告而不是拒绝打开工程：拒绝的话其他文档也都不能同步了；这些文档的修改照常在客户端之间转发，客户端各自留着，换回新版本的 Hub 后重连时补写进去。以前会话发送前就把这些修改算作送达，`unsynced()` 要等目录的下一个 `Hello` 才重新列出它们，Hub 也只在卸载工程时才打一条 error。运行中自己的日志被换成了新版本的（锁不起作用时同 ID 的新版本客户端写的）：照常当作"被换掉"去修复，但重写前看一眼文件头，是新版本的就不重写，之后同样什么都不写；这次 `send` 也不返回错误（没有读写失败，和一开始就发现时一样；返回错误的话 `ThreadedTransport` 的链路就断了，它的 `close()` 也先返回这个错误，而不是没写的错误），`close()` 返回没写的错误（`an_own_log_of_a_newer_format_is_left_alone`、`a_newer_log_that_appears_underneath_us_is_not_replaced`、`a_newer_log_a_write_finds_is_not_a_failed_write`；第一次写这个文档的增量时才发现的也一样，`a_newer_log_the_first_update_finds_is_not_a_failed_write`）。修复用的快照超过上限、本来就不写时也先看一眼文件头：是新版本的就列为 `NewerFormat`，不是 `TooLarge`（`a_repair_snapshot_over_the_limit_still_finds_a_newer_log`）。
- 启动时拿到锁之后，删除自己以前留下的临时文件 `updates/**/<client-id>.tmp-*` 和 `presence/<client-id>.tmp-*`：进程在写完临时文件、改名之前被杀（压缩、在线状态心跳、4.7 测服务器时钟的探测文件）就会留下一个；7.5 的写权限探测文件删不掉时也留在这里（`DirTransport::probe_writable` 的文件名和这里删的一致）。正在探测的同 ID 进程（想以这个 ID 加入，拿不到锁）的探测文件被删了也不要紧：它只建、删这个文件。别人的清理（4.7，应用默认打开）要等它超过 `inactive_after`（推荐 3 天）才删，而且要有客户端打开了清理，在那之前每次在这个时候崩溃就多一个。文件系统不支持锁时不删（可能有同一个 ID 的会话正在写）。删掉的也算进 `DirStats::stale_files_removed`。
- **压缩**：日志超过阈值（默认 `max(1 MiB, 上次压缩结果 × 4)`）时，传输层向会话发 `SnapshotRequest`，拿到快照后写一个新文件（新 `generation`，文件头 + 一条 `Snapshot`），再改名覆盖旧日志。快照超过一条记录的上限时不压缩（见下面的"太大的消息"）。每个客户端只压缩自己的日志，所以多个客户端同时压缩不会互相破坏；目录总大小约为"客户端数 × 快照大小"，不随编辑次数增长。请求发出后一直没有快照来（会话出错或断开时请求丢了），日志比请求时长了一倍就再请求一次：丢一次请求不会让这个日志在整个会话里都不再压缩（`a_lost_compaction_request_is_asked_again_once_the_log_doubled`）。"长了一倍"从请求之后第一条写进去的增量算起（没写进去的不算：只有日志已有操作、被丢掉的重发，日志正在重写时照收不写的，写失败的）：会话回答之前先把这个文档还没发的修改作为增量发出（2.4），这条增量可能让日志超过阈值、甚至长一倍，而紧跟着的快照就会压缩它，这时再要一次只会让会话多导出一整份快照（快照超过上限时白白再导出一遍）。为接管要快照（4.7）之后第一条写进去的增量也一样：之后为压缩要快照同样从它算起，接管的回答丢了的话，下一次为压缩要快照要等日志从这条增量长一倍（`the_update_sent_before_a_snapshot_answer_asks_for_no_other`）。
- **大的压缩和接管等用户空闲**（#1110）：
  - 为什么：会话在持有 `Stage` 的线程上（应用里是界面线程）导出整份快照。实测 200 MB 的工程层一次约 1 秒，400 MB 约 0.85 秒，导出期间界面不动；另一个线程导出时，编辑也要等导出结束，所以不挪线程（量到的数字和做法见 #1110）。
  - 规则：给了 `DirConfig::activity`（应用给的 `Activity`，键盘、鼠标、滚轮输入和播放时更新）时，自己的日志（接管时取自己的和离开的那个里大的）超过 `defer_exports_over`（默认 16 MiB）的，压缩和接管的 `SnapshotRequest` 先不发。等应用安静 `quiet_before_export`（默认 2 秒）再发；最晚在第一次想要之后 `max_export_delay`（默认 60 秒）照发。
  - 不受这条限制的：小的日志照旧立即要。修复用的快照（日志缺修改）不等，立即要，等着的压缩随之作废（修复的快照也压缩了日志）。关闭链路时等着的请求不发：压缩和接管都不是必须的，下一条链路再要；关闭要写完的东西（会话的 `flush`、修复）不受影响。
  - 没给 `activity`（Hub）时照旧立即要。
  - 会话里导出、应答、流控、关闭的先后都没有动：推迟的是传输层的请求，不是会话的导出。
  - 测试：`a_large_compaction_waits_until_the_app_is_quiet`、`a_deferred_compaction_waits_no_longer_than_the_delay`、`a_small_log_or_no_activity_asks_at_once`、`a_repair_is_asked_for_at_once_while_busy`、`a_large_takeover_waits_until_the_app_is_quiet`。`DirStats::exports_deferred` 记推迟过的次数。
- **压缩不能丢东西**：自己的日志可能是某些操作唯一的存放处（没保存的修改；或者 4.7 里因为它包含别人的日志、那个日志已经被删了）。传输层记着当前日志里所有记录版本的并集 `vmax`（包括启动时读回的上一次会话的记录），只有快照的版本包含 `vmax`、并且日志里没有读不懂的记录（新版本的消息类型，`vmax` 不一定包含它们的操作）时才用它覆盖日志（`own_records_this_build_cannot_read_are_not_compacted_away`）；否则（会话还没导入这些记录，比如刚启动、文档还是已保存的工程）把快照当普通记录追加在后面，什么都不丢，下一次压缩等日志再长到阈值（`DirStats::snapshots_appended`）。会话那边也只在导入本轮数据之后才回答快照请求（2.4），所以正常情况下快照总是包含整个日志。压缩写失败时清掉"已请求快照"标记，日志再长时会重新请求。**含读不懂的记录的自己的日志永远不压缩**：每次压缩都只能追加，追加之后的长度就是新的"上次压缩结果"，所以日志每长到上次的 `compact_ratio` 倍（默认 4 倍）就再追加一整份快照，日志和其中的快照份数一直增长（快照总量不超过日志的一个固定比例，不会失控）。只在降级之后出现：同一个 ClientId 先用新版本写过新的消息类型，现在用旧版本打开；换回新版本、或者换一个 ClientId 就好了。日志本身读不懂（文件头是更新的格式版本）的情况见上面"更新的格式版本的日志不碰"一条：那种日志什么都不写。
- **太大的消息**：写的一方守一条记录 1 GiB 的上限（4.2）。
  - 增量超过上限：不写。只有自己的日志已经有的操作时，什么都不缺，丢掉就是，不重写（`an_update_over_the_limit_the_log_already_holds_is_not_rewritten`）：会话会把目录回答它的 `Hello` 之前发出的修改合在一起重发，因为目录处理 `Hello` 时就回答了，排在 `Hello` 后面的写还没做，会话却把这个回答当作目录的全部（目录的 `Hello` 不带 `ack`，会话不管 `hello_interval` 是多少都整个替换它眼里的目录，2.4；`hello_interval` 有值的话每次定期 `Hello` 之后都会这样。Hub 存盘和应用的共享目录会话都受影响）。别的情况下会话已经把它算作写进去了，日志从此缺这段增量。重写日志用的快照是这个文档的全部历史，包含这段增量，至少和它一样大，同样放不下，所以不要快照：这个文档立即列为 `TooLarge`（`size` 是这段增量的大小，快照至少这么大），之后的增量照收不写（缺口之后的增量会声称日志没有的操作），`close()` 返回错误，和下面修复用的快照放不下一样；万一来了放得下的快照，照样写，这个状态随之清除（`an_update_over_the_record_limit_makes_the_document_too_large_at_once`）。以前和"写失败之后"一样立即向会话要修复用的快照：会话在持有 `Stage` 的线程上（应用里是界面线程，Hub 是这个工程的 Relay 线程）把这个文档整个导出一遍，1 GiB 时要好几秒，放不下，才列为 `TooLarge`；每条链路上超过 1 GiB 的导出有两次（这段增量一次、快照一次），现在只有增量那一次。为压缩或接管要过快照、回答还没来时也一样：这段增量多半是会话回答之前先发的那条（见上面"压缩"），回答照常处理，放得下就重写日志、清除 `TooLarge`，放不下就仍是 `TooLarge`，大小换成快照的；回答没来（导出失败、会话断开）就一直是 `TooLarge`，也不再要（`an_update_over_the_limit_before_a_snapshot_answer_asks_for_no_other`）。为接管要快照的文档自己还没有日志（只有离开的客户端写过它）时也一样，回答放得下就开始日志（`an_update_over_the_limit_before_a_takeover_answer_asks_for_no_other`）。以前这两种情况下先列为 `Rewriting`，回答没来时 60 秒后再要修复用的快照。`DirStats::oversized_updates` 加一，`last_error` 说明原因。日志声称的仍然只是它真有的。已知问题：那种重发里除了已经写下的还有新的修改、合起来超过上限时，这个文档也立即成了 `TooLarge`，其实缺的只是新的修改，单独发来可能放得下。要目录的回答说明它是对会话哪个 `Hello` 的回答（2.4 的 `ack`），而且会话在 `hello_interval` 为 `None` 时也用它（现在这时连 `ack` 都不看），会话才能把之后发的算作在路上，留给之后的 PR。
  - 快照超过上限：这个版本还不能把它分成几条记录，所以不写，也不返回错误。返回错误会让 `ThreadedTransport` 的链路断开，Hub 就会每 5 秒重开一次存盘链路，每次都重新读一遍整个工程目录、重新导出这个工程层。分两种情况：
    - 修复用的（这个文档正在等快照重写日志）：日志有缺口，这条链路上修复不了。不再要快照；之后这个文档的增量照收不写（缺口之后的增量会声称日志没有的操作）；`close()` 返回错误，说明原因。之后万一来了放得下的快照，照样写，这个状态随之清除。日志缺修改是因为被同一个 ID 的新版本换成了新格式的，就列为 `NewerFormat`（见上面"更新的格式版本的日志不碰"）。已知的代价：目录的 `Hello` 只报它真有的，不包括这个文档缺的那段增量，所以会话每次因为有了新文档发 `Hello`（新建工程层，或者收到别人新建的）、目录回答之后，都会把缺的那段增量再导出一遍（在持有会话的线程上：Hub 的存盘会话在 Relay 线程上，导出期间这个工程不转发），传输层照样不写。增量超过上限之后它也超过上限；日志被删、被截短之后缺的只是日志丢的那部分（被删时是全部历史，可能比快照小），这条链路上照样不写（这个文档不再追加），新链路上放得下就写得进去，别人的记录声称有的部分除外（见下面）。每个新文档一次，不会循环；留给能把快照分成几条记录的 PR。
    - 压缩或接管用的：会话回答之前先把这个文档还没发的修改作为增量发出（2.4），所以目录（`DirTransport` 读到和写下的并集）已经有快照里的一切，日志完整：日志原样不动，增量照常追加，`close()` 不受影响。这条链路上不再为压缩要快照（日志再长一倍也不要），也不再为接管离开的客户端的日志要快照（4.7，那个日志留着）。日志落后时（被删、被截短、被换掉）照样要修复用的快照，但再要要等 60 秒，不从轮询间隔起：会话在持有 `Stage` 的线程上导出它，1 GiB 时要好几秒，第一份回答多半还在路上；这份快照不会比压缩用的那份小，在它之前再要的每个请求都是又一次超过上限的白导出（`a_not_compacted_log_that_falls_behind_is_not_asked_for_again_soon`）。放得下就写进去，这个状态随之清除（之后来了放得下的快照也一样）；放不下就转为上面修复用的那种。万一快照里有目录没有的操作（会话没有先发，又把它们算作写进去了），日志就不完整：和"写失败之后"一样，要修复用的快照重写日志（`Rewriting`；再要同样等 60 秒，`a_repair_after_a_record_too_large_is_not_asked_for_again_soon`），它也放不下就是上面修复用的那种（`TooLarge`），`close()` 返回错误；接着追加的话，下一条增量会声称日志没有的操作；这时只算不压缩的话，两次 `pump` 之间的修改（共享目录会话的 `min_send_interval` 是 300 ms，Hub 存盘也是）只随快照送出、不在任何文件里，之后每条记录都声称有它们，读的一方停在那里，`close()` 却成功。

    两种状态都只在这条链路上有效，新链路（重连、Hub 重新加载工程或重开存盘链路）重新开始。比如不压缩的文档，新链路上会再要快照、再导出一遍：第一次修改时为压缩要；有离开的客户端（4.7：`inactive_after` 里没写过日志、没有在线状态心跳，按文件修改时间算）的日志时，清理为接管要，不用等有人修改：最早在第一轮清理（第一次扫描之后 `cleanup_interval`，默认 10 分钟），但每轮最多接管 `absorb_per_pass` 个文档（默认 1，按文档 ID 的顺序，`@history` 最后），一轮又要先把离开的客户端的日志读完、可能分好几次轮询（4.7），所以也可能晚好几轮；链路在这之前关闭（应用退出、Hub 卸载工程）时这一轮作废，新链路从头等。不压缩的文档每条链路上都占一次接管名额，排在它后面的文档要等这条链路的下一轮。重新开始不等于修好：目录的 `Hello` 报的是各条记录声称的版本的并集，会话把这之外缺的部分作为一条增量补发，放得下才写得进去（不然又要快照）。每条记录声称的是发送者的整个本地版本，所以日志被删、被截短或被换掉时，别人读过原来的日志、之后又写了记录的话，他的记录也声称有只在原来日志里的修改：新链路上会话不再补发它们，也不列出，状态显示已同步，它们却可能不在任何文件里。写失败、或者日志被删而别人的日志有其余部分之后，缺的通常不多；增量超过上限之后，缺的就包括那段增量本身，新链路上会话补发的增量也超过上限，通常立即以 `TooLarge` 结束。
  - 在线状态超过上限：不写，`last_error` 说明原因，返回成功：在线状态是临时的，别人看到的是上一次写进去的，直到它过期。
- **报告**（`Transport::notes()`，2.6）：`DirTransport::not_written()`（也是 `LinkNotes::not_written`）列出收下修改却不写、或者还没写的文档和原因（`NotWritten`），一个文档只出现一次：
  - `NewerFormat { version }`：自己的日志是更新的格式版本（上面"更新的格式版本的日志不碰"）。
  - `Rewriting`：日志缺修改，正在等快照重写（日志被删、被截短、被换掉，写失败，或者放不下的压缩、接管用的快照带着目录没有的修改之后），一般一两次轮询就结束（会话导不出快照时一直不结束，见 4.2 的“Loro 导不出的快照”）。`close()` 这时返回错误。`close()` 为没写的修改返回的错误都是 `SyncError::not_written` 的（`is_not_written()` 为真：没有读写失败）；写失败的错误由那次 `send` 返回，`ThreadedTransport` 的 `close()` 返回它遇到的第一个错误，所以最后一次写失败时返回的是那次写的错误。以前 notes 里不列出它：会话把发出的修改算作送达，状态显示已同步（只有 `close()` 报错；写失败时 `send` 也返回错误）。
  - `TooLarge { size }`：日志缺修改，重写它的快照超过上限：修复用的快照放不下，`size` 是它的大小；或者日志缺的是一段超过上限的增量，`size` 是这段增量的大小（快照包含它，至少这么大，不要也不导出）。这条链路上一直保留，除非来了放得下的快照。

  `DirTransport::not_compacted()`（`LinkNotes::not_compacted`）列出快照超过上限、所以不压缩的文档，直到这条链路上写进一份放得下的快照（比如修复用的）。它只是提示：不算没同步，`close()` 也不受影响。日志同时缺修改、正在重写时，这个文档也在 `not_written` 里（`Rewriting`）；修复用的快照也放不下、或者来了超过上限的增量时，它离开这个列表，只在 `not_written` 里（`TooLarge`）；发现日志是新格式的，也只列为 `NewerFormat`。这些列表每次有文档进出，`notes_seq` 都会变（2.6），`ThreadedTransport` 才会复制新的。应用怎么显示见 7.3。

  会话不再持有的文档（删掉的分支、移出层叠的工程层）：`Connection::close` 在关闭之前用 `Transport::set_held_docs` 告诉链路会话还持有哪些文档（2.6），`close()` 只为这些文档没写的修改报错，错误里是其中第一个日志。其余文档会话已经没有了，不能再拿快照重写它们的日志，没写的修改放弃了，和 `Closing::unsynced` 本来就不列它们一样（7.7）。链路对这些日志知道的照样记着，不丢：同一个键还可能回来（撤销把移走的工程层放回去），再持有时照旧报错、照旧修复（`closing_fails_only_for_documents_the_session_holds`：日志正在重写、修复用的快照太大、新格式的日志三种都测了）。`not_written()`、`not_compacted()`、`notes()` 不筛，界面看的 `Connection::link_notes()` 按 `DocSet` 筛（7.3）。修复、压缩、接管的快照请求照常发：会话没有这个文档时直接丢掉，不导出（2.4），代价只有请求本身；文档回来之后由退避的下一次请求修复（`Repair::Large` 最多等 60 秒）。层叠不共享（2.5）：别人那里这个工程层还在，自己把它移出层叠时，它没写进去的修改就没了；以后应用加"移出工程层"的入口时，要先确认它的修改已经写进去。以前删掉的分支的日志写不进去时，`close()` 在这条链路结束之前每次都为它报错，`link_notes` 也一直列着它（`a_deleted_branch_no_longer_fails_closing_the_shared_folder`）。
- **Hub 的报告**（10）：Hub 存盘链路的 `not_written` 里新出现的文档，按原因各打一条 warn（带工程 ID 和文档；`last_error` 只在它说的是这些文档之一的日志时带上：它是链路最近一次的问题，常常说的是别的文档，日志被删、被截短时也不设）：`NewerFormat` 见上面"更新的格式版本的日志不碰"；`Rewriting` 是 Hub 自己的日志缺修改（被删、被截短、被换掉），正在从快照重写，在这之前修改不保存，重写完离开列表时打一条 info；`TooLarge` 是重写日志用的快照超过一条记录的上限，或者要写的一段增量超过上限（客户端一次最多发 256 MiB，所以这是几次修改合在一起写，或者存盘链路重开后补写，或者存盘线程来不及时 Relay 把已经写下的修改连同新的修改一起重发，见上面"太大的消息"；快照包含这段增量，也放不下，不再导出），修改照常在客户端之间转发，但不保存（之后万一写进了放得下的快照，离开列表时也打那条 info）。这些修改只在 Hub 的内存里：卸载（默认 10 分钟没人连接）或重启之后 Hub 就没有了，重新加载时只有日志里的。客户端还留着它们，重连时把 Hub 缺的作为一条消息补发，超过 256 MiB 就发不下（2.4 第 3 步）；增量超过上限之后一般是这样（缺的就是那段增量，超过 1 GiB；Relay 那样重发时缺的只是其中新的修改，可能不多），日志被删之后缺的是全部历史，通常也是这样。这个工程层从此不再经 Hub 同步：持有这些修改的客户端每次都跳过它（`too_large`），之后的修改也带着这个缺口，新加入的只拿到旧的，重新加载的 Hub 什么都不报。补救只有趁卸载之前把内容移到新的、更小的工程层（和不压缩的一样）。等能把快照分成几条记录的版本也补不上：升级要重启 Hub，重启后缺的那段仍要客户端作为一条消息补发。缺的不多时（比如写失败、日志被截短或者换成旧的，而快照放不下），重连补发就补上了；存盘链路运行中出错、Hub 重开它时，新链路的会话也把缺的作为一条增量补写，不超过 1 GiB 就写得进去（日志被删时缺的全部历史可能就是这样）。一个文档离开列表后再进来，再打一次 warn。存盘链路出错、Hub 重开之后，新链路的 notes 不和旧链路的比：新链路一开始是空的，不说明旧链路上正在重写的日志重写完了，所以不打 info；新链路列出的文档重新 warn。卸载时也一样：关闭之后的 notes 只和同一条链路上看过的比；卸载的那一轮也不再重开存盘链路：新链路在第一次扫描回答之前就关了，什么都写不进去（`the_store_is_not_reopened_in_the_round_that_unloads`），所以关闭的链路总在之前的一轮看过。`not_compacted` 里新出现的文档也打一条 warn：快照超过一条记录的上限，日志不压缩，随编辑一直变长。`/v1/projects` 的 `not_saved` 照旧是文档名的列表，现在包括 `not_written` 里所有原因的文档；新增的 `not_compacted` 列出不压缩的文档，为空时不输出，所以旧的读者不受影响。卸载工程或退出时，存盘链路在关闭时写完最后一次 `flush` 的内容，所以按关闭之后的 notes（`Relay::close_peer_with_notes`）报告，关闭之前不看 notes（那时还没有最后几次写的结果，看了只是和存盘线程赛跑）。关闭时重写完的日志打那条 info，关闭时才发现不压缩的打 warn。关闭成功说明收下的修改都存了，不打 error（新格式日志的文档，没有客户端发来它的内容时什么都没收下，加载时已经 warn 过）；关闭失败时打一条 error，带关闭的错误，列出修改没保存的文档和原因：最后一次写里才落后的文档也在里面，关闭时才重写完的不在。关闭返回它遇到的第一个错误：最后几次写里有一次失败了（磁盘满了、没权限），错误就是那次写的，它的文档也因此缺修改、列在里面，这条 error 以"project directory failed while closing; edits to these documents are not saved in it"开头，和运行中链路出错一样（部署文档把它对应到数据目录写不进去）；只有关闭自己报告没写的修改时（`SyncError::is_not_written`，没有读写失败：重写用的快照放不下或者增量超过上限、新格式的日志、日志缺修改还没重写）才是"closed the project directory; edits to these documents are not saved in it"，这时不是磁盘的问题（`a_last_write_that_fails_at_unload_names_the_document_and_the_disk`、`a_last_write_that_failed_is_reported_as_the_directory_failing`）。新格式日志的文档只在 Relay 有它的内容时列出（一般是客户端发来的，带着这个工程层连上就会发），没有时什么都没丢，不列。从共享目录复制进来的工程里，别人的日志或保存的工程层也可能让 Relay 有它，这时什么都没收下也会列出：链路不说收下了哪些文档的修改。没有可列的文档时（notes 里看不出来的写盘失败）打"project directory failed while closing; the last edits may not be saved"。
- 验证（`record_limit` 调成 64 KiB）：超过上限的增量不写，文档立即列为 `TooLarge`（大小是这段增量的），`notes_seq` 变化，不要快照（300 ms 后也没有），之后的增量不追加，`close()` 返回没写的错误；万一来了放得下的快照，照样写，列表清空，`notes_seq` 再变（`an_update_over_the_record_limit_makes_the_document_too_large_at_once`；以前列为 `Rewriting`、立即要快照）。超过上限的增量只有日志已经有的操作：什么都不写、不要快照、不列出，`notes_seq` 不变；有新操作的立即列为 `TooLarge`，也不要快照（`an_update_over_the_limit_the_log_already_holds_is_not_rewritten`）。放不下的压缩快照带着目录没有的修改之后，0.8 秒里不再要修复用的快照（写失败之后 100 ms 就再要），下一次在 50 秒以后，60 秒到了再要之后，下一次也在 60 秒以后（`a_repair_after_a_record_too_large_is_not_asked_for_again_soon`）。为压缩要过快照、回答之前来的增量超过上限：立即列为 `TooLarge`（增量的大小），不要修复用的快照；回答放得下就压缩、列表清空，放不下就仍是 `TooLarge`（快照的大小）；回答没来也一直是 `TooLarge`，`close()` 返回错误；之后都没有请求（`an_update_over_the_limit_before_a_snapshot_answer_asks_for_no_other`；为接管要快照、自己还没有日志时一样，`an_update_over_the_limit_before_a_takeover_answer_asks_for_no_other`）。不压缩的文档日志被删之后：修复用的快照立即要，0.8 秒里不再要，下一次在 50 秒以后；它也放不下就是 `TooLarge`（`a_not_compacted_log_that_falls_behind_is_not_asked_for_again_soon`）。自己的日志被删后再编辑：列为 `Rewriting`，`notes_seq` 变化（这里不设 `last_error`）；修复用的快照超过上限：列为 `TooLarge`（带大小），`close()` 返回错误，之后的增量照收不写，0.8 秒里（退避本来会再要三次）不再要快照，什么都没写；又来一份超过上限的快照（之前再要的请求的回答）：仍是 `TooLarge`，大小换成新的，不列为不压缩；放得下的快照来了照样重写，`notes_seq` 变化（`a_repair_snapshot_over_the_record_limit_is_reported_too_large`）。压缩用的快照超过上限：`not_compacted` 列出它，日志逐字节不变，之后的增量照常追加，日志长到三倍也不再要快照，`close()` 成功，放得下的快照照样压缩，`notes_seq` 变化（`a_compaction_snapshot_over_the_record_limit_is_not_written`）；接管用的同样不写，之后目录变了也不再要（`a_departed_log_is_not_taken_over_with_a_snapshot_over_the_limit`）。压缩或接管用的快照超过上限、又带着目录没有的修改：列为 `Rewriting`，不列为不压缩，`last_error` 说明，立即要修复用的快照，之后的增量不追加；修复用的也放不下：`TooLarge`，`close()` 返回错误，日志里只有原来的（`a_snapshot_over_the_limit_with_edits_in_no_file_rewrites_the_log`）。快照比增量大得多的文档每次 `pump` 之前都改一次（上限 8 KiB，30 次 1 KiB 的修改）：第二个客户端读到全部修改，文档只列为不压缩，没有未同步，`close()` 成功（`tests/shared_dir.rs` 的 `edits_made_before_a_compaction_snapshot_over_the_limit_are_not_lost`）。`encode_record` 对超过 1 GiB 的数据（真实上限，一个刚分配、没碰过的 `MAX_RECORD + 1` 字节的缓冲区）返回错误、不 panic；在线状态超过上限时不写、`last_error` 说明、返回成功（`encode_record_refuses_instead_of_panicking`）。正好等于上限的快照照旧写成一条 `Snapshot` 记录，文件头逐字节和以前一样；多一个字节就不写（`a_snapshot_at_the_record_limit_is_one_record_as_before`）。经 `ThreadedTransport` 时，这些变化都传到它的 notes 里：增量太大之后的 `TooLarge`（带增量的大小）和它的清除，日志被删之后的 `Rewriting`、清空，`not_compacted` 和它的清除，`TooLarge` 和它的清除（`tests/shared_dir.rs` 的 `what_a_threaded_folder_link_does_not_write_reaches_its_notes`；只设列表、不设 `last_error` 的变化不让 `notes_seq` 变的话，它就失败）。一个文档只按一个原因列出：`TooLarge` 或 `not_compacted` 的文档之后发现日志是新格式的，只列为 `NewerFormat`；`TooLarge` 的文档来了放得下的快照、却写失败，只列为 `Rewriting`；`not_compacted` 的文档日志被删时同时列为 `Rewriting`，修复用的快照也放不下时只列为 `TooLarge`；来了超过上限的增量时立即只列为 `TooLarge`，不要快照（`a_document_is_listed_for_one_reason_at_a_time`）。`TooLarge` 的文档也不再为接管要快照，目录变了也不要（`a_departed_log_of_a_too_large_document_is_not_taken_over`）。日志落后（`Rewriting` 或 `TooLarge`）之后被同一个 ID 的新版本换成新格式的：只列为 `NewerFormat`，`close()` 仍返回错误，因为落后之后发来的修改不在任何文件里（`edits_missing_from_a_log_found_newer_still_fail_the_close`；以前这时返回成功）。日志之前什么都不缺、压缩时才发现是新格式的：`close()` 也返回错误（`a_document_is_listed_for_one_reason_at_a_time`）；经 `ThreadedTransport` 时 `send` 不报错，关闭返回的是没写的错误（`a_newer_log_a_write_finds_is_not_a_failed_write`）。`Relay::close_peer_with_notes` 返回的 notes 包括关闭时最后几次写的结果，关闭前读的没有（`tests/convergence.rs` 的 `the_notes_of_a_closed_threaded_peer_include_its_last_writes`）。`Connection` 和 Hub 的见 7.8、`services/bae-hub/README.md` 的测试一节。

### 4.4 读

- 每隔 `poll_interval`（默认 1 秒）轮询一次；开启 `watch` feature 时文件变化会提前唤醒轮询（SMB 的变更通知不可靠，轮询始终保留）。监视的是 `updates/`、`sublayers/`、`branches/`、`presence/` 和工程目录本身（不递归）：这几个目录后来才建的（`branches/` 在第一次保存分支时才有），建目录的事件唤醒轮询，那次轮询把它加进来。以前只监视打开链路时已经在的，后来的要等轮询间隔才读（`a_folder_made_later_is_watched_too`）。
- 每次轮询（以及回答会话的 `Hello` 时的立即重读）先确认 `updates/` 还在、是个目录（只读打开、打开时还没有 `updates/` 时确认工程目录本身；打开时有 `updates/`，或者是 7.4 的重连，就和可写的一样确认 `updates/`）：NAS 共享断开、U 盘拔掉、权限被收回时，`recv`（或 `send` 那次 `Hello`）返回这个 I/O 错误，链路失败，`Connection` 进入 `Offline` 按退避重试（7.4），目录回来后重新连接并补齐。以前缺了的目录按空目录读，链路一直显示在线、已同步，修改其实只在本地（`a_folder_that_goes_away_is_offline_until_it_is_back`）。Linux 上卸载后留下的空挂载点只有工程目录、没有 `updates/`，所以也算不在了（`a_read_only_link_needs_the_updates_it_found`）。轮询之间的写入发现自己的日志不见了时，也先做这个检查：文件夹不在就让这次 `send` 直接失败，不去要修复用的快照（4.3 的写入反正也写不进去）。
- 这个检查还比对自己的锁文件 `updates/<client-id>.lock` 是不是手里开着的那个（Unix 比设备号和 inode；Windows 上再开一次试着加锁，加得上就不是）：没有了，或者是另一个文件，就是文件夹被删掉、又被别人重建了，同样按文件夹不在了处理。单文件工程的团队文件夹被删时，几个人的链路谁先重连谁就把它建出来，其他人每次看都有文件夹，以前就一直在线，日志和实时文件写在已经没有名字的旧文件里，谁也读不到。低延迟的链路扫描得少（每 4 个 `poll_interval`），所以每个 `poll_interval` 看心跳时也先做这个检查。重连后，断开前后没送到的修改按 `forget_unconfirmed` 重新写进新文件夹里自己的日志（`a_folder_made_again_is_not_the_one_we_had`、`a_team_folder_that_somebody_made_again_gets_the_edits_since`）。查看锁文件遇到别的错误时当作还是自己的，不断开。
- 两次轮询之间写入不会把消失的文件夹重新建出来（4.3）：这期间的修改让 `send` 失败，链路离线，修改算 `unsynced`，文件夹回来后补上（`an_edit_right_after_the_folder_goes_away_is_not_written_locally`）。
- 每个日志记住 `(generation, 已读到的位置, 长度, 修改时间)`。长度和修改时间都没变就不打开文件；`generation` 变了就从头读；否则从上次的位置往后读。每 `full_check_every`（默认 30）次轮询无论如何都打开一次（时间戳粒度粗、SMB 属性缓存过期的情况）。
- 记录不完整（长度超出文件末尾）或校验和不对时停在这里，下次轮询再试（写入方可能还没写完，或者 SMB 缓存还没刷新）。读到的末尾有这样一段没解析完时，不记下这次的长度和修改时间：下次轮询即使文件看起来没变，也从停下的位置再读。成段的零字节也一样（零头部的校验和对不上，不当成记录，也不当成日志坏了）。以前记下了，这段要等文件再变或者每 30 次轮询的整读才重读（#1242）。
- **macOS 上不经缓存读别人的日志**（`open_log_to_read`，`F_NOCACHE`，#1242）：macOS 的 SMB 客户端会留着别的电脑正在追加的文件的缓存页，之后照旧拿出来，数据已经到了的地方读出来还是零，持续几十秒（实测：普通读取在已有的前缀里读到上万字节的零，同一时刻 `F_NOCACHE` 读到完整内容）。Apple 公开的 smbfs 源码里，带 `IO_NOCACHE` 的读不走页缓存，直接问服务器。链路读日志、4.7 的清理读日志、4.9 的只读读取都这样打开。我们只读每个日志新增的部分，不经缓存的代价小。别的平台照常打开。
- `sublayers/<文档>.loro` 也是一个来源：长度或修改时间变了就重新读，作为 `Snapshot` 交给会话（会话按版本判断是否需要导入）。

### 4.5 和协议的对应

桌面应用对共享目录开启 `DirConfig::live`，合并约 90 毫秒内的修改。上一次追加还在等文件服务器时，后续修改留在工程里，等写完再发一批。另一个线程沿已验证的日志句柄读新增记录，活跃时每 75 毫秒读一次，空闲后降频并释放句柄。常规扫描继续发现新文档、换代后的日志和断线期间的修改。额外的读取不会推进常规扫描的游标，重复记录由会话的版本向量滤掉。

共享目录被当作一个"远端"：

- 第一次扫描完后，传输层发一个 `Hello`（`client` 为 `shared-folder`），版本 = 目录里所有记录和基础快照版本的并集。会话据此把目录里还没有的本地修改（比如离线时的修改）写进自己的日志。
- 会话发来的 `Hello`：如果某个文档目录里的版本没有被会话的版本包含，就从头重新交付这个文档的所有日志（用于 2.5 的场景）；然后不等 `poll_interval`，立刻重新轮询一次目录，再回一个自己的 `Hello`（会话 `reset()` 之后靠它恢复）。这个 `Hello` 排在这次读到的所有记录后面，所以会话收到它时，目录在那一刻的内容已经全部交付，`is_caught_up`（2.4）不会在读完之前为真。
- 共享目录会话的推荐设置：`hello_interval = None`（目录不会丢数据），`min_send_interval` 几百毫秒（`FOLDER_SEND_INTERVAL` = 300 ms，`Target::session_config`）；关闭前调用 `flush`（2.4）。
- **只读打开**（`DirTransport::open_read_only`）：这个用户写不了 `updates/` 时用（`open` 建锁文件失败，错误是 `PermissionDenied` 或 `ReadOnlyFilesystem`，`Connection` 自动改用它，7.5）。照常读所有日志，自己以前写的日志也当作别人的读，不修复；什么都不写：不加锁、不写日志、不写在线状态文件，也不清理（4.7）：不压缩、不接管、不删任何文件（别人的日志、临时文件、锁文件、超过一天的心跳文件都不删），也不写探测服务器时钟的临时文件；发来的 `Updates` / `Snapshot` 返回错误，在线状态忽略。会话要设 `send_data = false`（2.4 第 5 步）。还没有 `updates/` 的目录（还没人写过）照样只读打开；`DirConfig::rejoin`（7.4 的重连）时和 `open` 一样要求 `updates/` 已经存在。
- 会话发来的 `Updates` → 追加到自己的日志；`Snapshot` → 压缩重写自己的日志（快照不包含整个日志时改为追加，见 4.3）。超过一条记录上限的都不写（4.3"太大的消息"）。

### 4.6 验证（`crates/bae-sync/tests/shared_dir.rs`）

- 3 个客户端在同一个目录上随机编辑后收敛；之后从旧的已保存工程加入的新客户端追上进度。
- 重启后从自己的日志恢复没保存的修改；末尾半条记录被截掉，之后的追加别人能读。
- 运行中自己的日志变长了、文件头没变（锁不起作用时，另一台机器上同 ID 的客户端写的）：下一次追加前截掉多出的部分，不算写失败，别人能读到新的记录（`a_log_that_grew_under_our_header_is_cut_back_before_the_next_append`）。截断用另开的写句柄：Windows 上追加模式的句柄没有改文件长度的权限。
- 一小时连续编辑（3600 次修改，大多是拖动同一个属性）：自己的日志最大 33 KB（压缩阈值 32 KB），压缩 29 次，`updates/` 总共 26 KB。
- 3 个客户端频繁同时压缩，不丢数据，新客户端读到的结果一致。
- 同一个 ClientId 不能同时开两个会话（文件锁）。
- 只读打开：读到别人和自己以前的日志，本地修改之后目录里一个文件都没多（没有锁、日志、在线状态文件），发修改报错，同一个 ID 的可写会话照样能打开（`a_folder_opened_read_only_is_read_but_never_written`）。它也不清理（4.7）：离开的客户端的日志（有容器的、要接管的）、过期的临时文件和超过一天的心跳文件都原样留着，不写探测文件；可写的客户端照样清理同一个目录（`a_folder_opened_read_only_cleans_nothing_up`）。
- 一次追加失败（日志暂时变成目录）、之后的写又能成功时，日志里不留空洞：会话还在，就回答快照请求、整个日志重写（快照也写失败就再要一次）；会话没回答就换了新会话（Hub 重新挂上存盘连接），目录只声称自己真有的，新会话把缺的补写进去。两种情况下另一个客户端读到的都和写的人一致（`a_failed_append_*`）。同一轮里其他文档的日志照样写进去，不留空洞（`a_failed_append_does_not_hold_back_other_documents`）。
- **模拟 SMB 延迟**：每个客户端用自己的目录副本，后台线程把别人的日志延迟 1–3 秒复制过来，30% 的情况先给一个截断的前缀（模拟没传完的追加），覆盖写也不是原子的；客户端用 `ThreadedTransport`。默认测试把延迟缩小 10 倍（100–300 ms，停止编辑后 0.3 秒收敛）；`--ignored` 跑真实 1–3 秒（停止编辑后 3.0 秒收敛）。
  - 20% 的情况先给整段长度、新的部分全是零，约 100 毫秒后数据才到，长度和修改时间都不变（#1242、#1251：macOS 的 SMB 客户端这样拿缓存回答）。这个测试关掉了每 30 次轮询的整读，所以读到零停下的日志只能靠“没解析完的末尾下轮再读”追上：改回读完就记下长度和时间，测试不再收敛；现在停止编辑后约 0.4 秒收敛，不缩放的 1–3 秒延迟下约 3.2 秒。
- `watch` feature：轮询间隔设成 1 小时，文件事件仍能在 0.4 秒内唤醒读取。
- 启动时删除自己死掉的上一个会话留下的临时文件，不碰别人的；拿不到锁时什么都不删（`temporary_files_of_a_dead_session_are_removed`）。
- **多进程**（`tests/multiprocess_dir.rs`，做法同 3.1 的多进程验证）：4 个客户端进程用 `DirTransport`（放在 `ThreadedTransport` 里）同时编辑一个目录。压缩阈值调小到 16 KiB，所以每个进程都压缩好几次。进程之间也会并发创建同名的 Prim，按指纹判断收敛。
  - 编辑中途杀掉两个进程，用同一个 `ClientId` 重新启动。一个等进程没了以后，在它的日志末尾留下半条记录，旁边留一个写了一半的压缩临时文件，模拟写到一半时崩溃（杀进程正好杀在写的中间只能碰运气）；新进程开始编辑之前就截掉了这半条记录（在压缩重写日志之前检查，否则不截也看不出来）。另一个先启动新进程，它发现锁被占着、开始等待之后，再杀掉旧进程；新进程等操作系统释放死进程的锁（Windows 上进程没了以后过一会儿才释放）再打开目录。
  - 另一个进程拿正在使用的 `ClientId` 打开目录，被拒绝（`ClientIdInUse`）。
  - 最后所有进程和一个新加入的进程一致；被杀之前已经被别的进程读到的修改都在。所有日志完整（半条记录被主人截掉），没有残留的临时文件；每个日志都不超过它的压缩阈值，重启后的进程照样压缩（它们一直编辑到压缩过为止：接手的日志的阈值是它上次快照的两倍，机器忙时同样多的编辑又合并成更少的字节，固定的编辑次数不一定够）；`updates/` 总大小不超过"客户端数 × 快照大小"的量级。
  - 约 6 秒（本机 debug；`open` 遇到锁被占用时先重试 2 秒，见 4.7）；`--ignored` 的 `soak_random_kills_and_restarts`（`BAE_MP_SOAK_SECS`，默认 60 秒）每 0.2–1.5 秒随机杀一个进程再重启（两种方式随机），每个进程每 10 ms 编辑一次（debug 构建在文档越来越大时也跟得上）。每个进程活不了几秒，文档大了以后压缩阈值也跟着变大，所以只要求整个过程中有重启后的进程压缩过。

### 4.7 清理离开的客户端

每个写过的 ClientId（每个应用安装、每个 Agent 进程）都会留下 `updates/<文档>/<client-id>.log`，而每次轮询都要 stat 所有日志，在慢的 SMB 共享上越积越慢。`DirTransport` 每隔 `DirConfig::cleanup_interval`（默认 10 分钟；第一次在首次扫描完成后再等这么久）清理一轮。一轮里按文档 ID 的顺序（`@history` 最后）一个文档一个文档地做。一轮没做完时链路关闭（应用退出、Hub 卸载工程）就作废：已经做完的文档不受影响（删了的日志就是删了），正在做的和后面的作废，下一个链路又从首次扫描起等 `cleanup_interval`，日志也从头读（摘要缓存也在传输层里）。所以一条链路上读不完某个文档要读的日志（连同排在它前面、还删不掉的文档的）的话（日志很大、每条链路都只开一会儿，比如 Hub 很快又卸载的工程），这个文档和排在它后面的文档每条链路上都轮不到，一直清理不了。`DirConfig::inactive_after` 是"离开"的判断时间，`None` 就完全不清理。只读打开的客户端（4.5）从不清理：它什么都不写，也没有自己的日志可以接管。

`DirConfig` **默认关闭**（`inactive_after: None`），要用的地方明确打开，推荐值 `DirConfig::RECOMMENDED_INACTIVE_AFTER`（3 天）。数据安全靠"另一个日志完整包含"（下面第 2–4 条），锁只影响是否误判对方还在运行（`the_cleanup_is_off_unless_asked_for`）。应用在两台机器经 NAS 实测之后打开了，默认 3 天，首选项里能改（4.8）。Hub（10）给自己的工程目录打开了：那里平时只有 Hub 自己的日志，清理只删它自己崩溃留下的临时文件；从共享目录复制进来的工程里别人的日志再也没人写，等 Hub 的日志包含了它们就删掉。"锁在 NAS 上靠不靠得住"的问题在那里不存在：没有别的客户端在那个目录上运行。

**只删别人的日志，从不删自己的。** 别人的日志 L（主人 X）要同时满足下面四条才删：

1. **X 已经离开**：X 的所有日志和 `presence/X.presence` 都超过 `inactive_after` 没有修改，并且 X 的锁 `updates/X.lock` 没人持有。时间按文件服务器的时钟算：每轮开始时在 `updates/` 里写一个临时文件、读回服务器给它的修改时间，再删掉它；这个时间和本机时钟取较早的一个当作"现在"。所以本机时钟快了好几天（还原的虚拟机、主板电池没电）也不会把所有人当成已经离开；取较早的只会让文件显得更新，服务器时间不对也不会让任何文件显得更旧。删除前再检查一遍 L 的修改时间和 X 的心跳文件，然后不等待地拿住 X 的锁（拿住期间 X 开不了会话；`open` 遇到锁被占用会重试 2 秒，跨过这一瞬间，经 VPN 访问的 NAS 上也够；所以 `open` 可能阻塞 2 秒，见 2.6）。用只读句柄拿共享锁：它和主人的排它锁互相冲突（`flock`、NFS 用 POSIX 锁对它的模拟、`LockFileEx` 都是），而且只需要读权限（NFS 上排它锁要可写的句柄，共享锁只要可读的；别人的锁文件通常不让别的用户写）。打不开锁文件（没有权限等）就当主人还在运行，原因记在 `last_error` 里。拿住锁之后只做两件事：用新打开的文件句柄看一眼 L 的长度和修改时间（打开文件会让 NFS 重新取属性，单纯 stat 可能用缓存），没变就立刻删除，然后放锁。主人在检查和拿锁之间运行过又退出了也不要紧：写过 L 的话最后一眼会发现，没写过的话 L 还是被容器包含。文件系统不支持锁时只看时间。比较客户端 ID 时不区分大小写：在不区分大小写的文件系统上（macOS、Windows、多数 SMB 共享）`Bob` 和 `bob` 是同一组文件，列目录看到的是文件创建时的写法（`bob` 的日志可能列成 `Bob.log`，心跳文件却是 `bob.presence`），区分大小写的话同一个客户端的活动迹象会被拆开，甚至把自己当成别人；在 Linux 上这只会让两个这样的客户端看起来像一个，只会少删、不会多删。
2. **L 完整**：文件头和每条记录都能解码（`Updates` / `Snapshot`，其中的 Loro 数据也能解析），末尾没有半条记录。这样才知道 L 里所有操作的上界 `vmax(L)`：每条记录的 `version` 是写入者导出时**整个**本地版本，不是这条记录里的操作，所以取各条记录的版本（以及 Loro 数据自己声明的结束版本）的并集。读不懂的记录里可能有任何东西，这样的日志不删；文件头是更新的格式版本的日志整个都读不懂，也不删，不当容器，也不接管（`departed_logs_of_a_newer_format_are_kept`）。
3. **另一个日志 M 完全包含 L**：M 的主人不是 X（可以是自己），第一条记录是完整（不是浅）快照，快照的版本 `base(M)` 包含 `vmax(L)`。只有开头的快照算数：后面的 `Updates` 是相对目录里已有内容的增量，可能依赖别的日志里的操作。删除前在磁盘上重新检查 M，不用缓存的结果：重新读 M 的文件头（`generation` 没变就还是同一个文件，主人对同一个 `generation` 只追加，第一条记录不会变；重写过的日志换了 `generation`，可能包含得更少，比如主人发现日志不见了或损坏后重写），再读上次之后追加的部分。M 读的时候正好在变、或者已经不包含 L 时，换下一个候选容器。基础快照（`sublayers/*.loro`、`history.loro`）不当容器：落后的客户端 `Project::save` 会覆盖它们。
4. **两个日志完全相同时只删 ID 小的**：如果 L 反过来也能当 M 的容器（`base(L)` 包含 `vmax(M)`，加上第 3 条，两者完全相同），只有 X 按字符串排在 M 的主人前面时才删。

**为什么几个客户端同时清理也不会丢数据**：把每个被删的日志连到删它时用的容器上，操作沿着这条链往上走：ops(L) ⊆ vmax(L) ⊆ base(M) ⊆ ops(M) ⊆ vmax(M) ⊆ base(N) ⊆ …。链不会成环：成环要求环上所有日志的版本都相等、每个都是前一个的容器，第 4 条就要求 X1 < X2 < … < X1。所以链的尽头总是一个留下来的日志。也就是说，排序只在"完全相同"这一种情况下需要：版本不同时第 3 条本来就只允许删小的那个（两个都删要求 vmax(L) ⊆ base(M) ⊆ vmax(M) ⊆ base(L) ⊆ vmax(L)）；不以快照开头的日志永远当不了容器，所以版本相同也可以删。被删的日志都已经好几天没动，同时运行的清理者看到的是同样的内容；还在写的容器只会变大：主人只往里追加，只用包含整个日志的快照覆盖它（4.3"压缩不能丢东西"）；唯一的另一种重写是日志不见了或被换掉之后的修复，那时它已经不是原来那个容器了。

- **接管**（`DirConfig::absorb_departed`，默认开）：离开的客户端的日志没有任何日志包含时（比如大家的日志都还没压缩过），向自己的会话要一份这个文档的快照（`SnapshotRequest`），自己的日志压缩成这份快照后就成了容器，下一轮就能删。每轮最多接管 `DirConfig::absorb_per_pass` 个文档（默认 1，按文档 ID 的顺序）：每个快照都要在持有 `Stage` 的线程上导出整个文档，一轮清理就给几十个工程层要快照的话，会话每次 `pump` 也只回答 `max_snapshots_per_pump` 个（2.4），但会一直占着会话的快照队列；其余的文档在之后几轮接管（`departed_logs_are_taken_over_one_document_per_pass`）。一个文档要过之后，目录没有变化就不再要（会话缺东西、或者会话没有这个文档根本不回答，都不会每轮重复）；不等回答，没有回答也不会卡住清理（目录变了就再要）。请求之后第一条写进去的增量不为压缩要快照（那多半是会话回答之前先发的修改，4.3"压缩"），而是算作为压缩要过：回答丢了的话，下一次为压缩要快照要等日志从这条增量算起长一倍，和丢了一次压缩请求一样。自己的日志已经包含它、只是第 4 条不让删时也不要（快照还是一样的，等有人再编辑这个文档自然就能删）。自己的日志正在重写（4.3 的 `Rewriting`）时也不要：修复用的快照已经要了（或者紧跟着就来），它包含会话有的一切，同样能接管；再要只会让会话多导出一整份（日志因为增量或快照超过上限而重写时，这一份多半也超过一条记录的上限）（`a_log_being_rewritten_asks_to_take_no_departed_log_over`）。这样跳过的不算要过：修复用的快照没有包含离开的日志时，之后的轮次照样要，目录没变也要（`a_departed_log_skipped_during_a_rewrite_is_asked_for_later`）；也不占这一轮的名额，排在后面的文档这一轮就要（`a_log_being_rewritten_leaves_the_takeover_to_the_next_document`）。刚启动时第一轮清理就可能请求快照，这时会话可能还没导入自己日志里读回的记录：会话导入之后才回答（2.4），而且快照不包含整个日志时只追加、不覆盖（4.3），所以接管不会让自己的日志变小。
- **读多少**：每个日志的摘要（`generation`、读到的位置、`base`、`vmax`、是否完整）按 `(长度, 修改时间)` 缓存；变了也只读文件头和新追加的部分（`generation` 变了或文件变短了才从头读），和轮询一样。一次最多读 8 MiB（比这大的一条记录整条读），没读完的下次接着读（`summaries_are_read_a_chunk_at_a_time`）。读到的这一块在一条坏记录（校验和不对、长度不对：比如 NAS 崩溃后的全零块）处停下、后面还有数据，或者文件头用不了（坏的、别的文档的、更新的格式版本的）时，摘要就到此为止、算不完整，和一次读完整个日志的结果一样：下次从同一个地方读还是停在那里，接着读的话这一轮永远做不完，时间上限为无限时 `poll` 都不返回（`a_chunked_summary_ends_at_a_corrupt_record_or_header`、`a_corrupt_departed_log_does_not_stall_the_cleanup`）。一个文档里先读主人已经离开的日志，没有一个完整的就不读其他日志；容器的删除前检查也只读文件头和新追加的部分。所以一个删不掉的日志（末尾有半条记录、没有容器）不会让每一轮都把活跃客户端的日志整个重读一遍；同一个容器包含很多离开的日志时也不会为每个都整个重读。
- **每次轮询的时间上限**（`DirConfig::cleanup_budget`，默认 50 ms）：清理在 `recv` 里的轮询中同步执行（在传输层自己的线程上，应用和 Hub 里是 `ThreadedTransport` 的后台线程），这期间这个传输既不读也不写，Hub 的写盘也跟着推迟。第一轮清理要把离开的客户端写过的每个文档的日志从头读一遍，每条记录还要解析一次 Loro 元数据，慢的 SMB 上会很久。所以一轮清理可以分几次轮询做完：开头列一次目录（删过期临时文件、算每个客户端多久没动静、找出有离开的客户端日志的文档），然后一个文档一个文档地做，读每个日志（每 8 MiB）之前看一眼时间，超过上限就停下，下一次轮询从停下的地方接着做；读过的部分都在摘要缓存里，不会重读（`a_pass_over_many_documents_is_split`：时间上限为 0 时每次轮询只读一个日志或检查一个容器，每个日志只读一次）。每次轮询至少读一个日志，所以一轮总能做完。**这不是硬上限**：只有读日志计时，而且每次做清理的轮询先读完至少一块（最多 8 MiB，比这大的一条记录整条读）才看时间；一轮开头的列目录（`updates/`、`presence/`）、每个文件的 `stat`、删过期临时文件、写服务器时钟的探测文件，和一轮最后处理离开的客户端的锁文件都不计时。这些都在传输层自己的线程上（应用和 Hub 里是 `ThreadedTransport` 的后台线程），不卡界面，但慢的 SMB 上一次轮询仍可能停一两秒。没做完的一轮还用开头列目录时的结果和"现在"的时间：只会让文件显得更新；删除前照样重新检查日志本身、主人的心跳文件和锁、容器，所以只是把"主人在检查之后又回来"的窗口从一次轮询拉长到几次，那些检查照样兜住（见下一条）。锁文件在一轮的最后处理。
- **误删正在运行的客户端**（文件锁不起作用，又好几天没写日志、没有心跳）：它下一次追加发现文件不见了，按 4.3 的修复要一份完整快照重写日志。"检查长度"和"写入"之间被删的情况（POSIX 上数据写进了一个已经没有名字的文件，谁也读不到），追加后的长度检查也能马上发现。剩下的窗口是：主人的打开、写入、关闭、检查全部落在清理者"用新句柄最后看一眼"到"删除"之间（几次往返），而且下一次追加还会修复；只有"这是退出前最后一次追加、之后也不保存"才可能丢这一次修改，可以接受。
- **其他残留文件**：`updates/` 和 `presence/` 里超过 `inactive_after`（同样按服务器时钟）的 `<client-id>.tmp-*`（写到一半崩溃留下的，自己的也算）直接删除；主人下次启动时不论新旧先删掉自己的（4.3）。已经离开、没有任何日志的客户端的 `updates/<client-id>.lock` 只在拿住这把锁时删除（拿不到、或文件系统不支持锁就不删；正在启动的同 ID 会话拿到锁后发现文件不见了，会重新建一个。清理者删它时自己还开着它：Windows 和它提供的 SMB 共享上，这个名字在清理者关掉句柄之前处于"等待删除"状态，打开会被拒绝访问，`open` 这时也像锁被占用一样重试，不直接报错）。`.corrupt-*` 留给人排查，不删。空的文档目录不删（删了会和正在新建日志的客户端冲突）。
- 文件系统错误（没有权限、Windows/SMB 的共享冲突等）只跳过这个文件，记在 `last_error` 里（文件刚好不见了不算错误），传输照常工作。
- 统计：`DirStats::cleanups`（开始的清理轮数）、`cleanup_slices`（做了清理的轮询次数，一轮分几次做完时比 `cleanups` 多）、`cleanup_reads`（为清理读日志的次数）、`logs_removed`、`stale_files_removed`、`absorb_requests`；压缩相关的 `snapshots_appended`（4.3）。
- 验证（`tests/shared_dir.rs`，用 `File::set_modified` 把文件改旧，不用真的等）：
  - 离开的客户端的日志，在另一个客户端压缩后的日志包含它时被删；之后从旧的已保存工程加入的新客户端拿到完全相同的工程（每个工程层的版本向量也相同）。
  - 没有容器、容器的快照太旧、日志末尾有不是 Loro 数据的记录或半条记录时都不删；去掉这些之后就删。
  - 主人还在运行（锁被持有）、刚退出（心跳文件是新的）、它的另一个日志刚写过、换了大小写的心跳文件（`X.presence`）是新的时都不删；都旧了才删。
  - 两个内容完全相同、主人都已离开的日志，两个清理者先后清理：只删 ID 小的那个，数据都在。两轮清理真正交错的情况在单元测试里（`two_cleaners_at_once_remove_only_one_of_two_equal_logs`：一个清理者选好容器、正要检查时，另一个跑完整轮清理）。
  - 日志被删的客户端回来后照常工作，什么都不丢，所有人收敛。
  - 正在运行的客户端的日志被删（模拟锁不起作用）：下一次追加自己修复，新客户端拿到全部内容。
  - 接管：没有容器时清理者要快照，自己的日志成为容器，然后删除；之后不再重复请求。
  - 重启后马上接管：客户端从已保存的工程重启，自己的日志里有没保存的修改（第二次还是别人已被删除的日志的唯一容器），第一轮清理就请求快照：自己的日志不变小，新客户端拿到全部内容，离开的客户端的日志被接管后删除。
  - 过期的临时文件、离开的客户端的锁文件被删；新的临时文件、还有日志的或仍在运行的客户端的锁文件、自己的锁文件保留。
  - 8 轮客户端加入、编辑、压缩、离开，在线的客户端同时清理：新客户端拿到每一个操作；最后加入一个会接管的客户端后，离开的客户端的日志全部删掉（换 30 个随机种子都通过）。客户端也会并发创建同名的 Prim。
  - 一轮清理分几次轮询做完时每个文档最多一次轮询删掉、每个日志只读一次；一轮最多接管一个文档，下一轮接管下一个，最后离开的日志都删掉；日志分块读和一次读完结果一样。
  - 单元测试：日志摘要（以快照开头的版本、上界、哪些情况算不完整）及其增量读取（追加、半条记录、换 `generation`、变短）、替换规则（第 3、4 条）；压缩只用包含整个日志的快照覆盖；在"打开日志"和"写入"之间日志被删或被截短时，追加后的检查发现并修复；容器在"选中"和"删除"之间被重写成不再包含 L 时不删 L。后两个用只在测试里编译的钩子在那一刻插手。修复请求丢了会再要、压缩请求丢了日志长一倍会再要、第一次扫描漏掉的自己的日志在写之前读回来、本机时钟快了也不删别人刚写的心跳文件（测试里把本机时钟调快）。

- 删掉的分支的日志（5.7，`Transport::forget` 过的文档）：离开的客户端的原样删掉，不接管（不读摘要、不找容器）。删之前照样确认文件在读完之后没变过、主人确实离开了。

### 4.8 还没做

- 应用已经打开 4.7 的清理（2026-12-20）：两台机器（Mac、Windows）经公司 NAS 的 SMB 共享做过协作复测和压力测试之后。默认 `inactive_after: Some(DirConfig::RECOMMENDED_INACTIVE_AFTER)`（3 天，和 Hub 一样），在“首选项 › 项目 › 协作”里能改天数（1–365）或关掉（`project.clean_departed_logs`、`project.departed_after_days`）；改了之后对新的链路（开始共享、重连）生效。测试：`apps/bae` 的 `a_collaborator_away_long_has_their_logs_cleaned_and_comes_back`（真实共享文件夹：一人离开，他的文件超过期限，另一人的链路接管、删掉他的日志；他回来，修改都在，接着改对方收得到）。NFS 共享上的锁还没在真机上试过。

### 4.9 不加入、连同日志一起只读打开（`read_logs`，`dir/read.rs`）

共享期间没人保存（共享时项目算不算"未保存"只看有没有同步完，7.9），文件夹里的基础快照（`project.json`、`sublayers/*.loro`、`history.loro`、`branches/`）停在开始共享的时候，之后大家的修改都在 `updates/` 的日志里。所以不经过共享链路、直接读文件夹的程序读到的是旧内容。以前 `bae render`、`bae export-json`、`bae pack`、`bae mcp`、`bae --headless` 都是这样，渲染结果错了也看不出来（#737 应用审查提出的设计问题）。

`bae_sync::read_logs(folder, stage, history, lines)`：先照常用 `Project::open` 读基础快照（需要的话再 `History::load`、`Lines::load`），再用它把文件夹里其余的内容合进来。读法和链路一样，但只读一次、不加入共享：

- **读什么**：
  - `updates/` 下所有人的日志：工程层、`@history`、分支。规则同 4.2、4.4：跳过读不了的文档目录，停在半条或坏的记录前。
  - 基础快照里比打开时新的（读的同时有人保存了），以及不在层叠里的工程层的快照。
  - 合并顺序：先 `@history`（它列出分支），再主线（分支从它 fork），最后分支（`Lines::refresh` 补上历史里有、本地还没有的分支）。
  - 日志里有、层叠里没有的工程层（别人新建的），加在应用加入共享时加的位置（2.5，`arriving_sublayer_index`）：一般加在层叠最弱的一端，Agent 的提案层加在最强的一端，`LogsRead::added_sublayers` 列出它们。以前提案层也加在最弱的一端，命令行渲染出来没有提案（#1125，`a_proposal_layer_only_the_logs_have_is_read_on_top`）。
  - 不传 `history` 就不读分支；不传 `lines` 就不读分支的日志。
- **什么都不写**：不建目录、不加锁、不写日志和在线状态文件、不清理（4.7）。所以共享的人察觉不到，没有写权限也能读。
  - 工程是单个文件时读它的团队文件夹（4.10）。没有 `updates/` 的（没人开着、没共享过）和其他路径：没有可合并的，直接返回。
- **一致**：每条记录写明了它的作者当时有的版本（4.2）。每个文档都有了读到的记录声称的全部操作，才算读到一致的状态。读的同时别人在写，以下三种情况要再读一遍（只读新增的部分）：
  1. **列出来的日志，读之前就没了。** 接管（4.7）把它重写进另一个日志后删掉了它。要是那个日志在重写之前已经读过，被接管的修改两边都没读到，而且可能没有任何记录声称它们，只看声称的版本发现不了。测试 `a_log_taken_over_while_it_is_read_is_read_from_where_its_edits_went` 用只在测试里编译的钩子，在读完一个日志后接管。
  2. **文件头或基础快照还不完整**（正在写）：再读一遍。同一个文件（长度和修改时间都没变）第二次还不完整，就当作坏了跳过，记在 `LogsRead::skipped` 里；链路也跳过它们（`damaged_files_are_skipped_and_the_rest_is_read`）。
  3. **有记录声称的操作还没读到**：比如先读了 B 的日志，A 后来写的记录依赖 B 后来写的。这时再读一遍。如果一次读完没有任何新东西还是缺，就是文件夹本身缺这些操作：日志被删、被截短、被换掉之后，别人的记录仍声称它们（4.3"重新开始不等于修好"）。这时照样返回，内容是文件夹里有的全部，这些文档列在 `LogsRead::incomplete` 里（`edits_no_file_holds_leave_the_document_incomplete`）。

  已经读过的日志又追加了记录，不用再读：读到的状态本身一致，只是旧一点。日志被压缩（换了 `generation`）时，从头读新的那份，它的快照包含旧的全部。

  两次读之间先等 10 ms，每次翻倍，最多 200 ms；最多读 30 次、共 10 秒。还没有一致的状态，就返回 `SyncError::FolderBusy`，再试一次一般就好（`a_folder_that_keeps_changing_is_busy`）。
- **错误**：
  - 要读的文档有更新格式版本的日志（新版 BAE 写的，这个版本读不了）：返回 `SyncError::NewerLog`，指出是哪个日志，不会悄悄少掉那些修改。不读的文档（比如不传历史时的分支）的日志不算（`a_newer_log_of_a_document_read_is_an_error`）。
  - 读文件出错：返回 `SyncError::Io`。
- **阻塞**：读完才返回，不要在界面线程上调用。
- **谁用**（`apps/bae` 的 `collab::read_shared`）：
  - `bae render`：经 bae-render 的 `ProjectOpener` 资源，由应用安装；
  - `bae export-json`、`bae pack`、`bae --headless`；
  - `bae mcp`：命名版本也合进来。

  读不了时，打开错误由 `file_error` 说明，中英文都有："是共享的项目，其中一些修改是新版 BAE 保存的"，或者"读取时它一直在变，请稍后再试"。应用里正常打开共享过的文件夹，照旧加入共享，由链路边读边合。界面里目前没有"打开但不加入"的入口，以后要加就用它。
- **还没做**：
  - 引用这个工程的其他工程（跨工程引用）读的仍是基础快照：打开被引用的工程时不经过 bae-sync。
  - 旧版 BAE 不认识日志，照旧读到旧内容。
  - 共享期间顺手刷新 `sublayers/*.loro`（让不认识日志的程序也读到新内容）以后再说。
- **验证**（`tests/read_with_logs.rs`）：
  - **同一进程**：共享的人编辑主线、新建工程层、存命名版本、建分支并编辑，谁都不保存。读的一方（基础快照加 `read_logs`）的主线、命名版本、分支都和共享的人一样，新工程层在最弱一端；文件夹逐字节不变，一个文件都没多；再读一遍结果相同（`a_reader_has_what_someone_sharing_the_folder_has`）。
  - **两个进程**：另一个进程共享并一直编辑，日志不断被压缩（压缩阈值 8 KiB），这个进程反复读。
    - 每次读要么成功（没有缺的、没有跳过的，版本不比上一次旧），要么 `FolderBusy`，没有别的错误。
    - 写的一方停下、全部写进去以后，读到的和它完全一样，读前读后文件夹逐字节不变（`a_reader_in_another_process_than_the_writer_sees_what_it_wrote`）。
    - 本机一次运行：4 秒里读了 692 次，0 次 `FolderBusy`，其间压缩了 17 次。
  - **真实的 `bae` 可执行文件**：`apps/bae/tests/acceptance_cli.rs` 的 `the_command_line_reads_a_shared_folder_with_the_edits_since_its_last_save`。共享的人新建一个合成后：
    - `export-json`、`pack` 的结果和共享的人一样；
    - `--headless` 数到了它的 Prim；
    - `render --comp` 能渲染这个只在日志里的合成；
    - 文件夹不变。

### 4.10 单个文件的工程：团队文件夹（`dir/single.rs`）

工程是一个文件（`.bae`、`.baez`）时，日志、锁和在线状态放在它旁边的隐藏文件夹 `.<文件名>-team/`（`bae_model::project::team_folder`；Windows 上另设隐藏属性）里：`updates/`、`presence/` 和 4.1 一样，另有 `project-id`，以及大文件正在保存时的 `saving.lock`、`saving`（`project-format.md` 第 1 节）。`Target::Folder` 和 `DirTransport::open` 收工程的路径，按路径上是文件还是目录自己决定，所以旧目录变成文件以后，重连自动接着用文件。

- **基础快照在文件里**：文件的长度或修改时间变了就读出里面的 `sublayers/`、`branches/`、`history.loro`，作为 `Snapshot` 交给会话，和 4.4 的 `sublayers/*.loro` 一样。所以第一次加入不用把整个工程再写一遍日志；别人保存过的，在线的人也从文件里拿到。
- **工程在不在，看文件**：文件在而团队文件夹不在（没人开过，或者被删了），重连时重新建，不算 `rejoin` 的 `NotFound`；文件不在就是离线（连着两次轮询都看不到才算，替换的一瞬间不算），离线期间的修改算没发出去。只读打开时团队文件夹可以没有。
- **文件改名**：打开着时文件被改了名，链路在同一个文件夹里找 `project-id` 相同的那一个（几个都相同时，看是不是同一个 inode，分不清就当作找不到），接着用它，团队文件夹这时仍是旧名字；链路用 `FileNotes::moved_to` 告诉应用，标题、保存和最近项目跟着改。移到别的文件夹就找不到，按离线处理。打开一个文件而它自己名字的团队文件夹不存在时，也按 `project-id` 找旧名字的那一个（旧名字的文件必须不在，否则是别人的，拷贝出来的副本 ID 也一样）：没人用就改成新名字，有人用就在旧名字下一起用。
- **只有自己开着时像普通文件一样**（`Document::is_private`：没有别人在线，日志里也没有别人还没进文件的修改，`FileNotes::others_unsaved`）：没进文件的修改就是未保存，关闭时问“保存 / 不保存 / 取消”；“不保存”、另存为、恢复到上次保存（`bae_sync::discard`）把团队文件夹连同自己的修改一起删掉，原文件停在上次保存的样子。`discard` 自己再核对一遍：有人开着就不动，有别人没进文件的修改就改做 `fold`。旁边有别人时修改已经共享出去，不问也不回退。没问过就结束的（崩溃、断电、系统关机）文件夹留着，下次打开时修改回来，仍是未保存，状态栏提示一句。
- **只在有人打开时存在**（`bae_sync::fold`）：和别人一起改过的工程，最后一个人关掉、链路断开（它的读写线程都结束）以后调用它。锁都没人持有、也没有新鲜的心跳（锁在有的共享上不起作用，所以两样都看）时：读日志声称的版本，文件里缺的就用 4.9 的读法合进来、写回文件；然后把文件夹改名成 `.<文件名>-team.done-<随机>`（Windows 上有人开着里面的文件就改不了，当作有人在用），再看一眼日志有没有变过，变了就再合一次，最后删掉。
  - 删之前核对每样东西都读到了、都在文件里：日志中间有坏的记录、有不认识的记录或更新格式的日志，能读的写进文件，文件夹留下（`Kept::Unreadable`）；最后一条写到一半的不算，那条本来就没写完。文件夹里的 `assets/`、`fonts/`（它以前是工程目录）有文件里没有同名、同大小的，也留下（`Kept::Footage`）。
  - 没并成要让用户知道：状态栏提示，并记在 `<state>/put-away.json`，下次启动再做一次（`document/put_away.rs`）。因为别人的在线状态还没过期而没做的（对方刚死机），隔 45 秒再看，共三次。
  - 应用退出时等它做完，时间按文件大小算（至少 60 秒）；还没完就停下，删掉写了一半的临时文件，留给下次启动。
  - 所以没人打开的工程就是一个文件：拷走的是全部内容，把以前的备份放回来，打开的就是备份。
  - 离线的人不受影响：他回来时文件夹重新建，文件里有别人后来的修改，他没发出去的照常发。
  - 进程中途没了：文件夹留着，下一个打开的人从日志里读到没写进文件的修改（和 SQLite 的 WAL 一样）。
- **不会认错工程**：`project-id` 记着这个文件夹属于哪个工程（zip 注释里的 ID，`project-format.md` 第 1 节）。上次没清掉的文件夹旁边已经是另一个工程时，把它改名成 `.<文件名>-team-<ID 前 8 位>` 让开，不合并，并告诉用户；那个工程再回到这个位置（或换个名字打开）时改回来。打开着时文件被换成另一个工程：不读它，保存也不覆盖它。以前版本写的文件没有 ID：谁先保存谁给，其他人跟着用。
- 验证：`crates/bae-sync/tests/single_file.rs`、`crates/bae-shell/src/document/single_file_tests.rs`。

## 5. 版本（PR C）

每个工程层的 Loro 文档都保留完整历史，所以"工程的一个版本"就是每个工程层一个版本向量（`ProjectVersion`，没列出的工程层在这个版本里是空的）。

### 5.1 历史文档

- 命名版本存在一个单独的 Loro 文档里（`History`，同步时的 `DocKey` 是 `@history`），和工程层一样同步：会话用 `ProjectDocs { stage, history }` 作为 `DocSet` 就会同时同步两者。
- 保存为 `.bae` 目录里的 `history.loro`（`History::save` / `History::load`，临时文件 + 改名）；应用在 `Project::save` 时一起保存。共享目录模式下它的日志在 `updates/@history/`，`history.loro` 也作为基础快照来源读取。
- 结构：根 map `checkpoints`，键是命名版本 ID（UUID v7 十六进制，按时间排序），值是 map：

  | 键 | 类型 | 说明 |
  |---|---|---|
  | `name` | string | 名字，例如"给客户的第 1 版" |
  | `note` | string | 说明 |
  | `author` | string | 创建者 `AuthorId` |
  | `created` | i64 | Unix 毫秒 |
  | `stack` | string | 当时的层叠顺序（强 → 弱），JSON 字符串数组 |
  | `versions` | map | 工程层 ID → 版本向量（`VersionVector::encode()` 的二进制） |
  | `kind` | string | 可选，见 5.5：`"auto"` 是自动快照；没有这个键是命名版本 |
  | `auto_name`、`prev` | string | 只有自动快照有，见 5.5 |

- 每次修改的 Loro 提交信息和 Stage 一样有 `author` 和 `label`（Stage 的还有 `at`，见 5.8）（`checkpoint.create` / `checkpoint.rename` / `checkpoint.delete`，自动快照 `checkpoint.auto` / `checkpoint.prune`）。多人同时创建命名版本不会冲突（ID 不同）；同时改名命名版本后写者胜（保留自动快照见 5.5）。删除命名版本不影响工程本身的历史。

### 5.2 只读视图

- `History::view(stage, id)` / `history::view_at(stage, version, stack)`：为每个工程层导出那个版本的快照（`ExportMode::SnapshotAt`），组装成一个新的 `Stage`，包在 `VersionView` 里，只给出 `&Stage`，所以不能修改。版本等于当前版本的工程层直接复用。
- 层叠顺序用命名版本里记录的；后来从工程里删掉的工程层显示不了，列在 `VersionView::missing()`。
- 协作者的命名版本已经同步过来、但它引用的操作还没到时，返回 `SyncError::VersionNotAvailable`。
- 跨工程引用在视图里不挂载（显示为未解析）。

### 5.3 按 Prim 的差异

`History::diff(stage, from, to)`（`to` 为 `None` 表示当前）/ `history::diff(stage, from, to)` 返回 `Vec<PrimDiff>`，按当前层叠从强到弱、同一层内按 `path` 排序（同一路径上，新版本里的 Prim 排在被删除的之前）：

| 字段 | 说明 |
|---|---|
| `sublayer`、`path` | 哪一层的哪个 Prim（被删除的用旧路径） |
| `change` | `Added` / `Removed` / `Modified` / `Moved { from }`（移动或改名） |
| `attrs` | 意见（值、关键帧、表达式）不同的属性名 |
| `fields` | 其他不同的字段：`type`、`specifier`、`references` |
| `authors` | 两个版本之间改过这个 Prim 的作者 |
| `last_changed` | 其中最晚一次提交的时间（Unix 秒） |

**按节点身份匹配，不按路径**（`identity.rs`，回滚也用它）

- 镜像路径不是标识。多人并发新建同名 Prim 后，按兄弟顺序第一个用这个名字，其余的显示成 `<名字>_<peer>_<counter>`。版本向量相同的客户端看到的路径都一样：本地的删除、移动、撤销之后也按这条规则重新定名（`Sublayer::settle_names`，每一步提交之后做，只看这一步拿走或调过子项的父节点）。但同一路径在不同版本里可能是不同的 Prim：第一个被删掉或移走，下一个就接过这个名字。
- 撤销记的也不只是路径：每条逆操作带着它针对的节点（`Revert`），执行时先换成这些节点现在的路径。所以两个人同时新建同名的图层以后，各人撤销的都是自己那个；要删的那个已经没有了，就不删现在占着这个路径的别人的。删除再撤销得到的是新节点，新旧节点的对应关系记在 `Reborn` 里，更早的撤销步骤照样找得到。
- 放同类东西的文件夹（`masks`、`markers`、`effects`、`/assets/solids` 等）在放第一个时才建，所以两个人同时放第一个会各建一个同名的。导入后，文件夹显示成 `<名字>_<peer>_<counter>` 的那个人的客户端把自己的内容移进另一个，自己的留成没有内容的 `over`（`Sublayer::join_twins`，里面同名的文件夹也这样并；不删，因为别的客户端可能还没看到，正往里加东西）；在线时只由建它的人做，人走了没做的由 `Stage::join_left_twins` 做，几个人同时做结果一样。撤销“新建”时，里面已经有别人东西的文件夹不删。
- 引用（素材、父级、轨道遮罩、效果的图层参数、基本属性）写的是路径，同名的两个里后面那个换了路径，指向它的引用就落到前面那个上。所以有别人在、或者断线时，新建的 Prim 名字后面加 `_` 和 4 位标记（自己文档的 peer，`Stage::name_tag`，应用每次 `pump_sync` 前按在线情况设 `Stage::set_names_apart`），几个人不会起出同一个名字。界面显示的是 `name` 属性，看不到这个标记；移进别的文件夹的东西保持原来的名字。
- `NodeIndex`：为一个工程层的一个版本建立 `TreeID → { 父节点, 原始名, 兄弟序号, 路径, spec }`，只用镜像的公开 API（`children`、`node_id`、`node_path`、`spec`）。
- 原始名：镜像名的后缀恰好等于该节点自己的 `_<peer>_<counter>` 时去掉，否则就是镜像名，与 `Sublayer::rebuild` 的规则一致。所以同一个节点在每个客户端上的原始名都一样，不管它的镜像有没有重建过。
- 两个版本的 Prim 按以下规则对应：
  1. 两个版本里 TreeID 相同的是同一个 Prim。
  2. **重建别名**：撤销删除（`RestorePrim`）和回滚重建 Prim 时 TreeID 会变，这条让它们仍然显示为修改而不是删除加新增。只考虑只在新版本里的节点 n（父节点是 p，p 在旧版本里的对应节点）和旧版本里 p 下只在旧版本里、同类型的子节点，而且两边必须互为唯一的候选，才视为同一个：
     - a. **按冲突后缀**：n 的原始名等于旧节点的原始名加上旧节点自己的 `_<peer>_<counter>`（倒着比较时反过来）。bae-model 撤销删除时用的是镜像名，所以一个显示为 `<名字>_<peer>_<counter>` 的 Prim 删除再撤销后，新节点的名字就是这个字面值；回滚在名字被占用时也这样命名（5.4）。
     - b. 否则按同原始名。
     从上往下逐层匹配，a 先于 b（a 配上的旧节点不再参与 b），所以重建的整棵子树都能对上，包括里面同名的兄弟。b 也会把"删掉后又手动新建的同名、同类型 Prim"当成原来那个：例如删掉图层 `title`，之后有人手动新建一个也叫 `title` 的图层（同一个父节点下没有别的同名候选），差异报告为 `Modified`（列出不同的属性），不是 `Removed` 加 `Added`；回滚到删除之前的版本时，得到的内容一样（属性设回、子节点恢复），只是不删新建的那个节点，而是在它上面设回（`a_manual_re_creation_with_the_same_name_and_type_is_a_modification`）。候选不唯一时不猜：例如同一父节点下两个同名 Prim 都被删掉、又有人手动新建了两个同名的，四个都分别报告删除和新增；类型不同的同名新建也报告删除加新增。
- 对应上的 Prim：父节点（按对应关系）或原始名不同时报告 `Moved { from }`，`from` 取旧版本的路径，`path` 取新版本的，同时列出字段和属性的不同；否则只在字段或属性不同时报告 `Modified`。只因祖先移动或改名而路径变了的、只差冲突后缀的，不算移动。
- 没对应上的：新版本里的报告 `Added`，旧版本里的报告 `Removed`。
- 显示的路径分别取自各自版本的镜像。当前版本用本客户端自己的镜像，所以路径可能和别的客户端显示的不同，但列出的是同样的 Prim 和同样的变化。

**作者**：遍历两个版本之间的所有 Loro 操作（两个方向都算，所以也能倒着比较），把每个操作对应到它改的树节点（树操作的目标节点，或 map 所在节点），作者取提交信息里的 `author`。对应上的一对节点，两个节点的作者合在一起。

**没有报告的**：兄弟之间的顺序变化；祖先移动或改名带来的子孙路径变化。

**验证**（`crates/bae-sync/tests/identity.rs`）：用"并发同名新建后一方删除"的复现，两个客户端的镜像不同时，差异都只报告被删的那个，另一个同名 Prim 不报告移动、新增或删除；同一个 Prim 在两个版本里只差后缀时报告修改而不是移动；撤销删除后（再改名其父节点）仍报告修改；删除再撤销一个显示为 `<名字>_<peer>_<counter>` 的 Prim，或者删除再撤销装着一对同名 Prim 的文件夹，差异为空、回滚什么都不改；两个同名兄弟都被删再新建两个、类型不同的同名新建，都报告删除加新增；字面上像后缀但不是自己 ID 的名字（`foo_1_2`）原样保留；真正的移动、改名、交换名字、路径被重用都报告 `Moved`；随机新建、改名、移动、删除、撤销（名字故意冲突，顶层和文件夹里都有）后，两个客户端和一个从头加载的客户端算出的差异按节点完全相同。

### 5.4 回滚（PR F）

- `History::revert_to(stage, author, id, scope)` / `history::revert(stage, author, label, version, scope)`：把工程放回某个版本的样子，作为**一个新的撤销单元**（标签 `revert to <名字>`），不改写历史：协作者像收到普通修改一样收到回滚，作者可以撤销它，其他人的撤销栈不受影响。
- 范围 `RevertScope`：`Project`（当前层叠的所有工程层）、`Sublayer(id)`、`Prim(path)`（这个 Prim 及其子孙，所有工程层）。`Prim` 的范围也按节点判断，一个 Prim 在范围里，只要它在任一边的节点在范围里：
  - 当前这边：当前镜像里 `path` 下的子树。
  - 那个版本这边：现在 `path` 上那个 Prim 在那个版本里的对应节点的子树（所以用现在的路径或改名前的路径都指同一个 Prim，改过名的 Prim 不会只删不恢复，也不会恢复出第二个）；现在 `path` 上没有 Prim，或者它在那个版本里没有对应节点时，退回那个版本里 `path` 下的子树。
  - 同一个 Prim 两边按同一个判断，所以移进或移出范围的 Prim 要么既删除又恢复，要么都不做。
  - `path` 由执行回滚的客户端自己的镜像解释：镜像不一致时（5.3），两个客户端上同一个路径可能指不同的 Prim。
- 做法：按节点身份（同 5.3，包括重建别名）决定删除、恢复和设字段：
  - 当前有、那个版本里没有对应节点的 Prim 删除（只删最上层，子树随之删除）。
  - 那个版本里有、现在没有（或者随祖先一起被删掉）的 Prim 连同整个子树恢复到原来的位置：父节点按 TreeID 找，放在它当前的路径下，兄弟序号用那个版本的。按那个版本的树序恢复（父节点在前，兄弟按序号），所以一起恢复的兄弟顺序不乱。
  - 只在 `Prim` 范围里：父节点已经不在、又不在范围里（不恢复）时，放到现在占着父节点旧路径的那个 Prim 下面；那里也没有 Prim 就报错 `SyncError::RevertParentGone { sublayer, path, revert }`（"cannot restore <path> …: its parent no longer exists; revert <revert> first"），`revert` 是旧路径上现在已经没有 Prim 的最上层祖先，也就是要先回滚的那个（例如回滚 `/comps/A/layers/x` 而 `/comps/A` 已删除时是 `/comps/A`）；在规划时就发现，整个回滚不生效。以前报的是 `PrimNotFound`（父节点的旧路径），用户看不出要先回滚哪一级（`reverting_one_prim_whose_ancestors_are_gone_names_what_to_revert_first`）。命令 `version.revert` 的错误文字就是这一句。
  - 不丢也不重复：随祖先一起被删掉、在那个版本里存在的 Prim，即使不在范围里也恢复到原来的位置；随祖先的子树一起恢复的 Prim 如果现在在别处（后来移出去了），那里的也删掉。
  - 移动或改名过的 Prim（对应上了，但父节点或原始名不同）在当前位置删除，再在原来的位置恢复，结果和以前按路径做的一样。
  - **按范围回滚会连带删掉范围外的新子节点**：一个 Prim 在那个版本之后被移出范围（例如从 `/A/p` 移到 `/C/p`），按 `Prim(/A)` 回滚时它在 `/C/p` 被删掉、再在 `/A/p` 恢复，它现在的整棵子树随之删除；其中那个版本之后才新建、现在位于 `/C/p` 下的子 Prim（不在 `/A` 的范围里）也被删掉，而且不会恢复（那个版本里没有它）。回滚整个工程时这正是那个版本的样子；按范围回滚时，`/C` 下的内容也被动到，用户可能想不到。回滚可以撤销，撤销后都回来。没有改成把这些子节点留在原处：要先把它们移出被删的 Prim，可移到哪里都不是它们原来的位置，所以只在 `version.revert` 的说明和这里写明。
  - 两边都有的 Prim 把类型、specifier、引用和不同的属性意见设回去（`SetAttr`，那时没有的属性清除意见）。
- 每一步先按 TreeID 记下（`RevertPlan`），应用前才从当前镜像查出路径（`node_path`），再变成普通的 `Op`。
- 恢复用的名字：原始名。如果同一父节点下留下来的兄弟已经有这个原始名（例如协作者并发新建的同名 Prim），改用 `<名字>_<peer>_<counter>`，后缀是被恢复的那个旧节点自己的 TreeID，也就是镜像重建时它会显示的名字；留下来的那个不动。恢复的子树里的名字也用原始名，同级重名时按兄弟顺序，第一个用原始名，其余的同样加自己旧节点的后缀，和重建后的镜像一致。只比较原始名、后缀只取旧节点的 ID，所以不管哪个客户端执行、镜像有没有重建过，结果都一样。这个名字让新节点按重建别名 a（5.3）对上旧节点：回滚之后和那个版本的差异为空，再回滚一次什么都不改，协作者在恢复出来的 Prim 上的修改也不会被下一次回滚删掉。（字面上已经被占用的极少情况再加 `_2`、`_3`……，这时就对不上了。）
- 不恢复的：两边都存在的兄弟 Prim 之间的顺序；已经从层叠里删掉的工程层。那个版本里还不存在的工程层会被清空（工程层本身保留，层叠变化不可撤销）。
- 验证：整个工程回到 v1 后内容和 v1 的只读视图一致（包括子 Prim 顺序），v1 到当前的差异为空，回滚的修改都记在执行者名下，旧的版本向量仍被包含（历史没改写）；一次撤销恢复 v2 的内容，另一个作者的撤销栈不变；只回滚一个 Prim、只回滚一个工程层。按节点身份（`tests/identity.rs`）：回到删除之前，恢复的是被删的那个 Prim（名字带它自己的后缀），协作者的同名 Prim 不动，之后差异为空、再回滚什么都不改；镜像过时的客户端和另一个客户端执行回滚，交换后结果完全相同；装着一对同名 Prim 的文件夹被删后回滚，两个子 Prim 的名字和重建的镜像一致，两个客户端相同；一起删掉的兄弟恢复后顺序不变；随机新建、改名、移动、删除、撤销（名字故意冲突，顶层和文件夹里都有）后两个客户端各自回滚，内容相同、原有的每个 Prim 按节点都相同、和那个版本的差异为空、再回滚一次什么都不改；移动、改名、交换名字后回滚，内容和子顺序回到原样，差异为空。`Prim` 范围：改名后用新路径或旧路径回滚都恢复成原来的一个；祖先改名后回滚子 Prim 能恢复被删的孙 Prim；本客户端在该路径上显示的是协作者的同名 Prim 时只回滚它；移进移出范围的 Prim 不丢不重复；父节点被同名的新 Prim 替代时放到新的下面；父节点已经没有时报 `RevertParentGone`，指出要先回滚的最上层祖先（不只是父节点），什么都不改，回滚那个祖先之后恢复；删掉后又手动新建的同名、同类型 Prim 在差异里是修改，回滚时在新节点上设回（`a_manual_re_creation_with_the_same_name_and_type_is_a_modification`）。

- **命令**：`bae_sync::register_commands(&mut registry)` 注册 `version.revert`，参数 `version`（`ProjectVersion::to_json()` 的形状：工程层 → (Loro peer ID 十进制字符串 → 操作数)）、可选 `sublayer` 或 `prim`（两个都给是参数错误），输出 `{edits}`（实际应用的操作数）。Agent、脚本、菜单都走它；命名版本本身是元数据（`History`），由 17 的工具查到 `version` 后调用这个命令（见 17 任务书的请求）。

### 5.5 自动快照

不用起名字也能回到过去。和应用的"自动保存"（`crates/bae-shell/src/autosave.rs`，按首选项把工程复制成文件）不同，自动快照只是 `History` 里的检查点（记下每个工程层的版本向量），不复制工程。引擎在 `history/auto.rs`；首选项和版本历史面板由应用接（已在 11 任务书提了请求）。

**种类**

- 检查点 map 多了三个可选键：

  | 键 | 说明 |
  |---|---|
  | `kind` | `"auto"`：自动快照。没有这个键：命名版本（包括旧客户端写的所有检查点）。其他值：更新的客户端写的种类，当作命名版本（永不清理） |
  | `auto_name` | 自动快照创建时的名字 |
  | `prev` | 创建者当时看到的最新自动快照的 ID（没有为 `""`）。`prev` 相同的两个快照是并发做的 |

- API：`Checkpoint::kind`（`CheckpointKind::Named` / `Auto` / `Other(String)`）、`Checkpoint::is_auto()`；`History::checkpoints()` 两种都列出，`named_checkpoints()`、`auto_snapshots()`、`checkpoints_where(f)` 过滤。
- 旧客户端只读 `name`、`note`、`author`、`created`、`stack`、`versions`，所以自动快照在它那里就是一个普通命名版本，名字是 `自动快照 2026-11-27 14:30`（`auto_snapshot_name(created, 偏移)`，时间按 `AutoSnapshots::utc_offset_minutes`，由应用设为本地时区，默认 UTC）。新客户端不显示这个名字：按 `kind` 用界面语言的标签，加上 `created`（Unix 毫秒）换算的本地时间。
- **改名即保留**：`name` 不等于 `auto_name`，或者 `note` 不为空，就算命名版本，旧客户端改的名也一样。界面上的"保留这个快照"就是改名。
- 新客户端的 `rename_checkpoint` 改自动快照（按上面的规则解析出的种类是 `Auto`）时，把它**另存为一个新 ID 的命名版本**（字段照抄，去掉上面三个键），在同一次提交里删掉原来的自动快照，返回新 ID。改命名版本时 ID 不变，包括旧客户端改过名的自动快照：它已经是命名版本，原地改名，同时去掉上面三个键，所以以后改回原来的名字也还是命名版本。原因：Loro 里删除一个键会盖过对它内部的并发修改，原地改名的快照如果同时被别的客户端（例如离线了很久的）清理掉，合并后就没了；新 ID 是清理的一方没见过的键，删不到。两个人同时保留同一个快照会得到两个命名版本。旧客户端只会原地改名，仍可能和并发的清理一起丢失。

**什么时候做**（`AutoSnapshots { enabled, interval, retention, utc_offset_minutes }`，`interval` 默认 10 分钟）

- 每个客户端的应用定期调用 `tick(history, stage, author, 墙钟, 单调时钟)`（几秒一次即可），同时满足两条才做一个快照：
  1. **时间**：本客户端测得最新的那个自动快照（谁做的都算）已经过了 `interval`。最新的是本客户端做的就等 `interval`，否则多等半个间隔。所以多人在线时通常只有做了上一个的客户端做下一个，它离开后其他人晚半个间隔接手。还没有自动快照时，从第一次 `tick` 开始计时。
  2. **有变化**：没有一个检查点（任何种类，命名版本也算）的层叠顺序（`stack`）和当前相同、版本又包含当前版本。协作者的检查点里多出还没到本地的操作时也算包含，因为本地没有新东西；只调整层叠顺序、删除或加入工程层也算变化。层叠顺序是每个客户端自己的（第 2.5 节，不同步），所以只和本客户端自己的变化比：本客户端的层叠和它上一次被检查点记下时（自己做快照时，或者找到层叠相同、版本包含当前的检查点时；没有检查点时第一次 `tick` 的工程也算）相同，就只比版本，任何人的检查点（不管层叠）包含当前版本都算没变；层叠变了、或者还不知道（打开工程后还没比过）才连层叠一起比。所以协作者的层叠和本地不同（顺序不同，或者还没把对方新建的工程层加进来）时，不会在对方每次做完快照后再做一个只是层叠不同的。本客户端看着消失的检查点仍然算（别人或自己删掉的，清理掉而没有更新的快照包含它的；最多记 8 个，一次消失得更多时忘掉最老的），所以删掉最新的快照不会马上又做一个一模一样的；第一次 `tick` 时还没有任何检查点的，那时的工程也算，所以只打开、没人改的工程不写任何东西。
- 做快照是对历史文档的一次提交（标签 `checkpoint.auto`，连同它引起的清理），不碰工程数据，不进任何撤销栈。`tick` 只拿 `&Stage`，不可能在事务中途执行。返回 `Result<Option<CheckpointId>>`。`due_at()` 给出最早什么时候可能做下一个（还要有变化）。
- **时钟**：间隔用单调时钟（`Instant`）计。第一次看到一个快照时按它的墙钟年龄往前推，但不推到未来：同步迟到的、打开工程时已有的快照按做的时候算；墙钟快的机器做的（时间戳在未来）从看到时算。所以哪台机器的墙钟错了，快照既不会停（未来的时间戳顶多挡一个半间隔），也不会泛滥，也不会提前删掉别人的快照（见下面"清理时的年龄"）；墙钟慢的机器做的快照，别人可能马上接着做一个，只在交接时多一个。打开工程时最新的快照已经超过一个半间隔、而工程又有没快照过的修改（上次关闭前改的，或者别人改的），会马上做一个。
- **空闲开销**：没到时间的 `tick` 只比较一次历史文档的版本向量；历史变了才重读检查点；到时间后才算 `ProjectVersion::current`（每个工程层的版本向量，不导出、不扫描工程），工程没变就按 `Stage::revision` 缓存结果，不再重算（只改了版本、没有任何可见变化的远端操作要等下一次可见变化）。`stats()` 记录读历史、算版本的次数。

**清理**（`Retention`，确定性）

- 只删自动快照的元数据，工程历史不变；命名版本永远不删；最新的自动快照（按 `created`、再按 ID）永远保留。其余的自动快照在以下情况删除：
  - **重复**：存在一个 `prev` 相同（并发做的）、更新、`created` 晚不到半个间隔、版本包含它的版本的快照。版本不同（例如有修改还在路上）的并发快照都保留。
  - **稀疏**：它所在的层每个时段只留最新的一个，而同一时段里有一个更新、版本包含它的版本、而且**是在它之后写的**快照：写那个快照的客户端当时已经有它（历史文档里写那个检查点的操作在因果上晚于写它的操作，`ContainerID` 给出写入的操作，`frontiers_to_vv` 给出那时的版本）。`created` 来自各自的墙钟，墙钟快的协作者早做的快照可能显得更新，所以不能只按 `created` 判断谁在后。时段从 Unix 纪元按 UTC 切，所以所有客户端切得一样。单人或一直在线的协作者，后面的快照总包含前面的，就是每个时段一个；两个人各自离线工作时，两边的快照版本互不包含，每个时段各留一个，所以重新连上之后，每个人都还能回到只有自己修改的那些时刻（合并发生的那个时段除外：那里合并后的快照包含两边）。
  - **过期**：比最后一层还老。
- 默认层级（`RetentionTier { until, every }`）：最近 1 小时全留；1 小时到 1 天每小时（UTC 整点）留最新的一个；1 天到 30 天每天（UTC 日）留最新的一个；更老的删除。`Retention::keep_all()`：只去重。
- **清理时的年龄**：清理的一方（`tick` / `prune` 的 `author`）自己的快照按本机墙钟算年龄。其他作者的快照，先按这个作者的钟算：这个作者的钟现在最多是"他最新的快照的 `created`，加上本客户端第一次看到那个快照以来（单调时钟）过去的时间"，也不超过本机墙钟。另外，一个快照至少和在它之后写的快照（见"稀疏"）一样老，那个快照按它自己作者的钟算；但不超过本机墙钟直接算出的年龄。所以：
  - 墙钟快的机器不会把别人的快照提前稀疏或过期（它自己的照常按自己的钟清理；它在别人的快照之后写的快照按它自己的钟算，年龄是对的），墙钟慢的机器做的快照，别人按看到以来的时间算，也不会一到就过期。
  - 不再做快照的人（离开了工程，或者一直不是做快照的那个）的快照，随在它之后写的别人的快照一起变老，按时过期。只靠"看到以来的时间"的话，每次打开工程都会把它们当成刚做的，永远不过期。
  - 只有一台机器的钟在两次之间被往前拨（例如原来慢了很多，后来校正）而本机墙钟又快的时候，才会把别人的快照算老。作者是唯一能区分时钟的标识，同一个作者在两台时钟不同的机器上仍然按本机墙钟。
- **多个客户端同时清理不会删光**：除了过期，删除一个快照总要有一个更新、版本包含它的快照，所以视图、时钟或设置不同的客户端各自清理，删除取并集，顺着"因为谁被删"往上找总是找到更新、包含它的，最后停在一个被保留的，或者一个过期了的。稀疏只认在它之后写的快照，那个快照按哪个清理方的钟（只要对它的作者是对的）过期了，被删的那个至少一样老，也该过期了；所以一个快照的版本不会在它按真实时间到期之前就没有任何检查点包含。唯一的例外是重复：并发的两个快照只能按 `created` 比，两个作者的钟差 `d` 时，留下的那个可能早做了 `d`，也就早 `d` 过期；这要两人在钟差那么久里都没收到对方的快照、工程却一样，实际上只在同步延迟之内发生。每天最新的那个只会作为重复或过期被删。设置相同、时钟相同、看到快照到达的时间也相同的客户端删得完全一样。间隔和保留层级是个人首选项，设置不同时删除取并集，最激进的设置生效，上面的保证不变。
- **谁清理**：做快照的客户端在同一次提交里清理；收到别人的检查点后，只有"最新的快照是自己做的"那个客户端清理（标签 `checkpoint.prune`），所以并发的重复很快被删掉，又不会人人写一样的删除。`AutoSnapshots::prune(history, author, 墙钟, 单调时钟)` 可以随时手动执行。
- **文件大小**：清理只删 `checkpoints` 里的键，Loro 的操作日志仍保留每个做过的快照的写入和删除，所以 `history.loro`（`History::save` 每次整个重写，新协作者也要下载它）随做过的快照数增长，而不是随保留的个数：2 个工程层、1 个 peer 时每个约 250 字节，每 10 分钟一次、连续编辑 30 天（做了 4320 个、保留 58 个）约 1.1 MB，工程层和会话（每个会话一个新 peer）越多越大。压缩见 5.6。

**回滚标签**：回滚到自动快照的撤销标签是 `revert to automatic snapshot <UTC 日期 时间> UTC`（`Checkpoint::revert_label()`），不用给旧客户端看的中文名字；命名版本仍是 `revert to <名字>`。

**Agent**：bae-agent 的 `history_list` 默认只列命名版本（和以前一样），参数 `kind` 为 `auto` / `all` 时列自动快照 / 两种都列；每项多了 `kind`（`named`、`auto`，或者更新的客户端写的种类，当作命名版本）。其他历史工具对两种检查点一样用，`stage_describe` 查看自动快照时开头写 `Automatic snapshot`。

**验证**（`crates/bae-sync/tests/auto_snapshots.rs`，假时钟，不 sleep；`history/auto.rs` 的单元测试）：到时间且有变化才做，名字、时间、作者、版本、提交标签正确，工程和撤销栈不变；到时间但没变化不做，之后一有变化马上做；命名版本也算快照，协作者多出操作的版本也算包含；空闲一天（每 6 秒一次 `tick`）不重读历史、只算一次版本、不写任何东西；停用后什么都不做；模拟 32 天每 10 分钟一次修改，最后一小时 6 个、之后每小时一个、每天一个、30 天前的都删掉，命名版本和改了名的自动快照保留；两个客户端经 Hub 同时到期、各做一个后去重成一个，此后只有一方每 10 分钟做一个，它离开后另一方 15 分钟后接手，两边用同一时钟清理删得一样；三个客户端并发各做一个，由最新的那个的创建者去重，或者三个各自清理，都只剩一个且一致；版本不同的并发快照都保留；旧客户端读到的是普通命名版本，它改名后、旧客户端写的无 `kind` 检查点、未知 `kind` 都永不清理；一台机器墙钟快或慢一天、一年，另一台既不被挡住也不泛滥（每 10 分钟一个）；随机快照（含并发重复、版本互不包含的分支，作者的钟差几小时到几天，写入的因果关系随机）由时钟、窗口、层级都不同、对别人的钟只知道个大概的两个客户端清理，并集里最新的保留、每个按真实时间还没到期就被删的都有一个版本包含它的被保留（钟不同的作者之间有并发重复时，放宽到钟差）、每天最新的只作为重复或过期被删；只按 `created` 判断"更新"的旧规则过不了这个测试。另外：一方离线时保留一个快照（改名），另一方同时把它清理掉，合并后命名版本还在（新 ID，字段不变）；墙钟快 30 分钟到一年的协作者加入后马上做快照并清理，另一个人最近一小时的快照一个不少，两小时后按真实经过的时间稀疏成每小时一个；两人各自离线三小时，重新连上一个半小时后，每人离线的每个小时都还留着一个只有自己修改的快照；删掉最新的快照（自己删或协作者删）后，没有修改就不再做；只调整层叠顺序、删除或加入工程层都会做快照，调回某个检查点已有的顺序则不做；没有检查点、没人修改的工程六小时里什么都不写；旧客户端只加了说明（名字不变）的快照算命名版本、永不清理；版本不列出的工程层只有为空时才算被包含；回滚到自动快照的撤销标签。复查后补的：鲍勃（钟准）在没收到爱丽丝（钟快两小时）早 100 分钟做的同一状态的快照时做了一个，卡罗尔（钟快一天）最新的快照不包含这个状态，爱丽丝的到期时鲍勃的还在，再过 100 分钟才到期；鲍勃做了两天快照后离开，爱丽丝每周开一小时（每次新的 `AutoSnapshots`），鲍勃的快照满 30 天前一直在、第 6 周起全部过期；十个只有层叠不同的快照，层叠调回第九个的样子后一次清理掉九个，不再做快照；协作者的层叠顺序和本地不同、只有对方修改时，谁都不做版本已被包含的快照，自己调整层叠仍然做；旧客户端改过名的自动快照，两人同时改名得到同一个 ID（后写者胜），改回自动名字仍是命名版本；做快照的那次提交就把同一时段里更旧的稀疏掉；随机协作者（钟差 50 分钟到一天，钟快一天的会离开几小时，轮流修改、调整层叠、保留快照，然后安静两小时、手动清理）每分钟检查每个客户端：快照按真实时间到期前不会没有检查点包含它，保留的快照不丢，最后空闲的后一半没人写（默认 8 个种子，`AUTO_SIM_SEEDS` / `AUTO_SIM_START` 跑更多；旧规则在种子 6 上失败）。更长的随机模拟在 `crates/bae-sync/tests/auto_snapshots_sim.rs`（默认 `#[ignore]`，每个种子调试构建 5–20 秒、release 2–7 秒，`-- --ignored` 默认跑 64 个（release 四线程约一分钟），`BAE_AUTO_SIM_*` 环境变量见文件开头）：2–4 个客户端经有延迟、丢包和重复的 `Relay` 同步工程和历史，各自的间隔、保留层级和墙钟（差到三天）都不同，随机修改、调整层叠、建命名版本、保留和删除快照、手动清理、离线、关闭再打开工程；每一步检查命名版本和保留的快照不丢、快照按真实时间到期前总有检查点包含它，每次 `tick` 检查没有多余的写入和多余的快照，最后空闲的后一半没人写、所有客户端的历史相同。旧规则在种子 59 上失败。

### 5.6 还没做

- 分支与合并：见 5.7（应用里的界面待做）。
- 历史文档压缩：清理不让 `history.loro` 变小（5.5"文件大小"）。浅快照（`ExportMode::ShallowSnapshot`）会让版本比浅快照起点还旧的协作者（离线的、共享目录里的旧日志）无法再增量合并，所以要等能确认所有协作者都已经到了某个版本之后，才能把那之前的历史丢掉。
- 命名版本的创建、列表、差异的工具：`History` 不在 Stage 里，由 17 在 `Workspace` 里持有并暴露成工具（已在 17 任务书提了请求）。

### 5.7 分支与合并（`branch.rs`、`lines.rs`、`merge.rs`）

从某个版本分出一条线（例如客户修改的 A/B 方案），在上面改不影响主线，之后合并回主线；也可以把主线的新修改合进分支。

**线（`Line`）**：`Main`（主线，就是现在的工程）或 `Branch(BranchId)`。每条线是一套完整的工程层文档。同一时刻只编辑一条（应用里的 `project.stage`），其余的也在内存里、照常同步：这次会话里打开过的线保留为 `Stage`（各自的撤销栈还在），没打开过的只是 Loro 文档（不建镜像，协作者在别的分支上改不占界面线程重建镜像），第一次切过去时才建成 `Stage`。

**分支的文档：在基点 fork 出来的 Loro 文档**

- 新建分支：来源线的每个工程层在基点版本 fork 一份（`ExportMode::SnapshotAt` 导入新文档，同 5.2 的只读视图）。fork 不产生操作。分支上的修改用新的随机 peer：每个会话里每条线的每个文档各用各的，同一个 peer 绝不在两个文档里写（合并时操作 ID 会撞）。
- 所以分支和来源线共享基点之前的全部历史，基点之前就有的 Prim 在两边 TreeID 相同：差异、回滚、冲突提示都照常按节点身份工作（5.3）；合并就是 Loro 导入（见"合并"），合并之后两条线的历史也是共同的，再合并只带来新操作。
- 同步键 `DocKey::Branch { branch, sublayer }`，线上名字 `@branch/<branch-id>/<sublayer-id>`。共享目录的日志在 `updates/@branch/<branch-id>/<工程层>/<client-id>.log`，基础快照在 `branches/<branch-id>/<工程层>.loro`（保存工程时写，4.4 也把它当来源读）。Hub 用 `DirTransport` 存盘，同样的目录。
- 本地 fork 省流量：协作者新建的分支（`@history` 里出现了它的元数据），本地来源线已经包含基点时，就在本地 fork 一份（内容相同），会话之后只交换分支自己的操作；还不包含基点时先建空文档，由同步补齐（对方会把基点之前的历史也发一遍）。
- 接口：`fork(stage, base, stack)` 做分支的文档；`Lines` 存不在编辑的线（`insert`、`switch`、`stage`、`snapshot_reader`）；每次同步之后 `Lines::refresh(history, line, stage)` 跟上历史（新分支、删掉的分支、分支层叠里新加的工程层；`active_removed`：正在编辑的分支被别人删了，应用切回主线）；`ProjectDocs::with_lines(stage, history, line, lines)` 把所有线和历史作为一个 `DocSet` 同步；`Lines::save` / `Lines::load` 读写 `branches/`。

**元数据**：`@history` 里新的根 map `branches`（旧版本不读它），键是分支 ID（UUID v7 十六进制，同命名版本），值是 map：

| 键 | 类型 | 说明 |
|---|---|---|
| `name`、`note`、`author`、`created` | | 同命名版本（5.1） |
| `from` | string | 来源线：空串是主线，否则是分支 ID |
| `from_checkpoint` | string | 可选：从哪个版本分出来的 |
| `base` | map | 工程层 ID → 版本向量：来源线在基点的版本 |
| `stack` | string | 这条线的层叠顺序（强 → 弱，JSON 字符串数组），分支里新建、删除工程层时更新 |
| `checkpoints` | map | 这条线的命名版本和自动快照，结构同 5.1 的 `checkpoints` |

- 合并记录在另一个根 map `merges`（键是 UUID v7）：`{source, target, author, at, before}`，`source`、`target` 是线（空串是主线），`before` 是合并前自动建的命名版本 ID（`History::record_merge`、`merges`）。
- 同时建分支不冲突（ID 不同）；同时改名后写者胜。删除分支删掉它的元数据（连同它的版本），保存时删掉 `branches/<branch-id>/`。之后它的文档从各处离开：
  - **删掉的和还没听说的分得开**：历史文档里它的条目有过、现在没了，就是删掉的（`History::is_deleted_branch`：Loro 的 map 里删掉的键仍记得最后的编辑者，存盘、加载、增量导入之后都一样）。还没听说的分支不算：它的文档可能先于条目到，照样保存。分支 ID 不重用，删了就一直是删了（`a_deleted_branch_is_told_from_one_not_heard_of`）。
  - **会话**：`DocSet::retired` 对这些文档为真（`ProjectDocs` 和 Hub 的 `MemDocs` 都看自己的历史文档）。会话不再提供、不导入、不算没同步。这条链路上出现过的（对方列出、发来过或发过去过的），会话告诉传输层忘掉它（`Transport::forget`，每条链路每个文档一次；不看对方最近的 `Hello`：共享目录在写完之前就回答了会话的 `Hello`，列不出刚发过去的）。
  - **Hub**：`MemDocs` 每次 pump 之后丢掉这些文档，之后再来也不建（`MemDocs::drop_retired`）；存盘链路忘掉它时，删掉 Hub 自己在工程目录里的日志，重启后不再加载（`services/bae-hub/tests/branches.rs` 的 `a_branch_deleted_through_the_hub_leaves_it`，以及 `a_relays_folder_drops_a_deleted_branch`）。以前 Hub 一直留着它，客户端的 `Hello` 又不列它，Hub 每个 `Hello` 周期（5 秒）都把整个分支文档（带基点之前的全部历史）给每个客户端再发一遍，重启后又从工程目录加载回来（`a_branch_deleted_through_a_hub_leaves_it`：小测试项目里 10 个周期两个客户端收了 6825 字节，现在是 0）。
  - **共享目录**：每个写过它的客户端发现分支删了，就删掉自己的日志（新格式的不碰，只读打开的不删），也不再读别人的。离开了的客户端的日志由清理（4.7，开了 `inactive_after` 时；应用默认开，3 天）原样删掉，不接管：里面的东西不用留。清理关掉时，这些日志要等写它们的客户端回来自己删（`a_deleted_branch_leaves_the_shared_folder`）。以前规格说"由 4.7 清理"，其实清理把它们当普通日志接管，向会话要一份它已经没有的快照，一直删不掉。
- 主线的版本仍在根 `checkpoints`。分支上的版本放在分支自己的 `checkpoints` 里，不放根上：放在根上的话，旧版本会把分支上的版本当作主线的打开（报 `VersionNotAvailable`），它的自动快照清理还会把包含基点的分支快照当作"更新的、包含它的"快照，去稀疏主线的快照。
- 自动快照（5.5）按线（`AutoSnapshots::line`，应用每条线一个）：只给正在编辑的线做，清理只在同一条线的快照之间比较（分支的版本包含基点，跨线比较会误删主线的快照）。
- `History` 里按线的方法都带 `line`（`create_checkpoint`、`checkpoints`、`named_checkpoints`、`auto_snapshots`、`checkpoints_where`）；按 ID 的（`checkpoint`、`rename_checkpoint`、`delete_checkpoint`、`view`、`revert_to`、`diff`）在所有线里找，`Checkpoint::line` 说明是哪条线的。

**协议**：`PROTOCOL_VERSION` 改为 2。旧版本解析不了 `@branch/...`，会丢掉整个含这个键的 `Hello`（Hub 客户端跳过解码失败的消息），和新版本之间的同步就全断了。所以会话只在对方的 `Hello` 说了 `protocol >= 2` 之后才列出、发送分支文档：第一个 `Hello` 不列；对方的 `Hello` 到了，分支文档算"本地出现了新文档"，马上再发一个 `Hello`。`Relay` 对每个连接同样处理。旧版本的应用读共享目录时本来就跳过解析不了的文档目录（读日志、4.7 清理都是），也不读 `branches/`。Hub（`services/bae-hub`）和应用用同一个 `bae-sync`，转发和存盘都按文档键，不用另外改：升级之后分支照常经 Hub 同步、存进它的项目目录（`services/bae-hub/tests/branches.rs`）；旧 Hub 不同步分支。

**旧 Hub（对方协议低于 2）**：对方的 `Hello` 说的协议低于 `BRANCHES_SINCE`（v0.1.x 的 Hub）时，这条链路上从不发分支文档；重试、重连到它也一样，只有升级 Hub 才行。`SyncSession::withholds_branches()` 这时为真；工程里有分支时 `ConnectionStatus::branches_withheld` 也为真（它变化时 `generation` 变），界面提示 Hub 版本太旧（7.9）。

- `unsynced` 对分支文档改成和对方手里同一工程层的**主线文档**比。分支用自己的 peer 写（上面"新建分支"），所以分支上的修改一定是主线没有的操作：改过的分支照样算没同步（修改只在本机，旧 Hub 不存分支，离开时要提示，7.7）。从主线建、没改过的分支只有基点之前的主线历史，主线同步之后不算；合并进主线、主线发出去之后也不算，对方已经有了这些操作（在主线里）。从改过的分支建的分支带着那个分支的修改，主线没有，算没同步。以前拿分支自己的键去比，这样的对方永远没有这个键，所以每个分支，改没改过，都一直算没同步：状态栏一直是"正在同步"，关闭、退出每次都当作有没保存的修改（`a_remote_too_old_for_branches_counts_only_edits_on_them_as_unsynced`）。
- `Connection` 不为这些分支上的修改定 `min_send_interval` 的闹钟（`held_back` 不算它们）：没有哪次 `pump` 能发出去，闹钟只会白白叫醒应用。
- 对方的 `Hello` 到之前（以及 `reset()` 之后、下一个 `Hello` 之前）不知道它的协议，什么都不算扣下；链路断开（`forget_unconfirmed`）之后还按旧链路算，和对方确认过的主线比。同一条链路上对方后来说了 `protocol >= 2`，分支文档马上发出去。
- `@history` 照常经旧 Hub 同步，所以协作者看得到分支，却收不到分支的内容：他们那里的分支只有在本地 fork 出来的基点内容（上面"本地 fork 省流量"），或者是空的。分支合并进主线之后撤销合并，或者冲突用了目标线的值，分支自己的样子也只在本机。要留着这样的分支，在本地保存工程，或者升级 Hub。

**分支第一次传输**：Hub（存的是普通 Loro 文档）和共享目录自己不会 fork，对新的 `@branch` 键什么都没有，所以分支文档第一次发过去的是从空版本起的增量：基点之前的全部历史加上分支自己的操作，一条消息（共享目录里是一条记录）。只有本地先 fork 过的一方（上面"本地 fork 省流量"）才只收分支自己的操作。所以一个一点点长大、在主线上一直同步得好好的工程层，历史超过 Hub 的 `max_message`（默认 256 MiB）或共享目录的记录上限（1 GiB）之后，它的每个分支一建就同步不了。主线上这个工程层的修改照常同步，`@history` 也同步（协作者看得到分支）。

- 经 Hub：会话跳过这个分支文档，报一次 `MessageTooLarge`，`too_large(docs)` 列出它，一直算没同步（2.4 第 3 步）；不会变小，所以只在重连时再试，再失败（`a_branch_goes_out_with_its_whole_history_and_may_not_fit_where_main_does`：上限 64 KiB 的链路，工程层一次 8 KiB 长到 96 KiB 都同步了，分支只改一处也放不下，主线的小修改照常同步）。
- 写共享目录：增量超过记录上限，按"增量超过上限"立即列为 `TooLarge`（`link_notes().not_written`，4.3），不要修复用的快照（它包含这段增量，也放不下），关闭的结果是错误；每条新链路再来一遍，每次在界面线程上导出一次超大的增量（以前还要再导出一次超大的快照）。
- 两种都不会卡住，也不影响别的文档。界面提示"分支 <名字> 的工程层 X 太大"（7.9）。
- 代价：每个分支在共享目录和 Hub 里都多存一份基点之前的历史（保存的 `.bae` 里也是，见下面"保存"），分支多、工程层大时按分支数成倍增长。

**合并**（`prepare_merge` → `apply_merge`）

把来源线 S 合进目标线 T。T 可以是主线或另一条分支；"用主线更新分支"就是 S = 主线、T = 分支。

1. 后台线程（`Stage::snapshot_reader` 钉住 S 和 T）：把 T 复制一份（新 peer），导入 S 的全部操作。CRDT 的结果里，只有一边改过的元素就是那边的值；两边都改过的同一个元素（6.4 的"元素"：静态值、表达式、某个时间的关键帧；另外 Prim 的父节点和名字、Prim 的删除）由 Loro 的顺序（Lamport）决定，在用户看来是随机的。
2. 找两边都改过的：每个工程层的共同版本 = S、T 版本向量的交集（两边都向下封闭，交集也是一个版本）。从共同版本到 S、到 T 的操作各自按元素归类（复用 `ops.rs` 的解析），两边都有的就是冲突。按 `prefer`（默认 `Source`，来源线胜出，这是合并的本意）把结果和胜方不同的改成胜方的：值用 `SetValue` / `SetExpression` / `SetKeyframe` / `RemoveKeyframe`，位置和名字用 `MovePrim`；T 删了、S 改过的 Prim 按 5.4 恢复成 S 里的样子（`RevertScope::Prim`，父节点也被删了就恢复 `RevertParentGone` 指出的祖先）；S 删了、T 改过的保持删除。`prefer = Target` 反过来。这些修正作为合并者的一次提交（标签 `merge “S” into “T”`）写在副本上，Lamport 比两边的操作都大，所以结果确定，和谁做的操作多无关。
3. 得到 `PreparedMerge`：报告（`MergeReport`，见下）和要导入 T 的增量（副本里 T 没有的：S 的操作加上修正），以及 S 里有、T 的层叠里没有的工程层。界面先把报告给用户看（预览），确认后：
4. 界面线程 `apply_merge(T, line, history, prepared, author, before_name)`：先在 T 上建命名版本"合并“S”之前"（`before`），再把增量导入 T（`Stage::import_updates`，`origin = remote`，和收到协作者的修改一样），新的工程层按 S 里的相对位置插进 T 的层叠，在 `merges` 里记一条合并记录。T 上的协作者像收到普通修改一样收到合并，他们同时改的照常收到 6.4 的提示。

- **撤销合并**：导入的操作本身不能撤销（历史不改写）。但 AE 用户习惯合并完马上 Ctrl+Z：所以第 3 步还在结果的副本上算出"回到合并前"的回滚（5.4，`RevertScope::Project`，回到 T 被钉住时的版本），记下实际应用的操作，`apply_merge` 用 `Stage::push_undo` 把它作为合并者的一个撤销单元（标签就是合并的标签）压进 T 的撤销栈。所以合并后的下一次撤销就是撤销合并，重做再合并回来；之后做了别的编辑，就是普通的撤销。撤销单元里是按当时路径的操作，和别的撤销单元一样，之后被协作者改得不再适用的步骤跳过。之后任何时候也可以在版本历史里恢复到"合并“S”之前"。
- 预览之后、确认之前 S 或 T 又变了（协作者的修改）：照样导入，这些修改按 CRDT 的规则和合并结果合在一起，不另外报告。
- 合并之后分支还能继续改、再合并：只带来上次之后的新操作，已经解决过的冲突不会再报（共同版本已经包括它们）。
- 工程层只增不删：S 里删掉的工程层不从 T 里删（层叠变化不可撤销），报告里列出。

**`MergeReport`**

- `changes`：合并给 T 带来的变化，`history::diff`（5.3）从 T 合并前到合并后，按 Prim，带作者（S 上改的人；修正记在合并者名下）。
- `conflicts`：每个两边都改过的元素：`sublayer`、`node`、`path`、`attr`、`element`、`kind`（`Value { source, target }`；`Moved { source, target }`，两边的父路径和名字；`RemovedOnTarget`；`RemovedOnSource`）、`kept`（`Source` / `Target`）、`source_authors`、`target_authors`。
- `added_sublayers`；`kept_sublayers`：S 删了、T 还留着的。

**在线状态**：`PresenceState.line`（分支 ID，主线不写）。别的线上的人的选中、打开的合成、播放头和属性是那条线的，应用不用它们（不画标记，跟随不了），协作者面板写"在“<分支>”上"。

**冲突提示**：`ConflictTracker` 按线，切换线时重建（6.4"Stage 被替换时重建"）。离线时切换线，等待中的离线汇总作废（它只针对切走的那条线）。

**应用**（`apps/bae`、`bae-ui-collab`）

- 菜单 文件 ▸ 分支 ▸ 新建分支...（当前这条线现在的样子）、合并...、切换到 ▸（主线和各分支，正在编辑的打勾；菜单栏按历史文档的版本和当前线重建这个子菜单）、重命名分支...、删除分支...（后两个在分支上才可用）。
- 版本历史面板：顶部一行"分支：[下拉框]"选正在编辑的线（换一个就切过去），旁边新建分支...、合并...；列表是这条线的版本；行的右键菜单"从此版本新建分支..."；面板菜单也有分支的四项。
- 切换线：正在查看的只读版本回到当前；History 面板清空；共享时冲突提示重新开始（等待中的离线汇总作废）；每条线有自己的撤销栈，切换不清空。在分支上时窗口标题是"BAE - <工程> - 分支“<名字>”"。别人删掉了正在编辑的分支：回到主线，状态栏说明。下次打开工程回到上次在这台电脑上编辑的分支（`<状态目录>/project-branches.json`，按工程路径记，在主线上就不记；不进工程文件，协作者各自的）。
- Agent（MCP，只在应用里）：`branch_list`（各条线、正在编辑哪条、合并记录）、`branch_create`、`branch_switch`、`branch_merge`（来源、目标默认是来源分出来的那条线、`keep` 冲突时保留哪边，回复修改数和每处冲突）。它们要换正在编辑的舞台，所以工具调用只把活排进队列（`UserSide::branches`），应用在这次调用的工作区放开之后用 `Document`（实现 `bae_agent::Branches`）做完，回复等它。用户的画面跟着切换，合并之后用户的编辑 ▸ 撤消能撤回。`history_list`、`history_checkpoint` 针对正在编辑的线。
- 合并对话框：合并 [线] 到 [线]（在分支上默认合并到它的来源线，在主线上默认最新的分支），"两边都改了同一处时：保留“S”的修改 / 保留“T”的修改"（全部的默认），每一处冲突下面也能单独选保留哪边（`MergeChoices`：默认加上逐条的选择，按 `ConflictId` 即工程层、节点和元素对上，预览随之重算；改全部的默认会清掉逐条的选择）；预览在后台线程算（`prepare_merge`），算好前显示"正在比较…"，之后"N 处修改，其中 M 处两边都改过"：两边都改过的（每处说明用了哪边、删掉的是恢复还是保持删除）、新增的工程层、按图层的修改（同版本历史的差异）。没有新内容时不能合并。合并（Enter）时先切到目标线再 `apply_merge`，所以编辑 ▸ 撤消马上显示"撤消 合并“S”"。
- 保存：`.bae` 里 `branches/<branch-id>/<工程层>.loro` 是完整快照（含基点之前的历史：每个分支多一份工程历史的大小），在分支上保存时工程本身写的仍是主线；删掉的分支的文件夹保存时删掉。打开时按 `@history` 里的分支加载，文件缺了（协作者刚建的分支）就按基点 fork。单个文件（`.bae`、`.baez`）里放在同名的条目里。是否脏按每条线的保存点判断。

**验证**

- 引擎（`crates/bae-sync/tests/branches.rs`）：
  - 从当前状态、从某个版本新建分支：分支和主线互不影响，基点之前的 Prim 两边 TreeID 相同；保存再打开还在。
  - 同步（Hub、共享目录）：不在分支上的协作者也收到分支的修改；本地 fork 的分支只收分支自己的操作（按字节数）；对方 `protocol = 1` 时 `Hello` 里没有分支文档，也不发分支数据。
  - 逐条选择（`each_conflict_can_keep_its_own_side`）：两处冲突，默认来源线，其中一处选目标线，合并后各自是选的那边。
  - 合并：没有冲突时 T 得到 S 的修改，差异里的作者是 S 上改的人，合并经同步到了协作者那里（带"合并之前"的版本和合并记录）；同一属性两边都改，默认用 S 的值，`Target` 时用 T 的值，Lamport 偏向哪边结果都一样；同一时间的关键帧算冲突、不同时间的不算，值和表达式各算各的；两边移动（改名）同一个 Prim，Lamport 偏向哪边都是胜方的位置；删了、改过的四种组合（谁删、偏向谁）；T 删了整个文件夹、S 改了里面的 Prim，文件夹带着它回来；S 里新建的工程层加进 T 的层叠；继续改再合并只带来新的，旧冲突不再报，什么都没有新的时 `is_empty`；用主线更新分支（保留分支的值）再合回主线没有冲突；撤销合并后和合并前的差异为空、再下一次撤销是合并前的编辑，重做回到合并后的样子。
  - 协议：对方的 `Hello` 是 `protocol = 1` 时我们的 `Hello` 和数据里都没有分支文档，改过的分支算没同步，没改过的、合并进主线之后的不算，合并之后又改了又算；`protocol = 2` 时有，全部同步（`an_older_peer_is_never_offered_branches`）。会话的单元测试按协议 1、2 各一遍，没改过、改过、合并后、`forget_unconfirmed` 之后（和对方确认过的主线比）、`reset()` 之后（什么都不扣下）（`a_remote_too_old_for_branches_counts_only_edits_on_them_as_unsynced`）。`Connection`：连着旧 Hub 时新建分支马上让 `branches_withheld` 为真、`generation` 增加，没改过时状态仍是已同步，改了之后没同步，都不算推迟（不定闹钟），过了 `min_send_interval` 也没有分支文档发出去；新链路在对方的 `Hello` 之前 `branches_withheld` 为假，对方说 `protocol = 2` 后分支发出去、恢复已同步（`a_remote_too_old_for_branches_sets_branches_withheld_and_only_edits_stay_unsynced`）；关闭时 `Closing::unsynced()` 只列改过的分支，关闭成功（`closing_lists_only_edited_branches_a_remote_too_old_for_them_never_got`）。协作者建分支时本地还没有基点的，先是空文档，同步补齐。
  - 分支第一次传输带着整段历史：历史超过链路上限的工程层，主线照常同步，分支放不下（`a_branch_goes_out_with_its_whole_history_and_may_not_fit_where_main_does`）。
  - Hub（`services/bae-hub/tests/branches.rs`）：经运行中的 Hub，主线上的协作者收到分支；Hub 重启后新加入的人从 Hub 拿到分支和它的修改。
  - 版本按线：分支上的版本不在根 `checkpoints`；自动快照只在同一条线里清理；删除分支后它的文档不再同步。
- 应用（`crates/bae-shell/src/document.rs`）：两份 `Document` 共享一个文件夹：A 建分支并改名一个合成，B 留在主线、分支带着修改到了 B 那里，B 切过去看到并新建合成，A 收到；A 合并到主线（之后编辑主线），撤销标签是"合并“Client A”"，B 切回主线收到合并和合并记录；A 撤销，B 那里也撤掉，重做回来。保存打开：分支保存后不脏，切回主线不脏，重新打开主线没有分支的修改、切过去有，删掉正在编辑的分支回到主线、保存后文件夹没了。别的分支上的协作者只显示分支名。
- 验收界面测试（`acceptance/version_history.rs`）：文件 ▸ 分支 ▸ 新建分支... 的对话框、标题里的分支名，两线都改了合并的名字，合并... 的预览列出冲突（分支的值），Enter 合并后回到主线用分支的值，Cmd/Ctrl+Z 撤销。

**还没做**（5.7）：分支文件只存基点之后的操作；分支第一次发给 Hub、写进共享目录时只带基点之后的操作（要改协议：对方先从同一工程层的主线 fork 出分支，再收分支自己的操作；现在历史超过链路上限的工程层，它的分支一建就同步不了，见上面"分支第一次传输"）；分支在共享目录和 Hub 里不重复存基点之前的历史（现在每个分支多一份）；脚本（ExtendScript）的分支命令；跨工程引用；预览之后、确认之前 T 又变了时重新预览；Hub 的 wss（TLS）。

### 5.8 活动记录（`activity.rs`、`activity/rollback.rs`）

窗口 ▸ 活动记录（`bae-ui-collab` 的 `activity_log` 面板）按时间倒序列出项目的每一次修改：谁、什么时候、改了哪个 Prim 的什么。什么都不另外发：每个工程层的 Loro 历史里，每次提交都带着作者（`Stage::transact` 的提交信息）和时间（`set_record_timestamp`），本机的、同步来的、离线后合并进来的都一样。

**读**：`Activity::update(stage)` 只读上次以来新增的操作（每个工程层按版本向量取差），一个工程层的历史换了（换了项目或分支）就整个重读。`Activity::entries()` 按 `(时间, Lamport, ID)` 排序，倒序给出 `Entry`：作者、第一次和最后一次修改的时间、最后一次的标签、`What`（改了一个 Prim 的一个属性或几个属性、新建、删除、移动、其他）、包含的提交和它们的操作范围、第一次修改的 ID 和 Lamport。同一个人在两分钟内连续改同一个 Prim 的同一个属性（拖动）合成一条，中间有别人的修改就断开。失败事务的自动回滚（标签 `rollback: …`）和只给 BAE 自己用的记账（图层的 AE ID）不列。

**提交信息里的 `at`**：Loro 会把同一个 peer 连续的、提交信息相同的本地提交（1000 秒以内）合成一个 change，之后分不开。提交信息原来只有 `{"author", "label"}`，标签是命令的标题，所以一个人连续改不同的图层（同一个命令）会合成一条，"只撤回这一条"也就用不了。`Stage::commit_layers` 现在在提交信息里加 `at`：这一步改到的路径和属性的哈希（十六进制）。拖动的每一步改的是同一个属性，`at` 相同，仍然合成一个 change；别的步骤各是一个 change。读的一方只认 `author` 和 `label`，旧版本照读。1000 步交替改两个图层，快照大约多 0.7 KB。

**回到这一步之前**（`go_back(stage, author, label, &activity, &entry)`）：把整个项目放回这条之前的样子，用 5.4 的 `revert`（`RevertScope::Project`），所以是一个新的撤销单元，协作者像收到普通修改一样收到，作者能撤销。"这条之前"的版本由 `Activity::before` 算：每个工程层里，找出列在这条（含）之后的提交中 Lamport 最小的那个，取 Lamport 比它小的全部操作。Lamport 切出的集合在因果上是闭合的（一个操作依赖的操作 Lamport 都更小），可以直接当版本用；列在这条之后的修改一定不在里面。代价是：同时在别处做的修改（离线的、当时还没收到的），Lamport 可能比列在后面的修改大，也会一起撤回。没有列在这条之后提交的工程层保持现在的版本。

**只撤回这一条**（`undo_one(stage, author, label, &entry)`，`can_undo_one`）：只在这条修改所在的工程层里，把这一处写回去，也是一个新的撤销单元。"之前"是这条第一个提交的依赖（作者改的时候看到的样子），用 `layer_at` 取出那时的工程层。

- 改了属性（一个或几个）：这些属性设回那时的意见（`Op::SetAttr`，那时没有意见就清除）。之后同一处又被改过（`overwritten` 列出这些条目：同一个工程层、同一个 Prim、同一个属性），会被盖掉；界面先说明是谁、什么时候的修改，再让人确认。Prim 后来被删了：`SyncError::UndoTargetGone`，什么都不改。
- 新建：删除这一条新建的最上层 Prim。之后对它们（或它们里面的东西）的修改会随之去掉，`overwritten` 同样列出。
- 删除：被删的最上层 Prim 连同那时的整个子树恢复到原来的父节点下（父节点按 TreeID 找，放在它现在的路径下，序号用那时的）；同名的兄弟已经存在时，用 5.4 的规则加它自己旧节点的后缀。父节点后来也被删了：`SyncError::UndoParentGone`，什么都不改。被删的图层就这样找回来。
- 移动和其他（改名以外的结构修改、一次改了几个 Prim）：只能和之后的修改一起回退，`SyncError::CannotUndoOne`。

和 5.4 的回滚一样，都在 `restoring` 和 `allow_locked` 里做：锁定的图层也恢复，恢复出来的图层保留原来的 AE ID。

**自己也是一条**：两种操作的提交标签分别以 `GO_BACK_LABEL`（`go back to before `）和 `UNDO_ONE_LABEL`（`undo one edit `）开头，后面是执行者看到的那条的说明（带引号）。活动记录把它们说成"回到了 … 之前"、"撤回了 …"，不和前后的拖动合成一条（`is_going_back`）；编辑菜单的撤销项说成"回到“…”之前"、"还原“…”"。

**应用**：面板发 `activity.go_back` / `activity.undo_one`（`{sublayer, peer, counter, what}`：这条第一次修改的操作 ID，peer 是十进制字符串），外壳调用 `Document::take_back`：重新读一遍活动记录，按 ID 找到这条，再执行。只读成员的按钮是灰的，`ensure_writable` 也会拒绝。

**验证**：`activity/tests.rs`：回到 Bob 的修改之前，他的和之后 Alice 的都撤回、更早的留下，是一个撤销单元，作为单独一条列出，撤销后都回来；回到第一条之前项目清空；只撤回一条属性修改，盖掉的后来修改被列出，别人的修改不动；被删的图层带着里面的效果找回来，同名的新图层保留、恢复的那个加后缀；撤回新建会删掉它，并列出之后对它的修改。`bae-ui-collab` 的 `activity/tests.rs`：问句里的条数和其中别人的名字，执行后那一条的说法。应用（`crates/bae-shell/src/document.rs`，两份 `Document` 共享一个文件夹）：`going_back_from_the_activity_reaches_everyone`：Alice 回到 Bob 改名之前，Bob 那边一致，Bob 同时在改的另一个合成两边都保留，撤销后两边都回来，撤销项的文字；`one_edit_taken_back_alone_reaches_everyone`：Bob 只撤回 Alice 对一个合成的改名，另一个合成不动，撤销后两边都回来；Alice 撤回 Bob 删除合成，两边都找回来。

**还没做**：按 Prim 或属性筛选；回到某条之前时只回退一个工程层或一个图层；移动的单独撤回。

## 6. 在线状态与建议性锁（PR D）

### 6.1 内容

`PresenceState`（JSON，新版本加的字段原样保留在 `extra` 里转发）：

| 字段 | 说明 |
|---|---|
| `user` | `AuthorId` |
| `name`、`color` | 显示名、颜色（sRGB 三个字节） |
| `selection` | 选中的 Prim 路径 |
| `playhead` | `{comp, time}`：哪个合成、播放头时间（flicks） |
| `workspace` | 正在用的工作区，例如 `motion`、`storyboard`、`edit`、`review` |
| `editing` | **建议性锁**：声明"我在改这些 Prim"：当前合成，加上 `editing_props` 里属性所在的 Prim（图层、形状组、效果）。只提示，不阻止任何人修改。 |
| `editing_props` | `[{path, attr}]`：**现在**正在改的属性，见下面的规则。空时不写。 |
| `open` | 查看器和时间轴里打开的合成 |
| `property` | `{path, attr}`：正在改（或最后改过）的属性 |
| `panel` | 前面的面板（应用的面板种类，例如 `effect_controls`） |
| `pointer` | 鼠标指针在哪里（`PointerPos`，每一项都可以没有）：在查看器里的某个合成上是 `comp` 和 `at`（合成像素，从左上角算，和各人的缩放、平移无关）；在时间轴里是 `comp`、`layer`、`time`（指着属性那一行时加 `prim`、`attr`），在属性面板或效果控件里某个属性那一行是 `prim` 和 `attr`，在某个面板的控件上是 `panel` 和 `control`（控件的无障碍名字，以后用），`doing` 是一句“在做什么”。只在移动时发：经 Hub 最多每 40 ms 一次，写共享文件夹最多每 300 ms 一次（每次都重写在线状态文件），出现、离开、换到别的合成时马上发；收到的一方在两次之间平滑过渡，消失后淡出。首选项“共享我的鼠标位置”关掉时不写。旧版本把它留在 `extra` 里原样转发，不显示；新版本加的子字段这一版不认识就忽略。 |
| `agents` | `[{name, color, pointer}]`：在这个人的 BAE 里工作的 Agent（MCP）和它们的指针（`AgentPresence`，`pointer` 同上，`doing` 是它在做的事）。空时不写；旧版本留在 `extra` 里。 |

### 6.2 规则

共享目录里，在线状态、指针和工程日志分开处理。指针只保留最新位置，慢写不能覆盖更新的在线状态。桌面应用把拖动中的数值和图层位置放在在线状态的可选 `preview` 字段里，最多 64 个目标。同一分支的协作者在两次采样之间插值显示。松手后按原来的命令提交一次，撤消和导出只看工程数据。旧版忽略这个字段，仍然能收到最终值。

- `SyncSession::set_presence(state)`：变化时下一次 `pump` 发出，之后每 `presence_heartbeat`（默认 5 秒）发一次心跳。`clear_presence()`：发"离开"。
- 每条 `Presence` 带递增的 `seq`，接收方只保留每个客户端最新的一条，旧的、重放的、JSON 解析不了的都忽略。`seq` 从会话开始时的毫秒时间算起，所以重启后的客户端不会被旧记录压住。
- **在线判断只用接收方自己的时钟**：超过发送方声明的 `ttl_ms`（默认 20 秒）没有收到新的 `seq` 就视为离线。不同机器的时钟不用对齐。
- **重连**：`SyncSession::reset()` 也重置在线状态：清空别人的（由新链路重新报告），下一次 `pump` 立即重新发布自己的（新链路没见过）；序号至少跳过一个：Hub 在旧连接断开时替我们发的"离开"用的是"最后一个 + 1"，不跳过的话重连后的第一条会被当作旧消息丢掉，别人要等下一次心跳（默认 5 秒）才重新看到我们。
- **`editing_props`（正在改的属性）**：应用在这些时候把属性写进去：
  - 在时间轴、效果控件、属性面板里拖一个值，或在数值框里输入；拖动时连同一起改的其他选中图层的同一属性；
  - 在查看器里拖图层（移动、缩放、旋转、锚点），改到的每个图层的每个属性；
  - 任何命令刚改过的最后一个属性（键盘微移、对话框）。

  每个属性记下最后一次动手的时间，超过 4 秒（`EDITING_NOW`）就不再写，所以对方停手几秒后标记消失。在线状态每次变化都发出，最慢每秒检查一次（`Shell::about_to_wait`）。一次修改很多属性的命令（新建图层、导入）不会把所有属性都列出来，只算最后一个。
- **界面**：别人 `editing_props` 里的属性，在时间轴（属性行和它的图层行）、效果控件、属性面板的名字后面画一个对方颜色的小方块；悬停和读屏都是“小林正在编辑”。和来源层的小圆点并排。本机开始改别人正在改的属性时，状态栏提示一次“小林正在编辑 形状图层 1 ▸ 位置”。修改不会被拦，照常生效，两边同时改的结果由 6.4 的冲突提示说明；同一个人同一个属性，在对方停手之前不重复提示。
- **兼容**：`editing_props` 是新字段。旧客户端（v0.1.0 起都有 `extra`）把它留在 `extra` 里，原样转发，不出错（`editing_properties_read_back_and_older_clients_pass_them_on`）。`editing` 仍然只是 Prim 路径的列表，旧客户端照常解析，只是里面多了图层。
- **放不下**：属性列得太多，在线状态超过一条消息的上限时，和选中太大一样按上面的规则处理：不发，工具栏提示“其他人看不到你的选择”。停手之后列表变短，在线状态又能发出去。
- `SyncSession::presence()` 列出其他在线的人（不含自己）；`editing_by_others(path)` 列出声明正在改 `path`、它的祖先或后代的人（界面据此提示"Alice 正在改这个合成"）；`PumpOutcome::presence_changed` 表示有人上线、离线或状态变了。
- **Hub**：`Relay` 把每条被接受的在线状态（包括只刷新存活的心跳）转发给其他所有连接；新连接一上来就收到当前所有人的状态；连接断开（`disconnect` 或传输出错）时替那个客户端向其他人发"离开"。
- **共享目录**：每个客户端用临时文件 + 改名重写自己的 `presence/<client-id>.presence`（一条第 4.2 节格式的记录，内容是编码后的 `Presence` 消息），离开时写一条"离开"记录。读者随轮询读取变了的文件。文件修改时间早于两倍 TTL 的不予理会（崩溃的客户端留下的）；超过一天没动的文件任何人都可以删除，这个"一天"按文件服务器的时钟算（和 4.7 一样写一个探测文件，读数复用一分钟）：本机时钟快了一天以上的客户端不会删掉正在运行的客户端的心跳文件，4.7 把它当作对方还在的证据。判断"早于两倍 TTL"要用文件修改时间对比本地时钟，所以 SMB 服务器和客户端的时钟差不要超过两倍 TTL（默认 40 秒）。
- **在线状态文件里列出自己的日志**（#1222）：
  - 有自己的日志时，在线状态文件在第一条记录后面再写一条：一个不带版本的 `Hello`，列出自己有日志的文档。读者打开这些文档的 `updates/<文档>/<client-id>.log` 时按路径直接打开，不等 `updates/` 的列表里出现。
  - 新建一个自己的日志（文档第一次写）以后，马上用上一次的在线状态重写一次这个文件，不等下一次心跳。
  - 原因：macOS 的 SMB 客户端按缓存列目录，直到目录的属性缓存过期才重新问服务器。过期时间是目录距上次修改时间的十分之一，最短 2 秒，最长 30 秒（和 NFS 的算法一样，Apple 公开的 smbfs 源码 `SMB_CACHE_TIME`）。对方第一次写某个工程层时新建的日志，要过这么久才出现在列表里；实测约 10 秒。往已经列出来的日志里追加，`stat` 两秒内就看得到。
  - 不能每次轮询都按路径去试：文件还没有时查一次，smbfs 会把“没有”也缓存起来，同样到目录属性过期才清。所以只在对方说有了以后才按路径打开：在这之前没查过这个名字，查询会直接问服务器。`presence/` 每次心跳都有改名，它的列表一直是新的。
  - 新旧共存：旧版本只读第一条记录，照旧。旧版本写的在线状态文件没有第二条，读者照旧等列表。
  - 验证：`dir.rs` 的 `a_new_log_is_read_from_the_path_its_owners_presence_names`（测试钩子让列表暂时不列出那个日志，模拟 SMB 的缓存）。

### 6.3 验证（`crates/bae-sync/tests/presence.rs`）

- `editing_props` 能读回；旧版本的 `PresenceState`（v0.1.0 的字段）解析带 `editing_props` 的在线状态不出错，并原样转发（`editing_properties_read_back_and_older_clients_pass_them_on`）。两个共享同一目录的文档：一方正在拖的图层和属性出现在另一方的协作者里，停手后消失（`apps/bae` 的 `others_see_what_someone_is_changing_until_they_stop`）。
- 经 Hub：选中、播放头、工作区、建议性锁都能传到其他人；自己看不到自己；状态不变时不重复报告变化；新加入的人立即看到所有人；心跳维持在线远超 TTL，停止心跳后按 TTL 离线；主动离开立即生效；连接断开时其他人立即收到离开。
- 重放的旧心跳不能改写或复活别人；坏 JSON 被忽略。
- 连接断开（Hub 替它发了"离开"）后重连并 `reset()`：下一轮 `pump` 别人就重新看到它，它也看到别人（`a_reconnected_client_is_seen_again_at_once`）。
- 经共享目录：心跳文件、TTL 离线、主动离开、一小时前的残留文件被忽略（把修改时间改成现在后又能看到，证明是按时间过滤的）。

### 6.4 冲突提示与离线合并汇总（`ConflictTracker`，`conflicts.rs`）

只观察、只报告：不改工程数据，不进任何撤销栈。在持有 Stage 的线程上调用，在线提示的代价有上限（见下）；离线合并汇总例外，要导出、导入旧版本的快照，大工程不要在界面线程上算（见"离线：合并汇总"的代价一条）。

**元素**：CRDT 各自按"后写者胜"合并的最小单位：属性的静态值、表达式、某个时间上的一个关键帧（工程层存储里各是一个 map 键，见 bae-model `Sublayer` 的存储布局）。两个人改同一属性的不同关键帧，或者一个改值、一个改表达式，不会互相覆盖，不报告。

**在线：并发修改提示**（`ConcurrentEdit`）

- 工程打开时创建 `ConflictTracker::new(&stage, config)`（记下每个工程层本地历史的末尾），Stage 被替换时重建。
- 应用把每个本地事件（`local` / `undo` / `redo`）按顺序交给 `observe(stage, event)`；每次 `SyncSession::pump` 之后调用 `check(stage)`（远端事件也可以交给 `observe`，效果相同）。
  - 本地事件不必在下一次导入之前交给 `observe`（比如每帧结束时统一交）：`observe` 时的时钟当作修改的时间，所以要在同一帧里交；修改之后、`observe` 之前导入的别人的操作照样会和它比较。
- 本地事件：只读这次提交自己的 Loro 操作，按 `(工程层, TreeID, 属性, 元素)` 记下我们设的值、本地时钟时间、我们的操作 ID 和这个操作当时知道什么（它所在 Loro change 的依赖换成的版本向量，不是 `observe` 时的版本：Loro 不会把导入之后的提交并进导入之前的 change）。
  - 自动回滚失败事务的提交（标签 `rollback: …`）不算我们的修改。靠标签前缀识别，存储布局的名字（`prims`、`attrs`、`value`、`expr`、`keys`）也是从 bae-model 的文档抄到 `ops.rs` 里的：bae-model 改了不会编译失败，只会漏报。已在 02 任务书请求公开布局常量（或解析辅助函数）和明确的回滚标记，另外请求导入结果带上"有挂起的操作"。
  - 我们删除的 Prim（或它的祖先）上记着的修改随即忘掉：别人同时也删了它不算冲突。
  - 最多记 `max_recent` 个（默认 1024，严格上限，超过时丢掉最旧的四分之一），超过窗口 `window`（默认 10 秒）的丢掉。
  - 一次超过 `max_ops_per_edit`（默认 2048）个操作的提交（粘贴、导入）不逐个记：它们主要是新建的 Prim，别人不可能改过。
- `check`：
  - 对有记录的工程层：文档的 frontiers 和上次检查时相同、其间也没有记下新的修改，就结束（比较几个 ID，与记着的修改数、历史里的 peer 数都无关）。
  - 否则遍历这一层记着的修改，比较"它已经和哪个版本比过"与当前版本向量里别人的部分。每次检查之后所有修改共用同一个已比较的版本，所以比较次数是"不同版本的个数"（通常 1，加上新记下的），不是"修改数 × peer 数"（工程每打开一次 Loro 换一个 peer，peer 数会随工程寿命增长）。没有新到的别人的操作就结束。
  - 有的话，用 Loro 的 `get_changed_containers_in`（不解码）找出新操作写了哪些"记着的 map"，把范围对半拆，只解码这些操作附近的（每段最多 32 个）。同一作者、同一标签的连续提交会被 Loro 合成一个 change，所以按整个 change 过滤不够。
  - 整个工程不扫描：`tests/conflicts.rs` 里，1000 个图层各改一次的导入，只检查了 1 个元素、解码了不到 64 个操作；没有自己修改的客户端什么都不解码。
- 判断（只看导入时距我们修改不超过窗口的；导入里有别人对这个元素的新操作才判断；失败事务的回滚提交写的值也和别的写入一样参与"后写者胜"）：
  - **被覆盖**（`Overridden`）：现在持有这个键的操作（Loro `get_last_editor`）不是我们的，收敛值和我们设的不同。`winner` 是胜出操作提交信息里的作者（取不到为 `None`，界面显示"未知"）。`concurrent = true`：对方修改时还没有我们的操作（真正的同时修改，按 Loro 的顺序决定）；`false`：对方看到我们的值之后又改了。报告后这条记录不再保留。
  - **我们胜出**（`Kept`）：我们的操作仍然持有这个键，但这次带来了别人对同一元素的修改（值不同；别人失败事务的回滚不算）。对方那边收到的是 `Overridden`，这边是较轻的提示（"Alice 也改了这个"）：`theirs` 是输掉的值，`others` 是他们，`winner` 是我们。看到了我们的操作再改的一般会胜出，所以输掉的通常是同时修改（`concurrent` 按实际的因果关系算）。这种导入不改变任何可见状态，Stage 不发事件，所以要在每次 pump 之后调用 `check`。
  - 别人失败事务的回滚把值写回去并胜过我们：照样是 `Overridden`，`winner` 是那次提交的作者。
  - **Prim 被删**（`PrimRemoved`）：我们改过的 Prim 被别人删了（或随祖先一起），`winner` 是删除者；Prim 上每个记着的元素各一条。我们自己也删了它的不报告。
  - 对方设成和我们相同的值：不报告。
  - **不重复刷屏**：同一元素、同一结果的提示，距上一次（报告了的或压下的）不到 `repeat_quiet`（默认 1 秒）就压下不报（计入 `stats().held_back`）。两个人同时拖同一个滑块时每人只收到一条，而不是每帧一条；停下超过 `repeat_quiet` 之后的新冲突照常报告。设为 0 则每条都报。
- 字段：`sublayer`、`node`（TreeID）、`path`（本客户端镜像里的当前路径，只用于显示；被删的 Prim 用我们修改时的路径）、`attr`、`element`、`outcome`、`ours`（`None`：我们删掉了它，比如删了关键帧）、`result`（收敛值）、`theirs`、`winner`、`others`、`concurrent`、`edited_at`（我们修改的时间）、`at`（导入的时间）。
- 不在线提示的：结构性修改（新建、删除、移动、改名、类型、引用）的冲突。离线汇总里报告新建和删除。

**离线：合并汇总**（`MergeSummary`）

- 连接断开时（传输出错、Hub 不可达、共享目录不可达，或者用户主动离线）调用 `connection_lost(stage)`：记下当前的 `ProjectVersion`。再次调用保留第一次的（汇总照样从第一次断开算），但 `catch_up_timeout` 的计时从这一次重新开始（见下面"补齐一直完不成"）。
- 重连：`SyncSession::reset()`，然后照常 `pump`。`is_caught_up(docs)`（2.4）第一次为真时调用 `caught_up(stage)`，得到 `CaughtUp { notices, summary }`：`caught_up` 先对补齐进来的内容做一次 `check`（断开之前的修改和同时到来的远端操作比较，`notices` 是这次的在线提示），再算汇总。以前要求应用先 `check` 再 `caught_up`，顺序反了的话汇总会把补齐进来的远端操作直接标成"已比较"，断开之前没送出去的修改就漏报冲突（`the_catch_up_checks_what_arrived_before_summarizing`）；现在顺序由 `caught_up` 自己保证，之前已经 `check` 过也没关系（不会重复报告）。出错时离线标记保留，这次检查的提示不丢，下一次 `check`（或 `caught_up`）返回；应用不要每帧重试。
  - Hub：它的 `Hello` 列出它拥有的全部内容。
  - 共享目录：传输层收到会话的 `Hello` 时立刻重新读一遍目录，读到的记录排在它回的 `Hello` 前面（4.5），所以补齐要几次 pump 都没关系（每次最多 `max_messages_per_pump` 条），`is_caught_up` 在目录那一刻的内容全部导入之后才为真。之后才写进目录的修改按在线提示处理。
  - 补齐那次 pump 之后不必先 `check`（`caught_up` 自己做）；平常每次 pump 之后照样 `check`。
  - 用 `Connection`（第 7 节）时，重连和 `reset` 由它做：`status()` 离开 `Online`（`status_changed`）时调用 `connection_lost`；之后 `is_online()` 为真、并且 `session().is_caught_up(docs)` 第一次为真时调用 `caught_up`。要先看 `is_online()`：链路断开之后、下一次 `reset` 之前，会话还留着旧链路上对方确认过的版本（`forget_unconfirmed`，2.4），`is_caught_up` 按它回答，离线时也可能为真；`Connection` 接上新链路时 `reset`，对方在新链路上说了 `Hello` 才算 `Online`。只读打开的共享目录能写之后重连（7.5），也是这样一次断开和补齐。
- 等待重连期间，断开之后做的修改不出在线提示（都在汇总里，补齐过程中做的也算）。
- **补齐一直完不成**：`is_caught_up` 要求本地版本包含对方列出的全部版本。对方列出的记录有一条这里导入失败，Loro 因为缺依赖把操作挂起，或者对方有个文档一条消息发不下（2.4 第 3 步），它就一直为假（`SyncSession::behind` 列出这些文档），`caught_up` 不会被调用，离线标记一直在，之后的修改全都不出在线提示。两种兜底：
  - `cancel_offline()`：放弃这次汇总，去掉离线标记，之后的修改照常出在线提示；标记期间做的修改不再和那段时间到来的远端操作比较（它们本来留给汇总）。返回是否有等待中的重连。应用可以在 `Connection` 已经在线一段时间（比如一分钟）还没补齐时调用。
  - `ConflictConfig::catch_up_timeout`（默认 `None`，不超时）：从补齐开始算，也就是最近一次 `connection_lost` 之后，第一次发现别人超出那一刻版本的操作到来的那次检查（这些操作只能从新的链路来）；之后超过这个时间还没有 `caught_up`，标记就像 `cancel_offline` 一样去掉，这次重连没有汇总。不从断开时算：离线几个小时之后重连照样有汇总，离线时每帧 `check` 也不会开始计时。补齐到一半链路又断了（Wi-Fi 时断时续）：应用再次调用 `connection_lost`，计时作废，已经补进来的操作不算，下一条链路补齐时重新开始，所以之后再离线多久重连都照样有汇总。离线时加进层栈的工程层（带着别人历史的层文件）不算别人的操作到来：标记之后才出现的工程层从第一次看到它的检查算起。别人的操作一条都没到（全部导入失败）时不开始计时，要靠 `cancel_offline`（`the_catch_up_timeout_starts_when_the_catch_up_begins`、`an_interrupted_catch_up_restarts_the_timeout`、`a_layer_added_offline_does_not_start_the_catch_up_timeout`、`cancel_offline_resumes_online_notices`）。
- 断开之前做的照常提示。应用发现断开往往晚于连接真正断掉（发送失败要到之后的接收才报出来；共享目录还有 `min_send_interval` 攒着没写的），这期间的修改可能根本没送出去，它们在 `since` 里，不是离线修改。所以等待重连期间，断开之前的修改按 `connection_lost` 那一刻的"年龄"算是否在窗口内，补齐时导入的别人的操作照样和它们比较；但只比较不知道它们的操作（同时修改，或者因为没送到而不知道）：别人看到之后才改的，什么时候改的这里无从知道，不提示（会出现在 `merged` 里）。`caught_up` 之后按平常的时钟算，已经汇总或比较过的远端操作不会再提示一次。
- 也可以直接调用 `merge_summary(stage, since)`。只读版本向量和历史，与传输方式无关：
  - "我们的"：本 Stage 自己的 Loro peer 在 `since` 之后的操作（本地编辑、撤销、重做，这个客户端上的任何作者，所以 Agent 的修改也算）；其余都是别人的。工程重新打开后 peer 会变，所以 `since` 必须来自同一个 Stage。
  - `kept`：我们改过的元素（断开前就存在的 Prim 上），值保持不变；`others` 是同期也改过它（值不同）的人。
  - `overridden`：被别人的值覆盖（`winner`），或者 Prim 被别人删掉（`prim_removed`，`path` 是它在我们版本里的路径）。
  - `prims`：我们新建（只列最上层）或删除的 Prim 的结果：`Added`；`AddedButRemoved`（父节点被别人删了）；`Removed`；`RemovedButChanged`（别人同期改过它或它下面的东西，那些修改随之看不到了）；`RemovalUndone`（别人同时把它移到另一个父节点下，移动按 Loro 的顺序胜出，它回来了；原父节点下的重排不会，见第 1 节）。`by` 是相关的其他作者。我们新建的 Prim 上的属性修改不另外列。
  - `merged`：别人改了什么，按 Prim：`history::diff`（5.3）从"合并前我们拥有的版本"（`since` 加上我们在别人的操作到来之前做的操作）到"它加上别人所有的操作"，所以只有别人的修改，包括他们胜过我们的地方。补齐分几次到来、中间我们又改了东西时也一样：那之后我们的操作依赖已经到来的别人的操作，放进"合并前"的版本就会把那批别人的修改一起带进去（在 `merged` 里就看不到了），所以从第一个依赖别人新操作的 change 起（沿我们的操作单调，二分查找）不算进"合并前"；它们仍按离线修改列在 `kept` / `overridden` 里。（别人若在我们补齐的过程中看到并依赖了这些操作，它们会随别人的操作出现在 `merged` 里。）
  - `conflicts()`：没有按我们的意思保留下来的个数（`overridden` 加上冲突类的 `prims`）。
  - **代价**：对每个从 `since` 起有变化的工程层，最多 3 个旧版本的只读快照（被删 Prim 的路径用到时才建：每个都是一次 `ExportMode::SnapshotAt` 导出加导入、建一次镜像），再加 `history::diff` 算 `merged` 用的 2 个。每次重连调用一次，不要每帧调用。应用里 Stage 在界面线程上，大工程重连时会明显卡顿，所以不要在界面线程上算：`caught_up_detached(stage)` 在调用线程上只做检查（返回 `notices`）、去掉离线标记，再用 `Stage::snapshot_reader` 钉住当时的工程（只复制句柄，不导出），返回 `DetachedMerge`；把它交给后台线程调用 `summarize()`，在那里复制工程、算汇总，结果和在原 Stage 上算的一样（`the_summary_can_be_computed_on_another_thread`）。副本的镜像是从头建的：并发新建同名 Prim 的少数情况下，路径可能和本客户端界面上显示的不同（5.3），Prim、节点和变化都一样。`summarize` 出错时离线标记不会回来。
- **已删除的 Prim 上的操作**：Loro 给不出已删除节点里的容器的路径（`get_path_to_container` 返回 `None`），所以这里按容器 ID 的结构解析：可合并 map 的 ID 里有父 map 和键（`ContainerID::parse_mergeable`），一层层往上到树节点的元数据 map（`TreeID::associated_meta_container`）。`history::diff` 的作者统计（5.3）保持原来的做法，输出不变；因此两个版本之间改过、现在已经删掉的 Prim，差异里只有树操作的作者（要不要也改成按结构解析，待定）。

**验证**（`crates/bae-sync/tests/conflicts.rs`，全部用显式时间，不依赖机器快慢；谁胜出由 Loro 的顺序决定，测试让一方先多做几次无关修改，Lamport 更大，结果确定）：

- 经 Hub，两人在窗口内改同一个不透明度：输的一方收到 `Overridden`（我们的值、收敛值、胜出者、同时修改），赢的一方收到 `Kept`（输掉的值和人）；对方看到我们的值之后再改，`concurrent` 为假；两人设成相同的值，两边都不报告。
- 本地事件在导入之后才交给 `observe`（中间还检查过一次）：照样报告。
- 别人失败事务的回滚写回旧值并胜出：报告 `Overridden`，胜出者是那次提交的作者；回滚输了不报告；我们自己失败的事务不记。我们和别人都删了同一个 Prim：在线和离线汇总都不算冲突。
- 两人同时拖同一个滑块 60 帧：每人一条提示（其余 59 条压下），停顿之后的新冲突再报告。
- 上限：超过 `max_ops_per_edit` 的提交不记（`bulk_edits`）；`max_recent` 是严格上限（同一时刻的修改也不超过），留下的是最新的。
- 代价：记着 1000 个修改、历史里有 40 多个 peer 时，什么都没变的检查 200 次都停在 frontiers 比较（`quick_checks`），一次版本向量比较都没有；别人改了无关的东西时每次检查只比较 2 次版本向量，不解码。
- 超过窗口不报告；窗口可配置。同一属性不同时间的关键帧不报告，同一时间的报告；值和表达式互不影响，两个表达式报告。撤销、重做算我们的修改（报告撤销设回的值）。只有对方改、或者对方改的是我们没碰的属性：不报告，不解码任何操作。我们改着的 Prim 被删：每个元素一条 `PrimRemoved`。
- 1000 个图层的大导入只检查我们改过的那个元素。
- 补齐之后的检查由 `caught_up` 自己做：应用在补齐那次 pump 之后直接 `caught_up`、一次 `check` 都没做时，断开前没送出去、被 B 同时覆盖的修改照样在 `notices` 里，之后的 `check` 不再报告。`caught_up_detached` 的检查结果相同，后台线程算出的汇总和在原 Stage 上算的相同（之后工程又改了也不影响）。
- 补齐一直完不成：`cancel_offline` 之后冲突照常提示，之前（离线标记还在、等了十分钟）不提示；`catch_up_timeout` 30 秒：断开五小时、别人的操作没到时标记一直在（离线期间 2 秒、1 分钟、五小时各检查一次），重连后别人的操作到来，29 秒时还在，30 秒时去掉，之后冲突照常提示。补齐到一半又断开：再离线一小时（期间一直检查）标记都在，再重连时汇总包括两段离线的修改（被 B 覆盖的、保留的）；之后的补齐照样 30 秒超时。离线时插入一个带 B 的历史的工程层：一小时内的检查都不开始计时，重连后 B 的操作到来才开始。
- 离线（Hub）：A 断开后改、B 在线改，A 重连补齐后：保留的（含 B 同期改过但 A 胜出的）、被覆盖的（B 胜出、Prim 被 B 删掉）、A 新建的、建在被 B 删掉的文件夹里的、A 删掉而 B 改过的、B 的移动让 A 的删除失效的；`merged` 只有 B 的修改；A 不出在线提示，B 收到在线提示；两边都没有新东西时汇总为空。
- 断开前最后一个修改没送出去，A 一分钟后重连：补齐时报告它被 B 覆盖；送出去了、B 看到之后才改的不报告。
- 补齐分两次到来、中间 A 又改了东西：`merged` 里 B 的两次修改都在，A 的两个修改都在 `kept`。
- Hub 重连时一次只收一条消息：收到 Hub 的 `Hello` 之后、更新到来之前 `is_caught_up` 为假。
- 离线（共享目录，`DirTransport`）：同样的保留、覆盖和 `merged`；`poll_interval` 一小时（自己永远不会再轮询）时，重连的那次 pump 就读到了目录的内容；B 写了 11 条记录、A 每次 pump 只收 4 条时，补齐要几次 pump，`is_caught_up` 一直等到最后一条之后才为真，汇总把 A 的值列为被覆盖。

## 7. 连接管理（`Connection`）

应用和 Agent 用 `Connection` 分享或加入一个工程，不用自己管线程、重连和关闭。代码：`crates/bae-sync/src/connection.rs`。

### 7.1 用法

```rust
let mut config = ConnectionConfig::new(client_id, Arc::new(move || 请求重绘()));
config.presence = Some(我的在线状态);
let mut conn = Connection::start(
    Target::Hub { url: "ws://nas.local:7341/projects/film".into(), token: Some(令牌) },
    // 或 Target::Folder(工程目录)
    config,
);
// 每帧（以及 wake 被调用之后），在持有 Stage 的线程上：
let out = conn.pump(&mut ProjectDocs::new(&mut stage, &mut history));
// out.unknown_docs：协作者新建的工程层（2.5），由应用插进层叠
// out.status_changed、conn.status()：状态栏；conn.access()：只读时禁用编辑
// 退出或停止分享：
let mut closing = conn.close(&mut docs); // 立即返回
closing.unsynced(); // 没能发出去的修改
closing.wait(超时); // 退出时等关闭完成
```

- `Target::Folder(工程目录)`：`DirTransport` 放在 `ThreadedTransport` 里；会话用 4.5 的推荐设置（`hello_interval = None`、`min_send_interval = 300 ms`）。
- `Target::Hub { url, token }`（feature `hub`）：`HubTransport` 放在 `ThreadedTransport` 里；会话用默认设置（每 5 秒 `Hello`；Hub 60 秒一个字节都收不到会断开）。
- `ConnectionConfig`：`client`；初始 `presence`；`wake`（只在后台线程调用，从不在 `Connection` 的方法里直接调用；接到"请求重绘"上，不能阻塞）；可选的 `session`（不给就用 `Target::session_config`；`client` 换成上面的；`send_data` 在对方只给 `Read` 时关掉，这里设成 `false` 的话一直不发，用于只看不改的客户端）；`backoff`；`folder`（`DirConfig`）；`io_tick`（后台 I/O 线程查看新消息的间隔，默认 Hub 2 ms、共享目录 10 ms）；`io_stall`（链路 I/O 卡住多久算没同步，默认 5 秒，7.4）；`unresponsive_after`（连接多久还没连上就报 `Unresponsive`，默认 10 秒；Hub 至少 2 × `hub_timeout` 加 1 秒，7.4）；`hub_timeout`（连接、握手每一步的超时，默认 10 秒）；`hub_limits`（`HubLimits::default()`：两个方向单条消息 256 MiB；会话自己的流量控制是 `SessionConfig::max_backlog`，按整个链路的积压算：I/O 线程的队列加上 WebSocket 写缓冲，2.6）；`hub_idle_timeout`（Hub 静默多久算断开，默认 20 秒，`None` 不检查，7.4）。
- `Target` 的 `Debug` 不打印令牌，URL 里的 `?token=` 也换成 `…`。

### 7.2 线程

持有 Stage 的线程只调用 `pump`，从不等 I/O：

- 打开共享目录（要扫描 NAS 上的所有日志）、Hub 的 TCP 连接和 WebSocket 握手放在连接线程里，做完后通过通道交给 `pump`，并调用 `wake`。
- 链路断开后，旧传输在后台线程丢弃（丢弃 `ThreadedTransport` 要等它的 I/O 线程，可能正卡在 NAS 的读写里）。连接中 `close` 或丢弃 `Connection` 时，连接线程已经做好、还没被 `pump` 接手的链路也在后台线程丢弃。
- 本进程里正在放开的共享目录链路（丢弃、关闭、没人接手的）按"目录 + `ClientId`"登记；连接同一目录、同一 `ClientId` 时，连接线程先等它们放开文件锁（7.4）。
- `close` 剩下要发的（按流量控制发，7.7）和 `Transport::close` 在后台线程（Hub 要等对方确认关闭）。
- `wake` 的调用时机：收到消息；连接尝试结束；关闭结束；链路的 notes 变了（`ThreadedTransport` 的 I/O 线程发现 notes 变了，只是 `notes_seq` 变了不算，2.6：日志开始重写、重写完、写不进去）；状态显示为卡住的链路 I/O 不再卡住（`ThreadedTransport::stuck`，2.6；以前 Hub 链路要等下一次心跳，最多 5 秒，共享目录链路只要状态是未同步就每 300 ms 唤醒一次，`the_end_of_a_stall_wakes_the_app`；一直卡着时不为卡住反复唤醒：卡住到 `io_stall` 的那个时刻已经过了，不再为它定闹钟，同一个测试数了唤醒的次数）；需要 `pump` 的时候到了：重试时间到、被 `min_send_interval` 推迟的修改（只是会话推迟发出的，包括流量控制推迟的：链路积压超过 `max_backlog` 时（卡住时排着大消息也是）会话不发新的修改，`min_send_interval` 不为 0 时（共享目录链路）每 `min_send_interval` 唤醒一次，积压降到 `max_backlog` 以下就接着发；为 0 时（Hub 链路）没有这个定时，等 I/O 线程唤醒（积压降到 0 时才唤醒，2.6）、收到消息，或者下一次 `Hello` 和心跳（最多 5 秒）。链路不写的文档的修改，`pump` 也写不进去，不为它们每 300 ms 唤醒一次；以前链路一直不写某个文档时，应用每 300 ms 被唤醒一次，`a_document_that_cannot_be_written_does_not_keep_waking_the_app`）、`Hello` 和在线状态心跳、链路 I/O 卡住快到 `io_stall`（从消息开始等的时刻算，7.4）、连接到了 `unresponsive_after` 还没连上、只读共享目录该再探测能不能写了（7.5）。应用空闲时也要按时 `pump`，否则 Hub 60 秒后断开。定时由每个 `Connection` 的一个闹钟线程负责，它只记最早的一个时间：每次唤醒都会引起一次 `pump`，每次 `pump` 再定下一个。一次 `pump` 收满 `max_messages_per_pump` 条时（可能还有没收的）也由闹钟线程立即调用，不在 `pump` 里直接调用（Agent 的 `wake` 可能要拿 `pump` 的线程正持有的锁）。
- 连接一个只接受 TCP、永远不握手的地址时，每次 `pump` 不到 0.1 ms（debug 构建）。

### 7.3 状态

`status()` 返回 `ConnectionStatus`：

| 字段 | 说明 |
|---|---|
| `state` | `Connecting`：正在连接，或者已经连上、对方还没发 `Hello`。`Unresponsive { since }`：从 `since` 起一直在连接，超过了 `unresponsive_after`（7.4），界面显示"NAS 无响应"。`Online { since }`。`Offline { retry_in, error }`。`Failed { failure, reason }`：要用户处理（7.4） |
| `access` | `Read` / `Write` / `Unknown`（7.5）。离线时保留上一次的 |
| `unsynced` | 有本地修改还不能确定对方有了（`SyncSession::unsynced` 非空）：离线、只读、被 `min_send_interval` 推迟、重连后对方还没发 `Hello`、交给了后来断开的链路而对方没确认（7.4），或者等在 I/O 卡住超过 `io_stall` 的链路里；或者文档的修改一条消息放不下（2.4 第 3 步，`session().too_large(docs)` 列出这些文档）；或者链路不写、或者还没写的文档（`link_notes().not_written`，4.3）上有对方没显示有的本地修改；或者对方版本太旧、从不发给它的分支（`branches_withheld`）上有对方的主线没有的操作（分支上的修改：重试发不出去，修改只在本机；从主线建、没改过的分支，主线同步了就不算，5.7） |
| `branches_withheld` | 对方说的协议版本太旧（低于 `BRANCHES_SINCE`，没升级的 Hub），这条链路上从不发分支文档（`session().withholds_branches()`），并且工程里有分支。离线时是上一条链路的；新链路在对方的 `Hello` 到之前为假 |
| `peers` | 在线的其他人数，不在线时为 0 |
| `generation` | 上面任何一项变化（`retry_in` 的倒计时除外）、有人的在线状态变了，或者我们的在线状态能不能发给别人变了（`presence_too_large()`，见下），就加一。界面只在它变化时重画 |

`behind(docs)`：在线时是 `session().behind(docs)`（2.4"补齐"），不在线时为空。列出对方有、本地还没有全的文档。`unsynced` 只管本地的修改，所以对方有个工程层一条消息发不下、一直不来时，状态照样是在线、没有未同步，只有这里列着它；慢链路上第一次同步大工程时也会列好几分钟（2.4"补齐"）：在线时显示成"还没收到"，不要过一会儿就说"没有收到"（`documents_the_remote_has_more_of_are_listed_while_online`）。

`presence_too_large()`：在线时我们的在线状态一条消息放不下（选中太多，2.4 第 3 步）：别人看到的是我们最后一次发出去的在线状态（旧的选中），过期（`presence_ttl`）之后看不到我们；一个放得下的发出去之后变回假（`a_presence_that_does_not_fit_keeps_the_link_and_is_shown`）。

`link_notes()`（`LinkNotes`，2.6）：当前链路（离线时是上一条链路，连上新链路时清空）绕过了、没有让它失败的问题。`last_error` 是最近一次跳过的问题（共享目录：读不了的文件、清理时删不掉的文件等），不会自动清除，按"上一次的问题"显示；`not_written` 是收下修改却不写、或者还没写的文档和原因（`NotWritten`，4.3），一个文档只出现一次：`NewerFormat` 是共享目录里自己的日志是更新的格式版本、因此什么都不写（同一个 ClientId 先用新版本运行过，现在降级了），界面应提示"这些工程层的修改没有写进共享目录，请用新版本打开"；`Rewriting` 是自己的日志正在从快照重写，一般一两次轮询就结束；`TooLarge` 是重写用的快照超过一条记录的上限（1 GiB），这条链路上不再写这个文档，界面应提示"这个工程层太大，存不进共享目录"。`not_written` 和 `not_compacted` 里也可能有 `@history`（命名版本，它在共享目录里也有日志）：按同样的原因提示，把"工程层"换成"版本历史"（`NewerFormat`："版本历史的修改没有写进共享目录，请用新版本打开"；`TooLarge`："版本历史太大，存不进共享目录"；`Rewriting` 不单独提示）。这些文档上有对方没显示有的本地修改时，`unsynced` 为真，`close` 的 `Closing::unsynced()` 列出它们；`TooLarge` 和发过修改的 `NewerFormat` 的关闭结果是错误，`Rewriting` 的快照在关闭时写进去了就不是。`Rewriting` 结束后恢复成已同步：以前日志在重写时状态照样显示已同步，因为会话把发出的修改算作送达。`not_compacted` 是快照超过一条记录的上限、所以不压缩的文档，只是提示，不算没同步：修改照常写进去（`@history` 也是），要显示的话说日志不再压缩、修改照常保存，不能说存不进去；同时在 `not_written` 里时（日志落后了，`Rewriting`），重写完之前修改不写进去，以那里的原因为准。变化时 `generation` 加一（`a_document_the_folder_does_not_write_is_reported`、`a_log_that_cannot_be_written_yet_is_unsynced`）。`not_written` 和 `not_compacted` 只列最近一次 `pump` 或 `close` 传进来的 `DocSet` 持有的文档（`doc_keys()`），离线时上一条链路的 notes 也按每次 `pump` 的集合筛；`last_error` 不筛。删掉的分支、移出层叠的工程层不列，回来了再列（`link_notes_list_only_documents_the_doc_set_holds`）。

`pump` 返回 `ConnectionOutcome`：`events`（远端导入的事件，也已经通过 `Stage::subscribe` 发出，不进撤销栈）、`unknown_docs`（对方每次 `Hello` 都会重新报告，直到加进来）、`presence_changed`（上线、下线时也为真）、`status_changed`、`errors`。

### 7.4 断线重连

- 任何传输错误或连接失败：进入 `Offline`，带错误文字。本地文档不受影响，离线时照常编辑。交给链路的消息可能没送到，所以会话退回对方确认过的版本（`SyncSession::forget_unconfirmed`，2.4）：交出去、对方还没确认的修改离线时算 `unsynced`，`close` 也报告它们，退出时会提示。共享目录的确认只有它的 `Hello`（第一次扫描完、回答我们因新文档发的 `Hello` 时）和它读到的别人的记录，自己写进去的不算确认：共享目录链路断开后，这个链路上改过的文档都算 `unsynced`，包括已经写进去的。偏保守，不会漏报。
- Hub 静默：`hub_idle_timeout`（默认 20 秒）里一个字节都没收到，就当链路断了（3.1）。Hub 每 5 秒发一次 `Hello`，所以正常的空闲链路不会断；对方断电、VPN 断开时不会有重置，不检查的话 TCP 要很多分钟才发现，这期间状态一直是在线、已同步。
- 连接迟迟连不上：从开始连接起超过 `unresponsive_after`（默认 10 秒）还没在线（连接线程卡在 NAS 上：等本进程的旧链路放开、等上一个丢弃线程结束、`DirTransport::open`；或者已经连上、对方还没发 `Hello`，比如共享目录的第一次扫描卡住），状态从 `Connecting` 变成 `Unresponsive { since }`，界面应显示"NAS 无响应"之类，不再只是"连接中"。连接线程照样等下去，不超时、不重开（再开一次也是等同一个 NAS），`retry()` 也不做什么；持有 Stage 的线程不受影响，闹钟按时唤醒一次，让只在被唤醒时 `pump` 的应用也看得到。连上或失败后状态照常变化。Hub 的连接每一步都有自己的超时（TCP 连接在 `hub_timeout` 内，握手的每次读写也是），Hub 不回应时尝试自己就以 `Offline` 结束、带着原因，所以 Hub 要超过 `unresponsive_after` 和 2 × `hub_timeout` 加 1 秒中较长的那个才报 `Unresponsive`（比如主机名解析卡住）；已经连上、Hub 还没发 `Hello` 时也按这个算（这段另有 `hub_idle_timeout` 兜底）。以前也按 `unresponsive_after` 算：默认两者都是 10 秒，丢包的 Hub 每次重试都在 `Offline` 之前闪几毫秒"无响应"，`generation` 多加一次。
- 共享目录的 I/O 线程卡在一次读写里（NAS 不响应）超过 `io_stall`（默认 5 秒），而有交出去的消息在等（`ThreadedTransport::stuck`，2.6）：`unsynced` 为真，状态仍是 `Online`。到 `io_stall` 的时刻从消息开始等算起，不从这次 `pump` 算：`pump` 问过 `stuck` 之后、定闹钟之前才到 `io_stall` 的卡住，闹钟立即响，下一次 `pump` 就显示卡住（以前这时要等下一次心跳）。卡住结束时 I/O 线程叫醒应用，`unsynced` 在那次 `pump` 恢复，卡住期间不为此定时唤醒。不断开：大工程第一次扫描在慢 NAS 上本来就可能很久，断开重连只会从头再扫。
- 重试间隔（`Backoff`）：从 0.5 秒起，每失败一次翻倍，最长 30 秒（应用连共享目录时最长 3 秒：看一眼目录在不在只要一次往返，在链路的线程上做，盘一回来就连上）；每次随机减去最多 25%（`jitter`），免得同一个 Hub 的客户端同时涌回来。连接保持 10 秒（`stable_after`）以上再断开时，从 0.5 秒重新算。
- 重连：新的传输 + `SyncSession::reset()`，双方交换 `Hello` 后各自补发对方缺的，离线时的修改就这样上传。自己的在线状态重连后立即重新发布（6.2）。冲突提示和离线合并汇总（`ConflictTracker::connection_lost` / `caught_up`）怎么接在 `Connection` 上见 6.4。
- **共享目录重连要求 `updates/` 已经存在**：`Connection` 连上过一个有 `updates/` 的共享目录（可写的总有；只读的看打开时有没有）之后，后面每次连接都带 `DirConfig::rejoin`：`DirTransport::open` 不再建 `updates/`（`presence/` 只建这一级），没有就是 `NotFound`，按 `Offline` 退避重试；只读回退（`open_read_only`，7.5）也一样要求它。Linux 上 NAS 共享被强制卸载或懒卸载后留下的空挂载点、文件夹消失期间别的东西留下的空目录，因此不会被当成一个新的工程目录连上（以前下一次重试就在空目录上在线、`peers = 0`、已同步，所有日志写在本地；root 所有、建不了 `updates/` 的挂载点则退回只读，在空目录上只读在线）。应用打开一个还没有 `updates/` 的工程文件夹时，第一次连接另带 `DirConfig::first`：文件夹里有 `project.json` 才建 `updates/`，没有（空挂载点）照样是 `NotFound`；这一步在连接线程上做，界面不等 NAS（以前界面线程最多等 200 毫秒）；这个用户写不了、也还没有人共享时是 `Failure::NotShared`，应用不再连接，工程照常自己编辑。连上过一次以后 `first` 不再起作用（`the_first_link_shares_a_project_folder_only`、`only_the_first_link_shares_a_project_folder`）。不带 `rejoin` 的第一次加入不变：共享目录还不存在时按退避重试，出现后加入，在里面建 `updates/` 和 `presence/`；还没有 `updates/` 的只读目录照样加入。代价：在同一个 `Connection` 里，有人把工程目录删掉、在原处新建一个空的，不会再连上，要重新分享（新的 `Connection`）（`an_empty_mount_point_is_not_joined_again`、`a_rejoin_does_not_take_an_empty_directory_for_the_folder`）。
- 不按计划重试的失败（`Failed`）：

  | `Failure` | 原因 |
  |---|---|
  | `BadToken` | Hub 401：令牌不对，或没有令牌 |
  | `NoAccess` | Hub 403：令牌不能打开这个工程 |
  | `NoSuchProject` | Hub 404：工程不存在，令牌也不能新建（只读令牌） |
  | `Refused(状态码)` | 其他 4xx（408、429 除外），例如 400：工程 ID 不合法 |
  | `ClientIdInUse` | 共享目录里同一个 `ClientId` 已经有会话。本进程里正在放开的同一目录、同一 `ClientId` 的链路（7.2）不算：连接线程先等它放开（NAS 卡住时可能很久，超过 `unresponsive_after` 后状态是 `Unresponsive`）。其他情况（例如刚退出、还没放开的另一个进程）持续 2 秒以上才算，之前照常重试（每次 `open` 本身也等锁 2 秒，4.7，所以默认设置下大约 4.5 秒才报） |
  | `NotShared` | 带 `DirConfig::first` 时：文件夹里还没有 `updates/`，这个用户也建不了（没有写权限、只读文件系统） |
  | `BadTarget` | URL 不能用（不是 `ws://`、没有主机）。启动时就判断，不尝试连接；`retry()` 也不尝试 |

  之后只在调用 `retry()` 时，或者每隔 `Backoff::failed_retry`（默认 60 秒；`None` 表示不自动重试）再试一次。`Offline` 时也可以用 `retry()` 跳过等待。其他状态码（5xx、408、429）、连不上、连接被重置都按 `Offline` 处理。

### 7.5 读写权限

- Hub：握手响应里的 `x-bae-access`（3.1）。不发它的旧 Hub（bae-hub 0.0.1）：连接线程接着用同一个主机、端口和令牌（`Authorization: Bearer`，URL 里的 `?token=` 也带上）发一次 `GET /v1/status`（0.0.1 的 Hub 已经在那里返回 `"access"`），按它的 `access` 定 `Read` / `Write`。只读令牌因此也在旧 Hub 上变成 `Read`、不发修改；以前一直是 `Unknown`，修改照发、被 Hub 默默丢掉，Hub 每个 `Hello`（5 秒）之后客户端再发一遍。这一步也在连接线程上，有自己的超时（`hub_timeout`，每一步）；没回答、不是 200、没有 `access` 字段时仍是 `Unknown`，照常发送修改，由 Hub 决定收不收（`an_old_hub_that_does_not_send_the_access_is_asked_for_its_status`）。
- 共享目录：连接线程上 `DirTransport::open` 在 `updates/` 里建锁文件，成功时 `access` 为 `Write`。失败且错误是 `PermissionDenied` / `ReadOnlyFilesystem` 时还不能断定目录不能写：Windows 和它提供的 SMB 共享上，被别人的清理删掉、还处于"等待删除"状态的锁文件（4.7）打开时也是 `PermissionDenied`，等过 `open` 的 2 秒也可能还是这样。所以再在 `updates/` 里建一个自己的探测文件（`<client-id>.tmp-<随机>`，建好马上删；万一删不掉，这个客户端下一次可写打开目录、拿到锁时和其他临时文件一起删掉（4.3），那时没有自己的会话在写这种文件；4.7 的清理打开时也按临时文件删，但它默认关闭）：
  - 也建不了（或者 `updates/` 不存在、建不出来）：改用 `DirTransport::open_read_only`（4.5），`access` 为 `Read`。
  - 建得了：目录能写，是锁文件本身打不开。这次尝试按普通失败处理（`Offline`，按退避重试），不当成只读。连续 3 次都这样（`LOCK_DENIED_ATTEMPTS`；每次 `open` 自己还等 2 秒），下一次就改用只读打开，`access` 为 `Read`：等待删除的锁文件这时早已删完，还打不开的是一直打不开的（从只读的地方拷来的、别的用户建的；Windows 上在资源管理器里给工程文件夹勾了"只读"时，文件都带上只读属性，目录照样能建文件，这个情况没在 Windows 上试过）。以前这样的目录一直 `Offline`，看不到别人的修改。
  - 探测本身出了别的错：同样按普通失败处理。
  `open` 遇到 `PermissionDenied` 会先重试 2 秒，所以连接写不了的目录要多等这 2 秒；这些都在连接线程上，不卡 `pump`。只读打开的目录不清理（4.5）。
- 只读的共享目录链路每隔 `Backoff::failed_retry`（默认 60 秒；`None` 不检查）在后台线程上再探测一次能不能写：同样建、删一个探测文件，再看自己的锁文件（有的话）能不能以写方式打开（`DirTransport::probe_lock`，不加锁、不改文件）。后一步是为了因为锁文件改成只读的链路：只看探测文件的话每次都判断能写，重新连接，又在锁文件上失败，再扫一遍目录。能写了（权限改了，或者当初判断错了）就在后台线程丢掉只读链路，立即重新连接（可写；不算失败，退避不变），只读期间的修改随之写进日志。探测还没结果时不开新的探测；NAS 卡住时探测线程一直等，`pump` 不受影响。
- `Read` 时会话的 `send_data` 关掉（2.4 第 5 步）：不发任何修改，`Hello` 和在线状态照发（共享目录只读时在线状态不写），照常接收；本地修改留在 `unsynced` 和 `Closing::unsynced` 里，状态栏如实显示。应用应在 `Read` 时禁用编辑（`apps/bae` 的做法：命令在拒绝一切写入的事务里运行，撤销、重做、命名版本、分支和自动快照都不做，MCP agent 也一样；离线时沿用上一次知道的权限）。`Write` / `Unknown` 时用配置里的 `send_data`（默认 `true`）。Hub 对只读连接只收不太大的消息（`read_only_max_incoming`，3.1）：只读客户端本来就不发数据，本地改了多少都不会被断开（`a_read_only_token_reads_but_sends_no_edits`：上限 64 KiB、本地改了 256 KiB，连接一直不断）。

### 7.6 在线状态

`set_presence` / `clear_presence` / `local_presence` 直接交给会话，断线时保留，重连后立即重新发布。`presence()`、`editing_by_others(path)` 只在 `Online` 时有内容（离线时不知道谁在线）。

### 7.7 关闭

`close(self, docs)`：

1. 在线时：`clear_presence`；把 `docs` 持有的文档交给链路（`Transport::set_held_docs`，在最后一次 `pump` 的发送之前，所以也在关闭之前，`closing_tells_the_link_the_documents_it_holds_first`）；最后 `pump` 一次（导入已经收到的，发出"离开"）；再 `flush`（不管 `min_send_interval`，把对方缺的都导出来）。导出在持有 Stage 的线程上做（文档在这里），发送交给后台的关闭线程：照会话的流量控制（`max_backlog`，2.4 第 4 步）一条条发，积压超过上限时等链路送走，同时丢掉收到的消息、发现链路出错就停下。以前 `flush` 一次全交给链路：大工程第一次分享、大部分还被流量控制挡着时关闭，一下子超过 Hub 链路的 `max_unsent`，链路失败、关闭报错，而 Hub 其实一直在读（默认上限下要关闭时还有 512 MiB 以上没发）。Hub 链路的积压在 `stall_timeout` 内一点都没减少就放弃，返回错误（Hub 链路自己的停滞判断只看超过它的 `max_backlog` 的部分，而会话的可以更小）；共享目录等多久都行，和它的 `close` 一样。`flush` 导出时按链路的 `max_message_size()` 检查：放不下的文档照样跳过、留在 `unsynced()` 里，不会交给关闭线程、发送时失败。
2. `Transport::close` 也在关闭线程上：Hub 等对方确认关闭（最多 `stall_timeout` 没有进展），共享目录等后台线程写完。持有 Stage 的线程立即返回。
3. 返回 `Closing`。`unsynced()` 立即可用：有本地修改、但没交给链路（或关闭线程）的文档（离线、连接中、只读、对方还没发 `Hello`），以及交给了已经断开的链路、对方没确认的（离线时，或者最后一次 `pump` 发现链路已断），还有调用 `close()` 时链路的 notes 列为不写、还没写的（`not_written`），以及对方版本太旧、从不发给它的分支里有对方的主线没有的操作的（分支上的修改，5.7"旧 Hub"：重连也发不出去，修改只在本机，退出时要提示）。链路的 I/O 线程已经报告了断开（错误排在链路的接收队列里，它叫醒应用之前就排进去了），最后一次 `pump` 就会发现，没有 `pump` 取到过也一样；还没报告时（刚断，I/O 线程还没读到）交出去、对方没确认的修改不在 `unsynced()` 里，这时关闭的结果是错误：Hub 不回应我们关闭连接，共享目录的读写失败由关闭返回。所以关闭的结果是错误时，要当作最后的修改可能没送到。Hub 关停时也一样：它先读完我们在看到它要走之前发的，才断开（第 3 节、3.1），所以 Hub 在我们关闭的同时关停时，关闭成功也说明它读到了我们最后发的。旧 Hub（这个改动之前的）没有这一步，那时关闭成功不保证它读到了最后几条。关闭线程最后几次写才没写进去的文档（增量超过上限、写失败、日志刚被删）不在里面：关闭的结果是错误，错误里是一个没写的日志的路径：有写失败时是那次写的（它的错误最先返回），否则按文档 ID 的顺序取第一个还在重写的，然后是快照太大的，然后是新格式的，可能是 `unsynced()` 里已经列出的文档。`try_result()` 不阻塞，`wait(超时)` 阻塞，退出时用；结果是错误，或者超时还没关完（`None`），最后几条都可能没送到。关闭完成时调用 `wake`。

连接中关闭：连接线程之后交出的链路在后台线程丢弃，`close` 立即返回。

退出时 `unsynced()` 不为空、结果是错误，或者等到超时还没关完，就提示"还有修改没有同步"。

`close` 要传和 `pump` 一样的 `DocSet`（有分支时是 `ProjectDocs::with_lines`）：共享目录的关闭只为它持有的文档没写的修改报错，`DocSet` 已经不持有的文档（删掉的分支、移出层叠的工程层）没写的修改放弃了，不让结果成为错误（4.3）。写失败照样返回，不管是哪个文档的。

不调用 `close` 直接丢弃 `Connection`：传输在后台线程丢弃，不 `flush`，也不等对方确认，被推迟的最后几次修改可能发不出去。

### 7.8 验证

`crates/bae-sync/tests/connection.rs`（共享目录，以及永不握手的 Hub 地址）和 `services/bae-hub/tests/connection.rs`（真实 Hub）：

- 两个应用经共享目录、经 Hub 收敛，`unsynced` 清零，互相看到在线状态；什么都不变时 `generation` 不变。
- Hub 停掉：三个应用都 `Offline`，`peers` 为 0，`access` 保留；重试间隔 200、400、800 ms（测试设置）。离线继续编辑。新 Hub 在同一端口、同一数据目录启动后，留下的两个自动重连、收敛，离线修改都在；对方的在线状态马上回来（心跳间隔设成 1 分钟、在线状态 3 分钟才过期，证明是重连时重新发布的；去掉 6.2 的修复或重连时的 `reset` 就超时）。
- 错误令牌、没有令牌（401）、令牌不能开这个工程（403）、只读令牌开不存在的工程（404）、工程 ID 不合法（400）：`Failed`，之后 300 ms 内不再尝试，`retry()` 只试一次。
- 只读令牌：`access = Read`；收得到别人的修改；自己的修改不发出去（`bytes_sent = 0`），`unsynced` 为真；在线状态照常可见；Hub 的只读上限设成 64 KiB、本地改了 256 KiB 也不被断开（只连了一次）。配置里 `send_data = false` 的客户端在可写的共享目录上同样什么都不写，`access` 仍是 `Write`，`Closing::unsynced` 列出改过的文档（`a_viewer_sends_no_edits_where_it_could`）。共享目录 `updates/` 不可写时同样，什么文件都不写（Unix；root 不受权限限制时跳过，测试时用去掉 `CAP_DAC_OVERRIDE` 的 root 跑过）。
- 关闭：最后一次修改被 `min_send_interval` 推迟时也能送到（共享目录 300 ms；Hub 测试里设成 1 秒，去掉 `flush` 就收不到），"离开"立即可见，`Closing` 成功；之后加入 Hub 的人也拿到。刚分享一个大工程、大部分还被流量控制挡着时关闭（8 个 5 MiB 的工程层，假 Hub 每 100 ms 读一条，上限按默认的算法缩小：`max_message` 8 MiB、`max_backlog` 1 MiB）：全部送到，`Closing` 成功，`unsynced()` 为空；一次全交给链路时超过 `max_unsent`，Hub 只收到 3–4 个工程层和一个重置（`closing_after_a_large_held_back_share_delivers_it`；单元测试用一个超过上限就拒收、慢慢放行的假链路，不依赖系统套接字缓冲的大小）。一个文档放不下（单元测试，上限 4000 字节的假链路）：报一次错、`unsynced` 为真、链路不断；它和一个被 `min_send_interval` 推迟到关闭时才导出的大文档都在 `Closing::unsynced()` 里，关闭结果成功（以前推迟的那个算作发出，关闭线程发送失败，结果是错误；`a_document_that_does_not_fit_stays_unsynced_and_closing_lists_it`）。Hub 确认关闭这一点由 `tests/hub.rs` 验证（`ThreadedTransport(HubTransport)` 关闭时 20 MiB 的最后一条已经送到）；回环上直接丢弃也能送到，这里区分不出来。
- 共享目录打开时锁文件被拒（Windows/SMB 上"等待删除"的锁文件，测试钩子模拟）而目录能写：不当成只读，先 `Offline`、重试后可写连上，探测文件不留下；锁文件一直被拒：3 次 `Offline` 后只读连上，之后的探测因为锁文件还打不开不重新连接（尝试次数不变），锁文件能打开后变成可写（单元测试）；真的只读的锁文件（Unix，0444；root 不受权限限制时跳过，用去掉 `CAP_DAC_OVERRIDE` 的 root 跑过）：只读连上，读到自己以前的修改，之后 1 秒里不重新连接（`a_lock_file_we_cannot_open_joins_read_only`）；可写打开（拿到锁）时删掉自己以前留下的 `<client-id>.tmp-*`（`updates/**`、`presence/`，含删不掉的写权限探测文件），别人的不动（`our_leftover_probe_files_are_removed_on_open`，4.3）；只读连上的目录变成可写后，下一次探测（测试里 100 ms）重新连接，`access` 变成 `Write`，只读期间的修改写进日志；还不能写时链路不动、只连了一次（单元测试）。
- 不发 `x-bae-access` 的旧 Hub（假 Hub，握手不带这个头，`/v1/status` 对只读令牌返回 `"access": "read"`）：连接线程带着令牌问了 `/v1/status`，`access` 是 `Read`，本地修改不发出去（`bytes_sent = 0`），`unsynced` 为真，假 Hub 一个字节的修改都没收到；去掉这一步时 `access` 是 `Unknown`（`an_old_hub_that_does_not_send_the_access_is_asked_for_its_status`）。
- 共享目录里自己的一个日志是更新的格式版本：`link_notes().not_written` 列出这个文档，`last_error` 说明原因，另一个客户端的为空；改了它之后 `unsynced` 一直为真、`generation` 增加，另一个文档照常同步；关闭时 `Closing::unsynced()` 列出它、结果是错误，日志原样不动（`a_document_the_folder_does_not_write_is_reported`）。
- 共享目录里自己的日志要从快照重写（`record_limit` 调成 64 KiB）：日志被删后再改一个工程层，`link_notes().not_written` 列出它（`Rewriting`）的时候状态一定是 `unsynced`，重写之后列表清空、恢复成已同步，对方拿到修改；一次超过上限的修改：列为 `TooLarge`，`unsynced` 一直为真，另一个工程层照常同步，`Closing::unsynced()` 列出它，关闭结果是错误，磁盘上没有超过上限的记录（`a_log_that_cannot_be_written_yet_is_unsynced`）。
- 会话不再持有的文档：链路的 notes 里 `DocSet` 不持有的文档不显示、不算没同步，`last_error` 照样显示；文档加进来后显示、`generation` 增加，离线时也按每次 `pump` 的集合筛（`link_notes_list_only_documents_the_doc_set_holds`）。关闭时链路先收到持有的文档，再收到最后一次 `pump` 发的数据和关闭；`pump` 不给（`closing_tells_the_link_the_documents_it_holds_first`）。共享目录里分支的日志写不进去（`TooLarge`，`record_limit` 调成 64 KiB）时删掉这个分支：`link_notes` 不再列它，状态恢复成已同步，`Closing::unsynced()` 为空，关闭成功（`tests/branches.rs` 的 `a_deleted_branch_no_longer_fails_closing_the_shared_folder`）。
- 共享目录连上之后被移走（模拟 NAS 断开）：链路离线，期间的修改算 `unsynced`；目录放回原处后自动重连，修改送到另一个客户端（Unix；Windows 上开着锁文件的目录移不走）。
- 共享目录被移走后立即修改（不等离线；A 的轮询间隔是默认的 1 秒，A 在这个文档上已经有日志、还没有日志两种情况）：A 离线，修改算 `unsynced`，原路径上什么都没建出来（重试期间也没有），目录能搬回原处，之后修改送到另一个客户端。以前修改在下一次轮询之前就把工程目录和日志建在了本地，A 一直在线、已同步（`an_edit_right_after_the_folder_goes_away_is_not_written_locally`）。共享目录换成一个空目录（Linux 上卸载后的挂载点）：链路离线（A 每秒轮询一次、每 50 ms 一次在线状态心跳：轮询之前的心跳就失败），之后 1.6 秒里重试了几次都没有在空目录上连上，空目录里什么都没写，心跳文件也没有；真的目录回来后重新在线（`an_empty_mount_point_is_not_joined_again`）。都只在 Unix 上跑。
- 共享目录还不存在：按退避重试，出现后加入并写进去。同一个 `ClientId` 已经在用：先照常重试 2 秒，然后 `Failed`、不再自动重试，对方退出后 `retry()` 成功。丢弃或关闭后立即重新分享同一个目录（6 轮）不报冲突；旧链路的 I/O 卡在 NAS 读里超过 2 秒宽限时，新连接等它放开再连上，不报 `ClientIdInUse`（单元测试）。
- 连接只接受 TCP、永不握手的地址：500 ms 里每次 `pump` 不到 0.1 ms（上限 250 ms），状态一直是 `Connecting`，`close` 也立即返回。`hub_timeout` 和 `unresponsive_after` 都设成 300 ms 时，每次尝试都是 `Connecting` → `Offline`，没有 `Unresponsive`（以前每次都在 `Offline` 前闪一下，`a_hub_connect_that_times_out_is_offline_not_unresponsive`）；Hub 的界限是 2 × `hub_timeout` 加 1 秒，共享目录是 `unresponsive_after`，链路已经连上、对方还没发 `Hello` 时也一样（单元测试）。连接线程卡在 NAS 上（等旧链路放开，它的 I/O 卡在读里）：`unresponsive_after`（测试里 300 ms）后只在被唤醒时 `pump` 的应用也被闹钟唤醒，状态变成 `Unresponsive`（`generation` 只加一次），`pump` 照样很快；NAS 恢复后连上，只尝试了一次（单元测试）。连接线程已经做好链路、I/O 线程卡在读里时 `close` 或丢弃，调用线程不等（单元测试）。
- 收到第一条消息、连接尝试结束时调用 `wake`；只在被唤醒时 `pump` 也能连上。只在被唤醒时 `pump` 的应用：共享目录还不存在时照样按退避重试，出现后连上；拖动的最后一步被 `min_send_interval` 推迟，也由闹钟唤醒发出（去掉闹钟就超时）。收满 `max_messages_per_pump` 的 `pump` 不在调用线程上调用 `wake`。
- 假 Hub（`tests/connection.rs`，收下 `Hello` 后不再读写）：静默 `hub_idle_timeout`（测试里 500 ms）后 `Offline`，之前发出去的修改算 `unsynced`。假 Hub 挂断（像崩溃或连接被重置那样，不发关闭帧）时刚交给链路的修改：离线时在 `unsynced` 里，`close` 也列出它；还没有 `pump` 发现就 `close` 时，关闭的结果是错误（`edits_a_lost_link_did_not_confirm_stay_unsynced`）。链路的 I/O 线程已经报告了断开、还没有 `pump` 取到时 `close` 也列出它，结果是那个错误；断开的错误让 I/O 线程结束或不结束都一样（单元测试 `close_lists_edits_a_lost_link_reported_before_any_pump_saw_it`：等的是 I/O 线程读到错误之后的第一次唤醒，它一定在错误排进接收队列之后）。这个测试原来在集成测试里等"挂断之后应用被叫醒一次"，但叫醒也可能来自刚交出去的修改离开队列、或者假 Hub 晚到的消息，这时还没人发现断开，`close` 不列它，测试偶尔失败（本机加负载时 300 次里 1～4 次）。假 Hub 原来挂断时会发关闭帧，挂断后马上关闭的话关闭可能成功（真实的 Hub 关停时现在会先读完客户端发来的，见第 3 节），现在按测试要模拟的崩溃那样断开。真实 Hub 上空闲 11 秒（`hub_idle_timeout` 设成 9 秒）链路不断。
- 共享目录链路的 I/O 卡住时，交出去的修改超过 `io_stall` 后算 `unsynced`，卡住结束后恢复（单元测试）；只在被叫醒时 `pump` 的应用也在卡住结束后马上恢复，心跳设成一小时也一样（`the_end_of_a_stall_wakes_the_app`）；卡住在一次 `pump` 问过 `stuck` 之后才到 `io_stall` 时，闹钟立即叫醒应用（`a_stall_that_reaches_io_stall_during_a_pump_wakes_the_app`：卡住由测试自己往卡住的链路里放一条消息开始，之后直到闹钟都没有 `pump`，和机器忙不忙无关；原来由交出修改的那次 `pump` 开始，这次 `pump` 被挂起 200 ms 以上时自己就看到了卡住，测试失败）。
- 假 Hub 静默后只报告一次：之后 1.3 秒不 `pump`，`wake` 最多被调用几次（以前 I/O 线程每个 tick 报告一次、唤醒一次，约 470 次）。Hub 一侧按字节算 `peer_timeout`：0.5 秒的超时下，以 40 KB/s 上传一条 1 MiB 消息 2 秒不被断开，停下后被断开（`services/bae-hub/tests/hub.rs`）。
- 闹钟：时钟过时的 `pump` 恰好在闹钟线程超时、还没拿到锁时要求立即唤醒，下一次 `pump` 又定了更晚的时间：更晚的那个照样触发，之后的 `set` 不会被当成已经定好而丢掉（单元测试，强制这个交错）。
- Hub 停掉再起来的测试里，Hub 不在时退出的第三个人重连后不再显示（`reset` 清掉旧的在线表），新加入的人马上看到重连的两个人（重连时重新发布）。连接稳定超过 `stable_after` 后断开，重试间隔从 `first` 重新算（之前失败过 3 次）。
- `retry()` 不连接不能用的 URL；URL 里的 `?token=` 不打印。
- 离线合并汇总接在 `Connection` 上（6.4）：Hub 停掉期间 Alice 改了不透明度，Bob 在自己多改几次之后也改（按 Loro 的顺序胜出）并新建一个图层，Bob 先回来、Hub 确认收到（`remote_versions()`）之后 Alice 才重连。Alice 离开 `Online` 时 `connection_lost`，重新在线并且 `is_caught_up` 时 `caught_up`：汇总里她的修改被 Bob 覆盖（胜出者、两个值），`merged` 有 Bob 的图层和不透明度，补齐过程中没有在线提示；离线时 `is_caught_up` 按旧链路回答为真（所以要先看 `is_online()`）（`the_offline_summary_comes_once_the_new_link_caught_up`）。

### 7.9 接入应用（`apps/bae`）的注意事项

给 11/12 接界面时用（第 8 节），已同时记在 11 任务书的"请求"一节（那里 `not_written` 一条写于按原因区分之前，以这里为准，见 09 任务书 2026-11-28 的进度）：

- **`wake` 不能只接 egui 的 `request_repaint`。** `Hello` 和在线状态心跳只在 `pump` 里发，Hub 60 秒收不到客户端的任何字节就断开它（`peer_timeout`）。窗口最小化或被完全遮住时 egui 可能一直不出帧，只接 `request_repaint` 的话 `pump` 不会被调用，链路就断了，重连后又是一轮补发。`wake` 要接到即使不出帧也会让 `pump` 运行的地方：例如 winit 的 `EventLoopProxy` 发一个用户事件（外壳里 `UserEvent::Repaint` 那样的），在 `Shell::about_to_wait` 里处理时调用 `pump`，不依赖重绘；再加一个定时兜底（`ControlFlow::WaitUntil`，例如每秒一次），因为 `ThreadedTransport` 只在收到消息、积压清零、链路的 notes 变了、或者显示过的卡住结束时才叫醒（2.6），`Connection` 的闹钟（7.2）也要靠 `wake` 送达。`wake` 只在后台线程上调用，不能阻塞（7.1）。
- **显示文字按 `Failure` 和状态本地化，不直接显示 `SyncError` 的文字。** `ConnectionState::Offline { error }`、`Failed { reason }`、`ConnectionOutcome::errors`、`Closing` 的结果、`link_notes().last_error` 都是英文的 `SyncError` / I/O 文字（给日志和"详细信息"用）。状态栏和对话框按 `Failure`（`BadToken` → "令牌不对"、`NoAccess`、`NoSuchProject`、`Refused(状态码)`、`ClientIdInUse` → "这个 ID 已经在别处打开"、`BadTarget`）和状态（`Offline` → "离线，N 秒后重试"、`Unresponsive` → "NAS 无响应"）显示中英文文案（走 i18n），原文放在可展开的详细信息里。
- **`link_notes().not_written` 不为空时**按原因提示（4.3、7.3）：`NewerFormat` 提示"这些工程层的修改没有写进共享目录：用新版本的 BAE 打开"；`TooLarge` 提示"这个工程层太大，存不进共享目录"；`Rewriting` 一般一两次轮询就结束，状态栏的"未同步"已经反映它。文档是 `@history`（命名版本，它在共享目录里也有日志）时按同样的原因提示，把"工程层"换成"版本历史"（`NewerFormat`："版本历史的修改没有写进共享目录：用新版本的 BAE 打开"；`TooLarge`："版本历史太大，存不进共享目录"）。`link_notes().not_compacted` 只是提示：修改照常写进去，只是日志不再压缩（同时在 `not_written` 里的以那里的原因为准），要显示的话说"这个工程层（或版本历史）太大，共享目录里的日志不再压缩，修改照常保存"，不能说存不进去。退出时 `Closing::unsynced()` 也会列出调用 `close()` 时已在列表里的，照常提示"还有修改没有同步"；关闭线程最后几次写才没写进去的只表现为关闭的结果是错误（错误里的日志不一定是它们的，7.7 第 3 步），也要提示。
- **一条消息放不下的工程层**：`ConnectionOutcome::errors` 里带文档的 `MessageTooLarge` 在跳过时报一次（2.4 第 3 步），之后这个工程层不再发，一直算没同步（状态的 `unsynced`、`Closing::unsynced()`），`session().too_large(docs)` 一直列着它。只有可能放得下时（对方从别的途径拿到了一部分、文档换了）才再试，再试仍放不下时再报一次；每次重连都重新开始（新链路的上限可能更大），所以重连之后也会再报。快照回答放不下只报错，每条链路一次。所以按 `too_large` 提示"这个工程层太大，同步不了"，不要按报错的次数显示。`too_large` 里也可能有 `@history`（命名版本），显示成"版本历史太大，同步不了"，不是工程层。也可能有分支的工程层（`DocKey::Branch`：分支第一次传输带着基点之前的全部历史，主线上同步得了的工程层，它的分支可能放不下，5.7），显示成"分支 <名字> 的工程层 X 太大，同步不了"；共享目录的 `link_notes().not_written` 里分支工程层的 `TooLarge` 同样带上分支名。不带文档的 `MessageTooLarge` 是我们的在线状态放不下（选中太多）：别人看到的是我们最后一次发出去的在线状态（旧的选中），过期（`presence_ttl`）之后看不到我们，选中少了就恢复；按 `Connection::presence_too_large()` 提示（它变化时 `generation` 也变），不按报错。反过来，对方有、一直不来的工程层看 `behind(docs)`（7.3）。
- **离线合并汇总不在界面线程上算**：用 `ConflictTracker::caught_up_detached`，把 `DetachedMerge` 交给后台线程 `summarize()`（6.4）；出错时不要每帧重试。补齐一直完不成时用 `cancel_offline` 或 `catch_up_timeout`。
- **`status().branches_withheld` 为真时**提示"这个 Hub 版本太旧，分支不经它同步，分支上的修改只在本机"（走 i18n，中英文都要；英文如 "This hub is too old to sync branches; changes on branches stay on this computer"）。改过的分支照样算没同步，退出时照样提示（5.7、7.7），这条提示说明为什么一直同步不了。
- `pump` 和 `close` 传同一个 `DocSet`（有分支时 `ProjectDocs::with_lines`），否则关闭时分支都算不再持有，它们没写进共享目录的修改不再让关闭报错（7.7）。
- 同一个 `ClientId` 不要在两个窗口 / 两个进程里同时连接同一个共享目录（`ClientIdInUse`）。
- **补齐一直完不成**（`apps/bae`，#1056）：应用给 `ConflictConfig::catch_up_timeout` 设 90 秒；别人的操作一条都没来、计时不开始时，链路在线 90 秒仍没补齐就 `cancel_offline`。Hub 发不下某个工程层时（`behind` 一直列着它），冲突提示不会从此一直不出。工具栏的“正在等待 Hub 发送修改…”在 `behind` 持续 3 秒以后才显示，Hub 的 `Hello` 和它说的修改分在两次 pump 里时不闪。
- **在线状态放不下**（`apps/bae`，#1056）：按 `Connection::presence_too_large()` 在工具栏加一句“其他人看不到你的选择”，弹窗里说明。工具栏先显示链路状态，再附上要注意的事（过大的修改、版本历史过大、等待 Hub、选择放不下），不再整句换掉状态。
- **应用怎么处理关闭**（`apps/bae`，2026-12-19）：`Document` 关闭的每条链路都留到 `Closing` 有结果，出错时提示，退出时等它们（共用一个 5 秒期限）。关闭以后，`unsynced()` 里的工程层和 `@history` 分别让项目和版本保持未保存；当前项目自己的链路关闭出错，项目也算未保存。共享项目在退出、关闭、打开、新建之前先 `close` 并等结果，有可能没送到的修改时询问（另存为 / 不保存 / 取消），取消后重新连接。

## 8. 给其他工作流

- **02 doc-model**：需求记在 `docs/workstreams/02-doc-model.md` 的"请求"一节。
- **10 hub-nas**：服务端用 `Relay` + 每个 WebSocket 连接一个 `Transport` 实现即可；消息编码见 2.3，客户端的约定见 3.1。
- **11/12 界面**：分享、加入工程用 `Connection`（第 7 节），每帧在 `Shell::about_to_wait` 里 `pump`，`wake` 接到窗口不出帧时也能让 `pump` 运行的地方（不只是"请求重绘"，见 7.9），显示文字按 `Failure` 本地化（7.9）；状态栏看 `status()` / `generation`；`access() == Read` 时禁用编辑；退出前 `close` 并在 `Closing` 报告没同步的修改时提示。`PumpOutcome::events` 已经通过 `Stage::subscribe` 广播，界面照常刷新；`SyncSession::unsynced` 可用于"有未同步的修改"提示；`unknown_docs` 用于提示"协作者新建了工程层"；`presence()` / `editing_by_others()` / `presence_changed` 用于在线头像、别人的选中框和播放头、"有人正在改这个合成"的提示。`ConflictTracker`（6.4）：`ConcurrentEdit` 用于"你的修改被 Bob 的覆盖了" / "Alice 也改了这个"的提示，`MergeSummary` 用于重连后"合并成了什么样"的说明。本地事件在发生的那一帧里交给 `observe` 即可（不必赶在导入之前）；连续冲突已经按 `repeat_quiet` 压下，界面如果要更新已显示的提示，用 `(sublayer, node, attr, element)` 找到同一条。
