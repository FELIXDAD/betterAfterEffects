# 原生 ExtendScript 引擎（bae-extendscript）设计

状态：已批准（2026-12-02），分批实现中。第 1 批（crate、语法树、`.jsx` 解析器、JSXBIN 读取器产出同一棵语法树）已完成；第 2 批（编译器、寄存器 VM、ES3 内置库、GC）已完成；第 3 批（RegExp、Date、全局函数、运算符重载、`$`、预处理指令、`toSource`、反射、UnitValue）已完成，其中没在 AE 里测过的写法列在 2.4，等 AE 自动化恢复后补测。第 4 批（宿主模式、`BAE_SCRIPT_ENGINE=extendscript` 开关，bae-script 全部测试在新引擎上通过）已完成；ScriptUI 的 graphics、图标按钮、图片和悬停已完成。2026-12-09 默认切到新引擎（启动 705 µs → 24 µs），`BAE_SCRIPT_ENGINE=quickjs` 仍可切回 QuickJS 路径，QuickJS 路径暂不删除。

## 1. 目标

- AE 脚本（`.jsx`、`.jsxbin`、ScriptUI 面板、`File > Scripts`、MCP、命令行 `--script`）由 BAE 自己的 ExtendScript 引擎执行，语义按 AE 26.2 的 ExtendScript，不再借 QuickJS 的现代 JavaScript 语义去“近似”。
- JSXBIN 直接读成语法树执行，**任何时候都不生成 JavaScript 源码文本**。现在的 JSXBIN→JS 转换器在迁移完成后删除。
- 表达式（图层属性上的 expression）继续用 QuickJS（`bae-anim`），不动。
- 新 crate 不依赖 GPU、窗口和平台界面 API，可以在 `bae-script` 里、headless 和测试里使用。

不做：面向用户的“反编译/导出源码”。解析出的语法树和编译结果只在内存里，不写盘，不进日志。错误提示框里的文字和 AE 一致（AE 对 JSXBIN 也写被调用的表达式，例如 `Function o.f is undefined`，所以显示的不比 AE 多）；写进日志文件、崩溃报告和 MCP 返回的错误，对 JSXBIN 只带文件名、行号和错误号，不带表达式（`ScriptError::log_text`）。

## 2. AE 26.2 的 ExtendScript：要对齐的行为

依据：Adobe 公开的 JavaScript Tools Guide（ExtendScript 部分）和 AE Scripting Guide，加上在本机 AE 26.2.1 上用 `tools/ae/aectl run` 跑探测脚本的实测（第 2.3 节）。

### 2.1 语言基线

ExtendScript 是 ECMAScript 3（ECMA-262 第 3 版）加 Adobe 的扩展。和今天浏览器里的 JavaScript 的主要差别：

- 没有 ES5 的库函数：`Array.prototype.indexOf/forEach/map/filter/reduce`、`Object.keys/create/defineProperty`、`Function.prototype.bind`、`String.prototype.trim`、`JSON` 都不存在（`Date.now` 例外，实测见 2.3）。很多脚本自己带 polyfill（`json2.js`、`Array.prototype.indexOf = …`），所以“不存在”也要对齐：polyfill 依赖 `typeof X === "undefined"` 判断。
- 没有 ES5 strict mode 语义，`"use strict"` 只是一个字符串表达式。
- 没有 `let`、箭头函数、模板字符串、class、解构、`for…of`、生成器、Promise、Map/Set、Proxy、Symbol。
- 函数声明可以出现在块里（按函数提升处理）。
- `arguments` 和形参别名联动；`arguments.callee` 可用。

### 2.2 Adobe 扩展（需要实现的）

