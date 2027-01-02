//! The pages that every screen has had from the start: radar, weapons, engine,
//! systems, threats and flight data.

use std::f32::consts::PI;

use super::canvas::Canvas;
use super::{AMBER, CYAN, DIM, GREEN, KT_PER_MPS, M_PER_NM, RED, Rgb, SCREEN, THIN_CABIN_M, WHITE};
use sortie_core::stores::StoreKind;

use crate::avionics::{
    AvionicsState, OxygenReadout, SelectedWeapon, StoresReadout, TestReadout, ThreatLevel,
};
use crate::cockpit_dials::{FT_PER_M, LB_PER_KG};
use crate::hud::HudState;

/// Electrical power, hydraulics, starter, brakes and doors.
pub(super) fn systems_page(c: &mut Canvas, a: &AvionicsState) {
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
pub(super) fn radar_scale_nm(a: &AvionicsState) -> f32 {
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
pub(super) fn no_radar_page(c: &mut Canvas) {
    c.text_mid(128.0, 120.0, 13.0, GREEN, "NO RADAR");
    c.text_mid(128.0, 144.0, 10.0, DIM, "TEST AIRCRAFT");
}

/// Whole degrees for a screen, where a small negative angle reads 0 and not -0.
pub(super) fn whole(deg: f32) -> f32 {
    deg.round() + 0.0
}

/// Canards and nozzles as they stand, seen from behind.
pub(super) fn test_page(c: &mut Canvas, t: &TestReadout) {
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
pub(super) fn radar_page(c: &mut Canvas, h: &HudState, a: &AvionicsState, range_nm: Option<f32>) {
    const X0: f32 = 34.0;
    const X1: f32 = 222.0;
    const Y0: f32 = 222.0;
    const Y1: f32 = 38.0;
    let mid = 0.5 * (X0 + X1);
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
    let scale = range_nm.unwrap_or_else(|| radar_scale_nm(a));
    c.text(4.0, 62.0, 11.0, GREEN, &format!("{scale:.0}"));

    let r = &a.radar;
    c.text(
        4.0,
        80.0,
        9.0,
        if r.works { GREEN } else { AMBER },
        r.state.as_str(),
    );
    c.text(4.0, 96.0, 9.0, GREEN, &format!("{:+.0}", r.tilt_deg));
    let at = |az_rad: f32| mid + (az_rad.to_degrees() / 60.0).clamp(-1.0, 1.0) * 0.5 * (X1 - X0);
    if r.works && r.half_width_rad.to_degrees() < 59.0 {
        for side in [-1.0, 1.0] {
            let x = at(side * r.half_width_rad);
            c.line(x, Y1, x, Y0, 1.0, DIM);
        }
    }
    if let Some(beam) = r.beam.filter(|_| r.works) {
        let x = at(beam * r.half_width_rad);
        c.line(x - 4.0, Y0 + 6.0, x, Y0, 1.6, CYAN);
        c.line(x, Y0, x + 4.0, Y0 + 6.0, 1.6, CYAN);
    }

    let mut any = false;
    for t in a.contacts.iter().flatten() {
        any = true;
        if t.jammed {
            // Only the direction is known.
            let x = at(t.azimuth_rad);
            for i in 0..12 {
                let y = Y1 + 15.0 * i as f32;
                c.line(x, y, x, y + 8.0, 2.0, if t.locked { AMBER } else { WHITE });
            }
            c.text_mid(x, Y1 + 4.0, 9.0, AMBER, "JAM");
            continue;
        }
        let x = mid + (t.azimuth_rad.to_degrees() / 60.0).clamp(-1.0, 1.0) * 0.5 * (X1 - X0);
        let y = Y0 + (Y1 - Y0) * (t.range_m / M_PER_NM / scale).clamp(0.0, 1.0);
        let col = if t.friendly { GREEN } else { WHITE };
        if t.friendly {
            c.circle(x, y, 6.0, 2.0, col);
        } else if t.linked {
            c.rect(x - 5.0, y - 5.0, 10.0, 10.0, CYAN);
        } else if t.remembered {
            c.rect(x - 4.0, y - 4.0, 8.0, 8.0, DIM);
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
pub(super) fn stores_page(c: &mut Canvas, a: &AvionicsState) {
    let s = &a.stores;
    let bomb = s.selected == SelectedWeapon::Bomb;
    c.text(30.0, 45.0, 9.0, GREEN, if bomb { "A-G" } else { "A-A" });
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
    let aim9 = s.selected == SelectedWeapon::Aim9;
    let aim120 = s.selected == SelectedWeapon::Aim120;
    stations(c, s, (aim9, aim120, bomb));
    let row = |c: &mut Canvas, y: f32, on: bool, text: &str| {
        c.text(24.0, y, 12.0, if on { WHITE } else { GREEN }, text);
        if on {
            c.rect(18.0, y - 15.0, 112.0, 20.0, WHITE);
        }
    };
    row(
        c,
        176.0,
        aim9,
        &format!("{} {}", s.aim9_count, s.missiles.infrared()),
    );
    row(
        c,
        202.0,
        s.selected == SelectedWeapon::Gun,
        &format!("GUN {}", s.gun_rounds),
    );
    if bomb || s.bombs > 0 {
        row(c, 228.0, bomb, &format!("{} MK82", s.bombs));
    }
    if s.aim120_carried > 0 {
        let text = format!("{} {}", s.aim120_count, s.missiles.radar());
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
    if bomb {
        for (i, line) in s.bomb_lines.iter().enumerate() {
            c.text(30.0, 58.0 + 13.0 * i as f32, 9.0, GREEN, line.as_str());
        }
    }
    let mut y = 58.0;
    let mut say = |c: &mut Canvas, text: &str| {
        c.text(158.0, y, 9.0, AMBER, text);
        y += 13.0;
    };
    let percent = |share: f32| format!("{:.0}", (100.0 * share).floor());
    if s.cooled < 1.0 && s.aim9_count > 0 {
        say(c, &format!("COOL {}", percent(s.cooled)));
    }
    if s.warmed < 1.0 && s.aim120_count > 0 {
        say(c, &format!("WARM {}", percent(s.warmed)));
    }
    if s.doors_shut {
        say(c, "DOORS");
    }
    if s.stations.iter().flatten().any(|m| m.loaded && m.hung) {
        say(c, "HUNG");
    }
    if !s.jettison.as_str().is_empty() {
        say(c, &format!("J {}", s.jettison.as_str().to_uppercase()));
    }
    let ready = s.powered;
    let (text, col) = match (s.master_arm, (aim9 || aim120) && s.seeker_lock) {
        _ if !ready => ("NO POWER", AMBER),
        (true, true) => ("LOCK", RED),
        (true, false) => ("ARM", AMBER),
        (false, _) => ("SAFE", GREEN),
    };
    c.text_mid(128.0, 34.0, 13.0, col, text);
}

/// Marks every store under its place on the wing: thick while it is there, a
/// thin line once it has left, white if it is selected, amber if its hook hangs
/// and in a box if a jettison takes it.
fn stations(c: &mut Canvas, s: &StoresReadout, (aim9, aim120, bomb): (bool, bool, bool)) {
    let marks = || s.stations.iter().flatten();
    let wide = marks().fold(1.0f32, |w, m| w.max(m.lateral_m.abs()));
    let mut taken: Vec<f32> = Vec::new();
    for m in marks() {
        let mut x = 128.0 + 76.0 * m.lateral_m / wide;
        // Two on one pylon stand side by side.
        while taken.iter().any(|t| (t - x).abs() < 7.0) {
            x += if x < 128.0 { -8.0 } else { 8.0 };
        }
        taken.push(x);
        let selected = match m.kind {
            StoreKind::Aim9m => aim9,
            StoreKind::Aim120c => aim120,
            StoreKind::Mk82 => bomb,
            _ => false,
        };
        let col = match (m.loaded, m.hung, selected) {
            (false, ..) => DIM,
            (_, true, _) => AMBER,
            (_, _, true) => WHITE,
            _ => GREEN,
        };
        let (top, end) = (106.0, 132.0);
        if !m.loaded {
            c.line(x, top, x, end, 1.2, col);
        } else if m.kind.is_tank() {
            c.line(x, top, x, end, 7.0, col);
        } else if m.kind == StoreKind::Mk82 {
            c.line(x, top + 6.0, x, end, 5.0, col);
        } else {
            c.line(x, top, x, end, 2.6, col);
            c.line(x - 3.0, end, x + 3.0, end, 2.0, col);
            c.line(x - 2.5, top + 6.0, x + 2.5, top + 6.0, 2.0, col);
        }
        if m.loaded && m.chosen {
            c.rect(x - 5.0, top - 4.0, 10.0, end - top + 8.0, AMBER);
        }
    }
}

/// Engine and aircraft state, shown while no weapon is selected.
pub(super) fn engine_page(c: &mut Canvas, h: &HudState, a: &AvionicsState) {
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
pub(super) fn flow_pph(a: &AvionicsState) -> f32 {
    let kg_s: f32 = a.engines().map(|e| e.fuel_flow_kg_s).sum();
    kg_s * LB_PER_KG * 3600.0
}

/// Radar warning receiver: stronger emitters sit nearer the centre.
pub(super) fn rwr_page(c: &mut Canvas, a: &AvionicsState) {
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
    let mut before: Vec<(f32, f32)> = Vec::new();
    for t in a.threats.iter().flatten() {
        let mut r = 12.0 + 40.0 * (1.0 - t.strength.clamp(0.0, 1.0));
        let (s, k) = t.azimuth_rad.sin_cos();
        // Outwards until nothing covers it any more.
        let free = |r: f32| (before.iter()).all(|b| (b.0 - s * r).hypot(b.1 + k * r) > 15.0);
        while a.defence.apart && r < 52.0 && !free(r) {
            r += 3.0;
        }
        before.push((s * r, -k * r));
        let (x, y) = (m + s * r, m - k * r);
        let col = match t.level {
            ThreatLevel::Search => GREEN,
            ThreatLevel::Track => AMBER,
            ThreatLevel::Launch => RED,
        };
        // A hat marks an airborne radar.
        c.line(x - 5.0, y + 4.0, x, y - 5.0, 1.8, col);
        c.line(x, y - 5.0, x + 5.0, y + 4.0, 1.8, col);
        c.text_mid(x, y + 1.5, 7.0, col, t.symbol.as_str());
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
pub(super) fn ded_page(c: &mut Canvas, h: &HudState, a: &AvionicsState) {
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
