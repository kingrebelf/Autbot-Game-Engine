"""The demo diorama: one scene, painted only with palette swatches, in the three styles.

    python demo_scene.py <style> [theme ...] [--quick]     (bpy module, or blender -b -P demo_scene.py -- ...)
"""
import math
import random
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import bpy  # first: it makes bmesh and mathutils importable outside Blender
import bmesh
from mathutils import Matrix, Vector

import blender_palette as bp
from build_palettes import make_palette, to_linear
from palette_data import GLOWS, STEPS, THEMES

ROOT = bp.ROOT
SEG = {"lowpoly": 7, "toon": 24, "toy": 40}
SUB = {"lowpoly": 1, "toon": 3, "toy": 4}


class Kit:
    def __init__(self, style):
        self.style, self.rng, self.parts = style, random.Random(7), []

    def add(self, bm, ramp, step=4, vary=0, m=Matrix(), smooth=True, bevel=0.03):
        """One closed part, painted ramp/step; lowpoly varies the step per face by up to `vary`."""
        bm.transform(m)
        bm.normal_update()  # recalc_face_normals reads the old normals; without this some parts end up inside-out
        bmesh.ops.recalc_face_normals(bm, faces=bm.faces)
        if self.style != "lowpoly" and bevel:
            sharp = [e for e in bm.edges if len(e.link_faces) == 2 and e.calc_face_angle(0) > 0.7]
            if sharp:
                w = bevel * (1.0 if self.style == "toy" else 0.4)
                bmesh.ops.bevel(bm, geom=sharp, offset=w, segments=3 if self.style == "toy" else 1, affect="EDGES", profile=0.5,
                                clamp_overlap=True)
        uv = bm.loops.layers.uv.verify()
        for f in bm.faces:
            s = step
            if self.style == "lowpoly" and vary:
                s = max(1, min(7, step + self.rng.choice([-vary, 0, 0, vary])))
            name = f"glow_{GLOWS[step]}" if ramp == "glow" else f"{ramp}_{s}_{STEPS[s]}"
            p = bp.swatch_uv(name)
            f.smooth = smooth and self.style != "lowpoly"
            for lo in f.loops:
                lo[uv].uv = p
        me = bpy.data.meshes.new("part")
        bm.to_mesh(me)
        bm.free()
        self.parts.append(me)

    def box(self, size, at, ramp, step=4, vary=0, rot=0, tilt=0, taper=1.0, bevel=0.03):
        bm = bmesh.new()
        bmesh.ops.create_cube(bm, size=1)
        for v in bm.verts:
            if v.co.z > 0:
                v.co.x *= taper
                v.co.y *= taper
        self.add(bm, ramp, step, vary, Matrix.Translation(at) @ Matrix.Rotation(rot, 4, "Z") @ Matrix.Rotation(tilt, 4, "Y")
                 @ Matrix.Diagonal((*size, 1)), bevel=min(bevel, min(size) * 0.3))

    def cyl(self, r1, r2, h, at, ramp, step=4, vary=0, seg=None, m=None, bevel=0.03):
        bm = bmesh.new()
        bmesh.ops.create_cone(bm, cap_ends=True, segments=seg or SEG[self.style], radius1=r1, radius2=max(r2, 0.001), depth=h)
        self.add(bm, ramp, step, vary, Matrix.Translation(at) @ (m or Matrix()), bevel=min(bevel, h * 0.3))

    def ball(self, r, at, ramp, step=4, vary=0, squash=(1, 1, 1), rough=0.0, sub=None):
        bm = bmesh.new()
        bmesh.ops.create_icosphere(bm, subdivisions=SUB[self.style] if sub is None else sub, radius=r)
        if rough:
            k = rough if self.style == "lowpoly" else rough * 0.25
            seed = Vector([self.rng.uniform(-9, 9) for _ in range(3)])
            for v in bm.verts:
                q = v.co / r * 1.7 + seed
                v.co *= 1 + k * (math.sin(q.x * 2.1 + q.y) + math.sin(q.y * 2.7 - q.z) + math.sin(q.z * 2.3 + q.x)) / 2
        self.add(bm, ramp, step, vary, Matrix.Translation(at) @ Matrix.Rotation(self.rng.random() * 6, 4, "Z") @ Matrix.Diagonal((*squash, 1)), bevel=0)

    def prism(self, pts, depth, at, ramp, step=4, vary=0, rot=0, bevel=0.03):
        """Polygon in XZ pushed along Y."""
        bm = bmesh.new()
        f = bm.faces.new([bm.verts.new((x, -depth / 2, z)) for x, z in pts])
        g = bmesh.ops.extrude_face_region(bm, geom=[f])
        bmesh.ops.translate(bm, vec=(0, depth, 0), verts=[v for v in g["geom"] if isinstance(v, bmesh.types.BMVert)])
        self.add(bm, ramp, step, vary, Matrix.Translation(at) @ Matrix.Rotation(rot, 4, "Z"), bevel=bevel)

    def join(self):
        bm = bmesh.new()
        for me in self.parts:
            bm.from_mesh(me)
        me = bpy.data.meshes.new("PaletteDiorama")
        bm.to_mesh(me)
        ob = bpy.data.objects.new("PaletteDiorama", me)
        bpy.context.scene.collection.objects.link(ob)
        return ob


