"""Build the Earth map for Autbot Engine: elevation, biome and relief on a 4096 x 2048 equirectangular grid.

Sources (downloaded separately):
  - elevation: AWS Terrain Tiles (Terrarium encoding, zoom 5, Web Mercator), from SRTM, GMTED, ETOPO1 and others
  - biomes: RESOLVE Ecoregions 2017 (Dinerstein et al. 2017, CC-BY 4.0)

Usage: build_earth.py <tiles dir> <ecoregions dir> <output prefix>
Output: <prefix>_height.png (16-bit grey: elevation + 11000 m) and <prefix>_cover.png (8-bit RGB: biome id from
BIOME_IDS below with 0 = sea and lakes, relief 0..255, 255 on land). Pixel (x, y) is centred on longitude
-180 + 360 (x + 0.5) / W and latitude 90 - 180 (y + 0.5) / H.
"""
import sys, math, re
import numpy as np
from PIL import Image, ImageDraw
import shapefile
from scipy import ndimage

TILES, ECO, OUT = sys.argv[1], sys.argv[2], sys.argv[3]
W, H = 4096, 2048
Z = 5
N = 1 << Z

# ---------------------------------------------------------------- elevation
merc = np.zeros((N * 256, N * 256), np.float32)
for x in range(N):
    for y in range(N):
        a = np.asarray(Image.open(f"{TILES}/{Z}_{x}_{y}.png").convert("RGB"), np.float32)
        merc[y * 256:(y + 1) * 256, x * 256:(x + 1) * 256] = a[..., 0] * 256 + a[..., 1] + a[..., 2] / 256 - 32768
print("tiles read", merc.min(), merc.max(), flush=True)
M = merc.shape[0]
MAXLAT = math.degrees(math.atan(math.sinh(math.pi)))

def merc_row(lat):
    lat = np.clip(lat, -MAXLAT, MAXLAT)
    y = (1 - np.log(np.tan(np.radians(lat)) + 1 / np.cos(np.radians(lat))) / math.pi) / 2 * M
    return np.clip(y - 0.5, 0, M - 1)

# columns: 8192 -> 4096 by averaging pairs (the grids line up: both start at -180)
mc = merc.reshape(M, W, 2).mean(axis=2)
del merc
elev = np.zeros((H, W), np.float32)
SS = 8
for j in range(H):
    lats = 90 - 180 * (j + (np.arange(SS) + 0.5) / SS) / H
    rows = merc_row(lats)
    r0 = np.floor(rows).astype(int)
    f = (rows - r0)[:, None]
    r1 = np.minimum(r0 + 1, M - 1)
    v = mc[r0] * (1 - f) + mc[r1] * f
    elev[j] = v.mean(axis=0)
# beyond the Mercator edge (85.05 degrees): fade the edge row into its mean (Arctic sea bed, Antarctic ice dome)
for j in range(H):
    lat = 90 - 180 * (j + 0.5) / H
    if abs(lat) > MAXLAT - 1.0:
        edge = int(merc_row(np.array([math.copysign(MAXLAT - 1.0, lat)]))[0])
        jj = int((90 - math.copysign(MAXLAT - 1.0, lat)) / 180 * H)
        t = min((abs(lat) - (MAXLAT - 1.0)) / (90 - (MAXLAT - 1.0)), 1.0)
        row = elev[jj]
        mean = 2835.0 if lat < 0 else -3000.0  # the South Pole stands on 2835 m of ice; the North Pole on ~4 km of sea
        elev[j] = row * (1 - t) + mean * t
# smooth the filled polar caps along the parallels (the Mercator edge row would otherwise streak to the pole)
for j in range(H):
    lat = 90 - 180 * (j + 0.5) / H
    if abs(lat) > MAXLAT - 1.5:
        t = min((abs(lat) - (MAXLAT - 1.5)) / 3.0, 1.0)
        elev[j] = ndimage.gaussian_filter1d(elev[j], 1 + 40 * t, mode="wrap")
