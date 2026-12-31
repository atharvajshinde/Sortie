//! What the pilot sees of radar, defence and cameras.

use glam::DVec3;
use sortie_render::avionics::{
    AvionicsState, CameraLook, DefenceReadout, DisplayPage, MAX_CONTACTS, MOST_MARKS, MOST_MOVING,
    RadarContact, RadarReadout, SensorReadout, TextLine,
};
use sortie_render::camera::CameraBasis;
use sortie_sim::combat::PLAYER_ID;
use sortie_sim::frames::{ned_to_render_pos, render_to_ned_pos, sim_quat_to_render_basis};
use sortie_sim::sensors::{RadarContactSim, has_terrain_los};
use sortie_sim::systems::spec::Device;
use sortie_sim::systems::{DispenserMode, JammerState, LINES, RadarHealth, RadarMode, Switch};
use sortie_terrain::Terrain;

use super::{FlightSession, panel, project_world_to_uv};
use crate::cockpit::Look;

/// Farthest that the camera makes anything out, m (estimated).
const CAMERA_M: f64 = 40_000.0;
/// Frames between two of its pictures.
const CAMERA_EVERY: u8 = 6;
/// It looks up no farther than this, radians (estimated).
const CAMERA_UP_RAD: f64 = 0.6;
/// Farthest that the laser measures, m (estimated).
const LASER_M: f64 = 18_000.0;
/// The camera for the HUD sees this much from top to bottom, radians.
const AHEAD_RAD: f32 = 0.42;
/// Ships and vehicles echo so much more than a jet (estimated).
const SHIP_REACH: f64 = 2.0;

/// What the camera looks at.
struct Aim {
    name: String,
    at_m: DVec3,
    tracks: bool,
}

impl FlightSession {
    /// Locks what the radar has found in a mode for close combat, and tells
    /// what is new on the warning receiver. Once per frame.
    pub(super) fn step_sensors(&mut self) {
        let player = self.world.player();
        if self.locked_target_id.is_none()
            && self.armed()
            && let Some(id) = player.radar.grabbed
        {
            self.locked_target_id = Some(id);
            self.set_note("LOCKED", panel::NOTE_S, false);
        }
        let heard = self.world.player().defence.heard;
        self.threat_rose = heard > self.threat_before;
        self.threat_before = heard;
    }

    /// Asks for flares and chaff, or says why none leave.
    pub(super) fn ask_flares(&mut self) {
        let player = self.world.player();
        let why = match player.defence.dispenser {
            _ if !self.armed() => None,
            _ if player.state.gear.weight_on_wheels => Some("NO FLARES ON THE GROUND"),
            DispenserMode::Off => Some("DISPENSER OFF"),
            DispenserMode::Standby => Some("DISPENSER IN STANDBY"),
            _ => None,
        };
        match why {
            Some(why) => self.set_note(why, panel::NOTE_S, false),
            None => self.pending_deploy_flare = true,
        }
    }

