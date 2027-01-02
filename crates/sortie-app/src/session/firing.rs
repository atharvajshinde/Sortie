//! Choosing a target and letting weapons go.

use glam::DVec3;
use sortie_render::hud::HudMode;
use sortie_sim::stores::StoreKind;
use sortie_sim::systems::Switch;
use sortie_sim::systems::spec::Device;
use sortie_terrain::Terrain;

use super::{FlightSession, panel};

impl FlightSession {
    /// Where the next AIM-120 hangs, if one was asked for. It stays there if
    /// the world does not let it go.
    pub(super) fn next_aim120(&mut self) -> Option<DVec3> {
        if !std::mem::take(&mut self.pending_fire_aim120) {
            return None;
        }
        let hung = |s: &&sortie_sim::stores::Slot| s.loaded && s.kind == StoreKind::Aim120c;
        self.stores()
            .slots()
            .iter()
            .find(hung)
            .map(|s| s.pos_body_m)
    }

    /// Cycles locked target strictly across aircraft currently detected on the player's radar,
    /// prioritizing hostiles ahead of friendlies.
    pub fn cycle_target(&mut self, terrain: &Terrain) {
        if !self.armed() || !self.powers(Device::Radar) {
            self.locked_target_id = None;
            return;
        }
        let ground = |x: f64, z: f64| terrain.height_at(x, z);
        let mut contacts = self
            .world
            .player_radar_contacts(self.locked_target_id, &ground);
        // Sort hostiles first, then nearest slant range, then id (without
        // pinning the current lock to index 0 so repeated presses cycle cleanly).
        contacts.sort_by(|a, b| {
            a.friendly
                .cmp(&b.friendly)
                .then_with(|| a.range_m.total_cmp(&b.range_m))
                .then_with(|| a.id.cmp(&b.id))
        });
        let detected_ids: Vec<u32> = contacts.into_iter().map(|c| c.id).collect();
        if detected_ids.is_empty() {
            self.locked_target_id = None;
            self.set_note("NO RADAR CONTACTS AHEAD", panel::NOTE_S, false);
            return;
        }
        let next_idx = self
            .locked_target_id
            .and_then(|cur| detected_ids.iter().position(|&id| id == cur))
            .map_or(0, |i| (i + 1) % detected_ids.len());
        self.locked_target_id = Some(detected_ids[next_idx]);
    }

