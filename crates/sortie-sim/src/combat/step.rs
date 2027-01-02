//! Main fixed-timestep tick orchestration and per-aircraft flight/AI stepping.

use glam::DVec3;

use crate::ai::{AiSituation, keep_clear};
use crate::aircraft::{ControlInputs, step_aircraft};
use crate::bombs::step_bombs;
use crate::damage::{step_damage, step_over_g};
use crate::missile::{IrAircraftSource, evaluate_seeker, step_flares};
use crate::remote::Remote;
use crate::sea_targets::Decks;
use crate::sensors::{GunTarget, SensorTarget, scan_radar, solve_gun_lead};
use crate::solids::ram;
use crate::systems::spec::Device;
use crate::systems::{Motion, Navigation, Panel, Radios, Switch, fuse_s};

use super::{CombatAircraft, CombatTickEvents, CombatWorld, FireOrder, PlayerCombatCommands};

/// Starboard pylon of the computer's jets, body FRD metres; near enough for
/// all kinds that have pylons.
const AI_PYLON_BODY_M: DVec3 = DVec3::new(-0.8, 3.3, 0.5);
/// The same place in a weapon bay.
const AI_BAY_BODY_M: DVec3 = DVec3::new(0.5, 0.6, 0.8);

/// One step of the player's navigation, which leads the autopilot on.
fn navigate(nav: &mut Navigation, ac: &mut CombatAircraft, panel: &Panel, time_s: f64, dt_s: f64) {
    let s = &ac.state;
    let (heading_rad, _, bank_rad) = s.euler_rad();
    let now = Motion {
        at_m: [s.pos_ned_m.x, s.pos_ned_m.y],
        velocity_mps: [s.vel_ned_mps.x, s.vel_ned_mps.y],
        altitude_m: s.altitude_m(),
        agl_m: s.agl_m,
        heading_rad,
        bank_rad,
        on_wheels: s.gear.weight_on_wheels,
        time_s,
    };
    nav.up_front.digits_open = ac.airframe.spec.systems.digits_open_pages;
    nav.step(panel, &s.systems.electrics, now, dt_s);
    let f = &mut ac.state.systems.flight;
    f.steer_to = nav.shown_m().map(|[n, e]| (n, e));
    f.heading_set = nav.heading_set_rad;
    f.low_set_m = nav.low_m;
}

