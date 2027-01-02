"""Run in Blender background mode. Export the render depsgraph without saving the .blend."""
import argparse
import base64
import json
import math
import shutil
import struct
import sys
import tempfile
import traceback
from pathlib import Path
from xml.etree import ElementTree as ET

import bpy
import numpy as np
from mathutils import Matrix

sys.dont_write_bytecode = True
sys.path.insert(0, str(Path(__file__).resolve().parent))
from shader_export import Textures, element, graph, transform


def integers(*values):
    return struct.pack(f"<{len(values)}I", *values)


def array(items, field, width=1, dtype="<f4"):
    values = np.empty(len(items) * width, dtype=dtype)
    items.foreach_get(field, values)
    return values.reshape(-1, width)


def mesh_data(output, mesh, slots, attributes):
    mesh.calc_loop_triangles()
    faces = mesh.loop_triangles
    output.write(integers(len(slots), *slots, len(mesh.vertices), len(faces)))
    positions = array(mesh.vertices, "co", 3)
    positions.tofile(output)
    offset = np.asarray(mesh.texspace_location, dtype="<f4")
    scale = np.array(mesh.texspace_size, dtype="<f4")
    scale[scale == 0] = 1
    ((positions - offset) / (2 * scale) + .5).tofile(output)
    array(faces, "vertices", 3, "<i4").tofile(output)
    corners = array(faces, "loops", 3, "<i4").reshape(-1)
    array(mesh.corner_normals, "vector", 3)[corners].tofile(output)
    material = array(faces, "material_index", 1, "<i4")
    np.clip(material, 0, len(slots) - 1).tofile(output)
    array(faces, "use_smooth", 1, "?").astype("<u4").tofile(output)
    layers = sorted(mesh.uv_layers, key=lambda layer: not layer.active_render)
    output.write(integers(len(layers)))
    for layer in layers:
        name = layer.name.encode()
        output.write(integers(len(name)) + name)
        array(layer.uv, "vector", 2)[corners].tofile(output)
    fields = [attr for attr in mesh.attributes if attr.name in attributes]
    output.write(integers(len(fields)))
    for field in fields:
        if field.data_type != "FLOAT":
            raise ValueError(f"Unsupported attribute {field.name} ({field.data_type})")
        name = field.name.encode()
        values = array(field.data, "value")
        if field.domain == "CORNER":
            values = values[corners]
        if field.domain == "FACE":
            values = values[array(faces, "polygon_index", 1, "<i4").reshape(-1)]
        domain = ["POINT", "CORNER", "FACE"].index(field.domain)
        output.write(integers(len(name)) + name + integers(domain))
        values.tofile(output)
    return len(faces)


def camera_and_settings(root, scene):
    obj = scene.camera
    if not obj or obj.data.type not in {"ORTHO", "PERSP"}:
        raise ValueError("Select a scene with a perspective or orthographic camera")
    cam = obj.data
    frame = cam.view_frame(scene=scene)
    x, y = [v.x for v in frame], [v.y for v in frame]
    ortho = cam.type == "ORTHO"
    half = 1.0 if ortho else min(max(x) - min(x), max(y) - min(y)) * .5
    m = obj.matrix_world.normalized() @ Matrix.Diagonal((1, 1, -1, 1))
    dof = cam.dof
    focus = dof.focus_distance
    if dof.focus_object:
        focus = abs((dof.focus_object.matrix_world.translation - m.translation).dot(m.col[2].xyz))
    aperture = cam.lens * .0005 / dof.aperture_fstop if dof.use_dof else 0
    element(root, "camera", matrix=transform(m), camera_type="orthograph" if ortho else "perspective",
            nearclip=cam.clip_start, farclip=cam.clip_end, fov=2 * math.atan2(half, abs(frame[0].z)),
            aperturesize=aperture, focaldistance=focus, blades=dof.aperture_blades,
            bladesrotation=dof.aperture_rotation, aperture_ratio=dof.aperture_ratio,
            sensorwidth=cam.sensor_width * .001, sensorheight=cam.sensor_height * .001,
            **{"viewplane.left": min(x) / half, "viewplane.right": max(x) / half,
               "viewplane.bottom": min(y) / half, "viewplane.top": max(y) / half})
    c = scene.cycles
    element(root, "integrator", max_bounce=c.max_bounces, max_diffuse_bounce=c.diffuse_bounces,
            max_glossy_bounce=c.glossy_bounces, max_transmission_bounce=c.transmission_bounces,
            max_volume_bounce=c.volume_bounces, transparent_max_bounce=c.transparent_max_bounces,
            sample_clamp_direct=c.sample_clamp_direct, sample_clamp_indirect=c.sample_clamp_indirect,
            filter_glossy=c.blur_glossy, caustics_reflective=c.caustics_reflective,
            caustics_refractive=c.caustics_refractive, seed=c.seed, use_light_tree=c.use_light_tree,
            use_adaptive_sampling=c.use_adaptive_sampling, adaptive_threshold=c.adaptive_threshold,
            adaptive_min_samples=c.adaptive_min_samples)
    element(root, "background", transparent=scene.render.film_transparent,
            transparent_glass=scene.cycles.film_transparent_glass)


