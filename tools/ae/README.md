# aectl：无人值守驱动 After Effects（macOS）

给开发 Agent 和脚本用：在本机 AE 里执行 ExtendScript，遇到弹框、卡死、崩溃都能自己处理，不需要人去点。

```sh
tools/ae/aectl start                      # 启动并等待脚本可用（一般 2–5 秒）
tools/ae/aectl eval 'app.version'         # 执行一段脚本，stdout 输出 JSON
tools/ae/aectl run path/to/script.jsx     # 执行脚本文件
tools/ae/aectl status | diagnose          # 状态 / 诊断（主线程调用栈、最近报错框原文、崩溃标记）
tools/ae/aectl free                       # AE 现在能不能拿来开文件；不能时说明原因、弹窗内容和开着的工程
tools/ae/aectl stop                       # 不保存关闭工程并结束 AE
```

输出：`{"ok": true|false, "value": "<脚本最后一个表达式的字符串>", "error": {"message", "line", "file"}, "ms": …}`。
退出码：0 成功；1 脚本抛异常；3 出现模态框并已自动恢复（`error.evidence` 是现场文件）；4 超时（按墙钟计；AE 会被重启。osascript 报 `AppleEvent timed out (-1712)` 也按超时处理，因为这时 AE 要么还在跑脚本、要么根本不处理 Apple 事件）；5 osascript 在脚本运行之前就失败了（Apple 事件没送到或被拒绝，`error.message` 带 osascript 的原始报错，立刻返回，不等超时）；6 只有 `free` 用：要人先看一下 AE。测试时可以用环境变量 `BAE_AE_OSASCRIPT` 换掉 osascript。
选项：`--timeout <秒>`（默认 300）；`--force`：允许处理不是 aectl 启动的 AE（可能丢掉别人没保存的工作，慎用）。

## 不开窗口跑脚本：ae_script

```sh
tools/ae/ae_script path/to/script.jsx               # 脚本里用 say(x) 输出一行
tools/ae/ae_script --keys 36,76,36 script.jsx       # 脚本会弹出 AE 自己的窗口时，给它发几个按键
tools/ae/ae_script --plug-ins <文件夹> script.jsx    # 这个 AE 另外带上文件夹里的插件（放进它自己的临时设置文件夹，不用管理员密码）
```

它启动 `aerendercore -noui`，用复制到临时文件夹里的一份设置（环境变量 `CFFIXED_USER_HOME`），跑完就关、就删。一次 4 到 10 秒。能打开、导入、加效果、改参数、存工程、存一帧图片。和 `aectl` 比：不碰开着的 AE、它的设置和磁盘缓存，不用排队，几个可以同时跑，屏幕锁着也能用。

不能做的：没有菜单，`app.executeCommand` 不起作用（所以加不了图层样式）；“应用颜色 LUT”一加就弹选文件的面板，按键到不了那里，要用已经带这个效果的 `.aep`。别的注意事项写在脚本开头。

## 写给 AE 的脚本要遵守

- **不要用 `alert()` / `confirm()` / `prompt()`**：会弹模态框。在 ExtendScript 里这几个全局函数是只读的，没法替换。结果和日志都写进文件或作为返回值。
- **交给 AE 的路径要用真实路径**：`Folder.create()` 碰到符号链接会失败，比如 `/tmp` → `/private/tmp`。请用 `/private/tmp/...`、`Folder.temp` 或主目录，并检查 `create()` 的返回值。
- `aectl` 会自动包上 `app.beginSuppressDialogs()` 和 try/catch，异常不会变成弹框。
- 全局变量可以照常用：脚本在全局作用域里执行（用 `$.evalFile`）。
- **菜单命令要先刷新菜单**：脚本里选中图层后直接 `app.executeCommand(id)` 可能什么都不做（图层 › 图层样式里的命令就是这样：投影 9000 到描边 9008，名字是本地化的，只能按编号）。先调用一次 `app.findMenuCommandId(...)`（查什么都行），AE 按当前选择更新了菜单，命令才生效。不用把 AE 切到前台（AE 26.2.1，见 `crates/bae-interop-ae/tests/aep/build_t27.jsx`）。

