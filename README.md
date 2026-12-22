<h1 align="center">
  <img src="assets/icons/app/bae.svg" alt="" width="56" valign="middle"> BAE
</h1>

<p align="center">
  <a href="https://github.com/FELIXDAD/betterAfterEffects/stargazers"><img src="https://img.shields.io/github/stars/FELIXDAD/betterAfterEffects?style=flat&label=%E2%98%85&color=3B6BFF&labelColor=24292f" alt="GitHub 星标"></a>
  <a href="https://github.com/FELIXDAD/betterAfterEffects/releases"><img src="https://img.shields.io/github/downloads/FELIXDAD/betterAfterEffects/total?style=flat&label=%E4%B8%8B%E8%BD%BD&color=3B6BFF&labelColor=24292f" alt="下载次数"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-Apache--2.0-3B6BFF?style=flat&labelColor=24292f" alt="许可证 Apache-2.0"></a>
  <img src="https://img.shields.io/badge/macOS%20%7C%20Windows-3B6BFF?style=flat" alt="支持 macOS 和 Windows">
</p>

<p align="center"><sub>中文 · <a href="README.en.md">English</a></sub></p>

<h2 align="center">开源、免费的 AE 替代品。</h2>

<p align="center">
  直接打开你的 .aep，AE 的插件和脚本接着用。<br>
  几个人能一起改同一个项目，AI 也能动手帮忙。
</p>

<!-- 宣传片上线后，“看看它怎么工作”换成视频链接。 -->
<h3 align="center"><a href="https://github.com/FELIXDAD/betterAfterEffects/releases/latest"><ins>下载 BAE</ins></a> &nbsp;·&nbsp; <a href="#能做什么"><ins>看看它怎么工作 →</ins></a></h3>

<p align="center">
  <img src="docs/images/bae-hero.jpg" alt="BAE 的主界面：蓝色动效工程的合成、时间轴和属性面板；前面的终端里是 Claude 通过 MCP 搭这个工程时的真实调用" width="960">
</p>

## 能做什么

<table>
<tr>
<td width="50%" valign="middle">

### 打开 .aep，存回 .aep

用 BAE 打开你的 AE 工程，图层、关键帧、表达式、蒙版和效果都在。改完存回 .aep，覆盖前自动留一份备份。

[文档 →](docs/user/ae-interop.md)

</td>
<td width="50%">
<picture><source srcset="docs/images/feature-aep.webp" type="image/webp"><img src="docs/images/feature-aep.poster.jpg" alt="在 BAE 里打开一个 AE 做的 .aep：项目、11 个图层和画面都在" width="100%"></picture>
</td>
</tr>
<tr>
<td width="50%" valign="middle">

### AE 插件和脚本接着用

AE 插件文件夹里的第三方效果插件直接能用；.jsx 脚本、ScriptUI 和 CEP 扩展面板也能跑。动图里是用“文件 › 脚本”给 30 个图层上色。

[文档 →](docs/releases/0.2.0.md#ae-插件和脚本)

</td>
<td width="50%">
<picture><source srcset="docs/images/feature-script.webp" type="image/webp"><img src="docs/images/feature-script.poster.jpg" alt="从“文件 › 脚本”运行一个脚本，时间轴上图层的颜色跟着变" width="100%"></picture>
</td>
</tr>
</table>

<!-- 其余几行（图表编辑器、一起改、让 AI 动手、版本历史、打包、换皮肤）等主图和前两行确认后再加。 -->

## 安装

到 [GitHub Releases](https://github.com/FELIXDAD/betterAfterEffects/releases/latest) 下载：Mac 选 `aarch64-macos.dmg`（Apple 芯片，macOS 12 及以上），Windows 选 `x86_64-windows.zip`（Windows 10 / 11，64 位）。现在是开发版（0.2.0），会有 bug。

<details>
<summary>Mac 第一次打开被拦住？看这里</summary>

安装包没有经过苹果公证，要放行一次：

1. 打开 `.dmg`，把 BAE 拖进“应用程序”，然后双击打开。系统说无法验证这个应用时，先关掉提示。
2. 打开“系统设置 → 隐私与安全性”，往下找到关于 BAE 的提示，点“仍要打开”。
3. 再确认一次“打开”。之后就能直接打开了。

Windows 上如果出现“Windows 已保护你的电脑”，点“更多信息”，再点“仍要运行”。

</details>

详细步骤见 [安装和第一次打开](docs/user/install.md)，改了什么见 [0.2.0 发布说明](docs/releases/0.2.0.md) 和 [更新记录](CHANGELOG.md)。

## 还不行的

- 存回 `.aep` 只在 Mac 版 AE 26.2.1 上验证过。网格变形的数据、伪效果、基本图形、停用的表达式等还写不进 `.aep`，保存前会全部列出来。
- 第三方插件还在一款一款地验证，Windows 上有几款还不能用。
- Windows 上还解不了 H.264 4:2:2 10 位的素材，要先转成 ProRes 或 H.264 4:2:0。
- 浮动面板在 Windows 上还画在主窗口里，独立窗口目前只有 Mac 版。
- 还没有 Intel Mac 和 Linux 的安装包。

完整的列表在 [0.2.0 发布说明](docs/releases/0.2.0.md#已知问题与限制)。

## 遇到问题

到 [Issues](https://github.com/FELIXDAD/betterAfterEffects/issues/new) 提一个，写清楚：

- 系统和版本：macOS 或 Windows 的版本号，BAE 的版本（“关于 BAE”里有）。
- 怎么做会出问题，最好附截图或录屏。
- 日志：Mac 在 `~/Library/Logs/BAE/`，Windows 在 `%LOCALAPPDATA%\BAE\Logs\`，崩溃报告在里面的 `Crashes` 文件夹。
- 能的话附上工程，或者一个能复现问题的小工程。

## 给开发者

[编译和运行](docs/BUILDING.md) · [产品愿景](docs/VISION.md) · [技术架构](docs/ARCHITECTURE.md) · [工作流](docs/WORKSTREAMS.md) · [给开发 Agent 的规则](AGENTS.md) · [用户文档](docs/user/README.md)

## 许可证

[Apache License 2.0](LICENSE)。

After Effects 是 Adobe 的商标。BAE 是独立的开源项目，和 Adobe 没有关系，也没有得到 Adobe 的认可。
