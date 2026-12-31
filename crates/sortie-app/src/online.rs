//! Playing with others: finding a server, joining or hosting, and what is
//! told to the player while connected.

use std::net::{Ipv4Addr, SocketAddr};
use std::path::Path;
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::time::Instant;

use serde::{Deserialize, Serialize};
use sortie_core::sky_state::Weather;
use sortie_net::browse::{self, Browser, Found};
use sortie_net::client::{Client, News, Phase};
use sortie_net::fleet::Fleet;
use sortie_net::host::{HostOptions, Hosted, game_content};
use sortie_net::packet::Refusal;
use sortie_net::protocol::{
    DEFAULT_PORT, MapInfo, Mode, PROTOCOL_VERSION, RosterEntry, ServerInfo, Side, Start,
};
use sortie_net::random_u64;
use sortie_net::transport::Udp;
use sortie_render::ui_overlay::UiBanner;
use sortie_sim::wind::WindLevel;

/// Longest name of a player, letters. The server cuts longer ones.
pub const MAX_NAME: usize = 10;
/// Longest address that can be typed.
pub const MAX_ADDRESS: usize = 48;
/// Seconds a line of news stays on the screen.
const LINE_S: f64 = 8.0;
/// Most lines of news at a time.
const LINES: usize = 5;
/// Seconds to wait for the answer of a server at a typed address.
const ANSWER_S: f64 = 4.0;
/// Seconds to wait for the own server, which loads its map first.
const HOST_S: f64 = 60.0;

/// The game modes, for the settings file.
#[derive(Serialize, Deserialize)]
#[serde(remote = "Mode")]
enum ModeDef {
    FreeForAll,
    Teams,
    Duel,
}

/// Where players begin, for the settings file.
#[derive(Serialize, Deserialize)]
#[serde(remote = "Start")]
enum StartDef {
    Air,
    Runway,
}

/// What the player chose for online play.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct OnlineSettings {
    pub name: String,
    /// Last address typed.
    pub address: String,
    /// Folder name of the map to host.
    pub map: String,
    /// File name of the sky to host, without its ending.
    pub sky: String,
    pub weather: Weather,
    #[serde(with = "ModeDef")]
    pub mode: Mode,
    /// Where players begin. A map without an airfield has only the air.
    #[serde(with = "StartDef")]
    pub start: Start,
    pub bots: u8,
    /// Kills that end a round; 0 for no end.
    pub score: u16,
}

impl Default for OnlineSettings {
    fn default() -> Self {
        Self {
            name: "Pilot".to_owned(),
            address: String::new(),
            map: "sierra".to_owned(),
            sky: "noon".to_owned(),
            weather: Weather::default(),
            mode: Mode::FreeForAll,
            start: Start::Air,
            bots: 4,
            score: 10,
        }
    }
}

impl OnlineSettings {
    /// Skies offered for hosting: file name and label.
    pub const SKIES: [(&str, &str); 7] = [
        ("dawn", "Dawn"),
        ("morning", "Morning"),
        ("noon", "Noon"),
        ("golden_hour", "Golden hour"),
        ("dusk", "Dusk"),
        ("moonlight", "Moonlit night"),
        ("starlight", "Dark night"),
    ];
    /// Low clouds offered, from the best weather to the worst.
    pub fn weather_label(weather: Weather) -> &'static str {
        match weather {
            Weather::Clear => "Clear",
            Weather::Scattered => "Scattered clouds",
            Weather::Broken => "Broken clouds",
            Weather::Overcast => "Overcast",
            Weather::Storm => "Storm",
        }
    }
    /// Most AI pilots offered.
    pub const MAX_BOTS: u8 = 16;
    /// Kills to win that are offered.
    pub const SCORES: [u16; 6] = [0, 3, 5, 10, 20, 50];
}

/// What the menus show about online play.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct OnlineView {
    /// In a game, or on the way into one.
    pub active: bool,
    /// This machine runs the server.
    pub hosting: bool,
    pub servers: Vec<Found>,
    /// What is being waited for, or why the last game ended.
    pub message: String,
    pub roster: Vec<RosterEntry>,
    /// Own player number.
    pub me: u8,
    pub map: Option<MapInfo>,
    pub ping_ms: u16,
}

