//! Axis dead zone, saturation, non-linear response curve and inversion.

use serde::{Deserialize, Serialize};

/// Calibration parameters applied to an analog axis.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AxisCalibration {
    /// Center dead zone radius in `[0.0, 0.45]`.
    pub deadzone: f32,
    /// Outer saturation threshold in `[0.2, 1.0]`.
    pub saturation: f32,
    /// Response exponent in `[0.5, 4.0]` (`1.0` = linear, `>1.0` = softer center).
    pub curve: f32,
    /// Invert axis sign (`x -> -x` for bipolar, `x -> 1 - x` for unipolar).
    pub invert: bool,
}

impl Default for AxisCalibration {
    fn default() -> Self {
        Self {
            deadzone: 0.08,
            saturation: 1.0,
            curve: 1.0,
            invert: false,
        }
    }
}

impl AxisCalibration {
    /// Clamps parameters into safe numerical ranges.
    pub fn sanitized(self) -> Self {
        let deadzone = self.deadzone.clamp(0.0, 0.45);
        let saturation = self.saturation.clamp((deadzone + 0.1).min(1.0), 1.0);
        let curve = self.curve.clamp(0.5, 4.0);
        Self {
            deadzone,
            saturation,
            curve,
            invert: self.invert,
        }
    }
}

/// Evaluates a bipolar analog axis (`-1.0..=1.0`) with deadzone, saturation,
/// power curve and optional inversion.
pub fn apply_bipolar(raw: f32, cal: &AxisCalibration) -> f32 {
    if !raw.is_finite() {
        return 0.0;
    }
    let c = cal.sanitized();
    let v = if c.invert { -raw } else { raw }.clamp(-1.0, 1.0);
    let mag = v.abs();
    if mag <= c.deadzone {
        return 0.0;
    }
    let span = (c.saturation - c.deadzone).max(1e-4);
    let norm = ((mag - c.deadzone) / span).clamp(0.0, 1.0);
    v.signum() * norm.powf(c.curve)
}

/// Evaluates a unipolar analog axis (mapped from raw `-1.0..=1.0` slider or
/// `0.0..=1.0` trigger) into `0.0..=1.0`.
pub fn apply_unipolar(raw_minus1_to_1: f32, cal: &AxisCalibration) -> f32 {
    if !raw_minus1_to_1.is_finite() {
        return 0.0;
    }
    let c = cal.sanitized();
    let mut u = ((raw_minus1_to_1.clamp(-1.0, 1.0)) + 1.0) * 0.5;
    if c.invert {
        u = 1.0 - u;
    }
    if u <= c.deadzone {
        return 0.0;
    }
    let span = (c.saturation - c.deadzone).max(1e-4);
    let norm = ((u - c.deadzone) / span).clamp(0.0, 1.0);
    norm.powf(c.curve)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bipolar_deadzone_is_exact_zero_and_continuous() {
        let cal = AxisCalibration {
            deadzone: 0.1,
            saturation: 1.0,
            curve: 1.0,
            invert: false,
        };
        assert_eq!(apply_bipolar(0.0, &cal), 0.0);
        assert_eq!(apply_bipolar(0.09, &cal), 0.0);
        assert_eq!(apply_bipolar(-0.1, &cal), 0.0);
        // Halfway between 0.1 and 1.0 is 0.55 -> 0.5
        assert!((apply_bipolar(0.55, &cal) - 0.5).abs() < 1e-5);
        assert!((apply_bipolar(-0.55, &cal) + 0.5).abs() < 1e-5);
        assert!((apply_bipolar(1.0, &cal) - 1.0).abs() < 1e-5);
    }

    #[test]
    fn bipolar_curve_softens_center_and_invert_flips_sign() {
        let cal = AxisCalibration {
            deadzone: 0.0,
            saturation: 1.0,
            curve: 2.0,
            invert: true,
        };
        assert!((apply_bipolar(0.5, &cal) + 0.25).abs() < 1e-5);
        assert!((apply_bipolar(-0.5, &cal) - 0.25).abs() < 1e-5);
        assert!((apply_bipolar(1.0, &cal) + 1.0).abs() < 1e-5);
    }

    #[test]
    fn unipolar_throttle_inversion_maps_forward_to_full() {
        let cal = AxisCalibration {
            deadzone: 0.02,
            saturation: 0.98,
            curve: 1.0,
            invert: true,
        };
        // Full aft (+1.0 raw) -> 0.0 throttle; full forward (-1.0 raw) -> 1.0 throttle.
        assert_eq!(apply_unipolar(1.0, &cal), 0.0);
        assert!((apply_unipolar(-1.0, &cal) - 1.0).abs() < 1e-5);
        assert!((apply_unipolar(0.0, &cal) - 0.5).abs() < 1e-3);
    }

    #[test]
    fn handles_nan_and_out_of_bounds() {
        let cal = AxisCalibration::default();
        assert_eq!(apply_bipolar(f32::NAN, &cal), 0.0);
        assert_eq!(apply_unipolar(f32::INFINITY, &cal), 0.0);
        assert!((apply_bipolar(5.0, &cal) - 1.0).abs() < 1e-5);
    }
}
