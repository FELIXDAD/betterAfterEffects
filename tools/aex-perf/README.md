# aex-perf：AE 插件效果在 AE 和 BAE 里的速度对比

同一个合成、同一个效果（按 matchName 指定）、同样的参数，分别在本机的 After Effects（渲染队列）和 BAE（`bae render`）里渲染成 8 位 TIFF 序列，记每次渲染的总时间、逐帧完成时间、机器负载，以及两边画面的差别。方法和结果见 `docs/perf.md` 第 7 节。

这里只有脚本，不含任何插件、预设或第三方素材；素材由 `gen_footage.py` 生成。插件、AE 和它们渲染出的画面都不要提交。

## 文件

| 文件 | 作用 |
|---|---|
| `gen_footage.py` | 生成 PNG 序列（彩色渐变条带加高亮块，每帧平移，任何一帧都不能复用上一帧）。 |
| `build_comp.jsx` | 建合成：导入序列、加图层、按 matchName 加效果、可选给一个参数打两个关键帧。AE 和 BAE 跑同一个脚本（BAE 经 `bae mcp` 的 `script_run`）。 |
| `ae_render.jsx` | AE 一侧：新建工程、选渲染器（Metal / 仅软件）、开关多帧渲染（只影响这次渲染）、清缓存、渲染队列输出 TIFF、计时。渲染完把新工程的默认渲染器设回 Metal（给工程设渲染器会改变 AE 新建工程的默认值）。 |
| `bench.py` | 总控：每轮交替顺序跑 AE 和 BAE，每轮前等机器安静，负载高的轮次重跑，结果按行写成 JSON。 |
| `tiffdiff.py` | 两张 8 位 TIFF 的大致像素差。 |
| `timing_summary.py` | 汇总 BAE 一次渲染的插件计时日志（见下）。 |

## 用法

```sh
# 效果清单：matchName，可选一个要打关键帧的参数（参数的 matchName 是 "<效果>-<四位参数 id>"）
cat > /private/tmp/aex-perf/effects.json <<'JSON'
[{"match": "S_Glow", "anim": {"match": "S_Glow-0050", "from": 2, "to": 3}}]
JSON

# AE 只有一个实例：整组测量放在 aectl lock 里
tools/ae/aectl lock -- python3 tools/aex-perf/bench.py \
  --bae /path/to/BAE.app/Contents/MacOS/bae --bae-home /private/tmp/aex-perf/home \
  --effects /private/tmp/aex-perf/effects.json --sizes 1080 --depths 8 --rounds 3 \
  --apps ae,aeoff,bae --out /private/tmp/aex-perf/results.jsonl
```

- `--apps`：`ae`（多帧渲染开，Metal）、`aeoff`（关）、`aesw` / `aeswoff`（仅软件）、`bae`。
- `--bae-home`：每个 BAE 构建用自己的 `BAE_HOME`。BAE 按 runner 可执行文件的大小和时间缓存插件描述，换一个构建会重新描述所有插件（几百个插件要十几秒）；共用一个目录时来回换构建每次都要重来。
- 结果是 30 帧的总时间（AE 是渲染队列 `render()` 前后的时间，BAE 是 `--json` 的 `total_ms`）。两边都要减去不加效果的基线（自动跑，`--no-baseline` 关掉）才是效果本身的代价。`steady_ms` 是第 5 帧以后按文件完成时间算的每帧时间。
- 已知：AE 26.2 里有个别效果在多帧渲染打开时会卡死（渲染线程拿着插件自己的锁去等 AE 的参数锁），用 `--ae-no-mfr <matchName>` 让它们只在关掉多帧渲染时跑。卡住的 AE 要用 `aectl stop --force` 结束。

## BAE 一帧的时间拆分

```sh
BAE_AEX_TIMING=1 bae render <工程> --comp <合成> --frames all -o out/f_####.tif \
  --log 'warn,bae_aex::timing=debug' 2> timing.log
python3 tools/aex-perf/timing_summary.py timing.log
```

- `bae_aex::timing`（BAE 一侧，debug 级）：每帧的“提前渲染的帧的启动”“GPU 把像素写进帧内存”“插件在 runner 里”“读出输出”，取用提前渲染的帧时等了多久，runner 启动加载用了多久，预渲染（求边界）每次多久。
- `BAE_AEX_TIMING=1`（runner 一侧）：插件每个命令（`SMART_PRE_RENDER`、`SMART_RENDER`、`SEQUENCE_SETUP`……）在插件里花的时间，和整个渲染请求的时间。
- `BAE_AEX_RUNNERS=<n>`：提前渲染用几个 runner（测量用；默认按核数和内存算）。
