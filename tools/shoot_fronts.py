#!/usr/bin/env python3
"""fronts.py <binary> <workdir> <port> <outdir> [only,names] [k=v ...]: pictures of building fronts in the towns of the start scene."""
import json, math, os, subprocess, sys, time, urllib.request
binp, wd, port, out = sys.argv[1], sys.argv[2], int(sys.argv[3]), sys.argv[4]
only = [a for a in sys.argv[5:] if '=' not in a]; only = only[0].split(',') if only else []
os.makedirs(out, exist_ok=True)
cmd = [binp, "headless", "--no-audio", "--port", str(port), "--scene", "scenes/showcase.json", "--preset", "high", "--size", "1600x900"]
for s in [a for a in sys.argv[5:] if '=' in a]: cmd += ["--set", s]
log = open(out + "/engine.log", "w")
p = subprocess.Popen(cmd, cwd=wd, stdout=log, stderr=log)
def call(m, params, timeout=280):
    r = urllib.request.Request(f"http://127.0.0.1:{port}/rpc", json.dumps({"method": m, "params": params}).encode(), {"content-type": "application/json"})
    j = json.loads(urllib.request.urlopen(r, timeout=timeout).read())
    if "error" in j: raise RuntimeError(f"{m}: {j['error']}")
    return j["result"]
try:
    t0 = time.time()
    while True:
        if p.poll() is not None: print("engine exited", p.returncode); sys.exit(1)
        try: call("get_state", {}, 5); break
        except Exception:
            if time.time() - t0 > 400: print("engine did not start"); sys.exit(1)
            time.sleep(1)
    print("ready", round(time.time() - t0, 1), flush=True)
    call("set_settings", {"time_scale": 0, "weather": "fair", "season_auto": False, "season": 1})
    if not only or any(o.startswith(("modern", "city_shop")) for o in only):
        call("plan_settlement", {"name": "modern_town", "x": 5200, "z": -3000, "find_site": True, "seed": 11, "build": True, "era": "modern", "region": "western_europe", "settlement": "town", "wealth": "middle", "population": 5000})
    # name, plan, categories/buildings wanted, which one, distance, side metres, eye height, pitch, hour
    V = [
        ("medieval", "medieval_village", None, 3, 11, 5, 1.7, 8, 10.5),
        ("industrial", "industrial_town", None, 6, 10, 5, 1.7, 8, 10.5),
        ("industrial_close", "industrial_town", None, 6, 4, 2, 1.6, 5, 10.5),
        ("industrial_shop", "industrial_town", "shop", 1, 9, 4, 1.7, 6, 10.5),
        ("roman", "roman_town", None, 5, 11, 5, 1.7, 8, 10.5),
        ("desert", "desert_town", None, 5, 11, 5, 1.7, 8, 10.5),
        ("suburb", "american_suburb", None, 4, 13, 6, 1.7, 5, 10.5),
        ("suburb_close", "american_suburb", None, 4, 5, 2, 1.6, 5, 10.5),
        ("city", "future_city", None, 5, 16, 8, 1.7, 12, 10.5),
        ("japan", "japanese_village", None, 3, 10, 5, 1.7, 6, 10.5),
        ("modern", "modern_town", None, 2, 13, 6, 1.7, 7, 10.5),
        ("modern_close", "modern_town", None, 2, 4, 2, 1.6, 5, 10.5),
        ("city_shop", "modern_town", "shop", 2, 9, 4, 1.7, 6, 10.5),
    ]
    plans = {q["name"]: q for q in []}
    for name, plan, want, k, dist, side, eye, pitch, hour in V:
        if only and name not in only: continue
        try:
            if plan not in plans:
                plans[plan] = call("get_plan", {"name": plan})
            q = plans[plan]; q = q.get("plan", q)
            bs = [b for b in q["buildings"] if (want is None and b.get("category") == "residential") or (want and want in b.get("building", ""))]
            b = bs[k % len(bs)]
            c = b["centre"]; half = [v / 2 for v in b["size"]]; ang = math.radians(b["angle_deg"])
            # local (x, z) to world as geom.rs Obb::to_world
            ax = (math.cos(ang), -math.sin(ang)); az = (math.sin(ang), math.cos(ang))
            def w(x, z): return (c[0] + ax[0]*x + az[0]*z, c[1] + ax[1]*x + az[1]*z)
            e = w(side, -half[1] - dist); t = w(0, -half[1])
            yaw = math.degrees(math.atan2(t[0]-e[0], -(t[1]-e[1])))
            call("set_settings", {"time_of_day": hour})
            r = call("screenshot", {"x": e[0], "z": e[1], "y": max(call("query_terrain", {"points": [[e[0], e[1]]]})[0]["height"], b["floor_y"] - 1.2) + eye, "yaw": yaw, "pitch": pitch, "settle_seconds": 60, "path": f"{out}/{name}.jpg"})
            print(name, b.get("building"), b.get("wall_material"), b.get("roof_material"), [round(v,1) for v in e], round(yaw), flush=True)
        except Exception as ex: print(name, "FAILED", repr(ex)[:300], flush=True)
    print(json.dumps(call("get_state", {}).get("render", {}))[:400])
finally:
    p.terminate()
    try: p.wait(20)
    except Exception: p.kill()
