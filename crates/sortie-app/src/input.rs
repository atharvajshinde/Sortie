//! Control sampling for flight sessions.

use sdl2::joystick::Joystick;
use sdl2::keyboard::Scancode;
use sortie_sim::aircraft::ControlInputs;

/// Per-frame flight control sampler (keyboard smoothing + optional joystick).
#[derive(Debug, Default)]
pub struct ControlSampler {
    smooth_pitch: f64,
    smooth_roll: f64,
    smooth_yaw: f64,
}

impl ControlSampler {
    /// Creates a zeroed control sampler.
    pub fn new() -> Self {
        Self::default()
    }

    /// Samples keyboard and optional joystick inputs into `inputs`.
    pub fn sample(
        &mut self,
        keys: &sdl2::keyboard::KeyboardState<'_>,
        joystick: Option<&Joystick>,
        dt_s: f64,
        inputs: &mut ControlInputs,
    ) {
        // Keyboard pitch: S / Down pulls stick aft (+nose up), W / Up pushes stick forward (-nose down).
        let kb_pitch = f64::from(
            keys.is_scancode_pressed(Scancode::S) || keys.is_scancode_pressed(Scancode::Down),
        ) - f64::from(
            keys.is_scancode_pressed(Scancode::W) || keys.is_scancode_pressed(Scancode::Up),
        );
        let kb_roll = f64::from(
            keys.is_scancode_pressed(Scancode::D) || keys.is_scancode_pressed(Scancode::Right),
        ) - f64::from(
            keys.is_scancode_pressed(Scancode::A) || keys.is_scancode_pressed(Scancode::Left),
        );
        let kb_yaw = f64::from(keys.is_scancode_pressed(Scancode::E))
            - f64::from(keys.is_scancode_pressed(Scancode::Q));

        // Smooth keyboard stick inputs so digital keys feel crisp yet controllable.
        let alpha = 1.0 - (-dt_s * 12.0).exp();
        self.smooth_pitch += (kb_pitch - self.smooth_pitch) * alpha;
        self.smooth_roll += (kb_roll - self.smooth_roll) * alpha;
        self.smooth_yaw += (kb_yaw - self.smooth_yaw) * alpha;

        let mut pitch = self.smooth_pitch;
        let mut roll = self.smooth_roll;
        let mut yaw = self.smooth_yaw;

        // Optional SDL2 joystick / gamepad axes (axis 0 = roll, axis 1 = pitch, axis 2/3 = throttle/yaw).
        if let Some(js) = joystick {
            let deadzone = |v: i16| {
                let f = f64::from(v) / 32767.0;
                if f.abs() < 0.08 { 0.0 } else { f }
            };
            if let Ok(ax) = js.axis(0) {
                let v = deadzone(ax);
                if v != 0.0 {
                    roll = v;
                }
            }
            if let Ok(ay) = js.axis(1) {
                let v = deadzone(ay);
                if v != 0.0 {
                    pitch = v;
                }
            }
            if let Ok(az) = js.axis(2) {
                let v = deadzone(az);
                if v != 0.0 {
                    yaw = v;
                }
            }
        }

        let thr_up = keys.is_scancode_pressed(Scancode::LShift)
            || keys.is_scancode_pressed(Scancode::RShift)
            || keys.is_scancode_pressed(Scancode::Equals);
        let thr_dn = keys.is_scancode_pressed(Scancode::LCtrl)
            || keys.is_scancode_pressed(Scancode::RCtrl)
            || keys.is_scancode_pressed(Scancode::Minus);
        let thr_delta = (f64::from(thr_up) - f64::from(thr_dn)) * 0.45 * dt_s;
        inputs.throttle = (inputs.throttle + thr_delta).clamp(0.0, 1.0);

        let braking = keys.is_scancode_pressed(Scancode::Space);
        inputs.brake_l = if braking { 1.0 } else { 0.0 };
        inputs.brake_r = if braking { 1.0 } else { 0.0 };
        inputs.pitch = pitch.clamp(-1.0, 1.0);
        inputs.roll = roll.clamp(-1.0, 1.0);
        inputs.yaw = yaw.clamp(-1.0, 1.0);
    }
}
