# 镜头滤镜与液化的下拉框 · Filter Lists

Photoshop 27.3.1 · Windows 11 专业版 26200 · 简体中文 · 2026-12-27。实测 5 条。

RGB 8 位，1280 × 900，普通像素层，无选区。实测 4 个大窗口的 5 个下拉列表、24 项。英文为对照译名。每次只展开一个，按 Esc 收起。展开前后和收起后选中行一致。关闭大窗口后历史不变。未测试设备配置文件列表。

以屏幕左上角记录点击点、框与弹层位置。控件、文字边界和选中色块相对弹层。按 144 DPI 折算为 100% 像素。边框 #0078D7，底色 #FFFFFF，选中底 #0F64D2。行高 16 px，系统字体 NSimSun-18030，高 12 px。所有列表均与原框左右对齐，顶部紧贴原框下沿。

[lens-filter-lists.json](lens-filter-lists.json) 与下表同序。

| 编号 | 前提 | 操作 | 结果 |
| --- | --- | --- | --- |
| PS-LENSFILTERLIST-001 | 镜头模糊 · Lens Blur，源 · Source | 单击屏幕 (2518.0, 193.33)，按 Esc 收起 | 3 项，选中原始第 1 行“无”。收起后索引不变。 |
| PS-LENSFILTERLIST-002 | 镜头模糊 · Lens Blur，形状 · Shape | 单击屏幕 (2518.0, 350.0)，按 Esc 收起 | 6 项，选中原始第 4 行“六边形（6）”。收起后索引不变。 |
| PS-LENSFILTERLIST-003 | 自适应广角 · Adaptive Wide Angle，校正 · Correction | 单击屏幕 (2423.33, 130.0)，按 Esc 收起 | 4 项，选中原始第 1 行“鱼眼”。收起后索引不变。 |
| PS-LENSFILTERLIST-004 | 镜头校正 · Lens Correction，边缘 · Edge | 单击屏幕 (2512.0, 284.0)，按 Esc 收起 | 4 项，选中原始第 2 行“透明度”。收起后索引不变。 |
| PS-LENSFILTERLIST-005 | 液化 · Liquify，蒙版颜色 · Mask Color | 单击屏幕 (2515.33, 428.0)，按 Esc 收起 | 7 项，选中原始第 1 行“红色”。收起后索引不变。 |

覆盖 `ps:menu/filter-d519`、`ps:filter/filter-d519`、`ps:menu/filter-d487`、`ps:filter/filter-d487`、`ps:menu/filter-d489`、`ps:filter/filter-d489`、`ps:menu/filter-d490`、`ps:filter/filter-d490`。

## 展开顺序

✓ 为选中。JSON 索引从 0 开始。

| 编号 | 窗口与字段 | 宽 × 高（px） | 从上到下 |
| --- | --- | --- | --- |
| PS-LENSFILTERLIST-001 | 镜头模糊 · 源 | 120.0 × 49.33 | ✓ 无、透明度、图层蒙版 |
| PS-LENSFILTERLIST-002 | 镜头模糊 · 形状 | 120.0 × 97.33 | 三角形（3）、方形（4）、五边形（5）、✓ 六边形（6）、七边形（7）、八边形（8） |
| PS-LENSFILTERLIST-003 | 自适应广角 · 校正 | 100.0 × 65.33 | ✓ 鱼眼、透视、自动、完整球面 |
| PS-LENSFILTERLIST-004 | 镜头校正 · 边缘 | 174.67 × 65.33 | 边缘扩展、✓ 透明度、黑色、白色 |
| PS-LENSFILTERLIST-005 | 液化 · 蒙版颜色 | 244.0 × 113.33 | ✓ 红色、黄色、绿色、青色、蓝色、洋红、灰色 |
