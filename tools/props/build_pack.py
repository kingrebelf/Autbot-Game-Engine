#!/usr/bin/env python3
"""Make the light prop models that towns and rooms are dressed with (assets/props) from the prop library.

    python3 tools/props/build_pack.py [--library DIR] [--out assets/props] [--size 512] [--only id,id] [--force]
    python3 tools/props/build_pack.py --news          list finished library props the catalogue does not use yet

rules/architect/props.json and props_indoor.json say which props are used. Each one becomes a single .glb: node transforms baked in, front
towards -z, foot at y = 0, one primitive per material, textures shrunk to --size pixels and stored as JPEG. The index
(assets/props/index.json) holds sizes, solid boxes and what each model was made from; a model is only made again when
its source or its entry changed. The library is only ever read. Needs Python 3.9+ and Pillow."""
import argparse, base64, hashlib, io, json, math, os, re, struct, sys, urllib.parse
from PIL import Image, ImageEnhance

HERE = os.path.dirname(os.path.abspath(__file__))
RULES = os.path.join(HERE, "..", "..", "rules", "architect")
VERSION = 2
COMP = {5120: ("b", 1), 5121: ("B", 1), 5122: ("h", 2), 5123: ("H", 2), 5125: ("I", 4), 5126: ("f", 4)}
WIDTH = {"SCALAR": 1, "VEC2": 2, "VEC3": 3, "VEC4": 4, "MAT4": 16}
# what an entry may say that does not change its model
ABOUT = ("years", "regions", "kind", "body")
IDENTITY = [1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1]


def read_glb(path):
    b = open(path, "rb").read()
    if b[:4] != b"glTF":
        raise ValueError("not a .glb file")
    at, js, body = 12, None, b""
    while at + 8 <= len(b):
        n, kind = struct.unpack_from("<II", b, at)
        chunk = b[at + 8:at + 8 + n]
        if kind == 0x4E4F534A:
            js = json.loads(chunk)
        elif kind == 0x004E4942:
            body = chunk
        at += 8 + n
    return js, body


def accessor(js, body, i):
    a = js["accessors"][i]
    if "sparse" in a or "bufferView" not in a:
        raise ValueError("sparse accessors are not supported")
    v = js["bufferViews"][a["bufferView"]]
    if "EXT_meshopt_compression" in v.get("extensions", {}):
        raise ValueError("compressed buffers are not supported")
    fmt, size = COMP[a["componentType"]]
    w = WIDTH[a["type"]]
    step = v.get("byteStride") or size * w
    at = v.get("byteOffset", 0) + a.get("byteOffset", 0)
    rows = [struct.unpack_from("<%d%s" % (w, fmt), body, at + k * step) for k in range(a["count"])]
    if a.get("normalized") and fmt != "f":
        top = {"b": 127.0, "B": 255.0, "h": 32767.0, "H": 65535.0}[fmt]
        rows = [tuple(max(-1.0, x / top) for x in r) for r in rows]
    return rows


def mul(a, b):
    """a * b, column-major as glTF writes them"""
    return [sum(a[k * 4 + r] * b[c * 4 + k] for k in range(4)) for c in range(4) for r in range(4)]


def local(n):
    if "matrix" in n:
        return n["matrix"]
    x, y, z, w = n.get("rotation", [0, 0, 0, 1])
    s, t = n.get("scale", [1, 1, 1]), n.get("translation", [0, 0, 0])
    r = [1 - 2 * (y * y + z * z), 2 * (x * y + z * w), 2 * (x * z - y * w), 2 * (x * y - z * w), 1 - 2 * (x * x + z * z), 2 * (y * z + x * w), 2 * (x * z + y * w), 2 * (y * z - x * w), 1 - 2 * (x * x + y * y)]
    return [r[0] * s[0], r[1] * s[0], r[2] * s[0], 0, r[3] * s[1], r[4] * s[1], r[5] * s[1], 0, r[6] * s[2], r[7] * s[2], r[8] * s[2], 0, t[0], t[1], t[2], 1]


def turned(yaw, tip=0):
    """Turned by `yaw` degrees about the vertical, after being tipped by `tip` degrees over its back."""
    a, b = math.radians(yaw), math.radians(tip)
    c, s, d, t = math.cos(a), math.sin(a), math.cos(b), math.sin(b)
    return mul([c, 0, -s, 0, 0, 1, 0, 0, s, 0, c, 0, 0, 0, 0, 1], [1, 0, 0, 0, 0, d, -t, 0, 0, t, d, 0, 0, 0, 0, 1])


