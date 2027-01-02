//! External stores: what hangs on which station, what it weighs and drags,
//! and which one leaves next.
//!
//! Positions in the data file are in the model's axes (`+X` port, `+Y` up,
//! `+Z` nose), because the model defines the hardpoints; [`Slot::pos_body_m`]
//! is in body FRD axes like the rest of the simulation.

use std::path::Path;

use glam::DVec3;
use serde::{Deserialize, Serialize};

pub use sortie_core::stores::{MissileMake, StoreKind};

use crate::SimError;
use crate::aircraft::{AircraftSpec, AircraftState};
use crate::bays::BaySpec;
use crate::echo::EchoSpec;
use crate::systems::MAX_EXTERNAL;
use crate::systems::spec::FuelSpec;

/// Mass and carried drag of one kind of store.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StoreSpec {
    /// Which store.
    pub kind: StoreKind,
    /// Model in `data/stores` where it is not the usual one of the kind.
    #[serde(default)]
    pub part: Option<String>,
    /// Mass in kg, of a tank without its fuel.
    pub mass_kg: f64,
    /// Drag area (coefficient times area) while carried, subsonic, in m^2.
    pub drag_area_m2: f64,
    /// The airframe's own mass and drag have it in them already, so that the
    /// jet changes only when it leaves.
    #[serde(default)]
    pub counted: bool,
    /// Citation.
    pub source: String,
    /// True if any value is an estimate.
    pub estimated: bool,
}

/// The cannon of a jet, where it is not the F-16C's.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GunFit {
    /// What it is called.
    pub name: String,
    /// Rounds in a full drum.
    pub rounds: u16,
    /// Its rate beside 6,000 rounds a minute.
    pub rate: f64,
    /// Energy of one hit beside a 20 mm round.
    #[serde(default = "one")]
    pub punch: f64,
    /// Citation.
    pub source: String,
    /// True if any value is an estimate.
    pub estimated: bool,
}

const fn one() -> f64 {
    1.0
}

/// Station on the airframe, in model axes.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Hardpoint {
    /// Number in the model's `hardpoint_<id>` empty.
    pub id: u8,
    /// Position in model axes, metres.
    pub pos_m: [f64; 3],
}

/// One store in a loadout.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Mount {
    /// Which store.
    pub kind: StoreKind,
    /// Station it hangs from.
    pub hardpoint: u8,
    /// Centre of the store relative to the station, model axes, metres.
    pub offset_m: [f64; 3],
}

/// Pylon or rack that a loadout bolts on and keeps in flight.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RackSpec {
    /// Name of its model in `data/stores`.
    pub part: String,
    /// Station at the model's origin.
    pub hardpoint: u8,
    /// Mass in kg.
    pub mass_kg: f64,
    /// Drag area in m^2.
    pub drag_area_m2: f64,
}

/// Named set of stores.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Loadout {
    /// Identifier for the command line.
    pub id: String,
    /// What the menu shows.
    pub name: String,
    /// Stores besides the wingtip AIM-9Ms, in release order.
    pub mounts: Vec<Mount>,
    /// Racks by part name.
    pub racks: Vec<String>,
}

/// Every station, store and loadout of one aircraft type.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StoresSpec {
    /// The jet carries nothing that fires or drops: no cannon, no stations, not
    /// even the AIM-9Ms below, and no flares.
    #[serde(default)]
    pub unarmed: bool,
    /// It drops bombs and flares, but has no cannon and no AIM-9Ms,
    /// and its balance moves as the bombs leave.
    #[serde(default)]
    pub bombs_only: bool,
    /// Whose missiles it fires.
    #[serde(default)]
    pub missiles: MissileMake,
    /// Where the two AIM-9Ms of every flight hang: the port one, model axes.
    pub pair_pos_m: (f64, f64, f64),
    /// Whether the aircraft model has that pair already.
    pub pair_in_model: bool,
    /// Bays inside the body that hold every store; most jets have none.
    #[serde(default)]
    pub bays: Option<BaySpec>,
    /// How it echoes a radar; an ordinary jet names nothing.
    #[serde(default)]
    pub radar_echo: Option<EchoSpec>,
    /// Its cannon; the F-16C names none.
    #[serde(default)]
    pub gun: Option<GunFit>,
    /// Hinge of a probe that swings out for refuelling, model axes.
    #[serde(default)]
    pub probe_m: Option<(f64, f64, f64)>,
    /// Stations.
    pub hardpoints: Vec<Hardpoint>,
    /// Store data.
    pub stores: Vec<StoreSpec>,
    /// Racks.
    pub racks: Vec<RackSpec>,
    /// Loadouts in menu order.
    pub loadouts: Vec<Loadout>,
}

