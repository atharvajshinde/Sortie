//! An ejection: the canopy on its way, the seat, the pilot, the parachute.
//!
//! Solid bodies are models ([`figures`]), drawn like the people of the
//! airbase; cloth and lines are built for every frame ([`cloth`]). An
//! ejection costs four draws: bodies, cloth, and once the sky is there the
//! lines and shade that are blended over it. Medium and High add two for the
//! shadow of the nearest one ([`shadow`]).
//!
//! The same pilot and seat sit in the jets near the camera ([`seated`]).

use glam::{Mat4, Quat, Vec2, Vec3};
use sortie_gl::{
    BlendMode, Buffer, BufferKind, BufferUsage, CullMode, DepthMode, Gl, GlError, Program,
    ProgramDesc, Uniform, VertexArray,
};

use crate::aircraft::AircraftGpu;
use crate::atmosphere::{AtmosphereUniforms, QualityTier};
use crate::livery::block_format;
use crate::near_lamps::NearLamps;
use crate::people::{
    BODY_ATTRIBUTES, PeopleError, PeopleProgram, Pictures, STRIDE, Stream, in_view_within,
    sun_patch,
};
use crate::renderer::NOWHERE;
use crate::scene::{Ordnance, Scene};
use crate::shaders;
use crate::sky::{SkyPalette, SkyView};
use crate::worker::{Job, Progress};

mod cloth;
mod figures;
mod seated;
mod shadow;

pub use cloth::Parachute;
pub use figures::{Aboard, JumperPose};
pub(crate) use seated::Seated;

use cloth::{Cloth, Detail, Hold};
use figures::{Bodies, Figures, Piece, Prepared, level, pose};
use shadow::{Caster, FigureShadow, Ground, nearest};

/// Nothing is drawn farther away than this, and no body farther than that,
/// metres.
const SEEN_M: f32 = 9_000.0;
const BODY_SEEN_M: f32 = 1_500.0;
/// Farther away the parachute is drawn coarsely, metres.
const FAR_M: f32 = 400.0;
/// Hips above the soles in the simulation, metres.
const HIPS_M: f32 = 1.0;
/// Length of the line of the survival kit, metres, and how long it takes to
/// run out, seconds.
const KIT_LINE_M: f32 = 4.3;
const KIT_RUNS_S: f32 = 1.1;
/// The raft is blown up this long after the pilot is in the water, seconds.
const RAFT_S: (f32, f32) = (1.8, 3.4);
/// The bridle of the drogue comes out behind the head: port, up, ahead.
const BRIDLE_M: [Vec3; 2] = [Vec3::new(0.14, 0.70, -0.42), Vec3::new(-0.14, 0.70, -0.42)];

/// One ejection in camera-relative render space.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Jumper {
    /// The canopy of the jet, if the jet does not draw it itself: place, and
    /// turn from `+Z` ahead, `+Y` up.
    pub canopy: Option<(Vec3, Quat)>,
    /// The seat, placed the same way about the hips of who sits in it.
    pub seat: (Vec3, Quat),
    /// The drogue behind the seat: which way it trails, and seconds since it
    /// was fired.
    pub drogue: Option<(Vec3, f32)>,
    /// The pilot's hips, and the turn of the body.
    pub pilot: (Vec3, Quat),
    /// What the pilot does, and for how many seconds.
    pub pose: (JumperPose, f32),
    /// The parachute, once it has been fired.
    pub chute: Option<Parachute>,
    /// Seconds since the survival kit dropped on its line.
    pub kit_s: Option<f32>,
}

/// Everything of one frame.
struct Build<'a> {
    cloth: Cloth,
    bodies: &'a mut Bodies,
    figures: Option<&'a Figures>,
    detail: Detail,
    /// Everybody whose shadow could be drawn.
    casters: Vec<Caster>,
}

