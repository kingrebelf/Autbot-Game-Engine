"""Read the MakeHuman data the character generator is packed from: the base mesh, its shape targets and the clothes
(.mhclo + .obj). Used by pack_human.py. Units are MakeHuman's own (decimetres, Y up, facing +Z)."""
import os
import numpy as np


class Obj:
    """A Wavefront mesh: positions, uvs, and faces as (position, uv) corner indices with a group each."""

    def __init__(self, path):
        v, vt, faces, groups, g = [], [], [], [], ""
        for line in open(path, encoding="utf-8", errors="replace"):
            p = line.split()
            if not p:
                continue
            if p[0] == "v":
                v.append([float(x) for x in p[1:4]])
            elif p[0] == "vt":
                vt.append([float(x) for x in p[1:3]])
            elif p[0] in ("g", "o") and len(p) > 1 and p[0] == "g":
                g = p[1]
            elif p[0] == "f":
                c = []
                for q in p[1:]:
                    s = q.split("/")
                    c.append((int(s[0]) - 1, int(s[1]) - 1 if len(s) > 1 and s[1] else 0))
                faces.append(c)
                groups.append(g)
        self.v = np.array(v, np.float32)
        self.vt = np.array(vt or [[0, 0]], np.float32)
        self.faces, self.groups = faces, groups


def target(path, n):
    """A .target file as a dense (n, 3) array of offsets."""
    d = np.zeros((n, 3), np.float32)
    rows = [l.split() for l in open(path) if l.strip() and l[0] != "#"]
    if rows:
        a = np.array([[float(x) for x in r[:4]] for r in rows])
        d[a[:, 0].astype(int)] = a[:, 1:]
    return d


class Clo:
    """A garment, hair or face part fitted to the base mesh by .mhclo."""

    def __init__(self, path):
        text = open(path, encoding="utf-8", errors="replace").read()
        self.cc0 = "explicitly released as CC0" in text
        self.scale, self.delete, self.z_depth = {}, [], 50
        ref, w, off, mode = [], [], [], None
        obj = None
        for line in text.splitlines():
            p = line.split()
            if not p or p[0].startswith("#"):
                continue
            if p[0] == "verts":
                mode = "v"
            elif p[0] == "delete_verts":
                mode = "d"
            elif p[0] == "obj_file":
                obj = p[1]
            elif p[0] in ("x_scale", "y_scale", "z_scale"):
                self.scale["xyz".index(p[0][0])] = (int(p[1]), int(p[2]), float(p[3]))
            elif p[0] == "z_depth":
                self.z_depth = int(p[1])
            elif mode == "v" and (p[0][0].isdigit()):
                if len(p) >= 9:
                    ref.append([int(x) for x in p[:3]])
                    w.append([float(x) for x in p[3:6]])
                    off.append([float(x) for x in p[6:9]])
                else:
                    ref.append([int(p[0])] * 3)
                    w.append([1.0, 0.0, 0.0])
                    off.append([0.0, 0.0, 0.0])
            elif mode == "d" and (p[0][0].isdigit()):
                toks = " ".join(p).replace("-", " - ").split()
                i = 0
                while i < len(toks):
                    a = int(toks[i])
                    if i + 2 < len(toks) and toks[i + 1] == "-":
                        self.delete.extend(range(a, int(toks[i + 2]) + 1))
                        i += 3
                    else:
                        self.delete.append(a)
                        i += 1
        self.ref = np.array(ref, np.int32)
        self.w = np.array(w, np.float32)
        self.off = np.array(off, np.float32)
        self.obj = Obj(os.path.join(os.path.dirname(path), obj))

    def fit(self, base):
        """Vertex positions on a morphed base mesh."""
        s = np.ones(3, np.float32)
        for k, (a, b, d) in self.scale.items():
            s[k] = abs(base[a, k] - base[b, k]) / d
        p = (base[self.ref] * self.w[:, :, None]).sum(1)
        return p + self.off * s
