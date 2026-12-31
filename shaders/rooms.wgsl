// The surfaces inside buildings (appended to entity.wgsl; `shade` calls room_material for what has the INDOORS flag):
// painted plaster, wallpaper, varnished boards, carpet, vinyl, terrazzo, glazed tile, ceiling tile, cloth, leather...
// A material id keeps its meaning (kit.rs M_*); the four bits over it (`kind`, vertex flags 16 to 19) say which
// finish of it this is: architect/furniture.rs lists them beside the constructors that set them.
//
// Uvs are metres. `px` is the pixel's footprint along u and v: every pattern fades to its mean before it gets
// smaller than a pixel. A wall's v is its height over the floor - 50.

var<private> g_room_sheen: f32 = 0.0; // how much of a cloth's sheen the surface has (lighting.wgsl SHADE_SHEEN)

var<private> g_room_tilt: vec2f = vec2f(0.0); // slope of the piece the pixel lies on along u and v (`h` has the relief on it)

const ROOM_WALL_V: f32 = 50.0;

// value noise of `f` waves a metre along u and v, gone when a wave is under two pixels
fn rn(p: vec2f, f: vec2f, s: u32, px: vec2f) -> f32 {
    let q = px * f;
    let k = 1.0 - smoothstep(0.22, 0.5, max(q.x, q.y));
    if (k <= 0.0) { return 0.0; }
    // (what runs no way is turned, so the lattice does not show as squares along the walls)
    let even = max(f.x, f.y) < 1.7 * min(f.x, f.y);
    let t = select(p, vec2f(0.8 * p.x - 0.6 * p.y, 0.6 * p.x + 0.8 * p.y), even);
    return vnoise_d(t * f, s).x * k;
}

fn rh(c: vec2f, s: u32) -> f32 {
    return hashf(i32(c.x), i32(c.y), s);
}

// 1 on the piece, 0 in the joint `w` wide between pieces whose edge is `d` away: the share of the pixel's width that
// the joint leaves free
fn rj(d: f32, w: f32, fw: f32) -> f32 {
    let f = max(fw * 1.2, w * 0.35);
    return 1.0 - clamp((w * 0.5 + f * 0.5 - d) / f, 0.0, min(w / f, 1.0)) * (1.0 - 0.6 * smoothstep(0.02, 0.08, fw));
}

// Fingers, sleeves and cloths: 0 on a clean patch to 1 on a dull one
fn smudge(p: vec2f, s: u32, px: vec2f) -> f32 {
    return smoothstep(-0.7, 1.0, rn(p, vec2f(5.0, 6.5), s, px) + 0.4 * rn(p, vec2f(23.0, 31.0), s + 1u, px));
}

// Rubs, trolley and heel marks: thin streaks along u, few and in clusters
fn scuffs(p: vec2f, s: u32, px: vec2f) -> f32 {
    let at = smoothstep(0.35, 0.8, vn(p * vec2f(0.9, 2.3), s));
    if (at <= 0.0) { return 0.0; }
    let bent = vec2f(p.x, p.y + 0.02 * sin(p.x * 5.0 + 3.0 * vn(p * 1.7, s + 2u)));
    return at * smoothstep(0.42, 0.8, rn(bent, vec2f(13.0, 260.0), s + 1u, px));
}

// ------------------------------------------------------------------ wood

struct Grain { ring: f32, fibre: f32, pore: f32, knot: f32 };

// The face of a board sawn out of a trunk: `p` along and across it from its middle, `seed` which board. The rings
// are cylinders round a pith a little behind the face, tapering along it, so a board cut near the pith shows arches
// (cathedrals) and one far from it straight lines.
fn wood_face(p: vec2f, seed: f32, wide: f32, px: vec2f, old: bool) -> Grain {
    let c = vec2f(seed, 3.0);
    let r1 = rh(c, 301u);
    let r2 = rh(c, 302u);
    let r3 = rh(c, 303u);
    var g: Grain;
    var d = 0.012 + 0.09 * r1 * r1 + p.x * (0.006 + 0.016 * r3) * select(-1.0, 1.0, r2 > 0.5) + 0.016 * vn(vec2f(p.x * 0.9 + seed * 7.3, 0.5), 304u);
    let y = p.y - (r2 - 0.5) * wide * 1.3;
    // a knot here and there, many in the cheap pine and elm of old rooms: the grain flows round it
    let kc = floor(p.x / 0.8);
    let kh = rh(vec2f(kc, seed), 305u);
    if (kh > select(0.95, 0.35, old)) {
        let at = vec2f((kc + 0.3 + 0.4 * rh(vec2f(kc, seed), 306u)) * 0.8, (rh(vec2f(kc, seed), 307u) - 0.5) * wide * 0.7);
        let size = (0.004 + 0.009 * fract(kh * 57.0)) * select(1.0, 1.8, old);
        let q = (p - at) * vec2f(0.55, 1.0);
        let l = length(q) / size;
        d += 0.022 * exp(-l * l * 0.16);
        g.knot = 1.0 - smoothstep(0.7, 1.15 + px.y / size, l);
    }
    let r = sqrt(y * y + d * d) + 0.0022 * vn(p * vec2f(3.5, 19.0) + seed * 3.1, 308u);
    let pitch = 0.0035 + 0.0045 * r3;
    let t = r / pitch;
    let foot = (abs(y / r) * px.y + 0.02 * px.x) / pitch;
    let f = fract(t);
    let year = 0.25 + 0.75 * hashf(i32(floor(t)), i32(seed), 309u);
    // pale early wood darkening into the late wood, which ends sharply
    let late = smoothstep(0.25, 0.92, f) * (1.0 - smoothstep(0.95 - min(foot, 0.4), 1.0, f));
    g.ring = mix(0.30, late * year, 1.0 - smoothstep(0.25, 0.7, foot));
    g.fibre = 0.7 * rn(p + seed, vec2f(0.9, 31.0), 313u, px) + 0.5 * rn(p + seed, vec2f(2.2, 130.0), 310u, px) + 0.4 * rn(p + seed, vec2f(6.0, 430.0), 311u, px);
    g.pore = smoothstep(0.25, 0.7, rn(p + seed, vec2f(42.0, 1150.0), 312u, px)) * (1.0 - 0.6 * late);
    return g;
}

fn wood_tone(base: vec3f, g: Grain, k: f32) -> vec3f {
    var b = base * mix(vec3f(1.13, 1.14, 1.15), vec3f(0.72, 0.64, 0.56), clamp(g.ring * k, 0.0, 1.0));
    b *= 1.0 + 0.13 * k * g.fibre;
    b *= 1.0 - 0.38 * g.pore;
    return mix(b, base * vec3f(0.26, 0.19, 0.14), g.knot * 0.7);
}

// furniture and joinery: grain along u, a new board every 4 m of v (interior.rs `grain_along`)
fn room_wood(uv: vec2f, base_in: vec3f, px: vec2f, raw: bool, used: bool, old: bool) -> Mt {
    // (oak that was never varnished goes grey: left as new it took all of a fire's orange and looked painted)
    let base = mix(base_in, lum(base_in) * vec3f(1.10, 1.0, 0.86), select(0.0, 0.42, old || raw));
    let k = floor(uv.y / 4.0 + 0.5);
    let p = vec2f(uv.x, uv.y - k * 4.0);
    let g = wood_face(p, k + 11.0, select(0.5, 0.24, old), px, old || raw);
    let sm = smudge(uv, 315u, px);
    if (used) {
        // where people eat and drink: rings cups have left, cuts and scratches, wax and grease rubbed in
        var b = wood_tone(base, g, 0.65);
        // (a place every 24 cm both ways: where a board's v begins depends on its shape)
        let id = floor(uv / 0.24);
        let at = (id + 0.3 + 0.4 * vec2f(rh(id, 351u), rh(id, 352u))) * 0.24;
        let e = uv - at;
        let far = abs(length(e) - 0.036 - 0.008 * rh(id, 353u));
        let whole = smoothstep(-0.5, 0.3, vn(e * 24.0 + id * 5.0, 354u));
        let ring = (1.0 - smoothstep(0.0016, 0.0045 + 0.5 * (px.x + px.y), far)) * whole * step(0.5, rh(id, 355u)) * (1.0 - smoothstep(0.008, 0.028, max(px.x, px.y)));
        // (cuts run a little across the grain, few and fine)
        let t = vec2f(0.88 * uv.x + 0.47 * uv.y, 0.88 * uv.y - 0.47 * uv.x);
        let cut = smoothstep(0.50, 0.72, rn(t, vec2f(7.0, 330.0), 356u, px)) * smoothstep(0.0, 0.5, vn(uv * vec2f(2.1, 6.0), 357u));
        let grease = smoothstep(-0.1, 0.7, vn(uv * vec2f(2.6, 5.0) + 3.1, 358u));
        // (wine and ale stain dark, a hot mug leaves a pale ring in the wax)
        b *= mix(1.0, select(0.45, 1.55, rh(id, 359u) > 0.6), ring) * (1.0 - 0.20 * grease);
        b = mix(b, base * 1.5 + 0.02, 0.35 * cut);
        return mt(b, g.ring * 0.00003 - g.pore * 0.00006 - 0.00015 * cut, 0.50 + 0.12 * sm + 0.16 * cut - 0.14 * grease + 0.05 * g.fibre);
    }
    if (old) {
        // a hundred years of hands, boots and smoke: polished dark in places and rubbed pale in others, knocks, and
        // cracks that run with the grain
        let hands = smoothstep(-0.15, 0.6, vn(uv * vec2f(1.7, 3.1) + 5.3, 360u));
        let pale = smoothstep(0.15, 0.7, vn(uv * vec2f(2.3, 7.0) + 1.7, 361u));
// (a crack here and there, open in the middle and closing towards its ends)
        let cs = vec2f(0.9, 0.11);
        let ci = floor(uv / cs);
        let cx = (uv.x / cs.x - ci.x - 0.5) * (2.0 + 2.0 * rh(ci, 369u));
        let cy = uv.y - (ci.y + 0.3 + 0.4 * rh(ci, 362u)) * cs.y - 0.003 * vn(vec2f(uv.x * 5.0, ci.y * 3.7), 363u);
        let cw = 0.0016 * (1.0 - cx * cx);
        let crack = select(0.0, (1.0 - smoothstep(cw, cw + 0.0005 + px.y, abs(cy))) * min(1.0, 1.5 * cw / max(px.y, 1e-5)), cw > 0.0 && rh(ci, 370u) > 0.72);
        let id = floor(uv / 0.19);
        let e = uv - (id + 0.2 + 0.6 * vec2f(rh(id, 364u), rh(id, 365u))) * 0.19;
        let knock = (1.0 - smoothstep(0.3, 1.0, length(e * vec2f(0.6, 1.0)) / (0.003 + 0.006 * rh(id, 366u)))) * step(0.6, rh(id, 367u));
        var b = wood_tone(base * mix(0.90, 1.10, rh(vec2f(k, 9.0), 368u)), g, 0.8);
        b *= (1.0 - 0.30 * hands) * (1.0 + 0.16 * pale) * (1.0 - 0.65 * crack) * (1.0 - 0.45 * knock);
        return mt(b, g.ring * 0.00004 - g.pore * 0.0001 - 0.0004 * crack - 0.0006 * knock, select(0.52, 0.74, raw) + 0.13 * sm + 0.10 * g.pore - 0.14 * hands + 0.2 * crack);
    }
    return mt(wood_tone(base, g, 0.65), (g.ring * 0.00003 - g.pore * 0.00006) * select(1.0, 3.0, raw), select(0.40, 0.72, raw) + 0.13 * sm + 0.10 * g.pore + 0.04 * g.fibre);
}

