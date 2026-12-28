# 08 · 媒体编解码与格式

| 项 | 内容 |
|---|---|
| 分支 | `io/media` |
| Orca 工作区 | `bae-08-media` |
| 阶段 | P1 |
| 依赖 | 01（bae-gpu） |
| 负责目录 | `crates/bae-media/` |

## 目标

用系统自带的硬件编解码读写视频，直接解码到 GPU 纹理；常用图像格式用纯 Rust 库。不内置 FFmpeg。

## 要做

- **图像**：PNG、JPEG、WebP、TIFF、EXR、PSD（保留图层）、HEIC（macOS 用系统框架）；序列帧识别（`name_0001.png`）。
- **视频解码**：
  - macOS：VideoToolbox / AVFoundation（H.264、HEVC、ProRes），经 IOSurface 零拷贝变成 Metal 纹理。
  - Windows：Media Foundation（H.264、HEVC），经 D3D 共享纹理零拷贝；ProRes 交给可选插件。
  - 帧精确的随机访问（seek）、解码缓存、预读。
- **代理**：生成低分辨率代理，预览时自动切换。
- **音频**：symphonia 解码，cpal 播放，与视频同步；为时间轴生成波形数据。
- **编码导出**：H.264、HEVC（硬件编码）；ProRes 422/4444（macOS 原生）；PNG、EXR 序列；带透明通道的输出；渲染队列的数据结构（任务、进度、取消）。
- **裁片能力（给 21 打包用）**：按源时间区间导出片段；优先无损直拷（按关键帧/GOP 边界切，对不齐时扩展到最近关键帧），必要时重新编码；查询关键帧位置。
- **可选 FFmpeg 插件**：动态加载 LGPL 构建的 FFmpeg，按需下载，不进主安装包；用于长尾格式。
- **元数据**：色彩空间（交给 06 解释）、时码、帧率、像素长宽比、alpha 类型（直通/预乘）。

## 对外接口

- `MediaSource`：打开、读取信息、`decode_frame(t) -> GPU 纹理`。
- `Encoder`：接收 GPU 帧（异步回读）并写文件。
- 实现 04 的图层源 trait（素材图层）。

## 验收

- 4K ProRes 422 在 macOS 上实时播放；4K H.264 在两个平台上实时播放。
- 随意拖动播放头时取帧准确（与帧号对得上）。
- 加入本工作流后 release 体积增加 ≤ 3 MB。

## 不做

- 剪辑界面（14）、色彩变换实现（06）。

## 进度

- Windows 的 H.264 4:2:2 10 位可通过可选共享解码组件导入。启用硬解时先尝试 NVDEC，设备不支持时从相同帧软件解码。原生可解的文件仍由系统处理。
- [x] 2026-12-22：预合成图层的声音是它那个合成的混音（`mix/nested.rs`），多层嵌套、起点、音量、音频开关和音频效果都算；合成套自己时那一层没有声音。时间重映射的图层声音跟着变速变调，停住的地方没有声音（`mix/remap.rs`）；时间伸缩原来就有。时间重映射上的表达式只作用在画面上。预览和导出用同一个混音。
- [x] 视频方向：MOV / MP4 的旋转与镜像同时应用于素材尺寸、像素长宽比、CPU 解码和 GPU 预览，Windows 也读取系统方向标记。
- [x] Windows 识别解码途中切换的 Y210 帧，保留 10 位 4:2:2 色度。读取电影音轨时跳过视频参数块。

- 2026-12-20，Windows 导入 H.264 High 4:2:2 10 位素材时，读取序列参数集中的色度采样和位深，提示先转成 ProRes 或 H.264 4:2:0。已有工程里的素材在媒体库打开时记为无法读取。实测 Media Foundation 能协商 NV12，却在读取首帧时失败，打开时只看输出格式会漏掉这种素材。
- [x] 素材解码失败不再“悄悄输出彩条”（2026-12-20）：某一帧的素材读不出来（文件缺失、系统没有的编码、解码器在某一帧失败，例如 Windows Media Foundation 的 `CopyDecodedFrame failed (0x80004005)`）时，预览照旧画彩条，但会记下文件、图层和解码器给的原因；导出按文件和原因汇总成带帧号的警告（`ExportReport::failed_footage`），`bae render` 的 JSON 报告列出 `failed_footage`（`file`、`layers`、`message`、`frames`），退出码是 2（和插件失败一样）；渲染队列遇到文件在、但读不出来的素材会停下，写明第几帧、哪个文件（2026-12-23）；文件本来就缺失、序列中间缺一张的，显示“完成（有警告）”，原因写在项下面，也写进渲染日志。读取被取消（预读放弃、解码器被别处打断）不算读不出来，会重新读。