/// What the game must do after [`Lobby::poll`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    /// Load this map, then call [`Lobby::loaded`].
    Load(String),
    /// The game or the attempt to join is over; the message says why.
    Over,
}

enum Step {
    Idle,
    /// Waiting for the name service.
    Finding(Receiver<std::io::Result<SocketAddr>>),
    /// Waiting for a server to say which map it plays.
    Asking(Browser<Udp>, f64),
    Joined(Box<Client<Udp>>, Option<Hosted>),
}

/// The way into an online game and the game's connection.
pub struct Lobby {
    clock: Instant,
    browser: Option<Browser<Udp>>,
    step: Step,
    /// The map has been asked for.
    loading: bool,
    message: String,
    /// News on the screen and the seconds each line stays.
    lines: Vec<(String, f64)>,
    /// Rounds that struck since the last call of [`Lobby::take_hits`].
    hits: bool,
    kills: u32,
    /// Who won, during the pause between two rounds.
    round_over: Option<String>,
}

impl Default for Lobby {
    fn default() -> Self {
        Self {
            clock: Instant::now(),
            browser: None,
            step: Step::Idle,
            loading: false,
            message: String::new(),
            lines: Vec::new(),
            hits: false,
            kills: 0,
            round_over: None,
        }
    }
}

impl Drop for Lobby {
    fn drop(&mut self) {
        // The others are told at once and need not wait for a time-out.
        self.leave();
    }
}

fn socket() -> Option<Udp> {
    Udp::bind(SocketAddr::from((Ipv4Addr::UNSPECIFIED, 0)))
        .inspect_err(|e| tracing::warn!("no network socket: {e}"))
        .ok()
}

const NO_NETWORK: &str = "This computer has no network connection.";

impl Lobby {
    fn now_s(&self) -> f64 {
        self.clock.elapsed().as_secs_f64()
    }

    /// In a game, or on the way into one.
    pub fn active(&self) -> bool {
        !matches!(self.step, Step::Idle)
    }

    /// The connection, once there is one.
    pub fn client(&mut self) -> Option<&mut Client<Udp>> {
        match &mut self.step {
            Step::Joined(c, _) => Some(c),
            _ => None,
        }
    }

    /// Map and rules of the game.
    pub fn map(&self) -> Option<&MapInfo> {
        match &self.step {
            Step::Joined(c, _) => c.map(),
            _ => None,
        }
    }

    /// Looks for servers on the local network while `on`.
    pub fn browse(&mut self, on: bool) {
        if !on {
            self.browser = None;
            return;
        }
        if self.browser.is_none() {
            self.browser = socket().map(|s| Browser::new(s, browse::nearby()));
        }
        let now = self.now_s();
        if let Some(b) = &mut self.browser {
            b.poll(now);
        }
    }

    pub fn view(&self) -> OnlineView {
        let mut v = OnlineView {
            active: self.active(),
            servers: self
                .browser
                .as_ref()
                .map_or_else(Vec::new, |b| b.found().to_vec()),
            message: self.message.clone(),
            ..OnlineView::default()
        };
        if let Step::Joined(c, host) = &self.step {
            v.hosting = host.is_some();
            v.roster = c.roster().to_vec();
            v.me = c.player();
            v.map = c.map().cloned();
            v.ping_ms = (c.link().rtt_s * 1_000.0).round().min(9_999.0) as u16;
        }
        v
    }

    fn fail(&mut self, why: impl Into<String>) -> Option<Event> {
        self.leave();
        self.message = why.into();
        tracing::info!("online play ended: {}", self.message);
        Some(Event::Over)
    }

    /// Starts a server on this machine and joins it.
    pub fn host(&mut self, data: &Path, s: &OnlineSettings, wind: WindLevel) {
        self.leave();
        let map = MapInfo {
            theatre: s.map.clone(),
            sky: s.sky.clone(),
            weather: s.weather,
            mode: s.mode,
            score_limit: s.score,
            seed: random_u64(),
            wind,
            start: s.start,
        };
        let options = HostOptions {
            name: format!("{}'s game", s.name),
            map,
            port: DEFAULT_PORT,
            places: if s.mode == Mode::Duel { 2 } else { 12 },
            bots: if s.mode == Mode::Duel { 0 } else { s.bots },
        };
        match Hosted::start(data.to_owned(), options) {
            Ok(h) => {
                let own = SocketAddr::from((Ipv4Addr::LOCALHOST, DEFAULT_PORT));
                self.connect(data, own, &s.map, &s.name, Some(h));
                self.message = "Starting the server and loading its map.".to_owned();
            }
            Err(e) => self.message = format!("The server could not start: {e}"),
        }
    }