    /// The camera of this jet, if it has one, has power.
    fn camera_state(&self) -> Option<&'static str> {
        let panel = &self.inputs.panel;
        if !self.cockpit.has_page(DisplayPage::Sensor) {
            Some("NO CAMERA")
        } else if !self.powers(Device::Stores) {
            Some("NO POWER")
        } else if panel.on(Switch::SensorRight) || panel.at(Switch::SensorPower) == 2 {
            Some("CAMERA OFF")
        } else if panel.at(Switch::SensorPower) == 1 {
            Some("STANDBY")
        } else {
            None
        }
    }

    /// Whether the camera at `eye` can look at a place, render metres.
    fn in_view(&self, eye: DVec3, at: DVec3, terrain: &Terrain) -> bool {
        let to = at - eye;
        let far = to.length().max(1.0);
        let ground = |x: f64, z: f64| terrain.height_at(x, z);
        far < CAMERA_M
            && (to.y / far).asin() < CAMERA_UP_RAD
            && has_terrain_los(
                render_to_ned_pos(eye),
                // Above the ground on which it stands.
                render_to_ned_pos(at + DVec3::Y * 3.0),
                &ground,
            )
    }

    /// Ships and vehicles that still stand, always in the same order.
    pub(super) fn ground_objects(&self) -> Vec<(String, DVec3)> {
        let time_s = self.world.sim_time_s + self.world.wind_ahead_s;
        let ships = self.world.ships.iter().filter(|s| !s.is_sinking());
        let ships = ships.map(|s| {
            let middle = s.pose(time_s).world(DVec3::Y * 6.0);
            (format!("{:?}", s.kind).to_uppercase(), middle)
        });
        let vehicles = (self.world.ground_targets.iter()).filter(|t| !t.destroyed());
        let vehicles = vehicles.map(|t| {
            let name = format!("{:?}", t.kind).to_uppercase();
            (name, ned_to_render_pos(t.pos_ned_m) + DVec3::Y)
        });
        ships.chain(vehicles).collect()
    }

    fn camera_targets<'a>(
        &'a self,
        eye: DVec3,
        terrain: &'a Terrain,
    ) -> impl Iterator<Item = (String, DVec3)> + 'a {
        let all = self.ground_objects().into_iter();
        all.filter(move |(_, at)| self.in_view(eye, *at, terrain))
    }

    /// Counts what the camera can choose from, while a screen shows it.
    pub(super) fn count_targets(&mut self, eye: DVec3, terrain: &Terrain) {
        let (weapon, armed) = (self.hud_mode, self.armed());
        if !armed {
            self.count_cameras();
        } else if self.cockpit.shows(DisplayPage::Sensor, weapon, armed) {
            let count = self.camera_targets(eye, terrain).count();
            self.cockpit.note_targets(count);
        }
    }

    /// What the pilot has chosen, else the locked jet, else the steerpoint,
    /// else what is ahead.
    fn camera_aim(&self, eye: DVec3, terrain: &Terrain) -> Aim {
        let chosen = self.cockpit.camera().target;
        let mut seen = self.camera_targets(eye, terrain);
        if chosen > 0
            && let Some((name, at_m)) = seen.nth(chosen - 1)
        {
            return Aim {
                name,
                at_m,
                tracks: true,
            };
        }
        let locked = self.locked_target_id;
        let jet = locked.and_then(|id| self.world.aircraft_by_id(id));
        if let Some(jet) = jet.filter(|j| j.is_alive()) {
            let at_m = jet.state.render_pos_m();
            if self.in_view(eye, at_m, terrain) {
                return Aim {
                    name: "TARGET".to_owned(),
                    at_m,
                    tracks: true,
                };
            }
        }
        let point = self.world.nav.steerpoint().map(|p| {
            let [n, e] = p.at_m;
            let ground = terrain.height_at(e, -n);
            (p.label.clone(), DVec3::new(e, ground, -n))
        });
        if let Some((name, at_m)) = point.filter(|p| self.in_view(eye, p.1, terrain)) {
            return Aim {
                name,
                at_m,
                tracks: false,
            };
        }
        let (_, up, ahead) = sim_quat_to_render_basis(self.world.player().state.att);
        let [up, ahead] = [up, ahead].map(|v| DVec3::from(v.map(f64::from)));
        Aim {
            name: "AHEAD".to_owned(),
            at_m: eye + (ahead - 0.05 * up) * 5_000.0,
            tracks: false,
        }
    }

    /// Where the laser meets a target or the ground, if it is armed.
    fn laser_spot(&self, eye: DVec3, aim: &Aim, terrain: &Terrain) -> Option<DVec3> {
        let on_ground = self.world.player().state.gear.weight_on_wheels;
        if !self.inputs.panel.on(Switch::LaserArm) || on_ground {
            return None;
        }
        let to = aim.at_m - eye;
        if aim.tracks {
            return (to.length() < LASER_M).then_some(aim.at_m);
        }
        let step = 40.0;
        let along = to.normalize_or_zero() * step;
        let points = (1..(LASER_M / step) as usize).map(|i| eye + along * i as f64);
        let mut points = points.skip_while(|p| p.y > terrain.height_at(p.x, p.z));
        points.next()
    }

    /// The place that the laser of the camera marks, for the HUD.
    pub(super) fn marked_spot(&self, terrain: &Terrain) -> Option<DVec3> {
        if self.camera_state().is_some() || !self.inputs.panel.on(Switch::LaserArm) {
            return None;
        }
        let eye = self.world.player().state.render_pos_m();
        let aim = self.camera_aim(eye, terrain);
        self.laser_spot(eye, &aim, terrain)
    }

    /// Radar, defence and cameras, seen from `eye`.
    /// Returns where a camera is that films the jet itself, from its middle.
    pub(super) fn fill_sensors(
        &self,
        a: &mut AvionicsState,
        eye: DVec3,
        terrain: &Terrain,
    ) -> Option<DVec3> {
        a.radar = self.radar_readout(eye, terrain);
        a.defence = self.defence_readout();
        let mut films = None;
        let shown = (self.cockpit).shows(DisplayPage::Sensor, self.hud_mode, self.armed());
        if shown && !self.armed() {
            films = self.fill_onboard(a);
        } else if shown {
            self.fill_camera(a, eye, terrain);
        }
        let share = |look| self.cockpit.look(look).map_or(0.0, |l| l.1);
        let bright = share(Look::PictureBrightness);
        let panel = &self.inputs.panel;
        if bright > 0.0 && self.powers(Device::Stores) && !panel.on(Switch::SensorLeft) {
            let (right, up, forward) = sim_quat_to_render_basis(self.world.player().state.att);
            a.cameras[1] = Some(CameraLook {
                basis: CameraBasis { right, up, forward },
                fov_rad: AHEAD_RAD,
                every: CAMERA_EVERY,
            });
            a.hud_picture = [bright, share(Look::PictureContrast)];
        }
        let night = self.cockpit.look(Look::NightCamera);
        if night.is_some_and(|l| l.0 == "on") && self.powers(Device::Hud) {
            a.night_camera = share(Look::NightCameraBrightness);
        }
        films
    }

    fn fill_camera(&self, a: &mut AvionicsState, eye: DVec3, terrain: &Terrain) {
        if let Some(why) = self.camera_state() {
            a.sensor.state = TextLine::new(why);
            return;
        }
        let set = self.cockpit.camera();
        let aim = self.camera_aim(eye, terrain);
        let basis = CameraBasis::look_at(eye, aim.at_m, DVec3::Y);
        let fov_deg = set.fov_deg;
        let look = CameraLook {
            basis,
            fov_rad: fov_deg.to_radians(),
            every: CAMERA_EVERY,
        };
        let (right, up, ahead) = sim_quat_to_render_basis(self.world.player().state.att);
        let to = (aim.at_m - eye).normalize_or(DVec3::Y);
        let part = |axis: [f32; 3]| to.dot(DVec3::from(axis.map(f64::from)));
        let jets = (self.world.aircraft.iter())
            .filter(|j| j.id != PLAYER_ID && j.is_alive())
            .map(|j| j.state.render_pos_m());
        let objects = self.ground_objects().into_iter().map(|o| o.1).chain(jets);
        let mut marks = objects.filter_map(|at| {
            let (u, v, ahead) = project_world_to_uv(&look.basis, eye, look.fov_rad, 1.0, at)?;
            let inside = ahead && [u, v].iter().all(|x| (0.02..0.98).contains(x));
            (inside && self.in_view(eye, at, terrain)).then_some([u, v])
        });
        let hidden = self
            .world
            .clouds
            .hide(render_to_ned_pos(eye), render_to_ned_pos(aim.at_m));
        a.sensor = SensorReadout {
            state: TextLine::new(if hidden { "CLOUDS" } else { "" }),
            name: TextLine::new(&aim.name),
            tracks: aim.tracks,
            laser_m: (self.laser_spot(eye, &aim, terrain)).map(|at| (at - eye).length() as f32),
            off_deg: [
                part(right).atan2(part(ahead)).to_degrees() as f32,
                part(up).asin().to_degrees() as f32,
            ],
            fov_deg,
            gain: set.gain,
            level: set.level,
            inverted: set.inverted,
            marks: std::array::from_fn::<_, MOST_MARKS, _>(|_| marks.next()),
            onboard: false,
        };
        a.cameras[0] = (!hidden).then_some(look);
    }

    fn radar_readout(&self, eye: DVec3, terrain: &Terrain) -> RadarReadout {
        let player = self.world.player();
        let radar = &player.radar;
        let powered = self.powers(Device::Radar);
        let state = match radar.health {
            _ if !powered => "NO POWER".to_owned(),
            RadarHealth::Off => "OFF".to_owned(),
            RadarHealth::Warming => format!("WARM {:.0}", radar.warms_for_s()),
            RadarHealth::Silent => "SILENT".to_owned(),
            RadarHealth::On => radar.mode.name().to_owned(),
        };
        let spec = self.world.airframe.spec.systems.radar.as_ref();
        let maps = powered && radar.sees_ground();
        let mut moving = [None; MOST_MOVING];
        if maps && radar.mode == RadarMode::Moving {
            let time_s = self.world.sim_time_s + self.world.wind_ahead_s;
            let reach = SHIP_REACH * player.radar_range_m();
            let heading = player.state.euler_rad().0;
            let mut ships = (self.world.ships.iter())
                .filter(|s| !s.is_sinking() && s.speed_at(time_s) > 1.0)
                .filter_map(|s| {
                    let at = s.pose(time_s).world(DVec3::Y * 10.0);
                    let to = at - eye;
                    let ground = |x: f64, z: f64| terrain.height_at(x, z);
                    let seen = to.length() < reach
                        && has_terrain_los(render_to_ned_pos(eye), render_to_ned_pos(at), &ground);
                    let bearing = to.x.atan2(-to.z) - heading;
                    let bearing = bearing.sin().atan2(bearing.cos());
                    seen.then_some([bearing as f32, to.length() as f32])
                });
            moving = std::array::from_fn(|_| ships.next());
        }
        // The beam goes from side to side and back.
        let half = radar.half_width_rad();
        let beam = spec.and_then(|r| r.scan_rad_s).map(|rate| {
            let way = (self.world.sim_time_s * rate / (2.0 * half)).rem_euclid(2.0);
            (2.0 * (1.0 - (way - 1.0).abs()) - 1.0) as f32
        });
        RadarReadout {
            state: TextLine::new(&state),
            works: powered && radar.health == RadarHealth::On,
            maps,
            half_width_rad: half as f32,
            tilt_deg: radar.tilt_rad.to_degrees() as f32,
            beam,
            moving,
        }
    }

    fn defence_readout(&self) -> DefenceReadout {
        let d = &self.world.player().defence;
        let panel = &self.inputs.panel;
        let bundles = [1, 2, 4][usize::from(panel.at(Switch::DispenserProgram).min(2))];
        let mode = match d.dispenser {
            DispenserMode::Off => "OFF",
            DispenserMode::Standby => "STBY",
            DispenserMode::Manual => "MAN",
            DispenserMode::Semi => "SEMI",
            DispenserMode::Auto => "AUTO",
        };
        let has = self.world.airframe.spec.systems.defence.jammer_warm_s;
        DefenceReadout {
            dispenser: if self.armed() {
                TextLine::new(&format!("CMDS {mode} {bundles}"))
            } else {
                TextLine::default()
            },
            jammer: TextLine::new(match d.jammer {
                _ if has.is_none() => "",
                JammerState::Off => "JAM OFF",
                JammerState::Warming => "JAM WARM",
                JammerState::Standby => "JAM STBY",
                JammerState::Listening => "JAM READY",
                JammerState::Sending => "JAM SENDS",
            }),
            apart: d.apart,
        }
    }

    /// Whether another jet says who it is. A friend that does not looks like
    /// anybody.
    pub(super) fn answers(&self, id: u32) -> bool {
        self.world.aircraft_by_id(id).is_none_or(|a| a.answers)
    }

    /// The radar's contacts and what the flight sees besides, as they are
    /// drawn.
    pub(super) fn drawn_contacts(
        &self,
        own: &[RadarContactSim],
    ) -> [Option<RadarContact>; MAX_CONTACTS] {
        let st = &self.world.player().state;
        let own_ids = own.iter().map(|c| c.id);
        let linked = (self.world.player().radar.link().iter())
            .filter(|t| !own_ids.clone().any(|id| id == t.id))
            .map(|t| {
                let rel = t.at(self.world.sim_time_s) - st.pos_ned_m;
                let body = st.att.conjugate() * rel;
                let range_m = rel.length().max(1.0);
                RadarContact {
                    azimuth_rad: body.y.atan2(body.x) as f32,
                    elevation_rad: (-body.z).atan2(body.x.hypot(body.y)) as f32,
                    range_m: range_m as f32,
                    closure_mps: -(t.vel_ned_mps - st.vel_ned_mps).dot(rel / range_m) as f32,
                    linked: true,
                    ..RadarContact::default()
                }
            })
            .filter(|c| c.azimuth_rad.abs() < 60f32.to_radians());
        let mut all = own
            .iter()
            .map(|c| RadarContact {
                azimuth_rad: c.azimuth_rad as f32,
                elevation_rad: c.elevation_rad as f32,
                range_m: c.range_m as f32,
                closure_mps: c.closure_mps as f32,
                locked: c.locked,
                friendly: c.friendly && self.answers(c.id),
                jammed: c.jammed,
                remembered: c.remembered,
                linked: false,
            })
            .chain(linked);
        std::array::from_fn(|_| all.next())
    }

    /// Wind and clouds where the jet is, for the display below the HUD.
    pub(super) fn weather_page(&self) -> [String; LINES] {
        let st = &self.world.player().state;
        let wind = self.world.wind.steady_ned_mps(st.altitude_m(), st.agl_m);
        let from = (-wind.y).atan2(-wind.x).to_degrees().rem_euclid(360.0);
        let clouds = self.world.clouds.heights_m();
        let ft = |m: f64| (m * 3.280_84 / 100.0).round() * 100.0;
        [
            "WX".to_owned(),
            format!(
                "WIND {from:03.0}/{:.0}",
                wind.x.hypot(wind.y) * 3600.0 / 1852.0
            ),
            clouds.map_or("NO LOW CLOUDS".to_owned(), |(base, _)| {
                format!("CLOUD BASE {:.0}", ft(base))
            }),
            clouds.map_or(String::new(), |(_, top)| {
                format!("CLOUD TOP {:.0}", ft(top))
            }),
            format!("OUTSIDE {:+.0}C", self.outside_c()),
        ]
    }

    fn outside_c(&self) -> f64 {
        let at = self.world.player().state.altitude_m();
        sortie_sim::atmosphere::AtmosphereSample::at_altitude(at).temperature_k - 273.15
    }
}

