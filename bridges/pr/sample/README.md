# 在真的 Premiere 里采样

`docs/spec/pr/edit-model.md` 第 0 节里“还没有证据的”，和清单里标“待核”的剪辑动作，问一次真的 Premiere。用的是 [`../check`](../check/README.md) 的那套办法：自己打开、自己跑、自己关，每一步有时限，不用人看着。大约 6–8 分钟，3 MB。

```
powershell -NoProfile -ExecutionPolicy Bypass -File run.ps1 -NoAfterEffects
```

要 Premiere 2026，已经登录，跑之前关着；文件夹路径只用英文，跑的时候屏幕不要锁。跑完交回 `results`，里面都是文字（画面和声音当场读成数字就删了），另有几张截图。

| 步骤 | 要知道什么 |
| --- | --- |
| `run_23976`、`run_25`、`run_2997`、`run_60` | 四种帧率的素材放进四种序列，100%、50%、33.33%、90.5%，正放倒放，每一帧显示素材的第几帧。素材每帧写着自己的编号 |
| `volume` | 两个音量关键帧之间，声音怎么走 |
| `edges` | 片段用到素材开头之前、结尾之后显示什么；嵌套序列呢 |
| `ripple_delete`、`ripple_delete_free`、`remove`、`lift`、`extract` | 别的同步轨道挡着时，后面的内容移多少；链接的声音跟不跟 |
| `insert`、`overwrite` | 横跨插入点的片段切不切开；被盖住一半的过渡还在不在 |
| `razor` | 切开以后关键帧在不在、补不补；两半还链不链着 |
| `trim_end`、`trim_start`、`move_away` | 修掉或移走带过渡的片段，过渡变成什么样 |
| `nest_quiet`、`nest_loud` | 把没有声音、有声音的序列放上去，出不出音频片段 |
| `submix`、`captions`、`hold` | 子混音轨、七种字幕格式、帧定格在工程文件里怎么写 |
| 菜单 | 菜单栏的全部层级和命令编号。只读，不打开也不点 |

每个动作各有一条一样的序列：V1、A1 上三段链接着的 4 秒片段，V2 上两个标题，A2 上一条铺满的音乐。

## 做这个文件夹（在 Mac 上）

```sh
bridges/pr/sample/footage.sh FOOTAGE
cargo run -p bae-interop-edit --example premiere_sample -- FOOTAGE OUT
bridges/pr/sample/pack.py PACKAGE --footage FOOTAGE --project OUT/sample.prproj
```
