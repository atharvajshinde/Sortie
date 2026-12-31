//! Tanks, pumps and valves: which tank the fuel is in and what reaches the
//! engines.
//!
//! `AircraftState::fuel_kg` stays the sum of all tanks. The flight model's
//! figures hold for tanks that empty in the planned order, so the balance only
//! moves by what differs from that order.

use super::panel::{Panel, Switch};
use super::spec::{FuelSpec, FuelValve, Refuelling, TankSpec};

/// Most tanks a jet may have, inside and outside.
pub const MAX_TANKS: usize = 9;
/// Most tanks that can hang outside.
pub const MAX_EXTERNAL: usize = 3;

/// What moves from one group of tanks into the feed tanks, kg/s. More than
/// any engine burns (estimated).
const TRANSFER_KG_S: f64 = 30.0;
/// Height up to which fuel still runs to the engines without pumps, metres
/// (estimated).
pub const GRAVITY_CEILING_M: f64 = 6_000.0;
/// Seconds the refuelling door or probe takes (estimated).
const DOOR_S: f64 = 4.0;
/// Pressure that it needs.
const DOOR_PRESSURE: f64 = 0.3;
/// Differences in balance too small to be felt, metres. They also hide the
/// rounding of a sum over many ticks.
const BALANCE_SLACK_M: f64 = 0.01;
/// Lateral distance beyond which a tank inside belongs to the wing, metres.
const WING_TANK_M: f64 = 1.5;
/// A smaller difference between the tanks and their sum is rounding, kg.
const ROUNDING_KG: f64 = 1e-6;
/// Needle of a gauge under test, kg (2,000 lb; estimated).
const GAUGE_TEST_KG: f64 = 907.2;

type Tanks = [f64; MAX_TANKS];

/// What reaches the engines.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Supply {
    /// Fuel reaches this engine.
    pub reaches: [bool; 2],
    /// Enough for the afterburner too.
    pub pumped: bool,
}

/// Live state of the fuel system.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FuelState {
    /// Fuel in each tank, kg: those of [`FuelSpec::tanks`], then the external
    /// ones.
    pub(super) tanks: Tanks,
    /// Which external tanks hang on the jet.
    pub(super) fitted: [bool; MAX_EXTERNAL],
    /// Refuelling door or probe, 0 shut to 1 open.
    pub door: f64,
    /// Rate of all leaks, kg/s.
    leak_kg_s: f64,
    /// How the leaks share it: left wing, right wing, body.
    pub(super) holes: [f64; MAX_TANKS],
    /// Fuel leaves through the dump pipe.
    pub dumping: bool,
    /// The pumps have power.
    pumps: bool,
    /// Fuel that runs without pumps reaches the engines at this height.
    low_enough: bool,
}

impl Default for FuelState {
    fn default() -> Self {
        Self {
            tanks: [0.0; MAX_TANKS],
            fitted: [false; MAX_EXTERNAL],
            door: 0.0,
            leak_kg_s: 0.0,
            holes: [0.0; MAX_TANKS],
            dumping: false,
            pumps: true,
            low_enough: true,
        }
    }
}

/// Tanks that empty together.
type Group = [bool; MAX_TANKS];

/// The groups in the order in which they empty; the feed tanks come last.
fn groups(spec: &FuelSpec, fitted: [bool; MAX_EXTERNAL]) -> impl DoubleEndedIterator<Item = Group> {
    let inside = spec.tanks.len();
    let tank = move |i: usize| spec.tanks.get(i).or_else(|| spec.external.get(i - inside));
    let empties = move |i: usize| {
        tank(i).is_some_and(|t| t.feeds.is_empty())
            && (i < inside || fitted.get(i - inside) == Some(&true))
    };
    // A tank and the next one, if that is its mirror image.
    let pair = move |i: usize| {
        let (Some(a), Some(b)) = (tank(i), tank(i + 1)) else {
            return false;
        };
        a.at_m.1 != 0.0 && a.at_m.0 == b.at_m.0 && a.at_m.1 == -b.at_m.1
    };
    let same_list = move |i: usize| (i < inside) == (i + 1 < inside);
    let with_next = move |i: usize| {
        i + 1 < MAX_TANKS && same_list(i) && pair(i) && empties(i) && empties(i + 1)
    };
    let external = inside..MAX_TANKS;
    let order = external.chain(0..inside);
    let transfer = order.filter_map(move |i| {
        if !empties(i) || (i > 0 && with_next(i - 1)) {
            return None;
        }
        let mut g = [false; MAX_TANKS];
        g[i] = true;
        if with_next(i) {
            g[i + 1] = true;
        }
        Some(g)
    });
    let mut feed = [false; MAX_TANKS];
    for (on, t) in feed.iter_mut().zip(&spec.tanks) {
        *on = !t.feeds.is_empty();
    }
    transfer.chain(std::iter::once(feed))
}

