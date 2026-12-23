//! What the sky shows once the sun is gone: the stars at their true places,
//! the moon with its phase and, on High, the Milky Way. All of it adds light
//! to the finished sky, before the clouds are drawn over it.

use glam::{DMat3, DVec3, Mat4, Vec3};
use sortie_core::night::NightSky;
use sortie_gl::{
    AttribKind, BlendMode, Buffer, BufferKind, BufferUsage, CullMode, DepthMode, Gl, GlError,
    Program, ProgramDesc, Uniform, VertexArray, VertexAttribute,
};

use crate::air::AirLight;
use crate::atmosphere::QualityTier;
use crate::scene::Scene;

const STARS_VERT: &str = include_str!("../../../data/shaders/stars.vert");
const STARS_FRAG: &str = include_str!("../../../data/shaders/stars.frag");
const MOON_VERT: &str = include_str!("../../../data/shaders/moon.vert");
const MOON_FRAG: &str = include_str!("../../../data/shaders/moon.frag");
const MILKY_WAY_VERT: &str = include_str!("../../../data/shaders/fullscreen.vert");
const MILKY_WAY_FRAG: &str = include_str!("../../../data/shaders/milky_way.frag");
/// Right ascension, declination, V magnitude and B - V, brightest first;
/// made by `tools/stars/fetch.mjs`.
const CATALOGUE: &str = include_str!("../../../data/sky/stars.csv");

/// Faintest stars drawn on Potato; there are some 1,200 up to here.
const POTATO_FAINTEST: f32 = 4.8;
/// Bytes per vertex: direction and magnitude as four u16, colour and corner.
const STRIDE: usize = 12;
const CORNERS: [u8; 6] = [0, 1, 2, 2, 1, 3];
/// Magnitudes are stored in thousandths, counted from here.
const BRIGHTEST: f32 = -2.0;

#[derive(Debug, Clone, Copy, PartialEq)]
struct Star {
    /// Unit vector in the axes of the catalogue.
    dir: DVec3,
    magnitude: f32,
    color: [f32; 3],
}

/// Colour of starlight by its B - V index, from blue to orange. Stronger
/// than the eye sees it, as in long exposures.
fn star_color(b_minus_v: f32) -> [f32; 3] {
    const STOPS: [(f32, [f32; 3]); 7] = [
        (-0.4, [0.61, 0.70, 1.0]),
        (0.0, [0.79, 0.85, 1.0]),
        (0.3, [0.93, 0.95, 1.0]),
        (0.6, [1.0, 0.96, 0.90]),
        (1.0, [1.0, 0.85, 0.68]),
        (1.5, [1.0, 0.72, 0.48]),
        (2.0, [1.0, 0.55, 0.30]),
    ];
    let mut color = STOPS[0].1;
    for w in STOPS.windows(2) {
        let ((x0, a), (x1, b)) = (w[0], w[1]);
        if b_minus_v >= x0 {
            let t = ((b_minus_v - x0) / (x1 - x0)).min(1.0);
            color = std::array::from_fn(|i| a[i] + (b[i] - a[i]) * t);
        }
    }
    color
}

fn catalogue() -> impl Iterator<Item = Star> {
    CATALOGUE.lines().filter_map(|line| {
        let mut fields = line.split(',').map(|f| f.parse::<f64>().ok());
        let mut next = || fields.next().flatten();
        let (ra, dec) = (next()?.to_radians(), next()?.to_radians());
        let (magnitude, b_minus_v) = (next()? as f32, next()? as f32);
        Some(Star {
            dir: DVec3::new(dec.cos() * ra.cos(), dec.cos() * ra.sin(), dec.sin()),
            magnitude,
            color: star_color(b_minus_v),
        })
    })
}

/// Six corners for each star.
fn star_vertices(stars: impl Iterator<Item = Star>) -> Vec<u8> {
    let mut out = Vec::new();
    for s in stars {
        let place = s
            .dir
            .to_array()
            .map(|v| ((v * 0.5 + 0.5) * 65_535.0).round() as u16);
        let magnitude = ((s.magnitude - BRIGHTEST) * 1_000.0).round() as u16;
        let color = s.color.map(|c| (c * 255.0).round() as u8);
        for corner in CORNERS {
            for v in place {
                out.extend(v.to_ne_bytes());
            }
            out.extend(magnitude.to_ne_bytes());
            out.extend(color);
            out.push(corner);
        }
    }
    out
}

