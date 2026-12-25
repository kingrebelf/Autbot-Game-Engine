// The shapes of the built-in cars (their modules are copied by sync.sh) without their physics.
pub mod coach;
pub mod fitout;
pub mod look;
pub mod piece;
pub mod rims;
pub mod sheet;
pub mod standing;

#[derive(Clone, Copy, Debug)]
pub struct Spec { pub length: f64, pub width: f64, pub body_h: f64, pub cabin_h: f64, pub mass: f64, pub wheelbase: f64, pub track: f64, pub wheel_r: f64, pub torque: f64 }
pub fn spec(kind: &str) -> Option<Spec> {
    Some(match kind {
        "van" => Spec { length: 5.0, width: 1.95, body_h: 1.05, cabin_h: 0.75, mass: 2000.0, wheelbase: 3.1, track: 1.68, wheel_r: 0.33, torque: 320.0 },
        _ => Spec { length: 4.5, width: 1.8, body_h: 0.75, cabin_h: 0.5, mass: 1300.0, wheelbase: 2.7, track: 1.55, wheel_r: 0.31, torque: 220.0 },
    })
}
