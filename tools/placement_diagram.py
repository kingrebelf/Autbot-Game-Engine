# Draws docs/images/placement_validator.png (python3 tools/placement_diagram.py docs/images/placement_validator.png).
from PIL import Image, ImageDraw, ImageFont
import math, sys
W, H = 1800, 900
img = Image.new("RGB", (W, H), (246, 244, 238))
d = ImageDraw.Draw(img)
def font(sz, bold=False):
    for p in ["/usr/share/fonts/truetype/dejavu/DejaVuSans%s.ttf" % ("-Bold" if bold else "")]:
        try: return ImageFont.truetype(p, sz)
        except Exception: pass
    return ImageFont.load_default()
F, FB, FS = font(20), font(24, True), font(16)
BAD, GOOD, INK, GROUND, OBJ, WALL = (205, 60, 50), (40, 140, 80), (40, 40, 48), (150, 130, 95), (90, 120, 170), (170, 170, 175)
d.text((40, 22), "Autbot placement rules and world validator", font=font(32, True), fill=INK)
d.text((40, 64), "Each panel: what validate_world reports (red) and the pose place_on_surface / fix_world gives it (green). Side views, metres to scale.", font=F, fill=(90, 90, 96))
panels = [
 ("Cup on a table", "small_item: horizontal_surface, upright"),
 ("Chair facing a wall", "chair: floor, 0.6 m seat clearance"),
 ("Hanging light", "hanging_light: ceiling"),
 ("Car on a slope", "vehicle: wheels, fit to 4 contacts"),
 ("Building on a slope", "building: foundation, reachable door"),
 ("Two crates", "generic: no intersection"),
]
pw, ph = 560, 360
S = 70  # px per metre
for k, (title, sub) in enumerate(panels):
    x0 = 40 + (k % 3) * (pw + 20); y0 = 110 + (k // 3) * (ph + 30)
    d.rounded_rectangle([x0, y0, x0 + pw, y0 + ph], 12, fill=(255, 255, 255), outline=(215, 212, 205), width=2)
    d.text((x0 + 16, y0 + 12), title, font=FB, fill=INK)
    d.text((x0 + 16, y0 + 42), sub, font=FS, fill=(110, 110, 118))
    gy = y0 + ph - 50 - (75 if k in (3, 4) else 0)  # ground line y (0 m)
    X = lambda m: x0 + pw / 2 + m * S
    Y = lambda m: gy - m * S
    def box(cx, by, w, h, col, outline=None, dash=False, ang=0.0):
        # box with bottom centre (cx, by) in metres, rotated by ang (deg, positive tilts right side up)
        a = math.radians(ang); c, s = math.cos(a), math.sin(a)
        pts = []
        for (u, v) in [(-w/2, 0), (w/2, 0), (w/2, h), (-w/2, h)]:
            pts.append((X(cx + u * c - v * s), Y(by + u * s + v * c)))
        if dash:
            for i in range(4):
                p, q = pts[i], pts[(i + 1) % 4]
                n = 10
                for j in range(0, n, 2):
                    d.line([(p[0] + (q[0]-p[0]) * j / n, p[1] + (q[1]-p[1]) * j / n), (p[0] + (q[0]-p[0]) * (j+1) / n, p[1] + (q[1]-p[1]) * (j+1) / n)], fill=outline, width=3)
        else:
            d.polygon(pts, fill=col, outline=outline or INK)
    def flat_ground(slope=0.0):
        L, R = -3.9, 3.9
        d.polygon([(X(L), Y(L * slope)), (X(R), Y(R * slope)), (X(R), y0 + ph - 8), (X(L), y0 + ph - 8)], fill=(222, 210, 180))
        d.line([(X(L), Y(L * slope)), (X(R), Y(R * slope))], fill=GROUND, width=3)
    def tag(xm, ym, text, col):
        d.text((X(xm), Y(ym)), text, font=FS, fill=col)
    if k == 0:
        flat_ground(); box(0, 0, 1.4, 0.75, (180, 150, 110))
        box(-0.3, 1.35, 0.12, 0.14, None, BAD, dash=True); d.line([(X(-0.3), Y(1.33)), (X(-0.3), Y(0.77))], fill=BAD, width=2)
        tag(-1.9, 1.75, "floating 0.6 m", BAD)
        box(0.3, 0.75, 0.12, 0.14, GOOD); tag(0.5, 1.15, "rests on the top", GOOD)
    if k == 1:
        flat_ground(); box(-2.2, 0, 0.25, 3.0, WALL)
        box(-1.55, 0, 0.5, 0.9, None, BAD, dash=True); d.line([(X(-1.8), Y(0.5)), (X(-2.07), Y(0.5))], fill=BAD, width=4)
        tag(-1.7, 1.3, "seat blocked", BAD)
        box(1.0, 0, 0.5, 0.9, GOOD); d.line([(X(1.25), Y(0.5)), (X(1.95), Y(0.5))], fill=GOOD, width=3); d.polygon([(X(1.95), Y(0.58)), (X(2.15), Y(0.5)), (X(1.95), Y(0.42))], fill=GOOD)
        tag(0.4, 1.3, "turned to open space", GOOD)
    if k == 2:
        flat_ground(); box(0, 3.0, 6.0, 0.2, WALL)
        d.ellipse([X(-1.9), Y(1.9), X(-1.5), Y(1.5)], outline=BAD, width=3); tag(-2.6, 1.35, "light_unattached", BAD)
        d.line([(X(1.2), Y(3.0)), (X(1.2), Y(2.5))], fill=INK, width=2); d.ellipse([X(1.0), Y(2.5), X(1.4), Y(2.1)], fill=(250, 210, 90), outline=INK)
        tag(-0.2, 1.75, "hung from the ceiling", GOOD)
    if k == 3:
        sl = 0.18; flat_ground(sl); ang = math.degrees(math.atan(sl))
        box(-1.8, -1.8 * sl + 0.6, 2.2, 0.8, None, BAD, dash=True); tag(-3.0, 1.75, "floating tyres", BAD)
        cx = 1.4; a = math.atan(sl)
        box(cx, cx * sl + 0.0, 2.2, 0.8, GOOD, ang=ang)
        for u in (-0.8, 0.8):
            wx, wy = cx + u * math.cos(a), cx * sl + u * math.sin(a)
            d.ellipse([X(wx) - 12, Y(wy) - 2 - 12, X(wx) + 12, Y(wy) - 2 + 12], fill=INK)
        tag(-0.4, 2.2, "all 4 tyres down, body on the slope", GOOD)
    if k == 4:
        sl = 0.22; flat_ground(sl)
        box(-1.0, 0.25, 2.6, 1.9, (235, 205, 200), BAD)
        d.polygon([(X(-2.3), Y(0.25)), (X(-2.3), Y(-2.3 * sl)), (X(0.3), Y(0.3*sl)), (X(0.3), Y(0.25))], fill=(255, 235, 235), outline=BAD)
        tag(-3.6, 2.35, "no_foundation: gap under it", BAD)
        box(2.1, 0.62, 2.4, 1.4, (205, 228, 210), GOOD)
        d.polygon([(X(0.9), Y(0.62)), (X(3.3), Y(0.62)), (X(3.3), Y(0.9 * sl - 0.3)), (X(0.9), Y(0.9 * sl - 0.3))], fill=(160, 160, 160), outline=INK)
        tag(1.0, 2.35, "plinth added", GOOD)
    if k == 5:
        flat_ground(); box(-1.5, 0, 1.2, 1.0, (190, 170, 140)); box(-0.8, 0, 1.0, 1.0, (255, 220, 215), BAD)
        tag(-2.6, 1.3, "intersecting 0.4 m", BAD)
        box(1.3, 0, 1.2, 1.0, (190, 170, 140)); box(2.42, 0, 1.0, 1.0, (205, 228, 210), GOOD)
        tag(1.2, 1.3, "nudged apart", GOOD)
img.save(sys.argv[1])
