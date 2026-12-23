//! The flight's side of the cockpit: what its switches read and set, the
//! checklist, and the free pointer.

use sortie_input::{ActionFrame, ButtonAction};
use sortie_render::avionics::{PanelPower, SystemsReadout};
use sortie_render::ui_overlay::ControlTag;
use sortie_sim::fbw::FbwMode;
use sortie_sim::stores::StoreKind;
use sortie_sim::systems::{BATTERY_S, Power, StarterOrder};

use super::FlightSession;
use crate::cockpit::{Places, Push, Role, Task, next_light};

/// Seconds between two steps of the automatic start.
const AUTO_STEP_S: f64 = 0.8;
/// Seconds a short note stays beside the view.
const NOTE_S: f64 = 2.0;

/// Keys that turn something on and off, and the control that does the same.
const TOGGLES: [(ButtonAction, Role); 6] = [
    (ButtonAction::ToggleGear, Role::Gear),
    (ButtonAction::ToggleCanopy, Role::Canopy),
    (ButtonAction::ToggleHook, Role::Hook),
    (ButtonAction::ToggleFbw, Role::FlightLaw),
    (ButtonAction::ToggleMasterArm, Role::MasterArm),
    (ButtonAction::ParkingBrake, Role::ParkingBrake),
];

/// The line of the checklist that is due, for the card on the screen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DueTask {
    pub task: Task,
    pub hint: String,
    /// Which way to look for its control, if it is out of sight.
    pub look: Option<&'static str>,
    /// The control can be clicked from here.
    pub in_reach: bool,
}

impl FlightSession {
    /// Everything the controls of the cockpit set, as it is now.
    pub fn places(&self) -> Places {
        Places {
            switches: self.inputs.switches,
            cranking: self.world.player().state.systems.cranking(),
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
            online: self.online,
        }
    }

    fn put(&mut self, p: &Places) {
        self.inputs.switches = p.switches;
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
        self.pending_deploy_flare |= p.flare;
    }

    /// Does what keys and buttons ask of the switches.
    pub fn apply_switches(&mut self, actions: &ActionFrame) {
        let pressed = |b| actions.just_pressed(b);
        let mut p = self.places();
        for (key, role) in TOGGLES {
            if !pressed(key) {
                continue;
            }
            if p.online && role.is_system() {
                self.note = Some(("NOT AVAILABLE ONLINE", NOTE_S));
            } else if let Some(on) = role.is_on(&p) {
                role.switch(&mut p, !on);
                self.cockpit.key_moved(role);
            }
        }
        if pressed(ButtonAction::LandingLight) {
            p.switches.landing_light = next_light(p.switches.landing_light, true);
            self.cockpit.key_moved(Role::LandingLight);
        }
        if pressed(ButtonAction::CycleWeapon) {
            p.step_weapon(true);
            self.cockpit.key_moved(Role::Weapon);
        }
        self.put(&p);
        if pressed(ButtonAction::ToggleAirbrake) {
            let out = self.inputs.airbrake > 0.5;
            self.inputs.airbrake = if out { 0.0 } else { 1.0 };
        }
        if pressed(ButtonAction::ToggleHelp) {
            self.show_help = !self.show_help;
        }
        if pressed(ButtonAction::AutoStart) && !self.online {
            self.auto_start_s = match self.auto_start_s {
                Some(_) => None,
                None => Some(0.0),
            };
            let text = if self.auto_start_s.is_some() {
                "AUTOMATIC START"
            } else {
                "AUTOMATIC START OFF"
            };
            self.note = Some((text, NOTE_S));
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
        self.checklist || (jet.gear.weight_on_wheels && !jet.engine.running)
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

    /// The task that is due; `None` once the jet is ready to roll or flies.
    fn due(&self) -> Option<Task> {
        let jet = &self.world.player().state;
        Task::next(&self.places(), jet, &self.world.airframe.spec)
    }

    /// Runs the checklist, the crew and the automatic start, and moves the
    /// panel. Call before the simulation steps.
    pub(super) fn step_panel(&mut self, dt_s: f64) {
        if self.projector.is_none() && !self.online {
            let due = self.due();
            if matches!(due, None | Some(Task::ParkingBrake)) {
                // The crew pulls the chocks once the jet is ready.
                self.inputs.switches.chocks = false;
            }
            self.checklist &= due.is_some() && self.world.player().is_alive();
            self.step_auto_start(due, dt_s);
        }
        let power = self.panel_power();
        self.cockpit.step(&self.places(), power, dt_s as f32);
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
            None | Some(Task::ParkingBrake | Task::Flat) => {
                self.auto_start_s = None;
                self.note = Some(("AUTOMATIC START DONE", NOTE_S));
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
        self.inputs.switches.starter = StarterOrder::None;
    }

    /// What has electrical power in the player's jet.
    pub fn panel_power(&self) -> PanelPower {
        match self.world.player().state.systems.power {
            Power::None => PanelPower::Dark,
            Power::Battery => PanelPower::Battery,
            Power::Full => PanelPower::Full,
        }
    }

    /// State of the jet's systems for their page and lamps.
    pub(super) fn systems_readout(&self) -> SystemsReadout {
        let jet = &self.world.player().state;
        let s = &jet.systems;
        SystemsReadout {
            battery: self.inputs.switches.battery,
            charge: (s.battery_s / BATTERY_S) as f32,
            generator: s.power == Power::Full && !s.emergency,
            emergency: s.emergency,
            pressure: s.pressure as f32,
            starter: s.cranking(),
            hung: jet.engine.hung,
            parking_brake: self.inputs.switches.parking_brake,
            canopy_open: jet.canopy_open as f32,
            hook_down: self.inputs.tailhook_down,
        }
    }

    /// The line of the checklist that is due, while a cold jet is started.
    pub fn due_task(&self) -> Option<DueTask> {
        let task = self.checklist.then(|| self.due()).flatten()?;
        let jet = &self.world.player().state;
        let eye = self.eye.as_ref().filter(|_| self.pointer_free());
        Some(DueTask {
            task,
            hint: task.hint(jet, &self.world.airframe.spec),
            look: eye
                .zip(task.role())
                .and_then(|(e, r)| self.cockpit.way_to(e, r)),
            in_reach: eye.is_some() && task.role().is_some_and(|r| self.cockpit.has(r)),
        })
    }

    /// Labels on the panel: the control that is pointed at, and the one that
    /// the checklist asks for.
    pub fn control_tags(&self) -> Vec<ControlTag> {
        let Some(eye) = self.eye.as_ref().filter(|_| self.pointer_free()) else {
            return Vec::new();
        };
        let wanted = self.due_task().and_then(|d| d.task.role());
        self.cockpit.tags(eye, &self.places(), wanted)
    }
}
