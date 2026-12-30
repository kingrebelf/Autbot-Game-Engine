// ---------------------------------------------------------------------------
// Shared declarations. Prepended to every shader module by the renderer.
// The procedural world functions mirror src/noise.rs exactly.
// ---------------------------------------------------------------------------

struct Globals {
    view_proj: mat4x4f,        // camera-relative (camera at origin)
    inv_view_proj: mat4x4f,
    cascade_vp: array<mat4x4f, 4>, // camera-relative light matrices
    cam_pos: vec4f,            // xyz camera position in the local tangent frame (y = height above the datum, +Y is up), w = time (s)
    sun_dir: vec4f,            // xyz towards sun, w = sun intensity
    sun_color: vec4f,          // rgb, w = ambient intensity
    fog: vec4f,                // x density, y height falloff, z exposure, w wind strength
    screen: vec4f,             // w, h, 1/w, height of a pixel at 1 m (2 tan(fov / 2) / h)
    lod: vec4f,                // x lod0->1, y lod1->2, z lod2->3, w tree max distance
    world: vec4f,              // x planet radius, y water level, z seed (as float bits), w how built up the land round the camera is, 0 open country .. 1 inside a town (architect::agent::built_up)
    cascade_splits: vec4f,
    misc: vec4f,               // x canopy height, y grass radius, z shadow strength, w metres of water above the camera (0 = not under water)
    frustum: array<vec4f, 6>,
    prev_view_proj: mat4x4f,   // last frame's unjittered view-proj, relative to last frame's camera
    cam_delta: vec4f,          // xyz = camera move since last frame, w = frame index
    jitter: vec4f,             // xy = this frame's sub-pixel jitter in NDC, zw = last frame's
    post: vec4f,               // x exposure compensation, y saturation, z vignette, w output is srgb
    light: vec4f,              // x ao strength, y bounce strength, z mist density, w feedback valid
    light2: vec4f,             // x bloom, y contrast, z sharpen, w exposure adapt rate (1 = snap)
    light3: vec4f,             // x ground height under camera, y tonemapper, z taa on, w white balance
    sky_vp: mat4x4f,           // camera-relative -> top-down sky occlusion map
    sky_occ: vec4f,            // x half extent (m), y map valid, z texel size (m), w strength
    // --- planet additions (see planet.wgsl) ---
    planet: vec4f,             // xyz centre of the body the camera is on, camera-relative; w = its datum radius
    space: vec4f,              // x camera altitude above the datum, y atmosphere (0 airless..1), z body count, w 0..1 "in space" factor
    inertial0: vec4f,          // rows of the render -> star-system rotation (fixed stars); w = lightning flash 0..1
    inertial1: vec4f,          // w = compass direction of the lightning strike (radians)
    inertial2: vec4f,          // w = snow: whole part / 100 = snow lying on the ground 0..1, fraction / 0.9 = snowfall 0..1
    style: vec4f,              // x art style: 0 photoreal, 1 toon, 2 low-poly, 3 pixel, 4 sketch, 5 painterly; y how dark the night is (0..1)
    sun_true: vec4f,           // xyz direction to the star even below the horizon, w its intensity for the sky
    season: vec4f,             // at the camera: x season 0..4 (0 spring, 1 summer, 2 autumn, 3 winter), y spring freshness, z grass gone to straw, w grass height against summer
    season_n: vec4f,           // the same for the northern hemisphere's full season (settings::season_uniform)
    season_s: vec4f,           // and the southern
    season_c: vec4f,           // at the camera: x tropical dry season, y winter snow lying, z temper, w place_temp
    season_x: vec4f,           // settings::season_hemisphere: x dry phase north, y south, z winter north, w south
    swell: vec4f,              // swell::phases: how far each of the swell's four waves has run (cycles, 0..1)
    swell2: vec4f,             // x the surf's phase (cycles), y the wind setting, z the lit town round the camera at night 0..1, w the lightning: seed + age
    // where the player has walked lately, oldest first and the player's place now last while on foot (the large
    // animals' flight from the player: veg.wgsl gz_flight): xyz the place relative to the camera, in the render
    // frame; w seconds since (over 1e5: unused, and so is every entry after it). The last slot: a sphere round them
    // all, xyz its centre, w its radius (-1: none)
    scare: array<vec4f, 64>,
    sky_fx: vec4f,             // x wet air: the rain now or lately, 0..1 (Engine::rain_after), y weather clock (days, wrapped), z fronts' drift angle, w moonlight (1 = a full moon high up)
    weather: vec4f,            // x 1 = weather by place (wx_state), 0 = the settings rule the planet; y the camera's climate moisture, z its coldness
    // the sea stacks nearest the camera (water.wgsl stack_surf), two rows each: xyz foot at the water line (render
    // frame, from the camera), w radius; xyz the way out to sea (0: none), w height (0 ends the list)
    stacks: array<vec4f, 24>,
    // ray tracing (raytrace.rs): x 1 = sun shadows traced, y how far plants cast traced shadows (m),
    // z tan of the sun's angular radius, w longest shadow ray (m)
    rt: vec4f,
    // xyz: add to a render-frame point to get it in the acceleration structure's frame; w the GI debug view
    // (AUTBOT_GI_DEBUG, see lit)
    rt_off: vec4f,
    // global illumination (rt.wgsl gi_ambient): x 1 = on, y how strong the bounced light is (1 = as traced), z the
    // finest probe spacing (m), w the first probe gi_update refreshes this frame
    gi: vec4f,
    // ray-traced shadow denoiser (denoise.wgsl, denoise.rs): x 1 = lit() reads last frame's denoised sun visibility
    // (rt_vis) where it reprojects, y the temporal blend floor, z 1 = the denoiser runs this frame, w unused
    denoise: vec4f,
    // wet weather (weather.rs Wetness): x how wet open surfaces are 0..1, y how full the puddles are (0: puddles
    // off), z the rain falling now, w 1 = clear glass is drawn in the glass pass (entity.wgsl fs_glass), not here
    wet: vec4f,
    // HDR output (hdr.wgsl, src/hdr.rs): x 0 SDR, 1 scRGB, 2 HDR10 (PQ); y headroom (peak / paper white); z paper
    // white (nits); w unused. Filled in by the renderer, and only for frames drawn to an HDR window.
    hdr: vec4f,
    // cloud shadows (lighting.wgsl cloud_shadow_map_at, src/cloudshadow.rs): x half the side of the map (m), y how
    // dark they may get (0 = off), z texels on a side, w unused
    cshadow: vec4f,
    // shading models of characters and props (lighting.wgsl lit): x 1 = skin scatters light (skin_sss), y 1 = hair
    // has its strand highlights (hair_shading), z 1 = clear coat and sheen layers (material_layers), w how
    // far off lightning strikes (m, negative: inside the cloud, Engine::strike)
    shade: vec4f,
    // shadows of local lights (lighting.wgsl local_lights, src/local_shadows.rs): x 0 off, 1 ray traced, 2 shadow
    // maps; y how many shadow-casting lights a pixel shadows (the brightest there); z lights with maps; w how much of the
    // night's own light an eye in a lit room misses (night_seen)
    lshadow: vec4f,
    // ray-traced reflections (rt.wgsl rt_reflection, lit, water.wgsl): x 1 = on (rt_reflections), y the roughness
    // above which surfaces keep the sky alone (rt_reflection_roughness), z how far from the camera surfaces trace
    // them (m, rt_reflection_distance), w 1 = the plants show in them (rt_reflection_plants)
    rtr: vec4f,
    // sunlight (or moonlight) at the height of the clouds, colour times strength, with none of it lost to the clouds:
    // up there the sun sets later and reddens less than on the ground; and the same at the height of the cirrus
    cloud_sun: vec4f,
    cirrus_sun: vec4f,
    // the roofed space round the camera (src/shelter.rs), where no rain or snow is drawn (postfx.wgsl): rows that take a
    // place relative to the camera into it, inside from -1 to 1; the camera is outside (w 2) with nothing overhead
    dry: array<vec4f, 3>,
    // rows that take a place relative to the camera to its place on the ground, x east and z south of the body's site
    // (Site::place_rows). cam_pos counts from an origin that steps along with a traveller; this does not, so what is
    // laid down by it (puddles, stains, worn stretches of a road) stays where it is
    place: array<vec4f, 2>,
    // fallen snow (weather.rs Snowpack): x metres of it on open level ground, y how white it makes streets 0..1, z how far
    // it is thawing 0..1, w unused. (How white it makes open ground: snow_lying())
    snowpack: vec4f,
};

