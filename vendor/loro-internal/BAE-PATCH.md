# vendor/loro-internal：为什么有这份拷贝

这里是 crates.io 上的 loro-internal 1.18.0（loro 1.18.0 用的那个版本），通过根 `Cargo.toml` 的 `[patch.crates-io]` 替换掉注册表里的 loro-internal。只拷了编译要用的部分：`src/`、`Cargo.toml`（删掉了 `[[example]]`、`[[test]]`、`[[bench]]` 目标，它们的文件没拷；`Cargo.toml.orig` 是原样）、`README.md`、`Encoding.md`、`VERSION`。`src/` 下写给 Loro 开发者的 `AGENTS.md`、`CLAUDE.md` 没拷。许可证（MIT）见同目录的 `LICENSE`（与 loro-common 相同）。

## 改了什么

每处都有 `BAE patch` 注释：

1. `LoroDoc::flush_for_export_step(cursor, max_blocks, max_containers)`（`src/loro.rs`），以及记位置的 `ExportFlushCursor`、表示结果的 `ExportFlushStep`（`More` / `Busy` / `Done`）。每次调用只把不超过 `max_blocks` 个变更块、或（变更块都编完以后）不超过 `max_containers` 个容器编码进文档的 kv 存储，然后放开文档的锁。做的就是快照导出开头那两段：
   - 变更块：`ChangeStore::flush_some`（`src/oplog/change_store.rs`，`flush_and_compact` 里循环的那一段，从 cursor 记的块往后），由 `OpLog::flush_change_blocks`（`src/oplog.rs`）调用；
   - 容器：`InnerStore::flush_some`（`src/state/container_store/inner_store.rs`，`flush` 的那一段，从 cursor 记的槽位往后；已删除的根容器留给 `flush`），由 `ContainerStore::flush_some` 调用。
2. 事务里有未提交的操作时返回 `Busy`，什么也不做：导出会先把它提交掉，把界面上的一次编辑拆成两个变更（前一半没有提交信息）。分离（detached）或浅（shallow）文档直接返回 `Done`：导出对它们走别的路。
3. mergeable 子容器的父边按容器下标记住（`src/state/mergeable.rs` 的 `MergeableEdge`，`DocState::mergeable_edges`）。Loro 每应用一个本地操作都要检查目标容器没有被删（`DocState::is_deleted`），一路往上查每一级父容器还挂着它；对 mergeable 子容器，每一级都要重新解析容器名、算两次 CRC、分配几个字符串。现在每个容器只算一次：父容器下标、键、应有的标记值；之后每一级只查一次父 map 的这个键、比较 8 个字节。条目只取决于容器 ID，而容器下标永远对应同一个 ID（下标从不回收，见 `SharedArena::rollback`），所以不会过期。`get_logical_child_index` / `contains_logical_child` 多了子容器下标这个参数（调用处本来就有）。debug 构建里每次都和原来的解析结果比较。

已经编好的容器或块之后又被改动时，Loro 本来就会把它标回未编码（`get_state_mut`、块的追加），导出时再编一次，和两次导出之间的情况一样；版本向量和 frontiers 两个键仍只在导出时写。所以最后导出的字节和不分步时完全相同。

4. `InnerStore::kv_written`（`src/state/container_store/inner_store.rs`）：kv 存储只有 `flush`、`flush_some`、`decode`、`decode_twice` 会往里写（它是私有字段，别处拿到的都是深拷贝，`decode` 给父容器解析器的共享引用只读）。在第一次写之前它是空的，内存里找不到的容器就是新容器，不必把容器 ID 编码成字节再去 kv 里找；读入工程时每个新容器要找两次（`insert_with_txn` 比较旧值、`get_or_create_mut` 建状态），每次都要分配、编码一个很长的 mergeable 名字。第一次写之后照旧去找。

