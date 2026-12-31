//! The beam of the player's landing or taxi light on the ground.
//!
//! Every shader that uses `atmosphere.frag` can add it (`lamp_light`), and
//! pays one comparison while it is off. On Potato, jets and people get it as
//! one more lamp instead (`near_lamps`).
//!
//! The taxi beam has the numbers of a common taxi lamp, the 4551 (75,000 cd,
//! 50 x 10 degrees), and the landing beam those of the Q4559 (600,000 cd),
//! both from dealers' lists. The landing beam's 12 degrees, the aim of both
//! and the exposure are estimated.

use glam::{Quat, Vec2, Vec3};
use sortie_core::ramp::LandingLight;

/// The nose gear must be this far down for the lamp on it to burn.
pub(crate) const GEAR_DOWN: f32 = 0.98;
/// Depression of the beams below the horizon or the jet's nose, radians.
const TAXI_DOWN_RAD: f32 = 0.065;
const LANDING_DOWN_RAD: f32 = 0.055;
/// The landing lamp is set for the approach, with the nose high: it points
/// at most this far below the nose.
const LANDING_MOST_DOWN_RAD: f32 = 0.26;
/// Colour and brightness of the best lit place at night, scene units.
const LIGHT: [f32; 3] = [1.0, 0.90, 0.74];
/// Light that gives half of that, lux.
const HALF_LUX: f32 = 5.0;
/// Light that leaves the lamp beside its beam, candela.
const STRAY_CD: f32 = 1_200.0;
/// Dimmer than this part of the night's light it is not drawn at all.
pub(crate) const FAINT: f32 = 0.02;
/// Light on level ground that halves the lamp, scene units: starlight is 0.02
/// here, moonlight and dusk 0.13 to 0.16 and noon 0.9. The eye has opened far
/// more at night than these numbers show, hence the steep fall.
const DAZZLED_BY: f32 = 0.16;

/// How much of the night's light a lamp gives when the light on level ground is
/// `daylight` (scene units): 1 in starlight, 0 by day.
pub(crate) fn night_share(daylight: f32) -> f32 {
    1.0 / (1.0 + (daylight / DAZZLED_BY).powi(3))
}

/// The light of the player's own jet, for the renderer.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct OwnLight {
    /// Position of the switch.
    pub setting: LandingLight,
    /// The jet's centre of gravity relative to the camera, metres.
    pub position_rel_m: Vec3,
    /// Its orientation, `+Z` nose and `+Y` up.
    pub rotation: Quat,
    /// How far the nose gear is down, 0 to 1.
    pub gear_down: f32,
    /// How far its afterburner is lit, 0 to 1.
    pub reheat: f32,
    /// Height above the ground, metres.
    pub agl_m: f32,
}

/// The beam as the shaders take it. All zero is dark.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Beam {
    /// The lamp relative to the camera, metres.
    pub at_rel_m: [f32; 3],
    /// Unit vectors along the beam and to its right.
    pub dir: [f32; 3],
    pub right: [f32; 3],
    /// Strength at one metre, one over the tangent of half its width and of
    /// half its height, and the part that goes everywhere.
    pub shape: [f32; 4],
    /// Light of the brightest place, scene units.
    pub color: [f32; 3],
}

