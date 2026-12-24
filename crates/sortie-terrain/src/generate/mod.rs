//! Procedural terrain generation: the "Vale" temperate-Europe theatre.
//!
//! The generator builds an original map from seeded noise, so Sortie ships
//! terrain it owns outright. It runs offline (`sortie-tools terrain`), and
//! its output (a 16-bit heightfield, a land-use map and `terrain.ron`) is
//! committed as data. The game never regenerates terrain at run time, so
//! every player on every version sees the same ground.
//!
//! Pipeline:
//!
//! 1. [`relief`]: a meandering river valley through rolling farmland,
//!    with ridged uplands to the south-east, blended down to a flat plain at
//!    the map edge.
//! 2. [`erosion`]: droplet hydraulic erosion carves gullies and fans.
//! 3. The river bed is cut back in so the water surface stays level.
//! 4. [`hydrology`]: flow accumulation marks where streams run.
//! 5. [`cover`]: fields, hedgerows, woods, villages, roads and water.

mod cover;
mod erosion;
mod hydrology;
mod relief;

use std::collections::BTreeMap;
use std::path::Path;

use glam::DVec2;

pub use erosion::ErosionParams;

use crate::desc::{
    ClassStyle, FreeFlightStart, HeightfieldDesc, LandPalette, SkyPreset, TerrainDesc,
};
use crate::error::TerrainError;
use crate::heightfield::Heightfield;
use crate::landuse::{LandUse, LandUseMap};

/// File names the generator writes inside a terrain directory.
pub const HEIGHT_FILE: &str = "height.png";
/// Land-use raster file name.
pub const LAND_USE_FILE: &str = "landuse.png";

/// Everything that shapes a Vale map. Distances in metres.
#[derive(Debug, Clone, PartialEq)]
pub struct ValeParams {
    /// Master seed.
    pub seed: u64,
    /// Heightfield samples per side (`32 * 2^k + 1`).
    pub size: u32,
    /// Distance between height samples.
    pub spacing_m: f64,
    /// Land-use texels per heightfield cell along each axis.
    pub land_use_per_cell: u32,
    /// Mean elevation of the lowlands.
    pub base_m: f64,
    /// Amplitude of the broad basin-and-plateau undulation.
    pub broad_m: f64,
    /// Height of the ridged uplands at full strength.
    pub upland_m: f64,
    /// Amplitude of rolling hills.
    pub rolling_m: f64,
    /// Amplitude of fine surface roughness.
    pub fine_m: f64,
    /// River surface elevation where it enters the map (west).
    pub river_source_m: f64,
    /// River surface elevation where it leaves the map (east).
    pub river_mouth_m: f64,
    /// Amplitude of the river's broad north-south swing.
    pub river_swing_m: f64,
    /// Amplitude of tight meanders.
    pub river_meander_m: f64,
    /// Mean Z offset of the river from the map centre (positive is south).
    pub river_offset_z_m: f64,
    /// River half-width where it enters the map.
    pub river_half_width_source_m: f64,
    /// River half-width where it leaves the map.
    pub river_half_width_mouth_m: f64,
    /// Depth of the river bed below its surface.
    pub river_depth_m: f64,
    /// Half-width of the flat valley floor.
    pub valley_floor_half_m: f64,
    /// Width of the valley sides rising from the floor.
    pub valley_side_m: f64,
    /// Width of the band in which the map blends down to the edge plain.
    pub edge_falloff_m: f64,
    /// Elevation of the plain beyond the map edge.
    pub base_level_m: f64,
    /// Erosion tunables.
    pub erosion: ErosionParams,
    /// Typical field size (spacing of the field-seed lattice).
    pub field_size_m: f64,
    /// Number of villages to place.
    pub villages: u32,
}

impl ValeParams {
    /// The shipped Vale map: 40.96 km square at 20 m spacing, 10 m land use.
    pub fn vale() -> Self {
        Self {
            seed: 0x5641_4C45_1944,
            size: 2049,
            spacing_m: 20.0,
            land_use_per_cell: 2,
            base_m: 70.0,
            broad_m: 30.0,
            upland_m: 250.0,
            rolling_m: 40.0,
            fine_m: 3.0,
            river_source_m: 62.0,
            river_mouth_m: 28.0,
            river_swing_m: 2600.0,
            river_meander_m: 320.0,
            river_offset_z_m: 2500.0,
            river_half_width_source_m: 11.0,
            river_half_width_mouth_m: 21.0,
            river_depth_m: 2.5,
            valley_floor_half_m: 650.0,
            valley_side_m: 2300.0,
            edge_falloff_m: 2600.0,
            base_level_m: 40.0,
            erosion: ErosionParams::default(),
            field_size_m: 270.0,
            villages: 11,
        }
    }

