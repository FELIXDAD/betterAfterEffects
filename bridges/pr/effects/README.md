# 在真的 Premiere 里问每个效果和过渡

`docs/spec/pr/effects-transitions.md` 附录里的视频效果和过渡，逐个加一次：里面叫什么、有哪些参数；过渡把两张图变成什么。用的是 [`../check`](../check/README.md) 的那套办法：自己打开、自己跑、自己关，每一步有时限，不用人看着。估计 15–25 分钟，不到 1 MB；结果大约 60 MB。

```
powershell -NoProfile -ExecutionPolicy Bypass -File run.ps1 -NoAfterEffects
```

要 Premiere 2026，已经登录，跑之前关着；文件夹路径只用英文，跑的时候屏幕不要锁。跑完交回整个 `results`。中间断了可以只跑剩下的：`-Only places_3,places_4`。

| 步骤 | 要知道什么 |
| --- | --- |
| `lists` | 效果和过渡的名字 |
| `effects_0` … `effects_7` | 每个效果加在一个片段上：它的标识，参数的名字、顺序和初始值 |
| `places_0` … `places_5` | 每个过渡加在两段之间。两张图的红、绿写着自己的位置，蓝写着是哪张图：看得出每个像素从哪里来。常用的导 15 帧，其余 3 帧 |
| `tones_0` … `tones_2` | 常用的过渡，一张左右渐变，一张上下渐变：任意两个数混成什么 |
| `alone_in_*`、`alone_out_*` | 常用的过渡，只有一边有片段 |
| `mixed` | 两段的混合模式不同时，溶解按哪一个 |
| `save` | 存一份工程：参数编号在里面 |

## 做这个文件夹（在 Mac 上）

```sh
bridges/pr/effects/footage.sh FOOTAGE
cargo run -p bae-interop-edit --example premiere_effects -- FOOTAGE OUT
bridges/pr/effects/pack.py PACKAGE --footage FOOTAGE --project OUT/effects.prproj
```
