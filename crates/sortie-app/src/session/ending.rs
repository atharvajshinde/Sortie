//! The last seconds before a crash that nobody can prevent, and the dark
//! after it.
//!
//! The pilot is afraid and flies on: quick breath, a pounding heart, looks
//! between the ground and the instruments, both hands on the stick. The player
//! keeps the controls. At the impact picture and sound end in the same frame.
//!
//! Who ejects and lives sees the parachute from outside before the dark.
//!
//! ESTIMATED: every time and strength here is set by eye and ear.

use glam::{DVec3, Vec3};
use sortie_sim::SIM_DT_S;
use sortie_sim::combat::CombatWorld;
use sortie_sim::ejection::{SEAT_FIRES_S, SEAT_MPS2, Verdict};
use sortie_sim::last_seconds::LastSeconds;

use crate::cameras::CameraMode;
use crate::pilot::head::Aim;

/// How long nothing is seen or heard, seconds.
const DARK_S: f64 = 3.0;
/// How long the page after it takes to appear, seconds.
const APPEARS_S: f64 = 1.2;
/// The view leaves the cockpit this long after the handle, seconds.
const LEFT_S: f64 = 0.42;
/// The parachute is watched for this long at most, and this long after the
/// pilot is down, seconds.
const DRIFT_S: f64 = 14.0;
const STANDS_S: f64 = 4.5;
/// Lower than this the landing is worth the wait, metres.
const LANDS_SOON_M: f64 = 55.0;
/// A jet that still flies this long after it should have hit was saved.
const SPARED_S: f64 = 1.2;
/// The eject key has to be held this long, seconds.
const HOLD_S: f64 = 0.5;
/// Where the pilot looks, over and over: at the ground or at the instruments,
/// and until when, seconds.
const LOOKS: [(bool, f64); 5] = [
    (true, 0.62),
    (false, 0.92),
    (true, 1.55),
    (false, 1.80),
    (true, 2.60),
];
/// In the last moments only the ground is left.
const LAST_LOOK_S: f64 = 0.75;
/// The instruments, below the glare shield.
const PANEL: Aim = Aim {
    yaw_rad: 0.0,
    pitch_rad: -0.52,
    steered: false,
};

#[derive(Debug, Clone, Copy, PartialEq, Default)]
enum State {
    #[default]
    Flying,
    /// Nothing helps any more: seconds since then, and until the impact.
    Falling {
        since_s: f64,
        hits_in_s: f64,
    },
    /// The seat takes the pilot out.
    Leaving {
        since_s: f64,
    },
    /// The pilot hangs under the parachute, seen from outside.
    Drifting {
        since_s: f64,
    },
    Dark {
        since_s: f64,
    },
}

/// What happens to the picture and the sound around the end of a flight.
#[derive(Debug, Clone, Default)]
pub struct Ending {
    /// The player wants to see it.
    pub on: bool,
    state: State,
    watch: LastSeconds,
    /// The view to go back to.
    before: Option<CameraMode>,
    held_s: f64,
    /// The eject key was pressed again while the parachute is watched.
    enough: bool,
}

impl Ending {
    pub fn new() -> Self {
        Self {
            on: true,
            ..Self::default()
        }
    }

    /// A new jet: all is well again. Returns the view the player had.
    pub fn reset(&mut self) -> Option<CameraMode> {
        let before = self.before.take();
        *self = Self {
            on: self.on,
            ..Self::default()
        };
        before
    }

    /// Whether the eject key has been held long enough.
    pub fn hold_eject(&mut self, held: bool, dt_s: f64) -> bool {
        let drifts = matches!(self.state, State::Drifting { .. });
        self.enough |= drifts && held && self.held_s <= 0.0;
        self.held_s = if held { self.held_s + dt_s } else { 0.0 };
        self.held_s >= HOLD_S
    }

    /// The eject key is down, but not for long enough yet.
    pub fn is_holding(&self) -> bool {
        self.held_s > 0.0 && self.held_s < HOLD_S
    }

