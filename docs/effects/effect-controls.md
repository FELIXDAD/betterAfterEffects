# 效果控件和 AE 的差异

由 `tools/ae/reference/compare_effect_controls.py` 生成：AE 26.2 的效果属性树（脚本导出）对照 BAE 的效果定义。按参数 id 对照。AE 的脚本看不到组在面板里默认展开还是折叠，也看不到自定义控件的样子，这两项对照截图。

## 现状

AE 效果菜单里的 294 个效果（应用时会弹框的 Apply Color LUT、Numbers 等没有导出），BAE 没有的 9 个，有差异的 25 个。

| 项 | 参数个数 | 效果个数 |
|---|---:|---:|
| 缺参数 | 0 | 0 |
| 多参数 | 0 | 0 |
| 顺序 | 0 | 0 |
| 类型 | 12 | 6 |
| 默认值 | 5 | 3 |
| 范围 | 0 | 0 |
| 菜单项 | 2 | 1 |
| 英文名 | 21 | 18 |
| 中文名 | 0 | 0 |
| 中文菜单项 | 0 | 0 |

## 汇总

| 类别 | 效果 | matchName | 缺参数 | 多参数 | 顺序 | 类型 | 默认值 | 范围 | 菜单项 | 英文名 | 中文名 | 中文菜单项 |
|---|---|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| 3D Channel | 3D Channel Extract | `ADBE AUX CHANNEL EXTRACT` |  |  |  |  |  |  |  | 1 |  |  |
| 3D Channel | Cryptomatte | `Cryptomatte` |  |  |  |  |  |  |  |  |  |  |
| 3D Channel | Depth Matte | `ADBE DEPTH MATTE` |  |  |  |  |  |  |  |  |  |  |
| 3D Channel | Depth of Field | `ADBE DEPTH FIELD` |  |  |  |  |  |  |  |  |  |  |
| 3D Channel | EXtractoR | `EXtractoR` |  |  |  |  |  |  |  |  |  |  |
| 3D Channel | Fog 3D | `ADBE FOG_3D` |  |  |  |  |  |  |  |  |  |  |
| 3D Channel | ID Matte | `ADBE ID MATTE` |  |  |  |  |  |  |  |  |  |  |
| 3D Channel | IDentifier | `IDentifier` |  |  |  |  |  |  |  |  |  |  |
| Audio | Backwards | `ADBE Aud Reverse` |  |  |  |  |  |  |  |  |  |  |
| Audio | Bass & Treble | `ADBE Aud BT` |  |  |  |  |  |  |  |  |  |  |
| Audio | Compressor | `ADBE Aud Compressor` |  |  |  |  |  |  |  |  |  |  |
| Audio | Delay | `ADBE Aud Delay` |  |  |  |  |  |  |  |  |  |  |
| Audio | Distortion | `ADBE Aud Distortion` |  |  |  |  |  |  |  |  |  |  |
| Audio | Flange & Chorus | `ADBE Aud_Flange` |  |  |  |  |  |  |  | 1 |  |  |
| Audio | Gate | `ADBE Aud Gate` |  |  |  |  |  |  |  |  |  |  |
| Audio | High-Low Pass | `ADBE Aud HiLo` |  |  |  |  |  |  |  |  |  |  |
| Audio | Modulator | `ADBE Aud Modulator` |  |  |  |  |  |  |  |  |  |  |
| Audio | Parametric EQ | `ADBE Param EQ` |  |  |  |  |  |  |  |  |  |  |
| Audio | Reverb | `ADBE Aud Reverb` |  |  |  |  |  |  |  |  |  |  |
| Audio | Stereo Mixer | `ADBE Aud Stereo Mixer` |  |  |  |  |  |  |  |  |  |  |
| Audio | Tone | `ADBE Aud Tone` |  |  |  |  |  |  |  |  |  |  |
| Blur & Sharpen | Bilateral Blur | `ADBE Bilateral` |  |  |  |  |  |  |  |  |  |  |
| Blur & Sharpen | CC Cross Blur | `CS CrossBlur` |  |  |  |  |  |  |  |  |  |  |
| Blur & Sharpen | CC Radial Blur | `CC Radial Blur` |  |  |  |  |  |  |  |  |  |  |
| Blur & Sharpen | CC Radial Fast Blur | `CC Radial Fast Blur` |  |  |  |  |  |  |  |  |  |  |
| Blur & Sharpen | CC Vector Blur | `CC Vector Blur` |  |  |  |  |  |  |  |  |  |  |
| Blur & Sharpen | Camera Lens Blur | `ADBE Camera Lens Blur` |  |  |  |  |  |  |  | 1 |  |  |
| Blur & Sharpen | Camera-Shake Deblur | `ADBE CameraShakeDeblur` | BAE 没有 | | | | | | | | | |
| Blur & Sharpen | Channel Blur | `ADBE Channel Blur` |  |  |  |  |  |  |  | 1 |  |  |
| Blur & Sharpen | Compound Blur | `ADBE Compound Blur` |  |  |  |  |  |  |  |  |  |  |
| Blur & Sharpen | Directional Blur | `ADBE Motion Blur` |  |  |  |  |  |  |  |  |  |  |
| Blur & Sharpen | Fast Box Blur | `ADBE Box Blur2` |  |  |  |  |  |  |  |  |  |  |
| Blur & Sharpen | Gaussian Blur | `ADBE Gaussian Blur 2` |  |  |  |  |  |  |  |  |  |  |
| Blur & Sharpen | Radial Blur | `ADBE Radial Blur` |  |  |  | 1 |  |  |  |  |  |  |
| Blur & Sharpen | Sharpen | `ADBE Sharpen` |  |  |  |  |  |  |  |  |  |  |
| Blur & Sharpen | Smart Blur | `ADBE Smart Blur` |  |  |  |  |  |  |  |  |  |  |
| Blur & Sharpen | Unsharp Mask | `ADBE Unsharp Mask2` |  |  |  |  |  |  |  |  |  |  |
| Boris FX Mocha | Mocha AE | `mochaAECC` | BAE 没有 | | | | | | | | | |
| Channel | Arithmetic | `ADBE Arithmetic` |  |  |  |  |  |  |  | 1 |  |  |
| Channel | Blend | `ADBE Blend` |  |  |  |  |  |  |  |  |  |  |
| Channel | CC Composite | `CS Composite` |  |  |  |  |  |  |  |  |  |  |
| Channel | Calculations | `ADBE Calculations` |  |  |  |  |  |  |  |  |  |  |
| Channel | Channel Combiner | `ADBE Channel Combiner` |  |  |  |  |  |  |  | 1 |  |  |
| Channel | Compound Arithmetic | `ADBE Compound Arithmetic` |  |  |  |  |  |  |  |  |  |  |
| Channel | Invert | `ADBE Invert` |  |  |  |  |  |  |  |  |  |  |
| Channel | Minimax | `ADBE Minimax` |  |  |  |  |  |  |  |  |  |  |
| Channel | Remove Color Matting | `ADBE Remove Color Matting` |  |  |  |  |  |  |  | 1 |  |  |
| Channel | Set Channels | `ADBE Set Channels` |  |  |  |  |  |  |  |  |  |  |
| Channel | Set Matte | `ADBE Set Matte3` |  |  |  |  |  |  |  |  |  |  |
| Channel | Shift Channels | `ADBE Shift Channels` |  |  |  |  |  |  |  |  |  |  |
| Channel | Solid Composite | `ADBE Solid Composite` |  |  |  |  |  |  |  |  |  |  |
| Color Correction | Auto Color | `ADBE AutoColor` |  |  |  |  |  |  |  |  |  |  |
| Color Correction | Auto Contrast | `ADBE AutoContrast` |  |  |  |  |  |  |  |  |  |  |
| Color Correction | Auto Levels | `ADBE AutoLevels` |  |  |  |  |  |  |  |  |  |  |
| Color Correction | Black & White | `ADBE Black&White` |  |  |  |  |  |  |  |  |  |  |
| Color Correction | Brightness & Contrast | `ADBE Brightness & Contrast 2` |  |  |  |  |  |  |  |  |  |  |
| Color Correction | Broadcast Colors | `ADBE Broadcast Colors` |  |  |  |  |  |  |  |  |  |  |
| Color Correction | CC Color Neutralizer | `CS Color Neutralizer` |  |  |  |  |  |  |  |  |  |  |
| Color Correction | CC Color Offset | `CC Color Offset` |  |  |  |  |  |  |  |  |  |  |
| Color Correction | CC Kernel | `CS Kernel` |  |  |  |  |  |  |  |  |  |  |
| Color Correction | CC Toner | `CC Toner` |  |  |  |  |  |  |  |  |  |  |
| Color Correction | Change Color | `ADBE Change Color` |  |  |  |  |  |  |  |  |  |  |
| Color Correction | Change to Color | `ADBE Change To Color` |  |  |  |  |  |  |  |  |  |  |
| Color Correction | Channel Mixer | `ADBE CHANNEL MIXER` |  |  |  |  |  |  |  |  |  |  |
| Color Correction | Color Balance | `ADBE Color Balance 2` |  |  |  |  |  |  |  |  |  |  |
| Color Correction | Color Balance (HLS) | `ADBE Color Balance (HLS)` |  |  |  |  |  |  |  |  |  |  |
| Color Correction | Color Link | `ADBE Color Link` |  |  |  |  |  |  |  |  |  |  |
| Color Correction | Color Stabilizer | `ADBE Deflicker` |  |  |  |  |  |  |  |  |  |  |
| Color Correction | Colorama | `APC Colorama` |  |  |  |  |  |  |  |  |  |  |
| Color Correction | Curves | `ADBE CurvesCustom` |  |  |  |  |  |  |  |  |  |  |
| Color Correction | Equalize | `ADBE Equalize` |  |  |  |  |  |  |  |  |  |  |
| Color Correction | Exposure | `ADBE Exposure2` |  |  |  |  |  |  |  |  |  |  |
| Color Correction | Gamma/Pedestal/Gain | `ADBE Gamma/Pedestal/Gain2` |  |  |  |  |  |  |  |  |  |  |
| Color Correction | Hue/Saturation | `ADBE HUE SATURATION` |  |  |  |  |  |  |  |  |  |  |
| Color Correction | Leave Color | `ADBE Leave Color` |  |  |  |  |  |  |  |  |  |  |
| Color Correction | Levels | `ADBE Easy Levels2` |  |  |  |  |  |  |  |  |  |  |
| Color Correction | Levels (Individual Controls) | `ADBE Pro Levels2` |  |  |  |  |  |  |  |  |  |  |
| Color Correction | Lumetri Color | `ADBE Lumetri` |  |  |  |  |  |  |  |  |  |  |
| Color Correction | OCIO CDL Transform | `ADBE OCIO CDL Transform` |  |  |  |  |  |  |  | 1 |  |  |
| Color Correction | OCIO Color Space Transform | `ADBE OCIO Color Space Transform` |  |  |  |  | 2 |  |  | 1 |  |  |
| Color Correction | OCIO Display Transform | `ADBE OCIO Display Transform` |  |  |  |  | 1 |  |  | 2 |  |  |
| Color Correction | OCIO File Transform | `ADBE OCIO FILE Transform` |  |  |  |  |  |  |  | 1 |  |  |
| Color Correction | OCIO Look Transform | `ADBE OCIO Look Transform` |  |  |  |  | 2 |  |  | 2 |  |  |
| Color Correction | PS Arbitrary Map | `ADBE PS Arbitrary Map` | BAE 没有 | | | | | | | | | |
| Color Correction | Photo Filter | `ADBE PhotoFilterPS` |  |  |  |  |  |  |  |  |  |  |
| Color Correction | Selective Color | `ADBE SelectiveColor` |  |  |  |  |  |  |  |  |  |  |
| Color Correction | Shadow/Highlight | `ADBE ShadowHighlight` |  |  |  |  |  |  |  |  |  |  |
| Color Correction | Tint | `ADBE Tint` |  |  |  | 1 |  |  |  |  |  |  |
| Color Correction | Tritone | `ADBE Tritone` |  |  |  |  |  |  |  |  |  |  |
| Color Correction | Vibrance | `ADBE Vibrance` |  |  |  |  |  |  |  |  |  |  |
| Color Correction | Video Limiter | `ADBE DigitalVideoLimiter` |  |  |  |  |  |  |  |  |  |  |
| Distort | Bezier Warp | `ADBE BEZMESH` |  |  |  |  |  |  |  |  |  |  |
| Distort | Bulge | `ADBE Bulge` |  |  |  |  |  |  |  |  |  |  |
| Distort | CC Bend It | `CC Bend It` |  |  |  |  |  |  |  |  |  |  |
| Distort | CC Bender | `CC Bender` |  |  |  |  |  |  |  |  |  |  |
| Distort | CC Blobbylize | `CC Blobbylize` |  |  |  |  |  |  |  |  |  |  |
| Distort | CC Flo Motion | `CC Flo Motion` |  |  |  |  |  |  |  |  |  |  |
| Distort | CC Griddler | `CC Griddler` |  |  |  |  |  |  |  |  |  |  |
| Distort | CC Lens | `CC Lens` |  |  |  |  |  |  |  |  |  |  |
| Distort | CC Page Turn | `CC Page Turn` |  |  |  |  |  |  |  |  |  |  |
| Distort | CC Power Pin | `CC Power Pin` |  |  |  |  |  |  |  |  |  |  |
| Distort | CC Ripple Pulse | `CC Ripple Pulse` |  |  |  |  |  |  |  |  |  |  |
| Distort | CC Slant | `CC Slant` |  |  |  |  |  |  |  |  |  |  |
| Distort | CC Smear | `CC Smear` |  |  |  |  |  |  |  |  |  |  |
| Distort | CC Split | `CC Split` |  |  |  |  |  |  |  |  |  |  |
| Distort | CC Split 2 | `CC Split 2` |  |  |  |  |  |  |  |  |  |  |
| Distort | CC Tiler | `CC Tiler` |  |  |  |  |  |  |  |  |  |  |
| Distort | Corner Pin | `ADBE Corner Pin` |  |  |  |  |  |  |  |  |  |  |
| Distort | Detail-preserving Upscale | `ADBE Upscale` |  |  |  | 2 |  |  |  |  |  |  |
| Distort | Displacement Map | `ADBE Displacement Map` |  |  |  |  |  |  |  |  |  |  |
| Distort | Liquify | `ADBE LIQUIFY` |  |  |  |  |  |  |  |  |  |  |
| Distort | Magnify | `ADBE Magnify` |  |  |  |  |  |  |  |  |  |  |
| Distort | Mesh Warp | `ADBE MESH WARP` |  |  |  |  |  |  |  |  |  |  |
| Distort | Mirror | `ADBE Mirror` |  |  |  |  |  |  |  |  |  |  |
| Distort | Offset | `ADBE Offset` |  |  |  |  |  |  |  |  |  |  |
| Distort | Optics Compensation | `ADBE Optics Compensation` |  |  |  |  |  |  |  |  |  |  |
| Distort | Polar Coordinates | `ADBE Polar Coordinates` |  |  |  |  |  |  |  |  |  |  |
| Distort | Reshape | `ADBE RESHAPE` | BAE 没有 | | | | | | | | | |
| Distort | Ripple | `ADBE Ripple` |  |  |  |  |  |  |  |  |  |  |
| Distort | Rolling Shutter Repair | `ADBE Rolling Shutter` |  |  |  |  |  |  |  |  |  |  |
| Distort | Smear | `ADBE SCHMEAR` | BAE 没有 | | | | | | | | | |
| Distort | Spherize | `ADBE Spherize` |  |  |  |  |  |  |  |  |  |  |
| Distort | Transform | `ADBE Geometry2` |  |  |  |  |  |  |  |  |  |  |
| Distort | Turbulent Displace | `ADBE Turbulent Displace` |  |  |  |  |  |  |  |  |  |  |
| Distort | Twirl | `ADBE Twirl` |  |  |  |  |  |  |  |  |  |  |
| Distort | Warp | `ADBE WRPMESH` |  |  |  |  |  |  |  |  |  |  |
| Distort | Warp Stabilizer | `ADBE SubspaceStabilizer` |  |  |  | 2 |  |  |  |  |  |  |
| Distort | Wave Warp | `ADBE Wave Warp` |  |  |  |  |  |  |  |  |  |  |
| Expression Controls | 3D Point Control | `ADBE Point3D Control` |  |  |  |  |  |  |  |  |  |  |
| Expression Controls | Angle Control | `ADBE Angle Control` |  |  |  |  |  |  |  |  |  |  |
| Expression Controls | Checkbox Control | `ADBE Checkbox Control` |  |  |  |  |  |  |  |  |  |  |
| Expression Controls | Color Control | `ADBE Color Control` |  |  |  |  |  |  |  |  |  |  |
| Expression Controls | Dropdown Menu Control | `ADBE Dropdown Control` |  |  |  |  |  |  |  |  |  |  |
| Expression Controls | Layer Control | `ADBE Layer Control` |  |  |  |  |  |  |  |  |  |  |
| Expression Controls | Point Control | `ADBE Point Control` |  |  |  |  |  |  |  |  |  |  |
| Expression Controls | Slider Control | `ADBE Slider Control` |  |  |  |  |  |  |  |  |  |  |
| Generate | 4-Color Gradient | `ADBE 4ColorGradient` |  |  |  |  |  |  |  |  |  |  |
| Generate | Advanced Lightning | `ADBE Lightning 2` |  |  |  |  |  |  |  | 2 |  |  |
| Generate | Audio Spectrum | `ADBE AudSpect` |  |  |  |  |  |  |  |  |  |  |
| Generate | Audio Waveform | `ADBE AudWave` |  |  |  |  |  |  |  |  |  |  |
| Generate | Beam | `ADBE Laser` |  |  |  |  |  |  |  |  |  |  |
| Generate | CC Glue Gun | `CC Glue Gun` |  |  |  |  |  |  |  |  |  |  |
| Generate | CC Light Burst 2.5 | `CC Light Burst 2.5` |  |  |  |  |  |  |  |  |  |  |
| Generate | CC Light Rays | `CC Light Rays` |  |  |  |  |  |  |  |  |  |  |
| Generate | CC Light Sweep | `CC Light Sweep` |  |  |  |  |  |  |  |  |  |  |
| Generate | CC Threads | `CS Threads` |  |  |  |  |  |  |  |  |  |  |
| Generate | Cell Pattern | `ADBE Cell Pattern` |  |  |  |  |  |  |  |  |  |  |
| Generate | Checkerboard | `ADBE Checkerboard` |  |  |  |  |  |  |  |  |  |  |
| Generate | Circle | `ADBE Circle` |  |  |  |  |  |  |  |  |  |  |
| Generate | Ellipse | `ADBE ELLIPSE` |  |  |  |  |  |  |  |  |  |  |
| Generate | Eyedropper Fill | `ADBE Eyedropper Fill` |  |  |  |  |  |  |  |  |  |  |
| Generate | Fill | `ADBE Fill` |  |  |  |  |  |  |  |  |  |  |
| Generate | Fractal | `ADBE Fractal` |  |  |  |  |  |  |  |  |  |  |
| Generate | Gradient Ramp | `ADBE Ramp` |  |  |  | 1 |  |  |  |  |  |  |
| Generate | Grid | `ADBE Grid` |  |  |  |  |  |  |  |  |  |  |
| Generate | Lens Flare | `ADBE Lens Flare` |  |  |  |  |  |  |  |  |  |  |
| Generate | Paint Bucket | `ADBE Paint Bucket` |  |  |  |  |  |  |  |  |  |  |
| Generate | Radio Waves | `APC Radio Waves` |  |  |  |  |  |  |  |  |  |  |
| Generate | Scribble | `ADBE Scribble Fill` |  |  |  |  |  |  |  |  |  |  |
| Generate | Stroke | `ADBE Stroke` |  |  |  |  |  |  |  |  |  |  |
| Generate | Vegas | `APC Vegas` |  |  |  |  |  |  |  |  |  |  |
| Generate | Write-on | `ADBE Write-on` |  |  |  |  |  |  |  |  |  |  |
| Immersive Video | VR Blur | `Mettle SkyBox Blur` |  |  |  |  |  |  |  |  |  |  |
| Immersive Video | VR Chromatic Aberrations | `Mettle SkyBox Chromatic Aberrat` |  |  |  |  |  |  |  | 1 |  |  |
| Immersive Video | VR Color Gradients | `Mettle SkyBox Color Gradients` |  |  |  |  |  |  |  |  |  |  |
| Immersive Video | VR Converter | `Mettle SkyBox Converter` |  |  |  |  |  |  |  |  |  |  |
| Immersive Video | VR De-Noise | `Mettle SkyBox Denoise` |  |  |  |  |  |  |  |  |  |  |
| Immersive Video | VR Digital Glitch | `Mettle SkyBox Digital Glitch` |  |  |  |  |  |  |  |  |  |  |
| Immersive Video | VR Fractal Noise | `Mettle SkyBox Fractal Noise` |  |  |  |  |  |  |  |  |  |  |
| Immersive Video | VR Glow | `Mettle SkyBox Glow` |  |  |  |  |  |  |  |  |  |  |
| Immersive Video | VR Plane to Sphere | `Mettle SkyBox Project 2D` |  |  |  |  |  |  |  |  |  |  |
| Immersive Video | VR Rotate Sphere | `Mettle SkyBox Rotate Sphere` |  |  |  |  |  |  |  |  |  |  |
| Immersive Video | VR Sharpen | `Mettle SkyBox Sharpen` |  |  |  |  |  |  |  |  |  |  |
| Immersive Video | VR Sphere To Plane | `Mettle SkyBox Viewer` |  |  |  |  |  |  |  |  |  |  |
| Keying | Advanced Spill Suppressor | `ADBE Spill2` |  |  |  |  |  |  |  |  |  |  |
| Keying | CC Simple Wire Removal | `CC Simple Wire Removal` |  |  |  |  |  |  |  |  |  |  |
| Keying | Color Difference Key | `ADBE Color Difference Key` |  |  |  |  |  |  |  |  |  |  |
| Keying | Color Range | `ADBE Color Range` |  |  |  |  |  |  |  |  |  |  |
| Keying | Difference Matte | `ADBE Difference Matte2` |  |  |  |  |  |  |  |  |  |  |
| Keying | Extract | `ADBE Extract` |  |  |  |  |  |  |  |  |  |  |
| Keying | Inner/Outer Key | `ADBE ATG Extract` | BAE 没有 | | | | | | | | | |
| Keying | Key Cleaner | `ADBE KeyCleaner` |  |  |  |  |  |  |  |  |  |  |
| Keying | Keylight (1.2) | `Keylight 906` |  |  |  |  |  |  |  |  |  |  |
| Keying | Linear Color Key | `ADBE Linear Color Key2` |  |  |  |  |  |  |  |  |  |  |
| Keying | Unmult | `ADBE Unmult` |  |  |  |  |  |  |  | 1 |  |  |
| Matte | Matte Choker | `ADBE Matte Choker` |  |  |  |  |  |  |  |  |  |  |
| Matte | Refine Hard Matte | `ADBE RefineRBMatte` |  |  |  |  |  |  |  |  |  |  |
| Matte | Refine Soft Matte | `ADBE RefineMatte2` |  |  |  |  |  |  |  |  |  |  |
| Matte | Simple Choker | `ADBE Simple Choker` |  |  |  |  |  |  |  |  |  |  |
| Noise & Grain | Add Grain | `VISINF Grain Implant` |  |  |  |  |  |  |  |  |  |  |
| Noise & Grain | Dust & Scratches | `ADBE Dust & Scratches` |  |  |  |  |  |  |  | 1 |  |  |
| Noise & Grain | Fractal Noise | `ADBE Fractal Noise` |  |  |  |  |  |  |  |  |  |  |
| Noise & Grain | Match Grain | `VISINF Grain Duplication` |  |  |  |  |  |  |  | 1 |  |  |
| Noise & Grain | Median | `ADBE PS Median` |  |  |  |  |  |  |  |  |  |  |
| Noise & Grain | Median (Legacy) | `ADBE Median` |  |  |  |  |  |  |  |  |  |  |
| Noise & Grain | Noise | `ADBE Noise2` |  |  |  |  |  |  |  |  |  |  |
| Noise & Grain | Noise Alpha | `ADBE Noise Alpha2` |  |  |  |  |  |  |  |  |  |  |
| Noise & Grain | Noise HLS | `ADBE Noise HLS2` |  |  |  |  |  |  |  |  |  |  |
| Noise & Grain | Noise HLS Auto | `ADBE Noise HLS Auto2` |  |  |  |  |  |  |  |  |  |  |
| Noise & Grain | Remove Grain | `VISINF Grain Removal` |  |  |  |  |  |  |  |  |  |  |
| Noise & Grain | Turbulent Noise | `ADBE AIF Perlin Noise 3D` |  |  |  |  |  |  |  |  |  |  |
| Obsolete | Basic 3D | `ADBE Basic 3D` |  |  |  |  |  |  |  |  |  |  |
| Obsolete | Color Key | `ADBE Color Key` |  |  |  |  |  |  |  |  |  |  |
| Obsolete | Gaussian Blur (Legacy) | `ADBE Gaussian Blur` |  |  |  |  |  |  |  |  |  |  |
| Obsolete | Lightning | `ADBE Lightning` |  |  |  |  |  |  |  | 1 |  |  |
| Obsolete | Luma Key | `ADBE Luma Key` |  |  |  |  |  |  |  |  |  |  |
| Obsolete | Reduce Interlace Flicker | `ADBE Reduce Interlace Flicker` |  |  |  |  |  |  |  |  |  |  |
| Obsolete | Spill Suppressor | `ADBE Spill Suppressor` |  |  |  |  |  |  |  |  |  |  |
| Obsolete | mocha shape | `ISL MochaShapeImporter` | BAE 没有 | | | | | | | | | |
| Perspective | 3D Camera Tracker | `ADBE 3D Tracker` |  |  |  | 5 |  |  |  |  |  |  |
| Perspective | 3D Glasses | `ADBE 3D Glasses2` |  |  |  |  |  |  |  |  |  |  |
| Perspective | Bevel Alpha | `ADBE Bevel Alpha` |  |  |  |  |  |  |  |  |  |  |
| Perspective | Bevel Edges | `ADBE Bevel Edges` |  |  |  |  |  |  |  |  |  |  |
| Perspective | CC Cylinder | `CC Cylinder` |  |  |  |  |  |  |  |  |  |  |
| Perspective | CC Environment | `CC Environment` |  |  |  |  |  |  |  |  |  |  |
| Perspective | CC Sphere | `CC Sphere` |  |  |  |  |  |  |  |  |  |  |
| Perspective | CC Spotlight | `CC Spotlight` |  |  |  |  |  |  |  |  |  |  |
| Perspective | Drop Shadow | `ADBE Drop Shadow` |  |  |  |  |  |  |  |  |  |  |
| Perspective | Radial Shadow | `ADBE Radial Shadow` |  |  |  |  |  |  |  |  |  |  |
| Simulation | CC Ball Action | `CC Ball Action` |  |  |  |  |  |  |  |  |  |  |
| Simulation | CC Bubbles | `CC Bubbles` |  |  |  |  |  |  |  |  |  |  |
| Simulation | CC Drizzle | `CC Drizzle` |  |  |  |  |  |  |  |  |  |  |
| Simulation | CC Hair | `CC Hair` |  |  |  |  |  |  |  |  |  |  |
| Simulation | CC Mr. Mercury | `CC Mr. Mercury` |  |  |  |  |  |  |  |  |  |  |
| Simulation | CC Particle Systems II | `CC Particle Systems II` |  |  |  |  |  |  |  |  |  |  |
| Simulation | CC Particle World | `CC Particle World` |  |  |  |  |  |  |  |  |  |  |
| Simulation | CC Pixel Polly | `CC Pixel Polly` |  |  |  |  |  |  |  |  |  |  |
| Simulation | CC Rainfall | `CSRainfall` |  |  |  |  |  |  |  |  |  |  |
| Simulation | CC Scatterize | `CC Scatterize` |  |  |  |  |  |  |  |  |  |  |
| Simulation | CC Snowfall | `CSSnowfall` |  |  |  |  |  |  |  |  |  |  |
| Simulation | CC Star Burst | `CC Star Burst` |  |  |  |  |  |  |  |  |  |  |
| Simulation | Card Dance | `APC CardDanceCam` |  |  |  |  |  |  |  |  |  |  |
| Simulation | Caustics | `APC Caustics` |  |  |  |  |  |  |  |  |  |  |
| Simulation | Foam | `APC Foam` |  |  |  |  |  |  |  |  |  |  |
| Simulation | Particle Playground | `ADBE Playgnd` |  |  |  |  |  |  |  |  |  |  |
| Simulation | Shatter | `APC Shatter` |  |  |  |  |  |  |  |  |  |  |
| Simulation | Wave World | `APC Wave World` |  |  |  |  |  |  |  |  |  |  |
| Stylize | Brush Strokes | `ADBE Brush Strokes` |  |  |  |  |  |  |  |  |  |  |
| Stylize | CC Block Load | `CS BlockLoad` |  |  |  |  |  |  |  |  |  |  |
| Stylize | CC Burn Film | `CC Burn Film` |  |  |  |  |  |  |  |  |  |  |
| Stylize | CC Glass | `CC Glass` |  |  |  |  |  |  |  |  |  |  |
| Stylize | CC HexTile | `CS HexTile` |  |  |  |  |  |  |  |  |  |  |
| Stylize | CC Kaleida | `CC Kaleida` |  |  |  |  |  |  |  |  |  |  |
| Stylize | CC Mr. Smoothie | `CC Mr. Smoothie` |  |  |  |  |  |  |  |  |  |  |
| Stylize | CC Plastic | `CC Plastic` |  |  |  |  |  |  |  |  |  |  |
| Stylize | CC RepeTile | `CC RepeTile` |  |  |  |  |  |  |  |  |  |  |
| Stylize | CC Threshold | `CC Threshold` |  |  |  |  |  |  |  |  |  |  |
| Stylize | CC Threshold RGB | `CC Threshold RGB` |  |  |  |  |  |  |  |  |  |  |
| Stylize | CC Vignette | `CS Vignette` |  |  |  |  |  |  |  |  |  |  |
| Stylize | Cartoon | `ADBE Cartoonify` |  |  |  |  |  |  |  |  |  |  |
| Stylize | Color Emboss | `ADBE Color Emboss` |  |  |  |  |  |  |  |  |  |  |
| Stylize | Emboss | `ADBE Emboss` |  |  |  |  |  |  |  |  |  |  |
| Stylize | Find Edges | `ADBE Find Edges` |  |  |  |  |  |  |  |  |  |  |
| Stylize | Glow | `ADBE Glo2` |  |  |  |  |  |  |  |  |  |  |
| Stylize | Mosaic | `ADBE Mosaic` |  |  |  |  |  |  |  |  |  |  |
| Stylize | Motion Tile | `ADBE Tile` |  |  |  |  |  |  |  |  |  |  |
| Stylize | Posterize | `ADBE Posterize` |  |  |  |  |  |  |  |  |  |  |
| Stylize | Roughen Edges | `ADBE Roughen Edges` |  |  |  |  |  |  |  |  |  |  |
| Stylize | Scatter | `ADBE Scatter` |  |  |  |  |  |  |  |  |  |  |
| Stylize | Strobe Light | `ADBE Strobe` |  |  |  |  |  |  |  |  |  |  |
| Stylize | Texturize | `ADBE Texturize` |  |  |  |  |  |  |  |  |  |  |
| Stylize | Threshold | `ADBE Threshold2` |  |  |  |  |  |  |  |  |  |  |
| Text | Timecode | `ADBE Timecode` |  |  |  |  |  |  |  |  |  |  |
| Time | CC Force Motion Blur | `CC Force Motion Blur` |  |  |  |  |  |  |  |  |  |  |
| Time | CC Wide Time | `CC Wide Time` |  |  |  |  |  |  |  |  |  |  |
| Time | Echo | `ADBE Echo` |  |  |  |  |  |  |  |  |  |  |
| Time | Pixel Motion Blur | `ADBE OFMotionBlur` |  |  |  |  |  |  |  |  |  |  |
| Time | Posterize Time | `ADBE Posterize Time` |  |  |  |  |  |  |  |  |  |  |
| Time | Time Difference | `ADBE Difference` |  |  |  |  |  |  |  |  |  |  |
| Time | Time Displacement | `ADBE Time Displacement` |  |  |  |  |  |  |  |  |  |  |
| Time | Timewarp | `ADBE Timewarp` |  |  |  |  |  |  |  |  |  |  |
| Transition | Block Dissolve | `ADBE Block Dissolve` |  |  |  |  |  |  |  |  |  |  |
| Transition | CC Glass Wipe | `CC Glass Wipe` |  |  |  |  |  |  |  |  |  |  |
| Transition | CC Grid Wipe | `CC Grid Wipe` |  |  |  |  |  |  |  |  |  |  |
| Transition | CC Image Wipe | `CC Image Wipe` |  |  |  |  |  |  |  |  |  |  |
| Transition | CC Jaws | `CC Jaws` |  |  |  |  |  |  |  |  |  |  |
| Transition | CC Light Wipe | `CC Light Wipe` |  |  |  |  |  |  |  |  |  |  |
| Transition | CC Line Sweep | `CS LineSweep` |  |  |  |  |  |  |  |  |  |  |
| Transition | CC Radial ScaleWipe | `CC Radial ScaleWipe` |  |  |  |  |  |  |  |  |  |  |
| Transition | CC Scale Wipe | `CC Scale Wipe` |  |  |  |  |  |  |  |  |  |  |
| Transition | CC Twister | `CC Twister` |  |  |  |  |  |  |  |  |  |  |
| Transition | CC WarpoMatic | `CC WarpoMatic` |  |  |  |  |  |  |  |  |  |  |
| Transition | Card Wipe | `APC CardWipeCam` |  |  |  |  |  |  |  |  |  |  |
| Transition | Gradient Wipe | `ADBE Gradient Wipe` |  |  |  |  |  |  |  |  |  |  |
| Transition | Iris Wipe | `ADBE IRIS_WIPE` |  |  |  |  |  |  |  |  |  |  |
| Transition | Linear Wipe | `ADBE Linear Wipe` |  |  |  |  |  |  |  |  |  |  |
| Transition | Radial Wipe | `ADBE Radial Wipe` |  |  |  |  |  |  |  |  |  |  |
| Transition | Venetian Blinds | `ADBE Venetian Blinds` |  |  |  |  |  |  |  |  |  |  |
| Utility | CC Overbrights | `CC Overbrights` |  |  |  |  |  |  |  |  |  |  |
| Utility | Cineon Converter | `ADBE Cineon Converter2` |  |  |  |  |  |  |  |  |  |  |
| Utility | Color Profile Converter | `ADBE ProfileToProfile` |  |  |  |  |  |  | 2 |  |  |  |
| Utility | Grow Bounds | `ADBE GROW BOUNDS` |  |  |  |  |  |  |  |  |  |  |
| Utility | HDR Compander | `ADBE Compander` | BAE 没有 | | | | | | | | | |
| Utility | HDR Highlight Compression | `ADBE HDR ToneMap` | BAE 没有 | | | | | | | | | |

