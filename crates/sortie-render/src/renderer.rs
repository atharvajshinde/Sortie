//! Frame orchestration.

use std::sync::Arc;

use glam::{Mat4, Vec3, Vec4};
use sortie_assets::{AircraftExternalBundle, Control, ModelAsset};
use sortie_core::sky_effects::SkyEffects;
use sortie_gl::{CompressedFormat, CubeTarget, Gl, GlError, TextureFormat, Viewport};
use sortie_terrain::Terrain;
use sortie_terrain::near::Surface;
use sortie_terrain::pack::{Pack, PackHeights};

use crate::air::{AirLight, luminance};
use crate::aircraft::{AircraftAnim, AircraftGpu, AircraftInstance, AircraftPass};
use crate::atmosphere::QualityTier;
use crate::avionics::CameraLook;
use crate::canopy::{CanopyTracker, DazzlePass};
use crate::cinema::{CinemaView, Lens};
use crate::cloud_light::CloudLight;
use crate::clouds::{CloudFrame, in_murk};
use crate::cockpit::{CockpitGpu, CockpitLight, CockpitPass};
use crate::effects::{EffectLight, EffectsPass};
use crate::hud;
use crate::hud_glass::HudGlass;
use crate::jet_lights::JetLightPass;
use crate::jumper::JumperPass;
use crate::lamp::Beam;
use crate::lightning::Lightning;
use crate::lit::{LitPass, view_projection};
use crate::livery::{self, LiveryGpu, LiveryNumbers, LiveryPicture};
use crate::mesh::{GpuMesh, MeshData};
use crate::near_lamps::Lamps;
use crate::night::NightPass;
use crate::overlay::Overlay;
use crate::people::{PeoplePass, ShadowLight};
use crate::profiler::Profiler;
use crate::scene::Scene;
use crate::sea::GroundLook;
use crate::sections::Section;
use crate::sensor::SensorCamera;
use crate::ships::ShipPass;
use crate::sky::{SKY_CUBE_SIZE, SeaBeyond, SkyPalette, SkyPass};
use crate::terrain::{PackLook, TerrainGpu, TerrainPass};
use crate::title_card::TitleCard;
use crate::uploads::UploadLimit;
use crate::vision::VisionPass;

