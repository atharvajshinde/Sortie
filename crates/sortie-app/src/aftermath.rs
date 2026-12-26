//! What is drawn after a jet is lost: its pieces, and pilots under parachutes.

use glam::{DVec3, Quat, Vec2, Vec3};
use sortie_core::breakup::{Breaks, Section, Sections};
use sortie_render::color::Rgba8;
use sortie_render::effects::BillboardParticle;
use sortie_render::jumper::{Jumper, JumperPose, Parachute};
use sortie_render::torn::LooseParts;
use sortie_sim::combat::{CombatAircraft, CombatWorld};
use sortie_sim::ejection::{SEAT_FIRES_S, Verdict};
use sortie_sim::escape::Escape;
use sortie_sim::frames;
use sortie_sim::stores::Slot;

use crate::drawn::Blend;

/// Ejections farther from the camera than this are not drawn, metres.
const SEEN_M: f64 = 9_000.0;
/// The jet draws its own canopy until it is this far away, metres.
const CANOPY_NEAR_M: f64 = 600.0;
/// The smoke of the rocket: seconds until it is gone, and its radius at
/// first and after one second more, metres.
const SMOKE_S: f64 = 5.0;
const SMOKE_M: (f64, f64) = (0.42, 0.70);
/// Puffs between two places of the trail.
const PUFFS: usize = 7;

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

/// Shift and turn that take a point of the shut canopy of a jet drawn at `at`
/// with this turn to where the canopy is now, while it is near.
pub fn canopy_off(
    ac: &CombatAircraft,
    blend: Blend,
    at: DVec3,
    turn: Quat,
) -> Option<(Vec3, Quat)> {
    let e = ac.escape.as_ref()?;
    let (pos, att) = blend.loose(&e.canopy);
    let away = frames::ned_to_render_pos(pos) - at;
    if away.length() > CANOPY_NEAR_M {
        return None;
    }
    let to_jet = turn.inverse();
    let middle = Escape::canopy_middle_m(Breaks::of(&ac.airframe.spec.id));
    let middle = DVec3::new(-middle.y, -middle.z, middle.x).as_vec3();
    let turned = to_jet * frames::sim_quat_to_render_gltf(att);
    Some((to_jet * away.as_vec3() - turned * middle, turned))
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
    all.filter_map(|ac| Some((ac, ac.escape.as_ref()?)))
        .filter(|(_, e)| pilot_at(e, blend).distance(cam_pos) < SEEN_M)
        .map(|(ac, e)| {
            let mut out = jumper(e, blend, cam_pos, ground);
            // Wrecks from before are drawn without what flew off them.
            let jet = frames::ned_to_render_pos(ac.state.pos_ned_m);
            let away = frames::ned_to_render_pos(e.canopy.pos_ned_m) - jet;
            let drawn = world.aircraft.iter().any(|a| a.id == ac.id);
            out.canopy = out
                .canopy
                .filter(|_| !drawn || away.length() > CANOPY_NEAR_M);
            out
        })
        .collect()
}

/// Fire and smoke of the rockets under the seats, for the effects of the
/// frame. The smoke stays where the rocket was, and drifts with the `wind`
/// (render axes, m/s).
pub fn rocket_fire(
    world: &CombatWorld,
    blend: Blend,
    cam_pos: DVec3,
    wind_mps: DVec3,
) -> Vec<BillboardParticle> {
    let all = world.aircraft.iter().chain(&world.wrecks);
    let mut out = Vec::new();
    for e in all.filter_map(|ac| ac.escape.as_ref()) {
        if pilot_at(e, blend).distance(cam_pos) < SEEN_M {
            smoke(e, blend, cam_pos, wind_mps, &mut out);
        }
        if e.burns() {
            out.extend((0..12).map(|k| flame(e, blend, cam_pos, k)));
        }
    }
    out
}

