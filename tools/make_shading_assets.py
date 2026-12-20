#!/usr/bin/env python3
"""Small glTF models that show the character and prop shading models (docs/RENDERING.md, "Skin, hair and layered
materials"). Writes assets/shading/*.gltf, each self-contained (buffers and images as data URIs):

  head.gltf     a head (ellipsoid) with a nose and two thin ears; material "Skin" with
                KHR_materials_diffuse_transmission
  hair.gltf     a scalp cap (material "HairCap", untextured: strands run down the model) and a clump of
                alpha-tested hair cards (material "Hair", a strand texture, alphaMode MASK)
  carpaint.gltf a sphere of red metallic paint under KHR_materials_clearcoat
  cloth.gltf    a folded sheet of velvet with KHR_materials_sheen

Run from the repository root:  python3 tools/make_shading_assets.py
Sizes are real (metres): the head is about 23 cm tall.
"""
import base64
import json
import math
import os
import struct
import zlib

OUT = os.path.join("assets", "shading")


class Mesh:
    def __init__(self):
        self.pos, self.nrm, self.uv, self.idx = [], [], [], []

    def vert(self, p, n, uv=(0.0, 0.0)):
        self.pos.append(p)
        self.nrm.append(n)
        self.uv.append(uv)
        return len(self.pos) - 1

    def tri(self, a, b, c):
        self.idx += [a, b, c]


def norm(v):
    l = math.sqrt(sum(x * x for x in v)) or 1.0
    return tuple(x / l for x in v)


def ellipsoid(m, c, r, seg=40, rings=28, ymin=-1.0):
    """An ellipsoid at c with radii r; ymin cuts it below (a cap: -1 whole, 0 the top half)."""
    base = len(m.pos)
    rows = []
    for j in range(rings + 1):
        v = j / rings
        th = math.pi * v  # 0 top .. pi bottom
        y = math.cos(th)
        if y < ymin - 1e-6:
            break
        rows.append(j)
        for i in range(seg + 1):
            u = i / seg
            ph = 2 * math.pi * u
            x, z = math.sin(th) * math.cos(ph), math.sin(th) * math.sin(ph)
            p = (c[0] + r[0] * x, c[1] + r[1] * y, c[2] + r[2] * z)
            n = norm((x / r[0], y / r[1], z / r[2]))
            m.vert(p, n, (u, v))
    for j in range(len(rows) - 1):
        for i in range(seg):
            a = base + j * (seg + 1) + i
            b = a + seg + 1
            # counter-clockwise seen from outside
            m.tri(a, a + 1, b)
            m.tri(a + 1, b + 1, b)


def two_sided_quad_strip(m, pts, side, width_at, nrm_at, v_at):
    """A ribbon along pts (root to tip), `side` the across direction; drawn from both faces."""
    for face in (1, -1):
        base = len(m.pos)
        for k, p in enumerate(pts):
            w = width_at(k)
            n = tuple(x * face for x in nrm_at(k))
            for s in (-1, 1):
                m.vert(tuple(p[d] + side[d] * w * s * 0.5 for d in range(3)), n, ((s + 1) * 0.5, v_at(k)))
        for k in range(len(pts) - 1):
            a, b, c, d = base + 2 * k, base + 2 * k + 1, base + 2 * k + 2, base + 2 * k + 3
            if face > 0:
                m.tri(a, c, b)
                m.tri(b, c, d)
            else:
                m.tri(a, b, c)
                m.tri(b, d, c)


def fix_winding(m):
    """Every triangle counter-clockwise seen from its normal's side."""
    for t in range(0, len(m.idx), 3):
        a, b, c = m.idx[t:t + 3]
        pa, pb, pc = m.pos[a], m.pos[b], m.pos[c]
        e1 = [pb[i] - pa[i] for i in range(3)]
        e2 = [pc[i] - pa[i] for i in range(3)]
        f = (e1[1] * e2[2] - e1[2] * e2[1], e1[2] * e2[0] - e1[0] * e2[2], e1[0] * e2[1] - e1[1] * e2[0])
        n = m.nrm[a]
        if sum(f[i] * n[i] for i in range(3)) < 0:
            m.idx[t + 1], m.idx[t + 2] = c, b


def png_rgba(w, h, px):
    raw = b"".join(b"\x00" + bytes(px[y * w * 4:(y + 1) * w * 4]) for y in range(h))

    def chunk(t, d):
        return struct.pack(">I", len(d)) + t + d + struct.pack(">I", zlib.crc32(t + d) & 0xFFFFFFFF)

    return b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", w, h, 8, 6, 0, 0, 0)) + chunk(b"IDAT", zlib.compress(raw, 9)) + chunk(b"IEND", b"")


