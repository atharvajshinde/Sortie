//! What the radio tells the player: watches a flight and asks for calls.
//!
//! Training flights have an instructor who reads the hints out. Everywhere
//! else the wingman speaks while there is one, and the controller otherwise.

use std::collections::{HashMap, HashSet};

use sortie_audio::radio::{Call, Height, Radio, Topic, Voice};
use sortie_core::ships::ShipKind;
use sortie_script::desc::MissionKind;
use sortie_script::{MissionOutcome, MissionRuntime};
use sortie_sim::combat::CombatWorld;
use sortie_sim::missile::MissileTrack;

/// Share of the tank at which fuel is called low, ahead of the alarm at 15 %.
const LOW_FUEL: f64 = 0.20;
/// An enemy this near is announced, metres, and again after this many seconds.
const BANDIT_M: f64 = 12_000.0;
const BANDIT_AGAIN_S: f64 = 60.0;
/// An enemy behind is a danger within this distance, metres, when its nose
/// points at the player within this angle.
const SIX_M: f64 = 2_500.0;
const SIX_AIM_COS: f64 = 0.94;
/// An enemy this far above or below the horizon is called high or low.
const HIGH_RAD: f64 = 0.14;
/// A hint has to stay this long before it is read out.
const HINT_STAYS_S: f64 = 0.4;
/// The clock of an online game may be set back a little within one flight.
const NEW_FLIGHT_S: f64 = 1.0;

/// A living enemy as seen from the player's jet.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Bandit {
    id: u32,
    distance_m: f64,
    /// Clockwise from the nose, `0..TAU`.
    bearing_rad: f64,
    /// Above the horizon.
    elevation_rad: f64,
    /// Its nose points at the player.
    aims: bool,
}

/// What matters of one moment of a flight.
#[derive(Debug, Clone, Default)]
struct Facts {
    time_s: f64,
    /// The mission, if it is one.
    mission: Option<String>,
    training: bool,
    outcome: MissionOutcome,
    hint: String,
    flies: bool,
    airborne: bool,
    /// Missiles that follow the player, and whether they do so by radar.
    missiles: Vec<(u64, bool)>,
    fuel: f64,
    bandits: Vec<Bandit>,
    /// Everybody else who is alive, and whether they are friends.
    alive: HashMap<u32, bool>,
    /// Those whose wrecks are still there.
    dead: HashSet<u32>,
    kills: u32,
    targets_down: usize,
    ships_down: usize,
    wingman: bool,
    /// Against other people.
    online: bool,
    jet: JetSays,
}

/// What the jet has to tell its pilot at this moment.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct JetSays {
    /// Its voice is switched on and has power.
    pub speaks: bool,
    /// Dangers that last, the worst first.
    pub dangers: Vec<Topic>,
    /// Everything that is broken, a bit for each.
    pub faults: u128,
}

impl Facts {
    fn of(
        world: &CombatWorld,
        mission: Option<&MissionRuntime>,
        online: bool,
        jet: JetSays,
    ) -> Self {
        let me = world.player();
        let at = me.state.pos_ned_m;
        let (heading, _, _) = me.state.euler_rad();
        let others = || world.aircraft.iter().filter(|a| a.id != me.id);
        let bandits = others()
            .filter(|a| !a.friendly && a.is_alive())
            .map(|a| {
                let to = a.state.pos_ned_m - at;
                let nose = a.state.att * glam::DVec3::X;
                Bandit {
                    id: a.id,
                    distance_m: to.length(),
                    bearing_rad: (to.y.atan2(to.x) - heading).rem_euclid(std::f64::consts::TAU),
                    elevation_rad: (-to.z).atan2(to.x.hypot(to.y)),
                    aims: nose.dot(-to.normalize_or_zero()) > SIX_AIM_COS,
                }
            })
            .collect();
        let missiles = (world.missiles.iter())
            .filter(|m| m.track == MissileTrack::Aircraft(me.id))
            // One guided from afar is not noticed before its radar is on.
            .filter(|m| m.radar.is_none() || m.is_heard_by(me.id))
            .map(|m| (m.id, m.radar.is_some()))
            .collect();
        Self {
            time_s: world.sim_time_s,
            mission: mission.map(|m| m.desc.id.clone()),
            training: mission.is_some_and(|m| m.desc.kind == MissionKind::Training),
            outcome: mission.map_or(MissionOutcome::Active, |m| m.latest.outcome),
            hint: mission.map_or(String::new(), |m| m.latest.message.clone()),
            flies: me.is_manned() && !me.state.gear.crashed,
            airborne: !me.state.gear.weight_on_wheels,
            missiles,
            fuel: me.state.fuel_kg / me.airframe.spec.mass.max_internal_fuel_kg.max(1.0),
            bandits,
            alive: others()
                .filter(|a| a.is_alive())
                .map(|a| (a.id, a.friendly))
                .collect(),
            dead: others().filter(|a| !a.is_alive()).map(|a| a.id).collect(),
            kills: world.player_kills,
            targets_down: (world.ground_targets.iter())
                .filter(|t| t.destroyed())
                .count(),
            ships_down: (world.ships.iter())
                .filter(|s| s.kind == ShipKind::Warship && s.is_sinking())
                .count(),
            wingman: others().any(|a| is_wingman(&a.callsign) && a.friendly && a.is_alive()),
            online,
            jet,
        }
    }
}

