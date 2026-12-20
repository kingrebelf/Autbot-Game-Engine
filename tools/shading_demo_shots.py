#!/usr/bin/env python3
"""Before/after shots of the skin, hair and layered material models (docs/RENDERING.md). Needs an engine running
with the API on port 7791 (autbot headless --port 7791) and the models of tools/make_shading_assets.py.
Usage: python3 tools/shading_demo_shots.py <out dir> [time of day]"""
import json, math, subprocess, sys
OUT = sys.argv[1] if len(sys.argv) > 1 else "/tmp/sh"
def call(tool, params):
    r = subprocess.run(["./target/release/autbot", "call", "--port", "7791", tool, json.dumps(params)], capture_output=True, text=True)
    try:
        return json.loads(r.stdout)
    except Exception:
        print(tool, r.stdout[:300], r.stderr[:300]); return None
X, Z = 149.22, -111.54
call("set_settings", {"time_scale": 0, "time_of_day": float(sys.argv[2]) if len(sys.argv) > 2 else 15.5, "cloud_cover": 0.05, "fov": 22, "wetness": 0.0})
call("edit_terrain", {"kind": "flatten", "x": X, "z": Z, "radius": 30})
H = call("query_terrain", {"x": X, "z": Z})[0]["height"]
# a stone floor, so the light bounced up is not the lawn's green
call("spawn_entity", {"mesh": "cube", "position": [X, H - 0.45, Z], "scale": [40, 1, 40], "color": [0.42, 0.4, 0.37], "name": "floor"})
sky = call("get_sky", {})
sun = sky["sun"]
az, el = sun["azimuth_deg"], sun["elevation_deg"]
print("sun az", az, "el", el, "ground", H)
# azimuth: 0 north (-z), 90 east (+x)
sdir = (math.sin(math.radians(az)), -math.cos(math.radians(az)))
hy = H + 1.6
head = [X, hy, Z]
# head faces the anti-sun side, turned 35 degrees so an ear shows
face_yaw = (az + 180 + 35) % 360
call("spawn_entity", {"mesh": "assets/shading/head.gltf", "position": head, "rotation": [face_yaw, 0, 0], "name": "head"})
call("spawn_entity", {"mesh": "assets/shading/hair.gltf", "position": [X, hy + 0.012, Z], "rotation": [face_yaw, 0, 0], "name": "hair"})
call("spawn_entity", {"mesh": "cylinder", "position": [X, hy - 0.2, Z], "scale": [0.09, 0.2, 0.09], "color": [0.78, 0.52, 0.42], "data": {"shading": "skin"}, "name": "neck"})
call("spawn_entity", {"mesh": "cube", "position": [X, hy - 0.55, Z], "scale": [0.42, 0.5, 0.24], "rotation": [face_yaw, 0, 0], "color": [0.12, 0.2, 0.35], "data": {"shading": "cloth"}, "name": "torso"})
# props: a row to the side, across the sun's direction
px, pz = -sdir[1], sdir[0]
def at(d, y):
    return [X + px * d, H + y, Z + pz * d]
ear = at(-1.6, 1.6)
call("spawn_entity", {"mesh": "assets/shading/head.gltf", "position": ear, "rotation": [az % 360, 0, 0], "name": "head2"})
call("spawn_entity", {"mesh": "assets/shading/carpaint.gltf", "position": at(3.0, 0.5), "scale": [1.2, 1.2, 1.2], "name": "paint"})
call("spawn_entity", {"mesh": "assets/shading/cloth.gltf", "position": at(4.6, 0.02), "scale": [1.3, 1.3, 1.3], "name": "cloth"})
call("spawn_entity", {"mesh": "sphere", "position": at(6.1, 0.5), "color": [0.1, 0.25, 0.6], "data": {"shading": "clearcoat", "dirt": 0.55}, "name": "dirty"})
call("spawn_entity", {"mesh": "sphere", "position": at(7.4, 0.4), "scale": [0.8, 0.8, 0.8], "color": [0.85, 0.62, 0.3], "data": {"shading": "fur"}, "name": "fur"})
def shot(name, cam, look, w=960, h=540):
    r = call("screenshot", {"x": cam[0], "y": cam[1], "z": cam[2], "look_at": look, "width": w, "height": h, "path": f"{OUT}/{name}.png", "settle_seconds": 30})
    print(name, r and r.get("path"))
def set_models(on):
    call("set_settings", {"skin_sss": on, "hair_shading": on, "material_layers": on})
# backlit: camera on the far side from the sun, looking at the face
bd = math.radians(az + 180 + 20)
cam_b = [X + math.sin(bd) * 1.35, hy + 0.05, Z - math.cos(bd) * 1.35]
# side lit: camera 90 degrees round
sd = math.radians(az + 95)
cam_s = [X + math.sin(sd) * 1.35, hy + 0.05, Z - math.cos(sd) * 1.35]
# props: from the anti-sun-ish side, a little above
mid = at(5.2, 0.4)
cd = math.radians(az + 35)
cam_p = [mid[0] + math.sin(cd) * 7.5, H + 2.2, mid[2] - math.cos(cd) * 7.5]
ed = math.radians(az + 180)
cam_e = [ear[0] + math.sin(ed) * 0.9, ear[1] + 0.0, ear[2] - math.cos(ed) * 0.9]
for on in (False, True):
    set_models(on)
    tag = "after" if on else "before"
    shot(f"ear_backlit_{tag}", cam_e, ear)
    shot(f"bust_backlit_{tag}", cam_b, head)
    shot(f"bust_sidelit_{tag}", cam_s, head)
    call("set_settings", {"fov": 40})
    shot(f"props_{tag}", cam_p, mid)
    call("set_settings", {"fov": 22})
# wet: the dirt turns to mud, the cloth loses its sheen
call("set_settings", {"wetness": 1.0, "fov": 40})
shot("props_wet_after", cam_p, mid)
