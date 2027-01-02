use glam::{DVec2, DVec3, Vec3};
use sortie_terrain::Terrain;
use sortie_terrain::lod::{Aabb, LodTree};

use crate::atmosphere::QualityTier;
use crate::camera::{CameraBasis, direction};
use crate::lit::view_projection;
use crate::sky::SkyView;

use super::gpu::{RunwaySurface, painted_digits};
use super::{Frustum, PackLook, lod_for_tier};

#[test]
fn pack_programs_carry_their_constants() {
    let with = PackLook { colour: true }.defines();
    let without = PackLook { colour: false }.defines();
    assert!(with.contains("#define HD_COLOUR 1\n") && !without.contains("HD_COLOUR"));
    for d in [with, without] {
        assert!(d.starts_with("#define HD_TILE 1\n") && d.ends_with(")\n"));
        assert!(d.contains("#define HD_INNER vec4(0.98437500, 0.00781250, "));
    }
}

#[test]
fn only_ground_near_the_runway_is_airfield() {
    let rw = RunwaySurface {
        center_xz_m: [1000.0, 500.0],
        // North.
        dir_xz: [0.0, -1.0],
        size_m: [3000.0, 45.0],
        digits: [3.0, 6.0, 1.0, 8.0],
        moved_m: [0.0; 4],
        civil: false,
    };
    let at = |x, z, r| rw.touches(DVec2::new(x, z), r);
    assert!(at(1000.0, 500.0, 1.0));
    assert!(at(1000.0, 500.0 - 1570.0, 1.0));
    assert!(!at(1000.0, 500.0 - 1590.0, 1.0));
    // The base is on the right of the runway, looking along it.
    assert!(at(1470.0, 500.0, 1.0));
    assert!(!at(1490.0, 500.0, 1.0));
    assert!(!at(950.0, 500.0, 1.0));
    assert!(at(950.0, 500.0, 20.0));
}

#[test]
fn single_digit_runways_have_no_leading_zero() {
    assert_eq!(painted_digits(34), (3.0, 4.0));
    assert_eq!(painted_digits(9), (-1.0, 9.0));
}

#[test]
fn frustum_culls_boxes_behind_and_outside() {
    let view = SkyView {
        camera: CameraBasis::from_heading_pitch(0.0, 0.0),
        vertical_fov_rad: 60f32.to_radians(),
        aspect: 16.0 / 9.0,
        camera_altitude_m: 1000.0,
        sun_dir: direction(0.5, 0.5),
    };
    let f = Frustum::from_view_proj(view_projection(&view));
    // Ahead along -Z.
    assert!(f.intersects_aabb_rel(Vec3::new(-5.0, -5.0, -60.0), Vec3::new(5.0, 5.0, -40.0)));
    // Behind camera (+Z).
    assert!(!f.intersects_aabb_rel(Vec3::new(-5.0, -5.0, 10.0), Vec3::new(5.0, 5.0, 20.0)));
    // Far to the right (+X) at z = -50.
    assert!(!f.intersects_aabb_rel(Vec3::new(500.0, -5.0, -60.0), Vec3::new(520.0, 5.0, -40.0)));
    // Straddling the left edge.
    assert!(f.intersects_aabb_rel(Vec3::new(-100.0, -5.0, -60.0), Vec3::new(0.0, 5.0, -40.0)));
}

#[test]
fn tier_lod_settings_validate_without_an_outer_map() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/terrain/nordland");
    let terrain = Terrain::load(&dir).expect("loads nordland");
    // Without its outer part, which every other test here has.
    let tree = LodTree::build(&terrain.heightfield).expect("valid tree");
    for tier in [QualityTier::Potato, QualityTier::Medium, QualityTier::High] {
        let (_, ranges) = lod_for_tier(tier, &tree);
        assert!(
            ranges.validate(&tree).is_ok(),
            "tier {tier:?} failed LOD validation: {:?}",
            ranges.validate(&tree)
        );
    }
}

#[test]
fn sierra_lod_selection_has_no_gaps_or_budget_overrun() {
    lod_selection_has_no_gaps_or_budget_overrun(crate::scene::TestScene::Terrain);
}

/// Its outer map has another centre than the core.
#[test]
fn himalayas_lod_selection_has_no_gaps_or_budget_overrun() {
    lod_selection_has_no_gaps_or_budget_overrun(crate::scene::TestScene::HimalayasPeak);
}

