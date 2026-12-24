//! The large animals: thirteen kinds, each sculpted from its own measurements.
//!
//! A kind is a `Plan`: the lines of its trunk, neck and head as stacks of sections, the joints of its legs where
//! the bones of the real animal have theirs, and what its head and tail carry. `sculpt` builds muscles, tendons and
//! hollows over that as a signed distance field with smooth blends, meshes it with surface nets, takes out the
//! triangles it does not need for four levels of detail, and gives every vertex two bones, a coat colour and the
//! length of its hair. The nearest level also carries shells of fur (drawn as strands in veg.wgsl).
//!
//! `rig` hands the joints and the numbers of the kind's gaits to the vertex shader, which poses the skeleton afresh
//! each frame (veg.wgsl bz_pose): nothing about an animal is simulated on the CPU.
//!
//! Lengths in a plan are in withers heights (1 = the animal's height at the shoulder), +Z forward, +X to its left,
//! the ground at y 0. The meshes are in metres for an instance of scale 1.

use crate::charstudio::human::sdf::{self, Shape};
use crate::treegen::{Mesh, MAT_BEAST};
use glam::{Vec2, Vec3};
use rayon::prelude::*;
use std::collections::HashMap;

/// How many kinds there are (fauna.rs: the census code is 8 + the kind, 0 is the deer).
pub const KINDS: usize = 13;
pub const NAMES: [&str; KINDS] = ["deer", "antelope", "bison", "elk", "small_deer", "zebra", "wildebeest", "wild_ass", "musk_ox", "caribou", "mountain_goat", "wolf", "big_cat"];
const ANTELOPE: usize = 1;
const BISON: usize = 2;
const ELK: usize = 3;
const SMALL_DEER: usize = 4;
const ZEBRA: usize = 5;
const GNU: usize = 6;
const ASS: usize = 7;
const MUSK_OX: usize = 8;
const CARIBOU: usize = 9;
const GOAT: usize = 10;
const WOLF: usize = 11;
const CAT: usize = 12;

/// Levels of detail, and the triangles of the body in each (horns and antlers come on top).
pub const LODS: usize = 4;
const TRIS: [usize; LODS] = [14000, 3200, 900, 260];
/// The fur shells of the nearest level: how many, and the triangles of each.
const SHELLS: u32 = 7;
const SHELL_TRIS: usize = 2600;

// The bones (veg.wgsl bz_bone): the trunk's two halves, neck, head, tail, ears, then four to a leg.
const B_PELVIS: u8 = 0;
const B_CHEST: u8 = 1;
const B_NECK1: u8 = 2;
const B_NECK2: u8 = 3;
const B_HEAD: u8 = 4;
const B_JAW: u8 = 5;
const B_TAIL1: u8 = 6;
const B_TAIL2: u8 = 7;
const B_EAR: u8 = 8; // + 1 on the right
const B_FORE: u8 = 10; // left fore: upper arm, forearm, cannon, foot; the right one + 4
const B_HIND: u8 = 18;
#[cfg(test)]
const BONES: u8 = 26;

/// What a piece of the surface is made of (veg.wgsl bz_material).
pub const R_HAIR: u32 = 0;
pub const R_HORN: u32 = 1;
pub const R_HOOF: u32 = 2;
pub const R_EYE: u32 = 3;
pub const R_NOSE: u32 = 4;
pub const R_ANTLER: u32 = 5;
pub const R_EAR: u32 = 6;

/// Which part of the animal it is on.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
pub enum Part {
    Trunk,
    Neck,
    Head,
    Tail,
    Fore,
    Hind,
    Ear,
    Mane,
}

/// The joints of the rig: rest positions, the left side of a pair (veg.wgsl bz_j).
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(usize)]
#[allow(clippy::enum_variant_names)]
enum J {
    Spine,
    Neck,
    NeckMid,
    Poll,
    Jaw,
    Tail,
    TailMid,
    Ear,
    Shoulder,
    Elbow,
    Carpus,
    ForeFetlock,
    ForeToe,
    Hip,
    Stifle,
    Hock,
    HindFetlock,
    HindToe,
    Muzzle,
}
const NJ: usize = 19;
/// vec4s of one kind's rig in the archetype buffer (a whole number of its 4-vec4 entries).
pub const RIG_VEC4: usize = 24;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Foot {
    Cloven,
    Hoof,
    Paw,
}

/// A section of a loft: how far along its axis, how far up and down from the axis, half its width.
type Sec = [f32; 4];

struct Plan {
    /// height at the withers, metres, and the instance scale it is placed at on average (fauna.rs `place`)
    height: f32,
    scale: f32,
    /// trunk: z, top line, bottom line, half width
    trunk: Vec<Sec>,
    /// neck: foot and poll as (z, y); sections along it (0 foot .. 1 poll)
    neck: [Vec2; 2],
    neck_s: Vec<Sec>,
    /// head: length, degrees it points below level, sections in head lengths
    head_len: f32,
    head_ang: f32,
    head_s: Vec<Sec>,
    /// eye: along, up, out, radius (head lengths)
    eye: [f32; 4],
    /// ear: length, width, degrees out from upright, degrees back
    ear: [f32; 4],
    /// legs: shoulder/hip, elbow/stifle, knee/hock, fetlock, toe as (z, y)
    fore: [Vec2; 5],
    hind: [Vec2; 5],
    /// how far out the legs stand (fore, hind)
    lx: [f32; 2],
    /// thickness of the lower legs, and of the muscles above them
    bone: f32,
    muscle: f32,
    foot: Foot,
    /// tail: length, thickness at the root, at the tip, degrees below level
    tail: [f32; 4],
}

const fn v2(z: f32, y: f32) -> Vec2 {
    Vec2::new(z, y)
}

fn deer_like() -> Plan {
    Plan {
        height: 0.95,
        scale: 0.78,
        trunk: vec![
            [-0.545, 0.79, 0.70, 0.030],
            [-0.52, 0.865, 0.63, 0.085],
            [-0.44, 0.955, 0.585, 0.128],
            [-0.32, 0.995, 0.565, 0.146],
            [-0.18, 0.985, 0.555, 0.150],
            [-0.02, 0.965, 0.530, 0.162],
            [0.14, 0.965, 0.505, 0.160],
            [0.28, 0.995, 0.495, 0.140],
            [0.38, 0.965, 0.520, 0.118],
            [0.47, 0.880, 0.590, 0.085],
            [0.52, 0.790, 0.670, 0.035],
        ],
        neck: [v2(0.34, 0.80), v2(0.70, 1.255)],
        neck_s: vec![[-0.15, 0.10, 0.12, 0.085], [0.0, 0.135, 0.165, 0.095], [0.25, 0.105, 0.125, 0.078], [0.55, 0.080, 0.090, 0.060], [0.85, 0.068, 0.072, 0.052], [1.05, 0.05, 0.05, 0.040]],
        head_len: 0.315,
        head_ang: 30.0,
        head_s: vec![
            [-0.06, 0.06, 0.02, 0.05],
            [0.02, 0.135, 0.12, 0.135],
            [0.14, 0.180, 0.20, 0.180],
            [0.30, 0.175, 0.25, 0.178],
            [0.46, 0.135, 0.215, 0.150],
            [0.64, 0.090, 0.150, 0.105],
            [0.80, 0.072, 0.122, 0.085],
            [0.93, 0.062, 0.112, 0.082],
            [1.00, 0.020, 0.065, 0.050],
        ],
        eye: [0.345, 0.055, 0.150, 0.052],
        ear: [0.175, 0.075, 52.0, 18.0],
        fore: [v2(0.455, 0.715), v2(0.300, 0.590), v2(0.315, 0.355), v2(0.300, 0.105), v2(0.345, 0.0)],
        hind: [v2(-0.365, 0.800), v2(-0.255, 0.600), v2(-0.480, 0.420), v2(-0.445, 0.120), v2(-0.395, 0.0)],
        lx: [0.088, 0.092],
        bone: 1.0,
        muscle: 1.0,
        foot: Foot::Cloven,
        tail: [0.20, 0.030, 0.016, 62.0],
    }
}

fn horse_like() -> Plan {
    Plan {
        height: 1.32,
        scale: 1.06,
        trunk: vec![
            [-0.56, 0.80, 0.70, 0.035],
            [-0.53, 0.880, 0.64, 0.110],
            [-0.44, 0.975, 0.575, 0.165],
            [-0.31, 1.010, 0.535, 0.190],
            [-0.16, 0.985, 0.500, 0.198],
            [0.00, 0.955, 0.475, 0.205],
            [0.16, 0.960, 0.460, 0.192],
            [0.29, 1.000, 0.465, 0.160],
            [0.40, 0.965, 0.505, 0.135],
            [0.49, 0.870, 0.585, 0.100],
            [0.54, 0.780, 0.670, 0.045],
        ],
        neck: [v2(0.34, 0.79), v2(0.735, 1.225)],
        neck_s: vec![[-0.15, 0.14, 0.14, 0.095], [0.0, 0.205, 0.205, 0.108], [0.25, 0.185, 0.160, 0.090], [0.55, 0.145, 0.118, 0.070], [0.85, 0.105, 0.090, 0.058], [1.06, 0.06, 0.06, 0.045]],
        head_len: 0.42,
        head_ang: 42.0,
        head_s: vec![
            [-0.05, 0.05, 0.03, 0.05],
            [0.03, 0.115, 0.14, 0.110],
            [0.14, 0.135, 0.245, 0.140],
            [0.30, 0.130, 0.285, 0.152],
            [0.46, 0.115, 0.235, 0.130],
            [0.64, 0.090, 0.165, 0.098],
            [0.80, 0.080, 0.140, 0.092],
            [0.92, 0.075, 0.135, 0.096],
            [1.00, 0.020, 0.080, 0.055],
        ],
        eye: [0.315, 0.060, 0.128, 0.040],
        ear: [0.165, 0.062, 18.0, 2.0],
        fore: [v2(0.475, 0.70), v2(0.300, 0.565), v2(0.320, 0.330), v2(0.310, 0.115), v2(0.370, 0.0)],
        hind: [v2(-0.360, 0.800), v2(-0.215, 0.560), v2(-0.485, 0.395), v2(-0.450, 0.125), v2(-0.395, 0.0)],
        lx: [0.105, 0.110],
        bone: 1.30,
        muscle: 1.25,
        foot: Foot::Hoof,
        tail: [0.30, 0.036, 0.026, 76.0],
    }
}

