use std::path::PathBuf;

use sortie_assets::{ModelAsset, load_glb_without_images};

use super::*;

fn jet() -> (ModelAsset, Rig) {
    jet_of("f16c")
}

fn jet_of(id: &str) -> (ModelAsset, Rig) {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join(format!("../../data/aircraft/{id}/{id}_high_lod0.glb"));
    let model = load_glb_without_images(&path).expect("baked model");
    let rig = Rig::from_model(&model).expect("hinged model");
    (model, rig)
}

/// The jets with twin fins, and how far their wheels hang below the centre of
/// gravity. The Tejas has one engine and is built by the same scripts.
const TWINS: [(&str, f32); 6] = [
    ("f15c", 2.30),
    ("xf15", 2.30),
    ("fa18c", 2.05),
    ("f22a", 2.05),
    ("f35a", 1.95),
    ("tejas", 1.62),
];

/// Those that carry their weapons inside and brake with their other surfaces.
const STEALTH: [&str; 2] = ["f22a", "f35a"];

fn gear_down() -> AircraftAnim {
    AircraftAnim {
        gear_nose_deploy: 1.0,
        gear_main_l_deploy: 1.0,
        gear_main_r_deploy: 1.0,
        ..AircraftAnim::default()
    }
}

fn node(model: &ModelAsset, rig: &Rig, a: &AircraftAnim, name: &str) -> Mat4 {
    rig.worlds(a)[model
        .find_node(name)
        .unwrap_or_else(|| panic!("node {name}"))]
}

/// Model-space points of a node's mesh.
fn points(model: &ModelAsset, rig: &Rig, a: &AircraftAnim, name: &str) -> Vec<Vec3> {
    let m = node(model, rig, a, name);
    let i = model.find_node(name).expect("node");
    model.nodes[i]
        .primitives
        .iter()
        .flat_map(|p| &p.vertices)
        .map(|v| m.transform_point3(Vec3::from_array(v.position)))
        .collect()
}

/// Mean of the points in the aftmost tenth of a part.
fn tail_end(p: &[Vec3]) -> Vec3 {
    let lo = p.iter().map(|q| q.z).fold(f32::INFINITY, f32::min);
    let hi = p.iter().map(|q| q.z).fold(f32::NEG_INFINITY, f32::max);
    let aft: Vec<Vec3> = p
        .iter()
        .copied()
        .filter(|q| q.z < lo + 0.1 * (hi - lo))
        .collect();
    aft.iter().sum::<Vec3>() / aft.len() as f32
}

#[test]
fn rest_pose_matches_the_file() {
    let (model, rig) = jet();
    for (i, m) in rig.worlds(&gear_down()).iter().enumerate() {
        let want = model.rest_world_matrix(i);
        assert!(m.abs_diff_eq(want, 2e-3), "{}", model.nodes[i].name);
    }
}

#[test]
fn hinge_lines_stay_put_at_full_deflection() {
    let (model, rig) = jet();
    let rest = gear_down();
    let full = AircraftAnim {
        flaperon_l_rad: 0.3752,
        flaperon_r_rad: -0.3752,
        lef_l_rad: 0.4363,
        lef_r_rad: 0.4363,
        stabilator_l_rad: -0.4363,
        stabilator_r_rad: 0.4363,
        rudder_rad: std::f32::consts::FRAC_PI_6,
        airbrake_l_rad: std::f32::consts::FRAC_PI_3,
        airbrake_r_rad: std::f32::consts::FRAC_PI_3,
        ..rest
    };
    for name in [
        "flaperon_L",
        "flaperon_R",
        "lef_L",
        "lef_R",
        "stabilator_L",
        "stabilator_R",
        "rudder",
        "airbrake_upper_L",
        "airbrake_lower_R",
    ] {
        let (a, b) = (
            node(&model, &rig, &rest, name),
            node(&model, &rig, &full, name),
        );
        for x in [-1.0, 0.0, 1.0] {
            let p = Vec3::new(x, 0.0, 0.0);
            let moved = a.transform_point3(p).distance(b.transform_point3(p));
            assert!(moved < 1e-3, "{name}: hinge moved {moved} m");
        }
        assert!(!a.abs_diff_eq(b, 0.05), "{name} did not turn");
    }
}

