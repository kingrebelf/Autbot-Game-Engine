//! A built-in car that only stands there: its parts in one piece, for the builders of rooms and yards.

use super::coach::Coach;
use super::look::Look;
use super::piece::*;
use super::{fitout, rims, spec};
use glam::DVec3;

/// The car of a kind (metres, +x left, +y back, +z up) and what it is cut from, `coarse` times as wide in its grid.
pub(crate) fn car(kind: &str, coarse: f64) -> Option<(Coach, Piece)> {
    let s = spec(kind)?;
    let l = Look::of(kind, &s);
    let c = Coach::new(l, kind, s.wheel_r, coarse);
    let mut p = Piece::default();
    let half = c.body("", "", "", "").into_iter().chain([c.cabin(&[])]).chain(c.lamps("")).chain(c.glass(&[], CLEAR, -0.006));
    for q in half {
        p.add(&q);
        p.add(&q.mirrored("", |m| m));
    }
    p.add(&fitout::cabin(&c, &[]));
    p.add(&fitout::car_wheel(&c, &[]));
    for x in [-1.0, 1.0] {
        for y in [l.axle_f, l.axle_r] {
            rims::wheel(&mut p, DVec3::new(x * s.track * 0.5, y, s.wheel_r), DVec3::X * x, s.wheel_r, s.wheel_r * 0.70, l.tyre * 0.5, rims::Style::of(kind), coarse * 1.5);
        }
    }
    Some((c, p))
}
