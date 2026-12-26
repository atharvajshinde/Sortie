//! Spoken radio calls: what is said, who may speak when, and the sound files.
//!
//! One voice speaks at a time. Urgent calls cut lesser ones off, the others
//! wait for their turn and lapse when they come too late, and nothing is said
//! twice within some seconds. The files are made offline from
//! `data/radio/lines.ron` by `scripts/radio_voices.py`.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde::Deserialize;

use crate::synth::SoundBuffer;

/// Silence between two calls, seconds.
const PAUSE_S: f64 = 0.35;

/// Why the radio stays silent.
#[derive(Debug, thiserror::Error)]
pub enum RadioError {
    #[error("cannot read `{0}`: {1}")]
    Io(PathBuf, std::io::Error),
    #[error("cannot understand `{0}`: {1}")]
    Parse(PathBuf, String),
}

/// Who speaks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Voice {
    /// The controller on the ground, who is also the instructor.
    Control,
    /// The player's wingman.
    Wingman,
    /// The jet itself, in the helmet and not on the radio.
    Jet,
}

impl Voice {
    pub const ALL: [Self; 3] = [Self::Control, Self::Wingman, Self::Jet];

    /// Folder of its files.
    pub fn folder(self) -> &'static str {
        match self {
            Self::Control => "control",
            Self::Wingman => "wingman",
            Self::Jet => "jet",
        }
    }
}

/// Calls whose words are in `lines.ron`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Deserialize)]
pub enum Topic {
    /// A heat seeker follows the player.
    MissileHeat,
    /// A missile with its radar on follows the player.
    MissileRadar,
    /// An enemy sits behind the player.
    CheckSix,
    FriendDown,
    FuelLow,
    /// The player shot somebody down.
    Kill,
    /// A friend did.
    FriendKill,
    /// A target on the ground is destroyed.
    TargetDown,
    ShipDown,
    Won,
    /// Lost, and the player still flies.
    Lost,
    /// Lost together with the player's jet.
    LostContact,
    /// A training flight is won.
    LessonWon,
    /// The ground is near and the jet pulls up, or ought to.
    PullUp,
    /// Lower than the height that the pilot has set.
    Altitude,
    /// The engine burns; of a twin the left or the right one.
    Fire,
    FireLeft,
    FireRight,
    /// Something is wrong that cannot wait.
    Warning,
    /// Something else is.
    Caution,
    /// Fuel for the way home and no more.
    Bingo,
    FlaresLow,
    FlaresOut,
}

impl Topic {
    pub const ALL: [Self; 23] = [
        Self::MissileHeat,
        Self::MissileRadar,
        Self::CheckSix,
        Self::FriendDown,
        Self::FuelLow,
        Self::Kill,
        Self::FriendKill,
        Self::TargetDown,
        Self::ShipDown,
        Self::Won,
        Self::Lost,
        Self::LostContact,
        Self::LessonWon,
        Self::PullUp,
        Self::Altitude,
        Self::Fire,
        Self::FireLeft,
        Self::FireRight,
        Self::Warning,
        Self::Caution,
        Self::Bingo,
        Self::FlaresLow,
        Self::FlaresOut,
    ];

    /// Who may say it.
    fn said_by(self, voice: Voice) -> bool {
        match voice {
            Voice::Control => !self.only_jet(),
            Voice::Wingman => !self.only_jet() && !self.only_control(),
            Voice::Jet => self.only_jet(),
        }
    }

    fn only_jet(self) -> bool {
        matches!(
            self,
            Self::PullUp
                | Self::Altitude
                | Self::Fire
                | Self::FireLeft
                | Self::FireRight
                | Self::Warning
                | Self::Caution
                | Self::Bingo
                | Self::FlaresLow
                | Self::FlaresOut
        )
    }

    /// Only the controller says these.
    fn only_control(self) -> bool {
        matches!(
            self,
            Self::Won | Self::Lost | Self::LostContact | Self::LessonWon
        )
    }
}

/// Height of an enemy as seen from the player's jet.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Height {
    High,
    Level,
    Low,
}

/// Something to say.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Call {
    Topic(Topic),
    /// An enemy at this hour of the clock, 1 to 12, where 12 is ahead.
    Bandit(u8, Height),
    /// A line of the instructor, by its place in the list.
    Lesson(usize),
}