def object_data(parent, obj, inst):
    mask = 128
    for bit, prop in [(1, "camera"), (2, "transmission"), (4, "diffuse"),
                      (8, "glossy"), (16, "volume_scatter"), (96, "shadow")]:
        if getattr(obj, "visible_" + prop):
            mask |= bit
    if obj.type == "LIGHT":
        mask &= ~1
    element(parent, "object", tfm=transform(inst.matrix_world), color=obj.color[:3], alpha=obj.color[3],
            visibility=mask, use_holdout=obj.is_holdout, is_shadow_catcher=obj.is_shadow_catcher,
            random_id=inst.random_id & 0xffffffff, pass_id=obj.pass_index)


def lamp_data(root, obj, inst, shader):
    light = obj.data
    kind = ["POINT", "SPOT", "SUN", "AREA"].index(light.type)
    lamp = element(root, "lamp", type=kind)
    object_data(lamp, obj, inst)
    if light.node_tree:
        lamp.set("shader", str(shader(light)))
    strength = light.energy * 2 ** light.exposure
    opts = dict(strength=[x * strength for x in light.color], cast_shadow=light.use_shadow,
                normalize=light.normalize, use_mis=light.cycles.use_multiple_importance_sampling,
                max_bounces=light.cycles.max_bounces)
    if kind in {0, 1}:
        opts["radius"] = light.shadow_soft_size
        if kind == 1:
            opts.update(angle=light.spot_size, smooth=light.spot_blend)
    elif kind == 2:
        opts["angle"] = light.angle
    else:
        opts.update(sizeu=light.size, sizev=light.size_y if light.shape in {"RECTANGLE", "ELLIPSE"} else light.size,
                    ellipse=light.shape in {"DISK", "ELLIPSE"}, spread=light.spread)
    element(lamp, "light", **opts)


