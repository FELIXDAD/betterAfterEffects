# BAI、BPR 做了多少

> `python3 tools/packs/progress.py --write` 从代码里数出来的，不要手改。
> 怎么在代码里标，见 [packs.md](packs.md) 第 8 节；每天并 `dev` 的时候更新一次。

| 清单 | 条数 | 做完 | 一部分 | 没做 | 不做 |
|---|---:|---:|---:|---:|---:|
| Illustrator 菜单命令 | 629 | 0 | 18 | 605 | 6 |
| Illustrator 工具 | 91 | 0 | 0 | 91 | 0 |
| Illustrator 面板 | 52 | 0 | 0 | 52 | 0 |
| Illustrator 效果 | 119 | 0 | 0 | 119 | 0 |
| Illustrator 脚本属性 | 779 | 0 | 0 | 779 | 0 |
| Illustrator 脚本方法 | 231 | 0 | 0 | 231 | 0 |
| Premiere 功能条目 | 228 | 0 | 20 | 208 | 0 |
| Premiere 菜单命令 | 还没采 | | | | |
| Premiere 工具 | 还没采 | | | | |
| Premiere 面板 | 还没采 | | | | |

## 做了一部分的，差什么

- `ai:menu/ReArrange Artboards`（对象 ▸ 画板 ▸ 重新排列画板）：the command only, no menu item and dialog
- `ai:menu/Transform3`（对象 ▸ 变换 ▸ 分别变换...）：the command only, no dialog
- `ai:menu/group`（对象 ▸ 编组）：the command only, no menu item
- `ai:menu/hide`（对象 ▸ 隐藏 ▸ 所选对象）：the command only, no menu item
- `ai:menu/lock`（对象 ▸ 锁定 ▸ 所选对象）：the command only, no menu item
- `ai:menu/makeMask`（对象 ▸ 剪切蒙版 ▸ 建立）：the command only, no menu item
- `ai:menu/new`（文件 ▸ 新建...）：the command only, no dialog and no presets
- `ai:menu/releaseMask`（对象 ▸ 剪切蒙版 ▸ 释放）：the command only, no menu item
- `ai:menu/sendBackward`（对象 ▸ 排列 ▸ 后移一层）：the command only, no menu item
- `ai:menu/sendForward`（对象 ▸ 排列 ▸ 前移一层）：the command only, no menu item
- `ai:menu/sendToBack`（对象 ▸ 排列 ▸ 置于底层）：the command only, no menu item
- `ai:menu/sendToFront`（对象 ▸ 排列 ▸ 置于顶层）：the command only, no menu item
- `ai:menu/transformmove`（对象 ▸ 变换 ▸ 移动...）：the command only, no dialog
- `ai:menu/transformreflect`（对象 ▸ 变换 ▸ 镜像...）：the command only, no dialog
- `ai:menu/transformrotate`（对象 ▸ 变换 ▸ 旋转...）：the command only, no dialog
- `ai:menu/transformscale`（对象 ▸ 变换 ▸ 缩放...）：the command only, no dialog
- `ai:menu/transformshear`（对象 ▸ 变换 ▸ 倾斜...）：the command only, no dialog
- `ai:menu/ungroup`（对象 ▸ 取消编组）：the command only, no menu item
- `pr:feature/PR-PRJ-022`（新建序列与序列预设（New Sequence / Sequence Presets））：no presets, no dialog
- `pr:feature/PR-TL-002`（添加和删除轨道（Add / Delete Tracks））：no dialog, empty tracks are not found and removed together
- `pr:feature/PR-TL-003`（轨道头开关（Track Header Controls））：the command only, no track headers yet
- `pr:feature/PR-TL-008`（插入编辑（Insert））：the command only; what Premiere does with transitions on the way is not measured
- `pr:feature/PR-TL-009`（覆盖编辑（Overwrite））：the command only; what Premiere does with transitions on the way is not measured
- `pr:feature/PR-TL-011`（清除与波纹删除（Clear / Ripple Delete））：the command only; how far Premiere closes a gap when a track in step has no room is not measured
- `pr:feature/PR-TL-013`（锁定轨道（Lock Track））：the command only
- `pr:feature/PR-TL-015`（源修补（Source Patching））：one picture and one sound track, no more channels
- `pr:feature/PR-TL-016`（同步锁定（Sync Lock））：the command only; how far Premiere closes a gap when a track in step has no room is not measured
- `pr:feature/PR-TL-018`（常规修剪（Regular Trim with Selection Tool））：the command only, no tool yet
- `pr:feature/PR-TL-019`（波纹编辑（Ripple Edit Tool, B））：the command only, no tool yet
- `pr:feature/PR-TL-020`（滚动编辑（Rolling Edit Tool, N））：the command only, no tool yet
- `pr:feature/PR-TL-023`（外滑（Slip Tool, Y））：the command only, no tool yet
- `pr:feature/PR-TL-024`（内滑（Slide Tool, U））：the command only, no tool yet
- `pr:feature/PR-TL-026`（剃刀与添加编辑（Razor Tool, C / Add Edit））：the command only, no tool yet
- `pr:feature/PR-TL-028`（移动与微移（Move / Nudge））：the command only, no dragging and no keys
- `pr:feature/PR-TL-029`（插入移动与交换（Rearrange / Swap））：moves and makes room, does not swap
- `pr:feature/PR-TL-034`（链接与链接选择项（Link / Unlink / Linked Selection））：the command only, no Linked Selection switch
- `pr:feature/PR-TL-036`（嵌套（Nest））：the command only, no dialog for the name
- `pr:feature/PR-TL-038`（速度/持续时间（Speed/Duration））：the command only; no pitch, no frame interpolation

## 不做的

- `ai:menu/GenAIConsolidatedBleed`（对象 ▸ 生成式 ▸ 打印出血）：生成式 AI，靠 Adobe 的服务器
- `ai:menu/GenAIConsolidatedGenerateVectors`（对象 ▸ 生成式 ▸ 生成矢量...）：生成式 AI，靠 Adobe 的服务器
- `ai:menu/GenAIConsolidatedPatterns`（对象 ▸ 图案 ▸ 生成图案）：生成式 AI，靠 Adobe 的服务器
- `ai:menu/GenAIConsolidatedRecolor`（对象 ▸ 生成式 ▸ 生成式重新着色）：生成式 AI，靠 Adobe 的服务器
- `ai:menu/GenAIConsolidatedShapeFill`（对象 ▸ 生成式 ▸ 生成式形状填充…）：生成式 AI，靠 Adobe 的服务器
- `ai:menu/GenAIConsolidatedVariations`（对象 ▸ 生成式 ▸ 生成历史记录）：生成式 AI，靠 Adobe 的服务器
