//! Shadows of people in their own shape, on Medium and High.
//!
//! Everybody near the camera is flattened onto the ground along the light of
//! the sun, the moon or the strongest lamp, whichever leaves the darker
//! shadow, and drawn into a cell of one mask. One patch of ground for each
//! then darkens the picture by its cell. That is two draws for all of them.
//! The coarse meshes do: their outline is within a centimetre or two.

use glam::{Mat4, Vec2, Vec3};
use sortie_gl::{
    AttribKind, BlendMode, CullMode, DepthMode, Gl, GlError, Program, ProgramDesc, RenderTarget,
    Texture2d, Uniform, VertexAttribute, Viewport,
};

use super::{Joint, PersonInstance, Rigid, Stream, in_view_within};
use crate::atmosphere::QualityTier;
use crate::near_lamps::Lamps;
use crate::scene::Scene;
use crate::shaders;
use crate::sun_map::low_sun_fade;
use crate::sun_shadow::ShadowFrame;
use sortie_assets::PersonMesh;

/// Cells of the mask along each side.
const CELLS: usize = 4;
/// Height of the patches above the ground, against flicker.
const LIFT_M: f32 = 0.014;
/// Half the angle under which the sun is seen, and what a bank of flood
/// lights 4 m wide has at 30 m: both blur a shadow by the way behind the body.
const SUN_BLUR: f32 = 0.0093;
const LAMP_BLUR: f32 = 0.06;
/// Shadows this many times longer than the body begin to fade, and are gone.
const LONG: (f32, f32) = (6.0, 11.0);
/// What the ground makes of the sun and of the sky, and what High does to
/// both (`terrain.frag`).
const GROUND_KEY: f32 = 1.18;
const GROUND_FILL: Vec3 = Vec3::new(0.78, 0.86, 1.02);
const HIGH_BALANCE: (f32, f32) = (1.14, 0.86);
/// Colour of light concrete, which most shadows fall on.
const CONCRETE: f32 = 0.27;
/// Bytes for each corner of a patch.
const PATCH_STRIDE: usize = 60;
/// Lighter than this nobody sees it.
const FAINTEST: f32 = 0.02;

/// What else decides about a shadow.
pub(crate) struct ShadowLight<'a> {
    pub lamps: &'a Lamps,
    /// Share of the sun that passes the clouds, at a camera-relative place.
    pub sunlight: &'a dyn Fn(Vec3) -> f32,
    /// Share of the sun that buildings and parked jets leave there.
    pub open: &'a dyn Fn(Vec3) -> f32,
    /// The nearest jet as the sun sees it.
    pub jet: Option<(&'a Texture2d, ShadowFrame)>,
}

/// What a shadow falls from.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Source {
    /// Unit vector towards it.
    Far(Vec3),
    /// Its place from the person's feet, metres.
    Lamp(Vec3),
}

impl Source {
    /// Where the shadow of `p` (from the feet) falls on level ground.
    fn on_ground(self, p: Vec3) -> Vec2 {
        let y = p.y.max(0.0);
        match self {
            Self::Far(to) => Vec2::new(p.x, p.z) - Vec2::new(to.x, to.z) * (y / to.y),
            Self::Lamp(at) => {
                let k = at.y / (at.y - y).max(0.2);
                Vec2::new(at.x, at.z) + Vec2::new(p.x - at.x, p.z - at.z) * k
            }
        }
    }

    /// Direction in which the shadow runs, and its length for each metre of
    /// height.
    fn run(self) -> (Vec2, f32) {
        let (flat, up) = match self {
            Self::Far(to) => (Vec2::new(-to.x, -to.z), to.y),
            Self::Lamp(at) => (Vec2::new(-at.x, -at.z), at.y - 1.0),
        };
        let long = flat.length() / up.max(1e-3);
        (flat.try_normalize().unwrap_or(Vec2::Y), long)
    }

    fn blur(self) -> f32 {
        match self {
            Self::Far(_) => SUN_BLUR,
            Self::Lamp(_) => LAMP_BLUR,
        }
    }
}

/// A see-through patch over the ground.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Shade {
    color: Vec3,
    opacity: f32,
}

