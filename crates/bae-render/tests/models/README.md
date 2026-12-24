# 三维模型测试文件

除了最后几个，全部由 `make_models.py` 从零生成（只用 Python 标准库），没有用任何第三方模型或素材，按 CC0 放弃权利。
重新生成：`python3 make_models.py .`

| 文件 | 内容 |
| --- | --- |
| `box.glb`、`box_cm/m/inch/zup.fbx` | 同一个六色方块，单位分别是米、厘米、米、英寸，最后一个 Z 轴朝上 |
| `tree.fbx` | 放在转过、缩放过的父级下 |
| `clips.fbx` | 两个动画片段：Move（2 秒）、Turn（1 秒） |
| `skin*.fbx/.glb` | 两根骨骼的柱子；`turned` 的上骨骼在文件里停在 45 度 |
| `shape_key*.fbx/.glb` | 形状键；`half` 在文件里停在 50% |
| `picture_*.fbx` | 贴图在文件里、在旁边、找不到、带底色 |
| `grey`、`half_diffuse`、`see_through`、`glowing.fbx` | 材质的颜色、漫反射强度、透明、自发光 |
| `colors_camera_light.fbx` | 顶点色，另有一台摄像机和一盏灯 |
| `alone`、`parent_even`、`parent_uneven`、`parents_two` 的 `.fbx/.glb` | 一个方块，单独放，或者放在转过、缩放过的父级下；由 `blender_parents.py` 用 Blender 4.5 命令行从零搭好再导出，同样是 CC0 |
