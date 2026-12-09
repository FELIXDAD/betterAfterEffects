# 效果控件和 AE 的差异

由 `tools/ae/reference/compare_effect_controls.py` 生成：AE 26.2 的效果属性树（脚本导出）对照 BAE 的效果定义。按参数 id 对照。AE 的脚本看不到组在面板里默认展开还是折叠，也看不到自定义控件的样子，这两项对照截图。

## 现状

AE 效果菜单里的 294 个效果（应用时会弹框的 Apply Color LUT、Numbers 等没有导出），BAE 没有的 9 个，有差异的 110 个。

| 项 | 参数个数 | 效果个数 |
|---|---:|---:|
| 缺参数 | 0 | 0 |
| 多参数 | 71 | 40 |
| 顺序 | 0 | 0 |
| 类型 | 12 | 6 |
| 默认值 | 5 | 3 |
| 范围 | 0 | 0 |
| 菜单项 | 81 | 42 |
| 英文名 | 227 | 65 |
| 中文名 | 23 | 13 |
| 中文菜单项 | 0 | 0 |

## 汇总

| 类别 | 效果 | matchName | 缺参数 | 多参数 | 顺序 | 类型 | 默认值 | 范围 | 菜单项 | 英文名 | 中文名 | 中文菜单项 |
|---|---|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| 3D Channel | 3D Channel Extract | `ADBE AUX CHANNEL EXTRACT` |  |  |  |  |  |  | 1 | 1 |  |  |
| 3D Channel | Cryptomatte | `Cryptomatte` |  |  |  |  |  |  |  |  |  |  |
| 3D Channel | Depth Matte | `ADBE DEPTH MATTE` |  |  |  |  |  |  |  |  |  |  |
| 3D Channel | Depth of Field | `ADBE DEPTH FIELD` |  |  |  |  |  |  |  |  |  |  |
| 3D Channel | EXtractoR | `EXtractoR` |  |  |  |  |  |  |  |  |  |  |
| 3D Channel | Fog 3D | `ADBE FOG_3D` |  | 1 |  |  |  |  |  |  |  |  |
| 3D Channel | ID Matte | `ADBE ID MATTE` |  |  |  |  |  |  |  |  |  |  |
| 3D Channel | IDentifier | `IDentifier` |  |  |  |  |  |  |  |  |  |  |
| Audio | Backwards | `ADBE Aud Reverse` |  |  |  |  |  |  |  |  |  |  |
| Audio | Bass & Treble | `ADBE Aud BT` |  |  |  |  |  |  |  |  |  |  |
| Audio | Compressor | `ADBE Aud Compressor` |  |  |  |  |  |  |  | 2 |  |  |
| Audio | Delay | `ADBE Aud Delay` |  |  |  |  |  |  |  | 1 |  |  |
| Audio | Distortion | `ADBE Aud Distortion` |  |  |  |  |  |  |  | 2 |  |  |
| Audio | Flange & Chorus | `ADBE Aud_Flange` |  |  |  |  |  |  |  | 1 |  |  |
| Audio | Gate | `ADBE Aud Gate` |  |  |  |  |  |  |  |  |  |  |
| Audio | High-Low Pass | `ADBE Aud HiLo` |  |  |  |  |  |  |  |  |  |  |
| Audio | Modulator | `ADBE Aud Modulator` |  |  |  |  |  |  |  |  |  |  |
| Audio | Parametric EQ | `ADBE Param EQ` |  |  |  |  |  |  |  |  |  |  |
| Audio | Reverb | `ADBE Aud Reverb` |  |  |  |  |  |  |  |  |  |  |
| Audio | Stereo Mixer | `ADBE Aud Stereo Mixer` |  |  |  |  |  |  |  |  |  |  |
| Audio | Tone | `ADBE Aud Tone` |  |  |  |  |  |  | 1 | 1 |  |  |
| Blur & Sharpen | Bilateral Blur | `ADBE Bilateral` |  |  |  |  |  |  |  |  |  |  |
| Blur & Sharpen | CC Cross Blur | `CS CrossBlur` |  |  |  |  |  |  |  |  |  |  |
| Blur & Sharpen | CC Radial Blur | `CC Radial Blur` |  |  |  |  |  |  |  |  |  |  |
| Blur & Sharpen | CC Radial Fast Blur | `CC Radial Fast Blur` |  |  |  |  |  |  |  |  |  |  |
| Blur & Sharpen | CC Vector Blur | `CC Vector Blur` |  | 1 |  |  |  |  |  |  |  |  |
| Blur & Sharpen | Camera Lens Blur | `ADBE Camera Lens Blur` |  | 1 |  |  |  |  |  | 3 |  |  |
| Blur & Sharpen | Camera-Shake Deblur | `ADBE CameraShakeDeblur` | BAE 没有 | | | | | | | | | |
| Blur & Sharpen | Channel Blur | `ADBE Channel Blur` |  |  |  |  |  |  |  | 1 |  |  |
| Blur & Sharpen | Compound Blur | `ADBE Compound Blur` |  | 1 |  |  |  |  |  |  |  |  |
| Blur & Sharpen | Directional Blur | `ADBE Motion Blur` |  |  |  |  |  |  |  |  |  |  |
| Blur & Sharpen | Fast Box Blur | `ADBE Box Blur2` |  |  |  |  |  |  |  |  |  |  |
| Blur & Sharpen | Gaussian Blur | `ADBE Gaussian Blur 2` |  |  |  |  |  |  |  |  |  |  |
| Blur & Sharpen | Radial Blur | `ADBE Radial Blur` |  |  |  | 1 |  |  |  |  |  |  |
| Blur & Sharpen | Sharpen | `ADBE Sharpen` |  |  |  |  |  |  |  |  |  |  |
| Blur & Sharpen | Smart Blur | `ADBE Smart Blur` |  |  |  |  |  |  |  |  |  |  |
| Blur & Sharpen | Unsharp Mask | `ADBE Unsharp Mask2` |  |  |  |  |  |  |  |  |  |  |
| Boris FX Mocha | Mocha AE | `mochaAECC` | BAE 没有 | | | | | | | | | |
| Channel | Arithmetic | `ADBE Arithmetic` |  |  |  |  |  |  | 1 | 1 |  |  |
| Channel | Blend | `ADBE Blend` |  | 1 |  |  |  |  |  |  |  |  |
| Channel | CC Composite | `CS Composite` |  | 1 |  |  |  |  |  |  |  |  |
| Channel | Calculations | `ADBE Calculations` |  | 1 |  |  |  |  | 1 |  |  |  |
| Channel | Channel Combiner | `ADBE Channel Combiner` |  | 1 |  |  |  |  | 2 | 1 |  |  |
| Channel | Compound Arithmetic | `ADBE Compound Arithmetic` |  | 1 |  |  |  |  | 1 |  |  |  |
| Channel | Invert | `ADBE Invert` |  |  |  |  |  |  |  |  |  |  |
| Channel | Minimax | `ADBE Minimax` |  |  |  |  |  |  |  |  |  |  |
| Channel | Remove Color Matting | `ADBE Remove Color Matting` |  |  |  |  |  |  |  | 1 |  |  |
| Channel | Set Channels | `ADBE Set Channels` |  | 4 |  |  |  |  | 4 | 4 |  |  |
| Channel | Set Matte | `ADBE Set Matte3` |  | 1 |  |  |  |  |  |  |  |  |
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
| Color Correction | Change to Color | `ADBE Change To Color` |  |  |  |  |  |  |  | 1 | 1 |  |
| Color Correction | Channel Mixer | `ADBE CHANNEL MIXER` |  |  |  |  |  |  |  | 12 |  |  |
| Color Correction | Color Balance | `ADBE Color Balance 2` |  |  |  |  |  |  |  |  |  |  |
| Color Correction | Color Balance (HLS) | `ADBE Color Balance (HLS)` |  |  |  |  |  |  |  |  |  |  |
| Color Correction | Color Link | `ADBE Color Link` |  | 1 |  |  |  |  | 1 |  |  |  |
| Color Correction | Color Stabilizer | `ADBE Deflicker` |  |  |  |  |  |  |  |  |  |  |
| Color Correction | Colorama | `APC Colorama` |  |  |  |  |  |  |  |  |  |  |
| Color Correction | Curves | `ADBE CurvesCustom` |  |  |  |  |  |  |  |  |  |  |
| Color Correction | Equalize | `ADBE Equalize` |  |  |  |  |  |  |  |  |  |  |
| Color Correction | Exposure | `ADBE Exposure2` |  |  |  |  |  |  |  | 5 | 4 |  |
| Color Correction | Gamma/Pedestal/Gain | `ADBE Gamma/Pedestal/Gain2` |  |  |  |  |  |  |  |  |  |  |
| Color Correction | Hue/Saturation | `ADBE HUE SATURATION` |  |  |  |  |  |  |  |  |  |  |
| Color Correction | Leave Color | `ADBE Leave Color` |  |  |  |  |  |  |  |  |  |  |
| Color Correction | Levels | `ADBE Easy Levels2` |  |  |  |  |  |  |  | 1 |  |  |
| Color Correction | Levels (Individual Controls) | `ADBE Pro Levels2` |  |  |  |  |  |  |  | 6 | 5 |  |
| Color Correction | Lumetri Color | `ADBE Lumetri` |  | 14 |  |  |  |  |  | 16 |  |  |
| Color Correction | OCIO CDL Transform | `ADBE OCIO CDL Transform` |  |  |  |  |  |  |  | 1 |  |  |
| Color Correction | OCIO Color Space Transform | `ADBE OCIO Color Space Transform` |  |  |  |  | 2 |  |  | 1 |  |  |
| Color Correction | OCIO Display Transform | `ADBE OCIO Display Transform` |  |  |  |  | 1 |  |  | 2 |  |  |
| Color Correction | OCIO File Transform | `ADBE OCIO FILE Transform` |  |  |  |  |  |  |  | 1 |  |  |
| Color Correction | OCIO Look Transform | `ADBE OCIO Look Transform` |  |  |  |  | 2 |  |  | 2 |  |  |
| Color Correction | PS Arbitrary Map | `ADBE PS Arbitrary Map` | BAE 没有 | | | | | | | | | |
| Color Correction | Photo Filter | `ADBE PhotoFilterPS` |  |  |  |  |  |  | 1 |  |  |  |
| Color Correction | Selective Color | `ADBE SelectiveColor` |  |  |  |  |  |  |  |  |  |  |
| Color Correction | Shadow/Highlight | `ADBE ShadowHighlight` |  |  |  |  |  |  |  |  |  |  |
| Color Correction | Tint | `ADBE Tint` |  |  |  | 1 |  |  |  |  |  |  |
| Color Correction | Tritone | `ADBE Tritone` |  |  |  |  |  |  |  |  |  |  |
| Color Correction | Vibrance | `ADBE Vibrance` |  |  |  |  |  |  |  |  |  |  |
| Color Correction | Video Limiter | `ADBE DigitalVideoLimiter` |  |  |  |  |  |  | 1 | 1 |  |  |
| Distort | Bezier Warp | `ADBE BEZMESH` |  |  |  |  |  |  |  |  |  |  |
| Distort | Bulge | `ADBE Bulge` |  |  |  |  |  |  |  |  |  |  |
| Distort | CC Bend It | `CC Bend It` |  |  |  |  |  |  |  |  |  |  |
| Distort | CC Bender | `CC Bender` |  |  |  |  |  |  |  |  |  |  |
| Distort | CC Blobbylize | `CC Blobbylize` |  | 1 |  |  |  |  |  |  |  |  |
| Distort | CC Flo Motion | `CC Flo Motion` |  |  |  |  |  |  |  |  |  |  |
| Distort | CC Griddler | `CC Griddler` |  |  |  |  |  |  |  |  |  |  |
| Distort | CC Lens | `CC Lens` |  |  |  |  |  |  |  |  |  |  |
| Distort | CC Page Turn | `CC Page Turn` |  | 1 |  |  |  |  |  |  |  |  |
| Distort | CC Power Pin | `CC Power Pin` |  |  |  |  |  |  |  |  |  |  |
| Distort | CC Ripple Pulse | `CC Ripple Pulse` |  |  |  |  |  |  |  |  |  |  |
| Distort | CC Slant | `CC Slant` |  |  |  |  |  |  |  |  |  |  |
| Distort | CC Smear | `CC Smear` |  |  |  |  |  |  |  |  |  |  |
| Distort | CC Split | `CC Split` |  |  |  |  |  |  |  |  |  |  |
| Distort | CC Split 2 | `CC Split 2` |  |  |  |  |  |  |  |  |  |  |
| Distort | CC Tiler | `CC Tiler` |  |  |  |  |  |  |  |  |  |  |
| Distort | Corner Pin | `ADBE Corner Pin` |  |  |  |  |  |  |  |  |  |  |
| Distort | Detail-preserving Upscale | `ADBE Upscale` |  |  |  | 2 |  |  |  |  |  |  |
| Distort | Displacement Map | `ADBE Displacement Map` |  | 1 |  |  |  |  |  |  |  |  |
| Distort | Liquify | `ADBE LIQUIFY` |  |  |  |  |  |  |  |  |  |  |
| Distort | Magnify | `ADBE Magnify` |  |  |  |  |  |  | 1 | 1 |  |  |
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
| Distort | Warp | `ADBE WRPMESH` |  |  |  |  |  |  | 1 |  |  |  |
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
| Generate | 4-Color Gradient | `ADBE 4ColorGradient` |  |  |  |  |  |  |  | 1 | 1 |  |
| Generate | Advanced Lightning | `ADBE Lightning 2` |  |  |  |  |  |  | 1 | 6 | 3 |  |
| Generate | Audio Spectrum | `ADBE AudSpect` |  |  |  |  |  |  | 1 | 1 |  |  |
| Generate | Audio Waveform | `ADBE AudWave` |  |  |  |  |  |  | 1 |  |  |  |
| Generate | Beam | `ADBE Laser` |  |  |  |  |  |  |  |  |  |  |
| Generate | CC Glue Gun | `CC Glue Gun` |  |  |  |  |  |  |  |  |  |  |
| Generate | CC Light Burst 2.5 | `CC Light Burst 2.5` |  |  |  |  |  |  |  |  |  |  |
| Generate | CC Light Rays | `CC Light Rays` |  |  |  |  |  |  |  |  |  |  |
| Generate | CC Light Sweep | `CC Light Sweep` |  |  |  |  |  |  |  |  |  |  |
| Generate | CC Threads | `CS Threads` |  |  |  |  |  |  |  |  |  |  |
| Generate | Cell Pattern | `ADBE Cell Pattern` |  |  |  |  |  |  |  | 4 | 1 |  |
| Generate | Checkerboard | `ADBE Checkerboard` |  |  |  |  |  |  |  | 1 | 1 |  |
| Generate | Circle | `ADBE Circle` |  |  |  |  |  |  |  | 2 | 1 |  |
| Generate | Ellipse | `ADBE ELLIPSE` |  |  |  |  |  |  |  |  |  |  |
| Generate | Eyedropper Fill | `ADBE Eyedropper Fill` |  |  |  |  |  |  |  | 1 |  |  |
| Generate | Fill | `ADBE Fill` |  |  |  |  |  |  |  |  |  |  |
| Generate | Fractal | `ADBE Fractal` |  |  |  |  |  |  | 2 | 1 |  |  |
| Generate | Gradient Ramp | `ADBE Ramp` |  |  |  | 1 |  |  |  |  |  |  |
| Generate | Grid | `ADBE Grid` |  |  |  |  |  |  |  | 1 | 1 |  |
| Generate | Lens Flare | `ADBE Lens Flare` |  |  |  |  |  |  |  |  |  |  |
| Generate | Paint Bucket | `ADBE Paint Bucket` |  |  |  |  |  |  |  | 1 |  |  |
| Generate | Radio Waves | `APC Radio Waves` |  | 1 |  |  |  |  | 2 | 2 |  |  |
| Generate | Scribble | `ADBE Scribble Fill` |  |  |  |  |  |  |  |  |  |  |
| Generate | Stroke | `ADBE Stroke` |  |  |  |  |  |  |  |  |  |  |
| Generate | Vegas | `APC Vegas` |  | 1 |  |  |  |  |  |  |  |  |
| Generate | Write-on | `ADBE Write-on` |  |  |  |  |  |  |  |  |  |  |
| Immersive Video | VR Blur | `Mettle SkyBox Blur` |  |  |  |  |  |  | 1 |  |  |  |
| Immersive Video | VR Chromatic Aberrations | `Mettle SkyBox Chromatic Aberrat` |  |  |  |  |  |  | 1 | 4 |  |  |
| Immersive Video | VR Color Gradients | `Mettle SkyBox Color Gradients` |  |  |  |  |  |  | 1 | 2 |  |  |
| Immersive Video | VR Converter | `Mettle SkyBox Converter` |  |  |  |  |  |  |  | 4 |  |  |
| Immersive Video | VR De-Noise | `Mettle SkyBox Denoise` |  |  |  |  |  |  | 2 |  |  |  |
| Immersive Video | VR Digital Glitch | `Mettle SkyBox Digital Glitch` |  |  |  |  |  |  | 1 | 2 |  |  |
| Immersive Video | VR Fractal Noise | `Mettle SkyBox Fractal Noise` |  |  |  |  |  |  | 1 | 6 |  |  |
| Immersive Video | VR Glow | `Mettle SkyBox Glow` |  |  |  |  |  |  | 1 |  |  |  |
| Immersive Video | VR Plane to Sphere | `Mettle SkyBox Project 2D` |  |  |  |  |  |  | 1 | 6 |  |  |
| Immersive Video | VR Rotate Sphere | `Mettle SkyBox Rotate Sphere` |  |  |  |  |  |  | 1 | 3 |  |  |
| Immersive Video | VR Sharpen | `Mettle SkyBox Sharpen` |  |  |  |  |  |  | 1 |  |  |  |
| Immersive Video | VR Sphere To Plane | `Mettle SkyBox Viewer` |  |  |  |  |  |  |  | 4 |  |  |
| Keying | Advanced Spill Suppressor | `ADBE Spill2` |  |  |  |  |  |  |  | 3 | 1 |  |
| Keying | CC Simple Wire Removal | `CC Simple Wire Removal` |  |  |  |  |  |  |  |  |  |  |
| Keying | Color Difference Key | `ADBE Color Difference Key` |  |  |  |  |  |  | 1 | 13 |  |  |
| Keying | Color Range | `ADBE Color Range` |  |  |  |  |  |  |  |  |  |  |
| Keying | Difference Matte | `ADBE Difference Matte2` |  | 1 |  |  |  |  |  |  |  |  |
| Keying | Extract | `ADBE Extract` |  |  |  |  |  |  |  |  |  |  |
| Keying | Inner/Outer Key | `ADBE ATG Extract` | BAE 没有 | | | | | | | | | |
| Keying | Key Cleaner | `ADBE KeyCleaner` |  |  |  |  |  |  |  |  |  |  |
| Keying | Keylight (1.2) | `Keylight 906` |  |  |  |  |  |  |  |  |  |  |
| Keying | Linear Color Key | `ADBE Linear Color Key2` |  |  |  |  |  |  |  | 1 |  |  |
| Keying | Unmult | `ADBE Unmult` |  |  |  |  |  |  |  | 1 |  |  |
| Matte | Matte Choker | `ADBE Matte Choker` |  |  |  |  |  |  |  |  |  |  |
| Matte | Refine Hard Matte | `ADBE RefineRBMatte` |  |  |  |  |  |  |  |  |  |  |
| Matte | Refine Soft Matte | `ADBE RefineMatte2` |  |  |  |  |  |  |  |  |  |  |
| Matte | Simple Choker | `ADBE Simple Choker` |  |  |  |  |  |  |  |  |  |  |
| Noise & Grain | Add Grain | `VISINF Grain Implant` |  |  |  |  |  |  | 1 | 1 |  |  |
| Noise & Grain | Dust & Scratches | `ADBE Dust & Scratches` |  |  |  |  |  |  |  | 1 |  |  |
| Noise & Grain | Fractal Noise | `ADBE Fractal Noise` |  |  |  |  |  |  |  | 1 | 1 |  |
| Noise & Grain | Match Grain | `VISINF Grain Duplication` |  | 2 |  |  |  |  |  | 6 |  |  |
| Noise & Grain | Median | `ADBE PS Median` |  |  |  |  |  |  |  |  |  |  |
| Noise & Grain | Median (Legacy) | `ADBE Median` |  |  |  |  |  |  |  |  |  |  |
| Noise & Grain | Noise | `ADBE Noise2` |  |  |  |  |  |  |  |  |  |  |
| Noise & Grain | Noise Alpha | `ADBE Noise Alpha2` |  |  |  |  |  |  |  | 2 | 1 |  |
| Noise & Grain | Noise HLS | `ADBE Noise HLS2` |  |  |  |  |  |  |  |  |  |  |
| Noise & Grain | Noise HLS Auto | `ADBE Noise HLS Auto2` |  |  |  |  |  |  |  |  |  |  |
| Noise & Grain | Remove Grain | `VISINF Grain Removal` |  | 1 |  |  |  |  |  | 5 |  |  |
| Noise & Grain | Turbulent Noise | `ADBE AIF Perlin Noise 3D` |  |  |  |  |  |  | 2 | 2 | 2 |  |
| Obsolete | Basic 3D | `ADBE Basic 3D` |  |  |  |  |  |  |  |  |  |  |
| Obsolete | Color Key | `ADBE Color Key` |  |  |  |  |  |  |  |  |  |  |
| Obsolete | Gaussian Blur (Legacy) | `ADBE Gaussian Blur` |  |  |  |  |  |  |  |  |  |  |
| Obsolete | Lightning | `ADBE Lightning` |  |  |  |  |  |  |  | 4 |  |  |
| Obsolete | Luma Key | `ADBE Luma Key` |  |  |  |  |  |  |  |  |  |  |
| Obsolete | Reduce Interlace Flicker | `ADBE Reduce Interlace Flicker` |  |  |  |  |  |  |  |  |  |  |
| Obsolete | Spill Suppressor | `ADBE Spill Suppressor` |  |  |  |  |  |  |  | 1 |  |  |
| Obsolete | mocha shape | `ISL MochaShapeImporter` | BAE 没有 | | | | | | | | | |
| Perspective | 3D Camera Tracker | `ADBE 3D Tracker` |  |  |  | 5 |  |  |  |  |  |  |
| Perspective | 3D Glasses | `ADBE 3D Glasses2` |  |  |  |  |  |  | 1 |  |  |  |
| Perspective | Bevel Alpha | `ADBE Bevel Alpha` |  |  |  |  |  |  |  |  |  |  |
| Perspective | Bevel Edges | `ADBE Bevel Edges` |  |  |  |  |  |  |  |  |  |  |
| Perspective | CC Cylinder | `CC Cylinder` |  |  |  |  |  |  |  |  |  |  |
| Perspective | CC Environment | `CC Environment` |  | 1 |  |  |  |  |  |  |  |  |
| Perspective | CC Sphere | `CC Sphere` |  | 1 |  |  |  |  |  |  |  |  |
| Perspective | CC Spotlight | `CC Spotlight` |  | 1 |  |  |  |  |  |  |  |  |
| Perspective | Drop Shadow | `ADBE Drop Shadow` |  |  |  |  |  |  |  |  |  |  |
| Perspective | Radial Shadow | `ADBE Radial Shadow` |  |  |  |  |  |  |  |  |  |  |
| Simulation | CC Ball Action | `CC Ball Action` |  |  |  |  |  |  |  |  |  |  |
| Simulation | CC Bubbles | `CC Bubbles` |  |  |  |  |  |  |  |  |  |  |
| Simulation | CC Drizzle | `CC Drizzle` |  |  |  |  |  |  |  |  |  |  |
| Simulation | CC Hair | `CC Hair` |  | 1 |  |  |  |  |  |  |  |  |
| Simulation | CC Mr. Mercury | `CC Mr. Mercury` |  |  |  |  |  |  |  |  |  |  |
| Simulation | CC Particle Systems II | `CC Particle Systems II` |  |  |  |  |  |  |  |  |  |  |
| Simulation | CC Particle World | `CC Particle World` |  |  |  |  |  |  |  |  |  |  |
| Simulation | CC Pixel Polly | `CC Pixel Polly` |  |  |  |  |  |  |  |  |  |  |
| Simulation | CC Rainfall | `CSRainfall` |  |  |  |  |  |  |  |  |  |  |
| Simulation | CC Scatterize | `CC Scatterize` |  |  |  |  |  |  |  |  |  |  |
| Simulation | CC Snowfall | `CSSnowfall` |  |  |  |  |  |  |  |  |  |  |
| Simulation | CC Star Burst | `CC Star Burst` |  |  |  |  |  |  |  |  |  |  |
| Simulation | Card Dance | `APC CardDanceCam` |  |  |  |  |  |  | 10 | 5 |  |  |
| Simulation | Caustics | `APC Caustics` |  | 3 |  |  |  |  | 3 | 4 |  |  |
| Simulation | Foam | `APC Foam` |  | 3 |  |  |  |  | 2 | 1 |  |  |
| Simulation | Particle Playground | `ADBE Playgnd` |  | 9 |  |  |  |  | 14 | 37 |  |  |
| Simulation | Shatter | `APC Shatter` |  |  |  |  |  |  | 3 | 6 |  |  |
| Simulation | Wave World | `APC Wave World` |  | 1 |  |  |  |  | 1 | 1 |  |  |
| Stylize | Brush Strokes | `ADBE Brush Strokes` |  |  |  |  |  |  | 1 |  |  |  |
| Stylize | CC Block Load | `CS BlockLoad` |  |  |  |  |  |  |  |  |  |  |
| Stylize | CC Burn Film | `CC Burn Film` |  |  |  |  |  |  |  |  |  |  |
| Stylize | CC Glass | `CC Glass` |  | 1 |  |  |  |  |  |  |  |  |
| Stylize | CC HexTile | `CS HexTile` |  |  |  |  |  |  |  |  |  |  |
| Stylize | CC Kaleida | `CC Kaleida` |  |  |  |  |  |  |  |  |  |  |
| Stylize | CC Mr. Smoothie | `CC Mr. Smoothie` |  | 1 |  |  |  |  |  |  |  |  |
| Stylize | CC Plastic | `CC Plastic` |  | 1 |  |  |  |  |  |  |  |  |
| Stylize | CC RepeTile | `CC RepeTile` |  |  |  |  |  |  |  |  |  |  |
| Stylize | CC Threshold | `CC Threshold` |  |  |  |  |  |  |  |  |  |  |
| Stylize | CC Threshold RGB | `CC Threshold RGB` |  |  |  |  |  |  |  |  |  |  |
| Stylize | CC Vignette | `CS Vignette` |  |  |  |  |  |  |  |  |  |  |
| Stylize | Cartoon | `ADBE Cartoonify` |  |  |  |  |  |  |  |  |  |  |
| Stylize | Color Emboss | `ADBE Color Emboss` |  |  |  |  |  |  |  |  |  |  |
| Stylize | Emboss | `ADBE Emboss` |  |  |  |  |  |  |  |  |  |  |
| Stylize | Find Edges | `ADBE Find Edges` |  |  |  |  |  |  |  |  |  |  |
| Stylize | Glow | `ADBE Glo2` |  |  |  |  |  |  | 1 |  |  |  |
| Stylize | Mosaic | `ADBE Mosaic` |  |  |  |  |  |  |  |  |  |  |
| Stylize | Motion Tile | `ADBE Tile` |  |  |  |  |  |  |  |  |  |  |
| Stylize | Posterize | `ADBE Posterize` |  |  |  |  |  |  |  |  |  |  |
| Stylize | Roughen Edges | `ADBE Roughen Edges` |  |  |  |  |  |  |  |  |  |  |
| Stylize | Scatter | `ADBE Scatter` |  |  |  |  |  |  |  |  |  |  |
| Stylize | Strobe Light | `ADBE Strobe` |  |  |  |  |  |  |  |  |  |  |
| Stylize | Texturize | `ADBE Texturize` |  | 1 |  |  |  |  |  |  |  |  |
| Stylize | Threshold | `ADBE Threshold2` |  |  |  |  |  |  |  |  |  |  |
| Text | Timecode | `ADBE Timecode` |  |  |  |  |  |  | 1 |  |  |  |
| Time | CC Force Motion Blur | `CC Force Motion Blur` |  |  |  |  |  |  |  |  |  |  |
| Time | CC Wide Time | `CC Wide Time` |  |  |  |  |  |  |  |  |  |  |
| Time | Echo | `ADBE Echo` |  |  |  |  |  |  |  |  |  |  |
| Time | Pixel Motion Blur | `ADBE OFMotionBlur` |  |  |  |  |  |  |  |  |  |  |
| Time | Posterize Time | `ADBE Posterize Time` |  |  |  |  |  |  |  |  |  |  |
| Time | Time Difference | `ADBE Difference` |  |  |  |  |  |  |  |  |  |  |
| Time | Time Displacement | `ADBE Time Displacement` |  | 1 |  |  |  |  |  |  |  |  |
| Time | Timewarp | `ADBE Timewarp` |  |  |  |  |  |  |  |  |  |  |
| Transition | Block Dissolve | `ADBE Block Dissolve` |  |  |  |  |  |  |  |  |  |  |
| Transition | CC Glass Wipe | `CC Glass Wipe` |  | 2 |  |  |  |  |  |  |  |  |
| Transition | CC Grid Wipe | `CC Grid Wipe` |  |  |  |  |  |  |  |  |  |  |
| Transition | CC Image Wipe | `CC Image Wipe` |  | 1 |  |  |  |  |  |  |  |  |
| Transition | CC Jaws | `CC Jaws` |  |  |  |  |  |  |  |  |  |  |
| Transition | CC Light Wipe | `CC Light Wipe` |  |  |  |  |  |  |  |  |  |  |
| Transition | CC Line Sweep | `CS LineSweep` |  |  |  |  |  |  |  |  |  |  |
| Transition | CC Radial ScaleWipe | `CC Radial ScaleWipe` |  |  |  |  |  |  |  |  |  |  |
| Transition | CC Scale Wipe | `CC Scale Wipe` |  |  |  |  |  |  |  |  |  |  |
| Transition | CC Twister | `CC Twister` |  | 1 |  |  |  |  |  |  |  |  |
| Transition | CC WarpoMatic | `CC WarpoMatic` |  | 1 |  |  |  |  |  |  |  |  |
| Transition | Card Wipe | `APC CardWipeCam` |  | 2 |  |  |  |  | 3 | 10 |  |  |
| Transition | Gradient Wipe | `ADBE Gradient Wipe` |  | 1 |  |  |  |  |  |  |  |  |
| Transition | Iris Wipe | `ADBE IRIS_WIPE` |  |  |  |  |  |  |  |  |  |  |
| Transition | Linear Wipe | `ADBE Linear Wipe` |  |  |  |  |  |  |  |  |  |  |
| Transition | Radial Wipe | `ADBE Radial Wipe` |  |  |  |  |  |  |  |  |  |  |
| Transition | Venetian Blinds | `ADBE Venetian Blinds` |  |  |  |  |  |  |  |  |  |  |
| Utility | CC Overbrights | `CC Overbrights` |  |  |  |  |  |  |  |  |  |  |
| Utility | Cineon Converter | `ADBE Cineon Converter2` |  |  |  |  |  |  |  |  |  |  |
| Utility | Color Profile Converter | `ADBE ProfileToProfile` |  |  |  |  |  |  | 3 | 1 |  |  |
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
| 菜单项 | 1 | 3D Channel: AE ['Z-Depth', 'Object ID', 'Texture UV', 'Surface Normals', 'Coverage', 'Background RGB', 'Unclamped RGB', 'Material ID'], BAE ['Z Depth', 'Object ID', 'Texture UV', 'Surface Normals', 'Coverage', 'Background RGB', 'Unclamped RGB', 'Material ID'] |
| 英文名 | 4 | AE “Anti-alias”, BAE “Antialias” |