## AE 的自定义控件（CUSTOM_VALUE）

| 效果 | matchName | id | AE 名称 | BAE 控件 |
|---|---|---:|---|---|
| Cryptomatte | `Cryptomatte` | 1 | Settings | arbitrary_data |
| EXtractoR | `EXtractoR` | 13 | Channel Info | arbitrary_data |
| IDentifier | `IDentifier` | 5 | Channel Info | arbitrary_data |
| Colorama | `APC Colorama` | 12 | Output Cycle | arbitrary_data |
| Curves | `ADBE CurvesCustom` | 1 | Curves | curve_points |
| Hue/Saturation | `ADBE HUE SATURATION` | 3 | Channel Range | arbitrary_data |
| Levels | `ADBE Easy Levels2` | 2 | Histogram | arbitrary_data |
| Levels (Individual Controls) | `ADBE Pro Levels2` | 2 | Histogram | arbitrary_data |
| Lumetri Color | `ADBE Lumetri` | 1 | Blob | arbitrary_data |
| Lumetri Color | `ADBE Lumetri` | 4 |   | arbitrary_data |
| Lumetri Color | `ADBE Lumetri` | 95 |   | arbitrary_data |
| Lumetri Color | `ADBE Lumetri` | 24 |   | arbitrary_data |
| Lumetri Color | `ADBE Lumetri` | 96 |   | arbitrary_data |
| Lumetri Color | `ADBE Lumetri` | 129 |   | arbitrary_data |
| Lumetri Color | `ADBE Lumetri` | 32 | Split Toning | arbitrary_data |
| Lumetri Color | `ADBE Lumetri` | 39 | RGB Curve | curve_points |
| Lumetri Color | `ADBE Lumetri` | 42 | Hue vs Sat | curve_points |
| Lumetri Color | `ADBE Lumetri` | 106 | Hue vs Hue | curve_points |
| Lumetri Color | `ADBE Lumetri` | 108 | Hue vs Luma | curve_points |
| Lumetri Color | `ADBE Lumetri` | 110 | Luma vs Sat | curve_points |
| Lumetri Color | `ADBE Lumetri` | 112 | Sat vs Sat | curve_points |
| Lumetri Color | `ADBE Lumetri` | 47 | Wheels | arbitrary_data |
| Lumetri Color | `ADBE Lumetri` | 73 | HSL Sliders | arbitrary_data |
| Lumetri Color | `ADBE Lumetri` | 85 | Color Wheels | arbitrary_data |
| Lumetri Color | `ADBE Lumetri` | 93 |   | arbitrary_data |
| Lumetri Color | `ADBE Lumetri` | 60 |   | arbitrary_data |
| Lumetri Color | `ADBE Lumetri` | 98 | Embedded LUTs | arbitrary_data |
| Lumetri Color | `ADBE Lumetri` | 99 | Media Embedded LUT type | arbitrary_data |
| Lumetri Color | `ADBE Lumetri` | 100 | Media Embedded Lut blob | arbitrary_data |
| Lumetri Color | `ADBE Lumetri` | 122 | Auto Tone Analytics Data | arbitrary_data |
| Lumetri Color | `ADBE Lumetri` | 125 | LUTAsset | arbitrary_data |
| Lumetri Color | `ADBE Lumetri` | 126 | LookAsset | arbitrary_data |
| OCIO CDL Transform | `ADBE OCIO CDL Transform` | 6 |   | arbitrary_data |
| OCIO File Transform | `ADBE OCIO FILE Transform` | 5 |   | arbitrary_data |
| Liquify | `ADBE LIQUIFY` | 14 | Distortion Mesh | curve_points |
| Mesh Warp | `ADBE MESH WARP` | 4 | Distortion Mesh | arbitrary_data |
| Warp Stabilizer | `ADBE SubspaceStabilizer` | 305 | AnalysisDeletedTrackPoints | arbitrary_data |
| 3D Camera Tracker | `ADBE 3D Tracker` | 305 | AnalysisDeletedTrackPoints | arbitrary_data |