def strand_texture(w=64, h=256):
    """Strands running down the texture (v): opaque cores, gaps between, thinning towards the tip."""
    px = []
    for y in range(h):
        v = y / (h - 1)
        for x in range(w):
            u = x / w
            # a dozen strands of varying width, slightly wavy
            s = 0.5 + 0.5 * math.sin((u * 13.0 + 0.15 * math.sin(v * 9.0 + u * 5.0)) * 2 * math.pi)
            s2 = 0.5 + 0.5 * math.sin((u * 29.0 + 0.3) * 2 * math.pi)
            a = max(s, 0.7 * s2) ** 1.5
            # the card's edges and its tip fade out
            a *= min(1.0, min(u, 1 - u) * 8.0) * (1.0 - max(0.0, v - 0.6) / 0.4) ** 0.7
            lum = 0.85 + 0.15 * s2
            px += [int(255 * lum), int(255 * lum), int(255 * lum), int(255 * max(0.0, min(1.0, a)))]
    return png_rgba(w, h, px)


def write(name, prims, materials, images=None, ext_used=()):
    """prims: [(Mesh, material index)]"""
    blob = bytearray()
    views, accessors, gprims = [], [], []

    def add(data, fmt, count, typ, ctype, target, minmax=None):
        while len(blob) % 4:
            blob.append(0)
        off = len(blob)
        blob.extend(struct.pack("<%d%s" % (len(data), fmt), *data))
        views.append({"buffer": 0, "byteOffset": off, "byteLength": len(blob) - off, "target": target})
        acc = {"bufferView": len(views) - 1, "componentType": ctype, "count": count, "type": typ}
        if minmax:
            acc["min"], acc["max"] = minmax
        accessors.append(acc)
        return len(accessors) - 1

    for m, mat in prims:
        fix_winding(m)
        flat_p = [c for p in m.pos for c in p]
        mn = [min(p[i] for p in m.pos) for i in range(3)]
        mx = [max(p[i] for p in m.pos) for i in range(3)]
        ap = add(flat_p, "f", len(m.pos), "VEC3", 5126, 34962, (mn, mx))
        an = add([c for n in m.nrm for c in n], "f", len(m.nrm), "VEC3", 5126, 34962)
        at = add([c for t in m.uv for c in t], "f", len(m.uv), "VEC2", 5126, 34962)
        ai = add(m.idx, "I", len(m.idx), "SCALAR", 5125, 34963)
        gprims.append({"attributes": {"POSITION": ap, "NORMAL": an, "TEXCOORD_0": at}, "indices": ai, "material": mat})
    doc = {
        "asset": {"version": "2.0", "generator": "autbot tools/make_shading_assets.py"},
        "scenes": [{"nodes": [0]}],
        "scene": 0,
        "nodes": [{"mesh": 0, "name": name}],
        "meshes": [{"primitives": gprims}],
        "materials": materials,
        "bufferViews": views,
        "accessors": accessors,
        "buffers": [{"byteLength": len(blob), "uri": "data:application/octet-stream;base64," + base64.b64encode(bytes(blob)).decode()}],
    }
    if images:
        doc["images"] = [{"uri": "data:image/png;base64," + base64.b64encode(img).decode()} for img in images]
        doc["textures"] = [{"source": i} for i in range(len(images))]
    if ext_used:
        doc["extensionsUsed"] = list(ext_used)
    os.makedirs(OUT, exist_ok=True)
    path = os.path.join(OUT, name + ".gltf")
    with open(path, "w") as f:
        json.dump(doc, f, separators=(",", ":"))
    print(path, os.path.getsize(path), "bytes")


def head():
    m = Mesh()
    ellipsoid(m, (0.0, 0.0, 0.0), (0.078, 0.115, 0.095))
    # nose (towards -z: the model faces north, as yaw 0 does)
    ellipsoid(m, (0.0, -0.01, -0.093), (0.014, 0.022, 0.018), 20, 14)
    # ears: thin flattened ellipsoids standing out from the sides, about 7 mm thick
    for s in (-1, 1):
        ellipsoid(m, (s * 0.083, 0.0, 0.004), (0.0035, 0.032, 0.02), 28, 20)
    mat = {
        "name": "Skin",
        "pbrMetallicRoughness": {"baseColorFactor": [0.78, 0.52, 0.42, 1.0], "metallicFactor": 0.0, "roughnessFactor": 0.5},
        "extensions": {"KHR_materials_diffuse_transmission": {"diffuseTransmissionFactor": 1.0, "diffuseTransmissionColorFactor": [1.0, 0.4, 0.25]}},
    }
    write("head", [(m, 0)], [mat], ext_used=["KHR_materials_diffuse_transmission"])