def slab(k, r, h, z, ramp, step, vary, wobble=0.05, at=(0, 0), squash=1.0, seg=None):
    seg = seg or {"lowpoly": 13, "toon": 48, "toy": 64}[k.style]
    bm = bmesh.new()
    ring = []
    for i in range(seg):
        a = 2 * math.pi * i / seg
        q = r * (1 + wobble * (math.sin(3 * a + 1) + 0.6 * math.sin(5 * a)))
        ring.append(bm.verts.new((q * math.cos(a), q * math.sin(a) * squash, 0)))
    f = bm.faces.new(ring)
    g = bmesh.ops.extrude_face_region(bm, geom=[f])
    bmesh.ops.translate(bm, vec=(0, 0, h), verts=[v for v in g["geom"] if isinstance(v, bmesh.types.BMVert)])
    if k.style == "lowpoly":  # facets on the flat top, so the varied steps show
        top = [f for f in bm.faces if f.calc_center_median().z > h * 0.9]
        bmesh.ops.poke(bm, faces=top)
        bmesh.ops.triangulate(bm, faces=bm.faces)
        if r > 2:
            top = [f for f in bm.faces if f.calc_center_median().z > h * 0.9]
            bmesh.ops.subdivide_edges(bm, edges=list({e for f in top for e in f.edges}), cuts=2, use_grid_fill=True)
            bmesh.ops.triangulate(bm, faces=bm.faces)
            for v in bm.verts:
                if v.co.z > h * 0.9 and v.co.xy.length < r * 0.85:
                    v.co.x += k.rng.uniform(-0.16, 0.16)
                    v.co.y += k.rng.uniform(-0.16, 0.16)
    k.add(bm, ramp, step, vary, Matrix.Translation((*at, z)), bevel=0.06)