impl StoresSpec {
    /// Loads and validates `stores.ron`.
    pub fn load(path: &Path) -> Result<Self, SimError> {
        let text = std::fs::read_to_string(path).map_err(|source| SimError::Io {
            path: path.to_path_buf(),
            source,
        })?;
        let spec: Self = ron::from_str(&text).map_err(|e| SimError::Parse {
            path: path.to_path_buf(),
            message: e.to_string(),
        })?;
        spec.validate().map_err(SimError::Invalid)?;
        Ok(spec)
    }

    fn validate(&self) -> Result<(), String> {
        if self.loadouts.is_empty() {
            return Err("no loadouts".to_owned());
        }
        if self.unarmed
            && !(self.hardpoints.is_empty()
                && self.stores.is_empty()
                && self.racks.is_empty()
                && self.bays.is_none()
                && self.loadouts.len() == 1)
        {
            return Err("an unarmed jet has stations, stores or loadouts".to_owned());
        }
        for l in &self.loadouts {
            // Slots are bits of a `u32`; the first two are the wingtips.
            if l.mounts.len() > 14 {
                return Err(format!("loadout `{}` has too many stores", l.id));
            }
            for m in &l.mounts {
                if self.hardpoint(m.hardpoint).is_none() || self.store(m.kind).is_none() {
                    return Err(format!("loadout `{}` has an unknown mount {m:?}", l.id));
                }
            }
            for r in &l.racks {
                let known = self
                    .rack(r)
                    .is_some_and(|r| self.hardpoint(r.hardpoint).is_some());
                if !known {
                    return Err(format!("loadout `{}` has an unknown rack `{r}`", l.id));
                }
            }
        }
        if self
            .bays
            .is_some_and(|b| !(0.05..=30.0).contains(&b.travel_s))
        {
            return Err("bay doors must take a sensible time".to_owned());
        }
        if self.radar_echo.as_ref().is_some_and(|e| !e.is_sane()) {
            return Err("radar echoes must be positive".to_owned());
        }
        if (self.gun.as_ref()).is_some_and(|g| {
            g.rounds == 0 || !(0.1..=2.0).contains(&g.rate) || !(0.1..=5.0).contains(&g.punch)
        }) {
            return Err("the gun's rounds, rate or punch make no sense".to_owned());
        }
        let sane = |m: f64, d: f64| m >= 0.0 && m.is_finite() && d >= 0.0 && d.is_finite();
        if !self.stores.iter().all(|s| sane(s.mass_kg, s.drag_area_m2))
            || !self.racks.iter().all(|r| sane(r.mass_kg, r.drag_area_m2))
        {
            return Err("store masses and drag areas must not be negative".to_owned());
        }
        Ok(())
    }

    /// Slot of the first store of a loadout.
    fn first_slot(&self) -> u8 {
        if self.bombs_only { 0 } else { WINGTIP_SLOTS }
    }

    fn hardpoint(&self, id: u8) -> Option<DVec3> {
        self.hardpoints
            .iter()
            .find(|h| h.id == id)
            .map(|h| DVec3::from_array(h.pos_m))
    }

    pub fn store(&self, kind: StoreKind) -> Option<&StoreSpec> {
        self.stores.iter().find(|s| s.kind == kind)
    }

    fn rack(&self, part: &str) -> Option<&RackSpec> {
        self.racks.iter().find(|r| r.part == part)
    }

