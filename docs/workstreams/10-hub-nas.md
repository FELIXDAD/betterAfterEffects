# 10 · 协作服务与 NAS

| 项 | 内容 |
|---|---|
| 分支 | `collab/hub-nas` |
| Orca 工作区 | `bae-10-hub-nas` |
| 阶段 | P2 |
| 依赖 | 09（同步协议） |
| 负责目录 | `services/bae-hub/`、`deploy/` |

## 目标

一个能跑在 NAS 上的轻量协作服务：实时同步、在线状态、素材存储、历史快照。团队装好就能用。

## 要做

- **服务**：tokio + axum；WebSocket 同步（使用 09 的协议）、在线状态广播、工程列表、团队与权限（团队 token，只读/可写）、局域网 mDNS 自动发现。
- **素材存储**：BLAKE3 内容寻址、去重、分块上传与断点续传、客户端缓存协议。
- **代理生成（可选）**：NAS 一般是 Linux，系统里有 ffmpeg 时调用它生成代理；没有就跳过。
- **历史**：快照存储、保留策略、空间清理。
- **部署**：
  - Linux x64/arm64 的 musl 静态单文件。
  - Docker 镜像（多架构）。
  - 部署说明：群晖 Synology、威联通 QNAP、Unraid、TrueNAS；数据目录挂到 NAS 卷上。
- **管理页（可选）**：极简网页，显示状态、在线用户、存储用量。

## 对外接口

- 实现 09 的 WebSocket Transport 服务端。
- 素材存储的 HTTP API（上传、下载、存在性检查）。

## 验收

- 二进制 ≤ 15 MB；在 2 核 ARM NAS 上空闲内存 < 50 MB。
- 10 个客户端同时编辑，同步延迟 < 100 ms（局域网）。
- 在至少一款真实 NAS（或其 Docker 环境）上按文档部署成功。

## 不做

- 客户端同步逻辑（09）。
- 公网部署、账号系统（先只做局域网团队场景）。

## 进度

- [x] 同步服务端（PR 1，#47）：`services/bae-hub`。
  - 直接建立在 09 的 `Relay` + `HubTransport::accept` 上，和客户端是同一个 WebSocket 库（tungstenite 0.30）。没有异步运行时，不用 tokio / axum（协调人的决定）。
  - 每个工程一个 Relay 线程；在线状态和建议性锁由 Relay 转发；工程按需加载、空闲卸载。
  - 工程日志用 `DirTransport` 存在数据目录里（09 的共享目录日志格式，自动压缩（快照超过 1 GiB 的工程层除外），重启后读回）。
  - HTTP 接口：`/healthz`、`/v1/info`、`/v1/status`、`/v1/projects`。
  - 接口说明见 `services/bae-hub/README.md`。
- [ ] 素材存储
- [~] 权限与发现：
  - 团队令牌已做（PR 1）：只读/可写，可以限定工程；只保存哈希，比较用常数时间；首次启动自动生成。
  - mDNS 自动发现还没做。
- [x] Docker 与 NAS 部署文档（PR 2）：
  - `deploy/docker/Dockerfile`：多架构（amd64 / arm64）；构建阶段直接交叉编译，不需要 QEMU；最终镜像 `FROM scratch`，里面只有一个静态文件。
  - 其他文件：`compose.yaml`；`scripts/build-linux.sh`（生成 musl 静态单文件压缩包）、`scripts/build-image.sh`（生成可导入的镜像 .tar，或推送到镜像仓库）；systemd 服务；Unraid 模板。
  - 中文文档：`deploy/README.md`，以及群晖、威联通、Unraid、TrueNAS 的分步说明。
  - 真机部署验收还没做：这台 Mac 上没有 Docker，也没有 NAS。
- [ ] 历史快照

### 2026-11-20

- **PR 1 的测试**：8 个端到端测试，客户端是 `HubTransport::connect`：
  - 收敛，以及重启后从磁盘恢复
  - HTTP 接口与令牌
  - 只读
  - 匿名访问
  - 在线状态经 Hub 转发
  - 空闲卸载与重新加载
  - 10 个客户端的延迟（本机回环 debug 构建，中位数约 5.5 ms）
  - 数据目录锁