// (renderer.rs SCARE_POINTS)
const SCARE_N: u32 = 64u;

@group(0) @binding(0) var<uniform> G: Globals;
@group(0) @binding(2) var shadow_map: texture_depth_2d_array;
@group(0) @binding(3) var shadow_sampler: sampler_comparison;
@group(0) @binding(4) var sky_lut: texture_2d<f32>;
@group(0) @binding(5) var lin_sampler: sampler;
@group(0) @binding(6) var fb_gi: texture_2d<f32>;     // last frame: rgb bounce light, a ambient occlusion
@group(0) @binding(7) var fb_depth: texture_2d<f32>;  // last frame: view distance per pixel
@group(0) @binding(8) var sky_map: texture_depth_2d;  // vegetation seen from straight above
@group(0) @binding(10) var fb_color: texture_2d<f32>; // last frame: the finished picture before tone mapping
@group(0) @binding(19) var cloud_shadow_tex: texture_2d<f32>; // the clouds' shadow round the camera (cloudshadow.rs)
// The clouds' tiling noise and the finished sky (skyatmo.rs)
@group(0) @binding(24) var cloud_noise: texture_3d<f32>;
@group(0) @binding(25) var cloud_detail: texture_3d<f32>;
@group(0) @binding(26) var noise_sampler: sampler;
@group(0) @binding(27) var sky_env: texture_2d<f32>;  // the sky with its clouds (the look-up's layout)
@group(0) @binding(28) var sky_irr: texture_2d<f32>;  // the light it sheds on a surface facing any way, as mean radiance
@group(0) @binding(29) var water_waves: texture_2d_array<f32>; // the small waves of open water (waves.rs)
// what buildings are made of (surftex.rs): tint and height; normal, roughness and occlusion. Fragment stage only.
@group(0) @binding(30) var wall_tex_a: texture_2d_array<f32>;
@group(0) @binding(31) var wall_tex_b: texture_2d_array<f32>;
@group(0) @binding(32) var wall_smp: sampler;

const PI: f32 = 3.14159265;

