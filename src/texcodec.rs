//! Texture formats, block compression, the disk cache and the streaming plan of the textured materials
//! (pbr.rs). Everything here is plain functions on bytes, so it can be tested without a GPU.
//!
//! - **Formats.** Where the GPU has BC (block) compression, a colour map becomes BC7 (BC3 for a large one with
//!   alpha, which BC7 encodes slowly), a normal map BC5 (two channels, the shader rebuilds z), a one-channel
//!   map (roughness, metal, occlusion) BC4, anything else BC7. A DDS file already in a usable BC format goes
//!   up as it is, with its own mip levels. Without BC everything is RGBA8 as before.
//! - **Encoder.** `block_compression`'s CPU encoders (a pure Rust port of Intel's ISPC kernels, so it builds
//!   everywhere), in their fastest modes, on the textures thread and a few threads of its own (never rayon's
//!   pool, which the frame uses).
//! - **Cache.** Encoded mip chains are kept in `cache/pbr/` under a hash of the source bytes and everything
//!   that changes the result, so a second load reads them back instead of encoding.
//! - **Plan.** Which mip level each texture should have on the GPU, within the budget (`plan_targets`).

use std::path::PathBuf;

/// What a texture holds, which decides its compressed format and colour space.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Role {
    /// colour (sRGB): base colour, emissive
    Color,
    /// a normal map: x and y in red and green
    Normal,
    /// one channel, in red: roughness or metal (BeamNG), occlusion
    Mask,
    /// several linear channels (glTF metallic-roughness: green and blue)
    Data,
}

impl Role {
    pub fn srgb(self) -> bool {
        self == Role::Color
    }
    fn code(self) -> u8 {
        match self {
            Role::Color => 0,
            Role::Normal => 1,
            Role::Mask => 2,
            Role::Data => 3,
        }
    }
}

/// A texture's format on the GPU.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, serde::Serialize)]
pub enum Fmt {
    Rgba8,
    Bc1,
    Bc2,
    Bc3,
    Bc4,
    Bc5,
    Bc7,
}

impl Fmt {
    /// Pixels across one block.
    pub fn block(self) -> u32 {
        if self == Fmt::Rgba8 { 1 } else { 4 }
    }
    /// Bytes of one block.
    pub fn block_bytes(self) -> u32 {
        match self {
            Fmt::Rgba8 => 4,
            Fmt::Bc1 | Fmt::Bc4 => 8,
            _ => 16,
        }
    }
    pub fn compressed(self) -> bool {
        self != Fmt::Rgba8
    }
    /// Bytes of one level of `w` x `h` pixels (whole blocks).
    pub fn level_bytes(self, w: u32, h: u32) -> u64 {
        let b = self.block();
        w.div_ceil(b) as u64 * h.div_ceil(b) as u64 * self.block_bytes() as u64
    }
    pub fn wgpu(self, srgb: bool) -> wgpu::TextureFormat {
        use wgpu::TextureFormat as T;
        match (self, srgb) {
            (Fmt::Rgba8, false) => T::Rgba8Unorm,
            (Fmt::Rgba8, true) => T::Rgba8UnormSrgb,
            (Fmt::Bc1, false) => T::Bc1RgbaUnorm,
            (Fmt::Bc1, true) => T::Bc1RgbaUnormSrgb,
            (Fmt::Bc2, false) => T::Bc2RgbaUnorm,
            (Fmt::Bc2, true) => T::Bc2RgbaUnormSrgb,
            (Fmt::Bc3, false) => T::Bc3RgbaUnorm,
            (Fmt::Bc3, true) => T::Bc3RgbaUnormSrgb,
            (Fmt::Bc4, _) => T::Bc4RUnorm,
            (Fmt::Bc5, _) => T::Bc5RgUnorm,
            (Fmt::Bc7, false) => T::Bc7RgbaUnorm,
            (Fmt::Bc7, true) => T::Bc7RgbaUnormSrgb,
        }
    }
    fn code(self) -> u8 {
        match self {
            Fmt::Rgba8 => 0,
            Fmt::Bc1 => 1,
            Fmt::Bc2 => 2,
            Fmt::Bc3 => 3,
            Fmt::Bc4 => 4,
            Fmt::Bc5 => 5,
            Fmt::Bc7 => 7,
        }
    }
    fn from_code(c: u8) -> Option<Fmt> {
        Some(match c {
            0 => Fmt::Rgba8,
            1 => Fmt::Bc1,
            2 => Fmt::Bc2,
            3 => Fmt::Bc3,
            4 => Fmt::Bc4,
            5 => Fmt::Bc5,
            7 => Fmt::Bc7,
            _ => return None,
        })
    }
    /// The format of a DDS file's pixels, when it is one the GPU takes as it is.
    pub fn from_dds(f: image_dds::ImageFormat) -> Option<Fmt> {
        use image_dds::ImageFormat as I;
        Some(match f {
            I::BC1RgbaUnorm | I::BC1RgbaUnormSrgb => Fmt::Bc1,
            I::BC2RgbaUnorm | I::BC2RgbaUnormSrgb => Fmt::Bc2,
            I::BC3RgbaUnorm | I::BC3RgbaUnormSrgb => Fmt::Bc3,
            I::BC4RUnorm => Fmt::Bc4,
            I::BC5RgUnorm => Fmt::Bc5,
            I::BC7RgbaUnorm | I::BC7RgbaUnormSrgb => Fmt::Bc7,
            _ => return None,
        })
    }
}

