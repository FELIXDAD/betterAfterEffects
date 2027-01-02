"""Translate the active Blender shader graphs to Cycles node types and sockets."""
import hashlib
from pathlib import Path
from xml.etree import ElementTree as ET

import bpy


def text(value):
    if isinstance(value, str):
        return value
    if isinstance(value, bool):
        return str(int(value))
    if isinstance(value, (int, float)):
        return format(value, ".9g")
    return " ".join(text(item) for item in value)


def element(parent, tag, **values):
    return ET.SubElement(parent, tag, {k: text(v) for k, v in values.items()})


def transform(matrix):
    return [component for row in list(matrix)[:3] for component in row]


class Textures:
    def __init__(self, folder):
        self.folder = folder
        self.paths = {}
        self.approximations = set()

    def store(self, image):
        if image in self.paths:
            return self.paths[image]
        if not image or image.source != "FILE":
            raise ValueError(f"Expected a still texture, got {image}")
        path = Path(bpy.path.abspath(image.filepath, library=image.library))
        data = image.packed_file.data if image.packed_file else path.read_bytes()
        suffix = path.suffix.lower()
        if not suffix:
            suffix = "." + image.file_format.lower()
        name = "textures/" + hashlib.sha256(data).hexdigest() + suffix
        target = self.folder / name
        target.parent.mkdir(exist_ok=True)
        if not target.exists():
            target.write_bytes(data)
        self.paths[image] = name
        return name


NODE_TYPES = {
    "ADD_SHADER": "add_closure", "MIX_SHADER": "mix_closure", "RGB": "color",
    "BACKGROUND": "background_shader", "TEX_COORD": "texture_coordinate",
    "NEW_GEOMETRY": "geometry", "UVMAP": "uvmap", "CAMERA": "camera_info",
    "BSDF_ANISOTROPIC": "glossy_bsdf", "VECT_MATH": "vector_math",
    "VECT_TRANSFORM": "vector_transform", "VECT_ROTATE": "vector_rotate",
    "RGBTOBW": "rgb_to_bw", "CURVE_RGB": "rgb_curves", "CURVE_VEC": "vector_curves",
    "CURVE_FLOAT": "float_curve", "VALTORGB": "rgb_ramp", "HUE_SAT": "hsv",
    "BRIGHTCONTRAST": "brightness_contrast", "MIX_RGB": "mix", "COMBXYZ": "combine_xyz",
    "SEPXYZ": "separate_xyz", "COMBINE_COLOR": "combine_color", "SEPARATE_COLOR": "separate_color",
    "VOLUME_ABSORPTION": "absorption_volume", "VOLUME_SCATTER": "scatter_volume",
    "PRINCIPLED_VOLUME": "principled_volume", "VERTEX_COLOR": "vertex_color",
    "SUBSURFACE_SCATTERING": "subsurface_scattering", "LIGHT_PATH": "light_path",
    "TEX_WHITE_NOISE": "white_noise_texture", "AMBIENT_OCCLUSION": "ambient_occlusion",
    "BSDF_HAIR_PRINCIPLED": "principled_hair_bsdf", "TEX_IES": "ies_light",
    "VOLUME_COEFFICIENTS": "volume_coefficients", "LIGHT_FALLOFF": "light_falloff",
}

# Registered standalone shader names in the pinned Cycles release. Do not
# infer support merely because a Blender node has a plausible type name.
NATIVE = frozenset("""
    image_texture environment_texture sky_texture gradient_texture noise_texture
    gabor_texture voronoi_texture ies_light white_noise_texture wave_texture
    magic_texture checker_texture brick_texture normal mapping rgb_to_bw metallic_bsdf
    glossy_bsdf glass_bsdf refraction_bsdf toon_bsdf sheen_bsdf diffuse_bsdf
    principled_bsdf translucent_bsdf transparent_bsdf ray_portal_bsdf subsurface_scattering
    emission background_shader holdout ambient_occlusion absorption_volume scatter_volume
    volume_coefficients principled_volume principled_hair_bsdf hair_bsdf geometry
    texture_coordinate uvmap light_path light_falloff object_info particle_info hair_info
    point_info volume_info vertex_color value color add_closure mix_closure invert mix
    mix_color mix_float mix_vector mix_vector_non_uniform combine_color combine_xyz gamma
    brightness_contrast separate_color separate_xyz hsv attribute camera_info fresnel
    layer_weight wireframe wavelength blackbody map_range vector_map_range clamp math
    boolean_math integer_math vector_math vector_rotate vector_transform bump rgb_curves
    vector_curves float_curve rgb_ramp set_normal normal_map radial_tiling tangent bevel
    displacement vector_displacement raycast scene_time
""".split())


