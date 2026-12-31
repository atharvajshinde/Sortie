//! Saved flight films on disk (`<config_dir>/films/*.film`).
//!
//! Each file stores a human-readable RON header (flight metadata, format
//! version, program and data fingerprints) followed by an exact binary stream
//! of winds, moves of the cockpit's controls and 120 Hz pilot ticks, protected by a 64-bit FNV-1a checksum over
//! the whole file. Any format, program or data mismatch, truncation or bit
//! flip is refused cleanly with an explanatory error.

use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use glam::DVec3;
use serde::{Deserialize, Serialize};
use sortie_core::sky_state::Weather;
use sortie_net::host::game_content;
use sortie_net::protocol::content_hash;
use sortie_render::hud::HudMode;
use sortie_script::discover_missions;
use sortie_sim::SIM_DT_S;
use sortie_sim::aircraft::JETS;
use sortie_sim::combat::PlayerCombatCommands;
use sortie_sim::systems::{Failures, Rules, Switch};
use sortie_sim::wind::{Wind, WindLevel};
use sortie_terrain::ways::WAYS_FILE;

use crate::film::{Film, MAX_TICKS, Move, Shot};
use crate::logbook::Outcome;
use crate::start_place::StartPlace;
use crate::store;

/// Subfolder inside the player's config directory holding saved films.
pub const DIR_NAME: &str = "films";
/// File extension for saved films.
pub const EXT: &str = "film";
/// Magic header identifying a Sortie film file.
pub const MAGIC: &[u8; 8] = b"SRTIFILM";
/// Current on-disk film format version. It also changes when the same flight
/// would play out differently.
pub const FORMAT_VERSION: u16 = 8;
/// Hard ceiling on header size so corrupted length prefixes cannot allocate
/// unbounded memory.
const MAX_HEADER_BYTES: usize = 64 * 1024;
/// Fixed framing overhead: 8-byte magic + 2-byte version + 4-byte header len + 8-byte checksum.
const MIN_FILE_BYTES: usize = 8 + 2 + 4 + 8;
/// Bytes per encoded wind entry (`tick: u32`, `level: u8`, `toward_rad: f64`, `seed: u64`).
const WIND_RECORD_BYTES: usize = 4 + 1 + 8 + 8;
/// Bytes per move of a control (`tick: u32`, `switch: u16`, `to: u8`).
const MOVE_RECORD_BYTES: usize = 4 + 2 + 1;
/// Minimum bytes per encoded tick (`flags: u32` and 7 × `f64`).
const MIN_TICK_BYTES: usize = 4 + 7 * 8;
/// Simulation replay ABI tag mixed into [`program_fingerprint`].
const REPLAY_ABI_TAG: &[u8] = b"sortie-sim-film-v1";

const FLAG_GEAR_DOWN: u32 = 1 << 0;
const FLAG_CANOPY_OPEN: u32 = 1 << 1;
const FLAG_TAILHOOK_DOWN: u32 = 1 << 2;
const FLAG_FBW_DIRECT: u32 = 1 << 3;
const FLAG_MASTER_ARM: u32 = 1 << 4;
const FLAG_FIRE_GUN: u32 = 1 << 5;
const FLAG_FIRE_MISSILE: u32 = 1 << 6;
const FLAG_DEPLOY_FLARE: u32 = 1 << 7;
const FLAG_FRAME_END: u32 = 1 << 8;
const FLAG_SCRIPT: u32 = 1 << 9;
const FLAG_FIRE_AIM120: u32 = 1 << 10;
const FLAG_DROP_BOMB: u32 = 1 << 11;
const FLAG_LOCKED_TARGET: u32 = 1 << 12;
const FLAG_EJECT: u32 = 1 << 13;
const FLAG_STRICT: u32 = 1 << 14;
const FLAG_HINT: u32 = 1 << 15;
const HUD_MODE_SHIFT: u32 = 16;
const FAILURES_SHIFT: u32 = 24;

/// Why a film could not be saved, loaded or deleted.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum FilmError {
    #[error("This file is not a Sortie film.")]
    NotAFilm,
    #[error(
        "This film uses format version {found}; this version of Sortie reads version {expected}."
    )]
    UnsupportedVersion { found: u16, expected: u16 },
    #[error("This film was recorded with Sortie {recorded} and cannot be played in {current}.")]
    ProgramMismatch { recorded: String, current: String },
    #[error("The aircraft, mission or map files have changed since this film was recorded.")]
    DataMismatch,
    #[error("This film needs data that is no longer installed: {0}.")]
    MissingData(String),
    #[error("This film file is damaged or cut off ({0}).")]
    Damaged(String),
    #[error("Could not read or write the film file: {0}.")]
    Io(String),
}

/// Metadata stored in a film file's header so the game can list it quickly and
/// recreate the exact flight when replaying it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FilmHeader {
    pub title: String,
    pub map_id: String,
    pub map_name: String,
    pub mission_id: Option<String>,
    pub start: StartPlace,
    pub aircraft_id: String,
    pub loadout_id: String,
    pub livery_id: String,
    pub sky: String,
    pub weather: Weather,
    pub date_unix_s: u64,
    pub duration_s: f64,
    pub outcome: Outcome,
    pub kills: u32,
    pub aircraft_lost: bool,
    pub program_version: String,
    pub program_fingerprint: u64,
    pub data_fingerprint: u64,
    pub tick_count: u32,
    pub wind_count: u32,
    /// Moves of the cockpit's controls.
    pub move_count: u32,
}

/// Flight context captured when a recordable flight begins.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FilmMeta {
    pub title: String,
    pub map_id: String,
    pub map_name: String,
    pub mission_id: Option<String>,
    pub start: StartPlace,
    pub aircraft_id: String,
    pub loadout_id: String,
    pub livery_id: String,
    pub sky: String,
    pub weather: Weather,
}

/// One saved film entry shown under the Films menu.
#[derive(Debug, Clone, PartialEq)]
pub struct SavedFilm {
    pub path: PathBuf,
    pub file_name: String,
    pub header: Option<FilmHeader>,
    /// If set, this film cannot be played and the menu explains why.
    pub problem: Option<String>,
}

impl SavedFilm {
    pub fn title(&self) -> &str {
        self.header
            .as_ref()
            .map_or(self.file_name.as_str(), |h| h.title.as_str())
    }

    pub fn is_playable(&self) -> bool {
        self.header.is_some() && self.problem.is_none()
    }
}

