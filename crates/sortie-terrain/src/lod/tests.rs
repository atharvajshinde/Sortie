use super::grid::{GRID_VERTS, HALF, LINE_EAST};
use super::*;
use crate::noise::Fractal;

/// A 257 x 257 hilly test heightfield (4 levels), 20 m spacing.
fn hills() -> Heightfield {
    let n = 257u32;
    let f = Fractal::fbm(5);
    let h: Vec<f32> = (0..n * n)
        .map(|k| {
            let (x, z) = (f64::from(k % n), f64::from(k / n));
            150.0 + 120.0 * f.sample(4, x / 40.0, z / 40.0)
        })
        .collect();
    Heightfield::from_heights(n, 20.0, DVec2::splat(-2560.0), 0.0, 400.0, &h).expect("valid")
}

fn settings() -> LodSettings {
    LodSettings {
        finest_level: 0,
        finest_range_m: 1400.0,
        morph_start_ratio: 0.7,
    }
}

#[test]
fn grid_topology() {
    let g = ChunkGrid::new();
    assert_eq!(g.vertices.len(), NODE_VERTS as usize);
    assert_eq!(
        g.indices.len(),
        ChunkGrid::WHOLE_FIRST + ChunkGrid::WHOLE_INDICES
    );
    assert!(g.indices.iter().all(|&i| u32::from(i) < NODE_VERTS));
    // The repeated blocks equal the first two.
    let q = ChunkGrid::QUADRANT_INDICES;
    assert_eq!(g.indices[..2 * q], g.indices[4 * q..6 * q]);
}

#[test]
fn a_whole_node_is_its_quadrants_without_the_skirts_between_them() {
    let g = ChunkGrid::new();
    let whole = &g.indices[ChunkGrid::WHOLE_FIRST..];
    let on_border = |k: u16| {
        let [i, j, ..] = g.vertices[usize::from(k)].map(u32::from);
        i == 0 || j == 0 || i == CHUNK_CELLS || j == CHUNK_CELLS
    };
    let skirt = |t: &&[u16; 3]| t.iter().any(|&k| g.vertices[usize::from(k)][2] == 1);
    let tris = whole.as_chunks::<3>().0;
    assert_eq!(
        tris.iter().filter(|t| !skirt(t)).count(),
        (CHUNK_CELLS * CHUNK_CELLS * 2) as usize
    );
    let skirts: Vec<_> = tris.iter().filter(skirt).collect();
    assert_eq!(skirts.len(), (4 * CHUNK_CELLS * 2) as usize);
    assert!(skirts.iter().all(|t| t.iter().all(|&k| on_border(k))));
}

#[test]
fn surface_faces_up_and_skirts_face_out_of_their_quadrant() {
    let g = ChunkGrid::new();
    let pos = |k: u16| {
        let v = g.vertices[k as usize];
        DVec3::new(f64::from(v[0]), -f64::from(v[2]), f64::from(v[1]))
    };
    let q = ChunkGrid::QUADRANT_INDICES;
    for (block, &(qx, qz)) in QUADRANTS.iter().enumerate() {
        let centre = DVec3::new(
            (f64::from(qx) + 0.5) * f64::from(HALF),
            0.0,
            (f64::from(qz) + 0.5) * f64::from(HALF),
        );
        for tri in g.indices[block * q..(block + 1) * q].as_chunks::<3>().0 {
            let [a, b, c] = tri.map(pos);
            let n = (b - a).cross(c - a);
            let skirt = tri.iter().any(|&k| g.vertices[k as usize][2] == 1);
            if skirt {
                // Outward: away from the quadrant centre, horizontal.
                let mid = (a + b + c) / 3.0;
                let out = DVec3::new(mid.x - centre.x, 0.0, mid.z - centre.z);
                assert!(n.dot(out) > 0.0, "skirt faces inwards in quadrant {block}");
                assert!(n.y.abs() < 1e-9);
            } else {
                assert!(n.y > 0.0, "surface triangle faces down");
            }
        }
    }
}

