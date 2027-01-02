//! `terrain.ron`: what a terrain is made of and how it is coloured.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use glam::DVec2;
use serde::{Deserialize, Serialize};
use sortie_core::sun::Place;

use sortie_core::airfield::Layout;

use crate::error::TerrainError;
use crate::far::FarGround;
use crate::heightfield::Heightfield;
use crate::landuse::{LandUse, LandUseMap};
use crate::relief::Relief;
use crate::ways::Ways;

/// An airfield runway baked into a terrain map.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AirfieldDesc {
    /// Display name (e.g. `"Sierra Range AFB (RWY 16/34)"`).
    pub name: String,
    /// Runway midpoint X in world metres.
    pub center_x_m: f64,
    /// Runway midpoint Z in world metres.
    pub center_z_m: f64,
    /// Flattened runway elevation in metres MSL.
    pub elevation_m: f64,
    /// True heading along the runway in degrees (0 = North/-Z, 90 = East/+X).
    pub heading_deg: f64,
    /// Runway length in metres.
    pub length_m: f64,
    /// Runway width in metres.
    pub width_m: f64,
    /// Number painted on the end that is landed on along the heading, where it
    /// is not the heading in tens of degrees: real ones follow the compass.
    #[serde(default)]
    pub number: Option<u32>,
    /// Where its pavement and buildings lie.
    #[serde(default)]
    pub layout: Layout,
    /// Radio beacons, if it has any.
    #[serde(default)]
    pub beacons: Option<BeaconsDesc>,
}

impl AirfieldDesc {
    /// Numbers of the runway, 1 to 36: along its heading and the other way.
    pub fn numbers(&self) -> [u32; 2] {
        let tens = (self.heading_deg / 10.0).round().rem_euclid(36.0) as u32;
        let along = self.number.unwrap_or(tens);
        [along, along + 18].map(|n| (n + 35) % 36 + 1)
    }
}

/// The beacons of an airfield.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BeaconsDesc {
    /// Three letters, which they send in Morse code.
    pub ident: String,
    /// TACAN channel, 1 to 126 (X).
    pub tacan: u16,
    /// Landing system in tens of kHz, for a landing along the heading of the
    /// runway and for one the other way.
    pub ils: [u16; 2],
}

/// Where free flight starts in the air.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct FreeFlightStart {
    /// World east X in metres.
    pub x_m: f64,
    /// Altitude in metres MSL.
    pub altitude_m: f64,
    /// World south Z in metres.
    pub z_m: f64,
    /// True heading in degrees.
    pub heading_deg: f64,
    /// True airspeed in metres per second.
    pub speed_mps: f64,
}

impl Default for FreeFlightStart {
    /// Over the middle of the map, heading north.
    fn default() -> Self {
        Self {
            x_m: 0.0,
            altitude_m: 3000.0,
            z_m: 0.0,
            heading_deg: 0.0,
            speed_mps: 230.0,
        }
    }
}

/// The air over a map: its usual haze and the colour of distant ground.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum SkyPreset {
    /// Hazy lowland air.
    #[default]
    Temperate,
    /// Clear, dry mountain air.
    HighDesert,
    /// Clean, cool air over a northern sea.
    Nordic,
    /// Thin, clear air over a green valley among very high mountains.
    HighMountain,
}

/// Place used by maps that name none: central Germany.
pub(crate) fn temperate_europe() -> Place {
    Place {
        latitude_deg: 50.0,
        longitude_deg: 9.0,
        utc_offset_h: 1.0,
    }
}

/// Optional coarser outer terrain surrounding the high-resolution core, whose
/// centre is world (0, 0). Both use the same height range (`min_m..=max_m`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OuterTerrainDesc {
    /// Elevation raster (same `min_m` and `max_m` as the core heightfield).
    pub heightfield: HeightfieldDesc,
    /// Land-use raster file (8-bit greyscale PNG, see [`crate::landuse`]),
    /// relative to the terrain directory.
    pub land_use_file: String,
    /// Optional pre-baked satellite macro albedo + material-alpha PNG (8-bit RGBA).
    /// When absent, [`crate::bake::load_or_bake_outer_macro_color`] synthesises
    /// one from `land_use`.
    #[serde(default)]
    pub albedo_file: Option<String>,
    /// Optional pre-baked surface normals (RG) + horizon AO (B) PNG (8-bit RGBA).
    /// When absent, [`crate::bake::load_or_bake_outer_surface`] bakes one on CPU.
    #[serde(default)]
    pub surface_file: Option<String>,
    /// World X and Z of its centre in metres, for a core that is not in the
    /// middle. Multiples of half the core keep the core on whole nodes of the
    /// terrain's tree.
    #[serde(default)]
    pub center_x_m: f64,
    /// See [`Self::center_x_m`].
    #[serde(default)]
    pub center_z_m: f64,
}