fn is_wingman(callsign: &str) -> bool {
    callsign.eq_ignore_ascii_case("VIPER 2")
}

/// A voice quieter than this is not heard, and has no subtitle.
pub const HEARD: f32 = 0.05;

/// Watches one flight after the other.
#[derive(Debug)]
pub struct Watch {
    /// How loud the voice on the air is, as the radios of the jet stand.
    pub loud: f32,
    last: Option<Facts>,
    /// When each enemy was announced.
    announced_s: HashMap<u32, f64>,
    called_missiles: HashSet<u64>,
    /// The hint on the screen, since when, and whether it was dealt with.
    hint: (String, f64, bool),
}

impl Default for Watch {
    fn default() -> Self {
        Self {
            loud: 1.0,
            last: None,
            announced_s: HashMap::new(),
            called_missiles: HashSet::new(),
            hint: (String::new(), 0.0, false),
        }
    }
}

impl Watch {
    /// Looks at the flight and asks `radio` for what there is to say. `hints`
    /// says whether the player wants hints at all.
    pub fn look(
        &mut self,
        world: &CombatWorld,
        mission: Option<&MissionRuntime>,
        (online, jet): (bool, JetSays),
        new_jet: bool,
        hints: bool,
        radio: &mut Radio,
    ) {
        self.see(
            Facts::of(world, mission, online, jet),
            new_jet,
            hints,
            radio,
        );
    }

    /// Forgets the flight.
    pub fn restart(&mut self) {
        *self = Self::default();
    }

    fn see(&mut self, now: Facts, new_jet: bool, hints: bool, radio: &mut Radio) {
        let another = self.last.as_ref().is_some_and(|l| {
            l.mission != now.mission || now.time_s < l.time_s - NEW_FLIGHT_S || new_jet
        });
        if another {
            self.restart();
            radio.restart();
        }
        let Some(last) = self.last.replace(now.clone()) else {
            return;
        };
        let voice = if now.wingman && !now.training {
            Voice::Wingman
        } else {
            Voice::Control
        };
        if now.training {
            if hints {
                self.teach(&now, radio);
            }
        } else if now.flies {
            self.warn(&now, voice, radio);
            Self::report(&last, &now, voice, radio);
        }
        if now.flies && now.jet.speaks {
            Self::speak(&last.jet, &now.jet, radio);
        }
        if now.flies && now.airborne && now.fuel < LOW_FUEL && last.fuel >= LOW_FUEL {
            radio.call(Call::Topic(Topic::FuelLow), Voice::Control);
        }
        if now.outcome != last.outcome {
            let topic = match now.outcome {
                MissionOutcome::Active => None,
                MissionOutcome::Won if now.training => Some(Topic::LessonWon),
                MissionOutcome::Won => Some(Topic::Won),
                // The instructor reads out what went wrong.
                MissionOutcome::Lost if now.training => None,
                MissionOutcome::Lost if now.flies => Some(Topic::Lost),
                MissionOutcome::Lost => Some(Topic::LostContact),
            };
            if let Some(t) = topic {
                radio.call(Call::Topic(t), Voice::Control);
            }
        }
    }

    /// What the jet says by itself: a danger when it comes, the ground for as
    /// long as it is near, and a caution for anything else that breaks.
    fn speak(last: &JetSays, now: &JetSays, radio: &mut Radio) {
        let mut new = false;
        for &t in &now.dangers {
            let came = !last.dangers.contains(&t);
            new |= came;
            if came || t == Topic::PullUp {
                radio.call(Call::Topic(t), Voice::Jet);
            }
        }
        if !new && now.faults & !last.faults != 0 {
            radio.call(Call::Topic(Topic::Caution), Voice::Jet);
        }
    }

