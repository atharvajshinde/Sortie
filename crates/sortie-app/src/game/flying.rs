//! A frame of flight: input, time and the cards on the screen.

use sdl2::keyboard::KeyboardState;
use sortie_audio::AudioEngine;
use sortie_audio::radio::Cue;
use sortie_input::{ActionFrame, ButtonAction, InputConfig};
use sortie_render::ui_overlay::UiBanner;
use sortie_script::desc::MissionKind;
use sortie_script::{MissionOutcome, MissionUpdate};
use sortie_sim::systems::Handling;
use sortie_sim::wind::Wind;

use super::{Flight, Game, Io, Launch, NOTE_S, Next, Pending, WIND_SEED};
use crate::cameras::CameraMode;
use crate::logbook::Outcome;
use crate::menu::{BindTarget, Page};
use crate::pilot::AutoLook;
use crate::radio;
use crate::session::{DueTask, FlightSession};
use crate::start_place::StartPlace;
use crate::steering::MouseSteering;
use crate::touch::{self};

impl Game {
    /// Throttle set now, which the input mapper needs for its keys.
    pub fn throttle(&self) -> f64 {
        self.flight
            .as_ref()
            .map_or(0.0, |f| f.session.inputs.throttle)
    }

    /// Flies one frame. Call only while no menu is open.
    pub fn fly(
        &mut self,
        actions: &ActionFrame,
        keys: &KeyboardState<'_>,
        io: &mut Io<'_>,
        dt_s: f64,
        demo_frame: Option<u64>,
    ) {
        // Also while a film is watched: its keys must not skip another later.
        let skips = std::mem::take(&mut self.key_pressed);
        if self.aside.is_some() {
            self.watch(actions, dt_s);
            self.move_free_camera(keys, dt_s);
            return;
        }
        let pressed = |b| actions.just_pressed(b);
        if pressed(ButtonAction::Pause) {
            self.menu.show(Page::Pause);
            return;
        }
        if pressed(ButtonAction::OpenControls) {
            self.menu.show(Page::Controls);
            return;
        }
        if let Some(s) = self.flight.as_mut().map(|f| &mut f.session)
            && s.is_filmed()
        {
            if skips && s.skip_film() {
                tracing::info!("film skipped");
            }
            self.advance(dt_s);
            return;
        }
        if pressed(ButtonAction::OpenMusic) {
            io.music.rescan();
            self.menu.show(Page::Music);
            return;
        }
        if pressed(ButtonAction::MusicPlayPause) {
            io.music.toggle(io.audio);
        }
        if pressed(ButtonAction::MusicNext) {
            io.music.next(io.audio);
        }
        if pressed(ButtonAction::MusicPrevious) {
            io.music.previous(io.audio);
        }
        let to_runway = pressed(ButtonAction::ResetRunway);
        let mut reset = to_runway || pressed(ButtonAction::ResetAirborne);
        let online = self.flies_online();
        self.show_scores = online && actions.is_held(ButtonAction::ShowScores);
        if online && pressed(ButtonAction::Chat) {
            self.menu.show(Page::Chat);
            return;
        }
        if online
            && std::mem::take(&mut reset)
            && let Some(c) = self.lobby.client()
        {
            c.respawn();
        }
        if reset {
            self.log_flight();
            let launch = self.flight.as_ref().map(|f| f.launch);
            if let Some(l) = launch.filter(|l| l.mission().is_some()) {
                // The enemies and the script start again with the jet.
                self.pending = Some(Pending {
                    next: Next::Launch(l),
                    shown: true,
                });
                return;
            }
        }
        let (Some(flight), Some((_, terrain))) = (&mut self.flight, &self.terrain) else {
            return;
        };
        if reset {
            // A new jet is a new flight in the logbook.
            flight.recorder = flight.recorder.restarted();
            flight.logged = false;
            let start = if to_runway {
                StartPlace::Runway
            } else {
                StartPlace::Air
            };
            flight.session.reset(start, terrain);
            flight.film_saved = false;
            if let Some(m) = &mut flight.film_meta {
                m.start = start;
            }
        }
        let mut save = false;
        let fl = &mut flight.session;
        fl.gun_sight = self.settings.gun_sight.hud();
        fl.hud_style = self.settings.hud_style.hud();
        fl.require_missile_lock = self.settings.require_missile_lock;
        fl.apply_switches(actions);
        fl.step_pointer(actions, dt_s);
        fl.hold_eject(actions.is_held(ButtonAction::Eject), dt_s);
        let camera_before = fl.camera.mode;
        let looked = fl.camera.free_look_on();
        fl.camera.apply_input(actions, dt_s);
        if looked && !fl.camera.free_look_on() && fl.camera.looks_round() {
            fl.say_view_stays();
        }
        if actions.just_pressed(ButtonAction::ToggleAutoLook) {
            let mode = &mut self.settings.pilot.auto_look;
            if *mode == AutoLook::Off {
                *mode = self.auto_look;
                fl.set_note("AUTO LOOK ON", NOTE_S, false);
            } else {
                self.auto_look = std::mem::replace(mode, AutoLook::Off);
                fl.set_note("AUTO LOOK OFF", NOTE_S, false);
            }
            save = true;
        }
        if fl.camera.mode == CameraMode::FreeFly {
            if camera_before != CameraMode::FreeFly {
                fl.place_free_camera(&mut self.free_cam);
            }
            let p = self.free_cam.pos_m;
            let ground = terrain.height_at(p.x, p.z);
            self.free_cam.update(keys, dt_s, ground);
        } else {
            fl.apply_action_frame(actions, terrain);
        }
        fl.steering.mode = if self.touched {
            MouseSteering::Off
        } else {
            self.settings.pilot.mouse_steering
        };
        fl.steering.speed = self.settings.pilot.steer_speed();
        if !online {
            // Online the server says how the air moves.
            fl.world.wind = Wind::new(self.settings.pilot.wind, WIND_SEED);
        }
        fl.steering.self_centre = self.settings.pilot.mouse_self_centre;
        fl.take_mouse(actions, dt_s);
        if let Some(frame) = demo_frame {
            fl.drive_combat_demo_frame(frame);
        }
        if save {
            self.save_settings();
        }
        self.advance(dt_s);
        let over = |f: &Flight| {
            let ending = &f.session.ending;
            if ending.is_running() {
                // The page waits for the end of the dark.
                ending.is_over()
            } else {
                f.session.mission_outcome() != MissionOutcome::Active
            }
        };
        if online {
            let over = (self.flight.as_ref()).is_some_and(|f| f.session.ending.is_over());
            if over
                && !std::mem::replace(&mut self.asked_again, true)
                && let Some(c) = self.lobby.client()
            {
                c.respawn();
            }
            self.asked_again &= over;
        } else if self.flight.as_ref().is_some_and(over) {
            self.debrief_s = 0.0;
            self.menu.show(Page::Debrief);
            self.log_flight();
        }
    }