/// Coarse but real land behind the edge of the map, in a square around the
/// middle of the full map.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FarLandDesc {
    /// Heights. Along the edge of the map they are those of the map.
    pub heightfield: HeightfieldDesc,
    /// Colour, PNG, relative to the terrain directory.
    pub color_file: String,
    /// Normals east, south and up around 128, PNG.
    pub normal_file: String,
}

/// Description of one terrain, read from `<dir>/terrain.ron`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TerrainDesc {
    /// Display name.
    pub name: String,
    /// Where the data came from and under what licence.
    pub provenance: String,
    /// Elevation raster.
    pub heightfield: HeightfieldDesc,
    /// Land-use raster file (8-bit greyscale PNG, see [`crate::landuse`]),
    /// relative to the terrain directory.
    pub land_use_file: String,
    /// Optional pre-baked satellite macro albedo + material-alpha PNG (8-bit RGBA).
    /// When absent, [`crate::bake::macro_color`] synthesises one from `land_use`.
    #[serde(default)]
    pub albedo_file: Option<String>,
    /// Optional pre-baked surface normals (RG) + horizon AO (B) PNG (8-bit RGBA).
    /// When absent, [`crate::bake::surface`] bakes one on CPU at load time.
    #[serde(default)]
    pub surface_file: Option<String>,
    /// Optional tiling micro-detail RGBA PNG (R=rock, G=grass/forest, B=sand, A=snow).
    /// Nothing reads it at present; the maps still name one.
    #[serde(default)]
    pub detail_file: Option<String>,
    /// Optional coarser outer terrain covering a larger area around the core.
    #[serde(default)]
    pub outer: Option<OuterTerrainDesc>,
    /// Land behind the edge, for maps that do not blend into a plain there.
    #[serde(default)]
    pub far: Option<FarLandDesc>,
    /// Elevation of the plain beyond the map edge, in metres. The edge of the
    /// heightfield blends down to it, and the sky pass draws flat ground at
    /// this level out to the horizon.
    pub base_level_m: f64,
    /// Height of the open sea in metres, for maps on a coast. The ground
    /// beyond the map is then sea at this level instead of a plain.
    #[serde(default)]
    pub sea_level_m: Option<f64>,
    /// Height that fair-weather clouds stay above, in metres, for a map whose
    /// few highest summits may stand among them. Otherwise the highest point.
    #[serde(default)]
    pub clouds_over_m: Option<f64>,
    /// Width of the band along the map edge where colours blend into the
    /// distant-plain albedo, in metres.
    pub edge_blend_m: f64,
    /// Airfield runways flattened into this map.
    #[serde(default)]
    pub airfields: Vec<AirfieldDesc>,
    /// Airborne start for free flight.
    #[serde(default)]
    pub free_flight: FreeFlightStart,
    /// The air over this map.
    #[serde(default)]
    pub sky: SkyPreset,
    /// Where on Earth the map is, for the sun's path and the clock.
    #[serde(default = "temperate_europe")]
    pub location: Place,
    /// Theatre palette: how each land-use class looks.
    pub palette: LandPalette,
}

/// The elevation raster.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HeightfieldDesc {
    /// 16-bit greyscale PNG, relative to the terrain directory.
    pub file: String,
    /// Distance between samples in metres.
    pub spacing_m: f64,
    /// Height of sample value 0, in metres.
    pub min_m: f64,
    /// Height of sample value 65535, in metres.
    pub max_m: f64,
}

