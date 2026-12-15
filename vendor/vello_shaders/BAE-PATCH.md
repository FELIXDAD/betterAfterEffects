# vendor/vello_shaders：为什么有这份拷贝

这里是 crates.io 上的 vello_shaders 0.12.0（vello 0.12.0 用的那个版本），通过根 `Cargo.toml` 的 `[patch.crates-io]` 替换掉注册表里的 vello_shaders。vello、vello_encoding 等其余 crate 仍然从 crates.io 来。许可证（MIT 或 Apache-2.0）见同目录的 `LICENSE-MIT` 和 `LICENSE-APACHE`。

## 改了什么

只改了 `shader/fine.wgsl` 的 `fill_path`（面积抗锯齿，BAE 用的 `AaConfig::Area`），两处，都有 `BAE patch` 注释：

1. 每个像素的覆盖面积原来用 `f32` 按片段顺序累加（`area[i] += a * dy`、`area[i] += y_edge`），现在把每一项乘 65536 四舍五入成 `i32` 再累加，最后除回去（常量 `AREA_ONE`）。
2. 竖直（宽度 < 1e-3 像素）的片段：原公式 `(b + 0.5 * (d * d - c * c) - xmin) / (xmax - xmin)` 是两个几乎相等的数相减再除以约 1e-6，误差可达百分之几，而且随编译器怎么排浮点运算而变（加上第 1 处改动后同一份源码编出来的结果就和原来不同，竖直边差到 59/255）。现在直接用它的极限 `1 - clamp(x - i, 0, 1)`（x 取片段两端的中点），是精确值。

其余文件和 crates.io 上的一字不差。

## 为什么

同一个场景渲染两次，像素不一样。原因：一个瓦片里的片段由 `path_count.wgsl` 用 `atomicAdd` 分配位置，每次运行顺序不同；浮点加法换了顺序，结果的末几位就不同。Vello 输出的是直通 alpha 的 8 位颜色，低 alpha 的边缘像素颜色被放大，表现为同一输入两次渲染差到 30/255（按预乘算 ≤ 1.5 级，alpha 不变）。这会让逐像素对比、测试和按内容缓存都不可靠。整数加法和顺序无关，改成定点以后结果每次相同。

精度：每一项的舍入误差 ≤ 1/131072，一个像素几百个片段也远小于 1/255。范围：`i32` 能表示的环绕数到 ±32767，远超实际。

## 以后升级 Vello 怎么办

1. 先看上游是否已经让 `fill_path` 与片段顺序无关（例如改用整数累加或对片段排序）；如果是，删掉这份拷贝和根 `Cargo.toml` 里的 `vello_shaders` 补丁行即可。
2. 否则把新版本的 vello_shaders 从 `~/.cargo/registry/src/*/vello_shaders-<版本>` 整个拷过来替换本目录，再对新的 `shader/fine.wgsl` 的 `fill_path` 做同样的两处改动（初值 `fill.backdrop * 65536`，两处 `+=` 改成 `i32(round(... * AREA_ONE))`，结尾除以 `AREA_ONE`；`a` 在 `xmax0 - xmin0 < 1e-3` 时取 `1 - clamp(0.5 * (xmin0 + xmax0) - i_f, 0, 1)`），保留本文件。
3. 验证：`crates/bae-vector/tests/gpu.rs` 的 `vertical_edges_cover_their_pixel_exactly` 和 `renders_are_deterministic` 通过（未打补丁的 0.12.0 两个都不过）；再对比矢量渲染耗时没有变慢。
