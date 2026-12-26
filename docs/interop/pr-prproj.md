# Premiere 项目文件（`.prproj`）里有什么

BAE 直接读 `.prproj`，不需要装 Premiere（`crates/bae-interop-edit/src/prproj.rs`）。Adobe 没有公开这个格式。下面写的都来自三处：

- **AE 写的**：AE 26.2.1 的“导出 Adobe Premiere 项目”不需要装 Premiere。用脚本搭好工程导出来，每个数都知道应该是多少（`crates/bae-interop-edit/tests/data/make_ae_projects.jsx`）。
- **Premiere 存的**：两个公开项目（都是 MIT 许可）带的小样例：[py-premiere](https://github.com/Pouf/py-premiere) 和 [Tesseract-Converter](https://github.com/mirage-hq/Tesseract-Converter)。后者还有 41 段 Adobe Media Encoder 渲好的视频。只拿来核对，文件没有放进仓库，代码也没有搬。
- Adobe 公开的帮助文档。

## 整体

gzip 压缩的 XML（没压缩的也能读）。根元素 `PremiereData` 下面是平铺的对象，互相用 `ObjectID` / `ObjectUID` 引用：

`Sequence` → `TrackGroups` → `VideoTrackGroup` / `AudioTrackGroup` → `VideoClipTrack` → `VideoClipTrackItem` → `SubClip` → `VideoClip` → `VideoMediaSource` → `Media`（文件路径）。

二进制内容只写一次，后面只留 `BinaryHash`，读的时候按它找回来。

BAE 写的是 Premiere 26 的版本号（`Project` 45），26.0.2 直接打开，它自己存的也是 45。25.6 写的是 43：用 26 打开那样的工程，它会问要不要转换，要人点一下“确定”，转成另一个文件。更早的 Premiere 打不开更新的工程，这时用 XML。

一个对象的参数按**位置**认，不按名字：片段的音量是第 0 个“静音”、第 1 个“音量”，轨道和主轨道的推子正好反过来。写反了不会报错，Premiere 把音量读成 0，整条没有声音（`tests/export.rs` 查每个位置上的参数类型）。

## 时间

每秒 254016000000 个单位，正好是 BAE 的 360 倍，换算没有误差。帧率写的是一帧有多长。

片段的 `Start`、`End` 是序列时间（0 时省略）。`InPoint`、`OutPoint` 和关键帧都是**素材自己的时间**，变速也一样：两倍速的片段，素材 0.8 秒处的关键帧就写 0.8 秒。（脚本里 `inPoint` 读出来是除过速度的，文件里不是。）**倒放**的片段，入点、出点从素材的**末尾**往回量：10 秒的素材倒放，`InPoint` 1 秒是第 9 秒；关键帧还是素材时间，跟着画面走。这几条是在 Premiere 26.0.2 里对着渲出来的帧定下来的（2026-12-26）。AE 导出的工程里，倒放的入点是按素材开头量的，在 Premiere 里打开会差几帧。

## 关键帧

`时间,值,类型,?,进速度,进影响,出速度,出影响;`

| 类型 | 意思 |
| --- | --- |
| 0 | 线性 |
| 4 | 定格 |
| 5 | 贝塞尔 |
| 6 | 时间重映射的普通关键帧 |
| 7、8 | 变速坡度的开头、结尾：中间速度均匀变化 |

位置一类的点写成画面的几分之几（`0.5:0.5` 是正中）：位置按序列的大小，锚点和效果里的点按素材的大小。点后面还有两个数和进、出切线。点的速度也按这个坐标算，就是每秒走过几分之几，**不是**像素速度：横着走和竖着走，换成像素时乘的数不一样。

菜单选项从 0 数，AE 从 1 数。颜色是一个 64 位数：Alpha、红、绿、蓝各 16 位，`ff00` 是最大。

## 片段

| 内容 | 在哪 |
| --- | --- |
| 关掉的片段、隐藏或静音的轨道 | `IsMuted` |
| 速度、倒放 | `PlaybackSpeed`、`PlayBackwards` |
| 时间重映射 | `TimeRemapping` → `TimeComponentParam` |
| 帧混合、光流 | `TimeInterpolationType` 1、2 |
| 缩放为帧大小 | `ScaleToFramePolicy` |
| 运动、不透明度 | 带 `Intrinsic` 的 `AE.ADBE Motion`、`AE.ADBE Opacity` |
| 多机位的机位 | `IsMulticam`、`SelectedTrackIndex` |
| 音频增益 | `AudioClip` 的 `Gain`，是倍数 |

- **效果倒着存**：序号最大的最先做。
- 参数按 `ParameterID` 认，它就是 AE 的参数号。AE 写的文件没有这个号（−1），按顺序数；“变换”例外，它的“等比缩放”是 11 号，排在第三个。
- 音量 1 表示最大的 +15 dB，0 dB 是 0.1778。关键帧之间按倍数线性变化，不按 dB，所以导入时会补几个关键帧，让 dB 曲线对得上。
- 混合模式是不透明度的第二个参数，从 0 到 26 按英文字母排（18 是正常，22 是滤色）。

## 素材

- Premiere 自己生成的内容，路径是四个字母的代码写成的数：`COLR` 颜色遮罩（颜色在 `ImporterPrefs` 开头三个字节）、`BLCK` 黑场。
- **动态链接的 AE 合成**：路径就是 `.aep`，标题是“合成名/项目.aep”，`ImporterPrefs` 是 UTF-16 写的一串编号，前 8 位是合成在 AE 里的编号。
- `AlphaType` 3 表示没有透明通道。

## 过渡

`TransitionTrackItem` 写明开始、结束和两边有没有片段。片段自己的入出点**不含**过渡用到的那一段。

新版 Premiere 的“交叉溶解”是 `AE.AE_Impact_Dissolve`，带缓入缓出（默认各 34）；以前的是 `AE.ADBE Cross Dissolve New`，均匀变化。