#[test]
fn surfaces_deflect_to_the_side_the_simulation_means() {
    let (model, rig) = jet();
    let rest = gear_down();
    let shift = |a: AircraftAnim, name: &str| {
        tail_end(&points(&model, &rig, &a, name)) - tail_end(&points(&model, &rig, &rest, name))
    };
    // Positive flaperon and stabilator: trailing edge down.
    assert!(
        shift(
            AircraftAnim {
                flaperon_l_rad: 0.2,
                ..rest
            },
            "flaperon_L"
        )
        .y < -0.02
    );
    assert!(
        shift(
            AircraftAnim {
                flaperon_r_rad: 0.2,
                ..rest
            },
            "flaperon_R"
        )
        .y < -0.02
    );
    assert!(
        shift(
            AircraftAnim {
                stabilator_l_rad: 0.2,
                ..rest
            },
            "stabilator_L"
        )
        .y < -0.02
    );
    assert!(
        shift(
            AircraftAnim {
                stabilator_r_rad: 0.2,
                ..rest
            },
            "stabilator_R"
        )
        .y < -0.02
    );
    // Positive rudder: trailing edge to port (+X).
    assert!(
        shift(
            AircraftAnim {
                rudder_rad: 0.2,
                ..rest
            },
            "rudder"
        )
        .x > 0.02
    );
    // Petals part up and down.
    let brakes = AircraftAnim {
        airbrake_l_rad: 1.0,
        airbrake_r_rad: 1.0,
        ..rest
    };
    assert!(shift(brakes, "airbrake_upper_R").y > 0.05);
    assert!(shift(brakes, "airbrake_lower_L").y < -0.05);
    assert!(
        shift(
            AircraftAnim {
                tailhook_deploy: 1.0,
                ..rest
            },
            "tailhook"
        )
        .y < -0.3
    );
    // Positive leading-edge flap: the front edge drops.
    let front = |a: &AircraftAnim| {
        let p = points(&model, &rig, a, "lef_L");
        p.iter()
            .copied()
            .max_by(|a, b| a.z.total_cmp(&b.z))
            .expect("points")
            .y
    };
    assert!(
        front(&AircraftAnim {
            lef_l_rad: 0.3,
            ..rest
        }) < front(&rest) - 0.02
    );
    // Canopy lifts at the front; the nozzle widens.
    let top = |a: &AircraftAnim| {
        let p = points(&model, &rig, a, "canopy");
        p.iter().map(|q| q.y).fold(0.0, f32::max)
    };
    assert!(
        top(&AircraftAnim {
            canopy_open: 1.0,
            ..rest
        }) > top(&rest) + 0.5
    );
    let lip = |a: &AircraftAnim| tail_end(&points(&model, &rig, a, "nozzle_petal_0")).y;
    assert!(
        lip(&AircraftAnim {
            nozzle_open: 1.0,
            ..rest
        }) > lip(&rest) + 0.08
    );
}

#[test]
fn wheels_meet_the_ground_and_follow_the_oleo() {
    let (model, rig) = jet();
    let low = |a: &AircraftAnim, name: &str| {
        points(&model, &rig, a, name)
            .iter()
            .map(|q| q.y)
            .fold(f32::INFINITY, f32::min)
    };
    let pressed = AircraftAnim {
        gear_nose_compress_m: 0.1,
        gear_main_l_compress_m: 0.1,
        gear_main_r_compress_m: 0.1,
        ..gear_down()
    };
    for name in ["gear_nose_wheel", "gear_main_L_wheel", "gear_main_R_wheel"] {
        assert!((low(&gear_down(), name) + 1.92).abs() < 0.015, "{name}");
        assert!((low(&pressed, name) + 1.82).abs() < 0.015, "{name}");
    }
    // The torque links still meet at the knee.
    for leg in ["gear_nose", "gear_main_L", "gear_main_R"] {
        let ends: Vec<Vec3> = ["a", "b"]
            .iter()
            .map(|s| {
                let l = rig
                    .links
                    .iter()
                    .find(|l| model.nodes[l.upper].name.starts_with(leg))
                    .expect("links");
                let len = if *s == "a" {
                    l.len_upper_m
                } else {
                    l.len_lower_m
                };
                node(&model, &rig, &pressed, &format!("{leg}_link_{s}"))
                    .transform_point3(Vec3::Z * len)
            })
            .collect();
        assert!(ends[0].distance(ends[1]) < 2e-3, "{leg}: {ends:?}");
    }
}