#[test]
fn tree_shape_and_morph_targets() {
    let hf = hills();
    let tree = LodTree::build(&hf).expect("valid size");
    assert_eq!(tree.levels(), 4);
    assert_eq!(tree.node_count(), 64 + 16 + 4 + 1);
    assert_eq!(
        tree.vertex_heights().len(),
        tree.node_count() * NODE_VERTS as usize
    );
    // Level 0 vertices sample the heightfield directly; even vertices
    // are their own morph target.
    let block = &tree.vertex_heights()[tree.node_index(0, 2, 3) * NODE_VERTS as usize..];
    let v = block[(4 * CHUNK_VERTS + 6) as usize];
    assert_eq!(v[0], hf.sample(2 * 32 + 6, 3 * 32 + 4));
    assert_eq!(v[0], v[1]);
    // The root does not morph.
    let root = tree.node(3, 0, 0);
    assert_eq!(root.max_morph_m, 0.0);
    assert!(tree.node(0, 0, 0).max_morph_m > 0.0);
    // Skirt vertices copy their edge vertex.
    let skirt = block[(GRID_VERTS + LINE_EAST * CHUNK_VERTS + 7) as usize];
    assert_eq!(skirt, block[(7 * CHUNK_VERTS + 32) as usize]);
    // Bounds contain every vertex.
    for (k, info) in tree.nodes.iter().enumerate() {
        let hs = &tree.vertex_heights()[k * NODE_VERTS as usize..(k + 1) * NODE_VERTS as usize];
        for &[h, _] in hs {
            let m = hf.dequantise(h) as f32;
            assert!(m >= info.min_h_m - 1e-3 && m <= info.max_h_m + 1e-3);
        }
    }
    assert!(
        LodTree::build(
            &Heightfield::from_heights(5, 1.0, DVec2::ZERO, 0.0, 1.0, &[0.0; 25]).expect("valid")
        )
        .is_none()
    );
}

#[test]
fn morph_ranges() {
    let r = LodRanges::new(4, &settings());
    assert_eq!(r.range_m(0), 1400.0);
    assert_eq!(r.range_m(2), 5600.0);
    assert!(r.range_m(3).is_infinite());
    assert_eq!(r.morph(0, 0.0), 0.0);
    // The zone starts at 0.7 * 1400 = 980 m.
    assert_eq!(r.morph(0, 979.0), 0.0);
    assert!((r.morph(0, 1190.0) - 0.5).abs() < 1e-9);
    assert_eq!(r.morph(0, 1400.0), 1.0);
    assert_eq!(r.morph(3, 1e9), 0.0);
    let coarse = LodRanges::new(
        4,
        &LodSettings {
            finest_level: 1,
            ..settings()
        },
    );
    assert_eq!(coarse.range_m(0), 1400.0);
    assert_eq!(coarse.range_m(1), 1400.0);
    assert_eq!(coarse.range_m(2), 2800.0);
}

#[test]
fn validation_rejects_short_ranges() {
    let tree = LodTree::build(&hills()).expect("valid");
    assert!(LodRanges::new(4, &settings()).validate(&tree).is_ok());
    let short = LodSettings {
        finest_range_m: 600.0,
        ..settings()
    };
    assert!(LodRanges::new(4, &short).validate(&tree).is_err());
}

#[test]
fn runs_merge_ring_neighbours() {
    let runs = |m: u8| {
        ChunkDraw {
            level: 0,
            ix: 0,
            iz: 0,
            quadrants: m,
        }
        .runs()
        .map(|(first, count)| {
            let q = ChunkGrid::QUADRANT_INDICES;
            assert_eq!((first % q, count % q), (0, 0));
            (first / q, count / q)
        })
        .collect::<Vec<_>>()
    };
    assert_eq!(runs(0b0001), vec![(0, 1)]);
    assert_eq!(runs(0b0011), vec![(0, 2)]);
    assert_eq!(runs(0b1001), vec![(3, 2)]);
    assert_eq!(runs(0b1101), vec![(2, 3)]);
    assert_eq!(runs(0b0101), vec![(0, 1), (2, 1)]);
    assert_eq!(runs(0), vec![]);
    assert_eq!(runs(0b1011), vec![(3, 3)]);
}

/// Every mask's runs stay inside the index buffer and draw exactly the
/// quadrants in the mask, once each.
#[test]
fn runs_fit_the_index_buffer() {
    let q = ChunkGrid::QUADRANT_INDICES;
    let blocks = ChunkGrid::WHOLE_FIRST / q;
    let whole = ChunkDraw {
        level: 0,
        ix: 0,
        iz: 0,
        quadrants: ChunkDraw::ALL_QUADRANTS,
    };
    assert_eq!(
        whole.runs().collect::<Vec<_>>(),
        [(ChunkGrid::WHOLE_FIRST, ChunkGrid::WHOLE_INDICES)]
    );
    for m in 0u8..15 {
        let draw = ChunkDraw {
            level: 0,
            ix: 0,
            iz: 0,
            quadrants: m,
        };
        let mut drawn = 0u8;
        for (first, count) in draw.runs().map(|(f, n)| (f / q, n / q)) {
            assert!(
                first + count <= blocks,
                "mask {m:04b} run ({first}, {count})"
            );
            for b in first..first + count {
                let bit = 1u8 << (b % 4);
                assert_eq!(
                    drawn & bit,
                    0,
                    "mask {m:04b} draws quadrant {} twice",
                    b % 4
                );
                drawn |= bit;
            }
        }
        assert_eq!(drawn, m, "mask {m:04b}");
    }
}

