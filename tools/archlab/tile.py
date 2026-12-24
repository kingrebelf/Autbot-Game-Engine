"""Copy a square of the running engine's land for the lab: tile.py <port> <centre x> <centre z> <side m> <step m> <out>.
Then: archlab town '{"ground":"file","tile":"<out>","centre":[x,z]}'."""
import array, json, sys, urllib.request

port, cx, cz, side, step, out = sys.argv[1], *map(float, sys.argv[2:6]), sys.argv[6]
n = int(side / step) + 1
x0, z0 = cx - side / 2, cz - side / 2
pts = [[x0 + i * step, z0 + j * step] for j in range(n) for i in range(n)]
hs = array.array("f", [x0, z0, step, n])
for k in range(0, len(pts), 10000):
    body = json.dumps({"method": "query_terrain", "params": {"points": pts[k:k + 10000]}}).encode()
    req = urllib.request.Request(f"http://127.0.0.1:{port}/rpc", body, {"Content-Type": "application/json"})
    hs.extend(r["height"] for r in json.loads(urllib.request.urlopen(req, timeout=600).read())["result"])
hs.tofile(open(out, "wb"))
print(n, "x", n, "heights,", min(hs[4:]), "to", max(hs[4:]))