#[test]
fn doors_open_before_the_legs_move_and_close_after() {
    let (model, rig) = jet();
    let at = |deploy: f32| AircraftAnim {
        gear_nose_deploy: deploy,
        gear_main_l_deploy: deploy,
        gear_main_r_deploy: deploy,
        ..AircraftAnim::default()
    };
    let turned = |a: f32, b: f32, name: &str| {
        !node(&model, &rig, &at(a), name).abs_diff_eq(node(&model, &rig, &at(b), name), 1e-3)
    };
    for (door, leg) in [
        ("gear_door_nose", "gear_nose"),
        ("gear_door_main_L", "gear_main_L"),
        ("gear_door_main_R", "gear_main_R"),
    ] {
        assert!(turned(0.0, 0.2, door), "{door} opens first");
        assert!(!turned(0.0, 0.25, leg), "{leg} waits for its door");
        assert!(turned(0.25, 0.6, leg), "{leg} swings with the door open");
        assert!(!turned(0.25, 1.0, door), "{door} stays open");
        assert!(!turned(0.85, 1.0, leg), "{leg} is down when it takes load");
    }
}

#[test]
fn stowed_gear_fits_inside_the_closed_doors() {
    let (model, rig) = jet();
    // Deploy just above the point where stowed parts are no longer drawn.
    let up = AircraftAnim {
        gear_nose_deploy: 0.002,
        gear_main_l_deploy: 0.002,
        gear_main_r_deploy: 0.002,
        ..AircraftAnim::default()
    };
    for (i, n) in model.nodes.iter().enumerate() {
        if !n.name.starts_with("gear_")
            || n.name.starts_with("gear_door")
            || n.primitives.is_empty()
        {
            continue;
        }
        assert!(hidden(rig.nodes[i].motion, &AircraftAnim::default()));
        for p in points(&model, &rig, &up, &n.name) {
            assert!(p.y > -1.0, "{} hangs out at {p}", n.name);
            assert!(p.x.abs() < 0.95, "{} sticks out sideways at {p}", n.name);
            assert!(
                (-1.15..3.65).contains(&p.z),
                "{} leaves its bay at {p}",
                n.name
            );
        }
    }
    // The nose wheel lies flat: its axle is upright.
    let axle = node(&model, &rig, &up, "gear_nose_wheel").x_axis;
    assert!(axle.y.abs() > 0.95, "nose axle {axle}");
}

#[test]
fn fired_missiles_leave_starboard_first() {
    let (model, rig) = jet();
    let shown = |fired: u8, name: &str| {
        let a = AircraftAnim {
            missiles_fired: fired,
            ..gear_down()
        };
        let b = rig.nodes[model.find_node(name).expect("missile")]
            .bone
            .expect("mesh");
        rig.pose(&a).bones[usize::from(b)] != Mat4::ZERO
    };
    assert!(shown(0, "missile_tip_L") && shown(0, "missile_tip_R"));
    assert!(shown(1, "missile_tip_L") && !shown(1, "missile_tip_R"));
    assert!(!shown(2, "missile_tip_L"));
}

#[test]
fn wheels_roll_forwards() {
    let (model, rig) = jet();
    let a = AircraftAnim {
        wheel_travel_m: 0.05,
        ..gear_down()
    };
    let top = node(&model, &rig, &a, "gear_main_L_wheel").transform_vector3(Vec3::Y);
    assert!(top.z > 0.1, "the top of the tyre moves forward: {top}");
}

#[test]
fn bones_fit_the_shader_palette() {
    let (_, rig) = jet();
    assert!(rig.bones <= MAX_BONES);
    let shader = include_str!("../../../../data/shaders/bones.vert");
    assert!(shader.contains(&format!("u_bones[{}]", MAX_BONES * 3)));
}

#[test]
fn pilots_head_turns_on_the_neck_and_nothing_else_moves() {
    let (model, rig) = jet();
    let head = rig.head.expect("head");
    let [opaque, glass] = rig.skin(&model);
    let is_head = |b: u8| b == head.bone;
    let count = opaque.vertices.iter().filter(|(_, b)| is_head(*b)).count();
    assert!((200..500).contains(&count), "{count} vertices in the head");
    assert!(glass.vertices.iter().all(|(_, b)| !is_head(*b)));

    let still = rig.pose(&AircraftAnim::default());
    let look = rig.pose(&AircraftAnim {
        head_yaw_rad: 1.0,
        ..AircraftAnim::default()
    });
    let visor = head.helmet + Vec3::new(0.0, 0.0, 0.14);
    let at = |p: &Pose, q| p.bones[usize::from(head.bone)].transform_point3(q);
    assert!(at(&still, visor).distance(visor) < 1e-4);
    // Port is +X, so a look to the right carries the visor to -X.
    assert!(at(&look, visor).x < -0.12);
    assert!(at(&look, head.neck).distance(head.neck) < 1e-4);
    for (i, (a, b)) in still.bones.iter().zip(&look.bones).enumerate() {
        assert!(i == usize::from(head.bone) || a == b, "bone {i} moved");
    }
}