// A floor of boards along u, or herringbone blocks (kind 2). Layer: the board's width in cm, +128 = old wide boards,
// nailed, with gaps.
fn floor_boards(uv_in: vec2f, base: vec3f, px_in: vec2f, layer: u32, herring: bool) -> Mt {
    let old = (layer & 128u) != 0u;
    let bw = max(f32(layer & 127u), 5.0) * 0.01;
    var uv = uv_in;
    var px = px_in;
    var p: vec2f;     // along and across, from the board's middle
    var size: vec2f;  // its length and width
    var id: vec2f;
    if (herring) {
        uv = vec2f(uv_in.x + uv_in.y, uv_in.y - uv_in.x) * 0.70711;
        px = vec2f(max(px_in.x, px_in.y));
        let c = floor(uv / bw);
        let k = (i32(c.x) - i32(c.y)) & 7;
        size = vec2f(bw * 4.0, bw);
        if (k < 4) {
            id = vec2f(c.x - f32(k), c.y);
            p = uv - id * bw - size * 0.5;
        } else {
            id = vec2f(c.x, c.y - f32(7 - k));
            p = (uv - id * bw).yx - size * 0.5;
            id += vec2f(531.0, 0.0);
        }
    } else {
        let row = floor(uv.y / bw);
        let len = 1.5 + 1.1 * rh(vec2f(row, 1.0), 321u);
        let u = uv.x + 40.0 + len * rh(vec2f(row, 2.0), 322u);
        id = vec2f(row, floor(u / len));
        size = vec2f(len, bw);
        p = vec2f(u - (id.y + 0.5) * len, uv.y - (row + 0.5) * bw);
    }
    let r1 = rh(id, 323u);
    let r2 = rh(id, 324u);
    let seed = floor(rh(id, 325u) * 4096.0);
    let e = size * 0.5 - abs(p);
    let gap = select(0.0011, 0.0032, old);
    let j = min(rj(e.y, gap, px.y), rj(e.x, gap * 0.8, px.x));
    let g = wood_face(p, seed, bw, px, old);
    var b = wood_tone(base * mix(vec3f(0.86, 0.85, 0.83), vec3f(1.13, 1.13, 1.12), r1) * mix(vec3f(1.03, 1.0, 0.95), vec3f(0.97, 1.0, 1.05), r2), g, 1.0);
    // worn varnish: duller where feet go, with fine scratches every way
    let wear = smoothstep(-0.35, 0.7, vn(uv_in * 0.7, 326u) + 0.35 * rn(uv_in, vec2f(4.0), 327u, px_in));
    let scr = rn(vec2f(uv_in.x + 0.6 * uv_in.y, uv_in.y), vec2f(9.0, 420.0), 328u, px_in);
    var rough = select(0.17, 0.44, old) + 0.13 * wear + 0.08 * scr + 0.05 * (r2 - 0.5) + 0.10 * g.pore;
    b *= 1.0 - select(0.075, 0.13, old) * wear;
    // what fell on it: dents and long scratches that lie across the boards, and spots where water stood
    let track = rn(vec2f(uv_in.x * 0.9 - uv_in.y * 0.44, uv_in.x * 0.44 + uv_in.y * 0.9), vec2f(1.7, 150.0), 375u, px_in);
    let cut = smoothstep(0.52, 0.72, track) * smoothstep(0.05, 0.45, vn(uv_in * 1.3, 376u));
    let spot = smoothstep(0.50, 0.62, vn(uv_in * vec2f(1.9, 2.3), 377u) + 0.05 * vn(uv_in * 9.0, 378u));
    b *= (1.0 + 0.16 * cut) * (1.0 - 0.07 * spot);
    rough += 0.12 * cut + 0.10 * spot;
    // each board a little cupped and tilted: the reflection breaks from one to the next
    let ty = (r1 - 0.5) * 0.0045;
    g_room_tilt = vec2f(0.0, ty);
    if (herring) { g_room_tilt = select(vec2f(-ty, ty), vec2f(ty, ty), id.x > 400.0) * 0.70711; }
    var h = -0.00022 * pow(2.0 * p.y / bw, 2.0) + g.ring * 0.00002 - g.pore * 0.00005 + 0.00012 * vn(uv_in * vec2f(2.3, 5.0), 329u);
    h -= (1.0 - smoothstep(0.0, 0.0022, min(e.x, e.y))) * 0.0006 * (1.0 - smoothstep(0.001, 0.003, px.y));
    if (old) {
        // two nails at each joist
        let n = vec2f(abs(fract(p.x / 0.42) - 0.5) * 0.42, abs(abs(p.y) - bw * 0.3));
        b *= 1.0 - 0.65 * (1.0 - smoothstep(0.0022, 0.0034 + px.y, length(n))) * step(px.y, 0.004);
    }
    b *= mix(0.14, 1.0, j);
    rough = mix(0.9, rough, j);
    var o = mt(b, h, clamp(rough, 0.14, 0.95));
    o.ao = mix(0.45, 1.0, j);
    return o;
}

// ------------------------------------------------------------------ walls and ceilings

