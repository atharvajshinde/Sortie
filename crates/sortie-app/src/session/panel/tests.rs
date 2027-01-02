use sortie_audio::radio::Voice;
use sortie_core::ramp::LandingLight;
use sortie_input::{ActionFrame, ButtonAction, InputConfig, InputMapper, InputSnapshot};
use sortie_render::aircraft::{CabinLights, JetLamps};
use sortie_render::avionics::PanelPower;
use sortie_script::MissionOutcome;
use sortie_sim::airfield::{RunwayEnd, TAXI_LIMIT_MPS, TaxiRoute, parking_spot, taxi_route};
use sortie_sim::systems::spec::Device;
use sortie_sim::systems::{BATTERY_S, Group, Groups, Handling, Helper, Panel, Switch, wanted};
use sortie_sim::taxi_driver;
use sortie_terrain::Terrain;

use super::controls::UNARMED;
use crate::cameras::{CameraMode, FreeCamera};
use crate::cockpit::tests::{click_role, real_cockpit};
use crate::cockpit::{Push, Role, Task, Which};
use crate::session::FlightSession;
use crate::session::tests::mission_in;
use crate::start_place::StartPlace;
use crate::steering::MouseSteering;

const FRAME_S: f64 = 1.0 / 60.0;

fn no_keys() -> ActionFrame {
    InputMapper::new(InputConfig::default_profile()).evaluate(&InputSnapshot::default(), 0.0, 0.0)
}

pub fn press(s: &mut FlightSession, key: ButtonAction) {
    let mut keys = no_keys();
    keys.pressed[key.index()] = true;
    s.apply_switches(&keys);
}

pub fn route(s: &FlightSession) -> TaxiRoute {
    let field = &s.pavements[0];
    let span = s.world.airframe.spec.aero.wingspan_m;
    let spot = parking_spot(field, span).expect("a stand");
    taxi_route(field, &spot, RunwayEnd::Near)
}

/// Flies until `done`; gives the seconds it took.
fn fly(
    s: &mut FlightSession,
    terrain: &Terrain,
    most_s: f64,
    mut hands: impl FnMut(&mut FlightSession),
    done: impl Fn(&FlightSession) -> bool,
) -> f64 {
    let mut seconds = 0.0;
    while !done(s) {
        hands(s);
        s.step_sim(terrain, FRAME_S, None);
        seconds += FRAME_S;
        assert!(seconds < most_s, "due: {:?}", s.due());
    }
    seconds
}

#[test]
fn the_autopilot_key_works_in_every_jet_and_in_the_film() {
    for jet in ["f16c", "f15c", "fa18c", "f22a", "f35a", "tejas", "xf15"] {
        let (terrain, mut s) = mission_in(jet, "00_handling");
        let step = |s: &mut FlightSession, seconds: f64| {
            for _ in 0..(seconds / FRAME_S) as usize {
                s.step_sim(&terrain, FRAME_S, None);
            }
        };
        s.inputs.throttle = 0.6;
        step(&mut s, 1.0);
        press(&mut s, ButtonAction::Autopilot);
        step(&mut s, 5.0);
        assert_eq!(s.autopilot_text(), "AP ALT HDG", "{jet}");
        if jet == "f16c" {
            s.inputs.panel.set(Switch::AutopilotRoll, 2);
            press(&mut s, ButtonAction::Autopilot);
            step(&mut s, 0.5);
            // The key took it away from the button; the switches follow.
            s.inputs.panel.set(Switch::AutopilotRoll, 2);
            step(&mut s, 5.0);
            assert_eq!(s.autopilot_text(), "AP ATT STR");
            s.inputs.roll = 0.8;
            step(&mut s, 0.2);
            s.inputs.roll = 0.0;
            assert_eq!(s.inputs.panel.at(Switch::AutopilotRoll), 0, "it fell back");
        } else {
            press(&mut s, ButtonAction::Autopilot);
            step(&mut s, 0.5);
        }
        assert_eq!(s.autopilot_text(), "", "{jet}");

        let end = s.world.player().state;
        let film = s.take_film().expect("filmed");
        let (_, mut again) = mission_in(jet, "00_handling");
        again.show_film(film);
        while !again.projector.as_ref().is_some_and(|p| p.is_over()) {
            again.step_sim(&terrain, 0.1, None);
        }
        let shown = &again.world.player().state;
        assert_eq!(shown.pos_ned_m, end.pos_ned_m, "{jet}: the film");
        assert_eq!(shown.systems, end.systems, "{jet}: the film");
    }
}