/// Every point of the map is covered by exactly one drawn quadrant.
fn assert_partition(tree: &LodTree, draws: &[ChunkDraw]) {
    let n = 64;
    let ext = tree.node_size_m(tree.root_level());
    for a in 0..n {
        for b in 0..n {
            let x = tree.origin_m.x + (f64::from(a) + 0.37) / f64::from(n) * ext;
            let z = tree.origin_m.y + (f64::from(b) + 0.61) / f64::from(n) * ext;
            let c = draws.iter().filter(|d| d.covers(tree, x, z)).count();
            assert_eq!(c, 1, "point {x},{z} covered {c} times");
        }
    }
}

fn cameras() -> Vec<DVec3> {
    vec![
        DVec3::new(0.0, 300.0, 0.0),
        DVec3::new(-2400.0, 180.0, 1900.0),
        DVec3::new(900.0, 2500.0, -700.0),
        DVec3::new(5000.0, 400.0, 0.0),
        DVec3::new(-1234.5, 260.0, -2020.25),
    ]
}

#[test]
fn selection_partitions_the_map() {
    let tree = LodTree::build(&hills()).expect("valid");
    let ranges = LodRanges::new(tree.levels(), &settings());
    let mut draws = Vec::new();
    for cam in cameras() {
        tree.select(cam, &ranges, &mut |_| true, &mut draws);
        assert!(!draws.is_empty());
        assert_partition(&tree, &draws);
        // Near the camera the finest level is used.
        let below = draws.iter().find(|d| {
            d.covers(
                &tree,
                cam.x.clamp(-2559.0, 2559.0),
                cam.z.clamp(-2559.0, 2559.0),
            )
        });
        if cam.y < 1000.0 && cam.x.abs() < 2560.0 {
            assert_eq!(below.map(|d| d.level), Some(0));
        }
    }
}

#[test]
fn culling_skips_invisible_boxes() {
    let tree = LodTree::build(&hills()).expect("valid");
    let ranges = LodRanges::new(tree.levels(), &settings());
    let mut all = Vec::new();
    let mut east = Vec::new();
    let cam = DVec3::new(0.0, 300.0, 0.0);
    tree.select(cam, &ranges, &mut |_| true, &mut all);
    tree.select(cam, &ranges, &mut |b| b.max.x > 0.0, &mut east);
    assert!(east.len() < all.len());
    for d in &east {
        let o = tree.node_origin(d.level, d.ix, d.iz);
        assert!(o.x + tree.node_size_m(d.level) > 0.0);
    }
}

/// The rendered surface on both sides of every border between drawn
/// regions agrees (no cracks), for several cameras.
#[test]
fn borders_are_watertight() {
    let hf = hills();
    let tree = LodTree::build(&hf).expect("valid");
    let ranges = LodRanges::new(tree.levels(), &settings());
    let tol = 2.0 * tree.height_quantum_m() + 1e-6;
    let mut draws = Vec::new();
    for cam in cameras() {
        tree.select(cam, &ranges, &mut |_| true, &mut draws);
        let mut worst: f64 = 0.0;
        let mut level_gap = 0;
        // Walk every quadrant border; sample points just either side.
        for d in &draws {
            let o = tree.node_origin(d.level, d.ix, d.iz);
            let s = tree.node_size_m(d.level);
            let step = tree.cell_size_m(0) * 0.5;
            let steps = (s / step) as u32;
            for k in 0..=steps {
                let t = f64::from(k) * step;
                for (x, z, nx, nz) in [
                    (o.x + t, o.y, 0.0, -1.0),
                    (o.x + t, o.y + s, 0.0, 1.0),
                    (o.x, o.y + t, -1.0, 0.0),
                    (o.x + s, o.y + t, 1.0, 0.0),
                    (o.x + t, o.y + s * 0.5, 0.0, 1.0),
                    (o.x + s * 0.5, o.y + t, 1.0, 0.0),
                ] {
                    let eps = 1e-4;
                    let (xi, zi) = (x - nx * eps, z - nz * eps);
                    let (xo, zo) = (x + nx * eps, z + nz * eps);
                    let inside = draws.iter().find(|e| e.covers(&tree, xi, zi));
                    let outside = draws.iter().find(|e| e.covers(&tree, xo, zo));
                    let (Some(a), Some(b)) = (inside, outside) else {
                        continue;
                    };
                    if a == b {
                        continue;
                    }
                    level_gap = level_gap.max(a.level.abs_diff(b.level));
                    let ha = tree.rendered_height(a, &ranges, cam, xi, zi);
                    let hb = tree.rendered_height(b, &ranges, cam, xo, zo);
                    worst = worst.max((ha - hb).abs());
                }
            }
        }
        assert!(
            level_gap <= 1,
            "neighbours {level_gap} levels apart at {cam}"
        );
        assert!(worst <= tol, "crack of {worst:.4} m at camera {cam}");
    }
}

