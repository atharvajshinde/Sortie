//! Cameras of the jet: a second, small picture of the world that the cockpit
//! shows on a screen or on the HUD.
//!
//! The picture is drawn by the passes of the world, without sky, clouds and
//! effects, a few times a second. It is read back some frames later, so that
//! nothing has to wait for the graphics card.

use sortie_gl::{Gl, GlError, RenderTarget};

use crate::avionics::CameraLook;

/// Width and height of the picture.
pub const PICTURE: usize = 128;
/// Frames from one picture to the next, and until one is read.
const EVERY: u8 = 6;
const READ_AFTER: u8 = 3;

/// Brightness of every point of a picture, top row first, as wide as the
/// darkest and the brightest of them allow.
#[derive(Debug, Clone)]
pub(crate) struct Picture(Vec<u8>);

impl Picture {
    fn of(rgba: &[u8]) -> Self {
        let mut grey: Vec<u8> = (rgba.as_chunks::<4>().0.iter())
            .map(|p| {
                let [r, g, b] = [p[0], p[1], p[2]].map(u32::from);
                ((r * 54 + g * 183 + b * 19) >> 8) as u8
            })
            .collect();
        let (lo, hi) = (grey.iter()).fold((255, 0), |(lo, hi), v| (*v.min(&lo), *v.max(&hi)));
        // Never so much that noise fills a dark picture.
        let wide = u32::from(hi.saturating_sub(lo)).max(24);
        for v in &mut grey {
            *v = (u32::from(*v - lo) * 255 / wide) as u8;
        }
        Self(grey)
    }

    /// The point at `x` across and `y` down, each `0.0..1.0`.
    pub fn at(&self, x: f32, y: f32) -> u8 {
        let place = |v: f32| ((v.max(0.0) * PICTURE as f32) as usize).min(PICTURE - 1);
        self.0
            .get(place(y) * PICTURE + place(x))
            .copied()
            .unwrap_or(0)
    }
}

/// One camera with its last picture.
#[derive(Debug, Default)]
pub(crate) struct SensorCamera {
    target: Option<RenderTarget>,
    pub picture: Option<Picture>,
    /// Frames since the last picture was drawn, while it is not read yet.
    age: Option<u8>,
    wait: u8,
}

impl SensorCamera {
    /// It is switched off.
    pub fn stop(&mut self) {
        (self.picture, self.age, self.wait) = (None, None, 0);
    }

    /// Lets it look for one frame. `draw` draws the world into what is bound.
    /// With `now` the picture is there at once.
    pub fn step<E: From<GlError>>(
        &mut self,
        gl: &Gl,
        look: &CameraLook,
        now: bool,
        draw: impl FnOnce(&CameraLook) -> Result<(), E>,
    ) -> Result<(), E> {
        if let Some(age) = &mut self.age {
            *age += 1;
            if *age >= READ_AFTER {
                self.read(gl)?;
            }
        }
        self.wait = self.wait.saturating_sub(1);
        if self.wait > 0 && !now {
            return Ok(());
        }
        if self.target.is_none() {
            self.target = Some(gl.create_render_target(PICTURE as u32, PICTURE as u32)?);
        }
        let before = gl.current_target();
        gl.bind_render_target(self.target.as_ref());
        let drawn = draw(look);
        gl.restore_target(before);
        drawn?;
        (self.age, self.wait) = (Some(0), EVERY);
        if now {
            self.read(gl)?;
        }
        Ok(())
    }

    fn read(&mut self, gl: &Gl) -> Result<(), GlError> {
        self.age = None;
        let before = gl.current_target();
        gl.bind_render_target(self.target.as_ref());
        let image = gl.read_pixels_rgba(PICTURE as u32, PICTURE as u32);
        gl.restore_target(before);
        self.picture = Some(Picture::of(&image?.pixels));
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_dim_picture_is_spread_but_a_black_one_stays_black() {
        let paint = |f: fn(usize) -> u8| {
            let points = (0..PICTURE * PICTURE).flat_map(|i| [f(i % PICTURE); 4]);
            Picture::of(&points.collect::<Vec<u8>>())
        };
        let dim = paint(|x| 20 + (x / 2) as u8);
        assert_eq!(dim.at(0.0, 0.5), 0);
        assert!(dim.at(0.999, 0.5) > 240);
        let black = paint(|_| 3);
        assert_eq!(black.at(0.5, 0.5), 0);
        // Places beside it are its edge.
        assert_eq!(dim.at(-1.0, 2.0), dim.at(0.0, 0.99));
    }
}
