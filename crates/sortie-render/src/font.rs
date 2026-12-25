//! Sortie's UI and HUD fonts: B612, B612 Bold and B612 Mono
//! (SIL OFL 1.1, sources in `data/fonts/src/`), baked by
//! `sortie-tools bake-font` into one signed-distance-field atlas.
//!
//! A distance field keeps glyph edges sharp at any size from 720p to 4K with
//! a single 512 KiB texture, and lets the overlay shader draw halos by moving
//! the threshold. The atlas and metrics are embedded so the renderer always
//! has text, like its built-in shaders.

use std::fmt;

/// Baked atlas image (8-bit grey).
const ATLAS_PNG: &[u8] = include_bytes!("../../../data/fonts/ui_sdf.png");
/// Baked glyph metrics; format described in `sortie-tools/src/font_bake.rs`.
const METRICS: &str = include_str!("../../../data/fonts/ui_sdf.txt");

/// A font face in the atlas.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Face {
    /// B612 Regular: body text.
    Ui,
    /// B612 Bold: titles, buttons, selected items.
    UiMedium,
    /// B612 Mono: figures and HUD symbology, so digits never shift.
    Mono,
}

impl Face {
    const COUNT: usize = 3;

    fn index(self) -> usize {
        match self {
            Self::Ui => 0,
            Self::UiMedium => 1,
            Self::Mono => 2,
        }
    }
}

/// Texture rectangle in normalised coordinates.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct UvRect {
    /// Left.
    pub u0: f32,
    /// Top.
    pub v0: f32,
    /// Right.
    pub u1: f32,
    /// Bottom.
    pub v1: f32,
}

/// One glyph's placement. Lengths are in em, y grows downwards from the
/// baseline.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Glyph {
    /// Pen advance.
    pub advance: f32,
    /// Quad left edge relative to the pen.
    pub x0: f32,
    /// Quad top edge relative to the baseline (negative above it).
    pub y0: f32,
    /// Quad right edge.
    pub x1: f32,
    /// Quad bottom edge.
    pub y1: f32,
    /// Atlas rectangle; empty for blank glyphs such as space.
    pub uv: UvRect,
    /// `false` for glyphs with no ink.
    pub inked: bool,
}

#[derive(Debug, Clone)]
struct FaceData {
    ascent: f32,
    descent: f32,
    line_gap: f32,
    /// Printable ASCII, indexed by `ch - ' '`.
    ascii: Vec<Option<Glyph>>,
    /// The few non-ASCII symbols, searched linearly.
    extra: Vec<(char, Glyph)>,
}

impl FaceData {
    fn glyph(&self, ch: char) -> Option<&Glyph> {
        let c = ch as u32;
        if (0x20..0x7F).contains(&c) {
            self.ascii[(c - 0x20) as usize].as_ref()
        } else {
            self.extra.iter().find(|(e, _)| *e == ch).map(|(_, g)| g)
        }
    }
}

/// Error decoding the embedded font data. Only a broken build can cause it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FontError(String);

impl fmt::Display for FontError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "embedded font atlas: {}", self.0)
    }
}

impl std::error::Error for FontError {}

/// The decoded atlas and glyph tables.
#[derive(Debug, Clone)]
pub struct FontAtlas {
    /// Atlas width in texels.
    pub width: u32,
    /// Atlas height in texels.
    pub height: u32,
    /// `width * height` distance bytes, row 0 first. 128 is the outline,
    /// larger is inside.
    pub pixels: Vec<u8>,
    /// Atlas pixels per em.
    pub em_px: f32,
    /// Distance range either side of the outline, in atlas pixels.
    pub spread_px: f32,
    faces: Vec<FaceData>,
    solid: UvRect,
}

impl FontAtlas {
    /// Decodes the embedded atlas.
    pub fn load() -> Result<Self, FontError> {
        let (width, height, pixels) = decode_grey_png(ATLAS_PNG)?;
        let mut atlas = parse_metrics(METRICS, width, height)?;
        atlas.pixels = pixels;
        Ok(atlas)
    }

