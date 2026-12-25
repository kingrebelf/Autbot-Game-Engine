//! Buildings that are mostly decks and open air: parking garages, air-taxi ports, stepwells and fountain houses.

use super::*;

/// Most cars parked in one garage (some sixty triangles each).
const MOST_CARS: usize = 110;

/// A piece of floor, facing up.
fn floor(k: &mut Kb, x: [f32; 2], z: [f32; 2], y: f32, m: &Mat) {
    k.quad_uv([Vec3::new(x[0], y, z[0]), Vec3::new(x[1], y, z[0]), Vec3::new(x[1], y, z[1]), Vec3::new(x[0], y, z[1])], [[x[0], z[0]], [x[1], z[0]], [x[1], z[1]], [x[0], z[1]]], Vec3::Y, m, [1.0; 4]);
}

/// A car standing at `at`, its nose along `dir`: enough of one to be seen over a parapet.
fn parked_car(k: &mut Kb, at: Vec3, dir: Vec3, col: [f32; 3], van: bool) {
    let side = Vec3::Y.cross(dir);
    let body = Mat::new(M_PAINT, col);
    let glass = Mat::new(M_PAINT, [0.05, 0.06, 0.07]);
    let black = Mat::new(M_PAINT, [0.06, 0.06, 0.06]);
    // from the tail over the roof to the nose: along, up, half width
    let sedan = [(-2.2f32, 0.32f32, 0.84f32), (-2.25, 0.78, 0.86), (-1.6, 0.95, 0.84), (-0.95, 1.42, 0.62), (0.45, 1.42, 0.62), (1.15, 0.96, 0.82), (2.1, 0.8, 0.82), (2.2, 0.32, 0.84)];
    let tall = [(-2.3f32, 0.34f32, 0.88f32), (-2.35, 1.0, 0.9), (-2.25, 1.06, 0.88), (-1.95, 1.72, 0.72), (0.5, 1.72, 0.72), (1.25, 1.06, 0.86), (2.2, 0.88, 0.86), (2.3, 0.34, 0.88)];
    let l = if van { tall } else { sedan };
    let p = |i: usize, s: f32| at + dir * l[i].0 + Vec3::Y * l[i].1 + side * (l[i].2 * s);
    for i in 0..l.len() - 1 {
        let q = [p(i, -1.0), p(i, 1.0), p(i + 1, 1.0), p(i + 1, -1.0)];
        let out = dir * (l[i].1 - l[i + 1].1) + Vec3::Y * (l[i + 1].0 - l[i].0);
        k.quad_uv(q, [[0.0, 0.0], [1.7, 0.0], [1.7, 1.0], [0.0, 1.0]], out.normalize_or(Vec3::Y), if i == 2 || i == 4 { &glass } else { &body }, [1.0; 4]);
    }
    for s in [-1.0f32, 1.0] {
        let uv = [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]];
        for q in [[0, 1, 6, 7], [1, 2, 5, 6]] {
            k.quad_uv(q.map(|i| p(i, s)), uv, side * s, &body, [0.9; 4]);
        }
        k.quad_uv([2, 3, 4, 5].map(|i| p(i, s)), uv, (side * s + Vec3::Y * 0.3).normalize(), &glass, [1.0; 4]);
        for a in [-1.35f32, 1.35] {
            disc(k, at + dir * a + Vec3::Y * 0.32 + side * (s * 0.91), dir, Vec3::Y, side * s, 0.32, 8, &black);
        }
    }
}

/// How the decks of a garage are closed towards the street.
#[derive(Clone, Copy, PartialEq)]
enum Screen {
    /// concrete panels between piers
    Precast,
    /// the same faced in brick
    Brick,
    /// upright metal blades over a low upstand
    Blades,
    /// perforated metal sheets in two tones, some left out
    Sheets,
}

/// Where cars go in and out along the front of a garage `w` metres wide, from its left end.
fn gates_of(w: f32) -> [[f32; 2]; 2] {
    let gate = 3.3f32;
    let g0 = (w * 0.5 + 0.4).min(w - gate * 2.0 - 1.6);
    [[g0, g0 + gate], [g0 + gate + 0.7, g0 + gate * 2.0 + 0.7]]
}

/// The strip in front of a garage's gates that has to be a drive, across its front from the middle.
pub fn garage_drive(w: f32) -> [f32; 2] {
    let g = gates_of(w);
    [g[0][0] - w * 0.5, g[1][1] - w * 0.5]
}