- **改架构**：第一版用 tokio + axum 写的。09 PR E 合并后，按协调人的要求改成直接用 `HubTransport`。
- **体积**：去掉 tokio / axum 之后，release 体积见 PR 描述（预算 15 MiB）。在 macOS 上用 `rust-lld` 就能直接交叉编译 musl 静态单文件，不需要 zig 或 Docker。
- **PR 1 已合并（#47）。**
- **PR 2 的验证**（只能在本机做）：
  - `build-linux.sh` 在 macOS 上生成了两个架构的压缩包：x86_64 版 2.4 MiB（程序 5.0 MiB），aarch64 版 2.2 MiB（程序 4.2 MiB）。
  - 按容器的方式运行（只用环境变量配置）：健康检查、只读令牌、SIGTERM 退出都正常。
  - compose 和各 NAS 文档里的 YAML 都能正常解析。
  - 还没验证：Docker 镜像的实际构建，以及在真实 NAS 上部署（任务书验收第 3 条）。需要一台装了 Docker 的机器，或一台 NAS。
- **给 09 的请求**：写在 09 任务书"请求"一节，共 4 条：
  - 传输出错时会话丢掉本轮已收到的数据（会丢修改；Hub 这边已经绕开）
  - WebSocket 单帧 16 MiB 的上限
  - 写缓冲上限
  - 按连接设置 `SessionConfig`

### 2026-11-26（zjzcoder，C 多人协作）

- 上面前三条已在 09 侧解决（`collab/sync-hub-requests`）：会话出错前先导入；`HubLimits` 默认单条消息 256 MiB；对方不再读时断开（积压超过 16 MiB、并且 30 秒内一个字节都没发出去），读得慢的不断开。`PeerLink` 的"晚一次报错"绕行已去掉，`idle_projects_are_unloaded_and_reloaded` 照常通过。
- 第 4 条也已解决：工程目录用 `Relay::connect_with` 接上，`min_send_interval` 默认 300 ms（`HubConfig::store_send_interval`）、`hello_interval = None`；客户端之间照常立即转发。最后一个客户端断开时立即 `Relay::flush()`（否则要等 500 ms 的空闲轮询）。关闭工程（卸载、退出）时先最后 `pump` 一次，再 `flush`，再 `Relay::close_peer` 等存盘线程写完；最后几次写盘失败会记进日志。
  - 新测试：拖动 100 步，`hub.log` 只有 3 条记录（不设间隔时 101 条）。另外三个测试把写盘间隔设成 1 分钟，拖动只能靠 `flush` 写出：拖动后立即退出 Hub（客户端还连着）、最后一个客户端断开（工程不卸载）、工程被卸载，重新加载后每一步都在。去掉退出时的 `flush`，第一个失败；去掉客户端走光时的 `flush`，第二个失败；两个都去掉，卸载的测试也失败。
  - 评审后还修了 09 侧的一个老问题：`DirTransport` 写日志失败后不再接着追加（否则日志里有空洞而目录的 `Hello` 不承认，重新挂上的存盘连接不会补写），改为请求快照重写（spec 4.3）。
- 握手响应带 `x-bae-access: read|write`（09 的 `HubTransport::accept_granting`，`collab/sync-connection`）：客户端不用再查 `/v1/status` 就知道自己是不是只读。新测试 `tests/connection.rs` 用应用的连接管理（`bae_sync::Connection`）跑真实 Hub：收敛；Hub 停掉再在同一端口启动后自动重连、离线修改不丢；401/403/404/400 不反复重试；只读令牌；关闭时最后的修改送到（README"测试"一节）。

- 多进程测试（`tests/multiprocess.rs`，epic #737 子任务 7 第一部分）：用真实的 `bae-hub` 程序（命令行参数加 `BAE_HUB_TOKEN`，和部署时一样），编辑中途杀掉后在同一个数据目录和端口重启，客户端重连后收敛、不丢修改；客户端进程被杀后重启；经故障代理断线、延迟。默认 5 个测试并行约 2.3 秒，长时间测试在 `--ignored` 里（spec 3.1）。Hub 被杀时压缩到一半留下的 `hub.tmp-*` 现在下次打开工程时删掉（09 的修复，spec 4.3）。评审后：客户端都退出后再杀一次 Hub、重启，新客户端只能从 Hub 的磁盘拿到全部修改（原来清空数据目录也能通过）；`bae-hub` 由一个随测试进程退出的子进程启动，测试进程被强行杀掉时不再留下占着端口和数据目录的 Hub。

### 2026-11-27（zjzcoder，C 多人协作，#782 评审的跟进）

