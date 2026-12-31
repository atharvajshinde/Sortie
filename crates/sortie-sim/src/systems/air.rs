//! Air from the engines: cabin pressure, cooling, oxygen, suit, and the ice
//! and fog that come without it.

use super::electrics::{Electrics, Place};
use super::faults::{Faults, Part};
use super::panel::{Panel, Switch};
use super::spec::{AirSpec, Device, OxygenSource};
use crate::atmosphere::{AtmosphereSample, P0_PA};
use crate::propulsion::EngineState;

/// Core speed from which an engine gives enough air (estimated).
const BLEED_N2: f64 = 0.50;
/// Seconds in which the cabin takes on its pressure, loses it through the
/// seals without new air, and loses it through the dump valve (estimated).
const FILL_S: f64 = 4.0;
const SEEP_S: f64 = 60.0;
const DUMP_S: f64 = 2.0;
/// Share of the cabin pressure lost per second that fills it with fog, and
/// seconds until the fog has gone (estimated).
const FOG_PER_S: f64 = 0.04;
const FOG_S: f64 = 12.0;
/// Air outside below which an unheated canopy fogs over, °C (estimated).
const COLD_C: f64 = -20.0;
/// Seconds that avionics bear without cooling, and need to cool (estimated).
const HOT_S: f64 = 300.0;
const COOL_S: f64 = 60.0;
/// Airspeed from which the ram air door cools them (estimated).
const RAM_MPS: f64 = 100.0;
/// Seconds for ice to cover an engine's inlet and the windscreen, a probe, and
/// for heat to melt it (estimated).
const ICE_S: f64 = 60.0;
const PROBE_ICE_S: f64 = 25.0;
const MELT_S: f64 = 10.0;
/// Clouds make ice between these temperatures, °C (estimated).
const ICING_C: (f64, f64) = (-25.0, 0.0);
/// Hours that a litre of liquid oxygen lasts on the normal mixture, and how
/// much faster pure oxygen empties it (estimated).
const HOURS_PER_LITRE: f64 = 1.0;
const PURE: f64 = 2.5;
/// Cabin height up to which a mask with oxygen is enough, m (estimated).
const MASK_CEILING_M: f64 = 12_000.0;
/// Seconds that a pilot stays conscious without oxygen at a given altitude in
/// metres (18,000, 25,000, 30,000 and 40,000 ft match standard time-of-useful-
/// consciousness tables; intermediate values are interpolated/estimated).
const CONSCIOUS_S: [(f64, f64); 7] = [
    (3_700.0, 14_400.0),
    (5_486.0, 1_500.0),
    (6_706.0, 600.0),
    (7_620.0, 240.0),
    (9_144.0, 90.0),
    (10_668.0, 45.0),
    (12_192.0, 18.0),
];
/// Seconds in which oxygen brings a pilot back (estimated).
const RECOVER_S: f64 = 15.0;

/// Places of [`Switch::AirSource`].
const SOURCE_NORMAL: u8 = 1;
const SOURCE_DUMP: u8 = 2;
const SOURCE_RAM: u8 = 3;
/// Place of the engines' anti-ice that lets them freeze.
pub(super) const ANTI_ICE_OFF: u8 = 2;

/// Live state of the air and oxygen systems.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AirState {
    /// Pressure in the cabin; `None` until the first step.
    pub(super) cabin_pa: Option<f64>,
    /// Fog on the inside of the canopy, `0.0..=1.0`.
    pub fog: f64,
    /// Heat of the avionics; at 1 they shut down.
    pub(super) heat: f64,
    /// They have shut down.
    pub hot: bool,
    /// Liquid oxygen used up, `0.0..=1.0`.
    pub oxygen_used: f64,
    /// Seconds taken from the emergency bottle.
    pub(super) emergency_used_s: f64,
    /// The usual supply works, whatever the emergency lever does.
    pub supplied: bool,
    /// The mask gives oxygen.
    pub breathes: bool,
    /// Lack of oxygen: 1 is unconscious.
    pub hypoxia: f64,
    /// The suit has air against G.
    pub suit: bool,
    /// How much too warm or too cold it is, `0.0..=1.0`.
    pub suit_uneasy: f64,
    /// The jet is in a cloud; set by the world before each step.
    pub in_cloud: bool,
    /// Ice at the inlets of the engines, `0.0..=1.0`.
    pub engine_ice: [f64; 2],
    /// Ice on the probes.
    pub probe_ice: f64,
    /// Ice on the windscreen.
    pub glass_ice: f64,
}

