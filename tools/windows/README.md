# 真窗口测试（Windows）

开真的 `bae.exe`，用 SendInput 真的按键、真的点鼠标，用真的系统剪贴板，再从 BAE 的 Agent 端口（`docs/agent-guide/connect-claude-code.md`）读工程，看结果对不对。

别的测试直接叫命令，管不到按键有没有送到窗口。0.2.3 的 Ctrl+V 就是这样漏掉的：命令测了一千多次都对，窗口里按下去没有反应。

**只在没人用的电脑上跑**（GitHub 的 Windows 机器）：会占用键盘、鼠标和剪贴板。

```
python tools/windows/run_all.py path/to/bae.exe out            # 全部
python tools/windows/run_all.py path/to/bae.exe out paste_keys # 只跑一个
```

要 `pip install pillow` 才有截图；`press_keys.py` 还要 `comtypes`（用系统的辅助功能接口读面板上显示了什么）。每个测试的输出、BAE 的日志和截图在 `out/<名字>/`。有一项不对，退出码是 1。

发布包（`ci.yml` 的 `packages_only` 和版本标签）出来以后，CI 自动拿包里的 `bae.exe` 跑一遍。

| 文件 | 测什么 |
| --- | --- |
| `paste_keys.py` | 从欢迎页打开 `.aep`，粘贴 Illustrator 复制的图形：焦点在各个面板、剪贴板里有没有文字、文字框里、读不出来的 |
| `press_keys.py` | 快捷键按下去，工程或界面变得对不对，Ctrl+Z 能不能退回。总入口只按最常用的 25 个（`--often`，焦点在时间轴，约 10 分钟）。全部 63 个在时间轴和合成面板各按一遍要 35 分钟，手动运行 `window-full.yml` |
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
- 找系统对话框要认进程（`bae.dialog`）：桌面上有别的隐藏窗口，类名一样。
- 改完看一遍截图。