    /// Explains why the AIM-9 seeker has no IR lock.
    fn aim9_no_lock_reason(&self) -> &'static str {
        let player = self.world.player();
        if let Some(tid) = self.locked_target_id
            && let Some(tgt) = self.world.aircraft_by_id(tid).filter(|a| a.is_alive())
        {
            let rel = tgt.state.pos_ned_m - player.state.pos_ned_m;
            let range = rel.length().max(1.0);
            let nose = (player.state.att * DVec3::X).normalize();
            let off_bore = nose.dot(rel / range).clamp(-1.0, 1.0).acos();
            let max_ir = tgt.ir_source().lock_range_m(player.state.pos_ned_m);
            let gimbal = self.world.infrared_spec(player).gimbal_limit_rad * 0.75;
            if range > max_ir {
                return self.say("TOO FAR FOR AIM-9", "TOO FAR FOR R-73");
            }
            if off_bore > gimbal {
                return "POINT NOSE AT TARGET";
            }
        }
        "NO IR LOCK — TARGET IN CIRCLE"
    }

    /// Attempts to launch an AIM-9, respecting `require_missile_lock`.
    fn try_launch_aim9(&mut self, terrain: &Terrain) {
        let player = self.world.player();
        if player.aim9_count == 0 {
            self.set_note(
                self.say("NO AIM-9 LEFT", "NO R-73 LEFT"),
                panel::NOTE_S,
                true,
            );
            return;
        }
        if let Some(why) = self.missile_waits(StoreKind::Aim9m) {
            self.set_note(why, panel::NOTE_S, true);
            return;
        }
        let ground = |x: f64, z: f64| terrain.height_at(x, z);
        let seeker = self
            .world
            .player_seeker(self.locked_target_id, true, &ground);
        if self.require_missile_lock && seeker.locked_target_id.is_none() {
            let reason = self.aim9_no_lock_reason();
            self.set_note(reason, panel::NOTE_S, true);
            return;
        }
        self.pending_fire_missile = true;
        self.set_note(
            self.say("AIM-9 LAUNCHED", "R-73 LAUNCHED"),
            panel::NOTE_S,
            false,
        );
    }

    /// Attempts to launch an AIM-120 with clear feedback when blocked.
    fn try_launch_aim120(&mut self, terrain: &Terrain) {
        let player = self.world.player();
        if player.aim120_count == 0 {
            self.set_note(
                self.say("NO AIM-120 LEFT", "NO DERBY LEFT"),
                panel::NOTE_S,
                true,
            );
            return;
        }
        if player.state.gear.weight_on_wheels {
            self.set_note("CANNOT LAUNCH ON GROUND", panel::NOTE_S, true);
            return;
        }
        if let Some(why) = self.missile_waits(StoreKind::Aim120c) {
            self.set_note(why, panel::NOTE_S, true);
            return;
        }
        let ground = |x: f64, z: f64| terrain.height_at(x, z);
        let contact = self.locked_target_id.and_then(|tid| {
            let contacts = self
                .world
                .player_radar_contacts(self.locked_target_id, &ground);
            contacts.into_iter().find(|c| c.id == tid)
        });
        if contact.is_some_and(|c| c.jammed) {
            self.set_note("TARGET JAMS — GET CLOSER", panel::NOTE_S, true);
            return;
        }
        if contact.is_some_and(|c| c.remembered) {
            self.set_note("RADAR LOST SIGHT OF IT", panel::NOTE_S, true);
            return;
        }
        let valid_lock = contact.is_some();
        if !valid_lock {
            self.locked_target_id = None;
            self.set_note("NO RADAR LOCK — PRESS TAB", panel::NOTE_S, true);
            return;
        }
        self.pending_fire_aim120 = true;
        self.set_note(
            self.say("AIM-120 LAUNCHED", "DERBY LAUNCHED"),
            panel::NOTE_S,
            false,
        );
    }

    /// Fires or drops the selected weapon, or says why not.
    pub(super) fn fire_selected(&mut self, terrain: &Terrain) {
        if !self.armed() {
            return;
        }
        if !self.powers(Device::Stores) {
            self.set_note("NO WEAPON POWER", panel::NOTE_S, true);
        } else if !self.master_arm {
            self.set_note("MASTER ARM SAFE — PRESS N", panel::NOTE_S, true);
        } else {
            let player = self.world.player();
            let aim9s = player.aim9_count;
            let aim120s = player.aim120_count;
            let bombs = self.stores().count(StoreKind::Mk82);
            match self.hud_mode {
                HudMode::Nav => {
                    let locked_far = self
                        .locked_target_id
                        .and_then(|id| self.world.aircraft_by_id(id))
                        .filter(|a| a.is_alive())
                        .is_some_and(|t| {
                            (t.state.pos_ned_m - player.state.pos_ned_m).length() > 10_000.0
                        });
                    if aim120s > 0 && (locked_far || aim9s == 0) {
                        self.hud_mode = HudMode::Aim120;
                        self.try_launch_aim120(terrain);
                    } else if aim9s > 0 {
                        self.hud_mode = HudMode::Aim9;
                        self.try_launch_aim9(terrain);
                    } else if aim120s > 0 {
                        self.hud_mode = HudMode::Aim120;
                        self.try_launch_aim120(terrain);
                    } else if bombs > 0 {
                        self.hud_mode = HudMode::Bomb;
                        self.try_drop_bomb(terrain);
                    } else {
                        self.set_note("NO ORDNANCE LEFT", panel::NOTE_S, true);
                    }
                }
                HudMode::Gun => {
                    let ground = |x: f64, z: f64| terrain.height_at(x, z);
                    let seeker = self
                        .world
                        .player_seeker(self.locked_target_id, true, &ground);
                    if aim9s > 0
                        && (seeker.locked_target_id.is_some() || !self.require_missile_lock)
                    {
                        self.pending_fire_missile = true;
                        self.set_note(
                            self.say("AIM-9 LAUNCHED", "R-73 LAUNCHED"),
                            panel::NOTE_S,
                            false,
                        );
                    } else if aim9s > 0 {
                        self.hud_mode = HudMode::Aim9;
                        let reason = self.aim9_no_lock_reason();
                        self.set_note(reason, panel::NOTE_S, true);
                    } else if aim120s > 0 {
                        self.hud_mode = HudMode::Aim120;
                        self.try_launch_aim120(terrain);
                    } else if bombs > 0 {
                        self.hud_mode = HudMode::Bomb;
                        self.set_note("NO MISSILES — SWITCHED TO BOMB", panel::NOTE_S, false);
                    } else {
                        self.set_note("NO MISSILES LEFT", panel::NOTE_S, true);
                    }
                }
                HudMode::Aim9 => self.try_launch_aim9(terrain),
                HudMode::Aim120 => self.try_launch_aim120(terrain),
                HudMode::Bomb => self.try_drop_bomb(terrain),
            }
        }
    }

    /// The second button on the panel releases as the first one does.
    pub(super) fn step_second_button(&mut self, terrain: &Terrain) {
        let second = self.inputs.panel.on(Switch::AlternateRelease);
        if second && !std::mem::replace(&mut self.second_was_down, second) {
            self.fire_selected(terrain);
        }
        self.second_was_down = second;
    }
}
