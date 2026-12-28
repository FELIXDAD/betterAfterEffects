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
- 扩展要签过名（有 `META-INF/signatures.xml`，Adobe 的 ZXPSignCmd 签的 XML 签名），而且签名对得上：
  - 签名是它带的证书做的：RSA-SHA1，按 XML 规范化 C14N 1.0 的内容核对；新版 ZXPSignCmd 签名后才缩进文件，元素之间的空白不算。和 AE 26.2 一样（实测），RSA-SHA256 的签名不认，证书由谁签发都行，ZXPSignCmd 生成的自签名证书也可以。
  - 证书在有效期内；过期了（或者还没到生效日期）的，签名要带时间戳（ZXPSignCmd 的 `-tsa`，XAdES 的 RFC 3161 时间戳），而且时间戳盖的是这份签名、时间在证书有效期内。AE 自带的扩展就是这样：证书 2025 年过期，靠签名时的时间戳照样加载。
  - 签名里的文件清单没被改过。
  - 清单里每个文件的摘要（SHA-256 或 SHA-1）都对得上，也没有多出没签名的文件。Finder 的 `.DS_Store`、资源管理器的 `Thumbs.db` 不算。

  对不上的扩展不加载，面板里写明原因，比如哪个文件改过。这一步要读扩展的全部文件，在后台做，不拖慢启动；做完之前面板显示「正在检查扩展的签名…」。
- 没签名或文件改过的扩展只在打开调试模式时加载：macOS 上 `defaults write com.adobe.CSXS.12 PlayerDebugMode 1`，Windows 上把注册表 `HKEY_CURRENT_USER\Software\Adobe\CSXS.12` 的字符串值 `PlayerDebugMode` 设成 `1`。这和 AE 是同一个开关；打开时不做上面的检查。
- 启动时日志写下扫描了哪些扩展文件夹、PlayerDebugMode 开没开、加载了哪些扩展；没加载的扩展会在日志里写明原因（不是 AE 扩展、版本不符、没签名且调试模式关闭、签名不符、manifest.xml 读不了）。

写了 `<Menu>` 的扩展出现在 **窗口 ▸ 扩展** 里，按名字排序。菜单名可以写成 `%KEY%`，从扩展的 `locale/<语言>/messages.properties` 取。`<UI><Type>` 是 `Panel` 或 `Modeless` 的扩展是面板；`ModalDialog` 的扩展打开成模态对话框（见下面）；没写 `<Menu>` 的只能由别的扩展用 `requestOpenExtension` 打开。`Custom` 和 `Invisible` 类型的扩展没有窗口，见下面的「后台扩展」。

## 面板

CEP 面板和 BAE 自己的面板一样：可以停靠、拖成标签页、浮动，布局随工作区保存，下次启动还在。manifest 写了 `<Size>` 的面板，第一次打开时和 AE 一样是这个大小的浮动面板（当前工作区放了它的除外）；`<MinSize>` 是面板的最小尺寸。页面和 CEP 一样是 `file:` 页面（`file:///…/扩展文件夹/index.html`）：很多扩展从 `location.href` 里截出自己的文件夹，也直接用 `file:` 地址的图片。相对路径的脚本（包括 `type="module"`）、样式、图片照常可用，页面读自己文件夹里的文件（XHR、`fetch`）不用另外声明。只有写了内容安全策略（`Content-Security-Policy`）的页面例外：它只许访问 `'self'`，从 `file:` 页面就找不到 BAE 了，所以由 BAE 从 `bae-cep://` 给它，`location.href` 不是文件路径。

面板菜单（☰）的最后是页面用 `setPanelFlyoutMenu` 设的项目（子菜单、分隔线、勾选都照 XML），点了发 `com.adobe.csxs.events.flyoutMenuClicked`（`data` 是 `{menuId, menuName}`），打开、关上发 `flyoutMenuOpened`、`flyoutMenuClosed`；`updatePanelMenuItem` 改启用和勾选。页面用 `setContextMenu` 或 `setContextMenuByJSON` 设了右键菜单时，右键弹出系统原生菜单，选中的项目的 id 交给回调；没设时只在文本框里有剪切、拷贝、粘贴这类菜单。`setWindowTitle` 改标签上的名字，`resizeContent` 改浮动面板的大小（停靠的面板大小不变，和 AE 一样）。

**按键**：和 CEP 一样，焦点不在文本框或下拉框时，在面板里按的键交给 BAE，BAE 的快捷键照常可用（比如空格预览、Cmd/Ctrl+Z 撤销）；页面用 `registerKeyEventsInterest` 登记过的键留给页面（`keyCode` 用平台的键码：macOS 的虚拟键码，Windows 的虚拟键码）。焦点在页面的文本框里时，编辑菜单的撤销、重做、剪切、拷贝、粘贴、全选作用于文本框。

