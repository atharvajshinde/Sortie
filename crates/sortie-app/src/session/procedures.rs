//! What to do when something is wrong, and at each part of a flight: the card
//! on the screen and the page of the checklist.

use sortie_sim::systems::spec::{Bus, Device};
use sortie_sim::systems::{Handling, Part, Switch};

use super::FlightSession;
use crate::cockpit::{Role, Task};

/// Seconds that a card stays which only tells what to know.
const TOLD_S: f64 = 15.0;
/// Cabin height that a pilot bears without oxygen, m.
const LOW_CABIN_M: f64 = 3_100.0;
/// Below this height outside air may cool the jet, m.
const RAM_AIR_M: f64 = 7_600.0;
/// Position of the air source for air from outside.
const RAM_AIR: u8 = 3;
/// An engine worse off than this stays off after a fire.
const WRECKED: f64 = 0.35;
/// Closer to a field than this, low and slow, the landing is due.
const LANDING_M: f64 = 12_000.0;
const LANDING_AGL_M: f64 = 1_000.0;
const LANDING_MPS: f64 = 150.0;

/// A list for one trouble, or for one part of the flight. The first ones are
/// the most urgent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Procedure {
    Fire(usize),
    Oxygen,
    Controls,
    Hydraulics,
    Electrics,
    OilGone(usize),
    FuelLeak,
    EngineControl,
    Cooling,
    WheelsStuck,
    BrakeGone,
    HooksStuck,
    Taxi,
    TakeOff,
    Descent,
    Landing,
    Shutdown,
}

impl Procedure {
    /// Heading of its page.
    pub fn title(self) -> &'static str {
        match self {
            Self::Fire(_) => "ENGINE FIRE",
            Self::Oxygen => "NO OXYGEN",
            Self::Controls => "FLIGHT CONTROLS",
            Self::Hydraulics => "HYDRAULICS LOST",
            Self::Electrics => "GENERATOR LOST",
            Self::OilGone(_) => "OIL PRESSURE",
            Self::FuelLeak => "FUEL LEAK",
            Self::EngineControl => "ENGINE ON BACKUP",
            Self::Cooling => "AIR CONDITIONING",
            Self::WheelsStuck => "GEAR DRIVE",
            Self::BrakeGone => "BRAKE FAILED",
            Self::HooksStuck => "STORES HUNG",
            Self::Taxi => "BEFORE TAXI",
            Self::TakeOff => "BEFORE TAKE-OFF",
            Self::Descent => "DESCENT",
            Self::Landing => "LANDING",
            Self::Shutdown => "SHUTDOWN",
        }
    }

    /// Whether something is wrong, not only the next part of the flight.
    pub fn is_emergency(self) -> bool {
        !matches!(
            self,
            Self::Taxi | Self::TakeOff | Self::Descent | Self::Landing | Self::Shutdown
        )
    }
}

/// What a step does when the pilot lets the key do it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Act {
    /// Puts a switch there.
    Set(Switch, u8),
    /// Lowers the wheels.
    Gear,
    /// Only the pilot can: with stick, throttle or sense.
    Fly,
}

/// One line of a procedure.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Step {
    pub title: &'static str,
    pub hint: &'static str,
    pub act: Act,
    pub done: bool,
}

impl Step {
    /// The control for it.
    pub fn role(&self) -> Option<Role> {
        match self.act {
            Act::Set(s, _) => Some(Role::Panel(s)),
            Act::Gear => Some(Role::Gear),
            Act::Fly => None,
        }
    }
}

fn fly(title: &'static str, hint: &'static str, done: bool) -> Step {
    Step {
        title,
        hint,
        act: Act::Fly,
        done,
    }
}

impl FlightSession {
    fn set(&self, (s, to): (Switch, u8), title: &'static str, hint: &'static str) -> Option<Step> {
        self.cockpit.has_switch(s).then(|| Step {
            title,
            hint,
            act: Act::Set(s, to),
            done: self.inputs.panel.at(s) == to,
        })
    }

