#!/usr/bin/env python3
"""The fixed views that every build is judged by against real photographs (docs/REALISM.md).

  judge.py shoot <autbot executable> <out dir> [--group start,city] [--only name,name] [--size 1920x1080]
                 [--preset high] [--set key=value] [--with command] [--cwd checkout]
      Starts the engine once per group of views (they share a scene), takes every view, writes <view>.jpg,
      sheet.jpg and run.json, and stops the engine. Views already in <out dir> are kept: run it again to go on
      after a stop, or pass --again.
  judge.py compare <old dir> <new dir> <out dir>
      Puts old and new beside each other, view by view, with a photograph from --photos <dir>/<view>.jpg if there
      is one, and says how much each view changed.
  judge.py list
      The views, and what each one is there to show.

The views are in views.json. Reference photographs stay out of the repository."""
import argparse, atexit, json, math, os, signal, socket, subprocess, sys, time, urllib.request

HERE = os.path.dirname(os.path.abspath(__file__))


def load():
    return json.load(open(os.path.join(HERE, "views.json"), encoding="utf-8"))


def wait_for_port(port, seconds=60):
    """The engine of the group before may still hold the port for a moment; another program's engine keeps it."""
    end = time.time() + seconds
    while True:
        with socket.socket() as s:
            s.settimeout(1)
            if s.connect_ex(("127.0.0.1", port)) != 0:
                return
        if time.time() > end:
            sys.exit(f"port {port} is in use by another program, pass another one with --port")
        time.sleep(1)


class Engine:
    """A headless engine of our own, spoken to over HTTP."""

    def __init__(self, exe, scene, port, size, a, out):
        cmd = [os.path.abspath(exe), "headless", "--no-audio", "--port", str(port), "--scene", scene,
               "--preset", a.preset, "--size", size]
        for s in a.set:
            cmd += ["--set", s]
        if a.run_with:
            cmd = [os.path.expanduser(a.run_with)] + cmd
        self.url = f"http://127.0.0.1:{port}/rpc"
        wait_for_port(port)
        self.log = open(os.path.join(out, "engine.log"), "a", encoding="utf-8")
        # its own process group, so that a wrapper and the engine it started end together
        self.p = subprocess.Popen(cmd, cwd=a.cwd, stdout=self.log, stderr=self.log, start_new_session=True)
        atexit.register(self.stop)  # also when this script is stopped while the engine still loads
        while True:
            if self.p.poll() is not None:
                sys.exit(f"the engine stopped while starting, see {out}/engine.log")
            try:
                self.call("get_state", {}, 5)
                return
            except OSError:
                time.sleep(2)

    def call(self, method, params, timeout=600):
        r = urllib.request.Request(self.url, json.dumps({"method": method, "params": params}).encode(),
                                   {"content-type": "application/json"})
        d = json.loads(urllib.request.urlopen(r, timeout=timeout).read())
        if "error" in d:
            raise RuntimeError(f"{method}: {json.dumps(d['error'])[:400]}")
        return d.get("result")

    def stop(self):
        if self.p.poll() is None:
            if os.name == "posix":
                os.killpg(self.p.pid, 15)
            else:
                self.p.terminate()
            try:
                self.p.wait(30)
            except subprocess.TimeoutExpired:
                self.p.kill()


