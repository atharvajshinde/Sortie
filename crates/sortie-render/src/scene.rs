//! What one frame shows, and the built-in verification scenes.
//!
//! The verification scenes are pure functions of time and viewport size, so
//! the screenshot harness can reproduce any frame exactly (golden images)
//! and the game binary can show the same scenes live.

use std::f32::consts::PI;

use glam::{DMat3, DQuat, DVec3, Quat, Vec3};

use sortie_core::night::NightSky;

use crate::aircraft::{
    AircraftAnim, AircraftInstance, CabinLights, CockpitControls, CockpitInstance, CockpitWorking,
};
use crate::atmosphere::QualityTier;
use crate::avionics::{AvionicsState, EngineReadout};
use crate::camera::{CameraBasis, direction};
use crate::clouds::CloudWeather;
use crate::color::Rgba8;
use crate::effects::EffectScene;
use crate::hud::HudState;
use crate::jumper::{Aboard, Jumper};
use crate::lit::MeshInstance;
use crate::people::PersonInstance;
use crate::pilot_body::PilotPose;
use crate::ramp::RampScene;
use sortie_core::stores::StoreKind;

use crate::range::RangeProp;
use crate::ships::ShipScene;
use crate::sky::{SkyPalette, SkyView};
use crate::ui_overlay::UiOverlay;

/// A bomb, or whatever else was dropped, on its way down.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FallingStore {
    /// Centre relative to the camera, metres.
    pub position_rel_m: Vec3,
    /// Orientation, `+Z` nose and `+Y` up.
    pub rotation: Quat,
    /// What it is.
    pub part: StoreKind,
}

/// Bombs in the air, the range below, and pilots under parachutes.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Ordnance {
    /// Falling stores.
    pub bombs: Vec<FallingStore>,
    /// Everything on the bombing range.
    pub range: Vec<RangeProp>,
    /// Ejections on their way.
    pub jumpers: Vec<Jumper>,
    /// The player at the controls, for a camera on the jet.
    pub aboard: Option<Aboard>,
    /// This flight will show them so: what it takes is made ready early.
    pub aboard_comes: bool,
}

/// Everything the renderer needs for one frame.
#[derive(Debug, Clone, PartialEq)]
pub struct Scene {
    /// Camera, projection and sun.
    pub view: SkyView,
    /// Camera world position in metres (Y up). Used for camera-relative
    /// terrain and world rendering; `camera_pos_m.y` normally equals
    /// `view.camera_altitude_m`.
    pub camera_pos_m: DVec3,
    /// Sky and lighting preset.
    pub palette: SkyPalette,
    /// Whether to draw the loaded terrain map.
    pub show_terrain: bool,
    /// The lit test object, when shown.
    pub test_mesh: Option<MeshInstance>,
    /// External glTF aircraft instances (camera-relative).
    pub aircraft: Vec<AircraftInstance>,
    /// People on the ground. Their models are loaded when somebody is here
    /// for the first time.
    pub people: Vec<PersonInstance>,
    /// First-person 3D cockpit anchored at `eye_point_cockpit`.
    pub cockpit: Option<CockpitInstance>,
    /// Optional fighter Head-Up Display telemetry (external/chase views).
    pub hud: Option<HudState>,
    /// Batched 3D combat & flight effects (tracers, smoke, flares, explosions, contrails).
    pub effects: EffectScene,
    /// Bombs in the air and the range they fall on.
    pub ordnance: Ordnance,
    /// Ships and the clock by which they sail.
    pub ships: ShipScene,
    /// The taxi line, the ground crew and the light of the player's jet.
    pub ramp: RampScene,
    /// Optional modal menu, controls rebinding panel, or objective banner.
    pub ui_overlay: Option<UiOverlay>,
    /// Nothing of the world is drawn, only the menus, this much visible.
    pub dark: Option<f32>,
    /// Cloud layers and how far the wind has carried them.
    pub clouds: CloudWeather,
    /// Where the stars and the moon stand.
    pub night: NightSky,
    /// Draws the aircraft on a plain sheet instead of in the world.
    pub studio: Option<Studio>,
    /// Simulation time in seconds (drives subtle afterburner flicker).
    pub time_s: f32,
}