#[test]
fn every_page_key_opens_its_page_in_every_jet_that_has_it() {
    const PAGES: [(Switch, &str); 16] = [
        (Switch::PageNavigation, ">STPT"),
        (Switch::PageTacan, ">TCN"),
        (Switch::PageLanding, ">ILS"),
        (Switch::PageBeacon, ">CRS"),
        (Switch::PageDatalink, "D/L"),
        (Switch::PageRadio1, "COM 1"),
        (Switch::PageRadio2, "COM 2"),
        (Switch::PageIdentity, "IFF"),
        (Switch::PageList, ""),
        (Switch::SideLeft1, ">STPT"),
        (Switch::SideLeft2, ">TCN"),
        (Switch::SideLeft3, ">ILS"),
        (Switch::SideRight1, "COM 1"),
        (Switch::SideRight2, "COM 2"),
        (Switch::SideRight3, "IFF"),
        (Switch::FaultAcknowledge, "FAULTS"),
    ];
    for (jet, least) in [
        ("f16c", 5),
        ("f15c", 7),
        ("fa18c", 6),
        ("f22a", 6),
        ("xf15", 7),
    ] {
        let (terrain, mut s) = mission_in(jet, "00_handling");
        s.cockpit = real_cockpit(jet, &s.places());
        let mut found = 0;
        for (key, start) in PAGES {
            if !s.cockpit.has_switch(key) {
                continue;
            }
            found += 1;
            let mut places = s.places();
            click_role(&mut s.cockpit, Role::Panel(key), &mut places);
            s.put(&places);
            s.step_sim(&terrain, FRAME_S, None);
            s.cockpit.let_go();
            for _ in 0..15 {
                s.step_sim(&terrain, FRAME_S, None);
            }
            let page = s.page_text().expect("a page");
            let lines: Vec<_> = page.lines().collect();
            let there = lines.iter().any(|l| l.starts_with(start));
            assert!(there, "{jet} {key:?}: {lines:?}");
        }
        assert!(found >= least, "{jet} has {found} keys");
    }
}

#[test]
fn the_keys_below_the_hud_lead_the_jet_and_the_film_follows() {
    let (terrain, mut s) = mission_in("f16c", "13_coast_depot");
    s.cockpit = real_cockpit("f16c", &s.places());
    let step = |s: &mut FlightSession, frames: usize| {
        for _ in 0..frames {
            s.step_sim(&terrain, FRAME_S, None);
        }
    };
    let press = |s: &mut FlightSession, key: Switch| {
        s.inputs.panel.turn(key, true);
        step(s, 12);
    };
    s.inputs.throttle = 0.6;
    step(&mut s, 5);
    assert!(
        s.page_text().is_none(),
        "flight data until a key is pressed"
    );
    let led = s
        .world
        .nav
        .steerpoint()
        .cloned()
        .expect("the mission leads");
    let ways = &s.mission.as_ref().expect("a mission").desc.waypoints;
    assert!(ways.iter().any(|w| w.label == led.label));
    assert_eq!(
        s.world.nav.points().len(),
        ways.len() + 1,
        "and the airfield"
    );
    assert!(!s.world.nav.stations.is_empty());

    press(&mut s, Switch::Key4);
    press(&mut s, Switch::Key2);
    press(&mut s, Switch::KeyEnter);
    let page = s.page_text().expect("a page");
    assert!(
        page.lines()
            .next()
            .is_some_and(|l| l.starts_with(">STPT 2"))
    );
    press(&mut s, Switch::PageDatalink);
    assert_eq!(
        s.page_text()
            .and_then(|p| p.lines().next().map(str::to_owned)),
        Some("D/L".to_owned())
    );
    press(&mut s, Switch::FaultAcknowledge);
    assert!(
        s.page_text()
            .is_some_and(|p| p.lines().any(|l| l == "NONE"))
    );
    s.inputs.panel.set(Switch::AutopilotRoll, 2);
    s.inputs.panel.turn(Switch::Satellites, true);
    s.helper.touch(Switch::Satellites);
    step(&mut s, 600);
    assert_eq!(s.autopilot_text(), "AP ATT STR");
    let [north, east] = s.world.nav.error_m;
    assert!(north.hypot(east) > 1.0, "drifts: {north} {east}");

    assert_eq!(s.radio_loudness(Voice::Wingman), 1.0);
    s.inputs.panel.set(Switch::Volume1, 0);
    s.inputs.panel.set(Switch::Volume2, 0);
    assert_eq!(s.radio_loudness(Voice::Wingman), 0.0);

    let (end, nav) = (s.world.player().state, s.world.nav.clone());
    let film = s.take_film().expect("filmed");
    let (_, mut again) = mission_in("f16c", "13_coast_depot");
    again.cockpit = real_cockpit("f16c", &again.places());
    again.show_film(film);
    while !again.projector.as_ref().is_some_and(|p| p.is_over()) {
        again.step_sim(&terrain, 0.1, None);
    }
    assert_eq!(again.world.player().state.pos_ned_m, end.pos_ned_m);
    assert_eq!(again.world.nav, nav);
}

