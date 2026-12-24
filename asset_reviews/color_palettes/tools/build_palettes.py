"""Builds every palette file: sheets, gradient sheets, ORM, emissive, toon ramps and swatch files.

    python build_palettes.py [output folder]      (needs numpy and Pillow)
"""
import json
import math
import struct
import sys
from pathlib import Path

import numpy as np
from PIL import Image

from palette_data import BASE, GLOW, GLOWS, RAMPS, SHAPE, STEPS, SURFACE, THEMES

CELL, GRID = 16, 16  # 16 px cells: whole 4x4 compression blocks, and clean for two mip levels
SIZE = CELL * GRID
VERSION = "1.0"


# ---- colour (OKLab, Bjorn Ottosson)
def to_linear(c):
    c = np.asarray(c, float)
    return np.where(c <= 0.04045, c / 12.92, ((c + 0.055) / 1.055) ** 2.4)


def to_srgb(c):
    c = np.clip(np.asarray(c, float), 0, 1)
    return np.where(c <= 0.0031308, c * 12.92, 1.055 * c ** (1 / 2.4) - 0.055)


M1 = np.array([[0.4122214708, 0.5363325363, 0.0514459929], [0.2119034982, 0.6806995451, 0.1073969566],
               [0.0883024619, 0.2817188376, 0.6299787005]])
M2 = np.array([[0.2104542553, 0.7936177850, -0.0040720468], [1.9779984951, -2.4285922050, 0.4505937099],
               [0.0259040371, 0.7827717662, -0.8086757660]])


def hex_rgb(h):
    return np.array([int(h[i:i + 2], 16) / 255 for i in (0, 2, 4)])


def rgb_hex(c):
    return "".join(f"{int(round(float(v) * 255)):02X}" for v in c)


def oklab(rgb):
    return M2 @ np.cbrt(M1 @ to_linear(rgb))


def from_oklab(lab):
    return np.linalg.inv(M1) @ (np.linalg.inv(M2) @ lab) ** 3


def from_lch(L, C, h):
    """sRGB of an OKLCH colour, chroma reduced until it fits the gamut."""
    def lin(c):
        return from_oklab(np.array([L, c * math.cos(h), c * math.sin(h)]))
    lo, hi = 0.0, C
    ok = lambda v: v.min() >= -1e-4 and v.max() <= 1 + 1e-4
    if ok(lin(C)):
        return to_srgb(lin(C))
    for _ in range(24):
        mid = (lo + hi) / 2
        lo, hi = (mid, hi) if ok(lin(mid)) else (lo, mid)
    return to_srgb(lin(lo))


def turn(h, target, deg):
    """Hue h moved towards target by at most deg degrees."""
    d = (target - h + math.pi) % (2 * math.pi) - math.pi
    return h + max(-math.radians(deg), min(math.radians(deg), d))


def make_ramp(base, shape):
    L, a, b = oklab(base)
    if L > 0.92:  # near-white ramps keep headroom, so the steps above the base stay visible
        base, L = hex_rgb(rgb_hex(from_lch(0.92, math.hypot(a, b), math.atan2(b, a)))), 0.92
    C, h = math.hypot(a, b), math.atan2(b, a)
    top = max(L + (0.985 - L) * shape["top"], min(0.995, L + 0.072))
    dark = L * shape["dark"]
    Ls = [L * shape["ink"], dark, dark + (L - dark) * 0.40, dark + (L - dark) * 0.72, L,
          L + (top - L) * 0.34, L + (top - L) * 0.68, top]
    out = []
    for i, l in enumerate(Ls):
        if i == 4:
            out.append(np.asarray(base, float))
            continue
        k = (4 - i) / 4 if i < 4 else (i - 4) / 3
        hue = turn(h, math.radians(285 if i < 4 else 95), (shape["cool"] if i < 4 else shape["warm"]) * k)
        out.append(from_lch(l, C * (1 + ((shape["cs"] if i < 4 else shape["cl"]) - 1) * k), hue))
    return out


