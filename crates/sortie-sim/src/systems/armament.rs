//! Power, cooling and release of the stores of a jet that a person flies: what
//! may leave now, how many bombs and how far apart, and what is thrown off.
//!
//! ESTIMATED: every time and distance in this file.

use super::electrics::{Electrics, Power};
use super::panel::{Panel, Switch};
use super::spec::Device;
use crate::bays::{Bay, BaySpec};
use crate::stores::{Slot, StoreKind, StoresState};

/// Seconds that cool the seeker of an AIM-9, and in which it warms up again.
const COOL_S: f64 = 20.0;
const WARMS_S: f64 = 60.0;
/// Seconds until an AIM-120 under power is ready.
const WARM_UP_S: f64 = 10.0;
/// Time between two stores that are thrown off.
const JETTISON_PAUSE_S: f64 = 0.1;
/// The second button works for this long after a press.
const SECOND_WAY_S: f64 = 0.5;
/// Metres on the ground between two bombs, by [`Switch::BombSpacing`].
pub const BOMB_SPACING_M: [f64; 3] = [10.0, 25.0, 50.0];
/// Bombs for one press, by [`Switch::BombCount`]. Only a jet with just bombs offers the last
/// two.
pub const BOMB_COUNT: [u8; 4] = [1, 2, 4, 8];
/// Seconds after which the fuse is live, by [`Switch::BombFuse`].
pub const BOMB_FUSE_S: [f64; 3] = [2.0, 5.0, f64::INFINITY];

/// Under the body, then inner and outer, left before right.
const STATIONS: [Switch; 5] = [
    Switch::StationCentre,
    Switch::StationLeftInner,
    Switch::StationLeftOuter,
    Switch::StationRightInner,
    Switch::StationRightOuter,
];
/// Lateral distance up to which a store hangs under the body, on an inner and
/// on an outer station of a wing; beyond that it is on the wingtip, m.
const STATION_ENDS_M: [f64; 3] = [1.0, 2.9, 5.0];

/// Why nothing left.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refusal {
    /// The stores have no power.
    NoPower,
    /// The jet stands on its wheels.
    OnWheels,
    /// Master arm is safe.
    Safe,
    /// No station and no kind of store is chosen, or nothing hangs there.
    NothingChosen,
    /// The doors of the bay are kept shut.
    DoorsShut,
    /// The hook does not open.
    Hung,
}

/// What happens around the stores in one step.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub(crate) struct Moment {
    pub master_arm: bool,
    pub on_wheels: bool,
    pub ground_speed_mps: f64,
    /// The pilot asks for bombs.
    pub drop: bool,
    pub bays: Option<BaySpec>,
    /// Carries only bombs, and has no missiles to keep in an emergency.
    pub bombs_only: bool,
    /// The way for a bomb is free, but for a press just now.
    pub doors_open: bool,
}

/// The pilot's part of the stores.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Armament {
    /// Stores and gun have power.
    pub powered: bool,
    /// How cold the seekers of the AIM-9s are; 1 is cold enough.
    pub cooled: f64,
    /// How far the AIM-120s have warmed up; 1 is ready.
    pub warmed: f64,
    /// Stations chosen for a jettison, as in [`STATIONS`].
    pub stations: [bool; STATIONS.len()],
    /// Seconds for which the second way still opens the hooks.
    second_s: f64,
    /// Slots that are being thrown off.
    leaving: u32,
    pause_s: f64,
    bombs_left: u8,
    next_bomb_s: f64,
    pressed: [bool; STATIONS.len() + 2],
}

impl Default for Armament {
    /// Ready for a fight.
    fn default() -> Self {
        Self {
            powered: true,
            cooled: 1.0,
            warmed: 1.0,
            stations: [false; STATIONS.len()],
            second_s: 0.0,
            leaving: 0,
            pause_s: 0.0,
            bombs_left: 0,
            next_bomb_s: 0.0,
            pressed: [false; STATIONS.len() + 2],
        }
    }
}

/// The station under which a store hangs, as in [`STATIONS`]; none for a
/// wingtip.
pub fn station(slot: &Slot) -> Option<usize> {
    let y = slot.pos_body_m.y;
    let out = STATION_ENDS_M.iter().position(|end| y.abs() < *end)?;
    Some(match (out, y > 0.0) {
        (0, _) => 0,
        (out, false) => out,
        (out, true) => out + 2,
    })
}

