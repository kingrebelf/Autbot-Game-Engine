#!/usr/bin/env python3
"""The railway of a scene in a running engine: where it goes, what its trains cost a frame, pictures of each station.
start_trains.py <checkout> <exe> <port> <outdir> [scene]"""
import json, math, os, subprocess, sys, time, urllib.request
d, exe, port, out = sys.argv[1], os.path.abspath(sys.argv[2]), int(sys.argv[3]), os.path.abspath(sys.argv[4])
scene = sys.argv[5] if len(sys.argv) > 5 else "scenes/showcase.json"
os.makedirs(out, exist_ok=True)
log = open(os.path.join(out, "engine.log"), "w")
p = subprocess.Popen([exe, "headless", "--no-audio", "--port", str(port), "--scene", scene, "--preset", "high", "--size", "1920x1080"], cwd=d, stdout=log, stderr=log)

def call(m, **q):
    r = urllib.request.Request(f"http://127.0.0.1:{port}/rpc", json.dumps({"method": m, "params": q}).encode(), {"content-type": "application/json"})
    v = json.loads(urllib.request.urlopen(r, timeout=900).read())
    if not v.get("ok", True): print(m, json.dumps(v)[:600], flush=True)
    return v.get("result") or {}

def shot(name, eye, look):
    call("screenshot", width=1600, height=900, x=eye[0], y=eye[1], z=eye[2], look_at=look, path=os.path.join(out, name + ".jpg"))

def cost(label):
    for _ in range(2): v = call("profile", frames=60)
    c = v.get("stages", {}).get("cpu_ms", {})
    c = dict(c) if isinstance(c, dict) else {x[0]: x[1] for x in c if isinstance(x, list)} if c and isinstance(c[0], list) else c
    print("COST", label, {k: v.get(k) for k in ("avg_ms", "median_ms", "p99_ms")}, "sim trains", c.get("sim trains") if isinstance(c, dict) else str(c)[:300], flush=True)

try:
    t0 = time.time()
    while True:
        try: call("get_state"); break
        except Exception:
            if time.time() - t0 > 500: print("no start"); sys.exit(1)
            time.sleep(1)
    print("up after", round(time.time() - t0), "s", flush=True)
    call("set_settings", weather="fair", time_of_day=10.5)
    g = call("get_railways", detail="full")
    json.dump(g, open(os.path.join(out, "rail.json"), "w"))
    if not g.get("railways"): print("NO RAILWAY", json.dumps(call("plan_railways", build=False))[:1500], flush=True); sys.exit(1)
    rail = list(g["railways"].values())[0]; line = rail["line"]
    print(json.dumps({k: v for k, v in rail.items() if k != "line"})[:2500], flush=True)
    xs, zs = [q[0] for q in line], [q[2] for q in line]
    call("make_map", kind="area", style="topo", size=max(max(xs) - min(xs), max(zs) - min(zs)) + 2500, center=[(max(xs) + min(xs)) / 2, (max(zs) + min(zs)) / 2], path=os.path.join(out, "map.png"))
    for n, s in enumerate(rail["stations"]):
        q = s["pos"]; i = min(range(len(line)), key=lambda i: (line[i][0] - q[0])**2 + (line[i][2] - q[2])**2)
        a, b = line[max(i - 3, 0)], line[min(i + 3, len(line) - 1)]; l = math.hypot(b[0] - a[0], b[2] - a[2]); dx, dz = (b[0] - a[0]) / l, (b[2] - a[2]) / l
        at = lambda u, y, v: [q[0] + dx * u - dz * v, q[1] + y, q[2] + dz * u + dx * v]
        call("set_camera", x=at(-62, 0, -17)[0], z=at(-62, 0, -17)[2], y=q[1] + 6, mode="fly"); time.sleep(10)
        with_train = without = False; t = time.time()
        while time.time() - t < 420 and not (with_train and without):
            tr = [x for x in call("get_railways")["trains"] if x["standing_at"] == s["name"] and x["leaves_in_s"] > 25]
            near = min(math.hypot(x["pos"][0] - q[0], x["pos"][2] - q[2]) for x in call("get_railways")["trains"])
            if tr and not with_train:
                with_train = True; print(n, s["name"], q, "train", json.dumps(tr[0])[:300], "clock", call("get_state").get("time_of_day"), flush=True)
                shot(f"s{n}_a", at(-62, 6, -17), at(-20, 2, 0)); shot(f"s{n}_b", at(-75, 3.2, -5.5), at(-30, 2.6, -1)); shot(f"s{n}_c", at(-20, 3.0, 5.5), at(20, 2, 1)); shot(f"s{n}_d", at(-90, 45, 110), at(0, 0, 0))
                shot(f"s{n}_a", at(-62, 6, -17), at(-20, 2, 0)); cost(f"{s['name']} with a train")
            elif near > 700 and not without and n == 0:
                without = True; shot(f"s{n}_e", at(-62, 6, -17), at(-20, 2, 0)); cost(f"{s['name']} without a train")
            if n: without = True
            time.sleep(2)
    print("DONE", flush=True)
finally:
    p.terminate()
    try: p.wait(20)
    except Exception: p.kill()
