#!/usr/bin/env python3
"""walls.py [folder of downloads]: the two pictures of assets/scans/walls that pack.py cannot make by itself.

  bricks  64 single bricks cut out of photographed walls, 4 to a row, each with half of the joint round it. The shader
          (entity.wgsl, brick) lays a wall out of them, so it never repeats and any bond can be laid. Rows 0 to 5 are
          new wire-cut bricks, 6 to 10 reclaimed ones, 11 to 15 hand-made medieval ones (`BRICKS`). The height channel
          holds the outline instead: 1 on the brick, 0 on the mortar.
  thatch  a reed roof without the ridge the photo shows at its top, joined to a tile again

The downloads are Poly Haven's 2K JPG maps (CC0, assets/scans/SOURCES.json) under their own names, as pack.py keeps
them in $SCAN_CACHE. Needs numpy, PIL and scipy."""
import os, sys
import numpy as np
from PIL import Image
from scipy import ndimage as nd
import pack

SRC = sys.argv[1] if len(sys.argv) > 1 else pack.CACHE
OUT = os.path.join(pack.ROOT, "assets/scans/walls")
N, COLS, ROWS = 1024, 4, 16
CELL = (0.225, 0.069)  # metres, brick and joint: the same as in entity.wgsl
JOINT = 0.010
# source, first row, rows, how many metres of brick are long and high in the photo's own proportions
BRICKS = [("red_brick", 0, 6), ("brick_wall_02", 6, 5), ("medieval_red_brick", 11, 5)]


def read(i, role):
    for m in {"diff": ["diff", "diffuse", "col", "col_01"]}.get(role, [role]):
        f = f"{SRC}/{i}_{m}_2k.jpg"
        if os.path.exists(f):
            return Image.open(f)
    raise SystemExit(f"{SRC}: no {role} map of {i}")


def rgb(i, role):
    return np.asarray(read(i, role).convert("RGB")).astype(np.float32) / 255


def outline(i, c):
    """How much each pixel is brick, by colour: fired clay is red or dark, the mortar pale and grey."""
    red = (c[..., 0] - c[..., 2]) / np.maximum(c.max(-1), 0.05)
    lum = c.mean(-1)
    lum = nd.gaussian_filter(lum, 1.2, mode="wrap")
    red = nd.gaussian_filter(red, 1.2, mode="wrap")
    if i == "brick_wall_02":
        return np.clip(np.maximum((red - 0.27) / 0.10, (0.50 - lum) / 0.08), 0, 1)
    if i == "red_brick":
        return np.clip((red - 0.34) / 0.12, 0, 1)
    return np.clip((red - 0.36) / 0.12, 0, 1)


def faces(mask):
    """The boxes of whole stretchers, the best filled first."""
    solid = nd.binary_opening(nd.binary_fill_holes(mask > 0.5), np.ones((13, 25)))
    lab, _ = nd.label(solid)
    out = []
    for k, (sy, sx) in enumerate(nd.find_objects(lab)):
        h, w = sy.stop - sy.start, sx.stop - sx.start
        if sy.start < 12 or sx.start < 12 or sy.stop > mask.shape[0] - 12 or sx.stop > mask.shape[1] - 12 or not 2.7 < w / h < 5.2 or h < 40:
            continue
        # (the box of nearly all of it: a crumb of mortar must not widen it)
        m = lab[sy, sx] == k + 1
        ys, xs = np.where(m.mean(1) > 0.35)[0], np.where(m.mean(0) > 0.35)[0]
        if not len(ys) or not len(xs):
            continue
        out.append((float(m.mean()), sy.start + ys[0], sy.start + ys[-1] + 1, sx.start + xs[0], sx.start + xs[-1] + 1))
    return sorted(out, reverse=True)