fn plan(kind: usize) -> Plan {
    match kind {
        ANTELOPE => {
            let d = deer_like();
            Plan {
                height: 0.80,
                scale: 0.82,
                trunk: vec![
                    [-0.52, 0.81, 0.72, 0.028],
                    [-0.495, 0.880, 0.655, 0.080],
                    [-0.42, 0.960, 0.610, 0.118],
                    [-0.30, 1.000, 0.590, 0.136],
                    [-0.16, 0.985, 0.570, 0.146],
                    [-0.01, 0.970, 0.550, 0.158],
                    [0.14, 0.970, 0.530, 0.154],
                    [0.27, 1.000, 0.525, 0.128],
                    [0.36, 0.965, 0.560, 0.104],
                    [0.44, 0.880, 0.620, 0.075],
                    [0.49, 0.800, 0.690, 0.030],
                ],
                neck: [v2(0.32, 0.82), v2(0.62, 1.29)],
                neck_s: vec![[-0.15, 0.08, 0.10, 0.075], [0.0, 0.115, 0.140, 0.082], [0.25, 0.082, 0.098, 0.064], [0.55, 0.062, 0.068, 0.049], [0.85, 0.055, 0.058, 0.044], [1.05, 0.04, 0.04, 0.036]],
                head_len: 0.29,
                head_ang: 34.0,
                eye: [0.37, 0.060, 0.150, 0.058],
                ear: [0.175, 0.055, 48.0, 26.0],
                fore: [v2(0.425, 0.725), v2(0.280, 0.600), v2(0.292, 0.365), v2(0.280, 0.105), v2(0.318, 0.0)],
                hind: [v2(-0.345, 0.815), v2(-0.235, 0.615), v2(-0.452, 0.435), v2(-0.422, 0.120), v2(-0.378, 0.0)],
                lx: [0.074, 0.080],
                bone: 0.82,
                muscle: 0.95,
                tail: [0.22, 0.020, 0.022, 70.0],
                ..d
            }
        }
        BISON => Plan {
            height: 1.72,
            scale: 1.22,
            trunk: vec![
                [-0.545, 0.62, 0.54, 0.035],
                [-0.52, 0.705, 0.475, 0.095],
                [-0.44, 0.775, 0.415, 0.140],
                [-0.32, 0.805, 0.375, 0.162],
                [-0.18, 0.830, 0.330, 0.180],
                [-0.04, 0.885, 0.295, 0.198],
                [0.10, 0.965, 0.270, 0.202],
                [0.22, 1.000, 0.260, 0.188],
                [0.33, 0.965, 0.275, 0.172],
                [0.43, 0.860, 0.320, 0.150],
                [0.52, 0.720, 0.400, 0.105],
                [0.57, 0.610, 0.480, 0.045],
            ],
            neck: [v2(0.36, 0.620), v2(0.640, 0.640)],
            neck_s: vec![[-0.3, 0.22, 0.20, 0.13], [0.0, 0.235, 0.225, 0.140], [0.4, 0.185, 0.190, 0.130], [0.8, 0.125, 0.140, 0.112], [1.1, 0.07, 0.08, 0.075]],
            head_len: 0.335,
            head_ang: 58.0,
            head_s: vec![
                [-0.08, 0.10, 0.06, 0.12],
                [0.04, 0.235, 0.22, 0.250],
                [0.18, 0.255, 0.31, 0.285],
                [0.36, 0.215, 0.32, 0.262],
                [0.54, 0.165, 0.265, 0.205],
                [0.72, 0.130, 0.205, 0.165],
                [0.88, 0.120, 0.180, 0.165],
                [0.97, 0.080, 0.145, 0.130],
                [1.00, 0.030, 0.090, 0.080],
            ],
            eye: [0.36, 0.050, 0.236, 0.036],
            ear: [0.085, 0.055, 88.0, 20.0],
            fore: [v2(0.430, 0.500), v2(0.285, 0.375), v2(0.300, 0.225), v2(0.290, 0.085), v2(0.330, 0.0)],
            hind: [v2(-0.350, 0.640), v2(-0.215, 0.440), v2(-0.450, 0.300), v2(-0.415, 0.090), v2(-0.370, 0.0)],
            lx: [0.098, 0.100],
            bone: 1.12,
            muscle: 1.15,
            foot: Foot::Cloven,
            tail: [0.24, 0.022, 0.012, 82.0],
        },
        ELK => {
            let d = deer_like();
            Plan {
                height: 1.42,
                scale: 1.15,
                neck: [v2(0.34, 0.785), v2(0.70, 1.215)],
                neck_s: vec![[-0.15, 0.12, 0.14, 0.095], [0.0, 0.160, 0.205, 0.110], [0.25, 0.125, 0.170, 0.095], [0.55, 0.095, 0.130, 0.076], [0.85, 0.075, 0.095, 0.060], [1.05, 0.05, 0.05, 0.042]],
                head_len: 0.315,
                head_ang: 24.0,
                eye: [0.335, 0.060, 0.152, 0.042],
                ear: [0.155, 0.065, 56.0, 20.0],
                bone: 1.05,
                muscle: 1.08,
                tail: [0.10, 0.030, 0.016, 60.0],
                ..d
            }
        }
        SMALL_DEER => {
            let d = deer_like();
            Plan {
                height: 0.58,
                scale: 0.52,
                trunk: vec![
                    [-0.60, 0.80, 0.70, 0.035],
                    [-0.575, 0.885, 0.61, 0.100],
                    [-0.49, 1.000, 0.545, 0.148],
                    [-0.35, 1.050, 0.510, 0.170],
                    [-0.19, 1.040, 0.480, 0.182],
                    [-0.02, 1.005, 0.460, 0.190],
                    [0.15, 0.980, 0.450, 0.180],
                    [0.30, 0.970, 0.460, 0.152],
                    [0.41, 0.920, 0.500, 0.125],
                    [0.50, 0.835, 0.580, 0.085],
                    [0.55, 0.750, 0.660, 0.035],
                ],
                neck: [v2(0.38, 0.76), v2(0.68, 1.105)],
                neck_s: vec![[-0.15, 0.12, 0.12, 0.095], [0.0, 0.150, 0.165, 0.105], [0.3, 0.115, 0.125, 0.085], [0.6, 0.092, 0.098, 0.072], [0.88, 0.080, 0.080, 0.064], [1.06, 0.05, 0.05, 0.045]],
                head_len: 0.36,
                head_ang: 30.0,
                eye: [0.36, 0.055, 0.152, 0.062],
                ear: [0.155, 0.090, 48.0, 14.0],
                fore: [v2(0.480, 0.690), v2(0.320, 0.545), v2(0.335, 0.320), v2(0.322, 0.100), v2(0.365, 0.0)],
                hind: [v2(-0.400, 0.810), v2(-0.275, 0.585), v2(-0.515, 0.400), v2(-0.480, 0.115), v2(-0.430, 0.0)],
                lx: [0.095, 0.100],
                bone: 1.0,
                tail: [0.17, 0.036, 0.018, 58.0],
                ..d
            }
        }
        ZEBRA => horse_like(),
        ASS => {
            let d = horse_like();
            Plan {
                height: 1.24,
                neck: [v2(0.34, 0.78), v2(0.70, 1.195)],
                neck_s: vec![[-0.15, 0.13, 0.13, 0.090], [0.0, 0.180, 0.190, 0.100], [0.25, 0.150, 0.150, 0.084], [0.55, 0.115, 0.112, 0.066], [0.85, 0.090, 0.088, 0.056], [1.06, 0.05, 0.05, 0.042]],
                ear: [0.215, 0.066, 20.0, 4.0],
                bone: 1.12,
                muscle: 1.12,
                tail: [0.26, 0.030, 0.018, 76.0],
                ..d
            }
        }
        GNU => Plan {
            height: 1.32,
            scale: 0.92,
            trunk: vec![
                [-0.50, 0.71, 0.63, 0.030],
                [-0.475, 0.780, 0.570, 0.080],
                [-0.40, 0.855, 0.525, 0.118],
                [-0.29, 0.890, 0.495, 0.136],
                [-0.16, 0.905, 0.465, 0.148],
                [-0.02, 0.925, 0.430, 0.160],
                [0.12, 0.965, 0.405, 0.160],
                [0.25, 1.000, 0.405, 0.142],
                [0.35, 0.965, 0.440, 0.122],
                [0.44, 0.880, 0.505, 0.092],
                [0.50, 0.780, 0.590, 0.040],
            ],
            neck: [v2(0.33, 0.755), v2(0.700, 0.985)],
            neck_s: vec![[-0.2, 0.15, 0.15, 0.09], [0.0, 0.185, 0.205, 0.102], [0.3, 0.150, 0.160, 0.086], [0.6, 0.120, 0.128, 0.072], [0.88, 0.090, 0.095, 0.062], [1.08, 0.05, 0.05, 0.05]],
            head_len: 0.385,
            head_ang: 56.0,
            head_s: vec![
                [-0.05, 0.06, 0.04, 0.08],
                [0.04, 0.125, 0.14, 0.150],
                [0.17, 0.140, 0.215, 0.155],
                [0.32, 0.130, 0.235, 0.150],
                [0.50, 0.120, 0.190, 0.120],
                [0.70, 0.118, 0.150, 0.108],
                [0.87, 0.115, 0.145, 0.122],
                [0.96, 0.080, 0.120, 0.110],
                [1.00, 0.030, 0.070, 0.065],
            ],
            eye: [0.31, 0.050, 0.136, 0.038],
            ear: [0.145, 0.052, 80.0, 24.0],
            fore: [v2(0.430, 0.665), v2(0.285, 0.535), v2(0.300, 0.325), v2(0.288, 0.105), v2(0.330, 0.0)],
            hind: [v2(-0.330, 0.740), v2(-0.215, 0.540), v2(-0.435, 0.385), v2(-0.402, 0.110), v2(-0.355, 0.0)],
            lx: [0.082, 0.082],
            bone: 0.98,
            muscle: 1.0,
            foot: Foot::Cloven,
            tail: [0.30, 0.024, 0.014, 80.0],
        },
        MUSK_OX => Plan {
            height: 1.28,
            scale: 0.86,
            trunk: vec![
                [-0.66, 0.66, 0.50, 0.045],
                [-0.635, 0.770, 0.400, 0.130],
                [-0.54, 0.880, 0.330, 0.195],
                [-0.38, 0.930, 0.300, 0.225],
                [-0.20, 0.935, 0.280, 0.240],
                [-0.02, 0.945, 0.265, 0.250],
                [0.14, 0.980, 0.255, 0.248],
                [0.28, 1.000, 0.255, 0.232],
                [0.40, 0.950, 0.275, 0.205],
                [0.50, 0.850, 0.330, 0.160],
                [0.56, 0.730, 0.430, 0.070],
            ],
            neck: [v2(0.38, 0.670), v2(0.680, 0.700)],
            neck_s: vec![[-0.3, 0.22, 0.22, 0.15], [0.0, 0.235, 0.260, 0.165], [0.4, 0.185, 0.215, 0.148], [0.8, 0.130, 0.150, 0.122], [1.1, 0.07, 0.08, 0.08]],
            head_len: 0.36,
            head_ang: 58.0,
            head_s: vec![
                [-0.08, 0.10, 0.06, 0.12],
                [0.04, 0.200, 0.20, 0.215],
                [0.18, 0.205, 0.28, 0.235],
                [0.36, 0.180, 0.28, 0.215],
                [0.54, 0.150, 0.235, 0.180],
                [0.72, 0.130, 0.195, 0.155],
                [0.88, 0.115, 0.180, 0.150],
                [0.97, 0.075, 0.140, 0.115],
                [1.00, 0.030, 0.090, 0.070],
            ],
            eye: [0.40, 0.050, 0.198, 0.038],
            ear: [0.075, 0.050, 88.0, 30.0],
            fore: [v2(0.440, 0.520), v2(0.290, 0.400), v2(0.305, 0.240), v2(0.295, 0.095), v2(0.345, 0.0)],
            hind: [v2(-0.430, 0.650), v2(-0.290, 0.450), v2(-0.525, 0.310), v2(-0.490, 0.105), v2(-0.435, 0.0)],
            lx: [0.115, 0.120],
            bone: 1.40,
            muscle: 1.25,
            foot: Foot::Cloven,
            tail: [0.07, 0.030, 0.020, 70.0],
        },
        CARIBOU => {
            let d = deer_like();
            Plan {
                height: 1.18,
                scale: 1.05,
                trunk: vec![
                    [-0.57, 0.78, 0.68, 0.035],
                    [-0.545, 0.860, 0.600, 0.100],
                    [-0.46, 0.950, 0.545, 0.145],
                    [-0.33, 0.985, 0.520, 0.165],
                    [-0.18, 0.970, 0.505, 0.172],
                    [-0.02, 0.955, 0.480, 0.182],
                    [0.14, 0.965, 0.460, 0.176],
                    [0.29, 0.995, 0.455, 0.152],
                    [0.40, 0.955, 0.480, 0.130],
                    [0.49, 0.865, 0.550, 0.095],
                    [0.545, 0.770, 0.640, 0.040],
                ],
                neck: [v2(0.36, 0.765), v2(0.78, 1.025)],
                neck_s: vec![[-0.15, 0.13, 0.15, 0.095], [0.0, 0.155, 0.215, 0.110], [0.3, 0.120, 0.190, 0.095], [0.6, 0.095, 0.150, 0.080], [0.88, 0.078, 0.100, 0.064], [1.05, 0.05, 0.05, 0.045]],
                head_len: 0.345,
                head_ang: 26.0,
                head_s: vec![
                    [-0.06, 0.06, 0.02, 0.05],
                    [0.02, 0.130, 0.12, 0.130],
                    [0.14, 0.165, 0.19, 0.165],
                    [0.30, 0.155, 0.23, 0.162],
                    [0.46, 0.130, 0.205, 0.145],
                    [0.64, 0.110, 0.165, 0.118],
                    [0.80, 0.100, 0.148, 0.112],
                    [0.93, 0.082, 0.130, 0.105],
                    [1.00, 0.025, 0.075, 0.060],
                ],
                eye: [0.335, 0.055, 0.142, 0.040],
                ear: [0.105, 0.058, 62.0, 26.0],
                fore: [v2(0.475, 0.680), v2(0.312, 0.550), v2(0.328, 0.330), v2(0.314, 0.105), v2(0.372, 0.0)],
                hind: [v2(-0.380, 0.785), v2(-0.255, 0.565), v2(-0.495, 0.390), v2(-0.460, 0.118), v2(-0.398, 0.0)],
                lx: [0.095, 0.100],
                bone: 1.18,
                muscle: 1.1,
                tail: [0.12, 0.034, 0.020, 60.0],
                ..d
            }
        }
        GOAT => {
            let d = deer_like();
            Plan {
                height: 0.98,
                scale: 0.87,
                trunk: vec![
                    [-0.56, 0.74, 0.60, 0.040],
                    [-0.535, 0.830, 0.510, 0.115],
                    [-0.45, 0.910, 0.440, 0.165],
                    [-0.32, 0.935, 0.405, 0.185],
                    [-0.17, 0.930, 0.385, 0.195],
                    [-0.01, 0.940, 0.370, 0.202],
                    [0.14, 0.980, 0.360, 0.198],
                    [0.27, 1.000, 0.365, 0.180],
                    [0.38, 0.950, 0.395, 0.155],
                    [0.47, 0.850, 0.470, 0.115],
                    [0.525, 0.740, 0.570, 0.045],
                ],
                neck: [v2(0.33, 0.755), v2(0.66, 1.035)],
                neck_s: vec![[-0.15, 0.15, 0.15, 0.115], [0.0, 0.185, 0.215, 0.130], [0.3, 0.145, 0.170, 0.108], [0.6, 0.112, 0.125, 0.088], [0.88, 0.090, 0.092, 0.072], [1.06, 0.05, 0.05, 0.05]],
                head_len: 0.33,
                head_ang: 38.0,
                eye: [0.36, 0.055, 0.152, 0.042],
                ear: [0.115, 0.050, 60.0, 24.0],
                fore: [v2(0.440, 0.600), v2(0.295, 0.470), v2(0.310, 0.280), v2(0.298, 0.095), v2(0.350, 0.0)],
                hind: [v2(-0.370, 0.720), v2(-0.245, 0.510), v2(-0.460, 0.345), v2(-0.425, 0.105), v2(-0.370, 0.0)],
                lx: [0.105, 0.108],
                bone: 1.40,
                muscle: 1.2,
                tail: [0.10, 0.032, 0.020, 60.0],
                ..d
            }
        }
        WOLF => Plan {
            height: 0.80,
            scale: 1.02,
            trunk: vec![
                [-0.565, 0.82, 0.72, 0.030],
                [-0.54, 0.885, 0.655, 0.075],
                [-0.46, 0.960, 0.610, 0.105],
                [-0.33, 0.985, 0.590, 0.118],
                [-0.18, 0.975, 0.565, 0.124],
                [-0.02, 0.965, 0.510, 0.142],
                [0.14, 0.970, 0.460, 0.152],
                [0.28, 0.995, 0.450, 0.142],
                [0.39, 0.965, 0.480, 0.122],
                [0.48, 0.880, 0.560, 0.092],
                [0.53, 0.790, 0.660, 0.040],
            ],
            neck: [v2(0.36, 0.800), v2(0.665, 1.035)],
            neck_s: vec![[-0.2, 0.13, 0.14, 0.11], [0.0, 0.165, 0.195, 0.125], [0.35, 0.140, 0.165, 0.118], [0.7, 0.112, 0.130, 0.105], [1.0, 0.075, 0.085, 0.080], [1.12, 0.04, 0.04, 0.05]],
            head_len: 0.345,
            head_ang: 16.0,
            head_s: vec![
                [-0.06, 0.06, 0.05, 0.08],
                [0.05, 0.150, 0.14, 0.185],
                [0.18, 0.185, 0.18, 0.220],
                [0.33, 0.175, 0.19, 0.205],
                [0.45, 0.135, 0.185, 0.170],
                [0.57, 0.098, 0.170, 0.130],
                [0.76, 0.082, 0.150, 0.106],
                [0.92, 0.075, 0.130, 0.094],
                [1.00, 0.020, 0.060, 0.045],
            ],
            eye: [0.415, 0.080, 0.112, 0.033],
            ear: [0.125, 0.085, 20.0, 2.0],
            fore: [v2(0.455, 0.690), v2(0.290, 0.560), v2(0.312, 0.265), v2(0.318, 0.075), v2(0.372, 0.0)],
            hind: [v2(-0.380, 0.800), v2(-0.245, 0.560), v2(-0.500, 0.330), v2(-0.462, 0.080), v2(-0.405, 0.0)],
            lx: [0.082, 0.086],
            bone: 1.12,
            muscle: 0.95,
            foot: Foot::Paw,
            tail: [0.52, 0.040, 0.030, 66.0],
        },
        CAT => Plan {
            height: 1.02,
            scale: 1.35,
            trunk: vec![
                [-0.70, 0.78, 0.66, 0.035],
                [-0.67, 0.850, 0.580, 0.090],
                [-0.57, 0.915, 0.520, 0.128],
                [-0.42, 0.935, 0.490, 0.142],
                [-0.24, 0.915, 0.460, 0.150],
                [-0.04, 0.905, 0.425, 0.166],
                [0.14, 0.925, 0.395, 0.172],
                [0.30, 0.975, 0.390, 0.158],
                [0.42, 0.935, 0.430, 0.138],
                [0.52, 0.850, 0.510, 0.105],
                [0.58, 0.760, 0.600, 0.045],
            ],
            neck: [v2(0.42, 0.760), v2(0.735, 0.945)],
            neck_s: vec![[-0.2, 0.12, 0.15, 0.115], [0.0, 0.155, 0.195, 0.130], [0.35, 0.132, 0.165, 0.118], [0.7, 0.115, 0.135, 0.112], [1.0, 0.085, 0.10, 0.090], [1.15, 0.04, 0.05, 0.05]],
            head_len: 0.345,
            head_ang: 20.0,
            head_s: vec![
                [-0.08, 0.08, 0.06, 0.12],
                [0.04, 0.190, 0.20, 0.260],
                [0.20, 0.235, 0.27, 0.315],
                [0.38, 0.235, 0.30, 0.310],
                [0.52, 0.200, 0.300, 0.255],
                [0.66, 0.155, 0.290, 0.205],
                [0.82, 0.128, 0.285, 0.195],
                [0.94, 0.095, 0.260, 0.165],
                [1.00, 0.030, 0.150, 0.095],
            ],
            eye: [0.520, 0.100, 0.172, 0.046],
            ear: [0.082, 0.085, 50.0, 8.0],
            fore: [v2(0.490, 0.650), v2(0.330, 0.500), v2(0.355, 0.225), v2(0.360, 0.070), v2(0.440, 0.0)],
            hind: [v2(-0.480, 0.760), v2(-0.320, 0.500), v2(-0.600, 0.290), v2(-0.560, 0.075), v2(-0.480, 0.0)],
            lx: [0.098, 0.100],
            bone: 1.75,
            muscle: 1.30,
            foot: Foot::Paw,
            tail: [0.82, 0.044, 0.030, 62.0],
        },
        _ => deer_like(),
    }
}

/// A smooth mass along a straight axis: elliptic sections, each with its own top and bottom.
struct Loft {
    o: Vec3,
    ax: Vec3,
    up: Vec3,
    s: Vec<Sec>,
    /// how much narrower the top and the bottom of a section are than its middle
    taper: Vec2,
}