#[cfg(test)]
pub(super) mod tests {
    use sortie_sim::ground::{GroundTarget, GroundTargetKind};
    use sortie_sim::systems::Source;

    use super::super::tests::mission_in;
    use super::*;
    use crate::cockpit::tests::{click_role, real_cockpit};
    use crate::cockpit::{Push, Role};
    use crate::start_place::StartPlace;

    const FRAME_S: f64 = 1.0 / 60.0;

    /// A jet in the air with its own cockpit.
    pub(in crate::session) fn flying(jet: &str) -> (Terrain, FlightSession) {
        let (terrain, mut s) = mission_in(jet, "02_cold_start");
        s.start_free_flight(StartPlace::Air, &terrain);
        s.cockpit = real_cockpit(jet, &s.places());
        s.inputs.throttle = 0.6;
        step(&mut s, &terrain, 5);
        (terrain, s)
    }

    pub(in crate::session) fn step(s: &mut FlightSession, terrain: &Terrain, frames: usize) {
        for _ in 0..frames {
            s.step_sim(terrain, FRAME_S, None);
        }
    }

    pub(in crate::session) fn click(s: &mut FlightSession, role: Role) {
        let mut places = s.places();
        click_role(&mut s.cockpit, role, &mut places);
        s.put(&places);
        s.cockpit.let_go();
    }

