// Clustered local lights (lights.rs): sort the frame's lights into a grid of 16 x 9 screen tiles by 24 depth slices.
// One workgroup per screen tile. First the lights whose sphere of reach touches the tile are gathered in order
// (nearest first, as lights.rs `pick` sorted them), then each depth slice keeps those that reach into it and writes
// its list. lighting.wgsl `local_lights` finds a pixel's cluster and loops over that list only. lights.rs `bin` is the
// same on the CPU (the tests compare them).

const CLUSTER_X: u32 = 16u;
const CLUSTER_Y: u32 = 9u;
const CLUSTER_Z: u32 = 24u;
const CLUSTERS: u32 = 3456u;
const MAX_LIGHTS: u32 = 4096u;
const TILE_LIGHTS: u32 = 2048u;
const SLICE_Z0: f32 = 2.0;
const SLICE_R: f32 = 1.394337;

struct LocalLight {
    pos_range: vec4f,
    color: vec4f,
    dir_inner: vec4f,
    shadow: vec4f,
};
// The same buffer as `LocalLights` in lighting.wgsl, written here. n: x light count, y 1 = clustered, z next free
// index (the allocator), w unused.
struct LightsRW {
    n: array<atomic<u32>, 4>,
    vp: mat4x4f,
    l: array<LocalLight, MAX_LIGHTS>,
    grid: array<vec2u, CLUSTERS>,
    idx: array<u32>,
};
@group(0) @binding(0) var<storage, read_write> LB: LightsRW;

var<workgroup> tile: array<u32, TILE_LIGHTS>;
var<workgroup> part: array<u32, 64>;
var<workgroup> tile_n: u32;

fn row(m: mat4x4f, i: u32) -> vec4f {
    return vec4f(m[0][i], m[1][i], m[2][i], m[3][i]);
}

fn norm_plane(p: vec4f) -> vec4f {
    return p / max(length(p.xyz), 1e-20);
}

fn slice_lo(k: u32) -> f32 {
    if (k == 0u) { return 0.0; }
    return SLICE_Z0 * pow(SLICE_R, f32(k - 1u));
}

fn slice_hi(k: u32) -> f32 {
    if (k + 1u >= CLUSTER_Z) { return 3.4e38; }
    return SLICE_Z0 * pow(SLICE_R, f32(k));
}

@compute @workgroup_size(64)
fn bin(@builtin(workgroup_id) wg: vec3u, @builtin(local_invocation_index) li: u32) {
    let t = wg.x;
    let tx = t % CLUSTER_X;
    let ty = t / CLUSTER_X;
    let vp = LB.vp;
    let r0 = row(vp, 0u);
    let r1 = row(vp, 1u);
    let r3 = row(vp, 3u);
    let x0 = -1.0 + 2.0 * f32(tx) / f32(CLUSTER_X);
    let x1 = -1.0 + 2.0 * f32(tx + 1u) / f32(CLUSTER_X);
    let y1 = 1.0 - 2.0 * f32(ty) / f32(CLUSTER_Y);
    let y0 = 1.0 - 2.0 * f32(ty + 1u) / f32(CLUSTER_Y);
    let p0 = norm_plane(r0 - r3 * x0);
    let p1 = norm_plane(r3 * x1 - r0);
    let p2 = norm_plane(r1 - r3 * y0);
    let p3 = norm_plane(r3 * y1 - r1);
    let pd = norm_plane(r3);
    let n = min(atomicLoad(&LB.n[0]), MAX_LIGHTS);

    // 1. the lights touching this tile, in order: each thread takes a run of lights, counts, then writes after the
    // runs before it
    let per = (n + 63u) / 64u;
    let a = min(li * per, n);
    let b = min(a + per, n);
    var cnt = 0u;
    for (var i = a; i < b; i++) {
        let l = LB.l[i].pos_range;
        let c = vec4f(l.xyz, 1.0);
        let r = l.w * 1.001 + 0.01;
        if (dot(p0, c) >= -r && dot(p1, c) >= -r && dot(p2, c) >= -r && dot(p3, c) >= -r && dot(pd, c) >= -r) { cnt++; }
    }
    part[li] = cnt;
    workgroupBarrier();
    if (li == 0u) {
        var s = 0u;
        for (var k = 0u; k < 64u; k++) {
            let c = part[k];
            part[k] = s;
            s += c;
        }
        tile_n = min(s, TILE_LIGHTS);
    }
    workgroupBarrier();
    var at = part[li];
    for (var i = a; i < b; i++) {
        if (at >= TILE_LIGHTS) { break; }
        let l = LB.l[i].pos_range;
        let c = vec4f(l.xyz, 1.0);
        let r = l.w * 1.001 + 0.01;
        if (dot(p0, c) >= -r && dot(p1, c) >= -r && dot(p2, c) >= -r && dot(p3, c) >= -r && dot(pd, c) >= -r) {
            tile[at] = i;
            at++;
        }
    }
    workgroupBarrier();
    let tn = tile_n;

    // 2. each depth slice keeps the tile's lights that reach into it
    if (li < CLUSTER_Z) {
        let lo = slice_lo(li) * 0.999;
        let hi = slice_hi(li) * 1.001;
        var m = 0u;
        for (var j = 0u; j < tn; j++) {
            let l = LB.l[tile[j]].pos_range;
            let d = dot(pd, vec4f(l.xyz, 1.0));
            let r = l.w * 1.001 + 0.01;
            if (d + r >= lo && d - r <= hi) { m++; }
        }
        let cap = arrayLength(&LB.idx);
        var off = 0u;
        if (m > 0u) {
            off = atomicAdd(&LB.n[2], m);
        }
        if (off >= cap) { m = 0u; } else { m = min(m, cap - off); }
        var w = 0u;
        for (var j = 0u; j < tn && w < m; j++) {
            let l = LB.l[tile[j]].pos_range;
            let d = dot(pd, vec4f(l.xyz, 1.0));
            let r = l.w * 1.001 + 0.01;
            if (d + r >= lo && d - r <= hi) {
                LB.idx[off + w] = tile[j];
                w++;
            }
        }
        LB.grid[t * CLUSTER_Z + li] = vec2u(off, m);
    }
}
