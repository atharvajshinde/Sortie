//! The flight's side of the cockpit: what its switches read and set, the
//! checklist, and the free pointer.

use sortie_audio::radio::{Topic, Voice};
use sortie_core::ramp::LandingLight;
use sortie_input::{ActionFrame, ButtonAction};
use sortie_render::aircraft::{CabinLights, JetLamps};
use sortie_render::avionics::{
    EngineReadout, OxygenReadout, PageText, PanelPower, SystemsReadout, WarningLamps,
};
use sortie_render::cockpit_displays::wheels_missing;
use sortie_render::ui_overlay::ControlTag;
use sortie_sim::fbw::FbwMode;
use sortie_sim::stores::StoreKind;
use sortie_sim::systems::spec::{Consumer, Device, PowerSource, StartMachine, SystemsSpec};
use sortie_sim::systems::{
    BATTERY_S, Handling, LINES, Lateral, Page, Panel, Part, Power, Radios, Rules, Source, Speaker,
    Switch, Vertical, wanted,
};

use super::FlightSession;
use super::procedures::Procedure;
use crate::cockpit::{Astray, Places, Push, Role, Task};
use crate::radio::JetSays;

/// Seconds between two steps of the automatic start.
const AUTO_STEP_S: f64 = 0.8;
/// Seconds a short note stays beside the view.
pub(super) const NOTE_S: f64 = 2.0;
/// Flares of which the jet says that few are left.
const FEW_FLARES: u16 = 10;
/// The answer to every weapon key on a jet without weapons.
const UNARMED: &str = "THIS JET IS UNARMED";

/// Keys that turn something on and off, and the control that does the same.
const TOGGLES: [(ButtonAction, Role); 6] = [
    (ButtonAction::ToggleGear, Role::Gear),
    (ButtonAction::ToggleCanopy, Role::Canopy),
    (ButtonAction::ToggleHook, Role::Hook),
    (ButtonAction::ToggleFbw, Role::FlightLaw),
    (ButtonAction::ToggleMasterArm, Role::MasterArm),
    (
        ButtonAction::ParkingBrake,
        Role::Panel(Switch::ParkingBrake),
    ),
];

/// The line of the checklist that is due, for the card on the screen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DueTask {
    pub title: String,
    /// The control for it.
    pub role: Option<Role>,
    /// The key that does it, and what the card says of it.
    pub key: Option<(ButtonAction, &'static str)>,
    /// Something is wrong.
    pub urgent: bool,
    /// Its number, and how many there are.
    pub number: (usize, usize),
    pub hint: String,
    /// Which way to look for its control, if it is out of sight.
    pub look: Option<&'static str>,
    /// The control can be clicked from here.
    pub in_reach: bool,
}

/// How the lamp on the nose gear of a jet with these switches burns.
pub(super) fn nose_lamp(panel: &Panel) -> LandingLight {
    match panel.at(Switch::LightNose) {
        0 => panel.landing_light(),
        1 => LandingLight::Landing,
        _ => LandingLight::Off,
    }
}

/// How the other lamps of a jet with these switches burn.
pub(super) fn lamps_of(panel: &Panel) -> JetLamps {
    let all = panel.knob(Switch::LightMaster);
    let on = |s| if panel.on(s) { all } else { 0.0 };
    JetLamps {
        position: on(Switch::ExteriorLights),
        flashing: panel.on(Switch::LightFlash),
        strobe: panel.at(Switch::LightStrobe),
        strobe_level: all,
        formation: all * panel.knob(Switch::LightFormation),
        tail: on(Switch::LightTail),
        refuel: all * panel.knob(Switch::LightRefuel),
        identification: on(Switch::LightIdentification),
    }
}

/// What the pages call a broken part.
pub(super) fn part_name(part: Part, spec: &SystemsSpec) -> String {
    let two = spec.engines() == 2;
    let side = |s: u8, what: &str| match (two, s) {
        (false, _) => what.to_owned(),
        (_, 0) => format!("L {what}"),
        _ => format!("R {what}"),
    };
    let of = |s: u8, what: &str| format!("{} {what}", if s == 0 { "L" } else { "R" });
    let name = match part {
        Part::Generator(s) => return side(s, "GEN FAIL"),
        Part::Oil(s) => return side(s, "OIL PRESS"),
        Part::Pump(i) => {
            let named = spec.hydraulics.systems.get(usize::from(i));
            return format!("HYD {} EMPTY", named.map_or("", |s| s.id.as_str()));
        }
        Part::Tank(i) => {
            let tank = spec.fuel.tanks.get(usize::from(i));
            let id = tank.map_or(String::new(), |t| t.id.replace('_', " "));
            return format!("LEAK {}", id.to_uppercase());
        }
        Part::Channel(i) => return format!("FLCS CHANNEL {}", i + 1),
        Part::Motors(i) => return format!("ACTUATOR POWER {}", i + 1),
        Part::Hooks(s) => return of(s, "STORES HUNG"),
        Part::Brake(s) => return of(s, "BRAKE FAIL"),
        Part::StandbyGenerator => "STBY GEN FAIL",
        Part::EmergencyUnit => "EMER GEN FAIL",
        Part::Battery => "BATTERY FAIL",
        Part::Starter => "STARTER FAIL",
        Part::Oxygen => "OXYGEN SUPPLY",
        Part::Cooling => "AIR CONDITIONING",
        Part::Gear => "GEAR DRIVE",
        Part::Flaps => "FLAP DRIVE",
        Part::Device(d) => match d {
            Device::FlightControls => "FLIGHT COMPUTER",
            Device::Actuators => "ACTUATORS",
            Device::EngineControl => "ENGINE CONTROL",
            Device::FuelPumps => "FUEL PUMPS",
            Device::Radar => "RADAR FAIL",
            Device::Defence => "DEFENCE FAIL",
            Device::Displays => "SCREENS FAIL",
            Device::Hud => "HUD FAIL",
            Device::UpFront => "UP-FRONT FAIL",
            Device::MissionComputer => "MISSION COMPUTER",
            Device::Navigation => "NAVIGATION FAIL",
            Device::Beacons => "TACAN AND ILS",
            Device::Radios => "RADIOS FAIL",
            Device::Stores => "STORES COMPUTER",
            Device::CabinAir => "CABIN AIR VALVES",
            Device::Heaters => "HEATERS FAIL",
            Device::ExteriorLights => "OUTSIDE LIGHTS",
            Device::InteriorLights => "COCKPIT LIGHTS",
            Device::Warnings => "WARNING LAMPS",
            Device::StandbyInstruments => "STBY INSTRUMENTS",
            Device::TestRecorder => "RECORDER FAIL",
        },
    };
    name.to_owned()
}

impl FlightSession {
    /// Everything the controls of the cockpit set, as it is now.
    pub fn places(&self) -> Places {
        Places {
            panel: self.inputs.panel,
            cranking: self
                .world
                .player()
                .state
                .systems
                .starter
                .crank
                .map(|c| c.side),
            gear_down: self.inputs.gear_down,
            hook_down: self.inputs.tailhook_down,
            canopy_open: self.inputs.canopy_open,
            master_arm: self.master_arm,
            direct_law: self.inputs.fbw_mode == FbwMode::Direct,
            weapon: self.hud_mode,
            carries: [
                self.carries(StoreKind::Aim120c),
                self.carries(StoreKind::Mk82),
            ],
            flare: false,
            armed: self.armed(),
            astray: self.astray(),
        }
    }