- 2026-12-20，10 位 HEVC 的画面和 AE 2026 逐像素对过（#1138）。

  **测法。**
  - 两段画面：macOS 的 Sonoma 桌面图截成 1920×1080 当自然画面；一张测试图，有饱和色块、灰阶和 1、2 像素宽的线。
  - 每段编成三种：10 位 HEVC BT.709、10 位 HEVC BT.2020 PQ、8 位 H.264 BT.709。
  - AE 里 16 bpc、不做色彩管理，第 1 帧经渲染队列输出成 16 位 PNG；BAE 用 `decode_cpu` 取同一帧。

  可以重复：`crates/bae-media/tests/ae/hevc10_clips.sh` 生成素材，`hevc10_render.jsx` 在 AE 里渲染，`tests/ae_hevc10.rs`（`--ignored`）比较。AE 的画面只留在本机。

  **发现：AE 的竖直色度位置和 BAE 不同。** 用原始的 4:2:0 平面拟合 AE 的输出：
  - 水平方向两边一样：色度列 i 在亮度列 2i，双线性。
  - 竖直方向，AE 的色度行 j 在亮度行 2j + 1/4。BAE 原来按 MPEG-2 放在 2j + 1/2。
  - 两种 HEVC、两个矩阵拟合出来都正好是 −1/8 行（均方根 0.001，偏 1/32 行就升到 0.006）。

  现在 GPU 着色器、CPU 路径（`to_rgba_half`）和 Windows 的回读（`chroma_rows`）都改成 AE 的位置。权重是 1/8 的倍数，CPU 和 GPU 仍逐字节相同。

  **改前改后和 AE 的差**（单通道，0–1）：

  | 素材 | 平坦区平均 | 平坦区最大 | 边缘平均 | 边缘最大 | 边缘超过 2/255 |
  |---|---:|---:|---:|---:|---:|
  | 测试图 HEVC BT.709，改前 | 0.0007 | 0.0021 | 0.0046 | 0.108 | 21.5% |
  | 测试图 HEVC BT.709，改后 | 0.0007 | 0.0020 | 0.0008 | 0.0020 | 0 |
  | 测试图 HEVC PQ，改后 | 0.0007 | 0.0020 | 0.0008 | 0.0020 | 0 |
  | 自然画面 HEVC BT.709，改后 | 0.0009 | 0.0020 | 0.0009 | 0.0020 | 0 |
  | 自然画面 HEVC PQ，改后 | 0.0009 | 0.0020 | 0.0009 | 0.0020 | 0 |

  剩下的是一个整体的小偏差：BAE 的 R、B 比 AE 高约 0.001，G 一样。灰阶上 BAE 是中性灰（中性色度按标准公式算），AE 的灰 R、B 略低，像是 AE 的色度零点有一点偏。这不到 8 位色阶的一半，没有去追。

  **8 位 H.264 和 HEVC 也改走 BAE 的转换。** macOS 上原来由 VideoToolbox 转成 8 位 BGRA。和 AE 比：
  - 平坦区平均暗约 0.003（截断）；
  - 边缘 24% 的像素差超过 2/255，最多 0.11，竖直色度位置也和 AE 不同。

  现在请解码器给它自己的 4:2:0（`420v` / `420f`），GPU 上用同一个着色器转；CPU 取帧仍是 8 位 BGRA，但由 `yuv::to_rgb` 按同样的系数和色度位置算。改后和 AE 比：

  | 素材 | 路径 | 平坦区平均 / 最大 | 边缘平均 / 最大 | 超过 2/255 |
  |---|---|---|---|---:|
  | 测试图 H.264 | GPU（渲染、导出） | 0.00012 / 0.0005 | 0.00011 / 0.0005 | 0 |
  | 测试图 H.264 | CPU（8 位 BGRA） | 0.0008 / 0.0020 | 0.0009 / 0.0020 | 0 |
  | 自然画面 H.264 | GPU | 0.00016 / 0.0005 | 0.00016 / 0.0005 | 0 |
  | 自然画面 H.264 | CPU | 0.0010 / 0.0020 | 0.0010 / 0.0020 | 0 |

  8 位上 AE 没有 10 位那样的 R、B 偏差，说明 10 位那一点偏差是 AE 读 10 位时自己的。

  速度（4K，非 LTO 的 release，交替各 3 次，负载 27–33）：

  | 4K | 指标 | 改前（VideoToolbox BGRA） | 改后（BAE 转） |
  |---|---|---:|---:|
  | H.264 | 顺序播放 | 227–312 fps | 400–526 fps |
  | H.264 | 从播放中跳帧 | 19–23 ms | 16.5–22 ms |
  | H.264 | 拖动 | 24–30 ms/帧 | 20–21 ms/帧 |
  | HEVC | 顺序播放 | 244–318 fps | 467–524 fps |
  | HEVC | 从播放中跳帧 | 17.4–18.8 ms | 14–14.6 ms |
  | HEVC | 拖动 | 17–19 ms/帧 | 13–14 ms/帧 |

  CPU 取帧在 4K 上从约 3–10 ms 变成 37–51 ms（负载 22–30）。它只用于缩略图、对话框预览这类单帧，以及 macOS 上的精确裁片重编码。

  Windows 的 8 位和 10 位本来就走 BAE 的着色器和 `to_rgb`，跟着改到了同样的色度位置（没有在 Windows 上和 AE 对过）。

- 2026-12-19，macOS 上 10 位 HEVC 的颜色转换改由 BAE 自己做（#1082 记下的“两种结果”）。以前让 VideoToolbox 直接输出半浮点 RGBA，机器很忙时同一帧会得到两种结果（每个 RGB 值差 0.0034–0.0044）。现在解码器输出它自己的 10 位 4:2:0（`x420` / `xf20`），GPU 上用 `MediaGpu::convert_yuv` 的着色器转换，CPU 路径（`decode_cpu`）由 `yuv::to_rgba_half` 做同样的运算（同样的融合乘加顺序，同样向零舍入到半浮点），两条路径逐字节相同。按文件标记的矩阵（BT.709、BT.601、BT.2020 非恒定亮度）和范围（视频范围、全范围）转换，PQ、HLG 等传递函数原样记在帧的颜色信息里。恒定亮度 BT.2020 和带透明的 HEVC 仍由 VideoToolbox 转换。8 位 H.264、HEVC 和 ProRes 从未出现两种结果，不变。对比测试去掉了给 10 位 HEVC 的 0.005 容差，改为逐字节相同；新增三段带颜色标记的无损小样片（`tests/fixtures/generate_hevc10.py`）。和 VideoToolbox 以前常给的那种结果比：平坦区域平均差 0.0003–0.0027（未标记的样片 VideoToolbox 整体偏暗约 0.25%，BAE 是 H.273 公式的值），色块边缘因色度上采样滤波不同差得多（最多 0.35–0.70）；VideoToolbox 不截断到 0–1，BAE 截断（和 Windows 路径一致）。CPU 路径 4K 每帧约 30 ms（以前约 6–10 ms；只用于缩略图、对话框等单帧），GPU 路径速度相当。对比测试里做参照的 reader 改在单独的线程上跑，30 秒没有返回就放弃这次比较并记一条日志（reader 在高负载下卡在 `copyNextSampleBuffer`，见 #1099），测试不再因此挂住。

