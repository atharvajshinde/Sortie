//! What is broken inside a jet, by a hit, by wrong handling or by chance.
//!
//! `systems.ron` has a map of the inside: boxes in body axes, each with one
//! part. A bullet breaks the first part that its way through the jet meets.
//! Every other system asks here whether its part still works.

use glam::DVec3;
use serde::{Deserialize, Serialize};
use sortie_core::rng::SplitMix64;

use super::SystemsState;
use super::fuel::MAX_TANKS;
use super::hydraulics::MAX_HYDRAULICS;
use super::spec::{Device, PowerSource, SystemsSpec};
use crate::gun::segment_aabb_intersect;

/// How deep a shell and its fragments go into a jet (estimated).
const DEPTH_M: f64 = 3.0;
/// Chance that a part in their way breaks (estimated).
const SHELL_BREAKS: f64 = 0.6;
/// The same for the fragments of a warhead right beside the jet (estimated).
const BLAST_BREAKS: f64 = 0.3;
/// Seconds that an engine runs without oil before it suffers, and what it then
/// loses per second (estimated).
const DRY_S: f64 = 60.0;
const DRY_WEAR: f64 = 0.02;
/// How well surfaces obey with none, one, two, three and four channels of the
/// flight computer gone (estimated).
const CHANNELS_LEFT: [f64; 5] = [1.0, 1.0, 0.7, 0.4, 0.0];
/// The same for the two halves of the supply of electric surfaces.
const MOTORS_LEFT: [f64; 3] = [1.0, 0.6, 0.0];
/// Speed that the wheels bear when they are out, with some reserve above what is
/// usual, and how long they bear more (estimated). The flight computer takes
/// the flaps in by itself.
const GEAR_MPS: f64 = 170.0;
const TOO_FAST_S: f64 = 1.5;
/// Seconds of cranking that heat a starter up, and that it needs to cool
/// (estimated).
const STARTER_HOT_S: f64 = 100.0;
const STARTER_COOL_S: f64 = 180.0;
/// Seconds that a hung start may burn, and what it then costs per second
/// (estimated).
const HUNG_S: f64 = 15.0;
const HUNG_WEAR: f64 = 0.01;

/// A part that can break by itself. Sides are 0 for left or only, 1 for right.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Part {
    /// Main generator of an engine.
    Generator(u8),
    /// The smaller generator behind it.
    StandbyGenerator,
    /// Emergency generator or power unit.
    EmergencyUnit,
    /// Battery.
    Battery,
    /// The machine that starts the engines.
    Starter,
    /// Pump and lines of a hydraulic system, by its place in `systems.ron`.
    Pump(u8),
    /// Oil of an engine.
    Oil(u8),
    /// A tank inside, by its place in `systems.ron`.
    Tank(u8),
    /// One of the four channels of the flight computer.
    Channel(u8),
    /// One half of the supply of electric control surfaces.
    Motors(u8),
    /// Oxygen bottle or generator.
    Oxygen,
    /// Air conditioning: cabin pressure and the cooling of the avionics.
    Cooling,
    /// Hooks of the stores on one side.
    Hooks(u8),
    /// Drive of the landing gear.
    Gear,
    /// Drive of the landing flaps.
    Flaps,
    /// Brake of a main wheel.
    Brake(u8),
    /// Anything else that takes electricity.
    Device(Device),
}

/// How many channels a flight computer has, in every jet (estimated for some).
pub const FLIGHT_CHANNELS: u8 = 4;

const PUMPS: u32 = 7;
const OILS: u32 = PUMPS + MAX_HYDRAULICS as u32;
const TANKS: u32 = OILS + 2;
const CHANNELS: u32 = TANKS + MAX_TANKS as u32;
const MOTORS: u32 = CHANNELS + FLIGHT_CHANNELS as u32;
const HOOKS: u32 = MOTORS + 4;
const BRAKES: u32 = HOOKS + 4;
const DEVICES: u32 = BRAKES + 2;
const _: () = assert!(DEVICES + Device::COUNT as u32 <= 64, "a bit for each part");