impl CombatWorld {
    /// Advances the entire combat world by one fixed simulation tick (`dt_s`).
    pub fn step_tick<F>(
        &mut self,
        player_inputs: &ControlInputs,
        player_cmds: &PlayerCombatCommands,
        ground_height_m: &F,
        dt_s: f64,
    ) -> CombatTickEvents
    where
        F: Fn(f64, f64) -> f64,
    {
        self.sim_time_s += dt_s;
        let mut events = CombatTickEvents::default();
        let (wind, time_s) = (self.wind, self.sim_time_s + self.wind_ahead_s);
        self.clouds.drift_to(time_s);
        let air = |p: DVec3| wind.at(p, -p.z - ground_height_m(p.y, -p.x), time_s);

        // Snapshot IR sources before stepping so AI seekers see consistent frame state.
        let ir_pre: Vec<IrAircraftSource> = self
            .aircraft
            .iter()
            .map(CombatAircraft::ir_source)
            .collect();

        // Record pre-step poses for swept projectile collision.
        for ac in &mut self.aircraft {
            ac.prev_pose = ac.pose();
        }

        // Collect decisions & step every aircraft through the real 6-DOF flight model.
        let mut fire_orders: Vec<FireOrder> = Vec::with_capacity(self.aircraft.len());

        for idx in 0..self.aircraft.len() {
            let ac_id = self.aircraft[idx].id;
            let is_player = self.aircraft[idx].is_player;
            let alive = self.aircraft[idx].is_alive();
            let blowing = air(self.aircraft[idx].state.pos_ned_m);
            let mut state = self.aircraft[idx].state;
            self.feel_ground(&mut state);
            // Only a pilot with switches against ice meets it.
            if is_player && !self.follower {
                let at = state.pos_ned_m;
                state.systems.air.in_cloud = self.clouds.are_at(at);
            }
            self.aircraft[idx].state = state;

            if let Remote::Puppet(p) = self.aircraft[idx].remote {
                self.aircraft[idx].state = p.next;
                // Only the whole came with the message.
                self.aircraft[idx].state.twin = None;
                self.aircraft[idx].state.multi = None;
                if alive {
                    fire_orders.push(FireOrder {
                        idx,
                        gun: p.firing,
                        ..FireOrder::default()
                    });
                } else {
                    self.aircraft[idx].destroyed_age_s += dt_s;
                }
                continue;
            }

            if !alive {
                self.aircraft[idx].destroyed_age_s += dt_s;
                let mut state = self.aircraft[idx].state;
                let spec = &self.aircraft[idx].airframe.spec;
                let hit = self.step_wreck(spec, &mut state, time_s, ground_height_m, dt_s);
                self.aircraft[idx].state = state;
                events.impacts.extend(hit.map(|h| (ac_id, h)));
                continue;
            }

            let human = match self.aircraft[idx].remote {
                Remote::Pilot(p) => Some((p.inputs, p.cmds)),
                _ => is_player.then_some((*player_inputs, *player_cmds)),
            };
            if let Some((inputs, cmds)) = human {
                let order = self.step_human_aircraft(
                    idx,
                    inputs,
                    cmds,
                    blowing,
                    time_s,
                    &ir_pre,
                    ground_height_m,
                    &mut events,
                    dt_s,
                );
                fire_orders.push(order);
            } else if let Some(order) = self.step_ai_aircraft(
                idx,
                blowing,
                time_s,
                &ir_pre,
                ground_height_m,
                &mut events,
                dt_s,
            ) {
                fire_orders.push(order);
            }
        }

        self.step_wrecks(&air, time_s, ground_height_m, &mut events, dt_s);
        if !self.follower {
            self.crash_together(&mut events);
        }
        self.step_aftermath(time_s, ground_height_m, dt_s);

        // Execute gun fire, missile launches and flare dispensing.
        self.execute_fire_orders(fire_orders, ground_height_m, &mut events, dt_s);

        // Step projectiles and resolve swept hits against all live aircraft.
        self.keeps_history |= self
            .aircraft
            .iter()
            .any(|a| !matches!(a.remote, Remote::None));
        if self.keeps_history {
            for ac in &mut self.aircraft {
                let pose = ac.pose();
                ac.history.push(pose);
            }
        }
        self.defend_ships(time_s, ground_height_m, &mut events);
        // To shells and bombs a deck is ground.
        let ships = std::mem::take(&mut self.ships);
        let decks = Decks::at(&ships, time_s);
        let or_deck_m = |x: f64, z: f64| decks.over(x, z, ground_height_m(x, z));
        let gun_hits = self.step_shells(&air, &or_deck_m, &mut events.ground_impacts, dt_s);
        let landed = if self.follower {
            Vec::new()
        } else {
            step_bombs(&self.bomb_spec, &mut self.bombs, &air, &or_deck_m, dt_s)
        };
        self.ships = ships;
        self.strike_ships(&mut events, time_s);
        if self.follower {
            events.gun_hits = gun_hits;
            let me = self.player();
            let (mut state, damage) = (me.state, me.damage);
            self.wear(&mut state, &damage, dt_s);
            self.player_mut().state = state;
            step_flares(&mut self.flares, &air, ground_height_m, dt_s);
            self.age_explosions(dt_s);
            return events;
        }
        for (id, impact) in &events.impacts {
            if let Some(ac) = self.aircraft.iter_mut().find(|a| a.id == *id) {
                impact.harm(&mut ac.damage, ac.airframe.spec.limits.toughness);
            }
        }
        self.strike_ground_targets(&mut events);
        self.land_bombs(landed, time_s, &mut events);
        self.resolve_gun_hits(gun_hits, &mut events);

        // Step flares, chaff & missiles.
        self.step_missiles_and_blasts(&air, time_s, ground_height_m, &mut events, dt_s);

        // Advance ongoing fires / fuel leaks / ground crashes.
        for idx in 0..self.aircraft.len() {
            let exp = {
                let ac = &mut self.aircraft[idx];
                step_over_g(&ac.airframe.spec.limits, &mut ac.state, dt_s);
                step_damage(
                    &mut ac.state,
                    &mut ac.damage,
                    ac.airframe.spec.limits.toughness,
                    dt_s,
                )
            };
            if let Some(e) = exp {
                self.record_explosion(e, &mut events);
            }
        }

        self.age_explosions(dt_s);
        events
    }