print("elevation", elev.min(), elev.max(), flush=True)

# ---------------------------------------------------------------- biomes
BIOME_IDS = ["", "ice_sheet", "tundra", "taiga", "montane_conifer_forest", "temperate_broadleaf_forest", "temperate_mixed_forest",
             "temperate_rainforest", "prairie", "steppe", "heath", "mediterranean_scrub", "savanna", "tropical_dry_forest",
             "tropical_rainforest", "hot_desert", "rocky_desert", "semi_arid_shrubland", "canyonlands", "mangrove", "marsh"]

def has(name, words):
    return re.search(words, name, re.I) is not None

def classify(num, biome, name, lat):
    a = abs(lat)
    if num == 1: return "tropical_rainforest"
    if num == 2: return "tropical_dry_forest"
    if num == 3: return "montane_conifer_forest"
    if num == 4:
        if has(name, r"rain|Valdivian|Magellanic|Westland|Fiordland|Rakiura"): return "temperate_rainforest"
        if has(name, r"forest steppe|steppe and woodland"): return "prairie"
        if has(name, r"Tarim"): return "steppe"
        if has(name, r"mixed|hemiboreal|Boreal transition|Ussuri|Changbai|Great Lakes|New England|Baltic|Sarmatic|Carpathian|Caucasus|Alps|Pyrenees|Atlantic moist"): return "temperate_mixed_forest"
        return "temperate_broadleaf_forest"
    if num == 5:
        if has(name, r"coastal|Queen Charlotte|Puget|Klamath"): return "temperate_rainforest"
        if has(name, r"Piney Woods|pine barrens"): return "temperate_mixed_forest"
        return "montane_conifer_forest"
    if num == 6: return "taiga"
    if num == 7:
        if has(name, r"Sahelian|Somali|xeric|Mitchell|Kalahari|Masai"): return "semi_arid_shrubland"
        return "savanna"
    if num == 8:
        if has(name, r"shortgrass|Shortgrass"): return "steppe"
        if has(name, r"semi-desert|Monte|mulga|xeric"): return "semi_arid_shrubland"
        if has(name, r"tallgrass|Tallgrass|Pampas|prairie|forest steppe|forest-grassland|Aspen|savanna|Palouse|mixed grass|Timbers|Espinal|woodland|Valley grass"): return "prairie"
        return "steppe"
    if num == 9: return "savanna" if a < 35 else "prairie"
    if num == 10:
        if has(name, r"páramo|paramo|moorland|ericoid"): return "heath"
        if has(name, r"Tibet|Pamir|Karakoram|Kunlun|alpine|tundra|puna"): return "tundra"
        if has(name, r"grassland|Highveld|forest"): return "prairie"
        return "steppe"
    if num == 11:
        return "tundra" if biome == "Tundra" else "ice_sheet"
    if num == 12: return "mediterranean_scrub"
    if num == 13:
        if has(name, r"Colorado Plateau"): return "canyonlands"
        if has(name, r"Saharan Xeric Steppe|steppe|semi-desert|scrub|shrub|thorn|matorral|mezquital|Karoo|woodland|savanna|thicket"):
            return "steppe" if a > 38 else "semi_arid_shrubland"
        if has(name, r"montane|Tibesti|stony|Mojave|Sonoran|Chihuahuan|Kaokoveld|Baja|Persian|Mesopotamian|Red Sea|Eritrean|Djibouti|Gobi|Atacama"): return "rocky_desert"
        if has(name, r"sand|Sahara|Arabian|Taklimakan|Namib|Great Sandy|Great Victoria|Gibson|Simpson|Thar|Registan|Sechura|Indus|desert"):
            return "rocky_desert" if a > 38 else "hot_desert"
        return "semi_arid_shrubland"
    if num == 14: return "mangrove"
    return "tundra"