impl Build<'_> {
    fn add(&mut self, j: &Jumper) {
        let near = |p: Vec3, most: f32| p.length() < most;
        self.cloth.detail = self.detail;
        if let Some(c) = j.canopy.filter(|c| near(c.0, SEEN_M)) {
            self.cloth.jet_canopy(c);
        }
        let (at, turn) = j.seat;
        if near(at, BODY_SEEN_M)
            && let Some(f) = self.figures
        {
            let level = level(self.detail, at.length());
            f.add(self.bodies, Piece::Seat, level, j.seat, Vec3::ONE);
        }
        if let Some((trails, age_s)) = j.drogue.filter(|_| near(at, SEEN_M)) {
            let corners = BRIDLE_M.map(|c| at + turn * c);
            self.cloth.drogue(corners, trails, age_s);
        }
        if near(j.pilot.0, SEEN_M) {
            self.pilot(j);
        }
    }

    fn pilot(&mut self, j: &Jumper) {
        let (hips, turn) = j.pilot;
        let (what, t) = j.pose;
        let distance = hips.length();
        let ground = hips - Vec3::Y * HIPS_M;
        let (wet, down) = match what {
            JumperPose::Floating => (true, false),
            JumperPose::Landed | JumperPose::Lying => (false, true),
            JumperPose::Seated | JumperPose::Hanging | JumperPose::Limp => (false, false),
        };
        let mut hold = Hold {
            fittings: [0.14, -0.14].map(|x| hips + turn * Vec3::new(x, 0.50, 0.05)),
            left: turn * Vec3::X,
            ground: if wet { hips + Vec3::Y * 0.38 } else { ground },
        };
        if let Some(f) = self.figures.filter(|_| distance < BODY_SEEN_M) {
            let level = level(self.detail, distance);
            let pose = pose(what, t);
            let at = if down {
                ground + Vec3::Y * f.hips_m(&pose)
            } else if wet {
                hips + Vec3::Y * (0.05 * (t * 1.9).sin())
            } else {
                hips
            };
            let body = f.add_pilot(self.bodies, level, (at, turn), &pose, wet);
            hold.fittings = body.fittings();
            self.casters.push(Caster {
                middle: at,
                ground: down.then(|| Ground {
                    at: ground,
                    slope: j.chute.map_or(Vec2::ZERO, |c| c.slope),
                }),
            });
            if let Some(s) = j.kit_s {
                self.kit(j, f, (level, body.hook()), s, &hold);
            }
            if wet {
                self.raft(f, level, (body.hook(), turn), t, hold.ground);
            }
            if down {
                let slope = j.chute.map_or(Vec2::ZERO, |c| c.slope);
                let long = if what == JumperPose::Lying { 1.1 } else { 0.75 };
                // What the body keeps off the sky. Potato has only this.
                let dark = match self.detail {
                    Detail::Coarse => 0.65,
                    Detail::Middle | Detail::Fine => 0.40,
                };
                let dark = dark * (t * 3.0).min(1.0);
                self.cloth.shade(ground, Vec2::splat(long), dark, slope);
            }
        }
        if let Some(c) = &j.chute {
            if distance > FAR_M {
                self.cloth.detail = Detail::Coarse;
            }
            self.cloth.parachute(&hold, c);
        }
    }

    /// The survival kit hangs below the pilot, so that it lands first.
    fn kit(&mut self, j: &Jumper, f: &Figures, (level, hook): (usize, Vec3), s: f32, hold: &Hold) {
        let up = j.chute.map_or(Vec3::Y, |c| c.up);
        // It swings on its own, and jerks when the line is out.
        let run = (s / KIT_RUNS_S).min(1.0);
        let jerk = 0.10 * ((s - KIT_RUNS_S).max(0.0) * 11.0).sin() * (-2.5 * s).exp();
        let long = KIT_LINE_M * (run * run + jerk);
        let swing = Vec3::new((s * 1.5).sin(), 0.0, (s * 1.27 + 1.0).cos());
        let down = (-up * 0.45 - Vec3::Y * 0.55 + swing * 0.07 * run).normalize_or(Vec3::NEG_Y);
        let mut at = hook + down * long.max(0.12);
        let mut turn = Quat::from_rotation_y(0.9 * (s * 0.8).sin())
            * Quat::from_rotation_arc(Vec3::NEG_Y, down);
        let mut sag = 0.0;
        if j.chute.is_some_and(|c| c.down_s.is_some()) {
            // It lies where it touched down, a step away from the pilot.
            at = hold.ground + hold.left * 1.3 + Vec3::Y * 0.19;
            turn = Quat::from_rotation_y(0.7);
            sag = 0.35;
            if j.pose.0 == JumperPose::Floating {
                return;
            }
        }
        f.add(self.bodies, Piece::Kit, level, (at, turn), Vec3::ONE);
        self.cloth.lanyard(hook, at, sag);
    }

    /// The raft blows itself up beside a pilot in the water.
    fn raft(&mut self, f: &Figures, level: usize, (hook, turn): (Vec3, Quat), t: f32, sea: Vec3) {
        let full = ((t - RAFT_S.0) / (RAFT_S.1 - RAFT_S.0)).clamp(0.0, 1.0);
        if full <= 0.0 {
            return;
        }
        // It unrolls first, then its tube gets thick.
        let long = 0.35 + 0.65 * (full * 1.6).min(1.0);
        let thick = 0.25 + 0.75 * full * full;
        let ahead = (turn * Vec3::Z).with_y(0.0).normalize_or(Vec3::Z);
        let left = Vec3::Y.cross(ahead);
        let rocks = Quat::from_rotation_z(0.05 * (t * 1.4).sin())
            * Quat::from_rotation_x(0.05 * (t * 1.1 + 1.0).cos());
        let at = sea + ahead * 1.15 + left * 0.25 + Vec3::Y * (0.04 * (t * 1.7).sin() - 0.02);
        let lies = Quat::from_rotation_arc(Vec3::Z, left) * rocks;
        let size = Vec3::new(0.5 + 0.5 * full, thick, long);
        f.add(self.bodies, Piece::Raft, level, (at, lies), size);
        self.cloth.lanyard(hook, at - ahead * 0.4, 0.1);
    }
}