def grade(rgb, theme):
    lab = oklab(rgb)
    if "tint" in theme:
        t, k = theme["tint"]
        tl = oklab(hex_rgb(t))
        lab = lab * (1 - k) + tl * k
    lab = lab * np.array([theme.get("light", 1), theme.get("sat", 1), theme.get("sat", 1)])
    return from_lch(lab[0], math.hypot(lab[1], lab[2]), math.atan2(lab[2], lab[1]))


def make_palette(style, theme_name):
    """{ramp: [8 sRGB colours]} rounded to 8 bits."""
    theme = THEMES[style][theme_name]
    pal = {}
    for r in RAMPS[:-1]:
        base = hex_rgb(theme.get("set", {}).get(r, BASE[style][r]))
        pal[r] = [hex_rgb(rgb_hex(c)) for c in make_ramp(grade(base, theme), SHAPE[style])]
    pal["glow"] = [hex_rgb(h) for h in GLOW[style]]
    return pal


# ---- layout
def cell(ramp, step):
    i = RAMPS.index(ramp)
    return (i // 16) * 8 + step, i % 16


def uv(ramp, step):
    """glTF UV (v down) of a swatch centre."""
    x, y = cell(ramp, step)
    return (x + 0.5) / GRID, (y + 0.5) / GRID


def sheet(fn):
    img = np.zeros((SIZE, SIZE, 3), np.uint8)
    for r in RAMPS:
        for s in range(8):
            x, y = cell(r, s)
            img[y * CELL:(y + 1) * CELL, x * CELL:(x + 1) * CELL] = np.round(np.asarray(fn(r, s)) * 255)
    return Image.fromarray(img)


def gradient_sheet(pal):
    """Same layout with every ramp blended smoothly; at swatch centres it equals the flat sheet."""
    img = np.zeros((SIZE, SIZE, 3), np.uint8)
    for r in RAMPS:
        x0, y = cell(r, 0)
        labs = np.array([oklab(c) for c in pal[r]])
        for px in range(8 * CELL):
            t = min(7.0, max(0.0, px / CELL - 0.5 + 0.5 / CELL))
            if r == "glow" or px % CELL in (CELL // 2 - 1, CELL // 2):  # exact at swatch centres
                c = pal[r][px // CELL]
            else:
                i = min(6, int(t))
                c = to_srgb(from_oklab(labs[i] + (labs[i + 1] - labs[i]) * (t - i)))
            img[y * CELL:(y + 1) * CELL, x0 * CELL + px] = np.round(c * 255)
    return Image.fromarray(img)


def surface(style, theme, ramp):
    """(roughness, metalness) of a ramp."""
    rough, metal, over = SURFACE[style]
    own = THEMES[style][theme].get("rough")
    if own is None:
        return over.get(ramp, (rough, metal))
    r, m = over.get(ramp, (own, metal))
    return (r if ramp == "water" or m > 0 else own), m


def orm_name(style, theme):
    return f"palette_{style}_{theme}_orm.png" if "rough" in THEMES[style][theme] else f"palette_{style}_orm.png"


def swatch_name(r, s):
    return f"glow_{GLOWS[s]}" if r == "glow" else f"{r}_{s}_{STEPS[s]}"


# ---- swatch file formats
def utf16(name):
    return struct.pack(">H", len(name) + 1) + name.encode("utf-16-be") + b"\0\0"


def write_ase(path, title, pal):
    blocks = []
    for r in RAMPS:
        blocks.append(struct.pack(">H", 0xC001) + struct.pack(">I", len(utf16(r))) + utf16(r))
        for s, c in enumerate(pal[r]):
            body = utf16(swatch_name(r, s)) + b"RGB " + struct.pack(">3f", *c) + struct.pack(">H", 2)
            blocks.append(struct.pack(">HI", 0x0001, len(body)) + body)
        blocks.append(struct.pack(">HI", 0xC002, 0))
    path.write_bytes(b"ASEF" + struct.pack(">HHI", 1, 0, len(blocks)) + b"".join(blocks))


def write_aco(path, title, pal):
    items = [(swatch_name(r, s), c) for r in RAMPS for s, c in enumerate(pal[r])]
    v1 = v2 = b""
    for name, c in items:
        col = struct.pack(">5H", 0, *[int(round(v * 255)) * 257 for v in c], 0)
        v1 += col
        v2 += col + b"\0\0" + utf16(name)
    path.write_bytes(struct.pack(">HH", 1, len(items)) + v1 + struct.pack(">HH", 2, len(items)) + v2)


def write_gpl(path, title, pal):
    rows = [f"{int(round(c[0]*255)):3d} {int(round(c[1]*255)):3d} {int(round(c[2]*255)):3d}\t{swatch_name(r, s)}"
            for r in RAMPS for s, c in enumerate(pal[r])]
    path.write_text(f"GIMP Palette\nName: {title}\nColumns: 8\n#\n" + "\n".join(rows) + "\n", encoding="utf-8", newline="\n")


def write_json(path, style, theme, pal):
    sw = {}
    for r in RAMPS:
        rough, metal = surface(style, theme, r)
        for s, c in enumerate(pal[r]):
            lin = to_linear(c)
            sw[swatch_name(r, s)] = dict(
                hex="#" + rgb_hex(c), rgb=[int(round(v * 255)) for v in c], linear=[round(float(v), 5) for v in lin],
                uv=list(uv(r, s)), cell=list(cell(r, s)), roughness=rough, metallic=metal, emissive=r == "glow")
    data = dict(name=f"{style}/{theme}", version=VERSION, style=style, theme=theme, orm=orm_name(style, theme), sheet_px=SIZE, cell_px=CELL,
                uv_convention="glTF, v down; Blender, Unity and Godot meshes: use 1 - v where v points up", steps=STEPS,
                ramps={r: ["#" + rgb_hex(c) for c in pal[r]] for r in RAMPS}, swatches=sw)
    path.write_text(json.dumps(data, indent=1), encoding="utf-8", newline="\n")


# ---- toon light ramps: x = N dot L remapped 0..1, dark to lit; multiply over the base colour
def toon_ramps(folder):
    shadow, mid, lit = (np.array([0.58, 0.56, 0.78]), np.array([0.82, 0.80, 0.93]), np.ones(3))
    x = (np.arange(256) + 0.5) / 256
    step = lambda e, w: np.clip((x - e) / w + 0.5, 0, 1)[:, None]
    for name, img in {
        "2tone_hard": shadow + (lit - shadow) * step(0.5, 0.008),
        "3tone_hard": shadow + (mid - shadow) * step(0.42, 0.008) + (lit - mid) * step(0.64, 0.008),
        "3tone_soft": shadow + (mid - shadow) * step(0.42, 0.07) + (lit - mid) * step(0.64, 0.07),
    }.items():
        Image.fromarray(np.repeat(np.round(img * 255).astype(np.uint8)[None], 8, 0)).save(folder / f"toon_light_ramp_{name}.png")


def build(out):
    for style, themes in THEMES.items():
        tex, sw = out / style / "textures", out / style / "swatches"
        tex.mkdir(parents=True, exist_ok=True)
        sw.mkdir(parents=True, exist_ok=True)
        for theme in themes:
            pal = make_palette(style, theme)
            stem = f"palette_{style}_{theme}"
            sheet(lambda r, s: pal[r][s]).save(tex / f"{stem}.png")
            gradient_sheet(pal).save(tex / f"{stem}_gradient.png")
            title = f"{style.title()} {theme.replace('_', ' ').title()}"
            write_gpl(sw / f"{stem}.gpl", title, pal)
            write_ase(sw / f"{stem}.ase", title, pal)
            write_aco(sw / f"{stem}.aco", title, pal)
            write_json(sw / f"{stem}.json", style, theme, pal)
            (sw / f"{stem}.hex").write_text("\n".join(rgb_hex(c) for r in RAMPS for c in pal[r]) + "\n", newline="\n")
            sheet(lambda r, s: (1.0, *surface(style, theme, r))).save(tex / orm_name(style, theme))
        # shared by all themes of a style
        sheet(lambda r, s: hex_rgb(GLOW[style][s]) if r == "glow" else (0, 0, 0)).save(tex / f"palette_{style}_emissive.png")
        if style == "toon":
            toon_ramps(tex)


if __name__ == "__main__":
    root = Path(sys.argv[1]) if len(sys.argv) > 1 else Path(__file__).resolve().parent.parent
    build(root)
    print("built", sum(len(t) for t in THEMES.values()), "palettes in", root)
