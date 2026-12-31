//! A small raster for the screens, with anti-aliased strokes.

use std::f32::consts::{FRAC_PI_2, PI};

use super::Rgb;
use crate::stroke_font;

/// RGBA8 raster with anti-aliased strokes. Origin is the top-left corner.
#[derive(Debug)]
pub(super) struct Canvas {
    pub buf: Vec<u8>,
    pub w: u32,
    pub h: u32,
    /// The jet has test gear instead of radar and weapons.
    pub test_jet: bool,
    /// Where the page is drawn: its corner, and pixels per unit of the page.
    pub view: ([f32; 2], f32),
    /// How bright strokes are, as the contrast and symbol rockers stand.
    pub ink: f32,
}

impl Canvas {
    pub fn new(w: u32, h: u32) -> Self {
        Self {
            buf: vec![255; (w * h * 4) as usize],
            w,
            h,
            test_jet: false,
            view: ([0.0; 2], 1.0),
            ink: 1.0,
        }
    }

    pub fn clear(&mut self, rgb: Rgb) {
        for p in self.buf.as_chunks_mut::<4>().0 {
            *p = [rgb[0], rgb[1], rgb[2], 255];
        }
    }

    /// A colour as bright as strokes are now.
    fn inked(&self, rgb: Rgb) -> Rgb {
        if self.ink == 1.0 {
            return rgb;
        }
        rgb.map(|v| (f32::from(v) * self.ink).round().min(255.0) as u8)
    }

    pub fn blend(&mut self, x: i32, y: i32, rgb: Rgb, cover: f32) {
        if cover <= 0.0 || x < 0 || y < 0 || x >= self.w as i32 || y >= self.h as i32 {
            return;
        }
        let i = ((y as u32 * self.w + x as u32) * 4) as usize;
        let k = cover.min(1.0);
        for (d, s) in self.buf[i..i + 3].iter_mut().zip(rgb) {
            // `round` is a slow call on many processors.
            *d = (f32::from(*d) + (f32::from(s) - f32::from(*d)) * k + 0.5) as u8;
        }
    }

    /// Solid stroke with round ends, `width` pixels wide.
    pub fn line(&mut self, x0: f32, y0: f32, x1: f32, y1: f32, width: f32, rgb: Rgb) {
        let ([left, top], k) = self.view;
        let (x0, x1) = (x0 * k + left, x1 * k + left);
        let (y0, y1) = (y0 * k + top, y1 * k + top);
        let width = if k == 1.0 {
            width
        } else {
            (width * k).max(1.0)
        };
        let rgb = self.inked(rgb);
        let r = width * 0.5 + 1.0;
        let (dx, dy) = (x1 - x0, y1 - y0);
        let len2 = (dx * dx + dy * dy).max(1e-6);
        let reach = width * 0.5 + 0.5;
        // A little more, so that rounding cannot lose a pixel.
        let beyond2 = reach * reach * 1.001;
        let span = |a: f32, b: f32, size: u32| {
            let from = (a.min(b) - r).floor() as i32;
            from.max(0)..((a.max(b) + r).ceil() as i32 + 1).min(size as i32)
        };
        let across = span(x0, x1, self.w);
        // How far to each side of the middle of a slanted stroke its reach
        // goes in a row.
        let half = (reach * len2.sqrt() / dy.abs().max(1e-3)) + 2.0;
        for y in span(y0, y1, self.h) {
            let middle = x0 + (y as f32 + 0.5 - y0) * dx / if dy.abs() < 1e-3 { 1e-3 } else { dy };
            let from = across.start.max((middle - half).floor() as i32);
            for x in from..across.end.min((middle + half).ceil() as i32) {
                let (px, py) = (x as f32 + 0.5 - x0, y as f32 + 0.5 - y0);
                let t = ((px * dx + py * dy) / len2).clamp(0.0, 1.0);
                let (ex, ey) = (px - t * dx, py - t * dy);
                let off2 = ex * ex + ey * ey;
                if off2 <= beyond2 {
                    self.blend(x, y, rgb, reach - off2.sqrt());
                }
            }
        }
    }

    pub fn fill(&mut self, x: f32, y: f32, w: f32, h: f32, rgb: Rgb) {
        let ([left, top], k) = self.view;
        let (x, y, w, h) = (x * k + left, y * k + top, w * k, h * k);
        let rgb = self.inked(rgb);
        let place = |v: f32, size: u32| (v.max(0.0) + 0.5).min(size as f32) as usize;
        let (from, to) = (place(x, self.w), place(x + w, self.w));
        if from >= to {
            return;
        }
        for row in place(y, self.h)..place(y + h, self.h) {
            let row = row * self.w as usize;
            let row = &mut self.buf[4 * (row + from)..4 * (row + to)];
            for p in row.as_chunks_mut::<4>().0 {
                p[..3].copy_from_slice(&rgb);
            }
        }
    }

    pub fn rect(&mut self, x: f32, y: f32, w: f32, h: f32, rgb: Rgb) {
        let (r, b) = (x + w, y + h);
        for (x0, y0, x1, y1) in [(x, y, r, y), (r, y, r, b), (r, b, x, b), (x, b, x, y)] {
            self.line(x0, y0, x1, y1, 1.3, rgb);
        }
    }

    pub fn circle(&mut self, cx: f32, cy: f32, r: f32, width: f32, rgb: Rgb) {
        self.ellipse(cx, cy, r, r, width, rgb);
    }

    pub fn ellipse(&mut self, cx: f32, cy: f32, rx: f32, ry: f32, width: f32, rgb: Rgb) {
        let n = (rx.max(ry) * 0.8).max(12.0) as u32;
        let at = |i: u32| {
            let (s, k) = (i as f32 / n as f32 * 2.0 * PI + FRAC_PI_2).sin_cos();
            (cx + rx * k, cy + ry * s)
        };
        for i in 0..n {
            let (p, q) = (at(i), at(i + 1));
            self.line(p.0, p.1, q.0, q.1, width, rgb);
        }
    }

    /// Text with its baseline at `y` and capitals `cap` pixels high.
    pub fn text(&mut self, x: f32, y: f32, cap: f32, rgb: Rgb, s: &str) {
        let k = cap / stroke_font::CAP_HEIGHT;
        let width = (cap * 0.14).max(1.1);
        stroke_font::for_each_segment(s, |x0, y0, x1, y1| {
            self.line(x + x0 * k, y - y0 * k, x + x1 * k, y - y1 * k, width, rgb);
        });
    }

    /// Text centred on `(x, y)`.
    pub fn text_mid(&mut self, x: f32, y: f32, cap: f32, rgb: Rgb, s: &str) {
        let k = cap / stroke_font::CAP_HEIGHT;
        self.text(
            x - stroke_font::width(s) * k * 0.5,
            y + cap * 0.5,
            cap,
            rgb,
            s,
        );
    }
}