| 扩展 | 说明 |
|---|---|
| 预处理指令 | `#include`、`#includepath`、`#target`、`#targetengine`、`#script`、`#strict`、`#engine`，以及 `//@include` 写法。`#targetengine "name"` 让同名会话共享全局对象（面板常用）。 |
| `$` 对象 | `$.writeln/write`、`$.fileName`、`$.line`、`$.global`、`$.evalFile`、`$.sleep`、`$.hiresTimer`、`$.getenv/setenv`、`$.os`、`$.locale`、`$.version`、`$.build`、`$.engineName`、`$.level`、`$.flags`、`$.includePath`、`$.error`、`$.stack`、`$.gc`、`$.screens`、`$.decimalPoint` 等。 |
| `for each (x in o)` | JavaScript 1.6 扩展；JSXBIN 2.0 的 for-in 节点带这个标志。 |
| 条件 catch | `catch (e if cond)`；JSXBIN 的 catch 子句带过滤表达式。 |
| `const` | Mozilla 式 `const`。 |
| 运算符重载 | 对象上定义 `"+"`、`"-"`、`"*"`、`"/"`、`"=="`、`"<"` 等方法后，二元运算调用它（`UnitValue` 就靠它）。 |
| 反射 | `obj.reflect.properties/methods/name/help`，`ReflectionInfo`。 |
| `toSource()`、`uneval()` | 对象和函数的源码表示。AE 的函数 `toSource` 是从语法树重新生成的。BAE 对 `.jsx` 里的函数照 AE 生成；对 JSXBIN 里的函数只返回 `function name() { [native code] }` 这类不含函数体的形式，不从语法树生成源码。 |
| `__proto__`、`watch/unwatch`、`__class__`、`__count__`、函数的 `arity` | 老式 Mozilla 扩展（AE 没有 `__defineGetter__`）。 |
| `Error` 扩展 | `e.line`、`e.fileName`、`e.number`、`e.source`；AE 的错误号（如 `Error number 53`）。 |
| `UnitValue` | 单位值和单位换算。 |
| `File`/`Folder`/`Socket` | 已在 BAE 宿主侧实现（`bae-ui-motion::script_services`），迁移时换成新引擎的宿主对象。 |
| `XML`/`XMLList`/`Namespace`/`QName`（E4X） | 包括 XML 字面量和 `.@attr`、`..`、过滤谓词。第一阶段只实现 `new XML(string)` 的对象 API；XML 字面量和 E4X 运算符放到后面（JSXBIN 里对应节点 `k o p q r s`）。 |
| `localize()`、`isXMLName()` | 全局函数。 |
| ScriptUI | `Window`、控件、`ScriptUI.newImage`、`ScriptUI.environment`、布局管理器、事件。已经在 BAE 里实现了一部分，迁移到宿主对象。 |

### 2.3 实测结果（AE 26.2.1，macOS）

2026-12-02 在 AE 26.2.1（macOS）里用 `aectl run` 跑探测脚本得到。`$.version` 4.5.6，`$.build` 80.1060872，`$.buildDate` 2016-01-26，`$.engineName` "main"。

**全局对象**（`$.global.reflect`）：`$`、`Array`、`Boolean`、`Date`、`Error`、`File`、`Folder`、`Function`、`Infinity`、`Math`、`NaN`、`Number`、`Object`、`RegExp`、`Socket`、`String`、`undefined`、`alert/confirm/prompt`、`decodeURI(Component)`、`encodeURI(Component)`、`escape/unescape`、`eval`、`isFinite/isNaN`、`isXMLName`、`localize`、`parseFloat/parseInt`、`setDefaultXMLNamespace`、`uneval`，以及 AE 的 `app`、`system`、`aftereffects`、`aftereffects26`、`clearOutput`、`write/writeLn`、`isValid`、`timeToCurrentFormat/currentFormatToTime`、`generateRandomNumber`、`getEnumAsString`、`scriptingEngineName` 和全部枚举（`AlphaMode`、`BlendingMode`、`MaskMode`、`PropertyValueType`、`KeyframeInterpolationType`、`TrackMatteType` 等 60 多个，for-in 能枚举到）。其他存在的构造函数：`EvalError`、`RangeError`、`ReferenceError`、`SyntaxError`、`TypeError`、`URIError`、`IOError`、`InternalError`、`XML`、`XMLList`、`Namespace`、`QName`、`UnitValue`、`Reflection`、`ReflectionInfo`、`ScriptUI`、`Window`、`ExternalObject`、`Dictionary`、`BridgeTalk`。

