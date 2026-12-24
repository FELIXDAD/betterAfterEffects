# 真窗口测试（Windows）

开真的 `bae.exe`，用 SendInput 真的按键、真的点鼠标，用真的系统剪贴板，再从 BAE 的 Agent 端口（`docs/agent-guide/connect-claude-code.md`）读工程，看结果对不对。

别的测试直接叫命令，管不到按键有没有送到窗口。0.2.3 的 Ctrl+V 就是这样漏掉的：命令测了一千多次都对，窗口里按下去没有反应。

**只在没人用的电脑上跑**（GitHub 的 Windows 机器）：会占用键盘、鼠标和剪贴板。

```
python tools/windows/run_all.py path/to/bae.exe out            # 全部
python tools/windows/run_all.py path/to/bae.exe out paste_keys # 只跑一个
```

要 `pip install pillow` 才有截图。每个测试的输出、BAE 的日志和截图在 `out/<名字>/`。有一项不对，退出码是 1。

发布包（`ci.yml` 的 `packages_only` 和版本标签）出来以后，CI 自动拿包里的 `bae.exe` 跑一遍。

| 文件 | 测什么 |
| --- | --- |
| `paste_keys.py` | 从欢迎页打开 `.aep`，粘贴 Illustrator 复制的图形：焦点在各个面板、剪贴板里有没有文字、文字框里、读不出来的 |
| `fetch_ahead.py` | Illustrator 现算数据要很久时：窗口到前面就先取好，取到一半按 Ctrl+V 接着等同一份，路过不取 |
| `bae_window.py` | 公用部分，不是测试 |
| `run_all.py` | 总入口 |

## 加一个测试

1. 新文件 `tools/windows/<名字>.py`，参数是 `bae.exe 输出文件夹 工程.aep`。
2. 从 `bae_window` 引用：`start` 开 BAE，`open_project` 打开工程，`press`、`click`、`write` 操作，`Clipboard` 放剪贴板，`bae.tool(...)` 问工程，`bae.shot(...)` 截图，`Results` 记结果。
3. 在 `run_all.py` 的 `TESTS` 里加一行。

写的时候注意：

- **先证明按键送到了，再说结果不对。**放一个一定会成功的对照（`paste_keys.py` 最后粘贴 BAE 自己的图层）。工程没打开、合成没建出来时，“没有反应”什么也说明不了。
- **等东西出现，不要等固定的时间。**CI 的机器没有显卡，对话框可能晚好几秒才出来，用 `until`。
- 欢迎页上快捷键不起作用，要点按钮。
- 找系统对话框要认进程（`bae.dialog`）：桌面上有别的隐藏窗口，类名一样。
- 改完看一遍截图。