/// From a cold jet on its stand to the end of the mission, with the
/// pilot's own controls, and then the same once more as a film.
fn from_cold_to_the_air(jet: &str) {
    let (terrain, mut s) = mission_in(jet, "02_cold_start");
    assert_eq!(s.panel_power(), PanelPower::DARK);
    assert!(!s.master_arm, "{jet}: safe on the stand");
    assert_eq!(s.due(), Some(Task::Battery));

    press(&mut s, ButtonAction::AutoStart);
    let start_s = fly(
        &mut s,
        &terrain,
        120.0,
        |_| {},
        |s| s.due() == Some(Task::ParkingBrake) && s.auto_start_s.is_none(),
    );
    assert_eq!(s.panel_power(), PanelPower::FULL, "{jet}");
    assert!(!s.inputs.panel.on(Switch::Chocks) && s.checklist);
    press(&mut s, ButtonAction::ParkingBrake);

    let route = route(&s);
    let taxi_s = fly(
        &mut s,
        &terrain,
        400.0,
        |s| {
            let spec = &s.world.airframe.spec;
            let hands = taxi_driver::drive(spec, &s.world.player().state, &route);
            (s.inputs.yaw, s.inputs.throttle) = (hands.yaw, hands.throttle);
            (s.inputs.brake_l, s.inputs.brake_r) = (hands.brake_l, hands.brake_r);
            assert!(s.world.player().state.vel_ned_mps.length() < TAXI_LIMIT_MPS);
        },
        |s| s.inputs.brake_l >= 1.0 && s.world.player().state.vel_ned_mps.length() < 0.1,
    );
    assert!(!s.checklist, "{jet}: the checklist is done");

    fly(
        &mut s,
        &terrain,
        120.0,
        |s| {
            let jet = &s.world.player().state;
            let climb = (0.2 - jet.euler_rad().1) * 2.0;
            let (fast, up) = (jet.tas_mps > 80.0, jet.agl_m > 20.0);
            s.inputs.pitch = if fast { climb.clamp(-0.3, 0.6) } else { 0.0 };
            (s.inputs.yaw, s.inputs.throttle) = (0.0, 1.0);
            (s.inputs.brake_l, s.inputs.brake_r) = (0.0, 0.0);
            s.inputs.gear_down &= !up;
        },
        |s| s.mission_outcome() != MissionOutcome::Active,
    );
    assert_eq!(s.mission_outcome(), MissionOutcome::Won, "{jet}");
    assert!(start_s > 15.0 && taxi_s > 60.0);

    let end = s.world.player().state;
    let film = s.take_film().expect("filmed");
    let (_, mut again) = mission_in(jet, "02_cold_start");
    again.show_film(film);
    while !again.projector.as_ref().is_some_and(|p| p.is_over()) {
        again.step_sim(&terrain, 0.1, None);
    }
    let shown = &again.world.player().state;
    assert_eq!(shown.pos_ned_m, end.pos_ned_m, "{jet}: the film");
    assert_eq!(shown.systems, end.systems, "{jet}: the film");
}

#[test]
fn the_f16c_goes_from_cold_to_the_air() {
    from_cold_to_the_air("f16c");
}

#[test]
fn the_f15c_goes_from_cold_to_the_air() {
    from_cold_to_the_air("f15c");
}