// What the years do to lime plaster: a square made good with a whiter coat, hair cracks where the frame behind it
// worked, and chips down to the brown clay under it. One of each at most in a cell, drawn clear of the cell's edges.
fn old_plaster(uv: vec2f, px: vec2f, o: ptr<function, Mt>) {
    let fw = max(px.x, px.y);
    let q0 = uv / vec2f(1.9, 1.5) + 0.37;
    let c0 = floor(q0);
    if (rh(c0, 421u) < 0.42) {
        let half = vec2f(0.24 + 0.30 * rh(c0, 422u), 0.16 + 0.24 * rh(c0, 423u));
        let e = abs((q0 - c0 - 0.5) * vec2f(1.9, 1.5) - vec2f(rh(c0, 424u) - 0.5, rh(c0, 425u) - 0.5) * 0.4) - half;
        let d = length(max(e + 0.08, vec2f(0.0))) + min(max(e.x, e.y) + 0.08, 0.0) - 0.08 + 0.085 * vn(uv * 3.1, 426u) + 0.022 * vn(uv * 13.0, 427u) + 0.006 * vn(uv * 41.0, 428u);
        let k = 1.0 - smoothstep(-0.022 - fw, 0.012 + fw, d);
        // (its edge feathered out with the float: a faint darker rim that caught the dirt)
        let rim = 1.0 - smoothstep(0.0, 0.012 + fw, abs(d));
        (*o).alb *= mix(vec3f(1.0), vec3f(1.15, 1.17, 1.19), k) * (1.0 - 0.07 * rim);
        (*o).h += 0.0005 * k;
    }
    // cracks: from a corner of the cell across it, jagged, thick at the start and closing
    let q1 = uv / vec2f(1.25, 1.15) + vec2f(0.13, 0.61);
    let c1 = floor(q1);
    if (rh(c1, 431u) < 0.40) {
        let p = (q1 - c1 - 0.5) * vec2f(1.25, 1.15);
        let a = 0.5 + 0.95 * rh(c1, 432u) + select(0.0, 1.6, rh(c1, 433u) > 0.5);
        let t = vec2f(cos(a), sin(a));
        let len = 0.30 + 0.22 * rh(c1, 434u);
        let s = dot(p, t);
        let id = c1.x * 7.3 + c1.y * 3.1;
        let jag = 0.055 * vn(vec2f(s * 3.1, id), 435u) + 0.018 * vn(vec2f(s * 13.0, id), 436u) + 0.006 * vn(vec2f(s * 47.0, id), 437u);
        let d = abs(p.x * t.y - p.y * t.x + jag);
        let open = 0.0011 * (1.0 - smoothstep(-len, len, s)) * (0.6 + 0.6 * vn(vec2f(s * 21.0, id), 438u)) + 0.0002;
        let on = step(-len, s) * step(s, len);
        var crack = on * (1.0 - smoothstep(open, open + 0.0006 + fw, d)) * min(1.0, 1.6 * open / fw);
        // one branch off it
        let s2 = s + 0.35 * len;
        let b = abs(p.x * t.y - p.y * t.x + jag - 0.62 * s2 - 0.012 * vn(vec2f(s2 * 17.0, id), 439u));
        let o2 = 0.0006 * (1.0 - s2 / (0.7 * len));
        crack = max(crack, step(0.0, s2) * step(s2, 0.7 * len) * (1.0 - smoothstep(o2, o2 + 0.0006 + fw, b)) * min(1.0, 1.6 * o2 / fw));
        (*o).alb *= 1.0 - 0.72 * crack;
        (*o).h -= 0.0012 * crack;
    }
    // chips
    let q2 = uv / vec2f(0.62, 0.55);
    let c2 = floor(q2);
    if (rh(c2, 441u) < 0.17) {
        let p = (q2 - c2 - 0.3 - 0.4 * vec2f(rh(c2, 442u), rh(c2, 443u))) * vec2f(0.62, 0.55);
        let big = rh(c2, 444u);
        let r = 0.007 + 0.036 * big * big * big;
        let d = length(p * vec2f(1.0, 0.75 + 0.6 * rh(c2, 445u))) - r + r * 0.55 * vn(p / r * 0.9 + c2 * 3.3, 446u) + 0.003 * vn(p * 160.0, 447u);
        let k = 1.0 - smoothstep(-0.0008 - 0.5 * fw, 0.0008 + 0.5 * fw, d);
        // the broken edge shows the coat's clean white
        let edge = (1.0 - smoothstep(0.0, 0.003 + fw, abs(d - 0.001))) * (1.0 - k);
        (*o).alb = mix((*o).alb * (1.0 + 0.22 * edge), vec3f(0.205, 0.150, 0.100) * (1.0 + 0.3 * vn(uv * 90.0, 448u)), k);
        (*o).h -= 0.004 * k;
    }
}

// Two coats by roller: a fine stipple, a hand's breadth of unevenness, rubs over the skirting. kind 4: old plaster laid
// on by hand and limewashed. layer 1: eggshell or gloss that wipes clean (dados).
fn wall_paint(uv: vec2f, base: vec3f, px: vec2f, layer: u32, kind: u32) -> Mt {
    let y = uv.y + ROOM_WALL_V;
    if (kind == 4u) {
        let lay = vn(uv * vec2f(1.5, 2.1), 331u);
        let tr = rn(uv + 0.05 * lay, vec2f(9.0, 14.0), 332u, px);
        let grit = rn(uv, vec2f(190.0), 333u, px);
        var o = mt(base * (1.0 + 0.045 * lay + 0.03 * tr + 0.03 * grit), 0.0028 * lay + 0.0007 * tr + 0.00012 * grit, 0.93);
        // (matt as chalk: with the usual 4 % of sheen soot on it stayed brown by the fire)
        o.f0 = 0.012;
        // strokes of the trowel: long flat sweeps one over the other (ridges at their edges looked like lines on a map)
        let sw = vec2f(uv.x * 0.94 + uv.y * 0.34, uv.y * 0.94 - uv.x * 0.34) + 0.10 * vn(uv * 1.3, 347u);
        let stroke = vn(sw * vec2f(1.7, 7.5), 348u);
        o.alb *= 1.0 + 0.05 * stroke;
        o.h += 0.0013 * stroke;
        o.alb *= mix(vec3f(0.84, 0.82, 0.78), vec3f(1.0), smoothstep(-0.05, 0.5, y));
        if (y < 12.0) {
            // years of fire and candle smoke hang under the ceiling, shoulders and benches rub the wall below, and patches
            // laid later have dried another white
            let drift = vn(uv * vec2f(0.45, 0.7), 344u);
            let patch_ = smoothstep(0.24, 0.30, vn(uv * vec2f(0.8, 0.9) + 0.12 * lay, 345u) + 0.02 * tr);
            let smoke = smoothstep(1.35, 2.7, y + 0.45 * drift);
            o.alb *= mix(vec3f(1.0), vec3f(0.66, 0.57, 0.45), 0.75 * smoke);
            let worn = smoothstep(0.30, 0.55, y) * (1.0 - smoothstep(0.95, 1.45, y + 0.2 * drift));
            o.alb *= 1.0 - worn * (0.10 + 0.14 * smudge(uv, 346u, px));
            o.alb *= mix(vec3f(1.0), vec3f(1.09, 1.08, 1.06), patch_ * (1.0 - 0.6 * smoke));
            o.alb *= 1.0 + 0.07 * drift;
            old_plaster(uv, px, &o);
        }
        return o;
    }
    let glossy = layer == 1u;
    let flat_ = vnoise_d(uv * vec2f(0.9, 0.7), 334u).x;
    let peel = rn(uv, vec2f(150.0, 135.0), 335u, px);
    let nap = rn(uv, vec2f(520.0), 336u, px);
    var b = base * (1.0 + 0.008 * flat_ + 0.012 * peel + 0.01 * nap);
    var rough = select(0.86, 0.36, glossy);
    let h = 0.0004 * flat_ + select(0.00005, 0.00007, glossy) * peel + 0.000012 * nap;
    if (y > 60.0) {
        // a ceiling (interior.rs lays its v far above any wall's): coats rolled on in lanes that dried unevenly, boards
        // whose filled joints stand out a hair, a little dust and smoke
        let lane = vn(uv * vec2f(0.35, 3.3), 371u);
        let cloud = vn(uv * vec2f(0.42, 0.37), 372u) + 0.5 * vn(uv * 1.3, 373u);
        let e = abs(fract(uv / vec2f(2.4, 1.2)) - 0.5) * vec2f(2.4, 1.2);
        let seam = 1.0 - smoothstep(0.03, 0.09, min(1.2 - e.x, 0.6 - e.y));
        b *= (1.0 + 0.016 * lane + 0.030 * cloud) * mix(vec3f(1.0), vec3f(0.985, 0.975, 0.955), smoothstep(0.0, 0.9, cloud));
        b *= 1.0 - 0.014 * seam;
        return mt(b, h + 0.0009 * vn(uv * 1.7, 374u) + 0.0004 * seam, rough);
    }
    // hands and shoulders polish a wall, shoes and brooms mark its foot
    if (y > -0.05 && y < 2.2) {
        let sm = smudge(uv, 337u, px);
        rough += (select(-0.05, 0.05, glossy)) * sm;
        // (greyer where hands and chair backs reach)
        let used = smoothstep(0.45, 0.8, y) * (1.0 - smoothstep(1.05, 1.5, y + 0.25 * flat_));
        b *= mix(vec3f(1.0), vec3f(0.955, 0.945, 0.925), sm * (0.35 + 0.65 * used));
        let low = 1.0 - smoothstep(0.12, 0.55, y);
        if (low > 0.0) {
            let s = scuffs(uv, 338u, px) * low;
            b = mix(b, b * vec3f(0.55, 0.53, 0.50), s * 0.36) * (1.0 - 0.07 * low * low);
            rough += 0.1 * s;
        }
    }
    return mt(b, h, rough);
}

// How far inside a pointed leaf `q` is, metres: it starts at 0, runs `l` along `dir`, is `w` wide each way and bends off
// by `bend` at its tip.
fn petal(q: vec2f, dir: vec2f, l: f32, w: f32, bend: f32) -> f32 {
    let t = dot(q, dir) / l;
    let y = q.x * dir.y - q.y * dir.x;
    let k = clamp(t, 0.0, 1.0);
    return min(w * 4.0 * k * (1.0 - k) * (1.25 - 0.5 * k) - abs(y - bend * k * k), min(t, 1.0 - t) * l);
}

