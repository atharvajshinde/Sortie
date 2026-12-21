//! Interactive in-game Controls Rebinding & Calibration screen.

use sdl2::keyboard::Keycode;
use sortie_input::{
    AxisAction, BindingSource, ButtonAction, InputConfig, InputSnapshot, mapper::capture_binding,
};
use sortie_render::ui_overlay::{UiPanel, UiRow};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ListenTarget {
    AxisAnalog(AxisAction),
    AxisDigitalPos(AxisAction),
    AxisDigitalNeg(AxisAction),
    Button(ButtonAction),
}

/// Interactive state for the Controls Rebinding & Calibration screen (`F2`).
#[derive(Debug, Default)]
pub struct RebindUi {
    /// True while the rebinding overlay is active.
    pub open: bool,
    selected: usize,
    listening: Option<ListenTarget>,
    prev_snap: InputSnapshot,
    status: String,
}

impl RebindUi {
    /// Total number of selectable rows (axes followed by buttons).
    fn row_count() -> usize {
        AxisAction::COUNT + ButtonAction::COUNT
    }

    /// Opens the controls screen and resets selection.
    pub fn open(&mut self, snap: &InputSnapshot) {
        self.open = true;
        self.listening = None;
        self.prev_snap = snap.clone();
        self.status = "ENTER REBIND | I INVERT | [/] DZ | -/= CURVE | F9 DEFAULTS".to_owned();
    }

    /// Saves `config` to disk and closes the screen.
    pub fn save_and_close(&mut self, config: &InputConfig) {
        let path = InputConfig::user_config_path();
        if let Err(e) = config.save_to_path(&path) {
            tracing::warn!("failed to save input config: {e}");
        } else {
            tracing::info!("saved input config to {}", path.display());
        }
        self.open = false;
        self.listening = None;
    }

    /// Handles discrete keyboard navigation while the screen is open.
    /// Returns `true` if the key was consumed.
    pub fn handle_key(
        &mut self,
        key: Keycode,
        config: &mut InputConfig,
        snap: &InputSnapshot,
    ) -> bool {
        if !self.open {
            return false;
        }
        if self.listening.is_some() {
            if key == Keycode::Escape {
                self.listening = None;
                self.status = "REBIND CANCELLED".to_owned();
                return true;
            }
            return true;
        }

        match key {
            Keycode::Escape | Keycode::F2 => {
                self.save_and_close(config);
            }
            Keycode::Up => {
                self.selected = self.selected.saturating_sub(1);
            }
            Keycode::Down => {
                self.selected = (self.selected + 1).min(Self::row_count().saturating_sub(1));
            }
            Keycode::Return => {
                self.prev_snap = snap.clone();
                if self.selected < AxisAction::COUNT {
                    let act = AxisAction::ALL[self.selected];
                    self.listening = Some(ListenTarget::AxisAnalog(act));
                    self.status = format!(
                        "MOVE JOYSTICK/PAD AXIS OR PRESS KEY FOR {} (ESC CANCEL)",
                        act.label()
                    );
                } else {
                    let act = ButtonAction::ALL[self.selected - AxisAction::COUNT];
                    self.listening = Some(ListenTarget::Button(act));
                    self.status = format!(
                        "PRESS KEY / MOUSE / STICK BUTTON FOR {} (ESC CANCEL)",
                        act.label()
                    );
                }
            }
            Keycode::P if self.selected < AxisAction::COUNT => {
                let act = AxisAction::ALL[self.selected];
                self.prev_snap = snap.clone();
                self.listening = Some(ListenTarget::AxisDigitalPos(act));
                self.status = format!("PRESS DIGITAL + KEY FOR {} (ESC CANCEL)", act.label());
            }
            Keycode::O if self.selected < AxisAction::COUNT => {
                let act = AxisAction::ALL[self.selected];
                self.prev_snap = snap.clone();
                self.listening = Some(ListenTarget::AxisDigitalNeg(act));
                self.status = format!("PRESS DIGITAL - KEY FOR {} (ESC CANCEL)", act.label());
            }
            Keycode::I if self.selected < AxisAction::COUNT => {
                let act = AxisAction::ALL[self.selected];
                if let Some(b) = config.axes.get_mut(&act) {
                    b.calibration.invert = !b.calibration.invert;
                    self.status = format!("{} INVERT = {}", act.label(), b.calibration.invert);
                }
            }
            Keycode::LeftBracket if self.selected < AxisAction::COUNT => {
                let act = AxisAction::ALL[self.selected];
                if let Some(b) = config.axes.get_mut(&act) {
                    b.calibration.deadzone = (b.calibration.deadzone - 0.02).clamp(0.0, 0.45);
                    self.status = format!(
                        "{} DEADZONE = {:.0}%",
                        act.label(),
                        b.calibration.deadzone * 100.0
                    );
                }
            }
            Keycode::RightBracket if self.selected < AxisAction::COUNT => {
                let act = AxisAction::ALL[self.selected];
                if let Some(b) = config.axes.get_mut(&act) {
                    b.calibration.deadzone = (b.calibration.deadzone + 0.02).clamp(0.0, 0.45);
                    self.status = format!(
                        "{} DEADZONE = {:.0}%",
                        act.label(),
                        b.calibration.deadzone * 100.0
                    );
                }
            }
            Keycode::Minus if self.selected < AxisAction::COUNT => {
                let act = AxisAction::ALL[self.selected];
                if let Some(b) = config.axes.get_mut(&act) {
                    b.calibration.curve = (b.calibration.curve - 0.1).clamp(0.5, 4.0);
                    self.status = format!("{} CURVE = {:.1}", act.label(), b.calibration.curve);
                }
            }
            Keycode::Equals if self.selected < AxisAction::COUNT => {
                let act = AxisAction::ALL[self.selected];
                if let Some(b) = config.axes.get_mut(&act) {
                    b.calibration.curve = (b.calibration.curve + 0.1).clamp(0.5, 4.0);
                    self.status = format!("{} CURVE = {:.1}", act.label(), b.calibration.curve);
                }
            }
            Keycode::Backspace | Keycode::Delete => {
                if self.selected < AxisAction::COUNT {
                    let act = AxisAction::ALL[self.selected];
                    if let Some(b) = config.axes.get_mut(&act) {
                        b.analog.clear();
                        self.status = format!("CLEARED ANALOG BINDINGS FOR {}", act.label());
                    }
                } else {
                    let act = ButtonAction::ALL[self.selected - AxisAction::COUNT];
                    config.clear_button(act);
                    self.status = format!("CLEARED BINDINGS FOR {}", act.label());
                }
            }
            Keycode::F9 => {
                *config = InputConfig::default_profile();
                self.status = "RESTORED DEFAULT CONTROLS".to_owned();
            }
            _ => {}
        }
        true
    }

