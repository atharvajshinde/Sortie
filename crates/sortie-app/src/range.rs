//! The bombing range: where it lies on a map, what stands on it, and how it
//! is drawn. It is there in every flight.

use glam::DVec3;
use sortie_render::range::{RING_STEPS, RangeProp, RangePropKind, ring_point};
use sortie_sim::frames;
use sortie_sim::ground::{GroundTarget, GroundTargetKind};
use sortie_terrain::Terrain;
use sortie_terrain::landuse::LandUse;

/// Radii of the painted rings and the width of their paint, metres.
const RINGS_M: [(f32, f32); 3] = [(30.0, 4.0), (75.0, 5.0), (150.0, 6.0)];
/// Nearest and farthest the range may lie from the airbase, metres.
const DISTANCE_M: [f64; 4] = [6_000.0, 7_000.0, 8_000.0, 9_000.0];

/// Everything on the range, in map order from its centre: kind, metres east
/// and south of the centre, and heading in degrees.
const LAYOUT: [(GroundTargetKind, f64, f64, f64); 14] = {
    use GroundTargetKind::{Armour, Container, Truck};
    [
        // The bullseye.
        (Container, -8.0, 0.0, 0.0),
        (Container, 8.0, 0.0, 0.0),
        (Truck, 0.0, 14.0, 90.0),
        // Armour spread between the rings.
        (Armour, 52.0, -30.0, 40.0),
        (Armour, -48.0, -36.0, 320.0),
        (Armour, 6.0, 58.0, 180.0),
        // A convoy, for the gun.
        (Truck, 260.0, -90.0, 0.0),
        (Truck, 260.0, -60.0, 0.0),
        (Truck, 260.0, -30.0, 0.0),
        (Truck, 260.0, 0.0, 0.0),
        (Truck, 260.0, 30.0, 0.0),
        // A small depot.
        (Container, -240.0, 40.0, 15.0),
        (Container, -240.0, 56.0, 15.0),
        (Container, -222.0, 48.0, 105.0),
    ]
};

/// The range on one map.
#[derive(Debug, Clone, Default)]
pub struct Range {
    /// Ground at its centre, render world metres; `None` if the map has no
    /// place for one.
    pub center_m: Option<DVec3>,
    targets: Vec<GroundTarget>,
    rings: Vec<RangeProp>,
}

impl Range {
    /// Finds the flattest dry place within reach of the airbase, or of the
    /// free-flight start on a map without one, and lays the range out there.
    pub fn new(terrain: &Terrain) -> Self {
        let start = terrain.desc.free_flight;
        let (home, heading_deg) = terrain
            .desc
            .airfields
            .first()
            .map_or(((start.x_m, start.z_m), start.heading_deg), |af| {
                ((af.center_x_m, af.center_z_m), af.heading_deg)
            });
        let mut best: Option<(f64, f64, f64)> = None;
        for distance in DISTANCE_M {
            for step in -17..=18 {
                let hdg = (heading_deg + f64::from(step) * 10.0).to_radians();
                let x = home.0 + hdg.sin() * distance;
                let z = home.1 - hdg.cos() * distance;
                // Ahead of the runway if it costs little.
                let behind_m = f64::from(i32::abs(step)) * 0.5;
                if let Some(cost) = unfitness_m(terrain, x, z).map(|m| m + behind_m)
                    && best.is_none_or(|(b, ..)| cost < b)
                {
                    best = Some((cost, x, z));
                }
            }
        }
        let Some((_, x, z)) = best else {
            tracing::warn!("no dry place for a bombing range on this map");
            return Self::default();
        };
        let ground = |x: f64, z: f64| DVec3::new(x, terrain.height_at(x, z), z);
        let center = ground(x, z);
        tracing::info!("bombing range at {x:.0}, {z:.0}");
        let targets = LAYOUT
            .into_iter()
            .map(|(kind, east, south, heading)| {
                let at = frames::render_to_ned_pos(ground(x + east, z + south));
                GroundTarget::new(kind, at, f64::to_radians(heading))
            })
            .collect();
        let rings = RINGS_M
            .into_iter()
            .map(|(radius_m, width_m)| RangeProp {
                kind: RangePropKind::Ring { radius_m, width_m },
                ground_m: center,
                heading_rad: 0.0,
                wrecked: false,
                rim_m: (0..RING_STEPS)
                    .map(|k| {
                        [radius_m, radius_m - width_m].map(|r| {
                            let p = ring_point(k, f64::from(r));
                            (ground(x + p.x, z + p.y).y - center.y) as f32
                        })
                    })
                    .collect(),
            })
            .collect();
        Self {
            center_m: Some(center),
            targets,
            rings,
        }
    }

    /// The targets, whole again.
    pub fn targets(&self) -> Vec<GroundTarget> {
        self.targets.clone()
    }

