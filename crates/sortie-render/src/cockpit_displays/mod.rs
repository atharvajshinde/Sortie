//! Live textures of the 3D cockpit: the screens with their buttons, RWR, DED,
//! and one shared sheet of warning lamps and digit windows.
//!
//! Symbols are anti-aliased vector strokes drawn on the CPU into reused
//! buffers. One surface is repainted per frame, so each refreshes at 12 Hz when
//! the game runs at 60 fps. Every value comes from [`HudState`] or
//! [`AvionicsState`]; a page with nothing to show says so.

mod canvas;
mod lamps;
mod more_pages;
mod pages;
mod sensor_pages;
mod standby;

use sortie_assets::displays::part_place;
use sortie_gl::{Filter, Gl, GlError, Texture2d, TextureDesc, TextureFormat, Wrap};

use crate::avionics::{AvionicsState, DisplayPage, ScreenView};
use crate::hud::HudState;
use crate::sensor::Picture;
use canvas::Canvas;
pub use lamps::wheels_missing;
use lamps::{LampSheet, lamp_sheet};

const M_PER_NM: f32 = 1852.0;
const KT_PER_MPS: f32 = 1.943_84;

type Rgb = [u8; 3];
const GREEN: Rgb = [84, 255, 128];
const DIM: Rgb = [30, 118, 58];
const WHITE: Rgb = [226, 236, 228];
const CYAN: Rgb = [92, 224, 255];
const AMBER: Rgb = [255, 184, 48];
const RED: Rgb = [255, 70, 50];
const SCREEN: Rgb = [2, 9, 5];
/// A screen without power.
const DEAD: Rgb = [3, 4, 4];

/// Lamp sheet grid; must match `LIVE_COLS`/`LIVE_ROWS` in
/// `tools/blender/cockpit_f16c.py`.
const LAMP_COLS: u32 = 8;
const LAMP_W: u32 = 64;
const LAMP_H: u32 = 32;

const SURFACES: usize = 9;
/// The surface with the lamps and digit windows.
const LAMPS: usize = 4;
/// From `mfd_T` on they are there only in jets whose model has them: a threat
/// display with buttons, in the place of the small one, one between the knees,
/// and two small standby screens.
const NAMES: [&str; SURFACES] = [
    "mfd_L",
    "mfd_R",
    "rwr",
    "ded",
    "indicators",
    "mfd_T",
    "mfd_C",
    "standby_L",
    "standby_R",
];
/// The standby screens, and how fine they are.
const STANDBY: [usize; 2] = [7, 8];
const STANDBY_PX: u32 = 160;
const SIZES: [(u32, u32); SURFACES] = [
    (256, 256),
    (256, 256),
    (128, 128),
    (256, 112),
    (512, 256),
    (256, 256),
    (256, 256),
    (STANDBY_PX, STANDBY_PX),
    (STANDBY_PX, STANDBY_PX),
];
/// A screen wider than this, m, can be split into parts and has a finer picture.
const WIDE_M: f32 = 0.15;
const WIDE_PX: u32 = 384;
/// Units across a screen with buttons, whatever its texture has.
const PAGE: f32 = 256.0;

/// Cabin height that lights the warning, m.
const THIN_CABIN_M: f32 = 3_500.0;

/// The screen with buttons that a surface shows, as in
/// [`AvionicsState::screens`].
const fn screen_of(surface: usize) -> Option<usize> {
    match surface {
        0 | 1 => Some(surface),
        5 => Some(2),
        6 => Some(3),
        _ => None,
    }
}

/// The least that dimmed warning lamps still give (estimated).
const WARNINGS_LEAST: f32 = 0.12;

/// How bright the surface of a display node is. `night` runs from 0 by day to
/// 1, when the warning lamps obey their dimmer.
pub(crate) fn brightness(node: &str, a: &AvionicsState, night: f32) -> f32 {
    let b = &a.brightness;
    match node {
        "ded" => b.data,
        "rwr" => b.screens * b.threats,
        "indicators" => 1.0 - night * (1.0 - b.warnings.max(WARNINGS_LEAST)),
        _ => {
            let surface = NAMES.iter().position(|n| *n == node);
            let tune = surface.and_then(screen_of).map(|i| a.screens[i].tune);
            b.screens * tune.map_or(1.0, |t| 0.05 + 0.95 * t.brightness)
        }
    }
}

