//! Start checklist, helper switches, automatic start, and cockpit control tags.

use sortie_input::ButtonAction;
use sortie_render::ui_overlay::ControlTag;
use sortie_sim::systems::spec::StartMachine;
use sortie_sim::systems::{Groups, Handling, Rules, Switch};

use super::NOTE_S;
use crate::cockpit::{Role, Task};
use crate::session::FlightSession;

/// Seconds between two steps of the automatic start.
const AUTO_STEP_S: f64 = 0.8;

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

impl FlightSession {
    /// The task that is due; `None` once the jet is ready to roll or flies.
    pub(in crate::session) fn due(&self) -> Option<Task> {
        let jet = &self.world.player().state;
        Task::next(&self.places(), jet, &self.world.airframe.spec)
    }

    /// Runs the checklist, the crew and the automatic start, and moves the
    /// panel. Call before the simulation steps.
    pub(in crate::session) fn step_panel(&mut self, dt_s: f64) {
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
            // The automatic start does everything.
            self.helper.leaves = if self.auto_start_s.is_some() {
                Groups::NONE
            } else {
                self.own
            };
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
                self.hint |= p != self.places();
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
    pub(in crate::session) fn release_starter(&mut self) {
        self.inputs.panel.release();
        // Magnets hold the switches of the autopilot while it flies.
        if self.world.player().state.systems.flight.dropped && self.projector.is_none() {
            self.inputs.panel.set(Switch::AutopilotPitch, 0);
            self.inputs.panel.set(Switch::AutopilotRoll, 0);
        }
    }

    /// The line of the checklist that is due, while a cold jet is started.
    pub fn due_task(&self) -> Option<DueTask> {
        if self.is_exam() {
            return None;
        }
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
        if self.tour.is_some() {
            // A tour shows where its own hand is, not what the checklist wants.
            return (self.eye.as_ref())
                .map(|eye| self.cockpit.tags(eye, &self.places(), None))
                .unwrap_or_default();
        }
        let Some(eye) = self.eye.as_ref().filter(|_| self.pointer_free()) else {
            return Vec::new();
        };
        let wanted = self.due_task().and_then(|d| d.role);
        self.cockpit.tags(eye, &self.places(), wanted)
    }
}