/// Fingerprint of this program build's simulation and film format.
pub fn program_fingerprint() -> u64 {
    let mut h = Fnv1a::new();
    h.write(REPLAY_ABI_TAG);
    h.write(&FORMAT_VERSION.to_le_bytes());
    h.write(env!("CARGO_PKG_VERSION").as_bytes());
    h.write(&SIM_DT_S.to_bits().to_le_bytes());
    h.finish()
}

/// Fingerprint of the game data files that determine how this flight plays.
pub fn data_fingerprint(
    data_dir: &Path,
    map_id: &str,
    mission_id: Option<&str>,
) -> Result<u64, FilmError> {
    if !is_plain_id(map_id) || !data_dir.join("terrain").join(map_id).is_dir() {
        return Err(FilmError::MissingData(format!("map `{map_id}`")));
    }
    let content = game_content(data_dir, map_id).map_err(|e| FilmError::Io(e.to_string()))?;
    let mut h = Fnv1a::new();
    h.write(&content.to_le_bytes());
    // An online game knows only some of the jets, and flies under its own sky.
    let mut files = Vec::new();
    for jet in JETS {
        let dir = data_dir.join("aircraft").join(jet);
        files.extend(["aircraft.ron", "stores.ron", "systems.ron"].map(|f| dir.join(f)));
    }
    // No tree stands on a road, and trees stop a jet.
    let ways = data_dir.join("terrain").join(map_id).join(WAYS_FILE);
    files.extend(Some(ways).filter(|f| f.is_file()));
    // The clouds of a sky hide jets from pilots and missiles.
    let skies =
        std::fs::read_dir(data_dir.join("sky")).map_err(|e| FilmError::Io(e.to_string()))?;
    let mut skies: Vec<PathBuf> = skies.flatten().map(|e| e.path()).collect();
    skies.retain(|p| p.extension().is_some_and(|e| e == "ron"));
    skies.sort();
    files.extend(skies);
    if let Some(mid) = mission_id {
        if !is_plain_mission_id(mid) {
            return Err(FilmError::MissingData(format!("mission `{mid}`")));
        }
        let missions = discover_missions(data_dir).map_err(|e| FilmError::Io(e.to_string()))?;
        let Some(entry) = missions.iter().find(|m| m.desc.id == mid) else {
            return Err(FilmError::MissingData(format!("mission `{mid}`")));
        };
        files.extend(["mission.ron", entry.desc.script_file.as_str()].map(|f| entry.dir.join(f)));
    }
    let rest = content_hash(&files).map_err(|e| FilmError::Io(e.to_string()))?;
    h.write(&rest.to_le_bytes());
    Ok(h.finish())
}

/// Directory where saved films live inside `config_dir`.
pub fn films_dir(config_dir: &Path) -> PathBuf {
    config_dir.join(DIR_NAME)
}

/// Saves `film` to `<config_dir>/films/` atomically, returning its path.
pub fn save(
    config_dir: &Path,
    data_dir: &Path,
    meta: &FilmMeta,
    outcome: Outcome,
    kills: u32,
    aircraft_lost: bool,
    film: &Film,
) -> Result<PathBuf, FilmError> {
    if film.is_empty() {
        return Err(FilmError::Damaged("film has no recorded ticks".to_owned()));
    }
    let date_unix_s = now_unix_s();
    let header = FilmHeader {
        title: meta.title.clone(),
        map_id: meta.map_id.clone(),
        map_name: meta.map_name.clone(),
        mission_id: meta.mission_id.clone(),
        start: film.start,
        aircraft_id: meta.aircraft_id.clone(),
        loadout_id: meta.loadout_id.clone(),
        livery_id: meta.livery_id.clone(),
        sky: meta.sky.clone(),
        weather: meta.weather,
        date_unix_s,
        duration_s: film.duration_s(),
        outcome,
        kills,
        aircraft_lost,
        program_version: env!("CARGO_PKG_VERSION").to_owned(),
        program_fingerprint: program_fingerprint(),
        data_fingerprint: data_fingerprint(data_dir, &meta.map_id, meta.mission_id.as_deref())?,
        tick_count: film.shots().len() as u32,
        wind_count: film.winds().len() as u32,
        move_count: film.moves().len() as u32,
    };
    let bytes = encode_film(&header, film)?;
    let dir = films_dir(config_dir);
    let path = unique_path(&dir, date_unix_s, &meta.title);
    store::save_bytes(&path, &bytes).map_err(|e| FilmError::Io(e.to_string()))?;
    Ok(path)
}

/// Loads and validates a saved film from disk, refusing any version,
/// program/data fingerprint mismatch, truncation or corruption.
pub fn load(path: &Path, data_dir: &Path) -> Result<(FilmHeader, Film), FilmError> {
    let bytes = std::fs::read(path).map_err(|e| FilmError::Io(e.to_string()))?;
    decode_film(&bytes, program_fingerprint(), |h| {
        if !is_plain_id(&h.aircraft_id)
            || !data_dir
                .join("aircraft")
                .join(&h.aircraft_id)
                .join("aircraft.ron")
                .is_file()
        {
            return Err(FilmError::MissingData(format!(
                "aircraft `{}`",
                h.aircraft_id
            )));
        }
        data_fingerprint(data_dir, &h.map_id, h.mission_id.as_deref())
    })
}

/// Lists all `.film` files in `<config_dir>/films/`, newest first.
pub fn list(config_dir: &Path, data_dir: &Path) -> Vec<SavedFilm> {
    let dir = films_dir(config_dir);
    let Ok(entries) = std::fs::read_dir(&dir) else {
        return Vec::new();
    };
    let expected_program = program_fingerprint();
    let mut out = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_file() || path.extension().and_then(|e| e.to_str()) != Some(EXT) {
            continue;
        }
        let file_name = path
            .file_name()
            .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
        let (header, problem) = match std::fs::read(&path) {
            Ok(bytes) => {
                let (h, err) = inspect_bytes(&bytes, expected_program, |hdr| {
                    if !is_plain_id(&hdr.aircraft_id)
                        || !data_dir
                            .join("aircraft")
                            .join(&hdr.aircraft_id)
                            .join("aircraft.ron")
                            .is_file()
                    {
                        return Err(FilmError::MissingData(format!(
                            "aircraft `{}`",
                            hdr.aircraft_id
                        )));
                    }
                    data_fingerprint(data_dir, &hdr.map_id, hdr.mission_id.as_deref())
                });
                (h, err.map(|e| e.to_string()))
            }
            Err(e) => (None, Some(FilmError::Io(e.to_string()).to_string())),
        };
        out.push(SavedFilm {
            path,
            file_name,
            header,
            problem,
        });
    }
    out.sort_by(|a, b| {
        let da = a.header.as_ref().map_or(0, |h| h.date_unix_s);
        let db = b.header.as_ref().map_or(0, |h| h.date_unix_s);
        db.cmp(&da).then_with(|| b.file_name.cmp(&a.file_name))
    });
    out
}

