//! What the pages of the cockpit's screens tell, and how the HUD looks as its
//! switches stand.

use sortie_assets::displays::PAD;
use sortie_render::avionics::{
    AvionicsState, DisplayPage, EntryReadout, GROUND_CELLS, GROUND_STEP_M, GroundReadout, LIST,
    PageText, PointReadout, SituationReadout, SurfaceReadout, TankReadout, TextBlock, TextLine,
};
use sortie_render::hud::HudLook;
use sortie_sim::systems::spec::Device;
use sortie_sim::systems::{Source, Switch};
use sortie_terrain::Terrain;

use super::FlightSession;
use crate::cockpit::{Look, Task};

/// Half the width of the ground that is looked at for the map, m. The widest
/// range of the map shows less than all of it.
const GROUND_HALF_M: f64 = 160_000.0;
/// It follows the range in steps, so that near ground keeps its shape.
const GROUND_STEPS: [f64; 4] = [14_000.0, 28_000.0, 56_000.0, GROUND_HALF_M];
/// Rows of it that are looked up in one frame.
const ROWS_A_FRAME: usize = 4;
/// Lowest height at which the radar altimeter takes over by itself, m.
const AUTO_RADAR_M: f64 = 457.0;

/// The ground round the jet for the map, looked up a little in every frame.
#[derive(Debug, Clone)]
pub struct Ground {
    shown: Option<Square>,
    next: Square,
    row: usize,
}

#[derive(Debug, Clone, Copy)]
struct Square {
    cells: [[u8; GROUND_CELLS]; GROUND_CELLS],
    middle_m: [f64; 2],
    half_m: f64,
}

impl Default for Ground {
    fn default() -> Self {
        Self {
            shown: None,
            next: Square {
                cells: [[0; GROUND_CELLS]; GROUND_CELLS],
                middle_m: [0.0; 2],
                half_m: GROUND_STEPS[2],
            },
            row: 0,
        }
    }
}

impl Ground {
    /// Looks some rows up. `at_m` is the jet, metres north and east, and
    /// `range_m` what the map shows ahead of it.
    fn step(&mut self, at_m: [f64; 2], range_m: f64, height_m: impl Fn(f64, f64) -> f64) {
        if self.row == 0 {
            self.next.middle_m = at_m;
            // The corners of the page are farther away than its edges.
            let reach = 1.45 * range_m;
            let half = GROUND_STEPS.into_iter().find(|h| *h >= reach);
            self.next.half_m = half.unwrap_or(GROUND_HALF_M);
        }
        let s = &mut self.next;
        let place = |i: usize| ((i as f64 + 0.5) / GROUND_CELLS as f64 * 2.0 - 1.0) * s.half_m;
        for row in self.row..self.row + ROWS_A_FRAME {
            for column in 0..GROUND_CELLS {
                let [n, e] = [s.middle_m[0] + place(row), s.middle_m[1] + place(column)];
                let steps = height_m(n, e) / f64::from(GROUND_STEP_M);
                s.cells[row][column] = steps.ceil().clamp(0.0, 255.0) as u8;
            }
        }
        self.row += ROWS_A_FRAME;
        if self.row >= GROUND_CELLS {
            self.row = 0;
            self.shown = Some(self.next);
        }
    }

    fn readout(&self, at_m: [f64; 2]) -> Option<GroundReadout> {
        self.shown.map(|s| GroundReadout {
            cells: s.cells,
            half_m: s.half_m as f32,
            off_m: [0, 1].map(|i| (at_m[i] - s.middle_m[i]) as f32),
        })
    }
}

impl FlightSession {
    /// Looks at the ground while a screen shows the map.
    pub(super) fn step_ground(&mut self, terrain: &Terrain) {
        let (weapon, armed) = (self.hud_mode, self.armed());
        let radar = &self.world.player().radar;
        let maps = |v: &sortie_render::avionics::ScreenView| {
            v.page == DisplayPage::Map || (radar.sees_ground() && v.page == DisplayPage::Radar)
        };
        let shown = self.cockpit.shows(DisplayPage::Map, weapon, armed)
            || radar.sees_ground() && self.cockpit.shows(DisplayPage::Radar, weapon, armed);
        if !shown {
            self.ground = Ground::default();
            return;
        }
        let views = self.cockpit.views(weapon, armed);
        let ranges = views.iter().filter(|v| maps(v));
        let range_nm = ranges.filter_map(|v| v.range_nm).fold(20.0, f32::max);
        let at = self.world.player().state.pos_ned_m;
        let water = terrain.desc.sea_level_m.unwrap_or(0.0);
        self.ground
            .step([at.x, at.y], f64::from(range_nm) * 1852.0, |n, e| {
                terrain.height_at(e, -n) - water
            });
    }

