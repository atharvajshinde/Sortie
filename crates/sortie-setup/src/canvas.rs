//! Software drawing for the setup window with the game's B612 typefaces. Needs
//! no OpenGL, so it looks the same on every system and without a screen.
//!
//! Callers give positions in points; `scale` turns them into pixels.

use std::fs::File;
use std::io::{BufWriter, Cursor};
use std::path::Path;

use ab_glyph::{Font, FontRef, PxScale, ScaleFont, point};

const REGULAR: &[u8] = include_bytes!("../../../data/fonts/src/B612-Regular.ttf");
const BOLD: &[u8] = include_bytes!("../../../data/fonts/src/B612-Bold.ttf");
const MONO: &[u8] = include_bytes!("../../../data/fonts/src/B612Mono-Regular.ttf");

pub type Rgb = [u8; 3];

/// Area of the window, in points.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    pub const fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x, y, w, h }
    }

    pub fn contains(self, (x, y): (f32, f32)) -> bool {
        x >= self.x && x < self.x + self.w && y >= self.y && y < self.y + self.h
    }

    pub fn grown(self, by: f32) -> Self {
        Self::new(
            self.x - by,
            self.y - by,
            self.w + 2.0 * by,
            self.h + 2.0 * by,
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Face {
    Regular,
    Bold,
    Mono,
}

/// A picture without transparency, three bytes a pixel.
pub struct Picture {
    pub w: usize,
    pub h: usize,
    pub rgb: Vec<u8>,
}

impl std::fmt::Debug for Picture {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Picture({}x{})", self.w, self.h)
    }
}

impl Picture {
    pub fn from_png(bytes: &[u8]) -> Result<Self, String> {
        let mut reader = png::Decoder::new(Cursor::new(bytes))
            .read_info()
            .map_err(|e| format!("embedded picture: {e}"))?;
        let size = reader
            .output_buffer_size()
            .ok_or("embedded picture: too big")?;
        let mut rgb = vec![0; size];
        let info = reader
            .next_frame(&mut rgb)
            .map_err(|e| format!("embedded picture: {e}"))?;
        if (info.color_type, info.bit_depth) != (png::ColorType::Rgb, png::BitDepth::Eight) {
            return Err("embedded picture: not 8-bit RGB".to_owned());
        }
        Ok(Self {
            w: info.width as usize,
            h: info.height as usize,
            rgb,
        })
    }
}

/// The window's pixels, RGBA.
pub struct Canvas {
    pub rgba: Vec<u8>,
    pub w: usize,
    pub h: usize,
    scale: f32,
    fonts: [FontRef<'static>; 3],
}

impl std::fmt::Debug for Canvas {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Canvas({}x{} at {})", self.w, self.h, self.scale)
    }
}

impl Canvas {
    /// A canvas of `w` by `h` points.
    pub fn new(w: f32, h: f32, scale: f32) -> Result<Self, String> {
        let font =
            |bytes| FontRef::try_from_slice(bytes).map_err(|e| format!("embedded font: {e}"));
        let (w, h) = ((w * scale).round() as usize, (h * scale).round() as usize);
        Ok(Self {
            rgba: vec![255; w * h * 4],
            w,
            h,
            scale,
            fonts: [font(REGULAR)?, font(BOLD)?, font(MONO)?],
        })
    }

    pub fn scale(&self) -> f32 {
        self.scale
    }

    /// Mixes `color` into a pixel. Outside the canvas nothing happens.
    fn mix(&mut self, x: i32, y: i32, color: Rgb, alpha: f32) {
        if x < 0 || y < 0 || x as usize >= self.w || y as usize >= self.h {
            return;
        }
        let i = (y as usize * self.w + x as usize) * 4;
        for (to, c) in self.rgba[i..i + 3].iter_mut().zip(color) {
            *to = (f32::from(*to) + (f32::from(c) - f32::from(*to)) * alpha).round() as u8;
        }
    }

    /// Pixel columns and rows of `r`, inside the canvas.
    fn pixels(&self, r: Rect) -> (std::ops::Range<usize>, std::ops::Range<usize>) {
        let px = |v: f32, most: usize| ((v * self.scale).round().max(0.0) as usize).min(most);
        (
            px(r.x, self.w)..px(r.x + r.w, self.w),
            px(r.y, self.h)..px(r.y + r.h, self.h),
        )
    }

    pub fn fill(&mut self, r: Rect, color: Rgb) {
        self.shade(r, color, 1.0);
    }

    pub fn shade(&mut self, r: Rect, color: Rgb, alpha: f32) {
        let (xs, ys) = self.pixels(r);
        for y in ys {
            for x in xs.clone() {
                self.mix(x as i32, y as i32, color, alpha);
            }
        }
    }

    /// Border of `line` points just inside `r`.
    pub fn outline(&mut self, r: Rect, line: f32, color: Rgb) {
        self.fill(Rect::new(r.x, r.y, r.w, line), color);
        self.fill(Rect::new(r.x, r.y + r.h - line, r.w, line), color);
        self.fill(Rect::new(r.x, r.y, line, r.h), color);
        self.fill(Rect::new(r.x + r.w - line, r.y, line, r.h), color);
    }

    /// Fills a closed shape with smooth edges.
    pub fn polygon(&mut self, points: &[(f32, f32)], color: Rgb) {
        const FINE: i32 = 4;
        let s = self.scale;
        let p: Vec<(f32, f32)> = points.iter().map(|&(x, y)| (x * s, y * s)).collect();
        let low = |f: fn(&(f32, f32)) -> f32| p.iter().map(f).fold(f32::MAX, f32::min);
        let high = |f: fn(&(f32, f32)) -> f32| p.iter().map(f).fold(f32::MIN, f32::max);
        if p.len() < 3 {
            return;
        }
        let (x0, x1) = (low(|p| p.0).floor() as i32, high(|p| p.0).ceil() as i32);
        let (y0, y1) = (low(|p| p.1).floor() as i32, high(|p| p.1).ceil() as i32);
        for y in y0..y1 {
            for x in x0..x1 {
                let hits = (0..FINE * FINE)
                    .filter(|k| {
                        let at = |v: i32, k: i32| v as f32 + (k as f32 + 0.5) / FINE as f32;
                        inside(&p, at(x, k % FINE), at(y, k / FINE))
                    })
                    .count();
                if hits > 0 {
                    self.mix(x, y, color, hits as f32 / (FINE * FINE) as f32);
                }
            }
        }
    }

    pub fn line(&mut self, a: (f32, f32), b: (f32, f32), width: f32, color: Rgb) {
        let (dx, dy) = (b.0 - a.0, b.1 - a.1);
        let len = dx.hypot(dy);
        if len < 1e-3 {
            return;
        }
        let (nx, ny) = (-dy / len * width * 0.5, dx / len * width * 0.5);
        self.polygon(
            &[
                (a.0 + nx, a.1 + ny),
                (b.0 + nx, b.1 + ny),
                (b.0 - nx, b.1 - ny),
                (a.0 - nx, a.1 - ny),
            ],
            color,
        );
    }

    /// Draws `picture` into `to`. `light` changes each pixel: it gets the place
    /// in the picture, 0 to 1, and the colour.
    pub fn picture(
        &mut self,
        picture: &Picture,
        to: Rect,
        from: Rect,
        light: impl Fn(f32, f32, [f32; 3]) -> [f32; 3],
    ) {
        let (xs, ys) = self.pixels(to);
        let (pw, ph) = (picture.w as f32, picture.h as f32);
        let step_x = from.w / xs.len().max(1) as f32;
        let step_y = from.h / ys.len().max(1) as f32;
        let columns: Vec<(f32, usize, f32)> = (0..xs.len())
            .map(|col| {
                let u = from.x + (col as f32 + 0.5) * step_x;
                let fx = (u * pw - 0.5).clamp(0.0, pw - 1.001);
                (u, fx as usize * 3, fx.fract())
            })
            .collect();
        let line = picture.w * 3;
        for (row, y) in ys.enumerate() {
            let v = from.y + (row as f32 + 0.5) * step_y;
            let fy = (v * ph - 0.5).clamp(0.0, ph - 1.001);
            let ty = fy.fract();
            let top = &picture.rgb[fy as usize * line..][..line];
            let low = &picture.rgb[(fy as usize + 1) * line..][..line];
            let to = (y * self.w + xs.start) * 4;
            let pixels = self.rgba[to..to + columns.len() * 4].as_chunks_mut::<4>().0;
            for (pixel, &(u, i, tx)) in pixels.iter_mut().zip(&columns) {
                let (a, b) = (&top[i..i + 6], &low[i..i + 6]);
                let c = [0, 1, 2].map(|k| {
                    let mix =
                        |p: &[u8]| f32::from(p[k]) + (f32::from(p[k + 3]) - f32::from(p[k])) * tx;
                    let (a, b) = (mix(a), mix(b));
                    a + (b - a) * ty
                });
                let c = light(u, v, c);
                for k in 0..3 {
                    pixel[k] = c[k].clamp(0.0, 255.0) as u8;
                }
            }
        }
    }

    /// Width of `text` in points.
    pub fn width(&self, text: &str, size: f32, face: Face) -> f32 {
        let font = self.fonts[face as usize].as_scaled(PxScale::from(size * self.scale));
        let mut x = 0.0;
        let mut before = None;
        for ch in text.chars() {
            let id = font.glyph_id(ch);
            x += before.map_or(0.0, |b| font.kern(b, id)) + font.h_advance(id);
            before = Some(id);
        }
        x / self.scale
    }

    /// Writes `text` with its top left corner at `at`.
    pub fn text(&mut self, text: &str, at: (f32, f32), size: f32, face: Face, color: Rgb) {
        let all = Rect::new(0.0, 0.0, self.w as f32, self.h as f32);
        self.text_in(text, at, size, face, color, all);
    }

    /// The same, leaving out what falls outside `clip`.
    pub fn text_in(
        &mut self,
        text: &str,
        at: (f32, f32),
        size: f32,
        face: Face,
        color: Rgb,
        clip: Rect,
    ) {
        let (xs, ys) = self.pixels(clip);
        let px = PxScale::from(size * self.scale);
        let font = self.fonts[face as usize].clone();
        let scaled = font.as_scaled(px);
        let mut x = at.0 * self.scale;
        let base = (at.1 * self.scale + scaled.ascent()).round();
        let mut before = None;
        for ch in text.chars() {
            let id = scaled.glyph_id(ch);
            x += before.map_or(0.0, |b| scaled.kern(b, id));
            let glyph = id.with_scale_and_position(px, point(x, base));
            if let Some(shape) = font.outline_glyph(glyph) {
                let corner = shape.px_bounds().min;
                shape.draw(|gx, gy, cover| {
                    let (px, py) = (corner.x as i32 + gx as i32, corner.y as i32 + gy as i32);
                    if px >= xs.start as i32
                        && px < xs.end as i32
                        && py >= ys.start as i32
                        && py < ys.end as i32
                    {
                        self.mix(px, py, color, cover.clamp(0.0, 1.0));
                    }
                });
            }
            x += scaled.h_advance(id);
            before = Some(id);
        }
    }

    /// Breaks `text` into lines no wider than `width`. A word that is too long
    /// for a line, such as a path, is broken anywhere.
    pub fn wrap(&self, text: &str, width: f32, size: f32, face: Face) -> Vec<String> {
        let mut lines = vec![String::new()];
        for word in text.split_inclusive([' ', '\n']) {
            let whole = self.width(word.trim_end(), size, face) <= width;
            let mut line = lines.pop().unwrap_or_default();
            if whole {
                let longer = format!("{line}{word}");
                if !line.is_empty() && self.width(longer.trim_end(), size, face) > width {
                    lines.push(std::mem::take(&mut line));
                    line = word.to_owned();
                } else {
                    line = longer;
                }
            } else {
                for ch in word.chars() {
                    line.push(ch);
                    if self.width(line.trim_end(), size, face) > width {
                        line.pop();
                        lines.push(std::mem::take(&mut line));
                        line.push(ch);
                    }
                }
            }
            lines.push(line);
            if word.ends_with('\n') {
                lines.push(String::new());
            }
        }
        for line in &mut lines {
            line.truncate(line.trim_end().len());
        }
        lines
    }

    /// Writes the picture as a PNG file.
    pub fn save_png(&self, path: &Path) -> Result<(), String> {
        let why = |e: &dyn std::fmt::Display| format!("{}: {e}", path.display());
        if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
            std::fs::create_dir_all(parent).map_err(|e| why(&e))?;
        }
        let file = File::create(path).map_err(|e| why(&e))?;
        let mut encoder = png::Encoder::new(BufWriter::new(file), self.w as u32, self.h as u32);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header().map_err(|e| why(&e))?;
        writer.write_image_data(&self.rgba).map_err(|e| why(&e))
    }
}

