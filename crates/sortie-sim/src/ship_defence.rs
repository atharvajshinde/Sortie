//! How a warship defends itself: one radar missile at a time against jets
//! farther out, two fast 20 mm guns against those that come close.
//!
//! The missile homes on the echo of the ship's own radar, so it goes blind
//! when that no longer sees the jet: behind a hill, low over the waves, or
//! once the ship is sinking. The guns aim by the clock of the ships alone, so
//! every machine of an online game shows the same bursts; only the machine
//! that decides about damage counts their hits.
//!
//! ESTIMATED: reaction times, ranges, errors of aim and the drag of the
//! missile. Mass, size and warhead are the published ones of a RIM-7M, rate
//! and magazine of the gun those of a Phalanx Block 1.

use std::f64::consts::PI;

use glam::{DQuat, DVec2, DVec3};
use sortie_core::ships::{Guard, Ship, ShipKind};

use crate::SIM_DT_S;
use crate::frames;
use crate::gun::{BodyPose, GunSpec, GunState, Projectile, step_gun_fire};
use crate::missile::{ActiveMissile, IrAircraftSource, MissileSpec};
use crate::sensors::{GunTarget, has_terrain_los, solve_gun_lead};
use crate::table::Table1D;

/// Shooter ids from here on are ships, by their place in the list. They fit
/// the 16 bits of the network, and no server counts that many aircraft.
const FIRST_SHIP_ID: u32 = 0xF000;

/// Missiles in the launcher of one ship.
const MISSILES: u8 = 8;
/// Farthest a jet with a large echo is seen, metres.
pub const SHIP_RADAR_M: f64 = 22_000.0;
/// Lower than this over the sea a jet hides among the waves...
const LOW_M: f64 = 40.0;
/// ...until it is this near.
const LOW_SEEN_M: f64 = 4_000.0;
/// A missile is fired between these ranges, metres.
const FIRE_FROM_M: f64 = 1_800.0;
const FIRE_TO_M: f64 = 11_000.0;
/// The radar follows a jet for this long before the first missile leaves. A
/// jet that comes in low at 270 m/s is too near by then.
const REACTION_S: f64 = 8.0;
/// Time from the end of one missile to the next launch.
const PAUSE_S: f64 = 9.0;
/// The guns open fire at this range, metres.
const GUN_RANGE_M: f64 = 1_500.0;
/// They fire for `BURST_S` in every `CYCLE_S`.
const BURST_S: f64 = 0.9;
const CYCLE_S: f64 = 2.6;
/// How far the aim wanders off, radians.
const WANDER_RAD: f64 = 0.010;
/// The guns do not reach lower than this, so nothing on the sea is hit.
const LOWEST_RAD: f64 = -0.03;
/// The missile leaves its launcher at least this steeply.
const LAUNCH_RAD: f64 = 50.0 * PI / 180.0;
const LAUNCH_MPS: f64 = 40.0;

/// On the ship, metres to port, up and towards the bow.
const LAUNCHER_M: DVec3 = DVec3::new(0.0, 7.0, 33.0);
const RADAR_M: DVec3 = DVec3::new(0.0, 22.0, 16.0);
const GUNS_M: [DVec3; 2] = [DVec3::new(0.0, 9.4, 45.6), DVec3::new(0.0, 13.6, -31.0)];

/// Id under which ship number `i` shoots.
pub fn ship_id(i: usize) -> u32 {
    FIRST_SHIP_ID + i as u32
}

/// The place in the list of the ship that shoots under this id.
pub fn ship_of(shooter_id: u32) -> Option<usize> {
    shooter_id
        .checked_sub(FIRST_SHIP_ID)
        .map(|i| i as usize)
        .filter(|i| *i <= usize::from(u8::MAX))
}

/// What the guns fire.
pub fn ship_gun() -> GunSpec {
    GunSpec {
        name: "20 mm close-in gun".to_owned(),
        source: "Published Phalanx Block 1 figures: M61A1 barrels, 4,500 rounds/min, 1,550 rounds"
            .to_owned(),
        capacity_rounds: 1_550,
        cyclic_rate_rps: 75.0,
        dispersion_rad: 0.004,
        muzzle_body_m: [0.0; 3],
        ..GunSpec::m61a1_f16c()
    }
}

