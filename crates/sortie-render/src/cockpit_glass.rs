//! What makes the canopy read as glass: fine scratches and dust on it, and a
//! picture of the cockpit for it to reflect.

use glam::{Mat4, Quat, Vec3, Vec4};
use sortie_core::rng::SplitMix64;
use sortie_gl::{Filter, Gl, GlError, RenderTarget, Texture2d, TextureDesc, TextureFormat, Wrap};

use crate::sky::SkyPalette;

/// Edge of the wear texture in texels. It covers `WEAR_TILE_M` of the canopy
/// (`cockpit.frag`), so a texel is about half a millimetre.
const WEAR_SIZE: usize = 1024;
/// Long scratches from cleaning and grit, and the short fine ones around them.
const LONG_SCRATCHES: usize = 130;
const FINE_SCRATCHES: usize = 1500;
const DUST_SPOTS: usize = 260;

/// Where the reflected picture of the cockpit is taken from, in cockpit space
/// relative to the design eye point (`+X` left, `+Y` up, `+Z` forward): under
/// the top of the bubble, looking straight down.
pub(crate) const PROBE_EYE_M: Vec3 = Vec3::new(0.0, 0.12, 0.25);
/// Half extents of the picture one metre below the probe, metres: across, along.
pub(crate) const PROBE_SPAN: [f32; 2] = [1.25, 2.7];
const PROBE_PIXELS: [u32; 2] = [256, 512];
const PROBE_NEAR_M: f32 = 0.08;
const PROBE_FAR_M: f32 = 2.0;
/// Frames after which the picture is redrawn for the displays and controls.
const PROBE_MAX_AGE: u32 = 12;
/// Frames between redraws while the light moves over the panels.
const PROBE_MIN_AGE: u32 = 3;

/// Light the reflected picture was drawn in.
#[derive(Debug, Clone, Copy)]
struct ProbeLight {
    /// Sun direction in cockpit axes.
    sun: Vec3,
    level: f32,
}

/// The cockpit as the canopy reflects it.
#[derive(Debug)]
pub(crate) struct CockpitProbe {
    pub(crate) target: RenderTarget,
    drawn: Option<ProbeLight>,
    age: u32,
}

impl CockpitProbe {
    pub(crate) fn new(gl: &Gl) -> Result<Self, GlError> {
        Ok(Self {
            target: gl.create_render_target(PROBE_PIXELS[0], PROBE_PIXELS[1])?,
            drawn: None,
            age: 0,
        })
    }

    /// Makes the next [`Self::due`] say yes.
    pub(crate) fn invalidate(&mut self) {
        self.drawn = None;
    }

    /// Counts a frame and says whether the picture must be drawn again in it.
    pub(crate) fn due(&mut self, rotation: Quat, sun_dir: Vec3, palette: &SkyPalette) -> bool {
        let sum = |c: [f32; 3]| c.iter().sum::<f32>();
        let now = ProbeLight {
            sun: rotation.inverse() * sun_dir,
            level: sum(palette.light.sun) + sum(palette.light.sky_ambient),
        };
        self.age += 1;
        let due = self.drawn.is_none_or(|was| {
            let moved = (was.sun - now.sun).length() > 0.02
                || (now.level - was.level).abs() > 0.03 * was.level;
            self.age >= PROBE_MAX_AGE || (moved && self.age >= PROBE_MIN_AGE)
        });
        if due {
            self.drawn = Some(now);
            self.age = 0;
        }
        due
    }
}

/// View-projection of the reflected picture, for positions relative to the
/// pilot's eye in world axes. `head_offset_m` is the eye's own offset from the
/// design eye point.
pub(crate) fn probe_projection(rotation: Quat, head_offset_m: Vec3) -> Mat4 {
    // Rows of clip space over cockpit axes: right is the pilot's right, up on
    // the picture is forward, depth runs down.
    let (n, f) = (PROBE_NEAR_M, PROBE_FAR_M);
    let a = (f + n) / (f - n);
    let b = -2.0 * f * n / (f - n);
    let projection = Mat4::from_cols(
        Vec4::new(-1.0 / PROBE_SPAN[0], 0.0, 0.0, 0.0),
        Vec4::new(0.0, 0.0, -a, -1.0),
        Vec4::new(0.0, 1.0 / PROBE_SPAN[1], 0.0, 0.0),
        Vec4::new(0.0, 0.0, b, 0.0),
    );
    projection
        * Mat4::from_translation(head_offset_m - PROBE_EYE_M)
        * Mat4::from_quat(rotation.inverse())
}

/// Tileable wear of the canopy.
///
/// * `rg`: scratches as `strength * (cos 2t, sin 2t)` about 128, where `t` is
///   the direction the scratch runs in. Twice the angle, so that both ways
///   along a scratch are the same and mipmaps average correctly: scratches
///   that cross each other cancel into plain haze.
/// * `b`: scratch strength, `a`: dust.
pub(crate) fn wear_texture(gl: &Gl) -> Result<Texture2d, GlError> {
    gl.create_texture_2d(&TextureDesc {
        width: WEAR_SIZE as u32,
        height: WEAR_SIZE as u32,
        format: TextureFormat::Rgba8,
        filter: Filter::Trilinear,
        wrap: Wrap::Repeat,
        anisotropy: 4.0,
        data: Some(&wear_pixels()),
    })
}

