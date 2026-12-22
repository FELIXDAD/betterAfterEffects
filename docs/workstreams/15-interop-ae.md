# 15 · AE 工程互转

| 项 | 内容 |
|---|---|
| 分支 | `interop/ae` |
| Orca 工作区 | `bae-15-interop-ae` |
| 阶段 | P0 起步（脚本和交换格式先做），Rust 部分在 02 合并后开始 |
| 依赖 | 02（Prim schema）；效果映射依赖 07 |
| 负责目录 | `crates/bae-interop-ae/`、`bridges/ae/`、`docs/interop/ae-*` |

## 目标

AE 工程能进来，也能回去。让团队里只用 AE 的人照常工作，工程交接不丢东西；丢了什么也要明确告诉用户。

## 要做

- **交换格式**：`docs/interop/bae-interchange.md` + JSON Schema。尽量直接采用 BAE 的 Prim JSON（与 02 对齐），另外附带素材清单。
- **AE 导出脚本（`bridges/ae/`，ExtendScript / ES3，支持 AE CC 2018 及以上）**：遍历工程，导出合成、图层、变换、关键帧（含时间缓动和空间切线）、表达式文本、遮罩、形状图层内容、文字（含动画器）、效果（matchName + 参数）、标记、素材引用，并可选收集素材文件。
- **AE 导入脚本**：读取 BAE 交换文件，在 AE 里重建工程。
- **BAE 侧导入导出器（`bae-interop-ae`）**：交换 JSON ↔ Stage（通过命令）；效果 matchName 映射（与 07 共用 `docs/interop/ae-effects.md`）；不支持的特性自动降级，并生成导入报告，列出丢了什么。
- **直接读取 .aep（第二阶段）**：基于公开的 RIFX 逆向资料，只读，先支持结构（合成、图层、关键帧），没装 AE 的人也能打开。
- **Lottie**：导入和导出 bodymovin JSON。
- **对照表**：`docs/interop/ae-mapping.md`，列出 AE 每个功能在 BAE 里的支持程度（完全 / 近似 / 不支持）。
- **测试工程集**：自己制作一组 AE 测试工程（不使用来源不明的商业模板），做往返测试：AE → BAE → AE 结果一致。

## P0 阶段先做（不依赖 Rust 代码）

1. AE 导出脚本 v0：合成、图层、变换关键帧、形状、文字。
2. 交换格式草案，交给 02 对齐 Prim schema。
3. 帮 03 导出一组关键帧和表达式的数值样例，用于动画求值的对照测试。

## 对外接口

- `import_ae_interchange(path) -> 命令批次`、`export_ae_jsx(stage) -> .jsx`
- 导入报告的数据结构（给界面显示）。

## 验收

- M1：一个包含形状、文字、关键帧缓动、预合成、常用效果的 AE 工程，导入后画面与 AE 渲染结果肉眼一致。
- 往返测试：AE → BAE → AE，关键帧数值误差 < 1e-3。
- 导入报告准确列出所有未支持的项目。

## 不做

- 兼容 AE 第三方插件效果（只记录 matchName 并在报告中标出）。

## 进度

- Windows 上已验证以原始块树为底的增量写回、同目录备份与替换。无修改往返保持原字节。修改关键帧、表达式所用的旋转值、滑块和名称并插入图层后，AE 26 重开五层，三帧与等价新工程相同。保存入口由界面阶段接入。

- 2026-12-03，Windows 5090 实测 AE 26 编号图片序列。AEP 导入器从目录别名和序号字段还原首帧路径、起始编号与命名模式。AE 实建的四组 PNG、JPEG、TIFF 序列均能定位。另一个同时引用 NAS 图片与三帧序列的合成，在 BAE 保存重开、移开源目录后重开 BAEZ、手动重链接首帧后，第 0–2 帧的序列区域均与 AE 逐像素一致。单独移开中间帧时，第 1 帧出现缺帧彩条，第 2 帧仍显示第三张图片。