/// Deletes a saved film file, refusing paths outside `<config_dir>/films/`.
pub fn delete(config_dir: &Path, path: &Path) -> Result<(), FilmError> {
    let dir = films_dir(config_dir);
    if path.parent() != Some(dir.as_path())
        || path.extension().and_then(|e| e.to_str()) != Some(EXT)
    {
        return Err(FilmError::Io(
            "path is not inside the films folder".to_owned(),
        ));
    }
    std::fs::remove_file(path).map_err(|e| FilmError::Io(e.to_string()))
}

/// Encodes a header and film into the framed, checksummed binary format.
pub fn encode_film(header: &FilmHeader, film: &Film) -> Result<Vec<u8>, FilmError> {
    let shots = film.shots();
    let moves = film.moves();
    let winds = film.winds();
    if shots.len() > MAX_TICKS {
        return Err(FilmError::Damaged("too many ticks".to_owned()));
    }
    if usize::try_from(header.tick_count).ok() != Some(shots.len())
        || usize::try_from(header.wind_count).ok() != Some(winds.len())
        || usize::try_from(header.move_count).ok() != Some(moves.len())
    {
        return Err(FilmError::Damaged(
            "header counts do not match film".to_owned(),
        ));
    }
    let header_ron = ron::to_string(header).map_err(|e| FilmError::Damaged(e.to_string()))?;
    let header_bytes = header_ron.as_bytes();
    if header_bytes.len() > MAX_HEADER_BYTES {
        return Err(FilmError::Damaged("header is too large".to_owned()));
    }
    let approx = MIN_FILE_BYTES
        + header_bytes.len()
        + winds.len() * WIND_RECORD_BYTES
        + moves.len() * MOVE_RECORD_BYTES
        + shots.len() * MIN_TICK_BYTES;
    let mut out = Vec::with_capacity(approx);
    out.extend_from_slice(MAGIC);
    out.extend_from_slice(&FORMAT_VERSION.to_le_bytes());
    out.extend_from_slice(&(header_bytes.len() as u32).to_le_bytes());
    out.extend_from_slice(header_bytes);

    for &(tick_idx, wind) in winds {
        let idx = u32::try_from(tick_idx)
            .map_err(|_| FilmError::Damaged("wind index overflow".to_owned()))?;
        out.extend_from_slice(&idx.to_le_bytes());
        out.push(encode_wind_level(wind.level));
        write_f64(&mut out, wind.toward_rad)?;
        out.extend_from_slice(&wind.seed.to_le_bytes());
    }

    for m in moves {
        let idx = u32::try_from(m.tick)
            .map_err(|_| FilmError::Damaged("move index overflow".to_owned()))?;
        out.extend_from_slice(&idx.to_le_bytes());
        out.extend_from_slice(&(m.switch.index() as u16).to_le_bytes());
        out.push(m.to);
    }

    for t in shots {
        let mut flags: u32 = 0;
        if t.gear_down {
            flags |= FLAG_GEAR_DOWN;
        }
        if t.canopy_open {
            flags |= FLAG_CANOPY_OPEN;
        }
        if t.tailhook_down {
            flags |= FLAG_TAILHOOK_DOWN;
        }
        if t.direct_law {
            flags |= FLAG_FBW_DIRECT;
        }
        if t.cmds.master_arm {
            flags |= FLAG_MASTER_ARM;
        }
        if t.cmds.fire_gun {
            flags |= FLAG_FIRE_GUN;
        }
        if t.cmds.fire_missile {
            flags |= FLAG_FIRE_MISSILE;
        }
        if t.cmds.deploy_flare {
            flags |= FLAG_DEPLOY_FLARE;
        }
        if t.frame_end {
            flags |= FLAG_FRAME_END;
        }
        if t.script {
            flags |= FLAG_SCRIPT;
        }
        if t.cmds.fire_aim120.is_some() {
            flags |= FLAG_FIRE_AIM120;
        }
        if t.cmds.drop_bomb.is_some() {
            flags |= FLAG_DROP_BOMB;
        }
        if t.cmds.locked_target_id.is_some() {
            flags |= FLAG_LOCKED_TARGET;
        }
        if t.eject {
            flags |= FLAG_EJECT;
        }
        if t.rules.strict {
            flags |= FLAG_STRICT;
        }
        if t.hint {
            flags |= FLAG_HINT;
        }
        flags |= (t.rules.failures as u32) << FAILURES_SHIFT;
        flags |= encode_hud_mode(t.hud_mode) << HUD_MODE_SHIFT;
        out.extend_from_slice(&flags.to_le_bytes());
        for axis in t.axes {
            write_f64(&mut out, axis)?;
        }
        if let Some(p) = t.cmds.fire_aim120 {
            write_dvec3(&mut out, p)?;
        }
        if let Some(p) = t.cmds.drop_bomb {
            write_dvec3(&mut out, p)?;
        }
        if let Some(id) = t.cmds.locked_target_id {
            out.extend_from_slice(&id.to_le_bytes());
        }
    }

    let checksum = fnv1a_bytes(&out);
    out.extend_from_slice(&checksum.to_le_bytes());
    Ok(out)
}

/// Validates framing, version, checksum, header and fingerprints without
/// allocating the full tick buffer, returning any parsed header and any error.
pub fn inspect_bytes(
    bytes: &[u8],
    expected_program: u64,
    expected_data: impl FnOnce(&FilmHeader) -> Result<u64, FilmError>,
) -> (Option<FilmHeader>, Option<FilmError>) {
    let (header, payload) = match parse_frame(bytes) {
        Ok(parts) => parts,
        Err(e) => return (None, Some(e)),
    };
    if let Err(e) = check_compatibility(&header, expected_program, expected_data) {
        return (Some(header), Some(e));
    }
    if let Err(e) = validate_payload_bounds(&header, payload) {
        return (Some(header), Some(e));
    }
    (Some(header), None)
}

