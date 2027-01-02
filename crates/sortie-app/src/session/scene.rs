//! What the renderer is given of a flight: the jets, the world round them and
//! the HUD.

use glam::{DVec3, Vec3};
use sortie_core::ramp::LandingLight;
use sortie_render::aircraft::{AircraftAnim, AircraftInstance, CockpitControls, CockpitInstance};
use sortie_render::avionics::{
    AvionicsState, MAX_THREATS, RwrThreat, SelectedWeapon, StoresReadout, TextLine, ThreatLevel,
    WarningLamps,
};
use sortie_render::clouds::CloudWeather;
use sortie_render::hud::{
    FUNNEL_POINTS, GunSightMode, HudBomb, HudFunnelPoint, HudGaze, HudGuide, HudMissileCue,
    HudMode, HudRadarContact, HudState, HudSteering, HudSteerpoint, HudStyle, HudTargetCue,
    MAX_HUD_CONTACTS, SteerName,
};
use sortie_render::scene::{FallingStore, Ordnance, Scene};
use sortie_render::ships::ShipScene;
use sortie_render::sky::{SkyPalette, SkyView};
use sortie_sim::animation::AircraftAnimationState;
use sortie_sim::atmosphere::AtmosphereSample;
use sortie_sim::combat::CombatAircraft;
use sortie_sim::fbw::FbwMode;
use sortie_sim::frames;
use sortie_sim::gun::{BodyPose, GunTrace};
use sortie_sim::missile::SeekerTone;
use sortie_sim::remote::Remote;
use sortie_sim::sensors::{GunTarget, gun_sight, solve_gun_lead};
use sortie_sim::stores::StoreKind;
use sortie_sim::systems::Switch;
use sortie_sim::systems::spec::Device;
use sortie_terrain::{SkyPreset, Terrain};

use super::ending::seen_from_seat;
use super::{CrashDemo, FlightSession, HIT_MARKER_S, panel, runway_name};
use crate::aftermath::{canopy_off, jumpers, loose_parts, pilot_at, rocket_fire, slots_torn};
use crate::airflow::Viewer;
use crate::boom::{Noisy, arrival};
use crate::cameras::{CameraMode, CameraPose, FreeCamera};
use crate::cockpit::Eye;
use crate::drawn::Blend;
use crate::effects_sim::burnt;
use crate::flexing::Flexing;
use crate::pilot::Motion;
use crate::pilot::body::{Held, Push};
use crate::pilot::scan::{self, Own};
use crate::tremor::{Forces, Heard};
use crate::wardrobe::Dress;

impl FlightSession {
    /// Marks of mouse steering on the screen; `circle` and `nose` are
    /// directions in the world.
    fn hud_steering(
        &self,
        pose: &CameraPose,
        aspect: f32,
        circle: Option<DVec3>,
        nose: DVec3,
    ) -> Option<HudSteering> {
        let uv = |dir: DVec3| {
            project_world_to_uv(
                &pose.basis,
                pose.pos_m,
                pose.vertical_fov_rad,
                aspect,
                pose.pos_m + dir * 1000.0,
            )
        };
        if let Some([right, pull]) = self.steering.stick() {
            return Some(HudSteering::Stick { right, pull });
        }
        let (u, v, in_front) = uv(circle?)?;
        Some(HudSteering::Circle {
            uv: [u, v],
            in_front,
            nose_uv: uv(nose).filter(|n| n.2).map(|n| [n.0, n.1]),
        })
    }

    /// The jets on the apron, on their wheels, near enough to matter.
    /// The livery of an aircraft of this flight.
    fn livery_of(&self, ac: &CombatAircraft) -> &str {
        // Its wreck stays behind when the player gets a new jet.
        if ac.id == self.world.player().id {
            return &self.squad.player;
        }
        let named = self.mission.as_ref().and_then(|m| m.livery_of(ac.id));
        self.squad.other(ac.id, ac.friendly, named)
    }

    /// The liveries in the air at this moment, and on the apron.
    pub fn dresses(&self) -> impl Iterator<Item = Dress> {
        let of = |ac: &CombatAircraft| (ac.airframe.spec.id.clone(), self.livery_of(ac).to_owned());
        let own = &self.world.airframe.spec.id;
        let parked = self
            .parked
            .first()
            .map(|_| (own.clone(), self.squad.wingmen.clone()));
        self.world.aircraft.iter().map(of).chain(parked)
    }

    fn parked_instances(&self, cam_pos: DVec3) -> Vec<AircraftInstance> {
        let spec = &self.world.airframe.spec;
        // Struts pressed a little; the shadow comes with the scenery.
        const SQUAT_M: f64 = 0.06;
        let livery = self.squad.numbers.of(&spec.id, &self.squad.wingmen);
        let height_m = spec.gear.main_l.contact_body_m[2] - SQUAT_M;
        let mut out = Vec::new();
        for (k, jet) in self.parked.iter().enumerate() {
            let rel = (jet.ground_m + DVec3::Y * height_m - cam_pos).as_vec3();
            let distance_m = rel.length();
            if distance_m > self.parked_range_m {
                continue;
            }
            let lod = if distance_m < self.parked_detail_m {
                1
            } else if distance_m < 900.0 {
                2
            } else {
                3
            };
            let att = frames::quat_from_euler_ned(jet.heading_rad, 0.0, 0.0);
            out.push(AircraftInstance {
                model: 0,
                livery,
                position_rel_m: rel,
                rotation: frames::sim_quat_to_render_gltf(att),
                anim: AircraftAnim {
                    gear_nose_deploy: 1.0,
                    gear_main_l_deploy: 1.0,
                    gear_main_r_deploy: 1.0,
                    gear_nose_compress_m: SQUAT_M as f32,
                    gear_main_l_compress_m: SQUAT_M as f32,
                    gear_main_r_compress_m: SQUAT_M as f32,
                    nozzle_open: 0.7,
                    canopy_open: if k % 3 == 1 { 1.0 } else { 0.0 },
                    lights_off: true,
                    // Each carries a different loadout.
                    loadout: (k % self.stores_spec.loadouts.len().max(1)) as u8 + 1,
                    ..AircraftAnim::default()
                },
                forced_lod: Some(lod),
                agl_m: None,
            });
        }
        out
    }

