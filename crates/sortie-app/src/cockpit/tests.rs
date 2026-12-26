use glam::Vec3;
use sortie_core::ramp::LandingLight;
use sortie_sim::systems::{Panel, StarterOrder, Switch};

use super::pointing::tests::eye;
use super::*;

fn control(id: &str, kind: ControlKind, stops: &[(&str, f32)]) -> Control {
    Control {
        id: id.to_owned(),
        label: id.to_uppercase(),
        kind,
        axis: [1.0, 0.0, 0.0],
        stops: stops.iter().map(|(n, p)| ((*n).to_owned(), *p)).collect(),
        spring_back: false,
        guard: None,
        radius_m: 0.012,
        simulated: true,
    }
}

/// A made-up panel with every kind of control, side by side.
fn panel() -> Arc<Fittings> {
    let onoff = [("off", 0.0), ("on", 0.6)];
    let button = |id: &str| Control {
        spring_back: true,
        ..control(id, ControlKind::Button, &[("out", 0.0), ("in", 0.003)])
    };
    let toggle = |id: &str| control(id, ControlKind::Toggle, &onoff);
    let mut controls = vec![
        toggle("battery"),
        toggle("generator"),
        Control {
            spring_back: true,
            ..toggle("starter")
        },
        control(
            "fuel_cutoff",
            ControlKind::Lever,
            &[("cut off", 0.0), ("idle", 0.5)],
        ),
        control(
            "parking_brake",
            ControlKind::Toggle,
            &[("off", 0.0), ("set", 0.6)],
        ),
        control(
            "gear_handle",
            ControlKind::Lever,
            &[("up", -0.4), ("down", 0.4)],
        ),
        control(
            "canopy_switch",
            ControlKind::Toggle,
            &[("close", 0.0), ("open", 0.6)],
        ),
        toggle("master_arm"),
        Control {
            guard: Some("fcs_mode_guard".to_owned()),
            ..control(
                "fcs_mode",
                ControlKind::Toggle,
                &[("normal", 0.0), ("direct", 0.6)],
            )
        },
        Control {
            simulated: false,
            ..control(
                "fcs_mode_guard",
                ControlKind::Guard,
                &[("closed", 0.0), ("open", 1.4)],
            )
        },
        toggle("lights_exterior"),
        control(
            "lights_landing",
            ControlKind::Toggle,
            &[("off", 0.0), ("taxi", 0.3), ("landing", 0.6)],
        ),
        control(
            "lights_panel",
            ControlKind::Knob,
            &[("min", 0.0), ("max", 4.0)],
        ),
        button("caution_reset"),
        button("weapon_mode"),
        button("flare"),
        Control {
            simulated: false,
            ..toggle("fuel_transfer")
        },
        Control {
            simulated: false,
            spring_back: true,
            ..control(
                "ufc_weather",
                ControlKind::Toggle,
                &[("middle", 0.0), ("up", -0.2), ("down", 0.2)],
            )
        },
    ];
    controls.extend((11..=20).map(|k| button(&format!("osb_R_{k}"))));
    let sites = (0..controls.len())
        .map(|i| {
            let (x, y) = ((i % 6) as f32 * 0.04 - 0.1, (i / 6) as f32 * 0.04);
            Some(ControlSite {
                centre_m: Vec3::new(-x, y - 0.35, 0.6),
                radius_m: 0.012,
            })
        })
        .collect::<Vec<_>>();
    let displays = Displays::load(&aircraft_dir("f22a")).expect("displays.ron");
    let fittings = Fittings {
        controls,
        sites,
        displays,
    };
    Arc::new(fittings)
}

struct Seat {
    cockpit: Cockpit,
    places: Places,
}

impl Seat {
    fn new() -> Self {
        let places = Places::parked();
        Self {
            cockpit: Cockpit::new(panel(), &places),
            places,
        }
    }

    fn find(&self, id: &str) -> usize {
        self.cockpit.fittings.find(id).expect("on the panel")
    }

    /// Points at a control where it is on the screen and pushes it.
    fn push(&mut self, id: &str, push: Push) {
        let (i, eye) = (self.find(id), eye(0.0, -0.4));
        let site = self.cockpit.fittings.sites[i].expect("in the model");
        let at = eye.project(&site).expect("ahead").at;
        self.cockpit.point(Some(&eye), Some(at));
        self.cockpit.push(push, &mut self.places);
        self.cockpit.let_go();
    }

