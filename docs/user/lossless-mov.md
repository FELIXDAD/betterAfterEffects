# 无损 MOV（QuickTime Animation）

对应 After Effects 26 渲染队列里的 **无损** / **使用 Alpha 无损耗** 输出模块：写出 QuickTime **Animation**（`rle `）编码的 `.mov`。BAE 在 Windows 与 macOS 上都用自带编解码器读写，不依赖系统是否带 Animation 编码器。

## 导出（渲染队列）

1. 把合成加入 **渲染队列**（例如 Ctrl+M）。
2. 在输出模块模板中选择：
   - **无损** — QuickTime (动画)，RGB；
   - **使用 Alpha 无损耗** — 同上，带 Alpha（直通 alpha）。
3. 也可在输出模块里把格式设为 **QuickTime (动画)**（英文：QuickTime (Animation)）。

对照：

| 模板（中文） | 编码 |
|---|---|
| 无损 / 使用 Alpha 无损耗 | QuickTime Animation（每帧关键帧） |
| 高品质 | Apple ProRes 422 |
| 具有 Alpha 的高品质 | Apple ProRes 4444 |

Animation 影片必须是 `.mov`；音频侧为 PCM（不能像普通 H.264 那样配 AAC）。该格式在所有平台均可写出。

## 导入

直接 **文件 ▸ 导入**（或拖入）带 Animation 轨的 `.mov` 即可。BAE 用自有 Animation 解码器在 Windows / macOS 上打开画面；音轨按普通音频源读取。系统自带播放器若没有 Animation 解码器，可能播不出画面，但 BAE 工程内预览与渲染仍可用。

## 适用场景

适合需要**无损、可带 Alpha、跨平台一致**的中间交换或存档。体积通常大于 ProRes / H.264；最终成片更常见的是 **高品质**（ProRes）或 H.264/HEVC 模板。
