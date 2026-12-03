# 05 · 矢量与文字

| 项 | 内容 |
|---|---|
| 分支 | `render/vector-text` |
| Orca 工作区 | `bae-05-vector-text` |
| 阶段 | P1 |
| 依赖 | 02、04（图层源接口） |
| 负责目录 | `crates/bae-vector/`、`crates/bae-text/` |

## 目标

在 GPU 上渲染矢量和文字，同时覆盖 AE 形状图层/文字图层和 Ai 的矢量能力，是"打通 Ai 与 AE"的技术基础。

## 要做

- **Vello 集成**：路径、填充、描边、线性/径向渐变、虚线、线帽和连接、奇偶/非零填充规则；渲染结果作为图层源接入 04。
- **AE 形状操作器**（按使用频率分批）：修剪路径、中继器、位移路径、圆角、合并路径、扭转、Z 字形、摆动路径、收缩和膨胀。
- **Ai 矢量能力**：路径布尔运算（路径查找器）、复合路径、剪切蒙版、描边对齐（内侧/居中/外侧）；之后再做可变宽度描边、任意形状渐变。
- **文字**：用 parley 排版；点文字和段落文字；字符和段落属性与 AE 对齐（字距、行距、基线偏移、全部大写等）；中文和中英混排；系统字体枚举（fontique）；竖排放到后面。
- **文字动画器**（AE Text Animator）：范围选择器（起点、终点、偏移、形状、缓和）、摆动选择器，以及按字符/单词/行应用属性。求值部分与 03 协调。
- **编辑几何**：命中测试、路径锚点和手柄的编辑 API，给 13 的钢笔工具、直接选择工具使用。

## 对外接口

- 形状/文字图层源（实现 04 的图层源 trait）。
- 路径几何 API（布尔运算、偏移、命中测试），给 13 和 16 使用。

## 验收

- 1000 条复杂路径的画面 1080p 实时渲染。
- 修剪路径、中继器、布尔运算与 AE/Ai 结果对比的 golden image 测试。
- 中文段落排版正确，系统字体能正常列出和使用。

## 不做

- 绘制工具的界面（13）、Ai 文件解析（16）。

## 进度

**2026-11-20**

- PR A `[interface] vector`：`crates/bae-vector`。路径几何（AE 顶点形式 ↔ kurbo）、矩形/椭圆/多边星形（AE 顶点顺序）、填充/描边/渐变参数、形状树（从 03 的 `EvaluatedLayer.contents` 解析）、显示列表 `VectorScene`（AE 运算顺序、组变换、隔离组不透明度、合成顺序、边界、哈希）、修剪路径；`render` feature：Vello 编码、共享 `VelloRenderer`、`ShapeSource`/`ShapeProvider`（`bae.shape`）。GPU 测试逐像素检查。bae-render 加了 `LayerSource::bounds()` 默认方法（见 04 的请求一节）。
- PR A 已合并（#48）。
- PR B `[interface] text`：`crates/bae-text`。系统字体枚举与 PostScript 名匹配（缺失字体用默认字体代替）、parley 排版：点文字和段落文字的 AE 定位（基线原点、左/中/右、两端对齐、行距、字符间距、基线偏移、全部大写、仿粗体/斜体、段落溢出）、拉丁字体里的中文回退到系统中文字体、中文换行避头尾；结果类型 `TextLayout`（字形、行、逐字符信息、边界）；`render` feature：Vello 字形绘制（逐字符填充/描边顺序）、`TextSource`/`TextProvider`（`bae.text`）。给 02 留了 `TextDocument` 补充请求。
- #49 rebase 到含 #44/#74 的 dev：GPU 测试改走 04 的 `bae_render::testing`（`render_source` / `read_pixels`），bae-text 的 Vello 测试在软件适配器上跳过。

**2026-11-21**

- PR D：**没有显卡的 Windows 不再崩溃**。`VelloRenderer` 按适配器选后端：软件适配器（WARP）上不创建 Vello GPU 管线，改用 `vello_cpu`（epaint 已链接的同一版本，不新增 crate）栅格化后上传纹理；文字用 skrifa 字形轮廓走同一路径。`BAE_VECTOR_RENDERER=cpu|gpu` 可强制。CPU 与 Vello 在硬件适配器上逐像素对比（平均差 < 1%），CPU 测试在 WARP 上也跑。对比时发现并修好了 Vello 路径仿斜体方向反了（Vello 的字形变换在字体空间 y 向上）。应用里注册了 `TextProvider`（文字图层能在应用里画出来）。崩溃根因（Vello 还是 WARP 的着色器 JIT）待 Windows 实机用 `vello_gpu_stages` 诊断测试确认。
- 下一步：#54（基准与样张）rebase、Ready；之后形状操作器（中继器、位移路径、圆角……）、路径布尔与命中测试 API（给 13/16）、文字动画器。

- [x] Vello 图层源（形状）
- [ ] 形状操作器第一批（修剪路径已完成；中继器、位移路径、圆角等待做）
- [ ] 路径布尔与编辑几何
- [x] 文字排版（点文字、段落文字、中文回退；逐字符样式等 02 补充 TextDocument）
- [x] M1 文字动画器：正方形范围、相加、四种计数依据、六种逐字符动画属性。其他形状、缓动、摆动选择器留待后续。

**2026-11-24**：`text/animators` 接通模型命令、关键帧和表达式求值、Vello 与 CPU 渲染。AE 26.2.1 的位置和不透明度参考帧在 `crates/bae-text/tests/ae/golden/`。界面工作流可调用 `text.create_animator` 创建组，再使用通用属性命令。

**2026-11-24 · `vector/shape-operators`**：形状树已接入合并路径五种模式、位移路径、收缩和膨胀、中继器、圆角、扭转、摆动路径和锯齿。AE 26.2.1 的参数探针、21 张参考帧和角度/密度网格脚本在 `crates/bae-vector/tests/ae/`，逐像素误差见 crate README。摆动噪声和扭转曲线拟合仍有可测差异。09fe9cc0 可用 `prim.create` 创建指定位置的 `ShapeOperator`，通过 `attr.set` 写入 `match_name` 和参数，通过 `key.set` 添加关键帧。

**2026-11-26 · 文字图层富文本**　源文本及其保持型关键帧保存字符样式区间和段落样式。排版、绘制和表达式范围接口见 #641。查看器选区接入 #407 的字符及段落面板，同一选区也用于属性面板。未选中文字时编辑整层。表达式补全接口已交给 47a46c16。

## 请求（其他工作流在这里留言）

### 2026-12-03 · 变换文字的笔画与硬投影覆盖

二维未加图层蒙版的文字按当前预览网格直接栅格化字形。整纹素平移复用纹理，亚像素平移重新计算轮廓覆盖。AE 26.2.1 从空工程运行 `crates/bae-effects/tests/ae/text_shadow_coverage.jsx` 可生成第 45 帧的透明、实黑和实白底对照。距离 21、方向 135°、柔和度 0 的投影在 Full、Half、Third 和 Quarter 每轴分别移动 14、7、4、3 个原生纹素。5090 上同编码的实拍合成第 45 帧，投影 Alpha 的阈值掩模交并比由 94.61% 提高到 99.50%，黑底开关投影改变的 RGB 像素数与 AE 均为 0。
