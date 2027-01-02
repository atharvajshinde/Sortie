//! Waiting for the player to press or move the input they want to bind.

use sortie_input::{
    AxisAction, BindingSource, ButtonAction, InputConfig, InputSnapshot, mapper::capture_binding,
};

/// Something an input can be bound to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BindTarget {
    /// A stick, throttle or pad axis for a flight axis.
    Axis(AxisAction),
    /// A key or button that pushes the axis one way.
    Plus(AxisAction),
    Minus(AxisAction),
    Button(ButtonAction),
}

impl BindTarget {
    /// What is bound now, or `None`.
    pub fn current(self, config: &InputConfig) -> Option<String> {
        let join = |v: &[BindingSource]| {
            (!v.is_empty()).then(|| {
                v.iter()
                    .map(BindingSource::display_label)
                    .collect::<Vec<_>>()
                    .join(", ")
            })
        };
        match self {
            Self::Axis(a) => join(&config.axes.get(&a)?.analog),
            Self::Plus(a) => join(&config.axes.get(&a)?.digital_pos),
            Self::Minus(a) => join(&config.axes.get(&a)?.digital_neg),
            Self::Button(b) => join(config.buttons.get(&b)?),
        }
    }

    /// Removes every input bound to it.
    pub fn clear(self, config: &mut InputConfig) {
        match self {
            Self::Button(b) => config.clear_button(b),
            Self::Axis(a) => {
                if let Some(x) = config.axes.get_mut(&a) {
                    x.analog.clear();
                }
            }
            Self::Plus(a) => {
                if let Some(x) = config.axes.get_mut(&a) {
                    x.digital_pos.clear();
                }
            }
            Self::Minus(a) => {
                if let Some(x) = config.axes.get_mut(&a) {
                    x.digital_neg.clear();
                }
            }
        }
    }

    fn accepts(self, source: &BindingSource) -> bool {
        if matches!(
            source,
            BindingSource::GamepadAxis(
                sortie_input::GamepadAxisKind::TriggerLeft
                    | sortie_input::GamepadAxisKind::TriggerRight
            )
        ) {
            return true;
        }
        let analog = matches!(
            source,
            BindingSource::JoyAxis { .. } | BindingSource::GamepadAxis(_)
        );
        analog == matches!(self, Self::Axis(_))
    }

    fn bind(self, config: &mut InputConfig, source: BindingSource) {
        match self {
            Self::Axis(a) => config.set_analog_axis(a, source),
            Self::Plus(a) => config.set_digital_pos(a, source),
            Self::Minus(a) => config.set_digital_neg(a, source),
            Self::Button(b) => config.set_primary_button(b, source),
        }
    }
}

/// The binding being made, if any.
#[derive(Debug, Default)]
pub struct Capture {
    target: Option<BindTarget>,
    before: InputSnapshot,
}

impl Capture {
    pub fn is_active(&self) -> bool {
        self.target.is_some()
    }

    pub fn target(&self) -> Option<BindTarget> {
        self.target
    }

    /// Starts waiting. Inputs already held in `now` do not count.
    pub fn start(&mut self, target: BindTarget, now: &InputSnapshot) {
        self.target = Some(target);
        self.before = now.clone();
    }

    pub fn cancel(&mut self) {
        self.target = None;
    }

    /// Binds a newly pressed or moved input. Returns true once it has.
    pub fn poll(&mut self, config: &mut InputConfig, now: &InputSnapshot) -> bool {
        let Some(target) = self.target else {
            return false;
        };
        let want_axis = matches!(target, BindTarget::Axis(_));
        let found = capture_binding(&self.before, now, want_axis).filter(|s| target.accepts(s));
        // An axis keeps its rest position to compare against, so that a slow
        // push is noticed; for buttons the last frame is what matters.
        if want_axis {
            self.before.keys_down.clone_from(&now.keys_down);
            self.before.mouse_buttons.clone_from(&now.mouse_buttons);
            self.before.gamepad_buttons.clone_from(&now.gamepad_buttons);
            for (b, n) in self.before.joysticks.iter_mut().zip(&now.joysticks) {
                b.buttons.clone_from(&n.buttons);
                b.hats.clone_from(&n.hats);
            }
        } else {
            self.before = now.clone();
        }
        let Some(source) = found else {
            return false;
        };
        target.bind(config, source);
        self.target = None;
        true
    }
}
