//! The radar of the player's jet: power, warm-up, modes and where it looks.
//!
//! With every switch in its flight position it sees what the radar of every
//! other jet sees. ESTIMATED: every figure in this file.

use glam::DVec3;

use super::electrics::Electrics;
use super::panel::{KNOB_FULL, Panel, Switch};
use super::spec::Device;
use crate::sensors::Volume;

/// It works this long after a cold set was switched on.
const WARM_UP_S: f64 = 60.0;
/// It cools so much slower than it warms up.
const COOLING: f64 = 0.25;
/// A target that is out of sight stays on the picture for this long, where it
/// was heading.
const MEMORY_S: f64 = 3.0;
/// The picture is renewed this often.
const LOOK_S: f64 = 0.1;
/// Reach of the modes for close combat.
const COMBAT_M: f64 = 18_500.0;
/// The knob for the antenna moves it up or down by so much at most.
const TILT_RAD: f64 = 0.5;

/// What the radar does, as [`Switch::RadarMode`] says.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum RadarMode {
    /// Searches and follows all that it sees.
    #[default]
    Search,
    /// Follows the locked target alone, and farther.
    Single,
    /// Locks the nearest jet in the HUD.
    Combat,
    /// The same in a narrow strip above the nose.
    Vertical,
    /// The same straight ahead.
    Boresight,
    /// Paints the ground ahead.
    Ground,
    /// Shows what moves there.
    Moving,
}

impl RadarMode {
    /// In the order of the switch.
    pub const ALL: [Self; 7] = [
        Self::Search,
        Self::Single,
        Self::Combat,
        Self::Vertical,
        Self::Boresight,
        Self::Ground,
        Self::Moving,
    ];

    /// Short name on the screen.
    pub const fn name(self) -> &'static str {
        match self {
            Self::Search => "TWS",
            Self::Single => "STT",
            Self::Combat => "ACM HUD",
            Self::Vertical => "ACM VERT",
            Self::Boresight => "ACM BORE",
            Self::Ground => "GND MAP",
            Self::Moving => "GMT SEA",
        }
    }

    /// Whether it looks for jets.
    pub const fn sees_jets(self) -> bool {
        !matches!(self, Self::Ground | Self::Moving)
    }

    /// Whether it locks what it finds by itself.
    pub const fn grabs(self) -> bool {
        matches!(self, Self::Combat | Self::Vertical | Self::Boresight)
    }
}

/// Whether the radar works.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum RadarHealth {
    /// It sends and sees.
    #[default]
    On,
    /// Switched off or without power.
    Off,
    /// It warms up.
    Warming,
    /// It keeps silent.
    Silent,
}

/// A target as it was when the radar saw it last.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Track {
    /// Whose it is.
    pub id: u32,
    /// Where it was, NED metres.
    pub pos_ned_m: DVec3,
    /// How it moved, NED m/s.
    pub vel_ned_mps: DVec3,
    /// When that was.
    pub at_s: f64,
}

impl Track {
    /// Where it should be now.
    pub fn at(&self, time_s: f64) -> DVec3 {
        self.pos_ned_m + self.vel_ned_mps * (time_s - self.at_s)
    }
}

/// The radar of the player's jet.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Radar {
    /// How warm it is, s; `None` before the first step.
    warm_s: Option<f64>,
    /// Whether it works.
    pub health: RadarHealth,
    /// What it does.
    pub mode: RadarMode,
    /// 0 is the widest search, 2 the narrowest.
    pub width: u8,
    /// Middle of a narrow search above the horizon, radians.
    pub tilt_rad: f64,
    /// Share of its full power.
    pub level: f64,
    /// What it has seen lately.
    tracks: Vec<Track>,
    /// What other jets of the flight see.
    link: Vec<Track>,
    wait_s: f64,
    /// The target it follows.
    pub follows: Option<u32>,
    /// The nearest enemy, in a mode that locks by itself.
    pub grabbed: Option<u32>,
}