    /// Glyph for `ch` in `face`; unknown characters fall back to `?`.
    pub fn glyph(&self, face: Face, ch: char) -> &Glyph {
        let f = &self.faces[face.index()];
        f.glyph(ch).or_else(|| f.glyph('?')).unwrap_or(&BLANK_GLYPH)
    }

    /// Distance from the top of a line box to the baseline, in em.
    pub fn ascent(&self, face: Face) -> f32 {
        self.faces[face.index()].ascent
    }

    /// Recommended distance between baselines, in em.
    pub fn line_height(&self, face: Face) -> f32 {
        let f = &self.faces[face.index()];
        f.ascent - f.descent + f.line_gap
    }

    /// Width of `text` on one line at `size_px` pixels per em.
    pub fn text_width(&self, face: Face, size_px: f32, text: &str) -> f32 {
        text.chars()
            .map(|c| self.glyph(face, c).advance)
            .sum::<f32>()
            * size_px
    }

    /// Normalised UV of a point strictly inside the solid cell.
    pub fn solid_uv(&self) -> UvRect {
        self.solid
    }
}

const BLANK_GLYPH: Glyph = Glyph {
    advance: 0.25,
    x0: 0.0,
    y0: 0.0,
    x1: 0.0,
    y1: 0.0,
    uv: UvRect {
        u0: 0.0,
        v0: 0.0,
        u1: 0.0,
        v1: 0.0,
    },
    inked: false,
};

fn decode_grey_png(bytes: &[u8]) -> Result<(u32, u32, Vec<u8>), FontError> {
    let err = |e: &dyn fmt::Display| FontError(e.to_string());
    let decoder = png::Decoder::new(std::io::Cursor::new(bytes));
    let mut reader = decoder.read_info().map_err(|e| err(&e))?;
    let size = reader
        .output_buffer_size()
        .ok_or_else(|| FontError("image too large".to_owned()))?;
    let mut buf = vec![0u8; size];
    let info = reader.next_frame(&mut buf).map_err(|e| err(&e))?;
    if info.color_type != png::ColorType::Grayscale || info.bit_depth != png::BitDepth::Eight {
        return Err(FontError(format!(
            "expected 8-bit grey, got {:?} {:?}",
            info.color_type, info.bit_depth
        )));
    }
    buf.truncate(info.buffer_size());
    Ok((info.width, info.height, buf))
}