// The season of one place (the terrain works it out per pixel; plants, grass and animals near the camera use
// G.season, the camera's). Twin of settings::season_place: the southern hemisphere half a year on, the seasons
// fading out in warm country (`temp`: place_temp), where a dry season comes instead. g_sea is that place's season_uniform.
var<private> g_sea: vec4f = vec4f(1.0, 0.0, 0.0, 1.0);
var<private> g_sea_dryph: f32 = 0.5;   // 0 at the height of the rains .. 1 the height of the dry season
var<private> g_sea_dry: f32 = 0.0;     // the tropical dry season here (times tropical_dry_share for a climate)
var<private> g_sea_winter: f32 = 0.0;  // winter here, 0..1 (times winter_snow for snow)
// Cold country is ahead in the autumn and behind in the spring, warm country the other way round (`d`: how far
// the season is from midsummer, -2..2; twin of settings::season_lag): from midsummer the cold place runs faster into the
// winter (up to almost half a season ahead) and comes out of it later, and both meet again at midwinter and midsummer.
fn season_lag(d: f32, temp: f32) -> f32 {
    let a = min(abs(d), 2.0);
    let k = clamp((SEASON_LAG_T - temp) * 3.0, -0.6, 0.9);
    return sign(d) * (a + 0.5 * k * a * (2.0 - a));
}
const SEASON_LAG_T: f32 = 0.45;
// What the season does to grass and to every plant at season `s0` (0..4, wraps): (the season, how fresh the spring
// green is, how much of the grass has gone to straw, the height of the grass against summer). Twin of
// settings::season_uniform.
fn season_of(s0: f32) -> vec4f {
    let s = s0 - 4.0 * floor(s0 / 4.0);
    var fresh = smoothstep(3.55, 4.0, s);
    var dry = 0.92 - 0.74 * smoothstep(3.4, 4.0, s);
    var hgt = 0.58 + 0.14 * smoothstep(3.4, 4.0, s);
    if (s < 1.0) {
        fresh = 1.0 - smoothstep(0.15, 1.0, s);
        dry = 0.18 * (1.0 - smoothstep(0.0, 0.7, s));
        hgt = 0.72 + 0.28 * smoothstep(0.0, 1.0, s);
    } else if (s <= 3.0) {
        fresh = 0.0;
        dry = 0.42 * smoothstep(1.15, 2.1, s) + 0.50 * smoothstep(2.1, 3.0, s);
        hgt = 1.0 - 0.12 * smoothstep(1.3, 2.2, s) - 0.30 * smoothstep(2.2, 3.0, s);
    }
    return vec4f(s, fresh, dry, hgt);
}
fn season_set(sin_lat: f32, temp: f32) {
    let a = abs(sin_lat);
    let temper = (1.0 - smoothstep(0.60, 0.74, temp)) * smoothstep(0.02, 0.08, a);
    let north = sin_lat >= 0.0;
    let base = select(G.season_s, G.season_n, north);
    var d = base.x - 1.0;
    if (d > 2.0) { d -= 4.0; }
    // (the place's own calendar first, so the grass's freshness and straw keep step with the trees; then the fade
    // towards the tropics)
    let u = season_of(1.0 + season_lag(d, temp));
    var dl = u.x - 1.0;
    if (dl > 2.0) { dl -= 4.0; }
    let x = 1.0 + dl * temper;
    g_sea = vec4f(x - 4.0 * floor(x / 4.0), u.y * temper, u.z * temper, 1.0 + (u.w - 1.0) * temper);
    // (what the hemisphere's season means for the tropics and for snow: settings::season_hemisphere)
    let hx = select(G.season_x.yw, G.season_x.xz, north);
    g_sea_dryph = hx.x;
    g_sea_dry = (1.0 - temper) * hx.x * smoothstep(0.05, 0.15, a);
    g_sea_winter = temper * hx.y;
}
// (twins of settings::place_temp, settings::tropical_dry_share and settings::winter_snow)
fn place_temp(bio: bool, clim_temp: f32, sin_lat: f32) -> f32 { return select(0.6 - 0.5 * abs(sin_lat), clim_temp, bio); }
fn tropical_dry_share(moist: f32) -> f32 { return smoothstep(0.14, 0.26, moist) * (1.0 - smoothstep(0.52, 0.70, moist)); }
fn winter_snow(winter: f32, temp: f32, moist: f32) -> f32 { return winter * max(1.0 - smoothstep(0.30, 0.45, temp), 0.12 * (1.0 - smoothstep(0.45, 0.56, temp)) * smoothstep(0.10, 0.25, moist)); }
// How much of the autumn's leaf fall lies on the ground under broadleaf trees, 0..1, at season `sw` (0..4: G.season.x
// or g_sea.x): the leaves come down through the autumn, lie through the winter and rot away through the spring.
fn litter_amount(sw: f32) -> f32 {
    let t = select(sw, sw + 4.0, sw < 1.0);
    return select(smoothstep(1.95, 2.85, t), 1.0 - smoothstep(3.6, 4.6, t), t > 3.5);
}
// how far the winter brings the snow line down, 0..1: only where the place itself is cold
fn winter_line(temp: f32) -> f32 { return 1.0 - smoothstep(0.35, 0.50, temp); }

