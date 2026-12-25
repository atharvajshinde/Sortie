//! What is drawn after a jet is lost: its pieces, and pilots under parachutes.

use glam::{DVec3, Quat, Vec2, Vec3};
use sortie_core::breakup::{Breaks, Section, Sections};
use sortie_render::color::Rgba8;
use sortie_render::effects::BillboardParticle;
use sortie_render::jumper::{Jumper, JumperPose, Parachute};
use sortie_render::torn::LooseParts;
use sortie_sim::combat::{CombatAircraft, CombatWorld};
use sortie_sim::ejection::Verdict;
use sortie_sim::escape::Escape;
use sortie_sim::frames;
use sortie_sim::stores::Slot;

use crate::drawn::Blend;

/// Ejections farther from the camera than this are not drawn, metres.
const SEEN_M: f64 = 9_000.0;

/// The pieces of a jet that is drawn at `at` with this turn.
pub fn loose_parts(ac: &CombatAircraft, blend: Blend, at: DVec3, turn: Quat) -> LooseParts {
    let mut out = LooseParts::default();
    let breaks = Breaks::of(&ac.airframe.spec.id);
    let to_jet = turn.inverse();
    for (s, piece) in ac.pieces.iter() {
        let (pos, att) = blend.loose(piece);
        let [ahead, right, down] = breaks.shape(s).middle_m;
        let middle = DVec3::new(-right, -down, ahead).as_vec3();
        let turned = to_jet * frames::sim_quat_to_render_gltf(att);
        let moved = to_jet * (frames::ned_to_render_pos(pos) - at).as_vec3();
        out.gone.add(s);
        out.place[s as usize] = (moved - turned * middle, turned);
    }
    out
}

/// Bit for each of `slots` that went with a wing.
pub fn slots_torn(ac: &CombatAircraft, slots: &[Slot], gone: Sections) -> u32 {
    let from_m = Breaks::of(&ac.airframe.spec.id).wing_from_m;
    let torn = |right_m: f64| {
        let side = if right_m > 0.0 {
            Section::WingR
        } else {
            Section::WingL
        };
        u32::from(right_m.abs() > from_m && gone.has(side))
    };
    if slots.is_empty() {
        // The bare pair, starboard first.
        let out_m = ac.airframe.rail_half_span_m;
        return torn(out_m) | torn(-out_m) << 1;
    }
    let all = slots.iter().enumerate();
    all.fold(0, |m, (i, s)| m | (torn(s.pos_body_m.y) << i))
}

/// Every ejection near the camera, those from old wrecks too.
pub fn jumpers(
    world: &CombatWorld,
    blend: Blend,
    cam_pos: DVec3,
    ground: &impl Fn(f64, f64) -> f64,
) -> Vec<Jumper> {
    let all = world.aircraft.iter().chain(&world.wrecks);
    all.filter_map(|ac| ac.escape.as_ref())
        .filter(|e| pilot_at(e, blend).distance(cam_pos) < SEEN_M)
        .map(|e| jumper(e, blend, cam_pos, ground))
        .collect()
}

/// The fire of the rockets under the seats, for the effects of the frame.
pub fn rocket_fire(world: &CombatWorld, blend: Blend, cam_pos: DVec3) -> Vec<BillboardParticle> {
    let all = world.aircraft.iter().chain(&world.wrecks);
    let burning = (all.filter_map(|ac| ac.escape.as_ref())).filter(|e| e.burns());
    let puff = |e: &Escape, k: u8| {
        let back = f32::from(k) / 7.0;
        let (pos, att) = blend.loose(&e.seat);
        let down = att * DVec3::new(-0.15, 0.0, 0.55 + 2.4 * f64::from(back));
        BillboardParticle {
            pos_rel_m: (frames::ned_to_render_pos(pos + down) - cam_pos).as_vec3(),
            radius_m: 0.22 + 0.5 * back,
            color: Rgba8([255, 205 - 14 * k, 120 - 14 * k, 235 - 28 * k]),
            additive: true,
        }
    };
    burning
        .flat_map(|e| (0..8).map(move |k| puff(e, k)))
        .collect()
}

