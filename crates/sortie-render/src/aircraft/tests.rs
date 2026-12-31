use super::upload::compute_motion_box;
use super::*;
use sortie_assets::MeshVertex;
use sortie_assets::ModelAsset;
use sortie_assets::{ModelNode, PrimitiveData};

fn test_model_with_box(min: Vec3, max: Vec3, wheel_y: Option<f32>) -> ModelAsset {
    let corners = [
        Vec3::new(min.x, min.y, min.z),
        Vec3::new(max.x, min.y, min.z),
        Vec3::new(min.x, max.y, min.z),
        Vec3::new(max.x, max.y, max.z),
    ];
    let vertices = corners
        .into_iter()
        .map(|p| MeshVertex::new(p.to_array(), [0.0, 1.0, 0.0], [0.0, 0.0]))
        .collect();
    let mut empties = sortie_assets::AircraftEmpties::default();
    if let Some(y) = wheel_y {
        empties
            .wheel_contacts
            .push(("wheel_contact_main".to_owned(), Vec3::new(0.0, y, 0.0)));
    }
    ModelAsset {
        label: "test".to_owned(),
        images: Vec::new(),
        materials: Vec::new(),
        nodes: vec![ModelNode {
            name: "body".to_owned(),
            parent: None,
            children: Vec::new(),
            local_translation: Vec3::ZERO,
            local_rotation: Quat::IDENTITY,
            local_scale: Vec3::ONE,
            primitives: vec![PrimitiveData {
                material: None,
                vertices,
                indices: vec![0, 1, 2],
            }],
        }],
        roots: vec![0],
        empties,
        display_quads: Vec::new(),
        total_triangles: 1,
        total_vertices: 4,
    }
}

#[test]
fn motion_box_encompasses_wide_span_tips_and_clears_wheels() {
    let f22 = test_model_with_box(
        Vec3::new(-6.8, -1.8, -9.5),
        Vec3::new(6.8, 3.3, 9.4),
        Some(-1.6),
    );
    let (center, half) = compute_motion_box(&f22);
    assert!(center.x - half.x < -7.7 && center.x + half.x > 7.7);
    assert!(center.y - half.y > -1.5, "floor sits above wheel contact");
    assert!(center.y + half.y > 4.0);

    let b52 = test_model_with_box(
        Vec3::new(-28.2, -3.5, -24.0),
        Vec3::new(28.2, 8.9, 24.5),
        Some(-3.2),
    );
    let (b_center, b_half) = compute_motion_box(&b52);
    assert!(b_center.x - b_half.x < -29.1 && b_center.x + b_half.x > 29.1);
    assert!(b_center.y - b_half.y > -3.1);
    assert!(b_center.z - b_half.z < -24.9 && b_center.z + b_half.z > 25.4);
}

#[test]
fn plume_grows_with_reheat_and_follows_the_petals() {
    assert!(
        plume_size_m(MOVING_EXIT_M, 1.0, 1.0).1 > 2.0 * plume_size_m(MOVING_EXIT_M, 1.0, 0.2).1
    );
    assert!(plume_size_m(MOVING_EXIT_M, 1.0, 1.0).0 > plume_size_m(MOVING_EXIT_M, 0.2, 1.0).0);
}

#[test]
fn only_a_lone_wreck_is_drawn_in_full_on_potato() {
    assert_eq!(wreck_lod(0, 1), 0);
    assert_eq!(wreck_lod(0, 3), 1);
    assert_eq!((wreck_lod(1, 3), wreck_lod(2, 3)), (2, 2));
}

#[test]
fn lod_selection_has_hysteresis_band() {
    assert_eq!(select_lod(100.0, None), 0);
    assert_eq!(select_lod(190.0, Some(0)), 0, "stays LOD0 below 200 m out");
    assert_eq!(
        select_lod(205.0, Some(0)),
        1,
        "switches to LOD1 above 200 m"
    );
    assert_eq!(select_lod(175.0, Some(1)), 1, "stays LOD1 above 165 m in");
    assert_eq!(select_lod(160.0, Some(1)), 0, "switches back below 165 m");
    assert_eq!(select_lod(610.0, Some(1)), 2);
    assert_eq!(select_lod(520.0, Some(2)), 2);
    assert_eq!(select_lod(480.0, Some(2)), 1);
    assert_eq!(select_lod(1700.0, Some(2)), 3);
    assert_eq!(select_lod(1400.0, Some(3)), 3);
    assert_eq!(select_lod(1300.0, Some(3)), 2);
}
