# 通道与 AE 26 的像素对照

## 已有效果

| AE matchName | 名称 | 实现 |
|---|---|---|
| `ADBE Invert` | 反转 | 声明式像素 |
| `ADBE Minimax` | 最小/最大 | Rust |
| `ADBE Set Matte3` | 设置遮罩 | Rust |
| `ADBE Shift Channels` | 转换通道 | 声明式像素 |

`cases-controls-channel.json` 的 39 个用例由一次 `aectl run` 批量生成。AE 的启动提示框由 `aectl` 恢复后，批次正常完成。输入采用不透明色块与羽化 alpha 圆盘，PNG 输出是 8 bpc。对照按预乘 RGBA 比较，使用每像素四通道中的最大差，再计算整图平均。

| 效果 | 最大差 / 平均差（8 位色阶） | 观察 |
|---|---:|---|
| Invert | ≤1 / ≤0.775 | HLS 色相按半圈镜像，反转饱和度后限制最大色度，整数项目在混合前截断反转结果。 |
| Shift Channels | ≤1 / ≤0.012 | 饱和度取 RGB 极差乘以同亮度可用的最大色度。 |
| Set Matte | ≤1 / ≤0.033 | AE 用例取自身源，另有 GPU 测试覆盖隐藏图层作为源、居中和半分辨率。 |
| Minimax | 0 / 0 | 测试覆盖最小、最大、先最小再最大，以及透明边缘。 |

Invert Alpha、Shift Channels 和 Set Matte 在 AE 中会重新显露直通素材全透明像素的 RGB。声明式像素效果可通过 `bae_input_straight` 从源纹理读取该值，已经预乘且丢失 RGB 的输入仍只能使用可恢复的信息。

重跑该批次时设置独立工作目录。用 `aectl lock --` 包住整批 AE 操作，由工具获取和释放共享锁。

```sh
export BAE_07_ROOT=/private/tmp/bae-controls-channel-ae
export BAE_07_CASES="$PWD/crates/bae-effects/tests/ae/cases-controls-channel.json"
cargo run -p bae-effects --example ae_compare -- prepare
cat > "$BAE_07_ROOT/run.jsx" <<EOF_JS
var BAE_07_ROOT = "$BAE_07_ROOT";
\$.evalFile("$PWD/crates/bae-effects/tests/ae/render_cases.jsx");
EOF_JS
tools/ae/aectl lock -- tools/ae/aectl run "$BAE_07_ROOT/run.jsx"
cargo run -p bae-effects --example ae_compare -- compare
cargo run -p bae-effects --example ae_compare -- golden
```

## 工作流进度

2026-11-24，`effects/controls-channel` 完成通道效果，与表达式控制、颜色校正和遮罩一起生成 39 个 AE 26.2.1 用例。Set Matte 支持当前帧的源阶段图层取样，界面上的源阶段切换由效果控件工作流接入。

## 图层与蒙版输入复测

`cases-input-layers.json` 包含设置遮罩、渐变擦除、置换图、复合模糊、纹理化和填充的 29 张 AE 26 对照图。主批次和追加探针均通过 `aectl lock --` 运行，退出码为 0。可在[公共流程](../README.md)的 `prepare` 命令中设置 `BAE_07_CASES=crates/bae-effects/tests/ae/cases-input-layers.json` 重跑。

设置遮罩的 Alpha、明亮度和反转用例最大差为 1/255，最差平均差为 0.150/255。输入阶段菜单提供源、蒙版、效果和蒙版。此菜单使用宿主的辅助参数，原有 AE 参数 ID 和 matchName 保持一致。GPU 图测试覆盖隐藏图层的三个阶段、图层尺寸不等及半分辨率。

## 两个图层混合的效果（2026-12-24）

`cases-channel.json` 有 254 个用例，AE 26.2.1 一次画完：算术 20、混合 16、计算 60、通道合成器 39、复合运算 40、设置通道 19、移除颜色遮罩 8、CC Composite 52。每一个菜单项都有。两张输入图（`swatches`、`swatches-b`）各是 512 个 8×8 的色块，同一位置的两块组成一对：前 192 对都不透明，接着 96 对只有本图层半透明，96 对只有另一个图层半透明，最后 128 对都半透明；每第四对只用 0、64、128、255 四个值。`swatches-small` 是 96×48，用来看图层大小不同时怎么放。

| 效果 | 最大差 / 平均差（8 位色阶） |
|---|---:|
| 算术 | 1 / 0.10 |
| 混合 | 1 / 0.42 |
| 计算 | 3 / 0.79，“饱和度”有 5 对颜色差 3–9 |
| 通道合成器 | 1 / 0.24 |
| 复合运算 | 2 / 0.54 |
| 设置通道 | 1 / 0.25 |
| 移除颜色遮罩 | 1 / 0.15 |
| CC Composite | 3 / 0.78，“Saturation”有 5 对颜色差 3–9 |

重跑：`BAE_07_ROOT=<目录> BAE_07_CASES=crates/bae-effects/tests/ae/cases-channel.json cargo run -p bae-effects --example ae_compare -- prepare`，后面和上面一样。
