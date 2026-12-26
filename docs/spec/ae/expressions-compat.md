# 表达式兼容性（AE 26 对照）

BAE 的表达式和 After Effects 26.2.1（macOS）逐项对照：方法是否存在、参数和返回值、边界情况、报错文字。表格由测试生成，每一行都是 AE 实测结果和 BAE 结果的比较。

## 怎么测

- 用例：`crates/bae-anim/tests/expr_compat/cases.tsv`，每行一个表达式和求值时间。
- 场景：AE 和 BAE 搭同一个合成（`ae_scene.jsx` 和 `tests/expr_compat.rs` 各搭一份，改一边要同步改另一边）。
  - “Main”：1920×1080，30 fps，10 秒，背景色 [0.1, 0.2, 0.3]，1 秒处有合成标记“c1”。
  - 另有合成“Other”：640×360，24 fps，5 秒。
  - 图层从上到下：
    1. Probe（文字，用例写在它的源文本上）
    2. Txt（文字“Hello World”，ArialMT 50，红色填充）
    3. Child（纯色 100×100，父级是 Parent，位置 [100, 0]）
    4. Parent（空对象，锚点 [0, 0]，位置 [960, 540]，旋转 30°，缩放 50%）
    5. Anim（纯色 200×100）
       - 位置和旋转各三个线性关键帧，不透明度 80
       - 滑块、点、颜色、复选框、角度五个表达式控件，一个高斯模糊（模糊度 5）
       - 一个矩形蒙版“Mask 1”，两个图层标记
    6. Late（入点 2 秒、出点 8 秒、开始时间 1 秒）
    7. Cam（摄像机，缩放 800）
    8. Light 1（聚光灯）
- AE 一侧：先用 `tools/ae/aectl lock -- crates/bae-anim/tests/expr_compat/run_ae.sh javascript`，再跑一次 `extendscript`。结果存进 `ae-javascript.tsv` 和 `ae-extendscript.tsv`。
  - 结果用 `wrapper.js` 转成文字，数字保留 6 位小数。
  - 读法是 `sourceText.valueAtTime(t)`；`!` 开头的用例不加包装，记录源文本显示的文字和 AE 的表达式错误。
  - 让 AE 崩溃的用例记在 `ae_crash.txt`，以后不再求值。
- BAE 一侧：`cargo test -p bae-anim --test expr_compat` 逐项比较。加 `BAE_UPDATE_DOCS=1` 会重写本文的表格。
- 编译路径：常见写法在 Rust 里编译执行，其余交给 QuickJS。
  - 编译的写法包括：`var`/`let`/`const`、函数（`function` 声明和函数表达式、箭头函数、闭包、递归、`arguments`、参数的默认值、解构和 `...rest`）、数组解构（空位、默认值、`...rest`、交换 `[a, b] = [b, a]`）、展开（调用参数和数组字面量里的 `...`）、`for…of`（遍历数组）、数组方法（`map`、`forEach`、`filter`、`reduce`、`reduceRight`、`some`、`every`、`find`、`findIndex`、`findLast`、`findLastIndex`、`indexOf`、`lastIndexOf`、`includes`、`slice`、`concat`、`join`）、`null`、`undefined`、`NaN`、`Infinity`、对象字面量（`{a: 1}`、简写、计算属性名、方法、`...` 展开；读写成员 `o.a`、`o[k]`，复合赋值和 `++`；对象按引用共享，可以传给函数修改）、`switch` 里的 `let`/`const`、原地修改数组（`push`、`pop`、`shift`、`unshift`、`splice`、`sort`、`reverse`、`fill`、`a[i] = …`、`a.length = n` 截短；被修改的数组按引用共享，`for…of` 能看到循环中加入的元素）、`if`/`switch`、`for`/`while`/`do…while`（含 `break`/`continue`）、`++`/`--`、`try`/`catch`、图层和效果引用、`marker`（图层和合成的标记：`numKeys`、`key`、`nearestKey` 和各字段）、属性自己的 `nearestKey`、`posterizeTime`、`framesToTime`、`timeToFrames`、`sourceRectAtTime`、`wiggle`、`linear`、`random`、`toFixed`、常用字符串方法（`split`、`join`、`replace`、`trim`、`includes`、`padStart`、`repeat` 等）、`text.sourceText`、表达式选择器的 `textIndex` 等。
  - 交给 QuickJS 的有：正则表达式、带 `$` 的替换文本、会抛出错误的语句（`catch` 也由 QuickJS 执行）、`for…in`、带标签的语句、`this`、块里的函数声明、同时用 `arguments` 又给参数赋值的函数、超过约 80 层的递归（编译路径的栈预算是 256 KiB，超出就交给 QuickJS，由它报栈溢出）、对象解构、不能迭代的值（属性、数字等，由 QuickJS 按 AE 的措辞报错）、修改一个可能另有名字指着的数组（例如修改传进函数的参数、函数返回的数组：编译路径保证不了别名同步）、超出长度的下标赋值（会留空位）、对象字面量里的取值器和设值器、`delete`、读 `Object.prototype` 上的成员（`toString` 等）。
  - 函数的写法：
    - 闭包捕获外层变量（按引用）。循环头里的 `let` 每一轮是新的绑定，块里的 `let` 每次进入块是新的绑定，和 JavaScript 一样。
    - 箭头函数没有自己的 `arguments`，读外层函数的。
    - 函数体里的表达式语句不影响整条表达式的结果值。
    - 函数里给未声明的名字赋值，就成为整条表达式的变量（QuickJS 路径把它们声明在最外层）。
  - `compiled_expressions_match_javascript`、`try_source_rect_and_string_methods_match_javascript`、`loops_markers_and_time_functions_match_javascript`、`functions_and_closures_match_javascript`、`destructuring_and_spread_match_javascript`、`array_callbacks_and_null_match_javascript`、`objects_and_switch_lets_match_javascript` 和 `arrays_changed_in_place_match_javascript` 用编译路径和 QuickJS 把每个能编译的用例各算一次，结果和报错必须完全一样；前者把每个用例分别放到数值、向量和源文本属性上。
  - 旧版 ExtendScript 工程先过 ES3 语法检查（见下），之后两条路径的结果相同。
  - 覆盖率有两个数：能静态编译的，和实际求值时每次都走编译路径、没有交给 QuickJS 的。后者用 `BAE_FFX_DIR=<AE 的 Presets 文件夹> cargo test -p bae-shell --lib -- acceptance::expression_coverage --nocapture` 量：每个预设像 AE 那样放到新合成的新图层上，求几个时间点，只输出计数和最常见的报错（不含名字）。AE 26.2.1 的 621 个预设，2026-12-19 在协调用的 Mac 上量：实际求值的 504 条里 476 条能静态编译，461 条每次都走编译路径，在 QuickJS 里报错的只剩 1 条（文字预设放到非文字图层上读 `text`）。全部预设的 1341 条表达式里 1274 条能静态编译：这条命令不输出这个数，它是同一天在换机前的旧机器上量的。
  - AE 预设依赖、BAE 已按 AE 实现的：`Intl.NumberFormat`（en、de、fr 的分组、小数点、货币符号和 `-0`，按 AE 26.2.1 的输出；`preset_idioms_run_as_in_ae` 的 14 个字符串 2026-12-19 在 AE 26.2.1 里逐个放到源文本上实测，全部相同；其他语言和选项见“已知差异”）和按语言格式化的 `toLocaleString`、`instanceof Group`、文字动画器属性的 `propertyGroup(n)`（Properties、动画器、Animators、Text）、`effect(…)(n)` 按 AE 的位置数参数（组的结尾也算一个，`effect("Fractal Noise")(24)` 是 Evolution；见“效果参数的位置”）、数组里的属性在 `createPath`、`sampleImage` 和表达式结果里按值读。

## 比较规则

- 数字差 0.01 以内算相同。AE 按弧长表读取带关键帧的位置，200 会读成 200.001555。
- AE 的 `e.message` 前面有时带内部标记 `#SpecialExpressionErrorGroupingTag#`，错误横幅里不显示，比较时去掉。
- AE 的图层、属性组和属性都是函数（`typeof` 为 `"function"`），BAE 的是对象。成员和 `layer("Effects")("Slider")` 这种调用写法两边一样，按“可接受的差异”记。
- 对象只比较类型和名字：`<object Position>` 是 `typeof` 加上 `.name`。
- AE 有时在报错后面附上自己的调用栈（`Curate_internal_AE_line_number…`），比较时去掉。
- 状态列：✓ 一致；≈ 可接受的差异（写明原因）；✗ 待修（写明差在哪）。

## 旧版 ExtendScript 引擎

BAE 只实现 JavaScript 引擎（AE 16.0 起的默认引擎），工程设置里选了旧版 ExtendScript 也按 JavaScript 求值。表中“AE（旧版 ExtendScript）”一列只是记录，主要差别有：

- 不支持 ES5 以后的语法：箭头函数、`let`/`const`、模板字符串、解构、展开、`class`、`?.`、`??`、`**` 都是语法错误。
- 没有 `Array.prototype.map/includes`、`Object.keys`、`Array.from`、`JSON`、`Number.isInteger`、`String.prototype.padStart/repeat`。
- 没有文字样式接口：`sourceText.style`、`getStyleAt`、`createStyle` 都不存在。
- 不少报错前面多一层“Bad argument: ”或“Bad method arguments: ”。
- `"a" + [1,2]` 这类字符串和数组相加报“invalid numeric result (divide by zero?)”。
- `thisComp.layer(1.5)` 报参数类型错误，JavaScript 引擎则取第 1 层。
- 摄像机的 `width` 报“不存在”，JavaScript 引擎得到 `undefined`。

## 这一轮修掉的不一致

- 报错文字统一成 AE 的说法：
  - 图层、合成、效果、蒙版、素材找不到
  - 图层索引越界，没有父级、没有源
  - 没开时间重映射
  - 关键帧序号越界、没有关键帧
  - `loopOut` 类型不合法
  - 标记名不存在
  - 只有 3D 图层才有的属性
  - 合成没有摄像机（“No active camera at time 00:00:00:15”）、标记序号越界、`propertyGroup()` 层数越界
  - `createPath` 的参数不对、`noise()` 和 `cross()` 的维度不对、`layer()` 的参数个数不对
- 中文界面下，表达式报错的说明文字用 AE 中文版的译法（31 条，如“名为“Nope”的图层缺失或不存在。它可能已被重命名、移动或删除，或者该名称可能输入有误”），时间轴提示、表达式编辑框和合成面板底部的横幅都一样；“Error: ”前缀和 AE 一样保留。译文取自 AE 26 中文版自带的字符串表，没有在中文版 AE 里逐条截图核对。
- `points()`、`createPath()`、`pointOnPath()` 等路径方法只在路径属性上有（`position.points` 是 `undefined`），和 AE 一样。
- `noise()` 和 AE 逐值一致（1、2、3 维；AE 的两种表达式引擎结果相同）：
  - AE 用的是 Perlin 最初的梯度噪声，三次平滑，4096 项梯度表和置换表由 C 库的 `rand()` 生成，结果乘 2.4。
  - 每个给出的分量加一个固定偏移（0.012123、−0.2323、0.57212），没给的分量是 0。
  - 4000 个采样点和 AE 相差不到 5e-16。
- `random(最小, 最大)` 是“最大 − u ×（最大 − 最小）”，以前写反了；`random(最大)` 是“u × 最大”；向量每个分量各取一次 u。生成器本身（线性同余，×1664525 + 1013904223，除以 2³² − 1）以前就和 AE 一样。
- `gaussRandom` 的分布和 AE 一样：均值 0.5，标准差 0.25（95% 落在 0–1 之间，不是 AE 文档说的 90%）。它用自己的生成器，不影响 `random()` 的序列，AE 也是这样。
- `wiggle`、`temporalWiggle` 用 AE 的噪声函数和 AE 的结构：
  - 第 k 个倍频在“2^k ×（时间 × 频率 + 相位）”处取值，乘 amp_mult^k。
  - 一个倍频时，标准差是幅度的 0.417 倍，和 AE 一样。
  - 频率、多倍频叠加和平滑度也都一致。
- 错误横幅第一句带行号，和 AE 一样：“Error at line 1 in property ‘Source Text’ of layer 1 (‘Probe’) in comp ‘Main’.”。中文：“合成“Main”中图层 1（“Probe”）的属性“源文本”中，第 1 行出现错误。”
- 名字找不到时不再悄悄返回空对象：`mask("不存在")`、`effect("不存在")`、`effect(…)("不存在")` 都报错。
- `mask(1).name` 是蒙版名。新增 `mask().invert`、`mask().propertyIndex`。
- 表达式控件的参数名是 AE 的名字（“Slider”“Point”…），不再是内部编号。
- 按匹配名和序号取属性：
  - `layer("ADBE Transform Group")("ADBE Rotate Z")`、`transform(2)`
  - `layer("Effects")(1)`、`layer("Masks")("Mask 1")`
- 空对象宽高是 100，摄像机和灯光的宽高是 `undefined`。
- 除法：`div()` 和向量的 `/` 除以 0 报“invalid numeric result (divide by zero?)”，除数是向量报“second argument to div() must be a scalar”；两个数相除仍是 JavaScript 的结果（`1/0` 是 Infinity）。
- 两个向量相乘报“one argument to mul() must be a scalar”；`%` 用 JavaScript 的（`[5,7] % 3` 是 NaN）。
- `hexToRgb`：不是十六进制字符串报“Bad argument”；超过 6 位时取最后 8 位当 RRGGBBAA。
- `rgbToHsl` 把输入截到 0–1。
- 每个图层都有 `audioLevels`，没有音频时是 [0, 0]。
- `toCompVec/fromCompVec/toWorldVec/fromWorldVec` 按法向量变换（缩放 50% 的图层把向量放大一倍），和 AE 一样。
- 2D 图层的 `toComp/toWorld` 总是返回 2 个分量。
- 3D 图层经摄像机的 `toComp` 第三个分量是 zoom ×（1 − 1 / 深度），点在摄像机平面上时得 [0, 0, −1]；`fromComp` 是它的逆运算，只给 2 个分量时按 z = 0 算。
- 效果的 `numProperties`（参数个数加“合成选项”和“蒙版”两组），按名字、匹配名取任意效果的参数（如 `effect("Gaussian Blur")("Blurriness")`）。
- 标记的 `eventCuePoint` 默认是 true。
- `createStyle()` 是空白样式；`style.leading` 在自动行距时读 0.01；样式没有 `lineOrientation`、`horizontalScale`、`verticalScale` 可读。
- `String()`：合成是“[object Comp]”，图层、效果、蒙版是名字，属性和关键帧是值；源文本表达式返回合成对象时显示“[object Comp]”。
- 关键帧参与运算时取它的值（`key(1) + [1,1]`）。
- 图层上找不到的属性组报 Class ‘Group’，蒙版上找不到的属性同样。
- `clamp(向量, 数, 数)` 把数当成 [数, 0, …]。
- `normalize([0,0])` 得 NaN。
- `linear/ease` 在 tMin = tMax 时取起始值。
- `rgbToHsl/hslToRgb` 要求 4 个分量；`hslToRgb` 把色相等截到 0–1。
- `timeToFeetAndFrames` 的负数写法和 AE 一样（"-001+-14"）。
- `loopOut("Cycle")` 不区分大小写。
- 没有关键帧时 `loopOut` 和 `nearestKey` 报错。
- 文字样式：`style.setFontSize(20).fontSize` 仍读原值，`set…` 的修改在作为源文本结果时才生效（AE 如此）。
- JavaScript 语法：支持数组解构（`const [x, y] = position`）、`class`、生成器函数和 `yield`。
- 源文本表达式结果是 `undefined` 或 `null` 时显示为空。
- 结果的个数不对时，表达式停用，属性用自己的值，并报“expression result must be of dimension 2, not 1”（28 种属性、22 种结果，AE 26.2.1 实测，两种引擎相同）：
  - 一个数的属性（不透明度、旋转、滑块、复选框……）只收 1 个，`[50]` 也算。
  - 位置、锚点、缩放、点、大小、羽化收 2 个或 3 个；二维的不用第三个数。
  - 三维的只给 2 个时，第三个取 0，缩放取 100，不保留原来的值（`[value[0], value[1]]` 会把 z 变成 0）。
  - 颜色只收 4 个，`[1, 0, 0]` 不行。
  - 写成文字的数（`"12"`、`["1", "2"]`）按数收；空数组、`null`、`undefined` 不收。
- 有摄像机时 3D 图层的 `toCompVec`、`fromCompVec` 和 AE 一致。公式是在 AE 里改摄像机位置、目标点、缩放，以及图层位置、旋转、缩放、锚点，采了 34 组数据定出来的，误差 3e-7：
  - `toCompVec`：向量按法向量变换到摄像机空间，x、y 就是变换结果；第三个分量是这个结果和“摄像机看到的图层原点”的点积。
  - `fromCompVec`：先把 z 加上（合成中心 x × 向量 x + 合成中心 y × 向量 y）÷ 缩放，再按转置变换回图层。
- 空对象图层有 `source`，和 AE 一样：
  - BAE 新建空对象时，同时在 Solids 文件夹里建一个 100×100 的白色纯色素材，名字和图层相同。AE 的项目面板里也有这个素材。
  - 所以改了图层名以后，`source.name` 仍是“Null 1”；`source` 的宽高是 100，时长是 0。
  - 从 .aep 导入的空对象本来就带着这个素材。