def export(depsgraph, folder):
    scene = depsgraph.scene_eval
    root = ET.Element("scene", objects="1")
    textures = Textures(folder)
    camera_and_settings(root, scene)
    graph(element(root, "world"), scene.world, textures, "OUTPUT_WORLD")
    materials = {}
    attributes = {}
    meshes = {}
    index = {}

    def shader(owner):
        if owner not in materials:
            materials[owner] = len(materials)
            entry = element(root, "shader")
            light = isinstance(owner, bpy.types.Light)
            if owner and not light:
                entry.set("name", owner.name)
                element(entry, "settings", pass_id=owner.pass_index,
                        use_transparent_shadow=owner.use_transparent_shadow,
                        displacement_method={"BUMP": "bump", "DISPLACEMENT": "true",
                                             "BOTH": "both"}[owner.displacement_method])
            graph(entry, owner, textures, "OUTPUT_LIGHT" if light else "OUTPUT_MATERIAL")
            attributes[materials[owner]] = {v.get("attribute") for v in
                                            entry.findall("node[@type='attribute']/values")}
        return materials[owner]

    triangles = 0
    with tempfile.TemporaryFile(dir=folder) as geometry:
        for inst in depsgraph.object_instances:
            obj = inst.object
            if not inst.show_self:
                continue
            if obj.type == "LIGHT":
                lamp_data(root, obj, inst, shader)
                continue
            if obj.type not in {"MESH", "CURVE", "SURFACE", "FONT", "META"}:
                if obj.type in {"VOLUME", "POINTCLOUD", "CURVES"}:
                    raise ValueError(f"Unsupported geometry {obj.type}")
                continue
            slots = tuple(shader(slot.material) for slot in obj.material_slots) or (shader(None),)
            key = (obj.data.as_pointer(), slots)
            if key not in meshes:
                converted = obj.type != "MESH"
                mesh = obj.to_mesh() if converted else obj.data
                try:
                    if not mesh or not mesh.polygons:
                        continue
                    meshes[key] = len(meshes)
                    fields = set().union(*(attributes[i] for i in slots))
                    triangles += mesh_data(geometry, mesh, slots, fields)
                finally:
                    if converted:
                        obj.to_mesh_clear()
            object_data(element(root, "instance", name=obj.name, mesh=meshes[key]), obj, inst)
            # A compact prefix lets the GLB reader validate bindings without
            # loading the geometry or parsing the entire shader graph.
            names = [s.material.name if s.material else "" for s in obj.material_slots] or [""]
            index[obj.name] = names if obj.name not in index else None
        unique = {key: value for key, value in index.items() if value is not None}
        root.set("index", base64.b64encode(json.dumps(unique, ensure_ascii=False).encode()).decode())
        xml = ET.tostring(root, encoding="utf-8")
        geometry.seek(0)
        target = folder / "scene.rim"
        with target.with_suffix(".part").open("wb") as out:
            out.write(b"RSC1" + integers(len(xml)) + xml + integers(len(meshes)))
            shutil.copyfileobj(geometry, out, 1 << 20)
        target.with_suffix(".part").replace(target)
    for node, replacement in sorted(textures.approximations):
        print(f"RIM_APPROX {node} -> {replacement}", flush=True)
    print("EXPORTED", scene.name, len(meshes), "meshes", triangles, "triangles",
          len(root.findall("instance")), "instances", len(materials), "shaders",
          len(root.findall(".//node")), "nodes", len(textures.paths), "textures", flush=True)


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--out", required=True, type=Path)
    parser.add_argument("--scene")
    parser.add_argument("--layer")
    parser.add_argument("--width", type=int, default=1920)
    parser.add_argument("--height", type=int, default=1080)
    args = parser.parse_args(sys.argv[sys.argv.index("--") + 1:])
    scene = bpy.data.scenes[args.scene] if args.scene else bpy.context.scene
    layer = args.layer or next(v.name for v in scene.view_layers if v.use)
    args.out.mkdir(exist_ok=True, parents=True)
    result = []

    class SceneExport(bpy.types.RenderEngine):
        bl_idname = "RIM_SCENE_EXPORT"
        bl_label = "Cycles scene export"

        def render(self, depsgraph):
            try:
                export(depsgraph, args.out)
                result.append(True)
            except Exception:
                traceback.print_exc()
                result.append(False)

    bpy.utils.register_class(SceneExport)
    scene.render.resolution_x = args.width
    scene.render.resolution_y = args.height
    scene.render.resolution_percentage = 100
    scene.render.use_compositing = False
    scene.render.use_sequencer = False
    scene.render.engine = SceneExport.bl_idname
    bpy.ops.render.render(scene=scene.name, layer=layer, write_still=False)
    if result != [True]:
        raise RuntimeError("Scene conversion failed")


if __name__ == "__main__":
    main()
