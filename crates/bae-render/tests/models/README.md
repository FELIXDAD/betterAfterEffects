# 三维模型测试文件

除了最后几个，FBX 和 GLB 由 `make_models.py`、Alembic 由 `make_abc.py` 从零生成（只用 Python 标准库），没有用任何第三方模型或素材，按 CC0 放弃权利。
重新生成：`python3 make_models.py . && python3 make_abc.py .`

`blender_scene.py` 用 Blender 命令行搭一个小场景，再导出成三种格式（`pip install bpy`，`python3 blender_scene.py .`），同样是 CC0。

| 文件 | 内容 |
| --- | --- |
| `box.glb`、`box_cm/m/inch/zup.fbx` | 同一个六色方块，单位分别是米、厘米、米、英寸，最后一个 Z 轴朝上 |
| `tree.fbx` | 放在转过、缩放过的父级下 |
| `clips.fbx` | 两个动画片段：Move（2 秒）、Turn（1 秒） |
| `skin*.fbx/.glb` | 两根骨骼的柱子；`turned` 的上骨骼在文件里停在 45 度 |
| `shape_key*.fbx/.glb` | 形状键；`half` 在文件里停在 50% |
| `picture_*.fbx` | 贴图在文件里、在旁边、找不到、带底色 |
| `grey`、`half_diffuse`、`see_through`、`glowing.fbx` | 材质的颜色、漫反射强度、透明、自发光 |
| `moves*.abc` | 方块一秒移动 4 个单位，两个面组；采样时间分别是均匀、列表、循环 |
| `grows_and_hides.abc` | 细分曲面，每个点都在动，没有法线，后半段隐藏 |
| `parameters.abc` | 每个角的 UV、每个面的颜色、每个点的法线 |
| `changing.abc` | 每帧面数不同，Blender 4.5 导出（`blender_scene.py`） |
| `blender.glb/.fbx/.abc` | 同一个小场景：转动的方块、骨骼弯的柱子、形状键压扁的球；Blender 4.5 导出（`blender_scene.py`） |
| `colors_camera_light.fbx` | 顶点色，另有一台摄像机和一盏灯 |
| `alone`、`parent_even`、`parent_uneven`、`parents_two` 的 `.fbx/.glb` | 一个方块，单独放，或者放在转过、缩放过的父级下；由 `blender_parents.py` 用 Blender 4.5 命令行从零搭好再导出，同样是 CC0 |
