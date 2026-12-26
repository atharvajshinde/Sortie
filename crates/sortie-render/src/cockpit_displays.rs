//! Live textures of the 3D cockpit: two MFDs, RWR, DED, and one shared sheet of
//! warning lamps and digit windows.
//!
//! Symbols are anti-aliased vector strokes drawn on the CPU into reused
//! buffers. One surface is repainted per frame, so each refreshes at 12 Hz when
//! the game runs at 60 fps. Every value comes from [`HudState`] or
//! [`AvionicsState`]; a page with nothing to show says so.

use std::f32::consts::{FRAC_PI_2, PI};

use sortie_gl::{Filter, Gl, GlError, Texture2d, TextureDesc, TextureFormat, Wrap};

use crate::avionics::{
    AvionicsState, DisplayPage, OxygenReadout, SelectedWeapon, TestReadout, ThreatLevel,
};
use crate::cockpit_dials::{FT_PER_M, LB_PER_KG};
use crate::hud::HudState;
use crate::stroke_font;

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

const SURFACES: usize = 5;
/// The surface with the lamps and digit windows.
const LAMPS: usize = 4;
const NAMES: [&str; SURFACES] = ["mfd_L", "mfd_R", "rwr", "ded", "indicators"];
const SIZES: [(u32, u32); SURFACES] = [(256, 256), (256, 256), (128, 128), (256, 112), (512, 256)];

/// The least that dimmed warning lamps still give (estimated).
const WARNINGS_LEAST: f32 = 0.12;

/// How bright the surface of a display node is. `night` runs from 0 by day to
/// 1, when the warning lamps obey their dimmer.
pub(crate) fn brightness(node: &str, a: &AvionicsState, night: f32) -> f32 {
    let b = &a.brightness;
    match node {
        "ded" => b.data,
        "indicators" => 1.0 - night * (1.0 - b.warnings.max(WARNINGS_LEAST)),
        _ => b.screens,
    }
}

/// GPU textures and paint buffers of the cockpit displays.
#[derive(Debug)]
pub struct CockpitDisplays {
    textures: Vec<Texture2d>,
    canvases: Vec<Canvas>,
    lamps: LampSheet,
    next: usize,
    repaint_all: bool,
}