    /// Position in the list of the loadout called `id`.
    pub fn find(&self, id: &str) -> Option<usize> {
        self.loadouts.iter().position(|l| l.id == id)
    }

    /// Everything that loadout `index` bolts on, for drawing: model name,
    /// position in model axes, and the slot whose store it is (`None` for a
    /// rack, which stays).
    pub fn parts(&self, index: usize) -> Vec<(String, DVec3, Option<u8>)> {
        let Some(l) = self.loadouts.get(index) else {
            return Vec::new();
        };
        let racks = l.racks.iter().filter_map(|r| self.rack(r)).filter_map(|r| {
            self.hardpoint(r.hardpoint)
                .map(|p| (r.part.clone(), p, None))
        });
        let mounts = l
            .mounts
            .iter()
            .zip(self.first_slot()..)
            // The F-16C's model has its wing tanks already: no part.
            .filter(|(m, _)| {
                self.store(m.kind)
                    .is_none_or(|s| s.part.as_deref() != Some(""))
            })
            .filter_map(|(m, slot)| {
                let p = self.hardpoint(m.hardpoint)? + DVec3::from_array(m.offset_m);
                let part = self.store(m.kind).and_then(|s| s.part.as_deref());
                Some((part.unwrap_or(m.kind.part()).to_owned(), p, Some(slot)))
            });
        // The first slot is the starboard one, on the model's -X side.
        let (x, y, z) = self.pair_pos_m;
        let pair = [(-x, 0), (x, 1)]
            .into_iter()
            .filter(|_| !self.pair_in_model && !self.unarmed && !self.bombs_only)
            .map(|(x, slot)| {
                let kind = StoreKind::Aim9m;
                let own = self.store(kind).and_then(|s| s.part.as_deref());
                let part = own.unwrap_or(kind.part()).to_owned();
                (part, DVec3::new(x, y, z), Some(slot))
            });
        let probe = (self.probe_m.iter())
            .map(|&(x, y, z)| ("probe".to_owned(), DVec3::new(x, y, z), Some(PROBE_SLOT)));
        pair.chain(racks).chain(mounts).chain(probe).collect()
    }
}

/// Stands for the refuelling probe among the slots of [`StoresSpec::parts`].
pub const PROBE_SLOT: u8 = 31;

/// Wingtip AIM-9Ms, which are part of the aircraft model: slots 0 and 1.
const WINGTIP_SLOTS: u8 = 2;
/// Their centre on the F-16C, body FRD metres, starboard.
const WINGTIP_BODY_M: DVec3 = DVec3::new(-1.3, 4.815, 0.11);
/// Mass of an AIM-9M, kg (USAF fact sheet).
const AIM9M_MASS_KG: f64 = 85.3;

/// One store position on a particular aircraft.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Slot {
    /// What hangs, or hung, here.
    pub kind: StoreKind,
    /// Centre of the store in body FRD axes, metres.
    pub pos_body_m: DVec3,
    /// False once it has left.
    pub loaded: bool,
    /// Its hook does not open: only the second way gets it off.
    pub hung: bool,
    mass_kg: f64,
    drag_area_m2: f64,
}

/// Stores of one aircraft.
#[derive(Debug, Clone, PartialEq)]
pub struct StoresState {
    slots: Vec<Slot>,
    /// Index of the loadout in [`StoresSpec::loadouts`]; `None` for the bare
    /// wingtip pair.
    pub loadout: Option<usize>,
    /// What the jet's own `default_stores_mass_kg` counts of these.
    counted_mass_kg: f64,
    rack_mass_kg: f64,
    rack_drag_area_m2: f64,
    /// What the airframe's own drag table has of these.
    counted_drag_area_m2: f64,
    /// Its weight is felt where it hangs.
    moves_balance: bool,
    /// The first two slots are wingtip rails.
    has_rails: bool,
}