    /// Extracts a render-ready [`Scene`] snapshot for the active camera mode.
    pub fn build_scene(
        &mut self,
        terrain: &Terrain,
        free_cam: &FreeCamera,
        width: u32,
        height: u32,
        dt_s: f64,
    ) -> Scene {
        let aspect = width as f32 / height.max(1) as f32;
        let sun_dir = self.sun_dir();
        let mut night = self.sky.night(self.sky_elapsed_s);
        self.eclipse_sky(&mut night);
        let palette = sky_palette(terrain, self.haze);
        self.count_targets(self.world.player().state.render_pos_m(), terrain);
        // Where the simulation has them, so what looks hidden is.
        let drift_m = self.world.clouds.drift_m();
        let drifted_s = drift_m.length() / self.day.wind.speed_mps.max(0.1);
        let clouds = CloudWeather {
            drift_m,
            time_s: self.world.clouds.time_s(),
            ..CloudWeather::new(&self.day, drifted_s)
        };

        let blend = self.blend();
        let player = self.world.player();
        let p_state = self.drawn_player(blend);
        let (hdg_rad, pitch_rad, roll_rad) = p_state.euler_rad();

        let jet_pos = p_state.render_pos_m();
        let jet_vel_render = frames::ned_to_render_vec(p_state.vel_ned_mps);
        let jet_rot = frames::sim_quat_to_render_gltf(p_state.att);
        let jet_basis = frames::sim_quat_to_render_basis(p_state.att);
        let anim = to_render_anim(&p_state.animation_state(&self.world.airframe.spec), 0.0, 0);

        let ground = |x: f64, z: f64| terrain.height_at(x, z);
        self.ramp.step(
            &self.world.airframe.spec,
            &p_state,
            self.inputs.panel.on(Switch::Chocks),
            self.online,
            dt_s,
        );
        self.note = self.note.map(|(n, s)| (n, s - dt_s)).filter(|n| n.1 > 0.0);
        if self.note.is_none() {
            self.note_amber = false;
        }
        self.camera.react(p_state.tas_mps, dt_s);
        let firing = self.pending_fire_gun && self.master_arm;
        // Outside views too: they show the pilot's head turning.
        let own = Own {
            state: &p_state,
            eye_m: jet_pos + (jet_rot * self.eye_point_local).as_dvec3(),
            axes: jet_basis,
        };
        let sight = scan::sight(
            &self.world,
            blend,
            &own,
            self.locked_target_id,
            self.hud_mode,
            terrain,
        );
        self.body.alarmed = !sight.missiles.is_empty();
        self.camera.mode = self.ending.view(self.camera.mode);
        self.body.fear = self.ending.fear();
        let (right, up, forward) = jet_basis;
        let flies_to = seen_from_seat(jet_vel_render, right, up, forward);
        self.camera.gripped = self.ending.look(flies_to);
        let touchdown_mps = if p_state.gear.weight_on_wheels {
            self.last_climb_mps.take().map_or(0.0, |c| (-c).max(0.0))
        } else {
            self.last_climb_mps = Some(p_state.climb_rate_mps());
            0.0
        };
        let circle = self.steering.circle().map(frames::ned_to_render_vec);
        self.camera.steer_to = self
            .steering
            .view_to()
            .map(|v| frames::ned_to_render_vec(v).as_vec3());
        let motion = Motion {
            firing: self.frame_events.player_gun_fired,
            released: self.frame_events.player_missile_launched
                || self.frame_events.player_bomb_dropped,
            ..scan::motion(&p_state, self.eye_point_local, touchdown_mps)
        };
        self.camera.look(&sight, &motion, dt_s);
        self.body.step(
            &Held {
                pitch: self.ending.haul(self.inputs.pitch as f32),
                roll: self.inputs.roll as f32,
                yaw: self.inputs.yaw as f32,
                throttle: self.inputs.throttle as f32,
                trigger: firing,
                gear_down: self.inputs.gear_down,
            },
            &Push {
                motion,
                wheels: self.shaking.wheels,
                joint: self.shaking.joint,
                look_turn_rad: self.camera.head.torso_yaw_rad(),
            },
            dt_s as f32,
        );
        // Outside, the view stays level when the jet begins to tumble.
        let (seen_rot, seen_basis) = if player.is_alive() || self.camera.mode.is_cockpit() {
            self.level_since = None;
            (jet_rot, jet_basis)
        } else {
            let heading = *self.level_since.get_or_insert(hdg_rad);
            let level = frames::quat_from_euler_ned(heading, 0.0, 0.0);
            (
                frames::sim_quat_to_render_gltf(level),
                frames::sim_quat_to_render_basis(level),
            )
        };
        let mut pose = self.camera.evaluate(
            jet_pos,
            jet_vel_render,
            seen_rot,
            seen_basis,
            self.eye_point_local,
            &ground,
            dt_s,
        );
        let risen = Vec3::Y * self.ending.risen_m() as f32;
        pose.pos_m += (jet_rot * risen).as_dvec3();
        pose.head_offset_m += risen;
        if pose.draw_cockpit {
            let seat = Vec3::Y * self.kit.seat_m as f32;
            pose.pos_m += (jet_rot * seat).as_dvec3();
            pose.head_offset_m += seat;
        }
        let outside = self
            .crash_demo
            .is_some_and(|d| matches!(d.0, CrashDemo::Chute | CrashDemo::Splash))
            && !self.ending.is_dark();
        // From the seat a film goes along with the pilot who leaves it.
        let filmed = self.projector.is_some() && self.camera.mode.is_cockpit();
        let watched = player
            .escape
            .filter(|_| self.ending.is_drifting() || outside || filmed);
        if let Some(e) = watched {
            let at = pilot_at(&e, blend);
            self.chute_cam.film(&mut pose, &e, at, &ground, dt_s);
        }
        let filmed = self.is_filmed();
        self.film_view(&mut pose, jet_pos, jet_rot);
        self.reel_view(&mut pose, blend, jet_pos, jet_rot);
        let shakes = motion.buffet;
        let pull = ((p_state.nz_g.abs() - 3.0) / 6.0).clamp(0.0, 1.0) as f32;
        self.rush = shakes.max(0.8 * pull);

        // The chase camera flies along, the others are passed by.
        let (ear_m, rides) = match self.camera.mode {
            _ if filmed => (pose.pos_m, true),
            _ if let Some(r) = &self.reel => (pose.pos_m, r.rides()),
            CameraMode::FreeFly => (free_cam.pos_m, false),
            CameraMode::Flyby => (pose.pos_m, false),
            CameraMode::Cockpit | CameraMode::Padlock | CameraMode::Chase => (pose.pos_m, true),
        };
        self.rides = rides;
        // Whoever flies along never hears their own boom: the cone stays behind.
        let realistic = self.air.realistic;
        let mute = |a: &CombatAircraft| realistic && rides && a.is_player;
        let jets = self
            .world
            .aircraft
            .iter()
            .filter(|a| a.is_alive() && !mute(a));
        let noisy = jets.map(|a| Noisy {
            id: a.id,
            pos_m: a.state.render_pos_m(),
            vel_mps: frames::ned_to_render_vec(a.state.vel_ned_mps),
            mach: a.state.mach,
            ridden: a.is_player && rides,
        });
        self.boom = self.ears.listen(ear_m, noisy, dt_s);
        self.din = self.others_fire.listen(&self.world, ear_m);
        self.outruns_sound = !rides && p_state.mach > 1.0 && self.ears.outrun_by(player.id);
        self.engine_way = (0.0, 0.0);
        if realistic && !rides {
            let sound_mps = AtmosphereSample::at_altitude(p_state.altitude_m()).speed_of_sound_mps;
            if let Some(a) = arrival(ear_m, jet_pos, jet_vel_render, sound_mps) {
                let loud = (ENGINE_NEAR_M / a.distance_m.max(ENGINE_NEAR_M)).powf(0.8);
                self.engine_way = ((1.0 - loud) as f32, (a.pitch - 1.0) as f32);
            }
        }
        if self.boom > 0.0 {
            tracing::debug!("sonic boom, loudness {:.2}", self.boom);
            // The pilot feels little of it.
            let felt = if self.camera.mode.is_cockpit() {
                0.35
            } else {
                1.0
            };
            self.camera.strike(self.boom * felt);
        }
        if watched.is_none() {
            self.camera.tremble(&mut pose, dt_s);
        }
        let scrapes = self.scrapes();
        let rolls = (p_state.gear.weight_on_wheels || scrapes) && player.is_alive();
        let over_ground = p_state.vel_ned_mps.truncate().length() as f32;
        self.shaking = self.tremor.step(
            self.time_s,
            &Forces {
                rolling_mps: rolls.then_some(over_ground),
                soft_ground: p_state.gear.soft_ground || scrapes,
                touchdown_mps: touchdown_mps.max(self.ran_into().unwrap_or(0.0)) as f32,
                afterburner: p_state.engine.afterburner as f32,
                rush: self.rush,
                cas_mps: p_state.cas_mps as f32,
                dread: self.ending.shake(),
            },
        );
        if rides {
            self.tremor.shake(&mut pose, self.camera.reaction);
        } else {
            // Heard from afar, only the engine carries.
            self.shaking = Heard::default();
        }
        self.tour_view(&mut pose, jet_pos, jet_rot);
        let wind = frames::ned_to_render_vec(self.world.known_wind(p_state.pos_ned_m, &ground));
        let airspeed_mps = if rides {
            (jet_vel_render - wind).as_vec3()
        } else {
            Vec3::ZERO
        };

        self.eye = (pose.draw_cockpit).then(|| Eye::new(&pose, jet_rot, aspect, self.cinema));

        let mission_wp = self.mission.as_ref().and_then(|rt| {
            let idx = rt.latest.active_waypoint?;
            let wp = rt.desc.waypoints.get(idx)?;
            let pos = DVec3::new(wp.render_x_m, wp.altitude_m, wp.render_z_m);
            let rel = pos - pose.pos_m;
            let dist = rel.length() as f32;
            let bearing = (rel.x.atan2(-rel.z))
                .rem_euclid(std::f64::consts::TAU)
                .to_degrees() as f32;
            Some(HudSteerpoint {
                screen_uv: project_world_to_uv(
                    &pose.basis,
                    pose.pos_m,
                    pose.vertical_fov_rad,
                    aspect,
                    pos,
                )
                .filter(|&(_, _, in_front)| in_front)
                .map(|(u, v, _)| [u, v]),
                bearing_deg: bearing,
                distance_m: dist,
                label: SteerName::new(&wp.label),
            })
        });

        let guide = self.mission.as_ref().and_then(|rt| {
            let wp = rt.desc.waypoints.get(rt.latest.active_waypoint?)?;
            let at = DVec3::new(wp.render_x_m, wp.altitude_m, wp.render_z_m);
            let (u, v, in_front) =
                project_world_to_uv(&pose.basis, pose.pos_m, pose.vertical_fov_rad, aspect, at)?;
            let rel = at - jet_pos;
            Some(HudGuide {
                uv: [u, v],
                in_front,
                distance_m: rel.x.hypot(rel.z) as f32,
                label: SteerName::new(&wp.label),
            })
        });

        let project = |at: DVec3| {
            project_world_to_uv(&pose.basis, pose.pos_m, pose.vertical_fov_rad, aspect, at)
                .filter(|&(_, _, in_front)| in_front)
                .map(|(u, v, _)| [u, v])
        };
        // With bombs selected the way to the range matters, not home.
        let to_range = (self.hud_mode == HudMode::Bomb)
            .then(|| {
                let marked = self.marked_spot(terrain).map(|at| (at, "LASER"));
                marked.or(self.range.center_m.map(|at| (at, "RANGE")))
            })
            .flatten()
            .map(|(at, label)| {
                let rel = at - pose.pos_m;
                HudSteerpoint {
                    screen_uv: project(at),
                    bearing_deg: (rel.x.atan2(-rel.z))
                        .rem_euclid(std::f64::consts::TAU)
                        .to_degrees() as f32,
                    distance_m: rel.length() as f32,
                    label: SteerName::new(label),
                }
            });
        let led = to_range.or(mission_wp).or_else(|| {
            terrain.desc.airfields.first().map(|af| {
                let af_pos = DVec3::new(af.center_x_m, af.elevation_m + 5.0, af.center_z_m);
                let rel = af_pos - pose.pos_m;
                let dist = rel.length() as f32;
                let bearing = (rel.x.atan2(-rel.z))
                    .rem_euclid(std::f64::consts::TAU)
                    .to_degrees() as f32;
                HudSteerpoint {
                    screen_uv: project_world_to_uv(
                        &pose.basis,
                        pose.pos_m,
                        pose.vertical_fov_rad,
                        aspect,
                        af_pos,
                    )
                    .filter(|&(_, _, in_front)| in_front)
                    .map(|(u, v, _)| [u, v]),
                    bearing_deg: bearing,
                    distance_m: dist,
                    label: runway_name(af.heading_deg),
                }
            })
        });

        let steerpoint = self.steer_cue(led, pose.pos_m, project);

        // Live radar contacts (real aircraft in forward cone with terrain LOS), RWR and AIM-9 seeker.
        let power = self.panel_power();
        let powered = self.powers(Device::Radar);
        let radar_sim = if powered {
            self.world
                .player_radar_contacts(self.locked_target_id, &ground)
        } else {
            Vec::new()
        };
        // Drop radar lock honestly when the target leaves the radar picture or drops behind terrain.
        if let Some(tid) = self.locked_target_id
            && !radar_sim.iter().any(|c| c.id == tid)
        {
            let still_alive = self.world.aircraft_by_id(tid).is_some_and(|a| a.is_alive());
            self.locked_target_id = None;
            if still_alive && powered && self.hud_style != HudStyle::Minimal {
                self.note = Some(("LOCK LOST — TURN TO TARGET", panel::NOTE_S));
                self.note_amber = true;
            }
        }
        let contacts = self.drawn_contacts(&radar_sim);
        let radar_hostiles = radar_sim.iter().filter(|c| !c.friendly).count().min(255) as u8;
        let mut hud_contacts = [None; MAX_HUD_CONTACTS];
        let mut hc = 0;
        for c in radar_sim.iter().filter(|c| !c.locked) {
            if hc >= MAX_HUD_CONTACTS {
                break;
            }
            if let Some(ac) = self.world.aircraft_by_id(c.id).filter(|a| a.is_alive())
                && let Some([u, v]) = project(blend.aircraft(ac).render_pos_m())
            {
                hud_contacts[hc] = Some(HudRadarContact {
                    screen_u: u,
                    screen_v: v,
                    range_m: c.range_m as f32,
                    friendly: c.friendly && self.answers(c.id),
                });
                hc += 1;
            }
        }

        let rwr_sim = if self.powers(Device::Defence) {
            self.world.player_rwr_threats(&ground)
        } else {
            Vec::new()
        };
        let mut threats = [None; MAX_THREATS];
        for (slot, th) in threats.iter_mut().zip(rwr_sim.iter()) {
            *slot = Some(RwrThreat {
                azimuth_rad: th.azimuth_rad as f32,
                strength: th.strength as f32,
                level: match th.level {
                    0 => ThreatLevel::Search,
                    1 => ThreatLevel::Track,
                    _ => ThreatLevel::Launch,
                },
                symbol: TextLine::new(std::str::from_utf8(&th.symbol).unwrap_or("?")),
            });
        }

        let armed = self.powers(Device::Stores);
        let seeker =
            self.world
                .player_seeker(self.locked_target_id, self.master_arm && armed, &ground);
        self.seeker_tone = if armed && self.hud_mode == HudMode::Aim9 {
            seeker.tone
        } else {
            SeekerTone::Silent
        };

        let own_pose = BodyPose {
            pos_ned_m: p_state.pos_ned_m,
            vel_ned_mps: p_state.vel_ned_mps,
            att: p_state.att,
            ..player.pose()
        };
        // Both rails of the funnel pass where rounds of these ages are now.
        let mut funnel = [None; FUNNEL_POINTS];
        if self.hud_mode == HudMode::Gun && self.master_arm {
            for (k, point) in funnel.iter_mut().enumerate() {
                let f = k as f64 / (FUNNEL_POINTS - 1) as f64;
                let age = FUNNEL_AGES_S[0] + (FUNNEL_AGES_S[1] - FUNNEL_AGES_S[0]) * f;
                *point = funnel_round(&self.gun_trace, blend, age).and_then(|ned| {
                    let at = frames::ned_to_render_pos(ned);
                    Some(HudFunnelPoint {
                        uv: project(at)?,
                        half_span_rad: FUNNEL_HALF_SPAN_M / (at - pose.pos_m).length() as f32,
                    })
                });
            }
        }
        let bomb_fall = (self.hud_mode == HudMode::Bomb)
            .then(|| self.predict_bomb(&p_state, &ground))
            .flatten();
        let bombs_left = self.stores().count(StoreKind::Mk82);

        // Locked target HUD TD box + ballistic gun lead pipper.
        let hud_target = self
            .locked_target_id
            .and_then(|id| self.world.aircraft_by_id(id))
            .filter(|a| a.is_alive())
            .map(|tgt| {
                let tgt_state = blend.aircraft(tgt);
                let tgt_render = tgt_state.render_pos_m();
                let (u, v, in_front) = project_world_to_uv(
                    &pose.basis,
                    pose.pos_m,
                    pose.vertical_fov_rad,
                    aspect,
                    tgt_render,
                )
                .unwrap_or((0.5, 0.5, false));
                let rel_ned = tgt_state.pos_ned_m - p_state.pos_ned_m;
                let range_m = rel_ned.length().max(1.0);
                let closure_mps =
                    -(tgt_state.vel_ned_mps - p_state.vel_ned_mps).dot(rel_ned / range_m);
                let nose_ned = (p_state.att * DVec3::X).normalize();
                let off_bore_deg = nose_ned
                    .dot(rel_ned / range_m)
                    .clamp(-1.0, 1.0)
                    .acos()
                    .to_degrees();
                let gun_target = GunTarget {
                    pos_ned_m: tgt_state.pos_ned_m,
                    vel_ned_mps: tgt_state.vel_ned_mps,
                    ..tgt.gun_target()
                };
                let wind = self.world.known_wind(own_pose.pos_ned_m, &ground);
                let lcos = gun_sight(&self.world.gun_spec, &own_pose, &gun_target, wind);
                let gun_pipper_uv = match self.gun_sight {
                    GunSightMode::Lead => {
                        solve_gun_lead(&self.world.gun_spec, &own_pose, &gun_target, wind)
                            .and_then(|(aim, _)| project(frames::ned_to_render_pos(aim)))
                    }
                    GunSightMode::Lcos => {
                        lcos.and_then(|g| project(frames::ned_to_render_pos(g.point_ned_m)))
                    }
                };

                HudTargetCue {
                    screen_u: u,
                    screen_v: v,
                    in_front,
                    range_m: range_m as f32,
                    closure_mps: closure_mps as f32,
                    off_boresight_deg: off_bore_deg as f32,
                    gun_pipper_uv,
                    gun_hits: lcos.is_some_and(|g| g.miss_m < GUN_HIT_M) && range_m < GUN_RANGE_M,
                    friendly: tgt.friendly && tgt.answers,
                    jammed: radar_sim.iter().any(|c| c.locked && c.jammed),
                }
            });

        let nose = DVec3::from(jet_basis.2.map(f64::from));
        let radar_mode = self.hud_mode == HudMode::Aim120;
        let (zone, shoot) = if radar_mode {
            self.world
                .player_aim120_zone(self.locked_target_id, self.master_arm)
        } else {
            (seeker.dlz, seeker.in_shoot_zone)
        };
        let ir_max_range_m = self
            .locked_target_id
            .and_then(|id| self.world.aircraft_by_id(id))
            .filter(|a| a.is_alive())
            .map_or(0.0, |t| {
                t.ir_source().lock_range_m(p_state.pos_ned_m) as f32
            });
        let missile_cue = HudMissileCue {
            seeker_az_rad: seeker.seeker_az_rad as f32,
            seeker_el_rad: seeker.seeker_el_rad as f32,
            locked: seeker.locked_target_id.is_some(),
            in_shoot_zone: shoot,
            r_max_m: zone.r_max_m as f32,
            r_ne_m: zone.r_ne_m as f32,
            r_min_m: zone.r_min_m as f32,
            ir_max_range_m,
        };

        let page = self.page_text();
        let fuel_low = p_state.is_fuel_low(&self.world.airframe.spec);
        let hud = HudState {
            heading_deg: hdg_rad.to_degrees() as f32,
            pitch_rad: pitch_rad as f32,
            roll_rad: roll_rad as f32,
            // Standing still, only the wind has a direction.
            alpha_rad: if p_state.gear.weight_on_wheels && p_state.tas_mps < 20.0 {
                0.0
            } else {
                p_state.alpha_rad as f32
            },
            beta_rad: p_state.beta_rad as f32,
            // Iced probes tell too little.
            cas_kt: (p_state.cas_mps * p_state.systems.air.probe_share() * 1.943844) as f32,
            mach: p_state.mach as f32,
            altitude_m: p_state.altitude_m() as f32,
            agl_m: p_state.agl_m as f32,
            pull_up: self.handling == super::Handling::Assisted && scan::pull_up(&p_state, ground),
            climb_mps: p_state.climb_rate_mps() as f32,
            nz_g: p_state.nz_g as f32,
            throttle: self.inputs.throttle as f32,
            afterburner: p_state.engine.afterburner as f32,
            fuel_kg: p_state.fuel_kg as f32,
            fuel_low,
            fuel_gauge_kg: Some(
                p_state
                    .systems
                    .fuel
                    .gauge_kg(&self.world.airframe.spec.systems.fuel, &self.inputs.panel)
                    as f32,
            ),
            gear_deploy: p_state.gear.deploy as f32,
            airbrake: p_state.fbw.surfaces.airbrake_frac as f32,
            fbw_normal: self.inputs.fbw_mode == FbwMode::Normal,
            autopilot: self.autopilot_text(),
            landing: self.landing_needles(),
            look: self.hud_look(page),
            heading_set_deg: (self.world.nav.heading_set_rad)
                .map(|h| h.to_degrees().rem_euclid(360.0) as f32),
            crashed: p_state.gear.crashed || player.damage.destroyed,
            vertical_fov_rad: pose.vertical_fov_rad,
            camera_label: pose.label,
            show_symbology: !matches!(self.camera.mode, CameraMode::Flyby | CameraMode::FreeFly)
                && !self.ending.is_running()
                && player.is_alive(),
            show_help: self.show_help,
            mode: self.hud_mode,
            master_arm: self.master_arm,
            armed: self.armed(),
            gun_rounds: player.gun.rounds_left,
            has_gun: player.gun.capacity_rounds > 0,
            aim9_count: player.aim9_count,
            aim120_count: player.aim120_count,
            aim120_clock: (self.world.player_aim120_clock()).map(|(on, s)| (on, s as f32)),
            flares: player.flares_left,
            target: hud_target,
            contacts: hud_contacts,
            radar_hostiles,
            steerpoint,
            guide,
            missile: missile_cue,
            gun_cross_uv: (self.armed() && !self.camera.mode.is_cockpit())
                .then(|| {
                    let muzzle = DVec3::from_array(self.world.gun_spec.muzzle_body_m);
                    let far = p_state.att * (muzzle + DVec3::X * GUN_RANGE_M);
                    project(frames::ned_to_render_pos(p_state.pos_ned_m + far))
                })
                .flatten(),
            funnel,
            bomb: HudBomb {
                count: bombs_left,
                impact_uv: bomb_fall.and_then(|b| project(frames::ned_to_render_pos(b.pos_ned_m))),
                fall_s: bomb_fall.map_or(0.0, |b| b.fall_s as f32),
                arms: bomb_fall.is_some_and(|b| b.arms),
                result: self.bomb_result.map(|r| r.0),
            },
            gaze: self.camera.mode.is_cockpit().then(|| HudGaze {
                off_nose_rad: self.camera.head.off_nose_rad(),
                yaw_rad: self.camera.head.yaw_rad(),
                label: self.camera.focus.map_or("", |f| f.kind.label()),
                note: "",
            }),
            note: self.note.map_or("", |n| n.0),
            note_amber: self.note_amber,
            hit_marker: if self.hud_style != HudStyle::Minimal {
                (self.hit_marker_s / HIT_MARKER_S).clamp(0.0, 1.0) as f32
            } else {
                0.0
            },
            gun_sight: self.gun_sight,
            style: self.hud_style,
            missile_from_rad: (rwr_sim.iter())
                .filter(|t| t.level >= 2)
                .max_by(|a, b| a.strength.total_cmp(&b.strength))
                .map(|t| t.azimuth_rad as f32),
            steering: self.hud_steering(&pose, aspect, circle, nose),
            taxi_too_fast: self.ramp.too_fast,
            ground_mps: p_state.vel_ned_mps.truncate().length() as f32,
            ..HudState::default()
        };

        // Build complete WarningLamps & AvionicsState from real simulation state.
        let engine_fire = player.damage.on_fire;
        let [engine, right_engine] = self.engine_readouts();
        let each_engine = self.single_engines();
        let mut gauges = [engine, right_engine].into_iter().chain(each_engine);
        let engine_fail = gauges.any(|e| e.is_some_and(|e| e.failed));
        let flcs_fault = self.inputs.fbw_mode == FbwMode::Direct || player.damage.flcs_degraded;
        let stall = p_state.alpha_rad.to_degrees() > 21.0 && !p_state.gear.weight_on_wheels;
        let launch = rwr_sim.iter().any(|t| t.level >= 2);
        let bits = [engine_fail, fuel_low, stall, launch];
        let bits = (0u32..).zip(bits).fold(self.fault_bits(), |all, (k, on)| {
            all | u128::from(on) << (100 + k)
        });
        let master_caution = self.cockpit.caution(bits);
        let inside = self.part_lamps();
        let mut stores = StoresReadout {
            master_arm: self.master_arm,
            selected: match self.hud_mode {
                HudMode::Nav => SelectedWeapon::None,
                HudMode::Gun => SelectedWeapon::Gun,
                HudMode::Aim9 => SelectedWeapon::Aim9,
                HudMode::Aim120 => SelectedWeapon::Aim120,
                HudMode::Bomb => SelectedWeapon::Bomb,
            },
            gun_rounds: player.gun.rounds_left,
            aim9_count: player.aim9_count,
            aim9_carried: player.aim9_carried,
            aim120_count: player.aim120_count,
            aim120_carried: player.aim120_carried,
            bombs: bombs_left,
            seeker_lock: if radar_mode {
                self.locked_target_id.is_some()
            } else {
                seeker.locked_target_id.is_some()
            },
            flares: player.flares_left,
            chaff: player.flares_left,
            ..StoresReadout::default()
        };
        self.fill_stores(&mut stores);
        let mut avionics = AvionicsState {
            engine: engine.unwrap_or_default(),
            right_engine,
            each_engine,
            contacts,
            threats,
            stores,
            lamps: WarningLamps {
                master_caution,
                engine_fire,
                engine_fail,
                fuel_low,
                flcs_fault: flcs_fault || inside.flcs_fault,
                stall,
                ..inside
            },
            elapsed_s: self.world.sim_time_s as f32,
            power,
            brightness: self.cockpit.brightness(&self.inputs.panel),
            booting: self.cockpit.booting(),
            screens: self.cockpit.views(self.hud_mode, self.armed()),
            lamp_test: self.cockpit.lamp_test(),
            systems: self.systems_readout(),
            test: self.test_readout(&p_state),
            recorder: self.recorder_readout(terrain),
            page,
            altimeter_off_m: self.world.nav.altimeter_off_m() as f32,
            ball_off_rad: 0.35 * (self.inputs.panel.knob(Switch::AttitudeTrim) - 0.5),
            ..AvionicsState::default()
        };

        self.fill_pages(&mut avionics);
        let films = self.fill_sensors(&mut avionics, pose.pos_m, terrain);

        let lit = self.powers(Device::ExteriorLights);
        // Helper collecting all visible external aircraft instances (skipping player in cockpit views).
        let collect_aircraft = |cam_pos: DVec3, include_player: bool| -> Vec<AircraftInstance> {
            let mut list = Vec::with_capacity(self.world.aircraft.len());
            let flying = self.world.aircraft.iter().filter(|a| a.is_alive());
            for ac in flying.chain(self.world.shown_wrecks()) {
                if ac.is_player && !include_player {
                    continue;
                }
                let drawn = if ac.is_player {
                    self.drawn_player(blend)
                } else {
                    blend.aircraft(ac)
                };
                let pos = drawn.render_pos_m();
                let rel = (pos - cam_pos).as_vec3();
                let turn = frames::sim_quat_to_render_gltf(drawn.att);
                if rel.length() > 35_000.0 {
                    continue;
                }
                let tips_empty = if ac.is_player {
                    self.stores().wingtips_empty()
                } else if !ac.stores.slots().is_empty() {
                    ac.stores.wingtips_empty()
                } else {
                    AIM9_PER_JET.saturating_sub(ac.aim9_count)
                };
                let mut anim = to_render_anim(
                    &ac.state.animation_state(&ac.airframe.spec),
                    self.wheels.get(&ac.id).map_or(0.0, |w| w.travel_m) as f32,
                    tips_empty,
                );
                anim.lights_off = !ac.is_manned() || (ac.is_player && !lit);
                anim.ejected = ac.state.ejection.is_some();
                anim.canopy_off = canopy_off(ac, blend, pos, turn);
                anim.burnt = burnt(ac);
                anim.flex = self.flex_of(ac.id, Flexing::shape);
                anim.loose = loose_parts(ac, blend, pos, turn);
                let glance = self.glances.get(&ac.id).copied().unwrap_or_default();
                (anim.head_yaw_rad, anim.head_pitch_rad) = (glance.yaw_rad, glance.pitch_rad);
                if matches!(ac.remote, Remote::Puppet(_)) {
                    // The server says how its pilot has switched them.
                    anim.landing_light = panel::nose_lamp(&ac.last_inputs.panel);
                    anim.lamps = panel::lamps_of(&ac.last_inputs.panel);
                }
                if ac.is_player {
                    let head = &self.camera.head;
                    (anim.head_yaw_rad, anim.head_pitch_rad) = (head.yaw_rad(), head.pitch_rad());
                    anim.loadout = self.loadout as u8 + 1;
                    anim.stores_gone = self.stores().gone_mask();
                    anim.landing_light = self.lamp();
                    anim.lamps = self.jet_lamps();
                } else if let Some(loadout) = ac.stores.loadout {
                    anim.loadout = loadout as u8 + 1;
                    anim.stores_gone = ac.stores.gone_mask();
                } else if !ac.airframe.pair_in_model {
                    // The first loadout is the bare pair of AIM-9Ms.
                    anim.loadout = 1;
                    anim.stores_gone = (1 << tips_empty) - 1;
                }
                if ac.airframe.bays.is_some() && anim.bay_side_open + anim.bay_main_open <= 0.0 {
                    // Nothing to see behind shut doors but the tanks outside.
                    let tanks = tank_bits(if ac.is_player {
                        self.stores().slots()
                    } else {
                        ac.stores.slots()
                    });
                    if tanks == 0 {
                        anim.loadout = 0;
                    }
                    anim.stores_gone |= !tanks;
                }
                let slots = if ac.is_player {
                    self.stores().slots()
                } else {
                    ac.stores.slots()
                };
                anim.tanks_gone = built_in_tanks_gone(ac);
                let kind = &ac.airframe.spec.id;
                anim.stores_gone |= slots_torn(ac, slots, anim.loose.gone);
                list.push(AircraftInstance {
                    model: self.models.iter().position(|m| m == kind).unwrap_or(0) as u8,
                    livery: self.squad.numbers.of(kind, self.livery_of(ac)),
                    position_rel_m: rel,
                    rotation: turn,
                    anim,
                    forced_lod: None,
                    agl_m: Some(ac.state.agl_m as f32),
                });
            }
            list.extend(self.parked_instances(cam_pos));
            list
        };

        let ordnance = |cam_pos: DVec3| Ordnance {
            bombs: self
                .world
                .bombs
                .iter()
                .map(|b| FallingStore {
                    position_rel_m: (frames::ned_to_render_pos(blend.bomb(b)) - cam_pos).as_vec3(),
                    rotation: frames::sim_quat_to_render_gltf(b.att),
                    part: b.kind,
                })
                .collect(),
            range: self.range.props(&self.world.ground_targets),
            jumpers: jumpers(&self.world, blend, cam_pos, &ground),
            aboard: None,
            aboard_comes: self.night_film.is_some() && self.wants_film || self.reel.is_some(),
        };

        let ships = || ShipScene {
            ships: self.world.ships.clone(),
            time_s: blend.age_s(self.clock_s()),
        };

        let ramp = |cam_pos: DVec3| {
            (self.ramp).scene(
                self.lamp(),
                &self.world.airframe.spec,
                &p_state,
                terrain,
                cam_pos,
            )
        };
        let people = |cam_pos: DVec3| self.ramp.people(terrain, cam_pos);

        let me = self.world.player().state.pos_ned_m;
        let smoke_wind = frames::ned_to_render_vec(self.world.known_wind(me, &ground));

        let around = |cam_pos: DVec3| {
            let mut night = night;
            if let Some(s) = &mut night.shadow {
                let off = cam_pos - jet_pos;
                s.middle_rel_m[0] -= off.x as f32;
                s.middle_rel_m[1] -= off.z as f32;
            }
            night
        };
        if self.camera.mode == CameraMode::FreeFly && !filmed {
            let mut sc = free_cam.scene(width, height);
            sc.view.sun_dir = sun_dir;
            sc.palette = palette;
            sc.aircraft = collect_aircraft(sc.camera_pos_m, true);
            sc.effects = self
                .effects
                .build_effect_scene(&self.world, blend, sc.camera_pos_m);
            let fire = rocket_fire(&self.world, blend, sc.camera_pos_m, smoke_wind);
            sc.effects.particles.extend(fire);
            let eye = Viewer {
                pos_m: sc.camera_pos_m,
                forward: Vec3::from(sc.view.camera.forward),
                airspeed_mps,
                sun_dir: Vec3::from(sun_dir),
            };
            self.air
                .build(&self.world, blend, &p_state, &eye, &mut sc.effects.vapor);
            sc.ordnance = ordnance(sc.camera_pos_m);
            sc.ships = ships();
            sc.ramp = ramp(sc.camera_pos_m);
            sc.people = people(sc.camera_pos_m);
            sc.clouds = clouds;
            sc.night = around(sc.camera_pos_m);
            sc.hud = Some(hud);
            sc.time_s = self.time_s;
            return sc;
        }

        let mut effects = self
            .effects
            .build_effect_scene(&self.world, blend, pose.pos_m);
        (effects.particles).extend(rocket_fire(&self.world, blend, pose.pos_m, smoke_wind));
        let eye = Viewer {
            pos_m: pose.pos_m,
            forward: Vec3::from(pose.basis.forward),
            airspeed_mps,
            sun_dir: Vec3::from(sun_dir),
        };
        // Dust near a long lens would look like scratches on the film.
        if self.film_hush() < 0.5 {
            self.air
                .build(&self.world, blend, &p_state, &eye, &mut effects.vapor);
        }
        if pose.draw_cockpit {
            let own = |from: DVec3| {
                let all = collect_aircraft(jet_pos + from, true);
                let near = |a: &AircraftInstance| a.position_rel_m.length();
                all.into_iter().min_by(|a, b| near(a).total_cmp(&near(b)))
            };
            let filmed = films.and_then(own);
            Scene {
                view: SkyView {
                    camera: pose.basis,
                    vertical_fov_rad: pose.vertical_fov_rad,
                    aspect,
                    camera_altitude_m: pose.pos_m.y as f32,
                    sun_dir,
                },
                camera_pos_m: pose.pos_m,
                palette,
                show_terrain: true,
                test_mesh: None,
                aircraft: collect_aircraft(pose.pos_m, false),
                people: people(pose.pos_m),
                cockpit: Some(CockpitInstance {
                    rotation: jet_rot,
                    head_offset_m: pose.head_offset_m,
                    g_effect: if self.g_vision {
                        // Lack of oxygen darkens the view as G does.
                        let air = &p_state.systems.air;
                        p_state.pilot_g_effect.max(air.hypoxia) as f32
                    } else {
                        0.0
                    },
                    fog: p_state.systems.air.blind() as f32,
                    controls: CockpitControls {
                        stick_pitch: self.body.stick().x,
                        stick_roll: self.body.stick().y,
                        yaw: self.body.stick().z,
                        throttle: self.body.throttle(),
                        canopy_open: anim.canopy_open,
                        gear_lever_down: self.body.lever_down(),
                        canopy_gone: p_state.ejection.is_some(),
                    },
                    hud,
                    avionics,
                    switches: self.cockpit.shown(),
                    lights: self.cabin_lights(),
                    // A steady camera would look into the collar of a body
                    // that swings far, so it swings less with it.
                    pilot: self
                        .shows_body()
                        .then(|| self.body.pose(0.4 + 0.6 * self.camera.head.feel.shake)),
                    filmed,
                    working: self.flex_of(player.id, |f| f.cockpit(self.shaking.wheels)),
                }),
                hud: None,
                effects,
                ui_overlay: None,
                dark: None,
                ordnance: ordnance(pose.pos_m),
                ships: ships(),
                ramp: ramp(pose.pos_m),
                clouds,
                night: around(pose.pos_m),
                studio: None,
                time_s: self.time_s,
            }
        } else {
            let mut aircraft = collect_aircraft(pose.pos_m, true);
            let own = (jet_pos - pose.pos_m).as_vec3();
            let off = |a: &&mut AircraftInstance| a.position_rel_m.distance_squared(own);
            let aboard = (aircraft.iter_mut())
                .min_by(|a, b| off(a).total_cmp(&off(b)))
                .and_then(|jet| self.film_pilot(jet));
            Scene {
                view: SkyView {
                    camera: pose.basis,
                    vertical_fov_rad: pose.vertical_fov_rad,
                    aspect,
                    camera_altitude_m: pose.pos_m.y as f32,
                    sun_dir,
                },
                camera_pos_m: pose.pos_m,
                palette,
                show_terrain: true,
                test_mesh: None,
                aircraft,
                people: people(pose.pos_m),
                cockpit: None,
                hud: Some(hud),
                effects,
                ui_overlay: None,
                dark: None,
                ordnance: Ordnance {
                    aboard,
                    ..ordnance(pose.pos_m)
                },
                ships: ships(),
                ramp: ramp(pose.pos_m),
                clouds,
                night: around(pose.pos_m),
                studio: None,
                time_s: self.time_s,
            }
        }
    }
}