## 逐个效果的差异

### 3D Channel Extract (`ADBE AUX CHANNEL EXTRACT`)

| 项 | id | 说明 |
|---|---:|---|
| 英文名 | 4 | AE “Anti-alias”, BAE “Antialias” |

### Flange & Chorus (`ADBE Aud_Flange`)

| 项 | id | 说明 |
|---|---:|---|
| 英文名 | 7 | AE “Stereo Voices”, BAE “Stereo” |

### Camera Lens Blur (`ADBE Camera Lens Blur`)

| 项 | id | 说明 |
|---|---:|---|
| 英文名 | 21 | AE “Edge Behavior”, BAE “Repeat Edge Pixels” |

### Channel Blur (`ADBE Channel Blur`)

| 项 | id | 说明 |
|---|---:|---|
| 英文名 | 5 | AE “Edge Behavior”, BAE “Repeat Edge Pixels” |

### Radial Blur (`ADBE Radial Blur`)

| 项 | id | 说明 |
|---|---:|---|
| 类型 | 5 | : AE group end, BAE button |

### Arithmetic (`ADBE Arithmetic`)

| 项 | id | 说明 |
|---|---:|---|
| 英文名 | 5 | AE “Clipping”, BAE “Clip” |

### Channel Combiner (`ADBE Channel Combiner`)

