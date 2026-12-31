//! Aircraft battle damage, fires, fuel leaks, explosions and destruction states.
//!
//! Feeds directly into `AircraftState::health` ([`crate::aero::SurfaceHealth`])
//! and `AircraftState::engine.health`, so wing/tail/engine hits immediately
//! change aerodynamic handling, thrust and cockpit warnings.

use glam::DVec3;
use sortie_core::rng::SplitMix64;

use crate::aircraft::{AircraftSpec, AircraftState, LimitsSpec};
use crate::gun::{HitPart, ProjectileHit};
use crate::systems::{Fire, Part, PartBox, blasted, struck};
use crate::twin;

/// Battle-damage state attached to one aircraft.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DamageState {
    /// Overall structural airframe integrity (`1.0` = intact, `0.0` = destroyed).
    pub airframe_hp: f64,
    /// Active fuel leak rate in kg/s (`0.0` = sealed).
    pub fuel_leak_kg_s: f64,
    /// True when emitting dark/grey damage smoke trail.
    pub smoking: bool,
    /// True when an active engine or fuel fire is burning.
    pub on_fire: bool,
    /// True when flight-control hydraulics / surfaces are degraded.
    pub flcs_degraded: bool,
    /// True once the aircraft has been destroyed (combat kill or terrain impact).
    pub destroyed: bool,
    /// True once the terminal explosion event has been emitted.
    pub exploded: bool,
    /// Total projectile/missile impacts sustained.
    pub hits_taken: u32,
}

impl Default for DamageState {
    fn default() -> Self {
        Self {
            airframe_hp: 1.0,
            fuel_leak_kg_s: 0.0,
            smoking: false,
            on_fire: false,
            flcs_degraded: false,
            destroyed: false,
            exploded: false,
            hits_taken: 0,
        }
    }
}

/// One-shot explosion event emitted when an aircraft is destroyed or a missile detonates.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ExplosionEvent {
    /// World position in NED metres.
    pub pos_ned_m: DVec3,
    /// Visual/blast scale radius in metres.
    pub radius_m: f64,
    /// True if this explosion is a full aircraft kill/crash fireball (larger than missile puff).
    pub is_aircraft_kill: bool,
}

/// What a jet is made of, as far as weapons care.
#[derive(Debug, Clone, Copy)]
pub struct Hull<'a> {
    /// Map of the parts inside.
    pub inside: &'a [PartBox],
    /// How much more structure than a fighter it has.
    pub toughness: f64,
}

impl<'a> Hull<'a> {
    /// That of this kind of jet.
    pub fn of(spec: &'a AircraftSpec) -> Self {
        Self {
            inside: &spec.systems.inside,
            toughness: spec.limits.toughness,
        }
    }

    /// A fighter without a map of its parts.
    pub const PLAIN: Self = Self {
        inside: &[],
        toughness: 1.0,
    };
}

/// What a hole in a tank lets out (estimated).
const HOLE_KG_S: f64 = 1.5;

/// Breaks one part inside a jet. A tank that is hit again leaks more.
pub fn break_part(part: Part, state: &mut AircraftState, damage: &mut DamageState) {
    state.systems.faults.break_part(part);
    if let Part::Tank(i) = part {
        damage.fuel_leak_kg_s += HOLE_KG_S;
        state.systems.fuel.hole(usize::from(i), HOLE_KG_S);
    }
}

/// Takes from the hydraulics; without them the surfaces move slowly.
fn leak(state: &mut AircraftState, by: f64) {
    state.health.hydraulics = (state.health.hydraulics - by).max(0.0);
}

