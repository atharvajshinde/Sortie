//! `sky-views`: the sky at set sun heights, altitudes and headings on one
//! contact sheet, for judging sky work by eye (docs/sky-plan.md, S0).

use std::path::Path;

use glam::DVec3;
use sortie_core::night::NightSky;
use sortie_core::paths::find_data_dir;
use sortie_core::sky_state::{SkyState, Weather};
use sortie_gl::RgbaImage;
use sortie_render::camera::{CameraBasis, direction};
use sortie_render::capture;
use sortie_render::clouds::CloudWeather;
use sortie_render::scene::{Scene, TestScene};
use sortie_render::sky::SkyPalette;
use sortie_terrain::Terrain;

use crate::args::SkyViewsArgs;
use crate::harness::{Harness, HarnessError};

/// Sheet rows, top to bottom.
const SUN_ELEVATIONS_DEG: [f32; 6] = [60.0, 30.0, 10.0, 2.0, -4.0, -12.0];
/// Sheet column groups, left to right. The lowest is above the ground at
/// [`SPOT_XZ_M`], which lies at about 1,120 m.
const HEIGHTS_M: [f64; 4] = [500.0, 3_000.0, 9_500.0, 15_000.0];
/// Columns within a group: name and heading from the sun.
const LOOKS: [(&str, f32); 3] = [("towards", 0.0), ("across", 90.0), ("away", 180.0)];
/// Sun azimuth of every tile: over the open valley, not behind the crest.
const SUN_AZIMUTH_DEG: f32 = 118.0;
/// Over the runway, so there is ground, valley and crest in the views.
pub const SPOT_XZ_M: [f64; 2] = [9_840.0, 7_680.0];
/// Heights are above sea level except where the ground is higher; this lifts
/// the lowest tile clear of the valley floor.
const GROUND_M: f64 = 1_123.0;
/// Black gap between tiles, and three times that between altitude groups.
const GAP_PX: usize = 4;

/// Camera altitude for a sheet height: the 500 m tile is above the ground.
fn altitude_m(height_m: f64) -> f64 {
    if height_m < GROUND_M {
        GROUND_M + height_m
    } else {
        height_m
    }
}

/// One row of the sheet.
struct Row {
    name: String,
    sun_dir: [f32; 3],
    /// Compass direction of the light, radians.
    light_azimuth_rad: f32,
    night: NightSky,
    /// The day, if the row shows a real one.
    day: Option<SkyState>,
}

impl Row {
    fn with_sun_at(sun_deg: f32) -> Self {
        let azimuth = SUN_AZIMUTH_DEG.to_radians();
        Self {
            name: format!("sun{sun_deg}"),
            sun_dir: direction(azimuth, sun_deg.to_radians()),
            light_azimuth_rad: azimuth,
            night: NightSky::default(),
            day: None,
        }
    }

    fn of_day(data: &Path, name: &str) -> Result<Self, HarnessError> {
        let day = SkyState::load(data, name)?;
        let map = Terrain::load(&data.join("terrain/sierra"))?;
        let clock = day.at(map.desc.location);
        let (sun, night) = (clock.sun(0.0), clock.night(0.0));
        let moonlit = sun.elevation_rad < -0.1 && night.moon_dir.y > 0.0;
        Ok(Self {
            name: name.to_owned(),
            sun_dir: direction(sun.azimuth_rad as f32, sun.elevation_rad as f32),
            light_azimuth_rad: if moonlit {
                night.moon_dir.x.atan2(-night.moon_dir.z) as f32
            } else {
                sun.azimuth_rad as f32
            },
            night,
            day: Some(day),
        })
    }
}

fn place(frame: &mut Scene, row: &Row, height_m: f64, from_sun_deg: f32) {
    let altitude = altitude_m(height_m);
    frame.camera_pos_m = DVec3::new(SPOT_XZ_M[0], altitude, SPOT_XZ_M[1]);
    frame.view.camera_altitude_m = altitude as f32;
    frame.view.camera = CameraBasis::from_heading_pitch(
        row.light_azimuth_rad + from_sun_deg.to_radians(),
        8f32.to_radians(),
    );
    frame.view.vertical_fov_rad = 70f32.to_radians();
    frame.view.sun_dir = row.sun_dir;
    frame.night = row.night;
}

/// Left edge of column `col` in a sheet of `tile_w` wide tiles.
fn column_x(col: usize, tile_w: usize) -> usize {
    col * (tile_w + GAP_PX) + (col / LOOKS.len()) * 2 * GAP_PX
}

/// Copies `tile` into `sheet` with its top-left corner at (`x`, `y`).
pub fn blit(sheet: &mut RgbaImage, tile: &RgbaImage, x: usize, y: usize) {
    let row_bytes = tile.width as usize * 4;
    let pitch = sheet.width as usize * 4;
    for (i, row) in tile.pixels.chunks_exact(row_bytes).enumerate() {
        let start = (y + i) * pitch + x * 4;
        sheet.pixels[start..start + row_bytes].copy_from_slice(row);
    }
}

