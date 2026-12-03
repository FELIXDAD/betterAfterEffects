# 效果参考

按效果菜单分类列出 BAE 效果目录（来源：`crates/bae-ui-motion/src/catalog/effects.tsv`，与效果注册表一致）。中文名取自 AE 26 简体中文界面；带 GPU 标记的效果可在 GPU 上运行。

共 **299** 个效果，**22** 个分类。

## 3D Channel

| 英文名 | 中文名 | matchName | 支持 |
|---|---|---|---|
| 3D Channel Extract | 3D 通道提取 | `ADBE AUX CHANNEL EXTRACT` | 8,16,32 |
| Cryptomatte | Cryptomatte | `Cryptomatte` | 8,16,32 |
| Depth Matte | 深度遮罩 | `ADBE DEPTH MATTE` | 8,16,32 |
| Depth of Field | 场深度 | `ADBE DEPTH FIELD` | 8,16,32 |
| EXtractoR | EXtractoR | `EXtractoR` | 16,32 |
| Fog 3D | 雾 3D | `ADBE FOG_3D` | 8,16,32 |
| ID Matte | ID 遮罩 | `ADBE ID MATTE` | 8,16,32 |
| IDentifier | IDentifier | `IDentifier` | 8,16,32 |

## Audio

| 英文名 | 中文名 | matchName | 支持 |
|---|---|---|---|
| Backwards | 倒放 | `ADBE Aud Reverse` | — |
| Bass & Treble | 低音和高音 | `ADBE Aud BT` | — |
| Compressor | 压缩程序 | `ADBE Aud Compressor` | — |
| Delay | 延迟 | `ADBE Aud Delay` | — |
| Distortion | 扭曲 | `ADBE Aud Distortion` | — |
| Flange & Chorus | 变调与合声 | `ADBE Aud_Flange` | — |
| Gate | 门 | `ADBE Aud Gate` | — |
| High-Low Pass | 高通/低通 | `ADBE Aud HiLo` | — |
| Modulator | 调制器 | `ADBE Aud Modulator` | — |
| Parametric EQ | 参数均衡 | `ADBE Param EQ` | — |
| Reverb | 混响 | `ADBE Aud Reverb` | — |
| Stereo Mixer | 立体声混合器 | `ADBE Aud Stereo Mixer` | — |
| Tone | 音调 | `ADBE Aud Tone` | — |

## Blur & Sharpen

| 英文名 | 中文名 | matchName | 支持 |
|---|---|---|---|
| Bilateral Blur | 双向模糊 | `ADBE Bilateral` | 8,16,32 |
| Camera Lens Blur | 摄像机镜头模糊 | `ADBE Camera Lens Blur` | 8,16,32 |
| Camera-Shake Deblur | 摄像机抖动去模糊 | `ADBE CameraShakeDeblur` | 8,16,32 |
| CC Cross Blur | CC Cross Blur | `CS CrossBlur` | 8,16,32 |
| CC Radial Blur | CC Radial Blur | `CC Radial Blur` | 8,16,32 |
| CC Radial Fast Blur | CC Radial Fast Blur | `CC Radial Fast Blur` | 8,16 |
| CC Vector Blur | CC Vector Blur | `CC Vector Blur` | 8,16 |
| Channel Blur | 通道模糊 | `ADBE Channel Blur` | 8,16,32 |
| Compound Blur | 复合模糊 | `ADBE Compound Blur` | 8,16,32 |
| Directional Blur | 定向模糊 | `ADBE Motion Blur` | GPU,8,16,32 |
| Fast Box Blur | 快速方框模糊 | `ADBE Box Blur2` | GPU,8,16,32 |
| Gaussian Blur | 高斯模糊 | `ADBE Gaussian Blur 2` | GPU,8,16,32 |
| Radial Blur | 径向模糊 | `ADBE Radial Blur` | 8,16,32 |
| Sharpen | 锐化 | `ADBE Sharpen` | GPU,8,16,32 |
| Smart Blur | 智能模糊 | `ADBE Smart Blur` | 8,16 |
| Unsharp Mask | 钝化蒙版 | `ADBE Unsharp Mask2` | 8,16,32 |

## Boris FX Mocha

| 英文名 | 中文名 | matchName | 支持 |
|---|---|---|---|
| Mocha AE | Mocha AE | `mochaAECC` | GPU,8,16,32 |

