# 用 Claude Code 连接 BAE

让 Claude Code（或任何支持 MCP 的 Agent）直接操作你正在用的 BAE：读工程结构、调用 BAE 的全部命令、渲染某一帧看画面。Agent 的每一步都像你自己做的一样，出现在历史面板里，可以用 编辑 > 撤消 撤回。

## 两种连接方式

| 方式 | 命令 | 适合 |
|---|---|---|
| 连接正在运行的 BAE（推荐） | `bae mcp --attach` | 你开着 BAE 一起做：Agent 改的东西马上出现在窗口里 |
| 直接打开一个工程文件 | `bae mcp <工程>` | 不开 BAE 窗口，让 Agent 在后台处理一个 `.bae` / `.baez`，改动写进它自己的提案层，之后再审核 |

## 连接正在运行的 BAE

### 1. 确认 BAE 允许 Agent 连接

打开 BAE。窗口 > Agent 活动 打开 Agent 活动面板，顶部应该显示 **MCP 已开启 · 端口 …**。如果显示"MCP 已关闭"，勾选"允许 Agent 连接（MCP）"。

这个开关默认是开的。BAE 只在本机回环地址（127.0.0.1）上监听，别的电脑连不进来；每次启动都会生成一个新的随机口令，写在只有你自己能读的文件里（macOS 是 `~/Library/Application Support/BAE/State/mcp-endpoint.json`，Windows 是 `%LOCALAPPDATA%\BAE\State\mcp-endpoint.json`）。不需要手动复制口令。

### 2. 在 Claude Code 里添加 BAE

在终端里运行一次（之后一直有效）：

macOS：

```sh
claude mcp add bae -- /Applications/BAE.app/Contents/MacOS/bae mcp --attach
```

Windows（PowerShell，把路径换成你解压 BAE 的位置）：

```powershell
claude mcp add bae -- "C:\BAE\bae.exe" mcp --attach
```

`--attach` 会找到正在运行的 BAE，把 Claude Code 的请求转给它。要让所有项目都能用，加 `--scope user`（`claude mcp add --scope user bae -- …`）。

### 3. 开始用

在 Claude Code 里运行 `/mcp`，能看到 `bae` 已连接。BAE 的 Agent 活动面板上会显示"已连接: claude-code"。然后直接说要做什么，例如：

- "在当前合成里做一个 3 秒的标题出场动画，文字是'夏日特辑'，做完渲染第 0、15、45 帧给我看。"
- "把我选中的图层的不透明度在 10 帧内从 0 淡入到 100。"
- "检查一下这个合成第 30 帧时 Logo 的位置和缩放是多少。"

Agent 修改工程时，BAE 窗口左下角会显示它刚做的步骤，例如"claude-code: 新建图层"。

## Agent 能做什么

- **读工程**：`stage_describe`（工程摘要）、`prim_get`（一个图层或节点的全部属性和关键帧）、`prim_find`（按名字或类型查找）。
- **知道你选了什么**：`selection_get` 返回当前合成、当前帧、选中的图层、属性和关键帧。你说"这个图层""这里"时，Agent 会先查它。
- **修改**：BAE 的每个命令都是一个工具（新建合成、新建图层、设置属性、关键帧、缓动、效果、蒙版……）；`command_batch` 把多步放进一个撤销步骤。
- **看结果**：`render_frame` 渲染一帧（真实画面，和合成面板一致），`render_contact_sheet` 把多帧拼成一张图检查节奏，`attribute_evaluate` 给出某几帧属性的最终数值（含表达式）。
- **版本**：`history_checkpoint` 保存命名版本，`history_diff` 比较，`history_revert` 回到某个版本。

完整的工具表和参数写法见 [工具名与参数](tools.md)。

## 撤消和保存

- Agent 的每次修改是你撤消栈里的一步，名字带 Agent 的名字（"claude-code: 设置属性"）。编辑 > 撤消 或 Cmd/Ctrl+Z 就能撤回，历史面板里也能看到。
- Agent 自己只能撤消它自己的步骤；如果最上面一步是你做的，它会请你处理。
- Agent 不会替你保存工程。觉得满意后按 Cmd/Ctrl+S 保存。

## 关掉连接

- 临时不想让 Agent 改：在 Agent 活动面板取消勾选"允许 Agent 连接（MCP）"，马上生效。已连接的 Agent 会断开，再勾选时会生成新口令。
- 退出 BAE 时端点和口令文件一起删除。

## 不开窗口，直接处理工程文件

```sh
claude mcp add bae-file -- /Applications/BAE.app/Contents/MacOS/bae mcp /path/to/工程.bae
```

这种方式下 Agent 的修改写进它自己的提案层（`agent/claude-code`），每次修改后自动保存；之后在 BAE 里打开工程，在 窗口 > 提案 面板逐条接受或拒绝。`--permission read-only` 只让它读，`--no-autosave` 不自动保存，这时由脚本存（`app.project.save()`）；结束时还没存的，会在标准错误里说一句。第一次渲染时 BAE 会在后台初始化 GPU，稍慢一点。

AE 工程也能直接打开，就是它本身：位深、工作灰度系数、工作空间、表达式引擎、时间显示都照它的，不是导进一个新工程。

```sh
bae mcp 片头.aep                             # 不会自动保存；脚本 app.project.save() 存回这个 .aep
bae mcp 片头.bae --create --from 片头.aep    # 从这个 .aep 开始，存成新的 .bae，之后自动保存
```

脚本里 `app.open(new File(…))`、`app.newProject()`、`app.project.save(new File(…))`、`app.project.close(…)` 不开窗口也能用，`.aep`、`.bae`、`.baez` 都行；打开以后脚本接着在新打开的工程里跑。打开的是旧版 AE（25.x 和更早）存的 `.aep` 时，和 AE 2026 一样算“已转换”，`app.project.file` 是 `null`，第一次保存要写文件名，原文件不动。打开的工程有没存的改动时，要先存，或者用 `app.project.close(CloseOptions.DO_NOT_SAVE_CHANGES)` 丢掉。这几样不能放进 `command_batch`。

`bae render`、`bae export-json`、`bae pack` 也直接收 `.aep`。`bae render` 不写 `--depth` 时用工程自己的位深。

## 常见问题

| 现象 | 原因和处理 |
|---|---|
| `/mcp` 里 `bae` 连接失败，提示 "BAE is not running, or Preferences do not allow agents to connect" | BAE 没开，或者 Agent 活动面板里的开关关了。打开 BAE 并勾选开关，然后在 Claude Code 里重新连接（`/mcp` → 重连）。 |
| BAE 重启后 Agent 的调用都失败 | 每次启动口令都会换。在 Claude Code 里重连 `bae` 即可。 |
| `render_frame` 返回 "BAE has no GPU yet" | BAE 的窗口还在打开，稍等再试。 |
| 第一次渲染比较慢 | BAE 启动后会在后台编译着色器；编译完成前的第一次渲染要等一会儿，之后很快。界面不会因此卡顿。 |
| 想用其他 Agent（Codex、Cursor 等） | 任何能启动 stdio MCP 服务器的客户端都可以用同一条命令 `bae mcp --attach`。支持 Streamable HTTP 的客户端也可以直接连端点文件里的 `url`，请求头带 `Authorization: Bearer <token>`。 |