/// What is loaded of the models.
#[derive(Debug)]
enum Models {
    /// Nobody has flown yet.
    None,
    Coming(Job<Result<Prepared, PeopleError>>),
    Here(Figures),
    /// It failed and is not tried again.
    Missing,
}

/// Draws every ejection of a frame.
#[derive(Debug)]
pub(crate) struct JumperPass {
    tier: Option<QualityTier>,
    models: Models,
    /// Those of [`Models::Here`], or a grey dot.
    pictures: Option<Pictures>,
    people: Option<PeopleProgram>,
    /// Potato has none.
    shadow: Option<FigureShadow>,
    program: Program,
    atmo: AtmosphereUniforms,
    u_view_proj: Uniform,
    figures: Stream,
    solid: Streamed,
    blended: Streamed,
    bodies: Bodies,
    /// Whether the driver has finished the programs; see [`NOWHERE`].
    warm: (bool, bool),
    /// Made once the models are here.
    aboard: Option<AboardPass>,
}

/// What draws [`Aboard`]: people whose visor mirrors the sky.
#[derive(Debug)]
struct AboardPass {
    people: PeopleProgram,
    u_head: Uniform,
    /// Potato has none.
    shadow: Option<FigureShadow>,
    stream: Stream,
    bodies: Bodies,
    /// Level of detail of each pilot in the buffers, and where the indices of
    /// each end.
    parts: Vec<(usize, usize)>,
    warm: bool,
}

impl AboardPass {
    fn new(gl: &Gl, tier: QualityTier) -> Result<Self, GlError> {
        let kind = match tier {
            QualityTier::Potato => "#define POTATO 1\n",
            QualityTier::Medium | QualityTier::High => "#define SUN_SHADOW 1\n",
        };
        let people = PeopleProgram::with(gl, &format!("{kind}#define ABOARD 1\n"))?;
        let shadow = match tier {
            QualityTier::Potato => None,
            QualityTier::Medium | QualityTier::High => Some(FigureShadow::new(gl, tier, &people)?),
        };
        Ok(Self {
            u_head: people.program.uniform("u_head"),
            people,
            shadow,
            stream: Stream::new(gl, STRIDE, &BODY_ATTRIBUTES)?,
            bodies: Bodies::default(),
            parts: Vec::new(),
            warm: false,
        })
    }
}

/// Cloth on the GPU.
#[derive(Debug)]
struct Streamed {
    vbo: Buffer,
    vao: VertexArray,
    count: usize,
}

impl Streamed {
    fn new(gl: &Gl) -> Result<Self, GlError> {
        let vbo = gl.create_buffer(BufferKind::Vertex, BufferUsage::Stream)?;
        let vao = gl.create_vertex_array(&vbo, None, Cloth::STRIDE, &Cloth::ATTRIBUTES)?;
        Ok(Self { vbo, vao, count: 0 })
    }