impl Part {
    /// Its bit in [`Faults`].
    pub const fn bit(self) -> u64 {
        1 << match self {
            Self::Generator(side) => side as u32 & 1,
            Self::StandbyGenerator => 2,
            Self::EmergencyUnit => 3,
            Self::Battery => 4,
            Self::Starter => 5,
            Self::Gear => 6,
            Self::Pump(i) => PUMPS + i as u32 % MAX_HYDRAULICS as u32,
            Self::Oil(side) => OILS + (side as u32 & 1),
            Self::Tank(i) => TANKS + i as u32 % MAX_TANKS as u32,
            Self::Channel(i) => CHANNELS + i as u32 % FLIGHT_CHANNELS as u32,
            Self::Motors(half) => MOTORS + (half as u32 & 1),
            Self::Oxygen => MOTORS + 2,
            Self::Cooling => MOTORS + 3,
            Self::Hooks(side) => HOOKS + (side as u32 & 1),
            Self::Flaps => HOOKS + 2,
            Self::Brake(side) => BRAKES + (side as u32 & 1),
            Self::Device(d) => DEVICES + d as u32,
        }
    }

    /// Every part that a jet with these systems has.
    pub fn all(spec: &SystemsSpec) -> Vec<Self> {
        let e = &spec.electrics;
        let sources = e.sources.iter().filter_map(|s| match s.source {
            PowerSource::Main(side) => Some(Self::Generator(side)),
            PowerSource::Standby => Some(Self::StandbyGenerator),
            PowerSource::Emergency => Some(Self::EmergencyUnit),
            PowerSource::Battery => Some(Self::Battery),
            PowerSource::External => None,
        });
        let has = |d: Device| e.loads.iter().any(|l| l.device == d);
        // These break by their channels and halves.
        let whole = |d: &Device| !matches!(d, Device::FlightControls | Device::Actuators);
        let mut all: Vec<Self> = sources.collect();
        all.extend(
            (0u8..)
                .zip(&spec.hydraulics.systems)
                .map(|p| Self::Pump(p.0)),
        );
        all.extend((0u8..).take(spec.engines()).map(Self::Oil));
        all.extend((0u8..).zip(&spec.fuel.tanks).map(|p| Self::Tank(p.0)));
        all.extend((0..FLIGHT_CHANNELS).map(Self::Channel));
        all.extend([Self::Starter, Self::Oxygen, Self::Cooling, Self::Gear]);
        all.extend([Self::Brake(0), Self::Brake(1), Self::Flaps]);
        if has(Device::Actuators) {
            all.extend([Self::Motors(0), Self::Motors(1)]);
        }
        if has(Device::Stores) {
            all.extend([Self::Hooks(0), Self::Hooks(1)]);
        }
        let devices = e.loads.iter().map(|l| l.device);
        all.extend(devices.filter(whole).map(Self::Device));
        all
    }

    /// Its name in missions: `Generator(0)`, `Device(Radar)`.
    pub fn by_name(name: &str) -> Option<Self> {
        ron::from_str(name).ok()
    }
}

/// How often parts break by themselves in flight.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum Failures {
    /// Never.
    #[default]
    Off,
    /// About every twenty minutes.
    Rare,
    /// About every three minutes, for training.
    Often,
}

impl Failures {
    /// Chance of one in a step of `dt_s`.
    pub(crate) fn chance(self, dt_s: f64) -> f64 {
        match self {
            Self::Off => 0.0,
            Self::Rare => dt_s / 1_200.0,
            Self::Often => dt_s / 180.0,
        }
    }
}

/// What a flight forgives its pilot.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Rules {
    /// Wrong handling breaks parts.
    pub strict: bool,
    /// Parts break by themselves.
    pub failures: Failures,
}

/// One part and the room it takes, in body axes: ahead, right, down.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PartBox {
    /// What is there.
    pub part: Part,
    /// Its middle.
    pub at_m: [f64; 3],
    /// Half of its length, width and height.
    pub half_m: [f64; 3],
}

