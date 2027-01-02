//! Compares what the simulation takes for solid with what is drawn: the
//! airbase against `sortie_core::solids`, and the jets' models against their
//! hulls in `sortie_sim::solids`.

use std::path::{Path, PathBuf};

use glam::{DVec2, DVec3};
use sortie_core::solids::{PARKED_TURN_RAD, Solid, base};
use sortie_sim::aircraft::AircraftSpec;
use sortie_sim::solids::Hull;
use sortie_terrain::{AirfieldDesc, Terrain};

use crate::airbase::{Airbase, Frame, build_airbase, parked_jets};
use crate::atmosphere::QualityTier;

fn data() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data")
}

/// The base in runway space: across, along and height above the ground.
struct Drawn {
    base: Airbase,
    frame: Frame,
    triangles: Vec<[DVec3; 3]>,
    /// Detail that is only drawn close up.
    close: Vec<[DVec3; 3]>,
}

/// Things lower than this pass under a jet.
const LOW_M: f64 = 0.7;
/// A jet on its wheels reaches no higher than this.
const TAXI_REACH_M: f64 = 6.0;

fn draw() -> Drawn {
    let terrain = Terrain::load(&data().join("terrain/sierra")).expect("sierra");
    let af: &AirfieldDesc = terrain.desc.airfields.first().expect("airfield");
    let base = build_airbase(&terrain, af, QualityTier::High);
    let frame = Frame::new(af);
    let point = |v: &[u8]| {
        let f = |k: usize| f64::from(f32::from_ne_bytes([v[k], v[k + 1], v[k + 2], v[k + 3]]));
        let (x, y, z) = (f(0), f(4), f(8));
        let ground = terrain.height_at(af.center_x_m + x, af.center_z_m + z) - af.elevation_m;
        let p = DVec2::new(x, z);
        DVec3::new(p.dot(frame.right), p.dot(frame.along), y - ground)
    };
    let shapes = |mesh: &[u8]| -> Vec<[DVec3; 3]> {
        (mesh.chunks(28 * 3))
            .map(|t| [point(&t[..28]), point(&t[28..56]), point(&t[56..])])
            .collect()
    };
    let mut triangles = shapes(&base.mesh);
    // The runway's lights, signs and windsocks break off.
    triangles.retain(|t| t.iter().all(|p| p.x > 195.0));
    let close = base.close.iter().flat_map(|p| shapes(&p.bytes)).collect();
    Drawn {
        base,
        frame,
        triangles,
        close,
    }
}

/// How far a point lies outside a solid: beside it, and above or below.
fn outside(s: &Solid, p: DVec3) -> (f64, f64) {
    let d = DVec2::new(p.x - s.centre_m.0, p.y - s.centre_m.1);
    let (sin, cos) = s.turn_rad.sin_cos();
    let local = DVec2::new(d.x * cos - d.y * sin, d.x * sin + d.y * cos);
    let beside = (local.abs() - DVec2::new(s.half_m.0, s.half_m.1)).max(DVec2::ZERO);
    let (low, high) = s.height_m;
    (beside.length(), (p.z - high).max(low - p.z).max(0.0))
}

/// Distance in the plan from a point to a triangle.
fn plan_distance(t: &[DVec3; 3], p: DVec2) -> f64 {
    let c = t.map(|v| v.truncate());
    let side = |k: usize| (c[(k + 1) % 3] - c[k]).perp_dot(p - c[k]);
    let s = [side(0), side(1), side(2)];
    let area = (c[1] - c[0]).perp_dot(c[2] - c[0]).abs();
    if area > 1e-6 && (s.iter().all(|x| *x >= 0.0) || s.iter().all(|x| *x <= 0.0)) {
        return 0.0;
    }
    (0..3)
        .map(|k| {
            let way = c[(k + 1) % 3] - c[k];
            let along = ((p - c[k]).dot(way) / way.length_squared().max(1e-9)).clamp(0.0, 1.0);
            p.distance(c[k] + way * along)
        })
        .fold(f64::INFINITY, f64::min)
}

#[test]
fn everything_drawn_on_the_base_is_solid() {
    let drawn = draw();
    let solids = base();
    let mut through = Vec::new();
    for p in drawn.triangles.iter().flatten() {
        // Aerials and the lamp on the tower's roof.
        let aerial = p.z > 27.0 && (p.x - 249.0).abs() < 8.0;
        if p.z < LOW_M || aerial {
            continue;
        }
        // Higher up only a crash gets there; eaves and roofs may be rough.
        let slack = if p.z < TAXI_REACH_M { 0.4 } else { 2.3 };
        let covered = solids.iter().any(|s| {
            let (beside, above) = outside(s, *p);
            beside < slack && above < slack
        });
        if !covered {
            through.push(format!("{:.1}, {:.1}, height {:.1}", p.x, p.y, p.z));
        }
    }
    through.dedup();
    assert!(
        through.is_empty(),
        "a jet passes through {} drawn points, the first at (across, along): {:#?}",
        through.len(),
        &through[..through.len().min(20)]
    );
}

