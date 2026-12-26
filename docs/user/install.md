# 下载和第一次打开

到项目的 [GitHub Releases](https://github.com/FELIXDAD/betterAfterEffects/releases/tag/v0.2.5) 下载和你的系统对应的文件。请只从这个发布页下载。

| 系统 | 下载这个文件 | 要求 |
| --- | --- | --- |
| Mac | `BAE-0.2.5-aarch64-macos.dmg` | Apple 芯片（Apple Silicon），macOS 12 或更新版本 |
| Windows | `BAE-0.2.5-x86_64-windows.zip` | Windows 10 21H2 或更新版本、Windows 11，64 位（x64），支持 Direct3D 12 的显卡 |

## Mac

1. 打开 DMG，把其中的 `BAE.app` 拖到旁边的“应用程序”（Applications）文件夹，推出磁盘映像。
2. 双击打开 BAE。BAE 用的是本地临时签名（ad hoc），没有 Developer ID 签名，也没有经过苹果公证，所以第一次打开时系统会说无法验证这个应用。先关掉这个提示。
3. 打开“系统设置 → 隐私与安全性”，往下找到关于 BAE 的提示，点“仍要打开”，再确认一次“打开”（可能要输入密码）。之后就能直接打开了。

0.0.1 的 Mac 版是 ZIP：解压后同样把 `BAE.app` 拖进“应用程序”。

## Windows

1. 把 ZIP 完整解压到一个文件夹（不要在压缩包里直接运行），双击 `bae.exe`。
2. 程序没有用发布者证书签名。如果出现“Windows 已保护你的电脑”（SmartScreen），点“更多信息”，再点“仍要运行”。

## 各版本的说明

系统要求、首次打开的提示和已知问题见各版本的发布说明：[0.2.5](../releases/0.2.5.md) · [0.2.4](../releases/0.2.4.md) · [0.2.3](../releases/0.2.3.md) · [0.2.2](../releases/0.2.2.md) · [0.2.1](../releases/0.2.1.md) · [0.2.0](../releases/0.2.0.md) · [0.1.0](../releases/0.1.0.md) · [0.0.1](../releases/0.0.1.md)
