//! Jets that run into ships.

use glam::{DMat3, DVec3};
use sortie_core::ships::{Ship, ShipBox, ShipPose};

use super::{Hull, HullBox, Impact, Meeting, WorldBox, hull_at, sweep};
use crate::aircraft::{AircraftSpec, AircraftState};
use crate::frames;

/// Part of its speed that a jet keeps when it hits a ship (estimated).
const KEEPS: f64 = 0.25;
/// Higher than this above the water there is no ship.
const HIGHEST_M: f64 = 80.0;

fn world_box(b: &ShipBox, pose: &ShipPose) -> WorldBox {
    let (from, to) = (DVec3::from(b.from_m), DVec3::from(b.to_m));
    let axis = |v: DVec3| frames::render_to_ned_vec(pose.rotation * v);
    WorldBox {
        centre: frames::render_to_ned_pos(pose.world(0.5 * (from + to))),
        axes: DMat3::from_cols(axis(DVec3::X), axis(DVec3::Y), axis(DVec3::Z)),
        half: 0.5 * (to - from),
    }
}

/// Ends the flight of a jet that ran into a ship in the last tick, which it
/// began at `from_ned_m`. `time_s` is the clock by which the ships sail.
pub fn ram(
    ships: &[Ship],
    spec: &AircraftSpec,
    state: &mut AircraftState,
    from_ned_m: DVec3,
    time_s: f64,
) -> Option<Impact> {
    let hull = Hull::of(spec);
    if state.gear.crashed || -state.pos_ned_m.z > HIGHEST_M + hull.reach_m() {
        return None;
    }
    let way = state.pos_ned_m - from_ned_m;
    let mut found: Option<(Meeting, &HullBox, DVec3)> = None;
    for ship in ships.iter().filter(|s| !s.is_gone(time_s)) {
        let pose = ship.pose(time_s);
        let apart = frames::render_to_ned_pos(pose.pos_m).distance(from_ned_m);
        if apart > ship.kind.reach_m() + hull.reach_m() + way.length() {
            continue;
        }
        let vel = frames::render_to_ned_vec(pose.vel_mps);
        for b in ship.kind.boxes() {
            let still = world_box(b, &pose);
            for (part, moving) in hull.boxes.iter().zip(hull_at(hull, from_ned_m, state.att)) {
                if let Some(m) = sweep(&moving, way, &still)
                    && found.as_ref().is_none_or(|(f, ..)| m.at < f.at)
                {
                    found = Some((m, part, vel));
                }
            }
        }
    }
    let (m, part, ship_vel) = found?;
    let arm = m.point - (from_ned_m + way * m.at);
    let into = state.vel_ned_mps - ship_vel;
    let impact = Impact {
        speed_mps: into.length(),
        rubbed_j_per_kg: 0.0,
        part: hull.part_at(part.part, arm, state),
        pos_ned_m: m.point,
    };
    state.pos_ned_m = from_ned_m + way * m.at;
    state.vel_ned_mps = ship_vel + into * KEEPS;
    state.gear.crashed = true;
    state.gear.broken = [true; 3];
    Some(impact)
}

#[cfg(test)]
mod tests {
    use super::*;
    use sortie_core::ships::{ShipKind, ShipPlan};
    use std::path::Path;

    #[test]
    fn a_jet_that_meets_a_ship_is_lost_and_one_above_it_is_not() {
        let data = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/aircraft/f16c");
        let spec = AircraftSpec::load(&data.join("aircraft.ron")).expect("spec");
        let plan = ShipPlan {
            kind: ShipKind::Warship,
            route: vec![(0.0, 0.0), (0.0, -9_000.0)],
            closed: false,
            speed_mps: 12.0,
            start_m: 1_000.0,
            guard: Default::default(),
        };
        let ships = [Ship::new(&plan, 0)];
        let time_s = 20.0;
        let at = ships[0].pose(time_s).pos_m;
        // Across the ship in one step, at this height.
        let fly = |up_m: f64| {
            let from = frames::render_to_ned_pos(at + DVec3::new(-30.0, up_m, 0.0));
            let heading = 90f64.to_radians();
            let mut s = AircraftState::airborne(&spec, from, heading, 240.0, 0.5, 0.7);
            s.pos_ned_m = from + DVec3::Y * 60.0;
            let hit = ram(&ships, &spec, &mut s, from, time_s);
            (hit.is_some(), s.gear.crashed)
        };
        assert_eq!(fly(8.0), (true, true));
        assert_eq!(fly(60.0), (false, false));
    }
}