#[test]
fn the_fa18c_goes_from_cold_to_the_air() {
    from_cold_to_the_air("fa18c");
}

#[test]
fn the_f22a_goes_from_cold_to_the_air() {
    from_cold_to_the_air("f22a");
}

#[test]
fn the_f35a_goes_from_cold_to_the_air() {
    from_cold_to_the_air("f35a");
}

/// Does every step of the checklist with the mouse on the real panel.
/// Returns what was clicked.
fn start_by_clicks(jet: &str, handling: Handling, battery_s: f64) -> (FlightSession, Vec<Role>) {
    let (terrain, mut s) = mission_in(jet, "02_cold_start");
    s.cockpit = real_cockpit(jet, &s.places());
    s.handling = handling;
    s.world.player_mut().state.systems.electrics.battery_s = battery_s;
    let mut clicked = Vec::new();
    fly(
        &mut s,
        &terrain,
        240.0,
        |s| {
            let Some(role) = s.due().and_then(Task::role) else {
                return;
            };
            let mut places = s.places();
            click_role(&mut s.cockpit, role, &mut places);
            s.put(&places);
            s.cockpit.let_go();
            clicked.push(role);
        },
        |s| s.due().is_none(),
    );
    assert!(s.world.player().state.all_engines_run(), "{jet}");
    assert_eq!(s.panel_power(), PanelPower::FULL, "{jet}");
    (s, clicked)
}

#[test]
fn every_jet_starts_by_clicks_alone() {
    for jet in crate::jets::JETS {
        let (s, clicked) = start_by_clicks(jet, Handling::Assisted, BATTERY_S);
        let steps = Task::steps(&s.world.airframe.spec).len();
        assert_eq!(clicked.len(), steps, "{jet}: {clicked:?}");
    }
}

#[test]
fn without_the_helper_every_switch_is_the_pilots() {
    for jet in crate::jets::JETS {
        let (s, clicked) = start_by_clicks(jet, Handling::Full, BATTERY_S);
        let spec = &s.world.airframe.spec;
        assert!(
            clicked.len() > Task::steps(spec).len(),
            "{jet}: {clicked:?}"
        );
        let own = spec.systems.start.own_switch;
        let apu = Role::Panel(Switch::Apu);
        assert_eq!(clicked.contains(&apu), own, "{jet}: {clicked:?}");
        // In the end it is the jet that the helper would have made.
        let (helped, _) = start_by_clicks(jet, Handling::Assisted, BATTERY_S);
        assert_eq!(s.inputs.panel, helped.inputs.panel, "{jet}");
    }
}

#[test]
fn a_power_cart_helps_a_jet_with_a_flat_battery() {
    for jet in crate::jets::JETS {
        for handling in [Handling::Assisted, Handling::Full] {
            start_by_clicks(jet, handling, 0.0);
        }
    }
}

/// Each switch is put somewhere wrong, once for each group.
#[test]
fn the_helper_leaves_alone_exactly_what_was_handed_over() {
    for jet in crate::jets::JETS {
        let (terrain, mut s) = mission_in(jet, "00_handling");
        s.cockpit = real_cockpit(jet, &s.places());
        s.step_sim(&terrain, FRAME_S, None);
        let spec = &s.world.airframe.spec.systems;
        let systems = &s.world.player().state.systems;
        let right = s.inputs.panel;
        let works = |s: &Switch| s.is_helped() && s.stops().is_some();
        let there = |sw: &Switch| s.cockpit.has_switch(*sw) && works(sw);
        for group in Group::ALL {
            let mut left = 0;
            for sw in Switch::ALL.iter().copied().filter(there) {
                let mut panel = right;
                let Some(to) = wanted(sw, &panel, systems, spec) else {
                    continue;
                };
                let wrong = u8::from(to == 0);
                panel.set(sw, wrong);
                let mut helper = Helper::default();
                helper.leaves = Groups::NONE.with(group);
                helper.step(&mut panel, systems, spec, |s| s == sw);
                let own = Group::of(sw) == Some(group);
                assert_eq!(panel.at(sw) == wrong, own, "{jet}: {sw:?}, {group:?}");
                left += usize::from(own);
            }
            // The F-35A defends itself on its screens, which no helper
            // works, and the XF-15 has nothing.
            let none = matches!(jet, "f35a" | "xf15") && group == Group::Defence;
            assert!(left > 0 || none, "{jet} has nothing for {group:?}");
        }
    }
}

