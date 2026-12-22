# 工程文件格式

> 状态：格式版本 1（工作流 02 的 PR C）。代码：`crates/bae-model/src/project.rs`、`asset.rs`。架构依据：`docs/ARCHITECTURE.md` 第 4.6、16 节。

## 1. 目录包 `.bae`

```text
MyFilm.bae/
  project.json                       工程清单
  sublayers/<工程层 ID>.loro          每个工程层一个 Loro 快照；ID 里的 / 变成子目录
                                     （anim/shot010 → sublayers/anim/shot010.loro）
  updates/<工程层>/<客户端>.log        共享目录协同的增量日志（09 负责，预留）
  assets/                            工程内素材（可选）
  cache/                             代理、缩略图、渲染缓存，可删，不进版本
```

- 工程层快照的 `meta` 可含 `child_order <父路径>`，用于部分接受提案后跨层交错的子项顺序。没有该项时按原有树顺序合成，详见[数据模型](data-model.md)。
- 每个文件都先写临时文件、同步到磁盘，再改名替换，崩溃或断电不会留下写了一半的文件。
- 保存顺序：先替换各层快照，同步它们所在的目录；再替换 `project.json`（改名后同步工程目录）；最后才删除不在层叠里的旧快照。`project.json` 是提交点：保存在任何一步被打断（崩溃、强杀、断电），磁盘上的清单列出的快照都在，每个是旧版或新版。
- 各层是逐个替换的：中断时可能一部分层是新的、一部分是旧的（跨层的一次提交还没有做）。
- Windows 没有同步目录的操作：NTFS 把改名记进元数据日志、崩溃后按顺序回放，但日志是延迟写的，刚保存完就断电可能丢掉最后几次改名，留下的是被替换的旧文件（完整的：改名前已经 `FlushFileBuffers`），不会出现后面的改名在、前面的不在。FAT、exFAT 盘没有日志，两条都不保证。
- 同步目录是尽力而为：打不开或同步不了目录都不会让保存失败（文件本身的同步失败仍然报错）。不支持同步目录的文件系统（部分网络共享）没有这一步，能保证的和上面 Windows 那条相同。
- 工程层从层叠里删掉后，保存时会删除它残留的 `.loro`。**共享目录除外**（目录里有 `updates/`，见 `sync.md` 第 4 节）：几个人各自保存同一个目录，层叠不在 CRDT 里，本机层叠里没有的快照可能是别人刚加的层，马上会被别人的清单列出，所以共享目录里保存不删任何快照。
- 打开时，清单列着的层没有快照文件：打开失败（`ProjectError::MissingSublayer`，桌面端提示“工程不完整”），不会跳过这个层继续打开。

## 2. `project.json`

```json
{
  "format": "bae.project",
  "version": 1,
  "layer_stack": ["anim/shot010", "root"],
  "path_mappings": [{"from": "Z:/", "to": "/Volumes/NAS/"}]
}
```

- `layer_stack`：强 → 弱。
- `path_mappings`：团队的素材路径映射（见第 5 节），可省略。
- `view`：桌面应用保存时打开着的合成和各自的当前时间（`{"comps": [{"path": "/comps/Comp_1", "time": 0}], "active": "/comps/Comp_1"}`），打开工程时恢复（同 AE）。不是工程数据：不经过命令、不算未保存的修改，可省略；由 `apps/bae/src/view_state.rs` 读写。打包（`bae pack`、`package.pack`）时和其他字段一起带进 `.baez`，打开包时恢复（#131）。
- 不认识的字段原样保留，保存时写回（新版本加的字段不会被旧版本丢掉）。

### 版本与迁移

- `version` 比当前程序支持的新：拒绝打开，提示升级 BAE（不会尝试读取以免损坏）。
- 比当前旧：按 `MIGRATIONS` 依次升级（`v1 → v2 → …`），每一步是对 JSON 的一个函数。格式变化时：版本号 +1，加一个迁移函数和测试。

## 3. 单文件 `.baez`

- zip 容器，内部布局与目录包相同。`project.json` 和 `sublayers/` 用 deflate 压缩；`assets/` 下的文件**不压缩**（stored，可直接定位读取媒体），开启 zip64 支持大文件。
- `Project::open` 可以直接打开 `.baez`，不需要先解包；`extract_baez` 解包成普通目录（只解出安全的相对路径）。
- `Project::write_baez(path, assets)` 写出工程数据和**恰好**这些素材，不保留 `path` 上已有的包里的条目；收集用到的素材、视频裁片由 21 packaging 负责，它调用这个接口。
- `Project::save()`、`save_as()` 保留当前位置那个包里除工程数据（`project.json`、`sublayers/**/*.loro`）以外的所有条目：`assets/`、`fonts/` 和新版本加的其他条目，按原样复制（同样的字节、同样的压缩方式；不整个读进内存，不重新压缩）。层叠里删掉的层，它的快照条目不再写入。`save_as` 到 `.bae` 时把这些条目解到目录里（相对路径照旧能找到）。当前位置的包还在但读不出来：保存失败，原包不动；包已经不在了：只写工程数据。从 `.bae` 保存成 `.baez` 不会把目录里的 `assets/` 打进包（那是打包的事）。
- 写出时先写同目录下的临时文件，同步到磁盘后再改名替换，改名后同步所在目录（尽力而为，同第 1 节）。复制旧包的条目时，改名前先关掉旧包（Windows 不能改名覆盖打开着的文件）。
- 包里带大素材时，每次保存都要把素材整份复制一遍（现在的设计如此）。
- `.baez` 里相对路径（素材、跨工程引用）以 `.baez` 文件所在目录为基准；目录包以 `.bae` 目录本身为基准。

