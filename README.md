<div align="center">

<img src="assets/icons/app/bae.svg" width="88" alt="BAE 图标">

# BAE

**开源、免费的 AE 替代品。Mac 和 Windows 都能用，直接打开你现在的 .aep 工程。**

Better After Effects · [English](README.en.md)

</div>

![BAE 的主界面：项目面板、合成查看器、时间轴和版本历史](docs/images/bae-main.webp)

<div align="center">

<table>
<tr>
<td align="center"><a href="https://github.com/FELIXDAD/betterAfterEffects/releases/latest"><b>下载 Mac 版</b></a><br><sub>Apple 芯片 · macOS 12 及以上</sub></td>
<td align="center"><a href="https://github.com/FELIXDAD/betterAfterEffects/releases/latest"><b>下载 Windows 版</b></a><br><sub>Windows 10 / 11 · 64 位</sub></td>
</tr>
</table>

<sub>现在是开发版（0.2.0），会有 bug。<a href="docs/user/install.md">安装和第一次打开</a> · <a href="docs/releases/0.2.0.md">0.2.0 发布说明</a> · <a href="CHANGELOG.md">更新记录</a></sub>

</div>

**Mac 版第一次打开**：安装包没有经过苹果公证，要放行一次。

1. 打开下载的 `.dmg`，把 BAE 拖进“应用程序”，然后双击打开。系统说无法验证这个应用时，先关掉提示。
2. 打开“系统设置 → 隐私与安全性”，往下找到关于 BAE 的提示，点“仍要打开”。
3. 再确认一次“打开”。之后就能直接打开了。

Windows 上如果出现“Windows 已保护你的电脑”，点“更多信息”，再点“仍要运行”。

<p align="center">
<img src="docs/images/bae-graph-editor.webp" width="640" alt="在图表编辑器里拖关键帧的贝塞尔手柄，查看器里的画面跟着变">
<br>
<sub>图表编辑器：拖动关键帧的手柄，画面实时跟着变。</sub>
</p>

## 能做什么

<table>
<tr>
<td width="50%" valign="top">
<img src="docs/images/feature-aep.webp" width="400" alt="打开的工程在时间轴里：图层、关键帧和父级都在">
<p><b>直接打开 .aep，存回 .aep</b><br>“文件 › 打开项目”打开 AE 工程，形状、文字、蒙版、效果、表达式都读进来。改完直接保存回 .aep，覆盖前会在同一文件夹留一份备份。</p>
</td>
<td width="50%" valign="top">
<img src="docs/images/feature-plugins.webp" width="400" alt="BAE 能用的 AE 插件、脚本和扩展面板">
<p><b>用你手上的 AE 插件和脚本</b><br>装在 AE 插件文件夹里的第三方效果插件，直接出现在“效果”菜单里。还能跑 .jsx 脚本、ScriptUI 面板和 CEP 扩展面板。插件在单独的进程里运行，插件崩了不会把 BAE 带走。</p>
</td>
</tr>
<tr>
<td width="50%" valign="top">
<img src="docs/images/feature-gpu.webp" width="400" alt="BAE 渲染输出的一帧">
<p><b>在显卡上算</b><br>预览、拖参数、导出都用 GPU（Mac 上是 Metal，Windows 上是 Direct3D 12）。改一个图层，只重算受它影响的部分。</p>
<!-- 和 AE 的速度对比：正式跑分出来后放在这里。 -->
</td>
<td width="50%" valign="top">
<img src="docs/images/feature-collab.webp" width="400" alt="别人正在改的文字上标着他的名字">
<p><b>几个人一起改同一个项目</b><br>项目放在大家都能访问的文件夹里（比如 NAS），各自打开就是一起改：看得到别人在改哪里、鼠标在哪。版本历史、分支和活动记录都有，改错了能回去。</p>
</td>
</tr>
<tr>
<td width="50%" valign="top">
<img src="docs/images/feature-mcp.webp" width="400" alt="版本历史里，作者一栏写着 Agent">
<p><b>让 AI 帮你动手</b><br>运行中的 BAE 自带 MCP 接口，Claude 这类 AI 助手能直接改你打开的工程：建合成、加图层、加效果、设关键帧。它的每一步都记在活动记录里，看得到、撤得回。</p>
</td>
<td width="50%" valign="top">
<img src="docs/images/feature-skins.webp" width="400" alt="四种界面皮肤：BAE、VS Code 浅色、Dracula、Nord">
<p><b>换一身顺眼的界面</b><br>除了 AE 原来的样子，还有 BAE、VS Code、Codex、Claude Code、One Dark、Dracula、Nord、GitHub 风格的皮肤，也能自己调颜色。</p>
</td>
</tr>
</table>

## 还不行的

- 存回 `.aep` 目前只在 Mac 版 AE 26.2.1 上验证过；Windows 版 AE 打开 BAE 写的 `.aep` 还没实测。有些内容（网格变形、伪效果、基本图形等）还写不进 `.aep`，保存前会全部列出来。
- 第三方插件还在一款一款地验证。Windows 上有几款还不能用，用到它们的帧里没有这个效果，导出时会列出来。
- Windows 上还解不了 H.264 4:2:2 10 位的素材，打开时会提示先转成 ProRes 或 H.264 4:2:0。
- 形状图层里有 8 种混合模式（线性加深、相加、线性光等）还画不了，暂时按正常模式画，并给出提示。
- 浮动面板在 Windows 上还画在主窗口里，独立窗口目前只有 Mac 版。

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