**不存在**：`JSON`、`Map`、`Set`、`Symbol`、`Promise`、`Proxy`、`Reflect`、`ArrayBuffer`/类型数组、`Array.isArray`、`Array.prototype.indexOf/lastIndexOf/forEach/map/filter/reduce/some/every`、`Object.keys/create/defineProperty/getPrototypeOf/getOwnPropertyNames/freeze`、`Function.prototype.bind`、`String.prototype.trim`、`Date.prototype.toISOString/toJSON`、`__defineGetter__`。**存在**：`Date.now`、`toSource`、`uneval`、`watch/unwatch`、`__proto__`、`String.prototype.substr` 和 HTML 方法（`anchor`、`bold`…）、`RegExp.$1…$9/lastMatch/leftContext/rightContext/input`。

**原型上的方法**和 ES3 一致，另外每个函数有 `arity`，每个对象有 `reflect`、`__class__`、`__count__`、`toSource`、`watch/unwatch`，以及运算符方法 `+ - * /` 的槽位；`Error.prototype` 有 `line`、`fileName`、`number`、`source`、`start`、`end`、`description`。

**语法和语义**：

| 项目 | AE 26.2 的结果 |
|---|---|
| `for each`、`catch (e if …)`、`const` | 支持 |
| `let`、箭头函数、模板字符串、对象字面量里的 getter | 语法错误（`Expected: ;`、`Expected: :`） |
| 数组/对象末尾逗号 | 允许，`[1,2,].length` 是 2 |
| `o.class`（保留字作属性名） | 允许；`{class: 1}` 语法错误 `Illegal use of reserved word` |
| `010`、`parseInt("08")` | 8、8 |
| `typeof /x/` | `"function"`，正则可以直接调用：`/b/("abc")` 等于 `exec` |
| 正则 `(?<=…)`、`(?<n>…)`、`y`、`u` 标志 | 不支持（前两个不报错但不匹配，后两个语法错误）；前瞻、反向引用、惰性量词、`[^]` 支持 |
| 数字转字符串 | **按 15 位数字取整**（小数点前的 0 也算一位）：`0.1+0.2` → `0.3`，`1/3` → `0.33333333333333`，`100/3` → `33.3333333333333`，`Math.PI` → `3.14159265358979`；大整数另有规则：`1234567890123456789` → `1234567890123456700`；`1e21` → `1e+21`；`(1.005).toFixed(2)` → `1.00` |
| 数字的边界（2026-12-08 补测） | 1e15 以下：小数位数 = 15 − 整数部分位数（`0.x` 算 1 位），按二进制精确值四舍六入、恰好一半取偶，再去掉末尾的 0：`0.1/3` → `0.03333333333333`，`1e-5/3` → `0.00000333333333`，`99999999999999.99` → `100000000000000`。1e15 到 1e21：整数部分截断，保留前 17 位、后面补 0：`1234567890123456.7` → `1234567890123456`，`2^60` → `1152921504606846900`，`1e17+1e3` → `100000000000000990`。小于 1e-6 或不小于 1e21：15 位有效数字的指数形式（`1e-7`、`3.33333333333333e-8`、`3.33333333333333e+21`），只有取 15 位会超过最大数时用 17 位（`Number.MAX_VALUE` → `1.7976931348623157e+308`）。非规格化数打印成 `0`（`5e-324` → `0`）。`toFixed`：恰好一半取偶（`(0.5).toFixed(0)` → `0`，`(2.5).toFixed(0)` → `2`），超过 15 位有效数字的部分补 0（`(1/3).toFixed(20)` → `0.33333333333333000000`）；1e20 以上的结果是错的（`(1e20).toFixed(2)` 多出 7 个 0），不照做。`toPrecision()` 不带参数报 `undefined is out of range`；小数不转指数形式，小于 1 的 10 的整数次幂多一位（`(0.000001).toPrecision(2)` → `0.00000100`）；整数部分位数超过精度时用指数形式（`(123456).toPrecision(2)` → `1.2e+5`）。`toExponential()` 不带参数等于 0 位小数（`(1/3).toExponential()` → `3e-1`），`(0).toExponential()` → `0e+00`。`toString(进制)` 只转整数部分（`(255.5).toString(16)` → `ff`）。 |
| `new Date(2020,0,2,3,4,5).toString()` | `Thu Jan 02 2020 03:04:05 GMT-0800` |
| `toUTCString()` | `Thursday, 02 Jan 2020 00:00:00 GMT`（星期是全称） |
| `Date.parse("2020-01-02T03:04:05Z")` | 不支持 ISO 格式（结果是错的数）；`"Jan 2, 2020"` 按本地时间解析 |
| for-in 顺序 | 插入顺序，数字键不提前：`{b,a,1,0}` → `b,a,1,0` |
| `Array.prototype.sort` | 不稳定 |
| 错误 | `null.x` → `TypeError`，message `null is not an object`，`number` 21；未声明变量 → `ReferenceError`，`nope is undefined`，`number` 2；`String(new Error("m"))` → `Error: m` |
| 调用不是函数的值（2026-12-08 补测） | `ReferenceError`，`number` 24，message 是 `Function <被调用的表达式> is undefined`：`o.foo()` → `Function o.foo is undefined`（值是数字、字符串、null 时也一样），`nope()`（未声明）→ `Function nope is undefined`，`o.a.f().g()` → `Function o.a.f().g is undefined`，`o["k"]()` → `Function o.k is undefined`，`o[i]()` → `Function o[i] is undefined`，参数不写出来；值是对象时写类名：`Function Object is undefined`。`new` 不是构造函数的值：`ReferenceError`，`number` 22，`o.foo does not have a constructor`。`Function.prototype.call.call(5)` → `Error`，`number` 26，`Function Function.call() cannot work with this class`。JSXBIN 里的代码在错误提示框里也这样写；日志、崩溃报告和 MCP 只带文件名、行号和错误号（见第 1 节）。 |
| `toSource()` | `({a:1, b:"x", c:[1, 2]})`；函数的 `toSource` 是从语法树重新生成的（空白被规整），`toString` 是原文前后加换行 |
| 运算符重载 | `V.prototype["+"]` 生效 |
| `watch` | 生效（回调返回值作为新值） |
| `'length' in 'abc'` | 抛错 `abc is not an object` |
| `Math.max()` | `-Infinity` |
| 递归 | 1 万层就报 `Stack overrun` |
| 函数里的 `this === $.global` | `false`（要再查 `this` 是哪个对象） |

