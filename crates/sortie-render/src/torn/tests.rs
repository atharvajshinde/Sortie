use std::path::PathBuf;

use sortie_assets::load_glb_without_images;

use super::*;

const JETS: [&str; 7] = ["f16c", "f15c", "fa18c", "f22a", "f35a", "tejas", "xf15"];

fn cut_lod(id: &str, lod: usize) -> (Skinned, Skinned, Skinned, &'static Breaks) {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join(format!("../../data/aircraft/{id}/{id}_high_lod{lod}.glb"));
    let model = load_glb_without_images(&path).expect("baked model");
    let rig = Rig::from_model(&model).expect("hinged model");
    let breaks = Breaks::of(id);
    let [whole, _] = rig.skin(&model);
    let columns = if lod < 2 { COLUMNS.0 } else { COLUMNS.1 };
    let (body, pieces) = cut(&rig, &model, breaks, columns, [0.5; 2]);
    (whole, body, pieces, breaks)
}

#[test]
fn every_jet_is_cut_without_costing_much() {
    for id in JETS {
        for lod in [1, 2, 3] {
            let (whole, body, pieces, _) = cut_lod(id, lod);
            let n = |m: &Skinned| m.indices.len() / 3;
            assert!(n(&pieces) > 20 && n(&body) > n(&whole) / 3, "{id} {lod}");
            let more = (n(&body) + n(&pieces)) as i64 - n(&whole) as i64;
            assert!(
                (0..6_000).contains(&more),
                "{id} {lod}: {more} more triangles"
            );
        }
    }
}

#[test]
fn pieces_lie_where_the_simulation_has_them() {
    for id in JETS {
        let (_, _, pieces, breaks) = cut_lod(id, 1);
        for s in Section::ALL.into_iter().filter(|s| breaks.has(*s)) {
            let shape = breaks.shape(s);
            let mut seen = 0;
            for (v, bone) in &pieces.vertices {
                if *bone != s as u8 {
                    continue;
                }
                seen += 1;
                // The model has x to port, y up and z ahead.
                let [x, y, z] = v.position.map(f64::from);
                for (k, at) in [z, -x, -y].into_iter().enumerate() {
                    let off = (at - shape.middle_m[k]).abs() - shape.half_m[k];
                    assert!(off < 0.3, "{id} {s:?}: {off:.2} m outside");
                }
            }
            assert!(seen > 0, "{id} {s:?}");
        }
    }
}

#[test]
fn a_part_that_is_still_on_stays_where_it_is() {
    let mut loose = LooseParts::default();
    loose.gone.add(Section::WingR);
    loose.place[Section::WingR as usize] = (Vec3::X * 40.0, Quat::IDENTITY);
    let rows = loose.rows(1);
    assert_eq!(rows.len(), PIECE_BONES * 3);
    assert_eq!(rows[0], [1.0, 0.0, 0.0, 0.0]);
    assert_eq!(rows[3], [1.0, 0.0, 0.0, 40.0]);
    // The starboard missile has been fired, the port one is still there.
    assert_eq!(rows[8 * 3], [0.0; 4]);
    assert_eq!(rows[7 * 3], [1.0, 0.0, 0.0, 0.0]);
}

#[test]
fn dark_faces_stay_inside_the_skin() {
    // Both skins of a wing with a pylon under it, which is open at the top.
    let line = Line {
        section: Section::WingL,
        out: Vec3::X,
        along: Vec3::Z,
        thick: Vec3::Y,
        at_m: 3.0,
        teeth_m: 0.17,
    };
    let seam = |y: f32| Seam {
        a: Vec3::new(3.0, y, 0.0),
        b: Vec3::new(3.0, y, TOOTH_M),
        bone: 0,
    };
    let mut c = Cutter {
        breaks: Breaks::of("f16c"),
        body: Builder::default(),
        pieces: Builder::default(),
        torn: BTreeMap::new(),
    };
    c.torn.insert(
        (Section::WingL as u8, 0),
        (line, vec![seam(0.1), seam(-0.1), seam(-0.5), seam(-0.6)]),
    );
    c.close(&[Mat4::IDENTITY], 0, 2, [0.5; 2]);
    // Two faces in each of two columns, and none in the air between them.
    assert_eq!(c.body.mesh.indices.len(), 2 * 2 * 6);
    let heights = c.body.mesh.vertices.chunks(4).map(|q| {
        let y = q.iter().map(|(v, _)| v.position[1]);
        y.clone().fold(f32::MIN, f32::max) - y.fold(f32::MAX, f32::min)
    });
    assert!(heights.into_iter().all(|h| h < 0.21));
}

#[test]
fn a_flap_that_begins_at_the_cut_goes_with_the_wing() {
    let line = Line::lines(Breaks::of("fa18c"))
        .into_iter()
        .find(|l| l.section == Section::WingL)
        .expect("wing");
    let at = line.at_m;
    let piece = Some(Goes::Piece(Section::WingL as u8));
    assert_eq!(whole_flap(&line, (at - 0.1, at + 2.0), 5), piece);
    assert_eq!(
        whole_flap(&line, (at - 2.0, at + 0.1), 5),
        Some(Goes::Body(5))
    );
    assert_eq!(whole_flap(&line, (at - 2.0, at + 2.0), 5), None);
}

#[test]
fn a_pylon_in_the_cut_stays_in_one_piece() {
    // A pylon at 3.4 m, and a wing from 1 to 6 m that shares no point with it.
    let points = [
        Vec3::new(3.3, 0.0, 0.0),
        Vec3::new(3.5, 0.0, 0.0),
        Vec3::new(3.4, -0.4, 0.0),
        Vec3::new(1.0, 0.1, 0.0),
        Vec3::new(3.2, 0.1, 1.0),
        Vec3::new(6.0, 0.1, 0.0),
    ];
    let parts = narrow_parts(&points, &[0, 1, 2, 3, 4, 5], 3.33);
    assert_eq!(parts.get(&0), Some(&true));
    assert_eq!(parts.get(&2), Some(&true));
    assert!(!parts.contains_key(&4), "the wing is cut");
}