impl Loft {
    fn at(&self, x: f32) -> Sec {
        let s = &self.s;
        let n = s.len();
        if x <= s[0][0] {
            return s[0];
        }
        if x >= s[n - 1][0] {
            return s[n - 1];
        }
        let i = s.partition_point(|q| q[0] <= x).clamp(1, n - 1) - 1;
        let t = (x - s[i][0]) / (s[i + 1][0] - s[i][0]);
        // (Hermite with the slopes of the neighbours, so uneven spacing keeps smooth lines)
        let mut out = [x, 0.0, 0.0, 0.0];
        for c in 1..4 {
            let slope = |k: usize| {
                let (a, b) = (k.saturating_sub(1), (k + 1).min(n - 1));
                (s[b][c] - s[a][c]) / (s[b][0] - s[a][0]).max(1e-6)
            };
            let h = s[i + 1][0] - s[i][0];
            let (t2, t3) = (t * t, t * t * t);
            out[c] = (2.0 * t3 - 3.0 * t2 + 1.0) * s[i][c] + (t3 - 2.0 * t2 + t) * h * slope(i) + (3.0 * t2 - 2.0 * t3) * s[i + 1][c] + (t3 - t2) * h * slope(i + 1);
        }
        out[3] = out[3].max(0.004);
        out
    }

    fn dist(&self, p: Vec3) -> f32 {
        let d = p - self.o;
        let (s, y) = (d.dot(self.ax), d.dot(self.up));
        let x = d.dot(self.up.cross(self.ax));
        let q = self.at(s);
        let (mid, hh) = ((q[1] + q[2]) * 0.5, ((q[1] - q[2]) * 0.5).max(0.004));
        let v = (y - mid) / hh;
        let w = q[3] * (1.0 - if v > 0.0 { self.taper.x } else { self.taper.y } * (v * v).min(1.4));
        let r = Vec2::new(w.max(0.003), hh);
        let e = Vec2::new(x, y - mid);
        let k0 = (e / r).length();
        let k1 = (e / (r * r)).length();
        let d2 = if k1 < 1e-9 { -r.min_element() } else { k0 * (k0 - 1.0) / k1 };
        let over = (self.s[0][0] - s).max(s - self.s[self.s.len() - 1][0]);
        if over > 0.0 { Vec2::new(d2.max(0.0), over).length() } else { d2.max(over) }
    }
}

enum Form {
    Loft(Loft),
    Shape(Shape),
}

struct Prim {
    form: Form,
    k: f32,
    /// carve it out instead of adding it
    cut: bool,
    part: Part,
    mat: u32,
    /// the bone it moves with; lofts of the trunk and the neck share themselves between two along their length
    bone: u8,
    along: Option<(u8, f32, f32)>,
}

impl Prim {
    fn dist(&self, p: Vec3) -> f32 {
        match &self.form {
            Form::Loft(l) => l.dist(p),
            Form::Shape(s) => s.dist(p, &[]),
        }
    }
}

struct Sculpt {
    prims: Vec<Prim>,
    all: Vec<u16>,
}

struct Hit {
    d: f32,
    part: Part,
    mat: u32,
}

impl Sculpt {
    fn dist(&self, p: Vec3) -> f32 {
        self.dist_of(p, &self.all)
    }
    /// The pieces that can shape the surface within `r` of a point.
    fn near(&self, p: Vec3, r: f32, of: &[u16]) -> Vec<u16> {
        let q = Vec3::new(p.x.abs(), p.y, p.z);
        let ds: Vec<f32> = of.iter().map(|&i| self.prims[i as usize].dist(q)).collect();
        // (the ellipse distances run short or long away from the surface: a wide margin)
        let best = of.iter().zip(&ds).filter(|(i, _)| !self.prims[**i as usize].cut).map(|x| *x.1).fold(f32::MAX, f32::min).max(-r);
        of.iter().zip(&ds).filter(|(i, d)| **d < best + 2.6 * r + 1.2 * self.prims[**i as usize].k + 0.02).map(|x| *x.0).collect()
    }
    fn dist_of(&self, p: Vec3, of: &[u16]) -> f32 {
        let q = Vec3::new(p.x.abs(), p.y, p.z);
        let mut d = f32::MAX;
        for &i in of {
            let pr = &self.prims[i as usize];
            let e = pr.dist(q);
            d = if pr.cut { if d == f32::MAX { d } else { sdf::ssub(d, e, pr.k) } } else if d == f32::MAX { e } else { sdf::smin(d, e, pr.k) };
        }
        d
    }
    fn normal(&self, p: Vec3, e: f32, of: &[u16]) -> Vec3 {
        let g = |a: Vec3| self.dist_of(p + a * e, of) - self.dist_of(p - a * e, of);
        Vec3::new(g(Vec3::X), g(Vec3::Y), g(Vec3::Z)).normalize_or(Vec3::Y)
    }
    fn hit(&self, p: Vec3, of: &[u16]) -> Hit {
        let q = Vec3::new(p.x.abs(), p.y, p.z);
        let mut h = Hit { d: f32::MAX, part: Part::Trunk, mat: R_HAIR };
        for pr in of.iter().map(|i| &self.prims[*i as usize]).filter(|p| !p.cut) {
            let e = pr.dist(q);
            if e < h.d {
                h = Hit { d: e, part: pr.part, mat: pr.mat };
            }
        }
        h
    }
    /// The two bones that move a point most, and the share of the second (0..0.5).
    fn weights(&self, p: Vec3, of: &[u16]) -> (u8, u8, f32) {
        let right = p.x < 0.0;
        let q = Vec3::new(p.x.abs(), p.y, p.z);
        let prims: Vec<&Prim> = of.iter().map(|i| &self.prims[*i as usize]).collect();
        let ds: Vec<f32> = prims.iter().map(|pr| if pr.cut { f32::MAX } else { pr.dist(q) }).collect();
        let dmin = ds.iter().copied().fold(f32::MAX, f32::min);
        let mut w = [0.0f32; 32];
        for (pr, d) in prims.iter().zip(&ds) {
            if *d == f32::MAX {
                continue;
            }
            let a = (-(d - dmin) / 0.016).exp();
            if a < 1e-3 {
                continue;
            }
            match pr.along {
                Some((b2, lo, hi)) => {
                    let Form::Loft(l) = &pr.form else { continue };
                    let t = ((q - l.o).dot(l.ax) - lo) / (hi - lo);
                    let t = t.clamp(0.0, 1.0);
                    let t = t * t * (3.0 - 2.0 * t);
                    w[pr.bone as usize] += a * (1.0 - t);
                    w[b2 as usize] += a * t;
                }
                None => w[pr.bone as usize] += a,
            }
        }
        let mut order: Vec<usize> = (0..32).collect();
        order.sort_by(|a, b| w[*b].total_cmp(&w[*a]));
        let (a, b) = (order[0], order[1]);
        let t = w[b] / (w[a] + w[b]).max(1e-9);
        let side = |b: usize| -> u8 {
            let b = b as u8;
            if !right {
                b
            } else if b == B_EAR {
                b + 1
            } else if b >= B_FORE {
                b + 4
            } else {
                b
            }
        };
        (side(a), if t < 0.004 { side(a) } else { side(b) }, if t < 0.004 { 0.0 } else { t })
    }
}

/// Where things are on one kind, worked out from its plan (withers heights).
struct Geo {
    j: [Vec3; NJ],
    head_ax: Vec3,
    head_up: Vec3,
}

fn geo(p: &Plan) -> Geo {
    let at = |v: Vec2, x: f32| Vec3::new(x, v.y, v.x);
    let mut j = [Vec3::ZERO; NJ];
    let a = p.head_ang.to_radians();
    let (ax, up) = (Vec3::new(0.0, -a.sin(), a.cos()), Vec3::new(0.0, a.cos(), a.sin()));
    let (foot, poll) = (at(p.neck[0], 0.0), at(p.neck[1], 0.0));
    let hl = p.head_len;
    j[J::Neck as usize] = foot;
    j[J::NeckMid as usize] = foot.lerp(poll, 0.5);
    j[J::Poll as usize] = poll;
    j[J::Jaw as usize] = poll + ax * hl * 0.16 - up * hl * 0.08;
    j[J::Muzzle as usize] = poll + ax * hl * 0.96 - up * hl * 0.08;
    let rump = p.trunk[2];
    let td = p.tail[3].to_radians();
    let tail = Vec3::new(0.0, rump[1] - 0.045, rump[0] - 0.055);
    j[J::Tail as usize] = tail;
    j[J::TailMid as usize] = tail + Vec3::new(0.0, -td.sin(), -td.cos()) * p.tail[0] * 0.45;
    // the ear's root: the top corner of the skull
    let skull = Loft { o: Vec3::ZERO, ax: Vec3::Z, up: Vec3::Y, s: p.head_s.clone(), taper: Vec2::ZERO }.at(0.07);
    j[J::Ear as usize] = poll + ax * hl * 0.07 + up * hl * skull[1] * 0.62 + Vec3::X * hl * skull[3] * 0.74;
    for (k, q) in p.fore.iter().enumerate() {
        j[J::Shoulder as usize + k] = at(*q, p.lx[0] * if k == 0 { 1.02 } else { 1.0 });
    }
    for (k, q) in p.hind.iter().enumerate() {
        j[J::Hip as usize + k] = at(*q, p.lx[1] * if k == 0 { 0.85 } else { 1.0 });
    }
    // the trunk bends in the loins
    j[J::Spine as usize] = Vec3::new(0.0, 0.5 * (p.trunk[4][1] + p.trunk[4][2]) + 0.06, p.trunk[4][0] + 0.06);
    Geo { j, head_ax: ax, head_up: up }
}

