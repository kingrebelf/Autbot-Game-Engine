//! The shape of a built-in car in numbers.

use super::Spec;

/// The car's shape in numbers, in BeamNG's vehicle frame (+X left, +Y back, +Z up, ground at 0): what the frame and
/// the skin are both built to.
#[derive(Clone, Copy, Debug)]
pub struct Look {
    pub hl: f64,
    pub hw: f64,
    /// how square the outline is seen from above: (along, across)
    pub corner: (f64, f64),
    /// underside, bonnet's leading edge, the waistline under the windows, the tail's top edge, the roof
    pub floor: f64,
    pub nose: f64,
    pub belt: f64,
    pub deck: f64,
    pub top: f64,
    /// foot of the windscreen, end of the cabin's cage, foot of the rear window
    pub cowl: f64,
    pub back: f64,
    pub tail: f64,
    /// the roof's front and rear edge, and how much narrower it is than the waist (each side)
    pub roof_f: f64,
    pub roof_r: f64,
    pub tumble: f64,
    pub axle_f: f64,
    pub axle_r: f64,
    /// the bonnet's half width as a share of the car's
    pub hood_edge: f64,
    pub tyre: f64,
}

impl Look {
    pub fn of(kind: &str, s: &Spec) -> Look {
        let floor = s.wheel_r * 0.75;
        let belt = floor + s.body_h;
        let l = Look {
            hl: s.length * 0.5,
            hw: s.width * 0.5,
            corner: (10.0, 3.0),
            floor,
            nose: belt - 0.24,
            belt,
            deck: belt + 0.02,
            top: belt + s.cabin_h,
            cowl: -0.78,
            back: 1.12,
            tail: 1.62,
            roof_f: 0.0,
            roof_r: 0.92,
            tumble: 0.17,
            axle_f: -s.wheelbase * 0.5,
            axle_r: s.wheelbase * 0.5,
            hood_edge: 0.84,
            tyre: 0.205,
        };
        match kind {
            "hatch" => Look { corner: (14.0, 3.2), nose: belt - 0.2, cowl: -0.76, back: 1.25, tail: 1.8, roof_f: -0.08, roof_r: 1.42, tumble: 0.15, tyre: 0.185, ..l },
            "estate" => Look { corner: (13.0, 3.1), cowl: -0.8, back: 1.55, tail: 2.14, roof_f: -0.04, roof_r: 1.86, tumble: 0.16, ..l },
            "suv" => Look { corner: (14.0, 3.3), nose: belt - 0.19, cowl: -0.8, back: 1.5, tail: 2.08, roof_f: -0.04, roof_r: 1.76, tumble: 0.155, tyre: 0.235, ..l },
            "pickup" => Look { corner: (18.0, 3.6), nose: belt - 0.13, deck: belt + 0.03, cowl: -1.08, back: 0.86, tail: 0.96, roof_f: -0.36, roof_r: 0.74, tumble: 0.15, hood_edge: 0.85, tyre: 0.255, ..l },
            // (its bumpers stand off the body)
            "classic" => Look { hl: l.hl - 0.085, corner: (11.0, 3.6), nose: belt - 0.12, deck: belt - 0.03, cowl: -0.74, back: 1.05, tail: 1.42, roof_f: -0.16, roof_r: 0.98, tumble: 0.18, hood_edge: 0.8, tyre: 0.165, ..l },
            "vintage" | "delivery" => Look { hl: l.hl - 0.075, corner: (9.0, 3.4), nose: belt - 0.10, deck: belt - 0.05, cowl: -0.62, back: 1.05, tail: 1.24, roof_f: -0.30, roof_r: 1.1, tumble: 0.20, hood_edge: 0.45, tyre: 0.115, ..l },
            "van" => Look { corner: (16.0, 4.0), nose: belt - 0.3, cowl: -1.62, back: 1.8, tail: 2.32, roof_f: -0.92, roof_r: 2.24, tumble: 0.14, hood_edge: 0.82, tyre: 0.215, ..l },
            "bus" | "omnibus" => Look { corner: (22.0, 5.0), nose: belt - 0.26, cowl: -2.72, back: 2.9, tail: 3.5, roof_f: -1.95, roof_r: 3.44, tumble: 0.13, hood_edge: 0.82, tyre: 0.235, ..l },
            _ => l,
        }
    }
    /// Half the car's width at `y`, seen from above.
    pub fn half_width(&self, y: f64) -> f64 {
        self.hw * (1.0 - (y / self.hl).abs().min(1.0).powf(self.corner.0)).max(0.0).powf(1.0 / self.corner.1)
    }
    /// Where the front (`end` -1) or rear (1) face is, `x` from the middle.
    pub fn end_y(&self, x: f64, end: f64) -> f64 {
        end * self.hl * (1.0 - (x / self.hw).abs().min(1.0).powf(self.corner.1)).max(0.0).powf(1.0 / self.corner.0)
    }
    /// Height of the body's shoulder: the bonnet's edge, the waistline, the boot.
    pub fn shoulder(&self, y: f64) -> f64 {
        if y < self.cowl {
            let t = ((y + self.hl) / (self.cowl + self.hl)).clamp(0.0, 1.0);
            self.nose + (self.belt - self.nose) * (t * std::f64::consts::FRAC_PI_2).sin().powf(0.85)
        } else {
            let t = ((y - self.cowl) / (self.hl - self.cowl)).clamp(0.0, 1.0);
            self.belt + (self.deck - self.belt) * t + 0.02 * (t * std::f64::consts::PI).sin()
        }
    }
}