5. `LoroDoc::export_snapshot_aside()`（`src/loro.rs`）：给别的线程用的快照导出，返回和 `export` 相同的字节，以及它们的版本。持有文档的锁时只编码上次导出以后变了的块和容器（先分步编码过就几乎没有剩下的），记下两个 kv 存储当时的内容；建表、压缩、算校验和（占大部分时间）都在放开锁以后做。事务里有未提交的操作、分离或浅文档返回 `None`，调用者改用 `export`。
   - `src/utils/shared_kv.rs`：`SharedKvStore` 包着原来的 `MemKvStore`。导出借走里面的表（`Arc`）时，新写入的键放在旁边（`recent`），读取先看那里；导出把建好的表放回来（只换一个指针），下一次写入时把旁边的键并进去。没有导出时读写和原来一样，直接落到 `MemKvStore`。
   - 两个 kv 存储（`ChangeStore::external_kv`、`KvWrapper`）改用它；`KvStore` 多了 `share`、`put_exported` 两个有默认实现的方法；`share_all`、`share_change_store`、`ContainerStore::share`、`InnerStore::share` 是一路转过去的。
   - `InnerStore::flush` 对已经编码过的容器不再查它的 ID（没有已删除的根容器时）。

6. `join_updates`（`src/encoding.rs`，只加了函数，编码和解码都没改）：把几份增量（`FastUpdates`）并成一份。增量本来就是一串各自独立的变更块，导入时 Loro 会排序、跳过已有的，所以把块接在一起、重新写文件头和校验和就行。

7. 增量分几份导入（`src/encoding.rs`，只加了函数，编码和解码都没改）。增量（`FastUpdates`）本来就是一串各自独立的变更块：
   - `update_blocks` 检查校验和、列出每块的结尾和操作数（一次导入多少按操作数算，字节数说明不了要多久）；`update_of_blocks` 把其中连续几块包成一份单独的增量（新的文件头和校验和）。按顺序导入全部几份，等于导入原来那份。
   - `update_in_small_blocks` 把每块改写成最多这么多次操作（`write_small_blocks`，`src/oplog/change_store.rs`）。Loro 估计一次 map 写入 3 字节，不管值多大，所以满 4 KiB 才另起一块要约 1400 次操作，导入一块要好几毫秒。改写不需要文档，在后台线程上做；切开变更的办法和 Loro 切超过上限的变更一样。
   - `update_of_snapshot` 把快照里的全部变更写成这样的增量（`write_blocks_of_snapshot`）：快照只能一次导入，文档里已经有大部分内容时改用增量分几次。`known` 已有的块原样写出，不改写、也不去掉。

8. 树的合并不再把后来的操作撤掉重做（`src/diff_calc/tree.rs`、`src/oplog.rs`）。结果不变，只是少做：
   - 原来窗口从两个版本之间第一个操作（任何容器的）开始，窗口里的树操作全部撤掉，再按顺序重做，每个节点都报一次删除、一次新建，上层把它们的属性也重读一遍。现在窗口从第一个不同的树操作开始（`first_op_of_one`）。
   - 导入时（新版本包含旧版本），窗口里没有哪个移动可能成环，就把新操作直接插进去（`ops_to_insert`）：这时每个操作都有效，节点在哪里由关于它的最后一个操作决定，后来的操作不用撤。成环的可能按父节点的全部历史判断，宁可多算；可能成环时照原来的做。
   - `register_only_concurrency` 也认树：树的差别只由它自己在两个版本之间的操作算出，不看从哪里重放，所以两边同时加图层时不必从很早的共同版本重放全部历史。

9. 合并要用的历史表可以提前分几次建（`src/history_cache.rs`、`src/oplog.rs`、`src/oplog/change_store.rs`、`src/diff_calc/tree.rs`、`src/loro.rs`，只加了函数）。`LoroDoc::prepare_to_merge_step` 每次读几个变更块，读完再按顺序执行几百个树操作，和 `ensure_all_caches_exist` 一次建成的表相同；中间来的编辑和导入照常记进去。没建完时有人要用，仍然当场一次建成。由后台线程一次一步地调，每步拿着文档的锁不到一毫秒。