**速度**（`$.hiresTimer`，微秒）：

| 测试 | AE 26.2 |
|---|---|
| 空循环 100 万次累加 | 31 157 |
| `fib(24)` | 50 703 |
| 正则 `exec` 10 万次 | 282 276 |
| 字符串 `+=` 10 万次 | 1 392 656 |
| 给对象加 10 万个属性 | 8 656 866 |
| 数组 `push` 10 万次 | 21 220 346 |

后三项在 AE 里是平方级的慢。新引擎的目标是每一项都不慢于 AE；属性和 `push` 是线性的，会快几个数量级。

探测脚本在 scratch 里，实现第 3 批时整理进 `crates/bae-script/tests/compat`，在 BAE 里跑出同样的结果（时间除外）。

### 2.4 待在 AE 里核对（第 3 批按 ES3/Mozilla 或 Adobe 文档实现的部分）

2026-12-08 本机 AE 自动化不可用（`sample`/spindump 卡住，AE 不处理 AppleEvent），下面这些先按 ES3、Mozilla 或 Adobe 的 JavaScript Tools Guide 写，恢复后用探测脚本核对（脚本在 `/private/tmp/bae-es-probe/batch3.jsx` 的写法）：

- Date：`toDateString`、`toTimeString`、`toLocaleString/DateString/TimeString` 的格式（现在同 `toString` 的各部分）；`Date.parse` 还能读哪些格式；年份 0–99、负年份的打印。
- 正则：同一个字面量每次求值是不是同一个对象（ES3 是同一个，现在每次新建）；`RegExp.multiline`、`$*`；`exec()` 不带参数。
- `toSource/uneval`：属性名的引号（现在不是标识符的用双引号）、字符串里非 ASCII 和控制字符的转义（现在是 `\xHH`、`\uHHHH`）、`undefined` 写成 `(void 0)`、Error 的写法、循环引用写成 `{}`；函数的 `toSource` AE 是从语法树重新生成（空白被规整），现在给原文。
- 反射：`ReflectionInfo` 有哪些字段、`reflect.properties/methods` 列哪些成员（现在列对象和原型链上 `Object.prototype` 以前的全部成员）。
- `__class__` 的取值、`__count__` 是否只数可枚举的自有属性。
- `$`：`os`、`locale` 的具体字符串，`stack` 的格式，`error`、`screens`、`appEncoding`、`memCache`、`dictionary` 等还没做的成员。
- `#include`：现在在主脚本之前按顺序执行被包含的文件；AE 是在指令的位置插入原文（只有指令不在文件开头时才有差别）。
- UnitValue：未知单位、两个 UnitValue 相乘、`==` 是否精确比较、`toSource` 的写法、`px`/`%` 和 `baseUnit` 的换算。
- 运算符重载：左边是字符串等原始值时是否调用右边对象的方法（`'s' + v`），一元 `-` 调用时有没有参数。
- `Error.prototype` 的 `source`、`start`、`end`、`description` 还没做。
- AE 枚举的值取自社区的 Types-for-Adobe（AfterEffects/23.0）：要在 AE 里核对，尤其是 `PropertyType.NAMED_GROUP` 6213、`INDEXED_GROUP` 6214（原来宿主里写反了）。`BlendingMode` 现在仍是宿主的字符串值，AE 是数字（`NORMAL` 5212 …）。