def node_type(n):
    if n.type == "MIX":
        if n.data_type == "VECTOR" and n.factor_mode == "NON_UNIFORM":
            return "mix_vector_non_uniform"
        return {"RGBA": "mix_color", "VECTOR": "mix_vector", "FLOAT": "mix_float"}.get(n.data_type)
    if n.type == "MAP_RANGE" and n.data_type == "FLOAT_VECTOR":
        return "vector_map_range"
    if n.type in NODE_TYPES:
        return NODE_TYPES[n.type]
    if n.type.startswith("BSDF_"):
        return n.type[5:].lower() + "_bsdf"
    if n.type.startswith("TEX_"):
        return n.type[4:].lower() + "_texture"
    return n.type.lower()


def settings(n, textures):
    kind = node_type(n)
    opts = {}
    if kind in {"image_texture", "environment_texture"}:
        img = n.image
        opts["filename"] = textures.store(img)
        cs = img.colorspace_settings.name
        if cs not in {"sRGB", "Non-Color", "Linear Rec.709", "Linear", "Raw"}:
            raise ValueError(f"Unsupported image color space {cs}")
        opts.update(colorspace={"sRGB": "__builtin_srgb", "Linear Rec.709": "scene_linear_srgb",
                                "Linear": "scene_linear"}.get(cs, "data"),
                    interpolation=n.interpolation.lower(), projection=n.projection.lower(),
                    alpha_type={"STRAIGHT": "unassociated", "PREMUL": "associated",
                                "NONE": "ignore", "CHANNEL_PACKED": "channel_packed"}[img.alpha_mode])
        if kind == "image_texture":
            opts.update(extension={"REPEAT": "periodic", "EXTEND": "clamp", "CLIP": "black",
                                   "MIRROR": "mirror"}[n.extension], projection_blend=n.projection_blend)
    elif kind == "noise_texture":
        opts.update(dimensions=n.noise_dimensions, use_normalize=n.normalize,
                    type="fBM" if n.noise_type == "FBM" else n.noise_type.lower())
    elif kind == "voronoi_texture":
        opts.update(dimensions=n.voronoi_dimensions, metric=n.distance.lower(),
                    feature=n.feature.lower(), use_normalize=n.normalize)
    elif kind == "wave_texture":
        opts.update(wave_type=n.wave_type.lower(), bands_direction=n.bands_direction.lower(),
                    rings_direction=n.rings_direction.lower(), profile=n.wave_profile.lower())
    elif kind == "gradient_texture":
        opts["gradient_type"] = n.gradient_type.lower()
    elif kind in {"glass_bsdf", "glossy_bsdf", "refraction_bsdf", "principled_bsdf"}:
        opts["distribution"] = n.distribution.lower()
        if kind == "principled_bsdf":
            opts["subsurface_method"] = n.subsurface_method.lower()
    elif kind == "mix":
        opts.update(mix_type=n.blend_type.lower(), use_clamp=n.use_clamp)
    elif n.type == "MIX":
        opts["use_clamp"] = n.clamp_factor
        if kind == "mix_color":
            opts.update(blend_type=n.blend_type.lower(), use_clamp_result=n.clamp_result)
    elif kind in {"vector_math", "math"}:
        opts["math_type"] = n.operation.lower()
        if kind == "math":
            opts["use_clamp"] = n.use_clamp
    elif kind == "texture_coordinate":
        opts["from_dupli"] = n.from_instancer
        if n.object:
            opts.update(use_transform=True, ob_tfm=transform(n.object.matrix_world.inverted_safe()))
    elif kind == "mapping":
        opts["mapping_type"] = n.vector_type.lower()
    elif kind == "uvmap":
        opts.update(attribute=n.uv_map, from_dupli=n.from_instancer)
    elif kind == "normal_map":
        opts.update(space=n.space.lower(), attribute=n.uv_map)
        if hasattr(n, "convention"):
            opts["convention"] = n.convention.lower()
    elif kind == "bump":
        opts.update(invert=n.invert, use_object_space=getattr(n, "use_object_space", False))
    elif kind in {"vector_displacement", "displacement"}:
        opts["space"] = n.space.lower()
    elif kind == "attribute":
        opts["attribute"] = n.attribute_name
    elif kind == "vertex_color":
        opts["layer_name"] = n.layer_name
    elif kind == "ambient_occlusion":
        opts.update(inside=n.inside, only_local=n.only_local, samples=n.samples)
    elif kind in {"map_range", "vector_map_range"}:
        opts["range_type"] = n.interpolation_type.lower()
        opts["clamp" if kind == "map_range" else "use_clamp"] = n.clamp
    elif kind == "clamp":
        opts["clamp_type"] = n.clamp_type.lower()
    elif kind == "color":
        opts["value"] = n.outputs[0].default_value[:3]
    elif kind == "value":
        opts["value"] = n.outputs[0].default_value
    elif kind == "rgb_ramp":
        ramp = n.color_ramp
        table = [ramp.evaluate(i / 255) for i in range(256)]
        opts.update(ramp=[v[:3] for v in table], ramp_alpha=[v[3] for v in table],
                    interpolate=ramp.interpolation != "CONSTANT")
    elif kind in {"rgb_curves", "vector_curves", "float_curve"}:
        mapping = n.mapping
        mapping.initialize()
        low = min(c.points[0].location.x for c in mapping.curves)
        high = max(c.points[-1].location.x for c in mapping.curves)
        table = []
        for i in range(256):
            x = low + (high - low) * i / 255
            if kind == "rgb_curves":
                x = mapping.evaluate(mapping.curves[3], x)
            table.append([mapping.evaluate(c, x) for c in list(mapping.curves)[:3]])
        opts.update(min_x=low, max_x=high, extrapolate=mapping.extend == "EXTRAPOLATED")
        opts["curve" if kind == "float_curve" else "curves"] = table
    elif kind in {"combine_color", "separate_color"}:
        opts["color_type"] = n.mode.lower()
    elif kind == "vector_transform":
        opts.update(transform_type=n.vector_type.lower(), convert_from=n.convert_from.lower(),
                    convert_to=n.convert_to.lower())
    elif kind == "vector_rotate":
        opts.update(rotate_type=n.rotation_type.lower(), invert=n.invert)
    return opts