impl Radar {
    /// One step. `level` counts only once it was stepped, so a new radar works
    /// at full power.
    pub(crate) fn step(&mut self, panel: &Panel, electrics: &Electrics, dt_s: f64) {
        let powered = electrics.powers(Device::Radar) && !panel.on(Switch::RadarPower);
        let warm = self.warm_s.unwrap_or(if powered { WARM_UP_S } else { 0.0 });
        let warm = if powered {
            (warm + dt_s).min(WARM_UP_S)
        } else {
            (warm - COOLING * dt_s).max(0.0)
        };
        self.warm_s = Some(warm);
        self.level = f64::from(panel.knob(Switch::EmissionLevel));
        let silent = panel.on(Switch::RadarTransmit)
            || panel.on(Switch::EmissionSilent)
            || self.level == 0.0;
        self.health = if !powered {
            RadarHealth::Off
        } else if warm < WARM_UP_S {
            RadarHealth::Warming
        } else if silent {
            RadarHealth::Silent
        } else {
            RadarHealth::On
        };
        self.mode = RadarMode::ALL[usize::from(panel.at(Switch::RadarMode)) % RadarMode::ALL.len()];
        self.width = panel.at(Switch::RadarWidth);
        let middle = f64::from(KNOB_FULL / 2);
        self.tilt_rad = TILT_RAD * (f64::from(panel.at(Switch::RadarElevation)) - middle) / middle;
    }

    /// Seconds until it is warm.
    pub fn warms_for_s(&self) -> f64 {
        self.warm_s.map_or(0.0, |w| WARM_UP_S - w)
    }

    /// Whether it sees jets now.
    pub fn sees_jets(&self) -> bool {
        self.health == RadarHealth::On && self.mode.sees_jets()
    }

    /// Whether it paints the ground.
    pub fn sees_ground(&self) -> bool {
        self.health == RadarHealth::On && !self.mode.sees_jets()
    }

    /// Half the width of the search to either side, radians.
    pub fn half_width_rad(&self) -> f64 {
        [60.0_f64, 30.0, 10.0][usize::from(self.width.min(2))].to_radians()
    }

    /// Where it looks, for a radar that reaches `range_m`. `locked` says that
    /// a target is locked.
    pub(crate) fn volume(&self, range_m: f64, locked: bool) -> Volume {
        let mut v = Volume::search(range_m);
        if self.warm_s.is_some() {
            v.gain = self.level.powf(0.25);
        }
        let deg = f64::to_radians;
        match self.mode {
            // All the energy goes to one place.
            RadarMode::Single if locked => {
                v.gain *= 1.3;
                v.up_rad = (deg(-60.0), deg(60.0));
            }
            RadarMode::Combat => {
                v.side_rad = deg(15.0);
                v.up_rad = (deg(-10.0), deg(10.0));
            }
            RadarMode::Vertical => {
                v.side_rad = deg(5.0);
                v.up_rad = (deg(-10.0), deg(50.0));
            }
            RadarMode::Boresight => {
                v.side_rad = deg(3.0);
                v.up_rad = (deg(-3.0), deg(3.0));
            }
            _ => {
                // A narrower search dwells longer on each place.
                let (gain, high) =
                    [(1.0, 0.0), (1.25, 10.0), (1.45, 5.0)][usize::from(self.width.min(2))];
                v.gain *= gain;
                if self.width > 0 {
                    v.side_rad = self.half_width_rad();
                    v.up_rad = (deg(-60.0), deg(60.0));
                    v.above_horizon_rad =
                        Some((self.tilt_rad - deg(high), self.tilt_rad + deg(high)));
                } else {
                    v.up_rad.0 += self.tilt_rad;
                    v.up_rad.1 += self.tilt_rad;
                }
            }
        }
        if self.mode.grabs() {
            v.range_m = v.range_m.min(COMBAT_M);
        }
        v
    }