/// BC7 of a texture with alpha above this many pixels is too slow to encode while playing: BC3 instead.
const BC7_ALPHA_MAX_PIXELS: u64 = 2048 * 2048;

/// The format a decoded texture is compressed to (`bc`: the GPU has BC formats and compression is on).
pub fn choose_format(role: Role, bc: bool, w: u32, h: u32, alpha: bool) -> Fmt {
    if !bc {
        return Fmt::Rgba8;
    }
    match role {
        Role::Normal => Fmt::Bc5,
        Role::Mask => Fmt::Bc4,
        Role::Color | Role::Data if alpha && w as u64 * h as u64 > BC7_ALPHA_MAX_PIXELS => Fmt::Bc3,
        Role::Color | Role::Data => Fmt::Bc7,
    }
}

/// Whether a DDS in format `f` can go to the GPU as it is for `role` (the shader reads the same channels it
/// would read from the decoded pixels); otherwise it is decoded and compressed again.
pub fn dds_direct(f: Fmt, role: Role) -> bool {
    match role {
        Role::Color | Role::Data => matches!(f, Fmt::Bc1 | Fmt::Bc2 | Fmt::Bc3 | Fmt::Bc7),
        Role::Normal => matches!(f, Fmt::Bc1 | Fmt::Bc3 | Fmt::Bc5 | Fmt::Bc7),
        Role::Mask => matches!(f, Fmt::Bc1 | Fmt::Bc2 | Fmt::Bc3 | Fmt::Bc4 | Fmt::Bc5 | Fmt::Bc7),
    }
}

/// A texture's whole mip chain: format and the size of level 0.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Chain {
    pub fmt: Fmt,
    pub srgb: bool,
    pub w: u32,
    pub h: u32,
    pub levels: u32,
}

/// Mip levels down to 1x1.
pub fn full_levels(w: u32, h: u32) -> u32 {
    32 - w.max(h).max(1).leading_zeros()
}

/// The smallest level the first upload holds at most (pixels on the longer side).
pub const TAIL: u32 = 256;

