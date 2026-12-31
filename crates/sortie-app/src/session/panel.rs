//! The flight's side of the cockpit: what its switches read and set, the
//! checklist, and the free pointer.

mod checklist;
mod controls;
mod faults;
mod readouts;
#[cfg(test)]
pub(super) mod tests;

use sortie_core::ramp::LandingLight;
use sortie_render::aircraft::JetLamps;
use sortie_render::cockpit_displays::wheels_missing;
use sortie_sim::fbw::FbwMode;
use sortie_sim::stores::StoreKind;
use sortie_sim::systems::{Handling, Panel, Switch, wanted};

use super::FlightSession;
use crate::cockpit::{Astray, Places};

pub use checklist::DueTask;
#[cfg(test)]
pub(super) use faults::part_name;

/// Seconds a short note stays beside the view.
pub(super) const NOTE_S: f64 = 2.0;

/// Wings swept further than this are too far back to land: between the published
/// angles of 25 and 55 degrees.
const SWEPT_TO_LAND: f64 = 0.25;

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
            most_bombs: 2,
            astray: self.astray(),
        }
    }

    /// Whether nobody else sets this switch.
    pub(super) fn is_own(&self, s: Switch) -> bool {
        self.handling == Handling::Full || self.own.hold(s)
    }

    /// Switches that the pilot must see to. Of those that the helper works
    /// that is only one that the pilot has moved and that stops a start.
    fn astray(&self) -> Astray {
        let (panel, systems) = (&self.inputs.panel, &self.world.player().state.systems);
        let spec = &self.world.airframe.spec.systems;
        let wrong = |counts: &dyn Fn(Switch) -> bool| {
            Switch::ALL.iter().find_map(|&s| {
                if !counts(s) {
                    return None;
                }
                let to = wanted(s, panel, systems, spec)?;
                (to != panel.at(s) && self.cockpit.has_switch(s)).then_some((s, to))
            })
        };
        Astray {
            start: wrong(&Switch::stops_a_start),
            other: wrong(&|s| !s.stops_a_start() && self.is_own(s)),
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

    /// Whether this is a check flight, in which the pilot is alone.
    fn is_exam(&self) -> bool {
        self.mission.as_ref().is_some_and(|m| m.desc.exam)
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

    /// Whether the jet can sweep its wings.
    fn sweeps(&self) -> bool {
        self.world.airframe.spec.aero.sweep.is_some()
    }

    /// The wheels are out to land while the wings are too far back for it.
    fn swept_to_land(&self) -> bool {
        let jet = &self.world.player().state;
        self.sweeps()
            && !jet.gear.weight_on_wheels
            && jet.gear.deploy > 0.5
            && jet.wing_sweep > SWEPT_TO_LAND
    }

    /// The horn that warns of it, in a jet whose pilot can silence it.
    pub(super) fn horn_sounds(&self) -> bool {
        self.cockpit.has_switch(Switch::GearHorn)
            && !self.horn_silent
            && (self.wheels_missing() || self.swept_to_land())
    }
}
