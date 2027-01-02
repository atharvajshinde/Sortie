//! Two radios, the codes for secure speech, and the set that answers when a
//! radar asks who is there.

use super::panel::{Panel, Switch};

/// Channels that each radio has.
pub const CHANNELS: u8 = 20;
/// On which the tower and the controller speak, and the flight.
const TOWER: u8 = 1;
const FLIGHT: u8 = 2;
/// Seconds for which the answer carries the mark of an identification.
const IDENT_S: f64 = 20.0;

/// Who speaks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Speaker {
    /// Tower, controller and instructor.
    Tower,
    /// The other jets of the flight.
    Flight,
}

/// Radios and identification of the player's jet.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Radios {
    /// Channel of each radio.
    pub channels: [u8; 2],
    /// The first radio is set to the emergency frequency.
    pub guard: bool,
    /// Codes are loaded.
    pub codes: bool,
    /// Codes that the pilot has set for modes 1 and 3.
    pub mode_1: u16,
    pub mode_3: u16,
    /// Seconds left of an identification.
    pub ident_s: f64,
    /// The set answers other jets' questions.
    pub answers: bool,
    powered: bool,
    /// The helper keeps the radios on the right channel.
    pub assisted: bool,
}

impl Default for Radios {
    fn default() -> Self {
        Self {
            channels: [TOWER, FLIGHT],
            guard: false,
            codes: true,
            mode_1: 0,
            mode_3: 1200,
            ident_s: 0.0,
            answers: true,
            powered: true,
            assisted: true,
        }
    }
}

impl Radios {
    /// Who is on the channel of a radio.
    pub fn station(&self, radio: usize) -> &'static str {
        match self.channels[radio] {
            _ if radio == 0 && self.guard => "GUARD 243.0",
            TOWER => "TOWER",
            FLIGHT => "FLIGHT",
            _ => "NOBODY",
        }
    }

    pub(super) fn step_channel(&mut self, radio: usize, by: i32) {
        let at = i32::from(self.channels[radio]) - 1 + by;
        self.channels[radio] = at.rem_euclid(i32::from(CHANNELS)) as u8 + 1;
    }

    pub(super) fn fill(&mut self) {
        self.codes = true;
    }

    pub(super) fn zeroize(&mut self) {
        (self.codes, self.mode_1, self.mode_3) = (false, 0, 0);
    }

    pub(super) fn step(&mut self, panel: &Panel, powered: bool, dt_s: f64) {
        self.powered = powered && !panel.on(Switch::RadioPower);
        self.ident_s = (self.ident_s - dt_s).max(0.0);
        if panel.on(Switch::IdentFlash) || panel.on(Switch::IdentPosition) {
            self.ident_s = IDENT_S;
        }
        self.answers = powered && Self::is_set_to_answer(panel) && (self.codes || self.mode_3 != 0);
    }

    /// Whether the switches let the set answer.
    pub fn is_set_to_answer(panel: &Panel) -> bool {
        !panel.on(Switch::IdentMaster)
            && !panel.on(Switch::IdentReply)
            && (!panel.on(Switch::IdentMode1)
                || !panel.on(Switch::IdentMode3)
                || panel.at(Switch::IdentMode4) != 2)
    }

    /// Whether the antenna of the set that answers reaches somebody, whose
    /// direction from the jet is `body`, FRD. The wing and the body hide from
    /// each antenna what is steeply on the other side (estimated).
    pub fn antenna_reaches(panel: &Panel, body: glam::DVec3) -> bool {
        const HIDDEN_SIN: f64 = 0.5;
        let down = body.normalize_or_zero().z;
        if panel.on(Switch::IdentAntenna) {
            down > -HIDDEN_SIN
        } else {
            down < HIDDEN_SIN
        }
    }

    /// How loud somebody is heard, `0.0..=1.0`. `below` says that the jet is
    /// upright and above who speaks, so that the lower antenna sees them.
    pub fn loudness(&self, panel: &Panel, who: Speaker, below: bool) -> f32 {
        if !self.powered {
            return 0.0;
        }
        let secure = panel.on(Switch::SecureMode);
        let volume = [Switch::Volume1, Switch::Volume2].map(|s| panel.knob(s));
        // The loudest radio on which they are heard.
        let mut loudest = 0.0f32;
        let relays = panel.on(Switch::RadioRelay);
        for (i, volume) in volume.into_iter().enumerate() {
            let guard = i == 0 && (self.guard || panel.on(Switch::GuardTransmit));
            let channel = self.channels[i];
            let tuned = match who {
                Speaker::Tower => channel == TOWER || !panel.on(Switch::GuardReceiver) || guard,
                Speaker::Flight => channel == FLIGHT && !guard,
            };
            // A relay sends what one radio hears to the other.
            let tuned = tuned || (relays && self.channels.contains(&FLIGHT));
            if tuned || self.assisted {
                loudest = loudest.max(volume);
            }
        }
        if secure && !self.assisted {
            // The tower speaks in the clear, and the flight with today's code.
            let key = self.codes && !panel.on(Switch::SecureKey) && !panel.on(Switch::SecureFill);
            match who {
                Speaker::Tower => return 0.0,
                Speaker::Flight if !key => return 0.0,
                Speaker::Flight => loudest *= panel.knob(Switch::SecureVolume),
            }
        }
        // The wrong side of the jet hears half of it.
        let deaf = match panel.at(Switch::RadioAntenna) {
            1 => below,
            2 => !below,
            _ => false,
        };
        let own = match who {
            Speaker::Tower => panel.knob(Switch::TowerVolume),
            Speaker::Flight => panel.knob(Switch::ChaseVolume),
        };
        loudest * own * if deaf { 0.5 } else { 1.0 }
    }
}