/// Takes up to `kg` from the tanks of `from`, each by what it holds, and
/// returns what came.
fn take(tanks: &mut Tanks, from: Group, kg: f64) -> f64 {
    let held: f64 = (tanks.iter().zip(from))
        .filter_map(|(t, on)| on.then_some(*t))
        .sum();
    if held <= 0.0 || kg <= 0.0 {
        return 0.0;
    }
    let left = 1.0 - (kg / held).min(1.0);
    for (t, on) in tanks.iter_mut().zip(from) {
        if on {
            *t *= left;
        }
    }
    kg.min(held)
}

/// Puts up to `kg` into the tanks of `to`, each by the room it has, and
/// returns what went in.
fn give(spec: &FuelSpec, tanks: &mut Tanks, to: Group, kg: f64) -> f64 {
    let room = |i: usize, t: f64| (capacity_kg(spec, i) - t).max(0.0);
    let all: f64 = (0..MAX_TANKS)
        .filter(|&i| to[i])
        .map(|i| room(i, tanks[i]))
        .sum();
    if all <= 0.0 || kg <= 0.0 {
        return 0.0;
    }
    let share = (kg / all).min(1.0);
    for i in (0..MAX_TANKS).filter(|&i| to[i]) {
        tanks[i] += room(i, tanks[i]) * share;
    }
    kg.min(all)
}

fn capacity_kg(spec: &FuelSpec, i: usize) -> f64 {
    let all = spec.tanks.iter().chain(&spec.external);
    all.skip(i).map(|t| t.capacity_kg).next().unwrap_or(0.0)
}

/// Puts `kg` into the tanks, or takes them out if negative, in the planned
/// order.
fn adjust(spec: &FuelSpec, tanks: &mut Tanks, fitted: [bool; MAX_EXTERNAL], kg: f64) {
    let mut left = kg.abs();
    if kg > 0.0 {
        for g in groups(spec, fitted).rev() {
            left -= give(spec, tanks, g, left);
        }
        // More than all of them hold: nobody measures that.
        tanks[0] += left.max(0.0);
    } else {
        for g in groups(spec, fitted) {
            left -= take(tanks, g, left);
        }
    }
}

impl FuelState {
    /// Fuel in every tank, kg: those inside, then the external ones.
    pub fn tanks(&self) -> &[f64; MAX_TANKS] {
        &self.tanks
    }

    /// Whether external tank `i` hangs on the jet.
    pub fn is_fitted(&self, i: usize) -> bool {
        self.fitted.get(i) == Some(&true)
    }

    /// Hangs external tanks on the jet, empty, or drops them with all that is
    /// in them. Returns what went with them, kg.
    pub fn fit(&mut self, spec: &FuelSpec, fitted: [bool; MAX_EXTERNAL]) -> f64 {
        self.fitted = fitted;
        let mut lost = 0.0;
        for (i, on) in fitted.into_iter().enumerate() {
            if let Some(t) = self.tanks.get_mut(spec.tanks.len() + i)
                && !on
            {
                lost += std::mem::take(t);
            }
        }
        lost
    }

    /// What all tanks of the jet hold when full, those outside included, kg.
    pub fn capacity_kg(&self, spec: &FuelSpec) -> f64 {
        let outside = (spec.external.iter().zip(self.fitted)).filter(|(_, on)| *on);
        spec.tanks
            .iter()
            .chain(outside.map(|(t, _)| t))
            .map(|t| t.capacity_kg)
            .sum()
    }

    /// Whether anything hangs outside that holds fuel.
    pub fn has_external(&self) -> bool {
        self.fitted.contains(&true)
    }

