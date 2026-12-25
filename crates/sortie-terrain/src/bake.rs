//! Texture bakes: everything the terrain shader samples, computed on the
//! CPU from a loaded [`Terrain`].
//!
//! * [`macro_color`]: one texel per land-use texel. RGB is the sRGB albedo
//!   seen from altitude (class colour, per-field tint, mottling, the blend
//!   to the distant plain at the map edge); alpha is the **material**:
//!   0 water, 0.5 open ground, 1 tree canopy. Bilinear filtering blends
//!   materials smoothly across class boundaries.
//! * [`surface`]: one texel per height sample. RG is the smooth surface
//!   normal's X and Z (Y is reconstructed), B the ambient occlusion from the
//!   surrounding horizon. Lighting per pixel from this texture keeps distant,
//!   coarse terrain lit with full-resolution detail and makes LOD morphing
//!   invisible in the shading.
//! * [`detail`]: a small tiling texture of fine structure: R field and
//!   grass mottle, G canopy clumps, B grit and rock. Values average 0.5.
//!
//! The bakes are pure functions of the terrain data and run in parallel at
//! load time.

use glam::DVec2;
use sortie_core::rng::hash2_unit;

use crate::desc::{LandPalette, Terrain};
use crate::error::TerrainError;
use crate::heightfield::Heightfield;
use crate::image_io;
use crate::landuse::{LandUse, LandUseMap};
use crate::noise::Fractal;
use crate::par;

/// An 8-bit RGBA raster, row-major, first row is the northern edge (or
/// `v = 0` for tiling textures).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RgbaRaster {
    /// Texels per row.
    pub width: u32,
    /// Rows.
    pub height: u32,
    /// `width * height` texels.
    pub texels: Vec<[u8; 4]>,
}

impl RgbaRaster {
    /// The texels as a flat byte slice.
    pub fn bytes(&self) -> &[u8] {
        self.texels.as_flattened()
    }

    /// Halves both dimensions with a 2x2 box filter, averaging the RGB
    /// channels in linear light when `srgb` is set (so dark and bright
    /// fields mix as light does) and alpha linearly. Odd trailing rows or
    /// columns are dropped.
    pub fn downsample(&self, srgb: bool) -> Self {
        let (w, h) = ((self.width / 2).max(1), (self.height / 2).max(1));
        let src_w = self.width as usize;
        let decode = |c: u8| {
            if srgb {
                srgb_to_linear(f32::from(c) / 255.0)
            } else {
                f32::from(c) / 255.0
            }
        };
        let encode = |v: f32| {
            let v = if srgb { linear_to_srgb(v) } else { v };
            (v * 255.0).round().clamp(0.0, 255.0) as u8
        };
        let texels = par::map_raster(w as usize, h as usize, |x, y| {
            let mut out = [0u8; 4];
            for (ch, o) in out.iter_mut().enumerate() {
                let mut sum = 0.0;
                for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                    let sx = (2 * x + dx).min(src_w - 1);
                    let sy = (2 * y + dy).min(self.height as usize - 1);
                    let c = self.texels[sy * src_w + sx][ch];
                    sum += if ch < 3 {
                        decode(c)
                    } else {
                        f32::from(c) / 255.0
                    };
                }
                let avg = sum * 0.25;
                *o = if ch < 3 {
                    encode(avg)
                } else {
                    (avg * 255.0).round() as u8
                };
            }
            out
        });
        Self {
            width: w,
            height: h,
            texels,
        }
    }
}

