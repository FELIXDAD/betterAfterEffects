# 工程的工作空间：AE 26.2.1 有哪些，BAE 有哪些

名字来自脚本 `app.project.listColorProfiles()`（macOS，中文版，2026-12-26）。它还会列出接着的显示器自己的配置文件，这里没有写。

## BAE 有的

| 名字 | AE 26.2.1 |
| --- | --- |
| sRGB IEC61966-2.1 | 有 |
| HDTV (Rec. 709) | 没有：脚本设这个名字得到 `None`；工程文件里带着配置文件的照样能打开 |
| Rec.709 Gamma 2.4 | 有 |
| Rec.2020 Gamma 2.4 | 有 |
| Rec.2100 PQ | 有 |
| Rec.2100 HLG W100 | 有。没有不带 W 的“Rec.2100 HLG”：脚本设这个名字得到 `None` |
| P3 D65 Gamma 2.4 | 有 |
| P3 D65 Gamma 2.6 | 有 |
| Adobe RGB (1998) | 有 |
| image P3 | 有 |
| ProPhoto RGB | 有 |
| ACEScg ACES Working Space AMPAS S-2014-004 | 有 |
| ACEScct | 有 |

实测：

- 名字要一字不差。AE 不认识的名字不报错，变成 `None`；`undefined` 报错“值未定义”。BAE 的脚本照做，并在日志里说一句。
- “Rec.709 Gamma 2.4”“Rec.2020 Gamma 2.4”是纯 2.4 次方，原色是各自标准的。灰阶、三原色、混合色在 8、16、32 位，线性化开和关，单独放和 50% 叠在纯色上，BAE 和 AE 都对得上（`crates/bae-render/tests/footage_color.rs`）。
- 没有任何标记的 PNG 按 sRGB 转进工作空间。
- 线性化打开时，纯色的数值就是线性光（0.2 是 0.2），所有空间都一样。
- AE 的毛病：带 cICP 标记的 PNG，在 8、16 位、线性化打开的工程里几乎全黑。BAE 不照做。

## PQ、HLG、P3 D65、ACEScct（2026-12-26 量，AE 26.2.1）

数据在 `crates/bae-color/tests/data/ae_working_spaces.json`，以后直接用，不用再量 AE。BAE 和它对得上：各种素材进来，码值差不超过 0.0012；8、16、32 位，线性化开和关，单独放和 50% 叠在纯色上，差不超过 0.0015（8 位再加一级）。

### 100% 白是多少尼特

| 工作空间 | sRGB 的 100% 白 | 码值 | 码值 1.0 |
| --- | --- | --- | --- |
| Rec.2100 PQ | 100 尼特 | 0.508 | 10000 尼特 |
| Rec.2100 HLG W100 | 100 尼特（1000 尼特的显示器上） | 0.630 | 1000 尼特 |

- 线性光的 1.0 就是 100 尼特，两个空间一样。
- HLG 是显示光：先解 HLG 曲线，再按 BT.2100 对亮度做 1.2 次方。
- 名字里的 W 不起作用：当工作空间时，PQ 的 W100、W203 和不带 W 的逐点相同，HLG 的 W203、W300 和 W100 逐点相同。（在“颜色配置文件转换器”这个效果里，W 是起作用的。）PQ W10000、HLG W1000 不同，它们把 100% 白放到最高码值。
- PQ、HLG 标记的素材按同样的规则转，互转、转到 sRGB 都对得上。
- AE 用 PQ、HLG 工程导出影片，写的是工作空间的数值，文件却标成 BT.709；BAE 也是这样。

### ACEScct 里素材怎么进来

AE 看素材怎样说明自己的颜色，走的路不一样，BAE 照做：

| 素材 | 怎么进来 | 50% 灰（线性 0.214）变成 |
| --- | --- | --- |
| 没有标记的图片、带 ICC 配置文件的图片 | 直接转，D65 白不适应到 ACES 白，所以白有一点偏色（0.977、1.003、1.079） | 0.209、0.215、0.231 |
| 视频、带 cICP 的 PNG（SDR） | 每个通道 1/1.2 次方，白点适应 | 0.277 |
| 同上，PQ | 2.4 次方编码，再按 BT.709 摄像机曲线解码 | 0.285 |
| 同上，HLG | 用 HLG 的场景光 | 0.277 |
| EXR，Rec.709 原色或没写原色 | sRGB 编码，再按 BT.709 摄像机曲线解码（项目设置“补偿场景参考配置文件”，默认开；关掉就直接转） | 0.5 变成 0.542 |
| EXR，写了 AP1 原色 | 原样不动 | |

- 上显示器时反着走第一行，所以图片在屏幕上和原来一样。
- EXR 里比白还亮的，AE 的曲线略低一点：16 倍白时码值差 0.002。

### 其他

- “使用 1.0 灰度系数混合颜色”（不线性化时）等效的幂次：PQ 8.76，HLG 5.655，ACEScct 11.545，P3 是它自己的 2.4、2.6。
- `.aep` 里 AE 凭配置文件的描述名认 PQ、HLG、ACEScct，用它自己内置的公式，不看里面的曲线。所以 BAE 写的小配置文件就够了，不用带 AE 那种 1 MB 的查找表。
- AE 的毛病：同一个工程里来回换工作空间以后，HLG 会算错（影片偏色）。量的时候每个空间要单独开一个 AE。