| 项 | id | 说明 |
|---|---:|---|
| 英文名 | 2 | AE “Use 2nd Layer”, BAE “Use Second Layer” |

### Remove Color Matting (`ADBE Remove Color Matting`)

| 项 | id | 说明 |
|---|---:|---|
| 英文名 | 2 | AE “Clipping”, BAE “Clip” |

### OCIO CDL Transform (`ADBE OCIO CDL Transform`)

| 项 | id | 说明 |
|---|---:|---|
| 英文名 | 3 | AE “Inverse transform”, BAE “Invert Transform” |

### OCIO Color Space Transform (`ADBE OCIO Color Space Transform`)

| 项 | id | 说明 |
|---|---:|---|
| 默认值 | 1 | Input Color Space: AE 0, BAE {'type': 'int', 'value': 954204852} |
| 默认值 | 2 | Output Color Space: AE 26, BAE {'type': 'int', 'value': 0} |
| 英文名 | 3 | AE “Reset Control”, BAE “Reset Controls” |

### OCIO Display Transform (`ADBE OCIO Display Transform`)

| 项 | id | 说明 |
|---|---:|---|
| 默认值 | 1 | Input Color Space: AE 1, BAE {'type': 'int', 'value': 522} |
| 英文名 | 4 | AE “Inverse transform”, BAE “Invert Transform” |
| 英文名 | 5 | AE “Reset Control”, BAE “Reset Controls” |

