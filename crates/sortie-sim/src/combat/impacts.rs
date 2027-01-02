//! Projectile, bomb, missile, and explosion resolution against aircraft, ground targets, and ships.

use glam::DVec3;

use crate::bombs::BombImpact;
use crate::damage::{ExplosionEvent, Hull, apply_gun_hit, apply_missile_blast};
use crate::echo::step_chaff;
use crate::frames;
use crate::ground::GroundTarget;
use crate::gun::{GroundImpact, HitTarget, ProjectileHit, step_projectiles};
use crate::missile::{IrAircraftSource, MissileScene, step_flares, step_missiles};
use crate::remote::Remote;
use crate::sea_targets::{nearest_m, strike_with_bomb, strike_with_rounds};
use crate::ship_defence::{self, ship_of};

use super::{
    ActiveExplosion, BombResult, CombatAircraft, CombatTickEvents, CombatWorld, ExplosionKind,
    PLAYER_ID, SHIP_BLAST_M,
};

/// A target farther from the impact than this was not aimed at, metres.
const BOMB_SCORE_RANGE_M: f64 = 1_000.0;

impl CombatWorld {
    /// Ages visual explosion records.
    pub(super) fn age_explosions(&mut self, dt_s: f64) {
        for e in &mut self.explosions {
            e.age_s += dt_s;
        }
        self.explosions.retain(|e| e.age_s < e.duration_s);
    }

    /// Moves every shell and finds what it hits. Shells of a pilot on another
    /// machine meet the other aircraft where that pilot sees them.
    pub(super) fn step_shells<F, W>(
        &mut self,
        air: &W,
        ground_height_m: &F,
        ground_impacts: &mut Vec<GroundImpact>,
        dt_s: f64,
    ) -> Vec<ProjectileHit>
    where
        F: Fn(f64, f64) -> f64,
        W: Fn(DVec3) -> DVec3,
    {
        let lags: Vec<(u32, f64)> = self
            .aircraft
            .iter()
            .filter_map(|a| match a.remote {
                Remote::Pilot(p) if p.view_lag_ticks > 0.0 => Some((a.id, p.view_lag_ticks)),
                _ => None,
            })
            .collect();
        let mut rest = std::mem::take(&mut self.projectiles);
        let mut hits = Vec::new();
        for (shooter, lag) in lags {
            if !rest.iter().any(|p| p.shooter_id == shooter) {
                continue;
            }
            let (mut own, others): (Vec<_>, Vec<_>) =
                rest.into_iter().partition(|p| p.shooter_id == shooter);
            rest = others;
            let targets = self.hit_targets(lag);
            hits.extend(step_projectiles(
                &self.gun_spec,
                &mut own,
                &targets,
                air,
                ground_height_m,
                ground_impacts,
                dt_s,
            ));
            self.projectiles.append(&mut own);
        }
        let targets = self.hit_targets(0.0);
        hits.extend(step_projectiles(
            &self.gun_spec,
            &mut rest,
            &targets,
            air,
            ground_height_m,
            ground_impacts,
            dt_s,
        ));
        self.projectiles.append(&mut rest);
        hits
    }

