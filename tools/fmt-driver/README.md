# FMT 驱动（只在 test/fmt-win 分支上，测试用，不合并）

`bae.test.fmtdriver` 是一个没有窗口的 CEP 扩展（Custom，随启动运行），照 FMT 面板的方式调用 `FelixMotionToolboxCEP.invoke`：对 36 个效果的 65 个动作，各建一个合适的测试场景再运行，然后读写关键帧曲线、验收、资产、缺失字体，每一步写一行 `FMTD …` 到 BAE 的日志。

用法：
1. FMT 已装好（`%APPDATA%\Adobe\CEP\extensions\com.felix.motiontoolbox`），PlayerDebugMode 为 1。
2. 把 `bae.test.fmtdriver` 整个文件夹复制到 `%APPDATA%\Adobe\CEP\extensions\`。
3. 启动 BAE（不设 BAE_HOME），`--log info`，等日志出现 `FMTD … done`。两个引擎各跑一次：不设 `BAE_SCRIPT_ENGINE`（默认的原生 ExtendScript 引擎）和 `BAE_SCRIPT_ENGINE=quickjs`。
   跑完后 driver 调 `app.project.close(CloseOptions.DO_NOT_SAVE_CHANGES)` 和 `app.quit()` 退出 BAE。BAE 还没有 `Project.close` 时，退出前会问是否保存测试工程，点“不保存”。
4. 用完删掉这个文件夹（它每次启动都会建一批测试合成）。

日志里 `run <效果>/<动作> on <场景> ok|FAIL <消息>`；FMT 自带的 Windows 原生效果（glyph-flow 等）在没有 bae-aex-runner 支持前会报 unknown effect。

## macOS

`mac/fmt-drive.sh <bae> <felix-motion-toolbox 检出> <工作目录> [native|quickjs]`：用 `mac/build-fmt.py`（照 FMT 的 tools/Build.ps1 的 CEP 部分，不含原生效果和 Windows 程序）把 FMT 构建到 `<工作目录>/home`（BAE_HOME），装上 driver，跑完打印通过数和失败项。脚本放在仓库里，因为临时目录会被清理。
