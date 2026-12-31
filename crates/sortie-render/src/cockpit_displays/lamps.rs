//! Warning lamps and digit windows, all in one sheet.

use super::canvas::Canvas;
use super::pages::flow_pph;
use super::{AMBER, CYAN, GREEN, LAMP_COLS, LAMP_H, LAMP_W, RED, Rgb, SCREEN, THIN_CABIN_M, WHITE};
use crate::avionics::{AvionicsState, OxygenReadout, ThreatLevel};
use crate::cockpit_dials::{FT_PER_M, LB_PER_KG};
use crate::hud::HudState;
use crate::stroke_font;

/// What each cell of the lamp sheet shows. Nearly all of them stay the same
/// for minutes, so only those that change are drawn again.
#[derive(Debug, Default)]
pub(super) struct LampSheet {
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

pub(super) fn cell_origin(cell: u32) -> (f32, f32) {
    (
        (cell % LAMP_COLS * LAMP_W) as f32,
        (cell / LAMP_COLS * LAMP_H) as f32,
    )
}

/// White digits on black, filling `span` cells.
fn draw_digits(c: &mut Canvas, cell: u32, span: u32, ink: Rgb, text: &str) {
    let (x, y) = cell_origin(cell);
    let w = (LAMP_W * span) as f32;
    c.fill(x, y, w, LAMP_H as f32, [6, 7, 7]);
    let cap = ((w - 8.0) / stroke_font::width(text) * stroke_font::CAP_HEIGHT).min(20.0);
    c.text_mid(x + w * 0.5, y + 16.0, cap, ink, text);
}

/// Lamps lit by a condition the aircraft state implies.
#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub(super) struct Derived {
    /// Low, slow and sinking with the wheels up.
    pub landing_config: bool,
    /// Angle of attack above, on and below approach speed.
    aoa: [bool; 3],
    pub launch: bool,
}

/// Slow, low and sinking with the wheels up, which lights the landing warning
/// and sounds the horn of a jet in the air.
pub fn wheels_missing(gear_deploy: f32, cas_kt: f32, altitude_m: f32, climb_mps: f32) -> bool {
    gear_deploy < 0.5
        && cas_kt < 190.0
        && altitude_m * FT_PER_M < 10_000.0
        && climb_mps * FT_PER_M * 60.0 < -250.0
}

pub(super) fn derive(h: &HudState, a: &AvionicsState) -> Derived {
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
pub(super) fn lamp_sheet(
    c: &mut Canvas,
    sheet: &mut LampSheet,
    h: &HudState,
    a: &AvionicsState,
) -> bool {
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
        l.oil || a.engines().any(|e| !e.running) || a.systems.lowest_pressure() < 0.5,
        RED,
        "HYD/OIL\nPRESS",
    );
    lamp(c, 4, l.flcs_fault, RED, "FLCS");
    lamp(c, 6, d.landing_config || l.landing, RED, "TO/LDG\nCONFIG");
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
        ("AVIONICS\nFAULT", l.avionics),
        ("SEAT NOT\nARMED", false),
        (
            "ELEC\nSYS",
            l.electrics || !a.power.all || a.systems.emergency,
        ),
        (
            "SEC",
            a.engines().any(|e| e.hung) || a.systems.engine_backup,
        ),
        ("EQUIP\nHOT", a.systems.too_hot),
        ("NWS\nFAIL", false),
        ("PROBE\nHEAT", a.systems.probes_cold),
        ("FUEL/OIL\nHOT", false),
        ("RADAR\nALT", a.systems.radar_altimeter_off),
        ("ANTI\nSKID", l.brakes || a.systems.anti_skid_off),
        ("CADC", l.computer),
        ("INLET\nICING", a.systems.engine_ice),
        ("IFF", l.radios),
        ("HOOK", a.systems.hook_down),
        ("STORES\nCONFIG", l.hooks || a.systems.wrong_category),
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
            l.cabin || a.systems.canopy_open > 0.01 || a.systems.cabin_altitude_m > THIN_CABIN_M,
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
    let mut digits = |cell, span, ink: f32, text: &str| {
        let text = if live { text } else { "" };
        let ink = WHITE.map(|v| (f32::from(v) * ink) as u8);
        if sheet.changes(cell, live, ink, text) {
            changed = true;
            draw_digits(c, cell, span, ink, text);
        }
    };
    digits(
        48,
        2,
        1.0,
        &format!("{:05.0}", (h.altitude_m * FT_PER_M).max(0.0)),
    );
    digits(50, 1, 1.0, &format!("{:4.2}", h.mach));
    let pph = flow_pph(a);
    digits(
        51,
        1,
        a.brightness.fuel_flow,
        &format!("{:05.0}", (pph / 100.0).round() * 100.0),
    );
    digits(52, 1, 1.0, &format!("{:04.0}", h.fuel_kg * LB_PER_KG));
    digits(53, 1, 1.0, &format!("{:02}", a.stores.chaff));
    digits(54, 1, 1.0, &format!("{:02}", a.stores.flares));
    changed
}
