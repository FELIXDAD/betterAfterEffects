# 写成表的窗口

面板、工具选项栏、对话框里有什么，写成一张表；一段公用代码（`bae-ui-panels` 的 `table`）把它们都画出来。BAI、BPR、BPS、BAE 用同一份代码，各写各的表。

好处：没接功能的窗口也能先完整摆出来（没人接的控件自动变灰，鼠标放上去说“还没做”）；中英文写在一起，不会漏；几百个窗口在程序里只是几十 KB 压缩过的字。

## 一张表长什么样

表放在各自 crate 的 `windows/*.txt`。一行一个东西，往右缩进的在它里面，`#` 开头是说明。

```
dialog ai.offset_path "Offset Path" "偏移路径" runs=art.offset_path preview wide=300
  number offset "Offset:" "位移：" -4000..4000 in=length decimals=4 is=10
  choice joins "Joins:" "连接："
    - miter "Miter" "斜接"
    - round "Round" "圆角"
    - bevel "Bevel" "斜角"
  number miter_limit "Miter limit:" "斜接限制：" 1..500 is=4 when=joins:miter
```

次序是：种类、编号、英文名、中文名、其余的。两种语言一样的名字写一遍就行。单位、范围、默认值照原软件量到的写，没量到的在上面用 `#` 注明。

**窗口**

| 写法 | 是什么 |
|---|---|
| `panel` | 停靠的面板 |
| `dialog` | 对话框，自带“确定”“取消”。`runs=命令`：确定时运行；`preview`：带“预览”；`done`：底部只有“完成”，对话框自己的按钮做事时它一直开着，回车等于按第一个按钮；`wide=`：内容多宽 |
| `bar` | 一行的选项栏 |

**里面装别的**

| 写法 | 是什么 |
|---|---|
| `row "Position:" "位置："` | 并排 |
| `column wide=` | 分栏，挨着写的几个并排 |
| `group "标题"`、`fold "标题"` | 带框的一组；能收起来的一组（加 `closed`：一开始是收着的） |
| `tabs 编号` 里面 `tab "名字"` | 分页；写了 `wide=150` 就竖着排在左边（首选项）。竖着排时 `tab` 可以写 `check=编号`，名字前面多一个勾（图层样式里开关效果），`is=on` 是一开始开着 |
| `menu` | 面板右上角的菜单，里面写 `item`、`line`、`menu`。`item` 写了 `opens=窗口` 就能打开那个窗口，不用等功能做好。带编号的 `menu` 放在控件中间，是一个齿轮按钮（“预设选项”） |

**控件**

| 写法 | 是什么 |
|---|---|
| `number` | 数。`0..100` 范围（可以只写一头）；`in=` 单位：`length`（按文档的单位显示，能打 `10 mm`）、`percent`、`angle`、`px`、`pt`、`ppi`、`seconds`；`decimals=` 最多几位小数；`by=` 拖一个点变多少；`slider` 左边带滑块；`live` 打字时当场就变，不等回车；里面写 `- 12` 就多一个预设菜单 |
| `check`、`toggle icon=` | 开关：带字的，带图标的 |
| `choice`、`radio`、`icons` | 几个里面选一个：菜单、圆点、图标。里面一行一个：`- round "Round" "圆角" icon=`，`line` 是分隔线。`radio`、`icons` 加 `down`：一行一个往下排；不写就并排，放不下才往下排 |
| `color`、`text`、`button` | 颜色、文字、按钮（可以带 `icon=`）。按钮写 `opens=窗口`（面板写 `opens=panel:编号`）或 `runs=动作`，不接代码就能打开。对话框里的按钮加 `ends`：等于另一个“确定”，命令多收到一个“编号 = true”，例如“复制”；编号写 `reset` 的那个是公用的：全部回到表里的初值 |
| `note`、`line`、`space` | 一段说明、一条线、一段空。`note 编号`：文字由代码给（“当前大小：3.3 MB”），没给之前是表里的 |
| `list high=` | 表头加行。里面一栏写一行：`- name "Name" "名称" wide=80`，没写宽度的分剩下的；写了 `icon=` 的，那一栏的开关开着时画这个图标（眼睛、锁），没写就画勾；栏名都写 `bare` 就没有表头。`high=0`（或不写）：在面板里一直占到底，给后面几行留地方，在对话框里是 160。行由代码给，见下面 |
| `own high=` | 表里写不了的（预览、曲线），由各包自己画；没画之前是一块写着名字的灰 |

**数值框里的按键**：一个文件里单写一行 `keys illustrator`，这一套表的数值框就按 Illustrator 来：Esc 和回车一样算数，Tab 只在这个窗口的数里转，到最后一个再回第一个（次序不是画的次序时，给每个数写 `tab=1`、`tab=2` ……），Shift 加上下键走到下一个整十，鼠标滚轮放在数上也能改。不写就照 After Effects：Esc 是不改了，Shift 加上下键是加减十。

谁都能加：`is=` 一开始的值；`wide=` 宽度；`deep=1` 往右缩一级（从属于上面那项）；`bare` 名字不画出来，只给读屏和悬停用；`when=joins:miter` 只在那时能用，否则变灰；几个值写成 `joins:miter|round`；`when=dashed` 那个开着时，`when=!dashed` 关着时。`shown=` 写法一样，不是那时就不画出来；菜单里的 `item` 也能写，菜单栏里的不能（那里的行一直都在，名字要变就在 `register` 里用 `label_when`）。

颜色的初值写 `is=#A0A0A0`，八位的后两位是不透明度。哪个 `键=值` 里有空格，就把值放进引号：`is="Untitled 01"`。