impl Chain {
    pub fn dim(&self, l: u32) -> (u32, u32) {
        ((self.w >> l).max(1), (self.h >> l).max(1))
    }
    /// The level's size on the GPU, in whole blocks.
    pub fn physical(&self, l: u32) -> (u32, u32) {
        let (w, h) = self.dim(l);
        let b = self.fmt.block();
        (w.div_ceil(b) * b, h.div_ceil(b) * b)
    }
    pub fn level_bytes(&self, l: u32) -> u64 {
        let (w, h) = self.dim(l);
        self.fmt.level_bytes(w, h)
    }
    /// Bytes of levels `top` to the last.
    pub fn bytes_from(&self, top: u32) -> u64 {
        (top..self.levels).map(|l| self.level_bytes(l)).sum()
    }
    /// A texture can start at this level: a block-compressed texture's size must be whole blocks.
    pub fn valid_top(&self, l: u32) -> bool {
        let (w, h) = self.dim(l);
        let b = self.fmt.block();
        l < self.levels && w % b == 0 && h % b == 0
    }
    /// The largest valid level no wider than `side` (or the smallest valid one).
    pub fn top_for(&self, side: u32) -> u32 {
        let mut best = None;
        for l in 0..self.levels {
            if self.valid_top(l) {
                best = Some(l);
                if self.dim(l).0.max(self.dim(l).1) <= side {
                    return l;
                }
            }
        }
        best.unwrap_or(0)
    }
    /// The coarsest valid level at least `side` across (level 0 when none is).
    pub fn top_at_least(&self, side: f32, cap: u32) -> u32 {
        let mut t = cap;
        for l in (cap..self.levels).rev() {
            if self.valid_top(l) && self.dim(l).0.max(self.dim(l).1) as f32 >= side {
                t = l;
                break;
            }
        }
        t
    }
    /// The next valid level above `top` (towards level 0), if any.
    pub fn up(&self, top: u32, limit: u32) -> Option<u32> {
        (limit..top).rev().find(|l| self.valid_top(*l))
    }
    pub fn tail(&self) -> u32 {
        self.top_for(TAIL)
    }
    /// Bytes this chain would take as RGBA8 with all its mips from `top` (what it costs without compression).
    pub fn rgba_bytes_from(&self, top: u32) -> u64 {
        (top..self.levels).map(|l| self.dim(l).0 as u64 * self.dim(l).1 as u64 * 4).sum()
    }
}

/// A 64-bit hash of bytes (two multiply-rotate lanes over 8-byte words), for cache names.
pub fn hash64(data: &[u8], seed: u64) -> u64 {
    const K1: u64 = 0x9E37_79B1_85EB_CA87;
    const K2: u64 = 0xC2B2_AE3D_27D4_EB4F;
    let (mut a, mut b) = (seed ^ K1, seed.rotate_left(32) ^ K2 ^ data.len() as u64);
    let mut chunks = data.chunks_exact(16);
    for c in &mut chunks {
        let x = u64::from_le_bytes(c[..8].try_into().unwrap());
        let y = u64::from_le_bytes(c[8..].try_into().unwrap());
        a = (a ^ x).wrapping_mul(K1).rotate_left(31);
        b = (b ^ y).wrapping_mul(K2).rotate_left(29);
    }
    for (i, &v) in chunks.remainder().iter().enumerate() {
        a = (a ^ ((v as u64) << ((i % 8) * 8))).wrapping_mul(K2).rotate_left(23);
    }
    let mut h = a ^ b.rotate_left(17);
    h ^= h >> 33;
    h = h.wrapping_mul(0xFF51_AFD7_ED55_8CCD);
    h ^= h >> 33;
    h = h.wrapping_mul(0xC4CE_B9FE_1A85_EC53);
    h ^ (h >> 33)
}

/// Bumped when the encoder's output changes, so old cache files are not used.
const ENCODER_VERSION: u64 = 1;

/// The cache name of a texture: its source bytes, what it is used for, the largest size, whether it is
/// compressed, and the encoder.
pub fn cache_key(source: &[u8], role: Role, max: u32, bc: bool) -> u64 {
    hash64(source, ENCODER_VERSION ^ ((role.code() as u64) << 8) ^ ((max as u64) << 16) ^ ((bc as u64) << 40))
}