/// GPU textures and paint buffers of the cockpit displays.
#[derive(Debug)]
pub struct CockpitDisplays {
    textures: Vec<Option<Texture2d>>,
    /// Those that the jet has.
    surfaces: Vec<usize>,
    canvases: Vec<Canvas>,
    lamps: LampSheet,
    next: usize,
    repaint_all: bool,
}

impl CockpitDisplays {
    /// Allocates textures for those displays that the jet has: `wide_m` gives
    /// their width.
    pub fn new(gl: &Gl, wide_m: impl Fn(&str) -> Option<f32>) -> Result<Self, GlError> {
        let mut textures = Vec::with_capacity(SURFACES);
        let mut canvases = Vec::with_capacity(SURFACES);
        for (surface, name) in NAMES.into_iter().enumerate() {
            let (mut width, mut height) = SIZES[surface];
            let Some(wide_m) = wide_m(name) else {
                textures.push(None);
                canvases.push(Canvas::new(1, 1));
                continue;
            };
            if screen_of(surface).is_some() && wide_m > WIDE_M {
                (width, height) = (WIDE_PX, WIDE_PX);
            }
            canvases.push(Canvas::new(width, height));
            textures.push(Some(gl.create_texture_2d(&TextureDesc {
                width,
                height,
                format: TextureFormat::Srgba8,
                filter: Filter::Trilinear,
                wrap: Wrap::Clamp,
                anisotropy: 4.0,
                data: None,
            })?));
        }
        Ok(Self {
            surfaces: (0..SURFACES).filter(|&i| textures[i].is_some()).collect(),
            textures,
            canvases,
            lamps: LampSheet::default(),
            next: 0,
            repaint_all: true,
        })
    }

    /// True for nodes that show one of these textures.
    pub fn is_display(node: &str) -> bool {
        NAMES.contains(&node)
    }

    /// The live texture of a display node.
    pub fn texture_for_node(&self, node: &str) -> Option<&Texture2d> {
        NAMES
            .iter()
            .position(|n| *n == node)
            .and_then(|i| self.textures[i].as_ref())
    }

    /// GPU memory of all display textures in bytes.
    pub fn size_bytes(&self) -> usize {
        self.textures
            .iter()
            .flatten()
            .map(Texture2d::size_bytes)
            .sum()
    }

    /// Repaints every surface on the next update.
    pub fn repaint_all_next(&mut self) {
        self.repaint_all = true;
    }

    /// Repaints the next surface in turn (all of them after a reset).
    pub(crate) fn update(
        &mut self,
        h: &HudState,
        a: &AvionicsState,
        picture: Option<&Picture>,
    ) -> Result<(), GlError> {
        let range = if self.repaint_all {
            0..self.surfaces.len()
        } else {
            self.next..self.next + 1
        };
        self.repaint_all = false;
        self.next = (self.next + 1) % self.surfaces.len().max(1);
        for &i in self.surfaces.get(range).unwrap_or_default() {
            let c = &mut self.canvases[i];
            if paint(i, c, &mut self.lamps, h, (a, picture))
                && let Some(texture) = &self.textures[i]
            {
                texture.update_sub_image(0, 0, c.w, c.h, &c.buf)?;
            }
        }
        Ok(())
    }
}