    /// Live aircraft as shells meet them, `lag_ticks` in the past.
    fn hit_targets(&self, lag_ticks: f64) -> Vec<HitTarget<'_>> {
        self.aircraft
            .iter()
            .filter(|a| a.is_alive() && !a.safe)
            .filter_map(|a| {
                let (pose_start, pose_end) = if lag_ticks > 0.0 {
                    (
                        a.history.before(lag_ticks + 1.0)?,
                        a.history.before(lag_ticks)?,
                    )
                } else {
                    (a.prev_pose, a.pose())
                };
                Some(HitTarget {
                    id: a.id,
                    pose_start,
                    pose_end,
                    bounding_radius_m: a.airframe.reach_m,
                    volumes: &a.airframe.hit_volumes,
                })
            })
            .collect()
    }

    /// Applies cannon hits against aircraft and records kills and explosions.
    pub(super) fn resolve_gun_hits(
        &mut self,
        gun_hits: Vec<ProjectileHit>,
        events: &mut CombatTickEvents,
    ) {
        for hit in &gun_hits {
            if hit.shooter_id == PLAYER_ID {
                self.player_hits += 1;
            }
            if let Some(ac) = self.aircraft.iter_mut().find(|a| a.id == hit.target_id) {
                let was_alive = ac.is_alive();
                if let Some(exp) = apply_gun_hit(
                    hit,
                    &Hull::of(&ac.airframe.spec),
                    &mut ac.state,
                    &mut ac.damage,
                    &mut self.rng,
                ) {
                    if was_alive && hit.shooter_id == PLAYER_ID && !ac.friendly {
                        self.player_kills += 1;
                    }
                    self.record_explosion(exp, events);
                }
            }
        }
        events.gun_hits = gun_hits;
    }

    /// Turns rounds that went through a target on their way into the ground
    /// into hits on that target.
    pub(super) fn strike_ground_targets(&mut self, events: &mut CombatTickEvents) {
        // A round that enters a target leaves it into the ground close by.
        const BACK_S: f64 = 0.04;
        let mut wrecked = Vec::new();
        let targets = &mut self.ground_targets;
        events.ground_impacts.retain(|hit| {
            let from = hit.pos_ned_m - hit.vel_ned_mps * BACK_S;
            for t in targets.iter_mut() {
                if (t.pos_ned_m - hit.pos_ned_m).length_squared() > 80.0 * 80.0 {
                    continue;
                }
                if let Some(f) = t.crossed_by(from, hit.pos_ned_m) {
                    events.target_hits.push(from.lerp(hit.pos_ned_m, f));
                    if t.hit_by_round() {
                        wrecked.push(t.pos_ned_m);
                    }
                    if hit.shooter_id == PLAYER_ID {
                        self.player_hits += 1;
                    }
                    return false;
                }
            }
            true
        });
        for at in wrecked {
            self.explode_vehicle(at, events);
        }
    }

    fn explode_vehicle(&mut self, at: DVec3, events: &mut CombatTickEvents) {
        let exp = ExplosionEvent {
            pos_ned_m: at - DVec3::Z * 1.5,
            radius_m: 9.0,
            is_aircraft_kill: false,
        };
        self.record(exp, ExplosionKind::Vehicle, events);
    }

    /// Lets the rounds of this tick that ended on a ship hurt it.
    pub(super) fn strike_ships(&mut self, events: &mut CombatTickEvents, time_s: f64) {
        let hits = &mut self.player_hits;
        let count = |shooter| *hits += u32::from(shooter == PLAYER_ID);
        let decides = !self.follower;
        for i in strike_with_rounds(&mut self.ships, events, time_s, decides, count) {
            self.explode_ship(i, time_s, events);
        }
    }

    /// The blow that sinks a ship.
    fn explode_ship(&mut self, i: usize, time_s: f64, events: &mut CombatTickEvents) {
        if let Some(s) = self.ships.get(i) {
            let on_ship = DVec3::from(s.harm.fire_m.unwrap_or_default().map(f64::from));
            let exp = ExplosionEvent {
                pos_ned_m: frames::render_to_ned_pos(s.pose(time_s).world(on_ship)),
                radius_m: SHIP_BLAST_M.min(1.5 * s.kind.half_length_m()),
                is_aircraft_kill: false,
            };
            self.record(exp, ExplosionKind::Vehicle, events);
        }
    }

    /// Applies the blast of the bombs that landed.
    pub(super) fn land_bombs(
        &mut self,
        landed: Vec<BombImpact>,
        time_s: f64,
        events: &mut CombatTickEvents,
    ) {
        for impact in landed {
            let to = |t: &GroundTarget| (t.pos_ned_m - impact.pos_ned_m).length();
            let whole = self.ground_targets.iter().filter(|t| !t.destroyed());
            let miss_m = whole
                .map(to)
                .chain(nearest_m(&self.ships, impact.pos_ned_m, time_s))
                .min_by(f64::total_cmp)
                .filter(|d| *d < BOMB_SCORE_RANGE_M);
            let mut destroyed = 0;
            if impact.armed {
                let exp = ExplosionEvent {
                    pos_ned_m: impact.pos_ned_m,
                    radius_m: self.bomb_spec.fireball_radius_m,
                    is_aircraft_kill: false,
                };
                self.record(exp, ExplosionKind::Bomb, events);
                let radius = self.bomb_spec.blast_radius_m;
                let mut wrecked = Vec::new();
                for t in &mut self.ground_targets {
                    let d = (t.pos_ned_m - impact.pos_ned_m).length();
                    if t.hit_by_blast(d, radius) {
                        wrecked.push(t.pos_ned_m);
                    }
                }
                let sunk = strike_with_bomb(&mut self.ships, &impact, time_s);
                destroyed = (wrecked.len() + sunk.len()) as u32;
                for at in wrecked {
                    self.explode_vehicle(at, events);
                }
                for i in sunk {
                    self.explode_ship(i, time_s, events);
                }
                for i in 0..self.aircraft.len() {
                    let ac = &mut self.aircraft[i];
                    if !ac.is_alive() || ac.safe {
                        continue;
                    }
                    let d = (ac.state.pos_ned_m - impact.pos_ned_m).length();
                    if d > radius {
                        continue;
                    }
                    let target_id = ac.id;
                    let blown = apply_missile_blast(
                        (impact.pos_ned_m, d),
                        radius,
                        &Hull::of(&ac.airframe.spec),
                        &mut ac.state,
                        &mut ac.damage,
                        &mut self.rng,
                    );
                    events
                        .bomb_hits
                        .push((impact.shooter_id, target_id, impact.pos_ned_m));
                    if let Some(exp) = blown {
                        if impact.shooter_id == PLAYER_ID && !ac.friendly {
                            self.player_kills += 1;
                        }
                        self.record_explosion(exp, events);
                    }
                }
            }
            if !impact.aimed {
                continue;
            }
            events.bomb_results.push(BombResult {
                impact,
                miss_m,
                destroyed,
            });
        }
    }

    /// Steps flares, chaff, and active missiles, and resolves warhead detonations.
    pub(super) fn step_missiles_and_blasts<F, W>(
        &mut self,
        air: &W,
        time_s: f64,
        ground_height_m: &F,
        events: &mut CombatTickEvents,
        dt_s: f64,
    ) where
        F: Fn(f64, f64) -> f64,
        W: Fn(DVec3) -> DVec3,
    {
        step_flares(&mut self.flares, air, ground_height_m, dt_s);
        step_chaff(&mut self.chaff, air, dt_s);
        let ir_post: Vec<IrAircraftSource> = self
            .aircraft
            .iter()
            .map(CombatAircraft::ir_source)
            .collect();
        let links: Vec<(u32, u32)> = self
            .missiles
            .iter()
            .filter_map(|m| {
                Some((
                    m.shooter_id,
                    m.radar.filter(|g| !g.active || g.needs_light)?.target_id,
                ))
            })
            .filter(|&(shooter, target)| {
                if let Some(ship) = ship_of(shooter) {
                    let jet = self.aircraft_by_id(target).map(CombatAircraft::ir_source);
                    return self.ships.get(ship).zip(jet).is_some_and(|(s, j)| {
                        ship_defence::radar_sees(s, &j, time_s, ground_height_m)
                    });
                }
                let pair = self
                    .aircraft_by_id(shooter)
                    .zip(self.aircraft_by_id(target));
                pair.is_some_and(|(a, b)| Self::radar_sees(a, b, ground_height_m))
            })
            .collect();
        let dets = step_missiles(
            &MissileScene {
                aim9: &self.aim9_spec,
                aim120: &self.aim120_spec,
                indian: &self.indian_specs,
                ship: &self.ship_missile_spec,
                targets: &ir_post,
                flares: &self.flares,
                chaff: &self.chaff,
                links: &links,
                clouds: &self.clouds,
            },
            &mut self.missiles,
            air,
            ground_height_m,
            dt_s,
        );
        for det in &dets {
            if let Some((tid, dist)) = det.hit_target {
                if det.shooter_id == PLAYER_ID {
                    self.player_hits += 1;
                }
                self.record_explosion(
                    ExplosionEvent {
                        pos_ned_m: det.pos_ned_m,
                        radius_m: 14.0,
                        is_aircraft_kill: false,
                    },
                    events,
                );
                if let Some(ac) = self.aircraft.iter_mut().find(|a| a.id == tid) {
                    let was_alive = ac.is_alive();
                    if let Some(exp) = apply_missile_blast(
                        (det.pos_ned_m, dist),
                        det.blast_radius_m,
                        &Hull::of(&ac.airframe.spec),
                        &mut ac.state,
                        &mut ac.damage,
                        &mut self.rng,
                    ) {
                        if was_alive && det.shooter_id == PLAYER_ID && !ac.friendly {
                            self.player_kills += 1;
                        }
                        self.record_explosion(exp, events);
                    }
                }
            } else {
                self.record_explosion(
                    ExplosionEvent {
                        pos_ned_m: det.pos_ned_m,
                        radius_m: 8.0,
                        is_aircraft_kill: false,
                    },
                    events,
                );
            }
        }
        events.missile_detonations = dets;
    }

    pub(super) fn record_explosion(&mut self, exp: ExplosionEvent, events: &mut CombatTickEvents) {
        let kind = if exp.is_aircraft_kill {
            ExplosionKind::Aircraft
        } else {
            ExplosionKind::Missile
        };
        self.record(exp, kind, events);
    }

    fn record(&mut self, exp: ExplosionEvent, kind: ExplosionKind, events: &mut CombatTickEvents) {
        self.explosions.push(ActiveExplosion {
            kind,
            pos_ned_m: exp.pos_ned_m,
            radius_m: exp.radius_m,
            age_s: 0.0,
            duration_s: kind.duration_s(),
        });
        events.explosions.push(exp);
    }
}
