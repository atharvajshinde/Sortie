//! `bake-font`: turns the B612 TTF sources into one signed-distance-field
//! atlas (`ui_sdf.png`, 8-bit grey) plus its metrics (`ui_sdf.txt`).
//!
//! A distance field stays sharp from 720p to 4K with one small texture and a
//! single shader, and it gives text halos for free. Each glyph is rasterised
//! at `OVERSAMPLE` times the atlas size, an exact Euclidean distance transform
//! is run on that bitmap, and the distance is sampled down to atlas texels.
//!
//! The metrics file is plain text so the renderer can parse it without a
//! serialisation dependency:
//!
//! ```text
//! sortie-sdf-font 1 <em_px> <spread_px> <atlas_w> <atlas_h>
//! face <name> <ascent> <descent> <line_gap>
//! g <codepoint> <advance> <x0> <y0> <x1> <y1> <tx> <ty> <tw> <th>
//! ```
//!
//! Lengths after `face` and `g` are in em (y grows down from the baseline);
//! `tx ty tw th` is the glyph's texel rectangle in the atlas.

use std::fmt::Write as _;
use std::fs;
use std::path::Path;

use ab_glyph::{Font, FontRef, PxScale, ScaleFont};

use crate::args::FontArgs;

/// Atlas pixels per em. 40 px keeps 1:1 detail for 720p headings while the
/// distance field still carries 4K body text cleanly.
const EM_PX: u32 = 40;
/// Distance range encoded either side of the outline, in atlas pixels.
const SPREAD_PX: u32 = 5;
/// Rasterisation oversampling before the distance transform.
const OVERSAMPLE: u32 = 4;
const ATLAS_WIDTH: u32 = 1024;
/// Solid cell used by untextured quads (rectangles and lines).
const SOLID_CELL: u32 = 8;

/// Faces in the order the renderer indexes them (`font::Face`).
const FACES: [(&str, &str); 3] = [
    ("ui", "B612-Regular.ttf"),
    ("ui-medium", "B612-Bold.ttf"),
    ("mono", "B612Mono-Regular.ttf"),
];

/// Printable ASCII, the few symbols the HUD and menus use, and the letters of
/// Norwegian names and credits.
fn charset() -> Vec<char> {
    let mut set: Vec<char> = (0x20u8..=0x7E).map(char::from).collect();
    set.extend(['°', '²', '±', '×', '·', '–', '—', '…']);
    set.extend(['©', 'æ', 'ø', 'å', 'Æ', 'Ø', 'Å']);
    set
}

#[derive(Debug, thiserror::Error)]
pub enum FontBakeError {
    #[error("reading {path}: {source}")]
    Read {
        path: String,
        source: std::io::Error,
    },
    #[error("{path} is not a usable font: {reason}")]
    Font { path: String, reason: String },
    #[error("writing {path}: {reason}")]
    Write { path: String, reason: String },
    #[error("atlas overflow: glyphs need more than {0} rows")]
    Overflow(u32),
}

struct BakedGlyph {
    ch: char,
    advance_em: f32,
    /// Quad origin relative to the pen at the baseline, in atlas pixels.
    origin_px: [i32; 2],
    width: u32,
    height: u32,
    texels: Vec<u8>,
    face: usize,
    /// Atlas position, filled in by packing.
    at: [u32; 2],
}

struct FaceMetrics {
    name: &'static str,
    ascent_em: f32,
    descent_em: f32,
    line_gap_em: f32,
}

