//! How well a lesson was flown. The marks follow from the simulated flight
//! alone, tick by tick, so that its film gives the same ones.

use sortie_sim::aircraft::AircraftSpec;
use sortie_sim::combat::CombatWorld;

use crate::logbook::duration_label;

/// Off the ground for less than this is a bounce, not a flight.
const BOUNCE_S: f64 = 5.0;
/// Sink rates at the touchdown that give all marks, and none.
const SOFT_MPS: f64 = 1.5;
const HARD_MPS: f64 = 4.0;
/// Shares of the fuel that give all marks, and none.
const RESERVE: f64 = 0.25;
const NEARLY_DRY: f64 = 0.05;
/// This much of the jet broken gives none.
const WRECKED: f64 = 0.5;
/// So many steps done by the game give none.
const MANY_HINTS: f64 = 6.0;

/// What a flight is marked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Part {
    Damage,
    Time,
    Touchdown,
    Fuel,
    Hints,
}

impl Part {
    /// All of them, with the marks that each can give.
    const ALL: [(Self, f64); 5] = [
        (Self::Damage, 30.0),
        (Self::Time, 25.0),
        (Self::Touchdown, 20.0),
        (Self::Fuel, 15.0),
        (Self::Hints, 10.0),
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Damage => "Damage",
            Self::Time => "Time",
            Self::Touchdown => "Touchdown",
            Self::Fuel => "Fuel",
            Self::Hints => "On your own",
        }
    }
}

/// What the marks rest on.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Flown {
    pub time_s: f64,
    /// Sink rate at the last landing, the hardest if the jet bounced.
    pub touchdown_mps: Option<f64>,
    /// Fuel left, as a share of what the tanks hold.
    pub fuel: f64,
    /// How much of the jet is broken, `0.0..=1.0`.
    pub damage: f64,
    /// Steps of a list that the game did for the pilot.
    pub hints: u32,
}

/// Watches a flight for its marks.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Examiner {
    pub flown: Flown,
    airborne_s: f64,
    /// Climb rate in the last tick off the ground.
    climb_mps: f64,
}

impl Examiner {
    /// Takes in one tick. `hint` says that the game did a step in it.
    pub fn watch(&mut self, world: &CombatWorld, spec: &AircraftSpec, hint: bool, dt_s: f64) {
        let p = world.player();
        let (st, f) = (&p.state, &mut self.flown);
        f.time_s = world.sim_time_s;
        f.fuel = st.fuel_kg / st.systems.fuel.capacity_kg(&spec.systems.fuel).max(1.0);
        f.hints += u32::from(hint);
        let h = &st.health;
        let whole = [h.wing_l, h.wing_r, h.tail_l, h.tail_r, h.fin];
        let whole = whole.into_iter().fold(p.damage.airframe_hp, f64::min);
        let legs = st.gear.broken.contains(&true);
        f.damage = if legs { 1.0 } else { 1.0 - whole };
        self.touch(st.gear.weight_on_wheels, st.climb_rate_mps(), dt_s);
    }

    fn touch(&mut self, on_ground: bool, climb_mps: f64, dt_s: f64) {
        if !on_ground {
            self.airborne_s += dt_s;
            self.climb_mps = climb_mps;
        } else if self.airborne_s > 0.0 {
            let sink = (-self.climb_mps).max(0.0);
            let landing = &mut self.flown.touchdown_mps;
            if self.airborne_s >= BOUNCE_S {
                *landing = Some(sink);
            } else if let Some(hardest) = landing {
                *hardest = hardest.max(sink);
            }
            self.airborne_s = 0.0;
        }
    }
}

/// The marks of one flight.
#[derive(Debug, Clone, PartialEq)]
pub struct Marks {
    /// Marks reached and possible for each part that counts.
    pub parts: Vec<(Part, f64, f64)>,
    flown: Flown,
    par_s: f64,
}

impl Marks {
    /// Marks for a flight that should take `par_s` at most.
    pub fn of(flown: &Flown, par_s: f64) -> Self {
        // 1 at `best`, 0 at `worst`, and even in between.
        let between =
            |x: f64, best: f64, worst: f64| ((x - worst) / (best - worst)).clamp(0.0, 1.0);
        let share = |part| {
            Some(match part {
                Part::Damage => between(flown.damage, 0.0, WRECKED),
                Part::Time => between(flown.time_s, par_s, 2.0 * par_s),
                Part::Touchdown => between(flown.touchdown_mps?, SOFT_MPS, HARD_MPS),
                Part::Fuel => between(flown.fuel, RESERVE, NEARLY_DRY),
                Part::Hints => between(f64::from(flown.hints), 0.0, MANY_HINTS),
            })
        };
        let parts = Part::ALL.into_iter();
        Self {
            parts: parts
                .filter_map(|(p, of)| Some((p, share(p)? * of, of)))
                .collect(),
            flown: *flown,
            par_s,
        }
    }

