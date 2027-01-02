//! The Himalayas as they ship: the airport, the summits, the lakes, the edge
//! and the seam between a core and an outer map with different centres.

use std::path::Path;

use sortie_core::airfield::{CIVIL_APRON_M, CIVIL_LINKS_M};
use sortie_terrain::desc::AirfieldDesc;
use sortie_terrain::landuse::LandUse;
use sortie_terrain::lod::LodTree;
use sortie_terrain::{Heightfield, LandUseMap, Terrain};

/// How far the middle of the outer map lies east of the core's, metres.
const SHIFT_M: f64 = 40_960.0;

fn himalayas() -> Terrain {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/terrain/himalayas");
    Terrain::load(&dir).expect("himalayas loads")
}

fn class_at(hf: &Heightfield, map: &LandUseMap, x: f64, z: f64) -> LandUse {
    let texel =
        |v: f64, from: f64| ((v - from) / hf.extent_m() * f64::from(map.size())).floor() as i64;
    let o = hf.origin_m();
    map.get(texel(x, o.x), texel(z, o.y)).class()
}

/// World x/z of a point of the runway's own grid: `across` to its right.
fn beside_runway(t: &Terrain, across: f64, along: f64) -> (f64, f64) {
    let af = &t.desc.airfields[0];
    let (s, c) = af.heading_deg.to_radians().sin_cos();
    (
        af.center_x_m + c * across + s * along,
        af.center_z_m + s * across - c * along,
    )
}

#[test]
fn it_has_the_agreed_size_place_and_airport() {
    let t = himalayas();
    assert_eq!(t.heightfield.extent_m(), 40_960.0);
    assert_eq!(t.extent_m(), 163_840.0);
    assert_eq!((t.middle_m().x, t.middle_m().y), (SHIFT_M, 0.0));
    assert!(t.desc.sea_level_m.is_none());
    let af = &t.desc.airfields[0];
    assert_eq!(af.name, "Srinagar Airport (RWY 13/31)");
    assert_eq!(af.numbers(), [13, 31]);
    for (heading_deg, both) in [(340.0, [34, 16]), (4.0, [36, 18]), (92.0, [9, 27])] {
        let other = AirfieldDesc {
            heading_deg,
            number: None,
            ..af.clone()
        };
        assert_eq!(other.numbers(), both);
    }
    // Published: 3,685 m long, 5,429 ft above the sea.
    assert_eq!(af.length_m, 3_685.0);
    assert!((af.elevation_m - 5_429.0 * 0.3048).abs() < 0.1);
    let real = t.height_at(af.center_x_m, af.center_z_m);
    assert!((real - af.elevation_m).abs() < 0.1, "{real:.1} m");
}

#[test]
fn the_summits_have_their_published_heights() {
    let t = himalayas();
    for (name, x, z, published) in [
        ("Nun", 105_440.0, 5_120.0, 7_135.0),
        ("Kun", 108_240.0, 1_600.0, 7_077.0),
    ] {
        let mut top: f64 = 0.0;
        for j in -40..=40 {
            for i in -40..=40 {
                top = top.max(t.height_at(x + 10.0 * f64::from(i), z + 10.0 * f64::from(j)));
            }
        }
        eprintln!("{name}: {top:.1} m, published {published} m");
        assert!((top - published).abs() < 15.0, "{name}: {top:.1} m");
    }
    // And nothing is higher than Nun.
    let o = &t.outer.as_ref().expect("outer").heightfield;
    let top = o.samples().iter().max().map(|q| o.dequantise(*q));
    assert!((top.expect("samples") - 7_135.0).abs() < 1.0, "{top:?}");
}

#[test]
fn the_lakes_are_level_water_at_their_own_height() {
    let t = himalayas();
    let hf = &t.heightfield;
    // Dal lake, east of the town.
    let (x, z) = (-2_500.0, -10_700.0);
    let level = t.height_at(x, z);
    assert!((1_570.0..1_595.0).contains(&level), "{level:.1} m");
    let mut wet = 0;
    for j in -8..=8 {
        for i in -8..=8 {
            let (px, pz) = (x + 50.0 * f64::from(i), z + 50.0 * f64::from(j));
            if class_at(hf, &t.land_use, px, pz) == LandUse::Water {
                wet += 1;
                let h = t.height_at(px, pz);
                assert!((h - level).abs() < 2.0, "{h:.1} m at {px}, {pz}");
            }
        }
    }
    assert!(wet > 150, "{wet} of 289 points are wet");
}