## 4. 跨工程引用

`Reference.project` 是被引用工程相对本工程基准目录的路径（如 `../Library.bae`）。`Project::open` 默认会打开这些工程并挂到 Stage 上（`OpenOptions::load_references`），嵌套最多 8 层，互相引用会被截断；打不开的引用不会让打开失败，`Stage::unresolved_references()` 会列出来。

## 5. 素材引用

`Asset` Prim 上的属性：

| 属性 | 类型 | 说明 |
|---|---|---|
| `file:relative` | string | 相对工程基准目录的路径，`/` 分隔（不在同一卷上时没有） |
| `file:original` | string | 导入时的绝对路径，`/` 分隔，保留 Windows 盘符（`Z:/footage/a.mov`） |
| `file:size` | int | 字节数 |
| `file:mtime` | int | 修改时间，Unix 毫秒 |
| `file:hash` | string | 内容的 BLAKE3（可选，大文件较慢） |

查找顺序（`AssetResolver::resolve`）：相对路径 → 原始绝对路径 → 依次套用路径映射 → 在工程目录和搜索目录里按文件名 + 指纹查找（大小一致；有哈希时哈希也要一致；默认深度 4 层，最多看 2 万个条目）→ 缺失。

重新链接：用户找到一个缺失素材后，`asset::infer_mapping(原路径, 新路径)` 取两条路径相同的尾部，得到前缀映射（如 `Z:/` → `/Volumes/NAS/`），用它可以自动找回同一批搬走的其他素材。`asset.set_file` 命令写入新的引用。

## 6. `bae export-json`

```text
bae export-json <工程>                    合成后的整个工程（所有层平铺、引用展开）
bae export-json <工程> --sublayer <ID>    某个工程层自己的意见
bae export-json <工程> --prim <路径>      合成后的某个 Prim 子树
            [-o 文件] [--compact]
```

输出 `{"format": "bae.export", "version": 1, ...}`，Prim 是 `PrimTree` 的 JSON（见 `data-model.md` 第 3 节）。示例工程：`cargo run -p bae-model --example sample_project -- Sample.bae`。

## 7. 桌面端的副本：自动保存、崩溃恢复副本

代码：`apps/bae/src/autosave.rs`、`emergency.rs`，`document.rs` 的 `write_copy`、`put_in_place`。

- **自动保存**（首选项 > 自动保存）：每隔 N 分钟，工程有未保存的修改、并且和上一份副本不同时，复制一份 `.bae` 到工程旁边的 `BAE Auto-Save/`（或自定义文件夹），名为 `<名字> auto-save <k>.bae`，最多保留“最大项目版本”份。
  - 新副本总是写到一个空着的名字（共 N+1 个名字轮流用），写完、放到位以后才删最旧的一份。任何时刻都有最近 N 份完整的副本，不会出现某个副本的名字暂时不存在或指向写了一半的文件夹。
  - 名字：工程旁边用文件名区分（`Spot` 是 `Spot.bae`，`Spot.baez`、`Spot.aep` 带扩展名）；自定义文件夹里各处的工程混在一起，名字里加一段工程完整路径的标记（`Spot 1a2b3c4d auto-save 1.bae`），同名工程互不覆盖。旧版本按旧规则写的副本不会被删。
  - 无标题工程：有自定义文件夹就放那里，否则放应用数据目录下的 `Auto-Save/`（用显示名，如 `Untitled Project auto-save <k>.bae`；几个无标题工程，包括几个进程同时开着的，共用这 N 个位置）。
  - 写失败：第一次弹出警告（写不进去的原因、每分钟重试、工程本身不受影响），之后的失败显示在状态栏，恢复后状态栏提示一次；失败后一分钟就重试，不等整个间隔。
  - 手动保存重新开始计时，和 After Effects 26 正式版一样（AE 的 Improved Auto-Save 测试版改为从上一次自动保存算起）。另存副本、取消或失败的保存不重新计时。
  - 副本只有工程自己的文件，不带 `.baez` 里嵌入的媒体和字体（每份都带会让副本很大；AE 的自动保存也不复制素材）。从副本打开时，原来的包还在原处就能找到这些媒体，否则显示为缺失，需要重新链接。
  - 命名版本和分支（`history.loro`、`branches/`）随副本一起写；工程自己的这两样读不出来时不写（见第 1 节和 #1060）。
- **崩溃恢复副本**：程序 panic 时，panic hook 把打开的工程写成 `<名字> crash recovery.bae`（放在自动保存文件夹；无标题工程放应用数据目录的 `Crash Recovery/`），崩溃报告记下它的位置，下次启动提供恢复。新副本先写在旁边的临时文件夹里，写完再换上：旧副本先改名到旁边（`.<名字>.replaced-<进程号>`），新副本改名到位，最后删掉旧的。任何时刻都至少有一份完整的副本。
- **强制退出不会留下崩溃恢复副本**：强制退出、`kill -9`、断电、系统崩溃时进程不再执行任何代码，panic hook 不会运行。这时能找回的是最近一份自动保存副本，最多丢失一个自动保存间隔里的修改。
