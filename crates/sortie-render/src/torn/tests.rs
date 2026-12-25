use std::path::PathBuf;

use sortie_assets::load_glb_without_images;

use super::*;

const JETS: [&str; 6] = ["f16c", "f15c", "fa18c", "f22a", "f35a", "xf15"];

fn cut_lod(id: &str, lod: usize) -> (Skinned, Skinned, Skinned, &'static Breaks) {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join(format!("../../data/aircraft/{id}/{id}_high_lod{lod}.glb"));
    let model = load_glb_without_images(&path).expect("baked model");
    let rig = Rig::from_model(&model).expect("hinged model");
    let breaks = Breaks::of(id);
    let [whole, _] = rig.skin(&model);
    let (body, pieces) = cut(&rig, &model, breaks, [0.5; 2]);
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
                (0..2_600).contains(&more),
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