### Fog 3D (`ADBE FOG_3D`)

| 项 | id | 说明 |
|---|---:|---|
| 多参数 | 65543 | Input Stage (popup) |

### Compressor (`ADBE Aud Compressor`)

| 项 | id | 说明 |
|---|---:|---|
| 英文名 | 3 | AE “Knee (db)”, BAE “Knee (dB)” |
| 英文名 | 8 | AE “Output Limit (dB)”, BAE “Output Ceiling (dB)” |

### Delay (`ADBE Aud Delay`)

| 项 | id | 说明 |
|---|---:|---|
| 英文名 | 1 | AE “Delay Time (milliseconds)”, BAE “Delay Time (ms)” |

### Distortion (`ADBE Aud Distortion`)

| 项 | id | 说明 |
|---|---:|---|
| 英文名 | 9 | AE “Amp”, BAE “Amplify” |
| 英文名 | 6 | AE “Resolution (bit)”, BAE “Resolution (bits)” |

### Flange & Chorus (`ADBE Aud_Flange`)

| 项 | id | 说明 |
|---|---:|---|
| 英文名 | 7 | AE “Stereo Voices”, BAE “Stereo” |

### Tone (`ADBE Aud Tone`)

| 项 | id | 说明 |
|---|---:|---|
| 英文名 | 1 | AE “Waveform options”, BAE “Waveform Options” |
| 菜单项 | 1 | Waveform Options: AE ['Sine', 'Triangle', 'Saw', 'Square', 'White Noise'], BAE ['Sine', 'Triangle', 'Sawtooth', 'Square', 'White Noise'] |

### CC Vector Blur (`CC Vector Blur`)

| 项 | id | 说明 |
|---|---:|---|
| 多参数 | 65541 | Input Stage (popup) |

### Camera Lens Blur (`ADBE Camera Lens Blur`)

| 项 | id | 说明 |
|---|---:|---|
| 多参数 | 65546 | Input Stage (popup) |
| 英文名 | 16 | AE “Highlight”, BAE “Highlights” |
| 英文名 | 20 | AE “Highlight”, BAE “Highlights” |
| 英文名 | 21 | AE “Edge Behavior”, BAE “Repeat Edge Pixels” |

