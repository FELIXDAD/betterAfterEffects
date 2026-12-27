# AE 老工程的兼容规则

老版本 AE 保存的工程，AE 26 打开时会按一些规则把它“升级”成现在的样子。BAE 读 `.aep` 时照做，不自己猜。这一页列出这些规则，每条写明依据：

- **实测**：用 AE 26.2.1 打开老工程，或者打开从零搭的工程，用脚本（`tools/ae/aectl`）把每个图层读出来，再和 BAE 导入同一个文件的结果逐项比较。
- **文档**：Adobe 公开的帮助、发布说明、官方社区公告。

只参考 AE 的行为和公开文档，不看、不拷 AE 的实现。

导入器的规则集中在 `crates/bae-interop-ae/src/aep/legacy.rs`。

## 怎么判断是哪一版存的

`.aep` 开头的 `svap` 块（`head` 块的第 4–7 字节也是它）记录了保存它的 AE 版本：

| 文件 | `svap` |
|---|---|
| AE 18（Beta，2021 年 3 月，macOS）保存的官方基准工程 | `0b508416` |
| AE 26.0 build 67（Windows），BAE 的写入器照它写 | `0f100643` |
| AE 26.2.1 build 2（macOS）新建保存 | `0f910e02` |

版本号怎么编码、每一版的文件差在哪、BAE 保存旧工程时怎么转成 26，见 [`docs/reference/ae/aep-versions.md`](../reference/ae/aep-versions.md)。读的时候，下面每条规则都不按版本号判断，而是看 AE 做那次改动时在文件里加的那部分：有，就是改动以后存的。

## 规则

### 1. 轨道遮罩：AE 23.0 以前，遮罩就是上面一层