    /// Fills in the pages that say more than gauges do.
    pub(super) fn fill_pages(&self, a: &mut AvionicsState) {
        let jet = &self.world.player().state;
        let at = [jet.pos_ned_m.x, jet.pos_ned_m.y];
        a.ground = self.ground.readout(at);
        a.situation = self.situation(at);
        let s = jet.fbw.surfaces;
        let anim = jet.animation_state(&self.world.airframe.spec);
        let panel = &self.inputs.panel;
        let side = |s: Switch| match panel.at(s) {
            1 => -100.0,
            2 => 100.0,
            _ => 0.0,
        };
        let nose = 200.0 * panel.knob(Switch::TrimPitch) - 100.0;
        a.surfaces = SurfaceReadout {
            edges_deg: [
                anim.lef_l_rad,
                anim.flaperon_l_rad,
                anim.flaperon_r_rad,
                anim.stabilator_l_rad,
                anim.stabilator_r_rad,
            ]
            .map(f32::to_degrees),
            rudder_deg: s.rudder_rad.to_degrees() as f32,
            brake_deg: anim.airbrake_l_rad.to_degrees(),
            trim: [nose, side(Switch::TrimRoll), side(Switch::TrimYaw)],
        };
        let (fuel, spec) = (&jet.systems.fuel, &self.world.airframe.spec.systems.fuel);
        let inside = spec.tanks.len();
        let tanks = spec.tanks.iter().chain(&spec.external).enumerate();
        let mut tanks = tanks
            .filter(|(i, _)| *i < inside || fuel.is_fitted(i - inside))
            .map(|(i, t)| TankReadout {
                name: TextLine::new(&t.id.replace('_', " ")),
                kg: fuel.tanks()[i] as f32,
                full_kg: t.capacity_kg as f32,
            });
        a.tanks = std::array::from_fn(|_| tanks.next());
        let faults = self.faults();
        a.faults = if faults.is_empty() {
            TextBlock::new(["NONE"])
        } else {
            TextBlock::new(faults.iter().map(|f| format!("!{f}")))
        };
        a.checklist = self.checklist_lines();
        a.self_test = self.self_test();
        if self.cockpit.has_page(DisplayPage::Entry) {
            a.entry = self.entry(a.page);
        }
    }

    /// What is being set with the keys on a screen, and all of it while no key
    /// has opened a page.
    fn entry(&self, page: Option<PageText>) -> EntryReadout {
        let nav = &self.world.nav;
        let radios = &nav.radios;
        let overview = || {
            let radio = |i: usize| {
                let (channel, station) = (radios.channels[i], radios.station(i));
                format!("COM{}  {channel:2}  {station}", i + 1)
            };
            let point = nav.steerpoint().map_or("NONE", |p| p.label.as_str());
            let tacan = nav.tacan_channel().unwrap_or(0);
            let ils = f64::from(nav.ils_frequency().unwrap_or(0)) / 100.0;
            PageText::new([
                radio(0),
                radio(1),
                format!("STPT  {point}"),
                format!("TCN  {tacan} X  ILS {ils:.2}"),
                format!("M1 {:02}  M3 {:04}", radios.mode_1, radios.mode_3),
            ])
        };
        let lit = PAD.iter().enumerate().filter(|(_, key)| {
            Switch::by_id(key.id).is_some_and(|s| match s {
                Switch::EmergencyKey => radios.guard,
                s => nav.up_front.has_open(s),
            })
        });
        EntryReadout {
            lines: page.unwrap_or_else(overview),
            lit: lit.fold(0, |all, (i, _)| all | 1 << i),
        }
    }

    fn situation(&self, at: [f64; 2]) -> SituationReadout {
        let nav = &self.world.nav;
        let deg = |rad: f64| rad.to_degrees().rem_euclid(360.0) as f32;
        let to = nav.steerpoint();
        // Everything stands where the platform believes that it is.
        let mut points = nav.points().iter().map(|p| PointReadout {
            label: TextLine::new(&p.label),
            at_m: [0, 1].map(|i| (p.at_m[i] - nav.error_m[i] - at[i]) as f32),
            chosen: to.is_some_and(|to| to.label == p.label),
        });
        let landing = nav.heard_landing.filter(|_| nav.source == Source::Landing);
        let heading = self.world.player().state.euler_rad().0;
        // How far the station's bearing is off the course, ten degrees at most.
        let off = |bearing: f64, course: f64| {
            let turn = (course - bearing).sin().asin().to_degrees() / 10.0;
            -turn.clamp(-1.0, 1.0) as f32
        };
        let bearing = match nav.source {
            Source::Tacan => nav.heard_tacan.map(|t| t.bearing_rad),
            _ => nav.way().map(|w| w.0 + heading),
        };
        let course = nav.course_rad.or(landing.map(|l| l.course_rad));
        SituationReadout {
            points: if nav.works {
                std::array::from_fn(|_| points.next())
            } else {
                Default::default()
            },
            heading_set_deg: nav.heading_set_rad.map(deg),
            course_deg: course.map(deg),
            deviation: match (landing, bearing, course) {
                (Some(l), ..) => l.localizer as f32,
                (None, Some(b), Some(c)) => off(b, c),
                _ => 0.0,
            },
            tacan: nav
                .heard_tacan
                .map(|t| (deg(t.bearing_rad), t.distance_m as f32)),
        }
    }

