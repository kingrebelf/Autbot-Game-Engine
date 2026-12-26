#!/usr/bin/env python3
"""Finds the faces of the ten finger nails in the packed base mesh, for src/charstudio/human/nails.rs.

    python3 tools/human/nails.py

Run from the repository root after people.bin's mesh changes, and paste what it prints as `FACES`. MakeHuman's hand has
its nails modelled: plates with a groove round them. Each is what can be reached from its middle without a sharp fold.
Needs numpy."""
import json, os, struct, zlib
from collections import defaultdict
import numpy as np

b = open(os.path.join(os.path.dirname(os.path.abspath(__file__)), "../../assets/human/people.bin"), "rb").read()
n = struct.unpack("<I", b[4:8])[0]
H, D = json.loads(zlib.decompress(b[8:8 + n])), b[8 + n:]


def u16(k):
    a = H["arrays"][k]
    x = np.frombuffer(zlib.decompress(D[a[2]:a[2] + a[3]]), np.uint8)
    return x[:len(x) // 2].astype(np.uint16) | x[len(x) // 2:].astype(np.uint16) << 8


unit = lambda v: v / max(np.linalg.norm(v), 1e-12)
base = u16("base").astype(np.int16).reshape(-1, 3) * H["base_scale"]  # decimetres, y up, facing +z
T = u16("body/v").astype(int)[u16("body/tri").reshape(3, -1).T.astype(int)]
near = [k for k in range(len(T)) if base[T[k]][:, 0].min() > 3.8]  # the left hand
nrm = {k: unit(np.cross(base[T[k][1]] - base[T[k][0]], base[T[k][2]] - base[T[k][0]])) for k in near}
mid = {k: base[T[k]].mean(0) for k in near}
edges = lambda k: [tuple(sorted((T[k][i], T[k][(i + 1) % 3]))) for i in range(3)]
at = defaultdict(list)
for k in near:
    for e in edges(k):
        at[e].append(k)

left = []
# (how sharp a fold ends the plate, in degrees, and where it begins, as a share of the finger's last joint)
for finger, sharp, root in (("thumb", 22, 0.43), ("index", 33, 0.36), ("middle", 33, 0.36), ("ring", 33, 0.36), ("pinky", 30, 0.52)):
    j1, j2, j3 = (base[H["joints"][f"{finger}_0{k}_l"]].mean(0) for k in (1, 2, 3))
    t = unit(j3 - j2)
    # (a finger at rest is a little bent: its back is the outside of the bend)
    d = unit(j2 - j1)
    d = unit(d - t * (d @ t))
    a = np.cross(t, d)
    r = base[np.unique(T)] - j3
    r = r[np.linalg.norm(r - np.outer(r @ t, t), axis=1) < 0.13]
    end = (r @ t).max()
    wide = np.abs(r[r @ t > end * 0.3] @ a).max()
    off = lambda k, s: np.linalg.norm(np.cross(mid[k] - j3 - t * end * s, d))
    up = unit(sum(nrm[k] for k in near if nrm[k] @ d > 0.5 and off(k, 0.7) < 0.03))

    def on(k):
        x = mid[k] - j3
        u, w = (x @ a) / (wide * 0.80), (x @ t - end * 0.69) / (end * 0.34)
        return nrm[k] @ up > 0.80 and x @ d > 0 and u * u + w * w < 1 and x @ t > root * end

    may = {k for k in near if on(k)}
    todo = [min(may, key=lambda k: off(k, 0.72) - 0.02 * (mid[k] @ d))]
    got = set(todo)
    while todo:
        k = todo.pop()
        for q in (q for e in edges(k) for q in at[e]):
            if q in may and q not in got and nrm[q] @ nrm[k] > np.cos(np.radians(sharp)):
                got.add(q)
                todo.append(q)
    left += got

# the right hand's are their mirror images
place = lambda p: tuple(np.round(p, 4) + 0.0)
vert = {place(base[v]): v for v in np.unique(T)}
face = {frozenset(t): k for k, t in enumerate(T)}
all_ = sorted(left + [face[frozenset(vert[place(base[v] * [-1, 1, 1])] for v in T[k])] for k in left])
runs = []
for k in all_:
    if runs and runs[-1][1] == k - 1:
        runs[-1][1] = k
    else:
        runs.append([k, k])
print(len(all_), "faces")
print(", ".join(f"({a}, {b})" for a, b in runs))