impl Default for AirState {
    fn default() -> Self {
        Self {
            cabin_pa: None,
            fog: 0.0,
            heat: 0.0,
            hot: false,
            oxygen_used: 0.0,
            emergency_used_s: 0.0,
            supplied: true,
            breathes: true,
            hypoxia: 0.0,
            suit: true,
            suit_uneasy: 0.0,
            in_cloud: false,
            engine_ice: [0.0; 2],
            probe_ice: 0.0,
            glass_ice: 0.0,
        }
    }
}

/// Seconds that a pilot without oxygen keeps their wits at this height; `None`
/// where they need none.
fn conscious_s(altitude_m: f64) -> Option<f64> {
    if altitude_m < CONSCIOUS_S[0].0 {
        return None;
    }
    let pair = CONSCIOUS_S.windows(2).find(|w| altitude_m < w[1].0);
    Some(pair.map_or(CONSCIOUS_S[CONSCIOUS_S.len() - 1].1, |w| {
        let share = (altitude_m - w[0].0) / (w[1].0 - w[0].0);
        w[0].1 * (w[1].1 / w[0].1).powf(share)
    }))
}

impl AirState {
    /// Height at which the air outside is as thin as in the cabin.
    pub fn cabin_altitude_m(&self) -> f64 {
        self.cabin_pa.map_or(0.0, |pa| {
            44_330.0 * (1.0 - (pa / P0_PA).powf(0.190_3)).max(0.0)
        })
    }

    /// Follows switches, engines and height for one step.
    pub(super) fn step(
        &mut self,
        spec: &AirSpec,
        (panel, electrics, faults): (&Panel, &Electrics, &Faults),
        engines: &[EngineState],
        at: &Place,
        dt_s: f64,
    ) {
        let outside = AtmosphereSample::at_altitude(at.altitude_m);
        let outside_c = outside.temperature_k - 273.15;
        let source = panel.at(Switch::AirSource);
        let bleed = engines.iter().any(|e| e.running && e.n2 >= BLEED_N2);
        // In automatic the flow does not follow the knob down to nothing.
        let least = if panel.on(Switch::AirMode) { 0.0 } else { 0.5 };
        let flow = f64::from(panel.knob(Switch::AirFlow)).max(least);
        let flows = bleed
            && source == SOURCE_NORMAL
            && electrics.powers(Device::CabinAir)
            && !faults.has(Part::Cooling)
            && flow > 0.1;

        self.step_cabin(spec, panel, (outside.pressure_pa, flows, flow), dt_s);
        self.step_fog(panel, at.airborne && outside_c < COLD_C, flows, dt_s);

        let ram = source == SOURCE_RAM && at.airspeed_mps > RAM_MPS;
        let warms = at.airborne && !flows && !ram && electrics.powers(Device::Displays);
        let way = if warms { dt_s / HOT_S } else { -dt_s / COOL_S };
        self.heat = (self.heat + way).clamp(0.0, 1.0);
        self.hot = self.heat >= 1.0 || (self.hot && self.heat > 0.5);

        self.suit = bleed && !panel.on(Switch::SuitSupply);
        let off = (f64::from(panel.knob(Switch::SuitTemperature)) - 0.5).abs();
        self.suit_uneasy = if off < 0.2 { 0.0 } else { (off - 0.2) / 0.3 };
        let generates = bleed && electrics.powers(Device::CabinAir);
        let whole = !faults.has(Part::Oxygen);
        self.step_oxygen(spec, panel, (generates, whole), dt_s);
        self.step_ice((panel, electrics), engines, outside_c, dt_s);
    }

    fn step_cabin(
        &mut self,
        spec: &AirSpec,
        panel: &Panel,
        (outside_pa, flows, flow): (f64, bool, f64),
        dt_s: f64,
    ) {
        let kept_pa = AtmosphereSample::at_altitude(spec.cabin_altitude_m)
            .pressure_pa
            .min(outside_pa + spec.max_difference_pa)
            .max(outside_pa);
        let was = self
            .cabin_pa
            .unwrap_or(if flows { kept_pa } else { outside_pa });
        let source = panel.at(Switch::AirSource);
        let dumps =
            panel.on(Switch::CabinPressure) || source == SOURCE_DUMP || source == SOURCE_RAM;
        let (target, over_s) = if dumps {
            (outside_pa, DUMP_S)
        } else if flows {
            (kept_pa, FILL_S / flow)
        } else {
            (outside_pa, SEEP_S)
        };
        // A valve lets out more than the shell bears, and air comes in where
        // it is thinner inside.
        let now = (was + (target - was) * (1.0 - (-dt_s / over_s).exp()))
            .clamp(outside_pa, outside_pa + spec.max_difference_pa);
        if (was - now) / was > FOG_PER_S * dt_s {
            self.fog = 1.0;
        }
        self.cabin_pa = Some(now);
    }

