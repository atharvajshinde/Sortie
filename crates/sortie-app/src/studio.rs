//! The studio's name on black, shown while the game loads.

use std::time::{Duration, Instant};

use sdl2::EventPump;
use sdl2::event::Event;
use sortie_gl::GlWindow;
use sortie_input::SdlInputHub;
use sortie_render::Renderer;

use crate::AppError;
use crate::cli::Options;
use crate::pacer::Pacer;

const NAME: &str = "atharvajshinde studios";
const FADE_IN_S: f32 = 0.7;
/// Shortest time at full brightness. Loading usually takes part of it.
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
pub struct StudioCard {
    /// When the name reached full brightness.
    lit: Instant,
    skipped: bool,
}

impl StudioCard {
    /// Fades the name in. `None` if the player closed the window.
    pub fn open(stage: &mut Stage<'_>) -> Result<Option<Self>, AppError> {
        let mut skipped = false;
        let ending = stage.play(FADE_IN_S, &mut skipped, |t| ease(t / FADE_IN_S))?;
        if ending == Ending::Quit {
            return Ok(None);
        }
        // The last frame stays on screen during the load, so it must be a
        // finished one even after a skip.
        stage.draw(1.0)?;
        Ok(Some(Self {
            lit: Instant::now(),
            skipped,
        }))
    }

    /// Holds the name for the rest of its time, then fades it out.
    pub fn close(mut self, stage: &mut Stage<'_>) -> Result<Ending, AppError> {
        let left_s = (HOLD_S - self.lit.elapsed().as_secs_f32()).max(0.0);
        stage.play(left_s + FADE_OUT_S, &mut self.skipped, |t| {
            1.0 - ease((t - left_s) / FADE_OUT_S)
        })
    }
}

impl Stage<'_> {
    /// Draws frames for `length_s`, or until a key or button is pressed.
    fn play(
        &mut self,
        length_s: f32,
        skipped: &mut bool,
        opacity: impl Fn(f32) -> f32,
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
            self.draw(opacity(started.elapsed().as_secs_f32()))?;
        }
        Ok(Ending::Done)
    }

    fn draw(&mut self, opacity: f32) -> Result<(), AppError> {
        let (width, height) = self.window.drawable_size();
        self.renderer
            .render_title_card(width, height, NAME, opacity)?;
        self.window.swap();
        Ok(())
    }
}

/// 0 to 1 with a soft start and end; outside that range it stays put.
fn ease(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_launch_to_the_main_menu_shows_the_card() {
        assert!(wanted(&Options::default()));
        let others = [
            Options {
                runway: true,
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

    #[test]
    fn the_fade_is_black_at_one_end_and_full_at_the_other() {
        assert_eq!(ease(-1.0), 0.0);
        assert_eq!(ease(0.0), 0.0);
        assert_eq!(ease(1.0), 1.0);
        assert_eq!(ease(2.0), 1.0);
        assert!(ease(0.3) < ease(0.6));
    }
}
