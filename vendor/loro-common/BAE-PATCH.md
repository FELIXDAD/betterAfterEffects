# vendor/loro-common：为什么有这份拷贝

这里是 crates.io 上的 loro-common 1.18.0（loro 1.18.0 用的那个版本），通过根 `Cargo.toml` 的 `[patch.crates-io]` 替换掉注册表里的 loro-common。loro、loro-internal 等其余 crate 仍然从 crates.io 来。许可证（MIT）见同目录的 `LICENSE`。

## 改了什么

只改了 `src/lib.rs`（和 `src/internal_string.rs` 里一个取驻留地址的小函数）里 mergeable 子容器（`LoroMap::ensure_mergeable_map` 等）用到的几个内部函数，每处都有 `BAE patch` 注释。结果、编码、快照和更新的字节都不变：

1. `crc32`：同一个 CRC-32（反射、多项式 0xedb88320），从逐位计算改成查 256 项的表逐字节计算（表在编译期生成）。值完全相同，步数约为原来的八分之一。它用在 `mergeable_marker_crc24`：每写一个 mergeable 子容器的标记、每次读或检查一个标记（`parse_mergeable_marker`，Loro 应用每个本地操作时都会走到）都算一遍。
2. `find_first_mergeable_separator`、`find_last_mergeable_separator`、`mergeable_ancestor_name_bytes`、`validate_mergeable_root_base_parent`、`validate_mergeable_key_path`：原来用 `char_indices()`/`chars()` 逐个解码 UTF-8 字符找 `\` 和 `>`（以及 `/`、`\0`），现在逐字节找。这些字符都是 ASCII，UTF-8 的多字节字符里不会出现 ASCII 字节，所以找到的位置和判断结果完全相同；反斜杠后面跟多字节字符的情况两种写法都拒绝。

3. `pub use logging::log::*;` 前加了 `#[allow(unused_imports)]`：不开 `logging` 特性时它什么也不导出（宏在 crate 根导出），从 crates.io 编译时警告被屏蔽，作为路径依赖编译就会显示出来。

4. 按名字记忆的结果（`mod memo` 和四个 `thread_local!` 表）：Loro 每应用一个操作都要把各级 mergeable 祖先的容器名重新解析、校验一遍，名字随嵌套层数变长。超过 7 字节的名字在 loro-common 里是全局驻留的（`InternalString` 的 `get_or_init_internalized_string`），相同内容共用一个 `Arc`，所以按它的地址查表；表项里留着名字的一个克隆，表项在时这个地址不会被别的字符串用。表满 16384 项就清空。记的是：`ContainerID::parse_mergeable` 的 `(parent, key)`、`can_be_mergeable_parent`、名字是否通过 `validate_mergeable_payload`（`is_mergeable` 和 `mergeable_payload_for_parent` 用）、以及 `mergeable_marker_crc24` 里 CRC 寄存器在“域名 + 父容器”这一段之后的值（CRC 是逐字节递推的，之后只算短的键和类型，结果完全相同）。这些都是纯函数的结果，只省重复计算。

5. `ContainerID::new_mergeable` 造出新名字时顺手把第 4 条里的两项记下：新名字的载荷就是父容器的载荷（或父容器的基段）加一个转义过的键，所以它有效当且仅当父容器能当 mergeable 父容器（`can_be_mergeable_parent`，按父容器名记忆），解析回来就是 `(parent, key)`。读入工程时几乎每个名字都是刚造出来的，原来第一次用时要整段校验、解析一遍（还要 `format!` 父容器名并驻留）。debug 构建里每次都和真正校验、解析的结果比较。

6. 两个新函数，给 loro-internal 直接读存着的 map 用（`vendor/loro-internal/BAE-PATCH.md` 第 11 条）：`mergeable_map_path` 从名字里读出最外层的容器和一路上的键，不造中间各级的 `ContainerID`；`LiveMaps` 判断父 map 里的一个标记是不是一个还在的子 map，和 `parse_mergeable_marker` 的结论相同，父容器的那段 CRC 只算一次。`mergeable_marker_crc24` 的最后几步挪成了两边共用的 `marker_digest`，值不变。

另外加了一个单元测试 `crc32_table_matches_bitwise`（本目录不在工作区里，CI 不跑它；跑法：把本目录拷到仓库外，在拷贝的 `Cargo.toml` 的 `[dependencies.serde]` 加上 `features = ["derive"]`（工作区里由别的 crate 打开），再 `cargo test --lib crc32`）。

## 为什么

导入 .aep 的时间八成花在写 Loro，其中一大半在 mergeable 标记的簿记上：审计工程（1040 层）一次导入里 `mergeable_marker_crc24` 占 25%，`parse_mergeable_marker`、`validate_mergeable_payload`、`mergeable_ancestor_name_bytes` 合计再占三成多。平时编辑属性也走同一条路。Loro 1.19–1.21 的发布说明里 mergeable 容器只有正确性修复，没有这方面的改进。

这些改动不改变任何行为，可以原样提给上游 loro（loro-dev/loro 的 `crates/loro-common/src/lib.rs` 和 `internal_string.rs`；上游也可以把第 4 条换成在 loro-internal 里按 `ContainerIdx` 缓存，效果相同）。

## 怎么确认字节不变

`crates/bae-model/tests/loro_bytes.rs`：一串固定的编辑（嵌套的 mergeable map，键里有 `>`、`/`、`\`、中文）导出的快照和更新，与用 crates.io 原版 loro-common 1.18.0 算出的 blake3 哈希逐字比较，再导入回来比较内容。

## 以后升级 Loro 怎么办

1. 先看上游的 `crates/loro-common/src/lib.rs` 是否已经用查表的 CRC 和逐字节扫描（或做了更好的事）；如果是，删掉这份拷贝和根 `Cargo.toml` 里的 `loro-common` 补丁行即可。
2. 否则把新版本的 loro-common 从 `~/.cargo/registry/src/*/loro-common-<版本>` 整个拷过来替换本目录，对新的 `src/lib.rs` 做同样的改动（照着上面列的函数和 `BAE patch` 注释），保留本文件。
3. 用新版本的 loro 重新生成 `crates/bae-model/tests/loro_bytes.rs` 里的两个哈希（先在没打补丁时跑一次，记下哈希，再打补丁，测试必须仍然通过），再量一次 .aep 导入时间。