def port(s):
    kind = s.node.type
    if kind == "MIX":
        return s.identifier.split("_")[0]
    if s.is_output:
        return "Closure" if s.identifier == "Shader" else s.identifier
    if kind in {"MIX_SHADER", "ADD_SHADER"} and s.type == "SHADER":
        return "Closure" + str(1 + list(s.node.inputs).index(s) - int(kind == "MIX_SHADER"))
    if kind in {"MATH", "VECT_MATH", "MIX_RGB"} and s.name in {"Value", "Vector", "Color"}:
        siblings = [p for p in s.node.inputs if p.name == s.name]
        return s.name + str(1 + siblings.index(s))
    return s.identifier


def source(socket, stack):
    """Resolve reroutes, muted nodes and a specific nested group instance."""
    for _ in range(256):
        link = next((link for link in socket.links if link.is_valid and not link.is_muted), None)
        if not link:
            return socket, stack
        out = link.from_socket
        node = out.node
        if node.mute:
            socket = next(l.from_socket for l in node.internal_links if l.to_socket == out)
        elif node.type == "REROUTE":
            socket = node.inputs[0]
        elif node.type == "GROUP":
            active = next(n for n in node.node_tree.nodes if n.type == "GROUP_OUTPUT" and n.is_active_output)
            socket = next(i for i in active.inputs if i.identifier == out.identifier)
            stack += (node,)
        elif node.type == "GROUP_INPUT":
            socket = next(i for i in stack[-1].inputs if i.identifier == out.identifier)
            stack = stack[:-1]
        else:
            return out, stack
    raise ValueError("Cyclic shader group")


def substitute(out, stack):
    """Prefer an upstream signal with the same meaning and data type."""
    node = out.node
    if node.bl_idname == "ShaderNodeShaderToRGB":
        # Cycles has no EEVEE lighting pass at this point in the graph.
        shader, stack = source(node.inputs["Shader"], stack)
        if not shader.is_output:
            return None, stack
        node = shader.node
    candidates = [s for s in node.inputs if s.enabled and s.type == out.type]
    names = [out.name, "Base Color", "Color", "Tint"] if out.type == "RGBA" else [out.name]
    for name in names:
        for socket in candidates:
            if socket.name == name:
                return socket, stack
    if len(candidates) == 1 and out.name != "Alpha":
        return candidates[0], stack
    return None, stack


