//! The jet preview: the real F-16C model on a drawing sheet, with parts the
//! player can move and dimension lines that turn with it.

use glam::{DVec3, Quat, Vec3};
use sortie_assets::{AircraftExternalBundle, ModelAsset};
use sortie_render::aircraft::{AircraftAnim, AircraftInstance};
use sortie_render::camera::CameraBasis;
use sortie_render::color::{Rgba8, Srgb8};
use sortie_render::effects::EffectScene;
use sortie_render::scene::{Scene, Studio};
use sortie_render::sky::{SkyPalette, SkyView};
use sortie_render::ui::{UiMetrics, sheet_edge};
use sortie_render::ui_overlay::SheetMark;

use crate::session::project_world_to_uv;

/// Parts of the jet that the model can move.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Part {
    Gear,
    Canopy,
    Airbrake,
    Flaperons,
    LeadingEdge,
    Stabilators,
    Rudder,
    Tailhook,
    Nozzle,
    Afterburner,
    Bays,
}

impl Part {
    pub const ALL: [Self; 11] = [
        Self::Gear,
        Self::Canopy,
        Self::Airbrake,
        Self::Flaperons,
        Self::LeadingEdge,
        Self::Stabilators,
        Self::Rudder,
        Self::Tailhook,
        Self::Nozzle,
        Self::Afterburner,
        Self::Bays,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Gear => "Landing gear",
            Self::Canopy => "Canopy",
            Self::Airbrake => "Airbrakes",
            Self::Flaperons => "Flaperons",
            Self::LeadingEdge => "Leading-edge flaps",
            Self::Stabilators => "Tailplanes",
            Self::Rudder => "Rudder",
            Self::Tailhook => "Tailhook",
            Self::Nozzle => "Exhaust nozzle",
            Self::Afterburner => "Afterburner",
            Self::Bays => "Weapon bays",
        }
    }

    /// Names of its rest and moved positions.
    pub fn positions(self) -> [&'static str; 2] {
        match self {
            Self::Gear | Self::Tailhook => ["Up", "Down"],
            Self::Canopy | Self::Airbrake | Self::Bays => ["Closed", "Open"],
            Self::Flaperons | Self::LeadingEdge => ["Up", "Down"],
            Self::Stabilators => ["Level", "Nose up"],
            Self::Rudder => ["Centre", "Left"],
            Self::Nozzle => ["Narrow", "Wide"],
            Self::Afterburner => ["Off", "On"],
        }
    }

    /// What it does, in one sentence.
    pub fn help(self) -> &'static str {
        match self {
            Self::Gear => "Three wheels that fold into the belly after take-off.",
            Self::Canopy => "The clear cover over the pilot tips up on a hinge.",
            Self::Airbrake => {
                "Panels that open to slow the jet. Jets without them swing both rudders outward."
            }
            Self::Flaperons => "Flaps and ailerons in one: they add lift and roll the jet.",
            Self::LeadingEdge => "The front of the wing droops to hold lift in tight turns.",
            Self::Stabilators => "The whole tailplane turns to pitch the jet and help it roll.",
            Self::Rudder => "Swings the nose left and right.",
            Self::Tailhook => "Catches a cable across the runway in an emergency.",
            Self::Nozzle => "Opens for the afterburner and at idle, and narrows in between.",
            Self::Afterburner => "Burns extra fuel in the exhaust for about 70% more thrust.",
            Self::Bays => {
                "Missiles ride inside the body, and the doors open for a moment to let one go."
            }
        }
    }

    fn index(self) -> usize {
        Self::ALL.iter().position(|p| *p == self).unwrap_or(0)
    }
}

/// Size of the drawn model, measured from its mesh.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ModelSize {
    min: Vec3,
    max: Vec3,
    /// Height of the ground under the extended wheels.
    ground_y: f32,
    /// Whether it has a tailhook and weapon bays that move.
    hook: bool,
    bays: bool,
    /// Whether its nozzles are round and swing every way.
    swivels: bool,
}