/// What the launcher fires.
pub fn ship_missile() -> MissileSpec {
    MissileSpec {
        name: "Ship's radar missile".to_owned(),
        source: "Published RIM-7M figures: 510 lb (231 kg), 8 in (0.203 m), 90 lb warhead"
            .to_owned(),
        estimated: true,
        launch_mass_kg: 231.0,
        burnout_mass_kg: 165.0,
        diameter_m: 0.203,
        burn_time_s: 4.5,
        thrust_n: 36_000.0,
        max_flight_time_s: 32.0,
        min_speed_mps: 260.0,
        pn_gain: 3.5,
        max_g: 22.0,
        caged_cone_rad: 0.0,
        gimbal_limit_rad: 70.0f64.to_radians(),
        guidance_delay_s: 0.6,
        fuze_arm_delay_s: 1.2,
        fuze_radius_m: 11.0,
        blast_radius_m: 24.0,
        cd0_mach: Table1D::new(vec![
            (0.0, 0.34),
            (0.80, 0.37),
            (1.05, 0.72),
            (1.25, 0.68),
            (1.80, 0.54),
            (2.50, 0.44),
            (3.50, 0.37),
        ]),
    }
}

/// A jet as the ship's crew sees it.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Intruder {
    /// What the missile's seeker sees of it.
    pub(crate) seen: IrAircraftSource,
    /// Whether it belongs to the player's side.
    pub(crate) friendly: bool,
    /// Whether it stands on the ground, where no ship shoots.
    pub(crate) grounded: bool,
}

/// What the crew of one ship knows and has left.
#[derive(Debug, Clone)]
pub(crate) struct Crew {
    missiles_left: u8,
    /// The jet that the radar follows, and for how long.
    follows: Option<u32>,
    followed_s: f64,
    /// Time until the next missile may leave.
    pause_s: f64,
    guns: [GunState; 2],
}

impl Crew {
    fn new(number: usize) -> Self {
        let gun = |g: u64| GunState::new(&ship_gun(), 0x5EA ^ ((number as u64 * 2 + g) << 12));
        Self {
            missiles_left: MISSILES,
            follows: None,
            followed_s: 0.0,
            pause_s: 0.0,
            guns: [gun(0), gun(1)],
        }
    }

    /// One man at the radar for every ship.
    pub(crate) fn all(ships: &[Ship]) -> Vec<Self> {
        (0..ships.len()).map(Self::new).collect()
    }

    /// The jet that its radar follows.
    pub(crate) fn follows(&self) -> Option<u32> {
        self.follows
    }
}

/// Whether the crew of `ship` would shoot at a jet of this side now.
pub(crate) fn hostile(ship: &Ship, friendly: bool) -> bool {
    ship.kind == ShipKind::Warship
        && !ship.is_sinking()
        && match ship.guard {
            Guard::Peaceful => false,
            Guard::WhenHit => ship.harm.health < 1.0,
            Guard::Enemy => friendly,
        }
}

/// Where the ship's radar is, NED metres.
pub(crate) fn radar_ned_m(ship: &Ship, time_s: f64) -> DVec3 {
    frames::render_to_ned_pos(ship.pose(time_s).world(RADAR_M))
}

/// Whether the ship's radar sees a jet.
pub(crate) fn radar_sees<F>(
    ship: &Ship,
    jet: &IrAircraftSource,
    time_s: f64,
    ground_height_m: &F,
) -> bool
where
    F: Fn(f64, f64) -> f64,
{
    if ship.is_sinking() || !jet.alive {
        return false;
    }
    let from = radar_ned_m(ship, time_s);
    let range = from.distance(jet.pos_ned_m);
    let hidden = -jet.pos_ned_m.z < LOW_M && range > LOW_SEEN_M;
    !hidden
        && !jet.echo.hides_range(range)
        && range < SHIP_RADAR_M * jet.echo.range_share(from - jet.pos_ned_m)
        && has_terrain_los(from, jet.pos_ned_m, ground_height_m)
}