/// The bay that holds slot `i`, if any does.
pub(crate) fn bay_of(bays: Option<BaySpec>, i: usize, slot: &Slot) -> Option<Bay> {
    let bays = bays.filter(|_| !slot.kind.is_tank())?;
    Some(if i < 2 { bays.pair } else { Bay::Main })
}

/// Whether the pilot keeps the doors of this bay shut.
pub(crate) fn kept_shut(panel: &Panel, bay: Bay) -> bool {
    panel.on(match bay {
        Bay::Side => Switch::BaySide,
        Bay::Main => Switch::BayMain,
    })
}

/// Which stores the page of the jettison is set to.
fn chosen_kind(panel: &Panel, kind: StoreKind) -> bool {
    match panel.at(Switch::JettisonLoad) {
        1 => kind.is_tank(),
        2 => kind == StoreKind::Mk82,
        3 => kind == StoreKind::Aim120c,
        4 => kind == StoreKind::Aim9m,
        _ => false,
    }
}

impl Armament {
    /// One step. Returns whether a bomb is to leave now, and why something
    /// that was asked for does not happen.
    pub(crate) fn step(
        &mut self,
        panel: &Panel,
        electrics: &Electrics,
        stores: &StoresState,
        m: &Moment,
        dt_s: f64,
    ) -> (bool, Option<Refusal>) {
        self.powered = electrics.powers(Device::Stores);
        let way = |ready: f64, up_s: f64, down_s: f64| {
            let step = if self.powered {
                dt_s / up_s
            } else {
                -dt_s / down_s
            };
            (ready + step).clamp(0.0, 1.0)
        };
        self.cooled = way(self.cooled, COOL_S, WARMS_S);
        self.warmed = if self.powered {
            way(self.warmed, WARM_UP_S, WARM_UP_S)
        } else {
            0.0
        };
        let second = panel.on(Switch::AlternateRelease) || panel.on(Switch::AuxiliaryRelease);
        self.second_s = if second {
            SECOND_WAY_S
        } else {
            (self.second_s - dt_s).max(0.0)
        };

        for (i, s) in STATIONS.into_iter().enumerate() {
            if self.edge(i, panel.on(s)) {
                self.stations[i] = !self.stations[i];
            }
        }
        let emergency = self.edge(STATIONS.len(), panel.on(Switch::JettisonEmergency));
        let select = self.edge(STATIONS.len() + 1, panel.on(Switch::JettisonSelect));
        let mut refused = None;
        if emergency || select {
            let alive = electrics.power() != Power::None;
            match self.jettison(panel, stores, m, (emergency, alive)) {
                Ok(slots) => self.leaving |= slots,
                Err(why) => refused = Some(why),
            }
        }
        (self.ripple(panel, m, dt_s), refused)
    }

    /// The seeker of an AIM-9 is cold enough to see.
    pub fn seeker_is_cold(&self) -> bool {
        self.cooled >= 1.0
    }

    /// The second way opens the hooks.
    pub fn second_way(&self) -> bool {
        self.second_s > 0.0
    }

    fn edge(&mut self, i: usize, now: bool) -> bool {
        !std::mem::replace(&mut self.pressed[i], now) && now
    }

    /// The slots that the button throws off. The one for an emergency needs
    /// nothing but a live battery, and leaves only the first pair of AIM-9s, if the jet
    /// carries missiles.
    fn jettison(
        &mut self,
        panel: &Panel,
        stores: &StoresState,
        m: &Moment,
        (emergency, alive): (bool, bool),
    ) -> Result<u32, Refusal> {
        if !(alive && (emergency || self.powered)) {
            return Err(Refusal::NoPower);
        }
        if m.on_wheels && !panel.on(Switch::JettisonGround) {
            return Err(Refusal::OnWheels);
        }
        if !emergency && !m.master_arm {
            return Err(Refusal::Safe);
        }
        let (mut go, mut why) = (0, Refusal::NothingChosen);
        for (i, s) in stores.slots().iter().enumerate().filter(|(_, s)| s.loaded) {
            let by_station = station(s).is_some_and(|at| self.stations[at]);
            let chosen = by_station || chosen_kind(panel, s.kind);
            if !(if emergency {
                m.bombs_only || i >= 2
            } else {
                chosen
            }) {
                continue;
            }
            if bay_of(m.bays, i, s).is_some_and(|b| kept_shut(panel, b)) {
                why = Refusal::DoorsShut;
            } else if s.hung && !emergency && !self.second_way() {
                why = Refusal::Hung;
            } else {
                go |= 1 << i;
            }
        }
        if go == 0 {
            return Err(why);
        }
        self.stations = [false; STATIONS.len()];
        Ok(go)
    }