fn parse_metrics(text: &str, width: u32, height: u32) -> Result<FontAtlas, FontError> {
    let bad = |line: &str| FontError(format!("bad metrics line `{line}`"));
    let mut lines = text.lines();
    let header = lines.next().ok_or_else(|| bad(""))?;
    let h: Vec<&str> = header.split_whitespace().collect();
    if h.len() != 6 || h[0] != "sortie-sdf-font" || h[1] != "1" {
        return Err(bad(header));
    }
    let num = |s: &str, line: &str| s.parse::<f32>().map_err(|_| bad(line));
    let em_px = num(h[2], header)?;
    let spread_px = num(h[3], header)?;
    if num(h[4], header)? as u32 != width || num(h[5], header)? as u32 != height {
        return Err(FontError("metrics and image sizes differ".to_owned()));
    }
    let (wf, hf) = (width as f32, height as f32);
    let mut faces: Vec<FaceData> = Vec::new();
    let mut solid = None;
    for line in lines {
        let f: Vec<&str> = line.split_whitespace().collect();
        match f.first().copied() {
            Some("solid") if f.len() == 5 => {
                let x = num(f[1], line)?;
                let y = num(f[2], line)?;
                let w = num(f[3], line)?;
                let hh = num(f[4], line)?;
                let u = (x + w * 0.5) / wf;
                let v = (y + hh * 0.5) / hf;
                solid = Some(UvRect {
                    u0: u,
                    v0: v,
                    u1: u,
                    v1: v,
                });
            }
            Some("face") if f.len() == 5 => faces.push(FaceData {
                ascent: num(f[2], line)?,
                descent: num(f[3], line)?,
                line_gap: num(f[4], line)?,
                ascii: vec![None; 0x7F - 0x20],
                extra: Vec::new(),
            }),
            Some("g") if f.len() == 11 => {
                let face = faces.last_mut().ok_or_else(|| bad(line))?;
                let cp = f[1].parse::<u32>().map_err(|_| bad(line))?;
                let ch = char::from_u32(cp).ok_or_else(|| bad(line))?;
                let v: Vec<f32> = f[2..]
                    .iter()
                    .map(|s| num(s, line))
                    .collect::<Result<_, _>>()?;
                let glyph = Glyph {
                    advance: v[0],
                    x0: v[1],
                    y0: v[2],
                    x1: v[3],
                    y1: v[4],
                    uv: UvRect {
                        u0: v[5] / wf,
                        v0: v[6] / hf,
                        u1: (v[5] + v[7]) / wf,
                        v1: (v[6] + v[8]) / hf,
                    },
                    inked: v[7] > 0.0 && v[8] > 0.0,
                };
                if (0x20..0x7F).contains(&cp) {
                    face.ascii[(cp - 0x20) as usize] = Some(glyph);
                } else {
                    face.extra.push((ch, glyph));
                }
            }
            Some(_) => return Err(bad(line)),
            None => {}
        }
    }
    if faces.len() != Face::COUNT {
        return Err(FontError(format!(
            "expected {} faces, found {}",
            Face::COUNT,
            faces.len()
        )));
    }
    Ok(FontAtlas {
        width,
        height,
        pixels: Vec::new(),
        em_px,
        spread_px,
        faces,
        solid: solid.ok_or_else(|| FontError("no solid cell".to_owned()))?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn atlas() -> FontAtlas {
        FontAtlas::load().expect("embedded atlas decodes")
    }

    #[test]
    fn every_face_has_printable_ascii() {
        let a = atlas();
        for face in [Face::Ui, Face::UiMedium, Face::Mono] {
            for c in ' '..='~' {
                let g = a.faces[face.index()].glyph(c);
                assert!(g.is_some(), "{face:?} lacks {c:?}");
                assert_eq!(g.map(|g| g.inked), Some(c != ' '), "{face:?} {c:?}");
            }
            for c in ['°', '©', 'ø', 'å'] {
                assert!(a.faces[face.index()].glyph(c).is_some(), "{face:?} {c}");
            }
        }
    }

    #[test]
    fn solid_cell_and_glyph_ink_are_where_the_metrics_say() {
        let a = atlas();
        assert_eq!(a.pixels.len(), (a.width * a.height) as usize);
        let at = |u: f32, v: f32| {
            let x = (u * a.width as f32) as u32;
            let y = (v * a.height as f32) as u32;
            a.pixels[(y * a.width + x) as usize]
        };
        let s = a.solid_uv();
        assert_eq!(at(s.u0, s.v0), 255);
        // The centre of 'I' is inside the stem; its padded corner is outside.
        let g = a.glyph(Face::Ui, 'I');
        assert!(at((g.uv.u0 + g.uv.u1) * 0.5, (g.uv.v0 + g.uv.v1) * 0.5) > 128);
        assert!(at(g.uv.u0, g.uv.v0) < 60);
    }

    #[test]
    fn mono_digits_share_one_advance() {
        let a = atlas();
        let w0 = a.glyph(Face::Mono, '0').advance;
        for c in '1'..='9' {
            assert!((a.glyph(Face::Mono, c).advance - w0).abs() < 1e-4, "{c}");
        }
        assert!((a.text_width(Face::Mono, 10.0, "1234") - 40.0 * w0).abs() < 1e-3);
    }

    #[test]
    fn unknown_characters_fall_back_to_question_mark() {
        let a = atlas();
        assert_eq!(a.glyph(Face::Ui, 'é'), a.glyph(Face::Ui, '?'));
        assert_ne!(a.glyph(Face::Ui, 'A'), a.glyph(Face::Ui, '?'));
    }

    #[test]
    fn line_metrics_are_plausible() {
        let a = atlas();
        for face in [Face::Ui, Face::UiMedium, Face::Mono] {
            let asc = a.ascent(face);
            assert!((0.7..1.1).contains(&asc), "{face:?} ascent {asc}");
            assert!(a.line_height(face) > asc);
        }
    }
}