/// The world around a ship that defends itself.
pub(crate) struct Watch<'a, F> {
    pub(crate) intruders: &'a [Intruder],
    pub(crate) missiles: &'a [ActiveMissile],
    pub(crate) time_s: f64,
    pub(crate) wind_ned_mps: DVec3,
    pub(crate) ground_height_m: &'a F,
}

/// One tick of the radar and the launcher of ship `i`: the missile that
/// leaves, if one does. Its id is still to be given.
pub(crate) fn step_launcher<F>(
    i: usize,
    ship: &Ship,
    crew: &mut Crew,
    watch: &Watch<'_, F>,
) -> Option<ActiveMissile>
where
    F: Fn(f64, f64) -> f64,
{
    let from = radar_ned_m(ship, watch.time_s);
    let far = |j: &&Intruder| from.distance_squared(j.seen.pos_ned_m);
    let seen = |j: &&Intruder| {
        !j.grounded
            && hostile(ship, j.friendly)
            && radar_sees(ship, &j.seen, watch.time_s, watch.ground_height_m)
    };
    // It stays with the jet it follows as long as it can.
    let known = watch
        .intruders
        .iter()
        .find(|j| crew.follows == Some(j.seen.id));
    let jet = known
        .filter(seen)
        .or_else(|| {
            let all = watch.intruders.iter().filter(seen);
            all.min_by(|a, b| far(a).total_cmp(&far(b)))
        })
        .map(|j| j.seen);
    if jet.map(|j| j.id) != crew.follows {
        crew.follows = jet.map(|j| j.id);
        crew.followed_s = 0.0;
    }
    crew.followed_s += SIM_DT_S;
    if watch.missiles.iter().any(|m| m.shooter_id == ship_id(i)) {
        crew.pause_s = PAUSE_S;
        return None;
    }
    crew.pause_s -= SIM_DT_S;
    let jet = jet?;
    let range = from.distance(jet.pos_ned_m);
    if crew.missiles_left == 0
        || crew.followed_s < REACTION_S
        || crew.pause_s > 0.0
        || !(FIRE_FROM_M..FIRE_TO_M).contains(&range)
    {
        return None;
    }
    crew.missiles_left -= 1;
    let at = frames::render_to_ned_pos(ship.pose(watch.time_s).world(LAUNCHER_M));
    let to = jet.pos_ned_m - at;
    let flat = DVec2::new(to.x, to.y);
    let up = (-to.z).atan2(flat.length()).max(LAUNCH_RAD);
    let flat = flat.normalize_or(DVec2::X) * up.cos();
    let ahead = DVec3::new(flat.x, flat.y, -up.sin());
    Some(ActiveMissile::launch_from_ship(
        ship_id(i),
        &jet,
        at,
        ahead * LAUNCH_MPS,
    ))
}