    /// Pushes the button of the left screen that has this label.
    pub(in crate::session) fn push_key(s: &mut FlightSession, label: &str) {
        let views = s.cockpit.views(s.hud_mode, true);
        let at = views[0].labels.iter().position(|l| l.as_str() == label);
        let number = at.unwrap_or_else(|| panic!("no key {label}")) + 1;
        click(s, Role::Screen(0, number));
    }

    fn eye(s: &FlightSession) -> DVec3 {
        s.world.player().state.render_pos_m()
    }

    fn shown(s: &FlightSession, terrain: &Terrain) -> AvionicsState {
        let mut a = AvionicsState::default();
        s.fill_sensors(&mut a, eye(s), terrain);
        a
    }

    #[test]
    fn every_jet_can_steer_by_the_landing_system() {
        for jet in crate::jets::JETS {
            let (terrain, mut s) = flying(jet);
            if s.cockpit.has_switch(Switch::NavigationSource) {
                continue;
            }
            assert!(s.cockpit.has_key(Switch::NavigationSource), "{jet}");
            click_role_page(&mut s, DisplayPage::Situation);
            // The F-35A keeps its keys in menus.
            for _ in 0..12 {
                let views = s.cockpit.views(s.hud_mode, true);
                if views[0].labels.iter().any(|l| l.as_str() == "STEER") {
                    break;
                }
                push_key(&mut s, "MENU");
            }
            for want in [Source::Tacan, Source::Landing, Source::Steerpoint] {
                push_key(&mut s, "STEER");
                step(&mut s, &terrain, 2);
                assert_eq!(s.world.nav.source, want, "{jet}");
            }
        }
    }