### OCIO File Transform (`ADBE OCIO FILE Transform`)

| 项 | id | 说明 |
|---|---:|---|
| 英文名 | 2 | AE “Inverse transform”, BAE “Invert Transform” |

### OCIO Look Transform (`ADBE OCIO Look Transform`)

| 项 | id | 说明 |
|---|---:|---|
| 默认值 | 1 | Input Color Space: AE 0, BAE {'type': 'int', 'value': 527} |
| 默认值 | 3 | Output Color Space: AE 48, BAE {'type': 'int', 'value': 0} |
| 英文名 | 4 | AE “Inverse transform”, BAE “Invert Transform” |
| 英文名 | 5 | AE “Reset Control”, BAE “Reset Controls” |

### Tint (`ADBE Tint`)

| 项 | id | 说明 |
|---|---:|---|
| 类型 | 4 | Swap Colors: AE group end, BAE button |

### Detail-preserving Upscale (`ADBE Upscale`)

| 项 | id | 说明 |
|---|---:|---|
| 类型 | 3 | : AE group end, BAE button |
| 类型 | 4 | : AE group end, BAE button |

### Warp Stabilizer (`ADBE SubspaceStabilizer`)

| 项 | id | 说明 |
|---|---:|---|
| 类型 | 1 | : AE group end, BAE display |
| 类型 | 11 | : AE group end, BAE display |

### Advanced Lightning (`ADBE Lightning 2`)

| 项 | id | 说明 |
|---|---:|---|
| 英文名 | 20 | AE “Composite on Original”, BAE “Composite On Original” |
| 英文名 | 25 | AE “Main Core Collision Only”, BAE “Main Core Collisions Only” |

### Gradient Ramp (`ADBE Ramp`)

| 项 | id | 说明 |
|---|---:|---|
| 类型 | 8 | Swap Colors: AE group end, BAE button |

### VR Chromatic Aberrations (`Mettle SkyBox Chromatic Aberrat`)

| 项 | id | 说明 |
|---|---:|---|
| 英文名 | 8 | AE “Falloff Invert”, BAE “Invert Falloff” |

### Unmult (`ADBE Unmult`)

| 项 | id | 说明 |
|---|---:|---|
| 英文名 | 34 | AE “Clip HDR Results”, BAE “Clip HDR Result” |

### Dust & Scratches (`ADBE Dust & Scratches`)

| 项 | id | 说明 |
|---|---:|---|
| 英文名 | 3 | AE “Operate on Alpha channel”, BAE “Operate On Alpha Channel” |

### Match Grain (`VISINF Grain Duplication`)

| 项 | id | 说明 |
|---|---:|---|
| 英文名 | 31 | AE “Monochromatic”, BAE “Monochrome” |

### Lightning (`ADBE Lightning`)

| 项 | id | 说明 |
|---|---:|---|
| 英文名 | 25 | AE “Simulation”, BAE “Rerun at Each Frame” |

### 3D Camera Tracker (`ADBE 3D Tracker`)

| 项 | id | 说明 |
|---|---:|---|
| 类型 | 1 | : AE group end, BAE display |
| 类型 | 11 | : AE group end, BAE display |
| 类型 | 400 | : AE group end, BAE display |
| 类型 | 314 | : AE group end, BAE display |
| 类型 | 312 | : AE group end, BAE display |

### Color Profile Converter (`ADBE ProfileToProfile`)