impl ModelSize {
    /// Measures the full-detail model.
    pub fn measure(bundle: &AircraftExternalBundle) -> Self {
        let model = &bundle.lods[0];
        let (mut min, mut max) = (Vec3::splat(f32::MAX), Vec3::splat(f32::MIN));
        for (i, node) in model.nodes.iter().enumerate() {
            // Plumes are not part of the aircraft.
            if node.primitives.is_empty() || node.name.contains("plume") {
                continue;
            }
            let m = root_matrix(model, i);
            for v in node.primitives.iter().flat_map(|p| &p.vertices) {
                let p = m.transform_point3(Vec3::from(v.position));
                min = min.min(p);
                max = max.max(p);
            }
        }
        let ground_y = model
            .empties
            .wheel_contacts
            .iter()
            .map(|(_, p)| p.y)
            .fold(f32::MAX, f32::min);
        Self {
            min,
            max,
            ground_y: if ground_y < f32::MAX { ground_y } else { min.y },
            hook: model.find_node("tailhook").is_some(),
            bays: model.nodes.iter().any(|n| n.name.starts_with("bay_main_")),
            swivels: model.find_node("nozzle_L").is_some(),
        }
    }

    pub fn length_m(&self) -> f32 {
        self.max.z - self.min.z
    }
}

fn root_matrix(model: &ModelAsset, mut i: usize) -> glam::Mat4 {
    let mut m = model.nodes[i].local_matrix();
    while let Some(parent) = model.nodes[i].parent {
        m = model.nodes[parent].local_matrix() * m;
        i = parent;
    }
    m
}

const START_YAW: f32 = 0.72;
const START_PITCH: f32 = 0.20;
/// One slow turn takes 90 s.
const TURN_RATE: f32 = std::f32::consts::TAU / 90.0;
/// Turning resumes this long after the player last touched the jet.
const IDLE_BEFORE_TURN_S: f32 = 12.0;
const FOV_DEG: f32 = 26.0;
/// Seconds a part takes to travel, about as long as the real gear.
const TRAVEL_S: f32 = 2.0;
/// Keeps the scene clear of the world's sea level, where the haze starts.
const ALTITUDE_M: f64 = 1500.0;

/// Parts as the jet stands on its wheels: only the gear is moved.
const PARKED: [bool; Part::ALL.len()] = {
    let mut moved = [false; Part::ALL.len()];
    moved[Part::Gear as usize] = true;
    moved
};

/// View and pose of the jet preview.
#[derive(Debug, Clone)]
pub struct Hangar {
    size: ModelSize,
    span_m: f32,
    /// Angle of the nose from the camera's right, radians.
    yaw: f32,
    pitch: f32,
    /// 1 fits the jet to the sheet; larger is closer.
    zoom: f32,
    target_yaw: f32,
    target_pitch: f32,
    target_zoom: f32,
    idle_s: f32,
    moved: [bool; Part::ALL.len()],
    travel: [f32; Part::ALL.len()],
    /// Loadout hung on the jet, as the renderer numbers them; 0 is none.
    loadout: u8,
    /// Number of the livery in the renderer; 0 is the model's own paint.
    pub livery: u8,
    /// Card width, eased when a page of another width opens.
    share: f32,
    target_share: f32,
    /// Distance factor that leaves room for dimension lines.
    room: f32,
    target_room: f32,
}

impl Hangar {
    pub fn new(size: ModelSize, span_m: f32) -> Self {
        Self {
            size,
            span_m,
            yaw: START_YAW,
            pitch: START_PITCH,
            zoom: 1.0,
            target_yaw: START_YAW,
            target_pitch: START_PITCH,
            target_zoom: 1.0,
            idle_s: IDLE_BEFORE_TURN_S,
            moved: PARKED,
            travel: PARKED.map(|m| if m { 1.0 } else { 0.0 }),
            loadout: 0,
            livery: 0,
            share: 0.3,
            target_share: 0.3,
            room: 1.0,
            target_room: 1.0,
        }
    }