    /// A hit opened a hole in this tank that lets `kg_s` out.
    pub fn hole(&mut self, tank: usize, kg_s: f64) {
        if let Some(h) = self.holes.get_mut(tank) {
            *h += kg_s;
        }
    }

    /// Sets the rate of all leaks together; none closes every hole.
    pub fn set_leak(&mut self, kg_s: f64) {
        self.leak_kg_s = kg_s;
        if kg_s <= 0.0 {
            self.holes = [0.0; MAX_TANKS];
        }
    }

    /// Moves fuel between the tanks for one step, and out of the jet through
    /// leaks and the dump pipe. `total_kg` is the jet's fuel. Where that was
    /// changed from outside, the tanks follow in the planned order.
    pub fn step(
        &mut self,
        spec: &FuelSpec,
        panel: &Panel,
        (pumps, pressure, altitude_m): (bool, f64, f64),
        total_kg: &mut f64,
        dt_s: f64,
    ) {
        self.pumps = pumps;
        self.low_enough = altitude_m < GRAVITY_CEILING_M;
        self.settle(spec, *total_kg);

        let open = panel.on(Switch::AirRefuel) && spec.refuelling.is_some();
        if pressure >= DOOR_PRESSURE {
            let way = if open { dt_s } else { -dt_s };
            self.door = (self.door + way / DOOR_S).clamp(0.0, 1.0);
        }

        self.leak(spec, total_kg, dt_s);

        // The feed tanks are filled from the first group that has any and may
        // empty.
        let mut feed = [false; MAX_TANKS];
        let mut source = None;
        let mut wing_first = None;
        for g in groups(spec, self.fitted) {
            feed = g;
            let first = g.iter().position(|on| *on).unwrap_or(0);
            let held = (g.iter().zip(&self.tanks)).any(|(on, t)| *on && *t > 0.0);
            let is_feed = spec.tanks.get(first).is_some_and(|t| !t.feeds.is_empty());
            if !held || is_feed || !self.may_empty(spec, panel, first) {
                continue;
            }
            source = source.or(Some(g));
            let wing = tank(spec, first).is_some_and(|t| t.valve == Some(FuelValve::Wing));
            if wing && first >= spec.tanks.len() {
                wing_first = wing_first.or(Some(g));
            }
        }
        if panel.at(Switch::FuelTransfer) == WING_FIRST {
            source = wing_first.or(source);
        }
        self.dumping = false;
        let Some(from) = source else { return };
        // Bleed air presses the fuel over, so this works without the pumps.
        let mut moved = self.tanks;
        let taken = take(&mut moved, from, TRANSFER_KG_S * dt_s);
        let given = give(spec, &mut moved, feed, taken);
        take(&mut self.tanks, from, given);
        give(spec, &mut self.tanks, feed, given);
        // The dump pipe hangs on the transfer line: the feed tanks stay full.
        if panel.on(Switch::FuelDump) && spec.dump_kg_s > 0.0 && pumps {
            let out = take(&mut self.tanks, from, spec.dump_kg_s * dt_s);
            *total_kg = (*total_kg - out).max(0.0);
            self.dumping = out > 0.0;
        }
    }

    /// Whether the valves let tank `i` run into the feed tanks.
    fn may_empty(&self, spec: &FuelSpec, panel: &Panel, i: usize) -> bool {
        let shut = match tank(spec, i).and_then(|t| t.valve) {
            Some(FuelValve::Wing) => panel.on(Switch::FuelWingTanks),
            Some(FuelValve::Centre) => panel.on(Switch::FuelCentreTank),
            None => false,
        };
        // An open refuelling door takes the pressure off the tanks outside.
        let outside = i >= spec.tanks.len();
        !shut && panel.at(Switch::FuelTransfer) != TRANSFER_STOP && !(outside && self.door > 0.0)
    }

    /// Lets the tanks follow a total that somebody else has changed, and
    /// takes up the rounding.
    fn settle(&mut self, spec: &FuelSpec, total_kg: f64) {
        let off = total_kg - self.tanks.iter().sum::<f64>();
        if off.abs() < ROUNDING_KG {
            // Never out of a tank that a valve keeps shut.
            let feeds = spec.tanks.iter().position(|t| !t.feeds.is_empty());
            let t = &mut self.tanks[feeds.unwrap_or(0)];
            *t = (*t + off).max(0.0);
        } else {
            adjust(spec, &mut self.tanks, self.fitted, off);
        }
    }