/// The patch that turns ground lit by `with` into ground lit by `without`.
/// The picture holds sRGB values, hence the roots. What is left of a clear
/// day is the blue light of the sky, so the patch has a colour.
fn shade(with: Vec3, without: Vec3) -> Shade {
    let shown = |v: Vec3| (v * CONCRETE).max(Vec3::ZERO).powf(1.0 / 2.2);
    let (lit, dark) = (shown(with), shown(without.min(with)));
    if lit.min_element() <= 0.0 {
        return Shade {
            color: Vec3::ZERO,
            opacity: 0.0,
        };
    }
    let opacity = 1.0 - (dark / lit).min_element().min(1.0);
    let color = (dark - lit * (1.0 - opacity)) / opacity.max(1e-3);
    Shade {
        color: color.clamp(Vec3::ZERO, Vec3::ONE),
        opacity,
    }
}

/// What level ground gets from a sun `up` (sine) high, and from the sky.
fn daylight(tier: QualityTier, sun: [f32; 3], sky: [f32; 3], up: f32) -> (Vec3, Vec3) {
    let balance = match tier {
        QualityTier::High => HIGH_BALANCE,
        _ => (1.0, 1.0),
    };
    (
        Vec3::from(sun) * (GROUND_KEY * balance.0 * up.max(0.0)),
        Vec3::from(sky) * GROUND_FILL * balance.1,
    )
}

/// Colour and opacity of the patch that is a shadow in sunlight alone.
pub(crate) fn sun_patch(tier: QualityTier, sun: [f32; 3], sky: [f32; 3], up: f32) -> [f32; 4] {
    let (key, fill) = daylight(tier, sun, sky, up);
    let s = shade(key + fill, fill);
    let long = (1.0 - up * up).max(0.0).sqrt() / up.max(1e-3);
    let short = ((LONG.1 - long) / (LONG.1 - LONG.0)).clamp(0.0, 1.0);
    s.color
        .extend(s.opacity * low_sun_fade(up) * short)
        .to_array()
}

/// The light whose loss shows most at the feet of somebody, and the patch
/// that their shadow is.
fn source_for(
    tier: QualityTier,
    feet: Vec3,
    scene: &Scene,
    light: &ShadowLight<'_>,
) -> Option<(Source, Shade)> {
    let air = &scene.palette.light;
    let sun = Vec3::from_array(scene.view.sun_dir);
    let share = low_sun_fade(sun.y);
    let open = if share > 0.0 {
        share * (light.sunlight)(feet) * (light.open)(feet)
    } else {
        0.0
    };
    let (key, fill) = daylight(tier, air.sun, air.sky_ambient, sun.y);
    let lamp = light.lamps.shadow_lamp(feet);
    let lamps = lamp.map_or(Vec3::ZERO, |l| l.with);
    let mut by_sun = shade(key + fill + lamps, fill + lamps);
    by_sun.opacity *= open;
    let by_lamp = lamp.map(|l| shade(key + fill + l.with, key + fill + l.without));
    let (source, mut most, other) = match (lamp, by_lamp) {
        (Some(l), Some(by)) if by.opacity > by_sun.opacity => {
            (Source::Lamp(l.at_rel_m - feet), by, by_sun.opacity)
        }
        _ => (Source::Far(sun), by_sun, by_lamp.map_or(0.0, |b| b.opacity)),
    };
    let long = source.run().1;
    // Where both are alike neither shows, so that they change over unseen.
    let sure = ((1.0 - other / most.opacity.max(1e-6)) / 0.15).clamp(0.0, 1.0);
    most.opacity *= sure * ((LONG.1 - long) / (LONG.1 - LONG.0)).clamp(0.0, 1.0);
    (most.opacity > FAINTEST).then_some((source, most))
}

/// How far away shadows end, metres.
fn range_m(tier: QualityTier) -> f32 {
    match tier {
        QualityTier::Potato => 0.0,
        QualityTier::Medium => 45.0,
        QualityTier::High => 80.0,
    }
}

/// Everybody's shadow, being laid out.
#[derive(Debug, Default)]
struct Layout {
    mask: Vec<u8>,
    mask_indices: Vec<u8>,
    ground: Vec<u8>,
    ground_indices: Vec<u8>,
    first: u32,
    used: usize,
}