/// Paints one surface. False if it already showed all this.
fn paint(
    surface: usize,
    c: &mut Canvas,
    lamps: &mut LampSheet,
    h: &HudState,
    (a, picture): (&AvionicsState, Option<&Picture>),
) -> bool {
    if surface == LAMPS {
        return lamp_sheet(c, lamps, h, a);
    }
    let screen = screen_of(surface);
    let live = match surface {
        _ if screen.is_some() => a.power.screens,
        2 => a.power.threats,
        _ if STANDBY.contains(&surface) => a.power.dials,
        _ => a.power.up_front,
    };
    (c.view, c.ink) = (([0.0; 2], 1.0), 1.0);
    if !live {
        c.clear(DEAD);
        return true;
    }
    let Some(screen) = screen.map(|i| &a.screens[i]) else {
        c.clear(SCREEN);
        if STANDBY.contains(&surface) {
            if surface == STANDBY[0] {
                standby::flight_page(c, h);
            } else {
                standby::engine_page(c, h, a);
            }
            return true;
        }
        // The small displays also work while the large ones have no power.
        match a.booting.filter(|_| a.power.screens) {
            Some(done) => boot_page(c, surface, done),
            None if surface == 2 => pages::rwr_page(c, a),
            None => pages::ded_page(c, h, a),
        }
        return true;
    };
    let t = &screen.tune;
    // More contrast makes the ground darker and the symbols brighter.
    let ground = 1.0 + 6.0 * (0.5 - t.contrast).max(0.0);
    c.clear(SCREEN.map(|v| (f32::from(v) * ground) as u8));
    c.ink = (0.1 + 0.9 * t.symbols) * (0.7 + 0.6 * t.contrast);
    c.test_jet = a.test.is_some();
    let whole = c.w as f32 / PAGE;
    c.view.1 = whole;
    if let Some(done) = a.booting {
        boot_page(c, surface, done);
    } else if screen.menu {
        c.text_mid(128.0, 128.0, 11.0, DIM, "MENU");
        more_pages::button_labels(c, screen);
    } else if let Some((parts, chosen)) = screen.parts {
        for (i, page) in parts.into_iter().enumerate() {
            let (at, size) = part_place(i);
            c.view = (at.map(|k| k * c.w as f32), size * whole);
            show_page(c, page, screen, h, (a, picture));
            if usize::from(chosen) == i {
                c.rect(3.0, 3.0, 250.0, 250.0, WHITE);
            }
        }
        c.view = ([0.0; 2], whole);
        more_pages::button_labels(c, screen);
    } else {
        show_page(c, screen.page, screen, h, (a, picture));
        more_pages::button_labels(c, screen);
    }
    true
}

fn show_page(
    c: &mut Canvas,
    page: DisplayPage,
    v: &ScreenView,
    h: &HudState,
    (a, picture): (&AvionicsState, Option<&Picture>),
) {
    match page {
        DisplayPage::Radar if a.test.is_some() => pages::no_radar_page(c),
        DisplayPage::Radar if a.radar.maps => sensor_pages::ground_page(c, h, a, v),
        DisplayPage::Radar => pages::radar_page(c, h, a, v.range_nm),
        DisplayPage::Sensor => sensor_pages::sensor_page(c, a, v, picture),
        DisplayPage::Stores => match &a.test {
            Some(t) => pages::test_page(c, t),
            None => pages::stores_page(c, a),
        },
        DisplayPage::Engine => pages::engine_page(c, h, a),
        DisplayPage::Systems => pages::systems_page(c, a),
        DisplayPage::Fuel => more_pages::fuel_page(c, h, a),
        DisplayPage::Controls => more_pages::controls_page(c, h, a),
        DisplayPage::Situation => more_pages::situation_page(c, h, a, v),
        DisplayPage::Map => more_pages::map_page(c, h, a, v),
        DisplayPage::Faults => more_pages::list_page(c, "FAULTS", &a.faults, v),
        DisplayPage::Checklist => more_pages::list_page(c, "CHECKLIST", &a.checklist, v),
        DisplayPage::Recorder => sensor_pages::recorder_page(c, a),
        DisplayPage::Entry => more_pages::entry_page(c, &a.entry),
        DisplayPage::SelfTest => more_pages::list_page(c, "SELF TEST", &a.self_test, v),
        DisplayPage::Threats => {
            // It is drawn for a screen half as wide.
            let (at, k) = c.view;
            c.view = ([at[0] + 38.0 * k, at[1] + 30.0 * k], 1.4 * k);
            pages::rwr_page(c, a);
            c.view = (at, k);
            sensor_pages::defence_lines(c, a);
        }
    }
}

