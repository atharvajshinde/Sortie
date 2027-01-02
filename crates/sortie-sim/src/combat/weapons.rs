//! Onboard defensive/armament systems, weapon release execution, and ship defence.

use glam::DVec3;
use sortie_core::ships::Ship;

use crate::bays::Bay;
use crate::bombs::Bomb;
use crate::damage::break_part;
use crate::echo::drop_chaff;
use crate::gun::step_gun_fire;
use crate::missile::{ActiveMissile, Flare};
use crate::ship_defence::{self, Crew, Intruder, Watch};
use crate::stores::StoreKind;
use crate::systems::spec::Consumer;
use crate::systems::{
    Danger, Failures, Moment, Panel, Part, Refusal, Release, Rules, Switch, bay_of, kept_shut,
};

use super::{CombatTickEvents, CombatWorld, FireOrder, PlayerCombatCommands};

impl CombatWorld {
    /// Steps what protects aircraft `idx`, and says what leaves its dispenser.
    pub(super) fn protect(&mut self, idx: usize, panel: &Panel, press: bool, dt_s: f64) -> Release {
        if !self.aircraft[idx].airframe.armed() {
            return Release::default();
        }
        let danger = Danger {
            followed: self.aircraft[idx].defence.heard >= 2,
            missile: self.knows_of_missile(idx),
        };
        let ac = &mut self.aircraft[idx];
        ac.defence.step(
            panel,
            &ac.state.systems.electrics,
            &ac.airframe.spec.systems.defence,
            (press, danger, ac.state.gear.weight_on_wheels),
            dt_s,
        )
    }

    /// Works the stores of a jet that a person flies. Says whether a bomb is
    /// to leave now.
    pub(super) fn arm(
        &mut self,
        idx: usize,
        panel: &Panel,
        cmds: &PlayerCombatCommands,
        events: &mut CombatTickEvents,
        dt_s: f64,
    ) -> bool {
        let ac = &mut self.aircraft[idx];
        if !ac.airframe.armed() {
            return false;
        }
        let shut = |b: Bay| kept_shut(panel, b);
        ac.state.bays.shut = [shut(Bay::Side), shut(Bay::Main)];
        let moment = Moment {
            master_arm: cmds.master_arm,
            on_wheels: ac.state.gear.weight_on_wheels,
            ground_speed_mps: ac.state.vel_ned_mps.truncate().length(),
            drop: cmds.drop_bomb.is_some(),
            bays: ac.airframe.bays,
            bombs_only: ac.airframe.bombs_only(),
            doors_open: ac.airframe.bays.is_none() || ac.state.bays.open[Bay::Main as usize] >= 1.0,
        };
        let electrics = &ac.state.systems.electrics;
        let (drop, refused) = (ac.armament).step(panel, electrics, &ac.stores, &moment, dt_s);
        if ac.is_player && refused.is_some() {
            events.player_refused = refused;
        }
        drop
    }

    /// Lets a part of a flying jet break by itself, and hooks that are broken
    /// hold on to their stores.
    fn step_failures(&mut self, idx: usize, rules: Rules, dt_s: f64) {
        let ac = &mut self.aircraft[idx];
        let inside = &ac.airframe.spec.systems.inside;
        if rules.failures != Failures::Off
            && !ac.state.gear.weight_on_wheels
            && !inside.is_empty()
            && self.failure_rng.next_f64() < rules.failures.chance(dt_s)
        {
            let which = self.failure_rng.below(inside.len() as u32) as usize;
            break_part(inside[which].part, &mut ac.state, &mut ac.damage);
        }
        for side in 0..2 {
            if !ac.state.systems.faults.has(Part::Hooks(side)) {
                continue;
            }
            for i in 0..ac.stores.slots().len() {
                if u8::from(ac.stores.slots()[i].pos_body_m.y > 0.0) == side {
                    ac.stores.hang(i);
                }
            }
        }
    }

    /// Lets go of what is being thrown off a jet, once the doors are open.
    fn throw_off(&mut self, idx: usize, events: &mut CombatTickEvents, dt_s: f64) {
        let ac = &mut self.aircraft[idx];
        let Some(i) = ac.armament.leaving(dt_s) else {
            return;
        };
        if self.follower {
            // The server throws it off, and says so.
            ac.armament.has_left(i);
            return;
        }
        let bay = (ac.stores.slots().get(i)).and_then(|s| bay_of(ac.airframe.bays, i, s));
        if bay.is_some_and(|b| !ac.state.bays.ready(b)) {
            return;
        }
        ac.armament.has_left(i);
        let Some(slot) = ac.drop_slot(i) else { return };
        ac.aim9_count = ac.aim9_count.min(ac.stores.count(StoreKind::Aim9m));
        ac.aim120_count = ac.aim120_count.min(ac.stores.count(StoreKind::Aim120c));
        let st = &ac.state;
        let from = (st.pos_ned_m, st.vel_ned_mps, st.att);
        let thing = Bomb::jettison(&self.bomb_spec, (ac.id, slot.kind), slot.pos_body_m, from);
        self.bombs.push(thing.with_id(self.next_bomb_id));
        self.next_bomb_id += 1;
        events.player_jettisoned += u8::from(ac.is_player);
    }

