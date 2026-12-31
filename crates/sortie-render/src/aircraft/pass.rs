//! Drawing the jets: their outsides, plumes, glass and stores.

use glam::{Mat3, Mat4, Quat, Vec2, Vec3};
use sortie_assets::MaterialData;
use sortie_gl::{
    AttribKind, BlendMode, Buffer, BufferKind, BufferUsage, CubeTarget, CullMode, DepthMode,
    DepthTarget, Gl, GlError, IndexType, Program, ProgramDesc, Uniform, VertexArray,
    VertexAttribute,
};
use std::cell::Cell;
use std::f32::consts::TAU;

use super::{
    AircraftGpu, AircraftInstance, NO_RECT, POTATO_LOD_SCALE, Paint, PbrProgram, PotatoProgram,
    THRIFTY_LOD_SCALE, animated_external_matrix, potato_floor, select_lod,
};
use crate::atmosphere::QualityTier;
use crate::near_lamps::{Lamps, ends_of_jet};
use crate::renderer::NOWHERE;
use crate::scene::FallingStore;
use crate::shaders;
use crate::sky::{SkyPalette, SkyView};
use crate::stores::{StoresGpu, Visible};
use crate::sun_shadow::ShadowFrame;

#[derive(Debug)]
struct PlumeMesh {
    vao: VertexArray,
    _vbo: Buffer,
    _ibo: Buffer,
    index_count: usize,
}

#[derive(Debug)]
struct ShadowQuad {
    vao: VertexArray,
    _vbo: Buffer,
}

/// Aircraft, afterburner plume, and Potato blob-shadow render pass.
#[derive(Debug)]
pub struct AircraftPass {
    pbr: PbrProgram,
    skin: PbrProgram,
    potato: PotatoProgram,
    rig_pbr: PbrProgram,
    rig_high: PbrProgram,
    rig_potato: PotatoProgram,
    rig_glass: PbrProgram,
    /// Whether the driver has finished `rig_glass`; see [`NOWHERE`].
    glass_warm: Cell<bool>,
    plume_prog: Program,
    plume_u_model: Uniform,
    plume_u_view_proj: Uniform,
    plume_u_intensity: Uniform,
    plume_u_time_s: Uniform,
    plume_u_eye: Uniform,
    plume_u_inside: Uniform,
    plume_u_length: Uniform,
    plume_u_air_density: Uniform,
    plume_u_steps: Uniform,
    plume_mesh: PlumeMesh,
    shadow_prog: Program,
    shadow_u_model: Uniform,
    shadow_u_view_proj: Uniform,
    shadow_u_opacity: Uniform,
    shadow_quad: ShadowQuad,
    lod_memory: Vec<usize>,
}

impl AircraftPass {
    /// Compiles all aircraft shaders and uploads shared plume & shadow meshes.
    pub fn new(gl: &Gl) -> Result<Self, GlError> {
        let potato = PotatoProgram::variant(gl, false)?;

        let plume_prog = gl.create_program(&ProgramDesc {
            label: "afterburner",
            vertex: shaders::AFTERBURNER_VERT,
            fragment: shaders::AFTERBURNER_FRAG,
            attributes: &[(0, "a_position")],
            fragment_output: "frag_color",
        })?;
        let plume_u_model = plume_prog.uniform("u_model");
        let plume_u_view_proj = plume_prog.uniform("u_view_proj");
        let plume_u_intensity = plume_prog.uniform("u_intensity");
        let plume_u_time_s = plume_prog.uniform("u_time_s");
        let plume_u_eye = plume_prog.uniform("u_eye");
        let plume_u_inside = plume_prog.uniform("u_inside");
        let plume_u_length = plume_prog.uniform("u_length");
        let plume_u_air_density = plume_prog.uniform("u_air_density");
        let plume_u_steps = plume_prog.uniform("u_steps");
        let plume_mesh = build_plume_mesh(gl)?;

        let shadow_prog = gl.create_program(&ProgramDesc {
            label: "blob-shadow",
            vertex: shaders::BLOB_SHADOW_VERT,
            fragment: shaders::BLOB_SHADOW_FRAG,
            attributes: &[(0, "a_pos")],
            fragment_output: "frag_color",
        })?;
        let shadow_u_model = shadow_prog.uniform("u_model");
        let shadow_u_view_proj = shadow_prog.uniform("u_view_proj");
        let shadow_u_opacity = shadow_prog.uniform("u_opacity");
        let shadow_quad = build_shadow_quad(gl)?;

        Ok(Self {
            pbr: PbrProgram::new(gl, "aircraft-pbr", "", false)?,
            skin: PbrProgram::new(
                gl,
                "aircraft-skin",
                "#define SHADOW 1\n#define SKIN 1\n",
                false,
            )?,
            potato,
            rig_pbr: PbrProgram::new(gl, "aircraft-rig", "#define HINGED 1\n", true)?,
            rig_high: PbrProgram::new(
                gl,
                "aircraft-rig-high",
                "#define SHADOW 1\n#define NORMAL_MAP 1\n#define HINGED 1\n",
                true,
            )?,
            rig_potato: PotatoProgram::variant(gl, true)?,
            rig_glass: PbrProgram::glass(gl)?,
            glass_warm: Cell::new(false),
            plume_prog,
            plume_u_model,
            plume_u_view_proj,
            plume_u_intensity,
            plume_u_time_s,
            plume_u_eye,
            plume_u_inside,
            plume_u_length,
            plume_u_air_density,
            plume_u_steps,
            plume_mesh,
            shadow_prog,
            shadow_u_model,
            shadow_u_view_proj,
            shadow_u_opacity,
            shadow_quad,
            lod_memory: Vec::new(),
        })
    }

