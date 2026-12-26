# vendor/serde 和 vendor/serde_derive：为什么有这两份拷贝

crates.io 上的 serde、serde_derive 1.0.229，通过根 `Cargo.toml` 的 `[patch.crates-io]` 替换。许可证（MIT 或 Apache-2.0）在各自目录里。只有无头版（`headless` 分支）用。

## 改了什么

`#[derive(Deserialize, Serialize)]` 原来给每个结构体、每种输入各展开一套循环：认字段名、查重复、逐个读、补缺的、报错。现在生成的是一张表（名字、位置、缺了怎么办、怎么丢弃），循环只有一份，在 `src/private/small.rs`，每种输入编一次。

- `serde_derive/src/de/struct_.rs` 的 `deserialize_small`：结构体和枚举里带名字的字段。
- `serde_derive/src/de/identifier.rs`：字段名、枚举值名由同一个 `Key` 认，返回第几个；枚举里的值按顺序排，直接换过去。
- `serde_derive/src/ser.rs` 的 `serialize_struct_small`：写结构体。

照原来的办法展开的（表里不做）：带泛型或生命周期的类型、`flatten`、`with` / `deserialize_with` / `serialize_with`、`remote`、`repr(packed)`、超过 256 个字段、一个字段也不读的。

读的顺序、先报哪个错、每一条报错文字都和原来一样。对照程序在 `tools/tiny/serde-check`：同样的 15 个类型，原版和补丁版各编一份，对几万份随机输入（对的、改坏的、截断的、重复键的）比读出来的值、报错文字、写出来的内容，还查内存有没有漏放。

已知的代价：读 JSON 慢 6% 到 13%（每个字段多一次函数指针调用），写一样快。
