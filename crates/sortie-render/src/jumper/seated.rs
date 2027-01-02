//! Who sits in the jets: near the camera the pilot and the seat of the
//! ejection take the place of the simple ones in the model of each jet.

use glam::{Mat4, Vec2, Vec3};

use super::Aboard;
use crate::aircraft::{AircraftGpu, AircraftInstance};
use crate::atmosphere::QualityTier;
use crate::people::in_view_within;
use crate::scene::Scene;

/// Height of a helmet, metres. What it makes in pixels decides the detail.
const HELMET_M: f32 = 0.28;
/// Jets farther away may be drawn from a model whose pilot cannot be left
/// out, metres; Potato changes models earlier.
const FARTHEST_M: f32 = 190.0;
const FARTHEST_POTATO_M: f32 = 75.0;
/// Farthest the head turns to a side, and down and up, radians: as that of the
/// simple pilot.
const YAW_RAD: f32 = 1.4;
const PITCH_RAD: (f32, f32) = (-0.5, 0.8);
/// Breaths of a pilot at ease, rad/s (`estimated`).
const BREATH_RAD_S: f32 = 1.6;

/// Somebody to draw, and the level of detail.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Seated {
    pub(super) who: Aboard,
    pub(super) level: usize,
}

/// What a tier can afford.
struct Means {
    /// Pilots at once.
    most: usize,
    /// Pixels of a helmet from which the finest shape, the middle one and the
    /// coarsest are worth it.
    from_px: [f32; 3],
    farthest_m: f32,
}

impl Means {
    fn of(tier: QualityTier) -> Self {
        let (most, from_px, farthest_m) = match tier {
            QualityTier::Potato => (1, [f32::MAX, 45.0, 5.0], FARTHEST_POTATO_M),
            QualityTier::Medium => (3, [110.0, 13.0, 5.0], FARTHEST_M),
            QualityTier::High => (4, [60.0, 9.0, 4.0], FARTHEST_M),
        };
        Self {
            most,
            from_px,
            farthest_m,
        }
    }

    /// Level of detail for a helmet of `px` pixels, if it is worth any.
    fn level(&self, px: f32) -> Option<usize> {
        self.from_px.iter().position(|least| px >= *least)
    }
}

/// Whether the jet shows a pilot who can be replaced. What a fire has blackened
/// keeps the one it has: the finer one has no soot.
fn has_pilot(a: &AircraftInstance) -> bool {
    let anim = &a.anim;
    !anim.ejected && !anim.crew_apart && anim.burnt <= 0.0 && a.forced_lod.is_none_or(|l| l <= 1)
}

/// The pilot of a jet whose eye point is `eye` in its own axes.
fn pilot_of(a: &AircraftInstance, eye: Vec3, time_s: f32) -> Aboard {
    // Two pilots do not breathe together.
    let phase = f32::from(a.model) * 1.7 + f32::from(a.livery) * 2.3;
    Aboard {
        eye: (a.position_rel_m + a.rotation * eye, a.rotation),
        gaze: Vec2::new(
            a.anim.head_yaw_rad.clamp(-YAW_RAD, YAW_RAD),
            a.anim.head_pitch_rad.clamp(PITCH_RAD.0, PITCH_RAD.1),
        ),
        breath: 0.5 - 0.5 * (BREATH_RAD_S * time_s + phase).cos(),
        time_s: time_s + phase,
        shaken: 0.0,
    }
}