    /// Draws all external aircraft instances and Potato blob shadows.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn draw_external(
        &mut self,
        gl: &Gl,
        (model, aircraft): (u8, &AircraftGpu),
        instances: &[AircraftInstance],
        bombs: &[FallingStore],
        from_cockpit: bool,
        tier: QualityTier,
        view: &SkyView,
        palette: &SkyPalette,
        ground_linear: [f32; 3],
        view_proj: Mat4,
        sky_cube: &CubeTarget,
        self_shadow: Option<(&DepthTarget, ShadowFrame)>,
        sunlight: &dyn Fn(Vec3) -> f32,
        lamps: &Lamps,
    ) -> Result<(), GlError> {
        if instances.is_empty() {
            return Ok(());
        }
        self.lod_memory.resize(instances.len(), 0);
        let use_potato = tier == QualityTier::Potato;
        let hinged = aircraft.rig.is_some();
        let pbr = match (tier == QualityTier::High, hinged) {
            (true, false) => &self.skin,
            (false, false) => &self.pbr,
            (true, true) => &self.rig_high,
            (false, true) => &self.rig_pbr,
        };
        let potato = if hinged {
            &self.rig_potato
        } else {
            &self.potato
        };
        // The cockpit takes most of Potato's triangles.
        let thrifty = use_potato && from_cockpit;
        let env_strength = match tier {
            QualityTier::Potato => 0.0,
            QualityTier::Medium => 0.45,
            QualityTier::High => 0.72,
        };

        gl.set_blend(BlendMode::Opaque);
        gl.set_depth(DepthMode::TestAndWrite);

        let prepare = |pbr: &PbrProgram, potato: &PotatoProgram| -> Result<(), GlError> {
            if use_potato {
                let p = potato;
                p.program.bind();
                p.program
                    .set_mat4(&p.u_view_proj, &view_proj.to_cols_array());
                p.program.set_i32(&p.u_base_tex, 0);
                p.program.set_f32(&p.u_emissive_mode, 0.0);
                p.program.set_vec3(&p.u_emissive_tint, [0.0, 0.0, 0.0]);
                p.atmo.apply(&p.program, view, palette, ground_linear);
            } else {
                pbr.program.bind();
                pbr.program
                    .set_mat4(&pbr.u_view_proj, &view_proj.to_cols_array());
                pbr.program.set_i32(&pbr.u_base_tex, 0);
                pbr.program.set_i32(&pbr.u_orm_tex, 1);
                pbr.program.set_i32(&pbr.u_sky_cube, 2);
                pbr.program.set_f32(&pbr.u_env_strength, env_strength);
                pbr.program.set_f32(&pbr.u_emissive_mode, 0.0);
                pbr.program.set_vec3(&pbr.u_emissive_tint, [0.0, 0.0, 0.0]);
                pbr.atmo.apply(&pbr.program, view, palette, ground_linear);
                sky_cube.bind(2)?;
                if tier == QualityTier::High {
                    pbr.program.set_vec4(&pbr.u_glass_uv, NO_RECT);
                    pbr.program.set_vec4(&pbr.u_nozzle_uv, NO_RECT);
                    pbr.program.set_i32(&pbr.u_normal_tex, 4);
                    pbr.program.set_i32(&pbr.u_shadow_tex, 3);
                    if let Some((target, frame)) = self_shadow {
                        target.bind_texture(3)?;
                        // Clip space to texture space.
                        let to_uv = Mat4::from_translation(Vec3::splat(0.5))
                            * Mat4::from_scale(Vec3::splat(0.5));
                        pbr.program
                            .set_mat4(&pbr.u_shadow_matrix, &(to_uv * frame.light).to_cols_array());
                    }
                }
            }
            Ok(())
        };
        prepare(pbr, potato)?;
        // The lamps near each jet, for the one drawn next.
        let light_up = |pbr: &PbrProgram, potato: &PotatoProgram, inst: &AircraftInstance| {
            let at = inst.position_rel_m;
            let near = lamps.near(at, &ends_of_jet(at, inst.rotation));
            if use_potato {
                potato
                    .atmo
                    .light_object(&potato.program, palette, &near, false);
            } else {
                let beam = !lamps.carries_beam(at);
                pbr.atmo.light_object(&pbr.program, palette, &near, beam);
            }
        };

        for (i, inst) in of_model(instances, model) {
            let dist = aircraft.nearest_m(inst);
            let lod_idx = inst.forced_lod.unwrap_or_else(|| {
                let chosen = if thrifty {
                    select_lod(dist * THRIFTY_LOD_SCALE, Some(self.lod_memory[i])).max(1)
                } else {
                    let scale = if use_potato { POTATO_LOD_SCALE } else { 1.0 };
                    select_lod(dist * scale, Some(self.lod_memory[i]))
                };
                self.lod_memory[i] = chosen;
                if use_potato {
                    chosen.max(potato_floor(instances, i))
                } else {
                    chosen
                }
            });
            let lod = &aircraft.lods[lod_idx.min(3)];
            let inst_mat = Mat4::from_rotation_translation(inst.rotation, inst.position_rel_m);

            let shadowed = self_shadow
                .is_some_and(|(_, f)| f.center_rel_m.distance_squared(inst.position_rel_m) < 1e-4);
            if !use_potato {
                pbr.program
                    .set_f32(&pbr.u_shadow_on, if shadowed { 1.0 } else { 0.0 });
            }
            let share = sunlight(inst.position_rel_m);
            if use_potato {
                potato.atmo.shade(&potato.program, palette, share);
            } else {
                pbr.atmo.shade(&pbr.program, palette, share);
            }
            light_up(pbr, potato, inst);

            if hinged {
                let flex = aircraft.flex_rows(&inst.anim);
                for (mesh, rows) in aircraft.rig_opaque(lod_idx, &inst.anim) {
                    if use_potato {
                        potato.program.set_vec4_array(&potato.u_flex, &flex);
                        potato.program.set_vec4_array(&potato.u_bones, &rows);
                    } else {
                        pbr.program.set_vec4_array(&pbr.u_flex, &flex);
                        pbr.program.set_vec4_array(&pbr.u_bones, &rows);
                    }
                    let mat = mesh.material.and_then(|m| aircraft.materials.get(m));
                    if tier == QualityTier::High
                        && let Some(tex) = mat
                            .and_then(|m| m.normal_tex)
                            .and_then(|i| aircraft.images.get(i))
                    {
                        tex.bind(4)?;
                    }
                    draw_with_material(
                        gl,
                        use_potato,
                        pbr,
                        potato,
                        (&mesh.vao, mesh.index_count),
                        inst_mat,
                        mat,
                        aircraft.paint(inst),
                    )?;
                }
                draw_stores(gl, aircraft, inst, lod_idx, tier, pbr, potato, inst_mat)?;
                continue;
            }

            for prim in &lod.primitives {
                let node_mat = if lod.static_batched {
                    prim.rest_model
                } else {
                    match animated_external_matrix(prim, &inst.anim) {
                        Some(m) => m,
                        None => continue,
                    }
                };
                let model = inst_mat * node_mat;
                let mat = prim.material.and_then(|m| aircraft.materials.get(m));
                if tier == QualityTier::High {
                    pbr.program.set_mat4(&pbr.u_body, &node_mat.to_cols_array());
                }
                draw_with_material(
                    gl,
                    use_potato,
                    pbr,
                    potato,
                    (&prim.vao, prim.index_count),
                    model,
                    mat,
                    aircraft.paint(inst),
                )?;
            }
        }

        // Stores are always jointed, so on a plain model they need the other
        // program, in a pass of their own.
        let hung = |inst: &AircraftInstance, lod: usize| {
            let stores = aircraft.stores.as_ref();
            stores.is_some_and(|s| s.visible(&inst.anim, lod).is_some())
        };
        let lod_of = |i: usize, inst: &AircraftInstance| {
            let kept = self.lod_memory.get(i).copied().unwrap_or(0);
            inst.forced_lod.unwrap_or(kept)
        };
        let falling = if aircraft.stores.is_some() {
            bombs
        } else {
            &[]
        };
        let some_hang =
            !hinged && of_model(instances, model).any(|(i, inst)| hung(inst, lod_of(i, inst)));
        let (pbr, potato) = if hinged || !(some_hang || !falling.is_empty()) {
            (pbr, potato)
        } else {
            let pbr = if tier == QualityTier::High {
                &self.rig_high
            } else {
                &self.rig_pbr
            };
            let potato = &self.rig_potato;
            prepare(pbr, potato)?;
            if !use_potato {
                pbr.program.set_f32(&pbr.u_shadow_on, 0.0);
            }
            for (i, inst) in of_model(instances, model) {
                let at = Mat4::from_rotation_translation(inst.rotation, inst.position_rel_m);
                light_up(pbr, potato, inst);
                draw_stores(gl, aircraft, inst, lod_of(i, inst), tier, pbr, potato, at)?;
            }
            (pbr, potato)
        };
        if let Some(stores) = &aircraft.stores {
            if !use_potato {
                pbr.program.set_f32(&pbr.u_shadow_on, 0.0);
            }
            for b in falling {
                if let Some(visible) = stores.falling(b.part, b.position_rel_m.length()) {
                    let at = Mat4::from_rotation_translation(b.rotation, b.position_rel_m);
                    let near = lamps.near(b.position_rel_m, &[]);
                    if use_potato {
                        let p = &potato.program;
                        potato.atmo.light_object(p, palette, &near, false);
                    } else {
                        pbr.atmo.light_object(&pbr.program, palette, &near, true);
                    }
                    draw_store(gl, tier, pbr, potato, stores, visible, at, &UNBENT)?;
                }
            }
        }

        // Potato-tier soft blob shadow decals under grounded / low-altitude aircraft.
        if use_potato {
            let mut started = false;
            for (_, inst) in of_model(instances, model) {
                let Some(agl) = inst.agl_m else { continue };
                if !(0.0..180.0).contains(&agl) {
                    continue;
                }
                if !started {
                    self.shadow_prog.bind();
                    self.shadow_prog
                        .set_mat4(&self.shadow_u_view_proj, &view_proj.to_cols_array());
                    gl.set_blend(BlendMode::Alpha);
                    gl.set_depth(DepthMode::TestOnly);
                    gl.set_cull(CullMode::None);
                    started = true;
                }
                let fade = (1.0 - agl / 180.0).powi(2) * 0.45;
                let scale = 1.0 + agl * 0.025;
                let ground_rel = inst.position_rel_m - Vec3::Y * (agl - 0.12);
                let fwd = inst.rotation * Vec3::Z;
                let yaw = fwd.x.atan2(fwd.z);
                let model = Mat4::from_scale_rotation_translation(
                    Vec3::new(5.8 * scale, 1.0, 8.2 * scale),
                    Quat::from_rotation_y(yaw),
                    ground_rel,
                );
                self.shadow_prog
                    .set_mat4(&self.shadow_u_model, &model.to_cols_array());
                self.shadow_prog.set_f32(&self.shadow_u_opacity, fade);
                gl.draw_triangles(&self.shadow_quad.vao, 0, 6)?;
            }
        }

        Ok(())
    }

    /// Adds the afterburner plumes. Call after the sky and clouds, which
    /// would paint over them because plumes write no depth, and after
    /// [`AircraftPass::draw_external`], which chose the LODs.
    #[allow(clippy::too_many_arguments)]
    pub fn draw_plumes(
        &self,
        gl: &Gl,
        (model, aircraft): (u8, &AircraftGpu),
        instances: &[AircraftInstance],
        tier: QualityTier,
        view_proj: Mat4,
        time_s: f32,
        camera_altitude_m: f32,
        seen: &dyn Fn(Vec3) -> f32,
    ) -> Result<(), GlError> {
        let steps = match tier {
            QualityTier::Potato => 6,
            QualityTier::Medium => 14,
            QualityTier::High => 28,
        };
        let mut started = false;
        for (i, inst) in of_model(instances, model) {
            let strongest = inst.anim.plume_on(1.0).max(inst.anim.plume_on(-1.0));
            if strongest <= 0.02 {
                continue;
            }
            let seen = seen(inst.position_rel_m);
            if seen <= 0.02 {
                continue;
            }
            let lod = inst
                .forced_lod
                .unwrap_or_else(|| self.lod_memory.get(i).copied().unwrap_or(0));
            if tier == QualityTier::Potato && lod >= 3 {
                continue;
            }
            if !started {
                self.plume_prog.bind();
                self.plume_prog
                    .set_mat4(&self.plume_u_view_proj, &view_proj.to_cols_array());
                // Wrapped so the noise keeps its precision in long sessions.
                self.plume_prog
                    .set_f32(&self.plume_u_time_s, time_s.rem_euclid(64.0));
                self.plume_prog.set_i32(&self.plume_u_steps, steps);
                gl.set_blend(BlendMode::Additive);
                gl.set_depth(DepthMode::TestOnly);
                started = true;
            }
            let altitude_m = (camera_altitude_m + inst.position_rel_m.y).max(0.0);
            let air_density = (-altitude_m / 8_500.0).exp().clamp(0.12, 1.0);
            let alt_expand = 1.0 + 0.22 * (1.0 - air_density);
            self.plume_prog
                .set_f32(&self.plume_u_air_density, air_density);
            let inst_mat = Mat4::from_rotation_translation(inst.rotation, inst.position_rel_m);
            for &anchor in &aircraft.afterburner_anchors {
                let side = side_of(anchor);
                let ab = inst.anim.plume_on(side);
                if ab <= 0.02 {
                    continue;
                }
                let open = inst.anim.nozzle_on(side);
                let (radius_m, length_m) = plume_size_m(aircraft.nozzle_exit_m, open, ab);
                let radius_m = radius_m * alt_expand;
                let length_m = length_m * (1.0 + 0.16 * (1.0 - air_density));
                self.plume_prog.set_f32(&self.plume_u_intensity, ab * seen);
                self.plume_prog
                    .set_f32(&self.plume_u_length, length_m / radius_m);
                // A square nozzle flattens the flame and can tip it.
                let scale_m = aircraft
                    .flat_nozzle_m
                    .map_or(Vec2::splat(radius_m), |half| half * FLAT_FLAME)
                    .extend(length_m);
                let (tip, anchor) = aircraft.flame_at(&inst.anim, anchor);
                let model = inst_mat * Mat4::from_scale_rotation_translation(scale_m, tip, anchor);
                let eye = model.inverse().transform_point3(Vec3::ZERO);
                // A margin for the near plane.
                let inside =
                    eye.truncate().length() < PLUME_BOUND + 0.5 && (-1.1..0.1).contains(&eye.z);
                gl.set_cull(if inside {
                    CullMode::Front
                } else {
                    CullMode::Back
                });
                self.plume_prog
                    .set_f32(&self.plume_u_inside, if inside { 1.0 } else { 0.0 });
                self.plume_prog.set_vec3(&self.plume_u_eye, eye.to_array());
                self.plume_prog
                    .set_mat4(&self.plume_u_model, &model.to_cols_array());
                gl.draw_indexed_triangles(&self.plume_mesh.vao, 0, self.plume_mesh.index_count)?;
            }
        }
        Ok(())
    }

    /// Blends the canopies of hinged aircraft over the finished sky and
    /// clouds, farthest first. Call after [`AircraftPass::draw_external`],
    /// which chose the LODs.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn draw_glass(
        &self,
        gl: &Gl,
        (model, aircraft): (u8, &AircraftGpu),
        instances: &[AircraftInstance],
        view: &SkyView,
        palette: &SkyPalette,
        ground_linear: [f32; 3],
        view_proj: Mat4,
        sky_cube: &CubeTarget,
        lamps: &Lamps,
    ) -> Result<(), GlError> {
        let Some(rig) = &aircraft.rig else {
            return Ok(());
        };
        let mut order: Vec<usize> = of_model(instances, model).map(|(i, _)| i).collect();
        order.sort_by(|&a, &b| {
            let d = |i: usize| instances[i].position_rel_m.length_squared();
            d(b).total_cmp(&d(a))
        });
        let g = &self.rig_glass;
        let mut started = false;
        let start = || -> Result<(), GlError> {
            g.program.bind();
            g.program.set_i32(&g.u_sky_cube, 2);
            g.atmo.apply(&g.program, view, palette, ground_linear);
            sky_cube.bind(2)?;
            gl.set_blend(BlendMode::Alpha);
            gl.set_depth(DepthMode::TestOnly);
            gl.set_cull(CullMode::None);
            Ok(())
        };
        if let (false, Some(mesh)) = (self.glass_warm.get(), rig.mesh(0, true)) {
            self.glass_warm.set(true);
            start()?;
            g.program.set_mat4(&g.u_view_proj, &NOWHERE.to_cols_array());
            g.program
                .set_mat4(&g.u_model, &Mat4::IDENTITY.to_cols_array());
            gl.draw_indexed_triangles(&mesh.vao, 0, 3)?;
        }
        for i in order {
            let inst = &instances[i];
            let lod = inst
                .forced_lod
                .unwrap_or_else(|| self.lod_memory.get(i).copied().unwrap_or(0));
            let Some(mesh) = rig.mesh(lod, true) else {
                continue;
            };
            if lod >= 3 {
                continue;
            }
            if !started {
                start()?;
                g.program
                    .set_mat4(&g.u_view_proj, &view_proj.to_cols_array());
                started = true;
            }
            let near = lamps.near(inst.position_rel_m, &[]);
            g.atmo.light_object(&g.program, palette, &near, false);
            let model = Mat4::from_rotation_translation(inst.rotation, inst.position_rel_m);
            g.program.set_mat4(&g.u_model, &model.to_cols_array());
            g.program.set_mat3(
                &g.u_normal_matrix,
                &Mat3::from_quat(inst.rotation).to_cols_array(),
            );
            g.program
                .set_vec4_array(&g.u_flex, &aircraft.flex_rows(&inst.anim));
            g.program
                .set_vec4_array(&g.u_bones, &rig.rig.pose(&inst.anim).rows());
            let tint = mesh
                .material
                .and_then(|m| aircraft.materials.get(m))
                .map_or([0.0, 0.0, 0.0, 0.2], |m| m.base_color_factor);
            g.program.set_vec4(&g.u_base_color_factor, tint);
            gl.draw_indexed_triangles(&mesh.vao, 0, mesh.index_count)?;
        }
        Ok(())
    }
}