#[test]
fn twins_rest_as_modelled_and_fit_the_palette() {
    for (id, _) in TWINS {
        let (model, rig) = jet_of(id);
        assert!(rig.bones <= MAX_BONES, "{id}: {} bones", rig.bones);
        assert!(rig.head.is_some(), "{id} has a pilot's head");
        for (i, m) in rig.worlds(&gear_down()).iter().enumerate() {
            let want = model.rest_world_matrix(i);
            assert!(
                m.abs_diff_eq(want, 2e-3),
                "{id}: {} is {m} not {want}",
                model.nodes[i].name
            );
        }
    }
}

#[test]
fn twins_surfaces_move_the_way_the_simulation_means() {
    for (id, _) in TWINS.into_iter().filter(|(id, _)| *id != "tejas") {
        let (model, rig) = jet_of(id);
        let rest = gear_down();
        let shift = |a: AircraftAnim, name: &str| {
            tail_end(&points(&model, &rig, &a, name)) - tail_end(&points(&model, &rig, &rest, name))
        };
        let both = AircraftAnim {
            flaperon_l_rad: 0.2,
            flaperon_r_rad: 0.2,
            stabilator_l_rad: 0.2,
            stabilator_r_rad: 0.2,
            rudder_rad: 0.2,
            ..rest
        };
        let surfaces: &[&str] = if id == "f35a" {
            &["flaperon", "stabilator"]
        } else {
            &["flaperon", "flap", "stabilator"]
        };
        for side in ["L", "R"] {
            for name in surfaces {
                let d = shift(both, &format!("{name}_{side}"));
                assert!(d.y < -0.05, "{id}: {name}_{side} moves {d}");
            }
            let d = shift(both, &format!("rudder_{side}"));
            assert!(d.x > 0.05, "{id}: rudder_{side} moves {d}");
        }
        // Rolling moves the ailerons and leaves the flaps alone.
        let roll = AircraftAnim {
            flaperon_l_rad: 0.2,
            flaperon_r_rad: -0.2,
            ..rest
        };
        assert!(shift(roll, "flaperon_L").y < -0.05 && shift(roll, "flaperon_R").y > 0.05);
        if surfaces.contains(&"flap") {
            assert!(shift(roll, "flap_L").length() < 1e-4);
        }
        if STEALTH.contains(&id) {
            continue;
        }
        let brakes = AircraftAnim {
            airbrake_l_rad: 0.5,
            airbrake_r_rad: 0.5,
            ..rest
        };
        assert!(shift(brakes, "airbrake").y > 0.3, "{id}: airbrake opens up");
        let hook = AircraftAnim {
            tailhook_deploy: 1.0,
            ..rest
        };
        assert!(shift(hook, "tailhook").y < -0.3, "{id}: hook drops");
    }
}

#[test]
fn the_elevons_and_the_rudder_of_the_tejas_move() {
    let (model, rig) = jet_of("tejas");
    let rest = gear_down();
    let shift = |a: AircraftAnim, name: &str| {
        tail_end(&points(&model, &rig, &a, name)) - tail_end(&points(&model, &rig, &rest, name))
    };
    let down = AircraftAnim {
        flaperon_l_rad: 0.2,
        flaperon_r_rad: 0.2,
        stabilator_l_rad: 0.2,
        stabilator_r_rad: 0.2,
        rudder_rad: 0.2,
        ..rest
    };
    for name in ["flaperon_L", "flaperon_R", "stabilator_L", "stabilator_R"] {
        let d = shift(down, name);
        assert!(d.y < -0.05, "{name} moves {d}");
    }
    assert!(shift(down, "rudder").x > 0.05);
}