/// sRGB decode, one channel.
pub fn srgb_to_linear(c: f32) -> f32 {
    if c <= 0.040_45 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

/// sRGB encode, one channel.
pub fn linear_to_srgb(c: f32) -> f32 {
    let c = c.clamp(0.0, 1.0);
    if c <= 0.003_130_8 {
        c * 12.92
    } else {
        1.055 * c.powf(1.0 / 2.4) - 0.055
    }
}

/// Material code stored in the macro texture's alpha.
pub fn material_alpha(class: LandUse) -> u8 {
    match class {
        LandUse::Water => 0,
        LandUse::Deciduous | LandUse::Conifer | LandUse::Hedgerow => 255,
        LandUse::Orchard => 200,
        _ => 128,
    }
}

const SEED_MOTTLE: u64 = 0x4D4F_5454;

/// Loads a pre-baked `albedo_file` if named in `terrain.ron`, otherwise bakes
/// the macro colour on CPU from `land_use`.
pub fn load_or_bake_macro_color(t: &Terrain) -> Result<RgbaRaster, TerrainError> {
    if let Some(rel) = &t.desc.albedo_file {
        return image_io::read_rgba8(&t.dir.join(rel));
    }
    Ok(macro_color(t))
}

/// Loads a pre-baked `surface_file` (normals + AO) if named in `terrain.ron`,
/// otherwise bakes it on CPU from `heightfield`.
pub fn load_or_bake_surface(t: &Terrain) -> Result<RgbaRaster, TerrainError> {
    if let Some(rel) = &t.desc.surface_file {
        return image_io::read_rgba8(&t.dir.join(rel));
    }
    Ok(surface(t))
}

/// Loads a pre-baked `detail_file` (4-channel CC0 micro-detail) if named in
/// `terrain.ron`, otherwise synthesises the procedural detail texture.
pub fn load_or_bake_detail(t: &Terrain) -> Result<RgbaRaster, TerrainError> {
    if let Some(rel) = &t.desc.detail_file {
        return image_io::read_rgba8(&t.dir.join(rel));
    }
    Ok(detail())
}

/// Reads an 8-bit RGBA picture.
pub fn load_raster(path: &std::path::Path) -> Result<RgbaRaster, TerrainError> {
    image_io::read_rgba8(path)
}

/// Loads the outer pre-baked `albedo_file` if named in `terrain.ron`,
/// otherwise bakes outer macro colour on CPU from outer `land_use`.
/// Returns `Ok(None)` when `t` has no outer terrain.
pub fn load_or_bake_outer_macro_color(t: &Terrain) -> Result<Option<RgbaRaster>, TerrainError> {
    let Some(outer) = &t.outer else {
        return Ok(None);
    };
    if let Some(rel) = t.desc.outer.as_ref().and_then(|o| o.albedo_file.as_ref()) {
        return Ok(Some(image_io::read_rgba8(&t.dir.join(rel))?));
    }
    Ok(Some(macro_color_for(
        &outer.heightfield,
        &outer.land_use,
        &t.desc.palette,
        t.desc.edge_blend_m,
    )))
}

/// Loads the outer pre-baked `surface_file` if named in `terrain.ron`,
/// otherwise bakes outer normals + AO on CPU from outer `heightfield`.
/// Returns `Ok(None)` when `t` has no outer terrain.
pub fn load_or_bake_outer_surface(t: &Terrain) -> Result<Option<RgbaRaster>, TerrainError> {
    let Some(outer) = &t.outer else {
        return Ok(None);
    };
    if let Some(rel) = t.desc.outer.as_ref().and_then(|o| o.surface_file.as_ref()) {
        return Ok(Some(image_io::read_rgba8(&t.dir.join(rel))?));
    }
    Ok(Some(surface_for(&outer.heightfield)))
}

/// Bakes the macro colour at land-use resolution.
pub fn macro_color(t: &Terrain) -> RgbaRaster {
    let blend_m = if t.outer.is_some() {
        0.0
    } else {
        t.desc.edge_blend_m
    };
    macro_color_for(&t.heightfield, &t.land_use, &t.desc.palette, blend_m)
}

fn macro_color_for(
    hf: &Heightfield,
    lu: &LandUseMap,
    palette: &LandPalette,
    blend_m: f64,
) -> RgbaRaster {
    let size = lu.size() as usize;
    let extent = hf.extent_m();
    let texel_m = extent / size as f64;
    let origin = hf.origin_m();
    let lin = |c: [u8; 3]| c.map(|v| srgb_to_linear(f32::from(v) / 255.0));
    let styles: Vec<([f32; 3], f32, f32)> = LandUse::ALL
        .iter()
        .map(|&c| {
            palette.style(c).map_or(([0.1, 0.1, 0.1], 0.0, 0.0), |s| {
                (lin(s.albedo), s.variation, s.mottle)
            })
        })
        .collect();
    let plain = lin(palette.distant_plain);
    let coarse = Fractal::fbm(3);
    let fine = Fractal::fbm(2);
    let texels = par::map_raster(size, size, |i, j| {
        let cover = lu.get(i as i64, j as i64);
        let class = cover.class();
        let (albedo, variation, mottle) = styles[class as usize];
        let q = origin + DVec2::new((i as f64 + 0.5) * texel_m, (j as f64 + 0.5) * texel_m);
        // Per-field tint: brightness and a warm/cool lean from the variant.
        let v = i64::from(cover.variant());
        let bright = 2.0 * hash2_unit(SEED_MOTTLE, v, class as i64) - 1.0;
        let warm = 2.0 * hash2_unit(SEED_MOTTLE ^ 1, v, class as i64) - 1.0;
        let tint = [
            1.0 + variation * (bright + 0.5 * warm),
            1.0 + variation * bright,
            1.0 + variation * (bright - 0.6 * warm),
        ];
        // Mottling at two scales: patches within fields and texel grain.
        let m = 0.65 * coarse.sample(SEED_MOTTLE ^ 2, q.x / 55.0, q.y / 55.0)
            + 0.35 * fine.sample(SEED_MOTTLE ^ 3, q.x / 14.0, q.y / 14.0);
        let m = 1.0 + mottle * m;
        // Blend to the distant plain across the edge band.
        let half = extent * 0.5;
        let c = q - (origin + DVec2::splat(half));
        let edge = (half - c.x.abs()).min(half - c.y.abs());
        let e = if blend_m > 0.0 {
            let x = (edge / blend_m).clamp(0.0, 1.0) as f32;
            x * x * (3.0 - 2.0 * x)
        } else {
            1.0
        };
        let mut out = [0u8; 4];
        for k in 0..3 {
            let own = albedo[k] * tint[k] * m;
            let blended = plain[k] + (own - plain[k]) * e;
            out[k] = (linear_to_srgb(blended) * 255.0).round() as u8;
        }
        // Material also fades to open ground at the edge.
        let mat = f32::from(material_alpha(class));
        out[3] = (128.0 + (mat - 128.0) * e).round() as u8;
        out
    });
    RgbaRaster {
        width: size as u32,
        height: size as u32,
        texels,
    }
}

/// Horizon directions and sample distances (in cells) for the AO bake.
const AO_DIRECTIONS: usize = 12;
const AO_STEPS: [f64; 12] = [
    1.0, 2.0, 3.0, 4.5, 6.0, 8.0, 11.0, 15.0, 20.0, 27.0, 36.0, 48.0,
];

/// Bakes normals and ambient occlusion at heightfield resolution.
pub fn surface(t: &Terrain) -> RgbaRaster {
    surface_for(&t.heightfield)
}

fn surface_for(hf: &Heightfield) -> RgbaRaster {
    let size = hf.size() as usize;
    let s = hf.spacing_m();
    let dirs: Vec<DVec2> = (0..AO_DIRECTIONS)
        .map(|k| {
            let a = (k as f64 + 0.5) * std::f64::consts::TAU / AO_DIRECTIONS as f64;
            DVec2::new(a.cos(), a.sin())
        })
        .collect();
    let texels = par::map_raster(size, size, |i, j| {
        let (ix, iz) = (i as i64, j as i64);
        let n = hf.smooth_normal_at_sample(ix, iz);
        let h0 = hf.height_at_sample(ix, iz);
        let g0 = DVec2::new(i as f64, j as f64);
        // Cosine-weighted sky visibility above each direction's horizon:
        // a horizon at elevation theta hides sin^2(theta) of that slice.
        let mut visible = 0.0;
        for d in &dirs {
            let mut max_sin: f64 = 0.0;
            for &step in &AO_STEPS {
                let g = g0 + *d * step;
                let dh = hf.bilinear_at_grid(g) - h0;
                let dist = step * s;
                let sin = dh / (dh * dh + dist * dist).sqrt();
                max_sin = max_sin.max(sin);
            }
            visible += 1.0 - max_sin * max_sin;
        }
        let ao = visible / AO_DIRECTIONS as f64;
        let enc = |v: f64| ((v * 0.5 + 0.5) * 255.0).round().clamp(0.0, 255.0) as u8;
        [
            enc(n.x),
            enc(n.z),
            (ao * 255.0).round().clamp(0.0, 255.0) as u8,
            255,
        ]
    });
    RgbaRaster {
        width: size as u32,
        height: size as u32,
        texels,
    }
}

/// Size of the tiling detail texture.
pub const DETAIL_SIZE: u32 = 256;
/// Seed for the detail texture's noise.
const SEED_DETAIL: u64 = 0x4445_5441;

/// Bakes the tiling detail texture.
pub fn detail() -> RgbaRaster {
    let n = DETAIL_SIZE as usize;
    let f = Fractal::fbm(4);
    let texels = par::map_raster(n, n, |i, j| {
        let (u, v) = (i as f64 / n as f64, j as f64 / n as f64);
        let periodic = |seed: u64, cells: i64| {
            f.sample_periodic(seed, u * cells as f64, v * cells as f64, cells)
        };
        // Field and grass mottle: soft, mid-frequency.
        let grass = 0.6 * periodic(SEED_DETAIL, 8) + 0.4 * periodic(SEED_DETAIL ^ 1, 32);
        // Canopy: round crowns with dark gaps (thresholded noise).
        let crowns = periodic(SEED_DETAIL ^ 2, 16);
        let canopy = (crowns * 2.2).tanh() * 0.8 + 0.2 * periodic(SEED_DETAIL ^ 3, 64);
        // Grit: high-frequency speckle for bare ground and rock.
        let grit = 0.5 * periodic(SEED_DETAIL ^ 4, 64) + 0.5 * periodic(SEED_DETAIL ^ 5, 16);
        let enc =
            |x: f32, amp: f32| ((0.5 + 0.5 * amp * x) * 255.0).round().clamp(0.0, 255.0) as u8;
        [enc(grass, 0.8), enc(canopy, 0.9), enc(grit, 0.8), 255]
    });
    RgbaRaster {
        width: DETAIL_SIZE,
        height: DETAIL_SIZE,
        texels,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Cover, Heightfield, LandUseMap};

    fn terrain() -> Terrain {
        const SIZE: u32 = 257;
        const SPACING_M: f64 = 80.0;
        let map =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/terrain/nordland");
        let mut desc = Terrain::load(&map).expect("a map for its palette").desc;
        desc.outer = None;
        desc.edge_blend_m = 2_600.0;
        // Rolling hills with a lake in the middle.
        let half_m = f64::from(SIZE - 1) * SPACING_M * 0.5;
        let heights: Vec<f32> = (0..SIZE * SIZE)
            .map(|k| {
                let at = |i: u32| f64::from(i) * SPACING_M - half_m;
                let (x, z) = (at(k % SIZE), at(k / SIZE));
                (300.0 + 230.0 * (x / 250.0).sin() * (z / 200.0).cos()) as f32
            })
            .collect();
        let ground =
            Heightfield::from_heights(SIZE, SPACING_M, DVec2::splat(-half_m), 0.0, 600.0, &heights)
                .expect("heights");
        let n = 2 * (SIZE - 1);
        let covers = (0..n * n)
            .map(|k| {
                let off = |i: u32| i.abs_diff(n / 2);
                let wet = off(k % n).max(off(k / n)) < 20;
                Cover::new(if wet { LandUse::Water } else { LandUse::Meadow }, 0)
            })
            .collect();
        let land_use = LandUseMap::from_covers(n, covers).expect("covers");
        Terrain::from_parts(desc, map, ground, land_use).expect("valid")
    }

    #[test]
    fn srgb_round_trip() {
        for v in 0..=255u8 {
            let c = f32::from(v) / 255.0;
            assert!((linear_to_srgb(srgb_to_linear(c)) - c).abs() < 1e-5);
        }
    }

    #[test]
    fn macro_matches_land_use_and_blends_at_the_edge() {
        let t = terrain();
        let m = macro_color(&t);
        assert_eq!(m.width, t.land_use.size());
        let size = m.width as usize;
        // Water texels inside the map carry material 0.
        let lu = t.land_use.texels();
        let mid = size / 2;
        // The middle of the lake, away from the shore where materials mix.
        let k = mid * size + mid;
        assert_eq!(lu[k].class(), LandUse::Water);
        assert_eq!(m.texels[k][3], 0);
        // The corner is fully the distant plain.
        let plain = t.desc.palette.distant_plain;
        let c = m.texels[0];
        for k in 0..3 {
            assert!(c[k].abs_diff(plain[k]) <= 1, "{c:?} vs {plain:?}");
        }
        assert_eq!(c[3], 128);
    }

    #[test]
    fn surface_normals_and_ao_are_sane() {
        let t = terrain();
        let s = surface(&t);
        assert_eq!(s.width, t.heightfield.size());
        let mut lowest_ao = 255u8;
        let mut sum = 0u64;
        for px in &s.texels {
            sum += u64::from(px[2]);
            let nx = f32::from(px[0]) / 127.5 - 1.0;
            let nz = f32::from(px[1]) / 127.5 - 1.0;
            assert!(nx * nx + nz * nz <= 1.0 + 0.02);
            lowest_ao = lowest_ao.min(px[2]);
        }
        // Mostly open farmland, with valleys partly occluded.
        let mean = sum as f64 / s.texels.len() as f64;
        assert!(mean > 215.0, "mean AO {mean}");
        assert!(lowest_ao < 250, "some occlusion expected, min {lowest_ao}");
    }

    #[test]
    fn detail_tiles_and_centres_on_half() {
        let d = detail();
        let n = d.width as usize;
        let mean: f64 = d.texels.iter().map(|p| f64::from(p[0])).sum::<f64>() / (n * n) as f64;
        assert!((mean - 127.5).abs() < 20.0, "mean {mean}");
        // Opposite edges continue each other: the step across the seam is
        // no larger than steps inside the texture.
        let at = |i: usize, j: usize| i32::from(d.texels[j * n + i][0]);
        let seam: i32 = (0..n)
            .map(|j| (at(0, j) - at(n - 1, j)).abs())
            .max()
            .unwrap_or(0);
        let inside: i32 = (0..n)
            .map(|j| (at(1, j) - at(0, j)).abs())
            .max()
            .unwrap_or(0);
        assert!(seam <= inside + 4, "seam {seam} inside {inside}");
    }

    #[test]
    fn downsample_halves_and_averages_in_linear_light() {
        let r = RgbaRaster {
            width: 2,
            height: 2,
            texels: vec![
                [0, 0, 0, 0],
                [255, 255, 255, 255],
                [0, 0, 0, 0],
                [255, 255, 255, 255],
            ],
        };
        let d = r.downsample(true);
        assert_eq!((d.width, d.height), (1, 1));
        // Half black, half white is 50 % linear, sRGB 188.
        assert_eq!(d.texels[0][0], 188);
        assert_eq!(d.texels[0][3], 128);
        assert_eq!(r.downsample(false).texels[0][0], 128);
    }
}
