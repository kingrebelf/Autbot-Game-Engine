#!/usr/bin/env python3
"""Pictures of a railway in a running engine. train_shots.py <checkout> <exe> <port> <outdir> <year>: three towns, highways, a railway; pictures of stations and trains."""
import json, os, subprocess, sys, time, urllib.request, math
d, exe, port, out, year = sys.argv[1], os.path.abspath(sys.argv[2]), int(sys.argv[3]), os.path.abspath(sys.argv[4]), int(sys.argv[5])
os.makedirs(out, exist_ok=True)
log = open(os.path.join(out, "engine.log"), "w")
p = subprocess.Popen([exe, "headless", "--no-audio", "--port", str(port), "--scene", "scenes/flora_test.json", "--preset", "high", "--size", "1600x900"], cwd=d, stdout=log, stderr=log)
def call(m, **q):
    r = urllib.request.Request(f"http://127.0.0.1:{port}/rpc", json.dumps({"method": m, "params": q}).encode(), {"content-type": "application/json"})
    v = json.loads(urllib.request.urlopen(r, timeout=900).read())
    if not v.get("ok", True): print(m, json.dumps(v)[:600], flush=True)
    return v.get("result")
try:
    t0 = time.time()
    while True:
        try: call("get_state"); break
        except Exception:
            if time.time() - t0 > 500: print("no start"); sys.exit(1)
            time.sleep(1)
    call("set_settings", time_scale=0, weather="fair", time_of_day=10.5, world_year=year)
    for i, (n, x, z, pop) in enumerate((("ashford", 0, 0, 1500), ("millbrook", 3600, 700, 900), ("stanton", 900, 4000, 600))):
        t = time.time(); r = call("plan_settlement", name=n, x=x, z=z, population=pop, year=year, region="western_europe", seed=i + 3, build=True, find_site=True)
        print(n, bool(r), round(time.time() - t, 1), flush=True)
    t = time.time(); r = call("plan_highways", build=True, year=year); print("highways", json.dumps((r or {}).get("network"))[:300], round(time.time() - t, 1), flush=True)
    t = time.time(); r = call("plan_railways", build=True, year=year); print("RAIL", round(time.time() - t, 1), json.dumps(r, indent=1)[:6000], flush=True)
    g = call("get_railways", detail="full"); line = list(g["railways"].values())[0]["line"]
    json.dump(g, open(os.path.join(out, "rail.json"), "w"))
    st = list(g["railways"].values())[0]["stations"]
    def shot(name, eye, look, **k): call("screenshot", width=1600, height=900, x=eye[0], y=eye[1], z=eye[2], look_at=look, path=os.path.join(out, name + ".jpg"), **k)
    def heading(s):
        i = min(range(len(line)), key=lambda i: (line[i][0]-s[0])**2 + (line[i][2]-s[2])**2); a, b = line[max(i-3,0)], line[min(i+3,len(line)-1)]
        l = math.hypot(b[0]-a[0], b[2]-a[2]); return (b[0]-a[0])/l, (b[2]-a[2])/l
    def wait_train(s, most=130):
        t = time.time()
        while time.time() - t < most:
            for q in call("get_railways")["trains"]:
                if q["standing_at"] == s and q["leaves_in_s"] > 14: return q
            time.sleep(2)
    for n, s in enumerate(st[:3]):
        q = s["pos"]; dx, dz = heading(q); rx, rz = -dz, dx
        call("set_camera", x=q[0], y=q[1] + 20, z=q[2] + 1, mode="fly"); time.sleep(8)
        at = lambda u, y, v: [q[0] + dx*u + rx*v, q[1] + y, q[2] + dz*u + rz*v]
        tr = wait_train(s["name"]); print(n, s["name"], "train", tr, flush=True)
        shot(f"s{n}_a", at(-62, 6, -17), at(-20, 2, 0)); shot(f"s{n}_b", at(-75, 3.2, -5.5), at(-30, 2.6, -1)); shot(f"s{n}_c", at(-70, 30, 70), at(0, 0, 0)); shot(f"s{n}_d", at(-70, 30, -70), at(0, 0, 0)); shot(f"s{n}_t", at(-40, 1.75, -3.2), at(-46, 0.2, 0.5))
    # on the open line: is it moving, and how smoothly
    for k in range(90):
        q = [t for t in call("get_railways")["trains"] if t["standing_at"] is None and t["speed_kmh"] > 45]
        if q: break
        time.sleep(3)
    q = q[0]; call("set_camera", x=q["pos"][0], y=q["pos"][1] + 60, z=q["pos"][2], mode="fly"); time.sleep(5)
    for j in range(4):
        q = [t for t in call("get_railways")["trains"] if t["train"] == q["train"]][0]; a = q["pos"]; dx, dz = heading(a)
        print("moving", q, flush=True)
        if j == 0: shot("m0", [a[0] + dx*30 - dz*25, a[1] + 7, a[2] + dz*30 + dx*25], [a[0], a[1] + 2, a[2]])
        elif j == 1: shot("m1", [a[0] + dx*70 + dz*7.5, a[1] + 2.6, a[2] + dz*70 - dx*7.5], [a[0], a[1] + 2, a[2]])
        elif j == 2: shot("m2", [a[0] - dz*160, a[1] + 45, a[2] + dx*160], [a[0], a[1], a[2]])
        else: shot("m3", [a[0] + dx*45 - dz*8, a[1] + 5, a[2] + dz*45 + dx*8], [a[0], a[1] + 2, a[2]])
        time.sleep(4)
    e = call("query_entities", tags=["railway_train"], limit=30); print("bodies", json.dumps(e)[:700], flush=True)
    s = call("get_state"); print("cpu", json.dumps(s.get("perf", s.get("render")))[:1200], flush=True)
    call("make_map", kind="area", style="topo", size=9000, center=[1500, 2000], path=os.path.join(out, "map.png"))
finally:
    p.terminate()
    try: p.wait(20)
    except Exception: p.kill()
