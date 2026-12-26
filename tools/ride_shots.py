#!/usr/bin/env python3
"""Rides a train as a player does: walks up to it at a platform, boards with the button, walks to the next carriage, sits, looks out,
gets off at the next stop. ride_shots.py <checkout> <exe> <port> <outdir> <year>. Prints OK or BAD for every step."""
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
bad = 0
def check(what, ok, more=""):
    global bad
    bad += not ok; print("OK " if ok else "BAD", what, more if isinstance(more, str) else json.dumps(more)[:400], flush=True)
def ride(**q): return (call("ride_train", **q) or {}).get("aboard")
def snap(name): call("screenshot", width=1600, height=900, path=os.path.join(out, name + ".jpg"))
def press():
    call("set_input", actions=["interact"]); call("step", seconds=0.1); call("set_input"); call("step", seconds=0.1)
def feet(): return call("get_state")["player"]
try:
    t0 = time.time()
    while True:
        try: call("get_state"); break
        except Exception:
            if time.time() - t0 > 500: print("no start"); sys.exit(1)
            time.sleep(1)
    call("set_settings", time_scale=0, weather="fair", time_of_day=10.5, world_year=year)
    for i, (n, x, z, pop) in enumerate((("ashford", 0, 0, 900), ("millbrook", 2600, 700, 700))):
        call("plan_settlement", name=n, x=x, z=z, population=pop, year=year, region="western_europe", seed=i + 3, build=True, find_site=True)
    r = call("plan_railways", build=True, year=year); print("RAIL", json.dumps(r)[:900], flush=True)
    rail = list(call("get_railways", detail="full")["railways"].values())[0]; line = rail["line"]; s = rail["stations"][0]; q = s["pos"]
    i = min(range(len(line)), key=lambda i: (line[i][0] - q[0])**2 + (line[i][2] - q[2])**2)
    a, b = line[max(i - 3, 0)], line[min(i + 3, len(line) - 1)]; l = math.hypot(b[0] - a[0], b[2] - a[2]); dx, dz = (b[0] - a[0]) / l, (b[2] - a[2]) / l
    call("set_camera", x=q[0], y=q[1] + 20, z=q[2] + 1, mode="fly"); time.sleep(6)
    for k in range(200):
        tr = [t for t in call("get_railways")["trains"] if t["standing_at"] == s["name"] and t["leaves_in_s"] > 40]
        if tr: break
        call("step", seconds=2)
    print("train", tr, flush=True); c = tr[0]["pos"]
    side = 1 if (c[0] - q[0]) * -dz + (c[2] - q[2]) * dx > 0 else -1
    at = lambda u, y, v: [c[0] + dx * u - dz * v * side, q[1] + y, c[2] + dz * u + dx * v * side]
    look = lambda f, t: math.degrees(math.atan2(t[0] - f[0], -(t[2] - f[2])))
    call("step", seconds=2)
    e, t = at(-16, 2.65, 4.4), at(0, 2.2, 1.5)
    call("screenshot", width=1600, height=900, x=e[0], y=e[1], z=e[2], look_at=t, path=os.path.join(out, "a_doors.jpg"))
    f = at(-2, 1.0, 2.7); call("set_camera", x=f[0], y=f[1] + 1.7, z=f[2], yaw=look(f, at(-2, 0, 0)), pitch=0, mode="walk"); call("step", seconds=0.5)
    snap("b_prompt"); print("prompt", json.dumps(call("ui_list"))[:500], flush=True); print("beside", ride(), feet()["position"] if "position" in feet() else feet(), flush=True)
    press(); call("step", seconds=0.3); snap("c_step"); call("step", seconds=1); w = ride(); check("boards with the button", bool(w), w); snap("d_inside")
    if not w: w = ride(action="board"); check("boards by the tool", bool(w), w); call("step", seconds=1)
    call("set_camera", yaw=look(at(0, 0, 0), at(5, 0, 0))); snap("d_along"); call("set_input", forward=1); call("step", seconds=2); call("set_input"); print("walked", ride(), flush=True)
    for k in range(80):
        call("step", seconds=2); w = ride()
        if w and w["speed_kmh"] > 45: break
    check("runs", bool(w) and w["speed_kmh"] > 45, w); snap("e_aisle")
    u = (w or {}).get("along_train_m", 0); call("set_input", forward=1); call("step", seconds=9); call("set_input"); w = ride(); snap("f_walked")
    check("walks through the train", bool(w) and abs(w["along_train_m"] - u) > 1, w)
    call("set_camera", yaw=look(at(0, 0, 0), at(3, 0, 6))); check("turning the head keeps the place", bool(ride())); press(); w = ride(); check("sits", bool(w) and w["sitting"], w); call("step", seconds=0.5); snap("g_window")
    for k in range(120):
        w = ride()
        if not w or w["standing_at"]: break
        call("step", seconds=2)
    check("arrives", bool(w) and w["standing_at"] not in (None, s["name"]), w); call("step", seconds=3); snap("h_arrived")
    press(); call("step", seconds=2); check("gets off", ride() is None); snap("i_off"); call("step", seconds=3); p1 = feet(); print("feet", json.dumps(p1)[:500], flush=True)
    print("DONE", bad, "bad", flush=True)
finally:
    p.terminate()
    try: p.wait(20)
    except Exception: p.kill()
