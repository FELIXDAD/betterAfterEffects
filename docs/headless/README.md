# BAE-CLI

没有窗口的 BAE，给 AI agent 用：MCP 和命令行。能做的事和有窗口的 BAE 一样，工程文件通用。[English below](#english)

## 装

1. 把整个文件夹解压到固定的地方。两个程序要放在一起：`bae-cli` 是主程序，`bae-aex-runner` 负责跑 AE 插件。Windows 还有 `shaders` 文件夹，也要留着。
2. Mac 上用浏览器下载的，系统会拦住没有公证的程序。在终端里对解压出来的文件夹执行一次：`xattr -dr com.apple.quarantine 文件夹`。
3. 试一下：`bae-cli gpu-info` 能列出显卡就好了。

## 接到 agent

Claude Code：

```sh
claude mcp add bae -- /路径/bae-cli mcp /路径/工程.bae --create
```

别的 agent 在它的 MCP 设置里填同样的命令和参数。工程可以是 `.bae`、`.baez` 或 `.aep`；`--create` 是没有就新建。常用的选项：

| 选项 | 作用 |
| --- | --- |
| `--permission read-only` | 只能看，不能改 |
| `--permission any-layer` | 能改所有内容。默认只写进自己那一层，由人决定要不要 |
| `--no-autosave` | 不自动存盘，由脚本存：`app.project.save()` |
| `--instructions zh` | 给 agent 的操作说明用中文 |

`.aep` 不会自动存盘。想从 AE 工程开始做一个 BAE 工程：`bae-cli mcp 新的.bae --create --from 片头.aep`。

## 命令

```sh
bae-cli render 工程.bae -c 合成名 --frames all -o 片头.mp4     # 视频；mov、ProRes、PNG 序列等见 render --help
bae-cli render 工程.bae -c 合成名 --frame 10 -o 帧.png        # 一帧
bae-cli export-json 工程.bae -o 工程.json                     # 工程内容，给程序读
bae-cli pack 工程.bae -o 工程.baez                            # 连同素材打成一个文件
bae-cli plugin list                                          # 装了哪些插件
```

每个命令后面加 `--help` 看全部选项。结果写在标准输出，警告和错误写在标准错误；没做成时返回的不是 0。提示文字跟系统语言走，`BAE_LANG=en` 或 `zh` 可以指定。

设置、插件和缓存与有窗口的 BAE 共用一个位置。`BAE_HOME=文件夹` 可以让它用自己的一份。

许可证见 `LICENSE` 和 `ThirdPartyNotices`。

---

<a id="english"></a>

# BAE-CLI (English)

BAE without a window, for AI agents: MCP and a command line. It does what BAE with a window does, on the same project files.

## Install

1. Unpack the whole folder somewhere permanent. Keep both programs together: `bae-cli` is the program, `bae-aex-runner` runs After Effects plug-ins. On Windows keep the `shaders` folder too.
2. On a Mac, a download from a browser is blocked because the programs are not notarized. Run once: `xattr -dr com.apple.quarantine <folder>`.
3. Try it: `bae-cli gpu-info` lists your graphics card.

## Connect an agent

Claude Code:

```sh
claude mcp add bae -- /path/to/bae-cli mcp /path/to/project.bae --create
```

Other agents take the same command and arguments in their MCP settings. The project may be `.bae`, `.baez` or `.aep`; `--create` makes it if it is not there.

| Option | What it does |
| --- | --- |
| `--permission read-only` | Look, change nothing |
| `--permission any-layer` | Change anything. By default an agent writes to a layer of its own, for somebody to accept |
| `--no-autosave` | Scripts save: `app.project.save()` |
| `--instructions zh` | Operating rules for the agent in Chinese |

An `.aep` is never saved by itself. To start a BAE project from one: `bae-cli mcp new.bae --create --from intro.aep`.

## Commands

```sh
bae-cli render project.bae -c "Comp name" --frames all -o intro.mp4   # a movie; mov, ProRes, PNG sequences: render --help
bae-cli render project.bae -c "Comp name" --frame 10 -o frame.png     # one frame
bae-cli export-json project.bae -o project.json                       # what is in the project, for programs
bae-cli pack project.bae -o project.baez                              # one file with the footage in it
bae-cli plugin list                                                   # installed plug-ins
```

`--help` after a command lists everything it takes. Results go to standard output, warnings and errors to standard error; a command that failed does not return 0. Messages follow the system's language; `BAE_LANG=en` or `zh` sets it.

Settings, plug-ins and caches are shared with BAE with a window. `BAE_HOME=<folder>` gives it a place of its own.

Licenses: `LICENSE` and `ThirdPartyNotices`.