    /// Length and height of the drawn model.
    pub fn size(&self) -> ModelSize {
        self.size
    }

    pub fn is_moved(&self, part: Part) -> bool {
        self.moved[part.index()]
    }

    /// Moves a part to its other position.
    pub fn toggle(&mut self, part: Part) {
        let i = part.index();
        self.moved[i] = !self.moved[i];
        self.idle_s = 0.0;
        // The flame comes out of an open nozzle.
        if part == Part::Afterburner && self.moved[i] {
            self.moved[Part::Nozzle.index()] = true;
        }
        if part == Part::Nozzle && !self.moved[i] {
            self.moved[Part::Afterburner.index()] = false;
        }
    }

    /// Everything back to a parked jet in the first view.
    pub fn reset(&mut self) {
        self.moved = PARKED;
        self.target_yaw = START_YAW;
        self.target_pitch = START_PITCH;
        self.target_zoom = 1.0;
        self.idle_s = 0.0;
    }

    /// Turns and tilts the jet, radians.
    pub fn turn(&mut self, yaw: f32, pitch: f32) {
        self.target_yaw += yaw;
        self.target_pitch = (self.target_pitch + pitch).clamp(-0.6, 1.35);
        self.idle_s = 0.0;
    }

    /// Moves closer (above 1) or away (below 1).
    pub fn zoom_by(&mut self, factor: f32) {
        self.target_zoom = (self.target_zoom * factor).clamp(0.7, 4.0);
        self.idle_s = 0.0;
    }

    /// Leaves room for a card covering this fraction of the screen, from the
    /// left, and for dimension lines around the jet.
    pub fn beside_card(&mut self, share: f32, dimensions: bool) {
        self.target_share = share;
        self.target_room = if dimensions { 1.3 } else { 1.0 };
    }

    /// Hangs loadout `index` of the aircraft's list on the jet.
    pub fn set_loadout(&mut self, index: Option<usize>) {
        self.loadout = index.and_then(|i| u8::try_from(i + 1).ok()).unwrap_or(0);
    }

    /// Moves everything on by `dt_s`.
    pub fn update(&mut self, dt_s: f32, turning: bool) {
        self.idle_s += dt_s;
        if turning && self.idle_s > IDLE_BEFORE_TURN_S {
            self.target_yaw += TURN_RATE * dt_s;
        }
        let k = 1.0 - (-14.0 * dt_s).exp();
        self.yaw += (self.target_yaw - self.yaw) * k;
        self.pitch += (self.target_pitch - self.pitch) * k;
        self.zoom += (self.target_zoom - self.zoom) * k;
        self.share += (self.target_share - self.share) * k;
        self.room += (self.target_room - self.room) * k;
        for (t, moved) in self.travel.iter_mut().zip(self.moved) {
            let step = dt_s / TRAVEL_S;
            *t = if moved {
                (*t + step).min(1.0)
            } else {
                (*t - step).max(0.0)
            };
        }
    }

    /// Finishes every movement at once, for repeatable screenshots.
    pub fn settle(&mut self) {
        self.travel = self.moved.map(|m| if m { 1.0 } else { 0.0 });
        self.yaw = self.target_yaw;
        self.pitch = self.target_pitch;
        self.zoom = self.target_zoom;
        self.share = self.target_share;
        self.room = self.target_room;
    }

    /// Whether this jet has such a part.
    pub fn has(&self, part: Part) -> bool {
        match part {
            Part::Tailhook => self.size.hook,
            Part::Bays => self.size.bays,
            _ => true,
        }
    }