def graph(parent, owner, textures, output_type):
    tree = owner and owner.node_tree
    root = tree and next((n for n in tree.nodes if n.type == output_type and n.is_active_output
                          and getattr(n, "target", "ALL") in {"ALL", "CYCLES"}), None)
    if not root:
        if output_type == "OUTPUT_WORLD":
            kind, out = "background_shader", "Background"
            values = {"color": owner.color[:] if owner else (0, 0, 0), "strength": 1}
        elif output_type == "OUTPUT_MATERIAL":
            kind, out = "principled_bsdf", "BSDF"
            values = dict(base_color=owner.diffuse_color[:3] if owner else (.8, .8, .8),
                          metallic=owner.metallic if owner else 0, roughness=owner.roughness if owner else .5)
        else:
            raise ValueError(f"No active {output_type}")
        element(element(parent, "node", type=kind), "values", **values)
        element(parent, "link", **{"from": 1, "out": out, "to": 0, "in": "Surface"})
        return
    known = {}
    extra = {}

    def resolve(inp, stack):
        for _ in range(256):
            out, context = source(inp, stack)
            if not out.is_output or node_type(out.node) in NATIVE:
                return out, context
            replacement, stack = substitute(out, context)
            if replacement is None:
                return out, context
            textures.approximations.add((out.node.bl_idname,
                                         f"{replacement.node.bl_idname}.{replacement.identifier}"))
            inp = replacement
        raise ValueError("Cyclic shader substitution")

    def approximate(out, context):
        key = (out, context)
        if key in extra:
            return extra[key]
        if out.type == "SHADER":
            if output_type == "OUTPUT_WORLD":
                kind, port_name = "background_shader", "Background"
                opts = dict(color=owner.color[:], strength=1)
            elif output_type == "OUTPUT_LIGHT":
                kind, port_name = "emission", "Emission"
                opts = dict(color=owner.color[:], strength=1)
            elif out.name == "Volume":
                kind, port_name, opts = "principled_volume", "Volume", {}
            else:
                kind, port_name = "principled_bsdf", "BSDF"
                opts = dict(base_color=owner.diffuse_color[:3],
                            metallic=owner.metallic, roughness=owner.roughness)
        elif out.node.type.startswith("TEX_"):
            kind = "noise_texture"
            port_name = "Color" if out.type == "RGBA" else "Fac"
            opts = {}
        elif out.type in {"RGBA", "VECTOR"}:
            kind, port_name = "color", "Color"
            opts = dict(value=getattr(out, "default_value", (.8, .8, .8))[:3])
        else:
            kind, port_name = "value", "Value"
            value = getattr(out, "default_value", 0)
            opts = dict(value=1 if out.name == "Alpha" else
                        value if isinstance(value, (int, float)) else 0)
        textures.approximations.add((out.node.bl_idname, f"{kind}.{port_name}"))
        element(element(parent, "node", type=kind), "values", **opts)
        extra[key] = (len(known) + len(extra) + 1, port_name)
        return extra[key]

    def visit(node, stack):
        key = (node, stack)
        if key in known:
            return known[key]
        # Sources precede their consumers in the file.
        links, constants = [], []
        for inp in node.inputs:
            if not inp.enabled or inp.type == "CUSTOM":
                continue
            if node == root and inp.name not in {"Surface", "Volume", "Displacement"}:
                continue
            src, context = resolve(inp, stack)
            if src.is_output:
                if node_type(src.node) in NATIVE:
                    origin, output = visit(src.node, context), port(src)
                else:
                    origin, output = approximate(src, context)
                links.append((origin, output, port(inp)))
            elif node != root and src.type != "SHADER" and not src.hide_value and hasattr(src, "default_value"):
                value = src.default_value
                if src.type in {"RGBA", "VECTOR", "ROTATION"}:
                    value = value[:3]
                constants.append((port(inp), value))
        index = 0
        if node != root:
            index = len(known) + len(extra) + 1
            known[key] = index
            item = element(parent, "node", type=node_type(node))
            element(item, "values", **settings(node, textures))
            for name, value in constants:
                element(item, "input", socket=name, value=value)
        for origin, out, to in links:
            element(parent, "link", **{"from": origin, "out": out, "to": index, "in": to})
        return index

    visit(root, ())
    # Bind the paint control upstream of the flake, tint and coating layers.
    # A simple unlinked Principled color is also directly editable.
    if output_type == "OUTPUT_MATERIAL":
        for (node, stack), index in known.items():
            if node.type != "BSDF_PRINCIPLED":
                continue
            base = node.inputs["Base Color"]
            if not base.is_linked:
                parent.set("base", str(index))
                break
            src, context = resolve(base, stack)
            while src.is_output and src.node.type in {"MIX_RGB", "MIX"}:
                inputs = [i for i in src.node.inputs if i.enabled and i.type == "RGBA"]
                if not inputs:
                    break
                src, context = resolve(inputs[0], context)
            if src.is_output and src.node.type == "RGB":
                parent.set("base", str(known[(src.node, context)]))
                break