    /// The slot that is to be thrown off now.
    pub(crate) fn leaving(&mut self, dt_s: f64) -> Option<usize> {
        self.pause_s = (self.pause_s - dt_s).max(0.0);
        (self.leaving != 0 && self.pause_s <= 0.0).then(|| self.leaving.trailing_zeros() as usize)
    }

    /// It has left.
    pub(crate) fn has_left(&mut self, slot: usize) {
        self.leaving &= !(1 << slot);
        self.pause_s = JETTISON_PAUSE_S;
    }

    /// Whether a bomb is due: the first at once, the others of the same press
    /// at their distance.
    fn ripple(&mut self, panel: &Panel, m: &Moment, dt_s: f64) -> bool {
        if !(m.master_arm && self.powered) || m.on_wheels {
            self.bombs_left = 0;
            return false;
        }
        let place = |s: Switch, last: usize| usize::from(panel.at(s)).min(last);
        if m.drop {
            self.bombs_left = BOMB_COUNT[place(Switch::BombCount, BOMB_COUNT.len() - 1)];
            self.next_bomb_s = 0.0;
        } else if self.bombs_left == 0 || !m.doors_open {
            return false;
        } else {
            self.next_bomb_s -= dt_s;
            if self.next_bomb_s > 0.0 {
                return false;
            }
        }
        self.bombs_left -= 1;
        let apart_m = BOMB_SPACING_M[place(Switch::BombSpacing, 2)];
        self.next_bomb_s += apart_m / m.ground_speed_mps.max(30.0);
        true
    }
}

/// Seconds after which the fuse of a bomb dropped now is live.
pub fn fuse_s(panel: &Panel) -> f64 {
    BOMB_FUSE_S[usize::from(panel.at(Switch::BombFuse)).min(2)]
}

#[cfg(test)]
mod tests {
    use std::path::Path;
    use std::sync::Arc;

    use glam::DVec3;

    use super::*;
    use crate::SIM_DT_S;
    use crate::aircraft::{AircraftState, ControlInputs, JETS};
    use crate::airframe::Airframe;
    use crate::combat::{CombatTickEvents, CombatWorld, PlayerCombatCommands};

    struct Bench {
        world: CombatWorld,
        inputs: ControlInputs,
        arm: bool,
        jettisoned: u8,
        refused: Option<Refusal>,
        landed: Vec<bool>,
    }

    fn airframe(jet: &str) -> Arc<Airframe> {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/aircraft");
        Arc::new(Airframe::load(&dir.join(jet)).expect("jet"))
    }

    fn armed_jets() -> impl Iterator<Item = (&'static str, Arc<Airframe>)> {
        JETS.into_iter()
            .map(|j| (j, airframe(j)))
            .filter(|(_, a)| a.armed())
    }

    impl Bench {
        fn new(jet: Arc<Airframe>, loadout: usize, grounded: bool) -> Self {
            let state = if grounded {
                AircraftState::on_runway(&jet.spec, 0.0, 0.0, 0.0, 0.0, 0.6)
            } else {
                let at = DVec3::new(0.0, 0.0, -2_000.0);
                AircraftState::airborne(&jet.spec, at, 0.0, 220.0, 0.6, 0.7)
            };
            let mut world = CombatWorld::new(jet, state, 7);
            assert!(world.player_mut().equip_loadout(loadout));
            let mut b = Self {
                world,
                inputs: ControlInputs {
                    throttle: if grounded { 0.0 } else { 0.7 },
                    gear_down: grounded,
                    ..ControlInputs::default()
                },
                arm: true,
                jettisoned: 0,
                refused: None,
                landed: Vec::new(),
            };
            // The wheels take the weight.
            b.run(if grounded { 1.0 } else { 0.0 });
            b
        }

        fn load(&self, kind: StoreKind) -> u8 {
            self.world.player().stores.count(kind)
        }

