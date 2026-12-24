#!/usr/bin/env python3
"""End-to-end check of the agent interface.

Calls every tool with valid and invalid arguments over both transports:

    python tests/agent_smoke.py http  --port 7804      (engine already running)
    python tests/agent_smoke.py mcp   --port 7804      (starts `autbot mcp --headless`)

Exits non-zero if anything fails. Uses only the Python standard library.
"""
import argparse, base64, json, os, subprocess, sys, urllib.request, urllib.error

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
EXE = os.path.join(ROOT, "target", "release", "autbot.exe" if os.name == "nt" else "autbot")
OUT = "screenshots/smoke"

SCRIPT = "fn update(dt) { let p = get_pos(ID); set_pos(ID, p[0], p[1] + dt * 0.1, p[2]); }"

# (tool, valid arguments, [invalid argument sets]). "$ID" is replaced by the id of
# an entity spawned at the start. Order matters: later calls use earlier state.
CASES = [
    ("describe_engine", {}, [{"bogus": 1}]),
    ("describe_tool", {"name": "screenshot"}, [{}, {"name": "no_such_tool"}, {"name": 5}]),
    ("get_state", {}, [{"x": 1}]),
    ("command", {"line": "help"}, [{}, {"line": 7}]),
    ("set_camera", {"x": 40, "z": -30, "yaw": 20, "pitch": -5, "mode": "fly"},
        [{"mode": "swim"}, {"x": "left"}, {"pitch": 500}, {"look_at": [1, 2]}]),
    ("screenshot", {"width": 640, "height": 360, "hud": True, "path": OUT + "/shot.png", "settle_seconds": 30},
        [{"width": 1}, {"path": "\\\\server\\share\\x.png"}, {"path": OUT + "/x.exe"}, {"hud": "yes"}, {"width": 640.5}]),
    ("multi_view", {"target": [40, 82, -30], "distance": 30, "views": ["north", "top"], "width": 320, "height": 200, "dir": OUT},
        [{"views": ["sideways"]}, {"entity": 999999}, {"distance": -5}]),
    ("camera_path", {"keyframes": [{"position": [40, 90, -30], "yaw": 0}, {"position": [60, 95, -50], "yaw": 40}],
                     "frames": 3, "width": 320, "height": 200, "dir": OUT, "prefix": "path"},
        [{}, {"keyframes": []}, {"keyframes": [{"position": [1, 2, 3]}], "frames": 100000}]),
    ("query_terrain", {"x": 40, "z": -30}, [{"x": "a"}, {"points": "none"}]),
    ("query_terrain", {"points": [[0, 0], [100, 100]]}, []),
    ("raycast", {"origin": [40, 200, -30], "direction": [0, -1, 0]},
        [{"origin": [1, 2]}, {"direction": [0, 0, 0], "origin": [0, 0, 0]}, {"max_distance": -1}]),
    ("raycast", {"yaw": 0, "pitch": -30}, []),
    ("find_sites", {"x": 40, "z": -30, "radius": 400, "count": 3, "max_slope_deg": 12},
        [{"count": 0}, {"radius": "big"}]),
    ("census", {"radius": 100}, [{"radius": "far"}]),
    ("edit_terrain", {"kind": "flatten", "x": 60, "z": -60, "radius": 12},
        [{}, {"kind": "dig", "x": 0, "z": 0}, {"kind": "raise", "x": 0}, {"kind": "raise", "x": 0, "z": 0, "radius": -4}]),
    ("undo_terrain", {}, [{"n": 1}]),
    ("spawn_entity", {"mesh": "cube", "position": [42, 1, -32], "snap_to_ground": True, "name": "smoke_extra",
                      "tags": ["smoke"], "color": [1, 0.2, 0.2], "script": SCRIPT, "data": {"hp": 3}},
        [{}, {"mesh": 5}, {"mesh": "cube", "position": [1, 2]}, {"mesh": "cube", "colour": [1, 1, 1]},
         {"mesh": "no_such_mesh.glb"}, {"mesh": "cube", "tags": "smoke"}]),
    ("update_entity", {"id": "$ID", "scale": [2, 2, 2], "emissive": 1.5}, [{}, {"id": 999999}, {"id": "$ID", "scale": "big"}, {"id": 1.5}]),
    ("get_entity", {"id": "$ID"}, [{}, {"id": 999999}, {"id": "one"}]),
    ("list_entities", {"tag": "smoke"}, [{"tag": 3}]),
    ("query_entities", {"tag": "smoke", "near": [42, 80, -32], "radius": 500, "full": True, "limit": 10},
        [{"limit": -1}, {"near": [1]}, {"mesh_type": "cube"}]),
    ("update_entities", {"filter": {"tag": "smoke"}, "translate": [0, 0.5, 0], "set": {"color": [0.2, 1, 0.2]}},
        [{}, {"filter": {}}, {"filter": {"tag": "smoke"}, "set": {"scale": "huge"}}, {"filter": {"tagg": "smoke"}}]),
    ("batch", {"calls": [{"method": "spawn_entity", "params": {"mesh": "sphere", "position": [44, 1, -32], "snap_to_ground": True, "tags": ["smoke", "batch"]}},
                         {"method": "get_state"}]},
        [{}, {"calls": "x"}]),
    ("delete_entities", {"filter": {"tag": "batch"}}, [{}, {"filter": {}}]),
    ("run_script", {"source": "let a = 2 + 3; log(`smoke ${a}`); a"}, [{}, {"source": "let x = ;"}, {"source": 4}]),
    ("set_script", {"name": "smoke_global", "source": "fn update(dt) { }"}, [{}, {"name": "bad", "source": "fn update(dt) { let = }"}]),
    ("lint_script", {"source": "fn update(dt) { set_pos(ID, 1.0, 2.0, 3.0); }", "kind": "entity"}, [{}, {"source": "x", "kind": "weird"}]),
    ("list_scripts", {}, [{"a": 1}]),
    ("set_script", {"name": "smoke_global"}, []),
    ("set_input", {"forward": 1, "run": True}, [{"forward": "yes"}, {"forwards": 1}, {"forward": 9}]),
    ("wait", {"seconds": 0.3}, [{}, {"seconds": -1}, {"seconds": 1e9}, {"seconds": "soon"}]),
    ("set_input", {}, []),
    ("step", {"frames": 5, "dt": 0.0166}, [{"frames": 0}, {"dt": -1}, {"frames": 10000000}]),
    ("set_paused", {"paused": True}, [{}, {"paused": "yes"}]),
    ("set_paused", {"paused": False}, []),
    ("play_test", {"start": {"x": 40, "z": -30, "yaw": 0, "mode": "walk"},
                   "steps": [{"forward": 1, "seconds": 1.0}, {"seconds": 0.2}],
                   "checks": [{"state": "player.on_ground", "op": "==", "value": True, "label": "grounded"}],
                   "restore": True},
        [{}, {"steps": "walk"}, {"steps": [{"seconds": -2}]}, {"steps": [{"seconds": 1}], "checks": [{"op": "=="}]}]),
    ("assert_state", {"checks": [{"state": "entities", "op": ">", "value": 0},
                                 {"entity": "$ID", "field": "name", "op": "==", "value": "smoke_main"},
                                 {"script": "1 + 1 == 2"},
                                 {"console_contains": "smoke 5"}]},
        [{}, {"checks": [{"state": "fps", "op": "~=", "value": 1}]}, {"checks": [{}]}]),
    ("record_start", {"hz": 20}, [{"hz": 0}, {"hz": "fast"}]),
    ("record_stop", {}, [{"x": 1}]),
    ("console_log", {"lines": 20}, [{"lines": -3}, {"since": "start"}]),
    ("poll_events", {"since": 0, "limit": 50}, [{"limit": 0}, {"types": "all"}, {"timeout": 1e6}]),
    ("get_settings", {}, [{"k": 1}]),
    ("describe_settings", {}, [{"k": 1}]),
    ("set_settings", {"time_of_day": 15.5, "preset": "medium"},
        [{"tree_distance": "far"}, {"no_such_setting": 1}, {"preset": "insane"}, {"msaa": 3}, {"tree_distance": 1e12}]),
    ("profile", {"frames": 10, "warmup": 2, "width": 640, "height": 360}, [{"frames": 0}, {"width": 5}]),
    ("scene_snapshot", {"name": "a"}, [{"name": 5}]),
    ("spawn_entity", {"mesh": "cone", "position": [46, 1, -32], "snap_to_ground": True, "tags": ["smoke"]}, []),
    ("scene_snapshot", {"name": "b"}, []),
    ("scene_diff", {"from": "a", "to": "b"}, [{"from": "zzz"}, {"from": 1}]),
    ("get_scene", {}, [{"q": 1}]),
    ("save_scene", {"path": OUT + "/smoke_scene.json"}, [{}, {"path": OUT + "/smoke_scene.txt"}, {"path": "//host/share/a.json"}, {"path": ""}]),
    ("load_scene", {"path": OUT + "/smoke_scene.json"},
        [{"path": OUT + "/does_not_exist.json"}, {"scene": "not an object"}, {"scene": {"entities": "nope"}}]),
    ("delete_entities", {"filter": {"tag": "smoke"}}, []),
    ("delete_entity", {"id": 999999}, None),  # None: the "valid" call is itself expected to fail
]