**列表的行**：代码里实现 `Side` 的三个（对话框是 `DialogSide` 的同名三个）：`rows` 说有几行，`row` 给第几行，`listed` 收用户做了什么。只问看得见的行，一万行也不卡。一行（`Row`）有编号、每栏的内容（字、图标、开关）、缩进几级、能不能展开、是不是选中、是不是灰的。`Listed` 有五种：选了哪些（Ctrl、Shift 已经算好）、双击、按了哪一行哪一栏的开关、展开或收起、点了哪个表头。没人给行的时候是空的列表。拖动换次序还没有。

写错了，测试会报文件名和行号。

**图标**：`icon=Pickwhip` 用 `bae_ui::Icon` 里现成的。只有自己这个包要的，在表里画，不加到公用的图标里，别的程序就不会变大：

```
drawing lasso "M12 24.5C6.5 23 4 19.5 4 15.5"
drawing add_pen "M24 29L34 29M29 24L29 34" on=Pen
```

画在 36 × 36 的格子里，写法和 SVG 的路径一样，只用大写的 `M L C Z`。第一段是线，第二段（可以没有）是涂满的块，块不能有凹进去的地方。`on=` 是画在哪个图标上面：现成的，或者前面画过的。`text=fi` 是用字当图标。用的时候写 `icon=lasso`。没有图标就先不写 `icon=`，会显示名字。只能自己画，不照抄 Adobe 的。

**菜单栏**：`menubar 编号 "…" "…"`，里面写 `menu`、`item`、`line`、`note`（灰色的小标题）。空的 `menu` 是运行时才填的（最近打开的文件）。`menu` 后面写 `sorted`，里面的行按界面语言的名字排，分隔线之间各排各的（“窗口”菜单）。

```
menubar ai.menus "Menu Bar" "菜单栏"
  menu object "Object" "对象"
    item group "Group" "编组" key=Cmd+G
    item offset "Offset Path..." "偏移路径..." opens=ai.offset_path
```

- `opens=` 打开表里的一个面板或对话框（别处的面板写 `opens=panel:history`）；`runs=` 运行外壳或别处的一个动作（`file.save`）；两样都没有，就是本包自己的动作，编号前面加上本包的前缀（`draw.group`）。
- `key=` 快捷键，`Cmd` 在 Windows 上是 Ctrl。`on=mac`、`on=windows`：只在那个系统上有。
- 没人处理的菜单项自动变灰（`MenuItemSpec::needs_handler`），所以原软件的菜单可以一次写全。
- 代码里建一个 `Menus`：`register` 登记菜单，`bindings` 给快捷键表，`check` 在测试里查打不开的窗口和重复的键。

**工具栏**：在一个 `panel` 里写 `slot`，每个 `slot` 是一格，里面的 `tool` 是藏在同一格后面的几个工具。面板多宽就排几列。`panel` 那行写 `cell=32`，每格就是 32 点见方，只够一列时居中；不写是 30 × 24，从左边起。

```
panel ai.tools "Tools" "工具"
  slot
    tool rotate "Rotate Tool" "旋转工具" key=R icon=Rotate opens=ai.rotate
    tool reflect "Reflect Tool" "镜像工具" key=O opens=ai.reflect
```

- 单击选工具，长按、右键或点右下角的小三角列出这一格的全部，按住 Alt 单击换下一个；双击打开 `opens=` 的窗口（面板写 `opens=panel:编号`），或运行 `runs=` 的动作。
- `Side::is` 对正在用的工具给 `Now(On(true))`，别的给 `Now(On(false))`，没做的给 `NotDone`：变灰、选不了，但双击照样能看它的选项。选中了走 `Side::press`。
- `key=` 由 `tool_keys(窗口, 动作)` 变成快捷键表，动作收到 `{"id": 工具编号}`。

## 接上功能

- **面板、选项栏**：实现 `Side`，交给 `TablePanel`（或自己调用 `table::show`）。`is` 说每个编号现在是什么：`Now(值)`、`Mixed`（选中的几个不一样）、`Idle`（没选中，变灰）、`NotDone`（还没做，默认就该给这个）。`set` 收到新值：`Going` 是拖到一半，只预览；`Done` 是定了，跑一条命令；`Back` 是取消。
- **对话框**：一个包建一个 `TableDialogs`，登记成 `DialogHost`；菜单里那条调用 `open(编号)`。确定时把所有控件的值当参数跑 `runs=` 的命令，控件编号就是参数名。选中了什么，由 `DialogSide::runs` 补上；参数和控件不一样时也在那里换。命令还没有的，整个对话框是灰的，能看不能按。只做了一部分的，`DialogSide::has` 说哪几个控件还没做，单独变灰。一个值改了要带动别的（链接的四边、换方向时宽高对调），写在 `DialogSide::changed`。预览、取消时还原、下次打开记住上次的值，都是公用的。

改名先问：控件编号写进了命令的参数和各包的代码，定了以后不随便改。

## 装进程序

`build.rs` 里：

```rust
#[path = "../bae-gpu/build_pack.rs"]
mod build_pack;

fn main() {
    let mut files = build_pack::Files::default();
    files.add_texts("windows", |p| p.extension().is_some_and(|e| e == "txt"));
    files.write("windows.bin");
}
```

写表的时候不用重编：调试版设 `BAE_WINDOWS=<放表的文件夹>`，启动时读那里的。

代码里 `bae_ui_panels::tables!(windows);`，得到函数 `windows()`。写一条测试读一遍 `windows()`，表里写错的就都在测试里报出来。
