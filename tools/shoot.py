#!/usr/bin/env python3
"""shoot.py <checkout dir> <port> <shots.json> <outdir> [scene] [k=v ...]
Starts a headless engine, runs the shots, writes jpgs, stops the engine.
shots.json: [{"name": "x", "size": "1920x1080", "params": {screenshot params}, "before": [["method", {params}], ...], "print": true}, ...]
Each entry runs `before` calls, then a screenshot (skipped when params is null). Extras of an entry:
"summer": true    clear weather, and the season that is summer in this hemisphere
"fov": 20         a narrower lens (degrees; 75 without it)
"above": 70       camera that many metres over the ground at x, z (the screenshot's own `alt` needs lat/lon)
"aim": [x, z, 1]  look at the point 1 m over the ground there
"woods": 400      first move x, z to the densest woods within that many metres (or "edge": the rim of the woods)"""
import json, os, subprocess, sys, time, urllib.request
d, port, shots, out = os.path.expanduser(sys.argv[1]), int(sys.argv[2]), json.load(open(os.path.expanduser(sys.argv[3]))), os.path.expanduser(sys.argv[4])
rest = sys.argv[5:]
scene = next((r for r in rest if r.endswith(".json")), "scenes/flora_test.json")
sets = [r for r in rest if "=" in r]
os.makedirs(out, exist_ok=True)
env = dict(os.environ)  # (on the Max server start it through ~/gpu-run.sh, which picks a free card)
cmd = ["./target/release/autbot", "headless", "--no-audio", "--port", str(port), "--scene", scene, "--preset", os.environ.get("PRESET", "high"), "--size", "1920x1080"]
for s in sets: cmd += ["--set", s]
log = open(os.path.join(out, "engine.log"), "w")
cmd[0] = os.environ.get("AUTBOT_BIN", cmd[0])
p = subprocess.Popen(cmd, cwd=d, env=env, stdout=log, stderr=log)
def call(m, params, timeout=280):
    r = urllib.request.Request(f"http://127.0.0.1:{port}/rpc", json.dumps({"method": m, "params": params}).encode(), {"content-type": "application/json"})
    return json.loads(urllib.request.urlopen(r, timeout=timeout).read())
try:
    t0 = time.time()
    while True:
        if p.poll() is not None: print("engine exited", p.returncode); sys.exit(1)
        try: call("get_state", {}, 5); break
        except Exception:
            if time.time() - t0 > 600: print("engine did not start"); sys.exit(1)
            time.sleep(1)
    print("ready", round(time.time() - t0, 1), "s")
    call("set_settings", {"time_scale": 0})
    def ground(pts): return call("query_terrain", {"points": pts})["result"]
    woods, fov = {}, None
    for s in shots:
        t1 = time.time()
        for m, a in s.get("before", []):
            r = call(m, a)
            if s.get("print") or "error" in r: print(s["name"], m, json.dumps(r)[:s.get("max", 1500)])
        if s.get("params") is None: continue
        if s.get("fov") != fov:
            fov = s.get("fov"); call("set_settings", {"fov": fov or 75})
        a = dict(s["params"])
        if s.get("summer"):
            q = ground([[a.get("x", 0), a.get("z", 0)]])[0]
            call("set_settings", {"weather": "fair", "season_auto": False, "season": 3 if q["lat"] < 0 else 1, "snow_cover": 0, "snow": 0})
        for kind in ("woods", "edge"):
            if s.get(kind):
                r = s[kind]; key = (kind, a.get("x", 0), a.get("z", 0), r, s.get("place"))
                if key not in woods:
                    pts = [[a.get("x", 0) + r * i / 12, a.get("z", 0) + r * j / 12] for i in range(-12, 13) for j in range(-12, 13)]
                    q = ground(pts); d = {(k // 25, k % 25): v["forest_density"] for k, v in enumerate(q)}
                    want = 1.0 if kind == "woods" else 0.35
                    def score(k):
                        i, j = k // 25, k % 25
                        nb = [d[(i + di, j + dj)] for di in (-1, 0, 1) for dj in (-1, 0, 1) if (i + di, j + dj) in d]
                        return -abs(sum(nb) / len(nb) - want) - 0.004 * q[k]["slope_deg"] - (5 if q[k]["underwater"] else 0)
                    woods[key] = pts[max(range(len(pts)), key=score)]
                a["x"], a["z"] = woods[key]
        if s.get("above"):
            a["y"] = ground([[a.get("x", 0), a.get("z", 0)]])[0]["height"] + s["above"]
        if s.get("aim"):
            x, z, up = s["aim"]
            a["look_at"] = [x, ground([[x, z]])[0]["height"] + up, z]
        w, h = (s.get("size", "1920x1080")).split("x")
        png = os.path.join(os.path.abspath(out), s["name"] + ".jpg")
        r = call("screenshot", dict({"width": int(w), "height": int(h), "path": png}, **a))
        if "error" in r: print(s["name"], json.dumps(r)[:600])
        else: print(s["name"], round(time.time() - t1, 1), "s")
finally:
    p.terminate()
    try: p.wait(20)
    except Exception: p.kill()
