#!/usr/bin/env python3
"""Maps the skin shader reads (shaders/entity.wgsl skin_close), made from the packed base mesh and noise: nothing in
them comes from outside. Run from the repository root after people.bin's mesh, uvs or beards change:

    python3 tools/human/skin_maps.py [preview.png]

Writes, in assets/human:
- skin_zones.png   1024 RGBA over the skin's uvs: r oil, g lips, b blood near the surface, a how thin the part is
- skin_zones2.png  1024 RGBA: r where a beard grows (on hands: how high the skin stands), g lids and sockets (on
                   hands: creases), b the lids' wet edge (on hands: nails), a how large the pores are
- skin_pores.png   512 RGBA, tiles: rg normal of pores and fine relief, b pore depth, a blotches
- skin_lines.png   512 RGBA, tiles: rg normal of crossing furrows, b their depth, a pigment spots
- skin_ao.bin      a byte per base vertex: how open the skin is within 5 cm (nostrils, lids, behind the ears)
Needs numpy, pillow and a C compiler (cc)."""
import ctypes, json, os, re, struct, subprocess, sys, tempfile, zlib
import numpy as np
from PIL import Image

HERE = os.path.join(os.path.dirname(os.path.abspath(__file__)), "../../assets/human/")
b = open(HERE + "people.bin", "rb").read()
n = struct.unpack("<I", b[4:8])[0]
H, D = json.loads(zlib.decompress(b[8:8 + n])), b[8 + n:]


def raw(k):
    a = H["arrays"][k]
    return np.frombuffer(zlib.decompress(D[a[2]:a[2] + a[3]]), np.uint8)