fn wear_pixels() -> Vec<u8> {
    let mut rng = SplitMix64::new(0x0CA7_09F1);
    // Direction (cos 2t, sin 2t) times strength, strength, dust.
    let mut map = vec![[0.0_f32; 4]; WEAR_SIZE * WEAR_SIZE];
    for i in 0..LONG_SCRATCHES + FINE_SCRATCHES {
        let long = i < LONG_SCRATCHES;
        let (length, strength, width) = if long {
            (
                60.0 + 200.0 * rng.next_f32(),
                0.35 + 0.65 * rng.next_f32(),
                0.8 + 0.5 * rng.next_f32(),
            )
        } else {
            (
                12.0 + 50.0 * rng.next_f32(),
                0.10 + 0.30 * rng.next_f32(),
                0.7,
            )
        };
        let mut heading = rng.next_f32() * std::f32::consts::TAU;
        // Wiping goes round in arcs.
        let bend = (rng.next_f32() - 0.5) * if long { 0.006 } else { 0.03 };
        let mut x = rng.next_f32() * WEAR_SIZE as f32;
        let mut y = rng.next_f32() * WEAR_SIZE as f32;
        let steps = length as usize;
        for step in 0..steps {
            let ends = (step as f32 / length * std::f32::consts::PI).sin();
            let direction = [(2.0 * heading).cos(), (2.0 * heading).sin()];
            stamp(&mut map, [x, y], width, |texel, cover| {
                let s = strength * ends * cover;
                if s > texel[2] {
                    texel[0] = direction[0] * s;
                    texel[1] = direction[1] * s;
                    texel[2] = s;
                }
            });
            x += heading.cos();
            y += heading.sin();
            heading += bend;
        }
    }
    for _ in 0..DUST_SPOTS {
        // Soft, because the pilot's eye is focused far beyond the glass.
        let radius = 2.5 + 4.5 * rng.next_f32().powi(2);
        let strength = 0.2 + 0.8 * rng.next_f32().powi(2);
        let at = [
            rng.next_f32() * WEAR_SIZE as f32,
            rng.next_f32() * WEAR_SIZE as f32,
        ];
        stamp(&mut map, at, radius, |texel, cover| {
            texel[3] = texel[3].max(strength * cover);
        });
    }
    map.iter()
        .flat_map(|t| {
            let signed = |v: f32| (128.0 + v * 127.0).round() as u8;
            let unsigned = |v: f32| (v * 255.0).round() as u8;
            [signed(t[0]), signed(t[1]), unsigned(t[2]), unsigned(t[3])]
        })
        .collect()
}

/// Calls `paint` with a soft coverage for each texel within `radius` of `at`,
/// wrapping round the edges.
fn stamp(
    map: &mut [[f32; 4]],
    at: [f32; 2],
    radius: f32,
    mut paint: impl FnMut(&mut [f32; 4], f32),
) {
    let reach = (radius + 1.0).ceil() as i32;
    let (cx, cy) = (at[0].floor() as i32, at[1].floor() as i32);
    let size = WEAR_SIZE as i32;
    for y in cy - reach..=cy + reach {
        for x in cx - reach..=cx + reach {
            let d = (x as f32 - at[0]).hypot(y as f32 - at[1]) / (radius + 0.5);
            if d < 1.0 {
                let i = y.rem_euclid(size) * size + x.rem_euclid(size);
                paint(&mut map[i as usize], (1.0 - d * d).powi(2));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn probe_sees_the_cockpit_the_right_way_round() {
        let head = Vec3::new(0.01, -0.03, 0.02);
        for rotation in [Quat::IDENTITY, Quat::from_rotation_z(1.1)] {
            let m = probe_projection(rotation, head);
            // Points in cockpit space, relative to the design eye point.
            let ndc = |p: Vec3| {
                let c = m * (rotation * (p - head)).extend(1.0);
                c.truncate() / c.w
            };
            let left_front = ndc(Vec3::new(0.3, -0.4, 0.9));
            assert!(left_front.x < 0.0 && left_front.y > 0.0, "{left_front}");
            // The same sum as in cockpit.frag.
            let down = PROBE_EYE_M.y + 0.4;
            assert!((left_front.x + 0.3 / down / PROBE_SPAN[0]).abs() < 1e-4);
            assert!((left_front.y - (0.9 - PROBE_EYE_M.z) / down / PROBE_SPAN[1]).abs() < 1e-4);
            // Everything from the headrest to the nose of the deck is in it.
            for p in [Vec3::new(0.40, -0.30, -0.5), Vec3::new(-0.2, -0.30, 1.25)] {
                assert!(ndc(p).abs().max_element() <= 1.0, "{p} -> {}", ndc(p));
            }
            assert!(ndc(Vec3::new(0.0, -0.9, 0.2)).z > left_front.z);
        }
    }

    #[test]
    fn wear_is_sparse_and_its_directions_match_its_strength() {
        let pixels = wear_pixels();
        let texels = pixels.as_chunks::<4>().0;
        let share = |c: usize, over: u8| {
            texels.iter().filter(|t| t[c] > over).count() as f32 / texels.len() as f32
        };
        assert!((0.02..0.30).contains(&share(2, 20)), "{}", share(2, 20));
        assert!((0.002..0.05).contains(&share(3, 40)), "{}", share(3, 40));
        for t in texels.iter().step_by(97) {
            let along = |v: u8| (f32::from(v) - 128.0) / 127.0;
            let length = along(t[0]).hypot(along(t[1]));
            assert!((length - f32::from(t[2]) / 255.0).abs() < 0.02);
            // Clean glass must decode to exactly nothing, or it glows.
            assert!(t[2] > 0 || (t[0], t[1]) == (128, 128));
        }
    }
}