    /// The list that matters most now.
    pub(super) fn procedure(&self) -> Option<Procedure> {
        let me = self.world.player();
        if !me.is_manned() {
            return None;
        }
        let jet = &me.state;
        let (s, f) = (&jet.systems, &jet.systems.faults);
        let spec = &self.world.airframe.spec.systems;
        let flies = !jet.gear.weight_on_wheels;
        let two = spec.engines() == 2;
        if me.damage.on_fire {
            let right = two && jet.engine_on(1).health < jet.engine_on(0).health;
            return Some(Procedure::Fire(usize::from(right)));
        }
        if !flies {
            return self.on_the_ground();
        }
        let dry = (0..spec.engines()).find(|&i| f.is_dry(i) && jet.engine_on(i).running);
        let pump = (0..spec.hydraulics.systems.len()).any(|i| f.has(Part::Pump(i as u8)));
        let generator = f.has(Part::Generator(0)) || f.has(Part::Generator(1));
        let tripped = s.electrics.tripped.contains(&true);
        let motors = f.has(Part::Motors(0)) || f.has(Part::Motors(1));
        let hooks = f.has(Part::Hooks(0)) || f.has(Part::Hooks(1));
        let brakes = f.has(Part::Brake(0)) || f.has(Part::Brake(1));
        let runs = jet.engines().iter().any(|e| e.running);
        [
            (!s.air.supplied || s.air.hypoxia > 0.0, Procedure::Oxygen),
            (
                s.flight.fault || f.channels_gone() > 0 || motors,
                Procedure::Controls,
            ),
            (pump || (runs && s.pressure < 0.3), Procedure::Hydraulics),
            (
                generator || tripped || !s.electrics.live(Bus::Main),
                Procedure::Electrics,
            ),
            (dry.is_some(), Procedure::OilGone(dry.unwrap_or(0))),
            (me.damage.fuel_leak_kg_s > 0.0, Procedure::FuelLeak),
            (
                !s.electrics.powers(Device::EngineControl),
                Procedure::EngineControl,
            ),
            (f.has(Part::Cooling) || s.air.hot, Procedure::Cooling),
            (f.has(Part::Gear), Procedure::WheelsStuck),
            (brakes, Procedure::BrakeGone),
            (hooks, Procedure::HooksStuck),
        ]
        .into_iter()
        .find(|p| p.0)
        .map(|p| p.1)
        .or_else(|| self.near_a_field())
    }

    /// An engine has stopped in flight that may run again.
    pub(super) fn may_relight(&self) -> bool {
        let me = self.world.player();
        let (jet, s) = (&me.state, &me.state.systems);
        let out = |i: usize| {
            let e = jet.engine_on(i);
            !e.running && e.health > WRECKED && !s.faults.is_dry(i)
        };
        !jet.gear.weight_on_wheels
            && !me.damage.on_fire
            && !s.care.bottle_used
            && (0..jet.banks().1).any(out)
    }

    fn on_the_ground(&self) -> Option<Procedure> {
        let jet = &self.world.player().state;
        let stands = jet.vel_ned_mps.length() < 0.5 && self.inputs.throttle < 0.05;
        // Until the engines run, the start has its own list.
        let ready = jet.all_engines_run() && matches!(self.due(), None | Some(Task::ParkingBrake));
        if self.has_flown {
            (stands && self.inputs.panel.on(Switch::Battery)).then_some(Procedure::Shutdown)
        } else if !ready {
            None
        } else if self.inputs.panel.on(Switch::ParkingBrake) {
            Some(Procedure::Taxi)
        } else {
            Some(Procedure::TakeOff)
        }
    }

    fn near_a_field(&self) -> Option<Procedure> {
        let jet = &self.world.player().state;
        let at = jet.pos_ned_m;
        let far = (self.world.nav.stations.iter())
            .map(|s| (s.at_m[0] - at.x).hypot(s.at_m[1] - at.y))
            .fold(f64::INFINITY, f64::min);
        let sinks = jet.climb_rate_mps() < -1.5;
        if far < LANDING_M && jet.agl_m < LANDING_AGL_M && jet.tas_mps < LANDING_MPS && sinks {
            Some(Procedure::Landing)
        } else {
            let comes = far < 4.0 * LANDING_M && sinks && jet.agl_m < 3.0 * LANDING_AGL_M;
            comes.then_some(Procedure::Descent)
        }
    }

