//! The training of each jet (`missions/training.ron`): lessons in phases that
//! lead from a helped cockpit to one that the pilot works alone.

use std::collections::BTreeMap;
use std::path::Path;

use serde::Deserialize;
use sortie_sim::systems::{Group, Groups, Handling};

use crate::desc::MissionEntry;
use crate::runtime::ScriptError;

/// One flight of a programme.
#[derive(Debug, Clone, PartialEq)]
pub struct Lesson {
    /// Folder name of the mission.
    pub mission: String,
    /// Who works the switches, whatever the player's own setting is.
    pub handling: Handling,
    /// What the helper leaves to the pilot: all that was taught up to here.
    pub own: Groups,
    /// What of that is new in this lesson.
    pub new: Groups,
    /// Seconds that give all marks for time.
    pub par_s: f64,
    /// What is special about it in this jet; may be empty.
    pub note: String,
}

/// Lessons that belong together.
#[derive(Debug, Clone, PartialEq)]
pub struct Phase {
    pub title: String,
    pub about: String,
    /// What a pilot who has passed it is called.
    pub standing: String,
    pub lessons: Vec<Lesson>,
}

/// The training in one jet.
#[derive(Debug, Clone, PartialEq)]
pub struct Programme {
    /// Folder of the jet under `data/aircraft`.
    pub jet: String,
    pub about: String,
    pub phases: Vec<Phase>,
}

impl Programme {
    /// All lessons in the order in which they are flown.
    pub fn lessons(&self) -> impl Iterator<Item = &Lesson> {
        self.phases.iter().flat_map(|p| &p.lessons)
    }

    /// Whether this mission is one of its lessons.
    pub fn teaches(&self, mission: &str) -> bool {
        self.lessons().any(|l| l.mission == mission)
    }
}

/// The programmes of all jets.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct TrainingDesc {
    pub programmes: Vec<Programme>,
}

/// The file: the phases once for all jets, and what is special about each jet.
#[derive(Deserialize)]
struct File {
    phases: Vec<PhaseRow>,
    programmes: Vec<JetRow>,
}

#[derive(Deserialize)]
struct PhaseRow {
    title: String,
    about: String,
    standing: String,
    /// Only for these jets; for all if empty.
    #[serde(default)]
    jets: Vec<String>,
    lessons: Vec<LessonRow>,
}

#[derive(Deserialize)]
struct LessonRow {
    mission: String,
    handling: Handling,
    par_s: f64,
    /// Groups of switches that the helper leaves to the pilot from here on.
    #[serde(default)]
    hands_over: Vec<Group>,
    #[serde(default)]
    jets: Vec<String>,
}

#[derive(Deserialize)]
struct JetRow {
    jet: String,
    about: String,
    /// By mission.
    notes: BTreeMap<String, String>,
}

impl TrainingDesc {
    /// Loads the programmes under `data_dir`; there are none if there is no
    /// file. Every lesson must be one of `missions`.
    pub fn load(data_dir: &Path, missions: &[MissionEntry]) -> Result<Self, ScriptError> {
        let path = data_dir.join("missions/training.ron");
        let text = match std::fs::read_to_string(&path) {
            Ok(t) => t,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Self::default()),
            Err(source) => return Err(ScriptError::Io { path, source }),
        };
        ron::from_str::<File>(&text)
            .map_err(|e| e.to_string())
            .and_then(|f| f.check(missions).map(|()| f.programmes()))
            .map_err(|message| ScriptError::Parse { path, message })
    }

    /// The training in this jet.
    pub fn of(&self, jet: &str) -> Option<&Programme> {
        self.programmes.iter().find(|p| p.jet == jet)
    }

    /// Keeps only the programmes for `jets`.
    pub fn for_jets(mut self, jets: &[&str]) -> Self {
        self.programmes.retain(|p| jets.contains(&p.jet.as_str()));
        self
    }
}

impl File {
    fn check(&self, missions: &[MissionEntry]) -> Result<(), String> {
        let is_jet = |id: &String| self.programmes.iter().any(|p| p.jet == *id);
        for phase in &self.phases {
            for l in &phase.lessons {
                if l.par_s < 1.0 {
                    return Err(format!("`{}` has no time", l.mission));
                }
                if !missions.iter().any(|m| m.desc.id == l.mission) {
                    return Err(format!("no mission `{}`", l.mission));
                }
            }
            let named = phase.lessons.iter().flat_map(|l| &l.jets);
            if let Some(id) = phase.jets.iter().chain(named).find(|id| !is_jet(id)) {
                return Err(format!("no programme for `{id}`"));
            }
        }
        for p in &self.programmes {
            let known = |id: &&String| self.lessons_of(&p.jet).any(|l| l.mission == **id);
            if let Some(id) = p.notes.keys().find(|id| !known(id)) {
                return Err(format!("`{}` has a note but no lesson `{id}`", p.jet));
            }
        }
        Ok(())
    }

    fn lessons_of<'a>(&'a self, jet: &'a str) -> impl Iterator<Item = &'a LessonRow> {
        let phases = self.phases.iter().filter(move |p| flies(&p.jets, jet));
        let lessons = phases.flat_map(|p| &p.lessons);
        lessons.filter(move |l| flies(&l.jets, jet))
    }