/// Pixels of a level made whole blocks (the edge repeated), for the encoder.
fn pad4(px: &[u8], w: u32, h: u32) -> (std::borrow::Cow<'_, [u8]>, u32, u32) {
    let (pw, ph) = (w.div_ceil(4) * 4, h.div_ceil(4) * 4);
    if pw == w && ph == h {
        return (std::borrow::Cow::Borrowed(px), w, h);
    }
    let mut out = vec![0u8; (pw * ph * 4) as usize];
    for y in 0..ph {
        let sy = y.min(h - 1);
        for x in 0..pw {
            let sx = x.min(w - 1);
            let s = ((sy * w + sx) * 4) as usize;
            let d = ((y * pw + x) * 4) as usize;
            out[d..d + 4].copy_from_slice(&px[s..s + 4]);
        }
    }
    (std::borrow::Cow::Owned(out), pw, ph)
}

/// Threads the encoder may use besides the textures thread (a private few, never rayon's pool).
pub fn encoder_threads() -> usize {
    std::thread::available_parallelism().map_or(2, |n| n.get()).saturating_sub(1).clamp(1, 3)
}

/// One level of RGBA8 pixels in format `fmt` (`alpha`: the texture has transparent pixels, for BC7's mode).
pub fn encode_level(fmt: Fmt, px: &[u8], w: u32, h: u32, alpha: bool, threads: usize) -> Vec<u8> {
    use block_compression::{BC7Settings, CompressionVariant as V};
    let variant = match fmt {
        Fmt::Rgba8 => return px.to_vec(),
        Fmt::Bc1 => V::BC1,
        Fmt::Bc2 => V::BC2,
        Fmt::Bc3 => V::BC3,
        Fmt::Bc4 => V::BC4,
        Fmt::Bc5 => V::BC5,
        Fmt::Bc7 => V::BC7(if alpha { BC7Settings::alpha_ultrafast() } else { BC7Settings::opaque_ultra_fast() }),
    };
    let (px, pw, ph) = pad4(px, w, h);
    let (bw, bh) = (pw / 4, ph / 4);
    let row_bytes = (bw * fmt.block_bytes()) as usize;
    let mut out = vec![0u8; row_bytes * bh as usize];
    let threads = if (pw as u64 * ph as u64) < 512 * 512 { 1 } else { threads.max(1).min(bh as usize) };
    let rows_per = (bh as usize).div_ceil(threads);
    let stride = (pw * 4) as usize;
    std::thread::scope(|s| {
        for (i, dst) in out.chunks_mut(rows_per * row_bytes).enumerate() {
            let rows = dst.len() / row_bytes;
            let src = &px[i * rows_per * 4 * stride..(i * rows_per + rows) * 4 * stride];
            let mut job = move || block_compression::encode::compress_rgba8(variant, src, dst, pw, rows as u32 * 4, stride as u32);
            if threads == 1 {
                job();
            } else {
                s.spawn(job);
            }
        }
    });
    out
}

// --- disk cache -------------------------------------------------------------------------------------------

const MAGIC: &[u8; 8] = b"AUTBPBR1";

/// `cache/pbr/` beside the executable (`AUTBOT_CACHE_DIR` moves it, `AUTBOT_TEXTURE_CACHE=0` turns it off;
/// tests use it only when `AUTBOT_CACHE_DIR` is set).
pub fn cache_dir() -> Option<PathBuf> {
    if std::env::var("AUTBOT_TEXTURE_CACHE").is_ok_and(|v| v == "0") {
        return None;
    }
    if let Ok(d) = std::env::var("AUTBOT_CACHE_DIR") {
        return Some(PathBuf::from(d).join("pbr"));
    }
    if cfg!(test) {
        return None;
    }
    Some(std::env::current_exe().ok()?.parent()?.join("cache").join("pbr"))
}