### Channel Blur (`ADBE Channel Blur`)

| 项 | id | 说明 |
|---|---:|---|
| 英文名 | 5 | AE “Edge Behavior”, BAE “Repeat Edge Pixels” |

### Compound Blur (`ADBE Compound Blur`)

| 项 | id | 说明 |
|---|---:|---|
| 多参数 | 65537 | Input Stage (popup) |

### Radial Blur (`ADBE Radial Blur`)

| 项 | id | 说明 |
|---|---:|---|
| 类型 | 5 | : AE group end, BAE button |

### Arithmetic (`ADBE Arithmetic`)

| 项 | id | 说明 |
|---|---:|---|
| 菜单项 | 1 | Operator: AE ['And', 'Or', 'Xor', 'Add', 'Subtract', 'Difference', 'Min', 'Max', 'Block Above', 'Block Below', 'Slice', 'Multiply', 'Screen'], BAE ['And', 'Or', 'Xor', 'Add', 'Subtract', 'Difference', 'Minimum', 'Maximum', 'Block Above', 'Block Below', 'Slice', 'Multiply', 'Screen'] |
| 英文名 | 5 | AE “Clipping”, BAE “Clip” |

### Blend (`ADBE Blend`)

| 项 | id | 说明 |
|---|---:|---|
| 多参数 | 65537 | Input Stage (popup) |

### CC Composite (`CS Composite`)

| 项 | id | 说明 |
|---|---:|---|
| 多参数 | 65540 | Input Stage (popup) |

### Calculations (`ADBE Calculations`)

| 项 | id | 说明 |
|---|---:|---|
| 多参数 | 65542 | Input Stage (popup) |
| 菜单项 | 12 | Blending Mode: AE ['Normal', 'Copy', 'Darken', 'Multiply', 'Color Burn', 'Classic Color Burn', 'Add', 'Lighten', 'Screen', 'Color Dodge', 'Classic Color Dodge', 'Overlay', 'Soft Light', 'Hard Light', 'Linear Light', 'Vivid Light', 'Pin Light', 'Difference', 'Classic Difference', 'Exclusion', 'Hue', 'Saturation', 'Color', 'Luminosity', 'Stencil Alpha', 'Stencil Luma', 'Silhouette Alpha', 'Silhouette Luma', 'Alpha Add', 'Luminescent Add'], BAE ['Normal', 'Copy', '(-', 'Darken', 'Multiply', 'Color Burn', 'Classic Color Burn', '(-', 'Add', 'Lighten', 'Screen', 'Color Dodge', 'Classic Color Dodge', '(-', 'Overlay', 'Soft Light', 'Hard Light', 'Linear Light', 'Vivid Light', 'Pin Light', '(-', 'Difference', 'Classic Difference', 'Exclusion', '(-', 'Hue', 'Saturation', 'Color', 'Luminosity', '(-', 'Stencil Alpha', 'Stencil Luma', 'Silhouette Alpha', 'Silhouette Luma', '(-', 'Alpha Add', 'Luminescent Premul'] |

### Channel Combiner (`ADBE Channel Combiner`)

| 项 | id | 说明 |
|---|---:|---|
| 多参数 | 65539 | Input Stage (popup) |
| 英文名 | 2 | AE “Use 2nd Layer”, BAE “Use Second Layer” |
| 菜单项 | 5 | From: AE ['RGB to HLS', 'HLS to RGB', 'RGB to YUV', 'YUV to RGB', 'Straight to Premultiplied', 'Red', 'Green', 'Blue', 'Alpha', 'Hue', 'Lightness', 'Luminance', 'Saturation', 'Saturation Multiplied', 'Min RGB', 'Max RGB'], BAE ['RGB to HLS', 'HLS to RGB', 'RGB to YUV', 'YUV to RGB', 'Straight to Premultiplied', '(-', 'Red', 'Green', 'Blue', 'Alpha', '(-', 'Hue', 'Lightness', 'Luminance', 'Saturation', 'Saturation (Composite)', '(-', 'Minimum RGB', 'Maximum RGB'] |
| 菜单项 | 6 | To: AE ['Red', 'Green', 'Blue', 'Alpha', 'Hue', 'Lightness', 'Saturation', 'Red only', 'Green only', 'Blue only', 'Alpha only', 'Hue only', 'Lightness only', 'Saturation only'], BAE ['Red', 'Green', 'Blue', 'Alpha', '(-', 'Hue', 'Lightness', 'Saturation', '(-', 'Red Only', 'Green Only', 'Blue Only', 'Alpha Only', '(-', 'Hue Only', 'Lightness Only', 'Saturation Only'] |

### Compound Arithmetic (`ADBE Compound Arithmetic`)

| 项 | id | 说明 |
|---|---:|---|
| 多参数 | 65537 | Input Stage (popup) |
| 菜单项 | 2 | Operator: AE ['Copy', 'Add', 'Subtract', 'Multiply', 'Difference', 'And', 'Or', 'Xor', 'Lighter', 'Darker', 'Minimum', 'Maximum', 'Screen', 'Overlay', 'Hard Light'], BAE ['Copy', 'Add', 'Subtract', 'Multiply', 'Difference', 'And', 'Or', 'Xor', 'Lighten', 'Darken', 'Minimum', 'Maximum', 'Screen', 'Overlay', 'Hard Light'] |

### Remove Color Matting (`ADBE Remove Color Matting`)

| 项 | id | 说明 |
|---|---:|---|
| 英文名 | 2 | AE “Clipping”, BAE “Clip” |

### Set Channels (`ADBE Set Channels`)

| 项 | id | 说明 |
|---|---:|---|
| 多参数 | 65537 | Input Stage (popup) |
| 多参数 | 65539 | Input Stage (popup) |
| 多参数 | 65541 | Input Stage (popup) |
| 多参数 | 65543 | Input Stage (popup) |
| 英文名 | 2 | AE “Set Red To Source 1’s”, BAE “Set Red to Source 1” |
| 菜单项 | 2 | Set Red to Source 1: AE ['Red', 'Green', 'Blue', 'Alpha', 'Luminance', 'Hue', 'Lightness', 'Saturation', 'Full', 'Off'], BAE ['Red', 'Green', 'Blue', 'Alpha', 'Luminance', 'Hue', 'Lightness', 'Saturation', 'Full On', 'Full Off'] |
| 英文名 | 4 | AE “Set Green To Source 2’s”, BAE “Set Green to Source 2” |
| 菜单项 | 4 | Set Green to Source 2: AE ['Red', 'Green', 'Blue', 'Alpha', 'Luminance', 'Hue', 'Lightness', 'Saturation', 'Full', 'Off'], BAE ['Red', 'Green', 'Blue', 'Alpha', 'Luminance', 'Hue', 'Lightness', 'Saturation', 'Full On', 'Full Off'] |
| 英文名 | 6 | AE “Set Blue To Source 3’s”, BAE “Set Blue to Source 3” |
| 菜单项 | 6 | Set Blue to Source 3: AE ['Red', 'Green', 'Blue', 'Alpha', 'Luminance', 'Hue', 'Lightness', 'Saturation', 'Full', 'Off'], BAE ['Red', 'Green', 'Blue', 'Alpha', 'Luminance', 'Hue', 'Lightness', 'Saturation', 'Full On', 'Full Off'] |
| 英文名 | 8 | AE “Set Alpha To Source 4’s”, BAE “Set Alpha to Source 4” |
| 菜单项 | 8 | Set Alpha to Source 4: AE ['Red', 'Green', 'Blue', 'Alpha', 'Luminance', 'Hue', 'Lightness', 'Saturation', 'Full', 'Off'], BAE ['Red', 'Green', 'Blue', 'Alpha', 'Luminance', 'Hue', 'Lightness', 'Saturation', 'Full On', 'Full Off'] |

### Set Matte (`ADBE Set Matte3`)

| 项 | id | 说明 |
|---|---:|---|
| 多参数 | 65537 | Input Stage (popup) |

### Change to Color (`ADBE Change To Color`)

| 项 | id | 说明 |
|---|---:|---|
| 英文名 | 11 | AE “Saturation”, BAE “” |
| 中文名 | 11 | AE “饱和度”, BAE “—” |

### Channel Mixer (`ADBE CHANNEL MIXER`)

| 项 | id | 说明 |
|---|---:|---|
| 英文名 | 1 | AE “Red-Red”, BAE “Red - Red” |
| 英文名 | 2 | AE “Red-Green”, BAE “Red - Green” |
| 英文名 | 3 | AE “Red-Blue”, BAE “Red - Blue” |
| 英文名 | 4 | AE “Red-Const”, BAE “Red - Const” |
| 英文名 | 5 | AE “Green-Red”, BAE “Green - Red” |
| 英文名 | 6 | AE “Green-Green”, BAE “Green - Green” |
| 英文名 | 7 | AE “Green-Blue”, BAE “Green - Blue” |
| 英文名 | 8 | AE “Green-Const”, BAE “Green - Const” |
| 英文名 | 9 | AE “Blue-Red”, BAE “Blue - Red” |
| 英文名 | 10 | AE “Blue-Green”, BAE “Blue - Green” |
| 英文名 | 11 | AE “Blue-Blue”, BAE “Blue - Blue” |
| 英文名 | 12 | AE “Blue-Const”, BAE “Blue - Const” |

### Color Link (`ADBE Color Link`)

| 项 | id | 说明 |
|---|---:|---|
| 多参数 | 65537 | Input Stage (popup) |
| 菜单项 | 2 | Sample: AE ['Average', 'Median', 'Brightest', 'Darkest', 'Max RGB', 'Min RGB', 'Average Alpha', 'Median Alpha', 'Max Alpha', 'Min Alpha'], BAE ['Average', 'Median', 'Brightest', 'Darkest', 'Max RGB', 'Min RGB', '(-', 'Alpha Average', 'Alpha Median', 'Alpha Max', 'Alpha Min'] |

### Exposure (`ADBE Exposure2`)

| 项 | id | 说明 |
|---|---:|---|
| 英文名 | 1 | AE “Channels:”, BAE “Channels” |
| 英文名 | 6 | AE “Master”, BAE “” |
| 中文名 | 6 | AE “主”, BAE “—” |
| 英文名 | 11 | AE “Red”, BAE “” |
| 中文名 | 11 | AE “红色”, BAE “—” |
| 英文名 | 16 | AE “Green”, BAE “” |
| 中文名 | 16 | AE “绿色”, BAE “—” |
| 英文名 | 21 | AE “Blue”, BAE “” |
| 中文名 | 21 | AE “蓝色”, BAE “—” |

### Levels (`ADBE Easy Levels2`)

| 项 | id | 说明 |
|---|---:|---|
| 英文名 | 1 | AE “Channel:”, BAE “Channel” |

### Levels (Individual Controls) (`ADBE Pro Levels2`)

| 项 | id | 说明 |
|---|---:|---|
| 英文名 | 1 | AE “Channel:”, BAE “Channel” |
| 英文名 | 9 | AE “RGB”, BAE “” |
| 中文名 | 9 | AE “RGB”, BAE “—” |
| 英文名 | 16 | AE “Red”, BAE “” |
| 中文名 | 16 | AE “红色”, BAE “—” |
| 英文名 | 23 | AE “Green”, BAE “” |
| 中文名 | 23 | AE “绿色”, BAE “—” |
| 英文名 | 30 | AE “Blue”, BAE “” |
| 中文名 | 30 | AE “蓝色”, BAE “—” |
| 英文名 | 37 | AE “Alpha”, BAE “” |
| 中文名 | 37 | AE “Alpha”, BAE “—” |

### Lumetri Color (`ADBE Lumetri`)

| 项 | id | 说明 |
|---|---:|---|
| 多参数 | 1001 | Shadow Tint (color) |
| 多参数 | 1002 | Highlight Tint (color) |
| 多参数 | 1003 | Shadows (color) |
| 多参数 | 1004 | Midtones (color) |
| 多参数 | 1005 | Highlights (color) |
| 多参数 | 1013 | Shadow Luminance (slider) |
| 多参数 | 1014 | Midtone Luminance (slider) |
| 多参数 | 1015 | Highlight Luminance (slider) |
| 多参数 | 1006 | Hue Range (slider) |
| 多参数 | 1007 | Saturation Range (slider) |
| 多参数 | 1008 | Lightness Range (slider) |
| 多参数 | 1017 | Has Key Selection (checkbox) |
| 多参数 | 1009 | Falloff (slider) |
| 多参数 | 1016 | Correction Color (color) |
| 英文名 | 64 | AE “HDR Specular”, BAE “HDR Highlights” |
| 英文名 | 39 | AE “RGB Curve”, BAE “RGB Curves” |
| 英文名 | 113 | AE “Hue (vs Sat) Selector”, BAE “Hue vs Sat Picker” |
| 英文名 | 114 | AE “Hue (vs Hue) Selector”, BAE “Hue vs Hue Picker” |
| 英文名 | 115 | AE “Hue (vs Luma) Selector”, BAE “Hue vs Luma Picker” |
| 英文名 | 116 | AE “Luma (vs Sat) Selector”, BAE “Luma vs Sat Picker” |
| 英文名 | 117 | AE “Sat (vs Sat) Selector”, BAE “Sat vs Sat Picker” |
| 英文名 | 47 | AE “Wheels”, BAE “Color Wheels” |
| 英文名 | 70 | AE “Set color”, BAE “Set Color” |
| 英文名 | 71 | AE “Add color”, BAE “Add Color” |
| 英文名 | 72 | AE “Remove color”, BAE “Remove Color” |
| 英文名 | 83 | AE “Blur”, BAE “模糊” |
| 英文名 | 85 | AE “Color Wheels”, BAE “Color Wheel” |
| 英文名 | 91 | AE “Saturation”, BAE “饱和度” |
| 英文名 | 57 | AE “Custom Layer”, BAE “Custom Layers” |
| 英文名 | 97 | AE “Legacy Tone And Saturation”, BAE “Legacy Hue and Saturation” |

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

### Photo Filter (`ADBE PhotoFilterPS`)

| 项 | id | 说明 |
|---|---:|---|
| 菜单项 | 1 | Filter: AE ['Warming Filter (85)', 'Warming Filter (LBA)', 'Warming Filter (81)', 'Cooling Filter (80)', 'Cooling Filter (LBB)', 'Cooling Filter (82)', 'Red', 'Orange', 'Yellow', 'Green', 'Cyan', 'Blue ', 'Violet', 'Magenta', 'Sepia', 'Deep Red', 'Deep Blue', 'Deep Emerald', 'Deep Yellow', 'Underwater', 'Custom'], BAE ['Warming Filter (85)', 'Warming Filter (LBA)', 'Warming Filter (81)', 'Cooling Filter (80)', 'Cooling Filter (LBB)', 'Cooling Filter (82)', 'Red', 'Orange', 'Yellow', 'Green', 'Cyan', 'Blue', 'Violet', 'Magenta', 'Sepia', 'Deep Red', 'Deep Blue', 'Deep Emerald', 'Deep Yellow', 'Underwater', '(-', 'Custom'] |

### Tint (`ADBE Tint`)

| 项 | id | 说明 |
|---|---:|---|
| 类型 | 4 | Swap Colors: AE group end, BAE button |

### Video Limiter (`ADBE DigitalVideoLimiter`)

| 项 | id | 说明 |
|---|---:|---|
| 菜单项 | 1 | Clip Level: AE ['100 IRE (SMPTE range)', '103 IRE', '105 IRE (EBU R103 Preferred)', '109 IRE (SDI limit)'], BAE ['100 IRE (SMPTE Range)', '103 IRE', '105 IRE (EBU R103 Preferred)', '109 IRE (SDI Limit)'] |
| 英文名 | 2 | AE “Compression before clipping”, BAE “Compression Before Clipping” |

### CC Blobbylize (`CC Blobbylize`)

| 项 | id | 说明 |
|---|---:|---|
| 多参数 | 65538 | Input Stage (popup) |

### CC Page Turn (`CC Page Turn`)

| 项 | id | 说明 |
|---|---:|---|
| 多参数 | 65541 | Input Stage (popup) |

### Detail-preserving Upscale (`ADBE Upscale`)

| 项 | id | 说明 |
|---|---:|---|
| 类型 | 3 | : AE group end, BAE button |
| 类型 | 4 | : AE group end, BAE button |

### Displacement Map (`ADBE Displacement Map`)

| 项 | id | 说明 |
|---|---:|---|
| 多参数 | 65537 | Input Stage (popup) |

### Magnify (`ADBE Magnify`)

| 项 | id | 说明 |
|---|---:|---|
| 菜单项 | 11 | Link: AE ['None', 'Size To Magnification', 'Size & Feather To Magnification'], BAE ['None', 'Size to Magnification', 'Size and Feather to Magnification'] |
| 英文名 | 8 | AE “Scaling”, BAE “Scale” |

### Warp (`ADBE WRPMESH`)

