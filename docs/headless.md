# 无头版（`bae-cli`）

没有窗口的 BAE，只给 agent 用。在 `headless` 分支上长期维护，不进 `dev`。`dev` 每发一版，就把它并进来一次。

## 里面有什么

- MCP（标准输入输出），和 `bae mcp` 一样，`--attach` 也在。
- 命令行 `render`、`pack`、`export-json`、`plugin`、`gpu-info`，参数和 `bae` 完全一样。
- 打开和存 `.bae`、`.baez`、`.aep`，所有能读的素材，表达式、脚本、文字、形状、三维、全部效果，AE 插件（插件助手 `bae-aex-runner` 一起带着）。

没有窗口、面板、菜单、快捷键、CEP 面板、版本历史和协作的界面。

## 和 `dev` 不一样的地方

这张表要一直短。每次并 `dev` 都照它检查一遍。

| 哪里 | 是什么 | 为什么不进 `dev` |
| --- | --- | --- |
| `apps/bae/src/cli_main.rs`、`apps/bae/Cargo.toml` 的第二个程序 | 第 1 步的最小程序，和 `bae` 共用源文件 | 临时的，第 2 步搬完换成 `apps/bae-cli` |
| `bae_ui_motion::WindowlessModule` | 只登记脚本服务和效果目录，不登记面板 | 同上 |
| `.github/workflows/headless.yml`、`tools/headless/` | 在 GitHub 上按发布的编法编两个程序，打包、比较 | 只有这条分支用 |
| `tools/tiny/`、`docs/experiments/tiny/` | 体积实验留下的对比工具和记录 | 同上 |

## 量体积

改一下 `tools/headless/measure.txt` 再推上去，GitHub 就在 Mac 和 Windows 上各编一次完整版和无头版，结果放到分支 `tmp/headless-<提交>`。源代码行数用 `python3 tools/headless/lines.py`。
