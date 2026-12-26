# 无头版（`bae-cli`）

没有窗口的 BAE，只给 agent 用。在 `headless` 分支上长期维护，不进 `dev`。`dev` 每发一版，就把它并进来一次。

## 里面有什么

- MCP（标准输入输出），和 `bae mcp` 一样，`--attach` 也在。
- 命令行 `render`、`pack`、`export-json`、`plugin`、`gpu-info`，参数和 `bae` 完全一样。
- 打开和存 `.bae`、`.baez`、`.aep`，所有能读的素材，表达式、脚本、文字、形状、三维、全部效果，AE 插件（插件助手 `bae-aex-runner` 一起带着）。

没有窗口、面板、菜单、快捷键、CEP 面板、版本历史和协作的界面。

包里带的那一页说明是 [headless/README.md](headless/README.md)，里面的每条命令都要真的跑过。

## 和 `dev` 不一样的地方

这张表要一直短。每次并 `dev` 都照它检查一遍。

| 哪里 | 是什么 | 为什么不进 `dev` |
| --- | --- | --- |
| `apps/bae/src/cli_main.rs`、`apps/bae/Cargo.toml` 的第二个程序 | 第 1 步的最小程序，和 `bae` 共用源文件 | 临时的，第 2 步搬完换成 `apps/bae-cli` |
| `bae_ui_motion::WindowlessModule` | 只登记脚本服务和效果目录，不登记面板 | 同上 |
| `vendor/serde`、`vendor/serde_derive`、`Cargo.toml` 的两行 | 结构体读写改成一张表加一份循环。程序小 1.8%，插件助手小 8.8%；打开大工程、连着一百次命令、渲染都量不出差别 | 要自己维护两个第三方库，完整版不值得 |
| `.github/workflows/headless.yml`、`headless-try.yml`、`tools/headless/` | 在 GitHub 上按发布的编法编两个程序，打包、比较 | 只有这条分支用 |
| `tools/tiny/`、`docs/experiments/tiny/` | 体积实验留下的对比工具和记录 | 同上 |

## 体积，每一步

Mac（arm64），GitHub 机器，发布编法。1 MB 是一百万字节，“下载”是两个程序各自压成 zip 后相加。

| 做了什么 | 程序 | 机器码 | 插件助手 | 下载 | 代价 |
| --- | ---: | ---: | ---: | ---: | --- |
| 完整版 | 43.5 | 37.2 | 2.6 | 23.6 | |
| 去掉界面 | 30.9 | 26.0 | 2.6 | 17.0 | 没有窗口 |
| 热函数留最快，其余按最小体积编 | 21.4 | 16.4 | 1.7 | 13.5 | 热函数清单（`tools/tiny/hot.txt`）要跟着版本重新取样，漏了的会变慢 |
| 改过的 serde，自己编标准库 | 20.9 | 15.8 | 1.5 | 12.9 | 多维护两个库；标准库这半步约 0.5%，要开 Rust 的非正式开关 |

## 发布前的检查

- **和完整版做得一样**：`python3 tools/tiny/compare.py --live <bae> <bae-cli>`，没有差别就返回 0。比命令行、MCP 工具、脚本接口、效果，再让两边各做 172 件 agent 常做的事（`tools/tiny/same.py`）。
- **不变慢**：`python3 tools/headless/speed.py <没瘦的 bae-cli> <瘦过的 bae-cli>`，每样三遍，轮流跑，只看最好的一遍。没瘦的每轮多跑一份当对照；慢了超过 3%，又超过它自己和自己的差别，就算不过，返回 1。先确认机器空着。
- **热函数清单没过时**：`tools/headless/hot.txt` 列出要保持最快的函数，其余按最小体积编。编的时候逐个核对名字，哪样活儿有 1% 以上的时间落在已经不存在的函数上，就停下来报错。重新生成是一条命令，在没人测量的 Mac 上约两分钟：`python3 tools/headless/sample.py <没瘦的 bae-cli> <它的 symbols.tsv.gz> --write`。`build.sh` 加上 `fresh` 会先编没瘦的、当场取样、再用新清单编瘦的。

## 量体积

改一下 `tools/headless/measure.txt` 再推上去，GitHub 就在 Mac 和 Windows 上各编一次完整版和无头版，结果放到分支 `tmp/headless-<提交>`。改 `tools/headless/tries.txt` 则按里面写的编法各编一次无头版，结果在 `tmp/headless-try-<提交>`。脚本改过以后先在本机跑 `tools/headless/selftest.sh hot`，几秒钟就知道通不通。

源代码行数用 `python3 tools/headless/lines.py`。