    /// Joins a server that plays on `theatre`.
    pub fn join(&mut self, data: &Path, to: SocketAddr, theatre: &str, name: &str) {
        self.leave();
        self.connect(data, to, theatre, name, None);
    }

    fn connect(
        &mut self,
        data: &Path,
        to: SocketAddr,
        theatre: &str,
        name: &str,
        host: Option<Hosted>,
    ) {
        // The name comes from the network and becomes part of a path.
        let plain = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_';
        let known = !theatre.is_empty()
            && theatre.chars().all(plain)
            && data.join("terrain").join(theatre).is_dir();
        if !known {
            self.message = format!("The server plays on a map you do not have: {theatre}.");
            return;
        }
        let content = match game_content(data, theatre) {
            Ok(c) => c,
            Err(e) => {
                self.message = format!("The map cannot be read: {e}");
                return;
            }
        };
        let Some(net) = socket() else {
            self.message = NO_NETWORK.to_owned();
            return;
        };
        let mut client = Client::join(net, to, name, content, self.now_s());
        if host.is_some() {
            client = client.with_patience(HOST_S);
        }
        self.message = "Waiting for the server.".to_owned();
        self.step = Step::Joined(Box::new(client), host);
    }

    /// Looks up a typed address and joins the server there.
    pub fn join_address(&mut self, text: &str) {
        self.leave();
        let text = text.trim().to_owned();
        if text.is_empty() {
            self.message = "Type the address of a server first.".to_owned();
            return;
        }
        let (tx, rx) = channel();
        let look = move || {
            // The game may have stopped waiting.
            let _ = tx.send(browse::resolve(&text));
        };
        match std::thread::Builder::new().spawn(look) {
            Ok(_) => {
                self.message = "Looking up the address.".to_owned();
                self.step = Step::Finding(rx);
            }
            Err(e) => self.message = format!("The address cannot be looked up: {e}"),
        }
    }

    /// Leaves the game or gives up joining, and stops the own server.
    pub fn leave(&mut self) {
        if let Step::Joined(c, _) = &mut self.step {
            c.leave();
        }
        self.step = Step::Idle;
        self.loading = false;
        self.message.clear();
        self.lines.clear();
        self.round_over = None;
        self.kills = 0;
        self.hits = false;
    }

    /// Takes in what has arrived. Call every frame.
    pub fn poll(&mut self, data: &Path, name: &str, dt_s: f64) -> Option<Event> {
        for l in &mut self.lines {
            l.1 -= dt_s;
        }
        self.lines.retain(|l| l.1 > 0.0);
        let now = self.now_s();
        match &mut self.step {
            Step::Idle => None,
            Step::Finding(rx) => match rx.try_recv() {
                Err(TryRecvError::Empty) => None,
                Ok(Ok(address)) => {
                    let Some(net) = socket() else {
                        return self.fail(NO_NETWORK);
                    };
                    self.message = "Waiting for the server.".to_owned();
                    self.step = Step::Asking(Browser::new(net, vec![address]), now + ANSWER_S);
                    None
                }
                Ok(Err(_)) | Err(TryRecvError::Disconnected) => {
                    self.fail("No computer was found at this address.")
                }
            },
            Step::Asking(browser, until) => {
                browser.poll(now);
                if let Some(f) = browser.found().first().cloned() {
                    if let Some(why) = cannot_join(&f.info) {
                        return self.fail(why);
                    }
                    self.connect(data, f.address, &f.info.theatre, name, None);
                    // Without a connection the message says what is missing.
                    if !matches!(self.step, Step::Joined(..)) {
                        let why = self.message.clone();
                        return self.fail(why);
                    }
                    None
                } else if now > *until {
                    self.fail("No server answered at this address.")
                } else {
                    None
                }
            }
            Step::Joined(client, host) => {
                if let Some(why) = host.as_ref().and_then(Hosted::failure) {
                    let why = format!("The server could not start: {why}");
                    return self.fail(why);
                }
                client.poll(now);
                match client.phase() {
                    Phase::Ended(reason) => {
                        let why = match reason {
                            Refusal::TimedOut if self.loading => "The server stopped answering.",
                            r => r.sentence(),
                        };
                        self.fail(why)
                    }
                    Phase::Loading(map) if !self.loading => {
                        self.loading = true;
                        Some(Event::Load(map.theatre.clone()))
                    }
                    _ => None,
                }
            }
        }
    }