/// The surface under fixed ground points changes smoothly as the camera
/// moves: no LOD pops. The same check without morphing must fail, which
/// shows the test can see pops.
#[test]
fn surface_is_continuous_while_flying() {
    let hf = hills();
    let tree = LodTree::build(&hf).expect("valid");
    let ranges = LodRanges::new(tree.levels(), &settings());
    let probes: Vec<(f64, f64)> = (0..40)
        .map(|k| {
            let a = f64::from(k) * 0.7;
            (
                a.cos() * (300.0 + 55.0 * f64::from(k)),
                a.sin() * (300.0 + 50.0 * f64::from(k)),
            )
        })
        .collect();
    let height_under = |cam: DVec3, x: f64, z: f64, morph: bool, draws: &[ChunkDraw]| {
        let d = draws.iter().find(|d| d.covers(&tree, x, z)).copied();
        d.map(|d| {
            if morph {
                tree.rendered_height(&d, &ranges, cam, x, z)
            } else {
                // Unmorphed: each level's own vertices.
                let flat = LodRanges::new(
                    tree.levels(),
                    &LodSettings {
                        finest_range_m: 1e12,
                        ..settings()
                    },
                );
                tree.rendered_height(&d, &flat, cam, x, z)
            }
        })
    };
    let mut draws = Vec::new();
    for morph in [true, false] {
        let mut prev: Option<Vec<Option<f64>>> = None;
        let mut worst: f64 = 0.0;
        // Fly 4 km east at 220 m in 2 m steps.
        for step in 0..2000 {
            let cam = DVec3::new(-2000.0 + f64::from(step) * 2.0, 220.0, 150.0);
            tree.select(cam, &ranges, &mut |_| true, &mut draws);
            let now: Vec<Option<f64>> = probes
                .iter()
                .map(|&(x, z)| height_under(cam, x, z, morph, &draws))
                .collect();
            if let Some(p) = &prev {
                for (a, b) in p.iter().zip(&now) {
                    if let (Some(a), Some(b)) = (a, b) {
                        worst = worst.max((a - b).abs());
                    }
                }
            }
            prev = Some(now);
        }
        if morph {
            assert!(worst < 0.25, "surface jumped {worst:.3} m in one 2 m step");
        } else {
            assert!(
                worst > 1.0,
                "control: expected pops without morphing, worst {worst:.3}"
            );
        }
    }
}