impl Default for StoresState {
    fn default() -> Self {
        // The starboard rail fires first, as the model expects.
        let tip = |side: f64| Slot {
            kind: StoreKind::Aim9m,
            pos_body_m: WINGTIP_BODY_M * DVec3::new(1.0, side, 1.0),
            loaded: true,
            hung: false,
            mass_kg: AIM9M_MASS_KG,
            drag_area_m2: 0.0,
        };
        Self {
            slots: vec![tip(1.0), tip(-1.0)],
            loadout: None,
            counted_mass_kg: f64::from(WINGTIP_SLOTS) * AIM9M_MASS_KG,
            rack_mass_kg: 0.0,
            rack_drag_area_m2: 0.0,
            counted_drag_area_m2: 0.0,
            moves_balance: false,
            has_rails: true,
        }
    }
}

impl StoresState {
    /// Those of an unarmed jet.
    pub fn none() -> Self {
        Self {
            slots: Vec::new(),
            loadout: None,
            counted_mass_kg: 0.0,
            rack_mass_kg: 0.0,
            rack_drag_area_m2: 0.0,
            counted_drag_area_m2: 0.0,
            moves_balance: false,
            has_rails: false,
        }
    }

    /// Full stores of loadout `index`; the wingtip pair if there is none such.
    pub fn new(spec: &StoresSpec, index: usize) -> Self {
        if spec.unarmed {
            return Self::none();
        }
        let mut s = if spec.bombs_only {
            Self {
                moves_balance: true,
                ..Self::none()
            }
        } else {
            Self::default()
        };
        let (x, y, z) = spec.pair_pos_m;
        for (slot, side) in s.slots.iter_mut().zip([1.0, -1.0]) {
            slot.pos_body_m = DVec3::new(z, side * x, -y);
            if let Some(own) = spec.store(slot.kind) {
                s.counted_mass_kg += own.mass_kg - slot.mass_kg;
                slot.mass_kg = own.mass_kg;
            }
        }
        let Some(l) = spec.loadouts.get(index) else {
            return s;
        };
        s.loadout = Some(index);
        for m in &l.mounts {
            if let (Some(at), Some(store)) = (spec.hardpoint(m.hardpoint), spec.store(m.kind)) {
                let p = at + DVec3::from_array(m.offset_m);
                s.slots.push(Slot {
                    kind: m.kind,
                    pos_body_m: DVec3::new(p.z, -p.x, -p.y),
                    loaded: true,
                    hung: false,
                    mass_kg: store.mass_kg,
                    drag_area_m2: store.drag_area_m2,
                });
                if store.counted {
                    s.counted_mass_kg += store.mass_kg;
                    s.counted_drag_area_m2 += store.drag_area_m2;
                }
            }
        }
        for r in l.racks.iter().filter_map(|r| spec.rack(r)) {
            s.rack_mass_kg += r.mass_kg;
            s.rack_drag_area_m2 += r.drag_area_m2;
        }
        s
    }

    /// Every position, loaded or not.
    pub fn slots(&self) -> &[Slot] {
        &self.slots
    }

    /// How many of `kind` are left.
    pub fn count(&self, kind: StoreKind) -> u8 {
        let n = self.slots.iter().filter(|s| s.loaded && s.kind == kind);
        n.count() as u8
    }

    /// How many of `kind` have left.
    pub fn used(&self, kind: StoreKind) -> u8 {
        let n = self.slots.iter().filter(|s| !s.loaded && s.kind == kind);
        n.count() as u8
    }

    /// Wingtip rails that are empty, 0 to 2.
    pub fn wingtips_empty(&self) -> u8 {
        if !self.has_rails {
            return 0;
        }
        let tips = self.slots.iter().take(usize::from(WINGTIP_SLOTS));
        tips.filter(|s| !s.loaded).count() as u8
    }

    /// Bit per slot, set once its store has left.
    pub fn gone_mask(&self) -> u32 {
        let bits = self.slots.iter().enumerate();
        bits.fold(0, |m, (i, s)| m | (u32::from(!s.loaded) << i))
    }

    /// Marks each slot loaded or empty according to `mask` (bit `i` set means
    /// slot `i` has left).
    pub fn set_gone_mask(&mut self, mask: u32) {
        for (i, slot) in self.slots.iter_mut().enumerate() {
            slot.loaded = (mask >> i) & 1 == 0;
        }
    }

