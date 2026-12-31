//! Bridges [`sortie_input`] into [`sortie_sim::aircraft::ControlInputs`].

use sortie_input::{ActionFrame, AxisAction};
use sortie_sim::aircraft::ControlInputs;
use sortie_sim::systems::Switch;

/// The throttle moves less than this in one picture when keys move it.
const KEY_STEP: f64 = 0.03;

/// Applies an evaluated [`ActionFrame`] to the aircraft's continuous flight controls.
pub fn apply_flight_axes(frame: &ActionFrame, inputs: &mut ControlInputs) {
    inputs.pitch = f64::from(frame.axis(AxisAction::Pitch)).clamp(-1.0, 1.0);
    inputs.roll = f64::from(frame.axis(AxisAction::Roll)).clamp(-1.0, 1.0);
    inputs.yaw = f64::from(frame.axis(AxisAction::Yaw)).clamp(-1.0, 1.0);
    let throttle = frame.throttle.clamp(0.0, 1.0);
    let by = throttle - inputs.throttle;
    // Friction slows the lever down where keys move it, step by small step. A
    // real throttle on the desk has its own.
    let friction = if by.abs() < KEY_STEP {
        f64::from(inputs.panel.knob(Switch::ThrottleFriction))
    } else {
        0.0
    };
    inputs.throttle = if friction > 0.0 {
        inputs.throttle + by * (1.0 - 0.7 * friction)
    } else {
        throttle
    };
    let brake = f64::from(frame.axis(AxisAction::WheelBrake)).clamp(0.0, 1.0);
    inputs.brake_l = brake;
    inputs.brake_r = brake;
}
