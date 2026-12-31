//! Ships as shells and bombs meet them.

use glam::DVec3;
use sortie_core::ships::{Ship, ShipPose};

use crate::bombs::BombImpact;
use crate::combat::CombatTickEvents;
use crate::frames;
use crate::ship_defence::ship_of;

/// A shell or bomb this near to a ship struck it, metres.
const TOUCH_M: f64 = 0.6;

/// The decks of all ships at one moment: ground to whatever falls on them.
#[derive(Debug, Default)]
pub(crate) struct Decks<'a>(Vec<(&'a Ship, ShipPose)>);

impl<'a> Decks<'a> {
    pub(crate) fn at(ships: &'a [Ship], time_s: f64) -> Self {
        let afloat = ships.iter().filter(|s| !s.is_gone(time_s));
        Self(afloat.map(|s| (s, s.pose(time_s))).collect())
    }

    /// Height of a ship at render world `(x, z)`, or `ground_m` where there
    /// is none.
    pub(crate) fn over(&self, x: f64, z: f64, ground_m: f64) -> f64 {
        let tops = self.0.iter().filter_map(|(s, p)| s.top_at(x, z, p));
        tops.fold(ground_m, f64::max)
    }
}

/// Turns rounds that ended on a ship into hits on it. Only the machine that
/// `decides` weakens the ship. Returns the ships that this sank.
pub(crate) fn strike_with_rounds(
    ships: &mut [Ship],
    events: &mut CombatTickEvents,
    time_s: f64,
    decides: bool,
    mut hit_by: impl FnMut(u32),
) -> Vec<usize> {
    let mut sunk = Vec::new();
    if ships.is_empty() {
        return sunk;
    }
    let hits = &mut events.target_hits;
    events.ground_impacts.retain(|r| {
        let at = frames::ned_to_render_pos(r.pos_ned_m);
        let struck = (0..).zip(ships.iter_mut()).find(|(_, s)| {
            let near = s.pose(time_s).pos_m.distance(at) < s.kind.reach_m();
            near && !s.is_gone(time_s) && s.distance_m(at, time_s) < TOUCH_M
        });
        let Some((i, ship)) = struck else {
            return true;
        };
        hits.push(r.pos_ned_m);
        // What a ship fires at a jet does no harm to other ships.
        if decides && ship_of(r.shooter_id).is_none() {
            hit_by(r.shooter_id);
            if ship.hit_by_round(at, time_s) {
                sunk.push(i);
            }
        }
        false
    });
    sunk
}

/// Lets every ship feel a bomb that went off. Returns those that it sank.
pub(crate) fn strike_with_bomb(ships: &mut [Ship], bomb: &BombImpact, time_s: f64) -> Vec<usize> {
    let at = frames::ned_to_render_pos(bomb.pos_ned_m);
    let mut sunk = Vec::new();
    for (i, s) in (0..).zip(ships.iter_mut()) {
        if s.hit_by_bomb(at, time_s) {
            sunk.push(i);
        }
    }
    sunk
}

/// Distance from a point to the nearest ship that is not going down.
pub(crate) fn nearest_m(ships: &[Ship], at_ned_m: DVec3, time_s: f64) -> Option<f64> {
    let at = frames::ned_to_render_pos(at_ned_m);
    let whole = ships.iter().filter(|s| !s.is_sinking());
    whole
        .map(|s| s.distance_m(at, time_s))
        .min_by(f64::total_cmp)
}
