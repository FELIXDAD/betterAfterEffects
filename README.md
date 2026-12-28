<h1 align="center">
  <img src="assets/icons/app/bae.svg" alt="" width="56" valign="middle"> BAE
</h1>

<p align="center">
  <!-- 星标和下载量等数字好看了再加回来：shields.io 的 github/stars 和 github/downloads/total。 -->
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-Apache--2.0-3B6BFF?style=flat&labelColor=24292f" alt="许可证 Apache-2.0"></a>
  <img src="https://img.shields.io/badge/macOS%20%7C%20Windows-3B6BFF?style=flat" alt="支持 macOS 和 Windows">
  <a href="https://www.bilibili.com/video/BV1cbSGz1EgS"><img src="https://img.shields.io/badge/B%20%E7%AB%99-%E8%A7%86%E9%A2%91%E4%BB%8B%E7%BB%8D-3B6BFF?style=flat&labelColor=24292f&logo=bilibili&logoColor=white" alt="B 站上的视频介绍"></a>
  <a href="https://rimlight.studio/"><img src="https://img.shields.io/badge/%E4%B8%AA%E4%BA%BA%E4%B8%BB%E9%A1%B5-rimlight.studio-3B6BFF?style=flat&labelColor=24292f&logo=data:image/svg%2bxml;base64,PHN2ZyB4bWxucz0iaHR0cDovL3d3dy53My5vcmcvMjAwMC9zdmciIHZpZXdCb3g9IjAgMCAyNCAyNCIgZmlsbD0ibm9uZSIgc3Ryb2tlPSJ3aGl0ZSIgc3Ryb2tlLXdpZHRoPSIyIj48Y2lyY2xlIGN4PSIxMiIgY3k9IjEyIiByPSIxMCIvPjxwYXRoIGQ9Ik0yIDEyaDIwTTEyIDJjMyAzIDQgNi41IDQgMTBzLTEgNy00IDEwYy0zLTMtNC02LjUtNC0xMHMxLTcgNC0xMHoiLz48L3N2Zz4%3D&logoColor=white" alt="作者的个人主页 rimlight.studio"></a>
  <a href="https://qm.qq.com/q/wgpptdayJM"><img src="https://img.shields.io/badge/QQ%20%E7%BE%A4-1141870662-3B6BFF?style=flat&labelColor=24292f&logo=qq&logoColor=white" alt="BAE 交流 1 群，QQ 群号 1141870662，点开加入"></a>
</p>

<p align="center"><sub>中文 · <a href="README.en.md">English</a></sub></p>

<h2 align="center">开源、免费的 AE 替代品。</h2>

<p align="center">
  直接打开你的 .aep，AE 的插件和脚本接着用。<br>
  几个人能一起改同一个项目，AI 也能动手帮忙。
</p>

<!-- 宣传片上线后，“看看它怎么工作”换成视频链接。 -->
<h3 align="center"><a href="https://github.com/FELIXDAD/betterAfterEffects/releases/tag/v0.2.6"><ins>下载 BAE</ins></a> &nbsp;·&nbsp; <a href="#能做什么"><ins>看看它怎么工作 →</ins></a> &nbsp;·&nbsp; <a href="https://github.com/FELIXDAD/bae-promo-film"><ins>宣传片工程</ins></a></h3>

<p align="center">
  <img src="docs/images/bae-hero.jpg" alt="BAE 的主界面：蓝色动效工程的合成、时间轴和属性面板；右下是 Claude 通过 MCP 搭这个工程时的真实调用记录" width="960">
</p>

## 跑分是 AE 的 11 倍

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/score-zh-dark.svg">
  <img src="docs/images/score-zh-light.svg" alt="总分：BAE 0.2.4 是 302976，After Effects 26.2.1 是 28090。2D：3408 对 409；3D：4172 对 404；跟踪：1956 对 134" width="960">
</picture>