## Channel

| 英文名 | 中文名 | matchName | 支持 |
|---|---|---|---|
| Arithmetic | 算术 | `ADBE Arithmetic` | 8 |
| Blend | 混合 | `ADBE Blend` | 8,16 |
| Calculations | 计算 | `ADBE Calculations` | 8,16 |
| CC Composite | CC Composite | `CS Composite` | 8,16,32 |
| Channel Combiner | 通道合成器 | `ADBE Channel Combiner` | GPU,16,32 |
| Compound Arithmetic | 复合运算 | `ADBE Compound Arithmetic` | 8 |
| Invert | 反转 | `ADBE Invert` | GPU,8,16,32 |
| Minimax | 最小/最大 | `ADBE Minimax` | GPU,8,16,32 |
| Remove Color Matting | 移除颜色遮罩 | `ADBE Remove Color Matting` | 8,16,32 |
| Set Channels | 设置通道 | `ADBE Set Channels` | GPU,8,16,32 |
| Set Matte | 设置遮罩 | `ADBE Set Matte3` | GPU,8,16,32 |
| Shift Channels | 转换通道 | `ADBE Shift Channels` | GPU,8,16,32 |
| Solid Composite | 固态层合成 | `ADBE Solid Composite` | 8,16,32 |

## Cinema 4D

| 英文名 | 中文名 | matchName | 支持 |
|---|---|---|---|
| Cineware | Cineware | `CINEMA 4D Effect` | 8,16,32 |

## Color Correction

| 英文名 | 中文名 | matchName | 支持 |
|---|---|---|---|
| Auto Color | 自动颜色 | `ADBE AutoColor` | 8,16 |
| Auto Contrast | 自动对比度 | `ADBE AutoContrast` | 8,16 |
| Auto Levels | 自动色阶 | `ADBE AutoLevels` | 8,16 |
| Black & White | 黑色和白色 | `ADBE Black&White` | 8,16 |
| Brightness & Contrast | 亮度和对比度 | `ADBE Brightness & Contrast 2` | GPU,8,16,32 |
| Broadcast Colors | 广播颜色 | `ADBE Broadcast Colors` | 8 |
| CC Color Neutralizer | CC Color Neutralizer | `CS Color Neutralizer` | 8,16,32 |
| CC Color Offset | CC Color Offset | `CC Color Offset` | 8,16 |
| CC Kernel | CC Kernel | `CS Kernel` | 8,16,32 |
| CC Toner | CC Toner | `CC Toner` | 8,16,32 |
| Change Color | 更改颜色 | `ADBE Change Color` | GPU,8,16,32 |
| Change to Color | 更改为颜色 | `ADBE Change To Color` | 8,16 |
| Channel Mixer | 通道混合器 | `ADBE CHANNEL MIXER` | 8,16,32 |
| Color Balance | 颜色平衡 | `ADBE Color Balance 2` | 8,16 |
| Color Balance (HLS) | 颜色平衡 (HLS) | `ADBE Color Balance (HLS)` | GPU,8,16,32 |
| Color Link | 颜色链接 | `ADBE Color Link` | 8 |
| Color Stabilizer | 颜色稳定器 | `ADBE Deflicker` | 8,16 |
| Colorama | 色光 | `APC Colorama` | 8,16 |
| Curves | 曲线 | `ADBE CurvesCustom` | GPU,8,16,32 |
| Equalize | 色调均化 | `ADBE Equalize` | 8 |
| Exposure | 曝光度 | `ADBE Exposure2` | GPU,8,16,32 |
| Gamma/Pedestal/Gain | 灰度系数/基值/增益 | `ADBE Gamma/Pedestal/Gain2` | 8 |
| Hue/Saturation | 色相/饱和度 | `ADBE HUE SATURATION` | GPU,8,16,32 |
| Leave Color | 保留颜色 | `ADBE Leave Color` | 8 |
| Levels | 色阶 | `ADBE Easy Levels2` | GPU,8,16,32 |
| Levels (Individual Controls) | 色阶（单独控件） | `ADBE Pro Levels2` | GPU,8,16,32 |
| Lumetri Color | Lumetri 颜色 | `ADBE Lumetri` | GPU,8,16,32 |
| OCIO CDL Transform | OCIO CDL 变换 | `ADBE OCIO CDL Transform` | — |
| OCIO Color Space Transform | OCIO 颜色空间变换 | `ADBE OCIO Color Space Transform` | — |
| OCIO Display Transform | OCIO 显示变换 | `ADBE OCIO Display Transform` | — |
| OCIO File Transform | OCIO 文件转换 | `ADBE OCIO FILE Transform` | — |
| OCIO Look Transform | OCIO 外观变换 | `ADBE OCIO Look Transform` | — |
| Photo Filter | 照片滤镜 | `ADBE PhotoFilterPS` | 8,16,32 |
| PS Arbitrary Map | PS 任意映射 | `ADBE PS Arbitrary Map` | 8 |
| Selective Color | 可选颜色 | `ADBE SelectiveColor` | 8,16 |
| Shadow/Highlight | 阴影/高光 | `ADBE ShadowHighlight` | 8,16 |
| Tint | 色调 | `ADBE Tint` | GPU,8,16,32 |
| Tritone | 三色调 | `ADBE Tritone` | GPU,8,16,32 |
| Vibrance | 自然饱和度 | `ADBE Vibrance` | 8,16 |
| Video Limiter | 视频限幅器 | `ADBE DigitalVideoLimiter` | GPU,8,16,32 |