- **规则**：AE 23.0（2023 版）以前，轨道遮罩只能用紧挨着的上面一层，文件里不写遮罩图层。BAE 导入这种工程时，遮罩图层补成上面一层；最上面一层没有上面的图层，不补。
- **怎么认**：图层头 `ldta` 只有 160 字节，AE 23 在第 160 字节加了遮罩图层 id，从此是 164 字节。
- **AE 23 以后存的工程**：照文件读。只有遮罩类型、没有遮罩图层，就是没有遮罩。
- **依据**：
  - 文档：Adobe 在 AE 23.0 测试版公告里说，可以选任意图层做轨道遮罩，用了轨道遮罩的老工程打开时会做一次工程版本转换，结果正确（[Feature Focus: Selectable Track Matte Layers have arrived](https://community.adobe.com/t5/after-effects-beta-discussions/feature-focus-selectable-track-matte-layers-have-arrived/td-p/13110013)）。另见 Frame.io 对新旧做法的说明（[Apply a Track Matte to Multiple Layers in After Effects](https://blog.frame.io/2023/06/21/insider-tips-apply-a-track-matte-to-multiple-layers-in-after-effects/)）。
  - 实测（2026-12-20，AE 26.2.1）：用 AE 打开上表里那个 2021 年的基准工程。14 个用了轨道遮罩的图层，`trackMatteLayer` 都是上面一层（序号减 1）。BAE 导入同一个文件后，15 个合成、169 个图层的遮罩类型和遮罩图层都和 AE 一致。其中三个 4K 素材层单独渲染第 175 帧，和 AE 的平均差从 57–84 级降到约 0.6 级。这个工程只在本机只读打开，不进仓库。
  - 测试：`crates/bae-interop-ae/tests/write_aep.rs` 的 `track_mattes_of_projects_before_2023_are_the_layer_above`。用 BAE 的写入器从零写一个三层工程，再把 `ldta` 截成 160 字节，当作 AE 23 以前的格式。

### 2. 表达式引擎：没存引擎的，是 Legacy ExtendScript

- **规则**：工程的表达式引擎照文件读。`ExEn` 列表里的 `Utf8` 是 `javascript-1.0` 就是 JavaScript，是 `extendscript` 就是 Legacy ExtendScript。AE 16.0 以前存的工程没有 `ExEn`，用 Legacy ExtendScript。BAE 另存 `.aep` 时也照工程的设置写，以前总是写 `javascript-1.0`。
- **依据**：
  - 文档：Adobe 帮助说，AE 16.0 起有 JavaScript 表达式引擎，用旧版本保存的工程默认使用 Legacy ExtendScript，可以在“项目设置 › 表达式”里改（[Syntax differences between expression engines](https://helpx.adobe.com/after-effects/using/legacy-and-extend-script-engine.html)）。
  - 实测（2026-12-20，AE 26.2.1）：新建工程默认写 `javascript-1.0`；把 `app.project.expressionEngine` 设成 `"extendscript"` 再保存，写的是 `extendscript`。那个 2021 年的基准工程里是 `javascript-1.0`，AE 26 读出来也是 `javascript-1.0`。
  - 测试：`write_aep.rs` 的 `the_expression_engine_is_kept_and_old_projects_are_extendscript`，包括去掉 `ExEn` 的情况。
- **BAE 里的效果**：Legacy ExtendScript 工程只接受 ES3 语法（`let`、箭头函数等报 AE 的语法错误），见 `crates/bae-anim/src/expr/mod.rs`。

### 3. 蒙版羽化衰减：默认平滑

- **规则**：蒙版的羽化衰减有“平滑”和“线性”两种，默认平滑。照文件读。
- **依据**：
  - 文档：AE 用户手册（CS6 / CC）写明“图层 › 蒙版 › 羽化衰减”默认是平滑（Smooth (default)），也可以选线性（[Adobe After Effects User Manual，第 407 页](https://www.manualsdir.com/manuals/753844/adobe-after-effects.html?page=407)）。
  - 实测（2026-12-20，AE 26.2.1）：那个 2021 年工程里 26 个蒙版都是平滑。BAE 导入后，每个蒙版的模式、反转、衰减都和 AE 一致。
- **以前的问题**：导入器把衰减和蒙版的运动模糊记成 AE 数据（`ae:maskFeatherFalloff`、`ae:maskMotionBlur`），没有交给渲染用的 `feather_falloff`、`motion_blur`。所以 AE 里设成线性的蒙版在 BAE 里按平滑画，蒙版自己的运动模糊开关也不生效。现在这两项在导入、导出时都和渲染用的属性对应（`crates/bae-interop-ae/src/mapping.rs` 的 `SETTINGS`）。.aep 和 AE 脚本导出的文件都一样。

### 4. 其他已经核对一致的

同一个 2021 年的工程，下面这些 BAE 导入的结果和 AE 26 打开后读出来的逐图层一致，没有发现需要升级的地方：

- 图层的“保持基础透明度”；
- 蒙版模式和反转。

### 5. 效果“合成选项 › 蒙版”引用的蒙版：只限定效果，不再遮图层

- **规则**：效果的“合成选项”里可以引用本图层的蒙版（Mask Reference）。被引用的蒙版只决定效果作用在哪里：
  - 蒙版里面是效果的结果；外面是这个效果之前的图层。羽化、扩展照蒙版本身算，所以羽化的蒙版给效果一条柔和的边。
  - 这个蒙版不再遮图层。效果关着时也一样：整层照常显示。
  - 没被引用的蒙版照常遮图层。
  - 这条和保存的版本无关：AE 26 打开老工程时，引用照文件读，不补、不改。BAE 也照文件读。
- **怎么认**：效果的 `ADBE Effect Built In Params` 里有 `ADBE Effect Mask Parade`，每一项 `ADBE Effect Mask` 的 `ADBE Effect Path Stream Ref` 存蒙版的 id（`tdli`，0 是没选）。BAE 导入成效果的 `compositing:mask` 属性，指向那个蒙版 prim。
- **依据**：
  - 文档：Adobe 帮助的“Mask Reference”一页说，在时间轴里点效果“合成选项”下的“+”，就能从菜单里选一个蒙版。只能选和效果在同一图层上的蒙版，一个效果可以引用任意多个。改被引用的蒙版，会改变效果合成的范围，例如给蒙版羽化可以让效果的边缘变柔和（[Mask Reference](https://helpx.adobe.com/after-effects/using/mask-reference.html)）。
  - 实测（2026-12-20，AE 26.2.1，从零搭的 `t30`，`crates/bae-interop-ae/tests/aep/build_t30.jsx`）：一个 200 × 100 的红色纯色层。“Limit”蒙版是左半边，被一个蓝色的“填充”效果引用；另有一个没被引用的“Cut”蒙版（相减）。AE 画出来左半蓝、右半红，“Cut”照样挖空；“Limit”羽化 40 时，蓝到红沿边缘渐变；效果换成关着的“曝光度”时，整层都是红的，“Limit”没有遮掉右半边。
  - 实测（同日，只读打开上面那个 2021 年的基准工程）：AE 26 读出全工程 221 个效果里有 2 个引用了蒙版：`Stopwatch` 的“设置遮罩”和 `Purple` 关着的“曝光度”，都引用本层的“蒙版 1”。BAE 导入同一个文件，也正好是这 2 个、引用同一个蒙版、开关一样。
    - 单独渲染第 175 帧：`Purple` 和 AE 的平均差从 10.8 级降到 0（逐像素相同），以前它的上半透明，全片偏紫。
    - `Stopwatch` 在秒表不透明的地方，平均差从 129 级降到 15 级，以前它偏暗、半透明。剩下的差别来自“设置遮罩”取的 `Noise` 图层：BAE 的分形杂色按设计只在统计上和 AE 一致。
    - 这个工程只在本机只读打开，不进仓库。
  - 测试：`crates/bae-interop-ae/tests/aep.rs` 的 `effect_masks_refer_to_the_layer_mask`（导入）。`crates/bae-render/tests/masks.rs` 的 `an_effect_limited_to_a_mask_works_inside_it_and_the_mask_does_not_cut_the_layer`：按 `t30` 搭三个合成，取 AE 画出来的像素逐个比较；羽化的边允许 4 级以内，其余 1 级以内。
- **还没做**：一个效果引用了多个蒙版时，BAE 只用第一个，其余在导入报告里列为“还不读”。

### 6. 形状路径的方向：2 和 1 画法一样

- **规则**：矩形、椭圆、多边星形和自由路径都有“路径方向”（`ADBE Vector Shape Direction`，时间轴里的“反转路径方向”按钮），文件里存 1、2、3。1 和 2 都按默认方向画，3 反过来画。BAE 把 1、2 读成 `normal`，3 读成 `reversed`。反过来画影响修剪路径从哪里开始、往哪边走，以及非零规则下几条路径叠在一起时哪里挖空。写回 `.aep` 时 `normal` 写成 1，所以原来的 2 会变成 1，AE 里画出来一样。
- **以前的问题**：导入器只认 1 和 3，2 在“打开项目”报告里记成“value BAE does not support; kept as AE data”，那条路径按默认方向画。2 本来就画得和 1 一样，所以画面没错，只是报告里多出大量这一条。
- **依据**：实测（2026-12-20，AE 26.2.1，从零搭的 `t31`，`crates/bae-interop-ae/tests/aep/build_t31.jsx`）。每种路径分别设成 1、2、3，加修剪路径和描边，看描边从哪里开始、往哪边走；两条重叠的路径共用一个非零填充，看重叠处是否挖空。2 和 1 处处相同，连逆时针画的自由路径也不会被改成顺时针。做法和数字见 `docs/spec/ae/shapes.md` 的 AE-SHP-014。
  - 测试：`crates/bae-vector/tests/direction.rs` 用实测数字核对 BAE 的画法；`crates/bae-interop-ae/tests/import.rs` 的 `shape_path_directions_import_and_round_trip` 核对导入、导入报告和写回。AE 打开 BAE 写的 `t31` 能另存，另存出来的文件读回和原工程一致。

### 7. 等于默认值的效果参数：文件里不写

- **规则**：AE 保存时，等于默认值的效果参数不写进图层，只在工程里每种效果写一份参数定义（`EfdG` 下的 `parT`：`tdmn` + `pard`）。BAE 导入时按这份定义把缺的参数补上：
  - 数字、角度、复选框、菜单、颜色：定义里的默认值。
  - 点：默认值是图层尺寸的百分比，按图层换算成像素。
  - 图层：默认是“本图层”（`pard` 第 128 字节为 -1）的，补成效果所在的图层；默认是“无”的不补。文件里明确写了“无”的，读成“无”，不会变回本图层。
  - 路径：默认是第几个蒙版（第 64 字节）就补成第几个；图层没有那么多蒙版，就是“无”。
- **以工程里的定义为准，不看插件现在的默认值**：把一个工程的定义改掉几个字节（角度 33、滑块 7、复选框开、颜色绿、点 25%/75%、高斯模糊的方向 3）再用 AE 打开，AE 读出来的就是改后的值。图层和路径例外：改了定义，AE 仍按插件自己的默认值；没被改过的工程里两者一样，BAE 都读定义。
- **`pard` 第 56 字节起的“当前值”不能当默认值**：它只是某一个实例当时的值。唯一例外是运行时才生成的菜单（OCIO 的色彩空间），定义里只有一项，当前值超出菜单范围，这时用当前值，和 AE 读到的一致。
- **以前的问题**：描边、音频波形这类效果的路径变成“无”，什么都不画；表达式引用没写的参数会报找不到；点的默认位置按 640 × 360 算，别的尺寸上位置不对。
- **依据**：
  - 实测（2026-12-22，AE 26.2.1）：效果菜单里能加的 294 个效果各加到一个 600 × 400 的纯色层上（带两个蒙版），什么都不改就保存。AE 用脚本读出的 2992 个参数值，BAE 导入后全部一致。
  - 测试：`crates/bae-interop-ae/tests/import.rs` 的 `parameters_at_their_default_come_in_with_their_value`（t36）和 `mask_parameters_at_their_default_pick_the_effects_default_mask`（t35）。

## 还要核对的

- 更老的工程（AE CC 2018 以前）：手上没有样本。AE 26 只能“另存为”上一个大版本，所以要用实测得到的规则构造测试文件。

## 怎么核对

1. 拿 AE 锁，用 `tools/ae/aectl run` 跑一个只读脚本：打开工程，逐个合成、逐个图层读出 `hasTrackMatte`、`trackMatteType`、`trackMatteLayer`、`isTrackMatte`、`preserveTransparency`、`blendingMode`，以及每个蒙版的 `maskMode`、`inverted`、`maskFeatherFalloff`、`rotoBezier`、扩展和羽化，每个效果“合成选项”里引用的蒙版（`ADBE Effect Mask Parade` 下各项的 `ADBE Effect Path Stream Ref`）。写成 JSON 后不保存关闭。
2. 用 `bae_interop_ae::read_project` 读同一个文件，按合成名和图层序号对齐，逐项比较。
3. 不一致的地方，就是导入器要补的规则。规则写进 `legacy.rs` 和本页，并配一条用从零搭的工程做的测试。