    /// What to do, in order.
    pub(super) fn steps_of(&self, p: Procedure) -> Vec<Step> {
        let me = self.world.player();
        let jet = &me.state;
        let (s, panel) = (&jet.systems, &self.inputs.panel);
        let spec = &self.world.airframe.spec.systems;
        let two = spec.engines() == 2;
        let away = fly("Fly home", "Land on the nearest runway.", false);
        match p {
            Procedure::Fire(side) => {
                let bottle = s.care.bottle_used;
                let hint = if two {
                    "The fire dies without fuel. The other engine takes you home."
                } else {
                    "The fire dies without fuel. The jet glides now: land or eject."
                };
                let cut = self.set((Switch::fuel(side), 0), "Cut its fuel", hint);
                let blow = self
                    .set(
                        (Switch::FireExtinguisher, 1),
                        "Fire extinguisher",
                        "It smothers the fire once the fuel is cut.",
                    )
                    .map(|b| Step {
                        done: b.done || bottle,
                        ..b
                    });
                let hurry = "Hydraulic lines beside the fire last ten seconds.";
                let wait = fly("Wait until it is out", hurry, false);
                [cut, blow, Some(wait)].into_iter().flatten().collect()
            }
            Procedure::Oxygen => {
                let bottle = self.set(
                    (Switch::OxygenEmergency, 0),
                    "Emergency oxygen",
                    "The small bottle lasts some minutes.",
                );
                let low = s.air.cabin_altitude_m() < LOW_CABIN_M;
                let hint = "Below 3,000 m you need no mask.";
                [bottle, Some(fly("Descend", hint, low))]
                    .into_iter()
                    .flatten()
                    .collect()
            }
            Procedure::Controls => {
                let mut steps = Vec::new();
                if s.flight.fault && s.faults.channels_gone() == 0 {
                    steps.extend(self.set(
                        (Switch::ControlReset, 1),
                        "Reset the flight computer",
                        "It takes its channels back once they have power.",
                    ));
                }
                let hint = "No autopilot. The jet answers slower with each channel that goes.";
                steps.extend([fly("Fly gently", hint, true), away]);
                steps
            }
            Procedure::Hydraulics => {
                let pumps = spec.hydraulics.systems.iter().any(|h| h.emergency_pump);
                let on = "The emergency unit drives a pump of its own.";
                let start = [Switch::EmergencyPowerOn, Switch::EmergencyGenerator]
                    .into_iter()
                    .filter(|_| pumps && s.pressure < 0.3)
                    .find_map(|w| self.set((w, 1), "Emergency power on", on));
                let mut steps: Vec<Step> = start.into_iter().collect();
                let slow = "Surfaces move slowly. Brakes hold for a few uses.";
                steps.push(fly("Keep below 450 km/h", slow, jet.tas_mps < 125.0));
                steps.extend(self.wheels_down());
                steps.push(away);
                steps
            }
            Procedure::Electrics => {
                let mut steps = Vec::new();
                if let Some(side) = s.electrics.tripped.iter().position(|t| *t) {
                    let reset = self.set(
                        (Switch::ElectricReset, 1),
                        "Reset the generator",
                        "It was thrown off the bus.",
                    );
                    let off = Switch::generator(side);
                    steps.extend(reset.or_else(|| {
                        let hint = "Off takes it back; then switch it on again.";
                        self.set((off, 0), "Generator off and on", hint)
                    }));
                } else if let Some(side) = (0..spec.engines()).find(|&i| {
                    !panel.on(Switch::generator(i)) && !s.faults.has(Part::Generator(i as u8))
                }) {
                    let hint = "It feeds the screens, the radar and the weapons.";
                    steps.extend(self.set((Switch::generator(side), 1), "Generator on", hint));
                }
                let hint = if s.electrics.live(Bus::Main) {
                    "The other source carries everything for now."
                } else {
                    "Radar and stores are off. The rest lives on emergency power."
                };
                steps.extend([fly("Know what is left", hint, true), away]);
                steps
            }
            Procedure::OilGone(side) => {
                let hint = "It runs for about a minute without oil, then it breaks.";
                let mut steps = Vec::new();
                if two {
                    steps.extend(self.set((Switch::fuel(side), 0), "Stop that engine", hint));
                } else {
                    let idle = "Without oil it lasts about a minute. Gain height for a glide.";
                    steps.push(fly("Climb towards a runway", idle, false));
                }
                steps.push(away);
                steps
            }
            Procedure::FuelLeak => {
                let hint = "Only the tank that was hit runs dry. Watch the fuel page.";
                vec![fly("Watch the tanks", hint, true), away]
            }
            Procedure::EngineControl => {
                let hint = "No afterburner. A quick throttle at high angles stalls the engine.";
                vec![fly("Move the throttle slowly", hint, true), away]
            }
            Procedure::Cooling => {
                let low = jet.altitude_m() < RAM_AIR_M;
                let down = "The cabin loses its pressure, and screens and radar grow hot.";
                let ram = "Air from outside cools them.";
                let source = self.set((Switch::AirSource, RAM_AIR), "Air source to RAM", ram);
                [Some(fly("Descend below 7,600 m", down, low)), source]
                    .into_iter()
                    .flatten()
                    .chain([away])
                    .collect()
            }
            Procedure::WheelsStuck => {
                let mut steps = self.wheels_down();
                let hint = "They do not come up again. Slow down before you lower them.";
                steps.insert(0, fly("Land soon", hint, true));
                steps
            }
            Procedure::BrakeGone => {
                let hint = "The jet pulls to the good side. Use the airbrake and little pedal.";
                vec![fly(
                    "Land on a long runway",
                    hint,
                    jet.gear.weight_on_wheels,
                )]
            }
            Procedure::HooksStuck => {
                let clears = "The emergency jettison opens every hook.";
                let clear = self.set(
                    (Switch::JettisonEmergency, 1),
                    "Jettison, or keep them",
                    clears,
                );
                clear
                    .map(|c| Step { act: Act::Fly, ..c })
                    .into_iter()
                    .collect()
            }
            Procedure::Taxi => {
                let moves = "Keep the stick still while the surfaces move.";
                let test = self.set((Switch::ControlTest, 1), "Test the flight controls", moves);
                let test = test.map(|t| Step {
                    done: s.flight.tested,
                    ..t
                });
                let knows = "It knows now where the jet stands.";
                let nav = self.set((Switch::InertialMode, 0), "Navigation to NAV", knows);
                let seen = "The ground crew must see you.";
                let light = self.set((Switch::LandingLight, 1), "Taxi light on", seen);
                let light = light.map(|l| Step {
                    done: panel.at(Switch::LandingLight) != 0,
                    ..l
                });
                [test, nav, light].into_iter().flatten().collect()
            }
            Procedure::TakeOff => {
                let trim = self.set(
                    (Switch::TrimTakeoff, 1),
                    "Take-off trim",
                    "It lifts the nose by itself at the right speed.",
                );
                let trim = trim.map(|t| Step {
                    done: s.flight.takeoff_trim,
                    ..t
                });
                let skid = "Wheels must not lock if you have to stop.";
                let warm = "Speed and height need warm probes.";
                let light = "To be seen.";
                [
                    trim,
                    self.set((Switch::AntiSkid, 0), "Anti-skid on", skid),
                    self.set((Switch::ProbeHeat, 0), "Probe heat on", warm),
                    self.set((Switch::LandingLight, 2), "Landing light on", light),
                ]
                .into_iter()
                .flatten()
                .collect()
            }
            Procedure::Descent => {
                let warm = "Damp air fogs cold glass.";
                let set = "It warns below the height that you set.";
                [
                    self.set((Switch::RadarAltimeter, 0), "Radar altimeter on", set),
                    self.set((Switch::ProbeHeat, 0), "Probe heat on", warm),
                    self.set(
                        (Switch::AntiSkid, 0),
                        "Anti-skid on",
                        "Wheels must not lock.",
                    ),
                ]
                .into_iter()
                .flatten()
                .collect()
            }
            Procedure::Landing => {
                let mut steps = self.wheels_down();
                let light = self.set((Switch::LandingLight, 2), "Landing light on", "To be seen.");
                steps.extend(light);
                steps
            }
            Procedure::Shutdown => {
                let mut steps: Vec<Step> = [self.set(
                    (Switch::ParkingBrake, 1),
                    "Parking brake on",
                    "The jet must not roll.",
                )]
                .into_iter()
                .flatten()
                .collect();
                for side in 0..spec.engines() {
                    let title = ["Fuel off", "Right engine, fuel off"][side];
                    let hint = "The engine runs down.";
                    steps.extend(self.set((Switch::fuel(side), 0), title, hint));
                }
                let last = "Everything goes dark.";
                steps.extend(self.set((Switch::Battery, 0), "Battery off", last));
                steps
            }
        }
    }

