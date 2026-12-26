# 图层混合模式 · Blend Modes

Photoshop 27.3.1 · Windows 11 专业版 26200 · 简体中文 · 2026-12-27。PS-BLEND-001 至 135。每种格式逐一设置 27 个模式。115 组设置成功，导出 345 张合成结果，20 组设值被拒绝。没有测试色彩管理切换或 HDR 显示映射。覆盖 `ps:panel/static.layers`、`ps:menu/layer-1331`。

[每项差异和第一个不同像素](blend-modes.json) 按下表逐行、每行按五种格式编号。原始颜色值见文末的 15 张表。

## 填充和不透明度

- full 两项均为 100%。fill 仅把填充设为 50%。opacity 仅把不透明度设为 50%。两种半值的接口回读均为 50.1960784313726%，即 128/255。
- RGB 8 位有八种连续混合结果不同。颜色加深、线性加深、颜色减淡、线性减淡、亮光、线性光、实色混合、差值。CMYK 8 位也有这八种。RGB 16 位的差值在本组输入上完全相同。RGB 32 位的线性减淡只有极小的浮点差别，见 JSON 的 maxDelta。
- 溶解单列。RGB 8 位的 1156 点中，去掉上下层相同的 19 点，半填充有 592 点取上层，半不透明度有 589 点取上层。两次都没有产生第三种颜色。不同点位不直接说明使用了不同的颜色计算式。
- 下表统计半填充与半不透明度之间至少一个通道不同的像素数，最多 1156。拒绝表示该格式下脚本不能把上层设为该模式。没有使用上一个模式的值代替。


| 模式 | 中文 | rgb8 | rgb16 | rgb32 | cmyk8 | lab8 |
| --- | --- | --- | --- | --- | --- | --- |
| NORMAL | 正常 | 0 | 0 | 0 | 0 | 0 |
| DISSOLVE | 溶解 | 581 | 581 | 581 | 582 | 582 |
| DARKEN | 变暗 | 0 | 0 | 0 | 0 | 拒绝 |
| MULTIPLY | 正片叠底 | 0 | 0 | 0 | 0 | 0 |
| COLORBURN | 颜色加深 | 1031 | 1054 | 拒绝 | 990 | 拒绝 |
| LINEARBURN | 线性加深 | 782 | 782 | 拒绝 | 475 | 480 |
| DARKERCOLOR | 深色 | 0 | 0 | 0 | 0 | 0 |
| LIGHTEN | 变亮 | 0 | 0 | 0 | 0 | 拒绝 |
| SCREEN | 滤色 | 0 | 0 | 拒绝 | 0 | 0 |
| COLORDODGE | 颜色减淡 | 1035 | 1056 | 拒绝 | 1058 | 拒绝 |
| LINEARDODGE | 线性减淡 | 793 | 793 | 221 | 919 | 480 |
| LIGHTERCOLOR | 浅色 | 0 | 0 | 0 | 0 | 0 |
| OVERLAY | 叠加 | 0 | 0 | 拒绝 | 0 | 0 |
| SOFTLIGHT | 柔光 | 0 | 0 | 拒绝 | 0 | 0 |
| HARDLIGHT | 强光 | 0 | 0 | 拒绝 | 0 | 0 |
| VIVIDLIGHT | 亮光 | 1052 | 1062 | 拒绝 | 1073 | 1050 |
| LINEARLIGHT | 线性光 | 986 | 726 | 拒绝 | 1053 | 962 |
| PINLIGHT | 点光 | 0 | 0 | 拒绝 | 0 | 0 |
| HARDMIX | 实色混合 | 1081 | 1088 | 拒绝 | 1084 | 1156 |
| DIFFERENCE | 差值 | 793 | 0 | 0 | 919 | 拒绝 |
| EXCLUSION | 排除 | 0 | 0 | 拒绝 | 0 | 拒绝 |
| SUBTRACT | 减去 | 0 | 0 | 0 | 0 | 拒绝 |
| DIVIDE | 划分 | 0 | 0 | 0 | 0 | 拒绝 |
| HUE | 色相 | 0 | 0 | 0 | 0 | 0 |
| SATURATION | 饱和度 | 0 | 0 | 0 | 0 | 0 |
| COLORBLEND | 颜色 | 0 | 0 | 0 | 0 | 0 |
| LUMINOSITY | 明度 | 0 | 0 | 0 | 0 | 0 |

## 逐像素对照

34 × 34 px。左上为两条灰阶相交，右上为底层灰阶和上层彩色，下方左侧为底层彩色和上层灰阶，右下为两条彩色渐变。底层从左至右，上层从上至下。每隔 17 像素重新开始一次，端点均保留。每条数据的 x、y 从 0 开始，base、top 是 Photoshop 存回的下层和上层颜色。所有输入层已逐通道核对，正常模式满值也与上层逐点一致。

通道间用 / 分开。RGB 8 位和 16 位分别为 0–255、0–65535。RGB 32 位为原始单精度浮点数，保留 9 位有效数字，允许超过 1。CMYK 按 PSD 反相字节存，255 表示该色版无墨。Lab 依次为亮度字节、带 128 偏置的 a、b。未进行屏幕取色或转换到 sRGB。

先用 [blend.py](../../../../tools/ps/blend.py) 生成输入，再通过 [probe.jsx](../../../../tools/ps/probe.jsx) 调用 [blend.jsx](../../../../tools/ps/blend.jsx)。[blend_tables.py](../../../../tools/ps/blend_tables.py) 读回存盘通道。未公开任何 PSD 或图像。

| 格式 | 满值 | 半填充 | 半不透明度 |
| --- | --- | --- | --- |
| rgb8 | [full](blend-rgb8-full.csv) | [fill](blend-rgb8-fill.csv) | [opacity](blend-rgb8-opacity.csv) |
| rgb16 | [full](blend-rgb16-full.csv) | [fill](blend-rgb16-fill.csv) | [opacity](blend-rgb16-opacity.csv) |
| rgb32 | [full](blend-rgb32-full.csv) | [fill](blend-rgb32-fill.csv) | [opacity](blend-rgb32-opacity.csv) |
| cmyk8 | [full](blend-cmyk8-full.csv) | [fill](blend-cmyk8-fill.csv) | [opacity](blend-cmyk8-opacity.csv) |
| lab8 | [full](blend-lab8-full.csv) | [fill](blend-lab8-fill.csv) | [opacity](blend-lab8-opacity.csv) |