r = shapefile.Reader(f"{ECO}/Ecoregions2017", encoding="latin-1")
shapes = []
for sr in r.iterShapeRecords():
    rec, shp = sr.record, sr.shape
    if not shp.points:
        continue
    b = shp.bbox
    lat = (b[1] + b[3]) / 2
    name = classify(int(rec["BIOME_NUM"] or 0), rec["BIOME_NAME"], rec["ECO_NAME"], lat)
    shapes.append((float(rec["SHAPE_AREA"] or 0), BIOME_IDS.index(name), shp))
shapes.sort(key=lambda s: -s[0])
SC = 2  # rasterise at twice the size, then take the most common class of each 2x2 block
img = Image.new("L", (W * SC, H * SC), 0)
d = ImageDraw.Draw(img)

def ring_area(pts):
    s = 0.0
    for i in range(len(pts)):
        x0, y0 = pts[i]; x1, y1 = pts[(i + 1) % len(pts)]
        s += x0 * y1 - x1 * y0
    return s / 2

for area, bid, shp in shapes:
    parts = list(shp.parts) + [len(shp.points)]
    rings = [shp.points[parts[i]:parts[i + 1]] for i in range(len(parts) - 1)]
    for ring in rings:
        if len(ring) < 3:
            continue
        px = [((x + 180) / 360 * W * SC, (90 - y) / 180 * H * SC) for x, y in ring]
        # outer rings run clockwise (negative area in lon/lat with y up); holes are skipped (their contents are drawn as their own ecoregions)
        if ring_area(ring) <= 0:
            d.polygon(px, fill=bid)
bio2 = np.asarray(img)
# 2x2 mode
blk = bio2.reshape(H, SC, W, SC).transpose(0, 2, 1, 3).reshape(H, W, SC * SC)
bio = np.zeros((H, W), np.uint8)
best = np.zeros((H, W), np.int32)
for k in range(1, len(BIOME_IDS)):
    c = (blk == k).sum(axis=2)
    m = c > best
    bio[m] = k
    best[m] = c[m]
print("biomes rasterised", np.bincount(bio.ravel(), minlength=len(BIOME_IDS)), flush=True)
# land below the sea (the Dead Sea, Qattara, Death Valley, the Caspian lowland) that the ecoregions call land stays dry
landmask = bio > 0
inland = ndimage.binary_erosion(landmask, iterations=2)
elev = np.where(inland & (elev < 2.0), 2.0, elev)
# the sea and lakes take the biome of the nearest land, so that land the detail noise lifts out of the water has one
idx = ndimage.distance_transform_edt(bio == 0, return_distances=False, return_indices=True)
bio = bio[idx[0], idx[1]]