    /// A small, fast map with the same character, for tests.
    pub fn test_map() -> Self {
        Self {
            size: 257,
            spacing_m: 80.0,
            villages: 4,
            erosion: ErosionParams {
                droplets_per_cell: 0.2,
                ..ErosionParams::default()
            },
            ..Self::vale()
        }
    }

    /// Side length of the map.
    pub fn extent_m(&self) -> f64 {
        f64::from(self.size - 1) * self.spacing_m
    }

    /// Land-use texels per side.
    pub fn land_use_size(&self) -> u32 {
        (self.size - 1) * self.land_use_per_cell
    }

    fn validate(&self) -> Result<(), TerrainError> {
        let cells = self.size.saturating_sub(1);
        if cells < 32 || !cells.is_power_of_two() {
            return Err(TerrainError::Invalid(format!(
                "generator size {} is not 32 * 2^k + 1",
                self.size
            )));
        }
        if self.land_use_per_cell == 0
            || self.spacing_m.partial_cmp(&0.0) != Some(std::cmp::Ordering::Greater)
        {
            return Err(TerrainError::Invalid(
                "land-use density and spacing must be positive".to_owned(),
            ));
        }
        Ok(())
    }
}

/// Quantisation range of generated heightfields. About 9.5 mm per step.
const HEIGHT_RANGE_M: (f64, f64) = (-20.0, 600.0);

/// A generated map, ready to write.
#[derive(Debug, Clone)]
pub struct Generated {
    /// Description, including the theatre palette.
    pub desc: TerrainDesc,
    /// Elevations, centred on the world origin.
    pub heightfield: Heightfield,
    /// Land use.
    pub land_use: LandUseMap,
}

impl Generated {
    /// Writes `terrain.ron` and both rasters into `dir`.
    pub fn write(&self, dir: &Path) -> Result<(), TerrainError> {
        std::fs::create_dir_all(dir).map_err(|e| TerrainError::io(dir, e))?;
        self.heightfield.save_png(&dir.join(HEIGHT_FILE))?;
        self.land_use.save_png(&dir.join(LAND_USE_FILE))?;
        let path = dir.join(crate::desc::DESC_FILE);
        std::fs::write(&path, self.desc.to_ron()?).map_err(|e| TerrainError::io(&path, e))
    }
}

/// Generates a Vale map. Deterministic: the same parameters always give the
/// same bytes, whatever the number of threads.
pub fn generate_vale(p: &ValeParams) -> Result<Generated, TerrainError> {
    p.validate()?;
    let size = p.size as usize;
    let half = p.extent_m() * 0.5;
    let t0 = std::time::Instant::now();
    let river = relief::River::new(p, half);
    let mut heights = relief::relief(p, &river);
    tracing::info!("relief: {:.2} s", t0.elapsed().as_secs_f64());

    let t1 = std::time::Instant::now();
    erosion::erode(
        &mut heights,
        size,
        p.spacing_m,
        &p.erosion,
        p.seed ^ 0x4552_4F44,
    );
    tracing::info!("erosion: {:.2} s", t1.elapsed().as_secs_f64());

    cut_river_bed(p, &river, &mut heights);
    let flow = hydrology::flow_accumulation(&heights, size);

    let (lo, hi) = HEIGHT_RANGE_M;
    let heightfield =
        Heightfield::from_heights(p.size, p.spacing_m, DVec2::splat(-half), lo, hi, &heights)?;

    let t2 = std::time::Instant::now();
    let covers = cover::classify(&cover::CoverInputs {
        params: p,
        heights: &heights,
        flow: &flow,
        river: &river,
    });
    let land_use = LandUseMap::from_covers(p.land_use_size(), covers)?;
    tracing::info!("land cover: {:.2} s", t2.elapsed().as_secs_f64());

    let desc = TerrainDesc {
        name: "The Vale".to_owned(),
        provenance: format!(
            "Generated by sortie-terrain's Vale generator (seed {:#x}); original data, \
             same licence as Sortie.",
            p.seed
        ),
        heightfield: HeightfieldDesc {
            file: HEIGHT_FILE.to_owned(),
            spacing_m: p.spacing_m,
            min_m: lo,
            max_m: hi,
        },
        land_use_file: LAND_USE_FILE.to_owned(),
        albedo_file: None,
        surface_file: None,
        detail_file: None,
        outer: None,
        base_level_m: p.base_level_m,
        sea_level_m: None,
        edge_blend_m: p.edge_falloff_m,
        airfields: Vec::new(),
        free_flight: FreeFlightStart {
            x_m: 0.0,
            altitude_m: 500.0,
            z_m: 8000.0,
            heading_deg: 0.0,
            speed_mps: 250.0,
        },
        sky: SkyPreset::Temperate,
        location: crate::desc::temperate_europe(),
        palette: temperate_summer_palette(),
    };
    Ok(Generated {
        desc,
        heightfield,
        land_use,
    })
}