#[test]
fn nobody_meets_a_step_at_the_edge_of_the_map() {
    let t = himalayas();
    let far = t.far.as_ref().expect("far land").heights();
    let (from, side) = (t.origin_m(), t.extent_m());
    let mut worst: f64 = 0.0;
    for k in 0..8_000 {
        let along = (f64::from(k) + 0.5) / 8_000.0 * side;
        for (x, z, dx, dz) in [
            (0.0, along, 1.0, 0.0),
            (side, along, -1.0, 0.0),
            (along, 0.0, 0.0, 1.0),
            (along, side, 0.0, -1.0),
        ] {
            // Just inside and just outside, so that no slope counts.
            let at = |m: f64| t.height_at(from.x + x + dx * m, from.y + z + dz * m);
            worst = worst.max((at(0.01) - at(-0.01)).abs());
        }
    }
    // The map adds gullies of up to 9 m between its samples.
    assert!(worst < 15.0, "a step of {worst:.0} m");
    // The far land itself ends in the plain of the sky.
    let last = i64::from(far.size()) - 1;
    for k in 0..=last {
        for (ix, iz) in [(k, 0), (k, last), (0, k), (last, k)] {
            let h = far.height_at_sample(ix, iz);
            assert!(
                (h - t.desc.base_level_m).abs() < 0.2,
                "{h:.1} at {ix}, {iz}"
            );
        }
    }
}

#[test]
fn runway_and_base_are_flat_and_dry() {
    let t = himalayas();
    let af = &t.desc.airfields[0];
    let flat = |a: f64, l: f64| {
        let (x, z) = beside_runway(&t, a, l);
        let h = t.height_at(x, z);
        assert!((h - af.elevation_m).abs() < 0.07, "{h:.2} m at {a}, {l}");
        let lu = class_at(&t.heightfield, &t.land_use, x, z);
        assert_ne!(lu, LandUse::Water, "water at {a}, {l}");
        assert!(!lu.is_canopy(), "trees at {a}, {l}");
    };
    for i in -200..=200 {
        for a in [-80.0, -40.0, 0.0, 40.0, 125.0, 200.0, 250.0] {
            flat(a, f64::from(i) * 9.5);
        }
    }
    for i in -26..=26 {
        for a in [280.0, 330.0, 380.0, 446.0] {
            let (a, l) = af.layout.placed((a, f64::from(i) * 20.0));
            flat(a, l);
        }
    }
    // The apron of the airliners and the ways to it.
    for (a, l) in (CIVIL_APRON_M.into_iter()).chain(CIVIL_LINKS_M.into_iter().flatten()) {
        flat(a, l);
    }
}

#[test]
fn both_approaches_are_clear() {
    let t = himalayas();
    let af = &t.desc.airfields[0];
    for end in [-1.0, 1.0] {
        for k in 0..120 {
            let out = f64::from(k) * 100.0;
            // 15 m over the threshold, 3 degrees.
            let path = af.elevation_m + 15.0 + out * 3.0_f64.to_radians().tan();
            for a in [-100.0, 0.0, 100.0] {
                let (x, z) = beside_runway(&t, a, end * (0.5 * af.length_m + out));
                let room = path - t.height_at(x, z);
                assert!(room > 10.0, "{room:.0} m of room {out} m out, end {end}");
            }
        }
    }
}

#[test]
fn free_flight_starts_high_enough_with_a_clear_minute_ahead() {
    let t = himalayas();
    let s = t.desc.free_flight;
    let (sin, cos) = s.heading_deg.to_radians().sin_cos();
    for k in 0..=60 {
        let d = f64::from(k) * s.speed_mps;
        let ground = t.height_at(s.x_m + sin * d, s.z_m - cos * d);
        assert!(s.altitude_m - ground > 300.0, "{ground:.0} m after {k} s");
    }
}

#[test]
fn core_and_outer_agree() {
    let t = himalayas();
    let core = &t.heightfield;
    let outer = &t.outer.as_ref().expect("outer map").heightfield;
    // Every fourth core height is the outer one, to the bit.
    for iz in 0..=512 {
        for ix in 0..=512 {
            assert_eq!(
                core.sample(ix * 4, iz * 4),
                outer.sample(256 + ix, 768 + iz)
            );
        }
    }
    let half = 0.5 * core.extent_m();
    for k in 0..=2048 {
        let v = -half + f64::from(k) * 20.0;
        for (x, z) in [(v, -half), (v, half), (-half, v), (half, v)] {
            let gap = (core.height_at(x, z) - outer.height_at(x, z)).abs();
            assert!(gap < 0.1, "{gap:.2} m at {x}, {z}");
        }
    }
    for level in 0..=2 {
        assert!(LodTree::build_for_terrain(&t, level).is_some(), "{level}");
    }
}