fn body(kind: usize, p: &Plan, g: &Geo) -> Sculpt {
    let mut v: Vec<Prim> = vec![];
    let jn = |j: J| g.j[j as usize];
    let cow = matches!(kind, BISON | MUSK_OX | GNU);
    let horse = matches!(kind, ZEBRA | ASS);
    let hunter = matches!(kind, WOLF | CAT);
    let shape = |form: Shape, k: f32, part: Part, bone: u8| Prim { form: Form::Shape(form), k, cut: false, part, mat: R_HAIR, bone, along: None };
    let cut = |form: Shape, k: f32, part: Part| Prim { form: Form::Shape(form), k, cut: true, part, mat: R_HAIR, bone: 0, along: None };
    let el = |c: Vec3, r: Vec3, up: Vec3| sdf::ellipsoid(c, r, up, if up.z.abs() > 0.95 { Vec3::NEG_Y } else { Vec3::Z });
    let m = p.muscle;
    // --- the trunk
    let spine = jn(J::Spine).z;
    v.push(Prim {
        form: Form::Loft(Loft { o: Vec3::ZERO, ax: Vec3::Z, up: Vec3::Y, s: p.trunk.clone(), taper: Vec2::new(0.20, 0.16) }),
        k: 0.0,
        cut: false,
        part: Part::Trunk,
        mat: R_HAIR,
        bone: B_PELVIS,
        along: Some((B_CHEST, spine - 0.16, spine + 0.16)),
    });
    // --- the neck
    let (nf, poll) = (jn(J::Neck), jn(J::Poll));
    let nax = (poll - nf).normalize();
    let nl = (poll - nf).length();
    let nup = nax.cross(Vec3::X); // (out of the crest)
    let ns: Vec<Sec> = p.neck_s.iter().map(|s| [s[0] * nl, s[1], -s[2], s[3]]).collect();
    // (two pieces of one loft, so its weights run chest, lower neck, upper neck, head)
    let cutat = |lo: f32, hi: f32| -> Vec<Sec> {
        let l = Loft { o: nf, ax: nax, up: nup, s: ns.clone(), taper: Vec2::ZERO };
        let n = 6;
        (0..=n).map(|i| l.at(lo + (hi - lo) * i as f32 / n as f32)).collect()
    };
    let (n0, n1) = (ns[0][0], ns[ns.len() - 1][0]);
    let deep = if cow { 0.08 } else { 0.13 };
    let neck = |s: Vec<Sec>, k: f32, bone: u8, along: (u8, f32, f32)| Prim { form: Form::Loft(Loft { o: nf, ax: nax, up: nup, s, taper: Vec2::new(0.25, 0.12) }), k, cut: false, part: Part::Neck, mat: R_HAIR, bone, along: Some(along) };
    v.push(neck(cutat(n0, nl * 0.40), deep, B_CHEST, (B_NECK1, 0.0, nl * 0.34)));
    v.push(neck(cutat(nl * 0.36, n1), 0.035, B_NECK1, (B_NECK2, nl * 0.40, nl * 0.66)));
    // --- shoulders and forelegs
    let b = p.bone;
    let (sh, elb, car, ff, ft) = (jn(J::Shoulder), jn(J::Elbow), jn(J::Carpus), jn(J::ForeFetlock), jn(J::ForeToe));
    let wz = p.trunk[7];
    let blade = Vec3::new(sh.x * 0.62, wz[1] - 0.075, wz[0] - 0.02);
    // the blade with its ridge, the point of the shoulder, triceps, chest
    v.push(shape(sdf::flat_cone(blade, sh + Vec3::new(-0.006, 0.01, -0.045), 0.052 * m, 0.052 * m, 0.55, Vec3::X), 0.07, Part::Trunk, B_CHEST));
    v.push(shape(el(elb.lerp(blade, 0.34) + Vec3::new(0.022, 0.02, -0.015), Vec3::new(0.045 * m, 0.115, 0.075 * m), (blade - elb).normalize()), 0.05, Part::Trunk, B_CHEST));
    v.push(shape(sdf::cone(sh + Vec3::new(-0.008, 0.0, -0.035), elb + Vec3::new(0.0, 0.0, 0.01), 0.050 * m, 0.046 * m), 0.06, Part::Fore, B_FORE));
    // forearm: the muscle belly high, all tendon and bone at the knee
    let fa = elb.lerp(car, 0.30);
    v.push(shape(sdf::cone(elb, fa, 0.047 * m, 0.041 * (m + b) * 0.5), 0.03, Part::Fore, B_FORE + 1));
    v.push(shape(sdf::cone(fa + Vec3::new(0.0, 0.0, 0.004), car + Vec3::Y * 0.03, 0.040 * (m + b) * 0.5, 0.0225 * b), 0.02, Part::Fore, B_FORE + 1));
    if hunter {
        let paw = kind == CAT;
        v.push(shape(sdf::cone(car + Vec3::Y * 0.03, car, 0.0225 * b, 0.0235 * b), 0.015, Part::Fore, B_FORE + 1));
        v.push(shape(sdf::cone(car, ff, 0.0230 * b, 0.0225 * b), 0.012, Part::Fore, B_FORE + 2));
        paws(&mut v, ff, ft, b, paw, Part::Fore, B_FORE + 3);
    } else {
        // the knee: a flat box of small bones, then the cannon with the tendon behind it
        v.push(shape(el(car + Vec3::new(0.0, 0.004, 0.003), Vec3::new(0.0265 * b, 0.040, 0.0275 * b), Vec3::Y), 0.014, Part::Fore, B_FORE + 1));
        v.push(shape(sdf::cone(car - Vec3::Y * 0.02, ff, 0.0195 * b, 0.0175 * b), 0.012, Part::Fore, B_FORE + 2));
        v.push(shape(sdf::cone(car + Vec3::new(0.0, -0.03, -0.017 * b), ff + Vec3::new(0.0, 0.02, -0.014 * b), 0.0105 * b, 0.0115 * b), 0.010, Part::Fore, B_FORE + 2));
        hoof(&mut v, ff, ft, b, p.foot, Part::Fore, B_FORE + 3);
    }
    // --- the haunch and hind legs
    let (hip, sti, hoc, hf, ht) = (jn(J::Hip), jn(J::Stifle), jn(J::Hock), jn(J::HindFetlock), jn(J::HindToe));
    let but = Vec3::new(hip.x * 0.95, hip.y - 0.06, p.trunk[1][0] + 0.055);
    // gluteals, the great biceps of the thigh down to the stifle, the hamstrings down the back of the leg
    v.push(shape(el(hip + Vec3::new(0.0, 0.055, 0.02), Vec3::new(0.062 * m, 0.10, 0.115), Vec3::Y), 0.06, Part::Hind, B_PELVIS));
    v.push(shape(sdf::flat_cone(hip, sti + Vec3::new(-0.004, 0.01, -0.02), 0.115 * m.min(1.2), 0.066 * m, 0.62, Vec3::X), 0.05, Part::Hind, B_HIND));
    let ham = hoc.lerp(sti, 0.52) + Vec3::new(0.0, 0.03, -0.035);
    v.push(shape(sdf::flat_cone(but, ham, 0.066 * m, 0.036 * m, 0.72, Vec3::X), 0.05, Part::Hind, B_HIND));
    // the gaskin, thinning to the hock, with the great tendon standing clear behind it
    let ga = sti.lerp(hoc, 0.35);
    v.push(shape(sdf::cone(sti, ga, 0.056 * m, 0.044 * m), 0.035, Part::Hind, B_HIND + 1));
    v.push(shape(sdf::cone(ga, hoc + Vec3::new(0.0, 0.012, 0.012), 0.043 * m, 0.0215 * b), 0.025, Part::Hind, B_HIND + 1));
    let heel = hoc + Vec3::new(0.0, 0.030, -0.028);
    v.push(shape(sdf::cone(ham, heel, 0.022 * m, 0.0125 * b), 0.018, Part::Hind, B_HIND + 1));
    v.push(shape(sdf::cone(heel, hoc + Vec3::new(0.0, -0.035, -0.012), 0.0145 * b, 0.0165 * b), 0.014, Part::Hind, B_HIND + 2));
    v.push(shape(el(hoc, Vec3::new(0.0235 * b, 0.038, 0.029 * b), Vec3::Y), 0.014, Part::Hind, B_HIND + 2));
    if hunter {
        v.push(shape(sdf::cone(hoc, hf, 0.0220 * b, 0.0200 * b), 0.012, Part::Hind, B_HIND + 2));
        paws(&mut v, hf, ht, b * 0.94, kind == CAT, Part::Hind, B_HIND + 3);
    } else {
        v.push(shape(sdf::cone(hoc, hf, 0.0205 * b, 0.0180 * b), 0.012, Part::Hind, B_HIND + 2));
        v.push(shape(sdf::cone(hoc + Vec3::new(0.0, -0.03, -0.018 * b), hf + Vec3::new(0.0, 0.02, -0.014 * b), 0.011 * b, 0.0115 * b), 0.010, Part::Hind, B_HIND + 2));
        hoof(&mut v, hf, ht, b, p.foot, Part::Hind, B_HIND + 3);
    }
    // the hollow of the flank before the thigh, and the fold of skin below it
    let fz = sti.z + 0.10;
    let fl = Loft { o: Vec3::ZERO, ax: Vec3::Z, up: Vec3::Y, s: p.trunk.clone(), taper: Vec2::ZERO }.at(fz);
    if !matches!(kind, MUSK_OX | GOAT) {
        v.push(cut(el(Vec3::new(fl[3] + 0.050, fl[1] * 0.62 + fl[2] * 0.38 + 0.03, fz), Vec3::new(0.060, 0.085, 0.055), Vec3::Y), 0.06, Part::Trunk));
    }
    // withers and hips stand out in the lean kinds
    if !cow && kind != GOAT {
        v.push(shape(el(Vec3::new(0.052 * m, p.trunk[3][1] - 0.045, p.trunk[3][0] + 0.05), Vec3::new(0.030, 0.025, 0.045), Vec3::Y), 0.045, Part::Trunk, B_PELVIS));
    }
    // --- the tail
    let (t0, tm) = (jn(J::Tail), jn(J::TailMid));
    let te = t0 + (tm - t0) / 0.45;
    let [_, r0, r1, _] = p.tail;
    match kind {
        ZEBRA | ASS | GNU | BISON | CAT => {
            v.push(shape(sdf::cone(t0, tm, r0 * 0.62, r0 * 0.42), 0.02, Part::Tail, B_TAIL1));
            v.push(shape(sdf::cone(tm, te, r0 * 0.42, r1 * 0.6), 0.008, Part::Tail, B_TAIL2));
            // the tuft
            let tuft = match kind {
                GNU => [0.24, 0.036],
                ZEBRA => [0.20, 0.036],
                ASS => [0.18, 0.030],
                CAT => [0.055, 0.021],
                _ => [0.10, 0.026],
            };
            let dn = Vec3::new(0.0, -1.0, if kind == CAT { -0.5 } else { -0.06 }).normalize();
            v.push(shape(el(te + dn * tuft[0] * 0.40, Vec3::new(tuft[1], tuft[0] * 0.55, tuft[1]), dn), 0.012, Part::Tail, B_TAIL2));
        }
        WOLF => {
            v.push(shape(sdf::cone(t0, tm, r0 * 0.8, 0.052), 0.03, Part::Tail, B_TAIL1));
            v.push(shape(sdf::cone(tm, tm.lerp(te, 0.55), 0.052, 0.046), 0.02, Part::Tail, B_TAIL2));
            v.push(shape(sdf::cone(tm.lerp(te, 0.55), te, 0.046, 0.018), 0.02, Part::Tail, B_TAIL2));
        }
        _ => {
            v.push(shape(sdf::flat_cone(t0, tm, r0, r0 * 1.05, 1.5, Vec3::X), 0.02, Part::Tail, B_TAIL1));
            v.push(shape(sdf::flat_cone(tm, te, r0 * 1.05, r1, 1.4, Vec3::X), 0.015, Part::Tail, B_TAIL2));
        }
    }
    // --- the head
    let hl = p.head_len;
    let h = |s: f32, u: f32, x: f32| poll + g.head_ax * s * hl + g.head_up * u * hl + Vec3::X * x * hl;
    let hs: Vec<Sec> = p.head_s.iter().map(|s| [s[0] * hl, s[1] * hl, -s[2] * hl, s[3] * hl]).collect();
    let hd = |form: Shape, k: f32| shape(form, k * hl, Part::Head, B_HEAD);
    v.push(Prim { form: Form::Loft(Loft { o: poll, ax: g.head_ax, up: g.head_up, s: hs, taper: Vec2::new(0.16, 0.30) }), k: 0.10 * hl, cut: false, part: Part::Head, mat: R_HAIR, bone: B_HEAD, along: None });
    let sec = |s: f32| Loft { o: Vec3::ZERO, ax: Vec3::Z, up: Vec3::Y, s: p.head_s.clone(), taper: Vec2::ZERO }.at(s);
    let [es, eu, ex, er] = p.eye;
    // cheek (the masseter), the bar of the lower jaw, the brow over the eye
    let c = sec(0.26);
    v.push(hd(el(h(0.25, -0.5 * c[2], 0.62 * c[3]), Vec3::new(0.055, 0.115, 0.13) * hl, g.head_up), 0.06));
    v.push(shape(sdf::cone(h(0.30, -0.80 * c[2], 0.35 * c[3]), h(0.80, -0.78 * sec(0.80)[2], 0.25 * sec(0.8)[3]), 0.050 * hl, 0.040 * hl), 0.05 * hl, Part::Head, B_JAW));
    let bs = if hunter { 0.045 } else { 0.042 };
    let bx = if matches!(kind, WOLF | CAT) { 0.018 } else { 0.034 };
    v.push(hd(sdf::cone(h(es - 0.075, eu + er + 0.012, ex - bx), h(es + 0.055, eu + er - 0.004, ex - bx - 0.006), bs * 0.75 * hl, bs * 0.55 * hl), 0.035));
    // the socket and the eye's lids
    v.push(cut(Shape::Sphere { c: h(es, eu, ex + er * 0.9), r: er * 1.02 * hl }, 0.02 * hl, Part::Head));
    v.push(hd(Shape::Sphere { c: h(es, eu, ex - er * 0.34), r: er * 1.16 * hl }, 0.012));
    v.push(cut(sdf::ellipsoid(h(es + 0.01, eu + er * 0.06, ex + er * 0.80), Vec3::new(er * 0.95, er * 0.62, er * 1.02) * hl, g.head_up, g.head_ax), 0.006 * hl, Part::Head));
    // (the hollow along the face below the eye, the line of the mouth, the nostrils)
    let f = sec(0.55);
    if !hunter {
        v.push(cut(el(h(0.56, 0.01, f[3] * 1.28), Vec3::new(0.035, 0.055, 0.15) * hl, g.head_up), 0.05 * hl, Part::Head));
    }
    let mo = |s: f32, u: f32| h(s, -sec(s)[2] * u, sec(s)[3] * 1.0);
    v.push(cut(sdf::cone(mo(if hunter { 0.60 } else { 0.72 }, 0.46), mo(0.985, 0.50), if hunter { 0.007 } else { 0.004 } * hl, 0.008 * hl), 0.03 * hl, Part::Head));
    let mz = sec(0.945);
    match kind {
        WOLF | CAT => {
            // the nose pad, proud of the muzzle
            let w = if kind == CAT { 0.070 } else { 0.044 };
            v.push(Prim { mat: R_NOSE, ..hd(el(h(0.985, mz[1] * 0.30, 0.0), Vec3::new(w, 0.036, 0.034) * hl, g.head_up), 0.010) });
            v.push(cut(Shape::Sphere { c: h(1.012, mz[1] * 0.26, w * 0.50), r: 0.011 * hl }, 0.008 * hl, Part::Head));
            if kind == CAT {
                // full whisker pads and a strong chin
                v.push(hd(Shape::Sphere { c: h(0.875, -0.075, 0.085), r: 0.105 * hl }, 0.035));
                v.push(shape(Shape::Sphere { c: h(0.875, -0.225, 0.0), r: 0.078 * hl }, 0.04 * hl, Part::Head, B_JAW));
            }
        }
        _ => {
            let big = horse || cow;
            let r = if big { 0.026 } else { 0.019 };
            let (s, u, x) = (if big { 0.945 } else { 0.965 }, mz[1] * 0.25, mz[3] * if big { 0.66 } else { 0.58 });
            // (a soft rim round each nostril)
            v.push(hd(Shape::Sphere { c: h(s - 0.012, u, x * 0.92), r: r * 1.75 * hl }, 0.025));
            v.push(cut(sdf::ellipsoid(h(s + 0.02, u + 0.004, x + 0.016), Vec3::new(r * 0.62, r * 1.25, r) * hl, (g.head_up + g.head_ax * 0.7).normalize(), Vec3::X), 0.010 * hl, Part::Head));
        }
    }
    // --- ears: a leaf, hollow on its front
    let e0 = jn(J::Ear);
    let [l, w, out, back] = p.ear;
    let (oa, ba) = (out.to_radians(), back.to_radians());
    let dir = (Vec3::X * oa.sin() + (Vec3::Y * ba.cos() - Vec3::Z * ba.sin()) * oa.cos()).normalize();
    let face = (Vec3::Z * 0.86 + Vec3::X * 0.5).reject_from(dir).normalize();
    let tip = if hunter { 0.42 } else { 0.5 };
    let ec = e0 + dir * l * tip;
    let ear = sdf::ellipsoid(ec, Vec3::new(w * 0.5, l * 0.56, w * 0.24), dir, face);
    v.push(shape(sdf::cone(e0 - dir * 0.012, e0 + dir * l * 0.22, w * 0.26, w * 0.30), 0.014, Part::Ear, B_EAR));
    if kind == WOLF {
        v.push(shape(sdf::flat_cone(e0 + dir * l * 0.12, e0 + dir * l, w * 0.50, w * 0.07, 0.42, face), 0.012, Part::Ear, B_EAR));
    } else {
        v.push(shape(ear, 0.012, Part::Ear, B_EAR));
    }
    let hollow = if kind == WOLF { sdf::flat_cone(e0 + dir * l * 0.20 + face * w * 0.20, e0 + dir * l * 0.86 + face * w * 0.10, w * 0.37, w * 0.05, 0.6, face) } else { sdf::ellipsoid(ec + face * w * 0.21 + dir * l * 0.03, Vec3::new(w * 0.36, l * 0.46, w * 0.26), dir, face) };
    v.push(cut(hollow, 0.006, Part::Ear));
    // --- manes, humps, beards
    let nk = |t: f32, u: f32, x: f32| nf + nax * nl * t + nup * u + Vec3::X * x;
    let nsec = |t: f32| Loft { o: nf, ax: nax, up: nup, s: ns.clone(), taper: Vec2::ZERO }.at(t * nl);
    let mane = |form: Shape, k: f32, bone: u8| shape(form, k, Part::Mane, bone);
    match kind {
        ZEBRA | ASS | GNU => {
            let hgt = match kind {
                ZEBRA => 0.062,
                ASS => 0.036,
                _ => 0.050,
            };
            for i in 0..7 {
                let (a, c) = (0.10 + 0.135 * i as f32, 0.10 + 0.135 * (i + 1) as f32);
                let bone = if (a + c) * 0.5 < 0.45 { B_NECK1 } else if a < 0.92 { B_NECK2 } else { B_HEAD };
                let y = |t: f32| nsec(t.min(1.0))[1] * 0.97 + hgt * 0.5 * (t * 6.0).min(1.0);
                v.push(mane(sdf::flat_cone(nk(a, y(a), 0.0), nk(c, y(c), 0.0), hgt * 0.62, hgt * 0.62, 0.28, Vec3::X), 0.008, bone));
            }
            if kind == GNU {
                // the fringe of its throat
                for i in 0..4 {
                    let t = 0.22 + 0.21 * i as f32;
                    let r = nk(t, -nsec(t)[1] * 0.80, 0.0);
                    v.push(mane(sdf::flat_cone(r, r + Vec3::new(0.0, -0.105, 0.0), 0.050, 0.020, 0.34, Vec3::X), 0.03, if t < 0.45 { B_NECK1 } else { B_NECK2 }));
                }
            }
        }
        BISON => {
            // the mop over the brow, the beard, the chaps of the forelegs
            v.push(mane(el(h(0.10, 0.215, 0.0), Vec3::new(0.24, 0.15, 0.27) * hl, g.head_up), 0.05, B_HEAD));
            v.push(mane(sdf::cone(h(0.55, -0.26, 0.0), h(0.62, -0.30, 0.0) + Vec3::new(0.0, -0.42, -0.04) * hl, 0.17 * hl, 0.075 * hl), 0.04, B_JAW));
            v.push(mane(sdf::cone(elb + Vec3::new(0.0, 0.02, 0.0), elb.lerp(car, 0.62), 0.082, 0.055), 0.04, B_FORE + 1));
            v.push(mane(el(Vec3::new(0.0, 0.36, 0.46), Vec3::new(0.09, 0.13, 0.12), Vec3::Y), 0.06, B_CHEST));
        }
        MUSK_OX => {
            v.push(mane(el(h(0.02, 0.17, 0.0), Vec3::new(0.24, 0.12, 0.20) * hl, g.head_up), 0.05, B_HEAD));
            v.push(mane(el(nk(0.45, -0.21, 0.0), Vec3::new(0.115, 0.135, 0.17), Vec3::Y), 0.06, B_NECK1));
            v.push(mane(el(h(0.45, -0.30, 0.0), Vec3::new(0.15, 0.20, 0.24) * hl, Vec3::Y), 0.04, B_HEAD));
        }
        GOAT => {
            v.push(mane(sdf::cone(h(0.60, -0.17, 0.0), h(0.60, -0.17, 0.0) + Vec3::new(0.0, -0.46, -0.05) * hl, 0.085 * hl, 0.018 * hl), 0.05 * hl, B_JAW));
            v.push(mane(sdf::flat_cone(hip + Vec3::new(0.012, -0.05, 0.0), hoc.lerp(sti, 0.30), 0.13, 0.055, 0.72, Vec3::X), 0.05, B_HIND));
            v.push(mane(sdf::cone(elb + Vec3::new(0.0, 0.03, 0.0), elb.lerp(car, 0.72), 0.080, 0.044), 0.04, B_FORE + 1));
        }
        WOLF => {
            // the ruff behind the jaws
            v.push(mane(el(nk(0.62, -0.045, 0.060), Vec3::new(0.055, 0.120, 0.100), nup), 0.09, B_NECK2));
            v.push(mane(el(nk(0.25, -0.12, 0.0), Vec3::new(0.09, 0.09, 0.15), nup), 0.09, B_NECK1));
        }
        ELK | CARIBOU => {
            // the shaggy throat
            let r = if kind == ELK { 0.075 } else { 0.080 };
            v.push(mane(sdf::flat_cone(nk(0.18, -nsec(0.18)[2].abs() + 0.02, 0.0), nk(0.72, -nsec(0.72)[2].abs() + 0.02, 0.0), r, r * 0.72, 0.75, Vec3::X), 0.05, B_NECK1));
        }
        _ => {}
    }
    let all = (0..v.len() as u16).collect();
    Sculpt { prims: v, all }
}

