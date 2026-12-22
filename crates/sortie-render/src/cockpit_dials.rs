//! Moving instruments of the 3D cockpit: needles, attitude ball, compass card,
//! tape drums and the gear lever.
//!
//! Each is a glTF node at rest at its zero reading. Scales here must match the
//! dial faces painted by `tools/blender/cockpit_f16c.py`. In node-local axes
//! `+X` points right, `+Y` out of the panel and `-Z` up along the panel.

use glam::Quat;

use crate::avionics::AvionicsState;
use crate::hud::HudState;

/// Feet in one metre.
pub const FT_PER_M: f32 = 3.280_84;
/// Pounds in one kilogram.
pub const LB_PER_KG: f32 = 2.204_62;

/// Sweep of the round gauges: 150 degrees either side of the top.
const GAUGE_LO_DEG: f32 = -150.0;
const GAUGE_SPAN_DEG: f32 = 300.0;

/// Tape scales in degrees of drum per unit.
const AOA_DRUM_DEG_PER_DEG: f32 = 4.5;
const VVI_DRUM_DEG_PER_KFPM: f32 = 25.0;

/// Gear lever throw either side of the middle.
const GEAR_LEVER_DEG: f32 = 21.0;

/// Clockwise needle angle for `value` on a gauge running from `lo` to `hi`.
fn gauge_deg(value: f32, lo: f32, hi: f32) -> f32 {
    GAUGE_LO_DEG + GAUGE_SPAN_DEG * ((value - lo) / (hi - lo)).clamp(0.0, 1.0)
}

/// Clockwise needle angle in degrees from 12 o'clock, or `None` if `node` is
/// not a needle.
pub fn needle_deg(node: &str, h: &HudState, a: &AvionicsState) -> Option<f32> {
    Some(match node {
        "needle_airspeed" => h.cas_kt.clamp(0.0, 840.0) * 0.4,
        "needle_altimeter" => (h.altitude_m * FT_PER_M).rem_euclid(1000.0) * 0.36,
        "needle_nozzle" => gauge_deg(a.engine.nozzle_open * 100.0, 0.0, 100.0),
        "needle_rpm" => gauge_deg(a.engine.rpm_frac * 100.0, 0.0, 110.0),
        "needle_ftit" => gauge_deg(a.engine.egt_c, 200.0, 1200.0),
        "needle_fuel" => gauge_deg(h.fuel_kg * LB_PER_KG, 0.0, 8000.0),
        "needle_clock_min" => (a.elapsed_s / 60.0).rem_euclid(60.0) * 6.0,
        "needle_clock_sec" => a.elapsed_s.rem_euclid(60.0).floor() * 6.0,
        _ => return None,
    })
}

/// Node-local rotation of a moving instrument, or `None` for any other node.
pub fn instrument_rotation(node: &str, h: &HudState, a: &AvionicsState) -> Option<Quat> {
    if let Some(deg) = needle_deg(node, h, a) {
        return Some(Quat::from_rotation_y(-deg.to_radians()));
    }
    Some(match node {
        // Nose up rolls the face of the ball down, so sky fills the window;
        // a right bank tilts its horizon to the left.
        "adi_ball" => Quat::from_rotation_y(h.roll_rad) * Quat::from_rotation_x(h.pitch_rad),
        "hsi_card" => Quat::from_rotation_y(h.heading_deg.to_radians()),
        "aoa_drum" => {
            let deg = h.alpha_rad.to_degrees().clamp(-5.0, 35.0);
            Quat::from_rotation_x((deg * AOA_DRUM_DEG_PER_DEG).to_radians())
        }
        "vvi_drum" => {
            let kfpm = (h.climb_mps * FT_PER_M * 60.0 / 1000.0).clamp(-6.0, 6.0);
            Quat::from_rotation_x((kfpm * VVI_DRUM_DEG_PER_KFPM).to_radians())
        }
        "gear_handle" => {
            let down = if h.gear_deploy > 0.5 { 1.0 } else { -1.0 };
            Quat::from_rotation_x((down * GEAR_LEVER_DEG).to_radians())
        }
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use glam::Vec3;

    use super::*;
    use crate::avionics::EngineReadout;
    use crate::cockpit_displays::tests::blank_hud;

    /// Panel directions in node-local axes.
    const RIGHT: Vec3 = Vec3::X;
    const UP: Vec3 = Vec3::NEG_Z;
    const OUT: Vec3 = Vec3::Y;

    fn turned(node: &str, h: &HudState, a: &AvionicsState, v: Vec3) -> Vec3 {
        instrument_rotation(node, h, a).expect("instrument node") * v
    }

    #[test]
    fn needles_match_the_painted_scales() {
        let h = HudState {
            cas_kt: 225.0,
            altitude_m: 1250.0 / FT_PER_M,
            fuel_kg: 4000.0 / LB_PER_KG,
            ..blank_hud()
        };
        let a = AvionicsState {
            engine: EngineReadout {
                rpm_frac: 0.55,
                egt_c: 700.0,
                nozzle_open: 1.0,
                ..EngineReadout::default()
            },
            elapsed_s: 90.4,
            ..AvionicsState::default()
        };
        for (node, want) in [
            ("needle_airspeed", 90.0),
            ("needle_altimeter", 90.0),
            ("needle_fuel", 0.0),
            ("needle_rpm", 0.0),
            ("needle_ftit", 0.0),
            ("needle_nozzle", 150.0),
            ("needle_clock_min", 9.04),
            ("needle_clock_sec", 180.0),
        ] {
            let got = needle_deg(node, &h, &a).expect("needle");
            assert!((got - want).abs() < 0.05, "{node}: {got} != {want}");
        }
        // 90 degrees clockwise turns a needle at 12 o'clock to 3 o'clock.
        assert!((turned("needle_airspeed", &h, &a, UP) - RIGHT).length() < 1e-4);
    }

    #[test]
    fn attitude_ball_and_card_turn_the_right_way() {
        let a = AvionicsState::default();
        let up = HudState {
            pitch_rad: 0.3,
            ..blank_hud()
        };
        assert!(turned("adi_ball", &up, &a, OUT).dot(UP) < -0.2);
        let right_bank = HudState {
            roll_rad: 0.5,
            ..blank_hud()
        };
        // The right end of the horizon goes up in a right bank.
        assert!(turned("adi_ball", &right_bank, &a, RIGHT).dot(UP) > 0.4);
        // Heading east brings the card's E (right of N) to the top.
        let east = HudState {
            heading_deg: 90.0,
            ..blank_hud()
        };
        assert!((turned("hsi_card", &east, &a, RIGHT) - UP).length() < 1e-4);
    }

    #[test]
    fn gear_lever_follows_the_gear() {
        let a = AvionicsState::default();
        let mut h = HudState {
            gear_deploy: 1.0,
            ..blank_hud()
        };
        assert!(turned("gear_handle", &h, &a, OUT).dot(UP) < -0.3);
        h.gear_deploy = 0.0;
        assert!(turned("gear_handle", &h, &a, OUT).dot(UP) > 0.3);
        assert!(instrument_rotation("cockpit_tub", &h, &a).is_none());
    }
}
