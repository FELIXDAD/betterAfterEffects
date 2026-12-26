# 在真的 Premiere 上核对一次

一个脚本自己跑完，不用人看着。大约 30–40 分钟，占 5 GB 左右，跑完把 `results` 文件夹交回来。

## 要什么

- Windows，装了 Premiere 2026。更老的版本打不开这里的 `.prproj`，脚本会改用 XML 接着跑，但最想知道的那一条就问不到了。有 After Effects 2026 更好，没有就跳过那一半。
- 已经登录好 Adobe 账号，Premiere 自己打开时不会停在登录、更新或者欢迎页。
- Premiere 和 After Effects 都关着。脚本发现它们开着就不开始，不会去关别人的。
- 文件夹放在只有英文的路径里，例如 `D:\AITEMP\bae-pr-check`。磁盘至少剩 8 GB。
- 跑的时候屏幕不要锁，不然截不了图，别的不影响。

## 怎么跑

双击 `run.cmd`，或者：

```
powershell -NoProfile -ExecutionPolicy Bypass -File run.ps1
```

只跑其中几步，写它们的名字，用逗号隔开，中间不要空格。一步要靠前面哪一步，会自己先做；不要 After Effects 那一半就加 `-NoAfterEffects`：

```
powershell -NoProfile -ExecutionPolicy Bypass -File run.ps1 -NoAfterEffects -Only import_xml,frames_xml,open_older
```

它会临时在当前用户下装一个看不见的 Premiere 扩展，打开 Adobe 的“允许没有签名的扩展”开关，跑完两样都还原。

## 它自己会停

每一步都有时限。Premiere 弹出窗口问“确定”时，它截图，把窗口里的字记进 `results\windows.txt`，按那个按钮；没有按钮的，等 20 秒再关。“导入文件”“打开项目”这类进度窗不碰，关掉它等于取消那一步。卡住或者自己退出时，它结束自己打开的那个 Premiere，重开后从下一步接着跑；重开 3 次还不行就停。原因写在 `results\RESULT.txt` 最上面，每一步的结果在下面。

它只结束自己打开的程序，里面的工程都是 `results` 里的副本。登录和授权的窗口它不点。

如果 `RESULT.txt` 说“检查没有启动”：看截图，处理掉挡着的窗口，再跑一次。

## 它做什么，要知道什么

| 步骤 | 要知道什么 |
| --- | --- |
| `open_base`、`describe_base`、`frames_base` | BAE 写的 `.prproj`，Premiere 能不能打开；素材有没有连上；时间、缩放、速度、倒放、不透明度、音量读出来是多少；倒放和变速的第一帧是哪一帧 |
| `transitions`、`effects`、`movie_check`、`sound_check`、`frames_check` | Premiere 自己的交叉溶解（新旧两种）、渐隐为黑、渐隐为白、恒定功率、恒定增益、指数淡化每一帧是多少；裁剪羽化、色阶、高斯模糊（新旧两种）、变换、Lumetri 的画面。用来和 BAE 导入以后的画面比 |
| `save_check` | 同一条序列由 Premiere 存成 `.prproj` 和 XML。给导入用的真样本 |
| `open_comp`、`movie_comp`、`save_comp` | BAE 导出的合成打开以后，和 BAE 自己渲的画面比；带透明的片段边缘有没有黑边；Premiere 再存一次，看它改了什么 |
| `import_xml`、`frames_xml`、`movie_xml`；`import_otio`、`frames_otio`、`movie_otio` | 同一个合成的另外两种格式。Premiere 导入 XML 以后写的“FCP 转换结果”也读进这一步的结果 |
| `import_base_xml`、`frames_base_xml` | `open_base` 那条序列的 XML：变速、倒放、关键帧 |
| `open_older` | 按 Premiere 25.6 的版本号写的工程，26 会不会要求转换 |
| `import_otio_named` | OTIO 里有一段视频是脱机的：换个名字、第二次再导，看是不是还这样 |
| `sound_base`、`sound_xml` | 声音在不在 |
| `panel_place`、`panel_swap` | “改了就更新”靠不靠得住：视频放上时间轴，换成新文件以后多久画面变，片段的长度和位置变不变，旧文件多久能删 |
| `panel_take` | 选中的片段交给 BAE 要多久，存出来的工程里有没有选中的内容 |
| After Effects | AE 导入同一个 `.prproj` 以后，图层和画面是什么样 |

不能用脚本摆出来、这次不核对的：蒙版、时间重映射的坡度上再加关键帧、动态链接的合成。

## 结果拿回来以后（在 Mac 上）

```sh
bridges/pr/check/compare.py RESULTS PACKAGE --bae target/debug/bae --work WORK
```

把 Premiere 存的工程导进 BAE，渲同样的几帧，列出每一帧差多少；差得多的留一张对照图。

## 做这个文件夹（在 Mac 上）

```sh
# 素材：crates/bae-interop-edit/tests/data/make_ae_projects.jsx 开头的五条 ffmpeg 命令，做在 FOOTAGE 里
cargo run -p bae-interop-edit --example premiere_check -- FOOTAGE BASE
# 在 BAE 里把同一个合成 Main 导出三次：COMP/Main.prproj、COMP/Main.xml、COMP/Main.otio
bridges/pr/check/pack.py OUT --footage FOOTAGE --base BASE --comp COMP --ae ae_main.prproj
```

`bridges/pr/tests/harness.js` 用一个假的 Premiere 跑全部步骤；Windows 的 CI 上 `run.ps1` 也照样排练一遍，包括中途退出和卡住（`crates/bae-interop-edit/tests/premiere_scripts.rs`）。