    fn click(&mut self, id: &str) {
        self.push(id, Push::Next);
    }

    fn settle(&mut self) {
        for _ in 0..30 {
            self.cockpit
                .step(&self.places, PanelPower::FULL, 1.0 / 60.0);
        }
    }

    fn drawn(&self, id: &str) -> f32 {
        self.cockpit.shown()[self.find(id)]
    }

    fn label(&self, id: &str) -> String {
        self.cockpit.state(self.find(id), &self.places)
    }
}

#[test]
fn a_parked_panel_stands_where_a_crew_leaves_it() {
    let seat = Seat::new();
    let stands = |id: &str, stop: &str| {
        let c = seat.cockpit.control(seat.find(id));
        let at = c.stops.iter().find(|s| s.0 == stop).expect("a stop").1;
        assert_eq!(seat.drawn(id), at, "{id}");
    };
    for (id, stop) in [
        ("battery", "off"),
        ("fuel_cutoff", "cut off"),
        ("parking_brake", "set"),
        ("gear_handle", "down"),
        ("canopy_switch", "open"),
        ("fcs_mode_guard", "closed"),
        ("lights_panel", "max"),
        ("fuel_transfer", "off"),
    ] {
        stands(id, stop);
    }
}

#[test]
fn every_switch_sets_its_system_and_turns() {
    let mut seat = Seat::new();
    for id in [
        "battery",
        "generator",
        "fuel_cutoff",
        "parking_brake",
        "gear_handle",
        "canopy_switch",
        "master_arm",
        "lights_exterior",
    ] {
        let (was, stood) = (seat.places, seat.drawn(id));
        seat.click(id);
        assert_ne!(seat.places, was, "{id}");
        seat.settle();
        assert_ne!(seat.drawn(id), stood, "{id}");
        seat.click(id);
        assert_eq!(seat.places, was, "{id} goes back");
        seat.cockpit.take_moved();
        seat.click(id);
        assert!(seat.cockpit.take_moved().is_some(), "{id} is heard");
    }
    let mut ready = Panel::default();
    ready.set_landing_light(LandingLight::Off);
    ready.turn(Switch::Chocks, true);
    ready.turn(Switch::Fuel2, false);
    // The panel has none of the helper's switches.
    let mut worked = seat.places.panel;
    worked.forget(|_| false);
    assert_eq!(worked, ready);
    assert!(!seat.places.gear_down && !seat.places.canopy_open && seat.places.master_arm);
}

#[test]
fn the_starter_is_held_while_it_turns_the_engine() {
    let mut seat = Seat::new();
    seat.click("starter");
    assert_eq!(seat.places.panel.starter(0), StarterOrder::Start);
    seat.places.cranking = Some(0);
    seat.settle();
    assert!(seat.drawn("starter") > 0.5);
    seat.click("starter");
    assert_eq!(seat.places.panel.starter(0), StarterOrder::Stop);
    seat.places.cranking = None;
    seat.settle();
    assert_eq!(seat.drawn("starter"), 0.0);
}

#[test]
fn a_covered_switch_needs_its_cover_open() {
    let mut seat = Seat::new();
    seat.click("fcs_mode");
    assert!(!seat.places.direct_law, "the first click opens the cover");
    seat.click("fcs_mode");
    assert!(seat.places.direct_law);
    // Shutting the cover puts the switch back.
    let cover = seat.find("fcs_mode_guard");
    seat.cockpit.work(cover, Push::Next, &mut seat.places);
    assert!(!seat.places.direct_law);
    assert!(seat.cockpit.shut_cover(seat.find("fcs_mode")).is_some());
}

