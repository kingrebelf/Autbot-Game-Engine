//! The people at the wheel of traffic cars. Two dozen of the character generator's crowd bodies are posed once in its
//! `drive` clip and frozen into meshes that all cars share: behind the glass, a few metres off, nobody sees that they
//! hold still, and they cost one instance each instead of a skeleton.

use super::coach::Coach;
use super::{citybus, fitout, look, skin, vintage, KINDS};
use crate::renderer::{EntGpu, EntityDraw, MeshRange, Renderer};
use crate::treegen::Mesh;
use glam::{Mat4, Vec3};
use std::sync::{Arc, Mutex, OnceLock};

/// How many different ones there are.
pub const PEOPLE: usize = 24;
/// From the hips to the top of the hair at most, metres.
const TALLEST: f32 = 0.79;

enum Seat {
    Empty,
    Making,
    Ready(Arc<Mesh>),
    /// on the graphics card, or it could not be made
    Done,
}

fn seats() -> &'static Mutex<Vec<Seat>> {
    static S: OnceLock<Mutex<Vec<Seat>>> = OnceLock::new();
    S.get_or_init(|| Mutex::new((0..PEOPLE).map(|_| Seat::Empty).collect()))
}

/// Who they are.
pub fn person(who: usize) -> crate::charstudio::Look {
    // (every one of them another mix of sex, age and skin: the bodies come in three ages of adults and six skins)
    let (female, pair) = (who % 2 == 1, who / 2);
    let age = [24.0, 45.0, 68.0][pair % 3];
    let skin = ((pair * 5 + pair / 6 + who % 2 * 2) % 6) as f32 / 6.0 + 0.08;
    crate::charstudio::resident_look(female, age, skin, who as u32 * 7919 + 3, "", "middle", false, false)
}

/// Someone sitting at a wheel, in the car frame (right, up, back) with the hips at the origin.
pub fn sitting(who: usize) -> Result<Mesh, String> {
    let (_, m) = crate::charstudio::body_of(&person(who))?;
    let clip = m.clip("drive").ok_or("the body has no drive clip")?;
    let pose = m.pose(Some(clip), 0.0);
    let hips = m.names.iter().position(|n| n.eq_ignore_ascii_case("pelvis")).map(|n| m.skeleton().world(&pose)[n].t).ok_or("the body has no pelvis")?;
    let mut out = Mesh { vertices: vec![], indices: m.rest.indices.clone() };
    m.skin(&pose, &mut out.vertices);
    for v in &mut out.vertices {
        // (made looking along +z; a car looks along -z)
        let p = Vec3::from(v.pos) - hips;
        // (the clip sits on a chair; a car's floor is higher, and the shins hide behind the doors: drawn up)
        let y = if p.y < -0.12 { -0.12 + (p.y + 0.12) * 0.45 } else { p.y };
        // (and they sit up straight on that chair: a car's backrest leans, so the shoulders go back and down with it, the
        // head stays upright, and the hands stay at the wheel)
        let (up, held) = (y.clamp(0.0, 0.52), ((0.42 - p.z) / 0.30).clamp(0.0, 1.0));
        let back = 0.16 * up * held * held * (3.0 - 2.0 * held);
        v.pos = [-p.x, y - 0.35 * back, back - p.z];
        let n = crate::anim::unpack_snorm(v.normal);
        v.normal = crate::treegen::pack_snorm(Vec3::new(-n.x, n.y, -n.z));
    }
    // (the crowd may drop the body this one was made of)
    crate::pbr::lib().keep(&out.vertices);
    // (whoever has hair that stands up would put it above the side window)
    let top = out.vertices.iter().map(|v| v.pos[1]).fold(0.0, f32::max);
    if top > TALLEST {
        out.vertices.iter_mut().for_each(|v| v.pos = v.pos.map(|x| x * TALLEST / top));
    }
    Ok(out)
}

static HIPS: OnceLock<Vec<Vec3>> = OnceLock::new();