## Distort

| 英文名 | 中文名 | matchName | 支持 |
|---|---|---|---|
| Bezier Warp | 贝塞尔曲线变形 | `ADBE BEZMESH` | 8,16 |
| Bulge | 凸出 | `ADBE Bulge` | 8,16 |
| CC Bend It | CC Bend It | `CC Bend It` | 8,16 |
| CC Bender | CC Bender | `CC Bender` | 8,16 |
| CC Blobbylize | CC Blobbylize | `CC Blobbylize` | 8,16 |
| CC Flo Motion | CC Flo Motion | `CC Flo Motion` | 8,16,32 |
| CC Griddler | CC Griddler | `CC Griddler` | 8,16,32 |
| CC Lens | CC Lens | `CC Lens` | 8,16,32 |
| CC Page Turn | CC Page Turn | `CC Page Turn` | 8,16 |
| CC Power Pin | CC Power Pin | `CC Power Pin` | 8,16,32 |
| CC Ripple Pulse | CC Ripple Pulse | `CC Ripple Pulse` | 8,16,32 |
| CC Slant | CC Slant | `CC Slant` | 8,16 |
| CC Smear | CC Smear | `CC Smear` | 8,16,32 |
| CC Split | CC Split | `CC Split` | 8,16 |
| CC Split 2 | CC Split 2 | `CC Split 2` | 8,16 |
| CC Tiler | CC Tiler | `CC Tiler` | 8,16,32 |
| Corner Pin | 边角定位 | `ADBE Corner Pin` | 8,16,32 |
| Detail-preserving Upscale | 保留细节放大 | `ADBE Upscale` | 8,16,32 |
| Displacement Map | 置换图 | `ADBE Displacement Map` | 8,16,32 |
| Liquify | 液化 | `ADBE LIQUIFY` | 8,16 |
| Magnify | 放大 | `ADBE Magnify` | 8 |
| Mesh Warp | 网格变形 | `ADBE MESH WARP` | 8,16 |
| Mirror | 镜像 | `ADBE Mirror` | 8,16 |
| Offset | 偏移 | `ADBE Offset` | GPU,8,16 |
| Optics Compensation | 光学补偿 | `ADBE Optics Compensation` | 8,16,32 |
| Polar Coordinates | 极坐标 | `ADBE Polar Coordinates` | 8,16,32 |
| Reshape | 改变形状 | `ADBE RESHAPE` | 8,16 |
| Ripple | 波纹 | `ADBE Ripple` | 8,16 |
| Rolling Shutter Repair | 果冻效应修复 | `ADBE Rolling Shutter` | 8,16,32 |
| Smear | 漩涡条纹 | `ADBE SCHMEAR` | 8,16 |
| Spherize | 球面化 | `ADBE Spherize` | 8,16 |
| Transform | 变换 | `ADBE Geometry2` | GPU,8,16,32 |
| Turbulent Displace | 湍流置换 | `ADBE Turbulent Displace` | 8,16,32 |
| Twirl | 旋转扭曲 | `ADBE Twirl` | 8,16,32 |
| Warp | 变形 | `ADBE WRPMESH` | 8,16 |
| Warp Stabilizer | 变形稳定器 | `ADBE SubspaceStabilizer` | 8,16,32 |
| Wave Warp | 波形变形 | `ADBE Wave Warp` | 8,16 |