    /// All together, of 100. What does not count makes the rest weigh more.
    pub fn total(&self) -> u8 {
        let (got, of) = self
            .parts
            .iter()
            .fold((0.0, 0.0), |sum, p| (sum.0 + p.1, sum.1 + p.2));
        // Only a flawless flight gets them all.
        (100.0 * got / of).floor() as u8
    }

    /// What cost the most marks, and how to do better.
    pub fn advice(&self) -> Option<String> {
        let lost = |p: &&(Part, f64, f64)| p.2 - p.1;
        let worst = (self.parts.iter())
            .filter(|p| lost(p) > 0.05)
            .max_by(|a, b| lost(a).total_cmp(&lost(b)))?;
        let f = &self.flown;
        Some(match worst.0 {
            Part::Damage => "The jet was damaged. Bring it home whole for more marks.".to_owned(),
            Part::Time => format!(
                "More marks if you need {} at most.",
                duration_label(self.par_s)
            ),
            Part::Touchdown => format!(
                "You touched down at {:.1} m/s. More marks below {SOFT_MPS:.1} m/s: raise the \
                 nose a little just before the wheels touch.",
                f.touchdown_mps.unwrap_or_default()
            ),
            Part::Fuel => format!(
                "You had {:.0}% of your fuel left. More marks with {:.0}%: use less afterburner.",
                100.0 * f.fuel,
                100.0 * RESERVE
            ),
            Part::Hints if f.hints == 1 => {
                "The game did a step for you. More marks if you do it yourself.".to_owned()
            }
            Part::Hints => format!(
                "The game did {} steps for you. More marks if you do them yourself.",
                f.hints
            ),
        })
    }

    /// What was reached in a part, in words.
    pub fn reached(&self, part: Part) -> String {
        let f = &self.flown;
        match part {
            Part::Damage if f.damage <= 0.0 => "None".to_owned(),
            Part::Damage => format!("{:.0}%", (100.0 * f.damage).max(1.0)),
            Part::Time => duration_label(f.time_s),
            Part::Touchdown => format!("{:.1} m/s", f.touchdown_mps.unwrap_or_default()),
            Part::Fuel => format!("{:.0}% left", 100.0 * f.fuel),
            Part::Hints if f.hints == 0 => "Every step".to_owned(),
            Part::Hints => format!("{} steps by the game", f.hints),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const GOOD: Flown = Flown {
        time_s: 90.0,
        touchdown_mps: Some(1.0),
        fuel: 0.5,
        damage: 0.0,
        hints: 0,
    };

    #[test]
    fn a_flawless_flight_gets_all_marks_and_no_advice() {
        for touchdown_mps in [Some(1.0), None] {
            let f = Flown {
                touchdown_mps,
                ..GOOD
            };
            let m = Marks::of(&f, 100.0);
            assert_eq!((m.total(), m.advice()), (100, None));
        }
    }

    #[test]
    fn each_fault_costs_marks_and_is_named() {
        let faults = [
            (
                Flown {
                    time_s: 150.0,
                    ..GOOD
                },
                "1 min 40 s",
            ),
            (
                Flown {
                    touchdown_mps: Some(3.0),
                    ..GOOD
                },
                "3.0 m/s",
            ),
            (Flown { fuel: 0.1, ..GOOD }, "10%"),
            (
                Flown {
                    damage: 0.2,
                    ..GOOD
                },
                "damaged",
            ),
            (Flown { hints: 3, ..GOOD }, "3 steps"),
        ];
        for (f, word) in faults {
            let m = Marks::of(&f, 100.0);
            assert!(m.total() < 100, "{f:?}");
            let advice = m.advice().expect("something to improve");
            assert!(advice.contains(word), "{advice}");
        }
        let worst = Flown {
            time_s: 900.0,
            touchdown_mps: Some(9.0),
            fuel: 0.0,
            damage: 1.0,
            hints: 20,
        };
        assert_eq!(Marks::of(&worst, 100.0).total(), 0);
    }

    #[test]
    fn a_bounce_counts_for_the_landing_before_it() {
        let mut e = Examiner::default();
        e.touch(true, -3.0, 1.0);
        assert_eq!(e.flown.touchdown_mps, None, "it stood there from the start");
        e.touch(false, -1.0, 60.0);
        e.touch(true, 0.0, 0.1);
        assert_eq!(e.flown.touchdown_mps, Some(1.0));
        e.touch(false, -2.5, 0.5);
        e.touch(true, 0.0, 0.1);
        assert_eq!(e.flown.touchdown_mps, Some(2.5));
        e.touch(false, -0.5, 60.0);
        e.touch(true, 0.0, 0.1);
        assert_eq!(e.flown.touchdown_mps, Some(0.5), "a new landing");
    }
}
