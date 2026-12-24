"""Pack the CC0 MakeHuman data the character generator is built on into assets/human/people.bin.

    python3 -I tools/human/pack_human.py <data dir> assets/human/people.bin

<data dir> holds makehuman-master/ (base mesh, targets), mpfb2/ (the game-engine rig and its weights),
simgine/ (clothes, hair, eyes, teeth, lashes, brows; only files whose header says CC0 are read) and skins/ (the
eighteen system skins). assets/human/LICENSES.md lists them. Needs numpy, scipy and pillow.

The file: "AHUM", u32 header length, zlib'd JSON header, then blobs. The header names every array (type, shape,
offset, length, zlib'd) and image. Nothing here is copied from MakeHuman's programs: only its CC0 data is used.
Garments are cut out of the suits they come in, logos are painted out, colours are divided out (a garment is
tinted when it is worn), every skin gets a painted base layer, and what MakeHuman has no garment for (dress, coat,
vest, caps, boots) is shaped here from its helper geometry.
"""
import io, json, os, sys, zlib
import numpy as np

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import beard  # noqa: E402
from mhlib import Clo, Obj, target  # noqa: E402
from PIL import Image, ImageDraw  # noqa: E402
from scipy import ndimage as nd  # noqa: E402
from scipy.sparse import coo_matrix  # noqa: E402
from scipy.sparse.csgraph import connected_components  # noqa: E402
from scipy.spatial import cKDTree  # noqa: E402

ROOT = sys.argv[1] if len(sys.argv) > 1 else "/home/claude/mh"
OUT = sys.argv[2] if len(sys.argv) > 2 else "assets/human/people.bin"
D = f"{ROOT}/makehuman-master/makehuman/data/"
I = f"{ROOT}/simgine/characters/visuals/make_human/items/"
RIG = f"{ROOT}/mpfb2/src/mpfb/data/rigs/standard/"
rng = np.random.default_rng(7)


class Pack:
    def __init__(s):
        s.head, s.data = {"arrays": {}, "images": {}}, bytearray()

    def blob(s, b):
        o = len(s.data)
        s.data += b
        return o, len(b)

    def arr(s, name, a):
        a = np.ascontiguousarray(a)
        raw = a.tobytes()
        if a.dtype.itemsize > 1:  # byte planes compress better
            raw = np.frombuffer(raw, np.uint8).reshape(-1, a.dtype.itemsize).T.tobytes()
        o, n = s.blob(zlib.compress(raw, 9))
        s.head["arrays"][name] = [a.dtype.str[1:], list(a.shape), o, n]

    def img(s, name, im, q=86):
        im = Image.fromarray(im) if isinstance(im, np.ndarray) else im
        b = io.BytesIO()
        im.save(b, "JPEG", quality=q, subsampling=0 if q > 90 else 2)
        o, n = s.blob(b.getvalue())
        # (the mean colour, linear: what stands in for the picture where it is not sampled)
        a = np.asarray(im.resize((64, 64), Image.BOX)).reshape(64 * 64, -1) / 255.0
        s.head["images"][name] = [im.width, im.height, len(im.getbands()), o, n, [round(float(x), 4) for x in (a ** 2.2).mean(0)]]

    def save(s, path):
        h = zlib.compress(json.dumps(s.head, separators=(",", ":")).encode(), 9)
        with open(path, "wb") as f:
            f.write(b"AHUM" + len(h).to_bytes(4, "little") + h + bytes(s.data))
        print(path, os.path.getsize(path) / 1e6, "MB")


P = Pack()
H = P.head
base = Obj(D + "3dobjs/base.obj")
NV = len(base.v)
GF = {}
for fc, g in zip(base.faces, base.groups):
    GF.setdefault(g, []).append(fc)


def tri_corners(faces):
    return np.array([(f[0], f[k], f[k + 1]) for f in faces for k in range(1, len(f) - 1)], np.int32).reshape(-1, 3, 2)


GT = {g: tri_corners(f) for g, f in GF.items()}
BT = GT["body"]
T = lambda p: target(D + "targets/" + p + ".target", NV)
exists = lambda p: os.path.exists(D + "targets/" + p + ".target")

# ---------------------------------------------------------------- body shapes
macro = {}


def add_target(name, d):
    m = np.abs(d).max(1) > 5e-4
    m[HIDE] = False
    if not m.any():
        return
    idx = np.nonzero(m)[0].astype(np.uint16)
    s = float(np.abs(d[idx]).max()) / 32000
    P.arr("t/" + name + "/i", np.diff(idx, prepend=0).astype(np.uint16))
    # (offsets run smoothly along the vertex order: differences are small numbers)
    q = np.round(d[idx] / s).astype(np.int32)
    P.arr("t/" + name + "/d", np.diff(q, axis=0, prepend=0).astype(np.int16).T)
    H["targets"][name] = s


H["targets"] = {}
HIDE = np.unique(GT["helper-genital"][:, :, 0])
MACRO = {}
for r in ("caucasian", "african", "asian"):
    for g in ("male", "female"):
        for a in ("baby", "child", "young", "old"):
            MACRO[f"{r}-{g}-{a}"] = T(f"macrodetails/{r}-{g}-{a}")
for g in ("male", "female"):
    for a in ("baby", "child", "young", "old"):
        for m in ("min", "average", "max"):
            for w in ("min", "average", "max"):
                if a in ("baby", "child") and m != "average":
                    continue
                MACRO[f"{g}-{a}-{m}-{w}"] = T(f"macrodetails/universal-{g}-{a}-{m}muscle-{w}weight")
        for h in ("min", "max"):
            MACRO[f"height-{g}-{a}-{h}"] = T(f"macrodetails/height/{g}-{a}-averagemuscle-averageweight-{h}height")
        p = f"macrodetails/proportions/{g}-{a}-averagemuscle-averageweight-idealproportions"
        if exists(p):
            MACRO[f"ideal-{g}-{a}"] = T(p)
for k, d in MACRO.items():
    add_target("m/" + k, d)


def lr(p):
    """A left and right pair as one target."""
    return T(p.replace("/l-", "/l-")) + T(p.replace("/l-", "/r-")) if "/l-" in p else T(p)


# every slider: what a value of -1 and +1 add (sums of detail targets, with weights)
AXES = {
    "jaw_width": (["chin/chin-width-decr", "chin/chin-bones-decr:.6", "head/head-triangular:.0"], ["chin/chin-width-incr", "chin/chin-bones-incr:.6"]),
    "chin": (["chin/chin-prominent-decr", "chin/chin-height-decr:.7"], ["chin/chin-prominent-incr", "chin/chin-height-incr:.7"]),
    "cheekbones": (["cheek/l-cheek-bones-decr"], ["cheek/l-cheek-bones-incr"]),
    "nose_length": (["nose/nose-scale-vert-decr", "nose/nose-scale-depth-decr:.6"], ["nose/nose-scale-vert-incr", "nose/nose-scale-depth-incr:.6"]),
    "nose_width": (["nose/nose-scale-horiz-decr", "nose/nose-nostrils-width-decr:.6"], ["nose/nose-scale-horiz-incr", "nose/nose-nostrils-width-incr:.6"]),
    "nose_bridge": (["nose/nose-curve-concave", "nose/nose-hump-decr:.5"], ["nose/nose-hump-incr", "nose/nose-greek-incr:.5"]),
    "eye_size": (["eyes/l-eye-scale-decr"], ["eyes/l-eye-scale-incr"]),
    "eye_spacing": (["eyes/l-eye-trans-in"], ["eyes/l-eye-trans-out"]),
    "eye_tilt": (["eyes/l-eye-corner1-down"], ["eyes/l-eye-corner1-up"]),
    "brow": (["eyebrows/eyebrows-trans-backward", "eyebrows/eyebrows-trans-up:.5"], ["eyebrows/eyebrows-trans-forward", "eyebrows/eyebrows-trans-down:.5"]),
    "lip_fullness": (["mouth/mouth-lowerlip-volume-decr", "mouth/mouth-upperlip-volume-decr", "mouth/mouth-lowerlip-height-decr:.6", "mouth/mouth-upperlip-height-decr:.6"],
                     ["mouth/mouth-lowerlip-volume-incr", "mouth/mouth-upperlip-volume-incr", "mouth/mouth-lowerlip-height-incr:.6", "mouth/mouth-upperlip-height-incr:.6"]),
    "lip_width": (["mouth/mouth-scale-horiz-decr"], ["mouth/mouth-scale-horiz-incr"]),
    "ear_size": (["ears/l-ear-scale-decr"], ["ears/l-ear-scale-incr"]),
    "forehead": (["forehead/forehead-scale-vert-decr", "forehead/forehead-trans-backward:.5"], ["forehead/forehead-scale-vert-incr", "forehead/forehead-trans-forward:.5"]),
    "shoulder_width": (["measure/measure-shoulder-dist-decr", "torso/torso-vshape-decr:.6"], ["measure/measure-shoulder-dist-incr", "torso/torso-vshape-incr:.6"]),
    "hip_width": (["hip/hip-scale-horiz-decr"], ["hip/hip-scale-horiz-incr"]),
    "leg_length": (["measure/measure-upperleg-height-decr", "measure/measure-lowerleg-height-decr"], ["measure/measure-upperleg-height-incr", "measure/measure-lowerleg-height-incr"]),
    "arm_length": (["measure/measure-upperarm-length-decr", "measure/measure-lowerarm-length-decr"], ["measure/measure-upperarm-length-incr", "measure/measure-lowerarm-length-incr"]),
    "neck_length": (["neck/neck-scale-vert-decr"], ["neck/neck-scale-vert-incr"]),
    "torso_length": (["measure/measure-napetowaist-dist-decr"], ["measure/measure-napetowaist-dist-incr"]),
    "chest": (["torso/torso-scale-depth-decr", "measure/measure-bust-circ-decr:.5"], ["torso/torso-scale-depth-incr", "measure/measure-bust-circ-incr:.5"]),
    # what only the seed sets: these make faces differ
    "x_head_round": (["head/head-rectangular"], ["head/head-round"]),
    "x_head_oval": (["head/head-square"], ["head/head-oval"]),
    "x_head_diamond": (["head/head-triangular"], ["head/head-diamond"]),
    "x_head_fat": (["head/head-fat-decr"], ["head/head-fat-incr"]),
    "x_head_age": (["head/head-age-decr"], ["head/head-age-incr"]),
    "x_head_depth": (["head/head-scale-depth-decr"], ["head/head-scale-depth-incr"]),
    "x_temple": (["forehead/forehead-temple-decr"], ["forehead/forehead-temple-incr"]),
    "x_nubian": (["forehead/forehead-nubian-decr"], ["forehead/forehead-nubian-incr"]),
    "x_brow_angle": (["eyebrows/eyebrows-angle-down"], ["eyebrows/eyebrows-angle-up"]),
    "x_eye_h1": (["eyes/l-eye-height1-decr"], ["eyes/l-eye-height1-incr"]),
    "x_eye_h3": (["eyes/l-eye-height3-decr"], ["eyes/l-eye-height3-incr"]),
    "x_eye_c2": (["eyes/l-eye-corner2-down"], ["eyes/l-eye-corner2-up"]),
    "x_eye_push": (["eyes/l-eye-push1-in"], ["eyes/l-eye-push1-out"]),
    "x_eye_fold": (["eyes/l-eye-eyefold-down"], ["eyes/l-eye-eyefold-up"]),
    "x_eye_bag": (["eyes/l-eye-bag-decr"], ["eyes/l-eye-bag-incr"]),
    "x_cheek_vol": (["cheek/l-cheek-volume-decr"], ["cheek/l-cheek-volume-incr"]),
    "x_cheek_in": (["cheek/l-cheek-inner-decr"], ["cheek/l-cheek-inner-incr"]),
    "x_nose_point": (["nose/nose-point-down"], ["nose/nose-point-up"]),
    "x_nose_pwidth": (["nose/nose-point-width-decr"], ["nose/nose-point-width-incr"]),
    "x_nose_w1": (["nose/nose-width1-decr"], ["nose/nose-width1-incr"]),
    "x_nose_w2": (["nose/nose-width2-decr"], ["nose/nose-width2-incr"]),
    "x_nose_flare": (["nose/nose-flaring-decr"], ["nose/nose-flaring-incr"]),
    "x_nose_base": (["nose/nose-base-down"], ["nose/nose-base-up"]),
    "x_nose_vol": (["nose/nose-volume-decr"], ["nose/nose-volume-incr"]),
    "x_mouth_y": (["mouth/mouth-trans-down"], ["mouth/mouth-trans-up"]),
    "x_mouth_ang": (["mouth/mouth-angles-down"], ["mouth/mouth-angles-up"]),
    "x_cupid": (["mouth/mouth-cupidsbow-decr"], ["mouth/mouth-cupidsbow-incr"]),
    "x_laugh": (["mouth/mouth-laugh-lines-out"], ["mouth/mouth-laugh-lines-in"]),
    "x_philtrum": (["mouth/mouth-philtrum-volume-decr"], ["mouth/mouth-philtrum-volume-incr"]),
    "x_chin_w": (["chin/chin-jaw-drop-decr"], ["chin/chin-jaw-drop-incr"]),
    "x_chin_cleft": (["chin/chin-cleft-decr"], ["chin/chin-cleft-incr"]),
    "x_progn": (["chin/chin-prognathism-decr"], ["chin/chin-prognathism-incr"]),
    "x_ear_wing": (["ears/l-ear-wing-decr"], ["ears/l-ear-wing-incr"]),
    "x_ear_lobe": (["ears/l-ear-lobe-decr"], ["ears/l-ear-lobe-incr"]),
    "x_neck_w": (["neck/neck-scale-horiz-decr"], ["neck/neck-scale-horiz-incr"]),
    "x_double_chin": (["neck/neck-double-decr"], ["neck/neck-double-incr"]),
    "x_belly": (["stomach/stomach-tone-incr"], ["stomach/stomach-tone-decr"]),
    "x_asym_nose": (["asym/asym-nose-1-l"], ["asym/asym-nose-1-r"]),
    "x_asym_mouth": (["asym/asym-mouth-1-l"], ["asym/asym-mouth-1-r"]),
    "x_asym_brow": (["asym/asym-brown-1-l"], ["asym/asym-brown-1-r"]),
    "x_asym_jaw": (["asym/asym-jaw-1-l"], ["asym/asym-jaw-1-r"]),
}
for n, (lo, hi) in AXES.items():
    for s, l in (("-", lo), ("+", hi)):
        d = np.zeros((NV, 3), np.float32)
        for t in l:
            p, _, w = t.partition(":")
            d += lr(p) * float(w or 1)
        add_target(f"a/{n}{s}", d)