fn hoof(v: &mut Vec<Prim>, f: Vec3, t: Vec3, b: f32, foot: Foot, part: Part, bone: u8) {
    let mut add = |form: Shape, k: f32, mat: u32, cut: bool| v.push(Prim { form: Form::Shape(form), k, cut, part, mat, bone, along: None });
    // the fetlock with its dew claws, the sloping pastern, the hoof
    add(sdf::ellipsoid(f + Vec3::new(0.0, 0.0, -0.003), Vec3::new(0.0215 * b, 0.027, 0.0255 * b), Vec3::Y, Vec3::Z), 0.012, R_HAIR, false);
    let crown = Vec3::new(t.x, 0.050 * b.min(1.25), t.z - 0.030 * b);
    add(sdf::cone(f, crown, 0.0185 * b, 0.0205 * b), 0.012, R_HAIR, false);
    if foot == Foot::Hoof {
        add(sdf::cone(crown + Vec3::new(0.0, -0.008, 0.002), Vec3::new(t.x, 0.018 * b, t.z - 0.012 * b), 0.0255 * b, 0.0345 * b), 0.004, R_HOOF, false);
    } else {
        for s in [-1.0f32, 1.0] {
            // two cleaves, each its own claw, a little apart at the toe
            let a = crown + Vec3::new(s * 0.0105 * b, -0.010, -0.002);
            let e = Vec3::new(t.x + s * 0.0150 * b, 0.0125 * b, t.z + 0.008 * b);
            add(sdf::flat_cone(a, e, 0.0205 * b, 0.0135 * b, 0.72, Vec3::X), 0.003, R_HOOF, false);
            add(sdf::cone(a + Vec3::new(0.0, -0.012, -0.018 * b), Vec3::new(e.x, 0.0135 * b, t.z - 0.030 * b), 0.0125 * b, 0.0135 * b), 0.004, R_HOOF, false);
            add(Shape::Sphere { c: f + Vec3::new(s * 0.012 * b, -0.010, -0.027 * b), r: 0.0078 * b }, 0.004, R_HOOF, false);
        }
    }
    // (flat on the ground)
    add(Shape::RoundBox { c: Vec3::new(t.x, -0.05, t.z), half: Vec3::new(0.2, 0.05, 0.2), inv: glam::Quat::IDENTITY, round: 0.0 }, 0.002, R_HAIR, true);
}

fn paws(v: &mut Vec<Prim>, f: Vec3, t: Vec3, b: f32, cat: bool, part: Part, bone: u8) {
    let mut add = |form: Shape, k: f32, mat: u32, cut: bool| v.push(Prim { form: Form::Shape(form), k, cut, part, mat, bone, along: None });
    let w = if cat { 0.030 } else { 0.0265 } * b;
    let pad = Vec3::new(t.x, 0.026 * b, t.z - 0.020 * b);
    add(sdf::cone(f, pad, 0.0215 * b, 0.0255 * b), 0.014, R_HAIR, false);
    for (i, s) in [-1.5f32, -0.5, 0.5, 1.5].iter().enumerate() {
        let mid = i == 1 || i == 2;
        let z = t.z + if mid { 0.022 } else { 0.006 } * b;
        let c = Vec3::new(t.x + s * w * 0.50, 0.0150 * b, z);
        add(sdf::cone(pad + Vec3::new(s * w * 0.34, 0.0, 0.010 * b), c, 0.0140 * b, 0.0128 * b), 0.004, R_HAIR, false);
        if !cat {
            add(sdf::cone(c + Vec3::new(0.0, -0.002, 0.010 * b), c + Vec3::new(0.0, -0.008 * b, 0.019 * b), 0.0042 * b, 0.0020 * b), 0.001, R_HOOF, false);
        }
    }
    add(Shape::RoundBox { c: Vec3::new(t.x, -0.05, t.z), half: Vec3::new(0.2, 0.05, 0.2), inv: glam::Quat::IDENTITY, round: 0.0 }, 0.002, R_HAIR, true);
}

// ---------------------------------------------------------------- meshing

struct Skin {
    pos: Vec<Vec3>,
    idx: Vec<u32>,
}

/// Node positions on one axis: `fine` spacing inside the bands, widening away from them up to `coarse`.
fn axis(lo: f32, hi: f32, coarse: f32, bands: &[(f32, f32, f32)]) -> Vec<f32> {
    let mut v = vec![lo];
    let mut x = lo;
    while x < hi {
        let h = bands.iter().map(|&(a, b, s)| s + 0.25 * (a - x).max(x - b).max(0.0)).fold(coarse, f32::min);
        x += h;
        v.push(x);
    }
    v
}

/// The surface of the sculpture by surface nets (one vertex to a cell, drawn onto the surface), in blocks: a block
/// whose middle is farther from the surface than its size is passed over.
fn nets(s: &Sculpt, xs: &[f32], ys: &[f32], zs: &[f32]) -> Skin {
    const B: usize = 6;
    let (nx, ny, nz) = (xs.len(), ys.len(), zs.len());
    let blocks = |n: usize| (n - 1).div_ceil(B);
    let (bx, by, bz) = (blocks(nx), blocks(ny), blocks(nz));
    type Cell = ((u32, u32, u32), Vec3, u8);
    let at = |i: usize, j: usize, k: usize| Vec3::new(xs[i], ys[j], zs[k]);
    let done: Vec<Vec<Cell>> = (0..bx * by * bz)
        .into_par_iter()
        .map(|b| {
            let (i0, j0, k0) = ((b % bx) * B, (b / bx % by) * B, (b / (bx * by)) * B);
            let (i1, j1, k1) = ((i0 + B).min(nx - 1), (j0 + B).min(ny - 1), (k0 + B).min(nz - 1));
            let (lo, hi) = (at(i0, j0, k0), at(i1, j1, k1));
            // (the ellipse distances are estimates: a wide margin)
            let (mid, half) = ((lo + hi) * 0.5, (hi - lo).length() * 0.5);
            if s.dist(mid).abs() > half * 1.8 + 0.01 {
                return vec![];
            }
            let of = s.near(mid, half + 0.006, &s.all);
            let (mx, my, mz) = (i1 - i0 + 1, j1 - j0 + 1, k1 - k0 + 1);
            let mut val = vec![0.0f32; mx * my * mz];
            for k in 0..mz {
                for j in 0..my {
                    for i in 0..mx {
                        val[i + mx * (j + my * k)] = s.dist_of(at(i0 + i, j0 + j, k0 + k), &of);
                    }
                }
            }
            let mut out = vec![];
            for k in 0..mz - 1 {
                for j in 0..my - 1 {
                    for i in 0..mx - 1 {
                        let c = |n: usize| val[(i + (n & 1)) + mx * ((j + (n >> 1 & 1)) + my * (k + (n >> 2 & 1)))];
                        let v: [f32; 8] = std::array::from_fn(c);
                        let inside = v.iter().filter(|x| **x < 0.0).count();
                        if inside == 0 || inside == 8 {
                            continue;
                        }
                        let (mut sum, mut n) = (Vec3::ZERO, 0.0);
                        for (a, e) in [(0, 1), (2, 3), (4, 5), (6, 7), (0, 2), (1, 3), (4, 6), (5, 7), (0, 4), (1, 5), (2, 6), (3, 7)] {
                            if (v[a] < 0.0) != (v[e] < 0.0) {
                                let p = |n: usize| at(i0 + i + (n & 1), j0 + j + (n >> 1 & 1), k0 + k + (n >> 2 & 1));
                                sum += p(a).lerp(p(e), v[a] / (v[a] - v[e]));
                                n += 1.0;
                            }
                        }
                        // which of the three edges at the cell's first corner cross, and which way
                        let sg = |e: usize| (v[0] < 0.0) != (v[e] < 0.0);
                        let bits = sg(1) as u8 | (sg(2) as u8) << 1 | (sg(4) as u8) << 2 | ((v[0] < 0.0) as u8) << 3;
                        // (drawn onto the surface)
                        let mut p = sum / n;
                        for _ in 0..2 {
                            let e = 0.0015;
                            let g = Vec3::from_array([Vec3::X, Vec3::Y, Vec3::Z].map(|a| s.dist_of(p + a * e, &of) - s.dist_of(p - a * e, &of))) / (2.0 * e);
                            p -= g * (s.dist_of(p, &of) / g.length_squared().max(0.25)).clamp(-0.004, 0.004);
                        }
                        out.push((((i0 + i) as u32, (j0 + j) as u32, (k0 + k) as u32), p, bits));
                    }
                }
            }
            out
        })
        .collect();
    let cells: Vec<Cell> = done.into_iter().flatten().collect();
    let index: HashMap<(u32, u32, u32), u32> = cells.iter().enumerate().map(|(n, c)| (c.0, n as u32)).collect();
    let mut idx = vec![];
    for ((i, j, k), _, bits) in &cells {
        for ax in 0..3 {
            if bits >> ax & 1 == 0 {
                continue;
            }
            let cell = |a: u32, b: u32| -> Option<u32> {
                let q = match ax {
                    0 => (Some(*i), j.checked_sub(a), k.checked_sub(b)),
                    1 => (i.checked_sub(b), Some(*j), k.checked_sub(a)),
                    _ => (i.checked_sub(a), j.checked_sub(b), Some(*k)),
                };
                index.get(&(q.0?, q.1?, q.2?)).copied()
            };
            let (Some(a), Some(b), Some(c), Some(d)) = (cell(1, 1), cell(0, 1), cell(0, 0), cell(1, 0)) else { continue };
            let q = if bits >> 3 & 1 == 1 { [a, b, c, d] } else { [d, c, b, a] };
            idx.extend_from_slice(&[q[0], q[1], q[2], q[0], q[2], q[3]]);
        }
    }
    let pos = cells.iter().map(|c| c.1).collect();
    Skin { pos, idx }
}

fn simplify(s: &Skin, tris: usize, err: f32) -> Skin {
    let Ok(ad) = meshopt::VertexDataAdapter::new(bytemuck::cast_slice(&s.pos), 12, 0) else { return Skin { pos: s.pos.clone(), idx: s.idx.clone() } };
    let mut idx = meshopt::simplify(&s.idx, &ad, tris * 3, err, meshopt::SimplifyOptions::None, None);
    if idx.len() > tris * 4 {
        let sl = meshopt::simplify_sloppy(&s.idx, &ad, tris * 3, 0.2, None);
        if !sl.is_empty() {
            idx = sl;
        }
    }
    let mut map: HashMap<u32, u32> = HashMap::new();
    let mut pos = vec![];
    for i in idx.iter_mut() {
        *i = *map.entry(*i).or_insert_with(|| {
            pos.push(s.pos[*i as usize]);
            pos.len() as u32 - 1
        });
    }
    Skin { pos, idx }
}

/// The two bones of a vertex and the share of the second, as a float the vertex shader can take apart.
fn pack_bones(a: u8, b: u8, t: f32) -> f32 {
    (a as u32 | (b as u32) << 5 | ((t.clamp(0.0, 1.0) * 255.0).round() as u32) << 10) as f32
}
/// What a vertex is made of, which part it is on, the length of its hair (0..1 of 0.128 m) and its fur shell.
fn pack_hair(mat: u32, part: Part, fur: f32, shell: u32) -> f32 {
    (mat | (part as u32) << 3 | ((fur / 0.128).clamp(0.0, 1.0) * 255.0).round() as u32 * 64 | shell << 14) as f32
}

/// The meshes of every kind, made side by side.
pub fn all() -> Vec<Vec<Mesh>> {
    (0..KINDS).into_par_iter().map(meshes).collect()
}

/// The kind's meshes, one to a level of detail, at instance scale 1.
pub fn meshes(kind: usize) -> Vec<Mesh> {
    let p = plan(kind);
    let g = geo(&p);
    let s = body(kind, &p, &g);
    let unit = p.height / p.scale;
    let hl = p.head_len;
    // the grid: fine over the head and the feet, wider over the trunk
    let muz = g.j[J::Muzzle as usize];
    let poll = g.j[J::Poll as usize];
    let ear = p.ear[0];
    let fine = hl * 0.0155;
    let (hy0, hy1) = (muz.y.min(poll.y) - 0.36 * hl, poll.y + 0.22 * hl + ear);
    let top = p.trunk.iter().map(|t| t[1]).fold(hy1, f32::max) + 0.12;
    let xs = axis(-0.42, 0.42, 0.017, &[(-0.24 * hl, 0.24 * hl, fine), (-0.14, 0.14, 0.0078)]);
    let ys = axis(-0.03, top, 0.016, &[(hy0, hy1, fine * 1.1), (-0.03, 0.13, 0.0072)]);
    let zs = axis(p.trunk[0][0] - 0.40, muz.z.max(p.trunk[p.trunk.len() - 1][0]) + 0.16, 0.0165, &[(poll.z - 0.20 * hl, muz.z + 0.05, fine), (-0.55, -0.34, 0.0095), (0.26, 0.40, 0.0085)]);
    let raw = nets(&s, &xs, &ys, &zs);
    let mut out = vec![];
    for (lod, tris) in TRIS.iter().enumerate() {
        let sk = simplify(&raw, *tris, [0.0006, 0.008, 0.04, 0.12][lod]);
        let mut m = Mesh::default();
        skin(&mut m, &s, &sk, kind, &p, &g, lod as u32, 0, unit);
        horns(&mut m, kind, &p, &g, lod as u32, unit);
        eyes(&mut m, kind, &p, &g, lod as u32, unit);
        if lod == 0 {
            let sh = simplify(&raw, SHELL_TRIS, 0.012);
            for l in 1..=SHELLS {
                skin(&mut m, &s, &sh, kind, &p, &g, 0, l, unit);
            }
        }
        out.push(m);
    }
    out
}

#[allow(clippy::too_many_arguments)]
fn skin(m: &mut Mesh, s: &Sculpt, sk: &Skin, kind: usize, p: &Plan, g: &Geo, lod: u32, shell: u32, unit: f32) {
    let ne = [0.0035, 0.006, 0.012, 0.022][lod as usize];
    struct V {
        n: Vec3,
        col: Vec3,
        ao: f32,
        bones: f32,
        hit: Hit,
        fur: f32,
    }
    let vs: Vec<V> = sk
        .pos
        .par_iter()
        .map(|&q| {
            let of = s.near(q, 0.07, &s.all);
            let n = s.normal(q, ne, &of);
            let hit = s.hit(q, &of);
            // (occlusion: how much closer the surface is than open air along the normal)
            let mut occ = 0.0;
            for (i, r) in [0.02f32, 0.045, 0.09, 0.16].iter().enumerate() {
                occ += (r - s.dist_of(q + n * *r, &of)).max(0.0) / r * [0.35, 0.3, 0.2, 0.15][i];
            }
            // (and the underside sees the ground)
            let ao = (1.0 - 0.75 * occ).clamp(0.2, 1.0) * (0.86 + 0.14 * (n.y * 0.5 + 0.5));
            let (a, b, t) = s.weights(q, &of);
            let (col, fur) = coat(kind, p, g, q, n, &hit);
            V { n, col, ao, bones: pack_bones(a, b, t), hit, fur: fur * p.height }
        })
        .collect();
    let bald = |v: &V| v.fur < 0.0045 || !matches!(v.hit.mat, R_HAIR);
    let base = m.vertices.len() as u32;
    for (q, v) in sk.pos.iter().zip(&vs) {
        // the inside of the ears
        let ear_in = v.hit.part == Part::Ear && v.n.z > 0.25 && v.hit.mat == R_HAIR;
        let mat = if ear_in { R_EAR } else { v.hit.mat };
        m.vert_ex(*q * unit, v.n, v.col, 0.0, [v.bones, pack_hair(mat, v.hit.part, if bald(v) { 0.0 } else { v.fur / p.height * unit }, shell)], MAT_BEAST, v.ao, lod, kind as u32);
    }
    for t in sk.idx.chunks_exact(3) {
        if shell > 0 && t.iter().any(|&i| bald(&vs[i as usize])) {
            continue;
        }
        m.tri(base + t[0], base + t[1], base + t[2]);
    }
}

