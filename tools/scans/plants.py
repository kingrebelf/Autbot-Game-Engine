#!/usr/bin/env python3
"""plants.py <folder of downloads> <engine folder>: cuts plants and bark out of photo scans for src/vegtex.rs.
The downloads are the 2K JPG sets of ambientCG (acg_<id>/) and Poly Haven (ph_<id>/), all CC0; assets/scans/SOURCES.json
lists them. Every leaf is turned upright, base at the bottom middle, and scaled to one length: `<set>_c.jpg` holds the
colours, `<set>_m.jpg` the outline as a distance (r: a half on the rim, 1 where it lies RANGE pixels inside), the light let
through (g) and the relief's height (b), in square cells side by side.
Needs numpy, scipy and opencv."""
import glob, os, sys
import cv2, numpy as np
from scipy import ndimage as nd

SRC, ENGINE = sys.argv[1], sys.argv[2]
OUT = os.path.join(ENGINE, "assets/scans/plants")
CELL = 512
RANGE = 24.0
# set: (cell px, columns, [(source, which picture, shape number, where its tip points in degrees, stray lines to wipe in px)])
SETS = {
    "oak": (CELL, 3, [("acg_LeafSet016", "", i, 90, 0) for i in (0, 3, 5, 1, 4, 2)]),
    "beech": (CELL, 3, [("acg_LeafSet024", "", i, 90, 0) for i in (1, 0, 2, 4, 5, 3)]),
    "maple": (CELL, 2, [("acg_LeafSet010", "", i, 90, 0) for i in (0, 3, 2, 1)]),
    "birch": (CELL, 2, [("ph_shrub_01", "", 0, 92, 7), ("ph_shrub_01", "", 9, 97, 7), ("ph_shrub_01", "", 8, 75, 7), ("ph_shrub_01", "", 5, 100, 7)]),
    "shrub": (CELL, 3, [("acg_LeafSet014", "", i, 90, 0) for i in (2, 0, 1, 5, 3, 4)]),
    "willow": (CELL, 3, [("ph_shrub_02", "", 4, None, 7), ("ph_shrub_02", "", 7, None, 7), ("ph_shrub_02", "", 5, None, 7)]),
    "fern": (CELL, 5, [("ph_fern_02", "", i, None, 0) for i in (0, 1, 2, 3, 4)]),
    "pinnate": (1024, 2, [("ph_jacaranda_tree", "leaves", 0, 0, 0), ("ph_jacaranda_tree", "leaves", 2, 180, 0)]),
    "fir": (1024, 2, [("ph_fir_tree_01", "twig", 6, 90, 0), ("ph_fir_tree_01", "twig", 7, 90, 0), ("ph_fir_tree_01", "twig", 1, 88, 0), ("ph_fir_tree_01", "twig", 2, 90, 0)]),
    "flat": (1024, 2, [("acg_LeafSet019", "", 1, 180, 0), ("acg_LeafSet019", "", 2, 180, 0)]),
    "pine": (1024, 2, [("ph_pine_tree_01", "twig", 1, 90, 0), ("ph_pine_tree_01", "twig", 2, 20, 0)]),
    "daisy": (256, 3, [("acg_FlowerSet001", "", i, 90, 0) for i in range(6)]),
    "yellow": (256, 5, [("ph_celandine_01", "", 4, 90, 0), ("ph_celandine_01", "", 5, 90, 0), ("ph_celandine_01", "", 6, 90, 0), ("ph_dandelion_01", "", 1, 90, 0), ("ph_dandelion_01", "", 0, 90, 0)]),
    "dock": (CELL, 2, [("ph_weed_plant_02", "", i, 180, 9) for i in (4, 6, 1, 3)]),
}
# name: (source, picture side in px)
BARKS = {"bark_oak": "acg_Bark001", "bark_maple": "ph_bark_willow_02", "bark_beech": "ph_chinese_hackberry_bark", "bark_pine": "ph_pine_bark",
         "bark_spruce": "acg_Bark004", "bark_palm": "ph_palm_tree_bark", "bark_fig": "ph_japanese_zelkova_bark"}


def pick(d, part, words):
    for f in sorted(glob.glob(os.path.join(SRC, d, "*"))):
        b = os.path.basename(f).lower()
        if part in b.replace(d[3:].lower(), "", 1) and any(w in b for w in words):
            return f
    return None


