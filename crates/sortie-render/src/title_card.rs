//! The opening card: the studio's logo, and below it the marks of where the
//! game lives, its licence and its language. The logo's jet crosses the card
//! and each mark fades in as it passes.

use crate::color::Rgba8;
use crate::logo::{Logo, Mark};
use crate::overlay::Overlay;

const MARKS: [Mark; 3] = [Mark::GitHub, Mark::OpenSource, Mark::Rust];

const STUDIO_FADE_S: f32 = 0.7;
const JET_START_S: f32 = 0.4;
const JET_CROSSING_S: f32 = 1.5;
const MARK_FADE_S: f32 = 0.8;
/// When everything is in place and nothing moves any more.
pub const ARRIVAL_S: f32 = JET_START_S + JET_CROSSING_S + 0.6;

const WHITE: Rgba8 = Rgba8([236, 238, 240, 255]);

/// The card's drawings, kept between frames for one window size.
#[derive(Debug, Default)]
pub struct TitleCard {
    drawn: Option<Drawn>,
}

#[derive(Debug)]
struct Drawn {
    mark_px: u32,
    studio: Logo,
    marks: [Logo; 3],
    jet: Logo,
}

impl TitleCard {
    /// Queues the card as it is `time_s` after it began.
    pub fn draw(&mut self, overlay: &mut Overlay, width: u32, height: u32, time_s: f32) {
        let (w, h) = (width as f32, height as f32);
        // Sized by the height, but never wider than the window.
        let unit = h.min(w * 0.72);
        let mark_px = (unit * 0.12).round().max(8.0) as u32;
        let drawn = match self.drawn.take() {
            Some(d) if d.mark_px == mark_px => d,
            _ => Drawn {
                mark_px,
                studio: Logo::studio((unit * 0.32).round().max(20.0) as u32),
                marks: MARKS.map(|mark| Logo::mark(mark, mark_px)),
                jet: Logo::jet((unit * 0.034).round().max(5.0) as u32),
            },
        };

        let studio = &drawn.studio;
        let left = (w - studio.width as f32) * 0.5;
        let color = faded(WHITE, ease(time_s / STUDIO_FADE_S));
        overlay.drawing(left, h * 0.5 - unit * 0.31, studio, color);

        let column = unit * 0.4;
        let jet_y = h * 0.5 + unit * 0.08;
        let jet_w = drawn.jet.width as f32;
        // Constant speed, from just outside one edge to just outside the other.
        let way = ((time_s - JET_START_S) / JET_CROSSING_S).clamp(0.0, 1.0);
        let tail = -jet_w + (w + jet_w) * way;
        if way > 0.0 && way < 1.0 {
            let top = jet_y - drawn.jet.height as f32 * 0.5;
            overlay.drawing(tail, top, &drawn.jet, WHITE);
        }

        for (i, mark) in drawn.marks.iter().enumerate() {
            let x = w * 0.5 + (i as f32 - 1.0) * column;
            let passed_s = JET_START_S + JET_CROSSING_S * (x + jet_w) / (w + jet_w);
            let lit = ease((time_s - passed_s) / MARK_FADE_S);
            if lit <= 0.0 {
                continue;
            }
            // Each settles upwards into place.
            let y = h * 0.5 + unit * (0.16 + 0.015 * (1.0 - lit));
            let left = x - mark.width as f32 * 0.5;
            overlay.drawing(left, y, mark, faded(Rgba8([255; 4]), lit));
        }
        self.drawn = Some(drawn);
    }
}

fn faded(color: Rgba8, by: f32) -> Rgba8 {
    let [r, g, b, a] = color.0;
    Rgba8([r, g, b, (f32::from(a) * by).round() as u8])
}

/// 0 to 1 with a soft start and end; outside that range it stays put.
pub fn ease(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_fade_is_black_at_one_end_and_full_at_the_other() {
        assert_eq!(ease(-1.0), 0.0);
        assert_eq!(ease(0.0), 0.0);
        assert_eq!(ease(1.0), 1.0);
        assert_eq!(ease(2.0), 1.0);
        assert!(ease(0.3) < ease(0.6));
    }

    #[test]
    fn the_last_mark_is_lit_before_the_card_stops() {
        // The widest layout for its height puts the last mark furthest right.
        for (w, h) in [(4.0_f32, 3.0_f32), (16.0, 9.0), (21.0, 9.0), (1.0, 2.0)] {
            let last = 0.5 + h.min(w * 0.72) * 0.4 / w;
            let lit_s = JET_START_S + JET_CROSSING_S * (last + 0.1) / 1.1 + MARK_FADE_S;
            assert!(lit_s <= ARRIVAL_S, "{w}x{h}: {lit_s}");
        }
    }
}