/// One tick of the guns of ship `i`. Each fires at the nearest jet that it
/// can reach without hitting its own ship.
pub(crate) fn step_guns<F>(
    i: usize,
    ship: &Ship,
    crew: &mut Crew,
    watch: &Watch<'_, F>,
    spec: &GunSpec,
    next_proj_id: &mut u64,
    projectiles: &mut Vec<Projectile>,
) where
    F: Fn(f64, f64) -> f64,
{
    let time_s = watch.time_s;
    let pose = ship.pose(time_s);
    for (g, (gun, mount)) in crew.guns.iter_mut().zip(GUNS_M).enumerate() {
        let muzzle = pose.world(mount);
        let at = frames::render_to_ned_pos(muzzle);
        // Neither the guns of one ship nor those of two fire in step.
        let own = (i * 2 + g) as f64;
        let fires = (time_s + own * 0.9).rem_euclid(CYCLE_S) < BURST_S;
        let near = watch.intruders.iter().filter(|j| {
            j.seen.alive
                && !j.grounded
                && hostile(ship, j.friendly)
                && at.distance(j.seen.pos_ned_m) < GUN_RANGE_M
        });
        let nearest = near.min_by(|a, b| {
            let d = |j: &Intruder| at.distance_squared(j.seen.pos_ned_m);
            d(a).total_cmp(&d(b))
        });
        let aim = nearest.filter(|_| fires).and_then(|j| {
            let from = BodyPose {
                id: ship_id(i),
                pos_ned_m: at,
                vel_ned_mps: frames::render_to_ned_vec(pose.vel_mps),
                att: DQuat::IDENTITY,
                omega_body_rad_s: DVec3::ZERO,
            };
            let target = GunTarget {
                pos_ned_m: j.seen.pos_ned_m,
                vel_ned_mps: j.seen.vel_ned_mps,
                acc_ned_mps2: DVec3::ZERO,
            };
            let (point, _) = solve_gun_lead(spec, &from, &target, watch.wind_ned_mps)?;
            let to = (point - at).try_normalize()?;
            let off = DVec2::new((1.7 * time_s + own).sin(), (2.3 * time_s + 2.0 * own).cos());
            let yaw = to.y.atan2(to.x) + WANDER_RAD * off.x;
            let pitch = (-to.z).clamp(-1.0, 1.0).asin() + WANDER_RAD * off.y;
            let att = frames::quat_from_euler_ned(yaw, pitch, 0.0);
            let end = muzzle + frames::ned_to_render_vec(att * DVec3::X) * 120.0;
            let clear = pitch > LOWEST_RAD && ship.crossed_by(muzzle, end, time_s).is_none();
            clear.then_some(BodyPose { att, ..from })
        });
        let still = BodyPose {
            id: ship_id(i),
            pos_ned_m: at,
            vel_ned_mps: DVec3::ZERO,
            att: DQuat::IDENTITY,
            omega_body_rad_s: DVec3::ZERO,
        };
        let end = aim.unwrap_or(still);
        let start = BodyPose {
            pos_ned_m: end.pos_ned_m - end.vel_ned_mps * SIM_DT_S,
            ..end
        };
        step_gun_fire(
            spec,
            gun,
            aim.is_some(),
            start,
            end,
            next_proj_id,
            projectiles,
            SIM_DT_S,
        );
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use sortie_core::ships::ShipPlan;

    use super::*;
    use crate::aircraft::{AircraftSpec, AircraftState, ControlInputs};
    use crate::combat::{CombatWorld, PLAYER_ID, PlayerCombatCommands};
    use crate::missile::MissileTrack;

    /// A warship in the middle of the sea, and a jet `range_m` south of it
    /// that flies towards it.
    fn meet(guard: Guard, range_m: f64, altitude_m: f64) -> CombatWorld {
        let data = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let spec = AircraftSpec::load(&data.join("aircraft/f16c/aircraft.ron")).expect("f16c");
        let at = DVec3::new(-range_m, 0.0, -altitude_m);
        let start = AircraftState::airborne(&spec, at, 0.0, 240.0, 0.65, 0.8);
        let mut world = CombatWorld::new(spec, start, 3);
        world.ships = Ship::fleet(&[ShipPlan {
            kind: ShipKind::Warship,
            route: vec![(-4_000.0, 0.0), (9_000.0, 0.0)],
            closed: false,
            speed_mps: 9.0,
            start_m: 4_000.0,
            guard,
        }]);
        world
    }

    /// Flies on for `s` seconds: the missiles that left, and the hits.
    fn fly(world: &mut CombatWorld, s: f64, follow: impl Fn(&mut CombatWorld)) -> (usize, usize) {
        let (mut launches, mut hits) = (0, 0);
        for _ in 0..(s / SIM_DT_S) as u32 {
            follow(world);
            let idle = ControlInputs {
                throttle: 0.6,
                ..ControlInputs::default()
            };
            let none = PlayerCombatCommands::default();
            let ev = world.step_tick(&idle, &none, &|_, _| 0.0, SIM_DT_S);
            launches += ev.ship_launches.len();
            hits += ev
                .gun_hits
                .iter()
                .filter(|h| ship_of(h.shooter_id).is_some())
                .count();
            hits += (ev.missile_detonations.iter())
                .filter(|d| ship_of(d.shooter_id).is_some() && d.hit_target.is_some())
                .count();
        }
        (launches, hits)
    }

    /// Keeps the jet level on its way, whatever hits it.
    fn on_rails(altitude_m: f64) -> impl Fn(&mut CombatWorld) {
        move |w| {
            let s = &mut w.player_mut().state;
            s.pos_ned_m.z = -altitude_m;
            s.vel_ned_mps = DVec3::new(240.0, 0.0, 0.0);
            s.att = DQuat::IDENTITY;
        }
    }

    #[test]
    fn ids_of_ships_are_no_ids_of_jets_and_fit_the_network() {
        assert_eq!(ship_of(ship_id(5)), Some(5));
        assert_eq!(ship_of(PLAYER_ID), None);
        assert!(u16::try_from(ship_id(255)).is_ok());
    }

    #[test]
    fn its_missile_hits_a_jet_that_does_nothing() {
        let mut w = meet(Guard::Enemy, 14_000.0, 3_000.0);
        let (launches, hits) = fly(&mut w, 40.0, on_rails(3_000.0));
        assert!(
            launches >= 1 && hits >= 1,
            "{launches} launches, {hits} hits"
        );
    }

    #[test]
    fn it_shoots_at_nobody_without_a_reason() {
        for (guard, health, shoots) in [
            (Guard::Peaceful, 0.5, false),
            (Guard::WhenHit, 1.0, false),
            (Guard::WhenHit, 0.9, true),
        ] {
            let mut w = meet(guard, 14_000.0, 3_000.0);
            w.ships[0].harm.health = health;
            let (launches, _) = fly(&mut w, 30.0, on_rails(3_000.0));
            assert_eq!(launches > 0, shoots, "{guard:?} at {health}");
            assert_eq!(!w.player_rwr_threats(&|_, _| 0.0).is_empty(), shoots);
        }
    }

    #[test]
    fn low_over_the_waves_it_sees_a_jet_late() {
        let mut low = meet(Guard::Enemy, 14_000.0, 30.0);
        assert_eq!(fly(&mut low, 37.0, on_rails(30.0)).0, 0);
        let mut high = meet(Guard::Enemy, 14_000.0, 300.0);
        assert!(fly(&mut high, 37.0, on_rails(300.0)).0 > 0);
    }

    #[test]
    fn the_missile_goes_blind_when_the_ship_sinks() {
        let mut w = meet(Guard::Enemy, 14_000.0, 3_000.0);
        while w.missiles.is_empty() {
            fly(&mut w, 0.1, on_rails(3_000.0));
            assert!(w.sim_time_s < 40.0, "no launch");
        }
        fly(&mut w, 1.0, on_rails(3_000.0));
        let sees = |w: &CombatWorld| w.missiles[0].radar.is_some_and(|g| g.blind_s == 0.0);
        assert!(sees(&w), "it never saw the jet");
        // The jet stays far away, so that the missile has time to lose it.
        w.player_mut().state.pos_ned_m.x -= 6_000.0;
        let there = w.ships[0].pose(w.sim_time_s).pos_m;
        while !w.ships[0].hit_by_bomb(there, w.sim_time_s) {}
        fly(&mut w, 6.0, on_rails(3_000.0));
        assert!(w.missiles.iter().all(|m| m.track == MissileTrack::Lost));
    }

    #[test]
    fn its_guns_reach_a_near_jet_and_never_its_own_deck() {
        let mut hits = 0;
        for altitude_m in [150.0, 400.0, 900.0] {
            let mut w = meet(Guard::Enemy, 2_500.0, altitude_m);
            w.ship_missile_spec.fuze_radius_m = 0.0;
            hits += fly(&mut w, 20.0, on_rails(altitude_m)).1;
            assert!((w.ships[0].harm.health - 1.0).abs() < 1e-9);
        }
        assert!(hits > 0);
    }

    /// Every machine of an online game shows the same tracers.
    #[test]
    fn a_follower_shows_the_guns_but_fires_no_missile() {
        let mut w = meet(Guard::Enemy, 5_000.0, 600.0);
        w.follower = true;
        let mut shells = 0;
        for _ in 0..200 {
            assert_eq!(fly(&mut w, 0.1, on_rails(600.0)).0, 0);
            shells += w.projectiles.len();
        }
        assert!(shells > 0 && w.missiles.is_empty());
        assert_eq!(w.player().damage.hits_taken, 0);
    }
}