    /// Whether it is time to look again.
    pub(crate) fn looks_now(&mut self, dt_s: f64) -> bool {
        self.wait_s -= dt_s;
        if self.wait_s > 0.0 {
            return false;
        }
        self.wait_s = LOOK_S;
        true
    }

    /// Takes over what it sees now, the nearest first, and what the flight
    /// sees.
    pub(crate) fn remember(
        &mut self,
        seen: &[Track],
        link: Vec<Track>,
        nearest: Option<u32>,
        time_s: f64,
    ) {
        self.tracks.retain(|t| {
            time_s - t.at_s < MEMORY_S && time_s >= t.at_s && !seen.iter().any(|s| s.id == t.id)
        });
        if !self.sees_jets() {
            self.tracks.clear();
        }
        self.tracks.extend(seen);
        self.link = link;
        self.grabbed = nearest.filter(|_| self.mode.grabs());
    }

    /// What it has seen lately.
    pub fn tracks(&self) -> &[Track] {
        &self.tracks
    }

    /// What other jets of the flight see.
    pub fn link(&self) -> &[Track] {
        &self.link
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;
    use crate::SIM_DT_S;
    use crate::aircraft::{AircraftState, ControlInputs};
    use crate::airframe::Airframe;
    use crate::combat::{CombatWorld, PlayerCombatCommands};
    use crate::sensors::RadarContactSim;

    /// The player in an F-16C at 6 km flying north, and others like it who fly
    /// towards it from these places. Nobody steers.
    fn sky(others: &[(DVec3, bool)]) -> CombatWorld {
        let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../data/aircraft/f16c");
        let jet = Airframe::load(&dir).expect("airframe");
        let spec = jet.spec.clone();
        let fly = |at, heading| AircraftState::airborne(&spec, at, heading, 230.0, 0.5, 0.8);
        let mut world = CombatWorld::new(jet, fly(DVec3::new(0.0, 0.0, -6_000.0), 0.0), 5);
        for (at, friendly) in others {
            let south = std::f64::consts::PI;
            world.spawn_ai("OTHER", *friendly, fly(*at, south), *at);
            if let Some(last) = world.aircraft.last_mut() {
                last.ai = None;
            }
        }
        world
    }

    fn ahead(north: f64, east: f64, up: f64) -> (DVec3, bool) {
        (DVec3::new(north, east, -6_000.0 - up), false)
    }

    fn fly(world: &mut CombatWorld, inputs: &ControlInputs, locked: Option<u32>, seconds: f64) {
        let cmds = PlayerCombatCommands {
            locked_target_id: locked,
            ..PlayerCombatCommands::default()
        };
        for _ in 0..(seconds / SIM_DT_S).ceil() as usize {
            world.step_tick(inputs, &cmds, &|_, _| 0.0, SIM_DT_S);
        }
    }

    fn inputs(set: &[(Switch, u8)]) -> ControlInputs {
        let mut i = ControlInputs {
            throttle: 0.8,
            ..ControlInputs::default()
        };
        for (s, at) in set {
            i.panel.set(*s, *at);
        }
        i
    }

    fn seen(world: &CombatWorld, locked: Option<u32>) -> Vec<RadarContactSim> {
        world.player_radar_contacts(locked, &|_, _| 0.0)
    }

    /// What the radar sees with these switches after a moment.
    fn sees(others: &[(DVec3, bool)], set: &[(Switch, u8)]) -> usize {
        let mut world = sky(others);
        fly(&mut world, &inputs(set), None, 0.2);
        seen(&world, None).len()
    }

    #[test]
    fn it_is_blind_without_power_or_permission_to_send() {
        let one = [ahead(15_000.0, 0.0, 0.0)];
        assert_eq!(sees(&one, &[]), 1);
        for off in [
            (Switch::RadarPower, 1),
            (Switch::RadarTransmit, 1),
            (Switch::EmissionSilent, 1),
            (Switch::EmissionLevel, 0),
        ] {
            assert_eq!(sees(&one, &[off]), 0, "{off:?}");
        }
        // Less power reaches less far.
        let far = [ahead(35_000.0, 0.0, 0.0)];
        assert_eq!(sees(&far, &[]), 1);
        assert_eq!(sees(&far, &[(Switch::EmissionLevel, 20)]), 0);
    }

    #[test]
    fn it_warms_up_after_it_was_off_and_a_warm_one_works_at_once() {
        let mut world = sky(&[ahead(60_000.0, 0.0, 0.0)]);
        fly(&mut world, &inputs(&[]), None, 0.1);
        assert_eq!(world.player().radar.health, RadarHealth::On);
        let off = inputs(&[(Switch::RadarPower, 1)]);
        fly(&mut world, &off, None, 4.0);
        assert_eq!(world.player().radar.health, RadarHealth::Off);
        fly(&mut world, &inputs(&[]), None, 0.2);
        // Four seconds without power cost one of warmth.
        assert_eq!(world.player().radar.health, RadarHealth::Warming);
        assert!(world.player().radar.warms_for_s() < 1.0);
        fly(&mut world, &inputs(&[]), None, 1.0);
        assert_eq!(world.player().radar.health, RadarHealth::On);
    }

    #[test]
    fn a_narrow_search_reaches_farther_and_sees_less_of_the_sky() {
        let aside = [ahead(15_000.0, 12_000.0, 0.0)];
        assert_eq!(sees(&aside, &[]), 1);
        assert_eq!(sees(&aside, &[(Switch::RadarWidth, 2)]), 0);
        let mut far = 40_000.0;
        while sees(&[ahead(far, 0.0, 0.0)], &[]) == 1 {
            far += 5_000.0;
        }
        assert_eq!(sees(&[ahead(far, 0.0, 0.0)], &[(Switch::RadarWidth, 2)]), 1);
    }

    #[test]
    fn the_antenna_must_point_at_a_target_that_is_high_above() {
        let high = [ahead(12_000.0, 0.0, 4_000.0)];
        let narrow = (Switch::RadarWidth, 2);
        assert_eq!(sees(&high, &[narrow]), 0);
        assert_eq!(sees(&high, &[narrow, (Switch::RadarElevation, 205)]), 1);
        assert_eq!(sees(&high, &[narrow, (Switch::RadarElevation, 40)]), 0);
    }

    #[test]
    fn one_mode_follows_a_single_target_and_warns_it() {
        let two = [ahead(15_000.0, 0.0, 0.0), ahead(17_000.0, 2_000.0, 0.0)];
        let mut world = sky(&two);
        let single = inputs(&[(Switch::RadarMode, 1)]);
        fly(&mut world, &single, None, 0.2);
        assert_eq!(seen(&world, None).len(), 2);
        fly(&mut world, &single, Some(2), 0.2);
        let left = seen(&world, Some(2));
        assert_eq!((left.len(), left[0].id), (1, 2));
        assert_eq!(world.player().radar.follows, Some(2));
    }

    #[test]
    fn close_combat_modes_lock_what_is_in_their_part_of_the_sky() {
        let grabs = |mode: u8, other| {
            let mut world = sky(&[other]);
            fly(&mut world, &inputs(&[(Switch::RadarMode, mode)]), None, 0.2);
            world.player().radar.grabbed
        };
        let nose = ahead(6_000.0, 0.0, 200.0);
        let above = ahead(4_000.0, 0.0, 3_000.0);
        let beside = ahead(6_000.0, 1_100.0, 200.0);
        for (mode, wanted) in [
            (0, [None; 3]),
            (2, [Some(2), None, Some(2)]),
            (3, [Some(2), Some(2), None]),
            (4, [Some(2), None, None]),
        ] {
            assert_eq!(
                [nose, above, beside].map(|o| grabs(mode, o)),
                wanted,
                "{mode}"
            );
        }
        assert_eq!(grabs(2, ahead(25_000.0, 0.0, 0.0)), None, "too far");
        let friend = (nose.0, true);
        assert_eq!(grabs(2, friend), None);
    }

    #[test]
    fn ground_modes_see_the_ground_and_no_jets() {
        let one = [ahead(15_000.0, 0.0, 0.0)];
        for mode in [5, 6] {
            assert_eq!(sees(&one, &[(Switch::RadarMode, mode)]), 0);
            let mut world = sky(&one);
            fly(&mut world, &inputs(&[(Switch::RadarMode, mode)]), None, 0.2);
            assert!(world.player().radar.sees_ground());
        }
    }

    #[test]
    fn a_lost_target_stays_on_the_picture_for_a_moment() {
        let mut world = sky(&[ahead(15_000.0, 0.0, 0.0)]);
        fly(&mut world, &inputs(&[]), None, 0.2);
        // It is suddenly behind the jet, where the radar cannot look.
        world.aircraft[1].state.pos_ned_m.x = -15_000.0;
        fly(&mut world, &inputs(&[]), None, 1.0);
        let old = seen(&world, None);
        assert!(old.len() == 1 && old[0].remembered);
        assert!(!world.player_can_guide(2, &|_, _| 0.0));
        fly(&mut world, &inputs(&[]), None, 2.5);
        assert!(seen(&world, None).is_empty());
    }

    #[test]
    fn a_target_across_the_beam_hides_in_the_echo_of_the_ground() {
        let below = ahead(15_000.0, 0.0, -4_000.0);
        let mut world = sky(&[below]);
        fly(&mut world, &inputs(&[]), None, 0.1);
        assert_eq!(seen(&world, None).len(), 1);
        let speed = 230.0;
        world.aircraft[1].state.vel_ned_mps = DVec3::Y * speed;
        assert!(!world.player_can_guide(2, &|_, _| 0.0));
        // Against the sky the same course hides nothing.
        world.aircraft[1].state.pos_ned_m.z = -8_000.0;
        assert!(world.player_can_guide(2, &|_, _| 0.0));
    }

    #[test]
    fn noise_hides_how_far_a_jet_is_until_it_is_close() {
        let mut world = sky(&[ahead(25_000.0, 0.0, 0.0)]);
        world.aircraft[1].jams = true;
        fly(&mut world, &inputs(&[]), None, 0.2);
        let far = seen(&world, None);
        assert!(far.len() == 1 && far[0].jammed);
        assert!(!world.player_can_guide(2, &|_, _| 0.0));
        world.aircraft[1].state.pos_ned_m.x = 8_000.0;
        fly(&mut world, &inputs(&[]), None, 0.2);
        assert!(!seen(&world, None)[0].jammed);
        assert!(world.player_can_guide(2, &|_, _| 0.0));
    }

    #[test]
    fn the_flight_shares_what_it_sees_while_the_link_works() {
        // The enemy is behind the player and ahead of the friend.
        let others = [
            (DVec3::new(3_000.0, 1_000.0, -6_000.0), true),
            ahead(-9_000.0, 0.0, 0.0),
        ];
        let links = |set: &[(Switch, u8)], friend_up_m: f64| {
            let mut world = sky(&others);
            world.aircraft[1].state.pos_ned_m.z -= friend_up_m;
            fly(&mut world, &inputs(set), None, 0.2);
            assert!(seen(&world, None).iter().all(|c| c.id != 3));
            world.player().radar.link().iter().any(|t| t.id == 3)
        };
        assert!(links(&[], 0.0));
        assert!(!links(&[(Switch::DatalinkPower, 1)], 0.0));
        assert!(!links(&[(Switch::DatalinkMode, 1)], 0.0));
        assert!(!links(&[(Switch::IdentMaster, 1)], 0.0));
        // The antenna under the jet does not reach a friend high above.
        assert!(links(&[(Switch::IdentAntenna, 0)], 4_000.0));
        assert!(!links(&[(Switch::IdentAntenna, 1)], 4_000.0));
        assert!(links(&[(Switch::IdentAntenna, 1)], -4_000.0));
    }
}