// Printed paper in drops 0.53 m wide. Layer: 0 a damask, 1 stripes, 2 sprigs, 3 plain with a woven face.
fn wallpaper(uv: vec2f, base: vec3f, px: vec2f, layer: u32) -> Mt {
    let fw = max(px.x, px.y);
    let fibre = rn(uv, vec2f(260.0, 420.0), 341u, px);
    var ink = 0.0;
    var col = base * vec3f(0.70, 0.71, 0.70);
    if (lum(base) < 0.12) { col = base * 1.6; }
    if (layer == 0u) {
        // a leafed medallion in an ogee frame, half a drop lower in each second column
        let w = 0.265;
        let hgt = 0.42;
        let cx = floor(uv.x / w);
        let q = vec2f(abs(fract(uv.x / w) - 0.5) * w, (fract(uv.y / hgt + 0.5 * f32(i32(cx) & 1)) - 0.5) * hgt);
        let far = smoothstep(0.012, 0.04, fw);
        if (far < 1.0) {
            let bud = petal(q - vec2f(0.0, -0.03), vec2f(0.0, 1.0), 0.105, 0.026, 0.0);
            let seam = abs(petal(q - vec2f(0.0, -0.016), vec2f(0.0, 1.0), 0.074, 0.015, 0.0)) - 0.0018;
            var leaf = petal(q - vec2f(0.0, -0.052), vec2f(0.86, 0.51), 0.082, 0.0095, -0.026);
            leaf = max(leaf, petal(q - vec2f(0.0, -0.056), vec2f(0.90, -0.44), 0.05, 0.008, 0.017));
            leaf = max(leaf, petal(q - vec2f(0.0, -0.045), vec2f(0.0, -1.0), 0.07, 0.0065, 0.0));
            leaf = max(leaf, petal(q - vec2f(0.0, 0.082), vec2f(0.5, 0.866), 0.034, 0.006, 0.012));
            let side = w * (0.25 + 0.2 * cos(q.y / hgt * 6.2832));
            let frame = 0.0032 + 0.0022 * cos(q.y * 6.2832 / 0.035) - abs(q.x - side) * 0.75;
            let blur = 0.0007 + fw * 0.6;
            ink = smoothstep(-blur, blur, max(max(min(bud, seam), leaf), frame));
        }
        ink = mix(ink, 0.27, far);
    } else if (layer == 1u) {
        let t = abs(fract(uv.x / 0.106) - 0.5) * 0.106;
        ink = smoothstep(-0.0006 - fw, 0.0006 + fw, 0.0265 - t);
        let pin = 1.0 - smoothstep(0.0006, 0.0016 + fw, abs(t - 0.034));
        ink = mix(ink, 0.5, smoothstep(0.03, 0.08, fw)) * 0.55 + pin * 0.5 * (1.0 - smoothstep(0.002, 0.006, fw));
    } else if (layer == 2u) {
        let row = floor(uv.y / 0.075);
        let c = vec2f(fract(uv.x / 0.15 + 0.5 * f32(i32(row) & 1)) - 0.5, fract(uv.y / 0.075) - 0.5) * vec2f(0.15, 0.075);
        // a five petalled flower on a stalk with two leaves
        let a = atan2(c.x, c.y - 0.008);
        let l = length(c - vec2f(0.0, 0.008));
        let bloom = 0.0062 + 0.0022 * cos(a * 5.0) - l;
        let eye = l - 0.0021;
        let q = vec2f(abs(c.x) - 0.0055, c.y + 0.010 - 0.6 * abs(c.x));
        let leaf = 0.0048 - length(q * vec2f(0.9, 2.4));
        let stalk = 0.0006 - max(abs(c.x), abs(c.y + 0.006) - 0.0085);
        ink = smoothstep(-0.0005 - fw, 0.0005 + fw, max(min(bloom, eye), max(leaf, stalk))) * (1.0 - smoothstep(0.006, 0.02, fw)) * 1.2;
    } else {
        ink = 0.25 + 0.3 * rn(uv, vec2f(30.0, 700.0), 342u, px) + 0.3 * rn(uv, vec2f(700.0, 30.0), 343u, px);
    }
    var b = mix(base, col, clamp(ink, 0.0, 1.0) * 0.6) * (1.0 + 0.03 * fibre + 0.02 * vn(uv * 0.8, 344u));
    // the butt joints of the drops, rubbed and faded a little
    let e = (0.5 - abs(fract(uv.x / 0.53) - 0.5)) * 0.53;
    b *= mix(0.88, 1.0, rj(e, 0.0011, px.x));
    let y = uv.y + ROOM_WALL_V;
    b *= 1.0 - 0.07 * (1.0 - smoothstep(0.1, 0.6, y));
    return mt(b, ink * 0.00005 + fibre * 0.00002, 0.80 - 0.18 * ink);
}

// Gloss and eggshell on wood: brush marks along u, the odd dull patch and chip
fn trim_paint(uv: vec2f, base: vec3f, px: vec2f) -> Mt {
    let br = rn(uv, vec2f(5.0, 520.0), 351u, px);
    let sag = rn(uv, vec2f(14.0, 40.0), 352u, px);
    let sm = smudge(uv, 353u, px);
    return mt(base * (1.0 + 0.006 * br - 0.02 * sm), 0.000004 * br + 0.000012 * sag, 0.30 + 0.12 * sm + 0.03 * br);
}

// Glazed wall tile. Layer: 0 0.15 m square, 1 0.2 x 0.1 bonded, 2 0.3 x 0.6 standing, 3 0.1 square.
fn wall_tile(uv: vec2f, base: vec3f, px: vec2f, layer: u32) -> Mt {
    var size = vec2f(0.15);
    if (layer == 1u) { size = vec2f(0.2, 0.1); }
    if (layer == 2u) { size = vec2f(0.3, 0.6); }
    if (layer == 3u) { size = vec2f(0.1); }
    let q = vec2f(uv.x, uv.y + ROOM_WALL_V) / size;
    let row = floor(q.y);
    let x = q.x + select(0.0, 0.5, layer == 1u && (i32(row) & 1) == 1);
    let id = vec2f(floor(x), row);
    let f = vec2f(fract(x), fract(q.y)) - 0.5;
    let e = (0.5 - abs(f)) * size;
    let d = min(e.x, e.y);
    let fw = max(px.x, px.y);
    let j = min(rj(e.x, 0.0026, px.x), rj(e.y, 0.0026, px.y));
    let r1 = rh(id, 361u);
    let r2 = rh(id, 362u);
    let ripple = rn(uv, vec2f(21.0, 17.0), 363u, px);
    let water = smudge(uv, 364u, px);
    var b = base * (0.965 + 0.06 * r1) * (1.0 + 0.01 * ripple);
    let grime = vn(uv * 1.7, 365u);
    let grout = mix(vec3f(0.50, 0.49, 0.46), vec3f(0.30, 0.28, 0.25), 0.5 + 0.5 * grime);
    b = mix(grout * (0.4 + 0.6 * lum(base)), b, j);
    // the edges are rounded and the glaze is never quite flat
    let edge = 1.0 - smoothstep(0.0012, 0.0050, d);
    let near = 1.0 - smoothstep(0.0015, 0.005, fw);
    let h = -0.0010 * edge * edge * near + 0.00010 * ripple;
    g_room_tilt = (vec2f(r1, r2) - 0.5) * 0.009;
    var o = mt(b, h, mix(0.88, 0.09 + 0.16 * water, j));
    o.ao = mix(0.75, 1.0, j);
    return o;
}

// Paint over block 0.44 x 0.215 or brick (kind 3): the joints show as soft furrows, the face is pitted
fn painted_block(uv: vec2f, base: vec3f, px: vec2f, brick_: bool) -> Mt {
    let size = select(vec2f(0.45, 0.225), vec2f(0.225, 0.075), brick_);
    let q = vec2f(uv.x, uv.y + ROOM_WALL_V) / size;
    let row = floor(q.y);
    let x = q.x + select(0.0, 0.5, (i32(row) & 1) == 1);
    let e = (0.5 - abs(vec2f(fract(x), fract(q.y)) - 0.5)) * size;
    let id = vec2f(floor(x), row);
    let r1 = rh(id, 371u);
    let near = 1.0 - smoothstep(0.004, 0.012, max(px.x, px.y));
    let furrow = 1.0 - min(rj(e.x, 0.009, px.x), rj(e.y, 0.009, px.y));
    let c = chip(uv, 0.0155, 372u, max(px.x, px.y));
    let pit = c.x * smoothstep(0.35, 1.0, c.y) * near;
    let grain = rn(uv, vec2f(270.0), 373u, px);
    let sm = smudge(uv, 374u, px);
    var b = base * (0.98 + 0.03 * r1) * (1.0 - 0.16 * furrow - 0.05 * pit + 0.015 * grain);
    let y = uv.y + ROOM_WALL_V;
    let low = 1.0 - smoothstep(0.1, 0.7, y);
    if (low > 0.0) {
        b = mix(b, b * vec3f(0.5, 0.48, 0.45), scuffs(uv, 375u, px) * low * 0.5) * (1.0 - 0.09 * low);
    }
    var o = mt(b, -0.0022 * furrow * near - 0.0002 * pit + 0.00009 * grain, 0.50 + 0.12 * sm);
    g_room_tilt = vec2f(0.0, (r1 - 0.5) * 0.006);
    o.ao = 1.0 - 0.3 * furrow - 0.04 * pit;
    return o;
}

