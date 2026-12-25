#!/usr/bin/env python3
"""Close pictures of generated people, always the same people in the same light, to compare two builds.

    ~/gpu-run.sh python3 tools/people_shots.py <checkout> <port> <outdir> [views=face,body] [who=lena,marcus] [k=v ...]

Starts a headless engine (on the test server gpu-run.sh picks the graphics card; scene scenes/flora_test.json), stands the people on a stone floor
and writes one jpg per person and view, then stops the engine. Views: face, profile, back, half, body, hands, lineup
(everybody), walk (four moments of a step), talk (four moments of talking). A person is a preset, s7 (any seed: a stranger of the crowd) or a profile file. `clip=idle_talk` changes what they play,
`time=15.5` the hour (three-quarter sun by default), `detail=standard`, `bin=<file>` another program, `set.<setting>=v` a
setting. AUTBOT_SHADER_DIR=<folder> tries shaders without a build. The last line gives the frame's GPU time."""
import json, math, os, subprocess, sys, time, urllib.error, urllib.request

WHO = {
    "ruth": {"preset": "ruth"}, "marcus": {"preset": "marcus"}, "lena": {"preset": "lena"}, "hector": {"preset": "hector"},
    "amara": {"preset": "amara"}, "kenji": {"preset": "kenji"}, "maya": {"preset": "maya"}, "walter": {"preset": "walter"},
    "officer": {"preset": "officer"},
}
# distance (m), height of the camera and of what it looks at (shares of the person's height), field of view, turn, size
VIEWS = {
    "face": (0.95, 0.94, 0.925, 22, 18, (1080, 1080)), "eyes": (0.7, 0.94, 0.94, 11, 12, (1280, 640)),
    "profile": (0.95, 0.94, 0.925, 24, 85, (1080, 1080)), "back": (1.0, 0.95, 0.91, 26, 160, (1080, 1080)),
    "half": (2.0, 0.85, 0.76, 28, 25, (1080, 1350)), "body": (4.2, 0.62, 0.50, 28, 25, (1080, 1620)),
    "hands": (1.2, 0.55, 0.47, 28, 40, (1280, 960)), "rear": (4.2, 0.62, 0.50, 28, 200, (1080, 1620)),
}


