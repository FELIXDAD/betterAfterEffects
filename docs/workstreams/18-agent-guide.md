# 18 · Agent 动画操作规范

| 项 | 内容 |
|---|---|
| 分支 | `agent/guide` |
| Orca 工作区 | `bae-18-agent-guide` |
| 阶段 | P0（现在就能开始，与 17 保持对齐） |
| 依赖 | 无（工具名与 17 对齐） |
| 负责目录 | `docs/agent-guide/`、`skills/` |

## 目标

写一套规范的《Agent 动画操作指南》，让 Agent 不只是能连上 BAE，还知道怎样做出合格的动画、怎样和人协作。

## 要做

- **指南（`docs/agent-guide/`）**：
  1. 概念与术语：AE/Ai 概念与 BAE 的对应关系；工程层、提案层是什么。
  2. 操作流程：先读后写（先 `stage.describe`）；只在自己的提案层工作；用事务把相关修改分组；命名规范（合成、图层、标记）；每完成一步就渲染关键帧自检。
  3. 动画规范：
     - 用帧思考时间，常见时长参考表（按 24/25/30/60 fps）。
     - 缓动：默认不用线性（机械运动除外）；常用缓动曲线及适用场景。
     - 节奏：错帧（stagger）、层级、预备动作、跟随与重叠、过冲与回弹、停顿。
     - 文字动画、Logo 演绎、转场、镜头运动、按音乐节拍卡点的常见做法。
  4. 分镜规范：镜头号、时长、景别、运动标注的写法。
  5. 协作礼仪：不修改别人的层；需要改时留批注说明；每个提案写清楚改了什么、为什么。
  6. 质量检查清单与自评标准（rubric）。
  7. 配方（recipes）：标题出场、下三分之一字幕、Logo 演绎、数据图表动画、UI 动效、分镜生成动态分镜、交接给 AE 用户。
  8. 常见错误与反例。
- **Agent Skill（`skills/bae-animation/SKILL.md`）**：把指南打包成 Claude / Codex 可以加载的 Skill。
- **MCP instructions 精简版**：交给 17 内置到服务器里。
- **评测集**：一组任务描述 + 期望结果 + 评分标准，之后用来自动评测 Agent 的操作质量。

## 与 17 对齐

17 的工具还没完成前，按"预期工具名"编写，并在文中标注"待确认"。17 合并后统一核对一遍。

## 验收

- 一个没有动效经验的 Agent 按指南操作，能做出通过质量清单的标题动画（在 17 的端到端示例中验证）。
- 动效设计师审阅后认为动画规范部分专业、可执行。

## 不做

- MCP 服务器实现（17）。

## 进度

第一版：PR #7（已合并）。第二轮：PR #50（已合并），按 17 的 `bae mcp`（#20、#29）和 12 的 `bae-motion`（#41）核对工具名。第三轮：按 17 的 #55（模块命令和打包命令接入 `bae mcp`，时间参数接受帧号和时码）统一更新（2026-11-20）。

- [x] 指南大纲：`docs/agent-guide/README.md` 及 01–08 章
- [x] 动画规范：`03-animation.md`（时长表、缓动预设与 cubic-bezier 换算、节奏、文字、Logo、转场、镜头运动、卡点）
- [x] 操作流程与协作礼仪：`02-workflow.md`、`05-collaboration.md`；分镜规范 `04-storyboard.md`；质量清单与 rubric `06-quality.md`；常见错误 `08-mistakes.md`
- [x] 配方：`recipes/` 下 7 个（标题出场、下三分之一字幕、Logo 演绎、数据图表、UI 动效、动态分镜、交接给 AE）
- [x] Skill 打包：`skills/bae-animation/SKILL.md`；`references/` 由 `skills/sync-references.py` 从指南生成；改指南后手动运行 `--check`（暂不加进 CI）
- [x] MCP instructions 精简版：`docs/agent-guide/mcp-instructions/`（英文 / 中文，各不超过 3,000 字符）
- [x] 评测集：`docs/agent-guide/evals/`，15 个任务（TOML），检查项词汇草案和评审提示
- [x] 按实际工具名核对（`tools.md`、正文、配方、Skill、MCP instructions、评测检查项）：工具名改用 `bae mcp` 的下划线形式；事务改为 `command_batch`；时间参数写明 flicks / 帧号；值和关键帧按 02 的 JSON；标题出场配方改成可以照抄的调用序列；`en.md` / `zh.md` 通过 17 的 `guide_instructions` 测试
- [x] 时间参数按 #55 写成帧号字符串 `"12f"`（整数仍是 flicks）：`tools.md` 第 7 节、配方、Skill、instructions
- [x] 12 的领域命令、21 的打包命令标为可用；instructions 提到 `key_ease`
- [x] `attribute_evaluate`、`selection_get` 已提供（17，2026-12-02）：tools.md、02、03、配方索引去掉了替代做法；新增 [用 Claude Code 连接 BAE](../agent-guide/connect-claude-code.md)，README 第 2 条写明连接正在运行的 BAE 时以用户身份写入
- [ ] `proposal_describe`、`comment_add`、`marker_add` 等提供后，去掉正文里的替代做法
- [ ] 评测脚本（依赖 17 的审计日志和工具；可以由 17 或 18 实现）
- [ ] 动效设计师审阅动画规范（验收条件之一）

### 受阻 / 待决定

- 关键帧时间按图层帧写（和 `prim_get` 一致）；要严格按"相对合成开始的帧号"写，需要 02 / 12 在命令 Schema 里标明哪些参数是关键帧时间（17 在 #55 里说明了）。
- 17 的 instructions 测试目录不含模块命令，所以 `en.md` 里的 `key_ease` 用下划线写；建议 17 让测试也收集模块命令。
- 分镜格字段名（以及是否增加"转场""声音"两个字段）等 13 定稿。

### 已决定

- MCP instructions 默认用英文版 `en.md`，中文版作为可选配置（2026-11-20）。
- `sync-references.py --check` 先不加进 CI，改指南时手动运行（2026-11-20）。

### 对其他工作流的请求

- 17：已在 17 任务书"请求"一节留言（工具名对齐、instructions 集成、指南作为 MCP 资源、`stage.describe` 输出内容、联系表标帧号、时间参数接受帧号）。
- 13：已在 13 任务书"请求"一节留言（分镜格增加"转场""声音"字段）。

## 请求（其他工作流在这里留言）

- **09 collab/sync（2026-11-20）**：版本相关的实际名称：回滚是命令 `version.revert`（参数 `version`，可选 `sublayer` / `prim`；以新的撤销单元执行，不改写历史，作者可以撤销）；命名版本、差异的工具名已建议 17 用 `history.list` / `history.checkpoint` / `history.diff` / `history.revert`（以 17 的最终实现为准）。协作锁只是提示（`PresenceState.editing`），指南里可以要求 Agent 改合成前先看锁提示、改完前不要回滚别人的修改。规格见 `docs/spec/sync.md` 第 5、6 节。