## 3. JSXBIN 1.0/2.0 节点集与 AST 的对应

格式读取沿用现在 `bae-script/src/jsxbin.rs` 的 reader（MIT，jsxbin-to-jsx-converter 的读法，保留署名）。2.0 和 1.0 的差别只有两处：名字引用后多一个布尔标志，for-in 节点多一个 `each` 标志。

| 标记 | 节点 | AST |
|---|---|---|
| `n` | 空节点 | `None` |
| `F` | 字面量：undefined、null、布尔、数字（整数或 8 字节 double）、UTF-16 字符串 | `Expr::Lit` |
| `V` / `j` | 名字引用 | `Expr::Name` |
| `e` | `this` | `Expr::This` |
| `X` | 成员访问 `a.b` | `Expr::Member` |
| `Q` | 下标 `a[b]` | `Expr::Index` |
| `A` | 数组字面量（元素是 `R` 列表，可有空位） | `Expr::Array` |
| `W` | 对象字面量 | `Expr::Object` |
| `Y` | 正则字面量（模式按 UTF-16，带标志） | `Expr::RegExp` |
| `R` | 参数列表、数组元素、case 值、逗号表达式 | 各节点的子表 / `Expr::Seq` |
| `E` | 调用，带 `new` 标志 | `Expr::Call` / `Expr::New` |
| `C` / `U` | 二元运算（运算符名区分，含 `&&`、`||`；左右可以直接是字面量） | `Expr::Binary` / `Expr::Logical` |
| `h` / `i` | 一元运算（`!`、`-`、`typeof`、`delete`、`void`…） | `Expr::Unary` |
| `d` | 条件运算 `?:` | `Expr::Cond` |
| `S` | 给变量赋值（复合赋值标志、`var` 声明标志，右值可以直接是字面量） | `Expr::Assign` / `Stmt::Var` |
| `G` | `var` 声明（带初值） | `Stmt::Var` |
| `B` | 给成员或下标赋值 | `Expr::Assign` |
| `T` / `P` | 变量 / 成员的 `++`、`--`（前缀或后缀，步长） | `Expr::Update` |
| `M` | 函数（签名里的符号表区分形参和局部变量；脚本最外层包一层） | `Function` |
| `N` | 函数表达式 | `Expr::Function` |
| `J` | 表达式语句 | `Stmt::Expr` |
| `b` | 语句块 | `Stmt::Block` |
| `O` | `if` / `else` | `Stmt::If` |
| `K` | `for (;;)` | `Stmt::For` |
| `a` | 紧凑的 `for (i = a; i < b; i += c)` | 展开成 `Stmt::For` |
| `L` | `for…in`，2.0 带 `each`（`for each`） | `Stmt::ForIn { each }` |
| `l` | `while` | `Stmt::While` |
| `I` | `do…while` | `Stmt::DoWhile` |
| `c` | `switch` | `Stmt::Switch` |
| `D` | `break` / `continue`（带标签） | `Stmt::Break` / `Stmt::Continue` |
| `Z` | `return` | `Stmt::Return` |
| `f` | `throw` | `Stmt::Throw` |
| `g` | `try`：多个 catch（每个可带过滤表达式）和 finally | `Stmt::Try` |
| `m` | `with` | `Stmt::With` |
| `H` | `debugger` | `Stmt::Debugger` |
| `k` `o` `p` `q` `r` | E4X：XML 字面量、`.@`、`..`、过滤谓词 | `Expr::Xml*`；第一阶段执行到时抛错 |
| `s` | 还没认出的节点 | 执行到时抛错 |