    /// What to draw, with `targets` as they are now.
    pub fn props(&self, targets: &[GroundTarget]) -> Vec<RangeProp> {
        let mut props = self.rings.clone();
        props.extend(targets.iter().map(|t| RangeProp {
            kind: match t.kind {
                GroundTargetKind::Truck => RangePropKind::Truck,
                GroundTargetKind::Armour => RangePropKind::Armour,
                GroundTargetKind::Container => RangePropKind::Container,
            },
            ground_m: frames::ned_to_render_pos(t.pos_ned_m),
            heading_rad: t.heading_rad,
            wrecked: t.destroyed(),
            rim_m: Vec::new(),
        }));
        props
    }
}

/// How badly `(x, z)` suits a range: metres between its highest and lowest
/// ground, and a few more for every wooded spot. `None` if it is wet, built
/// up or off the map.
fn unfitness_m(terrain: &Terrain, x: f64, z: f64) -> Option<f64> {
    const PER_WOODED_SPOT_M: f64 = 4.0;
    let (mut lo, mut hi, mut wooded) = (f64::MAX, f64::MIN, 0.0);
    for i in -3..=3 {
        for j in -3..=3 {
            let (px, pz) = (x + f64::from(i) * 90.0, z + f64::from(j) * 90.0);
            if !terrain.heightfield.contains(px, pz) || at_sea(terrain, px, pz) {
                return None;
            }
            let cover = cover_at(terrain, px, pz)?;
            if matches!(cover, LandUse::Water | LandUse::Village) {
                return None;
            }
            if cover.is_canopy() {
                wooded += PER_WOODED_SPOT_M;
            }
            let h = terrain.height_at(px, pz);
            (lo, hi) = (lo.min(h), hi.max(h));
        }
    }
    Some(hi - lo + wooded)
}

/// What covers the ground at `(x, z)`: from the detailed core, else from the
/// land around it. `None` off the map.
pub fn cover_at(terrain: &Terrain, x: f64, z: f64) -> Option<LandUse> {
    let core = (&terrain.heightfield, &terrain.land_use);
    let around = terrain
        .outer
        .as_ref()
        .map(|o| (&o.heightfield, &o.land_use));
    let (hf, land_use) = [Some(core), around]
        .into_iter()
        .flatten()
        .find(|(hf, _)| hf.contains(x, z))?;
    let per_m = f64::from(land_use.size()) / hf.extent_m();
    let o = hf.origin_m();
    let at = |p: f64, o: f64| ((p - o) * per_m).floor() as i64;
    Some(land_use.get(at(x, o.x), at(z, o.y)).class())
}

/// True where `(x, z)` is open sea, which goes on beyond the map.
pub fn at_sea(terrain: &Terrain, x: f64, z: f64) -> bool {
    // The sea is exactly flat and land lies above it.
    const LEVEL_WITHIN_M: f64 = 0.05;
    terrain.desc.sea_level_m.is_some_and(|sea_m| {
        !terrain.contains(x, z) || terrain.height_at(x, z) <= sea_m + LEVEL_WITHIN_M
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn every_map_has_a_dry_and_fairly_flat_range() {
        // Norway has nothing flat to spare: its rings lie on a gentle slope.
        for (map, most_m) in [("sierra", 45.0), ("nordland", 85.0), ("himalayas", 45.0)] {
            let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/terrain");
            let terrain = Terrain::load(&dir.join(map)).expect("terrain");
            let range = Range::new(&terrain);
            let c = range.center_m.expect("a place for it");
            let cost = unfitness_m(&terrain, c.x, c.z).expect("dry");
            assert!(cost < most_m, "{map}: {cost:.0} m");
            for t in range.targets() {
                let p = frames::ned_to_render_pos(t.pos_ned_m);
                assert!((p.y - terrain.height_at(p.x, p.z)).abs() < 0.01);
                assert!(!at_sea(&terrain, p.x, p.z));
            }
        }
    }

    #[test]
    fn the_sea_goes_on_past_the_map_and_not_over_the_airfield() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/terrain");
        let terrain = Terrain::load(&dir.join("nordland")).expect("terrain");
        let af = &terrain.desc.airfields[0];
        assert!(!at_sea(&terrain, af.center_x_m, af.center_z_m));
        assert!(at_sea(&terrain, -300_000.0, 0.0));
        // Outside the detailed core, in the open water of the west.
        assert_eq!(
            cover_at(&terrain, -60_000.0, 60_000.0),
            Some(LandUse::Water)
        );
        assert!(at_sea(&terrain, -60_000.0, 60_000.0));
        let dry = Terrain::load(&dir.join("sierra")).expect("terrain");
        assert!(!at_sea(&dry, -300_000.0, 0.0));
    }
}
