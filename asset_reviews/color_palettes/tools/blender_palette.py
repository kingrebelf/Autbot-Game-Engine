"""Blender helpers for the palettes (Blender 5.1 or newer; the toon material uses the Raycast node).

    import sys; sys.path.append(r"<this folder>")
    import blender_palette as bp
    mat = bp.material("lowpoly", "summer")            # or toon / toy and any of their themes
    bp.paint(obj, "wood_mid_4_base")                  # whole object, or pass faces=[indices]
    bp.reskin(obj, "lowpoly", "winter")               # same model, other palette
    bp.add_outline(obj, "toon", "day", 0.02)          # ink outline in each colour's own dark step
"""
from pathlib import Path

import bpy

from build_palettes import GRID, orm_name, uv
from palette_data import GLOWS, RAMPS, STEPS

ROOT = Path(__file__).resolve().parent.parent
LIGHT = (0.45, -0.55, 0.70)  # direction towards the light of the toon material (world space)


def swatch_uv(name):
    """Blender UV (v up) of a swatch name such as grass_4_base or glow_cyan."""
    if name.startswith("glow_"):
        r, s = "glow", GLOWS.index(name[5:])
    else:
        r, s, _ = name.rsplit("_", 2)
        s = int(s)
    u, v = uv(r, s)
    return u, 1 - v


def _image(style, file, data=False):
    img = bpy.data.images.load(str(ROOT / style / "textures" / file), check_existing=True)
    img.colorspace_settings.name = "Non-Color" if data else "sRGB"
    return img


def _math(nt, op, a, b=None, clamp=False):
    n = nt.nodes.new("ShaderNodeMath")
    n.operation, n.use_clamp = op, clamp
    for sock, val in zip(n.inputs, (a, b)):
        if val is None:
            continue
        if isinstance(val, (int, float)):
            sock.default_value = val
        else:
            nt.links.new(val, sock)
    return n.outputs[0]


def _tex(nt, img, vec=None):
    n = nt.nodes.new("ShaderNodeTexImage")
    n.image, n.interpolation = img, "Closest"
    if vec is not None:
        nt.links.new(vec, n.inputs[0])
    return n.outputs[0]


def _shifted_uv(nt, shift):
    """The UV moved along its ramp by `shift` steps (a socket or number); the glow row stays put."""
    tc = nt.nodes.new("ShaderNodeUVMap")
    sep = nt.nodes.new("ShaderNodeSeparateXYZ")
    nt.links.new(tc.outputs[0], sep.inputs[0])
    glow = _math(nt, "MULTIPLY", _math(nt, "GREATER_THAN", sep.outputs[0], 0.5), _math(nt, "LESS_THAN", sep.outputs[1], 1 / GRID))
    move = _math(nt, "MULTIPLY", _math(nt, "MULTIPLY", shift, 1 / GRID), _math(nt, "SUBTRACT", 1.0, glow))
    # stay inside this ramp's eight cells
    left = _math(nt, "MULTIPLY", _math(nt, "GREATER_THAN", sep.outputs[0], 0.5), 0.5)
    lo, hi = _math(nt, "ADD", left, 0.5 / GRID), _math(nt, "ADD", left, 7.5 / GRID)
    x = _math(nt, "MINIMUM", _math(nt, "MAXIMUM", _math(nt, "ADD", sep.outputs[0], move), lo), hi)
    com = nt.nodes.new("ShaderNodeCombineXYZ")
    nt.links.new(x, com.inputs[0])
    nt.links.new(sep.outputs[1], com.inputs[1])
    return com.outputs[0], glow


def _new(name):
    m = bpy.data.materials.new(name)
    if m.node_tree is None:
        m.use_nodes = True
    m.node_tree.nodes.clear()
    return m, m.node_tree, m.node_tree.nodes.new("ShaderNodeOutputMaterial")