pub fn cache_path(dir: &std::path::Path, key: u64) -> PathBuf {
    dir.join(format!("{key:016x}.tex"))
}

/// Where each level is in a cache file: (offset, length).
pub type Offsets = Vec<(u64, u64)>;

/// Write a chain to the cache (to a temporary name first). Returns where its levels are.
pub fn cache_write(path: &std::path::Path, c: &Chain, levels: &[Vec<u8>]) -> std::io::Result<Offsets> {
    use std::io::Write;
    if let Some(d) = path.parent() {
        std::fs::create_dir_all(d)?;
    }
    let head = 8 + 4 + 12 + 16 * levels.len() as u64;
    let mut offsets = vec![];
    let mut at = head;
    for l in levels {
        offsets.push((at, l.len() as u64));
        at += l.len() as u64;
    }
    let tmp = path.with_extension(format!("{}.tmp", std::process::id()));
    let mut f = std::io::BufWriter::with_capacity(1 << 20, std::fs::File::create(&tmp)?);
    f.write_all(MAGIC)?;
    f.write_all(&[c.fmt.code(), c.srgb as u8, 0, 0])?;
    for v in [c.w, c.h, levels.len() as u32] {
        f.write_all(&v.to_le_bytes())?;
    }
    for (o, n) in &offsets {
        f.write_all(&o.to_le_bytes())?;
        f.write_all(&n.to_le_bytes())?;
    }
    for l in levels {
        f.write_all(l)?;
    }
    f.write_all(MAGIC)?;
    f.flush()?;
    drop(f);
    std::fs::rename(&tmp, path)?;
    Ok(offsets)
}

/// A cache file's chain and level offsets, when the file is whole and its levels have the right sizes.
pub fn cache_header(path: &std::path::Path) -> Option<(Chain, Offsets)> {
    use std::io::{Read, Seek};
    let mut f = std::fs::File::open(path).ok()?;
    let len = f.metadata().ok()?.len();
    let mut head = [0u8; 24];
    f.read_exact(&mut head).ok()?;
    if &head[..8] != MAGIC {
        return None;
    }
    let u = |i: usize| u32::from_le_bytes(head[i..i + 4].try_into().unwrap());
    let chain = Chain { fmt: Fmt::from_code(head[8])?, srgb: head[9] != 0, w: u(12), h: u(16), levels: u(20) };
    if chain.levels == 0 || chain.levels > 16 || chain.w == 0 || chain.h == 0 || chain.w > 16384 || chain.h > 16384 {
        return None;
    }
    let mut table = vec![0u8; 16 * chain.levels as usize];
    f.read_exact(&mut table).ok()?;
    let mut offsets = vec![];
    for l in 0..chain.levels {
        let i = l as usize * 16;
        let (o, n) = (u64::from_le_bytes(table[i..i + 8].try_into().unwrap()), u64::from_le_bytes(table[i + 8..i + 16].try_into().unwrap()));
        if n != chain.level_bytes(l) || o + n > len {
            return None;
        }
        offsets.push((o, n));
    }
    // (the end mark: a file cut short is not used)
    let end = offsets.last().map_or(0, |(o, n)| o + n);
    if end + 8 != len {
        return None;
    }
    let mut tail = [0u8; 8];
    f.seek(std::io::SeekFrom::Start(end)).ok()?;
    f.read_exact(&mut tail).ok()?;
    (&tail == MAGIC).then_some((chain, offsets))
}

pub fn cache_read(path: &std::path::Path, at: (u64, u64)) -> Option<Vec<u8>> {
    use std::io::{Read, Seek};
    let mut f = std::fs::File::open(path).ok()?;
    f.seek(std::io::SeekFrom::Start(at.0)).ok()?;
    let mut v = vec![0u8; at.1 as usize];
    f.read_exact(&mut v).ok()?;
    Some(v)
}

