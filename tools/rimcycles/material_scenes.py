"""Generate small independent Blender scenes to exercise the material converter."""
from pathlib import Path
import sys

import bpy

sys.dont_write_bytecode = True
sys.path.insert(0, str(Path(__file__).resolve().parent))
import export_scene


def tile(tree, shader):
    noise = tree.nodes.new("ShaderNodeTexNoise")
    noise.inputs["Scale"].default_value = 7.0
    ramp = tree.nodes.new("ShaderNodeValToRGB")
    ramp.color_ramp.elements[0].color = (0.01, 0.04, 0.12, 1)
    ramp.color_ramp.elements[1].color = (0.3, 0.68, 0.84, 1)
    bump = tree.nodes.new("ShaderNodeBump")
    bump.inputs["Strength"].default_value = 0.22
    bump.inputs["Distance"].default_value = 0.012
    shader.inputs["Coat Weight"].default_value = 0.4
    tree.links.new(noise.outputs["Fac"], ramp.inputs["Fac"])
    tree.links.new(noise.outputs["Fac"], bump.inputs["Height"])
    tree.links.new(ramp.outputs["Color"], shader.inputs["Base Color"])
    tree.links.new(bump.outputs["Normal"], shader.inputs["Normal"])


def shades(tree, shader):
    # Shader to RGB only runs in EEVEE. Keep its upstream color in Cycles.
    shader_to_rgb = tree.nodes.new("ShaderNodeShaderToRGB")
    diffuse = tree.nodes.new("ShaderNodeBsdfDiffuse")
    checker = tree.nodes.new("ShaderNodeTexChecker")
    checker.inputs["Color1"].default_value = (0.2, 0.02, 0.08, 1)
    checker.inputs["Color2"].default_value = (0.9, 0.56, 0.2, 1)
    tree.links.new(checker.outputs["Color"], diffuse.inputs["Color"])
    tree.links.new(diffuse.outputs["BSDF"], shader_to_rgb.inputs["Shader"])
    tree.links.new(shader_to_rgb.outputs["Color"], shader.inputs["Base Color"])
    shader.inputs["Metallic"].default_value = 0.35


def main():
    mode, folder = sys.argv[sys.argv.index("--") + 1:]
    if mode not in {"tile", "shades"}:
        raise ValueError("Choose tile or shades")
    cube = bpy.data.objects["Cube"]
    if mode == "shades":
        bpy.data.objects.remove(cube, do_unlink=True)
        bpy.ops.mesh.primitive_uv_sphere_add(segments=48, ring_count=24, radius=1.65)
        obj = bpy.context.active_object
        bpy.ops.object.shade_smooth()
    else:
        obj = cube
        bevel = obj.modifiers.new("Rounded corners", "BEVEL")
        bevel.width = 0.14
        bevel.segments = 4
    material = bpy.data.materials.new(mode)
    if material.node_tree is None:
        material.use_nodes = True
    tree = material.node_tree
    (tile if mode == "tile" else shades)(tree, tree.nodes["Principled BSDF"])
    obj.data.materials.clear()
    obj.data.materials.append(material)
    # A second named material exercises paint and undo in both fixtures.
    z = -1.15 if mode == "tile" else -1.8
    bpy.ops.mesh.primitive_cube_add(location=(0, 0, z), scale=(1.65, 1.65, .15))
    accent = bpy.data.materials.new("Accent")
    if accent.node_tree is None:
        accent.use_nodes = True
    accent.node_tree.nodes["Principled BSDF"].inputs["Base Color"].default_value = (.01, .8, .06, 1)
    bpy.context.active_object.data.materials.append(accent)
    bpy.context.view_layer.update()
    sys.argv = [sys.argv[0], "--", "--out", folder]
    export_scene.main()


if __name__ == "__main__":
    main()