    fn step_fog(&mut self, panel: &Panel, cold: bool, flows: bool, dt_s: f64) {
        let defog = f64::from(panel.knob(Switch::CanopyDefog));
        let warm = f64::from(panel.knob(Switch::AirTemperature));
        // Cold glass takes the damp of the breath without warm, dry air. Cold
        // air keeps it clear only with the defogger at full.
        let blind = cold && (!flows || (warm < 0.1 && defog < 0.9));
        let floor = if blind { 0.5 } else { 0.0 };
        if self.fog < floor {
            self.fog = (self.fog + dt_s / 120.0).min(floor);
        } else {
            self.fog = (self.fog - (0.5 + defog) * dt_s / FOG_S).max(floor);
        }
    }

    fn step_oxygen(
        &mut self,
        spec: &AirSpec,
        panel: &Panel,
        (generates, whole): (bool, bool),
        dt_s: f64,
    ) {
        let open = !panel.on(Switch::OxygenSupply);
        self.supplied = open
            && whole
            && match spec.oxygen {
                OxygenSource::Liquid { litres } => {
                    let faster = if panel.on(Switch::OxygenDiluter) {
                        1.0
                    } else {
                        PURE
                    };
                    let used = faster * dt_s / (litres * HOURS_PER_LITRE * 3600.0);
                    self.oxygen_used = (self.oxygen_used + used).min(1.0);
                    self.oxygen_used < 1.0
                }
                OxygenSource::Generator => {
                    generates
                        && !panel.on(Switch::OxygenGenerator)
                        && !panel.on(Switch::OxygenMaster)
                        && panel.knob(Switch::OxygenFlow) > 0.1
                }
            };
        let bottle = !panel.on(Switch::OxygenEmergency) && self.emergency_left_s(spec) > 0.0;
        if bottle {
            self.emergency_used_s += dt_s;
        }
        self.breathes = self.supplied || bottle;
        // Above the ceiling even pure oxygen is too thin.
        let felt_m = if self.breathes {
            self.cabin_altitude_m() - MASK_CEILING_M + CONSCIOUS_S[0].0
        } else {
            self.cabin_altitude_m()
        };
        self.hypoxia = match conscious_s(felt_m) {
            Some(lasts_s) => (self.hypoxia + dt_s / lasts_s).min(1.0),
            None => (self.hypoxia - dt_s / RECOVER_S).max(0.0),
        };
    }

    fn step_ice(
        &mut self,
        (panel, electrics): (&Panel, &Electrics),
        engines: &[EngineState],
        outside_c: f64,
        dt_s: f64,
    ) {
        let ices = self.in_cloud && outside_c > ICING_C.0 && outside_c < ICING_C.1;
        let freeze = |ice: &mut f64, heated: bool, over_s: f64| {
            if heated || outside_c >= ICING_C.1 {
                *ice = (*ice - dt_s / MELT_S).max(0.0);
            } else if ices {
                *ice = (*ice + dt_s / over_s).min(1.0);
            }
        };
        for (side, (ice, e)) in self.engine_ice.iter_mut().zip(engines).enumerate() {
            let heated = e.running && panel.at(Switch::anti_ice(side)) != ANTI_ICE_OFF;
            freeze(ice, heated, ICE_S);
        }
        let heaters = electrics.powers(Device::Heaters);
        let probes = heaters && !panel.on(Switch::ProbeHeat);
        freeze(&mut self.probe_ice, probes, PROBE_ICE_S);
        let glass = heaters && panel.on(Switch::WindshieldHeat);
        freeze(&mut self.glass_ice, glass, ICE_S);
    }

    /// Seconds left in the emergency bottle.
    pub fn emergency_left_s(&self, spec: &AirSpec) -> f64 {
        (spec.emergency_oxygen_s - self.emergency_used_s).max(0.0)
    }

    /// Share of the airspeed that iced probes still tell.
    pub fn probe_share(&self) -> f64 {
        1.0 - 0.8 * self.probe_ice
    }

    /// How much of the view fog and ice take, `0.0..=1.0`.
    pub fn blind(&self) -> f64 {
        self.fog.max(0.8 * self.glass_ice)
    }

    /// The ground crew fills the oxygen.
    pub fn refill(&mut self) {
        (self.oxygen_used, self.emergency_used_s) = (0.0, 0.0);
    }
}