## Expression Controls

| 英文名 | 中文名 | matchName | 支持 |
|---|---|---|---|
| 3D Point Control | 3D 点控制 | `ADBE Point3D Control` | — |
| Angle Control | 角度控制 | `ADBE Angle Control` | — |
| Checkbox Control | 复选框控制 | `ADBE Checkbox Control` | — |
| Color Control | 颜色控制 | `ADBE Color Control` | — |
| Dropdown Menu Control | 下拉菜单控件 | `ADBE Dropdown Control` | — |
| Layer Control | 图层控制 | `ADBE Layer Control` | — |
| Point Control | 点控制 | `ADBE Point Control` | — |
| Slider Control | 滑块控制 | `ADBE Slider Control` | — |

## Generate

| 英文名 | 中文名 | matchName | 支持 |
|---|---|---|---|
| 4-Color Gradient | 四色渐变 | `ADBE 4ColorGradient` | 8,16 |
| Advanced Lightning | 高级闪电 | `ADBE Lightning 2` | 8 |
| Audio Spectrum | 音频频谱 | `ADBE AudSpect` | 8,16,32 |
| Audio Waveform | 音频波形 | `ADBE AudWave` | 8,16,32 |
| Beam | 光束 | `ADBE Laser` | 8,16,32 |
| CC Glue Gun | CC Glue Gun | `CC Glue Gun` | 8,16,32 |
| CC Light Burst 2.5 | CC Light Burst 2.5 | `CC Light Burst 2.5` | 8,16,32 |
| CC Light Rays | CC Light Rays | `CC Light Rays` | 8,16,32 |
| CC Light Sweep | CC Light Sweep | `CC Light Sweep` | 8,16,32 |
| CC Threads | CC Threads | `CS Threads` | 8,16,32 |
| Cell Pattern | 单元格图案 | `ADBE Cell Pattern` | 8 |
| Checkerboard | 棋盘 | `ADBE Checkerboard` | 8 |
| Circle | 圆形 | `ADBE Circle` | 8 |
| Ellipse | 椭圆 | `ADBE ELLIPSE` | 8,16,32 |
| Eyedropper Fill | 吸管填充 | `ADBE Eyedropper Fill` | 8 |
| Fill | 填充 | `ADBE Fill` | GPU,8,16,32 |
| Fractal | 分形 | `ADBE Fractal` | 8,16 |
| Gradient Ramp | 梯度渐变 | `ADBE Ramp` | GPU,8,16,32 |
| Grid | 网格 | `ADBE Grid` | 8 |
| Lens Flare | 镜头光晕 | `ADBE Lens Flare` | 8 |
| Paint Bucket | 油漆桶 | `ADBE Paint Bucket` | 8 |
| Radio Waves | 无线电波 | `APC Radio Waves` | 8 |
| Scribble | 涂写 | `ADBE Scribble Fill` | 8 |
| Stroke | 描边 | `ADBE Stroke` | 8 |
| Vegas | 勾画 | `APC Vegas` | 8 |
| Write-on | 写入 | `ADBE Write-on` | 8 |

## Immersive Video

| 英文名 | 中文名 | matchName | 支持 |
|---|---|---|---|
| VR Blur | VR 模糊 | `Mettle SkyBox Blur` | GPU,8,16,32 |
| VR Chromatic Aberrations | VR 色差 | `Mettle SkyBox Chromatic Aberrat` | GPU,8,16,32 |
| VR Color Gradients | VR 颜色渐变 | `Mettle SkyBox Color Gradients` | GPU,8,16,32 |
| VR Converter | VR 转换器 | `Mettle SkyBox Converter` | GPU,8,16,32 |
| VR De-Noise | VR 降噪 | `Mettle SkyBox Denoise` | GPU,8,16,32 |
| VR Digital Glitch | VR 数字故障 | `Mettle SkyBox Digital Glitch` | GPU,8,16,32 |
| VR Fractal Noise | VR 分形杂色 | `Mettle SkyBox Fractal Noise` | GPU,8,16,32 |
| VR Glow | VR 发光 | `Mettle SkyBox Glow` | GPU,8,16,32 |
| VR Plane to Sphere | VR 平面到球面 | `Mettle SkyBox Project 2D` | GPU,8,16,32 |
| VR Rotate Sphere | VR 旋转球面 | `Mettle SkyBox Rotate Sphere` | GPU,8,16,32 |
| VR Sharpen | VR 锐化 | `Mettle SkyBox Sharpen` | GPU,8,16,32 |
| VR Sphere To Plane | VR 球面到平面 | `Mettle SkyBox Viewer` | GPU,8,16,32 |