        fn tick(&mut self, cmds: PlayerCombatCommands) -> CombatTickEvents {
            let cmds = PlayerCombatCommands {
                master_arm: self.arm,
                ..cmds
            };
            let ev = (self.world).step_tick(&self.inputs, &cmds, &|_, _| 0.0, SIM_DT_S);
            self.inputs.panel.release();
            self.jettisoned += ev.player_jettisoned;
            self.refused = ev.player_refused.or(self.refused);
            let landed = ev.bomb_results.iter().map(|r| r.impact.armed);
            self.landed.extend(landed);
            ev
        }

        fn run(&mut self, seconds: f64) {
            for _ in 0..(seconds / SIM_DT_S) as usize {
                self.tick(PlayerCombatCommands::default());
            }
        }

        fn press(&mut self, s: Switch) {
            self.inputs.panel.set(s, 1);
            self.run(2.0);
            // Large doors are slow.
            while self.world.player().armament.leaving != 0 {
                self.run(0.1);
            }
        }

        fn drop_bombs(&mut self) {
            self.tick(PlayerCombatCommands {
                drop_bomb: Some(DVec3::ZERO),
                ..PlayerCombatCommands::default()
            });
        }

        fn hang(&mut self, kind: StoreKind) {
            let stores = &mut self.world.player_mut().stores;
            let i = stores.next(kind, false).expect("one on");
            stores.hang(i);
        }
    }

    const KINDS: [fn(StoreKind) -> bool; 4] = [
        StoreKind::is_tank,
        |k| matches!(k, StoreKind::Mk82),
        |k| matches!(k, StoreKind::Aim120c),
        |k| matches!(k, StoreKind::Aim9m),
    ];

    #[test]
    fn every_store_of_every_jet_can_be_thrown_off_and_not_without_power() {
        for (jet, frame) in armed_jets() {
            for loadout in 0..frame.loadout_count() {
                for (i, is_kind) in KINDS.into_iter().enumerate() {
                    let mut b = Bench::new(Arc::clone(&frame), loadout, false);
                    let of = |b: &Bench| {
                        let slots = b.world.player().stores.slots();
                        slots.iter().filter(|s| s.loaded && is_kind(s.kind)).count()
                    };
                    let (all, on) = (b.world.player().stores.slots().len(), of(&b));
                    b.inputs.panel.set(Switch::JettisonLoad, i as u8 + 1);
                    b.inputs.panel.turn(Switch::PowerStores, false);
                    b.run(0.1);
                    b.press(Switch::JettisonSelect);
                    assert_eq!((of(&b), b.refused), (on, Some(Refusal::NoPower)), "{jet}");
                    b.inputs.panel.turn(Switch::PowerStores, true);
                    b.run(0.1);
                    let before = b.world.player().state;
                    b.refused = None;
                    b.press(Switch::JettisonSelect);
                    assert_eq!(of(&b), 0, "{jet} loadout {loadout} kind {i}");
                    if on == 0 {
                        assert_eq!(b.refused, Some(Refusal::NothingChosen));
                        continue;
                    }
                    assert_eq!((b.jettisoned, b.world.bombs.len()), (on as u8, on));
                    let after = b.world.player();
                    assert!(after.state.stores_mass_kg < before.stores_mass_kg - 80.0);
                    let left = after.stores.slots().iter().filter(|s| s.loaded);
                    assert_eq!(left.count(), all - on, "{jet}: nothing else goes");
                    assert_eq!(after.aim9_count, b.load(StoreKind::Aim9m));
                    assert_eq!(after.aim120_count, b.load(StoreKind::Aim120c));
                }
            }
        }
    }

    #[test]
    fn an_emergency_leaves_the_first_pair_and_takes_the_fuel_of_the_tanks_along() {
        for (jet, frame) in armed_jets() {
            let last = frame.loadout_count() - 1;
            let mut b = Bench::new(frame, last, false);
            b.arm = false;
            let was = b.world.player().state;
            let slots = b.world.player().stores.slots();
            let (all, tanks) = (slots.len(), slots.iter().any(|s| s.kind.is_tank()));
            b.press(Switch::JettisonEmergency);
            let kept = if b.world.player().airframe.bombs_only() {
                0
            } else {
                2
            };
            assert_eq!(usize::from(b.jettisoned), all - kept, "{jet}");
            assert_eq!(usize::from(b.load(StoreKind::Aim9m)), kept, "{jet}");
            let now = b.world.player().state;
            assert!(now.stores_drag_area_m2 <= was.stores_drag_area_m2);
            assert_eq!(was.fuel_kg - now.fuel_kg > 900.0, tanks, "{jet}");
            b.run(30.0);
            assert!(b.world.bombs.is_empty() && b.landed.is_empty(), "{jet}");
        }
    }