/// A plain backdrop for the jet preview: flat paper with thin lines behind
/// the aircraft. No sky, terrain or clouds are drawn.
#[derive(Debug, Clone, PartialEq)]
pub struct Studio {
    /// Paper colour.
    pub paper: Rgba8,
    /// Line colour.
    pub ink: Rgba8,
    /// Lines behind the aircraft, in fractions of the screen.
    pub lines: Vec<[[f32; 2]; 2]>,
}

/// Converts heading (0 = `-Z`), pitch (+up), roll (+right wing down) into
/// canonical glTF orientation (`+Z` nose, `+Y` up, `+X` left wing).
fn gltf_quat_from_hpr(heading_rad: f32, pitch_rad: f32, roll_rad: f32) -> Quat {
    let basis = CameraBasis::from_heading_pitch(heading_rad, pitch_rad);
    let fwd = Vec3::from(basis.forward);
    let right0 = Vec3::from(basis.right);
    let up0 = Vec3::from(basis.up);
    let (sr, cr) = roll_rad.sin_cos();
    let right = right0 * cr - up0 * sr;
    let up = up0 * cr + right0 * sr;
    let m = DMat3::from_cols((-right).as_dvec3(), up.as_dvec3(), fwd.as_dvec3());
    DQuat::from_mat3(&m).normalize().as_quat()
}

/// Built-in scenes used to verify the renderer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TestScene {
    /// The establishing view: sky, sun and distant haze only.
    Sky,
    /// A lit, rotating two-tone torus in front of the sky.
    LitMesh,
    /// Flythrough over Sierra Range.
    Terrain,
    /// Baked F-16C external chase view over Sierra Range with afterburner.
    AircraftChase,
    /// Baked 3D F-16C cockpit POV anchored at `eye_point_cockpit`.
    AircraftCockpit,
    /// 16-aircraft Potato formation stress test spanning LOD0..LOD3.
    AircraftFormation,
    /// Open sea off Nordland, low, towards the sun.
    NordlandSea,
    /// The coast at the airfield of Nordland.
    NordlandCoast,
    /// Up a fjord of Nordland.
    NordlandFjord,
    /// High over the islands of Nordland.
    NordlandHigh,
    /// Over the airport of Srinagar, towards the lake and the range.
    HimalayasValley,
    /// Beside Nun, the highest summit of the maps.
    HimalayasPeak,
}

/// Where the camera of a scene on another map is and how the sun stands.
struct MapView {
    map: &'static str,
    air: SkyPalette,
    at_m: [f64; 3],
    heading_deg: f32,
    pitch_deg: f32,
    /// Compass direction and height of the sun, degrees.
    sun_deg: [f32; 2],
}

/// The air of a map with this preset.
pub fn map_air(sky: sortie_terrain::SkyPreset) -> SkyPalette {
    use sortie_terrain::SkyPreset;
    match sky {
        SkyPreset::Temperate => SkyPalette::temperate(),
        SkyPreset::HighDesert => SkyPalette::sierra(),
        SkyPreset::Nordic => SkyPalette::nordic(),
        SkyPreset::HighMountain => SkyPalette::kashmir(),
    }
}

impl TestScene {
    /// The first golden-image baseline scenes.
    pub const GOLDEN_BASE: [Self; 3] = [Self::Sky, Self::LitMesh, Self::Terrain];

    /// Scenes of the Nordland map, with golden images of their own.
    pub const GOLDEN_NORDLAND: [Self; 4] = [
        Self::NordlandSea,
        Self::NordlandCoast,
        Self::NordlandFjord,
        Self::NordlandHigh,
    ];

    /// Scenes of the Himalayas map, with golden images of their own.
    pub const GOLDEN_HIMALAYAS: [Self; 2] = [Self::HimalayasValley, Self::HimalayasPeak];

    /// Every verification scene, in harness order.
    pub const ALL: [Self; 12] = [
        Self::Sky,
        Self::LitMesh,
        Self::Terrain,
        Self::AircraftChase,
        Self::AircraftCockpit,
        Self::AircraftFormation,
        Self::NordlandSea,
        Self::NordlandCoast,
        Self::NordlandFjord,
        Self::NordlandHigh,
        Self::HimalayasValley,
        Self::HimalayasPeak,
    ];