每个语句节点带行号信息（行号、标签），所以错误行号能和 AE 一致。

（表按现在 `jsxbin.rs` 的 reader 整理；实现时把 reader 改为直接产出新 crate 的 AST。）

`.jsx` 解析器和 JSXBIN reader 产出同一套 AST，之后的作用域分析、编译、执行完全相同。

## 4. crate 结构

新 crate `crates/bae-extendscript`。依赖只有 `rquickjs-sys`（只为第 7 节的 libregexp，程序里已经有），不依赖 `bae-model` 和任何界面、GPU 代码；AE 对象模型等宿主对象由 `bae-script` 注册：

```
bae-extendscript/
  src/
    lib.rs          Engine、Realm、Value、宿主对象接口
    lexer.rs        ES3 + 扩展的词法（含 `#` 指令、XML 字面量留到后面）
    parser.rs       .jsx → AST
    jsxbin/         .jsxbin → AST（由现在的 reader 改来）
    ast.rs
    scope.rs        变量解析：局部槽位、闭包捕获、with/eval 退化
    compile.rs      AST → 字节码
    vm/             解释循环、调用栈、异常、中断
    heap/           对象、字符串、属性表、GC
    builtins/       Object Function Array String Number Boolean Date Math RegExp Error 全局函数
    extensions/     $、UnitValue、Reflection、toSource、运算符重载、watch、XML（后面）
    regexp.rs       正则（第 7 节）
    number.rs       数字和字符串互转（ES 规则）
