//! Moves every control of every jet and looks whether anything but the control
//! itself is then different.

use sortie_assets::displays::{DisplayKey, Displays};
use sortie_audio::radio::Voice;
use sortie_input::{ActionFrame, AxisAction, ButtonAction};
use sortie_render::aircraft::AircraftInstance;
use sortie_render::avionics::DisplayPage;
use sortie_render::flex::AirframeFlex;
use sortie_sim::damage::break_part;
use sortie_sim::systems::{Handling, Part, Switch};
use sortie_terrain::Terrain;

use super::FlightSession;
use super::sensors::tests::{flying, step};
use crate::cameras::{CameraMode, FreeCamera};
use crate::cockpit::{Push, Role};
use crate::input::apply_flight_axes;
use crate::start_place::StartPlace;

/// What a jet is doing when its controls are moved.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Situation {
    /// In the air by day, armed, a stranger ahead.
    Air,
    /// The same with a target locked and the gear down.
    Low,
    /// In the air with much broken.
    Broken,
    /// High, where the air is thin.
    High,
    /// In the air, a number half typed.
    Typing,
    /// On the stand with everything off.
    Cold,
    /// On the stand with the battery and the starter's motor on.
    Waking,
    /// On the runway, running.
    Running,
}

impl Situation {
    const ALL: [Self; 8] = [
        Self::Air,
        Self::Low,
        Self::Broken,
        Self::High,
        Self::Typing,
        Self::Cold,
        Self::Waking,
        Self::Running,
    ];
}

/// All that a pilot sees, hears or feels of the jet, but not where the
/// controls stand.
fn seen(s: &mut FlightSession, terrain: &Terrain) -> String {
    let scene = s.build_scene(terrain, &FreeCamera::default_start(), 640, 360, 0.0);
    let c = scene.cockpit.expect("seen from the seat");
    let bend = |mut a: AircraftInstance| {
        a.anim.flex = AirframeFlex::default();
        a
    };
    let jets: Vec<_> = scene.aircraft.into_iter().map(bend).collect();
    let me = s.world.player();
    // The lever as a key moves it.
    let mut lever = s.inputs;
    let keys = ActionFrame {
        axes: [0.0; AxisAction::COUNT],
        mouse_look_px: [0.0; 2],
        stick_moved: false,
        throttle: lever.throttle - 0.01,
        held: [false; ButtonAction::COUNT],
        pressed: [false; ButtonAction::COUNT],
    };
    apply_flight_axes(&keys, &mut lever);
    let heard = Voice::ALL.map(|v| s.radio_loudness(v));
    format!(
        "{:?}\n{:?}\n{:?}\n{:?}\n{:?}\n{:?}\n{:?}\n{:?}\n{:?}\n{:?}",
        (c.hud, c.avionics, c.lights, heard),
        me.state,
        me.damage,
        s.frame_events,
        jets,
        s.world.nav,
        s.page_text(),
        s.kit,
        (lever.throttle, s.hud_knob()),
        s.audio_frame(false).pilot.suit
    )
}

fn enter(jet: &str, now: Situation) -> (Terrain, FlightSession) {
    let (terrain, mut s) = flying(jet);
    let place = match now {
        Situation::Cold | Situation::Waking => StartPlace::Parked,
        Situation::Running => StartPlace::Runway,
        _ => StartPlace::Air,
    };
    s.start_free_flight(place, &terrain);
    s.camera.mode = CameraMode::Cockpit;
    s.handling = Handling::Full;
    let mut other = s.world.player().state;
    let ahead = other.att * glam::DVec3::X;
    other.pos_ned_m += ahead * 9_000.0;
    match now {
        Situation::Low => {
            s.inputs.gear_down = true;
            s.master_arm = true;
        }
        Situation::Broken => {
            let me = s.world.player_mut();
            for part in Part::all(&me.airframe.spec.systems).into_iter().step_by(3) {
                break_part(part, &mut me.state, &mut me.damage);
            }
        }
        Situation::Waking => {
            for on in [Switch::Battery, Switch::Apu] {
                s.inputs.panel.turn(on, true);
            }
        }
        Situation::High => {
            s.world.player_mut().state.pos_ned_m.z = -13_000.0;
        }
        _ => {}
    }
    if place == StartPlace::Air {
        let at = other.pos_ned_m;
        s.world.spawn_ai("Stranger", false, other, at);
        s.inputs.throttle = 0.7;
    }
    step(&mut s, &terrain, 30);
    if now == Situation::Typing {
        // The page of the steerpoint, whichever jet has a key for it.
        for key in [Switch::SideLeft1, Switch::Key1] {
            s.inputs.panel.turn(key, true);
            step(&mut s, &terrain, 3);
            s.inputs.panel.turn(key, false);
            step(&mut s, &terrain, 30);
        }
    }
    (terrain, s)
}

