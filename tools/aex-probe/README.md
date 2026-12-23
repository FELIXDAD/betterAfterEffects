# 探针：AE 给插件的每一样，BAE 答得和 AE 一样吗

一个我们自己写的 AE 效果，把插件能问宿主的都问一遍，回答写成一行一条。同一个文件在 AE 和 BAE 里各跑一遍，自动比。照公开文档和 `after-effects-sys` 的声明写，没有 Adobe 的代码。

```
python3 tools/aex-probe/run.py bae          # 编译，在 BAE 里跑
python3 tools/aex-probe/run.py ae           # 在 AE 里跑（macOS，经 tools/ae/aectl；跑完把插件拿掉）
python3 tools/aex-probe/run.py diff [名字…]  # 比；不写名字时每个名字最多列 3 条
```

结果在 `target/aex-probe/`：`ae.txt`、`bae.txt`，图在 `ae/`、`bae/`。宿主中途停掉时，`ae.at` 里是当时正在问的那一组。

- 每组一个文件：`src/groups/<组>.rs`，入口 `pub fn ask(m: &mut Moment<'_>)`，在 `src/groups.rs` 的 `GROUPS` 里加一行。每条命令都会叫到每一组，自己挑。
- 记一条：`m.note("utils.colorCB.Luminance", "red 8bit", err, value)`。名字和 `docs/spec/aex-interface.tsv` 一致；命令、场景、时间、位深、分辨率自动加上；不要写地址，用 `null(p)`。
- 场景：`scene.js`，AE 和 BAE 用同一份脚本搭，在末尾接着加。
- 参数：`src/params.rs`，在末尾接着加；标志：`src/flags.rs`。
- `used.tsv`：装了的插件实际用到哪些，被几个插件用到。先量排在前面的。
