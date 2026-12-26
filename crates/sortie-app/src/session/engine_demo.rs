//! Scripted runs that show the two engines of a twin: a cold start of one after
//! the other, and a flight that loses one. They print what the engines and the
//! jet do, for the notes in `docs/`.

use glam::DVec3;
use sortie_sim::aircraft::ControlInputs;
use sortie_sim::systems::Switch;
use sortie_sim::twin::{LEFT, RIGHT};

use super::FlightSession;

/// What a run shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EngineDemo {
    /// The automatic start of a cold jet, from the parking spot.
    Start,
    /// The engine on this side loses its fuel in flight at full power.
    Out(usize),
}

impl EngineDemo {
    /// The run of this name on the command line.
    pub fn from_name(name: &str) -> Option<Self> {
        Some(match name {
            "start" => Self::Start,
            "left-out" => Self::Out(LEFT),
            "right-out" => Self::Out(RIGHT),
            _ => return None,
        })
    }
}

/// Seconds of flight before the fuel is cut, and until the pilot helps with
/// the pedals.
const CUT_S: f64 = 3.0;
const PEDALS_S: f64 = 18.0;
/// Seconds between two lines of numbers.
const LINE_S: f64 = 1.0;

/// A run in progress.
#[derive(Debug, Clone, Copy)]
pub(super) struct Running {
    demo: EngineDemo,
    flown_s: f64,
    next_line_s: f64,
    height_m: f64,
    /// What the pedals have been set to so far.
    trim: f64,
}

/// Stick and pedals that keep the jet level at the height it had. The pedals
/// push the nose back into the wind, as a pilot would with one engine out.
fn hands(run: &mut Running, session: &FlightSession, dt_s: f64) -> ControlInputs {
    let st = &session.world.player().state;
    let (_, pitch, bank) = st.euler_rad();
    let height_m = -st.pos_ned_m.z;
    let climb_mps = -st.vel_ned_mps.z;
    let want_mps = (0.15 * (run.height_m - height_m)).clamp(-15.0, 15.0);
    let speed_mps = st.vel_ned_mps.length().max(60.0);
    let pull = 1.6 * (want_mps - climb_mps) / speed_mps - 0.2 * pitch;
    if run.flown_s > PEDALS_S {
        // Positive sideslip is wind from the right: the nose must go right.
        run.trim = (run.trim + 1.5 * st.beta_rad * dt_s).clamp(-1.0, 1.0);
    }
    ControlInputs {
        pitch: (3.0 * pull).clamp(-0.4, 0.4),
        roll: (-1.2 * bank).clamp(-0.5, 0.5),
        yaw: run.trim,
        ..session.inputs
    }
}

impl FlightSession {
    /// Begins a run. The jet already stands or flies where it should.
    #[allow(clippy::print_stdout)] // stdout is this mode's output channel
    pub fn setup_engine_demo(&mut self, demo: EngineDemo) {
        let height_m = -self.world.player().state.pos_ned_m.z;
        match demo {
            EngineDemo::Start => self.auto_start_s = Some(0.0),
            EngineDemo::Out(_) => self.inputs.throttle = 1.0,
        }
        // A film would hold inputs that no pilot gave.
        self.film = None;
        println!(
            "{}: engine demo {demo:?}, thrust line {:.3} m from the middle",
            self.world.airframe.spec.id,
            (self.world.airframe.spec.engine.pair.as_ref()).map_or(0.0, |p| p.lateral_m),
        );
        self.engine_demo = Some(Running {
            demo,
            flown_s: 0.0,
            next_line_s: 0.0,
            height_m,
            trim: 0.0,
        });
    }

    /// Hands of the run's pilot, and its numbers.
    pub(super) fn fly_engine_demo(&mut self, dt_s: f64) {
        let Some(mut run) = self.engine_demo else {
            return;
        };
        if let EngineDemo::Out(side) = run.demo {
            self.inputs = hands(&mut run, self, dt_s);
            if run.flown_s >= CUT_S {
                self.inputs.panel.turn(Switch::fuel(side), false);
            }
        }
        if run.flown_s >= run.next_line_s {
            run.next_line_s += LINE_S;
            self.print_engines(run.flown_s);
        }
        run.flown_s += dt_s;
        self.engine_demo = Some(run);
    }

    #[allow(clippy::print_stdout)] // stdout is this mode's output channel
    fn print_engines(&self, t_s: f64) {
        let st = &self.world.player().state;
        let mut line = format!("{t_s:5.1} s");
        for (name, side) in [("L", LEFT), ("R", RIGHT)] {
            let e = st.engine_on(side);
            line += &format!(
                " | {name} {:5.1}% {:6.1} kN {:4.0} C noz {:3.0}% {}",
                e.n2 * 100.0,
                e.thrust_n / 1000.0,
                e.egt_c,
                e.nozzle_open * 100.0,
                if e.running { "runs" } else { "off " },
            );
        }
        let deg = f64::to_degrees;
        let (heading, _, bank) = st.euler_rad();
        if st.gear.weight_on_wheels {
            line += &format!(
                " | {:?} hyd {:3.0}%, {}",
                st.systems.power(),
                st.systems.pressure * 100.0,
                self.due().map_or("ready", crate::cockpit::Task::title)
            );
        } else {
            let on_nose = st.att.conjugate() * st.vel_ned_mps;
            line += &format!(
                " | {:5.1} m/s M {:.2} {:5.0} m, slip {:+5.2} deg, turn {:+5.2} deg/s, bank {:+5.1}, heading {:5.1}, pedal {:+.2}, fin {:+5.1} deg",
                on_nose.dot(DVec3::X),
                st.mach,
                -st.pos_ned_m.z,
                deg(st.beta_rad),
                deg(st.omega_body_rad_s.z),
                deg(bank),
                deg(heading).rem_euclid(360.0),
                self.inputs.yaw,
                deg(st.fbw.surfaces.rudder_rad),
            );
        }
        println!("{line}");
    }
}
