# tools/

构建辅助工具与配置：

- `size-budget/budget.toml`：release 体积预算，`cargo xtask size` 和 CI 用它检查。
- `dep-probe/`：编译期检查 wgpu / vello / egui-wgpu / parley 是否共用同一套版本（不进入发布产物）。
- `crash/symbolize.py`：给崩溃报告的调用栈标上函数名和源码行。release 程序不带符号，报告里每一帧记成“模块+偏移”，并写明构建所用的提交（`build:`）。脚本用 `gh` 下载这个提交在 CI full 里留下的 `bae-symbols-<target>` 工件（macOS 是 `bae.dSYM`，Windows 是 `bae.pdb` 加 `bae.exe`，不进安装包，保留 90 天），再用 `llvm-symbolizer` 还原。本机构建的程序用 `--symbols target/release`。用法：`python3 tools/crash/symbolize.py <崩溃报告>`。