    fn leak(&mut self, spec: &FuelSpec, total_kg: &mut f64, dt_s: f64) {
        if self.leak_kg_s <= 0.0 {
            return;
        }
        let mut left = self.leak_kg_s;
        for (i, kg_s) in self.holes.into_iter().enumerate() {
            let kg_s = kg_s.min(left);
            left -= kg_s;
            let mut one = [false; MAX_TANKS];
            one[i] = true;
            let out = take(&mut self.tanks, one, kg_s * dt_s);
            *total_kg = (*total_kg - out).max(0.0);
        }
        // Where nobody knows the hole, the fuel runs out of the body, from one
        // tank after the other.
        let mut kg = left * dt_s;
        while kg > 0.0 {
            let Some(i) = self.fullest_in_body(spec) else {
                break;
            };
            let mut one = [false; MAX_TANKS];
            one[i] = true;
            let out = take(&mut self.tanks, one, kg);
            *total_kg = (*total_kg - out).max(0.0);
            kg -= out;
        }
    }

    fn fullest_in_body(&self, spec: &FuelSpec) -> Option<usize> {
        (spec.tanks.iter().enumerate())
            .filter(|(i, t)| t.at_m.1.abs() <= WING_TANK_M && self.tanks[*i] > 0.0)
            .max_by(|a, b| self.tanks[a.0].total_cmp(&self.tanks[b.0]))
            .map(|(i, _)| i)
    }

    /// What reaches the engines in this step.
    pub fn supply(&self, spec: &FuelSpec) -> Supply {
        let holds = |side: u8| {
            (spec.tanks.iter().zip(&self.tanks)).any(|(t, kg)| t.feeds.contains(&side) && *kg > 0.0)
        };
        let own = [holds(0), holds(1)];
        // With pumps an engine whose tank is dry drinks from the other's.
        let reaches = own.map(|o| o || (self.pumps && own.contains(&true)));
        Supply {
            reaches: reaches.map(|r| r && (self.pumps || self.low_enough)),
            pumped: self.pumps,
        }
    }

    /// Takes what the engines burnt in this step, kg each, and returns the sum
    /// that was there.
    pub fn burn(&mut self, spec: &FuelSpec, burnt_kg: [f64; 2]) -> f64 {
        let mut sum = 0.0;
        for (side, kg) in (0u8..).zip(burnt_kg) {
            let mut own = [false; MAX_TANKS];
            let mut any = [false; MAX_TANKS];
            for (i, t) in spec.tanks.iter().enumerate() {
                own[i] = t.feeds.contains(&side);
                any[i] = !t.feeds.is_empty();
            }
            let got = take(&mut self.tanks, own, kg);
            sum += got + take(&mut self.tanks, any, kg - got);
        }
        sum
    }

    /// How far the balance is from that of tanks emptied as planned, metres
    /// ahead and to the right, in a jet of `mass_kg`.
    pub fn shift_m(&self, spec: &FuelSpec, mass_kg: f64) -> (f64, f64) {
        let mut planned = [0.0; MAX_TANKS];
        adjust(spec, &mut planned, self.fitted, self.tanks.iter().sum());
        let all = spec.tanks.iter().chain(&spec.external);
        let (mut ahead, mut right) = (0.0, 0.0);
        for (i, t) in all.enumerate().take(MAX_TANKS) {
            let more = self.tanks[i] - planned[i];
            ahead += more * t.at_m.0;
            right += more * t.at_m.1;
        }
        let felt = |moment: f64| {
            let m = moment / mass_kg;
            m - m.clamp(-BALANCE_SLACK_M, BALANCE_SLACK_M)
        };
        (felt(ahead), felt(right))
    }

    /// What the gauge's needle shows with its knob where it stands, kg.
    pub fn gauge_kg(&self, spec: &FuelSpec, panel: &Panel) -> f64 {
        let inside = spec.tanks.len();
        match panel.at(Switch::FuelGauge) {
            GAUGE_TEST => GAUGE_TEST_KG,
            GAUGE_FEED => self.feed_kg(spec),
            GAUGE_EXTERNAL => self.external_kg(spec),
            _ => self.tanks[..inside].iter().sum(),
        }
    }

