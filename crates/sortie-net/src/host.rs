//! Running a server: loading its world and keeping it in time. The
//! dedicated server and a game that hosts for others both use this.

use std::io;
use std::net::{Ipv4Addr, SocketAddr};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use sortie_core::ships::{Ship, ShipPlan, TRAFFIC_FILE, load_traffic};
use sortie_core::sky_state::{Weather, Wind};
use sortie_sim::SIM_DT_S;
use sortie_sim::SimError;
use sortie_sim::clouds::Clouds;
use sortie_sim::gear::Pavement;
use sortie_sim::solids::{GroundCover, TreeTrunk};
use sortie_terrain::woods::Woods;
use sortie_terrain::{AirfieldDesc, Terrain, TerrainError};

use crate::fleet::{self, Fleet};
use crate::protocol::{MapInfo, Start, content_hash};
use crate::server::{Server, ServerConfig};
use crate::transport::Udp;

/// Why a server could not start.
#[derive(Debug, thiserror::Error)]
pub enum HostError {
    /// The map could not be loaded.
    #[error(transparent)]
    Terrain(#[from] TerrainError),
    /// The aircraft data could not be loaded.
    #[error(transparent)]
    Sim(#[from] SimError),
    /// A data file could not be read, or the port is taken.
    #[error("{what}: {source}")]
    Io {
        /// What was tried.
        what: String,
        /// The system's answer.
        source: io::Error,
    },
    /// Players were to begin on a runway that the map does not have.
    #[error("the map {0} has no airfield to start from")]
    NoAirfield(String),
}

/// What the owner of a server chooses.
#[derive(Debug, Clone)]
pub struct HostOptions {
    /// Name in the list of servers.
    pub name: String,
    /// Map, light and rules.
    pub map: MapInfo,
    /// UDP port.
    pub port: u16,
    /// Places for people.
    pub places: u8,
    /// AI pilots.
    pub bots: u8,
}

/// Most a client gets, bytes per second (320 kbit/s).
const BYTES_PER_S: f64 = 40_000.0;

/// Hash of the files that decide how the game plays: a player whose files
/// differ would see another world.
pub fn game_content(data: &Path, theatre: &str) -> Result<u64, HostError> {
    let map = data.join("terrain").join(theatre);
    let mut files: Vec<PathBuf> = fleet::files(data).collect();
    files.extend([map.join("terrain.ron"), map.join("height.png")]);
    // Land use says where trees and water stop a jet.
    let maybe = [
        "landuse.png",
        "outer_height.png",
        "outer_landuse.png",
        TRAFFIC_FILE,
    ];
    files.extend(
        maybe
            .map(|f| map.join(f))
            .into_iter()
            .filter(|f| f.is_file()),
    );
    content_hash(&files).map_err(|source| HostError::Io {
        what: format!("reading the files of map {theatre}"),
        source,
    })
}

/// The hard ground of a map's airfields.
pub fn pavements(terrain: &Terrain) -> Vec<Pavement> {
    let hard = |af: &AirfieldDesc| {
        Pavement::new(
            [af.center_x_m, af.center_z_m],
            af.heading_deg,
            af.length_m,
            af.width_m,
        )
        .with_layout(af.layout)
    };
    terrain.desc.airfields.iter().map(hard).collect()
}

/// Trees and water of a map, as they meet jets.
#[derive(Debug)]
struct Cover(Woods);

impl GroundCover for Cover {
    fn is_water(&self, x_m: f64, z_m: f64) -> bool {
        self.0.is_water(x_m, z_m)
    }

    fn trees_near(
        &self,
        x_m: f64,
        z_m: f64,
        reach_m: f64,
        ground_m: &dyn Fn(f64, f64) -> f64,
        out: &mut Vec<TreeTrunk>,
    ) {
        self.0
            .trees_near(x_m, z_m, reach_m, &|x, z| ground_m(x, z), |t| {
                out.push(TreeTrunk {
                    base_m: t.base_m,
                    height_m: f64::from(t.height_m),
                });
            });
    }
}

/// What stands and lies on a map besides its airfields.
pub fn cover(terrain: &Terrain) -> Arc<dyn GroundCover> {
    Arc::new(Cover(Woods::new(terrain)))
}

/// The low clouds over a map, for everybody who flies there in this weather.
pub fn clouds(terrain: &Terrain, weather: Weather, wind: Wind) -> Clouds {
    let (corner, side) = (terrain.origin_m(), terrain.extent_m());
    Clouds::over(corner, side, terrain.clouds_over_m(), weather, wind)
}

/// The ships that sail on the sea of the map in `dir`. A list that cannot be
/// read leaves the sea empty.
pub fn traffic(dir: &Path) -> Vec<ShipPlan> {
    load_traffic(dir).unwrap_or_else(|e| {
        tracing::error!("no ships: {e}");
        Vec::new()
    })
}

/// Loads the world and opens the port.
pub fn open(data: &Path, options: &HostOptions) -> Result<Server<Udp>, HostError> {
    let content = game_content(data, &options.map.theatre)?;
    let terrain = Terrain::load(&data.join("terrain").join(&options.map.theatre))?;
    if options.map.start == Start::Runway && terrain.desc.airfields.is_empty() {
        return Err(HostError::NoAirfield(options.map.theatre.clone()));
    }
    let fleet = Fleet::load(data)?;
    let address = SocketAddr::from((Ipv4Addr::UNSPECIFIED, options.port));
    let socket = Udp::bind(address).map_err(|source| HostError::Io {
        what: format!("opening UDP port {}", options.port),
        source,
    })?;
    let weather = options.map.weather;
    let middle = terrain.desc.free_flight;
    let config = ServerConfig {
        name: options.name.clone(),
        map: options.map.clone(),
        places: options.places,
        bots: options.bots,
        content,
        arena: (middle.x_m, middle.z_m),
        bytes_per_s: BYTES_PER_S,
        pavements: pavements(&terrain),
        cover: Some(cover(&terrain)),
        clouds: clouds(&terrain, weather, weather.wind()),
        ships: Ship::fleet(&traffic(&data.join("terrain").join(&options.map.theatre))),
    };
    let ground = Box::new(move |x, z| terrain.height_at(x, z));
    Ok(Server::new(config, fleet, ground, socket))
}

/// How well a server keeps up.
#[derive(Debug, Clone, Copy, Default)]
pub struct Load {
    /// Share of the time spent working, 0 to 1.
    pub busy: f64,
    /// Longest tick, milliseconds.
    pub worst_ms: f64,
}

/// Runs `server` in real time until `stop` is set, and calls `report` every
/// ten seconds.
pub fn run(
    server: &mut Server<Udp>,
    stop: &AtomicBool,
    mut report: impl FnMut(&Server<Udp>, Load),
) {
    let start = Instant::now();
    let mut ticks = 0u64;
    let (mut worked, mut worst, mut since) = (Duration::ZERO, Duration::ZERO, start);
    while !stop.load(Ordering::Relaxed) {
        let due = start + Duration::from_secs_f64(ticks as f64 * SIM_DT_S);
        let now = Instant::now();
        if now < due {
            std::thread::sleep(due - now);
        } else if now - due > Duration::from_millis(500) {
            // The machine slept or is far too slow. Catching up on a long
            // pause would only make it worse.
            tracing::warn!("the server is {} ms behind", (now - due).as_millis());
            ticks = ((now - start).as_secs_f64() / SIM_DT_S) as u64;
        }
        let begin = Instant::now();
        server.step((begin - start).as_secs_f64());
        ticks += 1;
        let took = begin.elapsed();
        worked += took;
        worst = worst.max(took);
        let span = since.elapsed();
        if span >= Duration::from_secs(10) {
            report(
                server,
                Load {
                    busy: worked.as_secs_f64() / span.as_secs_f64(),
                    worst_ms: worst.as_secs_f64() * 1_000.0,
                },
            );
            (worked, worst, since) = (Duration::ZERO, Duration::ZERO, Instant::now());
        }
    }
    server.close();
}

/// A server on its own thread, for a player who hosts from the game. It
/// closes when this is dropped.
#[derive(Debug)]
pub struct Hosted {
    stop: Arc<AtomicBool>,
    failure: Arc<OnceLock<String>>,
    thread: Option<JoinHandle<()>>,
}

impl Hosted {
    /// Starts a server. Loading takes a moment and happens on the thread;
    /// clients keep knocking until it answers.
    pub fn start(data: PathBuf, options: HostOptions) -> io::Result<Self> {
        let stop = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&stop);
        let failure = Arc::new(OnceLock::new());
        let failed = Arc::clone(&failure);
        let thread = std::thread::Builder::new()
            .name("server".to_owned())
            .spawn(move || match open(&data, &options) {
                Ok(mut server) => run(&mut server, &flag, |_, _| {}),
                Err(e) => {
                    tracing::error!("hosting failed: {e}");
                    // Nothing else sets it.
                    let _ = failed.set(e.to_string());
                }
            })?;
        Ok(Self {
            stop,
            failure,
            thread: Some(thread),
        })
    }

    /// Why the server could not start, if it could not.
    pub fn failure(&self) -> Option<&str> {
        self.failure.get().map(String::as_str)
    }
}

impl Drop for Hosted {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(t) = self.thread.take()
            && t.join().is_err()
        {
            tracing::error!("the server thread panicked");
        }
    }
}