/// Self-test of a screen: `done` runs from 0 to 1.
fn boot_page(c: &mut Canvas, surface: usize, done: f32) {
    let (w, h) = (c.w as f32, c.h as f32);
    // The tubes warm up before anything can be read.
    if done < 0.12 + 0.05 * surface as f32 {
        return;
    }
    let size = (w / 24.0).max(8.0);
    c.text_mid(w * 0.5, h * 0.36, size, GREEN, "SELF TEST");
    let bar = (w * 0.2, h * 0.52, w * 0.6, size * 0.9);
    c.rect(bar.0, bar.1, bar.2, bar.3, DIM);
    c.fill(
        bar.0 + 2.0,
        bar.1 + 2.0,
        (bar.2 - 4.0) * done.clamp(0.0, 1.0),
        bar.3 - 4.0,
        GREEN,
    );
}

#[cfg(test)]
pub(crate) mod tests {
    use std::f32::consts::FRAC_PI_2;

    use sortie_core::stores::StoreKind;

    use super::lamps::{cell_origin, derive};
    use super::pages::radar_scale_nm;
    use super::*;
    use crate::avionics::{
        PanelPower, RadarContact, RwrThreat, SelectedWeapon, StationMark, StoresReadout,
        TestReadout, TextLine, ThreatLevel,
    };

    /// Level, clean and cold: a base for tests to change.
    pub(crate) fn blank_hud() -> HudState {
        HudState {
            heading_deg: 0.0,
            pitch_rad: 0.0,
            roll_rad: 0.0,
            alpha_rad: 0.0,
            beta_rad: 0.0,
            cas_kt: 0.0,
            mach: 0.0,
            altitude_m: 0.0,
            agl_m: 0.0,
            climb_mps: 0.0,
            nz_g: 1.0,
            throttle: 0.0,
            afterburner: 0.0,
            fuel_kg: 0.0,
            gear_deploy: 0.0,
            airbrake: 0.0,
            fbw_normal: true,
            crashed: false,
            vertical_fov_rad: 1.0,
            camera_label: "",
            show_help: false,
            ..HudState::default()
        }
    }

    fn screens([left, right]: [DisplayPage; 2]) -> [ScreenView; 4] {
        [left, right, DisplayPage::Threats, DisplayPage::Situation].map(|page| ScreenView {
            page,
            ..ScreenView::default()
        })
    }

    fn painted(surface: usize, h: &HudState, a: &AvionicsState) -> Canvas {
        let mut c = Canvas::new(SIZES[surface].0, SIZES[surface].1);
        paint(surface, &mut c, &mut LampSheet::default(), h, (a, None));
        c
    }

    fn px(c: &Canvas, x: u32, y: u32) -> Rgb {
        let i = ((y * c.w + x) * 4) as usize;
        [c.buf[i], c.buf[i + 1], c.buf[i + 2]]
    }

    #[test]
    fn a_contact_is_drawn_where_the_radar_sees_it() {
        let h = blank_hud();
        let mut a = AvionicsState::default();
        let empty = painted(0, &h, &a);
        a.contacts[3] = Some(RadarContact {
            azimuth_rad: 30f32.to_radians(),
            range_m: 15.0 * M_PER_NM,
            ..RadarContact::default()
        });
        assert!((radar_scale_nm(&a) - 20.0).abs() < f32::EPSILON);
        let c = painted(0, &h, &a);
        // Half of the right side across, three quarters of 20 NM up.
        assert_eq!(px(&c, 175, 84), WHITE);
        assert_ne!(px(&empty, 175, 84), WHITE);
    }

    #[test]
    fn every_page_looks_different_and_the_same_on_each_screen() {
        let mut a = AvionicsState::default();
        let mut seen: Vec<Vec<u8>> = Vec::new();
        for page in DisplayPage::ALL {
            a.screens.iter_mut().for_each(|s| s.page = page);
            let left = painted(0, &blank_hud(), &a);
            assert!(left.buf == painted(1, &blank_hud(), &a).buf);
            assert!(!seen.contains(&left.buf), "{page:?}");
            seen.push(left.buf);
        }
    }

