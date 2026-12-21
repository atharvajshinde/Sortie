//! Bridges [`sortie_input`] into [`sortie_sim::aircraft::ControlInputs`].

use sortie_input::{ActionFrame, AxisAction};
use sortie_sim::aircraft::ControlInputs;

/// Applies an evaluated [`ActionFrame`] to the aircraft's continuous flight controls.
pub fn apply_flight_axes(frame: &ActionFrame, inputs: &mut ControlInputs) {
    inputs.pitch = f64::from(frame.axis(AxisAction::Pitch)).clamp(-1.0, 1.0);
    inputs.roll = f64::from(frame.axis(AxisAction::Roll)).clamp(-1.0, 1.0);
    inputs.yaw = f64::from(frame.axis(AxisAction::Yaw)).clamp(-1.0, 1.0);
    inputs.throttle = frame.throttle.clamp(0.0, 1.0);
    let brake = f64::from(frame.axis(AxisAction::WheelBrake)).clamp(0.0, 1.0);
    inputs.brake_l = brake;
    inputs.brake_r = brake;
}