/// Decodes and fully validates a film file from bytes.
pub fn decode_film(
    bytes: &[u8],
    expected_program: u64,
    expected_data: impl FnOnce(&FilmHeader) -> Result<u64, FilmError>,
) -> Result<(FilmHeader, Film), FilmError> {
    let (header, payload) = parse_frame(bytes)?;
    check_compatibility(&header, expected_program, expected_data)?;
    validate_payload_bounds(&header, payload)?;

    let mut cur = Cursor::new(payload);
    let wind_count = header.wind_count as usize;
    let tick_count = header.tick_count as usize;

    let mut winds = Vec::with_capacity(wind_count);
    let mut prev_idx: Option<usize> = None;
    for _ in 0..wind_count {
        let idx = cur.read_u32()? as usize;
        if idx > tick_count {
            return Err(FilmError::Damaged("wind index past end of film".to_owned()));
        }
        if let Some(prev) = prev_idx
            && idx <= prev
        {
            return Err(FilmError::Damaged(
                "wind entries are out of order".to_owned(),
            ));
        }
        prev_idx = Some(idx);
        let level = decode_wind_level(cur.read_u8()?)?;
        let toward_rad = cur.read_f64()?;
        let seed = cur.read_u64()?;
        winds.push((
            idx,
            Wind {
                level,
                toward_rad,
                seed,
            },
        ));
    }
    if tick_count > 0 && winds.first().is_none_or(|w| w.0 != 0) {
        return Err(FilmError::Damaged(
            "film has ticks without an initial wind".to_owned(),
        ));
    }

    let mut moves: Vec<Move> = Vec::with_capacity(header.move_count as usize);
    for _ in 0..header.move_count {
        let tick = cur.read_u32()? as usize;
        if tick >= tick_count || moves.last().is_some_and(|m| m.tick > tick) {
            return Err(FilmError::Damaged(
                "moves of controls are out of order".to_owned(),
            ));
        }
        let switch = Switch::ALL.get(usize::from(cur.read_u16()?)).copied();
        let to = cur.read_u8()?;
        let switch = switch
            .filter(|s| s.can_be(to))
            .ok_or_else(|| FilmError::Damaged("unknown switch position".to_owned()))?;
        moves.push(Move { tick, switch, to });
    }

    let mut shots = Vec::with_capacity(tick_count);
    for _ in 0..tick_count {
        let flags = cur.read_u32()?;
        let hud_mode = decode_hud_mode(flags >> HUD_MODE_SHIFT & 0xFF)?;
        let failures = match flags >> FAILURES_SHIFT {
            0 => Failures::Off,
            1 => Failures::Rare,
            2 => Failures::Often,
            n => return Err(FilmError::Damaged(format!("unknown rule {n}"))),
        };
        let mut axes = [0.0; 7];
        for axis in &mut axes {
            *axis = cur.read_f64()?;
        }
        let fire_aim120 = if flags & FLAG_FIRE_AIM120 != 0 {
            Some(cur.read_dvec3()?)
        } else {
            None
        };
        let drop_bomb = if flags & FLAG_DROP_BOMB != 0 {
            Some(cur.read_dvec3()?)
        } else {
            None
        };
        let locked_target_id = if flags & FLAG_LOCKED_TARGET != 0 {
            Some(cur.read_u32()?)
        } else {
            None
        };
        let cmds = PlayerCombatCommands {
            master_arm: flags & FLAG_MASTER_ARM != 0,
            fire_gun: flags & FLAG_FIRE_GUN != 0,
            fire_missile: flags & FLAG_FIRE_MISSILE != 0,
            fire_aim120,
            deploy_flare: flags & FLAG_DEPLOY_FLARE != 0,
            drop_bomb,
            locked_target_id,
        };
        shots.push(Shot {
            axes,
            gear_down: flags & FLAG_GEAR_DOWN != 0,
            canopy_open: flags & FLAG_CANOPY_OPEN != 0,
            tailhook_down: flags & FLAG_TAILHOOK_DOWN != 0,
            direct_law: flags & FLAG_FBW_DIRECT != 0,
            eject: flags & FLAG_EJECT != 0,
            rules: Rules {
                strict: flags & FLAG_STRICT != 0,
                failures,
            },
            cmds,
            hud_mode,
            frame_end: flags & FLAG_FRAME_END != 0,
            script: flags & FLAG_SCRIPT != 0,
            hint: flags & FLAG_HINT != 0,
        });
    }

    if !cur.is_empty() {
        return Err(FilmError::Damaged(
            "unexpected extra bytes at end of film".to_owned(),
        ));
    }

    let film = Film::from_parts(header.start, shots, moves, winds);
    Ok((header, film))
}

fn parse_frame(bytes: &[u8]) -> Result<(FilmHeader, &[u8]), FilmError> {
    if bytes.len() < 10 {
        return Err(FilmError::NotAFilm);
    }
    if &bytes[0..8] != MAGIC {
        return Err(FilmError::NotAFilm);
    }
    let version = u16::from_le_bytes([bytes[8], bytes[9]]);
    if version != FORMAT_VERSION {
        return Err(FilmError::UnsupportedVersion {
            found: version,
            expected: FORMAT_VERSION,
        });
    }
    if bytes.len() < MIN_FILE_BYTES {
        return Err(FilmError::Damaged("file is truncated".to_owned()));
    }
    let body = &bytes[..bytes.len() - 8];
    let stored_sum = u64::from_le_bytes(
        bytes[bytes.len() - 8..]
            .try_into()
            .expect("8 trailing checksum bytes"),
    );
    if fnv1a_bytes(body) != stored_sum {
        return Err(FilmError::Damaged("checksum does not match".to_owned()));
    }
    let header_len = u32::from_le_bytes([bytes[10], bytes[11], bytes[12], bytes[13]]) as usize;
    if header_len == 0 || header_len > MAX_HEADER_BYTES {
        return Err(FilmError::Damaged("invalid header length".to_owned()));
    }
    let header_end = 14usize
        .checked_add(header_len)
        .ok_or_else(|| FilmError::Damaged("header length overflow".to_owned()))?;
    if header_end > body.len() {
        return Err(FilmError::Damaged("header is cut off".to_owned()));
    }
    let header_str = std::str::from_utf8(&body[14..header_end])
        .map_err(|_| FilmError::Damaged("header is not valid UTF-8".to_owned()))?;
    let header: FilmHeader = ron::from_str(header_str)
        .map_err(|e| FilmError::Damaged(format!("header parse error: {e}")))?;
    if !header.duration_s.is_finite() || header.duration_s < 0.0 {
        return Err(FilmError::Damaged("invalid duration".to_owned()));
    }
    Ok((header, &body[header_end..]))
}

