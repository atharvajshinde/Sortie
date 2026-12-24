//! A key that works while it is held, or from a tap to the next press.

/// A press shorter than this is a tap, seconds.
const TAP_S: f32 = 0.25;

/// State of such a key.
#[derive(Debug, Clone, Copy, Default)]
pub struct TapHold {
    /// Kept on by a tap.
    kept: bool,
    /// Seconds the key is down, if this press may still turn out to be a tap.
    down_s: Option<f32>,
    held: bool,
}

impl TapHold {
    pub fn step(&mut self, pressed: bool, held: bool, dt_s: f32) {
        if pressed {
            // Pressing it again ends what a tap has kept.
            self.down_s = (!self.kept).then_some(0.0);
            self.kept = false;
        }
        if held {
            self.down_s = self.down_s.map(|s| s + dt_s);
        } else if let Some(s) = self.down_s.take() {
            self.kept = s < TAP_S;
        }
        self.held = held;
    }

    pub fn on(self) -> bool {
        self.kept || self.held
    }

    /// It stays on without the key.
    pub fn kept(self) -> bool {
        self.kept
    }

    /// On only because the key is down.
    pub fn only_held(self) -> bool {
        self.held && !self.kept
    }

    /// Forgets that the key is down.
    pub fn drop_key(&mut self) {
        self.down_s = None;
        self.held = false;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tap_keeps_it_on_and_a_hold_does_not() {
        let mut key = TapHold::default();
        let press = |key: &mut TapHold, frames: u32| {
            for k in 0..frames {
                key.step(k == 0, true, 0.02);
                assert!(key.on());
            }
            key.step(false, false, 0.02);
        };
        press(&mut key, 40);
        assert!(!key.on(), "held");
        press(&mut key, 4);
        assert!(key.on(), "tapped");
        press(&mut key, 4);
        assert!(!key.on(), "tapped again");
    }
}
