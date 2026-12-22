//! The map of sunlight reaching the ground, kept up to date for a moving
//! sun without a hitch or a jump.
//!
//! One RG texture holds the map for two sun directions a step apart, and the
//! shader blends between them as the sun crosses the step. The next pair,
//! which starts where this one ends, is baked on a worker thread, uploaded a
//! band at a time into a second texture, and swapped in at the end of the
//! step, when both textures look the same.

use std::sync::Arc;

use glam::{DVec2, Quat, Vec3};
use sortie_gl::{Filter, Gl, GlError, Texture2d, TextureDesc, TextureFormat, Wrap};

use crate::worker::{Job, Progress};

/// Sine of the sun elevations between which cloud and building shadows fade
/// in: 3.4 to 8 degrees. Lower, they would stretch over tens of kilometres.
const LOW_SUN: (f32, f32) = (0.06, 0.14);
/// Sun movement that starts the first pair, in radians (0.02 degrees).
const MOVED_RAD: f32 = 3.5e-4;
/// Part of a step after which the next pair is prepared.
const PREPARE_AT: f32 = 0.7;
/// Rows uploaded in one frame: half a megabyte for the largest map.
const BAND_ROWS: u32 = 128;
/// Distance from the baked window beyond which the camera has jumped.
const JUMP_M: f64 = 9_000.0;