/// The aircraft of one kind, with their places in the whole list.
fn of_model(
    instances: &[AircraftInstance],
    model: u8,
) -> impl Iterator<Item = (usize, &AircraftInstance)> {
    instances
        .iter()
        .enumerate()
        .filter(move |(_, a)| a.model == model)
}

/// Draws what hangs on one jet, with the bound jointed program.
#[allow(clippy::too_many_arguments)]
fn draw_stores(
    gl: &Gl,
    aircraft: &AircraftGpu,
    inst: &AircraftInstance,
    lod_idx: usize,
    tier: QualityTier,
    pbr: &PbrProgram,
    potato: &PotatoProgram,
    inst_mat: Mat4,
) -> Result<(), GlError> {
    let Some(stores) = &aircraft.stores else {
        return Ok(());
    };
    match stores.visible(&inst.anim, lod_idx) {
        Some(visible) => {
            let flex = aircraft.flex_rows(&inst.anim);
            draw_store(gl, tier, pbr, potato, stores, visible, inst_mat, &flex)
        }
        None => Ok(()),
    }
}

/// `u_flex` of a jet or bomb that is not bent.
pub(super) const UNBENT: [[f32; 4]; 5] = [[0.0; 4]; 5];

/// Draws the stores mesh `visible` with the jointed program in use.
#[allow(clippy::too_many_arguments)]
fn draw_store(
    gl: &Gl,
    tier: QualityTier,
    pbr: &PbrProgram,
    potato: &PotatoProgram,
    stores: &StoresGpu,
    (mesh, rows, mat): Visible<'_>,
    model: Mat4,
    flex: &[[f32; 4]; 5],
) -> Result<(), GlError> {
    let use_potato = tier == QualityTier::Potato;
    if use_potato {
        potato.program.set_vec4_array(&potato.u_flex, flex);
        potato.program.set_vec4_array(&potato.u_bones, &rows);
    } else {
        pbr.program.set_vec4_array(&pbr.u_flex, flex);
        pbr.program.set_vec4_array(&pbr.u_bones, &rows);
    }
    if tier == QualityTier::High
        && let Some(tex) = mat
            .and_then(|m| m.normal_tex)
            .and_then(|i| stores.images.get(i))
    {
        tex.bind(4)?;
    }
    draw_with_material(
        gl,
        use_potato,
        pbr,
        potato,
        (&mesh.vao, mesh.index_count),
        model,
        mat,
        Paint {
            images: &stores.images,
            livery: None,
            light: 1.0,
        },
    )
}