def build(style):
    k = Kit(style)
    # island: rock, earth, turf
    slab(k, 3.3, 0.5, -1.05, "rock_warm", 3, 1, 0.07)
    slab(k, 3.65, 0.45, -0.56, "dirt", 4, 1, 0.06)
    slab(k, 3.8, 0.2, -0.13, "grass", 4, 1, 0.06)
    G = 0.07
    # pond with sand rim
    slab(k, 1.02, 0.07, G - 0.03, "sand", 4, 0, 0.05, (1.85, -1.75), 0.8)
    slab(k, 0.84, 0.05, G + 0.015, "water", 4, 1, 0.05, (1.85, -1.75), 0.8)
    k.cyl(0.15, 0.15, 0.03, (1.65, -1.65, G + 0.075), "leaf", 4, seg=9)
    k.cyl(0.11, 0.11, 0.03, (2.1, -1.95, G + 0.075), "leaf", 5, seg=9)
    k.ball(0.07, (1.65, -1.65, G + 0.13), "pink", 5, sub=max(1, SUB[style] - 1))
    # stepping stones to the door
    for i, (x, y) in enumerate([(-0.95, -1.35), (-0.75, -1.85), (-0.35, -2.3), (0.1, -2.7), (0.35, -3.15)]):
        slab(k, 0.24, 0.07, G - 0.02, "rock_cool", 5 if i % 2 else 4, 0, 0.09, (x, y), 0.75, 8 if style == "lowpoly" else 24)

    # cottage
    cx, cy = -1.0, 0.55
    k.box((2.3, 1.9, 0.28), (cx, cy, G + 0.10), "rock_cool", 4)
    k.box((2.1, 1.7, 1.25), (cx, cy, G + 0.82), "plaster", 4)
    k.prism([(-0.85, 0), (0.85, 0), (0, 0.98)], 2.08, (cx, cy, G + 1.44), "plaster", 4, rot=math.pi / 2)
    for sx in (-1, 1):
        for sy in (-1, 1):
            k.box((0.14, 0.14, 1.3), (cx + sx * 1.02, cy + sy * 0.82, G + 0.86), "wood_dark", 4)
    k.box((2.2, 0.10, 0.12), (cx, cy - 0.86, G + 1.44), "wood_dark", 4)
    slope = math.atan2(0.98, 0.85)
    for side in (-1, 1):  # roof: rows of boards
        for row in range(5):
            t = -0.14 + row * 0.318
            y = side * (0.85 - t * math.cos(slope)) + side * 0.03
            z = t * math.sin(slope) + 0.06
            bm = bmesh.new()
            bmesh.ops.create_cube(bm, size=1)
            m = Matrix.Translation((cx, cy + y, G + 1.44 + z)) @ Matrix.Rotation(-side * (slope - 0.10), 4, "X") @ Matrix.Diagonal((2.55, 0.40, 0.07, 1))
            k.add(bm, "brick", [3, 4, 4, 5, 4][row], 0, m, bevel=0.02)
    k.box((2.6, 0.2, 0.12), (cx, cy, G + 2.53), "brick", 3)
    k.box((0.38, 0.38, 1.1), (cx - 0.62, cy + 0.42, G + 2.25), "rock_warm", 4, 0)
    k.box((0.48, 0.48, 0.12), (cx - 0.62, cy + 0.42, G + 2.84), "rock_warm", 3)
    k.box((0.56, 0.10, 0.92), (cx + 0.05, cy - 0.87, G + 0.70), "wood_mid", 4)
    k.box((0.68, 0.07, 1.02), (cx + 0.05, cy - 0.86, G + 0.73), "wood_dark", 3)
    for dx in (-0.14, 0.14):
        k.box((0.24, 0.03, 0.84), (cx + 0.05 + dx, cy - 0.925, G + 0.70), "teal", 4)
    k.ball(0.04, (cx + 0.12, cy - 0.97, G + 0.70), "gold", 5, sub=1 if style == "lowpoly" else 3)
    k.box((0.7, 0.42, 0.14), (cx + 0.05, cy - 1.08, G + 0.06), "rock_cool", 5)
    for wx in (-0.68, 0.72):
        k.box((0.46, 0.08, 0.46), (cx + wx, cy - 0.87, G + 0.92), "wood_light", 4)
        k.box((0.34, 0.05, 0.34), (cx + wx, cy - 0.90, G + 0.92), "glow", 2)
        k.box((0.05, 0.03, 0.34), (cx + wx, cy - 0.935, G + 0.92), "wood_light", 4)
        k.box((0.5, 0.16, 0.12), (cx + wx, cy - 0.95, G + 0.63), "wood_mid", 4)
        for j, c in enumerate(["red", "yellow", "purple"]):
            k.ball(0.075, (cx + wx - 0.16 + j * 0.16, cy - 0.97, G + 0.73), c, 4, sub=max(1, SUB[style] - 1))
    # side window (faces +X)
    k.box((0.08, 0.5, 0.5), (cx + 1.06, cy, G + 0.92), "wood_light", 4)
    k.box((0.05, 0.38, 0.38), (cx + 1.09, cy, G + 0.92), "glow", 2)

    # trees
    for x, y, s in [(2.35, 1.55, 1.0), (-2.75, 1.75, 0.8), (1.2, 2.6, 0.72)]:
        k.cyl(0.14 * s, 0.11 * s, 0.6 * s, (x, y, G + 0.3 * s), "wood_dark", 4)
        for i, (r, h, z) in enumerate([(0.78, 1.0, 0.95), (0.62, 0.9, 1.5), (0.43, 0.8, 2.02)]):
            k.cyl(r * s, 0.02, h * s, (x, y, G + z * s), "pine", 4 + (i == 2), 1, seg=8 if style == "lowpoly" else None)
    for x, y, s in [(-2.75, -0.75, 1.0), (2.75, 0.1, 0.72)]:
        k.cyl(0.13 * s, 0.09 * s, 1.0 * s, (x, y, G + 0.5 * s), "wood_mid", 4)
        k.ball(0.68 * s, (x, y, G + 1.35 * s), "leaf", 4, 1, rough=0.16)
        k.ball(0.42 * s, (x + 0.42 * s, y - 0.2 * s, G + 1.1 * s), "leaf", 5, 1, rough=0.16)
        for a in range(4):
            q = Vector((math.cos(a * 1.4 - 2.2), math.sin(a * 1.4 - 2.2), 0.25)).normalized() * (0.58 if style == "lowpoly" else 0.66) * s
            k.ball(0.075, (x + q.x, y + q.y, G + 1.35 * s + q.z), "red", 4, sub=max(1, SUB[style] - 1))
    # rocks and bushes
    for x, y, r, ramp in [(0.75, -1.35, 0.27, "rock_cool"), (1.02, -1.18, 0.16, "rock_warm"), (2.95, -1.0, 0.3, "rock_cool"), (-3.05, 0.75, 0.3, "rock_warm")]:
        k.ball(r, (x, y, G + r * 0.4), ramp, 4, 1, (1.15, 1, 0.8), 0.14)
    for x, y, r in [(-2.35, -0.2, 0.26), (0.5, 1.75, 0.3), (0.95, 1.9, 0.22)]:
        k.ball(r, (x, y, G + r * 0.55), "moss", 4, 1, (1.1, 1, 0.8), 0.14)
    # mushrooms
    for x, y, s in [(2.42, -2.52, 1.0), (2.7, -2.3, 0.65), (2.12, -2.72, 0.5)]:
        k.cyl(0.06 * s, 0.05 * s, 0.24 * s, (x, y, G + 0.12 * s), "snow", 4)
        k.ball(0.19 * s, (x, y, G + 0.25 * s), "red", 4, 0, (1, 1, 0.62), sub=max(1, SUB[style] - 1))
    # barrel, crate, chest
    bx, by = 0.72, -0.35
    wide = max(10, SEG[style])
    for z0, z1, r1, r2 in [(0, 0.2, 0.23, 0.28), (0.2, 0.42, 0.28, 0.28), (0.42, 0.62, 0.28, 0.23)]:
        k.cyl(r1, r2, z1 - z0, (bx, by, G + (z0 + z1) / 2), "wood_mid", 4, 1, seg=wide, bevel=0)
    for z in (0.17, 0.45):
        k.cyl(0.295, 0.295, 0.06, (bx, by, G + z), "steel", 4, seg=wide, bevel=0.01)
    k.cyl(0.19, 0.19, 0.02, (bx, by, G + 0.625), "wood_light", 4, seg=wide, bevel=0.005)
    k.box((0.5, 0.5, 0.5), (1.38, 0.35, G + 0.25), "wood_light", 4, rot=0.35)
    rot = Matrix.Rotation(0.35, 4, "Z")
    for sx in (-1, 1):
        for sy in (-1, 1):
            p = rot @ Vector((sx * 0.235, sy * 0.235, 0))
            k.box((0.09, 0.09, 0.54), (1.38 + p.x, 0.35 + p.y, G + 0.26), "wood_mid", 4, rot=0.35, bevel=0.012)
    for z in (0.04, 0.48):
        for ax in (0, 1):
            for sg in (-1, 1):
                p = rot @ Vector((0, sg * 0.24, 0) if ax == 0 else (sg * 0.24, 0, 0))
                k.box((0.46, 0.08, 0.08) if ax == 0 else (0.08, 0.46, 0.08), (1.38 + p.x, 0.35 + p.y, G + z), "wood_mid", 4, rot=0.35, bevel=0.012)
    hx, hy = -1.55, -2.35
    r = 0.25
    R = Matrix.Rotation(r, 4, "Z")
    k.box((0.72, 0.46, 0.3), (hx, hy, G + 0.16), "wood_mid", 4, rot=r)
    arc = [(-0.23, 0)] + [(-0.23 * math.cos(a * math.pi / 6), 0.2 * math.sin(a * math.pi / 6)) for a in range(1, 6)] + [(0.23, 0)]
    k.prism(arc, 0.72, (hx, hy, G + 0.32), "red", 4, rot=r + math.pi / 2, bevel=0.015)
    for dx in (-0.27, 0.27):
        p = R @ Vector((dx, 0, 0))
        k.box((0.08, 0.49, 0.32), (hx + p.x, hy + p.y, G + 0.165), "gold", 4, rot=r, bevel=0.01)
        k.prism([(x * 1.08, z * 1.1) for x, z in arc], 0.08, (hx + p.x, hy + p.y, G + 0.32), "gold", 4, rot=r + math.pi / 2, bevel=0.01)
    p = R @ Vector((0, -0.245, 0))
    k.box((0.13, 0.05, 0.15), (hx + p.x, hy + p.y, G + 0.31), "gold", 5, rot=r, bevel=0.01)
    # lamp post
    lx, ly = 0.95, -2.75
    k.cyl(0.13, 0.10, 0.12, (lx, ly, G + 0.06), "grey", 2)
    k.cyl(0.05, 0.04, 1.35, (lx, ly, G + 0.75), "grey", 2)
    k.box((0.26, 0.26, 0.05), (lx, ly, G + 1.44), "grey", 2)
    k.box((0.19, 0.19, 0.25), (lx, ly, G + 1.59), "glow", 1)
    k.cyl(0.24, 0.03, 0.17, (lx, ly, G + 1.80), "grey", 2, seg=4 if style == "lowpoly" else None)
    # fence
    for i in range(4):
        a = -2.85 + i * 0.235
        x, y = 3.42 * math.cos(a), 3.42 * math.sin(a)
        if i:
            px, py = 3.42 * math.cos(a - 0.235), 3.42 * math.sin(a - 0.235)
            for z in (0.24, 0.45):
                k.box((math.dist((x, y), (px, py)), 0.05, 0.08), ((x + px) / 2, (y + py) / 2, G + z), "snow", 4, rot=math.atan2(y - py, x - px), bevel=0.012)
        k.box((0.12, 0.12, 0.62), (x, y, G + 0.31), "snow", 4, rot=a, taper=0.8, bevel=0.02)
    # crystals: the glow row
    for (x, y), c, s in [((2.3, -0.45), 4, 1.0), ((2.55, -0.3), 6, 0.75), ((2.12, -0.22), 3, 0.6)]:
        k.cyl(0.10 * s, 0.13 * s, 0.32 * s, (x, y, G + 0.16 * s), "glow", c, seg=6, bevel=0)
        k.cyl(0.13 * s, 0.0, 0.2 * s, (x, y, G + 0.42 * s), "glow", c, seg=6, bevel=0)
    # flag on the roof
    k.cyl(0.025, 0.02, 0.8, (cx + 1.0, cy, G + 2.85), "wood_dark", 4)
    k.prism([(0, 0), (0.55, 0.14), (0, 0.32)], 0.035, (cx + 1.02, cy, G + 2.92), "blue", 4, bevel=0.008)
    return k.join()