## BAE 还没有的（96 个）

**HDR**（24）：P3 D65 PQ、P3 D65 PQ W100、P3 D65 PQ W203、P3 D65 PQ W300、P3 DCI PQ、Rec.2100 HLG Scene W100、Rec.2100 HLG Scene W63、Rec.2100 HLG Scene W75、Rec.2100 HLG Scene W81、Rec.2100 HLG W1000、Rec.2100 HLG W203、Rec.2100 HLG W300、Rec.2100 PQ W100、Rec.2100 PQ W10000、Rec.2100 PQ W203、Rec.2100 PQ W300、Rec.709 HLG Scene W100、Rec.709 HLG Scene W63、Rec.709 HLG Scene W75、Rec.709 HLG Scene W81、Rec.709 PQ、Rec.709 PQ W100、Rec.709 PQ W203、Rec.709 PQ W300

**数字影院**（7）：DCDM X'Y'Z' D55 Gamma 2.6、DCDM X'Y'Z' D60 Gamma 2.6、DCDM X'Y'Z' D65 Gamma 2.6、DCDM X'Y'Z' DCI Gamma 2.6、P3 D55 Gamma 2.6、P3 D60 Gamma 2.6、P3 DCI Gamma 2.6

**标清和其他视频**（7）：HDTV (Rec. 709) 16-235、PAL/SECAM、Rec.601 NTSC Gamma 2.4、Rec.601 PAL Gamma 2.4、SDTV NTSC 16-235、SDTV PAL 16-235、SMPTE-C

**ACES**（1）：ACES Academy Color Encoding Specification SMPTE ST 2065-1

**摄影机的 Log**（22）：ARRI LogC3 Wide Color Gamut - EI 1000、ARRI LogC3 Wide Color Gamut - EI 1280、ARRI LogC3 Wide Color Gamut - EI 160、ARRI LogC3 Wide Color Gamut - EI 1600、ARRI LogC3 Wide Color Gamut - EI 200、ARRI LogC3 Wide Color Gamut - EI 250、ARRI LogC3 Wide Color Gamut - EI 320、ARRI LogC3 Wide Color Gamut - EI 400、ARRI LogC3 Wide Color Gamut - EI 500、ARRI LogC3 Wide Color Gamut - EI 640、ARRI LogC3 Wide Color Gamut - EI 800、ARRIFLEX D-20 Daylight Log (by Adobe)、ARRIFLEX D-20 Tungsten Log (by Adobe)、Canon Cinema CLog2、Canon Cinema CLog3、Panasonic V-Gamut V-Log、Panavision Genesis Tungsten Log (by Adobe)、Rec.709 V-Log、Sony S-Gamut3.Cine/S-Log3、Sony S-Gamut3/S-Log3、Viper FilmStream Daylight Log (by Adobe)、Viper FilmStream Tungsten Log (by Adobe)

**胶片和预览**（21）：ARRI WCG Preview LUT for P3、ARRI WCG Preview LUT for P3D65、ARRI WCG Preview LUT for Rec. 709、Fujifilm 3510 (RDI) Theater Preview (by Adobe)、Fujifilm 3513DI (RDI) Theater Preview (by Adobe)、Fujifilm 3521XD (RDI) Theater Preview (by Adobe)、Fujifilm ETERNA 250 Printing Density (by Adobe)、Fujifilm ETERNA 250D Printing Density (by Adobe)、Fujifilm ETERNA 400 Printing Density (by Adobe)、Fujifilm ETERNA 500 Printing Density (by Adobe)、Fujifilm ETERNA Vivid 160 Printing Density (by Adobe)、Fujifilm F-125 Printing Density (by Adobe)、Fujifilm F-64D Printing Density (by Adobe)、Fujifilm REALA 500D Printing Density (by Adobe)、Kodak 2383 Theater Preview 2 (by Adobe)、Kodak 2393 Theater Preview 2 (by Adobe)、Kodak 2395 Theater Preview 2 (by Adobe)、Kodak 5205/7205 Printing Density (by Adobe)、Kodak 5218/7218 Printing Density (by Adobe)、Kodak 5229/7229 Printing Density (by Adobe)、Universal Camera Film Printing Density

**其他 RGB**（6）：Apple RGB、ColorMatch RGB、CIE RGB、e-sRGB、ROMM-RGB、Wide Gamut RGB

**macOS 自带的（AE 把系统的配置文件也列进来）**（8）：ACES CG Linear (Academy Color Encoding System AP1)、Display P3、Generic RGB Profile、Rec. ITU-R BT.2020-1、Rec. ITU-R BT.709-5、ROMM RGB: ISO 22028-2:2013、SD 170M-A、SMPTE RP 431-2-2007 DCI (P3)

除了 macOS 自带的，“颜色配置文件转换器”这个效果都已经认得名字，要加的话算法多半是现成的。