    fn upload(&mut self, bytes: &[u8]) -> Result<(), GlError> {
        self.count = bytes.len() / Cloth::STRIDE;
        if self.count > 0 {
            self.vbo.upload(bytes)?;
        }
        Ok(())
    }
}

impl JumperPass {
    pub(crate) fn new(gl: &Gl) -> Result<Self, GlError> {
        let program = gl.create_program(&ProgramDesc {
            label: "chute",
            vertex: shaders::CHUTE_VERT,
            fragment: shaders::CHUTE_FRAG,
            attributes: &[
                (0, "a_position"),
                (1, "a_normal"),
                (2, "a_color"),
                (3, "a_uv"),
            ],
            fragment_output: "frag_color",
        })?;
        Ok(Self {
            tier: None,
            models: Models::None,
            pictures: None,
            people: None,
            shadow: None,
            atmo: AtmosphereUniforms::new(&program),
            u_view_proj: program.uniform("u_view_proj"),
            program,
            figures: Stream::new(gl, STRIDE, &BODY_ATTRIBUTES)?,
            solid: Streamed::new(gl)?,
            blended: Streamed::new(gl)?,
            bodies: Bodies::default(),
            warm: (false, false),
            aboard: None,
        })
    }

    /// Gets the models ready. They are read while the first jets fly, so that
    /// nothing stops when somebody ejects; `now` waits for them.
    fn load(&mut self, gl: &Gl, tier: QualityTier, now: bool) -> Result<(), GlError> {
        if self.tier != Some(tier) {
            self.tier = Some(tier);
            self.models = Models::None;
            self.pictures = Some(Pictures::blank(gl, tier)?);
            self.shadow = None;
            self.people = Some(if tier == QualityTier::Potato {
                PeopleProgram::new(gl, true)?
            } else {
                let lit = PeopleProgram::with(gl, "#define SUN_SHADOW 1\n")?;
                self.shadow = Some(FigureShadow::new(gl, tier, &lit)?);
                lit
            });
            self.warm.0 = false;
            self.aboard = None;
        }
        if matches!(self.models, Models::None) {
            let format = block_format(gl, tier);
            self.models = Models::Coming(Job::start(move || {
                let data = sortie_core::paths::find_data_dir();
                let data = data.ok_or(PeopleError::Missing("data directory"))?;
                Prepared::read(&data, tier, format)
            }));
        }
        let Models::Coming(job) = &self.models else {
            return Ok(());
        };
        let read = match job.poll(now) {
            Progress::Running => return Ok(()),
            Progress::Done(read) => read,
            Progress::Failed => Err(PeopleError::Missing("thread")),
        };
        match read {
            Ok(prepared) => {
                let (figures, pictures) = prepared.upload(gl, tier)?;
                self.pictures = Some(pictures);
                self.models = Models::Here(figures);
            }
            Err(e) => {
                tracing::warn!("ejections show no pilot: {e}");
                self.models = Models::Missing;
            }
        }
        Ok(())
    }