    /// Switches that the pilot must see to. With the helper at work that is
    /// only one that the pilot has moved and that stops a start.
    fn astray(&self) -> Astray {
        let (panel, systems) = (&self.inputs.panel, &self.world.player().state.systems);
        let spec = &self.world.airframe.spec.systems;
        let wrong = |start: bool| {
            Switch::ALL.iter().find_map(|&s| {
                if s.stops_a_start() != start {
                    return None;
                }
                let to = wanted(s, panel, systems, spec)?;
                (to != panel.at(s) && self.cockpit.has_switch(s)).then_some((s, to))
            })
        };
        Astray {
            start: wrong(true),
            other: wrong(false).filter(|_| self.handling == Handling::Full),
        }
    }

    pub(super) fn put(&mut self, p: &Places) {
        self.inputs.panel = p.panel;
        self.inputs.gear_down = p.gear_down;
        self.inputs.tailhook_down = p.hook_down;
        self.inputs.canopy_open = p.canopy_open;
        self.inputs.fbw_mode = if p.direct_law {
            FbwMode::Direct
        } else {
            FbwMode::Normal
        };
        self.master_arm = p.master_arm;
        self.hud_mode = p.weapon;
        if p.flare {
            self.ask_flares();
        }
    }

    /// Does what keys and buttons ask of the switches.
    pub fn apply_switches(&mut self, actions: &ActionFrame) {
        let pressed = |b| actions.just_pressed(b);
        let mut p = self.places();
        for (key, role) in TOGGLES {
            if !pressed(key) {
                continue;
            }
            if !p.armed && role.is_weapon() {
                self.set_note(UNARMED, NOTE_S, false);
            } else if let Some(on) = role.is_on(&p) {
                role.switch(&mut p, !on);
                self.cockpit.key_moved(role);
            }
        }
        if pressed(ButtonAction::LandingLight) {
            p.panel.set_landing_light(p.panel.landing_light().next());
            self.cockpit.key_moved(Role::Panel(Switch::LandingLight));
        }
        if pressed(ButtonAction::Autopilot) {
            p.panel.turn(Switch::Autopilot, true);
            self.cockpit.key_moved(Role::Panel(Switch::Autopilot));
        }
        if pressed(ButtonAction::CycleWeapon) && p.armed {
            p.step_weapon(true);
            self.cockpit.key_moved(Role::Weapon);
        }
        let weapon_keys = [
            ButtonAction::CycleWeapon,
            ButtonAction::FireGun,
            ButtonAction::FireMissile,
            ButtonAction::DeployFlare,
        ];
        if !p.armed && weapon_keys.into_iter().any(pressed) {
            self.set_note(UNARMED, NOTE_S, false);
        } else if !p.armed && pressed(ButtonAction::CycleTarget) {
            self.set_note("THIS JET HAS NO RADAR", NOTE_S, false);
        }
        self.put(&p);
        if pressed(ButtonAction::ToggleAirbrake) {
            let out = self.inputs.airbrake > 0.5;
            self.inputs.airbrake = if out { 0.0 } else { 1.0 };
        }
        if pressed(ButtonAction::ToggleHelp) {
            self.show_help = !self.show_help;
        }
        if pressed(ButtonAction::AutoStart) && !self.do_step() {
            self.auto_start_s = match self.auto_start_s {
                Some(_) => None,
                None => Some(0.0),
            };
            let text = if self.auto_start_s.is_some() {
                "AUTOMATIC START"
            } else {
                "AUTOMATIC START OFF"
            };
            self.set_note(text, NOTE_S, false);
        }
    }

    /// The pointer belongs to the player, who works the panel with it.
    pub fn pointer_free(&self) -> bool {
        self.camera.mode.is_cockpit()
            && self.projector.is_none()
            && self.demo_pilot.is_none()
            && self.world.player().is_alive()
            && self.pointer_key.on() != self.wants_pointer()
    }

    /// A jet that is not running yet is started with the pointer.
    fn wants_pointer(&self) -> bool {
        let jet = &self.world.player().state;
        self.checklist || (jet.gear.weight_on_wheels && !jet.all_engines_run())
    }

    /// Follows the pointer key. Call before the view and the steering take
    /// the mouse.
    pub fn step_pointer(&mut self, actions: &ActionFrame, dt_s: f64) {
        let wanted = self.wants_pointer();
        if wanted != self.wanted_pointer {
            self.wanted_pointer = wanted;
            self.pointer_key = Default::default();
        }
        self.pointer_key.step(
            actions.just_pressed(ButtonAction::Pointer),
            actions.is_held(ButtonAction::Pointer),
            dt_s as f32,
        );
        let free = self.pointer_free();
        self.camera.keep_look(free);
        if !free {
            self.cockpit.let_go();
        }
    }

    /// Notes where the pointer is, as shares of the window.
    pub fn move_pointer(&mut self, at: [f32; 2]) {
        self.pointer_at = Some(at);
    }

    /// Works the control under the pointer.
    pub fn push_control(&mut self, push: Push) {
        let mut p = self.places();
        self.cockpit.push(push, &mut p);
        for (s, _) in p.panel.moved_since(&self.inputs.panel) {
            if !s.springs() {
                self.helper.touch(s);
            }
        }
        self.put(&p);
    }

    /// Looks for the control under the pointer. Call once the frame's scene
    /// is built.
    pub fn aim_pointer(&mut self) {
        let looks_round = self.camera.uses_mouse();
        let at = self
            .pointer_at
            .filter(|_| self.pointer_free() && !looks_round);
        self.cockpit.point(self.eye.as_ref(), at);
    }

    /// It sinks slowly towards the ground with the wheels up.
    fn wheels_missing(&self) -> bool {
        let jet = &self.world.player().state;
        !jet.gear.weight_on_wheels
            && jet.agl_m > 4.0
            && wheels_missing(
                jet.gear.deploy as f32,
                (jet.cas_mps * 1.943844) as f32,
                jet.altitude_m() as f32,
                jet.climb_rate_mps() as f32,
            )
    }

    /// The horn that warns of it, in a jet whose pilot can silence it.
    pub(super) fn horn_sounds(&self) -> bool {
        self.cockpit.has_switch(Switch::GearHorn) && !self.horn_silent && self.wheels_missing()
    }

    /// The task that is due; `None` once the jet is ready to roll or flies.
    pub(super) fn due(&self) -> Option<Task> {
        let jet = &self.world.player().state;
        Task::next(&self.places(), jet, &self.world.airframe.spec)
    }

    /// Runs the checklist, the crew and the automatic start, and moves the
    /// panel. Call before the simulation steps.
    pub(super) fn step_panel(&mut self, dt_s: f64) {
        if self.projector.is_none() {
            self.step_helper();
            self.inputs.rules = Rules {
                strict: self.handling == Handling::Full,
                failures: (self.mission.as_ref())
                    .and_then(|m| m.failures)
                    .unwrap_or(self.failures),
            };
            let due = self.due();
            if matches!(due, None | Some(Task::ParkingBrake)) && !self.ramp.demo() {
                // The crew pulls the chocks once the jet is ready.
                self.inputs.panel.turn(Switch::Chocks, false);
            }
            self.checklist &= due.is_some() && self.world.player().is_alive();
            self.step_auto_start(due, dt_s);
            self.step_procedure(dt_s);
        }
        self.horn_silent =
            self.wheels_missing() && (self.horn_silent || self.inputs.panel.on(Switch::GearHorn));
        let power = self.panel_power();
        self.cockpit.step(&self.places(), power, dt_s as f32);
    }