    #[test]
    fn power_wakes_the_lamps_first_and_the_screens_later() {
        let h = blank_hud();
        let mut a = AvionicsState {
            power: PanelPower::DARK,
            lamp_test: true,
            ..AvionicsState::default()
        };
        let bright = |c: &Canvas| c.buf.as_chunks::<4>().0.iter().any(|p| p[1] > 120);
        assert!((0..SURFACES).all(|s| !bright(&painted(s, &h, &a))));
        assert!(!a.hud_on());
        a.power = PanelPower::BATTERY;
        assert!(bright(&painted(LAMPS, &h, &a)));
        assert!((0..LAMPS).all(|s| !bright(&painted(s, &h, &a))));
        a.power = PanelPower::FULL;
        a.booting = Some(0.5);
        assert!((0..LAMPS).all(|s| bright(&painted(s, &h, &a))) && !a.hud_on());
        a.booting = None;
        assert!(a.hud_on());
    }

    #[test]
    fn selecting_a_weapon_marks_its_missiles() {
        let h = blank_hud();
        let mut a = AvionicsState {
            screens: screens([DisplayPage::Radar, DisplayPage::Stores]),
            ..AvionicsState::default()
        };
        let empty = painted(1, &h, &a);
        a.stores = StoresReadout {
            selected: SelectedWeapon::Aim9,
            aim9_count: 2,
            aim9_carried: 2,
            powered: true,
            ..StoresReadout::default()
        };
        let mark = |lateral_m: f32, kind, loaded| StationMark {
            lateral_m,
            kind,
            loaded,
            hung: false,
            chosen: false,
        };
        a.stores.stations[0] = Some(mark(-4.0, StoreKind::Aim9m, true));
        a.stores.stations[1] = Some(mark(-3.0, StoreKind::Aim9m, false));
        let stores = painted(1, &h, &a);
        assert_ne!(empty.buf, stores.buf);
        assert_eq!(px(&stores, 52, 120), WHITE, "left wingtip missile");
        assert_ne!(px(&stores, 71, 120), WHITE, "empty station");
    }

    #[test]
    fn a_test_jet_shows_its_nozzles_where_others_show_weapons() {
        let h = blank_hud();
        let mut a = AvionicsState {
            screens: screens([DisplayPage::Radar, DisplayPage::Stores]),
            ..AvionicsState::default()
        };
        let (radar, stores) = (painted(0, &h, &a), painted(1, &h, &a));
        a.test = Some(TestReadout {
            nozzle_most_deg: 20.0,
            ..TestReadout::default()
        });
        assert_ne!(painted(0, &h, &a).buf, radar.buf);
        let straight = painted(1, &h, &a);
        assert_ne!(straight.buf, stores.buf);
        // Right nozzle fully up, left fully to the right.
        a.test = Some(TestReadout {
            nozzles_deg: [[0.0, 20.0], [20.0, 0.0]],
            nozzle_most_deg: 20.0,
            ..TestReadout::default()
        });
        let turned = painted(1, &h, &a);
        assert_eq!(px(&turned, 105, 166), WHITE);
        assert_eq!(px(&turned, 180, 127), WHITE);
        assert_ne!(px(&straight, 105, 166), WHITE);
    }

    #[test]
    fn threats_appear_on_their_bearing() {
        let h = blank_hud();
        let mut a = AvionicsState::default();
        a.threats[0] = Some(RwrThreat {
            azimuth_rad: FRAC_PI_2,
            strength: 1.0,
            level: ThreatLevel::Launch,
            symbol: TextLine::new("29"),
        });
        let c = painted(2, &h, &a);
        let red = |x0: u32, x1: u32| {
            (0..128)
                .flat_map(|y| (x0..x1).map(move |x| (x, y)))
                .filter(|&(x, y)| px(&c, x, y) == RED)
                .count()
        };
        assert!(red(66, 128) > 30, "drawn to the right");
        assert_eq!(red(0, 60), 0, "nothing on the left");
        assert!(derive(&h, &a).launch);
    }