def shoot(a):
    book = load()
    os.makedirs(a.out, exist_ok=True)
    only = set(a.only.split(",")) if a.only else None
    run_file = os.path.join(a.out, "run.json")
    run = json.load(open(run_file)) if os.path.exists(run_file) else {"views": {}}
    run.update(exe=os.path.abspath(a.exe), preset=a.preset, size=a.size)
    w, h = (int(v) for v in a.size.split("x"))
    for name, g in book["groups"].items():
        if a.group and name not in a.group.split(","):
            continue
        views = [v for v in book["views"] if v["group"] == name and (not only or v["name"] in only)
                 and (a.again or not os.path.exists(os.path.join(a.out, v["name"] + ".jpg")))]
        if not views:
            continue
        scene = os.path.abspath(os.path.join(a.out, name + ".scene.json"))
        s = json.load(open(os.path.join(a.cwd, g["scene"]), encoding="utf-8"))
        s["build"] = s.get("build", []) + g.get("build", [])
        json.dump(s, open(scene, "w"))
        t0 = time.time()
        e = Engine(a.exe, scene, a.port, a.size, a, a.out)
        print(f"{name}: ready after {time.time() - t0:.0f} s", flush=True)
        try:
            e.call("set_settings", {"time_scale": 0})
            now = {}
            for v in views:
                t1 = time.time()
                try:
                    crowd = one(e, book, v, now, os.path.abspath(os.path.join(a.out, v["name"] + ".jpg")), w, h)
                    run["views"][v["name"]] = {"seconds": round(time.time() - t1, 1), **crowd}
                except (RuntimeError, OSError, LookupError) as x:
                    run["views"][v["name"]] = {"error": repr(x)[:300]}
                print(v["name"], run["views"][v["name"]], flush=True)
                json.dump(run, open(run_file, "w"), indent=1)
                if e.p.poll() is not None:
                    print("the engine stopped", flush=True)
                    break
        finally:
            e.stop()
    sheet([(v["name"], os.path.join(a.out, v["name"] + ".jpg")) for v in book["views"]], os.path.join(a.out, "sheet.jpg"))


def one(e, book, v, now, path, w, h):
    """One view: its light and weather, who and what stands before the camera, a moment of life, the picture."""
    light = dict(book["light"][v["light"]])
    settings = {"fov": 50, "season_auto": False, "season": 1, "snow": 0, "snow_cover": 0, **light, **v.get("settings", {})}
    if settings != now:
        e.call("set_settings", settings)
        now.clear()
        now.update(settings)
    undo = []
    cam = camera(e, v, undo)
    cam["time_of_day"] = light["time_of_day"]
    shot = lambda size, to, settle: e.call("screenshot", dict(cam, width=size[0], height=size[1], path=to, settle_seconds=settle))
    warm = path + ".warm.jpg"
    crowd = {}
    try:
        shot((320, 180), warm, 60)
        if v.get("stand"):
            e.call("traffic_stop", {})  # drivers run into what stands in the road; these views come after all other streets
        for s in v.get("stand", []):
            stand(e, cam, s, undo)
        if v.get("live"):
            # People and cars come and get their bodies while time runs; the first picture after that shows some
            # people in their rest pose, so it is thrown away.
            e.call("set_settings", {"time_scale": 1})
            # A jump of the clock empties the streets; they fill again in about 20 s of the world's time.
            seen = []
            for i in range(40):
                e.call("step", {"seconds": 1.5})
                p = e.call("population_info", {})
                cars = e.call("traffic_state", {}).get("counts", {}).get("total") or 0
                seen.append((p.get("entities") or 0) + cars)
                if i >= 14 and not p.get("bodies", {}).get("making") and seen[-1] <= seen[-4] * 1.03:
                    break
            crowd = {"steps": len(seen), "entities": p.get("entities"), "cars": cars}
            cam.pop("time_of_day")  # setting the clock back that minute would send everyone away again
            shot((320, 180), warm, 20)
            e.call("step", {"seconds": 1})
            e.call("set_settings", {"time_scale": 0})
        elif v.get("stand"):
            e.call("step", {"seconds": 1})  # cars settle on their springs, people take up their pose
        shot((w, h), path, 60)
    finally:
        if os.path.exists(warm):
            os.remove(warm)
        for m, p in undo:
            e.call(m, p)
    return crowd


def height(e, x, z):
    return e.call("query_terrain", {"points": [[x, z]]})[0]["height"]