fn inside(shape: &[(f32, f32)], x: f32, y: f32) -> bool {
    let mut odd = false;
    let mut b = shape[shape.len() - 1];
    for &a in shape {
        if (a.1 > y) != (b.1 > y) && x < (b.0 - a.0) * (y - a.1) / (b.1 - a.1) + a.0 {
            odd = !odd;
        }
        b = a;
    }
    odd
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wrapped_lines_fit_and_lose_nothing() {
        let c = Canvas::new(10.0, 10.0, 1.5).expect("canvas");
        let text =
            "could not write D:\\AVeryLongFolderNameWithoutAnySpaces\\AndAnotherOne: access denied";
        let lines = c.wrap(text, 160.0, 13.0, Face::Regular);
        assert!(lines.len() > 2);
        for line in &lines {
            assert!(c.width(line, 13.0, Face::Regular) <= 160.0, "{line}");
        }
        let squeeze = |s: &str| s.replace(' ', "");
        assert_eq!(squeeze(&lines.concat()), squeeze(text));
    }

    #[test]
    fn drawing_over_the_edge_is_harmless() {
        let mut c = Canvas::new(20.0, 20.0, 1.25).expect("canvas");
        c.fill(Rect::new(-5.0, -5.0, 100.0, 100.0), [1, 2, 3]);
        c.text("Sortie", (-10.0, 12.0), 30.0, Face::Bold, [255; 3]);
        c.line((-9.0, -9.0), (40.0, 40.0), 3.0, [9; 3]);
        c.polygon(&[], [0; 3]);
        assert_eq!(c.rgba.len(), 25 * 25 * 4);
    }
}