/// Appearance of one land-use class.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ClassStyle {
    /// Base albedo, 8-bit sRGB, as seen from altitude.
    pub albedo: [u8; 3],
    /// Per-field tint spread (0 = every field identical), as a fraction of
    /// the albedo applied across the 16 variants.
    pub variation: f32,
    /// Amplitude of fine within-field mottling in the macro texture.
    pub mottle: f32,
}

/// Colours of every land-use class for one theatre.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LandPalette {
    /// Style per class. Every class must be present.
    pub classes: BTreeMap<LandUse, ClassStyle>,
    /// Albedo of the featureless plain beyond the map edge (8-bit sRGB).
    pub distant_plain: [u8; 3],
}

impl LandPalette {
    /// The style of `class`.
    pub fn style(&self, class: LandUse) -> Option<&ClassStyle> {
        self.classes.get(&class)
    }

    fn validate(&self) -> Result<(), TerrainError> {
        for class in LandUse::ALL {
            let Some(s) = self.classes.get(&class) else {
                return Err(TerrainError::Invalid(format!(
                    "palette has no style for {class:?}"
                )));
            };
            if !(0.0..=1.0).contains(&s.variation) || !(0.0..=1.0).contains(&s.mottle) {
                return Err(TerrainError::Invalid(format!(
                    "palette style for {class:?} has out-of-range variation or mottle"
                )));
            }
        }
        Ok(())
    }
}

/// Loaded outer terrain rasters (coarser area surrounding the core).
#[derive(Debug, Clone)]
pub struct OuterTerrain {
    /// Outer elevations, centred on the world origin.
    pub heightfield: Heightfield,
    /// Outer land use.
    pub land_use: LandUseMap,
}

/// A loaded terrain: description, elevations and land use.
#[derive(Debug, Clone)]
pub struct Terrain {
    /// The parsed description.
    pub desc: TerrainDesc,
    /// Directory it was loaded from.
    pub dir: PathBuf,
    /// Core elevations.
    pub heightfield: Heightfield,
    /// Core land use.
    pub land_use: LandUseMap,
    /// Optional coarser outer terrain covering a larger area around the core.
    pub outer: Option<OuterTerrain>,
    /// Land behind the edge of the full map.
    pub far: Option<FarGround>,
    /// Shape between the samples; none for a map that was not loaded from
    /// files.
    pub relief: Option<Relief>,
    /// Roads and streams of the core.
    pub ways: Option<Ways>,
}

/// File name of the description inside a terrain directory.
pub const DESC_FILE: &str = "terrain.ron";

impl TerrainDesc {
    /// Parses a description from RON text.
    pub fn parse(text: &str, path: &Path) -> Result<Self, TerrainError> {
        let desc: Self = ron::from_str(text).map_err(|e| TerrainError::Description {
            path: path.to_path_buf(),
            message: e.to_string(),
        })?;
        desc.palette.validate()?;
        let p = desc.location;
        if !((-90.0..=90.0).contains(&p.latitude_deg)
            && (-180.0..=180.0).contains(&p.longitude_deg)
            && (-12.0..=14.0).contains(&p.utc_offset_h))
        {
            return Err(TerrainError::Invalid(format!("location {p:?}")));
        }
        if !(desc.edge_blend_m >= 0.0 && desc.edge_blend_m.is_finite()) {
            return Err(TerrainError::Invalid(format!(
                "edge_blend_m {}",
                desc.edge_blend_m
            )));
        }
        if desc.sea_level_m.is_some_and(|m| !m.is_finite()) {
            return Err(TerrainError::Invalid(format!(
                "sea_level_m {:?}",
                desc.sea_level_m
            )));
        }
        Ok(desc)
    }

    /// Level of the ground beyond the map: the sea where there is one.
    pub fn beyond_level_m(&self) -> f64 {
        self.sea_level_m.unwrap_or(self.base_level_m)
    }

    /// Serialises to pretty RON.
    pub fn to_ron(&self) -> Result<String, TerrainError> {
        let config = ron::ser::PrettyConfig::new()
            .depth_limit(4)
            .struct_names(true)
            .separate_tuple_members(false);
        ron::ser::to_string_pretty(self, config).map_err(|e| TerrainError::Description {
            path: PathBuf::from(DESC_FILE),
            message: e.to_string(),
        })
    }
}