## 它处理了哪些情况（都是实际遇到过的）

| 现象 | 原因 | aectl 的做法 |
|---|---|---|
| 启动后弹 "We detected a crash in your last session…"，建议安全模式，脚本调用一直挂着 | 上次 AE 被结束或崩溃，`com.Adobe.After Effects.<版本>.plist` 里留下了 `CrashOccurred` / `ForceQuitOccured` | 启动前删掉这两个标记、`com.Adobe.After Effects` 的 `AppStates` 会话记录，以及 Sentry 残留的 `*.run` |
| "Unable to execute script file. Scripting Plugin is not installed." | AE 还没加载完脚本插件（或者卡在上面那个框）时就发了 DoScript | 用户级 `Scripts/Startup/bae_automation_ready.jsx` 在脚本可用时写出 `ready.json`，等它出现后才发脚本 |
| 启动弹出 "Your disk cache folder … does not have enough available space"（中文版：“磁盘缓存文件夹所在的驱动器没有足够的可用空间……”） | 磁盘剩余空间小于设置的缓存上限 | 有辅助功能权限时，按 PID 确认警告文字和已选中的 `Once Per Session`，只点 `OK`；中文版认“每次会话”和“确定”。同一启动弹框重启一次后再次出现就报错，保留 AE 供手动处理 |
| 弹 "A copy of your project was saved at …/After Effects Crash_N.aep" | 用 `SIGTERM` 结束、甚至正常 `app.quit()`，AE 都会走崩溃流程 | 结束 AE 一律用 `SIGKILL`；`stop` 先不保存关闭工程再结束进程 |
| 脚本里调用了 `alert()` 等 | 原生模态框 | 主线程连续 3 次（约 9 秒）处在阻塞式模态循环里（`OS_Dialog::ModalLoop`、`runModalForWindow`、`_doModalLoop`），就判定卡住：保存现场 → 结束 → 清理 → 下次自动重启 |
| 主线程停在同一个不在执行脚本的调用栈上不动（实际遇到过：挂载磁盘卷时卡在 `DiskArbitration → NetFS → NSXPC` 的同步等待里） | 不是对话框，但 AE 永远不会去执行脚本 | 有脚本在等结果时，连续约 30 秒（10 次采样）主线程调用栈完全一样、并且不在执行 ExtendScript，就判定卡死，按同样的流程恢复。采样什么都没返回时不算（机器忙时 `sample` 会连续失败，2026-12-23 因此误重启过一次） |
| 调用方的脚本超时后，下一个调用方也跟着超时 | osascript 放弃等待之后，AE 仍在执行那段脚本，后来的脚本只能排在它后面 | 超时就保存现场、结束 AE、清理，然后才放锁，下一个调用方会拿到一个干净的 AE。`--timeout` 要按脚本的实际耗时留足余量 |
| 长脚本运行时主线程出现 `runModalSession`（里面会调 `_doModalLoop`） | AE 在跑长操作时一边处理一边刷新界面，并没有在等人点 | 不算卡住 |
| 弹出“脚本正在运行”一类的报错框，而那时没有脚本出错（2026-12-23） | 上一段脚本还在跑，又发来一段。调用方提前退出后就会这样 | 发脚本之前先看 AE 是不是还在跑别人发的脚本：等它最多 60 秒，还没完就报错，什么都不发 |
| AE 被结束后一直不消失，`ps` 里状态是 `UE`；`aectl status` 仍说在运行，脚本全部超时，新的 AE 也起不来（2026-12-19） | AE 被杀时，Adobe 的崩溃报告程序（`AdobeCrashReport -p <AE 的 pid>`）已经挂在它上面等人点窗口，被杀的 AE 只能停在退出状态 | 状态带 `E`（正在退出）的 AE 不算在运行，`status` 在 `exiting` 里列出它；结束 AE 之后，把挂在它上面的崩溃报告程序也结束（先 TERM，一秒后 KILL），再等 AE 真正消失；`start` 先这样清掉正在退出的 AE。最多等 20 秒（`BAE_AE_EXIT_WAIT`），等不到就报错，写明 AE 的状态，不会无限等 |
| 需要"允许脚本写入文件和访问网络" | 偏好 `Pref_SCRIPTING_FILE_NETWORK_SECURITY` | AE 关着的时候由 `aectl install` 打开（会先备份） |