#[test]
fn the_wheel_stops_at_the_ends_and_a_click_goes_round() {
    let mut seat = Seat::new();
    for (push, light) in [
        (Push::Down, LandingLight::Off),
        (Push::Up, LandingLight::Taxi),
        (Push::Up, LandingLight::Landing),
        (Push::Up, LandingLight::Landing),
        (Push::Next, LandingLight::Off),
        (Push::Back, LandingLight::Landing),
        (Push::Back, LandingLight::Taxi),
    ] {
        seat.push("lights_landing", push);
        assert_eq!(seat.places.panel.landing_light(), light, "{push:?}");
    }
    assert_eq!(seat.label("lights_landing"), "Taxi");
    assert_eq!(seat.places.panel.knob(Switch::PanelLight), 1.0);
    seat.push("lights_panel", Push::Down);
    assert_eq!(seat.places.panel.knob(Switch::PanelLight), 0.9);
    assert_eq!(seat.label("lights_panel"), "90%");
    seat.settle();
    assert!((seat.drawn("lights_panel") - 3.6).abs() < 1e-5);
}

#[test]
fn the_buttons_of_a_screen_pick_its_page() {
    let mut seat = Seat::new();
    let page = |s: &Seat, side: usize| s.cockpit.views(s.places.weapon, true)[side].page;
    assert_eq!(page(&seat, 1), DisplayPage::Engine);
    seat.click("osb_R_15");
    assert_eq!(page(&seat, 1), DisplayPage::Radar);
    assert_eq!(seat.label("osb_R_16"), "Not used on this page");
    seat.click("osb_R_13");
    assert!(seat.cockpit.views(HudMode::Nav, true)[1].menu);
    seat.click("osb_R_17");
    assert_eq!(page(&seat, 1), DisplayPage::Fuel);
    seat.click("osb_R_11");
    assert_eq!(
        [page(&seat, 0), page(&seat, 1)],
        [DisplayPage::Fuel, DisplayPage::Radar]
    );
    // A new weapon brings its own page up.
    seat.click("weapon_mode");
    assert_eq!(seat.places.weapon, HudMode::Gun);
    seat.settle();
    assert_eq!(page(&seat, 1), DisplayPage::Stores);
    seat.push("weapon_mode", Push::Back);
    assert_eq!(seat.places.weapon, HudMode::Nav);
}

#[test]
fn a_seen_caution_stays_quiet_until_it_is_new() {
    let mut seat = Seat::new();
    assert!(seat.cockpit.caution(0b01));
    seat.click("caution_reset");
    assert!(!seat.cockpit.caution(0b01));
    assert!(seat.cockpit.caution(0b11), "another one");
    seat.click("caution_reset");
    assert!(!seat.cockpit.caution(0));
    assert!(seat.cockpit.caution(0b01), "it came back");
}

#[test]
fn holding_the_caution_reset_tests_the_lamps() {
    let mut seat = Seat::new();
    seat.click("caution_reset");
    let i = seat.find("caution_reset");
    seat.settle();
    assert!(!seat.cockpit.lamp_test());
    seat.cockpit.hovered = Some(i);
    seat.cockpit.push(Push::Next, &mut seat.places);
    for _ in 0..60 {
        seat.cockpit
            .step(&seat.places, PanelPower::FULL, 1.0 / 60.0);
    }
    assert!(seat.cockpit.lamp_test());
    seat.cockpit.let_go();
    assert!(!seat.cockpit.lamp_test());
}

#[test]
fn nothing_pretends_to_work() {
    let mut seat = Seat::new();
    let was = seat.places;
    seat.click("fuel_transfer");
    seat.settle();
    assert!(seat.places == was && seat.drawn("fuel_transfer") > 0.5);
    assert_eq!(seat.label("fuel_transfer"), "Not simulated");
    // A server runs the systems of an online jet.
    seat.places.online = true;
    seat.click("battery");
    assert!(!seat.places.panel.on(Switch::Battery));
    assert_eq!(seat.label("battery"), "Not available online");
    seat.click("gear_handle");
    assert!(!seat.places.gear_down);
    // The brake holds the jet while the crew fills it.
    let set = seat.places.panel.on(Switch::ParkingBrake);
    seat.click("parking_brake");
    assert_ne!(seat.places.panel.on(Switch::ParkingBrake), set);
}

#[test]
fn the_screens_test_themselves_when_power_comes() {
    let mut seat = Seat::new();
    assert_eq!(seat.cockpit.booting(), None, "a flight begins with them on");
    seat.cockpit.step(&seat.places, PanelPower::BATTERY, 0.1);
    assert_eq!(seat.cockpit.booting(), Some(0.0));
    seat.settle();
    assert!(seat.cockpit.booting().is_some_and(|b| b > 0.05 && b < 0.2));
    for _ in 0..12 {
        seat.settle();
    }
    assert_eq!(seat.cockpit.booting(), None);
}