    /// The steps of a cold start: done, due and still to come.
    fn checklist_lines(&self) -> TextBlock<LIST> {
        if let Some((p, _)) = self.trouble {
            let steps = self.steps_of(p);
            let first = steps.iter().position(|s| !s.done);
            let lines = steps.iter().enumerate().map(|(i, s)| {
                let mark = match (s.done, first == Some(i)) {
                    (true, _) => "-",
                    (_, true) => ">",
                    _ => "",
                };
                format!("{mark}{}", s.title.replace(',', ""))
            });
            let head = if p.is_emergency() { "!" } else { "" };
            return TextBlock::new(std::iter::once(format!("{head}{}", p.title())).chain(lines));
        }
        let spec = &self.world.airframe.spec;
        let due = self.due();
        let at = due.map_or(usize::MAX, |t| t.number(spec));
        let steps = Task::steps(spec);
        let lines = steps.iter().enumerate().map(|(i, step)| {
            let mark = match (i + 1).cmp(&at) {
                std::cmp::Ordering::Less => "-",
                std::cmp::Ordering::Equal => ">",
                std::cmp::Ordering::Greater => "",
            };
            format!("{mark}{}", step.title().replace(',', ""))
        });
        match due {
            Some(_) => TextBlock::new(lines),
            None => TextBlock::new(lines.chain([">ALL DONE".to_owned()])),
        }
    }

    /// Whether each device works.
    fn self_test(&self) -> TextBlock<LIST> {
        let devices = [
            (Device::FlightControls, "FLIGHT CONTROL"),
            (Device::EngineControl, "ENGINE CONTROL"),
            (Device::MissionComputer, "MISSION COMPUTER"),
            (Device::Navigation, "NAVIGATION"),
            (Device::Beacons, "TACAN AND ILS"),
            (Device::Radios, "RADIOS AND IFF"),
            (Device::Radar, "RADAR"),
            (Device::Defence, "DEFENCE"),
            (Device::Stores, "STORES"),
            (Device::Hud, "HUD"),
            (Device::UpFront, "UP-FRONT"),
            (Device::FuelPumps, "FUEL PUMPS"),
            (Device::CabinAir, "CABIN AIR"),
            (Device::Heaters, "HEATERS"),
            (Device::TestRecorder, "RECORDER"),
        ];
        let loads = &self.world.airframe.spec.systems.electrics.loads;
        let has = |d: Device| loads.iter().any(|l| l.device == d);
        let faults = &self.world.player().state.systems.flight;
        TextBlock::new(devices.into_iter().filter(|d| has(d.0)).map(|(d, name)| {
            let fault = d == Device::FlightControls && faults.fault;
            let (mark, state) = match (self.powers(d), fault) {
                (false, _) => ("!", "NO PWR"),
                (_, true) => ("!", "FAULT"),
                _ => ("", "GO"),
            };
            format!("{mark}{name:<17}{state}")
        }))
    }

    /// The HUD as its switches stand.
    pub(super) fn hud_look(&self, page: Option<PageText>) -> HudLook {
        let c = &self.cockpit;
        let at = |look: Look, stop: &str| c.look(look).is_some_and(|l| l.0 == stop);
        let jet = &self.world.player().state;
        let panel = &self.inputs.panel;
        let radar = !panel.on(Switch::RadarAltimeter) && jet.agl_m < 15_000.0;
        let low = at(Look::Altitude, "down") && jet.agl_m < AUTO_RADAR_M;
        HudLook {
            scales: !at(Look::Scales, "down"),
            marker: !at(Look::Attitude, "down"),
            ladder: !at(Look::Attitude, "down") && !at(Look::Attitude, "middle"),
            ground_speed: at(Look::Airspeed, "down"),
            radar_height: radar && (low || at(Look::Altitude, "up")),
            reticle_rad: at(Look::ReticleMode, "up")
                .then(|| 0.26 * c.look(Look::Reticle).map_or(0.0, |l| l.1)),
            data: page.filter(|_| at(Look::Data, "up")),
            night: at(Look::Day, "down"),
            test: at(Look::Test, "up"),
            off: at(Look::Helmet, "off"),
        }
    }
}

#[cfg(test)]
mod tests {
    use sortie_render::hud::HudMode;