/// Turns catalogue directions into galactic ones: x to the centre of the
/// galaxy, z to its north pole (IAU 1958, for the equinox of 2000).
fn galactic() -> DMat3 {
    let towards = |ra: f64, dec: f64| {
        let (ra, dec) = (ra.to_radians(), dec.to_radians());
        DVec3::new(dec.cos() * ra.cos(), dec.cos() * ra.sin(), dec.sin())
    };
    let pole = towards(192.859_5, 27.128_3);
    let centre = towards(266.405, -28.936_2);
    let side = pole.cross(centre).normalize();
    DMat3::from_cols(side.cross(pole), side, pole).transpose()
}

#[derive(Debug)]
struct Stars {
    program: Program,
    u_view_proj: Uniform,
    u_sky: Uniform,
    u_limit: Uniform,
    u_depth: Uniform,
    u_horizon_y: Uniform,
    u_pixel: Uniform,
    u_time_s: Uniform,
    u_gain: Uniform,
    vao: VertexArray,
    _vbo: Buffer,
    vertices: usize,
}

#[derive(Debug)]
struct Moon {
    program: Program,
    u_view_proj: Uniform,
    u_moon_dir: Uniform,
    u_right: Uniform,
    u_up: Uniform,
    u_lit_from: Uniform,
    u_level: Uniform,
    u_horizon_y: Uniform,
}

#[derive(Debug)]
struct MilkyWay {
    program: Program,
    u_tan_half_fov: Uniform,
    u_cam_right: Uniform,
    u_cam_up: Uniform,
    u_cam_forward: Uniform,
    u_galaxy: Uniform,
    u_level: Uniform,
    u_horizon_y: Uniform,
}

/// Draws the night over the sky.
#[derive(Debug)]
pub struct NightPass {
    stars: Stars,
    moon: Moon,
    milky_way: Option<MilkyWay>,
    empty: VertexArray,
    /// Against the smoothing of edges, which Potato does without.
    star_gain: f32,
}

impl NightPass {
    /// Compiles the programs and uploads the stars `tier` shows.
    pub fn new(gl: &Gl, tier: QualityTier) -> Result<Self, GlError> {
        let faintest = match tier {
            QualityTier::Potato => POTATO_FAINTEST,
            _ => f32::INFINITY,
        };
        let vertices = star_vertices(catalogue().take_while(|s| s.magnitude <= faintest));
        let mut vbo = gl.create_buffer(BufferKind::Vertex, BufferUsage::Static)?;
        vbo.upload(&vertices)?;
        let attribute = |location, kind, offset| VertexAttribute {
            location,
            components: 4,
            kind,
            offset,
        };
        let vao = gl.create_vertex_array(
            &vbo,
            None,
            STRIDE,
            &[
                attribute(0, AttribKind::U16, 0),
                attribute(1, AttribKind::U8, 8),
            ],
        )?;
        let program = gl.create_program(&ProgramDesc {
            label: "stars",
            vertex: STARS_VERT,
            fragment: STARS_FRAG,
            attributes: &[(0, "a_star"), (1, "a_look")],
            fragment_output: "frag_color",
        })?;
        let stars = Stars {
            u_view_proj: program.uniform("u_view_proj"),
            u_sky: program.uniform("u_sky"),
            u_limit: program.uniform("u_limit"),
            u_depth: program.uniform("u_depth"),
            u_horizon_y: program.uniform("u_horizon_y"),
            u_pixel: program.uniform("u_pixel"),
            u_time_s: program.uniform("u_time_s"),
            u_gain: program.uniform("u_gain"),
            program,
            vao,
            _vbo: vbo,
            vertices: vertices.len() / STRIDE,
        };
        let program = gl.create_program(&ProgramDesc {
            label: "moon",
            vertex: MOON_VERT,
            fragment: MOON_FRAG,
            attributes: &[],
            fragment_output: "frag_color",
        })?;
        let moon = Moon {
            u_view_proj: program.uniform("u_view_proj"),
            u_moon_dir: program.uniform("u_moon_dir"),
            u_right: program.uniform("u_right"),
            u_up: program.uniform("u_up"),
            u_lit_from: program.uniform("u_lit_from"),
            u_level: program.uniform("u_level"),
            u_horizon_y: program.uniform("u_horizon_y"),
            program,
        };
        let milky_way = if tier == QualityTier::High {
            let program = gl.create_program(&ProgramDesc {
                label: "milky-way",
                vertex: MILKY_WAY_VERT,
                fragment: MILKY_WAY_FRAG,
                attributes: &[],
                fragment_output: "frag_color",
            })?;
            Some(MilkyWay {
                u_tan_half_fov: program.uniform("u_tan_half_fov"),
                u_cam_right: program.uniform("u_cam_right"),
                u_cam_up: program.uniform("u_cam_up"),
                u_cam_forward: program.uniform("u_cam_forward"),
                u_galaxy: program.uniform("u_galaxy"),
                u_level: program.uniform("u_level"),
                u_horizon_y: program.uniform("u_horizon_y"),
                program,
            })
        } else {
            None
        };
        Ok(Self {
            stars,
            moon,
            milky_way,
            empty: gl.create_empty_vertex_array()?,
            star_gain: if tier == QualityTier::Potato {
                1.0
            } else {
                1.4
            },
        })
    }