// Mineral fibre tiles in a white T grid (layer: their side in cm): a shadow gap round each, pinholes and fissures
fn ceiling_tile(uv: vec2f, base: vec3f, px: vec2f, layer: u32) -> Mt {
    let side = max(f32(layer), 20.0) * 0.01;
    let q = uv / side;
    let id = floor(q);
    let e = (0.5 - abs(fract(q) - 0.5)) * side;
    let d = min(e.x, e.y);
    let fw = max(px.x, px.y);
    let blur = max(fw * 0.6, 0.0006);
    let tee = smoothstep(-blur, blur, 0.012 - d);
    let gap = (smoothstep(-blur, blur, d - 0.012) - smoothstep(-blur, blur, d - 0.019)) * (1.0 - smoothstep(0.006, 0.03, fw) * 0.4);
    let r = rh(id, 381u);
    // pinholes: one to a cell of 7 mm, some missing
    var hole = 0.0;
    let near = 1.0 - smoothstep(0.0018, 0.0045, fw);
    if (near > 0.0) {
        let c = uv / 0.0075;
        let ci = floor(c);
        let hh = hash2(i32(ci.x), i32(ci.y), 382u);
        let at = vec2f(f32(hh & 255u), f32((hh >> 8u) & 255u)) / 255.0 * 0.6 + 0.2;
        let rad = 0.0004 + 0.0011 * f32((hh >> 16u) & 255u) / 255.0;
        hole = (1.0 - smoothstep(rad - fw * 0.5, rad + fw * 0.5 + 0.0003, length(fract(c) - at) * 0.0075)) * step(0.35, f32(hh >> 24u) / 255.0) * near;
    }
    let turn = select(uv, uv.yx, r > 0.5);
    let bent = turn + 0.004 * vec2f(vn(turn * 90.0, 387u), vn(turn * 110.0, 388u));
    let fi = abs(vn(bent * vec2f(41.0, 130.0), 383u));
    let fiss = (1.0 - smoothstep(0.02, 0.10 + fw * 60.0, fi)) * smoothstep(0.25, 0.6, vn(bent * vec2f(37.0, 58.0), 384u)) * (1.0 - smoothstep(0.002, 0.006, fw));
    let dark = max(hole, fiss * 0.7) * (1.0 - tee);
    var b = base * (0.955 + 0.045 * r) * (1.0 + 0.02 * rn(uv, vec2f(300.0), 385u, px));
    b *= mix(0.965, 1.0, 1.0 - smoothstep(0.002, 0.006, fw)) * (1.0 - 0.55 * dark);
    // a leak once dried on one tile in a hundred
    if (r > 0.99) {
        let l = length(fract(q) - 0.4) * side + 0.05 * vn(uv * 9.0, 386u);
        b *= mix(vec3f(1.0), vec3f(0.80, 0.70, 0.54), smoothstep(0.03, 0.0, abs(l - 0.13)) * 0.6 + 0.25 * step(l, 0.13));
    }
    b = mix(b, vec3f(0.78, 0.78, 0.77), tee);
    b *= 1.0 - 0.72 * gap;
    var o = mt(b, -0.0012 * dark - 0.005 * gap - 0.002 * (1.0 - tee), mix(0.95, 0.42, tee));
    o.ao = 1.0 - 0.6 * gap;
    return o;
}

// ------------------------------------------------------------------ floors

// One chip in each cell of side `s`: x how much of the pixel it covers, y which one
fn chip(p: vec2f, s: f32, seed: u32, fw: f32) -> vec2f {
    let c = p / s;
    let i = floor(c);
    let h = hash2(i32(i.x), i32(i.y), seed);
    let a = f32(h & 255u) / 255.0;
    let b = f32((h >> 8u) & 255u) / 255.0;
    let k = f32((h >> 16u) & 255u) / 255.0;
    let q0 = c - i - 0.5 - (vec2f(a, b) - 0.5) * 0.3;
    let t = k * 6.2832;
    let cs = vec2f(cos(t), sin(t));
    let q = abs(vec2f(q0.x * cs.x + q0.y * cs.y, q0.y * cs.x - q0.x * cs.y));
    let d = max(q.x * 0.8 + q.y * 0.62, q.y * 1.25);
    let rad = 0.16 + 0.17 * fract(k * 17.0);
    let f = fw / s;
    let m = smoothstep(rad + 0.03 + f * 0.6, rad - 0.03 - f * 0.6, d);
    return vec2f(mix(m, 0.28, smoothstep(0.35, 0.9, f)), f32(h >> 24u) / 255.0);
}

// Marble chips in cement ground flat. Layer: the panels' side in dm, between brass strips (0: none).
fn terrazzo(uv: vec2f, base: vec3f, px: vec2f, layer: u32) -> Mt {
    let fw = max(min(px.x, px.y), max(px.x, px.y) * 0.5);
    var b = base * (0.96 + 0.05 * rn(uv, vec2f(35.0), 391u, px));
    for (var k = 0u; k < 3u; k++) {
        let s = array<f32, 3>(0.0065, 0.013, 0.021)[k];
        let c = chip(uv + f32(k) * 0.37, s, 392u + k, fw);
        let shade_ = c.y * c.y;
        var col = mix(base * 0.42, min(base * 1.35 + 0.10, vec3f(0.82)), smoothstep(0.15, 0.75, c.y));
        col = mix(col, base * vec3f(0.95, 0.70, 0.52), step(0.86, c.y));
        let far = smoothstep(0.35, 0.9, fw / s);
        b = mix(b, mix(col, base, far), c.x);
    }
    let sm = smudge(uv * 0.6, 396u, px);
    let polish = rn(uv, vec2f(1.1), 397u, px);
    var o = mt(b, 0.00025 * vn(uv * vec2f(1.3, 1.7), 398u), 0.15 + 0.12 * sm + 0.05 * polish);
    if (layer > 0u) {
        let side = f32(layer) * 0.1;
        let e = (0.5 - abs(fract(uv / side) - 0.5)) * side;
        let st = 1.0 - min(rj(e.x, 0.004, px.x), rj(e.y, 0.004, px.y));
        o.alb = mix(o.alb, vec3f(0.34, 0.25, 0.12), st);
        o.f0 = mix(0.04, 0.5, st);
        g_metal = mix(vec3f(1.0), vec3f(1.30, 0.97, 0.52), st);
        o.rough = mix(o.rough, 0.3, st);
    }
    return o;
}

// Honed or polished stone: clouds, a net of veins, crystals. `side` > 0: slabs of that size with fine joints.
fn room_stone(uv: vec2f, base_in: vec3f, px: vec2f, side: f32, worn: bool, check: bool) -> Mt {
    var base = base_in;
    var p = uv;
    var j = 1.0;
    var tone = 0.0;
    if (side > 0.0) {
        let q = uv / side;
        let id = floor(q);
        let e = (0.5 - abs(fract(q) - 0.5)) * side;
        j = min(rj(e.x, 0.002, px.x), rj(e.y, 0.002, px.y));
        tone = rh(id, 401u) - 0.5;
        g_room_tilt = vec2f(tone, rh(id, 402u) - 0.5) * 0.0022;
        p = select(uv, uv.yx, tone > 0.0) + id * 3.7;
        if (check && ((i32(id.x) + i32(id.y)) & 1) == 1) { base = vec3f(0.035, 0.036, 0.038); }
    }
    let warp = vec2f(vn(p * 1.9, 403u), vn(p * 1.9 + 9.1, 403u));
    let cloud = vn(p * 3.1 + warp * 0.9, 404u);
    // a vein runs where the noise crosses nothing: frayed by finer noise, thick here and gone there
    let fray = vec2f(rn(p, vec2f(19.0), 410u, px), rn(p, vec2f(47.0), 420u, px));
    let v1 = vnoise_d(p * vec2f(1.1, 3.0) + warp * 0.9 + fray * vec2f(0.05, 0.10), 405u);
    let v2 = vnoise_d(p * vec2f(3.1, 7.5) + warp * 1.7 + fray * vec2f(0.10, 0.16), 406u);
    let fw = max(px.x, px.y);
    // (not round the hills and hollows of the noise, where the crossing closes on itself)
    let run = smoothstep(vec2f(0.5, 1.2), vec2f(1.6, 3.6), vec2f(length(v1.yz * vec2f(1.1, 3.0)), length(v2.yz * vec2f(3.1, 7.5))));
    let t1 = abs(v1.x) / (length(v1.yz * vec2f(1.1, 3.0)) + 0.5);
    let t2 = abs(v2.x) / (length(v2.yz * vec2f(3.1, 7.5)) + 1.0);
    let vein = (1.0 - smoothstep(0.0, 0.004 + 0.022 * max(cloud, 0.0) + fw, t1)) * smoothstep(-0.25, 0.45, warp.x) * run.x + (1.0 - smoothstep(0.0, 0.0025 + fw, t2)) * 0.45 * smoothstep(0.0, 0.6, warp.y) * run.y;
    let cry = rn(uv, vec2f(330.0), 407u, px);
    let light = lum(base) > 0.16;
    var b = base * (1.0 + 0.10 * tone + 0.055 * cloud + 0.05 * cry);
    b = mix(b, select(base * 1.9 + 0.05, base * vec3f(0.60, 0.59, 0.60), light), clamp(vein, 0.0, 1.0) * select(select(0.16, 0.42, side > 0.0), 0.07, worn));
    let sm = smudge(uv * 0.7, 408u, px);
    b *= mix(0.45, 1.0, j);
    let polished = select(0.34, 0.15, side > 0.0);
    if (worn) {
        let dip = rn(uv, vec2f(8.0, 9.0), 409u, px);
        // mud and spilt ale trodden in, less where most feet go
        let dirt = smoothstep(-0.35, 0.65, vn(uv * 0.75, 411u) + 0.45 * vn(uv * 2.7, 412u) + 0.2 * dip);
        let spot = smoothstep(0.15, 0.75, rn(uv, vec2f(5.0, 5.5), 413u, px) + 0.35 * rn(uv, vec2f(17.0, 19.0), 414u, px));
        b *= mix(vec3f(1.0), vec3f(0.64, 0.58, 0.50), dirt) * (1.0 - 0.16 * spot);
        return mt(b * (1.0 + 0.05 * dip), 0.0011 * cloud + 0.0006 * dip + 0.0001 * cry, 0.60 - 0.14 * sm + 0.05 * cry);
    }
    return mt(b, 0.0, mix(0.8, polished + 0.13 * sm + 0.04 * cry, j));
}