def stage(style, theme, night):
    sc = bpy.context.scene
    pal = make_palette(style, theme)
    sc.view_settings.view_transform = "Standard"  # palette colours as they are, no film curve
    w = bpy.data.worlds.new("w")
    w.use_nodes = True
    sc.world = w
    nt = w.node_tree
    bg = next(n for n in nt.nodes if n.type == "BACKGROUND")
    cam_bg = tuple(float(v) for v in to_linear(pal["sky"][5 if not night else 2]))
    lp, mix, bg2 = nt.nodes.new("ShaderNodeLightPath"), nt.nodes.new("ShaderNodeMixShader"), nt.nodes.new("ShaderNodeBackground")
    bg.inputs[0].default_value = (0.70, 0.80, 1.0, 1)
    bg.inputs[1].default_value = {"lowpoly": 0.45, "toon": 0, "toy": 0.52}[style] * (0.75 if night else 1)
    bg2.inputs[0].default_value = (*cam_bg, 1)
    nt.links.new(lp.outputs["Is Camera Ray"], mix.inputs[0])
    nt.links.new(bg.outputs[0], mix.inputs[1])
    nt.links.new(bg2.outputs[0], mix.inputs[2])
    nt.links.new(mix.outputs[0], next(n for n in nt.nodes if n.type == "OUTPUT_WORLD").inputs[0])
    if style != "toon":
        L = bpy.data.lights.new("key", "AREA" if style == "toy" else "SUN")
        L.energy = 1000 if style == "toy" else 2.4
        if style == "toy":
            L.size = 5
        else:
            L.angle = 0.02
        L.color = (1, 0.95, 0.87) if not night else (0.75, 0.84, 1)
        o = bpy.data.objects.new("key", L)
        o.location = Vector(bp.LIGHT).normalized() * 11
        o.rotation_euler = o.location.to_track_quat("Z", "Y").to_euler()
        sc.collection.objects.link(o)
    cam = bpy.data.objects.new("cam", bpy.data.cameras.new("cam"))
    cam.location = (6.6, -12.4, 7.6)
    cam.rotation_euler = (cam.location - Vector((0.0, -0.1, 0.72))).to_track_quat("Z", "Y").to_euler()
    cam.data.lens = 58
    sc.collection.objects.link(cam)
    sc.camera = cam