#[test]
fn a_check_flight_shows_no_list_and_does_no_step() {
    for (id, helps) in [("02_cold_start", true), ("36_check_f16c", false)] {
        let (terrain, mut s) = mission_in("f16c", id);
        s.cockpit = real_cockpit("f16c", &s.places());
        s.handling = Handling::Full;
        s.step_sim(&terrain, FRAME_S, None);
        assert_eq!(s.due_task().is_some(), helps, "{id}");
        assert!(s.due().is_some(), "{id}: the jet is cold");
        press(&mut s, ButtonAction::AutoStart);
        assert_eq!(s.auto_start_s.is_some() || s.hint, helps, "{id}");
    }
}

#[test]
fn the_checklist_asks_for_what_was_handed_over() {
    let on = |own: Groups, of: Handling| {
        let (_, mut s) = mission_in("f16c", "02_cold_start");
        s.cockpit = real_cockpit("f16c", &s.places());
        (s.handling, s.own) = (of, own);
        s.inputs.panel.set(Switch::AirSource, 0);
        s.astray().other.map(|a| a.0)
    };
    let air = Groups::NONE.with(Group::Air);
    let fuel = Groups::NONE.with(Group::Fuel);
    assert_eq!(on(Groups::NONE, Handling::Assisted), None);
    assert_eq!(on(fuel, Handling::Assisted), None);
    assert!(on(air, Handling::Assisted).is_some_and(|s| Group::of(s) == Some(Group::Air)));
    assert!(on(Groups::NONE, Handling::Full).is_some());
}

#[test]
fn a_switch_that_the_pilot_moved_stays_there() {
    let (terrain, mut s) = mission_in("f15c", "00_handling");
    s.cockpit = real_cockpit("f15c", &s.places());
    let run = |s: &mut FlightSession| {
        for _ in 0..20 {
            s.step_sim(&terrain, FRAME_S, None);
        }
    };
    run(&mut s);
    let mut places = s.places();
    click_role(&mut s.cockpit, Role::Panel(Switch::Generator2), &mut places);
    s.put(&places);
    run(&mut s);
    assert!(
        s.inputs.panel.on(Switch::Generator2),
        "the helper puts it back"
    );
    s.inputs.panel.turn(Switch::Generator2, false);
    s.helper.touch(Switch::Generator2);
    run(&mut s);
    assert!(
        !s.inputs.panel.on(Switch::Generator2),
        "but not from the pilot"
    );
}

/// Every device of the cockpit follows its own power.
#[test]
fn a_switch_cuts_off_its_own_device_alone() {
    let (terrain, mut s) = mission_in("f16c", "00_handling");
    s.cockpit = real_cockpit("f16c", &s.places());
    s.handling = Handling::Full;
    let full = PanelPower::FULL;
    for (switch, left) in [
        (
            Switch::PowerDisplays,
            PanelPower {
                screens: false,
                ..full
            },
        ),
        (
            Switch::PowerUpFront,
            PanelPower {
                up_front: false,
                ..full
            },
        ),
        (
            Switch::PowerMissionComputer,
            PanelPower { hud: false, ..full },
        ),
        (Switch::PowerStores, full),
    ] {
        s.inputs.panel.turn(switch, false);
        s.step_sim(&terrain, FRAME_S, None);
        assert_eq!(s.panel_power(), left, "{switch:?}");
        assert_eq!(s.powers(Device::Stores), switch != Switch::PowerStores);
        s.inputs.panel.turn(switch, true);
    }
}

#[test]
fn lamps_and_lights_need_power_and_their_switches() {
    let (terrain, mut s) = mission_in("f15c", "02_cold_start");
    s.cockpit = real_cockpit("f15c", &s.places());
    assert_eq!(
        s.cabin_lights(),
        CabinLights::default(),
        "a dead jet is dark"
    );
    assert_eq!(s.lamp(), LandingLight::Off);
    s.start_free_flight(StartPlace::Air, &terrain);
    s.cockpit = real_cockpit("f15c", &s.places());
    assert_eq!(s.cabin_lights(), CabinLights::MARKS);
    assert_eq!(s.jet_lamps(), JetLamps::default());
    assert_eq!(s.lamp(), LandingLight::Landing);
    s.inputs.panel.set(Switch::LightNose, 2);
    assert_eq!(s.lamp(), LandingLight::Off);
    s.inputs.panel.set(Switch::LightInstruments, 0);
    let lights = s.cabin_lights();
    assert_eq!((lights.front, lights.consoles), (0.0, 1.0));
}

