//! What the game is made with, on black, shown while the game loads.

use std::time::{Duration, Instant};

use sdl2::EventPump;
use sdl2::event::Event;
use sortie_gl::GlWindow;
use sortie_input::SdlInputHub;
use sortie_render::Renderer;
use sortie_render::title_card::{ARRIVAL_S, TitleCard, ease};

use crate::AppError;
use crate::cli::Options;
use crate::pacer::Pacer;

/// Shortest time the finished card stays. Loading usually takes part of it.
const HOLD_S: f32 = 1.6;
const FADE_OUT_S: f32 = 0.6;
/// Keeps the card from running flat out where vsync is off.
const MAX_FPS: u16 = 60;

/// How the card ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ending {
    /// It ran its time, or the player skipped it.
    Done,
    /// The player closed the window.
    Quit,
}

/// Whether this launch opens with the card: only one that goes to the main
/// menu. Straight-to-flight launches, tests and recordings start at once.
pub fn wanted(opts: &Options) -> bool {
    !(opts.starts_in_flight()
        || opts.scene.is_some()
        || opts.show_beat.is_some()
        || opts.record.is_some()
        || opts.open_screen.is_some()
        || opts.host
        || opts.join.is_some())
}

/// What the card is drawn with.
pub struct Stage<'a> {
    pub window: &'a GlWindow,
    pub renderer: &'a mut Renderer,
    pub events: &'a mut EventPump,
    pub input: &'a mut SdlInputHub,
}

/// The card between its two halves; the game loads in between.
#[derive(Debug)]
pub struct OpeningCard {
    card: TitleCard,
    /// When everything on it was in place.
    lit: Instant,
    skipped: bool,
}

impl OpeningCard {
    /// Brings the card in. `None` if the player closed the window.
    pub fn open(stage: &mut Stage<'_>) -> Result<Option<Self>, AppError> {
        let mut skipped = false;
        let mut card = TitleCard::default();
        let ending = stage.play(&mut card, ARRIVAL_S, &mut skipped, |t| (t, 1.0))?;
        if ending == Ending::Quit {
            return Ok(None);
        }
        // The last frame stays on screen during the load, so it must be a
        // finished one even after a skip.
        stage.draw(&mut card, ARRIVAL_S, 1.0)?;
        Ok(Some(Self {
            card,
            lit: Instant::now(),
            skipped,
        }))
    }

    /// Holds the card for the rest of its time, then fades it out.
    pub fn close(mut self, stage: &mut Stage<'_>) -> Result<Ending, AppError> {
        let left_s = (HOLD_S - self.lit.elapsed().as_secs_f32()).max(0.0);
        let length_s = left_s + FADE_OUT_S;
        stage.play(&mut self.card, length_s, &mut self.skipped, |t| {
            (ARRIVAL_S, 1.0 - ease((t - left_s) / FADE_OUT_S))
        })
    }
}

impl Stage<'_> {
    /// Draws frames for `length_s`, or until a key or button is pressed.
    /// `moment` gives the card's own time and its opacity.
    fn play(
        &mut self,
        card: &mut TitleCard,
        length_s: f32,
        skipped: &mut bool,
        moment: impl Fn(f32) -> (f32, f32),
    ) -> Result<Ending, AppError> {
        let mut pacer = Pacer::default();
        let started = Instant::now();
        while !*skipped && started.elapsed() < Duration::from_secs_f32(length_s) {
            pacer.wait(Some(MAX_FPS));
            for event in self.events.poll_iter() {
                // Sticks announce themselves here, before the main loop.
                self.input.handle_event(&event);
                match event {
                    Event::Quit { .. } => return Ok(Ending::Quit),
                    Event::KeyDown { repeat: false, .. }
                    | Event::MouseButtonDown { .. }
                    | Event::JoyButtonDown { .. }
                    | Event::ControllerButtonDown { .. } => *skipped = true,
                    _ => {}
                }
            }
            let (time_s, opacity) = moment(started.elapsed().as_secs_f32());
            self.draw(card, time_s, opacity)?;
        }
        Ok(Ending::Done)
    }

    fn draw(&mut self, card: &mut TitleCard, time_s: f32, opacity: f32) -> Result<(), AppError> {
        let (width, height) = self.window.drawable_size();
        self.renderer.gl().bind_render_target(None);
        self.renderer
            .render_title_card(width, height, card, time_s, opacity)?;
        self.window.swap();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::start_place::StartPlace;

    #[test]
    fn only_a_launch_to_the_main_menu_shows_the_card() {
        assert!(wanted(&Options::default()));
        let others = [
            Options {
                start: StartPlace::Runway,
                ..Options::default()
            },
            Options {
                frames: Some(60),
                ..Options::default()
            },
            Options {
                bench: true,
                ..Options::default()
            },
            Options {
                open_screen: Some("settings".to_owned()),
                ..Options::default()
            },
        ];
        for opts in others {
            assert!(!wanted(&opts), "{opts:?}");
        }
    }
}