// ---------------------------------------------------------------- horns and antlers

/// Tubes of horn or bone: a path with a radius at each point, on the head's bone. Mirrored onto the right side.
struct Horn<'a> {
    m: &'a mut Mesh,
    lod: u32,
    unit: f32,
    kind: u32,
    mat: u32,
}

impl Horn<'_> {
    fn tube(&mut self, path: &[(Vec3, f32)], rings: f32, col: &dyn Fn(f32) -> Vec3) {
        let sides = [9u32, 6, 4, 3][self.lod as usize];
        let sub = [5usize, 3, 2, 1][self.lod as usize];
        // (a smooth path through the points)
        let n = path.len();
        let cr = |i: usize, t: f32| -> (Vec3, f32) {
            let at = |k: isize| path[k.clamp(0, n as isize - 1) as usize];
            let (a, b, c, d) = (at(i as isize - 1), at(i as isize), at(i as isize + 1), at(i as isize + 2));
            let f = |a: f32, b: f32, c: f32, d: f32| 0.5 * (2.0 * b + (c - a) * t + (2.0 * a - 5.0 * b + 4.0 * c - d) * t * t + (3.0 * b - a - 3.0 * c + d) * t * t * t);
            (Vec3::new(f(a.0.x, b.0.x, c.0.x, d.0.x), f(a.0.y, b.0.y, c.0.y, d.0.y), f(a.0.z, b.0.z, c.0.z, d.0.z)), f(a.1, b.1, c.1, d.1).max(0.0004))
        };
        let mut pts: Vec<(Vec3, f32, f32)> = vec![];
        for i in 0..n - 1 {
            for k in 0..sub {
                let t = k as f32 / sub as f32;
                let (p, r) = cr(i, t);
                pts.push((p, r, (i as f32 + t) / (n - 1) as f32));
            }
        }
        pts.push((path[n - 1].0, path[n - 1].1, 1.0));
        for side in [1.0f32, -1.0] {
            let mir = Vec3::new(side, 1.0, 1.0);
            let mut prev: Option<u32> = None;
            let mut fr = (pts[1].0 - pts[0].0).normalize().any_orthonormal_vector();
            for (i, (p, r, t)) in pts.iter().enumerate() {
                let d = (pts[(i + 1).min(pts.len() - 1)].0 - pts[i.saturating_sub(1)].0).normalize();
                fr = fr.reject_from(d).normalize_or(d.any_orthonormal_vector());
                let bi = d.cross(fr);
                let r = r * (1.0 + if self.lod < 2 && rings > 0.0 { 0.10 * (t * rings * std::f32::consts::TAU).sin() * (1.0 - t) } else { 0.0 });
                let first = self.m.vertices.len() as u32;
                for k in 0..sides {
                    let a = k as f32 / sides as f32 * std::f32::consts::TAU;
                    let nn = fr * a.cos() + bi * a.sin();
                    self.m.vert_ex((*p + nn * r) * mir * self.unit, nn * mir, col(*t), 0.0, [pack_bones(B_HEAD, B_HEAD, 0.0), pack_hair(self.mat, Part::Head, 0.0, 0)], MAT_BEAST, 0.95, self.lod, self.kind);
                }
                if let Some(q) = prev {
                    for k in 0..sides {
                        let e = (k + 1) % sides;
                        if side > 0.0 {
                            self.m.quad(q + k, q + e, first + e, first + k);
                        } else {
                            self.m.quad(q + k, first + k, first + e, q + e);
                        }
                    }
                }
                prev = Some(first);
            }
        }
    }
}

fn horns(m: &mut Mesh, kind: usize, p: &Plan, g: &Geo, lod: u32, unit: f32) {
    let hl = p.head_len;
    let poll = g.j[J::Poll as usize];
    // (a point by its place on the head: along, up, out, in head lengths)
    let h = |s: f32, u: f32, x: f32| poll + g.head_ax * s * hl + g.head_up * u * hl + Vec3::X * x * hl;
    // (and one in the open: forward, up, out from the root, in head lengths, whatever way the head points)
    let mut b = Horn { m, lod, unit, kind: kind as u32, mat: R_HORN };
    let mix = |a: [f32; 3], c: [f32; 3], t: f32| Vec3::from(a).lerp(Vec3::from(c), t.clamp(0.0, 1.0));
    match kind {
        ANTELOPE => {
            // a gazelle's: ringed, sweeping back in an S and forward again at the tips
            let r = h(0.20, 0.15, 0.075);
            let o = |z: f32, y: f32, x: f32| r + Vec3::new(x, y, z) * hl;
            b.tube(&[(o(0.02, -0.12, -0.02), 0.040 * hl), (r, 0.041 * hl), (o(-0.02, 0.22, 0.02), 0.038 * hl), (o(-0.14, 0.50, 0.07), 0.031 * hl), (o(-0.24, 0.78, 0.09), 0.021 * hl), (o(-0.24, 1.00, 0.08), 0.011 * hl), (o(-0.19, 1.12, 0.06), 0.002 * hl)], 14.0, &|t| mix([0.17, 0.14, 0.11], [0.06, 0.05, 0.045], t));
        }
        BISON => {
            let r = h(0.10, 0.10, 0.24);
            let o = |z: f32, y: f32, x: f32| r + Vec3::new(x, y, z) * hl;
            b.tube(&[(r, 0.080 * hl), (o(0.0, 0.02, 0.15), 0.074 * hl), (o(0.02, 0.13, 0.27), 0.058 * hl), (o(0.04, 0.31, 0.29), 0.034 * hl), (o(0.05, 0.45, 0.22), 0.004 * hl)], 5.0, &|t| mix([0.24, 0.21, 0.18], [0.045, 0.04, 0.038], t * 1.6));
        }
        GNU => {
            let r = h(0.06, 0.10, 0.02);
            let o = |z: f32, y: f32, x: f32| r + Vec3::new(x, y, z) * hl;
            b.tube(&[(r, 0.074 * hl), (o(0.03, 0.0, 0.17), 0.062 * hl), (o(0.06, -0.07, 0.38), 0.045 * hl), (o(0.05, 0.03, 0.56), 0.036 * hl), (o(0.02, 0.24, 0.57), 0.024 * hl), (o(0.0, 0.38, 0.45), 0.003 * hl)], 4.0, &|t| mix([0.26, 0.24, 0.21], [0.07, 0.065, 0.06], t * 1.8));
        }
        MUSK_OX => {
            // a broad pale boss over the brow, down close by the cheeks, hooked out and up
            let r = h(0.09, 0.225, 0.035);
            let o = |z: f32, y: f32, x: f32| r + Vec3::new(x, y, z) * hl;
            b.tube(&[(r, 0.090 * hl), (o(0.0, -0.03, 0.15), 0.088 * hl), (o(0.0, -0.24, 0.27), 0.060 * hl), (o(0.06, -0.50, 0.31), 0.044 * hl), (o(0.19, -0.58, 0.39), 0.030 * hl), (o(0.31, -0.44, 0.47), 0.003 * hl)], 3.0, &|t| if t > 0.8 { mix([0.62, 0.56, 0.45], [0.07, 0.06, 0.05], (t - 0.8) * 8.0) } else { mix([0.50, 0.44, 0.35], [0.62, 0.56, 0.45], t) });
        }
        GOAT => {
            let r = h(0.16, 0.14, 0.075);
            let o = |z: f32, y: f32, x: f32| r + Vec3::new(x, y, z) * hl;
            b.tube(&[(o(0.03, -0.12, -0.02), 0.056 * hl), (r, 0.056 * hl), (o(-0.03, 0.22, 0.02), 0.044 * hl), (o(-0.13, 0.46, 0.05), 0.027 * hl), (o(-0.29, 0.66, 0.08), 0.003 * hl)], 6.0, &|_| Vec3::new(0.055, 0.05, 0.048));
        }
        SMALL_DEER => {
            b.mat = R_ANTLER;
            let r = h(0.15, 0.15, 0.10);
            let o = |z: f32, y: f32, x: f32| r + Vec3::new(x, y, z) * hl;
            b.tube(&[(r, 0.034 * hl), (o(-0.09, 0.16, 0.02), 0.029 * hl), (o(-0.17, 0.33, 0.05), 0.020 * hl), (o(-0.18, 0.45, 0.02), 0.003 * hl)], 0.0, &|t| mix([0.36, 0.29, 0.21], [0.74, 0.68, 0.58], t));
        }
        0 | ELK | CARIBOU => {
            b.mat = R_ANTLER;
            let r = h(0.13, 0.14, 0.10);
            let o = |z: f32, y: f32, x: f32| r + Vec3::new(x, y, z) * hl;
            let col = |t: f32| match kind {
                CARIBOU => mix([0.44, 0.38, 0.30], [0.74, 0.69, 0.60], t),
                _ => mix([0.30, 0.235, 0.17], [0.76, 0.71, 0.61], t * t),
            };
            let tine = |b: &mut Horn, a: Vec3, c: Vec3, e: Vec3, rr: f32| {
                if lod < 3 {
                    b.tube(&[(a, rr * hl), (c, rr * 0.80 * hl), (e, 0.003 * hl)], 0.0, &|t| col(0.35 + 0.65 * t));
                }
            };
            if kind == 0 {
                // white-tail: beams that rise, then curl forward over the face, the tines standing on them
                b.tube(&[(r, 0.046 * hl), (o(-0.10, 0.16, 0.10), 0.040 * hl), (o(-0.22, 0.42, 0.30), 0.037 * hl), (o(-0.10, 0.62, 0.47), 0.032 * hl), (o(0.18, 0.70, 0.48), 0.024 * hl), (o(0.40, 0.74, 0.34), 0.003 * hl)], 0.0, &col);
                tine(&mut b, o(-0.07, 0.12, 0.08), o(-0.02, 0.24, 0.08), o(0.02, 0.36, 0.07), 0.022);
                tine(&mut b, o(-0.20, 0.50, 0.38), o(-0.20, 0.72, 0.40), o(-0.12, 0.96, 0.38), 0.024);
                tine(&mut b, o(-0.02, 0.65, 0.48), o(-0.01, 0.82, 0.50), o(0.05, 1.00, 0.47), 0.022);
                tine(&mut b, o(0.18, 0.70, 0.48), o(0.19, 0.80, 0.49), o(0.23, 0.92, 0.47), 0.018);
            } else if kind == ELK {
                // elk: long beams sweeping back over the withers, six points forward and up
                b.tube(&[(r, 0.056 * hl), (o(-0.12, 0.28, 0.18), 0.050 * hl), (o(-0.40, 0.72, 0.48), 0.045 * hl), (o(-0.72, 1.20, 0.68), 0.040 * hl), (o(-1.06, 1.62, 0.72), 0.028 * hl), (o(-1.42, 1.88, 0.62), 0.003 * hl)], 0.0, &col);
                tine(&mut b, o(-0.03, 0.08, 0.06), o(0.24, 0.12, 0.16), o(0.50, 0.38, 0.20), 0.032);
                tine(&mut b, o(-0.08, 0.20, 0.13), o(0.16, 0.30, 0.28), o(0.40, 0.62, 0.36), 0.030);
                tine(&mut b, o(-0.34, 0.64, 0.43), o(-0.12, 0.80, 0.58), o(0.06, 1.10, 0.66), 0.028);
                tine(&mut b, o(-0.62, 1.05, 0.63), o(-0.44, 1.36, 0.76), o(-0.36, 1.76, 0.80), 0.034);
                tine(&mut b, o(-0.94, 1.48, 0.72), o(-0.86, 1.74, 0.76), o(-0.86, 2.02, 0.74), 0.026);
            } else {
                // caribou: a long backward bow turned up and forward, a shovel over the face, points at the top
                b.tube(&[(r, 0.052 * hl), (o(-0.20, 0.26, 0.18), 0.045 * hl), (o(-0.52, 0.68, 0.44), 0.040 * hl), (o(-0.62, 1.20, 0.62), 0.036 * hl), (o(-0.38, 1.66, 0.62), 0.032 * hl), (o(-0.02, 1.92, 0.50), 0.004 * hl)], 0.0, &col);
                tine(&mut b, o(-0.02, 0.06, 0.03), o(0.24, 0.14, 0.02), o(0.50, 0.36, 0.0), 0.030);
                tine(&mut b, o(0.24, 0.14, 0.02), o(0.36, 0.14, 0.05), o(0.52, 0.20, 0.09), 0.026);
                tine(&mut b, o(-0.18, 0.24, 0.17), o(0.06, 0.42, 0.24), o(0.28, 0.76, 0.24), 0.030);
                tine(&mut b, o(0.06, 0.42, 0.24), o(0.18, 0.50, 0.32), o(0.38, 0.60, 0.38), 0.020);
                tine(&mut b, o(-0.61, 1.02, 0.58), o(-0.76, 1.08, 0.62), o(-0.90, 1.22, 0.64), 0.022);
                tine(&mut b, o(-0.50, 1.50, 0.63), o(-0.48, 1.72, 0.70), o(-0.36, 1.98, 0.74), 0.026);
                tine(&mut b, o(-0.28, 1.76, 0.60), o(-0.24, 1.94, 0.64), o(-0.12, 2.16, 0.64), 0.022);
            }
        }
        _ => {}
    }
}

/// The eyeballs, set behind the lids.
fn eyes(m: &mut Mesh, kind: usize, p: &Plan, g: &Geo, lod: u32, unit: f32) {
    let (nu, nv) = [(14u32, 9u32), (9, 6), (5, 4), (0, 0)][lod as usize];
    if nu == 0 {
        return;
    }
    let [s, u, x, r] = p.eye;
    let hl = p.head_len;
    let col = match kind {
        WOLF => Vec3::new(0.62, 0.42, 0.12),
        CAT => Vec3::new(0.66, 0.44, 0.14),
        _ => Vec3::new(0.10, 0.06, 0.04),
    };
    for side in [1.0f32, -1.0] {
        let c = g.j[J::Poll as usize] + g.head_ax * s * hl + g.head_up * u * hl + Vec3::X * side * (x - r * 0.28) * hl;
        // (the pole looks out along the eye's axis: a hunter's forward, a grazer's to the side)
        let look = (Vec3::X * side + g.head_ax * if matches!(kind, WOLF | CAT) { 1.5 } else { 0.30 } + g.head_up * 0.12).normalize();
        let (a, b) = look.any_orthonormal_pair();
        let base = m.vertices.len() as u32;
        for j in 0..=nv {
            let th = j as f32 / nv as f32 * std::f32::consts::PI;
            for i in 0..nu {
                let ph = i as f32 / nu as f32 * std::f32::consts::TAU;
                let n = look * th.cos() + (a * ph.cos() + b * ph.sin()) * th.sin();
                // (the pupil: how far from the pole, in the alpha-free red channel's place, see bz_material)
                m.vert_ex((c + n * r * 1.0 * hl) * unit, n, col, 0.0, [pack_bones(B_HEAD, B_HEAD, 0.0), pack_hair(R_EYE, Part::Head, 0.128 * (th / std::f32::consts::PI), 0)], MAT_BEAST, 1.0, lod, kind as u32);
            }
        }
        for j in 0..nv {
            for i in 0..nu {
                let e = (i + 1) % nu;
                let (q, w) = (base + j * nu, base + (j + 1) * nu);
                m.quad(q + i, w + i, w + e, q + e);
            }
        }
    }
}

// ---------------------------------------------------------------- coats