/// Renders `<out>/sky-<tier>.png`, and every tile on its own beside it. With
/// weathers given, one sheet for each, named after it.
pub fn run(a: &SkyViewsArgs) -> Result<(), HarnessError> {
    let r = &a.render;
    let mut harness = Harness::new(r.api, r.width, r.height)?;
    harness.renderer().set_sky_effects(a.effects)?;
    if a.weathers.is_empty() {
        return sheet(a, &mut harness, None);
    }
    a.weathers
        .iter()
        .try_for_each(|w| sheet(a, &mut harness, Some(*w)))
}

/// The clouds of a day where they lie at its start, with the lightning of
/// `time_s`.
fn clouds_of(day: &SkyState, time_s: f32) -> CloudWeather {
    CloudWeather {
        time_s: f64::from(time_s),
        ..CloudWeather::new(day, 0.0)
    }
}

fn sheet(
    a: &SkyViewsArgs,
    harness: &mut Harness,
    weather: Option<Weather>,
) -> Result<(), HarnessError> {
    let r = &a.render;
    let mut base = TestScene::Terrain.frame(r.time_s, r.width, r.height);
    if let Some(w) = weather {
        let day = SkyState::default().in_weather(w);
        base.clouds = clouds_of(&day, r.time_s);
        base.palette.haze_density_per_m *= day.haze as f32;
    }
    let heights_m: &[f64] = if a.heights_m.is_empty() {
        &HEIGHTS_M
    } else {
        &a.heights_m
    };
    if let Some([cirrus, middle]) = a.cover {
        (base.clouds.cirrus, base.clouds.middle) = (cirrus, middle);
    }
    let (tile_w, tile_h) = (r.width as usize, r.height as usize);
    let columns = heights_m.len() * LOOKS.len();
    let width = column_x(columns - 1, tile_w) + tile_w;
    let rows: Vec<Row> = if a.skies.is_empty() {
        SUN_ELEVATIONS_DEG
            .into_iter()
            .map(Row::with_sun_at)
            .collect()
    } else {
        let data = find_data_dir().ok_or(HarnessError::MissingDataDir)?;
        let days = a.skies.iter().map(|n| Row::of_day(&data, n));
        days.collect::<Result<_, _>>()?
    };
    let height = rows.len() * (tile_h + GAP_PX) - GAP_PX;
    let mut sheet = RgbaImage {
        width: width as u32,
        height: height as u32,
        pixels: vec![0; width * height * 4],
    };
    let tier = match weather {
        Some(w) => format!("{}-{}", a.tier.name(), w.name()),
        None => a.tier.name().to_owned(),
    };
    for (row, light) in rows.iter().enumerate() {
        for (group, height_m) in heights_m.iter().copied().enumerate() {
            for (look, (look_name, from_sun_deg)) in LOOKS.into_iter().enumerate() {
                let view = format!("{}-{height_m}m-{look_name}", light.name);
                if !a.only.is_empty() && !a.only.iter().any(|o| view.contains(o.as_str())) {
                    continue;
                }
                let mut frame = base.clone();
                if let Some(day) = &light.day {
                    let day = weather.map_or(*day, |w| day.in_weather(w));
                    frame.clouds = clouds_of(&day, r.time_s);
                    frame.palette.haze_density_per_m =
                        SkyPalette::sierra().haze_density_per_m * day.haze as f32;
                }
                place(&mut frame, light, height_m, from_sun_deg);
                if let Some([x, z]) = a.at_m {
                    (frame.camera_pos_m.x, frame.camera_pos_m.z) = (x, z);
                }
                let tile = harness.render_frame(TestScene::Terrain, a.tier, &frame)?;
                let name = format!("{tier}/{view}.png");
                capture::write_png(&r.out_dir.join(name), &tile)?;
                let col = group * LOOKS.len() + look;
                blit(
                    &mut sheet,
                    &tile,
                    column_x(col, tile_w),
                    row * (tile_h + GAP_PX),
                );
            }
        }
    }
    if !a.only.is_empty() {
        return Ok(());
    }
    let path = r.out_dir.join(format!("sky-{tier}.png"));
    capture::write_png(&path, &sheet)?;
    tracing::info!("sky sheet -> {}", path.display());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::Vec3;

    #[test]
    fn views_face_the_sun_as_named_and_stay_above_ground() {
        for (name, from_sun_deg) in LOOKS {
            let mut f = TestScene::Terrain.frame(0.0, 320, 180);
            place(&mut f, &Row::with_sun_at(10.0), 500.0, from_sun_deg);
            let flat = |v: [f32; 3]| Vec3::new(v[0], 0.0, v[2]).normalize();
            let facing = flat(f.view.camera.forward).dot(flat(f.view.sun_dir));
            let want = match name {
                "towards" => 1.0,
                "away" => -1.0,
                _ => 0.0,
            };
            assert!((facing - want).abs() < 1e-3, "{name}: {facing}");
            assert!(f.camera_pos_m.y > GROUND_M + 400.0);
        }
    }

    #[test]
    fn tiles_do_not_overlap() {
        for col in 1..HEIGHTS_M.len() * LOOKS.len() {
            assert!(column_x(col, 320) >= column_x(col - 1, 320) + 320);
        }
    }
}