    /// Draws all that is solid. `flying` tells that there are jets, whose
    /// pilots may eject; `size` is that of the picture in pixels.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn draw(
        &mut self,
        gl: &Gl,
        ordnance: &Ordnance,
        flying: bool,
        tier: QualityTier,
        view: &SkyView,
        palette: &SkyPalette,
        view_proj: Mat4,
        size: (u32, u32),
    ) -> Result<(), GlError> {
        let jumpers = &ordnance.jumpers[..];
        if flying || !jumpers.is_empty() {
            self.load(gl, tier, !jumpers.is_empty())?;
        }
        self.bodies.clear();
        let detail = match tier {
            QualityTier::Potato => Detail::Coarse,
            QualityTier::Medium => Detail::Middle,
            QualityTier::High => Detail::Fine,
        };
        let pixel = 2.0 * (0.5 * view.vertical_fov_rad).tan() / size.1.max(1) as f32;
        let mut b = Build {
            cloth: Cloth::new(detail, pixel),
            bodies: &mut self.bodies,
            figures: match &self.models {
                Models::Here(f) => Some(f),
                Models::None | Models::Coming(_) | Models::Missing => None,
            },
            detail,
            casters: Vec::new(),
        };
        for j in jumpers {
            b.add(j);
        }
        let mut caster = nearest(b.casters.into_iter());
        let mut cloth = b.cloth;
        if let (Some(people), Some(pictures)) = (&self.people, &self.pictures) {
            let mut view_proj = view_proj;
            if !self.warm.0 && self.bodies.indices.is_empty() {
                view_proj = NOWHERE;
                caster = Some(Caster {
                    middle: Vec3::ZERO,
                    ground: None,
                });
                self.bodies.vertices = vec![0; 3 * STRIDE];
                self.bodies.indices = [0_u32, 1, 2].iter().flat_map(|i| i.to_le_bytes()).collect();
            }
            if !self.bodies.indices.is_empty() {
                self.warm.0 = true;
                let Bodies {
                    vertices, indices, ..
                } = &self.bodies;
                self.figures.upload(vertices, indices)?;
                let count = indices.len() / 4;
                if let Some(shadow) = &mut self.shadow {
                    let sun = Vec3::from_array(view.sun_dir);
                    shadow.cast(gl, caster, sun, (&self.figures.vao, count), size)?;
                }
                gl.set_depth(DepthMode::TestAndWrite);
                gl.set_blend(BlendMode::Opaque);
                gl.set_cull(CullMode::None);
                // Nothing dissolves: a parachute draws the eye to it.
                people.begin(view, palette, view_proj, 1.0e6, pictures)?;
                people
                    .atmo
                    .light_object(&people.program, palette, &NearLamps::default(), true);
                if let Some(shadow) = &self.shadow {
                    shadow.apply(people)?;
                }
                gl.draw_indexed_triangles(&self.figures.vao, 0, count)?;
            }
        }
        let mut view_proj = view_proj;
        if !self.warm.1 && cloth.solid.is_empty() {
            view_proj = NOWHERE;
            cloth.solid = vec![0; 3 * Cloth::STRIDE];
        }
        self.solid.upload(&cloth.solid)?;
        self.blended.upload(&cloth.blended)?;
        if self.solid.count > 0 {
            self.warm.1 = true;
            self.begin(gl, view, palette, view_proj);
            gl.set_depth(DepthMode::TestAndWrite);
            gl.set_blend(BlendMode::Opaque);
            gl.draw_triangles(&self.solid.vao, 0, self.solid.count)?;
        }
        gl.set_cull(CullMode::Back);
        Ok(())
    }

    /// Seats pilots in the jets of `scene` that are near enough, and takes the
    /// simple ones of their models out. Until the figures are read, those stay;
    /// `now` waits for them. Draw them with [`Self::draw_seated`].
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn seat(
        &mut self,
        gl: &Gl,
        fleet: &[AircraftGpu],
        scene: &mut Scene,
        tier: QualityTier,
        view_proj: Mat4,
        height_px: u32,
        now: bool,
    ) -> Result<Vec<Seated>, GlError> {
        if scene.aircraft.is_empty() {
            return Ok(Vec::new());
        }
        let filmed = scene.ordnance.aboard;
        self.load(gl, tier, now || filmed.is_some())?;
        if !matches!(self.models, Models::Here(_)) {
            return Ok(Vec::new());
        }
        // Most cameras of a film look away from the pilot, whose shadow falls on
        // nothing but the pilot and the seat.
        let filmed = filmed.filter(|a| {
            let (middle, radius_m) = a.reach();
            in_view_within(view_proj, middle, radius_m)
        });
        let filmed = filmed.map(|who| Seated {
            who,
            level: match tier {
                // The camera may be an arm's length away.
                QualityTier::Potato => 1,
                QualityTier::Medium => level(Detail::Middle, who.eye.0.length()),
                QualityTier::High => 0,
            },
        });
        let others = seated::seat(fleet, scene, tier, view_proj, height_px);
        Ok(filmed.into_iter().chain(others).collect())
    }

    /// Draws the pilots in their jets, or only makes ready what it takes.
    /// `size` is that of the picture in pixels.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn draw_seated(
        &mut self,
        gl: &Gl,
        seated: &[Seated],
        tier: QualityTier,
        view: &SkyView,
        palette: &SkyPalette,
        view_proj: Mat4,
        size: (u32, u32),
    ) -> Result<(), GlError> {
        let (Models::Here(figures), Some(pictures)) = (&self.models, &self.pictures) else {
            return Ok(());
        };
        let pass = match &mut self.aboard {
            Some(pass) => pass,
            None => self.aboard.insert(AboardPass::new(gl, tier)?),
        };
        if seated.is_empty() && pass.warm {
            return Ok(());
        }
        pass.warm = true;
        let nobody = [Seated {
            who: Aboard::AHEAD,
            level: 2,
        }];
        let (seated, place) = if seated.is_empty() {
            (&nobody[..], NOWHERE)
        } else {
            (seated, view_proj)
        };
        let levels = || seated.iter().map(|s| s.level);
        let bodies = &mut pass.bodies;
        bodies.same = pass.parts.iter().map(|p| p.0).eq(levels());
        bodies.clear();
        if !bodies.same {
            pass.parts.clear();
        }
        let mut heads = Vec::with_capacity(seated.len());
        for s in seated {
            heads.push(figures.add_aboard(bodies, s.level, &s.who));
            if !bodies.same {
                pass.parts.push((s.level, bodies.indices.len() / 4));
            }
        }
        if bodies.same {
            pass.stream.vbo.upload(&bodies.vertices)?;
        } else {
            pass.stream.upload(&bodies.vertices, &bodies.indices)?;
        }
        if let Some(shadow) = &mut pass.shadow {
            // The nearest comes first. In the coarsest shape the shadow of an
            // arm is smaller than a pixel.
            let first = (seated.first().zip(heads.first()))
                .filter(|(s, _)| s.level < 2 || place == NOWHERE)
                .map(|(_, (hips, _))| Caster {
                    middle: *hips + Vec3::Y * 0.2,
                    ground: None,
                });
            let count = pass.parts.first().map_or(0, |p| p.1);
            let sun = Vec3::from_array(view.sun_dir);
            shadow.cast(gl, first, sun, (&pass.stream.vao, count), size)?;
        }
        gl.set_depth(DepthMode::TestAndWrite);
        gl.set_blend(BlendMode::Opaque);
        gl.set_cull(CullMode::None);
        let people = &pass.people;
        people.begin(view, palette, place, 1.0e6, pictures)?;
        people
            .atmo
            .light_object(&people.program, palette, &NearLamps::default(), true);
        if let Some(shadow) = &pass.shadow {
            shadow.apply(people)?;
        }
        let mut from = 0;
        for ((_, to_head), (_, end)) in heads.iter().zip(&pass.parts) {
            (people.program).set_mat4(&pass.u_head, &to_head.to_cols_array());
            gl.draw_indexed_triangles(&pass.stream.vao, from, end - from)?;
            from = *end;
        }
        gl.set_cull(CullMode::Back);
        Ok(())
    }

    fn begin(&self, gl: &Gl, view: &SkyView, palette: &SkyPalette, view_proj: Mat4) {
        self.program.bind();
        self.program
            .set_mat4(&self.u_view_proj, &view_proj.to_cols_array());
        self.atmo.apply(&self.program, view, palette, [0.0; 3]);
        gl.set_cull(CullMode::None);
    }

    /// Blends lines and shade over the finished sky and clouds. Call after
    /// [`JumperPass::draw`].
    pub(crate) fn draw_lines(
        &mut self,
        gl: &Gl,
        view: &SkyView,
        palette: &SkyPalette,
        view_proj: Mat4,
    ) -> Result<(), GlError> {
        if self.blended.count == 0 {
            return Ok(());
        }
        if let (Some(shadow), Some(tier)) = (&mut self.shadow, self.tier) {
            let sun = Vec3::from_array(view.sun_dir);
            let (key, sky) = (palette.light.sun, palette.light.sky_ambient);
            let [r, g, b, dark] = sun_patch(tier, key, sky, sun.y);
            // That is its colour on light concrete. They may come down on
            // anything, and on asphalt it would shine blue.
            let grey = (r + g + b) / 3.0;
            let shade = [r, g, b].map(|c| 0.6 * (0.3 * c + 0.7 * grey));
            let shade = [shade[0], shade[1], shade[2], dark];
            shadow.draw_ground(gl, sun, shade, view_proj)?;
        }
        self.begin(gl, view, palette, view_proj);
        gl.set_depth(DepthMode::TestOnly);
        gl.set_blend(BlendMode::Alpha);
        gl.draw_triangles(&self.blended.vao, 0, self.blended.count)?;
        gl.set_blend(BlendMode::Opaque);
        gl.set_depth(DepthMode::TestAndWrite);
        gl.set_cull(CullMode::Back);
        Ok(())
    }
}