    /// Executes gun fire, missile launches, bomb drops, jettisons, and countermeasure dispensing.
    pub(super) fn execute_fire_orders<F>(
        &mut self,
        fire_orders: Vec<FireOrder>,
        ground_height_m: &F,
        events: &mut CombatTickEvents,
        dt_s: f64,
    ) where
        F: Fn(f64, f64) -> f64,
    {
        for order in fire_orders {
            let idx = order.idx;
            let ac = &mut self.aircraft[idx];
            let order = FireOrder {
                gun: order.gun && !order.unpowered,
                aim9: order.aim9
                    && !order.unpowered
                    && (!ac.hangs_stores() || ac.stores.next(StoreKind::Aim9m, false).is_some()),
                aim120: order.aim120.filter(|_| !order.unpowered && !order.unready),
                ..order
            };
            let (aim9, aim120) = ac.waiting.pass(
                ac.airframe.bays.as_ref(),
                &mut ac.state.bays,
                order.aim9 && ac.aim9_count > 0,
                order
                    .aim120
                    .filter(|_| ac.aim120_count > 0 && order.aim120_target.is_some()),
            );
            if order.bay {
                ac.state.bays.ready(Bay::Main);
            }
            let may_drop = !ac.hangs_stores()
                || (!ac.state.gear.weight_on_wheels && ac.stores.count(StoreKind::Mk82) > 0);
            let bomb = ac.waiting.pass_bomb(
                ac.airframe.bays.as_ref(),
                &mut ac.state.bays,
                order.bomb.filter(|_| may_drop),
            );
            let order = FireOrder {
                aim9,
                aim120,
                bomb,
                ..order
            };
            let systems = &ac.airframe.spec.systems;
            if ac.state.systems.moves(systems, Consumer::WeaponBays) {
                let travel_s = ac.airframe.bays.map_or(1.0, |b| b.travel_s);
                ac.state.bays.step(travel_s, dt_s);
            }
            self.throw_off(idx, events, dt_s);
            if !self.follower {
                let rules = self.aircraft[idx].last_inputs.rules;
                self.step_failures(idx, rules, dt_s);
            }
            if !self.follower
                && let Some(from) = order.aim120
            {
                let fired = self.launch_aim120(idx, from, order.aim120_target, ground_height_m);
                events.player_missile_launched |= fired && self.aircraft[idx].is_player;
            }
            let ac = &mut self.aircraft[idx];
            let pose_start = ac.prev_pose;
            let pose_end = ac.pose();
            let systems = &ac.state.systems.hydraulics;
            ac.gun.drive = systems.power(&ac.airframe.spec.systems.hydraulics, Consumer::Gun);
            let (emitted, recoil_n) = step_gun_fire(
                &self.gun_spec,
                &mut ac.gun,
                order.gun
                    && ac
                        .state
                        .systems
                        .moves(&ac.airframe.spec.systems, Consumer::Gun),
                pose_start,
                pose_end,
                &mut self.next_proj_id,
                &mut self.projectiles,
                dt_s,
            );
            if emitted > 0 && recoil_n.abs() > 0.0 {
                let dv_body_x = recoil_n / ac.state.total_mass_kg(&ac.airframe.spec) * dt_s;
                ac.state.vel_ned_mps += ac.state.att * DVec3::new(dv_body_x, 0.0, 0.0);
            }
            if ac.is_player && emitted > 0 {
                events.player_gun_fired = true;
            }
            if order.aim9 && !self.follower && ac.aim9_count > 0 {
                ac.aim9_count -= 1;
                if ac.hangs_stores()
                    && let Some(i) = ac.stores.next(StoreKind::Aim9m, false)
                {
                    ac.drop_slot(i);
                }
                let rail_side = ac.next_rail_side;
                ac.next_rail_side = -ac.next_rail_side;
                let seed = self.rng.next_u64();
                self.missiles.push(
                    ActiveMissile::launch(
                        self.next_missile_id,
                        ac.id,
                        order.aim9_target,
                        ac.state.pos_ned_m,
                        ac.state.vel_ned_mps,
                        ac.state.att,
                        rail_side * ac.airframe.rail_half_span_m,
                        seed,
                    )
                    .of(ac.airframe.missiles()),
                );
                self.next_missile_id += 1;
                if ac.is_player {
                    events.player_missile_launched = true;
                }
            }
            if let Some(at) = order.bomb
                && !self.follower
            {
                let second = ac.armament.second_way();
                let hangs = ac.hangs_stores();
                let slot = (ac.stores.next(StoreKind::Mk82, second))
                    .filter(|_| hangs && !ac.state.gear.weight_on_wheels)
                    .and_then(|i| ac.drop_slot(i));
                let at = slot.map_or(at, |s| s.pos_body_m);
                if hangs && slot.is_none() && ac.is_player && ac.stores.count(StoreKind::Mk82) > 0 {
                    events.player_refused = Some(Refusal::Hung);
                }
                if !hangs || slot.is_some() {
                    let (pos, vel, att) = (ac.state.pos_ned_m, ac.state.vel_ned_mps, ac.state.att);
                    let mut bomb = Bomb::release(&self.bomb_spec, ac.id, at, pos, vel, att)
                        .with_id(self.next_bomb_id);
                    if let Some(s) = order.fuse_s {
                        bomb = bomb.fused(s);
                    }
                    if ac.last_inputs.panel.on(Switch::AuxiliaryRelease) {
                        bomb = bomb.unpushed(&self.bomb_spec);
                    }
                    self.next_bomb_id += 1;
                    self.bombs.push(bomb);
                    if ac.is_player {
                        events.player_bomb_dropped = true;
                    }
                }
            }
            if (order.flare || order.chaff) && !self.follower && ac.flares_left > 0 {
                ac.flares_left -= 1;
                self.flares.extend(order.flare.then(|| {
                    Flare::dispense(
                        self.next_flare_id,
                        ac.id,
                        ac.state.pos_ned_m,
                        ac.state.vel_ned_mps,
                        ac.state.att,
                        &mut self.rng,
                    )
                }));
                self.chaff.extend(order.chaff.then(|| {
                    drop_chaff(
                        self.next_flare_id,
                        ac.state.pos_ned_m,
                        ac.state.vel_ned_mps,
                        ac.state.att,
                    )
                }));
                self.next_flare_id += 1;
                if ac.is_player {
                    events.player_flare_deployed = true;
                }
            }
        }
    }