impl Layout {
    /// Adds somebody whose vertices, from the feet, are `points`.
    fn add(
        &mut self,
        points: &[Vec3],
        indices: &[u16],
        feet: Vec3,
        source: Source,
        shade: Shade,
        cell_px: f32,
    ) {
        let (run, long) = source.run();
        let side = run.perp();
        // Along the shadow and across it.
        let flat = |p: &Vec3| {
            let g = source.on_ground(*p);
            Vec2::new(g.dot(side), g.dot(run))
        };
        let flats: Vec<Vec2> = points.iter().map(flat).collect();
        let (lo, hi) = flats.iter().fold(
            (Vec2::splat(f32::MAX), Vec2::splat(f32::MIN)),
            |(lo, hi), p| (lo.min(*p), hi.max(*p)),
        );
        // The way from the body to its shadow, for each metre along.
        let way = (1.0 + long * long).sqrt() / long.max(0.2);
        let blur_at = |along: f32| 0.012 + source.blur() * way * along.max(0.0);
        let margin = Vec2::splat(blur_at(hi.y) + 0.02);
        let (lo, hi) = (lo - margin, hi + margin);
        let size = (hi - lo).max(Vec2::splat(0.05));

        let cell = Vec2::new((self.used % CELLS) as f32, (self.used / CELLS) as f32);
        let part = 1.0 / CELLS as f32;
        // One texel round each cell stays empty.
        let edge = 1.5 / (cell_px * CELLS as f32);
        let from = cell * part + edge;
        let room = part - 2.0 * edge;
        for p in &flats {
            let uv = from + (*p - lo) / size * room;
            for c in (uv * 2.0 - 1.0).to_array() {
                self.mask.extend_from_slice(&c.to_le_bytes());
            }
        }
        for i in indices {
            let i = self.first + u32::from(*i);
            self.mask_indices.extend_from_slice(&i.to_le_bytes());
        }
        self.first += flats.len() as u32;

        let to = from + room;
        for (x, y) in [(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0_f32)] {
            let q = lo + size * Vec2::new(x, y);
            let g = side * q.x + run * q.y;
            let at = feet + Vec3::new(g.x, LIFT_M, g.y);
            let uv = from + Vec2::new(x, y) * room;
            let blur = Vec2::splat(blur_at(q.y)) / size * room;
            for c in [
                at.x,
                at.y,
                at.z,
                uv.x,
                uv.y,
                blur.x,
                blur.y,
                shade.opacity,
                from.x,
                from.y,
                to.x,
                to.y,
                shade.color.x,
                shade.color.y,
                shade.color.z,
            ] {
                self.ground.extend_from_slice(&c.to_le_bytes());
            }
        }
        let first = 4 * self.used as u32;
        for i in [0, 1, 2, 0, 2, 3] {
            self.ground_indices
                .extend_from_slice(&(first + i).to_le_bytes());
        }
        self.used += 1;
    }
}

/// The mask and what draws it.
#[derive(Debug)]
pub(crate) struct PeopleShadows {
    tier: QualityTier,
    target: RenderTarget,
    cast: Program,
    shapes: Stream,
    lay: Program,
    u_view_proj: Uniform,
    u_mask: Uniform,
    u_jet: Uniform,
    u_jet_light: Uniform,
    u_jet_on: Uniform,
    patches: Stream,
    layout: Layout,
    points: Vec<Vec3>,
}

