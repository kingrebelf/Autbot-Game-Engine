"""Alpha maps for beards, moustaches, stubble and cropped hair, drawn in the skin's own uv layout, and the shells of
skin they are worn on. Used by pack_human.py."""
import numpy as np
from PIL import Image
from scipy import ndimage as nd


def st(a, b, x):
    t = np.clip((x - a) / (b - a), 0, 1)
    return t * t * (3 - 2 * t)


def fields(X, Y, Z, mouth, eye):
    """Growth (0..1) per style, from places on MakeHuman's neutral head (decimetres)."""
    my, mz = mouth[1], Z
    lip = np.hypot(X / 0.27, (Y - my) / 0.085)  # 1 on the lips' edge
    off_lips = st(1.0, 1.35, lip)
    front = st(0.35, 0.7, mz)
    # a line from the sideburn (by the ear) down the cheek to the mouth's corner
    cheek = my + 0.07 + 1.15 * np.clip(X - 0.30, 0, 1) ** 1.3
    side = Y < eye[1] + 0.05
    under = st(5.9, 6.12, Y - 0.25 * (Z < 0.9) * np.clip(0.9 - Z, 0, 0.5))
    beard = st(0.0, 0.14, cheek - Y) * off_lips * under * side * st(0.02, 0.22, Z)
    nose = my + 0.175
    mou = st(0.0, 0.04, Y - (my + 0.03)) * st(0.0, 0.05, nose - Y) * st(0.0, 0.08, 0.33 - X) * off_lips * front
    mou = np.maximum(mou, st(0, 0.05, 0.075 - np.abs(X - 0.31)) * st(-0.12, -0.03, Y - my) * st(0, 0.06, my + 0.08 - Y) * front * 0.9)
    chin = st(0.0, 0.1, 0.30 - X) * st(0.0, 0.05, my - 0.075 - Y) * st(6.0, 6.18, Y) * off_lips * front
    return dict(beard=np.maximum(beard, mou), moustache=mou, goatee=np.maximum(chin, mou * 0.95), stubble=np.maximum(beard, mou))


def scalp(X, Y, Z, eye):
    """Where a cropped head has hair: the hairline over the brow, round the temples and ears, down to the nape."""
    front = eye[1] + 0.66 + 0.06 * st(0.1, 0.35, X) - 0.46 * st(0.42, 0.68, X)
    back = eye[1] - 0.45
    t = st(0.75, 0.05, Z)
    line = front * (1 - t) + back * t
    burn = (X > 0.55) & (Z > 0.25) & (Z < 0.68)
    line = np.where(burn, np.minimum(line, eye[1] - 0.05), line)
    return st(0.0, 0.14, Y - line) * np.where(Y < 7.5, st(0.77, 0.72, X), 1)  # (not on the ears)


def make(P, H, X, Y, Z, XS, mask, mouth, eye, base, BT, b0, rng, S):
    def strands(h, w, ly, lx, seed):
        r = np.random.default_rng(seed)
        a = nd.gaussian_filter(r.standard_normal((h, w)), (ly, lx))
        a = np.argsort(np.argsort(a, axis=None), axis=None).reshape(a.shape) / a.size  # evenly spread 0..1
        return a.astype(np.float32)

    def crop_of(m):
        ys, xs = np.nonzero(m)
        x0, x1, y0, y1 = xs.min() - 4, xs.max() + 5, ys.min() - 4, ys.max() + 5
        return max(x0, 0), max(y0, 0), min(x1, S), min(y1, S)

    V = b0
    f3 = fields(np.abs(V[:, 0]), V[:, 1], V[:, 2], mouth, eye)
    f2 = fields(X, Y, Z, mouth, eye)
    headv = V[:, 1] > 5.7
    tri_v, tri_u = BT[:, :, 0], BT[:, :, 1]
    outer = np.ones(len(V), bool)

    def shells(name, grow, field, layers, res, ly, lx, seed, dens):
        """The skin's triangles where hair grows, and one alpha tile per layer (higher layers have fewer, finer
        strands). Tiles stand side by side in one picture."""
        yy, xx = np.mgrid[0:S, 0:S]
        # (the head's own island: the inside of the mouth has another)
        g = np.where(mask & (xx > 0.63 * S) & (yy > 0.18 * S) & (yy < 0.85 * S), field, 0)
        x0, y0, x1, y1 = crop_of(g > 0.02)
        keep = (grow[tri_v].max(1) > 0.0) & headv[tri_v].all(1)
        uv = base.vt[tri_u] * [S, -S] + [0, S]
        inside = ((uv[:, :, 0] >= x0 - 2) & (uv[:, :, 0] <= x1 + 2) & (uv[:, :, 1] >= y0 - 2) & (uv[:, :, 1] <= y1 + 2)).all(1)
        keep &= inside
        gg = np.asarray(Image.fromarray(g[y0:y1, x0:x1].astype(np.float32)).resize((res, res), Image.BILINEAR))
        cols = {1: 1, 2: 2, 4: 2, 6: 3}[layers]
        rows = -(-layers // cols)
        out = np.zeros((rows * res, cols * res), np.float32)
        # (the face lies on its side in the layout: down is +x)
        n = strands(res, res, lx, ly, seed)
        n2 = strands(res, res, lx, ly * 0.6, seed + 1)
        for k in range(layers):
            t = k / max(layers - 1, 1)
            need = 1 - dens * gg ** 0.8 * (1 - 0.62 * t)
            a = np.clip((np.maximum(n, n2 * 0.96) - need) / 0.10, 0, 1) * (gg > 0.02)
            if layers > 1:
                a *= gg > t * 0.75
            out[(k // cols) * res:(k // cols + 1) * res, (k % cols) * res:(k % cols + 1) * res] = a
        P.img(f"{name}_a", np.round(out * 255).astype(np.uint8), 88)
        t = np.nonzero(keep)[0]
        pair = np.stack([tri_v[t].ravel(), tri_u[t].ravel()], 1)
        u, inv = np.unique(pair, axis=0, return_inverse=True)
        q = (base.vt[u[:, 1]] * [S, -S] + [0, S] - [x0, y0]) / [x1 - x0, y1 - y0]
        P.arr(f"s/{name}/v", u[:, 0].astype(np.uint16))
        P.arr(f"s/{name}/uv", np.round(np.clip(q, 0, 1) * 65535).astype(np.uint16).T)
        P.arr(f"s/{name}/tri", inv.reshape(-1, 3).astype(np.uint16).T)
        P.arr(f"s/{name}/g", np.round(np.clip(grow[u[:, 0]], 0, 1) * 255).astype(np.uint8))
        H.setdefault("shells", {})[name] = dict(layers=layers, cols=cols, rows=rows)
        print("shell", name, len(u), len(t), (x0, y0, x1, y1))

    shells("beard", f3["beard"], f2["beard"], 6, 512, 5.0, 0.9, 1, 0.92)
    shells("moustache", f3["moustache"], f2["moustache"], 4, 512, 6.0, 1.2, 2, 0.92)
    shells("goatee", f3["goatee"], f2["goatee"], 6, 512, 5.0, 1.0, 3, 0.92)
    shells("stubble", f3["stubble"], f2["stubble"], 1, 1024, 1.3, 0.8, 4, 0.33)
    s3 = scalp(np.abs(V[:, 0]), V[:, 1], V[:, 2], eye)
    s2 = scalp(X, Y, Z, eye)
    shells("buzz", s3, s2, 2, 1024, 1.6, 0.9, 5, 0.85)