    /// Steps a human-controlled (local player or remote pilot) aircraft and returns its fire order.
    #[allow(clippy::too_many_arguments)]
    fn step_human_aircraft<F>(
        &mut self,
        idx: usize,
        inputs: ControlInputs,
        mut cmds: PlayerCombatCommands,
        blowing: DVec3,
        time_s: f64,
        ir_pre: &[IrAircraftSource],
        ground_height_m: &F,
        events: &mut CombatTickEvents,
        dt_s: f64,
    ) -> FireOrder
    where
        F: Fn(f64, f64) -> f64,
    {
        let ac_id = self.aircraft[idx].id;
        let is_player = self.aircraft[idx].is_player;
        if !self.aircraft[idx].is_manned() || inputs.eject {
            cmds = PlayerCombatCommands::default();
        }
        self.aircraft[idx].last_inputs = inputs;
        self.aircraft[idx].answers = Radios::is_set_to_answer(&inputs.panel)
            && (self.aircraft[idx].state.systems.electrics).powers(Device::Radios);
        let release = self.protect(idx, &inputs.panel, cmds.deploy_flare, dt_s);
        let drop = self.arm(idx, &inputs.panel, &cmds, events, dt_s);
        self.aircraft[idx].radar.follows = cmds.locked_target_id;
        self.sense(idx, &inputs.panel, ground_height_m, dt_s);
        let ac = &mut self.aircraft[idx];
        step_aircraft(
            &ac.airframe.spec,
            &mut ac.state,
            &inputs,
            blowing,
            ground_height_m,
            dt_s,
        );
        if is_player && !self.serves {
            navigate(&mut self.nav, ac, &inputs.panel, time_s, dt_s);
        }
        let from = ac.prev_pose.pos_ned_m;
        let hit = (self.solids).stop(&ac.airframe.spec, &mut ac.state, from, ground_height_m);
        let rammed = ram(&self.ships, &ac.airframe.spec, &mut ac.state, from, time_s);
        let hit = rammed.or(hit);
        events.impacts.extend(hit.map(|h| (ac_id, h)));
        let seeker = evaluate_seeker(
            self.infrared_spec(&self.aircraft[idx]),
            ac_id,
            self.aircraft[idx].state.pos_ned_m,
            self.aircraft[idx].state.vel_ned_mps,
            self.aircraft[idx].state.att,
            cmds.locked_target_id,
            ir_pre,
            cmds.master_arm && self.aircraft[idx].armament.seeker_is_cold(),
            self.aircraft[idx].aim9_count,
            &self.clouds,
            ground_height_m,
        );
        // Honest IR guidance: AIM-9 only tracks a target actually locked by its IR seeker.
        FireOrder {
            idx,
            gun: cmds.master_arm && cmds.fire_gun,
            aim9: cmds.master_arm && cmds.fire_missile,
            aim9_target: seeker.locked_target_id,
            aim120: cmds.fire_aim120.filter(|_| cmds.master_arm),
            aim120_target: cmds.locked_target_id,
            // Those after the first leave from where they hang.
            bomb: drop.then(|| cmds.drop_bomb.unwrap_or_default()),
            bay: false,
            unpowered: !self.aircraft[idx].armament.powered,
            unready: self.aircraft[idx].armament.warmed < 1.0,
            fuse_s: inputs
                .panel
                .on(Switch::BombFuse)
                .then(|| fuse_s(&inputs.panel)),
            flare: release.flare,
            chaff: release.chaff,
        }
    }