// Fired tile on a floor (layer: its side in cm). `quarry`: unglazed clay, every one its own red.
fn floor_tile(uv: vec2f, base: vec3f, px: vec2f, layer: u32, quarry: bool, check: bool) -> Mt {
    let side = max(f32(layer), 3.0) * 0.01;
    let q = uv / side;
    let id = floor(q);
    let f = fract(q) - 0.5;
    let e = (0.5 - abs(f)) * side;
    let d = min(e.x, e.y);
    let w = select(select(0.003, 0.002, side < 0.12), 0.006, quarry);
    let j = min(rj(e.x, w, px.x), rj(e.y, w, px.y));
    let r1 = rh(id, 411u);
    let r2 = rh(id, 412u);
    let p = uv + id * 1.37;
    // (the second colour of a chequered floor is always near black)
    let black = check && ((i32(id.x) + i32(id.y)) & 1) == 1;
    var b = select(base, vec3f(0.027, 0.026, 0.026), black);
    if (check) { b = mix(b, base * 0.52, smoothstep(0.35, 0.9, max(px.x, px.y) / side)); }
    var rough = 0.0;
    var h = 0.0;
    g_room_tilt = (vec2f(r1, r2) - 0.5) * select(0.0022, 0.006, quarry);
    let near = 1.0 - smoothstep(0.0008, 0.003, max(px.x, px.y));
    let sm = smudge(uv * 0.8, 413u, px);
    if (quarry) {
        let burn = vn(p * vec2f(7.0, 9.0), 414u);
        let grit = rn(p, vec2f(260.0), 415u, px);
        b *= mix(vec3f(0.80, 0.76, 0.74), vec3f(1.16, 1.12, 1.06), r1) * (1.0 + 0.07 * burn + 0.07 * grit);
        rough = 0.50 + 0.14 * sm + 0.06 * grit;
        h += 0.00007 * grit + 0.0002 * burn;
    } else {
        let cloud = vn(p * vec2f(4.2, 6.0), 416u) + 0.5 * rn(p, vec2f(17.0, 13.0), 417u, px);
        let speck = rn(p, vec2f(330.0), 418u, px);
        b *= (0.975 + 0.05 * r1) * (1.0 + 0.035 * cloud + 0.035 * speck);
        rough = 0.15 + 0.15 * sm + 0.03 * cloud;
        h += 0.00005 * cloud;
    }
    h -= 0.0009 * (1.0 - smoothstep(w * 0.5, w * 0.5 + 0.003, d)) * near;
    let grime = vn(uv * 0.9, 419u);
    let grout = mix(vec3f(0.34, 0.33, 0.31), vec3f(0.17, 0.155, 0.14), 0.5 + 0.5 * grime) * (0.45 + 0.9 * lum(base));
    var o = mt(mix(grout, b, j), h, mix(0.92, rough, j));
    o.ao = mix(0.7, 1.0, j);
    return o;
}

// Sheet vinyl (chips in a ground, welded seams every 2 m, buffed) and linoleum (`lino`: marbled, softer)
fn floor_sheet(uv: vec2f, base: vec3f, px: vec2f, lino: bool) -> Mt {
    let fw = max(min(px.x, px.y), max(px.x, px.y) * 0.5);
    var b = base;
    if (lino) {
        let w = vec2f(vn(uv * vec2f(9.0, 5.0), 421u), vn(uv * vec2f(8.0, 6.0) + 5.0, 422u));
        let m1 = rn(uv + w * 0.035, vec2f(13.0, 46.0), 423u, px);
        let m2 = rn(uv + w * 0.02, vec2f(38.0, 120.0), 424u, px);
        b *= 1.0 + 0.055 * m1 + 0.075 * m2;
    } else {
        let k1 = 1.0 - smoothstep(0.35, 0.9, fw / 0.0085);
        let k2 = 1.0 - smoothstep(0.35, 0.9, fw / 0.0048);
        if (k1 > 0.0) {
            let c1 = chip(uv, 0.0085, 425u, fw);
            b = mix(b, base * mix(0.70, 1.28, step(0.45, c1.y)), c1.x * k1 * 0.65);
        }
        if (k2 > 0.0) {
            let c2 = chip(uv + 0.21, 0.0048, 426u, fw);
            b = mix(b, base * mix(0.62, 1.22, c2.y), c2.x * k2 * 0.5);
        }
    }
    let seam = rj((0.5 - abs(fract(uv.x / 2.0 + 0.25) - 0.5)) * 2.0, 0.0035, px.x);
    b *= mix(0.80, 1.0, seam);
    // a machine buffs it in wide arcs; heels leave short black marks
    let arc = rn(vec2f(length(uv - vec2f(3.1, -47.0)), 0.3), vec2f(5.0, 1.0), 427u, px);
    let worn = smoothstep(-0.4, 0.6, vn(uv * 0.55, 428u));
    let sm = smudge(uv * 0.5, 429u, px);
    let heel = scuffs(vec2f(uv.x + 0.5 * uv.y, uv.y - 0.35 * uv.x) * 0.8, 430u, px);
    b *= (1.0 - 0.035 * worn) * (1.0 - 0.22 * heel);
    let sub = vnoise_d(uv * vec2f(1.4, 1.1), 431u).x + 0.3 * rn(uv, vec2f(6.0), 432u, px);
    return mt(b, 0.0004 * sub, select(0.28, 0.38, lino) + 0.09 * worn + 0.10 * sm + 0.035 * arc);
}

// Cut pile, or tiles of loop pile laid in turn (layer: their side in cm)
fn carpet(uv: vec2f, base: vec3f, px: vec2f, layer: u32, tile_: bool) -> Mt {
    let fw = max(px.x, px.y);
    var p = uv;
    var b = base;
    var j = 1.0;
    var q = px;
    var turned = false;
    if (tile_) {
        let side = max(f32(layer), 20.0) * 0.01;
        let id = floor(uv / side);
        let e = (0.5 - abs(fract(uv / side) - 0.5)) * side;
        turned = ((i32(id.x) + i32(id.y)) & 1) == 1;
        if (turned) { p = uv.yx; q = px.yx; }
        j = min(rj(e.x, 0.0016, px.x), rj(e.y, 0.0016, px.y));
        // seen along or across its rows a tile looks lighter or darker, and each comes from another box
        b *= select(1.035, 0.955, turned) * (0.97 + 0.06 * rh(id, 441u));
        p += id * 0.77;
    }
    var tuft = 0.0;
    var yarn = 0.0;
    if (tile_) {
        let rows = sin(p.x * 1700.0) * (1.0 - smoothstep(0.0010, 0.0019, q.x));
        tuft = 0.45 * rows + 0.6 * rn(p, vec2f(270.0, 190.0), 442u, q);
        yarn = rn(p, vec2f(240.0, 34.0), 443u, q) + 0.3 * rn(p, vec2f(60.0, 17.0), 444u, q);
    } else {
        tuft = 0.6 * rn(p, vec2f(210.0), 445u, q) + 0.5 * rn(p, vec2f(480.0), 446u, q);
        yarn = 0.8 * rn(p, vec2f(90.0), 447u, q);
        // the pile lies this way and that where people have walked
        let lay = vnoise_d(uv * 1.5, 448u).x + 0.5 * rn(uv, vec2f(5.5), 449u, px);
        b *= 1.0 + 0.07 * smoothstep(-0.25, 0.25, lay) - 0.035;
    }
    let worn = smoothstep(0.1, 0.8, vn(uv * 0.5, 450u));
    b *= (1.0 + 0.22 * tuft) * (1.0 + 0.13 * yarn) * (1.0 - 0.07 * worn);
    b = mix(b, vec3f(lum(b)), 0.12 * worn) * mix(0.62, 1.0, j);
    var o = mt(b, 0.00055 * tuft + 0.00012 * yarn, 0.97);
    o.f0 = 0.025;
    o.ao = (0.88 + 0.12 * clamp(0.5 + tuft, 0.0, 1.0)) * mix(0.8, 1.0, j);
    g_room_sheen = 0.22;
    return o;
}

// Kinds on concrete: 0 floated screed, 1 epoxy or floor paint, 2 a painted or limewashed soffit
fn room_concrete(uv: vec2f, base: vec3f, px: vec2f, kind: u32) -> Mt {
    let big = vn(uv * 0.6, 461u);
    let mid_ = rn(uv, vec2f(3.1, 3.7), 462u, px);
    let grit = rn(uv, vec2f(240.0), 463u, px);
    if (kind == 2u) {
        let hole = chip(uv, 0.047, 464u, max(px.x, px.y));
        let pit = hole.x * smoothstep(0.55, 1.0, hole.y) * 0.6;
        let board = rj((0.5 - abs(fract(uv.x / 1.2) - 0.5)) * 1.2, 0.004, px.x);
        return mt(base * (1.0 + 0.02 * mid_ + 0.02 * grit) * (1.0 - 0.3 * pit) * mix(0.86, 1.0, board), 0.0004 * mid_ - 0.0012 * pit + 0.00005 * grit, 0.88);
    }
    let side = 3.0;
    let e = (0.5 - abs(fract(uv / side) - 0.5)) * side;
    let heel = scuffs(vec2f(uv.x - 0.4 * uv.y, uv.y + 0.6 * uv.x) * 0.6, 465u, px);
    let sm = smudge(uv * 0.5, 466u, px);
    if (kind == 1u) {
        let peel = rn(uv, vec2f(26.0, 31.0), 467u, px);
        var b = base * (1.0 + 0.02 * mid_ - 0.03 * smoothstep(0.0, 0.7, big)) * (1.0 - 0.22 * heel);
        return mt(b, 0.000025 * peel + 0.0005 * big, 0.17 + 0.12 * sm + 0.05 * smoothstep(0.0, 0.7, big));
    }
    // hairline cracks, saw cuts every 3 m, darker where it was wet or oily
    let cr = vnoise_d(uv * vec2f(0.42, 0.55) + 0.12 * vec2f(mid_, vn(uv * 7.0, 468u)), 469u);
    let fw = max(px.x, px.y);
    let line = (1.0 - smoothstep(0.0, 0.0006 + fw * 0.5, abs(cr.x) / (length(cr.yz * vec2f(0.42, 0.55)) + 0.25))) * smoothstep(0.1, 0.5, big) * min(0.0012 / max(fw, 0.0012), 1.0);
    let cut = min(rj(e.x, 0.004, px.x), rj(e.y, 0.004, px.y));
    let stain = smoothstep(0.1, 0.9, vn(uv * vec2f(1.3, 1.1) + 0.25 * mid_, 470u));
    let trowel = rn(vec2f(length(uv - vec2f(1.7, -48.5)), uv.x), vec2f(70.0, 2.0), 471u, px);
    var b = base * (1.0 + 0.07 * big + 0.05 * mid_ + 0.035 * grit + 0.025 * trowel) * (1.0 - 0.18 * stain) * (1.0 - 0.18 * heel);
    b *= (1.0 - 0.55 * line) * mix(0.5, 1.0, cut);
    return mt(b, 0.00004 * grit + 0.0004 * big - 0.0005 * line, clamp(0.55 - 0.13 * sm + 0.08 * grit - 0.15 * stain, 0.2, 0.9));
}