    /// Fuel in the tanks that feed the engines, kg.
    pub fn feed_kg(&self, spec: &FuelSpec) -> f64 {
        (spec.tanks.iter().zip(&self.tanks))
            .filter(|(t, _)| !t.feeds.is_empty())
            .map(|(_, kg)| kg)
            .sum()
    }

    /// Fuel in the tanks outside, kg.
    pub fn external_kg(&self, spec: &FuelSpec) -> f64 {
        self.tanks[spec.tanks.len()..].iter().sum()
    }

    /// The refuelling door is open, or the probe out, and fuel could come.
    pub fn ready_to_refuel(&self) -> bool {
        self.door >= 1.0
    }

    /// Drag area of the open door or the probe, m^2 (estimated).
    pub fn door_drag_area_m2(&self, spec: &FuelSpec) -> f64 {
        self.door
            * match spec.refuelling {
                Some(Refuelling::Probe) => 0.06,
                Some(Refuelling::Slipway) => 0.02,
                None => 0.0,
            }
    }
}

fn tank(spec: &FuelSpec, i: usize) -> Option<&TankSpec> {
    let inside = spec.tanks.len();
    (spec.tanks.get(i)).or_else(|| spec.external.get(i.checked_sub(inside)?))
}

/// Positions of [`Switch::FuelTransfer`].
const WING_FIRST: u8 = 1;
const TRANSFER_STOP: u8 = 2;
/// Positions of [`Switch::FuelGauge`].
const GAUGE_TEST: u8 = 1;
const GAUGE_FEED: u8 = 2;
const GAUGE_EXTERNAL: u8 = 3;

#[cfg(test)]
mod tests {
    use glam::DVec3;

    use super::*;
    use crate::SIM_DT_S;
    use crate::aircraft::{AircraftSpec, AircraftState, ControlInputs, step_aircraft, test_jets};

    struct Bench {
        spec: AircraftSpec,
        state: AircraftState,
        inputs: ControlInputs,
    }

    impl Bench {
        /// In level flight, with every tank full that the jet can carry.
        fn full(spec: AircraftSpec) -> Self {
            let at = DVec3::new(0.0, 0.0, -5_000.0);
            let mut state = AircraftState::airborne(&spec, at, 0.0, 240.0, 1.0, 0.7);
            let fuel = &spec.systems.fuel;
            state.systems.fuel.fit(fuel, [true; MAX_EXTERNAL]);
            state.fuel_kg = state.systems.fuel.capacity_kg(fuel);
            let inputs = ControlInputs {
                throttle: 0.7,
                ..ControlInputs::default()
            };
            Self {
                spec,
                state,
                inputs,
            }
        }

        fn run(&mut self, seconds: f64) {
            self.run_with(seconds, |_| {});
        }

        fn run_with(&mut self, seconds: f64, mut each: impl FnMut(&mut AircraftState)) {
            for _ in 0..(seconds / SIM_DT_S) as usize {
                let ground = |_: f64, _: f64| 0.0;
                let (s, i) = (&mut self.state, &self.inputs);
                step_aircraft(&self.spec, s, i, DVec3::ZERO, &ground, SIM_DT_S);
                each(s);
            }
        }

        fn sum(&self) -> f64 {
            self.state.systems.fuel.tanks().iter().sum()
        }

        fn outside(&self) -> f64 {
            let fuel = &self.state.systems.fuel;
            fuel.external_kg(&self.spec.systems.fuel)
        }

        fn set(&mut self, kg: f64) {
            self.state.fuel_kg = kg;
            self.run(SIM_DT_S * 1.5);
        }
    }

    #[test]
    fn no_jet_warns_of_low_fuel_with_plenty_left() {
        for spec in test_jets() {
            let full_kg = spec.mass.max_internal_fuel_kg;
            let mut jet = Bench::full(spec);
            for (share, low) in [(1.0, false), (0.5, false), (0.2, false), (0.1, true)] {
                jet.set(share * full_kg);
                let said = jet.state.is_fuel_low(&jet.spec);
                assert_eq!(said, low, "{} at {share}", jet.spec.id);
            }
        }
    }