    fn anim(&self) -> AircraftAnim {
        let at = |p: Part| {
            let t = self.travel[p.index()];
            t * t * (3.0 - 2.0 * t)
        };
        let deg = |p: Part, d: f32| at(p) * d.to_radians();
        AircraftAnim {
            gear_nose_deploy: at(Part::Gear),
            gear_main_l_deploy: at(Part::Gear),
            gear_main_r_deploy: at(Part::Gear),
            canopy_open: at(Part::Canopy),
            airbrake_l_rad: deg(Part::Airbrake, 60.0),
            airbrake_r_rad: deg(Part::Airbrake, 60.0),
            flaperon_l_rad: deg(Part::Flaperons, 20.0),
            flaperon_r_rad: deg(Part::Flaperons, 20.0),
            lef_l_rad: deg(Part::LeadingEdge, 25.0),
            lef_r_rad: deg(Part::LeadingEdge, 25.0),
            stabilator_l_rad: deg(Part::Stabilators, -20.0),
            stabilator_r_rad: deg(Part::Stabilators, -20.0),
            rudder_rad: deg(Part::Rudder, 28.0),
            tailhook_deploy: at(Part::Tailhook),
            nozzle_open: at(Part::Nozzle),
            // The others' nozzles only open.
            nozzle_vector_rad: if self.size.swivels {
                deg(Part::Nozzle, 18.0)
            } else {
                0.0
            },
            canard_l_rad: deg(Part::Stabilators, 15.0),
            canard_r_rad: deg(Part::Stabilators, 15.0),
            afterburner_plume: at(Part::Afterburner),
            bay_side_open: at(Part::Bays),
            bay_main_open: at(Part::Bays),
            loadout: self.loadout,
            landing_light: sortie_core::ramp::LandingLight::Landing,
            ..AircraftAnim::default()
        }
    }

    /// The jet on its sheet, and the dimension marks to draw over it.
    pub fn scene(
        &self,
        width: u32,
        height: u32,
        dimensions: bool,
        night: bool,
        time_s: f32,
    ) -> (Scene, Vec<SheetMark>) {
        let aspect = width as f32 / height.max(1) as f32;
        let fov = FOV_DEG.to_radians();
        let tan_x = (fov * 0.5).tan() * aspect;
        let free = 1.0 - self.share;
        // Far enough that the whole length fits beside the card, or the span
        // fits the height on a narrow screen.
        let room = 1.3 * self.size.length_m();
        let dist = (room / (2.0 * tan_x * free)).max(0.75 * room / (2.0 * (fov * 0.5).tan()))
            * self.room
            / self.zoom;

        // The jet turns under a fixed light, as on a turntable.
        let rotation = Quat::from_rotation_y(self.yaw);
        let centre = Vec3::new(0.0, 0.25, 0.5 * (self.size.min.z + self.size.max.z));
        let to_scene = |p: Vec3| rotation * (p - centre);

        let origin = DVec3::new(0.0, ALTITUDE_M, 0.0);
        let (sp, cp) = self.pitch.sin_cos();
        let eye = Vec3::new(0.0, sp, cp) * dist;
        let forward = -eye.normalize();
        let right = forward.cross(Vec3::Y).normalize();
        let up = right.cross(forward);
        // Slide the camera sideways so the jet is centred beside the card.
        let eye = eye - right * (self.share * tan_x * dist);
        let basis = CameraBasis {
            right: right.to_array(),
            up: up.to_array(),
            forward: forward.to_array(),
        };
        let camera_pos_m = origin + eye.as_dvec3();
        let project = |p: Vec3| {
            project_world_to_uv(
                &basis,
                camera_pos_m,
                fov,
                aspect,
                origin + to_scene(p).as_dvec3(),
            )
            .filter(|&(_, _, front)| front)
            .map(|(u, v, _)| [u, v])
        };

        // Nothing is drawn across the sheet's border.
        let edge = sheet_edge(&UiMetrics::new(width, height));
        let inset = [edge / width.max(1) as f32, edge / height.max(1) as f32];

        let (paper, ink) = if night {
            (Rgba8([38, 46, 42, 255]), Rgba8([70, 82, 75, 255]))
        } else {
            (Rgba8([202, 210, 201, 255]), Rgba8([178, 188, 178, 255]))
        };
        let scene = Scene {
            view: SkyView {
                camera: basis,
                vertical_fov_rad: fov,
                aspect,
                camera_altitude_m: camera_pos_m.y as f32,
                sun_dir: Vec3::new(-0.52, 0.72, 0.46).normalize().to_array(),
            },
            camera_pos_m,
            palette: studio_light(),
            show_terrain: false,
            test_mesh: None,
            aircraft: vec![AircraftInstance {
                model: 0,
                livery: self.livery,
                position_rel_m: to_scene(Vec3::ZERO) - eye,
                rotation,
                anim: self.anim(),
                forced_lod: Some(0),
                agl_m: None,
            }],
            people: Vec::new(),
            cockpit: None,
            hud: None,
            effects: EffectScene::default(),
            ui_overlay: None,
            dark: None,
            ordnance: sortie_render::scene::Ordnance::default(),
            ships: Default::default(),
            ramp: sortie_render::ramp::RampScene::default(),
            clouds: sortie_render::clouds::CloudWeather::default(),
            night: sortie_core::night::NightSky::default(),
            film_look: 0.0,
            studio: Some(Studio {
                paper,
                ink,
                lines: self
                    .floor_lines(&project)
                    .into_iter()
                    .filter_map(|[a, b]| clip(a, b, inset))
                    .collect(),
            }),
            time_s,
        };
        let marks = if dimensions {
            self.dimensions(&project)
                .into_iter()
                .filter_map(|mark| match mark {
                    SheetMark::Line(a, b) => clip(a, b, inset).map(|[a, b]| SheetMark::Line(a, b)),
                    SheetMark::Label(p, _) => clip(p, p, inset).map(|_| mark),
                })
                .collect()
        } else {
            Vec::new()
        };
        (scene, marks)
    }