// ------------------------------------------------------------------ cloth, leather, plastic, paper, metal

// The creases of cloth that has been sat on: x their height in metres (soft folds a hand long, in some
// places and not in others), y how much darker the hollows beside them are.
fn creases(uv: vec2f) -> vec2f {
    let bend = vec2f(vn(uv * 3.1, 521u), vn(uv * 3.1 + 7.0, 522u)) * 0.10;
    let p = uv + bend;
    let a = 1.0 - smoothstep(0.0, 0.8, abs(vn(vec2f(p.x * 0.8 + p.y * 0.6, (p.y * 0.8 - p.x * 0.6) * 2.6) * 4.2, 523u)));
    let b = 1.0 - smoothstep(0.0, 0.75, abs(vn(vec2f(p.x * 0.5 - p.y * 0.87, (p.y * 0.5 + p.x * 0.87) * 2.4) * 5.6, 524u)));
    let here = smoothstep(-0.15, 0.45, vn(uv * 2.6, 525u));
    let c = (a * a * (3.0 - 2.0 * a) + 0.6 * b * b * (3.0 - 2.0 * b)) * here;
    return vec2f(0.0010 * c, 0.07 * (here * 0.5 - c * 0.5));
}

fn weave(uv: vec2f, base: vec3f, px: vec2f, rough: f32) -> Mt {
    // plain weave, 2.2 mm to a pair of threads; slubs run along both ways
    let fw = max(px.x, px.y);
    let near = 1.0 - smoothstep(0.0005, 0.0013, fw);
    let a = uv * 2856.0;
    let over = sin(a.x) * sin(a.y);
    let th = (over * 0.5 + 0.25 * (cos(a.x * 2.0) + cos(a.y * 2.0))) * near;
    let sl = rn(uv, vec2f(18.0, 440.0), 481u, px) + rn(uv, vec2f(440.0, 18.0), 482u, px);
    let mott = rn(uv, vec2f(75.0), 483u, px);
    let b = base * (1.0 + 0.12 * th + 0.10 * sl + 0.05 * mott + 0.03 * vn(uv * 3.0, 484u));
    // (upholstery and curtains lie in folds; what is stretched over a board does not: `stretched` in furniture.rs)
    var cr = vec2f(0.0);
    if (rough < 0.97) { cr = creases(uv); }
    var o = mt(b * (1.0 - cr.y), 0.00011 * th + 0.00005 * sl + cr.x, rough);
    o.f0 = 0.03;
    g_room_sheen = 0.3;
    return o;
}

fn knit(uv: vec2f, base: vec3f, px: vec2f) -> Mt {
    let near = 1.0 - smoothstep(0.0008, 0.0018, max(px.x, px.y));
    let x = uv.x / 0.0055;
    let u = abs(fract(x) - 0.5);
    let v = fract(uv.y / 0.0048 + u * 1.3);
    let loop_ = (sin(v * 3.14159) * (1.0 - pow(abs(u * 4.0 - 1.0), 2.0)) - 0.35) * near;
    let fuzz = rn(uv, vec2f(380.0), 485u, px);
    var o = mt(base * (1.0 + 0.30 * loop_ + 0.10 * fuzz + 0.05 * vn(uv * 5.0, 486u)), 0.0007 * loop_ + 0.00004 * fuzz, 0.95);
    o.f0 = 0.03;
    g_room_sheen = 0.35;
    return o;
}

fn velvet(uv: vec2f, base: vec3f, px: vec2f) -> Mt {
    // brushed one way and the other
    let lay = vn(uv * vec2f(3.1, 2.3), 487u) + 0.5 * rn(uv, vec2f(11.0, 7.5), 488u, px) + 0.25 * rn(uv, vec2f(29.0, 21.0), 490u, px);
    let pile = rn(uv, vec2f(600.0), 489u, px);
    var o = mt(base * (0.78 + 0.16 * smoothstep(-0.6, 0.6, lay) + 0.08 * pile), 0.00004 * pile + 0.0004 * lay, 0.9);
    o.f0 = 0.03;
    g_room_sheen = 1.0;
    return o;
}

fn leather(uv: vec2f, base: vec3f, px: vec2f, rough: f32) -> Mt {
    // pebbled: the dark net between the pebbles is where two noises cross zero
    let n1 = rn(uv, vec2f(310.0), 491u, px);
    let n2 = rn(uv.yx + 0.7, vec2f(390.0), 492u, px);
    let peb = min(abs(n1), abs(n2)) + 0.35 * abs(n1 + n2);
    let sag = vn(uv * vec2f(9.0, 7.0), 493u) + 0.4 * rn(uv, vec2f(31.0, 24.0), 494u, px);
    let worn = smoothstep(-0.2, 0.9, vn(uv * vec2f(4.0, 3.0), 495u));
    let b = base * (0.88 + 0.30 * peb) * (1.0 + 0.05 * sag) * (1.0 + 0.10 * worn);
    let cr = creases(uv * 0.8);
    return mt(b * (1.0 - cr.y), 0.00016 * peb + 0.0006 * sag + 0.7 * cr.x, clamp(rough + 0.12 * worn - 0.12 * peb, 0.2, 0.9));
}

fn laminate(uv: vec2f, base: vec3f, px: vec2f, rough: f32) -> Mt {
    let tex = rn(uv, vec2f(420.0), 501u, px);
    let print = rn(uv, vec2f(48.0, 55.0), 502u, px) + 0.8 * rn(uv, vec2f(210.0), 503u, px);
    let sm = smudge(uv, 504u, px);
    return mt(base * (1.0 + 0.025 * print), 0.000012 * tex, clamp(rough * 0.78 + 0.12 * sm + 0.03 * tex, 0.10, 0.95));
}

fn paper(uv: vec2f, base: vec3f, px: vec2f) -> Mt {
    let f = rn(uv, vec2f(380.0, 520.0), 505u, px);
    return mt(base * (1.0 + 0.025 * f + 0.02 * vn(uv * 13.0, 506u)), 0.00001 * f + 0.0002 * vn(uv * vec2f(9.0, 6.0), 507u), 0.86);
}

// what `plain` gives without a kind: by its roughness cloth, matt stuff, moulded plastic and powder coat, or lacquer
fn room_plain(uv: vec2f, base: vec3f, px: vec2f, r: f32) -> Mt {
    if (r >= 0.93) { return weave(uv, base, px, min(r, 0.96)); }
    let sm = smudge(uv, 511u, px);
    if (r >= 0.45) {
        let g1 = rn(uv, vec2f(620.0), 512u, px);
        let g2 = rn(uv, vec2f(280.0), 513u, px);
        return mt(base * (1.0 + 0.02 * g1 - 0.02 * sm), 0.000014 * g1 + 0.000016 * g2, clamp(r + 0.10 * sm - 0.04 + 0.04 * g1, 0.1, 1.0));
    }
    let wave = rn(uv, vec2f(16.0, 19.0), 514u, px);
    var o = mt(base * (1.0 - 0.012 * sm), 0.000035 * wave, clamp(r - 0.03 + 0.13 * sm, 0.05, 1.0));
    o.f0 = mix(0.05, 0.04, smoothstep(0.2, 0.4, r));
    return o;
}

fn room_metal(uv: vec2f, base: vec3f, px: vec2f, r: f32) -> Mt {
    let line = rn(uv, vec2f(5.0, 800.0), 515u, px) + 0.5 * rn(uv, vec2f(3.0, 190.0), 516u, px);
    // (brushed steel hides fingers: only polished metal shows them as patches)
    let brushed = smoothstep(0.2, 0.32, r);
    let sm = smudge(uv, 517u, px) * (1.0 - 0.8 * brushed);
    // sheet is never quite flat across its rolling: what it mirrors is drawn out into soft bands along the lines
    g_room_tilt = vec2f(0.0, 0.03 * brushed * vn(vec2f(uv.x * 0.15, uv.y * 3.3), 518u));
    var o = mt(base * 0.14 * (1.0 + (0.05 + 0.05 * brushed) * line - 0.08 * sm), 0.000006 * line * smoothstep(0.15, 0.3, r), clamp(r + 0.05 * line * smoothstep(0.1, 0.3, r) + 0.14 * sm, 0.07, 1.0));
    o.f0 = clamp(1.15 * lum(base), 0.25, 0.85);
    g_metal = metal_hue(base);
    return o;
}