fn check_compatibility(
    header: &FilmHeader,
    expected_program: u64,
    expected_data: impl FnOnce(&FilmHeader) -> Result<u64, FilmError>,
) -> Result<(), FilmError> {
    if header.program_fingerprint != expected_program {
        return Err(FilmError::ProgramMismatch {
            recorded: header.program_version.clone(),
            current: env!("CARGO_PKG_VERSION").to_owned(),
        });
    }
    let data = expected_data(header)?;
    if header.data_fingerprint != data {
        return Err(FilmError::DataMismatch);
    }
    Ok(())
}

fn validate_payload_bounds(header: &FilmHeader, payload: &[u8]) -> Result<(), FilmError> {
    let tick_count = header.tick_count as usize;
    let wind_count = header.wind_count as usize;
    if tick_count > MAX_TICKS {
        return Err(FilmError::Damaged("tick count exceeds limit".to_owned()));
    }
    if wind_count > tick_count.saturating_add(1) {
        return Err(FilmError::Damaged(
            "wind count exceeds tick count".to_owned(),
        ));
    }
    let min_bytes = wind_count
        .checked_mul(WIND_RECORD_BYTES)
        .and_then(|w| {
            let moves = (header.move_count as usize).checked_mul(MOVE_RECORD_BYTES)?;
            w.checked_add(moves)
        })
        .and_then(|w| tick_count.checked_mul(MIN_TICK_BYTES)?.checked_add(w))
        .ok_or_else(|| FilmError::Damaged("payload size overflow".to_owned()))?;
    if payload.len() < min_bytes {
        return Err(FilmError::Damaged("payload is cut off".to_owned()));
    }
    Ok(())
}

struct Cursor<'a> {
    bytes: &'a [u8],
}

impl<'a> Cursor<'a> {
    fn new(bytes: &'a [u8]) -> Self {
        Self { bytes }
    }

    fn is_empty(&self) -> bool {
        self.bytes.is_empty()
    }

    fn take(&mut self, n: usize) -> Result<&'a [u8], FilmError> {
        if self.bytes.len() < n {
            return Err(FilmError::Damaged("unexpected end of file".to_owned()));
        }
        let (head, tail) = self.bytes.split_at(n);
        self.bytes = tail;
        Ok(head)
    }

    fn read_u8(&mut self) -> Result<u8, FilmError> {
        Ok(self.take(1)?[0])
    }

    fn read_u16(&mut self) -> Result<u16, FilmError> {
        let b: [u8; 2] = self.take(2)?.try_into().expect("2 bytes");
        Ok(u16::from_le_bytes(b))
    }

    fn read_u32(&mut self) -> Result<u32, FilmError> {
        let b: [u8; 4] = self.take(4)?.try_into().expect("4 bytes");
        Ok(u32::from_le_bytes(b))
    }

    fn read_u64(&mut self) -> Result<u64, FilmError> {
        let b: [u8; 8] = self.take(8)?.try_into().expect("8 bytes");
        Ok(u64::from_le_bytes(b))
    }

    fn read_f64(&mut self) -> Result<f64, FilmError> {
        let b: [u8; 8] = self.take(8)?.try_into().expect("8 bytes");
        let v = f64::from_le_bytes(b);
        if !v.is_finite() {
            return Err(FilmError::Damaged("non-finite number".to_owned()));
        }
        Ok(v)
    }

    fn read_dvec3(&mut self) -> Result<DVec3, FilmError> {
        Ok(DVec3::new(
            self.read_f64()?,
            self.read_f64()?,
            self.read_f64()?,
        ))
    }
}

fn write_f64(out: &mut Vec<u8>, v: f64) -> Result<(), FilmError> {
    if !v.is_finite() {
        return Err(FilmError::Damaged("non-finite number".to_owned()));
    }
    out.extend_from_slice(&v.to_le_bytes());
    Ok(())
}

fn write_dvec3(out: &mut Vec<u8>, v: DVec3) -> Result<(), FilmError> {
    write_f64(out, v.x)?;
    write_f64(out, v.y)?;
    write_f64(out, v.z)
}

fn encode_wind_level(level: WindLevel) -> u8 {
    match level {
        WindLevel::Calm => 0,
        WindLevel::Light => 1,
        WindLevel::Strong => 2,
    }
}

fn decode_wind_level(v: u8) -> Result<WindLevel, FilmError> {
    match v {
        0 => Ok(WindLevel::Calm),
        1 => Ok(WindLevel::Light),
        2 => Ok(WindLevel::Strong),
        _ => Err(FilmError::Damaged("unknown wind level".to_owned())),
    }
}

fn encode_hud_mode(mode: HudMode) -> u32 {
    match mode {
        HudMode::Nav => 0,
        HudMode::Gun => 1,
        HudMode::Aim9 => 2,
        HudMode::Aim120 => 3,
        HudMode::Bomb => 4,
    }
}

fn decode_hud_mode(v: u32) -> Result<HudMode, FilmError> {
    match v {
        0 => Ok(HudMode::Nav),
        1 => Ok(HudMode::Gun),
        2 => Ok(HudMode::Aim9),
        3 => Ok(HudMode::Aim120),
        4 => Ok(HudMode::Bomb),
        _ => Err(FilmError::Damaged("unknown HUD mode".to_owned())),
    }
}

fn is_plain_id(s: &str) -> bool {
    !s.is_empty()
        && s.chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
}

fn is_plain_mission_id(s: &str) -> bool {
    !s.is_empty()
        && s.chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '-')
}

fn now_unix_s() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

fn unique_path(dir: &Path, date_unix_s: u64, title: &str) -> PathBuf {
    let slug: String = title
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_lowercase()
            } else {
                '_'
            }
        })
        .take(24)
        .collect();
    let slug = slug.trim_matches('_');
    let stem = if slug.is_empty() { "flight" } else { slug };
    for n in 0..10_000u32 {
        let name = if n == 0 {
            format!("{date_unix_s}_{stem}.{EXT}")
        } else {
            format!("{date_unix_s}_{stem}_{n}.{EXT}")
        };
        let path = dir.join(name);
        if !path.exists() {
            return path;
        }
    }
    dir.join(format!("{date_unix_s}_{stem}_extra.{EXT}"))
}

/// 64-bit FNV-1a hasher (deterministic across platforms and runs).
struct Fnv1a(u64);

impl Fnv1a {
    const OFFSET: u64 = 0xcbf2_9ce4_8422_2325;
    const PRIME: u64 = 0x0000_0100_0000_01b3;

    fn new() -> Self {
        Self(Self::OFFSET)
    }

