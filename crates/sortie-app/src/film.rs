//! A film of a flight. It holds what the pilot did, not what was seen: the
//! simulation does the same again with the same inputs, so any camera can look
//! at it afterwards.

use sortie_render::hud::HudMode;
use sortie_sim::SIM_DT_S;
use sortie_sim::aircraft::ControlInputs;
use sortie_sim::combat::PlayerCombatCommands;
use sortie_sim::fbw::FbwMode;
use sortie_sim::systems::{Panel, Rules, Switch};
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
    /// The game did a step of a list for the pilot.
    pub hint: bool,
}

/// A [`Tick`] as a film keeps it: without the panel, of which only the moves
/// are kept.
#[derive(Debug, Clone, Copy)]
pub struct Shot {
    /// Pitch, roll, yaw, throttle, airbrake, left and right brake.
    pub axes: [f64; 7],
    pub gear_down: bool,
    pub canopy_open: bool,
    pub tailhook_down: bool,
    pub direct_law: bool,
    pub eject: bool,
    pub rules: Rules,
    pub cmds: PlayerCombatCommands,
    pub hud_mode: HudMode,
    pub frame_end: bool,
    pub script: bool,
    /// The game did a step of a list for the pilot.
    pub hint: bool,
}

impl Shot {
    fn of(t: &Tick) -> Self {
        let i = &t.inputs;
        Self {
            axes: [
                i.pitch, i.roll, i.yaw, i.throttle, i.airbrake, i.brake_l, i.brake_r,
            ],
            gear_down: i.gear_down,
            canopy_open: i.canopy_open,
            tailhook_down: i.tailhook_down,
            direct_law: i.fbw_mode == FbwMode::Direct,
            eject: i.eject,
            rules: i.rules,
            cmds: t.cmds,
            hud_mode: t.hud_mode,
            frame_end: t.frame_end,
            script: t.script,
            hint: t.hint,
        }
    }

    fn tick(&self, panel: Panel) -> Tick {
        let [pitch, roll, yaw, throttle, airbrake, brake_l, brake_r] = self.axes;
        Tick {
            inputs: ControlInputs {
                pitch,
                roll,
                yaw,
                throttle,
                airbrake,
                gear_down: self.gear_down,
                brake_l,
                brake_r,
                canopy_open: self.canopy_open,
                tailhook_down: self.tailhook_down,
                fbw_mode: if self.direct_law {
                    FbwMode::Direct
                } else {
                    FbwMode::Normal
                },
                panel,
                eject: self.eject,
                rules: self.rules,
                wing_sweep: None,
            },
            cmds: self.cmds,
            hud_mode: self.hud_mode,
            frame_end: self.frame_end,
            script: self.script,
            hint: self.hint,
        }
    }
}

/// A control of the cockpit moved.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Move {
    /// In this tick, for the first time.
    pub tick: usize,
    pub switch: Switch,
    /// To this position.
    pub to: u8,
}

/// A recorded flight.
#[derive(Debug, Clone, Default)]
pub struct Film {
    /// Where free flight began.
    pub start: StartPlace,
    shots: Vec<Shot>,
    /// Every move of a control, from [`Panel::default`] on, in their order.
    moves: Vec<Move>,
    /// The panel after the last tick.
    panel: Panel,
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
            self.winds.push((self.shots.len(), wind));
        }
        let now = tick.inputs.panel;
        for (switch, to) in now.moved_since(&self.panel) {
            self.moves.push(Move {
                tick: self.shots.len(),
                switch,
                to,
            });
        }
        self.panel = now;
        self.shots.push(Shot::of(&tick));
    }

    /// Notes the end of a drawn frame, and whether the script ran in it.
    pub fn end_frame(&mut self, script: bool) {
        if self.is_full() {
            return;
        }
        if let Some(t) = self.shots.last_mut() {
            t.frame_end = true;
            t.script |= script;
        }
    }

    /// The last tick may lack its frame end, but nothing comes after it.
    fn is_full(&self) -> bool {
        self.shots.len() >= MAX_TICKS
    }

    pub fn is_empty(&self) -> bool {
        self.shots.is_empty()
    }

    pub fn duration_s(&self) -> f64 {
        self.shots.len() as f64 * SIM_DT_S
    }

    pub fn shots(&self) -> &[Shot] {
        &self.shots
    }

    pub fn moves(&self) -> &[Move] {
        &self.moves
    }

    pub fn winds(&self) -> &[(usize, Wind)] {
        &self.winds
    }

    /// Moves and winds must be in the order of their ticks.
    pub fn from_parts(
        start: StartPlace,
        shots: Vec<Shot>,
        moves: Vec<Move>,
        winds: Vec<(usize, Wind)>,
    ) -> Self {
        let mut panel = Panel::default();
        for m in &moves {
            panel.set(m.switch, m.to);
        }
        Self {
            start,
            shots,
            moves,
            panel,
            winds,
        }
    }
}

/// A film being shown.
#[derive(Debug, Clone)]
pub struct Projector {
    pub film: Film,
    at: usize,
    /// The panel at `at`, and the moves that it has already made.
    panel: Panel,
    moved: usize,
}

impl Projector {
    pub fn new(film: Film) -> Self {
        Self {
            film,
            at: 0,
            panel: Panel::default(),
            moved: 0,
        }
    }

    pub fn time_s(&self) -> f64 {
        self.at as f64 * SIM_DT_S
    }

    pub fn is_over(&self) -> bool {
        self.at >= self.film.shots.len()
    }

    /// The next tick and its wind.
    pub fn advance(&mut self) -> Option<(Tick, Wind)> {
        let shot = self.film.shots.get(self.at)?;
        let next = self.film.winds.partition_point(|w| w.0 <= self.at);
        let wind = self.film.winds.get(next.checked_sub(1)?)?.1;
        while let Some(m) = (self.film.moves.get(self.moved)).filter(|m| m.tick <= self.at) {
            self.panel.set(m.switch, m.to);
            self.moved += 1;
        }
        self.at += 1;
        Some((shot.tick(self.panel), wind))
    }
}