    /// Reads the hint out once it has stayed for a moment.
    fn teach(&mut self, now: &Facts, radio: &mut Radio) {
        let lesson = |text: &str| {
            let id = now.mission.as_deref()?;
            radio.book().lesson(id, text)
        };
        // Some hints carry numbers that change all the time.
        if lesson(&self.hint.0) != lesson(&now.hint) {
            self.hint = (now.hint.clone(), now.time_s, false);
        }
        let over = now.outcome != MissionOutcome::Active;
        if !self.hint.2 && (over || now.time_s - self.hint.1 >= HINT_STAYS_S) {
            self.hint.2 = true;
            if let Some(call) = lesson(&self.hint.0) {
                radio.call(call, Voice::Control);
            }
        }
    }

    /// Dangers, and enemies that come near.
    fn warn(&mut self, now: &Facts, voice: Voice, radio: &mut Radio) {
        for &(id, by_radar) in &now.missiles {
            // Nobody gives other people's flares and ambushes away.
            if (by_radar || !now.online) && self.called_missiles.insert(id) {
                let topic = if by_radar {
                    Topic::MissileRadar
                } else {
                    Topic::MissileHeat
                };
                radio.call(Call::Topic(topic), voice);
            }
        }
        if !now.airborne || now.online {
            return;
        }
        if now.bandits.iter().any(|b| {
            let behind = b.bearing_rad.cos() < -0.77;
            b.distance_m < SIX_M && behind && b.aims
        }) {
            radio.call(Call::Topic(Topic::CheckSix), voice);
        }
        let news = (now.bandits.iter())
            .filter(|b| b.distance_m < BANDIT_M)
            .filter(|b| {
                let said = self.announced_s.get(&b.id);
                said.is_none_or(|s| now.time_s - s > BANDIT_AGAIN_S)
            })
            .min_by(|a, b| a.distance_m.total_cmp(&b.distance_m));
        if let Some(b) = news {
            radio.call(place(b), voice);
            // Those that fly beside it need no call of their own.
            for b in now.bandits.iter().filter(|b| b.distance_m < BANDIT_M) {
                self.announced_s.insert(b.id, now.time_s);
            }
        }
    }

    /// What has just been destroyed, and by whom.
    fn report(last: &Facts, now: &Facts, voice: Voice, radio: &mut Radio) {
        let gone = |friend: bool| {
            (last.alive.iter())
                .filter(|&(id, f)| *f == friend && now.dead.contains(id))
                .count()
        };
        let mut say = |t, v| radio.call(Call::Topic(t), v);
        if now.kills > last.kills {
            say(Topic::Kill, voice);
        } else if gone(false) > 0 && now.mission.is_some() {
            say(Topic::FriendKill, voice);
        }
        if gone(true) > 0 && now.mission.is_some() {
            say(Topic::FriendDown, Voice::Control);
        }
        if now.targets_down > last.targets_down {
            say(Topic::TargetDown, voice);
        }
        if now.ships_down > last.ships_down {
            say(Topic::ShipDown, voice);
        }
    }
}

/// Where an enemy is, by the clock.
fn place(b: &Bandit) -> Call {
    let hour = (b.bearing_rad / (std::f64::consts::TAU / 12.0)).round() as u8 % 12;
    let height = if b.elevation_rad > HIGH_RAD {
        Height::High
    } else if b.elevation_rad < -HIGH_RAD {
        Height::Low
    } else {
        Height::Level
    };
    Call::Bandit(if hour == 0 { 12 } else { hour }, height)
}

/// The subtitle of the call on the air. What the instructor says is on the
/// objective card already.
pub fn subtitle(radio: &Radio, training: bool) -> Option<String> {
    let on = radio.on_air()?;
    if matches!(on.call, Call::Lesson(_)) {
        return None;
    }
    let who = match on.voice {
        Voice::Wingman => "Viper 2",
        Voice::Jet => "Jet",
        Voice::Control if training => "Instructor",
        Voice::Control => "Control",
    };
    Some(format!("{who}: {}", on.words))
}

#[cfg(test)]
mod tests {
    use super::*;
    use sortie_audio::radio::{Cue, RadioBook};
    use std::f64::consts::{PI, TAU};
    use std::path::{Path, PathBuf};
    use std::sync::Arc;

