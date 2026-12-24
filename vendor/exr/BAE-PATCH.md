# vendor/exr：为什么有这份拷贝

这里是 crates.io 上的 exr 1.74.3，通过根 `Cargo.toml` 的 `[patch.crates-io]` 替换掉注册表里的 exr。许可证（BSD-3-Clause）见同目录的 `LICENSE.md`。

## 改了什么

只有 `src/compression/b44/`，都有 `BAE patch` 注释：

- `table.rs`：B44 压缩用的指数表和对数表，每张 65536 个数。原来是写死的数字，在程序里占 256 KB；现在第一次遇到“按对数存”的 B44 通道时，照 OpenEXR 的 `b44ExpLogTable.cpp` 算出来，约一毫秒，结果逐个相同。源文件也从 1.1 MB 变成 1 KB。
- `mod.rs`：查表的两个函数先取一次表，再查 16 个数。

`Cargo.toml` 去掉了例子、基准、测试和只有它们用的依赖；`examples`、`benches`、`tests` 没有拷过来。其余文件和 crates.io 上的一字不差。

## 怎么验证

`crates/bae-media/tests/images.rs` 的 `b44_goes_through_the_tables_of_openexr`：把所有正的半精度数写成 B44 再读回来，压缩后的字节和读回的数，和用原来那两张表时一样。

## 以后升级

把新版本整个拷过来，照上面改 `table.rs` 和 `mod.rs`；上游自己改成现算以后，删掉这份拷贝和根 `Cargo.toml` 里的两处。
