# vendor/vello_common：为什么有这份拷贝

这里是 crates.io 上的 vello_common 0.1.0（vello_cpu 0.1.0 用的那个版本），通过根 `Cargo.toml` 的 `[patch.crates-io]` 替换掉注册表里的 vello_common。vello_cpu 等其余 crate 仍然从 crates.io 来。许可证（MIT 或 Apache-2.0）见同目录的 `LICENSE-MIT` 和 `LICENSE-APACHE`。拷了 `src/`、`assets/`（`src/probe.rs` 编译时要读）、`Cargo.toml`（原样）、`Cargo.toml.orig`、`README.md`。

## 改了什么

只改了 `src/flatten.rs` 的一个常量（有 `BAE patch` 注释）：曲线展平的容差 `SQRT_TOL` 从 0.5（容差 0.25 像素）改成 √0.02（容差 0.02 像素），和 `vendor/vello_shaders` 的 `FLATTEN_TOL` 一样。`TOL`、`TOL_2` 和用到它们的地方都从它推出来。

## 为什么

折线是凸曲线的弦，在曲线里面，填充形状平均往里缩约 2/3 个容差：0.25 时 40 像素的圆面积 1236（精确 1257，After Effects 1260）。GPU 路径（Vello）已经改成 0.02；CPU 路径（vello_cpu：没有可用 GPU 的 Windows 上的后备、文字编辑预览）不改的话边缘就和 GPU 路径差 0.17 像素，`crates/bae-vector/tests/cpu.rs` 的 `cpu_backend_matches_vello_on_hardware_adapters` 也不过（1.05% 的纹素差超过 0.1）。

## 以后升级怎么办

1. 先看上游 vello_common 的容差是否已经可以配置或足够小；如果是，删掉这份拷贝和根 `Cargo.toml` 里的 `vello_common` 补丁行，在 BAE 里设成 0.02。
2. 否则把新版本从 `~/.cargo/registry/src/*/vello_common-<版本>` 拷过来替换本目录（同样的文件），把 `SQRT_TOL` 改成 √0.02，保留本文件，跑 `cargo test -p bae-vector`。