H["axes"] = list(AXES)

# expressions: the blend shapes are mixes of these (human/face.rs)
E = D + "targets/expression/units/caucasian/"
for f in sorted(os.listdir(E)):
    if f.endswith(".target"):
        add_target("e/" + f[:-7], target(E + f, NV))

P.arr("base", np.round(base.v * 3000).astype(np.int16))
H["base_scale"] = 1 / 3000

# ---------------------------------------------------------------- rig
W = json.load(open(RIG + "weights.game_engine.json"))["weights"]
R = json.load(open(RIG + "rig.game_engine.json"))
R = R.get("bones", R)
names = list(W)
dense = np.zeros((NV, len(names)), np.float32)
for j, b in enumerate(names):
    for i, x in W[b]:
        dense[i, j] = x
o = np.argsort(-dense, 1)[:, :4]
ww = np.take_along_axis(dense, o, 1)
ww /= np.maximum(ww.sum(1, keepdims=True), 1e-9)
P.arr("rig/b", o.astype(np.uint8))
P.arr("rig/w", np.round(ww * 255).astype(np.uint8))
H["rig_names"] = names
cube = lambda n: [int(x) for x in np.unique(tri_corners(GF[n])[:, :, 0])]
H["joints"] = {b: cube(v["head"]["cube_name"]) for b, v in R.items()}
for n in ("joint-l-eye", "joint-r-eye", "joint-jaw", "joint-head-2", "joint-mouth", "joint-l-finger-3-4", "joint-r-finger-3-4"):
    H["joints"][n] = cube(n)
arm = dense[:, [i for i, n in enumerate(names) if "arm" in n or "hand" in n or n[:5] in ("thumb", "index", "middl", "ring_", "pinky")]].sum(1)


# ---------------------------------------------------------------- average people the garments are measured on
def ages(y):
    a = (y - 1) / 48 if y < 25 else 0.5 + (y - 25) / 130
    if a < 0.5:
        yo = max(0, (a - 0.1875) * 3.2)
        return dict(baby=max(0, 1 - 5.333 * a), child=max(0, min(1, 5.333 * a) - yo), young=yo)
    return dict(young=1 - max(0, 2 * a - 1), old=max(0, 2 * a - 1))


def person(g, age=28, race="caucasian", w="average"):
    v = base.v.copy()
    for a, k in ages(age).items():
        m = "average"
        v += k * (MACRO[f"{race}-{g}-{a}"] + MACRO[f"{g}-{a}-{m}-{w}"] + 0.5 * MACRO.get(f"ideal-{g}-{a}", 0))
    return v


BODY = {g: person(g) for g in ("male", "female")}


def normals(v, t):
    n = np.zeros_like(v)
    c = np.cross(v[t[:, 1]] - v[t[:, 0]], v[t[:, 2]] - v[t[:, 0]])
    for k in range(3):
        np.add.at(n, t[:, k], c)
    return n / (np.linalg.norm(n, axis=1, keepdims=True) + 1e-9)


BTI = BT[:, :, 0]
BVERT = np.unique(BTI)


def closest(p, v, tris, k=24):
    """The nearest triangle to each point: (triangle, barycentric, distance). Tries the k nearest centres."""
    A, B, C = v[tris[:, 0]], v[tris[:, 1]], v[tris[:, 2]]
    tree = cKDTree((A + B + C) / 3)
    _, cand = tree.query(p, k=min(k, len(tris)))
    best = np.full(len(p), 1e9)
    bi = np.zeros(len(p), int)
    bb = np.zeros((len(p), 3))
    for j in range(cand.shape[1]):
        c = cand[:, j]
        a, e0, e1 = A[c], B[c] - A[c], C[c] - A[c]
        d = p - a
        d00, d01, d11 = (e0 * e0).sum(1), (e0 * e1).sum(1), (e1 * e1).sum(1)
        d20, d21 = (d * e0).sum(1), (d * e1).sum(1)
        den = np.maximum(d00 * d11 - d01 * d01, 1e-12)
        y, z = (d11 * d20 - d01 * d21) / den, (d00 * d21 - d01 * d20) / den
        b = np.clip(np.stack([1 - y - z, y, z], 1), 0, None)
        b /= b.sum(1, keepdims=True)
        q = a * 0 + A[c] * b[:, :1] + B[c] * b[:, 1:2] + C[c] * b[:, 2:]
        dist = np.linalg.norm(q - p, axis=1)
        m = dist < best
        best[m], bi[m], bb[m] = dist[m], c[m], b[m]
    return bi, bb, best


def ray_hits(o, d, v, tris, far):
    """Whether each ray meets the mesh within `far` (a grid of triangle candidates by nearest centre)."""
    A, B, C = v[tris[:, 0]], v[tris[:, 1]], v[tris[:, 2]]
    cen = (A + B + C) / 3
    r = np.sqrt(max(((A - cen) ** 2).sum(1).max(), ((B - cen) ** 2).sum(1).max(), ((C - cen) ** 2).sum(1).max()))
    tree = cKDTree(cen)
    hit = np.zeros(len(o), bool)
    lists = tree.query_ball_point(o + d * far / 2, far / 2 + r)
    for i, l in enumerate(lists):
        if not l:
            continue
        a, e1, e2 = A[l], B[l] - A[l], C[l] - A[l]
        h = np.cross(d[i], e2)
        det = (e1 * h).sum(1)
        ok = np.abs(det) > 1e-9
        f = 1 / np.where(ok, det, 1)
        s = o[i] - a
        u = f * (s * h).sum(1)
        q = np.cross(s, e1)
        w = f * (d[i] * q).sum(1)
        t = f * (e2 * q).sum(1)
        hit[i] = (ok & (u >= -1e-3) & (w >= -1e-3) & (u + w <= 1.002) & (t > -0.05) & (t < far)).any()
    return hit


BE = np.unique(np.sort(np.concatenate([BTI[:, [0, 1]], BTI[:, [1, 2]], BTI[:, [2, 0]]]), 1), axis=0)


def erode(m, n=1):
    for _ in range(n):
        k = m.copy()
        bad = ~(m[BE[:, 0]] & m[BE[:, 1]])
        k[BE[bad].ravel()] = False
        m = k & m
    return m


# ---------------------------------------------------------------- textures
def lin(x):
    x = np.asarray(x, np.float32) / 255
    return np.where(x < 0.04045, x / 12.92, ((x + 0.055) / 1.055) ** 2.4)


def srgb(x):
    x = np.clip(x, 0, 1)
    return np.round(np.where(x < 0.0031308, x * 12.92, 1.055 * x ** (1 / 2.4) - 0.055) * 255).astype(np.uint8)


def uvmask(uv, tris, w, h, grow=0):
    im = Image.new("L", (w, h))
    d = ImageDraw.Draw(im)
    for t in uv[tris]:
        d.polygon([(x * w, (1 - y) * h) for x, y in t], fill=255)
    m = np.asarray(im) > 0
    return nd.binary_dilation(m, iterations=grow) if grow else m


def bleed(im, mask):
    """What lies outside the uv islands takes the nearest inside colour (no dark seams in the mip levels)."""
    if not mask.any() or mask.all():
        return im
    inner = nd.binary_erosion(mask, iterations=2)
    mask = inner if inner.any() else mask
    i = nd.distance_transform_edt(~mask, return_distances=False, return_indices=True)
    return im[i[0], i[1]]


