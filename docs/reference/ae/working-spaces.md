# 工程的工作空间：AE 26.2.1 有哪些，BAE 有哪些

名字来自脚本 `app.project.listColorProfiles()`（macOS，中文版，2026-12-26）。它还会列出接着的显示器自己的配置文件，这里没有写。

## BAE 有的

| 名字 | AE 26.2.1 |
| --- | --- |
| sRGB IEC61966-2.1 | 有 |
| HDTV (Rec. 709) | 没有：脚本设这个名字得到 `None`；工程文件里带着配置文件的照样能打开 |
| Rec.709 Gamma 2.4 | 有 |
| Rec.2020 Gamma 2.4 | 有 |
| Adobe RGB (1998) | 有 |
| image P3 | 有 |
| ProPhoto RGB | 有 |
| ACEScg ACES Working Space AMPAS S-2014-004 | 有 |

实测：

- 名字要一字不差。AE 不认识的名字不报错，变成 `None`；`undefined` 报错“值未定义”。BAE 的脚本照做，并在日志里说一句。
- “Rec.709 Gamma 2.4”“Rec.2020 Gamma 2.4”是纯 2.4 次方，原色是各自标准的。灰阶、三原色、混合色在 8、16、32 位，线性化开和关，单独放和 50% 叠在纯色上，BAE 和 AE 都对得上（`crates/bae-render/tests/footage_color.rs`）。
- 没有任何标记的 PNG 按 sRGB 转进工作空间。
- AE 的毛病：带 cICP 标记的 PNG，在 8、16 位、线性化打开的工程里几乎全黑。BAE 不照做。

## BAE 还没有的（101 个）

**HDR**（26）：P3 D65 PQ、P3 D65 PQ W100、P3 D65 PQ W203、P3 D65 PQ W300、P3 DCI PQ、Rec.2100 HLG Scene W100、Rec.2100 HLG Scene W63、Rec.2100 HLG Scene W75、Rec.2100 HLG Scene W81、Rec.2100 HLG W100、Rec.2100 HLG W1000、Rec.2100 HLG W203、Rec.2100 HLG W300、Rec.2100 PQ、Rec.2100 PQ W100、Rec.2100 PQ W10000、Rec.2100 PQ W203、Rec.2100 PQ W300、Rec.709 HLG Scene W100、Rec.709 HLG Scene W63、Rec.709 HLG Scene W75、Rec.709 HLG Scene W81、Rec.709 PQ、Rec.709 PQ W100、Rec.709 PQ W203、Rec.709 PQ W300

**数字影院**（9）：DCDM X'Y'Z' D55 Gamma 2.6、DCDM X'Y'Z' D60 Gamma 2.6、DCDM X'Y'Z' D65 Gamma 2.6、DCDM X'Y'Z' DCI Gamma 2.6、P3 D55 Gamma 2.6、P3 D60 Gamma 2.6、P3 D65 Gamma 2.4、P3 D65 Gamma 2.6、P3 DCI Gamma 2.6

**标清和其他视频**（7）：HDTV (Rec. 709) 16-235、PAL/SECAM、Rec.601 NTSC Gamma 2.4、Rec.601 PAL Gamma 2.4、SDTV NTSC 16-235、SDTV PAL 16-235、SMPTE-C

**ACES**（2）：ACES Academy Color Encoding Specification SMPTE ST 2065-1、ACEScct

**摄影机的 Log**（22）：ARRI LogC3 Wide Color Gamut - EI 1000、ARRI LogC3 Wide Color Gamut - EI 1280、ARRI LogC3 Wide Color Gamut - EI 160、ARRI LogC3 Wide Color Gamut - EI 1600、ARRI LogC3 Wide Color Gamut - EI 200、ARRI LogC3 Wide Color Gamut - EI 250、ARRI LogC3 Wide Color Gamut - EI 320、ARRI LogC3 Wide Color Gamut - EI 400、ARRI LogC3 Wide Color Gamut - EI 500、ARRI LogC3 Wide Color Gamut - EI 640、ARRI LogC3 Wide Color Gamut - EI 800、ARRIFLEX D-20 Daylight Log (by Adobe)、ARRIFLEX D-20 Tungsten Log (by Adobe)、Canon Cinema CLog2、Canon Cinema CLog3、Panasonic V-Gamut V-Log、Panavision Genesis Tungsten Log (by Adobe)、Rec.709 V-Log、Sony S-Gamut3.Cine/S-Log3、Sony S-Gamut3/S-Log3、Viper FilmStream Daylight Log (by Adobe)、Viper FilmStream Tungsten Log (by Adobe)

**胶片和预览**（21）：ARRI WCG Preview LUT for P3、ARRI WCG Preview LUT for P3D65、ARRI WCG Preview LUT for Rec. 709、Fujifilm 3510 (RDI) Theater Preview (by Adobe)、Fujifilm 3513DI (RDI) Theater Preview (by Adobe)、Fujifilm 3521XD (RDI) Theater Preview (by Adobe)、Fujifilm ETERNA 250 Printing Density (by Adobe)、Fujifilm ETERNA 250D Printing Density (by Adobe)、Fujifilm ETERNA 400 Printing Density (by Adobe)、Fujifilm ETERNA 500 Printing Density (by Adobe)、Fujifilm ETERNA Vivid 160 Printing Density (by Adobe)、Fujifilm F-125 Printing Density (by Adobe)、Fujifilm F-64D Printing Density (by Adobe)、Fujifilm REALA 500D Printing Density (by Adobe)、Kodak 2383 Theater Preview 2 (by Adobe)、Kodak 2393 Theater Preview 2 (by Adobe)、Kodak 2395 Theater Preview 2 (by Adobe)、Kodak 5205/7205 Printing Density (by Adobe)、Kodak 5218/7218 Printing Density (by Adobe)、Kodak 5229/7229 Printing Density (by Adobe)、Universal Camera Film Printing Density

**其他 RGB**（6）：Apple RGB、ColorMatch RGB、CIE RGB、e-sRGB、ROMM-RGB、Wide Gamut RGB

**macOS 自带的（AE 把系统的配置文件也列进来）**（8）：ACES CG Linear (Academy Color Encoding System AP1)、Display P3、Generic RGB Profile、Rec. ITU-R BT.2020-1、Rec. ITU-R BT.709-5、ROMM RGB: ISO 22028-2:2013、SD 170M-A、SMPTE RP 431-2-2007 DCI (P3)

除了 macOS 自带的，“颜色配置文件转换器”这个效果都已经认得名字，要加的话算法多半是现成的。