    /// A 2 m grid on the ground under the wheels.
    fn floor_lines(&self, project: &impl Fn(Vec3) -> Option<[f32; 2]>) -> Vec<[[f32; 2]; 2]> {
        let y = self.size.ground_y;
        let mid = 0.5 * (self.size.min.z + self.size.max.z);
        let (hx, hz) = (8.0, 10.0);
        let mut lines = Vec::new();
        let mut add = |a: Vec3, b: Vec3| {
            if let (Some(a), Some(b)) = (project(a), project(b)) {
                lines.push([a, b]);
            }
        };
        for i in -4..=4 {
            let x = i as f32 * 2.0;
            add(Vec3::new(x, y, mid - hz), Vec3::new(x, y, mid + hz));
        }
        for i in -5..=5 {
            let z = mid + i as f32 * 2.0;
            add(Vec3::new(-hx, y, z), Vec3::new(hx, y, z));
        }
        lines
    }

    /// Length and span dimension lines on the ground, on the sides nearest
    /// the camera so the jet does not cover them.
    fn dimensions(&self, project: &impl Fn(Vec3) -> Option<[f32; 2]>) -> Vec<SheetMark> {
        let s = &self.size;
        let y = s.ground_y;
        let half = self.span_m * 0.5;
        // Camera direction in the jet's own axes.
        let cam = Quat::from_rotation_y(-self.yaw) * Vec3::Z;
        let side = if cam.x >= 0.0 { 1.0 } else { -1.0 };
        let end = if cam.z >= 0.0 { s.max.z } else { s.min.z };
        let out = if cam.z >= 0.0 { 1.0 } else { -1.0 };
        let mut marks = Vec::new();
        let mut dimension = |a: Vec3, b: Vec3, offset: Vec3, text: String| {
            let tick = offset.normalize() * 0.35;
            let (p, q) = (a + offset, b + offset);
            for (from, to) in [(p, q), (a + tick, p + tick), (b + tick, q + tick)] {
                if let (Some(u), Some(v)) = (project(from), project(to)) {
                    marks.push(SheetMark::Line(u, v));
                }
            }
            if let Some(m) = project((p + q) * 0.5) {
                marks.push(SheetMark::Label(m, text));
            }
        };
        dimension(
            Vec3::new(side * half, y, s.min.z),
            Vec3::new(side * half, y, s.max.z),
            Vec3::new(side * 0.9, 0.0, 0.0),
            format!("{:.2} m", s.length_m()),
        );
        dimension(
            Vec3::new(-half, y, end),
            Vec3::new(half, y, end),
            Vec3::new(0.0, 0.0, out * 0.9),
            format!("{:.2} m", self.span_m),
        );
        marks
    }
}