    /// Works the switches that are not the pilot's business now.
    fn step_helper(&mut self) {
        let (systems, spec) = (
            &self.world.player().state.systems,
            &self.world.airframe.spec.systems,
        );
        let (panel, cockpit) = (&mut self.inputs.panel, &self.cockpit);
        let at = *panel;
        // What only a key works begins where it belongs in flight.
        panel.forget(|s| cockpit.has_switch(s) || (at.at(s) > 0 && cockpit.has_key(s)));
        cockpit.hold(panel);
        // One switch for both engines.
        if !cockpit.has_switch(Switch::AntiIce2) {
            panel.set(Switch::AntiIce2, panel.at(Switch::AntiIce));
        }
        if self.handling == Handling::Assisted || self.auto_start_s.is_some() {
            self.helper
                .step(panel, systems, spec, |s| cockpit.has_switch(s));
        }
        // A magnet holds this switch until every engine runs (estimated for
        // the F-22A).
        if spec.start.machine == StartMachine::Apu && systems.engines_run {
            panel.turn(Switch::Apu, false);
        }
    }

    fn step_auto_start(&mut self, due: Option<Task>, dt_s: f64) {
        let Some(wait_s) = &mut self.auto_start_s else {
            return;
        };
        *wait_s -= dt_s;
        if *wait_s > 0.0 {
            return;
        }
        *wait_s = AUTO_STEP_S;
        match due {
            // The brake stays with the pilot, who must be ready to steer.
            Some(Task::Flat) if self.inputs.panel.on(Switch::Chocks) => {
                // The crew is on its way with a power cart.
            }
            None | Some(Task::ParkingBrake | Task::Flat) => {
                self.auto_start_s = None;
                self.set_note("AUTOMATIC START DONE", NOTE_S, false);
            }
            Some(task) => {
                let mut p = self.places();
                task.perform(&mut p);
                if p != self.places()
                    && let Some(role) = task.role()
                {
                    self.cockpit.key_moved(role);
                }
                self.put(&p);
            }
        }
    }

    /// The starter's switch springs back after one tick.
    pub(super) fn release_starter(&mut self) {
        self.inputs.panel.release();
        // Magnets hold the switches of the autopilot while it flies.
        if self.world.player().state.systems.flight.dropped && self.projector.is_none() {
            self.inputs.panel.set(Switch::AutopilotPitch, 0);
            self.inputs.panel.set(Switch::AutopilotRoll, 0);
        }
    }

    /// Whether a device of the player's jet has power.
    pub(super) fn powers(&self, device: Device) -> bool {
        self.world.player().state.systems.electrics.powers(device)
    }

    /// How the lamp on the nose gear burns: as switched, with power.
    pub fn lamp(&self) -> LandingLight {
        if self.powers(Device::ExteriorLights) {
            nose_lamp(&self.inputs.panel)
        } else {
            LandingLight::Off
        }
    }

    /// How the other lamps outside are switched.
    pub(super) fn jet_lamps(&self) -> JetLamps {
        lamps_of(&self.inputs.panel)
    }

    /// The lights in the cockpit.
    pub(super) fn cabin_lights(&self) -> CabinLights {
        if self.powers(Device::InteriorLights) {
            self.cockpit.lights(&self.inputs.panel)
        } else {
            CabinLights::default()
        }
    }

    /// What has electrical power in the cockpit.
    pub fn panel_power(&self) -> PanelPower {
        let on = |d| self.powers(d);
        PanelPower {
            lamps: on(Device::Warnings),
            dials: on(Device::StandbyInstruments),
            up_front: on(Device::UpFront),
            screens: on(Device::Displays),
            hud: on(Device::Hud) && on(Device::MissionComputer),
            threats: on(Device::Defence),
            all: self.world.player().state.systems.power() == Power::Full,
        }
    }

    /// Gauges of the left or only engine, and of a twin's right one.
    pub(super) fn engine_readouts(&self) -> [Option<EngineReadout>; 2] {
        let me = self.world.player();
        let jet = &me.state;
        let worst = jet.worst_engine_health();
        std::array::from_fn(|side| {
            let e = jet.engines().get(side)?;
            Some(EngineReadout {
                rpm_frac: e.n2 as f32,
                egt_c: e.egt_c as f32,
                nozzle_open: e.nozzle_open as f32,
                fuel_flow_kg_s: e.fuel_flow_kg_s as f32,
                afterburner: e.afterburner as f32,
                running: e.running,
                failed: !e.running || e.health < 0.35,
                // The fire eats at the engine that is worse off.
                on_fire: me.damage.on_fire && e.health <= worst,
                starting: jet.systems.starter.crank.is_some_and(|c| c.side == side),
                hung: e.hung,
            })
        })
    }

    /// How loud a voice on the radio is, as the radios of the jet stand.
    pub fn radio_loudness(&self, voice: Voice) -> f32 {
        if voice == Voice::Jet {
            return self.helmet_volume() * self.inputs.panel.knob(Switch::WarningVolume);
        }
        let who = match voice {
            Voice::Control => Speaker::Tower,
            Voice::Wingman | Voice::Jet => Speaker::Flight,
        };
        let panel = &self.inputs.panel;
        let bank_rad = self.world.player().state.euler_rad().2;
        let own = panel.knob(Switch::VoiceVolume) * self.helmet_volume();
        own * (self.world.nav.radios).loudness(panel, who, bank_rad.cos() > 0.0)
    }

    /// What the jet has to say to its pilot.
    pub fn jet_says(&self) -> JetSays {
        let (me, spec) = (self.world.player(), &self.world.airframe.spec);
        let jet = &me.state;
        let flies = !jet.gear.weight_on_wheels;
        let twin = jet.twin.is_some();
        let fire = match self.procedure() {
            Some(Procedure::Fire(side)) if twin && side == 0 => Topic::FireLeft,
            Some(Procedure::Fire(_)) if twin => Topic::FireRight,
            _ => Topic::Fire,
        };
        let f = &jet.systems.flight;
        let engine = jet.engines().iter().any(|e| !e.running);
        let pressure = jet.systems.pressure < 0.5;
        let dangers = [
            (f.recovers, Topic::PullUp),
            (me.damage.on_fire, fire),
            (flies && (engine || pressure), Topic::Warning),
            (flies && f.low, Topic::Altitude),
            (flies && jet.is_fuel_low(spec), Topic::Bingo),
            (me.flares_left == 0, Topic::FlaresOut),
            ((1..=FEW_FLARES).contains(&me.flares_left), Topic::FlaresLow),
        ];
        JetSays {
            speaks: self.powers(Device::Warnings)
                && !self.inputs.panel.on(Switch::VoiceWarning)
                && !self.ending.is_leaving(),
            dangers: dangers.into_iter().filter(|d| d.0).map(|d| d.1).collect(),
            faults: self.fault_bits(),
        }
    }

    /// How bright the knob in the cockpit has the HUD.
    pub fn hud_knob(&self) -> f32 {
        self.inputs.panel.knob(Switch::HudBrightness)
    }

    /// Loudness of everything that comes out of the helmet.
    pub(super) fn helmet_volume(&self) -> f32 {
        let panel = &self.inputs.panel;
        panel.knob(Switch::IntercomVolume) * panel.knob(Switch::MasterVolume)
    }