BAE 画的菜单、对话框或浮动面板盖住 CEP 面板的一部分时，只有那一部分看不见、点不到，其余照常显示。系统的 WebView 总是在 BAE 自己画的界面上面，所以是把被盖住的地方从它上面剪掉（`shell/cep_cut.rs`：Windows 用窗口区域，Mac 用遮罩）。模态对话框开着时页面照常显示，但不收点击和按键。

## 模态对话框

`<UI><Type>` 是 `ModalDialog` 的扩展和 AE 一样打开成模态对话框：标题栏写菜单名（页面用 `setWindowTitle` 可以改），右上角有关闭按钮，下面是页面，大小取清单里的 `<Size>`（没写时取 `<MinSize>`，都没写是 400×300），`resizeContent` 在 `<MinSize>`、`<MaxSize>` 之间改它。对话框开着时 BAE 的其他部分不能操作：快捷键不起作用，菜单栏变灰，其他 CEP 面板看得见、不收点击。页面调用 `closeExtension()` 或点关闭按钮时关上。同一时间只开一个。

## 已经可用的接口

面板里 `CSInterface.js` 用到的 `window.__adobe_cep__`：

| 接口 | 说明 |
|---|---|
| `getHostEnvironment()` | `appName` 为 `AEFT`，`appVersion` 为 `26.2.0`，语言跟 BAE 的界面语言；`appSkinInfo` 的面板颜色、高亮色来自 BAE 的界面主题 |
| `evalScript(script, callback)` | 在 BAE 的 ExtendScript 引擎里对当前工程执行，回调拿到结果的字符串；出错时是 `EvalScript error.`，和 AE 一样。扩展的主机脚本（manifest 的 `ScriptPath`）在第一次调用前执行一次，之后的调用共用同一个环境：主机脚本和之前的调用定义的函数、全局变量都还在。各扩展默认共用 AE 的 main 引擎；主机脚本写了 `#targetengine "名字"` 的进同名的独立引擎，最后一个用它的面板关掉时释放。每次调用是一个撤销步骤，`app.beginUndoGroup` 的名字照用。`alert()` 显示成 BAE 的提示框 |
| `addEventListener` / `removeEventListener` / `dispatchEvent` | CSXS 事件，在所有打开的 CEP 面板之间传递 |
| 主题变化事件 | `com.adobe.csxs.events.ThemeColorChanged`：BAE 的界面语言变化时，新的主机环境连同这个事件一起发给每个面板 |
| 面板显示、隐藏事件 | `com.adobe.csxs.events.WindowVisibilityChanged`：面板因为换了标签、折叠、所在的面板组关闭而看不见时发 `data` 为 `false`，重新显示时发 `true`（`appId` 是 `CSXS`，`data` 是布尔值，同 AE 26.2）。BAE 自己的菜单、弹出框临时盖住面板时不发。 |
| `requestOpenExtension(id)` / `closeExtension()` | 打开另一个扩展的面板（或启动后台扩展），关闭自己 |
| `getSystemPath(type)` | `userData`、`commonFiles`、`myDocuments`、`application`、`hostApplication`、`extension` |
| `getExtensions()`、`getExtensionId()`、`getCurrentApiVersion()`（12.0.0）、`initResourceBundle()`、`getScaleFactor()`、`getHostCapabilities()` | 和 AE 的格式相同 |
| `setPanelFlyoutMenu`、`updatePanelMenuItem`、`setContextMenu`、`setContextMenuByJSON`、`updateContextMenuItem`、`setWindowTitle`、`resizeContent`、`registerKeyEventsInterest` | 见上面「面板」 |

`window.cep`（所有扩展都有，和 CEP 一样）：

| 接口 | 说明 |
|---|---|
| `cep.fs` | `readFile`、`writeFile`（`cep.encoding.UTF8` / `Base64`）、`makedir`、`rename`、`readdir`、`stat`（`isFile()`、`isDirectory()`、`mtime`）、`deleteFile`、`chmod`，返回 `{err, data}`，错误码和 CEP 相同；`showOpenDialog`、`showOpenDialogEx`、`showSaveDialogEx` 打开系统的文件对话框 |
| `cep.process` | `createProcess`、`stdout`、`stderr`、`onquit`、`isRunning`、`terminate`、`stdin`、`waitfor`、`getWorkingDirectory`：启动程序，输出随时回调 |
| `cep.encoding` | `UTF8`、`Base64`，`convertion` 的 `utf8_to_b64`、`b64_to_utf8`、`binary_to_b64`、`b64_to_binary`、`ascii_to_b64`、`b64_to_ascii` |
| `cep.util` | `openURLInDefaultBrowser`（只接受 http、https、mailto；CEP 也接受 file:，BAE 不接受，因为系统的「打开」会直接运行程序包）、`registerExtensionUnloadCallback`、`storeProxyCredentials`（WebView 用系统的代理设置，不需要） |

