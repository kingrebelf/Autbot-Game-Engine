// HDR display output (src/hdr.rs). Pure functions, put in front of postfx.wgsl and text.wgsl.
//
// The final pass makes the SDR picture as always (tone mapped, graded, display-encoded with gamma 2.2, 0..1 with
// 1 = white). On an HDR display that picture is the part below paper white, and the tone curve continues above it:
// hdr_from_display() decodes it, leaves everything under the knee alone (relative to paper white), and stretches the
// top of the curve, where AgX has squeezed the sun, its glints and sunlit cloud into the last few percent, out to the
// display's peak. Then it encodes for the surface:
//   mode 1  scRGB: Rgba16Float, extended linear sRGB (BT.709 primaries, 1.0 = 80 nits)
//   mode 2  HDR10: Rgb10a2Unorm, BT.2100 PQ (BT.2020 primaries, 0..1 = 0..10,000 nits)
// `headroom` is peak / paper white (>= 1); `paper` is paper white in nits. Menus and HUD text (hdr_ui) sit at paper
// white, not stretched.

// Display-linear level (of paper white) below which HDR output is the SDR picture unchanged.
const HDR_KNEE: f32 = 0.6;

// The top of the curve: `y` (display-linear, 0..1 of paper white) to 0..headroom. The identity below the knee and
// at headroom 1; above the knee a rational curve with slope 1 at the knee, rising monotonically to `headroom` at 1.
fn hdr_expand(y: f32, headroom: f32) -> f32 {
    let h = max(headroom, 1.0);
    if (y <= HDR_KNEE || h <= 1.0) { return y; }
    let u = min((y - HDR_KNEE) / (1.0 - HDR_KNEE), 1.0);
    let q = (1.0 - HDR_KNEE) / (h - HDR_KNEE);
    return HDR_KNEE + (min(y, 1.0) - HDR_KNEE) / (1.0 - u * (1.0 - q));
}

fn hdr_pq(nits: vec3f) -> vec3f {
    let m1 = 0.1593017578125;
    let m2 = 78.84375;
    let c1 = 0.8359375;
    let c2 = 18.8515625;
    let c3 = 18.6875;
    let y = pow(clamp(nits / 10000.0, vec3f(0.0), vec3f(1.0)), vec3f(m1));
    return pow((c1 + c2 * y) / (1.0 + c3 * y), vec3f(m2));
}

// Linear BT.709 light, in units of paper white, to what the surface takes.
fn hdr_encode(lin: vec3f, mode: f32, paper: f32) -> vec3f {
    let nits = max(lin, vec3f(0.0)) * paper;
    if (mode > 1.5) {
        // BT.709 -> BT.2020 primaries (ITU-R BT.2087)
        let m = mat3x3f(0.6274040, 0.0690970, 0.0163916,
                        0.3292820, 0.9195400, 0.0880132,
                        0.0433136, 0.0113612, 0.8955950);
        return hdr_pq(m * nits);
    }
    return nits / 80.0;
}

// The finished SDR picture `c` (display-encoded, 0..1) for an HDR surface.
fn hdr_from_display(c: vec3f, mode: f32, headroom: f32, paper: f32) -> vec3f {
    let lin = pow(clamp(c, vec3f(0.0), vec3f(1.0)), vec3f(2.2));
    let l = dot(lin, vec3f(0.2126, 0.7152, 0.0722));
    let lh = hdr_expand(l, headroom);
    let out = min(lin * (lh / max(l, 1e-6)), vec3f(max(headroom, 1.0)));
    return hdr_encode(select(out, lin, l <= 1e-6), mode, paper);
}

// UI colour (sRGB-encoded, as the HUD draws it) at paper white.
fn hdr_ui(c: vec3f, mode: f32, paper: f32) -> vec3f {
    return hdr_encode(pow(clamp(c, vec3f(0.0), vec3f(1.0)), vec3f(2.2)), mode, paper);
}
