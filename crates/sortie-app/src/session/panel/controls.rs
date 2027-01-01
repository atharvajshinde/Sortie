//! Key-driven cockpit switches and free-pointer panel interaction.

use sortie_input::{ActionFrame, ButtonAction};
use sortie_sim::systems::Switch;

use super::NOTE_S;
use crate::cockpit::{Places, Push, Role};
use crate::session::FlightSession;
use crate::steering::MouseSteering;

/// The answer to every weapon key on a jet without weapons.
pub(super) const UNARMED: &str = "THIS JET IS UNARMED";

/// Shortest time between two notes that the view stays turned, seconds.
const VIEW_NOTE_EVERY_S: f64 = 3.0;
/// The mouse moved this far in vain was meant to steer, pixels.
const STEERS_PX: f32 = 150.0;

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

impl FlightSession {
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
        if pressed(ButtonAction::WingSweep) && self.sweeps() {
            let lever = Switch::WingSweep;
            let stops = lever.stops().unwrap_or(1) as u8;
            p.panel.set(lever, (p.panel.at(lever) + 1) % stops);
            self.cockpit.key_moved(Role::Panel(lever));
            let place = match p.panel.at(lever) {
                1 => "WINGS 15 DEG",
                2 => "WINGS 25 DEG",
                3 => "WINGS 55 DEG",
                4 => "WINGS 67.5 DEG",
                _ => "WINGS AUTO",
            };
            self.set_note(place, NOTE_S, false);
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
        if pressed(ButtonAction::AutoStart) && self.is_exam() {
            self.set_note("NOT IN A CHECK FLIGHT", NOTE_S, false);
        } else if pressed(ButtonAction::AutoStart) && !self.do_step() {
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
            && (self.camera.looks_round() || self.pointer_key.on() != self.wants_pointer())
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
        if !self.pointer_free() {
            self.cockpit.let_go();
        }
    }

    /// Says that the view stays turned, and how to look ahead.
    pub fn say_view_stays(&mut self) {
        self.set_note("VIEW STAYS — TAP FREE LOOK TO LOOK AHEAD", NOTE_S, false);
        self.view_note = (0.0, 0.0);
    }

    /// Says it again to a player who fires or steers with a mouse that does
    /// neither, if only the turned view keeps it from that.
    fn remind_of_view(&mut self) {
        let turned = self.camera.looks_round() && !self.camera.free_look_on();
        let frees_anyway = self.pointer_key.on() != self.wants_pointer();
        if turned && !frees_anyway && self.pointer_free() && self.view_note.0 >= VIEW_NOTE_EVERY_S {
            self.say_view_stays();
        }
    }

    /// Follows a mouse that moves the pointer over no switch, as one does that
    /// is meant to steer.
    pub(in crate::session) fn watch_idle_mouse(&mut self, moved_px: [f32; 2], dt_s: f64) {
        let (since_s, px) = &mut self.view_note;
        *since_s += dt_s;
        let moved = moved_px[0].abs() + moved_px[1].abs();
        *px += moved;
        if self.cockpit.is_hovered() || self.camera.free_look_on() || !self.camera.looks_round() {
            *px = 0.0;
        }
        if moved > 0.0 && *px >= STEERS_PX && self.steering.mode != MouseSteering::Off {
            self.remind_of_view();
        }
    }

    /// Notes where the pointer is, as shares of the window.
    pub fn move_pointer(&mut self, at: [f32; 2]) {
        self.pointer_at = Some(at);
    }

    /// Works the control under the pointer.
    pub fn push_control(&mut self, push: Push) {
        let clicks = matches!(push, Push::Next | Push::Back);
        if clicks && !self.cockpit.is_hovered() {
            // Not a switch, so it was meant for the gun or a missile.
            self.remind_of_view();
        }
        let mut p = self.places();
        self.cockpit.push(push, &mut p);
        self.take_places(&p);
    }

    /// Takes over what the pilot has set by hand, and leaves it to them.
    pub(in crate::session) fn take_places(&mut self, p: &Places) {
        for (s, _) in p.panel.moved_since(&self.inputs.panel) {
            if !s.springs() {
                self.helper.touch(s);
            }
        }
        self.put(p);
    }

    /// Looks for the control under the pointer. Call once the frame's scene
    /// is built.
    pub fn aim_pointer(&mut self) {
        if let Some(tour) = &self.tour {
            self.cockpit.point_at(self.eye.as_ref(), tour.at_hand());
            return;
        }
        // While the mouse turns the view, the middle of it is the pointer.
        let at = if self.camera.uses_mouse() {
            Some([0.5; 2])
        } else {
            self.pointer_at
        };
        let at = at.filter(|_| self.pointer_free());
        self.cockpit.point(self.eye.as_ref(), at);
    }
}