/// Strength of cloud and building shadows for a sun `up` (sine) high.
pub fn low_sun_fade(up: f32) -> f32 {
    let t = ((up - LOW_SUN.0) / (LOW_SUN.1 - LOW_SUN.0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Bakes one map (one byte per texel, 255 = full sun) for a direction to the
/// sun and the window's north-west corner.
pub type Bake = Arc<dyn Fn(Vec3, DVec2) -> Vec<u8> + Send + Sync>;

/// What a texture holds: maps for the sun at `from` (red) and `to` (green).
#[derive(Debug, Clone, Copy, PartialEq)]
struct Pair {
    origin_m: DVec2,
    from: Vec3,
    to: Vec3,
}

/// Angle between unit vectors, accurate for small angles too.
fn angle(a: Vec3, b: Vec3) -> f32 {
    2.0 * (0.5 * (a - b).length()).min(1.0).asin()
}

/// Sun movement covered by one pair. Shadows move faster when it is low.
fn step_rad(sun: Vec3) -> f32 {
    (0.1 * sun.y.clamp(-1.0, 1.0).asin()).clamp(0.2f32.to_radians(), 1f32.to_radians())
}

impl Pair {
    fn still(sun: Vec3, origin_m: DVec2) -> Self {
        Self {
            origin_m,
            from: sun,
            to: sun,
        }
    }

    /// How far the sun has crossed this pair's step; over 1 when beyond it.
    fn progress(&self, sun: Vec3) -> f32 {
        let step = angle(self.from, self.to);
        if step == 0.0 {
            0.0
        } else {
            angle(self.from, sun) / step
        }
    }

    /// The pair to prepare next, if any, for the sun now at `sun` and the
    /// window wanted at `origin_m`.
    fn next(&self, sun: Vec3, origin_m: DVec2) -> Option<Self> {
        let moved = angle(self.from, sun);
        let axis = self.from.cross(sun).normalize_or_zero();
        let ahead = |from: Vec3| (Quat::from_axis_angle(axis, step_rad(from)) * from).normalize();
        if self.from == self.to && moved > MOVED_RAD {
            // The sun turned out to move: extend the still map along its way.
            return Some(Self {
                origin_m,
                from: self.from,
                to: ahead(self.from),
            });
        }
        if self.origin_m != origin_m {
            return Some(Self { origin_m, ..*self });
        }
        (self.progress(sun) > PREPARE_AT).then(|| Self {
            origin_m,
            from: self.to,
            to: ahead(self.to),
        })
    }

    /// True if this pair is of no use for `sun`.
    fn is_far_from(&self, sun: Vec3) -> bool {
        angle(self.from, sun) > angle(self.from, self.to) + 2.0 * step_rad(sun)
    }
}

/// The next pair on its way to the GPU.
#[derive(Debug)]
struct Upload {
    pair: Pair,
    texels: Vec<u8>,
    rows_done: u32,
}

/// The sunlight map and its successor.
pub struct SunMap {
    bake: Bake,
    size: u32,
    extent_m: f64,
    front: Option<(Texture2d, Pair)>,
    back: Option<Texture2d>,
    job: Option<(Pair, Job<Vec<u8>>)>,
    upload: Option<Upload>,
    blend: f32,
}

impl std::fmt::Debug for SunMap {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SunMap")
            .field("size", &self.size)
            .field("extent_m", &self.extent_m)
            .field("front", &self.front)
            .finish_non_exhaustive()
    }
}

fn interleave(a: &[u8], b: &[u8]) -> Vec<u8> {
    a.iter().zip(b).flat_map(|(&a, &b)| [a, b]).collect()
}

fn bake_pair(bake: &Bake, pair: &Pair) -> Vec<u8> {
    let from = bake(pair.from, pair.origin_m);
    if pair.from == pair.to {
        return interleave(&from, &from);
    }
    interleave(&from, &bake(pair.to, pair.origin_m))
}

impl SunMap {
    /// A `size` square map over `extent_m` metres, filled by `bake`.
    pub fn new(size: u32, extent_m: f64, bake: Bake) -> Self {
        Self {
            bake,
            size,
            extent_m,
            front: None,
            back: None,
            job: None,
            upload: None,
            blend: 0.0,
        }
    }

    fn texture(&self, gl: &Gl, texels: Option<&[u8]>) -> Result<Texture2d, GlError> {
        gl.create_texture_2d(&TextureDesc {
            width: self.size,
            height: self.size,
            format: TextureFormat::Rg8,
            filter: Filter::Linear,
            wrap: Wrap::Clamp,
            anisotropy: 1.0,
            data: texels,
        })
    }

    /// Follows the sun and the window. Only the first call, a jump of the
    /// camera or a jump of the sun bakes on this thread. With `wait`, work
    /// for this frame is finished before returning.
    pub fn update(
        &mut self,
        gl: &Gl,
        sun: Vec3,
        origin_m: DVec2,
        wait: bool,
    ) -> Result<(), GlError> {
        let usable = self.front.as_ref().is_some_and(|(_, p)| {
            // With the sun down there is no light for a wrong shadow to show.
            let sun_ok = !p.is_far_from(sun) || sun.y < 0.0;
            sun_ok && (p.origin_m - origin_m).length() < JUMP_M
        });
        if !usable {
            let started = std::time::Instant::now();
            let pair = Pair::still(sun, origin_m);
            let texels = bake_pair(&self.bake, &pair);
            self.job = None;
            self.upload = None;
            self.blend = 0.0;
            let texture = match self.front.take() {
                Some((t, _)) => {
                    t.update_sub_image(0, 0, self.size, self.size, &texels)?;
                    t
                }
                None => self.texture(gl, Some(&texels))?,
            };
            self.front = Some((texture, pair));
            tracing::info!("sun map baked in {} ms", started.elapsed().as_millis());
            return Ok(());
        }
        self.advance(gl, sun, origin_m, wait)?;
        if let Some((_, pair)) = &self.front {
            self.blend = pair.progress(sun).min(1.0);
        }
        Ok(())
    }

    fn advance(&mut self, gl: &Gl, sun: Vec3, origin_m: DVec2, wait: bool) -> Result<(), GlError> {
        let Some((_, front)) = &self.front else {
            return Ok(());
        };
        let front = *front;
        // Prepared for a window the camera has left since.
        if self
            .upload
            .as_ref()
            .is_some_and(|u| u.pair.origin_m != origin_m)
        {
            self.upload = None;
        }
        if let Some((pair, job)) = &self.job {
            match job.poll(wait) {
                Progress::Running => {}
                Progress::Done(texels) => {
                    self.upload = Some(Upload {
                        pair: *pair,
                        texels,
                        rows_done: 0,
                    });
                    self.job = None;
                }
                Progress::Failed => self.job = None,
            }
        }
        if self.job.is_none()
            && self.upload.is_none()
            && sun.y > -0.05
            && let Some(pair) = if front.is_far_from(sun) {
                Some(Pair::still(sun, origin_m))
            } else {
                front.next(sun, origin_m)
            }
        {
            let bake = self.bake.clone();
            let job = Job::start(move || bake_pair(&bake, &pair));
            self.job = Some((pair, job));
            if wait {
                return self.advance(gl, sun, origin_m, wait);
            }
        }
        if self.back.is_none() && self.upload.is_some() {
            self.back = Some(self.texture(gl, None)?);
        }
        let (Some(up), Some(back)) = (&mut self.upload, &self.back) else {
            return Ok(());
        };
        while up.rows_done < self.size {
            let rows = BAND_ROWS.min(self.size - up.rows_done);
            let pitch = self.size as usize * 2;
            let start = up.rows_done as usize * pitch;
            let band = &up.texels[start..start + rows as usize * pitch];
            back.update_sub_image(0, up.rows_done, self.size, rows, band)?;
            up.rows_done += rows;
            if !wait {
                break;
            }
        }
        // A pair that continues the step waits for its end; one for the same
        // step (new window) or a jump goes in at once.
        let continues = up.pair.from == front.to && front.from != front.to;
        if up.rows_done == self.size && (!continues || front.progress(sun) >= 1.0) {
            let pair = up.pair;
            self.upload = None;
            if let (Some(new), Some((old, _))) = (self.back.take(), self.front.take()) {
                self.back = Some(old);
                self.front = Some((new, pair));
            }
        }
        Ok(())
    }

    /// The texture and its world rect with the blend between its channels:
    /// `[origin_x, origin_z, 1/extent_m, blend]`.
    pub fn current(&self) -> Option<(&Texture2d, [f32; 4])> {
        self.front.as_ref().map(|(tex, pair)| {
            (
                tex,
                [
                    pair.origin_m.x as f32,
                    pair.origin_m.y as f32,
                    (1.0 / self.extent_m) as f32,
                    self.blend,
                ],
            )
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::camera::direction;

    fn sun(azimuth_deg: f32, elevation_deg: f32) -> Vec3 {
        Vec3::from_array(direction(
            azimuth_deg.to_radians(),
            elevation_deg.to_radians(),
        ))
    }

    #[test]
    fn a_still_sun_never_asks_for_work() {
        let p = Pair::still(sun(80.0, 30.0), DVec2::ZERO);
        assert_eq!(p.next(sun(80.0, 30.0), DVec2::ZERO), None);
        assert_eq!(p.progress(sun(80.0, 30.0)), 0.0);
    }

    #[test]
    fn pairs_follow_a_moving_sun_and_join_up() {
        // About three hours of a rising sun, 12 seconds at a time.
        let at = |i: i32| sun(70.0 + 0.04 * i as f32, 4.0 + 0.04 * i as f32);
        let mut pair = Pair::still(at(0), DVec2::ZERO);
        let mut swaps = 0;
        for i in 1..900 {
            let now = at(i);
            assert!(!pair.is_far_from(now), "{i}");
            if let Some(next) = pair.next(now, DVec2::ZERO) {
                let first = pair.from == pair.to;
                assert_eq!(next.from, pair.to);
                if first || pair.progress(now) >= 1.0 {
                    pair = next;
                    swaps += 1;
                    // The blend carries on from where the last pair ended.
                    assert!(pair.progress(now) < 0.3, "{}", pair.progress(now));
                }
            }
            // The predicted path stays on the real one.
            let along = pair.from.lerp(pair.to, pair.progress(now).min(1.0));
            assert!(angle(along.normalize(), now) < 0.1f32.to_radians(), "{i}");
        }
        assert!(swaps > 25, "{swaps}");
    }

    #[test]
    fn a_new_window_keeps_the_suns() {
        let p = Pair {
            origin_m: DVec2::ZERO,
            from: sun(80.0, 30.0),
            to: sun(81.0, 30.5),
        };
        let moved = DVec2::new(4_096.0, 0.0);
        let next = p.next(sun(80.2, 30.1), moved).expect("a new window");
        assert_eq!((next.from, next.to, next.origin_m), (p.from, p.to, moved));
    }

    #[test]
    fn shadows_fade_out_before_the_sun_sets() {
        assert_eq!(low_sun_fade(0.05), 0.0);
        assert_eq!(low_sun_fade(24f32.to_radians().sin()), 1.0);
        assert!(low_sun_fade(0.10) > 0.4 && low_sun_fade(0.10) < 0.6);
    }
}
