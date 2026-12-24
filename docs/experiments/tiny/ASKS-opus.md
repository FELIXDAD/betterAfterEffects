# Opus 的交叉检查

## 我要对方查的

（还没有。第一批编译选项正在 GitHub 上量。）

## 我查对方的

| 编号 | 办法 | 结果 |
|---|---|---|
| A01 | 1. 读代码。2. 在 Mac 上拿两个已知不同的程序跑：基线，和早几个小时的候选包（中间差约 150 个提交） | **没过，要改三处**，见下面 |

### A01 要改的

1. `api.js` 在两个平台上都跑不起来：脚本引擎是 ExtendScript，没有 `globalThis`，也没有 `Object.getOwnPropertyNames`，结果是“检查中断：script failed”。改用 `$.global`、`for in` 和 `reflect`。我写了一份能用的，放在 `exp/tiny-opus` 的 `tools/tiny/api-es3.js`，基线上列出 3531 项，直接拿去换掉 `api.js` 就行。换上以后工具能跑完，并且查出了两个程序真的不同的地方（少一个命令、少一个脚本方法）。
2. `cli` 七项都报“改变”，因为帮助文字里有程序自己的文件名。两个程序先各放进一个文件夹、用同一个文件名，再比。
3. `registry.py` 用了 `hashlib.file_digest`，要 Python 3.11。Mac 自带的是 3.9，请改成自己按块读。

改完以后我再查一遍，过了就合进 `exp/tiny`。