// Seasons on grass and turf (`sea`: G.season or g_sea; y spring freshness, z how much has gone to straw; see
// settings::season_uniform). `c` is the summer colour, `r` the blade's or the spot's own 0..1.
// Returns `c` untouched in summer.
fn season_grass(c: vec3f, r: f32, sea: vec4f) -> vec3f {
    let fresh = sea.y;
    let dryk = sea.z;
    if (fresh + dryk <= 0.0) { return c; }
    // new growth is a lighter, yellower green
    var o = mix(c, c * vec3f(1.16, 1.28, 0.80), fresh * 0.8);
    // the living green dulls towards olive first, then blade after blade cures to straw, greyer in winter
    o = mix(o, vec3f(dot(o, vec3f(0.3, 0.6, 0.1))) * vec3f(1.14, 1.0, 0.60), 0.55 * dryk);
    let straw = mix(vec3f(0.215, 0.185, 0.095), vec3f(0.150, 0.124, 0.074), smoothstep(0.5, 0.95, dryk)) * (0.75 + 0.5 * fract(r * 7.31));
    return mix(o, straw, smoothstep(r * 0.85, r * 0.85 + 0.25, dryk * 1.1));
}

fn seed() -> u32 { return bitcast<u32>(G.world.z); }

fn hash2(ix: i32, iy: i32, s: u32) -> u32 {
    var h = (bitcast<u32>(ix) * 0x8da6b343u) ^ (bitcast<u32>(iy) * 0xd8163841u) ^ (s * 0xcb1ab31fu);
    h ^= h >> 15u;
    h *= 0x2c1b3c6du;
    h ^= h >> 12u;
    h *= 0x297a2d39u;
    h ^= h >> 15u;
    return h;
}

fn hashf(ix: i32, iy: i32, s: u32) -> f32 {
    return f32(hash2(ix, iy, s) >> 8u) * (1.0 / 16777216.0);
}

fn vnoise_d(p: vec2f, s: u32) -> vec3f {
    let i = floor(p);
    let f = p - i;
    let u = f * f * f * (f * (f * 6.0 - 15.0) + 10.0);
    let du = 30.0 * f * f * (f * (f - 2.0) + 1.0);
    // (hashf at the four corners, what they share worked out once: this stands some hundred times in the entities' shader
    // and was a third of all its code)
    let hx = bitcast<u32>(i32(i.x)) * 0x8da6b343u + vec2u(0u, 0x8da6b343u);
    let hy = (bitcast<u32>(i32(i.y)) * 0xd8163841u + vec2u(0u, 0xd8163841u)) ^ vec2u(s * 0xcb1ab31fu);
    var h = hx.xyxy ^ hy.xxyy;
    h = (h ^ (h >> vec4u(15u))) * 0x2c1b3c6du;
    h = (h ^ (h >> vec4u(12u))) * 0x297a2d39u;
    let q = vec4f((h ^ (h >> vec4u(15u))) >> vec4u(8u)) * (1.0 / 16777216.0) * 2.0 - 1.0;
    let a = q.x;
    let b = q.y;
    let c = q.z;
    let d = q.w;
    let k1 = b - a;
    let k2 = c - a;
    let k4 = a - b - c + d;
    let v = a + k1 * u.x + k2 * u.y + k4 * u.x * u.y;
    return vec3f(v, du.x * (k1 + k4 * u.y), du.y * (k2 + k4 * u.x));
}

fn rot2(p: vec2f) -> vec2f {
    return vec2f(1.6 * p.x - 1.2 * p.y, 1.2 * p.x + 1.6 * p.y);
}

// Gusts: patches of stronger wind 50 to 150 m across that travel downwind at about 9 m/s, wider across the
// wind than along it, with smaller puffs riding on them. 0 in a lull, about 1 in a gust. Grass and crowns
// both read it, so a gust is seen crossing a meadow and then reaching the trees behind it.
// How hard it is snowing (0..1) and how much snow lies (0..1); see Globals.inertial2.
fn snow_fall() -> f32 { return fract(G.inertial2.w) / 0.9; }
fn snow_lying() -> f32 { return floor(G.inertial2.w) * 0.01; }

fn wind_gust(p: vec2f, t: f32) -> f32 {
    let wd = vec2f(0.9439, 0.3304);
    let q = p - wd * (t * 9.0);
    let a = vec2f(dot(q, wd), dot(q, vec2f(-wd.y, wd.x)));
    let n1 = vnoise_d(a * vec2f(0.021, 0.009), 71u).x;
    let n2 = vnoise_d(a * vec2f(0.075, 0.034) + vec2f(t * 0.4, 0.0), 72u).x;
    return smoothstep(-0.25, 0.65, n1 + 0.3 * n2);
}

// The same gusts seen from afar (the travelling sheen on far sward and crowns): only their broad patches, which is
// all that shows past 20 m, at half the cost.
fn wind_gust_far(p: vec2f, t: f32) -> f32 {
    let wd = vec2f(0.9439, 0.3304);
    let q = p - wd * (t * 9.0);
    let a = vec2f(dot(q, wd), dot(q, vec2f(-wd.y, wd.x)));
    return smoothstep(-0.25, 0.65, 1.1 * vnoise_d(a * vec2f(0.021, 0.009), 71u).x);
}

fn fbm(p_in: vec2f, octaves: u32, s: u32) -> f32 {
    var p = p_in;
    var a = 0.0;
    var b = 0.5;
    for (var o = 0u; o < octaves; o++) {
        a += b * vnoise_d(p, s + o).x;
        b *= 0.5;
        p = rot2(p);
    }
    return a * 2.0 * (1.0 / (1.0 - pow(0.5, f32(octaves))));
}

fn erosion_fbm(p_in: vec2f, octaves: u32, s: u32) -> f32 {
    var p = p_in;
    var a = 0.0;
    var b = 1.0;
    var d = vec2f(0.0);
    for (var o = 0u; o < octaves; o++) {
        let n = vnoise_d(p, s + o);
        d += n.yz;
        a += b * n.x / (1.0 + dot(d, d));
        b *= 0.5;
        p = rot2(p);
    }
    return a;
}