#[test]
fn twins_stand_on_their_wheels_and_fold_them_away() {
    for (id, ground) in TWINS {
        let (model, rig) = jet_of(id);
        let low = |a: &AircraftAnim, name: &str| {
            points(&model, &rig, a, name)
                .iter()
                .map(|q| q.y)
                .fold(f32::INFINITY, f32::min)
        };
        let pressed = AircraftAnim {
            gear_nose_compress_m: 0.1,
            gear_main_l_compress_m: 0.1,
            gear_main_r_compress_m: 0.1,
            ..gear_down()
        };
        // Just above the point where stowed parts are no longer drawn.
        let up = AircraftAnim {
            gear_nose_deploy: 0.002,
            gear_main_l_deploy: 0.002,
            gear_main_r_deploy: 0.002,
            ..AircraftAnim::default()
        };
        for name in ["gear_nose_wheel", "gear_main_L_wheel", "gear_main_R_wheel"] {
            let (a, b) = (low(&gear_down(), name), low(&pressed, name));
            assert!((a + ground).abs() < 0.015, "{id}: {name} at {a}");
            assert!((b - a - 0.1).abs() < 0.015, "{id}: {name} rises {}", b - a);
            let belly = points(&model, &rig, &up, "fuselage")
                .iter()
                .map(|q| q.y)
                .fold(f32::INFINITY, f32::min);
            let stowed = low(&up, name);
            assert!(stowed > belly, "{id}: {name} hangs out at {stowed}");
        }
        // Main wheels lie flat, the nose wheel stays upright.
        let axle = |name: &str| node(&model, &rig, &up, name).x_axis.y.abs();
        assert!(axle("gear_main_L_wheel") > 0.8 && axle("gear_main_R_wheel") > 0.8);
        assert!(axle("gear_nose_wheel") < 0.2);
    }
}

#[test]
fn stealth_jets_brake_with_their_rudders() {
    for id in STEALTH {
        let (model, rig) = jet_of(id);
        let rest = gear_down();
        let brakes = AircraftAnim {
            airbrake_l_rad: 1.0,
            airbrake_r_rad: 1.0,
            ..rest
        };
        let shift = |name: &str| {
            tail_end(&points(&model, &rig, &brakes, name))
                - tail_end(&points(&model, &rig, &rest, name))
        };
        // Port is +X: both trailing edges swing outward.
        assert!(shift("rudder_L").x > 0.05, "{id}: {}", shift("rudder_L"));
        assert!(shift("rudder_R").x < -0.05, "{id}: {}", shift("rudder_R"));
    }
}

#[test]
fn bay_doors_open_downward_or_outward_and_only_for_their_own_bay() {
    for (id, pairs) in [("f22a", &["side", "main"][..]), ("f35a", &["main"][..])] {
        let (model, rig) = jet_of(id);
        let rest = AircraftAnim::default();
        let moved = |a: &AircraftAnim, name: &str| {
            points(&model, &rig, a, name)
                .iter()
                .zip(points(&model, &rig, &rest, name))
                .map(|(p, q)| p.distance(q))
                .fold(0.0, f32::max)
        };
        for pair in pairs {
            let open = |side: f32, main: f32| AircraftAnim {
                bay_side_open: side,
                bay_main_open: main,
                ..rest
            };
            let (own, other) = if *pair == "side" {
                (open(1.0, 0.0), open(0.0, 1.0))
            } else {
                (open(0.0, 1.0), open(1.0, 0.0))
            };
            let doors: Vec<&str> = model
                .nodes
                .iter()
                .filter(|n| n.name.starts_with(&format!("bay_{pair}_")) && !n.primitives.is_empty())
                .map(|n| n.name.as_str())
                .collect();
            assert_eq!(doors.len(), 4, "{id}: {pair} doors {doors:?}");
            for door in doors {
                assert!(moved(&own, door) > 0.1, "{id}: {door} stays shut");
                assert!(moved(&other, door) < 1e-4, "{id}: {door} opens too");
            }
        }
    }
}

#[test]
fn the_petals_of_a_twin_follow_their_own_engine() {
    for (id, petals) in [("f15c", 15), ("fa18c", 12)] {
        let (model, rig) = jet_of(id);
        let rest = AircraftAnim::default();
        let port_only = AircraftAnim {
            nozzle_open: 0.5,
            nozzle_apart: -0.5,
            ..rest
        };
        let moved = |name: &str| {
            let end = |a| tail_end(&points(&model, &rig, a, name));
            (end(&port_only) - end(&rest)).length()
        };
        for k in 0..petals {
            let (port, other) = (
                moved(&format!("nozzle_petal_L_{k}")),
                moved(&format!("nozzle_petal_R_{k}")),
            );
            assert!(port > 0.08, "{id}: petal {k} moves {port} m");
            assert!(other < 1e-5, "{id}: petal {k} of the dead engine moves");
        }
    }
}

