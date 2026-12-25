#!/usr/bin/env python3
"""pack.py <area> [name ...]: photo scans for the engine, from ambientCG and Poly Haven (both CC0).

Reads assets/scans/SOURCES.json (the list of scans: site, id, real size), downloads each scan's 2K maps
into a cache folder outside the repository ($SCAN_CACHE, default ~/.cache/autbot-scans) and writes three
small pictures per scan into assets/scans/<area>/ (an entry may also set px, flatten, level and saturation, see
pack()):

  <name>_c.jpg  colour, with the large-scale light and dark evened out so that a tile does not show its repeats
  <name>_s.jpg  normal x, normal y (OpenGL: towards the right, towards the top), height (0 deepest, 255 highest)
  <name>_r.jpg  roughness, ambient occlusion (half the size)

The pictures are stored bottom row first: the engine's v axis points up a cliff. src/scans.rs reads them."""
import io, json, os, sys, urllib.request, zipfile
import numpy as np
from PIL import Image

ROOT = os.path.abspath(os.path.join(os.path.dirname(os.path.abspath(__file__)), "../.."))
CACHE = os.path.expanduser(os.environ.get("SCAN_CACHE", "~/.cache/autbot-scans"))


def fetch(url, path):
    if not os.path.exists(path):
        os.makedirs(os.path.dirname(path), exist_ok=True)
        data = urllib.request.urlopen(urllib.request.Request(url, headers={"User-Agent": "texture-fetch"}), timeout=300).read()
        with open(path, "wb") as f:
            f.write(data)
    return path


def maps(e):
    """The scan's pictures by role: color, normal, rough, ao (may be missing), height."""
    i = e["id"]
    if e["site"] == "ambientCG":
        z = zipfile.ZipFile(fetch(f"https://ambientcg.com/get?file={i}_2K-JPG.zip", f"{CACHE}/{i}_2K-JPG.zip"))
        out = {}
        for n in z.namelist():
            for role, key in (("color", "_Color."), ("normal", "_NormalGL."), ("rough", "_Roughness."), ("ao", "_AmbientOcclusion."), ("height", "_Displacement.")):
                if key in n:
                    out[role] = Image.open(io.BytesIO(z.read(n)))
        return out
    out = {}
    for role, names in (("color", ["diff", "diffuse", "col", "col_01"]), ("normal", ["nor_gl"]), ("rough", ["rough"]), ("ao", ["ao"]), ("height", ["disp"])):
        for m in names:
            try:
                out[role] = Image.open(fetch(f"https://dl.polyhaven.org/file/ph-assets/Textures/jpg/2k/{i}/{i}_{m}_2k.jpg", f"{CACHE}/{i}_{m}_2k.jpg"))
                break
            except urllib.error.HTTPError:
                continue
    return out


def gray(im):
    a = np.asarray(im).astype(np.float32)
    if a.ndim == 3:
        a = a[..., 0]
    return a / (65535.0 if a.max() > 255 else 255.0)


def blur(a, cycles):
    """Low pass that wraps round the tile: keeps what is larger than a tile / cycles."""
    fy, fx = np.fft.fftfreq(a.shape[0]) * a.shape[0], np.fft.rfftfreq(a.shape[1]) * a.shape[1]
    g = np.exp(-0.5 * (fy[:, None] ** 2 + fx[None, :] ** 2) / cycles**2)
    return np.fft.irfft2(np.fft.rfft2(a) * g, a.shape).astype(np.float32)


def save(a, path, q, sub):
    Image.fromarray(np.clip(a * 255 + 0.5, 0, 255).astype(np.uint8)[::-1]).save(path, quality=q, subsampling=sub, optimize=True, progressive=False)


def pack(name, e, area):
    m = maps(e)
    n = e.get("px", 2048)
    fit = lambda im, k: im.resize((k, k), Image.LANCZOS) if im.size != (k, k) else im
    c = np.asarray(fit(m["color"].convert("RGB"), n)).astype(np.float32) / 255
    lin = c**2.2
    flat = e.get("flatten", 0.7)
    for k in range(3):
        low = blur(lin[..., k], 1.6)
        lin[..., k] *= (lin[..., k].mean() / np.maximum(low, 1e-3)) ** flat
    # ("saturation" below 1: a scan that will be shifted to another colour must not turn its small differences of
    # hue into bright ones)
    sat = e.get("saturation", 1.0)
    lum = lin @ np.array([0.3, 0.6, 0.1], np.float32)
    lin = lin * sat + lum[..., None] * (lin.mean((0, 1)) / lum.mean()) * (1 - sat)
    # (a very dark scan is stored lighter, or its shades would drown in the eight bits)
    lin *= max(1.0, 0.12 / float(lin.mean()))
    c = np.clip(lin, 0, 1) ** (1 / 2.2)
    nrm = np.asarray(fit(m["normal"].convert("RGB"), n)).astype(np.float32) / 255
    nrm[..., :2] += 0.5 - nrm[..., :2].mean((0, 1))  # (the scanned piece lay at a slight angle)
    h = gray(m["height"])
    h = np.asarray(Image.fromarray(h).resize((n, n), Image.BICUBIC))
    h = h - blur(h, 1.0) * e.get("level", 0.5)
    lo, hi = np.percentile(h, 0.5), np.percentile(h, 99.5)
    h = np.clip((h - lo) / max(hi - lo, 1e-4), 0, 1)
    half = n // 2
    r = np.asarray(Image.fromarray(gray(m["rough"])).resize((half, half), Image.BOX)) if "rough" in m else np.full((half, half), 0.85, np.float32)
    ao = np.asarray(Image.fromarray(gray(m["ao"])).resize((half, half), Image.BOX)) if "ao" in m else np.clip(1 - 2.0 * (blur(h, 24) - h), 0.3, 1)[::2, ::2]
    out = os.path.join(ROOT, "assets/scans", area)
    os.makedirs(out, exist_ok=True)
    save(c, f"{out}/{name}_c.jpg", 78, 2)
    save(np.stack([nrm[..., 0], nrm[..., 1], h], -1), f"{out}/{name}_s.jpg", 70, 0)
    save(np.stack([r, ao, np.zeros_like(r)], -1), f"{out}/{name}_r.jpg", 70, 2)
    kb = [os.path.getsize(f"{out}/{name}_{x}.jpg") // 1024 for x in "csr"]
    print(name, "KB", kb, "mean", [round(float(v), 3) for v in (c**2.2).mean((0, 1))], "rough", round(float(r.mean()), 2), "height mean", round(float(h.mean()), 2), "slope", round(float(np.abs(nrm[..., :2] - 0.5).mean() * 2), 3))


if __name__ == "__main__":
    area = sys.argv[1]
    src = json.load(open(os.path.join(ROOT, "assets/scans/SOURCES.json")))[area]
    for name, e in src.items():
        if not sys.argv[2:] or name in sys.argv[2:]:
            pack(name, e, area)