/// Keep the cache under `max_bytes`: the files used longest ago go first.
pub fn cache_prune(dir: &std::path::Path, max_bytes: u64) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    let mut files: Vec<(std::time::SystemTime, u64, PathBuf)> = rd
        .flatten()
        .filter_map(|e| {
            let m = e.metadata().ok()?;
            let name = e.file_name().to_string_lossy().to_string();
            if name.ends_with(".tmp") && m.modified().ok()?.elapsed().ok()?.as_secs() > 3600 {
                let _ = std::fs::remove_file(e.path());
                return None;
            }
            name.ends_with(".tex").then(|| (m.accessed().or_else(|_| m.modified()).ok().unwrap_or(std::time::UNIX_EPOCH), m.len(), e.path()))
        })
        .collect();
    let mut total: u64 = files.iter().map(|f| f.1).sum();
    files.sort_by_key(|f| f.0);
    for (_, n, p) in files {
        if total <= max_bytes {
            break;
        }
        if std::fs::remove_file(&p).is_ok() {
            total -= n;
        }
    }
}

// --- the streaming plan -----------------------------------------------------------------------------------

/// One texture as the plan sees it.
#[derive(Clone, Debug)]
pub struct PlanTex {
    pub chain: Chain,
    /// the highest level allowed (texture_size)
    pub cap: u32,
    /// the level its screen size asks for (`chain.tail()` when it has not been seen lately)
    pub need: u32,
    /// how much it matters: its size on screen in pixels (0 = not seen lately)
    pub priority: f32,
}