和 AE 一样，页面读写文件、启动程序不受 **首选项 ▸ 脚本和表达式 ▸ 允许脚本写入文件和访问网络** 限制：这个开关只管 ExtendScript（包括 `evalScript` 里的 `File` 写入），不管 CEP 自己的 `cep.fs`、`cep.process` 和 Node。

manifest 里有 `--enable-nodejs` 的扩展和在 AE 26.2（CEP 12，Node 17.7.2）里一样，页面里有 `require`、`module`、`process`、`Buffer`、`global`（就是 `window`）、`cep_node`（`global`、`process`、`Buffer`、`require`）、`__dirname`、`__filename`，有没有 `--mixed-context` 都一样。BAE 不带 Node 运行时，这些是 BAE 自己做的：

- `require` 照 Node 的规则加载扩展自己的 CommonJS 文件（`.js`、`.json`）和 `node_modules` 里的 npm 包（纯 JavaScript，按 `package.json` 的 `exports` 或 `main`，没有时找 `index.js`）。模块只加载一次（`require.cache`），有 `require.resolve`；找不到时报 `Cannot find module '…'`，`code` 是 `MODULE_NOT_FOUND`。
- 和 AE 一样，`__dirname` 是扩展的文件夹（不是页面所在的文件夹），页面 `require` 包时从扩展文件夹的 `node_modules` 往上找（页面所在子文件夹里的 `node_modules` 不找）。页面里的相对路径（`require("./lib/a.js")`）从页面所在的文件夹算起。macOS 上的 AE 因为扩展路径里有空格（`Application Support`），相对路径 `require` 会失败；BAE 能用，Windows 上的 AE 也能用。
- `process`：`env` 是 BAE 的环境变量，`platform`、`arch`、`pid`、`execPath`、`argv`、`cwd()` 是 BAE 进程的，`versions` 是 `{node: "17.7.2", cep: "12.0.0"}`，另有 `nextTick`、`hrtime`、`uptime`，能 `on` 监听。

内置模块的替身：

| 模块 | 有的 |
|---|---|
| `fs` | 读写：`readFileSync`、`writeFileSync`、`appendFileSync`、`truncateSync`、`openSync` 这类按编号读写的、`createReadStream`、`createWriteStream`。整理：`copyFileSync`、`cpSync`、`renameSync`（目标有同名文件时盖掉）、`unlinkSync`、`rmSync`、`rmdirSync`、`mkdirSync`、`mkdtempSync`、`symlinkSync`、`linkSync`。查看：`existsSync`、`accessSync`、`statSync`、`lstatSync`、`readdirSync`（`withFileTypes`、`recursive`）、`opendirSync`、`realpathSync`、`readlinkSync`、`chmodSync`、`utimesSync`、`constants`。以上都有回调版和 `fs.promises`；读到的是 `Buffer`。`watch`、`watchFile` 靠隔一会儿看一次，`watch` 每秒一次；`chown`、`fchown`、`lchown`（Windows 上和 Node 一样什么都不做）、`fchmodSync`、`futimesSync`、`lutimesSync`、`readv` / `writev`，`bigint: true` |
| `path` | `join`、`resolve`、`relative`、`normalize`、`dirname`、`basename`、`extname`、`parse`、`format`、`isAbsolute`、`sep`、`delimiter` |
| `os` | 全部，除了 `setPriority()`：`hostname()`、`release()`、`version()`、`totalmem()`、`freemem()`、`uptime()`、`loadavg()`、`networkInterfaces()`（带网卡地址）、`cpus()`（个数和型号，没有频率）、`userInfo()`、`constants` |
| `child_process` | `spawn`、`exec`、`execFile` 和它们的 `Sync`：`cwd`、`env`、`shell`、`stdio`、`input`、`timeout`、`encoding` 都算数；`stdin`、`stdout`、`stderr` 是流，`kill`、`unref`、`exitCode`，找不到程序时的 `ENOENT` 和 Node 一样。没有 `fork`（要另一个 Node） |
| `buffer` | `Buffer`：`from`、`alloc`、`concat`、`byteLength`、`isBuffer`、`compare`，`toString` / `write` / `fill` / `indexOf` 支持 utf8、hex、base64、base64url、latin1、ascii、utf16le，`readUInt32LE` 这类读写，`slice` 和 Node 一样共享内存 |
| `events` | `EventEmitter`：`on`、`once`、`off`、`emit`、`prependListener`、`listeners`、`listenerCount`、`removeAllListeners`、`EventEmitter.once` |
| `util` | `format`、`inspect`、`promisify`、`callbackify`、`inherits`、`deprecate`、`isDeepStrictEqual`、`types`、`TextEncoder` / `TextDecoder` 和旧的 `isXxx` |
| `crypto` | `createHash`、`createHmac`（md5、sha1、sha224、sha256、sha384、sha512，结果和 Node 一致）、`randomBytes`、`randomUUID`、`randomInt`、`timingSafeEqual`、`webcrypto`；AES 的加解密（`createCipheriv`，128、192、256 位，cbc、ecb、ctr、gcm）、`pbkdf2`、`scrypt`、`hkdf`；RSA 的签名、核对、加解密（PEM、DER、证书里的公钥）。没有椭圆曲线、DH 和生成密钥 |
| `url` | `URL`、`URLSearchParams`、`parse`、`format`、`resolve`、`fileURLToPath`、`pathToFileURL` |
| `querystring`、`assert`、`string_decoder`、`timers`、`module` | 常用的函数（`module.createRequire`、`builtinModules`） |

