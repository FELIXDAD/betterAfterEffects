# 图层的名字和它的素材（AE 26.2.1，macOS，2026-12-24）

用脚本量的：每一步之后读 `layer.name`、`layer.isNameSet` 和 `layer.source.name`。三个合成 Alpha、Beta、C，图层在 C 里。

| 做法 | 图层名 | isNameSet | 素材 |
|---|---|---|---|
| 新放进来 | Alpha | false | Alpha |
| 再替换成 Beta | Beta | false | Beta |
| 给图层设名字 “Alpha”，和素材同名 | Alpha | true | Alpha |
| 再替换成 Beta | **Alpha** | true | Beta |
| 设名字 “Own”，再替换 | Own | true | Beta |
| 名字清空（`layer.name = ""`） | Beta（素材的名字） | false | Beta |
| 素材是 Alpha，设名字 “Beta”，再替换成 Beta | Beta | true | Beta |
| 给素材改名，图层没设过名字 | 跟着改 | false | 新名字 |
| 给素材改名，图层设过名字（和素材同名也算） | 不变 | true | 新名字 |

**设过名字的图层，名字一直是它自己的，哪怕和素材一样；没设过的，跟着素材。**

BAE：图层名和素材名一样、又是自己设的，记在图层的 `ae:isNameSet` 上（`.aep` 里也有这一项，读写都带着）。脚本的 `layer.name`、时间轴里改名都走命令 `layer.set_name`。给素材改名时，没设过名字的图层在 BAE 里还不会跟着改。

## 工作灰度系数（`app.project.workingGamma`）

新项目是 2.4。只收 2.2 和 2.4（`"2.2"`、2.2000001 也行）；别的报错，值不变：

- 2.3：“无法设置“workingGamma”。值是 2,30。只能为 2.2 或 2.4。”
- "a"：“无法设置“workingGamma”。a 不是数字。”