| 项 | id | 说明 |
|---|---:|---|
| 菜单项 | 1 | Warp Style: AE ['Arc', 'Arc Lower', 'Arc Upper', 'Arch', 'Bulge', 'Shell Lower', 'Shell Upper', 'Flag', 'Wave', 'Fish', 'Rise', 'FishEye', 'Inflate', 'Twist', 'Squeeze'], BAE ['Arc', 'Arc Lower', 'Arc Upper', 'Arch', 'Bulge', 'Shell Lower', 'Shell Upper', 'Flag', 'Wave', 'Fish', 'Rise', 'Fisheye', 'Inflate', 'Twist', 'Squeeze'] |

### Warp Stabilizer (`ADBE SubspaceStabilizer`)

| 项 | id | 说明 |
|---|---:|---|
| 类型 | 1 | : AE group end, BAE display |
| 类型 | 11 | : AE group end, BAE display |

### 4-Color Gradient (`ADBE 4ColorGradient`)

| 项 | id | 说明 |
|---|---:|---|
| 英文名 | 12 | AE “Color 4”, BAE “” |
| 中文名 | 12 | AE “颜色 4”, BAE “—” |

### Advanced Lightning (`ADBE Lightning 2`)

| 项 | id | 说明 |
|---|---:|---|
| 菜单项 | 1 | Lightning Type: AE ['Direction', 'Strike', 'Breaking', 'Bouncey', 'Omni', 'Anywhere', 'Vertical', 'Two-Way Strike'], BAE ['Direction', 'Strike', 'Breaking', 'Bouncy', '(-', 'Omni', 'Anywhere', 'Vertical', 'Two-Way Strike'] |
| 英文名 | 3 | AE “Contextual Control”, BAE “Context Control” |
| 英文名 | 9 | AE “Core Color”, BAE “” |
| 中文名 | 9 | AE “核心颜色”, BAE “—” |
| 英文名 | 14 | AE “Glow Color”, BAE “” |
| 中文名 | 14 | AE “发光颜色”, BAE “—” |
| 英文名 | 20 | AE “Composite on Original”, BAE “Composite On Original” |
| 英文名 | 25 | AE “Main Core Collision Only”, BAE “Main Core Collisions Only” |
| 英文名 | 30 | AE “Fork Variation”, BAE “” |
| 中文名 | 30 | AE “分叉变化”, BAE “—” |

### Audio Spectrum (`ADBE AudSpect`)

| 项 | id | 说明 |
|---|---:|---|
| 英文名 | 8 | AE “Frequency bands”, BAE “Frequency Bands” |
| 菜单项 | 20 | Display Options: AE ['Digital', 'Analog lines', 'Analog dots'], BAE ['Digital', 'Analog Lines', 'Analog Dots'] |

### Audio Waveform (`ADBE AudWave`)

| 项 | id | 说明 |
|---|---:|---|
| 菜单项 | 15 | Display Options: AE ['Digital', 'Analog lines', 'Analog dots'], BAE ['Digital', 'Analog Lines', 'Analog Dots'] |

### Cell Pattern (`ADBE Cell Pattern`)

| 项 | id | 说明 |
|---|---:|---|
| 英文名 | 3 | AE “Contextual Slider”, BAE “Context Slider” |
| 英文名 | 10 | AE “Cells Horizontal”, BAE “Horizontal Cells” |
| 英文名 | 11 | AE “Cells Vertical”, BAE “Vertical Cells” |
| 英文名 | 12 | AE “Cells Vertical”, BAE “” |
| 中文名 | 12 | AE “垂直单元格”, BAE “—” |

### Checkerboard (`ADBE Checkerboard`)

| 项 | id | 说明 |
|---|---:|---|
| 英文名 | 9 | AE “Height”, BAE “” |
| 中文名 | 9 | AE “高度”, BAE “—” |

### Circle (`ADBE Circle`)

| 项 | id | 说明 |
|---|---:|---|
| 英文名 | 4 | AE “Contextual Slider”, BAE “Context Slider” |
| 英文名 | 8 | AE “Feather Inner Edge”, BAE “” |
| 中文名 | 8 | AE “羽化内侧边缘”, BAE “—” |

### Eyedropper Fill (`ADBE Eyedropper Fill`)

| 项 | id | 说明 |
|---|---:|---|
| 英文名 | 3 | AE “Average Pixel Colors”, BAE “Average Pixel Color” |

### Fractal (`ADBE Fractal`)

| 项 | id | 说明 |
|---|---:|---|
| 英文名 | 28 | AE “Post-inversion offset”, BAE “Offset After Inversion” |
| 菜单项 | 18 | Palette: AE ['Lightness Gradient', 'Hue Wheel', 'Black And White', 'Solid Color', 'Escape Angle', 'Grayscale', 'Apple ]['], BAE ['Lightness Gradient', 'Hue Wheel', 'Black and White', 'Solid Color', 'Escape Angle', 'Grayscale', 'Apple ]['] |
| 菜单项 | 25 | Oversample Method: AE ['Edge Detect-Fast-May miss pixels', 'Brute Force-Slow-Every pixel'], BAE ['Edge Detect - Fast - May Miss Pixels', 'Brute Force - Slow - Every Pixel'] |

### Gradient Ramp (`ADBE Ramp`)

| 项 | id | 说明 |
|---|---:|---|
| 类型 | 8 | Swap Colors: AE group end, BAE button |

### Grid (`ADBE Grid`)

| 项 | id | 说明 |
|---|---:|---|
| 英文名 | 10 | AE “Height”, BAE “” |
| 中文名 | 10 | AE “高度”, BAE “—” |

### Paint Bucket (`ADBE Paint Bucket`)

| 项 | id | 说明 |
|---|---:|---|
| 英文名 | 5 | AE “Contextual Slider”, BAE “Context Slider” |

### Radio Waves (`APC Radio Waves`)

| 项 | id | 说明 |
|---|---:|---|
| 多参数 | 65554 | Input Stage (popup) |
| 英文名 | 6 | AE “Parameters are set at”, BAE “Parameters Are Set At” |
| 菜单项 | 2 | Wave Type: AE ['Polygon', 'Image Contours', 'Mask'], BAE ['Polygon', 'Image Contour', 'Mask'] |
| 英文名 | 56 | AE “Lifespan (sec) ”, BAE “Lifespan (sec)” |
| 菜单项 | 48 | Profile: AE ['Square', 'Triangle', 'Sawtooth Out', 'Sawtooth In', 'Gaussian', 'Bell', 'Sine'], BAE ['Square', 'Triangle', 'Sawtooth Out', 'Sawtooth In', 'Gaussian', 'Bell', 'Curve'] |

### Vegas (`APC Vegas`)

| 项 | id | 说明 |
|---|---:|---|
| 多参数 | 65538 | Input Stage (popup) |

### VR Blur (`Mettle SkyBox Blur`)

| 项 | id | 说明 |
|---|---:|---|
| 菜单项 | 3 | Frame Layout: AE ['Monoscopic', 'Stereoscopic - Over/Under', 'Stereoscopic - Side-by-Side'], BAE ['Monoscopic', 'Stereoscopic - Over/Under', 'Stereoscopic - Side by Side'] |

### VR Chromatic Aberrations (`Mettle SkyBox Chromatic Aberrat`)

| 项 | id | 说明 |
|---|---:|---|
| 菜单项 | 2 | Frame Layout: AE ['Monoscopic', 'Stereoscopic - Over/Under', 'Stereoscopic - Side-by-Side'], BAE ['Monoscopic', 'Stereoscopic - Over/Under', 'Stereoscopic - Side by Side'] |
| 英文名 | 4 | AE “Aberration (Red)”, BAE “Aberration Red” |
| 英文名 | 5 | AE “Aberration (Green)”, BAE “Aberration Green” |
| 英文名 | 6 | AE “Aberration (Blue)”, BAE “Aberration Blue” |
| 英文名 | 8 | AE “Falloff Invert”, BAE “Invert Falloff” |

### VR Color Gradients (`Mettle SkyBox Color Gradients`)

| 项 | id | 说明 |
|---|---:|---|
| 菜单项 | 2 | Frame Layout: AE ['Monoscopic', 'Stereoscopic - Over/Under', 'Stereoscopic - Side-by-Side'], BAE ['Monoscopic', 'Stereoscopic - Over/Under', 'Stereoscopic - Side by Side'] |
| 英文名 | 3 | AE “Points Number”, BAE “Number of Points” |
| 英文名 | 5 | AE “Gradient Blend”, BAE “Gradient Blending” |

### VR Converter (`Mettle SkyBox Converter`)

| 项 | id | 说明 |
|---|---:|---|
| 英文名 | 10 | AE “FOV”, BAE “Field of View” |
| 英文名 | 6 | AE “Tilt (X axis)”, BAE “Tilt (X Axis)” |
| 英文名 | 7 | AE “Pan (Y axis)”, BAE “Pan (Y Axis)” |
| 英文名 | 8 | AE “Roll (Z axis)”, BAE “Roll (Z Axis)” |

### VR De-Noise (`Mettle SkyBox Denoise`)

| 项 | id | 说明 |
|---|---:|---|
| 菜单项 | 4 | Frame Layout: AE ['Monoscopic', 'Stereoscopic - Over/Under', 'Stereoscopic - Side-by-Side'], BAE ['Monoscopic', 'Stereoscopic - Over/Under', 'Stereoscopic - Side by Side'] |
| 菜单项 | 2 | Noise Type: AE ['Random Valued', 'Salt and Pepper'], BAE ['Random Value', 'Salt and Pepper'] |

### VR Digital Glitch (`Mettle SkyBox Digital Glitch`)

| 项 | id | 说明 |
|---|---:|---|
| 菜单项 | 2 | Frame Layout: AE ['Monoscopic', 'Stereoscopic - Over/Under', 'Stereoscopic - Side-by-Side'], BAE ['Monoscopic', 'Stereoscopic - Over/Under', 'Stereoscopic - Side by Side'] |
| 英文名 | 37 | AE “POI Aspect”, BAE “POI Aspect Ratio” |
| 英文名 | 29 | AE “Noise Quantity”, BAE “Noise Amount” |

### VR Fractal Noise (`Mettle SkyBox Fractal Noise`)

| 项 | id | 说明 |
|---|---:|---|
| 菜单项 | 2 | Frame Layout: AE ['Monoscopic', 'Stereoscopic - Over/Under', 'Stereoscopic - Side-by-Side'], BAE ['Monoscopic', 'Stereoscopic - Over/Under', 'Stereoscopic - Side by Side'] |
| 英文名 | 11 | AE “Tilt (X axis)”, BAE “Tilt (X Axis)” |
| 英文名 | 12 | AE “Pan (Y axis)”, BAE “Pan (Y Axis)” |
| 英文名 | 13 | AE “Roll (Z axis)”, BAE “Roll (Z Axis)” |
| 英文名 | 18 | AE “Sub Tilt (X axis)”, BAE “Sub Tilt (X Axis)” |
| 英文名 | 19 | AE “Sub Pan (Y axis)”, BAE “Sub Pan (Y Axis)” |
| 英文名 | 20 | AE “Sub Roll (Z axis)”, BAE “Sub Roll (Z Axis)” |

### VR Glow (`Mettle SkyBox Glow`)

| 项 | id | 说明 |
|---|---:|---|
| 菜单项 | 8 | Frame Layout: AE ['Monoscopic', 'Stereoscopic - Over/Under', 'Stereoscopic - Side-by-Side'], BAE ['Monoscopic', 'Stereoscopic - Over/Under', 'Stereoscopic - Side by Side'] |

### VR Plane to Sphere (`Mettle SkyBox Project 2D`)

| 项 | id | 说明 |
|---|---:|---|
| 菜单项 | 14 | Frame Layout: AE ['Monoscopic', 'Stereoscopic - Over/Under', 'Stereoscopic - Side-by-Side'], BAE ['Monoscopic', 'Stereoscopic - Over/Under', 'Stereoscopic - Side by Side'] |
| 英文名 | 5 | AE “Source Tilt (X axis)”, BAE “Source Tilt (X Axis)” |
| 英文名 | 6 | AE “Source Pan (Y axis)”, BAE “Source Pan (Y Axis)” |
| 英文名 | 7 | AE “Source Roll (Z axis)”, BAE “Source Roll (Z Axis)” |
| 英文名 | 10 | AE “Projection Tilt (X axis)”, BAE “Projection Tilt (X Axis)” |
| 英文名 | 11 | AE “Projection Pan (Y axis)”, BAE “Projection Pan (Y Axis)” |
| 英文名 | 12 | AE “Projection Roll (Z axis)”, BAE “Projection Roll (Z Axis)” |

### VR Rotate Sphere (`Mettle SkyBox Rotate Sphere`)

| 项 | id | 说明 |
|---|---:|---|
| 菜单项 | 6 | Frame Layout: AE ['Monoscopic', 'Stereoscopic - Over/Under', 'Stereoscopic - Side-by-Side'], BAE ['Monoscopic', 'Stereoscopic - Over/Under', 'Stereoscopic - Side by Side'] |
| 英文名 | 2 | AE “Tilt (X axis)”, BAE “Tilt (X Axis)” |
| 英文名 | 3 | AE “Pan (Y axis)”, BAE “Pan (Y Axis)” |
| 英文名 | 4 | AE “Roll (Z axis)”, BAE “Roll (Z Axis)” |

### VR Sharpen (`Mettle SkyBox Sharpen`)

| 项 | id | 说明 |
|---|---:|---|
| 菜单项 | 3 | Frame Layout: AE ['Monoscopic', 'Stereoscopic - Over/Under', 'Stereoscopic - Side-by-Side'], BAE ['Monoscopic', 'Stereoscopic - Over/Under', 'Stereoscopic - Side by Side'] |

### VR Sphere To Plane (`Mettle SkyBox Viewer`)

| 项 | id | 说明 |
|---|---:|---|
| 英文名 | 4 | AE “Output Frame Ratio”, BAE “Output Frame Aspect Ratio” |
| 英文名 | 6 | AE “Projection Tilt (X axis)”, BAE “Projection Tilt (X Axis)” |
| 英文名 | 7 | AE “Projection Tilt (Y axis)”, BAE “Projection Pan (Y Axis)” |
| 英文名 | 8 | AE “Projection Tilt (Z axis)”, BAE “Projection Roll (Z Axis)” |

### Advanced Spill Suppressor (`ADBE Spill2`)

| 项 | id | 说明 |
|---|---:|---|
| 英文名 | 5 | AE “Desaturate”, BAE “Desaturation” |
| 英文名 | 6 | AE “Spill Range”, BAE “Range” |
| 英文名 | 9 | AE “Luma Correction”, BAE “” |
| 中文名 | 9 | AE “亮度校正”, BAE “—” |

### Color Difference Key (`ADBE Color Difference Key`)

| 项 | id | 说明 |
|---|---:|---|
| 菜单项 | 2 | View: AE ['Source', 'Matte Partial A Uncorrected', 'Matte Partial A Corrected', 'Matte Partial B Uncorrected', 'Matte Partial B Corrected', 'Matte Uncorrected', 'Matte Corrected', 'Final Output', '[A, B, Matte] Corrected, Final'], BAE ['Source', 'Uncorrected Matte Part A', 'Corrected Matte Part A', 'Uncorrected Matte Part B', 'Corrected Matte Part B', 'Uncorrected Matte', 'Corrected Matte', 'Final Output', '(-', 'Corrected [A, B, Matte], Final'] |
| 英文名 | 5 | AE “Partial A In Black”, BAE “Black In Part A” |
| 英文名 | 6 | AE “Partial A In White”, BAE “White In Part A” |
| 英文名 | 7 | AE “Partial A Gamma”, BAE “Gamma Part A” |
| 英文名 | 8 | AE “Partial A Out Black”, BAE “Black Out Part A” |
| 英文名 | 9 | AE “Partial A Out White”, BAE “White Out Part A” |
| 英文名 | 10 | AE “Partial B In Black”, BAE “Black In Part B” |
| 英文名 | 11 | AE “Partial B In White”, BAE “White In Part B” |
| 英文名 | 12 | AE “Partial B Gamma”, BAE “Gamma Part B” |
| 英文名 | 13 | AE “Partial B Out Black”, BAE “Black Out Part B” |
| 英文名 | 14 | AE “Partial B Out White”, BAE “White Out Part B” |
| 英文名 | 15 | AE “Matte In Black”, BAE “Black In Matte” |
| 英文名 | 16 | AE “Matte In White”, BAE “White In Matte” |
| 英文名 | 17 | AE “Matte Gamma”, BAE “Gamma Matte” |

### Difference Matte (`ADBE Difference Matte2`)

| 项 | id | 说明 |
|---|---:|---|
| 多参数 | 65538 | Input Stage (popup) |

### Linear Color Key (`ADBE Linear Color Key2`)

| 项 | id | 说明 |
|---|---:|---|
| 英文名 | 4 | AE “Match colors”, BAE “Match Colors” |

### Unmult (`ADBE Unmult`)

| 项 | id | 说明 |
|---|---:|---|
| 英文名 | 34 | AE “Clip HDR Results”, BAE “Clip HDR Result” |

### Add Grain (`VISINF Grain Implant`)