fn is_beside(role: Role, side: usize) -> bool {
    match role {
        Role::Screen(of, _) | Role::Page(of, _) => of == side,
        // They work what a camera shows.
        Role::Camera(_) | Role::Panel(Switch::LaserArm) => side == 0,
        Role::Panel(s) => side == 0 && s.id().starts_with("camera_"),
        _ => false,
    }
}

/// The control that must be on before this one has a meaning.
fn needs(id: &str) -> Option<&'static str> {
    Some(match id {
        "hud_reticle" => "hud_reticle_mode",
        "hud_raster_contrast" => "hud_raster_brightness",
        // Both hear the tower, and the louder one counts.
        "radio_1_volume" => "radio_2_volume",
        "recorder_rate" | "telemetry_strain" => "recorder_run",
        "camera_rate" => "camera_nozzle",
        _ => return None,
    })
}

/// The controls of a jet that change nothing in this situation, whatever stop
/// they are put to.
fn idle(jet: &str, now: Situation, left: Vec<(usize, Role)>) -> Vec<(usize, Role)> {
    let (terrain, mut s) = enter(jet, now);
    let ids: Vec<String> = (0..s.cockpit.len())
        .map(|i| s.cockpit.id(i).to_owned())
        .collect();
    let kept = (
        s.world.clone(),
        s.inputs,
        s.cockpit.clone(),
        s.camera.clone(),
    );
    let clocks = (s.accumulator_s, s.mission_eval_accum_s, s.time_s);
    let kept_s = (
        s.hud_mode,
        s.master_arm,
        s.locked_target_id,
        s.kit.clone(),
        clocks,
    );
    let felt = (s.rush, s.tremor.clone(), s.body.clone(), s.shaking);
    let (trouble, ground) = (s.trouble, s.ground.clone());
    let key_of = |side: usize, what: fn(DisplayKey) -> bool| {
        (0..ids.len()).find(|&i| match s.cockpit.role(i) {
            Role::Screen(of, number) => of == side && does(s.cockpit.displays(), number, what),
            _ => false,
        })
    };
    let menu_keys: [_; 4] =
        std::array::from_fn(|side| key_of(side, |k| matches!(k, DisplayKey::Menu(_))));
    // One camera runs. The others show once it is off, and the key for the next
    // one needs a second.
    let cameras =
        ["camera_canard", "camera_nozzle"].map(|camera| ids.iter().position(|id| id == camera));
    let mut run = |first: Option<usize>,
                   work: Option<(usize, Push, usize)>,
                   page: Option<(usize, DisplayPage)>| {
        s.world = kept.0.clone();
        s.inputs = kept.1;
        s.cockpit = kept.2.clone();
        s.camera = kept.3.clone();
        s.trouble = trouble;
        s.ground = ground.clone();
        (s.hud_mode, s.master_arm, s.locked_target_id) = (kept_s.0, kept_s.1, kept_s.2);
        s.kit = kept_s.3.clone();
        (s.accumulator_s, s.mission_eval_accum_s, s.time_s) = kept_s.4;
        (s.rush, s.tremor, s.body, s.shaking) = felt.clone();
        if let Some((side, page)) = page {
            s.cockpit.open_page(side, page);
        }
        let mut p = s.places();
        if let Some(i) = first {
            s.cockpit.work_at(i, Push::Next, &mut p);
            if cameras.contains(&first) {
                s.put(&p);
                s.count_cameras();
                p = s.places();
            }
        }
        if let Some((i, push, times)) = work {
            for _ in 0..times {
                s.cockpit.work_at(i, push, &mut p);
            }
        }
        s.put(&p);
        // Some things last only as long as the button is down.
        let mut all = seen(&mut s, &terrain);
        s.cockpit.let_go();
        step(&mut s, &terrain, 2);
        all += &seen(&mut s, &terrain);
        // Beacons send their letters now and then.
        let mut letters = 0.0f32;
        for _ in 0..28 {
            step(&mut s, &terrain, 1);
            letters = letters.max(s.beacon_loudness());
        }
        all + &seen(&mut s, &terrain) + &format!(", {letters}")
    };
    let alone = run(None, None, None);
    let again = run(None, None, None);
    let differs = alone.split(", ").zip(again.split(", "));
    let differs: Vec<_> = differs.filter(|(a, b)| a != b).take(9).collect();
    assert!(differs.is_empty(), "{jet} {now:?} by itself: {differs:?}");
    let mut left: Vec<_> = left
        .into_iter()
        .filter(|&(i, _)| {
            let first = needs(ids[i].as_str()).and_then(|n| ids.iter().position(|id| id == n));
            let alone = if first.is_some() {
                run(first, None, None)
            } else {
                alone.clone()
            };
            let ways = [1, 2, 3, 4, 5].map(|n| [(Push::Next, n), (Push::Back, n)]);
            ways.as_flattened()
                .iter()
                .all(|&(push, n)| run(first, Some((i, push, n)), None) == alone)
        })
        .collect();
    // The buttons beside a screen mean something else on each page, and again
    // while its menu is open.
    if now == Situation::Air {
        for page in DisplayPage::ALL {
            for (side, &menu_key) in menu_keys.iter().enumerate() {
                if !left.iter().any(|&(_, r)| is_beside(r, side)) {
                    continue;
                }
                let shown = Some((side, page));
                let mut firsts = vec![None, menu_key];
                if page == DisplayPage::Sensor {
                    firsts.extend(cameras);
                }
                firsts.dedup();
                for first in firsts {
                    let alone = run(first, None, shown);
                    left.retain(|&(i, r)| {
                        !is_beside(r, side) || run(first, Some((i, Push::Next, 1)), shown) == alone
                    });
                }
            }
        }
    }
    left
}