- 2026-12-19，macOS 上 H.264、HEVC、ProRes 的播放也不再经过 `AVAssetReader`（#1099 的第二个问题：机器很忙时 reader 的 `copyNextSampleBuffer` 会永远不返回）。播放和跳帧共用每个源的那一个 `VTDecompressionSession`：从同步样本起按解码顺序送样本，解出的画面按显示时间排好（B 帧重排），始终提前解几帧。其他编码仍用 reader。顺序解码不比 reader 慢（4K，debug，3 次中位数：H.264 306 / 296 fps，ProRes 422 304 / 281，4444 318 / 292）。两条路径逐帧一致。

- 2026-12-19，macOS 上不再返回和请求不同的帧（#1099 的第一个问题）。机器很忙时，新建的 `AVAssetReader` 偶尔先交出下一帧，以前会把它当作要的帧返回。现在 reader 交出的每帧都带上显示到何时，漏掉的帧（来了更晚的帧、而读到的帧都没覆盖请求的时间，或者新 reader 什么都没交出）改为直接解码；不能直接解码的编码就从前一帧、前一个关键帧、这一帧本身依次重新起 reader 往后读，都拿不到才报错。开放 GOP 的前导帧因此在 reader 路径上也能取到。

- 2026-12-19，找回 macOS 拖动播放头的速度（#1079）。跳帧不再经过 `AVAssetReader`：用 `AVSampleCursor` 取样本的时间、同步标记和它在文件里的位置，直接读出压缩样本，交给每个源一个、与源同寿命的 `VTDecompressionSession` 解码（`apple/direct.rs`）。ProRes 跳一次只解一个样本。H.264 / HEVC 从前一个同步样本解到目标，跳过没有其他帧依赖的帧和开放 GOP 的前导帧；往后跳仍落在同一段里时，接着上次解。播放仍用开放范围的 reader。以下情况仍然每次新建 reader：多段编辑、变速编辑、多个样本描述、分片影片、样本存在别的文件里、H.264 / HEVC / ProRes 以外的编码，以及编辑范围之外的帧。4K 实测（debug，3 次中位数，修崩溃之前 / #1074 / 现在）：拖动 ProRes 422 6.4 / 37.6 / 7.4 ms/帧，4444 6.9 / 38.3 / 8.1，H.264（GOP 30）22.1 / 44.9 / 22.8；从播放中跳出 38–39 / 38–41 / 7–21 ms；顺序解码不比之前慢。两条路径在同一批文件上逐帧逐字节一致。顺带解决了一个旧问题：新建 reader 跳不到开放 GOP 的前导帧（HEVC 样片第 9、17–19 帧拿不到帧），直接路径能取到。

- 2026-12-19，修 macOS 解码崩溃（#249）。一是源关闭时它的 `CVMetalTextureCache` 被释放，另一个线程释放这个缓存做出的纹理时 CoreVideo 崩溃；现在每帧的保活对象同时持有缓存。二是 `resetForReadingTimeRanges` 会让 AVFoundation 自己的堆损坏（单线程连续跳帧几秒内即可复现，与 BAE 无关的 Swift 小程序同样崩溃），跳帧改为每次新建 reader，`apple/mod.rs` 的 `REPOSITION_ON_SEEK` 保留旧路径、默认关闭。代价：4K 拖动 ProRes 约 6 → 37–39 ms/帧，H.264 约 26 → 48 ms/帧（debug、机器有负载）；顺序解码和从播放中跳出不变。

- 2026-12-16，Windows 渲染队列和命令行支持 H.264、HEVC 的 QuickTime 输出。Media Foundation 编码，跨平台 MOV 封装器沿用 Animation 的轨道结构，支持 PCM、AAC 和无声视频。AE 26 与 Windows MediaPlayer 均能读回两种编码的四组文件。30 帧 MOV 和同编码 MP4 逐像素相同，默认 PCM 与 WAV 逐样本相同。Animation 的轨道头与样本描述均为 320×180，AE 读到透明通道，系统播放器对独立来源的 Animation 同样报 0×0。Windows ProRes 编码待解码器表与接口确定后启动。

- 2026-12-15，Windows 上 HEVC Main 和 Main 10 都覆盖开放 GOP 第 18、19 帧及片尾测试。跳转按显示顺序选择关键帧，软件解码提前读取参考画面。H.264、HEVC 8 位和 10 位的两组样片在软硬解下倒序取帧共 468 次，帧号全部正确。命令行可导出带 PCM 的 QuickTime Animation，30 帧 RGBA 与同工程 PNG 序列完全相同。

- Windows 普通导入、素材库和解码器预热遇到系统不支持 D3D11 视频设备时使用现有的 Media Foundation 软件解码路径。支持 D3D11 的机器仍使用硬件解码和共享帧。