def main():
    a = [x for x in sys.argv[1:] if "=" not in x]
    kv = dict(x.split("=", 1) for x in sys.argv[1:] if "=" in x)
    d, port, out = os.path.expanduser(a[0]), int(a[1]), os.path.abspath(os.path.expanduser(a[2]))
    views = kv.get("views", "face,body").split(",")
    who = kv.get("who", "lena,marcus,ruth,kenji").split(",")
    if who == ["all"]:
        who = list(WHO)
    os.makedirs(out, exist_ok=True)
    env = dict(os.environ)
    cmd = [os.path.expanduser(kv.get("bin", "./target/release/autbot")), "headless", "--no-audio", "--port", str(port), "--scene", "scenes/flora_test.json", "--preset", "high", "--size", "1920x1080"]
    try:
        urllib.request.urlopen(f"http://127.0.0.1:{port}/", timeout=2)
        sys.exit(f"port {port} is taken: another engine's people would be in the pictures")
    except urllib.error.HTTPError:
        sys.exit(f"port {port} is taken: another engine's people would be in the pictures")
    except OSError:
        pass
    log = open(os.path.join(out, "engine.log"), "w")
    p = subprocess.Popen(cmd, cwd=d, env=env, stdout=log, stderr=log)

    def call(m, params, timeout=280):
        r = urllib.request.Request(f"http://127.0.0.1:{port}/rpc", json.dumps({"method": m, "params": params}).encode(), {"content-type": "application/json"})
        r = json.loads(urllib.request.urlopen(r, timeout=timeout).read())
        if "error" in r:
            print(m, json.dumps(r["error"])[:400])
        return r.get("result")

    try:
        t0 = time.time()
        while True:
            if p.poll() is not None:
                sys.exit(f"engine exited {p.returncode}")
            try:
                if call("get_state", {}, 5):
                    break
            except OSError:
                pass
            if time.time() - t0 > 900:
                sys.exit("engine did not start")
            time.sleep(1)
        call("set_settings", dict({"time_scale": 0, "time_of_day": float(kv.get("time", 10)), "weather": "fair", "cloud_cover": 0.1, "wetness": 0.0}, **{k[4:]: float(v) for k, v in kv.items() if k.startswith("set.")}))
        site = call("find_sites", {"radius": 400, "count": 1, "clear_radius": 25, "max_forest": 0.3})["sites"][0]
        x0, z0 = site["x"], site["z"]
        call("edit_terrain", {"kind": "flatten", "x": x0, "z": z0, "radius": 30})
        h = call("query_terrain", {"x": x0, "z": z0})[0]["height"]
        call("spawn_entity", {"mesh": "cube", "position": [x0, h - 0.45, z0], "scale": [60, 1, 30], "color": [0.36, 0.35, 0.33], "name": "floor"})
        h += 0.05
        sun = call("get_sky", {})["sun"]["azimuth_deg"]
        # everybody faces 40 degrees off the sun, so that one side of the face is modelled by the light
        yaw = float(kv.get("yaw", (180 - sun + 40) % 360))
        f = (math.sin(math.radians(yaw)), math.cos(math.radians(yaw)))
        side = (f[1], -f[0])
        people = []
        for i, w in enumerate(who):
            at = [x0 + side[0] * (i - (len(who) - 1) / 2) * 1.6, h, z0 + side[1] * (i - (len(who) - 1) / 2) * 1.6]
            prof = dict(WHO.get(w) or ({"seed": int(w[1:])} if w[0] == "s" and w[1:].isdigit() else json.loads(open(w).read())), detail=kv.get("detail", "standard"))
            r = call("create_character", dict({k: prof.pop(k) for k in ("preset", "seed") if k in prof}, profile=prof, name=os.path.basename(w).split(".")[0], spawn={"position": at, "snap_to_ground": False, "animation": kv.get("clip", "idle")}))
            if not r:
                continue
            e = r["entity"] if isinstance(r["entity"], int) else r["entity"]["id"]
            call("update_entity", {"id": e, "rotation": [yaw, 0, 0]})
            people.append((os.path.basename(w).split(".")[0], e, at, r["profile"]["height"]))
        call("wait", {"seconds": float(kv.get("wait", 3))})

        def shot(name, at, tall, view, size=None):
            dist, up, look, fov, turn, sz = view
            t = math.radians(yaw + turn)
            call("set_settings", {"fov": fov})
            w, hh = size or sz
            t1 = time.time()
            call("screenshot", {"x": at[0] + math.sin(t) * dist, "y": at[1] + tall * up, "z": at[2] + math.cos(t) * dist, "look_at": [at[0], at[1] + tall * look, at[2]], "width": w, "height": hh, "path": os.path.join(out, name + ".jpg")})
            print(name, round(time.time() - t1, 1), "s", flush=True)

        # (the first picture after a start shows people without a pose)
        if people:
            shot("_first", people[0][2], people[0][3], VIEWS["half"], (640, 360))
        for v in views:
            if v == "lineup":
                shot("lineup", [x0, h, z0], 1.75, (1.45 * len(people) + 3, 0.7, 0.5, 38, 0, (2400, 900)))
                continue
            for name, e, at, tall in people:
                if v in ("walk", "talk"):
                    clip = kv.get("clip", "walk" if v == "walk" else "idle_talk")
                    call("play_animation", {"id": e, "clip": clip})
                    call("wait", {"seconds": 1.0})
                    for k in range(4):
                        shot(f"{name}_{v}{k}", at, tall, (4.2, 0.62, 0.5, 28, 80, (720, 1080)) if v == "walk" else VIEWS["face"])
                        call("step", {"seconds": 0.27})
                else:
                    shot(f"{name}_{v}", at, tall, VIEWS[v])
        s = call("get_state", {})
        print("gpu", json.dumps((s.get("render") or {}).get("gpu_ms", s.get("render", {})))[:300])
    finally:
        p.terminate()
        try:
            p.wait(20)
        except subprocess.TimeoutExpired:
            p.kill()


main()