def rolled(deg):
    """Laid on its side: turned by `deg` degrees about the axis from front to back."""
    c, s = math.cos(math.radians(deg)), math.sin(math.radians(deg))
    return [c, s, 0, 0, -s, c, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1]


def catalogue():
    """The props of the streets and those of the rooms, in one list."""
    cat, rooms = (json.load(open(os.path.join(RULES, f), encoding="utf-8")) for f in ("props.json", "props_indoor.json"))
    return dict(cat, props=cat["props"] + rooms["props"])


def cofactor(m):
    """Matrix for normals (the inverse transpose up to a positive or negative scale), and the sign of the determinant."""
    a, b, c, d, e, f, g, h, i = m[0], m[4], m[8], m[1], m[5], m[9], m[2], m[6], m[10]
    co = [e * i - f * h, f * g - d * i, d * h - e * g, c * h - b * i, a * i - c * g, b * g - a * h, b * f - c * e, c * d - a * f, a * e - b * d]
    det = a * co[0] + b * co[1] + c * co[2]
    s = -1.0 if det < 0 else 1.0
    return [x * s for x in co], det < 0


def is_glass(mat):
    x = mat.get("extensions", {})
    return x.get("KHR_materials_transmission", {}).get("transmissionFactor", 0) > 0.05


class Pack:
    """One prop being put together."""

    def __init__(self, item, size, library):
        self.item, self.size, self.library, self.path = item, size, os.path.realpath(library), ""
        self.groups, self.materials, self.images, self.pictures = {}, [], [], {}

    def raw(self, js, body, tex):
        img = js["images"][js["textures"][tex]["source"]]
        if "bufferView" in img:
            v = js["bufferViews"][img["bufferView"]]
            return body[v.get("byteOffset", 0):v.get("byteOffset", 0) + v["byteLength"]]
        if img["uri"].startswith("data:"):
            return base64.b64decode(img["uri"].split(",", 1)[1])
        file = os.path.realpath(os.path.join(os.path.dirname(os.path.realpath(self.path)), urllib.parse.unquote(img["uri"])))
        if not file.startswith(self.library + os.sep):
            raise ValueError("a texture lies outside the library")
        return open(file, "rb").read()

    def picture(self, js, body, tex, kind, metal=None):
        """A texture shrunk and stored again; the same picture is stored once. `metal`: the texture that says where
        there is bare metal, which the entry's `metal` darkens (new iron in the library is nearly white,
        and the engine lets every full metal shine alike, so `material` lowers the metalness too)."""
        raw = self.raw(js, body, tex)
        key = hashlib.sha1(raw).hexdigest() + kind
        if key not in self.pictures:
            im = Image.open(io.BytesIO(raw))
            cut = kind == "cut" and im.mode in ("RGBA", "LA", "P")
            im = im.convert("RGBA" if cut else "RGB")
            m = max(im.size)
            if m > self.size:
                im = im.resize([max(1, round(s * self.size / m)) for s in im.size], Image.LANCZOS)
            if max(hi for _, hi in im.getextrema()[:3]) == 0 and kind == "emissive":
                self.pictures[key] = None
                return None
            if "fade" in self.item and kind == "color":
                im = ImageEnhance.Color(im).enhance(self.item["fade"])
            dark = self.item.get("metal")
            if dark and kind == "color" and metal is not None:
                where = Image.open(io.BytesIO(self.raw(js, body, metal))).convert("RGB").getchannel("B").resize(im.size)
                im = Image.composite(im.point(lambda x: round(x * dark)), im, where)
            out = io.BytesIO()
            if cut:
                im.save(out, "PNG")
            else:
                im.save(out, "JPEG", quality=92 if kind == "normal" else 86, subsampling=0)
            self.images.append((out.getvalue(), "image/png" if cut else "image/jpeg"))
            self.pictures[key] = len(self.images) - 1
        return self.pictures[key]

    def material(self, js, body, i):
        src = js["materials"][i] if i is not None else {}
        if "skin" in self.item:  # (some light models of the library lost their textures: take them from the full one)
            js, body = read_glb(os.path.join(self.library, self.item["skin"]))
            src = next(m for m in js["materials"] if m.get("name") == src.get("name"))
        elif src.get("pbrMetallicRoughness", {}).get("baseColorFactor", [])[:3] == [0.800000011920929] * 3 and "baseColorTexture" not in src["pbrMetallicRoughness"]:
            raise ValueError("the model has no textures (name one that has them as `skin`)")
        glass = is_glass(src)
        p = src.get("pbrMetallicRoughness", {})
        out = {"name": "prop%d" % len(self.materials), "pbrMetallicRoughness": {"metallicFactor": p.get("metallicFactor", 1.0) * self.item.get("metal", 1.0), "roughnessFactor": p.get("roughnessFactor", 1.0)}}
        q = out["pbrMetallicRoughness"]
        color = list(p.get("baseColorFactor", [1, 1, 1, 1]))
        mode = src.get("alphaMode", "OPAQUE")
        if glass:
            color[3], mode = min(color[3], 0.45), "BLEND"
        q["baseColorFactor"] = color

        def tex(info, kind):
            if not info or info.get("texCoord", 0) != 0:
                return None
            k = self.picture(js, body, info["index"], kind, p.get("metallicRoughnessTexture", {}).get("index"))
            return None if k is None else {"index": k}

        t = tex(p.get("baseColorTexture"), "cut" if mode != "OPAQUE" and not glass else "color")
        if t:
            q["baseColorTexture"] = t
        t = tex(p.get("metallicRoughnessTexture"), "data")
        if t:
            q["metallicRoughnessTexture"] = t
        t = tex(src.get("occlusionTexture"), "data")
        if t:
            out["occlusionTexture"] = t
        t = tex(src.get("normalTexture"), "normal")
        if t:
            out["normalTexture"] = dict(t, scale=src["normalTexture"].get("scale", 1.0))
        glow = [x * self.item.get("glow", 1.0) for x in src.get("emissiveFactor", [0, 0, 0])]
        if max(glow) > 0:
            t = tex(src.get("emissiveTexture"), "emissive")
            if t:
                out["emissiveTexture"] = t
            if t or "emissiveTexture" not in src:
                out["emissiveFactor"] = [min(1.0, x) for x in glow]
        if mode != "OPAQUE":
            out["alphaMode"] = mode
            if mode == "MASK":
                out["alphaCutoff"] = src.get("alphaCutoff", 0.5)
        same = next((k for k, m in enumerate(self.materials) if dict(m, name="") == dict(out, name="")), None)
        if same is not None:
            return same
        self.materials.append(out)
        return len(self.materials) - 1

    def dress(self, js, atlas):
        """Give materials without textures those that lie beside the model."""
        first = len(js.setdefault("textures", []))
        for k, kind in enumerate(("albedo", "orm", "normal")):
            file = os.path.relpath(os.path.realpath("%s_%s.jpg" % (atlas, kind)), os.path.dirname(os.path.realpath(self.path)))
            js.setdefault("images", []).append({"uri": urllib.parse.quote(file)})
            js["textures"].append({"source": len(js["images"]) - 1})
        for m in js.get("materials", []):
            if "baseColorTexture" not in m.get("pbrMetallicRoughness", {}):
                m["pbrMetallicRoughness"] = {"baseColorTexture": {"index": first}, "metallicRoughnessTexture": {"index": first + 1}}
                m["normalTexture"] = {"index": first + 2}

    def add(self, path, part):
        self.path = path
        js, body = read_glb(path)
        if "atlas" in self.item:
            self.dress(js, os.path.join(self.library, self.item["atlas"]))
        mats = {}
        at = part.get("at", [0, 0, 0])
        base = mul(turned(self.item.get("turn", 0), self.item.get("tip", 0)), [1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0, at[0], at[1], at[2], 1])
        base = mul(mul(base, turned(part.get("turn", 0), part.get("tip", 0))), rolled(part.get("roll", 0)))
        nodes = js.get("nodes", [])
        roots = js["scenes"][js.get("scene", 0)]["nodes"] if js.get("scenes") else range(len(nodes))
        todo = [(n, base) for n in roots]
        while todo:
            i, m = todo.pop()
            n = nodes[i]
            if n.get("name") in part.get("hide", []):
                continue
            m = mul(m, local(n))
            todo += [(k, m) for k in n.get("children", [])]
            if "mesh" not in n:
                continue
            nm, flip = cofactor(m)
            for q in js["meshes"][n["mesh"]]["primitives"]:
                if q.get("mode", 4) != 4:
                    continue
                mi = q.get("material")
                if mi is None and js.get("materials"):
                    continue  # (a hull for bumping into, not meant to be seen)
                if mi is not None and is_glass(js["materials"][mi]) and not self.item.get("keep_glass"):
                    continue
                if mi not in mats:
                    mats[mi] = self.material(js, body, mi)
                g = self.groups.setdefault(mats[mi], ([], [], [], []))
                pos = accessor(js, body, q["attributes"]["POSITION"])
                nor = accessor(js, body, q["attributes"]["NORMAL"]) if "NORMAL" in q["attributes"] else [(0, 1, 0)] * len(pos)
                uv = accessor(js, body, q["attributes"]["TEXCOORD_0"]) if "TEXCOORD_0" in q["attributes"] else [(0, 0)] * len(pos)
                idx = [r[0] for r in accessor(js, body, q["indices"])] if "indices" in q else list(range(len(pos)))
                first = len(g[0])
                for p in pos:
                    g[0].append([m[0] * p[0] + m[4] * p[1] + m[8] * p[2] + m[12], m[1] * p[0] + m[5] * p[1] + m[9] * p[2] + m[13], m[2] * p[0] + m[6] * p[1] + m[10] * p[2] + m[14]])
                for v in nor:
                    w = [nm[0] * v[0] + nm[1] * v[1] + nm[2] * v[2], nm[3] * v[0] + nm[4] * v[1] + nm[5] * v[2], nm[6] * v[0] + nm[7] * v[1] + nm[8] * v[2]]
                    l = math.sqrt(sum(x * x for x in w)) or 1.0
                    g[1].append([x / l for x in w])
                g[2].extend(uv)
                for k in range(0, len(idx) - 2, 3):
                    a, b, d = idx[k:k + 3]
                    g[3].extend((first + a, first + (d if flip else b), first + (b if flip else d)))

    def finish(self):
        """Foot at y = 0 and the middle over the origin (pivot "origin" keeps the model's own); the file and its box."""
        pts = [p for g in self.groups.values() for p in g[0]]
        if not pts:
            raise ValueError("no triangles")
        lo, hi = [min(p[k] for p in pts) for k in range(3)], [max(p[k] for p in pts) for k in range(3)]
        own = self.item.get("pivot") == "origin"
        move = [0 if own else -(lo[0] + hi[0]) / 2, -self.item.get("base", lo[1]), 0 if own else -(lo[2] + hi[2]) / 2]
        half = [max(abs(lo[k] + move[k]), abs(hi[k] + move[k])) for k in range(3)]
        top = hi[1] + move[1]
        out, views, acc, prims = bytearray(), [], [], []

        def view(b, target=None):
            while len(out) % 4:
                out.append(0)
            views.append(dict({"buffer": 0, "byteOffset": len(out), "byteLength": len(b)}, **({"target": target} if target else {})))
            out.extend(b)
            return len(views) - 1

        def put(rows, kind, extra={}):
            flat = [x for r in rows for x in r]
            acc.append(dict({"bufferView": view(struct.pack("<%df" % len(flat), *flat), 34962), "componentType": 5126, "count": len(rows), "type": kind}, **extra))
            return len(acc) - 1

        tris = 0
        for mi, (pos, nor, uv, idx) in self.groups.items():
            pos = [[p[k] + move[k] for k in range(3)] for p in pos]
            box = {"min": [min(p[k] for p in pos) for k in range(3)], "max": [max(p[k] for p in pos) for k in range(3)]}
            attr = {"POSITION": put(pos, "VEC3", box), "NORMAL": put(nor, "VEC3"), "TEXCOORD_0": put(uv, "VEC2")}
            acc.append({"bufferView": view(struct.pack("<%dI" % len(idx), *idx), 34963), "componentType": 5125, "count": len(idx), "type": "SCALAR"})
            prims.append({"attributes": attr, "indices": len(acc) - 1, "material": mi})
            tris += len(idx) // 3
        js = {"asset": {"version": "2.0", "generator": "Autbot prop pack"}, "scene": 0, "scenes": [{"nodes": [0]}], "nodes": [{"mesh": 0, "name": self.item["id"]}], "meshes": [{"primitives": prims}], "materials": self.materials}
        if self.images:
            js["images"] = [{"bufferView": view(b), "mimeType": m} for b, m in self.images]
            js["textures"] = [{"source": k} for k in range(len(self.images))]
        js.update(accessors=acc, bufferViews=views, buffers=[{"byteLength": len(out)}])
        text = json.dumps(js, separators=(",", ":")).encode()
        text += b" " * (-len(text) % 4)
        out.extend(b"\0" * (-len(out) % 4))
        glb = struct.pack("<4sII", b"glTF", 2, 28 + len(text) + len(out)) + struct.pack("<II", len(text), 0x4E4F534A) + text + struct.pack("<II", len(out), 0x004E4942) + bytes(out)
        return glb, [round(half[0] * 2, 4), round(top, 4), round(half[2] * 2, 4)], tris