    /// Which of the external tanks of `spec` hang on the jet.
    fn tanks(&self, spec: &FuelSpec) -> [bool; MAX_EXTERNAL] {
        let mut on = [false; MAX_EXTERNAL];
        for (on, t) in on.iter_mut().zip(&spec.external) {
            *on = (self.slots.iter()).any(|s| {
                s.loaded
                    && match s.kind {
                        StoreKind::CentreTank => t.at_m.1 == 0.0,
                        StoreKind::WingTank => t.at_m.1 * s.pos_body_m.y > 0.0,
                        _ => false,
                    }
            });
        }
        on
    }

    /// What the tanks that hang on the jet hold when full, kg.
    pub fn tank_fuel_kg(&self, spec: &FuelSpec) -> f64 {
        (spec.external.iter().zip(self.tanks(spec)))
            .filter_map(|(t, on)| on.then_some(t.capacity_kg))
            .sum()
    }

    /// Gives `state` the mass and drag of what is on now. A tank that has left
    /// took its fuel along; a new one is empty.
    pub fn apply(&self, spec: &AircraftSpec, state: &mut AircraftState) {
        let fuel = &spec.systems.fuel;
        let lost_kg = state.systems.fuel.fit(fuel, self.tanks(fuel));
        if lost_kg > 0.0 {
            state.fuel_kg = (state.fuel_kg - lost_kg).max(0.0);
        }
        state.stores_mass_kg = spec.mass.default_stores_mass_kg + self.extra_mass_kg();
        state.stores_drag_area_m2 = self.drag_area_m2();
        state.stores_ahead_kg_m = self.ahead_kg_m();
    }

    /// Takes the next `kind` whose hook opens off its station and returns
    /// where it hung.
    pub fn release(&mut self, kind: StoreKind) -> Option<Slot> {
        let i = self.next(kind, false)?;
        self.take(i)
    }

    /// Slot of the next `kind` to leave. The `second` way opens those that
    /// hang, and begins with them.
    pub fn next(&self, kind: StoreKind, second: bool) -> Option<usize> {
        let find = |hung: bool| {
            let mut all = self.slots.iter();
            all.position(|s| s.loaded && s.kind == kind && s.hung == hung)
        };
        let stuck = if second { find(true) } else { None };
        stuck.or_else(|| find(false))
    }

    /// Takes what is in slot `i` off, whatever holds it.
    pub fn take(&mut self, i: usize) -> Option<Slot> {
        let slot = self.slots.get_mut(i).filter(|s| s.loaded)?;
        (slot.loaded, slot.hung) = (false, false);
        Some(*slot)
    }

    /// The hook of slot `i` will not open.
    pub fn hang(&mut self, i: usize) {
        if let Some(s) = self.slots.get_mut(i) {
            s.hung = s.loaded;
        }
    }

    /// Empties stations until at most `most` of `kind` are left, for
    /// missions that hand out fewer.
    pub fn limit(&mut self, kind: StoreKind, most: u8) {
        while self.count(kind) > most {
            if self.next(kind, true).and_then(|i| self.take(i)).is_none() {
                return;
            }
        }
    }

    /// Mass of what is on now minus that of two wingtip AIM-9Ms, which the
    /// aircraft's default stores mass already counts. Negative once those
    /// are gone.
    pub fn extra_mass_kg(&self) -> f64 {
        let on: f64 = self
            .slots
            .iter()
            .filter(|s| s.loaded)
            .map(|s| s.mass_kg)
            .sum();
        on + self.rack_mass_kg - self.counted_mass_kg
    }

    /// Moment of what hangs ahead of the balance point, kg m; only a bomber
    /// feels it.
    fn ahead_kg_m(&self) -> f64 {
        if !self.moves_balance {
            return 0.0;
        }
        let on = self.slots.iter().filter(|s| s.loaded);
        on.map(|s| s.mass_kg * s.pos_body_m.x).sum()
    }