    #[test]
    fn on_the_wheels_nothing_falls_without_the_switch_for_it() {
        let mut b = Bench::new(airframe("f16c"), 3, true);
        b.press(Switch::JettisonEmergency);
        assert_eq!((b.jettisoned, b.refused), (0, Some(Refusal::OnWheels)));
        b.inputs.panel.turn(Switch::JettisonGround, true);
        b.press(Switch::JettisonEmergency);
        assert_eq!(b.jettisoned, 6);
    }

    #[test]
    fn a_selection_needs_master_arm_and_open_doors() {
        let mut b = Bench::new(airframe("f22a"), 3, false);
        b.inputs.panel.set(Switch::JettisonLoad, 2);
        b.arm = false;
        b.press(Switch::JettisonSelect);
        assert_eq!((b.jettisoned, b.refused), (0, Some(Refusal::Safe)));
        b.arm = true;
        b.inputs.panel.turn(Switch::BayMain, true);
        b.press(Switch::JettisonSelect);
        assert_eq!((b.jettisoned, b.refused), (0, Some(Refusal::DoorsShut)));
        b.drop_bombs();
        b.run(3.0);
        assert_eq!(b.load(StoreKind::Mk82), 2, "the doors hold them");
        assert_eq!(b.world.player().state.bays.open, [0.0; 2]);
        b.inputs.panel.turn(Switch::BayMain, false);
        b.run(2.0);
        assert_eq!(b.load(StoreKind::Mk82), 2, "and the order is forgotten");
        b.drop_bombs();
        b.run(2.0);
        assert_eq!(b.load(StoreKind::Mk82), 1);
        b.press(Switch::JettisonSelect);
        assert_eq!(b.load(StoreKind::Mk82), 0);
    }

    #[test]
    fn the_hornets_keys_choose_stations() {
        let jet = airframe("fa18c");
        let last = jet.loadout_count() - 1;
        let gone = |keys: &[Switch]| {
            let mut b = Bench::new(Arc::clone(&jet), last, false);
            for k in keys {
                b.inputs.panel.set(*k, 1);
                b.run(0.1);
            }
            b.press(Switch::JettisonSelect);
            let slots = b.world.player().stores.slots().iter();
            slots
                .filter(|s| !s.loaded)
                .map(|s| (s.kind, s.pos_body_m.y > 0.1))
                .collect::<Vec<_>>()
        };
        use StoreKind::{Aim120c, CentreTank, WingTank};
        assert_eq!(gone(&[Switch::StationCentre]), [(CentreTank, false)]);
        assert_eq!(gone(&[Switch::StationLeftInner]), [(WingTank, false)]);
        assert_eq!(gone(&[Switch::StationRightInner]), [(WingTank, true)]);
        assert_eq!(gone(&[Switch::StationLeftOuter]), [(Aim120c, false)]);
        assert_eq!(gone(&[Switch::StationRightOuter]), [(Aim120c, true)]);
        // The second press takes the choice back.
        assert_eq!(gone(&[Switch::StationCentre; 2]), []);
    }

    #[test]
    fn a_bomb_that_hangs_needs_the_second_way_or_an_emergency() {
        for (jet, way) in [
            ("f16c", Switch::AlternateRelease),
            ("fa18c", Switch::AuxiliaryRelease),
        ] {
            let mut b = Bench::new(airframe(jet), 3, false);
            b.hang(StoreKind::Mk82);
            b.drop_bombs();
            assert_eq!((b.load(StoreKind::Mk82), b.refused), (1, None));
            b.drop_bombs();
            assert_eq!(b.refused, Some(Refusal::Hung));
            assert_eq!(b.load(StoreKind::Mk82), 1, "{jet}");
            b.inputs.panel.set(way, 1);
            b.drop_bombs();
            assert_eq!(b.load(StoreKind::Mk82), 0, "{jet}");
        }
        let mut b = Bench::new(airframe("f15c"), 3, false);
        b.hang(StoreKind::Mk82);
        b.inputs.panel.set(Switch::JettisonLoad, 2);
        b.press(Switch::JettisonSelect);
        assert_eq!(b.load(StoreKind::Mk82), 1);
        b.press(Switch::JettisonEmergency);
        assert_eq!(b.load(StoreKind::Mk82), 0);
    }

