# AE 自带效果与 AE 的一致性清单

目标：AE 自带的效果全部由 BAE 自己实现，输出和 AE 26.2 逐像素一致，速度比 AE 快。本清单列出 AE 26.2（macOS）效果菜单里的全部 299 个效果，对照 BAE 的效果注册表。

## 怎么统计的

- AE 的列表：在 AE 26.2 里用脚本读 `app.effects`，去掉没有类别的条目（那些是动画预设）和隐藏的 `_Obsolete` 类别。
- 清单共 303 行：AE 效果菜单里的 299 个，加上菜单里不列、旧工程会用到的 4 个（CC PS Classic、CC PS LE Classic、CC Time Blend、CC Time Blend FX）。状态按每一行写的算：写明一致，或者写出来的最大差都不超过 2，记为一致。
- BAE 的列表：`bae_effects::catalog()`。
- 对照数字来自 `crates/bae-effects/tests/ae` 的 AE 参考图（923 张）。每个用例记录允许的最大差和平均差（8 位色阶），表里取该效果所有用例中最大的。最大差不超过 2 记为一致。
- CC 开头的效果（2026-12-22）：同一个 `.aep`，每个效果两组参数（默认、改过前三个数值），480×270，第 1 秒，AE 用软件渲染，和 BAE 自带的、BAE 走 AE 插件的各比一次；表里取两组中差得多的。底图本身就差 0.85，所以平均差在 1 左右就是一致。毫秒数是画面每帧都在变时、1080p、默认参数、两个插件进程同时算的平均值，量的时候机器在忙别的，插件的偏大。
- Cryptomatte、EXtractoR 用另一套对照：样例 EXR，在 AE 工程里用脚本改写选择记录，AE 和 BAE（打开同一个 .aep 后渲染）各出 16 位图，见文末。

## 现状

| 状态 | 个数 |
|---|---:|
| 和 AE 对照过，一致（最大差 ≤ 2） | 74 |
| 和 AE 对照过，还有偏差，或者是随机的、只能比统计 | 144 |
| 有实现，没对照过 | 81 |
| BAE 没有 | 4 |

## 修复顺序

按 5090 上 NAS 真实工程的效果用量排（65 个工程，21257 个效果实例；括号里是用到它的工程数）。第三方插件（PEDG、PEDG2、mochaProAE、BSKLQRLHT、rg.vfx.shadow）走插件路线，不在本清单。

