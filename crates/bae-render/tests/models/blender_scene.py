"""One small scene built from nothing in Blender and written as GLB, FBX and Alembic (CC0).

    pip install bpy; python export.py <folder>

A striped box on a turned stand, a post that two bones bend, a ball a shape key
flattens, a camera and a lamp. 24 frames a second, one second.
"""
import math, os, sys
import bpy

out = os.path.abspath(sys.argv[1])
os.makedirs(out, exist_ok=True)
bpy.ops.wm.read_factory_settings(use_empty=True)
scene = bpy.context.scene
scene.render.fps = 24
scene.frame_start, scene.frame_end = 1, 25


def material(name, color, picture=None, metal=0.0, rough=0.6):
    m = bpy.data.materials.new(name)
    m.use_nodes = True
    bsdf = m.node_tree.nodes["Principled BSDF"]
    bsdf.inputs["Base Color"].default_value = (*color, 1)
    bsdf.inputs["Metallic"].default_value = metal
    bsdf.inputs["Roughness"].default_value = rough
    if picture:
        t = m.node_tree.nodes.new("ShaderNodeTexImage")
        t.image = picture
        m.node_tree.links.new(t.outputs["Color"], bsdf.inputs["Base Color"])
    return m


stripes = bpy.data.images.new("stripes", 32, 32)
px = []
for y in range(32):
    for x in range(32):
        px += (0.9, 0.2, 0.1, 1) if (x // 4) % 2 == 0 and y > 8 else (0.95, 0.9, 0.7, 1) if y > 8 else (0.1, 0.3, 0.6, 1)
stripes.pixels = px
stripes.filepath_raw = os.path.join(out, "stripes.png")
stripes.file_format = "PNG"
stripes.save()
stripes.pack()


def new(add, name, *materials, **where):
    add(**where)
    o = bpy.context.object
    o.name = o.data.name = name
    for m in materials:
        o.data.materials.append(m)
    return o


def key(o, path, frames):
    for f, v in frames:
        setattr(o, path, v)
        o.keyframe_insert(path, frame=f)


stand = bpy.data.objects.new("Stand", None)
scene.collection.objects.link(stand)
stand.location, stand.rotation_euler, stand.scale = (-1.2, 0, 0), (0, 0, math.radians(20)), (1, 1, 1.2)
box = new(bpy.ops.mesh.primitive_cube_add, "Box", material("Stripes", (1, 1, 1), stripes), material("Lid", (0.1, 0.5, 0.2)), size=0.8, location=(0, 0, 0.5))
box.data.polygons[max(range(6), key=lambda i: box.data.polygons[i].normal.z)].material_index = 1
box.parent = stand
key(box, "rotation_euler", [(1, (0, 0, 0)), (25, (0, 0, math.pi / 2))])

post = new(bpy.ops.mesh.primitive_cylinder_add, "Post", material("Post", (0.8, 0.45, 0.1)), vertices=12, radius=0.2, depth=2.0, location=(0.2, 0, 1.0))
bpy.ops.object.mode_set(mode="EDIT")
bpy.ops.mesh.select_all(action="SELECT")
bpy.ops.mesh.subdivide(number_cuts=3)
bpy.ops.object.mode_set(mode="OBJECT")
for p in post.data.polygons:
    p.use_smooth = abs(p.normal.z) < 0.5
rig = bpy.data.objects.new("Rig", bpy.data.armatures.new("Rig"))
scene.collection.objects.link(rig)
bpy.context.view_layer.objects.active = rig
bpy.ops.object.mode_set(mode="EDIT")
low = rig.data.edit_bones.new("Low")
low.head, low.tail = (0.2, 0, 0), (0.2, 0, 1)
high = rig.data.edit_bones.new("High")
high.head, high.tail, high.parent = (0.2, 0, 1), (0.2, 0, 2), low
bpy.ops.object.mode_set(mode="OBJECT")
for name, w in (("Low", lambda z: 1 - z), ("High", lambda z: z)):
    g = post.vertex_groups.new(name=name)
    for v in post.data.vertices:
        g.add([v.index], min(max(w((v.co.z + 0.4) / 0.8), 0.0), 1.0), "REPLACE")
post.modifiers.new("Rig", "ARMATURE").object = rig
post.parent = rig
bone = rig.pose.bones["High"]
bone.rotation_mode = "XYZ"
for f, a in ((1, 0), (13, 60), (25, 0)):
    bone.rotation_euler = (math.radians(a), 0, 0)
    bone.keyframe_insert("rotation_euler", frame=f)

ball = new(bpy.ops.mesh.primitive_uv_sphere_add, "Ball", material("Ball", (0.2, 0.3, 0.8), metal=0.0, rough=0.4), segments=16, ring_count=8, radius=0.5, location=(1.5, 0, 0.5))
bpy.ops.object.shade_smooth()
ball.shape_key_add(name="Basis")
flat = ball.shape_key_add(name="Flat")
for v in flat.data:
    v.co.z *= 0.3
for f, w in ((1, 0.0), (13, 1.0), (25, 0.0)):
    flat.value = w
    flat.keyframe_insert("value", frame=f)

cam = bpy.data.objects.new("Eye", bpy.data.cameras.new("Eye"))
cam.location, cam.rotation_euler = (0, -8, 2), (math.radians(80), 0, 0)
lamp = bpy.data.objects.new("Lamp", bpy.data.lights.new("Lamp", "POINT"))
lamp.location = (3, -3, 4)
for o in (cam, lamp):
    scene.collection.objects.link(o)

scene.frame_set(1)
bpy.ops.export_scene.gltf(filepath=os.path.join(out, "blender.glb"), export_format="GLB", export_animation_mode="SCENE", export_anim_scene_split_object=False, export_anim_slide_to_zero=True, export_cameras=True, export_lights=True)
bpy.ops.export_scene.fbx(filepath=os.path.join(out, "blender.fbx"), path_mode="COPY", embed_textures=True, bake_anim_use_all_actions=False, bake_anim_use_nla_strips=False)
bpy.ops.wm.alembic_export(filepath=os.path.join(out, "blender.abc"), start=1, end=25, as_background_job=False, uvs=True, normals=True, face_sets=True, vcolors=True)
# The number of vertices changes from frame to frame.
bpy.ops.object.select_all(action="DESELECT")
grow = new(bpy.ops.mesh.primitive_grid_add, "Grow", material("Grow", (0.3, 0.7, 0.4)), x_subdivisions=8, y_subdivisions=8, size=2, location=(0, 0, 0))
b = grow.modifiers.new("Build", "BUILD")
b.frame_start, b.frame_duration = 1, 24
bpy.ops.object.select_all(action="DESELECT")
grow.select_set(True)
bpy.ops.wm.alembic_export(filepath=os.path.join(out, "changing.abc"), start=1, end=25, as_background_job=False, selected=True, uvs=True, normals=True, face_sets=True)
print("blender", bpy.app.version_string, {f: os.path.getsize(os.path.join(out, f)) for f in sorted(os.listdir(out))})