#[test]
fn nothing_is_solid_that_is_not_drawn() {
    let drawn = draw();
    for s in base() {
        let slack = 0.5 + 0.12 * s.half_m.0.min(s.half_m.1);
        let (low, high) = s.height_m;
        let near: Vec<_> = (drawn.triangles.iter().chain(&drawn.close))
            .filter(|t| t.iter().any(|p| p.z >= low - 1.5) && t.iter().any(|p| p.z <= high + 1.5))
            .collect();
        let (sin, cos) = s.turn_rad.sin_cos();
        for (a, l) in [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)] {
            let (a, l) = (a * s.half_m.0, l * s.half_m.1);
            let corner = DVec2::new(
                s.centre_m.0 + a * cos + l * sin,
                s.centre_m.1 - a * sin + l * cos,
            );
            let gap = (near.iter())
                .map(|t| plan_distance(t, corner))
                .fold(f64::INFINITY, f64::min);
            assert!(
                gap < slack,
                "nothing within {gap:.1} m of {corner:.1} of {s:?}"
            );
        }
    }
}

#[test]
fn every_footprint_is_solid() {
    let drawn = draw();
    let solids = base();
    for f in &drawn.base.footprints {
        let corners = f
            .corners
            .map(|c| DVec2::new(c.dot(drawn.frame.right), c.dot(drawn.frame.along)));
        let middle = corners.iter().sum::<DVec2>() / 4.0;
        // Signs at the taxiway break off.
        if middle.x < 170.0 {
            continue;
        }
        // Round things have a square footprint, so not quite to the corners,
        // and light passes things that are open between their corners.
        let reach = if f.shade < 1.0 { 0.0 } else { 0.75 };
        for c in corners
            .iter()
            .map(|c| middle + (*c - middle) * reach)
            .chain([middle])
        {
            // At any height: domes and tanks on legs stand out above.
            let solid = solids.iter().any(|s| outside(s, c.extend(1.0)).0 < 0.3);
            assert!(solid, "{c:.1} of the footprint at {middle:.1}");
        }
    }
}

#[test]
fn parked_jets_are_solid_where_they_are_drawn() {
    let terrain = Terrain::load(&data().join("terrain/sierra")).expect("sierra");
    let af = terrain.desc.airfields.first().expect("airfield");
    let frame = Frame::new(af);
    let jets = parked_jets(af);
    for (jet, stand) in jets.iter().zip(sortie_core::airfield::PARKED_STANDS) {
        let (across, along) = sortie_core::airfield::stand_m(stand);
        let d = DVec2::new(
            jet.ground_m.x - af.center_x_m,
            jet.ground_m.z - af.center_z_m,
        );
        let here = DVec2::new(d.dot(frame.right), d.dot(frame.along));
        assert!(here.distance(DVec2::new(across, along)) < 1e-6);
        let turn = jet.heading_rad - af.heading_deg.to_radians() - PARKED_TURN_RAD;
        assert!(turn.sin().abs() < 1e-9 && turn.cos() > 0.0);
    }
}

#[test]
fn hulls_follow_the_models() {
    for id in ["f16c", "f15c", "fa18c", "f22a", "f35a", "tejas", "xf15"] {
        let dir = data().join("aircraft").join(id);
        let spec = AircraftSpec::load(&dir.join("aircraft.ron")).expect("spec");
        let model =
            sortie_assets::load_glb_without_images(&dir.join(format!("{id}_high_lod1.glb")))
                .expect("model");
        let hull = Hull::of(&spec);
        let (mut points, mut out, mut worst) = (0, 0, 0.0_f64);
        let (mut low, mut high) = (DVec3::MAX, DVec3::MIN);
        for (k, node) in model.nodes.iter().enumerate() {
            let hangs = ["gear", "airbrake", "tailhook", "bay_"];
            if hangs.iter().any(|h| node.name.starts_with(h)) {
                continue;
            }
            let place = model.rest_world_matrix(k);
            for v in node.primitives.iter().flat_map(|p| &p.vertices) {
                let p = place.transform_point3(v.position.into()).as_dvec3();
                // glTF: x to the left, y up, z forward.
                let p = DVec3::new(p.z, -p.x, -p.y);
                (low, high) = (low.min(p), high.max(p));
                let gap = (hull.boxes.iter())
                    .map(|b| {
                        let d = (p - DVec3::from(b.centre_m)).abs() - DVec3::from(b.half_m);
                        d.max(DVec3::ZERO).length()
                    })
                    .fold(f64::INFINITY, f64::min);
                points += 1;
                out += usize::from(gap > 0.3);
                worst = worst.max(gap);
            }
        }
        let share = out as f64 / f64::from(points);
        assert!(
            share < 0.06 && worst < 1.2,
            "{id}: {share:.3} outside, {worst:.2} m"
        );
        let (mut from, mut to) = (DVec3::MAX, DVec3::MIN);
        for b in hull.boxes {
            let (c, h) = (DVec3::from(b.centre_m), DVec3::from(b.half_m));
            (from, to) = (from.min(c - h), to.max(c + h));
        }
        let off = (from - low).abs().max((to - high).abs());
        assert!(off.x < 0.3 && off.y < 0.3 && off.z < 0.5, "{id}: {off:.2}");
    }
}