    /// Lever, and the release where the lever alone does not do it.
    fn wheels_down(&self) -> Vec<Step> {
        let jet = &self.world.player().state;
        let slow = jet.tas_mps < 1.2 * LANDING_MPS;
        let hint = if slow {
            "Three green lamps show that they are locked."
        } else {
            "First slow down: fast air breaks them."
        };
        let mut steps = vec![Step {
            title: "Wheels down",
            hint,
            act: if slow { Act::Gear } else { Act::Fly },
            done: self.inputs.gear_down,
        }];
        if jet.systems.hydraulics.needs_release {
            let hint = "Without pressure this button lets them fall.";
            steps.extend(self.set((Switch::GearRelease, 1), "Alternate gear release", hint));
        }
        steps
    }

    /// Notes when a list becomes the one that matters.
    pub(super) fn step_procedure(&mut self, dt_s: f64) {
        // A bump of the wheels is no flight.
        self.has_flown |= self.world.player().state.agl_m > 15.0;
        // Dark, it is a jet for the next flight.
        self.has_flown &= self.inputs.panel.on(Switch::Battery)
            || !self.world.player().state.gear.weight_on_wheels;
        let now = self.procedure();
        self.trouble = match (now, self.trouble) {
            (Some(p), Some((was, age_s))) if p == was => Some((p, age_s + dt_s)),
            (Some(p), _) => Some((p, 0.0)),
            (None, _) => None,
        };
    }

