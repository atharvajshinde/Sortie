//! A flight for the camera (`--reel`) in a session.

use glam::{DQuat, DVec3, Quat};
use sortie_render::aircraft::AircraftInstance;
use sortie_render::jumper::Aboard;
use sortie_sim::combat::PlayerCombatCommands;
use sortie_sim::frames;

use super::FlightSession;
use crate::aftermath::pilot_at;
use crate::cameras::CameraPose;
use crate::drawn::Blend;
use crate::reel::{Act, Others, Reel, Seen};

/// How a model is turned that flies with this attitude.
fn model_turn(att: DQuat) -> DQuat {
    frames::sim_quat_to_render_gltf(att).as_dquat().normalize()
}

impl FlightSession {
    pub(super) fn step_reel(&mut self, ground: &impl Fn(f64, f64) -> f64, dt_s: f64) {
        let st = &self.world.player().state;
        let seen = Seen {
            at_m: st.render_pos_m(),
            turn: frames::sim_quat_to_render_gltf(st.att).as_dquat(),
            vel_mps: frames::ned_to_render_vec(st.vel_ned_mps),
        };
        if let Some(reel) = &mut self.reel {
            reel.step(dt_s, &seen, ground);
        }
    }

    /// The reel's hands for this tick; false if it leaves the jet alone.
    pub(super) fn reel_flies(&mut self, cmds: &mut PlayerCombatCommands) -> bool {
        let Some(reel) = &mut self.reel else {
            return false;
        };
        cmds.fire_gun |= reel.acts(Act::Gun);
        cmds.fire_missile |= reel.acts(Act::Missile);
        cmds.deploy_flare |= reel.acts(Act::Flare);
        if cmds.fire_missile {
            let foe = self.world.aircraft.iter().find(|a| !a.is_player);
            cmds.locked_target_id = cmds.locked_target_id.or(foe.map(|a| a.id));
        }
        cmds.master_arm |= cmds.fire_gun || cmds.fire_missile;
        let hands = reel.flies(&self.world.player().state, &self.inputs);
        if let Some(inputs) = hands {
            self.inputs = inputs;
        }
        hands.is_some()
    }

    pub(super) fn reel_view(&self, pose: &mut CameraPose, blend: Blend, jet_m: DVec3, turn: Quat) {
        let Some(reel) = &self.reel else {
            return;
        };
        let st = &self.world.player().state;
        let jet = Seen {
            at_m: jet_m,
            turn: turn.as_dquat().normalize(),
            vel_mps: frames::ned_to_render_vec(st.vel_ned_mps),
        };
        let foe = self.world.aircraft.iter().find(|a| !a.is_player).map(|a| {
            let drawn = blend.aircraft(a);
            Seen {
                at_m: drawn.render_pos_m(),
                turn: model_turn(drawn.att),
                vel_mps: frames::ned_to_render_vec(a.state.vel_ned_mps),
            }
        });
        let own = self.world.player().id;
        let missile = self.world.missiles.iter().find(|m| m.shooter_id == own);
        let missile = missile.map(|m| {
            let v = m.vel_ned_mps;
            let att =
                frames::quat_from_euler_ned(v.y.atan2(v.x), (-v.z).atan2(v.x.hypot(v.y)), 0.0);
            Seen {
                at_m: frames::ned_to_render_pos(blend.missile(m)),
                turn: model_turn(att),
                vel_mps: frames::ned_to_render_vec(v),
            }
        });
        let pilot = self.world.player().escape.map(|e| Seen {
            at_m: pilot_at(&e, blend),
            turn: jet.turn,
            vel_mps: frames::ned_to_render_vec(e.vel_ned_mps),
        });
        let others = Others {
            foe,
            missile,
            pilot,
        };
        let v = reel.view(&jet, &others, st.mach);
        pose.pos_m = v.pos_m;
        pose.basis = v.basis;
        pose.vertical_fov_rad = v.fov_rad as f32;
        pose.draw_cockpit = false;
    }

    pub(super) fn reel_pilot(&self, reel: &Reel, jet: &mut AircraftInstance) -> Option<Aboard> {
        if !self.world.player().is_alive() || self.world.player().state.ejection.is_some() {
            return None;
        }
        jet.anim.crew_apart = true;
        let eye = jet.position_rel_m + jet.rotation * self.eye_point_local;
        let time_s = reel.time_s() as f32;
        Some(Aboard {
            eye: (eye, jet.rotation),
            gaze: reel.gaze(),
            breath: 0.5 - 0.5 * (1.9 * time_s).cos(),
            time_s,
            shaken: reel.drama(),
        })
    }
}