impl CockpitDisplays {
    /// Allocates the display textures.
    pub fn new(gl: &Gl) -> Result<Self, GlError> {
        let mut textures = Vec::with_capacity(SURFACES);
        for (width, height) in SIZES {
            textures.push(gl.create_texture_2d(&TextureDesc {
                width,
                height,
                format: TextureFormat::Srgba8,
                filter: Filter::Trilinear,
                wrap: Wrap::Clamp,
                anisotropy: 4.0,
                data: None,
            })?);
        }
        Ok(Self {
            textures,
            canvases: SIZES.iter().map(|&(w, h)| Canvas::new(w, h)).collect(),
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
            .map(|i| &self.textures[i])
    }

    /// GPU memory of all display textures in bytes.
    pub fn size_bytes(&self) -> usize {
        self.textures.iter().map(Texture2d::size_bytes).sum()
    }

    /// Repaints every surface on the next update.
    pub fn repaint_all_next(&mut self) {
        self.repaint_all = true;
    }

    /// Repaints the next surface in turn (all of them after a reset).
    pub fn update(&mut self, h: &HudState, a: &AvionicsState) -> Result<(), GlError> {
        let range = if self.repaint_all {
            0..SURFACES
        } else {
            self.next..self.next + 1
        };
        self.repaint_all = false;
        self.next = (self.next + 1) % SURFACES;
        for i in range {
            let c = &mut self.canvases[i];
            if paint(i, c, &mut self.lamps, h, a) {
                self.textures[i].update_sub_image(0, 0, c.w, c.h, &c.buf)?;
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
    a: &AvionicsState,
) -> bool {
    if surface == LAMPS {
        return lamp_sheet(c, lamps, h, a);
    }
    let live = match surface {
        0 | 1 => a.power.screens,
        2 => a.power.threats,
        _ => a.power.up_front,
    };
    if !live {
        c.clear(DEAD);
        return true;
    }
    c.clear(SCREEN);
    c.test_jet = a.test.is_some();
    // The small displays also work while the large ones have no power.
    if let Some(done) = a.booting.filter(|_| surface < 2 || a.power.screens) {
        boot_page(c, surface, done);
        return true;
    }
    match surface {
        0 | 1 => match a.pages[surface] {
            DisplayPage::Radar if a.test.is_some() => no_radar_page(c),
            DisplayPage::Radar => radar_page(c, h, a),
            DisplayPage::Stores => match &a.test {
                Some(t) => test_page(c, t),
                None => stores_page(c, a),
            },
            DisplayPage::Engine => engine_page(c, h, a),
            DisplayPage::Systems => systems_page(c, a),
        },
        2 => rwr_page(c, a),
        _ => ded_page(c, h, a),
    }
    true
}

/// Bottom row of buttons, the same on every page: four pages, and one that
/// swaps the two screens.
const PAGE_BUTTONS: [(&str, Option<DisplayPage>); 5] = [
    ("SYS", Some(DisplayPage::Systems)),
    ("FCR", Some(DisplayPage::Radar)),
    ("ENG", Some(DisplayPage::Engine)),
    ("SMS", Some(DisplayPage::Stores)),
    ("SWAP", None),
];

/// Labels beside the display buttons, top and bottom rows.
fn button_labels(c: &mut Canvas, top: [&str; 5], page: DisplayPage) {
    for (i, (t, (name, opens))) in top.iter().zip(PAGE_BUTTONS).enumerate() {
        // The jet with test gear in their place.
        let name = match opens {
            Some(DisplayPage::Radar) if c.test_jet => "",
            Some(DisplayPage::Stores) if c.test_jet => "TVC",
            _ => name,
        };
        let x = 40.0 + 44.0 * i as f32;
        c.text_mid(x, 12.0, 9.0, GREEN, t);
        c.text_mid(x, 244.0, 9.0, GREEN, name);
        if opens == Some(page) {
            c.rect(x - 19.0, 236.0, 38.0, 16.0, GREEN);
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

/// Cabin height that lights the warning, m.
const THIN_CABIN_M: f32 = 3_500.0;

/// Electrical power, hydraulics, starter, brakes and doors.
fn systems_page(c: &mut Canvas, a: &AvionicsState) {
    button_labels(c, ["", "", "", "", ""], DisplayPage::Systems);
    let s = &a.systems;
    let on = |b: bool| if b { ("ON", GREEN) } else { ("OFF", AMBER) };
    let source = match (s.emergency, s.generator) {
        (true, _) => ("EMERG", AMBER),
        (false, true) => ("GEN", GREEN),
        (false, false) => ("BATT", AMBER),
    };
    let (pressure, charge) = (s.pressure_text(), format!("{:.0} PCT", s.charge * 100.0));
    let cabin = format!("{:.1} KM", s.cabin_altitude_m / 1000.0);
    let oxygen = match s.oxygen {
        OxygenReadout::Normal => None,
        OxygenReadout::Left(share) => Some((format!("{:.0} PCT", share * 100.0), GREEN)),
        OxygenReadout::Emergency => Some(("EMERG".to_owned(), AMBER)),
        OxygenReadout::Failed => Some(("FAIL".to_owned(), RED)),
    };
    let uses = s.brake_uses.unwrap_or(0).to_string();
    let low = |share: f32| if share < 0.5 { AMBER } else { GREEN };
    let rows = [
        ("POWER", source.0, source.1),
        ("BATTERY", on(s.battery).0, on(s.battery).1),
        ("CHARGE", charge.as_str(), low(s.charge)),
        ("HYDRAULIC", pressure.as_str(), low(s.lowest_pressure())),
        ("ENGINE", "", GREEN),
        if s.tyre_burst {
            ("TYRE", "BURST", RED)
        } else if s.brake_uses.is_some() {
            ("BRAKE USES", uses.as_str(), AMBER)
        } else if s.parking_brake {
            ("PARK BRAKE", "SET", AMBER)
        } else {
            ("PARK BRAKE", "OFF", GREEN)
        },
        match s.canopy_open {
            _ if s.cabin_altitude_m > THIN_CABIN_M => ("CABIN ALT", cabin.as_str(), AMBER),
            o if o < 0.01 => ("CANOPY", "CLOSED", GREEN),
            _ => ("CANOPY", "OPEN", AMBER),
        },
        if let Some((text, col)) = &oxygen {
            ("OXYGEN", text.as_str(), *col)
        } else if s.launch_bar {
            ("LAUNCH BAR", "DOWN", AMBER)
        } else if s.hook_down {
            ("HOOK", "DOWN", AMBER)
        } else {
            ("HOOK", "UP", GREEN)
        },
    ];
    for (i, (name, value, col)) in rows.into_iter().enumerate() {
        let y = 48.0 + 23.0 * i as f32;
        c.text(26.0, y, 11.0, GREEN, name);
        c.text(150.0, y, 11.0, col, value);
        if name != "ENGINE" {
            continue;
        }
        for (side, e) in a.engines().enumerate() {
            let (value, col) = match (e.hung, e.starting, e.running) {
                (true, ..) => ("HUNG", RED),
                (_, true, _) => ("START", AMBER),
                (.., true) => ("RUN", GREEN),
                _ => ("OFF", AMBER),
            };
            // A twin has them side by side.
            if a.right_engine.is_some() {
                let x = 122.0 + 64.0 * side as f32;
                c.text(x, y, 11.0, GREEN, ["L", "R"][side.min(1)]);
                c.text(x + 13.0, y, 11.0, col, value);
            } else {
                c.text(150.0, y, 11.0, col, value);
            }
        }
    }
}

/// Smallest radar scale, in nautical miles, that shows every contact.
fn radar_scale_nm(a: &AvionicsState) -> f32 {
    let far = a
        .contacts
        .iter()
        .flatten()
        .map(|t| t.range_m / M_PER_NM)
        .fold(0.0, f32::max);
    [10.0, 20.0, 40.0, 80.0]
        .into_iter()
        .find(|s| far <= *s)
        .unwrap_or(160.0)
}

/// In the place of the radar on a jet that has none.
fn no_radar_page(c: &mut Canvas) {
    button_labels(c, ["", "", "", "", ""], DisplayPage::Radar);
    c.text_mid(128.0, 120.0, 13.0, GREEN, "NO RADAR");
    c.text_mid(128.0, 144.0, 10.0, DIM, "TEST AIRCRAFT");
}

/// Whole degrees for a screen, where a small negative angle reads 0 and not -0.
fn whole(deg: f32) -> f32 {
    deg.round() + 0.0
}

/// Canards and nozzles as they stand, seen from behind.
fn test_page(c: &mut Canvas, t: &TestReadout) {
    button_labels(c, ["", "", "TVC", "", ""], DisplayPage::Stores);
    c.text_mid(128.0, 36.0, 10.0, GREEN, "CANARDS");
    for (side, deg) in [-1.0, 1.0].into_iter().zip(t.canards_deg) {
        let x = 128.0 + side * 66.0;
        // Side view: the leading edge is to the left.
        let (s, k) = deg.to_radians().sin_cos();
        c.line(x - 30.0, 64.0, x + 30.0, 64.0, 1.2, DIM);
        c.line(
            x - 26.0 * k,
            64.0 - 26.0 * s,
            x + 26.0 * k,
            64.0 + 26.0 * s,
            3.0,
            GREEN,
        );
        c.text_mid(x, 100.0, 11.0, GREEN, &format!("{:+.0}", whole(deg)));
    }
    c.text_mid(128.0, 122.0, 10.0, GREEN, "NOZZLES");
    let most = t.nozzle_most_deg.max(1.0);
    for (side, [up, right]) in [-1.0, 1.0].into_iter().zip(t.nozzles_deg) {
        let (x, y) = (128.0 + side * 52.0, 166.0);
        c.circle(x, y, 34.0, 1.2, DIM);
        c.line(x - 34.0, y, x + 34.0, y, 1.0, DIM);
        c.line(x, y - 34.0, x, y + 34.0, 1.0, DIM);
        // The jet leaves towards the dot: up to lift the nose, and to the side
        // to which the nose turns.
        let (dx, dy) = (34.0 * right / most, -34.0 * up / most);
        c.line(x, y, x + dx, y + dy, 2.0, GREEN);
        c.circle(x + dx, y + dy, 5.0, 2.4, WHITE);
        let text = format!("{:+.0} {:+.0}", whole(up), whole(right));
        c.text_mid(x, 218.0, 11.0, GREEN, &text);
    }
}

/// Fire-control radar: azimuth across (+-60 degrees), range upwards.
fn radar_page(c: &mut Canvas, h: &HudState, a: &AvionicsState) {
    const X0: f32 = 34.0;
    const X1: f32 = 222.0;
    const Y0: f32 = 222.0;
    const Y1: f32 = 38.0;
    let mid = 0.5 * (X0 + X1);
    button_labels(c, ["CRM", "RWS", "NORM", "", "CNTL"], DisplayPage::Radar);
    for i in 1..4 {
        let f = i as f32 / 4.0;
        c.line(
            X0,
            Y0 + (Y1 - Y0) * f,
            X0 + 6.0,
            Y0 + (Y1 - Y0) * f,
            1.4,
            GREEN,
        );
        c.line(
            X1 - 6.0,
            Y0 + (Y1 - Y0) * f,
            X1,
            Y0 + (Y1 - Y0) * f,
            1.4,
            GREEN,
        );
    }
    for i in -1..=1 {
        let x = mid + (X1 - X0) * i as f32 / 4.0;
        c.line(x, Y0 - 6.0, x, Y0, 1.4, GREEN);
    }
    // Horizon line: bank and pitch at a glance.
    let (s, k) = (-h.roll_rad).sin_cos();
    let y = 0.5 * (Y0 + Y1) + (h.pitch_rad.to_degrees() * 1.5).clamp(-70.0, 70.0);
    for side in [-1.0, 1.0] {
        let (a0, a1) = (side * 14.0, side * 66.0);
        c.line(
            mid + a0 * k,
            y + a0 * s,
            mid + a1 * k,
            y + a1 * s,
            1.6,
            CYAN,
        );
        c.line(
            mid + a1 * k,
            y + a1 * s,
            mid + a1 * k - 7.0 * s,
            y + a1 * s + 7.0 * k,
            1.6,
            CYAN,
        );
    }
    let scale = radar_scale_nm(a);
    c.text(4.0, 62.0, 11.0, GREEN, &format!("{scale:.0}"));

    let mut any = false;
    for t in a.contacts.iter().flatten() {
        any = true;
        let x = mid + (t.azimuth_rad.to_degrees() / 60.0).clamp(-1.0, 1.0) * 0.5 * (X1 - X0);
        let y = Y0 + (Y1 - Y0) * (t.range_m / M_PER_NM / scale).clamp(0.0, 1.0);
        let col = if t.friendly { GREEN } else { WHITE };
        if t.friendly {
            c.circle(x, y, 6.0, 2.0, col);
        } else {
            c.fill(x - 5.0, y - 5.0, 10.0, 10.0, col);
        }
        if t.locked {
            c.circle(x, y, 11.0, 1.8, AMBER);
            // Closure caret and digits against the range scale.
            c.line(X1 - 12.0, y, X1 - 3.0, y - 6.0, 1.8, AMBER);
            c.line(X1 - 12.0, y, X1 - 3.0, y + 6.0, 1.8, AMBER);
            let closure = t.closure_mps * KT_PER_MPS;
            c.text(168.0, 33.0, 10.0, AMBER, &format!("{closure:+.0}"));
            let nm = t.range_m / M_PER_NM;
            c.text(X0, 33.0, 10.0, AMBER, &format!("{nm:.1}NM"));
        }
    }
    if !any {
        c.text_mid(mid, 200.0, 10.0, DIM, "NO CONTACTS");
    }
}

/// Stores page: what is loaded, what is selected, armed or safe.
fn stores_page(c: &mut Canvas, a: &AvionicsState) {
    let s = &a.stores;
    let bomb = s.selected == SelectedWeapon::Bomb;
    let mode = if bomb { "A-G" } else { "A-A" };
    button_labels(c, [mode, "", "", "", "INV"], DisplayPage::Stores);
    // Planform with the nine stations.
    let wing = [
        (128.0, 44.0),
        (134.0, 78.0),
        (204.0, 116.0),
        (204.0, 128.0),
        (138.0, 128.0),
        (134.0, 150.0),
    ];
    for side in [-1.0, 1.0] {
        for w in wing.windows(2) {
            let m = |p: (f32, f32)| (128.0 + side * (p.0 - 128.0), p.1);
            let (p, q) = (m(w[0]), m(w[1]));
            c.line(p.0, p.1, q.0, q.1, 1.4, DIM);
        }
    }
    // In the order they are fired: wingtips first, right before left. An
    // AIM-120 hangs where the third and fourth AIM-9 would.
    let xs = [204.0, 52.0, 184.0, 72.0, 164.0, 92.0];
    let aim9 = s.selected == SelectedWeapon::Aim9;
    let aim120 = s.selected == SelectedWeapon::Aim120;
    let missiles = |c: &mut Canvas, xs: &[f32], carried: u8, count: u8, selected: bool| {
        let carried = carried.max(count);
        let on = usize::from(carried - count)..usize::from(carried);
        for (i, x) in xs.iter().enumerate() {
            let loaded = on.contains(&i);
            let col = match (loaded, selected) {
                (true, true) => WHITE,
                (true, false) => GREEN,
                _ => DIM,
            };
            c.line(*x, 104.0, *x, 134.0, if loaded { 3.0 } else { 1.2 }, col);
            if loaded {
                c.line(x - 4.0, 134.0, x + 4.0, 134.0, 2.0, col);
                c.line(x - 3.0, 110.0, x + 3.0, 110.0, 2.0, col);
            }
        }
    };
    if s.aim120_carried > 0 {
        missiles(c, &xs[..2], s.aim9_carried, s.aim9_count, aim9);
        missiles(c, &xs[2..4], s.aim120_carried, s.aim120_count, aim120);
    } else {
        missiles(c, &xs, s.aim9_carried, s.aim9_count, aim9);
    }
    let row = |c: &mut Canvas, y: f32, on: bool, text: &str| {
        c.text(24.0, y, 12.0, if on { WHITE } else { GREEN }, text);
        if on {
            c.rect(18.0, y - 15.0, 112.0, 20.0, WHITE);
        }
    };
    row(c, 176.0, aim9, &format!("{} AIM-9", s.aim9_count));
    row(
        c,
        202.0,
        s.selected == SelectedWeapon::Gun,
        &format!("GUN {}", s.gun_rounds),
    );
    if bomb || s.bombs > 0 {
        row(c, 228.0, bomb, &format!("{} MK82", s.bombs));
        for i in 0..s.bombs.min(2) {
            let x = 124.0 + 8.0 * f32::from(i);
            c.line(x, 132.0, x, 146.0, 3.0, if bomb { WHITE } else { GREEN });
        }
    }
    if s.aim120_carried > 0 {
        let text = format!("{} AIM-120", s.aim120_count);
        c.text(
            148.0,
            228.0,
            12.0,
            if aim120 { WHITE } else { GREEN },
            &text,
        );
        if aim120 {
            c.rect(142.0, 213.0, 100.0, 20.0, WHITE);
        }
    }
    c.text(148.0, 176.0, 11.0, GREEN, &format!("FLR {:3}", s.flares));
    c.text(148.0, 202.0, 11.0, GREEN, &format!("CHF {:3}", s.chaff));
    let (text, col) = match (s.master_arm, (aim9 || aim120) && s.seeker_lock) {
        (true, true) => ("LOCK", RED),
        (true, false) => ("ARM", AMBER),
        (false, _) => ("SAFE", GREEN),
    };
    c.text_mid(128.0, 34.0, 13.0, col, text);
}

/// Engine and aircraft state, shown while no weapon is selected.
fn engine_page(c: &mut Canvas, h: &HudState, a: &AvionicsState) {
    button_labels(c, ["ENG", "", "FUEL", "", "FLCS"], DisplayPage::Engine);
    let twin = a.right_engine.is_some();
    for (i, name) in ["RPM", "FTIT", "NOZ", "AB"].into_iter().enumerate() {
        c.text_mid(38.0 + 52.0 * i as f32, 38.0, 9.0, GREEN, name);
    }
    for (side, e) in a.engines().enumerate() {
        // The left engine's bars stand left of the right one's.
        let (dx, wide, size) = match (twin, side) {
            (false, _) => (0.0, 16.0, 10.0),
            (true, 0) => (-5.0, 11.0, 8.0),
            (true, _) => (10.0, 11.0, 8.0),
        };
        let bar = |c: &mut Canvas, i: usize, frac: f32, value: f32, col: Rgb| {
            let x = 30.0 + 52.0 * i as f32 + dx;
            c.rect(x, 48.0, wide, 78.0, DIM);
            let f = 76.0 * frac.clamp(0.0, 1.0);
            c.fill(x + 1.0, 125.0 - f, wide - 2.0, f, col);
            // Two numbers of up to four digits need two lines.
            let y = 144.0 + if twin { 11.0 * side as f32 - 4.0 } else { 0.0 };
            c.text_mid(38.0 + 52.0 * i as f32, y, size, col, &format!("{value:.0}"));
        };
        let rpm = e.rpm_frac * 100.0;
        bar(c, 0, rpm / 110.0, rpm, GREEN);
        let hot = if e.egt_c > 1000.0 { RED } else { GREEN };
        bar(c, 1, (e.egt_c - 200.0) / 1000.0, e.egt_c, hot);
        bar(c, 2, e.nozzle_open, e.nozzle_open * 100.0, GREEN);
        let ab = if e.afterburner > 0.05 { AMBER } else { DIM };
        bar(c, 3, e.afterburner, e.afterburner * 100.0, ab);
    }

    let lb = h.fuel_kg * LB_PER_KG;
    let low = if a.lamps.fuel_low { AMBER } else { GREEN };
    c.text(20.0, 172.0, 11.0, low, &format!("FUEL {lb:5.0} LB"));
    let pph = flow_pph(a);
    c.text(20.0, 192.0, 11.0, GREEN, &format!("FLOW {pph:5.0} PPH"));
    // Only what is out of the ordinary.
    let s = &a.systems;
    let line = if s.engine_stalls {
        Some(("COMPRESSOR STALL".to_owned(), RED))
    } else if s.engine_backup {
        Some(("BACKUP CONTROL".to_owned(), AMBER))
    } else if s.dumping {
        Some(("FUEL DUMP".to_owned(), AMBER))
    } else if s.refuel_door > 0.0 {
        let text = if s.refuel_door >= 1.0 {
            "AR READY"
        } else {
            "AR DOOR"
        };
        Some((text.to_owned(), CYAN))
    } else {
        s.external_fuel_kg
            .map(|kg| (format!("EXT {:5.0} LB", kg * LB_PER_KG), GREEN))
    };
    if let Some((text, col)) = line {
        c.text(20.0, 204.0, 9.0, col, &text);
    }
    let g_col = if h.nz_g > 7.5 { RED } else { GREEN };
    c.text(178.0, 172.0, 11.0, g_col, &format!("G {:+.1}", h.nz_g));
    c.text(
        178.0,
        192.0,
        11.0,
        GREEN,
        &format!("A {:.1}", h.alpha_rad.to_degrees()),
    );
    let gear = match h.gear_deploy {
        g if g > 0.99 => ("GEAR DN", GREEN),
        g if g < 0.01 => ("GEAR UP", GREEN),
        _ => ("GEAR --", AMBER),
    };
    c.text(20.0, 218.0, 11.0, gear.1, gear.0);
    let law = if let Some((text, warns)) = a.systems.controls {
        (text, if warns { AMBER } else { CYAN })
    } else if h.fbw_normal {
        ("FLCS NORM", GREEN)
    } else {
        ("FLCS DIRECT", AMBER)
    };
    c.text(118.0, 218.0, 11.0, law.1, law.0);
    if a.engines().any(|e| !e.running) {
        let text = a.engine_label("ENG OFF", |e| !e.running);
        c.fill(70.0, 76.0, 116.0, 24.0, SCREEN);
        c.rect(70.0, 76.0, 116.0, 24.0, AMBER);
        c.text_mid(128.0, 88.0, 12.0, AMBER, &text);
    }
}

/// Fuel flow of all engines, pounds an hour.
fn flow_pph(a: &AvionicsState) -> f32 {
    let kg_s: f32 = a.engines().map(|e| e.fuel_flow_kg_s).sum();
    kg_s * LB_PER_KG * 3600.0
}

/// Radar warning receiver: stronger emitters sit nearer the centre.
fn rwr_page(c: &mut Canvas, a: &AvionicsState) {
    let m = 64.0;
    c.circle(m, m, 58.0, 1.2, DIM);
    c.circle(m, m, 30.0, 1.2, GREEN);
    c.line(m - 6.0, m, m + 6.0, m, 1.4, GREEN);
    c.line(m, m - 6.0, m, m + 6.0, 1.4, GREEN);
    for i in 0..12 {
        let (s, k) = (i as f32 * PI / 6.0).sin_cos();
        let r = if i % 3 == 0 { 50.0 } else { 54.0 };
        c.line(m + s * r, m - k * r, m + s * 58.0, m - k * 58.0, 1.4, GREEN);
    }
    for t in a.threats.iter().flatten() {
        let r = 12.0 + 40.0 * (1.0 - t.strength.clamp(0.0, 1.0));
        let (s, k) = t.azimuth_rad.sin_cos();
        let (x, y) = (m + s * r, m - k * r);
        let col = match t.level {
            ThreatLevel::Search => GREEN,
            ThreatLevel::Track => AMBER,
            ThreatLevel::Launch => RED,
        };
        // A hat marks an airborne radar.
        c.line(x - 5.0, y + 4.0, x, y - 5.0, 1.8, col);
        c.line(x, y - 5.0, x + 5.0, y + 4.0, 1.8, col);
        if t.level != ThreatLevel::Search {
            let d = 9.5;
            for (p, q) in [
                ((0.0, -d), (d, 0.0)),
                ((d, 0.0), (0.0, d)),
                ((0.0, d), (-d, 0.0)),
                ((-d, 0.0), (0.0, -d)),
            ] {
                c.line(x + p.0, y + p.1, x + q.0, y + q.1, 1.6, col);
            }
        }
        if t.level == ThreatLevel::Launch {
            c.circle(x, y, 13.0, 2.0, col);
        }
    }
}

/// Data entry display: five short lines of flight data.
fn ded_page(c: &mut Canvas, h: &HudState, a: &AvionicsState) {
    if let Some(page) = &a.page {
        for (i, l) in page.lines().enumerate() {
            c.text(10.0, 22.0 + 20.0 * i as f32, 11.5, GREEN, l);
        }
        return;
    }
    let s = &a.stores;
    let lines = [
        format!(
            "HDG {:03.0}      MACH {:4.2}",
            h.heading_deg.rem_euclid(360.0).floor(),
            h.mach
        ),
        format!("ALT {:5.0} FT", h.altitude_m * FT_PER_M),
        format!(
            "AGL {:5.0} FT  VS {:+6.0}",
            h.agl_m * FT_PER_M,
            h.climb_mps * FT_PER_M * 60.0
        ),
        format!("FUEL {:5.0} LB", h.fuel_kg * LB_PER_KG),
        match &a.test {
            Some(t) => format!(
                "CANARD {:+03.0}  NOZZLE {:+03.0}",
                whole(0.5 * (t.canards_deg[0] + t.canards_deg[1])),
                whole(0.5 * (t.nozzles_deg[0][0] + t.nozzles_deg[1][0])),
            ),
            None => format!(
                "CH {:02}  FL {:02}  GUN {:3}",
                s.chaff, s.flares, s.gun_rounds
            ),
        },
    ];
    for (i, l) in lines.iter().enumerate() {
        c.text(10.0, 22.0 + 20.0 * i as f32, 11.5, GREEN, l);
    }
}

/// What each cell of the lamp sheet shows. Nearly all of them stay the same
/// for minutes, so only those that change are drawn again.
#[derive(Debug, Default)]
struct LampSheet {
    cells: Vec<Option<(bool, Rgb, String)>>,
}

impl LampSheet {
    /// Notes what `cell` shall show. False if it does already.
    fn changes(&mut self, cell: u32, on: bool, rgb: Rgb, text: &str) -> bool {
        let i = cell as usize;
        if i >= self.cells.len() {
            self.cells.resize(i + 1, None);
        }
        let same = |(o, c, t): &(bool, Rgb, String)| (*o, *c, t.as_str()) == (on, rgb, text);
        let changes = !self.cells[i].as_ref().is_some_and(same);
        if changes {
            self.cells[i] = Some((on, rgb, text.to_owned()));
        }
        changes
    }
}

/// One warning lamp: colour when lit, engraved legend when dark.
fn draw_lamp(c: &mut Canvas, cell: u32, on: bool, col: Rgb, text: &str) {
    let (x, y) = cell_origin(cell);
    let (w, h) = (LAMP_W as f32, LAMP_H as f32);
    let (back, ink) = if on {
        (col.map(|v| (f32::from(v) * 0.95) as u8), [22, 14, 8])
    } else {
        ([13, 14, 14], [66, 70, 68])
    };
    // A dark rim keeps a lit lamp from bleeding into its neighbours' mips.
    c.fill(x, y, w, h, [8, 8, 8]);
    c.fill(x + 3.0, y + 3.0, w - 6.0, h - 6.0, back);
    let n = text.split('\n').count() as f32;
    let widest = text.split('\n').map(stroke_font::width).fold(1.0, f32::max);
    let cap = ((w - 8.0) / widest * stroke_font::CAP_HEIGHT)
        .min((h - 6.0) / n - 2.0)
        .min(11.0);
    for (i, l) in text.split('\n').enumerate() {
        let mid = y + h * (i as f32 + 0.5) / n;
        c.text_mid(x + w * 0.5, mid, cap, ink, l);
    }
}

fn cell_origin(cell: u32) -> (f32, f32) {
    (
        (cell % LAMP_COLS * LAMP_W) as f32,
        (cell / LAMP_COLS * LAMP_H) as f32,
    )
}

/// White digits on black, filling `span` cells.
fn draw_digits(c: &mut Canvas, cell: u32, span: u32, text: &str) {
    let (x, y) = cell_origin(cell);
    let w = (LAMP_W * span) as f32;
    c.fill(x, y, w, LAMP_H as f32, [6, 7, 7]);
    let cap = ((w - 8.0) / stroke_font::width(text) * stroke_font::CAP_HEIGHT).min(20.0);
    c.text_mid(x + w * 0.5, y + 16.0, cap, WHITE, text);
}

/// Lamps lit by a condition the aircraft state implies.
#[derive(Debug, PartialEq, Eq, Clone, Copy)]
struct Derived {
    /// Low, slow and sinking with the wheels up.
    landing_config: bool,
    /// Angle of attack above, on and below approach speed.
    aoa: [bool; 3],
    launch: bool,
}

/// Slow, low and sinking with the wheels up, which lights the landing warning
/// and sounds the horn of a jet in the air.
pub fn wheels_missing(gear_deploy: f32, cas_kt: f32, altitude_m: f32, climb_mps: f32) -> bool {
    gear_deploy < 0.5
        && cas_kt < 190.0
        && altitude_m * FT_PER_M < 10_000.0
        && climb_mps * FT_PER_M * 60.0 < -250.0
}

fn derive(h: &HudState, a: &AvionicsState) -> Derived {
    let deg = h.alpha_rad.to_degrees();
    let airborne = h.agl_m > 4.0;
    let approach = airborne && h.gear_deploy > 0.5;
    Derived {
        landing_config: airborne
            && wheels_missing(h.gear_deploy, h.cas_kt, h.altitude_m, h.climb_mps),
        aoa: [
            approach && deg > 14.0,
            approach && (11.0..=15.0).contains(&deg),
            approach && deg < 11.5,
        ],
        launch: a
            .threats
            .iter()
            .flatten()
            .any(|t| t.level == ThreatLevel::Launch),
    }
}

/// Draws the cells that changed; false if none did.
fn lamp_sheet(c: &mut Canvas, sheet: &mut LampSheet, h: &HudState, a: &AvionicsState) -> bool {
    if sheet.cells.is_empty() {
        c.clear(SCREEN);
    }
    let mut changed = false;
    let live = a.power.lamps;
    let lit = |on: bool| live && (on || a.lamp_test);
    let mut lamp = |c: &mut Canvas, cell, on, rgb, text: &str| {
        let on = lit(on);
        if sheet.changes(cell, on, rgb, text) {
            changed = true;
            draw_lamp(c, cell, on, rgb, text);
        }
    };
    let l = &a.lamps;
    let d = derive(h, a);
    let down = h.gear_deploy > 0.99;
    let threat = a.threats.iter().flatten().next().is_some();
    lamp(c, 0, l.master_caution, AMBER, "MASTER\nCAUTION");
    let burns = a.engine_label("ENG\nFIRE", |e| e.on_fire);
    let failed = a.engine_label("ENGINE", |e| e.failed);
    let fault = a.engine_label("ENGINE\nFAULT", |e| e.failed);
    lamp(c, 1, l.engine_fire || a.systems.fire_test, RED, &burns);
    lamp(c, 2, l.engine_fail, RED, &failed);
    lamp(
        c,
        3,
        a.engines().any(|e| !e.running) || a.systems.lowest_pressure() < 0.5,
        RED,
        "HYD/OIL\nPRESS",
    );
    lamp(c, 4, l.flcs_fault, RED, "FLCS");
    lamp(c, 6, d.landing_config, RED, "TO/LDG\nCONFIG");
    lamp(c, 8, false, RED, "FLOW");
    lamp(c, 12, a.systems.refuel_door >= 1.0, CYAN, "RDY");
    lamp(c, 13, down && h.agl_m < 4.0, GREEN, "AR\nNWS");
    lamp(c, 14, false, AMBER, "DISC");
    for cell in 16..19 {
        lamp(c, cell, down, GREEN, "");
    }
    let caution = [
        ("FLCS\nFAULT", l.flcs_fault),
        (fault.as_str(), l.engine_fail),
        ("AVIONICS\nFAULT", false),
        ("SEAT NOT\nARMED", false),
        ("ELEC\nSYS", !a.power.all || a.systems.emergency),
        (
            "SEC",
            a.engines().any(|e| e.hung) || a.systems.engine_backup,
        ),
        ("EQUIP\nHOT", a.systems.too_hot),
        ("NWS\nFAIL", false),
        ("PROBE\nHEAT", a.systems.probes_cold),
        ("FUEL/OIL\nHOT", false),
        ("RADAR\nALT", a.systems.radar_altimeter_off),
        ("ANTI\nSKID", a.systems.anti_skid_off),
        ("CADC", false),
        ("INLET\nICING", a.systems.engine_ice),
        ("IFF", false),
        ("HOOK", a.systems.hook_down),
        ("STORES\nCONFIG", a.systems.wrong_category),
        ("OVER\nHEAT", l.engine_fire),
        (
            "OBOGS",
            matches!(
                a.systems.oxygen,
                OxygenReadout::Emergency | OxygenReadout::Failed
            ),
        ),
        (
            "CABIN\nPRESS",
            a.systems.canopy_open > 0.01 || a.systems.cabin_altitude_m > THIN_CABIN_M,
        ),
        ("FWD FUEL\nLOW", l.fuel_low),
        ("BUC", a.systems.engine_backup),
        ("AFT FUEL\nLOW", l.fuel_low),
        ("STALL", l.stall),
    ];
    for (i, (text, on)) in caution.into_iter().enumerate() {
        lamp(c, 24 + i as u32, on, AMBER, text);
    }
    lamp(c, 56, d.launch, RED, "MISSILE\nLAUNCH");
    lamp(c, 57, threat, GREEN, "ACTIVITY");
    lamp(c, 58, false, GREEN, "PRIORITY\nMODE");
    lamp(c, 59, a.power.threats, GREEN, "SYSTEM\nPOWER");
    lamp(c, 60, a.stores.master_arm, AMBER, "ARMED");
    lamp(c, 61, false, GREEN, "STBY\nACTIVE");
    // Approach indexer symbols: too slow, on speed, too fast.
    for (i, col) in [RED, GREEN, AMBER].into_iter().enumerate() {
        let cell = 9 + i as u32;
        let on = lit(d.aoa[i] && !a.systems.indexer_dark);
        let col = col.map(|v| (f32::from(v) * a.brightness.indexer) as u8);
        if !sheet.changes(cell, on, col, "") {
            continue;
        }
        changed = true;
        let (x, y) = cell_origin(cell);
        c.fill(x, y, 64.0, 32.0, [8, 8, 8]);
        let ink = if on { col } else { [40, 42, 41] };
        let (m, n) = (x + 32.0, y + 16.0);
        match i {
            1 => c.ellipse(m, n, 15.0, 10.0, 3.4, ink),
            _ => {
                let s = if i == 0 { 1.0 } else { -1.0 };
                c.line(m - 16.0, n - 7.0 * s, m, n + 7.0 * s, 3.4, ink);
                c.line(m, n + 7.0 * s, m + 16.0, n - 7.0 * s, 3.4, ink);
            }
        }
    }
    let mut digits = |cell, span, text: &str| {
        let text = if live { text } else { "" };
        if sheet.changes(cell, live, WHITE, text) {
            changed = true;
            draw_digits(c, cell, span, text);
        }
    };
    digits(
        48,
        2,
        &format!("{:05.0}", (h.altitude_m * FT_PER_M).max(0.0)),
    );
    digits(50, 1, &format!("{:4.2}", h.mach));
    let pph = flow_pph(a);
    digits(51, 1, &format!("{:05.0}", (pph / 100.0).round() * 100.0));
    digits(52, 1, &format!("{:04.0}", h.fuel_kg * LB_PER_KG));
    digits(53, 1, &format!("{:02}", a.stores.chaff));
    digits(54, 1, &format!("{:02}", a.stores.flares));
    changed
}

/// RGBA8 raster with anti-aliased strokes. Origin is the top-left corner.
#[derive(Debug)]
struct Canvas {
    buf: Vec<u8>,
    w: u32,
    h: u32,
    /// The jet has test gear instead of radar and weapons.
    test_jet: bool,
}

impl Canvas {
    fn new(w: u32, h: u32) -> Self {
        Self {
            buf: vec![255; (w * h * 4) as usize],
            w,
            h,
            test_jet: false,
        }
    }

    fn clear(&mut self, rgb: Rgb) {
        for p in self.buf.as_chunks_mut::<4>().0 {
            *p = [rgb[0], rgb[1], rgb[2], 255];
        }
    }

    fn blend(&mut self, x: i32, y: i32, rgb: Rgb, cover: f32) {
        if cover <= 0.0 || x < 0 || y < 0 || x >= self.w as i32 || y >= self.h as i32 {
            return;
        }
        let i = ((y as u32 * self.w + x as u32) * 4) as usize;
        let k = cover.min(1.0);
        for (d, s) in self.buf[i..i + 3].iter_mut().zip(rgb) {
            *d = (f32::from(*d) + (f32::from(s) - f32::from(*d)) * k).round() as u8;
        }
    }

    /// Solid stroke with round ends, `width` pixels wide.
    fn line(&mut self, x0: f32, y0: f32, x1: f32, y1: f32, width: f32, rgb: Rgb) {
        let r = width * 0.5 + 1.0;
        let (dx, dy) = (x1 - x0, y1 - y0);
        let len2 = (dx * dx + dy * dy).max(1e-6);
        let reach = width * 0.5 + 0.5;
        // A little more, so that rounding cannot lose a pixel.
        let beyond2 = reach * reach * 1.001;
        let span = |a: f32, b: f32, size: u32| {
            let from = (a.min(b) - r).floor() as i32;
            from.max(0)..((a.max(b) + r).ceil() as i32 + 1).min(size as i32)
        };
        for y in span(y0, y1, self.h) {
            for x in span(x0, x1, self.w) {
                let (px, py) = (x as f32 + 0.5 - x0, y as f32 + 0.5 - y0);
                let t = ((px * dx + py * dy) / len2).clamp(0.0, 1.0);
                let (ex, ey) = (px - t * dx, py - t * dy);
                // Most of the box around a slanted stroke is out of its
                // reach, and `hypot` is slow.
                if ex * ex + ey * ey <= beyond2 {
                    self.blend(x, y, rgb, reach - ex.hypot(ey));
                }
            }
        }
    }

    fn fill(&mut self, x: f32, y: f32, w: f32, h: f32, rgb: Rgb) {
        for py in y.round() as i32..(y + h).round() as i32 {
            for px in x.round() as i32..(x + w).round() as i32 {
                self.blend(px, py, rgb, 1.0);
            }
        }
    }

    fn rect(&mut self, x: f32, y: f32, w: f32, h: f32, rgb: Rgb) {
        let (r, b) = (x + w, y + h);
        for (x0, y0, x1, y1) in [(x, y, r, y), (r, y, r, b), (r, b, x, b), (x, b, x, y)] {
            self.line(x0, y0, x1, y1, 1.3, rgb);
        }
    }

    fn circle(&mut self, cx: f32, cy: f32, r: f32, width: f32, rgb: Rgb) {
        self.ellipse(cx, cy, r, r, width, rgb);
    }

    fn ellipse(&mut self, cx: f32, cy: f32, rx: f32, ry: f32, width: f32, rgb: Rgb) {
        let n = (rx.max(ry) * 0.8).max(12.0) as u32;
        let at = |i: u32| {
            let (s, k) = (i as f32 / n as f32 * 2.0 * PI + FRAC_PI_2).sin_cos();
            (cx + rx * k, cy + ry * s)
        };
        for i in 0..n {
            let (p, q) = (at(i), at(i + 1));
            self.line(p.0, p.1, q.0, q.1, width, rgb);
        }
    }

    /// Text with its baseline at `y` and capitals `cap` pixels high.
    fn text(&mut self, x: f32, y: f32, cap: f32, rgb: Rgb, s: &str) {
        let k = cap / stroke_font::CAP_HEIGHT;
        let width = (cap * 0.14).max(1.1);
        stroke_font::for_each_segment(s, |x0, y0, x1, y1| {
            self.line(x + x0 * k, y - y0 * k, x + x1 * k, y - y1 * k, width, rgb);
        });
    }

    /// Text centred on `(x, y)`.
    fn text_mid(&mut self, x: f32, y: f32, cap: f32, rgb: Rgb, s: &str) {
        let k = cap / stroke_font::CAP_HEIGHT;
        self.text(
            x - stroke_font::width(s) * k * 0.5,
            y + cap * 0.5,
            cap,
            rgb,
            s,
        );
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::avionics::{PanelPower, RadarContact, RwrThreat, StoresReadout};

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

    fn painted(surface: usize, h: &HudState, a: &AvionicsState) -> Canvas {
        let mut c = Canvas::new(SIZES[surface].0, SIZES[surface].1);
        paint(surface, &mut c, &mut LampSheet::default(), h, a);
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
    fn each_button_of_the_page_row_has_its_page() {
        let mut a = AvionicsState::default();
        let mut seen: Vec<Vec<u8>> = Vec::new();
        for page in PAGE_BUTTONS.iter().filter_map(|b| b.1) {
            a.pages = [page; 2];
            let left = painted(0, &blank_hud(), &a);
            assert!(left.buf == painted(1, &blank_hud(), &a).buf);
            assert!(!seen.contains(&left.buf), "{page:?}");
            seen.push(left.buf);
        }
        assert_eq!(seen.len(), 4);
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
            pages: [DisplayPage::Radar, DisplayPage::Stores],
            ..AvionicsState::default()
        };
        let empty = painted(1, &h, &a);
        a.stores = StoresReadout {
            selected: SelectedWeapon::Aim9,
            aim9_count: 2,
            aim9_carried: 2,
            ..StoresReadout::default()
        };
        let stores = painted(1, &h, &a);
        assert_ne!(empty.buf, stores.buf);
        assert_eq!(px(&stores, 52, 120), WHITE, "left wingtip missile");
        assert_ne!(px(&stores, 72, 120), WHITE, "empty station");
    }

    #[test]
    fn a_test_jet_shows_its_nozzles_where_others_show_weapons() {
        let h = blank_hud();
        let mut a = AvionicsState {
            pages: [DisplayPage::Radar, DisplayPage::Stores],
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
        assert!(paint(LAMPS, &mut kept, &mut sheet, &h, &a));
        assert!(!paint(LAMPS, &mut kept, &mut sheet, &h, &a));
        for i in 0..40 {
            h.mach = 0.3 * i as f32;
            h.altitude_m = 317.0 * i as f32;
            h.agl_m = 30.0 * (i % 5) as f32;
            h.gear_deploy = (i % 3) as f32 * 0.5;
            h.alpha_rad = 0.02 * i as f32;
            a.engine.running = i % 4 != 0;
            a.lamps.master_caution = i % 2 == 0;
            a.stores.flares = 60 - i;
            assert!(paint(LAMPS, &mut kept, &mut sheet, &h, &a));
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
