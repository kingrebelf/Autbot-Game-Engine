"""Re-reads every shipped file and checks it against the palettes: python check_palettes.py [output folder]"""
import io
import json
import struct
import sys
from pathlib import Path

import numpy as np
from PIL import Image

from build_palettes import CELL, RAMPS, cell, make_palette, oklab, orm_name, rgb_hex, surface, swatch_name
from palette_data import THEMES

ROOT = Path(sys.argv[1]) if len(sys.argv) > 1 else Path(__file__).resolve().parent.parent
fails, count = [], 0


def check(ok, what):
    global count
    count += 1
    if not ok:
        fails.append(what)


def read_ase(b):
    assert b[:4] == b"ASEF"
    n, p, out = struct.unpack(">I", b[8:12])[0], 12, {}
    for _ in range(n):
        kind, size = struct.unpack(">HI", b[p:p + 6])
        body = b[p + 6:p + 6 + size]
        p += 6 + size
        if kind == 1:
            k = struct.unpack(">H", body[:2])[0]
            name = body[2:2 * k].decode("utf-16-be")
            q = 2 + 2 * k
            assert body[q:q + 4] == b"RGB "
            out[name] = rgb_hex(struct.unpack(">3f", body[q + 4:q + 16]))
    assert p == len(b)
    return out


def read_aco(b):
    n = struct.unpack(">H", b[2:4])[0]
    p, out = 4 + 10 * n, {}
    assert struct.unpack(">HH", b[p:p + 4]) == (2, n)
    p += 4
    for _ in range(n):
        _, r, g, bl, _, _, k = struct.unpack(">7H", b[p:p + 14])
        out[b[p + 14:p + 14 + 2 * (k - 1)].decode("utf-16-be")] = "".join(f"{v // 257:02X}" for v in (r, g, bl))
        p += 14 + 2 * k
    assert p == len(b)
    return out


def glb(path):
    b = path.read_bytes()
    n = struct.unpack("<I", b[12:16])[0]
    return json.loads(b[20:20 + n]), b[28 + n:]


def accessor(g, bin_, i, dtype, n):
    a = g["accessors"][i]
    v = g["bufferViews"][a["bufferView"]]
    return np.frombuffer(bin_, dtype, a["count"] * n, v.get("byteOffset", 0) + a.get("byteOffset", 0)).reshape(-1, n)


def inside_out(g, bin_):
    """(inside-out parts, parts): a part is a connected piece; its signed volume must be positive."""
    pr = g["meshes"][0]["primitives"][0]
    pos = accessor(g, bin_, pr["attributes"]["POSITION"], "<f4", 3).astype(float)
    wide = g["accessors"][pr["indices"]]["componentType"] == 5125
    tri = accessor(g, bin_, pr["indices"], "<u4" if wide else "<u2", 1).reshape(-1, 3).astype(int)
    _, weld = np.unique(np.round(pos, 5), axis=0, return_inverse=True)
    t = weld.reshape(-1)[tri]
    label = np.arange(t.max() + 1)
    while True:
        low, new = label[t].min(1), label.copy()
        for k in range(3):
            np.minimum.at(new, t[:, k], low)
        new = new[new]
        if (new == label).all():
            break
        label = new
    part = np.unique(label[t[:, 0]], return_inverse=True)[1].reshape(-1)
    n = part.max() + 1
    mid = np.stack([np.bincount(part, pos[tri].mean(1)[:, k], n) for k in range(3)], 1) / np.bincount(part, minlength=n)[:, None]
    p = pos[tri] - mid[part][:, None]
    vol = np.bincount(part, np.einsum("ij,ij->i", p[:, 0], np.cross(p[:, 1], p[:, 2])), n)
    return int((vol <= 0).sum()), n


