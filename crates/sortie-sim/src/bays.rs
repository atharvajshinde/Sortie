//! Weapon bays inside the body: doors that open before a missile leaves and
//! close behind it.

use glam::DVec3;
use serde::{Deserialize, Serialize};

/// Which doors cover a store.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Bay {
    /// Small bays in the sides of the body.
    Side,
    /// The big bays under it.
    Main,
}

/// Bays of an aircraft type.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct BaySpec {
    /// Where the first pair of AIM-9Ms sits; everything else is in [`Bay::Main`].
    pub pair: Bay,
    /// Time the doors take to open or close, seconds (estimate).
    #[serde(default = "quick")]
    pub travel_s: f64,
}

impl BaySpec {
    /// Doors as quick as those of a fighter.
    pub fn quick(pair: Bay) -> Self {
        Self {
            pair,
            travel_s: TRAVEL_S,
        }
    }
}

const fn quick() -> f64 {
    TRAVEL_S
}

/// Time the doors of a fighter take to open or close, seconds (estimate).
const TRAVEL_S: f64 = 0.35;
/// How long they stay open behind a missile, seconds (estimate).
const LINGER_S: f64 = 1.2;

/// Doors of one aircraft.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct BayDoors {
    /// How far the side and the main doors are open, 0 to 1.
    pub open: [f64; 2],
    /// How long each still wants to be open, seconds.
    wanted_s: [f64; 2],
    /// The pilot keeps the side and the main doors shut.
    pub shut: [bool; 2],
}

impl BayDoors {
    /// Moves the doors for one tick; they take `travel_s` from end to end.
    pub fn step(&mut self, travel_s: f64, dt_s: f64) {
        for ((open, wanted), shut) in (self.open.iter_mut().zip(&mut self.wanted_s)).zip(self.shut)
        {
            let way = if *wanted > 0.0 && !shut { dt_s } else { -dt_s };
            *open = (*open + way / travel_s).clamp(0.0, 1.0);
            *wanted = (*wanted - dt_s).max(0.0);
        }
    }

    /// Asks for a bay to open and says whether it is.
    pub fn ready(&mut self, bay: Bay) -> bool {
        let i = bay as usize;
        self.wanted_s[i] = LINGER_S;
        self.open[i] >= 1.0 && !self.shut[i]
    }
}

/// Launches that wait for doors.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Waiting {
    aim9: bool,
    aim120: Option<DVec3>,
    bomb: Option<DVec3>,
}

impl Waiting {
    /// Takes the launches ordered this tick and returns those that can happen
    /// now. The others follow as soon as their doors are open.
    pub fn pass(
        &mut self,
        spec: Option<&BaySpec>,
        doors: &mut BayDoors,
        aim9: bool,
        aim120: Option<DVec3>,
    ) -> (bool, Option<DVec3>) {
        let Some(spec) = spec else {
            return (aim9, aim120);
        };
        // Doors that are kept shut forget what was asked of them.
        self.aim9 = (self.aim9 || aim9) && !doors.shut[spec.pair as usize];
        self.aim120 = aim120.or(self.aim120);
        self.aim120 = self.aim120.filter(|_| !doors.shut[Bay::Main as usize]);
        let go9 = self.aim9 && doors.ready(spec.pair);
        self.aim9 &= !go9;
        let go120 = self.aim120.filter(|_| doors.ready(Bay::Main));
        if go120.is_some() {
            self.aim120 = None;
        }
        (go9, go120)
    }

    /// Takes a bomb drop ordered this tick and returns it once the main bay
    /// doors are open.
    pub fn pass_bomb(
        &mut self,
        spec: Option<&BaySpec>,
        doors: &mut BayDoors,
        bomb: Option<DVec3>,
    ) -> Option<DVec3> {
        if spec.is_none() {
            return bomb;
        }
        self.bomb = (bomb.or(self.bomb)).filter(|_| !doors.shut[Bay::Main as usize]);
        let go = self.bomb.filter(|_| doors.ready(Bay::Main));
        if go.is_some() {
            self.bomb = None;
        }
        go
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::SIM_DT_S;

    #[test]
    fn a_missile_waits_for_its_doors_and_they_close_behind_it() {
        let spec = BaySpec::quick(Bay::Side);
        let (mut doors, mut waiting) = (BayDoors::default(), Waiting::default());
        let (mut left_at, mut shut_at) = (None, None);
        for tick in 0..600 {
            let (aim9, aim120) = waiting.pass(Some(&spec), &mut doors, tick == 0, None);
            assert!(aim120.is_none() && doors.open[Bay::Main as usize] == 0.0);
            if aim9 {
                assert!(left_at.is_none(), "one press, one missile");
                assert_eq!(doors.open[Bay::Side as usize], 1.0);
                left_at = Some(f64::from(tick) * SIM_DT_S);
            }
            doors.step(spec.travel_s, SIM_DT_S);
            if left_at.is_some() && doors.open == [0.0; 2] && shut_at.is_none() {
                shut_at = Some(f64::from(tick) * SIM_DT_S);
            }
        }
        assert!((0.3..0.5).contains(&left_at.expect("it leaves")));
        assert!((1.5..2.5).contains(&shut_at.expect("they close")));
    }

    #[test]
    fn a_jet_without_bays_fires_at_once() {
        let (mut doors, mut waiting) = (BayDoors::default(), Waiting::default());
        let from = Some(DVec3::X);
        assert_eq!(waiting.pass(None, &mut doors, true, from), (true, from));
        assert_eq!(waiting, Waiting::default());
    }
}