#[test]
fn a_rocker_springs_back_from_both_sides() {
    let mut seat = Seat::new();
    for (push, side) in [(Push::Next, -1.0), (Push::Back, 1.0)] {
        seat.push("ufc_weather", push);
        for _ in 0..6 {
            seat.cockpit
                .step(&seat.places, PanelPower::FULL, 1.0 / 60.0);
        }
        assert!(seat.drawn("ufc_weather") * side > 0.05, "{push:?}");
        seat.settle();
        assert_eq!(seat.drawn("ufc_weather"), 0.0);
    }
}

/// The real lists: every control has its job, and every switch that sets
/// something stands elsewhere once it is set.
fn aircraft_dir(jet: &str) -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../data/aircraft")
        .join(jet)
}

/// The real panel of a jet and the switches its model has.
fn real(jet: &str, tier: &str) -> (Arc<Fittings>, Vec<String>) {
    let dir = aircraft_dir(jet);
    let list = sortie_assets::CockpitControls::load(&dir).expect("valid");
    let model = sortie_assets::load_glb(&dir.join(format!("{jet}_cockpit_{tier}.glb")));
    let model = model.expect("cockpit");
    let nodes = model.nodes.iter().map(|n| n.name.clone());
    let nodes = nodes.filter(|n| n.starts_with("ctl_")).collect();
    let fittings = Fittings::new(
        list.iter().cloned().collect(),
        &model,
        Displays::load(&dir).expect("displays.ron"),
    );
    (Arc::new(fittings), nodes)
}

/// The panel of a jet, ready for a flight.
pub fn real_cockpit(jet: &str, places: &Places) -> Cockpit {
    Cockpit::new(real(jet, "potato").0, places)
}

/// Looks at control `i`, points at it and clicks, as a player would.
fn click_at(cockpit: &mut Cockpit, i: usize, places: &mut Places) {
    let site = cockpit.fittings.sites[i].expect("in the model");
    let to = site.centre_m;
    let eye = eye(-to.x.atan2(to.z), (to.y / to.length()).asin());
    let at = eye.project(&site).expect("ahead").at;
    cockpit.point(Some(&eye), Some(at));
    cockpit.push(Push::Next, places);
}

/// Clicks the switch for `role`, after its cover if that is shut.
pub fn click_role(cockpit: &mut Cockpit, role: Role, places: &mut Places) {
    let i = cockpit.roles.iter().position(|r| *r == role);
    let i = i.expect("every jet has it");
    if cockpit.shut_cover(i).is_some() {
        click_at(cockpit, i, places);
        cockpit.let_go();
    }
    click_at(cockpit, i, places);
}

#[test]
fn every_switch_of_every_jet_is_in_the_model_and_can_be_pointed_at() {
    for (jet, tier) in crate::jets::JETS
        .iter()
        .flat_map(|j| [(*j, "high"), (*j, "potato")])
    {
        let (fittings, nodes) = real(jet, tier);
        for node in &nodes {
            let listed = fittings.controls.iter().any(|c| c.node_name() == *node);
            assert!(listed, "{jet} {tier}: {node} is not in the list");
        }
        let mut places = Places::parked();
        let mut cockpit = Cockpit::new(Arc::clone(&fittings), &places);
        // Open covers, so that each switch below can be reached.
        for i in 0..fittings.controls.len() {
            cockpit.own[i] = usize::from(fittings.controls[i].kind == ControlKind::Guard);
        }
        let mut hidden = Vec::new();
        for (i, c) in fittings.controls.iter().enumerate() {
            assert!(fittings.sites[i].is_some(), "{jet} {tier}: {}", c.id);
            let own = cockpit.own.clone();
            click_at(&mut cockpit, i, &mut places);
            if cockpit.hovered != Some(i) && c.kind != ControlKind::Guard {
                hidden.push(c.id.clone());
            }
            cockpit.own = own;
            cockpit.let_go();
        }
        assert!(hidden.is_empty(), "{jet} {tier}: {hidden:?}");
    }
}