/// How much a call matters, the least first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Rank {
    /// Ends the flight: said once all else is said, however late.
    Closing,
    Lesson,
    News,
    Result,
    Warning,
    /// Cuts off everything below it, as does the next one.
    Urgent,
    Ground,
}

impl Call {
    fn rank(self) -> Rank {
        match self {
            Self::Lesson(_) => Rank::Lesson,
            Self::Bandit(..) => Rank::News,
            Self::Topic(t) => match t {
                Topic::PullUp => Rank::Ground,
                Topic::MissileHeat
                | Topic::MissileRadar
                | Topic::CheckSix
                | Topic::Fire
                | Topic::FireLeft
                | Topic::FireRight
                | Topic::Warning
                | Topic::Altitude => Rank::Urgent,
                Topic::FriendDown
                | Topic::FuelLow
                | Topic::Caution
                | Topic::Bingo
                | Topic::FlaresLow
                | Topic::FlaresOut => Rank::Warning,
                Topic::Kill | Topic::FriendKill | Topic::TargetDown | Topic::ShipDown => {
                    Rank::Result
                }
                Topic::Won | Topic::Lost | Topic::LostContact | Topic::LessonWon => Rank::Closing,
            },
        }
    }

    /// Seconds before it may be said again.
    fn again_after_s(self) -> f64 {
        match self {
            Self::Lesson(_) => 30.0,
            Self::Bandit(..) => 8.0,
            Self::Topic(t) => match t {
                Topic::MissileHeat | Topic::MissileRadar => 6.0,
                Topic::CheckSix => 15.0,
                Topic::PullUp => 1.8,
                Topic::FuelLow | Topic::Bingo => 120.0,
                Topic::Kill | Topic::FriendKill | Topic::TargetDown => 3.0,
                _ => 10.0,
            },
        }
    }

    /// Seconds that it may wait for its turn before it is old news.
    fn lapses_after_s(self) -> f64 {
        match self.rank() {
            Rank::Closing | Rank::Lesson => f64::INFINITY,
            Rank::Ground => 0.5,
            Rank::News | Rank::Urgent => 2.5,
            Rank::Result => 5.0,
            Rank::Warning => 15.0,
        }
    }

    /// Calls of one kind count as the same one, wherever the enemy is.
    fn kind(self) -> Self {
        match self {
            Self::Bandit(..) => Self::Bandit(12, Height::Level),
            other => other,
        }
    }
}

/// A line of the instructor.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Lesson {
    /// Id of the training flight.
    pub mission: String,
    /// Beginning of the message on the screen.
    pub shown: String,
    pub said: String,
}

#[derive(Debug, Clone, Deserialize)]
struct Lines {
    calls: BTreeMap<Topic, Vec<String>>,
    lessons: Vec<Lesson>,
}

/// All lines, and the folder of their sound files.
#[derive(Debug, Clone)]
pub struct RadioBook {
    dir: PathBuf,
    lines: Lines,
}

impl RadioBook {
    /// Reads `lines.ron` in `dir`.
    pub fn load(dir: &Path) -> Result<Self, RadioError> {
        let path = dir.join("lines.ron");
        let text = std::fs::read_to_string(&path).map_err(|e| RadioError::Io(path.clone(), e))?;
        let lines = ron::from_str(&text).map_err(|e| RadioError::Parse(path, e.to_string()))?;
        Ok(Self {
            dir: dir.to_owned(),
            lines,
        })
    }

    pub fn lessons(&self) -> &[Lesson] {
        &self.lines.lessons
    }

    /// The instructor's line for a message of a training flight.
    pub fn lesson(&self, mission: &str, message: &str) -> Option<Call> {
        self.lessons()
            .iter()
            .position(|l| l.mission == mission && message.starts_with(&l.shown))
            .map(Call::Lesson)
    }

    /// The words of a call; `turn` picks one of several wordings.
    pub fn words(&self, call: Call, turn: usize) -> Option<String> {
        match call {
            Call::Topic(t) => {
                let ways = self.lines.calls.get(&t).filter(|w| !w.is_empty())?;
                Some(ways[turn % ways.len()].clone())
            }
            Call::Bandit(hour, height) => Some(bandit_words(hour, height)),
            Call::Lesson(i) => self.lessons().get(i).map(|l| l.said.clone()),
        }
    }