#[test]
fn a_jet_without_weapons_has_none_to_select_arm_or_fire() {
    let (terrain, mut armed) = mission_in("f16c", "02_cold_start");
    armed.start_free_flight(StartPlace::Air, &terrain);
    assert!(armed.master_arm && armed.armed());

    let data = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
    let dir = data.join("aircraft/xf15");
    let spec = sortie_sim::aircraft::AircraftSpec::load(&dir.join("aircraft.ron"));
    let stores = sortie_sim::stores::StoresSpec::load(&dir.join("stores.ron"));
    let mut s = FlightSession::new(
        spec.expect("spec"),
        stores.expect("stores"),
        0,
        &terrain,
        glam::Vec3::ZERO,
        StartPlace::Air,
        CameraMode::Cockpit,
    );
    s.start_free_flight(StartPlace::Air, &terrain);
    assert!(!s.armed() && !s.master_arm);
    for key in [
        ButtonAction::CycleWeapon,
        ButtonAction::ToggleMasterArm,
        ButtonAction::FireGun,
        ButtonAction::FireMissile,
        ButtonAction::DeployFlare,
    ] {
        s.note = None;
        press(&mut s, key);
        assert_eq!(s.note.map(|n| n.0), Some(UNARMED), "{key:?}");
        assert!(!s.master_arm, "{key:?}");
        assert_eq!(s.hud_mode, sortie_render::hud::HudMode::Nav, "{key:?}");
    }
    (s.pending_fire_gun, s.pending_deploy_flare) = (true, true);
    s.pending_fire_missile = true;
    for _ in 0..60 {
        s.step_sim(&terrain, FRAME_S, None);
        assert!(!s.frame_events.player_flare_deployed);
    }
    let jet = s.world.player();
    assert!(jet.is_alive());
    assert_eq!((jet.gun.rounds_left, jet.flares_left), (0, 0));
    assert_eq!((jet.aim9_count, jet.aim120_count), (0, 0));
    s.cycle_target(&terrain);
    assert_eq!(s.locked_target_id, None);
}

#[test]
fn a_dead_jet_neither_shoots_nor_sees() {
    let (terrain, mut s) = mission_in("f16c", "02_cold_start");
    let rounds = s.world.player().gun.rounds_left;
    for _ in 0..60 {
        (s.pending_fire_gun, s.pending_deploy_flare) = (true, true);
        s.locked_target_id = Some(1);
        s.step_sim(&terrain, FRAME_S, None);
    }
    assert_eq!(s.world.player().gun.rounds_left, rounds);
    assert_eq!(s.locked_target_id, None);
    assert!(!s.frame_events.player_flare_deployed);
}

#[test]
fn fuel_too_early_is_put_right_by_the_checklist() {
    let (terrain, mut s) = mission_in("f16c", "02_cold_start");
    s.inputs.panel.turn(Switch::Battery, true);
    s.inputs.panel.set_fuel(true);
    s.step_sim(&terrain, FRAME_S, None);
    assert_eq!(s.due(), Some(Task::CutFuel(Which::Only)));
    press(&mut s, ButtonAction::AutoStart);
    fly(
        &mut s,
        &terrain,
        120.0,
        |_| {},
        |s| s.due() == Some(Task::ParkingBrake),
    );
}

#[test]
fn a_dead_engine_is_started_again_in_the_air() {
    let (terrain, mut s) = mission_in("f16c", "00_handling");
    s.inputs.panel.set_fuel(false);
    let hold = |s: &mut FlightSession| {
        let up = s.world.player().state.euler_rad().1;
        s.inputs.pitch = (-(up + 0.05) * 2.0).clamp(-0.3, 0.3);
    };
    fly(&mut s, &terrain, 20.0, hold, |s| {
        s.world.player().state.engine.n2 < 0.5
    });
    assert!(s.world.player().state.systems.electrics.emergency);
    let power = s.panel_power();
    assert!(power.up_front && power.lamps, "from the emergency unit");
    assert!(!power.screens && !power.hud && !s.powers(Device::Radar));
    press(&mut s, ButtonAction::AutoStart);
    fly(&mut s, &terrain, 60.0, hold, |s| s.due().is_none());
    assert!(s.world.player().state.engine.running);
}