    /// Moves on by one tick of the simulation.
    pub fn tick<F>(&mut self, world: &CombatWorld, ground_m: &F)
    where
        F: Fn(f64, f64) -> f64,
    {
        let me = world.player();
        let crashed = self.on && !me.is_alive();
        self.state = match self.state {
            State::Dark { since_s } => State::Dark {
                since_s: since_s + SIM_DT_S,
            },
            State::Leaving { since_s } if since_s > LEFT_S => {
                let lives = (me.state.ejection).is_some_and(|e| e.verdict == Verdict::Lived);
                if self.on && lives {
                    State::Drifting { since_s: 0.0 }
                } else {
                    State::Dark { since_s: 0.0 }
                }
            }
            // The empty jet may crash meanwhile, that ends nothing.
            State::Drifting { since_s } => {
                let over = me.escape.is_none_or(|e| {
                    let at = e.pilot_ned_m;
                    let high = -at.z - ground_m(at.y, -at.x) > LANDS_SOON_M;
                    e.down_s.map_or(since_s > DRIFT_S && high, |s| s > STANDS_S)
                });
                if over || self.enough {
                    State::Dark { since_s: 0.0 }
                } else {
                    State::Drifting {
                        since_s: since_s + SIM_DT_S,
                    }
                }
            }
            _ if crashed => State::Dark { since_s: 0.0 },
            State::Leaving { since_s } => State::Leaving {
                since_s: since_s + SIM_DT_S,
            },
            _ if me.state.ejection.is_some() => State::Leaving { since_s: 0.0 },
            State::Falling { since_s, hits_in_s } => {
                if since_s > hits_in_s + SPARED_S {
                    State::Flying
                } else {
                    State::Falling {
                        since_s: since_s + SIM_DT_S,
                        hits_in_s,
                    }
                }
            }
            State::Flying if self.on => {
                let hits = self.watch.watch(world, ground_m);
                hits.map_or(State::Flying, |hits_in_s| {
                    tracing::info!("nothing can save the jet, {hits_in_s:.1} s to go");
                    State::Falling {
                        since_s: 0.0,
                        hits_in_s,
                    }
                })
            }
            State::Flying => State::Flying,
        };
    }

    /// The view that is shown now, if the player's is `mode`.
    pub fn view(&mut self, mode: CameraMode) -> CameraMode {
        if self.state == State::Flying {
            self.before.take().unwrap_or(mode)
        } else {
            self.before.get_or_insert(mode);
            if self.is_drifting() {
                // Heard from where the camera is, not from the jet.
                CameraMode::Flyby
            } else {
                CameraMode::Cockpit
            }
        }
    }

    /// How afraid the pilot is, `0..=1`.
    pub fn fear(&self) -> f32 {
        match self.state {
            State::Flying | State::Drifting { .. } => 0.0,
            State::Falling { since_s, .. } => (0.6 + 0.4 * since_s / 1.5).min(1.0) as f32,
            State::Leaving { .. } | State::Dark { .. } => 1.0,
        }
    }

    /// How hard everything shakes, `0..=1`: more and more until the impact.
    pub fn shake(&self) -> f32 {
        match self.state {
            State::Falling { since_s, hits_in_s } => {
                (0.25 + 0.75 * since_s / hits_in_s.max(0.5)).min(1.0) as f32
            }
            State::Leaving { .. } => 1.0,
            State::Flying | State::Drifting { .. } | State::Dark { .. } => 0.0,
        }
    }

    /// Where the pilot looks. `flies_to` is the way the jet moves: right, up
    /// and forward.
    pub fn look(&self, flies_to: Vec3) -> Option<Aim> {
        let State::Falling { since_s, hits_in_s } = self.state else {
            return None;
        };
        let around = since_s % LOOKS[LOOKS.len() - 1].1;
        let at_ground = LOOKS.iter().find(|l| around < l.1).is_none_or(|l| l.0);
        if !at_ground && hits_in_s - since_s > LAST_LOOK_S {
            return Some(PANEL);
        }
        let to = flies_to.try_normalize().unwrap_or(Vec3::Z);
        Some(Aim {
            yaw_rad: to.x.atan2(to.z).clamp(-0.6, 0.6),
            // Under a hard pull the jet moves below its nose, behind the panel.
            pitch_rad: to.y.asin().clamp(-0.03, 0.3),
            steered: false,
        })
    }

    /// Pull on the stick that is seen: both hands haul at it, whatever the
    /// player does. The jet follows only the player.
    pub fn haul(&self, pull: f32) -> f32 {
        let State::Falling { since_s, .. } = self.state else {
            return pull;
        };
        let t = since_s as f32;
        let strains = 0.92 + 0.05 * (t * 31.0).sin() + 0.03 * (t * 47.0).sin();
        pull + (strains - pull).max(0.0) * (t / 0.35).min(1.0)
    }

    /// The HUD and all messages are gone.
    pub fn is_running(&self) -> bool {
        self.state != State::Flying
    }