/// Which part a shell breaks that goes in at `from` towards `way` (body axes).
pub(crate) fn struck(
    inside: &[PartBox],
    from: DVec3,
    way: DVec3,
    rng: &mut SplitMix64,
) -> Option<Part> {
    let to = from + way.normalize_or_zero() * DEPTH_M;
    let mut met: Vec<(f64, Part)> = (inside.iter())
        .filter_map(|b| {
            let at = DVec3::from_array(b.at_m);
            let half = DVec3::from_array(b.half_m);
            Some((segment_aabb_intersect(from - at, to - at, half)?, b.part))
        })
        .collect();
    // The order of the file settles a tie.
    met.sort_by(|a, b| a.0.total_cmp(&b.0));
    (met.into_iter()).find_map(|(_, part)| (rng.next_f64() < SHELL_BREAKS).then_some(part))
}

/// Which parts a warhead breaks that goes off at `from` (body axes), with a
/// strength of `0.0..=1.0`. Those on its side suffer most.
pub(crate) fn blasted(
    inside: &[PartBox],
    from: DVec3,
    strength: f64,
    rng: &mut SplitMix64,
) -> Vec<Part> {
    let side = from.normalize_or_zero();
    (inside.iter())
        .filter(|b| {
            let faces = DVec3::from_array(b.at_m).normalize_or_zero().dot(side);
            rng.next_f64() < BLAST_BREAKS * strength * (1.0 + 0.6 * faces)
        })
        .map(|b| b.part)
        .collect()
}

/// What is broken in one jet.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Faults {
    pub(super) broken: u64,
    /// Seconds that each engine has run without oil, or hung in a start.
    pub(super) dry_s: [f64; 2],
    pub(super) hung_s: f64,
    /// Seconds that the wheels have been out too fast.
    pub(super) fast_s: f64,
    /// Heat of the starter; at 1 it burns.
    pub(super) starter_heat: f64,
    /// Wrong handling breaks parts.
    pub strict: bool,
}

impl Faults {
    /// Whether this part is broken.
    pub fn has(&self, part: Part) -> bool {
        self.broken & part.bit() != 0
    }

    /// Every part of this jet that is broken.
    pub fn broken(&self, spec: &SystemsSpec) -> impl Iterator<Item = Part> + use<> {
        let faults = *self;
        let all = if self.any() {
            Part::all(spec)
        } else {
            Vec::new()
        };
        all.into_iter().filter(move |p| faults.has(*p))
    }

    /// Whether anything is.
    pub fn any(&self) -> bool {
        self.broken != 0
    }

    /// Breaks a part. False if it was broken before.
    pub fn break_part(&mut self, part: Part) -> bool {
        let new = !self.has(part);
        self.broken |= part.bit();
        new
    }

    /// The ground crew has repaired everything.
    pub fn repair(&mut self) {
        *self = Self {
            strict: self.strict,
            ..Self::default()
        };
    }

    /// All of them as bits, for messages between computers.
    pub fn bits(&self) -> u64 {
        self.broken
    }

    /// Devices that are broken, a bit each.
    pub(super) fn devices(&self) -> u32 {
        (self.broken >> DEVICES) as u32
    }

    fn count(&self, first: Part, of: u32) -> usize {
        let from = first.bit().trailing_zeros();
        (self.broken >> from & ((1 << of) - 1)).count_ones() as usize
    }

    /// Channels of the flight computer that are gone.
    pub fn channels_gone(&self) -> usize {
        self.count(Part::Channel(0), FLIGHT_CHANNELS.into())
    }

    /// How well the flight computer still moves the surfaces.
    pub(super) fn computer(&self) -> f64 {
        CHANNELS_LEFT[self.channels_gone().min(4)]
    }

    /// How well electric surfaces are fed.
    pub(super) fn motors(&self) -> f64 {
        MOTORS_LEFT[self.count(Part::Motors(0), 2).min(2)]
    }

    /// Oil pressure of this engine is gone.
    pub fn is_dry(&self, side: usize) -> bool {
        self.has(Part::Oil(side as u8))
    }

    /// Follows the engines for one step. Returns what each loses of its health.
    pub(crate) fn wear_engines(&mut self, turning: [bool; 2], hung: bool, dt_s: f64) -> [f64; 2] {
        self.hung_s = if hung { self.hung_s + dt_s } else { 0.0 };
        let burns = self.strict && self.hung_s > HUNG_S;
        std::array::from_fn(|side| {
            if self.is_dry(side) && turning[side] {
                self.dry_s[side] += dt_s;
            }
            let dry = self.dry_s[side] > DRY_S && turning[side];
            let dry = if dry { DRY_WEAR * dt_s } else { 0.0 };
            dry + if burns { HUNG_WEAR * dt_s } else { 0.0 }
        })
    }
}