    #[test]
    fn fuel_is_neither_made_nor_lost() {
        for spec in test_jets() {
            let id = spec.id.clone();
            let mut jet = Bench::full(spec);
            jet.run(SIM_DT_S * 1.5);
            let before = jet.state.fuel_kg;
            jet.inputs.throttle = 1.0;
            jet.inputs.panel.turn(Switch::FuelDump, true);
            jet.state.systems.fuel.set_leak(1.5);
            // A tank that stays full, or its hole would run dry.
            let tanks = &jet.spec.systems.fuel.tanks;
            let feed = tanks.iter().position(|t| !t.feeds.is_empty());
            jet.state.systems.fuel.hole(feed.expect("one"), 1.0);
            let (dump_kg_s, mut burnt, mut dumped, mut leaked) =
                (jet.spec.systems.fuel.dump_kg_s, 0.0, 0.0, 0.0);
            jet.run_with(60.0, |s| {
                burnt += s.engine.fuel_flow_kg_s * SIM_DT_S;
                dumped += f64::from(u8::from(s.systems.fuel.dumping)) * dump_kg_s * SIM_DT_S;
                leaked += 1.5 * SIM_DT_S;
            });
            let gone = before - jet.state.fuel_kg;
            assert!(burnt > 50.0, "{id}");
            assert_eq!(dumped > 0.0, dump_kg_s > 0.0, "{id}");
            let off = gone - burnt - dumped - leaked;
            assert!(off.abs() < 1e-6, "{id}: {off} kg are missing");
            assert!((jet.sum() - jet.state.fuel_kg).abs() < 0.2, "{id}");
        }
    }

    #[test]
    fn tanks_outside_go_first_and_the_balance_stays_all_the_way_down() {
        for spec in test_jets() {
            let id = spec.id.clone();
            let mut jet = Bench::full(spec);
            let inside = jet.spec.mass.max_internal_fuel_kg;
            for share in [1.0, 0.8, 0.5, 0.2, 0.05] {
                jet.set(share * inside);
                assert_eq!(jet.outside(), 0.0, "{id} at {share}");
                let shift = (jet.state.systems.fuel).shift_m(&jet.spec.systems.fuel, 10_000.0);
                assert_eq!(shift, (0.0, 0.0), "{id} at {share}");
            }
            // With nothing wrong the feed tanks stay full to the last.
            let mut jet = Bench::full(jet.spec);
            jet.run(20.0);
            let feed: f64 = (jet.spec.systems.fuel.tanks.iter())
                .filter(|t| !t.feeds.is_empty())
                .map(|t| t.capacity_kg)
                .sum();
            let held = (jet.state.systems.fuel).feed_kg(&jet.spec.systems.fuel);
            assert!(feed - held < 1.0, "{id}: {held} of {feed}");
        }
    }

    #[test]
    fn a_shut_valve_or_an_open_door_keeps_fuel_outside() {
        for spec in test_jets() {
            let id = spec.id.clone();
            let has = !spec.systems.fuel.external.is_empty();
            if !has {
                continue;
            }
            let mut jet = Bench::full(spec);
            for s in [Switch::FuelWingTanks, Switch::FuelCentreTank] {
                jet.inputs.panel.turn(s, true);
            }
            jet.run(1.0);
            let kept = jet.outside();
            jet.run(20.0);
            assert_eq!(jet.outside(), kept, "{id} valves");
            jet.inputs.panel = Panel::default();
            jet.run(5.0);
            assert!(jet.outside() < kept, "{id}");
            jet.inputs.panel.set(Switch::FuelTransfer, TRANSFER_STOP);
            jet.run(0.1);
            let kept = jet.outside();
            jet.run(5.0);
            assert_eq!(jet.outside(), kept, "{id} transfer");
            jet.inputs.panel = Panel::default();
            jet.inputs.panel.turn(Switch::AirRefuel, true);
            jet.run(DOOR_S + 1.0);
            assert!(jet.state.systems.fuel.ready_to_refuel(), "{id}");
            let kept = jet.outside();
            jet.run(5.0);
            assert_eq!(jet.outside(), kept, "{id} door");
        }
    }

