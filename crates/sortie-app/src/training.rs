//! Which lessons the player has passed in which jet, saved in `training.ron`.

use std::collections::BTreeMap;
use std::path::Path;

use serde::{Deserialize, Serialize};
use sortie_script::{Lesson, Programme, TrainingDesc};
use sortie_sim::systems::Handling;

use crate::logbook::{Entry, Outcome};
use crate::marks::{Flown, Marks};
use crate::store;

const FILE: &str = "training.ron";

/// A lesson that was passed.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Pass {
    /// Seconds since 1970, UTC, of the first time.
    pub date_unix_s: u64,
    /// The best marks so far, of 100.
    pub best: u8,
}

/// One lesson in one jet, by who worked the switches.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
struct Passes {
    assisted: Option<Pass>,
    full: Option<Pass>,
}

impl Passes {
    fn of(&mut self, handling: Handling) -> &mut Option<Pass> {
        match handling {
            Handling::Assisted => &mut self.assisted,
            Handling::Full => &mut self.full,
        }
    }
}

/// Everything passed so far, by jet and mission.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Record {
    jets: BTreeMap<String, BTreeMap<String, Passes>>,
}

impl Record {
    pub fn load(config_dir: &Path) -> Self {
        store::load(&config_dir.join(FILE))
    }

    pub fn save(&self, config_dir: &Path) {
        store::save(&config_dir.join(FILE), self);
    }

    /// Counts a flight that has ended, and says whether it was a lesson that
    /// is now passed. `flown` is what its marks rest on.
    pub fn add(
        &mut self,
        p: &Programme,
        mission: &str,
        handling: Handling,
        flight: &Entry,
        flown: &Flown,
    ) -> bool {
        let lesson = p.lessons().find(|l| l.mission == mission);
        let Some(lesson) = lesson.filter(|_| flight.outcome == Outcome::Completed) else {
            return false;
        };
        let marks = Marks::of(flown, lesson.par_s).total();
        let jet = self.jets.entry(p.jet.clone()).or_default();
        let passes = jet.entry(mission.to_owned()).or_default();
        let pass = passes.of(handling).get_or_insert_with(|| Pass {
            date_unix_s: flight.date_unix_s,
            best: 0,
        });
        pass.best = pass.best.max(marks);
        true
    }

    /// The best that counts for this lesson: whoever can do it alone does not
    /// need to do it with help.
    pub fn pass(&self, jet: &str, lesson: &Lesson) -> Option<&Pass> {
        let passes = self.jets.get(jet)?.get(&lesson.mission)?;
        match lesson.handling {
            Handling::Assisted => {
                let both = [&passes.assisted, &passes.full];
                both.into_iter().flatten().max_by_key(|p| p.best)
            }
            Handling::Full => passes.full.as_ref(),
        }
    }

    /// The first lesson that is still to be passed, by its number in the
    /// programme, looking from `from` on and then from the beginning.
    pub fn next(&self, p: &Programme, from: usize) -> Option<usize> {
        let open: Vec<usize> = (p.lessons().enumerate())
            .filter(|(_, l)| self.pass(&p.jet, l).is_none())
            .map(|(i, _)| i)
            .collect();
        open.iter().find(|i| **i >= from).or(open.first()).copied()
    }

    /// What the pilot is called in this jet: that of the last phase before
    /// which nothing is missing.
    pub fn standing<'a>(&self, p: &'a Programme) -> Option<&'a str> {
        let last = self.phases_passed(p).checked_sub(1)?;
        p.phases.get(last).map(|phase| phase.standing.as_str())
    }

    /// How many phases are passed before the first in which something is
    /// missing.
    fn phases_passed(&self, p: &Programme) -> usize {
        let passed = |l: &Lesson| self.pass(&p.jet, l).is_some();
        let whole = p
            .phases
            .iter()
            .map(|phase| phase.lessons.iter().all(passed));
        whole.take_while(|whole| *whole).count()
    }

    /// Lessons passed in this jet, and the average of their best marks.
    pub fn marks_in(&self, p: &Programme) -> (usize, Option<u8>) {
        let best: Vec<u32> = (p.lessons())
            .filter_map(|l| self.pass(&p.jet, l))
            .map(|pass| u32::from(pass.best))
            .collect();
        let mean = best.iter().sum::<u32>().checked_div(best.len() as u32);
        (best.len(), mean.and_then(|m| u8::try_from(m).ok()))
    }
}

/// What a pilot is called over all jets, by what the training has shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Rank {
    Cadet,
    Wingman,
    FlightLead,
    Instructor,
    ChiefInstructor,
}

impl Rank {
    const ALL: [Self; 5] = [
        Self::Cadet,
        Self::Wingman,
        Self::FlightLead,
        Self::Instructor,
        Self::ChiefInstructor,
    ];