    /// The step that the card shows, with its number and how many there are.
    /// With the helper at work the pilot sees cards only when something is
    /// wrong, or for switches that the helper has handed over.
    pub(super) fn due_step(&self) -> Option<(Procedure, Step, usize, usize)> {
        let (p, age_s) = self.trouble?;
        let mut steps = self.steps_of(p);
        if !p.is_emergency() && self.handling == Handling::Assisted {
            steps.retain(|step| matches!(step.act, Act::Set(s, _) if self.own.hold(s)));
        }
        let open = steps.iter().position(|s| !s.done && s.act != Act::Fly);
        let told = || {
            let first = steps.iter().position(|s| !s.done).unwrap_or(0);
            (age_s < TOLD_S && p.is_emergency()).then_some(first)
        };
        let i = open.or_else(told)?;
        Some((p, *steps.get(i)?, i + 1, steps.len()))
    }

    /// Does what the card asks for. False if only the pilot can.
    pub(super) fn do_step(&mut self) -> bool {
        let Some((_, step, ..)) = self.due_step() else {
            return false;
        };
        if step.done {
            return false;
        }
        let mut p = self.places();
        match step.act {
            Act::Set(s, to) => p.panel.set(s, to),
            Act::Gear => p.gear_down = true,
            Act::Fly => return false,
        }
        if let Act::Set(s, _) = step.act {
            // The helper would put it back.
            self.helper.touch(s);
        }
        if let Some(role) = step.role() {
            self.cockpit.key_moved(role);
        }
        self.put(&p);
        self.hint = true;
        true
    }
}

#[cfg(test)]
mod tests {
    use sortie_audio::radio::{Topic, Voice};
    use sortie_render::avionics::WarningLamps;
    use sortie_sim::damage::break_part;
    use sortie_sim::stores::StoreKind;
    use sortie_terrain::Terrain;

    use super::super::panel::part_name;
    use crate::start_place::StartPlace;

    use super::super::sensors::tests::{click, flying, step};
    use super::*;