#[allow(clippy::too_many_arguments)]
fn draw_with_material(
    gl: &Gl,
    use_potato: bool,
    pbr: &PbrProgram,
    potato: &PotatoProgram,
    (vao, index_count): (&VertexArray, usize),
    model: Mat4,
    mat: Option<&MaterialData>,
    Paint {
        images,
        livery,
        light,
    }: Paint<'_>,
) -> Result<(), GlError> {
    let normal_mat = Mat3::from_mat4(model).inverse().transpose();
    let double_sided = mat.is_none_or(|m| m.double_sided);
    gl.set_cull(if double_sided {
        CullMode::None
    } else {
        CullMode::Back
    });

    let [r, g, b, a] = mat.map_or([1.0; 4], |m| m.base_color_factor);
    let base_color = [r * light, g * light, b * light, a];
    let base_tex = mat
        .and_then(|m| m.base_color_tex)
        .and_then(|i| images.get(i));
    let base_tex = livery.map(|l| &l.picture).or(base_tex);
    let orm_tex = mat.and_then(|m| m.orm_tex).and_then(|i| images.get(i));

    if let Some(tex) = base_tex {
        tex.bind(0)?;
    }

    if use_potato {
        potato
            .program
            .set_mat4(&potato.u_model, &model.to_cols_array());
        potato
            .program
            .set_mat3(&potato.u_normal_matrix, &normal_mat.to_cols_array());
        potato
            .program
            .set_vec4(&potato.u_base_color_factor, base_color);
        potato.program.set_f32(
            &potato.u_has_base_tex,
            if base_tex.is_some() { 1.0 } else { 0.0 },
        );
        potato
            .program
            .set_f32(&potato.u_two_sided, if double_sided { 1.0 } else { 0.0 });
    } else {
        if let Some(orm) = orm_tex {
            orm.bind(1)?;
        }
        pbr.program.set_mat4(&pbr.u_model, &model.to_cols_array());
        pbr.program
            .set_mat3(&pbr.u_normal_matrix, &normal_mat.to_cols_array());
        pbr.program.set_vec4(&pbr.u_base_color_factor, base_color);
        pbr.program.set_f32(
            &pbr.u_has_base_tex,
            if base_tex.is_some() { 1.0 } else { 0.0 },
        );
        pbr.program.set_f32(
            &pbr.u_has_orm_tex,
            if orm_tex.is_some() { 1.0 } else { 0.0 },
        );
        pbr.program.set_f32(
            &pbr.u_metallic_factor,
            mat.map_or(0.1, |m| m.metallic_factor) * light,
        );
        pbr.program.set_f32(
            &pbr.u_roughness_factor,
            // Soot is dull.
            mat.map_or(0.55, |m| m.roughness_factor) * livery.map_or(1.0, |l| l.roughness)
                + 1.2 * (1.0 - light),
        );
        pbr.program
            .set_f32(&pbr.u_livery, if livery.is_some() { 1.0 } else { 0.0 });
        pbr.program
            .set_f32(&pbr.u_two_sided, if double_sided { 1.0 } else { 0.0 });
    }

    gl.draw_indexed_triangles(vao, 0, index_count)
}