#[test]
fn the_pointer_is_free_until_the_jet_is_ready() {
    let (_, mut s) = mission_in("f16c", "02_cold_start");
    s.camera.set_mode(CameraMode::Cockpit);
    assert!(s.pointer_free());
    let mut keys = no_keys();
    keys.pressed[ButtonAction::Pointer.index()] = true;
    keys.held[ButtonAction::Pointer.index()] = true;
    s.step_pointer(&keys, FRAME_S);
    assert!(!s.pointer_free(), "the key takes it back");
    s.step_pointer(&no_keys(), 1.0);
    s.inputs.panel = Panel::default();
    s.checklist = false;
    s.world.player_mut().state.engine.running = true;
    s.step_pointer(&no_keys(), FRAME_S);
    assert!(!s.pointer_free());
    s.step_pointer(&keys, FRAME_S);
    assert!(s.pointer_free(), "and frees it in flight");
    s.camera.set_mode(CameraMode::Chase);
    assert!(!s.pointer_free());
}

#[test]
fn a_view_left_turned_says_why_the_mouse_neither_fires_nor_steers() {
    let (terrain, mut s) = mission_in("f16c", "00_handling");
    s.camera.set_mode(CameraMode::Cockpit);
    let frame = |s: &mut FlightSession, look: bool, first: bool, px: f32| {
        let mut keys = no_keys();
        keys.held[ButtonAction::FreeLook.index()] = look;
        keys.pressed[ButtonAction::FreeLook.index()] = first;
        keys.mouse_look_px[0] = px;
        s.step_pointer(&keys, FRAME_S);
        s.camera.apply_input(&keys, FRAME_S);
        s.take_mouse(&keys, FRAME_S);
        s.build_scene(&terrain, &FreeCamera::default_start(), 1280, 720, FRAME_S);
        s.note.is_some_and(|n| n.0.starts_with("VIEW STAYS"))
    };
    let seconds = |s: f64| (s / FRAME_S) as u32;
    // Before the view is turned a click means nothing to it.
    s.push_control(Push::Next);
    assert!(!frame(&mut s, false, false, 0.0));
    frame(&mut s, true, true, 0.0);
    (0..60).for_each(|_| _ = frame(&mut s, true, false, 5.0));
    (0..seconds(4.0)).for_each(|_| assert!(!frame(&mut s, false, false, 0.0)));
    s.push_control(Push::Next);
    assert!(frame(&mut s, false, false, 0.0), "a click over no switch");
    // Clicks without end bring it back once every three seconds.
    let mut shown_at = Vec::new();
    let mut was = true;
    for k in 0..seconds(6.5) {
        s.push_control(Push::Next);
        let is = frame(&mut s, false, false, 0.0);
        if is && !was {
            shown_at.push(f64::from(k) * FRAME_S);
        }
        was = is;
    }
    assert_eq!(shown_at.len(), 2, "{shown_at:?}");
    (0..seconds(4.0)).for_each(|_| _ = frame(&mut s, false, false, 0.0));
    assert!(
        (0..60).any(|_| frame(&mut s, false, false, 8.0)),
        "steering"
    );
    // Whoever does not steer by the mouse only moves the pointer.
    s.steering.mode = MouseSteering::Off;
    (0..seconds(4.0)).for_each(|_| _ = frame(&mut s, false, false, 0.0));
    assert!((0..60).all(|_| !frame(&mut s, false, false, 8.0)));
}

