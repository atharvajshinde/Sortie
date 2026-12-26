//! What only the XF-15 carries besides its canards: a recorder, a link to the
//! ground and small cameras. And the motor of the seat, which most jets have.
//!
//! ESTIMATED: every figure in this file; the jet is fictional.

use std::collections::VecDeque;

use glam::DVec3;
use sortie_render::avionics::{
    AvionicsState, CameraLook, RECORDED, RecorderReadout, SensorReadout, TextLine,
};
use sortie_render::camera::CameraBasis;
use sortie_sim::frames::sim_quat_to_render_basis;
use sortie_sim::sensors::has_terrain_los;
use sortie_sim::systems::spec::Device;
use sortie_sim::systems::{Power, Switch};
use sortie_terrain::Terrain;

use super::{FlightSession, panel};

/// Speed and reach of the seat.
const SEAT_MPS: f64 = 0.02;
const SEAT_REACH_M: f64 = 0.05;
/// What the recorder writes, with the ends of its scale.
const CHANNELS: [(&str, f32, f32); 6] = [
    ("LOAD G", -3.0, 9.0),
    ("ALPHA", -10.0, 40.0),
    ("CANARD L", -30.0, 30.0),
    ("CANARD R", -30.0, 30.0),
    ("NOZZLE", -20.0, 20.0),
    ("STRAIN", 0.0, 1.2),
];
/// Channel that needs the strain gauges.
const STRAIN: usize = 5;
/// Fewest and most samples a second.
const RATE_HZ: (f64, f64) = (1.0, 10.0);
/// Channels of the link.
const LINKS: u8 = 10;
/// Reach of the link at its least and its greatest power, m.
const LINK_M: (f64, f64) = (5_000.0, 80_000.0);
/// Share of the greatest load at which the ground warns, and how often.
const WARNS_AT: f64 = 0.95;
const WARNS_EVERY_S: f64 = 8.0;
/// Frames between two pictures of a camera at its slowest and its fastest.
const PICTURE_EVERY: (f32, f32) = (90.0, 4.0);
/// One camera on the jet.
type Onboard = (&'static str, Switch, [f64; 3], [f64; 3], f32);

/// Name, place and target of each camera: metres right of, above and ahead of
/// the middle of the jet; and its angle, degrees.
const CAMERAS: [Onboard; 3] = [
    (
        "CANARD",
        Switch::CameraCanard,
        [0.0, 2.6, 0.5],
        [-1.6, 0.2, 4.6],
        55.0,
    ),
    (
        "NOZZLE",
        Switch::CameraNozzle,
        [0.0, 2.2, -11.5],
        [0.0, 0.0, -7.6],
        60.0,
    ),
    (
        "TAIL",
        Switch::CameraTail,
        [0.0, 2.4, -1.0],
        [0.0, 1.6, -7.5],
        60.0,
    ),
];

#[derive(Debug, Clone, Copy)]
struct Sample {
    values: [f32; CHANNELS.len()],
    strained: bool,
    mark: bool,
}

/// How the link to the ground stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Link {
    Off,
    /// Too far, too weak or behind a hill.
    Weak,
    /// The ground listens on another channel.
    Deaf(u8),
    Up,
}

/// Recorder, link and seat during a flight.
#[derive(Debug, Clone, Default)]
pub struct TestKit {
    pub seat_m: f64,
    trace: VecDeque<Sample>,
    since_s: f64,
    mark: bool,
    warned_s: f64,
}

fn between((lo, hi): (f64, f64), share: f32) -> f64 {
    lo + (hi - lo) * f64::from(share)
}