for style, themes in THEMES.items():
    uv_sets = []
    for theme in themes:
        pal, stem = make_palette(style, theme), f"palette_{style}_{theme}"
        want = {swatch_name(r, s): rgb_hex(c) for r in RAMPS for s, c in enumerate(pal[r])}
        tex, sw = ROOT / style / "textures", ROOT / style / "swatches"
        flat, grad = (np.asarray(Image.open(tex / f"{stem}{x}.png").convert("RGB")).astype(int) for x in ("", "_gradient"))
        orm = np.asarray(Image.open(tex / orm_name(style, theme)).convert("RGB")).astype(int)
        for r in RAMPS:
            rough, metal = surface(style, theme, r)
            for s, c in enumerate(pal[r]):
                x, y = (v * CELL for v in cell(r, s))
                rgb = np.array([int(want[swatch_name(r, s)][i:i + 2], 16) for i in (0, 2, 4)])
                check((flat[y:y + CELL, x:x + CELL] == rgb).all(), f"{stem} sheet {r} {s}")
                g = grad[y + 8, x + 7:x + 9].mean(0)  # the centre lies between two pixels
                check(abs(g - rgb).max() <= 0.01, f"{stem} gradient {r} {s} {g} {rgb}")
                check(abs(orm[y + 8, x + 8] - np.array([255, rough * 255, metal * 255])).max() <= 1, f"{stem} orm {r}")
            if r != "glow":
                L = [oklab(c)[0] for c in pal[r]]
                check(all(b > a for a, b in zip(L, L[1:])), f"{stem} {r} does not get lighter step by step")
        # box-filtered mip levels stay clean at swatch centres down to 4 px cells
        for k in (2, 4):
            m = flat.reshape(256 // k, k, 256 // k, k, 3).mean((1, 3))
            check((np.repeat(np.repeat(m, k, 0), k, 1) == flat).all(), f"{stem} mip 1/{k}")
        js = json.loads((sw / f"{stem}.json").read_text())
        check({k: v["hex"][1:] for k, v in js["swatches"].items()} == want, f"{stem} json")
        check(read_ase((sw / f"{stem}.ase").read_bytes()) == want, f"{stem} ase")
        check(read_aco((sw / f"{stem}.aco").read_bytes()) == want, f"{stem} aco")
        gpl = [l.split("\t") for l in (sw / f"{stem}.gpl").read_text().split("#\n")[1].strip().split("\n")]
        check({n: "".join(f"{int(v):02X}" for v in c.split()) for c, n in gpl} == want, f"{stem} gpl")
        check((sw / f"{stem}.hex").read_text().split() == list(want.values()), f"{stem} hex")
        p = ROOT / style / "demo" / f"diorama_{style}_{theme}.glb"
        if p.exists():
            g, bin_ = glb(p)
            prim = g["meshes"][0]["primitives"]
            check(len(prim) == 1 and len(g["materials"]) == 1, f"{p.name} should be one draw")
            mat = g["materials"][0]
            view = lambda i: g["bufferViews"][i]
            image = lambda t: g["images"][g["textures"][t["index"]]["source"]]
            v = view(image(mat["pbrMetallicRoughness"]["baseColorTexture"])["bufferView"])
            img = np.asarray(Image.open(io.BytesIO(bin_[v.get("byteOffset", 0):][:v["byteLength"]])).convert("RGB")).astype(int)
            check(img.shape == flat.shape and (img == flat).all(), f"{p.name} base colour texture differs")
            check("emissiveTexture" in mat and "metallicRoughnessTexture" in mat["pbrMetallicRoughness"], f"{p.name} maps")
            a = g["accessors"][prim[0]["attributes"]["TEXCOORD_0"]]
            v = view(a["bufferView"])
            uv = np.frombuffer(bin_, "<f4", a["count"] * 2, v.get("byteOffset", 0) + a.get("byteOffset", 0)).reshape(-1, 2)
            check(abs((uv * 16) % 1 - 0.5).max() < 1e-3, f"{p.name} UVs off the swatch centres")
            uv_sets.append(uv)
            bad, parts = inside_out(g, bin_)
            check(bad == 0, f"{p.name}: {bad} of {parts} parts inside-out")
        else:
            check(False, f"missing {p.name}")
    check(all((u == uv_sets[0]).all() for u in uv_sets), f"{style} UVs differ between themes")
print(f"{count - len(fails)} of {count} checks passed")
print(*fails[:30], sep="\n")
sys.exit(bool(fails))