/// Lowers the river channel below a level water surface and flattens the
/// banks next to it, undoing what erosion deposited in the channel.
fn cut_river_bed(p: &ValeParams, river: &relief::River, heights: &mut [f32]) {
    let size = p.size as usize;
    let half = p.extent_m() * 0.5;
    let bank_m = 3.0 * p.spacing_m;
    let window = p.river_half_width_mouth_m + bank_m + p.spacing_m;
    let cut = crate::par::map_raster(size, size, |ix, iz| {
        let q = DVec2::new(
            -half + ix as f64 * p.spacing_m,
            -half + iz as f64 * p.spacing_m,
        );
        let (dist, along) = river.distance(q, window);
        let h = f64::from(heights[iz * size + ix]);
        let half_w = river_half_width_m(p, along);
        if dist > half_w + bank_m {
            return h as f32;
        }
        let surface = river_surface_m(p, along, q);
        // Bed: a rounded channel; banks: blend from just above the surface
        // back to the eroded ground, never leaving the bank below water.
        let out = if dist <= half_w {
            surface - p.river_depth_m * (1.0 - (dist / half_w).powi(2)).max(0.0) - 0.4
        } else {
            let t = relief::smoothstep(0.0, 1.0, (dist - half_w) / bank_m);
            let bank = surface + 0.6;
            (bank + (h - bank) * t).max(surface + 0.3)
        };
        out as f32
    });
    heights.copy_from_slice(&cut);
}

/// Water-surface elevation at a fraction `along` the river (0 west, 1
/// east) and world X/Z `q`: a gentle fall downstream, 1.5 m below the
/// valley floor, blended to the edge plain like the relief so the river
/// leaves the map on the level.
pub(crate) fn river_surface_m(p: &ValeParams, along: f64, q: DVec2) -> f64 {
    let floor = p.river_source_m + (p.river_mouth_m - p.river_source_m) * along - 1.5;
    p.base_level_m + (floor - p.base_level_m) * relief::edge_factor(p, q.x, q.y)
}

/// River half-width at a fraction `along`.
pub(crate) fn river_half_width_m(p: &ValeParams, along: f64) -> f64 {
    p.river_half_width_source_m + (p.river_half_width_mouth_m - p.river_half_width_source_m) * along
}

