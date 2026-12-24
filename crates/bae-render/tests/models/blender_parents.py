"""A cube on its own and under parents, written by Blender (CC0): what the tests of models in layers read.

    pip install bpy; python blender_parents.py <folder>

`parent_even`: an empty at x 1, turned by 30 degrees, twice the size. `parent_uneven`: larger along one axis only.
`parents_two`: another empty in between. `alone`: no parent.
"""
import math, os, sys
import bpy
out = os.path.abspath(sys.argv[1]); os.makedirs(out, exist_ok=True)
for name, scale, chain in (("parent_even", (2, 2, 2), 1), ("parent_uneven", (1, 1, 2), 1), ("parents_two", (2, 2, 2), 2), ("alone", (1, 1, 1), 0)):
    bpy.ops.wm.read_factory_settings(use_empty=True)
    scene = bpy.context.scene
    img = bpy.data.images.new("stripes", 32, 32)
    img.pixels = [c for y in range(32) for x in range(32) for c in ((0.9, 0.2, 0.1, 1) if (x // 8) % 2 == 0 else (0.1, 0.3, 0.8, 1))]
    img.filepath_raw = os.path.join(out, "stripes.png"); img.file_format = "PNG"; img.save(); img.pack()
    m = bpy.data.materials.new("Stripes"); m.use_nodes = True
    t = m.node_tree.nodes.new("ShaderNodeTexImage"); t.image = img
    m.node_tree.links.new(t.outputs["Color"], m.node_tree.nodes["Principled BSDF"].inputs["Base Color"])
    g = bpy.data.materials.new("Lid"); g.use_nodes = True; g.node_tree.nodes["Principled BSDF"].inputs["Base Color"].default_value = (0.1, 0.5, 0.2, 1)
    bpy.ops.mesh.primitive_cube_add(size=1, location=(1 if chain else 0, 0, 0)); box = bpy.context.object
    box.data.materials.append(m); box.data.materials.append(g)
    box.data.polygons[max(range(6), key=lambda i: box.data.polygons[i].normal.z)].material_index = 1
    if chain:
        top = bpy.data.objects.new("Top", None); scene.collection.objects.link(top)
        top.location, top.rotation_euler, top.scale = (1, 0, 0), (0, math.radians(30), 0), scale
        box.parent = top
        if chain == 2:
            arm = bpy.data.objects.new("Arm", None); scene.collection.objects.link(arm)
            arm.location, arm.rotation_euler, arm.parent = (0, 0, 1), (0, 0, math.radians(40)), top
            box.parent = arm
    bpy.context.view_layer.update()
    bpy.ops.export_scene.fbx(filepath=os.path.join(out, name + ".fbx"), path_mode="COPY", embed_textures=True, bake_anim=False)
    bpy.ops.export_scene.gltf(filepath=os.path.join(out, name + ".glb"), export_format="GLB", export_animations=False)
print({f: os.path.getsize(os.path.join(out, f)) for f in sorted(os.listdir(out))})