#[test]
fn raptor_nozzles_turn_with_the_thrust() {
    let (model, rig) = jet_of("f22a");
    let rest = AircraftAnim::default();
    let up = AircraftAnim {
        nozzle_vector_rad: 0.2,
        ..rest
    };
    let flaps: Vec<&str> = model
        .nodes
        .iter()
        .enumerate()
        .filter(|(i, n)| {
            matches!(rig.nodes[*i].motion, Motion::NozzleFlap(..)) && !n.primitives.is_empty()
        })
        .map(|(_, n)| n.name.as_str())
        .collect();
    assert_eq!(flaps.len(), 4, "{flaps:?}");
    let lift = |name: &str| {
        (tail_end(&points(&model, &rig, &up, name)) - tail_end(&points(&model, &rig, &rest, name)))
            .y
    };
    // All four swing the same way, by about as much.
    let lifts: Vec<f32> = flaps.iter().map(|f| lift(f)).collect();
    for l in &lifts {
        assert!(
            l.abs() > 0.05 && (l / lifts[0] - 1.0).abs() < 0.5,
            "{flaps:?} {lifts:?}"
        );
    }
}

#[test]
fn the_altairs_canards_and_nozzles_move_the_way_the_simulation_means() {
    let (model, rig) = jet_of("xf15");
    let rest = AircraftAnim::default();
    // The same points before and after: once a round nozzle has turned, other
    // points of its rim are the aftmost.
    let moved = |a: &AircraftAnim, name: &str| {
        let (from, to) = (
            points(&model, &rig, &rest, name),
            points(&model, &rig, a, name),
        );
        let lo = from.iter().map(|q| q.z).fold(f32::INFINITY, f32::min);
        let hi = from.iter().map(|q| q.z).fold(f32::NEG_INFINITY, f32::max);
        let aft: Vec<Vec3> = (from.iter().zip(&to))
            .filter(|(q, _)| q.z < lo + 0.1 * (hi - lo))
            .map(|(q, r)| *r - *q)
            .collect();
        aft.iter().sum::<Vec3>() / aft.len() as f32
    };
    let up = AircraftAnim {
        canard_l_rad: 0.2,
        canard_r_rad: 0.2,
        nozzle_vector_rad: 0.2,
        ..rest
    };
    // Leading edge up is trailing edge down.
    for name in ["canard_L", "canard_R"] {
        assert!(moved(&up, name).y < -0.1, "{name}");
    }
    for name in ["nozzle_L", "nozzle_R"] {
        assert!(moved(&up, name).y > 0.15, "{name}");
    }
    let right = AircraftAnim {
        nozzle_yaw_rad: 0.2,
        ..rest
    };
    for name in ["nozzle_L", "nozzle_R"] {
        assert!(
            moved(&right, name).x < -0.15,
            "{name}: exhaust to starboard"
        );
    }
    let apart = AircraftAnim {
        nozzle_split_rad: 0.2,
        ..rest
    };
    assert!(moved(&apart, "nozzle_R").y > 0.15);
    assert!(moved(&apart, "nozzle_L").y < -0.15);
}

#[test]
fn the_tanks_in_the_f16s_model_leave_one_by_one() {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../data/aircraft/f16c");
    for tier in ["high", "potato"] {
        let load = |lod| load_glb_without_images(&dir.join(format!("f16c_{tier}_lod{lod}.glb")));
        let all: Vec<_> = (0..4).map(|lod| load(lod).expect("model")).collect();
        let rig = Rig::from_model(&all[0]).expect("hinged");
        let (_, first) = rig.tanks.expect("tanks");
        assert!(rig.bones <= MAX_BONES);
        for model in &all {
            assert!(has_tanks(model, model.find_node("fuselage").expect("body")));
            let skin = &rig.skin(model)[0];
            for side in [0, 1] {
                let part = skin.vertices.iter().filter(|v| v.1 == first + side);
                let xs: Vec<f32> = part.map(|v| v.0.position[0]).collect();
                assert!(!xs.is_empty() && xs.iter().all(|x| (*x > 0.0) == (side == 0)));
            }
        }
        let gone = AircraftAnim {
            tanks_gone: [false, true],
            ..AircraftAnim::default()
        };
        let bones = rig.pose(&gone).bones;
        let shown = [first, first + 1].map(|b| bones[usize::from(b)] != Mat4::ZERO);
        assert_eq!(shown, [true, false]);
    }
}