/// Radius of the plume's bounding cylinder in nozzle radii (`BOUND` in
/// `afterburner.frag`).
const PLUME_BOUND: f32 = 1.5;

/// Size of a flat flame against its nozzle: an ellipse that nearly fills it.
const FLAT_FLAME: f32 = 1.12;

/// Exit radii of a model that does not give its own: the F-16C's, whose petals
/// move, and those of models without a rig.
pub(super) const MOVING_EXIT_M: [f32; 2] = [0.32, 0.46];

pub(super) const FIXED_EXIT_M: f32 = 0.44;

/// Which side of the jet a nozzle is on: `1.0` port, `-1.0` starboard and
/// `0.0` the middle.
pub(super) fn side_of(anchor: Vec3) -> f32 {
    if anchor.x.abs() < 0.1 {
        0.0
    } else {
        anchor.x.signum()
    }
}

/// Nozzle exit radius and visible flame length, metres.
pub(super) fn plume_size_m([narrow, wide]: [f32; 2], nozzle_open: f32, ab: f32) -> (f32, f32) {
    let radius = narrow + (wide - narrow) * nozzle_open.clamp(0.0, 1.0);
    (radius, 1.8 + 6.2 * ab.clamp(0.0, 1.0))
}

/// Closed cylinder around the plume, wound counter-clockwise from outside.
fn build_plume_mesh(gl: &Gl) -> Result<PlumeMesh, GlError> {
    const SEGMENTS: u16 = 16;
    // Circumscribed, so the flat sides stay outside the round volume.
    let radius = PLUME_BOUND / (0.5 * TAU / f32::from(SEGMENTS)).cos();
    let mut vbytes = Vec::new();
    let mut push = |v: [f32; 3]| vbytes.extend(v.iter().flat_map(|c| c.to_le_bytes()));
    for s in 0..SEGMENTS {
        let (sn, cs) = (f32::from(s) / f32::from(SEGMENTS) * TAU).sin_cos();
        push([cs * radius, sn * radius, 0.0]);
        push([cs * radius, sn * radius, -1.0]);
    }
    push([0.0, 0.0, 0.0]);
    push([0.0, 0.0, -1.0]);
    let (front, back) = (2 * SEGMENTS, 2 * SEGMENTS + 1);
    let mut ibytes = Vec::new();
    for s in 0..SEGMENTS {
        let (a, b) = (2 * s, 2 * ((s + 1) % SEGMENTS));
        for idx in [
            [a, a + 1, b],
            [b, a + 1, b + 1],
            [front, a, b],
            [back, b + 1, a + 1],
        ]
        .concat()
        {
            ibytes.extend_from_slice(&idx.to_le_bytes());
        }
    }

    let mut vbo = gl.create_buffer(BufferKind::Vertex, BufferUsage::Static)?;
    vbo.upload(&vbytes)?;
    let mut ibo = gl.create_buffer(BufferKind::Index, BufferUsage::Static)?;
    ibo.upload(&ibytes)?;
    let vao = gl.create_vertex_array(
        &vbo,
        Some((&ibo, IndexType::U16)),
        12,
        &[VertexAttribute {
            location: 0,
            components: 3,
            kind: AttribKind::F32,
            offset: 0,
        }],
    )?;
    Ok(PlumeMesh {
        vao,
        _vbo: vbo,
        _ibo: ibo,
        index_count: ibytes.len() / 2,
    })
}

fn build_shadow_quad(gl: &Gl) -> Result<ShadowQuad, GlError> {
    let verts: [[f32; 2]; 6] = [
        [-1.0, -1.0],
        [1.0, -1.0],
        [1.0, 1.0],
        [-1.0, -1.0],
        [1.0, 1.0],
        [-1.0, 1.0],
    ];
    let mut vbytes = Vec::with_capacity(6 * 8);
    for v in verts {
        vbytes.extend_from_slice(&v[0].to_le_bytes());
        vbytes.extend_from_slice(&v[1].to_le_bytes());
    }
    let mut vbo = gl.create_buffer(BufferKind::Vertex, BufferUsage::Static)?;
    vbo.upload(&vbytes)?;
    let vao = gl.create_vertex_array(
        &vbo,
        None,
        8,
        &[VertexAttribute {
            location: 0,
            components: 2,
            kind: AttribKind::F32,
            offset: 0,
        }],
    )?;
    Ok(ShadowQuad { vao, _vbo: vbo })
}
