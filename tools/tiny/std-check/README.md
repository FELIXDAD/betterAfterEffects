# 自编标准库的补丁怎么查

`std.patch` 改了稳定排序、哈希表扩容和 BTreeMap 的增删。这个小程序拿它们和最笨的写法对照（插入排序、排好的列表），再量几个速度。

```sh
cargo run --release                                    # 标准的库
# 打了补丁的库：先把工具链的 lib/rustlib/src/rust 拷一份，patch -p1 < std.patch，做成一套工具链，再
RUSTC_BOOTSTRAP=1 cargo run --release --target <平台> -Zbuild-std=std,panic_abort
```