    /// Loudness of the letters that a beacon sends at this moment.
    pub(super) fn beacon_loudness(&self) -> f32 {
        let (nav, panel) = (&self.world.nav, &self.inputs.panel);
        let heard = |of, s| {
            if nav.sends(of) { panel.knob(s) } else { 0.0 }
        };
        // Where there is a switch for it, only one of them is heard.
        let one = self.cockpit.has_switch(Switch::NavigationBeacon);
        let tacan = panel.on(Switch::NavigationBeacon);
        let landing = heard(Source::Landing, Switch::LandingVolume);
        let station = heard(Source::Tacan, Switch::TacanVolume);
        match (one, tacan) {
            (true, true) => station,
            (true, false) => landing,
            _ => station.max(landing),
        }
    }

    /// Needles of the landing system on the HUD, if the pilot follows them.
    pub(super) fn landing_needles(&self) -> Option<[Option<f32>; 2]> {
        let nav = &self.world.nav;
        let l = nav
            .heard_landing
            .filter(|_| nav.source == Source::Landing)?;
        Some([Some(l.localizer as f32), l.glide.map(|g| g as f32)])
    }

    /// The page that the up-front keys have opened.
    pub(super) fn page_text(&self) -> Option<PageText> {
        let nav = &self.world.nav;
        let jet = &self.world.player().state;
        let lines = match nav.up_front.page {
            Page::Faults => self.fault_page(),
            Page::Datalink => self.flight_members(),
            Page::Weather => self.weather_page(),
            _ => {
                let flow = jet.engines().iter().map(|e| e.fuel_flow_kg_s).sum();
                nav.page_lines(jet.fuel_kg, flow)?
            }
        };
        Some(PageText::new(&lines))
    }

    /// What is wrong with the jet, the worst first, and a bit for each that
    /// calls for the pilot.
    fn trouble(&self) -> Vec<(u128, String)> {
        let me = self.world.player();
        let (s, jet) = (&me.state.systems, &me.state);
        let r = self.systems_readout();
        let flies = !jet.gear.weight_on_wheels;
        let all = [
            (me.damage.on_fire, "ENG FIRE"),
            (jet.engines().iter().any(|e| !e.running), "ENG OFF"),
            (s.flight.fault || me.damage.flcs_degraded, "FLCS FAULT"),
            (r.lowest_pressure() < 0.5, "HYD PRESS LOW"),
            (me.damage.fuel_leak_kg_s > 0.0, "FUEL LEAK"),
            (r.engine_backup, "ENG BACKUP"),
            (s.electrics.tripped.contains(&true), "GEN OFF BUS"),
            (r.emergency, "EMERGENCY POWER"),
            (r.oxygen == OxygenReadout::Failed, "OXYGEN"),
            (r.too_hot, "AVIONICS HOT"),
            (r.tyre_burst, "TYRE BURST"),
            (r.probes_cold, "PROBE HEAT"),
            (!self.world.nav.satellites, "GPS OFF"),
        ];
        let spec = &self.world.airframe.spec.systems;
        let parts = s.faults.broken(spec);
        let parts = parts.map(|p| (u128::from(p.bit()), part_name(p, spec)));
        // On the ground these belong to a jet that has not been started.
        let quiet = |i: usize| !flies || matches!(i, 1 | 12);
        (all.into_iter().enumerate())
            .filter(|(_, f)| f.0)
            .map(|(i, f)| (if quiet(i) { 0 } else { 1 << (64 + i) }, f.1.to_owned()))
            .chain(parts)
            .collect()
    }

    /// What is wrong with the jet, the worst first.
    pub(super) fn faults(&self) -> Vec<String> {
        self.trouble().into_iter().map(|f| f.1).collect()
    }

    /// The same as bits, for the lamp that calls the pilot.
    pub(super) fn fault_bits(&self) -> u128 {
        self.trouble().into_iter().fold(0, |b, f| b | f.0)
    }

    /// Lamps of what is broken inside.
    pub(super) fn part_lamps(&self) -> WarningLamps {
        let spec = &self.world.airframe.spec.systems;
        let mut l = WarningLamps::default();
        for part in self.world.player().state.systems.faults.broken(spec) {
            match part {
                Part::Generator(_)
                | Part::StandbyGenerator
                | Part::EmergencyUnit
                | Part::Battery
                | Part::Starter
                | Part::Device(
                    Device::ExteriorLights
                    | Device::InteriorLights
                    | Device::Heaters
                    | Device::FuelPumps,
                ) => {
                    l.electrics = true;
                }
                Part::Pump(_) | Part::Oil(_) => l.oil = true,
                Part::Channel(_) | Part::Motors(_) => l.flcs_fault = true,
                Part::Cooling | Part::Device(Device::CabinAir) => l.cabin = true,
                Part::Hooks(_) | Part::Device(Device::Stores) => l.hooks = true,
                Part::Gear | Part::Flaps => l.landing = true,
                Part::Brake(_) => l.brakes = true,
                Part::Device(Device::MissionComputer) => (l.computer, l.avionics) = (true, true),
                Part::Device(Device::Radios) => (l.radios, l.avionics) = (true, true),
                // These light lamps by what they no longer do.
                Part::Tank(_)
                | Part::Oxygen
                | Part::Device(
                    Device::EngineControl
                    | Device::Warnings
                    | Device::FlightControls
                    | Device::Actuators,
                ) => {}
                Part::Device(_) => l.avionics = true,
            }
        }
        l
    }

    /// The same for the display below the HUD.
    fn fault_page(&self) -> [String; LINES] {
        let mut found = self.faults().into_iter();
        std::array::from_fn(|i| match i {
            0 => "FAULTS".to_owned(),
            1 => found.next().unwrap_or_else(|| "NONE".to_owned()),
            _ => found.next().unwrap_or_default(),
        })
    }

    /// The other jets of the flight as the data link shows them. Whoever does
    /// not answer who they are is not let in.
    fn flight_members(&self) -> [String; LINES] {
        let (panel, me) = (&self.inputs.panel, self.world.player());
        let linked = self.world.nav.radios.answers
            && !panel.on(Switch::DatalinkPower)
            && !panel.on(Switch::DatalinkMode);
        let mut others = (self.world.aircraft.iter())
            .filter(|a| linked && a.id != me.id && a.friendly && a.answers && a.is_alive())
            .filter(|a| {
                let to = a.state.pos_ned_m - me.state.pos_ned_m;
                Radios::antenna_reaches(panel, me.state.att.conjugate() * to)
            })
            .map(|a| {
                let to = a.state.pos_ned_m - me.state.pos_ned_m;
                let bearing = to.y.atan2(to.x).to_degrees().rem_euclid(360.0);
                let name: String = a.callsign.chars().take(10).collect();
                format!("{name} {bearing:03.0} {:.1} NM", to.length() / 1852.0)
            });
        std::array::from_fn(|i| match i {
            0 if linked => "D/L".to_owned(),
            0 => "D/L OFF".to_owned(),
            _ => others.next().unwrap_or_default(),
        })
    }