/// A parking garage: open decks on columns, a ramp up the middle, stair towers, a way in with barriers, cars.
pub(super) fn garage(k: &mut Kb, c: &Cx, r: &mut R) {
    let s = c.s;
    let mut st = c.st.clone();
    st.lite = true;
    let ([x0, x1], [z0, z1], fh, n) = (c.x, c.z, c.fh, c.floors);
    let top = c.body;
    let conc = Mat::new(M_CONCRETE, [0.66, 0.65, 0.62]);
    let pale = Mat::new(M_CONCRETE, [0.76, 0.75, 0.71]);
    let steel = Mat::new(M_METAL, [0.55, 0.56, 0.58]);
    let white = Mat::new(M_PAINT, [0.88, 0.88, 0.85]);
    let yellow = Mat::new(M_PAINT, [0.9, 0.7, 0.1]);
    // (neighbouring seeds start alike)
    for _ in 0..3 {
        r.f();
    }
    let screen = match st.wall {
        WallKind::Brick => Screen::Brick,
        _ => r.pick(&[Screen::Precast, Screen::Precast, Screen::Brick, Screen::Blades, Screen::Sheets]),
    };
    let face = match screen {
        Screen::Brick => Mat::new(M_BRICK, r.pick(&[[0.5, 0.25, 0.18], [0.58, 0.4, 0.28], [0.42, 0.3, 0.25]])),
        _ => pale,
    };
    let tint = r.pick(&[[0.72, 0.74, 0.75], [0.36, 0.4, 0.42], [0.46, 0.27, 0.17], [0.24, 0.42, 0.46]]);

    // ---- decks: slabs with a well in the middle where the ramps climb
    let ramp = c.w > 16.0 && c.d > 24.0;
    let half = 2.9f32;
    let run = [z0 + 6.5, z1 - 6.5];
    let i = 0.12f32;
    for l in 1..=n {
        let y = [l as f32 * fh - 0.32, l as f32 * fh];
        if ramp {
            for x in [[x0 + i, -half], [half, x1 - i]] {
                cuboid(k, x, y, [z0 + i, z1 - i], &conc);
            }
            for z in [[z0 + i, run[0]], [run[1], z1 - i]] {
                cuboid(k, [-half, half], y, z, &conc);
            }
            // the ramp up to this deck
            let (a, b) = (Vec3::new(0.0, y[1] - fh, run[0]), Vec3::new(0.0, y[1], run[1]));
            let up = (b - a).cross(Vec3::X).normalize();
            let up = if up.y < 0.0 { -up } else { up };
            let len = (b - a).length();
            for (d, nn) in [(0.0, up), (0.25, -up)] {
                let o = up * -d;
                k.quad_uv([a - Vec3::X * half + o, a + Vec3::X * half + o, b + Vec3::X * half + o, b - Vec3::X * half + o], [[0.0, 0.0], [half * 2.0, 0.0], [half * 2.0, len], [0.0, len]], nn, &conc, [0.9; 4]);
            }
            for x in [-half, half] {
                k.beam(a + Vec3::new(x, 0.45, 0.0), b + Vec3::new(x, 0.45, 0.0), Vec3::X, 0.16, 1.0, &conc);
            }
        } else {
            cuboid(k, [x0 + i, x1 - i], y, [z0 + i, z1 - i], &conc);
        }
        // strip lights under it: garages are lit all day
        let m = (c.d / 9.0).round().max(1.0) as usize;
        let glow = Mat::new(M_GLOW, [0.95, 0.97, 1.0]).layer(18);
        for j in 0..m {
            let z = z0 + c.d * (j as f32 + 0.5) / m as f32;
            for x in [x0 + 6.6, x1 - 6.6] {
                if x.abs() > half + 0.3 {
                    cuboid(k, [x - 0.07, x + 0.07], [y[0] - 0.09, y[0] - 0.01], [z - 0.7, z + 0.7], &glow);
                }
            }
        }
    }
    if ramp {
        // round the well on the roof
        for x in [-half - 0.1, half + 0.1] {
            cuboid(k, [x - 0.1, x + 0.1], [top, top + 0.95], run, &pale);
        }
        cuboid(k, [-half, half], [top, top + 0.95], [run[0] - 0.2, run[0]], &pale);
    }

    // ---- columns
    let rows = (c.d / 8.0).round().max(2.0) as usize;
    let mut lines = vec![x0 + 0.45, x1 - 0.45];
    if ramp {
        lines.extend([-half - 0.35, half + 0.35]);
    }
    for j in 0..=rows {
        let z = z0 + 0.45 + (c.d - 0.9) * j as f32 / rows as f32;
        for &x in &lines {
            cuboid(k, [x - 0.24, x + 0.24], [0.0, top - 0.3], [z - 0.24, z + 0.24], &conc);
        }
    }

    // ---- the street side: where the cars go in and out, and the stairs
    let front = c.front();
    let tower = 3.6f32.min(c.w * 0.2);
    // (the kit's front runs from the left end, x0)
    let gates = gates_of(c.w);
    let clear = 2.5f32.min(fh - 0.45);
    for (side, (f, len)) in c.whole(Roof::None).walls().iter().enumerate() {
        let len = *len;
        let skip = if side == 0 { tower } else { 0.0 };
        let bays_n = (len / 8.0).round().max(2.0) as usize;
        for l in 0..=n {
            let y = l as f32 * fh;
            if l == 0 {
                // at the ground: a low wall, open at the gates
                let mut from = skip;
                let mut parts = vec![];
                if side == 0 {
                    for g in gates {
                        parts.push([from, g[0]]);
                        from = g[1];
                    }
                }
                parts.push([from, len]);
                for u in parts {
                    cuboid_on(k, f, u, [0.0, 1.05], [-0.2, 0.0], &face);
                    cuboid_on(k, f, u, [1.05, 1.13], [-0.24, 0.04], &pale);
                }
                continue;
            }
            // the edge of each deck: a panel as high as a bumper guard, a coping on the roof
            let high = if l == n { 1.12 } else if matches!(screen, Screen::Blades | Screen::Sheets) { 0.55 } else { 1.0 };
            cuboid_on(k, f, [skip, len], [y - 0.5, y + high], [-0.12, 0.05], &face);
            slab(k, f, [skip, len], [y - 0.5, y - 0.38], [0.05, 0.09], &pale);
            if l == n || screen == Screen::Brick {
                cuboid_on(k, f, [skip, len], [y + high, y + high + 0.08], [-0.16, 0.09], &pale);
            }
            if high < 1.0 {
                for h in [0.8f32, 1.05] {
                    k.beam(f.at(skip, y + h, -0.06), f.at(len, y + h, -0.06), Vec3::Y, 0.05, 0.05, &steel);
                }
            }
        }
        match screen {
            Screen::Precast | Screen::Brick => {
                for j in 0..=bays_n {
                    let u = (j as f32 / bays_n as f32 * len).clamp(skip + 0.3, len - 0.3);
                    if side == 0 && gates.iter().any(|g| u > g[0] - 0.3 && u < g[1] + 0.3) {
                        slab(k, f, [u - 0.3, u + 0.3], [fh - 0.5, top + 0.4], [0.0, 0.2], &pale);
                    } else {
                        slab(k, f, [u - 0.3, u + 0.3], [st.foot.max(-0.4), top + 0.4], [0.0, 0.2], &pale);
                    }
                }
            }
            Screen::Blades => {
                let m = ((len - skip) / 0.75).round() as usize;
                let (a, b) = (Mat::new(M_METAL, tint), Mat::new(M_METAL, tint.map(|v| v * 0.72)));
                for j in 0..m {
                    let u = skip + (len - skip) * (j as f32 + 0.5) / m as f32;
                    // (their feet and heads rise and fall in a slow wave)
                    let wave = (j as f32 * 0.21 + s.seed as f32 % 7.0).sin();
                    bar(k, f, [u - 0.05, u + 0.05], [fh - 0.4 + 0.5 * (1.0 + wave) * 0.5, top + 0.5 + 0.7 * wave.abs()], [0.08, 0.34], if j % 3 == 0 { &b } else { &a });
                }
                for y in [fh + 0.4, top - 0.2] {
                    slab(k, f, [skip, len], [y, y + 0.1], [0.05, 0.12], &steel);
                }
            }
            Screen::Sheets => {
                let m = ((len - skip) / 2.4).round().max(2.0) as usize;
                let bw = (len - skip) / m as f32;
                // (smooth panels: only corrugated metal rusts)
            let tones = [Mat::new(M_METAL, tint).layer(2), Mat::new(M_METAL, tint.map(|v| (v * 1.25).min(0.9))).layer(2)];
                for l in 1..n {
                    let y = l as f32 * fh;
                    for j in 0..m {
                        if r.chance(0.62) {
                            let u = skip + j as f32 * bw;
                            slab(k, f, [u + 0.06, u + bw - 0.06], [y - 0.42, y + fh - 1.2], [0.08, 0.13], &r.pick(&tones));
                        }
                    }
                }
            }
        }
    }

    // ---- gates: a headroom bar, an island with the ticket machine, arms
    let dark = Mat::new(M_PAINT, [0.12, 0.13, 0.14]);
    let red = Mat::new(M_PAINT, [0.75, 0.1, 0.08]);
    for (j, g) in gates.iter().enumerate() {
        cuboid_on(k, &front, [g[0] + 0.1, g[1] - 0.1], [clear, clear + 0.14], [0.12, 0.26], &yellow);
        for q in 0..5 {
            let u = g[0] + 0.25 + q as f32 * (g[1] - g[0] - 0.5) / 5.0;
            slab(k, &front, [u, u + 0.28], [clear, clear + 0.14], [0.26, 0.265], &dark);
        }
        let arm = front.shift(0.0, -3.0);
        for q in 0..6 {
            let u = g[0] + 0.35 + q as f32 * 0.45;
            cuboid_on(k, &arm, [u, u + 0.45], [0.95, 1.05], [-0.03, 0.03], if q % 2 == 0 { &white } else { &red });
        }
        cuboid_on(k, &arm, [g[0] + 0.02, g[0] + 0.34], [0.0, 1.1], [-0.16, 0.16], &yellow);
        cuboid_on(k, &arm, [g[0] - 0.4 * j as f32 + 0.02, g[0] + 0.3], [0.0, 1.3], [0.8, 1.15], &dark);
        // a red cross over the way out, a green arrow over the way in
        let light = if j == 0 { [0.1, 1.0, 0.3] } else { [1.0, 0.12, 0.08] };
        cuboid_on(k, &front, [(g[0] + g[1]) * 0.5 - 0.16, (g[0] + g[1]) * 0.5 + 0.16], [clear + 0.2, clear + 0.42], [0.06, 0.12], &Mat::new(M_GLOW, light).layer(30));
    }
    // the word over them, and a lit P by the corner
    let blue = Mat::new(M_PAINT, [0.05, 0.2, 0.55]);
    let sign = [gates[0][0] - 0.3, gates[1][1] + 0.3];
    let sy = fh + 0.95;
    cuboid_on(k, &front, sign, [fh - 0.5, sy], [0.2, 0.38], &blue);
    let year = if st.year > 0 { st.year } else { 2000 };
    let lit = Mat::new(M_GLOW, [1.0, 1.0, 1.0]).layer(16);
    let text = super::super::super::lettering::Text::new("PARKING", super::super::super::lettering::face_for(year, &st.region, "official", 1), 0.8).fit((sign[1] - sign[0]) * 0.8).raised(0.04);
    super::super::super::lettering::write(k, front.at((sign[0] + sign[1]) * 0.5, fh + 0.2, 0.39), -front.t, Vec3::Y, &text, &lit);
    let py = top.min(3.0 * fh) - 0.6;
    // a blade sign standing out from the wall, read from both sides
    cuboid_on(k, &front, [tower + 0.15, tower + 0.35], [py, py + 1.9], [0.1, 1.5], &blue);
    for (u, n) in [(tower + 0.15, -front.t), (tower + 0.35, front.t)] {
        let p = super::super::super::lettering::Text::new("P", super::super::super::lettering::face_for(year, &st.region, "official", 1), 1.4).raised(0.03);
        super::super::super::lettering::write(k, front.at(u, py + 0.42, 0.8) + n * 0.01, Vec3::Y.cross(n), Vec3::Y, &p, &lit);
    }

    // ---- stair towers: glazed to the street, one more at the back corner
    let deep = 6.4f32.min(c.d * 0.3);
    let head = top + 2.9;
    for (x, z, glazed) in [([x0, x0 + tower], [z0, z0 + deep], true), ([x1 - tower, x1], [z1 - deep, z1], false)] {
        let ws = walls_of(x[0], x[1], z[0], z[1]);
        let seen = if glazed { 0 } else { 2 };
        for (j, (f, len)) in ws.iter().enumerate() {
            if j == seen {
                if glazed {
                    // seen through the glass: two flights a storey with a landing between them, plain walls
                    let (a, b, zs) = (x[0] + 0.25, x[1] - 0.25, [z[0] + 1.5, z[1] - 1.55]);
                    let mid = (a + b) * 0.5;
                    for w in [[a - 0.1, a], [b, b + 0.1]] {
                        cuboid(k, w, [0.0, head - 0.05], [z[0] + 0.1, z[1] - 0.15], &white);
                    }
                    cuboid(k, [a, b], [0.0, head - 0.05], [z[1] - 0.25, z[1] - 0.15], &white);
                    for l in 0..n {
                        let y = l as f32 * fh;
                        let half_up = y + fh * 0.5;
                        k.beam(Vec3::new((a + mid) * 0.5, y, zs[0]), Vec3::new((a + mid) * 0.5, half_up, zs[1]), Vec3::X, mid - a - 0.1, 0.24, &conc);
                        k.beam(Vec3::new((b + mid) * 0.5, half_up, zs[1]), Vec3::new((b + mid) * 0.5, y + fh, zs[0]), Vec3::X, b - mid - 0.1, 0.24, &conc);
                        cuboid(k, [a, b], [half_up - 0.2, half_up], [zs[1], z[1] - 0.25], &conc);
                        cuboid(k, [a, b], [y + fh - 0.2, y + fh], [z[0] + 0.2, zs[0]], &conc);
                        for (p, q) in [((half_up, zs[1]), (y, zs[0])), ((half_up, zs[1]), (y + fh, zs[0]))] {
                            let rail = |h: f32, z: f32| Vec3::new(mid, h + 0.95, z);
                            k.beam(rail(p.0, p.1), rail(q.0, q.1), Vec3::X, 0.05, 0.05, &steel);
                        }
                    }
                }
                for l in 0..n + 1 {
                    let y = l as f32 * fh;
                    let hi = (y + fh).min(head);
                    let mut pane = |u: [f32; 2], y: [f32; 2], d: f32| {
                        if glazed {
                            panel(k, f, u, y, d, &Mat::new(M_GLASS, [0.55, 0.62, 0.62]).layer(255));
                        } else {
                            glass(k, f, u, y, d, st.glass_tint, false);
                        }
                    };
                    if l == 0 && glazed {
                        pane([0.35, 1.45], [0.03, 2.2], -0.04);
                        pane([1.5, len - 0.3], [0.1, fh - 0.15], 0.0);
                        pane([0.35, 1.5], [2.25, fh - 0.15], 0.0);
                        frame(k, f, [0.35, 1.45], [0.03, 2.2], 0.07, [-0.04, 0.04], &st.frame);
                    } else {
                        pane([0.3, len - 0.3], [y + 0.1, hi - 0.12], 0.0);
                    }
                    slab(k, f, [0.3, len - 0.3], [hi - 0.15, hi + 0.1], [0.0, 0.06], &steel);
                }
                bar(k, f, [len * 0.5 - 0.04, len * 0.5 + 0.04], [2.3, head], [0.0, 0.07], &steel);
                for u in [[0.0, 0.3], [len - 0.3, *len]] {
                    slab(k, f, u, [0.0, head], [-0.02, 0.06], &face);
                    panel(k, f, u, [0.0, head], 0.0, &face);
                }
            } else {
                panel(k, f, [0.0, *len], [0.0, head], 0.02, &face);
                if j == (seen + 2) % 4 {
                    panel(k, f, [len * 0.5 - 0.5, len * 0.5 + 0.5], [top + 0.02, top + 2.1], 0.04, &Mat::new(M_METAL, [0.32, 0.36, 0.4]));
                }
            }
        }
        cuboid(k, [x[0] - 0.15, x[1] + 0.15], [head, head + 0.22], [z[0] - 0.15, z[1] + 0.15], &pale);
    }

    // ---- stalls along both long sides, on every deck and on the roof, and the cars in them
    let pitch = 2.65f32;
    let m = ((c.d - deep - 1.4) / pitch).floor().max(0.0) as usize;
    // (what they back on to, which way that is, where they start and how many)
    let mut rows = vec![(x0, -1.0f32, z0 + deep + 0.9, m), (x1, 1.0, z0 + 0.9, m)];
    if ramp && c.w * 0.5 - half > 17.0 {
        // and against the ramps where the decks are wide enough for another row
        let m = ((run[1] - run[0]) / pitch).floor() as usize;
        rows.extend([(-half - 0.6, 1.0, run[0], m), (half + 0.6, -1.0, run[0], m)]);
    }
    let spaces = rows.iter().map(|r| r.3).sum::<usize>() * (n as usize + 1);
    let full = (MOST_CARS as f32 / spaces.max(1) as f32).min(0.62);
    const PAINTS: [[f32; 3]; 9] = [[0.8, 0.8, 0.79], [0.62, 0.64, 0.66], [0.3, 0.31, 0.33], [0.09, 0.09, 0.1], [0.42, 0.07, 0.06], [0.1, 0.17, 0.34], [0.22, 0.29, 0.25], [0.52, 0.47, 0.38], [0.74, 0.75, 0.77]];
    for l in 0..=n {
        let y = l as f32 * fh + 0.02;
        for &(back, sg, from, m) in &rows {
            for j in 0..=m {
                let z = from + j as f32 * pitch;
                if l == n {
                    let q = [back - sg * 5.3, back - sg * 0.5];
                    floor(k, [q[0].min(q[1]), q[0].max(q[1])], [z - 0.05, z + 0.05], y, &white);
                }
                if j < m && r.chance(if l == n { full * 0.45 } else { full }) {
                    let col = r.pick(&PAINTS);
                    parked_car(k, Vec3::new(back - sg * 2.9, y - 0.02, z + pitch * 0.5), Vec3::X * if r.chance(0.8) { sg } else { -sg }, col, r.chance(0.35));
                }
            }
        }
    }

    // ---- lamps on the roof
    let lamps = (c.d / 18.0).round().max(1.0) as usize;
    for j in 0..lamps {
        let z = z0 + c.d * (j as f32 + 0.5) / lamps as f32;
        for sg in [-1.0f32, 1.0] {
            let p = Vec3::new(sg * (half + 0.5).min(c.w * 0.3), top, z);
            column(k, Vec3::new(p.x, 0.0, z), 0.07, top, top + 4.6, 2, &steel);
            cuboid(k, [p.x - 0.15 + sg * 0.5, p.x + 0.15 + sg * 0.5], [top + 4.5, top + 4.6], [z - 0.3, z + 0.3], &steel);
            cuboid(k, [p.x - 0.12 + sg * 0.5, p.x + 0.12 + sg * 0.5], [top + 4.44, top + 4.5], [z - 0.26, z + 0.26], &Mat::new(M_GLOW, [1.0, 0.95, 0.85]).layer(64 + 50));
            k.beam(Vec3::new(p.x, top + 4.55, z), Vec3::new(p.x + sg * 0.5, top + 4.55, z), Vec3::Z, 0.08, 0.06, &steel);
        }
    }
}