    /// The jet falls, and its alarms call.
    pub fn is_falling(&self) -> bool {
        matches!(self.state, State::Falling { .. })
    }

    /// The seat is on its way out.
    pub fn is_leaving(&self) -> bool {
        matches!(self.state, State::Leaving { .. })
    }

    /// The parachute is watched from outside.
    pub fn is_drifting(&self) -> bool {
        matches!(self.state, State::Drifting { .. })
    }

    /// How far the seat has risen, metres.
    pub fn risen_m(&self) -> f64 {
        let State::Leaving { since_s } = self.state else {
            return 0.0;
        };
        0.5 * SEAT_MPS2 * (since_s - SEAT_FIRES_S).max(0.0).powi(2)
    }

    /// Nothing is seen or heard.
    pub fn is_dark(&self) -> bool {
        matches!(self.state, State::Dark { .. })
    }

    /// The dark has lasted long enough.
    pub fn is_over(&self) -> bool {
        matches!(self.state, State::Dark { since_s } if since_s >= DARK_S)
    }
}

/// How visible the page after the dark is, `shown_s` after it opened.
pub fn page_opacity(shown_s: f64) -> f32 {
    let t = (shown_s / APPEARS_S).clamp(0.0, 1.0) as f32;
    t * t * (3.0 - 2.0 * t)
}

/// The way a jet moves, as its pilot sees it: right, up and forward.
pub fn seen_from_seat(vel: DVec3, right: [f32; 3], up: [f32; 3], forward: [f32; 3]) -> Vec3 {
    let v = vel.as_vec3();
    Vec3::new(
        v.dot(Vec3::from(right)),
        v.dot(Vec3::from(up)),
        v.dot(Vec3::from(forward)),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_eject_key_must_be_held() {
        let mut e = Ending::new();
        for _ in 0..24 {
            assert!(!e.hold_eject(true, 0.02));
        }
        assert!(e.is_holding());
        assert!(!e.hold_eject(false, 0.02));
        for _ in 0..24 {
            assert!(!e.hold_eject(true, 0.02), "a new hold begins again");
        }
        assert!(e.hold_eject(true, 0.04));
    }

    #[test]
    fn the_view_comes_back() {
        let mut e = Ending::new();
        assert_eq!(e.view(CameraMode::Chase), CameraMode::Chase);
        e.state = State::Falling {
            since_s: 0.0,
            hits_in_s: 2.0,
        };
        assert_eq!(e.view(CameraMode::Chase), CameraMode::Cockpit);
        // Later it is asked with the view it has set itself.
        assert_eq!(e.view(CameraMode::Cockpit), CameraMode::Cockpit);
        assert_eq!(e.reset(), Some(CameraMode::Chase));
        assert!(!e.is_running() && e.on);
    }

    #[test]
    fn a_new_press_ends_the_view_of_the_parachute() {
        let mut e = Ending::new();
        assert_eq!(e.view(CameraMode::Chase), CameraMode::Chase);
        e.state = State::Leaving { since_s: 0.1 };
        e.hold_eject(true, 0.02);
        e.state = State::Drifting { since_s: 0.0 };
        assert_eq!(e.view(CameraMode::Chase), CameraMode::Flyby);
        e.hold_eject(true, 0.02);
        assert!(!e.enough, "the key is still down from before");
        e.hold_eject(false, 0.02);
        assert!(!e.enough);
        e.hold_eject(true, 0.02);
        assert!(e.enough);
        assert_eq!(e.reset(), Some(CameraMode::Chase));
        assert!(!e.enough);
    }

    #[test]
    fn eyes_go_between_ground_and_instruments_and_end_on_the_ground() {
        let mut e = Ending::new();
        let down = Vec3::new(0.1, -0.2, 1.0);
        let mut seen = (0, 0);
        let mut last = None;
        for k in 0..360 {
            let since_s = f64::from(k) / 120.0;
            e.state = State::Falling {
                since_s,
                hits_in_s: 3.0,
            };
            let aim = e.look(down).expect("looks");
            if aim == PANEL {
                seen.0 += 1;
            } else {
                seen.1 += 1;
            }
            last = Some(aim);
            assert!(e.haul(0.0) <= 1.0 && e.haul(1.0) >= 1.0);
        }
        assert!(seen.0 > 30 && seen.1 > seen.0, "{seen:?}");
        assert!(last.is_some_and(|a| a != PANEL));
    }
}
