# 同样的场景，BAE 和 After Effects 各要多久

一条命令：做素材和场景，量几个版本的 BAE 渲染和预览要多久，和存着的 AE 数字放在一起，写成一个 JSON。

```sh
python3 tools/ae-compare/run.py --bae 0.2.2=/path/to/bae --bae 0.2.3=/path/to/bae --out result.json
```

需要：macOS，Python 3，`numpy` 和 `Pillow`（比画面用）。`bae` 是应用里的可执行文件（`BAE.app/Contents/MacOS/bae`）。`--only` 只跑某几个场景，`--rounds` 几遍（默认 3），`--check` 只比画面，`--no-preview`、`--no-export` 少量一半。

**AE 只量一次**：它的数字不会随 BAE 的版本变，存在 `ae.json` 里（AE 版本、机器、日期都写着），平时直接用，不跑 AE。换了机器、AE 版本或场景才重新量：加 `--with-ae`，会覆盖 `ae.json`。机器型号不同时，`ae.json` 不会混进结果。和 AE 比画面用的那几帧留在 `/private/tmp/bae-compare/ae-frames`，那里没有就不比。

量的时候别的程序都关掉。AE 的窗口不用开：脚本用的是 `aerender`。

## 场景

`scenes.js` 用脚本建，没有随机的东西，也没有别人的素材。素材（一段 4K ProRes 422、一张 4K PNG）由 `footage.js` 让 BAE 当场渲出来。同一个工程存成两份：BAE 渲 `scenes.bae`，AE 渲 `scenes.aep`（仓库里是压缩的 `scenes.aep.zip`）。

| 场景 | 内容 | 大小 | 帧数 |
|---|---|---|---|
| `video-4k` | 4K ProRes 422 影片，加色阶、亮度和对比度、色相/饱和度 | 3840×2160 | 60 |
| `blur-shadow-4k` | 4K 图片，加逐渐变大的高斯模糊和投影 | 3840×2160 | 48 |
| `shapes-text` | 50 个形状图层，10 个文字图层，都在动 | 1920×1080 | 240 |
| `blend-100` | 100 个图片图层，8 种混合模式 | 1920×1080 | 90 |
| `matte-blur` | 4 段影片，各有一个加了模糊的轨道遮罩 | 1920×1080 | 240 |
| `nested` | 预合成套四层 | 1920×1080 | 240 |
| `scene-3d` | 24 个三维图层，移动的摄像机，两盏灯 | 1920×1080 | 150 |
| `s-glow` | 第三方插件：蓝宝石 S_Glow，两边用的是装在这台机器上的同一个 | 1920×1080 | 120 |

- 影片用 ProRes 而不是 H.264：在量这些数字的 Mac（macOS 27）上，AE 26.2.1 一打开 H.264 文件就卡住，不管文件是谁编码的。
- 没装 S_Glow 的机器上，`s-glow` 里没有效果，请用 `--only` 跳过它。

## 怎么量

**渲染**：`aerender` 和 `bae render` 轮流渲同一个场景的全部帧，输出一样：TIFF 序列，8 位，带 Alpha（预乘），不压缩。每一轮换一个先跑的。

两边的文件都写到内存盘（macOS 自带的 `hdiutil` 建，2.3 GB，量完弹出），这样量到的是渲染，不是硬盘。它放得下一个场景的全部帧：写完整的文件马上删掉，但空出来的地方要过一两秒才能再用，每一遍开始前先等它空出来（不算在时间里）。

每个场景渲完就存进 `result.part.json`（名字跟着 `--out`）。中途停了，用同样的命令再跑一次，渲过的场景不再渲；全部量完它就删掉。

以前的结果在 `results/`，每个版本一份。

- `total_s`：从启动程序到最后一个文件写完，每一轮的秒数。（不算到程序结束：`aerender` 每秒才看一次 AE 有没有做完。）`median_total_s` 是中位数，`ms_per_frame` 是它除以帧数。
- `spread`：最慢的一遍比最快的慢多少（0.1 就是一成）。
- `one_frame_s`：同样的命令只渲第 1 帧要多久，也就是启动程序、打开工程再加一帧。
- `ms_per_further_frame`：去掉上面这一段以后，每多一帧要多少毫秒。
- `gpu_s`：这次渲染里程序用了多少秒显卡时间（macOS 的统计，每半秒读一次，短的渲染会少记）。AE 的不是 0，说明它在用显卡；工程里的设置写在 `after_effects.video_rendering_and_effects`。
- `swapped_out_mb`：这次渲染时系统把多少内存换到了硬盘上。几百 MB 以上说明内存不够，这个数字不能用。
- AE 开着多帧渲染，可以用全部处理器。
- AE 会把渲过的帧存在磁盘上，下次同样的工程直接拿来用（`aerender` 也是，渲染设置里选“只读”也一样）。所以每渲一次都换一份新的 `.aep`：所有图层的不透明度和效果的参数各差百分之一左右，看不出来，但 AE 要从头渲。BAE 不存这种帧，用的是同一份工程。

**预览**（只有 BAE）：用应用本身打开工程，从空的缓存开始播放一遍，看日志里第一帧到最后一帧画好的时间。`ms_per_frame` 是平均每帧。应用不会画得比屏幕刷新还快，所以 120 Hz 的屏幕上 8.3 毫秒就到头了，轻的场景都会停在这里。查看器按窗口大小显示，不一定是全分辨率。

**画面**：`difference_from_ae` 是中间那一帧和 AE 的平均差（`mean`）和最大差（`most`），满分 255。平均超过 2 的场景不应该拿来比速度。

## 跑分

`score.py 0.2.3` 用 `results/0.2.3.json` 和 `tracking.json` 里的数，按 Puget Systems 给 After Effects 跑分公开的公式算出 2D、3D、跟踪和总分；后面再加一个文件夹，就把主页那张图也画出来。场景是我们自己的，所以不是 PugetBench 的成绩，不要和它网站上的比。

`tracking.py` 量变形稳定器和 3D 摄像机跟踪器从加上效果到出结果要几秒，两边都用同一段自己画的 100 帧素材（`score_depth.js`）。量出来的数手工抄进 `tracking.json`。

## 改场景以后

`scenes.js` 改了，要重新存 `scenes.aep.zip`：在 BAE 里打开脚本建的 `scenes.bae`，“另存为 After Effects 工程”，压缩后放回来。素材放在 `/private/tmp/bae-compare`，`.aep` 里记的也是这个位置，里面没有别的路径。

主页上的图由 `chart.py` 从结果画出来，深浅两种底色、中英文各一张：

```sh
python3 tools/ae-compare/chart.py tools/ae-compare/results/0.2.3.json 0.2.3 docs/images
```