impl PeopleShadows {
    /// Nothing on Potato, where the soft patches at the feet are enough.
    pub(crate) fn new(gl: &Gl, tier: QualityTier) -> Result<Option<Self>, GlError> {
        let size = match tier {
            QualityTier::Potato => return Ok(None),
            QualityTier::Medium => 512,
            QualityTier::High => 1024,
        };
        let cast = gl.create_program(&ProgramDesc {
            label: "people-cast",
            vertex: shaders::PEOPLE_CAST_VERT,
            fragment: shaders::PEOPLE_CAST_FRAG,
            attributes: &[(0, "a_position")],
            fragment_output: "frag_color",
        })?;
        let lay = gl.create_program(&ProgramDesc {
            label: "people-shadow",
            vertex: shaders::PEOPLE_SHADOW_VERT,
            fragment: shaders::PEOPLE_SHADOW_FRAG,
            attributes: &[
                (0, "a_position"),
                (1, "a_uv"),
                (2, "a_soft"),
                (3, "a_cell"),
                (4, "a_color"),
            ],
            fragment_output: "frag_color",
        })?;
        let floats = |location, components, offset| VertexAttribute {
            location,
            components,
            kind: AttribKind::F32,
            offset,
        };
        Ok(Some(Self {
            tier,
            target: gl.create_render_target(size, size)?,
            shapes: Stream::new(gl, 8, &[floats(0, 2, 0)])?,
            patches: Stream::new(
                gl,
                PATCH_STRIDE,
                &[
                    floats(0, 3, 0),
                    floats(1, 2, 12),
                    floats(2, 3, 20),
                    floats(3, 4, 32),
                    floats(4, 3, 48),
                ],
            )?,
            u_view_proj: lay.uniform("u_view_proj"),
            u_mask: lay.uniform("u_mask"),
            u_jet: lay.uniform("u_jet"),
            u_jet_light: lay.uniform("u_jet_light"),
            u_jet_on: lay.uniform("u_jet_on"),
            lay,
            cast,
            layout: Layout::default(),
            points: Vec::new(),
        }))
    }