    #[test]
    fn the_radar_page_tells_mode_width_and_antenna() {
        let (terrain, mut s) = flying("f16c");
        click_role_page(&mut s, DisplayPage::Radar);
        let r = shown(&s, &terrain).radar;
        assert!(r.works && r.state.as_str() == "TWS" && r.tilt_deg.abs() < 0.5);
        push_key(&mut s, "MODE");
        push_key(&mut s, "WIDE");
        push_key(&mut s, "ANT+");
        step(&mut s, &terrain, 2);
        let r = shown(&s, &terrain).radar;
        assert_eq!(r.state.as_str(), "STT");
        assert!((r.half_width_rad.to_degrees() - 30.0).abs() < 1.0);
        assert!(r.tilt_deg > 2.0);
        s.inputs.panel.set(Switch::RadarMode, 5);
        step(&mut s, &terrain, 2);
        assert!(shown(&s, &terrain).radar.maps);
        s.inputs.panel.set(Switch::RadarPower, 1);
        s.helper.touch(Switch::RadarPower);
        step(&mut s, &terrain, 2);
        let r = shown(&s, &terrain).radar;
        assert!(!r.works && !r.maps && r.state.as_str() == "OFF");
    }

    fn click_role_page(s: &mut FlightSession, page: DisplayPage) {
        s.cockpit.open_page(0, page);
    }