| 项 | id | 说明 |
|---|---:|---|
| 菜单项 | 57 | Match Color Using: AE ['Off', 'RGB', 'Hue', 'Chroma', 'Luminance', 'Red Channel', 'Green Channel', 'Blue Channel'], BAE ['Off', '(-', 'RGB', 'Hue', 'Chroma', 'Brightness', 'Red Channel', 'Green Channel', 'Blue Channel'] |
| 英文名 | 61 | AE “If Mask Size Differs”, BAE “If Layer Sizes Differ” |

### Dust & Scratches (`ADBE Dust & Scratches`)

| 项 | id | 说明 |
|---|---:|---|
| 英文名 | 3 | AE “Operate on Alpha channel”, BAE “Operate On Alpha Channel” |

### Fractal Noise (`ADBE Fractal Noise`)

| 项 | id | 说明 |
|---|---:|---|
| 英文名 | 28 | AE “Random Seed”, BAE “” |
| 中文名 | 28 | AE “随机植入”, BAE “—” |

### Match Grain (`VISINF Grain Duplication`)

| 项 | id | 说明 |
|---|---:|---|
| 多参数 | 65549 | Input Stage (popup) |
| 多参数 | 65686 | Input Stage (popup) |
| 英文名 | 118 | AE “Compensate for Existing Noise”, BAE “Compensate For Existing Noise” |
| 英文名 | 31 | AE “Monochromatic”, BAE “Monochrome” |
| 英文名 | 218 | AE “Blend with Original”, BAE “Blend With Original” |
| 英文名 | 144 | AE “Matching Color”, BAE “Match Colors” |
| 英文名 | 230 | AE “Masking Layer”, BAE “Mask Layer” |
| 英文名 | 151 | AE “If Mask Size Differs”, BAE “If Layer Sizes Differ” |

### Noise Alpha (`ADBE Noise Alpha2`)

| 项 | id | 说明 |
|---|---:|---|
| 英文名 | 5 | AE “Contextual Control”, BAE “Noise Phase” |
| 英文名 | 9 | AE “Cycle (in Revolutions)”, BAE “” |
| 中文名 | 9 | AE “循环（旋转次数）”, BAE “—” |

### Remove Grain (`VISINF Grain Removal`)

| 项 | id | 说明 |
|---|---:|---|
| 多参数 | 65605 | Input Stage (popup) |
| 英文名 | 118 | AE “Fine Tuning”, BAE “Tweaking” |
| 英文名 | 112 | AE “Blend with Original”, BAE “Blend With Original” |
| 英文名 | 9 | AE “Matching Color”, BAE “Match Colors” |
| 英文名 | 122 | AE “Masking Layer”, BAE “Mask Layer” |
| 英文名 | 70 | AE “If Mask Size Differs”, BAE “If Layer Sizes Differ” |

### Turbulent Noise (`ADBE AIF Perlin Noise 3D`)

| 项 | id | 说明 |
|---|---:|---|
| 菜单项 | 1 | Fractal Type: AE ['Basic', 'Turbulent Smooth', 'Turbulent Basic', 'Turbulent Sharp', 'Dynamic', 'Dynamic Progressive', 'Dynamic Twist', 'Max', 'Smeary', 'Swirly', 'Rocky', 'Cloudy', 'Terrain', 'Subscale', 'Small Bumps', 'Strings', 'Threads'], BAE ['Basic', '(-', 'Turbulent Smooth', 'Turbulent Basic', 'Turbulent Sharp', '(-', 'Dynamic', 'Dynamic Progressive', 'Dynamic Twist', '(-', 'Maximum', 'Smeary', 'Swirly', 'Rocky', 'Cloudy', 'Terrain', 'Subscale', 'Small Bumps', 'Strings', 'Threads'] |
| 英文名 | 19 | AE “Sub Scaling”, BAE “” |
| 中文名 | 19 | AE “子缩放”, BAE “—” |
| 英文名 | 24 | AE “Random Seed”, BAE “” |
| 中文名 | 24 | AE “随机植入”, BAE “—” |
| 菜单项 | 26 | Blending Mode: AE ['None', 'Normal', 'Add', 'Multiply', 'Screen', 'Overlay', 'Soft Light', 'Hard Light', 'Color Dodge', 'Color Burn', 'Darken', 'Lighten', 'Difference', 'Exclusion', 'Hue', 'Saturation', 'Luminosity'], BAE ['None', 'Normal', '(-', 'Add', 'Multiply', 'Screen', 'Overlay', 'Soft Light', 'Hard Light', '(-', 'Color Dodge', 'Color Burn', '(-', 'Darker', 'Lighter', 'Difference', 'Exclusion', '(-', 'Hue', 'Saturation', 'Luminosity'] |

### Lightning (`ADBE Lightning`)

| 项 | id | 说明 |
|---|---:|---|
| 英文名 | 1 | AE “Start point”, BAE “Start Point” |
| 英文名 | 2 | AE “End point”, BAE “End Point” |
| 英文名 | 10 | AE “Branch Seg. Length”, BAE “Branch Segment Length” |
| 英文名 | 25 | AE “Simulation”, BAE “Rerun at Each Frame” |

### Spill Suppressor (`ADBE Spill Suppressor`)

| 项 | id | 说明 |
|---|---:|---|
| 英文名 | 1 | AE “Color To Suppress”, BAE “Color to Suppress” |

### 3D Camera Tracker (`ADBE 3D Tracker`)

| 项 | id | 说明 |
|---|---:|---|
| 类型 | 1 | : AE group end, BAE display |
| 类型 | 11 | : AE group end, BAE display |
| 类型 | 400 | : AE group end, BAE display |
| 类型 | 314 | : AE group end, BAE display |
| 类型 | 312 | : AE group end, BAE display |

### 3D Glasses (`ADBE 3D Glasses2`)

| 项 | id | 说明 |
|---|---:|---|
| 菜单项 | 5 | 3D View: AE ['Stereo Pair (Side by Side)', 'Over Under', 'Interlace Upper L Lower R', 'Difference', 'Red Green LR', 'Red Blue LR', 'Balanced Red Green LR', 'Balanced Red Blue LR', 'Balanced Colored Red Blue'], BAE ['Stereo Pair (Side by Side)', 'Over Under', 'Interlaced Upper L Lower R', 'Difference', '(-', 'Red Green LR', 'Red Blue LR', '(-', 'Balanced Red Green LR', 'Balanced Red Blue LR', '(-', 'Balanced Colored Red Blue'] |

### CC Environment (`CC Environment`)

| 项 | id | 说明 |
|---|---:|---|
| 多参数 | 65537 | Input Stage (popup) |

### CC Sphere (`CC Sphere`)

| 项 | id | 说明 |
|---|---:|---|
| 多参数 | 65558 | Input Stage (popup) |

### CC Spotlight (`CC Spotlight`)

| 项 | id | 说明 |
|---|---:|---|
| 多参数 | 65545 | Input Stage (popup) |

### CC Hair (`CC Hair`)

| 项 | id | 说明 |
|---|---:|---|
| 多参数 | 65544 | Input Stage (popup) |

### Card Dance (`APC CardDanceCam`)

| 项 | id | 说明 |
|---|---:|---|
| 英文名 | 16 | AE “Transformation Order”, BAE “Transform Order” |
| 菜单项 | 16 | Transform Order: AE ['Position, Rotate, Scale', 'Position, Scale, Rotate', 'Rotate, Position, Scale', 'Rotate, Scale, Position', 'Scale, Position, Rotate', 'Scale, Rotate, Position'], BAE ['Position, Rotation, Scale', 'Position, Scale, Rotation', 'Rotation, Position, Scale', 'Rotation, Scale, Position', 'Scale, Position, Rotation', 'Scale, Rotation, Position'] |
| 菜单项 | 18 | Source: AE ['None', 'Intensity 1', 'Red 1', 'Green 1', 'Blue 1', 'Alpha 1', 'Intensity H Slope 1', 'Intensity V Slope 1', 'Red H Slope 1', 'Red V Slope 1', 'Intensity 2', 'Red 2', 'Green 2', 'Blue 2', 'Alpha 2', 'Intensity H Slope 2', 'Intensity V Slope 2', 'Red H Slope 2', 'Red V Slope 2'], BAE ['None', 'Intensity 1', 'Red 1', 'Green 1', 'Blue 1', 'Alpha 1', 'Intensity X Gradient 1', 'Intensity Y Gradient 1', 'Red X Gradient 1', 'Red Y Gradient 1', 'Intensity 2', 'Red 2', 'Green 2', 'Blue 2', 'Alpha 2', 'Intensity X Gradient 2', 'Intensity Y Gradient 2', 'Red X Gradient 2', 'Red Y Gradient 2'] |
| 菜单项 | 24 | Source: AE ['None', 'Intensity 1', 'Red 1', 'Green 1', 'Blue 1', 'Alpha 1', 'Intensity H Slope 1', 'Intensity V Slope 1', 'Red H Slope 1', 'Red V Slope 1', 'Intensity 2', 'Red 2', 'Green 2', 'Blue 2', 'Alpha 2', 'Intensity H Slope 2', 'Intensity V Slope 2', 'Red H Slope 2', 'Red V Slope 2'], BAE ['None', 'Intensity 1', 'Red 1', 'Green 1', 'Blue 1', 'Alpha 1', 'Intensity X Gradient 1', 'Intensity Y Gradient 1', 'Red X Gradient 1', 'Red Y Gradient 1', 'Intensity 2', 'Red 2', 'Green 2', 'Blue 2', 'Alpha 2', 'Intensity X Gradient 2', 'Intensity Y Gradient 2', 'Red X Gradient 2', 'Red Y Gradient 2'] |
| 菜单项 | 30 | Source: AE ['None', 'Intensity 1', 'Red 1', 'Green 1', 'Blue 1', 'Alpha 1', 'Intensity H Slope 1', 'Intensity V Slope 1', 'Red H Slope 1', 'Red V Slope 1', 'Intensity 2', 'Red 2', 'Green 2', 'Blue 2', 'Alpha 2', 'Intensity H Slope 2', 'Intensity V Slope 2', 'Red H Slope 2', 'Red V Slope 2'], BAE ['None', 'Intensity 1', 'Red 1', 'Green 1', 'Blue 1', 'Alpha 1', 'Intensity X Gradient 1', 'Intensity Y Gradient 1', 'Red X Gradient 1', 'Red Y Gradient 1', 'Intensity 2', 'Red 2', 'Green 2', 'Blue 2', 'Alpha 2', 'Intensity X Gradient 2', 'Intensity Y Gradient 2', 'Red X Gradient 2', 'Red Y Gradient 2'] |
| 菜单项 | 36 | Source: AE ['None', 'Intensity 1', 'Red 1', 'Green 1', 'Blue 1', 'Alpha 1', 'Intensity H Slope 1', 'Intensity V Slope 1', 'Red H Slope 1', 'Red V Slope 1', 'Intensity 2', 'Red 2', 'Green 2', 'Blue 2', 'Alpha 2', 'Intensity H Slope 2', 'Intensity V Slope 2', 'Red H Slope 2', 'Red V Slope 2'], BAE ['None', 'Intensity 1', 'Red 1', 'Green 1', 'Blue 1', 'Alpha 1', 'Intensity X Gradient 1', 'Intensity Y Gradient 1', 'Red X Gradient 1', 'Red Y Gradient 1', 'Intensity 2', 'Red 2', 'Green 2', 'Blue 2', 'Alpha 2', 'Intensity X Gradient 2', 'Intensity Y Gradient 2', 'Red X Gradient 2', 'Red Y Gradient 2'] |
| 菜单项 | 42 | Source: AE ['None', 'Intensity 1', 'Red 1', 'Green 1', 'Blue 1', 'Alpha 1', 'Intensity H Slope 1', 'Intensity V Slope 1', 'Red H Slope 1', 'Red V Slope 1', 'Intensity 2', 'Red 2', 'Green 2', 'Blue 2', 'Alpha 2', 'Intensity H Slope 2', 'Intensity V Slope 2', 'Red H Slope 2', 'Red V Slope 2'], BAE ['None', 'Intensity 1', 'Red 1', 'Green 1', 'Blue 1', 'Alpha 1', 'Intensity X Gradient 1', 'Intensity Y Gradient 1', 'Red X Gradient 1', 'Red Y Gradient 1', 'Intensity 2', 'Red 2', 'Green 2', 'Blue 2', 'Alpha 2', 'Intensity X Gradient 2', 'Intensity Y Gradient 2', 'Red X Gradient 2', 'Red Y Gradient 2'] |
| 菜单项 | 48 | Source: AE ['None', 'Intensity 1', 'Red 1', 'Green 1', 'Blue 1', 'Alpha 1', 'Intensity H Slope 1', 'Intensity V Slope 1', 'Red H Slope 1', 'Red V Slope 1', 'Intensity 2', 'Red 2', 'Green 2', 'Blue 2', 'Alpha 2', 'Intensity H Slope 2', 'Intensity V Slope 2', 'Red H Slope 2', 'Red V Slope 2'], BAE ['None', 'Intensity 1', 'Red 1', 'Green 1', 'Blue 1', 'Alpha 1', 'Intensity X Gradient 1', 'Intensity Y Gradient 1', 'Red X Gradient 1', 'Red Y Gradient 1', 'Intensity 2', 'Red 2', 'Green 2', 'Blue 2', 'Alpha 2', 'Intensity X Gradient 2', 'Intensity Y Gradient 2', 'Red X Gradient 2', 'Red Y Gradient 2'] |
| 菜单项 | 54 | Source: AE ['None', 'Intensity 1', 'Red 1', 'Green 1', 'Blue 1', 'Alpha 1', 'Intensity H Slope 1', 'Intensity V Slope 1', 'Red H Slope 1', 'Red V Slope 1', 'Intensity 2', 'Red 2', 'Green 2', 'Blue 2', 'Alpha 2', 'Intensity H Slope 2', 'Intensity V Slope 2', 'Red H Slope 2', 'Red V Slope 2'], BAE ['None', 'Intensity 1', 'Red 1', 'Green 1', 'Blue 1', 'Alpha 1', 'Intensity X Gradient 1', 'Intensity Y Gradient 1', 'Red X Gradient 1', 'Red Y Gradient 1', 'Intensity 2', 'Red 2', 'Green 2', 'Blue 2', 'Alpha 2', 'Intensity X Gradient 2', 'Intensity Y Gradient 2', 'Red X Gradient 2', 'Red Y Gradient 2'] |
| 菜单项 | 60 | Source: AE ['None', 'Intensity 1', 'Red 1', 'Green 1', 'Blue 1', 'Alpha 1', 'Intensity H Slope 1', 'Intensity V Slope 1', 'Red H Slope 1', 'Red V Slope 1', 'Intensity 2', 'Red 2', 'Green 2', 'Blue 2', 'Alpha 2', 'Intensity H Slope 2', 'Intensity V Slope 2', 'Red H Slope 2', 'Red V Slope 2'], BAE ['None', 'Intensity 1', 'Red 1', 'Green 1', 'Blue 1', 'Alpha 1', 'Intensity X Gradient 1', 'Intensity Y Gradient 1', 'Red X Gradient 1', 'Red Y Gradient 1', 'Intensity 2', 'Red 2', 'Green 2', 'Blue 2', 'Alpha 2', 'Intensity X Gradient 2', 'Intensity Y Gradient 2', 'Red X Gradient 2', 'Red Y Gradient 2'] |
| 英文名 | 82 | AE “Upper Left  Corner”, BAE “Upper Left” |
| 英文名 | 84 | AE “Upper Right Corner”, BAE “Upper Right” |
| 英文名 | 86 | AE “Lower Left  Corner”, BAE “Lower Left” |
| 英文名 | 88 | AE “Lower Right Corner”, BAE “Lower Right” |
| 菜单项 | 102 | Light Type: AE ['Point Source', 'Distant Source', 'First Comp Light'], BAE ['Point Source', 'Distant Source', 'Use First Comp Light'] |

### Caustics (`APC Caustics`)

| 项 | id | 说明 |
|---|---:|---|
| 多参数 | 65538 | Input Stage (popup) |
| 多参数 | 65546 | Input Stage (popup) |
| 多参数 | 65606 | Input Stage (popup) |
| 英文名 | 4 | AE “Scaling”, BAE “Zoom” |
| 菜单项 | 6 | Repeat Mode: AE ['Once', 'Tiled', 'Reflected'], BAE ['Once', 'Tile', 'Reflect'] |
| 英文名 | 8 | AE “If Layer Size Differs”, BAE “If Layer Sizes Differ” |
| 英文名 | 72 | AE “Scaling”, BAE “Zoom” |
| 菜单项 | 74 | Repeat Mode: AE ['Once', 'Tiled', 'Reflected'], BAE ['Once', 'Tile', 'Reflect'] |
| 英文名 | 76 | AE “If Layer Size Differs”, BAE “If Layer Sizes Differ” |
| 菜单项 | 38 | Light Type: AE ['Point Source', 'Distant Source', 'First Comp Light'], BAE ['Point Source', 'Distant Source', 'Use First Comp Light'] |