    /// What the autopilot holds, in the words of the HUD.
    pub(super) fn autopilot_text(&self) -> &'static str {
        let f = &self.world.player().state.systems.flight;
        if f.recovers {
            return "FLY UP";
        }
        match f.holds {
            None => "",
            Some((Vertical::Altitude(_), Lateral::Heading(_))) => "AP ALT HDG",
            Some((Vertical::Altitude(_), Lateral::Steer(_))) => "AP ALT STR",
            Some((Vertical::Altitude(_), Lateral::Bank(_))) => "AP ALT",
            Some((Vertical::Pitch(_), Lateral::Heading(_))) => "AP ATT HDG",
            Some((Vertical::Pitch(_), Lateral::Steer(_))) => "AP ATT STR",
            Some((Vertical::Pitch(_), Lateral::Bank(_))) => "AP ATT",
        }
    }

    /// What the flight controls do out of the ordinary, and whether that is a
    /// warning.
    fn controls_line(&self) -> Option<(&'static str, bool)> {
        let s = &self.world.player().state.systems;
        let (f, panel) = (&s.flight, &self.inputs.panel);
        let on = |s: Switch| panel.on(s);
        let unaided = [Switch::CasPitch, Switch::CasRoll, Switch::CasYaw];
        let autopilot = self.autopilot_text();
        if f.low {
            Some(("ALTITUDE", true))
        } else if f.recovers {
            Some((autopilot, true))
        } else if f.fault {
            Some(("FCS FAULT", true))
        } else if f.testing() {
            Some(("SELF TEST", false))
        } else if on(Switch::ControlPowerTest) {
            Some(if s.electrics.powers(Device::FlightControls) {
                ("FLCS PWR OK", false)
            } else {
                ("FLCS PWR FAIL", true)
            })
        } else if !autopilot.is_empty() {
            Some((autopilot, false))
        } else if unaided.into_iter().any(on) {
            Some(("CAS OFF", true))
        } else if on(Switch::TrimDisconnect) {
            Some(("TRIM OFF", true))
        } else if on(Switch::FlapsLeadingEdge) {
            Some(("LEF LOCKED", true))
        } else if f.takeoff_trim {
            Some(("T/O TRIM", false))
        } else if f.tested && self.world.player().state.gear.weight_on_wheels {
            Some(("TEST GOOD", false))
        } else {
            None
        }
    }

    pub(super) fn systems_readout(&self) -> SystemsReadout {
        let jet = &self.world.player().state;
        let s = &jet.systems;
        let plumbing = &self.world.airframe.spec.systems.hydraulics;
        SystemsReadout {
            battery: self.inputs.panel.on(Switch::Battery),
            charge: (s.electrics.battery_s / BATTERY_S) as f32,
            generator: matches!(
                s.electrics.source,
                Some(PowerSource::Main(_) | PowerSource::Standby | PowerSource::External)
            ),
            emergency: s.electrics.emergency,
            pressure: s.pressure as f32,
            cabin_altitude_m: s.air.cabin_altitude_m() as f32,
            oxygen: if !s.air.breathes {
                OxygenReadout::Failed
            } else if !s.air.supplied {
                OxygenReadout::Emergency
            } else if self.inputs.panel.on(Switch::OxygenTest)
                || self.inputs.panel.on(Switch::SuitTest)
            {
                OxygenReadout::Left(1.0 - s.air.oxygen_used as f32)
            } else {
                OxygenReadout::Normal
            },
            too_hot: s.air.hot,
            engine_ice: s.air.engine_ice.iter().any(|i| *i > 0.1),
            probes_cold: self.inputs.panel.on(Switch::ProbeHeat) || s.air.probe_ice > 0.1,
            engine_backup: (0..jet.engines().len()).any(|i| s.care.backup[i]),
            engine_stalls: (0..jet.engines().len()).any(|i| s.care.stalled(i)),
            fire_test: self.inputs.panel.on(Switch::FireTest)
                || self.inputs.panel.at(Switch::FireExtinguisher) == 2,
            each_pressure: std::array::from_fn(|i| {
                s.hydraulics.pressures(plumbing).nth(i).map(|p| p as f32)
            }),
            brake_uses: (!s.hydraulics.moves(plumbing, Consumer::Brakes))
                .then(|| s.hydraulics.brake_uses_left(plumbing)),
            tyre_burst: (0..2).any(|side| s.hydraulics.tyre_burst(side)),
            anti_skid_off: self.inputs.panel.on(Switch::AntiSkid),
            launch_bar: s.hydraulics.launch_bar > 0.0,
            // They flash while a jet that is to land on a ship has its hook up.
            indexer_dark: self.inputs.panel.on(Switch::HookBypass)
                && !self.inputs.tailhook_down
                && (self.world.sim_time_s * 2.0).fract() > 0.5,
            controls: self.controls_line(),
            radar_altimeter_off: self.inputs.panel.on(Switch::RadarAltimeter),
            wrong_category: self.inputs.panel.on(Switch::StoresCategory)
                && !s.fuel.has_external()
                && self.stores().count(StoreKind::Mk82) == 0,
            parking_brake: self.inputs.panel.on(Switch::ParkingBrake),
            canopy_open: jet.canopy_open as f32,
            hook_down: self.inputs.tailhook_down,
            external_fuel_kg: (s.fuel.has_external())
                .then(|| s.fuel.external_kg(&self.world.airframe.spec.systems.fuel) as f32),
            dumping: s.fuel.dumping,
            refuel_door: s.fuel.door as f32,
        }
    }

    /// The line of the checklist that is due, while a cold jet is started.
    pub fn due_task(&self) -> Option<DueTask> {
        let eye = self.eye.as_ref().filter(|_| self.pointer_free());
        let look = |role: Option<Role>| eye.zip(role).and_then(|(e, r)| self.cockpit.way_to(e, r));
        let in_reach =
            |role: Option<Role>| eye.is_some() && role.is_some_and(|r| self.cockpit.has(r));
        if let Some((p, step, number, of)) = self.due_step() {
            let role = step.role();
            return Some(DueTask {
                title: step.title.to_owned(),
                role,
                key: (role.is_some() && !step.done).then_some((ButtonAction::AutoStart, "does it")),
                urgent: p.is_emergency(),
                number: (number, of),
                hint: step.hint.to_owned(),
                look: look(role),
                in_reach: in_reach(role),
            });
        }
        let task = (self.checklist || self.may_relight())
            .then(|| self.due())
            .flatten()?;
        let (jet, spec) = (&self.world.player().state, &self.world.airframe.spec);
        let role = task.role();
        Some(DueTask {
            title: task.title().to_owned(),
            role,
            key: Some(if task == Task::ParkingBrake {
                (ButtonAction::ParkingBrake, "releases it")
            } else {
                (ButtonAction::AutoStart, "automatic start")
            }),
            urgent: task == Task::Flat,
            number: (task.number(spec), Task::steps(spec).len()),
            hint: task.hint(jet, spec),
            look: look(role),
            in_reach: in_reach(role),
        })
    }

    /// Labels on the panel: the control that is pointed at, and the one that
    /// the checklist asks for.
    pub fn control_tags(&self) -> Vec<ControlTag> {
        let Some(eye) = self.eye.as_ref().filter(|_| self.pointer_free()) else {
            return Vec::new();
        };
        let wanted = self.due_task().and_then(|d| d.role);
        self.cockpit.tags(eye, &self.places(), wanted)
    }
}

#[cfg(test)]
mod tests {
    use sortie_input::{InputConfig, InputMapper, InputSnapshot};
    use sortie_script::MissionOutcome;
    use sortie_sim::airfield::{RunwayEnd, TAXI_LIMIT_MPS, TaxiRoute, parking_spot, taxi_route};
    use sortie_sim::systems::Panel;
    use sortie_sim::taxi_driver;
    use sortie_terrain::Terrain;

    use super::super::tests::mission_in;
    use super::*;
    use crate::cameras::CameraMode;
    use crate::cockpit::Which;
    use crate::cockpit::tests::{click_role, real_cockpit};
    use crate::start_place::StartPlace;

    const FRAME_S: f64 = 1.0 / 60.0;

    fn no_keys() -> ActionFrame {
        InputMapper::new(InputConfig::default_profile()).evaluate(
            &InputSnapshot::default(),
            0.0,
            0.0,
        )
    }