    /// Steps a fighter AI aircraft through honest sensing, tactical decisions, and flight dynamics.
    #[allow(clippy::too_many_arguments)]
    fn step_ai_aircraft<F>(
        &mut self,
        idx: usize,
        blowing: DVec3,
        time_s: f64,
        ir_pre: &[IrAircraftSource],
        ground_height_m: &F,
        events: &mut CombatTickEvents,
        dt_s: f64,
    ) -> Option<FireOrder>
    where
        F: Fn(f64, f64) -> f64,
    {
        let ac_id = self.aircraft[idx].id;
        // Honest AI sensing: forward radar scan + 6 km visual sphere. The ground hides
        // from both, clouds only from the eye.
        let own_friendly = self.aircraft[idx].friendly;
        let drone = self.aircraft[idx].ai.as_ref().is_some_and(|ai| ai.drone);
        let own_pos = self.aircraft[idx].state.pos_ned_m;
        let own_vel = self.aircraft[idx].state.vel_ned_mps;
        let own_att = self.aircraft[idx].state.att;
        let hostile_targets: Vec<SensorTarget> = self
            .aircraft
            .iter()
            .filter(|other| {
                !drone
                    && other.friendly != own_friendly
                    && other.is_manned()
                    && !other.safe
                    && other.state.agl_m >= 80.0
            })
            .map(CombatAircraft::sensor_target)
            .collect();
        let radar_seen = scan_radar(
            own_pos,
            own_vel,
            own_att,
            &hostile_targets,
            None,
            &self.aircraft[idx].radar_volume(false),
            ground_height_m,
        );
        // One that is followed by a radar turns to it.
        let follower = self.follower_of(ac_id).filter(|_| !drone);
        let nearest_enemy = hostile_targets
            .iter()
            .filter(|t| {
                let on_radar = radar_seen.iter().any(|c| c.id == t.id);
                let visual = (t.pos_ned_m - own_pos).length() <= 6_000.0
                    && self.clouds.let_see(own_pos, t.pos_ned_m, ground_height_m);
                on_radar || visual || follower == Some(t.id)
            })
            .min_by(|a, b| {
                (a.pos_ned_m - own_pos)
                    .length_squared()
                    .total_cmp(&(b.pos_ned_m - own_pos).length_squared())
            })
            .map(|e| (e.id, e.pos_ned_m, e.vel_ned_mps));

        // Visual missile-plume spotting only within 4.5 km if nothing hides it.
        // One that is heard is no heat seeker: a break against those would turn
        // the jet back into its view.
        let incoming_missile = self
            .missiles
            .iter()
            .filter(|m| {
                !drone
                    && m.shooter_id != ac_id
                    && !m.is_heard_by(ac_id)
                    && (m.pos_ned_m - own_pos).length() <= 4_500.0
                    && self.clouds.let_see(own_pos, m.pos_ned_m, ground_height_m)
            })
            .min_by(|a, b| {
                (a.pos_ned_m - own_pos)
                    .length_squared()
                    .total_cmp(&(b.pos_ned_m - own_pos).length_squared())
            })
            .map(|m| m.pos_ned_m);

        let heard_missile = self.heard_missile(ac_id).filter(|_| !drone);
        let aim120_ready = nearest_enemy
            .and_then(|(id, _, _)| self.aircraft_by_id(id))
            .is_some_and(|t| self.good_aim120_shot(&self.aircraft[idx], t, ground_height_m));

        let seeker = evaluate_seeker(
            self.infrared_spec(&self.aircraft[idx]),
            ac_id,
            own_pos,
            own_vel,
            own_att,
            nearest_enemy.map(|(id, _, _)| id),
            ir_pre,
            true,
            self.aircraft[idx].aim9_count,
            &self.clouds,
            ground_height_m,
        );

        let sit = AiSituation {
            target_pos_ned: nearest_enemy.map(|(_, p, _)| p),
            target_vel_ned: nearest_enemy.map(|(_, _, v)| v),
            incoming_missile_pos_ned: incoming_missile,
            radar_missile_pos_ned: heard_missile,
            aim120_ready,
            seeker,
            // It does not see the target's turn coming, so turning is a defence.
            gun_aim_ned: nearest_enemy
                .filter(|(_, p, _)| (*p - own_pos).length() < 1_800.0)
                .and_then(|(_, p, v)| {
                    let target = GunTarget {
                        pos_ned_m: p,
                        vel_ned_mps: v,
                        acc_ned_mps2: DVec3::ZERO,
                    };
                    solve_gun_lead(&self.gun_spec, &self.aircraft[idx].pose(), &target, blowing)
                })
                .map(|(aim, _)| aim),
            gun_rounds: self.aircraft[idx].gun.rounds_left,
            aim9_count: self.aircraft[idx].aim9_count,
            flares: self.aircraft[idx].flares_left,
        };

        let dec = {
            let state_copy = self.aircraft[idx].state;
            let pilot = self.aircraft[idx].ai.as_mut();
            pilot.map(|p| p.step(&state_copy, &sit, ground_height_m, dt_s))
        };
        let mut d = dec?;
        if !drone {
            let near = self.aircraft.iter().filter(|o| o.id != ac_id);
            let near = near.map(|o| (o.state.pos_ned_m, o.state.vel_ned_mps));
            keep_clear(&self.aircraft[idx].state, near, &mut d.controls);
        }
        // AI pilots tire as the player does, and ease off as they grey out.
        let strain = self.aircraft[idx].state.pilot_g_effect.max(0.0);
        if d.controls.pitch > 0.0 {
            d.controls.pitch *= 1.0 - 0.6 * strain;
        }
        self.aircraft[idx].last_inputs = d.controls;
        let ac = &mut self.aircraft[idx];
        step_aircraft(
            &ac.airframe.spec,
            &mut ac.state,
            &d.controls,
            blowing,
            ground_height_m,
            dt_s,
        );
        let from = ac.prev_pose.pos_ned_m;
        let hit = (self.solids).stop(&ac.airframe.spec, &mut ac.state, from, ground_height_m);
        let rammed = ram(&self.ships, &ac.airframe.spec, &mut ac.state, from, time_s);
        let hit = rammed.or(hit);
        events.impacts.extend(hit.map(|h| (ac_id, h)));
        let ac = &self.aircraft[idx];
        let left = f64::from(ac.aim120_count % 2) * 2.0 - 1.0;
        let pylon = match ac.airframe.bays {
            Some(_) => AI_BAY_BODY_M,
            None => AI_PYLON_BODY_M,
        };
        Some(FireOrder {
            idx,
            gun: d.weapons.fire_gun,
            aim9: d.weapons.fire_missile,
            aim9_target: seeker.locked_target_id,
            aim120: d
                .weapons
                .fire_aim120
                .then_some(pylon * DVec3::new(1.0, -left, 1.0)),
            aim120_target: nearest_enemy.map(|(id, _, _)| id),
            bomb: None,
            bay: false,
            unpowered: false,
            unready: false,
            fuse_s: None,
            flare: d.weapons.deploy_flare,
            chaff: d.weapons.deploy_flare,
        })
    }