fails = []
def check(ok, what, detail=""):
    if not ok:
        fails.append(what)
        print("FAIL", what, str(detail)[:400])

def sub(v, ident):
    if v == "$ID": return ident
    if isinstance(v, dict): return {k: sub(x, ident) for k, x in v.items()}
    if isinstance(v, list): return [sub(x, ident) for x in v]
    return v

# ---------------------------------------------------------------- HTTP
def post(port, body, headers=None, raw=False):
    data = body if isinstance(body, bytes) else json.dumps(body).encode()
    req = urllib.request.Request(f"http://127.0.0.1:{port}/rpc", data=data, method="POST",
                                 headers={"Content-Type": "application/json", **(headers or {})})
    try:
        with urllib.request.urlopen(req, timeout=300) as r:
            return r.status, json.loads(r.read())
    except urllib.error.HTTPError as e:
        txt = e.read()
        try: return e.code, json.loads(txt)
        except Exception: return e.code, {"raw": txt.decode(errors="replace")}

def wrong_calls(t):
    """Calls every tool must refuse before it does anything, made from its schema."""
    sch = t.get("inputSchema") or t.get("input_schema") or {}
    yield {"no_such_parameter_": 1}
    for name, p in (sch.get("properties") or {}).items():
        kind = p.get("type")
        # (a tool may take several kinds of value for one parameter: those say so by having no single type)
        if isinstance(kind, str) and "anyOf" not in p and "oneOf" not in p:
            yield {name: {"wrong": [None]} if kind != "object" else "wrong"}