// The procedural world functions (terrain height, forest density, stamps)
// live in planet.wgsl, which is appended to this file for every module.

// ----------------------------------------------------------------- lighting

fn dir_to_lut_uv(d: vec3f) -> vec2f {
    let phi = atan2(d.z, d.x);
    let theta = asin(clamp(d.y, -1.0, 1.0));
    // Upper hemisphere gets most of the resolution.
    let v = 1.0 - sqrt(max(theta, 0.0) / (PI * 0.5));
    return vec2f(phi / (2.0 * PI) + 0.5, select(v * 0.98, 0.98 + 0.02 * clamp(-theta, 0.0, 1.0), theta < 0.0));
}

fn sky_radiance(d: vec3f) -> vec3f {
    let dd = vec3f(d.x, max(d.y, 0.0), d.z);
    return textureSampleLevel(sky_lut, lin_sampler, dir_to_lut_uv(normalize(dd)), 0.0).rgb;
}

// The sky with its clouds, for reflections (sky_radiance is the clear air alone).
fn sky_env_at(d: vec3f) -> vec3f {
    let dd = vec3f(d.x, max(d.y, 0.0), d.z);
    return textureSampleLevel(sky_env, lin_sampler, dir_to_lut_uv(normalize(dd)), 0.0).rgb;
}

// The clouds alone, blurred: what they add to sky_radiance (or take from it). `lod` 1 to 3: over 3, 6 or 11 degrees.
fn sky_clouds_soft(d: vec3f, lod: f32) -> vec3f {
    let dd = vec3f(d.x, max(d.y, 0.0), d.z);
    let l = clamp(lod, 1.0, 3.0);
    let uv = dir_to_lut_uv(normalize(dd));
    // (this sampler repeats: kept half a texel off the ends, or the zenith would run into the horizon)
    let e = 0.5 * exp2(ceil(l)) / f32(textureDimensions(sky_env).y);
    return textureSampleLevel(sky_env, noise_sampler, vec2f(uv.x, clamp(uv.y, e, 1.0 - e)), l).rgb;
}

// What a surface of this roughness mirrors of the sky: from the sky itself to the blur of a matt surface.
fn sky_env_rough(d: vec3f, rough: f32) -> vec3f {
    let k = smoothstep(0.15, 0.75, rough);
    // (between the two the clouds are already soft. Mirrored sharp, their bright edges ran as outlines round every gentle
    // swell of a wet shore, like contours on a map)
    let soft = smoothstep(0.10, 0.22, rough);
    var env = vec3f(0.0);
    if (soft < 1.0) { env = sky_env_at(d) * (1.0 - soft); }
    if (soft > 0.0) { env += max(sky_radiance(d) + sky_clouds_soft(d, log2(rough * rough * 19.0) + 2.0), vec3f(0.0)) * soft; }
    return mix(env, textureSampleLevel(sky_irr, lin_sampler, irr_uv(d), 0.0).rgb, k);
}

// Exposed so open shade reads as the eye sees it (1 = the sky's light as it is).
const SKY_FILL: f32 = 1.25;

fn irr_uv(n: vec3f) -> vec2f {
    return vec2f(atan2(n.z, n.x) / (2.0 * PI) + 0.5, acos(clamp(n.y, -1.0, 1.0)) / PI);
}

// Seen from space the sky look-up is a daytime sky (see sky.wgsl); this is how much of it a
// surface with this up vector gets: all by day, none on the night side. 1 on the ground.
fn sky_day(up: vec3f) -> f32 {
    return mix(1.0, smoothstep(-0.12, 0.22, dot(up, G.sun_true.xyz)), G.space.w);
}

// Light from the whole sky, its clouds and the lit ground on a surface facing `n` (+Y up): worked out once a frame
// from the finished sky (sky.wgsl bake_irr).
fn sky_ambient(n: vec3f) -> vec3f {
    return textureSampleLevel(sky_irr, lin_sampler, irr_uv(n), 0.0).rgb * (SKY_FILL * G.sun_color.w);
}

fn shadow_factor(rel_pos: vec3f, n: vec3f, view_dist: f32) -> f32 {
    var c = 0u;
    if (view_dist > G.cascade_splits.x) { c = 1u; }
    if (view_dist > G.cascade_splits.y) { c = 2u; }
    if (view_dist > G.cascade_splits.z) { c = 3u; }
    if (view_dist > G.cascade_splits.w) { return 1.0; }
    let bias_n = n * (0.02 + 0.06 * f32(c * c + c));
    let lp = G.cascade_vp[c] * vec4f(rel_pos + bias_n, 1.0);
    let uv = lp.xy * vec2f(0.5, -0.5) + 0.5;
    if (any(uv < vec2f(0.0)) || any(uv > vec2f(1.0))) { return 1.0; }
    let texel = 1.0 / f32(textureDimensions(shadow_map).x);
    var s = 0.0;
    for (var y = -1; y <= 1; y++) {
        for (var x = -1; x <= 1; x++) {
            s += textureSampleCompareLevel(shadow_map, shadow_sampler, uv + vec2f(f32(x), f32(y)) * texel * 1.25, c, lp.z);
        }
    }
    s /= 9.0;
    let fade = smoothstep(G.cascade_splits.w * 0.85, G.cascade_splits.w, view_dist);
    return mix(mix(1.0, s, G.misc.z), 1.0, fade);
}