fn lod_selection_has_no_gaps_or_budget_overrun(scene: crate::scene::TestScene) {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../data/terrain")
        .join(scene.map());
    let terrain = Terrain::load(&dir).expect("loads the map");
    let scene = scene.frame(2.0, 1280, 720);
    let vp = view_projection(&scene.view);
    let frustum = Frustum::from_view_proj(vp);
    let full_half = terrain.extent_m() * 0.5;
    let mid = terrain.middle_m();
    for tier in [QualityTier::Potato, QualityTier::Medium, QualityTier::High] {
        let min_level = match tier {
            QualityTier::Potato => 2,
            QualityTier::Medium => 1,
            QualityTier::High => 0,
        };
        let tree = LodTree::build_for_terrain(&terrain, min_level).expect("tree");
        let (settings, ranges) = lod_for_tier(tier, &tree);
        let valid = ranges.validate(&tree);
        assert!(valid.is_ok(), "tier {tier:?} failed validate: {valid:?}");

        // Unculled selection must cover the full map exactly once (no gaps, no overlaps).
        let mut all_draws = Vec::new();
        tree.select(scene.camera_pos_m, &ranges, &mut |_| true, &mut all_draws);
        let probe_n = 80;
        for j in 0..probe_n {
            for i in 0..probe_n {
                let x = mid.x - full_half
                    + (f64::from(i) + 0.37) / f64::from(probe_n) * terrain.extent_m();
                let z = mid.y - full_half
                    + (f64::from(j) + 0.61) / f64::from(probe_n) * terrain.extent_m();
                let count = all_draws.iter().filter(|d| d.covers(&tree, x, z)).count();
                assert_eq!(
                    count, 1,
                    "full-map point ({x:.0},{z:.0}) covered {count} times on {tier:?}"
                );
            }
        }

        let mut draws = Vec::new();
        let mut vis = |b: &Aabb| frustum.intersects_world_aabb(b, scene.camera_pos_m);
        tree.select(scene.camera_pos_m, &ranges, &mut vis, &mut draws);
        let mut draw_calls = 0usize;
        let mut tris = 0usize;
        for d in &draws {
            for (_, count) in d.runs() {
                draw_calls += 1;
                tris += count / 3;
            }
        }
        let mut uncovered = 0usize;
        let step = (terrain.extent_m() / 64.0) as i32;
        let lim = (full_half - 1000.0) as i32;
        for gz in (-lim..=lim).step_by(step as usize) {
            for gx in (-lim..=lim).step_by(step as usize) {
                let (x, z) = (mid.x + f64::from(gx), mid.y + f64::from(gz));
                let h = terrain.height_at(x, z);
                let pt = Aabb {
                    min: DVec3::new(x - 10.0, h - 10.0, z - 10.0),
                    max: DVec3::new(x + 10.0, h + 10.0, z + 10.0),
                };
                if frustum.intersects_world_aabb(&pt, scene.camera_pos_m) {
                    let c = draws.iter().filter(|d| d.covers(&tree, x, z)).count();
                    if c == 0 {
                        uncovered += 1;
                    }
                }
            }
        }
        let mut max_step = 0.0_f64;
        let mut worst = (0.0, 0.0, 0u32, 0u32);
        for d in &draws {
            let o = tree.node_origin(d.level, d.ix, d.iz);
            let s = tree.node_size_m(d.level);
            let eps = 0.05;
            for t in 0..=8 {
                let f = f64::from(t) / 8.0;
                let edges = [
                    (o.x + f * s, o.y + eps, o.x + f * s, o.y - eps),
                    (o.x + f * s, o.y + s - eps, o.x + f * s, o.y + s + eps),
                    (o.x + eps, o.y + f * s, o.x - eps, o.y + f * s),
                    (o.x + s - eps, o.y + f * s, o.x + s + eps, o.y + f * s),
                ];
                for (ax, az, bx, bz) in edges {
                    if !d.covers(&tree, ax, az) {
                        continue;
                    }
                    if let Some(nb) = draws.iter().find(|n| n.covers(&tree, bx, bz)) {
                        let ha = tree.rendered_height(d, &ranges, scene.camera_pos_m, ax, az);
                        let hb = tree.rendered_height(nb, &ranges, scene.camera_pos_m, bx, bz);
                        let gap = (ha - hb).abs();
                        if gap > max_step {
                            max_step = gap;
                            worst = (ax, az, d.level, nb.level);
                        }
                    }
                }
            }
        }
        eprintln!(
            "tier={tier:?} finest={} range={:.0}m valid={valid:?} nodes={} calls={draw_calls} tris={tris} uncovered={uncovered} max_border_gap={max_step:.2}m at ({:.0},{:.0}) L{}->L{}",
            settings.finest_level,
            settings.finest_range_m,
            draws.len(),
            worst.0,
            worst.1,
            worst.2,
            worst.3,
        );
        assert_eq!(
            uncovered, 0,
            "found uncovered terrain inside frustum for {tier:?}"
        );
        assert!(
            max_step < 0.5,
            "border gap {max_step} m too large for {tier:?}"
        );
        match tier {
            QualityTier::Potato => {
                assert!(draw_calls <= 150, "Potato terrain draws {draw_calls} > 150");
                assert!(tris <= 150_000, "Potato terrain tris {tris} > 150_000");
            }
            QualityTier::Medium => {
                assert!(draw_calls <= 400, "Medium terrain draws {draw_calls} > 400");
                assert!(tris <= 500_000, "Medium terrain tris {tris} > 500_000");
            }
            QualityTier::High => {}
        }
    }
}