/// Applies a single 20 mm cannon impact to `state` and `damage`.
///
/// Damage values are tuned to match realistic modern
/// 20 mm HEI lethality (~6–10 direct hits to down a tactical fighter).
pub fn apply_gun_hit(
    hit: &ProjectileHit,
    hull: &Hull<'_>,
    state: &mut AircraftState,
    damage: &mut DamageState,
    rng: &mut SplitMix64,
) -> Option<ExplosionEvent> {
    if damage.destroyed {
        return None;
    }
    damage.hits_taken += 1;
    let to_body = state.att.conjugate();
    let from = to_body * (hit.pos_ned_m - state.pos_ned_m);
    let way = to_body * hit.way_ned_mps;
    let mut dice = SplitMix64::new(rng.next_u64());
    if let Some(part) = struck(hull.inside, from, way, &mut dice) {
        break_part(part, state, damage);
    }
    // Reference 20 mm M56A3 impact energy at 1,050 m/s ≈ 56 kJ; clamp multiplier for glancing/head-on hits.
    let ke_scale = (hit.kinetic_energy_j / 56_000.0).clamp(0.45, 1.85);
    let blow = 0.11 * ke_scale;
    // An engine is as weak in a large jet as in a small one; the rest is not.
    let base = blow / hull.toughness;

    match hit.part {
        HitPart::WingLeft => {
            state.health.wing_l = (state.health.wing_l - base * 1.45).max(0.0);
            damage.airframe_hp = (damage.airframe_hp - base * 0.85).max(0.0);
            if state.health.wing_l < 0.65 {
                damage.flcs_degraded = true;
            }
        }
        HitPart::WingRight => {
            state.health.wing_r = (state.health.wing_r - base * 1.45).max(0.0);
            damage.airframe_hp = (damage.airframe_hp - base * 0.85).max(0.0);
            if state.health.wing_r < 0.65 {
                damage.flcs_degraded = true;
            }
        }
        HitPart::Stabilator => {
            let on_jet = state.att.conjugate() * (hit.pos_ned_m - state.pos_ned_m);
            // Half the tail is half as strong.
            state.health.hurt_tail(on_jet.y, base * 3.4);
            leak(state, base);
            damage.airframe_hp = (damage.airframe_hp - base * 0.75).max(0.0);
            if state.health.tail() < 0.7 {
                damage.flcs_degraded = true;
            }
        }
        HitPart::Fin => {
            state.health.fin = (state.health.fin - base * 1.7).max(0.0);
            leak(state, base);
            damage.airframe_hp = (damage.airframe_hp - base * 0.65).max(0.0);
            if state.health.fin < 0.65 {
                damage.flcs_degraded = true;
            }
        }
        HitPart::Engine => {
            let on_jet = state.att.conjugate() * (hit.pos_ned_m - state.pos_ned_m);
            let left = state.hurt_engine_at(on_jet.y, blow * 2.1);
            leak(state, 1.5 * base);
            damage.airframe_hp = (damage.airframe_hp - base * 1.05).max(0.0);
            damage.smoking = true;
            if left < 0.60 && rng.next_f64() < 0.45 {
                damage.on_fire = true;
            }
        }
        HitPart::Fuselage => {
            damage.airframe_hp = (damage.airframe_hp - base * 1.25).max(0.0);
            if damage.airframe_hp < 0.65 {
                damage.smoking = true;
            }
            if damage.airframe_hp < 0.50 && rng.next_f64() < 0.30 {
                damage.on_fire = true;
            }
        }
        HitPart::Cockpit => {
            damage.airframe_hp = (damage.airframe_hp - base * 2.8).max(0.0);
            damage.smoking = true;
        }
    }

    evaluate_destruction(state, damage)
}

/// How far beside a burst an engine still suffers, metres (estimated).
const ENGINE_BLAST_M: f64 = 7.0;