/// A port for air taxis and drones: a glass hall, landing pads on its roof.
pub(super) fn vertiport(k: &mut Kb, c: &Cx, r: &mut R) {
    let s = c.s;
    let mut st = c.st.clone();
    st.lite = true;
    st.glass_tint = Vec3::new(0.6, 0.7, 0.75);
    let base = st.base_mat;
    lobby(k, &st, s, c.x, c.z, c.fh, &base, None);
    let pale = Mat::new(M_METAL, [0.78, 0.8, 0.82]);
    for (f, len) in c.whole(Roof::None).walls() {
        if c.floors > 1 {
            curtain(k, &st, &f, len, c.fh, c.floors - 1, c.fh, 3.0, 0.0, &Mat::new(M_PAINT, [0.3, 0.36, 0.4]));
        }
        sign_band(k, &st, &f, [len * 0.5 - 3.0f32.min(len * 0.3), len * 0.5 + 3.0f32.min(len * 0.3)], [c.fh - 0.35, c.fh + 0.35], 0.15, r);
    }
    let y = c.body;
    cuboid(k, [c.x[0] - 1.2, c.x[1] + 1.2], [y, y + 0.55], [c.z[0] - 1.2, c.z[1] + 1.2], &pale);
    floor(k, [c.x[0] - 0.9, c.x[1] + 0.9], [c.z[0] - 0.9, c.z[1] + 0.9], y + 0.56, &Mat::new(M_CONCRETE, [0.42, 0.43, 0.45]));
    let want = s.params.iter().find(|p| p.0 == "pads").map_or(4.0, |p| p.1).max(1.0);
    // as many pads as were asked for, or as large ones as fit
    let cols = ((want * c.w / c.d).sqrt().round()).max(1.0);
    let rows = (want / cols).ceil();
    let (pw, pd) = (c.w / cols, c.d / rows);
    let rad = pw.min(pd) * 0.42;
    let (white, lamp) = (Mat::new(M_PAINT, [0.92, 0.92, 0.9]), Mat::new(M_GLOW, [0.2, 1.0, 0.45]).layer(64 + 40));
    for i in 0..cols as usize {
        for j in 0..rows as usize {
            let p = Vec3::new(c.x[0] + (i as f32 + 0.5) * pw, y + 0.6, c.z[0] + (j as f32 + 0.5) * pd);
            disc(k, p, Vec3::X, Vec3::Z, Vec3::Y, rad, 24, &Mat::new(M_ASPHALT, [0.2, 0.21, 0.23]));
            lathe(k, Vec3::new(p.x, 0.0, p.z), &[(rad, p.y), (rad, p.y + 0.02), (rad - 0.3, p.y + 0.02)], 24, 0.0, false, false, &white);
            let h = rad * 0.45;
            for x in [-h * 0.6, h * 0.6] {
                floor(k, [p.x + x - h * 0.12, p.x + x + h * 0.12], [p.z - h, p.z + h], p.y + 0.02, &white);
            }
            floor(k, [p.x - h * 0.5, p.x + h * 0.5], [p.z - h * 0.12, p.z + h * 0.12], p.y + 0.02, &white);
            for a in 0..8 {
                let a = a as f32 * TAU / 8.0;
                let q = p + Vec3::new(a.cos(), 0.0, a.sin()) * (rad + 0.15);
                cuboid(k, [q.x - 0.08, q.x + 0.08], [p.y - 0.05, p.y + 0.1], [q.z - 0.08, q.z + 0.08], &lamp);
            }
        }
    }
    entrance(k, &st, s, c.z[0]);
}