- 2026-11-24，`tools/aectl-multi-instance` 实测 AE 26.2.1。macOS 能创建额外 PID，但测试进程在共用首选项时卡在启动模态框，临时 HOME 也未能进入启动脚本。工具保留单实例，新增 `aectl lock` 供 worker 对整组 golden 操作排队，详见 [aectl 调研记录](../../tools/ae/README.md#macos-多实例实测2026-11-24)。

- [x] 导出脚本 v0（`bridges/ae/bae-export.jsx`）：合成、图层、变换关键帧（时间缓动、空间切线、连续/自动贝塞尔/漂浮、标签）、表达式、遮罩、形状内容、文字（源文本、动画器、选择器）、效果（matchName + 参数，含图层/遮罩参数）、标记、素材清单与收集、导出报告。模拟 DOM 测试（`bridges/ae/tests/`，约 1.8 万项检查 + 金样）；已在 AE 26.2.1 上实测（见下）。
- [x] 交换格式草案 v0.1（`docs/interop/bae-interchange.md` + `bae-interchange.schema.json`）：容器直接用 02 的 `PrimTree`/`AttrSpec`/`Keyframe`/`Value` JSON；AE 属性名用可逆编码的 `ae:` 名字。用 dev 上的 `bae-model` 实测：示例文件经 `Op::RestorePrim` 写入 Sublayer、读回、重新序列化逐字段一致（`text_document` 除外，见请求）；素材 Prim 带 02 的 `file:*` 引用属性，`AssetFile::from_prim` 能直接读。向 02 报告的 `PrimTree` 反序列化 bug 已在 PR #9 修复并复核。
- [x] 给 03 的对照样例：格式（`docs/interop/ae-anim-samples.md` + schema）、62 个用例（`bridges/ae/samples/anim-cases.json`，由 `gen_anim_cases.py` 生成）、AE 采样脚本 `bridges/ae/bae-anim-samples.jsx`。AE 26.2.1 参考数据已生成并提交（`bridges/ae/samples/anim-samples.ae-26.json`）。
- [x] 真机一键实测脚本 `bridges/ae/tests/ae/run-in-ae.jsx`（T1 场景、T4 时间基准、T8 对照用例；全程不弹框，用 `tools/ae/aectl` 运行）。
- [ ] BAE 侧导入器（`crates/bae-interop-ae`，02 已合并，可以开始）
- [ ] 导回 AE 的 .jsx（`bae-anim-samples.jsx` 里的 `applyAttr` 是它的雏形）
- [ ] Lottie
- [ ] .aep 直接读取

### 真机实测（AE 26.2.1，macOS，2026-11-20）

- 用 `tools/ae/aectl` 跑 `run-in-ae.jsx`：21 步全部通过，62 个对照用例全部成功，约 2 秒。结果已提交：`bridges/ae/examples/ae26-fixture.bae-interchange.json`、`bridges/ae/samples/anim-samples.ae-26.json`。真机导出能被 dev 上的 `bae-model` 直接读回（1757 个属性）。
- T4 确认：`keyTime()` 返回合成时间（图层开始时间偏移、伸缩 200% 都一样），`key_time_base = "comp"` 不用改。
- 实测发现并已修复：颜色控制的 `isSpatial` 报 true 导致 3 个颜色用例失败（改成按值类型判断）；文字可变字体轴的值类型是手册里没有的 161（改成按值的形状导出，每种只报一次警告）；macOS 上文件默认 CR 换行；`/tmp` 是符号链接导致 `Folder.create()` 失败；ExtendScript 数组越大 `push` 越慢，把 400 KB 的 JSON 拼进一个数组要 50 秒（改成每层各自拼接后降到 1 秒以内）；用例 `expr_vector_position` 在二维图层上用了 `value[2]`。
- 新发现，已告知 02/03：AE 的 29.97 / 23.976 按 `n / 29.97` 计帧（内部 2997/100），不是 30000/1001，时间不是整数 flicks（交换格式 4.2 写了导入时的吸附规则）。
- 还没测：其他 AE 版本、Windows、README 的 T2/T3/T5/T6/T7 手动项。

### 与 02 Prim schema v1 对齐（交换格式 v0.2，2026-11-20）

- 设置项改用 02 schema 的名字、值类型和枚举 token（`time`、`frame_rate`、`text_document`、`bit_depth`、`track_matte: none`、`auto_orient: off`、素材 `kind: footage`、`solid_color`、`light:type`、`sampling`……），02 没有的 AE 专有设置写成 `ae:<脚本接口属性名>`；效果参数写成 `param:NNNN`；遮罩羽化点按 02 的 `FeatherPoint` 导出（不再进「不支持」）。
- 属性树（变换、遮罩路径、文字源文本、形状参数）仍是 `ae:` + matchName，导入器查 02 schema 映射；关键帧仍是合成时间，导入器按 02 的约定换成图层时间。
- 用 dev 上的 `bae-model` 实测：示例直接反序列化（不再替换 `text_document`），02 schema 认识的 453 个属性都通过 `schema::check_value`（只有夹具里故意构造的未知遮罩模式不通过），`RestorePrim` 往返一致。

### 等于默认值的效果参数（2026-12-22，反馈 21）

- AE 不把等于默认值的效果参数写进 `.aep`。导入时按工程自带的参数定义补上，规则和依据在 `docs/interop/ae-legacy-projects.md` 第 7 条。294 个内置效果、2992 个参数和 AE 26.2.1 读到的值全部一致。
- 图层参数分清“本图层”“无”“某个图层”，蒙版参数知道默认是第几个（`ParamFlags::default_ref`），读、写、插件、界面共用。BAE 里新加描边效果，也和 AE 一样默认选第一个蒙版。
- 描边、涂写、勾画、写入、绘画、音频频谱和波形可以画到图层内容以外（蒙版外侧、文字框外面），和 AE 一样。

### 基本图形：每一种属性都读进来（2026-12-22）

- 形状里的属性（填充色、矩形大小、组的变换）、效果的合成选项、素材替换，以前读 `.aep` 时标成“读不了”，预合成上给它们的值也丢，画面是默认颜色和原来的素材。现在都读，画面和 AE 26.2.1 一致。
- 素材替换：发布的是图层的 `source`，预合成图层的覆盖值是另一个素材或合成。AE 替换时自己在“媒体替换合成”文件夹里建一个和原素材一样大的合成，把新素材放大到填满、多出的裁掉，再指过去，所以读进来不用另外缩放。
- 存回 `.aep`：列表（`CIF3`）和每个预合成图层的覆盖值（`ADBE Layer Overrides`）都写，写法在 `crates/bae-interop-ae/src/aep/write/essential.rs`。AE 26.2.1 打开 BAE 写的 t46，四种实例和原工程逐像素相同，另存后读回一致。以前这样的工程整个不能另存为 AE 项目。
- 踩过的坑：控件里的合成编号（`CCId`）写错，AE 会不声不响丢掉这个控件；下拉菜单的选项要包在 `StVc` 里，否则报“文件数据缺失”；效果参数的覆盖值要求文件头里有这个效果的定义（`EfdG`，放在 `adfr` 后面），否则刚启动的 AE 报“未知属性类型”、整个工程打不开。AE 会记住同一进程里见过的效果，所以这一项要重启 AE 再验。
- 还不读：组和注释（会列在导入报告里，不影响画面）。BAE 里建的组和注释存成 `.aep` 时，组里的属性留在原来的顺序，组名和注释不写。
- 对照工程 `tests/aep/t46.aep.gz`（`build_t46.jsx` 生成）：脚本能发布的 16 种属性，加素材替换。

### 绘画笔触（2026-12-22）

- `.aep` 里绘画效果的笔触以前整组跳过，现在读成 BAE 的笔触：画笔、仿制图章、橡皮擦的路径、描边选项、变换、混合模式、持续时间、仿制设置，含关键帧和表达式，以及画的时候每个顶点的时间和压感笔的压力。存回 `.aep` 同样写全，AE 26.2.1 打开、改、另存都正常。
- 字节含义写在 `crates/bae-interop-ae/src/aep/paint.rs` 开头。要点：AE 列表里第一条画在最上面；持续时间是［开始，长度］，按图层时间；仿制位置是相对路径的偏移，读源图层的原始素材（不含它的变换、效果和蒙版），源编号是 0 时什么都不画；混合模式 31 按笔触亮度去掉图层。
- 橡皮擦“图层源和绘画”写成白色、混合模式 31 的笔触，AE 里画面相同。橡皮擦“仅最后描边”是 BAE 自己的笔触，AE 没有对应的，写成“仅绘画”。
- 对照工程 `tests/aep/t45.aep.gz`（`build_t45.jsx` 生成）。脚本能加笔触但不能设路径，路径是从蒙版复制粘贴过去的。

### 描边锥度、波浪，渐变比例和旋转（2026-12-22，反馈 21）

- 描边和渐变描边的锥度、波浪，渐变的比例、旋转，渐变填充和渐变描边的合成顺序，以前导入后不使用（合成顺序直接丢掉），现在能读、能改、能打关键帧、写表达式、渲染和存回 `.aep`。
- 时间轴里补上了描边端点、连接、尖角限制和填充规则几行。
- 规则按 AE 26.2.1 实测，写在 `docs/spec/ae/shapes.md` AE-SHP-021、022、063。对照工程 `tests/aep/t40.aep.gz`（`build_t40.jsx` 生成）。

### 文字动画的随机排序（2026-12-22）

- “随机排序”抽到的字和 AE 26.2.1 完全一样，由 AE 画出来的结果反推，规则和做法写在 `docs/spec/ae/text.md` AE-TXT-074。随机植入到起始值的换算没有公式，用实测的表 `crates/bae-anim/src/random_order.bin`（41 KB）。

### 文字的字符替换（2026-12-22，反馈 21）

- “字符对齐方式”（`ADBE Text Character Change Type`）能显示、能改、能渲染、能存回：换掉的字放在原字位置的左、中、右，或自己占位。以前 BAE 总是重新排字，AE 默认不动后面的字。
- “字符值”“字符位移”按 AE 26.2.1 重做，规则在 `docs/spec/ae/text.md` AE-TXT-066。`sourceRectAtTime` 只算第一个动画器，多个动画器要看渲染画面。
- 剩下的差别来自 `wiggle()`、`random()` 的种子（Algorithm In、Exchange、Glitchy Text Decoder 三个预设）。

### 文字的字符间混合和描边尖角（2026-12-22，反馈 21）

- “字符间混合”（`ADBE Text Character Blend Mode`）能显示、能改、能渲染、能存回，规则在 `docs/spec/ae/text.md` AE-TXT-050。还差：“溶解”按正常画；字符上有“模糊”动画器时不混合。
- 文字描边的尖角限制是 2.5，不是 4，五种字体对过。

### 旧版文字预设（2026-12-22，反馈 21）

- 带“分组对齐”的预设以前套用失败（值是三维的，属性是二维的），现在能套。
- 预设里单独保存的文字动画属性（路径里有动画器和选择器的编号）放进新的动画器，和 AE 一样每次新建；AE 26.2.1 自己套 Blue Flash、Twisty Ribbons 会报错并丢掉一部分属性。
- 三维文字之前的属性名 `ADBE Text Position`、`ADBE Text Scale`、`ADBE Text Anchor Point` 按现在的读（AE 26.2.1 也这样，缩放的 Z 是 100）。
- CS6 以前的预设把文字和表达式存成另一种写法（带名字的键、`expr` 块），现在都读：每段文字的样式、段落、文本框、描边、表达式。以前只读第一段的几样，表达式全丢。
- 关键帧按第一个对齐到播放头，文字动画器里的也算；时间不再吸到整帧（AE 26.2.1 也不吸）。
- Legacy 文件夹 25 个文字预设和 AE 逐帧对过：18 个一致；Bars Blinky、Green Dots 用 `wiggle()`，种子不公开，图案不同；其余 5 个只在边缘差几十到三百多个像素（Inflammation 是很粗的描边，见描边）。

### 工程旁边的素材（2026-12-22）

- .aep 给每个素材记了它相对工程的位置：从工程文件往上 `ascendcount_base` 层，再接原路径最后 `ascendcount_target` 段（0 表示 AE 自己也没找到）。原来的绝对路径不在时 BAE 先看这里，再按文件名找。

### 关掉的表达式（2026-12-22）

- AE 时间轴里关掉的表达式，以前从 `.aep` 和 `.ffx` 读进来会变成开着的。标志在属性的 `tdb4` 第 119 字节（1 是关掉），第 120 字节是“有表达式”；所有种类的属性都一样（26.2.1 里 334 个能写表达式的属性都试过）。
- 存回 `.aep` 时关掉的表达式也写出去；蒙版路径和形状路径上的表达式以前写不出去，现在可以。对照工程 `tests/aep/t41.aep.gz`（`build_t41.jsx` 生成）。

### 文字的摆动选择器（2026-12-22，反馈 21）

- 摆动选择器的数值和 AE 26.2.1 一样（误差小于一百亿分之一）：AE 用的就是表达式 `noise()` 的噪声，这次量出了时间、频率、相位、关联、种子各自怎么取数，写在 `docs/spec/ae/text.md` AE-TXT-075，代码在 `crates/bae-anim/src/wiggle.rs`。
- 选择器的六种模式、单值属性取哪个分量、颜色和不透明度的反方向、倾斜轴的方向也按 AE 改对（AE-TXT-053、058、069）。
- 形状的摆动路径、摆动变换怎么取数也量出来了（`docs/spec/ae/shapes.md` AE-SHP-038、039），`wiggle.rs` 里有现成的函数 `Operator`。摆动路径和摆动变换都已经接上，和 AE 一致。中继器套中继器时，摆动变换的副本编号也量出来了；摆动路径的没有解出来，这时只按外层的副本取数。
- 摆动用的是图层时间；频率和关联的关键帧总是保持到下一个。
- 还没有对上的：`wiggle()` 表达式的种子。

### 文字的锚点分组和逐字 3D（2026-12-22，反馈 21）

- 文字图层“更多选项”里的锚点分组、分组对齐现在能读、能改、能打关键帧、写表达式、渲染和存回 `.aep`。换算规则按 AE 26.2.1 用 9 种字体实测，写在 `docs/spec/ae/text.md` AE-TXT-048。AE 自带的预设里有 103 个用到。
- 字符间距不再算进单个字的旋转中心（和 AE 一致）。
- 图层的“逐字 3D”开关（`ldta` 第 37 字节 0x08）以前不读，现在读写都有；`.ffx` 预设头第 50 字节是同一个开关，应用时打开（32 个预设）。
- 对照工程 `tests/aep/t39.aep.gz`（`build_t39.jsx` 生成）。

### 动态跟踪器（2026-12-22，反馈 21）

- `.aep` 里的动态跟踪器以前整组跳过，现在读成 BAE 自己的跟踪器：类型、位置/旋转/缩放、运动目标（图层或效果点）、选项，以及每个跟踪点的七项属性，含关键帧和表达式。存回 `.aep` 同样写全。
- 字节含义写在 `crates/bae-interop-ae/src/aep/trackers.rs` 开头，按 AE 26.2.1 逐项改字节、看跟踪器面板和“选项”对话框得到。没找到存放位置的两项：“跟踪场”“每帧上的自适应特性”，导入后用 BAE 的默认值。
- 跟踪类型补上 AE 的“原始”。表达式支持 `layer.motionTracker("跟踪器 1")("跟踪点 1").attachPoint`。
- 对照工程 `tests/aep/t38.aep.gz`（`build_t38.jsx` 生成）。

### 描边虚线（2026-12-22，反馈 21）

- 描边和渐变描边的虚线、间隙、偏移以前导入后显示“已保留，但 BAE 暂时不使用”，现在每项都是普通属性：时间轴里显示和修改，能打关键帧、写表达式，渲染、存回 `.aep`、导出 Lottie、脚本 `ADBE Vector Stroke Dashes` 都认。
- 行为按 AE 26.2.1 实测，写在 `docs/spec/ae/shapes.md` AE-SHP-020：最多三组，“+”按 虚线、间隙、虚线 2… 的顺序加，新加的是 10 px；没有间隙时间隙等于虚线；长度为 0 的虚线配圆头或方头画成点。
- 对照工程 `tests/aep/t37.aep.gz`（`build_t37.jsx` 生成）。

### AE 老工程的兼容规则（2026-12-20）

规则集中在 `crates/bae-interop-ae/src/aep/legacy.rs`，每条的依据（AE 26 实测、公开文档）写在 `docs/interop/ae-legacy-projects.md`。

- 轨道遮罩：AE 2023 以前保存的工程，遮罩就是紧挨着的上面一层，文件里没有遮罩图层（图层头 `ldta` 只有 160 字节）。导入时补成上面一层，和 AE 26 打开老工程一样。2023 起的工程照文件读。用一个 2021 年保存的官方基准工程在本机核对：AE 26 读回的 15 个合成、169 个图层的遮罩类型和遮罩图层，BAE 都一致。三个 4K 素材层单独渲染第 175 帧，和 AE 的平均差从 57–84 级降到 0.6 级左右。
- 表达式引擎：`.aep` 导入以前不读，现在照文件里的 `ExEn` 读；AE 16.0 以前的工程没有这一项，用 Legacy ExtendScript。另存 `.aep` 也照工程设置写，以前总是 JavaScript。
- 蒙版的羽化衰减和运动模糊：以前导入后只是 AE 数据，渲染不用（线性衰减按平滑画），现在对应到渲染用的 `feather_falloff`、`motion_blur`。

### 待决定（先按默认做了）

1. 交换文件里动画属性用 AE 词汇（`ae:` + matchName），由 Rust 导入器映射到 BAE 属性名；而不是让 AE 脚本直接写 BAE 属性名。理由：ExtendScript 没法在 CI 里测，映射逻辑放在 Rust 里只有一份、能写单元测试；BAE 暂不支持的属性也能原样保留、导回 AE 不丢。
2. 金样 `bridges/ae/examples/mock-project.bae-interchange.json` 约 190 KB（缩进 JSON），作为测试基准提交进仓库。
3. AE 26.2.1（macOS）已经测过；其他版本（建议 CC 2018、2020、2023）和 Windows 由谁、什么时候测。
4. 真机导出示例（约 440 KB）和 AE 26 对照数据（约 450 KB）作为测试输入提交进仓库。

## 请求（其他工作流在这里留言）

### 03 core/animation → 15（2026-11-20）

AE 26.2.1 的对照数据已经用上了（`crates/bae-anim/tests/fixtures/ae-26.2-anim.json`），谢谢。几处问题：

1. **颜色用例在 AE 里搭建失败**（`color_linear`、`color_ease`、`color_hold`）：`bae-anim-samples.jsx` 第 167 行对颜色属性调用了 `setSpatialTangentsAtKey`，AE 报 "This property does not have a spatial PropertyValueType"。应该只在 `isSpatial` 的属性上设空间切线。（2026-11-20 更新：03 已经用 aectl 自己补采了这三个用例和 3 个非零速度的颜色用例，脚本在 `crates/bae-anim/tests/fixtures/ae-color-samples.jsx`，AE-ANI-034 已定下来。15 的脚本修好之后，下次全量采样时会自然带上。）
2. **29.97 / 23.976 fps 的关键帧时间**：`comp_29_97` 里第 30 帧的关键帧，AE 报告的 `keyTime` 是 1.001001 s（= 30 / 29.97），不是 1.001 s（30 × 1001 / 30000）；出点是 120 / 29.97 s。导入器把这类时间换成 flicks 时，建议吸附到合成帧率（`FrameRate::snap`，30000/1001）上，否则关键帧会落在帧与帧之间约 1 µs 的位置。
3. **倒放图层**（`layer_stretch_reverse`）：AE 报告的关键帧时间是 −5512 flicks 和 2 s − 5512 flicks，入点 −235200 flicks（−1/3000 s），都是 AE 内部时间量化的结果。导入时同样建议吸附到帧。
4. `other` 里的属性（`expr_cross_property` 等用的位置、滑块）没有从 AE 读回，03 用的是用例里的输入值；如果方便，采样结果里也带上它们读回的 `attr`。

### 20 interop/aex-compat → 15（2026-11-20）

第三方 AE 效果在 BAE 里以 AE 原始 match name 存在：没有实现时是占位，以后启用 AE 插件兼容层时，兼容层注册同名定义，占位直接变成可用效果。详见 `docs/spec/aex-compat.md` §2.3、§5.4。

1. **R15-01 match name 逐字节保留，区分第一方（现在）。** 导入时不改写第三方 match name（不加前缀、不改大小写）；`ADBE ` 开头的效果只走 15 的原生映射表，永远不交给兼容层；同时记录 AE 显示名，供占位显示。
2. **R15-02 导入时保留原始效果数据（现在）。** 原 match name、插件版本、按参数 ID 的原始值和关键帧、任意数据值，以及保存的扁平序列数据（写进 Effect Prim 的 `state`）——即使效果映射到了 BAE 原生实现也保留，方便以后切换实现和导回 AE。导入报告标出拿不到序列数据的效果（例如经 ExtendScript 导出时读不到）。

### 2026-12-16 Windows 直接写入 AE 26

- 第一阶段已验证从零编码 RIFX 合成、纯色、图层变换和关键帧。Windows AE 26.0x67 重开后，位置、透明度、时间缓动和空间切线一致，三帧与原工程在 AE 中的输出逐像素一致。入口见 crates/bae-interop-ae/examples/write_aep.rs。尚未接入保存菜单。

- 第二阶段用自建四层工程验证点文字与动画器、矩形和填充、蒙版路径、滑块、旋转表达式、合成与图层标记、PNG 素材。AE 重开后全部三帧相同，导出字段只有文件名、GPU 模式与工作伽马不同。未覆盖所有效果、混合文字样式、段落框和其他素材格式。

- 第四阶段已接入打开、保存、另存为、另存副本、恢复及关闭前保存。从 .aep 打开后，保存写回该文件，覆盖前在旁边保留带时间的“BAE 备份”。另存为支持 .bae、.baez 和 .aep。原文件在磁盘上发生变化时停止覆盖。
- Windows AE 26.0x67 已重开测试工程。增加文字关键帧、段落框与分段样式、分离位置、三维方向、控制类效果、JPEG、H.264 MP4 和 WAV 的验证。同一 AE 渲染模式下样本三帧一致。跨渲染器仍有文字与视频像素差异。新建工程没有沿用机器的 GPU 标识。素材序列、其他编码、复杂自定义效果及其他 AE 26 小版本未全面验证。