pub fn run(args: &FontArgs) -> Result<(), FontBakeError> {
    let mut glyphs = Vec::new();
    let mut metrics = Vec::new();
    for (face_index, (name, file)) in FACES.iter().enumerate() {
        let path = args.src_dir.join(file);
        let bytes = fs::read(&path).map_err(|source| FontBakeError::Read {
            path: path.display().to_string(),
            source,
        })?;
        let font = FontRef::try_from_slice(&bytes).map_err(|e| FontBakeError::Font {
            path: path.display().to_string(),
            reason: e.to_string(),
        })?;
        let hi = font.as_scaled(PxScale::from((EM_PX * OVERSAMPLE) as f32));
        let em_hi = (EM_PX * OVERSAMPLE) as f32;
        metrics.push(FaceMetrics {
            name,
            ascent_em: hi.ascent() / em_hi,
            descent_em: hi.descent() / em_hi,
            line_gap_em: hi.line_gap() / em_hi,
        });
        for ch in charset() {
            let id = font.glyph_id(ch);
            if id.0 == 0 && ch != ' ' {
                tracing::warn!("{file}: no glyph for {ch:?} (U+{:04X}), skipped", ch as u32);
                continue;
            }
            glyphs.push(bake_glyph(&font, ch, face_index));
        }
    }

    let atlas_height = pack(&mut glyphs)?;
    let mut atlas = vec![0u8; (ATLAS_WIDTH * atlas_height) as usize];
    // The solid cell sits in the top-left corner; packing starts below it.
    for y in 0..SOLID_CELL {
        for x in 0..SOLID_CELL {
            atlas[(y * ATLAS_WIDTH + x) as usize] = 255;
        }
    }
    for g in &glyphs {
        for y in 0..g.height {
            let dst = ((g.at[1] + y) * ATLAS_WIDTH + g.at[0]) as usize;
            let src = (y * g.width) as usize;
            atlas[dst..dst + g.width as usize]
                .copy_from_slice(&g.texels[src..src + g.width as usize]);
        }
    }

    fs::create_dir_all(&args.out_dir).map_err(|source| FontBakeError::Read {
        path: args.out_dir.display().to_string(),
        source,
    })?;
    let png_path = args.out_dir.join("ui_sdf.png");
    write_grey_png(&png_path, ATLAS_WIDTH, atlas_height, &atlas)?;
    let txt_path = args.out_dir.join("ui_sdf.txt");
    let text = metrics_text(&metrics, &glyphs, atlas_height);
    fs::write(&txt_path, text).map_err(|e| FontBakeError::Write {
        path: txt_path.display().to_string(),
        reason: e.to_string(),
    })?;
    tracing::info!(
        "baked {} glyphs from {} faces into {}x{} ({} KiB) at {}",
        glyphs.len(),
        FACES.len(),
        ATLAS_WIDTH,
        atlas_height,
        atlas.len() / 1024,
        png_path.display()
    );
    Ok(())
}