    pub fn title(self) -> &'static str {
        match self {
            Self::Cadet => "Cadet",
            Self::Wingman => "Wingman",
            Self::FlightLead => "Flight lead",
            Self::Instructor => "Instructor",
            Self::ChiefInstructor => "Chief instructor",
        }
    }

    /// What it takes, as an order.
    pub fn takes(self) -> &'static str {
        match self {
            Self::Cadet => "Nothing",
            Self::Wingman => "Pass the first two phases in one jet",
            Self::FlightLead => "Pass the whole training of one jet",
            Self::Instructor => "Pass the whole training of three jets",
            Self::ChiefInstructor => "Pass the whole training of every jet",
        }
    }

    /// The one above.
    pub fn next(self) -> Option<Self> {
        Self::ALL.into_iter().find(|r| *r > self)
    }

    pub fn of(record: &Record, training: &TrainingDesc) -> Self {
        let phases = |p: &Programme| record.phases_passed(p);
        let all = &training.programmes;
        let qualified = |p: &&Programme| phases(p) == p.phases.len();
        match all.iter().filter(qualified).count() {
            0 if all.iter().any(|p| phases(p) >= 2) => Self::Wingman,
            0 => Self::Cadet,
            n if n == all.len() => Self::ChiefInstructor,
            1 | 2 => Self::FlightLead,
            _ => Self::Instructor,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sortie_script::Phase;
    use sortie_sim::systems::Groups;

    fn programme(jet: &str) -> Programme {
        let phase = |standing: &str, lessons: &[(&str, Handling)]| Phase {
            title: String::new(),
            about: String::new(),
            standing: standing.to_owned(),
            lessons: (lessons.iter())
                .map(|(m, h)| Lesson {
                    par_s: 100.0,
                    own: Groups::NONE,
                    new: Groups::NONE,
                    mission: (*m).to_owned(),
                    handling: *h,
                    note: String::new(),
                })
                .collect(),
        };
        Programme {
            jet: jet.to_owned(),
            about: String::new(),
            phases: vec![
                phase(
                    "Student",
                    &[("a", Handling::Assisted), ("b", Handling::Assisted)],
                ),
                phase("Qualified", &[("b", Handling::Full)]),
            ],
        }
    }

    fn flight(outcome: Outcome) -> Entry {
        Entry {
            outcome,
            date_unix_s: 7,
            ..Entry::default()
        }
    }

    #[test]
    fn only_a_completed_lesson_counts_and_only_in_its_jet() {
        let (p, other) = (programme("f16c"), programme("f15c"));
        let mut r = Record::default();
        for lost in [Outcome::Failed, Outcome::Ended] {
            assert!(!r.add(
                &p,
                "a",
                Handling::Assisted,
                &flight(lost),
                &Flown::default()
            ));
        }
        assert!(!r.add(
            &p,
            "z",
            Handling::Full,
            &flight(Outcome::Completed),
            &Flown::default()
        ));
        assert_eq!(r, Record::default());
        assert_eq!((r.next(&p, 0), r.standing(&p)), (Some(0), None));

        assert!(r.add(
            &p,
            "a",
            Handling::Assisted,
            &flight(Outcome::Completed),
            &Flown::default()
        ));
        assert_eq!((r.next(&p, 0), r.standing(&p)), (Some(1), None));
        assert_eq!((r.next(&other, 0), r.standing(&other)), (Some(0), None));
    }

    #[test]
    fn whoever_flies_it_alone_has_passed_it_with_help_too() {
        let p = programme("f16c");
        let mut r = Record::default();
        let won = flight(Outcome::Completed);
        r.add(&p, "b", Handling::Full, &won, &Flown::default());
        assert_eq!(r.next(&p, 1), Some(0), "nothing left behind the first");
        assert_eq!(r.standing(&p), None);
        r.add(&p, "a", Handling::Assisted, &won, &Flown::default());
        assert_eq!((r.next(&p, 0), r.standing(&p)), (None, Some("Qualified")));

        // The other way round it does not hold.
        let mut r = Record::default();
        r.add(&p, "a", Handling::Assisted, &won, &Flown::default());
        r.add(&p, "b", Handling::Assisted, &won, &Flown::default());
        assert_eq!((r.next(&p, 0), r.standing(&p)), (Some(2), Some("Student")));
    }

    #[test]
    fn the_rank_grows_with_the_jets_that_are_mastered() {
        let training = TrainingDesc {
            programmes: crate::jets::JETS.iter().map(|j| programme(j)).collect(),
        };
        let won = flight(Outcome::Completed);
        let mut r = Record::default();
        let mut ranks = vec![Rank::of(&r, &training)];
        for p in &training.programmes {
            for l in p.lessons() {
                r.add(p, &l.mission, l.handling, &won, &Flown::default());
            }
            ranks.push(Rank::of(&r, &training));
            assert_eq!(r.marks_in(p).0, p.lessons().count());
        }
        use Rank::{Cadet, ChiefInstructor, FlightLead, Instructor};
        assert_eq!(ranks[..3], [Cadet, FlightLead, FlightLead]);
        let last = ranks.len() - 1;
        assert!(ranks[3..last].iter().all(|r| *r == Instructor));
        assert_eq!(ranks[last], ChiefInstructor);
        assert_eq!(ChiefInstructor.next(), None);
        assert_eq!(Cadet.next(), Some(Rank::Wingman));
    }

    #[test]
    fn the_best_marks_are_kept() {
        let p = programme("f16c");
        let mut r = Record::default();
        let won = flight(Outcome::Completed);
        let after = |time_s| Flown {
            time_s,
            fuel: 0.5,
            ..Flown::default()
        };
        let lessons: Vec<_> = p.lessons().collect();
        let best = |r: &Record, i: usize| r.pass("f16c", lessons[i]).map(|p| p.best);
        for (time_s, marks) in [(150.0, 84), (100.0, 100), (200.0, 100)] {
            r.add(&p, "b", Handling::Assisted, &won, &after(time_s));
            assert_eq!(best(&r, 1), Some(marks));
        }
        // Marks of a flight alone also count with help, but not the reverse.
        r.add(&p, "b", Handling::Full, &won, &after(150.0));
        assert_eq!((best(&r, 1), best(&r, 2)), (Some(100), Some(84)));
    }

    #[test]
    fn the_record_survives_a_restart() {
        let dir = std::env::temp_dir().join(format!("sortie-training-{}", std::process::id()));
        let p = programme("f22a");
        let mut r = Record::default();
        r.add(
            &p,
            "a",
            Handling::Assisted,
            &flight(Outcome::Completed),
            &Flown::default(),
        );
        r.add(
            &p,
            "b",
            Handling::Full,
            &flight(Outcome::Completed),
            &Flown::default(),
        );
        r.save(&dir);
        assert_eq!(Record::load(&dir), r);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn saved_bomber_and_hidden_mission_progress_is_ignored_safely() {
        let saved = r#"(jets: {
            "b52h": {
                "42_big_wings": (assisted: Some((date_unix_s: 10, best: 90))),
                "45_check_b52h": (full: Some((date_unix_s: 20, best: 95))),
            },
            "f16c": {
                "a": (assisted: Some((date_unix_s: 30, best: 88))),
                "42_big_wings": (assisted: Some((date_unix_s: 40, best: 75))),
            },
        })"#;
        let mut r: Record = ron::from_str(saved).expect("record loads");
        let training = TrainingDesc {
            programmes: crate::jets::JETS.iter().map(|j| programme(j)).collect(),
        };
        let f16 = training.of("f16c").expect("f16c");
        assert_eq!(r.marks_in(f16), (1, Some(88)));
        assert_eq!(r.next(f16, 0), Some(1));
        assert_eq!(Rank::of(&r, &training), Rank::Cadet);

        let won = flight(Outcome::Completed);
        for p in &training.programmes {
            for l in p.lessons() {
                r.add(p, &l.mission, l.handling, &won, &Flown::default());
            }
        }
        assert_eq!(Rank::of(&r, &training), Rank::ChiefInstructor);
    }

    #[test]
    fn minimal_and_legacy_training_records_load_cleanly() {
        let dir =
            std::env::temp_dir().join(format!("sortie-training-compat-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("dir");

        // Partial Pass/Passes records (e.g. from before `best` marks existed) + unknown field.
        let legacy = r#"(
            jets: {
                "f16c": {
                    "a": (assisted: Some((date_unix_s: 100))),
                    "b": (full: Some((best: 92))),
                },
            },
            unknown_field: 1,
        )"#;
        std::fs::write(dir.join(FILE), legacy).expect("write");
        let r = Record::load(&dir);
        assert!(!dir.join("training.ron.bad").exists());
        let p = programme("f16c");
        let lessons: Vec<_> = p.lessons().collect();
        assert_eq!(
            r.pass("f16c", lessons[0])
                .map(|pass| (pass.date_unix_s, pass.best)),
            Some((100, 0))
        );
        assert_eq!(
            r.pass("f16c", lessons[2])
                .map(|pass| (pass.date_unix_s, pass.best)),
            Some((0, 92))
        );

        // Minimal empty file.
        std::fs::write(dir.join(FILE), "()").expect("write empty");
        assert_eq!(Record::load(&dir), Record::default());
        assert!(!dir.join("training.ron.bad").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
