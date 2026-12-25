//! Dedicated server for Sortie. It needs no display, graphics or sound.

#![forbid(unsafe_code)]

use std::process::ExitCode;
use std::sync::atomic::AtomicBool;

use sortie_core::sky_state::Weather;
use sortie_net::host::{self, HostOptions};
use sortie_net::protocol::{DEFAULT_PORT, MAX_PLAYERS, MapInfo, Mode, Start};
use sortie_net::random_u64;
use sortie_sim::wind::WindLevel;

const USAGE: &str = "\
Sortie dedicated server

Usage: sortie-server [options]

  --name <text>      name in the list of servers (default: Sortie server)
  --port <number>    UDP port (default: 47600)
  --map <folder>     map in data/terrain (default: sierra)
  --sky <name>       time of day in data/sky (default: noon)
  --weather <name>   clear, scattered, broken, overcast or storm
                     (default: scattered)
  --mode <mode>      ffa, teams or duel (default: ffa)
  --players <n>      places for people, 1 to 16 (default: 10)
  --ai <n>           AI pilots, 0 to 24 (default: 4)
  --score <n>        kills that end a round, 0 for no end (default: 10)
  --wind <level>     calm, light or strong (default: light)
  --start <place>    air or runway: where players begin (default: air). AI
                     pilots always begin in the air
  --help             this text

The data folder is found beside the program, or set SORTIE_DATA.
Stop it with Ctrl+C.";

fn parse(mut args: impl Iterator<Item = String>) -> Result<Option<HostOptions>, String> {
    let mut o = HostOptions {
        name: "Sortie server".to_owned(),
        map: MapInfo {
            theatre: "sierra".to_owned(),
            sky: "noon".to_owned(),
            weather: Weather::default(),
            mode: Mode::FreeForAll,
            score_limit: 10,
            seed: random_u64(),
            wind: WindLevel::Light,
            start: Start::Air,
        },
        port: DEFAULT_PORT,
        places: 10,
        bots: 4,
    };
    fn number(flag: &str, text: &str, max: u16) -> Result<u16, String> {
        text.parse()
            .ok()
            .filter(|n| *n <= max)
            .ok_or_else(|| format!("{flag} needs a number up to {max}, not `{text}`"))
    }
    while let Some(flag) = args.next() {
        if matches!(flag.as_str(), "--help" | "-h") {
            return Ok(None);
        }
        let value = args.next().ok_or_else(|| format!("{flag} needs a value"))?;
        match flag.as_str() {
            "--name" => o.name = value,
            "--map" => o.map.theatre = value,
            "--sky" => o.map.sky = value,
            "--weather" => {
                o.map.weather =
                    Weather::named(&value).ok_or_else(|| format!("unknown weather `{value}`"))?;
            }
            "--port" => o.port = number(&flag, &value, u16::MAX)?,
            "--players" => o.places = number(&flag, &value, MAX_PLAYERS as u16)?.max(1) as u8,
            "--ai" => o.bots = number(&flag, &value, 24)? as u8,
            "--score" => o.map.score_limit = number(&flag, &value, 999)?,
            "--mode" => {
                o.map.mode = match value.as_str() {
                    "ffa" => Mode::FreeForAll,
                    "teams" => Mode::Teams,
                    "duel" => Mode::Duel,
                    _ => return Err(format!("unknown mode `{value}`: ffa, teams or duel")),
                }
            }
            "--start" => {
                o.map.start = match value.as_str() {
                    "air" => Start::Air,
                    "runway" => Start::Runway,
                    _ => return Err(format!("unknown start `{value}`: air or runway")),
                }
            }
            "--wind" => {
                o.map.wind = match value.as_str() {
                    "calm" => WindLevel::Calm,
                    "light" => WindLevel::Light,
                    "strong" => WindLevel::Strong,
                    _ => return Err(format!("unknown wind `{value}`: calm, light or strong")),
                }
            }
            _ => return Err(format!("unknown option `{flag}`")),
        }
    }
    Ok(Some(o))
}

fn main() -> ExitCode {
    let options = match parse(std::env::args().skip(1)) {
        Ok(Some(o)) => o,
        Ok(None) => {
            eprintln!("{USAGE}");
            return ExitCode::SUCCESS;
        }
        Err(e) => {
            eprintln!("sortie-server: {e}\n\n{USAGE}");
            return ExitCode::from(2);
        }
    };
    if let Err(e) = sortie_core::logging::init() {
        eprintln!("sortie-server: no log: {e}");
    }
    let Some(data) = sortie_core::paths::find_data_dir() else {
        eprintln!("sortie-server: data folder not found; set SORTIE_DATA");
        return ExitCode::FAILURE;
    };
    if !data
        .join("sky")
        .join(format!("{}.ron", options.map.sky))
        .is_file()
    {
        eprintln!("sortie-server: no sky `{}`", options.map.sky);
        return ExitCode::FAILURE;
    }
    let mut server = match host::open(&data, &options) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("sortie-server: {e}");
            return ExitCode::FAILURE;
        }
    };
    tracing::info!(
        "{}: {} on {}, start {}, UDP port {}, {} places, {} AI",
        options.name,
        options.map.mode.label(),
        options.map.theatre,
        options.map.start.label().to_lowercase(),
        options.port,
        options.places,
        options.bots
    );
    // Ctrl+C ends the program; clients notice within seconds.
    let stop = AtomicBool::new(false);
    host::run(&mut server, &stop, |s, load| {
        tracing::info!(
            "{} players, {} aircraft, busy {:.1}%, longest tick {:.1} ms",
            s.players(),
            s.world().aircraft.len(),
            load.busy * 100.0,
            load.worst_ms
        );
    });
    ExitCode::SUCCESS
}