impl Beam {
    /// The beam of `own` with the lamp at `lamp_m` in the jet's frame, in a
    /// world whose light on level ground is `daylight` (scene units).
    pub(crate) fn of(own: &OwnLight, lamp_m: Vec3, daylight: f32) -> Self {
        let (candela, half_width_deg, half_height_deg) = match own.setting {
            LandingLight::Off => return Self::default(),
            LandingLight::Taxi => (75_000.0, 25.0_f32, 5.0_f32),
            LandingLight::Landing => (600_000.0, 6.0, 6.0),
        };
        let night = night_share(daylight);
        if own.gear_down < GEAR_DOWN || night < FAINT {
            return Self::default();
        }
        let nose = own.rotation * Vec3::Z;
        let up = nose.y.clamp(-1.0, 1.0).asin();
        let down = match own.setting {
            LandingLight::Landing => {
                (up + LANDING_DOWN_RAD).clamp(LANDING_DOWN_RAD, LANDING_MOST_DOWN_RAD)
            }
            _ => TAXI_DOWN_RAD,
        };
        let (s, c) = down.sin_cos();
        let dir = own.rotation * Vec3::new(0.0, -s, c);
        // `+X` is the left wing.
        let right = own.rotation * Vec3::NEG_X;
        Self {
            at_rel_m: (own.position_rel_m + own.rotation * lamp_m).to_array(),
            dir: dir.to_array(),
            right: right.to_array(),
            shape: [
                candela / HALF_LUX,
                1.0 / half_width_deg.to_radians().tan(),
                1.0 / half_height_deg.to_radians().tan(),
                STRAY_CD / candela,
            ],
            color: LIGHT.map(|c| c * night),
        }
    }

    /// Strength at one metre towards `p`, as in `lamp_light`.
    pub(crate) fn strength_towards(&self, p: Vec3) -> f32 {
        let (dir, right) = (Vec3::from(self.dir), Vec3::from(self.right));
        let d = p - Vec3::from(self.at_rel_m);
        let ahead = d.dot(dir);
        if self.shape[0] <= 0.0 || ahead < 0.05 {
            return 0.0;
        }
        let [strength, narrow, low, stray] = self.shape;
        let off = Vec2::new(d.dot(right) * narrow, d.dot(right.cross(dir)) * low) / ahead;
        let t = (ahead / d.length() / 0.7).clamp(0.0, 1.0);
        strength * ((-2.3 * off.length_squared()).exp() + stray * t * t * (3.0 - 2.0 * t))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn own(setting: LandingLight, rotation: Quat) -> OwnLight {
        OwnLight {
            setting,
            position_rel_m: Vec3::new(3.0, -2.0, 1.0),
            rotation,
            gear_down: 1.0,
            reheat: 0.0,
            agl_m: 2.0,
        }
    }

    #[test]
    fn dark_when_off_or_with_the_gear_up() {
        let up = OwnLight {
            gear_down: 0.5,
            ..own(LandingLight::Landing, Quat::IDENTITY)
        };
        for o in [own(LandingLight::Off, Quat::IDENTITY), up] {
            assert_eq!(Beam::of(&o, Vec3::Z, 0.0), Beam::default());
        }
    }

    #[test]
    fn the_landing_beam_meets_the_ground_at_any_nose_attitude_of_a_landing() {
        for pitch_deg in [0.0_f32, 5.0, 8.0, 11.0] {
            // Nose up turns +Z towards +Y.
            let q = Quat::from_rotation_x(-pitch_deg.to_radians());
            let b = Beam::of(&own(LandingLight::Landing, q), Vec3::Z, 0.0);
            let below = -b.dir[1].asin();
            assert!((0.05..0.06).contains(&below), "{pitch_deg}: {below}");
        }
    }

    #[test]
    fn the_taxi_beam_is_wide_and_low_and_daylight_hides_it() {
        let taxi = Beam::of(&own(LandingLight::Taxi, Quat::IDENTITY), Vec3::Z, 0.0);
        let landing = Beam::of(&own(LandingLight::Landing, Quat::IDENTITY), Vec3::Z, 0.0);
        assert!(taxi.shape[1] < 0.3 * landing.shape[1]);
        assert!(taxi.dir[1] < landing.dir[1]);
        let dusk = Beam::of(&own(LandingLight::Taxi, Quat::IDENTITY), Vec3::Z, 0.15);
        assert!(dusk.color[0] < 0.7 * taxi.color[0] && dusk.color[0] > 0.3);
        assert!(taxi.right[0] < -0.99, "right of +Z is -X");
        let noon = Beam::of(&own(LandingLight::Taxi, Quat::IDENTITY), Vec3::Z, 1.0);
        assert_eq!(noon, Beam::default());
    }
}