/// Hears only warships; `systems::defence` tests it.
const SHIPS: &str = "rwr_ship";

/// Whether button `number` beside a screen does this on some page or menu.
fn does(displays: &Displays, number: usize, what: fn(DisplayKey) -> bool) -> bool {
    let menus = displays.menus.iter().flatten();
    let mut keys = displays.frame.iter().chain(&displays.tools).chain(menus);
    keys.any(|k| k.0 == number && what(k.1))
}

#[test]
fn every_control_of_every_jet_changes_something() {
    let left: Vec<String> = std::thread::scope(|scope| {
        let jets: Vec<_> = crate::jets::JETS
            .iter()
            .map(|jet| {
                scope.spawn(move || {
                    let (_, s) = flying(jet);
                    let all = (0..s.cockpit.len()).map(|i| (i, s.cockpit.role(i)));
                    let mut left: Vec<_> = all
                        .filter(|(i, r)| *r != Role::Cover && s.cockpit.id(*i) != SHIPS)
                        .collect();
                    for now in Situation::ALL {
                        left = idle(jet, now, left);
                    }
                    // A button that no page and no menu names, whatever else
                    // may differ between two runs.
                    for i in 0..s.cockpit.len() {
                        let role = s.cockpit.role(i);
                        if let Role::Screen(_, number) = role
                            && !does(s.cockpit.displays(), number, |_| true)
                            && !left.contains(&(i, role))
                        {
                            left.push((i, role));
                        }
                    }
                    let name = |(i, _): (usize, Role)| format!("{jet} {}", s.cockpit.id(i));
                    left.into_iter().map(name).collect::<Vec<_>>()
                })
            })
            .collect();
        jets.into_iter()
            .flat_map(|j| j.join().expect("jet"))
            .collect()
    });
    assert!(left.is_empty(), "{left:#?}");
}