10. `LoroDoc::drop_decoded_step(cursor, max_blocks, max_containers)`（`src/loro.rs`）：全部编码好以后（`flush_for_export_step` 返回 `Done`），分步放掉内存里另外留着的展开形式，要用时再从 kv 存储解码。刚写进去的文档，每个 map、每个操作在内存里都有两份；打开的文档本来就只有编码好的那份。规则和 1、2 一样：每次只做一小段，事务里有未提交的操作时返回 `Busy`。
   - 变更块：`ChangeStore::drop_parsed_some`，把 `Both` 换成 `Bytes`，和 `rollback_arena_in` 里已有的做法相同；每个作者的最后一块不放，下一个变更要接在它后面。
   - 容器：`InnerStore::drop_encoded_some`，只放已编码、之后没改过的 map；树、列表不放（解码一次很贵，数量又少）。`store` 本来就允许缺 kv 里有的条目（已解码值的缓存会淘汰），所以照它的规矩设 `evicted_since_full_load`。

11. 从头到尾读一遍存着的 map（`src/stored.rs`，以及 `src/loro.rs` 的 `LoroDoc::stored_containers`、`src/state/value_decode.rs` 的 `visit_map`、`src/utils/kv_wrapper.rs` 的 `scan_in_steps`、`size`、两层 store 里的 `all_stored`，只加了函数）。`stored_containers` 给出 kv 存储这一刻的一份（共用字节，不复制内容），前提是所有容器都已经编码在里面：刚从快照读入的文档就是这样；有还没编码的改动、有未提交的操作、或者是裁过历史的文档，返回 `None`。`stored::read_map` 直接在字节上读一个 map：它在谁里面（名字里的各级键）、每个键的文字、哪些子 map 还在。里面有列表、别的容器，或者字节读不懂，就报错，由调用的人改用原来的办法。不改文档，也不在文档里留下解码后的东西。

## 为什么

第 11 条：打开工程时要读出每个对象，一个对象在 Loro 里是七八个 map（它自己、属性表、每个属性一个、每个属性的关键帧一个）。原来一个一个按长名字去找，每次都要拼出、登记各级容器的名字，解码后的内容还留在文档里。（前后的时间和内存见 `crates/bae-model/src/sublayer/stored.rs` 和加进来的 PR。）

第 9 条：打开工程后第一次合并别人和自己同时做的修改，要把全部历史读一遍，建出每个属性由谁写、树的操作按什么顺序的表，界面停一下：1000 层的工程 15 毫秒，建好以后 2 毫秒，工程越大停得越久。有别人打开同一个工程时就在后台先建好（`Sublayer::merge_ahead`）。

第 8 条：C 粘贴 300 层以后，B 在粘贴之前做的一点修改才到（三人协作时常有），A 要把 300 层删掉再建一遍，界面停 20 到 30 毫秒。改后（M 系列 Mac，只导入 Loro 文档，改前 → 改后）：1000 层的工程一次改值加一个图层 7.4 → 1.95 毫秒，加 5 个图层 5.2 → 0.34 毫秒，移动一层 4.6 → 0.14 毫秒；3000 层分别是 14.4 → 5.8、6.2 → 0.31、5.4 → 0.19 毫秒。不管怎么插，结果和一次导入全部历史相同：`crates/bae-model/tests/tree_merge.rs`（四个人随机建、移动、删除、改值，随机只收到一部分，每次和重新导入的文档比，并核对事件）。

第 7 条：协作者一次粘贴几百层是一份很大的增量，整份导入要占住界面线程几十毫秒。`bae_model::small_blocks`、`UpdateParts` 用它把增量分到几帧里导入。

第 6 条：`LoroDoc::import_batch` 收到两份以上时先让文档脱离最新状态，全部导入后再切回来。一个文档第一次这样做时要走一遍全部历史，建一份查找表（`init_cache_by_visit_all_change_slow`）：两次各改一个属性的增量，1000 层的工程停约 9 ms，3000 层约 27 ms。并成一份走普通导入，和单独一份增量一样（第一次约 0.7 ms、4 ms）。

第 5 条：第 1 条之后导出仍要拿着锁建表，约 1.5 ms 每 MiB。保存、自动保存都在后台线程导出，拖动中的编辑要等它：审计工程（1040 层）每次 8–9 ms，4K 240 帧的预算是 4.17 ms。改后 0.1–0.2 ms（`apps/bae` 的 `save_stalls`，每毫秒编辑一次，新旧程序交替各 3 轮，每轮 7 次保存）。

第 4 条：同一读入的 CPU 时间再少约 4%（交替 5 对，整轮 30 次读入的 user+sys）。

