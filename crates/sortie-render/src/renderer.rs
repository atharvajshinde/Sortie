//! Frame orchestration.

use sortie_gl::{CubeTarget, Gl, GlError, TextureFormat, Viewport};
use sortie_terrain::Terrain;

use crate::atmosphere::QualityTier;
use crate::hud;
use crate::lit::{LitPass, view_projection};
use crate::mesh::{GpuMesh, MeshData};
use crate::overlay::Overlay;
use crate::profiler::Profiler;
use crate::scene::Scene;
use crate::sky::{SKY_CUBE_SIZE, SkyPalette, SkyPass};
use crate::terrain::{TerrainGpu, TerrainPass};

/// Errors from the renderer.
#[derive(Debug, thiserror::Error)]
pub enum RenderError {
    /// A GL-level failure.
    #[error(transparent)]
    Gl(#[from] GlError),
}

/// Tessellation of the test torus: 2 304 triangles, smooth at 720p.
const TEST_TORUS_RINGS: u32 = 48;
const TEST_TORUS_SIDES: u32 = 24;

/// Cache key for the baked sky environment cubemap.
#[derive(Debug, Clone, Copy, PartialEq)]
struct SkyCubeKey {
    sun_dir: [f32; 3],
    palette: SkyPalette,
    plain_albedo: [f32; 3],
    plain_y_m: f32,
}

/// The renderer: passes plus profiler, bound to one GL context.
#[derive(Debug)]
pub struct Renderer {
    gl: Gl,
    sky: SkyPass,
    sky_cube: CubeTarget,
    sky_cube_key: Option<SkyCubeKey>,
    terrain_pass: TerrainPass,
    terrain_gpu: Option<TerrainGpu>,
    lit: LitPass,
    test_mesh: GpuMesh,
    fighter_proxy: GpuMesh,
    overlay: Overlay,
    /// Frame statistics and the profiler panel.
    pub profiler: Profiler,
}

impl Renderer {
    /// Creates every pass up front (shader compiles and uploads happen here,
    /// never mid-frame).
    pub fn new(gl: Gl) -> Result<Self, RenderError> {
        let sky = SkyPass::new(&gl)?;
        let sky_cube = gl.create_cube_target(SKY_CUBE_SIZE, TextureFormat::Rgba8)?;
        let terrain_pass = TerrainPass::new(&gl)?;
        let lit = LitPass::new(&gl)?;
        let test_mesh = GpuMesh::upload(
            &gl,
            &MeshData::livery_torus(1.0, 0.35, TEST_TORUS_RINGS, TEST_TORUS_SIDES),
        )?;
        let fighter_proxy = GpuMesh::upload(&gl, &MeshData::fighter_proxy())?;
        let overlay = Overlay::new(&gl)?;
        let profiler = Profiler::new(&gl)?;
        gl.check_errors("renderer initialisation")?;
        Ok(Self {
            gl,
            sky,
            sky_cube,
            sky_cube_key: None,
            terrain_pass,
            terrain_gpu: None,
            lit,
            test_mesh,
            fighter_proxy,
            overlay,
            profiler,
        })
    }

    /// Uploads a terrain map to the GPU for rendering under `tier`.
    pub fn load_terrain(
        &mut self,
        terrain: &Terrain,
        tier: QualityTier,
    ) -> Result<(), RenderError> {
        let gpu = TerrainGpu::upload(&self.gl, terrain, tier)?;
        self.terrain_gpu = Some(gpu);
        self.sky_cube_key = None;
        self.gl.check_errors("terrain upload")?;
        Ok(())
    }

    /// True if a terrain map is currently loaded on the GPU.
    pub fn has_terrain(&self) -> bool {
        self.terrain_gpu.is_some()
    }

    /// The GL handle.
    pub fn gl(&self) -> &Gl {
        &self.gl
    }

    /// Records timing for a presented frame and closes its statistics.
    pub fn record_frame(&mut self, cpu: std::time::Duration, interval: std::time::Duration) {
        self.profiler.record_frame(cpu, interval, &self.gl);
    }

    /// Renders one frame into the currently bound framebuffer of `width` x
    /// `height` pixels. The caller presents or reads it back afterwards.
    ///
    /// Note: if the caller had a non-default framebuffer bound (e.g. an
    /// offscreen capture target) and the sky cubemap needs rebaking on this
    /// frame, call [`Self::prepare_sky_cube`] before binding the target.
    pub fn prepare_sky_cube(&mut self, scene: &Scene) -> Result<(), RenderError> {
        let (plain_albedo, plain_y_m) = match &self.terrain_gpu {
            Some(t) if scene.show_terrain => (t.distant_plain_linear(), t.base_level_m()),
            _ => (scene.palette.ground.to_linear(), 0.0),
        };
        let key = SkyCubeKey {
            sun_dir: scene.view.sun_dir,
            palette: scene.palette,
            plain_albedo,
            plain_y_m,
        };
        if self.sky_cube_key != Some(key) {
            self.sky.bake_cube(
                &self.gl,
                &self.sky_cube,
                &scene.view,
                &scene.palette,
                plain_albedo,
                plain_y_m,
            )?;
            self.sky_cube_key = Some(key);
        }
        Ok(())
    }

    /// Renders one frame into the currently bound framebuffer of `width` x
    /// `height` pixels. The caller presents or reads it back afterwards.
    pub fn render(&mut self, width: u32, height: u32, scene: &Scene) -> Result<(), RenderError> {
        let (plain_albedo, plain_y_m) = match &self.terrain_gpu {
            Some(t) if scene.show_terrain => (t.distant_plain_linear(), t.base_level_m()),
            _ => (scene.palette.ground.to_linear(), 0.0),
        };

        self.profiler.begin_gpu_frame();
        self.gl.set_viewport(Viewport::full(width, height))?;
        self.gl.clear_frame([0.0, 0.0, 0.0, 1.0]);

        let view_proj = view_projection(&scene.view);

        // Draw opaque terrain and meshes BEFORE the sky so early-Z skips
        // shading full-screen sky pixels covered by the ground or aircraft.
        if scene.show_terrain
            && let Some(terrain_gpu) = &mut self.terrain_gpu
        {
            self.terrain_pass
                .draw(&self.gl, terrain_gpu, scene, view_proj, &self.sky_cube)?;
        }

        if scene.test_mesh.is_some() || scene.fighter_proxy.is_some() {
            self.lit.begin(
                &self.gl,
                &scene.view,
                &scene.palette,
                plain_albedo,
                view_proj,
            );
            if let Some(instance) = &scene.test_mesh {
                self.lit.draw(&self.gl, &self.test_mesh, instance)?;
            }
            if let Some(instance) = &scene.fighter_proxy {
                self.lit.draw(&self.gl, &self.fighter_proxy, instance)?;
            }
        }

        self.sky.draw(
            &self.gl,
            &scene.view,
            &scene.palette,
            plain_albedo,
            plain_y_m,
        )?;

        self.overlay.clear();
        if let Some(hud_state) = &scene.hud {
            hud::draw_hud(&mut self.overlay, width, height, hud_state);
        }
        self.profiler.draw(&mut self.overlay, height);
        self.overlay.draw(&self.gl, width, height)?;
        self.profiler.end_gpu_frame();

        if cfg!(debug_assertions) {
            self.gl.check_errors("frame")?;
        }
        Ok(())
    }
}