    fn data() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data")
    }

    struct Set {
        watch: Watch,
        radio: Radio,
    }

    impl Set {
        fn new() -> Self {
            let book = RadioBook::load(&data().join("radio")).expect("lines");
            Self {
                watch: Watch::default(),
                radio: Radio::new(Arc::new(book)),
            }
        }

        /// Shows one moment for `seconds`, and gives the calls heard.
        fn fly(&mut self, facts: &mut Facts, seconds: f64) -> Vec<(Call, Voice)> {
            let mut heard = Vec::new();
            for _ in 0..(seconds / 0.1) as usize {
                facts.time_s += 0.1;
                self.watch.see(facts.clone(), false, true, &mut self.radio);
                if let Some(Cue::Say(_)) = self.radio.step(0.1, false) {
                    let on = self.radio.on_air().expect("on air");
                    heard.push((on.call, on.voice));
                }
            }
            heard
        }
    }

    fn fight() -> Facts {
        Facts {
            mission: Some("07_pair".to_owned()),
            flies: true,
            airborne: true,
            fuel: 0.6,
            wingman: true,
            ..Facts::default()
        }
    }

    fn bandit(id: u32, distance_m: f64, bearing_rad: f64) -> Bandit {
        Bandit {
            id,
            distance_m,
            bearing_rad,
            elevation_rad: 0.0,
            aims: false,
        }
    }

    #[test]
    fn a_missile_is_called_once_by_the_wingman_if_there_is_one() {
        let mut set = Set::new();
        let mut f = fight();
        assert_eq!(set.fly(&mut f, 1.0), []);
        f.missiles = vec![(7, false)];
        let heat = Call::Topic(Topic::MissileHeat);
        assert_eq!(set.fly(&mut f, 9.0), [(heat, Voice::Wingman)]);
        f.wingman = false;
        f.missiles = vec![(8, true)];
        let radar = Call::Topic(Topic::MissileRadar);
        assert_eq!(set.fly(&mut f, 9.0), [(radar, Voice::Control)]);
    }

    #[test]
    fn bandits_are_placed_on_the_clock_and_a_pair_is_called_once() {
        let mut set = Set::new();
        let mut f = fight();
        f.bandits = vec![bandit(2, 30_000.0, 0.0)];
        assert_eq!(set.fly(&mut f, 2.0), [], "too far");
        f.bandits = vec![
            bandit(2, 11_000.0, TAU * 2.0 / 12.0),
            bandit(3, 11_500.0, 1.0),
        ];
        assert_eq!(
            set.fly(&mut f, 30.0),
            [(Call::Bandit(2, Height::Level), Voice::Wingman)]
        );
        for (bearing, hour) in [(0.0, 12), (TAU - 0.1, 12), (PI, 6), (TAU * 0.75, 9)] {
            assert_eq!(
                place(&bandit(1, 1.0, bearing)),
                Call::Bandit(hour, Height::Level)
            );
        }
        let high = Bandit {
            elevation_rad: 0.3,
            ..bandit(1, 1.0, 0.0)
        };
        assert_eq!(place(&high), Call::Bandit(12, Height::High));
    }

    #[test]
    fn only_an_enemy_behind_who_aims_is_a_danger() {
        let six = Call::Topic(Topic::CheckSix);
        let heard = |aims, bearing| {
            let mut set = Set::new();
            let mut f = fight();
            f.bandits = vec![Bandit {
                aims,
                ..bandit(2, 1_500.0, bearing)
            }];
            set.fly(&mut f, 6.0).iter().any(|c| c.0 == six)
        };
        assert!(heard(true, PI));
        assert!(!heard(false, PI));
        assert!(!heard(true, 0.0));
    }

    #[test]
    fn online_nothing_is_said_that_the_other_player_would_hide() {
        let mut set = Set::new();
        let mut f = Facts {
            mission: None,
            wingman: false,
            online: true,
            ..fight()
        };
        set.fly(&mut f, 0.5);
        f.missiles = vec![(1, false)];
        f.bandits = vec![Bandit {
            aims: true,
            ..bandit(2, 1_500.0, PI)
        }];
        assert_eq!(set.fly(&mut f, 6.0), []);
        f.missiles = vec![(3, true)];
        let radar = Call::Topic(Topic::MissileRadar);
        assert_eq!(set.fly(&mut f, 6.0), [(radar, Voice::Control)]);
    }

    #[test]
    fn kills_losses_fuel_and_the_end_are_reported() {
        let mut set = Set::new();
        let mut f = fight();
        f.alive = HashMap::from([(2, false), (3, false), (4, true)]);
        assert_eq!(set.fly(&mut f, 1.0), []);
        f.kills = 1;
        f.alive.remove(&2);
        f.dead.insert(2);
        assert_eq!(set.fly(&mut f, 4.0)[0].0, Call::Topic(Topic::Kill));
        f.alive.remove(&3);
        f.dead.insert(3);
        assert_eq!(set.fly(&mut f, 4.0)[0].0, Call::Topic(Topic::FriendKill));
        f.alive.remove(&4);
        f.dead.insert(4);
        assert_eq!(set.fly(&mut f, 4.0)[0].0, Call::Topic(Topic::FriendDown));
        f.fuel = 0.19;
        assert_eq!(set.fly(&mut f, 6.0)[0].0, Call::Topic(Topic::FuelLow));
        f.outcome = MissionOutcome::Won;
        let won = (Call::Topic(Topic::Won), Voice::Control);
        assert_eq!(set.fly(&mut f, 20.0), [won]);
    }

    #[test]
    fn a_lost_jet_is_reported_and_a_new_flight_starts_afresh() {
        let mut set = Set::new();
        let mut f = fight();
        set.fly(&mut f, 1.0);
        (f.flies, f.outcome) = (false, MissionOutcome::Lost);
        let lost = Call::Topic(Topic::LostContact);
        assert_eq!(set.fly(&mut f, 1.0)[0].0, lost);
        let mut again = fight();
        assert_eq!(set.fly(&mut again, 1.0), []);
        assert!(set.radio.on_air().is_none());
    }

    #[test]
    fn the_instructor_reads_hints_and_nobody_else_speaks() {
        let mut set = Set::new();
        let mut f = Facts {
            mission: Some("05_defence".to_owned()),
            training: true,
            hint: "Watch the RWR and the sky.".to_owned(),
            ..fight()
        };
        let heard = set.fly(&mut f, 12.0);
        assert!(
            matches!(heard[..], [(Call::Lesson(_), Voice::Control)]),
            "{heard:?}"
        );
        f.missiles = vec![(1, false)];
        f.hint = "X drops a flare: three or four.".to_owned();
        let heard = set.fly(&mut f, 12.0);
        assert!(
            matches!(heard[..], [(Call::Lesson(_), Voice::Control)]),
            "{heard:?}"
        );
        f.outcome = MissionOutcome::Won;
        f.hint = "2 missiles beaten, 9 flares left.".to_owned();
        let won = (Call::Topic(Topic::LessonWon), Voice::Control);
        assert_eq!(set.fly(&mut f, 6.0), [won]);
    }

    /// Every hint of a training flight is a sentence that ends with a full
    /// stop, and nothing else in its script is. The closing words of a flight
    /// that was won are left out: they are full of numbers.
    fn hints(script: &str) -> Vec<String> {
        let mut found = Vec::new();
        let mut skip = 0;
        for line in script.lines().filter(|l| !l.trim().starts_with("--")) {
            for text in line.split('"').skip(1).step_by(2) {
                if text == "won" {
                    skip = 3;
                }
                if skip > 0 {
                    skip -= 1;
                } else if text.ends_with('.') {
                    found.push(text.to_owned());
                }
            }
        }
        found
    }

    #[test]
    fn every_hint_of_a_training_flight_has_a_line_and_every_line_a_hint() {
        let set = Set::new();
        let book = set.radio.book();
        let mut used = HashSet::new();
        let mut flights = 0;
        for m in sortie_script::discover_missions(&data()).expect("missions") {
            if m.desc.kind != MissionKind::Training {
                continue;
            }
            flights += 1;
            let script = std::fs::read_to_string(m.dir.join(&m.desc.script_file)).expect("script");
            for hint in hints(&script) {
                let Some(call) = book.lesson(&m.desc.id, &hint) else {
                    panic!("{}: nobody says \"{hint}\"", m.desc.id);
                };
                used.insert(call);
            }
        }
        assert_eq!(flights, 15);
        for (i, l) in book.lessons().iter().enumerate() {
            assert!(used.contains(&Call::Lesson(i)), "never shown: {l:?}");
        }
    }

    #[test]
    fn the_jet_speaks_of_its_own_troubles_while_its_voice_is_on() {
        let mut set = Set::new();
        let mut f = fight();
        f.jet.speaks = true;
        assert_eq!(set.fly(&mut f, 1.0), []);
        let said = |t| (Call::Topic(t), Voice::Jet);
        // A danger once, a part that breaks once.
        f.jet.dangers = vec![Topic::FireLeft];
        f.jet.faults = 1;
        assert_eq!(set.fly(&mut f, 9.0), [said(Topic::FireLeft)]);
        f.jet.faults = 0b11;
        assert_eq!(set.fly(&mut f, 9.0), [said(Topic::Caution)]);
        // The ground for as long as it is near.
        f.jet.dangers = vec![Topic::PullUp];
        assert!(set.fly(&mut f, 9.0).len() >= 3);
        (f.jet.speaks, f.jet.dangers) = (false, Vec::new());
        set.fly(&mut f, 1.0);
        f.jet.dangers = vec![Topic::Altitude];
        assert_eq!(set.fly(&mut f, 9.0), []);
    }
}
