# 小启动器的取舍

## Windows

本轮在 GitHub 的隔离桌面上比较两条路径。

1. 从基线 ZIP 直接运行 `bae.exe`。
2. 让 `tools/tiny/launcher.c` 生成的启动器调用 `program/bae.exe`。原发布包的全部文件放在 `program` 下，主程序经系统 `compact /C /EXE:LZX` 处理。Windows 按需读取原始程序。启动器传递原始参数、重定向句柄和退出码，不另存展开副本，不申请可执行内存。

第二条路径的逻辑文件大小必然增加一个启动器。Windows 的文件系统压缩也不会跟随普通 ZIP 解压自动恢复。实验把磁盘占用、目录内所有文件长度和重新压缩的 ZIP 分别记账。若按三项体积目标评估，单靠这种办法应淘汰。它还可以回答额外进程与按需读取对首次窗口的代价。

实验次序为 A、B 交替三对，均用新设置目录。窗口时间从创建进程前到首次找到该进程树里宽度超过 500 的可见窗口。1 秒后相加各进程工作集，可能重复计算共享页。这里没有测首次可交互、预览、导出或峰值内存。另用原配套的 PDB 和现有符号化工具定位一次受控的崩溃。Microsoft Defender 需在测试机上实际可用，扫描、威胁记录或文件检查缺少一项就不能确认通过。

- [系统文件压缩选项](https://learn.microsoft.com/en-us/windows-server/administration/windows-commands/compact)
- [Windows 进程参数及句柄](https://learn.microsoft.com/en-us/windows/win32/api/processthreadsapi/nf-processthreadsapi-createprocessw)
- [Defender 扫描的返回状态](https://learn.microsoft.com/en-us/defender-endpoint/command-line-arguments-microsoft-defender-antivirus)

## macOS

优先保留单个原生 Mach-O 入口，利用系统按页加载。压缩对象限定在安装镜像与只读数据。若评估双入口，把独立的可执行主程序和助手放在 `Contents/MacOS`，启动器通过系统启动已签名的程序。不能往已签名包里写文件。若要解出副本，应把原压缩文件和副本都算上，还要单列解压时间和缓存大小。常规发布构建不需要新增 JIT 权限。

沿用仓库的打包顺序，先签每个可执行程序，再签最外层应用包。在磁盘镜像挂载后和复制安装后各检查相应的应用包。对每个 Mach-O 用 `dwarfdump --uuid` 核对其 dSYM，最后用受控崩溃核对函数和源代码位置。临时签名与正式分发签名、公证要分开记录。

```sh
codesign --verify --deep --strict --verbose=2 BAE.app
dwarfdump --uuid BAE.app/Contents/MacOS/bae
dwarfdump --uuid bae.dSYM
```

这里给出 Mac 的方案，实际签名和运行结果由打包机记录。

- [Apple 关于嵌套代码的签名顺序及校验](https://developer.apple.com/library/archive/technotes/tn2206/_index.html)
- [Apple 关于可执行内存与 Hardened Runtime 的限制](https://developer.apple.com/documentation/apple-silicon/porting-just-in-time-compilers-to-apple-silicon)