    fn press(s: &mut FlightSession, key: ButtonAction) {
        let mut keys = no_keys();
        keys.pressed[key.index()] = true;
        s.apply_switches(&keys);
    }

    fn route(s: &FlightSession) -> TaxiRoute {
        let field = &s.pavements[0];
        let span = s.world.airframe.spec.aero.wingspan_m;
        let spot = parking_spot(field, span).expect("a stand");
        taxi_route(field, &spot, RunwayEnd::Near)
    }

    /// Flies until `done`; gives the seconds it took.
    fn fly(
        s: &mut FlightSession,
        terrain: &Terrain,
        most_s: f64,
        mut hands: impl FnMut(&mut FlightSession),
        done: impl Fn(&FlightSession) -> bool,
    ) -> f64 {
        let mut seconds = 0.0;
        while !done(s) {
            hands(s);
            s.step_sim(terrain, FRAME_S, None);
            seconds += FRAME_S;
            assert!(seconds < most_s, "due: {:?}", s.due());
        }
        seconds
    }

    #[test]
    fn the_autopilot_key_works_in_every_jet_and_in_the_film() {
        for jet in ["f16c", "f15c", "fa18c", "f22a", "f35a", "xf15"] {
            let (terrain, mut s) = mission_in(jet, "00_handling");
            let step = |s: &mut FlightSession, seconds: f64| {
                for _ in 0..(seconds / FRAME_S) as usize {
                    s.step_sim(&terrain, FRAME_S, None);
                }
            };
            s.inputs.throttle = 0.6;
            step(&mut s, 1.0);
            press(&mut s, ButtonAction::Autopilot);
            step(&mut s, 5.0);
            assert_eq!(s.autopilot_text(), "AP ALT HDG", "{jet}");
            if jet == "f16c" {
                s.inputs.panel.set(Switch::AutopilotRoll, 2);
                press(&mut s, ButtonAction::Autopilot);
                step(&mut s, 0.5);
                // The key took it away from the button; the switches follow.
                s.inputs.panel.set(Switch::AutopilotRoll, 2);
                step(&mut s, 5.0);
                assert_eq!(s.autopilot_text(), "AP ATT STR");
                s.inputs.roll = 0.8;
                step(&mut s, 0.2);
                s.inputs.roll = 0.0;
                assert_eq!(s.inputs.panel.at(Switch::AutopilotRoll), 0, "it fell back");
            } else {
                press(&mut s, ButtonAction::Autopilot);
                step(&mut s, 0.5);
            }
            assert_eq!(s.autopilot_text(), "", "{jet}");

            let end = s.world.player().state;
            let film = s.take_film().expect("filmed");
            let (_, mut again) = mission_in(jet, "00_handling");
            again.show_film(film);
            while !again.projector.as_ref().is_some_and(|p| p.is_over()) {
                again.step_sim(&terrain, 0.1, None);
            }
            let shown = &again.world.player().state;
            assert_eq!(shown.pos_ned_m, end.pos_ned_m, "{jet}: the film");
            assert_eq!(shown.systems, end.systems, "{jet}: the film");
        }
    }

    #[test]
    fn every_page_key_opens_its_page_in_every_jet_that_has_it() {
        const PAGES: [(Switch, &str); 16] = [
            (Switch::PageNavigation, ">STPT"),
            (Switch::PageTacan, ">TCN"),
            (Switch::PageLanding, ">ILS"),
            (Switch::PageBeacon, ">CRS"),
            (Switch::PageDatalink, "D/L"),
            (Switch::PageRadio1, "COM 1"),
            (Switch::PageRadio2, "COM 2"),
            (Switch::PageIdentity, "IFF"),
            (Switch::PageList, ""),
            (Switch::SideLeft1, ">STPT"),
            (Switch::SideLeft2, ">TCN"),
            (Switch::SideLeft3, ">ILS"),
            (Switch::SideRight1, "COM 1"),
            (Switch::SideRight2, "COM 2"),
            (Switch::SideRight3, "IFF"),
            (Switch::FaultAcknowledge, "FAULTS"),
        ];
        for (jet, least) in [
            ("f16c", 5),
            ("f15c", 7),
            ("fa18c", 6),
            ("f22a", 6),
            ("xf15", 7),
        ] {
            let (terrain, mut s) = mission_in(jet, "00_handling");
            s.cockpit = real_cockpit(jet, &s.places());
            let mut found = 0;
            for (key, start) in PAGES {
                if !s.cockpit.has_switch(key) {
                    continue;
                }
                found += 1;
                let mut places = s.places();
                click_role(&mut s.cockpit, Role::Panel(key), &mut places);
                s.put(&places);
                s.step_sim(&terrain, FRAME_S, None);
                s.cockpit.let_go();
                for _ in 0..15 {
                    s.step_sim(&terrain, FRAME_S, None);
                }
                let page = s.page_text().expect("a page");
                let lines: Vec<_> = page.lines().collect();
                let there = lines.iter().any(|l| l.starts_with(start));
                assert!(there, "{jet} {key:?}: {lines:?}");
            }
            assert!(found >= least, "{jet} has {found} keys");
        }
    }

    #[test]
    fn the_keys_below_the_hud_lead_the_jet_and_the_film_follows() {
        let (terrain, mut s) = mission_in("f16c", "13_coast_depot");
        s.cockpit = real_cockpit("f16c", &s.places());
        let step = |s: &mut FlightSession, frames: usize| {
            for _ in 0..frames {
                s.step_sim(&terrain, FRAME_S, None);
            }
        };
        let press = |s: &mut FlightSession, key: Switch| {
            s.inputs.panel.turn(key, true);
            step(s, 12);
        };
        s.inputs.throttle = 0.6;
        step(&mut s, 5);
        assert!(
            s.page_text().is_none(),
            "flight data until a key is pressed"
        );
        let led = s
            .world
            .nav
            .steerpoint()
            .cloned()
            .expect("the mission leads");
        let ways = &s.mission.as_ref().expect("a mission").desc.waypoints;
        assert!(ways.iter().any(|w| w.label == led.label));
        assert_eq!(
            s.world.nav.points().len(),
            ways.len() + 1,
            "and the airfield"
        );
        assert!(!s.world.nav.stations.is_empty());

        press(&mut s, Switch::Key4);
        press(&mut s, Switch::Key2);
        press(&mut s, Switch::KeyEnter);
        let page = s.page_text().expect("a page");
        assert!(
            page.lines()
                .next()
                .is_some_and(|l| l.starts_with(">STPT 2"))
        );
        press(&mut s, Switch::PageDatalink);
        assert_eq!(
            s.page_text()
                .and_then(|p| p.lines().next().map(str::to_owned)),
            Some("D/L".to_owned())
        );
        press(&mut s, Switch::FaultAcknowledge);
        assert!(
            s.page_text()
                .is_some_and(|p| p.lines().any(|l| l == "NONE"))
        );
        s.inputs.panel.set(Switch::AutopilotRoll, 2);
        s.inputs.panel.turn(Switch::Satellites, true);
        s.helper.touch(Switch::Satellites);
        step(&mut s, 600);
        assert_eq!(s.autopilot_text(), "AP ATT STR");
        let [north, east] = s.world.nav.error_m;
        assert!(north.hypot(east) > 1.0, "drifts: {north} {east}");

        assert_eq!(s.radio_loudness(Voice::Wingman), 1.0);
        s.inputs.panel.set(Switch::Volume1, 0);
        s.inputs.panel.set(Switch::Volume2, 0);
        assert_eq!(s.radio_loudness(Voice::Wingman), 0.0);

        let (end, nav) = (s.world.player().state, s.world.nav.clone());
        let film = s.take_film().expect("filmed");
        let (_, mut again) = mission_in("f16c", "13_coast_depot");
        again.cockpit = real_cockpit("f16c", &again.places());
        again.show_film(film);
        while !again.projector.as_ref().is_some_and(|p| p.is_over()) {
            again.step_sim(&terrain, 0.1, None);
        }
        assert_eq!(again.world.player().state.pos_ned_m, end.pos_ned_m);
        assert_eq!(again.world.nav, nav);
    }