def run_http(port):
    def call(m, p):
        return post(port, {"method": m, "params": p})[1]
    r = call("spawn_entity", {"mesh": "cube", "position": [40, 1, -34], "snap_to_ground": True, "name": "smoke_main", "tags": ["smoke"]})
    check(r.get("ok"), "spawn main", r)
    ident = r["result"]["id"] if r.get("ok") else 0
    seen = set()
    for tool, good, bad in CASES:
        seen.add(tool)
        if bad is None:
            r = call(tool, sub(good, ident)); check(r.get("ok") is False and r.get("code") == -32000, f"{tool} expected failure", r); continue
        r = call(tool, sub(good, ident))
        check(r.get("ok") is True, f"http {tool} valid", r)
        for b in bad:
            r = call(tool, sub(b, ident))
            check(r.get("ok") is False and r.get("code") in (-32602, -32000) and r.get("error"), f"http {tool} invalid {json.dumps(b)[:80]}", r)
    with urllib.request.urlopen(f"http://127.0.0.1:{port}/tools", timeout=10) as resp:
        tools = json.loads(resp.read())["tools"]
    for t in tools:
        for b in wrong_calls(t):
            r = call(t["name"], b)
            check(r.get("ok") is False and r.get("error"), f"http {t['name']} refuses {json.dumps(b)[:80]}", r)
    print(f"  {len(tools)} tools checked against their schemas, {len(seen)} with valid calls")
    # aliases
    for alias in ("describe", "teleport", "spawn"):
        r = call(alias, {"mesh": "cube"} if alias == "spawn" else ({"x": 1, "z": 1} if alias == "teleport" else {}))
        check(r.get("ok"), f"alias {alias}", r)
    call("delete_entities", {"filter": {"mesh": "cube"}, "all": True})
    # protocol
    s, r = post(port, {"jsonrpc": "2.0", "id": 7, "method": "get_state"})
    check(r.get("jsonrpc") == "2.0" and r.get("id") == 7 and "result" in r, "jsonrpc ok", r)
    s, r = post(port, {"jsonrpc": "2.0", "id": "a", "method": "nope"})
    check(r.get("error", {}).get("code") == -32601 and r.get("id") == "a", "jsonrpc unknown method", r)
    s, r = post(port, {"jsonrpc": "2.0", "id": 1, "method": "wait", "params": {"seconds": "x"}})
    check(r.get("error", {}).get("code") == -32602, "jsonrpc invalid params", r)
    s, r = post(port, [{"jsonrpc": "2.0", "id": 1, "method": "get_state"}, {"jsonrpc": "2.0", "method": "get_state"}, {"jsonrpc": "2.0", "id": 3, "method": "zzz"}])
    check(isinstance(r, list) and len(r) == 2 and {x["id"] for x in r} == {1, 3}, "jsonrpc batch (notification gets no reply)", r)
    s, r = post(port, b"{not json")
    check(r.get("code") == -32700 or r.get("error", {}) and (r.get("error") if isinstance(r.get("error"), dict) else {}).get("code") == -32700, "parse error", r)
    s, r = post(port, [])
    check(s >= 400 or r.get("ok") is False or "error" in r, "empty batch", r)
    s, r = post(port, {"method": 5})
    check(r.get("ok") is False and r.get("code") == -32600, "method not a string", r)
    s, r = post(port, {"method": "get_state", "params": [1, 2]})
    check(r.get("ok") is False, "params not an object", r)
    s, r = post(port, {"method": "get_state"}, {"Origin": "http://evil.example"})
    check(s == 403, "foreign Origin rejected", (s, r))
    s, r = post(port, {"method": "get_state"}, {"Host": "evil.example"})
    check(s == 403, "foreign Host rejected", (s, r))
    try:
        s, r = post(port, b"[" + b" " * (17 * 1024 * 1024) + b"]")
        check(s == 413, "oversized body rejected", (s, r))
    except Exception as e:
        print("  (oversized body: connection closed by server:", type(e).__name__, ")")
    with urllib.request.urlopen(f"http://127.0.0.1:{port}/health", timeout=10) as resp:
        check(json.loads(resp.read()).get("ok"), "health")
    r = call("get_state", {})
    check(r.get("ok"), "still alive at the end", r)