impl FlightSession {
    /// Runs seat, recorder and link. Once per frame.
    pub(super) fn step_kit(&mut self, terrain: &Terrain, dt_s: f64) {
        let way = match self.inputs.panel.at(Switch::SeatHeight) {
            1 => 1.0,
            2 => -1.0,
            _ => 0.0,
        };
        let jet = &self.world.player().state;
        if jet.systems.electrics.power() != Power::None {
            let to = self.kit.seat_m + way * SEAT_MPS * dt_s;
            self.kit.seat_m = to.clamp(-SEAT_REACH_M, SEAT_REACH_M);
        }
        if self.armed() {
            return;
        }
        self.kit.mark |= self.inputs.panel.on(Switch::RecorderEvent);
        self.kit.warned_s = (self.kit.warned_s - dt_s).max(0.0);
        let strain = !self.inputs.panel.on(Switch::TelemetryStrain);
        let load = self.strain();
        if self.records() {
            self.kit.since_s += dt_s;
            let rate = between(RATE_HZ, self.inputs.panel.knob(Switch::RecorderRate));
            if self.kit.since_s >= 1.0 / rate {
                self.kit.since_s %= 1.0 / rate;
                let sample = Sample {
                    values: self.measured(),
                    strained: strain,
                    mark: std::mem::take(&mut self.kit.mark),
                };
                self.kit.trace.push_back(sample);
                if self.kit.trace.len() > RECORDED {
                    self.kit.trace.pop_front();
                }
            }
        }
        if strain && load > WARNS_AT && self.kit.warned_s <= 0.0 && self.link(terrain) == Link::Up {
            self.kit.warned_s = WARNS_EVERY_S;
            self.set_note("GROUND: STRAIN HIGH, EASE OFF", panel::NOTE_S, true);
        }
    }

    fn records(&self) -> bool {
        self.inputs.panel.on(Switch::RecorderRun) && self.powers(Device::TestRecorder)
    }

    /// Load on the wing beside the greatest that the jet is built for.
    fn strain(&self) -> f64 {
        let most = self.world.airframe.spec.fbw.max_g_pos;
        (self.world.player().state.nz_g / most).abs()
    }

    fn measured(&self) -> [f32; CHANNELS.len()] {
        let st = &self.world.player().state;
        let [left, right] = st.fbw.surfaces.canard_rad.map(f64::to_degrees);
        [
            st.nz_g,
            st.alpha_rad.to_degrees(),
            left,
            right,
            st.engine.vector_rad.to_degrees(),
            self.strain(),
        ]
        .map(|v| v as f32)
    }

    fn channel(&self) -> usize {
        let share = self.inputs.panel.knob(Switch::RecorderChannel);
        (share * (CHANNELS.len() - 1) as f32).round() as usize
    }

    fn link_channel(&self) -> u8 {
        let share = self.inputs.panel.knob(Switch::TelemetryChannel);
        1 + (share * f32::from(LINKS - 1)).round() as u8
    }

    /// The nearest airfield listens, each on a channel of its own.
    fn link(&self, terrain: &Terrain) -> Link {
        let panel = &self.inputs.panel;
        if panel.on(Switch::TelemetryPower) || !self.powers(Device::TestRecorder) {
            return Link::Off;
        }
        let own = self.world.player().state.pos_ned_m;
        let fields = terrain.desc.airfields.iter().map(|f| {
            // The mast of the antenna.
            DVec3::new(-f.center_z_m, f.center_x_m, -f.elevation_m - 20.0)
        });
        let nearest = (fields.enumerate())
            .map(|(i, at)| (own.distance(at), i, at))
            .min_by(|a, b| a.0.total_cmp(&b.0));
        let Some((far_m, i, at)) = nearest else {
            return Link::Weak;
        };
        let reach_m = between(LINK_M, panel.knob(Switch::TelemetryLevel));
        let ground = |x: f64, z: f64| terrain.height_at(x, z);
        if far_m > reach_m || !has_terrain_los(at, own, &ground) {
            return Link::Weak;
        }
        let listens = 1 + (i % usize::from(LINKS)) as u8;
        if listens == self.link_channel() {
            Link::Up
        } else {
            Link::Deaf(listens)
        }
    }

    /// The page of the recorder.
    pub(super) fn recorder_readout(&self, terrain: &Terrain) -> Option<RecorderReadout> {
        if self.armed() {
            return None;
        }
        let i = self.channel();
        let (name, low, high) = CHANNELS[i];
        let trace = &self.kit.trace;
        let shown = |s: &Sample| (i != STRAIN || s.strained).then_some(s.values[i]);
        let state = match (self.records(), self.powers(Device::TestRecorder)) {
            (true, _) => "RECORDING",
            (_, true) => "STOPPED",
            (_, false) => "NO POWER",
        };
        let link = match self.link(terrain) {
            Link::Off => "LINK OFF".to_owned(),
            Link::Weak => "NO CONTACT".to_owned(),
            Link::Deaf(n) => format!("GROUND ON CH {n}"),
            Link::Up => "GROUND LISTENS".to_owned(),
        };
        Some(RecorderReadout {
            state: TextLine::new(state),
            name: TextLine::new(name),
            scale: [low, high],
            trace: std::array::from_fn(|k| trace.get(k).and_then(shown)),
            marks: std::array::from_fn(|k| trace.get(k).is_some_and(|s| s.mark)),
            link: TextLine::new(&link),
            link_channel: self.link_channel(),
        })
    }

