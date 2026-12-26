# apps/

可执行程序。`apps/bae`、`apps/bai`、`apps/bpr` 是三个桌面程序的入口，各只写自己叫什么、装哪些模块（外壳在 `crates/bae-shell`，见 `docs/spec/app-shell.md`）。每个子目录是一个 Cargo crate，会被 `apps/*` 通配自动加入工作区。