def bricks():
    cw, ch = N // COLS, N // ROWS
    col, srf, rgh = (np.zeros((N, N, 3), np.float32) for _ in range(3))
    for i, first, rows in BRICKS:
        c, n = rgb(i, "diff"), rgb(i, "nor_gl")
        r, a = pack.gray(read(i, "rough")), pack.gray(read(i, "ao"))
        mask = outline(i, c)
        lin = c**2.2
        found = faces(mask)
        print(i, "whole bricks:", len(found))
        assert len(found) >= rows * COLS, i
        found = found[: rows * COLS]
        on = mask > 0.6
        mean = lin[on].mean(0)
        lum = lin @ np.array([0.3, 0.6, 0.1], np.float32)
        # a tint round the wall's mean colour, its hues held back: the brick will be fired to other colours
        t = 0.6 * lin / mean + 0.4 * (lum / lum[on].mean())[..., None]
        t = np.where(mask[..., None] > 0.02, 1 + (t - 1) * mask[..., None], 1.0)
        for k, (_, y0, y1, x0, x1) in enumerate(found):
            # metres to pixels of this brick; half a joint more on every side
            px, py = (x1 - x0) / (CELL[0] - JOINT), (y1 - y0) / (CELL[1] - JOINT)
            mx, my = 0.5 * JOINT * px, 0.5 * JOINT * py
            box = (x0 - mx, y0 - my, x1 + mx, y1 + my)
            cut = lambda p: np.asarray(Image.fromarray(p.astype(np.float32)).resize((cw, ch), Image.BICUBIC, box=box))
            oy, ox = N - (first + k // COLS + 1) * ch, (k % COLS) * cw  # (row 0 at the bottom: v points up)
            s = np.s_[oy : oy + ch, ox : ox + cw]
            for q in range(3):
                col[s][..., q] = cut(t[..., q])
            for q in range(2):
                srf[s][..., q] = cut(n[..., q])
            srf[s][..., 2] = cut(mask)
            rgh[s][..., 0], rgh[s][..., 1] = cut(r), cut(a)
    srf[..., :2] += 0.5 - srf[..., :2].mean((0, 1))
    col = np.clip(col * 0.22, 0, 1) ** (1 / 2.2)
    write("bricks", col, srf, rgh)


def thatch():
    i = "reed_roof_04"
    c, n = rgb(i, "diff"), rgb(i, "nor_gl")
    h, r, a = (pack.gray(read(i, m)) for m in ("disp", "rough", "ao"))
    e = c.shape[0]
    top, lap = int(e * 0.16), int(e * 0.14)
    both = np.dstack([c**2.2, n[..., :2], h, r, a])[top:]
    # the bottom runs over the top, reed by reed: joined where the noise of the stems says
    body, tail = both[lap:].copy(), both[:lap]
    rng = np.random.default_rng(3)
    w = np.linspace(0, 1, lap)[:, None] + 0.35 * nd.gaussian_filter(rng.standard_normal((lap, e)), (24, 2), mode="wrap") * 12
    w = np.clip((w - 0.4) / 0.2, 0, 1)[..., None]
    body[-lap:] = body[-lap:] * (1 - w) + tail * w
    m = [np.asarray(Image.fromarray(body[..., q].astype(np.float32)).resize((N, N), Image.LANCZOS)) for q in range(body.shape[2])]
    lin = np.dstack(m[:3])
    for q in range(3):
        lin[..., q] *= lin[..., q].mean() / np.maximum(pack.blur(lin[..., q], 1.6), 1e-3)
    hh = m[5] - pack.blur(m[5], 1.5)
    lo, hi = np.percentile(hh, 0.5), np.percentile(hh, 99.5)
    s = np.dstack([m[3], m[4], np.clip((hh - lo) / (hi - lo), 0, 1)])
    s[..., :2] += 0.5 - s[..., :2].mean((0, 1))
    write("thatch", np.clip(lin, 0, 1) ** (1 / 2.2), s, np.dstack([m[6], m[7], 0 * m[7]]))


def write(name, c, s, r):
    os.makedirs(OUT, exist_ok=True)
    pack.save(c, f"{OUT}/{name}_c.jpg", 85, 0)
    pack.save(s, f"{OUT}/{name}_s.jpg", 80, 0)
    pack.save(r[::2, ::2], f"{OUT}/{name}_r.jpg", 70, 2)
    print(name, "KB", [os.path.getsize(f"{OUT}/{name}_{x}.jpg") // 1024 for x in "csr"])


if __name__ == "__main__":
    bricks()
    thatch()