    /// The map is loaded: asks for an aircraft in `world`, carrying
    /// `loadout` and painted in `livery`.
    pub fn loaded(
        &mut self,
        world: &mut sortie_sim::combat::CombatWorld,
        fleet: Fleet,
        loadout: u8,
        livery: &str,
    ) {
        let now = self.now_s();
        if let Some(c) = self.client() {
            c.carry(loadout);
            c.wear(livery);
            c.loaded(world, fleet, now);
        }
        self.message.clear();
    }

    /// Sends a line to everybody.
    pub fn say(&mut self, text: &str) {
        let text = text.trim();
        if !text.is_empty()
            && let Some(c) = self.client()
        {
            c.say(text);
        }
    }

    /// Turns what happened into lines on the screen.
    pub fn read_news(&mut self) {
        loop {
            let Some(news) = self.client().and_then(Client::next_news) else {
                return;
            };
            let line = match news {
                News::Spawned => continue,
                News::Hit(_) => {
                    self.hits = true;
                    continue;
                }
                News::Kill {
                    victim,
                    killer,
                    victim_is_me,
                    killer_is_me,
                } => {
                    self.kills += u32::from(killer_is_me && !victim_is_me);
                    kill_line(&victim, killer.as_deref(), victim_is_me, killer_is_me)
                }
                News::Chat(Some(from), text) => format!("{from}: {text}"),
                News::Chat(None, text) => text,
                News::RoundOver(winner) => {
                    let line = match winner {
                        Some(w) => format!("{w} won the round."),
                        None => "The round is over.".to_owned(),
                    };
                    self.round_over = Some(line);
                    continue;
                }
                News::Serviced => "Fuel, weapons and repairs are done.".to_owned(),
                News::RoundStart => {
                    self.round_over = None;
                    "A new round begins.".to_owned()
                }
            };
            self.lines.push((line, LINE_S));
            if self.lines.len() > LINES {
                self.lines.remove(0);
            }
        }
    }

    /// True once after rounds of the player's have struck.
    pub fn take_hits(&mut self) -> bool {
        std::mem::take(&mut self.hits)
    }

    /// Aircraft the player has shot down since the last call.
    pub fn take_kills(&mut self) -> u32 {
        std::mem::take(&mut self.kills)
    }

    /// The pause between two rounds, when the score board shows by itself.
    pub fn between_rounds(&self) -> bool {
        self.round_over.is_some()
    }

    /// The card at the top left: the standing, what goes on around the
    /// player's jet on the ground, then the news. `safe` says that nothing
    /// harms the jet yet.
    pub fn banner(&self, alive: bool, safe: bool) -> UiBanner {
        let mut lines: Vec<String> = self.lines.iter().map(|l| l.0.clone()).collect();
        let service = match &self.step {
            Step::Joined(c, _) if alive => c.service(),
            _ => None,
        };
        if let Some(line) = ground_line(service, safe && alive) {
            lines.insert(0, line);
        }
        let quiet_s = match &self.step {
            Step::Joined(c, _) => c.silent_s(),
            _ => 0.0,
        };
        let header = if let Some(over) = &self.round_over {
            over.clone()
        } else if quiet_s > 1.5 {
            lines.clear();
            "No answer from the server".to_owned()
        } else if alive {
            let v = self.view();
            standing(&v.roster, v.me, v.map.as_ref())
        } else {
            "You will get a new aircraft in a few seconds".to_owned()
        };
        UiBanner {
            header,
            lines,
            accent: self.round_over.is_some() || !alive || quiet_s > 1.5,
        }
    }
}

