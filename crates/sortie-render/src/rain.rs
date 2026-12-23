//! Rain under thunderclouds: grey curtains from the cloud base to the ground,
//! three behind each other so that they shift against one another in passing.
//! Where it falls is decided by [`sortie_core::storms`].

use glam::{DVec2, DVec3, Mat4};
use sortie_core::storms::{StormCell, Storms};
use sortie_gl::{Gl, GlError, Program, Uniform};

use crate::atmosphere::AtmosphereUniforms;
use crate::cloud_quads::{CloudQuads, Look};
use crate::clouds::smoothstep;
use crate::scene::Scene;

const FRAG: &str = concat!(
    include_str!("../../../data/shaders/common.frag"),
    include_str!("../../../data/shaders/atmosphere.frag"),
    include_str!("../../../data/shaders/rain.frag"),
);

/// Loss of sight in the hardest rain, per metre. Less than in nature: rain
/// dims what is behind it but must not hide a jet, because it does not hide
/// one from the computer's pilots.
pub(crate) const EXTINCTION_PER_M: f32 = 0.0003;
/// Curtains are drawn up to here, metres.
const REACH_M: f64 = 48_000.0;
/// Of the curtains of a cell, the farthest first: place along the line of
/// sight and half width, both against the cell's half width.
const CURTAINS: [(f64, f64); 3] = [(0.45, 0.72), (0.0, 0.92), (-0.45, 0.72)];
/// How much of what is behind it a curtain hides.
const OPACITY: f64 = 0.80;
/// How far the wind carries the drops on their way down, metres.
const SLANT_M: f64 = 700.0;
/// The tops of the curtains lie this deep in the cloud, metres.
const INTO_CLOUD_M: f64 = 250.0;

/// The rain on the GPU.
#[derive(Debug)]
pub(crate) struct RainPass {
    program: Program,
    atmo: AtmosphereUniforms,
    u_view_proj: Uniform,
    u_gloom: Uniform,
}

impl RainPass {
    pub(crate) fn new(gl: &Gl) -> Result<Self, GlError> {
        let program = CloudQuads::program(gl, "rain", FRAG)?;
        Ok(Self {
            atmo: AtmosphereUniforms::new(&program),
            u_view_proj: program.uniform("u_view_proj"),
            u_gloom: program.uniform("u_gloom"),
            program,
        })
    }

    /// Draws all curtains in one call. `camera_m` is in the clouds' frame,
    /// and `ground_m` the height at which they end.
    pub(crate) fn draw(
        &self,
        gl: &Gl,
        quads: &mut CloudQuads,
        scene: &Scene,
        storms: &Storms,
        (camera_m, ground_m): (DVec3, f64),
        (view_proj, ground_linear): (Mat4, [f32; 3]),
    ) -> Result<(), GlError> {
        let wind = scene.clouds.wind_dir;
        for c in curtains(storms, camera_m) {
            let (top_m, foot_m) = (storms.base_m + INTO_CLOUD_M, ground_m);
            let corner = |across: f64, up: bool| {
                let blown = if up { DVec2::ZERO } else { wind * SLANT_M };
                let at = c.at_m + c.across * (across * c.half_width_m) + blown;
                let y = if up { top_m } else { foot_m };
                (DVec3::new(at.x, y, at.y) - camera_m).as_vec3()
            };
            let look = Look {
                tile: [c.pattern, 0],
                fade: c.opacity as f32,
                near: false,
            };
            quads.push(
                [
                    corner(-1.0, false),
                    corner(1.0, false),
                    corner(1.0, true),
                    corner(-1.0, true),
                ],
                look,
            );
        }
        if quads.is_empty() {
            return Ok(());
        }
        let p = &self.program;
        p.bind();
        self.atmo
            .apply(p, &scene.view, &scene.palette, ground_linear);
        p.set_mat4(&self.u_view_proj, &view_proj.to_cols_array());
        p.set_f32(&self.u_gloom, scene.clouds.weather.light_below());
        quads.draw(gl)
    }
}

/// One upright quad.
#[derive(Debug, Clone, Copy)]
struct Curtain {
    at_m: DVec2,
    /// Unit vector to the right as seen from the camera.
    across: DVec2,
    half_width_m: f64,
    opacity: f64,
    pattern: u8,
}

/// Every curtain that shows, the farthest first.
fn curtains(storms: &Storms, camera_m: DVec3) -> Vec<Curtain> {
    let here = DVec2::new(camera_m.x, camera_m.z);
    let mut cells: Vec<(f64, StormCell)> = storms
        .near(here, REACH_M)
        .map(|c| (c.at_m.distance(here), c))
        .collect();
    cells.sort_by(|a, b| b.0.total_cmp(&a.0));
    let mut out = Vec::with_capacity(cells.len() * CURTAINS.len());
    for (away_m, cell) in cells {
        let r = cell.half_width_m;
        let ahead = (cell.at_m - here) / away_m.max(1.0);
        let far = 1.0 - smoothstep(0.8 * REACH_M, REACH_M, away_m);
        for (k, (depth, width)) in (0u8..).zip(CURTAINS) {
            // Gone before the camera could cut through it; the rain round the
            // camera takes over.
            let near = smoothstep(0.5 * r, 1.2 * r, away_m + depth * r);
            let pattern = (cell.half_width_m as u32 % 61) as u8 * 3 + k;
            out.push(Curtain {
                at_m: cell.at_m + ahead * (depth * r),
                across: DVec2::new(-ahead.y, ahead.x),
                half_width_m: r * width,
                opacity: OPACITY * near * far,
                pattern,
            });
        }
    }
    out.retain(|c| c.opacity > 0.004);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn storm() -> Storms {
        Storms {
            cells: [0.0, 9_000.0, 21_000.0]
                .map(|x| StormCell {
                    at_m: DVec2::new(x, 0.0),
                    half_width_m: 3_000.0,
                })
                .to_vec(),
            side_m: 200_000.0,
            base_m: 2_000.0,
            top_m: 9_000.0,
        }
    }

    #[test]
    fn curtains_come_back_to_front_and_face_the_camera() {
        let camera = DVec3::new(-10_000.0, 1_000.0, 500.0);
        let all = curtains(&storm(), camera);
        assert_eq!(all.len(), 9);
        let here = DVec2::new(camera.x, camera.z);
        assert!(all.is_sorted_by(|a, b| a.at_m.distance(here) >= b.at_m.distance(here)));
        for c in &all {
            assert!(c.across.dot((c.at_m - here).normalize()).abs() < 1e-6);
        }
    }

    #[test]
    fn a_camera_in_the_rain_meets_no_curtain_of_that_cell() {
        let inside = curtains(&storm(), DVec3::new(10.0, 1_000.0, 0.0));
        assert!(inside.iter().all(|c| c.at_m.x > 4_000.0), "{inside:?}");
    }
}