    /// Does `check` with every part of every jet, each time with the jet as it
    /// was before. The jets go side by side.
    fn with_each_part(check: impl Fn(&str, Part, &mut FlightSession, &Terrain) + Sync) {
        std::thread::scope(|scope| {
            for jet in crate::jets::JETS {
                let check = &check;
                scope.spawn(move || {
                    let (terrain, mut s) = flying(jet);
                    step(&mut s, &terrain, 5);
                    let parts = Part::all(&s.world.airframe.spec.systems);
                    assert!(parts.len() > 20, "{jet}: {parts:?}");
                    let me = s.world.player();
                    let (state, damage, inputs) = (me.state, me.damage, s.inputs);
                    for part in parts {
                        let me = s.world.player_mut();
                        (me.state, me.damage) = (state, damage);
                        (s.inputs, s.trouble) = (inputs, None);
                        check(jet, part, &mut s, &terrain);
                    }
                });
            }
        });
    }

    fn breaks(s: &mut FlightSession, part: Part) {
        let me = s.world.player_mut();
        break_part(part, &mut me.state, &mut me.damage);
    }

    /// Whether a lamp or a dark screen tells of it.
    fn shows(s: &FlightSession, part: Part) -> bool {
        let r = s.systems_readout();
        let me = s.world.player();
        match part {
            Part::Oxygen => !me.state.systems.air.supplied,
            Part::Device(Device::EngineControl) => r.engine_backup,
            Part::Device(Device::Warnings) => !s.panel_power().lamps,
            Part::Device(Device::FlightControls | Device::Actuators) => {
                me.state.systems.flight.fault
            }
            // The caution lamp and the list alone.
            Part::Tank(_) => true,
            _ => s.part_lamps() != WarningLamps::default(),
        }
    }

    #[test]
    fn each_part_of_each_jet_calls_the_pilot_when_it_breaks() {
        with_each_part(|jet, part, s, terrain| {
            let before = s.fault_bits();
            s.cockpit.caution(before);
            click(s, Role::CautionReset);
            assert!(!s.cockpit.caution(before), "{jet}: pressed");

            breaks(s, part);
            step(s, terrain, 5);
            let now = s.fault_bits();
            assert!(s.cockpit.caution(now), "{jet}: no caution for {part:?}");
            let line = part_name(part, &s.world.airframe.spec.systems);
            assert!(s.faults().contains(&line), "{jet}: no line for {part:?}");
            assert!(shows(s, part), "{jet}: nothing shows {part:?}");

            // Pressed, the lamp goes out, and nothing is mended by it.
            click(s, Role::CautionReset);
            assert!(!s.cockpit.caution(now), "{jet}: {part:?} pressed");
            assert!(s.world.player().state.systems.faults.has(part));
        });
    }

    #[test]
    fn a_healthy_jet_has_no_card_and_a_fire_has_one() {
        for jet in crate::jets::JETS {
            let (terrain, mut s) = flying(jet);
            step(&mut s, &terrain, 60);
            let wrong = s.trouble.filter(|t| t.0.is_emergency());
            assert_eq!(wrong, None, "{jet}");
            assert_eq!(s.fault_bits(), 0, "{jet}: {:?}", s.faults());

            s.world.player_mut().damage.on_fire = true;
            step(&mut s, &terrain, 2);
            let card = s.due_task().expect("a card");
            assert!(card.urgent, "{jet}: {card:?}");
            assert!(s.do_step(), "{jet}: cuts the fuel");
            for _ in 0..1_200 {
                step(&mut s, &terrain, 1);
                s.do_step();
                if !s.world.player().damage.on_fire {
                    break;
                }
            }
            assert!(!s.world.player().damage.on_fire, "{jet}: put out");
        }
    }

    /// Every list of every jet names controls that the jet has, and the key
    /// brings a list with controls to its end.
    #[test]
    fn the_key_works_through_every_list() {
        with_each_part(|jet, part, s, terrain| {
            breaks(s, part);
            step(s, terrain, 60);
            // What needs nothing done has no list.
            let Some((p, _)) = s.trouble.filter(|t| t.0.is_emergency()) else {
                return;
            };
            assert!(!s.steps_of(p).is_empty(), "{jet}: {p:?} is empty");
            for step in s.steps_of(p) {
                let there = step.role().is_none_or(|r| s.cockpit.has(r));
                assert!(there, "{jet}: {p:?} {step:?}");
            }
            let mut asks = 0;
            while s.do_step() && asks < 12 {
                asks += 1;
                step(s, terrain, 5);
            }
            assert!(asks < 12, "{jet}: {p:?} never ends: {:?}", s.due_step());
        });
    }