/// Why this program cannot play on that server, if it cannot.
pub fn cannot_join(info: &ServerInfo) -> Option<&'static str> {
    if info.version != PROTOCOL_VERSION {
        Some(Refusal::Version.sentence())
    } else if info.players >= info.places {
        Some(Refusal::Full.sentence())
    } else {
        None
    }
}

/// What the player should know about a jet that stands on the ground.
fn ground_line(service: Option<f64>, safe: bool) -> Option<String> {
    match service {
        Some(part) => {
            let percent = (part * 100.0).round();
            Some(format!(
                "Fuel, weapons and repairs: {percent}%. Keep the brakes on."
            ))
        }
        None => safe.then(|| "Nobody can harm you until you roll or shoot.".to_owned()),
    }
}

fn kill_line(victim: &str, killer: Option<&str>, me_lost: bool, me_won: bool) -> String {
    match killer {
        Some(k) if me_lost => format!("{k} shot you down."),
        Some(_) if me_won => format!("You shot down {victim}."),
        Some(k) => format!("{k} shot down {victim}."),
        None if me_lost => "You crashed.".to_owned(),
        None => format!("{victim} crashed."),
    }
}

/// Kills of blue and of red.
pub fn team_scores(roster: &[RosterEntry]) -> (u32, u32) {
    let sum = |side| {
        let of = roster.iter().filter(|e| e.side == side);
        of.map(|e| u32::from(e.kills)).sum()
    };
    (sum(Side::Blue), sum(Side::Red))
}

/// The score in one line.
fn standing(roster: &[RosterEntry], me: u8, map: Option<&MapInfo>) -> String {
    let limit = match map.map_or(0, |m| m.score_limit) {
        0 => String::new(),
        n => format!(", first to {n}"),
    };
    if map.is_some_and(|m| m.mode == Mode::Teams) {
        let (blue, red) = team_scores(roster);
        return format!("Blue {blue}, Red {red}{limit}");
    }
    let mine = roster.iter().find(|e| e.player == me);
    let best = roster
        .iter()
        .filter(|e| e.player != me)
        .max_by_key(|e| e.kills);
    let mine = mine.map_or(0, |e| e.kills);
    match best {
        Some(b) => format!("You {mine}, {} {}{limit}", b.name, b.kills),
        None => format!("You {mine}{limit}"),
    }
}

#[cfg(test)]
mod tests {
    use glam::DVec3;
    use sortie_sim::aircraft::{AircraftState, ControlInputs};
    use sortie_sim::combat::{CombatWorld, PlayerCombatCommands};
    use sortie_terrain::Terrain;

    use super::*;

    fn entry(player: u8, name: &str, side: Side, kills: u16) -> RosterEntry {
        RosterEntry {
            jet: 0,
            loadout: 0,
            livery: "standard".to_owned(),
            player,
            name: name.to_owned(),
            side,
            aircraft: 0,
            kills,
            deaths: 0,
            ping_ms: 0,
        }
    }

    #[test]
    fn the_score_reads_as_a_sentence() {
        let list = [
            entry(0, "Ann", Side::Blue, 3),
            entry(1, "Bo", Side::Red, 5),
            entry(16, "Viper", Side::Red, 1),
        ];
        let mut map = MapInfo {
            theatre: "sierra".to_owned(),
            sky: "noon".to_owned(),
            weather: Weather::default(),
            mode: Mode::FreeForAll,
            score_limit: 10,
            seed: 0,
            wind: WindLevel::Calm,
            start: Start::Air,
        };
        assert_eq!(standing(&list, 0, Some(&map)), "You 3, Bo 5, first to 10");
        map.mode = Mode::Teams;
        map.score_limit = 0;
        assert_eq!(standing(&list, 0, Some(&map)), "Blue 3, Red 6");
        assert_eq!(standing(&[], 0, None), "You 0");
    }

    #[test]
    fn a_jet_on_the_ground_is_told_what_goes_on() {
        assert_eq!(ground_line(None, false), None);
        assert!(ground_line(None, true).is_some_and(|l| l.contains("until you roll")));
        let work = ground_line(Some(0.4), true).expect("a line");
        assert!(work.contains("40%"), "{work}");
    }