    /// Moves the flight on by one frame.
    pub(super) fn advance(&mut self, dt_s: f64) {
        let (Some(flight), Some((_, terrain))) = (&mut self.flight, &self.terrain) else {
            return;
        };
        let online = flight.launch == Launch::Online;
        let fl = &mut flight.session;
        let server = if online { self.lobby.client() } else { None };
        fl.step_sim(terrain, dt_s, server);
        if online {
            if fl.new_jet {
                flight.recorder.next_aircraft();
            }
            self.lobby.read_news();
            fl.server_hit = self.lobby.take_hits();
            fl.world.player_kills += self.lobby.take_kills();
        }
        flight.recorder.observe(&fl.world);
        flight.helped |= fl.handling == Handling::Assisted;
    }

    /// Says what there is to say about the flight, and gives the subtitle.
    pub(super) fn talk(&mut self, audio: &mut AudioEngine, dt_s: f64) -> Option<String> {
        let (radio, watch) = self.radio.as_mut()?;
        let mut held = false;
        let mut training = false;
        match &self.flight {
            Some(f) if self.settings.radio_calls && self.aside.is_none() => {
                let s = &f.session;
                let online = f.launch == Launch::Online;
                let paused = self.menu.is_open() && !online;
                training = s
                    .mission
                    .as_ref()
                    .is_some_and(|m| m.desc.kind == MissionKind::Training);
                held = s.ending.is_dark() && !paused;
                // The film is without radio.
                if !paused && s.film_hush() <= 0.0 {
                    let hints = self.settings.flight_hints;
                    watch.look(
                        &s.world,
                        s.mission.as_ref(),
                        (online, s.jet_says()),
                        s.new_jet,
                        hints,
                        radio,
                    );
                }
            }
            _ => {
                watch.restart();
                radio.restart();
            }
        }
        match radio.step(dt_s, held) {
            Some(Cue::Say(words)) => {
                let voice = radio.on_air().map(|a| a.voice);
                watch.loud = (self.flight.as_ref().zip(voice))
                    .map_or(1.0, |(f, voice)| f.session.radio_loudness(voice));
                // The jet grows quieter only behind a voice that is heard.
                let words = (watch.loud >= radio::HEARD).then_some(words);
                audio.speak(words, watch.loud);
            }
            Some(Cue::Stop) => audio.speak(None, 1.0),
            None => {}
        }
        if watch.loud < radio::HEARD {
            return None;
        }
        radio::subtitle(radio, training)
    }
}