    /// The cameras that are switched on.
    fn running_cameras(&self) -> impl Iterator<Item = usize> + '_ {
        let panel = &self.inputs.panel;
        (0..CAMERAS.len()).filter(|&i| !panel.on(CAMERAS[i].1))
    }

    /// How many the key of the page can go on to.
    pub(super) fn count_cameras(&mut self) {
        let count = self.running_cameras().count();
        self.cockpit.note_targets(count.saturating_sub(1));
    }

    /// Points the camera of the page at its part of the jet. Returns where it
    /// is from the middle of the jet, in the axes of the world.
    pub(super) fn fill_onboard(&self, a: &mut AvionicsState) -> Option<DVec3> {
        let chosen = self.running_cameras().nth(self.cockpit.camera().target);
        let powered = self.powers(Device::TestRecorder);
        let Some(i) = chosen.filter(|_| powered) else {
            let why = if powered { "CAMERAS OFF" } else { "NO POWER" };
            a.sensor.state = TextLine::new(why);
            return None;
        };
        let (name, _, from, to, fov_deg) = CAMERAS[i];
        let (right, up, ahead) = sim_quat_to_render_basis(self.world.player().state.att);
        let axes = [right, up, ahead].map(|v| DVec3::from(v.map(f64::from)));
        let place = |p: [f64; 3]| axes[0] * p[0] + axes[1] * p[1] + axes[2] * p[2];
        let rate = self.inputs.panel.knob(Switch::CameraRate);
        let (slow, fast) = PICTURE_EVERY;
        let set = self.cockpit.camera();
        a.cameras[0] = Some(CameraLook {
            basis: CameraBasis::look_at(place(from), place(to), axes[1]),
            fov_rad: fov_deg.to_radians(),
            every: (slow + (fast - slow) * rate).round() as u8,
        });
        a.sensor = SensorReadout {
            name: TextLine::new(name),
            fov_deg,
            gain: set.gain,
            level: set.level,
            inverted: set.inverted,
            onboard: true,
            ..SensorReadout::default()
        };
        Some(place(from))
    }
}

#[cfg(test)]
mod tests {
    use sortie_assets::displays::DisplayPage;
    use sortie_sim::systems::KNOB_FULL;

    use super::super::sensors::tests::{click, flying, push_key, step};
    use super::*;
    use crate::cockpit::Role;

    fn page(s: &FlightSession, terrain: &Terrain) -> RecorderReadout {
        s.recorder_readout(terrain).expect("the XF-15 has one")
    }

    fn written(r: &RecorderReadout) -> usize {
        r.trace.iter().flatten().count()
    }

    #[test]
    fn the_recorder_writes_what_its_knobs_say() {
        let (terrain, mut s) = flying("xf15");
        assert_eq!(page(&s, &terrain).state.as_str(), "STOPPED");
        click(&mut s, Role::Panel(Switch::RecorderRun));
        step(&mut s, &terrain, 120);
        let fast = page(&s, &terrain);
        assert_eq!(fast.state.as_str(), "RECORDING");
        assert!((17..=21).contains(&written(&fast)), "{}", written(&fast));
        assert!(!fast.marks.contains(&true));
        click(&mut s, Role::Panel(Switch::RecorderEvent));
        step(&mut s, &terrain, 12);
        let marks = page(&s, &terrain).marks;
        assert_eq!(marks.iter().filter(|m| **m).count(), 1);
        s.inputs.panel.set(Switch::RecorderRate, 0);
        step(&mut s, &terrain, 120);
        let slow = written(&page(&s, &terrain)) - written(&fast);
        assert!((3..=5).contains(&slow), "{slow}");
        // One tape, a trace for each channel.
        let mut names = Vec::new();
        for at in 0..CHANNELS.len() {
            let share = at as f32 / (CHANNELS.len() - 1) as f32;
            let to = (share * f32::from(KNOB_FULL)) as u8;
            s.inputs.panel.set(Switch::RecorderChannel, to);
            let r = page(&s, &terrain);
            assert!(written(&r) > 20, "{}", r.name.as_str());
            names.push(r.name.as_str().to_owned());
        }
        assert_eq!(names, CHANNELS.map(|c| c.0));
        // Without power it stops.
        let before = written(&page(&s, &terrain));
        s.inputs.panel.turn(Switch::Battery, false);
        s.inputs.panel.turn(Switch::Generator, false);
        s.inputs.panel.turn(Switch::Generator2, false);
        step(&mut s, &terrain, 90);
        assert_eq!(page(&s, &terrain).state.as_str(), "NO POWER");
        assert_eq!(written(&page(&s, &terrain)), before);
    }