def u16(k):
    x = raw(k)
    return x[:len(x) // 2].astype(np.uint16) | x[len(x) // 2:].astype(np.uint16) << 8


def planes(v, c):
    return v.reshape(c, -1).T


def step(a, b, x):
    t = np.clip((x - a) / (b - a), 0, 1)
    return t * t * (3 - 2 * t)


base = u16("base").astype(np.int16).reshape(-1, 3) * H["base_scale"]  # decimetres, y up, facing +z
bv, buv = u16("body/v").astype(int), planes(u16("body/uv"), 2) / 65535.0
tri = planes(u16("body/tri"), 3).astype(int)
S = 1024


def raster(attr):
    """Values per drawn vertex spread over the uvs, and which texels are skin."""
    out, hit = np.zeros((S, S, attr.shape[1])), np.zeros((S, S), bool)
    P = buv * S - 0.5
    for t in tri:
        A, B, C = P[t]
        ar = (B[0] - A[0]) * (C[1] - A[1]) - (C[0] - A[0]) * (B[1] - A[1])
        if abs(ar) < 1e-9:
            continue
        x0, y0 = np.maximum(np.floor(P[t].min(0)).astype(int), 0)
        x1, y1 = np.minimum(np.ceil(P[t].max(0)).astype(int), S - 1)
        X, Y = np.meshgrid(np.arange(x0, x1 + 1), np.arange(y0, y1 + 1))
        u = ((B[0] - X) * (C[1] - Y) - (C[0] - X) * (B[1] - Y)) / ar
        v = ((C[0] - X) * (A[1] - Y) - (A[0] - X) * (C[1] - Y)) / ar
        m = (u > -0.02) & (v > -0.02) & (1 - u - v > -0.02)
        q = u[m, None] * attr[t[0]] + v[m, None] * attr[t[1]] + (1 - u - v)[m, None] * attr[t[2]]
        out[Y[m], X[m]], hit[Y[m], X[m]] = q, True
    return out, hit


def spread(im, hit, times=12):
    """Grow the islands over the gaps, so that mips do not bleed."""
    im, hit = im.copy(), hit.copy()
    for _ in range(times):
        acc, cnt = np.zeros_like(im), np.zeros(hit.shape)
        for d in ((0, 1), (0, -1), (1, 0), (-1, 0)):
            h = np.roll(hit, d, (0, 1))
            acc += np.roll(im, d, (0, 1)) * h[..., None]
            cnt += h
        new = ~hit & (cnt > 0)
        im[new] = acc[new] / cnt[new][:, None]
        hit |= new
    return im


# ---- how open the skin is: rays from each vertex, a cosine's share each
AO_C = """
#include <math.h>
#include <stdlib.h>
void ao(int n,const float*P,const float*N,int nt,const float*T,int rays,float far,float*out){
 for(int i=0;i<n;i++){unsigned s=i*7919+13;const float*p=P+3*i,*m=N+3*i;float t[3]={fabsf(m[0])>.9f?0:1,fabsf(m[0])>.9f?1:0,0};
  float b[3]={m[1]*t[2]-m[2]*t[1],m[2]*t[0]-m[0]*t[2],m[0]*t[1]-m[1]*t[0]};float l=sqrtf(b[0]*b[0]+b[1]*b[1]+b[2]*b[2]);for(int k=0;k<3;k++)b[k]/=l;
  t[0]=b[1]*m[2]-b[2]*m[1];t[1]=b[2]*m[0]-b[0]*m[2];t[2]=b[0]*m[1]-b[1]*m[0];
  float o[3];for(int k=0;k<3;k++)o[k]=p[k]+m[k]*.012f;
  int*near=malloc(nt*sizeof(int));int nn=0;for(int j=0;j<nt;j++){const float*q=T+9*j;float d=0;for(int k=0;k<3;k++){float c=(q[k]+q[3+k]+q[6+k])/3-o[k];d+=c*c;}if(d<(far+.2f)*(far+.2f))near[nn++]=j;}
  float open=0;for(int r=0;r<rays;r++){s=s*1664525u+1013904223u;float u=(r+.5f)/rays,v=(s>>8)/16777216.f*6.2831853f;float R=sqrtf(u),z=sqrtf(1-u),d[3];for(int k=0;k<3;k++)d[k]=(t[k]*cosf(v)+b[k]*sinf(v))*R+m[k]*z;
   float best=far;for(int jj=0;jj<nn;jj++){const float*q=T+9*near[jj];float e1[3],e2[3],h[3],w[3],g[3];for(int k=0;k<3;k++){e1[k]=q[3+k]-q[k];e2[k]=q[6+k]-q[k];w[k]=o[k]-q[k];}
    h[0]=d[1]*e2[2]-d[2]*e2[1];h[1]=d[2]*e2[0]-d[0]*e2[2];h[2]=d[0]*e2[1]-d[1]*e2[0];float a=e1[0]*h[0]+e1[1]*h[1]+e1[2]*h[2];if(fabsf(a)<1e-10f)continue;a=1/a;
    float uu=a*(w[0]*h[0]+w[1]*h[1]+w[2]*h[2]);if(uu<0||uu>1)continue;g[0]=w[1]*e1[2]-w[2]*e1[1];g[1]=w[2]*e1[0]-w[0]*e1[2];g[2]=w[0]*e1[1]-w[1]*e1[0];
    float vv=a*(d[0]*g[0]+d[1]*g[1]+d[2]*g[2]);if(vv<0||uu+vv>1)continue;float tt=a*(e2[0]*g[0]+e2[1]*g[1]+e2[2]*g[2]);if(tt>1e-4f&&tt<best)best=tt;}
   open+=best>=far?1:(best/far)*.5f;}
  out[i]=open/rays;free(near);}}
"""


def openness():
    with tempfile.TemporaryDirectory() as d:
        open(d + "/ao.c", "w").write(AO_C)
        subprocess.check_call(["cc", "-O3", "-shared", "-fPIC", d + "/ao.c", "-o", d + "/ao.so", "-lm"])
        lib = ctypes.CDLL(d + "/ao.so")
    t = bv[tri]
    N = np.zeros_like(base)
    f = np.cross(base[t[:, 1]] - base[t[:, 0]], base[t[:, 2]] - base[t[:, 0]])
    for k in range(3):
        np.add.at(N, t[:, k], f)
    N /= np.maximum(np.linalg.norm(N, axis=1, keepdims=True), 1e-9)
    # the eyeballs close the lids' openings
    a = H["assets"]["eyes"]
    ref, w, off = planes(u16("g/eyes/ref"), 3).astype(int), planes(u16("g/eyes/w").astype(np.int16), 3) / 8192.0, planes(u16("g/eyes/off").astype(np.int16), 3) * a["off"]
    eye = ((base[ref] * w[..., None]).sum(1) + off)[u16("g/eyes/v").astype(int)][planes(u16("g/eyes/tri"), 3).astype(int)]
    out = np.ones(len(base), np.float32)
    used = np.unique(t)
    p = lambda x: x.ctypes.data_as(ctypes.c_void_p)

    def run(sel, T):
        P, M, T, o = (np.ascontiguousarray(x, np.float32) for x in (base[sel], N[sel], T.reshape(-1, 9), np.zeros(len(sel))))
        lib.ao(len(sel), p(P), p(M), len(T), p(T), 160, ctypes.c_float(0.5), p(o))
        out[sel] = o

    run(used[base[used, 1] > 5.6], np.concatenate([base[t[base[t][:, :, 1].max(1) > 5.3]], eye]))
    for s in (1, -1):
        run(used[s * base[used, 0] > 4.0], base[t[(s * base[t][:, :, 0]).max(1) > 3.7]])
    return out, N


ao, nrm = openness()
open(HERE + "skin_ao.bin", "wb").write((np.clip(ao, 0, 1) * 255 + 0.5).astype(np.uint8).tobytes())

# ---- the zones, from places on the base mesh
grow = np.zeros(len(bv))
q = lambda k: "s/stubble/" + k
gv, gg = u16(q("v")).astype(int), raw(q("g")) / 255.0
hair = np.zeros(len(base))
np.maximum.at(hair, gv, gg[:len(gv)])
px, hit = raster(np.concatenate([base[bv], hair[bv][:, None], nrm[bv]], 1))
P, beard, N = px[..., :3], px[..., 3], px[..., 4:7]
A = P.copy()
A[..., 0] = abs(A[..., 0])
face = hit & (P[..., 1] > 6.0)


def blob(x, y, z, r, k=1.0, sy=1.0):
    d = ((A[..., 0] - x) ** 2 + ((A[..., 1] - y) / sy) ** 2 + (A[..., 2] - z) ** 2) / r ** 2
    return k * np.exp(-d)


def most(*x):
    """The largest, without a crease where two are equal."""
    return sum(np.maximum(v, 0) ** 5 for v in x) ** 0.2


def blur(im, r):
    k = np.exp(-np.arange(-3 * r, 3 * r + 1) ** 2 / (2.0 * r * r))
    k /= k.sum()
    for ax in (0, 1):
        im = np.apply_along_axis(lambda v: np.convolve(v, k, "same"), ax, im)
    return im


# the lips' own outline, as the photographs have it: redder than the skin round them
def skin(name):
    i = H["images"][name]
    import io
    return np.asarray(Image.open(io.BytesIO(D[i[3]:i[3] + i[4]])).convert("RGB").resize((S, S), Image.LANCZOS)).astype(float) / 255.0


red = sum(np.log((c := skin(f"skin_{a}_{r}_{s}") ** 2.2 + 0.01)[..., 0] / c[..., 1]) for a in ("young", "middleage") for r in ("caucasian", "asian") for s in ("female", "male")) / 8
mouth = np.exp(-(((A[..., 0]) / 0.34) ** 4 + ((A[..., 1] - 6.645) / 0.17) ** 4)) * (P[..., 2] > 1.2) * face
ring = (mouth > 0.02) & (mouth < 0.2)
lo = np.median(red[ring])
inner = (abs(A[..., 1] - 6.65) < 0.09) & (A[..., 0] < 0.15) & (P[..., 2] > 1.45) & face
hi = np.percentile(red[inner], 60)
lips = blur(step(0.25, 0.7, (red - lo) / (hi - lo)) * step(0.2, 0.6, mouth), 1)
shape = np.exp(-(((A[..., 0]) / 0.245) ** 4 + ((A[..., 1] - 6.635) / 0.095) ** 4)) * (P[..., 2] > 1.2) * face
lips = blur(np.maximum(lips, step(0.4, 0.7, shape)), 1)

ear = face * step(0.74, 0.80, A[..., 0]) * step(6.85, 6.95, A[..., 1]) * step(7.5, 7.4, A[..., 1])
nose = most(blob(0, 7.2, 1.55, 0.14), blob(0, 7.02, 1.62, 0.17), blob(0, 6.9, 1.62, 0.17), blob(0.12, 6.87, 1.52, 0.1))
socket = np.exp(-(((A[..., 0] - 0.308) / 0.26) ** 2 + ((A[..., 1] - 7.29) / 0.17) ** 2) ** 1.5) * face * (P[..., 2] > 0.9)
eye = np.array([0.3078, 7.2842, 1.2453])
edge = step(0.192, 0.172, np.linalg.norm(A - eye, axis=-1)) * face
hand = hit & (A[..., 0] > 3.9)
joints = [base[H["joints"][f"{f}_0{k}_l"]].mean(0) for f in ("index", "middle", "ring", "pinky", "thumb") for k in (1, 2, 3)]
knuckle = most(*[blob(*j, 0.2 if i % 3 == 0 else 0.13) for i, j in enumerate(joints)]) * hand
tips = most(*[blob(*(j + (j - joints[i * 3 + 1]) * 1.1), 0.13) for i, j in enumerate(joints[2::3])]) * hand

oil = face * np.clip(most(blob(0, 7.75, 1.5, 0.6, 0.85, 0.6), nose, blob(0, 6.38, 1.5, 0.2, 0.7), blob(0.42, 7.0, 1.35, 0.28, 0.35), 0.1 + 0 * ear), 0, 1) * (1 - 0.6 * socket)
blood = most(blob(0.42, 6.93, 1.35, 0.32, 0.85), nose * most(step(7.15, 6.95, A[..., 1]), 0.35 * np.ones_like(ear)), ear * 0.9, blob(0, 6.36, 1.5, 0.18, 0.3), socket * 0.35, knuckle * 0.9, tips * 0.8) * hit
thin = most(ear * 0.95, most(blob(0, 6.92, 1.66, 0.13, 0.6), blob(0.13, 6.87, 1.52, 0.1, 0.75)), lips * 0.45, socket * 0.4, hand * 0.35, tips * 0.7, 0.14 * face, 0.08 * np.ones_like(ear)) * hit
pores = most(nose, blob(0.35, 6.95, 1.4, 0.3, 0.8), blob(0, 7.75, 1.5, 0.6, 0.55, 0.6), blob(0, 6.4, 1.5, 0.5, 0.42), 0.3 * np.ones_like(ear)) * (1 - 0.8 * socket) * (1 - ear * 0.7) * (1 - lips) * hit

# ---- the back of the hand: how high the skin stands over the knuckles and the tendons, in 1.6 mm, and how deep the
# creases over the fingers' joints are (the mesh is a smooth glove). In the channels of beard and lids, which hands lack.
Nh = N * np.stack([np.sign(P[..., 0]), np.ones((S, S)), np.ones((S, S))], -1)
Nh /= np.maximum(np.linalg.norm(Nh, axis=-1, keepdims=True), 1e-9)
unit = lambda v: v / np.linalg.norm(v)
at = lambda k: base[H["joints"][k + "_l"]].mean(0)
wrist = at("hand")
back = unit(np.cross(at("index_01") - wrist, at("pinky_01") - wrist))
over = hand * step(0.15, 0.6, Nh @ back)


def flat(p, n):
    """How far each texel is from a place, seen along n."""
    d = A - p
    return d - (d @ n)[..., None] * n


stand, crease = np.zeros((S, S)), np.zeros((S, S))
for i, f in enumerate(("index", "middle", "ring", "pinky")):
    k = [at(f"{f}_0{j}") for j in (1, 2, 3)]
    size = (1.0, 1.0, 0.95, 0.8)[i]
    way = unit(k[1] - k[0])
    d = flat(k[0], back)
    stand += 0.85 * size * np.exp(-((d @ way) / 0.085) ** 2 - ((d ** 2).sum(-1) - (d @ way) ** 2) / 0.062 ** 2) * over
    # the tendon, from the knuckle towards the middle of the wrist: they run together there and sink in
    end = wrist + (k[0] - wrist) * 0.22 + (at("middle_01") - k[0]) * 0.05
    line = unit(end - k[0])
    d = flat(k[0], back)
    line = unit(line - (line @ back) * back)
    t = d @ line
    aside = np.sqrt(np.maximum((d ** 2).sum(-1) - t ** 2, 0))
    long = np.linalg.norm(end - k[0])
    stand += 0.42 * size * np.exp(-(aside / 0.026) ** 2) * step(-0.02, 0.08, t) * step(long, long * 0.45, t) * over
    for j in (1, 2):
        bone = unit(k[j] - k[j - 1])
        top = unit(back - (back @ bone) * bone)
        upper = hand * step(0.0, 0.55, Nh @ top)
        near = np.exp(-(((A - k[j]) ** 2).sum(-1) / (0.13 if j == 1 else 0.10) ** 2) ** 2)
        t = (A - k[j]) @ bone
        stand += (0.45 if j == 1 else 0.22) * size * np.exp(-(t / 0.055) ** 2) * near * upper
        for o, h in ((-0.036, 0.7), (0.0, 1.0), (0.034, 0.75)):
            crease = np.maximum(crease, h * (1.0 if j == 1 else 0.8) * np.exp(-((t - o) / 0.0085) ** 2) * near * upper)
stand, crease = np.clip(stand, 0, 1), np.clip(crease, 0, 1)
beard, socket = np.where(hand > 0, stand, beard), np.where(hand > 0, crease, socket)
# the nails, for the crowd's light bodies (the others have plates of their own: nails.rs, whose list of faces this is)
nails = open(os.path.join(HERE, "../../src/charstudio/human/nails.rs")).read().split("= &[")[1].split("];")[0]
plate = np.zeros(len(tri), bool)
for a, z in re.findall(r"\((\d+),\s*(\d+)\)", nails):
    plate[int(a):int(z) + 1] = True
whole, tri = tri, tri[plate]
nail = blur(raster(np.ones((len(bv), 1)))[1].astype(float), 1)
tri = whole
edge = np.where(hand > 0, nail, edge)

z1 = spread(np.stack([oil, lips, blood, thin], -1), hit)
z2 = spread(np.stack([beard, socket, edge, pores], -1), hit)
png = lambda im, name: Image.fromarray((np.clip(im, 0, 1) * 255 + 0.5).astype(np.uint8), "RGBA").save(HERE + name, optimize=True)
png(z1, "skin_zones.png")
png(z2, "skin_zones2.png")

# ---- the tiling relief
T = 512
rng = np.random.default_rng(7)
f1 = np.fft.fftfreq(T)[:, None]
fr = np.sqrt(f1 ** 2 + f1.T ** 2)


def soft(im, r):
    return np.real(np.fft.ifft2(np.fft.fft2(im) * np.exp(-2 * (np.pi * r * fr) ** 2)))


def cloud(slope, lo=1.0, hi=T):
    """Noise that tiles, its power falling with frequency."""
    a = np.fft.fft2(rng.normal(size=(T, T))) * np.where(fr * T >= lo, np.maximum(fr * T, 1) ** -slope, 0) * (fr * T <= hi)
    x = np.real(np.fft.ifft2(a))
    return x / x.std()


def cells(n, jitter, stretch=1.0):
    """Distances to the nearest and second nearest of n x n scattered points (texels), and the nearest's number."""
    g = (np.stack(np.meshgrid(np.arange(n), np.arange(n), indexing="ij"), -1) + 0.5 + (rng.random((n, n, 2)) - 0.5) * jitter) * T / n
    y, x = np.mgrid[0:T, 0:T]
    d1, d2, who = np.full((T, T), 1e9), np.full((T, T), 1e9), np.zeros((T, T), int)
    cy, cx = y * n // T, x * n // T
    for dy in range(-2, 3):
        for dx in range(-2, 3):
            iy, ix = (cy + dy) % n, (cx + dx) % n
            p = g[iy, ix]
            ey, ex = (y - p[..., 0] + T / 2) % T - T / 2, (x - p[..., 1] + T / 2) % T - T / 2
            d = np.hypot(ey, ex * stretch)
            near = d < d1
            d2 = np.where(near, d1, np.minimum(d2, d))
            who = np.where(near, iy * n + ix, who)
            d1 = np.where(near, d, d1)
    return d1, d2, who


def normal(h, k):
    """Normal's x, y (0..1) of a height in texels."""
    gx, gy = (np.roll(h, -1, 1) - np.roll(h, 1, 1)) * 0.5 * k, (np.roll(h, -1, 0) - np.roll(h, 1, 0)) * 0.5 * k
    l = 1 / np.sqrt(1 + gx * gx + gy * gy)
    # (x right, y down the picture: the shader's tangents are the directions u and v grow)
    return -gx * l * 0.5 + 0.5, -gy * l * 0.5 + 0.5


unit = lambda x, k=2.5: np.clip(x / k * 0.5 + 0.5, 0, 1)
# pores: pits of uneven size, joined by shallow furrows, over a fine unevenness
n = 24
d1, d2, who = cells(n, 0.85)
size = 1.6 + 2.6 * rng.random(n * n) ** 1.5
deep = 0.25 + 0.75 * rng.random(n * n)
pit = np.exp(-(d1 / size[who]) ** 2) * deep[who]
f = cells(30, 1.0)
furrow = np.exp(-((f[1] - f[0]) / 2.2) ** 2)
h = -pit * 3.2 - soft(furrow, 0.8) * 0.8 + cloud(1.4, 6, 90) * 0.55
r, g = normal(soft(h, 0.7), 0.75)
png(np.stack([r, g, np.clip(pit * 0.9 + furrow * 0.15, 0, 1), unit(cloud(1.25, 2, 60))], -1), "skin_pores.png")
# furrows: two sizes of crossing lines that part the skin into plates (backs of hands, lips, lids, old skin)
a, b2 = cells(15, 1.0), cells(34, 1.0)
l1, l2 = np.exp(-((a[1] - a[0]) / 3.0) ** 2), np.exp(-((b2[1] - b2[0]) / 2.0) ** 2)
lines = np.clip(soft(l1, 0.8) + soft(l2, 0.7) * 0.45, 0, 1.3)
s1, _, w1 = cells(9, 1.0)
big = np.where(rng.random(81) < 0.45, 3 + 15 * rng.random(81) ** 2.5, 0.01)
spots = soft(step(1.1, 0.3, (s1 + cloud(1.6, 4, 60) * 2.2) / big[w1]) * (0.35 + 0.65 * rng.random(81))[w1], 1.6)
r, g = normal(-lines * 2.6 + cloud(1.4, 6, 90) * 0.4, 0.8)
png(np.stack([r, g, np.clip(lines / 1.3, 0, 1), spots], -1), "skin_lines.png")

if len(sys.argv) > 1:
    row = lambda *x: np.concatenate(x, 1)
    c = slice(300, 740), slice(620, 1010)
    a1, a2 = z1[c], z2[c]
    top = row(*[a1[..., i] for i in range(4)])
    mid = row(*[a2[..., i] for i in range(4)])
    Image.fromarray((np.clip(np.concatenate([top, mid], 0), 0, 1) * 255).astype(np.uint8)).save(sys.argv[1])