def load(d, part, words, gray=False):
    f = pick(d, part, words)
    return None if f is None else cv2.imread(f, 0 if gray else 1)


def shapes(alpha):
    lab, n = nd.label(alpha > 110)
    ob = nd.find_objects(lab)
    ar = nd.sum(np.ones_like(lab), lab, range(1, n + 1))
    return lab, [i + 1 for i in range(n) if ar[i] > 4000], ob


def spread_colour(c, mask):
    """Colours run out over the background, so that smaller pictures of a leaf have no dark rim."""
    core = cv2.erode(mask.astype(np.uint8), np.ones((3, 3), np.uint8)) > 0
    if not core.any():
        core = mask
    i = nd.distance_transform_edt(~core, return_distances=False, return_indices=True)
    return c[i[0], i[1]]


def cut(src, part, k, tip, wipe, cell):
    c = load(src, part, ["_color", "_diff"])
    a = load(src, part, ["opacity", "alpha"], True)
    h = load(src, part, ["displacement", "_disp"], True)
    if a.shape != c.shape[:2]:
        a = cv2.resize(a, (c.shape[1], c.shape[0]))
    h = np.full(a.shape, 128, np.uint8) if h is None else cv2.resize(h, (c.shape[1], c.shape[0]))
    lab, ids, _ = shapes(a)
    m = lab == ids[k]
    if wipe:
        e = cv2.getStructuringElement(cv2.MORPH_ELLIPSE, (wipe * 2 + 1, wipe * 2 + 1))
        o = cv2.morphologyEx(m.astype(np.uint8), cv2.MORPH_OPEN, e)
        # (patches of the atlas that belong to no leaf are near black)
        o &= (cv2.GaussianBlur(c, (0, 0), 4).max(axis=2) > 52).astype(np.uint8)
        l2, n2 = nd.label(o)
        m = l2 == (1 + int(np.argmax(nd.sum(o, l2, range(1, n2 + 1)))))
    soft = np.where(cv2.dilate(m.astype(np.uint8), np.ones((5, 5), np.uint8)) > 0, a, 0).astype(np.uint8)
    if wipe:
        soft = np.where(m, 255, 0).astype(np.uint8)
    ys, xs = np.nonzero(m)
    p = np.stack([xs, ys], 1).astype(np.float64)
    if tip is None:  # long leaves: along their own axis, tip up
        q = p[:: max(1, len(p) // 20000)]
        w, v = np.linalg.eigh(np.cov((q - q.mean(0)).T))
        ax = v[:, 1]
        ax = ax if ax[1] < 0 else -ax
    else:
        ax = np.array([np.cos(np.radians(tip)), -np.sin(np.radians(tip))])
    side = np.array([-ax[1], ax[0]])
    t, s = p @ ax, p @ side
    t0, t1 = np.percentile(t, 0.02), np.percentile(t, 99.98)
    length = t1 - t0
    # its middle line: where it starts (the lowest twentieth)
    low = s[t < t0 + 0.05 * length]
    s0 = np.median(low)
    wide = max(s.max() - s0, s0 - s.min()) / 0.485
    scale = 0.965 * cell / max(length, wide)
    org = ax * t0 + side * s0
    # picture (u right, v down) -> source
    k0 = 1.0 / scale
    A = np.array([[side[0] * k0, -ax[0] * k0, 0], [side[1] * k0, -ax[1] * k0, 0]])
    u0 = np.array([cell / 2, cell - 0.0175 * cell])
    A[:, 2] = org - A[:, :2] @ u0
    cs = spread_colour(c, m)
    if scale < 1:
        sg = 0.4 / scale
        cs, soft, h = (cv2.GaussianBlur(x, (0, 0), sg) for x in (cs, soft, h))
    f = cv2.INTER_CUBIC | cv2.WARP_INVERSE_MAP
    oc = cv2.warpAffine(cs, A, (cell, cell), flags=f, borderMode=cv2.BORDER_REPLICATE)
    oa = cv2.warpAffine(soft, A, (cell, cell), flags=f)
    oh = cv2.warpAffine(h, A, (cell, cell), flags=f, borderMode=cv2.BORDER_REPLICATE)
    if oa[:4].max() > 200 or oa[:, :3].max() > 200:
        print("  touches the rim:", src, k)
    return oc, oa, oh


def leaves():
    for name, (cell, cols, items) in SETS.items():
        rows = (len(items) + cols - 1) // cols
        C = np.zeros((rows * cell, cols * cell, 3), np.uint8)
        M = np.zeros_like(C)
        for i, it in enumerate(items):
            oc, oa, oh = cut(*it, cell)
            y, x = i // cols * cell, i % cols * cell
            C[y:y + cell, x:x + cell] = oc
            # light comes through the blade and hardly through the ribs, which stand out paler or darker than their surroundings
            g = oc.astype(np.float32).mean(2)
            rib = np.abs(g - cv2.GaussianBlur(g, (0, 0), cell / 40))
            tr = np.clip(232 - rib * 4.0, 90, 235)
            inside = oa > 128
            if inside.any():
                lo, hi = np.percentile(oh[inside], [2, 98])
                oh = np.clip((oh.astype(np.float32) - lo) / max(hi - lo, 1) * 255, 0, 255)
            # (sub-pixel: the opacity itself says how far the rim is where it crosses a pixel)
            din, dout = nd.distance_transform_edt(inside), nd.distance_transform_edt(~inside)
            sd = np.where(inside, din - 0.5, 0.5 - dout)
            sd = np.where(np.abs(sd) < 1.0, 0.5 * sd + 0.5 * (oa / 255.0 * 2.0 - 1.0), sd)
            if name not in ("fern", "pinnate", "fir", "flat", "pine"):
                sd = cv2.GaussianBlur(sd.astype(np.float32), (0, 0), 1.6)  # a clean outline when seen larger than it was taken
            sd = np.clip(sd / RANGE * 0.5 + 0.5, 0, 1) * 255
            M[y:y + cell, x:x + cell] = np.stack([oh, tr, sd], 2)  # b, g, r
        cv2.imwrite(f"{OUT}/leaves/{name}_c.jpg", C, [cv2.IMWRITE_JPEG_QUALITY, 84])
        cv2.imwrite(f"{OUT}/leaves/{name}_m.jpg", M, [cv2.IMWRITE_JPEG_QUALITY, 74, cv2.IMWRITE_JPEG_SAMPLING_FACTOR, 0x111111])
        print(name, C.shape, (os.path.getsize(f"{OUT}/leaves/{name}_c.jpg") + os.path.getsize(f"{OUT}/leaves/{name}_m.jpg")) // 1024, "KB")


def save(name, c, h, r):
    """A bark in the format of src/scans.rs (bottom row first): colour; normal and height; roughness."""
    n = h.shape[0]
    c, h, r = (np.flipud(np.clip(x, 0, 255).astype(np.float32)) for x in (c, h, r))
    k = 0.02 * n / 255  # (relief 2 % of the square: the engine takes the normals from the height, others may not)
    nx, ny = -(np.roll(h, -1, 1) - np.roll(h, 1, 1)) / 2 * k, -(np.roll(h, -1, 0) - np.roll(h, 1, 0)) / 2 * k
    z = np.sqrt(nx * nx + ny * ny + 1)
    s = np.stack([h, (ny / z * 0.5 + 0.5) * 255, (nx / z * 0.5 + 0.5) * 255], 2)
    rr = cv2.resize(r, (n // 4, n // 4), interpolation=cv2.INTER_AREA)
    full = [cv2.IMWRITE_JPEG_QUALITY, 78, cv2.IMWRITE_JPEG_SAMPLING_FACTOR, 0x111111]
    cv2.imwrite(f"{OUT}/{name}_c.jpg", c.astype(np.uint8), [cv2.IMWRITE_JPEG_QUALITY, 85])
    cv2.imwrite(f"{OUT}/{name}_s.jpg", s.astype(np.uint8), full)
    cv2.imwrite(f"{OUT}/{name}_r.jpg", np.stack([rr * 0, rr * 0 + 255, rr], 2).astype(np.uint8), [cv2.IMWRITE_JPEG_QUALITY, 80])


def birch(n=1024):
    """No free scan of birch: a cherry's bark, which has the same silky skin and rows of lenticels, bleached to a birch's
    white, with the birch's black, rough scars (an oak's bark) let into it."""
    c = cv2.resize(load("ph_sakura_bark", "", ["_diff"]), (n, n), interpolation=cv2.INTER_AREA).astype(np.float32) / 255
    h = cv2.resize(load("ph_sakura_bark", "", ["_disp"], True), (n, n), interpolation=cv2.INTER_AREA).astype(np.float32) / 255
    o = cv2.resize(load("acg_Bark001", "", ["_color"]), (n, n), interpolation=cv2.INTER_AREA).astype(np.float32) / 255
    oh = cv2.resize(load("acg_Bark001", "", ["displacement"], True), (n, n), interpolation=cv2.INTER_AREA).astype(np.float32) / 255
    wrap = lambda x, sx, sy: nd.gaussian_filter(x, (sy, sx), mode="wrap")
    lin = c ** 2.2
    g = lin.mean(2)
    detail = g / wrap(g, n / 14, n / 14)
    hue = lin / np.maximum(g, 1e-3)[..., None]
    rng = np.random.default_rng(7)
    noise = lambda sx, sy: (lambda q: (q - q.mean()) / q.std())(wrap(rng.standard_normal((n, n)), sx, sy))
    white = np.array([0.52, 0.575, 0.60])  # b, g, r
    flush = np.clip(noise(90, 26) * 0.5 + 0.1, 0, 1)[..., None]  # where the outer skin has peeled: buff and pink
    base = white * (1 - 0.55 * flush) + np.array([0.27, 0.36, 0.47]) * 0.55 * flush
    out = base * (1 + 0.35 * (hue - 1)) * np.clip(detail, 0.12, 1.5)[..., None] ** 1.55
    # the scars: low wide lozenges with ragged rims, where branches were, and short dark dashes
    v, u = np.mgrid[0:n, 0:n] / n
    m = np.zeros((n, n), np.float32)
    rag = noise(5, 3) * 0.10 + noise(22, 8) * 0.16
    for x, y, w, t in [(0.20, 0.16, 0.13, 0.055), (0.67, 0.36, 0.10, 0.040), (0.42, 0.63, 0.15, 0.070), (0.88, 0.84, 0.09, 0.035)]:
        dx, dy = (np.abs((a + 0.5) % 1 - 0.5) for a in (u - x, v - y))
        m = np.maximum(m, np.clip((1 - dx / w - dy / t + rag) * 5, 0, 1))
    dash = np.clip((noise(16, 1.6) - 2.25) * 2.5, 0, 1)
    m2 = np.maximum(m, dash * 0.8)[..., None]
    dark = (o ** 2.2) * 0.32 + 0.012
    out = out * (1 - m2) + dark * m2
    # a grey, shaded rim round a scar
    out *= (1 - 0.35 * np.clip(wrap(m, 7, 5) * (1 - m) * 2, 0, 1))[..., None]
    hh = h - wrap(h, n / 9, n / 9)
    hh = np.clip(0.60 + hh / max(hh.std(), 1e-4) * 0.085, 0, 1)
    ho = np.clip((oh - oh.min()) / np.ptp(oh), 0, 1)
    hh = hh * (1 - m) + (0.15 + 0.85 * ho) * m
    r = 0.55 + 0.35 * m2[..., 0]
    save("bark_birch", np.clip(out, 0, 1) ** (1 / 2.2) * 255, hh * 255, r * 255)


def barks(n=1024):
    birch(n)
    for name, src in BARKS.items():
        c = cv2.resize(load(src, "", ["_color", "_diff"]), (n, n), interpolation=cv2.INTER_AREA)
        h = cv2.imread(pick(src, "", ["displacement", "_disp"]), cv2.IMREAD_UNCHANGED)
        h = h[..., 0] if h.ndim == 3 else h
        h = cv2.resize(h.astype(np.float32), (n, n), interpolation=cv2.INTER_AREA)
        r = cv2.resize(load(src, "", ["roughness", "_rough"], True), (n, n), interpolation=cv2.INTER_AREA)
        # broad swellings are the stem's own shape, not its bark
        pad = n // 4
        big = np.pad(h, pad, mode="wrap")
        broad = cv2.GaussianBlur(big, (0, 0), n / 9)[pad:-pad, pad:-pad]
        h = h - 0.75 * broad
        lo, hi = np.percentile(h, [0.5, 99.5])
        h = np.clip((h - lo) / (hi - lo) * 255, 0, 255)
        save(name, c, h, r)
        print(name, (os.path.getsize(f"{OUT}/{name}_c.jpg") + os.path.getsize(f"{OUT}/{name}_s.jpg")) // 1024, "KB")


os.makedirs(OUT + "/leaves", exist_ok=True)
leaves()
barks()
