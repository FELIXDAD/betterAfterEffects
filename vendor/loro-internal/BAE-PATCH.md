# vendor/loro-internal：为什么有这份拷贝

这里是 crates.io 上的 loro-internal 1.18.0（loro 1.18.0 用的那个版本），通过根 `Cargo.toml` 的 `[patch.crates-io]` 替换掉注册表里的 loro-internal。只拷了编译要用的部分：`src/`、`Cargo.toml`（删掉了 `[[example]]`、`[[test]]`、`[[bench]]` 目标，它们的文件没拷；`Cargo.toml.orig` 是原样）、`README.md`、`Encoding.md`、`VERSION`。`src/` 下写给 Loro 开发者的 `AGENTS.md`、`CLAUDE.md` 没拷。许可证（MIT）见同目录的 `LICENSE`（与 loro-common 相同）。

## 改了什么

每处都有 `BAE patch` 注释：

1. `LoroDoc::flush_for_export_step(cursor, max_blocks, max_containers)`（`src/loro.rs`），以及记位置的 `ExportFlushCursor`、表示结果的 `ExportFlushStep`（`More` / `Busy` / `Done`）。每次调用只把不超过 `max_blocks` 个变更块、或（变更块都编完以后）不超过 `max_containers` 个容器编码进文档的 kv 存储，然后放开文档的锁。做的就是快照导出开头那两段：
   - 变更块：`ChangeStore::flush_some`（`src/oplog/change_store.rs`，`flush_and_compact` 里循环的那一段，从 cursor 记的块往后），由 `OpLog::flush_change_blocks`（`src/oplog.rs`）调用；
   - 容器：`InnerStore::flush_some`（`src/state/container_store/inner_store.rs`，`flush` 的那一段，从 cursor 记的槽位往后；已删除的根容器留给 `flush`），由 `ContainerStore::flush_some` 调用。
2. 事务里有未提交的操作时返回 `Busy`，什么也不做：导出会先把它提交掉，把界面上的一次编辑拆成两个变更（前一半没有提交信息）。分离（detached）或浅（shallow）文档直接返回 `Done`：导出对它们走别的路。
3. `LoroDoc::export_updates_in_range_if_idle(spans)`（`src/loro.rs`）：和 `export(ExportMode::updates_in_range(spans))` 导出同样的字节，但不提交未提交的事务，事务里有操作时返回 `None`。回放的后台副本（`crates/bae-ui-motion/src/preview_snapshot.rs` 的 `copy_up_to`）用它一段一段（每段 8192 个操作）从活文档复制，不再在活文档上做整份状态导出：读入 1040 层的 .aep 后，界面上第一次编辑从等 460–590 ms 变成 26–56 ms 就完成，回放恢复工程的时间不变（约 0.85–1 s，都在后台）。

已经编好的容器或块之后又被改动时，Loro 本来就会把它标回未编码（`get_state_mut`、块的追加），导出时再编一次，和两次导出之间的情况一样；版本向量和 frontiers 两个键仍只在导出时写。所以最后导出的字节和不分步时完全相同。

## 为什么

读入 .aep 后第一次导出（保存）要把所有新操作和容器都编码一遍：审计工程（1040 层）约 105 ms。75217288a 让后台线程直接调 `export` 先做掉，但 `export` 全程拿着文档的事务锁、操作日志锁和状态锁，期间界面线程上的编辑要等它：读入后 2 ms 改一个属性，等了 97–102 ms（平时 0.1 ms）。

分步以后（`Sublayer::encode_ahead`：每步 1 个变更块或 256 个容器，步间停 50 µs，让等锁的线程先拿到），每步拿锁 0.2–0.9 ms；读入后 250 ms 内每 2 ms 改一次属性，最慢的一次 0.33–0.62 ms。后台约 75 ms 做完，之后第一次保存约 30 ms（只剩两个 kv 存储建表），不预先编码时约 105 ms。

这两个接口不改变任何行为，也可以提给上游 loro（loro-dev/loro 的 `crates/loro-internal`）。

## 怎么确认字节不变

`crates/bae-model/tests/loro_bytes.rs`：

- `encoding_ahead_in_steps_changes_no_bytes`：每次提交后编一部分（cursor 跨过后面的编辑继续用）、编完以后再改已经编过的 map、删一个子 map、加一个新的，导出的快照和更新与从不分步的同一串编辑逐字节相同；导出过一次再分步编、再导出，仍然相同。
- `encoding_ahead_waits_for_open_edits`：有未提交的操作时返回 `Busy`，之后提交，两次插入仍在同一个变更里。
- `vendored_loro_writes_the_bytes_of_upstream`：与 crates.io 原版算出的哈希比较（见 `vendor/loro-common/BAE-PATCH.md`）。

## 以后升级 Loro 怎么办

1. 先看上游是否已经有分步或不阻塞编辑的导出（或者 `export` 不再长时间持锁）；有的话删掉这份拷贝、根 `Cargo.toml` 里的 `loro-internal` 补丁行和工作区依赖、`crates/bae-model/Cargo.toml` 里对 `loro-internal` 的依赖，`Sublayer::encode_ahead` 改用上游的办法。
2. 否则把新版本的 loro-internal 从 `~/.cargo/registry/src/*/loro-internal-<版本>` 拷过来替换本目录（同样只要上面列的文件，`Cargo.toml` 删掉测试、示例、基准目标），照 `BAE patch` 注释重新加上这几个函数，保留本文件，跑上面的测试。
