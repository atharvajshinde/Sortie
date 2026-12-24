//! Nordland as it ships: the sea, the shore, the base and the seam between
//! the two maps, and a few heights against the published ones.

use std::path::Path;

use sortie_terrain::landuse::LandUse;
use sortie_terrain::{Heightfield, LandUseMap, Terrain};

fn nordland() -> Terrain {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/terrain/nordland");
    Terrain::load(&dir).expect("nordland loads")
}

/// Land use at a world point of a map centred on the origin.
fn class_at(map: &LandUseMap, extent_m: f64, x: f64, z: f64) -> LandUse {
    let texel = |v: f64| ((v / extent_m + 0.5) * f64::from(map.size())).floor() as i64;
    map.get(texel(x), texel(z)).class()
}

/// Both levels: heights and land use.
fn levels(t: &Terrain) -> [(&Heightfield, &LandUseMap); 2] {
    let o = t.outer.as_ref().expect("outer map");
    [(&t.heightfield, &t.land_use), (&o.heightfield, &o.land_use)]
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
fn it_has_the_agreed_size_place_and_base() {
    let t = nordland();
    assert_eq!(t.heightfield.extent_m(), 40_960.0);
    assert_eq!(t.extent_m(), 163_840.0);
    assert_eq!(t.min_m(), 0.0, "sample 0 is the sea");
    assert_eq!(t.desc.base_level_m, 0.0);
    assert_eq!(t.desc.sea_level_m, Some(0.0));
    assert_eq!(t.desc.airfields[0].name, "Nordland Air Base (RWY 07/25)");
    assert_eq!((t.desc.airfields[0].heading_deg / 10.0).round(), 7.0);
}

#[test]
fn the_sea_is_flat_and_marked_as_water() {
    let t = nordland();
    for (hf, lu) in levels(&t) {
        let n = i64::from(hf.size());
        let k = i64::from(lu.size()) / (n - 1);
        let (mut sea, mut dry_mark) = (0u32, 0u32);
        for iz in 1..n - 1 {
            for ix in 1..n - 1 {
                if hf.sample(ix, iz) != 0 {
                    continue;
                }
                assert_eq!(hf.height_at_sample(ix, iz), 0.0);
                sea += 1;
                // The four texels round this height.
                let wet = [(0, 0), (-1, 0), (0, -1), (-1, -1)]
                    .iter()
                    .filter(|(a, b)| lu.get(ix * k + a, iz * k + b).class() == LandUse::Water)
                    .count();
                dry_mark += u32::from(wet < 2);
            }
        }
        let share = f64::from(sea) / (n * n) as f64;
        assert!((0.4..0.9).contains(&share), "sea on {share:.2} of the map");
        let wrong = f64::from(dry_mark) / f64::from(sea);
        assert!(wrong < 0.005, "{wrong:.4} of the sea is not marked Water");
    }
}

#[test]
fn water_does_not_climb_the_shore() {
    // Every texel of Water lies on level ground: sea or a flat lake. Rivers
    // and the shores of steep lakes are the exception.
    let t = nordland();
    let (hf, lu) = levels(&t)[0];
    let n = i64::from(lu.size());
    let texel = hf.extent_m() / n as f64;
    let (mut water, mut steep) = (0u32, 0u32);
    for j in (2..n - 2).step_by(3) {
        for i in (2..n - 2).step_by(3) {
            if lu.get(i, j).class() != LandUse::Water {
                continue;
            }
            water += 1;
            let at = |a: i64, b: i64| {
                hf.height_at(
                    hf.origin_m().x + (a as f64 + 0.5) * texel,
                    hf.origin_m().y + (b as f64 + 0.5) * texel,
                )
            };
            let rise = (at(i + 1, j) - at(i - 1, j)).hypot(at(i, j + 1) - at(i, j - 1));
            steep += u32::from(rise > 4.0);
        }
    }
    let share = f64::from(steep) / f64::from(water);
    assert!(share < 0.005, "{share:.4} of the water is steep");
}

#[test]
fn beyond_every_edge_of_the_map_the_sea_goes_on() {
    let t = nordland();
    let o = &t.outer.as_ref().expect("outer map").heightfield;
    let last = i64::from(o.size()) - 1;
    for k in 0..=last {
        for (ix, iz) in [(k, 0), (k, last), (0, k), (last, k)] {
            assert_eq!(o.height_at_sample(ix, iz), 0.0, "edge at {ix}, {iz}");
        }
    }
    // No wall: the ground towards the edge is no steeper than real mountains.
    let mut worst: f64 = 0.0;
    for iz in 0..last {
        for ix in 0..last {
            let edge = ix.min(iz).min(last - ix).min(last - iz);
            if edge < 40 {
                let h = o.height_at_sample(ix, iz);
                worst = worst.max((o.height_at_sample(ix + 1, iz) - h).abs());
                worst = worst.max((o.height_at_sample(ix, iz + 1) - h).abs());
            }
        }
    }
    assert!(worst < 80.0, "{worst:.0} m of rise over 80 m near the edge");
}

#[test]
fn runway_and_base_are_flat_and_dry() {
    let t = nordland();
    let af = &t.desc.airfields[0];
    let flat = |a: f64, l: f64| {
        let (x, z) = beside_runway(&t, a, l);
        let h = t.height_at(x, z);
        assert!((h - af.elevation_m).abs() < 0.05, "{h:.2} m at {a}, {l}");
        let lu = class_at(&t.land_use, t.heightfield.extent_m(), x, z);
        assert_ne!(lu, LandUse::Water, "water at {a}, {l}");
        assert!(!lu.is_canopy(), "trees at {a}, {l}");
    };
    for i in -170..=170 {
        // Runway with its overruns, taxiway and links.
        for a in [-80.0, -40.0, 0.0, 40.0, 125.0, 200.0, 250.0] {
            flat(a, f64::from(i) * 9.2);
        }
    }
    for i in -26..=26 {
        // The buildings, BASE_FAR_M from the runway.
        for a in [280.0, 330.0, 380.0, 446.0] {
            flat(a, f64::from(i) * 20.0);
        }
    }
}

#[test]
fn both_approaches_are_clear() {
    let t = nordland();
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
fn free_flight_starts_over_water_with_a_clear_minute_ahead() {
    let t = nordland();
    let s = t.desc.free_flight;
    let lu = class_at(&t.land_use, t.heightfield.extent_m(), s.x_m, s.z_m);
    assert_eq!(lu, LandUse::Water);
    let (sin, cos) = s.heading_deg.to_radians().sin_cos();
    for k in 0..=60 {
        let d = f64::from(k) * s.speed_mps;
        let ground = t.height_at(s.x_m + sin * d, s.z_m - cos * d);
        assert!(s.altitude_m - ground > 300.0, "{ground:.0} m after {k} s");
    }
}

#[test]
fn core_and_outer_agree() {
    let t = nordland();
    let [(core, _), (outer, _)] = levels(&t);
    // Every fourth core height is the outer one, to the bit.
    for iz in 0..=512 {
        for ix in 0..=512 {
            assert_eq!(
                core.sample(ix * 4, iz * 4),
                outer.sample(768 + ix, 768 + iz)
            );
        }
    }
    // No crack along the border.
    let half = 0.5 * core.extent_m();
    for k in 0..=2048 {
        let v = -half + f64::from(k) * 20.0;
        for (x, z) in [(v, -half), (v, half), (-half, v), (half, v)] {
            let gap = (core.height_at(x, z) - outer.height_at(x, z)).abs();
            assert!(gap < 0.1, "{gap:.2} m at {x}, {z}");
        }
    }
}

#[test]
fn named_peaks_have_their_published_heights() {
    // Places: Kartverket's place names, UTM 33N less the map's centre.
    // Heights: Wikipedia, "Landegode", "Ølfjellet" and "Moskenesøya". Points
    // 20 m or 80 m apart miss the very top, so the map may only be lower.
    let t = nordland();
    for (name, x, z, published, short) in [
        ("Rypdalstinden on Landegode", 1_025.0, -4_836.0, 802.0, 10.0),
        (
            "Olfjellet on Saltfjellet",
            41_120.0,
            65_040.0,
            1_751.0,
            25.0,
        ),
        (
            "Hermannsdalstinden in Lofoten",
            -56_403.0,
            -64_840.0,
            1_029.0,
            40.0,
        ),
    ] {
        let mut top: f64 = 0.0;
        for j in -20..=20 {
            for i in -20..=20 {
                top = top.max(t.height_at(x + 20.0 * f64::from(i), z + 20.0 * f64::from(j)));
            }
        }
        println!("{name}: {top:.1} m, published {published} m");
        assert!(top <= published + 2.0, "{name}: {top:.1} m");
        assert!(top >= published - short, "{name}: {top:.1} m");
    }
}

#[test]
fn highest_and_lowest_core_ground_match_the_source() {
    // Kartverket's highest 20 m point in the core is 795.3 m (Landegode).
    let t = nordland();
    let hf = &t.heightfield;
    let highest = hf.samples().iter().max().map(|q| hf.dequantise(*q));
    let highest = highest.expect("samples");
    assert!((highest - 795.3).abs() < 0.5, "{highest:.1} m");
    // The lowest dry ground is 0.6 m by choice, the sea 0.
    let dry = hf.samples().iter().filter(|q| **q > 0).min();
    let dry = hf.dequantise(*dry.expect("land"));
    assert!((0.0..=0.65).contains(&dry), "{dry:.2} m");
}
