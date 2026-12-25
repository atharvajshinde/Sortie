//! `map-views`: pictures of any map from given places, for judging ground,
//! sea and air by eye.

use glam::DVec3;
use sortie_core::ships::{Ship, load_traffic};
use sortie_core::sky_state::SkyState;
use sortie_render::camera::{CameraBasis, direction};
use sortie_render::capture;
use sortie_render::clouds::CloudWeather;
use sortie_render::scene::{TestScene, map_air};
use sortie_render::ships::ShipScene;
use sortie_terrain::Terrain;
use sortie_terrain::pack::Pack;

use crate::args::MapViewsArgs;
use crate::harness::{Harness, HarnessError};

/// Renders `<out>/<tier>-<name>.png` for every pose.
pub fn run(a: &MapViewsArgs) -> Result<(), HarnessError> {
    let r = &a.render;
    let data = sortie_core::paths::find_data_dir().ok_or(HarnessError::MissingDataDir)?;
    let terrain = Terrain::load(&data.join("terrain").join(&a.map))?;
    let mut harness = Harness::new(r.api, r.width, r.height)?;
    harness.use_map(&a.map);
    let time_s = f64::from(r.time_s);
    let mut ships = Ship::fleet(&load_traffic(&data.join("terrain").join(&a.map))?);
    let mark = a.ship.and_then(|i| ships.get_mut(i));
    let from = mark.map(|ship| {
        if let Some(ago_s) = a.sunk_s {
            let at_s = time_s - ago_s;
            while !ship.is_sinking() {
                let deck = ship.pose(at_s).world(DVec3::new(2.0, 9.0, -6.0));
                ship.hit_by_bomb(deck, at_s);
            }
        }
        let pose = ship.pose(time_s);
        (pose.pos_m, pose.heading_rad)
    });
    if let Some(file) = &a.pack {
        harness.use_pack(Pack::open(file)?);
    }
    for (name, [x, alt, z, heading, pitch]) in &a.poses {
        let mut frame = TestScene::Terrain.frame(r.time_s, r.width, r.height);
        frame.palette = map_air(terrain.desc.sky);
        frame.camera_pos_m = DVec3::new(*x, *alt, *z);
        frame.view.camera_altitude_m = *alt as f32;
        let mut heading = heading.to_radians();
        if let Some((at, bow)) = from {
            let (sin, cos) = bow.sin_cos();
            let aside = DVec3::new(cos, 0.0, sin) * *x - DVec3::new(sin, 0.0, -cos) * *z;
            frame.camera_pos_m = DVec3::new(at.x, *alt, at.z) + aside;
            heading += bow;
        }
        frame.ships = ShipScene {
            ships: ships.clone(),
            time_s,
        };
        let (heading, pitch) = (heading as f32, pitch.to_radians() as f32);
        frame.view.camera = CameraBasis::from_heading_pitch(heading, pitch);
        frame.view.sun_dir = direction(a.sun_deg[0].to_radians(), a.sun_deg[1].to_radians());
        let day = match &a.sky {
            Some(name) => Some(SkyState::load(&data, name)?),
            None => a.weather.map(|_| SkyState::default()),
        };
        if let Some(day) = day {
            let day = a.weather.map_or(day, |w| day.in_weather(w));
            if a.sky.is_some() {
                let clock = day.at(terrain.desc.location);
                let sun = clock.sun(0.0);
                frame.view.sun_dir = direction(sun.azimuth_rad as f32, sun.elevation_rad as f32);
                frame.night = clock.night(0.0);
            }
            frame.clouds = CloudWeather {
                time_s: f64::from(r.time_s),
                ..CloudWeather::new(&day, 0.0)
            };
            frame.palette.haze_density_per_m *= day.haze as f32;
        }
        let image = harness.render_frame(TestScene::Terrain, a.tier, &frame)?;
        let path = r.out_dir.join(format!("{}-{name}.png", a.tier.name()));
        capture::write_png(&path, &image)?;
        tracing::info!("{name} -> {}", path.display());
    }
    Ok(())
}