    use super::super::tests::mission_in;
    use super::*;
    use crate::cockpit::Role;
    use crate::cockpit::tests::{click_role, real_cockpit};
    use crate::start_place::StartPlace;

    const FRAME_S: f64 = 1.0 / 60.0;

    /// A jet in the air with its own cockpit.
    fn flying(jet: &str) -> (Terrain, FlightSession) {
        let (terrain, mut s) = mission_in(jet, "02_cold_start");
        s.start_free_flight(StartPlace::Air, &terrain);
        s.cockpit = real_cockpit(jet, &s.places());
        s.inputs.throttle = 0.6;
        for _ in 0..5 {
            s.step_sim(&terrain, FRAME_S, None);
        }
        (terrain, s)
    }

    fn pages(s: &FlightSession) -> AvionicsState {
        let mut a = AvionicsState::default();
        s.fill_pages(&mut a);
        a
    }

    #[test]
    fn the_pages_tell_what_the_jet_does() {
        for jet in crate::jets::JETS {
            let (_, s) = flying(jet);
            let a = pages(&s);
            let fuel = &s.world.player().state.systems.fuel;
            let shown: f32 = a.tanks.iter().flatten().map(|t| t.kg).sum();
            let held: f64 = fuel.tanks().iter().sum();
            assert!(
                (f64::from(shown) - held).abs() < 1.0,
                "{jet}: {shown} {held}"
            );
            let first = |b: &TextBlock<LIST>| b.lines().next().unwrap_or("").to_owned();
            assert_eq!(first(&a.faults), "NONE", "{jet}");
            let bad = a.self_test.lines().find(|l| l.starts_with('!'));
            assert_eq!(bad, None, "{jet}");
            let points = a.situation.points.iter().flatten().count();
            assert_eq!(
                points,
                s.world.nav.points().len().min(a.situation.points.len())
            );
            assert!(a.ground.is_none(), "{jet}: nobody looks at the map");
        }
    }

    #[test]
    fn a_broken_device_is_on_the_pages() {
        let (_, mut s) = flying("f16c");
        s.world.player_mut().damage.flcs_degraded = true;
        let a = pages(&s);
        assert!(a.faults.lines().any(|l| l == "!FLCS FAULT"));
    }

    #[test]
    fn the_map_shows_the_ground_below_while_it_is_open() {
        let (terrain, mut s) = flying("f35a");
        let mut places = s.places();
        click_role(&mut s.cockpit, Role::Page(1, DisplayPage::Map), &mut places);
        assert!(s.cockpit.shows(DisplayPage::Map, HudMode::Nav, true));
        for _ in 0..GROUND_CELLS / ROWS_A_FRAME {
            assert!(pages(&s).ground.is_none(), "not before it is whole");
            s.step_sim(&terrain, FRAME_S, None);
        }
        let g = pages(&s).ground.expect("the map");
        let at = s.world.player().state.pos_ned_m;
        let (row, column) = g.cell_at(g.off_m).expect("the jet is on it");
        let shown = f32::from(g.cells[row][column]) * GROUND_STEP_M;
        // Compared with the middle of the same cell.
        let middle = |i: usize, off: f32, jet: f64| {
            let cell = 2.0 * g.half_m / GROUND_CELLS as f32;
            jet + f64::from((i as f32 + 0.5) * cell - g.half_m - off)
        };
        let (n, e) = (
            middle(row, g.off_m[0], at.x),
            middle(column, g.off_m[1], at.y),
        );
        let water = terrain.desc.sea_level_m.unwrap_or(0.0);
        let real = (terrain.height_at(e, -n) - water) as f32;
        assert!((shown - real).abs() < 2.0 * GROUND_STEP_M, "{shown} {real}");
    }

    #[test]
    fn the_hud_switches_change_the_hud_alone() {
        let (_, mut s) = flying("f16c");
        assert_eq!(s.hud_look(None), HudLook::default(), "as it always was");
        let mut places = s.places();
        let panel = places.panel;
        for look in [
            Look::Scales,
            Look::Attitude,
            Look::ReticleMode,
            Look::Airspeed,
            Look::Altitude,
            Look::Day,
            Look::Test,
        ] {
            let before = s.hud_look(None);
            // The middle of the switch for the height goes over to the radar.
            click_role(&mut s.cockpit, Role::Look(look), &mut places);
            assert_ne!(s.hud_look(None), before, "{look:?}");
        }
        assert_eq!(places.panel, panel);
        click_role(&mut s.cockpit, Role::Look(Look::Data), &mut places);
        let page = PageText::new(["STPT 1"]);
        assert_eq!(s.hud_look(Some(page)).data, Some(page));
        let (_, mut s) = flying("f35a");
        click_role(&mut s.cockpit, Role::Look(Look::Helmet), &mut places);
        assert!(s.hud_look(None).off);
    }
}