def material(style, theme, pbr=False):
    """The palette as a material. toon gives a cel shader unless pbr=True (what the GLB files use)."""
    name = f"Palette_{style}_{theme}" + ("_PBR" if pbr and style == "toon" else "")
    if name in bpy.data.materials:
        return bpy.data.materials[name]
    m, nt, out = _new(name)
    base = _image(style, f"palette_{style}_{theme}.png")
    if style == "toon" and not pbr:
        geo = nt.nodes.new("ShaderNodeNewGeometry")
        dot = nt.nodes.new("ShaderNodeVectorMath")
        dot.operation = "DOT_PRODUCT"
        nt.links.new(geo.outputs["Normal"], dot.inputs[0])
        n = sum(c * c for c in LIGHT) ** 0.5
        to_light = [c / n for c in LIGHT]
        dot.inputs[1].default_value = to_light
        d = dot.outputs["Value"]
        ray = nt.nodes.new("ShaderNodeRaycast")
        ray.only_local = True  # self-shadow only, so outline hulls cast nothing; untick for shadows from other objects
        off = nt.nodes.new("ShaderNodeVectorMath")
        off.operation = "MULTIPLY_ADD"
        nt.links.new(geo.outputs["True Normal"], off.inputs[0])
        off.inputs[1].default_value = (0.01, 0.01, 0.01)
        nt.links.new(geo.outputs["Position"], off.inputs[2])
        nt.links.new(off.outputs[0], ray.inputs["Position"])
        ray.inputs["Direction"].default_value = to_light
        ray.inputs["Length"].default_value = 60
        lit = _math(nt, "MULTIPLY", _math(nt, "GREATER_THAN", d, 0.18), _math(nt, "SUBTRACT", 1.0, ray.outputs["Is Hit"]))
        shine = _math(nt, "MULTIPLY", lit, _math(nt, "GREATER_THAN", d, 0.93))
        shift = _math(nt, "ADD", _math(nt, "MULTIPLY", _math(nt, "SUBTRACT", lit, 1.0), 2.0), shine)
        vec, _ = _shifted_uv(nt, shift)
        em = nt.nodes.new("ShaderNodeEmission")
        nt.links.new(_tex(nt, base, vec), em.inputs[0])
        nt.links.new(em.outputs[0], out.inputs[0])
        return m
    b = nt.nodes.new("ShaderNodeBsdfPrincipled")
    nt.links.new(_tex(nt, base), b.inputs["Base Color"])
    sep = nt.nodes.new("ShaderNodeSeparateColor")
    nt.links.new(_tex(nt, _image(style, orm_name(style, theme), True)), sep.inputs[0])
    nt.links.new(sep.outputs[1], b.inputs["Roughness"])
    nt.links.new(sep.outputs[2], b.inputs["Metallic"])
    nt.links.new(_tex(nt, _image(style, f"palette_{style}_emissive.png")), b.inputs["Emission Color"])
    b.inputs["Emission Strength"].default_value = 1.0
    nt.links.new(b.outputs[0], out.inputs[0])
    return m


def outline_material(style, theme):
    """Unlit, only its back faces show: for an inverted hull. Uses step 0 (ink) of each face's own ramp."""
    name = f"Outline_{style}_{theme}"
    if name in bpy.data.materials:
        return bpy.data.materials[name]
    m, nt, out = _new(name)
    vec, _ = _shifted_uv(nt, -8.0)
    em, tr, mix = (nt.nodes.new(f"ShaderNode{k}") for k in ("Emission", "BsdfTransparent", "MixShader"))
    nt.links.new(_tex(nt, _image(style, f"palette_{style}_{theme}.png"), vec), em.inputs[0])
    nt.links.new(nt.nodes.new("ShaderNodeNewGeometry").outputs["Backfacing"], mix.inputs[0])
    nt.links.new(tr.outputs[0], mix.inputs[1])
    nt.links.new(em.outputs[0], mix.inputs[2])
    nt.links.new(mix.outputs[0], out.inputs[0])
    return m


def paint(obj, swatch, faces=None):
    """Put whole faces on one swatch. All corners share one UV point, so no filtering can bleed colours."""
    me = obj.data
    layer = me.uv_layers.active or me.uv_layers.new(name="palette")
    p = swatch_uv(swatch)
    for f in (me.polygons if faces is None else [me.polygons[i] for i in faces]):
        for li in f.loop_indices:
            layer.data[li].uv = p


def reskin(obj, style, theme, pbr=False):
    m = material(style, theme, pbr)
    if obj.data.materials:
        obj.data.materials[0] = m
    else:
        obj.data.materials.append(m)
    for c in obj.children:
        if c.name.endswith("_Outline"):
            c.material_slots[0].material = outline_material(style, theme)


def add_outline(obj, style, theme, width=0.02):
    """Inverted-hull outline: a child object sharing the mesh, grown along its normals."""
    if not obj.data.materials:
        obj.data.materials.append(material(style, theme))
    hull = bpy.data.objects.new(obj.name + "_Outline", obj.data)
    for c in obj.users_collection:
        c.objects.link(hull)
    hull.parent = obj
    hull.material_slots[0].link = "OBJECT"
    hull.material_slots[0].material = outline_material(style, theme)
    d = hull.modifiers.new("Outline", "DISPLACE")
    d.mid_level, d.strength = 0.0, width
    return hull