### Foam (`APC Foam`)

| 项 | id | 说明 |
|---|---:|---|
| 多参数 | 65590 | Input Stage (popup) |
| 多参数 | 65594 | Input Stage (popup) |
| 多参数 | 65600 | Input Stage (popup) |
| 英文名 | 24 | AE “Strength”, BAE “Intensity” |
| 菜单项 | 50 | Blend Mode: AE ['Transparent', 'Solid Old on top', 'Solid New on top'], BAE ['Transparent', 'Solid Old On Top', 'Solid New On Top'] |
| 菜单项 | 52 | Bubble Texture: AE ['User Defined', '-', 'Default Bubble', 'Amber Bock', 'Water Beads', 'Spit', 'Cartoon Coffee', 'Winter Stream', 'Soda Water', 'Orange Soda', 'Nuclear Waste', 'Red Tide', 'Magma Marbles', 'Sunset Foam', 'Pepto', 'Algae', 'Blisters', 'Bubble Wrap', 'Grape Soda'], BAE ['User Defined', '-', 'Default Bubble', 'Amber Bock', 'Water Beads', 'Small Rain', 'Cartoon Coffee', 'Winter Stream', 'Soda Pop', 'Orange Soda', 'Nuclear Waste', 'Red Tide', 'Lava Marbles', 'Sunset Foam', 'Pepto', 'Seaweed', 'Bubbles', 'Bubble Wrap', 'Grape Soda'] |

### Particle Playground (`ADBE Playgnd`)

| 项 | id | 说明 |
|---|---:|---|
| 多参数 | 65737 | Input Stage (popup) |
| 多参数 | 65789 | Input Stage (popup) |
| 多参数 | 65817 | Input Stage (popup) |
| 多参数 | 65839 | Input Stage (popup) |
| 多参数 | 65889 | Input Stage (popup) |
| 多参数 | 65939 | Input Stage (popup) |
| 多参数 | 65959 | Input Stage (popup) |
| 多参数 | 66037 | Input Stage (popup) |
| 多参数 | 66087 | Input Stage (popup) |
| 英文名 | 250 | AE “Affects”, BAE “Affect” |
| 英文名 | 252 | AE “Particles from”, BAE “Particles From” |
| 英文名 | 254 | AE “Characters”, BAE “Character” |
| 菜单项 | 254 | Character: AE ['None', 'Selection Text 1', 'Selection Text 2', 'Selection Text 3'], BAE ['None', 'Selected Text 1', 'Selected Text 2', 'Selected Text 3'] |
| 英文名 | 255 | AE “Older/Younger than”, BAE “Older/Younger Than:” |
| 英文名 | 300 | AE “Affects”, BAE “Affect” |
| 英文名 | 302 | AE “Particles from”, BAE “Particles From” |
| 英文名 | 304 | AE “Characters”, BAE “Character” |
| 菜单项 | 304 | Character: AE ['None', 'Selection Text 1', 'Selection Text 2', 'Selection Text 3'], BAE ['None', 'Selected Text 1', 'Selected Text 2', 'Selected Text 3'] |
| 英文名 | 305 | AE “Older/Younger than”, BAE “Older/Younger Than:” |
| 英文名 | 350 | AE “Affects”, BAE “Affect” |
| 英文名 | 352 | AE “Particles from”, BAE “Particles From” |
| 英文名 | 354 | AE “Characters”, BAE “Character” |
| 菜单项 | 354 | Character: AE ['None', 'Selection Text 1', 'Selection Text 2', 'Selection Text 3'], BAE ['None', 'Selected Text 1', 'Selected Text 2', 'Selected Text 3'] |
| 英文名 | 355 | AE “Older/Younger than”, BAE “Older/Younger Than:” |
| 英文名 | 402 | AE “Particles from”, BAE “Particles From” |
| 英文名 | 404 | AE “Characters”, BAE “Character” |
| 菜单项 | 404 | Character: AE ['None', 'Selection Text 1', 'Selection Text 2', 'Selection Text 3'], BAE ['None', 'Selected Text 1', 'Selected Text 2', 'Selected Text 3'] |
| 英文名 | 405 | AE “Older/Younger than”, BAE “Older/Younger Than:” |
| 英文名 | 400 | AE “Affects”, BAE “Affect” |
| 英文名 | 422 | AE “Particles from”, BAE “Particles From” |
| 英文名 | 424 | AE “Characters”, BAE “Character” |
| 菜单项 | 424 | Character: AE ['None', 'Selection Text 1', 'Selection Text 2', 'Selection Text 3'], BAE ['None', 'Selected Text 1', 'Selected Text 2', 'Selected Text 3'] |
| 英文名 | 425 | AE “Older/Younger than”, BAE “Older/Younger Than:” |
| 英文名 | 470 | AE “Affects”, BAE “Affect” |
| 英文名 | 472 | AE “Particles from”, BAE “Particles From” |
| 英文名 | 474 | AE “Characters”, BAE “Character” |
| 菜单项 | 474 | Character: AE ['None', 'Selection Text 1', 'Selection Text 2', 'Selection Text 3'], BAE ['None', 'Selected Text 1', 'Selected Text 2', 'Selected Text 3'] |
| 英文名 | 475 | AE “Older/Younger than”, BAE “Older/Younger Than:” |
| 英文名 | 515 | AE “Affects”, BAE “Affect” |
| 英文名 | 517 | AE “Particles from”, BAE “Particles From” |
| 英文名 | 519 | AE “Characters”, BAE “Character” |
| 菜单项 | 519 | Character: AE ['None', 'Selection Text 1', 'Selection Text 2', 'Selection Text 3'], BAE ['None', 'Selected Text 1', 'Selected Text 2', 'Selected Text 3'] |
| 英文名 | 520 | AE “Older/Younger than”, BAE “Older/Younger Than:” |
| 英文名 | 502 | AE “Map Red to”, BAE “Map Red To” |
| 菜单项 | 502 | Map Red To: AE ['None', 'Red', 'Green', 'Blue', 'Kinetic Friction', 'Static Friction', 'Angle', 'Angular Velocity', 'Torque', 'Scale', 'X Scale', 'Y Scale', 'X', 'Y', 'Gradient Velocity', 'X Speed', 'Y Speed', 'Gradient Force', 'X Force', 'Y Force', 'Opacity', 'Mass', 'Lifespan', 'Character', 'Font Size', 'Time Offset', 'Scale Speed'], BAE ['None', 'Red', 'Green', 'Blue', 'Kinetic Friction', 'Static Friction', 'Angle', 'Angular Velocity', 'Torque', 'Scale', 'X Scale', 'Y Scale', 'X', 'Y', 'Gradient Velocity', 'X Velocity', 'Y Velocity', 'Gradient Force', 'X Force', 'Y Force', 'Opacity', 'Mass', 'Lifespan', 'Character', 'Font Size', 'Time Offset', 'Scale Speed'] |
| 英文名 | 506 | AE “Map Green to”, BAE “Map Green To” |
| 菜单项 | 506 | Map Green To: AE ['None', 'Red', 'Green', 'Blue', 'Kinetic Friction', 'Static Friction', 'Angle', 'Angular Velocity', 'Torque', 'Scale', 'X Scale', 'Y Scale', 'X', 'Y', 'Gradient Velocity', 'X Speed', 'Y Speed', 'Gradient Force', 'X Force', 'Y Force', 'Opacity', 'Mass', 'Lifespan', 'Character', 'Font Size', 'Time Offset', 'Scale Speed'], BAE ['None', 'Red', 'Green', 'Blue', 'Kinetic Friction', 'Static Friction', 'Angle', 'Angular Velocity', 'Torque', 'Scale', 'X Scale', 'Y Scale', 'X', 'Y', 'Gradient Velocity', 'X Velocity', 'Y Velocity', 'Gradient Force', 'X Force', 'Y Force', 'Opacity', 'Mass', 'Lifespan', 'Character', 'Font Size', 'Time Offset', 'Scale Speed'] |
| 英文名 | 510 | AE “Map Blue to”, BAE “Map Blue To” |
| 菜单项 | 510 | Map Blue To: AE ['None', 'Red', 'Green', 'Blue', 'Kinetic Friction', 'Static Friction', 'Angle', 'Angular Velocity', 'Torque', 'Scale', 'X Scale', 'Y Scale', 'X', 'Y', 'Gradient Velocity', 'X Speed', 'Y Speed', 'Gradient Force', 'X Force', 'Y Force', 'Opacity', 'Mass', 'Lifespan', 'Character', 'Font Size', 'Time Offset', 'Scale Speed'], BAE ['None', 'Red', 'Green', 'Blue', 'Kinetic Friction', 'Static Friction', 'Angle', 'Angular Velocity', 'Torque', 'Scale', 'X Scale', 'Y Scale', 'X', 'Y', 'Gradient Velocity', 'X Velocity', 'Y Velocity', 'Gradient Force', 'X Force', 'Y Force', 'Opacity', 'Mass', 'Lifespan', 'Character', 'Font Size', 'Time Offset', 'Scale Speed'] |
| 英文名 | 565 | AE “Affects”, BAE “Affect” |
| 英文名 | 567 | AE “Particles from”, BAE “Particles From” |
| 英文名 | 569 | AE “Characters”, BAE “Character” |
| 菜单项 | 569 | Character: AE ['None', 'Selection Text 1', 'Selection Text 2', 'Selection Text 3'], BAE ['None', 'Selected Text 1', 'Selected Text 2', 'Selected Text 3'] |
| 英文名 | 570 | AE “Older/Younger than”, BAE “Older/Younger Than:” |
| 英文名 | 552 | AE “Map Red to”, BAE “Map Red To” |
| 菜单项 | 552 | Map Red To: AE ['None', 'Red', 'Green', 'Blue', 'Angle', 'Angular Velocity', 'Scale', 'X Scale', 'Y Scale', 'X', 'Y', 'Gradient Velocity', 'X Speed', 'Y Speed', 'Opacity', 'Character', 'Font Size', 'Time Offset', 'Scale Speed'], BAE ['None', 'Red', 'Green', 'Blue', 'Angle', 'Angular Velocity', 'Scale', 'X Scale', 'Y Scale', 'X', 'Y', 'Gradient Velocity', 'X Velocity', 'Y Velocity', 'Opacity', 'Character', 'Font Size', 'Time Offset', 'Scale Speed'] |
| 英文名 | 556 | AE “Map Green to”, BAE “Map Green To” |
| 菜单项 | 556 | Map Green To: AE ['None', 'Red', 'Green', 'Blue', 'Angle', 'Angular Velocity', 'Scale', 'X Scale', 'Y Scale', 'X', 'Y', 'Gradient Velocity', 'X Speed', 'Y Speed', 'Opacity', 'Character', 'Font Size', 'Time Offset', 'Scale Speed'], BAE ['None', 'Red', 'Green', 'Blue', 'Angle', 'Angular Velocity', 'Scale', 'X Scale', 'Y Scale', 'X', 'Y', 'Gradient Velocity', 'X Velocity', 'Y Velocity', 'Opacity', 'Character', 'Font Size', 'Time Offset', 'Scale Speed'] |
| 英文名 | 560 | AE “Map Blue to”, BAE “Map Blue To” |
| 菜单项 | 560 | Map Blue To: AE ['None', 'Red', 'Green', 'Blue', 'Angle', 'Angular Velocity', 'Scale', 'X Scale', 'Y Scale', 'X', 'Y', 'Gradient Velocity', 'X Speed', 'Y Speed', 'Opacity', 'Character', 'Font Size', 'Time Offset', 'Scale Speed'], BAE ['None', 'Red', 'Green', 'Blue', 'Angle', 'Angular Velocity', 'Scale', 'X Scale', 'Y Scale', 'X', 'Y', 'Gradient Velocity', 'X Velocity', 'Y Velocity', 'Opacity', 'Character', 'Font Size', 'Time Offset', 'Scale Speed'] |

### Shatter (`APC Shatter`)

| 项 | id | 说明 |
|---|---:|---|
| 菜单项 | 2 | View: AE ['Rendered', 'Wireframe Front View ', 'Wireframe', 'Wireframe Front View + Forces', 'Wireframe + Forces'], BAE ['Rendered', 'Wireframe Front View', 'Wireframe', 'Wireframe Front View + Forces', 'Wireframe + Forces'] |
| 菜单项 | 6 | Pattern: AE ['Custom', 'Bricks', 'Carpenter’s Wheel', 'Chevrons', 'Crescents', 'Eggs', 'Glass', 'Herringbone 1', 'Herringbone 2', 'Hexagons', 'Js', 'Octagons & Squares', 'Overlaid Squares', 'Planks', 'Puzzle', 'Rhombi', 'Squares', 'Squares & Triangles', 'Stars & Triangles', 'Triangles 1', 'Triangles 2'], BAE ['Custom', '(-', 'Bricks', 'Carpenter Wheel', 'Chevrons', 'Crescents', 'Eggs', 'Glass', 'Herringbone 1', 'Herringbone 2', 'Hexagons', 'js', 'Octagons & Squares', 'Overlapping Squares', 'Planks', 'Puzzle', 'Diamonds', 'Squares', 'Squares & Triangles', 'Stars & Triangles', 'Triangles 1', 'Triangles 2'] |
| 英文名 | 30 | AE “Strength”, BAE “Intensity” |
| 英文名 | 38 | AE “Strength”, BAE “Intensity” |
| 英文名 | 88 | AE “Upper Left  Corner”, BAE “Upper Left” |
| 英文名 | 90 | AE “Upper Right Corner”, BAE “Upper Right” |
| 英文名 | 92 | AE “Lower Left  Corner”, BAE “Lower Left” |
| 英文名 | 94 | AE “Lower Right Corner”, BAE “Lower Right” |
| 菜单项 | 108 | Light Type: AE ['Point Source', 'Distant Source', 'First Comp Light'], BAE ['Point Source', 'Distant Source', 'Use First Comp Light'] |

### Wave World (`APC Wave World`)

| 项 | id | 说明 |
|---|---:|---|
| 多参数 | 65572 | Input Stage (popup) |
| 英文名 | 92 | AE “Grid Res Downsamples”, BAE “Downsample Grid Resolution” |
| 菜单项 | 20 | Reflect Edges: AE ['None', 'All', 'Left', 'Top', 'Right', 'Bottom', 'Left & Top', 'Right & Left', 'Right & Top', 'Bottom & Left', 'Bottom & Top', 'Bottom & Right', 'Right & Left & Top', 'Bottom & Left & Top', 'Bottom & Right & Left', 'Bottom & Right & Top'], BAE ['None', 'All', 'Left', 'Top', 'Right', 'Bottom', 'Top Left', 'Right Left', 'Top Right', 'Bottom Left', 'Bottom Top', 'Bottom Right', 'Right Left Top', 'Bottom Left Top', 'Bottom Right Left', 'Bottom Right Top'] |

### Brush Strokes (`ADBE Brush Strokes`)

| 项 | id | 说明 |
|---|---:|---|
| 菜单项 | 6 | Paint Surface: AE ['Paint On Original Image', 'Paint On Transparent', 'Paint On White', 'Paint On Black'], BAE ['Paint on Original Image', 'Paint on Transparent', 'Paint on White', 'Paint on Black'] |

### CC Glass (`CC Glass`)

| 项 | id | 说明 |
|---|---:|---|
| 多参数 | 65538 | Input Stage (popup) |

### CC Mr. Smoothie (`CC Mr. Smoothie`)

| 项 | id | 说明 |
|---|---:|---|
| 多参数 | 65537 | Input Stage (popup) |

### CC Plastic (`CC Plastic`)

| 项 | id | 说明 |
|---|---:|---|
| 多参数 | 65538 | Input Stage (popup) |

### Glow (`ADBE Glo2`)

| 项 | id | 说明 |
|---|---:|---|
| 菜单项 | 6 | Glow Operation: AE ['None', 'Normal', 'Add', 'Multiply', 'Dissolve', 'Screen', 'Overlay', 'Soft Light', 'Hard Light', 'Darken', 'Lighten', 'Difference', 'Hue', 'Saturation', 'Color', 'Luminosity', 'Color Dodge', 'Color Burn', 'Exclusion', 'Stencil Alpha', 'Stencil Luma', 'Silhouette Alpha', 'Silhouette Luma', 'Luminescent Premultiply', 'Alpha Add'], BAE ['None', 'Normal', 'Add', 'Multiply', 'Dissolve', 'Screen', 'Overlay', 'Soft Light', 'Hard Light', 'Darken', 'Lighten', 'Difference', 'Hue', 'Saturation', 'Color', 'Luminosity', 'Color Dodge', 'Color Burn', 'Exclusion', 'Stencil Alpha', 'Stencil Luma', 'Silhouette Alpha', 'Silhouette Luma', 'Luminescent Premul', 'Alpha Add'] |

### Texturize (`ADBE Texturize`)

| 项 | id | 说明 |
|---|---:|---|
| 多参数 | 65537 | Input Stage (popup) |

### Timecode (`ADBE Timecode`)