- 工程用旧版 ExtendScript 引擎时，ES3 以后的写法按 AE 报语法错误（AE 26 实测的措辞），例如：
  - `let` 是“Expected: ;”，`const a` 是“a redeclared”
  - 箭头函数是“> does not have a value”，模板字符串是“Syntax error”
  - 解构是“Variable expected”，`class` 是“Illegal use of reserved word”
  - 默认参数是“Expected: )”，`...` 是“.. does not have a value”，`for…of` 是“Expected: ;”
  - `?.` 是“. does not have a value”，`??` 和 `??=` 是“? does not have a value”
  - `**` 是“Expected: ;”，`**=` 是“*= does not have a value”，`||=`、`&&=` 是“= does not have a value”
  - 不带括号的 `catch {` 是“Expected: (”
  - 数字 `1_000`、`0o17` 是“Expected: ;”，`0b101` 是“Bad digit in number”
  - 对象字面量的简写 `{a}`、方法 `{f() {}}`、取值器 `{get a() {}}` 是“Expected: :”，计算属性名 `{[k]: 1}` 是“Variable expected”
  - 调用参数末尾的逗号（`Math.max(1, 2,)`）两种引擎都接受
  - 行号是出错记号所在的行。错误横幅和 JavaScript 引擎的格式相同，例如“Error at line 2 in property ‘Rotation’ of layer 1 (‘Probe’) in comp ‘Main’. Expected: ;, an expression was disabled as a result of an error.”（在 AE 界面里核对过）；表达式也不会被停用。

  JavaScript 引擎的工程照常运行这些写法，其中 `let`/`const` 也走编译路径（按块作用域）。
- 表达式出错时的表现和 AE 26 一样（在 AE 界面里核对过）：
  - 表达式不会被停用，每一帧照常求值。出错的那一帧取表达式之前的值，读它的其他表达式拿到的也是这个值。
  - 错误横幅只在当前帧出错时出现。收起时只有一行计数（“此项目包含表达式错误: 错误“1”，共“1”个”）。展开后多一行，例如“Error at line 1 in property ‘Rotation’ of layer 1 (‘Probe’) in comp ‘Main’. Error: invalid numeric result (divide by zero?), an expression was disabled as a result of an error.”。AE 虽然写“disabled”，表达式其实照常运行。
  - 名字找不到时（图层、合成、效果、蒙版、属性），AE 换一种说法：“Expression disabled. Error at line … layer named ‘Nope’ is missing or does not exist. … A property expression referencing it was disabled.”，消息前不带“Error: ”。
  - 报错文字按 JavaScript 引擎：数组运算符的报错（`[2,4] / 0`、两个数组相乘）不带“Error: ”，`div()`、`mul()` 和 AE 其他的报错带；`throw "文字"` 只显示文字。
  - 不能迭代的值（解构、展开、`for…of`），报错和 AE（V8）一字不差。AE 的图层、合成、属性组和属性是函数，都不能迭代（例如 `var [x, y] = position` 报错，`position.value` 才是数组）。V8 在消息里印出出错的位置：
    - 解构声明 `var [a] = …`：名字或字面量照印（“position is not iterable”“5 is not iterable”）。调用印被调用的名字（“g is not a function or its return value is not iterable”，`+ - * /` 和负号是 AE 改写成的 `__add`、`__sub`、`__mul`、`__div`）。其他写法（成员、下标、比较、`%`）印值的类型（“function is not iterable (cannot read property Symbol(Symbol.iterator))”“number 2 is not …”“object null is not …”）。
    - 解构赋值 `[a] = …`、参数里的解构 `function f([a])`、嵌套解构 `var [[a]] = …` 里面那一层，一律印值的类型。
    - 数组展开 `[...x]` 和 `for…of` 印整条成员链，调用省去参数（“thisComp.layer.position is not iterable”）；对调用印“… is not a function or its return value is not iterable”。
    - 调用里的展开 `f(...x)` 是“Spread syntax requires ...iterable[Symbol.iterator] to be a function”，`null` 是“null is not iterable (cannot read property null)”。
    - 实测用例都在 `iteration_errors_are_worded_as_ae` 里。
- 文字动画器和选择器（AE 25 起）：`text.animator(名字或序号)`，它的 `property` 组（`position`、`trackingAmount`、`fillColor` 等，2D 图层上位置、锚点、缩放是 2 个分量；动画器里没加的属性是 `undefined`），`selector(名字或序号)`（范围选择器的 `start`/`end`/`offset` 和 `advanced` 组，摆动选择器的 `maxAmount`、`wigglesSecond` 等，表达式选择器的 `basedOn`、`amount`）。菜单读作 AE 的序号（从 1 开始），平滑度只在形状为“正方形”时存在；也能用显示名或匹配名调用（`selector("R1")("Start")`）。

## 效果参数的位置

`effect("X")(n)`、效果的 `numProperties`、参数的 `propertyIndex` 和取值连线写出的表达式，都按 AE 26 的属性位置数效果参数，以 `docs/reference/ae/effects/*.json` 为准：

- 位置就是 AE 效果控件里从上往下的顺序，组的开头和结尾各算一个：`effect("Fractal Noise")(24)` 是“演化”，`effect("Magnify")(6)` 是“羽化”。
- AE 不单独列出的参数不占位置：
  - 图层参数旁边的“输入阶段”菜单：置换图的 3 是“最大水平置换”，共 8 个位置。
  - Lumetri 颜色的内部参数：共 130 个位置，和 AE 一样。
- 效果的 `numProperties` 是位置的个数，加上“合成选项”和“蒙版”两组。
- 参数的 `propertyIndex` 是它的位置，`effect("X")(p.propertyIndex)` 读回同一个参数。
- 取值连线写 `effect("X")(位置)`，不写参数名。这样写和界面语言无关，同名的参数（如分形杂色里的两个“随机植入”）也不会读错。
- 没有定义的效果（例如插件没有加载）仍按参数编号读写。
- 表达式引擎（`bae-anim`）不认识效果的定义，要问的都走 `bae_anim::EffectParams` 这个 trait，由界面（`bae-ui-motion/src/effects/mod.rs` 的 `ParamNames`）实现，启动时用 `bae_anim::set_effect_params` 装上。必须实现的五个：
  - `id(效果, 名字)`：名字（英文、界面语言或参数自己的 matchName）→ 参数编号。
  - `name(效果, 编号)`：参数的英文名。
  - `count(效果)`：AE 列出几个位置；不认识的效果返回 `None`。
  - `id_at(效果, 位置)`：位置（从 1 数）→ 参数编号；位置不存在返回 `None`，`effect("X")(n)` 就报错。
  - `position(效果, 编号)`：`id_at` 反过来。
  - 其余的（默认值、整数滑块、按百分比显示的滑块、插件效果）有默认实现，不覆盖也能用。
- 和 AE 不同的只有两个，都是因为 BAE 把一个属性组存成了单独的对象：
  - 操控（`ADBE FreePin3`）：AE 的 4 是装着图钉和网格的 arap 组；BAE 的图钉是单独的对象，4、5 是网格的扩展和密度。
  - 绘画（`ADBE Paint`）：AE 的 2 是描边组；BAE 的描边是单独的对象。
- 测试：
  - `built_in_parameters_sit_at_ae_positions`：全部内置效果逐个和 AE 的参数列表比较，例外只有上面两个。
  - `pick_whip_references_read_their_parameter`：每个内置效果的每个可见参数，取值连线写出的表达式读到的就是这个参数，`propertyIndex` 读回自己；编译路径和 QuickJS 各算一次。

### 行为变化：旧工程里按编号写的表达式

以前 BAE 的取值连线写的是参数的内部编号（`effect("X")(编号)`），`effect("X")(n)` 也按编号读。现在读写都按 AE 的位置。

- 受影响的：用以前的 BAE 取值连线连到效果参数、而且这个效果的参数编号和位置不同的工程。内置效果里有 91 个效果、共 1392 个参数是这样，例如放大、分形杂色、变换、色相/饱和度、曲线。这样的表达式现在读到别的参数，或者因为序号超出范围而报错。
- 打开旧工程时不会自动改写表达式。
- 怎么改，任选一种：
  - 在表达式里重新用取值连线连一次；
  - 把数字改成 AE 的位置（在效果控件里从上往下数，组的开头和结尾各算一个）；
  - 改用参数名，如 `effect("放大")("羽化")`。

## 待修

没有了：表里不再有“✗ 待修”的用例（测试里的 `PENDING` 为空）。

## 已知差异

- `random`、`gaussRandom`、`wiggle`、`temporalWiggle` 的具体数值和 AE 不同，运动的轨迹因此不同；幅度、分布、频率和平滑度一致（见上）。原因是种子：
  - AE 的种子由四样东西经过一个没有公开的哈希得到：图层的唯一 ID（移动、改名不变，复制后改变）、属性、时间（按 1/30720 秒取整）、`seedRandom` 的偏移量（按 64 位浮点数的每一位，−0 和 0 不同）。
  - 用黑盒采样试过 MurmurHash2/3、xxHash32、FNV-1/1a、Jenkins one-at-a-time、CRC32 等常见哈希和几种输入拼法，都没有对上。按用户的决定不反汇编 AE。
  - BAE 用自己的种子，同样由图层、属性、时间和偏移量决定，所以同一个工程每次结果相同。
- 效果的参数（`effect(1)(1)`、`effect("Slider Control")("Slider")`）：AE 的 JavaScript 引擎里 `typeof` 是 `"function"`，旧版 ExtendScript 引擎里是 `"object"`；BAE 两种都是 `"object"`。取值、成员和调用的写法相同，只有拿 `typeof` 判断的表达式会走到另一边。
- 旧版 ExtendScript 引擎的工程，AE 运行时报错的措辞不同：没有“Error: ”，有“Bad method arguments: ”“Uncaught JavaScript exception: ”这类前缀。BAE 运行时的报错统一按 JavaScript 引擎显示（ES3 以后的语法错误除外，见上）。
- 名字找不到时，AE 会把同一条消息按求值次数重复几遍，用“; ”连起来；BAE 只写一遍。
- `Intl`：AE 26.2.1 带完整的 ICU，BAE 只实现了 `Intl.NumberFormat` 的一部分。下面是 2026-12-19 在 AE 26.2.1（macOS）里把每条表达式放到源文本上得到的结果，和 BAE 的对照（`f(l, o, x)` 即 `new Intl.NumberFormat(l, o).format(x)`）：
  - 相同（`intl_matches_ae_outside_en_de_fr` 固定了这几条）：`f("ja-JP", {}, 1234567.891)`、`f("zh-CN", {}, …)`、`f("en-GB", {}, …)` 都是 `1,234,567.891`；不给语言 `f(undefined, {}, 1234.5)` 和 `(1234.5).toLocaleString()` 都是 `1,234.5`（AE 中文界面下也按 en-US）；`signDisplay: "exceptZero"` 下的 0 是 `0`。
  - 其他语言按英文格式化（de-CH 按德文）：

    | 表达式 | AE 26.2.1 | BAE |
    |---|---|---|
    | `f("es-ES", {}, 1234567.891)`，it-IT、pt-BR 相同 | `1.234.567,891` | `1,234,567.891` |
    | `f("es-ES", {}, 1234.5)`（西班牙语四位数不分组） | `1234,5` | `1,234.5` |
    | `f("ru-RU", {}, 1234567.891)` | `1 234 567,891`（不换行空格） | `1,234,567.891` |
    | `f("de-CH", {}, 1234567.891)` | `1’234’567.891` | `1.234.567,891` |
    | `f("en-IN", {}, 1234567.891)`，hi-IN 相同 | `12,34,567.891` | `1,234,567.891` |
    | `f("ar-EG", {}, 1234.5)` | `١٬٢٣٤٫٥` | `1,234.5` |
    | `f("ja-JP", { style: "currency", currency: "JPY" }, 1234.5)` | `￥1,235`（全角） | `¥1,235` |
    | `f("zh-CN", { style: "currency", currency: "CNY" }, 1234.5)` | `¥1,234.50` | `CNY 1,234.50`（不换行空格） |

  - 不报错但被忽略的选项：

    | 表达式（语言 en-US） | AE 26.2.1 | BAE |
    |---|---|---|
    | `{ maximumSignificantDigits: 3 }`，1234.5678 | `1,230` | `1,234.568` |
    | `{ minimumSignificantDigits: 5 }`，1.5 | `1.5000` | `1.5` |
    | `{ notation: "compact" }`，1234567 | `1.2M` | `1,234,567` |
    | `{ notation: "scientific" }` 或 `"engineering"`，1234567 | `1.235E6` | `1,234,567` |
    | `{ style: "unit", unit: "kilometer-per-hour" }`，50 | `50 km/h` | `50` |
    | `{ signDisplay: "always" }`，5 | `+5` | `5` |
    | `{ style: "currency", currency: "USD", currencySign: "accounting" }`，−5 | `($5.00)` | `-$5.00` |

  - 没有的：`resolvedOptions()`（AE 的 `locale` 是 `en-US`，BAE 报 “not a function”），`Intl.DateTimeFormat`、`Intl.PluralRules` 等其他 `Intl` 构造函数（AE 里 `typeof` 是 `"function"`，BAE 是 `"undefined"`）。AE 自带的 621 个预设里用到 `Intl` 的只有 Text › Number Counters 的三个（Counter Countdown、Currency Counter、Percentage Counter，都是 Monospaced），只用 en-US、de-DE、fr-FR 和 USD、EUR、GBP、JPY 货币，都在 BAE 已实现的范围里。
- 不能迭代的值的报错，有几种少见写法的措辞和 AE 不同：带括号的值 `var [a] = (position)`（AE 印值的类型，BAE 印名字）、`for (const [k] of …)` 里每一项的解构和解构赋值里的嵌套（仍是 QuickJS 的“value is not iterable”）、`new` 出来的对象上的方法调用。

## 没有覆盖

- `sampleImage`：AE 在脚本取值时不渲染，对照表里没法比。让 AE 把取样结果画成文字再读图（AE 26.2.1，2026-12-22，24 种图层，每种带填充、带效果、不带效果各一次），确认了三点，BAE 按此实现：
  - 坐标的整数是像素中心，`[0, 0]` 是左上角像素的中间。
  - 纯色、素材、普通预合成用图层自己的像素坐标；文字、形状、打开“折叠变换/连续栅格化”的预合成和矢量素材用**合成**坐标，图层的锚点、位置、缩放、旋转、父级都已经算进去。
  - 8、16 位工程里，淡到存不下的 Alpha（8 位不到半级）算透明，所以找可见边缘时不会把模糊的尾巴算进来。
  - 没对齐的：3D 文字和 3D 形状，AE 取样时不带透视和 X、Y 轴旋转，BAE 按摄像机看到的样子取。
- `sourceRectAtTime`：文字的矩形包含文字动画，有描边的字符四周各加整个描边宽度，和 `includeExtents` 无关；形状的 `includeExtents` 每边加 `描边宽度 / 2 ×（尖角限制 + 1）`，圆角和斜角连接只加一半宽度，方头端点再乘 √2（AE 26.2.1，28 例逐项一致）。
- 数据素材（`footage().sourceData` 等）。

## 对照表

<!-- table: generated by crates/bae-anim/tests/expr_compat.rs -->

共 635 项：一致 571，可接受的差异 64，不一致 0，AE 崩溃 0。

### global

| 用例 | 时间 | 表达式 | AE（JavaScript） | AE（旧版 ExtendScript） | BAE | 结果 |
|---|---|---|---|---|---|---|
| global.time | 0.5 | `time` | `0.5` | 同左 | `0.5` | ✓ |
| global.time.late | 1.25 | `time` | `1.25` | 同左 | `1.25` | ✓ |
| global.thisComp | 0.5 | `thisComp` | `<object Main>` | 同左 | `<object Main>` | ✓ |
| global.thisLayer | 0.5 | `thisLayer` | `<function>` | `<object Probe>` | `<function>` | ✓ |
| global.thisLayer.index | 0.5 | `thisLayer.index` | `1` | 同左 | `1` | ✓ |
| global.thisProperty | 0.5 | `thisProperty` | `<function>` | `<object Source Text>` | `<object Source Text>` | ≈ AE 的属性对象是函数（typeof 为 function），BAE 的是对象；成员和调用写法相同。 |
| global.value | 0.5 | `value` | `"x"` | 同左 | `"x"` | ✓ |
| global.comp | 0.5 | `comp("Other")` | `<object Other>` | 同左 | `<object Other>` | ✓ |
| global.comp.width | 0.5 | `comp("Other").width` | `640` | 同左 | `640` | ✓ |
| global.comp.frameDuration | 0.5 | `comp("Other").frameDuration` | `0.041667` | 同左 | `0.041667` | ✓ |
| global.comp.numLayers | 0.5 | `comp("Other").numLayers` | `0` | 同左 | `0` | ✓ |
| global.comp.missing | 0.5 | `comp("Nope")` | `ERR: comp named ‘Nope’ is missing or does not exist. It may have been renamed, moved, deleted, or the name may have been mistyped` | 同左 | `ERR: comp named ‘Nope’ is missing or does not exist. It may have been renamed, moved, deleted, or the name may have been mistyped` | ✓ |
| global.footage.missing | 0.5 | `footage("Nope.png")` | `ERR: couldn’t find footage named ‘Nope.png’` | `ERR: Bad argument: couldn’t find footage named ‘Nope.png’` | `ERR: couldn’t find footage named ‘Nope.png’` | ✓ |
| global.colorDepth | 0.5 | `colorDepth` | `8` | 同左 | `8` | ✓ |
| global.posterizeTime | 0.55 | `(posterizeTime(4), time)` | `0.5` | 同左 | `0.5` | ✓ |
| global.posterizeTime.zero | 0.55 | `(posterizeTime(0), time)` | `0` | 同左 | `0` | ✓ |

### time

| 用例 | 时间 | 表达式 | AE（JavaScript） | AE（旧版 ExtendScript） | BAE | 结果 |
|---|---|---|---|---|---|---|
| time.timeToFrames | 0.5 | `timeToFrames()` | `15` | 同左 | `15` | ✓ |
| time.timeToFrames.args | 0.5 | `timeToFrames(2.5, 24)` | `60` | 同左 | `60` | ✓ |
| time.timeToFrames.fraction | 0.5 | `timeToFrames(0.51)` | `15` | 同左 | `15` | ✓ |
| time.timeToFrames.negative | 0.5 | `timeToFrames(-1.25)` | `-38` | 同左 | `-38` | ✓ |
| time.timeToFrames.duration | 0.5 | `timeToFrames(-1.25, 30, true)` | `-38` | 同左 | `-38` | ✓ |
| time.framesToTime | 0.5 | `framesToTime(45)` | `1.5` | 同左 | `1.5` | ✓ |
| time.framesToTime.fps | 0.5 | `framesToTime(45, 24)` | `1.875` | 同左 | `1.875` | ✓ |
| time.timeToTimecode | 0.5 | `timeToTimecode()` | `"00:00:00:15"` | 同左 | `"00:00:00:15"` | ✓ |
| time.timeToTimecode.args | 0.5 | `timeToTimecode(3725.5, 25)` | `"01:02:05:12"` | 同左 | `"01:02:05:12"` | ✓ |
| time.timeToTimecode.negative | 0.5 | `timeToTimecode(-1.5)` | `"-00:00:01:15"` | 同左 | `"-00:00:01:15"` | ✓ |
| time.timeToTimecode.duration | 0.5 | `timeToTimecode(-1.5, 30, true)` | `"-00:00:01:15"` | 同左 | `"-00:00:01:15"` | ✓ |
| time.timeToTimecode.base60 | 0.5 | `timeToTimecode(61, 60)` | `"00:01:01:00"` | 同左 | `"00:01:01:00"` | ✓ |
| time.timeToNTSCTimecode | 0.5 | `timeToNTSCTimecode(60)` | `"00:00:59:28"` | 同左 | `"00:00:59:28"` | ✓ |
| time.timeToNTSCTimecode.drop | 0.5 | `timeToNTSCTimecode(60, true)` | `"00;00;59;28"` | 同左 | `"00;00;59;28"` | ✓ |
| time.timeToNTSCTimecode.drop10 | 0.5 | `timeToNTSCTimecode(600, true)` | `"00;10;00;00"` | 同左 | `"00;10;00;00"` | ✓ |
| time.timeToFeetAndFrames | 0.5 | `timeToFeetAndFrames(10)` | `"0018+12"` | 同左 | `"0018+12"` | ✓ |
| time.timeToFeetAndFrames.args | 0.5 | `timeToFeetAndFrames(10, 24, 16)` | `"0015+00"` | 同左 | `"0015+00"` | ✓ |
| time.timeToFeetAndFrames.negative | 0.5 | `timeToFeetAndFrames(-1)` | `"-001+-14"` | 同左 | `"-001+-14"` | ✓ |
| time.timeToCurrentFormat | 0.5 | `timeToCurrentFormat()` | `"00:00:00:15"` | 同左 | `"0:00:00:15"` | ✓ |
| time.timeToCurrentFormat.args | 0.5 | `timeToCurrentFormat(60, 24)` | `"00:01:00:00"` | 同左 | `"0:01:00:00"` | ✓ |
| time.timeToFeetAndFrames.small | 0.5 | `timeToFeetAndFrames(-0.1)` | `"0000+-3"` | 同左 | `"0000+-3"` | ✓ |
| time.timeToFeetAndFrames.duration | 0.5 | `timeToFeetAndFrames(-0.11, 24, 16, true)` | `"0000+-3"` | 同左 | `"0000+-3"` | ✓ |

### vec

| 用例 | 时间 | 表达式 | AE（JavaScript） | AE（旧版 ExtendScript） | BAE | 结果 |
|---|---|---|---|---|---|---|
| vec.add | 0.5 | `add([1,2],[3,4])` | `[4,6]` | 同左 | `[4,6]` | ✓ |
| vec.add.lengths | 0.5 | `add([1,2,3],[1])` | `[2,2,3]` | 同左 | `[2,2,3]` | ✓ |
| vec.add.scalars | 0.5 | `add(1,2)` | `3` | 同左 | `3` | ✓ |
| vec.add.mixed | 0.5 | `add([1,2],5)` | `[6,2]` | 同左 | `[6,2]` | ✓ |
| vec.sub | 0.5 | `sub([5,5],[1,2,3])` | `[4,3,-3]` | 同左 | `[4,3,-3]` | ✓ |
| vec.mul | 0.5 | `mul([1,2],3)` | `[3,6]` | 同左 | `[3,6]` | ✓ |
| vec.mul.swapped | 0.5 | `mul(3,[1,2])` | `[3,6]` | 同左 | `[3,6]` | ✓ |
| vec.div | 0.5 | `div([2,4],2)` | `[1,2]` | 同左 | `[1,2]` | ✓ |
| vec.div.zero | 0.5 | `div([2,4],0)` | `ERR: invalid numeric result (divide by zero?)` | 同左 | `ERR: invalid numeric result (divide by zero?)` | ✓ |
| vec.clamp | 0.5 | `clamp(5,0,3)` | `3` | 同左 | `3` | ✓ |
| vec.clamp.vector | 0.5 | `clamp([1,5],[0,0],[2,2])` | `[1,2]` | 同左 | `[1,2]` | ✓ |
| vec.clamp.reversed | 0.5 | `clamp(5,3,0)` | `3` | 同左 | `3` | ✓ |
| vec.clamp.mixed | 0.5 | `clamp([1,5],0,2)` | `[1,0]` | 同左 | `[1,0]` | ✓ |
| vec.dot | 0.5 | `dot([1,2],[3,4])` | `11` | 同左 | `11` | ✓ |
| vec.dot.3d | 0.5 | `dot([1,2,3],[4,5,6])` | `32` | 同左 | `32` | ✓ |
| vec.cross | 0.5 | `cross([1,0,0],[0,1,0])` | `[0,0,1]` | 同左 | `[0,0,1]` | ✓ |
| vec.cross.2d | 0.5 | `cross([1,2],[3,4])` | `[0,0,-2]` | 同左 | `[0,0,-2]` | ✓ |
| vec.normalize | 0.5 | `normalize([3,4])` | `[0.6,0.8]` | 同左 | `[0.6,0.8]` | ✓ |
| vec.normalize.zero | 0.5 | `normalize([0,0])` | `[NaN,NaN]` | 同左 | `[NaN,NaN]` | ✓ |
| vec.length | 0.5 | `length([3,4])` | `5` | 同左 | `5` | ✓ |
| vec.length.points | 0.5 | `length([1,1],[4,5])` | `5` | 同左 | `5` | ✓ |
| vec.length.3d | 0.5 | `length([3,4,12])` | `13` | 同左 | `13` | ✓ |
| vec.length.scalar | 0.5 | `length(5)` | `5` | 同左 | `5` | ✓ |
| vec.lookAt.x | 0.5 | `lookAt([0,0,0],[100,0,0])` | `[0,90,0]` | 同左 | `[0,90,0]` | ✓ |
| vec.lookAt.z | 0.5 | `lookAt([0,0,0],[0,0,100])` | `[0,0,0]` | 同左 | `[0,0,0]` | ✓ |
| vec.lookAt.y | 0.5 | `lookAt([0,0,0],[0,100,0])` | `[-90,0,0]` | 同左 | `[-90,0,0]` | ✓ |
| vec.op.add | 0.5 | `[1,2]+[3,4]` | `[4,6]` | 同左 | `[4,6]` | ✓ |
| vec.op.sub | 0.5 | `[1,2]-[3,4]` | `[-2,-2]` | 同左 | `[-2,-2]` | ✓ |
| vec.op.mul | 0.5 | `[1,2]*2` | `[2,4]` | 同左 | `[2,4]` | ✓ |
| vec.op.mul.swapped | 0.5 | `2*[1,2]` | `[2,4]` | 同左 | `[2,4]` | ✓ |
| vec.op.div | 0.5 | `[4,6]/2` | `[2,3]` | 同左 | `[2,3]` | ✓ |
| vec.op.scalar | 0.5 | `[1,2]+5` | `[6,2]` | 同左 | `[6,2]` | ✓ |
| vec.op.lengths | 0.5 | `[1,2,3]+[1,1]` | `[2,3,3]` | 同左 | `[2,3,3]` | ✓ |
| vec.op.neg | 0.5 | `-[1,2]` | `[-1,-2]` | 同左 | `[-1,-2]` | ✓ |
| vec.op.eq | 0.5 | `[1,2]==[1,2]` | `false` | 同左 | `false` | ✓ |
| vec.op.string | 0.5 | `"a"+[1,2]` | `"a1,2"` | `ERR: invalid numeric result (divide by zero?)` | `"a1,2"` | ✓ |
| vec.op.div.zero | 0.5 | `[2,4]/0` | `ERR: invalid numeric result (divide by zero?)` | 同左 | `ERR: invalid numeric result (divide by zero?)` | ✓ |
| vec.div.scalarzero | 0.5 | `div(2,0)` | `ERR: invalid numeric result (divide by zero?)` | 同左 | `ERR: invalid numeric result (divide by zero?)` | ✓ |
| vec.div.vectorzero | 0.5 | `div([2,4],[1,0])` | `ERR: second argument to div() must be a scalar` | `ERR: Bad method arguments: second argument to div() must be a scalar` | `ERR: second argument to div() must be a scalar` | ✓ |
| vec.plain.divzero | 0.5 | `1/0` | `Infinity` | 同左 | `Infinity` | ✓ |
| vec.op.mul.vectors | 0.5 | `[1,2]*[3,4]` | `ERR: one argument to mul() must be a scalar` | `ERR: Bad argument: one argument to mul() must be a scalar` | `ERR: one argument to mul() must be a scalar` | ✓ |
| vec.op.div.vectors | 0.5 | `[4,6]/[2,3]` | `ERR: second argument to div() must be a scalar` | `ERR: Bad argument: second argument to div() must be a scalar` | `ERR: second argument to div() must be a scalar` | ✓ |
| vec.op.div.numvec | 0.5 | `2/[1,2]` | `ERR: second argument to div() must be a scalar` | `ERR: Bad argument: second argument to div() must be a scalar` | `ERR: second argument to div() must be a scalar` | ✓ |
| vec.mul.vectors | 0.5 | `mul([1,2],[3,4])` | `ERR: one argument to mul() must be a scalar` | `ERR: Bad method arguments: one argument to mul() must be a scalar` | `ERR: one argument to mul() must be a scalar` | ✓ |
| vec.op.mod | 0.5 | `[5,7]%3` | `NaN` | 同左 | `NaN` | ✓ |
| vec.op.sub.numvec | 0.5 | `5-[1,2]` | `[4,-2]` | 同左 | `[4,-2]` | ✓ |
| vec.op.add.numvec | 0.5 | `5+[1,2]` | `[6,2]` | 同左 | `[6,2]` | ✓ |
| vec.op.div.prop | 0.5 | `thisComp.layer("Anim").position/2` | `[100.000777,150.000777]` | 同左 | `[100,150]` | ✓ |

### interp

| 用例 | 时间 | 表达式 | AE（JavaScript） | AE（旧版 ExtendScript） | BAE | 结果 |
|---|---|---|---|---|---|---|
| interp.linear | 0.5 | `linear(0.5,0,1,10,20)` | `15` | 同左 | `15` | ✓ |
| interp.linear.above | 0.5 | `linear(2,0,1,10,20)` | `20` | 同左 | `20` | ✓ |
| interp.linear.below | 0.5 | `linear(-1,0,1,10,20)` | `10` | 同左 | `10` | ✓ |
| interp.linear.reversed | 0.5 | `linear(0.25,1,0,10,20)` | `12.5` | 同左 | `12.5` | ✓ |
| interp.linear.short | 0.5 | `linear(0.25,10,20)` | `12.5` | 同左 | `12.5` | ✓ |
| interp.linear.vector | 0.5 | `linear(0.5,0,1,[0,0],[10,20])` | `[5,10]` | 同左 | `[5,10]` | ✓ |
| interp.linear.dims | 0.5 | `linear(0.5,0,1,[0,0],[10,20,30])` | `[5,10,15]` | 同左 | `[5,10,15]` | ✓ |
| interp.linear.flat | 0.5 | `linear(0.5,0,0,10,20)` | `10` | 同左 | `10` | ✓ |
| interp.linear.time | 0.25 | `linear(time,0,1,0,100)` | `25` | 同左 | `25` | ✓ |
| interp.ease | 0.5 | `ease(0.25,0,1,0,100)` | `15.625` | 同左 | `15.625` | ✓ |
| interp.ease.short | 0.5 | `ease(0.25,0,100)` | `15.625` | 同左 | `15.625` | ✓ |
| interp.ease.vector | 0.5 | `ease(0.5,0,1,[0,0],[10,10])` | `[5,5]` | 同左 | `[5,5]` | ✓ |
| interp.easeIn | 0.5 | `easeIn(0.25,0,1,0,100)` | `10.9375` | 同左 | `10.9375` | ✓ |
| interp.easeIn.short | 0.5 | `easeIn(0.25,0,100)` | `10.9375` | 同左 | `10.9375` | ✓ |
| interp.easeIn.above | 0.5 | `easeIn(2,0,1,0,100)` | `100` | 同左 | `100` | ✓ |
| interp.easeOut | 0.5 | `easeOut(0.25,0,1,0,100)` | `29.6875` | 同左 | `29.6875` | ✓ |
| interp.easeOut.short | 0.5 | `easeOut(0.25,0,100)` | `29.6875` | 同左 | `29.6875` | ✓ |
| interp.easeOut.reversed | 0.5 | `easeOut(0.25,1,0,0,100)` | `29.6875` | 同左 | `29.6875` | ✓ |
| interp.linear.flat.below | 0.5 | `linear(-1,0,0,10,20)` | `10` | 同左 | `10` | ✓ |
| interp.ease.flat | 0.5 | `ease(0.5,1,1,10,20)` | `10` | 同左 | `10` | ✓ |

### color

| 用例 | 时间 | 表达式 | AE（JavaScript） | AE（旧版 ExtendScript） | BAE | 结果 |
|---|---|---|---|---|---|---|
| color.rgbToHsl.red | 0.5 | `rgbToHsl([1,0,0,1])` | `[0,1,0.5,1]` | 同左 | `[0,1,0.5,1]` | ✓ |
| color.rgbToHsl | 0.5 | `rgbToHsl([0.2,0.4,0.6,1])` | `[0.583333,0.5,0.399994,1]` | 同左 | `[0.583333,0.5,0.4,1]` | ✓ |
| color.rgbToHsl.gray | 0.5 | `rgbToHsl([0.5,0.5,0.5,0.5])` | `[0,0,0.498047,0.5]` | 同左 | `[0,0,0.5,0.5]` | ✓ |
| color.rgbToHsl.three | 0.5 | `rgbToHsl([1,0,0])` | `ERR: argument 1 to rgbToHsl() must be of dimension 4` | `ERR: Bad method arguments: argument 1 to rgbToHsl() must be of dimension 4` | `ERR: argument 1 to rgbToHsl() must be of dimension 4` | ✓ |
| color.hslToRgb | 0.5 | `hslToRgb([0,1,0.5,1])` | `[1,0,0,1]` | 同左 | `[1,0,0,1]` | ✓ |
| color.hslToRgb.blue | 0.5 | `hslToRgb([0.583333,0.5,0.4,1])` | `[0.2,0.4,0.6,1]` | 同左 | `[0.2,0.400001,0.6,1]` | ✓ |
| color.hslToRgb.wrap | 0.5 | `hslToRgb([1.5,1,0.5,1])` | `[1,0,0,1]` | 同左 | `[1,0,0,1]` | ✓ |
| color.hslToRgb.three | 0.5 | `hslToRgb([0,1,0.5])` | `ERR: argument 1 to hslToRgb() must be of dimension 4` | `ERR: Bad method arguments: argument 1 to hslToRgb() must be of dimension 4` | `ERR: argument 1 to hslToRgb() must be of dimension 4` | ✓ |
| color.hexToRgb | 0.5 | `hexToRgb("FF8000")` | `[1,0.501961,0,1]` | 同左 | `[1,0.501961,0,1]` | ✓ |
| color.hexToRgb.hash | 0.5 | `hexToRgb("#FF8000")` | `[1,0.501961,0,1]` | 同左 | `[1,0.501961,0,1]` | ✓ |
| color.hexToRgb.0x | 0.5 | `hexToRgb("0xFF8000")` | `[1,0.501961,0,1]` | 同左 | `[1,0.501961,0,1]` | ✓ |
| color.hexToRgb.alpha | 0.5 | `hexToRgb("FF800080")` | `[1,0.501961,0,0.501961]` | 同左 | `[1,0.501961,0,0.501961]` | ✓ |
| color.hexToRgb.short | 0.5 | `hexToRgb("F80")` | `[0,0.058824,0.501961,1]` | 同左 | `[0,0.058824,0.501961,1]` | ✓ |
| color.hexToRgb.bad | 0.5 | `hexToRgb("zz")` | `ERR: Bad argument` | `ERR: Bad argument: Bad argument` | `ERR: Bad argument` | ✓ |
| color.hexToRgb.partial | 0.5 | `hexToRgb("12zz")` | `ERR: Bad argument` | `ERR: Bad argument: Bad argument` | `ERR: Bad argument` | ✓ |
| color.hexToRgb.empty | 0.5 | `hexToRgb("")` | `[0.243137,0.356863,0.470588,1]` | `[0.243137,0,0,1]` | `[0,0,0,1]` | ≈ AE 对空字符串返回不固定的值（读到未初始化的内存），BAE 得黑色。 |
| color.hexToRgb.number | 0.5 | `hexToRgb(255)` | `ERR: Bad argument` | `ERR: Bad argument: Bad argument` | `ERR: Bad argument` | ✓ |
| color.hslToRgb.negative | 0.5 | `hslToRgb([-0.25,1,0.5,1])` | `[1,0,0,1]` | 同左 | `[1,0,0,1]` | ✓ |
| color.hslToRgb.over | 0.5 | `hslToRgb([0.5,2,0.5,1])` | `[0,1,1,1]` | 同左 | `[0,1,1,1]` | ✓ |
| color.rgbToHsl.over | 0.5 | `rgbToHsl([2,0,0,1])` | `[0,1,0.5,1]` | 同左 | `[0,1,0.5,1]` | ✓ |
| color.hexToRgb.seven | 0.5 | `hexToRgb("FF80008")` | `[0.058824,0.972549,0,0.031373]` | 同左 | `[0.058824,0.972549,0,0.031373]` | ✓ |
| color.hexToRgb.nine | 0.5 | `hexToRgb("FF800080F")` | `[0.972549,0,0.031373,0.058824]` | 同左 | `[0.972549,0,0.031373,0.058824]` | ✓ |
| color.rgbToHsl.negative | 0.5 | `rgbToHsl([-1,0.5,0,1])` | `[0.333333,1,0.249023,1]` | 同左 | `[0.333333,1,0.25,1]` | ✓ |

### math

| 用例 | 时间 | 表达式 | AE（JavaScript） | AE（旧版 ExtendScript） | BAE | 结果 |
|---|---|---|---|---|---|---|
| math.degreesToRadians | 0.5 | `degreesToRadians(180)` | `3.141593` | 同左 | `3.141593` | ✓ |
| math.radiansToDegrees | 0.5 | `radiansToDegrees(Math.PI)` | `180` | 同左 | `180` | ✓ |
| math.degreesToRadians.string | 0.5 | `degreesToRadians("90")` | `1.570796` | 同左 | `1.570796` | ✓ |
| math.round.half | 0.5 | `Math.round(-0.5)` | `0` | 同左 | `0` | ✓ |
| math.atan2 | 0.5 | `Math.atan2(1,1)` | `0.785398` | 同左 | `0.785398` | ✓ |
| math.max.empty | 0.5 | `Math.max()` | `-Infinity` | 同左 | `-Infinity` | ✓ |
| math.min.array | 0.5 | `Math.min([1,2])` | `NaN` | 同左 | `NaN` | ✓ |

### comp

| 用例 | 时间 | 表达式 | AE（JavaScript） | AE（旧版 ExtendScript） | BAE | 结果 |
|---|---|---|---|---|---|---|
| comp.numLayers | 0.5 | `thisComp.numLayers` | `9` | 同左 | `9` | ✓ |
| comp.width | 0.5 | `thisComp.width` | `1920` | 同左 | `1920` | ✓ |
| comp.height | 0.5 | `thisComp.height` | `1080` | 同左 | `1080` | ✓ |
| comp.duration | 0.5 | `thisComp.duration` | `10` | 同左 | `10` | ✓ |
| comp.frameDuration | 0.5 | `thisComp.frameDuration` | `0.033333` | 同左 | `0.033333` | ✓ |
| comp.ntscDropFrame | 0.5 | `thisComp.ntscDropFrame` | `false` | 同左 | `false` | ✓ |
| comp.displayStartTime | 0.5 | `thisComp.displayStartTime` | `0` | 同左 | `0` | ✓ |
| comp.shutterAngle | 0.5 | `thisComp.shutterAngle` | `180` | 同左 | `180` | ✓ |
| comp.shutterPhase | 0.5 | `thisComp.shutterPhase` | `0` | 同左 | `0` | ✓ |
| comp.bgColor | 0.5 | `thisComp.bgColor` | `[0.101961,0.2,0.301961,1]` | 同左 | `[0.101961,0.2,0.301961,1]` | ✓ |
| comp.pixelAspect | 0.5 | `thisComp.pixelAspect` | `1` | 同左 | `1` | ✓ |
| comp.name | 0.5 | `thisComp.name` | `"Main"` | 同左 | `"Main"` | ✓ |
| comp.layer.index | 0.5 | `thisComp.layer(5).name` | `"Anim"` | 同左 | `"Anim"` | ✓ |
| comp.layer.name | 0.5 | `thisComp.layer("Anim").index` | `5` | 同左 | `5` | ✓ |
| comp.layer.relative | 0.5 | `thisComp.layer(thisComp.layer("Anim"), 1).name` | `"Late"` | 同左 | `"Late"` | ✓ |
| comp.layer.relative.up | 0.5 | `thisComp.layer(thisComp.layer("Anim"), -1).name` | `"Parent"` | 同左 | `"Parent"` | ✓ |
| comp.layer.relative.out | 0.5 | `thisComp.layer(thisComp.layer("Anim"), 10).name` | `ERR: layer index 15 out of range` | `ERR: Bad argument: layer index 15 out of range` | `ERR: layer index 15 out of range` | ✓ |
| comp.layer.zero | 0.5 | `thisComp.layer(0)` | `ERR: layer index 0 out of range` | `ERR: Bad argument: layer index 0 out of range` | `ERR: layer index 0 out of range` | ✓ |
| comp.layer.beyond | 0.5 | `thisComp.layer(99)` | `ERR: layer index 99 out of range` | `ERR: Bad argument: layer index 99 out of range` | `ERR: layer index 99 out of range` | ✓ |
| comp.layer.missing | 0.5 | `thisComp.layer("Nope")` | `ERR: layer named ‘Nope’ is missing or does not exist. It may have been renamed, moved, or deleted, or the name may have been mistyped` | 同左 | `ERR: layer named ‘Nope’ is missing or does not exist. It may have been renamed, moved, or deleted, or the name may have been mistyped` | ✓ |
| comp.layer.fraction | 0.5 | `thisComp.layer(1.5).name` | `"Probe"` | `ERR: Bad method arguments: Incorrect type for argument 1 (expected: 'i'  provided: '1.5')` | `"Probe"` | ✓ |
| comp.layer.stringIndex | 0.5 | `thisComp.layer("2")` | `ERR: layer named ‘2’ is missing or does not exist. It may have been renamed, moved, or deleted, or the name may have been mistyped` | 同左 | `ERR: layer named ‘2’ is missing or does not exist. It may have been renamed, moved, or deleted, or the name may have been mistyped` | ✓ |
| comp.activeCamera | 0.5 | `thisComp.activeCamera.name` | `"Cam"` | 同左 | `"Cam"` | ✓ |
| comp.marker.numKeys | 0.5 | `thisComp.marker.numKeys` | `1` | 同左 | `1` | ✓ |
| comp.marker.key | 0.5 | `thisComp.marker.key(1).comment` | `"c1"` | 同左 | `"c1"` | ✓ |
| comp.marker.byName | 0.5 | `thisComp.marker.key("c1").time` | `1` | 同左 | `1` | ✓ |

### layer

| 用例 | 时间 | 表达式 | AE（JavaScript） | AE（旧版 ExtendScript） | BAE | 结果 |
|---|---|---|---|---|---|---|
| layer.width | 0.5 | `thisComp.layer("Anim").width` | `200` | 同左 | `200` | ✓ |
| layer.height | 0.5 | `thisComp.layer("Anim").height` | `100` | 同左 | `100` | ✓ |
| layer.index | 0.5 | `thisComp.layer("Anim").index` | `5` | 同左 | `5` | ✓ |
| layer.name | 0.5 | `thisComp.layer("Anim").name` | `"Anim"` | 同左 | `"Anim"` | ✓ |
| layer.hasParent | 0.5 | `thisComp.layer("Anim").hasParent` | `false` | 同左 | `false` | ✓ |
| layer.parent.none | 0.5 | `thisComp.layer("Anim").parent` | `ERR: layer has no parent, can’t use .parent` | 同左 | `ERR: layer has no parent, can’t use .parent` | ✓ |
| layer.parent | 0.5 | `thisComp.layer("Child").parent.name` | `"Parent"` | 同左 | `"Parent"` | ✓ |
| layer.child.hasParent | 0.5 | `thisComp.layer("Child").hasParent` | `true` | 同左 | `true` | ✓ |
| layer.inPoint | 0.5 | `thisComp.layer("Late").inPoint` | `2` | 同左 | `2` | ✓ |
| layer.outPoint | 0.5 | `thisComp.layer("Late").outPoint` | `8` | 同左 | `8` | ✓ |
| layer.startTime | 0.5 | `thisComp.layer("Late").startTime` | `1` | 同左 | `1` | ✓ |
| layer.active.before | 0.5 | `thisComp.layer("Late").active` | `false` | 同左 | `false` | ✓ |
| layer.active.inside | 3 | `thisComp.layer("Late").active` | `true` | 同左 | `true` | ✓ |
| layer.enabled | 0.5 | `thisComp.layer("Anim").enabled` | `true` | 同左 | `true` | ✓ |
| layer.hasVideo | 0.5 | `thisComp.layer("Anim").hasVideo` | `true` | 同左 | `true` | ✓ |
| layer.hasAudio | 0.5 | `thisComp.layer("Anim").hasAudio` | `false` | 同左 | `false` | ✓ |
| layer.audioActive | 0.5 | `thisComp.layer("Anim").audioActive` | `false` | 同左 | `false` | ✓ |
| layer.source | 0.5 | `thisComp.layer("Anim").source.name` | `"Anim"` | 同左 | `"Anim"` | ✓ |
| layer.source.width | 0.5 | `thisComp.layer("Anim").source.width` | `200` | 同左 | `200` | ✓ |
| layer.source.text | 0.5 | `thisComp.layer("Txt").source` | `ERR: this layer has no source` | 同左 | `ERR: this layer has no source` | ✓ |
| layer.null.width | 0.5 | `thisComp.layer("Parent").width` | `100` | 同左 | `100` | ✓ |
| layer.text.width | 0.5 | `thisComp.layer("Txt").width` | `1920` | 同左 | `1920` | ✓ |
| layer.camera.width | 0.5 | `thisComp.layer("Cam").width` | `undefined` | `ERR: property or method named ‘width’ in Class ‘Camera’ is missing or does not exist. It may have been renamed, moved, deleted, or the name may have been mistyped` | `undefined` | ✓ |
| layer.sampleImage | 0.5 | `thisComp.layer("Anim").sampleImage([100,50],[1,1],true,0)` | `[0,0,0,0]` | 同左 | `[0,0,0,0]` | ✓ |
| layer.sampleImage.edge | 0.5 | `thisComp.layer("Anim").sampleImage([0,0],[0.5,0.5])` | `[0,0,0,0]` | 同左 | `[0,0,0,0]` | ✓ |
| layer.sampleImage.outside | 0.5 | `thisComp.layer("Anim").sampleImage([-10,-10])` | `[0,0,0,0]` | 同左 | `[0,0,0,0]` | ✓ |

### prop

| 用例 | 时间 | 表达式 | AE（JavaScript） | AE（旧版 ExtendScript） | BAE | 结果 |
|---|---|---|---|---|---|---|
| prop.anchorPoint | 0.5 | `thisComp.layer("Anim").anchorPoint` | `<function>` | `<object Anchor Point>` | `<object Anchor Point>` | ≈ AE 的属性对象是函数（typeof 为 function），BAE 的是对象；成员和调用写法相同。 |
| prop.position | 0.5 | `thisComp.layer("Anim").position` | `<function>` | `<object Position>` | `<object Position>` | ≈ AE 的属性对象是函数（typeof 为 function），BAE 的是对象；成员和调用写法相同。 |
| prop.position.transform | 0.5 | `thisComp.layer("Anim").transform.position` | `<function>` | `<object Position>` | `<object Position>` | ≈ AE 的属性对象是函数（typeof 为 function），BAE 的是对象；成员和调用写法相同。 |
| prop.scale | 0.5 | `thisComp.layer("Anim").scale` | `<function>` | `<object Scale>` | `<object Scale>` | ≈ AE 的属性对象是函数（typeof 为 function），BAE 的是对象；成员和调用写法相同。 |
| prop.rotation | 0.5 | `thisComp.layer("Anim").rotation` | `<function>` | `<object Rotation>` | `<object Rotation>` | ≈ AE 的属性对象是函数（typeof 为 function），BAE 的是对象；成员和调用写法相同。 |
| prop.opacity | 0.5 | `thisComp.layer("Anim").opacity` | `<function>` | `<object Opacity>` | `<object Opacity>` | ≈ AE 的属性对象是函数（typeof 为 function），BAE 的是对象；成员和调用写法相同。 |
| prop.timeRemap | 0.5 | `thisComp.layer("Anim").timeRemap` | `ERR: Layer doesn’t have time remapping on; can’t use timeRemap property` | 同左 | `ERR: Layer doesn’t have time remapping on; can’t use timeRemap property` | ✓ |
| prop.audioLevels | 0.5 | `thisComp.layer("Anim").audioLevels` | `<function>` | `<object Audio Levels>` | `<object>` | ≈ AE 的属性对象是函数（typeof 为 function），BAE 的是对象；成员和调用写法相同。 |
| prop.marker.numKeys | 0.5 | `thisComp.layer("Anim").marker.numKeys` | `2` | 同左 | `2` | ✓ |
| prop.orientation.2d | 0.5 | `thisComp.layer("Anim").orientation` | `ERR: layer property named orientation only exists for 3D layers` | 同左 | `ERR: layer property named orientation only exists for 3D layers` | ✓ |
| prop.rotationX.2d | 0.5 | `thisComp.layer("Anim").rotationX` | `<function>` | `<object X Rotation>` | `<object X Rotation>` | ≈ AE 的属性对象是函数（typeof 为 function），BAE 的是对象；成员和调用写法相同。 |
| prop.castsShadows | 0.5 | `thisComp.layer("Anim").castsShadows` | `ERR: layer property named castsShadows only exists for 3D layers` | 同左 | `ERR: layer property named castsShadows only exists for 3D layers` | ✓ |
| prop.ambient | 0.5 | `thisComp.layer("Anim").ambient` | `ERR: layer property named ambient only exists for 3D layers` | 同左 | `ERR: layer property named ambient only exists for 3D layers` | ✓ |
| prop.call.name | 0.5 | `thisComp.layer("Anim")("Transform")("Rotation")` | `<function>` | `<object Rotation>` | `<object Rotation>` | ≈ AE 的属性对象是函数（typeof 为 function），BAE 的是对象；成员和调用写法相同。 |
| prop.call.matchName | 0.5 | `thisComp.layer("Anim")("ADBE Transform Group")("ADBE Rotate Z")` | `<function>` | `<object Rotation>` | `<object Rotation>` | ≈ AE 的属性对象是函数（typeof 为 function），BAE 的是对象；成员和调用写法相同。 |
| prop.call.index | 0.5 | `thisComp.layer("Anim")("Transform")(1)` | `<function>` | `<object Anchor Point>` | `<object Anchor Point>` | ≈ AE 的属性对象是函数（typeof 为 function），BAE 的是对象；成员和调用写法相同。 |
| prop.position.length | 0.5 | `thisComp.layer("Anim").position.value.length` | `2` | 同左 | `2` | ✓ |
| prop.audioLevels.value | 0.5 | `thisComp.layer("Anim").audioLevels.value` | `[0,0]` | 同左 | `[0,0]` | ✓ |
| prop.acceptsLights.2d | 0.5 | `thisComp.layer("Anim").acceptsLights` | `ERR: layer property named acceptsLights only exists for 3D layers` | 同左 | `ERR: layer property named acceptsLights only exists for 3D layers` | ✓ |
| prop.lightTransmission.2d | 0.5 | `thisComp.layer("Anim").lightTransmission` | `ERR: layer property named lightTransmission only exists for 3D layers` | 同左 | `ERR: layer property named lightTransmission only exists for 3D layers` | ✓ |
| prop.rotationY.2d | 0.5 | `thisComp.layer("Anim").rotationY` | `<function>` | `<object Y Rotation>` | `<object Y Rotation>` | ≈ AE 的属性对象是函数（typeof 为 function），BAE 的是对象；成员和调用写法相同。 |
| prop.call.index.2 | 0.5 | `thisComp.layer("Anim")("Transform")(2).name` | `"Position"` | 同左 | `"Position"` | ✓ |
| prop.call.index.11 | 0.5 | `thisComp.layer("Anim")("Transform")(11).name` | `"Opacity"` | 同左 | `"Opacity"` | ✓ |
| prop.call.effects | 0.5 | `thisComp.layer("Anim")("Effects")("Slider Control")("Slider").value` | `42` | 同左 | `42` | ✓ |
| prop.call.effects.index | 0.5 | `thisComp.layer("Anim")("Effects")(2).name` | `"Point Control"` | 同左 | `"Point Control"` | ✓ |
| prop.call.effects.match | 0.5 | `thisComp.layer("Anim")("ADBE Effect Parade")(1).name` | `"Slider Control"` | 同左 | `"Slider Control"` | ✓ |
| prop.call.masks | 0.5 | `thisComp.layer("Anim")("Masks")("Mask 1")("Mask Path").name` | `"Mask Path"` | 同左 | `"Mask Path"` | ✓ |
| prop.call.transform.missing | 0.5 | `thisComp.layer("Anim")("Transform")("Nope")` | `ERR: property or method named ‘Nope’ in Class ‘Group’ is missing or does not exist. It may have been renamed, moved, deleted, or the name may have been mistyped` | 同左 | `ERR: property or method named ‘Nope’ in Class ‘Group’ is missing or does not exist. It may have been renamed, moved, deleted, or the name may have been mistyped` | ✓ |
| prop.call.layer.missing | 0.5 | `thisComp.layer("Anim")("Nope")` | `ERR: property or method named ‘Nope’ in Class ‘Group’ is missing or does not exist. It may have been renamed, moved, deleted, or the name may have been mistyped` | `ERR: property or method named ‘Nope’ in Class ‘Layer’ is missing or does not exist. It may have been renamed, moved, deleted, or the name may have been mistyped` | `ERR: property or method named ‘Nope’ in Class ‘Group’ is missing or does not exist. It may have been renamed, moved, deleted, or the name may have been mistyped` | ✓ |
| prop.call.rotation.name | 0.5 | `thisComp.layer("Anim")("ADBE Transform Group")("ADBE Rotate Z").name` | `"Rotation"` | 同左 | `"Rotation"` | ✓ |

### space

| 用例 | 时间 | 表达式 | AE（JavaScript） | AE（旧版 ExtendScript） | BAE | 结果 |
|---|---|---|---|---|---|---|
| space.toComp | 0.5 | `thisComp.layer("Child").toComp([0,0])` | `[994.150635,530.849365]` | 同左 | `[994.150635,530.849365]` | ✓ |
| space.toComp.anchor | 0.5 | `thisComp.layer("Child").toComp(thisComp.layer("Child").anchorPoint)` | `[1003.30127,565]` | 同左 | `[1003.30127,565]` | ✓ |
| space.fromComp | 0.5 | `thisComp.layer("Child").fromComp([960,540])` | `[-50,50]` | 同左 | `[-50,50]` | ✓ |
| space.toWorld | 0.5 | `thisComp.layer("Child").toWorld([0,0])` | `[994.150635,530.849365]` | 同左 | `[994.150635,530.849365]` | ✓ |
| space.fromWorld | 0.5 | `thisComp.layer("Child").fromWorld([960,540])` | `[-50,50]` | 同左 | `[-50,50]` | ✓ |
| space.toCompVec | 0.5 | `thisComp.layer("Child").toCompVec([1,0])` | `[1.732051,1]` | 同左 | `[1.732051,1]` | ✓ |
| space.fromCompVec | 0.5 | `thisComp.layer("Child").fromCompVec([1,0])` | `[0.433013,-0.25]` | 同左 | `[0.433013,-0.25]` | ✓ |
| space.toWorldVec | 0.5 | `thisComp.layer("Child").toWorldVec([1,0])` | `[1.732051,1]` | 同左 | `[1.732051,1]` | ✓ |
| space.fromWorldVec | 0.5 | `thisComp.layer("Child").fromWorldVec([1,0])` | `[0.433013,-0.25]` | 同左 | `[0.433013,-0.25]` | ✓ |
| space.toComp.time | 0.5 | `thisComp.layer("Anim").toComp([0,0],1)` | `[350,300]` | 同左 | `[350,300]` | ✓ |
| space.toComp.3 | 0.5 | `thisComp.layer("Child").toComp([0,0,0])` | `[994.150635,530.849365]` | 同左 | `[994.150635,530.849365]` | ✓ |
| space.fromCompToSurface | 0.5 | `thisComp.layer("Child").fromCompToSurface([960,540])` | `[-50,50]` | 同左 | `[-50,50]` | ✓ |
| space.toCompVec.3d | 0.5 | `thisComp.layer("Light 1").toCompVec([1,0,0])` | `[0.980581,0,196.116135]` | 同左 | `[0.980581,0,196.116135]` | ✓ |
| space.fromCompVec.3d | 0.5 | `thisComp.layer("Light 1").fromCompVec([1,0,0])` | `[1.21592,-0.188713,0.96225]` | 同左 | `[1.21592,-0.188713,0.96225]` | ✓ |
| space.toWorldVec.3d | 0.5 | `thisComp.layer("Light 1").toWorldVec([1,0,0])` | `[0.980581,0,0.196116]` | 同左 | `[0.980581,0,0.196116]` | ✓ |
| space.toCompVec.3d.y | 0.5 | `thisComp.layer("Light 1").toCompVec([0,1,0])` | `[0.037743,0.981307,-188.712839]` | 同左 | `[0.037743,0.981307,-188.712839]` | ✓ |
| space.toCompVec.3d.z | 0.5 | `thisComp.layer("Light 1").toCompVec([0,0,1])` | `[-0.19245,0.19245,442.635206]` | 同左 | `[-0.19245,0.19245,442.635206]` | ✓ |
| space.toWorld.3 | 0.5 | `thisComp.layer("Child").toWorld([0,0,5])` | `[994.150635,530.849365]` | 同左 | `[994.150635,530.849365]` | ✓ |
| space.toCompVec.3 | 0.5 | `thisComp.layer("Child").toCompVec([1,0,0])` | `[1.732051,1]` | 同左 | `[1.732051,1]` | ✓ |

### property

| 用例 | 时间 | 表达式 | AE（JavaScript） | AE（旧版 ExtendScript） | BAE | 结果 |
|---|---|---|---|---|---|---|
| property.value | 0.5 | `thisComp.layer("Anim").position.value` | `[200.001555,300.001555]` | 同左 | `[200,300]` | ✓ |
| property.valueAtTime | 0.5 | `thisComp.layer("Anim").position.valueAtTime(1.5)` | `[399.998445,300.001555]` | 同左 | `[400,300]` | ✓ |
| property.valueAtTime.before | 0.5 | `thisComp.layer("Anim").position.valueAtTime(-1)` | `[100,200]` | 同左 | `[100,200]` | ✓ |
| property.valueAtTime.after | 0.5 | `thisComp.layer("Anim").position.valueAtTime(5)` | `[500,200]` | 同左 | `[500,200]` | ✓ |
| property.velocity | 0.5 | `thisComp.layer("Anim").position.velocity` | `[200,200]` | 同左 | `[200,200]` | ✓ |
| property.velocityAtTime | 0.5 | `thisComp.layer("Anim").position.velocityAtTime(1.5)` | `[200,-200]` | 同左 | `[200,-200]` | ✓ |
| property.velocity.atKey | 0.5 | `thisComp.layer("Anim").rotation.velocityAtTime(1)` | `-45` | 同左 | `-45` | ✓ |
| property.velocity.static | 0.5 | `thisComp.layer("Anim").opacity.velocity` | `0` | 同左 | `0` | ✓ |
| property.speed | 0.5 | `thisComp.layer("Anim").position.speed` | `282.842712` | 同左 | `282.842712` | ✓ |
| property.speedAtTime | 0.5 | `thisComp.layer("Anim").position.speedAtTime(1.5)` | `282.842712` | 同左 | `282.842712` | ✓ |
| property.speed.1d | 0.5 | `thisComp.layer("Anim").rotation.speed` | `90` | 同左 | `90` | ✓ |
| property.numKeys | 0.5 | `thisComp.layer("Anim").position.numKeys` | `3` | 同左 | `3` | ✓ |
| property.numKeys.none | 0.5 | `thisComp.layer("Anim").opacity.numKeys` | `0` | 同左 | `0` | ✓ |
| property.key.value | 0.5 | `thisComp.layer("Anim").position.key(2).value` | `[300,400]` | 同左 | `[300,400]` | ✓ |
| property.key.time | 0.5 | `thisComp.layer("Anim").position.key(2).time` | `1` | 同左 | `1` | ✓ |
| property.key.index | 0.5 | `thisComp.layer("Anim").position.key(3).index` | `3` | 同左 | `3` | ✓ |
| property.key.zero | 0.5 | `thisComp.layer("Anim").position.key(0)` | `ERR: This property has no keyframe number 0` | `ERR: Bad method arguments: This property has no keyframe number 0` | `ERR: This property has no keyframe number 0` | ✓ |
| property.key.beyond | 0.5 | `thisComp.layer("Anim").position.key(4)` | `ERR: This property has no keyframe number 4` | `ERR: Bad method arguments: This property has no keyframe number 4` | `ERR: This property has no keyframe number 4` | ✓ |
| property.key.name | 0.5 | `thisComp.layer("Anim").position.key("m1")` | `ERR: couldn’t turn result into numeric value` | `ERR: invalid numeric result (divide by zero?)` | `ERR: couldn’t turn result into numeric value` | ✓ |
| property.nearestKey | 0.5 | `thisComp.layer("Anim").position.nearestKey(0.6).index` | `2` | 同左 | `2` | ✓ |
| property.nearestKey.tie | 0.5 | `thisComp.layer("Anim").position.nearestKey(0.5).index` | `1` | 同左 | `1` | ✓ |
| property.nearestKey.none | 0.5 | `thisComp.layer("Anim").opacity.nearestKey(0)` | `ERR: This property has no keyframes` | `ERR: Bad method arguments: This property has no keyframes` | `ERR: This property has no keyframes` | ✓ |
| property.name | 0.5 | `thisComp.layer("Anim").position.name` | `"Position"` | 同左 | `"Position"` | ✓ |
| property.active | 0.5 | `thisComp.layer("Anim").position.active` | `true` | 同左 | `true` | ✓ |
| property.enabled | 0.5 | `thisComp.layer("Anim").position.enabled` | `true` | 同左 | `true` | ✓ |
| property.propertyGroup | 0.5 | `thisComp.layer("Anim").position.propertyGroup(1).name` | `"Transform"` | 同左 | `"Transform"` | ✓ |
| property.propertyGroup.2 | 0.5 | `thisComp.layer("Anim").position.propertyGroup(2).name` | `"Anim"` | 同左 | `"Anim"` | ✓ |
| property.propertyGroup.default | 0.5 | `thisComp.layer("Anim").position.propertyGroup().name` | `"Transform"` | 同左 | `"Transform"` | ✓ |
| property.propertyIndex | 0.5 | `thisComp.layer("Anim").rotation.propertyIndex` | `10` | 同左 | `10` | ✓ |
| property.propertyIndex.position | 0.5 | `thisComp.layer("Anim").position.propertyIndex` | `2` | 同左 | `2` | ✓ |
| property.smooth | 0.5 | `thisComp.layer("Anim").rotation.smooth()` | `45` | 同左 | `45` | ✓ |
| property.smooth.corner | 0.5 | `thisComp.layer("Anim").rotation.smooth(0.2,5,1)` | `85.95` | 同左 | `85.95` | ✓ |
| property.smooth.samples1 | 0.5 | `thisComp.layer("Anim").rotation.smooth(0.2,1,1)` | `90` | 同左 | `90` | ✓ |
| property.wiggle.zero | 0.5 | `thisComp.layer("Anim").rotation.wiggle(1,0)` | `45` | 同左 | `45` | ✓ |
| property.wiggle.dims | 0.5 | `thisComp.layer("Anim").position.wiggle(1,10).length` | `2` | 同左 | `2` | ✓ |
| property.temporalWiggle.zero | 0.5 | `thisComp.layer("Anim").rotation.temporalWiggle(1,0)` | `45` | 同左 | `45` | ✓ |

### loop

| 用例 | 时间 | 表达式 | AE（JavaScript） | AE（旧版 ExtendScript） | BAE | 结果 |
|---|---|---|---|---|---|---|
| loop.out.cycle | 2.5 | `thisComp.layer("Anim").rotation.loopOut("cycle")` | `45` | 同左 | `45` | ✓ |
| loop.out.default | 2.5 | `thisComp.layer("Anim").rotation.loopOut()` | `45` | 同左 | `45` | ✓ |
| loop.out.pingpong | 2.5 | `thisComp.layer("Anim").rotation.loopOut("pingpong")` | `67.5` | 同左 | `67.5` | ✓ |
| loop.out.offset | 2.5 | `thisComp.layer("Anim").rotation.loopOut("offset")` | `90` | 同左 | `90` | ✓ |
| loop.out.continue | 2.5 | `thisComp.layer("Anim").rotation.loopOut("continue")` | `22.5` | 同左 | `22.5` | ✓ |
| loop.out.cycle.n1 | 2.5 | `thisComp.layer("Anim").rotation.loopOut("cycle",1)` | `67.5` | 同左 | `67.5` | ✓ |
| loop.out.cycle.far | 7.25 | `thisComp.layer("Anim").rotation.loopOut("cycle")` | `78.75` | 同左 | `78.75` | ✓ |
| loop.out.pingpong.far | 7.25 | `thisComp.layer("Anim").rotation.loopOut("pingpong")` | `67.5` | 同左 | `67.5` | ✓ |
| loop.out.inside | 0.5 | `thisComp.layer("Anim").rotation.loopOut("cycle")` | `45` | 同左 | `45` | ✓ |
| loop.out.vector | 2.5 | `thisComp.layer("Anim").position.loopOut("cycle")` | `[200.001555,300.001555]` | 同左 | `[200,300]` | ✓ |
| loop.out.offset.vector | 2.5 | `thisComp.layer("Anim").position.loopOut("offset")` | `[600.001555,300.001555]` | 同左 | `[600,300]` | ✓ |
| loop.out.nokeys | 2.5 | `thisComp.layer("Anim").opacity.loopOut("cycle")` | `ERR: This property has no keyframes` | `ERR: Bad method arguments: This property has no keyframes` | `ERR: This property has no keyframes` | ✓ |
| loop.out.bad | 2.5 | `thisComp.layer("Anim").rotation.loopOut("bogus")` | `ERR: bogus is not a legal value for argument 1 to loopOut` | `ERR: Bad argument: bogus is not a legal value for argument 1 to loopOut` | `ERR: bogus is not a legal value for argument 1 to loopOut` | ✓ |
| loop.out.case | 2.5 | `thisComp.layer("Anim").rotation.loopOut("Cycle")` | `45` | 同左 | `45` | ✓ |
| loop.out.n.big | 2.5 | `thisComp.layer("Anim").rotation.loopOut("cycle",5)` | `45` | 同左 | `45` | ✓ |
| loop.in.cycle | -0.5 | `thisComp.layer("Anim").rotation.loopIn("cycle")` | `67.5` | 同左 | `67.5` | ✓ |
| loop.in.pingpong | -0.5 | `thisComp.layer("Anim").rotation.loopIn("pingpong")` | `45` | 同左 | `45` | ✓ |
| loop.in.offset | -0.5 | `thisComp.layer("Anim").rotation.loopIn("offset")` | `22.5` | 同左 | `22.5` | ✓ |
| loop.in.continue | -0.5 | `thisComp.layer("Anim").rotation.loopIn("continue")` | `-45` | 同左 | `-45` | ✓ |
| loop.in.n1 | -0.25 | `thisComp.layer("Anim").rotation.loopIn("cycle",1)` | `67.5` | 同左 | `67.5` | ✓ |
| loop.outDuration | 2.5 | `thisComp.layer("Anim").rotation.loopOutDuration("cycle",1)` | `67.5` | 同左 | `67.5` | ✓ |
| loop.outDuration.zero | 2.5 | `thisComp.layer("Anim").rotation.loopOutDuration("cycle",0)` | `45` | 同左 | `45` | ✓ |
| loop.outDuration.long | 2.5 | `thisComp.layer("Anim").rotation.loopOutDuration("cycle",5)` | `0` | 同左 | `0` | ✓ |
| loop.inDuration | -0.25 | `thisComp.layer("Anim").rotation.loopInDuration("cycle",1)` | `67.5` | 同左 | `67.5` | ✓ |

### marker

| 用例 | 时间 | 表达式 | AE（JavaScript） | AE（旧版 ExtendScript） | BAE | 结果 |
|---|---|---|---|---|---|---|
| marker.key.duration | 0.5 | `thisComp.layer("Anim").marker.key(2).duration` | `0.5` | 同左 | `0.5` | ✓ |
| marker.key.comment | 0.5 | `thisComp.layer("Anim").marker.key(2).comment` | `"m2"` | 同左 | `"m2"` | ✓ |
| marker.key.time | 0.5 | `thisComp.layer("Anim").marker.key(2).time` | `1.5` | 同左 | `1.5` | ✓ |
| marker.key.chapter | 0.5 | `thisComp.layer("Anim").marker.key(2).chapter` | `""` | 同左 | `""` | ✓ |
| marker.key.url | 0.5 | `thisComp.layer("Anim").marker.key(2).url` | `""` | 同左 | `""` | ✓ |
| marker.key.frameTarget | 0.5 | `thisComp.layer("Anim").marker.key(2).frameTarget` | `""` | 同左 | `""` | ✓ |
| marker.key.eventCuePoint | 0.5 | `thisComp.layer("Anim").marker.key(2).eventCuePoint` | `true` | 同左 | `true` | ✓ |
| marker.key.cuePointName | 0.5 | `thisComp.layer("Anim").marker.key(2).cuePointName` | `""` | 同左 | `""` | ✓ |
| marker.key.parameters | 0.5 | `thisComp.layer("Anim").marker.key(2).parameters` | `<object>` | 同左 | `<object>` | ✓ |
| marker.key.protectedRegion | 0.5 | `thisComp.layer("Anim").marker.key(2).protectedRegion` | `false` | 同左 | `false` | ✓ |
| marker.key.byName | 0.5 | `thisComp.layer("Anim").marker.key("m1").time` | `0.5` | 同左 | `0.5` | ✓ |
| marker.key.missing | 0.5 | `thisComp.layer("Anim").marker.key("nope")` | `ERR: No marker named 'nope'` | `ERR: Bad method arguments: No marker named 'nope'` | `ERR: No marker named 'nope'` | ✓ |
| marker.nearestKey | 0.5 | `thisComp.layer("Anim").marker.nearestKey(1.4).comment` | `"m2"` | 同左 | `"m2"` | ✓ |
| marker.key.index | 0.5 | `thisComp.layer("Anim").marker.key("m2").index` | `2` | 同左 | `2` | ✓ |
| marker.key.value | 0.5 | `thisComp.layer("Anim").marker.key(1).value` | `<object>` | `<object Marker>` | `"m1"` | ≈ AE 的标记是内部对象（Object.keys 只有 className），BAE 是普通对象；文档列出的属性一致。 |
| marker.key.keys | 0.5 | `Object.keys(thisComp.layer("Anim").marker.key(1))` | `["className"]` | `ERR: Function Object.keys is undefined` | `["time","index","duration","comment","value","chapter","url","frameTarget","eventCuePoint","cuePointName","parameters","protectedRegion"]` | ≈ AE 的标记是内部对象（Object.keys 只有 className），BAE 是普通对象；文档列出的属性一致。 |
| marker.key.value.keys | 0.5 | `Object.keys(thisComp.layer("Anim").marker.key(1).value)` | `["className"]` | `ERR: Function Object.keys is undefined` | `["0","1"]` | ≈ AE 的标记是内部对象（Object.keys 只有 className），BAE 是普通对象；文档列出的属性一致。 |
| marker.key.eventCuePoint.comp | 0.5 | `thisComp.marker.key(1).eventCuePoint` | `true` | 同左 | `true` | ✓ |

### effect

| 用例 | 时间 | 表达式 | AE（JavaScript） | AE（旧版 ExtendScript） | BAE | 结果 |
|---|---|---|---|---|---|---|
| effect.slider | 0.5 | `thisComp.layer("Anim").effect("Slider Control")("Slider")` | `<function>` | `<object Slider>` | `<object Slider>` | ≈ AE 的属性对象是函数（typeof 为 function），BAE 的是对象；成员和调用写法相同。 |
| effect.slider.value | 0.5 | `thisComp.layer("Anim").effect("Slider Control")("Slider").value` | `42` | 同左 | `42` | ✓ |
| effect.index | 0.5 | `thisComp.layer("Anim").effect(1).name` | `"Slider Control"` | 同左 | `"Slider Control"` | ✓ |
| effect.active | 0.5 | `thisComp.layer("Anim").effect("Slider Control").active` | `true` | 同左 | `true` | ✓ |
| effect.param.index | 0.5 | `thisComp.layer("Anim").effect("Slider Control").param(1)` | `<function>` | `<object Slider>` | `<object Slider>` | ≈ AE 的属性对象是函数（typeof 为 function），BAE 的是对象；成员和调用写法相同。 |
| effect.param.name | 0.5 | `thisComp.layer("Anim").effect("Slider Control").param("Slider")` | `<function>` | `<object Slider>` | `<object Slider>` | ≈ AE 的属性对象是函数（typeof 为 function），BAE 的是对象；成员和调用写法相同。 |
| effect.name | 0.5 | `thisComp.layer("Anim").effect("Point Control").name` | `"Point Control"` | 同左 | `"Point Control"` | ✓ |
| effect.point | 0.5 | `thisComp.layer("Anim").effect("Point Control")("Point")` | `<function>` | `<object Point>` | `<object Point>` | ≈ AE 的属性对象是函数（typeof 为 function），BAE 的是对象；成员和调用写法相同。 |
| effect.color | 0.5 | `thisComp.layer("Anim").effect("Color Control")("Color")` | `<function>` | `<object Color>` | `<object Color>` | ≈ AE 的属性对象是函数（typeof 为 function），BAE 的是对象；成员和调用写法相同。 |
| effect.checkbox | 0.5 | `thisComp.layer("Anim").effect("Checkbox Control")("Checkbox")` | `<function>` | `<object Checkbox>` | `<object Checkbox>` | ≈ AE 的属性对象是函数（typeof 为 function），BAE 的是对象；成员和调用写法相同。 |
| effect.angle | 0.5 | `thisComp.layer("Anim").effect("Angle Control")("Angle")` | `<function>` | `<object Angle>` | `<object Angle>` | ≈ AE 的属性对象是函数（typeof 为 function），BAE 的是对象；成员和调用写法相同。 |
| effect.missing | 0.5 | `thisComp.layer("Anim").effect("Nope")` | `ERR: effect named ‘Nope’ is missing or does not exist. It may have been renamed, moved, deleted, or the name may have been mistyped` | 同左 | `ERR: effect named ‘Nope’ is missing or does not exist. It may have been renamed, moved, deleted, or the name may have been mistyped` | ✓ |
| effect.beyond | 0.5 | `thisComp.layer("Anim").effect(9)` | `ERR: effect() index out of range` | `ERR: Bad argument: effect() index out of range` | `ERR: effect() index out of range` | ✓ |
| effect.param.missing | 0.5 | `thisComp.layer("Anim").effect("Slider Control")("Nope")` | `ERR: property or method named ‘Nope’ in Class ‘Group’ is missing or does not exist. It may have been renamed, moved, deleted, or the name may have been mistyped` | `ERR: property or method named ‘Nope’ in Class ‘Effect’ is missing or does not exist. It may have been renamed, moved, deleted, or the name may have been mistyped` | `ERR: property or method named ‘Nope’ in Class ‘Group’ is missing or does not exist. It may have been renamed, moved, deleted, or the name may have been mistyped` | ✓ |
| effect.blur.param | 0.5 | `thisComp.layer("Anim").effect("Gaussian Blur")("Blurriness")` | `<function>` | `<object Blurriness>` | `<object Blurriness>` | ≈ AE 的属性对象是函数（typeof 为 function），BAE 的是对象；成员和调用写法相同。 |
| effect.blur.value | 0.5 | `thisComp.layer("Anim").effect("Gaussian Blur")("Blurriness").value` | `5` | 同左 | `5` | ✓ |
| effect.blur.index | 0.5 | `thisComp.layer("Anim").effect("Gaussian Blur")(1).name` | `"Blurriness"` | 同左 | `"Blurriness"` | ✓ |
| effect.blur.second | 0.5 | `thisComp.layer("Anim").effect("Gaussian Blur")(2).name` | `"Blur Dimensions"` | 同左 | `"Blur Dimensions"` | ✓ |
| effect.blur.matchName | 0.5 | `thisComp.layer("Anim").effect("Gaussian Blur")("ADBE Gaussian Blur 2-0001").value` | `5` | 同左 | `5` | ✓ |
| effect.blur.numProperties | 0.5 | `thisComp.layer("Anim").effect("Gaussian Blur").numProperties` | `5` | 同左 | `5` | ✓ |
| effect.blur.dimensions | 0.5 | `thisComp.layer("Anim").effect("Gaussian Blur")("Blur Dimensions").value` | `1` | 同左 | `1` | ✓ |
| effect.matchName | 0.5 | `thisComp.layer("Anim").effect("ADBE Slider Control")(1)` | `<function>` | `<object Slider>` | `<object Slider>` | ≈ AE 的属性对象是函数（typeof 为 function），BAE 的是对象；成员和调用写法相同。 |
| effect.slider.name | 0.5 | `thisComp.layer("Anim").effect("Slider Control")("Slider").name` | `"Slider"` | 同左 | `"Slider"` | ✓ |
| effect.point.name | 0.5 | `thisComp.layer("Anim").effect("Point Control")(1).name` | `"Point"` | 同左 | `"Point"` | ✓ |
| effect.param.propertyIndex | 0.5 | `thisComp.layer("Anim").effect("Slider Control")("Slider").propertyIndex` | `1` | 同左 | `1` | ✓ |
| effect.param.propertyGroup | 0.5 | `thisComp.layer("Anim").effect("Slider Control")("Slider").propertyGroup(1).name` | `"Slider Control"` | 同左 | `"Slider Control"` | ✓ |
| effect.numProperties | 0.5 | `thisComp.layer("Anim").effect("Slider Control").numProperties` | `3` | 同左 | `3` | ✓ |
| effect.propertyIndex | 0.5 | `thisComp.layer("Anim").effect("Point Control").propertyIndex` | `2` | 同左 | `2` | ✓ |
| effect.toString.param | 0.5 | `String(thisComp.layer("Anim").effect("Slider Control")("Slider"))` | `"42"` | `"[object Property]"` | `"42"` | ✓ |

### mask

| 用例 | 时间 | 表达式 | AE（JavaScript） | AE（旧版 ExtendScript） | BAE | 结果 |
|---|---|---|---|---|---|---|
| mask.name | 0.5 | `thisComp.layer("Anim").mask("Mask 1").name` | `"Mask 1"` | 同左 | `"Mask 1"` | ✓ |
| mask.index | 0.5 | `thisComp.layer("Anim").mask(1).name` | `"Mask 1"` | 同左 | `"Mask 1"` | ✓ |
| mask.opacity | 0.5 | `thisComp.layer("Anim").mask(1).maskOpacity` | `<function>` | `<object Mask Opacity>` | `<object Mask Opacity>` | ≈ AE 的属性对象是函数（typeof 为 function），BAE 的是对象；成员和调用写法相同。 |
| mask.feather | 0.5 | `thisComp.layer("Anim").mask(1).maskFeather` | `<function>` | `<object Mask Feather>` | `<object Mask Feather>` | ≈ AE 的属性对象是函数（typeof 为 function），BAE 的是对象；成员和调用写法相同。 |
| mask.expansion | 0.5 | `thisComp.layer("Anim").mask(1).maskExpansion` | `<function>` | `<object Mask Expansion>` | `<object Mask Expansion>` | ≈ AE 的属性对象是函数（typeof 为 function），BAE 的是对象；成员和调用写法相同。 |
| mask.invert | 0.5 | `thisComp.layer("Anim").mask(1).invert` | `false` | 同左 | `false` | ✓ |
| mask.missing | 0.5 | `thisComp.layer("Anim").mask("Nope")` | `ERR: mask named ‘Nope’ is missing or does not exist. It may have been renamed, moved, deleted, or the name may have been mistyped` | 同左 | `ERR: mask named ‘Nope’ is missing or does not exist. It may have been renamed, moved, deleted, or the name may have been mistyped` | ✓ |
| mask.propertyIndex | 0.5 | `thisComp.layer("Anim").mask(1).propertyIndex` | `1` | 同左 | `1` | ✓ |
| mask.maskPath.name | 0.5 | `thisComp.layer("Anim").mask(1).maskPath.name` | `"Mask Path"` | 同左 | `"Mask Path"` | ✓ |
| mask.call.missing | 0.5 | `thisComp.layer("Anim").mask(1)("Nope")` | `ERR: property or method named ‘Nope’ in Class ‘Group’ is missing or does not exist. It may have been renamed, moved, deleted, or the name may have been mistyped` | `ERR: property or method named ‘Nope’ in Class ‘Mask’ is missing or does not exist. It may have been renamed, moved, deleted, or the name may have been mistyped` | `ERR: property or method named ‘Nope’ in Class ‘Group’ is missing or does not exist. It may have been renamed, moved, deleted, or the name may have been mistyped` | ✓ |

### path

| 用例 | 时间 | 表达式 | AE（JavaScript） | AE（旧版 ExtendScript） | BAE | 结果 |
|---|---|---|---|---|---|---|
| path.points | 0.5 | `thisComp.layer("Anim").mask(1).maskPath.points()` | `[[0,0],[100,0],[100,50],[0,50]]` | 同左 | `[[0,0],[100,0],[100,50],[0,50]]` | ✓ |
| path.inTangents | 0.5 | `thisComp.layer("Anim").mask(1).maskPath.inTangents()` | `[[0,0],[0,0],[0,0],[0,0]]` | 同左 | `[[0,0],[0,0],[0,0],[0,0]]` | ✓ |
| path.outTangents | 0.5 | `thisComp.layer("Anim").mask(1).maskPath.outTangents()` | `[[0,0],[0,0],[0,0],[0,0]]` | 同左 | `[[0,0],[0,0],[0,0],[0,0]]` | ✓ |
| path.isClosed | 0.5 | `thisComp.layer("Anim").mask(1).maskPath.isClosed()` | `true` | 同左 | `true` | ✓ |
| path.pointOnPath | 0.5 | `thisComp.layer("Anim").mask(1).maskPath.pointOnPath(0.5)` | `[100,50]` | 同左 | `[100,50]` | ✓ |
| path.pointOnPath.quarter | 0.5 | `thisComp.layer("Anim").mask(1).maskPath.pointOnPath(0.25)` | `[75.002246,0]` | 同左 | `[75,0]` | ✓ |
| path.pointOnPath.default | 0.5 | `thisComp.layer("Anim").mask(1).maskPath.pointOnPath()` | `[100,50]` | 同左 | `[100,50]` | ✓ |
| path.pointOnPath.over | 0.5 | `thisComp.layer("Anim").mask(1).maskPath.pointOnPath(1.5)` | `[0,0]` | 同左 | `[0,0]` | ✓ |
| path.tangentOnPath | 0.5 | `thisComp.layer("Anim").mask(1).maskPath.tangentOnPath(0.25)` | `[1,0]` | 同左 | `[1,0]` | ✓ |
| path.normalOnPath | 0.5 | `thisComp.layer("Anim").mask(1).maskPath.normalOnPath(0.25)` | `[0,1]` | 同左 | `[0,1]` | ✓ |
| path.createPath | 0.5 | `thisComp.layer("Anim").mask(1).maskPath.createPath([[0,0],[10,0],[10,10]],[],[],false)` | `<object>` | 同左 | `<object>` | ✓ |
| path.value | 0.5 | `thisComp.layer("Anim").mask(1).maskPath.value` | `<object>` | 同左 | `<object>` | ✓ |

### camera

| 用例 | 时间 | 表达式 | AE（JavaScript） | AE（旧版 ExtendScript） | BAE | 结果 |
|---|---|---|---|---|---|---|
| camera.pointOfInterest | 0.5 | `thisComp.layer("Cam").transform.pointOfInterest` | `<function>` | `<object Point of Interest>` | `<object Point of Interest>` | ≈ AE 的属性对象是函数（typeof 为 function），BAE 的是对象；成员和调用写法相同。 |
| camera.position | 0.5 | `thisComp.layer("Cam").transform.position` | `<function>` | `<object Position>` | `<object Position>` | ≈ AE 的属性对象是函数（typeof 为 function），BAE 的是对象；成员和调用写法相同。 |
| camera.orientation | 0.5 | `thisComp.layer("Cam").transform.orientation` | `<function>` | `<object Orientation>` | `<object Orientation>` | ≈ AE 的属性对象是函数（typeof 为 function），BAE 的是对象；成员和调用写法相同。 |
| camera.zoom | 0.5 | `thisComp.layer("Cam").cameraOption.zoom` | `<function>` | `<object Zoom>` | `<object Zoom>` | ≈ AE 的属性对象是函数（typeof 为 function），BAE 的是对象；成员和调用写法相同。 |
| camera.depthOfField | 0.5 | `thisComp.layer("Cam").cameraOption.depthOfField` | `<function>` | `<object Depth of Field>` | `<object Depth Of Field>` | ≈ AE 的属性对象是函数（typeof 为 function），BAE 的是对象；成员和调用写法相同。 |
| camera.focusDistance | 0.5 | `thisComp.layer("Cam").cameraOption.focusDistance` | `<function>` | `<object Focus Distance>` | `<object Focus Distance>` | ≈ AE 的属性对象是函数（typeof 为 function），BAE 的是对象；成员和调用写法相同。 |
| camera.aperture | 0.5 | `thisComp.layer("Cam").cameraOption.aperture` | `<function>` | `<object Aperture>` | `<object Aperture>` | ≈ AE 的属性对象是函数（typeof 为 function），BAE 的是对象；成员和调用写法相同。 |
| camera.blurLevel | 0.5 | `thisComp.layer("Cam").cameraOption.blurLevel` | `<function>` | `<object Blur Level>` | `<object Blur Level>` | ≈ AE 的属性对象是函数（typeof 为 function），BAE 的是对象；成员和调用写法相同。 |
| camera.irisShape | 0.5 | `thisComp.layer("Cam").cameraOption.irisShape` | `<function>` | `<object Iris Shape>` | `<object Iris Shape>` | ≈ AE 的属性对象是函数（typeof 为 function），BAE 的是对象；成员和调用写法相同。 |
| camera.irisRotation | 0.5 | `thisComp.layer("Cam").cameraOption.irisRotation` | `<function>` | `<object Iris Rotation>` | `<object Iris Rotation>` | ≈ AE 的属性对象是函数（typeof 为 function），BAE 的是对象；成员和调用写法相同。 |
| camera.irisRoundness | 0.5 | `thisComp.layer("Cam").cameraOption.irisRoundness` | `<function>` | `<object Iris Roundness>` | `<object Iris Roundness>` | ≈ AE 的属性对象是函数（typeof 为 function），BAE 的是对象；成员和调用写法相同。 |
| camera.irisAspectRatio | 0.5 | `thisComp.layer("Cam").cameraOption.irisAspectRatio` | `<function>` | `<object Iris Aspect Ratio>` | `<object Iris Aspect Ratio>` | ≈ AE 的属性对象是函数（typeof 为 function），BAE 的是对象；成员和调用写法相同。 |
| camera.irisDiffractionFringe | 0.5 | `thisComp.layer("Cam").cameraOption.irisDiffractionFringe` | `<function>` | `<object Iris Diffraction Fringe>` | `<object Iris Diffraction Fringe>` | ≈ AE 的属性对象是函数（typeof 为 function），BAE 的是对象；成员和调用写法相同。 |
| camera.highlightGain | 0.5 | `thisComp.layer("Cam").cameraOption.highlightGain` | `<function>` | `<object Highlight Gain>` | `<object Highlight Gain>` | ≈ AE 的属性对象是函数（typeof 为 function），BAE 的是对象；成员和调用写法相同。 |
| camera.highlightThreshold | 0.5 | `thisComp.layer("Cam").cameraOption.highlightThreshold` | `<function>` | `<object Highlight Threshold>` | `<object Highlight Threshold>` | ≈ AE 的属性对象是函数（typeof 为 function），BAE 的是对象；成员和调用写法相同。 |
| camera.highlightSaturation | 0.5 | `thisComp.layer("Cam").cameraOption.highlightSaturation` | `<function>` | `<object Highlight Saturation>` | `<object Highlight Saturation>` | ≈ AE 的属性对象是函数（typeof 为 function），BAE 的是对象；成员和调用写法相同。 |
| camera.active | 0.5 | `thisComp.layer("Cam").active` | `true` | 同左 | `true` | ✓ |
| camera.toComp | 0.5 | `thisComp.layer("Cam").toComp([0,0,0])` | `[0,0,-1]` | 同左 | `[0,0,-1]` | ✓ |
| camera.toComp.front | 0.5 | `thisComp.layer("Cam").toComp([0,0,100])` | `[960,540,792]` | 同左 | `[960,540,792]` | ✓ |
| camera.toWorld | 0.5 | `thisComp.layer("Cam").toWorld([0,0,100])` | `[960,540,-900]` | 同左 | `[960,540,-900]` | ✓ |

### light

| 用例 | 时间 | 表达式 | AE（JavaScript） | AE（旧版 ExtendScript） | BAE | 结果 |
|---|---|---|---|---|---|---|
| light.pointOfInterest | 0.5 | `thisComp.layer("Light 1").transform.pointOfInterest` | `<function>` | `<object Point of Interest>` | `<object Point of Interest>` | ≈ AE 的属性对象是函数（typeof 为 function），BAE 的是对象；成员和调用写法相同。 |
| light.intensity | 0.5 | `thisComp.layer("Light 1").lightOption.intensity` | `<function>` | `<object Intensity>` | `<object Intensity>` | ≈ AE 的属性对象是函数（typeof 为 function），BAE 的是对象；成员和调用写法相同。 |
| light.color | 0.5 | `thisComp.layer("Light 1").lightOption.color` | `<function>` | `<object Color>` | `<object Color>` | ≈ AE 的属性对象是函数（typeof 为 function），BAE 的是对象；成员和调用写法相同。 |
| light.coneAngle | 0.5 | `thisComp.layer("Light 1").lightOption.coneAngle` | `<function>` | `<object Cone Angle>` | `<object Cone Angle>` | ≈ AE 的属性对象是函数（typeof 为 function），BAE 的是对象；成员和调用写法相同。 |
| light.coneFeather | 0.5 | `thisComp.layer("Light 1").lightOption.coneFeather` | `<function>` | `<object Cone Feather>` | `<object Cone Feather>` | ≈ AE 的属性对象是函数（typeof 为 function），BAE 的是对象；成员和调用写法相同。 |
| light.shadowDarkness | 0.5 | `thisComp.layer("Light 1").lightOption.shadowDarkness` | `<function>` | `<object Shadow Darkness>` | `<object Shadow Darkness>` | ≈ AE 的属性对象是函数（typeof 为 function），BAE 的是对象；成员和调用写法相同。 |
| light.shadowDiffusion | 0.5 | `thisComp.layer("Light 1").lightOption.shadowDiffusion` | `<function>` | `<object Shadow Diffusion>` | `<object Shadow Diffusion>` | ≈ AE 的属性对象是函数（typeof 为 function），BAE 的是对象；成员和调用写法相同。 |
| light.toComp | 0.5 | `thisComp.layer("Light 1").toComp([0,0,0])` | `[1120,380,798.4]` | 同左 | `[1120,380,798.4]` | ✓ |
| light.toComp.behind | 0.5 | `thisComp.layer("Light 1").toComp([0,0,-600])` | `[-1268.512517,2768.512517,810.342563]` | 同左 | `[-1268.512517,2768.512517,810.342563]` | ✓ |
| light.fromComp.roundtrip | 0.5 | `thisComp.layer("Light 1").fromComp(thisComp.layer("Light 1").toComp([10,20,30]))` | `[10,20,30]` | 同左 | `[10,20,30]` | ✓ |
| light.fromComp.2 | 0.5 | `thisComp.layer("Light 1").fromComp([960,540])` | `[-195.920019,188.524126,-441.672956]` | 同左 | `[-195.920019,188.524126,-441.672956]` | ✓ |
| light.fromComp.3 | 0.5 | `thisComp.layer("Light 1").fromComp([960,540,790])` | `[-180.426844,173.615812,-365.65517]` | 同左 | `[-180.426844,173.615812,-365.65517]` | ✓ |
| light.toWorld | 0.5 | `thisComp.layer("Light 1").toWorld([0,0,100])` | `[1040.754991,459.245009,-403.774955]` | 同左 | `[1040.754991,459.245009,-403.774955]` | ✓ |

### project

| 用例 | 时间 | 表达式 | AE（JavaScript） | AE（旧版 ExtendScript） | BAE | 结果 |
|---|---|---|---|---|---|---|
| project.fullPath | 0.5 | `thisProject.fullPath` | `""` | 同左 | `""` | ✓ |
| project.bitsPerChannel | 0.5 | `thisProject.bitsPerChannel` | `8` | 同左 | `8` | ✓ |
| project.linearBlending | 0.5 | `thisProject.linearBlending` | `false` | 同左 | `false` | ✓ |

### text

| 用例 | 时间 | 表达式 | AE（JavaScript） | AE（旧版 ExtendScript） | BAE | 结果 |
|---|---|---|---|---|---|---|
| text.sourceText | 0.5 | `thisComp.layer("Txt").text.sourceText` | `<function>` | `<object Source Text>` | `String("Hello World")` | ≈ AE 的属性对象是函数（typeof 为 function），BAE 的是对象；成员和调用写法相同。 |
| text.sourceText.value | 0.5 | `thisComp.layer("Txt").text.sourceText.value` | `"Hello World"` | 同左 | `"Hello World"` | ✓ |
| text.sourceText.length | 0.5 | `thisComp.layer("Txt").text.sourceText.length` | `11` | 同左 | `11` | ✓ |
| text.animator.group | 0.5 | `thisComp.layer("Kinetic").text.animator("A1")` | `<function>` | `<object A1>` | `<object A1>` | ≈ AE 的属性对象是函数（typeof 为 function），BAE 的是对象；成员和调用写法相同。 |
| text.animator.name | 0.5 | `thisComp.layer("Kinetic").text.animator("A1").name` | `"A1"` | 同左 | `"A1"` | ✓ |
| text.animator.byIndex | 0.5 | `thisComp.layer("Kinetic").text.animator(2).name` | `"A2"` | 同左 | `"A2"` | ✓ |
| text.animator.propertyIndex | 0.5 | `thisComp.layer("Kinetic").text.animator("A2").propertyIndex` | `2` | 同左 | `2` | ✓ |
| text.animator.missing | 0.5 | `thisComp.layer("Kinetic").text.animator("Nope")` | `ERR: property or method named ‘Nope’ in Class ‘Group’ is missing or does not exist. It may have been renamed, moved, deleted, or the name may have been mistyped` | 同左 | `ERR: property or method named ‘Nope’ in Class ‘Group’ is missing or does not exist. It may have been renamed, moved, deleted, or the name may have been mistyped` | ✓ |
| text.animator.outOfRange | 0.5 | `thisComp.layer("Kinetic").text.animator(5)` | `ERR: index out of range` | `ERR: Bad argument: index out of range` | `ERR: index out of range` | ✓ |
| text.animator.none | 0.5 | `thisComp.layer("Txt").text.animator(1)` | `ERR: index out of range` | `ERR: Bad argument: index out of range` | `ERR: index out of range` | ✓ |
| text.animator.property | 0.5 | `thisComp.layer("Kinetic").text.animator("A1").property` | `<function>` | `<object Properties>` | `<function>` | ✓ |
| text.animator.anchorPoint | 0.5 | `thisComp.layer("Kinetic").text.animator("A1").property.anchorPoint.value` | `[1,2]` | 同左 | `[1,2]` | ✓ |
| text.animator.position | 0.5 | `thisComp.layer("Kinetic").text.animator("A1").property.position.value` | `[10,20]` | 同左 | `[10,20]` | ✓ |
| text.animator.scale | 0.5 | `thisComp.layer("Kinetic").text.animator("A1").property.scale.value` | `[120,80]` | 同左 | `[120,80]` | ✓ |
| text.animator.skew | 0.5 | `thisComp.layer("Kinetic").text.animator("A1").property.skew.value` | `10` | 同左 | `10` | ✓ |
| text.animator.skewAxis | 0.5 | `thisComp.layer("Kinetic").text.animator("A1").property.skewAxis.value` | `45` | 同左 | `45` | ✓ |
| text.animator.rotation | 0.5 | `thisComp.layer("Kinetic").text.animator("A1").property.rotation.value` | `30` | 同左 | `30` | ✓ |
| text.animator.zRotation | 0.5 | `thisComp.layer("Kinetic").text.animator("A1").property.zRotation.value` | `30` | 同左 | `30` | ✓ |
| text.animator.opacity | 0.5 | `thisComp.layer("Kinetic").text.animator("A1").property.opacity.value` | `50` | 同左 | `50` | ✓ |
| text.animator.fillColor | 0.5 | `thisComp.layer("Kinetic").text.animator("A1").property.fillColor.value` | `[0,1,0,1]` | 同左 | `[0,1,0,1]` | ✓ |
| text.animator.fillHue | 0.5 | `thisComp.layer("Kinetic").text.animator("A1").property.fillHue.value` | `90` | 同左 | `90` | ✓ |
| text.animator.strokeWidth | 0.5 | `thisComp.layer("Kinetic").text.animator("A1").property.strokeWidth.value` | `3` | 同左 | `3` | ✓ |
| text.animator.tracking | 0.5 | `thisComp.layer("Kinetic").text.animator("A1").property.tracking` | `undefined` | `ERR: property or method named ‘tracking’ in Class ‘Group’ is missing or does not exist. It may have been renamed, moved, deleted, or the name may have been mistyped` | `undefined` | ✓ |
| text.animator.trackingAmount | 0.5 | `thisComp.layer("Kinetic").text.animator("A1").property.trackingAmount.value` | `5` | 同左 | `5` | ✓ |
| text.animator.lineAnchor | 0.5 | `thisComp.layer("Kinetic").text.animator("A1").property.lineAnchor.value` | `50` | 同左 | `50` | ✓ |
| text.animator.lineSpacing | 0.5 | `thisComp.layer("Kinetic").text.animator("A1").property.lineSpacing.value` | `[4,5]` | 同左 | `[4,5]` | ✓ |
| text.animator.characterOffset | 0.5 | `thisComp.layer("Kinetic").text.animator("A1").property.characterOffset.value` | `2` | 同左 | `2` | ✓ |
| text.animator.blur | 0.5 | `thisComp.layer("Kinetic").text.animator("A1").property.blur.value` | `[6,7]` | 同左 | `[6,7]` | ✓ |
| text.animator.strokeColor | 0.5 | `thisComp.layer("Kinetic").text.animator("A1").property.strokeColor` | `undefined` | `ERR: property or method named ‘strokeColor’ in Class ‘Group’ is missing or does not exist. It may have been renamed, moved, deleted, or the name may have been mistyped` | `undefined` | ✓ |
| text.animator.position.valueAtTime | 0.5 | `thisComp.layer("Kinetic").text.animator("A1").property.position.valueAtTime(0)` | `[10,20]` | 同左 | `[10,20]` | ✓ |
| text.animator.position.index | 0.5 | `thisComp.layer("Kinetic").text.animator("A1").property.position[1]` | `20` | 同左 | `20` | ✓ |
| text.animator.arithmetic | 0.5 | `thisComp.layer("Kinetic").text.animator("A1").property.rotation + 1` | `31` | 同左 | `31` | ✓ |
| text.animator.absent | 0.5 | `thisComp.layer("Kinetic").text.animator("A2").property.position` | `undefined` | `ERR: property or method named ‘position’ in Class ‘Group’ is missing or does not exist. It may have been renamed, moved, deleted, or the name may have been mistyped` | `undefined` | ✓ |
| text.animator.a2opacity | 0.5 | `thisComp.layer("Kinetic").text.animator("A2").property.opacity.value` | `25` | 同左 | `25` | ✓ |
| text.animator.callName | 0.5 | `thisComp.layer("Kinetic").text.animator("A1").property("Position")` | `<function>` | `<object Position>` | `<object Position>` | ≈ AE 的属性对象是函数（typeof 为 function），BAE 的是对象；成员和调用写法相同。 |
| text.animator.callMatch | 0.5 | `thisComp.layer("Kinetic").text.animator("A1").property("ADBE Text Position 3D").value` | `[10,20]` | 同左 | `[10,20]` | ✓ |
| text.selector.group | 0.5 | `thisComp.layer("Kinetic").text.animator("A1").selector("R1")` | `<function>` | `<object R1>` | `<function>` | ✓ |
| text.selector.name | 0.5 | `thisComp.layer("Kinetic").text.animator("A1").selector("R1").name` | `"R1"` | 同左 | `"R1"` | ✓ |
| text.selector.byIndex | 0.5 | `thisComp.layer("Kinetic").text.animator("A1").selector(2).name` | `"W1"` | 同左 | `"W1"` | ✓ |
| text.selector.missing | 0.5 | `thisComp.layer("Kinetic").text.animator("A1").selector("Nope")` | `ERR: property or method named ‘Nope’ in Class ‘Group’ is missing or does not exist. It may have been renamed, moved, deleted, or the name may have been mistyped` | 同左 | `ERR: property or method named ‘Nope’ in Class ‘Group’ is missing or does not exist. It may have been renamed, moved, deleted, or the name may have been mistyped` | ✓ |
| text.selector.start | 0.5 | `thisComp.layer("Kinetic").text.animator("A1").selector("R1").start.value` | `10` | 同左 | `10` | ✓ |
| text.selector.end | 0.5 | `thisComp.layer("Kinetic").text.animator("A1").selector("R1").end.value` | `80` | 同左 | `80` | ✓ |
| text.selector.offset | 0.5 | `thisComp.layer("Kinetic").text.animator("A1").selector("R1").offset.value` | `5` | 同左 | `5` | ✓ |
| text.selector.startValueAtTime | 0.5 | `thisComp.layer("Kinetic").text.animator("A1").selector("R1").start.valueAtTime(0)` | `10` | 同左 | `10` | ✓ |
| text.selector.advanced | 0.5 | `thisComp.layer("Kinetic").text.animator("A1").selector("R1").advanced` | `<function>` | `<object Advanced>` | `<function>` | ✓ |
| text.selector.advanced.units | 0.5 | `thisComp.layer("Kinetic").text.animator("A1").selector("R1").advanced.units.value` | `1` | 同左 | `1` | ✓ |
| text.selector.advanced.basedOn | 0.5 | `thisComp.layer("Kinetic").text.animator("A1").selector("R1").advanced.basedOn.value` | `3` | 同左 | `3` | ✓ |
| text.selector.advanced.mode | 0.5 | `thisComp.layer("Kinetic").text.animator("A1").selector("R1").advanced.mode.value` | `2` | 同左 | `2` | ✓ |
| text.selector.advanced.amount | 0.5 | `thisComp.layer("Kinetic").text.animator("A1").selector("R1").advanced.amount.value` | `70` | 同左 | `70` | ✓ |
| text.selector.advanced.shape | 0.5 | `thisComp.layer("Kinetic").text.animator("A1").selector("R1").advanced.shape.value` | `2` | 同左 | `2` | ✓ |
| text.selector.advanced.smoothness | 0.5 | `thisComp.layer("Kinetic").text.animator("A1").selector("R1").advanced.smoothness` | `undefined` | `ERR: property or method named ‘smoothness’ in Class ‘Group’ is missing or does not exist. It may have been renamed, moved, deleted, or the name may have been mistyped` | `undefined` | ✓ |
| text.selector.advanced.easeHigh | 0.5 | `thisComp.layer("Kinetic").text.animator("A1").selector("R1").advanced.easeHigh.value` | `20` | 同左 | `20` | ✓ |
| text.selector.advanced.easeLow | 0.5 | `thisComp.layer("Kinetic").text.animator("A1").selector("R1").advanced.easeLow.value` | `30` | 同左 | `30` | ✓ |
| text.selector.advanced.randomizeOrder | 0.5 | `thisComp.layer("Kinetic").text.animator("A1").selector("R1").advanced.randomizeOrder.value` | `1` | 同左 | `1` | ✓ |
| text.selector.advanced.randomSeed | 0.5 | `thisComp.layer("Kinetic").text.animator("A1").selector("R1").advanced.randomSeed.value` | `7` | 同左 | `7` | ✓ |
| text.wiggly.mode | 0.5 | `thisComp.layer("Kinetic").text.animator("A1").selector("W1").mode.value` | `1` | 同左 | `1` | ✓ |
| text.wiggly.maxAmount | 0.5 | `thisComp.layer("Kinetic").text.animator("A1").selector("W1").maxAmount.value` | `60` | 同左 | `60` | ✓ |
| text.wiggly.minAmount | 0.5 | `thisComp.layer("Kinetic").text.animator("A1").selector("W1").minAmount.value` | `-40` | 同左 | `-40` | ✓ |
| text.wiggly.basedOn | 0.5 | `thisComp.layer("Kinetic").text.animator("A1").selector("W1").basedOn.value` | `1` | 同左 | `1` | ✓ |
| text.wiggly.wigglesSecond | 0.5 | `thisComp.layer("Kinetic").text.animator("A1").selector("W1").wigglesSecond.value` | `3` | 同左 | `3` | ✓ |
| text.wiggly.wigglesPerSecond | 0.5 | `thisComp.layer("Kinetic").text.animator("A1").selector("W1").wigglesPerSecond` | `undefined` | `ERR: property or method named ‘wigglesPerSecond’ in Class ‘Group’ is missing or does not exist. It may have been renamed, moved, deleted, or the name may have been mistyped` | `undefined` | ✓ |
| text.wiggly.correlation | 0.5 | `thisComp.layer("Kinetic").text.animator("A1").selector("W1").correlation.value` | `25` | 同左 | `25` | ✓ |
| text.wiggly.temporalPhase | 0.5 | `thisComp.layer("Kinetic").text.animator("A1").selector("W1").temporalPhase.value` | `15` | 同左 | `15` | ✓ |
| text.wiggly.spatialPhase | 0.5 | `thisComp.layer("Kinetic").text.animator("A1").selector("W1").spatialPhase.value` | `35` | 同左 | `35` | ✓ |
| text.wiggly.lockDimensions | 0.5 | `thisComp.layer("Kinetic").text.animator("A1").selector("W1").lockDimensions.value` | `1` | 同左 | `1` | ✓ |
| text.wiggly.randomSeed | 0.5 | `thisComp.layer("Kinetic").text.animator("A1").selector("W1").randomSeed.value` | `9` | 同左 | `9` | ✓ |
| text.expressionSelector.amount | 0.5 | `thisComp.layer("Kinetic").text.animator("A1").selector("E1").amount.value` | `[100,100,100]` | 同左 | `[100,100,100]` | ✓ |
| text.expressionSelector.basedOn | 0.5 | `thisComp.layer("Kinetic").text.animator("A1").selector("E1").basedOn.value` | `1` | 同左 | `1` | ✓ |
| text.selector.callStart | 0.5 | `thisComp.layer("Kinetic").text.animator("A1").selector("R1")("Start").value` | `10` | 同左 | `10` | ✓ |
| text.sourceText.string | 0.5 | `thisComp.layer("Txt").text.sourceText + "!"` | `"Hello World!"` | 同左 | `"Hello World!"` | ✓ |
| text.value | 0.5 | `value + "!"` | `"x!"` | 同左 | `"x!"` | ✓ |
| text.style.font | 0.5 | `thisComp.layer("Txt").text.sourceText.style.font` | `"ArialMT"` | `ERR: property or method named ‘style’ in Class ‘TextProperty’ is missing or does not exist. It may have been renamed, moved, deleted, or the name may have been mistyped` | `"ArialMT"` | ✓ |
| text.style.fontSize | 0.5 | `thisComp.layer("Txt").text.sourceText.style.fontSize` | `50` | `ERR: property or method named ‘style’ in Class ‘TextProperty’ is missing or does not exist. It may have been renamed, moved, deleted, or the name may have been mistyped` | `50` | ✓ |
| text.style.fillColor | 0.5 | `thisComp.layer("Txt").text.sourceText.style.fillColor` | `[1,0,0]` | `ERR: property or method named ‘style’ in Class ‘TextProperty’ is missing or does not exist. It may have been renamed, moved, deleted, or the name may have been mistyped` | `[1,0,0]` | ✓ |
| text.style.applyFill | 0.5 | `thisComp.layer("Txt").text.sourceText.style.applyFill` | `true` | `ERR: property or method named ‘style’ in Class ‘TextProperty’ is missing or does not exist. It may have been renamed, moved, deleted, or the name may have been mistyped` | `true` | ✓ |
| text.style.applyStroke | 0.5 | `thisComp.layer("Txt").text.sourceText.style.applyStroke` | `false` | `ERR: property or method named ‘style’ in Class ‘TextProperty’ is missing or does not exist. It may have been renamed, moved, deleted, or the name may have been mistyped` | `false` | ✓ |
| text.style.strokeWidth | 0.5 | `thisComp.layer("Txt").text.sourceText.style.strokeWidth` | `1` | `ERR: property or method named ‘style’ in Class ‘TextProperty’ is missing or does not exist. It may have been renamed, moved, deleted, or the name may have been mistyped` | `1` | ✓ |
| text.style.isFauxBold | 0.5 | `thisComp.layer("Txt").text.sourceText.style.isFauxBold` | `false` | `ERR: property or method named ‘style’ in Class ‘TextProperty’ is missing or does not exist. It may have been renamed, moved, deleted, or the name may have been mistyped` | `false` | ✓ |
| text.style.isFauxItalic | 0.5 | `thisComp.layer("Txt").text.sourceText.style.isFauxItalic` | `false` | `ERR: property or method named ‘style’ in Class ‘TextProperty’ is missing or does not exist. It may have been renamed, moved, deleted, or the name may have been mistyped` | `false` | ✓ |
| text.style.isAllCaps | 0.5 | `thisComp.layer("Txt").text.sourceText.style.isAllCaps` | `false` | `ERR: property or method named ‘style’ in Class ‘TextProperty’ is missing or does not exist. It may have been renamed, moved, deleted, or the name may have been mistyped` | `false` | ✓ |
| text.style.isSmallCaps | 0.5 | `thisComp.layer("Txt").text.sourceText.style.isSmallCaps` | `false` | `ERR: property or method named ‘style’ in Class ‘TextProperty’ is missing or does not exist. It may have been renamed, moved, deleted, or the name may have been mistyped` | `false` | ✓ |
| text.style.tracking | 0.5 | `thisComp.layer("Txt").text.sourceText.style.tracking` | `0` | `ERR: property or method named ‘style’ in Class ‘TextProperty’ is missing or does not exist. It may have been renamed, moved, deleted, or the name may have been mistyped` | `0` | ✓ |
| text.style.autoLeading | 0.5 | `thisComp.layer("Txt").text.sourceText.style.autoLeading` | `true` | `ERR: property or method named ‘style’ in Class ‘TextProperty’ is missing or does not exist. It may have been renamed, moved, deleted, or the name may have been mistyped` | `true` | ✓ |
| text.style.baselineShift | 0.5 | `thisComp.layer("Txt").text.sourceText.style.baselineShift` | `0` | `ERR: property or method named ‘style’ in Class ‘TextProperty’ is missing or does not exist. It may have been renamed, moved, deleted, or the name may have been mistyped` | `0` | ✓ |
| text.getStyleAt | 0.5 | `thisComp.layer("Txt").text.sourceText.getStyleAt(0).fontSize` | `50` | `ERR: Function thisComp.layer().text.sourceText.getStyleAt is undefined` | `50` | ✓ |
| text.getStyleAt.beyond | 0.5 | `thisComp.layer("Txt").text.sourceText.getStyleAt(50).fontSize` | `50` | `ERR: Function thisComp.layer().text.sourceText.getStyleAt is undefined` | `50` | ✓ |
| text.createStyle.fontSize | 0.5 | `thisComp.layer("Txt").text.sourceText.createStyle().fontSize` | `0` | `ERR: Function thisComp.layer().text.sourceText.createStyle is undefined` | `0` | ✓ |
| text.createStyle.font | 0.5 | `thisComp.layer("Txt").text.sourceText.createStyle().font` | `""` | `ERR: Function thisComp.layer().text.sourceText.createStyle is undefined` | `""` | ✓ |
| text.setFontSize | 0.5 | `thisComp.layer("Txt").text.sourceText.style.setFontSize(20).fontSize` | `50` | `ERR: property or method named ‘style’ in Class ‘TextProperty’ is missing or does not exist. It may have been renamed, moved, deleted, or the name may have been mistyped` | `50` | ✓ |
| text.setFillColor | 0.5 | `thisComp.layer("Txt").text.sourceText.style.setFillColor([0,1,0]).fillColor` | `[1,0,0]` | `ERR: property or method named ‘style’ in Class ‘TextProperty’ is missing or does not exist. It may have been renamed, moved, deleted, or the name may have been mistyped` | `[1,0,0]` | ✓ |
| text.setTracking | 0.5 | `thisComp.layer("Txt").text.sourceText.style.setTracking(50).tracking` | `0` | `ERR: property or method named ‘style’ in Class ‘TextProperty’ is missing or does not exist. It may have been renamed, moved, deleted, or the name may have been mistyped` | `0` | ✓ |
| text.setFauxBold | 0.5 | `thisComp.layer("Txt").text.sourceText.style.setFauxBold(true).isFauxBold` | `false` | `ERR: property or method named ‘style’ in Class ‘TextProperty’ is missing or does not exist. It may have been renamed, moved, deleted, or the name may have been mistyped` | `false` | ✓ |
| text.setAllCaps | 0.5 | `thisComp.layer("Txt").text.sourceText.style.setAllCaps(true).isAllCaps` | `false` | `ERR: property or method named ‘style’ in Class ‘TextProperty’ is missing or does not exist. It may have been renamed, moved, deleted, or the name may have been mistyped` | `false` | ✓ |
| text.setText | 0.5 | `thisComp.layer("Txt").text.sourceText.style.setText("abc")` | `<object>` | `ERR: property or method named ‘style’ in Class ‘TextProperty’ is missing or does not exist. It may have been renamed, moved, deleted, or the name may have been mistyped` | `<object>` | ✓ |
| text.chain | 0.5 | `thisComp.layer("Txt").text.sourceText.style.setFontSize(20).setTracking(10).tracking` | `0` | `ERR: property or method named ‘style’ in Class ‘TextProperty’ is missing or does not exist. It may have been renamed, moved, deleted, or the name may have been mistyped` | `0` | ✓ |
| text.setFontSize.range | 0.5 | `thisComp.layer("Txt").text.sourceText.style.setFontSize(20, 0, 5).fontSize` | `50` | `ERR: property or method named ‘style’ in Class ‘TextProperty’ is missing or does not exist. It may have been renamed, moved, deleted, or the name may have been mistyped` | `50` | ✓ |
| text.sourceRectAtTime.keys | 0.5 | `(function(){ var r = thisComp.layer("Txt").sourceRectAtTime(); return [typeof r.top, typeof r.left, typeof r.width, typeof r.height]; })()` | `["number","number","number","number"]` | 同左 | `["number","number","number","number"]` | ✓ |
| text.createStyle.all | 0.5 | `(function(){ var s = thisComp.layer("Txt").text.sourceText.createStyle(); return [s.font, s.fontSize, s.fillColor, s.strokeColor, s.strokeWidth, s.tracking, s.leading, s.autoLeading, s.applyFill, s.applyStroke, s.isFauxBold, s.isAllCaps, s.baselineShift, s.justification]; })()` | `["",0,[],[],0,0,0,false,false,false,false,false,0,"alignLeft"]` | `ERR: Function thisComp.layer().text.sourceText.createStyle is undefined` | `["",0,[],[],0,0,0,false,false,false,false,false,0,"alignLeft"]` | ✓ |
| text.style.all | 0.5 | `(function(){ var s = thisComp.layer("Txt").text.sourceText.style; return [s.strokeColor, s.leading, s.justification, s.baselineDirection, s.baselineOption, s.lineOrientation, s.horizontalScale, s.verticalScale]; })()` | `[[0,0,0],0.01,"alignLeft","default","default",undefined,undefined,undefined]` | `ERR: property or method named ‘style’ in Class ‘TextProperty’ is missing or does not exist. It may have been renamed, moved, deleted, or the name may have been mistyped` | `[[0,0,0],0.01,"alignLeft","default","default",undefined,undefined,undefined]` | ✓ |
| text.setText.text | 0.5 | `thisComp.layer("Txt").text.sourceText.style.setText("abc").text` | `undefined` | `ERR: property or method named ‘style’ in Class ‘TextProperty’ is missing or does not exist. It may have been renamed, moved, deleted, or the name may have been mistyped` | `undefined` | ✓ |
| text.style.leading.self | 0.5 | `thisProperty.style.leading` | `0.01` | `ERR: property or method named ‘style’ in Class ‘TextProperty’ is missing or does not exist. It may have been renamed, moved, deleted, or the name may have been mistyped` | `0.01` | ✓ |
| text.style.autoLeading.self | 0.5 | `thisProperty.style.autoLeading` | `true` | `ERR: property or method named ‘style’ in Class ‘TextProperty’ is missing or does not exist. It may have been renamed, moved, deleted, or the name may have been mistyped` | `true` | ✓ |
| text.style.setLeading | 0.5 | `thisComp.layer("Txt").text.sourceText.style.setLeading(70).leading` | `0.01` | `ERR: property or method named ‘style’ in Class ‘TextProperty’ is missing or does not exist. It may have been renamed, moved, deleted, or the name may have been mistyped` | `0.01` | ✓ |

### js

| 用例 | 时间 | 表达式 | AE（JavaScript） | AE（旧版 ExtendScript） | BAE | 结果 |
|---|---|---|---|---|---|---|
| js.map | 0.5 | `[1,2,3].map(function(x){ return x * 2; })` | `[2,4,6]` | `ERR: Function [1,2,3].map is undefined` | `[2,4,6]` | ✓ |
| js.arrow | 0.5 | `[1,2].map(x => x * 3)` | `[3,6]` | `x` | `[3,6]` | ✓ |
| js.let | 0.5 | `(function(){ let a = 1; const b = 2; return a + b; })()` | `3` | `x` | `3` | ✓ |
| js.template | 0.5 | `ˋa${1 + 1}bˋ` | `"a2b"` | `x` | `"a2b"` | ✓ |
| js.keys | 0.5 | `Object.keys({a:1, b:2})` | `["a","b"]` | `ERR: Function Object.keys is undefined` | `["a","b"]` | ✓ |
| js.padStart | 0.5 | `"7".padStart(3, "0")` | `"007"` | `ERR: Function "7".padStart is undefined` | `"007"` | ✓ |
| js.includes | 0.5 | `[1,2,3].includes(2)` | `true` | `ERR: Function [1,2,3].includes is undefined` | `true` | ✓ |
| js.destructure | 0.5 | `(function(){ const [a, b] = [1, 2]; return a + b; })()` | `3` | `x` | `3` | ✓ |
| js.spread | 0.5 | `Math.max(...[1,5,3])` | `5` | `x` | `5` | ✓ |
| js.arrayFrom | 0.5 | `Array.from("ab")` | `["a","b"]` | `ERR: Function Array.from is undefined` | `["a","b"]` | ✓ |
| js.json | 0.5 | `JSON.stringify({a:[1,2]})` | `"{"a":[1,2]}"` | `ERR: property or method named ‘JSON’ in Class ‘global’ is missing or does not exist. It may have been renamed, moved, deleted, or the name may have been mistyped` | `"{"a":[1,2]}"` | ✓ |
| js.isInteger | 0.5 | `Number.isInteger(5)` | `true` | `ERR: Function Number.isInteger is undefined` | `true` | ✓ |
| js.repeat | 0.5 | `"ab".repeat(3)` | `"ababab"` | `ERR: Function "ab".repeat is undefined` | `"ababab"` | ✓ |
| js.class | 0.5 | `(function(){ class P { constructor(x){ this.x = x; } } return new P(4).x; })()` | `4` | `x` | `4` | ✓ |
| js.optionalChaining | 0.5 | `({a:{b:1}}).a?.b` | `1` | `x` | `1` | ✓ |
| js.nullish | 0.5 | `null ?? 5` | `5` | `x` | `5` | ✓ |
| js.exponent | 0.5 | `2 ** 10` | `1024` | `x` | `1024` | ✓ |
| js.trailing | 0.5 | `[1,2,].length` | `2` | 同左 | `2` | ✓ |
| js.toFixed | 0.5 | `(1.005).toFixed(2)` | `"1.00"` | 同左 | `"1.00"` | ✓ |
| js.dateType | 0.5 | `typeof Date.now()` | `"number"` | 同左 | `"number"` | ✓ |
| js.destructure.object | 0.5 | `(function(){ const {a, b} = {a:1, b:2}; return a + b; })()` | `3` | `x` | `3` | ✓ |
| js.defaultParam | 0.5 | `(function(a, b = 2){ return a + b; })(1)` | `3` | `x` | `3` | ✓ |
| js.rest | 0.5 | `(function(...r){ return r.length; })(1,2,3)` | `3` | `x` | `3` | ✓ |
| js.forOf | 0.5 | `(function(){ let s = 0; for (const v of [1,2,3]) s += v; return s; })()` | `6` | `x` | `6` | ✓ |
| js.mapObject | 0.5 | `new Map([[1,2]]).get(1)` | `2` | `ERR: Map does not have a constructor` | `2` | ✓ |
| js.setObject | 0.5 | `new Set([1,1,2]).size` | `2` | `ERR: Set does not have a constructor` | `2` | ✓ |
| js.symbol | 0.5 | `typeof Symbol()` | `"symbol"` | `ERR: Function Symbol is undefined` | `"symbol"` | ✓ |
| js.getter | 0.5 | `({get a(){ return 5; }}).a` | `5` | `x` | `5` | ✓ |
| js.generator | 0.5 | `(function(){ function* g(){ yield 1; yield 2; } return [...g()]; })()` | `[1,2]` | `x` | `[1,2]` | ✓ |
| js.regex | 0.5 | `"a1b2".replace(/[0-9]/g, "")` | `"ab"` | 同左 | `"ab"` | ✓ |
| js.bigint | 0.5 | `typeof 1n` | `"bigint"` | `x` | `"bigint"` | ✓ |
| js.flat | 0.5 | `[[1],[2]].flat()` | `[1,2]` | `ERR: Function [[1],[2]].flat is undefined` | `[1,2]` | ✓ |
| js.entries | 0.5 | `Object.entries({a:1})` | `[["a",1]]` | `ERR: Function Object.entries is undefined` | `[["a",1]]` | ✓ |
| js.numericSeparator | 0.5 | `1_000` | `1000` | `x` | `1000` | ✓ |
| js.logicalAssign | 0.5 | `(function(){ let a = null; a ??= 3; return a; })()` | `3` | `x` | `3` | ✓ |
| js.arrayAt | 0.5 | `[1,2,3].at(-1)` | `3` | `ERR: Function [1,2,3].at is undefined` | `3` | ✓ |
| js.replaceAll | 0.5 | `"aXbX".replaceAll("X", "-")` | `"a-b-"` | `ERR: Function "aXbX".replaceAll is undefined` | `"a-b-"` | ✓ |
| js.objectFromEntries | 0.5 | `Object.fromEntries([["a", 1]]).a` | `1` | `ERR: Function Object.fromEntries is undefined` | `1` | ✓ |
| js.vectorDestructure | 0.5 | `(function(){ const [x, y] = thisComp.layer("Anim").position.value; return x + y; })()` | `500.003109` | `x` | `500` | ✓ |
| js.vectorSpread | 0.5 | `[...thisComp.layer("Anim").position.value, 0]` | `[200.001555,300.001555,0]` | `x` | `[200,300,0]` | ✓ |

### error

| 用例 | 时间 | 表达式 | AE（JavaScript） | AE（旧版 ExtendScript） | BAE | 结果 |
|---|---|---|---|---|---|---|
| error.reference | 0.5 | `noSuchName` | `ERR: noSuchName is not defined` | `ERR: property or method named ‘noSuchName’ in Class ‘global’ is missing or does not exist. It may have been renamed, moved, deleted, or the name may have been mistyped` | `ERR: noSuchName is not defined` | ✓ |
| error.nullRead | 0.5 | `(function(){ var o = null; return o.x; })()` | `ERR: Cannot read properties of null (reading 'x')` | `ERR: null is not an object` | `ERR: cannot read property 'x' of null` | ≈ JavaScript 引擎自身的报错措辞不同（AE 用 V8，BAE 用 QuickJS），错误类型相同。 |
| error.undefinedCall | 0.5 | `(function(){ var o = {}; return o.f(); })()` | `ERR: o.f is not a function` | `ERR: Function o.f is undefined` | `ERR: not a function` | ≈ JavaScript 引擎自身的报错措辞不同（AE 用 V8，BAE 用 QuickJS），错误类型相同。 |
| error.throw | 0.5 | `(function(){ throw new Error("custom"); })()` | `ERR: custom` | 同左 | `ERR: custom` | ✓ |
| error.throwString | 0.5 | `(function(){ throw "plain"; })()` | `ERR: plain` | `x` | `ERR: plain` | ✓ |
| error.range | 0.5 | `new Array(-1)` | `ERR: Invalid array length` | `ERR: -1 is out of range` | `ERR: invalid array length` | ≈ JavaScript 引擎自身的报错措辞不同（AE 用 V8，BAE 用 QuickJS），错误类型相同。 |
| error.undefinedRead | 0.5 | `(function(){ var o; return o.x; })()` | `ERR: Cannot read properties of undefined (reading 'x')` | `ERR: undefined is not an object` | `ERR: cannot read property 'x' of undefined` | ≈ JavaScript 引擎自身的报错措辞不同（AE 用 V8，BAE 用 QuickJS），错误类型相同。 |
| error.numberCall | 0.5 | `(function(){ var f = 5; return f(); })()` | `ERR: f is not a function` | `ERR: Function f is undefined` | `ERR: not a function` | ≈ JavaScript 引擎自身的报错措辞不同（AE 用 V8，BAE 用 QuickJS），错误类型相同。 |
| error.constAssign | 0.5 | `(function(){ const a = 1; a = 2; return a; })()` | `ERR: Assignment to constant variable.` | `ERR: a redeclared` | `ERR: 'a' is read-only` | ≈ JavaScript 引擎自身的报错措辞不同（AE 用 V8，BAE 用 QuickJS），错误类型相同。 |
| error.notIterable | 0.5 | `(function(){ const [a] = 5; return a; })()` | `ERR: 5 is not iterable` | `x` | `ERR: 5 is not iterable` | ✓ |

### str

| 用例 | 时间 | 表达式 | AE（JavaScript） | AE（旧版 ExtendScript） | BAE | 结果 |
|---|---|---|---|---|---|---|
| str.comp | 0.5 | `String(thisComp)` | `"[object Comp]"` | 同左 | `"[object Comp]"` | ✓ |
| str.layer | 0.5 | `String(thisLayer)` | `"Probe"` | `"[object Layer]"` | `"Probe"` | ✓ |
| str.property | 0.5 | `String(thisComp.layer("Anim").position)` | `"200.00155470763087,300.0015547076309"` | `"[object Property]"` | `"200,300"` | ✓ |
| str.effect | 0.5 | `String(thisComp.layer("Anim").effect(1))` | `"Slider Control"` | `"[object Effect]"` | `"Slider Control"` | ✓ |
| str.mask | 0.5 | `String(thisComp.layer("Anim").mask(1))` | `"Mask 1"` | `"[object Mask]"` | `"Mask 1"` | ✓ |
| str.key | 0.5 | `String(thisComp.layer("Anim").position.key(1))` | `"100,200"` | `"[object Key]"` | `"100,200"` | ✓ |
| str.markerKey | 0.5 | `String(thisComp.layer("Anim").marker.key(1))` | `"[object Object]"` | `"[object MarkerKey]"` | `"[object Object]"` | ✓ |
| str.style | 0.5 | `String(thisComp.layer("Txt").text.sourceText.style)` | `"[object Object]"` | `ERR: property or method named ‘style’ in Class ‘TextProperty’ is missing or does not exist. It may have been renamed, moved, deleted, or the name may have been mistyped` | `"[object Object]"` | ✓ |
| str.sourceText | 0.5 | `String(thisComp.layer("Txt").text.sourceText)` | `"Hello World"` | 同左 | `"Hello World"` | ✓ |

### typeof

| 用例 | 时间 | 表达式 | AE（JavaScript） | AE（旧版 ExtendScript） | BAE | 结果 |
|---|---|---|---|---|---|---|
| typeof.layer | 0.5 | `typeof thisComp.layer(1)` | `"function"` | `"object"` | `"function"` | ✓ |
| typeof.comp | 0.5 | `typeof thisComp` | `"object"` | 同左 | `"object"` | ✓ |
| typeof.key | 0.5 | `typeof thisComp.layer("Anim").position.key(1)` | `"object"` | 同左 | `"object"` | ✓ |

### key

| 用例 | 时间 | 表达式 | AE（JavaScript） | AE（旧版 ExtendScript） | BAE | 结果 |
|---|---|---|---|---|---|---|
| key.arith | 0.5 | `thisComp.layer("Anim").position.key(1) + [1,1]` | `[101,201]` | 同左 | `[101,201]` | ✓ |

### raw

| 用例 | 时间 | 表达式 | AE（JavaScript） | AE（旧版 ExtendScript） | BAE | 结果 |
|---|---|---|---|---|---|---|
| raw.number | 0.5 | `5.5` | `5.5` | 同左 | `5.5` | ✓ |
| raw.array | 0.5 | `[1,2.5]` | `1,2.5` | 同左 | `1,2.5` | ✓ |
| raw.bool | 0.5 | `true` | `true` | 同左 | `true` | ✓ |
| raw.undefined | 0.5 | `undefined` |   | `undefined` |   | ✓ |
| raw.object | 0.5 | `thisComp` | `[object Comp]` | 同左 | `[object Comp]` | ✓ |
| raw.statements | 0.5 | `var a = 2; a * 3` | `6` | 同左 | `6` | ✓ |
| raw.if | 0.5 | `if (time > 1) 1; else 2` | `2` | 同左 | `2` | ✓ |
| raw.function | 0.5 | `function f(x) { return x + 1; } f(2)` | `3` | 同左 | `3` | ✓ |
| raw.reference | 0.5 | `noSuchName` | `x ⟨ReferenceError: noSuchName is not defined⟩` | `x ⟨property or method named ‘noSuchName’ in Class ‘global’ is missing or does not exist. It may have been renamed, moved, deleted, or the name may have been mistyped⟩` | `x ⟨ReferenceError: noSuchName is not defined⟩` | ✓ |
| raw.layer.missing | 0.5 | `thisComp.layer("Nope")` | `x ⟨Error: layer named ‘Nope’ is missing or does not exist. It may have been renamed, moved, or deleted, or the name may have been mistyped⟩` | `x ⟨layer named ‘Nope’ is missing or does not exist. It may have been renamed, moved, or deleted, or the name may have been mistyped⟩` | `x ⟨Error: layer named ‘Nope’ is missing or does not exist. It may have been renamed, moved, or deleted, or the name may have been mistyped⟩` | ✓ |
| raw.effect.missing | 0.5 | `thisComp.layer("Anim").effect("Nope")` | `x ⟨Error: effect named ‘Nope’ is missing or does not exist. It may have been renamed, moved, deleted, or the name may have been mistyped⟩` | `x ⟨effect named ‘Nope’ is missing or does not exist. It may have been renamed, moved, deleted, or the name may have been mistyped⟩` | `x ⟨Error: effect named ‘Nope’ is missing or does not exist. It may have been renamed, moved, deleted, or the name may have been mistyped⟩` | ✓ |
| raw.syntax | 0.5 | `1 +` | `x ⟨SyntaxError: Unexpected token '}'⟩` | `x ⟨} does not have a value⟩` | `x ⟨SyntaxError: unexpected end of expression⟩` | ≈ JavaScript 引擎自身的报错措辞不同（AE 用 V8，BAE 用 QuickJS），错误类型相同。 |
| raw.throw | 0.5 | `throw new Error("custom")` | `x ⟨Error: custom⟩` | `x ⟨Uncaught JavaScript exception: custom⟩` | `x ⟨Error: custom⟩` | ✓ |
| raw.key.zero | 0.5 | `thisComp.layer("Anim").position.key(0)` | `x ⟨Error: This property has no keyframe number 0⟩` | `x ⟨Bad method arguments: This property has no keyframe number 0⟩` | `x ⟨Error: This property has no keyframe number 0⟩` | ✓ |
| raw.loopOut.bad | 0.5 | `thisComp.layer("Anim").rotation.loopOut("bogus")` | `x ⟨Error: bogus is not a legal value for argument 1 to loopOut⟩` | `x ⟨Bad argument: bogus is not a legal value for argument 1 to loopOut⟩` | `x ⟨Error: bogus is not a legal value for argument 1 to loopOut⟩` | ✓ |
| raw.divzero | 0.5 | `[2,4]/0` | `x ⟨invalid numeric result (divide by zero?)⟩` | 同左 | `x ⟨invalid numeric result (divide by zero?)⟩` | ✓ |
| raw.style.other | 0.5 | `thisComp.layer("Txt").text.sourceText.style` | `x` | `x ⟨property or method named ‘style’ in Class ‘TextProperty’ is missing or does not exist. It may have been renamed, moved, deleted, or the name may have been mistyped⟩` | `x` | ✓ |
| raw.style.setText | 0.5 | `thisComp.layer("Txt").text.sourceText.style.setText("abc")` | `abc` | `x ⟨property or method named ‘style’ in Class ‘TextProperty’ is missing or does not exist. It may have been renamed, moved, deleted, or the name may have been mistyped⟩` | `abc` | ✓ |
| raw.style.fontSize | 0.5 | `thisProperty.style.setFontSize(20)` | `x` | `x ⟨property or method named ‘style’ in Class ‘TextProperty’ is missing or does not exist. It may have been renamed, moved, deleted, or the name may have been mistyped⟩` | `x` | ✓ |
| raw.null | 0.5 | `null` |   | `null` |   | ✓ |
| raw.nan | 0.5 | `0/0` | `NaN` | 同左 | `NaN` | ✓ |
| raw.string | 0.5 | `"plain"` | `plain` | 同左 | `plain` | ✓ |
| raw.destructure | 0.5 | `const [a, b] = [1, 2]; a + b` | `3` | `x ⟨Variable expected⟩` | `3` | ✓ |
| raw.class | 0.5 | `class P { constructor(x) { this.x = x; } } new P(4).x` | `4` | `x ⟨Illegal use of reserved word⟩` | `4` | ✓ |
| raw.letTop | 0.5 | `let a = 2; a + 1` | `3` | `x ⟨Expected: ;⟩` | `3` | ✓ |

### err

| 用例 | 时间 | 表达式 | AE（JavaScript） | AE（旧版 ExtendScript） | BAE | 结果 |
|---|---|---|---|---|---|---|
| err.activeCamera.none | 0.5 | `comp("Other").activeCamera` | `ERR: No active camera at time 00:00:00:15` | 同左 | `ERR: No active camera at time 00:00:00:15` | ✓ |
| err.comp.marker.range | 0.5 | `thisComp.marker.key(9)` | `ERR: This property has no keyframe number 9` | `ERR: Bad method arguments: This property has no keyframe number 9` | `ERR: This property has no keyframe number 9` | ✓ |
| err.comp.marker.missing | 0.5 | `thisComp.marker.key("nope")` | `ERR: No marker named 'nope'` | `ERR: Bad method arguments: No marker named 'nope'` | `ERR: No marker named 'nope'` | ✓ |
| err.marker.range | 0.5 | `thisComp.layer("Anim").marker.key(9)` | `ERR: This property has no keyframe number 9` | `ERR: Bad method arguments: This property has no keyframe number 9` | `ERR: This property has no keyframe number 9` | ✓ |
| err.marker.nearestKey.none | 0.5 | `thisComp.layer("Child").marker.nearestKey(0)` | `ERR: This property has no keyframes` | `ERR: Bad method arguments: This property has no keyframes` | `ERR: This property has no keyframes` | ✓ |
| err.propertyGroup.range | 0.5 | `thisComp.layer("Anim").position.propertyGroup(3)` | `ERR: countUp argument to propertyGroup() must be between 1 and 2 inclusive` | `ERR: Bad method arguments: countUp argument to propertyGroup() must be between 1 and 2 inclusive` | `ERR: countUp argument to propertyGroup() must be between 1 and 2 inclusive` | ✓ |
| err.points.notPath | 0.5 | `thisComp.layer("Anim").position.points()` | `ERR: thisComp.layer(...).position.points is not a function` | `ERR: Function thisComp.layer().position.points is undefined` | `ERR: not a function` | ≈ JavaScript 引擎自身的报错措辞不同（AE 用 V8，BAE 用 QuickJS），错误类型相同。 |
| err.createPath.empty | 0.5 | `thisComp.layer("Anim").mask(1).maskPath.createPath([],[],[],true)` | `ERR: createPath requires the points, inTangents, and outTangents to contain at least 1 point, and all be the same size` | `ERR: Bad method arguments: createPath requires the points, inTangents, and outTangents to contain at least 1 point, and all be the same size` | `ERR: createPath requires the points, inTangents, and outTangents to contain at least 1 point, and all be the same size` | ✓ |
| err.createPath.tangents | 0.5 | `thisComp.layer("Anim").mask(1).maskPath.createPath([[0,0],[1,1]],[[0,0]],[],true)` | `ERR: createPath requires the points, inTangents, and outTangents to contain at least 1 point, and all be the same size` | `ERR: Bad method arguments: createPath requires the points, inTangents, and outTangents to contain at least 1 point, and all be the same size` | `ERR: createPath requires the points, inTangents, and outTangents to contain at least 1 point, and all be the same size` | ✓ |
| err.createPath.notArray | 0.5 | `thisComp.layer("Anim").mask(1).maskPath.createPath(5)` | `ERR: createPath requires an array as the first parameter` | `ERR: Bad method arguments: createPath requires an array as the first parameter` | `ERR: createPath requires an array as the first parameter` | ✓ |
| err.noise.4 | 0.5 | `noise([1,2,3,4])` | `ERR: argument to noise() must be of dimension 1, 2, or 3` | `ERR: Bad method arguments: argument to noise() must be of dimension 1, 2, or 3` | `ERR: argument to noise() must be of dimension 1, 2, or 3` | ✓ |
| err.noise.5 | 0.5 | `noise([1,2,3,4,5])` | `ERR: argument to noise() must be of dimension 1, 2, or 3` | `ERR: Bad method arguments: argument to noise() must be of dimension 1, 2, or 3` | `ERR: argument to noise() must be of dimension 1, 2, or 3` | ✓ |
| err.layer.text.source | 0.5 | `thisComp.layer("Txt").source.name` | `ERR: this layer has no source` | 同左 | `ERR: this layer has no source` | ✓ |
| err.null.source | 0.5 | `thisComp.layer("Parent").source.name` | `"Null 1"` | 同左 | `"Null 1"` | ✓ |
| err.key.range | 0.5 | `thisComp.layer("Anim").position.key(9)` | `ERR: This property has no keyframe number 9` | `ERR: Bad method arguments: This property has no keyframe number 9` | `ERR: This property has no keyframe number 9` | ✓ |
| err.random.args | 0.5 | `random(1,2,3)` | `1.977541` | 同左 | `1.661539` | ≈ 随机数的种子是 AE 没有公开的哈希，具体数值不同；生成器、取值范围和分布与 AE 一致。 |
| err.cross.dim | 0.5 | `cross([1,2,3,4],[1,2,3,4])` | `ERR: argument to cross() must be either 2d or 3d` | `ERR: Bad argument: argument to cross() must be either 2d or 3d` | `ERR: argument to cross() must be either 2d or 3d` | ✓ |
| err.layer.args | 0.5 | `thisComp.layer(1,2,3)` | `ERR: layer() requires 1 or 2 arguments` | `ERR: Bad method arguments: layer() requires 1 or 2 arguments` | `ERR: layer() requires 1 or 2 arguments` | ✓ |
| err.index.stream | 0.5 | `thisComp.layer("Anim").position[5]` | `undefined` | `ERR: Bad argument: index 5 out of range for stream of dimension 2` | `undefined` | ✓ |
| err.speed.color | 0.5 | `thisComp.layer("Anim").effect("Color Control")("Color").speed` | `0` | 同左 | `0` | ✓ |

### noise

| 用例 | 时间 | 表达式 | AE（JavaScript） | AE（旧版 ExtendScript） | BAE | 结果 |
|---|---|---|---|---|---|---|
| noise.1d | 0.5 | `noise(1.37)` | `-0.226439` | 同左 | `-0.226439` | ✓ |
| noise.1d.negative | 0.5 | `noise(-3.7)` | `0.440299` | 同左 | `0.440299` | ✓ |
| noise.1d.large | 0.5 | `noise(1000.5)` | `-0.0691` | 同左 | `-0.0691` | ✓ |
| noise.1d.time | 1.5 | `noise(time*3)` | `0.144601` | 同左 | `0.144601` | ✓ |
| noise.2d | 0.5 | `noise([1.5,2.25])` | `0.919361` | 同左 | `0.919361` | ✓ |
| noise.3d | 0.5 | `noise([0.3,0.6,0.9])` | `-0.205683` | 同左 | `-0.205683` | ✓ |
| noise.3d.negative | 0.5 | `noise([-12.1,7.7,-0.4])` | `-0.105764` | 同左 | `-0.105764` | ✓ |
| noise.property | 0.5 | `noise(thisComp.layer("Anim").effect("Slider Control")("Slider"))` | `0.013206` | 同左 | `0.013206` | ✓ |

### random

| 用例 | 时间 | 表达式 | AE（JavaScript） | AE（旧版 ExtendScript） | BAE | 结果 |
|---|---|---|---|---|---|---|
| random.range.two | 0.5 | `(function(){ seedRandom(1,true);var u=random();seedRandom(1,true); return random(10,20)-(20-10*u); })()` | `0` | 同左 | `0` | ✓ |
| random.range.vector | 0.5 | `(function(){ seedRandom(1,true);var a=random(),b=random();seedRandom(1,true);var v=random([2,3]); return [v[0]-2*a,v[1]-3*b]; })()` | `[0,0]` | 同左 | `[0,0]` | ✓ |
| random.range.vectors | 0.5 | `(function(){ seedRandom(1,true);var a=random(),b=random();seedRandom(1,true);var v=random([1,1],[3,5]); return [v[0]-(3-2*a),v[1]-(5-4*b)]; })()` | `[0,0]` | 同左 | `[0,0]` | ✓ |
| random.lcg | 0.5 | `(function(){ seedRandom(1,true);var a=Math.round(random()*4294967295),b=Math.round(random()*4294967295); return b-(a*1664525+1013904223)%4294967296; })()` | `0` | 同左 | `0` | ✓ |
| random.default.seed | 0.5 | `(function(){ var u=random();seedRandom(0,false); return random()-u; })()` | `0` | 同左 | `0` | ✓ |
| random.timeless.zero | 0 | `(function(){ seedRandom(0,true);var u=random();seedRandom(0,false); return random()-u; })()` | `0` | 同左 | `0` | ✓ |

### gaussRandom

| 用例 | 时间 | 表达式 | AE（JavaScript） | AE（旧版 ExtendScript） | BAE | 结果 |
|---|---|---|---|---|---|---|
| gaussRandom.separate | 0.5 | `(function(){ seedRandom(1,true);var u=random();seedRandom(1,true);gaussRandom(); return random()-u; })()` | `0` | 同左 | `0` | ✓ |
| gaussRandom.range | 0.5 | `(function(){ seedRandom(1,true);var g=gaussRandom();seedRandom(1,true); return gaussRandom(10,20)-(20-10*g); })()` | `0` | 同左 | `0` | ✓ |

### null

| 用例 | 时间 | 表达式 | AE（JavaScript） | AE（旧版 ExtendScript） | BAE | 结果 |
|---|---|---|---|---|---|---|
| null.source.size | 0.5 | `[thisComp.layer("Parent").source.width, thisComp.layer("Parent").source.height]` | `[100,100]` | 同左 | `[100,100]` | ✓ |
| null.source.duration | 0.5 | `thisComp.layer("Parent").source.duration` | `0` | 同左 | `0` | ✓ |
| null.source.string | 0.5 | `String(thisComp.layer("Parent").source)` | `"[object Footage]"` | 同左 | `"[object Footage]"` | ✓ |

### space

| 用例 | 时间 | 表达式 | AE（JavaScript） | AE（旧版 ExtendScript） | BAE | 结果 |
|---|---|---|---|---|---|---|
| space.toCompVec.3d.any | 0.5 | `thisComp.layer("Light 1").toCompVec([0.3,-0.7,0.5])` | `[0.171529,-0.59069,412.251431]` | 同左 | `[0.171529,-0.59069,412.251431]` | ✓ |
| space.fromCompVec.3d.y | 0.5 | `thisComp.layer("Light 1").fromCompVec([0,1,0])` | `[0.132378,0.853926,0.841969]` | 同左 | `[0.132378,0.853926,0.841969]` | ✓ |
| space.fromCompVec.3d.any | 0.5 | `thisComp.layer("Light 1").fromCompVec([0.4,0.2,-0.6])` | `[0.395174,0.208528,-0.024056]` | 同左 | `[0.395174,0.208528,-0.024056]` | ✓ |