    /// Adds stars, moon and Milky Way to the pixels that show the sky.
    /// `sun_dir` is where the sun is, even below the horizon: it lights the
    /// moon. `size` is that of the picture in pixels.
    pub fn draw(
        &self,
        gl: &Gl,
        scene: &Scene,
        view_proj: Mat4,
        sun_dir: Vec3,
        size: (u32, u32),
    ) -> Result<(), GlError> {
        let light = &scene.palette.light;
        gl.set_blend(BlendMode::Additive);
        gl.set_depth(DepthMode::TestOnly);
        gl.set_cull(CullMode::None);
        let view_proj = view_proj.to_cols_array();
        if let Some(m) = &self.milky_way
            && light.milky_way() > 0.0
        {
            let p = &m.program;
            p.bind();
            let tan = (scene.view.vertical_fov_rad * 0.5).tan();
            p.set_vec2(&m.u_tan_half_fov, [tan * scene.view.aspect, tan]);
            p.set_vec3(&m.u_cam_right, scene.view.camera.right);
            p.set_vec3(&m.u_cam_up, scene.view.camera.up);
            p.set_vec3(&m.u_cam_forward, scene.view.camera.forward);
            let to_galaxy = galactic() * scene.night.from_catalogue.transpose();
            p.set_mat4(&m.u_galaxy, &rotation(to_galaxy));
            p.set_f32(&m.u_level, light.milky_way());
            p.set_f32(&m.u_horizon_y, light.horizon_y);
            gl.draw_triangles(&self.empty, 0, 3)?;
        }
        if light.faintest_star > BRIGHTEST {
            let s = &self.stars;
            let p = &s.program;
            p.bind();
            p.set_mat4(&s.u_view_proj, &view_proj);
            p.set_mat4(&s.u_sky, &rotation(scene.night.from_catalogue));
            p.set_f32(&s.u_limit, light.faintest_star);
            p.set_vec3(&s.u_depth, zenith_depth(light));
            p.set_f32(&s.u_horizon_y, light.horizon_y);
            let (w, h) = (size.0.max(1) as f32, size.1.max(1) as f32);
            // Stars grow with the picture, but never below a pixel.
            let grown = (h / 1_080.0).max(1.0);
            p.set_vec2(&s.u_pixel, [2.0 * grown / w, 2.0 * grown / h]);
            // Wrapped so that the twinkling keeps its precision.
            p.set_f32(&s.u_time_s, scene.time_s.rem_euclid(512.0));
            p.set_f32(&s.u_gain, self.star_gain);
            gl.draw_triangles(&s.vao, 0, s.vertices)?;
        }
        if light.moon.iter().any(|c| *c > 0.002) {
            let m = &self.moon;
            let p = &m.program;
            p.bind();
            let dir = scene.night.moon_dir;
            let (right, up) = moon_axes(&scene.night);
            p.set_mat4(&m.u_view_proj, &view_proj);
            p.set_vec3(&m.u_moon_dir, dir.as_vec3().to_array());
            p.set_vec3(&m.u_right, right.to_array());
            p.set_vec3(&m.u_up, up.to_array());
            p.set_vec3(&m.u_lit_from, sun_dir.to_array());
            p.set_vec3(&m.u_level, light.moon);
            p.set_f32(&m.u_horizon_y, light.horizon_y);
            gl.draw_triangles(&self.empty, 0, 3)?;
        }
        Ok(())
    }
}

fn rotation(m: DMat3) -> [f32; 16] {
    Mat4::from_mat3(m.as_mat3()).to_cols_array()
}