| 项 | id | 说明 |
|---|---:|---|
| 菜单项 | 2 | Display Format: AE ['SMPTE HH:MM:SS:FFF', 'Frame numbers', 'Feet + Frames (35mm)', 'Feet + Frames (16mm)'], BAE ['SMPTE HH:MM:SS:FFF', 'Frame Numbers', 'Feet + Frames (35mm)', 'Feet + Frames (16mm)'] |

### Time Displacement (`ADBE Time Displacement`)

| 项 | id | 说明 |
|---|---:|---|
| 多参数 | 65537 | Input Stage (popup) |

### CC Glass Wipe (`CC Glass Wipe`)

| 项 | id | 说明 |
|---|---:|---|
| 多参数 | 65538 | Input Stage (popup) |
| 多参数 | 65539 | Input Stage (popup) |

### CC Image Wipe (`CC Image Wipe`)

| 项 | id | 说明 |
|---|---:|---|
| 多参数 | 65541 | Input Stage (popup) |

### CC Twister (`CC Twister`)

| 项 | id | 说明 |
|---|---:|---|
| 多参数 | 65537 | Input Stage (popup) |

### CC WarpoMatic (`CC WarpoMatic`)

| 项 | id | 说明 |
|---|---:|---|
| 多参数 | 65538 | Input Stage (popup) |

### Card Wipe (`APC CardWipeCam`)

| 项 | id | 说明 |
|---|---:|---|
| 多参数 | 65542 | Input Stage (popup) |
| 多参数 | 65558 | Input Stage (popup) |
| 菜单项 | 8 | Rows & Columns: AE ['Independent', 'Columns Follows Rows'], BAE ['Independent', 'Columns Follow Rows'] |
| 菜单项 | 42 | Transform Order: AE ['Rotate XYZ, Position', 'Rotate XZY, Position', 'Rotate YXZ, Position', 'Rotate YZX, Position', 'Rotate ZXY, Position', 'Rotate ZYX, Position', 'Position, Rotate XYZ', 'Position, Rotate XZY', 'Position, Rotate YXZ', 'Position, Rotate YZX', 'Position, Rotate ZXY', 'Position, Rotate ZYX'], BAE ['Rotation XYZ, Position', 'Rotation XZY, Position', 'Rotation YXZ, Position', 'Rotation YZX, Position', 'Rotation ZXY, Position', 'Rotation ZYX, Position', 'Position, Rotation XYZ', 'Position, Rotation XZY', 'Position, Rotation YXZ', 'Position, Rotation YZX', 'Position, Rotation ZXY', 'Position, Rotation ZYX'] |
| 英文名 | 44 | AE “Upper Left  Corner”, BAE “Upper Left” |
| 英文名 | 46 | AE “Upper Right Corner”, BAE “Upper Right” |
| 英文名 | 48 | AE “Lower Left  Corner”, BAE “Lower Left” |
| 英文名 | 50 | AE “Lower Right Corner”, BAE “Lower Right” |
| 菜单项 | 64 | Light Type: AE ['Point Source', 'Distant Source', 'First Comp Light'], BAE ['Point Source', 'Distant Source', 'Comp Lights First'] |
| 英文名 | 86 | AE “X Rot Jitter Amount”, BAE “X Rotation Jitter Amount” |
| 英文名 | 88 | AE “X Rot Jitter Speed”, BAE “X Rotation Jitter Speed” |
| 英文名 | 90 | AE “Y Rot Jitter Amount”, BAE “Y Rotation Jitter Amount” |
| 英文名 | 92 | AE “Y Rot Jitter Speed”, BAE “Y Rotation Jitter Speed” |
| 英文名 | 94 | AE “Z Rot Jitter Amount”, BAE “Z Rotation Jitter Amount” |
| 英文名 | 96 | AE “Z Rot Jitter Speed”, BAE “Z Rotation Jitter Speed” |

### Gradient Wipe (`ADBE Gradient Wipe`)

| 项 | id | 说明 |
|---|---:|---|
| 多参数 | 65539 | Input Stage (popup) |

### Color Profile Converter (`ADBE ProfileToProfile`)