    #[test]
    fn number_and_spacing_of_the_bombs_follow_the_panel() {
        let apart = |count: u8, spacing: u8| {
            let mut b = Bench::new(airframe("f16c"), 3, false);
            b.inputs.panel.set(Switch::BombCount, count);
            b.inputs.panel.set(Switch::BombSpacing, spacing);
            b.drop_bombs();
            let speed = b.world.player().state.vel_ned_mps.x;
            assert_eq!(b.world.bombs.len(), 1, "the first leaves at once");
            let mut ticks = 0;
            while b.world.bombs.len() < 2 && ticks < 240 {
                b.tick(PlayerCombatCommands::default());
                ticks += 1;
            }
            (b.world.bombs.len(), f64::from(ticks) * SIM_DT_S * speed)
        };
        assert_eq!(apart(0, 0).0, 1);
        for (i, want_m) in BOMB_SPACING_M.into_iter().enumerate() {
            let (n, far_m) = apart(1, i as u8);
            assert!(
                n == 2 && (far_m - want_m).abs() < 2.5,
                "{far_m} for {want_m}"
            );
        }
    }

    #[test]
    fn the_fuse_decides_whether_a_bomb_goes_off() {
        let lands = |fuse: u8, height_m: f64| {
            let mut b = Bench::new(airframe("f16c"), 3, false);
            b.world.player_mut().state.pos_ned_m.z = -height_m;
            b.inputs.panel.set(Switch::BombFuse, fuse);
            b.drop_bombs();
            for _ in 0..(12.0 / SIM_DT_S) as usize {
                b.tick(PlayerCombatCommands::default());
            }
            b.landed.clone()
        };
        // A fall of about four seconds.
        assert_eq!(lands(0, 90.0), [true]);
        assert_eq!(lands(1, 90.0), [false]);
        assert_eq!(lands(1, 300.0), [true]);
        assert_eq!(lands(2, 300.0), [false]);
    }

    #[test]
    fn without_power_nothing_fires_and_the_seekers_need_time_afterwards() {
        let mut b = Bench::new(airframe("f16c"), 2, false);
        b.inputs.panel.turn(Switch::PowerStores, false);
        b.run(WARMS_S);
        b.tick(PlayerCombatCommands {
            fire_missile: true,
            fire_gun: true,
            ..PlayerCombatCommands::default()
        });
        let me = b.world.player();
        assert_eq!((me.aim9_count, me.armament.cooled), (2, 0.0));
        assert!(b.world.projectiles.is_empty() && b.world.missiles.is_empty());
        b.inputs.panel.turn(Switch::PowerStores, true);
        b.run(WARM_UP_S + 1.0);
        let a = b.world.player().armament;
        assert!(a.warmed >= 1.0 && !a.seeker_is_cold());
        b.run(COOL_S - WARM_UP_S);
        assert!(b.world.player().armament.seeker_is_cold());
    }

    #[test]
    fn each_gun_has_its_own_drum_and_its_drive_needs_pressure() {
        let fires = |jet: &str, drive: bool| {
            let mut b = Bench::new(airframe(jet), 0, false);
            let full = b.world.player().gun.rounds_left;
            for _ in 0..(1.5 / SIM_DT_S) as usize {
                if !drive {
                    b.world.player_mut().state.systems.hydraulics =
                        crate::systems::Hydraulics::cold();
                }
                b.tick(PlayerCombatCommands {
                    fire_gun: true,
                    ..PlayerCombatCommands::default()
                });
            }
            (full, full - b.world.player().gun.rounds_left)
        };
        for (jet, rounds) in [
            ("f16c", 511),
            ("f15c", 940),
            ("fa18c", 578),
            ("f22a", 480),
            ("f35a", 180),
            ("tejas", 220),
        ] {
            let (full, fired) = fires(jet, true);
            assert_eq!(full, rounds, "{jet}");
            let most = match jet {
                "f35a" | "tejas" => 60..90,
                _ => 120..150,
            };
            assert!(most.contains(&fired), "{jet}: {fired}");
            assert_eq!(fires(jet, false).1, 0, "{jet}");
        }
    }
}
