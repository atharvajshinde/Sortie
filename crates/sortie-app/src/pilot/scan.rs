//! Turns the simulated world into what lies before the pilot.

use glam::{DVec3, Vec3};
use sortie_render::hud::HudMode;
use sortie_sim::GRAVITY_MPS2;
use sortie_sim::aircraft::AircraftState;
use sortie_sim::combat::CombatWorld;
use sortie_sim::frames;
use sortie_sim::missile::MissileTrack;
use sortie_terrain::Terrain;

use super::attention::{Flying, SEE_JET_M, Sight};
use super::head::Motion;
use crate::drawn::Blend;

/// A bandit counts as attacking inside this range with the player within
/// this cosine of its nose.
const ATTACK_RANGE_M: f64 = 4_000.0;
const ATTACK_COS: f64 = 0.9;
/// The gun is being aimed when a bandit is this close and near the nose.
const GUN_RANGE_M: f64 = 1_500.0;
const GUN_COS: f64 = 0.978;
/// The runway counts as being approached within this distance.
const APPROACH_M: f64 = 12_000.0;

/// The player's jet as drawn this frame.
#[derive(Debug, Clone, Copy)]
pub struct Own<'a> {
    pub state: &'a AircraftState,
    /// Design eye point in render space.
    pub eye_m: DVec3,
    /// Right, up and forward axes in render space.
    pub axes: ([f32; 3], [f32; 3], [f32; 3]),
}

/// Everything around the player's jet that the pilot may look at.
pub fn sight(
    world: &CombatWorld,
    blend: Blend,
    own: &Own<'_>,
    locked_id: Option<u32>,
    hud_mode: HudMode,
    terrain: &Terrain,
) -> Sight {
    let ground = |x: f64, z: f64| terrain.height_at(x, z);
    let st = own.state;
    let nose = st.att * DVec3::X;
    let me = world.player().id;
    let mut aiming_gun = false;
    let bandits = world
        .aircraft
        .iter()
        .filter(|a| !a.friendly && !a.is_player && a.is_alive())
        .filter_map(|a| {
            let drawn = blend.aircraft(a);
            let rel = drawn.pos_ned_m - st.pos_ned_m;
            let distance_m = rel.length().max(1.0);
            if distance_m > SEE_JET_M {
                return None;
            }
            let to_it = rel / distance_m;
            let clear = world.clouds.let_see(st.pos_ned_m, drawn.pos_ned_m, &ground);
            aiming_gun |= clear
                && hud_mode == HudMode::Gun
                && distance_m < GUN_RANGE_M
                && nose.dot(to_it) > GUN_COS;
            Some(Flying {
                id: u64::from(a.id),
                pos_m: drawn.render_pos_m(),
                vel_mps: frames::ned_to_render_vec(drawn.vel_ned_mps),
                clear,
                attacking: distance_m < ATTACK_RANGE_M
                    && (drawn.att * DVec3::X).dot(-to_it) > ATTACK_COS,
                locked: locked_id == Some(a.id),
            })
        })
        .collect();
    let missiles = world
        .missiles
        .iter()
        .filter(|m| m.track == MissileTrack::Aircraft(me) && m.shooter_id != me)
        .map(|m| {
            let at = blend.missile(m);
            Flying {
                id: m.id,
                pos_m: frames::ned_to_render_pos(at),
                vel_mps: frames::ned_to_render_vec(m.vel_ned_mps),
                clear: world.clouds.let_see(st.pos_ned_m, at, &ground),
                attacking: true,
                locked: false,
            }
        })
        .collect();
    let tracked_from_rad = world
        .player_rwr_threats(&ground)
        .iter()
        .filter(|t| t.level >= 1)
        .map(|t| t.azimuth_rad as f32)
        .collect();
    let (right, up, forward) = own.axes;
    Sight {
        eye_m: own.eye_m,
        right: Vec3::from(right),
        up: Vec3::from(up),
        forward: Vec3::from(forward),
        bandits,
        missiles,
        tracked_from_rad,
        runway_m: touchdown_point(terrain, own.eye_m),
        agl_m: st.agl_m as f32,
        climb_mps: st.climb_rate_mps() as f32,
        speed_mps: st.tas_mps as f32,
        bank_rad: st.euler_rad().2 as f32,
        nz_g: st.nz_g as f32,
        gear_down: st.gear.deploy > 0.5,
        on_ground: st.gear.weight_on_wheels,
        aiming_gun,
    }
}

/// Touchdown point at the nearer end of the nearest runway in reach.
fn touchdown_point(terrain: &Terrain, eye_m: DVec3) -> Option<DVec3> {
    terrain
        .desc
        .airfields
        .iter()
        .flat_map(|af| {
            let hdg = af.heading_deg.to_radians();
            let along = DVec3::new(hdg.sin(), 0.0, -hdg.cos()) * (0.5 * af.length_m - 300.0);
            let centre = DVec3::new(af.center_x_m, af.elevation_m, af.center_z_m);
            [centre - along, centre + along]
        })
        .map(|p| (p, p.distance(eye_m)))
        .filter(|(_, d)| *d < APPROACH_M)
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(p, _)| p)
}