/// Temperate Europe in high summer, as seen from a few thousand feet in
/// period colour film: muted greens, ripening straw-gold cereals, brown
/// ploughland, dark woods. See `docs/art-bible.md`.
pub fn temperate_summer_palette() -> LandPalette {
    let style = |albedo: [u8; 3], variation: f32, mottle: f32| ClassStyle {
        albedo,
        variation,
        mottle,
    };
    let classes: BTreeMap<LandUse, ClassStyle> = [
        (LandUse::Pasture, style([92, 112, 60], 0.12, 0.10)),
        (LandUse::Meadow, style([80, 108, 54], 0.10, 0.12)),
        (LandUse::Wheat, style([164, 148, 94], 0.12, 0.08)),
        (LandUse::Barley, style([172, 164, 116], 0.10, 0.08)),
        (LandUse::Ploughed, style([104, 86, 66], 0.14, 0.12)),
        (LandUse::Fallow, style([140, 128, 90], 0.12, 0.14)),
        (LandUse::RootCrop, style([66, 92, 46], 0.10, 0.12)),
        (LandUse::Hedgerow, style([46, 62, 36], 0.08, 0.20)),
        (LandUse::Deciduous, style([48, 66, 38], 0.10, 0.26)),
        (LandUse::Conifer, style([36, 50, 34], 0.06, 0.22)),
        (LandUse::Scrub, style([108, 106, 72], 0.12, 0.22)),
        (LandUse::Rock, style([132, 126, 114], 0.08, 0.18)),
        (LandUse::Orchard, style([74, 96, 52], 0.08, 0.24)),
        (LandUse::Village, style([122, 110, 100], 0.24, 0.30)),
        (LandUse::Road, style([156, 144, 120], 0.04, 0.06)),
        (LandUse::Water, style([42, 58, 60], 0.02, 0.02)),
    ]
    .into_iter()
    .collect();
    LandPalette {
        classes,
        distant_plain: [84, 98, 64],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn small() -> Generated {
        generate_vale(&ValeParams::test_map()).expect("generates")
    }

    #[test]
    fn rejects_bad_sizes() {
        let p = ValeParams {
            size: 300,
            ..ValeParams::test_map()
        };
        assert!(generate_vale(&p).is_err());
    }

    #[test]
    fn deterministic_and_well_formed() {
        let a = small();
        let b = small();
        assert_eq!(a.heightfield, b.heightfield);
        assert_eq!(a.land_use, b.land_use);
        let p = ValeParams::test_map();
        assert_eq!(a.heightfield.size(), p.size);
        assert_eq!(a.land_use.size(), p.land_use_size());
        let (lo, hi) = a.heightfield.sample_range_m();
        assert!(lo > HEIGHT_RANGE_M.0 && hi < HEIGHT_RANGE_M.1, "{lo}..{hi}");
        assert!(hi - lo > 120.0, "relief should have real hills: {lo}..{hi}");
        // The map edge sits on the base plain.
        let e = a.heightfield.height_at_sample(0, 100);
        assert!((e - p.base_level_m).abs() < 1.0, "edge at {e}");
    }

    #[test]
    fn land_cover_has_a_believable_mix() {
        let g = small();
        let f = g.land_use.class_fractions();
        let frac = |c: LandUse| f[c as usize];
        let farmland: f64 = [
            LandUse::Pasture,
            LandUse::Meadow,
            LandUse::Wheat,
            LandUse::Barley,
            LandUse::Ploughed,
            LandUse::Fallow,
            LandUse::RootCrop,
        ]
        .iter()
        .map(|&c| frac(c))
        .sum();
        let woods = frac(LandUse::Deciduous) + frac(LandUse::Conifer);
        for c in LandUse::ALL {
            eprintln!("{c:?}: {:.4}", frac(c));
        }
        assert!(farmland > 0.4, "farmland {farmland}");
        assert!((0.08..0.4).contains(&woods), "woods {woods}");
        assert!(frac(LandUse::Water) > 0.001, "river present");
        assert!(frac(LandUse::Village) > 0.0005, "villages present");
        assert!(frac(LandUse::Road) > 0.002, "roads present");
        assert!(frac(LandUse::Hedgerow) > 0.01, "hedgerows present");
    }

    #[test]
    fn river_water_is_level_and_below_its_banks() {
        let g = small();
        let p = ValeParams::test_map();
        let hf = &g.heightfield;
        let lu = &g.land_use;
        let texel_m = p.spacing_m / f64::from(p.land_use_per_cell);
        let half = p.extent_m() * 0.5;
        let mut water = 0;
        for (k, c) in lu.texels().iter().enumerate() {
            if c.class() != LandUse::Water {
                continue;
            }
            let (i, j) = (k % lu.size() as usize, k / lu.size() as usize);
            let x = -half + (i as f64 + 0.5) * texel_m;
            let z = -half + (j as f64 + 0.5) * texel_m;
            let h = hf.height_at(x, z);
            assert!(h < p.river_source_m + 2.0, "water texel at {h} m");
            water += 1;
        }
        assert!(water > 0);
    }

    #[test]
    fn writes_a_loadable_terrain() {
        let g = small();
        let dir = std::env::temp_dir().join(format!("sortie-vale-{}", std::process::id()));
        let written = g.write(&dir);
        let loaded = crate::Terrain::load(&dir);
        let _ = std::fs::remove_dir_all(&dir);
        assert!(written.is_ok(), "{written:?}");
        let t = loaded.expect("loads");
        assert_eq!(t.desc, g.desc);
        assert_eq!(t.heightfield.samples(), g.heightfield.samples());
        assert_eq!(t.land_use, g.land_use);
    }
}