| 项 | id | 说明 |
|---|---:|---|
| 菜单项 | 1 | Input Profile: AE ['Project Working Space', 'Adobe RGB (1998)', 'Apple RGB', 'ColorMatch RGB', 'image P3', 'ProPhoto RGB', 'sRGB IEC61966-2.1', 'Fujifilm ETERNA 250 Printing Density (by Adobe)', 'Fujifilm ETERNA 250D Printing Density (by Adobe)', 'Fujifilm ETERNA 400 Printing Density (by Adobe)', 'Fujifilm ETERNA 500 Printing Density (by Adobe)', 'Fujifilm ETERNA Vivid 160 Printing Density (by Adobe)', 'Fujifilm F-125 Printing Density (by Adobe)', 'Fujifilm F-64D Printing Density (by Adobe)', 'Fujifilm REALA 500D Printing Density (by Adobe)', 'Kodak 5205/7205 Printing Density (by Adobe)', 'Kodak 5218/7218 Printing Density (by Adobe)', 'Kodak 5229/7229 Printing Density (by Adobe)', 'Universal Camera Film Printing Density', 'ACEScct', 'ARRI LogC3 Wide Color Gamut - EI 1000', 'ARRI LogC3 Wide Color Gamut - EI 1280', 'ARRI LogC3 Wide Color Gamut - EI 160', 'ARRI LogC3 Wide Color Gamut - EI 1600', 'ARRI LogC3 Wide Color Gamut - EI 200', 'ARRI LogC3 Wide Color Gamut - EI 250', 'ARRI LogC3 Wide Color Gamut - EI 320', 'ARRI LogC3 Wide Color Gamut - EI 400', 'ARRI LogC3 Wide Color Gamut - EI 500', 'ARRI LogC3 Wide Color Gamut - EI 640', 'ARRI LogC3 Wide Color Gamut - EI 800', 'ARRI WCG Preview LUT for P3', 'ARRI WCG Preview LUT for P3D65', 'ARRI WCG Preview LUT for Rec. 709', 'ARRIFLEX D-20 Daylight Log (by Adobe)', 'ARRIFLEX D-20 Tungsten Log (by Adobe)', 'Canon Cinema CLog2', 'Canon Cinema CLog3', 'Panasonic V-Gamut V-Log', 'Panavision Genesis Tungsten Log (by Adobe)', 'Rec.709 V-Log', 'Sony S-Gamut3.Cine/S-Log3', 'Sony S-Gamut3/S-Log3', 'Viper FilmStream Daylight Log (by Adobe)', 'Viper FilmStream Tungsten Log (by Adobe)', 'Fujifilm 3510 (RDI) Theater Preview (by Adobe)', 'Fujifilm 3513DI (RDI) Theater Preview (by Adobe)', 'Fujifilm 3521XD (RDI) Theater Preview (by Adobe)', 'Kodak 2383 Theater Preview 2 (by Adobe)', 'Kodak 2393 Theater Preview 2 (by Adobe)', 'Kodak 2395 Theater Preview 2 (by Adobe)', 'ACES Academy Color Encoding Specification SMPTE ST 2065-1', 'ACES CG Linear (Academy Color Encoding System AP1)', 'ACEScct', 'ACEScg ACES Working Space AMPAS S-2014-004', 'ARRI LogC3 Wide Color Gamut - EI 1000', 'ARRI LogC3 Wide Color Gamut - EI 1280', 'ARRI LogC3 Wide Color Gamut - EI 160', 'ARRI LogC3 Wide Color Gamut - EI 1600', 'ARRI LogC3 Wide Color Gamut - EI 200', 'ARRI LogC3 Wide Color Gamut - EI 250', 'ARRI LogC3 Wide Color Gamut - EI 320', 'ARRI LogC3 Wide Color Gamut - EI 400', 'ARRI LogC3 Wide Color Gamut - EI 500', 'ARRI LogC3 Wide Color Gamut - EI 640', 'ARRI LogC3 Wide Color Gamut - EI 800', 'ARRI WCG Preview LUT for P3', 'ARRI WCG Preview LUT for P3D65', 'ARRI WCG Preview LUT for Rec. 709', 'ARRIFLEX D-20 Daylight Log (by Adobe)', 'ARRIFLEX D-20 Tungsten Log (by Adobe)', 'Canon Cinema CLog2', 'Canon Cinema CLog3', 'CIE RGB', "DCDM X'Y'Z' D55 Gamma 2.6", "DCDM X'Y'Z' D60 Gamma 2.6", "DCDM X'Y'Z' D65 Gamma 2.6", "DCDM X'Y'Z' DCI Gamma 2.6", 'Display', 'Display P3', 'e-sRGB', 'Fujifilm 3510 (RDI) Theater Preview (by Adobe)', 'Fujifilm 3513DI (RDI) Theater Preview (by Adobe)', 'Fujifilm 3521XD (RDI) Theater Preview (by Adobe)', 'Fujifilm ETERNA 250 Printing Density (by Adobe)', 'Fujifilm ETERNA 250D Printing Density (by Adobe)', 'Fujifilm ETERNA 400 Printing Density (by Adobe)', 'Fujifilm ETERNA 500 Printing Density (by Adobe)', 'Fujifilm ETERNA Vivid 160 Printing Density (by Adobe)', 'Fujifilm F-125 Printing Density (by Adobe)', 'Fujifilm F-64D Printing Density (by Adobe)', 'Fujifilm REALA 500D Printing Density (by Adobe)', 'Generic RGB Profile', 'GF40', 'HDTV (Rec. 709) 16-235', 'Kodak 2383 Theater Preview 2 (by Adobe)', 'Kodak 2393 Theater Preview 2 (by Adobe)', 'Kodak 2395 Theater Preview 2 (by Adobe)', 'Kodak 5205/7205 Printing Density (by Adobe)', 'Kodak 5218/7218 Printing Density (by Adobe)', 'Kodak 5229/7229 Printing Density (by Adobe)', 'P3 D55 Gamma 2.6', 'P3 D60 Gamma 2.6', 'P3 D65 Gamma 2.4', 'P3 D65 Gamma 2.6', 'P3 D65 PQ', 'P3 D65 PQ W100', 'P3 D65 PQ W203', 'P3 D65 PQ W300', 'P3 DCI Gamma 2.6', 'P3 DCI PQ', 'PAL/SECAM', 'Panasonic V-Gamut V-Log', 'Panavision Genesis Tungsten Log (by Adobe)', 'Rec.2020 Gamma 2.4', 'Rec.2100 HLG Scene W100', 'Rec.2100 HLG Scene W63', 'Rec.2100 HLG Scene W75', 'Rec.2100 HLG Scene W81', 'Rec.2100 HLG W100', 'Rec.2100 HLG W1000', 'Rec.2100 HLG W203', 'Rec.2100 HLG W300', 'Rec.2100 PQ', 'Rec.2100 PQ W100', 'Rec.2100 PQ W10000', 'Rec.2100 PQ W203', 'Rec.2100 PQ W300', 'Rec.601 NTSC Gamma 2.4', 'Rec.601 PAL Gamma 2.4', 'Rec.709 Gamma 2.4', 'Rec.709 HLG Scene W100', 'Rec.709 HLG Scene W63', 'Rec.709 HLG Scene W75', 'Rec.709 HLG Scene W81', 'Rec.709 PQ', 'Rec.709 PQ W100', 'Rec.709 PQ W203', 'Rec.709 PQ W300', 'Rec.709 V-Log', 'ROMM-RGB', 'SDTV NTSC 16-235', 'SDTV PAL 16-235', 'SMPTE-C', 'Sony S-Gamut3.Cine/S-Log3', 'Sony S-Gamut3/S-Log3', 'Universal Camera Film Printing Density', 'Viper FilmStream Daylight Log (by Adobe)', 'Viper FilmStream Tungsten Log (by Adobe)', 'Wide Gamut RGB', 'Embedded'], BAE ['Project Working Space', '(-', 'Adobe RGB (1998)', 'Apple RGB', 'ColorMatch RGB', 'image P3', 'ProPhoto RGB', 'sRGB IEC61966-2.1', '(-', 'Fujifilm ETERNA 250 Printing Density (by Adobe)', 'Fujifilm ETERNA 250D Printing Density (by Adobe)', 'Fujifilm ETERNA 400 Printing Density (by Adobe)', 'Fujifilm ETERNA 500 Printing Density (by Adobe)', 'Fujifilm ETERNA Vivid 160 Printing Density (by Adobe)', 'Fujifilm F-125 Printing Density (by Adobe)', 'Fujifilm F-64D Printing Density (by Adobe)', 'Fujifilm REALA 500D Printing Density (by Adobe)', 'Kodak 5205/7205 Printing Density (by Adobe)', 'Kodak 5218/7218 Printing Density (by Adobe)', 'Kodak 5229/7229 Printing Density (by Adobe)', 'Universal Camera Film Printing Density', 'ACEScct', 'ARRI LogC3 Wide Color Gamut - EI 1000', 'ARRI LogC3 Wide Color Gamut - EI 1280', 'ARRI LogC3 Wide Color Gamut - EI 160', 'ARRI LogC3 Wide Color Gamut - EI 1600', 'ARRI LogC3 Wide Color Gamut - EI 200', 'ARRI LogC3 Wide Color Gamut - EI 250', 'ARRI LogC3 Wide Color Gamut - EI 320', 'ARRI LogC3 Wide Color Gamut - EI 400', 'ARRI LogC3 Wide Color Gamut - EI 500', 'ARRI LogC3 Wide Color Gamut - EI 640', 'ARRI LogC3 Wide Color Gamut - EI 800', 'ARRI WCG Preview LUT for P3', 'ARRI WCG Preview LUT for P3D65', 'ARRI WCG Preview LUT for Rec. 709', 'ARRIFLEX D-20 Daylight Log (by Adobe)', 'ARRIFLEX D-20 Tungsten Log (by Adobe)', 'Canon Cinema CLog2', 'Canon Cinema CLog3', 'Panasonic V-Gamut V-Log', 'Panavision Genesis Tungsten Log (by Adobe)', 'Rec.709 V-Log', 'Sony S-Gamut3.Cine/S-Log3', 'Sony S-Gamut3/S-Log3', 'Viper FilmStream Daylight Log (by Adobe)', 'Viper FilmStream Tungsten Log (by Adobe)', 'Fujifilm 3510 (RDI) Theater Preview (by Adobe)', 'Fujifilm 3513DI (RDI) Theater Preview (by Adobe)', 'Fujifilm 3521XD (RDI) Theater Preview (by Adobe)', 'Kodak 2383 Theater Preview 2 (by Adobe)', 'Kodak 2393 Theater Preview 2 (by Adobe)', 'Kodak 2395 Theater Preview 2 (by Adobe)', '(-', 'ACES Academy Color Encoding Specification SMPTE ST 2065-1', 'ACEScct', 'ACEScg ACES Working Space AMPAS S-2014-004', 'ARRI LogC3 Wide Color Gamut - EI 1000', 'ARRI LogC3 Wide Color Gamut - EI 1280', 'ARRI LogC3 Wide Color Gamut - EI 160', 'ARRI LogC3 Wide Color Gamut - EI 1600', 'ARRI LogC3 Wide Color Gamut - EI 200', 'ARRI LogC3 Wide Color Gamut - EI 250', 'ARRI LogC3 Wide Color Gamut - EI 320', 'ARRI LogC3 Wide Color Gamut - EI 400', 'ARRI LogC3 Wide Color Gamut - EI 500', 'ARRI LogC3 Wide Color Gamut - EI 640', 'ARRI LogC3 Wide Color Gamut - EI 800', 'ARRI WCG Preview LUT for P3', 'ARRI WCG Preview LUT for P3D65', 'ARRI WCG Preview LUT for Rec. 709', 'ARRIFLEX D-20 Daylight Log (by Adobe)', 'ARRIFLEX D-20 Tungsten Log (by Adobe)', 'Canon Cinema CLog2', 'Canon Cinema CLog3', 'CIE RGB', "DCDM X'Y'Z' D55 Gamma 2.6", "DCDM X'Y'Z' D60 Gamma 2.6", "DCDM X'Y'Z' D65 Gamma 2.6", "DCDM X'Y'Z' DCI Gamma 2.6", 'e-sRGB', 'Fujifilm 3510 (RDI) Theater Preview (by Adobe)', 'Fujifilm 3513DI (RDI) Theater Preview (by Adobe)', 'Fujifilm 3521XD (RDI) Theater Preview (by Adobe)', 'Fujifilm ETERNA 250 Printing Density (by Adobe)', 'Fujifilm ETERNA 250D Printing Density (by Adobe)', 'Fujifilm ETERNA 400 Printing Density (by Adobe)', 'Fujifilm ETERNA 500 Printing Density (by Adobe)', 'Fujifilm ETERNA Vivid 160 Printing Density (by Adobe)', 'Fujifilm F-125 Printing Density (by Adobe)', 'Fujifilm F-64D Printing Density (by Adobe)', 'Fujifilm REALA 500D Printing Density (by Adobe)', 'HDTV (Rec. 709) 16-235', 'Kodak 2383 Theater Preview 2 (by Adobe)', 'Kodak 2393 Theater Preview 2 (by Adobe)', 'Kodak 2395 Theater Preview 2 (by Adobe)', 'Kodak 5205/7205 Printing Density (by Adobe)', 'Kodak 5218/7218 Printing Density (by Adobe)', 'Kodak 5229/7229 Printing Density (by Adobe)', 'P3 D55 Gamma 2.6', 'P3 D60 Gamma 2.6', 'P3 D65 Gamma 2.4', 'P3 D65 Gamma 2.6', 'P3 D65 PQ', 'P3 D65 PQ W100', 'P3 D65 PQ W203', 'P3 D65 PQ W300', 'P3 DCI Gamma 2.6', 'P3 DCI PQ', 'PAL/SECAM', 'Panasonic V-Gamut V-Log', 'Panavision Genesis Tungsten Log (by Adobe)', 'Rec.2020 Gamma 2.4', 'Rec.2100 HLG Scene W100', 'Rec.2100 HLG Scene W63', 'Rec.2100 HLG Scene W75', 'Rec.2100 HLG Scene W81', 'Rec.2100 HLG W100', 'Rec.2100 HLG W1000', 'Rec.2100 HLG W203', 'Rec.2100 HLG W300', 'Rec.2100 PQ', 'Rec.2100 PQ W100', 'Rec.2100 PQ W10000', 'Rec.2100 PQ W203', 'Rec.2100 PQ W300', 'Rec.601 NTSC Gamma 2.4', 'Rec.601 PAL Gamma 2.4', 'Rec.709 Gamma 2.4', 'Rec.709 HLG Scene W100', 'Rec.709 HLG Scene W63', 'Rec.709 HLG Scene W75', 'Rec.709 HLG Scene W81', 'Rec.709 PQ', 'Rec.709 PQ W100', 'Rec.709 PQ W203', 'Rec.709 PQ W300', 'Rec.709 V-Log', 'ROMM-RGB', 'SDTV NTSC 16-235', 'SDTV PAL 16-235', 'SMPTE-C', 'Sony S-Gamut3.Cine/S-Log3', 'Sony S-Gamut3/S-Log3', 'Universal Camera Film Printing Density', 'Viper FilmStream Daylight Log (by Adobe)', 'Viper FilmStream Tungsten Log (by Adobe)', 'Wide Gamut RGB', '* wscRGB', '* wsRGB', '(-', 'Embedded'] |
| 菜单项 | 3 | Output Profile: AE ['Project Working Space', 'Adobe RGB (1998)', 'Apple RGB', 'ColorMatch RGB', 'image P3', 'ProPhoto RGB', 'sRGB IEC61966-2.1', 'Fujifilm ETERNA 250 Printing Density (by Adobe)', 'Fujifilm ETERNA 250D Printing Density (by Adobe)', 'Fujifilm ETERNA 400 Printing Density (by Adobe)', 'Fujifilm ETERNA 500 Printing Density (by Adobe)', 'Fujifilm ETERNA Vivid 160 Printing Density (by Adobe)', 'Fujifilm F-125 Printing Density (by Adobe)', 'Fujifilm F-64D Printing Density (by Adobe)', 'Fujifilm REALA 500D Printing Density (by Adobe)', 'Kodak 5205/7205 Printing Density (by Adobe)', 'Kodak 5218/7218 Printing Density (by Adobe)', 'Kodak 5229/7229 Printing Density (by Adobe)', 'Universal Camera Film Printing Density', 'ACEScct', 'ARRI LogC3 Wide Color Gamut - EI 1000', 'ARRI LogC3 Wide Color Gamut - EI 1280', 'ARRI LogC3 Wide Color Gamut - EI 160', 'ARRI LogC3 Wide Color Gamut - EI 1600', 'ARRI LogC3 Wide Color Gamut - EI 200', 'ARRI LogC3 Wide Color Gamut - EI 250', 'ARRI LogC3 Wide Color Gamut - EI 320', 'ARRI LogC3 Wide Color Gamut - EI 400', 'ARRI LogC3 Wide Color Gamut - EI 500', 'ARRI LogC3 Wide Color Gamut - EI 640', 'ARRI LogC3 Wide Color Gamut - EI 800', 'ARRI WCG Preview LUT for P3', 'ARRI WCG Preview LUT for P3D65', 'ARRI WCG Preview LUT for Rec. 709', 'ARRIFLEX D-20 Daylight Log (by Adobe)', 'ARRIFLEX D-20 Tungsten Log (by Adobe)', 'Canon Cinema CLog2', 'Canon Cinema CLog3', 'Panasonic V-Gamut V-Log', 'Panavision Genesis Tungsten Log (by Adobe)', 'Rec.709 V-Log', 'Sony S-Gamut3.Cine/S-Log3', 'Sony S-Gamut3/S-Log3', 'Viper FilmStream Daylight Log (by Adobe)', 'Viper FilmStream Tungsten Log (by Adobe)', 'ACES Academy Color Encoding Specification SMPTE ST 2065-1', 'ACES CG Linear (Academy Color Encoding System AP1)', 'ACEScct', 'ACEScg ACES Working Space AMPAS S-2014-004', 'ARRI LogC3 Wide Color Gamut - EI 1000', 'ARRI LogC3 Wide Color Gamut - EI 1280', 'ARRI LogC3 Wide Color Gamut - EI 160', 'ARRI LogC3 Wide Color Gamut - EI 1600', 'ARRI LogC3 Wide Color Gamut - EI 200', 'ARRI LogC3 Wide Color Gamut - EI 250', 'ARRI LogC3 Wide Color Gamut - EI 320', 'ARRI LogC3 Wide Color Gamut - EI 400', 'ARRI LogC3 Wide Color Gamut - EI 500', 'ARRI LogC3 Wide Color Gamut - EI 640', 'ARRI LogC3 Wide Color Gamut - EI 800', 'ARRI WCG Preview LUT for P3', 'ARRI WCG Preview LUT for P3D65', 'ARRI WCG Preview LUT for Rec. 709', 'ARRIFLEX D-20 Daylight Log (by Adobe)', 'ARRIFLEX D-20 Tungsten Log (by Adobe)', 'Canon Cinema CLog2', 'Canon Cinema CLog3', 'CIE RGB', "DCDM X'Y'Z' D55 Gamma 2.6", "DCDM X'Y'Z' D60 Gamma 2.6", "DCDM X'Y'Z' D65 Gamma 2.6", "DCDM X'Y'Z' DCI Gamma 2.6", 'Display', 'Display P3', 'e-sRGB', 'Fujifilm 3510 (RDI) Theater Preview (by Adobe)', 'Fujifilm 3513DI (RDI) Theater Preview (by Adobe)', 'Fujifilm 3521XD (RDI) Theater Preview (by Adobe)', 'Fujifilm ETERNA 250 Printing Density (by Adobe)', 'Fujifilm ETERNA 250D Printing Density (by Adobe)', 'Fujifilm ETERNA 400 Printing Density (by Adobe)', 'Fujifilm ETERNA 500 Printing Density (by Adobe)', 'Fujifilm ETERNA Vivid 160 Printing Density (by Adobe)', 'Fujifilm F-125 Printing Density (by Adobe)', 'Fujifilm F-64D Printing Density (by Adobe)', 'Fujifilm REALA 500D Printing Density (by Adobe)', 'Generic RGB Profile', 'GF40', 'HDTV (Rec. 709) 16-235', 'Kodak 2383 Theater Preview 2 (by Adobe)', 'Kodak 2393 Theater Preview 2 (by Adobe)', 'Kodak 2395 Theater Preview 2 (by Adobe)', 'Kodak 5205/7205 Printing Density (by Adobe)', 'Kodak 5218/7218 Printing Density (by Adobe)', 'Kodak 5229/7229 Printing Density (by Adobe)', 'P3 D55 Gamma 2.6', 'P3 D60 Gamma 2.6', 'P3 D65 Gamma 2.4', 'P3 D65 Gamma 2.6', 'P3 D65 PQ', 'P3 D65 PQ W100', 'P3 D65 PQ W203', 'P3 D65 PQ W300', 'P3 DCI Gamma 2.6', 'P3 DCI PQ', 'PAL/SECAM', 'Panasonic V-Gamut V-Log', 'Panavision Genesis Tungsten Log (by Adobe)', 'Rec.2020 Gamma 2.4', 'Rec.2100 HLG Scene W100', 'Rec.2100 HLG Scene W63', 'Rec.2100 HLG Scene W75', 'Rec.2100 HLG Scene W81', 'Rec.2100 HLG W100', 'Rec.2100 HLG W1000', 'Rec.2100 HLG W203', 'Rec.2100 HLG W300', 'Rec.2100 PQ', 'Rec.2100 PQ W100', 'Rec.2100 PQ W10000', 'Rec.2100 PQ W203', 'Rec.2100 PQ W300', 'Rec.601 NTSC Gamma 2.4', 'Rec.601 PAL Gamma 2.4', 'Rec.709 Gamma 2.4', 'Rec.709 HLG Scene W100', 'Rec.709 HLG Scene W63', 'Rec.709 HLG Scene W75', 'Rec.709 HLG Scene W81', 'Rec.709 PQ', 'Rec.709 PQ W100', 'Rec.709 PQ W203', 'Rec.709 PQ W300', 'Rec.709 V-Log', 'ROMM-RGB', 'SDTV NTSC 16-235', 'SDTV PAL 16-235', 'SMPTE-C', 'Sony S-Gamut3.Cine/S-Log3', 'Sony S-Gamut3/S-Log3', 'Universal Camera Film Printing Density', 'Viper FilmStream Daylight Log (by Adobe)', 'Viper FilmStream Tungsten Log (by Adobe)', 'Wide Gamut RGB', 'Embedded'], BAE ['Project Working Space', '(-', 'Adobe RGB (1998)', 'Apple RGB', 'ColorMatch RGB', 'image P3', 'ProPhoto RGB', 'sRGB IEC61966-2.1', '(-', 'Fujifilm ETERNA 250 Printing Density (by Adobe)', 'Fujifilm ETERNA 250D Printing Density (by Adobe)', 'Fujifilm ETERNA 400 Printing Density (by Adobe)', 'Fujifilm ETERNA 500 Printing Density (by Adobe)', 'Fujifilm ETERNA Vivid 160 Printing Density (by Adobe)', 'Fujifilm F-125 Printing Density (by Adobe)', 'Fujifilm F-64D Printing Density (by Adobe)', 'Fujifilm REALA 500D Printing Density (by Adobe)', 'Kodak 5205/7205 Printing Density (by Adobe)', 'Kodak 5218/7218 Printing Density (by Adobe)', 'Kodak 5229/7229 Printing Density (by Adobe)', 'Universal Camera Film Printing Density', 'ACEScct', 'ARRI LogC3 Wide Color Gamut - EI 1000', 'ARRI LogC3 Wide Color Gamut - EI 1280', 'ARRI LogC3 Wide Color Gamut - EI 160', 'ARRI LogC3 Wide Color Gamut - EI 1600', 'ARRI LogC3 Wide Color Gamut - EI 200', 'ARRI LogC3 Wide Color Gamut - EI 250', 'ARRI LogC3 Wide Color Gamut - EI 320', 'ARRI LogC3 Wide Color Gamut - EI 400', 'ARRI LogC3 Wide Color Gamut - EI 500', 'ARRI LogC3 Wide Color Gamut - EI 640', 'ARRI LogC3 Wide Color Gamut - EI 800', 'ARRI WCG Preview LUT for P3', 'ARRI WCG Preview LUT for P3D65', 'ARRI WCG Preview LUT for Rec. 709', 'ARRIFLEX D-20 Daylight Log (by Adobe)', 'ARRIFLEX D-20 Tungsten Log (by Adobe)', 'Canon Cinema CLog2', 'Canon Cinema CLog3', 'Panasonic V-Gamut V-Log', 'Panavision Genesis Tungsten Log (by Adobe)', 'Rec.709 V-Log', 'Sony S-Gamut3.Cine/S-Log3', 'Sony S-Gamut3/S-Log3', 'Viper FilmStream Daylight Log (by Adobe)', 'Viper FilmStream Tungsten Log (by Adobe)', '(-', 'ACES Academy Color Encoding Specification SMPTE ST 2065-1', 'ACEScct', 'ACEScg ACES Working Space AMPAS S-2014-004', 'ARRI LogC3 Wide Color Gamut - EI 1000', 'ARRI LogC3 Wide Color Gamut - EI 1280', 'ARRI LogC3 Wide Color Gamut - EI 160', 'ARRI LogC3 Wide Color Gamut - EI 1600', 'ARRI LogC3 Wide Color Gamut - EI 200', 'ARRI LogC3 Wide Color Gamut - EI 250', 'ARRI LogC3 Wide Color Gamut - EI 320', 'ARRI LogC3 Wide Color Gamut - EI 400', 'ARRI LogC3 Wide Color Gamut - EI 500', 'ARRI LogC3 Wide Color Gamut - EI 640', 'ARRI LogC3 Wide Color Gamut - EI 800', 'ARRI WCG Preview LUT for P3', 'ARRI WCG Preview LUT for P3D65', 'ARRI WCG Preview LUT for Rec. 709', 'ARRIFLEX D-20 Daylight Log (by Adobe)', 'ARRIFLEX D-20 Tungsten Log (by Adobe)', 'Canon Cinema CLog2', 'Canon Cinema CLog3', 'CIE RGB', "DCDM X'Y'Z' D55 Gamma 2.6", "DCDM X'Y'Z' D60 Gamma 2.6", "DCDM X'Y'Z' D65 Gamma 2.6", "DCDM X'Y'Z' DCI Gamma 2.6", 'e-sRGB', 'Fujifilm 3510 (RDI) Theater Preview (by Adobe)', 'Fujifilm 3513DI (RDI) Theater Preview (by Adobe)', 'Fujifilm 3521XD (RDI) Theater Preview (by Adobe)', 'Fujifilm ETERNA 250 Printing Density (by Adobe)', 'Fujifilm ETERNA 250D Printing Density (by Adobe)', 'Fujifilm ETERNA 400 Printing Density (by Adobe)', 'Fujifilm ETERNA 500 Printing Density (by Adobe)', 'Fujifilm ETERNA Vivid 160 Printing Density (by Adobe)', 'Fujifilm F-125 Printing Density (by Adobe)', 'Fujifilm F-64D Printing Density (by Adobe)', 'Fujifilm REALA 500D Printing Density (by Adobe)', 'HDTV (Rec. 709) 16-235', 'Kodak 2383 Theater Preview 2 (by Adobe)', 'Kodak 2393 Theater Preview 2 (by Adobe)', 'Kodak 2395 Theater Preview 2 (by Adobe)', 'Kodak 5205/7205 Printing Density (by Adobe)', 'Kodak 5218/7218 Printing Density (by Adobe)', 'Kodak 5229/7229 Printing Density (by Adobe)', 'P3 D55 Gamma 2.6', 'P3 D60 Gamma 2.6', 'P3 D65 Gamma 2.4', 'P3 D65 Gamma 2.6', 'P3 D65 PQ', 'P3 D65 PQ W100', 'P3 D65 PQ W203', 'P3 D65 PQ W300', 'P3 DCI Gamma 2.6', 'P3 DCI PQ', 'PAL/SECAM', 'Panasonic V-Gamut V-Log', 'Panavision Genesis Tungsten Log (by Adobe)', 'Rec.2020 Gamma 2.4', 'Rec.2100 HLG Scene W100', 'Rec.2100 HLG Scene W63', 'Rec.2100 HLG Scene W75', 'Rec.2100 HLG Scene W81', 'Rec.2100 HLG W100', 'Rec.2100 HLG W1000', 'Rec.2100 HLG W203', 'Rec.2100 HLG W300', 'Rec.2100 PQ', 'Rec.2100 PQ W100', 'Rec.2100 PQ W10000', 'Rec.2100 PQ W203', 'Rec.2100 PQ W300', 'Rec.601 NTSC Gamma 2.4', 'Rec.601 PAL Gamma 2.4', 'Rec.709 Gamma 2.4', 'Rec.709 HLG Scene W100', 'Rec.709 HLG Scene W63', 'Rec.709 HLG Scene W75', 'Rec.709 HLG Scene W81', 'Rec.709 PQ', 'Rec.709 PQ W100', 'Rec.709 PQ W203', 'Rec.709 PQ W300', 'Rec.709 V-Log', 'ROMM-RGB', 'SDTV NTSC 16-235', 'SDTV PAL 16-235', 'SMPTE-C', 'Sony S-Gamut3.Cine/S-Log3', 'Sony S-Gamut3/S-Log3', 'Universal Camera Film Printing Density', 'Viper FilmStream Daylight Log (by Adobe)', 'Viper FilmStream Tungsten Log (by Adobe)', 'Wide Gamut RGB', '* wscRGB', '* wsRGB', '(-', 'Embedded'] |
| 英文名 | 7 | AE “Scene-ref. Profile Compensation”, BAE “Scene-referred Profile Compensation” |
| 菜单项 | 7 | Scene-referred Profile Compensation: AE ['Use Project Setting', 'On', 'Off'], BAE ['Use Project Settings', 'On', 'Off'] |