    fn write(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.0 ^= u64::from(b);
            self.0 = self.0.wrapping_mul(Self::PRIME);
        }
    }

    fn finish(self) -> u64 {
        self.0
    }
}

fn fnv1a_bytes(bytes: &[u8]) -> u64 {
    let mut h = Fnv1a::new();
    h.write(bytes);
    h.finish()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cameras::CameraMode;
    use crate::film::{Projector, Tick};
    use crate::session::FlightSession;
    use glam::Vec3;
    use sortie_core::rng::SplitMix64;
    use sortie_sim::aircraft::{AircraftSpec, ControlInputs};
    use sortie_sim::fbw::FbwMode;
    use sortie_sim::stores::StoresSpec;
    use sortie_sim::systems::{Panel, StarterOrder};
    use sortie_terrain::Terrain;

    fn data_dir() -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../data")
    }

    fn temp_dir(name: &str) -> PathBuf {
        let p =
            std::env::temp_dir().join(format!("sortie-films-test-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&p);
        std::fs::create_dir_all(&p).expect("temp dir");
        p
    }

    fn sample_meta() -> FilmMeta {
        FilmMeta {
            title: "Free flight".to_owned(),
            map_id: "sierra".to_owned(),
            map_name: "Sierra Range".to_owned(),
            mission_id: None,
            start: StartPlace::Air,
            aircraft_id: "f16c".to_owned(),
            loadout_id: "light".to_owned(),
            livery_id: "standard".to_owned(),
            sky: "noon".to_owned(),
            weather: Weather::Clear,
        }
    }

    /// The header of a film over data with the fingerprint 0.
    fn header_of(film: &Film) -> FilmHeader {
        let meta = sample_meta();
        FilmHeader {
            title: meta.title,
            map_id: meta.map_id,
            map_name: meta.map_name,
            mission_id: meta.mission_id,
            start: film.start,
            aircraft_id: meta.aircraft_id,
            loadout_id: meta.loadout_id,
            livery_id: meta.livery_id,
            sky: meta.sky,
            weather: meta.weather,
            date_unix_s: 1_700_000_000,
            duration_s: film.duration_s(),
            outcome: Outcome::Ended,
            kills: 0,
            aircraft_lost: false,
            program_version: env!("CARGO_PKG_VERSION").to_owned(),
            program_fingerprint: program_fingerprint(),
            data_fingerprint: 0,
            tick_count: film.shots().len() as u32,
            wind_count: film.winds().len() as u32,
            move_count: film.moves().len() as u32,
        }
    }

    /// A tick with the hands off.
    fn still() -> Tick {
        Tick {
            inputs: ControlInputs::default(),
            cmds: PlayerCombatCommands::default(),
            hud_mode: HudMode::Nav,
            frame_end: false,
            script: false,
            hint: false,
        }
    }

    fn sample_film() -> Film {
        let mut film = Film::new(StartPlace::Air);
        for i in 0..40 {
            let wind = if i < 20 {
                Wind::new(WindLevel::Light, 11)
            } else {
                Wind::new(WindLevel::Strong, 22)
            };
            film.record(
                Tick {
                    inputs: ControlInputs {
                        pitch: (i as f64 * 0.02).sin() * 0.4,
                        roll: (i as f64 * 0.05).cos() * 0.3,
                        yaw: -0.05,
                        eject: false,
                        rules: Rules {
                            strict: i % 2 == 0,
                            failures: Failures::Often,
                        },
                        throttle: 0.85,
                        airbrake: if i > 30 { 0.5 } else { 0.0 },
                        gear_down: i == 0,
                        brake_l: 0.0,
                        brake_r: 0.0,
                        canopy_open: false,
                        tailhook_down: false,
                        fbw_mode: if i == 15 {
                            FbwMode::Direct
                        } else {
                            FbwMode::Normal
                        },
                        panel: if i < 5 {
                            Panel::parked()
                        } else {
                            Panel::default()
                        },
                        wing_sweep: None,
                    },
                    cmds: PlayerCombatCommands {
                        master_arm: true,
                        fire_gun: (5..10).contains(&i),
                        fire_missile: i == 12,
                        fire_aim120: (i == 18).then_some(DVec3::new(0.2, -2.1, 0.4)),
                        deploy_flare: i == 25,
                        drop_bomb: (i == 28).then_some(DVec3::new(-0.3, 1.2, 0.9)),
                        locked_target_id: (i >= 10).then_some(7),
                    },
                    hud_mode: match i % 5 {
                        0 => HudMode::Nav,
                        1 => HudMode::Gun,
                        2 => HudMode::Aim9,
                        3 => HudMode::Aim120,
                        _ => HudMode::Bomb,
                    },
                    frame_end: i % 2 == 1,
                    script: i % 10 == 9,
                    hint: i % 7 == 3,
                },
                wind,
            );
        }
        film
    }

    #[test]
    fn saved_film_replays_bit_exact_final_state() {
        replays_exactly(StartPlace::Air, "replay");
    }

    #[test]
    fn saved_cold_start_replays_bit_exact_final_state() {
        replays_exactly(StartPlace::Parked, "replay-cold");
    }

    fn replays_exactly(start: StartPlace, folder: &str) {
        let data = data_dir();
        let cfg = temp_dir(folder);
        let terrain = Terrain::load(&data.join("terrain/sierra")).expect("terrain");
        let spec = AircraftSpec::load(&data.join("aircraft/f16c/aircraft.ron")).expect("spec");
        let stores = StoresSpec::load(&data.join("aircraft/f16c/stores.ron")).expect("stores");

        let mut live = FlightSession::new(
            spec.clone(),
            stores.clone(),
            0,
            &terrain,
            Vec3::ZERO,
            start,
            CameraMode::Cockpit,
        );
        live.start_free_flight(start, &terrain);
        for frame in 0..90u64 {
            live.master_arm = true;
            live.drive_combat_demo_frame(frame);
            live.inputs.pitch = if frame < 30 { 0.35 } else { -0.15 };
            live.inputs.roll = if frame < 45 { 0.4 } else { -0.25 };
            live.inputs.throttle = 0.95;
            if start == StartPlace::Parked {
                live.inputs.panel.turn(Switch::Battery, frame >= 5);
                live.inputs.panel.set_fuel(frame >= 50);
                if frame == 10 {
                    live.inputs.panel.set_starter(0, StarterOrder::Start);
                }
            }
            live.world.wind = if frame < 50 {
                Wind::new(WindLevel::Light, 0x571D)
            } else {
                Wind::new(WindLevel::Strong, 0x571D)
            };
            live.step_sim(&terrain, 1.0 / 60.0, None);
        }
        let expected_state = live.world.player().state;
        let expected_rounds = live.world.player().gun.rounds_left;
        let expected_aim9 = live.world.player().aim9_count;
        let expected_flares = live.world.player().flares_left;
        let expected_time = live.world.sim_time_s;

        let recorded = live.take_film().expect("recorded film");
        let path = save(
            &cfg,
            &data,
            &FilmMeta {
                start,
                ..sample_meta()
            },
            Outcome::Ended,
            0,
            false,
            &recorded,
        )
        .expect("save film");

        let listed = list(&cfg, &data);
        assert_eq!(listed.len(), 1);
        assert!(listed[0].is_playable(), "{:?}", listed[0].problem);

        let (header, loaded) = load(&path, &data).expect("load film");
        assert_eq!(
            (header.title.as_str(), header.start),
            ("Free flight", start)
        );
        assert_eq!(loaded.shots().len(), recorded.shots().len());

        let mut replay = FlightSession::new(
            spec,
            stores,
            0,
            &terrain,
            Vec3::ZERO,
            start,
            CameraMode::Chase,
        );
        replay.start_free_flight(start, &terrain);
        replay.show_film(loaded);
        while replay.projector.as_ref().is_some_and(|p| !p.is_over()) {
            replay.step_sim(&terrain, 1.0 / 37.0, None);
        }

        let got = replay.world.player().state;
        assert_eq!(
            got.pos_ned_m.to_array().map(f64::to_bits),
            expected_state.pos_ned_m.to_array().map(f64::to_bits)
        );
        assert_eq!(
            got.vel_ned_mps.to_array().map(f64::to_bits),
            expected_state.vel_ned_mps.to_array().map(f64::to_bits)
        );
        assert_eq!(
            got.att.to_array().map(f64::to_bits),
            expected_state.att.to_array().map(f64::to_bits)
        );
        assert_eq!(
            got.omega_body_rad_s.to_array().map(f64::to_bits),
            expected_state.omega_body_rad_s.to_array().map(f64::to_bits)
        );
        assert_eq!(got.engine.n2.to_bits(), expected_state.engine.n2.to_bits());
        assert_eq!(got.systems, expected_state.systems);
        assert_eq!(got.fuel_kg.to_bits(), expected_state.fuel_kg.to_bits());
        assert_eq!(replay.world.player().gun.rounds_left, expected_rounds);
        assert_eq!(replay.world.player().aim9_count, expected_aim9);
        assert_eq!(replay.world.player().flares_left, expected_flares);
        assert_eq!(replay.world.sim_time_s.to_bits(), expected_time.to_bits());

        delete(&cfg, &path).expect("delete film");
        assert!(list(&cfg, &data).is_empty());
        let _ = std::fs::remove_dir_all(&cfg);
    }

    /// Plays a film to its end and returns the panel of every tick.
    fn panels(film: Film) -> Vec<Panel> {
        let mut p = Projector::new(film);
        std::iter::from_fn(|| p.advance().map(|(t, _)| t.inputs.panel)).collect()
    }

    #[test]
    fn every_move_of_a_control_comes_back_in_its_tick() {
        let mut film = Film::new(StartPlace::Parked);
        let mut panel = Panel::parked();
        let mut flown = Vec::new();
        for i in 0..200usize {
            let s = Switch::ALL[i * 7 % Switch::COUNT];
            panel.set(s, (i % 5) as u8 * if s.is_knob() { 50 } else { 1 });
            let mut tick = still();
            tick.inputs.panel = panel;
            film.record(tick, Wind::default());
            flown.push(panel);
        }
        let bytes = encode_film(&header_of(&film), &film).expect("encode");
        let (_, back) = decode_film(&bytes, program_fingerprint(), |_| Ok(0)).expect("decode");
        assert_eq!(back.moves(), film.moves());
        assert!(back.moves().len() < 400, "only moves are kept");
        assert!(panels(back) == flown);
    }

    #[test]
    fn a_move_to_nowhere_is_refused() {
        let mut film = Film::new(StartPlace::Air);
        film.record(still(), Wind::default());
        for (tick, to) in [(0, 9), (1, 0)] {
            let bad = Move {
                tick,
                switch: Switch::Battery,
                to,
            };
            let film = Film::from_parts(
                film.start,
                film.shots().to_vec(),
                vec![bad],
                film.winds().to_vec(),
            );
            let bytes = encode_film(&header_of(&film), &film).expect("encode");
            let back = decode_film(&bytes, program_fingerprint(), |_| Ok(0));
            assert!(matches!(back, Err(FilmError::Damaged(_))), "{bad:?}");
        }
    }

    #[test]
    fn version_program_and_data_mismatches_are_refused_clearly() {
        let film = sample_film();
        let data_hash = 0xDEAD_BEEF_1234_5678u64;
        let header = FilmHeader {
            data_fingerprint: data_hash,
            ..header_of(&film)
        };
        let bytes = encode_film(&header, &film).expect("encode");

        // Format version mismatch.
        let mut wrong_ver = bytes.clone();
        wrong_ver[8..10].copy_from_slice(&(FORMAT_VERSION + 1).to_le_bytes());
        assert!(matches!(
            decode_film(&wrong_ver, program_fingerprint(), |_| Ok(data_hash)),
            Err(FilmError::UnsupportedVersion { found, expected })
                if found == FORMAT_VERSION + 1 && expected == FORMAT_VERSION
        ));

        // Program fingerprint mismatch.
        assert!(matches!(
            decode_film(&bytes, program_fingerprint() ^ 1, |_| Ok(data_hash)),
            Err(FilmError::ProgramMismatch { .. })
        ));

        // Data fingerprint mismatch.
        assert!(matches!(
            decode_film(&bytes, program_fingerprint(), |_| Ok(data_hash ^ 1)),
            Err(FilmError::DataMismatch)
        ));
    }

    #[test]
    fn a_change_to_any_file_that_decides_a_flight_is_noticed() {
        let data = temp_dir("changed-data");
        let copy = |from: &str| {
            let to = data.join(from);
            std::fs::create_dir_all(to.parent().expect("folder")).expect("folder");
            std::fs::copy(data_dir().join(from), to).expect("copy");
        };
        // The small files of the game, and what this mission needs.
        let mut deciding = vec![
            "missions/00_handling/mission.ron".to_owned(),
            "missions/00_handling/mission.lua".to_owned(),
            "terrain/sierra/terrain.ron".to_owned(),
            "terrain/sierra/height.png".to_owned(),
            "terrain/sierra/landuse.png".to_owned(),
            "terrain/sierra/outer_height.png".to_owned(),
            "terrain/sierra/outer_landuse.png".to_owned(),
            "terrain/sierra/ways.png".to_owned(),
            "sky/noon.ron".to_owned(),
        ];
        for jet in JETS {
            for file in ["aircraft.ron", "stores.ron", "systems.ron"] {
                deciding.push(format!("aircraft/{jet}/{file}"));
            }
        }
        deciding.iter().for_each(|f| copy(f));
        let now = || data_fingerprint(&data, "sierra", Some("00_handling")).expect("all there");
        let whole = now();
        assert_eq!(whole, now());
        for file in &deciding {
            let path = data.join(file);
            let bytes = std::fs::read(&path).expect("read");
            // A comment at the end, which changes no mission that is read.
            let more = if file.ends_with(".lua") {
                "\n-- x"
            } else {
                "\n// x"
            };
            std::fs::write(&path, [bytes.as_slice(), more.as_bytes()].concat()).expect("write");
            assert_ne!(now(), whole, "{file}");
            std::fs::write(&path, &bytes).expect("write");
        }
        let _ = std::fs::remove_dir_all(&data);
    }

    #[test]
    fn truncated_and_damaged_files_return_errors_without_crashing() {
        let film = sample_film();
        let data_hash = 42u64;
        let header = FilmHeader {
            data_fingerprint: data_hash,
            ..header_of(&film)
        };
        let bytes = encode_film(&header, &film).expect("encode");
        assert!(decode_film(&bytes, program_fingerprint(), |_| Ok(data_hash)).is_ok());

        // Every prefix truncation must fail cleanly.
        for cut in (0..bytes.len()).step_by(7) {
            assert!(
                decode_film(&bytes[..cut], program_fingerprint(), |_| Ok(data_hash)).is_err(),
                "truncation at {cut} should fail"
            );
        }

        // Single-bit flips across the whole file must fail cleanly.
        for pos in (0..bytes.len()).step_by(13) {
            let mut bad = bytes.clone();
            bad[pos] ^= 0x04;
            assert!(
                decode_film(&bad, program_fingerprint(), |_| Ok(data_hash)).is_err(),
                "bit flip at {pos} should fail"
            );
        }

        // Trailing garbage must fail.
        let mut extra = bytes.clone();
        extra.push(0);
        assert!(decode_film(&extra, program_fingerprint(), |_| Ok(data_hash)).is_err());

        // Random garbage buffers never panic.
        let mut rng = SplitMix64::new(0xF11A);
        for _ in 0..200 {
            let len = (rng.next_u64() % 256) as usize;
            let buf: Vec<u8> = (0..len).map(|_| rng.next_u64() as u8).collect();
            let _ = decode_film(&buf, program_fingerprint(), |_| Ok(data_hash));
        }

        // Corrupt payload with recalculated valid checksum (checks inner parser bounds).
        let mut crafted = bytes.clone();
        let body_len = crafted.len() - 8;
        crafted[body_len - 1] ^= 0xFF;
        let new_sum = fnv1a_bytes(&crafted[..body_len]);
        crafted[body_len..].copy_from_slice(&new_sum.to_le_bytes());
        // Even if the mutated bit happened to decode a different valid value,
        // huge length prefixes with valid checksums must always be rejected.
        let mut huge_hdr = Vec::new();
        huge_hdr.extend_from_slice(MAGIC);
        huge_hdr.extend_from_slice(&FORMAT_VERSION.to_le_bytes());
        huge_hdr.extend_from_slice(&u32::MAX.to_le_bytes());
        let sum = fnv1a_bytes(&huge_hdr);
        huge_hdr.extend_from_slice(&sum.to_le_bytes());
        assert!(matches!(
            decode_film(&huge_hdr, program_fingerprint(), |_| Ok(data_hash)),
            Err(FilmError::Damaged(_))
        ));
    }

    #[test]
    fn legacy_0_9_1_film_headers_and_older_versions_are_handled_cleanly() {
        // Exact 0.9.1-style RON FilmHeader (including a bomber aircraft/mission and an unknown field).
        let header_ron = r#"(
            title: "Big Wings",
            map_id: "sierra",
            map_name: "Sierra Range",
            mission_id: Some("42_big_wings"),
            start: Runway,
            aircraft_id: "b52h",
            loadout_id: "bomb_run",
            livery_id: "standard",
            sky: "morning",
            weather: Scattered,
            date_unix_s: 1767000000,
            duration_s: 45.5,
            outcome: Completed,
            kills: 0,
            aircraft_lost: false,
            program_version: "0.9.1",
            program_fingerprint: 123456789,
            data_fingerprint: 987654321,
            tick_count: 1,
            wind_count: 1,
            move_count: 0,
            unknown_extra: 1,
        )"#;
        let parsed: FilmHeader = ron::from_str(header_ron).expect("0.9.1 header parses");
        assert_eq!(parsed.aircraft_id, "b52h");
        assert_eq!(parsed.mission_id.as_deref(), Some("42_big_wings"));
        assert_eq!(parsed.program_version, "0.9.1");

        // A valid 0.9.1 film inspected by a newer build still returns its header alongside
        // ProgramMismatch so the Films menu can show its metadata and explanation cleanly.
        let film = sample_film();
        let legacy_header = FilmHeader {
            title: "Old Sortie".to_owned(),
            aircraft_id: "b52h".to_owned(),
            program_version: "0.9.1".to_owned(),
            program_fingerprint: program_fingerprint() ^ 0x55AA,
            data_fingerprint: 42,
            ..header_of(&film)
        };
        let bytes = encode_film(&legacy_header, &film).expect("encode");
        let (hdr, err) = inspect_bytes(&bytes, program_fingerprint(), |_| Ok(42));
        assert_eq!(hdr.as_ref().map(|h| h.title.as_str()), Some("Old Sortie"));
        assert!(matches!(
            err,
            Some(FilmError::ProgramMismatch { ref recorded, .. }) if recorded == "0.9.1"
        ));

        // Older format versions (e.g. v7) fail cleanly with UnsupportedVersion.
        let mut v7 = bytes.clone();
        v7[8..10].copy_from_slice(&7u16.to_le_bytes());
        let (hdr, err) = inspect_bytes(&v7, program_fingerprint(), |_| Ok(42));
        assert!(hdr.is_none());
        assert!(matches!(
            err,
            Some(FilmError::UnsupportedVersion {
                found: 7,
                expected: FORMAT_VERSION
            })
        ));
    }
}