- Windows 用 DXVA 解码时保留跳转经过的原始 NV12 / P010 画面。素材库先从空闲解码器取已有帧，命中时保持各播放头的解码位置。显存预算由所有文件共享。若暂存纹理或取回缓存失败，只为该解码器记录一次警告并释放缓存，正常解码继续。跳转沿用已合入的 HEVC 开放 GOP 定位逻辑。

- Windows 精确裁片在重编码 8 位、视频范围的 NV12 时直接传递可见的亮度和色度平面，避免两次 RGB 转换累积色偏。10 位和全范围素材继续按原有路径转换。

- 已在共享图像格式表注册 DPX 单帧和序列。支持大小端、单元素未压缩 RGB/RGBA、8/16 位及紧密打包或按 A/B 方式填充的 10/12 位数据。10/12 位保留到 16 位整数通道。
- DPX 的 8/16 位样本接受无填充、填充 A 和填充 B 三种头标记。RGBA 的 Alpha 关联方式未标注，交由导入设置决定。Windows 的 HEVC 软件解码仅在识别到视频编码时向前多读一组。

- 2026-11-25，Mac 渲染队列支持 QuickTime 的 ProRes 422、422 HQ、4444、H.264 和 HEVC，音轨可选 AAC 或 24 位 PCM。启动时在后台逐一准备五种系统编码器。已在 Apple Silicon 写出影片并重新解码音轨。

### 2026-11-26 · 0.1.0 音频

- 素材导入与时间轴波形见 #340。播放、擦洗、导出共用的 sinc 重采样和音量关键帧渐变见 #353。两项均已通过 Windows fast。
- 六项音频处理见 #371，低音和高音复用均衡器。音频波形和频谱见 #382。查看器在后台准备当前合成的音源与 FFT，两个效果共用一条预热绘制管线。
- 音频面板、WAV 导出、音频转关键帧、电影 AAC 导出分别见 #359、#362、#364、#368。设备预热见 #530，待 #405 的统一任务接口进入 dev 后合并。

