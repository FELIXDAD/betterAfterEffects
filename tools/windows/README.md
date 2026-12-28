# 真窗口测试（Windows）

开真的 `bae.exe`，用 SendInput 真的按键、真的点鼠标，用真的系统剪贴板，再从 BAE 的 Agent 端口（`docs/agent-guide/connect-claude-code.md`）读工程，看结果对不对。

别的测试直接叫命令，管不到按键有没有送到窗口。0.2.3 的 Ctrl+V 就是这样漏掉的：命令测了一千多次都对，窗口里按下去没有反应。

**只在没人用的电脑上跑**（GitHub 的 Windows 机器）：会占用键盘、鼠标和剪贴板。

```
python tools/windows/run_all.py path/to/bae.exe out            # 全部
python tools/windows/run_all.py path/to/bae.exe out paste_keys # 只跑一个
```

要 `pip install pillow` 才有截图；`press_keys.py` 和 `use_mouse.py` 还要 `comtypes`（用系统的辅助功能接口读面板上显示了什么）。每个测试的输出、BAE 的日志和截图在 `out/<名字>/`。有一项不对，退出码是 1。

发布包（`ci.yml` 的 `packages_only` 和版本标签）出来以后，CI 自动拿包里的 `bae.exe` 跑一遍，每个测试一台机器，同时跑，约 10 分钟。加了测试，也要加进 `ci.yml` 里 `window` 的 `matrix`。

| 文件 | 测什么 |
| --- | --- |
| `paste_keys.py` | 从欢迎页打开 `.aep`，粘贴 Illustrator 复制的图形：焦点在各个面板、剪贴板里有没有文字、文字框里、读不出来的 |
| `press_keys.py` | 快捷键按下去，工程或界面变得对不对，Ctrl+Z 能不能退回。总入口只按最常用的 25 个（`--often`，焦点在时间轴，约 10 分钟）。全部 63 个在时间轴和合成面板各按一遍要 35 分钟，手动运行 `window-full.yml` |
| `use_mouse.py` | 鼠标做的事：拖素材、图层条、关键帧、图层次序、工作区、数值、效果、画面里的图层，双击文字改字，点色块，右键菜单，滚轮，按住空格和中键平移，菜单里新建，点各种空白处。看工程或界面对不对，Ctrl+Z 一次能不能退回。总入口只做最常用的 25 件（`--often`，约 5 分钟）；全部 58 件约 10 分钟，直接运行这个文件，不加 `--often` |
| `reveal_keys.py` | U、UU、E、EE 按下去时间轴列出哪些属性；带十几行表达式的属性，文字框收着，点小箭头才打开。约 3 分钟 |
| `fill_expressions.py` | 在时间轴里只用键盘写表达式：补全列表用回车、Tab、小键盘回车填，上下键换，Esc 关，移动光标以后回车是换行，Ctrl+Z 一次退掉。约 3 分钟；`--ime` 开着微软拼音 |
| `change_scale.py` | BAE 开着时把系统缩放从 150% 改成 100%、125% 再改回来，菜单栏下面不留旧文字（#227）。会改这台电脑的缩放，跑完改回去；约 1 分半 |
| `fetch_ahead.py` | Illustrator 现算数据要很久时：窗口到前面就先取好，取到一半按 Ctrl+V 接着等同一份，路过不取 |
| `saved_art.py` | .ai 素材跟着文件变：Illustrator 那样存一次、直接写进去、换三十次素材、关掉工程再打开、退出，每一步都限时 |
| `quiet_scripts.py` | 脚本向系统查东西时桌面上不冒出黑窗口（BAE 开着、最小化各一遍），浮动面板四边有线 |
| `own_folders.py` | 没装 AE 的电脑：插件、脚本、面板放进 `bae.exe` 旁边的文件夹，菜单里有、用得上；放错地方的有提示，点一下打开文件夹；同一个包再解压覆盖一次，放的东西都在。然后装上两个假的 AE（2025、2026），两个版本的插件和脚本都找得到，2026 卸载剩下空文件夹时 2025 的照样找到。要 `rustc`（用 `test_plug_in.rs` 现编插件），会在 `C:\Program Files\Adobe` 里建文件夹，跑完删掉；那里已经有 AE 的电脑上不建，这一段跳过。安装包用环境变量 `BAE_PACKAGE` 给，不给就跳过再解压一次 |
| `found_not_used.py` | 插件找到了却用不上：缺一个 DLL 的插件，左下角点“查看原因”写着缺哪个，首选项“插件和脚本文件夹”那一页也列着；把 DLL 放回去，点“重新查找”，菜单里就有了，用得上。没有登记过的 AE（放在硬盘的常用位置）、只登记了 `.aep` 用它打开的 AE，里面的插件都找得到。最后用中文界面再看一遍那一页。要 `rustc`；会在 D 盘（没有就用 C 盘）根目录建 `Adobe After Effects 2023`，在当前用户的注册表里登记 `.aep`，跑完都去掉；装着 AE 的电脑上不跑 |
| `auto_save.py` | 自动保存会不会丢工作：没存过的工程自动保存以后，把 BAE 强行结束；再打开时会问，不回答就一直留着那份副本，做多少新工程都顶不掉；从副本打开、按 Ctrl+S 会问存哪里，存好的文件以后不会被 BAE 删。间隔设成 1 分钟，约 10 分钟。这两种丢法用 0.2.6 的 Mac 正式包重现过；这个脚本没有在 0.2.6 上跑过 |
| `presets.py` | 动画预设：AE 存在“文档”里的 `.ffx` 搜得到，双击、拖到图层上、从资源管理器拖到图层上都套得上；属性拖进“效果和预设”面板、“动画 ▸ 保存动画预设”都出保存窗口，存完马上列出来，再套给别的图层是一样的。存出来的留在 `out/presets/saved`，拿去给 AE 打开。会在“文档”的 `Adobe\After Effects 2026\User Presets` 里放文件，跑完删掉 |
| `update_itself.py` | BAE 自己更新：小框自己出来、下载有进度、重启成新版并打开原来的工程、用户放的文件还在；再来一个一启动就退出的新版，换回上一版并说明。要两份用测试公钥编的 BAE（文件开头写着怎么编），所以不在总入口里 |
| `panel_checks.py` | 扩展面板里的 Node：打开 `crates/bae-cep/tests/panel` 那个扩展，让它启动程序、读写文件、加密、收发 HTTP，结果和 AE 的（`expected.json`）逐项比。约半分钟 |
| `covered_panel.py` | 两个扩展面板，一个浮动着盖住另一个的一角（#2273）：数屏幕上两种颜色各剩多少，点被盖住的地方算谁的；菜单、对话框盖上去也一样，开着对话框时页面不收点击 |
| `test_plug_in.rs` | `own_folders.py`、`found_not_used.py` 用的 AE 插件：把图层涂成一种颜色 |
| `walk_bai.py` | BAI 的窗口从头用到尾：新建、画、挪、打字、上色、剪开、图层换次序、参考线，存成工程和 `.ai`，退出再打开 `.ai`，共 40 步，约 8 分钟。参数是 `bai.exe 输出文件夹`；打试用包时自动跑（`trial.yml`） |
| `switch_hdr.py` | BAE 开着时显示器的 HDR 开了又关：窗口换画面格式，全程录屏，看不出换过（#2505、#2554）。显示器的状态由一个文件代说，只有调试版认，所以不在总入口里，要手动给它 `target\debug\bae.exe` |
| `plugin_windows.py` | 插件自己开的窗口：读取、画帧时不露面、不抢键盘；真在等人的（注册框、消息框）从左下角点出来，填字、点确定或关掉，插件和 BAE 都接着能用。要另给 `--plugin`（`crates/bae-aex-runner/examples/opens_windows.rs` 编出来的，改名 `.aex`），所以不在总入口里 |
| `releases_page.py` | `update_itself.py` 用的假发布页，Mac 那边（`tools/mac/update_itself.py`）也用它 |
| `bae_window.py` | 公用部分，不是测试 |
| `run_all.py` | 总入口 |

