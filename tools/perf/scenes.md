# 预览速度普查的场景

BAE 里由 `crates/bae-ui-motion/src/tests/playback_survey.rs` 搭建并测量；AE 里由 `tools/perf/ae_survey.jsx` 搭建同样的合成。素材由 `tools/perf/make_footage.sh` 生成（ffmpeg，放在 `/private/tmp/bae-perf`，不进仓库）。

## 共同的设置

- 合成：1080p（1920 × 1080）和 4K（3840 × 2160）各一组，60 fps，10 秒，方形像素。下面的 `K` 在 1080p 是 1，在 4K 是 2。
- 每个图层都在动，每帧都要重画：
  - 形状图层转动（`time*120 + i`）；
  - 素材图层在原位附近绕小圈：位置表达式 `value + [Math.sin(time*3 + index)*40, Math.cos(time*2 + index)*30]`。
- 排列：`n` 个图层排成 ⌈√n⌉ 列的网格，每层在自己格子的中心。
- 形状图层：一个矩形，边长 min(合成宽, 高) / 3（1080p 360 px，4K 720 px），红色填充 (0.85, 0.2, 0.2)。
- 测量：先预热 30 帧（预热帧之间等 GPU），再连续渲染 60 个新帧计帧率，再渲染 60 帧计 CPU 时间和每帧新建纹理数。BAE 走查看器自己的渲染器（`GpuPreview`），完整分辨率。

## 场景

| 场景 | 变体 | 内容 |
|---|---|---|
| text | stroke | 100 个文字图层，每层一行“动效预览 Motion NN”，字体 Arial（中文由系统字体补），字号 28·K px，填充 (1, 0.9, 0.3)，描边 (0.1, 0.1, 0.4) 宽 2·K px，转动 `time*60 + i` |
| text | animator | 同上，每层再加一个动画器：旋转 40°，范围选择器结束 30%，偏移表达式 `(time*80) % 100` |
| images | mask | 100 个图片图层，四种 PNG 轮流（512×512、800×600、1024×768、1280×720），缩放 25·K %，在原位附近绕小圈。每层一个椭圆蒙版（图片尺寸的 80%，居中），羽化 30 px |
| images | mask+matte | 同上，每两层里上面一层作下面一层的 Alpha 遮罩 |
| video | prores+h264 | 20 个视频图层，ProRes 422 HQ 和 H.264 各 10 个，都是 1080p30、10 秒的测试图案。缩放 25·K %，在原位附近绕小圈，不透明度表达式 `60 + 40*Math.sin(time*2 + i)` |
| precomp | plain | 10 个预合成（合成的一半大小），每个里面 20 个转动的形状图层（缩放 20%，5 列 4 行）。外层预合成图层的缩放表达式 `40 + 10*Math.sin(time*2 + p)`，转动 `time*45 + p` |
| precomp | collapse | 同上，外层打开折叠变换 |
| adjustment | levels+curves+hue | 50 个转动的形状图层，上面 3 个调整图层，从下到上：色阶（输入白色 0.8，灰度系数 1.3）、曲线（RGB 的 S 曲线 (0,0) (0.25,0.15) (0.75,0.85) (1,1)）、色相/饱和度（主饱和度 40） |
| 3d | camera+light | 50 个 3D 纯色（200·K 见方，颜色各异），深度 (i % 10)·150·K − 600·K，绕 Y 轴转 `time*40 + i`；一个摄像机（缩放 1600·K），位置表达式 `value + [Math.sin(time*1.5)*300, Math.cos(time)*150, 0]`；一盏点光 |
| 3d | dof | 同上，摄像机开景深：光圈 60·K、焦距 1600·K、模糊层次 100% |
| blend | modes | 100 个转动的形状图层，混合模式依次是相乘、屏幕、叠加、相加、差值、柔光、强光、颜色减淡、变暗、变亮 |
| blend | modes+styles | 同上，每 5 层有 1 层（共 20 层）加投影和描边图层样式（默认参数） |
| effects | none | 10 个转动的形状图层（对照） |
| effects | fast_box_blur | 每层快速方框模糊，模糊半径 10 |
| effects | levels | 每层色阶，输入白色 0.8，灰度系数 1.3 |
| effects | curves | 每层曲线，RGB 的 S 曲线同上 |
| effects | tint | 每层色调（默认） |
| effects | fractal_noise | 每层分形杂色（默认） |
| effects | turbulent_displace | 每层湍流置换（默认） |
| effects | drop_shadow | 每层投影（默认） |
| effects | glow | 每层发光（默认） |
| effects | sharpen | 每层锐化，锐化量 50 |
| effects | transform | 每层变换，位置 (30, 20) |

## 在 AE 里

```sh
tools/perf/make_footage.sh
tools/ae/aectl lock -- sh -c '
  tools/ae/aectl eval "SURVEY_SCENE=\"images\"; SURVEY_VARIANT=\"mask+matte\"; SURVEY_RES=\"4k\"" &&
  tools/ae/aectl run tools/perf/ae_survey.jsx'
```

设置变量和运行脚本放在同一次 `aectl lock` 里，免得中间别人用 AE 把变量改掉。

AE 脚本不能设置曲线的形状：curves 两组要在效果控件里手动画上面的 S 曲线。
