# CEP 扩展面板

为 After Effects 写的 HTML 扩展面板（CEP，Common Extensibility Platform）可以直接在 BAE 里打开。面板显示在操作系统自带的 WebView 里：macOS 是 WKWebView，Windows 是 WebView2（Windows 10/11 自带的运行时）。BAE 不打包浏览器内核。WebView 只在打开 CEP 面板时创建，不用 CEP 的时候不占资源。

## 装在哪里

BAE 读 AE 用的同一套扩展文件夹，装给 AE 的扩展不用再装一次：

| 平台 | 所有用户 | 当前用户 |
|---|---|---|
| macOS | `/Library/Application Support/Adobe/CEP/extensions` | `~/Library/Application Support/Adobe/CEP/extensions` |
| Windows | `C:\Program Files (x86)\Common Files\Adobe\CEP\extensions`、`C:\Program Files\Common Files\Adobe\CEP\extensions` | `%APPDATA%\Adobe\CEP\extensions` |

每个扩展是一个文件夹，里面有 `CSXS/manifest.xml`。同一个扩展包两处都有时，用当前用户的那份。用 `BAE_HOME` 改过位置的 BAE（便携版、测试）只读 `<BAE_HOME>/data/CEP/extensions`。

## 哪些扩展会加载

照 AE 26（CEP 12）的规则：

- `manifest.xml` 的 `<HostList>` 里要有 `AEFT`，版本范围包含 26.2（`[16.0,99.9]` 这种写法，方括号含端点，圆括号不含；只写一个版本表示最低版本）。
- 扩展要签过名（有 `META-INF/signatures.xml`）。没签名的扩展只在打开调试模式时加载：macOS 上 `defaults write com.adobe.CSXS.12 PlayerDebugMode 1`，Windows 上把注册表 `HKEY_CURRENT_USER\Software\Adobe\CSXS.12` 的字符串值 `PlayerDebugMode` 设成 `1`。这和 AE 是同一个开关。
- 没加载的扩展会在日志里写明原因（不是 AE 扩展、版本不符、没签名且调试模式关闭、manifest.xml 读不了）。

`<UI><Type>` 是 `Panel` 或 `Modeless`、写了 `<Menu>` 的扩展出现在 **窗口 ▸ 扩展** 里，按名字排序。菜单名可以写成 `%KEY%`，从扩展的 `locale/<语言>/messages.properties` 取。

## 面板

CEP 面板和 BAE 自己的面板一样：可以停靠、拖成标签页、浮动，布局随工作区保存，下次启动还在。页面从扩展文件夹里读，相对路径的脚本、样式、图片照常可用。

BAE 画的菜单、对话框或浮动面板挡住 CEP 面板时，面板会暂时隐藏，挡住的东西拿开后再显示：系统 WebView 总是盖在 BAE 自己画的界面上面。

## 已经可用的接口

面板里 `CSInterface.js` 用到的 `window.__adobe_cep__`：

| 接口 | 说明 |
|---|---|
| `getHostEnvironment()` | `appName` 为 `AEFT`，`appVersion` 为 `26.2.0`，语言跟 BAE 的界面语言；`appSkinInfo` 的面板颜色、高亮色来自 BAE 的界面主题 |
| `evalScript(script, callback)` | 在 BAE 的 ExtendScript 引擎里对当前工程执行，回调拿到结果的字符串；出错时是 `EvalScript error.`，和 AE 一样。扩展的主机脚本（manifest 的 `ScriptPath`）在第一次调用前执行一次，之后的调用共用同一个环境：主机脚本和之前的调用定义的函数、全局变量都还在。各扩展默认共用 AE 的 main 引擎；主机脚本写了 `#targetengine "名字"` 的进同名的独立引擎，最后一个用它的面板关掉时释放。每次调用是一个撤销步骤，`app.beginUndoGroup` 的名字照用。`alert()` 显示成 BAE 的提示框 |
| `addEventListener` / `removeEventListener` / `dispatchEvent` | CSXS 事件，在所有打开的 CEP 面板之间传递 |
| 主题变化事件 | `com.adobe.csxs.events.ThemeColorChanged`：BAE 的界面语言变化时，新的主机环境连同这个事件一起发给每个面板 |
| `requestOpenExtension(id)` / `closeExtension()` | 打开另一个扩展的面板，关闭自己 |
| `getSystemPath(type)` | `userData`、`commonFiles`、`myDocuments`、`application`、`hostApplication`、`extension` |
| `getExtensions()`、`getExtensionId()`、`getCurrentApiVersion()`（12.0.0）、`initResourceBundle()`、`getScaleFactor()` | 和 AE 的格式相同 |

`window.cep`（所有扩展都有，和 CEP 一样）：

| 接口 | 说明 |
|---|---|
| `cep.fs` | `readFile`、`writeFile`（`cep.encoding.UTF8` / `Base64`）、`makedir`、`rename`、`readdir`、`stat`（`isFile()`、`isDirectory()`、`mtime`）、`deleteFile`、`chmod`，返回 `{err, data}`，错误码和 CEP 相同；`showOpenDialog`、`showOpenDialogEx`、`showSaveDialogEx` 打开系统的文件对话框 |
| `cep.process` | `createProcess`、`stdout`、`stderr`、`onquit`、`isRunning`、`terminate`、`writeStdin`、`getWorkingDirectory`：启动程序，输出随时回调 |
| `cep.util` | `openURLInDefaultBrowser`（只接受 http、https、mailto）、`registerExtensionUnloadCallback` |

读文件总是可以；写文件、删除、改名、建文件夹和启动程序要打开 **首选项 ▸ 脚本和表达式 ▸ 允许脚本写入文件和访问网络**（和 BAE 的脚本同一个开关，默认关闭；关闭时写文件返回 `ERR_CANT_WRITE`）。

manifest 里有 `--enable-nodejs` 的扩展另有 `require`、`process`、`__dirname`、`__filename`。BAE 不带 Node，下面这些模块是 BAE 自己的替身，同样经过上面的权限：

| 模块 | 有的 |
|---|---|
| `fs` | `readFileSync`、`writeFileSync`、`existsSync`、`statSync`、`readdirSync`、`mkdirSync`、`unlinkSync`、`renameSync`，以及对应的回调版和 `fs.promises` |
| `path` | `join`、`resolve`、`normalize`、`dirname`、`basename`、`extname`、`isAbsolute`、`sep`、`delimiter` |
| `os` | `platform()`、`type()`、`homedir()`、`tmpdir()`、`EOL` |
| `child_process` | `exec`、`execSync`、`spawn`（`stdout` / `stderr` 的 `data`，`exit` / `close`） |

其他模块（包括 npm 包）`require` 时报「Cannot find module」。不带编码读文件返回的是只支持 `toString("utf8" | "base64")` 的简化 Buffer。

## 和 AE 的差别（后续批次补上）

- Node 只有上面四个模块的替身，没有完整的 Node 运行时。
- `cep.process.waitfor` 还没有。
- 签名只看有没有 `META-INF/signatures.xml`，还没有校验签名本身。
- 面板菜单（`setPanelFlyoutMenu`）、右键菜单、按键事件、`ModalDialog` 和不可见扩展还没有。