fn bake_glyph(font: &FontRef<'_>, ch: char, face: usize) -> BakedGlyph {
    let em_hi = (EM_PX * OVERSAMPLE) as f32;
    let scaled = font.as_scaled(PxScale::from(em_hi));
    let id = font.glyph_id(ch);
    let advance_em = scaled.h_advance(id) / em_hi;
    let glyph = id.with_scale_and_position(PxScale::from(em_hi), ab_glyph::point(0.0, 0.0));
    let Some(outline) = font.outline_glyph(glyph) else {
        return BakedGlyph {
            ch,
            advance_em,
            origin_px: [0, 0],
            width: 0,
            height: 0,
            texels: Vec::new(),
            face,
            at: [0, 0],
        };
    };
    let bounds = outline.px_bounds();
    let os = OVERSAMPLE as i32;
    let pad = (SPREAD_PX + 1) as i32;
    // Low-resolution cell aligned so every texel covers OVERSAMPLE² hi-res pixels.
    let lo_x0 = (bounds.min.x.floor() as i32).div_euclid(os) - pad;
    let lo_y0 = (bounds.min.y.floor() as i32).div_euclid(os) - pad;
    let lo_x1 = (bounds.max.x.ceil() as i32 + os - 1).div_euclid(os) + pad;
    let lo_y1 = (bounds.max.y.ceil() as i32 + os - 1).div_euclid(os) + pad;
    let lo_w = (lo_x1 - lo_x0) as usize;
    let lo_h = (lo_y1 - lo_y0) as usize;
    let hi_w = lo_w * OVERSAMPLE as usize;
    let hi_h = lo_h * OVERSAMPLE as usize;
    // Offset of the outline's own raster inside the hi-res cell.
    let off_x = bounds.min.x as i32 - lo_x0 * os;
    let off_y = bounds.min.y as i32 - lo_y0 * os;
    let mut inside = vec![false; hi_w * hi_h];
    outline.draw(|x, y, coverage| {
        let hx = x as i32 + off_x;
        let hy = y as i32 + off_y;
        if coverage >= 0.5 && hx >= 0 && hy >= 0 && (hx as usize) < hi_w && (hy as usize) < hi_h {
            inside[hy as usize * hi_w + hx as usize] = true;
        }
    });

    let to_inside = squared_edt(&inside, hi_w, hi_h, true);
    let to_outside = squared_edt(&inside, hi_w, hi_h, false);
    let mut texels = vec![0u8; lo_w * lo_h];
    let n = OVERSAMPLE as usize;
    for ly in 0..lo_h {
        for lx in 0..lo_w {
            // Average the signed distance over the texel's central 2x2 hi-res
            // pixels, so the sample point is the texel centre.
            let mut sum = 0.0f32;
            for (dy, dx) in [
                (n / 2 - 1, n / 2 - 1),
                (n / 2 - 1, n / 2),
                (n / 2, n / 2 - 1),
                (n / 2, n / 2),
            ] {
                let i = (ly * n + dy) * hi_w + lx * n + dx;
                // Half a hi-res pixel moves the zero crossing onto the edge.
                let d = if inside[i] {
                    -(to_outside[i].sqrt() - 0.5)
                } else {
                    to_inside[i].sqrt() - 0.5
                };
                sum += d;
            }
            let d_lo = sum / 4.0 / OVERSAMPLE as f32;
            let v = 0.5 - d_lo / (2.0 * SPREAD_PX as f32);
            texels[ly * lo_w + lx] = (v.clamp(0.0, 1.0) * 255.0).round() as u8;
        }
    }
    BakedGlyph {
        ch,
        advance_em,
        origin_px: [lo_x0, lo_y0],
        width: lo_w as u32,
        height: lo_h as u32,
        texels,
        face,
        at: [0, 0],
    }
}

/// Squared distance from every pixel to the nearest pixel whose mask equals
/// `target` (Felzenszwalb and Huttenlocher, separable 1-D lower envelopes).
/// Computed in f64 so the "far" sentinel never swamps real distances.
fn squared_edt(mask: &[bool], w: usize, h: usize, target: bool) -> Vec<f32> {
    // Larger than any squared distance inside a glyph cell, small enough that
    // f64 keeps full precision when adding q².
    const FAR: f64 = 1.0e10;
    let mut grid: Vec<f64> = mask
        .iter()
        .map(|&m| if m == target { 0.0 } else { FAR })
        .collect();
    let n = w.max(h);
    let mut f = vec![0.0f64; n];
    let mut d = vec![0.0f64; n];
    let mut v = vec![0usize; n];
    let mut z = vec![0.0f64; n + 1];
    for x in 0..w {
        for y in 0..h {
            f[y] = grid[y * w + x];
        }
        edt_1d(&f[..h], &mut d[..h], &mut v, &mut z);
        for y in 0..h {
            grid[y * w + x] = d[y];
        }
    }
    for y in 0..h {
        f[..w].copy_from_slice(&grid[y * w..(y + 1) * w]);
        edt_1d(&f[..w], &mut d[..w], &mut v, &mut z);
        grid[y * w..(y + 1) * w].copy_from_slice(&d[..w]);
    }
    grid.into_iter().map(|g| g as f32).collect()
}

fn edt_1d(f: &[f64], d: &mut [f64], v: &mut [usize], z: &mut [f64]) {
    let n = f.len();
    if n == 0 {
        return;
    }
    let mut k = 0usize;
    v[0] = 0;
    z[0] = f64::NEG_INFINITY;
    z[1] = f64::INFINITY;
    for q in 1..n {
        let qf = q as f64;
        let mut s;
        loop {
            let pf = v[k] as f64;
            s = ((f[q] + qf * qf) - (f[v[k]] + pf * pf)) / (2.0 * (qf - pf));
            // z[0] is -inf, so this never steps below k = 0.
            if s <= z[k] {
                k -= 1;
            } else {
                break;
            }
        }
        k += 1;
        v[k] = q;
        z[k] = s;
        z[k + 1] = f64::INFINITY;
    }
    k = 0;
    for (q, out) in d.iter_mut().enumerate() {
        let qf = q as f64;
        while z[k + 1] < qf {
            k += 1;
        }
        let p = v[k] as f64;
        *out = (qf - p) * (qf - p) + f[v[k]];
    }
}