    /// Subsonic drag area beyond the airframe's own, m^2; below zero once
    /// something has left that the airframe's own has in it.
    pub fn drag_area_m2(&self) -> f64 {
        let on = self.slots.iter().filter(|s| s.loaded);
        on.map(|s| s.drag_area_m2).sum::<f64>() + self.rack_drag_area_m2 - self.counted_drag_area_m2
    }
}

/// Growth of carried-store drag through the transonic range (estimate, after
/// the shape of the airframe's own wave drag).
pub fn mach_drag_factor(mach: f64) -> f64 {
    let t = ((mach - 0.85) / 0.25).clamp(0.0, 1.0);
    1.0 + 1.1 * t * t * (3.0 - 2.0 * t)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::SIM_DT_S;
    use crate::aircraft::{ControlInputs, step_aircraft};

    pub(crate) fn f16c() -> StoresSpec {
        let p = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/aircraft/f16c/stores.ron");
        StoresSpec::load(&p).expect("stores.ron loads")
    }

    pub(crate) fn loadout(id: &str) -> StoresState {
        let spec = f16c();
        StoresState::new(&spec, spec.find(id).expect("loadout exists"))
    }

    #[test]
    fn each_store_leaves_its_own_station_once() {
        let mut s = loadout("strike");
        assert_eq!(s.count(StoreKind::Aim9m), 2);
        assert_eq!(s.count(StoreKind::Aim120c), 2);
        assert_eq!(s.count(StoreKind::Mk82), 2);
        let mut seen = Vec::new();
        for kind in [StoreKind::Aim9m, StoreKind::Aim120c, StoreKind::Mk82] {
            while let Some(slot) = s.release(kind) {
                assert!(!seen.contains(&slot.pos_body_m), "{slot:?} left twice");
                seen.push(slot.pos_body_m);
            }
        }
        assert_eq!(seen.len(), 6);
        assert_eq!(s.gone_mask(), 0b11_1111);
        assert_eq!(s.wingtips_empty(), 2);
    }

    #[test]
    fn starboard_leaves_first_and_body_axes_are_right() {
        let mut s = loadout("intercept");
        for kind in [StoreKind::Aim9m, StoreKind::Aim120c] {
            let first = s.release(kind).expect("loaded");
            let second = s.release(kind).expect("loaded");
            assert!(first.pos_body_m.y > 0.0 && second.pos_body_m.y < 0.0);
            assert!(first.pos_body_m.z > 0.0, "below the wing is +Z in FRD");
        }
    }

    #[test]
    fn mass_and_drag_fall_as_stores_leave() {
        let mut s = loadout("strike");
        let expected = 2.0 * 161.5 + 2.0 * 231.0 + 95.0;
        assert!((s.extra_mass_kg() - expected).abs() < 1e-9);
        let (m, d) = (s.extra_mass_kg(), s.drag_area_m2());
        s.release(StoreKind::Mk82);
        assert!((m - s.extra_mass_kg() - 231.0).abs() < 1e-9);
        assert!((d - s.drag_area_m2() - 0.022).abs() < 1e-9);
        let bare = StoresState::default();
        assert_eq!((bare.extra_mass_kg(), bare.drag_area_m2()), (0.0, 0.0));
    }

    #[test]
    fn a_loaded_jet_is_slower_and_a_light_one_flies_as_before() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/aircraft/f16c");
        let spec = AircraftSpec::load(&dir.join("aircraft.ron")).expect("spec");
        let fly = |stores: Option<StoresState>| {
            let at = DVec3::new(0.0, 0.0, -5000.0);
            let mut st = AircraftState::airborne(&spec, at, 0.0, 250.0, 0.65, 0.75);
            if let Some(s) = stores {
                s.apply(&spec, &mut st);
            }
            let inputs = ControlInputs {
                throttle: 0.75,
                ..ControlInputs::default()
            };
            for _ in 0..(20 * 120) {
                step_aircraft(&spec, &mut st, &inputs, DVec3::ZERO, &|_, _| 0.0, SIM_DT_S);
            }
            st
        };
        let bare = fly(None);
        assert_eq!(bare, fly(Some(loadout("light"))));
        let dogfight = fly(Some(loadout("dogfight")));
        let strike = fly(Some(loadout("strike")));
        assert!(dogfight.tas_mps < bare.tas_mps);
        assert!(strike.tas_mps < dogfight.tas_mps);
    }

    #[test]
    fn bombs_clear_the_gear_doors_the_ground_and_each_other() {
        let s = loadout("strike");
        let bombs: Vec<DVec3> = s
            .slots()
            .iter()
            .filter(|s| s.kind == StoreKind::Mk82)
            .map(|s| s.pos_body_m)
            .collect();
        let radius = 0.1365;
        assert!(bombs[0].distance(bombs[1]) > 2.0 * radius);
        for b in bombs {
            // Door edge: an arc about its hinge line, read from the model.
            let (hinge, arc) = ((0.86, 0.42), 0.88);
            for k in 0..=100 {
                let a = std::f64::consts::FRAC_PI_2 * f64::from(k) / 100.0;
                let edge = (hinge.0 - arc * a.cos(), hinge.1 + arc * a.sin());
                let gap = (edge.0 - b.y.abs()).hypot(edge.1 - b.z) - radius;
                assert!(gap > 0.03, "door passes {gap:.3} m from a bomb");
            }
            // Wheels touch 1.92 m below the origin before the struts give.
            assert!(1.92 - 0.15 - (b.z + 0.19) > 0.25, "too near the ground");
        }
    }

    #[test]
    fn limit_leaves_at_most_what_the_mission_gives() {
        let mut s = StoresState::default();
        s.limit(StoreKind::Aim9m, 1);
        assert_eq!((s.count(StoreKind::Aim9m), s.wingtips_empty()), (1, 1));
        s.limit(StoreKind::Aim9m, 5);
        assert_eq!(s.count(StoreKind::Aim9m), 1);
        // The wingtips empty before the pylons, one station at a time.
        let mut s = loadout("dogfight");
        for (left, gone) in [(3, 0b0001), (2, 0b0011), (1, 0b0111), (0, 0b1111)] {
            s.limit(StoreKind::Aim9m, left);
            assert_eq!(s.gone_mask(), gone);
        }
    }

    #[test]
    fn tanks_come_full_and_leave_with_their_fuel() {
        let data = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/aircraft");
        for (jet, count) in [("f16c", 3), ("f15c", 3), ("fa18c", 3), ("f22a", 2)] {
            let spec = AircraftSpec::load(&data.join(jet).join("aircraft.ron")).expect("spec");
            let stores = StoresSpec::load(&data.join(jet).join("stores.ron")).expect("stores");
            let mut s = StoresState::new(&stores, stores.find("long_range").expect("loadout"));
            let mut st = AircraftState::airborne(&spec, DVec3::NEG_Z * 3e3, 0.0, 200.0, 0.65, 0.8);
            s.apply(&spec, &mut st);
            st.fill_external(&spec);
            let inside = spec.mass.max_internal_fuel_kg;
            assert_eq!(st.fuel_kg, inside + s.tank_fuel_kg(&spec.systems.fuel));
            step_aircraft(
                &spec,
                &mut st,
                &ControlInputs::default(),
                DVec3::ZERO,
                &|_, _| 0.0,
                SIM_DT_S,
            );
            for kind in [StoreKind::WingTank, StoreKind::CentreTank] {
                while s.release(kind).is_some() {
                    let before = st.fuel_kg;
                    s.apply(&spec, &mut st);
                    assert!(st.fuel_kg < before - 500.0, "{jet} {kind:?}");
                }
            }
            assert_eq!(s.gone_mask().count_ones(), count, "{jet}");
            assert!((st.fuel_kg - inside).abs() < 1.0, "{jet}: {}", st.fuel_kg);
        }
    }

    #[test]
    fn unknown_mounts_are_refused() {
        let mut spec = f16c();
        spec.loadouts[1].mounts[0].hardpoint = 42;
        assert!(spec.validate().is_err());
        let mut spec = f16c();
        spec.loadouts[1].racks.push("nope".to_owned());
        assert!(spec.validate().is_err());
    }
}