| 项 | id | 说明 |
|---|---:|---|
| 菜单项 | 1 | Input Profile: AE ['Project Working Space', 'Adobe RGB (1998)', 'Apple RGB', 'ColorMatch RGB', 'image P3', 'ProPhoto RGB', 'sRGB IEC61966-2.1', 'Fujifilm ETERNA 250 Printing Density (by Adobe)', 'Fujifilm ETERNA 250D Printing Density (by Adobe)', 'Fujifilm ETERNA 400 Printing Density (by Adobe)', 'Fujifilm ETERNA 500 Printing Density (by Adobe)', 'Fujifilm ETERNA Vivid 160 Printing Density (by Adobe)', 'Fujifilm F-125 Printing Density (by Adobe)', 'Fujifilm F-64D Printing Density (by Adobe)', 'Fujifilm REALA 500D Printing Density (by Adobe)', 'Kodak 5205/7205 Printing Density (by Adobe)', 'Kodak 5218/7218 Printing Density (by Adobe)', 'Kodak 5229/7229 Printing Density (by Adobe)', 'Universal Camera Film Printing Density', 'ACEScct', 'ARRI LogC3 Wide Color Gamut - EI 1000', 'ARRI LogC3 Wide Color Gamut - EI 1280', 'ARRI LogC3 Wide Color Gamut - EI 160', 'ARRI LogC3 Wide Color Gamut - EI 1600', 'ARRI LogC3 Wide Color Gamut - EI 200', 'ARRI LogC3 Wide Color Gamut - EI 250', 'ARRI LogC3 Wide Color Gamut - EI 320', 'ARRI LogC3 Wide Color Gamut - EI 400', 'ARRI LogC3 Wide Color Gamut - EI 500', 'ARRI LogC3 Wide Color Gamut - EI 640', 'ARRI LogC3 Wide Color Gamut - EI 800', 'ARRI WCG Preview LUT for P3', 'ARRI WCG Preview LUT for P3D65', 'ARRI WCG Preview LUT for Rec. 709', 'ARRIFLEX D-20 Daylight Log (by Adobe)', 'ARRIFLEX D-20 Tungsten Log (by Adobe)', 'Canon Cinema CLog2', 'Canon Cinema CLog3', 'Panasonic V-Gamut V-Log', 'Panavision Genesis Tungsten Log (by Adobe)', 'Rec.709 V-Log', 'Sony S-Gamut3.Cine/S-Log3', 'Sony S-Gamut3/S-Log3', 'Viper FilmStream Daylight Log (by Adobe)', 'Viper FilmStream Tungsten Log (by Adobe)', 'Fujifilm 3510 (RDI) Theater Preview (by Adobe)', 'Fujifilm 3513DI (RDI) Theater Preview (by Adobe)', 'Fujifilm 3521XD (RDI) Theater Preview (by Adobe)', 'Kodak 2383 Theater Preview 2 (by Adobe)', 'Kodak 2393 Theater Preview 2 (by Adobe)', 'Kodak 2395 Theater Preview 2 (by Adobe)', 'ACES Academy Color Encoding Specification SMPTE ST 2065-1', 'ACES CG Linear (Academy Color Encoding System AP1)', 'ACEScct', 'ACEScg ACES Working Space AMPAS S-2014-004', 'ARRI LogC3 Wide Color Gamut - EI 1000', 'ARRI LogC3 Wide Color Gamut - EI 1280', 'ARRI LogC3 Wide Color Gamut - EI 160', 'ARRI LogC3 Wide Color Gamut - EI 1600', 'ARRI LogC3 Wide Color Gamut - EI 200', 'ARRI LogC3 Wide Color Gamut - EI 250', 'ARRI LogC3 Wide Color Gamut - EI 320', 'ARRI LogC3 Wide Color Gamut - EI 400', 'ARRI LogC3 Wide Color Gamut - EI 500', 'ARRI LogC3 Wide Color Gamut - EI 640', 'ARRI LogC3 Wide Color Gamut - EI 800', 'ARRI WCG Preview LUT for P3', 'ARRI WCG Preview LUT for P3D65', 'ARRI WCG Preview LUT for Rec. 709', 'ARRIFLEX D-20 Daylight Log (by Adobe)', 'ARRIFLEX D-20 Tungsten Log (by Adobe)', 'Canon Cinema CLog2', 'Canon Cinema CLog3', 'CIE RGB', "DCDM X'Y'Z' D55 Gamma 2.6", "DCDM X'Y'Z' D60 Gamma 2.6", "DCDM X'Y'Z' D65 Gamma 2.6", "DCDM X'Y'Z' DCI Gamma 2.6", 'Display', 'Display P3', 'e-sRGB', 'Fujifilm 3510 (RDI) Theater Preview (by Adobe)', 'Fujifilm 3513DI (RDI) Theater Preview (by Adobe)', 'Fujifilm 3521XD (RDI) Theater Preview (by Adobe)', 'Fujifilm ETERNA 250 Printing Density (by Adobe)', 'Fujifilm ETERNA 250D Printing Density (by Adobe)', 'Fujifilm ETERNA 400 Printing Density (by Adobe)', 'Fujifilm ETERNA 500 Printing Density (by Adobe)', 'Fujifilm ETERNA Vivid 160 Printing Density (by Adobe)', 'Fujifilm F-125 Printing Density (by Adobe)', 'Fujifilm F-64D Printing Density (by Adobe)', 'Fujifilm REALA 500D Printing Density (by Adobe)', 'Generic RGB Profile', 'GF40', 'HDTV (Rec. 709) 16-235', 'Kodak 2383 Theater Preview 2 (by Adobe)', 'Kodak 2393 Theater Preview 2 (by Adobe)', 'Kodak 2395 Theater Preview 2 (by Adobe)', 'Kodak 5205/7205 Printing Density (by Adobe)', 'Kodak 5218/7218 Printing Density (by Adobe)', 'Kodak 5229/7229 Printing Density (by Adobe)', 'P3 D55 Gamma 2.6', 'P3 D60 Gamma 2.6', 'P3 D65 Gamma 2.4', 'P3 D65 Gamma 2.6', 'P3 D65 PQ', 'P3 D65 PQ W100', 'P3 D65 PQ W203', 'P3 D65 PQ W300', 'P3 DCI Gamma 2.6', 'P3 DCI PQ', 'PAL/SECAM', 'Panasonic V-Gamut V-Log', 'Panavision Genesis Tungsten Log (by Adobe)', 'Rec.2020 Gamma 2.4', 'Rec.2100 HLG Scene W100', 'Rec.2100 HLG Scene W63', 'Rec.2100 HLG Scene W75', 'Rec.2100 HLG Scene W81', 'Rec.2100 HLG W100', 'Rec.2100 HLG W1000', 'Rec.2100 HLG W203', 'Rec.2100 HLG W300', 'Rec.2100 PQ', 'Rec.2100 PQ W100', 'Rec.2100 PQ W10000', 'Rec.2100 PQ W203', 'Rec.2100 PQ W300', 'Rec.601 NTSC Gamma 2.4', 'Rec.601 PAL Gamma 2.4', 'Rec.709 Gamma 2.4', 'Rec.709 HLG Scene W100', 'Rec.709 HLG Scene W63', 'Rec.709 HLG Scene W75', 'Rec.709 HLG Scene W81', 'Rec.709 PQ', 'Rec.709 PQ W100', 'Rec.709 PQ W203', 'Rec.709 PQ W300', 'Rec.709 V-Log', 'ROMM-RGB', 'SDTV NTSC 16-235', 'SDTV PAL 16-235', 'SMPTE-C', 'Sony S-Gamut3.Cine/S-Log3', 'Sony S-Gamut3/S-Log3', 'Universal Camera Film Printing Density', 'Viper FilmStream Daylight Log (by Adobe)', 'Viper FilmStream Tungsten Log (by Adobe)', 'Wide Gamut RGB', 'Embedded'], BAE ['Project Working Space', '(-', 'Adobe RGB (1998)', 'Apple RGB', 'ColorMatch RGB', 'image P3', 'ProPhoto RGB', 'sRGB IEC61966-2.1', '(-', 'Fujifilm ETERNA 250 Printing Density (by Adobe)', 'Fujifilm ETERNA 250D Printing Density (by Adobe)', 'Fujifilm ETERNA 400 Printing Density (by Adobe)', 'Fujifilm ETERNA 500 Printing Density (by Adobe)', 'Fujifilm ETERNA Vivid 160 Printing Density (by Adobe)', 'Fujifilm F-125 Printing Density (by Adobe)', 'Fujifilm F-64D Printing Density (by Adobe)', 'Fujifilm REALA 500D Printing Density (by Adobe)', 'Kodak 5205/7205 Printing Density (by Adobe)', 'Kodak 5218/7218 Printing Density (by Adobe)', 'Kodak 5229/7229 Printing Density (by Adobe)', 'Universal Camera Film Printing Density', 'ACEScct', 'ARRI LogC3 Wide Color Gamut - EI 1000', 'ARRI LogC3 Wide Color Gamut - EI 1280', 'ARRI LogC3 Wide Color Gamut - EI 160', 'ARRI LogC3 Wide Color Gamut - EI 1600', 'ARRI LogC3 Wide Color Gamut - EI 200', 'ARRI LogC3 Wide Color Gamut - EI 250', 'ARRI LogC3 Wide Color Gamut - EI 320', 'ARRI LogC3 Wide Color Gamut - EI 400', 'ARRI LogC3 Wide Color Gamut - EI 500', 'ARRI LogC3 Wide Color Gamut - EI 640', 'ARRI LogC3 Wide Color Gamut - EI 800', 'ARRI WCG Preview LUT for P3', 'ARRI WCG Preview LUT for P3D65', 'ARRI WCG Preview LUT for Rec. 709', 'ARRIFLEX D-20 Daylight Log (by Adobe)', 'ARRIFLEX D-20 Tungsten Log (by Adobe)', 'Canon Cinema CLog2', 'Canon Cinema CLog3', 'Panasonic V-Gamut V-Log', 'Panavision Genesis Tungsten Log (by Adobe)', 'Rec.709 V-Log', 'Sony S-Gamut3.Cine/S-Log3', 'Sony S-Gamut3/S-Log3', 'Viper FilmStream Daylight Log (by Adobe)', 'Viper FilmStream Tungsten Log (by Adobe)', 'Fujifilm 3510 (RDI) Theater Preview (by Adobe)', 'Fujifilm 3513DI (RDI) Theater Preview (by Adobe)', 'Fujifilm 3521XD (RDI) Theater Preview (by Adobe)', 'Kodak 2383 Theater Preview 2 (by Adobe)', 'Kodak 2393 Theater Preview 2 (by Adobe)', 'Kodak 2395 Theater Preview 2 (by Adobe)', '(-', 'ACES Academy Color Encoding Specification SMPTE ST 2065-1', 'ACEScct', 'ACEScg ACES Working Space AMPAS S-2014-004', 'ARRI LogC3 Wide Color Gamut - EI 1000', 'ARRI LogC3 Wide Color Gamut - EI 1280', 'ARRI LogC3 Wide Color Gamut - EI 160', 'ARRI LogC3 Wide Color Gamut - EI 1600', 'ARRI LogC3 Wide Color Gamut - EI 200', 'ARRI LogC3 Wide Color Gamut - EI 250', 'ARRI LogC3 Wide Color Gamut - EI 320', 'ARRI LogC3 Wide Color Gamut - EI 400', 'ARRI LogC3 Wide Color Gamut - EI 500', 'ARRI LogC3 Wide Color Gamut - EI 640', 'ARRI LogC3 Wide Color Gamut - EI 800', 'ARRI WCG Preview LUT for P3', 'ARRI WCG Preview LUT for P3D65', 'ARRI WCG Preview LUT for Rec. 709', 'ARRIFLEX D-20 Daylight Log (by Adobe)', 'ARRIFLEX D-20 Tungsten Log (by Adobe)', 'Canon Cinema CLog2', 'Canon Cinema CLog3', 'CIE RGB', "DCDM X'Y'Z' D55 Gamma 2.6", "DCDM X'Y'Z' D60 Gamma 2.6", "DCDM X'Y'Z' D65 Gamma 2.6", "DCDM X'Y'Z' DCI Gamma 2.6", 'e-sRGB', 'Fujifilm 3510 (RDI) Theater Preview (by Adobe)', 'Fujifilm 3513DI (RDI) Theater Preview (by Adobe)', 'Fujifilm 3521XD (RDI) Theater Preview (by Adobe)', 'Fujifilm ETERNA 250 Printing Density (by Adobe)', 'Fujifilm ETERNA 250D Printing Density (by Adobe)', 'Fujifilm ETERNA 400 Printing Density (by Adobe)', 'Fujifilm ETERNA 500 Printing Density (by Adobe)', 'Fujifilm ETERNA Vivid 160 Printing Density (by Adobe)', 'Fujifilm F-125 Printing Density (by Adobe)', 'Fujifilm F-64D Printing Density (by Adobe)', 'Fujifilm REALA 500D Printing Density (by Adobe)', 'HDTV (Rec. 709) 16-235', 'Kodak 2383 Theater Preview 2 (by Adobe)', 'Kodak 2393 Theater Preview 2 (by Adobe)', 'Kodak 2395 Theater Preview 2 (by Adobe)', 'Kodak 5205/7205 Printing Density (by Adobe)', 'Kodak 5218/7218 Printing Density (by Adobe)', 'Kodak 5229/7229 Printing Density (by Adobe)', 'P3 D55 Gamma 2.6', 'P3 D60 Gamma 2.6', 'P3 D65 Gamma 2.4', 'P3 D65 Gamma 2.6', 'P3 D65 PQ', 'P3 D65 PQ W100', 'P3 D65 PQ W203', 'P3 D65 PQ W300', 'P3 DCI Gamma 2.6', 'P3 DCI PQ', 'PAL/SECAM', 'Panasonic V-Gamut V-Log', 'Panavision Genesis Tungsten Log (by Adobe)', 'Rec.2020 Gamma 2.4', 'Rec.2100 HLG Scene W100', 'Rec.2100 HLG Scene W63', 'Rec.2100 HLG Scene W75', 'Rec.2100 HLG Scene W81', 'Rec.2100 HLG W100', 'Rec.2100 HLG W1000', 'Rec.2100 HLG W203', 'Rec.2100 HLG W300', 'Rec.2100 PQ', 'Rec.2100 PQ W100', 'Rec.2100 PQ W10000', 'Rec.2100 PQ W203', 'Rec.2100 PQ W300', 'Rec.601 NTSC Gamma 2.4', 'Rec.601 PAL Gamma 2.4', 'Rec.709 Gamma 2.4', 'Rec.709 HLG Scene W100', 'Rec.709 HLG Scene W63', 'Rec.709 HLG Scene W75', 'Rec.709 HLG Scene W81', 'Rec.709 PQ', 'Rec.709 PQ W100', 'Rec.709 PQ W203', 'Rec.709 PQ W300', 'Rec.709 V-Log', 'ROMM-RGB', 'SDTV NTSC 16-235', 'SDTV PAL 16-235', 'SMPTE-C', 'Sony S-Gamut3.Cine/S-Log3', 'Sony S-Gamut3/S-Log3', 'Universal Camera Film Printing Density', 'Viper FilmStream Daylight Log (by Adobe)', 'Viper FilmStream Tungsten Log (by Adobe)', 'Wide Gamut RGB', '* wscRGB', '* wsRGB', '(-', 'Embedded'] |
| 菜单项 | 3 | Output Profile: AE ['Project Working Space', 'Adobe RGB (1998)', 'Apple RGB', 'ColorMatch RGB', 'image P3', 'ProPhoto RGB', 'sRGB IEC61966-2.1', 'Fujifilm ETERNA 250 Printing Density (by Adobe)', 'Fujifilm ETERNA 250D Printing Density (by Adobe)', 'Fujifilm ETERNA 400 Printing Density (by Adobe)', 'Fujifilm ETERNA 500 Printing Density (by Adobe)', 'Fujifilm ETERNA Vivid 160 Printing Density (by Adobe)', 'Fujifilm F-125 Printing Density (by Adobe)', 'Fujifilm F-64D Printing Density (by Adobe)', 'Fujifilm REALA 500D Printing Density (by Adobe)', 'Kodak 5205/7205 Printing Density (by Adobe)', 'Kodak 5218/7218 Printing Density (by Adobe)', 'Kodak 5229/7229 Printing Density (by Adobe)', 'Universal Camera Film Printing Density', 'ACEScct', 'ARRI LogC3 Wide Color Gamut - EI 1000', 'ARRI LogC3 Wide Color Gamut - EI 1280', 'ARRI LogC3 Wide Color Gamut - EI 160', 'ARRI LogC3 Wide Color Gamut - EI 1600', 'ARRI LogC3 Wide Color Gamut - EI 200', 'ARRI LogC3 Wide Color Gamut - EI 250', 'ARRI LogC3 Wide Color Gamut - EI 320', 'ARRI LogC3 Wide Color Gamut - EI 400', 'ARRI LogC3 Wide Color Gamut - EI 500', 'ARRI LogC3 Wide Color Gamut - EI 640', 'ARRI LogC3 Wide Color Gamut - EI 800', 'ARRI WCG Preview LUT for P3', 'ARRI WCG Preview LUT for P3D65', 'ARRI WCG Preview LUT for Rec. 709', 'ARRIFLEX D-20 Daylight Log (by Adobe)', 'ARRIFLEX D-20 Tungsten Log (by Adobe)', 'Canon Cinema CLog2', 'Canon Cinema CLog3', 'Panasonic V-Gamut V-Log', 'Panavision Genesis Tungsten Log (by Adobe)', 'Rec.709 V-Log', 'Sony S-Gamut3.Cine/S-Log3', 'Sony S-Gamut3/S-Log3', 'Viper FilmStream Daylight Log (by Adobe)', 'Viper FilmStream Tungsten Log (by Adobe)', 'ACES Academy Color Encoding Specification SMPTE ST 2065-1', 'ACES CG Linear (Academy Color Encoding System AP1)', 'ACEScct', 'ACEScg ACES Working Space AMPAS S-2014-004', 'ARRI LogC3 Wide Color Gamut - EI 1000', 'ARRI LogC3 Wide Color Gamut - EI 1280', 'ARRI LogC3 Wide Color Gamut - EI 160', 'ARRI LogC3 Wide Color Gamut - EI 1600', 'ARRI LogC3 Wide Color Gamut - EI 200', 'ARRI LogC3 Wide Color Gamut - EI 250', 'ARRI LogC3 Wide Color Gamut - EI 320', 'ARRI LogC3 Wide Color Gamut - EI 400', 'ARRI LogC3 Wide Color Gamut - EI 500', 'ARRI LogC3 Wide Color Gamut - EI 640', 'ARRI LogC3 Wide Color Gamut - EI 800', 'ARRI WCG Preview LUT for P3', 'ARRI WCG Preview LUT for P3D65', 'ARRI WCG Preview LUT for Rec. 709', 'ARRIFLEX D-20 Daylight Log (by Adobe)', 'ARRIFLEX D-20 Tungsten Log (by Adobe)', 'Canon Cinema CLog2', 'Canon Cinema CLog3', 'CIE RGB', "DCDM X'Y'Z' D55 Gamma 2.6", "DCDM X'Y'Z' D60 Gamma 2.6", "DCDM X'Y'Z' D65 Gamma 2.6", "DCDM X'Y'Z' DCI Gamma 2.6", 'Display', 'Display P3', 'e-sRGB', 'Fujifilm 3510 (RDI) Theater Preview (by Adobe)', 'Fujifilm 3513DI (RDI) Theater Preview (by Adobe)', 'Fujifilm 3521XD (RDI) Theater Preview (by Adobe)', 'Fujifilm ETERNA 250 Printing Density (by Adobe)', 'Fujifilm ETERNA 250D Printing Density (by Adobe)', 'Fujifilm ETERNA 400 Printing Density (by Adobe)', 'Fujifilm ETERNA 500 Printing Density (by Adobe)', 'Fujifilm ETERNA Vivid 160 Printing Density (by Adobe)', 'Fujifilm F-125 Printing Density (by Adobe)', 'Fujifilm F-64D Printing Density (by Adobe)', 'Fujifilm REALA 500D Printing Density (by Adobe)', 'Generic RGB Profile', 'GF40', 'HDTV (Rec. 709) 16-235', 'Kodak 2383 Theater Preview 2 (by Adobe)', 'Kodak 2393 Theater Preview 2 (by Adobe)', 'Kodak 2395 Theater Preview 2 (by Adobe)', 'Kodak 5205/7205 Printing Density (by Adobe)', 'Kodak 5218/7218 Printing Density (by Adobe)', 'Kodak 5229/7229 Printing Density (by Adobe)', 'P3 D55 Gamma 2.6', 'P3 D60 Gamma 2.6', 'P3 D65 Gamma 2.4', 'P3 D65 Gamma 2.6', 'P3 D65 PQ', 'P3 D65 PQ W100', 'P3 D65 PQ W203', 'P3 D65 PQ W300', 'P3 DCI Gamma 2.6', 'P3 DCI PQ', 'PAL/SECAM', 'Panasonic V-Gamut V-Log', 'Panavision Genesis Tungsten Log (by Adobe)', 'Rec.2020 Gamma 2.4', 'Rec.2100 HLG Scene W100', 'Rec.2100 HLG Scene W63', 'Rec.2100 HLG Scene W75', 'Rec.2100 HLG Scene W81', 'Rec.2100 HLG W100', 'Rec.2100 HLG W1000', 'Rec.2100 HLG W203', 'Rec.2100 HLG W300', 'Rec.2100 PQ', 'Rec.2100 PQ W100', 'Rec.2100 PQ W10000', 'Rec.2100 PQ W203', 'Rec.2100 PQ W300', 'Rec.601 NTSC Gamma 2.4', 'Rec.601 PAL Gamma 2.4', 'Rec.709 Gamma 2.4', 'Rec.709 HLG Scene W100', 'Rec.709 HLG Scene W63', 'Rec.709 HLG Scene W75', 'Rec.709 HLG Scene W81', 'Rec.709 PQ', 'Rec.709 PQ W100', 'Rec.709 PQ W203', 'Rec.709 PQ W300', 'Rec.709 V-Log', 'ROMM-RGB', 'SDTV NTSC 16-235', 'SDTV PAL 16-235', 'SMPTE-C', 'Sony S-Gamut3.Cine/S-Log3', 'Sony S-Gamut3/S-Log3', 'Universal Camera Film Printing Density', 'Viper FilmStream Daylight Log (by Adobe)', 'Viper FilmStream Tungsten Log (by Adobe)', 'Wide Gamut RGB', 'Embedded'], BAE ['Project Working Space', '(-', 'Adobe RGB (1998)', 'Apple RGB', 'ColorMatch RGB', 'image P3', 'ProPhoto RGB', 'sRGB IEC61966-2.1', '(-', 'Fujifilm ETERNA 250 Printing Density (by Adobe)', 'Fujifilm ETERNA 250D Printing Density (by Adobe)', 'Fujifilm ETERNA 400 Printing Density (by Adobe)', 'Fujifilm ETERNA 500 Printing Density (by Adobe)', 'Fujifilm ETERNA Vivid 160 Printing Density (by Adobe)', 'Fujifilm F-125 Printing Density (by Adobe)', 'Fujifilm F-64D Printing Density (by Adobe)', 'Fujifilm REALA 500D Printing Density (by Adobe)', 'Kodak 5205/7205 Printing Density (by Adobe)', 'Kodak 5218/7218 Printing Density (by Adobe)', 'Kodak 5229/7229 Printing Density (by Adobe)', 'Universal Camera Film Printing Density', 'ACEScct', 'ARRI LogC3 Wide Color Gamut - EI 1000', 'ARRI LogC3 Wide Color Gamut - EI 1280', 'ARRI LogC3 Wide Color Gamut - EI 160', 'ARRI LogC3 Wide Color Gamut - EI 1600', 'ARRI LogC3 Wide Color Gamut - EI 200', 'ARRI LogC3 Wide Color Gamut - EI 250', 'ARRI LogC3 Wide Color Gamut - EI 320', 'ARRI LogC3 Wide Color Gamut - EI 400', 'ARRI LogC3 Wide Color Gamut - EI 500', 'ARRI LogC3 Wide Color Gamut - EI 640', 'ARRI LogC3 Wide Color Gamut - EI 800', 'ARRI WCG Preview LUT for P3', 'ARRI WCG Preview LUT for P3D65', 'ARRI WCG Preview LUT for Rec. 709', 'ARRIFLEX D-20 Daylight Log (by Adobe)', 'ARRIFLEX D-20 Tungsten Log (by Adobe)', 'Canon Cinema CLog2', 'Canon Cinema CLog3', 'Panasonic V-Gamut V-Log', 'Panavision Genesis Tungsten Log (by Adobe)', 'Rec.709 V-Log', 'Sony S-Gamut3.Cine/S-Log3', 'Sony S-Gamut3/S-Log3', 'Viper FilmStream Daylight Log (by Adobe)', 'Viper FilmStream Tungsten Log (by Adobe)', '(-', 'ACES Academy Color Encoding Specification SMPTE ST 2065-1', 'ACEScct', 'ACEScg ACES Working Space AMPAS S-2014-004', 'ARRI LogC3 Wide Color Gamut - EI 1000', 'ARRI LogC3 Wide Color Gamut - EI 1280', 'ARRI LogC3 Wide Color Gamut - EI 160', 'ARRI LogC3 Wide Color Gamut - EI 1600', 'ARRI LogC3 Wide Color Gamut - EI 200', 'ARRI LogC3 Wide Color Gamut - EI 250', 'ARRI LogC3 Wide Color Gamut - EI 320', 'ARRI LogC3 Wide Color Gamut - EI 400', 'ARRI LogC3 Wide Color Gamut - EI 500', 'ARRI LogC3 Wide Color Gamut - EI 640', 'ARRI LogC3 Wide Color Gamut - EI 800', 'ARRI WCG Preview LUT for P3', 'ARRI WCG Preview LUT for P3D65', 'ARRI WCG Preview LUT for Rec. 709', 'ARRIFLEX D-20 Daylight Log (by Adobe)', 'ARRIFLEX D-20 Tungsten Log (by Adobe)', 'Canon Cinema CLog2', 'Canon Cinema CLog3', 'CIE RGB', "DCDM X'Y'Z' D55 Gamma 2.6", "DCDM X'Y'Z' D60 Gamma 2.6", "DCDM X'Y'Z' D65 Gamma 2.6", "DCDM X'Y'Z' DCI Gamma 2.6", 'e-sRGB', 'Fujifilm 3510 (RDI) Theater Preview (by Adobe)', 'Fujifilm 3513DI (RDI) Theater Preview (by Adobe)', 'Fujifilm 3521XD (RDI) Theater Preview (by Adobe)', 'Fujifilm ETERNA 250 Printing Density (by Adobe)', 'Fujifilm ETERNA 250D Printing Density (by Adobe)', 'Fujifilm ETERNA 400 Printing Density (by Adobe)', 'Fujifilm ETERNA 500 Printing Density (by Adobe)', 'Fujifilm ETERNA Vivid 160 Printing Density (by Adobe)', 'Fujifilm F-125 Printing Density (by Adobe)', 'Fujifilm F-64D Printing Density (by Adobe)', 'Fujifilm REALA 500D Printing Density (by Adobe)', 'HDTV (Rec. 709) 16-235', 'Kodak 2383 Theater Preview 2 (by Adobe)', 'Kodak 2393 Theater Preview 2 (by Adobe)', 'Kodak 2395 Theater Preview 2 (by Adobe)', 'Kodak 5205/7205 Printing Density (by Adobe)', 'Kodak 5218/7218 Printing Density (by Adobe)', 'Kodak 5229/7229 Printing Density (by Adobe)', 'P3 D55 Gamma 2.6', 'P3 D60 Gamma 2.6', 'P3 D65 Gamma 2.4', 'P3 D65 Gamma 2.6', 'P3 D65 PQ', 'P3 D65 PQ W100', 'P3 D65 PQ W203', 'P3 D65 PQ W300', 'P3 DCI Gamma 2.6', 'P3 DCI PQ', 'PAL/SECAM', 'Panasonic V-Gamut V-Log', 'Panavision Genesis Tungsten Log (by Adobe)', 'Rec.2020 Gamma 2.4', 'Rec.2100 HLG Scene W100', 'Rec.2100 HLG Scene W63', 'Rec.2100 HLG Scene W75', 'Rec.2100 HLG Scene W81', 'Rec.2100 HLG W100', 'Rec.2100 HLG W1000', 'Rec.2100 HLG W203', 'Rec.2100 HLG W300', 'Rec.2100 PQ', 'Rec.2100 PQ W100', 'Rec.2100 PQ W10000', 'Rec.2100 PQ W203', 'Rec.2100 PQ W300', 'Rec.601 NTSC Gamma 2.4', 'Rec.601 PAL Gamma 2.4', 'Rec.709 Gamma 2.4', 'Rec.709 HLG Scene W100', 'Rec.709 HLG Scene W63', 'Rec.709 HLG Scene W75', 'Rec.709 HLG Scene W81', 'Rec.709 PQ', 'Rec.709 PQ W100', 'Rec.709 PQ W203', 'Rec.709 PQ W300', 'Rec.709 V-Log', 'ROMM-RGB', 'SDTV NTSC 16-235', 'SDTV PAL 16-235', 'SMPTE-C', 'Sony S-Gamut3.Cine/S-Log3', 'Sony S-Gamut3/S-Log3', 'Universal Camera Film Printing Density', 'Viper FilmStream Daylight Log (by Adobe)', 'Viper FilmStream Tungsten Log (by Adobe)', 'Wide Gamut RGB', '* wscRGB', '* wsRGB', '(-', 'Embedded'] |

