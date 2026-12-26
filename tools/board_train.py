#!/usr/bin/env python3
"""Boards a train of the start world on foot. board_train.py <checkout> <exe> <port> <outdir>: when the train is there after loading, up the ramp
of the far platform, over the footbridge, the prompt, the button. Prints OK or BAD."""
import json, math, os, subprocess, sys, time, urllib.request
d, exe, port, out = sys.argv[1], os.path.abspath(sys.argv[2]), int(sys.argv[3]), os.path.abspath(sys.argv[4])
scene = sys.argv[5] if len(sys.argv) > 5 else "scenes/showcase.json"
os.makedirs(out, exist_ok=True)
log = open(os.path.join(out, "engine.log"), "w")
p_ = subprocess.Popen([exe, "headless", "--no-audio", "--port", str(port), "--scene", scene, "--preset", "high", "--size", "1920x1080"], cwd=d, stdout=log, stderr=log)

def call(m, **q):
    r = urllib.request.Request(f"http://127.0.0.1:{port}/rpc", json.dumps({"method": m, "params": q}).encode(), {"content-type": "application/json"})
    v = json.loads(urllib.request.urlopen(r, timeout=900).read())
    if not v.get("ok", True): print(m, json.dumps(v)[:600], flush=True)
    return v.get("result") or {}

def shot(name, eye, look):
    call("screenshot", width=1600, height=900, x=eye[0], y=eye[1], z=eye[2], look_at=look, path=os.path.join(out, name + ".jpg"))

bad = 0
def check(what, ok, more=""):
    global bad
    bad += not ok; print("OK " if ok else "BAD", what, json.dumps(more)[:300], flush=True)
def me(): return call("get_state")["player"]
def yaw(a, b): return math.degrees(math.atan2(b[0] - a[0], -(b[1] - a[1])))
def walk(to, most=60, stop=lambda: False):
    """Straight towards a point, until there or until stop() holds."""
    for _ in range(int(most / 0.5)):
        p = me()["position"]
        if math.hypot(to[0] - p[0], to[1] - p[2]) < 0.5 or stop(): break
        call("set_camera", yaw=yaw((p[0], p[2]), to)); call("set_input", forward=1); call("step", seconds=0.25)
    call("set_input"); return me()["position"]
prompt = lambda: "Board" in json.dumps(call("ui_list").get("train_ride", {}))
def train(s): return next((t for t in call("get_railways")["trains"] if t["standing_at"] == s and t["leaves_in_s"] > 25), None)
try:
    t0 = time.time()
    while True:
        try: call("get_state"); break
        except Exception:
            if time.time() - t0 > 600: sys.exit("no start")
            time.sleep(1)
    t0 = time.time(); call("set_settings", weather="fair", time_of_day=10.5)
    rail = list(call("get_railways", detail="full")["railways"].values())[0]; line = rail["line"]; s = rail["stations"][0]; q = s["pos"]
    i = min(range(len(line)), key=lambda i: (line[i][0] - q[0])**2 + (line[i][2] - q[2])**2); a, b = line[max(i - 3, 0)], line[min(i + 3, len(line) - 1)]
    l = math.hypot(b[0] - a[0], b[2] - a[2]); dx, dz = (b[0] - a[0]) / l, (b[2] - a[2]) / l; at = lambda u, v: (q[0] + dx * u - dz * v, q[2] + dz * u + dx * v)
    call("set_camera", x=at(-62, -17)[0], z=at(-62, -17)[1], y=q[1] + 6, mode="fly")
    while time.time() - t0 < 60:
        n = len(call("get_railways")["trains"][0]["entities"])
        if n >= 25: break
        time.sleep(0.2)
    check("the train is there", n >= 25, round(time.time() - t0, 1))
    # over the footbridge, from one platform to the other
    e = [x for x in call("query_entities", tag="architect", near=[q[0], q[1], q[2]], radius=90, limit=5000, full=True)["entities"] if (x.get("data") or {}).get("object") == "footbridge" or "footbridge" in json.dumps(x)]
    if not e: print("no bridge found", flush=True)
    else:
        e = call("get_entity", id=e[0]["id"]); c = e["position"]; y = math.radians(e["rotation"][0]); f = e["data"]["foot"]; w, h, d_ = e["data"]["kit"]["o"]["size"]
        world = lambda x, z: (c[0] + math.cos(y) * (x - f[0]) + math.sin(y) * (z - f[2]), c[2] - math.sin(y) * (x - f[0]) + math.cos(y) * (z - f[2]))
        foot, top, over, down = world(w / 2 - 1, d_ / 2 + 0.6), world(w / 2 - 1, -d_ / 2 + 1), world(1 - w / 2, -d_ / 2 + 1), world(1 - w / 2, d_ / 2 + 0.6)
        call("set_camera", x=foot[0], y=q[1] + 1.05 + 1.7, z=foot[1], mode="walk"); call("step", seconds=0.5); p0 = me()["position"]; p1 = walk(top); check("up the stairs", p1[1] > p0[1] + 5, [p0, p1])
        call("screenshot", width=1280, height=720, path=os.path.join(out, "bridge.jpg")); p2 = walk(over); p3 = walk(down); check("over and down", abs(p3[1] - p0[1]) < 0.3 and math.hypot(p3[0] - down[0], p3[2] - down[1]) < 1, [p2, p3])
    for v, name in ((-6.0, "far"), (6.0, "near")):
        for u in (-74, 74):
            x, z = at(u, v); call("set_camera", x=x, z=z, mode="walk"); call("step", seconds=0.5); p0 = me()["position"]; to = at(u * 0.75, v); p1 = walk(to); check(f"up the ramp of the {name} platform at {u}", p1[1] > q[1] + 0.8 and math.hypot(p1[0] - to[0], p1[2] - to[1]) < 1, [p0, p1])
    for _ in range(400):
        if train(s["name"]): break
        call("step", seconds=1)
    t = train(s["name"])["pos"]; v = -6.0 if math.hypot(t[0] - at(0, -2)[0], t[2] - at(0, -2)[1]) < math.hypot(t[0] - at(0, 2)[0], t[2] - at(0, 2)[1]) + 0.01 and (t[0] - q[0]) * -dz + (t[2] - q[2]) * dx < 0 else 6.0
    call("set_settings", view="third"); x, z = at(-66, v); call("set_camera", x=x, z=z, mode="walk"); p = walk(at(0, v * 0.72), stop=prompt); check("the prompt", prompt(), p)
    call("screenshot", width=1280, height=720, path=os.path.join(out, "prompt.jpg"))
    call("set_input", actions=["interact"]); call("step", seconds=0.2); call("set_input"); call("step", seconds=1.5); r = call("ride_train")["aboard"]; check("aboard", bool(r), r)
    print("DONE", bad, "bad", flush=True)
finally:
    p_.terminate()
    try: p_.wait(20)
    except Exception: p_.kill()