    /// With nobody helping, the key alone takes a jet from cold to the lists
    /// before taxi and take-off, and each comes to an end.
    #[test]
    fn the_lists_follow_the_flight() {
        for jet in crate::jets::JETS {
            let (terrain, mut s) = flying(jet);
            s.start_free_flight(StartPlace::Runway, &terrain);
            s.handling = Handling::Full;
            let list = |s: &FlightSession| s.trouble.map(|t| t.0);
            let finish = |s: &mut FlightSession| {
                let mut asks = 0;
                while s.do_step() && asks < 200 {
                    asks += 1;
                    step(s, &terrain, 10);
                }
                assert!(asks < 200, "{jet}: {:?} never ends", s.due_step());
            };
            s.inputs.throttle = 0.0;
            s.inputs.panel.turn(Switch::ParkingBrake, true);
            step(&mut s, &terrain, 5);
            assert_eq!(list(&s), Some(Procedure::Taxi), "{jet}: {:?}", s.due());
            finish(&mut s);
            s.inputs.panel.turn(Switch::ParkingBrake, false);
            step(&mut s, &terrain, 5);
            assert_eq!(list(&s), Some(Procedure::TakeOff), "{jet}");
            finish(&mut s);
            assert_eq!(s.inputs.panel.at(Switch::LandingLight), 2, "{jet}");

            // Back from a flight.
            s.has_flown = true;
            step(&mut s, &terrain, 60);
            assert_eq!(list(&s), Some(Procedure::Shutdown), "{jet}");
            finish(&mut s);
            step(&mut s, &terrain, 1_200);
            let jet_now = &s.world.player().state;
            assert!(jet_now.engines().iter().all(|e| !e.running), "{jet}");
            assert!(!s.inputs.panel.on(Switch::Battery), "{jet}");
        }
    }

    #[test]
    fn a_broken_hook_holds_its_side_until_the_emergency_jettison() {
        for jet in crate::jets::JETS {
            let (terrain, mut s) = flying(jet);
            if !s.armed() || !s.world.player_mut().equip_loadout(3) {
                continue;
            }
            breaks(&mut s, Part::Hooks(0));
            step(&mut s, &terrain, 2);
            let slots = s.stores().slots();
            assert!(slots.iter().any(|x| x.loaded), "{jet}");
            for x in slots.iter().filter(|x| x.loaded) {
                assert_eq!(x.hung, x.pos_body_m.y <= 0.0, "{jet}: {x:?}");
            }
            for _ in 0..600 {
                s.inputs.panel.set(Switch::JettisonEmergency, 1);
                step(&mut s, &terrain, 1);
            }
            let left = s.stores().slots().iter().filter(|x| x.loaded);
            let left: Vec<_> = left.map(|x| x.kind).collect();
            let bombs = left.contains(&StoreKind::Mk82);
            assert!(!bombs, "{jet}: {left:?}");
        }
    }
    #[test]
    fn the_voice_names_what_is_wrong() {
        for jet in ["f16c", "f15c", "f35a"] {
            let (terrain, mut s) = flying(jet);
            s.handling = Handling::Full;
            let fly = |s: &mut FlightSession| {
                for _ in 0..5 {
                    s.step_sim(&terrain, 1.0 / 60.0, None);
                }
                s.jet_says()
            };
            let well = fly(&mut s);
            assert!(
                well.speaks && well.dangers.is_empty() && well.faults == 0,
                "{jet}"
            );
            s.world.player_mut().damage.on_fire = true;
            let burns = fly(&mut s);
            let twin = jet == "f15c";
            assert_eq!(burns.dangers.contains(&Topic::Fire), !twin, "{jet}");
            s.world.player_mut().damage.on_fire = false;
            breaks(&mut s, Part::Cooling);
            assert!(fly(&mut s).faults != 0, "{jet}");
            if s.cockpit.has_switch(Switch::VoiceWarning) {
                s.inputs.panel.set(Switch::VoiceWarning, 1);
                assert!(!fly(&mut s).speaks, "{jet}");
            }
            assert_eq!(s.radio_loudness(Voice::Jet), 1.0);
            s.inputs.panel.set(Switch::WarningVolume, 0);
            assert_eq!(s.radio_loudness(Voice::Jet), 0.0);
        }
    }