## 加一个测试

1. 新文件 `tools/windows/<名字>.py`，参数是 `bae.exe 输出文件夹 工程.aep`。
2. 从 `bae_window` 引用：`start` 开 BAE，`open_project` 打开工程，`press`、`click`、`write` 操作，`Clipboard` 放剪贴板，`bae.tool(...)` 问工程，`bae.shot(...)` 截图，`Results` 记结果。
3. 在 `run_all.py` 的 `TESTS` 里加一行。

写的时候注意：

- **先证明按键送到了，再说结果不对。**放一个一定会成功的对照（`paste_keys.py` 最后粘贴 BAE 自己的图层）。工程没打开、合成没建出来时，“没有反应”什么也说明不了。
- **等东西出现，不要等固定的时间。**CI 的机器没有显卡，对话框可能晚好几秒才出来，用 `until`。
- 取焦点点面板的标签（`press_keys.py` 的 `Desk.tab`），不要点面板的空白处：机器慢的时候那一下点击比脚本晚到，把刚选中的图层又清掉了。
- 播放的时候不要向 BAE 提问，没有显卡的机器上它顾不上回答。看画面有没有动。
- 开着中文输入法按一遍：`press_keys.py … --ime`，先在系统里加上微软拼音（`Add-WindowsCapability -Online -Name 'Language.Basic~~~zh-CN~0.0.1.0'`，再把 `zh-Hans-CN` 加进 `Set-WinUserLanguageList`）。
- 先等 BAE 开机后的预热做完（`bae.prepared()`）。有人动鼠标它就停下来让路，边测边等的话，没有显卡的机器上画面会一直落后好几分钟，每件事也慢一倍。
- 用鼠标的，按下、移动、松开之间要等窗口跟上（`use_mouse.py` 的 `Hand.frame`，开头量一次）。没有显卡的机器画一次要好几秒，截图里看到的是几秒前的样子，先问 BAE 三次再看（`Mouse.settle`）。
- 菜单栏是系统的菜单，菜单里的菜单是另一个窗口（`Mouse.menus`）。
- 找系统对话框要认进程（`bae.dialog`）：桌面上有别的隐藏窗口，类名一样。
- 改完看一遍截图。
