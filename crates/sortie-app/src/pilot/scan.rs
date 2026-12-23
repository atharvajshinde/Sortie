//! Turns the simulated world into what lies before the pilot.

use glam::{DVec3, Vec3};
use sortie_render::hud::HudMode;
use sortie_sim::aircraft::AircraftState;
use sortie_sim::combat::CombatWorld;
use sortie_sim::frames;
use sortie_sim::missile::MissileTrack;
use sortie_sim::sensors::has_terrain_los;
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
            let clear = has_terrain_los(st.pos_ned_m, drawn.pos_ned_m, &ground);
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
                clear: has_terrain_los(st.pos_ned_m, at, &ground),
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

/// What the jet does to the pilot's head. `touchdown_mps` is the descent rate
/// if the wheels touched since the last frame.
pub fn motion(st: &AircraftState, touchdown_mps: f64) -> Motion {
    // Buffet starts near 15 degrees and grows evenly with the angle (NASA
    // TP-1538, appendix C); more air makes it stronger. Full strength at the
    // 25 degree limit is estimated.
    let deep = ((st.alpha_rad.to_degrees() - 15.0) / 10.0).clamp(0.0, 1.0);
    let air = (st.cas_mps / 130.0).clamp(0.0, 1.0);
    let flying = if st.gear.weight_on_wheels { 0.0 } else { 1.0 };
    Motion {
        nz_g: st.nz_g as f32,
        ny_g: st.ny_g as f32,
        accel_mps2: 0.0,
        agl_m: st.agl_m as f32,
        firing: false,
        released: false,
        bank_rad: st.euler_rad().2 as f32,
        roll_rate_rad_s: st.omega_body_rad_s.x as f32,
        buffet: (deep * air * flying) as f32,
        touchdown_mps: touchdown_mps as f32,
    }
}