/// Applies an AIM-9 WDU-17/B proximity blast at `from_ned_m`, `distance_m` from
/// the target's centre.
pub fn apply_missile_blast(
    (from_ned_m, distance_m): (DVec3, f64),
    blast_radius_m: f64,
    hull: &Hull<'_>,
    state: &mut AircraftState,
    damage: &mut DamageState,
    rng: &mut SplitMix64,
) -> Option<ExplosionEvent> {
    if damage.destroyed || distance_m > blast_radius_m {
        return None;
    }
    damage.hits_taken += 1;
    // Proximity intensity: >= 0.55 inside 9 m fuze radius -> catastrophic kill.
    let norm = (1.0 - distance_m / blast_radius_m.max(1.0)).clamp(0.0, 1.0);
    let sev = (norm * 1.85).clamp(0.15, 1.0);

    let mut dice = SplitMix64::new(rng.next_u64());
    let from = state.att.conjugate() * (from_ned_m - state.pos_ned_m);
    for part in blasted(hull.inside, from, sev, &mut dice) {
        break_part(part, state, damage);
    }

    let blow = sev / hull.toughness;
    damage.airframe_hp = (damage.airframe_hp - blow * 1.25).max(0.0);
    state.health.wing_l = (state.health.wing_l - blow * (0.4 + 0.5 * rng.next_f64())).max(0.0);
    state.health.wing_r = (state.health.wing_r - blow * (0.4 + 0.5 * rng.next_f64())).max(0.0);
    // More of the fragments meet one half of the tail than the other.
    let lean = 0.35 * (2.0 * rng.next_f64() - 1.0);
    state.health.hurt_tail(-1.0, blow * (0.75 + lean));
    state.health.hurt_tail(1.0, blow * (0.75 - lean));
    // So it is with the engines of a twin or multi-engine aircraft.
    if let Some(m) = state.multi {
        // The blast reaches the engines beside the burst, not those of the other wing.
        for (i, &arm) in m.arms().iter().enumerate() {
            let dist = (arm - from.y).abs();
            let near = (1.0 - dist / ENGINE_BLAST_M).max(0.0);
            state.hurt_engine(Some(i), sev * 1.15 * near);
        }
    } else {
        let engines = if state.twin.is_some() { lean } else { 0.0 };
        state.hurt_engine(Some(twin::LEFT), sev * (1.15 + engines));
        if state.twin.is_some() {
            state.hurt_engine(Some(twin::RIGHT), sev * (1.15 - engines));
        }
    }
    leak(state, 0.6 * blow);
    state.health.fin = (state.health.fin - blow * 0.75).max(0.0);
    damage.smoking = true;
    damage.flcs_degraded = true;
    if sev > 0.35 {
        damage.on_fire = true;
    }

    evaluate_destruction(state, damage)
}

/// Bends the wings when the jet is flown past its limit load, which only
/// direct law allows. Jets are built to hold 1.5 times the limit: up to 1.1
/// times nothing happens, at 1.5 the wings last 2 s, at twice it 0.4 s
/// (estimated).
pub fn step_over_g(limits: &LimitsSpec, state: &mut AircraftState, dt_s: f64) {
    if state.gear.weight_on_wheels {
        return;
    }
    let limit = if state.nz_g >= 0.0 {
        limits.max_g_pos
    } else {
        limits.max_g_neg
    };
    let past = (state.nz_g / limit - 1.1).max(0.0) / 0.4;
    let bend = 0.45 * past * past * dt_s;
    state.health.wing_l = (state.health.wing_l - bend).max(0.0);
    state.health.wing_r = (state.health.wing_r - bend).max(0.0);
}

/// What old damage does to the aircraft's own state in one tick. A client works
/// this out too; new damage comes from the server. True once the pilot has put
/// a fire out.
pub fn leak_and_burn(state: &mut AircraftState, damage: &DamageState, dt_s: f64) -> bool {
    // The fuel system lets it out of the tank that was hit.
    state.systems.fuel.set_leak(damage.fuel_leak_kg_s);
    if damage.on_fire && !damage.destroyed {
        let side = state.burning_side();
        match state.systems.care.burn(side, dt_s) {
            Fire::Out => return true,
            Fire::CutsLines => state.systems.hydraulics.drain(side),
            Fire::Burns => {}
        }
        state.burn_engine(0.06 * dt_s);
    }
    false
}

/// Advances ongoing fires, fuel leaks and crash destruction for one tick.
pub fn step_damage(
    state: &mut AircraftState,
    damage: &mut DamageState,
    toughness: f64,
    dt_s: f64,
) -> Option<ExplosionEvent> {
    let burning = damage.on_fire && !damage.destroyed;
    if leak_and_burn(state, damage, dt_s) || (burning && state.burnt_out()) {
        damage.on_fire = false;
    } else if burning {
        damage.smoking = true;
        damage.airframe_hp = (damage.airframe_hp - 0.045 / toughness * dt_s).max(0.0);
    }
    if state.worst_engine_health() < 0.70 || damage.airframe_hp < 0.75 {
        damage.smoking = true;
    }
    evaluate_destruction(state, damage)
}

/// Whether nothing holds the jet, or the pilot, together any more.
pub fn is_lost(state: &AircraftState, damage: &DamageState) -> bool {
    let wing_sheared = state.health.wing_l < 0.12 || state.health.wing_r < 0.12;
    let tail_sheared = state.health.tail() < 0.10;
    damage.airframe_hp <= 0.0 || wing_sheared || tail_sheared || state.gear.crashed
}