    #[test]
    fn the_ground_hears_the_right_channel_and_warns_of_strain() {
        let (terrain, mut s) = flying("xf15");
        let link = |s: &FlightSession| page(s, &terrain).link.as_str().to_owned();
        let field = &terrain.desc.airfields[0];
        let over = DVec3::new(
            -field.center_z_m,
            field.center_x_m,
            -field.elevation_m - 900.0,
        );
        s.world.player_mut().state.pos_ned_m = over;
        assert_eq!(link(&s), "GROUND LISTENS");
        s.inputs.panel.set(Switch::TelemetryChannel, KNOB_FULL);
        assert_eq!(link(&s), "GROUND ON CH 1");
        s.inputs.panel.set(Switch::TelemetryChannel, 0);
        s.world.player_mut().state.pos_ned_m = over + DVec3::new(9_000.0, 0.0, -3_000.0);
        assert_eq!(link(&s), "GROUND LISTENS");
        s.inputs.panel.set(Switch::TelemetryLevel, 0);
        assert_eq!(link(&s), "NO CONTACT");
        s.inputs.panel.set(Switch::TelemetryLevel, KNOB_FULL);

        let warns = |s: &mut FlightSession| {
            (s.note, s.kit.warned_s) = (None, 0.0);
            s.world.player_mut().state.nz_g = s.world.airframe.spec.fbw.max_g_pos;
            s.step_kit(&terrain, 0.02);
            s.note.is_some_and(|n| n.0.starts_with("GROUND"))
        };
        assert!(warns(&mut s));
        click(&mut s, Role::Panel(Switch::TelemetryStrain));
        assert!(!warns(&mut s), "nothing measures it");
        s.inputs.panel.turn(Switch::TelemetryStrain, false);
        click(&mut s, Role::Panel(Switch::TelemetryPower));
        assert_eq!(link(&s), "LINK OFF");
        assert!(!warns(&mut s), "nobody hears it");
    }

    #[test]
    fn each_camera_films_its_part() {
        let (terrain, mut s) = flying("xf15");
        s.cockpit.open_page(0, DisplayPage::Sensor);
        let shown = |s: &FlightSession| {
            let mut a = AvionicsState::default();
            let from = s.fill_sensors(&mut a, DVec3::ZERO, &terrain);
            assert_eq!(from.is_some(), a.cameras[0].is_some());
            (a.sensor.name.as_str().to_owned(), a.cameras[0])
        };
        let (name, look) = shown(&s);
        assert_eq!((name.as_str(), look.expect("on").every), ("CANARD", 4));
        s.inputs.panel.set(Switch::CameraRate, 0);
        assert_eq!(shown(&s).1.expect("on").every, 90);
        s.inputs.panel.turn(Switch::CameraNozzle, false);
        s.inputs.panel.turn(Switch::CameraTail, false);
        for want in ["NOZZLE", "TAIL", "CANARD"] {
            s.count_cameras();
            push_key(&mut s, "TGT");
            assert_eq!(shown(&s).0, want);
        }
        for i in [
            Switch::CameraCanard,
            Switch::CameraNozzle,
            Switch::CameraTail,
        ] {
            s.inputs.panel.turn(i, true);
        }
        assert_eq!(shown(&s), (String::new(), None));
    }

    #[test]
    fn the_seat_goes_up_and_down_with_power() {
        for jet in ["f15c", "f22a", "f35a", "xf15"] {
            let (terrain, mut s) = flying(jet);
            click(&mut s, Role::Panel(Switch::SeatHeight));
            step(&mut s, &terrain, 60);
            assert!((s.kit.seat_m - 0.02).abs() < 0.002, "{jet}");
            step(&mut s, &terrain, 200);
            assert_eq!(s.kit.seat_m, SEAT_REACH_M);
            click(&mut s, Role::Panel(Switch::SeatHeight));
            step(&mut s, &terrain, 400);
            assert_eq!(s.kit.seat_m, -SEAT_REACH_M);
        }
    }
}