    /// Every line with its voice: what the sound files have to cover.
    pub fn all(&self) -> Vec<(Voice, String)> {
        let mut all = Vec::new();
        for (topic, ways) in &self.lines.calls {
            for voice in Voice::ALL {
                if topic.said_by(voice) {
                    all.extend(ways.iter().map(|w| (voice, w.clone())));
                }
            }
        }
        for voice in [Voice::Control, Voice::Wingman] {
            for hour in 1..=12 {
                for height in [Height::High, Height::Level, Height::Low] {
                    all.push((voice, bandit_words(hour, height)));
                }
            }
        }
        all.extend(
            self.lessons()
                .iter()
                .map(|l| (Voice::Control, l.said.clone())),
        );
        all
    }

    /// The sound file of a line. Its name comes from the words, so a changed
    /// line can never play the old recording.
    pub fn file(&self, voice: Voice, words: &str) -> PathBuf {
        // FNV-1a.
        let hash = words.bytes().fold(0xcbf2_9ce4_8422_2325_u64, |h, b| {
            (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
        });
        self.dir
            .join(voice.folder())
            .join(format!("{hash:016x}.mp3"))
    }

    /// Reads and decodes one line; nothing if its file is missing or broken.
    pub fn sound(&self, voice: Voice, words: &str) -> Option<SoundBuffer> {
        let path = self.file(voice, words);
        let bytes = match std::fs::read(&path) {
            Ok(b) => b,
            Err(e) => {
                tracing::warn!("no sound for \"{words}\": {}: {e}", path.display());
                return None;
            }
        };
        let mut reader = nanomp3::SliceReader::<f32>::new(&bytes);
        if reader.channels() != Some(nanomp3::Channels::Mono) {
            tracing::warn!("{} is not a mono MP3", path.display());
            return None;
        }
        let sample_rate = reader.sample_rate();
        let mut samples = Vec::new();
        while let Ok(Some(more)) = reader.read_frame() {
            samples.extend_from_slice(more);
        }
        (!samples.is_empty()).then(|| SoundBuffer {
            sample_rate,
            samples: Arc::from(samples),
            looping: false,
        })
    }
}

fn bandit_words(hour: u8, height: Height) -> String {
    const HOURS: [&str; 12] = [
        "twelve", "one", "two", "three", "four", "five", "six", "seven", "eight", "nine", "ten",
        "eleven",
    ];
    let hour = HOURS[usize::from(hour) % 12];
    let height = match height {
        Height::High => " high",
        Height::Level => "",
        Height::Low => " low",
    };
    format!("Bandit, {hour} o'clock{height}.")
}

/// What the speaker shall do now.
#[derive(Debug, Clone)]
pub enum Cue {
    /// Say this, and stop whatever is being said.
    Say(SoundBuffer),
    /// Stop in the middle of the word.
    Stop,
}

/// A call on the air, for the subtitle.
#[derive(Debug, Clone, PartialEq)]
pub struct OnAir {
    pub call: Call,
    pub voice: Voice,
    pub words: String,
    until_s: f64,
}

/// Decides which call is on the air.
#[derive(Debug, Clone)]
pub struct Radio {
    book: Arc<RadioBook>,
    now_s: f64,
    on_air: Option<OnAir>,
    waiting: Vec<(Call, Voice, f64)>,
    said_s: HashMap<Call, f64>,
    turns: HashMap<Call, usize>,
    /// The voice has to be stopped.
    cut: bool,
}

impl Radio {
    pub fn new(book: Arc<RadioBook>) -> Self {
        Self {
            book,
            now_s: 0.0,
            on_air: None,
            waiting: Vec::new(),
            said_s: HashMap::new(),
            turns: HashMap::new(),
            cut: false,
        }
    }

    pub fn book(&self) -> &RadioBook {
        &self.book
    }

    /// Forgets everything and falls silent, for a new flight.
    pub fn restart(&mut self) {
        let cut = self.on_air.is_some() || self.cut;
        *self = Self {
            cut,
            ..Self::new(Arc::clone(&self.book))
        };
    }