- **连接的上限可以配置**：`hub.toml` 新增 `[limits]`（`HubConfig::limits`、`HubConfig::read_only_max_incoming`）：单条消息、流量控制、每个客户端最多排队多少、停滞超时、只读连接发来的单条消息上限。都有默认值，一般不用改。
- **只读连接只收不太大的消息**（默认 16 MiB）：原来所有连接都接受 256 MiB 的消息，只读连接的修改要整条收完、解码后才丢掉。现在接入时就用小一些的接收上限，超过的读到帧头就断开；发给只读连接的消息照样可以很大。
  - 起初是 1 MiB。评审发现两个问题：`Hello` 随文档数 × Loro peer 数增长（约 11 字节一对，1 MiB 约 9.5 万对）；会话不知道自己只读，查看者本地的修改会在 Hub 每个 `Hello` 之后、每次重连之后再发，一个文档里超过 1 MiB 的查看者每次连上都被断开（实测 4 秒断开几百次），以前 Hub 只是丢掉这些修改。
  - 现在默认 16 MiB，客户端知道令牌只读时（`/v1/status` 的 `access`）设 `SessionConfig::send_data = false`（09，spec 2.4 第 5 步），什么数据都不发（`viewers_with_large_local_edits_stay_connected`）。
- **`[limits]` 要配得上**（评审后）：不写 `max_unsent_mib` 时按 `2 × max_message_mib + max_backlog_mib` 算（原来固定 528，调大 `max_message_mib` 后合法的发送也会让连接失败）；`max_unsent_mib` 小于 `max_message_mib + max_backlog_mib`、`max_message_mib` 超过客户端能收的 256 MiB 时拒绝启动（`limits_fit_together`）。部署文档里"NAS 内存很小"改为调小 `max_backlog_mib`。
- **内存上限**：Relay 按每个连接的 `max_backlog` 做流量控制（`PeerLink` 把 WebSocket 的积压报告给会话），读得慢的客户端那里正常最多排队 16 MiB 加一条消息；排队超过 `max_unsent`（默认 528 MiB）就断开（09 侧，spec 3.1）。
- **工程目录的清理**：09 的清理（spec 4.7）改为默认关闭，Hub 明确打开，理由见 README"数据目录"。
- 评审后补了测试：工程目录的 `DirConfig` 打开了清理（`the_project_directory_is_cleaned_up`），客户端会话的 `max_backlog` 来自 `[limits]`（`client_sessions_use_the_configured_backlog`）。以前去掉这两行整个测试集照样通过。

### 2026-11-27（zjzcoder，C 多人协作，#791、#808 评审的跟进）

- **降级后不保存的文档**：Hub 自己在工程目录里的日志是更新的格式版本（新版本的 bae-hub 用过这个数据目录）时，09 的 `DirTransport` 不读、不改、不写这个文档（spec 4.3）。原来只在卸载工程时打一条 error；现在加载工程时、工程可用之前打 `WARN`（工程 ID 和文档），`/v1/projects` 的 `not_saved` 也列出它们（`a_newer_format_own_log_is_reported_at_load`：在加载线程上抓日志，检查这条 `WARN` 在加载完成时已经打出）。选择警告而不是拒绝打开：拒绝的话其他文档也都不能同步；这些文档的修改照常在客户端之间转发，客户端各自留着，换回新版本的 Hub 后重连时补写。
- **`max_backlog_mib = 0` 拒绝启动**，和其他上限一致（原来 PR 说明写的是拒绝，实际接受）；所有"不能是 0"的检查放在"配得上"的检查之前，报的就是"不能是 0"（`zero_limits_are_refused`）。README 和生成的配置文件里写明。
- **多进程测试**：测试失败时不再留下 `bae-hub` 进程（丢弃子进程时先关它的标准输入，守护 Hub 的子进程来得及先杀 Hub）；杀 Hub 的测试一直编辑到重连之后再叫停；同一端口重启时的端口竞争写在注释里（spec 3.1）。
- 09 侧：只读令牌连不发 `x-bae-access` 的旧 Hub（0.0.1）时，客户端会再查一次 `/v1/status`（spec 7.5）。

### 2026-11-27（zjzcoder，C 多人协作，`collab/sync-too-large`）

