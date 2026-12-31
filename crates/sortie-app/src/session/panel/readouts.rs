//! Electrical power, lights, engine gauges, radios, HUD pages, and systems readouts.

use sortie_audio::radio::{Topic, Voice};
use sortie_core::ramp::LandingLight;
use sortie_render::aircraft::{CabinLights, JetLamps};
use sortie_render::avionics::{
    EngineReadout, MOST_ENGINES, OxygenReadout, PageText, PanelPower, SystemsReadout,
};
use sortie_sim::propulsion::EngineState;
use sortie_sim::stores::StoreKind;
use sortie_sim::systems::spec::{Consumer, Device, PowerSource};
use sortie_sim::systems::{
    BATTERY_S, LINES, Lateral, Page, Power, Radios, Source, Speaker, Switch, Vertical,
};

use super::{lamps_of, nose_lamp};
use crate::radio::JetSays;
use crate::session::FlightSession;
use crate::session::procedures::Procedure;

/// Flares of which the jet says that few are left.
const FEW_FLARES: u16 = 10;

impl FlightSession {
    /// Whether a device of the player's jet has power.
    pub(in crate::session) fn powers(&self, device: Device) -> bool {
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
    pub(in crate::session) fn jet_lamps(&self) -> JetLamps {
        lamps_of(&self.inputs.panel)
    }

    /// The lights in the cockpit.
    pub(in crate::session) fn cabin_lights(&self) -> CabinLights {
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
    pub(in crate::session) fn engine_readouts(&self) -> [Option<EngineReadout>; 2] {
        let (banks, count) = self.world.player().state.banks();
        std::array::from_fn(|side| (side < count).then(|| self.read_engine(&banks[side], side)))
    }

    /// The gauges of every single engine, if the aircraft has more than two.
    pub(in crate::session) fn single_engines(&self) -> [Option<EngineReadout>; MOST_ENGINES] {
        let jet = &self.world.player().state;
        let Some(many) = &jet.multi else {
            return [None; MOST_ENGINES];
        };
        std::array::from_fn(|i| {
            let e = jet.engines().get(i)?;
            Some(self.read_engine(e, usize::from(many.arms()[i] > 0.0)))
        })
    }

    /// What the gauges show for `e`, on this side of the jet.
    fn read_engine(&self, e: &EngineState, side: usize) -> EngineReadout {
        let me = self.world.player();
        let jet = &me.state;
        let worst = jet.worst_engine_health();
        EngineReadout {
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
        }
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
        let twin = spec.systems.engines() == 2;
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
    pub(in crate::session) fn helmet_volume(&self) -> f32 {
        let panel = &self.inputs.panel;
        panel.knob(Switch::IntercomVolume) * panel.knob(Switch::MasterVolume)
    }

    /// Loudness of the letters that a beacon sends at this moment.
    pub(in crate::session) fn beacon_loudness(&self) -> f32 {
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
    pub(in crate::session) fn landing_needles(&self) -> Option<[Option<f32>; 2]> {
        let nav = &self.world.nav;
        let l = nav
            .heard_landing
            .filter(|_| nav.source == Source::Landing)?;
        Some([Some(l.localizer as f32), l.glide.map(|g| g as f32)])
    }

    /// The page that the up-front keys have opened.
    pub(in crate::session) fn page_text(&self) -> Option<PageText> {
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
    pub(in crate::session) fn autopilot_text(&self) -> &'static str {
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

    pub(in crate::session) fn systems_readout(&self) -> SystemsReadout {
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
            engine_backup: (0..jet.banks().1).any(|i| s.care.backup[i]),
            engine_stalls: (0..jet.banks().1).any(|i| s.care.stalled(i)),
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
}
