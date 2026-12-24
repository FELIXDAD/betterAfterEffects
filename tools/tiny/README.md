# 体积实验的对比工具

在同一台测试机器上比较两个同平台、同架构的发布程序。比较工具需要 Python 3.9 或更新版本。只在有渲染条件的机器上运行，Windows 可用 GitHub 托管机。

```text
python tools/tiny/compare.py base/bae.exe candidate/bae.exe
python tools/tiny/compare.py base/bae.exe candidate/bae.exe --project fixture.bae --comp Main --frames 0 5 12
```

程序输出 Markdown 差异表，并列出新增、缺失和改变的项目键。退出码 0 表示已检查各项一致，1 表示有差异，2 表示缺测或检查中断。程序文件大小只列数值，不影响退出码。

默认由基线生成一份两层动画工程，两边各用独立的临时 BAE_HOME 和安全模式读同一份工程。每个 PNG 检查数据块边界和 CRC，再比较文件的全部字节，含透明度和元数据。默认工程还要求两帧不同。工程参数只用测试副本，外部素材应保留相对位置。

## 随构建采集清单

在生成各自发布程序的干净、独占构建目录中，在发布后运行一次。Mac 用相应的 bae 路径。对基线可从实验分支复制 tools/tiny 目录，无须改基线提交。

```text
python tools/tiny/registry.py target/release/bae.exe
```

这个步骤临时将一个测试加入应用原有的界面文字测试模块，单独运行该测试，随后恢复源码。它从同一份源代码的测试程序读取命令及参数、效果及参数、菜单、键位、翻译表、名称和媒体格式。保留生成的 `bae.exe.tiny.json` 在对应程序旁，文件含程序 SHA-256。清单属于测试资料，放在发布包之外。Mac 签名后把程序复制到测试目录，清单放在副本旁，勿修改应用包。切勿给来源不明的二进制补配清单。

比较时还会直接调用两个发布程序的命令行帮助、MCP 标准输入输出接口和脚本引擎，逐项比对工具描述、参数、脚本可见的效果，以及全局对象、构造函数原型和常用实例的接口。未提供清单时仍做这些检查和图像比较，缺测的组不能通过。测试程序的注册表不能证明发布版每条实现路径都可用。动态菜单、仅在窗口里开放的工具、运行时生成的文案和第三方插件行为仍需各自的专项检查。

只测比较逻辑，不运行 BAE 时用 `python -B tools/tiny/test_compare.py`。

## Windows 专项

在独立的 GitHub Windows 桌面运行。需要 `psutil`。每项按基线、候选交替三对，分别建立设置目录。时间和进程内存各取中位数。超过 2% 会在报告里标出，结果抖动时不能据此宣称更快。

```text
python tools/tiny/startup_windows.py base/bae.exe candidate/bae.exe
python tools/tiny/perf_windows.py base/bae.exe candidate/bae.exe
python tools/tiny/fxc_modes.py release
```

第一个脚本记录窗口出现时间和一秒后的工作集。第二个用基线生成固定种子的 128 层工程，分别测无窗口打开、同一进程里通过 MCP 合成八帧半分辨率预览、命令行导出八帧全分辨率 PNG。时间包括进程和 GPU 初始化，内存取进程存活时读到的工作集峰值。逐帧核对原始 PNG 字节。预览结果不代表实时播放帧率，也未覆盖用户的大型媒体工程。

第三个脚本需要 Python 3.14、`blake3` 和 `psutil`。在一次性 Windows 作业里先把未改动的两个安装包分别解到 `trial/base` 与 `trial/candidate`。它记录窗口、后台预热、窗口出现一秒后和预热完成一秒后的工作集、观察期间的工作集峰值。每对启动后另查是否多生成了着色器缓存。候选版必须没有实验计时代码。

比较两套安装包里的预编着色器和文档使用 `python tools/tiny/check_fxc.py base.zip candidate.zip`，需要 Python 3.14 和 `blake3`。此步骤不运行程序。
