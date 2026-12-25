#!/usr/bin/env python3
"""What a crowd costs: 400 animated people in a street at 1440p, seen from its end.

    TIMING=1 ~/gpu-run.sh python3 tools/people_street.py <checkout> <autbot> <port> <out.jpg>

Prints the frame and its stages four times (median ms of 200 frames)."""
import json, math, os, random, subprocess, sys, time, urllib.request
d, exe, port, out = sys.argv[1], sys.argv[2], int(sys.argv[3]), sys.argv[4]
log = open(out + ".log", "w")
p = subprocess.Popen([exe, "headless", "--no-audio", "--port", str(port), "--scene", "scenes/flora_test.json", "--preset", "high", "--size", "2560x1440"], cwd=d, stdout=log, stderr=log)
def call(m, a, t=600):
    r = urllib.request.Request(f"http://127.0.0.1:{port}/rpc", json.dumps({"method": m, "params": a}).encode(), {"content-type": "application/json"})
    r = json.loads(urllib.request.urlopen(r, timeout=t).read())
    if "error" in r: print(m, json.dumps(r["error"])[:300])
    return r.get("result")
try:
    t0 = time.time()
    while True:
        try:
            if call("get_state", {}, 5): break
        except OSError: pass
        if p.poll() is not None or time.time() - t0 > 900: sys.exit("no start")
        time.sleep(1)
    call("set_settings", {"time_scale": 0, "time_of_day": 10, "weather": "fair", "cloud_cover": 0.1, "wetness": 0.0, "fov": 60})
    s = call("find_sites", {"radius": 400, "count": 1, "clear_radius": 25, "max_forest": 0.3})["sites"][0]
    x, z = s["x"], s["z"]
    call("edit_terrain", {"kind": "flatten", "x": x, "z": z, "radius": 90})
    h = call("query_terrain", {"x": x, "z": z})[0]["height"]
    random.seed(1); paths = []; vs = []
    for k in range(48):
        r = call("create_character", {"seed": k, "profile": {"detail": "crowd"}}); paths.append(r["path"]); vs.append((r.get("stats") or {}).get("vertices", 0))
    print("vertices", sum(vs) / 48, max(vs))
    call("batch", {"calls": [{"method": "spawn_entity", "params": {"mesh": paths[i % 48], "color": [1, 1, 1], "position": [x + random.uniform(-6, 6), h, z + 70 - 150 * i / 400], "rotation": [random.uniform(0, 360), 0, 0], "animation": random.choice(["walk", "walk", "idle", "idle_talk"])}} for i in range(400)]})
    cam = {"x": x, "y": h + 1.7, "z": z + 73, "look_at": [x, h + 1.2, z + 40]}
    call("screenshot", dict(cam, width=1920, height=1080, path=out)); call("set_camera", dict(cam, mode="fly")); call("wait", {"seconds": 4})
    for _ in range(4):
        r = call("profile", {"frames": 200, "warmup": 20, "width": 2560, "height": 1440})
        g, c = r["stages"]["gpu_ms"], r["stages"]["cpu_ms"]
        print(r["median_ms"], "gpu", json.dumps(g)[:900], "cpu", json.dumps({k: v for k, v in c.items() if "anim" in k or "life" in k or "cloth" in k}), flush=True)
finally:
    p.terminate()
    try: p.wait(20)
    except Exception: p.kill()