/// Hardest push the pilot is shown to feel, G. A crash is far beyond it.
const FELT_LIMIT_G: f64 = 12.0;

/// What the seat at `seat_m` pushes the pilot with, G in cockpit space. The
/// seat is far ahead of the centre of gravity and above it, so it also swings
/// round when the jet pitches, yaws or starts to roll.
fn felt_g(st: &AircraftState, seat_m: Vec3) -> Vec3 {
    // Cockpit space is left, up, forward; the simulation's body axes are
    // forward, right, down.
    let seat = DVec3::new(seat_m.z.into(), (-seat_m.x).into(), (-seat_m.y).into());
    let turning = st.omega_body_rad_s;
    let swing = st.angular_accel_rad_s2.cross(seat) + turning.cross(turning.cross(seat));
    let f = (st.specific_force_mps2 + swing) / GRAVITY_MPS2;
    DVec3::new(-f.y, -f.z, f.x)
        .clamp_length_max(FELT_LIMIT_G)
        .as_vec3()
}

/// Project the current path over the next four seconds, including rising terrain.
pub fn pull_up(st: &AircraftState, ground: impl Fn(f64, f64) -> f64) -> bool {
    if st.gear.weight_on_wheels || st.gear.deploy >= 0.5 || st.gear.crashed {
        return false;
    }
    (1..=8).any(|step| {
        let pos = st.pos_ned_m + st.vel_ned_mps * (0.5 * f64::from(step));
        let clearance = -pos.z - ground(pos.y, -pos.x);
        clearance < 45.0 && clearance < st.agl_m - 10.0
    })
}

/// Buffet, `0` smooth to `1` at the stall.
pub fn buffet(st: &AircraftState) -> f32 {
    // It starts near 15 degrees and grows evenly with the angle (NASA
    // TP-1538, appendix C); more air makes it stronger. Full strength at the
    // 25 degree limit is estimated.
    let deep = ((st.alpha_rad.to_degrees() - 15.0) / 10.0).clamp(0.0, 1.0);
    let air = (st.cas_mps / 130.0).clamp(0.0, 1.0);
    let flying = if st.gear.weight_on_wheels { 0.0 } else { 1.0 };
    // Shocks wander over the wings just below Mach 1 (strength estimated).
    let shocks = 0.35 * (1.0 - (st.mach - 0.98).abs() / 0.05).max(0.0);
    ((deep * air).max(shocks) * flying) as f32
}

/// What the jet does to the pilot, who sits at `seat_m` from the centre of
/// gravity in cockpit space. `touchdown_mps` is the descent rate if the wheels
/// touched since the last frame.
pub fn motion(st: &AircraftState, seat_m: Vec3, touchdown_mps: f64) -> Motion {
    Motion {
        felt_g: felt_g(st, seat_m),
        agl_m: st.agl_m as f32,
        firing: false,
        released: false,
        bank_rad: st.euler_rad().2 as f32,
        roll_rate_rad_s: st.omega_body_rad_s.x as f32,
        buffet: buffet(st),
        touchdown_mps: touchdown_mps as f32,
    }
}

#[cfg(test)]
mod tests {
    use sortie_sim::aircraft::AircraftSpec;

    use super::*;

    fn level() -> AircraftState {
        let jet = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../data/aircraft/f16c/aircraft.ron"
        );
        let spec = AircraftSpec::load(std::path::Path::new(jet)).expect("f16c");
        AircraftState::airborne(&spec, DVec3::new(0.0, 0.0, -3000.0), 0.0, 200.0, 0.5, 0.5)
    }

    #[test]
    fn warns_before_a_ridge_but_allows_level_low_flight_and_landing() {
        let mut st = level();
        st.agl_m = 30.;
        st.gear.deploy = 0.;
        st.vel_ned_mps = DVec3::X * 200.;
        assert!(!pull_up(&st, |_, _| 2970.));
        let ridge = |_: f64, z: f64| if z < -500. { 3010. } else { 2970. };
        assert!(pull_up(&st, ridge));
        st.gear.deploy = 1.;
        assert!(!pull_up(&st, ridge));
    }

    #[test]
    fn the_seat_pushes_up_when_level_and_swings_when_the_jet_starts_to_roll() {
        let seat = Vec3::new(0.0, 0.8, 4.5);
        let mut st = level();
        assert!(felt_g(&st, seat).abs_diff_eq(Vec3::Y, 1e-3));
        // Rolling right carries a head above the axis to the right.
        st.angular_accel_rad_s2 = DVec3::new(8.0, 0.0, 0.0);
        assert!(felt_g(&st, seat).x < -0.5, "{}", felt_g(&st, seat));
        // Pitching up lifts a seat ahead of the wings.
        st.angular_accel_rad_s2 = DVec3::new(0.0, 2.0, 0.0);
        assert!(felt_g(&st, seat).y > 1.8, "{}", felt_g(&st, seat));
        st.angular_accel_rad_s2 = DVec3::ZERO;
        st.specific_force_mps2.x = GRAVITY_MPS2;
        assert!(felt_g(&st, seat).z > 0.99);
    }
}