检测卡死不需要辅助功能权限：用 `sample <pid>` 读主线程调用栈。对话框原文取自 AE 的 Sentry breadcrumb（`AEErrorDialog`）。每次恢复前，现场都会存到 `/private/tmp/bae-ae-automation/recoveries/`。

## 已知问题

- **aerender 又能用了，但要当心**（2026-12-24，AE 26.2.1，macOS 27；2026-11-20 时它卡在 Adobe 授权库里，所以那时改在运行着的 AE 里用渲染队列渲染，见 `docs/test-reports/m4/scripts/ae_time.jsx`）：
  - 又卡在授权库里时，**不要去改任何授权相关的文件或设置**，用上面渲染队列的办法。
  - 一打开 **H.264** 素材就卡住：CPU 一直满，停在 MainConcept 的 AVC 解码器里，几分钟也不出帧。文件是谁编的都一样（ffmpeg 的 x264 也是）。用 ProRes。
  - 卡住时要自己结束：`aerender` 先结束，它带起来的 `aerendercore` 可能还在，两个都要 `kill -9`。只结束自己起的。
  - 中文版的模板名是中文的，带 Alpha 的 TIFF 那个末尾有一个空格：`-RStemplate "最佳设置" -OMtemplate "带有 Alpha 的 TIFF 序列 "`。
  - 它每秒才看一次渲染有没有完，计时要看最后一个文件的写入时间，不要看它什么时候退出。
  - 它会读写 AE 的磁盘缓存，渲染设置选“只读”也一样：同一个工程第二次快几倍。计时用 `tools/ae-compare` 里的办法，每次换一份数值差一点点的 `.aep`。
- **计时前要清 AE 的缓存**：AE 会复用内存和磁盘缓存里已经渲好的帧，同一个合成第二次渲染会明显变快。测速时每次先 `app.purge(PurgeTarget.ALL_CACHES)`。
- **ExtendScript 里不要把 Error 对象直接和字符串拼接**：`"x" + e` 在 AE 里会再抛一个"Object of type Error found where a Number, Array, or Property is needed"，用 `e.message`。
- **AE 的输出模块格式在脚本里是只读的**，本机也没有 PNG 输出模板（只有 `TIFF Sequence with Alpha` 等），要 PNG 只能用 `comp.saveFrameToPng`，而且它返回时文件还没写完，要用新的 `File` 对象轮询 `exists` 和 `length`。

## macOS 多实例实测（2026-11-24）

在 macOS 26.7.3 上，`open -n -g -a "Adobe After Effects 2026"` 能为 AE 26.2.1 启动新的 PID。实测用启动环境标记区分两个 `codex-multi` 测试进程，只向标记匹配的进程发脚本和 SIGKILL。默认进程一直保留。