    /// Steps kept wrecks (either burning hulks or pilotless jets still flying on).
    fn step_wrecks<F, W>(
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
        let mut wrecks = std::mem::take(&mut self.wrecks);
        for w in &mut wrecks {
            w.prev_pose = w.pose();
            let spec = &w.airframe.spec;
            if !w.is_alive() {
                w.destroyed_age_s += dt_s;
                self.step_wreck(spec, &mut w.state, time_s, ground_height_m, dt_s);
                continue;
            }
            // Its pilot has left it, and it flies on by itself.
            let (from, blowing) = (w.state.pos_ned_m, air(w.state.pos_ned_m));
            self.feel_ground(&mut w.state);
            let hands_off = ControlInputs::default();
            step_aircraft(
                spec,
                &mut w.state,
                &hands_off,
                blowing,
                ground_height_m,
                dt_s,
            );
            let hit = self.solids.stop(spec, &mut w.state, from, ground_height_m);
            if let Some(hit) = ram(&self.ships, spec, &mut w.state, from, time_s).or(hit) {
                hit.harm(&mut w.damage, spec.limits.toughness);
            }
            if let Some(exp) = step_damage(&mut w.state, &mut w.damage, spec.limits.toughness, dt_s)
            {
                self.record_explosion(exp, events);
            }
        }
        self.wrecks = wrecks;
    }
}