- [x] 公共接口（`crates/bae-media`）：`MediaFormat` / `MediaSource`（按帧号随机访问，`decode_gpu` / `decode_cpu`）、`MediaInfo`（色彩标签按 H.273/CICP、时码、帧率、帧数、像素长宽比、alpha 直通/预乘/忽略）、`FrameRequest`、`GpuFrame`（RGBA16F 工作格式，默认预乘）/ `CpuFrame`、`MediaFormats`（先按文件头识别、再按扩展名）、`FrameCache`（按显存字节的 LRU）、`MediaModule`（内置格式注册到 `Registry<dyn MediaFormat>`，插件注册到同一处）。时间用 `bae-model` 的 `Time`（flicks）和 `FrameRate`。
- [x] 序列帧：`name_0001.png` / `shot.1001.exr` 识别（数字取文件名最后一段，补零位宽固定），缺帧报告，目录扫描分组；`ImageSequenceSource`（序列默认 30 fps，可设）。
- [x] 图像格式：PNG（8/16 位、调色板、tRNS、cICP/sRGB/gAMA/cHRM/iCCP、像素比）、JPEG（zune-jpeg，ICC、JFIF 像素比）、WebP（image-webp）、OpenEXR（half/float，数据窗口放进显示窗口，色度、时码、像素比）。GPU 上传后用 compute pass 转成 RGBA16F 并处理 alpha（预乘/反预乘/强制不透明）。
- [x] macOS 视频解码：AVFoundation + VideoToolbox（H.264、HEVC、ProRes），IOSurface 支撑的 CVPixelBuffer → CVMetalTexture → wgpu 纹理（wgpu-hal，零拷贝），再转工作格式；8 位源用 BGRA，10 位以上和带 alpha 的 ProRes 4444 用 64RGBAHalf；帧精确 seek（向前小步顺读，其余重建 reader 并从目标帧内 1/8 帧处开始）；29.97 等非整数帧率逐帧验证。
- [x] Windows 视频解码：Media Foundation Source Reader 通过 DXGI 设备管理器在 D3D11 上解码 H.264、HEVC Main / Main 10。跳转复用同一 reader，由容器定位关键帧，再按显示时间戳取目标帧。按显示区域裁掉编码填充，视频帧数取视频轨长度。缺少 HEVC 解码器时，导入提示检查系统的 HEVC 视频扩展。
- [x] TIFF（静帧和序列）：8 / 16 位整数、32 位浮点，灰度 / RGB，有无 alpha；无压缩、LZW、Deflate、PackBits、JPEG。直接用 `tiff` crate 解码。alpha 方式读 `ExtraSamples`：1 = 预乘，2 或没有这个标签 = 直通，**明确写 0（未指定）= 预乘**——与 AE 2026 实际输出对比发现，AE 的 "TIFF Sequence with Alpha" 写的是预乘像素、标签却是 0，而 `image` 和 `tiff` 都会把这种「未指定」的第 4 个样本丢掉，原来读出来是不透明的；现在遇到这种文件时，先在内存里把这一个标签值改成 1 再解码。用 AE 渲染的文件核对过：alpha 128，颜色是预乘值。
- [ ] PSD（保留图层）、HEIC
- [x] 跳帧速度：拖动播放头（连续随机跳帧）不再每次重建 `AVAssetReader`：输出开了 `supportsRandomAccess`，跳帧读单帧时间范围，读完确认范围已读空后用 `resetForReadingTimeRanges` 换位置；往后顺读时切换成开放范围。4K 实测（机器负载较高时 A/B 交替各跑两轮）：拖动 ProRes 422 / 4444 约 8–9 ms/帧（原来 40–54 ms），H.264（GOP 30）约 27 ms/帧（原来约 46 ms，余下主要是从关键帧解码）；顺序解码速度不变。从播放状态跳出的第一次仍要重建（约 40–65 ms）。**2026-12-19 起关闭**：反复 `resetForReadingTimeRanges` 会破坏 AVFoundation 的堆（#249），每次跳帧改为新建 reader，见上面的进度和 `REPOSITION_ON_SEEK`。**2026-12-19 起**跳帧走直接解码（#1079），速度回到修崩溃之前的水平，见上面的进度。
- [x] 打开 `.baez` 里的素材：`MediaLocation`（磁盘文件，或容器里按「存储」方式放入的字节区间）+ `MediaLibrary::resolve`：嵌入条目按容器版本提取一次（保留条目目录结构，序列帧会落在同一目录；原子写入；不可信的条目名不能写到缓存目录外面），返回所有解码器（包括 AVFoundation）都能打开的路径。bae-media 不依赖 bae-package（21 依赖 08），由 bae-package 把 `AssetLocation::Packaged` 映射成 `MediaLocation::Embedded`。以后可以用 AVAssetResourceLoader 按字节区间直接读，省掉提取。
- [ ] 进一步：播放中跳帧也不重建（有界的播放窗口），以及长 GOP 素材的拖动缓存 / 预读
- [ ] 预读（后台线程提前解码）、YUV 直出（420v/x420 双平面 + 着色器转换，进一步降低 4K 解码开销）、QuickTime 时码轨、关键帧表（`sync_frames`）
- [x] 编码导出接口（`export`）：`EncodeSettings`（对应 AE 输出模块：编码、尺寸、帧率、RGB / RGB+Alpha 及直通/预乘、位深、色彩标签、起始编号与时码）、`Encoder` / `EncoderFormat`（注册到 `Registry<dyn EncoderFormat>`）、`MediaEncoders`、`convert_frame`（CPU 像素格式与 alpha 转换）、`FrameReadback`（GPU 帧异步回读，默认 2 帧在途）、`render`（逐帧生产 → 回读 → 编码，进度回调、取消时删除半成品）、`RenderQueue`（运行时队列：排队、取消、重排、重新排队、结果）。工程里保存哪些渲染任务属于文档模型，这里只负责执行。
- [x] PNG 序列（8/16 位，RGB 或 RGBA，sRGB/gAMA/pHYs）、OpenEXR 序列（half/float，None/RLE/ZIPS/ZIP/PIZ，色度、像素比、逐帧时码）编码；文件名支持 `name_[####].png`、`name_####.png`、`name_0000.png`。
- [x] macOS 编码（`apple::AvWriterFormat`）：AVAssetWriter 驱动 VideoToolbox，H.264 / HEVC 优先硬件编码，ProRes Proxy / LT / 422 / HQ / 4444 / 4444 XQ；8 位用 32BGRA，ProRes 和 10 位 HEVC 用 64RGBAHalf；ProRes 4444 直通 alpha，HEVC alpha 可选直通 / 预乘；按 H.273 写色彩标签（原色、传递函数、矩阵），像素比、码率、质量、关键帧间隔。解码端识别 HEVC alpha 及其直通 / 预乘。
- [x] 导出提速：`Encoder::input_format` 声明编码器要的像素格式和 alpha，渲染循环在回读前用 compute pass 转好（`MediaGpu::convert_for_export`；BGRA 用 RGBA8 纹理加通道交换，16 位用 rgba16uint），只回读最终字节，编码器直接借用不再逐像素转换；PNG / EXR 序列由最多 4 个线程并行压缩写盘（有界队列控制 4K 内存）。4K 实测（机器负载高，A/B 交替两轮）：H.264 25 → 47 fps，ProRes 422 HQ 23 → 62–69 fps，ProRes 4444 + alpha 21 → 50–66 fps，EXR half 7.3 → 12.6 fps。
- [x] 导出提速第二轮（04 的导出流水线 PR 顺带改，2026-11-21）：TIFF 序列编码（`VideoCodec::Tiff`，不压缩 / LZW / Deflate，8 / 16 位，ExtraSamples 标直通或预乘）；PNG 压缩档 `EncodeSettings::png_compression`（none / fastest / fast / balanced / high / zlib 1–9，默认 fast）；序列写出线程默认每个逻辑核一个（原来最多 4 个），`EncodeSettings::threads` 可改，按 512 MiB 帧内存（`SEQUENCE_QUEUE_BYTES`）截断；`Encoder::push_frame_owned`（默认实现转调 `push_frame`，序列编码器不再拷贝整帧，像素转换挪到写出线程）；每个文件先在内存里压缩再一次写盘，`EncodeOutput::stats`（编码 / 写盘时间、字节、线程数）；`export::write_image_file`（单张图写到指定路径）、`export::sequence_input_format`；写盘失败报 `MediaError::Write`（“cannot write …”）。
- [x] Windows 影片导出：渲染队列和 `bae render` 共用 Media Foundation Sink Writer，输出 8 位 RGB 的 H.264 / HEVC MP4。HEVC 需要系统提供硬件编码器。队列按本机编码器启用格式，ProRes 项提示需要 macOS。
- [ ] 编码导出后续：渲染直接写进 IOSurface 支撑的 pixel buffer（省掉回读和拷贝）、时码轨、音频混入。
- [x] 音频接口（`audio`）：`AudioSource`（按采样帧随机读取）、采样与 `Time` 精确换算、`MemoryAudio`、`Waveform`（min/max 峰值、降采样出缩放级别、按时间取可见区间）。
- [x] 音频文件解码（`FileAudio`，symphonia）：WAV、AIFF、MP4 / QuickTime / M4A（AAC）、MP3、FLAC，按采样帧随机读取（顺读继续解码，跳转时精确 seek）；`audio::probe` 只读文件头列出音频流，影片的 `MediaInfo.audio` 由它填写。symphonia 的 MP4 读取不处理编码器延迟，AAC 会比画面晚约 44 ms（48 kHz 下 2112 个采样）；新增的小型 box 读取器从音频轨的编辑列表或 iTunes 无缝信息（`iTunSMPB`）里取延迟和有效长度并裁掉。测试用代码生成 WAV，macOS 上测试时用系统的 `afconvert` 生成 AAC / FLAC / AIFF；AAC 在 0.5 s 处放一个脉冲，解码后位置仍在 0.5 s。
- [ ] cpal 播放、音画同步时钟；导出时混入音频
- [x] `MediaLibrary`（给 04 / 14 / 缩略图 / Agent）：线程安全、全部 `&self`；每个文件（按打开选项区分）只打开一次，超出上限时关掉最久没用的；素材时间 → 帧号（超出两端时停在首帧 / 末帧，与 AE 时间重映射一致）；解码结果进共享 `FrameCache`；`content_hash` 给渲染缓存用（文件版本、打开选项、交付方式、帧号）；`invalidate(path)` 也能命中以该文件为一帧的序列，并换新的内容哈希。`MediaModule` 在 `finish` 里提供共享的 `Arc<MediaLibrary>` 资源。04 的素材 `LayerSource` 只需要薄薄包一层（`frame_at` → `GpuImage::from_texture`，零拷贝），示例写在 `library.rs` 的文档里。
- [ ] 代理（`FrameRequest::downscale` 与格式注册表已预留）
- [x] 裁片接口（`trim`，给 21）：`TrimRequest` 按源时间区间（`TimeRange`）+ 余量 + 模式；`plan_trim` 换算成整帧，直拷时扩展到 GOP 边界（起点取之前最近的关键帧，终点延到下一关键帧之前）；`gop_start` / `next_gop_start`；`Trimmer`（注册到 `Registry<dyn Trimmer>`）；`SequenceTrimmer`（序列只复制用到的帧，保留文件名）。
- [x] 影片关键帧表：`AvSource::sync_frames` 用 AVSampleCursor 读样本表（不读媒体数据），经编辑列表换算成帧号。
- [x] 影片裁片（`apple::AvTrimmer`）：直拷整 GOP 的压缩样本（视频和音频轨，AVAssetReader / AVAssetWriter 不带编码设置），或精确帧重编码成 ProRes（默认 422 HQ，有 alpha 时 4444，可在请求里指定编码）。
- [x] `MediaInfo::asset_attributes()`：按 `bae_model::schema` 的 Asset 属性名输出（kind、width、height、frame_rate、duration、pixel_aspect、alpha_mode、has_video、has_audio、sequence:*），测试里逐项对照 schema 的类型和枚举值。

