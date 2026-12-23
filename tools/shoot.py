#!/usr/bin/env python3
"""shoot.py <checkout dir> <port> <shots.json> <outdir> [scene] [k=v ...]
Starts a headless engine on GPU 2, runs the shots, writes jpgs, stops the engine.
shots.json: [{"name": "x", "size": "1920x1080", "params": {screenshot params}, "before": [["method", {params}], ...], "print": true}, ...]
Each entry runs `before` calls, then a screenshot (skipped when params is null)."""
import json, os, subprocess, sys, time, urllib.request
d, port, shots, out = os.path.expanduser(sys.argv[1]), int(sys.argv[2]), json.load(open(os.path.expanduser(sys.argv[3]))), os.path.expanduser(sys.argv[4])
rest = sys.argv[5:]
scene = next((r for r in rest if r.endswith(".json")), "scenes/flora_test.json")
sets = [r for r in rest if "=" in r]
os.makedirs(out, exist_ok=True)
env = dict(os.environ, DRI_PRIME="pci-0000_84_00_0!", MESA_VK_DEVICE_SELECT_FORCE_DEFAULT_DEVICE="1")
cmd = ["./target/release/autbot", "headless", "--no-audio", "--port", str(port), "--scene", scene, "--preset", "high", "--size", "1920x1080"]
for s in sets: cmd += ["--set", s]
log = open(os.path.join(out, "engine.log"), "w")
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
            if time.time() - t0 > 240: print("engine did not start"); sys.exit(1)
            time.sleep(1)
    print("ready", round(time.time() - t0, 1), "s")
    call("set_settings", {"time_scale": 0})
    for s in shots:
        t1 = time.time()
        for m, a in s.get("before", []):
            r = call(m, a)
            if s.get("print") or "error" in r: print(s["name"], m, json.dumps(r)[:s.get("max", 1500)])
        if s.get("params") is None: continue
        w, h = (s.get("size", "1920x1080")).split("x")
        png = os.path.join(os.path.abspath(out), s["name"] + ".jpg")
        r = call("screenshot", dict({"width": int(w), "height": int(h), "path": png}, **s["params"]))
        if "error" in r: print(s["name"], json.dumps(r)[:600])
        else: print(s["name"], round(time.time() - t1, 1), "s")
finally:
    p.terminate()
    try: p.wait(20)
    except Exception: p.kill()