def main():
    args = sys.argv[sys.argv.index("--") + 1:] if "--" in sys.argv else sys.argv[1:]
    quick = "--quick" in args
    args = [a for a in args if a != "--quick"]
    style, themes = args[0], args[1:] or list(THEMES[args[0]])
    master = next(iter(THEMES[style]))
    bpy.ops.wm.read_factory_settings(use_empty=True)
    ob = build(style)
    print("tris", sum(len(p.vertices) - 2 for p in ob.data.polygons))
    (ROOT / style / "demo").mkdir(parents=True, exist_ok=True)
    (ROOT / style / "previews").mkdir(parents=True, exist_ok=True)
    if not quick:  # one small GLB per theme: same mesh, other texture
        for theme in THEMES[style]:
            bp.reskin(ob, style, theme, pbr=True)
            bpy.ops.export_scene.gltf(filepath=str(ROOT / style / "demo" / f"diorama_{style}_{theme}.glb"), export_format="GLB", use_visible=True)
    if style == "toon":
        bp.add_outline(ob, style, master, 0.022)
    sc = bpy.context.scene
    sc.render.engine = "CYCLES"
    sc.cycles.samples = 16 if quick else (24 if style == "toon" else 40)
    sc.cycles.use_denoising = style != "toon"
    sc.render.resolution_x, sc.render.resolution_y = (900, 720) if quick else (1500, 1200)
    sc.render.image_settings.file_format = "JPEG"
    sc.render.image_settings.quality = 93
    for theme in themes:
        for o in [o for o in bpy.data.objects if o is not ob and o.parent is not ob]:
            bpy.data.objects.remove(o)
        bp.reskin(ob, style, theme)
        stage(style, theme, theme in ("night", "moonlit"))
        sc.render.filepath = str(ROOT / style / "previews" / f"diorama_{style}_{theme}.jpg")
        bpy.ops.render.render(write_still=True)


if __name__ == "__main__":
    main()