    #[test]
    fn dumping_leaves_the_feed_tanks_alone() {
        for spec in test_jets()
            .into_iter()
            .filter(|s| s.systems.fuel.dump_kg_s > 0.0)
        {
            let mut jet = Bench::full(spec);
            jet.set(0.9 * jet.spec.mass.max_internal_fuel_kg);
            jet.inputs.panel.turn(Switch::FuelDump, true);
            jet.run(1.0);
            for _ in 0..9_000 {
                if jet.state.systems.fuel.dumping {
                    jet.run(1.0);
                }
            }
            let fuel = &jet.state.systems.fuel;
            assert!(!fuel.dumping, "{} dumps on", jet.spec.id);
            assert!(
                fuel.feed_kg(&jet.spec.systems.fuel) > 300.0,
                "{}",
                jet.spec.id
            );
        }
    }

    #[test]
    fn a_hole_empties_the_wing_that_was_hit_and_pulls_to_the_other_side() {
        for spec in test_jets() {
            let id = spec.id.clone();
            let mut jet = Bench::full(spec);
            jet.set(jet.spec.mass.max_internal_fuel_kg);
            let tanks = &jet.spec.systems.fuel.tanks;
            let of = |right: bool| {
                tanks
                    .iter()
                    .position(|t| t.at_m.1.abs() > WING_TANK_M && (t.at_m.1 > 0.0) == right)
            };
            let (Some(left), Some(right)) = (of(false), of(true)) else {
                panic!("{id} has no wing tanks");
            };
            jet.state.systems.fuel.hole(left, 4.0);
            // Nobody else may drink from the wings meanwhile.
            jet.inputs.panel.set(Switch::FuelTransfer, TRANSFER_STOP);
            jet.state.systems.fuel.set_leak(4.0);
            jet.run(60.0);
            let fuel = &jet.state.systems.fuel;
            assert!(fuel.tanks()[left] < fuel.tanks()[right] - 200.0, "{id}");
            let (_, shift) = fuel.shift_m(&jet.spec.systems.fuel, 15_000.0);
            assert!(shift > 0.0, "{id} leans the wrong way");
        }
    }

    #[test]
    fn an_engine_drinks_from_the_others_tank_only_with_pumps() {
        for spec in test_jets().into_iter().filter(|s| s.engine.count == 2) {
            let mut jet = Bench::full(spec);
            let fuel = &jet.spec.systems.fuel;
            let f = &mut jet.state.systems.fuel;
            f.tanks = [0.0; MAX_TANKS];
            let right = fuel
                .tanks
                .iter()
                .position(|t| t.feeds == [1])
                .expect("feed tank");
            f.tanks[right] = 100.0;
            f.pumps = true;
            assert_eq!(f.supply(fuel).reaches, [true, true]);
            f.pumps = false;
            assert_eq!(f.supply(fuel).reaches, [false, true]);
            assert!(!f.supply(fuel).pumped);
            f.low_enough = false;
            assert_eq!(f.supply(fuel).reaches, [false, false]);
        }
    }

    #[test]
    fn the_gauge_shows_what_its_knob_asks_for() {
        for spec in test_jets() {
            let id = spec.id.clone();
            let mut jet = Bench::full(spec);
            jet.run(0.1);
            let show = |at: u8| {
                let mut p = Panel::default();
                p.set(Switch::FuelGauge, at);
                (jet.state.systems.fuel).gauge_kg(&jet.spec.systems.fuel, &p)
            };
            let inside = jet.spec.mass.max_internal_fuel_kg;
            assert!((show(0) - inside).abs() < 1.0, "{id}");
            assert_eq!(show(GAUGE_TEST), GAUGE_TEST_KG);
            assert!(show(GAUGE_FEED) <= show(0));
            assert_eq!(show(GAUGE_EXTERNAL), jet.outside());
        }
    }

    #[test]
    fn a_dropped_tank_takes_its_fuel_along() {
        for spec in test_jets() {
            let mut jet = Bench::full(spec);
            jet.run(0.1);
            let (outside, sum) = (jet.outside(), jet.sum());
            let lost = (jet.state.systems.fuel).fit(&jet.spec.systems.fuel, [false; MAX_EXTERNAL]);
            assert!((lost - outside).abs() < 1e-9);
            assert!((jet.sum() + lost - sum).abs() < 1e-9);
        }
    }
}