#[test]
fn every_jets_list_is_understood() {
    for jet in crate::jets::JETS {
        let list = sortie_assets::CockpitControls::load(&aircraft_dir(jet)).expect("valid");
        for c in list.iter() {
            let role = Role::of(c);
            assert_eq!(
                role == Role::Inert,
                !c.simulated && c.kind != ControlKind::Guard,
                "{jet}: {}",
                c.id
            );
            let mut p = Places::parked();
            if let Role::Panel(s) = role
                && !s.is_knob()
            {
                for (name, _) in &c.stops {
                    assert!(s.at_stop(name).is_some(), "{jet}: {} {name}", c.id);
                }
            }
            let Some(on) = role.is_on(&p) else { continue };
            let was = role.stop(c, rests(c, role), &p);
            role.switch(&mut p, !on);
            p.cranking = (0..2).find(|&s| p.panel.starter(s) == StarterOrder::Start);
            assert_ne!(role.stop(c, rests(c, role), &p), was, "{jet}: {}", c.id);
        }
    }
}

#[test]
fn every_switch_of_every_jet_has_a_stop_for_flight_and_for_the_stand() {
    for jet in crate::jets::JETS {
        let cockpit = real_cockpit(jet, &Places::parked());
        for (c, role) in cockpit.fittings.controls.iter().zip(&cockpit.roles) {
            let Role::Panel(s) = *role else {
                continue;
            };
            assert_eq!(c.spring_back, s.springs(), "{jet}: {}", c.id);
            if s.is_knob() || unmarked(s, c).is_some() {
                continue;
            }
            for panel in [Panel::parked(), Panel::default()] {
                let at = panel.at(s);
                let stops = |name: &str| s.at_stop(name) == Some(at);
                assert!(
                    c.stops.iter().any(|n| stops(&n.0)),
                    "{jet}: {} at {at}",
                    c.id
                );
            }
            let known = c.stops.iter().all(|n| s.at_stop(&n.0).is_some());
            assert!(known, "{jet}: {}", c.id);
        }
    }
}

#[test]
fn the_test_button_lights_the_lamps_while_it_is_held() {
    let places = Places::parked();
    let mut cockpit = real_cockpit("f16c", &places);
    let i = cockpit.fittings.find("lamp_test").expect("there");
    assert!(!cockpit.lamp_test());
    cockpit.held = Some((i, 0.0));
    assert!(cockpit.lamp_test());
    let mut panel = places.panel;
    cockpit.hold(&mut panel);
    assert!(panel.on(Switch::LampTest));
}

#[test]
fn only_a_jet_with_a_knob_for_them_lights_its_keys_apart() {
    let pad = |jet| {
        let cockpit = real_cockpit(jet, &Places::parked());
        cockpit.lights(&Panel::default()).key_pad
    };
    assert_eq!(pad("f16c"), [0.0; 4]);
    let [x, y, w, h] = pad("f22a");
    assert!(x.abs() < 0.1 && y < 0.0 && w > 0.03 && w < 0.2 && h > 0.02 && h < 0.2);
}

#[test]
fn every_control_can_be_turned_all_the_way_round() {
    for jet in crate::jets::JETS {
        let (fittings, _) = real(jet, "potato");
        let mut places = Places::parked();
        let mut cockpit = Cockpit::new(Arc::clone(&fittings), &places);
        for i in 0..fittings.controls.len() {
            cockpit.own[i] = usize::from(fittings.controls[i].kind == ControlKind::Guard);
        }
        for (i, c) in fittings.controls.iter().enumerate() {
            for push in [Push::Next, Push::Back, Push::Up, Push::Down] {
                for _ in 0..13 {
                    cockpit.work(i, push, &mut places);
                    let label = cockpit.state(i, &places);
                    assert!(!label.is_empty(), "{jet}: {}", c.id);
                }
            }
        }
    }
}