    /// From a cold jet on its stand to the end of the mission, with the
    /// pilot's own controls, and then the same once more as a film.
    fn from_cold_to_the_air(jet: &str) {
        let (terrain, mut s) = mission_in(jet, "02_cold_start");
        assert_eq!(s.panel_power(), PanelPower::DARK);
        assert!(!s.master_arm, "{jet}: safe on the stand");
        assert_eq!(s.due(), Some(Task::Battery));

        press(&mut s, ButtonAction::AutoStart);
        let start_s = fly(
            &mut s,
            &terrain,
            120.0,
            |_| {},
            |s| s.due() == Some(Task::ParkingBrake) && s.auto_start_s.is_none(),
        );
        assert_eq!(s.panel_power(), PanelPower::FULL, "{jet}");
        assert!(!s.inputs.panel.on(Switch::Chocks) && s.checklist);
        press(&mut s, ButtonAction::ParkingBrake);

        let route = route(&s);
        let taxi_s = fly(
            &mut s,
            &terrain,
            400.0,
            |s| {
                let spec = &s.world.airframe.spec;
                let hands = taxi_driver::drive(spec, &s.world.player().state, &route);
                (s.inputs.yaw, s.inputs.throttle) = (hands.yaw, hands.throttle);
                (s.inputs.brake_l, s.inputs.brake_r) = (hands.brake_l, hands.brake_r);
                assert!(s.world.player().state.vel_ned_mps.length() < TAXI_LIMIT_MPS);
            },
            |s| s.inputs.brake_l >= 1.0 && s.world.player().state.vel_ned_mps.length() < 0.1,
        );
        assert!(!s.checklist, "{jet}: the checklist is done");

        fly(
            &mut s,
            &terrain,
            120.0,
            |s| {
                let jet = &s.world.player().state;
                let climb = (0.2 - jet.euler_rad().1) * 2.0;
                let (fast, up) = (jet.tas_mps > 80.0, jet.agl_m > 20.0);
                s.inputs.pitch = if fast { climb.clamp(-0.3, 0.6) } else { 0.0 };
                (s.inputs.yaw, s.inputs.throttle) = (0.0, 1.0);
                (s.inputs.brake_l, s.inputs.brake_r) = (0.0, 0.0);
                s.inputs.gear_down &= !up;
            },
            |s| s.mission_outcome() != MissionOutcome::Active,
        );
        assert_eq!(s.mission_outcome(), MissionOutcome::Won, "{jet}");
        assert!(start_s > 15.0 && taxi_s > 60.0);

        let end = s.world.player().state;
        let film = s.take_film().expect("filmed");
        let (_, mut again) = mission_in(jet, "02_cold_start");
        again.show_film(film);
        while !again.projector.as_ref().is_some_and(|p| p.is_over()) {
            again.step_sim(&terrain, 0.1, None);
        }
        let shown = &again.world.player().state;
        assert_eq!(shown.pos_ned_m, end.pos_ned_m, "{jet}: the film");
        assert_eq!(shown.systems, end.systems, "{jet}: the film");
    }

    #[test]
    fn the_f16c_goes_from_cold_to_the_air() {
        from_cold_to_the_air("f16c");
    }

    #[test]
    fn the_f15c_goes_from_cold_to_the_air() {
        from_cold_to_the_air("f15c");
    }

    #[test]
    fn the_fa18c_goes_from_cold_to_the_air() {
        from_cold_to_the_air("fa18c");
    }

    #[test]
    fn the_f22a_goes_from_cold_to_the_air() {
        from_cold_to_the_air("f22a");
    }

    #[test]
    fn the_f35a_goes_from_cold_to_the_air() {
        from_cold_to_the_air("f35a");
    }

    /// Does every step of the checklist with the mouse on the real panel.
    /// Returns what was clicked.
    fn start_by_clicks(
        jet: &str,
        handling: Handling,
        battery_s: f64,
    ) -> (FlightSession, Vec<Role>) {
        let (terrain, mut s) = mission_in(jet, "02_cold_start");
        s.cockpit = real_cockpit(jet, &s.places());
        s.handling = handling;
        s.world.player_mut().state.systems.electrics.battery_s = battery_s;
        let mut clicked = Vec::new();
        fly(
            &mut s,
            &terrain,
            240.0,
            |s| {
                let Some(role) = s.due().and_then(Task::role) else {
                    return;
                };
                let mut places = s.places();
                click_role(&mut s.cockpit, role, &mut places);
                s.put(&places);
                s.cockpit.let_go();
                clicked.push(role);
            },
            |s| s.due().is_none(),
        );
        assert!(s.world.player().state.all_engines_run(), "{jet}");
        assert_eq!(s.panel_power(), PanelPower::FULL, "{jet}");
        (s, clicked)
    }

    #[test]
    fn every_jet_starts_by_clicks_alone() {
        for jet in crate::jets::JETS {
            let (s, clicked) = start_by_clicks(jet, Handling::Assisted, BATTERY_S);
            let steps = Task::steps(&s.world.airframe.spec).len();
            assert_eq!(clicked.len(), steps, "{jet}: {clicked:?}");
        }
    }

    #[test]
    fn without_the_helper_every_switch_is_the_pilots() {
        for jet in crate::jets::JETS {
            let (s, clicked) = start_by_clicks(jet, Handling::Full, BATTERY_S);
            let spec = &s.world.airframe.spec;
            assert!(
                clicked.len() > Task::steps(spec).len(),
                "{jet}: {clicked:?}"
            );
            let own = spec.systems.start.own_switch;
            let apu = Role::Panel(Switch::Apu);
            assert_eq!(clicked.contains(&apu), own, "{jet}: {clicked:?}");
            // In the end it is the jet that the helper would have made.
            let (helped, _) = start_by_clicks(jet, Handling::Assisted, BATTERY_S);
            assert_eq!(s.inputs.panel, helped.inputs.panel, "{jet}");
        }
    }

    #[test]
    fn a_power_cart_helps_a_jet_with_a_flat_battery() {
        for jet in crate::jets::JETS {
            for handling in [Handling::Assisted, Handling::Full] {
                start_by_clicks(jet, handling, 0.0);
            }
        }
    }

    #[test]
    fn a_switch_that_the_pilot_moved_stays_there() {
        let (terrain, mut s) = mission_in("f15c", "00_handling");
        s.cockpit = real_cockpit("f15c", &s.places());
        let run = |s: &mut FlightSession| {
            for _ in 0..20 {
                s.step_sim(&terrain, FRAME_S, None);
            }
        };
        run(&mut s);
        let mut places = s.places();
        click_role(&mut s.cockpit, Role::Panel(Switch::Generator2), &mut places);
        s.put(&places);
        run(&mut s);
        assert!(
            s.inputs.panel.on(Switch::Generator2),
            "the helper puts it back"
        );
        s.inputs.panel.turn(Switch::Generator2, false);
        s.helper.touch(Switch::Generator2);
        run(&mut s);
        assert!(
            !s.inputs.panel.on(Switch::Generator2),
            "but not from the pilot"
        );
    }