/// Errors from the renderer.
#[derive(Debug, thiserror::Error)]
pub enum RenderError {
    /// A GL-level failure.
    #[error(transparent)]
    Gl(#[from] GlError),
    /// The overlay's embedded font atlas did not decode.
    #[error(transparent)]
    Overlay(#[from] crate::overlay::OverlayError),
}

/// A view that puts every point outside the picture. Drivers finish a program
/// when something is first drawn with it, which can take a tenth of a second.
/// Passes whose things may first come into sight in flight draw one triangle
/// with this in their first frame, while the game still loads.
pub(crate) const NOWHERE: Mat4 = Mat4::from_cols(
    Vec4::ZERO,
    Vec4::ZERO,
    Vec4::ZERO,
    Vec4::new(2.0, 2.0, 2.0, 1.0),
);

/// Tessellation of the test torus: 2 304 triangles, smooth at 720p.
const TEST_TORUS_RINGS: u32 = 48;
const TEST_TORUS_SIDES: u32 = 24;

/// Climb after which the sky environment cubemap is baked again, in metres.
const SKY_CUBE_STEP_M: f32 = 250.0;

/// Cache key for the baked sky environment cubemap.
#[derive(Debug, Clone, Copy, PartialEq)]
struct SkyCubeKey {
    palette: SkyPalette,
    plain_albedo: [f32; 3],
    plain_y_m: f32,
    altitude_step: i32,
    weather: sortie_core::sky_state::Weather,
}

/// The light as the camera of a helmet shows it: a dark night becomes green
/// daylight, and the day stays as it is.
fn seen_at_night(light: &AirLight, strength: f32) -> AirLight {
    /// As bright as a clouded day (estimated).
    const ENOUGH: f32 = 0.3;
    /// Most that the camera adds (estimated).
    const MOST: f32 = 400.0;
    let now = luminance(light.sky_ambient) + luminance(light.sun);
    if strength <= 0.0 || now >= ENOUGH {
        return *light;
    }
    let gain = 1.0 + strength * ((ENOUGH / now.max(1e-6)).min(MOST) - 1.0);
    let green = |c: [f32; 3]| {
        let l = luminance(c) * gain;
        [0.35 * l, 1.2 * l, 0.45 * l]
    };
    AirLight {
        sun: green(light.sun),
        sky_ambient: green(light.sky_ambient),
        ground_ambient: green(light.ground_ambient),
        horizon: green(light.horizon),
        ..*light
    }
}

/// The light a sky cubemap was baked in.
#[derive(Debug, Clone, Copy)]
struct SkyCubeLight {
    sun_dir: Vec3,
    ambient: f32,
}

impl SkyCubeLight {
    fn of(scene: &Scene, palette: &SkyPalette) -> Self {
        Self {
            sun_dir: Vec3::from_array(scene.view.sun_dir),
            ambient: palette.light.sky_ambient.iter().sum(),
        }
    }

    /// True while reflections baked in this light still look right in `now`:
    /// the sun within a quarter of a degree and the sky within 2%.
    fn serves(&self, now: &Self) -> bool {
        (self.sun_dir - now.sun_dir).length() < 0.0044
            && (now.ambient / self.ambient - 1.0).abs() < 0.02
    }
}

/// The renderer: passes plus profiler, bound to one GL context.
#[derive(Debug)]
pub struct Renderer {
    gl: Gl,
    sky: SkyPass,
    /// Replaces it over a map with a sea.
    sky_sea: Option<SkyPass>,
    air: crate::air::AirState,
    sky_cube: CubeTarget,
    sky_cube_key: Option<(SkyCubeKey, SkyCubeLight)>,
    /// Finish background sky work within the frame that asks for it.
    wait_for_sky: bool,
    terrain_pass: TerrainPass,
    terrain_gpu: Option<TerrainGpu>,
    clouds: Option<crate::clouds::CloudLayer>,
    night: Option<NightPass>,
    scenery: Option<crate::scenery::SceneryLayer>,
    /// See [`Self::set_patient`].
    patient: bool,
    /// See [`Self::set_pack`].
    pack: Option<Arc<Pack>>,
    aircraft_pass: AircraftPass,
    jet_lights: JetLightPass,
    cockpit_pass: CockpitPass,
    vision: VisionPass,
    /// Loaded kinds of jet; the first is the player's.
    fleet: Vec<AircraftGpu>,
    hero_cockpit: Option<CockpitGpu>,
    tier: QualityTier,
    lit: LitPass,
    test_mesh: GpuMesh,
    effects: EffectsPass,
    overlay: Overlay,
    post: crate::post::PostPass,
    motion: crate::motion::MotionTracker,
    /// Part of the frame the shutter stays open; 0 turns motion blur off.
    shutter: f32,
    canopy: CanopyTracker,
    dazzle: DazzlePass,
    /// Strength of the canopy's bending and glare; 0 leaves the glass out.
    canopy_glass: f32,
    /// See [`Self::set_cinema`].
    cinema: bool,
    sky_effects: SkyEffects,
    /// Frame time dynamic resolution aims for, in milliseconds.
    target_frame_ms: f32,
    aircraft_shadow: Option<crate::sun_shadow::AircraftShadow>,
    jumpers: JumperPass,
    people: Option<PeoplePass>,
    /// Loading the people failed; it is not tried again.
    no_people: bool,
    people_level: Option<usize>,
    ships: Option<ShipPass>,
    /// Loading the ships failed; it is not tried again.
    no_ships: bool,
    /// Cameras for targets and for the HUD.
    cameras: [SensorCamera; 2],
    /// Frame statistics and the profiler panel.
    pub profiler: Profiler,
}

impl Renderer {
    /// Creates every pass up front (shader compiles and uploads happen here,
    /// never mid-frame).
    pub fn new(gl: Gl) -> Result<Self, RenderError> {
        let sky = SkyPass::new(&gl)?;
        let air = crate::air::AirState::new(&gl)?;
        let sky_cube = gl.create_cube_target(SKY_CUBE_SIZE, TextureFormat::Rgba8)?;
        let terrain_pass = TerrainPass::new(&gl, GroundLook::default(), None)?;
        let aircraft_pass = AircraftPass::new(&gl)?;
        let jet_lights = JetLightPass::new(&gl)?;
        let cockpit_pass = CockpitPass::new(&gl)?;
        let vision = VisionPass::new(&gl)?;
        let lit = LitPass::new(&gl)?;
        let test_mesh = GpuMesh::upload(
            &gl,
            &MeshData::livery_torus(1.0, 0.35, TEST_TORUS_RINGS, TEST_TORUS_SIDES),
        )?;
        let effects = EffectsPass::new(&gl)?;
        let overlay = Overlay::new(&gl)?;
        let post = crate::post::PostPass::new(&gl)?;
        let dazzle = DazzlePass::new(&gl)?;
        let jumpers = JumperPass::new(&gl)?;
        let profiler = Profiler::new(&gl)?;
        gl.check_errors("renderer initialisation")?;
        Ok(Self {
            gl,
            sky,
            sky_sea: None,
            air,
            sky_cube,
            sky_cube_key: None,
            wait_for_sky: false,
            terrain_pass,
            terrain_gpu: None,
            clouds: None,
            night: None,
            scenery: None,
            patient: false,
            pack: None,
            aircraft_pass,
            jet_lights,
            cockpit_pass,
            vision,
            fleet: Vec::new(),
            hero_cockpit: None,
            tier: QualityTier::Medium,
            lit,
            test_mesh,
            effects,
            overlay,
            post,
            motion: crate::motion::MotionTracker::default(),
            shutter: 0.0,
            canopy: CanopyTracker::default(),
            dazzle,
            canopy_glass: 0.0,
            cinema: false,
            sky_effects: SkyEffects::default(),
            target_frame_ms: crate::post::TARGET_FRAME_MS,
            aircraft_shadow: None,
            jumpers,
            people: None,
            no_people: false,
            people_level: None,
            ships: None,
            no_ships: false,
            cameras: Default::default(),
            profiler,
        })
    }

    /// Uploads a terrain map to the GPU for rendering under `tier`.
    pub fn load_terrain(
        &mut self,
        terrain: &Terrain,
        tier: QualityTier,
    ) -> Result<(), RenderError> {
        // Free the previous map first: two would not fit the memory budget.
        self.terrain_gpu = None;
        self.clouds = None;
        self.scenery = None;
        // The lowest tier could not show what a pack adds.
        let pack = self.pack.clone().filter(|_| tier != QualityTier::Potato);
        let heights = pack.clone().map(PackHeights::new);
        let surface = Arc::new(Surface::new(terrain).with_pack(heights));
        let gpu = TerrainGpu::upload(&self.gl, terrain, surface.clone(), pack.clone(), tier)?;
        self.terrain_gpu = Some(gpu);
        let look = GroundLook::of(terrain, tier);
        let tiles = pack.as_ref().map(|p| PackLook {
            colour: p.info().colour,
        });
        if self.terrain_pass.look() != look || self.terrain_pass.pack_look() != tiles {
            self.terrain_pass = TerrainPass::new(&self.gl, look, tiles)?;
            self.sky_sea = if look.has_sea() {
                Some(SkyPass::with_sea(&self.gl, look)?)
            } else {
                None
            };
        }
        self.clouds = Some(crate::clouds::CloudLayer::new(&self.gl, terrain, tier)?);
        self.night = Some(NightPass::new(&self.gl, tier)?);
        self.scenery = Some(crate::scenery::SceneryLayer::new(
            &self.gl,
            terrain,
            surface,
            pack.as_deref(),
            tier,
        )?);
        self.tier = tier;
        self.sky_cube_key = None;
        // The first ship in sight would stop the flight while all are read.
        // The lowest tier rather saves the memory where no ship ever comes.
        if look.has_sea() && tier != QualityTier::Potato {
            self.load_ships();
        }
        self.gl.check_errors("terrain upload")?;
        Ok(())
    }

    /// Uploads the external multi-LOD aircraft bundle and optional 3D cockpit.
    pub fn load_aircraft(
        &mut self,
        bundle: &AircraftExternalBundle,
        cockpit: Option<&ModelAsset>,
        tier: QualityTier,
    ) -> Result<(), RenderError> {
        let gpu = AircraftGpu::upload(&self.gl, bundle, tier)?;
        tracing::info!(
            "uploaded aircraft `{}` ({}) — shared textures {:.2} MB",
            gpu.id,
            tier.name(),
            gpu.texture_bytes() as f64 / (1024.0 * 1024.0)
        );
        self.fleet = vec![gpu];
        self.aircraft_shadow = match tier {
            QualityTier::High => Some(crate::sun_shadow::AircraftShadow::new(&self.gl)?),
            _ => None,
        };
        if let Some(cp) = cockpit {
            let cp_gpu = CockpitGpu::upload(&self.gl, cp, &bundle.id, tier)?;
            tracing::info!(
                "uploaded cockpit `{}` ({}) — textures {:.2} MB",
                cp_gpu.id,
                tier.name(),
                cp_gpu.texture_bytes() as f64 / (1024.0 * 1024.0)
            );
            self.hero_cockpit = Some(cp_gpu);
        } else {
            self.hero_cockpit = None;
        }
        self.tier = tier;
        self.gl.check_errors("aircraft upload")?;
        Ok(())
    }

    /// Puts the switches into the loaded cockpit. Call after
    /// [`Renderer::load_aircraft`].
    pub fn load_switches(
        &mut self,
        model: &ModelAsset,
        controls: &[Control],
    ) -> Result<(), RenderError> {
        if let Some(cp) = &mut self.hero_cockpit {
            cp.load_switches(&self.gl, model, controls)?;
            self.gl.check_errors("switch upload")?;
        }
        Ok(())
    }

    /// Seats the player's own body in the loaded cockpit. Call after
    /// [`Renderer::load_aircraft`].
    pub fn load_pilot(&mut self, model: &ModelAsset) -> Result<(), RenderError> {
        if let Some(cp) = &mut self.hero_cockpit {
            cp.load_pilot(&self.gl, model, self.tier)?;
            self.gl.check_errors("pilot upload")?;
        }
        Ok(())
    }

    /// Uploads another kind of jet to be seen from outside, beside the
    /// player's. [`Renderer::load_aircraft`] forgets it again.
    pub fn add_aircraft(&mut self, bundle: &AircraftExternalBundle) -> Result<(), RenderError> {
        self.fleet
            .push(AircraftGpu::upload(&self.gl, bundle, self.tier)?);
        self.gl.check_errors("aircraft upload")?;
        Ok(())
    }

    /// Forgets every kind of jet but the player's.
    pub fn drop_added_aircraft(&mut self) {
        self.fleet.truncate(1);
    }

    /// How [`LiveryPicture::new`] must store pictures for this renderer.
    pub fn livery_format(&self) -> Option<CompressedFormat> {
        livery::block_format(&self.gl, self.tier)
    }

    /// Uploads one more paint for the loaded kind of jet `jet`; `roughness`
    /// multiplies the model's. Does nothing if the jet is not loaded, has the
    /// paint already, or Potato's memory has no room for it.
    pub fn add_livery(
        &mut self,
        jet: &str,
        id: &str,
        picture: &LiveryPicture,
        roughness: f32,
    ) -> Result<(), RenderError> {
        let there: usize = self.fleet.iter().map(|a| a.liveries().len()).sum();
        let plain = self.livery_format().is_none();
        if self.tier == QualityTier::Potato && plain && there >= livery::MAX_PLAIN_ON_POTATO {
            tracing::warn!("no texture memory for {jet} `{id}`; it wears the standard paint");
            return Ok(());
        }
        let Some(ac) = self.fleet.iter_mut().find(|a| a.id == jet) else {
            return Ok(());
        };
        if ac.liveries().iter().all(|l| l.id != id) {
            let paint = LiveryGpu::upload(&self.gl, id, picture, roughness, self.tier)?;
            ac.liveries_mut().push(paint);
            self.gl.check_errors("livery upload")?;
        }
        Ok(())
    }

    /// Forgets the added paints for which `wanted(jet, livery)` is false. This
    /// changes the numbers of those that stay.
    pub fn keep_liveries(&mut self, wanted: impl Fn(&str, &str) -> bool) {
        for ac in &mut self.fleet {
            let jet = ac.id.clone();
            ac.liveries_mut().retain(|l| wanted(&jet, &l.id));
        }
    }

    /// The numbers of the loaded paints, for `AircraftInstance::livery`.
    pub fn livery_numbers(&self) -> LiveryNumbers {
        let ids = |a: &AircraftGpu| a.liveries().iter().map(|l| l.id.clone()).collect();
        LiveryNumbers(self.fleet.iter().map(|a| (a.id.clone(), ids(a))).collect())
    }

    /// The loaded kinds of jet, as `AircraftInstance::model` counts them.
    pub fn aircraft_ids(&self) -> impl Iterator<Item = &str> {
        self.fleet.iter().map(|a| a.id.as_str())
    }

    /// Uploads the bolt-on stores of the jet loaded last, one list of parts
    /// per loadout.
    pub fn load_stores(
        &mut self,
        model: &ModelAsset,
        loadouts: &[Vec<crate::stores::StorePart>],
    ) -> Result<(), RenderError> {
        if let Some(ac) = self.fleet.last_mut() {
            ac.load_stores(&self.gl, model, loadouts)?;
            self.gl.check_errors("stores upload")?;
        }
        Ok(())
    }

    /// Loads the people of the airbase, if they are not there yet for this
    /// tier. A frame with people does this by itself, but takes long over it,
    /// so call it while loading.
    pub fn load_people(&mut self) {
        let there = self.people.as_ref().is_some_and(|p| p.tier() == self.tier);
        if there || self.no_people {
            return;
        }
        self.people = None;
        let loaded = sortie_core::paths::find_data_dir()
            .ok_or(crate::people::PeopleError::Missing("data directory"))
            .and_then(|data| PeoplePass::load(&self.gl, &data, self.tier));
        match loaded {
            Ok(pass) => self.people = Some(pass),
            Err(e) => {
                tracing::warn!("no people on the base: {e}");
                self.no_people = true;
            }
        }
    }

    /// Loads the ships, if they are not there yet for this tier.
    fn load_ships(&mut self) {
        let there = self.ships.as_ref().is_some_and(|p| p.tier() == self.tier);
        if there || self.no_ships {
            return;
        }
        let data = sortie_core::paths::find_data_dir();
        match data.map(|d| ShipPass::load(&self.gl, &d, self.tier)) {
            Some(Ok(pass)) => self.ships = Some(pass),
            other => {
                tracing::warn!("no ships are drawn: {:?}", other.map(|r| r.err()));
                self.no_ships = true;
            }
        }
    }

    /// Draws every person at one level of detail, or by distance with `None`.
    /// For tools.
    pub fn set_people_level(&mut self, level: Option<usize>) {
        self.people_level = level;
    }

    /// Finishes background sky and shadow work within each frame, so that
    /// images of a moving sun repeat exactly. Slow; for tools.
    pub fn set_wait_for_sky(&mut self, wait: bool) {
        self.wait_for_sky = wait;
        self.overlay.set_patient(wait);
    }

    /// Sets the active rendering quality tier.
    pub fn set_tier(&mut self, tier: QualityTier) {
        self.tier = tier;
    }

    /// Active rendering quality tier.
    pub fn tier(&self) -> QualityTier {
        self.tier
    }

    /// The pack that belongs to the map given to the next
    /// [`Self::load_terrain`].
    pub fn set_pack(&mut self, pack: Option<Arc<Pack>>) {
        self.pack = pack;
    }

    /// Whether each frame waits until everything around the camera is there
    /// (for pictures) or shows what is ready (for play).
    pub fn set_patient(&mut self, patient: bool) {
        self.patient = patient;
    }

    /// True if an external aircraft bundle is loaded.
    pub fn has_aircraft(&self) -> bool {
        !self.fleet.is_empty()
    }

    /// The UI font metrics, for laying out and hit-testing menus.
    pub fn ui_font(&self) -> &crate::font::FontAtlas {
        self.overlay.font()
    }

    /// The GL handle.
    pub fn gl(&self) -> &Gl {
        &self.gl
    }

    /// Records timing for a presented frame and closes its statistics.
    /// `waited` is the part of `interval` spent holding a frame rate limit.
    pub fn record_frame(
        &mut self,
        cpu: std::time::Duration,
        interval: std::time::Duration,
        waited: std::time::Duration,
    ) {
        self.profiler.record_frame(cpu, interval, &self.gl);
        self.post.observe(
            self.profiler.last_gpu(),
            interval.saturating_sub(waited),
            self.target_frame_ms,
        );
    }

    /// Tells dynamic resolution about a frame rate limit, so it does not
    /// blur the picture to beat a rate the player did not ask for.
    pub fn set_frame_limit(&mut self, limit: Option<u16>) {
        self.target_frame_ms = limit.map_or(crate::post::TARGET_FRAME_MS, |l| {
            (1000.0 / f32::from(l.max(1))).max(crate::post::TARGET_FRAME_MS)
        });
    }

    /// Sets how long the shutter stays open, as a part of each frame: 0 is
    /// no motion blur, 0.5 what a film camera does. Not drawn on Potato.
    pub fn set_motion_blur(&mut self, shutter: f32) -> Result<(), RenderError> {
        self.shutter = shutter.clamp(0.0, 1.0);
        self.motion.reset();
        self.prepare_post()
    }

    /// Sets how strongly the canopy bends the view and glares in the sun:
    /// 0 is no glass, 1 natural. Potato only gets a veil from the sun.
    pub fn set_canopy_glass(&mut self, strength: f32) -> Result<(), RenderError> {
        self.canopy_glass = strength.max(0.0);
        self.prepare_post()
    }

    /// Shows the world as a film camera would: a wide lens, stronger glare, a
    /// dark, plain grade and a little grain. Drawings on paper stay as they are.
    pub fn set_cinema(&mut self, on: bool) -> Result<(), RenderError> {
        self.cinema = on;
        self.motion.reset();
        self.prepare_post()
    }

    /// Chooses the pane of the head-up display.
    pub fn set_hud_glass(&mut self, look: HudGlass) {
        self.cockpit_pass.hud_glass.look = look;
    }

    /// Chooses the finishing touches of the sky. Which of them a tier can
    /// draw is another matter.
    pub fn set_sky_effects(&mut self, effects: SkyEffects) -> Result<(), RenderError> {
        self.sky_effects = effects;
        self.prepare_post()
    }

    fn prepare_post(&mut self) -> Result<(), RenderError> {
        let canopy = self.canopy_glass > 0.0 || self.sky_effects.drops;
        let look = crate::post::Look {
            blurred: self.shutter > 0.0,
            canopy,
            cinema: self.cinema,
        };
        Ok(self.post.prepare(&self.gl, look)?)
    }

    /// Pins the 3D resolution scale. With `None` it adapts on Potato and is
    /// full elsewhere.
    pub fn set_render_scale(&mut self, scale: Option<f32>) {
        self.post.set_fixed_scale(scale);
    }

    /// Repaints every cockpit display on the next frame instead of one per
    /// frame, so a single captured frame is complete.
    pub fn refresh_cockpit_displays(&mut self) {
        if let Some(cp) = &mut self.hero_cockpit {
            cp.refresh_displays();
        }
    }

    /// Off-screen work that must finish before the frame's own target is bound:
    /// bakes the 64² sky environment cubemap if the light, air or terrain
    /// changed, and draws the cockpit's displays, sun shadow map and reflection.
    pub fn prepare_sky_cube(&mut self, scene: &Scene) -> Result<(), RenderError> {
        self.profiler.begin_gpu_frame();
        self.profiler.sections.enter(Section::SkyCube);
        let (plain_albedo, plain_y_m) = match &self.terrain_gpu {
            Some(t) if scene.show_terrain => (t.distant_plain_linear(), t.base_level_m()),
            _ => (scene.palette.ground.to_linear(), 0.0),
        };
        let key = SkyCubeKey {
            palette: scene.palette,
            plain_albedo,
            plain_y_m,
            altitude_step: (scene.view.camera_altitude_m / SKY_CUBE_STEP_M).round() as i32,
            weather: scene.clouds.weather,
        };
        let scene = &self.in_its_light(scene, plain_albedo, plain_y_m)?;
        self.look_through_cameras(scene, plain_albedo)?;
        let palette = scene.palette;
        let light = SkyCubeLight::of(scene, &palette);
        if !self
            .sky_cube_key
            .as_ref()
            .is_some_and(|(k, l)| *k == key && l.serves(&light))
        {
            self.sky.bake_cube(
                &self.gl,
                &self.sky_cube,
                &scene.view,
                &palette,
                plain_albedo,
                plain_y_m,
            )?;
            self.sky_cube_key = Some((key, light));
        }
        if let Some(inst) = &scene.cockpit
            && let Some(cp) = &mut self.hero_cockpit
        {
            let light = CockpitLight {
                view: &scene.view,
                palette: &palette,
                ground_linear: plain_albedo,
                view_proj: view_projection(&scene.view),
                sky_cube: &self.sky_cube,
            };
            self.profiler.sections.enter(Section::Displays);
            cp.update(inst, self.cameras[0].picture.as_ref())?;
            self.profiler.sections.enter(Section::CockpitLight);
            self.cockpit_pass.prepare(&self.gl, cp, inst, &light)?;
        }
        self.profiler.sections.enter(Section::JetShadow);
        if let Some(shadow) = &mut self.aircraft_shadow {
            shadow.prepare(&self.gl, &self.fleet, scene, self.tier)?;
        }
        Ok(())
    }

    /// Lets the cameras of the jet draw their small pictures. The cheapest
    /// tier goes without; its screens show marks alone.
    fn look_through_cameras(&mut self, scene: &Scene, plain: [f32; 3]) -> Result<(), RenderError> {
        let wanted = scene.cockpit.as_ref().map(|c| c.avionics.cameras);
        let able = self.tier != QualityTier::Potato && scene.show_terrain;
        for i in 0..self.cameras.len() {
            let mut camera = std::mem::take(&mut self.cameras[i]);
            let done = match wanted.and_then(|w| w[i]).filter(|_| able) {
                None => {
                    camera.stop();
                    Ok(())
                }
                Some(look) => {
                    let gl = self.gl.clone();
                    let now = self.patient;
                    camera.step(&gl, &look, now, |look| {
                        self.draw_for_camera(scene, look, plain)
                    })
                }
            };
            self.cameras[i] = camera;
            done?;
        }
        Ok(())
    }

    /// Ground, ships and jets as a camera sees them, into the bound target.
    fn draw_for_camera(
        &mut self,
        scene: &Scene,
        look: &CameraLook,
        plain: [f32; 3],
    ) -> Result<(), RenderError> {
        let size = crate::sensor::PICTURE as u32;
        let mut scene = scene.clone();
        // A camera on the jet that looks at the jet sees nothing else.
        let filmed = scene.cockpit.as_ref().and_then(|c| c.filmed);
        if let Some(own) = filmed {
            scene.aircraft = vec![own];
        }
        scene.view.camera = look.basis;
        scene.view.vertical_fov_rad = look.fov_rad;
        scene.view.aspect = 1.0;
        let scene = &scene;
        let view_proj = view_projection(&scene.view);
        self.gl.set_viewport(Viewport::full(size, size))?;
        let sky = scene
            .palette
            .light
            .horizon
            .map(|v| v.clamp(0.0, 1.0).sqrt());
        self.gl.clear_frame([sky[0], sky[1], sky[2], 1.0]);
        // The picture is small and what it needs of the ground is mostly round
        // the jet: in play only the pilot's own view orders anything. A patient
        // picture comes before that view, so it has to look for itself.
        let mut stream = self.patient.then(UploadLimit::patient);
        if let Some(terrain) = self.terrain_gpu.as_mut().filter(|_| filmed.is_none()) {
            self.terrain_pass.draw_with_shadows(
                &self.gl,
                terrain,
                scene,
                view_proj,
                &self.sky_cube,
                None,
                None,
                stream.as_mut(),
            )?;
        }
        if let Some(scenery) = self.scenery.as_mut().filter(|_| filmed.is_none()) {
            if let Some(limit) = &mut stream {
                scenery.prepare(scene, limit)?;
            }
            scenery.draw(&self.gl, scene, view_proj, None)?;
        }
        let sea = self.terrain_gpu.as_ref().and_then(TerrainGpu::sea);
        if let (Some(ships), Some(sea), None) = (&mut self.ships, sea, filmed) {
            ships.draw(&self.gl, scene, view_proj, sea)?;
        }
        let lamps = Lamps::default();
        for (ac, k) in self.fleet.iter().zip(0..) {
            if !scene.aircraft.iter().any(|a| a.model == k) {
                continue;
            }
            self.aircraft_pass.draw_external(
                &self.gl,
                (k, ac),
                &scene.aircraft,
                &[],
                true,
                self.tier,
                &scene.view,
                &scene.palette,
                plain,
                view_proj,
                &self.sky_cube,
                None,
                &|_| 1.0,
                &lamps,
            )?;
        }
        Ok(())
    }

    /// Draws the opening card on black into the bound target, `time_s` after
    /// it began. Needs nothing loaded.
    pub fn render_title_card(
        &mut self,
        width: u32,
        height: u32,
        card: &mut TitleCard,
        time_s: f32,
        opacity: f32,
    ) -> Result<(), RenderError> {
        self.gl.set_viewport(Viewport::full(width, height))?;
        self.gl.clear_frame([0.0, 0.0, 0.0, 1.0]);
        self.overlay.clear();
        self.overlay.set_opacity(opacity);
        card.draw(&mut self.overlay, width, height, time_s);
        self.overlay.draw(&self.gl, width, height)?;
        Ok(())
    }

    /// Only the menus of `scene`, on black.
    fn render_dark(
        &mut self,
        width: u32,
        height: u32,
        scene: &Scene,
        opacity: f32,
    ) -> Result<(), RenderError> {
        self.gl.set_viewport(Viewport::full(width, height))?;
        self.gl.clear_frame([0.0, 0.0, 0.0, 1.0]);
        self.overlay.clear();
        self.overlay.set_opacity(opacity);
        if let Some(ui) = &scene.ui_overlay {
            crate::ui_overlay::draw(&mut self.overlay, width, height, 0.0, ui);
        }
        self.overlay.draw(&self.gl, width, height)?;
        self.overlay.set_opacity(1.0);
        Ok(())
    }

    /// Whether cinema mode shows in this scene.
    fn films(&self, scene: &Scene) -> bool {
        self.cinema && scene.studio.is_none()
    }

    /// `scene` with this frame's light filled in. At night `view.sun_dir`
    /// points to the moon, so that whatever is lit or casts a shadow by day
    /// does the same by moonlight.
    fn in_its_light(
        &mut self,
        scene: &Scene,
        plain_albedo: [f32; 3],
        plain_y_m: f32,
    ) -> Result<Scene, GlError> {
        let palette = self.air.resolve(
            &scene.palette,
            &scene.view,
            &scene.night,
            plain_albedo,
            plain_y_m,
            self.wait_for_sky,
        )?;
        let mut palette = palette;
        if let Some(c) = self.clouds.as_ref().filter(|_| scene.show_terrain) {
            let weather = scene.clouds.weather;
            let eye_m = f64::from(scene.view.camera_altitude_m);
            palette.light = in_murk(&palette.light, weather, c.base_m(weather), eye_m);
        }
        let mut lit = Scene {
            palette,
            ..scene.clone()
        };
        lit.view.sun_dir = palette.light.key_dir;
        if self.films(scene) {
            // The lens takes the edges in; the middle keeps its size.
            let v = &mut lit.view;
            let tan = (v.vertical_fov_rad * 0.5).tan() * Lens::widens();
            v.vertical_fov_rad = 2.0 * tan.atan();
        }
        if let Some(c) = &lit.cockpit {
            lit.palette.light = seen_at_night(&lit.palette.light, c.avionics.night_camera);
        }
        Ok(lit)
    }

    /// Adds this frame's lightning and the air of a downpour to `scene`.
    /// Returns what lights and shades single places on the clouds.
    fn add_sky_effects(&self, scene: &mut Scene) -> CloudLight {
        let mut light = CloudLight::default();
        if !self.sky_effects.contrails {
            scene.effects.ribbons.clear();
        }
        let Some(clouds) = self.clouds.as_ref().filter(|_| scene.show_terrain) else {
            return light;
        };
        if self.sky_effects.glory && self.tier != QualityTier::Potato {
            light.add_glory(scene);
        }
        if self.sky_effects.lightning {
            let now = Lightning::at(
                clouds.storms(),
                scene.clouds.time_s,
                scene.clouds.drift_m,
                scene.camera_pos_m,
                clouds.plain_m(),
            );
            for (sky, flash) in scene.palette.light.sky_ambient.iter_mut().zip(now.on_land) {
                *sky += flash;
            }
            light.lamps = now.lamps;
            // Before the contrails, so that these cannot use up the budget.
            scene.effects.ribbons.splice(0..0, now.ribbons);
        }
        if self.sky_effects.rain {
            // The air round a camera in the rain is thicker.
            let rain = clouds.rain(scene) as f32 * crate::rain::EXTINCTION_PER_M;
            let p = &mut scene.palette;
            p.light.haze_per_m += rain;
            let height = scene.view.camera_altitude_m.max(0.0) / p.haze_scale_height_m;
            p.haze_density_per_m += rain * height.exp();
        }
        light
    }

    /// Turns the player's landing or taxi light on the ground.
    fn light_the_ground(&self, scene: &mut Scene) {
        let lamp = self.fleet.first().and_then(|a| a.lights.landing_lamp_m());
        if let (Some(own), Some(lamp_m)) = (&scene.ramp.light, lamp) {
            let l = &mut scene.palette.light;
            let day = luminance(l.sun) * scene.view.sun_dir[1].max(0.0) + luminance(l.sky_ambient);
            l.lamp = Beam::of(own, lamp_m, day);
        }
    }

    /// Everything that lights jets and people at night.
    fn lamps(&self, scene: &Scene) -> Lamps {
        let scenery = self.scenery.as_ref().filter(|_| scene.show_terrain);
        // From the seat the player's jet, which is of kind 0, is not among them.
        let unseen = scene.cockpit.as_ref().and(scene.ramp.light);
        let unseen = unseen.map(|own| AircraftInstance {
            model: 0,
            livery: 0,
            position_rel_m: own.position_rel_m,
            rotation: own.rotation,
            anim: AircraftAnim {
                afterburner_plume: own.reheat,
                nozzle_open: own.reheat,
                ..AircraftAnim::default()
            },
            forced_lod: None,
            agl_m: Some(own.agl_m),
        });
        let reheats = scene.aircraft.iter().chain(&unseen).filter_map(|a| {
            let kind = self.fleet.get(usize::from(a.model))?;
            kind.reheat(a)
        });
        Lamps::new(
            &scene.palette.light,
            scene.view.sun_dir[1],
            self.tier,
            scenery.and_then(|s| s.base_place(scene.camera_pos_m)),
            reheats,
            scene.ramp.light.as_ref(),
        )
    }

    /// Renders one frame into the currently bound framebuffer of `width` x
    /// `height` pixels. The caller presents or reads it back afterwards.
    pub fn render(&mut self, width: u32, height: u32, scene: &Scene) -> Result<(), RenderError> {
        if let Some(opacity) = scene.dark {
            return self.render_dark(width, height, scene, opacity);
        }
        let (plain_albedo, plain_y_m) = match &self.terrain_gpu {
            Some(t) if scene.show_terrain => (t.distant_plain_linear(), t.base_level_m()),
            _ => (scene.palette.ground.to_linear(), 0.0),
        };
        let sun_dir = Vec3::from_array(scene.view.sun_dir);
        let mut scene = self.in_its_light(scene, plain_albedo, plain_y_m)?;

        self.profiler.begin_gpu_frame();
        self.profiler.sections.enter(Section::CloudPrepare);
        let films = self.films(&scene);
        let (rw, rh) = self.post.begin(&self.gl, width, height, self.tier, films)?;
        let jitter = self.post.jitter();
        let motion = if (self.shutter > 0.0 || jitter.is_some()) && self.tier != QualityTier::Potato
        {
            let fleet = &self.fleet;
            self.motion.advance(&scene, |model| {
                fleet
                    .get(usize::from(model))
                    .map_or(crate::motion::DEFAULT_JET_BOX, AircraftGpu::motion_box)
            })
        } else {
            None
        };
        if let Some([x, y]) = jitter {
            let half = (0.5 * scene.view.vertical_fov_rad).tan();
            let camera = &mut scene.view.camera;
            let forward = Vec3::from(camera.forward);
            camera.right = (Vec3::from(camera.right)
                + forward * (2. * half * scene.view.aspect * x / rw as f32))
                .to_array();
            camera.up = (Vec3::from(camera.up) + forward * (2. * half * y / rh as f32)).to_array();
        }
        self.gl.set_viewport(Viewport::full(rw, rh))?;
        if let Some(studio) = &scene.studio {
            let c = studio.paper.0.map(|v| f32::from(v) / 255.0);
            self.gl.clear_frame([c[0], c[1], c[2], 1.0]);
            self.overlay.clear();
            let (w, h) = (width as f32, height as f32);
            for [a, b] in &studio.lines {
                self.overlay.line(
                    a[0] * w,
                    a[1] * h,
                    b[0] * w,
                    b[1] * h,
                    (h / 900.0).max(1.0),
                    studio.ink,
                );
            }
            self.overlay.draw(&self.gl, width, height)?;
        } else {
            self.gl.clear_frame([0.0, 0.0, 0.0, 1.0]);
        }

        if scene.show_terrain
            && let Some(clouds) = &mut self.clouds
        {
            clouds.prepare(&self.gl, &scene, self.wait_for_sky)?;
        }
        let cloud_light = self.add_sky_effects(&mut scene);
        self.light_the_ground(&mut scene);
        let lamps = self.lamps(&scene);
        scene.palette.light.near = lamps.on_ground();
        crate::ships::add_smoke(&mut scene);
        let scene = &scene;
        if !scene.people.is_empty() {
            self.load_people();
        }
        if !scene.ships.ships.is_empty() {
            self.load_ships();
        }
        let clouds = self.clouds.as_ref().filter(|_| scene.show_terrain);
        let sunlight = |rel: Vec3| clouds.map_or(1.0, |c| c.sunlight(scene, rel));
        let mut here = SkyPalette {
            light: scene.palette.light.under_cloud(sunlight(Vec3::ZERO)),
            ..scene.palette
        };
        here.light.near = scene.cockpit.as_ref().map_or_else(Default::default, |c| {
            lamps.round_the_cockpit(c.rotation * Vec3::Y)
        });
        let duller = clouds
            .map(|c| c.light_on_ground())
            .filter(|share| *share < 1.0)
            .map(|share| Scene {
                palette: SkyPalette {
                    light: scene.palette.light.under_cloud(share),
                    ..scene.palette
                },
                ..scene.clone()
            });
        let on_ground = duller.as_ref().unwrap_or(scene);
        let view_proj = view_projection(&scene.view);
        let cockpit_light = CockpitLight {
            view: &scene.view,
            palette: &here,
            ground_linear: plain_albedo,
            view_proj,
            sky_cube: &self.sky_cube,
        };

        // Solid things go nearest first, and the sky after them, so that the
        // early depth test skips what the cockpit, then the ground, will hide.
        self.profiler.sections.enter(Section::Cockpit);
        if let Some(cp_inst) = &scene.cockpit
            && let Some(cp_gpu) = &self.hero_cockpit
        {
            self.cockpit_pass
                .draw_opaque(&self.gl, cp_gpu, cp_inst, self.tier, &cockpit_light)?;
        }

        self.profiler.sections.enter(Section::Terrain);
        if scene.show_terrain
            && let Some(terrain_gpu) = &mut self.terrain_gpu
        {
            let shade = clouds.and_then(|c| c.shade(scene));
            let mut limit = if self.patient {
                UploadLimit::patient()
            } else {
                UploadLimit::for_tier(self.tier)
            };
            self.terrain_pass.draw_with_shadows(
                &self.gl,
                terrain_gpu,
                on_ground,
                view_proj,
                &self.sky_cube,
                shade.as_ref(),
                self.aircraft_shadow.as_ref().and_then(|s| s.frame()),
                Some(&mut limit),
            )?;
            if let Some(scenery) = &mut self.scenery {
                self.profiler.sections.enter(Section::SceneryPrepare);
                scenery.prepare(scene, &mut limit)?;
                self.profiler.sections.enter(Section::Scenery);
                scenery.draw(&self.gl, on_ground, view_proj, shade.as_ref())?;
            }
        }

        let sea = self.terrain_gpu.as_ref().and_then(TerrainGpu::sea);
        if let (true, Some(ships), Some(sea)) = (scene.show_terrain, &mut self.ships, sea) {
            self.profiler.sections.enter(Section::Ships);
            ships.draw(&self.gl, on_ground, view_proj, sea)?;
            ships.lamps(scene, &mut self.jet_lights.others);
        }

        if let Some(instance) = &scene.test_mesh {
            self.lit.begin(
                &self.gl,
                &scene.view,
                &scene.palette,
                plain_albedo,
                view_proj,
            );
            self.lit.draw(&self.gl, &self.test_mesh, instance)?;
        }

        self.profiler.sections.enter(Section::Jets);
        for (ac, k) in self.fleet.iter().zip(0..) {
            // Only the player's jet drops bombs.
            let bombs: &[_] = if k == 0 { &scene.ordnance.bombs } else { &[] };
            if bombs.is_empty() && !scene.aircraft.iter().any(|a| a.model == k) {
                continue;
            }
            self.aircraft_pass.draw_external(
                &self.gl,
                (k, ac),
                &scene.aircraft,
                bombs,
                scene.cockpit.is_some(),
                self.tier,
                &scene.view,
                &scene.palette,
                plain_albedo,
                view_proj,
                &self.sky_cube,
                self.aircraft_shadow.as_ref().and_then(|s| s.self_shadow()),
                &sunlight,
                &lamps,
            )?;
        }

        if scene.show_terrain {
            self.jumpers.draw(
                &self.gl,
                &scene.ordnance,
                !scene.aircraft.is_empty() || scene.cockpit.is_some(),
                self.tier,
                &scene.view,
                &here,
                view_proj,
                (rw, rh),
            )?;
        }

        if !scene.people.is_empty() {
            self.profiler.sections.enter(Section::People);
            if let Some(people) = &mut self.people {
                let sun = Vec3::from_array(scene.view.sun_dir);
                let scenery = self.scenery.as_ref().filter(|_| scene.show_terrain);
                let open = |rel: Vec3| {
                    let at = scene.camera_pos_m + rel.as_dvec3();
                    scenery.map_or(1.0, |s| s.open_to_sun(at, sun))
                };
                let light = ShadowLight {
                    lamps: &lamps,
                    sunlight: &sunlight,
                    open: &open,
                    jet: self.aircraft_shadow.as_ref().and_then(|s| s.frame()),
                };
                let level = self.people_level;
                people.draw(&self.gl, on_ground, view_proj, (rw, rh), level, &light)?;
            }
        }

        self.profiler.sections.enter(Section::Sky);
        if scene.studio.is_none() {
            let beyond = self
                .terrain_gpu
                .as_ref()
                .filter(|_| scene.show_terrain)
                .and_then(TerrainGpu::sea)
                .map(|sea| SeaBeyond {
                    sea,
                    time_s: scene.time_s,
                    eye_xz_m: [scene.camera_pos_m.x as f32, scene.camera_pos_m.z as f32],
                });
            let sky = self
                .sky_sea
                .as_ref()
                .filter(|_| beyond.is_some())
                .unwrap_or(&self.sky);
            sky.draw(
                &self.gl,
                &scene.view,
                &scene.palette,
                plain_albedo,
                plain_y_m,
                beyond,
            )?;
            if let Some(night) = self.night.as_ref().filter(|_| scene.show_terrain) {
                night.draw(&self.gl, scene, view_proj, sun_dir, (rw, rh))?;
            }
        }
        self.profiler.sections.enter(Section::Clouds);
        if scene.show_terrain
            && let Some(clouds) = &mut self.clouds
        {
            let frame = CloudFrame {
                scene,
                view_proj,
                size: (rw, rh),
                light: &cloud_light,
                effects: self.sky_effects,
                opaque: self.post.target(),
            };
            clouds.draw(&self.gl, &frame)?;
        }
        self.profiler.sections.enter(Section::Effects);
        let clouds = self.clouds.as_ref().filter(|_| scene.show_terrain);
        let sight = |rel: Vec3| clouds.map_or(1.0, |c| c.sight(scene, rel));
        for (ac, k) in self.fleet.iter().zip(0..) {
            self.aircraft_pass.draw_plumes(
                &self.gl,
                (k, ac),
                &scene.aircraft,
                self.tier,
                view_proj,
                scene.time_s,
                scene.view.camera_altitude_m,
                &sight,
            )?;
            self.aircraft_pass.draw_glass(
                &self.gl,
                (k, ac),
                &scene.aircraft,
                &scene.view,
                &scene.palette,
                plain_albedo,
                view_proj,
                &self.sky_cube,
                &lamps,
            )?;
        }
        let haze = scene.palette.haze_density_per_m
            * (-scene.view.camera_altitude_m.max(0.0) / scene.palette.haze_scale_height_m).exp();
        let air = |rel: Vec3| (-haze * rel.length()).exp();
        if !scene.aircraft.is_empty() || !self.jet_lights.others.is_empty() {
            self.jet_lights.draw(
                &self.gl,
                &self.fleet,
                &scene.aircraft,
                &scene.view.camera,
                view_proj,
                scene.time_s,
                |rel| air(rel) * sight(rel),
            )?;
        }
        if scene.show_terrain {
            self.jumpers
                .draw_lines(&self.gl, &scene.view, &here, view_proj)?;
        }
        self.effects.draw(
            &self.gl,
            &scene.effects,
            &scene.view.camera,
            scene.view.sun_dir,
            &scene.palette,
            view_proj,
            self.tier,
            &EffectLight {
                seen: &sight,
                smoke_tint: scene.palette.light.smoke_tint(),
                contrail_tint: scene.palette.light.cloud_tint(),
                air: &air,
            },
        )?;

        self.profiler.sections.enter(Section::Glass);
        let mut combiner_proj = None;
        let mut hud_glass = None;
        if let Some(cp_inst) = &scene.cockpit
            && let Some(cp_gpu) = &self.hero_cockpit
        {
            self.cockpit_pass
                .draw_glass(&self.gl, cp_gpu, cp_inst, self.tier, &cockpit_light)?;
            hud_glass = cp_gpu.project_hud_combiner_rect(view_proj, cp_inst, width, height);
            let boresight_rel = cp_inst.rotation * (Vec3::Z * 100.0);
            let clip = view_proj * boresight_rel.extend(1.0);
            if clip.w > 0.01
                && let Some(rect) = hud_glass
            {
                let ndc = clip.truncate() / clip.w;
                let bx = (ndc.x * 0.5 + 0.5) * width as f32;
                let by = (0.5 - ndc.y * 0.5) * height as f32;
                combiner_proj = Some((rect, [bx, by]));
            }
        }

        self.profiler.sections.enter(Section::Post);
        let blur = motion.as_ref().map(|m| (m, self.shutter));
        let wet = clouds
            .filter(|_| self.sky_effects.drops)
            .map_or(0.0, |c| c.wetness(scene));
        let canopy = self.canopy.advance(
            scene,
            self.hero_cockpit.as_ref().map_or("", |c| c.id.as_str()),
            hud_glass,
            [width, height],
            self.canopy_glass,
            wet,
        );
        // Potato's picture may be on the screen already.
        let bends = self.tier != QualityTier::Potato;
        let through = canopy.as_ref().filter(|_| bends);
        let cinema = films.then(|| CinemaView::of(scene));
        self.post
            .end(&self.gl, width, height, blur, through, cinema.as_ref())?;
        if let Some(view) = canopy.filter(|_| !bends) {
            self.dazzle.draw(&self.gl, width, height, &view)?;
        }

        self.profiler.sections.enter(Section::Overlay);
        self.overlay.clear();
        // Marks of the world go where the lens shows the world.
        let size = [width as f32, height as f32];
        let lens = films.then(|| Lens::new(scene.view.aspect));
        let marks = |h: &hud::HudState| lens.map_or(*h, |l| l.marks(h));
        let hud_outside = scene.hud.as_ref().map(marks);
        let hud_inside = scene.cockpit.as_ref().map(|c| marks(&c.hud));
        if let Some((rect, boresight)) = combiner_proj
            && let Some(cp_inst) = &scene.cockpit
        {
            // The symbols lie on the pane, so all of their lines are bent. They
            // are laid out as without the lens, for which the view was widened.
            let wide = if films { Lens::widens() } else { 1.0 };
            let flat = |v: f32, side: f32| (v - 0.5 * side) * wide + 0.5 * side;
            let rect = [
                flat(rect[0], size[0]),
                flat(rect[1], size[1]),
                flat(rect[2], size[0]),
                flat(rect[3], size[1]),
            ];
            let boresight = [flat(boresight[0], size[0]), flat(boresight[1], size[1])];
            self.overlay.set_lens(lens, size);
            let a = &cp_inst.avionics;
            if let (true, Some(p), Some(look)) =
                (a.hud_on(), &self.cameras[1].picture, a.cameras[1])
            {
                let fov = (cp_inst.hud.vertical_fov_rad, look.fov_rad);
                hud::draw_picture(
                    &mut self.overlay,
                    height,
                    (rect, boresight),
                    p,
                    fov,
                    a.hud_picture,
                );
            }
            if cp_inst.avionics.hud_on() && cp_inst.hud.show_symbology {
                hud::draw_cockpit_hud(
                    &mut self.overlay,
                    width,
                    height,
                    &cp_inst.hud,
                    rect,
                    boresight,
                );
            }
            self.overlay.set_lens(None, size);
        } else if let Some(hud_state) = &hud_outside {
            hud::draw_hud(&mut self.overlay, width, height, hud_state);
            hud::draw_guide(&mut self.overlay, width, height, hud_state);
            hud::draw_note(&mut self.overlay, width, height, hud_state);
            hud::draw_steering(&mut self.overlay, width, height, hud_state);
            hud::draw_taxi_hint(&mut self.overlay, width, height, hud_state);
        }
        let flight = scene.cockpit.as_ref().map(|c| &c.hud);
        let panel_end = flight.or(scene.hud.as_ref()).map_or(0.0, |h| {
            hud::draw_flight_panel(&mut self.overlay, width, height, h)
        });
        if let (Some(cp_inst), Some(h)) = (&scene.cockpit, &hud_inside) {
            hud::draw_guide(&mut self.overlay, width, height, h);
            hud::draw_gaze(&mut self.overlay, width, height, h);
            hud::draw_note(&mut self.overlay, width, height, h);
            hud::draw_steering(&mut self.overlay, width, height, h);
            hud::draw_taxi_hint(&mut self.overlay, width, height, h);
            if self.vision.due(cp_inst.g_effect, cp_inst.fog) {
                // The veil covers the HUD but not menus and messages.
                self.overlay.draw(&self.gl, width, height)?;
                self.overlay.clear();
                self.vision
                    .draw(&self.gl, width, height, cp_inst.g_effect, cp_inst.fog)?;
            }
        }
        if let Some(ui) = &scene.ui_overlay {
            crate::ui_overlay::draw(&mut self.overlay, width, height, panel_end, ui);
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