def finished(root, cat):
    """Folders of the Prop Library whose status says they are built."""
    done = {}
    for f in cat["library"]["status_files"]:
        for r in json.load(open(os.path.join(root, f), encoding="utf-8")):
            done["Prop Library/" + r["folder"]] = str(r.get("status", "")).lower().startswith("built")
    return done


def folder_of(done, path):
    return next((f for f in done if path.startswith(f + "/")), None)


def news(root, cat):
    """Finished things of the library that no entry uses and nobody has looked at yet (tools/props/seen.json)."""
    done, seen_file = finished(root, cat), os.path.join(HERE, "seen.json")
    seen = set(json.load(open(seen_file))) if os.path.exists(seen_file) else set()
    used = {folder_of(done, x["file"]) for p in cat["props"] if "file" in p for x in [p] + p.get("parts", [])}
    top = {d for d in os.listdir(root) if os.path.isdir(os.path.join(root, d))}
    fresh = sorted({f for f, ok in done.items() if ok} - used - seen) + sorted(top - {"Prop Library"} - seen)
    print("\n".join(fresh) or "nothing new")


def main():
    cat = catalogue()
    a = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    a.add_argument("--library", default=cat["library"]["root"])
    a.add_argument("--out", default=os.path.join(HERE, "..", "..", "assets", "props"))
    a.add_argument("--size", type=int, default=512)
    a.add_argument("--only", default="")
    a.add_argument("--force", action="store_true")
    a.add_argument("--news", action="store_true")
    a = a.parse_args()
    if a.news:
        return news(a.library, cat)
    os.makedirs(a.out, exist_ok=True)
    index_file = os.path.join(a.out, "index.json")
    old = json.load(open(index_file)) if os.path.exists(index_file) else {}
    old = {p["id"]: p for p in old.get("props", [])}
    done, out, failed = finished(a.library, cat), [], 0
    only = set(filter(None, a.only.split(",")))
    for item in cat["props"]:
        pid, was = item["id"], old.get(item["id"])
        if only and pid not in only:
            out += [was] if was else []
            continue
        if "item" in item:  # a piece of the engine's own
            continue
        if "same_as" in item:
            twin = next((p for p in out if p["id"] == item["same_as"]), None)
            if twin:
                out.append(dict(twin, id=pid))
            continue
        parts = [{"file": item["file"]}] + item.get("parts", [])
        side = item.get("texture", a.size)
        try:
            if not re.fullmatch(r"[a-z0-9_]+", pid):
                raise ValueError("an id is made of a-z, 0-9 and _")
            home = folder_of(done, item["file"])
            if home and not done[home]:
                raise ValueError("the library says it is not finished")
            st = [os.stat(os.path.join(a.library, p["file"])) for p in parts]
            made_from = hashlib.sha1(json.dumps([VERSION, side, {k: v for k, v in item.items() if k not in ABOUT}, [(s.st_size, int(s.st_mtime)) for s in st]], sort_keys=True).encode()).hexdigest()
            if was and was.get("made_from") == made_from and os.path.exists(os.path.join(a.out, was["file"])) and not a.force:
                out.append(was)
                continue
            pack = Pack(item, side, a.library)
            for p in parts:
                pack.add(os.path.join(a.library, p["file"]), p)
            glb, size, tris = pack.finish()
            tmp = os.path.join(a.out, pid + ".tmp")
            open(tmp, "wb").write(glb)
            os.replace(tmp, os.path.join(a.out, pid + ".glb"))
            out.append({"id": pid, "file": pid + ".glb", "size": size, "triangles": tris, "bytes": len(glb), "made_from": made_from})
            print("made %-24s %6d triangles %5d KB  %s m" % (pid, tris, len(glb) // 1024, " x ".join("%.2f" % s for s in size)), flush=True)
        except Exception as e:  # one bad prop must not stop the others; what was made before stays in use
            failed += 1
            print("left out %s: %s" % (pid, e), file=sys.stderr)
            out += [was] if was else []
    tmp = index_file + ".tmp"
    json.dump({"version": VERSION, "props": out}, open(tmp, "w"), indent=1)
    os.replace(tmp, index_file)
    keep = {p["file"] for p in out} | {"index.json"}
    if not only:
        for f in os.listdir(a.out):
            if f.endswith(".glb") and f not in keep:
                os.remove(os.path.join(a.out, f))
    print("%d props, %.1f MB, %d left out" % (len(out), sum(os.path.getsize(os.path.join(a.out, f)) for f in keep) / 1e6, failed))


if __name__ == "__main__":
    main()