    /// Asks for a call.
    pub fn call(&mut self, call: Call, voice: Voice) {
        let kind = call.kind();
        let too_soon = self
            .said_s
            .get(&kind)
            .is_some_and(|s| self.now_s - s < call.again_after_s());
        if too_soon || self.waiting.iter().any(|w| w.0.kind() == kind) {
            return;
        }
        let ends = matches!(call, Call::Topic(Topic::Lost | Topic::LostContact));
        if ends {
            self.waiting.clear();
        }
        // What was to be done before is out of date.
        self.waiting
            .retain(|w| w.0.rank() != Rank::Lesson || call.rank() != Rank::Lesson);
        let cuts = self.on_air.as_ref().is_some_and(|a| {
            let on = a.call.rank();
            ends || (call.rank() >= Rank::Urgent && on < call.rank())
                || (call.rank() == Rank::Lesson && on == Rank::Lesson)
                || (call.rank() == Rank::Closing && on == Rank::Lesson)
        });
        if cuts {
            self.on_air = None;
            self.cut = true;
        }
        self.waiting.push((call, voice, self.now_s));
    }

    /// Moves on by `dt_s`. While `held`, nobody begins to speak.
    pub fn step(&mut self, dt_s: f64, held: bool) -> Option<Cue> {
        self.now_s += dt_s;
        let now_s = self.now_s;
        self.waiting
            .retain(|(call, _, since)| now_s - since <= call.lapses_after_s());
        if self.on_air.as_ref().is_some_and(|a| now_s >= a.until_s) {
            self.on_air = None;
        }
        if self.on_air.is_none() && !held {
            // The most important first, and among those the oldest.
            while let Some(i) = (0..self.waiting.len())
                .rev()
                .max_by_key(|&i| self.waiting[i].0.rank())
            {
                let (call, voice, _) = self.waiting.remove(i);
                if let Some(sound) = self.begin(call, voice) {
                    self.cut = false;
                    return Some(Cue::Say(sound));
                }
            }
        }
        std::mem::take(&mut self.cut).then_some(Cue::Stop)
    }

    fn begin(&mut self, call: Call, voice: Voice) -> Option<SoundBuffer> {
        let turn = self.turns.entry(call).or_default();
        let words = self.book.words(call, *turn)?;
        *turn += 1;
        let sound = self.book.sound(voice, &words)?;
        self.said_s.insert(call.kind(), self.now_s);
        self.on_air = Some(OnAir {
            call,
            voice,
            words,
            until_s: self.now_s + f64::from(sound.duration_s()) + PAUSE_S,
        });
        Some(sound)
    }