# ---------------------------------------------------------------- ice sheets
# The elevation tiles carry the rock under the ice in Antarctica and Greenland. Put the ice back with the plastic
# ice-sheet profile (Nye): thickness grows with the square root of the distance from the ice edge,
# h = sqrt(2 tau d / (rho g)), with tau = 190 kPa fitted so Greenland's Summit Camp comes out near its 3216 m,
# capped smoothly at 4.3 km (Dome A is 4093 m).
R_E = 6371000.0
ice = (bio == BIOME_IDS.index("ice_sheet")) & landmask
lat_c = 90 - 180 * (np.arange(H) + 0.5) / H
lon_c = -180 + 360 * (np.arange(W) + 0.5) / W
for pole in (1, -1):
    N2 = 2400
    span = 3.6e6 if pole < 0 else 2.6e6   # half width of the polar grid, metres
    step = 2 * span / N2
    gx, gy = np.meshgrid((np.arange(N2) + 0.5) * step - span, (np.arange(N2) + 0.5) * step - span)
    rho = np.hypot(gx, gy)
    colat = 2 * np.arctan(rho / (2 * R_E))              # polar stereographic, true at the pole
    glat = pole * (90 - np.degrees(colat))
    glon = np.degrees(np.arctan2(gy, gx))
    jy = np.clip(((90 - glat) / 180 * H).astype(int), 0, H - 1)
    ix = (((glon + 180) / 360 * W).astype(int)) % W
    m = ice[jy, ix]
    dist = ndimage.distance_transform_edt(m) * step * (1 + (rho / (2 * R_E)) ** 2) ** -1  # (scale of the projection)
    # back to the latitude/longitude grid
    rows = np.where(pole * lat_c > 55)[0]
    for j in rows:
        la = np.radians(lat_c[j])
        r = 2 * R_E * np.tan((np.pi / 2 - pole * la) / 2)
        x = r * np.cos(np.radians(lon_c)); y = r * np.sin(np.radians(lon_c))
        u = np.clip(((x + span) / step).astype(int), 0, N2 - 1); v = np.clip(((y + span) / step).astype(int), 0, N2 - 1)
        d = dist[v, u]
        dome = 4300 * np.tanh(np.sqrt(2 * 1.9e5 * d / (917 * 9.81)) / 4300)
        sel = ice[j]
        elev[j, sel] = np.maximum(elev[j, sel], dome[sel])
print("ice", elev[int((90 - 72.6) / 180 * H), int((180 - 38.5) / 360 * W)], elev[int((90 + 80.4) / 180 * H), int((180 + 77.4) / 360 * W)], flush=True)

# ---------------------------------------------------------------- relief: how mountainous the land is, 0..1
land = np.maximum(elev, 0)
mx = ndimage.maximum_filter(land, size=5, mode=("nearest", "wrap"))
mn = ndimage.minimum_filter(land, size=5, mode=("nearest", "wrap"))
rel = np.clip((mx - mn - 250.0) / 1800.0, 0, 1)
rel = np.maximum(rel, np.clip((land - 1500.0) / 2500.0, 0, 1) * 0.6)  # high plateaus keep some ruggedness
rel = ndimage.gaussian_filter(rel, 1.2, mode=("nearest", "wrap"))
rel = np.clip(rel, 0, 1)

# quantise: 1 m on land and the shelf, 4 m in the deep sea (the PNG is much smaller and nothing shows it)
q = np.where(elev < -200, np.round(elev / 4) * 4, np.round(elev))
hgt = np.clip(q + 11000, 0, 65535).astype(np.uint16)
import zlib, struct
def png(path, a, bits):
    h, w = a.shape[:2]
    c = 1 if a.ndim == 2 else a.shape[2]
    dt = ">u2" if bits == 16 else "u1"
    # PNG filter 2 (up) for each row: the rows are alike, so the deltas compress well
    # (PNG filters work on bytes: big-endian bytes of each row, minus the bytes above, modulo 256)
    rows = np.frombuffer(a.reshape(h, -1).astype(dt).tobytes(), np.uint8).reshape(h, -1)
    up = np.vstack([np.zeros_like(rows[:1]), rows[:-1]])
    d = (rows.astype(np.int16) - up.astype(np.int16)) % 256
    raw = bytearray()
    for y in range(h):
        raw += b"\x02" + d[y].astype(np.uint8).tobytes()
    def chunk(t, data):
        return struct.pack(">I", len(data)) + t + data + struct.pack(">I", zlib.crc32(t + data) & 0xffffffff)
    ct = {1: 0, 3: 2, 4: 6}[c]
    with open(path, "wb") as f:
        f.write(b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", w, h, bits, ct, 0, 0, 0)) + chunk(b"IDAT", zlib.compress(bytes(raw), 9)) + chunk(b"IEND", b""))
png(OUT + "_height.png", hgt, 16)
aux = np.stack([bio, np.round(rel * 255).astype(np.uint8), landmask.astype(np.uint8) * 255], axis=2)
png(OUT + "_cover.png", aux, 8)
print("written", OUT)