def heal(im, mask, r=90):
    """Paint out a mark: smooth colour from around it, with the grain of the cloth beside it."""
    m = nd.binary_dilation(mask, iterations=5)
    w = nd.gaussian_filter((~m).astype(np.float32), r)[..., None]
    low = np.stack([nd.gaussian_filter(im[..., c] * ~m, r) for c in range(im.shape[2])], 2) / np.maximum(w, 1e-4)
    det = im - np.stack([nd.gaussian_filter(im[..., c], 6) for c in range(im.shape[2])], 2)
    ys, xs = np.nonzero(m)
    h = ys.max() - ys.min() + 8
    src = np.roll(det, h, 0)
    bad = np.roll(m, h, 0)
    src = np.where(bad[..., None], 0, src)
    a = nd.gaussian_filter(m.astype(np.float32), 2)[..., None]
    a = np.maximum(a, m[..., None])
    return im * (1 - a) + (low + src) * a


def load(p, size=2048, mode="RGB"):
    im = Image.open(p).convert(mode)
    return np.asarray(im.resize((size, size), Image.LANCZOS) if im.size != (size, size) else im)


def height_normal(h, k):
    gy, gx = np.gradient(h)
    n = np.stack([-gx * k, gy * k, np.ones_like(h)], 2)
    n /= np.linalg.norm(n, axis=2, keepdims=True)
    return np.round((n * 0.5 + 0.5) * 255).astype(np.uint8)


# ---------------------------------------------------------------- assets (garments, hair, face parts)
H["assets"] = {}


def components(n, faces):
    e = np.array([(f[i][0], f[(i + 1) % len(f)][0]) for f in faces for i in range(len(f))])
    return connected_components(coo_matrix((np.ones(len(e)), (e[:, 0], e[:, 1])), (n, n)), directed=False)[1]


class Mesh:
    """Vertices bound to the base mesh (three references, weights, an offset) and triangles with uvs."""

    def __init__(s, ref, w, off, tri, uvi, uv, scale):
        s.ref, s.w, s.off, s.tri, s.uvi, s.uv, s.scale = ref, w, off, tri, uvi, uv, scale

    def fit(s, b):
        k = np.ones(3)
        for a, (i, j, d) in s.scale.items():
            k[a] = abs(b[i, a] - b[j, a]) / d
        return (b[s.ref] * s.w[:, :, None]).sum(1) + s.off * k

    def compact(s):
        u, inv = np.unique(s.tri, return_inverse=True)
        s.ref, s.w, s.off, s.tri = s.ref[u], s.w[u], s.off[u], inv.reshape(-1, 3)
        u, inv = np.unique(s.uvi, return_inverse=True)
        s.uv, s.uvi = s.uv[u], inv.reshape(-1, 3)
        return s

    def keep(s, m):
        return Mesh(s.ref, s.w, s.off, s.tri[m], s.uvi[m], s.uv, s.scale).compact()


def mesh_of(clo):
    t = tri_corners(clo.obj.faces)
    return Mesh(clo.ref, clo.w, clo.off, t[:, :, 0], t[:, :, 1], clo.obj.vt.copy(), clo.scale)


def clo(kind, name):
    d = f"{I}{kind}/{name}/"
    c = Clo(d + [f for f in os.listdir(d) if f.endswith(".mhclo")][0])
    assert c.cc0, f"{name} is not marked CC0"
    c.dir = d
    return c


def part(c, pick):
    """The connected parts of a garment file whose (y0, y1, triangles, uv) pass `pick`."""
    m = mesh_of(c)
    lab = components(len(c.obj.v), c.obj.faces)[m.tri[:, 0]]
    p = c.fit(base.v)
    keep = np.zeros(len(m.tri), bool)
    for l in np.unique(lab):
        k = lab == l
        q = p[m.tri[k]].reshape(-1, 3)
        if pick(q[:, 1].min(), q[:, 1].max(), int(k.sum()), m.uv[m.uvi[k]].reshape(-1, 2)):
            keep |= k
    return m.keep(keep)


def fill_gaps(uv, tri):
    return uv


def dark_patches(l, level, area):
    """Large patches darker than `level` (openings painted black), not seams or buttons."""
    lab, n = nd.label(l < level)
    size = np.bincount(lab.ravel())
    size[0] = 0
    return nd.binary_dilation((size > area)[lab], iterations=5)