    #[test]
    fn lamps_follow_their_conditions() {
        let mut h = blank_hud();
        let mut a = AvionicsState::default();
        a.engine.running = true;
        a.systems.pressure = 1.0;
        let centre = |c: &Canvas, cell: u32| {
            let (x, y) = cell_origin(cell);
            px(c, x as u32 + 4, y as u32 + 4)
        };
        let dark = painted(4, &h, &a);
        assert_eq!(centre(&dark, 0), [13, 14, 14]);
        a.lamps.master_caution = true;
        h.gear_deploy = 1.0;
        let lit = painted(4, &h, &a);
        assert!(centre(&lit, 0)[0] > 200, "master caution is amber");
        assert!(centre(&lit, 17)[1] > 200, "left gear is green");
        // Gear up, slow, low and sinking sets the landing warning.
        h.gear_deploy = 0.0;
        h.agl_m = 200.0;
        h.altitude_m = 1400.0;
        h.cas_kt = 160.0;
        h.climb_mps = -4.0;
        assert!(derive(&h, &a).landing_config);
        h.cas_kt = 260.0;
        assert!(!derive(&h, &a).landing_config);
        // One hydraulic system of two is gone, and the anti-skid is off.
        let good = painted(4, &h, &a);
        a.systems.each_pressure = [Some(1.0), Some(0.2), None];
        a.systems.anti_skid_off = true;
        let bad = painted(4, &h, &a);
        assert_eq!(a.systems.pressure_text(), "100/20");
        for cell in [3, 24 + 11] {
            assert_ne!(centre(&good, cell), centre(&bad, cell), "lamp {cell}");
        }
    }

    #[test]
    fn a_twin_says_which_engine_is_out() {
        let label = |left, right: Option<bool>| {
            let engine = |failed| crate::avionics::EngineReadout {
                failed,
                ..Default::default()
            };
            let a = AvionicsState {
                engine: engine(left),
                right_engine: right.map(engine),
                ..AvionicsState::default()
            };
            a.engine_label("ENGINE", |e| e.failed)
        };
        assert_eq!(label(true, None), "ENGINE");
        assert_eq!(label(true, Some(false)), "L ENGINE");
        assert_eq!(label(false, Some(true)), "R ENGINE");
        assert_eq!(label(true, Some(true)), "ENGINE");
    }

    #[test]
    fn a_sheet_kept_up_to_date_looks_like_a_new_one() {
        let mut h = blank_hud();
        let mut a = AvionicsState::default();
        let mut sheet = LampSheet::default();
        let mut kept = Canvas::new(SIZES[LAMPS].0, SIZES[LAMPS].1);
        assert!(paint(LAMPS, &mut kept, &mut sheet, &h, (&a, None)));
        assert!(!paint(LAMPS, &mut kept, &mut sheet, &h, (&a, None)));
        for i in 0..40 {
            h.mach = 0.3 * i as f32;
            h.altitude_m = 317.0 * i as f32;
            h.agl_m = 30.0 * (i % 5) as f32;
            h.gear_deploy = (i % 3) as f32 * 0.5;
            h.alpha_rad = 0.02 * i as f32;
            a.engine.running = i % 4 != 0;
            a.lamps.master_caution = i % 2 == 0;
            a.stores.flares = 60 - i;
            assert!(paint(LAMPS, &mut kept, &mut sheet, &h, (&a, None)));
            assert!(kept.buf == painted(LAMPS, &h, &a).buf, "step {i}");
        }
    }

    #[test]
    fn strokes_leave_out_no_pixel() {
        let mut fast = Canvas::new(96, 80);
        let mut slow = Canvas::new(96, 80);
        fast.clear(SCREEN);
        slow.clear(SCREEN);
        for i in 0..300 {
            let at = |k: f32, m: f32| (i as f32 * k).sin() * m * 0.6 + m * 0.5;
            let (x0, y0) = (at(1.3, 96.0), at(2.1, 80.0));
            let (x1, y1) = (at(0.7, 96.0), at(3.7, 80.0));
            let width = 1.1 + (i % 7) as f32 * 0.4;
            fast.line(x0, y0, x1, y1, width, GREEN);
            // The same without shortcuts.
            let (dx, dy) = (x1 - x0, y1 - y0);
            let len2 = (dx * dx + dy * dy).max(1e-6);
            for y in 0..80 {
                for x in 0..96 {
                    let (px, py) = (x as f32 + 0.5 - x0, y as f32 + 0.5 - y0);
                    let t = ((px * dx + py * dy) / len2).clamp(0.0, 1.0);
                    let dist = (px - t * dx).hypot(py - t * dy);
                    slow.blend(x, y, GREEN, width * 0.5 + 0.5 - dist);
                }
            }
            assert!(fast.buf == slow.buf, "stroke {i}");
        }
    }
}