// Mean density of an exponential atmosphere (falloff per metre) between two
// altitudes, relative to the density at altitude 0.
fn atmo_mean(a0: f32, a1: f32, falloff: f32) -> f32 {
    let d = (a1 - a0) * falloff;
    if (abs(d) < 1e-3) { return exp(-falloff * a0); }
    return (exp(-falloff * a0) - exp(-falloff * a1)) / d;
}

// --- seen from under water ---------------------------------------------------------------
// Water takes red first, then green; what it scatters back is a dim green-blue that fades with
// the depth of the eye. Lake water: things are gone within about twenty metres.
const WATER_EXT: vec3f = vec3f(0.34, 0.085, 0.075);
fn water_glow() -> vec3f {
    let sunl = G.sun_color.rgb * G.sun_dir.w * max(G.sun_dir.y, 0.0);
    let light = (sky_ambient(vec3f(0.0, 1.0, 0.0)) + sunl * 0.6) * exp(-G.misc.w * WATER_EXT * 0.6);
    return vec3f(0.018, 0.082, 0.092) * light;
}
// The part of a view ray that runs through water (the rest, above the surface, is air).
fn water_path(dir: vec3f, dist: f32) -> f32 {
    let c = dot(dir, local_up(vec3f(0.0)));
    if (c > 1e-4) { return min(dist, G.misc.w / c); }
    return dist;
}
fn water_fog(col: vec3f, rel_pos: vec3f) -> vec3f {
    let dist = length(rel_pos);
    let dir = rel_pos / max(dist, 1e-4);
    let t = water_path(dir, dist);
    // (the light comes from above: brighter looking up, the deep dark below)
    let c = dot(dir, local_up(vec3f(0.0)));
    let up = 0.35 + 1.15 * smoothstep(-0.7, 0.9, c);
    return col * exp(-t * WATER_EXT) + water_glow() * up * (1.0 - exp(-t * 0.13));
}

// The light of a real fog itself, looked into in the direction `dir`: what apply_fog fades the land into some way off,
// carried on over the sky. (sky.wgsl for the sky, postfx.wgsl for the banks: one light, or the edges of each would show.)
fn fog_glow(dir: vec3f) -> vec3f {
    let low = 1.0 - smoothstep(0.02, 0.35, G.sun_true.y);
    let hz = sky_radiance(normalize(vec3f(dir.x, clamp(dir.y, 0.045, 0.30), dir.z)));
    let c = mix(hz, sky_ambient(vec3f(0.0, 1.0, 0.0)) / SKY_FILL, 0.75 * (0.25 + 0.45 * low));
    // Light that has been from droplet to droplet has lost the blue of the sky above; overhead, where the fog is
    // thinnest, it is brightest.
    let up = smoothstep(0.12, 0.5, dir.y);
    return mix(c, vec3f(dot(c, vec3f(0.2126, 0.7152, 0.0722))) * vec3f(1.0, 1.0, 1.02), 0.75 * up) * (1.0 + 0.35 * up);
}

// How much of moonlight and the night sky the eye sees: all of it under them, little from a lit room at night.
fn night_seen() -> f32 { return 1.0 - G.lshadow.w; }

fn apply_fog(col: vec3f, rel_pos: vec3f) -> vec3f {
    if (G.misc.w > 0.0) { return water_fog(col, rel_pos); }
    let dist = length(rel_pos);
    let dir = rel_pos / max(dist, 1e-4);
    let density = G.fog.x * G.space.y;
    let falloff = G.fog.y;
    // Exponential height fog integrated between the altitudes of the camera
    // and the shaded point (altitudes follow the curve of the planet).
    let a0 = max(G.space.x - G.world.y, 0.0);
    let a1 = max(altitude(rel_pos) - G.world.y, 0.0);
    let fog_amt = density * dist * atmo_mean(a0, a1, falloff);
    let ext = 1.0 - exp(-fog_amt);
    let sun_amt = pow(max(dot(dir, G.sun_dir.xyz), 0.0), 8.0);
    // Haze shows the light that falls on it. Far off it is the sky at the horizon that it fades into. Near by it is
    // looked at from another angle than the horizon under the sun (looking down, the sky as high above the horizon as
    // the eye looks below it stands as far from a low sun), and more of its light comes from the whole sky.
    let near = exp(-dist * (1.0 / 9000.0));
    var horizon = sky_radiance(normalize(vec3f(dir.x, max(mix(dir.y, abs(dir.y), near), 0.045), dir.z)));
    let low = 1.0 - smoothstep(0.02, 0.35, dot(local_up(vec3f(0.0)), G.sun_true.xyz));
    horizon = mix(horizon, sky_ambient(vec3f(0.0, 1.0, 0.0)) / SKY_FILL, near * (0.25 + 0.45 * low) * (1.0 - G.space.w));
    // Far side of the globe seen from altitude: haze is only lit where the sun is up.
    let far = smoothstep(30000.0, 300000.0, dist);
    if (far > 0.0) { horizon *= mix(1.0, smoothstep(-0.15, 0.25, dot(local_up(rel_pos), G.sun_dir.xyz)), far); }
    // (a low sun has already come a long way through the same haze)
    let inscatter = mix(horizon, horizon + G.sun_color.rgb * G.sun_dir.w * (0.25 - 0.17 * low), sun_amt);
    // Aerial perspective: air scatters blue light most (Rayleigh, sea-level coefficients, 8 km scale
    // height) and every colour alike (the day's haze, about 35 km visibility at sea level, 1.2 km scale height). Hills a few kilometres off
    // turn bluer and paler and sink towards the sky behind them, which is how the eye judges distance.
    let ray = dist * G.space.y * atmo_mean(a0, a1, 1.0 / 8000.0) * vec3f(5.8e-6, 13.5e-6, 33.1e-6);
    let mie = dist * G.space.y * atmo_mean(a0, a1, 1.0 / 1200.0) * 1.1e-4;
    let aerial = 1.0 - exp(-(ray + vec3f(mie)));
    let c = mix(col, horizon, aerial * 0.9);
    var res = mix(c, inscatter, ext);
    // Cloud between the eye and this point: only possible when one of the two is above the cloud base.
    if (G.space.y >= 0.5 && max(G.space.x, altitude(rel_pos)) > CLOUD_BASE) {
        let pc = G.prev_view_proj * vec4f(rel_pos, 1.0);
        let px = floor((pc.xy / max(pc.w, 1e-3) * 0.5 + 0.5) * vec2f(textureDimensions(fb_depth))) + 5.588238 * (G.cam_delta.w % 64.0);
        let jit = fract(52.9829189 * fract(0.06711056 * px.x + 0.00583715 * px.y));
        let cl = cloud_march(dir, dist, jit);
        res = res * cl.a + cl.rgb;
    }
    // from orbit, the aurora over the night side, between the eye and the ground
    if (G.space.w > 0.0 && G.space.y > 0.0) {
        let pa = G.prev_view_proj * vec4f(rel_pos, 1.0);
        let pxa = floor((pa.xy / max(pa.w, 1e-3) * 0.5 + 0.5) * vec2f(textureDimensions(fb_depth))) + 5.588238 * (G.cam_delta.w % 64.0);
        res += aurora(dir, dist, fract(52.9829189 * fract(0.06711056 * pxa.x + 0.00583715 * pxa.y))) * (AUR_ORBIT * G.space.w * G.space.y * AUR_SKY);
    }
    return res;
}