def hair():
    cap = Mesh()
    ellipsoid(cap, (0.0, 0.0, 0.0), (0.083, 0.12, 0.1), 40, 28, ymin=-0.05)
    cards = Mesh()
    n = 56
    for k in range(n):
        a = 2 * math.pi * (k + 0.5 * (k % 2)) / n
        # leave the face (the front, -z) open
        if math.cos(a) < -0.55 and k % 3:
            continue
        rows = 10
        pts = []
        h0 = 0.10 - 0.02 * (k % 3)
        length = 0.20 + 0.04 * ((k * 7) % 5) / 4
        for r in range(rows + 1):
            t = r / rows
            # from the crown, over the scalp, falling down past it
            ang = min(t * 2.2, 1.0) * 1.35
            rad = 0.086 + 0.012 * t
            y = h0 * math.cos(ang) - length * max(0.0, t - 0.45)
            out = rad * math.sin(ang) + 0.01 * t
            pts.append((math.sin(a) * out, y, -math.cos(a) * out))
        side = (math.cos(a), 0.0, math.sin(a))

        def nrm_at(r, pts=pts, side=side):
            p0, p1 = pts[max(r - 1, 0)], pts[min(r + 1, rows)]
            d = norm(tuple(p1[i] - p0[i] for i in range(3)))
            c = (d[1] * side[2] - d[2] * side[1], d[2] * side[0] - d[0] * side[2], d[0] * side[1] - d[1] * side[0])
            # outward
            if c[0] * pts[r][0] + c[2] * pts[r][2] < 0:
                c = tuple(-x for x in c)
            return norm(c)

        two_sided_quad_strip(cards, pts, side, lambda r: 0.035 * (1.0 - 0.4 * r / rows), nrm_at, lambda r: r / rows)
    base = [0.20, 0.12, 0.06, 1.0]
    mats = [
        {"name": "HairCap", "pbrMetallicRoughness": {"baseColorFactor": base, "metallicFactor": 0.0, "roughnessFactor": 0.45}},
        {"name": "Hair", "alphaMode": "MASK", "alphaCutoff": 0.4, "doubleSided": True,
         "pbrMetallicRoughness": {"baseColorFactor": base, "baseColorTexture": {"index": 0}, "metallicFactor": 0.0, "roughnessFactor": 0.4}},
    ]
    write("hair", [(cap, 0), (cards, 1)], mats, images=[strand_texture()])


def carpaint():
    m = Mesh()
    ellipsoid(m, (0.0, 0.0, 0.0), (0.5, 0.5, 0.5), 64, 40)
    mat = {
        "name": "Paint",
        "pbrMetallicRoughness": {"baseColorFactor": [0.55, 0.02, 0.03, 1.0], "metallicFactor": 0.5, "roughnessFactor": 0.45},
        "extensions": {"KHR_materials_clearcoat": {"clearcoatFactor": 1.0, "clearcoatRoughnessFactor": 0.03}},
    }
    write("carpaint", [(m, 0)], [mat], ext_used=["KHR_materials_clearcoat"])


def cloth():
    m = Mesh()
    nx, nz, sx, sz = 48, 48, 1.2, 1.2
    for face in (1, -1):
        base = len(m.pos)

        def h(x, z):
            # a sheet thrown over something: folds that deepen towards the hem
            return 0.25 * math.exp(-((x * x + z * z) / 0.18)) + 0.04 * math.sin(x * 14.0 + 2.0 * math.sin(z * 5.0)) * (0.3 + (x * x + z * z))

        for j in range(nz + 1):
            for i in range(nx + 1):
                x, z = (i / nx - 0.5) * sx, (j / nz - 0.5) * sz
                e = 1e-3
                dx = (h(x + e, z) - h(x - e, z)) / (2 * e)
                dz = (h(x, z + e) - h(x, z - e)) / (2 * e)
                n = norm((-dx * face, face * 1.0, -dz * face))
                m.vert((x, h(x, z), z), n, (i / nx, j / nz))
        for j in range(nz):
            for i in range(nx):
                a = base + j * (nx + 1) + i
                m.tri(a, a + nx + 1, a + 1)
                m.tri(a + 1, a + nx + 1, a + nx + 2)
    mat = {
        "name": "Velvet",
        "pbrMetallicRoughness": {"baseColorFactor": [0.16, 0.03, 0.10, 1.0], "metallicFactor": 0.0, "roughnessFactor": 0.9},
        "extensions": {"KHR_materials_sheen": {"sheenColorFactor": [0.95, 0.55, 0.75], "sheenRoughnessFactor": 0.4}},
    }
    write("cloth", [(m, 0)], [mat], ext_used=["KHR_materials_sheen"])


if __name__ == "__main__":
    head()
    hair()
    carpaint()
    cloth()