- **放不下的工程层不再断开客户端**（spec 2.4 第 3 步）：发给某个客户端的一个工程层超过 `max_message` 时，Relay 的会话只对它跳过这个工程层，连接不断（`PeerLink` 转发 `max_message_size`）。日志里记一条 warn，按这条消息的大小说怎么办（第三、四轮审查后的样子，见下）：超过 256 MiB（`max_message_mib` 的最大值）时这个工程层通不过 Hub：删掉其中的内容没用（放不下的是客户端缺的全部修改历史，不是现在的大小，删除只会再加修改），只能把内容移到新的、更小的工程层；否则说是 Hub 的 `max_message_mib`、客户端握手时说的上限还是两个都比它小，要调到多少。测试 `a_document_too_large_for_one_client_does_not_drop_its_link`。
  - 审查后改：原来 warn 一律说"调大 `max_message_mib`"。默认配置下照做的话 Hub 拒绝启动（`validate` 不让它超过 256）；上限是客户端自己的时候，调了也没用（`the_too_large_warning_says_what_helps`）。
  - 第二轮审查后改：默认上限下 warn 原来说工程层"拆小或者变小"之后能同步，可删内容只会再加修改，放不下的是客户端缺的修改历史，现在说删内容没用、要把内容移到新的、更小的工程层（README 同）。warn 里的大小原来一律按 MiB 写，客户端说自己收 5 KiB 以下时显示"0.00 MiB"，现在不到 1 MiB 按 KiB、不到 1 KiB 按字节写（`small_limits_in_the_too_large_warning_are_not_zero`）。`deploy/README.md` 原来说比上限大的工程层"Hub 日志里有 warn"，其实客户端自己的修改放不下时客户端自己跳过、Hub 什么都收不到也不记日志，只有 Hub 已有、发不给某个客户端的工程层才记（`the_hub_warns_only_about_layers_it_cannot_send` 抓 Relay 线程的日志验证两种情况）。
  - 第三、四轮审查后改：warn 的建议原来只看上限、不看这条消息多大，也不知道客户端握手时说了多少：300 MiB 的工程层在 64 MiB 的 Hub 上让调大 `max_message_mib`（调到 256 也没用），两边都是 64 MiB 时只怪客户端。现在连接记下客户端握手时说的上限（`PeerInfo::max_incoming`，`/v1/projects` 每个连接的 `max_incoming` 也显示它），建议按消息大小分情况：超过 256 MiB 时只能移到新的工程层（`@history` 没有办法，不提工程层）；否则说是 Hub 的、客户端的还是两个都小，要调到多少（`the_too_large_warning_says_what_helps`；`the_hub_warns_only_about_layers_it_cannot_send` 检查连接记下的上限用上了）。别人的在线状态发不给某个客户端时只跳过、记一条 warn，不再断开它（09）。记 warn 改在处理断开之前（原来同一次 pump 里先跳过、后断开的连接已经查不到是谁），空闲时和关闭前的 `flush` 跳过的也记。README 和 `read_only_max_message_kib` 的说明改正：只读连接握手时说的是它和 `max_message_mib` 中较小的那个；旧客户端才会因为放不下"每次都被断开"。
  - 第五轮审查发现（原来就有，没改，README 和 spec 4.2 写成已知问题）：Hub 的工程目录压缩时把整个工程层写成一条快照记录，不受链路 256 MiB 的限制；一个工程层压缩写的快照（全部历史加当前状态）超过 1 GiB 时，Hub 重启或卸载后再加载（默认 10 分钟没人连接就卸载）时会把这条记录当成写坏的尾巴截掉，这个工程层就从 Hub 上没了，客户端补传又超过 256 MiB；超过 4 GiB 时存盘线程 panic，到 5 秒后重开之前整个工程都不存盘，重开后可能很快又 panic。要另外修（分成几条记录的快照，或快照太大时不压缩并报告）。
- **握手时说出接收上限**：101 响应带 `x-bae-max-incoming`（可写连接是 `max_message_mib`，只读连接是 `read_only_max_message_kib` 和 `max_message_mib` 中较小的那个；09 的 `HubTransport::accept_granting` 发出），新版本的客户端不再发 Hub 收不下的消息，`max_message_mib` 配小了也只是那个工程层不同步，不会断开、重连、再断开。客户端的请求也带它，Hub 发给它的消息不超过它说的值。旧版本两边都照旧。`read_only_connections_cannot_send_large_messages` 改为：客户端自己不发、连接不断；手写握手的客户端发来时照样被断开。

### 2026-11-28（zjzcoder，C 多人协作，`collab/dir-record-limit`）