impl Terrain {
    /// Loads `<dir>/terrain.ron` and the rasters it names. The map is
    /// centred on the world origin.
    pub fn load(dir: &Path) -> Result<Self, TerrainError> {
        let desc_path = dir.join(DESC_FILE);
        let text =
            std::fs::read_to_string(&desc_path).map_err(|e| TerrainError::io(&desc_path, e))?;
        let desc = TerrainDesc::parse(&text, &desc_path)?;
        let h = &desc.heightfield;
        let heightfield = Heightfield::load_png(
            &dir.join(&h.file),
            h.spacing_m,
            DVec2::ZERO,
            h.min_m,
            h.max_m,
        )?;
        // Centre the map on the world origin.
        let half = heightfield.extent_m() * 0.5;
        let heightfield = heightfield.with_origin(DVec2::splat(-half));
        let land_use = LandUseMap::load_png(&dir.join(&desc.land_use_file))?;
        let outer = if let Some(od) = &desc.outer {
            let oh = &od.heightfield;
            let outer_hf = Heightfield::load_png(
                &dir.join(&oh.file),
                oh.spacing_m,
                DVec2::ZERO,
                oh.min_m,
                oh.max_m,
            )?;
            let outer_half = DVec2::splat(outer_hf.extent_m() * 0.5);
            let centre = DVec2::new(od.center_x_m, od.center_z_m);
            let outer_hf = outer_hf.with_origin(centre - outer_half);
            let outer_lu = LandUseMap::load_png(&dir.join(&od.land_use_file))?;
            Some(OuterTerrain {
                heightfield: outer_hf,
                land_use: outer_lu,
            })
        } else {
            None
        };
        let terrain = Self::from_parts(desc, dir.to_path_buf(), heightfield, land_use)?;
        let mut terrain = match outer {
            Some(o) => terrain.with_outer(o)?,
            None => terrain,
        };
        if let Some(far) = &terrain.desc.far {
            let h = &far.heightfield;
            let hf = Heightfield::load_png(
                &dir.join(&h.file),
                h.spacing_m,
                DVec2::ZERO,
                h.min_m,
                h.max_m,
            )?;
            let half = DVec2::splat(hf.extent_m() * 0.5);
            let hf = hf.with_origin(terrain.middle_m() - half);
            let map = (terrain.outer.as_ref()).map_or(&terrain.heightfield, |o| &o.heightfield);
            terrain.far = Some(FarGround::new(hf, map));
        }
        terrain.relief = Some(terrain.make_relief());
        let hf = &terrain.heightfield;
        terrain.ways = Ways::load(dir, hf.origin_m(), hf.extent_m())?;
        Ok(terrain)
    }

    /// Assembles a terrain from already-loaded parts, checking that the
    /// rasters fit together.
    pub fn from_parts(
        desc: TerrainDesc,
        dir: PathBuf,
        heightfield: Heightfield,
        land_use: LandUseMap,
    ) -> Result<Self, TerrainError> {
        if !(heightfield.size() - 1).is_power_of_two() {
            return Err(TerrainError::Invalid(format!(
                "heightfield size {} is not 2^n + 1",
                heightfield.size()
            )));
        }
        if !land_use.size().is_multiple_of(heightfield.size() - 1) {
            return Err(TerrainError::Invalid(format!(
                "land-use size {} is not a multiple of the {} heightfield cells",
                land_use.size(),
                heightfield.size() - 1
            )));
        }
        Ok(Self {
            desc,
            dir,
            heightfield,
            land_use,
            outer: None,
            far: None,
            relief: None,
            ways: None,
        })
    }