// ------------------------------------------------------------------

/// The surface of something indoors in `m`; false for what the outdoor materials draw as they are.
// The skin of a house plant's leaf (kit.rs M_LEAF): uv.x from edge to edge -1..1, uv.y from stalk to tip 0..1.
fn leaf_face(uv: vec2f, base: vec3f, px: vec2f, layer: u32) -> Mt {
    let a = abs(uv.x);
    var alb = base;
    var o = mt(base, 0.0, 0.4);
    // paler towards the edges and blotched, no two spots alike
    alb *= 1.0 + 0.10 * vn(uv * vec2f(2.3, 6.0) + base.xy * 91.0, 891u) + 0.06 * a;
    if (layer == 2u) {
        // grey-green bands with frayed edges, a yellow margin
        let n = vn(vec2f(uv.x * 1.6, uv.y * 27.0) + base.xy * 37.0, 892u) + 0.55 * vn(vec2f(uv.x * 5.0, uv.y * 90.0), 893u) * (1.0 - smoothstep(0.004, 0.012, px.y));
        alb = mix(alb * 0.62, alb * vec3f(1.55, 1.6, 1.75), smoothstep(-0.12, 0.30, n));
        alb = mix(alb, vec3f(0.36, 0.33, 0.10), smoothstep(0.76 - px.x, 0.86 + px.x, a) * 0.85);
        o.rough = 0.45;
    } else if (layer == 1u) {
        let see = 1.0 - smoothstep(0.03, 0.10, px.x);
        let line = sin(uv.x * 34.0);
        alb *= 1.0 + 0.07 * line * see;
        alb = mix(alb, alb * 1.35, 1.0 - smoothstep(0.03, 0.09 + px.x, a));
        o.h = line * 0.00006 * see;
        o.rough = 0.42;
    } else {
        // side veins leave the midrib at a slant and bend towards the tip; between them the blade swells a little
        let run = uv.y * 8.5 - a * (0.75 + 0.35 * a);
        let f = abs(fract(run) - 0.5) * 2.0; // 0 on a vein... 1 halfway
        let fw = px.y * 17.0 + px.x * 2.0;
        let see = 1.0 - smoothstep(0.4, 1.2, fw);
        let vein = (1.0 - smoothstep(0.05, 0.14 + fw, f)) * see * smoothstep(1.0, 0.7, a);
        let rib = 1.0 - smoothstep(0.018, 0.05 + px.x, a);
        let net = vn(uv * vec2f(16.0, 40.0), 894u) * (1.0 - smoothstep(0.01, 0.03, px.x));
        alb *= 1.0 + 0.07 * net;
        alb = mix(alb, alb * vec3f(1.6, 1.45, 1.5) + vec3f(0.012, 0.014, 0.004), max(rib * 0.85, vein * 0.42));
        o.h = (0.0005 * smoothstep(0.0, 0.8, f) * see - 0.0004 * rib) * (1.0 - 0.5 * a);
        o.rough = 0.36 + 0.06 * net;
    }
    o.alb = alb;
    return o;
}

// How an open fire flares over its hearth, about 1.
fn fire_beat(seed: f32) -> f32 {
    let t = fract(G.cam_pos.w / 900.0) * 900.0;
    return 1.0 + 0.30 * vn(vec2f(t * 1.7, seed), 895u) + 0.22 * vn(vec2f(t * 5.3, seed + 5.0), 896u);
}

// The bricks round a hearth fire. `uv`: metres from the foot of the fire; `base`: the brick, as much darker as it is
// black with soot. The flames before them light them from close by, most low down, and that light dances.
fn fire_brick(uv: vec2f, base: vec3f, px: vec2f) -> Mt {
    let whole = vec3f(0.42, 0.25, 0.19);
    let bare = clamp(base.r / whole.r, 0.0, 1.0);
    let cloud = 0.6 * vn(uv * vec2f(4.0, 2.6), 897u) + 0.3 * vn(uv * vec2f(13.0, 9.0), 898u) + 0.12 * vn(uv * 47.0, 899u);
    let clean = clamp(bare * (1.0 + 0.9 * cloud), 0.0, 1.0);
    var o = brick(uv + vec2f(3.1, 0.0), whole, max(px.x, px.y), 0u);
    // (soot fills the joints first)
    // (darker than soot is: the light of the fire stands for the whole mouth of the hearth and is far too strong this near)
    o.alb = mix(vec3f(0.0045, 0.0041, 0.0039) * (1.0 + 0.6 * cloud), o.alb * vec3f(0.52, 0.47, 0.44), clean * clean * 0.8 + 0.06 * clean);
    o.rough = mix(0.96, o.rough, clean);
    // (soot has no sheen: that of any other matt thing, 4 %, outshone its own colour by far)
    o.f0 = mix(0.002, 0.02, clean);
    let lean = uv.x + 0.05 * vn(vec2f(G.cam_pos.w * 1.3, uv.y * 3.0), 894u);
    let near = exp(-lean * lean * 5.0 - max(uv.y, 0.0) * max(uv.y, 0.0) * 6.5);
    o.emit = o.alb * vec3f(1.0, 0.40, 0.11) * (5.0 * near * fire_beat(uv.y * 1.5));
    return o;
}

// A log in the fire: ridged bark, charred to black scales with grey ash on them, and embers in the cracks.
fn fire_log(uv: vec2f, base: vec3f, px: vec2f) -> Mt {
    let see = 1.0 - smoothstep(0.004, 0.012, max(px.x, px.y));
    let warp = 0.012 * vn(uv * vec2f(9.0, 30.0), 881u);
    let ridge = abs(vn(vec2f(uv.x * 9.0, (uv.y + warp) * 62.0), 882u));
    let split = abs(vn(vec2f(uv.x * 34.0, uv.y * 21.0) + warp * 40.0, 883u));
    // 0 deep in a crack .. 1 on a scale
    let top = smoothstep(0.02, 0.30, min(ridge, split * 1.4));
    let burnt = smoothstep(-0.35, 0.25, vn(uv * vec2f(5.0, 7.0), 884u));
    let ash = smoothstep(0.15, 0.55, vn(uv * vec2f(17.0, 26.0), 885u)) * burnt * top;
    var alb = mix(base * mix(0.45, 1.25, top), vec3f(0.017, 0.015, 0.014) * mix(0.6, 1.5, top), burnt);
    alb = mix(alb, vec3f(0.24, 0.225, 0.21), ash * 0.55);
    var o = mt(alb * 0.45, 0.0035 * top * see, 0.95);
    o.f0 = mix(0.03, 0.004, burnt);
    let glow = (1.0 - smoothstep(0.0, 0.42, top)) * burnt * smoothstep(-0.15, 0.45, vn(uv * vec2f(7.0, 9.0) + 3.7, 886u));
    o.emit = vec3f(1.0, 0.25, 0.035) * (2.4 * glow * fire_beat(uv.x * 4.0));
    return o;
}

fn room_material(m: ptr<function, Mt>, mid: u32, kind: u32, layer: u32, uv: vec2f, base: vec3f, px: vec2f) -> bool {
    let r = f32(layer) / 255.0;
    // (each of these stands here once: the driver writes a function out at every call)
    switch mid {
        case 32u: {
            if (kind == 1u) { *m = wallpaper(uv, base, px, layer); } else { *m = wall_paint(uv, base, px, layer, kind); }
        }
        case 33u: {
            switch kind {
                case 1u: { *m = wall_tile(uv, base, px, layer); }
                case 2u, 3u: { *m = painted_block(uv, base, px, kind == 3u); }
                case 4u: { *m = fire_brick(uv, base, px); }
                default: { return false; }
            }
        }
        case 34u: {
            if ((layer & 2u) == 0u) { return false; }
            *m = room_stone(uv, base, px, f32(kind) * 0.1, (layer & 4u) != 0u, (layer & 8u) != 0u);
        }
        case 36u: {
            if (kind == 4u) { *m = fire_log(uv, base, px); } else if (kind == 0u || kind == 3u) { *m = room_wood(uv, base, px, (layer & 64u) != 0u, (layer & 128u) != 0u, (layer & 32u) != 0u); } else { *m = floor_boards(uv, base, px, layer, kind == 2u); }
        }
        case 42u: {
            if ((layer & 1u) != 0u) { *m = painted_block(uv, base, px, false); } else { *m = room_concrete(uv, base, px, kind); }
        }
        case 47u: {
            if ((layer & 9u) != 0u) { return false; }
            *m = trim_paint(uv, base, px);
        }
        case 59u: {
            switch kind {
                case 1u: { *m = weave(uv, base, px, r); }
                case 2u: { *m = knit(uv, base, px); }
                case 3u: { *m = velvet(uv, base, px); }
                case 4u: { *m = leather(uv, base, px, r); }
                case 5u, 6u: { *m = carpet(uv, base, px, layer, kind == 6u); }
                case 7u, 8u: { *m = floor_sheet(uv, base, px, kind == 8u); }
                case 9u: { *m = terrazzo(uv, base, px, layer); }
                case 10u, 11u, 15u: { *m = floor_tile(uv, base, px, layer, kind == 11u, kind == 15u); }
                case 12u: { *m = ceiling_tile(uv, base, px, layer); }
                case 13u: { *m = laminate(uv, base, px, r); }
                case 14u: { *m = paper(uv, base, px); }
                default: { *m = room_plain(uv, base, px, r); }
            }
        }
        case 61u: { *m = room_metal(uv, base, px, r); }
        case 70u: { *m = leaf_face(uv, base, px, layer); }
        default: { return false; }
    }
    return true;
}