def camera(e, v, undo):
    """Where the view is taken from: a fixed point, a road, an avenue, a row of shops, the thick of a wood, or the corner of a room."""
    yaw, pitch = v.get("yaw", 0), v.get("pitch", 0)
    if "inside" in v:
        return room(e, v, undo)
    if "road" in v:
        at = min(e.call("get_highways", v["road"])["roads"], key=lambda r: r["distance_m"])["at"]
        (x, y, z), yaw = at["pos"], at["heading_deg"]
        return {"x": x, "y": y + v.get("up", 1.65), "z": z, "yaw": yaw, "pitch": pitch}
    if "shops" in v:
        return shops(e, v)
    if "avenue" in v:
        return avenue(e, v)
    if "woods" in v:
        cx, cz, r = v["woods"]
        pts = [[cx + r * i / 8, cz + r * j / 8] for i in range(-8, 9) for j in range(-8, 9)]
        land = {(k // 17, k % 17): q for k, q in enumerate(e.call("query_terrain", {"points": pts}))}

        def thick(k):  # wooded all round, level and dry
            near = [land[n]["forest_density"] for n in ((k[0] + a, k[1] + b) for a in (-1, 0, 1) for b in (-1, 0, 1)) if n in land]
            wrong = land[k]["underwater"] or land[k]["biome"] != v.get("biome", land[k]["biome"])
            return sum(near) / 9 - 0.01 * land[k]["slope_deg"] - (9 if wrong else 0)

        k = max(land, key=thick)
        x, z = pts[k[0] * 17 + k[1]]
    else:
        x, z = v["at"]
    y = v["y"] if "y" in v else height(e, x, z) + v.get("up", 1.65)
    if "aim" in v:
        ax, az, up = v["aim"]
        return {"x": x, "y": y, "z": z, "look_at": [ax, height(e, ax, az) + up, az]}
    return {"x": x, "y": y, "z": z, "yaw": yaw, "pitch": pitch}


def avenue(e, v):
    """In the middle of the wide street with the longest straight view near a point, looking along it."""
    cx, cz, reach = v["avenue"]
    small = {"x": cx, "z": cz, "y": height(e, cx, cz) + 1.65, "width": 320, "height": 180, "settle_seconds": 60}
    for _ in range(20):  # the lanes are made a moment after the last building stands
        net = e.call("road_network_info", {"list": True})
        if net.get("roads"):
            break
        e.call("screenshot", small)
        e.call("step", {"seconds": 1})
    at = {j["id"]: j["pos"] for j in net["junctions"]}
    ways = {}
    for r in net["roads"]:
        if min(r["lanes"]) < 2 or r["a"] not in at or r["b"] not in at:
            continue
        for a, b in ((r["a"], r["b"]), (r["b"], r["a"])):
            dx, dz = at[b][0] - at[a][0], at[b][1] - at[a][1]
            d = math.hypot(dx, dz)
            if d > 60 and r["length"] < d * 1.02:
                ways.setdefault(a, []).append((b, dx / d, dz / d, d))

    def ahead(w):  # metres until the street bends or ends, a kilometre at most
        b, dx, dz, far = w
        while far < 1000:
            on = [q for q in ways.get(b, []) if q[1] * dx + q[2] * dz > 0.998]
            if not on:
                break
            b, far = on[0][0], far + on[0][3]
        return min(far, 1000)

    near = [(a, w) for a, ws in ways.items() for w in ws if math.dist(at[a], (cx, cz)) < reach]
    if not near:
        raise RuntimeError(f"no avenue within {reach} m of {cx}, {cz}")
    # Of equally long views the one looking south, as the light is set for it, then the nearest.
    a, (_, dx, dz, _) = max(near, key=lambda n: ahead(n[1]) + 200 * n[1][2] - 0.5 * math.dist(at[n[0]], (cx, cz)))
    far = v.get("from", 35)  # metres from the junction
    x, z = at[a][0] + dx * far, at[a][1] + dz * far
    lane = e.call("road_network_info", {"near": [x, z]})  # a bridge stands above the ground
    y = lane["start"][1] + (lane["end"][1] - lane["start"][1]) * lane["s"] / lane["length"]
    yaw = (math.degrees(math.atan2(dx, -dz)) + v.get("turn", 0)) % 360
    if "side" in v:  # metres to the right of the middle: on the pavement
        x, z = x - dz * v["side"], z + dx * v["side"]
        y = height(e, x, z)
    return {"x": x, "y": max(y, height(e, x, z)) + 1.65, "z": z, "yaw": yaw, "pitch": v.get("pitch", 0)}


def shops(e, v):
    """Across the street from the longest row of shop names near a point: a city's plan moves whenever its land or its rules do."""
    cx, cz, reach = v["shops"]
    small = {"x": cx, "z": cz, "y": height(e, cx, cz) + 1.65, "width": 320, "height": 180, "settle_seconds": 60}
    e.call("screenshot", small)  # signs far from the camera are not loaded
    signs = []
    for q in e.call("query_entities", {"limit": 5000, "full": True, "name_contains": "arch:sign"})["entities"]:
        s = q["data"]["kit"]["sign"]
        x, _, z = q["position"]
        # Signs that stand out from the wall and the building's own small name do not count.
        if not s.get("blade") and s["h"] >= 0.5 and math.dist((x, z), (cx, cz)) < reach:
            a = math.radians(q["rotation"][0])
            signs.append((x, z, math.sin(a), math.cos(a)))
    if not signs:
        raise RuntimeError(f"no shop names within {reach} m of {cx}, {cz}")
    rows = [[q for q in signs if q[2] * s[2] + q[3] * s[3] > 0.99 and math.dist(q[:2], s[:2]) < 18] for s in signs]
    row = min(rows, key=lambda r: (-len(r), math.dist(r[0][:2], (cx, cz))))
    x, z = (sum(q[i] for q in row) / len(row) for i in (0, 1))
    _, _, dx, dz = row[0]
    ex, ez = x + dx * 13 + dz * 4, z + dz * 13 - dx * 4  # a little to the side, as a passer-by sees it
    return {"x": ex, "y": height(e, ex, ez) + 1.65, "z": ez, "yaw": math.degrees(math.atan2(x - ex, ez - z)) % 360, "pitch": v.get("pitch", 0)}


def room(e, v, undo):
    """Builds one furnished building and stands in a corner of a room of it, looking at the far corner."""
    p = dict(v["inside"]["building"], build=True, roof=True, nav=True, name="judge", seed=1, max_entities=20000)
    r = e.call("plan_building", p)
    undo.append(("delete_entities", {"filter": {"tag": "building:judge"}}))
    floor = r["nav"]["buildings"][0]["floors"][0]
    kinds = v["inside"]["rooms"]
    size = lambda q: abs((q["rect"][2] - q["rect"][0]) * (q["rect"][3] - q["rect"][1]))
    fit = [q for k in kinds for q in floor["rooms"] if k in q["kind"]]
    if not fit:
        raise RuntimeError(f"no room like {kinds}, only {sorted({q['kind'] for q in floor['rooms']})}")
    q = max((q for q in fit if q["kind"] == fit[0]["kind"]), key=size)
    x0, z0, x1, z1 = q["rect"]
    x0, x1, z0, z1 = min(x0, x1), max(x0, x1), min(z0, z1), max(z0, z1)
    y = floor["elevation"]
    a, b = x0 + 0.5, x1 - 0.5
    c, d = z0 + 0.5, z1 - 0.5
    x, z, tx, tz = [(a, c, b, d), (b, c, a, d), (b, d, a, c), (a, d, b, c)][v["inside"].get("corner", 0)]
    return {"x": x, "y": y + 1.6, "z": z, "look_at": [tx, y + 1.0, tz]}


def stand(e, cam, s, undo):
    """Puts a person, a car or a ball of some material `ahead` and `right` of the camera, turned `turn` degrees from where it looks."""
    a = math.radians(cam["yaw"])
    x = cam["x"] + math.sin(a) * s["ahead"] + math.cos(a) * s["right"]
    z = cam["z"] - math.cos(a) * s["ahead"] + math.sin(a) * s["right"]
    yaw = (cam["yaw"] + s["turn"]) % 360
    if "person" in s:
        # A model faces +Z and an entity's yaw turns it the other way round than a compass heading.
        r = e.call("create_character", dict(s["person"], detail="hero", spawn={"position": [x, 0, z], "yaw": (180 - yaw) % 360, "animation": "idle"}))
        i = r["entity"]
        undo.append(("delete_entity", {"id": i["id"] if isinstance(i, dict) else i}))
    elif "ball" in s:  # a ball of a material: its colour, and the entity data that says what it is made of
        r = e.call("spawn_entity", {"mesh": "sphere", "position": [x, s["size"] / 2, z], "scale": [s["size"]] * 3, "snap_to_ground": True, "color": s["ball"], "data": s.get("data", {}), "stream": False})
        undo.append(("delete_entity", {"id": r["id"]}))
    else:
        r = e.call("vehicle_spawn", {"model": "procedural", "config": s["car"], "position": [x, z], "yaw": yaw, "paint": s["paint"]})
        undo.append(("vehicle_remove", {"id": r["id"]}))


def label(im, text):
    from PIL import ImageDraw
    d = ImageDraw.Draw(im)
    d.rectangle((0, 0, 9 + 7 * len(text), 16), fill=(0, 0, 0))
    d.text((4, 3), text, fill=(255, 255, 255))
    return im


def sheet(items, path, cols=4, w=640):
    from PIL import Image
    items = [(n, p) for n, p in items if os.path.exists(p)]
    if not items:
        return
    h = w * 9 // 16
    s = Image.new("RGB", (w * cols, h * -(-len(items) // cols)))
    for i, (n, p) in enumerate(items):
        s.paste(label(Image.open(p).convert("RGB").resize((w, h)), n), (i % cols * w, i // cols * h))
    s.save(path, quality=88)


def compare(a):
    from PIL import Image, ImageChops, ImageStat
    os.makedirs(a.out, exist_ok=True)
    rows = []
    for v in load()["views"]:
        n = v["name"]
        pair = [os.path.join(d, n + ".jpg") for d in (a.old, a.new)]
        if not all(os.path.exists(p) for p in pair):
            continue
        ims = [Image.open(p).convert("RGB") for p in pair]
        ims[0] = ims[0].resize(ims[1].size)
        rms = ImageStat.Stat(ImageChops.difference(*ims)).rms
        rows.append((sum(rms) / 3, n))
        names = ["old", "new"]
        photo = os.path.join(a.photos or "", n + ".jpg")
        if a.photos and os.path.exists(photo):
            ims.append(Image.open(photo).convert("RGB"))
            names.append("photograph")
        h = 720
        ims = [label(i.resize((i.width * h // i.height, h)), t) for i, t in zip(ims, names)]
        s = Image.new("RGB", (sum(i.width for i in ims), h))
        x = 0
        for i in ims:
            s.paste(i, (x, 0))
            x += i.width
        s.save(os.path.join(a.out, n + ".jpg"), quality=90)
    for r, n in sorted(rows, reverse=True):
        print(f"{r:6.1f}  {n}")


def main():
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    sub = p.add_subparsers(dest="cmd", required=True)
    s = sub.add_parser("shoot")
    s.add_argument("exe")
    s.add_argument("out")
    s.add_argument("--group")
    s.add_argument("--only")
    s.add_argument("--size", default="1920x1080")
    s.add_argument("--preset", default="high")
    s.add_argument("--set", action="append", default=[])
    s.add_argument("--with", dest="run_with", help="command to run the engine through, e.g. a queue for a shared GPU")
    s.add_argument("--port", type=int, default=7962)
    s.add_argument("--cwd", default=os.path.dirname(os.path.dirname(HERE)))
    s.add_argument("--again", action="store_true")
    c = sub.add_parser("compare")
    for k in ("old", "new", "out"):
        c.add_argument(k)
    c.add_argument("--photos")
    sub.add_parser("list")
    a = p.parse_args()
    if a.cmd == "shoot":
        for s in ("SIGTERM", "SIGHUP"):
            if hasattr(signal, s):
                signal.signal(getattr(signal, s), lambda *_: sys.exit("stopped"))
        shoot(a)
    elif a.cmd == "compare":
        compare(a)
    else:
        for v in load()["views"]:
            print(f"{v['name']:21} {v['light']:10} {v['shows']}")


if __name__ == "__main__":
    main()