<sub>按 PugetBench 公开的公式计算，场景是我们自己的，同一台 Mac mini M6，越高越好。[每一项和怎么算的](docs/performance.md#跑分)</sub>

## 同一个工程，AE 渲染用时是 BAE 的 4 到 14 倍

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/speed-zh-dark.svg">
  <img src="docs/images/speed-zh-light.svg" alt="BAE 和 After Effects 渲染同一个工程用的秒数，八个场景：形状和文字 0.48 对 6.9，模糊加投影 0.51 对 6.4，预合成套四层 0.73 对 8.2，三维图层加灯光 0.99 对 10.2，影片调色 0.77 对 6.1，混合模式 2.4 对 16.2，模糊过的轨道遮罩 1.1 对 7.1，蓝宝石 S_Glow 2.0 对 8.8" width="960">
</picture>

同一台 Mac mini M6、同一个工程，从启动程序算到最后一帧写完，各渲三遍取中间那一遍；画面和 AE 平均差最多 0.44 级（满分 255）。BAE 0.2.4，2026-12-25 量的，换一台电脑数字会不同。

<img src="docs/images/export-zh.webp" alt="两边同时导出同一个工程的录屏，60 倍速：BAE 0.2.4 用 1 分 13 秒，After Effects 26.2.1 用 20 分 30 秒" width="960">

Adobe 的多帧渲染基准工程，放大到 4K 60 帧，1033 帧，在两边的窗口里点“渲染”，录屏加速 60 倍。右边是 0.2.4。[怎么录的](docs/performance.md#导出-adobe-的基准工程)

预览播放、Windows 上的数字、比上一版变慢的地方、哪些没比，都在[性能对比](docs/performance.md)；脚本和场景也公开，[可以自己量](tools/ae-compare/README.md)。

## 能做什么

<table>
<tr>
<td width="50%" valign="middle">

### 打开 .aep，存回 .aep

用 BAE 打开你的 AE 工程，图层、关键帧、表达式、蒙版和效果都在。改完存回 .aep，覆盖前自动留一份备份。

[文档 →](docs/user/ae-interop.md)

</td>
<td width="50%">
<picture><source srcset="docs/images/feat-aep.webp" type="image/webp"><img src="docs/images/feat-aep.jpg" alt="打开一个 AE 做的 .aep，依次展开标题的关键帧、圆点的表达式、面板的蒙版和背景的效果" width="100%"></picture>
</td>
</tr>
<tr>
<td width="50%" valign="middle">

### AE 插件和脚本接着用

AE 插件文件夹里的第三方效果插件直接能用；.jsx 脚本、ScriptUI 和 CEP 扩展面板也能跑。动图里一个脚本给 30 个图层上了色。

[文档 →](docs/user/ae-plugins.md)

</td>
<td width="50%">
<picture><source srcset="docs/images/feat-script.webp" type="image/webp"><img src="docs/images/feat-script.jpg" alt="运行 rainbow-labels.jsx 之后，时间轴上的图层条从一种颜色变成一层层不同的颜色，弹出脚本的结果" width="100%"></picture>
</td>
</tr>
<tr>
<td width="50%" valign="middle">

### 图表编辑器

拖关键帧的贝塞尔手柄，速度曲线和画面实时跟着变。

[文档 →](docs/ui/motion-parity.md)

</td>
<td width="50%">
<picture><source srcset="docs/images/feat-graph.webp" type="image/webp"><img src="docs/images/feat-graph.jpg" alt="在图表编辑器里拖关键帧的贝塞尔手柄，曲线和查看器里的画面跟着变" width="100%"></picture>
</td>
</tr>
<tr>
<td width="50%" valign="middle">

### 三维模型

glTF、GLB、OBJ、FBX 直接当图层用，和文字、灯光在同一个合成里，前后互相遮挡。

[文档 →](docs/releases/0.2.0.md#3d跟踪与视觉工具)

</td>
<td width="50%">
<picture><source srcset="docs/images/feat-model.webp" type="image/webp"><img src="docs/images/feat-model.jpg" alt="大理石胸像在“BAE”大字前面慢慢转动，一行“同一个合成”从胸像前面经过，压在胸像上的部分变成黑字" width="100%"></picture>
</td>
</tr>
<tr>
<td width="50%" valign="middle">

### 几个人一起改

项目放在共享文件夹里（比如 NAS），各自打开就是一起改：看得到别人在改哪个图层、鼠标在哪。

[文档 →](docs/user/collab.md)

</td>
<td width="50%">
<picture><source srcset="docs/images/feat-collab.webp" type="image/webp"><img src="docs/images/feat-collab.jpg" alt="查看器里，别人正在改的文字上标着他的名字" width="100%"></picture>
</td>
</tr>
<tr>
<td width="50%" valign="middle">

### 让 AI 动手

BAE 自带 MCP 接口。动图是 Claude 写的 MCP 调用从空工程一步步搭出这段蓝色动效（4 倍速），每一步都能看、能撤。

[文档 →](docs/agent-guide/connect-claude-code.md)

</td>
<td width="50%">
<picture><source srcset="docs/images/feat-agent.webp" type="image/webp"><img src="docs/images/feat-agent.jpg" alt="Claude 通过 MCP 往合成里一层层加瓷砖，画面上标着 claude-code 正在做的那一步" width="100%"></picture>
</td>
</tr>
<tr>
<td width="50%" valign="middle">

### 版本历史和分支

随时存一个有名字的版本，选中就能恢复；想试新方向就开个分支，不影响主线。

[文档 →](docs/user/collab.md#版本和分支)

</td>
<td width="50%">
<picture><source srcset="docs/images/feat-history.webp" type="image/webp"><img src="docs/images/feat-history.jpg" alt="在版本历史里选中“初稿：宝蓝”，恢复后画面的底色从紫色变回宝蓝" width="100%"></picture>
</td>
</tr>
<tr>
<td width="50%" valign="middle">

### 打包只带用到的片段

“打包项目”把工程和素材收成一个 .baez；勾上“整合并修剪”，长素材只留用到的几秒。例如 344 MB 的视频只用了 4 秒，打包后 23 MB。

[文档 →](docs/user/project-files.md)

</td>
<td width="50%">
<picture><source srcset="docs/images/feat-pack.webp" type="image/webp"><img src="docs/images/feat-pack.jpg" alt="打包项目对话框：勾上“整合并修剪”，存成单个 .baez" width="100%"></picture>
</td>
</tr>
<tr>
<td width="50%" valign="middle">

### 换一身界面

除了 AE 原来的样子，还有 BAE、VS Code、Codex、Claude Code、Dracula、Nord 等风格的皮肤，也能自己调颜色。

[文档 →](docs/ui/skins.md)

</td>
<td width="50%">
<picture><source srcset="docs/images/feat-skins.webp" type="image/webp"><img src="docs/images/feat-skins.jpg" alt="同一处界面在 BAE、VS Code 深色和浅色、Claude Code、Dracula、Nord 皮肤下的样子" width="100%"></picture>
</td>
</tr>
</table>

### 还有这些

- **AE 动画预设**：装了 AE，它自带的 621 个 `.ffx` 预设会自动列出来，双击就能用。
- **表达式**：常见写法编译执行，表达式多的工程也快；报错文字和 AE 一样。
- **三维**：3D 模型图层带材质和贴图，还有阴影、文字和形状的挤出与斜面、环境光照明。
- **跟踪和抠像**：3D 摄像机跟踪器、变形稳定器、Roto 笔刷和调整边缘、内容识别填充、操控点工具。
- **文字**：直排文字、逐字 3D、文字动画器和选择器，新装的字体马上能用。
- **渲染队列**：AE 26 的布局，导出 H.264、HEVC 和图片序列；命令行 `bae render` 能批量渲染。
- **MCP 工具**：AI 助手能读工程、建合成和图层、加效果、设关键帧、存版本、撤回。
- **一个完整的例子**：宣传片的工程公开在 [bae-promo-film](https://github.com/FELIXDAD/bae-promo-film)，2 分 41 秒，4K 60 帧，动画都是 Claude 在 BAE 里搭的，打开就能看每个关键帧。
- **中文界面**：菜单和术语按 AE 官方中文版，中英文随时切换，不用重启。

## 能打开什么

- 工程　`.aep` `.bae` `.baez`，还有 AE 做的动态图形模板 `.mogrt`
- 脚本和扩展　`.jsx` `.jsxbin`　CEP 扩展面板
- 插件　`.aex`（Windows）　`.plugin`（Mac）
- 视频　`.mov` `.mp4` `.m4v`（ProRes、H.264、HEVC、QuickTime Animation）；装上解码组件还能读 AV1、VP9、CineForm、DNxHD、MXF、WMV
- 图片　`.png` `.jpg` `.tif` `.exr` `.dpx` `.psd` `.psb` `.webp` `.gif`（动画也行）
- 矢量　`.ai` `.pdf`
- 三维模型　`.gltf` `.glb` `.obj` `.fbx`
- 声音　`.wav` `.aif` `.mp3` `.m4a` `.aac` `.flac`
- 数据　`.json` `.csv`

导出：MP4 和 MOV（H.264、HEVC，Mac 上还有 ProRes）、PNG / JPEG / TIFF / EXR 序列、WAV，另外能导出 AE 脚本 `.jsx` 和 Lottie `.json`。

## 安装

到 [0.2.6 发布页](https://github.com/FELIXDAD/betterAfterEffects/releases/tag/v0.2.6) 下载和你的系统对应的文件。

- **Mac**：`aarch64-macos.dmg`，Apple 芯片，macOS 12 及以上。打开后把 BAE 拖进“应用程序”。
- **Windows**：`x86_64-windows.zip`，Windows 10 / 11，64 位。完整解压后双击 `bae.exe`。

<details>
<summary>Mac 第一次打开被拦住？看这里</summary>

安装包没有经过苹果公证，要放行一次：

1. 双击打开 BAE。系统说无法验证这个应用时，先关掉提示。
2. 打开“系统设置 → 隐私与安全性”，往下找到关于 BAE 的提示，点“仍要打开”。
3. 再确认一次“打开”。之后就能直接打开了。

Windows 上如果出现“Windows 已保护你的电脑”，点“更多信息”，再点“仍要运行”。

</details>

详细步骤见 [安装和第一次打开](docs/user/install.md)；改了什么见 [0.2.6](docs/releases/0.2.6.md)、[0.2.5](docs/releases/0.2.5.md)、[0.2.4](docs/releases/0.2.4.md)、[0.2.3](docs/releases/0.2.3.md)、[0.2.2](docs/releases/0.2.2.md)、[0.2.1](docs/releases/0.2.1.md)、[0.2.0](docs/releases/0.2.0.md) 的发布说明和[更新记录](CHANGELOG.md)。

## 还不行的

- 存回 `.aep` 只在 AE 2026 上验证过：159 个真实工程由 BAE 重新写出，全部能打开。还写不进去的不多：在 BAE 里新加的编号、应用颜色 LUT、旧版对象遮罩这三个效果，胶片和对数的颜色配置文件，`.spi1d`、`.spi3d` 格式的 LUT。保存之前会列出来。
- 不支持 Cineware 和 mocha shape，其他第三方插件还在一款一款地试。
- `wiggle()` 和 `random()` 晃动的幅度、快慢和 AE 一样，但同一帧的具体数值不同。
- 浮动面板在 Windows 上还画在主窗口里，独立窗口目前只有 Mac 版。
- 还没有 Intel Mac 和 Linux 的安装包。

## 遇到问题

点“帮助 ▸ 报告问题...”，会打开新建问题的网页，BAE 版本、系统和显卡已经填好；也可以自己到 [Issues](https://github.com/FELIXDAD/betterAfterEffects/issues/new) 提。再写上：怎么做会出问题、截图或录屏、日志（Mac 在 `~/Library/Logs/BAE/`，Windows 在 `%LOCALAPPDATA%\BAE\Logs\`），能的话再附一个能复现问题的小工程。

## 给开发者

[编译和运行](docs/BUILDING.md) · [产品愿景](docs/VISION.md) · [技术架构](docs/ARCHITECTURE.md) · [工作流](docs/WORKSTREAMS.md) · [给开发 Agent 的规则](AGENTS.md) · [用户文档](docs/user/README.md)

## 许可证

[Apache License 2.0](LICENSE)。After Effects 是 Adobe 的商标；BAE 是独立的开源项目，和 Adobe 没有关系，也没有得到 Adobe 的认可。