/// Builds a synthetic nested (core + outer) pair matching the Sierra
/// layout at 1/4 linear scale: outer 513^2 @ 80 m (40.96 km), core 513^2
/// @ 20 m (10.24 km, starting at outer cell 192).
fn nested_hills() -> (Heightfield, Heightfield) {
    let f = Fractal::fbm(4);
    let n = 513u32;
    let outer_ext = f64::from(n - 1) * 80.0; // 40,960 m
    let core_ext = f64::from(n - 1) * 20.0; // 10,240 m
    let outer_orig = DVec2::splat(-outer_ext * 0.5);
    let core_orig = DVec2::splat(-core_ext * 0.5);
    let off = 192usize; // (20480 - 5120) / 80 = 192

    let sample_h = |x: f64, z: f64| -> f32 {
        600.0
            + 400.0 * f.sample(7, x / 2400.0, z / 2400.0)
            + 80.0 * f.sample(11, x / 400.0, z / 400.0)
    };
    let mut core_h = vec![0.0f32; (n * n) as usize];
    for j in 0..n {
        for i in 0..n {
            let x = core_orig.x + f64::from(i) * 20.0;
            let z = core_orig.y + f64::from(j) * 20.0;
            core_h[(j * n + i) as usize] = sample_h(x, z);
        }
    }
    let mut outer_h = vec![0.0f32; (n * n) as usize];
    for j in 0..n {
        for i in 0..n {
            let x = outer_orig.x + f64::from(i) * 80.0;
            let z = outer_orig.y + f64::from(j) * 80.0;
            outer_h[(j * n + i) as usize] = sample_h(x, z);
        }
    }
    // Shared samples inside core
    for j in 0..=(n - 1) / 4 {
        for i in 0..=(n - 1) / 4 {
            outer_h[((off + j as usize) * n as usize) + (off + i as usize)] =
                core_h[((j * 4) * n + (i * 4)) as usize];
        }
    }
    let min_m = 0.0;
    let max_m = 1500.0;
    let outer_hf =
        Heightfield::from_heights(n, 80.0, outer_orig, min_m, max_m, &outer_h).expect("outer");
    let core_hf_raw =
        Heightfield::from_heights(n, 20.0, core_orig, min_m, max_m, &core_h).expect("core");
    let mut q_core = core_hf_raw.samples().to_vec();
    let avg = |a: u16, b: u16| ((u32::from(a) + u32::from(b)).div_ceil(2)) as u16;
    // Enforce div_ceil(2) border halving on all 4 core edges
    let fix = |samples: &mut [u16], get_idx: &dyn Fn(usize) -> usize| {
        for k in (0..(n as usize - 1)).step_by(4) {
            let a = samples[get_idx(k)];
            let b = samples[get_idx(k + 4)];
            let m = avg(a, b);
            samples[get_idx(k + 2)] = m;
            samples[get_idx(k + 1)] = avg(a, m);
            samples[get_idx(k + 3)] = avg(m, b);
        }
    };
    let nu = n as usize;
    fix(&mut q_core, &|i| i);
    fix(&mut q_core, &|i| (nu - 1) * nu + i);
    fix(&mut q_core, &|j| j * nu);
    fix(&mut q_core, &|j| j * nu + (nu - 1));
    let core_hf =
        Heightfield::from_samples(n, 20.0, core_orig, min_m, max_m, q_core).expect("core q");
    (core_hf, outer_hf)
}

#[test]
fn nested_tree_partitions_and_borders_are_watertight() {
    let (core, outer) = nested_hills();
    let full = LodTree::build_nested(&core, &outer).expect("nested");
    let potato = LodTree::build_nested_from(&core, &outer, 2).expect("potato");
    // Levels 0..=6: core L0=16x16 (256), L1=8x8 (64); outer L2..L6 = 256+64+16+4+1 = 341
    assert_eq!(full.levels(), 7);
    assert_eq!(full.node_count(), 256 + 64 + 341);
    assert_eq!(potato.node_count(), 341);

    let cams = [
        DVec3::new(5120.0, 700.0, 0.0),       // right on east core border
        DVec3::new(5120.0, 700.0, 5120.0),    // right on SE corner
        DVec3::new(-5100.0, 2500.0, -5100.0), // above NW corner
        DVec3::new(15000.0, 3000.0, 2000.0),  // far outside core
        DVec3::new(0.0, 1200.0, 0.0),         // centre of core
    ];
    for (tree, finest, range_m, ratio) in [
        (&full, 0, 2200.0, 0.50),
        (&full, 1, 4200.0, 0.50),
        (&potato, 2, 7500.0, 0.62),
    ] {
        let ranges = LodRanges::new(
            tree.levels(),
            &LodSettings {
                finest_level: finest,
                finest_range_m: range_m,
                morph_start_ratio: ratio,
            },
        );
        assert!(ranges.validate(tree).is_ok(), "{:?}", ranges.validate(tree));
        let mut draws = Vec::new();
        for cam in cams {
            tree.select(cam, &ranges, &mut |_| true, &mut draws);
            assert_partition(tree, &draws);
            // Check rendered_height agreement along all 4 core borders
            let half = 5120.0;
            let eps = 0.02;
            let mut worst = 0.0_f64;
            for k in 0..=128 {
                let t = -half + f64::from(k) * (2.0 * half / 128.0);
                let pairs = [
                    (t, -half + eps, t, -half - eps),
                    (t, half - eps, t, half + eps),
                    (-half + eps, t, -half - eps, t),
                    (half - eps, t, half + eps, t),
                ];
                for (ax, az, bx, bz) in pairs {
                    let da = draws.iter().find(|d| d.covers(tree, ax, az)).expect("a");
                    let db = draws.iter().find(|d| d.covers(tree, bx, bz)).expect("b");
                    let ha = tree.rendered_height(da, &ranges, cam, ax, az);
                    let hb = tree.rendered_height(db, &ranges, cam, bx, bz);
                    worst = worst.max((ha - hb).abs());
                }
            }
            assert!(
                worst < 0.1,
                "core border crack {worst:.4} m at finest={finest}, cam={cam}"
            );
        }
    }
}