    /// Stable name used on the command line and in golden-image file names.
    pub fn name(self) -> &'static str {
        match self {
            Self::Sky => "sky",
            Self::LitMesh => "lit-mesh",
            Self::Terrain => "terrain",
            Self::AircraftChase => "aircraft-chase",
            Self::AircraftCockpit => "aircraft-cockpit",
            Self::AircraftFormation => "aircraft-formation",
            Self::NordlandSea => "nordland-sea",
            Self::NordlandCoast => "nordland-coast",
            Self::NordlandFjord => "nordland-fjord",
            Self::NordlandHigh => "nordland-high",
            Self::HimalayasValley => "himalayas-valley",
            Self::HimalayasPeak => "himalayas-peak",
        }
    }

    /// The map it shows: a folder name in `data/terrain/`.
    pub fn map(self) -> &'static str {
        self.on_a_map().map_or("sierra", |v| v.map)
    }

    fn on_a_map(self) -> Option<MapView> {
        let on = |map, air, at_m, heading_deg, pitch_deg, sun_deg| {
            Some(MapView {
                map,
                air,
                at_m,
                heading_deg,
                pitch_deg,
                sun_deg,
            })
        };
        let view = |at_m, heading_deg, pitch_deg, sun_deg| {
            let air = SkyPalette::nordic();
            on("nordland", air, at_m, heading_deg, pitch_deg, sun_deg)
        };
        let high = |at_m, heading_deg, pitch_deg, sun_deg| {
            let air = SkyPalette::kashmir();
            on("himalayas", air, at_m, heading_deg, pitch_deg, sun_deg)
        };
        match self {
            Self::HimalayasValley => high([-13_000.0, 2_300.0, 9_500.0], 38.0, -6.0, [150.0, 38.0]),
            Self::HimalayasPeak => high([98_500.0, 6_900.0, 9_500.0], 58.0, -4.0, [150.0, 34.0]),
            Self::NordlandSea => view([-42_000.0, 60.0, 5_000.0], 215.0, -3.0, [205.0, 16.0]),
            Self::NordlandCoast => view([-1_500.0, 450.0, 13_500.0], 60.0, -9.0, [200.0, 22.0]),
            Self::NordlandFjord => view([3_000.0, 900.0, 19_500.0], 75.0, -9.0, [205.0, 20.0]),
            Self::NordlandHigh => view([-12_000.0, 9_500.0, 30_000.0], 20.0, -22.0, [205.0, 20.0]),
            _ => None,
        }
    }

    /// True if this scene requires a loaded terrain map.
    pub fn needs_terrain(self) -> bool {
        !matches!(self, Self::Sky | Self::LitMesh)
    }

    /// True if this scene requires the baked F-16C external aircraft bundle.
    pub fn needs_aircraft(self) -> bool {
        matches!(self, Self::AircraftChase | Self::AircraftFormation)
    }

    /// True if this scene requires the baked 3D F-16C cockpit.
    pub fn needs_cockpit(self) -> bool {
        matches!(self, Self::AircraftCockpit)
    }

    /// Recommended quality tier when capturing this scene headlessly.
    pub fn default_tier(self) -> QualityTier {
        match self {
            Self::AircraftFormation => QualityTier::Potato,
            _ => QualityTier::Medium,
        }
    }

    /// Looks a scene up by [`TestScene::name`].
    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|s| s.name() == name)
    }

    /// The frame at `time_s` seconds for a `width` x `height` viewport.
    pub fn frame(self, time_s: f32, width: u32, height: u32) -> Scene {
        let aspect = width as f32 / height.max(1) as f32;
        let sun_dir = direction(32f32.to_radians(), 24f32.to_radians());
        let sierra_sun = direction(118f32.to_radians(), 28f32.to_radians());
        match self {
            Self::NordlandSea
            | Self::NordlandCoast
            | Self::NordlandFjord
            | Self::NordlandHigh
            | Self::HimalayasValley
            | Self::HimalayasPeak => {
                let base = Self::Terrain.frame(time_s, width, height);
                self.on_a_map().map_or(base.clone(), |v| Scene {
                    view: SkyView {
                        camera: CameraBasis::from_heading_pitch(
                            v.heading_deg.to_radians(),
                            v.pitch_deg.to_radians(),
                        ),
                        camera_altitude_m: v.at_m[1] as f32,
                        sun_dir: direction(v.sun_deg[0].to_radians(), v.sun_deg[1].to_radians()),
                        ..base.view
                    },
                    camera_pos_m: DVec3::from_array(v.at_m),
                    palette: v.air,
                    ..base
                })
            }
            Self::Sky => Scene {
                view: SkyView {
                    camera: CameraBasis::from_heading_pitch(0.0, 10f32.to_radians()),
                    vertical_fov_rad: 55f32.to_radians(),
                    aspect,
                    camera_altitude_m: 1500.0,
                    sun_dir,
                },
                camera_pos_m: DVec3::new(0.0, 1500.0, 0.0),
                palette: SkyPalette::temperate(),
                show_terrain: false,
                test_mesh: None,
                aircraft: Vec::new(),
                people: Vec::new(),
                cockpit: None,
                hud: None,
                effects: EffectScene::default(),
                ui_overlay: None,
                dark: None,
                ordnance: Ordnance::default(),
                ships: ShipScene::default(),
                ramp: RampScene::default(),
                clouds: CloudWeather::default(),
                night: NightSky::default(),
                studio: None,
                time_s,
            },
            Self::LitMesh => {
                let camera = CameraBasis::from_heading_pitch(
                    (32f32 + 180.0 - 50.0).to_radians(),
                    -6f32.to_radians(),
                );
                let forward = Vec3::from(camera.forward);
                let spin = Quat::from_rotation_y(time_s * 2.0 * PI / 10.0);
                let tilt = Quat::from_axis_angle(Vec3::from(camera.right), 22f32.to_radians());
                Scene {
                    view: SkyView {
                        camera,
                        vertical_fov_rad: 40f32.to_radians(),
                        aspect,
                        camera_altitude_m: 1500.0,
                        sun_dir,
                    },
                    camera_pos_m: DVec3::new(0.0, 1500.0, 0.0),
                    palette: SkyPalette::temperate(),
                    show_terrain: false,
                    test_mesh: Some(MeshInstance {
                        position_rel_m: forward * 6.0,
                        rotation: tilt * spin,
                    }),
                    aircraft: Vec::new(),
                    people: Vec::new(),
                    cockpit: None,
                    hud: None,
                    effects: EffectScene::default(),
                    ui_overlay: None,
                    dark: None,
                    ordnance: Ordnance::default(),
                    ships: ShipScene::default(),
                    ramp: RampScene::default(),
                    clouds: CloudWeather::default(),
                    night: NightSky::default(),
                    studio: None,
                    time_s,
                }
            }
            Self::Terrain => {
                let heading_rad = 302f32.to_radians();
                let pitch_rad = -5.5f32.to_radians();
                let camera = CameraBasis::from_heading_pitch(heading_rad, pitch_rad);
                let speed_mps = 210.0_f64;
                let t = f64::from(time_s).rem_euclid(75.0);
                let dir_xz =
                    glam::DVec2::new(f64::from(heading_rad.sin()), f64::from(-heading_rad.cos()));
                let start_xz = glam::DVec2::new(12400.0, 11200.0);
                let pos_xz = start_xz + dir_xz * (speed_mps * t);
                let alt_m = 2050.0 + 90.0 * (t * 0.06).sin();
                Scene {
                    view: SkyView {
                        camera,
                        vertical_fov_rad: 55f32.to_radians(),
                        aspect,
                        camera_altitude_m: alt_m as f32,
                        sun_dir: sierra_sun,
                    },
                    camera_pos_m: DVec3::new(pos_xz.x, alt_m, pos_xz.y),
                    palette: SkyPalette::sierra(),
                    show_terrain: true,
                    test_mesh: None,
                    aircraft: Vec::new(),
                    people: Vec::new(),
                    cockpit: None,
                    hud: None,
                    effects: EffectScene::default(),
                    ui_overlay: None,
                    dark: None,
                    ordnance: Ordnance::default(),
                    ships: ShipScene::default(),
                    ramp: RampScene::default(),
                    clouds: CloudWeather::default(),
                    night: NightSky::default(),
                    studio: None,
                    time_s,
                }
            }
            Self::AircraftChase => {
                // Hero F-16C banked slightly toward Mt. Whitney, lit by warm ESE morning sun,
                // viewed from a crisp 3/4 rear-port chase angle showing tail markings, wing
                // planform, exhaust nozzle and incandescent Mach-diamond afterburner plume.
                let jet_hdg = 302f32.to_radians();
                let jet_pitch = 4f32.to_radians();
                let jet_roll = -18f32.to_radians();
                let jet_rot = gltf_quat_from_hpr(jet_hdg, jet_pitch, jet_roll);
                let jet_pos = DVec3::new(11800.0, 2380.0, 10600.0);
                let cam_offset = jet_rot * Vec3::new(10.5, 4.2, -16.5);
                let cam_pos = jet_pos + cam_offset.as_dvec3();
                let look = jet_pos + (jet_rot * Vec3::new(0.0, 0.2, 2.0)).as_dvec3();
                let fwd = (look - cam_pos).normalize();
                let right = fwd.cross(DVec3::Y).normalize();
                let up = right.cross(fwd).normalize();
                let camera = CameraBasis {
                    right: [right.x as f32, right.y as f32, right.z as f32],
                    up: [up.x as f32, up.y as f32, up.z as f32],
                    forward: [fwd.x as f32, fwd.y as f32, fwd.z as f32],
                };
                Scene {
                    view: SkyView {
                        camera,
                        vertical_fov_rad: 50f32.to_radians(),
                        aspect,
                        camera_altitude_m: cam_pos.y as f32,
                        sun_dir: sierra_sun,
                    },
                    camera_pos_m: cam_pos,
                    palette: SkyPalette::sierra(),
                    show_terrain: true,
                    test_mesh: None,
                    aircraft: vec![AircraftInstance {
                        model: 0,
                        livery: 0,
                        position_rel_m: (jet_pos - cam_pos).as_vec3(),
                        rotation: jet_rot,
                        anim: AircraftAnim {
                            flaperon_l_rad: 4f32.to_radians(),
                            flaperon_r_rad: -4f32.to_radians(),
                            stabilator_l_rad: -4f32.to_radians(),
                            stabilator_r_rad: -4f32.to_radians(),
                            rudder_rad: 3f32.to_radians(),
                            nozzle_open: 0.85,
                            afterburner_plume: 0.90,
                            ..AircraftAnim::default()
                        },
                        forced_lod: Some(0),
                        agl_m: None,
                    }],
                    people: Vec::new(),
                    cockpit: None,
                    hud: Some(HudState {
                        heading_deg: 302.0,
                        pitch_rad: jet_pitch,
                        roll_rad: jet_roll,
                        alpha_rad: 4.5f32.to_radians(),
                        beta_rad: 0.0,
                        cas_kt: 445.0,
                        mach: 0.78,
                        altitude_m: 2380.0,
                        agl_m: 1210.0,
                        climb_mps: 18.0,
                        nz_g: 1.4,
                        throttle: 0.96,
                        afterburner: 0.92,
                        fuel_kg: 2150.0,
                        gear_deploy: 0.0,
                        airbrake: 0.0,
                        fbw_normal: true,
                        crashed: false,
                        vertical_fov_rad: 50f32.to_radians(),
                        camera_label: "CHASE",
                        show_help: false,
                        ..HudState::default()
                    }),
                    effects: EffectScene::default(),
                    ui_overlay: None,
                    dark: None,
                    ordnance: Ordnance::default(),
                    ships: ShipScene::default(),
                    ramp: RampScene::default(),
                    clouds: CloudWeather::default(),
                    night: NightSky::default(),
                    studio: None,
                    time_s,
                }
            }
            Self::AircraftCockpit => {
                // First-person 3D cockpit POV pitched slightly down (-9 deg) at 68 deg VFOV
                // so the HUD combiner, horizon, Mt. Whitney, glare shield, backup dials,
                // both MFDs, RWR, DED, stick and throttle all frame cleanly.
                let hdg = 302f32.to_radians();
                let jet_pitch = 2f32.to_radians();
                let jet_roll = 0.0;
                let jet_rot = gltf_quat_from_hpr(hdg, jet_pitch, jet_roll);
                let head_pitch = -9f32.to_radians();
                let cam_basis = CameraBasis::from_heading_pitch(hdg, jet_pitch + head_pitch);
                let alt_m = 2480.0;
                let fov = 68f32.to_radians();
                let hud = HudState {
                    heading_deg: 302.0,
                    pitch_rad: jet_pitch,
                    roll_rad: jet_roll,
                    alpha_rad: 3.8f32.to_radians(),
                    beta_rad: 0.0,
                    cas_kt: 462.0,
                    mach: 0.81,
                    altitude_m: alt_m as f32,
                    agl_m: 1310.0,
                    climb_mps: 12.0,
                    nz_g: 1.0,
                    throttle: 0.88,
                    afterburner: 0.55,
                    fuel_kg: 2040.0,
                    gear_deploy: 0.0,
                    airbrake: 0.0,
                    fbw_normal: true,
                    crashed: false,
                    vertical_fov_rad: fov,
                    camera_label: "COCKPIT",
                    show_help: false,
                    ..HudState::default()
                };
                Scene {
                    view: SkyView {
                        camera: cam_basis,
                        vertical_fov_rad: fov,
                        aspect,
                        camera_altitude_m: alt_m as f32,
                        sun_dir: sierra_sun,
                    },
                    camera_pos_m: DVec3::new(11800.0, alt_m, 10600.0),
                    palette: SkyPalette::sierra(),
                    show_terrain: true,
                    test_mesh: None,
                    aircraft: Vec::new(),
                    people: Vec::new(),
                    cockpit: Some(CockpitInstance {
                        g_effect: 0.0,
                        fog: 0.0,
                        rotation: jet_rot,
                        head_offset_m: Vec3::ZERO,
                        switches: [].into(),
                        lights: CabinLights::MARKS,
                        controls: CockpitControls {
                            stick_pitch: 0.25,
                            stick_roll: -0.20,
                            yaw: 0.05,
                            throttle: 0.88,
                            canopy_open: 0.0,
                            gear_lever_down: false,
                            canopy_gone: false,
                        },
                        hud,
                        avionics: AvionicsState {
                            engine: EngineReadout {
                                rpm_frac: 0.94,
                                egt_c: 640.0,
                                nozzle_open: 0.18,
                                fuel_flow_kg_s: 1.1,
                                running: true,
                                ..EngineReadout::default()
                            },
                            ..AvionicsState::default()
                        },
                        pilot: Some(PilotPose::default()),
                        filmed: None,
                        working: CockpitWorking::default(),
                    }),
                    hud: None,
                    effects: EffectScene::default(),
                    ui_overlay: None,
                    dark: None,
                    ordnance: Ordnance::default(),
                    ships: ShipScene::default(),
                    ramp: RampScene::default(),
                    clouds: CloudWeather::default(),
                    night: NightSky::default(),
                    studio: None,
                    time_s,
                }
            }
            Self::AircraftFormation => {
                // 16 F-16Cs on Potato tier in a sweeping air-to-air echelon spread over
                // Owens Valley: 1xLOD0 + 1xLOD1 + 7xLOD2 + 7xLOD3 (~52.9k aircraft tris),
                // staying strictly inside Potato budgets (<=150 draws, <=150k tris, <=128 MB).
                let hdg = 302f32.to_radians();
                let pitch = 4f32.to_radians();
                let jet_rot = gltf_quat_from_hpr(hdg, pitch, 0.0);
                // Camera positioned slightly below & aft-port looking gently across Lead
                // and flanking wingmen with the sunlit Sierra Nevada wall behind them.
                let cam_pos = DVec3::new(12400.0, 2900.0, 11200.0);
                let cam_fwd =
                    (gltf_quat_from_hpr(hdg - 8f32.to_radians(), 14f32.to_radians(), 0.0)
                        * Vec3::Z)
                        .normalize();
                let cam_right = cam_fwd.cross(Vec3::Y).normalize();
                let cam_up = cam_right.cross(cam_fwd).normalize();
                let camera = CameraBasis {
                    right: cam_right.to_array(),
                    up: cam_up.to_array(),
                    forward: cam_fwd.to_array(),
                };
                // Offsets in aircraft-local (+X left, +Y up, +Z forward) from camera.
                let slots: &[(f32, f32, f32, usize, f32)] = &[
                    // Lead (LOD0 close, crisp 3/4 rear-port hero)
                    (-5.0, 2.5, 24.0, 0, 0.85),
                    // Close wingman (LOD1 medium)
                    (-36.0, 17.0, 110.0, 1, 0.65),
                    // Mid tactical diamond (LOD2)
                    (28.0, 22.0, 145.0, 2, 0.65),
                    (-78.0, 42.0, 240.0, 2, 0.45),
                    (-18.0, 50.0, 260.0, 2, 0.45),
                    (46.0, 46.0, 285.0, 2, 0.40),
                    (-115.0, 68.0, 380.0, 2, 0.35),
                    (-45.0, 76.0, 410.0, 2, 0.35),
                    (65.0, 70.0, 430.0, 2, 0.35),
                    // Distant high cover flights (LOD3)
                    (-150.0, 118.0, 680.0, 3, 0.0),
                    (-90.0, 126.0, 710.0, 3, 0.0),
                    (-20.0, 130.0, 735.0, 3, 0.0),
                    (45.0, 124.0, 760.0, 3, 0.0),
                    (110.0, 116.0, 790.0, 3, 0.0),
                    (-55.0, 155.0, 920.0, 3, 0.0),
                    (20.0, 152.0, 945.0, 3, 0.0),
                ];
                let aircraft = slots
                    .iter()
                    .enumerate()
                    .map(|(i, &(lx, ly, lz, lod, ab))| {
                        let rel = jet_rot * Vec3::new(lx, ly, lz);
                        let bank = ((i as f32 * 0.7).sin() * 6.0).to_radians();
                        AircraftInstance {
                            model: 0,
                            livery: 0,
                            position_rel_m: rel,
                            rotation: gltf_quat_from_hpr(hdg, pitch, bank),
                            anim: AircraftAnim {
                                nozzle_open: ab,
                                afterburner_plume: ab,
                                ..AircraftAnim::default()
                            },
                            forced_lod: Some(lod),
                            agl_m: None,
                        }
                    })
                    .collect();
                Scene {
                    view: SkyView {
                        camera,
                        vertical_fov_rad: 58f32.to_radians(),
                        aspect,
                        camera_altitude_m: cam_pos.y as f32,
                        sun_dir: sierra_sun,
                    },
                    camera_pos_m: cam_pos,
                    palette: SkyPalette::sierra(),
                    show_terrain: true,
                    test_mesh: None,
                    aircraft,
                    people: Vec::new(),
                    cockpit: None,
                    hud: None,
                    effects: EffectScene::default(),
                    ui_overlay: None,
                    dark: None,
                    ordnance: Ordnance::default(),
                    ships: ShipScene::default(),
                    ramp: RampScene::default(),
                    clouds: CloudWeather::default(),
                    night: NightSky::default(),
                    studio: None,
                    time_s,
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_round_trip() {
        for s in TestScene::ALL {
            assert_eq!(TestScene::from_name(s.name()), Some(s));
        }
        assert_eq!(TestScene::from_name("nope"), None);
    }

    #[test]
    fn frames_are_deterministic_and_animate() {
        for s in [TestScene::LitMesh, TestScene::Terrain] {
            let a = s.frame(1.25, 640, 360);
            assert_eq!(a, s.frame(1.25, 640, 360));
            assert_ne!(a, s.frame(2.5, 640, 360));
        }
        let form = TestScene::AircraftFormation.frame(2.0, 1280, 720);
        assert_eq!(form.aircraft.len(), 16);
    }
}