| 检查项 | 结果 |
|---|---|
| 启动和弹框 | 单个额外进程加载了脚本，随后主线程卡在 `CEggApp::Dawdle → AnnoyUserPlus → ModalLoop`。同时启动两个额外进程时，两者都在 `CEggApp::BirthPrefs → ModalLoop` 阻塞，尚未到启动脚本阶段。 |
| 首选项和恢复 | 常规启动打开同一用户的 AE 26.2 首选项目录，两个进程也使用同一个版本下的 Sentry 数据库目录，分别创建会话记录。现有恢复会清理用户级崩溃标志及会话记录，影响范围超过单个 PID。给测试进程设置独立的 `HOME` 和 `CFFIXED_USER_HOME` 后，Sentry 路径移入临时目录，AE 仍卡在 `BirthPrefs`，临时目录里的启动脚本没有写出就绪文件。 |
| 磁盘缓存和自动保存 | 常规启动读取同一份首选项，其中磁盘缓存根目录为 `~/Library/Caches`，`open -n` 本身不会分配缓存目录。AE 的自动保存按首选项，可以放在项目旁边或指定目录，分别保存到独立的项目目录可以隔开项目旁的自动保存。双实例启动被弹框阻塞，未验证缓存写入和自动保存。 [Adobe 首选项说明](https://helpx.adobe.com/after-effects/desktop/get-started/preferences-and-settings/preferences.html) |
| 脚本路由 | `tell application id ...` 按 bundle ID 定位，两个实例的 ID 相同，无法用这条语句选 PID。为避免请求落到默认 AE，实测只用 `osascript -l JavaScript` 通过 `NSAppleEventDescriptor.descriptorWithProcessIdentifier` 直接指定测试 PID，`DoScript` 写出的启动标记与目标一致。`DoScriptFile` 在双实例启动模态框期间收到事件回复，但没有产出脚本写入的结果。 [AppleScript 应用寻址](https://developer.apple.com/library/archive/documentation/AppleScript/Conceptual/AppleScriptLangGuide/reference/ASLR_classes.html) · [Apple Event PID 寻址](https://developer.apple.com/documentation/applicationservices/apple_event_manager/1542936-typekernelprocessid) |

这台 Mac 继续使用单实例排队。文件收件箱也依赖 AE 先运行启动脚本，无法解决上述启动阻塞。启动这一关没有通过，因此两路各 20 次 eval、并行渲染和独立崩溃恢复均未验证。

## Worker 排队

运行 golden 或批量操作时，用 `aectl lock` 把整组操作放在同一把共享锁里：

```sh
tools/ae/aectl lock -- tools/ae/aectl eval 'app.version'
tools/ae/aectl lock --lock-timeout 600 -- bash path/to/golden.sh
```

单次 `start` / `eval` / `run` / `stop` / `clean` / `install` 也会通过原子创建 `/private/tmp/bae-locks/ae.lock` 排队，避免插入其他 worker 的多步会话。用 `aectl lock` 启动的子命令会识别继承的持锁标记，直接进入原有的单次调用锁 `/private/tmp/bae-ae-automation/lock.d`。原来手动创建共享锁的脚本需要改用 `aectl lock` 包裹。

### 脚本留下的工程会自动关掉

脚本建了工程、没存也没关，`aectl free` 就会说“有没保存的修改”，别人一直用不了 AE（2026-12-23 发生过）。所以锁结束时，aectl 会把这个工程不保存关掉，并在 stderr 说一句。`aectl lock` 是整组命令结束时关；单独的 `eval` / `run` 是那一次调用结束时关，出错也关。

只关符合全部条件的工程，有一条不符合就原样留着：

- 锁开始后第一段脚本运行之前，AE 里是空的（没有文件、没有条目、没有修改）；
- 之后的改动都来自这把锁里的脚本。每段脚本结束时记下 `app.project.revision`，它每改一次就加一，所以有人在 AE 里手动动过就看得出来；
- 有没保存的修改。脚本自己存过盘的工程不挡别人，不关。

几次调用要接着用同一个没存盘的工程，就放进 `aectl lock -- …`，锁没结束之前不会关。`saveFrameToPng` 刚发出去就关工程不影响写图（实测 4K）。

默认最多等 30 分钟，等待超时返回 1。`aectl lock` 返回所执行命令的退出码，命令结束时释放锁。若持锁进程被 SIGKILL，锁会留下来；等锁的 aectl 发现持有者已经不在，会说出它的 pid 和清理命令，但不自己清：它启动的任务可能还在用 AE。确认那些任务也退出后，再清理遗留的锁。

## 在 AE 里打开 BAE 写的 .aep（aep_check）

BAE 写出的 `.aep` 如果有错，AE 可能报“文件已损坏”，也可能在读的时候一直分配内存、卡住不动（#1087 遇到过：关键帧记录长度不对，AE 停在 `TDBp_ConvertFromKeyDiskList`，内存涨到几百 GB 的虚拟地址，拖住了整台机器）。验证这类文件一律用 `aep_check`，不要直接 `app.open()`：

```sh
tools/ae/aep_check --out /private/tmp/rb original.aep written.aep   # 一个文件一行 JSON
tools/ae/aep_readback_diff.py /private/tmp/rb/original.aep.json /private/tmp/rb/written.aep.json
```

- **不动别人在用的 AE。** 开文件会把 AE 里开着的工程不保存就关掉，所以每个文件打开之前先问 `aectl free`。下面几种情况直接停下，后面的文件也不开，打印弹窗的文字和 AE 里开着的工程名（标题末尾有 `*` 是有没保存的修改），由人决定，退出码 6，`status` 是 `not free`：AE 不是 `aectl` 启动的；有弹窗在等人点；还有别的脚本在跑；开着的工程有没保存的修改。没有 `--force`：那台 AE 确实可以不要时，由人自己保存或关掉工程、点掉弹窗，或者 `aectl stop --force`。自己的脚本用完 AE 后要关掉工程（`app.project.close(CloseOptions.DO_NOT_SAVE_CHANGES)`），否则下一个 `aep_check` 会停下来。弹窗文字和工程名靠辅助功能权限读取，没有权限时只说原因，不会弹出申请权限的窗口。
- 一次只开一个文件，每个文件单独拿一次 AE 锁（正常几秒，最长是超时加上结束、重启 AE 的时间），不会连续占着锁。
- 每个文件有脚本超时（`--timeout`，默认 40 秒）和一个看门狗：每秒看一次 AE 的内存（`ps -o rss`），比打开前多出 `--rss-limit-mb`（默认 4096）就结束 AE。按增量算，是因为渲染过的 AE 本来就可能占好几 GB。超时也结束 AE。结束时一并结束挂在它上面的 `AdobeCrashReport -p <AE 的 pid>`（不结束它，被杀的 AE 会一直停在退出状态，新的 AE 起不来），然后启动一个干净的 AE 再开下一个文件。
- 输出的 `status`：`ok` 打开了；`error` AE 报错（`result.error.message` 是 AE 的原话，例如“文件已损坏”）；`timeout`、`memory` 是被看门狗结束的。全部 `ok` 时退出码为 0。
- 读回的内容（`aep_readback.jsx`）：工程、文件夹、素材、合成、图层、蒙版各自的 `settings`，是脚本能读到的全部设置（工程设置、解释素材、合成设置、图层的开关和各列），名字就是 AE 脚本里的名字；合成和图层的标记；每个素材项的文件、尺寸、时长、帧率、是否静帧、是否缺失、改写的帧率和有无 Alpha；每个合成的尺寸、时长、帧率和图层；每个图层上有关键帧、有表达式或者值不是默认值的属性，按 matchName 路径列出值、表达式和每个关键帧的时间、值、插值方式、缓动、空间切线和标签颜色（路径给出顶点和切线，文字给出整段文字的全部设置，图层和蒙版引用给出序号）；图层样式加了哪些、每个开没开、整组开没开（`layerStyles`，脚本只能这样看到全用默认值的样式）；每个 AV 图层的品质、采样、保留基础透明度和帧混合方式。
- `aep_readback_diff.py` 按素材和合成的编号加名字（对不上就只按名字）、图层序号和属性路径比较两份读回，小数容差 0.001，整数要相等（AE 的选项是相邻的整数）。只有一边算作“改过”的属性，拿另一边没改时的值（读回里的 `unset`）来比，有差异时逐条列出并返回 1。BAE 新写的工程会把合成放进一个以文件命名的文件夹，所以不比较项目里的条目数。
- 先拿一个已知没问题的文件（例如 AE 自己存的工程）跑一次，确认 AE 能正常打开和读回，再开可疑的文件。

### 随机改、存、让 AE 逐个打开（aep_random_edits）

```sh
tools/ae/aep_random_edits                      # 一个新种子，约一分钟
tools/ae/aep_random_edits --seeds 7..9         # 指定种子（不含 9），改动和上次完全一样
tools/ae/aep_random_edits --only t32 --each 1  # 只跑一个工程，每改一步就存一次、查一次
tools/ae/aep_random_edits --projects <目录>    # 换成目录里的 .aep（不在仓库里的工程）
tools/ae/aep_random_edits --no-ae              # 只跑 BAE 自己的检查，不用 AE
tools/ae/aep_random_edits --no-pictures        # 不做最后一步“让 AE 画出来”（要编译整个应用）
tools/ae/aep_random_edits --read-again         # 不重新改，只让 AE 再读一遍上次的文件
```

改了 `.aep` 的读写之后跑它。它做四件事：

1. 编译并运行 `crates/bae-interop-ae/tests/edit_aep.rs` 里的随机修改测试：打开 `tests/aep` 里的每个工程，随机改 240 步（`--steps`），每 10 步（`--each`）存一次。存的时候查：内容齐不齐、编号重不重、读回来是不是一样。每个工程留下最后一次存的两个文件：`<工程>_edited.aep` 是把改动写进 AE 原来的文件，`<工程>_new.aep` 是同一个工程整个重新写一份。
2. AE 一个接一个打开所有文件（有些错误只有接着上一个工程打开时才出现），读回脚本能看到的全部内容。
3. 比较两个文件在 AE 里是不是一样。原来的文件里有、BAE 不认识的内容，重新写时会丢，就是在这里查出来的。
4. 运行下面的 `aep_pictures`。`--only`、`--projects`、`--read-again` 不做这一步。

每种差异只列一次，写明出现了几次、第一次在哪里。有问题时退出码是 1，最后一行是重现用的命令。文件和日志在 `target/aep-random-edits`（`--out` 换地方），下次运行会清掉。编译用环境变量 `BAE_CARGO` 指定的命令，没有就用 `cargo`。每次最多占 AE 约 4 分钟，文件多时分几次，中间让出锁。AE 有人在用时停下，规则和 `aep_check` 一样。

AE 停在某个文件上时，报告里写的是那个文件；先单独跑一次它再下结论（2026-12-23 有一次是 `aectl` 误判，不是文件的问题）。

### 让 AE 画出来，和 BAE 比（aep_pictures）

```sh
tools/ae/aep_pictures --aerender # 每种图层画一帧，编译完约一分钟；用 aerender 画，不碰开着的 AE
tools/ae/aep_pictures            # 同样的，用 AE 的窗口画
tools/ae/aep_pictures --all      # 同时列出每个合成差多少
tools/ae/aep_pictures --again    # 不重新做工程，只让 AE 再画一遍上次的文件
tools/ae/aep_pictures --compare  # 不用 AE，只比较上次的两组图
tools/ae/aep_pictures --aerender --only 3d --all   # 只看三维的那个工程（工程照样都做）
```

读回的数值全对，不等于画得出来：0.2.0 的形状图层在 AE 里读回来样样都对，画面是空的（#1761）。改了 `.aep` 的写法、加了新的图层类型或者新建图层的做法之后跑它。它做三件事：

1. 编译并运行 `crates/bae-shell/src/acceptance/ae_pictures.rs` 里的测试：用 BAE 的命令给每种图层各建一个合成（纯色、形状、文字、素材、预合成，各带蒙版、图层样式、效果、3D、缩放、关键帧；空对象、调整、摄像机、灯光、3D 网格、灯光照着的 3D 网格、遮罩、折叠的预合成），每种得到形状图层的做法也各一个（钢笔、菜单、复制、拆分、从文字、从矢量图层、脚本、预合成）。新工程做一遍，从 AE 来的工程里再做一遍，都存成 `.aep`，并留下 BAE 画的图。另有一个设了工作空间的工程（`managed.aep`），里面只有素材，看颜色换算得对不对。最后把新工程里几种图层的内容换掉再存一份（`z_changed.aep`）：AE 刚画过这些图层，要画出新内容，不能拿缓存里的旧画面。`in_3d.aep` 是三维的（`scenes_3d.js`，41 个合成）：摄像机、灯光、材质、阴影、景深、父子关系、三维预合成。摄像机和灯光朝向丢了（#2059）只有这样比画面才看得出来，读回来的数值和 BAE 自己再打开都是对的。这个测试平时也跑：不用 AE，只查存了再打开画面变没变。
2. AE 打开这些文件，把这些合成一个一个画成 PNG（`saveFrameToPng`）。`--aerender` 时，每个工程里有一个合成 `frames`，每个合成占一帧，一次渲完；只结束自己启动的进程。AE 画过的图按文件内容存在 `~/Library/Caches/bae-aep-pictures`：工程文件一个字节没变，就用存着的，不再让 AE 画。
3. 逐个比较。AE 一个像素都没画、画的是空图，或者和 BAE 明显不一样，就算错，退出码 1。比的是每 4×4 像素的平均值，边缘抗锯齿的细小差别不算。已经知道为什么不一样的，列在脚本的 `KNOWN` 里，写明原因，只要求 AE 画得出东西。现在有一个：表情符号 AE 用自带的字体，图案和系统的不一样。

加新图层类型时，在那个测试的 `make` 里加一个合成就行，三维的加在 `scenes_3d.js`。发布前跑一次。文件和图在 `target/aep-pictures`（`--out` 换地方）。AE 有人在用时停下，规则和 `aep_check` 一样。

### AE 能不能另存（`--save-copy`）

AE 能打开的 `.aep` 不一定能保存：缺了 AE 要的结构时，`Project.save()` 返回 `false`、什么文件都不写，菜单里的“保存”也一样，没有对话框、也不写日志（AE 26.2.1，2026-12-20）。用户在 AE 里改完按保存，什么都没存下来。所以 BAE 写的工程还要核对 AE 能另存：

```sh
tools/ae/aep_check --save-copy /private/tmp/saved written.aep   # 读回里的 savedCopy 为 true 才算存下来
```

AE 把打开的工程另存到 `<目录>/<文件名>`。另存出来的文件是 AE 写的，不进仓库。全部对照工程的固定核对：

```sh
BAE_NEW_AEP_OUT=/private/tmp/new bcargo test -p bae-interop-ae --test import new_aep_files_for_after_effects_to_save
tools/ae/aep_resave /private/tmp/saved /private/tmp/new/{paths,puppet,t2,t33}_bae.aep   # 挑改到的，每个 6 到 10 秒
BAE_AE_SAVED_COPIES=/private/tmp/saved bcargo test -p bae-interop-ae --test import what_ae_saves_of_new_aep_files_reads_back_the_same
```

`aep_resave` 用 `aerender` 让 AE 打开、画一帧、再存一次，不碰正开着的 AE；存过的留在 `~/Library/Caches/bae-aep-saved`，文件一个字节没变就用留着的，不再开 AE。没有合成的工程（`formats`）它存不了，用 `aep_check --save-copy`。AE 画过再存时自己会改两样东西，对 AE 自己写的工程也一样，所以不比：木偶的网格（重新算）和蒙版羽化点的转角（−0.25 存成 0.5）。

第一步把 `tests/aep` 里 BAE 写得出的每个工程写成 `<名字>_bae.aep`，最后一步把 AE 另存的文件读回，和原工程逐个属性比较（效果按在效果栈里的位置比，因为 AE 会把没改过名的效果存成它自己语言的名字；AE 存盘时略去的、值等于默认值的属性算作一致）。应用里按冒烟清单建的工程：`BAE_SMOKE_AEP_OUT=<文件> bcargo test -p bae-shell --lib -- a_new_comp_with_footage` 把另存的 `.aep` 复制出来。

第一步还多写一个 `t26_keys_bae.aep`：t26 改成脚本做不出来的关键帧（色阶每个关键帧、每个通道都不同，曲线第二个关键帧在四个通道上各有一条曲线），读回时和 BAE 自己读这个文件的结果比较。

脚本读不到的数据（色阶、曲线、色相/饱和度的设置）也靠它逐字节核对，同一个目录再跑：

```sh
BAE_AE_SAVED_COPIES=/private/tmp/saved bcargo test -p bae-interop-ae --test aep_layout what_ae_saves_of_effect_data_is_aes_own_data
```

它比较 AE 另存出来的 t11、t26、levels_channels、hue_saturation 里色阶、曲线、色相/饱和度的数据（`aRbp`，含曲线的 256 级查找表）和原工程里 AE 自己写的。曲线里只有编辑器状态不比：每个通道选中的点（BAE 写“没有选中”），以及点数之后没用到的槽位（AE 留着没清的内存）。

### 图层样式

BAE 自己的图层样式写成 AE 的图层样式组。参考工程 t27 由 `build_t27.jsx` 生成（每种样式全用默认值、改过的值、关键帧、表达式、关掉的样式、整组关掉、混合选项、渐变、每个属性都改过）。核对：

```sh
BAE_NEW_AEP_OUT=/private/tmp/new bcargo test -p bae-interop-ae --test aep_layout -- new_aep_with_layer_styles layer_styles_added
gzip -dc crates/bae-interop-ae/tests/aep/t27.aep.gz > /private/tmp/t27.aep
tools/ae/aep_check --save-copy /private/tmp/saved --out /private/tmp/rb /private/tmp/t27.aep /private/tmp/new/t27_styles.aep /private/tmp/new/t2_styles_edited.aep
tools/ae/aep_readback_diff.py /private/tmp/rb/t27.aep.json /private/tmp/rb/t27_styles.aep.json
BAE_AE_SAVED_COPIES=/private/tmp/saved bcargo test -p bae-interop-ae --test aep_layout -- what_ae_saves_of_bae_layer_styles_is_aes_own
```

`t27_styles.aep` 是 BAE 按 t27 的样式写的新工程，`t2_styles_edited.aep` 是从 AE 打开 t2、在一个图层上加了样式再存回去的工程。读回比较样式的开关、值、关键帧和表达式；最后一步比较 AE 另存出来的图层样式组和 t27 里 AE 自己写的，逐字节一致（线性关键帧的缓入缓出除外：AE 不存，BAE 读成 16.67% 再写回去，所有属性都这样）。

## 测试

- `bash tools/ae/tests/shared_lock.sh` 检查单次调用等待会话锁、子调用继承会话锁、超时、退出码及释放行为。它在临时目录中运行，无需启动 AE。
- `bash tools/ae/tests/leftover_project.sh` 检查脚本留下的工程在锁结束时关掉，而原来就开着的、别人手动动过的都不关。它用 `fake_ae.js` 代替 AE，十一种情况同时跑，约 3 秒，不碰真的 AE。
- `bash tools/ae/tests/free.sh` 检查 `aectl free` 和 `aep_check` 在上面几种情况下停手、说清弹窗和工程，以及忙着跑脚本的 AE 不会被当成有弹窗。它用编出来的调用栈和窗口，不碰真的 AE。
- `bash tools/ae/tests/exiting_ae.sh` 检查正在退出的 AE 不算在运行、结束 AE 时一并结束挂在它上面的崩溃报告程序、以及别的原因让 AE 不消失时按时报错。它用假的 `ps`（`BAE_AE_PS`）和 `sleep` 进程代替 AE 和崩溃报告程序，不碰真的 AE；要单独调用 aectl 里的函数时设 `BAE_AE_SOURCE_ONLY=1` 再 `source tools/ae/aectl status`。
- `tools/ae/aectl lock -- bash tools/ae/tests/osascript_exit.sh` 检查 osascript 提前失败和 -1712 超时处理（退出码分别是 5 和 4）。需要本机装有 AE，会结束一次 AE，下一条正常 eval 会重新启动它。

## 限制

- 只支持 macOS。Windows 版以后再说（AfterFX.exe `-r` / COM）。
- 恢复时会丢掉 AE 里没保存的内容。自动化脚本应该自己保存需要的结果。
- 用完 AE 后让它继续运行，供后续调用复用。`stop` 留给需要恢复 AE 的情形。