/// The part of a line inside the sheet, whose border is `inset` from each
/// edge (Liang and Barsky's method). `None` if it is all outside.
fn clip(a: [f32; 2], b: [f32; 2], inset: [f32; 2]) -> Option<[[f32; 2]; 2]> {
    let (mut t0, mut t1) = (0.0f32, 1.0f32);
    for i in 0..2 {
        let d = b[i] - a[i];
        for (p, q) in [(-d, a[i] - inset[i]), (d, 1.0 - inset[i] - a[i])] {
            if p == 0.0 {
                if q < 0.0 {
                    return None;
                }
            } else if p < 0.0 {
                t0 = t0.max(q / p);
            } else {
                t1 = t1.min(q / p);
            }
        }
    }
    let at = |t: f32| [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t];
    (t0 <= t1).then(|| [at(t0), at(t1)])
}

/// Clear daylight over pale ground, with no haze.
fn studio_light() -> SkyPalette {
    SkyPalette {
        ground: Srgb8::new(150, 152, 146),
        haze_density_per_m: 1.0e-9,
        haze_scale_height_m: 8000.0,
        ..SkyPalette::sierra()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hangar() -> Hangar {
        let size = ModelSize {
            min: Vec3::new(-4.9, -1.9, -7.0),
            max: Vec3::new(4.9, 3.0, 8.0),
            ground_y: -1.9,
            hook: true,
            bays: false,
            swivels: false,
        };
        Hangar::new(size, 9.45)
    }

    #[test]
    fn the_jet_fits_beside_the_card_at_every_angle() {
        let mut h = hangar();
        for card_share in [0.0, 0.3, 0.52] {
            for step in 0..16 {
                h.target_yaw = step as f32 * 0.4;
                h.beside_card(card_share, false);
                h.settle();
                for (w, ht) in [(1280, 720), (1280, 800), (3840, 2160)] {
                    let (scene, _) = h.scene(w, ht, false, false, 0.0);
                    let jet = scene.aircraft[0];
                    for p in [Vec3::new(0.0, 0.0, 8.0), Vec3::new(0.0, 0.0, -7.0)] {
                        let at =
                            scene.camera_pos_m + (jet.position_rel_m + jet.rotation * p).as_dvec3();
                        let (u, v, front) = project_world_to_uv(
                            &scene.view.camera,
                            scene.camera_pos_m,
                            scene.view.vertical_fov_rad,
                            scene.view.aspect,
                            at,
                        )
                        .expect("in front");
                        assert!(
                            front && u > card_share && u < 1.0,
                            "u={u} card={card_share}"
                        );
                        assert!((0.0..1.0).contains(&v), "v={v}");
                    }
                }
            }
        }
    }

    #[test]
    fn lines_stop_at_the_border() {
        let i = [0.1, 0.1];
        let [a, b] = clip([-1.0, 0.5], [2.0, 0.5], i).expect("crosses");
        assert!((a[0] - 0.1).abs() < 1e-5 && (b[0] - 0.9).abs() < 1e-5);
        assert_eq!(clip([0.0, 0.0], [1.0, 0.05], i), None);
        assert_eq!(clip([0.95, 0.5], [0.95, 0.5], i), None);
    }

    #[test]
    fn the_burner_needs_an_open_nozzle() {
        let mut h = hangar();
        h.toggle(Part::Afterburner);
        assert!(h.is_moved(Part::Nozzle));
        h.toggle(Part::Nozzle);
        assert!(!h.is_moved(Part::Afterburner));
        h.settle();
        assert_eq!(h.anim().nozzle_open, 0.0);
        assert_eq!(h.anim().gear_nose_deploy, 1.0, "it stands on its wheels");
    }
}