/// Optical depth of the air straight above the camera.
fn zenith_depth(light: &AirLight) -> [f32; 3] {
    let [clean, haze] = light.inv_scale_height;
    light
        .rayleigh_per_m
        .map(|r| r / clean + light.haze_per_m / haze)
}

/// Right and up on the moon's disc as we see it. Its north pole leans at
/// most 24 degrees from ours, which is left out.
fn moon_axes(night: &NightSky) -> (Vec3, Vec3) {
    let north = night.from_catalogue * DVec3::Z;
    let right = night.moon_dir.cross(north).normalize_or(DVec3::X);
    (right.as_vec3(), right.cross(night.moon_dir).as_vec3())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_line_of_the_catalogue_is_a_star() {
        let stars: Vec<Star> = catalogue().collect();
        assert_eq!(stars.len(), CATALOGUE.lines().count());
        assert!(stars.len() > 8_000);
        assert!(stars.windows(2).all(|w| w[0].magnitude <= w[1].magnitude));
        for s in &stars {
            assert!((s.dir.length() - 1.0).abs() < 1e-9);
            assert!((BRIGHTEST..=6.5).contains(&s.magnitude));
        }
        // Potato's share of them stays small.
        let bright = stars.iter().filter(|s| s.magnitude <= POTATO_FAINTEST);
        assert!((800..1_500).contains(&bright.count()));
    }

    #[test]
    fn the_great_bear_is_there() {
        let stars: Vec<Star> = catalogue().collect();
        // Right ascension and declination of its seven bright stars.
        for (ra, dec) in [
            (165.93, 61.75),
            (165.46, 56.38),
            (178.46, 53.69),
            (183.86, 57.03),
            (193.51, 55.96),
            (200.98, 54.93),
            (206.89, 49.31),
        ] {
            let (ra, dec): (f64, f64) = (f64::to_radians(ra), f64::to_radians(dec));
            let at = DVec3::new(dec.cos() * ra.cos(), dec.cos() * ra.sin(), dec.sin());
            let near = |s: &&Star| s.magnitude < 3.5 && s.dir.distance(at) < 0.001;
            assert!(stars.iter().any(|s| near(&s)), "{ra} {dec}");
        }
    }

    #[test]
    fn stars_pack_without_loss_that_shows() {
        let s = Star {
            dir: DVec3::new(0.36, -0.48, 0.8),
            magnitude: -1.46,
            color: star_color(0.0),
        };
        let bytes = star_vertices(std::iter::once(s));
        assert_eq!(bytes.len(), 6 * STRIDE);
        let at = |i: usize| f64::from(u16::from_ne_bytes([bytes[i], bytes[i + 1]]));
        let dir = DVec3::new(at(0), at(2), at(4)) / 65_535.0 * 2.0 - 1.0;
        // Half a minute of arc is a tenth of a pixel.
        assert!(dir.distance(s.dir) < 1.4e-4);
        assert!((at(6) / 1_000.0 + f64::from(BRIGHTEST) + 1.46).abs() < 1e-3);
    }

    #[test]
    fn hot_stars_are_blue_and_cool_ones_orange() {
        let (rigel, betelgeuse) = (star_color(-0.03), star_color(1.85));
        assert!(rigel[2] > rigel[0] && betelgeuse[0] > 1.8 * betelgeuse[2]);
        assert_eq!(star_color(9.0), star_color(2.0));
        assert_eq!(star_color(-3.0), star_color(-0.4));
    }

    #[test]
    fn the_galaxy_lies_where_it_should() {
        let g = galactic();
        assert!((g.determinant() - 1.0).abs() < 1e-6);
        // Deneb: galactic longitude 84.3, latitude 2.0 degrees.
        let (ra, dec) = (310.358_f64.to_radians(), 45.28_f64.to_radians());
        let deneb = g * DVec3::new(dec.cos() * ra.cos(), dec.cos() * ra.sin(), dec.sin());
        assert!((deneb.y.atan2(deneb.x).to_degrees() - 84.28).abs() < 0.05);
        assert!((deneb.z.asin().to_degrees() - 2.0).abs() < 0.05);
    }

    #[test]
    fn the_moon_stands_upright_on_its_axes() {
        let night = NightSky {
            moon_dir: DVec3::new(0.0, 0.6, 0.8),
            ..NightSky::default()
        };
        // South at 37 degrees, with the pole star overhead: right is west.
        let (right, up) = moon_axes(&night);
        assert!(right.distance(Vec3::NEG_X) < 1e-6);
        assert!(up.y > 0.79);
    }
}