| # | 效果 | matchName | 实例（工程） | 现状 | 下一步 |
|---:|---|---|---:|---|---|
| 1 | Transform | `ADBE Geometry2` | 6200 (22) | 运动模糊原来没有，已按 AE 实现（28 帧最大差 2）；静态 8 组最大差 1（双立方已修）；全部对照见下表 | — |
| 2 | Drop Shadow | `ADBE Drop Shadow` | 6012 (20) | 柔和度原来是高斯，大柔和度差 7；改成 AE 的 3 遍方框后 12 组最大差 1。影子的位置和画多大跟 AE 逐像素一样（12-23，210 组方向、距离、柔和度）：偏移按单精度算好再去掉小数；画的范围是图层按没去掉小数的偏移挪过去、四边往外取整，不是“仅阴影”时和图层合成一个矩形，再每边加柔和度的一半（往上取整）。工程设成“仅 Mercury 软件”时，AE 在柔和度 5.4 以下换一条更窄的曲线（和 USM 锐化小半径同一条）；BAE 一律按显卡的画 | — |
| 3 | CC Line Sweep | `CS LineSweep` | 2548 (20) | 原来几何全错（差 255）；按 AE 实测重写，28 组最大差 2 | — |
| 4 | Gaussian Blur | `ADBE Gaussian Blur 2` | 550 (24) | 核换成 AE 实测形状，样例最大差 42→4–9。线性化工程里 AE 的数值和不线性化时一样（它自己的线性光步骤照样做），BAE 原来在线性化时跳过，差 79，已改。32 bpc 下 AE 的线性光求和在黑处截住，BAE 原来在硬边旁出负值（−0.22），差 56→8 | 重复边缘像素时的边缘亮带；32 bpc 下 AE 对均匀白色模糊后是 1.017–1.022（不是 1） |
| 5 | Noise | `ADBE Noise2` | 432 (16) | 统计上一致：均匀分布、标准差、随幅度缩放、彩色各通道独立、逐帧变化，彩图和半透明图上逐通道均值和标准差差 < 0.0005。逐像素不同：AE 的随机数生成方式未知（不是 MSVC rand，也不是常见着色器哈希）。“裁剪结果值”在 32 bpc 也截到 1（BAE 原来不截，超白输入加杂色后到 1.49），关掉时 32 bpc 不回绕，两边一致；8、16 bpc 关掉和开着的画面一样，也不回绕（BAE 原来回绕，亮处冒黑点、暗处冒白点） | — |
| 6 | 3D Camera Tracker | `ADBE 3D Tracker` | 388 (22) | 有实现 | 打开工程时保留跟踪数据；解算以后做 |
| 7 | Curves | `ADBE CurvesCustom` | 344 (22) | 一致：7 组改写曲线记录的 AE 工程（S 曲线、单通道、3/5/6 点含非单调、反相），16 bpc 最大差 0.41/255。AE 按控制点重算曲线，不用记录里的 256 级查找表。效果控件里的“自动”（12-15）：按效果输入的直方图（两端各剪掉 0.1% 的像素）把最暗、最亮的级拉到 0 和 255，和 AE 一样写成 0、32 … 255 九个点；AE 在拉伸之外还会弯曲曲线，确切公式没找出来（不是直方图均衡化：均匀渐变也会被改，两色图得到平滑曲线而不是台阶）。四组合成输入（满幅渐变、64–191 渐变、64/192 两色、径向渐变）上 BAE 和 AE 的九个点最多差 22 级（两色图 159 处 AE 208、BAE 189） | 自动的弯曲公式 |
| 8 | Keylight (1.2) | `Keylight 906` | 258 (6) | 本机 AE 26.2.1 对照 29 组（`cases-keylight.json`，见[抠像](../../crates/bae-effects/tests/ae/categories/keying.md#keylight)）。屏幕遮罩的拐点量出来了：alpha 至少等于原像素减去去溢色屏幕量 × 键色后的另两个通道（五种键色、平衡 0–100、两种偏差 16 bpc 差 ≤ 2）；颜色按去溢色偏差减键色、除以处理前且不含源 alpha 的遮罩（原来半透明输入被除两次 alpha）；柔化、收缩、去斑点加出来的 alpha 用替换色补；预模糊只模糊线性遮罩。默认、偏差、半透明、“校正后的源”、色扫最大差 0–2，柔化 5–6，预模糊 23（原来 62、66–76、129–134、13–255、106、150）。收缩/扩展/去斑点是圆形抗锯齿（单个像素到 r = 300 精确），半径大于 8 用分层跳跃泛洪，4K 耗时与半径基本无关 | 多个像素的抗锯齿边缘重叠时 AE 有时按滤色合并（规律没找出），收缩/扩展/去斑点最大差 25–115；裁剪回滚（AE 在边缘附近恢复没裁过的遮罩，这里按模糊估计）；绿色很亮的蓝幕 |
| 9 | 伪效果（`Pseudo/…`） | — | 240 (16) | 导入保留参数 | 只有参数，没有像素 |
| 10 | Unmult（Universe） | `Universe_Utilities_Unmult_Premi` | 230 (9) | 别名（参数 Unmult、反转、容差），用 BAE 的 Unmult 渲染 | 插件本身的算法没法对照，按文档的含义对应 |
| 11 | Lumetri Color | `ADBE Lumetri` | — | 39 组，平均差最大的原来是 HSL 辅助蒙版的模糊（模糊 30 平均差 4.09）。照 AE 实测改：蒙版模糊是 σ = 1.05 × 模糊值、只到 2.25σ 就截断的高斯（AE 的模糊蒙版在那之外是 0），模糊 10 / 30 最大差 28 / 30 → 21 / 10，平均差 1.57 / 4.09 → 0.88 / 1.26。淡化胶片的表格把满幅通道算成 0.99 左右，AE 在 32 时保持 1（84 时白色降到 212），后面的晕影把满幅通道当作剪切的白色（-1.2 时 255 → 238，0.99 却会降到 143）：现在表格结果离 1 不到 0.02 时保持 1，淡化胶片加晕影 90 → 20，淡化胶片单独 5 → 4。单项都一致。组合原来差的三处（曝光加黑色 12、groups 36、all_six 64）按 AE 修了，规律是量出来的：曝光加亮时不动黑色压到 0 以下的部分；饱和度超过 100 时，离色域边多近按收到 0–1 的颜色算，超过白色的部分照样带着；基本校正的结果不低于 0；自然饱和度对超过白色的通道按同一斜率延长；晕影先按亮度变暗或变亮，颜色再乘 1 + 0.415 × 量^0.8（变暗）或 1 − 0.243 × 量^0.7（变亮）；HSL 辅助的键颜色先过基本校正和创意。改后 basic_mix 1、groups 16、all_six 19，另加 6 组平常的组合，其中三组以前差 56、121、159，现在 3、121（几个正好满幅的像素，99.9% 的像素差 13 以内）、12。Premiere 26.0.2 的 Lumetri 和 AE 是同一张图（25 组，最大差 2–9）。羽化 0 的晕影剩下的差在边上一圈像素里 | 基本一致 |
| 12 | Cryptomatte | `Cryptomatte` | 207 (10) | 一致（见文末） | — |
| 13 | Advanced Spill Suppressor | `ADBE Spill2` | 192 (6) | 一致。标准（默认）按整层绿、蓝哪个多决定压哪个。极致：保持 Rec.709 亮度，按颜色离主色的距离去饱和、往外推，亮度校正只作用在半透明的像素上 | — |
| 14 | Change Color | `ADBE Change Color` | 174 (6) | 实际输出（校正的图层）12 组最大差 1–4。255 只出现在“颜色校正遮罩”视图的 Alpha：遮罩 > 0 时不透明，柔和度边缘上遮罩约 0.0003 的像素 AE 和 BAE 各有翻转（每组 7–83 个，色相/色度模式方向相反），是 AE 整数度量的精度，不是公式错 | 不追（遮罩视图是预览用） |
| 15 | Directional Blur | `ADBE Motion Blur` | 138 (6) | 10 组一致 | — |
| 16 | EXtractoR | `EXtractoR` | 121 (10) | 8 组一致 | — |
| 17 | Fill | `ADBE Fill` | 118 (22) | 蒙版羽化原来是高斯（σ = 0.4 × 羽化），尾部比 AE 重，单向、双向、反转、全部蒙版羽化最大差 3–12；AE 26.2 和擦除一样是三遍方框模糊，半径 0.37 × 羽化，改后 12 组最大差 0–1 | — |
| 18 | Gradient Ramp | `ADBE Ramp` | 声明式（逐像素） | 有对照 8 组，最大差 1（一致）；散射按统计一致 |
| 19 | Brightness & Contrast | `ADBE Brightness & Contrast 2` | 60 (6) | 新版是每通道的色调曲线，和图像无关；先亮度后对比度；亮度每遍最多 100（150 = 先 100 再 50），负亮度是正亮度曲线的反函数。不是自然样条，改用 AE 实测曲线（亮度 0–100、对比度 −50–100，每 10 一条，中间插值）：78 组设置都在 0.8/255 内，原来的两组 5/8 → 1。旧版本来一致 | — |
| 20 | Hue/Saturation | `ADBE HUE SATURATION` | 52 (6) | 主通道原来就一致。但 AE 把主和红、黄、绿、青、蓝、洋红六个范围各自的色相/饱和度/亮度都存在“通道范围”数据里（45 个整数：主的三个值，每个范围四个范围点和三个值），色相、饱和度、亮度三个参数只显示通道控制选中的那一份，不能做动画；.aep 里这三条流是默认值。BAE 原来只认那三条流，导入后设置全丢；选范围时还是把整个结果按权重混合，差 84。现在照 AE 实测：范围按输入色相（AE 用 0–359 的刻度）在内两点之间权重 1、衰减段线性；色相偏移相加（主 + Σ 权重 × 范围色相）；范围亮度在颜色自己的色度里移动（正值向最大通道，负值向最小通道）；饱和度是主增益（s ≤ 0 为 1 + s，否则 1/(1 − s)）乘 1 + Σ 权重 ×（范围增益 − 1），只缩放一次，8/16 bpc 受 0–1 限制，32 bpc 不限（原来 32 bpc 饱和度 +60 差 107）。效果控件里换通道时显示该范围的值，和 AE 一样。rgb-cube 32768 色 24 组、多个范围叠加的 11 组都在 2–3 以内。“通道范围”数据本身可以做动画：AE 对 45 个数逐个线性插值，范围点也按数字直线走、不绕色环（345° 到 15° 的中点是 180°）。BAE 现在把这份数据存成这 45 个数（新加的效果和 .aep 导入都是），关键帧照样插值；数据有关键帧时渲染所有范围都从数据读，效果控件里改色相、饱和度、亮度或拖范围点都在当前时间给数据加关键帧；没有关键帧时选中的范围仍由三个控件给出（脚本和命令改控件照样生效） | — |
| 21 | Simple Choker | `ADBE Simple Choker` | 34 (22) | 结构是 alpha 的高斯模糊加上围绕阈值的截断线性映射（扩展是镜像）。原来只在 1 和 4.5 两个值上拟合，其他值差到 255。改用 AE 实测的 σ、增益、阈值表（0.25–50，中间插值）：柔边 0.25–15 最大差 1；硬边 5–15，陡的阈值把模糊的细微差放大了；原来 7/10/20 是 131/168/255。30 起仍偏大，50 时右边差 1–2 像素，AE 大值可能降采样了。8 bpc 原来的两组 5/6 不变 | 30 以上先放 |
| 22 | Corner Pin | `ADBE Corner Pin` | 28 (6) | 内部一致；4 组最大差 7 都在四边形抗锯齿的边上：AE 的边比按角点算出的精确边低约 0.03 像素（覆盖率差 7/255），应是 AE 自己的边缘采样方式。平均差 0.04–0.24 | 不追 |
| 23 | Matte Choker | `ADBE Matte Choker` | 24 (6) | 照 AE 重写：几何柔和度是同一次羽化做两遍，再按阻塞和灰阶柔和度拉色阶；灰阶柔和度 100% 时阻塞不起作用。外扩时露出图层自己在透明处的颜色 | 几何柔和度 ≥ 5.5 时，离图层边 3 像素以内还差最多 22：试过边缘重复、镜像、重新归一等几十种边界规则，边缘重复最接近 |
| 24 | Audio Spectrum | `ADBE AudSpect` | 16 (16) | .aep 导入原来不标“有音频”，频谱是空的，WAV 还画成彩条：现在按素材的采样率（只有带声音的才有）和尺寸标出音频、视频，纯音频文件成为音频图层，路径参数读成图层的蒙版。分析：AE 把声音线性重采样到 44.1 kHz，取帧时间后半个持续时间起的一段（偏移再往后移），Hamming 窗，在“起始频率 + i × (结束 − 起始) / 频段数”处求值，正弦振幅 A 读作 0.54A × 最大高度；BAE 原来居中取窗、Hann 窗、取频段范围里最大的 FFT 格，一个音亮 2–3 个频段、高度约两倍。现在用 chirp-z 变换在这些频率上精确求值（默认每帧两次 4096 点 FFT）。绘制：点和蒙版顶点在像素中心；描边、柔和度、内外颜色（细于 4 像素的规则）、A&B 数字线为一段、模拟线 A&B 偶数频段在 A 侧锯齿、混合重叠按频段 0 在上叠加、色相在 HSV 里转（对称、动态以最响的频段为起点）、极坐标（以起点或蒙版第一个顶点为中心，两侧上下镜像，辐条从 0.25 像素渐粗）、闭合蒙版上频段按 i/n 分布，都照 AE 实测。默认样例最大差 162 → 1.1（第二帧 2.2）；约 50 组设置最大差都在 8 以内，只有极坐标数字模式中心 3 像素里重叠的渐细辐条差 30。持续时间平均：AE 对稳定或起音的声音几乎什么都不画（≤ 2%），模型没找出，BAE 先忽略这个选项 | 持续时间平均；极坐标中心 |
| 25 | Bulge | `ADBE Bulge` | 16 (16) | 17 组一致 | — |
| 26 | Radial Wipe | `ADBE Radial Wipe` | 16 (16) | 羽化和线性擦除、百叶窗一样，是硬遮罩的三遍方框模糊（真正的二维模糊，在图层边界重复边缘），半径 0.37 × 羽化；只有羽化 4 以下更小（羽化 1 为 0.10、2 为 0.35）。原来按到最近射线的距离画高斯坡，中心几像素两条射线都在模糊范围里时差 40–60。改成 Rust 后：羽化 4–64 最大差 5–8，两者兼有、羽化 8 的参考图 47 → 3，逆时针羽化 16 为 8；羽化 0–2 在中心附近还有 16–25（平均差 0.04–0.08） | — |
| 27 | CC Light Sweep | `CC Light Sweep` | 16 (16) | 光带：到经过中心的直线的距离 d，t = 1 − d/(2×宽度)，线性 t、平滑 smoothstep(t)、锐利 t²（a75713595）。边缘光：bend = 2 ×（alpha − alpha 在 2T×2T 方框里的平均），方框中心从像素朝光的方向 u（方向 0 时朝上）移 T；硬边面向光照亮 2T 深、背光不亮，角比两条边相加弱，软 alpha 按弯曲程度亮，背光一侧 bend 为负，会把光带也压掉（不变暗）。k = 光带 ×（光带强度 + 边缘强度 × bend）/100，光 L = k × alpha，不封顶。叠加：颜色 + L × 光色，alpha 取并集；合成：光作为 alpha 为 L 的层盖上去（层乘 1 − min(L, 1)）；剪切：只剩光（颜色 L × 光色，alpha L）。8 bpc 按整级向下取整（颜色两次）。12 组探针、6 组叠加方式、5 组旧金样最大差 1–3（原来软 alpha 36–166） | 无 |
| 28 | Invert | `ADBE Invert` | 6 (6) | 11 组一致 | — |
| 29 | Mesh Warp | `ADBE MESH WARP` | 6 (6) | .aep 里的扭曲网格原来没读，导入后不变形（和 AE 差 228）。AE 存的是 Bezier 面片网格：每个顶点加上、右、下、左四个手柄端点，归一化坐标。现在每格按 Coons 面片在 BAE 最密的 32×32 位移网格上采样：改了两个顶点的测试工程最大差 85、平均差 0.18（差在网格内的硬边上）。脚本改不了网格，测试工程是改 .aepx 做的 | AE 面片的细分和重采样 |
| 30 | Median (Legacy) | `ADBE Median` | 6 (6) | 对照 8 组。差全在图层边：AE 只取窗口里在图层内的像素取中值（偶数个取上中值），BAE 原来重复边缘像素，半径 10 差 225。改后 8 组全部一致（最大差 0–1） | — |
| — | Fractal Noise / Turbulent Displace | `ADBE Fractal Noise` / `ADBE Turbulent Displace` | 常用 | 统计上一致：AE 的格点值来自未公开的生成器，按用户的决定不追像素，画面图案和 AE 不同，幅度、频率和变化快慢一致。照 AE 实测重写：格点值的分布、四种杂色的插值（样条是 B 样条）、各分形类型每个八度的取值和三种叠加方式（相加、滤色、取最大）、复杂度和子影响的归一、柔和固定的曲线、演化的速度（约 130° 换一个格点值，匀速）；湍流置换的位移大小（0.42 × 数量 × 大小/100）、特征大小、复杂度叠加和演化速度。默认设置的对比度原来只有 AE 的 70%（标准差 0.087 对 0.125），现在 0.120–0.126 对 0.121–0.126；湍流置换的位移原来是 AE 的 2/3 且不随大小变，演化慢 3 倍。对照见文末“分形杂色、湍流置换的统计对照” | 细丝配“块”杂色只对到统计 |
| — | Tritone / CC Toner | `ADBE Tritone` / `CC Toner` | 常用 | 三色调原来就一致（rgb-cube、灰阶、改颜色、混合、32 bpc 5 组最大差 0–1）。CC Toner 的结构也对，但一半像素每个通道高 1：它在 8 bpc 下用 8 位整数算、截断取整，BAE 是四舍五入；8 bpc 时补上这半级后双色、三色、五色、纯色、混合、灰阶 7 组完全一致，自定义五种颜色的一组平均差 0.63（AE 中间步骤也截断） | — |
| — | Levels | `ADBE Easy Levels2` | 常用 | 公式原来就一致（rgb-cube 11 组含 16/32 bpc 和剪切选项都在 0–1 以内）。但 AE 把 RGB、红、绿、蓝、Alpha 五组设置都存在“直方图”数据里，五个控件只显示通道选中的那组，不能做动画；红/绿/蓝先作用，再作用 RGB（反过来最大差 72）。BAE 原来只有一组，.aep 导入时其他通道丢掉并报告。现在读写这份数据、按 AE 的顺序叠加，效果控件里换通道时显示该通道的值。几个通道一起设置的 6 个 AE 工程导入加渲染最大差 1（原来 26–77）。“直方图”数据本身可以做动画，AE 对每个数线性插值（输入黑色 30 帧内从 0 到 100，第 8/15/23 帧是 26.7/50/76.7）。BAE 现在把这份数据存成 25 个数（五个通道各五个），关键帧照样插值；数据有关键帧时渲染所有通道都从数据读，效果控件里改五个控件或拖直方图下的三角都在当前时间给数据加关键帧；没有关键帧时选中的通道仍由五个控件给出（脚本和命令改控件照样生效） | — |
| — | Audio Waveform | `ADBE AudWave` | 常和音频频谱一起用 | 原来按时间线性插值取样，曲线和 AE 完全不同。AE：持续时间居中在帧上，声音同样线性重采样到 44.1 kHz，取整数个样本，样本之间的间隔平分成“显示的范例”个块；数字模式每块画一条从最小值到最大值的竖线，模拟线/点每个样本取它那块的最大值或最小值，交替，从最后一个往前数，而且每一帧翻转一次（偶数帧和奇数帧相反）；高度是值 × 最大高度 / 2，向零取整到整像素，正值朝下。点在像素中心，描边规则和音频频谱相同。默认样例（模拟线，音乐样的信号）平均差 10.6 / 16.7 → 0.14 / 0.22（t = 1.0 / 1.5），点模式 120 个样本里九成整像素一致，其余多数差 1 像素（细线边上因此仍有个别像素差 255）；斜坡、正弦、直流、单声道/左/右的样例除下面这一点外都在 2 以内。AE 在显示的范例为奇数时有时少画最后一个点（和数目有关，没找出规律），随机种子（模拟）也还没对照 | 奇数范例的最后一点；随机种子 |
| — | Echo | `ADBE Echo` | 常用 | 原有 12 组是单色帧。用运动、变色、80% 不透明的图层对照，七种运算方式、半帧和非整帧的残影时间、正的残影时间、8/16/32 bpc 都在 1.3 以内（32 bpc 超过 1 的值 PNG 比不了，其余通道差 0.001）。唯一的错：AE 把残影时间存成 32 位浮点（-2/30 是 -0.0666666701），残影仍落在整帧上；BAE 原来按存的值算，落在图层第一帧的残影差 3.5 纳秒在图层开始之前，被丢掉（差 50–188）。现在离整帧千分之一帧以内的残影时间取整帧，加了两组参考图。另外：形状图层的圆在 BAE 里面积小 1.9%（边缘往里约 0.17 像素，单个边缘像素差到 86），不是残影的问题，已告诉领导 | 形状边缘归矢量 |
| — | Linear Wipe / Venetian Blinds | `ADBE Linear Wipe` / `ADBE Venetian Blinds` | 常用 | 羽化原来按到边的距离算高斯坡，图层边上差 55–105。AE 26.2 的羽化是把硬遮罩（抗锯齿的边）做三遍方框模糊，半径 0.37 × 羽化（羽化 1–50 都一样，带小数），在图层边界上重复边缘。所以靠近图层边、或者两条边都在模糊范围里（百叶窗窄条）时，和按距离算的不一样。现在两个效果改成 Rust：先算硬遮罩，再做方框模糊，再乘到图层上。线性擦除羽化 1–50 最大差 47–73 → 5–11，横、竖两组 1–2；百叶窗羽化 1/3/5/10 最大差 77/54/81/105 → 21/19/12/8；参考图 linear_diag 55 → 7，blinds_angle 81 → 12。不羽化的百叶窗 AE 边缘的抗锯齿方式不同（条纹位置已经对，平均差约 1.5，最大差 17–40） | — |
| — | CC Radial Fast Blur | `CC Radial Fast Blur` | 常用 | 一致（做法见文末“CC 效果的做法”）。以前按射线做倍增近似，数量 90 时平均差 15 | — |
| 31 | Fast Box Blur | `ADBE Box Blur2` | 4 (2) | 差全在图层边。“重复边缘像素”在迭代 1 次时 AE 只平均图层内的像素（不是重复边缘），2 次以上才是重复边缘。按这个改后 1 次迭代的样例 7 → 1，其余 4 组 1–5 不变 | — |

**32 bpc 检查（12-09，AE 26.2）**：输入先过曝光 +1 变成超白（峰值 1.33），再看效果有没有被截到 1。曲线（默认）、投影、CC Line Sweep 都保留超白，峰值和 AE 一样。发光、高斯、杂色的差别见上面各行，已改。缩小到 60% 的图层中心有 0.09 的差（超白下放大），投影和扫光两组一样，是图层重采样的问题，不在效果里。

**8 / 16 bpc 效果之间的截断和取整（12-23，AE 26.2.1）**：AE 开着 GPU 加速（默认）时，有 51 个效果在显卡上用浮点算，两个这样的效果挨着时中间不取整；其中前一个肯把比白更亮、比黑更暗的值交出去、后一个肯收时，中间也不截。别的地方都截到黑白之间并取整：挨着其他效果、图层的最后一个效果之后、隔着预合成、在调整图层上。项目设成“仅 Mercury 软件”时每个效果之后都截、都取整。哪个效果属于哪一类、148 条效果链的对照见 [value-range.md](value-range.md)。BAE 原来有 9 个效果漏截：色阶（新旧两个）、高斯模糊（锐利边缘旁差 2.6 级）、闪电（旧版）、CC Ball Action、CC Bubbles、CC Drizzle、CC Hair、CC Star Burst；另外两个曝光度之间这样该留的反而截了。都已照 AE 改，`tests/integer_range.rs` 对每个效果检查。色调分离在 32 bpc 里，比白更亮的地方继续分级（以前停在白）；转换通道、设置通道得到的 Alpha 不超过 1。带浮点的素材（EXR）在第一个效果之前先截；给环境光当光源时不截。

Checkbox Control（960）和 Slider Control（342）只有参数，已一致。

之后：IDentifier（AE 的选择记录要在界面里选一次才能知道格式）→ CycoreFX 其余效果 → 其余有偏差和没对照过的效果。

BAE 没有的 4 个：Mocha AE、mocha shape 走插件路线；Cineware 暂缓；Camera-Shake Deblur 还没做。

## 清单

### 3D Channel

| 效果 | matchName | BAE 实现 | 状态 |
|---|---|---|---|
| 3D Channel Extract | `ADBE AUX CHANNEL EXTRACT` | Rust | 有实现，没对照 |
| Cryptomatte | `Cryptomatte` | Rust | 已对照 22 组（脚本改写的 AE 工程，16 bpc），最大差 0.25/255（一致） |
| Depth Matte | `ADBE DEPTH MATTE` | Rust | 有实现，没对照 |
| Depth of Field | `ADBE DEPTH FIELD` | Rust | 有实现，没对照 |
| EXtractoR | `EXtractoR` | Rust | 多通道 EXR：和 AE 对照 8 组（脚本改写的 AE 工程，16 bpc），最大差 0.27/255。素材没有通道（不是 EXR）时画黑、alpha 不变，和 AE 的插件一样。不能用 AE 的插件画：BAE 还不把 EXR 的通道交给插件，什么素材它都画黑 |
| Fog 3D | `ADBE FOG_3D` | Rust | 有实现，没对照 |
| ID Matte | `ADBE ID MATTE` | Rust | 有实现，没对照 |
| IDentifier | `IDentifier` | Rust | 有实现，没对照 |

### Audio

| 效果 | matchName | BAE 实现 | 状态 |
|---|---|---|---|
| Backwards | `ADBE Aud Reverse` | Rust | 有实现，没对照 |
| Bass & Treble | `ADBE Aud BT` | Rust | 有实现，没对照 |
| Compressor | `ADBE Aud Compressor` | Rust | 有实现，没对照 |
| Delay | `ADBE Aud Delay` | Rust | 有实现，没对照 |
| Distortion | `ADBE Aud Distortion` | Rust | 有实现，没对照 |
| Flange & Chorus | `ADBE Aud_Flange` | Rust | 有实现，没对照 |
| Gate | `ADBE Aud Gate` | Rust | 有实现，没对照 |
| High-Low Pass | `ADBE Aud HiLo` | Rust | 有实现，没对照 |
| Modulator | `ADBE Aud Modulator` | Rust | 有实现，没对照 |
| Parametric EQ | `ADBE Param EQ` | Rust | 有实现，没对照 |
| Reverb | `ADBE Aud Reverb` | Rust | 有实现，没对照 |
| Stereo Mixer | `ADBE Aud Stereo Mixer` | Rust | 有实现，没对照 |
| Tone | `ADBE Aud Tone` | Rust | 有实现，没对照 |

### Blur & Sharpen

| 效果 | matchName | BAE 实现 | 状态 |
|---|---|---|---|
| Bilateral Blur | `ADBE Bilateral` | Rust | 有实现，没对照 |
| CC Cross Blur | `CS CrossBlur` | Rust | 28 种设置（六种混合方式、有一个半径是 0、带透明、不重复边缘、很小和很大的半径）和 AE 的插件比，平均差 0.7 级以内（以前半径是 0 时最多差 75）。每帧 1080p 5 毫秒（插件 62–206），4K 7 毫秒（插件 245–875）（M6） |
| CC Radial Blur | `CC Radial Blur` | Rust | 按 AE 插件读到的位置重写（2026-12-22）：两组参数各比一帧，平均差 1.43，0.0% 的像素差超过 16 级；AE 的插件在 BAE 里画是 0.85，0.0%。1080p 每帧约 1 毫秒，插件约 124 毫秒 |
| CC Radial Fast Blur | `CC Radial Fast Blur` | Rust | 15 组参数和 AE 的插件比：16 位平均差 0.03 级以内，8 位 0.6 级以内。每帧 4K 2.7 毫秒（插件 340），1080p 2.1 毫秒（插件 33）（M6）。以前差 1.5 到 6.6 级 |
| CC Vector Blur | `CC Vector Blur` | Rust | 24 组参数和 AE 的插件比，16 位、8 位都在平均差 0.9 级以内，差在图层边缘 20 像素以内。Type 选 Direction 而 Ridge Smoothness 不是 1 时没有对上。每帧 4K 6.3 毫秒（插件 835），1080p 2.1 毫秒（插件 177）（M6）。以前平均差 8.4 级 |
| Camera Lens Blur | `ADBE Camera Lens Blur` | Rust | 有实现，没对照 |
| Camera-Shake Deblur | `ADBE CameraShakeDeblur` | — | 没有 |
| Channel Blur | `ADBE Channel Blur` | Rust | 有实现，没对照 |
| Compound Blur | `ADBE Compound Blur` | Rust | 有对照 155 组（宽 4 到 1000 像素，8 / 16 / 32 位）：16 位最大差 1，8 位最大差 3，最差平均 0.88（一致）。32 位用渐变控制图时最大差 54：AE 把控制图亮度取整到每两级一档，BAE 不取整 |
| Directional Blur | `ADBE Motion Blur` | Rust | 有对照 10 组，最大差 2 / 平均差 0.45（一致） |
| Fast Box Blur | `ADBE Box Blur2` | Rust | 有对照 5 组，最大差 8 / 平均差 0.45（有偏差）；开“重复边缘像素”时先切掉图层外的部分，和 AE 一样 |
| Gaussian Blur | `ADBE Gaussian Blur 2` | Rust | 有对照 5 组，最大差 9 / 平均差 1.16（有偏差，边缘亮带） |
| Radial Blur | `ADBE Radial Blur` | Rust | 有对照 204 组（8 / 16 / 32 位）：点数、位置、中心按 AE 的来。随机噪点的图案不同，BAE 和 AE 的差与 AE 换一个随机种子的差一样大（旋转 18° 低：3.93 对 3.78；9×9 平均后都是 0.61） |
| Sharpen | `ADBE Sharpen` | 声明式（计算） | 有对照 5 组，最大差 1 / 平均差 0.07（一致） |
| Smart Blur | `ADBE Smart Blur` | Rust | 有实现，没对照 |
| Unsharp Mask | `ADBE Unsharp Mask2` | Rust | 有对照 180 组（8 / 16 / 32 位，数量为正）：平均差的平均 0.23，最大差 8（基本一致）。数量为负又打开“颜色模式”时 AE 做另一种很宽的模糊，BAE 不改画面 |

### Boris FX Mocha

| 效果 | matchName | BAE 实现 | 状态 |
|---|---|---|---|
| Mocha AE | `mochaAECC` | — | 没有 |

### Channel

| 效果 | matchName | BAE 实现 | 状态 |
|---|---|---|---|
| Arithmetic | `ADBE Arithmetic` | Rust | 有实现，没对照 |
| Blend | `ADBE Blend` | Rust | 有实现，没对照 |
| CC Composite | `CS Composite` | Rust | 两组参数各比一帧：平均差 0.85，0.0% 的像素差超过 16 级 |
| Calculations | `ADBE Calculations` | Rust | 有实现，没对照 |
| Channel Combiner | `ADBE Channel Combiner` | Rust | 有实现，没对照 |
| Compound Arithmetic | `ADBE Compound Arithmetic` | Rust | 有实现，没对照 |
| Invert | `ADBE Invert` | 声明式（逐像素） | 有对照 11 组，最大差 2 / 平均差 0.85（一致） |
| Minimax | `ADBE Minimax` | Rust | 有对照 3 组，最大差 2 / 平均差 0.50（一致） |
| Remove Color Matting | `ADBE Remove Color Matting` | 声明式（逐像素） | 有实现，没对照 |
| Set Channels | `ADBE Set Channels` | Rust | 有实现，没对照 |
| Set Matte | `ADBE Set Matte3` | Rust | 有对照 5 组，最大差 2 / 平均差 0.50（一致） |
| Shift Channels | `ADBE Shift Channels` | 声明式（逐像素） | 有对照 3 组，最大差 2 / 平均差 0.50（一致） |
| Solid Composite | `ADBE Solid Composite` | 声明式（逐像素） | 有对照 8 组，最大差 5 / 平均差 0.97（一致）。12-23 照 AE 26.2.1 实测改：相加、颜色减淡、颜色加深、差值、色相、饱和度、颜色、明度八种模式，两个不透明度各取五组值 |

### Cinema 4D

| 效果 | matchName | BAE 实现 | 状态 |
|---|---|---|---|
| Cineware | `CINEMA 4D Effect` | — | 没有 |

### Color Correction

| 效果 | matchName | BAE 实现 | 状态 |
|---|---|---|---|
| Auto Color | `ADBE AutoColor` | Rust | 有对照（12-23）：参考图不开瞬时平滑的最大差 1（对齐中性中间调 3）；另扫参数 106 组，只有 3 组差超过 2，都是没有深色或没有浅色、颜色又很艳的画面，用灰色代替的界限只夹逼到一个范围 |
| Auto Contrast | `ADBE AutoContrast` | Rust | 有对照（12-23）：参考图最大差 1，另扫参数 20 组最大差 2 |
| Auto Levels | `ADBE AutoLevels` | Rust | 有对照（12-23）：参考图最大差 1，另扫参数 186 组，185 组最大差 1，一组 2 |
| Black & White | `ADBE Black&White` | 声明式（逐像素） | 有对照 2 组，最大差 2 / 平均差 0.50（一致） |
| Brightness & Contrast | `ADBE Brightness & Contrast 2` | 声明式（逐像素） | 有对照 5 组，最大差 1 / 平均差 0.03 |
| Broadcast Colors | `ADBE Broadcast Colors` | 声明式（逐像素） | 有对照 16 组，最大差 255 / 平均差 0.19（有偏差） |
| CC Color Neutralizer | `CS Color Neutralizer` | 声明式（逐像素） | 20 组随机参数和 AE 的插件比：8、16、32 位平均差都在 0.03 级以内。“View”的两种图示，曲线的位置差不到 1 像素。以前没装 AE 时平均差 7.52 |
| CC Color Offset | `CC Color Offset` | 声明式（逐像素） | 20 组参数和 AE 的插件比：32 位一样；8 位平均差最多 2.3 级，差在颜色绕回 0 的那一点上。每帧 1080p 5.2 毫秒（插件 7.2），4K 7.1 毫秒（插件 15.0）（M6）。以前两组随机参数差 36、0 级 |
| CC Kernel | `CS Kernel` | 声明式（计算） | 两组参数各比一帧：平均差 0.85，0.0% 的像素差超过 16 级 |
| CC Toner | `CC Toner` | 声明式（逐像素） | 两组参数各比一帧：平均差 0.79，0.0% 的像素差超过 16 级 |
| Change Color | `ADBE Change Color` | 声明式（逐像素） | 有对照 12 组，最大差 255 / 平均差 0.97（有偏差） |
| Change to Color | `ADBE Change To Color` | 声明式（逐像素） | 有对照 17 组，最大差 1；8 位工程里结果舍去小数，和 AE 一样 |
| Channel Mixer | `ADBE CHANNEL MIXER` | 声明式（逐像素） | 有对照 6 组，最大差 2 / 平均差 0.12（一致） |
| Color Balance | `ADBE Color Balance 2` | 声明式（逐像素） | 有对照 6 组，最大差 1 / 平均差 0.02（一致）。12-23 照 AE 26.2.1 实测重写成每个通道一条色阶曲线（8 位和 16 位最暗的几级不同）；原来数值大时平均差 11–31 |
| Color Balance (HLS) | `ADBE Color Balance (HLS)` | 声明式（逐像素） | 有对照 7 组，最大差 2 / 平均差 0.21（一致） |
| Color Link | `ADBE Color Link` | Rust | 有实现，没对照 |
| Color Stabilizer | `ADBE Deflicker` | Rust | 有实现，没对照 |
| Colorama | `APC Colorama` | Rust | 有对照：33 个预设调板的色标是 AE 存进工程的原数，16 位最大差 3；8 位随机颜色 17 组（各种取相位、只改色相等其中几项）最大差 2、平均差 0.32 以内；颜色选择的柔化边缘最大差 6 |
| Curves | `ADBE CurvesCustom` | Rust | 有对照 10 组（含 7 组改写曲线的工程），最大差 2 / 平均差 0.08（一致） |
| Equalize | `ADBE Equalize` | Rust | 有对照 27 组，平均差 ≤ 1.0；只有两种灰度的图用 Photoshop 样式时不同 |
| Exposure | `ADBE Exposure2` | 声明式（逐像素） | 有对照 3 组，最大差 2 / 平均差 0.50（一致） |
| Gamma/Pedestal/Gain | `ADBE Gamma/Pedestal/Gain2` | 声明式（逐像素） | 有对照 8 组，最大差 9 / 平均差 0.16（有偏差） |
| Hue/Saturation | `ADBE HUE SATURATION` | 声明式（逐像素） | 有对照 3 组，最大差 2 / 平均差 0.50（一致） |
| Leave Color | `ADBE Leave Color` | 声明式（逐像素） | 有对照 8 组，最大差 5 / 平均差 0.88（有偏差） |
| Levels | `ADBE Easy Levels2` | 声明式（逐像素） | 有对照 3 组，最大差 2 / 平均差 0.50（一致） |
| Levels (Individual Controls) | `ADBE Pro Levels2` | 声明式（逐像素） | 有对照 1 组，最大差 2 / 平均差 0.50（一致） |
| Lumetri Color | `ADBE Lumetri` | Rust | 有对照 47 组，最大差 121 / 平均差 1.33（有偏差；多数组合 3 以内） |
| OCIO CDL Transform | `ADBE OCIO CDL Transform` | Rust | 有实现，没对照 |
| OCIO Color Space Transform | `ADBE OCIO Color Space Transform` | Rust | 用 OCIO 的工程：菜单照工程的配置，次序和 AE 一样，没选过就是工作空间；换算用 AE 量过的素材和显示同一套，差 0.0002 以内。没有 OCIO 配置时和 AE 一样不改画面 |
| OCIO Display Transform | `ADBE OCIO Display Transform` | Rust | 用 OCIO 的工程：三套配置的 56 种显示和 AE 差 0.00005 以内（一种颜色，32 位）。没有 OCIO 配置时不改画面 |
| OCIO File Transform | `ADBE OCIO FILE Transform` | Rust | 有实现，没对照 |
| OCIO Look Transform | `ADBE OCIO Look Transform` | Rust | 用 OCIO 的工程：菜单照配置；“参考色域压缩”按公开的公式做，没和 AE 比过。没有 OCIO 配置时和 AE 一样不改画面 |
| PS Arbitrary Map | `ADBE PS Arbitrary Map` | Rust | 有对照 29 组（相位、五张映射表、是否带上 Alpha），每组 256 个色阶都比：8 位逐像素一致；16 位工程里 AE 降到 8 位时加了杂色，千分之四的像素差 1 到 3。素材里本来全透明的像素被 Alpha 的表变得看得见时，AE 有它的颜色，BAE 是黑的 |
| Photo Filter | `ADBE PhotoFilterPS` | 声明式（逐像素） | 有对照 3 组，最大差 8 / 平均差 0.85（有偏差） |
| Selective Color | `ADBE SelectiveColor` | 声明式（逐像素） | 有对照 22 组，最大差 2 / 平均差 0.45（一致） |
| Shadow/Highlight | `ADBE ShadowHighlight` | Rust | 有对照 32 组：算法照 AE 量出来的，平均差多在 1–2，最大差 4–28；修剪开到 12% / 20% 时溢出的颜色差得多；瞬时平滑的走法和 AE 一样，但每一帧用自己的自动数量：AE 把别的帧都当成最大的 65，静止的画面一开平滑就变得最亮，这一点没有照做 |
| Tint | `ADBE Tint` | 声明式（逐像素） | 有对照 5 组（含 16/32 bpc、软 alpha），最大差 1（一致） |
| Tritone | `ADBE Tritone` | 声明式（逐像素） | 有对照 1 组，最大差 2 / 平均差 0.50（一致） |
| Vibrance | `ADBE Vibrance` | 声明式（逐像素） | 有对照 2 组，最大差 8 / 平均差 1.07（有偏差） |
| Video Limiter | `ADBE DigitalVideoLimiter` | 声明式（逐像素） | 有实现，没对照 |

### Distort

| 效果 | matchName | BAE 实现 | 状态 |
|---|---|---|---|
| Bezier Warp | `ADBE BEZMESH` | Rust | 有实现，没对照 |
| Bulge | `ADBE Bulge` | Rust | 有对照 17 组，最大差 2 / 平均差 0.15（一致）；画到图层外的范围和 AE 差不到 1 像素 |
| CC Bend It | `CC Bend It` | Rust | 按 AE 插件读到的位置重写（2026-12-22）：两组参数各比一帧，平均差 0.13，0.0% 的像素差超过 16 级；AE 的插件在 BAE 里画是 0.14，0.0%。1080p 每帧约 1 毫秒，插件约 16 毫秒 |
| CC Bender | `CC Bender` | Rust | 按 AE 插件读到的位置重写（2026-12-22）：两组参数各比一帧，平均差 0.91，0.2% 的像素差超过 16 级；AE 的插件在 BAE 里画是 0.96，0.2%。1080p 每帧约 1 毫秒，插件约 4 毫秒；画到图层外的范围和 AE 差不到 1 像素 |
| CC Blobbylize | `CC Blobbylize` | Rust | 14 种设置和 AE 的插件比（拿自己当凹凸图层）：默认 1.1 级，其余 0.6–2.2，“Softness 0、Cut Away 正好切在一片平的颜色上”2.8（以前默认 2.2，柔和度 0 是 28）。“Using”选 AE Lights 而合成里没有灯光时，用效果自己的光，和 AE 一样 |
| CC Flo Motion | `CC Flo Motion` | Rust | 7 组参数，平均差 0.3–3，差在边缘的像素上；不再走 AE 的插件 |
| CC Griddler | `CC Griddler` | Rust | 按 AE 插件读到的位置重写（2026-12-22）：两组参数各比一帧，平均差 1.59，1.8% 的像素差超过 16 级；AE 的插件在 BAE 里画是 1.75，1.7%。1080p 每帧约 1 毫秒，插件约 4 毫秒 |
| CC Lens | `CC Lens` | Rust | 按 AE 插件读到的位置重写（2026-12-22）：两组参数各比一帧，平均差 0.73，0.0% 的像素差超过 16 级；AE 的插件在 BAE 里画是 0.76，0.0%。1080p 每帧约 1 毫秒，插件约 28 毫秒；画到图层外的范围和 AE 差不到 1 像素 |
| CC Page Turn | `CC Page Turn` | Rust | 按 AE 插件读到的位置重写（2026-12-22）：两组参数各比一帧，平均差 1.03，0.4% 的像素差超过 16 级；AE 的插件在 BAE 里画是 0.93，0.3%。1080p 每帧约 1 毫秒，插件约 33 毫秒 |
| CC Power Pin | `CC Power Pin` | Rust | 30 多组参数和 AE 的插件比：平均差 0.1 级以内，边缘也一样。四个角交叉或凹进去时不一样。每帧 4K 2.0 毫秒（插件 38），1080p 2.5 毫秒（插件 11）（M6）。以前差 0.5、4.2 级 |
| CC Ripple Pulse | `CC Ripple Pulse` | Rust | 和 AE 的插件比，静止的和动的 24 组参数（时间跨度、振幅、中心、三种大小、半分辨率）平均差 1 级以内（半分辨率 3 级以内，差在最外面一行一列）。每帧 1080p 4.1 毫秒（插件 18.7），4K 5.9 毫秒（插件 37.3）（M6）。以前动起来差 7 到 52 级 |
| CC Slant | `CC Slant` | Rust | 两组参数各比一帧：平均差 1.17，1.2% 的像素差超过 16 级；画到图层外的范围和 AE 差不到 1 像素 |
| CC Smear | `CC Smear` | Rust | 按 AE 插件读到的位置重写（2026-12-22）：两组参数各比一帧，平均差 0.97，0.4% 的像素差超过 16 级；AE 的插件在 BAE 里画是 1.0，0.2%。1080p 每帧约 1 毫秒，插件约 70 毫秒；画到图层外的范围和 AE 差不到 1 像素 |
| CC Split | `CC Split` | Rust | 按 AE 插件读到的位置重写（2026-12-22）：两组参数各比一帧，平均差 0.85，0.0% 的像素差超过 16 级；AE 的插件在 BAE 里画是 0.93，0.3%。1080p 每帧约 1 毫秒，插件约 3 毫秒 |
| CC Split 2 | `CC Split 2` | Rust | 按 AE 插件读到的位置重写（2026-12-22）：两组参数各比一帧，平均差 1.02，0.5% 的像素差超过 16 级；AE 的插件在 BAE 里画是 0.93，0.3%。1080p 每帧约 1 毫秒，插件约 4 毫秒 |
| CC Tiler | `CC Tiler` | Rust | 0 到 100% 的 21 种缩放和 AE 的插件比，平均差 0.9 级以内。每帧 1080p 2.4–4.7 毫秒（插件 14–17），4K 9 毫秒（插件 33–40）（M6）。以前差 5 到 132 级 |
| Corner Pin | `ADBE Corner Pin` | Rust | 有对照 4 组，最大差 8 / 平均差 0.29（有偏差） |
| Detail-preserving Upscale | `ADBE Upscale` | Rust | 有实现，没对照 |
| Displacement Map | `ADBE Displacement Map` | Rust | 有对照 6 组，最大差 0 / 平均差 0.00（一致） |
| Liquify | `ADBE LIQUIFY` | Rust | “视图网格”和 aerender 的 30 帧比过，线的位置、粗细一样（aerender 一律画成灰色，BAE 按选的颜色）；推、捏这些笔刷没对照 |
| Magnify | `ADBE Magnify` | Rust | 有对照 6 组，最大差 7 / 平均差 0.20（一致）。12-23 照 AE 26.2.1 实测改：羽化向边的里外各铺开同样多；“正常”模式下镜片里透明的地方露出原图 |
| Mesh Warp | `ADBE MESH WARP` | Rust | 有实现，没对照 |
| Mirror | `ADBE Mirror` | Rust | 有对照 5 组，最大差 2 / 平均差 0.06（一致） |
| Offset | `ADBE Offset` | Rust | 有对照 4 组，最大差 2 / 平均差 0.05（一致） |
| Optics Compensation | `ADBE Optics Compensation` | Rust | 有对照 23 组，最大差 2 / 平均差 0.15（一致） |
| Polar Coordinates | `ADBE Polar Coordinates` | Rust | 有对照 12 组，最大差 2 / 平均差 0.07（一致） |
| Reshape | `ADBE RESHAPE` | Rust | 有对照 21 组，比每个像素从哪里来：19 组平均差 0.27 像素（图层 256×192，最差的一组 1.09）；不选边界蒙版的看着一样，边上差几个像素；两个蒙版画的方向相反时 AE 缩成一点，BAE 缩成一条线。没有对应点的界面 |
| Ripple | `ADBE Ripple` | Rust | 有对照 17 组，最大差 2 / 平均差 0.15（一致）；画到图层外的范围和 AE 差不到 1 像素 |
| Rolling Shutter Repair | `ADBE Rolling Shutter` | Rust | 有实现，没对照 |
| Smear | `ADBE SCHMEAR` | Rust | 有对照 59 组，比每个像素从哪里来：35 组平均差 0.10 像素，边界蒙版伸到图层外的 22 组 0.31；推到边界蒙版外面的 2 组看着一样，贴着边界处有差别 |
| Spherize | `ADBE Spherize` | Rust | 有对照 4 组，最大差 2 / 平均差 0.10（一致）；画到图层外的范围和 AE 差不到 1 像素 |
| Transform | `ADBE Geometry2` | Rust | 有对照 237 组（8 / 16 / 32 位，含快门模糊、双立方）：平均差的平均 0.12，最大差 18，在双立方加快门模糊的硬边上（基本一致） |
| Turbulent Displace | `ADBE Turbulent Displace` | Rust | 统计上一致（图案不同，见文末统计对照）；逐像素的 12 组只作回归记录 |
| Twirl | `ADBE Twirl` | Rust | 有对照 72 组（8 / 16 / 32 位，到 720°）：平均差的平均 0.07，最大差 9，只在 720° 时大于 3（一致） |
| Warp | `ADBE WRPMESH` | Rust | 有实现，没对照 |
| Warp Stabilizer | `ADBE SubspaceStabilizer` | Rust | 有实现，没对照 |
| Wave Warp | `ADBE Wave Warp` | Rust | 有对照 156 组（九种波形、三档消除锯齿、各种固定，8 / 16 / 32 位）：平均差的平均 0.20，按 AE 的取样点逐个算；零星像素正好压在取样边界，往另一边取整（基本一致） |

### Expression Controls

| 效果 | matchName | BAE 实现 | 状态 |
|---|---|---|---|
| 3D Point Control | `ADBE Point3D Control` | Rust | 有对照 1 组，最大差 2 / 平均差 0.50（一致） |
| Angle Control | `ADBE Angle Control` | Rust | 有对照 1 组，最大差 2 / 平均差 0.50（一致） |
| Checkbox Control | `ADBE Checkbox Control` | Rust | 有对照 1 组，最大差 2 / 平均差 0.50（一致） |
| Color Control | `ADBE Color Control` | Rust | 有对照 1 组，最大差 2 / 平均差 0.50（一致） |
| Dropdown Menu Control | `ADBE Dropdown Control` | Rust | 有对照 1 组，最大差 2 / 平均差 0.50（一致） |
| Layer Control | `ADBE Layer Control` | Rust | 有对照 1 组，最大差 2 / 平均差 0.50（一致） |
| Point Control | `ADBE Point Control` | Rust | 有对照 1 组，最大差 2 / 平均差 0.50（一致） |
| Slider Control | `ADBE Slider Control` | Rust | 有对照 1 组，最大差 2 / 平均差 0.50（一致） |

### Generate

| 效果 | matchName | BAE 实现 | 状态 |
|---|---|---|---|
| 4-Color Gradient | `ADBE 4ColorGradient` | 声明式（逐像素） | 有对照 4 组，最大差 2 / 平均差 1.05（一致） |
| Advanced Lightning | `ADBE Lightning 2` | 声明式（逐像素） | 有实现，没对照 |
| Audio Spectrum | `ADBE AudSpect` | Rust | 有实现，没对照 |
| Audio Waveform | `ADBE AudWave` | Rust | 有实现，没对照 |
| Beam | `ADBE Laser` | 声明式（逐像素） | 有实现，没对照 |
| CC Glue Gun | `CC Glue Gun` | Rust | 16 种设置和 AE 的插件比，平均差 0.4 到 1.4 级，差在边缘和折射最厉害的一圈；“Wobbly”的晃动是随机的，每一团的位置和 AE 不同。每帧 4K 5 毫秒（插件 209）（M6）。Brush Position 有拐弯的曲线时，两帧之间按直线走，和 AE 一样。以前平均差 198.22 级 |
| CC Light Burst 2.5 | `CC Light Burst 2.5` | Rust | 照 AE 26.2.1 重写（12-23）：每个像素是朝光源那一段的平均，长度是距离的 Ray Length / 200，隔 1.4 像素取一点；再乘 1 + Intensity / 100 ÷ (80 / Ray Length + 12.8 × 距离 / 图层对角线)。和 AE 比（默认加两组随机参数，8 位、32 位）平均差 0.1–0.4；和 AE 的插件比 16 组参数，工作空间里平均差都在 0.6 以内。长的分两遍取，4K 耗时和以前差不多；AE 的插件 1080p 要 180–310 毫秒 |
| CC Light Rays | `CC Light Rays` | Rust | 按 AE 插件读到的位置和亮度重写（2026-12-22）：两组参数各比一帧，平均差 1.06，0.0% 的像素差超过 16 级。1080p 每帧约 1 毫秒，插件约 171 毫秒 |
| CC Light Sweep | `CC Light Sweep` | 声明式（计算） | 已对照 |
| CC Threads | `CS Threads` | Rust | 7 组参数和 AE 的插件比，Texture 是 0 时平均差 0.01 级以内（转角度、改中心、一个像素宽的线都一样）。Texture 是随机的纹路，粗细、长短、深浅和 AE 一样，位置不同。每帧 4K 3.8 毫秒（插件 25）（M6）。以前平均差 41.87 级 |
| Cell Pattern | `ADBE Cell Pattern` | 声明式（计算） | 位置随机，不逐像素比；19 组统计对照，亮度差 3%、对比度差 1%、相关性差 0.06 以内 |
| Checkerboard | `ADBE Checkerboard` | 声明式（逐像素） | 有对照 6 组，最大差 2 / 平均差 0.38（一致） |
| Circle | `ADBE Circle` | 声明式（逐像素） | 有对照 9 组，最大差 2 / 平均差 0.18（一致） |
| Ellipse | `ADBE ELLIPSE` | 声明式（逐像素） | 有对照 5 组，最大差 58 / 平均差 0.75（有偏差） |
| Eyedropper Fill | `ADBE Eyedropper Fill` | Rust | 有实现，没对照 |
| Fill | `ADBE Fill` | Rust | 有对照 12 组，最大差 1（一致） |
| Fractal | `ADBE Fractal` | 声明式（逐像素） | 有实现，没对照 |
| Gradient Ramp | `ADBE Ramp` | 声明式（逐像素） | 有对照 2 组，最大差 2 / 平均差 0.06（一致） |
| Grid | `ADBE Grid` | 声明式（逐像素） | 有对照 2 组，最大差 5 / 平均差 0.31（有偏差） |
| Lens Flare | `ADBE Lens Flare` | 声明式（逐像素） | 有实现，没对照 |
| Paint Bucket | `ADBE Paint Bucket` | Rust | 有实现，没对照 |
| Radio Waves | `APC Radio Waves` | Rust | 有对照 170 帧，一半的平均差 ≤ 0.004；蒙版形状 0.04–3.6（AE 描蒙版时略歪）。图像等高线的大小是近似 |
| Scribble | `ADBE Scribble Fill` | Rust | 有对照 4 组，最大差 255 / 平均差 7.00（有偏差） |
| Stroke | `ADBE Stroke` | Rust | 有对照 15 组，最大差 1–10 / 平均差 ≤ 0.4（差在笔刷边上）。起点落在笔刷步长的整数倍上时，AE 的第一笔在起点之前一步（取起点之前最后一个，不含起点），原来闭合路径起点 30% 的一组差 227，改后 3。另量过：1 像素笔刷 BAE 重约 10%（差 21），16 bpc 曲线 11 |
| Vegas | `APC Vegas` | Rust | 有对照 6 组，最大差 225 / 平均差 1.50（有偏差） |
| Write-on | `ADBE Write-on` | Rust | 有对照 7 组，最大差 4 / 平均差 0.04（有偏差） |

### Immersive Video

| 效果 | matchName | BAE 实现 | 状态 |
|---|---|---|---|
| VR Blur | `Mettle SkyBox Blur` | 声明式（计算） | 有实现，没对照 |
| VR Chromatic Aberrations | `Mettle SkyBox Chromatic Aberrat` | 声明式（计算） | 有实现，没对照 |
| VR Color Gradients | `Mettle SkyBox Color Gradients` | 声明式（计算） | 有实现，没对照 |
| VR Converter | `Mettle SkyBox Converter` | 声明式（计算） | 有实现，没对照 |
| VR De-Noise | `Mettle SkyBox Denoise` | 声明式（计算） | 有实现，没对照 |
| VR Digital Glitch | `Mettle SkyBox Digital Glitch` | 声明式（计算） | 有实现，没对照 |
| VR Fractal Noise | `Mettle SkyBox Fractal Noise` | 声明式（计算） | 有实现，没对照 |
| VR Glow | `Mettle SkyBox Glow` | 声明式（计算） | 有实现，没对照 |
| VR Plane to Sphere | `Mettle SkyBox Project 2D` | 声明式（计算） | 有实现，没对照 |
| VR Rotate Sphere | `Mettle SkyBox Rotate Sphere` | 声明式（计算） | 有实现，没对照 |
| VR Sharpen | `Mettle SkyBox Sharpen` | 声明式（计算） | 有实现，没对照 |
| VR Sphere To Plane | `Mettle SkyBox Viewer` | 声明式（计算） | 有实现，没对照 |

### Keying

| 效果 | matchName | BAE 实现 | 状态 |
|---|---|---|---|
| Advanced Spill Suppressor | `ADBE Spill2` | Rust | 标准方法 18 组一致（绿、蓝总量正好相等时除外）；极致方法 16 位 291 组、8 位 13 组一致（最大差 1；去饱和正好是 0 时，和主色同色相的像素除外，AE 自己在那里也不稳定） |
| CC Simple Wire Removal | `CC Simple Wire Removal` | Rust | 两组参数各比一帧：平均差 0.89，0.0% 的像素差超过 16 级 |
| Color Difference Key | `ADBE Color Difference Key` | 声明式（计算） | 有对照 178 组，最大差 2（“更精确”的四格预览除外） |
| Color Range | `ADBE Color Range` | 声明式（逐像素） | 有对照 168 组：8 位 132 组，99.8% 的像素最多差 1；差得多的是 Lab 里正好压在界限上的颜色（Lab 级数 97.7% 和 AE 相同，其余差 1） |
| Difference Matte | `ADBE Difference Matte2` | Rust | 有对照 36 组，平均差 ≤ 1.8（模糊 30 时） |
| Extract | `ADBE Extract` | 声明式（逐像素） | 有对照 36 组，一致（最大差 1） |
| Inner/Outer Key | `ADBE ATG Extract` | Rust | 有对照 119 组。抠像、单条路径、收缩、羽化、阈值、反转、混合 79 组：77 组每个像素最多差 1，另 2 组各有两个像素差 3。清理笔触 27 组：透明度最多差 4。图层有透明处 6 组：挨着全透明处的边有偏差（BAE 不留全透明像素的颜色）。纯杂色图 7 组：个别像素算确定还是不确定和 AE 不同，旁边的跟着变 |
| Key Cleaner | `ADBE KeyCleaner` | Rust | 有实现，没对照 |
| Keylight (1.2) | `Keylight 906` | Rust | 12-23 按 AE 26.2.1 的插件重做了颜色校正（两组）、屏幕增益、裁剪、替换方式和来源裁切：六种颜色 13 组参数 32 位逐像素一致；绿幕画面 47 组单独改一个参数，除裁剪回滚 4 级外平均差都在 2.6 以内（以前最多 15.7）。以前：有对照 29 组，最大差 115 / 平均差 4.70（有偏差：收缩/扩展的边缘像素；其余 0–23） |
| Linear Color Key | `ADBE Linear Color Key2` | 声明式（逐像素） | 有对照 10 组，最大差 6 / 平均差 0.35（有偏差） |
| Unmult | `ADBE Unmult` | 声明式（逐像素） | 有实现，没对照 |

### Matte

| 效果 | matchName | BAE 实现 | 状态 |
|---|---|---|---|
| Matte Choker | `ADBE Matte Choker` | Rust | 有对照 82 组（Alpha）：16 位最大差 2.8，8 位最大差 6；几何柔和度 ≥ 5.5 时离图层边 3 像素以内除外，最多差 23 |
| Refine Hard Matte | `ADBE RefineRBMatte` | Rust | 有实现，没对照 |
| Refine Soft Matte | `ADBE RefineMatte2` | Rust | 有实现，没对照 |
| Simple Choker | `ADBE Simple Choker` | Rust | 有对照 5 组，最大差 6 / 平均差 0.06（8 bpc 两组 5/6，16 bpc 柔边 1–4） |

### Noise & Grain

| 效果 | matchName | BAE 实现 | 状态 |
|---|---|---|---|
| Add Grain | `VISINF Grain Implant` | Rust | 有对照 25 组：颗粒本身是随机的，最大差 152 / 平均差 28.95；蒙版和颜色匹配 9 组，最大差 1 |
| Dust & Scratches | `ADBE Dust & Scratches` | 声明式（计算） | 有对照 6 组，最大差 2 / 平均差 0.07（一致） |
| Fractal Noise | `ADBE Fractal Noise` | Rust | 统计上一致（图案不同，见文末统计对照）；逐像素的 12 组只作回归记录 |
| Match Grain | `VISINF Grain Duplication` | Rust | 有实现，没对照 |
| Median | `ADBE PS Median` | 声明式（计算） | 有对照 7 组，最大差 2 / 平均差 0.11（一致） |
| Median (Legacy) | `ADBE Median` | 声明式（计算） | 有实现，没对照 |
| Noise | `ADBE Noise2` | 声明式（逐像素） | 有对照 2 组，最大差 65 / 平均差 31.24（有偏差） |
| Noise Alpha | `ADBE Noise Alpha2` | 声明式（逐像素） | 统计上一致（杂点位置不同，见文末“杂色 Alpha、杂色 HLS”） |
| Noise HLS | `ADBE Noise HLS2` | 声明式（逐像素） | 统计上一致（杂点位置不同，见文末“杂色 Alpha、杂色 HLS”） |
| Noise HLS Auto | `ADBE Noise HLS Auto2` | 声明式（逐像素） | 统计上一致（杂点位置不同，见文末“杂色 Alpha、杂色 HLS”） |
| Remove Grain | `VISINF Grain Removal` | Rust | 有实现，没对照 |
| Turbulent Noise | `ADBE AIF Perlin Noise 3D` | Rust | 有实现，没对照 |

### Obsolete

| 效果 | matchName | BAE 实现 | 状态 |
|---|---|---|---|
| Basic 3D | `ADBE Basic 3D` | Rust | 有实现，没对照 |
| Basic Text | `ADBE Basic Text2` | Rust | 参数和 AE 一样；字的位置对过 18 种（字号、对齐、方向、行距、字距、描边），差不到 1 像素 |
| Color Key | `ADBE Color Key` | Rust | 有对照 38 组，一致（最大差 2） |
| Gaussian Blur (Legacy) | `ADBE Gaussian Blur` | Rust | 有对照 1 组，最大差 5 / 平均差 1.53（有偏差） |
| Lightning | `ADBE Lightning` | Rust | 有实现，没对照 |
| Luma Key | `ADBE Luma Key` | Rust | 有对照 57 组，一致（最大差 2） |
| Path Text | `ADBE Path Text` | Rust | 参数和 AE 一样；字的位置对过 19 种（曲线、圆、直线、对齐、边距、缩放、切变、旋转、可视字符），差不到 1 像素。直书字、字偶间距值、差值模式、抖动还没有 |
| Reduce Interlace Flicker | `ADBE Reduce Interlace Flicker` | Rust | 有实现，没对照 |
| Spill Suppressor | `ADBE Spill Suppressor` | 声明式（逐像素） | 有对照 24 组，一致（最大差 1） |
| mocha shape | `ISL MochaShapeImporter` | — | 没有 |

### Perspective

| 效果 | matchName | BAE 实现 | 状态 |
|---|---|---|---|
| 3D Camera Tracker | `ADBE 3D Tracker` | Rust | 有实现，没对照 |
| 3D Glasses | `ADBE 3D Glasses2` | Rust | 有对照 32 组，最大差 1–2 / 平均差 ≤ 0.3（一组半透明图层边上差 16） |
| Bevel Alpha | `ADBE Bevel Alpha` | 声明式（计算） | 有对照 2 组，最大差 3 / 平均差 0.12（有偏差） |
| Bevel Edges | `ADBE Bevel Edges` | Rust | 有对照 21 组，最大差 3 / 平均差 ≤ 0.8 |
| CC Cylinder | `CC Cylinder` | Rust | 按 AE 插件读到的位置和亮度重写（2026-12-22）：两组参数各比一帧，平均差 0.92，0.8% 的像素差超过 16 级。1080p 每帧约 1 毫秒，插件约 40 毫秒 |
| CC Environment | `CC Environment` | Rust | 和 AE 的插件一致：三种贴图、平移、镜头变形、7 个摄像机方向共 28 组，每个像素看到的位置相差不到 0.01 个贴图像素（“Probe”正后方那一个点除外，AE 自己在那里也没有定义）。“Filter Environment”开着时 8 组画面平均差 0.0001。8 位照片平均差 0.07 级，开着过滤时 0.5 级（AE 8 位时往下取整）。合成里没有摄像机时和 AE 的插件一样：二维图层是空的，三维图层用 AE 的默认摄像机。每帧 4K 3.9 毫秒（插件约 130），1080p 2.7 毫秒（插件 67）（M6，贴图 4096×2048，一半的帧开着过滤）。以前平均差 174.23 级 |
| CC Sphere | `CC Sphere` | Rust | 20 多组参数和 AE 的插件比：32 位平均差 0.1 级以内，8 位 1.6 级以内（AE 的插件 8 位时每一步都往下取整，暗 1 级左右）。反射图选“无”时 AE 用自带的云状噪点，我们画一张相似的。画到图层外面的范围和 AE 一样。每帧 4K 3.6 毫秒（插件 200），1080p 2.9 毫秒（插件 52）（M6）。以前两组随机参数差 40.6、1 级 |
| CC Spotlight | `CC Spotlight` | Rust | 按 AE 插件读到的位置重写（2026-12-22）：两组参数各比一帧，平均差 0.87，0.0% 的像素差超过 16 级；AE 的插件在 BAE 里画是 0.78，0.0%。1080p 每帧约 1 毫秒，插件约 7 毫秒 |
| Drop Shadow | `ADBE Drop Shadow` | Rust | 有对照 12 组，最大差 1 / 平均差 0.12（一致） |
| Radial Shadow | `ADBE Radial Shadow` | Rust | 有对照 12 组，最大差 10 / 平均差 1.09（有偏差） |

### Simulation

| 效果 | matchName | BAE 实现 | 状态 |
|---|---|---|---|
| CC Ball Action | `CC Ball Action` | Rust | 90 组参数（5 种图层比例）和 AE 的插件比：32 位平均差 1.6 级以内，多数 0.5 级上下，8 位 2.6 级以内；差在球和球相切的那一条线上。Scatter 和按随机数扭转时，每个球的位置和 AE 不同，散开的范围一样。每帧 4K 7.4 毫秒（插件 114），1080p 2.4 毫秒（插件 67）（M6）。以前平均差 104.93 级 |
| CC Bubbles | `CC Bubbles` | Rust | 随机数和 AE 不同，每个泡的位置不一样；多少、大小、远近、上升和摇摆的快慢、折射、五种明暗都按 AE 的插件量出来，12 种设置对过图。每帧 4K 1.7 毫秒（插件 4.8）（M6）。以前平均差 166.27 级 |
| CC Drizzle | `CC Drizzle` | Rust | 水滴的位置是随机的，和 AE 不同；多少、大小、圈数、快慢、折射和光照都按 AE 的插件量出来，一滴的波形和 AE 相差约 3%，7 种设置对过图。每帧 4K 2.8 毫秒（插件 99）（M6）。灯选 AE Lights 时没有对过。以前平均差 46.03 级 |
| CC Hair | `CC Hair` | Rust | 每根头发长在哪里是随机的，和 AE 不同；根数、长短、粗细、被贴图压倒的方向、下垂、颜色、高光都按 AE 的插件量出来，21 种设置对过图：盖住的面积相差 5 个百分点以内，平均颜色相差一般 2 级以内（高光多的最多 13 级）。每帧 4K 5 毫秒（插件 369 到 468），1080p 4 毫秒（插件 113）（M6）。以前没有长满头发，原图还露在下面，平均差 114.17 级 |
| CC Mr. Mercury | `CC Mr. Mercury` | Rust | 随机数和 AE 不同，每滴的位置不一样；大小、数量、速度、重力、阻力、怎么连成一片、折射和光照都按 AE 的插件量出来，12 种动画逐个对过图。盖住的面积：默认参数 AE 21.9%，我们 20.6%；另外 6 组相差 0.1 到 3 个百分点。第 2 秒时每帧 4K 12 毫秒（插件 1400）（M6）。生产点移动时的 Jet 没有对过 |
| CC Particle Systems II | `CC Particle Systems II` | Rust | 随机数和 AE 不同，每个粒子的位置不一样；9 种动画、17 种粒子、大小、不透明度和颜色的变化、重力、阻力都按 AE 的插件量出来，30 多种设置对过图。盖住的面积一般相差 3 个百分点以内。第 2 秒时每帧 4K 2.4 毫秒（插件 18 到 24）（M6）。以前平均差 131.81 级 |
| CC PS Classic（已过时） | `CC PS Classic` | Rust | 随机数和 AE 不同，每个粒子的位置不一样；17 种动画逐个和 AE 的插件对过图，盖住的面积相差 13% 以内（Rain Drops 按 8 个时刻平均）。每帧 4K 4.5 毫秒（插件 118）（M6） |
| CC PS LE Classic（已过时） | `CC PS LE Classic` | Rust | 同上，21 种动画；盖住的面积相差 13% 以内。每帧 4K 3.3 毫秒（插件 14）（M6） |
| CC Particle World | `CC Particle World` | Rust（装了 AE 时控件用 AE 的插件，画面由 BAE 画） | 随机数和 AE 不同，每个粒子的位置不一样；11 种动画、22 种粒子、贴图、重力、阻力、地面、镜头、雾、光、不透明度贴图都按 AE 的插件量出来，60 多种设置对过图。盖住的面积和亮度一般相差一成以内，立体粒子的大小和明暗相差 1% 以内；谁盖住谁和 AE 一样。每帧 4K 2.2 毫秒（插件 8.4）（M6），7500 个大粒子约 11 毫秒。以前平均差 50.06 级 |
| CC Pixel Polly | `CC Pixel Polly` | Rust | 碎片的格子、重力、爆开的速度、旋转快慢、明暗和取色都按 AE 的插件量出来，11 种设置对过图；随机数和 AE 不同，每一片飞的方向、转法不一样。没有随机的部分（只有重力）和插件平均差 0.05 到 0.4 级。爆开时每帧 4K 3.8 毫秒（插件 243），1080p 1.5 毫秒（插件 63）（M6）。以前碎片只有一半大，重力只有四分之一，平均差 48.16 级 |
| CC Rainfall | `CSRainfall` | Rust | 随机数和 AE 不同，每一滴的位置不一样；多少、远近、长短、粗细、风、扩散、地面、颜色都按 AE 的插件量出来，15 种设置对过图。雨很淡时（默认设置）整体比 AE 亮 0.5 级。每帧 4K 2 毫秒（插件 13）（M6）。以前平均差 5.45 级 |
| CC Scatterize | `CC Scatterize` | Rust | 只有 Twist 时，和 AE 的插件平均差 2.5 级（60 度）到 11 级（转一圈多），平均不透明度相差 2 个百分点以内，连纹路都一样。有 Scatter 时每个点飞到哪里是随机的，散开的范围和疏密一样。每帧 4K：只散开 18 毫秒（插件 478），又散又扭 47 毫秒（插件 664）（M6）。左右都是 90 度、整层只剩一条线时不画。以前平均差 115.61 级 |
| CC Snowfall | `CSSnowfall` | Rust | 和 CC Rainfall 同一套画法，12 种设置对过图，整体亮度和 AE 相差 0.2 级以内。摆动（Wiggle）没有逐项量过。每帧 4K 2 毫秒（插件 9）（M6）。以前平均差 17.89 级 |
| CC Star Burst | `CC Star Burst` | Rust | 球的大小、远近、速度、循环、淡入淡出、明暗都按 AE 的插件量出来；Scatter 是 0 时和插件平均差 0.4 级以内。有 Scatter 时每个球的位置和 AE 不同，散开的范围和盖住的面积一样。每帧 4K 1.2 毫秒（插件 19 到 27）（M6）。以前平均差 86.32 级 |
| Card Dance | `APC CardDanceCam` | Rust | 照 AE 26.2.1 重写（12-24）：位置、旋转、缩放的单位和方向，三种旋转顺序，强度、红、绿、蓝、Alpha 和两种坡度，背面图层，行随列，卡片的远近遮挡，摄像机和灯光都量过。大多数设置平均差 0 到 1.5 级，差在卡片边缘的一像素上；两张透明的卡片叠在一起差 3.1 级；边角定位用长焦配很斜的角时差得多 |
| Caustics | `APC Caustics` | Rust | 照 AE 26.2.1 重写（12-24）：折射、平滑、焦散、天空的倒影、点光源和平行光、高光、各种叠加都是量出来的。304 组（长宽比 1:2 到 3:1）平均差 0.57 级，281 组不到 1 级、291 组不到 2 级；以前平均差 34 级。还差的：水面陡过 45 度时焦散差几级；“平滑”是 1、水面图又是 8 位时，每一级的台阶都被放大，BAE 和 AE 的碎纹不同；AE 把折射的位置取整到像素，BAE 不取整，更平滑；“模糊”AE 用缩小图取样，BAE 用高斯，宽窄一样 |
| Foam | `APC Foam` | Rust | 照 AE 26.2.1 重写（12-24）：泡泡一步 1/30 秒地算，和合成的帧率无关；产生的快慢、大小和差异、长大、寿命、初始速度、风、粘度、湍流、摇摆、互相推开、粘在一起、挤破、破掉时把旁边的吸过去、缩放、综合大小、流动映射、环境映射、三种混合、三种方向都是从 AE 的图里量出来的，一千二百多格。两个泡互相推开，13 组设置大多差 1 像素、最多差 5 像素（1280 宽）；一百到三百个泡散开的远近差一成以内（粘性 2 时远两成）。随机数和 AE 不同，每个泡在哪里不一样。17 种气泡纹理是 BAE 自己画的，颜色和透明度相近：AE 那套是图片，不能用。还差的：强度低时，挤破的多少只是接近（差两三成，强度 3 的一大群里 BAE 破得更多）；会动的流动映射图层，整段都按当前这一帧算。默认设置 4K 一帧 1.2 毫秒（M6） |
| Particle Playground | `ADBE Playgnd` | Rust | 照 AE 26.2.1 重写（12-24）：和 AE 一样，合成的一帧算一步，所以换帧率样子会变。发射、网格、图层爆炸、粒子爆炸、重力、排斥、墙、两种属性映射、选择映射、年龄都是从 AE 的图里量出来的，四百多格。没有随机的 328 格平均差 0.14 级，314 格不到 1 级：发射、重力、摩擦、质量、扭矩、排斥、撞墙弹回和弹回以后的自转、映射，点的个数全对，99% 的点位置差 0.01 像素以内；差在放大过的点的边缘，AE 的虚一些。随机数和 AE 不同（往哪飞、多快、爆开的方向），范围一样。还差的：文字（“选项”里打的字）没有做，永远是点或图层；属性映射里的“字符”“字体大小”“时间偏移”不起作用；会动的映射图层，整段都按当前这一帧算；“图层映射”的随机时间偏移，所有粒子用同一帧；最多一百万个粒子，再多就不再产生 |
| Shatter | `APC Shatter` | Rust | 照 AE 26.2.1 重写（12-24）：碎片有厚度，在空间里飞、翻、落。力的大小、半径和到达的先后，重力、粘度、大块和小块的差别、旋转，渐变阈值，随时间变化的参数，摄像机、灯光、三种面的模式，自定义碎片图，线框和作用力都量过。没有随机的设置平均差 0.1 到 1.6 级，差在碎片边缘的一像素上。和 AE 不同的：随机数（样子一样，每一片的方向不同）；“玻璃”的裂纹是 BAE 自己的，AE 那套是画出来的图；合成里没有动的碎片，半透明时 BAE 能看到它们之间的侧面。4K 一帧，不透明的 4.9 毫秒（默认，10 块宽）、9.5 毫秒（50 块宽），半透明的 13.6 毫秒（M6） |
| Wave World | `APC Wave World` | Rust | 照 AE 26.2.1 重写（12-24）：水面按浅水方程一步 1/90 秒地算，和合成的帧率无关；波形速度、阻尼、网格分辨率、反射边缘、预滚动、水深和地面的陡度、两种创建程序的形状和大小都是量出来的。高度映射：默认速度平均差 0.3 级，15 组速度和网格（速度 0.5 到 5，网格 20 到 200）平均差 0.3 到 4 级，差在振幅大时环的附近。放 11 到 100 秒，水面起伏的大小和 AE 差不多，也不会越来越大。线框：20 组角度和参数，线都在一个像素以内；振幅 3、水花乱溅时八成的线在一个像素以内。不一样的：预览降低分辨率时 BAE 的网格不跟着变粗（“网格分辨率降低采样”不起作用），所以预览和成片一样；会动的地面图层，整段水都按当前这一帧的地面算，不留下它走过的痕迹 |

### Stylize

| 效果 | matchName | BAE 实现 | 状态 |
|---|---|---|---|
| Brush Strokes | `ADBE Brush Strokes` | 声明式（计算） | 有实现，没对照 |
| CC Block Load | `CS BlockLoad` | Rust | 和 AE 的插件逐像素相同；“Completion”正好落在一排的交界时差一排。每帧 4K 2.8 毫秒（插件 6.8）（M6）。以前平均差 25.32 级 |
| CC Burn Film | `CC Burn Film` | Rust | 每个烧斑在哪里、多大是随机的，和 AE 不同；中心的洞、烧斑从中心向外依次出现、变黑再变透明的过程按 AE 的插件量出来，9 种设置对过图。整个图层的平均亮度：20% 到 60% 之间和 AE（8 个种子平均）相差 4 个百分点以内。每帧 4K 6 毫秒（插件 41）（M6）。以前平均差 19.38 级 |
| CC Glass | `CC Glass` | Rust | 13 种设置和 AE 的插件比，平均差 1.1 级以内，没有像素差超过 16 级（以前默认 5.5）。每帧 1080p 4–8 毫秒（插件 28–61），4K 9–18 毫秒（插件 92–251）（M6） |
| CC HexTile | `CS HexTile` | Rust | 按 AE 插件读到的位置重写（2026-12-22）：两组参数各比一帧，平均差 0.87，0.0% 的像素差超过 16 级；AE 的插件在 BAE 里画是 0.87，0.0%。1080p 每帧约 1 毫秒，插件约 131 毫秒 |
| CC Kaleida | `CC Kaleida` | Rust | 按 AE 插件读到的位置重写（2026-12-22）：两组参数各比一帧，平均差 0.87，0.0% 的像素差超过 16 级；AE 的插件在 BAE 里画是 0.88，0.0%。1080p 每帧约 1 毫秒，插件约 74 毫秒 |
| CC Mr. Smoothie | `CC Mr. Smoothie` | Rust | 照 AE 26.2.1 重写（12-23），不再走 AE 的插件：118 组（采样点距离、方向、四种循环、相位、八种 Property、透明、流动图层大小不同），平均差 0.4 以内 |
| CC Plastic | `CC Plastic` | Rust | 10 种设置和 AE 的插件比（拿自己当凹凸图层）：默认 0.9 级，柔和度 0 是 1.3，裁切 0.7–3.0，拿红色通道当凹凸又不柔和 4.1（很陡、背光的地方灰尘项不同）。以前柔和度 0 差 11 级 |
| CC RepeTile | `CC RepeTile` | Rust | 除“随机”外的 16 种拼贴和 AE 的插件一样，“混合边框”平均差 0.7 级以内；随机拼贴每块朝哪边是自己的。每帧 1080p 2.8 毫秒（插件 9.2），4K 4.5 毫秒（插件 18.8）（M6）。以前 6 到 15、17 这些拼贴差几十级 |
| CC Threshold | `CC Threshold` | 声明式（逐像素） | 12 组参数和 AE 的插件比，平均差 0.6 级以内。每帧 1080p 2.7 毫秒（插件 8.6），4K 6.3 毫秒（插件 13.7）（M6）。以前差 3.6 到 95 级 |
| CC Threshold RGB | `CC Threshold RGB` | 声明式（逐像素） | 两组参数各比一帧：平均差 1.4，0.6% 的像素差超过 16 级 |
| CC Vignette | `CS Vignette` | Rust | 按 AE 插件读到的位置重写（2026-12-22）：两组参数各比一帧，平均差 1.08，0.0% 的像素差超过 16 级；AE 的插件在 BAE 里画是 0.78，0.0%。1080p 每帧约 1 毫秒，插件约 16 毫秒 |
| Cartoon | `ADBE Cartoonify` | Rust | 有对照 10 组，最大差 2 / 平均差 0.05 以内（一致）；另有 16 组设置逐个浮点数对过，差 0.002 以内 |
| Color Emboss | `ADBE Color Emboss` | Rust | 有对照 5 组，最大差 2 / 平均差 0.39（一致） |
| Emboss | `ADBE Emboss` | Rust | 有对照 6 组，最大差 2 / 平均差 0.91（一致） |
| Find Edges | `ADBE Find Edges` | 声明式（计算） | 有对照 6 组，最大差 1 / 平均差 0.09（一致） |
| Glow | `ADBE Glo2` | Rust | 有对照 53 组，最大差 0–20 / 平均差 0–1.6（有偏差，只剩发光操作“发光预乘”差 93）。12-16 照 AE 26.2.1 实测改：发光操作里发光是底层、原始图层是上层（正常模式看到的是原图盖在发光上；对称的相加、滤色、相乘、变亮等原来就对，正常、叠加、溶解等原来反了，差 131–192）；色相、饱和度、颜色、明度四种按发光不透明算（有一点发光就当作不透明）；亮度模板按原图预乘后的亮度。发光强度乘的是发光的直色、8/16 bpc 封顶 1，不乘 alpha（图层边上原来乘高了，差 63）。基于 Alpha 的发光用 A 和 B 渐变上色（默认白、黑、三角形，所以“原始颜色”是 1 − |2x − 1| 的灰），原来是纯白，差 180。A 和 B 颜色：强度取原色的亮度（0.299/0.587/0.114）过阈值、模糊后的单一值 x，颜色 = mix(B, A, g)，循环 = fract((x + 相位/360) × 循环次数)（整数处取 1 不回到 0），中点 m 按 1 − m 用，原来差 25–211。32 bpc 下 AE 的颜色辉光提取不封顶（白色过 60% 阈值是 3.69 倍），基于 Alpha 的仍封顶 |
| Mosaic | `ADBE Mosaic` | Rust | 有对照 7 组，最大差 2 / 平均差 0.50（一致） |
| Motion Tile | `ADBE Tile` | Rust | 有对照 15 组，最大差 2 / 平均差 0.56（一致） |
| Posterize | `ADBE Posterize` | 声明式（逐像素） | 有对照 7 组，最大差 1 / 平均差 0.06（一致） |
| Roughen Edges | `ADBE Roughen Edges` | Rust | “粗糙化”和“粗糙色”按 AE 实测重写（12-22）：不加分形时最大差 5（对照 clean1）；分形的颗粒大小、强度、八度和 AE 一致，图案不同（随机数不公开）。其余六种（12-27）：不加分形时曲线和 AE 一致（剪切、尖刺、生锈差 0.002 以内，影印的边缘差 0.025 以内）；加分形比的是离边缘每个距离上的平均和起伏 |
| Scatter | `ADBE Scatter` | 声明式（计算） | 有实现，没对照 |
| Strobe Light | `ADBE Strobe` | 声明式（逐像素） | 有对照 21 组，最大差 2 / 平均差 1.15（一致）；12-27 改对两处：“闪光持续时间”是一个周期里露出原图的时间，“随机闪光概率”是每一帧反过来的可能 |
| Texturize | `ADBE Texturize` | Rust | 有对照 5 组，最大差 0 / 平均差 0.00（一致） |
| Threshold | `ADBE Threshold2` | 声明式（逐像素） | 有对照 8 组，最大差 2 / 平均差 0.05（一致） |

### Text

| 效果 | matchName | BAE 实现 | 状态 |
|---|---|---|---|
| Numbers | `ADBE Numbers2` | Rust | 有实现，没对照 |
| Timecode | `ADBE Timecode` | Rust | 有实现，没对照 |

### Time

| 效果 | matchName | BAE 实现 | 状态 |
|---|---|---|---|
| CC Force Motion Blur | `CC Force Motion Blur` | Rust | 20 组参数和 AE 的插件比：取哪些帧、各占多少完全一样；32 位平均差 0，8 位 0.8 级以内（插件往下取整）。默认参数每帧 4K 4.6 毫秒（插件 68），1080p 1.4 毫秒（插件 23）（M6）。以前两组随机参数差 0、8.6 级 |
| CC Wide Time | `CC Wide Time` | Rust | 12 组参数和 AE 的插件比：取哪些帧、各占多少完全一样；32 位平均差 0，8 位 1.7 级以内（插件往下取整）。默认参数每帧 4K 2.0 毫秒（插件 45），1080p 0.8 毫秒（插件 12）（M6）。以前差 3、21 级 |
| CC Time Blend | `CC Time Blend` | Rust | AE 26.2.1 里它不混前面的帧（逐帧存图和渲染队列各 8 帧，8 种设置）：“混合”“混合 - 经典”从透明开始时图层变淡，其余不变。39 组参数和 AE 的插件比平均差 1 级以内 |
| CC Time Blend FX | `CC Time Blend FX` | Rust | 同 CC Time Blend；“Paste”和“Copy”之间也不传画面 |
| Echo | `ADBE Echo` | Rust | 有对照 14 组，最大差 2 / 平均差 1.15（一致） |
| Pixel Motion Blur | `ADBE OFMotionBlur` | Rust | 有实现，没对照 |
| Posterize Time | `ADBE Posterize Time` | Rust | 有对照 5 组，最大差 2 / 平均差 0.50（一致） |
| Time Difference | `ADBE Difference` | Rust | 有实现，没对照 |
| Time Displacement | `ADBE Time Displacement` | Rust | 有对照 10 组，最大差 2 / 平均差 0.50（一致） |
| Timewarp | `ADBE Timewarp` | Rust | 有实现，没对照 |

### Transition

| 效果 | matchName | BAE 实现 | 状态 |
|---|---|---|---|
| Block Dissolve | `ADBE Block Dissolve` | Rust | 有对照 11 组，块消失的顺序和 AE 一样：硬边和柔化边缘逐像素一致，羽化最大差 9 / 平均差 1.06 |
| CC Glass Wipe | `CC Glass Wipe` | Rust | 26 组参数和 AE 的插件比：平均差 0.5 级以内。有 5 组到 2.9 级：AE 的插件在已经揭开的那一片算出很小的误差，整片蒙上一层 3% 的灰，换一点参数就没有；我们不蒙。每帧 4K 5.8 毫秒（插件 775），1080p 2.4 毫秒（插件 197）（M6）。以前两组随机参数差 0、7.3 级 |
| CC Grid Wipe | `CC Grid Wipe` | 声明式（逐像素） | 98 组参数，平均差 ≤ 0.4，25 格时 1.9（格线交叉处的边缘像素） |
| CC Image Wipe | `CC Image Wipe` | Rust | 有对照 130 组：平均差 ≤ 0.3，硬边（柔和度 0）上少数像素差一级过渡；全透明像素的隐藏颜色 BAE 不保留，按直通颜色算的几项（红、绿、蓝、色相、饱和度）在那里不同 |
| CC Jaws | `CC Jaws` | 声明式（逐像素） | 99 组参数：Spikes 一致，另外三种平均差多在 5 以内（边缘像素），齿只有几个像素宽时到 14 |
| CC Light Wipe | `CC Light Wipe` | 声明式（计算） | 19 组参数，平均差 ≤ 1；不再走 AE 的插件 |
| CC Line Sweep | `CS LineSweep` | 声明式（逐像素） | 已对照 28 组（`cases-usage-1.json` 和白底几何探针），最大差 2（一致） |
| CC Radial ScaleWipe | `CC Radial ScaleWipe` | 声明式（计算） | 32 组参数，平均差 ≤ 0.9 |
| CC Scale Wipe | `CC Scale Wipe` | Rust | 按 AE 插件读到的位置重写（2026-12-22）：两组参数各比一帧，平均差 0.85，0.0% 的像素差超过 16 级；AE 的插件在 BAE 里画是 0.85，0.0%。1080p 每帧约 1 毫秒，插件约 4 毫秒 |
| CC Twister | `CC Twister` | Rust | 有对照 30 组：平均差 ≤ 0.2，差得多的只有转到侧面的那一行 |
| CC WarpoMatic | `CC WarpoMatic` | Rust | 149 组参数，平均差 ≤ 0.3；两个图层大小不同时按 AE 拉伸 |
| Card Wipe | `APC CardWipeCam` | Rust | 照 AE 26.2.1 重写（12-23）：98 组平均差 1.4 以内，差在卡片边缘的一两像素上；随机时间、随机植入和抖动的随机数还是 BAE 自己的；抖动的幅度和快慢照 AE 实测改（每张卡片各自随机）。合成摄像机、合成灯光照 AE（12-24）：五种情况平均差 0.33 到 0.91 级；边角定位的视点由四个角反推，长焦配很斜的角时还有差 |
| Gradient Wipe | `ADBE Gradient Wipe` | Rust | 有对照 6 组，最大差 5 / 平均差 0.50（有偏差） |
| Iris Wipe | `ADBE IRIS_WIPE` | Rust | 有对照 86 组，羽化最大差 3；不羽化只有边缘像素的抗锯齿不同 |
| Linear Wipe | `ADBE Linear Wipe` | Rust | 有对照 4 组，最大差 11 / 平均差 0.67（有偏差）；另有羽化 1–50 的 11 组，最大差 1–11 |
| Radial Wipe | `ADBE Radial Wipe` | Rust | 有对照 4 组，最大差 9 / 平均差 0.77（有偏差）；另有羽化 0–64 的 11 组 |
| Venetian Blinds | `ADBE Venetian Blinds` | Rust | 有对照 3 组，最大差 17 / 平均差 1.68（有偏差）；不羽化时 AE 边缘的抗锯齿方式不同（平均差约 1.5） |

### Utility

| 效果 | matchName | BAE 实现 | 状态 |
|---|---|---|---|
| Apply Color LUT | `ADBE Apply Color LUT2` | Rust | 有对照 3 组，最大差 2 / 平均差 0.17（一致） |
| CC Overbrights | `CC Overbrights` | 声明式（逐像素） | 两组参数各比一帧：平均差 0.85，0.0% 的像素差超过 16 级 |
| Cineon Converter | `ADBE Cineon Converter2` | Rust | 有对照 43 组，平均差 ≤ 1.0，多数最大差 1（高光滤除较大时白场附近差 7–16） |
| Color Profile Converter | `ADBE ProfileToProfile` | Rust | 有对照：76 个配置文件，进、出各一次，每次 24 种颜色。152 次里 114 次最大差 ≤ 0.6；其余差在比白还亮的颜色上，最大差多在 8 以内（写成 HLG W1000 42.6，写成 e-sRGB 15）。胶片和老摄影机的 26 个没有公开公式，BAE 没有 |
| Grow Bounds | `ADBE GROW BOUNDS` | Rust | 有实现，没对照 |
| HDR Compander | `ADBE Compander` | 声明式（逐像素） | 有对照 154 组（8、32 bpc），每组 38 种颜色，最大差 1.0 / 平均差 0.09（一致） |
| HDR Highlight Compression | `ADBE HDR ToneMap` | 声明式（逐像素） | 有对照 186 组（8、32 bpc），每组 38 种颜色，最亮到白的 64 倍，最大差 1.3 / 平均差 0.11（一致）；线性工作空间没对照 |

## Cryptomatte 对照

AE 把 Cryptomatte 的选择以对象名存进工程（Nuke 的列表格式，只有清单里没有的 ID 才写成 `<hex>`）。BAE 原来只认 `<hex>`，名字选择导入后整条设置被丢掉，输出为空；95fb49800 修好。

- 样例：Psyop/Cryptomatte 仓库的 bunny（对象、材质）、cornellBox（名字带 `[ ] ? *`，通道名为 R/G/B/A）、testGrid（一万多个对象、半透明）。
- 覆盖：名字、`<hex>`、多个对象、记录里没有清单、带特殊字符的名字，四种输出（Colors、Matted Colors、Matted RGBA、Matte Only）和 Selection Mode。
- 结果：22 组全部一致，最大差 0.25/255（16 位量化），平均差约 5e-5。AE 把 `*` 和 `?` 当普通字符，不当通配符。
- 注意：AE 32 bpc 工程里 `saveFrameToPng` 输出的 Cryptomatte 颜色和 Matte Only 只有正确值的十分之一，渲染队列的结果是对的。所以 32 bpc 的参考图不能用 `saveFrameToPng`，这里用 16 bpc 工程。
- 多层 EXR 的图层画面：AE 只用第一个 part 里不带前缀的 R/G/B/A。Blender 的多层 EXR 只有 `ViewLayer.Combined.*`，在 AE 里是不透明黑，Combined 要用 EXtractoR 取。BAE 原来直接导入 EXR 时会自动挑 Combined，导致 Matted RGBA 和 AE 不同；0a0148949 改成和 AE 一样。

## EXtractoR 对照

自造的多通道 EXR（半精度和单精度通道、根 RGBA 和带前缀的层），在 AE 工程里用脚本改写 EXtractoR 的通道记录。覆盖：把不同通道接到 R/G/B/A、黑白点、UnMult、通道不存在、接到 Alpha。8 组全部一致，最大差 0.27/255。

## 分形杂色、湍流置换的统计对照

AE 的格点值来自没有公开的生成器：黑盒取样、换种子、演化和表达式 `noise` 用的 Perlin 表都推不出来。按用户的决定，这两个效果不追像素。画面图案和 AE 不同，但统计上一致：幅度、频率和变化快慢与 AE 相同。

对照方法：
- AE 26.2 用脚本出图。分形杂色是 640×360，缩放 30，即一格 20 像素；32 bpc，允许 HDR 结果。湍流置换在 1920×1080 的坐标图上做，从输出颜色读出每个像素的位移。
- 同样的设置存成 .aep，BAE 打开同一个工程渲染。
- 比较的量：直方图（平均、标准差、5/50/95% 分位）、相邻像素差（细节的多少）、按倍频程分段的功率谱、演化时的逐帧变化。功率谱距离 0 是相同，1 是完全不同；单个种子的随机起伏约 0.05–0.15。

### 分形杂色

照 AE 实测改的：
- **格子和偏移**：缩放 100 时格子 66.67 像素，“偏移（湍流）”整格平移，原来就对。
- **格点值**（12-22 重做）：每个格点沿“演化”走一条三次 B 样条，每 90° 一个独立的均匀随机值，各格点相位不同，再以 0.5 为中心乘 1.14。标准差 0.228，偶尔略超出 0–1（−0.06 到 1.05），AE 只在最后输出时剪切。单个块跟踪 720°，样条拟合的残差 0.32 级，就是 8 位取整的误差；直线、Catmull-Rom 和别的间隔差 1–5 级。
- **杂色类型**：
  - 块：格点值本身。
  - 线性：双线性插值。
  - 柔和线性：smoothstep 双线性。用 AE 同一组格点验证，误差 0.007。
  - 样条：横竖两个方向各一次三次 B 样条，每个方向乘 1.14，合起来 1.3。原来用的是 Catmull-Rom。
- **分形类型（每个八度的取值）**：每个八度把杂色 n 变成一个值，r = |2n − 1|。
  - 湍流平滑 r²，湍流基本 smoothstep(r)，湍流锐化 2r/(1 + r)，最大值 r。
  - 岩石：0.25 到 0.75 的台阶，在 n = 0.44–0.56 之间过渡。
  - 模糊：锐化的取值，查找位置沿 x 被杂色拖动。
  - 旋涡：r，查找位置按杂色旋转。
- **八度的叠加**（12-22 重做）：用 AE 同一个种子、复杂度 1 到 6 的图逐像素反算。
  - 相加（基本、动态、子尺度、细丝）：ctr + (f₀ − ctr + Σ wᵢ(fᵢ − ctr)) / (1 + 0.494 Σ wᵢ)。原来每个八度多乘了 0.95 的幂。
  - 滤色（湍流三种、模糊、旋涡）：1 − Π(1 − wᵢ fᵢ)。子影响 70 时量到的权重是 0.701、0.492、0.345、0.243，就是 0.7 的幂，没有原来的 0.95。
  - 很小的八度淡出：某个八度的缩放（百分数）减 1.25 就是它的权重系数，最多 1；块约 1.5 像素以上不变，约 0.83 像素以下完全不画。所以小缩放时复杂度 6 和 10 的画面完全一样。宽高不同时按较大的一边算，这一点没有量过。
  - 取最大值（最大值类型）。
- **复杂度和子设置**：wᵢ = 子影响^i，最后一个八度按复杂度的小数部分。复杂度 1.5、2（子影响 30/70/100）、3、6 都对上。子缩放、子旋转、子位移、居中子缩放的结果和 AE 一致：第二个八度的格子周期 11/22/34 像素（子缩放 30 时 6 像素），旋转后对角方向的能量，对比度都在 5% 以内。
- **溢出**：剪切、反绕照旧。柔和固定改成 0.5 + 0.5x/(1 + |x|)，x = 2(v − 0.5)。原来用 tanh，太硬：v = 1.05 时 0.90，AE 是 0.76。
- **演化**：每个格点有自己的相位，沿上面的样条走，每 90° 一个新值，画面匀速变化。和 0° 的相关在 30°/90°/180° 是 0.93/0.49/0.05，AE 是 0.93/0.51/0.05（8 个种子平均）。循环演化每圈正好 4 个值，一个周期后完全回到原样。
- **云彩、地形、子尺度、小凸起、细线、细丝**（12-23 重做）：AE 26.2.1 复杂度 1、2 和子影响 30、70 的 16 位图逐像素反算，公式本身的误差在 16 位取整以内（0.0001），细丝 0.0005；细丝配“块”只对到统计。记 a = |2n − 1|，w 是八度的权重。前五种除了各八度，每个像素还多读一份杂色：f 是一份平滑的杂色（不管“杂色类型”选什么，格子是第一个八度的 1/1.03），m 是同样大小、另一套格点的杂色。
  - 云彩：1 − (1 − f)·Π(1 − w·a)。
  - 地形：4·(1 − f)·Π(1 − w·a)。
  - 小凸起：从 m 开始，每个八度 v += w·(2a − 1)·v·(1 − v)。
  - 细线：1 − |2m − 1|·Π(1 + w·a)。
  - 细丝：各八度杂色的坡度（沿 x、y 里大的那个，按一格算）加权相加；“块”是和相邻格子的差。
  - 子尺度：每个八度换成更细的同一种杂色，细 2 的几次方由 f 离中间多远决定，t = min(4·(2f − 1)², 4)，在第 ⌊t⌋ 和下一级之间按小数混合。十个像素里九个在第一级。
  - 只有“分形杂色”这样；“湍流杂色”的这几种还是只对统计。

| 设置 | 平均 AE / BAE | 标准差 AE / BAE | 5%·50%·95% 分位 AE / BAE | 相邻像素差 AE / BAE | 功率谱距离 |
|---|---|---|---|---|---|
| 块，复杂度 1 | 0.513 / 0.496 | 0.231 / 0.228 | 0.14·0.52·0.87 / 0.12·0.50·0.86 | 0.0130 / 0.0136 | 0.11 |
| 线性，复杂度 1 | 0.512 / 0.496 | 0.159 / 0.155 | 0.24·0.52·0.77 / 0.24·0.50·0.74 | 0.0104 / 0.0111 | 0.15 |
| 柔和线性，复杂度 1 | 0.512 / 0.496 | 0.177 / 0.173 | 0.22·0.52·0.80 / 0.21·0.50·0.77 | 0.0112 / 0.0119 | 0.14 |
| 样条，复杂度 1 | 0.515 / 0.496 | 0.149 / 0.142 | 0.26·0.52·0.75 / 0.26·0.50·0.72 | 0.0070 / 0.0072 | 0.20 |
| 默认（复杂度 6），种子 0 | 0.509 / 0.497 | 0.126 / 0.120 | 0.30·0.51·0.72 / 0.30·0.50·0.70 | 0.0237 / 0.0240 | 0.10 |
| 默认（复杂度 6），种子 1 | 0.494 / 0.491 | 0.121 / 0.121 | 0.29·0.49·0.69 / 0.30·0.49·0.69 | 0.0236 / 0.0242 | 0.08 |
| 默认（复杂度 6），种子 2 | 0.504 / 0.497 | 0.122 / 0.121 | 0.31·0.50·0.71 / 0.30·0.50·0.70 | 0.0240 / 0.0243 | 0.06 |
| 默认（复杂度 6），种子 3 | 0.487 / 0.510 | 0.126 / 0.126 | 0.28·0.48·0.70 / 0.30·0.51·0.71 | 0.0241 / 0.0243 | 0.05 |
| 基本，复杂度 1 | 0.512 / 0.496 | 0.177 / 0.173 | 0.22·0.52·0.80 / 0.21·0.50·0.77 | 0.0112 / 0.0119 | 0.14 |
| 基本，复杂度 6 | 0.509 / 0.497 | 0.126 / 0.120 | 0.30·0.51·0.72 / 0.30·0.50·0.70 | 0.0237 / 0.0240 | 0.10 |
| 湍流平滑，复杂度 1 | 0.125 / 0.119 | 0.149 / 0.152 | 0.00·0.07·0.43 / 0.00·0.06·0.43 | 0.0124 / 0.0132 | 0.05 |
| 湍流平滑，复杂度 6 | 0.299 / 0.295 | 0.159 / 0.161 | 0.08·0.28·0.60 / 0.08·0.27·0.60 | 0.0400 / 0.0412 | 0.03 |
| 湍流基本，复杂度 1 | 0.246 / 0.234 | 0.240 / 0.236 | 0.00·0.17·0.73 / 0.00·0.15·0.73 | 0.0219 / 0.0230 | 0.04 |
| 湍流基本，复杂度 6 | 0.520 / 0.509 | 0.201 / 0.198 | 0.19·0.52·0.85 / 0.20·0.50·0.85 | 0.0485 / 0.0486 | 0.02 |
| 湍流锐化，复杂度 1 | 0.414 / 0.404 | 0.237 / 0.232 | 0.05·0.41·0.79 / 0.05·0.40·0.79 | 0.0282 / 0.0300 | 0.05 |
| 湍流锐化，复杂度 6 | 0.743 / 0.729 | 0.131 / 0.132 | 0.50·0.76·0.92 / 0.49·0.74·0.92 | 0.0311 / 0.0313 | 0.03 |
| 动态，复杂度 1 | 0.512 / 0.496 | 0.177 / 0.173 | 0.22·0.52·0.80 / 0.21·0.50·0.77 | 0.0112 / 0.0119 | 0.14 |
| 动态，复杂度 6 | 0.509 / 0.497 | 0.126 / 0.122 | 0.30·0.51·0.72 / 0.30·0.50·0.70 | 0.0237 / 0.0244 | 0.10 |
| 最大值，复杂度 1 | 0.291 / 0.282 | 0.202 / 0.200 | 0.02·0.26·0.66 / 0.02·0.25·0.66 | 0.0219 / 0.0232 | 0.05 |
| 最大值，复杂度 6 | 0.362 / 0.351 | 0.161 / 0.163 | 0.14·0.34·0.66 / 0.13·0.32·0.66 | 0.0242 / 0.0248 | 0.02 |
| 模糊，复杂度 1 | 0.412 / 0.401 | 0.238 / 0.231 | 0.04·0.41·0.79 / 0.05·0.39·0.79 | 0.0345 / 0.0299 | 0.04 |
| 模糊，复杂度 6 | 0.738 / 0.728 | 0.132 / 0.132 | 0.49·0.76·0.92 / 0.49·0.74·0.92 | 0.0335 / 0.0317 | 0.03 |
| 旋涡，复杂度 1 | 0.289 / 0.282 | 0.200 / 0.199 | 0.02·0.26·0.65 / 0.02·0.25·0.65 | 0.0279 / 0.0268 | 0.04 |
| 旋涡，复杂度 6 | 0.596 / 0.581 | 0.148 / 0.149 | 0.34·0.60·0.83 / 0.33·0.58·0.82 | 0.0420 / 0.0412 | 0.04 |
| 岩石，复杂度 1 | 0.520 / 0.500 | 0.228 / 0.233 | 0.25·0.60·0.75 / 0.25·0.50·0.75 | 0.0120 / 0.0128 | 0.10 |
| 岩石，复杂度 6 | 0.513 / 0.483 | 0.166 / 0.167 | 0.23·0.52·0.78 / 0.21·0.48·0.76 | 0.0376 / 0.0395 | 0.10 |
| 云彩，复杂度 1 | 0.629 / 0.641 | 0.149 / 0.145 | 0.37·0.64·0.86 / 0.39·0.65·0.86 | 0.013 / 0.012 | 见表下 |
| 云彩，复杂度 6 | 0.785 / 0.792 | 0.101 / 0.098 | 0.60·0.80·0.93 / 0.61·0.80·0.93 | 0.020 / 0.019 | 见表下 |
| 地形，复杂度 1 | 0.934 / 0.931 | 0.156 / 0.160 | 0.55·1.00·1.00 / 0.54·1.00·1.00 | 0.009 / 0.009 | 见表下 |
| 地形，复杂度 6 | 0.751 / 0.739 | 0.252 / 0.252 | 0.29·0.81·1.00 / 0.28·0.78·1.00 | 0.041 / 0.042 | 见表下 |
| 子尺度，复杂度 1 | 0.500 / 0.500 | 0.150 / 0.149 | 0.25·0.50·0.75 / 0.25·0.50·0.75 | 0.014 / 0.015 | 见表下 |
| 子尺度，复杂度 6 | 0.499 / 0.500 | 0.108 / 0.107 | 0.32·0.50·0.68 / 0.32·0.50·0.68 | 0.025 / 0.025 | 见表下 |
| 小凸起，复杂度 1 | 0.432 / 0.433 | 0.181 / 0.181 | 0.15·0.42·0.75 / 0.15·0.42·0.75 | 0.013 / 0.014 | 见表下 |
| 小凸起，复杂度 6 | 0.314 / 0.315 | 0.175 / 0.175 | 0.08·0.29·0.65 / 0.08·0.29·0.65 | 0.024 / 0.024 | 见表下 |
| 细线，复杂度 1 | 0.671 / 0.672 | 0.240 / 0.237 | 0.20·0.72·0.97 / 0.21·0.72·0.97 | 0.026 / 0.027 | 见表下 |
| 细线，复杂度 6 | 0.557 / 0.557 | 0.302 / 0.301 | 0.00·0.61·0.96 / 0.00·0.61·0.96 | 0.039 / 0.040 | 见表下 |
| 细丝，复杂度 1 | 0.219 / 0.217 | 0.138 / 0.138 | 0.04·0.19·0.48 / 0.04·0.19·0.48 | 0.017 / 0.017 | 见表下 |
| 细丝，复杂度 6 | 0.320 / 0.318 | 0.099 / 0.099 | 0.17·0.31·0.50 / 0.17·0.31·0.49 | 0.032 / 0.032 | 见表下 |
| 对比度 300，剪切 | 0.530 / 0.497 | 0.376 / 0.372 | 0.00·0.56·1.00 / 0.00·0.50·1.00 | 0.0216 / 0.0233 | 0.14 |
| 对比度 300，柔和固定 | 0.518 / 0.498 | 0.224 / 0.221 | 0.19·0.55·0.82 / 0.18·0.50·0.81 | 0.0133 / 0.0142 | 0.13 |
| 对比度 300，反绕 | 0.522 / 0.505 | 0.286 / 0.293 | 0.06·0.53·0.95 / 0.05·0.51·0.95 | 0.0325 / 0.0345 | 0.08 |

云彩到细丝这 12 行是 12-23 重做后量的：AE 4 个种子、BAE 16 个种子的平均，相邻像素差量到小数点后三位。功率谱距离没有重算，改比隔 2、5、10、20 像素的自相关：前两档和 AE 差 0.012 以内，隔 10 像素差 0.023 以内，隔 20 像素差 0.052 以内，差得最多的是小凸起。

演化（柔和线性，复杂度 1）：

| 演化 | 和 0° 的相关 AE / BAE | 均方根变化 AE / BAE |
|---|---|---|
| 1° | 1.000 / 1.000 | 0.0021 / 0.0023 |
| 5° | 0.998 / 0.998 | 0.0106 / 0.0115 |
| 10° | 0.993 / 0.991 | 0.0212 / 0.0228 |
| 30° | 0.936 / 0.928 | 0.0627 / 0.0660 |
| 60° | 0.755 / 0.753 | 0.1215 / 0.1235 |
| 90° | 0.508 / 0.535 | 0.1710 / 0.1708 |
| 180° | 0.015 / 0.045 | 0.2414 / 0.2491 |

### 湍流置换

照 AE 实测改的：
- **位移大小**：每个轴的标准差是 0.42 × 数量 × 大小/100。原来和大小无关，而且只有 AE 的 2/3。凸起较平滑、扭转较平滑是凸起、扭转的一半；垂直、水平置换和湍流同量级。
- **特征大小**：约 1.9 × 大小（原来 1 ×）。
- **复杂度**：八度直接相加不归一，权重依次 1、0.93，之后每个乘 0.69，每个细 1.5 倍。AE 复杂度 2/3/6 的位移是复杂度 1 的 1.36/1.51/1.58 倍，相关距离只从 112 缩到 86 像素。原来按权重和归一，复杂度越高位移越小。
- **演化**：和分形杂色同样的格点相位，约 112° 换一个值。原来在 5°/30°/90° 时位移的变化只有 0.45/3.14/12.21 像素，AE 是 1.64/9.42/23.25。循环演化一个周期后完全回到原样。

| 设置（数量 50、大小 100，未注明的为湍流） | 位移标准差 x AE / BAE | 位移标准差 y AE / BAE | 位移中位数 AE / BAE | 99% 位移 AE / BAE | 相关减半距离 AE / BAE |
|---|---|---|---|---|---|
| 湍流，种子 0 | 20.2 / 18.6 | 20.6 / 16.4 | 26.1 / 22.7 | 56.9 / 52.0 | 112 / 106 |
| 湍流，种子 1 | 20.9 / 20.8 | 20.8 / 21.5 | 25.8 / 26.4 | 61.1 / 52.2 | 114 / 105 |
| 湍流，种子 2 | 22.8 / 20.5 | 21.5 / 20.8 | 27.5 / 26.6 | 60.1 / 55.3 | 125 / 141 |
| 凸起 | 22.9 / 22.1 | 20.2 / 18.9 | 25.6 / 21.7 | 64.6 / 70.5 | 88 / 74 |
| 扭转 | 20.2 / 18.9 | 22.9 / 22.1 | 25.6 / 21.7 | 64.6 / 70.9 | 139 / 103 |
| 湍流较平滑 | 21.1 / 18.1 | 18.5 / 16.2 | 26.1 / 21.9 | 55.9 / 50.6 | 143 / 100 |
| 凸起较平滑 | 9.6 / 9.4 | 10.4 / 8.0 | 12.6 / 8.8 | 28.3 / 30.2 | 63 / 72 |
| 扭转较平滑 | 10.4 / 8.0 | 9.6 / 9.4 | 12.6 / 8.9 | 28.3 / 30.6 | 115 / 99 |
| 垂直置换 | 0.0 / 0.3 | 28.0 / 27.0 | 27.8 / 16.9 | 60.0 / 50.6 | — |
| 水平置换 | 19.8 / 13.4 | 0.0 / 0.1 | 18.2 / 15.3 | 50.4 / 28.0 | — |
| 交叉置换 | 19.8 / 13.4 | 23.9 / 25.5 | 27.5 / 28.4 | 71.6 / 52.0 | — |
| 数量 20 | 8.1 / 7.4 | 8.2 / 6.6 | 10.4 / 9.0 | 22.8 / 20.6 | 112 / 106 |
| 数量 100 | 40.4 / 37.2 | 41.2 / 32.8 | 52.2 / 45.6 | 113.7 / 104.5 | 112 / 106 |
| 大小 50 | 10.3 / 10.3 | 11.4 / 10.4 | 13.8 / 12.9 | 29.9 / 28.9 | 64 / 59 |
| 大小 200 | 31.0 / 37.1 | 34.7 / 35.0 | 40.6 / 48.1 | 101.4 / 106.2 | 170 / 304 |
| 复杂度 2 | 28.5 / 26.4 | 24.8 / 24.5 | 34.7 / 32.2 | 68.4 / 74.1 | 105 / 90 |
| 复杂度 3 | 31.7 / 30.8 | 29.2 / 27.9 | 38.7 / 37.5 | 79.5 / 85.2 | 94 / 83 |
| 复杂度 6 | 33.2 / 32.8 | 30.3 / 30.3 | 39.6 / 39.9 | 87.9 / 94.6 | 86 / 77 |

| 演化 | 和 0° 的相关 AE / BAE | 位移的均方根变化（像素）AE / BAE |
|---|---|---|
| 5° | 0.997 / 0.996 | 1.64 / 1.61 |
| 10° | 0.987 / 0.984 | 3.27 / 3.20 |
| 30° | 0.899 / 0.848 | 9.42 / 9.45 |
| 90° | 0.411 / 0.198 | 23.25 / 23.31 |
| 180° | -0.109 / 0.149 | 32.33 / 26.07 |

### 还不一致的地方

- **最大尺度的起伏**：画面宽度 1/3–1/2 那一段的能量，BAE 低一些（四个种子平均 0.127 对 0.170）。AE 和 BAE 的格点在空间上都是白噪声，原因没找到。更细的各段和相邻像素差都对上了。
- **细丝配“块”杂色、“湍流杂色”里的云彩到细丝**：只对到统计，公式没有查清。
- **湍流置换的方向性置换**：垂直、水平置换一个种子只有 6–10 个起伏，只对到 ±30%。大小 200 时 BAE 的位移比 AE 大约 10%：AE 在大尺寸时增长变慢，样本太少，没定。
- **逐像素对照**：`tests/ae/cases*.json` 里的 fractal_\*、distort_turb\* 只作回归记录，界限改成了现在的值。

## CC Power Pin 的透视（Perspective）

AE 26.2.1 量出来的（16 位 coords 输入，四边形一个梯形、一个一般四边形，透视 0/10/25/50/75/90/100%，开 Unstretch 一组）：

- **参数**：Perspective 是 0–1 的小数，界面显示成 0–100%，默认 1（100%）。脚本、表达式和 .aep 里都是 0–1。BAE 照样存 0–1，效果控件里乘 100 显示。
- **坐标**：角点和采样都按像素中心算（中心在整数上），单位正方形的 u = x/宽、v = y/高。
- **映射**：H 是把单位正方形映到四个角点的透视变换。每个透视值下，图都是 H 再把 u、v 各自换一次参数：e → k e /（1 + (k − 1) e）。k 由中心决定：单位正方形的中心 (0.5, 0.5) 要落到（1 − t）×四个角点的平均 + t × H(0.5, 0.5)。所以 0% 不是双线性：梯形时正好是双线性，一般四边形时中心落在角点平均上，各边上仍有透视的疏密。这个模型对所有探针的每个像素都在 0.12 像素以内。
- **Unstretch**：直接把两个正向映射混合：源位置 =（1 − t）×双线性（层上的点）+ t × H（层上的点），在 0.01 像素以内。
- **取样**：每个输出像素取源上一块矩形的平均，宽和高各是横、竖两个方向一步里较大的那个，至少一个像素；四条边外面 1.5 个输出像素内线性淡出。和 AE 的插件比平均差 0.1 级以内。
- **扩展**：四个角先按完整透视外推，再按上面的规则算透视值。

## CC 效果的做法

2026-12-23 用 AE 26.2.1 自己的插件（装进 BAE 画）量出来的，只看它画出的图。坐标都按像素序号算，第一个像素是 0。

- **CC Sphere**
  - 摄像机离球 2 × 图层对角线，半径处切边，边缘一个像素宽。
  - 源的位置：横 = 经度 ×（宽 − 1）+ 1，绕一圈时最后一列不用；竖 = 纬度 ×（高 − 1）。
  - 横、竖各按 1 − (距离 / r)² 加权平均。横向 r² = 1 + 1.5 × 宽 /（2π × 半径 × cos 纬度）+ 宽 /（2 × 半径）× sin⁴θ，竖向 r² = 1 + 高 /（2 × 半径）× sin⁴θ，θ 是法线和视线的夹角。
  - 反射加在颜色上（不是混合），按“金属”染色；取一块矩形的平均，宽 1 + 1.4 × 宽 / 半径 × sin²θ，高同理。
  - 透明度衰减：alpha ×（2 − cos²θ），到 1 为止。内部阴影：光从球的另一面进来的地方有多不透明，就挡掉多少。
- **CC Radial Fast Blur**
  - 每个像素沿离中心较远的那个轴退一步，在上一行（列）的两个像素之间线性取值，按比例 k 和自己混合。
  - k =（数量 / 100）^0.1 × √2(m − 1) /（1 + √2(m − 1)），m 是在那个轴上离中心几个像素。
  - 最亮、最暗：上一个像素的红绿蓝之和更大（更小）时才混合。中心在图层外时按最近的边上的点算。
- **CC Vector Blur**
  - 每个像素沿自己的方向（直线，不拐弯）每隔一个像素取一个点，平均。Natural 和 Direction Fading 只取一侧，后者按 1 − t / 长度减弱；其余两侧各一半。
  - 方向是贴图（先柔化）的斜率 g（这个像素减前一个像素；第一行、第一列用下一个像素的），长度 = Amount × |g| / √(|g|² + (0.002 × Ridge Smoothness)²)。Perpendicular 转 90 度。
  - Direction Center 和 Direction Fading：方向 = 90° + 360° × 属性值，长度就是 Amount。
- **CC Wide Time**：前后各帧按三角形加权，前进 F 步时第 k 帧的权重是 1 − k /（F + 1），后退同理，再归一。
- **CC Force Motion Blur**：第 i 个样本在快门打开后 i / 样本数处（从 0 数），平均。不覆盖快门设置时，只有图层开了运动模糊才用合成的快门。
- **CC Mr. Mercury**
  - 每秒 100 × Birth Rate 滴。D 是图层对角线：生产点附近半径 Radius% × D / 2 的圆盘里均匀出生；速度在半径 0.2 × D × Velocity 的圆盘里均匀；重力每秒 0.296 × D；阻力系数 6.1 × Resistance。
  - 一滴的影响是 (1 − (距离 / B)²)³，B = 0.1 × D × 大小 × (0.5 到 1)，沿运动方向拉长；加起来超过 0.2 的地方是水银。
  - 法线 (4.17 × 影响的斜率 /（影响 − 0.2）, 1) 归一，折射最多移动图层宽的八分之一，取样和 CC Glass Wipe 一样。
- **CC Ball Action**
  - Grid Spacing 取整后记作 g，球心隔 2(g + 1) 个像素，第一个在第 g + 1 个。半径 = 0.02 × Ball Size% ×（g + 1）。取色：Crisp 是球心那个像素，Medium、Smooth 是球心周围边长 g + 2、2g + 3 的平均；取色的范围里有一点透明就没有这个球。
  - 屏幕上半径 R、离球心 d：明暗乘 1 − 0.5 × Shading% × (d / R)²；深度是抛物面 R(1 − (d / R)²)，不是球面；边缘 (R² − d²) /（R² − (R − √2)²），约 1.4 个像素宽。
  - 摄像机离图层 1.2071 × 图层宽。先位移、散开，再绕图层中心转：X、Y、Z 依次；第 8、9 种轴的 Z 转 15 倍。转角 = Rotation + Twist Angle ×（1 − 属性值）。
  - Displace 的单位是图层宽的 1/640。R、G、B 按 1 − 2c 前后移动（8 位时中点是 128），Brightness、Saturation 是两倍，RGB 同时移 x、y、z。Spherize 按经纬度贴到半径为半个图层高的球上，Displace 是混合的百分比。
  - Scatter 每个方向是两个随机数的差 × 2 × Scatter（也按图层宽的 1/640）。
- **CC Star Burst**
  - Grid Spacing 取整后记作 g，球心隔 2g 个像素，第一个在第 g 个；颜色和不透明度是那个像素的。半径 = g × Size%，明暗和 CC Ball Action 一样，边缘 1 个像素宽。
  - 离摄像机多远（摄像机到图层的距离是 1）：1/3 + 2 × frac(1/3 − Phase/360 − Speed × 秒/2 + 散开的一半)，所以两秒一循环，从 7/3 走到 1/3；两头各在 0.13 的距离里淡出。
  - Scatter 每个方向是两个随机数的差 × Scatter% × 2 × 图层宽。
- **CC Pixel Polly**
  - Grid Spacing 取整后记作 g。方块边长 2g，第一块的中心在图层左上角；三角形高 2g、底 2g，隔 g 一个，一正一反。Object 的第三项是分隔线，什么都不画。
  - 时间从 Start Time 算起，到那之前是原图。落下 0.5 × 图层对角线 × Gravity × |Gravity| × 秒²；飞出 0.25 × 对角线 × Force% × 秒，方向从 Force Center 向外，前后方向加一个 ±图层宽/4 的随机数。
  - Direction Randomness 把方向混到 ±图层宽/4 的随机方向；Speed Randomness 为 s 时速度在 min(1, 2 − 2s) 到 1 + 2.1s 倍之间。
  - 三个方向各转两个随机数的差 × Spinning × 秒。越斜越亮（混到白）或越暗（混到黑），最多 0.37。
- **CC Threads**
  - 横竖两组线，间距是 Height 和 Width，线宽是它的 Coverage%，边缘按盖住的多少算；从 Center 开始排，按 Direction 转。
  - 第 (i, j) 格的次序 = (i + j + 起点) 除以 2 × Overlaps 的余数，起点在 Overlaps 是单数时是 Overlaps + 1，双数时是 0；次序小于 Overlaps 时横线在上。
  - 明暗：在下面的是 1 − Shadowing%；在上面的是 1 − Shadowing% × (1 − t)³，t 是到这一段两头的距离，以一格为 1（Overlaps 是 1 时以半格）。
  - Texture：每条线上每一行像素各有一串 0 到 1 的随机数，隔 10 个像素一个，中间直线过渡成 n；乘 1 − Texture% × n²。
- **CC Hair**
  - 根数 = Density × ⌊Density × 短边 / 长边⌋，和图层大小无关。长 3 × Length 像素，两边各宽 √2 × Thickness 像素，从中间到边直线变透明。
  - 按发根从上到下依次画，下面的盖住上面的。
  - 发根的方向 =（−Map Strength × 贴图的斜率, 1）归一，再按 Add Noise 混到任意方向。往下弯：方向加上 (0, k(1 − (1 − s)³)) 再归一，s 是从根到梢；k = 0.18 × Weight × (Length/20)^2.58 × Thickness^2.2，Constant Mass 时 0.095 × Weight × (Length/20)^1.75，Length 超过 60 的部分只按正比增加。
  - 光 L =（(1 − h) × 方向, h）归一，h 是 Light Height%。亮度 t = 2 ×（环境光 + 漫反射 × 发根方向·L + 高光 ×(1 − |R·L|)^(1/粗糙度)），R 是视线绕头发反射过去的方向，光从头发根后面来时没有高光。t 超过 1 的部分混到白。
- **CC Drizzle**
  - 每秒 25 × Drip Rate 滴，至少同时有 3 滴；图层开始前就在下。圈的半径 = 1.19 × Spreading × 年龄，单位是像素，和图层大小无关。
  - 高度 = 8.28 × Ripple Height% × a(1 − a) × 5.38 x^1.5 (1 − x) × cos(2π(R − r)/31.1 × Rippling/360 + 1.75)，a 是年龄，x = r / R；各滴相加。
  - 法线 n =（斜率, 1）归一，取源上移开 Displacement × n 的地方。漫反射 n·L，高光（反射·视线）^(1/粗糙度)，按“金属”染色。
- **CC Particle Systems II**
  - 每秒 187.5 × Birth Rate 个，线是 6000 ×；老的画在上面。D 是图层对角线。发射点附近的椭圆里均匀出生，半径 0.005 × Radius × D；粒子半径 = 大小 × D / 30，大小从 Birth Size 直线变到 Death Size，再乘 1 ± Size Variation。
  - 速度的单位是每秒 0.517 × Velocity × D：Explosive 在圆盘里均匀；Direction 是方向 ± 90° × Extra，Direction Normalized 都一样快；Twirl 转 11.6 × 秒 /（1 + 1.9 × Extra × 秒）弧度，Twirly 每个转得多少不同；Jet Sideways 是四分之一 × Extra。Fire 是一个小圆盘的速度往上飘，再左右摆：Extra × (0.075 到 0.125) × D × 秒 × sin(5.74 × 秒 + 随机)，和速度、重力都无关，重力向上。Vortex 匀速往上，左右是 0.98 × Gravity^0.9 × D × 秒² / (1 + 0.33 × 秒) × cos，转法同 Twirl。落下 0.45 × Gravity × D × 秒²。
  - 线和 Motion Polygon 是一帧里走过的那一段，Motion Polygon 的宽是 0.4 × 大小 × 这一段的长度。不透明度：Fade Out Sharp 是 3(1 − a) 到 1 为止，Fade In and Out 前四分之一升、后面直线降。
  - 从第 3 帧（第 2 号）起才有粒子，那时最老的已经两帧大；前两帧是空的。
  - 粒子的样子（t 是离中心的距离 / 半径）：Shaded 的颜色 × (1 − t²)；Faded 的透明度 (1 − t²)/(1 + 4.1t²)；Bubble 是 t²；透镜把周围的画面倒过来，凸的 1.1(1 − t²) 倍，凹的 1.09 + 0.8t^2.6 倍。
- **CC Particle World**（和 CC Particle Systems II 不同的地方）
  - 第一帧（第 0 号）就有粒子：图层开始之前已经喷了一帧，最多 1/30 秒（10、24、30、60 帧每秒都量过）。
  - 谁盖住谁：不按远近排。离眼睛比焦距（合成摄像机的“缩放”，或效果镜头的 W / 2 / tan(FOV / 2)）远的、正好一样远的先画，新的盖住旧的；比它近的后画，盖在那些上面，旧的盖住新的。CC Particle Systems II 和两个 CC PS Classic 一律旧的盖住新的。
  - 每秒 125 × Birth Rate 个，线是 4000 ×。W 是图层宽，D 是对角线：位置和半径的单位是 W，速度的单位是每秒 D；椭球里均匀出生。镜头离发射点 W / 2 / tan(FOV / 2) +（Distance − 1）× W；先绕 Y 转，再绕 X，最后绕 Z。合成里有摄像机时不用这个镜头，用合成的：图层的中心当作合成的中心，图层放在哪里都一样。没有摄像机时，三维图层用 AE 的默认摄像机，二维图层用效果自己的镜头。
  - 每秒走多远（× Velocity × D）：Explosive 0.53 × u^0.22；Cone Axis 0.52，张开 90° × Extra × u；Direction Axis 1.04，和轴垂直；Vortex 沿轴 1.565，横着一圈 0.505；Jet Sideways 是横着一圈 0.523，另加 0.15 × Extra 的乱跑，和速度无关；Fractal 两种的快慢由方向决定，是一个凹凸不平的球（Uni 是往上的半个，再加 0.53）。
  - 绕轴转：Twirl 13.5 × 秒 /（1 + 3.7 × Extra × 秒）弧度，Vortex 23.6 ×；Twirly 匀速每秒 3.285 弧度，半径多 0.82 × Extra。CC Particle Systems II 的两种是 11.6 × 秒 /（1 + 1.9 × Extra × 秒）。Fire 整体往上移 0.0437 × Extra，再在 0.0725 × Extra 以内左右前后摆，每秒 11 弧度。
  - 阻力 k = 0.98 × Resistance^0.82：抛出去的速度按 e^(−k × 秒) 减慢，落下 1.3 × Gravity × D × 秒 ×（1 − e^(−k × 秒)）/ k，没有阻力时是 1.3 × Gravity × D × 秒²。Viscous 另加 1.5 的阻力，只管抛出去的速度。
  - 32 位工程里 AE 也只按 16 位画，相加不超过白。不透明度贴图是从生到死的 257 个数，默认 1 −（1 − 3a）³（两头对称）。它不是参数，在插件自己存的数据里从第 92 个字节开始，浮点数一个接一个。
  - 光照 1 + 0.375 ×（法线·光来的方向），超过 1 的部分混到白；光来的方向是 −Light。Volume Shade 按抛出去的方向变暗。雾是离眼睛的距离在 0 到 Distance × W 之间的 smoothstep。
  - 四面体的四个角是 (±1, 0, −1)、(0, ±1, 1)，不是正四面体。Motion Square 是一帧里走过的那一段，平放着，和粒子一样宽。贴图方块不转，保持贴图的比例；Scatter 越大，取的一块越小。
- **CC Bubbles**
  - Bubble Amount 个，均匀地在一个 3.08 倍宽高的箱子里，从上面出去的从下面回来。远近 z 均匀地在 0.75 到 2.13 之间，大小和快慢都除以它：半径 12.8 × Bubble Size 像素，每秒上升 197 × Bubble Speed 像素，左右摇摆 1.45 × Wobble Amplitude × cos(2π × Wobble Frequency × 秒)。都和图层大小无关。
  - 折射和 CC Particle Systems II 的透镜一样，t =（离中心的距离 / 半径）²：Lighten 加 t，Darken 乘 1 − t，Fade Inwards 的透明度乘 t²，Fade Outwards 乘 1 − t。
- **CC Burn Film**
  - 中心的洞半径 0.0108 × Burn% × 对角线，最多挡掉一半；它扩到的地方，烧斑开始变黑。
  - 透过的光 x = 洞 × 各个烧斑的 e^(−快慢 × 已经烧了多久)，看见的是 (x − 0.2) / 0.8；低于 0.075 时开始变透明，到 0 时完全透明。
- **CC Environment**
  - 像素 p 看出去的方向：q =（p − 图层中心）/ 摄像机的缩放，离正前方的角度 = atan|q| ×（1 + Lens Distortion / 100），再按摄像机转。Horizontal Pan 是一整圈的百分之几。
  - Spherical：横 =（0.5 + 经度 / 2π）× 宽，左右接起来；竖 =（0.5 + 纬度 / π）× 高。Probe：离中心的距离正比于和正前方的夹角，边上是正后方，×（宽 − 1, 高 − 1）。Vertical Cross：每面是宽的三分之一、高的四分之一，面里按（面的边长 − 1）排。四个像素之间直线过渡。
  - Filter Environment 只管 Spherical：贴图的第 j 行先缩短到 n = 宽 × cos(((j + 0.5) /（高 − 1）− 0.5) × π) 四舍五入个像素（至少 1 个），再按 n / 宽 拉回来（两个之间直线过渡）；缩短时每个新像素取两边各宽 / n 以内的，权重是 1 − 3t² + 2t³。
  - 合成里没有摄像机时：三维图层用 AE 的默认摄像机；二维图层插件只在信息面板里写一句提示，画面全透明，连贴图都不去取。
- **CC PS LE Classic、CC PS Classic**
  - 从第 3 帧（第 2 号）起才有粒子，那时最老的一帧大。
  - CC Particle Systems II 的前身，两个是同一套动画；前者从 Producer 出生，后者铺满整个图层，落得也快。每秒 Birth Rate × 7600（7500）条线，或 × 103（187.5）个别的粒子（Rain Drops 5，Star Light 80）；老的盖在上面，不透明度从 Max Opacity 直线降到 0；取图层颜色的几种不看 Max Opacity。D 是图层对角线。
  - 前 13 种动画画线（一帧里走过的那一段），后面的各有各的样子：球、圆盘、泡、星、水滴、透镜，半径随年龄正比变大，也乘 Turbulence；Star Light 的星星从一个点长起，头四分之一的寿命里长得最快（CC PS Classic 上量的）。Star Light 和 Rain Drops 乘的是 Velocity，和 Turbulence 无关，Velocity 是 0 时什么都没有。
  - Turbulence 在每种动画里意思不同：Fire 是左右摆多宽（0.027 × D），Twirl 是每秒转 3.1 弧度，Fountain 是往上冲多快（0.48 × D），Viscouse 是阻力，Fractal 是各个方向差多少，Jet 是速度。
  - 落下 0.12 × Gravity × D × 秒²，Fire、Bonfire、Bally、Smokish、Bubbly 往上。
- **CC Glue Gun**
  - 和 CC Mr. Mercury 一样的一团一团。一团的影响是 (1 − (距离 / B)²)²，B = 0.002 × 对角线 × Stroke Width，再乘 Strength；加起来超过 0.25 的地方是胶。
  - 从图层第一帧起，每一帧从上一个位置直线走到下一个：分成 ⌊距离 × Density / 100⌋ 段（至少一段），每段开头一团，位置取整；第一帧多一团。Time Span 不是 0 时只要这么多秒以内的帧。
  - 法线 (2.95 × 影响的斜率 /（影响 − 0.25）, 1) 归一，折射最多移动图层宽的八分之一 × Reflection，取样和光照同 CC Mr. Mercury。Wobbly 的每一团横竖各自来回摆，幅度到 1.77 × Wobble Width（Height），单位和 Stroke Width 一样，Speed 100 时每秒 1.25 弧度。
- **CC Block Load**
  - Scans 是 N 时共 N 遍，块的边长从 2^(N−1) 减半到 1，颜色是块左上角那个像素。每一排块花的时间一样：到 Completion 时一共画了 ⌈总排数 × Completion⌉ 排。
  - 不从空白开始时，底下先是边长 2^N 的块。Bilinear 在四个块的左上角之间直线过渡。
- **CC Color Neutralizer**
  - 每个区（暗、中、亮）给颜色加上 滑块/2 − 三个滑块之和/6（滑块 100 算 1），不改变平均值。区的比重按颜色的平均值 x 走 smoothstep：Black Point 到正中从暗到中，正中到 White Point 从中到亮；正中是 Black Point 和 White Point 的一半。x 按 768 格的表取。
  - Pinning：再乘 Φ(x / 正中 / 2p) × Φ((1 − x) /（1 − 正中）/ 2p)，Φ(t) = 1 −（1 − t）³，t 到 1 为止，p 是 Pinning%。8 位时先取整再加，舍去小数。
  - 另两种 View 从上到下：从黑到白的渐变、校正后的渐变、校正后的中灰（各占六分之一），下半是曲线。
  - 三个 Unbalance 颜色本身不影响画面：挑颜色时滑块设成（平均 − 这个通道）× 150，BAE 也这样设。
- **CC Scatterize**
  - 每个像素是空间里的一点，绕图层的水平中线转：角度从左边的 Left Twist 直线变到右边的 Right Twist；眼睛离图层一个图层宽。
  - 一点落在四个像素之间，各占一份 w，不透明度是 w ×（1 − w/4），后画的盖住先画的，所以会有纹路。Scatter 把落点在横竖方向各移最多 2 × Scatter 个像素。
- **CC Rainfall、CC Snowfall**
  - 雨雪均匀地在图层后面的一个箱子里，深 Scene Depth，眼睛离图层一个图层宽 W；离得越远越小，倍数 W /（W + 深度）。箱子的宽高刚好盖住最远处；从下面掉出去的从上面回来。
  - 每一滴画的是一帧里走过的那一段，半径 Size × 倍数，透明度 1 −（距离/半径）²；半径不到一个像素时画一个像素、按比例变淡。
  - 速度是 Speed 和 Wind，方向再各偏 ± Spread 的一半。Ground Level 是地面在箱子一半高度的百分之几；Embed Depth 以外的被图层挡住。颜色按 Influence 混入周围画面的平均。Lighten 只在比原来亮的地方起作用。
- **CC Glass Wipe**
  - 边框是硬边做两遍方框模糊，半径是柔和度和它的四分之三；图层边缘的像素一直延伸到外面。
  - 斜面的法线 n = (14.25 × 斜率, 1) 归一。取源上一块矩形的平均：从位移 n × 置换量处开始，长是位移的一半。
  - 高光：光从左上来，方向 (−1, −1, min(6, 0.5 + 0.2 × 柔和度))，反射的 128 次方 × 0.93。

## 杂色 Alpha、杂色 HLS

AE 26.2.1，Mac，8 位。随机数的生成器没有公开，不追杂点的位置；平均、标准差、分布、相邻像素的相关和随相位的变化一样。16 位、32 位工程里 AE 也只算 8 位。

n 是 −1 到 1 的杂色，A 是数量 / 100，a 是原来的不透明度。

- **杂色 Alpha 的杂色**
  - 统一随机：均匀分布。方形随机：两个独立的均匀数相乘。“随机植入”变一点就是另一张；都不跟时间变。
  - 统一动画：每个像素有自己的 c 和起点 r（都在 0–1 均匀）。位置 p = 相位 / 90° + 1 + 2r，整数点 j 上的值是 2 × frac(j × c) − 1，中间走直线。方形动画：两个 c 各算一个值，在整数点上相乘，再走直线。
  - 循环：p 对 4 × 圈数取余，整数点从 1 数起。
- **原始 Alpha**：相加 a + A × n；固定 a + a × A × n；缩放 a × A × n；边缘 a + min(a, 1 − a) × A × n。
- **溢出**：剪切停在 0 和 1；反绕在 0 和 1 处折回来；回绕取小数部分。
- **杂色 HLS**：色相、亮度、饱和度各一份独立的杂色。色相加 A × n 圈，亮度和饱和度加 A × n，停在 0 和 1；灰色的色相算红。
  - 统一：每 90° 一个独立的均匀随机数，中间走直线，每个像素的起点不同，标准差 0.47。方形：每个点上是两个均匀数相乘，标准差 0.27。
  - 杂色 HLS 自动：时间（秒）× 速度代替相位 / 90°。
  - 颗粒：把“统一”的那张横竖各平滑一次，再乘 1 + 0.2 × 大小。大小 3 以上时平滑的形状是二次 B 样条，宽 0.737 × 大小 + 1.08 像素；3 以下照实测的相邻像素权重：大小 1 是 0.506，大小 2 是 0.741、0.279。画面边缘只取画面里面的像素再归一，所以边上强一些；前面有模糊时，画面边缘是撑大以后的边缘，撑出来的一圈颗粒一样强。半分辨率时大小跟着减半。
- **旧版**（`ADBE Noise Alpha`、`ADBE Noise HLS`、`ADBE Noise HLS Auto`）：数量是 0–1，乘 100 就是新版。

## 旧版的亮度和对比度、颜色平衡、曝光度、快速模糊

AE 26.2.1，Mac。v 是 0–1 的颜色（直通），结果停在 0 和 1；前两个在 32 位工程里也只算 16 位，超过 1 的先截掉。

- **亮度和对比度**（`ADBE Brightness & Contrast`）：先对比度 k = 对比度 / 100，绕 0.5 转：k 大于 0 时斜率 1 / (1 − k)，小于 0 时 1 + k；再加亮度 / 100，中间不截。新版勾了“使用旧版”时亮度除以 255，不是 100。
- **颜色平衡**（`ADBE Color Balance`）：每个通道加上平衡 / 100。
- **曝光度**（`ADBE Exposure`）：和新版一样，v 的 2.4 次方 × 2 的曝光度次方 + 偏移，但灰度系数直接当指数（新版用它的倒数）。
- **快速模糊（旧版）**（`ADBE Fast Blur`）：连着做三遍方框模糊，方框宽 1 + 0.7375 × 模糊度。模糊度 2.75 以上，一条硬边两边和 AE 最多差 0.1 级；2 以下 AE 只做两遍，1 以下一遍，按实测的宽度，最多差 2.4 级。