/// Within this distance the engine is at its loudest, metres.
const ENGINE_NEAR_M: f64 = 45.0;

/// A round this close to a jet's centre hits it, metres, and the farthest a
/// shot is worth taking.
const GUN_HIT_M: f64 = 4.5;

const GUN_RANGE_M: f64 = 1_000.0;

/// Ages of the rounds that the funnel is drawn through, seconds.
const FUNNEL_AGES_S: [f64; 2] = [0.2, 1.4];

/// Half the wingspan the funnel is drawn for, metres.
const FUNNEL_HALF_SPAN_M: f32 = 4.73;

/// AIM-9 missiles a jet starts with, one per wingtip rail.
const AIM9_PER_JET: u8 = 2;

/// Where the funnel's imagined round of `age_s` is, between the two rounds
/// nearest to that age, NED metres.
fn funnel_round(trace: &GunTrace, blend: Blend, age_s: f64) -> Option<DVec3> {
    let mut newer = None;
    for r in trace.rounds() {
        let at = blend.projectile(r);
        if r.age_s >= age_s {
            let Some((age, from)) = newer else {
                return Some(at);
            };
            let f: f64 = (age_s - age) / (r.age_s - age);
            return Some(DVec3::lerp(from, at, f));
        }
        newer = Some((r.age_s, at));
    }
    None
}