### 与 AE 2026 渲染结果的对比（`tests/ae_reference.rs`，脚本 `tests/ae/render_refs.jsx`）

测试合成：左半边不透明纯色 (0.75, 0.25, 0.5)，右半边 50% 不透明度纯色 (0.2, 0.6, 0.9)；AE 模板 "H.264 - Match Render Settings - 15 Mbps"、"High Quality"（ProRes 422）、"High Quality with Alpha"（ProRes 4444）。

| | AE | bae-media |
|---|---|---|
| 1920×1080 标签（原色 / 传递 / 矩阵 / 范围） | 709 / 709 / 709 / 有限范围 | 相同 |
| 320×180 标签 | SMPTE-C（601）/ 709 / 601 / 有限范围 | 已改成相同（高度 < 720 用 601） |
| 纯色解码值（理论值 191.25, 63.75, 127.5） | H.264 190/64/127，ProRes 190.5/64.1/127.2 | 我们编码再解码：H.264 192/64/129，ProRes 191/64/128 |
| ProRes 4444 alpha | 默认预乘（"Premultiplied (Matted)"），文件里不标记 | 按设置写直通或预乘；读取时文件不标记，默认按直通，`CpuFrame::guess_alpha()` 能判断出预乘（AE「猜测」的做法） |

- 读 AE 的文件颜色正确（与理论值差 ≤ 1.3 个 8 位码值）；我们编码的标签与 AE 一致。
- `MediaInfo` 现在报告文件里真实的 YCbCr 矩阵和范围；交付的帧仍是全范围 RGB。

### 说明与待定

#### Windows 影片进 GPU