    fn programmes(self) -> TrainingDesc {
        let programme = |row: &JetRow| {
            let mut own = Groups::NONE;
            let mut lesson = |l: &LessonRow| {
                let before = own;
                own = l.hands_over.iter().fold(own, |own, g| own.with(*g));
                Lesson {
                    mission: l.mission.clone(),
                    handling: l.handling,
                    par_s: l.par_s,
                    own,
                    new: own.beyond(before),
                    note: row.notes.get(&l.mission).cloned().unwrap_or_default(),
                }
            };
            Programme {
                jet: row.jet.clone(),
                about: row.about.clone(),
                phases: (self.phases.iter())
                    .filter(|p| flies(&p.jets, &row.jet))
                    .map(|p| Phase {
                        title: p.title.clone(),
                        about: p.about.clone(),
                        standing: p.standing.clone(),
                        lessons: (p.lessons.iter())
                            .filter(|l| flies(&l.jets, &row.jet))
                            .map(&mut lesson)
                            .collect(),
                    })
                    .collect(),
            }
        };
        TrainingDesc {
            programmes: self.programmes.iter().map(programme).collect(),
        }
    }
}

fn flies(jets: &[String], jet: &str) -> bool {
    jets.is_empty() || jets.iter().any(|j| j == jet)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::desc::{MissionKind, discover_missions};
    use sortie_sim::aircraft::{AircraftSpec, JETS};

    #[test]
    fn every_jet_has_a_programme_from_assisted_to_full() {
        let data = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let missions = discover_missions(&data).expect("missions");
        let t = TrainingDesc::load(&data, &missions).expect("readable");
        let jets: Vec<_> = t.programmes.iter().map(|p| p.jet.as_str()).collect();
        assert_eq!(jets, JETS);
        for p in &t.programmes {
            let jet = &p.jet;
            assert_eq!(p.phases.len(), 4, "{jet}");
            assert_eq!(p.phases[3].standing, "Qualified", "{jet}");
            for (i, phase) in p.phases.iter().enumerate() {
                let mode = if i < 3 {
                    Handling::Assisted
                } else {
                    Handling::Full
                };
                assert!(!phase.lessons.is_empty(), "{jet}");
                assert!(phase.lessons.iter().all(|l| l.handling == mode), "{jet}");
            }
            // Nothing twice, and nothing in Full that was not taught before.
            let all: Vec<_> = p.lessons().map(|l| (&l.mission, l.handling)).collect();
            for (i, l) in all.iter().enumerate() {
                assert!(!all[..i].contains(l), "{jet}: {l:?}");
                let exam = |m: &&MissionEntry| m.desc.id == *l.0 && m.desc.exam;
                let taught = all[..i].contains(&(l.0, Handling::Assisted))
                    || missions.iter().any(|m| exam(&m));
                assert!(l.1 == Handling::Assisted || taught, "{jet}: {l:?}");
            }
            let last = p.lessons().last().expect("lessons");
            let last = missions.iter().find(|m| m.desc.id == last.mission);
            assert!(
                last.is_some_and(|m| m.desc.exam),
                "{jet} has no check flight"
            );
            let path = data.join(format!("aircraft/{jet}/aircraft.ron"));
            let spec = AircraftSpec::load(&path).expect("jet");
            for m in &missions {
                let id = &m.desc.id;
                let fights = !m.desc.enemies.is_empty() || !m.desc.ground_targets.is_empty();
                if spec.free_flight_only {
                    assert!(!fights || !p.teaches(id), "{jet} does not fight in {id}");
                } else if m.desc.aircraft.as_ref().is_some_and(|a| a != jet) {
                    assert!(!p.teaches(id), "{id} belongs to another jet, not {jet}");
                } else if m.desc.kind == MissionKind::Training {
                    assert!(p.teaches(id), "{jet} lacks {id}");
                }
            }
        }
    }

    #[test]
    fn what_was_taught_stays_with_the_pilot() {
        let data = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let missions = discover_missions(&data).expect("missions");
        let t = TrainingDesc::load(&data, &missions).expect("readable");
        for p in &t.programmes {
            let mut before = Groups::NONE;
            for l in p.lessons() {
                assert!(before.beyond(l.own).is_empty(), "{}: {l:?}", p.jet);
                assert_eq!(l.new, l.own.beyond(before), "{}: {l:?}", p.jet);
                before = l.own;
            }
            // The unarmed jet has nothing to defend itself with.
            let taught = |g: &Group| p.jet != "xf15" || *g != Group::Defence;
            let all: Groups = Group::ALL.into_iter().filter(taught).collect();
            assert_eq!(before, all, "{}", p.jet);
            assert!(p.lessons().take(2).all(|l| l.own.is_empty()), "{}", p.jet);
        }
    }

    #[test]
    fn a_programme_with_a_mistake_is_refused() {
        let data = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        assert!(TrainingDesc::load(&data, &[]).is_err(), "unknown missions");
        let none = TrainingDesc::load(Path::new("/nowhere"), &[]).expect("fine");
        assert!(none.programmes.is_empty());
        let missions = discover_missions(&data).expect("missions");
        let check = |phase_jets: &str, note: &str| {
            let text = format!(
                r#"(phases: [(title: "", about: "", standing: "", jets: [{phase_jets}],
                    lessons: [(mission: "24_power", handling: Full, par_s: 90)])],
                   programmes: [(jet: "f16c", about: "", notes: {{"{note}": "x"}})])"#
            );
            ron::from_str::<File>(&text)
                .expect("format")
                .check(&missions)
        };
        assert_eq!(check("", "24_power"), Ok(()));
        assert!(check("", "25_fuel").is_err(), "note without a lesson");
        assert!(check(r#""f99""#, "24_power").is_err(), "unknown jet");
    }
}