fn rand_u(x: u32) -> f32 {
    var h = x * 747796405u + 2891336453u;
    h = ((h >> ((h >> 28u) + 4u)) ^ h) * 277803737u;
    h = (h >> 22u) ^ h;
    return f32(h >> 8u) * (1.0 / 16777216.0);
}

// Far-distance thinning of instanced vegetation. When an instance would cover
// fewer than `thin.x` pixels, a stable random subset is dropped and the
// survivors are scaled up so the covered area stays the same. Returns the
// scale factor for a surviving instance, or 0 when it is dropped. Used by
// both the culling pass and the vertex shader, which must agree.
// Equivalent distance of an instance at the reference pixel size, with a
// per-instance jitter so a stand of trees does not switch LOD along a line.
// `dist` is the distance to the bounding-sphere centre, `lodp` = Arch.thin.zw.
// Used by the culler and by the vertex shader's cross-fade, which must agree.
fn veg_lod_ds(dist: f32, scale: f32, id: u32, lodp: vec2f) -> f32 {
    let jitter = 1.0 + lodp.y * (rand_u(id * 5u + 2u) - 0.5);
    // Pixels coarser than the reference (below 1080p) pull the switches in only by the square root:
    // a 720p player still stands under real leaves, and the coarser meshes do not get closer than they bear.
    let px = G.screen.w * lodp.x;
    return dist * select(px, sqrt(px), px > 1.0) / max(scale, 0.5) * jitter * VEG_LOD_DEBUG;
}

// The seed of everything that is random about one plant (its tint, its build, where it changes LOD): made from
// the instance itself, never from the buffer slot it happens to occupy. Tiles are loaded into whichever slot is
// free, so a slot-based seed would give the same tree another colour and shape after flying away and back.
// Debugging aid: 1 in the game. Below 1 every plant keeps its finer LODs further out, above 1 the coarser ones
// come closer, so the same view can be rendered with either of two neighbouring LODs and compared.
const VEG_LOD_DEBUG: f32 = 1.0;
const VEG_SHADOW_DEBUG: f32 = 1.0; // the same for the shadow: below 1 mesh shadows reach further, above 1 card shadows come closer

// Animals (fauna.rs, archetype 32): how far off each kind is drawn, metres. `maxd` is the archetype's own
// draw distance (three times the ground-cover radius): insects come with the litter tiles and ground birds with
// the ground-cover tiles, which reach less far on lower presets. Used by the culler and by veg.wgsl.
const ARCH_FAUNA: u32 = 32u;
// The large animals (beasts.rs) are instances of ARCH_FAUNA drawn from lists of their own, one to a kind: the culler
// files them under this + the kind, with these distances (at scale 1, reference pixels) for their four levels.
const ARCH_BEAST: u32 = 64u;
// The lie of the land round the camera for the large animals that run over it (grass.wgsl `herd_ground` works it out,
// veg.wgsl `hg_at` reads it): HG_N by HG_N heights HG_STEP metres apart in the camera's tangent frame. It lies in the
// archetype table behind the rigs (renderer.rs HERD_AT), an entry of its own first: x, z of its first post, 1 once made.
const HG_AT: u32 = 158u;
const HG_N: u32 = 192u;
const HG_STEP: f32 = 1.25;
const BZ_LOD: vec3f = vec3f(16.0, 42.0, 120.0);
const BZ_FUR: f32 = 11.0; // how far the fur's shells are seen (m)
fn fauna_far(species: u32, maxd: f32) -> f32 {
    if (species == 2u) { return min(45.0, maxd * 0.07); }
    if (species == 7u) { return min(30.0, maxd * 0.045); }
    if (species <= 1u) { return min(select(28.0, 32.0, species == 1u), maxd * 0.042); }
    if (species == 3u) { return min(110.0, maxd * 0.3); }
    if (species == 4u) { return min(320.0, maxd); }
    if (species == 5u) { return min(380.0, maxd); }
    return maxd;
}

