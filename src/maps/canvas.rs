//! A small software rasteriser for maps: anti-aliased lines and circles, filled polygons,
//! bitmap text with a halo, and the paper and print effects the map styles use.

pub type Rgb = [f32; 3];

pub struct Canvas {
    pub w: u32,
    pub h: u32,
    pub px: Vec<Rgb>,
}

pub fn hash2(x: i32, y: i32, s: u32) -> f32 {
    let mut h = (x as u32).wrapping_mul(0x8da6_b343) ^ (y as u32).wrapping_mul(0xd816_3841) ^ s.wrapping_mul(0xcb1a_b31f);
    h ^= h >> 13;
    h = h.wrapping_mul(0x5bd1_e995);
    h ^= h >> 15;
    (h & 0xffff) as f32 / 65535.0
}

/// Smooth value noise 0..1.
pub fn vnoise(x: f32, y: f32, s: u32) -> f32 {
    let (xi, yi) = (x.floor() as i32, y.floor() as i32);
    let (fx, fy) = (x - xi as f32, y - yi as f32);
    let (ux, uy) = (fx * fx * (3.0 - 2.0 * fx), fy * fy * (3.0 - 2.0 * fy));
    let a = hash2(xi, yi, s);
    let b = hash2(xi + 1, yi, s);
    let c = hash2(xi, yi + 1, s);
    let d = hash2(xi + 1, yi + 1, s);
    a + (b - a) * ux + (c - a) * uy + (a - b - c + d) * ux * uy
}

pub fn fbm(x: f32, y: f32, oct: u32, s: u32) -> f32 {
    let (mut v, mut a, mut f, mut n) = (0.0, 0.5, 1.0, 0.0);
    for o in 0..oct {
        v += vnoise(x * f, y * f, s + o * 31) * a;
        n += a;
        a *= 0.5;
        f *= 2.03;
    }
    v / n
}

pub fn mix(a: Rgb, b: Rgb, t: f32) -> Rgb {
    [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t, a[2] + (b[2] - a[2]) * t]
}

pub fn mul(a: Rgb, k: f32) -> Rgb {
    [a[0] * k, a[1] * k, a[2] * k]
}

impl Canvas {
    pub fn new(w: u32, h: u32, bg: Rgb) -> Canvas {
        Canvas { w, h, px: vec![bg; (w * h) as usize] }
    }

    #[inline]
    pub fn blend(&mut self, x: i32, y: i32, c: Rgb, a: f32) {
        if x < 0 || y < 0 || x >= self.w as i32 || y >= self.h as i32 || a <= 0.0 {
            return;
        }
        let i = (y as u32 * self.w + x as u32) as usize;
        self.px[i] = mix(self.px[i], c, a.min(1.0));
    }

    pub fn get(&self, x: i32, y: i32) -> Rgb {
        let x = x.clamp(0, self.w as i32 - 1);
        let y = y.clamp(0, self.h as i32 - 1);
        self.px[(y as u32 * self.w + x as u32) as usize]
    }

    /// Anti-aliased thick segment with round caps.
    pub fn line(&mut self, a: [f32; 2], b: [f32; 2], width: f32, c: Rgb, alpha: f32) {
        let r = width * 0.5;
        let (x0, x1) = ((a[0].min(b[0]) - r - 1.0).floor() as i32, (a[0].max(b[0]) + r + 1.0).ceil() as i32);
        let (y0, y1) = ((a[1].min(b[1]) - r - 1.0).floor() as i32, (a[1].max(b[1]) + r + 1.0).ceil() as i32);
        let (x0, x1, y0, y1) = (x0.max(0), x1.min(self.w as i32 - 1), y0.max(0), y1.min(self.h as i32 - 1));
        if x0 > x1 || y0 > y1 {
            return;
        }
        let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
        let l2 = (dx * dx + dy * dy).max(1e-6);
        for y in y0..=y1 {
            for x in x0..=x1 {
                let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
                let t = (((px - a[0]) * dx + (py - a[1]) * dy) / l2).clamp(0.0, 1.0);
                let (qx, qy) = (a[0] + dx * t - px, a[1] + dy * t - py);
                let d = (qx * qx + qy * qy).sqrt();
                let cov = (r - d + 0.5).clamp(0.0, 1.0);
                if cov > 0.0 {
                    // blend with max coverage per pixel would be nicer; plain alpha is fine for maps
                    self.blend(x, y, c, cov * alpha);
                }
            }
        }
    }