## Keying

| 英文名 | 中文名 | matchName | 支持 |
|---|---|---|---|
| Advanced Spill Suppressor | Advanced Spill Suppressor | `ADBE Spill2` | 8,16,32 |
| CC Simple Wire Removal | CC Simple Wire Removal | `CC Simple Wire Removal` | 8,16,32 |
| Color Difference Key | 颜色差值键 | `ADBE Color Difference Key` | 8,16 |
| Color Range | 颜色范围 | `ADBE Color Range` | 8 |
| Difference Matte | 差值遮罩 | `ADBE Difference Matte2` | 8,16 |
| Extract | 提取 | `ADBE Extract` | 8,16 |
| Inner/Outer Key | 内部/外部键 | `ADBE ATG Extract` | 8,16 |
| Key Cleaner | Key Cleaner | `ADBE KeyCleaner` | 8,16,32 |
| Keylight (1.2) | Keylight (1.2) | `Keylight 906` | 8,16,32 |
| Linear Color Key | 线性颜色键 | `ADBE Linear Color Key2` | 8,16,32 |
| Unmult | Unmult | `ADBE Unmult` | — |

## Matte

| 英文名 | 中文名 | matchName | 支持 |
|---|---|---|---|
| Matte Choker | 遮罩阻塞工具 | `ADBE Matte Choker` | 8,16 |
| Refine Hard Matte | 调整实边遮罩 | `ADBE RefineRBMatte` | 8,16,32 |
| Refine Soft Matte | 调整柔和遮罩 | `ADBE RefineMatte2` | 8,16,32 |
| Simple Choker | 简单阻塞工具 | `ADBE Simple Choker` | 8,16,32 |

## Noise & Grain

| 英文名 | 中文名 | matchName | 支持 |
|---|---|---|---|
| Add Grain | 添加颗粒 | `VISINF Grain Implant` | 8,16 |
| Dust & Scratches | 蒙尘与划痕 | `ADBE Dust & Scratches` | 8,16 |
| Fractal Noise | 分形杂色 | `ADBE Fractal Noise` | GPU,8,16,32 |
| Match Grain | 匹配颗粒 | `VISINF Grain Duplication` | 8,16 |
| Median | 中间值 | `ADBE PS Median` | 8,16,32 |
| Median (Legacy) | 中间值（旧版） | `ADBE Median` | 8,16 |
| Noise | 杂色 | `ADBE Noise2` | GPU,8,16,32 |
| Noise Alpha | 杂色 Alpha | `ADBE Noise Alpha2` | 8 |
| Noise HLS | 杂色 HLS | `ADBE Noise HLS2` | 8 |
| Noise HLS Auto | 杂色 HLS 自动 | `ADBE Noise HLS Auto2` | 8 |
| Remove Grain | 移除颗粒 | `VISINF Grain Removal` | 8,16 |
| Turbulent Noise | 湍流杂色 | `ADBE AIF Perlin Noise 3D` | 8,16,32 |

## Obsolete

| 英文名 | 中文名 | matchName | 支持 |
|---|---|---|---|
| Basic 3D | 基本 3D | `ADBE Basic 3D` | 8 |
| Basic Text | 基本文字 | `ADBE Basic Text2` | 8 |
| Color Key | 颜色键 | `ADBE Color Key` | 8,16 |
| Gaussian Blur (Legacy) | 高斯模糊（旧版） | `ADBE Gaussian Blur` | 8,16,32 |
| Lightning | 闪光 | `ADBE Lightning` | 8 |
| Luma Key | 亮度键 | `ADBE Luma Key` | 8,16 |
| mocha shape | mocha shape | `ISL MochaShapeImporter` | 8,16,32 |
| Path Text | 路径文本 | `ADBE Path Text` | 8 |
| Reduce Interlace Flicker | 减少交错闪烁 | `ADBE Reduce Interlace Flicker` | 8,16,32 |
| Spill Suppressor | 溢出抑制 | `ADBE Spill Suppressor` | 8,16,32 |

