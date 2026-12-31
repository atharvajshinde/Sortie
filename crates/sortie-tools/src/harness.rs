//! Headless rendering of verification scenes into an offscreen target.

use sortie_assets::cockpit_controls::GEAR_HANDLE;
use sortie_assets::{
    AircraftAssetTier, CockpitControls, Liveries, ModelAsset, load_cockpit, load_external_bundle,
    load_glb, load_pilot,
};
use sortie_gl::{ApiRequest, GlWindow, RenderTarget, RgbaImage, WindowConfig, WindowError};
use sortie_render::capture::CaptureError;
use sortie_render::livery::LiveryPicture;
use sortie_render::scene::{Scene, TestScene};
use sortie_render::stores::StorePart;
use sortie_render::title_card::TitleCard;
use sortie_render::{QualityTier, RenderError, Renderer};
use sortie_sim::stores::StoresSpec;
use sortie_terrain::Terrain;

/// Errors from the harness.
#[derive(Debug, thiserror::Error)]
pub enum HarnessError {
    #[error(transparent)]
    Pack(#[from] sortie_terrain::pack::PackError),
    /// SDL could not start.
    #[error("SDL initialisation failed: {0}")]
    Sdl(String),
    /// No usable GL context.
    #[error(transparent)]
    Window(#[from] WindowError),
    /// Renderer failure.
    #[error(transparent)]
    Render(#[from] RenderError),
    /// GL failure outside the renderer.
    #[error(transparent)]
    Gl(#[from] sortie_gl::GlError),
    /// Image file failure.
    #[error(transparent)]
    Capture(#[from] CaptureError),
    /// Terrain generation or loading failure.
    #[error(transparent)]
    Terrain(#[from] sortie_terrain::TerrainError),
    /// Aircraft / cockpit `.glb` loading failure.
    #[error(transparent)]
    Asset(#[from] sortie_assets::AssetError),
    /// A sky file did not load.
    #[error(transparent)]
    Sky(#[from] sortie_core::sky_state::SkyStateError),
    /// The ships of a map did not load.
    #[error(transparent)]
    Ships(#[from] sortie_core::ships::TrafficError),
    /// Stores data failure.
    #[error(transparent)]
    Stores(#[from] sortie_sim::SimError),
    /// No loadout has this id.
    #[error("unknown loadout `{0}`")]
    UnknownLoadout(String),
    /// The aircraft has no livery with this id.
    #[error("unknown livery `{0}`")]
    UnknownLivery(String),
    /// Data directory could not be located.
    #[error("data directory not found (set SORTIE_DATA or run from repo root)")]
    MissingDataDir,
}

/// A hidden window whose context renders scenes into a fixed-size target,
/// so captures do not depend on the window size or the desktop.
pub struct Harness {
    // Field order is drop order: GL objects, then the context, then SDL.
    target: RenderTarget,
    renderer: Renderer,
    window: GlWindow,
    _video: sdl2::VideoSubsystem,
    _sdl: sdl2::Sdl,
    width: u32,
    height: u32,
    loaded_tier: Option<QualityTier>,
    /// Map to show instead of the scene's own.
    map: Option<String>,
    loaded_map: Option<String>,
    loaded_cockpit: bool,
    aircraft: String,
    liveries: Vec<String>,
    /// Stop at which the cockpit's controls stand.
    control_stop: usize,
    /// Whether the switches are drawn too.
    switches: bool,
}

/// Puts every control of the model at its stop number `stop`, or its last. The
/// renderer moves the gear handle itself.
fn move_controls(cockpit: &mut ModelAsset, controls: &CockpitControls, stop: usize) {
    for c in controls.iter().filter(|c| c.id != GEAR_HANDLE) {
        let Some(node) = cockpit.find_node(&c.node_name()) else {
            continue;
        };
        let (_, value) = c.stops[stop.min(c.stops.len() - 1)];
        let (shift, turn) = c.motion(value);
        let node = &mut cockpit.nodes[node];
        node.local_translation += node.local_rotation * (node.local_scale * shift);
        node.local_rotation *= turn;
    }
}

impl std::fmt::Debug for Harness {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Harness")
            .field("width", &self.width)
            .field("height", &self.height)
            .finish_non_exhaustive()
    }
}

impl Harness {
    /// Creates the context and the `width` x `height` capture target.
    pub fn new(api: ApiRequest, width: u32, height: u32) -> Result<Self, HarnessError> {
        let sdl = sdl2::init().map_err(HarnessError::Sdl)?;
        let video = sdl.video().map_err(HarnessError::Sdl)?;
        let window = GlWindow::create(
            &video,
            &WindowConfig {
                title: "sortie-tools".to_owned(),
                width: 64,
                height: 64,
                fullscreen: false,
                vsync: false,
                api,
                hidden: true,
            },
        )?;
        let gl = window.gl().clone();
        let mut renderer = Renderer::new(gl.clone())?;
        renderer.set_patient(true);
        // The panel shows live timings, which differ on every run.
        renderer.profiler.visible = false;
        renderer.set_wait_for_sky(true);
        let target = gl.create_render_target(width, height)?;
        tracing::info!(
            "harness on {} ({}), capture {width}x{height}",
            gl.caps().renderer,
            window.context_label()
        );
        Ok(Self {
            target,
            renderer,
            window,
            _video: video,
            _sdl: sdl,
            width,
            height,
            loaded_tier: None,
            loaded_cockpit: false,
            map: None,
            loaded_map: None,
            aircraft: "f16c".to_owned(),
            liveries: Vec::new(),
            control_stop: 0,
            switches: false,
        })
    }

    /// Renderer and API, for logs.
    pub fn label(&self) -> String {
        let caps = self.renderer.gl().caps();
        format!("{} [{}]", caps.renderer, caps.api_label())
    }

    /// Draws maps loaded from now on with this pack.
    pub fn use_pack(&mut self, pack: sortie_terrain::pack::Pack) {
        self.renderer.set_pack(Some(std::sync::Arc::new(pack)));
    }

    /// Shows this map (a folder in `data/terrain/`) whatever the scene asks for.
    pub fn use_map(&mut self, id: &str) {
        self.map = Some(id.to_owned());
    }

    /// Chooses the aircraft whose models the scenes use. Call before rendering.
    pub fn set_aircraft(&mut self, id: &str) {
        id.clone_into(&mut self.aircraft);
    }

    /// Draws the switches of the cockpit too. Call before rendering.
    pub fn show_switches(&mut self) {
        self.switches = true;
    }

    /// Puts every control of the cockpit at the stop with this number. Call
    /// before rendering.
    pub fn set_control_stop(&mut self, stop: usize) {
        self.control_stop = stop;
    }

    /// Chooses the liveries to load with the aircraft. Call before rendering.
    pub fn set_liveries(&mut self, ids: &[String]) {
        self.liveries = ids.to_vec();
    }

    /// The renderer's number for livery `id` of the aircraft.
    pub fn livery_number(&self, id: &str) -> u8 {
        self.renderer.livery_numbers().of(&self.aircraft, id)
    }

    /// Loads the aircraft for `scene` at `tier` without drawing it, so that
    /// its liveries have their numbers.
    pub fn load_for(&mut self, scene: TestScene, tier: QualityTier) -> Result<(), HarnessError> {
        let frame = scene.frame(0.0, self.width, self.height);
        self.render_frame(scene, tier, &frame).map(|_| ())
    }

    /// The renderer, for settings the scenes do not have.
    pub fn renderer(&mut self) -> &mut Renderer {
        &mut self.renderer
    }

    /// Renders `scene` at `time_s` and reads the image back.
    pub fn render(&mut self, scene: TestScene, time_s: f32) -> Result<RgbaImage, HarnessError> {
        let frame = scene.frame(time_s, self.width, self.height);
        self.render_frame(scene, scene.default_tier(), &frame)
    }

    /// Renders `frame` with its people at one level of detail, or by distance
    /// with `None`.
    pub fn render_people(
        &mut self,
        tier: QualityTier,
        frame: &Scene,
        level: Option<usize>,
    ) -> Result<RgbaImage, HarnessError> {
        self.renderer.set_people_level(level);
        self.render_frame(TestScene::Terrain, tier, frame)
    }

    /// Renders the opening card `time_s` after it began.
    pub fn title_card(
        &mut self,
        card: &mut TitleCard,
        time_s: f32,
    ) -> Result<RgbaImage, HarnessError> {
        let gl = self.renderer.gl().clone();
        gl.bind_render_target(Some(&self.target));
        self.renderer
            .render_title_card(self.width, self.height, card, time_s, 1.0)?;
        let image = gl.read_pixels_rgba(self.width, self.height)?;
        gl.bind_render_target(None);
        Ok(image)
    }

    /// Renders a (possibly changed) `frame` of `scene` at `tier`.
    pub fn render_frame(
        &mut self,
        scene: TestScene,
        tier: QualityTier,
        frame: &Scene,
    ) -> Result<RgbaImage, HarnessError> {
        let tier_changed = self.loaded_tier != Some(tier);
        let map = self.map.clone().unwrap_or_else(|| scene.map().to_owned());
        let map_changed = self.loaded_map.as_ref() != Some(&map);
        if scene.needs_terrain() && (map_changed || tier_changed) {
            let data_dir =
                sortie_core::paths::find_data_dir().ok_or(HarnessError::MissingDataDir)?;
            let terrain = Terrain::load(&data_dir.join("terrain").join(&map))?;
            self.renderer.load_terrain(&terrain, tier)?;
            self.loaded_map = Some(map);
        }
        let need_ac = scene.needs_aircraft();
        let need_cp = scene.needs_cockpit();
        if (need_ac && (!self.renderer.has_aircraft() || tier_changed))
            || (need_cp && (!self.loaded_cockpit || tier_changed))
        {
            let data_dir =
                sortie_core::paths::find_data_dir().ok_or(HarnessError::MissingDataDir)?;
            let ac_dir = data_dir.join("aircraft").join(&self.aircraft);
            let asset_tier = match tier {
                QualityTier::Potato => AircraftAssetTier::Potato,
                QualityTier::Medium | QualityTier::High => AircraftAssetTier::High,
            };
            let bundle = load_external_bundle(&ac_dir, &self.aircraft, asset_tier)?;
            let cp = if need_cp {
                let mut cockpit = load_cockpit(&ac_dir, &self.aircraft, asset_tier)?;
                if self.control_stop > 0 {
                    move_controls(
                        &mut cockpit,
                        &CockpitControls::load(&ac_dir)?,
                        self.control_stop,
                    );
                }
                Some(cockpit)
            } else {
                None
            };
            self.renderer.load_aircraft(&bundle, cp.as_ref(), tier)?;
            if self.switches
                && let Some(cockpit) = &cp
            {
                let controls: Vec<_> = CockpitControls::load(&ac_dir)?.iter().cloned().collect();
                self.renderer.load_switches(cockpit, &controls)?;
            }
            if need_cp && let Some(body) = load_pilot(&ac_dir, &self.aircraft, asset_tier)? {
                self.renderer.load_pilot(&body)?;
            }
            let all = Liveries::load(&ac_dir)?;
            for id in &self.liveries {
                let livery = all
                    .find(id)
                    .ok_or_else(|| HarnessError::UnknownLivery(id.clone()))?;
                if let Some(picture) = livery.load_picture(&ac_dir, asset_tier)? {
                    let picture = LiveryPicture::new(picture, self.renderer.livery_format());
                    self.renderer
                        .add_livery(&self.aircraft, id, &picture, livery.roughness)?;
                }
            }
            let stores = ac_dir.join("stores.ron");
            if stores.is_file() {
                let spec = StoresSpec::load(&stores)?;
                let parts: Vec<Vec<StorePart>> = (0..spec.loadouts.len())
                    .map(|i| {
                        let of = spec.parts(i).into_iter();
                        of.map(|(model, at, slot)| StorePart {
                            model,
                            position_m: at.as_vec3(),
                            slot,
                        })
                        .collect()
                    })
                    .collect();
                let file = match asset_tier {
                    AircraftAssetTier::High => "stores/stores_high.glb",
                    AircraftAssetTier::Potato => "stores/stores_potato.glb",
                };
                let model = load_glb(&data_dir.join(file))?;
                self.renderer.load_stores(&model, &parts)?;
            }
            self.loaded_cockpit = need_cp;
        }
        self.loaded_tier = Some(tier);
        self.renderer.set_tier(tier);

        self.renderer.refresh_cockpit_displays();
        self.renderer.prepare_sky_cube(frame)?;
        let gl = self.renderer.gl().clone();
        let _ = gl.take_stats();
        gl.bind_render_target(Some(&self.target));
        self.renderer.render(self.width, self.height, frame)?;
        let stats = gl.take_stats();
        let tex_mb = gl.texture_bytes() as f64 / (1024.0 * 1024.0);
        tracing::info!(
            "scene `{}` ({}) — draws={} tris={} tex={:.2} MB",
            scene.name(),
            tier.name(),
            stats.draw_calls,
            stats.triangles,
            tex_mb
        );
        let image = gl.read_pixels_rgba(self.width, self.height)?;
        gl.bind_render_target(None);
        self.window.swap();
        Ok(image)
    }
}