    /// Draws the shadows of everybody near on the ground, which must be in
    /// the picture already. `shape` gives somebody's coarse mesh and the
    /// joints of their pose.
    pub(crate) fn draw<'m>(
        &mut self,
        gl: &Gl,
        scene: &Scene,
        view_proj: Mat4,
        size: (u32, u32),
        light: &ShadowLight<'_>,
        shape: impl Fn(&PersonInstance) -> Option<(&'m PersonMesh, [Rigid; Joint::COUNT])>,
    ) -> Result<(), GlError> {
        let end_m = range_m(self.tier);
        let mut near: Vec<(f32, &PersonInstance)> = scene
            .people
            .iter()
            .map(|p| (p.position_rel_m.length(), p))
            .filter(|(d, _)| *d < end_m)
            .collect();
        near.sort_by(|a, b| a.0.total_cmp(&b.0));
        let l = &mut self.layout;
        l.mask.clear();
        l.mask_indices.clear();
        l.ground.clear();
        l.ground_indices.clear();
        (l.first, l.used) = (0, 0);
        let cell_px = self.target.width() as f32 / CELLS as f32;
        for (d, who) in near {
            if l.used == CELLS * CELLS {
                break;
            }
            let feet = who.position_rel_m;
            let Some((source, mut shade)) = source_for(self.tier, feet, scene, light) else {
                continue;
            };
            let (run, long) = source.run();
            let half = 0.95 * long;
            let middle = feet + Vec3::new(run.x, 0.0, run.y) * half;
            if !in_view_within(view_proj, middle, half + 1.35) {
                continue;
            }
            let Some((mesh, bones)) = shape(who) else {
                continue;
            };
            shade.opacity *= ((end_m - d) / (0.3 * end_m)).clamp(0.0, 1.0);
            let facing = who.facing();
            self.points.clear();
            self.points.extend(
                mesh.vertices
                    .iter()
                    .map(|v| facing * super::moved(v, &bones).moved(v.position)),
            );
            l.add(&self.points, &mesh.indices, feet, source, shade, cell_px);
        }
        if l.used == 0 {
            return Ok(());
        }

        let output = gl.current_target();
        gl.bind_render_target(Some(&self.target));
        gl.set_viewport(Viewport::full(self.target.width(), self.target.height()))?;
        gl.clear_frame([0.0; 4]);
        gl.set_blend(BlendMode::Opaque);
        gl.set_depth(DepthMode::Disabled);
        gl.set_cull(CullMode::None);
        self.cast.bind();
        self.shapes.draw(gl, &l.mask, &l.mask_indices)?;
        gl.restore_target(output);
        gl.set_viewport(Viewport::full(size.0, size.1))?;

        gl.set_depth(DepthMode::TestOnly);
        gl.set_blend(BlendMode::Alpha);
        let p = &self.lay;
        p.bind();
        p.set_mat4(&self.u_view_proj, &view_proj.to_cols_array());
        self.target.color().bind(0)?;
        p.set_i32(&self.u_mask, 0);
        p.set_i32(&self.u_jet, 1);
        // The jet's picture is taken from the sun, not from a lamp; by night
        // the moon's shadows are too faint for the difference to show.
        let jet = light.jet.filter(|_| light.lamps.dark());
        p.set_f32(&self.u_jet_on, if jet.is_some() { 1.0 } else { 0.0 });
        // A sampler needs some picture even when it is not read.
        jet.map_or(self.target.color(), |(t, _)| t).bind(1)?;
        if let Some((_, frame)) = jet {
            p.set_mat4(&self.u_jet_light, &frame.light.to_cols_array());
        }
        self.patches.draw(gl, &l.ground, &l.ground_indices)?;
        gl.set_blend(BlendMode::Opaque);
        gl.set_depth(DepthMode::TestAndWrite);
        gl.set_cull(CullMode::Back);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shadows_run_away_from_the_light() {
        let head = Vec3::new(0.0, 1.8, 0.0);
        let sun = Source::Far(Vec3::new(1.0, 1.0, 0.0).normalize());
        assert!((sun.on_ground(head) - Vec2::new(-1.8, 0.0)).length() < 1e-5);
        assert!((sun.run().0 - Vec2::NEG_X).length() < 1e-5 && (sun.run().1 - 1.0).abs() < 1e-5);
        // A lamp 18 m high and 30 m to the north: 1.8 / 16.2 of the way.
        let lamp = Source::Lamp(Vec3::new(0.0, 18.0, -30.0));
        let g = lamp.on_ground(head);
        assert!(
            (g - Vec2::new(0.0, 30.0 * 1.8 / 16.2)).length() < 1e-4,
            "{g}"
        );
        for s in [sun, lamp] {
            assert_eq!(s.on_ground(Vec3::ZERO), Vec2::ZERO, "feet stay put");
        }
    }

    #[test]
    fn a_patch_leaves_the_light_that_is_not_kept_off() {
        assert_eq!(shade(Vec3::ZERO, Vec3::ZERO).opacity, 0.0);
        assert_eq!(shade(Vec3::ONE, Vec3::ONE).opacity, 0.0);
        let (sunny, sky) = (Vec3::new(1.2, 1.1, 1.0), Vec3::new(0.15, 0.2, 0.3));
        let s = shade(sunny, sky);
        assert!(s.color.z > s.color.x, "blue: {s:?}");
        // Laid over concrete in the sun it gives concrete under the sky.
        let shown = |v: Vec3| (v * CONCRETE).powf(1.0 / 2.2);
        let seen = shown(sunny).lerp(s.color, s.opacity);
        assert!((seen - shown(sky)).length() < 1e-3, "{seen}");
    }

    #[test]
    fn every_shape_stays_in_its_cell() {
        let mut l = Layout::default();
        let points = [
            Vec3::new(-0.4, 0.0, 0.1),
            Vec3::new(0.5, 1.2, 0.0),
            Vec3::new(0.0, 1.85, -0.2),
        ];
        let half = shade(Vec3::ONE, Vec3::splat(0.2));
        let low_sun = Source::Far(Vec3::new(0.6, 0.2, 0.3).normalize());
        let lamp = Source::Lamp(Vec3::new(-20.0, 9.0, 4.0));
        for source in [low_sun, lamp] {
            l.add(&points, &[0, 1, 2], Vec3::ZERO, source, half, 256.0);
        }
        let floats: Vec<f32> = l
            .mask
            .as_chunks()
            .0
            .iter()
            .map(|b| f32::from_le_bytes(*b))
            .collect();
        for (k, uv) in floats.as_chunks::<2>().0.iter().enumerate() {
            let x = uv[0] * 0.5 + 0.5;
            let cell = (k / 3) as f32 * 0.25;
            assert!(x > cell && x < cell + 0.25, "vertex {k} at {x}");
            assert!(uv[1] > -1.0 && uv[1] < -0.5, "vertex {k}");
        }
        assert_eq!((l.used, l.first), (2, 6));
        assert_eq!(l.ground.len(), 2 * 4 * PATCH_STRIDE);
        assert_eq!(l.ground_indices.len(), 2 * 6 * 4);
    }
}
