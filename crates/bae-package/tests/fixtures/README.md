# 项目面板找回离线素材

## AE 26 与 BAE 的同工程对照

在 Windows 的 AE 26 中新建合成并引用下表八项素材。保存并关闭工程后移动素材目录，重开工程，在项目面板选中 A，按 Ctrl+H 并选择 `relocated/selected/key.png`。AE 的提示为额外找到 5 项。对照实验改用脚本 `FootageItem.replace` 时，只恢复 A。

BAE 的验收测试在 Mac 上打开同一份 `project/fixture.aep`，其 SHA-256 为 `994b36384677a522ef0901ad305bd44e7cbada2f7113dc8e98d0f41769979688`。测试使用项目面板的「替换素材 → 文件」菜单，向文件选择器提供上述文件。仓库中只包含测试代码与独立夹具生成脚本。

| 项目项 | 预期和 AE 窗口实得 | BAE 项目面板实得 |
| --- | --- | --- |
| A | 手动定位 `selected/key.png` | 同一路径 |
| B | 自动找到 `selected/peer.png` | 同一路径 |
| C | 自动找到 `selected/sub/child.png` | 同一路径 |
| E | 自动找到 `selected/dupe.png` | 同一路径 |
| F | 自动找到 `other/dupe.png` | 同一路径，与 E 分开 |
| S | 自动找到 `seq/f_0001.png`，三帧、30 fps、0.1 秒 | 重开后按顺序解码 0001、0002、0003，像素依次为红、绿、蓝，帧率与时长一致 |
| D | 工程旁的 `project/adjacent.png` 已在线 | 原引用保持在线 |
| A00042 | Windows 测试账户可读的 NAS 素材，定位前后均在线 | 引用逐字段保持一致，Mac 测试未读取 NAS 内容 |

BAE 一次撤销恢复八项原始引用，另存为原生工程后重开所得八项引用与定位后相同。持有上述 Windows 夹具时，设置 `BAE_WINDOWS_LOCATE_FIXTURE` 为包含 `project` 和 `relocated` 的目录，执行下面的定向回归。

```sh
cargo test -p bae-shell --lib acceptance::import_preferences::locate_footage::locate_in_the_windows_menu_control_project -- --exact --ignored
```

## 独立复现

1. 运行 `python3 crates/bae-package/tests/fixtures/nearby.py <空目录>`，生成十张离线场景用 PNG、一张在线 PNG 和 `create.jsx`。
2. 在 AE 的空工程运行该脚本。它会新建含九个素材层的合成、以 12 fps 解释三帧序列，并保存为 `project/nearby.aep`。
3. 关闭工程，运行 `python3 crates/bae-package/tests/fixtures/nearby.py <同一目录> move`。脚本会移动合成夹具，保留一份同名图、将一项移到工程旁，并从夹具移除两张图。
4. 用 BAE 打开该 AEP，在项目面板选中 `anchor.png`，执行「替换素材 → 文件」，选取 `relocated/anchor.png`。也可设置 `BAE_LOCATE_FIXTURE` 为该目录，运行下面的验收测试。

```sh
cargo test -p bae-shell --lib acceptance::import_preferences::locate_footage::locate_in_the_ae_control_project -- --exact --ignored
```

| 场景 | BAE 预期与实得 |
| --- | --- |
| 手动和附带定位 | 手动恢复 anchor。额外恢复 sibling、子/child、甲/duplicate、frames/shot_1001 共四项 |
| 同名和确实缺失 | 乙/duplicate 和 missing 继续离线 |
| 工程旁和在线 | 打开 AEP 时已找到 project/near/project，online 仍在原址。两项引用均保持不变 |
| 选中另一序列帧 | 选 1002 后，原引用仍从 1001 开始，同目录静帧一并恢复。12 fps、循环 4 次和忽略 Alpha 在保存、移动整个工程目录、重开后保持一致 |
| 取消和并发编辑 | 文件框取消不改工程，扫描期间取消时放弃整批结果，扫描时工程发生其他编辑则拒绝旧计划 |
| UNC、映射盘和中文目录 | 合成的历史 UNC 和盘符引用均恢复明确的同级、中文子目录和工程旁路径。两个候选、同名来源不明、指纹不符和只剩孤帧的序列继续离线 |

后四类边界另由 `locate_a_sequence_frame_restores_the_missing_sibling_as_one_edit` 与 `nearby_project_and_share_paths_require_one_unambiguous_source` 覆盖，可在没有 AE 的环境运行。

手动定位在后台执行。原路径和路径映射优先，每个候选根只尝试最多五层路径结尾。为识别已能按指纹解析的在线项，整批引用共用一次最多 20,000 个条目、深度 4 的目录扫描。确认序列时每次检查同目录最多 5,000 个条目。打开 AEP 时的项目目录文件名索引只在需要时建立，整个导入共用最多 5,000 个条目。