    #[test]
    fn the_camera_looks_at_what_the_pilot_chose() {
        let (terrain, mut s) = flying("fa18c");
        click_role_page(&mut s, DisplayPage::Sensor);
        let a = shown(&s, &terrain);
        assert_eq!(a.sensor.state.as_str(), "", "it works in flight");
        assert!(a.cameras[0].is_some() && !a.sensor.tracks);
        // A truck below, a little ahead.
        let st = s.world.player().state;
        let ahead = st.pos_ned_m + st.vel_ned_mps.normalize() * 4_000.0;
        let ground = terrain.height_at(ahead.y, -ahead.x);
        let at = DVec3::new(ahead.x, ahead.y, -ground);
        let truck = GroundTarget::new(GroundTargetKind::Truck, at, 0.0);
        s.world.ground_targets.insert(0, truck);
        s.world.ships.clear();
        let (from, count) = (eye(&s), s.cockpit.camera().count);
        s.count_targets(from, &terrain);
        assert!(s.cockpit.camera().count > count, "it sees the truck");
        push_key(&mut s, "TGT");
        let a = shown(&s, &terrain);
        assert_eq!(a.sensor.name.as_str(), "TRUCK");
        assert!(a.sensor.tracks && a.sensor.marks[0].is_some());
        let wide = a.sensor.fov_deg;
        push_key(&mut s, "-");
        push_key(&mut s, "POL");
        let a = shown(&s, &terrain).sensor;
        assert!(a.fov_deg < wide && a.inverted);
        // The laser measures how far it is.
        assert_eq!(a.laser_m, None);
        assert_eq!(s.marked_spot(&terrain), None);
        s.inputs.panel.set(Switch::LaserArm, 1);
        let laser = shown(&s, &terrain).sensor.laser_m.expect("a distance");
        let real = (s.marked_spot(&terrain).expect("a mark") - eye(&s)).length();
        assert!((f64::from(laser) - real).abs() < 1.0 && real < 6_000.0);
        // The switch goes from on over standby to off.
        for (at, why) in [(1, "STANDBY"), (2, "CAMERA OFF")] {
            s.inputs.panel.set(Switch::SensorPower, at);
            let a = shown(&s, &terrain);
            assert_eq!(a.sensor.state.as_str(), why);
            assert!(a.cameras[0].is_none() && s.marked_spot(&terrain).is_none());
        }
    }