def atlas(m, src_dir, size, diffuse=None, target_mean=0.5, gray=False, heal_mask=None, keep_color=False, ao=0.7, fix=None, lining=False):
    """Cut the garment's part out of its suit's textures: (colour with its own tint divided out, normal map).
    The mesh's uvs move into the cut."""
    files = os.listdir(src_dir)
    find = lambda k: next((src_dir + f for f in files if k in f and f.endswith(".png")), None)
    dif = load(diffuse or find("diffuse"), 2048).astype(np.float32)
    if fix:
        dif = fix(dif)
    if heal_mask is not None:
        hm = heal_mask(dif)
        dif = heal(dif, hm)
    aom = find("_ao")
    nor = find("_normal")
    lo = m.uv[np.unique(m.uvi)].min(0) - 0.006
    hi = m.uv[np.unique(m.uvi)].max(0) + 0.006
    lo, hi = np.clip(lo, 0, 1), np.clip(hi, 0, 1)
    if (hi - lo).min() > 0.9:
        lo, hi = np.zeros(2), np.ones(2)
    box = [int(lo[0] * 2048), int((1 - hi[1]) * 2048), int(np.ceil(hi[0] * 2048)), int(np.ceil((1 - lo[1]) * 2048))]
    lo = np.array([box[0], 2048 - box[3]]) / 2048
    hi = np.array([box[2], 2048 - box[1]]) / 2048
    crop = lambda a: a[box[1]:box[3], box[0]:box[2]]
    c = lin(np.clip(crop(dif), 0, 255))
    m.uv = (m.uv - lo) / (hi - lo)
    # keep the cut's shape roughly (powers of two)
    asp = (box[2] - box[0]) / (box[3] - box[1])
    w, h = (size, size) if 0.7 < asp < 1.42 else ((size, size // 2) if asp > 1 else (size // 2, size))
    mk = uvmask(m.uv, m.uvi, c.shape[1], c.shape[0])
    if aom:
        a = crop(load(aom, 2048, "L")).astype(np.float32) / 255
        c *= (1 - ao + ao * a / np.percentile(a[mk], 80))[..., None]
    if not keep_color:
        if gray:
            c = np.repeat((c @ [0.2126, 0.7152, 0.0722])[..., None], 3, 2)
        c = c / np.maximum(c[mk].mean(0), 1e-4) * target_mean
    if lining:
        # the black inside of a collar goes: it takes the cloth's colour, a little deeper
        hole = dark_patches(c.mean(2), 0.16 * target_mean, 2500)
        c = np.where(hole[..., None], bleed(c, mk & ~nd.binary_dilation(hole, iterations=14)) * 0.85, c)
    c = bleed(c, mk)
    im = Image.fromarray(srgb(c)).resize((w, h), Image.LANCZOS)
    n = None
    if nor:
        s = Image.open(nor).convert("RGB")
        k = s.width / 2048
        s = s.crop([int(x * k) for x in box])
        a = np.asarray(s.resize((c.shape[1], c.shape[0]), Image.LANCZOS))
        n = Image.fromarray(bleed(a, mk)).resize((w, h), Image.LANCZOS)
    if n is None or np.asarray(n)[..., 0].std() < 3:
        # no relief of its own: soft folds from the shading, and a jersey grain
        g = np.asarray(im).astype(np.float32).mean(2)
        g = nd.gaussian_filter(g, 1.5) - nd.gaussian_filter(g, 30)
        yy, xx = np.mgrid[0:h, 0:w]
        f = nd.gaussian_filter(rng.standard_normal((h, w)), (34, 12)) * 50 + nd.gaussian_filter(rng.standard_normal((h, w)), (14, 26)) * 34
        n = Image.fromarray(height_normal(g * 0.10 + f * 1.5 + 0.22 * np.sin(xx * 2.1) * np.sin(yy * 1.05), 1.0))
    return im, n


def bind(p, b, group, scale=None):
    """Bind points to the nearest triangles of a base mesh group on the body `b`."""
    t = GT[group][:, :, 0]
    i, bary, _ = closest(p, b, t)
    ref = t[i]
    s = scale or TORSO
    k = np.ones(3)
    for a, (x, y, d) in s.items():
        k[a] = abs(b[x, a] - b[y, a]) / d
    return ref, bary.astype(np.float32), ((p - (b[ref] * bary[:, :, None]).sum(1)) / k).astype(np.float32)


TORSO = clo("clothes", "male_casualsuit04").scale


def settle(m, b):
    """Vertices bound far outside their triangle (a sliver of one) go to its nearest corner instead: they would fly off
    on other bodies, and do not fit the packed weights."""
    bad = np.abs(m.w).max(1) > 2.0
    if bad.any():
        p = m.fit(b)[bad]
        r = m.ref[bad]
        near = np.linalg.norm(b[r] - p[:, None], axis=2).argmin(1)
        r = r[np.arange(len(r)), near]
        k = np.ones(3)
        for a, (i, j, d) in m.scale.items():
            k[a] = abs(b[i, a] - b[j, a]) / d
        m.ref, m.w, m.off = m.ref.copy(), m.w.copy(), m.off.copy()
        m.ref[bad] = r[:, None]
        m.w[bad] = [1, 0, 0]
        m.off[bad] = (p - b[r]) / k
    return m


def emit(name, m, home, tex, **kw):
    """Write an asset. `home`: the body it was made for (coverage is measured on it)."""
    m = settle(m.compact(), BODY[home] if home else base.v)
    pair = np.stack([m.tri.ravel(), m.uvi.ravel()], 1)
    u, inv = np.unique(pair, axis=0, return_inverse=True)
    rec = dict(tex=tex, scale=[list(m.scale[a]) if a in m.scale else [0, 0, 0] for a in range(3)], **kw)
    q = f"g/{name}/"
    P.arr(q + "ref", m.ref.astype(np.uint16).T)
    P.arr(q + "w", np.round(m.w * 8192).astype(np.int16).T)
    s = max(float(np.abs(m.off).max()), 1e-6) / 32000
    rec["off"] = s
    P.arr(q + "off", np.round(m.off / s).astype(np.int16).T)
    P.arr(q + "v", u[:, 0].astype(np.uint16))
    uv = m.uv[u[:, 1]].copy()
    uv[:, 1] = 1 - uv[:, 1]
    ulo = np.floor(uv.min(0) * 4) / 4
    us = max(1.0, float((uv - ulo).max()))
    rec["uv"] = [float(ulo[0]), float(ulo[1]), us]
    P.arr(q + "uv", np.round((uv - ulo) / us * 65535).astype(np.uint16).T)
    P.arr(q + "tri", inv.reshape(-1, 3).astype(np.uint16).T)
    if home:
        b = BODY[home]
        p = m.fit(b)
        i, bary, _ = closest(p, b, BTI)
        P.arr(q + "near", BTI[i].astype(np.uint16).T)
        P.arr(q + "nb", np.round(bary * 255).astype(np.uint8).T)
        # skin with cloth over it, seen along the normal and leaning up, down and sideways
        n = normals(b, BTI)
        c = np.zeros(NV, bool)
        y0, y1 = p[:, 1].min() - 0.05, p[:, 1].max() + 0.05
        cand = BVERT[(b[BVERT, 1] > y0) & (b[BVERT, 1] < y1)]
        ok = np.ones(len(cand), bool)
        for tilt in ((0, 0, 0), (0, 0.35, 0), (0, -0.35, 0)):
            d = n[cand] + np.array(tilt)
            d /= np.linalg.norm(d, axis=1, keepdims=True)
            ok &= ray_hits(b[cand], d, p, m.tri, kw.get("reach", 0.9))
        c[cand[ok]] = True
        P.arr(q + "cover", np.packbits(c, bitorder="little"))
        rec["covered"] = int(c.sum())
    H["assets"][name] = rec
    print(f"{name:16} v {len(u):5} t {len(m.tri):5}", rec.get("covered", ""), tex)
    return m


def put(name, imn, q=86):
    im, n = imn
    P.img(name, im, q)
    if n is not None:
        P.img(name + "_n", n, q)


def blue_mark(x0, y0, x1, y1):
    """A box (0..1, from the top left) that holds a logo."""
    def f(d):
        m = np.zeros(d.shape[:2], bool)
        m[int(y0 * 2048):int(y1 * 2048), int(x0 * 2048):int(x1 * 2048)] = True
        low = np.stack([nd.median_filter(d[::8, ::8, c], 41) for c in range(3)], 2).repeat(8, 0).repeat(8, 1)
        hit = nd.binary_dilation(m & (np.abs(d - low).sum(2) > 30), iterations=3)[::8, ::8]
        # (the whole print, not its strokes: what is left of them would be pressed into the cloth's relief)
        return nd.binary_dilation(nd.binary_closing(hit, iterations=8), iterations=2).repeat(8, 0).repeat(8, 1)
    return f


def trim_gray(d):
    """The orange piping of the MakeHuman shirts becomes a darker line of the shirt's own colour."""
    m = (d[..., 0] > d[..., 2] + 25)
    ref = np.median(d[~m & (d[..., 2] > d[..., 0] + 40)], 0) if (~m).any() else np.zeros(3)
    l = d.mean(2, keepdims=True) / max(d[m].mean(), 1) if m.any() else 1
    return np.where(nd.binary_dilation(m, iterations=2)[..., None], ref * 0.72 * l, d)


def plain_tee(d):
    """A t-shirt without its print and its coloured panels: one cloth, and the piping's lines as its seams."""
    m = (d[..., 0] > d[..., 2] + 25)
    # (prints have piping's colour too: they are short, seams are long)
    lab, n = nd.label(nd.binary_dilation(m, iterations=3))
    ext = np.array([0] + [max(s.stop - s.start for s in o) for o in nd.find_objects(lab)])
    m &= (ext > 330)[lab]
    g = m
    low = 150.0
    seam = nd.gaussian_filter(nd.binary_dilation(m, iterations=2).astype(np.float32), 1)
    wear = nd.gaussian_filter(rng.standard_normal(g.shape), 1.2) * 0.05 + nd.gaussian_filter(rng.standard_normal(g.shape), 25) * 0.8
    return np.repeat((low * (1 - 0.26 * seam) * (1 + wear))[..., None], 3, 2).astype(np.float32)


# --- tops
c = clo("clothes", "male_casualsuit04")
top = lambda y0, y1, n, uv: y1 > 3 and n > 400
low = lambda y0, y1, n, uv: y0 < -2 and n > 400
m = part(c, top)
put("tee_m", atlas(m, c.dir, 1024, target_mean=0.72, gray=True, fix=plain_tee))
emit("tee_m", m, "male", "tee_m")
m = part(c, low)
put("jeans_m", atlas(m, c.dir, 1024, target_mean=0.36))
emit("jeans_m", m, "male", "jeans_m")
c = clo("clothes", "female_casualsuit01")
m = part(c, top)
put("tee_f", atlas(m, c.dir, 1024, target_mean=0.72, gray=True, fix=plain_tee))
emit("tee_f", m, "female", "tee_f")
m = part(c, low)
put("jeans_f", atlas(m, c.dir, 1024, target_mean=0.36))
emit("jeans_f", m, "female", "jeans_f")


def shirt(c, m, name, home):
    """The striped shirts: the stripes come off into a mask of their own, the cloth keeps folds and buttons."""
    keep = m.uv.copy()
    im, n = atlas(m, c.dir, 1024, target_mean=0.5, keep_color=True, ao=0.0)
    mk = uvmask(m.uv, m.uvi, im.width, im.height)
    a = lin(np.asarray(im))
    l = a.mean(2)
    # light stripes are pale (all channels), the cloth between is dark red
    s = nd.gaussian_filter(np.clip((l - 0.02) / 0.12, 0, 1), 0.6)
    files = os.listdir(c.dir)
    ao = next(c.dir + f for f in files if f.endswith("_ao.png"))
    m.uv = keep.copy()
    lo, hi = np.clip(m.uv[np.unique(m.uvi)].min(0) - 0.006, 0, 1), np.clip(m.uv[np.unique(m.uvi)].max(0) + 0.006, 0, 1)
    box = [int(lo[0] * 2048), int((1 - hi[1]) * 2048), int(np.ceil(hi[0] * 2048)), int(np.ceil((1 - lo[1]) * 2048))]
    if (hi - lo).min() > 0.9:
        box = [0, 0, 2048, 2048]
    g = Image.fromarray(load(ao, 2048, "L")).crop(box).resize(im.size, Image.LANCZOS)
    g = np.asarray(g).astype(np.float32) / 255
    g = g / np.percentile(g[mk], 85)
    nz = np.asarray(n).astype(np.float32)
    # seams and folds of the normal map darken a little (they hold their own shadow)
    edge = np.hypot(nz[..., 0] - 128, nz[..., 1] - 128) / 128
    sh = 0.74 * np.clip(g, 0, 1.2) ** 0.9 * (1 - 0.35 * np.clip(edge - 0.05, 0, 1))
    # (the openings are painted black: inside a collar or cuff there is shaded cloth)
    hole = dark_patches(sh, 0.2, 900)
    fill = bleed(sh[..., None], mk & ~nd.binary_dilation(hole, iterations=8))[..., 0] * 0.88
    sh = np.where(hole, fill, sh)
    P.img(name, srgb(bleed(sh[..., None].repeat(3, 2), mk)))
    P.img(name + "_n", n)
    P.img(name + "_stripe", np.round(bleed(s[..., None], mk)[..., 0] * 255).astype(np.uint8), 80)
    lo = np.array([box[0], 2048 - box[3]]) / 2048
    hi = np.array([box[2], 2048 - box[1]]) / 2048
    m.uv = (keep - lo) / (hi - lo)
    emit(name, m, home, name)


c = clo("clothes", "male_casualsuit03")
shirt(c, part(c, top), "shirt_m", "male")
c = clo("clothes", "female_elegantsuit01")
shirt(c, part(c, lambda y0, y1, n, uv: n > 1000 and y1 > 3), "shirt_f", "female")
m = part(c, lambda y0, y1, n, uv: y1 < 3)
put("skirt", atlas(m, c.dir, 512, target_mean=0.6, gray=True))
emit("skirt", m, "female", "skirt", sim="skirt", reach=2.5)
c = clo("clothes", "female_casualsuit02")
m = part(c, lambda y0, y1, n, uv: y1 < 3)
put("shorts_f", atlas(m, c.dir, 1024, target_mean=0.36))
emit("shorts_f", m, "female", "shorts_f")
c = clo("clothes", "female_sportsuit01")
m = part(c, low)
nostripe = lambda d: np.where((d.min(2) > 90)[..., None], 46, d).astype(np.float32)
put("leggings", atlas(m, c.dir, 512, target_mean=0.6, gray=True, fix=nostripe))
emit("leggings", m, "female", "leggings")

# --- suit: trousers, the jacket, and the shirt and tie that show in it
c = clo("clothes", "male_elegantsuit01")
flat = lambda d: np.where((d.mean(2) < 60)[..., None], 34 + (d - nd.gaussian_filter(d, (12, 12, 0))) * 1.0, d)
SUIT_N = None


def trousers_tex(m, name, size):
    im, _ = atlas(m, c.dir, size, target_mean=0.6, gray=True, fix=lambda d: 40 + 0.9 * (d - nd.gaussian_filter(d, (20, 20, 0))))
    mk = uvmask(m.uv, m.uvi, im.width, im.height)
    yy, xx = np.mgrid[0:im.height, 0:im.width].astype(np.float32)
    # wool: a fine twill, and a pressed crease falls out of the folds below
    tw = 0.5 + 0.5 * np.sin((xx + yy) * 1.9)
    fold = nd.gaussian_filter(rng.standard_normal(mk.shape), (60, 9)) * 60
    fold += nd.gaussian_filter(rng.standard_normal(mk.shape), (18, 40)) * 40
    P.img(name, im)
    P.img(name + "_n", height_normal(tw * 0.25 + fold * 2.2, 1.0))


m = part(c, low)
trousers_tex(m, "trousers", 1024)
emit("trousers", m, "male", "trousers")
TROUSERS = m
m = part(c, top)
src = load(c.dir + "male_elegantsuit01_diffuse.png", 2048).astype(np.float32)
uvc = m.uv[m.uvi].mean(1)
px = src[np.clip(((1 - uvc[:, 1]) * 2048).astype(int), 0, 2047), np.clip((uvc[:, 0] * 2048).astype(int), 0, 2047)]
# whole uv islands: the pale ones are shirt and cuffs, the striped one the tie
isl = connected_components(coo_matrix((np.ones(len(m.uvi) * 3), (m.uvi.ravel(), np.roll(m.uvi, 1, 1).ravel())), (len(m.uv),) * 2), directed=False)[1][m.uvi[:, 0]]
pale = np.zeros(len(m.tri), bool)
for l in np.unique(isl):
    k = isl == l
    if np.median(px[k].mean(1)) > 75:
        pale |= k
jacket = m.keep(~pale)
im, _ = atlas(jacket, c.dir, 1024, target_mean=0.6, gray=True)
P.img("suit", im)
g = nd.gaussian_filter(np.asarray(im).astype(np.float32).mean(2), 1.2)
P.img("suit_n", height_normal((g - nd.gaussian_filter(g, 14)) * 0.12, 1.0))
emit("suit", jacket, "male", "suit")
inner = m.keep(pale)
im, _ = atlas(inner, c.dir, 512, keep_color=True)
P.img("suit_shirt", im, 90)
emit("suit_shirt", inner, "male", "suit_shirt")
# --- the field jacket and what shows of the shirt inside it
c = clo("clothes", "male_casualsuit05")
m = part(c, lambda y0, y1, n, uv: n > 3000)
put("jacket", atlas(m, c.dir, 1024, target_mean=0.55, gray=True, lining=True))
emit("jacket", m, "male", "jacket")
m = part(c, lambda y0, y1, n, uv: y1 > 3 and n < 1000)
shirt(c, m, "jacket_shirt", "male")
# --- dungarees
c = clo("clothes", "male_worksuit01")
m = part(c, lambda y0, y1, n, uv: not (y0 > 1.95 and n > 1000))
put("overalls", atlas(m, c.dir, 1024, target_mean=0.42))
emit("overalls", m, "male", "overalls")


# --- cut and shaped garments
def clip(m, f):
    """Keep where f >= 0 (a value per vertex), cutting triangles along f = 0."""
    ref, w, off, uv = list(m.ref), list(m.w), list(m.off), list(m.uv)
    tri, uvi, cut = [], [], {}
    b = BODY["male"]
    pos = m.fit(b)
    new = []

    def mid(a, bb, ua, ub):
        k = (min(a, bb), max(a, bb))
        if k not in cut:
            cut[k] = len(pos) + len(new)
            t = f[a] / (f[a] - f[bb])
            new.append(pos[a] * (1 - t) + pos[bb] * t)
        t = f[a] / (f[a] - f[bb])
        uv.append(m.uv[ua] * (1 - t) + m.uv[ub] * t)
        return cut[k], len(uv) - 1
    for t, u in zip(m.tri, m.uvi):
        s = [f[x] >= 0 for x in t]
        if all(s):
            tri.append(t), uvi.append(u)
            continue
        if not any(s):
            continue
        poly = []
        for k in range(3):
            a, bb, ua, ub = t[k], t[(k + 1) % 3], u[k], u[(k + 1) % 3]
            if s[k]:
                poly.append((a, ua))
            if s[k] != s[(k + 1) % 3]:
                poly.append(mid(a, bb, ua, ub))
        for k in range(1, len(poly) - 1):
            tri.append([poly[0][0], poly[k][0], poly[k + 1][0]])
            uvi.append([poly[0][1], poly[k][1], poly[k + 1][1]])
    if new:
        r, ww, o = bind(np.array(new, np.float32), b, "helper-tights", m.scale)
        ref, w, off = list(ref) + list(r), list(w) + list(ww), list(off) + list(o)
    return Mesh(np.array(ref), np.array(w), np.array(off), np.array(tri), np.array(uvi), np.array(uv), m.scale).compact()


bm = BODY["male"]
knee = bm[H["joints"]["calf_l"]].mean(0)
tr = Mesh(TROUSERS.ref, TROUSERS.w, TROUSERS.off, TROUSERS.tri, TROUSERS.uvi, TROUSERS.uv, TROUSERS.scale)
p = tr.fit(bm)
m = clip(tr, p[:, 1] - (knee[1] + 0.12))
# shorts hang wider than trousers do
p = m.fit(bm)
n = normals(p, m.tri)
drop = np.clip((1.0 - p[:, 1]) / 3.5, 0, 1)[:, None]
m.off = m.off + n * drop * 0.16 * [1, 0.2, 1]
emit("shorts_m", m, "male", "trousers")


def grid_uv(p, n, tri, tile):
    """Cloth laid on from the front, back and sides (tile: decimetres per repeat); sleeves along the arm."""
    fn = np.cross(p[tri[:, 1]] - p[tri[:, 0]], p[tri[:, 2]] - p[tri[:, 0]])
    side = np.abs(fn[:, 0]) > 1.3 * np.abs(fn[:, 2])
    uv, uvi, key = [], np.zeros_like(tri), {}
    for i, t in enumerate(tri):
        for k in range(3):
            q = (t[k], bool(side[i]))
            if q not in key:
                key[q] = len(uv)
                v = p[t[k]]
                uv.append([(v[2] if side[i] else v[0]) / tile, v[1] / tile])
            uvi[i, k] = key[q]
    return np.array(uv, np.float32), uvi


def drape(v, tri, floor_v, floor_n, rounds, lift, pin=None):
    """Smooth a shell like cloth under tension, never closer to the body than `lift`."""
    e = np.unique(np.sort(np.concatenate([tri[:, [0, 1]], tri[:, [1, 2]], tri[:, [2, 0]]]), 1), axis=0)
    cnt = np.bincount(e.ravel(), minlength=len(v))
    ec = {}
    for t in np.concatenate([tri[:, [0, 1]], tri[:, [1, 2]], tri[:, [2, 0]]]):
        k = tuple(sorted(t))
        ec[k] = ec.get(k, 0) + 1
    rim = np.zeros(len(v), bool)
    rim[[x for k, n in ec.items() if n == 1 for x in k]] = True
    for _ in range(rounds):
        s = np.zeros_like(v)
        np.add.at(s, e[:, 0], v[e[:, 1]])
        np.add.at(s, e[:, 1], v[e[:, 0]])
        a = s / np.maximum(cnt, 1)[:, None]
        v = np.where(rim[:, None], v, v * 0.4 + a * 0.6)
        d = ((v - floor_v) * floor_n).sum(1)
        v = v + floor_n * np.maximum(lift - d, 0)[:, None]
    return v


def shell(group, home, keep, lift, rounds=6, tile=1.0, shape=None):
    """A garment from a helper group: vertices with keep(p) >= 0, lifted and draped."""
    b = BODY[home]
    t = GT[group][:, :, 0]
    nn = normals(b, t)
    m0 = Mesh(np.arange(NV)[:, None].repeat(3, 1), np.tile([1.0, 0, 0], (NV, 1)), np.zeros((NV, 3)), t, t, np.zeros((NV, 2)), TORSO)
    f = keep(b)
    m1 = clip_base(m0, f, b)
    u = m1.ref
    fl = (b[u] * m1.w[:, :, None]).sum(1)
    fn = (nn[u] * m1.w[:, :, None]).sum(1)
    fn /= np.linalg.norm(fn, axis=1, keepdims=True) + 1e-9
    l = lift(fl) if callable(lift) else np.full(len(fl), lift)
    v = drape(fl + fn * l[:, None], m1.tri, fl, fn, rounds, l)
    if shape:
        v = shape(v)
    k = np.ones(3)
    for a, (x, y, d) in TORSO.items():
        k[a] = abs(b[x, a] - b[y, a]) / d
    m1.off = ((v - fl) / k).astype(np.float32)
    m1.uv, m1.uvi = grid_uv(v, fn, m1.tri, tile)
    return m1


def clip_base(m, f, b):
    """clip() for a mesh made of base vertices: cuts lie on edges, so they bind exactly."""
    ref, w = list(m.ref), list(m.w)
    tri, cut = [], {}

    def mid(a, c):
        k = (min(a, c), max(a, c))
        if k not in cut:
            t = f[k[0]] / (f[k[0]] - f[k[1]])
            cut[k] = len(ref)
            ref.append([k[0], k[1], k[1]])
            w.append([1 - t, t, 0])
        return cut[k]
    for t in m.tri:
        s = [f[x] >= 0 for x in t]
        if all(s):
            tri.append(list(t))
        elif any(s):
            poly = []
            for k in range(3):
                a, c = t[k], t[(k + 1) % 3]
                if s[k]:
                    poly.append(a)
                if s[k] != s[(k + 1) % 3]:
                    poly.append(mid(a, c))
            for k in range(1, len(poly) - 1):
                tri.append([poly[0], poly[k], poly[k + 1]])
    tri = np.array(tri)
    x = Mesh(np.array(ref), np.array(w, np.float32), np.zeros((len(ref), 3)), tri, tri.copy(), np.zeros((len(ref), 2)), m.scale)
    return x.compact()


bf = BODY["female"]
J = lambda b, n: b[H["joints"][n]].mean(0)


def sleeve(b, frac):
    """>0 on the body and the arm down to `frac` of the upper arm (1 = elbow)."""
    def f(p):
        out = np.full(len(p), 9.0)
        for s in "lr":
            a, e = J(b, f"upperarm_{s}"), J(b, f"lowerarm_{s}")
            d = e - a
            t = ((p - a) @ d) / (d @ d)
            on = (arm > 0.35) & (np.sign(p[:, 0]) == np.sign(a[0]))
            out = np.where(on, np.minimum(out, (frac - t) * np.linalg.norm(d)), out)
        return out
    return f


def neckline(b, depth, half, back=0.35):
    """>0 outside a scooped neck: `depth` below the neck joint in front, `half` as wide."""
    n = J(b, "neck_01")
    def f(p):
        q = p - n
        front = p[:, 2] > n[2] + 0.1
        y = q[:, 1] + 0.0
        scoop = np.where(front, -depth, -back)
        r = np.sqrt((q[:, 0] / half) ** 2 + (np.minimum(y - 0.4, 0) / (np.abs(scoop) + 0.4)) ** 2)
        return np.where(y > 0.4, np.abs(q[:, 0]) - half, (r - 1) * half)
    return f


waist = J(bf, "spine_01")[1] + 0.55
m = shell("helper-tights", "female", lambda p: np.minimum.reduce([p[:, 1] - (waist - 0.35), sleeve(bf, 0.42)(p), neckline(bf, 0.62, 1.0)(p)]), 0.07, 14)
top_m = m
kn = J(bf, "calf_l")[1]


def flare(v):
    t = np.clip((waist - v[:, 1]) / (waist - kn), 0, 1)
    c = np.array([0, 0, v[:, 2].mean()])
    a = np.arctan2(v[:, 0], v[:, 2] - c[2])
    # soft folds that deepen towards the hem
    f = 1 + t ** 1.2 * (0.20 + 0.05 * np.sin(a * 9 + 0.7) + 0.03 * np.sin(a * 5 + 2))
    return np.stack([v[:, 0] * f, v[:, 1], c[2] + (v[:, 2] - c[2]) * f], 1)


def subdiv_faces(group):
    return GT[group]


m = shell("helper-skirt", "female", lambda p: np.minimum(p[:, 1] - (kn + 0.15), waist + 0.02 - p[:, 1]), lambda p: 0.13 + 0.05 * np.clip(waist - p[:, 1], 0, 1), 4, shape=flare)


def join(a, b):
    n, u = len(a.ref), len(a.uv)
    return Mesh(np.concatenate([a.ref, b.ref]), np.concatenate([a.w, b.w]), np.concatenate([a.off, b.off]), np.concatenate([a.tri, b.tri + n]),
                np.concatenate([a.uvi, b.uvi + u]), np.concatenate([a.uv, b.uv]), a.scale)


emit("dress", join(top_m, m), "female", "fabric", sim="dress", reach=3.0, tile=1)
# a coat's skirt: from inside the jacket's hem to the knee, open in front
hip = J(bm, "pelvis")[1]
knm = J(bm, "calf_l")[1]


def coat_front(p):
    return np.minimum.reduce([p[:, 1] - (knm + 0.1), hip + 0.75 - p[:, 1], np.where(p[:, 2] > 0.3, np.abs(p[:, 0]) - 0.1, 9)])


def coat_flare(v):
    t = np.clip((hip - v[:, 1]) / (hip - knm), 0, 1)
    f = 1 + 0.10 * t
    return v * [1, 1, 1] * np.stack([f, np.ones_like(f), f], 1)


m = shell("helper-skirt", "male", coat_front, 0.3, 4, shape=coat_flare)
emit("coat_skirt", m, "male", "fabric", sim="coat", reach=2.5)

# a work vest
n_m = J(bm, "neck_01")
armhole = lambda p: np.where(arm > 0.02, -1, 1) * np.minimum(np.abs(1.72 - np.abs(p[:, 0])), 9) if False else 1.62 - np.abs(p[:, 0])


def vest_keep(p):
    q = p - n_m
    v = np.abs(q[:, 0]) - 0.72 * np.clip((q[:, 1] + 2.1) / 2.1, 0, 1) - 0.05
    front = p[:, 2] > n_m[2] + 0.05
    nk = np.where(front, v, np.where(q[:, 1] > -0.3, np.abs(q[:, 0]) - 0.75, 9))
    hole = np.where(p[:, 1] > n_m[1] - 2.3, 1.7 - np.abs(p[:, 0]), 9)
    return np.minimum.reduce([p[:, 1] - (hip - 0.35), nk, hole, np.where(arm > 0.6, -1.0, 9)])


m = shell("helper-tights", "male", vest_keep, 0.2, 14)
p = m.fit(bm)
fn = normals(p, m.tri)
back = fn[m.tri].mean(1)[:, 2] < 0
uv, uvi, key = [], np.zeros_like(m.tri), {}
y0, y1 = p[:, 1].min(), p[:, 1].max()
for i, t in enumerate(m.tri):
    for k in range(3):
        q = (t[k], bool(back[i]))
        if q not in key:
            key[q] = len(uv)
            v = p[t[k]]
            uv.append([0.25 + np.clip(v[0] / 8.2, -.24, .24) + 0.5 * back[i], (v[1] - y0) / (y1 - y0)])
        uvi[i, k] = key[q]
m.uv, m.uvi = np.array(uv, np.float32), uvi
emit("vest", m, "male", "hivis")
im = np.full((512, 1024, 3), 235, np.float32)
yy, xx = np.mgrid[0:512, 0:1024]
im += (rng.standard_normal((512, 1024, 1)) * 9) + ((xx + yy) % 4 < 2)[..., None] * 8
silver = np.zeros((512, 1024), bool)
for v in (0.30, 0.52):
    silver |= np.abs((1 - yy / 512) - v) < 0.045
for cx in (0.25, 0.75):
    for sx in (-1, 1):
        silver |= (np.abs(xx / 1024 - cx - sx * 0.115) < 0.021) & (yy / 512 < 0.5)
im = np.where(silver[..., None], 150 + 25 * ((xx // 3 + yy // 3) % 2)[..., None], im)
P.img("hivis", np.clip(im, 0, 255).astype(np.uint8))
P.img("hivis_mask", (silver * 255).astype(np.uint8))

# --- shoes: leather lace-ups, trainers, walking boots; the socks they carry become socks and boot shafts
SOCK = lambda y0, y1, n, uv: n == 252
SHOE = lambda y0, y1, n, uv: n > 300 or n == 80
for name, src_name, size, mean, gray in (("shoes_leather", "shoes01", 1024, 0.45, False), ("shoes_trainer", "shoes05", 1024, 0.5, True), ("shoes_runner", "shoes06", 1024, 0.45, True), ("shoes_boot", "shoes02", 1024, 0.4, True), ("shoes_formal", "shoes04", 1024, 0.4, True)):
    c = clo("clothes", src_name)
    m = part(c, SHOE)
    hm = None
    if src_name == "shoes06":
        hm = lambda d: np.pad(np.ones((90, 130), bool), ((1580, 2048 - 1670), (900, 2048 - 1030)))
    put(name, atlas(m, c.dir, size, target_mean=mean, gray=gray, heal_mask=hm))
    if name != "shoes_formal":
        emit(name, m, "male", name, reach=0.5)
c = clo("clothes", "shoes01")
m = part(c, SOCK)
sock = m
p = m.fit(bm)
m.uv, m.uvi = grid_uv(p, None, m.tri, 1.0)
emit("socks", m, "male", "fabric", reach=0.4)
m = Mesh(m.ref, m.w, m.off.copy(), m.tri, m.uvi, m.uv, m.scale)
p = m.fit(bm)
n = normals(p, m.tri)
m.off += n * 0.09
emit("boot_shaft", m, "male", "leather", reach=0.6)

# --- hats
c = clo("clothes", "fedora01")
m = mesh_of(c)
put("fedora", atlas(m, c.dir, 1024, target_mean=0.5, gray=True))
emit("fedora", m, "male", "fedora", reach=1.4)
# a cap's dome from the scalp, and its peak
hd = J(bm, "head")
crown = bm[BVERT, 1].max()
eye = bm[H["joints"]["joint-l-eye"]].mean(0)
brow_y = eye[1] + 0.42


def dome(lift, front_y, back_y, rounds=30):
    b = bm
    t = BTI
    zf, zb = eye[2] + 0.2, hd[2] - 1.0
    line = lambda p: back_y + (front_y - back_y) * np.clip((p[:, 2] - zb) / (zf - zb), 0, 1)
    f = np.full(NV, -1.0)
    f[BVERT] = (p_ := b[BVERT])[:, 1] - line(p_)
    m0 = Mesh(np.arange(NV)[:, None].repeat(3, 1), np.tile([1.0, 0, 0], (NV, 1)), np.zeros((NV, 3)), t, t, np.zeros((NV, 2)), {})
    m1 = clip_base(m0, f, b)
    nn = normals(b, t)
    fl = (b[m1.ref] * m1.w[:, :, None]).sum(1)
    fn = (nn[m1.ref] * m1.w[:, :, None]).sum(1)
    fn /= np.linalg.norm(fn, axis=1, keepdims=True)
    # an even dome, not every bump of the skull: directions from the middle of the head
    mid = np.array([0, fl[:, 1].min() + 0.1, fl[:, 2].mean()])
    v = drape(fl + fn * lift, m1.tri, fl, fn, rounds, lift)
    return m1, v, fl, mid


def finish_hat(m1, v, extra=None, tile=1.0):
    b = bm
    fl = (b[m1.ref] * m1.w[:, :, None]).sum(1)
    k = np.ones(3)
    s = clo("clothes", "fedora01").scale
    for a, (x, y, d) in s.items():
        k[a] = abs(b[x, a] - b[y, a]) / d
    m1.scale = s
    m1.off = (v - fl) / k
    m1.uv, m1.uvi = grid_uv(v, None, m1.tri, tile)
    return m1


def hat_grid(rows, closed=False, b=None):
    """A strip mesh from rows of points, bound to the head."""
    b = bm if b is None else b
    n, k = rows.shape[:2]
    v = rows.reshape(-1, 3)
    tri = []
    for i in range(n - 1):
        for j in range(k if closed else k - 1):
            a, b_, c_, d_ = i * k + j, i * k + (j + 1) % k, (i + 1) * k + j, (i + 1) * k + (j + 1) % k
            tri += [[a, b_, c_], [b_, d_, c_]]
    tri = np.array(tri)
    head = np.nonzero(b[BTI[:, 0], 1] > J(b, "joint-l-eye")[1] + 0.3)[0]
    i, bary, _ = closest(v, b, BTI[head])
    return Mesh(BTI[head][i], bary.astype(np.float32), np.zeros((len(v), 3)), tri, tri.copy(), np.zeros((len(v), 2)), {}), v


def peak(length, drop, width, y, zf, th=0.05):
    """The peak of a cap: an arc in front of the forehead, with a thickness."""
    k = 17
    a = np.linspace(-1, 1, k)
    rows = []
    for t in (0, 0.35, 0.7, 1.0, 1.0, 0.5, 0.0):
        lo = len(rows) > 3
        x = width * np.sin(a * 1.25) / np.sin(1.25)
        z = zf - (1 - np.cos(a * 1.25)) * width * 0.95 + t * length * np.sqrt(np.maximum(1 - (a * 0.98) ** 2, 0)) ** 0.8
        yy = y - drop * t ** 1.3 * np.sqrt(np.maximum(1 - (a * 0.98) ** 2, 0)) ** 0.8 - 0.10 * np.abs(a) ** 2 * (0.4 + t) - (th if lo else 0)
        rows.append(np.stack([x, yy, z], 1))
    return hat_grid(np.array(rows))


def merge(parts):
    out = None
    for m, v in parts:
        x = finish_hat(m, v)
        out = x if out is None else join(out, x)
    return out


m1, v, fl, mid = dome(0.16, brow_y + 0.28, hd[1] + 0.55)
zf = v[np.abs(v[:, 0]) < 0.2][:, 2].max()
yf = v[v[:, 2] > zf - 0.15][:, 1].min()
emit("cap", merge([(m1, v), peak(0.85, 0.22, 0.72, yf + 0.06, zf - 0.05)]), "male", "fabric", reach=0.8)
# a hard hat: a higher shell, a rim all round
m1, v, fl, mid = dome(0.34, brow_y + 0.34, hd[1] + 0.75, 60)
ring = lambda dy, k: np.stack([mid[0] + np.sin(np.linspace(0, 2 * np.pi, 33)[:-1]) * (np.abs(v[:, 0]).max() + k), np.full(32, v[:, 1].min() + dy),
                              mid[2] + np.cos(np.linspace(0, 2 * np.pi, 33)[:-1]) * ((np.ptp(v[:, 2])) / 2 + k * np.where(np.cos(np.linspace(0, 2 * np.pi, 33)[:-1]) > 0.2, 1.9, 1))], 1)
rows = np.stack([ring(0.55, -0.35), ring(0.36, 0.0), ring(0.2, 0.05), ring(0.12, 0.3), ring(0.08, 0.3), ring(0.12, 0.0)])
emit("hardhat", merge([(m1, v), hat_grid(rows, True)]), "male", "plain", reach=1.0)
# a peaked cap: band, a wide flat crown, a glossy peak (a part of its own)
m1, v, fl, mid = dome(0.15, brow_y + 0.2, hd[1] + 0.75)
rx, rz, y0 = np.abs(v[:, 0]).max() + 0.03, np.ptp(v[:, 2]) / 2 + 0.03, v[:, 1].min()
a = np.linspace(0, 2 * np.pi, 41)[:-1]
mz = (v[:, 2].max() + v[:, 2].min()) / 2
tilt = lambda y, z: y + 0.28 * (z - mz) / rz
prof = [(0.0, 1.0), (0.42, 1.0), (0.5, 1.05), (0.86, 1.27), (0.95, 1.27), (1.02, 1.16), (1.07, 0.7), (1.08, 0.01)]
rows = np.array([np.stack([np.sin(a) * rx * k, tilt(y0 + h + 0.16, mz + np.cos(a) * rz * k), mz + np.cos(a) * rz * k], 1) for h, k in prof])[::-1]
emit("police_cap", merge([hat_grid(rows, True)]), "male", "fabric", reach=1.2)
zf = mz + rz
yf = tilt(y0 + 0.16, zf)
emit("police_peak", merge([peak(0.62, 0.42, 0.85, yf + 0.08, zf - 0.02)]), None, "plain")

def part_fringe(m):
    """The bob's fringe hangs over one eye: below the brow it is combed round to the side of the face."""
    p = m.fit(bf)
    e = J(bf, "joint-l-eye")
    zc = J(bf, "head")[2] + 0.1
    a = np.arctan2(p[:, 0], p[:, 2] - zc)
    r = np.hypot(p[:, 0], p[:, 2] - zc)
    t = beard.st(e[1] + 0.62, e[1] + 0.05, p[:, 1])
    least = np.radians(58) * t
    side = np.where(a > np.radians(32), 1, -1)
    turn = np.where(side < 0, np.radians(32) - a, a - np.radians(32)) / np.where(side < 0, np.pi + np.radians(32), np.pi - np.radians(32))
    lo = np.where(side < 0, -np.radians(32) * (1 - t) + least, np.radians(32) * (1 - t) + least)
    b = side * (lo + np.clip(turn, 0, 1) * (np.pi - lo))
    front = beard.st(-0.3, 0.3, p[:, 2] - zc)
    b = a + (b - a) * t * front
    q = np.stack([np.sin(b) * r, p[:, 1], zc + np.cos(b) * r], 1)
    k = np.ones(3)
    for ax, (i, j, d) in m.scale.items():
        k[ax] = abs(bf[i, ax] - bf[j, ax]) / d
    m.off = (m.off + (q - p) / k).astype(np.float32)


# --- hair
for name, tm in (("short01", 0.42), ("short02", 0.45), ("short03", 0.45), ("short04", 0.42), ("bob02", 0.5), ("long01", 0.45), ("ponytail01", 0.45), ("afro01", 0.4)):
    c = clo("hair", name)
    m = mesh_of(c)
    f = [x for x in os.listdir(c.dir) if x.endswith("diffuse.png")][0]
    a = np.asarray(Image.open(c.dir + f).convert("RGBA")).copy()
    mk = uvmask(m.uv, m.uvi, 2048, 2048, 2)
    al = a[..., 3].astype(np.float32) / 255 * mk
    l = lin(a[..., :3]) @ [0.2126, 0.7152, 0.0722]
    sel = al > 0.5
    mean = l[sel].mean()
    # the painted lighting of the textures is compressed: strands stay, broad highlights go
    lowf = nd.gaussian_filter(np.where(sel, l, mean), 40) + mean * 0.35
    r = np.clip(l / lowf, 0.2, 2.6) ** 0.85
    r = r / r[sel].mean() * tm * np.clip((lowf / lowf[sel].mean()), 0.6, 1.5) ** 0.35
    r = bleed(r[..., None], sel)[..., 0]
    size = 1024
    rz_ = lambda x, k: np.asarray(Image.fromarray(np.round(np.clip(x, 0, 1) * 255).astype(np.uint8)).resize((size, size), Image.LANCZOS if k else Image.BOX))
    P.img("hair_" + name, rz_(srgb(r) / 255.0, 1), 86)
    P.img("hair_" + name + "_a", rz_(al, 0), 88)
    if name == "ponytail01":
        lab = components(len(c.obj.v), c.obj.faces)
        pb = c.fit(bf)
        big = np.argsort(-np.bincount(lab))
        H["pony"] = [[int(l), int((lab == l).sum()), pb[lab == l].min(0).round(2).tolist(), pb[lab == l].max(0).round(2).tolist()] for l in big[:12]]
        PONY = (m, lab, pb)
    m.scale = c.scale
    if name == "bob02":
        part_fringe(m)
    emit("hair_" + name, m, None, "hair_" + name, sim="hair" if name in ("long01", "ponytail01") else "")

# a bun: the ponytail's drawn-back hair with a wound knot in place of the tail
m, lab, pb = PONY
cm = mesh_of(clo("hair", "ponytail01"))
head_z = J(bf, "head")
tail = pb[:, 1] < J(bf, "neck_01")[1] + 1.2
hang = np.array([tail[lab == l].mean() > 0.12 for l in range(lab.max() + 1)])
H["bun_dropped"] = int(hang.sum())
kept = cm.keep(~hang[lab[cm.tri[:, 0]]])
q = kept.fit(bf)
bz = q[:, 2].min()
bc = np.array([0, q[q[:, 2] < bz + 0.15][:, 1].mean(), bz - 0.12])
th = np.linspace(0, np.pi, 11)
ph = np.linspace(0, 2 * np.pi, 21)[:-1]
rows = np.array([np.stack([bc[0] + 0.42 * np.sin(t) * np.cos(ph), bc[1] + 0.42 * np.sin(t) * np.sin(ph), bc[2] - 0.32 * np.cos(t) * (1 + 0.0 * ph)], 1) for t in th])[::-1]
knot, kv = hat_grid(rows, True, bf)
k = np.ones(3)
for a_, (x, y, d) in cm.scale.items():
    k[a_] = abs(bf[x, a_] - bf[y, a_]) / d
fl = (bf[knot.ref] * knot.w[:, :, None]).sum(1)
knot.off, knot.scale = (kv - fl) / k, cm.scale
# (strands wind round it: uvs run along a strand piece of the texture)
rr, cc_ = np.divmod(np.arange(len(kv)), 20)
fix = []
uv = []
for t in knot.tri:
    r, c_ = rr[t], cc_[t].astype(float)
    if c_.max() - c_.min() > 10:
        c_[c_ < 10] += 20
    fix.append([len(uv) + i for i in range(3)])
    uv += [[0.115 + 0.11 * (0.5 + 0.5 * np.sin((c_[i] / 20 * 2 + r[i] / 10) * np.pi)) * 0.9, 0.72 + 0.14 * r[i] / 10] for i in range(3)]
knot.uv, knot.uvi = np.array(uv, np.float32), np.array(fix)
emit("hair_bun", join(kept, knot), None, "hair_ponytail01")

# --- eyes, teeth, tongue, lashes, brows
c = clo("eyes", "high_poly_eye")
emit("eyes", mesh_of(c), None, "eye")
lab = components(len(c.obj.v), c.obj.faces)
H["eye_parts"] = [int((lab == i).sum()) for i in range(lab.max() + 1)]
P.img("eye", load(c.dir + "brown_eye.png", 1024), 92)
P.img("eye_a", load(c.dir + "brown_eye.png", 1024, "RGBA")[..., 3], 92)
c = clo("teeth", "teeth_base")
emit("teeth", mesh_of(c), None, "teeth")
P.img("teeth", load(c.dir + "teeth.png", 512), 90)
c = clo("tongue", "tongue01")
emit("tongue", mesh_of(c), None, "tongue")
P.img("tongue", load(c.dir + "tongue01_diffuse.png", 256), 88)
for i in (1, 2, 4):
    c = clo("eyelashes", f"eyelashes0{i}")
    emit(f"lash{i}", mesh_of(c), None, f"lash{i}")
    P.img(f"lash{i}_a", load(c.dir + f"eyelashes0{i}.png", 512, "RGBA")[..., 3], 90)
for i in (1, 2, 4, 6, 8, 9, 10, 12):
    c = clo("eyebrows", f"eyebrow{i:03d}")
    emit(f"brow{i}", mesh_of(c), None, f"brow{i}")
    a = load(c.dir + f"eyebrow{i:03d}.png", 512, "RGBA")
    P.img(f"brow{i}_a", a[..., 3], 90)

# ---------------------------------------------------------------- skin
u, inv = np.unique(BT.reshape(-1, 2), axis=0, return_inverse=True)
P.arr("body/v", u[:, 0].astype(np.uint16))
buv = base.vt[u[:, 1]].copy()
buv[:, 1] = 1 - buv[:, 1]
P.arr("body/uv", np.round(np.clip(buv, 0, 1) * 65535).astype(np.uint16).T)
P.arr("body/tri", inv.reshape(-1, 3).astype(np.uint16).T)


def paint_map(values, size):
    """Per-vertex values drawn into the skin's uv layout (float image, and where the skin is)."""
    out = np.zeros((size, size, values.shape[1]), np.float32)
    mk = np.zeros((size, size), bool)
    U = base.vt[BT[:, :, 1]] * [size, -size] + [0, size]
    V = values[BT[:, :, 0]]
    for q, val in zip(U, V):
        x0, y0 = np.maximum(np.floor(q.min(0)).astype(int) - 1, 0)
        x1, y1 = np.minimum(np.ceil(q.max(0)).astype(int) + 1, size - 1)
        if x1 < x0 or y1 < y0:
            continue
        xx, yy = np.meshgrid(np.arange(x0, x1 + 1) + 0.5, np.arange(y0, y1 + 1) + 0.5)
        d = (q[1] - q[0])[0] * (q[2] - q[0])[1] - (q[1] - q[0])[1] * (q[2] - q[0])[0]
        if abs(d) < 1e-9:
            continue
        a = ((xx - q[0][0]) * (q[2] - q[0])[1] - (yy - q[0][1]) * (q[2] - q[0])[0]) / d
        b = ((yy - q[0][1]) * (q[1] - q[0])[0] - (xx - q[0][0]) * (q[1] - q[0])[1]) / d
        e = 0.6 / max(np.sqrt(abs(d)), 1)
        m = (a >= -e) & (b >= -e) & (a + b <= 1 + e)
        out[y0:y1 + 1, x0:x1 + 1][m] = (val[0] * (1 - a - b)[m][:, None] + val[1] * a[m][:, None] + val[2] * b[m][:, None])
        mk[y0:y1 + 1, x0:x1 + 1] |= m
    return out, mk


S = 2048
b0 = base.v
nb = normals(b0, BTI)
vals = np.concatenate([b0, arm[:, None], nb], 1)
pm, smask = paint_map(vals, S)
px_, py_, pz_, pa_ = pm[..., 0], pm[..., 1], pm[..., 2], pm[..., 3]
# the base layer: a plain vest and shorts, painted into every skin
strap = (np.abs(np.abs(px_) - 1.42) < 0.24) & (py_ < 6.1)
layer = smask & (pa_ < 0.45) & (((py_ > -2.6) & (py_ < 4.75)) | ((py_ >= 4.75) & strap))
layer = nd.binary_closing(layer, iterations=2)
rim = layer & ~nd.binary_erosion(layer, iterations=7)
yy, xx = np.mgrid[0:S, 0:S]
weave = 0.93 + 0.05 * ((xx // 2 + yy // 2) % 2) + 0.02 * rng.standard_normal((S, S))
cloth = np.stack([weave * v for v in (0.42, 0.43, 0.45)], 2) * np.where(rim, 0.75, 1)[..., None]
SK = f"{ROOT}/skins/"
# --- the photographs carry their studio's light: a bright yellow face on a pink body. The slow part of the colour is
# measured on the mesh (so it runs across the seams of the uv layout) and mostly taken out; lips, pores and lines stay
eye_ = J(b0, "joint-l-eye")
mouth_ = (b0[467] + b0[468]) / 2  # (where the lips meet; the joint of that name lies above them)
on_skin = np.zeros(NV, bool)
on_skin[BVERT] = True
hairy = beard.scalp(np.abs(b0[:, 0]), b0[:, 1], b0[:, 2], eye_) > 0.05
lips = np.linalg.norm((b0 - mouth_) / [0.34, 0.14, 0.5], axis=1) < 1
sockets = np.linalg.norm((np.abs(b0) * [1, 1, 1] - eye_) / [0.24, 0.16, 0.4], axis=1) < 1
inner = (np.abs(b0[:, 0]) < 0.5) & (b0[:, 1] > 6.2) & (b0[:, 1] < 6.95) & (b0[:, 2] < 1.36 - 0.9 * np.abs(b0[:, 0])) & (b0[:, 2] > 0.35)
under = (arm < 0.45) & (((b0[:, 1] > -2.7) & (b0[:, 1] < 4.85)) | ((b0[:, 1] >= 4.75) & (np.abs(np.abs(b0[:, 0]) - 1.42) < 0.32) & (b0[:, 1] < 6.1)))
plain = on_skin & ~hairy & ~lips & ~sockets & ~inner & ~under
eT = np.concatenate([BTI[:, [0, 1]], BTI[:, [1, 2]], BTI[:, [2, 0]]])
G_ = coo_matrix((np.ones(len(eT) * 2), (np.r_[eT[:, 0], eT[:, 1]], np.r_[eT[:, 1], eT[:, 0]])), (NV, NV)).tocsr()
G_.data[:] = 1
corner_v, corner_uv = BT[:, :, 0].ravel(), base.vt[BT[:, :, 1].ravel()] * [S - 1, 1 - S] + [0, S - 1]


lm, _ = paint_map(np.stack([
    np.clip(1.25 - np.hypot(b0[:, 0] / 0.27, (b0[:, 1] - mouth_[1]) / 0.095), 0, 1) * (b0[:, 2] > 1.2) * 0.9,
    0.34 * np.exp(-((np.abs(b0[:, 0]) - 0.42) / 0.2) ** 2 - ((b0[:, 1] - 6.93) / 0.17) ** 2) * (b0[:, 2] > 0.8),
    0.30 * np.exp(-(b0[:, 0] / 0.14) ** 2 - ((b0[:, 1] - 6.92) / 0.10) ** 2) * (b0[:, 2] > 1.5)], 1), S)
rosy = nd.gaussian_filter(lm.max(2), 3)


def even(a, want):
    f = nd.gaussian_filter(a, (5, 5, 0))
    ij = np.clip(np.round(corner_uv).astype(int), 0, S - 1)
    c = f[ij[:, 1], ij[:, 0]]
    n = np.bincount(corner_v, minlength=NV)[:, None].clip(1)
    c = np.stack([np.bincount(corner_v, c[:, k], NV) for k in range(3)], 1) / n
    w = plain.astype(np.float64)[:, None]
    v = c * w
    for _ in range(14):
        v, w = v + 0.5 * (G_ @ v), w + 0.5 * (G_ @ w)
        m = max(w.max(), 1)
        v, w = v / m, w / m
    low = np.where(w > 1e-9, v / np.maximum(w, 1e-9), want)
    l, lw = low @ [0.3, 0.6, 0.1], np.dot(want, [0.3, 0.6, 0.1])
    # (all of the wrong hue goes, and two thirds of the wrong lightness)
    g = (want / np.maximum(low, 1e-3)) * (l / lw)[:, None] ** 0.18
    g[inner] = 1
    g = np.clip(g, 0.4, 2.2)
    for _ in range(2):
        g = 0.5 * g + 0.5 * (G_ @ g) / np.maximum(G_.sum(1).A if hasattr(G_.sum(1), "A") else np.asarray(G_.sum(1)), 1)
    m, _ = paint_map(g, S)
    a = a * np.where(m > 0.05, m, 1)
    # blood shows in the lips, the cheeks, the nose and the ears
    a = a * (1 - rosy[..., None] * np.array([0.10, 0.34, 0.26]))
    return np.where(a > 0.8, 0.8 + 0.2 * np.tanh((a - 0.8) / 0.2), a)


means, hp = {}, {}
sc = beard.scalp(np.abs(px_), py_, pz_, eye_) * smask
brow_band = smask & (pz_ > 0.9) & (np.abs(px_) < 0.45) & (py_ > eye_[1] + 0.36) & (py_ < eye_[1] + 0.58)
face = smask & (py_ > 6.4) & (pz_ > 0.9)
for age in ("young", "middleage", "old"):
    for race in ("caucasian", "african", "asian"):
        for g in ("male", "female"):
            n = f"{age}_{race}_{g}"
            a = lin(load(SK + n + ".png", S))
            # the photographs were lit differently: every skin of an ancestry gets the same colour on the face, and
            # the generator tints from there (a tint can only darken, so the dark ones are lifted a little)
            want = np.array({"caucasian": (0.64, 0.37, 0.26), "asian": (0.62, 0.38, 0.24), "african": (0.22, 0.108, 0.066)}[race])
            arms, fc_ = np.median(a[smask & ~layer & (pa_ > 0.5)], 0), np.median(a[face], 0)
            y_ = beard.st(5.2, 6.3, py_)[..., None]  # (hands and arms on their own, blending up the neck)
            gain = (want / fc_) * y_ + (want * 0.97 / arms) * (1 - y_)
            # (highlights keep their detail: a soft shoulder)
            a = a * gain
            a = np.where(a > 0.8, 0.8 + 0.2 * np.tanh((a - 0.8) / 0.2), a)
            a = even(a, want)
            means[n] = [round(float(x), 4) for x in np.median(a[smask & ~layer & (pa_ > 0.5)], 0)] + [round(float(x), 4) for x in np.median(a[face], 0)] + [round(float(x), 4) for x in np.median(a[brow_band], 0)]
            if race == "caucasian":
                hp[age, g] = a @ [0.3, 0.6, 0.1]
            a = np.where(layer[..., None], cloth, a)
            a = bleed(a, nd.binary_erosion(smask, iterations=1))
            P.img("skin_" + n, srgb(a), 88)
H["skin_means"] = means
# where the skins have a painted scalp (a bald head paints it over), and where freckles may lie
P.img("scalp", Image.fromarray(np.round(np.maximum(sc, nd.gaussian_filter(nd.maximum_filter(sc, 61), 26)) * 255).astype(np.uint8)).resize((512, 512), Image.BOX), 85)
frk = beard.st(6.3, 6.9, py_) * beard.st(0.7, 1.1, pz_) * beard.st(8.2, 7.6, py_) + 0.35 * (pa_ > 0.5)
P.img("freckle", Image.fromarray(np.round(np.clip(frk, 0, 1) * smask * 255).astype(np.uint8)).resize((512, 512), Image.BOX), 85)
# relief from the photographs: pores and lines (a high pass of the skin's lightness), and roughness and occlusion
for (age, g), l in hp.items():
    r = np.log(np.maximum(l, 1e-3))
    h = (r - nd.gaussian_filter(r, 7)) * 1.0 + 0.6 * (nd.gaussian_filter(r, 2) - nd.gaussian_filter(r, 14))
    h = np.clip(h, -0.35, 0.25)
    pores = nd.gaussian_filter(rng.standard_normal((S, S)), 1.1)
    pores = -np.clip(pores - 0.18, 0, 1) * 0.5
    k = {"young": 2.2, "middleage": 3.2, "old": 4.2}[age]
    # the hair of the brows and lashes painted in some skins is colour, not relief
    n = height_normal(np.where(layer, 0, h * k + pores), 1.0)
    P.img(f"skin_{age}_{g}_n", Image.fromarray(bleed(n, smask)).resize((1024, 1024), Image.BOX), 86)

# ---------------------------------------------------------------- beards, stubble and cropped hair
# where hair grows on the face: a value per base vertex and style
fx, fy, fz = np.abs(b0[:, 0]), b0[:, 1], b0[:, 2]
mouth = (b0[467] + b0[468]) / 2
jaw = J(b0, "joint-jaw")
eyeb = J(b0, "joint-l-eye")
H["face_marks"] = dict(mouth=mouth.tolist(), jaw=jaw.tolist(), eye=eyeb.tolist())
st = lambda a, b, x: np.clip((x - a) / (b - a), 0, 1) ** 2 * (3 - 2 * np.clip((x - a) / (b - a), 0, 1))
FM, _ = paint_map(np.concatenate([b0, nb], 1), S)
X, Y, Z = np.abs(FM[..., 0]), FM[..., 1], FM[..., 2]
XS = FM[..., 0]
NYm = FM[..., 4]
head_uv = smask & (Y > 5.6)
ys, xs = np.nonzero(head_uv & (Z > 0.2))
H["face_uv"] = [int(xs.min()), int(ys.min()), int(xs.max()), int(ys.max())]

beard.make(P, H, X, Y, Z, XS, smask, mouth, eyeb, base, BT, b0, rng, S)

# ---------------------------------------------------------------- tiling cloth
yy, xx = np.mgrid[0:512, 0:512].astype(np.float32)
per = lambda a, s: nd.gaussian_filter(a, s, mode="wrap")
grain = per(rng.standard_normal((512, 512)), 1)
warp = np.sin(xx * 2 * np.pi / 8) * np.where((yy // 8).astype(int) % 2 == 0, 1, -1)
weave = np.abs(np.sin(xx * np.pi / 8)) * ((xx // 8 + yy // 8) % 2) + np.abs(np.sin(yy * np.pi / 8)) * (1 - (xx // 8 + yy // 8) % 2)
folds = per(rng.standard_normal((512, 512)), (40, 14)) * 70
P.img("fabric", srgb((0.7 * (0.86 + 0.16 * weave + 0.05 * grain * 2))[..., None].repeat(3, 2)))
P.img("fabric_n", height_normal(weave * 0.9 + grain * 0.8 + folds * 0.8, 0.9))
kn_ = lambda x, y: np.abs(((x / 16) % 1) - 0.5) * 2
kx = (xx / 16) % 1
ky = (yy / 16 + np.abs(kx - 0.5) * 1.1) % 1
knit = np.sqrt(np.clip(1 - ((np.abs(kx - 0.5) - 0.25) / 0.25) ** 2, 0, 1)) * (0.55 + 0.45 * np.sin(ky * np.pi))
P.img("knit", srgb((0.7 * (0.45 + 0.6 * knit + 0.05 * grain * 2))[..., None].repeat(3, 2)))
P.img("knit_n", height_normal(knit * 5, 0.7))
cr = per(rng.standard_normal((512, 512)), 3) * 8
cr = np.abs(cr)
P.img("leather", srgb((0.6 * (0.85 + 0.2 * np.clip(cr, 0, 1)))[..., None].repeat(3, 2)))
P.img("leather_n", height_normal(np.clip(cr, 0, 0.6) * 3, 0.8))
os.makedirs(os.path.dirname(OUT) or ".", exist_ok=True)
P.save(OUT)
sz = {}
for k, (w, h, c, o, n, _) in H["images"].items():
    sz[k.split("_")[0]] = sz.get(k.split("_")[0], 0) + n
for k, v in H["arrays"].items():
    sz[k.split("/")[0]] = sz.get(k.split("/")[0], 0) + v[3]
print({k: round(v / 1e6, 2) for k, v in sorted(sz.items(), key=lambda x: -x[1])})