## Perspective

| 英文名 | 中文名 | matchName | 支持 |
|---|---|---|---|
| 3D Camera Tracker | 3D 摄像机跟踪器 | `ADBE 3D Tracker` | 8,16,32 |
| 3D Glasses | 3D 眼镜 | `ADBE 3D Glasses2` | 8,16,32 |
| Bevel Alpha | 斜面 Alpha | `ADBE Bevel Alpha` | 8,16 |
| Bevel Edges | 边缘斜面 | `ADBE Bevel Edges` | 8 |
| CC Cylinder | CC Cylinder | `CC Cylinder` | 8,16 |
| CC Environment | CC Environment | `CC Environment` | 8,16,32 |
| CC Sphere | CC Sphere | `CC Sphere` | 8,16,32 |
| CC Spotlight | CC Spotlight | `CC Spotlight` | 8,16 |
| Drop Shadow | 投影 | `ADBE Drop Shadow` | GPU,8,16,32 |
| Radial Shadow | 径向阴影 | `ADBE Radial Shadow` | 8 |

## Simulation

| 英文名 | 中文名 | matchName | 支持 |
|---|---|---|---|
| Card Dance | 卡片动画 | `APC CardDanceCam` | 8 |
| Caustics | 焦散 | `APC Caustics` | 8 |
| CC Ball Action | CC Ball Action | `CC Ball Action` | 8,16,32 |
| CC Bubbles | CC Bubbles | `CC Bubbles` | 8,16,32 |
| CC Drizzle | CC Drizzle | `CC Drizzle` | 8,16,32 |
| CC Hair | CC Hair | `CC Hair` | 8,16 |
| CC Mr. Mercury | CC Mr. Mercury | `CC Mr. Mercury` | 8,16,32 |
| CC Particle Systems II | CC Particle Systems II | `CC Particle Systems II` | 8,16,32 |
| CC Particle World | CC Particle World | `CC Particle World` | 8,16 |
| CC Pixel Polly | CC Pixel Polly | `CC Pixel Polly` | 8,16 |
| CC Rainfall | CC Rainfall | `CSRainfall` | 8,16,32 |
| CC Scatterize | CC Scatterize | `CC Scatterize` | 8,16 |
| CC Snowfall | CC Snowfall | `CSSnowfall` | 8,16,32 |
| CC Star Burst | CC Star Burst | `CC Star Burst` | 8,16,32 |
| Foam | 泡沫 | `APC Foam` | 8 |
| Particle Playground | 粒子运动场 | `ADBE Playgnd` | 8 |
| Shatter | 碎片 | `APC Shatter` | 8 |
| Wave World | 波形环境 | `APC Wave World` | 8 |

## Stylize

| 英文名 | 中文名 | matchName | 支持 |
|---|---|---|---|
| Brush Strokes | 画笔描边 | `ADBE Brush Strokes` | 8 |
| Cartoon | 卡通 | `ADBE Cartoonify` | 8,16,32 |
| CC Block Load | CC Block Load | `CS BlockLoad` | 8,16,32 |
| CC Burn Film | CC Burn Film | `CC Burn Film` | 8,16,32 |
| CC Glass | CC Glass | `CC Glass` | 8,16 |
| CC HexTile | CC HexTile | `CS HexTile` | 8,16,32 |
| CC Kaleida | CC Kaleida | `CC Kaleida` | 8,16,32 |
| CC Mr. Smoothie | CC Mr. Smoothie | `CC Mr. Smoothie` | 8,16 |
| CC Plastic | CC Plastic | `CC Plastic` | 8,16 |
| CC RepeTile | CC RepeTile | `CC RepeTile` | 8,16,32 |
| CC Threshold | CC Threshold | `CC Threshold` | 8,16,32 |
| CC Threshold RGB | CC Threshold RGB | `CC Threshold RGB` | 8,16,32 |
| CC Vignette | CC Vignette | `CS Vignette` | 8,16,32 |
| Color Emboss | 彩色浮雕 | `ADBE Color Emboss` | 8,16 |
| Emboss | 浮雕 | `ADBE Emboss` | 8,16 |
| Find Edges | 查找边缘 | `ADBE Find Edges` | GPU,8 |
| Glow | 发光 | `ADBE Glo2` | GPU,8,16,32 |
| Mosaic | 马赛克 | `ADBE Mosaic` | 8,16 |
| Motion Tile | 动态拼贴 | `ADBE Tile` | 8 |
| Posterize | 色调分离 | `ADBE Posterize` | 8,16,32 |
| Roughen Edges | 毛边 | `ADBE Roughen Edges` | GPU,8,16,32 |
| Scatter | 散布 | `ADBE Scatter` | 8,16 |
| Strobe Light | 闪光灯 | `ADBE Strobe` | 8 |
| Texturize | 纹理化 | `ADBE Texturize` | 8 |
| Threshold | 阈值 | `ADBE Threshold2` | 8,16,32 |