```

`bae-script` 改为：宿主对象（`app`、`Project`、`Item`、`Layer`、`Property`…、`File`、`Folder`、ScriptUI）注册进新引擎；`run_in`/`run_entry`/面板/交互会话的对外接口不变，调用方不用改。

## 5. 执行方式：选紧凑字节码

两种都考虑过：

| | 树遍历（AST 直接解释） | 紧凑字节码 VM |
|---|---|---|
| GC | 中间值在 Rust 调用栈的局部变量里，GC 看不到，只能保守回收或只在语句之间回收 | 所有值都在 VM 的寄存器/栈数组里，精确标记，任何分配点都能回收 |
| 深递归 | 每层 JS 调用是多层 Rust 递归，需要专门的大栈线程，仍可能栈溢出 | JS 调用不占 Rust 栈，递归深度只受堆限制，能按 AE 的上限报同样的错误 |
| 中断、超时、ScriptUI 模态 `show()` | 要在很多地方插检查 | 在回跳和调用指令处统一检查 |
| 速度 | 慢 2–4 倍 | 快；循环、属性访问可加内联缓存 |
| 代码量 | 少 | 多一个编译器（约 3 千行） |

选**字节码**。主要理由是前两条：精确 GC 和不占 Rust 栈，这两点树遍历要用别的办法补，补完代码量就差不多了。字节码只存在内存里，不序列化、不写盘。`panel_program.rs` 现在在内存里缓存面板的 QuickJS 字节码（按文件时间戳失效），换成缓存新引擎的编译结果，规则不变（编译很快，见第 12 节）。

细节：
- 基于寄存器的指令（每个函数的局部变量是寄存器槽位），常量池放数字和字符串。
- 作用域分析阶段把能静态确定的变量变成槽位访问；遇到 `with` 或直接 `eval` 的函数退化为按名字查找。
- 闭包捕获的变量放在堆上的环境对象里，其余留在寄存器。
- 异常表按指令区间记录 try/catch/finally。
- 从 Rust 调回 JS（排序比较函数、ScriptUI 回调、`valueOf/toString`）重入解释循环，有重入深度上限。

## 6. 堆与 GC

- 对象、字符串、环境、函数都放在按索引寻址的堆里（`Vec` 槽位 + 空闲链表），`Value` 是一个 16 字节的枚举（数字、布尔、undefined、null、对象索引、字符串索引）。
- 标记-清除，不移动对象。根：全局对象、VM 栈、宿主持有的句柄（`Handle` 计数）。分配量超过阈值时在安全点回收。
- 字符串按 UTF-16 存（JSXBIN 和 ExtendScript 的字符串都可以有不成对代理项），短字符串驻留。
- 属性表：小对象用线性表，大了换哈希表；保留插入顺序，数字键也不提前（AE 实测）。数组用连续存储，稀疏时换成属性表。
- 内存上限沿用现在的设置（`MEMORY_LIMIT`），超过报 AE 同款的内存不足错误。

## 7. 正则

ExtendScript 的正则是 ES3 语法。候选：

| 方案 | 体积 | 说明 |
|---|---|---|
| QuickJS 自带的 libregexp（已链接进程序，表达式引擎在用） | **0** | `lre_compile`/`lre_exec` 在静态库里是导出符号。分配和栈检查回调要一个 QuickJS 上下文当 opaque，每个引擎实例开一个最小的 QuickJS 上下文只用于正则。语法是 ES2023 的超集，ES3 脚本都能跑。 |
| `regress` crate（纯 Rust，Boa 用的） | 约 0.2–0.3 MiB（含 Unicode 表） | 接口干净，但和 libregexp 功能重复。 |
| 自己写回溯引擎 | 约 0.05 MiB | ES3 正则不复杂，但大小写折叠、Unicode 类要自己做，风险最大。 |

选 **libregexp**：不增加体积，且就是 QuickJS 里经过 test262 的实现。只通过一个小模块 `regexp.rs` 调用，将来 QuickJS 升级改了签名，只改这一处。

## 8. 数字、日期和字符串

- 数字转字符串按 AE：按 15 位数字取整（不是 ES5 的最短往返，规则见 2.3，实现时用探测脚本把边界补全），再按 ES 的指数规则排版（`1e+21`）。用 Rust 的格式化取数字后排版，不需要新依赖。`toFixed/toPrecision/toExponential` 按 AE 的结果对齐（见 2.3）。
- 日期：本地时区偏移用系统接口（macOS/Unix `localtime_r`，Windows `GetTimeZoneInformation` 系列）。`toString`/`toUTCString` 的格式和 `Date.parse` 接受的格式按 2.3 的实测（不支持 ISO）。
- 字符串的大小写转换、空白判断用 Rust 标准库的 Unicode 数据（已在程序里）。

## 9. 宿主绑定的迁移

现在的结构：QuickJS 里跑 `prelude.js`（864 行，AE 对象模型）、`project_services.js`（237 行，File/Folder 等）、`scriptui.js`（140 行），它们通过 `__host(method, json)` 调 `host.rs`。这三个文件用了 ES6 的 `Map`、`Set`、`for…of`、`Proxy`（集合的 1 起下标）、getter 和模板字符串。

方案：
1. **语法**：编译 BAE 自带的宿主 JS 时打开几样 AE 没有的语法：getter/setter 字面量、`for…of`（只对数组和下面的 Map/Set）、模板字符串。只是编译选项，用户脚本编译时不打开，遇到同样报 AE 的语法错误。
2. **库**：宿主 JS 用到的 `Map`、`Set`、`Object.defineProperty/getOwnPropertyDescriptor`、`Array.prototype.map/forEach/filter` 由引擎放在一个内部对象上，宿主 JS 启动时取到闭包里，然后这个对象从全局删除。用户脚本里 `typeof Map`、`typeof [].map` 仍然是 `"undefined"`，和 AE 一样（很多脚本靠这个判断要不要装 polyfill）。宿主 JS 里的 `[].map(f)` 改成 `map([], f)` 这类闭包里的函数调用，改动是机械的。
3. **`Proxy`** 只用来做集合的 1 起下标，改成引擎原生的“索引宿主对象”（`get_index(i)` 回调），不实现通用 Proxy。
4. 这样 prelude.js、project_services.js、scriptui.js 基本原样复用，改动集中在 Proxy 那一处和 ES5 方法调用。
5. `__host` 的 JSON 通道先保留（不动 `host.rs` 的方法表）；之后热点方法（属性读写、图层列表）改成直接传 `Value`，省掉 JSON 序列化。
6. File/Folder、ScriptUI 的宿主（`bae-ui-motion::script_services`、`scriptui.rs`）只换调用接口，行为不变。
7. AE 的全局函数和枚举（2.3 列出的 `write/writeLn`、`clearOutput`、`isValid`、`timeToCurrentFormat`、`MaskMode`、`PropertyValueType` 等）补齐，值和 AE 一致（Motion Tools 2 就卡在 `MaskMode` 上）。

## 10. 表达式

图层表达式继续在 `bae-anim` 的 QuickJS 里跑（AE 的表达式引擎默认是 JavaScript 引擎，不是 ExtendScript），不受这次改动影响。QuickJS 留在程序里，所以第 7 节的 libregexp 是免费的。

## 11. 迁移

1. 新引擎和 QuickJS 脚本路径并存，开关 `BAE_SCRIPT_ENGINE=extendscript|quickjs`（开发用环境变量；不进首选项界面）。2026-12-09 起默认是新引擎，`quickjs` 切回旧路径。
2. 用这些脚本对比两条路径，直到新引擎全部通过：
   - `crates/bae-script/tests/compat/*.jsx`；
   - `bae-script`、`bae-ui-motion` 和验收测试里所有跑脚本的测试；
   - Motion Tools 2（JSXBIN 面板，本地用 zz 测试驱动，不进仓库）；
   - FMT（推迟的那一项，直接在新引擎上测）；
   - 第 2.3 节的探测脚本：在 BAE 里跑出和 AE 相同的结果（这份脚本可以进 `tests/compat`）。
3. 全部通过后默认切到新引擎，所有脚本都走它；删除 JSXBIN→JS 转换器（`jsxbin.rs` 的打印部分）和 QuickJS 脚本路径（`engine.rs` 的脚本部分）。

## 12. 体积和性能估计

- 代码量：词法/语法 3 千行，JSXBIN reader 1.2 千行（现有），作用域与编译 3 千行，VM 3 千行，堆与 GC 1.5 千行，内置库 6 千行，扩展 2 千行，合计约 2 万行 Rust。
- 体积：release 可执行文件增加约 **0.8–1.2 MiB**（正则 0、无新依赖）。删除 JSXBIN 打印器和 QuickJS 脚本路径能拿回一点（约 0.05 MiB）。超过单个 PR 0.3 MiB 的线，按分批的每批分别写体积，理由是用户要求的原生 ExtendScript 兼容。
- 速度目标：2.3 节的每一项都不慢于 AE。预计空循环和 `fib` 和 AE 同级或更快（比 QuickJS 慢 1.5–3 倍），属性、`push`、字符串拼接快几个数量级（AE 是平方级）。AE 脚本的耗时主要在宿主调用上；第 9 节第 5 步去掉 JSON 通道后，宿主调用会比现在快。
- 启动：编译 MT2（290 KB 的 JSXBIN）预计 10–30 ms，在后台线程预编译（预热规则），界面线程不等。

## 13. 分批

每批直接推 dev，回报提交号：

1. crate 骨架、AST、`.jsx` 解析器、JSXBIN reader 改为产出 AST；解析测试（compat 脚本、MT2 能完整解析）。
2. 编译器和 VM：语句、表达式、函数、闭包、异常；Object/Function/Array/String/Number/Boolean/Math/Error 内置库；GC。
3. Date、RegExp（libregexp）、全局函数、`$`、预处理指令、`for each`、条件 catch、运算符重载、`toSource`、反射、UnitValue。
4. 宿主模式和 `bae-script` 宿主绑定；开关；compat 和现有测试在新引擎上通过。
5. ScriptUI、File/Folder 宿主迁移；MT2 和 FMT 通过；探测脚本结果和 AE 一致。
6. 默认切到新引擎，删除转换器和 QuickJS 脚本路径。
7. 之后：E4X（XML 字面量和运算符）、属性访问内联缓存。