    /// Polls live input while listening for a new binding.
    pub fn poll_capture(&mut self, config: &mut InputConfig, snap: &InputSnapshot) {
        let Some(target) = self.listening else {
            return;
        };
        let want_analog = matches!(target, ListenTarget::AxisAnalog(_));
        if let Some(source) = capture_binding(&self.prev_snap, snap, want_analog) {
            let label = source.display_label();
            match target {
                ListenTarget::AxisAnalog(act) => match &source {
                    BindingSource::JoyAxis { .. } | BindingSource::GamepadAxis(_) => {
                        config.set_analog_axis(act, source);
                        self.status = format!("BOUND {} ANALOG -> {label}", act.label());
                    }
                    _ => {
                        config.set_digital_pos(act, source);
                        self.status = format!("BOUND {} + -> {label}", act.label());
                    }
                },
                ListenTarget::AxisDigitalPos(act) => {
                    config.set_digital_pos(act, source);
                    self.status = format!("BOUND {} + -> {label}", act.label());
                }
                ListenTarget::AxisDigitalNeg(act) => {
                    config.set_digital_neg(act, source);
                    self.status = format!("BOUND {} - -> {label}", act.label());
                }
                ListenTarget::Button(act) => {
                    config.set_primary_button(act, source);
                    self.status = format!("BOUND {} -> {label}", act.label());
                }
            }
            self.listening = None;
        }
        self.prev_snap = snap.clone();
    }

    /// Builds a renderable [`UiPanel`] for the overlay pass.
    pub fn build_panel(&self, config: &InputConfig, devices: &[String]) -> UiPanel {
        let dev_str = if devices.is_empty() {
            "DEVICES: KEYBOARD + MOUSE (HOT-PLUG READY)".to_owned()
        } else {
            format!("DEVICES: {}", devices.join(", ").to_ascii_uppercase())
        };
        let mut rows = Vec::with_capacity(Self::row_count());
        for (idx, act) in AxisAction::ALL.into_iter().enumerate() {
            let listening_here = matches!(
                self.listening,
                Some(
                    ListenTarget::AxisAnalog(a)
                        | ListenTarget::AxisDigitalPos(a)
                        | ListenTarget::AxisDigitalNeg(a)
                ) if a == act
            );
            let value = if listening_here {
                "[LISTENING... MOVE AXIS OR PRESS KEY]".to_owned()
            } else if let Some(b) = config.axes.get(&act) {
                format!(
                    "{}  [DZ:{:2.0}% CRV:{:.1} {}]",
                    b.summary(),
                    b.calibration.deadzone * 100.0,
                    b.calibration.curve,
                    if b.calibration.invert { "INV" } else { "NRM" }
                )
            } else {
                "UNBOUND".to_owned()
            };
            rows.push(UiRow {
                label: format!("AXIS  {}", act.label()),
                value,
                selected: self.selected == idx,
                accent: listening_here,
                ..UiRow::default()
            });
        }
        for (i, act) in ButtonAction::ALL.into_iter().enumerate() {
            let idx = AxisAction::COUNT + i;
            let listening_here =
                matches!(self.listening, Some(ListenTarget::Button(b)) if b == act);
            let value = if listening_here {
                "[PRESS ANY KEY / BUTTON]".to_owned()
            } else {
                config.button_summary(act)
            };
            rows.push(UiRow {
                label: format!("ACT   {}", act.label()),
                value,
                selected: self.selected == idx,
                accent: listening_here,
                ..UiRow::default()
            });
        }
        UiPanel {
            title: "CONTROLS & CALIBRATION".to_owned(),
            subtitle: dev_str,
            rows,
            footer: vec![
                self.status.clone(),
                "UP/DN SELECT | ENTER BIND | O/P DIG -/+ | I INV | [/] DZ | -/= CRV | DEL CLR | F9 RST | ESC SAVE"
                    .to_owned(),
            ],
            dim_background: true,
            ..UiPanel::default()
        }
    }
}