第 3 条：读入审计工程（1040 层）时，这一检查占读入时间的 14%（其中 CRC 一半）；改后读入从 277–297 ms 降到 233–249 ms（连同 loro-common 第 5 条和 .aep 文字解析的改动，交替 5 对，各 30 次取最小）。

第 1、2 条：

读入 .aep 后第一次导出（保存）要把所有新操作和容器都编码一遍：审计工程（1040 层）约 105 ms。75217288a 让后台线程直接调 `export` 先做掉，但 `export` 全程拿着文档的事务锁、操作日志锁和状态锁，期间界面线程上的编辑要等它：读入后 2 ms 改一个属性，等了 97–102 ms（平时 0.1 ms）。

分步以后（`Sublayer::encode_ahead`：每步 1 个变更块或 256 个容器，步间停 50 µs，让等锁的线程先拿到），每步拿锁 0.2–0.9 ms；读入后 250 ms 内每 2 ms 改一次属性，最慢的一次 0.33–0.62 ms。后台约 75 ms 做完，之后第一次保存约 30 ms（只剩两个 kv 存储建表），不预先编码时约 105 ms。

这个接口不改变任何行为，也可以提给上游 loro（loro-dev/loro 的 `crates/loro-internal`）。

## 怎么确认字节不变

`crates/bae-model/tests/loro_bytes.rs`：

- `encoding_ahead_in_steps_changes_no_bytes`：每次提交后编一部分（cursor 跨过后面的编辑继续用）、编完以后再改已经编过的 map、删一个子 map、加一个新的，导出的快照和更新与从不分步的同一串编辑逐字节相同；导出过一次再分步编、再导出，仍然相同。
- `encoding_ahead_waits_for_open_edits`：有未提交的操作时返回 `Busy`，之后提交，两次插入仍在同一个变更里。
- `a_snapshot_written_aside_has_the_same_bytes`、`a_snapshot_is_not_written_aside_of_an_open_edit`、`snapshots_written_aside_of_edits_on_another_thread`：放开锁写的快照和 `export` 逐字节相同，之后的编辑和导出也一样；有未提交的操作时不写；另一个线程不停编辑时，每份快照都是某一刻的完整文档。`SharedKvStore` 自己的测试在它的文件里（下面的整套测试会跑到）。
- `vendored_loro_writes_the_bytes_of_upstream`：与 crates.io 原版算出的哈希比较（见 `vendor/loro-common/BAE-PATCH.md`）。

第 3–5 条不改变任何结果：第 3 条在 debug 构建里每次查边都和原来的解析结果比较（不同就 panic）。三条都用 crates.io 上 loro-internal 1.18.0 自带的全部测试跑过一遍（542 个单元测试和 `tests/` 下的集成测试，含 mergeable 容器的删除、换类型、重新激活、checkout、导入），全部通过。跑法：把本目录和 `vendor/loro-common` 拷到仓库外的一个新工作区（根 `Cargo.toml` 里 `[patch.crates-io] loro-common = { path = … }`，带上仓库的 `rust-toolchain.toml` 和 `Cargo.lock`），换回注册表里原版的 `Cargo.toml` 并拷回 `tests/`，给测试用的 `dev_utils`（loro 仓库内部的 crate）写个桩（`ByteSize`、`setup_test_log`、`get_mem_usage`），然后 `cargo test -p loro-internal --features counter --lib --tests`。

## 以后升级 Loro 怎么办

1. 先看上游是否已经有分步或不阻塞编辑的导出（或者 `export` 不再长时间持锁）；有的话删掉这份拷贝、根 `Cargo.toml` 里的 `loro-internal` 补丁行和工作区依赖、`crates/bae-model/Cargo.toml` 里对 `loro-internal` 的依赖，`Sublayer::encode_ahead` 和 `export_in_steps` 改用上游的办法。
2. 否则把新版本的 loro-internal 从 `~/.cargo/registry/src/*/loro-internal-<版本>` 拷过来替换本目录（同样只要上面列的文件，`Cargo.toml` 删掉测试、示例、基准目标），照 `BAE patch` 注释重新加上这几个函数，保留本文件，跑上面的测试。