/// Where the driver's hips are in a kind of car (the car frame). The first call takes 15 to 90 ms.
pub fn hips(kind: usize) -> Vec3 {
    HIPS.get_or_init(|| {
        KINDS
            .iter()
            .map(|k| {
                let (l, s) = look(k);
                let (x, front, hip) = if matches!(*k, "bus" | "omnibus") {
                    citybus::seat(&l)
                } else if matches!(*k, "vintage" | "delivery") {
                    vintage::seat(&l)
                } else {
                    let c = Coach::new(l, k, s.wheel_r, skin::COARSE[3]);
                    let r = fitout::room(&c);
                    (fitout::steering(&c).x, r.front, r.hip)
                };
                // (the joint of the hip is a hand's breadth over the cushion and before the backrest)
                Vec3::new(-x as f32, hip as f32 + 0.07, front as f32 - 0.02)
            })
            .collect()
    })[kind]
}

/// The meshes that are ready, looked up once a frame; one more is asked for as long as some are missing.
pub struct People(Vec<MeshRange>);

fn name(who: usize) -> String {
    format!("car:driver:{who}")
}

/// Make everyone here and now, on every core (for a picture).
pub fn finish(r: &mut Renderer) {
    use rayon::prelude::*;
    hips(0);
    let missing: Vec<usize> = (0..PEOPLE).filter(|&i| !r.ent_meshes.contains_key(&name(i))).collect();
    let made: Vec<_> = missing.into_par_iter().map(|i| (i, sitting(i))).collect();
    for (i, m) in made {
        // (one that cannot be made is not tried again)
        seats().lock().unwrap_or_else(|p| p.into_inner())[i] = Seat::Done;
        match m {
            Ok(m) => _ = r.add_entity_mesh(&name(i), &m),
            Err(e) => log::warn!("a driver could not be made: {e}"),
        }
    }
}

impl People {
    pub fn now(r: &mut Renderer) -> People {
        super::warm_up();
        let mut have: Vec<MeshRange> = (0..PEOPLE).filter_map(|i| r.ent_meshes.get(&name(i)).copied()).collect();
        if have.len() < PEOPLE {
            let mut s = seats().lock().unwrap_or_else(|p| p.into_inner());
            let ready = s.iter().position(|x| matches!(x, Seat::Ready(_)));
            if let Some(i) = ready && let Seat::Ready(m) = &s[i] && let Some(m) = r.post_entity_mesh(&name(i), m) {
                if have.len() < PEOPLE && !have.iter().any(|h| h.first_index == m.first_index) {
                    have.push(m);
                }
                s[i] = Seat::Done;
            }
            if !s.iter().any(|x| matches!(x, Seat::Making)) {
                if let Some(i) = s.iter().position(|x| matches!(x, Seat::Empty)) {
                    s[i] = Seat::Making;
                    crate::robust::later("driver", move || {
                        let made = sitting(i).map_err(|e| log::warn!("a driver could not be made: {e}"));
                        seats().lock().unwrap_or_else(|p| p.into_inner())[i] = made.map_or(Seat::Done, |m| Seat::Ready(Arc::new(m)));
                    });
                }
            }
        }
        People(have)
    }

    /// The driver of car `id` (None until it is known where they sit); `model`: the car's own frame.
    pub fn draw(&self, kind: usize, id: u64, model: Mat4) -> Option<EntityDraw> {
        let h = id.wrapping_mul(0x9e37_79b9_7f4a_7c15) >> 40;
        let mesh = *self.0.get(h as usize % self.0.len().max(1))?;
        // (people differ in height, and sit closer to or further from the wheel)
        let size = 0.96 + 0.06 * ((h >> 8) & 15) as f32 / 15.0;
        let m = model * Mat4::from_translation(*HIPS.get()?.get(kind)?) * Mat4::from_scale(Vec3::splat(size));
        Some(EntityDraw { mesh, gpu: EntGpu { model: m.to_cols_array_2d(), color: [1.0; 4], params: [0.0, 1.0, 0.0, 0.0], shade: [0.0; 4] } })
    }
}