    /// The whole cockpit works in an online game: the server hears of the
    /// switches, and what breaks there calls the pilot here.
    #[test]
    fn a_server_runs_the_same_cockpit() {
        use std::net::{Ipv4Addr, SocketAddr};
        use std::path::Path;

        use sortie_net::client::{Client, Phase};
        use sortie_net::fleet::Fleet;
        use sortie_net::protocol::{MapInfo, Mode, Start};
        use sortie_net::server::{Server, ServerConfig};
        use sortie_net::transport::Udp;

        let data = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let fleet = || Fleet::load(&data).expect("jets");
        let socket = || Udp::bind(SocketAddr::from((Ipv4Addr::LOCALHOST, 0))).expect("socket");
        let net = socket();
        let at = net.local_addr().expect("address");
        let config = ServerConfig {
            name: "Test".to_owned(),
            map: MapInfo {
                theatre: "sierra".to_owned(),
                sky: "noon".to_owned(),
                weather: Default::default(),
                mode: Mode::Teams,
                score_limit: 0,
                seed: 9,
                wind: Default::default(),
                start: Start::Air,
            },
            places: 2,
            bots: 0,
            content: 7,
            arena: (0.0, 0.0),
            bytes_per_s: 40_000.0,
            pavements: Vec::new(),
            cover: None,
            clouds: Default::default(),
            ships: Vec::new(),
        };
        let (terrain, mut s) = flying("f15c");
        let ground = Terrain::load(&data.join("terrain/sierra")).expect("map");
        let ground = Box::new(move |x: f64, z: f64| ground.height_at(x, z));
        let mut server = Server::new(config, fleet(), ground, net);
        let mut client = Client::join(socket(), at, "P", 7, 0.0);
        s.start_online(&terrain);
        s.handling = Handling::Full;
        let mut now_s = 0.0;
        let mut run = |s: &mut FlightSession, server: &mut Server<Udp>, seconds: f64| {
            for _ in 0..(seconds * 60.0) as usize {
                for _ in 0..2 {
                    now_s += 1.0 / 120.0;
                    server.step(now_s);
                }
                client.poll(now_s);
                if matches!(client.phase(), Phase::Loading(_)) {
                    client.loaded(&mut s.world, fleet(), now_s);
                }
                if *client.phase() == Phase::Playing {
                    s.step_sim(&terrain, 1.0 / 60.0, Some(&mut client));
                }
            }
            assert_eq!(*client.phase(), Phase::Playing);
        };
        run(&mut s, &mut server, 4.0);
        for role in [Switch::Generator, Switch::Generator2].map(Role::Panel) {
            click(&mut s, role);
        }
        run(&mut s, &mut server, 1.0);
        let theirs = server.world().aircraft.iter().find(|a| a.callsign == "P");
        let theirs = theirs.expect("the player's jet");
        assert!(!theirs.last_inputs.panel.on(Switch::Generator));
        assert!(!theirs.state.systems.electrics.powers(Device::Radar));
        assert!(!s.powers(Device::Radar));
        assert_eq!(s.trouble.map(|t| t.0), Some(Procedure::Electrics));
        // The key works through the list, and the server follows.
        for _ in 0..6 {
            s.do_step();
            run(&mut s, &mut server, 0.5);
        }
        assert!(s.powers(Device::Radar));

        let hit = server.world_mut().aircraft.iter_mut();
        let hit = hit.into_iter().find(|a| a.callsign == "P").expect("there");
        break_part(Part::Oil(1), &mut hit.state, &mut hit.damage);
        run(&mut s, &mut server, 0.5);
        assert!(s.faults().contains(&"R OIL PRESS".to_owned()));
        assert_eq!(s.trouble.map(|t| t.0), Some(Procedure::OilGone(1)));
    }
}