#[test]
fn switches_are_clicked_while_looking_round() {
    let (terrain, mut s) = mission_in("f16c", "00_handling");
    s.camera.set_mode(CameraMode::Cockpit);
    s.step_pointer(&no_keys(), FRAME_S);
    assert!(!s.pointer_free(), "the mouse steers");
    let mut keys = no_keys();
    keys.pressed[ButtonAction::FreeLook.index()] = true;
    keys.held[ButtonAction::FreeLook.index()] = true;
    let frame = |s: &mut FlightSession, keys: &ActionFrame| {
        s.step_pointer(keys, FRAME_S);
        s.camera.apply_input(keys, FRAME_S);
        s.take_mouse(keys, FRAME_S);
        s.build_scene(&terrain, &FreeCamera::default_start(), 1280, 720, FRAME_S);
        s.aim_pointer();
    };
    frame(&mut s, &keys);
    keys.pressed[ButtonAction::FreeLook.index()] = false;
    for _ in 0..60 {
        frame(&mut s, &keys);
    }
    assert!(s.pointer_free() && s.camera.uses_mouse());
    // The view stays, and so does the pointer. The mouse steers nothing.
    for _ in 0..60 {
        frame(&mut s, &no_keys());
    }
    assert!(s.pointer_free() && !s.camera.uses_mouse());
    assert!(!s.steering.uses_mouse());
    keys.pressed[ButtonAction::FreeLook.index()] = true;
    frame(&mut s, &keys);
    frame(&mut s, &no_keys());
    frame(&mut s, &no_keys());
    assert!(!s.pointer_free() && s.steering.uses_mouse());
}

/// Clicks a button and lets the jet take it in.
fn tap(s: &mut FlightSession, terrain: &Terrain, role: Role) {
    let mut places = s.places();
    click_role(&mut s.cockpit, role, &mut places);
    s.take_places(&places);
    s.step_sim(terrain, FRAME_S, None);
    s.cockpit.let_go();
    for _ in 0..15 {
        s.step_sim(terrain, FRAME_S, None);
    }
}

#[test]
fn the_f35a_types_channels_and_codes_on_its_glass() {
    let (terrain, mut s) = mission_in("f35a", "00_handling");
    s.cockpit = real_cockpit("f35a", &s.places());
    let key = |s: &mut FlightSession, k: Switch| tap(s, &terrain, Role::Panel(k));
    assert!(
        !s.cockpit.has(Role::Panel(Switch::Key1)),
        "not on the radar"
    );
    // Through the menu, as a pilot gets there: MENU four times, then CNI.
    for _ in 0..4 {
        tap(&mut s, &terrain, Role::Screen(0, 15));
    }
    assert!(!s.cockpit.has(Role::Panel(Switch::Key1)), "not in the menu");
    tap(&mut s, &terrain, Role::Screen(0, 11));
    assert!(s.cockpit.has(Role::Panel(Switch::Key1)));
    let lines = |s: &FlightSession| {
        let mut a = sortie_render::avionics::AvionicsState {
            page: s.page_text(),
            ..Default::default()
        };
        s.fill_pages(&mut a);
        let lines: Vec<_> = a.entry.lines.lines().map(str::to_owned).collect();
        (lines, a.entry.lit)
    };
    assert_eq!(lines(&s).0[0], "COM1   1  TOWER");
    assert_eq!(lines(&s).1, 0);

    // A digit before a page is open goes nowhere.
    key(&mut s, Switch::Key5);
    assert_eq!(s.world.nav.radios.channels, [1, 2]);
    key(&mut s, Switch::PageRadio1);
    assert_eq!(lines(&s).1, 1 << 3, "COM1 is lit");
    key(&mut s, Switch::Key1);
    key(&mut s, Switch::Key5);
    assert_eq!(lines(&s).0[1], ">CHAN 15");
    assert_eq!(s.world.nav.radios.channels, [1, 2], "not before ENT");
    key(&mut s, Switch::KeyEnter);
    assert_eq!(s.world.nav.radios.channels, [15, 2]);
    // There is no channel 99.
    key(&mut s, Switch::Key9);
    key(&mut s, Switch::Key9);
    key(&mut s, Switch::KeyEnter);
    assert_eq!(s.world.nav.radios.channels, [15, 2]);
    assert_eq!(lines(&s).0[1], ">CHAN ERROR");

    // The second code is on the next line.
    key(&mut s, Switch::PageIdentity);
    key(&mut s, Switch::DataControl);
    for k in [Switch::Key4, Switch::Key3, Switch::Key2, Switch::Key1] {
        key(&mut s, k);
    }
    key(&mut s, Switch::KeyEnter);
    assert_eq!(s.world.nav.radios.mode_3, 4321);

    // Split, the keys are smaller and elsewhere, and still work.
    tap(&mut s, &terrain, Role::Screen(0, 11));
    key(&mut s, Switch::PageRadio2);
    key(&mut s, Switch::Key7);
    key(&mut s, Switch::KeyEnter);
    assert_eq!(s.world.nav.radios.channels, [15, 7]);
}
