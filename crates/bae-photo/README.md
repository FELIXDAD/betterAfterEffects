# bae-photo · 像素文档、图层、画笔

BPS（Photoshop 那个拓展包）的数据和命令，不依赖界面、窗口和显卡。怎么存、两个人同时画是什么结果，见 [docs/spec/photo-model.md](../../docs/spec/photo-model.md)。

现在只有定数据模型用的三个测量程序：

| | 量什么 |
|---|---|
| `cargo bench -p bae-photo --bench brush` | 画的时候每帧多少，处理器画和显卡画各一遍；连画十秒，边画边缩放，三万见方的文档 |
| `cargo bench -p bae-photo --bench tiles` | 一笔画完存下来多少：块切多大、怎么压、撤销多久 |
| `cargo bench -p bae-photo --bench window` | 真的窗口里，从笔的位置到屏幕亮多久（只有 Mac，窗口要看得见） |