/// Every button of every screen changes what the screen shows or has no label.
#[test]
fn every_button_of_every_screen_does_what_its_label_says() {
    for jet in crate::jets::JETS {
        let mut places = Places::parked();
        places.carries = [true; 2];
        places.armed = jet != "xf15";
        let fresh = real_cockpit(jet, &places);
        let buttons: Vec<_> = (fresh.roles.iter().enumerate())
            .filter_map(|(i, r)| match r {
                Role::Screen(side, number) => Some((i, *side, *number)),
                _ => None,
            })
            .collect();
        assert!(buttons.len() >= 10, "{jet}");
        let mut opened = Vec::new();
        // Each page, and each menu, on every screen.
        let mut states = vec![fresh.clone()];
        let mut done = 0;
        while done < states.len() {
            let state = states[done].clone();
            done += 1;
            for &(i, side, number) in &buttons {
                let mut cockpit = state.clone();
                let mut after = places;
                let before = cockpit.views(places.weapon, places.armed);
                cockpit.work(i, Push::Next, &mut after);
                let now = cockpit.views(after.weapon, after.armed);
                let label = before[side].labels[number - 1].as_str();
                let changed = now != before
                    || after.weapon != places.weapon
                    || after.panel != places.panel
                    || cockpit.camera() != state.camera();
                // The page that is there already stays.
                let same = before[side].boxed == Some(number as u8 - 1);
                if label.is_empty() {
                    assert!(!changed, "{jet}: {side} {number} does something");
                } else {
                    // At the end of a list or of the ranges, and with the
                    // same page on both screens, there is nothing to do.
                    let ends = ["+", "-", "<", ">", "TGT"].contains(&label)
                        || label == "SWAP" && before[0].page == before[1].page;
                    assert!(changed || same || ends, "{jet}: {side} {number} {label}");
                }
                if now[side].page != before[side].page {
                    opened.push((side, now[side].page));
                }
                let new = |s: &Cockpit| {
                    let v = s.views(places.weapon, places.armed);
                    (v[side].page, v[side].labels, v[side].parts.map(|p| p.1))
                };
                let known = states.iter().any(|s| new(s) == new(&cockpit));
                if !known && states.len() < 600 {
                    states.push(cockpit);
                }
            }
        }
        for &(_, side, _) in &buttons {
            let pages = &fresh.fittings.displays.names;
            for (page, name) in pages {
                let start = fresh.views(places.weapon, places.armed)[side].page == *page;
                let there = start || opened.contains(&(side, *page));
                assert!(there, "{jet}: no way to {name} on screen {side}");
            }
        }
    }
}

#[test]
fn rockers_and_hud_switches_change_what_is_seen() {
    let places = Places::parked();
    let work = |c: &mut Cockpit, id: &str, push: Push| {
        let i = c.fittings.find(id).unwrap_or_else(|| panic!("{id}"));
        c.work(i, push, &mut places.clone());
    };
    let mut c = real_cockpit("fa18c", &places);
    for (id, side) in [("screen_L", 0), ("screen_R", 1), ("screen_lower", 3)] {
        for (what, usual) in [
            ("brightness", 1.0),
            ("contrast", 0.5),
            ("symbols", 1.0),
            ("gain", 0.5),
        ] {
            let id = format!("{id}_{what}");
            let tune = |c: &Cockpit| {
                let t = c.views(HudMode::Nav, true)[side].tune;
                match what {
                    "brightness" => t.brightness,
                    "contrast" => t.contrast,
                    "symbols" => t.symbols,
                    _ => t.gain,
                }
            };
            assert_eq!(tune(&c), usual, "{id}");
            work(&mut c, &id, Push::Down);
            assert!(tune(&c) < usual, "{id}");
            work(&mut c, &id, Push::Up);
            assert!((tune(&c) - usual).abs() < 1e-6, "{id}");
        }
    }
    let mut c = real_cockpit("f16c", &places);
    assert_eq!(c.look(Look::Attitude), Some(("up", 0.5)));
    work(&mut c, "hud_attitude", Push::Next);
    assert_eq!(c.look(Look::Attitude).map(|l| l.0), Some("down"));
    assert_eq!(c.look(Look::Data).map(|l| l.0), Some("down"));
    assert_eq!(c.brightness(&places.panel).threats, 1.0);
    work(&mut c, "rwr_brightness", Push::Down);
    assert!(c.brightness(&places.panel).threats < 1.0);
    assert!(real_cockpit("f15c", &places).look(Look::Data).is_none());
}