    /// What is being said now.
    pub fn on_air(&self) -> Option<&OnAir> {
        self.on_air.as_ref()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    const DT: f64 = 0.05;

    fn radio() -> Radio {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/radio");
        Radio::new(Arc::new(RadioBook::load(&dir).expect("lines")))
    }

    fn topic(t: Topic) -> Call {
        Call::Topic(t)
    }

    /// What goes on the air within `seconds`, and when.
    fn listen(r: &mut Radio, seconds: f64) -> Vec<Call> {
        let mut heard = Vec::new();
        for _ in 0..(seconds / DT) as usize {
            if let Some(Cue::Say(_)) = r.step(DT, false) {
                heard.push(r.on_air().expect("on air").call);
            }
        }
        heard
    }

    #[test]
    fn every_line_has_its_sound_and_no_sound_is_left_over() {
        let r = radio();
        let book = r.book();
        for t in Topic::ALL {
            assert!(book.words(topic(t), 0).is_some(), "{t:?} has no words");
        }
        let mut files = BTreeSet::new();
        for (voice, words) in book.all() {
            let sound = book
                .sound(voice, &words)
                .unwrap_or_else(|| panic!("{voice:?} cannot say \"{words}\""));
            let s = sound.duration_s();
            assert!((0.5..12.0).contains(&s), "\"{words}\" takes {s} s");
            let peak = sound.samples.iter().fold(0.0_f32, |m, v| m.max(v.abs()));
            assert!((0.3..1.2).contains(&peak), "\"{words}\" peaks at {peak}");
            files.insert(book.file(voice, &words));
        }
        let mut bytes = 0;
        for voice in Voice::ALL {
            for f in std::fs::read_dir(book.dir.join(voice.folder())).expect("folder") {
                let f = f.expect("entry");
                assert!(files.contains(&f.path()), "nobody says {:?}", f.path());
                bytes += f.metadata().expect("size").len();
            }
        }
        assert!(bytes < 15_000_000, "{bytes} bytes");
    }

    #[test]
    fn an_urgent_call_cuts_a_lesser_one_off_and_not_another_urgent_one() {
        let mut r = radio();
        r.call(topic(Topic::FuelLow), Voice::Control);
        assert_eq!(listen(&mut r, 0.2), [topic(Topic::FuelLow)]);
        r.call(topic(Topic::MissileHeat), Voice::Wingman);
        assert_eq!(listen(&mut r, 0.05), [topic(Topic::MissileHeat)]);
        r.call(topic(Topic::CheckSix), Voice::Wingman);
        assert_eq!(listen(&mut r, 0.2), []);
        assert_eq!(listen(&mut r, 3.0), [topic(Topic::CheckSix)]);
    }

    #[test]
    fn lesser_calls_wait_their_turn_the_important_one_first() {
        let mut r = radio();
        r.call(topic(Topic::Kill), Voice::Control);
        assert_eq!(listen(&mut r, 0.1), [topic(Topic::Kill)]);
        r.call(topic(Topic::Won), Voice::Control);
        r.call(Call::Bandit(3, Height::Low), Voice::Control);
        r.call(topic(Topic::FuelLow), Voice::Control);
        // The bandit has moved on by the time the others have spoken.
        assert_eq!(
            listen(&mut r, 12.0),
            [topic(Topic::FuelLow), topic(Topic::Won)]
        );
    }

    #[test]
    fn the_same_call_is_not_repeated_at_once_and_changes_its_words() {
        let mut r = radio();
        let mut words = Vec::new();
        for _ in 0..(14.0 / DT) as usize {
            r.call(topic(Topic::MissileHeat), Voice::Control);
            if let Some(Cue::Say(_)) = r.step(DT, false) {
                words.push(r.on_air().expect("on air").words.clone());
            }
        }
        assert_eq!(words.len(), 3, "{words:?}");
        assert_ne!(words[0], words[1]);
        // Another hour of the clock is still the same kind of news.
        let mut r = radio();
        r.call(Call::Bandit(3, Height::Low), Voice::Control);
        assert_eq!(listen(&mut r, 4.0).len(), 1);
        r.call(Call::Bandit(4, Height::Low), Voice::Control);
        assert_eq!(listen(&mut r, 3.0), []);
    }

    #[test]
    fn a_new_instruction_replaces_the_old_one() {
        let mut r = radio();
        r.call(Call::Lesson(0), Voice::Control);
        assert_eq!(listen(&mut r, 0.5), [Call::Lesson(0)]);
        r.call(Call::Lesson(1), Voice::Control);
        assert_eq!(listen(&mut r, 20.0), [Call::Lesson(1)]);
        r.call(Call::Lesson(0), Voice::Control);
        assert_eq!(listen(&mut r, 5.0), [], "said 20 s ago");
    }

    #[test]
    fn a_lost_flight_silences_all_and_waits_for_the_dark_to_end() {
        let mut r = radio();
        r.call(topic(Topic::FuelLow), Voice::Control);
        assert_eq!(listen(&mut r, 0.2).len(), 1);
        r.call(topic(Topic::Kill), Voice::Control);
        r.call(topic(Topic::LostContact), Voice::Control);
        assert!(matches!(r.step(DT, true), Some(Cue::Stop)));
        for _ in 0..400 {
            assert!(r.step(DT, true).is_none());
        }
        assert_eq!(listen(&mut r, 6.0), [topic(Topic::LostContact)]);
    }

    #[test]
    fn a_new_flight_begins_in_silence() {
        let mut r = radio();
        r.call(topic(Topic::FuelLow), Voice::Control);
        assert_eq!(listen(&mut r, 0.2).len(), 1);
        r.restart();
        assert!(r.on_air().is_none());
        assert!(matches!(r.step(DT, false), Some(Cue::Stop)));
        assert!(r.step(DT, false).is_none());
        // And the same call may come again at once.
        r.call(topic(Topic::FuelLow), Voice::Control);
        assert_eq!(listen(&mut r, 0.2).len(), 1);
    }

    #[test]
    fn the_ground_silences_everybody_and_the_jet_says_only_its_own() {
        let mut r = radio();
        r.call(topic(Topic::MissileHeat), Voice::Wingman);
        assert_eq!(listen(&mut r, 0.2).len(), 1);
        r.call(topic(Topic::PullUp), Voice::Jet);
        assert_eq!(listen(&mut r, 0.05), [topic(Topic::PullUp)]);
        for t in Topic::ALL {
            let by: Vec<_> = Voice::ALL.into_iter().filter(|v| t.said_by(*v)).collect();
            assert_eq!(
                by.contains(&Voice::Jet),
                by.len() == 1 && t.only_jet(),
                "{t:?}"
            );
        }
    }
}
