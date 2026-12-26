# BAE 和 Premiere 直接连着用：方案（做甲，还没有动手）

要的效果：BAE 的合成放在 Premiere 的时间轴上，在 BAE 里一改，那边自动换上；Premiere 里选中几个片段，一点就进 BAE 做动效。

## 两条路

| | 甲：Premiere 里一个小面板 | 乙：Premiere 直接向 BAE 要画面 |
| --- | --- | --- |
| 怎么做 | 面板和 BAE 走本机连接，和 Illustrator 那套一样。BAE 在后台把合成渲成带透明的视频，面板让 Premiere 换上新文件 | 写一个 Premiere 的导入器插件，Premiere 每要一帧，就向开着的 BAE 要 |
| 能不能做 | 能。要用的操作 Premiere 都公开给脚本了：放片段、换素材文件（`changeMediaPath`）、刷新、导出选中的序列 | 理论上能，**不建议**。插件的数据结构只写在 Adobe 的 SDK 头文件里，规矩是不许用；公开的说明书没有写全，剩下的只能靠试 |
| 改完多久看到 | 重渲那一段的时间加上 Premiere 换文件。按 0.2.4 量的数，1080p 60 帧大约 0.1–0.2 秒，4K 60 帧 0.4–0.8 秒。Premiere 换文件要多久没量过，估计一两秒以内 | 下一次画面刷新就是新的 |
| 播放时 | 和普通视频一样快，BAE 关着也能播 | 每帧都要 BAE 现渲再传过来（4K 一帧 33 MB），和 Premiere 自己抢显卡；BAE 没开就是黑的 |
| 会不会拖垮 Premiere | 不会，出错只影响面板 | 插件在 Premiere 进程里，出错会带着它一起崩 |
| 交给别人 | 视频文件在，谁都能打开 | 对方也要装 BAE 和插件 |

**做甲，不做乙**（2026-12-26 定）。 乙省下的只有那一两秒，换来的是崩溃风险和法律上说不清的地方。

## 甲怎么做

1. **放到 Premiere**：BAE 里点“发送到 Premiere”，或者在面板里选合成。BAE 渲到工程旁边的“工程名 素材/Premiere”文件夹：Mac 用 ProRes 4444，Windows 用 QuickTime 动画（两种 BAE 都已经能写，都带透明）。面板导入，放到播放头的位置。
2. **改了就更新**：BAE 里停手半秒后，只重渲改动碰到的那几帧，没变的帧原样抄过去，写成新文件，再让面板换上。片段在 Premiere 里做的裁剪、效果、关键帧都不动。旧文件等 Premiere 松手了再删，每个合成只留最新一份。正在播放或导出时不抢显卡，等空下来再渲。
3. **从 Premiere 送进 BAE**：选中片段，点一下。面板让 Premiere 把序列导成 XML，连同选中的是哪几个一起交给 BAE，走已经做好的导入，变成一个合成；再按第 1 条放回去，盖住原来的片段（原片段留在下面，关掉）。
4. **断了怎么办**：BAE 没开时 Premiere 照常播现有文件；重新打开后面板比一下时间，旧的就更新。

面板先用 CEP，和 Illustrator 的面板同一种，Premiere 2022 到 26 都能用。Adobe 说 2027 年 12 月起商店不收新的 CEP 面板，2028 年 12 月起默认关掉。新的 UXP 面板在 Mac 上不许连不加密的本机地址，要多做一层证书，所以放到以后；和 Premiere 打交道的部分单独放，到时只换外壳。

## 要多久

甲我自己做大约两三个小时，大部分是编译和测试（第 1 步差不多的代码量用了一个小时）；不算等硬盘。真 Premiere 上的来回要有人在装了它的电脑上跑，这部分的时间我估不了。乙没有头文件，靠试，估不出来。

## 定下来的

- 视频放在工程旁边的“工程名 素材/Premiere”。合成没有透明时用不带透明的格式，文件小很多。
- 渲之前看磁盘够不够，不够先提示，不写到一半失败。正在写的文件用临时名，写完再换名。
- 面板的样子和说法跟 Illustrator 那块一样。
- 本机连接从 `apps/bae/src/illustrator_link.rs` 里拆成两边都能用的，只搬家，不改行为。等 Illustrator 第一步合进 `dev-0.3-ai` 后，从那里拉分支拆。

资料：[Premiere 脚本手册](https://ppro-scripting.docsforadobe.dev/)、[UXP 联网限制](https://developer.adobe.com/premiere-pro/uxp/resources/recipes/network)、[CEP 停用时间](https://developer.adobe.com/uxp/migration-center/)、[导入器说明](https://premiere-plugin-sdk-guide.readthedocs.io/importers/importers.html)。