/// Where the pilot is drawn, in the render world.
pub fn pilot_at(e: &Escape, blend: Blend) -> DVec3 {
    frames::ned_to_render_pos(blend.moved(e.pilot_ned_m, e.vel_ned_mps))
}

fn pose_of(e: &Escape) -> JumperPose {
    let lives = e.verdict == Verdict::Lived;
    match (e.has_parted(), e.down_s.is_some()) {
        (false, false) => JumperPose::Seated,
        (true, false) if lives => JumperPose::Hanging,
        (true, false) => JumperPose::Limp,
        (_, true) if e.wet => JumperPose::Floating,
        (_, true) if lives => JumperPose::Standing,
        (_, true) => JumperPose::Lying,
    }
}

fn jumper(e: &Escape, blend: Blend, cam_pos: DVec3, ground: &impl Fn(f64, f64) -> f64) -> Jumper {
    let dir = |v: DVec3| frames::ned_to_render_vec(v).as_vec3();
    let body = |l| {
        let (pos, att) = blend.loose(l);
        let rel = (frames::ned_to_render_pos(pos) - cam_pos).as_vec3();
        (rel, frames::sim_quat_to_render_gltf(att))
    };
    let at = pilot_at(e, blend);
    let slope = || {
        let rise = |dx: f64, dz: f64| ground(at.x + dx, at.z + dz) - ground(at.x - dx, at.z - dz);
        Vec2::new(rise(4.0, 0.0) as f32, rise(0.0, 4.0) as f32) / 8.0
    };
    let (sin, cos) = e.heading_rad.sin_cos();
    Jumper {
        canopy: body(&e.canopy),
        seat: body(&e.seat),
        drogue: e.has_drogue().then(|| dir(e.up)),
        pilot: (at - cam_pos).as_vec3(),
        facing: Vec3::new(sin as f32, 0.0, -cos as f32),
        pose: pose_of(e),
        chute: e.has_chute().then(|| Parachute {
            open: match e.verdict {
                // It never got the time to fill.
                Verdict::TooLow => 0.25 * e.open,
                Verdict::Lived | Verdict::TooFast => e.open,
            } as f32,
            up: dir(e.up),
            lee: dir(e.lee),
            down_s: e.down_s.map(|s| blend.age_s(s) as f32),
            // The sea is flat.
            slope: if e.wet || e.down_s.is_none() {
                Vec2::ZERO
            } else {
                slope()
            },
        }),
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;
    use std::sync::Arc;

    use glam::DQuat;
    use sortie_sim::SIM_DT_S;
    use sortie_sim::aircraft::{AircraftSpec, AircraftState};
    use sortie_sim::airframe::Airframe;

    use super::*;

    #[test]
    fn a_piece_that_has_not_moved_is_drawn_where_it_was() {
        let ron = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/aircraft/f16c");
        let spec = AircraftSpec::load(&ron.join("aircraft.ron")).expect("f16c");
        let start = AircraftState::airborne(&spec, DVec3::ZERO, 0.7, 0.0, 0.5, 0.75);
        let mut world = CombatWorld::new(Arc::new(Airframe::from(spec)), start, 1);
        let me = world.player_mut();
        me.state.vel_ned_mps = DVec3::ZERO;
        me.state.omega_body_rad_s = DVec3::ZERO;
        me.state.att = DQuat::from_rotation_z(0.7) * DQuat::from_rotation_x(0.4);
        me.state.torn.add(Section::WingR);
        me.prev_pose = me.pose();
        let was = me.prev_pose;
        let breaks = Breaks::of("f16c");
        me.pieces.follow(breaks, me.state.torn, &was, 1);
        let blend = Blend::from_remainder(SIM_DT_S);
        let turn = frames::sim_quat_to_render_gltf(me.state.att);
        let loose = loose_parts(me, blend, me.state.render_pos_m(), turn);
        assert!(loose.gone.has(Section::WingR) && !loose.gone.has(Section::WingL));
        let (shift, turned) = loose.place[Section::WingR as usize];
        assert!(shift.length() < 0.01, "{shift}");
        assert!(turned.angle_between(Quat::IDENTITY) < 0.01);
    }
}