    /// Fires an AIM-120 from this place on aircraft `idx`, if it has one and
    /// its radar sees the target.
    fn launch_aim120<F>(
        &mut self,
        idx: usize,
        from_body_m: DVec3,
        target_id: Option<u32>,
        ground_height_m: &F,
    ) -> bool
    where
        F: Fn(f64, f64) -> f64,
    {
        let own = &self.aircraft[idx];
        let target = target_id.and_then(|id| self.aircraft_by_id(id));
        let Some(target) = target.filter(|t| {
            own.aim120_count > 0
                && (!own.hangs_stores() || own.stores.next(StoreKind::Aim120c, false).is_some())
                && !own.state.gear.weight_on_wheels
                && t.id != own.id
                && Self::radar_sees(own, t, ground_height_m)
        }) else {
            return false;
        };
        let st = &own.state;
        self.missiles.push(
            ActiveMissile::launch_radar(
                self.next_missile_id,
                own.id,
                &target.ir_source(),
                from_body_m,
                (st.pos_ned_m, st.vel_ned_mps, st.att),
            )
            .of(own.airframe.missiles()),
        );
        self.next_missile_id += 1;
        let ac = &mut self.aircraft[idx];
        ac.aim120_count -= 1;
        if ac.hangs_stores()
            && let Some(i) = ac.stores.next(StoreKind::Aim120c, false)
        {
            ac.drop_slot(i);
        }
        true
    }

    /// Lets every warship that has a reason shoot at the jets around it. A
    /// follower only shows the guns: the server sends the missiles.
    pub(super) fn defend_ships<F>(
        &mut self,
        time_s: f64,
        ground_height_m: &F,
        events: &mut CombatTickEvents,
    ) where
        F: Fn(f64, f64) -> f64,
    {
        if self.crews.len() != self.ships.len() {
            self.crews = Crew::all(&self.ships);
        }
        let angry = |s: &Ship| {
            [true, false]
                .iter()
                .any(|side| ship_defence::hostile(s, *side))
        };
        if !self.ships.iter().any(angry) {
            return;
        }
        let intruders: Vec<Intruder> = self
            .aircraft
            .iter()
            .filter(|a| a.is_manned() && !a.safe)
            .map(|a| Intruder {
                seen: a.ir_source(),
                friendly: a.friendly,
                grounded: a.state.gear.weight_on_wheels,
            })
            .collect();
        let mut crews = std::mem::take(&mut self.crews);
        for (i, crew) in crews.iter_mut().enumerate() {
            let ship = &self.ships[i];
            let at = ship_defence::radar_ned_m(ship, time_s);
            let watch = Watch {
                intruders: &intruders,
                missiles: &self.missiles,
                time_s,
                wind_ned_mps: self.wind.at(at, -at.z, time_s),
                ground_height_m,
            };
            ship_defence::step_guns(
                i,
                ship,
                crew,
                &watch,
                &self.ship_gun_spec,
                &mut self.next_proj_id,
                &mut self.projectiles,
            );
            if self.follower {
                continue;
            }
            if let Some(m) = ship_defence::step_launcher(i, ship, crew, &watch) {
                let id = self.next_missile_id;
                self.missiles.push(m.numbered(id, self.rng.next_u64()));
                self.next_missile_id += 1;
                events.ship_launches.push(i);
            }
        }
        self.crews = crews;
    }
}