RTX 5090 D v2（驱动 616.92）上，两种解码器经过视频处理器输出的 D3D11 纹理均为 `MiscFlags = 0`。wgpu 的 D3D12 后端可以包装 `ID3D12Resource`，但这些系统分配的纹理不能导出 D3D12 所需的 NT 共享句柄。首版把有效画面读回，再上传一次并转成合成用的 RGBA16F。直接共享需要可控制的纹理分配，以及两个 GPU 队列间的同步。[微软的共享句柄要求](https://learn.microsoft.com/en-us/windows/win32/api/dxgi/nf-dxgi-idxgiresource-getsharedhandle)

Windows 11、D3D12、release 实测，单位为毫秒/帧。素材为 29.97 fps、GOP 12、带 B 帧的 48 帧测试图。预热后测 47 帧，每次等待 GPU 完成。单独上传复用一张已解码的 CPU 帧，顺播和跳帧都从源文件取帧，含上传和工作格式转换。跳帧按步长 17 在素材内循环。

| 素材 | 单独上传及转换 | 顺播 | 跳帧 |
|---|---:|---:|---:|
| H.264 1920×1080 | 1.30 | 8.75 | 11.95 |
| H.264 3840×2160 | 3.75 | 16.26 | 28.58 |
| HEVC Main 1920×1080 | 1.01 | 8.83 | 11.73 |
| HEVC Main 3840×2160 | 3.85 | 16.53 | 28.12 |

`crates/bae-media/tests/fixtures/generate_mf.py` 用外部 FFmpeg 生成素材。H.264 样片的视频比音频晚半秒开始，也先于音频结束，用于核对视频帧数和跨 GOP 跳转。仓库附有小尺寸样片，可以直接运行 `cargo test -p bae-media`。缺少 Media Foundation 或 D3D11 视频设备的 runner 会跳过相应端到端测试，缺少 HEVC 解码器或编码器时只跳过对应场景。加 `-- --nocapture` 可查看具体原因。复测上表时，用脚本的 `--size` 和 `--out` 生成大图，令 `BAE_MF_BENCH` 指向其中一个 MP4，运行 `cargo test --release -p bae-media --lib benchmark_upload -- --ignored --nocapture`。

#### Windows 4K 首访和重访（2026-12-16，#990）

Media Foundation 只有一个空闲播放头、已解到上次请求的帧且没有预取时，向前远跳复用该读取器。不同播放头和并发请求仍按原策略分配。只暂存目标前最后 64 帧和经过预读才到达的目标帧，NV12/P010 纹理按每组最多 8 个切片分配，达到上限后复用最久未用的切片。共享给 D3D12 的三个纹理槽按需创建。

Windows 5090，DXVA，release，3840×2160、30 fps、210 帧、GOP 60。每轮每种编码新建媒体库，交付帧缓存 1 GiB，先读第 0 帧，再按 `floor(((17*j+29)%30)*209/29)` 跳转 30 次（j 从 0 到 29），在同一媒体库按原序重访。计时从 `MediaLibrary::frame_at` 调用前到 GPU 完成。两个版本交替先跑，各 4 轮，探针限制为两个逻辑处理器，独占性能锁。

每格为同场 dev → 修订版，时间单位毫秒。每种编码、每个阶段合并 4×30 次取中位数和 P95（升序第 114 个），超时为超过 33.33 ms 的次数。

|编码|首访中位数|首访 P95|首访超时 /120|重访中位数|重访 P95|重访超时 /120|
|---|---:|---:|---:|---:|---:|---:|
|H.264|46.34 → 1.06|75.38 → 73.12|100 → 24|45.80 → 1.03|62.85 → 1.12|93 → 0|
|HEVC Main|58.61 → 1.10|83.27 → 77.14|99 → 24|59.95 → 1.03|74.91 → 1.19|101 → 0|
|HEVC Main 10|56.37 → 1.09|76.89 → 71.55|96 → 24|58.31 → 1.04|75.67 → 1.49|97 → 0|

三种编码的首访 P95 均下降。首访超时从 295/360 降到 72/360，重访从 291/360 降到 0/360。首次远跳仍受关键帧位置限制，例如第 115 帧需从第 60 帧开始解码。

#### 其他说明

- `bae-media` 依赖 `bae-model`（只用 `Time` / `FrameRate`），按 02 的要求避免两套时间体系。
- 媒体帧号一律从素材第一帧起算、从 0 开始；序列 `name_0101.png` 的第 0 帧是 0101。
- 颜色只报告不转换：`GpuFrame` 的值保持素材自身的编码（不线性化），由 06 根据 `ColorInfo` 处理。未标记的素材报告为 `Unspecified`，默认规则由 06 决定。
- VideoToolbox 把「最大关键帧间隔」当上限，实际可能更密（设 10 时给出每 9 帧一个）；裁片一律以样本表里的关键帧为准。
- **体积**：`bae-media` 合计 +2,819,536 字节（2.69 MiB，约 2.82 MB），离任务书的 3 MB 预算不远了。后面的格式（HEIC、PSD 合成图）优先用系统框架（macOS ImageIO / Windows WIC），不再加纯 Rust 解码器。
- 待用户决定：序列缺帧时是报错（现在的做法，合成里显示占位）还是沿用前一帧。

- 2026-12-20，Windows ProRes 解码与 YUV 转换共用颜色矩阵规则（#1174）。帧头未指定矩阵时，宽不超过 720 且高不超过 576 的视频用 BT.601，更大的画面用 BT.709。实测 96×64 的 ProRes 4444 红色样本恢复为 RGBA (254, 0, 0, 255)，显式指定 BT.601、BT.709 和未标记的 1280×720 对照均符合预期。

## 请求（其他工作流在这里留言）

- 21（总协调转达）：从 `.baez` 打开工程时，素材通过 `AssetLocator::locate` 定位，`MediaLibrary` 要能处理 Packaged 条目。——已完成：见上面的 `MediaLocation` / `MediaLibrary::resolve`。

### 14 ui/edit → 08（2026-11-20，Pr 剪辑规划）

依据：`docs/spec/pr/`（Premiere Pro 基础功能清单）和 `docs/spec/pr/edit-model.md`（剪辑数据模型），PR #73。剪辑工作区对 08 依赖最重，按优先级：

1. **（0.0.1 / M2）多轨混音引擎 + 播放时钟**：现在没有模块负责混音。建议在 `bae-media` 里加一个与界面无关的混音模块：输入是 14 的 `frame_at` / `segments` 给出的音频项（来源、源时间、声道映射 `source_channels`、增益 `audio:gain`、音量 `audio:level` 和声像 `audio:pan` 的关键帧、轨道静音/独奏），输出到 cpal；以音频设备为主时钟驱动视频播放（音画同步）。动效工作区的音频预览也用它。M4 再加轨道推子、轨道效果插槽、子混合、主轨表电平、写自动化（PR-AUD-006 至 PR-AUD-010）。
2. **（M2）导出时混入音频**：H.264 / HEVC / ProRes 导出带声音（`render` 循环里同时拉混音结果），否则剪辑导不出成片。
3. **（M4）J/K/L 倒放与快速穿梭**：往回读和跳帧解码（长 GOP 素材按 GOP 缓存解码结果）；倍速时音频跟着变速播放（PR-MON-005）。拖动播放头时的音频擦洗（PR-MON-021）。
4. **（M4）代理**：按收录预设转码生成代理（复用编码器和 `RenderQueue`）、连接代理、`MediaLibrary` 按全局开关解析到代理或原片，`content_hash` 区分两者（PR-EXP-001 至 PR-EXP-003）。代理路径记在 Asset 的 `proxy:file:*`（02 的请求）。
5. **（M4）波形峰值缓存落盘**（工程 `cache/`），长素材后台生成（PR-AUD-005、PR-AUD-022）。
6. **（以后）** 源时间码（QuickTime `tmcd` 轨，EDL / XML 需要）、ITU-R BS.1770 响度测量与导出响度标准化（PR-AUD-013、PR-AUD-018）、按音频波形对齐（多机位、合并剪辑）、MP4 章节标记写入（PR-MRK-003）。


### 可选解码组件

系统解码器或内置读入器优先。Windows x64 导入需要组件的素材时，用户可以下载 BtbN 的 FFmpeg 8.1 LGPL 共享版。安装完成后自动重试这一批素材。选择跳过时只导入能读取的文件。离线安装请将 avutil 60、swresample 6、avcodec 62、avformat 62 四个共享库放在弹窗列出的目录。组件不随 BAE 分发，不从 PATH 查找。macOS arm64 只提供离线加载。手动运行 FFmpeg 工作流可从上游源码构建动态库，产物仅保存在 CI 中。

| 容器 | 自造样片中的编码 | Windows 读入路径 |
| --- | --- | --- |
| MP4 | H.264 4:2:0 8 位 | Media Foundation |
| MP4 | H.264 4:2:0 10 位、4:2:2 和 4:4:4 的 8/10 位 | 可选组件 |
| MP4、MOV | HEVC 4:2:0 8/10 位、4:2:2 10 位、4:4:4 8 位 | Media Foundation，取决于系统解码器 |
| MP4 | HEVC 4:2:2 8 位、4:4:4 10 位 | 可选组件 |
| MOV | ProRes Proxy、LT、422、HQ、4444、4444 XQ、Animation、PNG | 内置 QuickTime 读入器 |
| MOV | DNxHD、DNxHR、CineForm | 可选组件 |
| MKV、WebM | AV1、VP9 | 可选组件 |
| AVI、MXF、MTS、WMV | MJPEG、MPEG-2、H.264、WMV2 | 可选组件 |
| GIF | 静止和动画 | 内置（`gif.rs`） |
| WAV、AIFF、MP3、M4A、FLAC | PCM、MP3、AAC、FLAC | 内置音频读入器 |
| AAC、OGG、WMA | AAC、Vorbis、WMA2 | 内置读入器无法解码时由组件读取 |
| MPG、VOB、FLV、DV、OGV | MPEG-1、MPEG-2、Sorenson Spark、DV（PAL 和 NTSC）、Theora | 可选组件 |
| AVI、MKV、MOV | H.263、HuffYUV、Ut Video、MagicYUV、FFV1、Hap | 可选组件 |
| WAV、W64、CAF、AC3、DTS、AMR、AWB、APE | A 律、μ 律、PCM、64 位浮点、AC-3、DTS、AMR-NB、AMR-WB、Monkey’s Audio | 内置读入器无法解码时由组件读取 |

用开发机的 FFmpeg 运行 `python tools/media/generate-decoder-samples.py <新目录>`。将 `BAE_DECODER_SAMPLES` 指向该目录，`BAE_HOME` 指向装有组件的测试目录。运行 `cargo test -p bae-media --test decoder_component component_decodes_video_seeks_and_sound -- --ignored --nocapture` 检查顺序读、跳转和音轨。有显卡时可单独运行 `decoder_planes_match_cpu` 检查颜色转换。Apple ProRes RAW、ProRes RAW HQ 和 Blackmagic RAW 不在支持范围内。

新增格式用另一个空目录生成，脚本加 `--additional`。需要带 AMR-NB、AMR-WB 编码的 FFmpeg。可用 `--hap-encoder` 指定支持 Hap 编码的 FFmpeg，`--ape-encoder` 指定 Monkey’s Audio 命令行编码器。将 `BAE_DECODER_SAMPLES` 切到新目录，运行 `cargo test -p bae-media --test decoder_component component_decodes_additional_formats -- --ignored --nocapture`。

用同一脚本加 `--throughput` 生成 4K 29.97 帧样片。指定 `BAE_BENCH_VIDEO` 为视频路径，`BAE_BENCH_STREAMS` 为并发路数。`decoder_throughput` 中的 `multistream` 测预热后 20 秒的独立解码、颜色转换和提交等待，`random_access` 测顺序读取 80 帧及跳转 50 次。设置 `BAE_BENCH_SOFTWARE=1` 可单独检查软解跳转。