/// The level each texture should start at on the GPU, within `budget` bytes. Every texture keeps at least
/// its tail. Then, a level at a time round all textures (so the largest levels come last), the textures
/// raise towards the level their size on screen needs, most visible first; then, while room is left,
/// towards `cap`. A texture not seen lately needs only its tail, so when the budget is short its top levels
/// are the ones dropped.
pub fn plan_targets(texs: &[PlanTex], budget: u64) -> Vec<u32> {
    let mut target: Vec<u32> = texs.iter().map(|t| t.chain.tail().max(t.cap)).collect();
    let mut total: u64 = texs.iter().zip(&target).map(|(t, &l)| t.chain.bytes_from(l)).sum();
    let mut order: Vec<usize> = (0..texs.len()).collect();
    order.sort_by(|&a, &b| texs[b].priority.total_cmp(&texs[a].priority).then(a.cmp(&b)));
    for pass in 0..2 {
        loop {
            let mut changed = false;
            for &i in &order {
                let t = &texs[i];
                let goal = if pass == 0 { t.need.max(t.cap) } else { t.cap };
                let Some(up) = t.chain.up(target[i], goal) else { continue };
                let add: u64 = (up..target[i]).map(|l| t.chain.level_bytes(l)).sum();
                if total + add <= budget {
                    total += add;
                    target[i] = up;
                    changed = true;
                }
            }
            if !changed {
                break;
            }
        }
    }
    target
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chain(fmt: Fmt, side: u32) -> Chain {
        Chain { fmt, srgb: false, w: side, h: side, levels: full_levels(side, side) }
    }

    #[test]
    fn formats_follow_the_role() {
        assert_eq!(choose_format(Role::Color, true, 4096, 4096, false), Fmt::Bc7);
        assert_eq!(choose_format(Role::Color, true, 1024, 1024, true), Fmt::Bc7);
        assert_eq!(choose_format(Role::Color, true, 8192, 8192, true), Fmt::Bc3);
        assert_eq!(choose_format(Role::Normal, true, 4096, 4096, false), Fmt::Bc5);
        assert_eq!(choose_format(Role::Mask, true, 4096, 4096, false), Fmt::Bc4);
        assert_eq!(choose_format(Role::Data, true, 4096, 4096, false), Fmt::Bc7);
        for r in [Role::Color, Role::Normal, Role::Mask, Role::Data] {
            assert_eq!(choose_format(r, false, 4096, 4096, false), Fmt::Rgba8);
        }
        // a DDS goes up as it is only where the shader reads the same channels
        assert!(dds_direct(Fmt::Bc1, Role::Color));
        assert!(!dds_direct(Fmt::Bc5, Role::Color));
        assert!(dds_direct(Fmt::Bc5, Role::Normal));
        assert!(dds_direct(Fmt::Bc4, Role::Mask));
        assert!(!dds_direct(Fmt::Bc4, Role::Data));
        assert_eq!(Fmt::Bc7.wgpu(true), wgpu::TextureFormat::Bc7RgbaUnormSrgb);
        assert_eq!(Fmt::Bc4.wgpu(true), wgpu::TextureFormat::Bc4RUnorm);
    }

    /// The numbers in Ben's note: an 8K BC7 map with its mips is about 85 MB, RGBA8 about 341 MB.
    #[test]
    fn budget_arithmetic() {
        let c = chain(Fmt::Bc7, 8192);
        assert_eq!(c.levels, 14);
        let mb = |b: u64| b as f64 / (1 << 20) as f64;
        assert!((mb(c.bytes_from(0)) - 85.3).abs() < 0.5, "{}", mb(c.bytes_from(0)));
        assert!((mb(c.rgba_bytes_from(0)) - 341.3).abs() < 0.5);
        assert_eq!(chain(Fmt::Bc4, 8192).bytes_from(0) * 2, c.bytes_from(0));
        // levels under 4x4 still take a whole block
        assert_eq!(c.level_bytes(13), 16);
        assert_eq!(c.physical(12), (4, 4));
        // the tail: 256 px and below
        assert_eq!(c.tail(), 5);
        assert_eq!(c.dim(c.tail()), (256, 256));
        assert!(c.bytes_from(c.tail()) < 100_000);
        // a block-compressed texture cannot start at 2x2, and odd sizes start only where whole blocks are
        assert!(!c.valid_top(12) || c.dim(12).0 % 4 == 0);
        let odd = Chain { fmt: Fmt::Bc7, srgb: false, w: 1000, h: 1000, levels: full_levels(1000, 1000) };
        assert!(odd.valid_top(0) && odd.valid_top(1) && !odd.valid_top(2));
        assert_eq!(odd.tail(), 1);
        assert_eq!(odd.up(1, 0), Some(0));
        let rgba = Chain { fmt: Fmt::Rgba8, ..odd };
        assert!(rgba.valid_top(5));
    }

    #[test]
    fn plan_fits_the_budget_and_drops_unseen_first() {
        let c = chain(Fmt::Bc7, 4096); // 21.3 MB whole
        let t = |priority: f32, need: u32| PlanTex { chain: c, cap: 0, need, priority };
        // room for everything: all at full size
        let texs = vec![t(500.0, 2), t(0.0, c.tail())];
        assert_eq!(plan_targets(&texs, 1 << 30), vec![0, 0]);
        // room for one and a bit: the visible one gets what it needs first, the unseen one is lowered
        let budget = c.bytes_from(0) + c.bytes_from(2);
        let p = plan_targets(&texs, budget);
        assert_eq!(p[0], 0);
        assert!(p[1] >= 1, "{p:?}");
        let used: u64 = p.iter().map(|&l| c.bytes_from(l)).sum();
        assert!(used <= budget);
        // a tiny budget still keeps every tail
        assert_eq!(plan_targets(&texs, 0), vec![c.tail(), c.tail()]);
        // the cap (texture_size) is never passed
        let capped = vec![PlanTex { chain: c, cap: 2, need: 0, priority: 1.0 }];
        assert_eq!(plan_targets(&capped, 1 << 30), vec![2]);
        // two equally needy textures and room for one level more: shared out a level at a time
        let texs = vec![t(100.0, 0), t(90.0, 0)];
        let budget = 2 * c.bytes_from(3);
        let p = plan_targets(&texs, budget);
        assert_eq!(p, vec![3, 3]);
    }

    #[test]
    fn cache_keys_change_with_what_matters() {
        let a = vec![1u8; 1000];
        let mut b = a.clone();
        b[999] = 2;
        let k = cache_key(&a, Role::Color, 4096, true);
        assert_eq!(k, cache_key(&a, Role::Color, 4096, true));
        assert_ne!(k, cache_key(&b, Role::Color, 4096, true));
        assert_ne!(k, cache_key(&a, Role::Normal, 4096, true));
        assert_ne!(k, cache_key(&a, Role::Color, 8192, true));
        assert_ne!(k, cache_key(&a, Role::Color, 4096, false));
        assert_ne!(hash64(&[0u8; 17], 0), hash64(&[0u8; 18], 0));
    }

    #[test]
    fn cache_round_trip_and_damage() {
        let dir = std::env::temp_dir().join(format!("texcodec_test_{}", std::process::id()));
        let c = chain(Fmt::Bc4, 16);
        let levels: Vec<Vec<u8>> = (0..c.levels).map(|l| vec![l as u8; c.level_bytes(l) as usize]).collect();
        let p = cache_path(&dir, 42);
        let offs = cache_write(&p, &c, &levels).unwrap();
        let (c2, offs2) = cache_header(&p).unwrap();
        assert_eq!(c2, c);
        assert_eq!(offs, offs2);
        assert_eq!(cache_read(&p, offs[2]).unwrap(), levels[2]);
        // a file cut short is refused
        let bytes = std::fs::read(&p).unwrap();
        std::fs::write(&p, &bytes[..bytes.len() - 3]).unwrap();
        assert!(cache_header(&p).is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Encoded blocks decode back close to the source (BC7 colour, BC5 normal, BC4 mask), odd sizes padded.
    #[test]
    fn encoders_round_trip() {
        let (w, h) = (64u32, 36u32);
        let mut px = vec![0u8; (w * h * 4) as usize];
        for y in 0..h {
            for x in 0..w {
                let i = ((y * w + x) * 4) as usize;
                px[i..i + 4].copy_from_slice(&[(x * 4) as u8, (y * 7) as u8, 128, 255]);
            }
        }
        for fmt in [Fmt::Bc7, Fmt::Bc5, Fmt::Bc4, Fmt::Bc3, Fmt::Bc1] {
            let enc = encode_level(fmt, &px, w, h, false, 2);
            assert_eq!(enc.len() as u64, fmt.level_bytes(w, h));
            use block_compression::{BC7Settings, CompressionVariant as V};
            let v = match fmt {
                Fmt::Bc7 => V::BC7(BC7Settings::opaque_ultra_fast()),
                Fmt::Bc5 => V::BC5,
                Fmt::Bc4 => V::BC4,
                Fmt::Bc3 => V::BC3,
                _ => V::BC1,
            };
            let mut flat = vec![0u8; (w * h * 4) as usize];
            block_compression::decode::decompress_blocks_as_rgba8(v, w, h, &enc, &mut flat);
            let dec: Vec<[u8; 4]> = flat.chunks_exact(4).map(|c| [c[0], c[1], c[2], c[3]]).collect();
            let ch = match fmt {
                Fmt::Bc5 => 2,
                Fmt::Bc4 => 1,
                _ => 3,
            };
            let mut err = 0f64;
            for i in 0..(w * h) as usize {
                for c in 0..ch {
                    err += (dec[i][c] as f64 - px[i * 4 + c] as f64).abs();
                }
            }
            let mean = err / (w * h) as f64 / ch as f64;
            assert!(mean < 6.0, "{fmt:?}: mean error {mean}");
        }
        // a level smaller than a block is padded to one
        assert_eq!(encode_level(Fmt::Bc7, &[255u8; 2 * 2 * 4], 2, 2, false, 1).len(), 16);
    }
}