// Things in the air near the camera that ride on the animals' archetype (fauna.rs LEAF, MOTE): a falling leaf is
// a butterfly instance and a mote of pollen, seed fluff or dust a firefly instance with bit 15 set. Neither casts
// a shadow and both are drawn from the small mesh (the culler); the culler and veg.wgsl must agree on all below.
fn fauna_tiny(packed: u32) -> bool {
    let sp = (packed >> 12u) & 7u;
    return ((packed >> 15u) & 1u) == 1u && (sp == 0u || sp == 2u);
}
fn tiny_far(sp: u32, maxd: f32) -> f32 { return select(min(12.0, maxd * 0.03), min(24.0, maxd * 0.04), sp == 0u); }
// How many of the leaves under broadleaf trees are falling, 0..1: a few in summer, many in autumn while the trees
// shed, none from when they are bare until the next summer; more in a gust and in a strong wind.
fn leaf_rate(gust: f32) -> f32 {
    let sw = G.season.x;
    let shed = smoothstep(1.55, 2.05, sw) * (1.0 - smoothstep(2.70, 2.95, sw));
    let base = 0.06 * step(0.85, sw) * step(sw, 2.9) + 0.85 * shed;
    return clamp(base * (0.25 + 0.75 * gust) * (0.4 + 0.6 * min(G.fog.w, 2.5)), 0.0, 1.0);
}
// One leaf's fall: it drops from the crown every T seconds (its own), if the leaf rate at the moment it lets go
// says so. (on 0/1, phase 0..1 of the cycle, T). gp: where it is (tangent frame xz, for the gust there).
fn leaf_cycle(sid: u32, gp: vec2f) -> vec3f {
    let r = rand_u(sid * 97u + 13u);
    let T = 7.0 + 6.0 * rand_u(sid * 101u + 7u);
    let q = G.cam_pos.w / T + r;
    let k = floor(q);
    let rate = leaf_rate(wind_gust(gp, (k - r) * T));
    let on = step(rand_u(sid * 103u + u32(i32(k) & 0xffff) * 7919u), rate);
    return vec3f(on, fract(q), T);
}
// How many motes are about, 0..1: by day, not in rain or on snow, more in wind and in a gust.
fn mote_rate(gust: f32, sun_h: f32) -> f32 {
    let day = smoothstep(0.0, 0.12, sun_h);
    return day * (1.0 - smoothstep(0.05, 0.3, G.style.w)) * (1.0 - smoothstep(0.02, 0.2, snow_lying())) * (0.35 + 0.45 * min(G.fog.w / 1.5, 1.0)) * (0.55 + 0.45 * gust);
}

fn veg_seed(pos: vec3f, packed: u32) -> u32 {
    var h = bitcast<u32>(pos.x) * 2654435761u ^ (bitcast<u32>(pos.z) * 2246822519u + 374761393u) ^ (packed * 3266489917u);
    h = (h ^ (h >> 15u)) * 2246822519u;
    return (h ^ (h >> 13u)) & 0xffffffu;
}

fn veg_thin(dist: f32, radius: f32, thin: vec2f, id: u32) -> f32 {
    if (thin.x <= 0.0) { return 1.0; }
    let px = 2.0 * radius / max(dist * G.screen.w, 1e-6);
    let t = px / thin.x;
    if (t >= 1.0) { return 1.0; }
    let keep = max(t * t, thin.y);
    if (rand_u(id * 7u + 3u) >= keep) { return 0.0; }
    return inverseSqrt(keep);
}

// Share of a thinned tree that is drawn yet, 0..1: a tree that comes back as the camera approaches fades in
// over a stretch of the way instead of appearing in one frame (veg.wgsl dithers by it). The culler keeps its
// hard test; the fade starts exactly where that lets the tree through.
fn veg_thin_fade(dist: f32, radius: f32, thin: vec2f, id: u32) -> f32 {
    if (thin.x <= 0.0) { return 1.0; }
    let px = 2.0 * radius / max(dist * G.screen.w, 1e-6);
    let t = px / thin.x;
    let r = rand_u(id * 7u + 3u);
    if (t >= 1.0 || r < thin.y) { return 1.0; }
    return smoothstep(r, mix(r, 1.0, 0.35), t * t);
}

// Tree shadows: the reduced mesh casts them near the camera, the crown card further off. Which of the two is
// decided per tree from its distance, the same in every cascade it falls into (so the edge between two
// cascades never shows two different shadows of one tree), and over a band both are drawn and dithered.
// 0 = mesh only, 1 = card only. Used by the culler and by the vertex shader, which must agree.
fn veg_shadow_card(dist: f32, id: u32) -> f32 {
    let s = G.cascade_splits.y * (0.88 + 0.24 * rand_u(id * 23u + 6u));
    return smoothstep(s * 0.80, s * 1.15, dist * VEG_SHADOW_DEBUG);
}