    /// Every device of the cockpit follows its own power.
    #[test]
    fn a_switch_cuts_off_its_own_device_alone() {
        let (terrain, mut s) = mission_in("f16c", "00_handling");
        s.cockpit = real_cockpit("f16c", &s.places());
        s.handling = Handling::Full;
        let full = PanelPower::FULL;
        for (switch, left) in [
            (
                Switch::PowerDisplays,
                PanelPower {
                    screens: false,
                    ..full
                },
            ),
            (
                Switch::PowerUpFront,
                PanelPower {
                    up_front: false,
                    ..full
                },
            ),
            (
                Switch::PowerMissionComputer,
                PanelPower { hud: false, ..full },
            ),
            (Switch::PowerStores, full),
        ] {
            s.inputs.panel.turn(switch, false);
            s.step_sim(&terrain, FRAME_S, None);
            assert_eq!(s.panel_power(), left, "{switch:?}");
            assert_eq!(s.powers(Device::Stores), switch != Switch::PowerStores);
            s.inputs.panel.turn(switch, true);
        }
    }

    #[test]
    fn lamps_and_lights_need_power_and_their_switches() {
        let (terrain, mut s) = mission_in("f15c", "02_cold_start");
        s.cockpit = real_cockpit("f15c", &s.places());
        assert_eq!(
            s.cabin_lights(),
            CabinLights::default(),
            "a dead jet is dark"
        );
        assert_eq!(s.lamp(), LandingLight::Off);
        s.start_free_flight(StartPlace::Air, &terrain);
        s.cockpit = real_cockpit("f15c", &s.places());
        assert_eq!(s.cabin_lights(), CabinLights::MARKS);
        assert_eq!(s.jet_lamps(), JetLamps::default());
        assert_eq!(s.lamp(), LandingLight::Landing);
        s.inputs.panel.set(Switch::LightNose, 2);
        assert_eq!(s.lamp(), LandingLight::Off);
        s.inputs.panel.set(Switch::LightInstruments, 0);
        let lights = s.cabin_lights();
        assert_eq!((lights.front, lights.consoles), (0.0, 1.0));
    }

    #[test]
    fn a_jet_without_weapons_has_none_to_select_arm_or_fire() {
        let (terrain, mut armed) = mission_in("f16c", "02_cold_start");
        armed.start_free_flight(StartPlace::Air, &terrain);
        assert!(armed.master_arm && armed.armed());

        let data = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let dir = data.join("aircraft/xf15");
        let spec = sortie_sim::aircraft::AircraftSpec::load(&dir.join("aircraft.ron"));
        let stores = sortie_sim::stores::StoresSpec::load(&dir.join("stores.ron"));
        let mut s = FlightSession::new(
            spec.expect("spec"),
            stores.expect("stores"),
            0,
            &terrain,
            glam::Vec3::ZERO,
            StartPlace::Air,
            CameraMode::Cockpit,
        );
        s.start_free_flight(StartPlace::Air, &terrain);
        assert!(!s.armed() && !s.master_arm);
        for key in [
            ButtonAction::CycleWeapon,
            ButtonAction::ToggleMasterArm,
            ButtonAction::FireGun,
            ButtonAction::FireMissile,
            ButtonAction::DeployFlare,
        ] {
            s.note = None;
            press(&mut s, key);
            assert_eq!(s.note.map(|n| n.0), Some(UNARMED), "{key:?}");
            assert!(!s.master_arm, "{key:?}");
            assert_eq!(s.hud_mode, sortie_render::hud::HudMode::Nav, "{key:?}");
        }
        (s.pending_fire_gun, s.pending_deploy_flare) = (true, true);
        s.pending_fire_missile = true;
        for _ in 0..60 {
            s.step_sim(&terrain, FRAME_S, None);
            assert!(!s.frame_events.player_flare_deployed);
        }
        let jet = s.world.player();
        assert!(jet.is_alive());
        assert_eq!((jet.gun.rounds_left, jet.flares_left), (0, 0));
        assert_eq!((jet.aim9_count, jet.aim120_count), (0, 0));
        s.cycle_target(&terrain);
        assert_eq!(s.locked_target_id, None);
    }

    #[test]
    fn a_dead_jet_neither_shoots_nor_sees() {
        let (terrain, mut s) = mission_in("f16c", "02_cold_start");
        let rounds = s.world.player().gun.rounds_left;
        for _ in 0..60 {
            (s.pending_fire_gun, s.pending_deploy_flare) = (true, true);
            s.locked_target_id = Some(1);
            s.step_sim(&terrain, FRAME_S, None);
        }
        assert_eq!(s.world.player().gun.rounds_left, rounds);
        assert_eq!(s.locked_target_id, None);
        assert!(!s.frame_events.player_flare_deployed);
    }

    #[test]
    fn fuel_too_early_is_put_right_by_the_checklist() {
        let (terrain, mut s) = mission_in("f16c", "02_cold_start");
        s.inputs.panel.turn(Switch::Battery, true);
        s.inputs.panel.set_fuel(true);
        s.step_sim(&terrain, FRAME_S, None);
        assert_eq!(s.due(), Some(Task::CutFuel(Which::Only)));
        press(&mut s, ButtonAction::AutoStart);
        fly(
            &mut s,
            &terrain,
            120.0,
            |_| {},
            |s| s.due() == Some(Task::ParkingBrake),
        );
    }

    #[test]
    fn a_dead_engine_is_started_again_in_the_air() {
        let (terrain, mut s) = mission_in("f16c", "00_handling");
        s.inputs.panel.set_fuel(false);
        let hold = |s: &mut FlightSession| {
            let up = s.world.player().state.euler_rad().1;
            s.inputs.pitch = (-(up + 0.05) * 2.0).clamp(-0.3, 0.3);
        };
        fly(&mut s, &terrain, 20.0, hold, |s| {
            s.world.player().state.engine.n2 < 0.5
        });
        assert!(s.world.player().state.systems.electrics.emergency);
        let power = s.panel_power();
        assert!(power.up_front && power.lamps, "from the emergency unit");
        assert!(!power.screens && !power.hud && !s.powers(Device::Radar));
        press(&mut s, ButtonAction::AutoStart);
        fly(&mut s, &terrain, 60.0, hold, |s| s.due().is_none());
        assert!(s.world.player().state.engine.running);
    }

    #[test]
    fn the_pointer_is_free_until_the_jet_is_ready() {
        let (_, mut s) = mission_in("f16c", "02_cold_start");
        s.camera.set_mode(CameraMode::Cockpit);
        assert!(s.pointer_free());
        let mut keys = no_keys();
        keys.pressed[ButtonAction::Pointer.index()] = true;
        keys.held[ButtonAction::Pointer.index()] = true;
        s.step_pointer(&keys, FRAME_S);
        assert!(!s.pointer_free(), "the key takes it back");
        s.step_pointer(&no_keys(), 1.0);
        s.inputs.panel = Panel::default();
        s.checklist = false;
        s.world.player_mut().state.engine.running = true;
        s.step_pointer(&no_keys(), FRAME_S);
        assert!(!s.pointer_free());
        s.step_pointer(&keys, FRAME_S);
        assert!(s.pointer_free(), "and frees it in flight");
        s.camera.set_mode(CameraMode::Chase);
        assert!(!s.pointer_free());
    }
}