fn evaluate_destruction(
    state: &mut AircraftState,
    damage: &mut DamageState,
) -> Option<ExplosionEvent> {
    if !damage.destroyed && is_lost(state, damage) {
        damage.destroyed = true;
        damage.smoking = true;
        damage.on_fire = true;
        state.engine.health = 0.0;
        state.engine.running = false;
        // Nobody and nothing steers it any more.
        state.health.hydraulics = 0.0;
    }
    if damage.destroyed && state.gear.over_water && state.agl_m < 3.0 {
        // Water puts the fire out, and nothing explodes.
        damage.exploded = true;
        (damage.on_fire, damage.smoking) = (false, false);
    }
    if damage.destroyed && !damage.exploded {
        damage.exploded = true;
        return Some(ExplosionEvent {
            pos_ned_m: state.pos_ned_m,
            radius_m: 26.0,
            is_aircraft_kill: true,
        });
    }
    None
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;
    use crate::SIM_DT_S;
    use crate::aircraft::{AircraftSpec, ControlInputs, step_aircraft};

    fn load_f16c() -> AircraftSpec {
        let manifest = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        AircraftSpec::load(&manifest.join("../../data/aircraft/f16c/aircraft.ron"))
            .expect("load f16c spec")
    }

    #[test]
    fn wing_hits_reduce_surface_health_and_induce_roll_asymmetry() {
        let spec = load_f16c();
        let mut st =
            AircraftState::airborne(&spec, DVec3::new(0.0, 0.0, -2500.0), 0.0, 230.0, 0.65, 0.75);
        let mut dmg = DamageState::default();
        let mut rng = SplitMix64::new(1);

        let hit = ProjectileHit {
            projectile_id: 1,
            shooter_id: 1,
            target_id: 2,
            part: HitPart::WingRight,
            pos_ned_m: st.pos_ned_m,
            impact_speed_mps: 1050.0,
            kinetic_energy_j: 56_000.0,
            way_ned_mps: DVec3::NEG_Y,
        };
        for _ in 0..3 {
            apply_gun_hit(&hit, &Hull::PLAIN, &mut st, &mut dmg, &mut rng);
        }
        assert!(st.health.wing_r < 0.65, "wing_r={}", st.health.wing_r);
        assert_eq!(st.health.wing_l, 1.0);
        assert!(dmg.flcs_degraded);

        // Fly hands-off in Direct Law: asymmetric lift (left > right) must roll right (+p).
        let inputs = ControlInputs {
            fbw_mode: crate::fbw::FbwMode::Direct,
            ..ControlInputs::default()
        };
        let ground = |_: f64, _: f64| 0.0;
        for _ in 0..60 {
            step_aircraft(&spec, &mut st, &inputs, DVec3::ZERO, &ground, SIM_DT_S);
        }
        let (_, _, roll) = st.euler_rad();
        assert!(
            roll > 0.05,
            "expected right roll from damaged right wing, got {roll}"
        );
    }

    #[test]
    fn engine_fire_burns_down_to_explosion_and_missile_kills_cleanly() {
        let spec = load_f16c();
        let mut st =
            AircraftState::airborne(&spec, DVec3::new(0.0, 0.0, -2500.0), 0.0, 230.0, 0.65, 0.75);
        let mut dmg = DamageState::default();
        let mut rng = SplitMix64::new(7);

        let exp = apply_missile_blast(
            (st.pos_ned_m, 4.0),
            18.0,
            &Hull::PLAIN,
            &mut st,
            &mut dmg,
            &mut rng,
        );
        assert!(
            exp.is_some(),
            "close AIM-9 blast should destroy and explode aircraft"
        );
        assert!(dmg.destroyed && dmg.exploded && dmg.on_fire);
        assert_eq!(st.engine.health, 0.0);

        // Fire alone eventually destroys a crippled airframe.
        let mut st2 =
            AircraftState::airborne(&spec, DVec3::new(0.0, 0.0, -2500.0), 0.0, 230.0, 0.65, 0.75);
        let mut dmg2 = DamageState {
            airframe_hp: 0.25,
            on_fire: true,
            ..DamageState::default()
        };
        let mut fire_exp = None;
        for _ in 0..(10 * 120) {
            if let Some(e) = step_damage(&mut st2, &mut dmg2, 1.0, SIM_DT_S) {
                fire_exp = Some(e);
                break;
            }
        }
        assert!(fire_exp.is_some());
        assert!(dmg2.destroyed);
    }
}
