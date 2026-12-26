# bae-draw · 文档、画板和图

BAI（我们自己的 Illustrator）的数据、查询和命令，不依赖界面和 GPU。数据模型见 [`docs/spec/draw-model.md`](../../docs/spec/draw-model.md)，类型和属性表在 `crates/bae-model/src/schema/draw.rs`。

| | 作用 |
|---|---|
| `query::drawings`、`drawing_info`、`artboards`、`artboard_info`、`layers` | 工程里有哪些文档，文档里有哪些画板、图层 |
| `query::shown` | `source` 指向文档、画板或顶层图层时，要画的是哪份文档的哪一块。BAE 的图层、BPR 的片段都用它 |
| `query::artwork`、`mask` | 图层、编组里有什么，最上面的在前；取消过的编组算不在 |
| `look::items` | 外观里有哪些填色、描边，从上到下 |

命令（`drawing.*`、`artboard.*`、`art.*`）和画好的树在后面的 PR。