/// Shelf packing, tallest first. Returns the atlas height (power of two).
fn pack(glyphs: &mut [BakedGlyph]) -> Result<u32, FontBakeError> {
    let mut order: Vec<usize> = (0..glyphs.len()).collect();
    order.sort_by_key(|&i| std::cmp::Reverse(glyphs[i].height));
    let gap = 1;
    let mut x = SOLID_CELL + gap;
    let mut y = 0;
    let mut shelf_h = SOLID_CELL;
    for i in order {
        let g = &mut glyphs[i];
        if g.width == 0 {
            continue;
        }
        if x + g.width > ATLAS_WIDTH {
            y += shelf_h + gap;
            x = 0;
            shelf_h = 0;
        }
        g.at = [x, y];
        x += g.width + gap;
        shelf_h = shelf_h.max(g.height);
    }
    let used = y + shelf_h;
    if used > 4096 {
        return Err(FontBakeError::Overflow(4096));
    }
    Ok(used.next_power_of_two())
}

fn metrics_text(faces: &[FaceMetrics], glyphs: &[BakedGlyph], atlas_height: u32) -> String {
    let em = EM_PX as f32;
    let mut s = String::new();
    let _ = writeln!(
        s,
        "sortie-sdf-font 1 {EM_PX} {SPREAD_PX} {ATLAS_WIDTH} {atlas_height}"
    );
    let _ = writeln!(s, "solid 0 0 {SOLID_CELL} {SOLID_CELL}");
    for (fi, f) in faces.iter().enumerate() {
        let _ = writeln!(
            s,
            "face {} {:.5} {:.5} {:.5}",
            f.name, f.ascent_em, f.descent_em, f.line_gap_em
        );
        for g in glyphs.iter().filter(|g| g.face == fi) {
            let x0 = g.origin_px[0] as f32 / em;
            let y0 = g.origin_px[1] as f32 / em;
            let x1 = x0 + g.width as f32 / em;
            let y1 = y0 + g.height as f32 / em;
            let _ = writeln!(
                s,
                "g {} {:.5} {:.5} {:.5} {:.5} {:.5} {} {} {} {}",
                g.ch as u32, g.advance_em, x0, y0, x1, y1, g.at[0], g.at[1], g.width, g.height
            );
        }
    }
    s
}

fn write_grey_png(path: &Path, w: u32, h: u32, data: &[u8]) -> Result<(), FontBakeError> {
    let err = |reason: String| FontBakeError::Write {
        path: path.display().to_string(),
        reason,
    };
    let file = fs::File::create(path).map_err(|e| err(e.to_string()))?;
    let mut enc = png::Encoder::new(std::io::BufWriter::new(file), w, h);
    enc.set_color(png::ColorType::Grayscale);
    enc.set_depth(png::BitDepth::Eight);
    enc.set_compression(png::Compression::High);
    let mut writer = enc.write_header().map_err(|e| err(e.to_string()))?;
    writer
        .write_image_data(data)
        .map_err(|e| err(e.to_string()))?;
    writer.finish().map_err(|e| err(e.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn edt_matches_brute_force() {
        let (w, h) = (9, 7);
        let mut mask = vec![false; w * h];
        mask[3 * w + 4] = true;
        mask[w + 1] = true;
        let d = squared_edt(&mask, w, h, true);
        for y in 0..h {
            for x in 0..w {
                let brute = [(4usize, 3usize), (1, 1)]
                    .iter()
                    .map(|&(px, py)| {
                        let dx = x as f32 - px as f32;
                        let dy = y as f32 - py as f32;
                        dx * dx + dy * dy
                    })
                    .fold(f32::MAX, f32::min);
                assert!((d[y * w + x] - brute).abs() < 1e-3, "({x},{y})");
            }
        }
    }
}
