#!/usr/bin/env python3
"""people_close.py <checkout> <autbot> <port> <out>: residents of a small town from two metres, and what the frame costs there"""
import json, math, subprocess, sys, time, urllib.request
d, exe, port, out = sys.argv[1], sys.argv[2], int(sys.argv[3]), sys.argv[4]
log = open(out + ".elog", "w")
p = subprocess.Popen([exe, "headless", "--no-audio", "--port", str(port), "--scene", "scenes/flora_test.json", "--preset", "high", "--size", "1920x1080"], cwd=d, stdout=log, stderr=log)
def call(m, a, t=900):
    r = urllib.request.Request(f"http://127.0.0.1:{port}/rpc", json.dumps({"method": m, "params": a}).encode(), {"content-type": "application/json"})
    r = json.loads(urllib.request.urlopen(r, timeout=t).read())
    if "error" in r: print(m, json.dumps(r["error"])[:300], flush=True)
    return r.get("result")
try:
    t0 = time.time()
    while True:
        try:
            if call("get_state", {}, 5): break
        except OSError: pass
        if p.poll() is not None or time.time() - t0 > 900: sys.exit("no start")
        time.sleep(1)
    call("set_settings", {"time_scale": 0, "time_of_day": 12.4, "weather": "fair", "cloud_cover": 0.1, "wetness": 0.0, "fov": 50})
    s = call("find_sites", {"radius": 900, "count": 1, "clear_radius": 60, "max_forest": 0.4})["sites"][0]
    x, z = s["x"], s["z"]
    r = call("plan_settlement", {"settlement": "town", "era": "modern", "region": "north_america", "population": 2500, "seed": 5, "x": x, "z": z, "build": True, "name": "t"})
    print("town", str(r)[:200], flush=True)
    h = call("query_terrain", {"x": x, "z": z})[0]["height"]
    call("set_camera", {"x": x, "y": h + 1.7, "z": z, "mode": "fly"})
    call("set_settings", {"time_scale": 1})
    call("wait", {"seconds": 60})
    def people():
        r = call("query_entities", {"tag": "resident", "limit": 500, "near": [x, h, z], "radius": 600})
        r = r.get("entities", r) if isinstance(r, dict) else r
        return [e for e in r if e.get("mesh", "").endswith(".glb")]
    for shot in range(3):
        q = people()
        print("bodies", len(q), flush=True)
        if not q: call("wait", {"seconds": 40}); continue
        def n(e, m=5): return sum(1 for o in q if math.dist(o["position"], e["position"]) < m)
        q.sort(key=lambda e: -n(e)); t = q[[0, 7, 15][shot] % len(q)]
        e = call("get_entity", {"id": t["id"]}); e = e.get("entity", e); a = math.radians(e["rotation"][0]); X, Y, Z = e["position"]
        cam = {"x": X + 1.7 * math.sin(a) + .3 * math.cos(a), "y": Y + 1.55, "z": Z + 1.7 * math.cos(a) - .3 * math.sin(a), "look_at": [X, Y + 1.3, Z]}
        call("set_camera", dict(cam, y=cam["y"] - 1.72, mode="fly")); call("wait", {"seconds": 25})
        e = call("get_entity", {"id": t["id"]}); e = e.get("entity", e); a = math.radians(e["rotation"][0]); X, Y, Z = e["position"]
        cam = {"x": X + 1.7 * math.sin(a) + .3 * math.cos(a), "y": Y + 1.55, "z": Z + 1.7 * math.cos(a) - .3 * math.sin(a), "look_at": [X, Y + 1.3, Z]}
        call("screenshot", dict(cam, width=1920, height=1080, path=f"{out}_{shot}.jpg")); 
        m = [o["mesh"] for o in people() if math.dist(o["position"], [cam["x"], cam["y"], cam["z"]]) < 11]
        print("near", len(m), m[:8], flush=True)
        r = call("profile", {"frames": 200, "warmup": 20, "width": 1920, "height": 1080})
        c = r["stages"]["cpu_ms"]; g = r["stages"]["gpu_ms"]
        print({k: v for k, v in r.items() if k != "stages"}, "gpu", json.dumps(g)[:700], "cpu", json.dumps({k: v for k, v in c.items() if "anim" in k or "life" in k or "cloth" in k or "pop" in k}), flush=True)
    print("DONE")
finally:
    p.terminate()
    try: p.wait(20)
    except Exception: p.kill()