/// A tank of steps round a pool, walled, with a pavilion on each corner and a way in at the front.
pub(super) fn stepwell(k: &mut Kb, c: &Cx, _r: &mut R) {
    let stone = c.st.wall_mat;
    let ([x0, x1], [z0, z1]) = (c.x, c.z);
    let rim = 2.2f32.min(c.w * 0.12);
    let tread = 0.62f32;
    let high = 3.6f32;
    let n = (((c.w.min(c.d) * 0.5 - rim) * 0.62 / tread).floor() as usize).clamp(4, 9);
    let gap = 1.6f32;
    for i in 0..n {
        let y = [high * i as f32 / n as f32, high * (i + 1) as f32 / n as f32];
        // this course reaches in from the wall by the rim and the steps above it
        let e = rim + (n - 1 - i) as f32 * tread;
        cuboid(k, [x0, x0 + e], y, [z0, z1], &stone);
        cuboid(k, [x1 - e, x1], y, [z0, z1], &stone);
        cuboid(k, [x0 + e, x1 - e], y, [z1 - e, z1], &stone);
        cuboid(k, [x0 + e, -gap], y, [z0, z0 + e], &stone);
        cuboid(k, [gap, x1 - e], y, [z0, z0 + e], &stone);
    }
    let e = rim + (n - 1) as f32 * tread;
    let q = [[x0 + e + 0.7, x1 - e - 0.7], [z0 + e + 0.9, z1 - e - 0.7]];
    floor(k, [x0 + e, x1 - e], [z0, z1 - e], 0.04, &Mat::new(M_PAVING, stone.col.to_array()));
    if q[0][1] > q[0][0] && q[1][1] > q[1][0] {
        // the pool in its kerb
        for (x, z) in [([q[0][0] - 0.3, q[0][1] + 0.3], [q[1][0] - 0.3, q[1][0]]), ([q[0][0] - 0.3, q[0][1] + 0.3], [q[1][1], q[1][1] + 0.3]), ([q[0][0] - 0.3, q[0][0]], q[1]), ([q[0][1], q[0][1] + 0.3], q[1])] {
            cuboid(k, x, [0.0, 0.42], z, &stone);
        }
        floor(k, q[0], q[1], 0.3, &Mat::new(M_PAINT, [0.05, 0.13, 0.12]));
    }
    // blind arches along the outside, and a moulding under the rim
    for (i, (f, len)) in walls_of(x0, x1, z0, z1).iter().enumerate() {
        let (cs, bw) = bays(*len, 3.0, true);
        for u in cs {
            if i == 0 && (u - len * 0.5).abs() < gap + 1.0 {
                continue;
            }
            archivolt(k, f, &Op::new(K::Win, u, (bw - 1.4).max(0.8), 0.7, 1.7).arched(0.8, true), 0.16, 0.1, &stone, 6);
        }
        for u in if i == 0 { vec![[0.0, len * 0.5 - gap], [len * 0.5 + gap, *len]] } else { vec![[0.0, *len]] } {
            slab(k, f, u, [high - 0.3, high + 0.04], [0.0, 0.16], &stone);
            slab(k, f, u, [0.0, 0.35], [0.0, 0.14], &stone);
        }
    }
    // a gate over the way in, domed pavilions on the corners
    for u in [-gap - 0.35, gap + 0.35] {
        cuboid(k, [u - 0.35, u + 0.35], [0.0, high + 1.4], [z0 - 0.1, z0 + 0.6], &stone);
    }
    cuboid(k, [-gap - 1.0, gap + 1.0], [high + 1.4, high + 1.8], [z0 - 0.2, z0 + 0.7], &stone);
    let a = rim * 0.42;
    for (x, z) in [(x0 + rim * 0.5, z0 + rim * 0.5), (x1 - rim * 0.5, z0 + rim * 0.5), (x0 + rim * 0.5, z1 - rim * 0.5), (x1 - rim * 0.5, z1 - rim * 0.5)] {
        for (dx, dz) in [(-a, -a), (a, -a), (a, a), (-a, a)] {
            column(k, Vec3::new(x + dx, 0.0, z + dz), 0.1, high, high + 2.0, 1, &stone);
        }
        cuboid(k, [x - a - 0.28, x + a + 0.28], [high + 2.0, high + 2.2], [z - a - 0.28, z + a + 0.28], &stone);
        lathe(k, Vec3::new(x, 0.0, z), &dome_prof(a + 0.1, high + 2.2, a * 1.1, false, 6), 12, 0.0, true, false, &stone);
        lathe(k, Vec3::new(x, 0.0, z), &[(0.05, high + 2.2 + a * 1.05), (0.09, high + 2.4 + a * 1.1), (0.0, high + 2.8 + a * 1.1)], 6, 0.0, true, false, &stone);
    }
}

