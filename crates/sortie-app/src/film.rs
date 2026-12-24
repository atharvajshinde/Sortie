//! A film of a flight. It holds what the pilot did, not what was seen: the
//! simulation does the same again with the same inputs, so any camera can look
//! at it afterwards.

use sortie_render::hud::HudMode;
use sortie_sim::SIM_DT_S;
use sortie_sim::aircraft::ControlInputs;
use sortie_sim::combat::PlayerCombatCommands;
use sortie_sim::wind::Wind;

use crate::start_place::StartPlace;

/// Longer flights keep only their beginning: 30 minutes, 26 MB.
pub(crate) const MAX_TICKS: usize = (30.0 * 60.0 / SIM_DT_S) as usize;

/// What the pilot did in one tick, and what the game did after it.
#[derive(Debug, Clone, Copy)]
pub struct Tick {
    pub inputs: ControlInputs,
    pub cmds: PlayerCombatCommands,
    pub hud_mode: HudMode,
    /// A drawn frame ended here, which is when fired missiles leave their
    /// stations.
    pub frame_end: bool,
    /// The mission's script ran after this tick.
    pub script: bool,
}

/// A recorded flight.
#[derive(Debug, Clone, Default)]
pub struct Film {
    /// Where free flight began.
    pub start: StartPlace,
    ticks: Vec<Tick>,
    /// The wind from this tick on.
    winds: Vec<(usize, Wind)>,
}

impl Film {
    pub fn new(start: StartPlace) -> Self {
        Self {
            start,
            ..Self::default()
        }
    }

    /// Adds a tick flown in this wind.
    pub fn record(&mut self, tick: Tick, wind: Wind) {
        if self.is_full() {
            return;
        }
        if self.winds.last().is_none_or(|w| w.1 != wind) {
            self.winds.push((self.ticks.len(), wind));
        }
        self.ticks.push(tick);
    }

    /// Notes the end of a drawn frame, and whether the script ran in it.
    pub fn end_frame(&mut self, script: bool) {
        if self.is_full() {
            return;
        }
        if let Some(t) = self.ticks.last_mut() {
            t.frame_end = true;
            t.script |= script;
        }
    }

    /// The last tick may lack its frame end, but nothing comes after it.
    fn is_full(&self) -> bool {
        self.ticks.len() >= MAX_TICKS
    }

    pub fn is_empty(&self) -> bool {
        self.ticks.is_empty()
    }

    pub fn duration_s(&self) -> f64 {
        self.ticks.len() as f64 * SIM_DT_S
    }

    pub fn ticks(&self) -> &[Tick] {
        &self.ticks
    }

    pub fn winds(&self) -> &[(usize, Wind)] {
        &self.winds
    }

    pub fn from_parts(start: StartPlace, ticks: Vec<Tick>, winds: Vec<(usize, Wind)>) -> Self {
        Self {
            start,
            ticks,
            winds,
        }
    }
}

/// A film being shown.
#[derive(Debug, Clone)]
pub struct Projector {
    pub film: Film,
    at: usize,
}

impl Projector {
    pub fn new(film: Film) -> Self {
        Self { film, at: 0 }
    }

    pub fn time_s(&self) -> f64 {
        self.at as f64 * SIM_DT_S
    }

    pub fn is_over(&self) -> bool {
        self.at >= self.film.ticks.len()
    }

    /// The next tick and its wind.
    pub fn advance(&mut self) -> Option<(Tick, Wind)> {
        let tick = *self.film.ticks.get(self.at)?;
        let next = self.film.winds.partition_point(|w| w.0 <= self.at);
        let wind = self.film.winds.get(next.checked_sub(1)?)?.1;
        self.at += 1;
        Some((tick, wind))
    }
}