    #[test]
    fn a_map_name_from_the_network_cannot_leave_the_data_folder() {
        let data = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let mut lobby = Lobby::default();
        let to = SocketAddr::from((Ipv4Addr::LOCALHOST, 9));
        for bad in ["../sky", "", "nowhere", "/etc"] {
            lobby.join(&data, to, bad, "Ann");
            assert!(!lobby.active(), "{bad}");
            assert!(!lobby.view().message.is_empty());
        }
        lobby.join(&data, to, "nordland", "Ann");
        assert!(lobby.active());
        lobby.leave();
        assert!(!lobby.active());
    }

    #[test]
    fn a_server_and_a_player_fly_over_nordland() {
        let data = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let any = SocketAddr::from((Ipv4Addr::LOCALHOST, 0));
        let free = Udp::bind(any).and_then(|s| s.local_addr());
        let port = free.expect("a port").port();
        let options = HostOptions {
            name: "Test".to_owned(),
            map: MapInfo {
                theatre: "nordland".to_owned(),
                sky: "noon".to_owned(),
                weather: Weather::default(),
                mode: Mode::FreeForAll,
                score_limit: 0,
                seed: 1,
                wind: WindLevel::Light,
                start: Start::Air,
            },
            port,
            places: 2,
            bots: 3,
        };
        let host = Hosted::start(data.clone(), options).expect("thread");
        let mut lobby = Lobby::default();
        let to = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
        // As a host does, who waits while the server loads its map.
        lobby.connect(&data, to, "nordland", "Ann", Some(host));
        assert!(lobby.active(), "{}", lobby.view().message);

        let terrain = Terrain::load(&data.join("terrain/nordland")).expect("map");
        let ground = |x: f64, z: f64| terrain.height_at(x, z);
        let fleet = Fleet::load(&data).expect("jets");
        let airframe = std::sync::Arc::clone(fleet.get(0));
        let state =
            AircraftState::airborne(&airframe.spec, DVec3::NEG_Z * 9_000.0, 0.0, 200.0, 0.5, 0.8);
        let mut world = CombatWorld::new(airframe, state, 1);
        let mut fleet = Some(fleet);
        let began = Instant::now();
        let flies = |l: &Lobby, w: &CombatWorld| {
            matches!(&l.step, Step::Joined(c, _) if c.flying() && c.stats().snapshots > 30)
                && w.aircraft.len() == 4
        };
        while !flies(&lobby, &world) && began.elapsed().as_secs() < 60 {
            std::thread::sleep(std::time::Duration::from_millis(8));
            match lobby.poll(&data, "Ann", 1.0 / 120.0) {
                Some(Event::Load(map)) => {
                    assert_eq!(map, "nordland");
                    let fleet = fleet.take().expect("asked for once");
                    lobby.loaded(&mut world, fleet, 0, "standard");
                }
                Some(Event::Over) => panic!("{}", lobby.view().message),
                None => {}
            }
            if let Some(c) = lobby.client()
                && *c.phase() == Phase::Playing
            {
                let hands_off = ControlInputs::default();
                c.step(
                    &mut world,
                    &hands_off,
                    &PlayerCombatCommands::default(),
                    &ground,
                );
            }
        }
        assert!(flies(&lobby, &world), "{}", lobby.view().message);
        for a in world.aircraft.iter().filter(|a| a.is_alive()) {
            let p = a.state.render_pos_m();
            assert!(p.y > ground(p.x, p.z), "{} is under the ground", a.id);
        }
    }

    #[test]
    fn settings_survive_the_file() {
        let s = OnlineSettings {
            mode: Mode::Teams,
            start: Start::Runway,
            ..OnlineSettings::default()
        };
        let text = ron::to_string(&s).expect("written");
        assert_eq!(ron::from_str::<OnlineSettings>(&text).expect("read"), s);
        let partial = ron::from_str::<OnlineSettings>("(name:\"Ann\")").expect("read");
        assert_eq!(partial.bots, OnlineSettings::default().bots);
        assert_eq!(partial.start, Start::Air, "older files know no start");
    }
}