- **工程目录不再写超过 1 GiB 的记录**（09 的 `DirTransport`，spec 4.2、4.3）。存盘链路报告的情况按原因各打一条 warn：Hub 自己的日志缺修改、正在从快照重写（重写完打一条 info）；重写用的快照超过一条记录的上限，修改照常转发但不保存；快照超过一条记录的上限，日志不压缩、随编辑一直变长。`/v1/projects` 的 `not_saved` 现在包括所有原因的文档，新增 `not_compacted`（为空时不输出）。存盘链路运行中不会因此出错、每 5 秒重开一次。卸载工程、退出时存盘链路关闭失败，就打一条 error，带关闭的错误，按关闭之后的 notes 列出修改没保存的文档和原因；关闭成功时不打。
  - 测试（只在测试里编译的钩子把存盘的记录上限调成 64 KiB）：`a_change_over_the_store_record_limit_is_reported_not_saved`、`a_layer_whose_snapshot_is_over_the_store_record_limit_is_saved_uncompacted`、`what_the_last_writes_do_not_save_is_reported_at_unload`；存盘链路是脚本模拟的：`the_store_notes_are_reported_once_per_document_and_reason`。见 README 的测试一节。
  - 审查后改：卸载时的 error 原来用关闭之前的 notes，可最后一次 `flush` 的内容是在关闭时才写的：那时才落后的文档没列出，关闭时才重写完的反而列为没保存；没有客户端发来内容的新格式日志在关闭成功时也列为"转发了但没保存"；关闭失败时还另打一条笼统的 error。现在按关闭之后的 notes（09 的 `Relay::close_peer_with_notes`）只打一条，关闭成功时不打。记录上限的测试原来可能在负载高或 Windows 的粗计时器下失败（底稿和大修改一起到存盘链路时，两者都不写，日志文件不存在），现在先等底稿存下；它也检查另一个客户端收到了修改，"只 warn 一次"在 notes 又变过之后才数。原因说明里"一次修改超过上限"改成"要写的一段增量"：客户端一次最多发 256 MiB。
  - 第二轮审查后改：
    - 存盘链路出错、重开之后，新链路开始时的空 notes 原来被当成"旧链路上正在重写的日志重写完了"，打一条不真实的 info。现在新链路不和旧链路比：不打 info，新链路列出的再 warn（`a_reopened_store_link_reports_its_own_notes`）。
    - 卸载时关闭之前那次看 notes 去掉了：它和存盘线程赛跑，大约六次里有一次多打一条"正在重写"的 warn，紧接着关闭就失败了；卸载的测试也因此分不出关闭前后的 notes，现在它检查卸载时没有这条 warn。关闭时重写完的日志按关闭之后的 notes 打 info（`the_unload_reports_the_store_notes_after_its_close`）。`TooLarge` 之后写进了放得下的快照，也打这条 info。
    - 卸载的 error 只在 Relay 有新格式日志的工程层的修改（客户端发来的）时才列出它：没有客户端发来它的内容时什么都没丢，以前别的工程层让关闭失败时也列出它。
    - `a_change_over_the_store_record_limit_is_reported_not_saved` 原来看到 warn 就读状态，可状态是 Relay 线程在同一轮里稍后才发布的，偶尔失败；现在连状态一起等。
    - README 写清：`not_compacted` 的工程层每次重新加载后，第一次修改时都在 Relay 线程上导出整个工程层一次（第五轮补上：从共享目录复制进来、有别人的日志的工程，第一轮清理时不用修改也导出一次）；Loro 导不出快照（4 GiB 以上）的已知问题；`TooLarge` 之后每有新工程层都再导出一遍缺的增量。
  - 第三轮审查后改：
    - 放不下的压缩快照会丢修改（09 的会话和 `DirTransport` 修了，见 09 的进度）：Hub 存盘的 `min_send_interval` 推迟的客户端修改只随快照送出，快照不写时它们不在 `hub.log` 里，之后的记录却声称有它们，重新加载后读不到之后的修改，卸载时也不报错。`a_layer_whose_snapshot_is_over_the_store_record_limit_is_saved_uncompacted` 以前大约一百多次里有两次因此失败。
    - 卸载前刚重开、还没看过的存盘链路，关闭之后的 notes 原来和出错的旧链路比，打一条"重写完了、修改又保存了"的假 info，之后也没有 error。现在 `StoreNotes::closed` 也按链路重新开始；卸载的那一轮不再重开存盘链路（新链路在第一次扫描回答之前就关了，什么都写不进去）。
    - 每条 warn 原来都带存盘链路的 `last_error`，常常是别的工程层的（比如日志被删时不设它，带上的是前一个工程层快照太大的错误）。现在只在它说的是列出的工程层之一的日志时带上（`a_warning_carries_the_stores_error_only_if_it_is_about_its_documents`）。
    - 卸载时列出没保存的工程层的 error 改成"closed the project directory; edits to these documents are not saved in it"：原来以"project directory failed"开头，`deploy/README.md` 的排错表把它对应到数据目录写不进去、30 秒后自动恢复，这里两样都不对。没有可列的工程层时照旧是"project directory failed while closing; the last edits may not be saved"，补了测试（`a_failed_close_that_names_no_document_is_reported`）。
    - README、spec 4.3 写清 `TooLarge` 的后果：没保存的修改只在 Hub 的内存里，卸载（默认 10 分钟没人连接）或重启后就没了，客户端补发的超过 256 MiB 发不下，这个工程层从此不再经 Hub 同步；补救是趁卸载之前把内容移到新的、更小的工程层。还写清从共享目录复制进来的工程里，新格式日志的工程层可能被别人的日志或保存的工程层带进 Relay，这时卸载的 error 什么都没收下也会列出它。
    - 补了测试：`/v1/projects` 的 `not_saved`、`not_compacted` 取自工程状态（构造挪到 `ProjectSummary::new`，`the_listing_takes_what_is_not_saved_from_the_status`）；`TooLarge` 的大小变了不再 warn；"正在重写"的 warn 每个文档最多一条。
    - **`deploy/README.md`**（合并前在这个 PR 里补上了）：排错表加了几行：日志里"is being rewritten from a snapshot"（正在重写，重写完打 info）、"lacks edits, and the snapshot to rewrite it with is larger than a log record"（工程层太大、没保存，按上面的补救）、"saved but not compacted"（日志不压缩）、"closed the project directory; edits to these documents are not saved in it"（卸载时列出的没保存的工程层，存盘链路自己不写的，不是磁盘问题）。现有的"project directory failed"一行照旧对应磁盘：卸载时最后一次写失败的也以它开头（"project directory failed while closing; edits to these documents are not saved in it"，带着没保存的工程层，见第四轮）。第 5 节加了"换回旧版本"一条：升级到这个版本之后，日志里出现过"saved but not compacted"的数据目录不要换回旧版本：旧版本一般在第一次修改时就把它压缩成超过 1 GiB 的一条记录，重新加载时截掉，整个工程层就从 Hub 上没了（见 README"换回旧版本（降级）"）；日志格式版本没有变，换回去时什么提示都没有。还写了不能只看 `/v1/projects` 的 `not_compacted`：它只列已经加载的工程，一般要这次加载后改过这个工程层才列出。原来"project directory failed"一行只说每 30 秒重试：其实存盘链路出错后 5 秒（`STORE_RETRY`）重开，重开失败（"cannot reopen project directory"）之后每 30 秒（`STORE_RETRY * 6`）再试，卸载时出错的不重试、下次加载时再打开；现在这几样都写了。
  - 第四轮审查后改：
    - 卸载时最后一次写失败（磁盘满了、没权限）会让那个工程层的日志缺修改，于是它被列在"closed the project directory"那条 error 里，而文档说那句不是磁盘问题。现在关闭的错误是存盘链路自己报告没写的修改时（`SyncError::is_not_written`）才打这句；别的错误（最后一次写失败，关闭返回它遇到的第一个错误）打"project directory failed while closing; edits to these documents are not saved in it"，照样列出工程层，部署文档里对应磁盘的那一行照旧适用（`a_last_write_that_failed_is_reported_as_the_directory_failing`，真实存盘：`a_last_write_that_fails_at_unload_names_the_document_and_the_disk`）。
    - 补了测试：`a_reopened_store_link_reports_its_own_notes` 原来在新链路第一次 `check` 之前先走了一遍 `closed`，它自己就清了列表，所以 `check` 里按链路重新开始那一步没被测到，不压缩的列表也没跨链路测过；现在像 `serve` 那样断开、重开，两个列表都测，新链路一开始就列出的也再 warn。卸载的那一轮不重开存盘链路加了测试（重开间隔在测试里可调，`the_store_is_not_reopened_in_the_round_that_unloads`）。`StoreNotes::closed` 的注释跟上：关闭的链路总在之前的一轮看过。
    - README、spec 4.3 的 `TooLarge` 一条按起因分开写：只有起因是超过 1 GiB 的增量时，缺的才一定超过上限、存盘链路重开和客户端补发都补不上；日志被截短、被换成旧的，缺的只是丢的那部分，重新加载后客户端补发就补上了；日志被删时缺的是全部历史，存盘链路重开时 1 GiB 以内写得进去。重复导出在 Relay 线程上，这期间工程不转发，也写上了。
    - 之后只改了测试：`a_layer_whose_snapshot_is_over_the_store_record_limit_is_saved_uncompacted` 每次修改都等存下再改下一次（存盘线程来不及回答 `Hello` 时，Relay 把已经写下的修改连同新的一起重发，五次以上合起来就超过上限，日志被重写，快照又放不下，见第五轮），超时的时候说出存盘链路报告了什么；`a_change_over_the_store_record_limit_is_reported_not_saved` 日志重写之后等状态，不再固定等 500 ms。
  - 第五轮审查后改：
    - warn 带的 `error` 原来按平台的分隔符拼 `updates/<文档>/hub.log` 去找：Windows 上 `log_path` 拼的路径保留工程层 ID 里的 `/`，第一次扫描找到的却全是 `\`，所以加载时"新格式日志"的 warn 对嵌套的工程层（`anim/a`）不带 `error`。现在统一换成 `/` 再比（`a_store_error_names_a_log_with_either_separator`；`a_newer_format_own_log_is_reported_at_load` 也检查 `error`；`a_warning_carries_the_stores_error_only_if_it_is_about_its_documents` 按日志里字段的样子比，Windows 上 `\` 会加倍）。
    - 09 的修改对 Hub 的影响：只有已经写下的修改的重发不再让日志重写；卸载时最后几次写才发现日志是新格式的，打"closed the project directory"，不再当成磁盘问题，运行中的存盘链路也不再因此断开、重开。
    - README：实现一节指向"工程目录的记录上限"的地方改成指向"消息大小与内存"里工程目录那一条（原来指到测试一节）；降级一节写上：本版本不压缩的工程层，换回旧版本后会被压缩成超过 1 GiB 的一条记录，重新加载后就没了，有这种工程层的数据目录不要降级；不压缩的工程层再导出一遍的时机补上第一轮清理（复制进来、有别人的日志的工程）；"正在重写"的起因补上 Relay 的重发。
  - 第六轮审查后改：
    - 09 的修改对 Hub 的影响：存盘会话回答压缩、接管请求之前先发的那条增量超过 1 GiB 时（被流量控制压着的几次上传合在一起），存盘链路不再立即再要一份快照，Relay 线程上少导出一整份（放得下时日志少重写一遍）。存盘链路的轮询间隔本来就是 60 秒，不压缩的工程层的日志落后之后怎么再要快照没有变。
    - README：不压缩、存不下的列表里也可能是 `@history`（命名版本），它移不走，"移到新的、更小的工程层"对它不成立。
  - 第七轮审查后改：
    - 09 的修改对 Hub 的影响：存盘会话为接管从共享目录复制进来的工程层要快照、Hub 自己还没有它的日志时，回答之前先发的那条增量超过 1 GiB 也不再立即再要一份快照；存盘日志正在重写时，清理也不再为接管要快照。两种都是 Relay 线程上少导出一整份。
    - 文档：`/v1/projects` 的 `not_compacted`（README、`ProjectStatus`、`ProjectSummary`）原来说"保存了"，日志之后又落后时这个工程层同时列在 `not_saved` 里、重写完之前不保存，现在写清；README 开头和数据目录一节说日志自动压缩，补上快照超过 1 GiB 的工程层除外。
  - 第八轮审查后改（只改了文档）：
    - `project.rs` 的模块注释和 `Project::shutdown` 原来说 `hub.log` 都会压缩、关闭时排着的都写进去；现在写清快照超过一条记录的工程层不压缩，关闭时存盘链路不写的修改在卸载时打出来（`RelayThread::report_closed`）。
    - README："什么时候要"原来说从共享目录复制进来的工程加载后第一轮清理就为接管要快照，其实要等那些客户端算作离开（3 天没写过日志、没有心跳，按文件修改时间算：复制时没保留修改时间的话从复制时算起）；"清理"一条也补上这个条件。
    - 上面对 `deploy/README.md` 的请求补上：有不压缩的工程层的数据目录升级后不要降级。
  - 第九轮审查后改（只改了文档）：
    - README："什么时候要"原来说加载时那些客户端已经算作离开的话，加载后第一轮清理（约 10 分钟后）就为接管要快照；那只是最早。每轮清理最多接管一个工程层（按工程层 ID 的字符串顺序，不是层叠顺序，`@history` 最后），一轮要先把离开的客户端的日志从头读一遍，Hub 每 60 秒轮询一次存盘目录、每次读约 50 ms，工程卸载时没做完的一轮作废。"清理"一条写清这些；不压缩的工程层每次加载都占掉一轮的名额，排在它后面的工程层要等同一次加载里的下一轮。
  - 第十轮审查后改（只改了文档）：
    - README "清理"：原来说接管"按工程层的顺序"，容易读成工程里的层叠顺序，其实按工程层 ID 的字符串顺序（逐字节比较，`@history` 最后）。原来还说日志大、每次只加载一会儿时"要好几次加载才删得完"：读到一半的进度不跨加载保留，第一轮在加载后约 10 分钟才开始，默认最后一个客户端断开 10 分钟后就卸载，所以某个工程层的日志（连同排在它前面、还删不掉的）一次加载里读不完的话，它和排在后面的工程层加载多少次都删不掉；已经处理完的工程层不受影响，同一次加载里只有第一轮从头读。现在写清这些，并建议这时调大 `idle_unload_secs`（或设为 0）。"什么时候要"一条也写清可能一直轮不到。
    - README 原来说守流量控制的会话到不了 `max_unsent_mib`；快照请求的回答例外（不受流量控制，可能是一条增量加快照，见 09 的进度），读得慢的客户端要快照时可能超过默认的上限、被断开。BAE 客户端不向 Hub 要快照。
  - 旧版本写下的超过 1 GiB 的记录仍会在重启、重新加载时被截掉（spec 4.2 的已知问题），留给之后的 PR。

### 2026-12-19（`sync/hub-reads-before-closing`，09 做）

- 关停时先告诉每个客户端 Hub 要走（`Relay::start_closing`），接着 `pump`，把客户端在看到之前发的修改读完、写盘，客户端都回应了或者过了 2 秒（`CLIENTS_CLOSE_WAIT`）再关工程目录。各工程的关停改成同时进行（`Registry::shutdown`），等待不累加。见 spec 3、3.1。

### 2026-12-19（`hub/old-clients-see-skipped-layers`，09 做，#1056）

- 一个工程层一条消息放不下时，Hub 对客户端只跳过这个工程层、链路不断（#864）。比这早的客户端（握手里没说自己收多少）看不出缺了什么，徽章是绿的，这个工程层却一直不更新。现在 `PeerLink` 对这样的客户端照旧断开连接，和 #864 之前一样，客户端显示链路失败、重连；说了自己收多少的客户端照旧只跳过。见 spec 第 3 节。

### 2026-12-19（`sync/oversized-update-too-large`，09 做）

- 存盘链路要写的一段增量超过 1 GiB 时，不再先报"正在重写"、在 Relay 线程上导出一整份快照再发现放不下，直接报"the snapshot to rewrite it with is larger than a log record"（快照包含这段增量，一样放不下）。"正在重写"的 warn 不再列这个起因；卸载时 error 里每个文档的原因写成"the snapshot to rewrite its log with is at least …"（增量超过上限时没有导出快照，只知道它至少这么大）。README 的"消息大小与内存"、部署文档的排错表跟着改。

### 2026-12-19（`sync/deleted-branches-leave`，09 做）

- 有人删掉一个分支以后，Hub 丢掉这个分支的文档，不再在每个 `Hello` 周期把它重发给每个客户端（以前一直重发整个分支文档）。存盘链路删掉 Hub 自己在工程目录里的日志，重启后不再加载。见 spec 5.7。

### 2026-12-19（`sync/hub-join-stack`，09 做）

- 从 Hub 加入的人拿到共享的人的层叠顺序和路径映射：存在历史文档里（`layout`），Hub 照常转发和保存，不用改。旧版 Hub 也一样转发。见 spec 2.5。

## 请求（其他工作流在这里留言）

### 来自 09 collab/sync（2026-11-20）

09 这边已经准备好了，服务端可以直接用（`crates/bae-sync`，规格见 `docs/spec/sync.md`）：

- **协议和中继逻辑**：`bae_sync::Relay` 是不含网络的 Hub 核心：每个连接 `relay.connect(Box<dyn Transport + Send>)`，定期 `relay.pump()`；它负责增量转发、断线重连后的补齐、在线状态转发（新连接立即收到所有人的状态，连接断开时替它向其他人发"离开"）。持久化用 `relay.docs()`（每个文档 `export_snapshot`）和 `MemDocs::load` / `Relay::with_docs`。一个工程一个 `Relay`。
- **线上格式**：一条协议消息 = 一个 WebSocket 二进制帧（`Message::encode` / `decode`，见 spec 2.3）。服务端只需要给每个 axum WebSocket 连接实现 `Transport`（例如用 tokio 的 mpsc 通道桥接到跑 `Relay` 的任务或线程）。
- **客户端约定**（spec 3.1）：URL `ws://<主机>:<端口>/<路径>`，路径/查询参数怎么选工程由你们定；团队 token 放在 `Authorization: Bearer <token>`，拒绝时请回 HTTP 401；目前只用 `ws://`（局域网）。客户端会每 5 秒发 `Hello`、每 5 秒发在线状态心跳，Hub 不需要另做应用层心跳，WebSocket ping 可选。
- **参考实现**：`crates/bae-sync/tests/hub.rs` 的 `TestHub`（阻塞式，几十行，用 `HubTransport::accept`）展示了完整流程，验收测试里回环延迟中位数 2.9 ms。