/// The flame, white at the nozzle and orange where it ends, flickering.
fn flame(e: &Escape, blend: Blend, cam_pos: DVec3, k: u8) -> BillboardParticle {
    let back = f64::from(k) / 11.0;
    let (pos, att) = blend.loose(&e.seat);
    let flicker = (e.age_s * 410.0 + f64::from(k) * 2.3).sin();
    let long = 1.75 + 0.35 * (e.age_s * 260.0).sin();
    let down = att
        * DVec3::new(
            -0.27 - 0.25 * back,
            0.05 * flicker * back,
            0.62 + long * back,
        );
    BillboardParticle {
        pos_rel_m: (frames::ned_to_render_pos(pos + down) - cam_pos).as_vec3(),
        radius_m: (0.10 + 0.26 * back + 0.03 * flicker) as f32,
        color: Rgba8([255, 238 - 11 * k, 205 - 15 * k, 240 - 18 * k]),
        additive: true,
    }
}

fn smoke(
    e: &Escape,
    blend: Blend,
    cam_pos: DVec3,
    wind_mps: DVec3,
    out: &mut Vec<BillboardParticle>,
) {
    let trail = &e.trail[..e.trail_len];
    let now = blend.age_s(e.age_s);
    for (k, w) in trail.windows(2).enumerate() {
        for n in 0..PUFFS {
            let t = n as f64 / PUFFS as f64;
            let age_s = now - (w[0].1 + (w[1].1 - w[0].1) * t);
            let left = 1.0 - age_s / SMOKE_S;
            if left <= 0.0 {
                continue;
            }
            // Each puff rolls away a little to its own side.
            let own = (k * PUFFS + n) as f64 * 2.399;
            let roll = DVec3::new(own.cos(), 0.5 * (own * 1.7).sin(), own.sin());
            let at = frames::ned_to_render_pos(w[0].0.lerp(w[1].0, t));
            let slowing = 1.0 - (-1.6 * age_s).exp();
            let at = at + wind_mps * age_s + roll * (0.55 * slowing) + DVec3::Y * (0.12 * age_s);
            let dense = 78.0 * left * left * (age_s / 0.05).min(1.0);
            out.push(BillboardParticle {
                pos_rel_m: (at - cam_pos).as_vec3(),
                radius_m: (SMOKE_M.0 + SMOKE_M.1 * age_s.sqrt() * (1.0 + 0.3 * roll.y)) as f32,
                color: Rgba8([206, 206, 204, dense as u8]),
                additive: false,
            });
        }
    }
}

/// Where the pilot is drawn, in the render world.
pub fn pilot_at(e: &Escape, blend: Blend) -> DVec3 {
    frames::ned_to_render_pos(blend.moved(e.pilot_ned_m, e.vel_ned_mps))
}

/// What the pilot does, and since when.
fn pose_of(e: &Escape, blend: Blend) -> (JumperPose, f32) {
    let lives = e.verdict == Verdict::Lived;
    let what = match (e.has_parted(), e.down_s) {
        (false, None) => JumperPose::Seated,
        (true, None) if lives => JumperPose::Hanging,
        (true, None) => JumperPose::Limp,
        (_, Some(_)) if e.wet => JumperPose::Floating,
        (_, Some(_)) if lives => JumperPose::Landed,
        (_, Some(_)) => JumperPose::Lying,
    };
    let since_s = e
        .down_s
        .or(e.parted_ago_s())
        .unwrap_or(e.age_s - SEAT_FIRES_S);
    (what, blend.age_s(since_s).max(0.0) as f32)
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
    let turn = if e.down_s.is_some() {
        let (sin, cos) = e.heading_rad.sin_cos();
        Quat::from_rotation_arc(Vec3::Z, Vec3::new(sin as f32, 0.0, -cos as f32))
    } else {
        frames::sim_quat_to_render_gltf(blend.turned(e.body, e.turn_rate))
    };
    Jumper {
        canopy: Some(body(&e.canopy)),
        seat: body(&e.seat),
        drogue: (e.has_drogue()).then(|| (dir(e.up), blend.age_s(e.drogue_age_s()) as f32)),
        pilot: ((at - cam_pos).as_vec3(), turn),
        pose: pose_of(e, blend),
        kit_s: e.kit_age_s().map(|s| blend.age_s(s) as f32),
        chute: e.chute_age_s().map(|s| Parachute {
            age_s: blend.age_s(s) as f32,
            // It never got the time to fill.
            fails: e.verdict == Verdict::TooLow,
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