`stream`、`zlib`、`readline`、`dns`、`vm`、`punycode`、`async_hooks` 有常用的函数。`http`、`https` 的 `request`、`get` 由系统自带的 `curl` 收发，和 Node 一样不管网页的跨域限制，走系统的证书；`http.createServer` 能在本机开服务，`https.createServer` 没有。`net` 只能连本机的端口、开本机的服务。`tls`、`cluster`、`worker_threads` 能 `require`，开线程、开进程这些一调用就报 `ERR_METHOD_NOT_IMPLEMENTED`。原生插件（`.node`）没有。

页面调用了 BAE 没有的函数时，日志里写出它的名字（`BAE has no tls.connect, which the page called`），每个名字只写一次；页面自己把错误吞掉时也写。AE 26.2 里有哪些名字，列在 `crates/bae-cep/tests/names.txt`；做出来的结果和 AE 逐项比，见 `crates/bae-cep/tests/panel`。

manifest 的 `<CEFCommandLine>` 写了 `--allow-file-access-from-files`（或 `--allow-file-access`）的扩展，页面可以用 `file:` 地址经 XHR 和 `fetch` 读本机文件，和 CEP 一样，这类地址由 BAE 代读。没写这个参数的扩展只读得到自己文件夹里的。

BAE 0.2.4 和以前，页面都在 `bae-cep://` 下。换成 `file:` 以后，页面存在 `localStorage` 里的东西（登录、偏好）换了地方，BAE 在第一次打开面板时搬过来一次（记在 `state/cep-stored.json`）；`IndexedDB` 里的不搬。

页面里没有被捕获的错误和没有处理的 Promise 拒绝会写进 BAE 的日志（带扩展 id），方便查面板为什么没反应；BAE 不带 CEP 的远程调试控制台。

## 后台扩展

`<UI><Type>` 是 `Custom` 或 `Invisible` 的扩展没有窗口，页面在后台运行：`<Lifecycle><StartOn>` 写了 `com.adobe.csxs.events.ApplicationActivate`（或 `applicationActivate`）的随 BAE 启动；写了别的事件的，在有面板发出这个事件时启动；别的扩展也可以用 `requestOpenExtension` 启动它。它和面板一样能用上面的全部接口，调用 `closeExtension()` 结束。

## 和 AE 的差别

- 没有登录 Adobe：`__adobe_cep__` 里问账号的（`imsFetchAccessToken` 等）能调用，没有回答，日志里有名字。
- 没有完整的 Node 运行时：内置模块只有上面这些替身，原生插件不能用。
- 时间戳只核对它盖的是这份签名、时间在证书有效期内，不验证签发时间戳的机构；签名证书也不核对吊销状态。
- AE 26.2 实测不给 CEP 扩展发 `documentAfterActivate`、`documentAfterSave`、`applicationBeforeQuit` 这类工程和退出事件（新建、打开、保存、关闭工程和脚本退出 AE 时都没有），BAE 也不发；所以后台扩展只能随启动、由面板的事件或 `requestOpenExtension` 启动。AE 在打开、保存工程和退出时会给浮动面板多发一次 `WindowVisibilityChanged`（`false`），之后不再补发 `true`，BAE 不照做。
