# 滤镜与调整的下拉框 · Filters and Adjustments

Photoshop 27.3.1 · Windows 11 专业版 26200 · 简体中文 · 2026-12-27。实测 12 条。

11 个窗口，12 个下拉框。RGB 8 位，普通像素层，无选区。逐项读展开前、展开时和 Esc 收起后的索引，三次一致。整窗取消，历史不变。下表按点击顺序排列。通道里的四个 Alt 键位来自窗口提示，本次没有按。下拉项英文为对照译名。预设、用户内容及依选中对象变化的其他列表未测。

以屏幕左上角记录点击点、框与弹层位置。行框、文字边界和选中色块相对弹层。按 144 DPI 折算为 100% 像素。边框 #0078D7，底色 #FFFFFF。系统字体度量见 JSON，实际中文替补字体没看清。

- 001 至 006 的列表紧贴输入框底部，左右对齐。行高 16 px，字体接口返回 NSimSun-18030，高 12 px。选中底色 #0F64D2，首行选中高 15.33 px，其他实测行高 16 px。
- 007 至 012 的列表比原框左缘向右偏 0.67 px，顶边比原框下沿高 1.33 px。行高 17.33 px，字体接口返回 Tahoma，高 8 px。选中底色 #0078D4，高 16 px，最后一个行框下沿到弹层外缘为 4 px，含边框。

[filter-lists.json](filter-lists.json) 与下表同序。

| 编号 | 前提 | 操作 | 结果 |
| --- | --- | --- | --- |
| PS-FILTERLIST-001 | 特殊模糊 · Smart Blur，品质 · Quality | 单击屏幕 (1346.0, 724.0)，按 Esc 收起 | 3 项，选中原始第 1 行“低”。收起后索引不变。 |
| PS-FILTERLIST-002 | 特殊模糊 · Smart Blur，模式 · Mode | 单击屏幕 (1346.0, 762.0)，按 Esc 收起 | 3 项，选中原始第 1 行“正常”。收起后索引不变。 |
| PS-FILTERLIST-003 | 波纹 · Ripple，大小 · Size | 单击屏幕 (1270.0, 702.67)，按 Esc 收起 | 3 项，选中原始第 2 行“中”。收起后索引不变。 |
| PS-FILTERLIST-004 | 球面化 · Spherize，模式 · Mode | 单击屏幕 (1258.0, 702.67)，按 Esc 收起 | 3 项，选中原始第 1 行“正常”。收起后索引不变。 |
| PS-FILTERLIST-005 | 水波 · ZigZag，样式 · Style | 单击屏幕 (1276.0, 736.67)，按 Esc 收起 | 3 项，选中原始第 3 行“水池波纹”。收起后索引不变。 |
| PS-FILTERLIST-006 | 铜版雕刻 · Mezzotint，类型 · Type | 单击屏幕 (1322.0, 669.33)，按 Esc 收起 | 10 项，选中原始第 1 行“精细点”。收起后索引不变。 |
| PS-FILTERLIST-007 | 最大值 · Maximum，保留 · Preserve | 单击屏幕 (1234.0, 666.67)，按 Esc 收起 | 2 项，选中原始第 1 行“方形”。收起后索引不变。 |
| PS-FILTERLIST-008 | 最小值 · Minimum，保留 · Preserve | 单击屏幕 (1234.0, 666.67)，按 Esc 收起 | 2 项，选中原始第 1 行“方形”。收起后索引不变。 |
| PS-FILTERLIST-009 | 智能锐化 · Smart Sharpen，移去 · Remove | 单击屏幕 (1390.0, 537.33)，按 Esc 收起 | 3 项，选中原始第 2 行“镜头模糊”。收起后索引不变。 |
| PS-FILTERLIST-010 | 色阶 · Levels，通道 · Channel | 单击屏幕 (1246.0, 397.33)，按 Esc 收起 | 4 项，选中原始第 1 行“RGB”。收起后索引不变。 |
| PS-FILTERLIST-011 | 曲线 · Curves，通道 · Channel | 单击屏幕 (1132.0, 371.33)，按 Esc 收起 | 4 项，选中原始第 1 行“RGB”。收起后索引不变。 |
| PS-FILTERLIST-012 | 渐变映射 · Gradient Map，方法 · Method | 单击屏幕 (1186.0, 553.33)，按 Esc 收起 | 5 项，选中原始第 4 行“平滑”。收起后索引不变。 |

覆盖 `ps:menu/filter-d522`、`ps:filter/filter-d522`、`ps:menu/filter-d527`、`ps:filter/filter-d527`、`ps:menu/filter-d534`、`ps:filter/filter-d534`、`ps:menu/filter-d535`、`ps:filter/filter-d535`、`ps:menu/filter-d576`、`ps:filter/filter-d576`、`ps:menu/filter-d609`、`ps:filter/filter-d609`、`ps:menu/filter-d610`、`ps:filter/filter-d610`、`ps:menu/filter-d543`、`ps:filter/filter-d543`、`ps:menu/image-1801`、`ps:filter/image-1801`、`ps:menu/image-1802`、`ps:filter/image-1802`、`ps:menu/image-3062`、`ps:filter/image-3062`。

## 展开顺序

✓ 为选中，／为分隔行。分隔行也占一行。JSON 索引从 0 开始。

| 编号 | 窗口与字段 | 宽 × 高（px） | 从上到下 |
| --- | --- | --- | --- |
| PS-FILTERLIST-001 | 特殊模糊 · 品质 | 202.0 × 49.33 | ✓ 低、中、高 |
| PS-FILTERLIST-002 | 特殊模糊 · 模式 | 202.0 × 49.33 | ✓ 正常、仅限边缘、叠加边缘 |
| PS-FILTERLIST-003 | 波纹 · 大小 | 130.0 × 49.33 | 小、✓ 中、大 |
| PS-FILTERLIST-004 | 球面化 · 模式 | 150.0 × 49.33 | ✓ 正常、水平优先、垂直优先 |
| PS-FILTERLIST-005 | 水波 · 样式 | 150.0 × 49.33 | 围绕中心、从中心向外、✓ 水池波纹 |
| PS-FILTERLIST-006 | 铜版雕刻 · 类型 | 200.0 × 193.33 | ✓ 精细点、中等点、粒状点、粗网点 ／ 短直线、中长直线、长直线 ／ 短描边、中长描边、长描边 |
| PS-FILTERLIST-007 | 最大值 · 保留 | 56.0 × 39.33 | ✓ 方形、圆度 |
| PS-FILTERLIST-008 | 最小值 · 保留 | 56.0 × 39.33 | ✓ 方形、圆度 |
| PS-FILTERLIST-009 | 智能锐化 · 移去 | 82.67 × 56.67 | 高斯模糊、✓ 镜头模糊、动感模糊 |
| PS-FILTERLIST-010 | 色阶 · 通道 | 98.0 × 74.0 | ✓ RGB Alt+2、红 Alt+3、绿 Alt+4、蓝 Alt+5 |
| PS-FILTERLIST-011 | 曲线 · 通道 | 108.67 × 74.0 | ✓ RGB Alt+2、红 Alt+3、绿 Alt+4、蓝 Alt+5 |
| PS-FILTERLIST-012 | 渐变映射 · 方法 | 69.33 × 91.33 | 可感知、线性、古典、✓ 平滑、条纹 |