/// Where an aqueduct ends: a tank house of dressed stone, water running from arched niches into a trough.
pub(super) fn fountain_house(k: &mut Kb, c: &Cx, r: &mut R) {
    let stone = c.st.wall_mat;
    let h = c.body;
    let zf = c.z[0] + (c.d * 0.35).min(2.6);
    let mut st = c.st.clone();
    st.surround = Trim::None;
    for (i, (f, len)) in walls_of(c.x[0], c.x[1], zf, c.z[1]).iter().enumerate() {
        let mut ops = vec![];
        if i == 0 {
            let (cs, bw) = bays(*len, 2.6, true);
            for u in cs {
                ops.push(Op::new(K::Void(0.6), u, (bw * 0.6).min(1.7), 0.7, (h * 0.5).min(2.2)).arched(1.0, false));
            }
        }
        wall(k, &st, f, *len, 0.0, h, &ops, &stone);
        for o in &ops {
            let u = o.c();
            archivolt(k, f, o, 0.2, 0.1, &stone, 8);
            // the spout and what falls from it
            cuboid_on(k, f, [u - 0.09, u + 0.09], [1.35, 1.5], [-0.6, 0.18], &Mat::new(M_METAL, [0.4, 0.3, 0.16]));
            slab(k, f, [u - 0.04, u + 0.04], [0.45, 1.36], [0.12, 0.16], &Mat::new(M_PAINT, [0.75, 0.82, 0.85]));
        }
        slab(k, f, [-0.02, len + 0.02], [h - 0.15, h + 0.15], [0.0, 0.3], &stone);
        slab(k, f, [0.0, *len], [h * 0.72, h * 0.72 + 0.16], [0.0, 0.12], &stone);
    }
    let m = Mass::new(c.x, [zf, c.z[1]], 1, h, Roof::Flat).parapet(0.45);
    roof(k, &st, c.s, &m, r);
    // the trough
    let (x, z) = ([c.x[0] + 0.3, c.x[1] - 0.3], [c.z[0] + 0.15, zf]);
    for (a, b) in [(x, [z[0], z[0] + 0.28]), ([x[0], x[0] + 0.28], [z[0] + 0.28, z[1]]), ([x[1] - 0.28, x[1]], [z[0] + 0.28, z[1]])] {
        cuboid(k, a, [-c.s.plinth.max(0.3), 0.62], b, &stone);
    }
    floor(k, [x[0] + 0.28, x[1] - 0.28], [z[0] + 0.28, z[1]], 0.48, &Mat::new(M_PAINT, [0.08, 0.2, 0.2]));
}