#[test]
fn sierra_core_outer_agreement_and_border_watertightness() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/terrain/sierra");
    if !dir.join("terrain.ron").is_file() {
        return;
    }
    let terrain = Terrain::load(&dir).expect("loads sierra");
    // Runway must remain fixed at Sierra Range AFB RWY 16/34.
    let af = terrain.desc.airfields.first().expect("airfield");
    assert!((af.center_x_m - 9840.0).abs() < 1e-6);
    assert!((af.center_z_m - 7680.0).abs() < 1e-6);
    assert!((af.elevation_m - 1123.4).abs() < 1e-6);
    assert!(
        (terrain.height_at(af.center_x_m, af.center_z_m) - af.elevation_m).abs() < 0.2,
        "runway center height mismatch"
    );

    let Some(outer) = &terrain.outer else {
        return;
    };
    let core = &terrain.heightfield;
    let ohf = &outer.heightfield;
    assert_eq!(core.min_m(), ohf.min_m());
    assert_eq!(core.max_m(), ohf.max_m());

    // 1. Every shared sample agrees bit-for-bit.
    let off = 768i64;
    for oj in 0..=512i64 {
        for oi in 0..=512i64 {
            assert_eq!(
                core.sample(oi * 4, oj * 4),
                ohf.sample(off + oi, off + oj),
                "shared sample mismatch at ({oi}, {oj})"
            );
        }
    }

    // 2. Whole border line agrees at every 20 m step (within 1 quantum < 0.08 m).
    let core_half = core.extent_m() * 0.5;
    let max_border_diff = core.quantum_m() + 1e-4;
    for k in 0..=2048 {
        let p = -core_half + f64::from(k) * 20.0;
        for (x, z) in [
            (p, -core_half),
            (p, core_half),
            (-core_half, p),
            (core_half, p),
        ] {
            let d = (core.height_at(x, z) - ohf.height_at(x, z)).abs();
            assert!(
                d <= max_border_diff,
                "border height diff {d:.4} m at ({x}, {z})"
            );
        }
    }

    // 3. `Terrain::height_at` is continuous along lines crossing all 4 core borders.
    for &offset in &[-15_000.0, -4_000.0, 0.0, 9_840.0, 18_500.0] {
        for (ax, az, bx, bz) in [
            (offset, -core_half + 0.01, offset, -core_half - 0.01),
            (offset, core_half - 0.01, offset, core_half + 0.01),
            (-core_half + 0.01, offset, -core_half - 0.01, offset),
            (core_half - 0.01, offset, core_half + 0.01, offset),
        ] {
            let step = (terrain.height_at(ax, az) - terrain.height_at(bx, bz)).abs();
            assert!(
                step < 0.1,
                "height_at discontinuity {step:.4} m across border near ({ax}, {az})"
            );
        }
    }

    // 4. `rendered_height` agrees across the core border within 0.1 m on every tier
    //    for cameras near, above, far from the border, and close to all 4 corners.
    let cameras = [
        DVec3::new(9840.0, 1400.0, 20480.0),    // low on south edge
        DVec3::new(9840.0, 5500.0, 20480.0),    // above south edge
        DVec3::new(0.0, 4000.0, -20480.0),      // north edge
        DVec3::new(-20480.0, 4200.0, 0.0),      // west crest edge
        DVec3::new(20480.0, 3000.0, 0.0),       // east edge
        DVec3::new(20480.0, 2500.0, 20480.0),   // SE corner
        DVec3::new(-20480.0, 3800.0, 20480.0),  // SW corner
        DVec3::new(-20480.0, 4200.0, -20480.0), // NW corner
        DVec3::new(20480.0, 3200.0, -20480.0),  // NE corner
        DVec3::new(9840.0, 6000.0, 50000.0),    // far outside core
    ];
    for tier in [QualityTier::Potato, QualityTier::Medium, QualityTier::High] {
        let min_level = match tier {
            QualityTier::Potato => 2,
            QualityTier::Medium => 1,
            QualityTier::High => 0,
        };
        let tree = LodTree::build_for_terrain(&terrain, min_level).expect("tree");
        let (_, ranges) = lod_for_tier(tier, &tree);
        let mut draws = Vec::new();
        for cam in cameras {
            tree.select(cam, &ranges, &mut |_| true, &mut draws);
            let eps = 0.02;
            let mut worst = 0.0_f64;
            for k in 0..=256 {
                let p = -core_half + f64::from(k) * (core.extent_m() / 256.0);
                for (ax, az, bx, bz) in [
                    (p, -core_half + eps, p, -core_half - eps),
                    (p, core_half - eps, p, core_half + eps),
                    (-core_half + eps, p, -core_half - eps, p),
                    (core_half - eps, p, core_half + eps, p),
                ] {
                    let da = draws
                        .iter()
                        .find(|d| d.covers(&tree, ax, az))
                        .expect("core");
                    let db = draws
                        .iter()
                        .find(|d| d.covers(&tree, bx, bz))
                        .expect("outer");
                    let ha = tree.rendered_height(da, &ranges, cam, ax, az);
                    let hb = tree.rendered_height(db, &ranges, cam, bx, bz);
                    worst = worst.max((ha - hb).abs());
                }
            }
            assert!(
                worst < 0.1,
                "border rendered_height crack {worst:.4} m on {tier:?} for cam {cam}"
            );
        }
    }
}