/// Colours of the air over a map; `haze` is against what is usual there.
fn sky_palette(terrain: &Terrain, haze: f32) -> SkyPalette {
    let mut palette = match terrain.desc.sky {
        SkyPreset::Temperate => SkyPalette::temperate(),
        SkyPreset::HighDesert => SkyPalette::sierra(),
        SkyPreset::Nordic => SkyPalette::nordic(),
    };
    palette.haze_density_per_m *= haze;
    palette
}

/// Converts simulation animation angles into renderer animation values, with
/// the wheels' rolled distance and the number of missiles fired.
pub fn to_render_anim(
    a: &AircraftAnimationState,
    wheel_travel_m: f32,
    missiles_fired: u8,
) -> AircraftAnim {
    AircraftAnim {
        wheel_travel_m,
        missiles_fired,
        flaperon_l_rad: a.flaperon_l_rad,
        flaperon_r_rad: a.flaperon_r_rad,
        lef_l_rad: a.lef_l_rad,
        lef_r_rad: a.lef_r_rad,
        stabilator_l_rad: a.stabilator_l_rad,
        stabilator_r_rad: a.stabilator_r_rad,
        rudder_rad: a.rudder_rad,
        airbrake_l_rad: a.airbrake_l_rad,
        airbrake_r_rad: a.airbrake_r_rad,
        gear_nose_deploy: a.gear_nose_deploy,
        gear_nose_steer_rad: a.gear_nose_steer_rad,
        gear_nose_compress_m: a.gear_nose_compress_m,
        gear_main_l_deploy: a.gear_main_l_deploy,
        gear_main_l_compress_m: a.gear_main_l_compress_m,
        gear_main_r_deploy: a.gear_main_r_deploy,
        gear_main_r_compress_m: a.gear_main_r_compress_m,
        canopy_open: a.canopy_open,
        nozzle_open: a.nozzle_open,
        nozzle_apart: a.nozzle_apart,
        plume_apart: a.plume_apart,
        afterburner_plume: a.afterburner_plume,
        tailhook_deploy: a.tailhook_deploy,
        nozzle_vector_rad: a.nozzle_vector_rad,
        nozzle_yaw_rad: a.nozzle_yaw_rad,
        nozzle_split_rad: a.nozzle_split_rad,
        canard_l_rad: a.canard_l_rad,
        canard_r_rad: a.canard_r_rad,
        bay_side_open: a.bay_side_open,
        bay_main_open: a.bay_main_open,
        wing_sweep: a.wing_sweep,
        probe: a.probe,
        landing_light: LandingLight::Landing,
        ..AircraftAnim::default()
    }
}