## Text

| 英文名 | 中文名 | matchName | 支持 |
|---|---|---|---|
| Numbers | 编号 | `ADBE Numbers2` | 8 |
| Timecode | 时间码 | `ADBE Timecode` | 8 |

## Time

| 英文名 | 中文名 | matchName | 支持 |
|---|---|---|---|
| CC Force Motion Blur | CC Force Motion Blur | `CC Force Motion Blur` | 8,16,32 |
| CC Wide Time | CC Wide Time | `CC Wide Time` | 8,16,32 |
| Echo | 残影 | `ADBE Echo` | 8,16,32 |
| Pixel Motion Blur | 像素运动模糊 | `ADBE OFMotionBlur` | 8,16,32 |
| Posterize Time | 抽帧 | `ADBE Posterize Time` | 8,16,32 |
| Time Difference | 时差 | `ADBE Difference` | 8 |
| Time Displacement | 时间置换 | `ADBE Time Displacement` | 8,16 |
| Timewarp | 时间扭曲 | `ADBE Timewarp` | 8,16,32 |

## Transition

| 英文名 | 中文名 | matchName | 支持 |
|---|---|---|---|
| Block Dissolve | 块溶解 | `ADBE Block Dissolve` | 8,16 |
| Card Wipe | 卡片擦除 | `APC CardWipeCam` | 8 |
| CC Glass Wipe | CC Glass Wipe | `CC Glass Wipe` | 8,16 |
| CC Grid Wipe | CC Grid Wipe | `CC Grid Wipe` | 8,16,32 |
| CC Image Wipe | CC Image Wipe | `CC Image Wipe` | 8,16 |
| CC Jaws | CC Jaws | `CC Jaws` | 8,16,32 |
| CC Light Wipe | CC Light Wipe | `CC Light Wipe` | 8,16 |
| CC Line Sweep | CC Line Sweep | `CS LineSweep` | 8,16,32 |
| CC Radial ScaleWipe | CC Radial ScaleWipe | `CC Radial ScaleWipe` | 8,16 |
| CC Scale Wipe | CC Scale Wipe | `CC Scale Wipe` | 8,16,32 |
| CC Twister | CC Twister | `CC Twister` | 8,16 |
| CC WarpoMatic | CC WarpoMatic | `CC WarpoMatic` | 8,16 |
| Gradient Wipe | 渐变擦除 | `ADBE Gradient Wipe` | 8,16 |
| Iris Wipe | 光圈擦除 | `ADBE IRIS_WIPE` | 8,16,32 |
| Linear Wipe | 线性擦除 | `ADBE Linear Wipe` | GPU,8,16,32 |
| Radial Wipe | 径向擦除 | `ADBE Radial Wipe` | 8,16,32 |
| Venetian Blinds | 百叶窗 | `ADBE Venetian Blinds` | GPU,8,16,32 |

## Utility

| 英文名 | 中文名 | matchName | 支持 |
|---|---|---|---|
| Apply Color LUT | 应用颜色 LUT | `ADBE Apply Color LUT2` | 8,16,32 |
| CC Overbrights | CC Overbrights | `CC Overbrights` | 8,16,32 |
| Cineon Converter | Cineon 转换器 | `ADBE Cineon Converter2` | 8,16,32 |
| Color Profile Converter | 颜色配置文件转换器 | `ADBE ProfileToProfile` | 8,16,32 |
| Grow Bounds | 范围扩散 | `ADBE GROW BOUNDS` | 8,16,32 |
| HDR Compander | HDR 压缩扩展器 | `ADBE Compander` | 8,16,32 |
| HDR Highlight Compression | HDR 高光压缩 | `ADBE HDR ToneMap` | 8,16,32 |