# ---------------------------------------------------------------- MCP
class Mcp:
    def __init__(self, port):
        self.p = subprocess.Popen([EXE, "mcp", "--headless", "--port", str(port), "--scene", "scenes/vertical_slice.json", "--size", "1280x720"],
                                  cwd=ROOT, stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL)
        self.n = 0
    def send(self, obj):
        self.p.stdin.write((json.dumps(obj) + "\n").encode()); self.p.stdin.flush()
    def raw(self, line):
        self.p.stdin.write(line + b"\n"); self.p.stdin.flush()
        return self.read()
    def read(self):
        line = self.p.stdout.readline()
        if not line: raise RuntimeError("mcp server closed stdout")
        check(b"\n" not in line[:-1], "one message per line")
        return json.loads(line)
    def req(self, method, params=None):
        self.n += 1
        m = {"jsonrpc": "2.0", "id": self.n, "method": method}
        if params is not None: m["params"] = params
        self.send(m)
        r = self.read()
        check(r.get("jsonrpc") == "2.0" and r.get("id") == self.n, f"mcp envelope for {method}", r)
        check(("result" in r) != ("error" in r), f"mcp result xor error for {method}", r)
        return r
    def tool(self, name, args):
        return self.req("tools/call", {"name": name, "arguments": args})