impl SystemsState {
    /// Breaks what the pilot handles wrongly. `cas_mps` is the airspeed,
    /// `gear` how far the wheels are out.
    pub(crate) fn step_handling(&mut self, cas_mps: f64, gear: f64, dt_s: f64) {
        if !self.faults.strict {
            return;
        }
        let cranks = self.starter.crank.is_some_and(|c| c.age_s > 0.0);
        let f = &mut self.faults;
        let fast = gear > 0.1 && cas_mps > GEAR_MPS;
        f.fast_s = if fast { f.fast_s + dt_s } else { 0.0 };
        if f.fast_s > TOO_FAST_S {
            f.break_part(Part::Gear);
        }
        let heat = if cranks {
            dt_s / STARTER_HOT_S
        } else {
            -dt_s / STARTER_COOL_S
        };
        f.starter_heat = (f.starter_heat + heat).max(0.0);
        if f.starter_heat >= 1.0 {
            f.break_part(Part::Starter);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::SIM_DT_S;
    use crate::aircraft::{AircraftSpec, AircraftState, ControlInputs, step_aircraft, test_jets};
    use crate::damage::{DamageState, break_part};
    use crate::gun::hit_volumes;
    use crate::systems::{StarterOrder, Switch};

    struct Jet {
        spec: AircraftSpec,
        state: AircraftState,
        damage: DamageState,
        inputs: ControlInputs,
    }

    impl Jet {
        fn flying(spec: AircraftSpec) -> Self {
            let at = DVec3::new(0.0, 0.0, -3_000.0);
            let mut state = AircraftState::airborne(&spec, at, 0.0, 200.0, 1.0, 0.7);
            state.gear.deploy = 0.0;
            let inputs = ControlInputs {
                throttle: 0.7,
                ..ControlInputs::default()
            };
            Self {
                spec,
                state,
                damage: DamageState::default(),
                inputs,
            }
        }

        fn run(&mut self, seconds: f64) {
            for _ in 0..(seconds / SIM_DT_S) as usize {
                let flat = |_: f64, _: f64| 0.0;
                let (spec, wind) = (&self.spec, DVec3::ZERO);
                step_aircraft(spec, &mut self.state, &self.inputs, wind, &flat, SIM_DT_S);
                crate::damage::step_damage(&mut self.state, &mut self.damage, 1.0, SIM_DT_S);
            }
        }

        fn powers(&self, d: Device) -> bool {
            self.state.systems.electrics.powers(d)
        }

        /// Whether what `part` does for the jet is gone.
        fn misses(&mut self, part: Part) -> bool {
            let hydraulics = self.spec.systems.hydraulics.clone();
            match part {
                Part::Generator(side) => {
                    // The other source carries on; without it the jet is dark.
                    self.inputs
                        .panel
                        .turn(Switch::generator(1 - usize::from(side)), false);
                    self.state.systems.faults.break_part(Part::StandbyGenerator);
                    self.run(0.1);
                    self.state.systems.electrics.emergency
                }
                Part::StandbyGenerator => {
                    self.inputs.panel.turn(Switch::Generator, false);
                    self.run(0.1);
                    self.state.systems.electrics.emergency
                }
                Part::EmergencyUnit => {
                    self.inputs.panel.turn(Switch::EmergencyPowerOn, true);
                    self.inputs.panel.turn(Switch::EmergencyGenerator, true);
                    self.run(0.1);
                    !self.state.systems.electrics.emergency
                }
                Part::Battery => {
                    for s in [
                        Switch::Generator,
                        Switch::Generator2,
                        Switch::EmergencyPowerOff,
                    ] {
                        self.inputs.panel.turn(s, s == Switch::EmergencyPowerOff);
                    }
                    let f = &mut self.state.systems.faults;
                    f.break_part(Part::StandbyGenerator);
                    f.break_part(Part::EmergencyUnit);
                    self.run(0.1);
                    !self.powers(Device::FlightControls)
                }
                Part::Starter => {
                    self.inputs.panel.set_fuel(false);
                    self.run(30.0);
                    self.inputs.panel.turn(Switch::Apu, true);
                    self.inputs.panel.set_starter(0, StarterOrder::Start);
                    self.run(1.0);
                    !self.state.systems.cranking()
                }
                Part::Pump(i) => {
                    self.run(10.0);
                    let mut p = self.state.systems.hydraulics.pressures(&hydraulics);
                    p.nth(usize::from(i)) == Some(0.0)
                }
                Part::Oil(side) => {
                    self.run(DRY_S + 10.0);
                    let m = self.state.multi.as_ref();
                    m.is_none_or(|_| self.state.engine_on(side.into()).running)
                        && self.state.worst_engine_health() < 0.85
                }
                Part::Tank(i) => {
                    // At idle, with nothing running from tank to tank.
                    self.inputs.throttle = 0.0;
                    self.inputs.panel.set(Switch::FuelTransfer, 2);
                    self.run(5.0);
                    let before = self.state.systems.fuel.tanks()[usize::from(i)];
                    self.run(20.0);
                    before - self.state.systems.fuel.tanks()[usize::from(i)] > 20.0
                }
                Part::Channel(_) => {
                    self.inputs.panel.set(Switch::Autopilot, 1);
                    self.run(0.2);
                    self.state.systems.flight.holds.is_none()
                }
                Part::Motors(_) => {
                    let p = self.state.systems.surface_power(&self.spec.systems);
                    p.tail == 0.6 && p.roll == 0.6 && p.rudder == 0.6
                }
                Part::Oxygen => !self.state.systems.air.supplied,
                Part::Cooling => {
                    // The cabin loses what it has over the air outside.
                    self.run(1.0);
                    let before = self.state.systems.air.cabin_altitude_m();
                    self.run(60.0);
                    self.state.systems.air.cabin_altitude_m() > before + 100.0
                }
                // The release of the stores asks, in `combat.rs`.
                Part::Hooks(_) => self.state.systems.faults.has(part),
                Part::Gear => {
                    let slow = (self.spec.gear.cycle_time_s / 5.0).max(1.0);
                    self.inputs.gear_down = true;
                    self.run(3.0 * slow);
                    let fell = self.state.gear.deploy > 0.3;
                    // Where the lever alone lets them fall, they stay down.
                    self.inputs.gear_down = false;
                    self.run(8.0 * slow);
                    fell != hydraulics.gear_release && (self.state.gear.deploy > 0.9) == fell
                }
                Part::Flaps => self.state.systems.surface_power(&self.spec.systems).flaps == 0.0,
                Part::Brake(side) => {
                    self.state = AircraftState::on_runway(&self.spec, 0.0, 0.0, 0.0, 0.0, 0.5);
                    self.state.systems.faults.break_part(part);
                    self.inputs.gear_down = true;
                    self.state.vel_ned_mps = DVec3::new(50.0, 0.0, 0.0);
                    (self.inputs.brake_l, self.inputs.brake_r) = (0.6, 0.6);
                    self.inputs.throttle = 0.0;
                    let heavy = self.state.multi.is_some();
                    self.run(if heavy { 5.0 } else { 1.5 });
                    // It turns to the side that still brakes.
                    let yaw = self.state.euler_rad().0.sin();
                    if side == 0 { yaw > 0.02 } else { yaw < -0.02 }
                }
                Part::Device(d) => !self.powers(d),
            }
        }
    }

    #[test]
    fn every_part_of_every_jet_is_missed_when_it_breaks() {
        for spec in test_jets() {
            for part in Part::all(&spec.systems) {
                let id = &spec.id;
                let mut whole = Jet::flying(spec.clone());
                whole.run(0.5);
                let mut hit = Jet::flying(spec.clone());
                hit.run(0.5);
                break_part(part, &mut hit.state, &mut hit.damage);
                hit.run(0.1);
                assert!(hit.misses(part), "{id}: {part:?} is not missed");
                if !matches!(part, Part::Hooks(_) | Part::Brake(_)) {
                    assert!(!whole.misses(part), "{id}: {part:?} is missed when whole");
                }
            }
        }
    }

    #[test]
    fn a_shell_can_reach_every_part_and_breaks_one() {
        for spec in test_jets() {
            let volumes = if spec.hit_volumes.is_empty() {
                hit_volumes(spec.aero.wingspan_m)
            } else {
                spec.hit_volumes.clone()
            };
            let inside = &spec.systems.inside;
            for b in inside {
                let at = DVec3::from_array(b.at_m);
                let ways = [DVec3::X, DVec3::Y, DVec3::Z].into_iter();
                let reached = ways.flat_map(|w| [w, -w]).any(|way| {
                    let from = at - way * 40.0;
                    // Where it goes into the jet.
                    let enters = |v: &crate::gun::HitVolume| {
                        let c = DVec3::from_array(v.center_body_m);
                        let half = DVec3::from_array(v.half_extents_m);
                        segment_aabb_intersect(from - c, at + way * 5.0 - c, half)
                    };
                    let first = volumes.iter().filter_map(enters).fold(2.0, f64::min);
                    let hole = from + way * 45.0 * first;
                    (0..200).any(|seed| {
                        let mut rng = SplitMix64::new(seed);
                        struck(inside, hole, way, &mut rng) == Some(b.part)
                    })
                });
                assert!(reached, "{}: nothing reaches {:?}", spec.id, b.part);
            }
        }
    }

    #[test]
    fn a_warhead_hurts_the_side_it_goes_off_on_and_the_same_way_each_time() {
        for spec in test_jets() {
            let inside = &spec.systems.inside;
            let (mut near, mut far) = (0, 0);
            for seed in 0..200 {
                let from = DVec3::new(0.0, -8.0, 0.0);
                let go = || blasted(inside, from, 0.6, &mut SplitMix64::new(seed));
                let hit = go();
                assert_eq!(hit, go());
                for b in inside.iter().filter(|b| hit.contains(&b.part)) {
                    near += u32::from(b.at_m[1] < -0.3);
                    far += u32::from(b.at_m[1] > 0.3);
                }
            }
            assert!(near > far, "{}: {near} {far}", spec.id);
        }
    }

    #[test]
    fn wrong_handling_breaks_things_only_when_nobody_helps() {
        for strict in [false, true] {
            for spec in test_jets() {
                let id = spec.id.clone();
                let mut jet = Jet::flying(spec.clone());
                jet.inputs.rules.strict = strict;
                jet.state.vel_ned_mps *= 1.3;
                jet.inputs.gear_down = true;
                jet.inputs.throttle = 1.0;
                jet.run(5.0);
                assert_eq!(jet.state.systems.faults.has(Part::Gear), strict, "{id}");

                // Cranked again and again without a rest.
                let mut jet = Jet::flying(spec.clone());
                jet.state = AircraftState::parked_cold(&spec, 0.0, 0.0, 0.0, 0.0, 0.65);
                jet.inputs.rules.strict = strict;
                jet.inputs.throttle = 0.0;
                jet.inputs.gear_down = true;
                jet.inputs.panel.set_fuel(false);
                jet.inputs.panel.turn(Switch::Apu, true);
                for _ in 0..200 {
                    jet.inputs.panel.set_starter(0, StarterOrder::Start);
                    jet.state.systems.starter.bottles = 2;
                    jet.run(1.0);
                }
                assert_eq!(jet.state.systems.faults.has(Part::Starter), strict, "{id}");
            }
        }
    }

    #[test]
    fn parts_have_a_bit_each_and_names_for_missions() {
        for spec in test_jets() {
            let all = Part::all(&spec.systems);
            let bits = all.iter().fold(0, |b, p| b | p.bit());
            assert_eq!(bits.count_ones() as usize, all.len(), "{}", spec.id);
        }
        assert_eq!(
            Part::by_name("Device(Radar)"),
            Some(Part::Device(Device::Radar))
        );
        assert_eq!(Part::by_name("Pump(1)"), Some(Part::Pump(1)));
        assert_eq!(Part::by_name("Wings"), None);
    }
}