/// Which wing tanks have left that are part of the jet's model, port and
/// starboard.
fn built_in_tanks_gone(ac: &CombatAircraft) -> [bool; 2] {
    let mut gone = [false; 2];
    if let Some(spec) = &ac.airframe.stores {
        let built_in = |k| spec.store(k).is_some_and(|s| s.part.as_deref() == Some(""));
        for s in ac.stores.slots().iter().filter(|s| !s.loaded) {
            if built_in(s.kind) {
                gone[usize::from(s.pos_body_m.y > 0.0)] = true;
            }
        }
    }
    gone
}

/// Bit of each slot that holds a fuel tank.
fn tank_bits(slots: &[sortie_sim::stores::Slot]) -> u32 {
    (slots.iter().enumerate())
        .filter(|(_, s)| s.kind.is_tank())
        .fold(0, |bits, (i, _)| bits | 1 << i)
}

/// Projects a render-world point into normalized screen `(u, v, in_front)`.
pub fn project_world_to_uv(
    basis: &sortie_render::camera::CameraBasis,
    cam_pos: DVec3,
    vertical_fov_rad: f32,
    aspect: f32,
    world_pos: DVec3,
) -> Option<(f32, f32, bool)> {
    let rel = (world_pos - cam_pos).as_vec3();
    let x_cam = rel.dot(Vec3::from(basis.right));
    let y_cam = rel.dot(Vec3::from(basis.up));
    let z_cam = rel.dot(Vec3::from(basis.forward));
    if z_cam.abs() < 1e-4 {
        return None;
    }
    let tan_half_y = (vertical_fov_rad * 0.5).tan().max(1e-4);
    let tan_half_x = tan_half_y * aspect.max(0.1);
    let ndc_x = x_cam / (z_cam.abs() * tan_half_x);
    let ndc_y = y_cam / (z_cam.abs() * tan_half_y);
    let u = ndc_x * 0.5 + 0.5;
    let v = 0.5 - ndc_y * 0.5;
    Some((u, v, z_cam > 0.0))
}