def run_mcp(port):
    m = Mcp(port)
    try:
        r = m.req("initialize", {"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "smoke", "version": "0"}})
        res = r.get("result", {})
        check(res.get("protocolVersion") == "2025-06-18", "version echoed", r)
        check("tools" in res.get("capabilities", {}) and res.get("serverInfo", {}).get("name"), "capabilities and serverInfo", r)
        m.send({"jsonrpc": "2.0", "method": "notifications/initialized"})
        r = m.req("ping"); check(r.get("result") == {}, "ping", r)
        r = m.req("tools/list"); tools = r["result"]["tools"]
        for t in tools:
            sch = t.get("inputSchema", {})
            check(isinstance(t.get("name"), str) and t.get("description") and sch.get("type") == "object", f"tool schema {t.get('name')}", t)
        names = {t["name"] for t in tools}
        r = m.req("resources/list"); check("result" in r or r["error"]["code"] == -32601, "resources/list", r)
        r = m.req("prompts/list"); check("result" in r or r["error"]["code"] == -32601, "prompts/list", r)
        r = m.req("no/such/method"); check(r.get("error", {}).get("code") == -32601, "unknown method", r)
        r = m.req("tools/call", {"name": "no_such_tool", "arguments": {}}); check(r.get("error", {}).get("code") == -32602, "unknown tool", r)
        r = m.req("tools/call", {"arguments": {}}); check(r.get("error", {}).get("code") == -32602, "tools/call without name", r)
        r = m.raw(b"{this is not json"); check(r.get("error", {}).get("code") == -32700 and r.get("id") is None, "parse error", r)
        r = m.raw(b'{"jsonrpc":"2.0","id":99}'); check(r.get("error", {}).get("code") == -32600, "invalid request", r)

        r = m.tool("spawn_entity", {"mesh": "cube", "position": [40, 1, -34], "snap_to_ground": True, "name": "smoke_main", "tags": ["smoke"]})
        res = r.get("result", {})
        check(not res.get("isError"), "mcp spawn main", r)
        ident = json.loads(res["content"][0]["text"])["id"]
        seen = {"delete_entity"}
        for tool, good, bad in CASES:
            seen.add(tool)
            r = m.tool(tool, sub(good, ident)); res = r.get("result", {})
            if bad is None:
                check(res.get("isError") is True, f"mcp {tool} expected failure", r); continue
            check("result" in r and not res.get("isError") and res.get("content"), f"mcp {tool} valid", r)
            for c in res.get("content", []):
                if c.get("type") == "image":
                    data = base64.b64decode(c["data"])
                    check(c.get("mimeType") == "image/png" and data[:8] == b"\x89PNG\r\n\x1a\n" and len(data) > 2000, f"mcp {tool} image", len(data))
                else:
                    check(c.get("type") == "text" and isinstance(c.get("text"), str), f"mcp {tool} text content", c)
            if tool in ("screenshot", "multi_view", "camera_path"):
                check(any(c.get("type") == "image" for c in res.get("content", [])), f"mcp {tool} returns an image", [c.get("type") for c in res.get("content", [])])
            for b in bad:
                r = m.tool(tool, sub(b, ident)); res = r.get("result", {})
                check(res.get("isError") is True and res.get("content", [{}])[0].get("text"), f"mcp {tool} invalid {json.dumps(b)[:80]}", r)
        for t in tools:
            for b in wrong_calls(t):
                res = m.tool(t["name"], b).get("result", {})
                check(res.get("isError") is True, f"mcp {t['name']} refuses {json.dumps(b)[:80]}", res)
        check(len(names) == len(tools), "tool names unique")
    finally:
        m.p.stdin.close()
        try: m.p.wait(timeout=20)
        except subprocess.TimeoutExpired:
            check(False, "mcp server exits when stdin closes"); m.p.kill()
    # the headless engine it started must be gone too
    import socket, time
    time.sleep(1.5)
    s = socket.socket(); s.settimeout(0.5)
    alive = s.connect_ex(("127.0.0.1", port)) == 0; s.close()
    check(not alive, "headless engine stopped with the MCP server")

if __name__ == "__main__":
    ap = argparse.ArgumentParser()
    ap.add_argument("mode", choices=["http", "mcp"])
    ap.add_argument("--port", type=int, required=True)
    a = ap.parse_args()
    os.chdir(ROOT)
    (run_http if a.mode == "http" else run_mcp)(a.port)
    print(f"{a.mode}: {len(fails)} failure(s)")
    sys.exit(1 if fails else 0)