fn step(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// The colour of the coat at a point (as one sees it, not linear) and the length of the hair there (withers heights).
/// A zebra's colour is its pattern instead: red how much coat there is (0 bare black skin), green and blue the phase
/// of its stripes in 16 bits, which the shader turns into edges as sharp as the picture allows.
fn coat(kind: usize, p: &Plan, g: &Geo, q: Vec3, n: Vec3, hit: &Hit) -> (Vec3, f32) {
    let c3 = Vec3::new;
    let j = |a: J| g.j[a as usize];
    let hl = p.head_len;
    match hit.mat {
        R_HOOF => return (if kind == WOLF { c3(0.10, 0.09, 0.08) } else { c3(0.115, 0.10, 0.088) }, 0.0),
        R_NOSE => return (if kind == CAT { c3(0.36, 0.22, 0.19) } else { c3(0.055, 0.05, 0.05) }, 0.0),
        _ => {}
    }
    let part = hit.part;
    let mane = part == Part::Mane;
    // where on the head: along, up (head lengths)
    let d = (q - j(J::Poll)) / hl;
    let (hs, hu, hx) = (d.dot(g.head_ax), d.dot(g.head_up), d.x.abs());
    let head = part == Part::Head || (mane && hs > 0.0 && d.length() < 1.4 && kind != ELK && kind != CARIBOU && kind != WOLF);
    // how high on the trunk: 0 the belly line .. 1 the back
    let sec = Loft { o: Vec3::ZERO, ax: Vec3::Z, up: Vec3::Y, s: p.trunk.clone(), taper: Vec2::ZERO }.at(q.z);
    let rel = (q.y - sec[2]) / (sec[1] - sec[2]).max(0.05);
    let leg = matches!(part, Part::Fore | Part::Hind);
    let knee = if part == Part::Fore { j(J::Carpus).y } else { j(J::Hock).y };
    // 0 above the knee or hock .. 1 at the foot
    let low = if leg { step(knee + 0.10, knee - 0.04, q.y) } else { 0.0 };
    // the inside of a leg, the underside of the trunk and the neck
    let inner = if leg { step(0.15, 0.75, -n.x * q.x.signum()) } else { 0.0 };
    let under = step(-0.15, -0.75, n.y);
    let nl = (j(J::Poll) - j(J::Neck)).length();
    let nax = (j(J::Poll) - j(J::Neck)) / nl;
    let nt = (q - j(J::Neck)).dot(nax) / nl;
    // the throat side of the neck
    let throat = if matches!(part, Part::Neck | Part::Mane) { step(0.25, 0.85, -n.dot(nax.cross(Vec3::X))) } else { 0.0 };
    let rump = step(p.trunk[1][0] + 0.09, p.trunk[1][0] + 0.02, q.z) * step(-0.35, -0.8, n.z);
    let ear = part == Part::Ear;
    let ear_t = ((q - Vec3::new(j(J::Ear).x * q.x.signum(), j(J::Ear).y, j(J::Ear).z)).length() / p.ear[0]).clamp(0.0, 1.2);
    let muzzle = if head { step(0.80, 0.93, hs) } else { 0.0 };
    let nose = if head { step(0.925, 0.965, hs) * step(-0.10, -0.02, hu) } else { 0.0 };
    let eye = if head { (c3(hs, hu, hx) - c3(p.eye[0], p.eye[1], p.eye[2])).length() / p.eye[3] } else { 9.0 };
    let black = c3(0.055, 0.050, 0.048);
    // hair: short on the face and the legs, longer over the body
    let short = if head { step(1.0, 0.15, hs) * 0.4 + 0.12 } else if leg { 0.55 - 0.40 * low } else if ear { 0.25 } else { 1.0 };
    let bare = 1.0 - nose;
    let mut c;
    let mut fur;
    match kind {
        ZEBRA => {
            // stripes: upright on the barrel, fanning over the haunch into level bands, rings on the legs, along
            // the neck's slope, fine on the face
            let hipc = Vec2::new(-0.16, 0.36);
            let v = Vec2::new(q.z, q.y) - hipc;
            let ang = (-v.x).atan2(v.y);
            let barrel = -q.z * 13.5;
            let hind = -hipc.x * 13.5 + ang.max(0.0) * 6.6 + if ang > 1.5708 { (hipc.y - q.y).max(0.0) * 19.0 - (ang - 1.5708) * 6.6 } else { 0.0 };
            // (over the shoulder they fan from upright to square across the neck, about the withers)
            let wi = Vec2::new(0.27, 1.02);
            let w = Vec2::new(q.z, q.y) - wi;
            let na = nax.y.atan2(nax.z).min(1.2); // the neck's slope: as far as they turn
            let fa = w.x.atan2(-w.y).max(0.0);
            let along = w.x * nax.z + w.y * nax.y;
            let fore = -wi.x * 13.5 - fa.min(na) * 4.4 - if fa > na || w.y > 0.0 { along.max(0.0) * 17.0 } else { 0.0 };
            let trunk = if q.z < hipc.x { hind } else if q.z > wi.x { fore } else { barrel };
            // (rings on the forelegs, in step with the stripes above them)
            let ez = j(J::Elbow).z;
            let ring = -ez * 13.5 - 0.6 - (q.y - 0.50) * 21.0;
            let poll = -wi.x * 13.5 - na * 4.4 - (Vec2::new(j(J::Poll).z, j(J::Poll).y) - wi).dot(Vec2::new(nax.z, nax.y)) * 17.0;
            let face = poll - hs * 7.5 - hx * 9.0 * step(0.75, 0.3, hs) + hu * 7.0;
            let phase = match part {
                Part::Fore => trunk + (ring - trunk) * step(0.56, 0.46, q.y),
                Part::Head => trunk + (face - trunk) * step(-0.05, 0.14, hs),
                Part::Ear => poll - ear_t * 2.6,
                Part::Tail => q.y * 26.0 - 20.0,
                _ => trunk,
            } + 0.16 * (q.y * 23.0 + q.z * 9.0).sin() + 0.12 * (q.z * 31.0 - q.y * 11.0 + q.x * 14.0).sin();
            let f = ((phase + 30.0) / 60.0).clamp(0.0, 1.0) * 65535.0;
            let hi = (f / 256.0).floor();
            let tuft = if part == Part::Tail { step(j(J::TailMid).y - 0.08, j(J::TailMid).y - 0.18, q.y) } else { 0.0 };
            let coat = (1.0 - muzzle).min(1.0 - tuft).min(step(0.9, 1.25, eye));
            // (red: 1 striped; 0.5 white, no stripes: the belly)
            let belly = if part == Part::Trunk { under * step(0.25, 0.10, rel) } else { inner * 0.8 * step(0.45, 0.60, q.y) };
            let r = if coat < 0.5 { 0.5 * coat } else { 1.0 - 0.45 * belly };
            return (c3(r, hi / 255.0, (f - hi * 256.0) / 255.0), 0.010 * short * bare * if mane { 2.0 } else { 1.0 });
        }
        ANTELOPE => {
            let fawn = c3(0.56, 0.40, 0.25);
            let white = c3(0.90, 0.88, 0.84);
            c = fawn.lerp(c3(0.62, 0.47, 0.32), step(0.7, 0.5, rel));
            if part == Part::Trunk || part == Part::Fore || part == Part::Hind {
                // the white belly with the dark band above it, from the elbow to the flank
                let line = 0.36 + 0.05 * step(0.0, -0.3, q.z);
                let on = step(-0.36, -0.28, q.z) * step(0.34, 0.24, q.z);
                if part == Part::Trunk {
                    c = c.lerp(white, step(line + 0.03, line - 0.02, rel));
                    c = c.lerp(c3(0.13, 0.085, 0.06), on * step(line - 0.015, line + 0.02, rel) * step(line + 0.20, line + 0.15, rel));
                    // (a paler stripe above the band)
                    c = c.lerp(c3(0.68, 0.54, 0.39), 0.6 * on * step(line + 0.17, line + 0.21, rel) * step(line + 0.33, line + 0.25, rel));
                }
                c = c.lerp(white, inner * 0.9);
                c = c.lerp(c3(0.63, 0.49, 0.34), low * 0.6);
            }
            // the white rump edged with black, the black tail
            c = c.lerp(white, rump * step(0.13, 0.10, q.x.abs()));
            if part == Part::Tail { c = c.lerp(black, step(j(J::Tail).y - 0.02, j(J::Tail).y - 0.07, q.y)); }
            c = c.lerp(white, throat * step(0.75, 1.0, nt) * 0.8);
            if head {
                // a rufous blaze, white from the eye to the muzzle, the dark cheek stripe below it
                let e = p.eye;
                let along = (hs - e[0]) / (0.88 - e[0]);
                let lu = e[1] - 0.02 - along * (e[1] + 0.075);
                c = c.lerp(c3(0.45, 0.26, 0.14), step(0.10, 0.06, hx) * step(0.25, 0.35, hs));
                c = c.lerp(white, step(0.045, 0.028, (hu - lu - 0.045).abs()) * step(0.05, 0.08, hx) * step(-0.22, 0.05, along) * step(1.0, 0.9, along));
                c = c.lerp(c3(0.12, 0.075, 0.05), step(0.036, 0.022, (hu - lu + 0.025).abs()) * step(0.05, 0.09, hx) * step(0.0, 0.1, along) * step(0.98, 0.85, along));
                c = c.lerp(white, step(-0.12, -0.17, hu) * step(0.35, 0.5, hs));
                c = c.lerp(white, step(1.7, 1.35, eye));
            }
            if ear { c = c.lerp(c3(0.30, 0.21, 0.14), step(0.75, 1.0, ear_t)); }
            fur = 0.011 * short;
        }
        BISON => {
            // light brown and short-haired behind, the forehand deep in dark wool
            let fore = step(-0.10, 0.12, q.z + (q.y - 0.7) * 0.25);
            c = c3(0.262, 0.190, 0.136).lerp(c3(0.140, 0.099, 0.072), fore);
            c = c.lerp(c3(0.250, 0.184, 0.126), 0.6 * step(0.80, 1.0, rel) * step(-0.3, 0.1, q.z) * step(0.42, 0.2, q.z));
            fur = 0.010 + 0.018 * fore;
            if leg { c = c.lerp(c3(0.12, 0.085, 0.065), step(0.45, 0.25, q.y)); fur = fur.min(0.022) * (1.0 - 0.7 * low); }
            if part == Part::Neck { c = c3(0.17, 0.115, 0.078); fur = 0.026; }
            if head { c = c3(0.155, 0.108, 0.076); fur = 0.004 + 0.012 * step(0.55, 0.2, hs); }
            if mane { c = c3(0.125, 0.086, 0.062); fur = if head { 0.030 } else { 0.040 }; }
            if part == Part::Tail { c = c.lerp(c3(0.09, 0.06, 0.045), step(j(J::TailMid).y, j(J::TailMid).y - 0.1, q.y)); fur = 0.012; }
            c *= 1.0 - 0.25 * under;
        }
        GNU => {
            let slate = c3(0.355, 0.325, 0.295);
            c = slate.lerp(c3(0.29, 0.26, 0.235), step(-0.2, 0.25, q.z));
            // the brindle: dark upright bands over the forehand
            let b = ((q.z * 19.0 + (q.y - 0.7) * 2.5).sin() * 0.5 + 0.5).powf(2.0);
            if matches!(part, Part::Trunk | Part::Neck) { c = c.lerp(c3(0.125, 0.11, 0.10), 0.85 * b * step(-0.18, 0.12, q.z) * step(0.18, 0.4, rel.max(if part == Part::Neck { 1.0 } else { 0.0 }))); }
            if leg { c = c.lerp(c3(0.30, 0.245, 0.195), step(knee + 0.16, knee, q.y)); }
            if head { c = c3(0.095, 0.085, 0.08).lerp(slate * 0.85, step(0.24, 0.10, hs)); }
            if mane { c = black * 1.3; }
            if part == Part::Neck { c = c.lerp(c3(0.50, 0.44, 0.36), throat * 0.7); }
            if part == Part::Tail { c = black; }
            c *= 1.0 - 0.3 * under;
            fur = if mane || throat > 0.6 { 0.034 } else { 0.0085 * short };
            if part == Part::Tail { fur = 0.030; }
        }
        MUSK_OX => {
            c = c3(0.185, 0.128, 0.085).lerp(c3(0.25, 0.17, 0.105), step(0.45, 0.1, rel));
            // the pale saddle behind the hump, pale stockings, the grey muzzle
            if part == Part::Trunk { c = c.lerp(c3(0.52, 0.42, 0.30), 0.9 * step(0.72, 0.92, rel) * step(-0.42, -0.22, q.z) * step(0.20, 0.02, q.z)); }
            if leg { c = c.lerp(c3(0.60, 0.53, 0.43), step(0.26, 0.20, q.y)); }
            if head { c = c3(0.17, 0.118, 0.08).lerp(c3(0.50, 0.45, 0.39), step(0.72, 0.88, hs)); }
            fur = if leg && q.y < 0.24 { 0.007 } else if head { 0.012 + 0.03 * step(0.6, 0.25, hs) } else { 0.050 + 0.045 * step(0.5, 0.1, rel) };
            if mane { fur = 0.065; }
        }
        ASS => {
            // the wild ass: fawn grey above, white below in a sharp line, a dark line down the back, barred legs
            let dun = c3(0.60, 0.51, 0.42);
            let white = c3(0.88, 0.85, 0.79);
            c = dun;
            if part == Part::Trunk { c = c.lerp(white, step(0.36, 0.28, rel - 0.10 * step(0.05, 0.25, q.z))); }
            if part == Part::Trunk || part == Part::Tail { c = c.lerp(c3(0.24, 0.18, 0.14), step(0.020, 0.011, q.x.abs()) * step(0.8, 0.9, rel)); }
            c = c.lerp(white, inner);
            if leg {
                c = c.lerp(white, step(knee + 0.18, knee, q.y) * 0.75);
                c = c.lerp(c3(0.22, 0.17, 0.14), 0.75 * step(0.55, 0.85, (q.y * 125.0).sin()) * step(knee + 0.10, knee + 0.02, q.y) * step(0.12, 0.16, q.y) * (1.0 - inner));
            }
            c = c.lerp(white, throat * 0.7);
            if mane { c = c3(0.20, 0.155, 0.125); }
            if head { c = c.lerp(white, step(0.68, 0.80, hs).max(step(1.9, 1.4, eye))).lerp(c3(0.20, 0.17, 0.16), step(0.90, 0.96, hs)); }
            if ear { c = c.lerp(c3(0.20, 0.155, 0.125), step(0.78, 0.98, ear_t)); }
            if part == Part::Tail { c = c.lerp(c3(0.17, 0.13, 0.105), step(j(J::TailMid).y, j(J::TailMid).y - 0.12, q.y)); }
            fur = if mane { 0.018 } else { 0.011 * short };
        }
        GOAT => {
            c = c3(0.93, 0.915, 0.875).lerp(c3(0.88, 0.84, 0.76), step(0.35, 0.0, rel) * 0.7);
            fur = if leg && q.y < knee { 0.008 } else if head { 0.012 + 0.025 * step(0.55, 0.2, hs) } else { 0.045 + 0.030 * step(0.5, 0.1, rel) };
            if mane { fur = 0.060; }
        }
        WOLF => {
            // grizzled: a dark saddle and tail tip over tawny grey flanks, cream below, on the cheeks and the legs
            let grey = c3(0.47, 0.42, 0.36);
            let cream = c3(0.80, 0.74, 0.64);
            let dark = c3(0.20, 0.18, 0.165);
            let back = if part == Part::Trunk { step(0.55, 0.92, rel) } else if part == Part::Neck { step(-0.1, 0.8, n.dot(nax.cross(Vec3::X))) } else { 0.0 };
            c = grey.lerp(dark, 0.75 * back);
            if part == Part::Trunk { c = c.lerp(cream, step(0.34, 0.10, rel)); }
            if leg { c = c.lerp(cream, 0.35 + 0.5 * inner + 0.3 * low); c = c.lerp(c3(0.50, 0.38, 0.27), 0.35 * (1.0 - inner) * (1.0 - low)); }
            c = c.lerp(cream, 0.85 * throat);
            if mane { c = c.lerp(cream, 0.35); }
            if part == Part::Tail { let t = (j(J::Tail) - q).length() / p.tail[0]; c = c.lerp(dark, step(0.72, 0.95, t)).lerp(cream, 0.5 * step(0.0, -0.8, n.z * -1.0) * step(0.8, 0.5, t)); }
            if head {
                // the brow grey, the muzzle's sides, cheeks and chin cream, the bridge of the nose tawny
                c = grey.lerp(dark, 0.35 * step(0.05, 0.14, hu));
                c = c.lerp(c3(0.52, 0.40, 0.28), step(0.42, 0.55, hs) * step(0.075, 0.045, hx));
                c = c.lerp(cream, 0.9 * step(0.045, -0.03, hu) * step(0.05, 0.10, hx + 0.12 * step(-0.05, -0.12, hu)));
                c = c.lerp(cream, 0.7 * step(0.05, 0.02, (hu - p.eye[1] - 0.085).abs()) * step(0.12, 0.05, (hs - 0.36).abs()) * step(0.05, 0.08, hx));
                c = c.lerp(black, step(1.75, 1.15, eye));
            }
            if ear { c = c3(0.40, 0.33, 0.26).lerp(dark, step(0.6, 1.0, ear_t)); }
            fur = if head { 0.008 + 0.03 * step(0.35, 0.0, hs) } else if leg { 0.030 - 0.024 * low } else if ear { 0.010 } else { 0.044 };
            if mane || part == Part::Neck { fur = 0.055; }
            if part == Part::Tail { fur = 0.055; }
        }
        CAT => {
            // a lioness: tawny gold, cream below, black behind the ears, at the lips and in the tail's tuft
            let gold = c3(0.68, 0.50, 0.305);
            let cream = c3(0.88, 0.80, 0.66);
            c = gold.lerp(c3(0.58, 0.41, 0.24), 0.5 * step(0.75, 1.0, rel));
            if part == Part::Trunk { c = c.lerp(cream, 0.8 * step(0.30, 0.05, rel)); }
            c = c.lerp(cream, 0.75 * inner + 0.5 * throat);
            if leg { c = c.lerp(cream, 0.3 * low); }
            if part == Part::Tail { c = c.lerp(black * 1.4, step(j(J::TailMid).y - 0.16, j(J::TailMid).y - 0.24, q.y)); }
            if head {
                c = c.lerp(cream, 0.9 * step(0.02, -0.05, hu) * step(0.55, 0.68, hs));
                c = c.lerp(cream, 0.75 * step(-0.12, -0.2, hu));
                c = c.lerp(cream, 0.6 * step(2.6, 1.8, eye) * step(0.0, 0.03, (hu - p.eye[1]).abs()));
                c = c.lerp(black, step(1.65, 1.2, eye));
                // (the dark roots of the whiskers, the lips)
                c = c.lerp(c3(0.30, 0.21, 0.14), 0.5 * step(0.3, 0.8, ((hs * 95.0).sin() * (hu * 120.0).sin()).abs()) * step(0.80, 0.84, hs) * step(-0.12, -0.08, hu) * step(0.03, -0.01, hu) * step(0.09, 0.12, hx));
                c = c.lerp(black, step(0.022, 0.010, (hu + 0.128).abs()) * step(0.70, 0.76, hs));
            }
            if ear { c = c.lerp(black * 1.4, step(0.35, 0.6, ear_t) * step(0.1, -0.3, n.z)); }
            fur = 0.013 * short;
            if part == Part::Tail { fur = 0.012; }
        }
        _ => {
            // the deer: each with its own ground, belly, neck and rump
            let (ground, belly, neck, rumpc, lowc, len) = match kind {
                ELK => (c3(0.52, 0.385, 0.255), c3(0.33, 0.235, 0.16), c3(0.235, 0.155, 0.10), c3(0.83, 0.72, 0.53), c3(0.235, 0.165, 0.115), 0.016),
                SMALL_DEER => (c3(0.52, 0.29, 0.145), c3(0.78, 0.66, 0.51), c3(0.46, 0.25, 0.125), c3(0.70, 0.52, 0.35), c3(0.31, 0.19, 0.115), 0.016),
                CARIBOU => (c3(0.395, 0.325, 0.255), c3(0.80, 0.76, 0.68), c3(0.80, 0.76, 0.69), c3(0.88, 0.85, 0.79), c3(0.215, 0.165, 0.125), 0.030),
                _ => (c3(0.455, 0.325, 0.215), c3(0.86, 0.82, 0.75), c3(0.42, 0.30, 0.20), c3(0.88, 0.84, 0.77), c3(0.45, 0.335, 0.225), 0.018),
            };
            c = ground.lerp(ground * 0.78, step(0.72, 1.0, rel) * 0.8);
            if part == Part::Trunk { c = c.lerp(belly, step(0.24, 0.08, rel) * if kind == ELK { 0.9 } else { 1.0 }); }
            if kind == CARIBOU && part == Part::Trunk {
                // (a pale band along the flank over a dark one, the pale mane running onto the shoulder)
                c = c.lerp(c3(0.62, 0.55, 0.46), 0.55 * step(0.12, 0.03, (rel - 0.44).abs()));
                c = c.lerp(neck, step(0.30, 0.44, q.z));
            }
            if matches!(part, Part::Neck | Part::Mane) {
                c = c.lerp(neck, if matches!(kind, ELK | CARIBOU) { step(-0.15, 0.25, nt) } else { 0.6 });
                if kind == 0 { c = c.lerp(rumpc, throat * step(0.72, 0.92, nt)); }
            }
            c = c.lerp(rumpc, rump * if kind == SMALL_DEER { 0.4 } else { 1.0 });
            if leg { c = c.lerp(belly, inner * 0.8 * step(knee - 0.1, knee + 0.1, q.y)).lerp(lowc, step(knee + 0.18, knee, q.y)); }
            if kind == CARIBOU && leg { c = c.lerp(rumpc, 0.8 * step(0.10, 0.07, q.y)); }
            if part == Part::Tail { c = if n.y < -0.1 || (n.z < -0.2 && n.y < 0.25 && kind != 0) { rumpc } else { ground * 0.85 }; }
            if head {
                c = match kind {
                    ELK => c3(0.27, 0.185, 0.125),
                    CARIBOU => c3(0.40, 0.335, 0.27),
                    _ => ground * 1.02,
                };
                // the face greyer, a dark forehead, pale rings at the eye and behind the black nose, a white chin
                c = c.lerp(c * 0.62, 0.7 * step(0.13, 0.06, hx) * step(0.42, 0.22, hs));
                let g2 = Vec3::splat(c.element_sum() / 3.0);
                c = c.lerp(g2 * 1.05, 0.4 * step(0.4, 0.7, hs));
                if kind != ELK {
                    c = c.lerp(rumpc, 0.65 * step(2.1, 1.5, eye));
                    c = c.lerp(rumpc, 0.75 * step(0.80, 0.86, hs) * step(0.95, 0.90, hs));
                }
                c = c.lerp(rumpc, 0.85 * step(-0.10, -0.15, hu) * step(0.62, 0.74, hs));
                c = c.lerp(black, step(1.45, 1.15, eye));
            }
            if ear { c = c.lerp(ground * 0.45, step(0.80, 1.05, ear_t) * 0.8); }
            fur = len * short;
            if matches!(kind, ELK | CARIBOU) && matches!(part, Part::Neck | Part::Mane) { fur = if mane || throat > 0.4 { 0.055 } else { 0.030 }; }
            if part == Part::Tail { fur = 0.030; }
        }
    }
    // the bare black skin of the nose
    if !matches!(kind, WOLF | CAT) {
        let k = if kind == CARIBOU || kind == GOAT { 0.75 } else { 1.0 };
        c = c.lerp(black, nose * k);
        if matches!(kind, BISON | GNU) { c = c.lerp(black, step(0.86, 0.93, hs) * head as u32 as f32); }
        fur *= bare;
    }
    // (none on the lids, little round the nostrils)
    if head { fur *= step(1.0, 1.7, eye); }
    (c, fur)
}

// ---------------------------------------------------------------- the rig

/// How a kind moves (veg.wgsl bz_pose). Lengths are in withers heights, speeds in metres a second.
struct Gait {
    /// stride of a walk, a trot, a gallop
    stride: [f32; 3],
    /// where a walk breaks into a trot and a trot into a gallop
    speed: [f32; 2],
    /// how much the back bends in a gallop (radians)
    flex: f32,
    /// how far the neck comes down in a run (radians)
    carry: f32,
    /// 1: bounds on stiff legs when first alarmed (a gazelle's stotting)
    stot: f32,
}

fn gait(kind: usize) -> Gait {
    let g = |stride: [f32; 3], speed: [f32; 2], flex: f32, carry: f32, stot: f32| Gait { stride, speed, flex, carry, stot };
    match kind {
        ANTELOPE => g([1.15, 2.5, 5.6], [1.7, 4.8], 0.13, 0.45, 1.0),
        BISON | MUSK_OX => g([0.95, 1.7, 2.7], [1.6, 3.4], 0.05, 0.05, 0.0),
        GNU => g([1.05, 2.0, 3.6], [1.8, 5.0], 0.07, 0.10, 0.0),
        ZEBRA | ASS => g([1.15, 2.2, 4.0], [1.9, 5.5], 0.06, 0.30, 0.0),
        GOAT => g([0.95, 1.8, 2.8], [1.4, 3.6], 0.08, 0.15, 0.0),
        SMALL_DEER => g([1.10, 2.2, 5.0], [1.2, 3.4], 0.16, 0.40, 0.0),
        WOLF => g([1.25, 2.4, 4.6], [1.6, 5.0], 0.22, 0.25, 0.0),
        CAT => g([1.20, 2.2, 4.8], [1.7, 4.2], 0.26, 0.15, 0.0),
        _ => g([1.10, 2.3, 4.8], [1.7, 4.8], 0.11, 0.38, 0.0),
    }
}

fn rot_x(v: Vec3, a: f32) -> Vec3 {
    let (s, c) = a.sin_cos();
    Vec3::new(v.x, v.y * c - v.z * s, v.y * s + v.z * c)
}

/// The numbers of one kind's rig for the vertex shader, in metres at instance scale 1 (veg.wgsl bz_j, bz_e): the
/// joints (xyz, w unused), then the gait, the grazing pose and the lying pose.
pub fn rig(kind: usize) -> [[f32; 4]; RIG_VEC4] {
    let p = plan(kind);
    let g = geo(&p);
    let unit = p.height / p.scale;
    let mut out = [[0.0f32; 4]; RIG_VEC4];
    for (o, j) in out.iter_mut().zip(&g.j) {
        let q = *j * unit;
        *o = [q.x, q.y, q.z, 0.0];
    }
    let j = |a: J| g.j[a as usize];
    // grazing: the neck swung down until the muzzle is at the grass, the face near upright; what is left over the
    // forelegs give by reaching down
    let face = (72.0f32.to_radians() - p.head_ang.to_radians()).max(0.0);
    let muzzle = |th: f32| {
        let mid = j(J::Neck) + rot_x(j(J::NeckMid) - j(J::Neck), th * 0.62);
        let poll = mid + rot_x(j(J::Poll) - j(J::NeckMid), th);
        (poll + rot_x(j(J::Muzzle) - j(J::Poll), face)).y
    };
    let mut th = 0.0;
    // (the slim necks that stand upright swing farthest)
    let most = match kind {
        WOLF | CAT => 1.35,
        0 | 1 | 3 | 4 | 10 => 2.15,
        _ => 1.85,
    };
    while th < most && muzzle(th) > 0.03 {
        th += 0.01;
        // (past straight down the muzzle rises again)
        if muzzle(th) > muzzle(th - 0.01) {
            break;
        }
    }
    let reach = (muzzle(th) - 0.03).max(0.0);
    let gt = gait(kind);
    out[19] = [gt.stride[0] * unit, gt.stride[1] * unit, gt.stride[2] * unit, gt.stot];
    out[20] = [th, face, reach * unit, (p.trunk[7][2] - 0.035) * unit];
    out[21] = [unit, gt.speed[0], gt.speed[1], if matches!(kind, WOLF | CAT) { 1.0 } else { 0.0 }];
    out[22] = [gt.carry, gt.flex, 0.0, 0.0];
    out
}

/// How far a kind reaches from its middle at scale 1 (metres), antlers and all.
#[cfg(test)]
fn reach(kind: usize) -> f32 {
    meshes(kind)[1].vertices.iter().map(|v| Vec3::from(v.pos).length()).fold(0.0, f32::max)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every kind builds: closed enough to have no holes a hand wide, levels that thin out, two bones a vertex.
    #[test]
    fn every_kind_is_sound() {
        for (k, name) in NAMES.iter().enumerate() {
            let m = meshes(k);
            assert_eq!(m.len(), LODS);
            let t: Vec<usize> = m.iter().map(|m| m.triangles()).collect();
            println!("{name:14} {t:?} reach {:.2} m", reach(k));
            assert!(t.windows(2).all(|w| w[1] * 2 < w[0]), "{name}: {t:?}");
            for (lod, me) in m.iter().enumerate() {
                assert!(me.indices.iter().all(|&i| (i as usize) < me.vertices.len()));
                for v in &me.vertices {
                    assert!(v.pos.iter().all(|c| c.is_finite()));
                    assert_eq!((v.flags & 0xff, (v.flags >> 16) & 15, (v.flags >> 20) & 0xff), (MAT_BEAST, lod as u32, k as u32));
                    let (b, h) = (v.uv[0] as u32, v.uv[1] as u32);
                    assert!((b & 31) < BONES as u32 && (b >> 5 & 31) < BONES as u32 && b >> 18 == 0, "{name}: bones {b:#x}");
                    assert!(h >> 14 <= SHELLS, "{name}: shell {}", h >> 14);
                }
                // the edges of the skin's own mesh pair up (surface nets leave none open; simplifying keeps that)
                let mut edges: HashMap<(u32, u32), i32> = HashMap::new();
                for t in me.indices.chunks_exact(3).filter(|t| me.vertices[t[0] as usize].uv[1] as u32 >> 14 == 0 && matches!(me.vertices[t[0] as usize].uv[1] as u32 & 7, R_HAIR | R_HOOF | R_NOSE | R_EAR)) {
                    for (a, b) in [(t[0], t[1]), (t[1], t[2]), (t[2], t[0])] {
                        *edges.entry((a.min(b), a.max(b))).or_default() += if a < b { 1 } else { -1 };
                    }
                }
                let open = edges.values().filter(|n| **n != 0).count();
                assert!(lod > 1 || open * 200 < edges.len(), "{name} LOD {lod}: {open} open edges of {}", edges.len());
            }
            // it stands on the ground, and its head is in front
            let lo = m[0].vertices.iter().map(|v| v.pos[1]).fold(f32::MAX, f32::min);
            assert!(lo.abs() < 0.02, "{name} stands at {lo}");
        }
    }

    /// The numbers the shader poses from make sense: the grazing muzzle gets to the grass, the legs hang from the
    /// trunk to the ground, no leg is longer straightened than the joints allow it to stand.
    #[test]
    fn rigs_reach_the_grass() {
        for (k, name) in NAMES.iter().enumerate() {
            let r = rig(k);
            let unit = r[21][0];
            // (hunters crouch over what they eat)
            let most = if matches!(k, WOLF | CAT) { 0.30 } else { 0.18 };
            assert!(r[20][2] < most * unit, "{name} would have to kneel {:.2} m to graze", r[20][2]);
            assert!(r[20][0] < 2.4, "{name}: neck turned {:.2}", r[20][0]);
            for (a, n) in [(J::Shoulder as usize, "fore"), (J::Hip as usize, "hind")] {
                let y: Vec<f32> = (a..a + 5).map(|i| r[i][1]).collect();
                assert!(y.windows(2).all(|w| w[1] < w[0]) && y[4] == 0.0, "{name} {n}: {y:?}");
            }
        }
        assert_eq!(RIG_VEC4 % 4, 0, "a whole number of archetype entries");
        const { assert!(NJ <= 19) };
    }
}