/// Picks the jets of `scene` whose pilots are worth it, nearest first, and
/// takes the simple ones out of them. `height_px` is that of the picture.
pub(super) fn seat(
    fleet: &[AircraftGpu],
    scene: &mut Scene,
    tier: QualityTier,
    view_proj: Mat4,
    height_px: u32,
) -> Vec<Seated> {
    let means = Means::of(tier);
    let tan = (0.5 * scene.view.vertical_fov_rad).tan();
    let px_at_1_m = HELMET_M * height_px as f32 / (2.0 * tan);
    let mut found: Vec<(usize, Seated)> = (scene.aircraft.iter().enumerate())
        .filter(|(_, a)| has_pilot(a) && a.position_rel_m.length() < means.farthest_m)
        .filter_map(|(i, a)| {
            let eye = fleet.get(usize::from(a.model))?.free_seat()?;
            let who = pilot_of(a, eye, scene.time_s);
            let level = means.level(px_at_1_m / who.eye.0.length().max(0.1))?;
            let (middle, radius_m) = who.reach();
            in_view_within(view_proj, middle, radius_m).then_some((i, Seated { who, level }))
        })
        .collect();
    found.sort_by(|(_, a), (_, b)| {
        let far = |s: &Seated| s.who.eye.0.length_squared();
        far(a).total_cmp(&far(b))
    });
    found.truncate(means.most);
    for (i, _) in &found {
        scene.aircraft[*i].anim.crew_apart = true;
    }
    found.into_iter().map(|(_, s)| s).collect()
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use glam::Quat;
    use sortie_assets::ModelAsset;

    use super::*;
    use crate::aircraft::AircraftAnim;
    use crate::rig::Rig;

    fn jet(anim: AircraftAnim) -> AircraftInstance {
        AircraftInstance {
            model: 0,
            livery: 0,
            position_rel_m: Vec3::new(3.0, -2.0, 15.0),
            rotation: Quat::from_rotation_y(0.7),
            anim,
            forced_lod: None,
            agl_m: None,
        }
    }

    /// How much of the seat's surroundings a model draws for `anim`, as the
    /// number of corners that are not collapsed.
    fn corners(model: &ModelAsset, rig: &Rig, anim: &AircraftAnim) -> usize {
        let eye = model.empties.eye_point_cockpit;
        let bones = rig.pose(anim).bones;
        let near = |p: Vec3| {
            let d = p - eye;
            d.x.abs() < 0.35 && (-0.9..0.3).contains(&d.y) && (-0.5..0.5).contains(&d.z)
        };
        rig.skin(model)[0]
            .vertices
            .iter()
            .filter(|(v, bone)| {
                let m = bones[usize::from(*bone)];
                m != Mat4::ZERO && near(m.transform_point3(Vec3::from(v.position)))
            })
            .count()
    }

    #[test]
    fn every_jet_can_give_up_its_simple_pilot_and_is_empty_after_an_ejection() {
        let data = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/aircraft");
        for id in ["f16c", "f15c", "fa18c", "f22a", "f35a", "tejas", "xf15"] {
            for tier in ["high", "potato"] {
                let file = data.join(id).join(format!("{id}_{tier}_lod0.glb"));
                let model = sortie_assets::load_glb_without_images(&file).expect("the model loads");
                let rig = Rig::from_model(&model).expect("it has a skeleton");
                assert_eq!(
                    rig.free_seat(),
                    Some(model.empties.eye_point_cockpit),
                    "{id}"
                );
                let count = |f: fn(&mut AircraftAnim)| {
                    let mut anim = AircraftAnim::default();
                    f(&mut anim);
                    corners(&model, &rig, &anim)
                };
                let (full, free) = (count(|_| ()), count(|a| a.crew_apart = true));
                assert!(
                    full > free + 400,
                    "{id} {tier}: {full} corners, {free} without"
                );
                assert!(
                    count(|a| a.ejected = true) <= free,
                    "{id} {tier}: somebody stays"
                );
            }
        }
    }

    #[test]
    fn nobody_sits_in_a_jet_that_was_left_or_burnt() {
        let with = |f: fn(&mut AircraftAnim)| {
            let mut anim = AircraftAnim::default();
            f(&mut anim);
            has_pilot(&jet(anim))
        };
        assert!(with(|_| ()));
        assert!(!with(|a| a.ejected = true));
        assert!(!with(|a| a.crew_apart = true));
        assert!(!with(|a| a.burnt = 0.4));
        let far = AircraftInstance {
            forced_lod: Some(2),
            ..jet(AircraftAnim::default())
        };
        assert!(!has_pilot(&far));
    }

    #[test]
    fn detail_grows_with_the_helmet() {
        for tier in [QualityTier::Potato, QualityTier::Medium, QualityTier::High] {
            let means = Means::of(tier);
            assert!(means.from_px.is_sorted_by(|a, b| a > b));
            assert_eq!(means.level(1.0), None);
            assert_eq!(means.level(means.from_px[2]), Some(2));
            assert_eq!(means.level(means.from_px[1]), Some(1));
        }
    }

    #[test]
    fn the_eyes_are_where_the_jet_has_them_and_follow_the_head() {
        let anim = AircraftAnim {
            head_yaw_rad: 2.0,
            head_pitch_rad: 0.3,
            ..AircraftAnim::default()
        };
        let a = jet(anim);
        let eye = Vec3::new(0.0, 0.9, 4.0);
        let who = pilot_of(&a, eye, 12.0);
        assert_eq!(who.eye.0, a.position_rel_m + a.rotation * eye);
        assert_eq!(who.gaze, Vec2::new(YAW_RAD, 0.3));
        assert!((0.0..=1.0).contains(&who.breath));
    }
}