/// Cockpit switches that act when pressed.
pub(super) fn outcome(s: &FlightSession) -> Outcome {
    match s.mission_outcome() {
        MissionOutcome::Active => Outcome::Ended,
        MissionOutcome::Won => Outcome::Completed,
        MissionOutcome::Lost => Outcome::Failed,
    }
}

/// The mission's closing words; nothing while it is still running.
pub(super) fn message(s: &FlightSession) -> &str {
    s.mission_update()
        .filter(|u| u.outcome != MissionOutcome::Active)
        .map_or("", |u| u.message.as_str())
}

/// What the player presses for `b`.
fn key_name(b: ButtonAction, config: &InputConfig, touched: bool) -> Option<String> {
    let bound = || BindTarget::Button(b).current(config);
    touched.then(|| touch::name_of(b)).flatten().or_else(bound)
}

/// The line of the checklist that is due, and how to do it.
pub(super) fn start_card(due: &DueTask, config: &InputConfig, touched: bool) -> UiBanner {
    let key = |b| key_name(b, config, touched);
    let mut lines = vec![due.hint.clone()];
    if let Some(way) = due.look {
        let look = key(ButtonAction::FreeLook).unwrap_or_default();
        let look = look.replace(", ", " or ");
        lines.push(format!("Look {way} with {look}."));
    } else if due.in_reach {
        lines.push("Click the control with the ring.".to_owned());
    }
    // The brake can be released by a click too, but its key is nearer.
    if let Some((b, does)) = due.key
        && (b != ButtonAction::ParkingBrake || !due.in_reach)
        && let Some(k) = key(b)
    {
        lines.push(format!("{k}: {does}."));
    }
    UiBanner {
        header: format!("{}/{}  {}", due.number.0, due.number.1, due.title),
        lines,
        accent: due.urgent,
    }
}

/// How to get out: while the key is held too shortly, or the jet sinks.
pub(super) fn eject_card(
    s: &FlightSession,
    config: &InputConfig,
    touched: bool,
) -> Option<UiBanner> {
    let holds = s.ending.is_holding() && s.world.player().is_manned();
    if s.projector.is_some() || !(holds || s.is_sinking()) {
        return None;
    }
    let key = key_name(ButtonAction::Eject, config, touched);
    let key = key.unwrap_or_else(|| "the eject key".to_owned());
    Some(UiBanner {
        header: if holds { "Ejecting" } else { "Sinking" }.to_owned(),
        lines: vec![format!("Hold {key} to eject.")],
        accent: true,
    })
}

/// The card that also says, early in a lesson, which switches the helper
/// leaves to the pilot.
pub(super) fn with_own_switches(card: Option<UiBanner>, s: &FlightSession) -> Option<UiBanner> {
    const TOLD_S: f64 = 30.0;
    let mut card = card?;
    let helped = s.handling == Handling::Assisted && !s.own.is_empty();
    if helped && s.world.sim_time_s < TOLD_S {
        card.lines
            .push(format!("Your switches: {}.", s.own.names()));
    }
    Some(card)
}

/// The card with what is being said on the radio below it.
pub(super) fn with_subtitle(card: Option<UiBanner>, said: Option<String>) -> Option<UiBanner> {
    let Some(said) = said else { return card };
    Some(match card {
        Some(mut b) => {
            b.lines.push(said);
            b
        }
        None => UiBanner {
            header: said,
            lines: Vec::new(),
            accent: false,
        },
    })
}

pub(super) fn objective_card(update: &MissionUpdate, hints: bool) -> UiBanner {
    UiBanner {
        header: update.objective.clone(),
        lines: if hints && !update.message.is_empty() {
            vec![update.message.clone()]
        } else {
            Vec::new()
        },
        accent: update.outcome != MissionOutcome::Active,
    }
}