    #[test]
    fn every_camera_control_of_every_jet_does_something() {
        // The F-16C has a pod on each side of the intake.
        let (terrain, mut s) = flying("f16c");
        click_role_page(&mut s, DisplayPage::Sensor);
        assert!(shown(&s, &terrain).cameras[0].is_some());
        s.inputs.panel.set(Switch::SensorRight, 1);
        assert!(shown(&s, &terrain).cameras[0].is_none());
        // The left one draws on the HUD once its knob is turned up.
        assert!(shown(&s, &terrain).cameras[1].is_none());
        turn_up(&mut s, Look::PictureBrightness, 4);
        let a = shown(&s, &terrain);
        assert!(a.cameras[1].is_some() && a.hud_picture[0] > 0.3);
        let contrast = a.hud_picture[1];
        turn_up(&mut s, Look::PictureContrast, 2);
        assert!(shown(&s, &terrain).hud_picture[1] > contrast);
        s.inputs.panel.set(Switch::SensorLeft, 1);
        assert!(shown(&s, &terrain).cameras[1].is_none());

        let (terrain, mut s) = flying("f35a");
        assert_eq!(shown(&s, &terrain).night_camera, 0.0);
        click(&mut s, Role::Look(Look::NightCamera));
        let half = shown(&s, &terrain).night_camera;
        assert!(half > 0.5);
        click(&mut s, Role::Look(Look::NightCamera));
        assert_eq!(shown(&s, &terrain).night_camera, 0.0);

        let (terrain, mut s) = flying("f15c");
        click_role_page(&mut s, DisplayPage::Sensor);
        let a = shown(&s, &terrain);
        assert_eq!(a.sensor.state.as_str(), "NO CAMERA");
        assert!(a.cameras[0].is_none());
    }

    fn turn_up(s: &mut FlightSession, look: Look, times: usize) {
        let mut places = s.places();
        for _ in 0..times {
            s.cockpit.push_role(Role::Look(look), Push::Up, &mut places);
        }
    }

    #[test]
    fn the_dispenser_says_why_it_keeps_its_flares() {
        let (terrain, mut s) = flying("f16c");
        let left = |s: &FlightSession| s.world.player().flares_left;
        let before = left(&s);
        s.ask_flares();
        step(&mut s, &terrain, 5);
        assert_eq!(left(&s), before - 1);
        s.helper.touch(Switch::DispenserMode);
        for (at, why) in [(0, "DISPENSER OFF"), (1, "DISPENSER IN STANDBY")] {
            s.inputs.panel.set(Switch::DispenserMode, at);
            step(&mut s, &terrain, 5);
            s.ask_flares();
            assert_eq!(s.note.map(|n| n.0), Some(why));
            step(&mut s, &terrain, 5);
            assert_eq!(left(&s), before - 1);
        }
    }

    #[test]
    fn the_weather_page_reads_wind_and_clouds() {
        let (terrain, mut s) = flying("f16c");
        s.inputs.panel.set(Switch::PageWeather, 1);
        step(&mut s, &terrain, 3);
        let page = s.page_text().expect("a page");
        assert!(page.lines().any(|l| l.starts_with("WIND ")), "{page:?}");
    }

    #[test]
    fn the_key_for_the_ground_takes_bombs_and_the_map() {
        let (_, mut s) = flying("f16c");
        let mut p = s.places();
        p.look_at_ground();
        assert_eq!(p.panel.at(Switch::RadarMode), 5);
        p.look_at_ground();
        assert_eq!(p.panel.at(Switch::RadarMode), 0);
        s.put(&p);
    }
}