    /// Attaches a coarser outer terrain after verifying that it shares the
    /// core's quantisation range and aligns on a power-of-two spacing multiple.
    pub fn with_outer(mut self, outer: OuterTerrain) -> Result<Self, TerrainError> {
        let core = &self.heightfield;
        let ohf = &outer.heightfield;
        if !(ohf.size() - 1).is_power_of_two() {
            return Err(TerrainError::Invalid(format!(
                "outer heightfield size {} is not 2^n + 1",
                ohf.size()
            )));
        }
        if !outer.land_use.size().is_multiple_of(ohf.size() - 1) {
            return Err(TerrainError::Invalid(format!(
                "outer land-use size {} is not a multiple of the {} outer heightfield cells",
                outer.land_use.size(),
                ohf.size() - 1
            )));
        }
        if (ohf.min_m() - core.min_m()).abs() > 1e-9 || (ohf.max_m() - core.max_m()).abs() > 1e-9 {
            return Err(TerrainError::Invalid(format!(
                "outer height range {}..{} m does not match core {}..{} m",
                ohf.min_m(),
                ohf.max_m(),
                core.min_m(),
                core.max_m()
            )));
        }
        let ratio_f = ohf.spacing_m() / core.spacing_m();
        let ratio = ratio_f.round() as u32;
        if ratio < 2 || !ratio.is_power_of_two() || (ratio_f - f64::from(ratio)).abs() > 1e-6 {
            return Err(TerrainError::Invalid(format!(
                "outer spacing {} m must be a power-of-two multiple (>= 2) of core spacing {} m",
                ohf.spacing_m(),
                core.spacing_m()
            )));
        }
        if ohf.extent_m() <= core.extent_m() {
            return Err(TerrainError::Invalid(format!(
                "outer extent {} m must exceed core extent {} m",
                ohf.extent_m(),
                core.extent_m()
            )));
        }
        let offset = (core.origin_m() - ohf.origin_m()) / ohf.spacing_m();
        if (offset.x - offset.x.round()).abs() > 1e-6 || (offset.y - offset.y.round()).abs() > 1e-6
        {
            return Err(TerrainError::Invalid(format!(
                "core origin {:?} is not aligned to outer samples (offset {:?})",
                core.origin_m(),
                offset
            )));
        }
        self.outer = Some(outer);
        Ok(self)
    }

    /// Ground elevation in metres at world `(x, z)`: uses the high-resolution
    /// core inside its square and the outer heightfield elsewhere (falling back
    /// to clamped core edge when no outer map exists), with the shape between
    /// the samples.
    pub fn height_at(&self, x: f64, z: f64) -> f64 {
        if let Some(far) = self.far.as_ref().filter(|_| !self.contains(x, z)) {
            return far.height_at(x, z);
        }
        if let Some(r) = &self.relief {
            let outer = self.outer.as_ref().map(|o| &o.heightfield);
            return r.height_at(&self.heightfield, outer, x, z);
        }
        if self.heightfield.contains(x, z) {
            self.heightfield.height_at(x, z)
        } else if let Some(outer) = &self.outer {
            outer.heightfield.height_at(x, z)
        } else {
            self.heightfield.height_at(x, z)
        }
    }

    /// True if world `(x, z)` lies within the full map (outer if present, else core).
    pub fn contains(&self, x: f64, z: f64) -> bool {
        self.outer
            .as_ref()
            .map_or(&self.heightfield, |o| &o.heightfield)
            .contains(x, z)
    }

    /// North-west corner of the full map in world metres.
    pub fn origin_m(&self) -> DVec2 {
        self.outer
            .as_ref()
            .map_or(&self.heightfield, |o| &o.heightfield)
            .origin_m()
    }

    /// Middle of the full map, world X and Z in metres.
    pub fn middle_m(&self) -> DVec2 {
        self.origin_m() + DVec2::splat(0.5 * self.extent_m())
    }

    /// Height that fair-weather clouds stay above, in metres.
    pub fn clouds_over_m(&self) -> f64 {
        self.desc.clouds_over_m.unwrap_or_else(|| self.max_m())
    }

    /// Side length of the full map in metres.
    pub fn extent_m(&self) -> f64 {
        self.outer
            .as_ref()
            .map_or(&self.heightfield, |o| &o.heightfield)
            .extent_m()
    }

    /// Highest representable elevation across the map, in metres.
    pub fn max_m(&self) -> f64 {
        self.outer.as_ref().map_or(self.heightfield.max_m(), |o| {
            self.heightfield.max_m().max(o.heightfield.max_m())
        })
    }

    /// Lowest representable elevation across the map, in metres.
    pub fn min_m(&self) -> f64 {
        self.outer.as_ref().map_or(self.heightfield.min_m(), |o| {
            self.heightfield.min_m().min(o.heightfield.min_m())
        })
    }
}
