//! Finger nails: MakeHuman's hands have them modelled, plates with a groove round them, but the photographed skin is too
//! coarse there to show them. Their faces get a surface of their own: horn over a pink bed.

use super::{Mat, Piece, pack, profile, rig::sstep};

/// The plates' faces among the body's (first and last of each run), found by tools/human/nails.py.
#[rustfmt::skip]
const FACES: &[(u32, u32)] = &[
    (3240, 3240), (3466, 3466), (3470, 3471), (3474, 3474), (3476, 3479), (3482, 3493), (3834, 3835), (3838,
    3840), (3843, 3847), (3854, 3865), (3984, 3984), (4206, 4207), (4210, 4212), (4214, 4223), (4226, 4237),
    (4320, 4321), (4328, 4331), (4348, 4349), (4356, 4356), (4578, 4589), (4591, 4593), (4595, 4609), (4652,
    4652), (4655, 4655), (4671, 4671), (4686, 4687), (4818, 4819), (4825, 4825), (4827, 4827), (4830, 4841),
    (4888, 4888), (4928, 4933), (5002, 5003), (5006, 5009), (5041, 5041), (5078, 5079), (5081, 5085), (5116,
    5117), (5154, 5161), (5231, 5237), (5306, 5313), (5382, 5385), (5388, 5388), (5458, 5460), (5462, 5465),
    (16479, 16479), (16705, 16705), (16708, 16709), (16713, 16717), (16720, 16731), (17072, 17073), (17076,
    17077), (17079, 17080), (17082, 17085), (17092, 17103), (17223, 17223), (17444, 17445), (17448, 17449),
    (17451, 17461), (17464, 17475), (17558, 17559), (17566, 17569), (17586, 17587), (17595, 17595), (17816,
    17828), (17830, 17832), (17834, 17847), (17891, 17892), (17908, 17908), (17924, 17925), (18056, 18057),
    (18062, 18062), (18064, 18064), (18068, 18079), (18127, 18127), (18166, 18171), (18240, 18241), (18244,
    18247), (18278, 18278), (18316, 18318), (18320, 18323), (18354, 18355), (18392, 18399), (18468, 18468),
    (18470, 18475), (18544, 18551), (18620, 18623), (18627, 18627), (18696, 18697), (18699, 18703),
];

/// Whether a face of the packed body is a nail's.
fn is_nail(face: u32) -> bool {
    let i = FACES.partition_point(|r| r.1 < face);
    FACES.get(i).is_some_and(|r| r.0 <= face)
}

/// Take the nails out of the skin (whose faces are still a part of the packed body's, `of` each one's number there).
pub fn part(r: &profile::Resolved, skin: &mut Piece, of: &[u32]) -> Option<Piece> {
    let (plates, rest): (Vec<_>, Vec<_>) = skin.tris.iter().zip(of).partition(|(_, f)| is_nail(**f));
    if plates.is_empty() {
        return None;
    }
    let mut p = Piece { name: "nails".into(), mat: Mat::Nail, tex: String::new(), nor: String::new(), occl: vec![], ..skin.clone() };
    p.tris = plates.iter().map(|x| *x.0).collect();
    skin.tris = rest.iter().map(|x| *x.0).collect();
    p.compact();
    // the bed shines through: pinker and paler than the skin, by less the darker the skin is; yellower with age
    let c = super::scalp_colour(r);
    let old = sstep(50.0, 85.0, r.age);
    let bed = [0.56, 0.33 + 0.02 * old, 0.27 - 0.05 * old];
    p.tint = [0, 1, 2].map(|i| c[i] * 1.06 + (bed[i] - c[i]) * 0.38);
    Some(p)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ten_nails_lie_at_the_fingers_ends() {
        let p = pack::pack();
        for (s, side) in [("l", 1.0f32), ("r", -1.0)] {
            for f in ["thumb", "index", "middle", "ring", "pinky"] {
                let (a, b) = (p.joint(&format!("{f}_02_{s}"), &p.base), p.joint(&format!("{f}_03_{s}"), &p.base));
                let along = (b - a).normalize();
                let n = (0..p.body_tri.len() as u32)
                    .filter(|&k| is_nail(k))
                    .map(|k| p.body_tri[k as usize].iter().map(|&i| p.base[p.body_v[i as usize] as usize]).sum::<glam::Vec3>() / 3.0)
                    // (decimetres: beyond the last joint and close about the finger's axis)
                    .filter(|q| q.x * side > 0.0 && (*q - b).dot(along) > 0.05 && ((*q - b) - along * (*q - b).dot(along)).length() < 0.12)
                    .count();
                assert!((10..60).contains(&n), "{f}_{s}: {n} faces");
            }
        }
    }
}