    /// Polyline, optionally dashed ([on, off] in pixels) and hand-drawn (wobble in pixels).
    pub fn polyline(&mut self, pts: &[[f32; 2]], width: f32, c: Rgb, alpha: f32, dash: Option<[f32; 2]>, wobble: f32, seed: u32) {
        if pts.len() < 2 {
            return;
        }
        // resample so wobble and dashes work on long segments
        let mut res: Vec<[f32; 2]> = vec![pts[0]];
        for w in pts.windows(2) {
            let (dx, dy) = (w[1][0] - w[0][0], w[1][1] - w[0][1]);
            let l = (dx * dx + dy * dy).sqrt();
            let n = if wobble > 0.0 || dash.is_some() { (l / 3.0).ceil().max(1.0) as usize } else { 1 };
            for k in 1..=n {
                let t = k as f32 / n as f32;
                res.push([w[0][0] + dx * t, w[0][1] + dy * t]);
            }
        }
        if wobble > 0.0 {
            let mut along = 0.0;
            let mut prev = res[0];
            for p in res.iter_mut() {
                along += ((p[0] - prev[0]).powi(2) + (p[1] - prev[1]).powi(2)).sqrt();
                prev = *p;
                p[0] += (vnoise(along * 0.06, 0.5, seed) - 0.5) * 2.0 * wobble;
                p[1] += (vnoise(along * 0.06, 7.5, seed) - 0.5) * 2.0 * wobble;
            }
        }
        let mut along = 0.0;
        for w in res.windows(2) {
            let l = ((w[1][0] - w[0][0]).powi(2) + (w[1][1] - w[0][1]).powi(2)).sqrt();
            let on = match dash {
                Some([a, b]) => (along + l * 0.5) % (a + b) < a,
                None => true,
            };
            if on {
                self.line(w[0], w[1], width, c, alpha);
            }
            along += l;
        }
    }

    pub fn circle(&mut self, c: [f32; 2], r: f32, fill: Rgb, alpha: f32) {
        let (x0, x1) = ((c[0] - r - 1.0) as i32, (c[0] + r + 1.0) as i32 + 1);
        let (y0, y1) = ((c[1] - r - 1.0) as i32, (c[1] + r + 1.0) as i32 + 1);
        for y in y0.max(0)..y1.min(self.h as i32) {
            for x in x0.max(0)..x1.min(self.w as i32) {
                let d = ((x as f32 + 0.5 - c[0]).powi(2) + (y as f32 + 0.5 - c[1]).powi(2)).sqrt();
                let cov = (r - d + 0.5).clamp(0.0, 1.0);
                self.blend(x, y, fill, cov * alpha);
            }
        }
    }

    pub fn ring(&mut self, c: [f32; 2], r: f32, width: f32, col: Rgb, alpha: f32) {
        let n = ((r * 0.8) as usize).clamp(16, 720);
        let pts: Vec<[f32; 2]> = (0..=n).map(|k| {
            let a = k as f32 / n as f32 * std::f32::consts::TAU;
            [c[0] + a.cos() * r, c[1] + a.sin() * r]
        }).collect();
        self.polyline(&pts, width, col, alpha, None, 0.0, 0);
    }

    /// Radial glow (stars, the player's position).
    pub fn glow(&mut self, c: [f32; 2], r: f32, col: Rgb, strength: f32) {
        let (x0, x1) = ((c[0] - r) as i32, (c[0] + r) as i32 + 1);
        let (y0, y1) = ((c[1] - r) as i32, (c[1] + r) as i32 + 1);
        for y in y0.max(0)..y1.min(self.h as i32) {
            for x in x0.max(0)..x1.min(self.w as i32) {
                let d = ((x as f32 + 0.5 - c[0]).powi(2) + (y as f32 + 0.5 - c[1]).powi(2)).sqrt() / r;
                if d < 1.0 {
                    let a = (1.0 - d).powi(2) * strength;
                    let i = (y as u32 * self.w + x as u32) as usize;
                    let p = self.px[i];
                    self.px[i] = [p[0] + col[0] * a, p[1] + col[1] * a, p[2] + col[2] * a];
                }
            }
        }
    }

    /// Even-odd fill of a polygon (pixel centres).
    pub fn polygon(&mut self, pts: &[[f32; 2]], fill: Rgb, alpha: f32) {
        if pts.len() < 3 {
            return;
        }
        let y0 = pts.iter().map(|p| p[1]).fold(f32::MAX, f32::min).floor().max(0.0) as i32;
        let y1 = pts.iter().map(|p| p[1]).fold(f32::MIN, f32::max).ceil().min(self.h as f32 - 1.0) as i32;
        let mut xs = vec![];
        for y in y0..=y1 {
            let py = y as f32 + 0.5;
            xs.clear();
            let n = pts.len();
            for i in 0..n {
                let (a, b) = (pts[i], pts[(i + 1) % n]);
                if (a[1] > py) != (b[1] > py) {
                    xs.push(a[0] + (py - a[1]) / (b[1] - a[1]) * (b[0] - a[0]));
                }
            }
            xs.sort_by(|a, b| a.total_cmp(b));
            for pair in xs.chunks(2) {
                if pair.len() == 2 {
                    for x in (pair[0] - 0.5).ceil() as i32..=(pair[1] - 0.5).floor() as i32 {
                        self.blend(x, y, fill, alpha);
                    }
                }
            }
        }
    }

    pub fn rect(&mut self, x0: f32, y0: f32, x1: f32, y1: f32, fill: Rgb, alpha: f32) {
        self.polygon(&[[x0, y0], [x1, y0], [x1, y1], [x0, y1]], fill, alpha);
    }

    pub fn rect_outline(&mut self, x0: f32, y0: f32, x1: f32, y1: f32, w: f32, c: Rgb, alpha: f32) {
        self.polyline(&[[x0, y0], [x1, y0], [x1, y1], [x0, y1], [x0, y0]], w, c, alpha, None, 0.0, 0);
    }

    pub fn text_width(s: &str, scale: f32) -> f32 {
        s.chars().count() as f32 * 8.0 * scale
    }

    /// Bitmap text (8x8 font scaled), with an optional halo for legibility.
    pub fn text(&mut self, x: f32, y: f32, s: &str, scale: f32, c: Rgb, halo: Option<Rgb>) {
        use font8x8::UnicodeFonts;
        let scale = scale.max(0.5);
        let draw = |cv: &mut Canvas, ox: f32, oy: f32, col: Rgb, a: f32| {
            for (i, ch) in s.chars().enumerate() {
                let g = font8x8::BASIC_FONTS.get(ch).unwrap_or([0; 8]);
                let gx = ox + i as f32 * 8.0 * scale;
                for (row, bits) in g.iter().enumerate() {
                    for col_i in 0..8 {
                        if bits & (1 << col_i) != 0 {
                            let (px0, py0) = (gx + col_i as f32 * scale, oy + row as f32 * scale);
                            let (px1, py1) = (px0 + scale, py0 + scale);
                            for yy in py0.floor() as i32..py1.ceil() as i32 {
                                for xx in px0.floor() as i32..px1.ceil() as i32 {
                                    let cx = ((xx as f32 + 1.0).min(px1) - (xx as f32).max(px0)).max(0.0);
                                    let cy = ((yy as f32 + 1.0).min(py1) - (yy as f32).max(py0)).max(0.0);
                                    cv.blend(xx, yy, col, cx * cy * a);
                                }
                            }
                        }
                    }
                }
            }
        };
        if let Some(hc) = halo {
            let o = scale.max(1.0);
            for (dx, dy) in [(-o, 0.0), (o, 0.0), (0.0, -o), (0.0, o), (-o, -o), (o, o), (-o, o), (o, -o)] {
                draw(self, x + dx, y + dy, hc, 0.85);
            }
        }
        draw(self, x, y, c, 1.0);
    }

    pub fn text_centered(&mut self, cx: f32, cy: f32, s: &str, scale: f32, c: Rgb, halo: Option<Rgb>) {
        self.text(cx - Self::text_width(s, scale) * 0.5, cy - 4.0 * scale, s, scale, c, halo);
    }

    pub fn to_image(&self) -> image::RgbaImage {
        let mut img = image::RgbaImage::new(self.w, self.h);
        for (i, p) in img.pixels_mut().enumerate() {
            let c = self.px[i];
            *p = image::Rgba([(c[0].clamp(0.0, 1.0) * 255.0 + 0.5) as u8, (c[1].clamp(0.0, 1.0) * 255.0 + 0.5) as u8, (c[2].clamp(0.0, 1.0) * 255.0 + 0.5) as u8, 255]);
        }
        img
    }
}

pub fn parse_color(v: &str) -> Result<Rgb, String> {
    let s = v.trim().trim_start_matches('#');
    let named = match s.to_lowercase().as_str() {
        "white" => Some("ffffff"),
        "black" => Some("000000"),
        "red" => Some("e03a3a"),
        "green" => Some("3aa856"),
        "blue" => Some("2f6fe0"),
        "yellow" => Some("f2c92b"),
        "orange" => Some("f08a24"),
        "purple" => Some("8a4fd8"),
        "gold" => Some("d4a62a"),
        "gray" | "grey" => Some("8a8a8a"),
        "cyan" => Some("3ad8e8"),
        "brown" => Some("7a4e2a"),
        _ => None,
    };
    let s = named.unwrap_or(s);
    if s.len() != 6 || !s.chars().all(|c| c.is_ascii_hexdigit()) {
        return Err(format!("'{v}' is not a colour (use #rrggbb or a name such as red, gold, blue)"));
    }
    let n = u32::from_str_radix(s, 16).unwrap();
    Ok([((n >> 16) & 255) as f32 / 255.0, ((n >> 8) & 255) as f32 / 255.0, (n & 255) as f32 / 255.0])
}

pub fn hex(c: Rgb) -> String {
    format!("#{:02x}{:02x}{:02x}", (c[0].clamp(0.0, 1.0) * 255.0) as u8, (c[1].clamp(0.0, 1.0) * 255.0) as u8, (c[2].clamp(0.0, 1.0) * 255.0) as u8)
}
