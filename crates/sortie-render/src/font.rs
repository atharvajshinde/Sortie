//! Sortie's built-in bitmap font and its texture atlas.
//!
//! The glyphs are an original 5x8 pixel design made for Sortie (rows 0..=6
//! hold capitals and the x-height body, with row 6 the baseline; row 7 is
//! for descenders). Each glyph is written as eight `|`-separated rows of
//! five characters, `#` for ink and space for background, so the font can be
//! reviewed and edited as text.

/// Glyph cell width in font pixels (ink area).
pub const GLYPH_WIDTH: u32 = 5;
/// Glyph cell height in font pixels, including the descender row.
pub const GLYPH_HEIGHT: u32 = 8;
/// Horizontal advance per character in font pixels.
pub const ADVANCE: u32 = 6;
/// Recommended line height in font pixels.
pub const LINE_HEIGHT: u32 = 10;

/// Printable ASCII, in order from `' '` (0x20) to `'~'` (0x7E).
const GLYPHS: [(char, &str); 95] = [
    (' ', "     |     |     |     |     |     |     |     "),
    ('!', "  #  |  #  |  #  |  #  |  #  |     |  #  |     "),
    ('"', " # # | # # |     |     |     |     |     |     "),
    ('#', " # # | # # |#####| # # |#####| # # | # # |     "),
    ('$', "  #  | ####|# #  | ### |  # #|#### |  #  |     "),
    ('%', "##   |##  #|   # |  #  | #   |#  ##|   ##|     "),
    ('&', " ##  |#  # |# #  | #   |# # #|#  # | ## #|     "),
    ('\'', "  #  |  #  |     |     |     |     |     |     "),
    ('(', "   # |  #  | #   | #   | #   |  #  |   # |     "),
    (')', " #   |  #  |   # |   # |   # |  #  | #   |     "),
    ('*', "     |  #  |# # #| ### |# # #|  #  |     |     "),
    ('+', "     |  #  |  #  |#####|  #  |  #  |     |     "),
    (',', "     |     |     |     |     |  #  |  #  | #   "),
    ('-', "     |     |     |#####|     |     |     |     "),
    ('.', "     |     |     |     |     |     |  #  |     "),
    ('/', "    #|    #|   # |  #  | #   |#    |#    |     "),
    ('0', " ### |#   #|#  ##|# # #|##  #|#   #| ### |     "),
    ('1', "  #  | ##  |  #  |  #  |  #  |  #  | ### |     "),
    ('2', " ### |#   #|    #|   # |  #  | #   |#####|     "),
    ('3', "#####|   # |  #  |   # |    #|#   #| ### |     "),
    ('4', "   # |  ## | # # |#  # |#####|   # |   # |     "),
    ('5', "#####|#    |#### |    #|    #|#   #| ### |     "),
    ('6', "  ## | #   |#    |#### |#   #|#   #| ### |     "),
    ('7', "#####|    #|   # |  #  | #   | #   | #   |     "),
    ('8', " ### |#   #|#   #| ### |#   #|#   #| ### |     "),
    ('9', " ### |#   #|#   #| ####|    #|   # | ##  |     "),
    (':', "     |     |  #  |     |     |  #  |     |     "),
    (';', "     |     |  #  |     |     |  #  |  #  | #   "),
    ('<', "   # |  #  | #   |#    | #   |  #  |   # |     "),
    ('=', "     |     |#####|     |#####|     |     |     "),
    ('>', " #   |  #  |   # |    #|   # |  #  | #   |     "),
    ('?', " ### |#   #|    #|   # |  #  |     |  #  |     "),
    ('@', " ### |#   #|# ###|# # #|# ###|#    | ####|     "),
    ('A', " ### |#   #|#   #|#####|#   #|#   #|#   #|     "),
    ('B', "#### |#   #|#   #|#### |#   #|#   #|#### |     "),
    ('C', " ### |#   #|#    |#    |#    |#   #| ### |     "),
    ('D', "#### |#   #|#   #|#   #|#   #|#   #|#### |     "),
    ('E', "#####|#    |#    |#### |#    |#    |#####|     "),
    ('F', "#####|#    |#    |#### |#    |#    |#    |     "),
    ('G', " ### |#   #|#    |# ###|#   #|#   #| ####|     "),
    ('H', "#   #|#   #|#   #|#####|#   #|#   #|#   #|     "),
    ('I', " ### |  #  |  #  |  #  |  #  |  #  | ### |     "),
    ('J', "  ###|   # |   # |   # |   # |#  # | ##  |     "),
    ('K', "#   #|#  # |# #  |##   |# #  |#  # |#   #|     "),
    ('L', "#    |#    |#    |#    |#    |#    |#####|     "),
    ('M', "#   #|## ##|# # #|# # #|#   #|#   #|#   #|     "),
    ('N', "#   #|#   #|##  #|# # #|#  ##|#   #|#   #|     "),
    ('O', " ### |#   #|#   #|#   #|#   #|#   #| ### |     "),
    ('P', "#### |#   #|#   #|#### |#    |#    |#    |     "),
    ('Q', " ### |#   #|#   #|#   #|# # #|#  # | ## #|     "),
    ('R', "#### |#   #|#   #|#### |# #  |#  # |#   #|     "),
    ('S', " ####|#    |#    | ### |    #|    #|#### |     "),
    ('T', "#####|  #  |  #  |  #  |  #  |  #  |  #  |     "),
    ('U', "#   #|#   #|#   #|#   #|#   #|#   #| ### |     "),
    ('V', "#   #|#   #|#   #|#   #|#   #| # # |  #  |     "),
    ('W', "#   #|#   #|#   #|# # #|# # #|# # #| # # |     "),
    ('X', "#   #|#   #| # # |  #  | # # |#   #|#   #|     "),
    ('Y', "#   #|#   #| # # |  #  |  #  |  #  |  #  |     "),
    ('Z', "#####|    #|   # |  #  | #   |#    |#####|     "),
    ('[', " ### | #   | #   | #   | #   | #   | ### |     "),
    ('\\', "#    |#    | #   |  #  |   # |    #|    #|     "),
    (']', " ### |   # |   # |   # |   # |   # | ### |     "),
    ('^', "  #  | # # |#   #|     |     |     |     |     "),
    ('_', "     |     |     |     |     |     |     |#####"),
    ('`', " #   |  #  |     |     |     |     |     |     "),
    ('a', "     |     | ### |    #| ####|#   #| ####|     "),
    ('b', "#    |#    |# ## |##  #|#   #|#   #|#### |     "),
    ('c', "     |     | ### |#    |#    |#   #| ### |     "),
    ('d', "    #|    #| ## #|#  ##|#   #|#   #| ####|     "),
    ('e', "     |     | ### |#   #|#####|#    | ### |     "),
    ('f', "  ## | #  #| #   |###  | #   | #   | #   |     "),
    ('g', "     |     | ####|#   #|#   #| ####|    #| ### "),
    ('h', "#    |#    |# ## |##  #|#   #|#   #|#   #|     "),
    ('i', "  #  |     | ##  |  #  |  #  |  #  | ### |     "),
    ('j', "   # |     |  ## |   # |   # |   # |#  # | ##  "),
    ('k', "#    |#    |#  # |# #  |##   |# #  |#  # |     "),
    ('l', " ##  |  #  |  #  |  #  |  #  |  #  | ### |     "),
    ('m', "     |     |## # |# # #|# # #|#   #|#   #|     "),
    ('n', "     |     |# ## |##  #|#   #|#   #|#   #|     "),
    ('o', "     |     | ### |#   #|#   #|#   #| ### |     "),
    ('p', "     |     |#### |#   #|#   #|#### |#    |#    "),
    ('q', "     |     | ####|#   #|#   #| ####|    #|    #"),
    ('r', "     |     |# ## |##  #|#    |#    |#    |     "),
    ('s', "     |     | ####|#    | ### |    #|#### |     "),
    ('t', " #   | #   |###  | #   | #   | #  #|  ## |     "),
    ('u', "     |     |#   #|#   #|#   #|#  ##| ## #|     "),
    ('v', "     |     |#   #|#   #|#   #| # # |  #  |     "),
    ('w', "     |     |#   #|#   #|# # #|# # #| # # |     "),
    ('x', "     |     |#   #| # # |  #  | # # |#   #|     "),
    ('y', "     |     |#   #|#   #|#   #| ####|    #| ### "),
    ('z', "     |     |#####|   # |  #  | #   |#####|     "),
    ('{', "   ##|  #  |  #  | #   |  #  |  #  |   ##|     "),
    ('|', "  #  |  #  |  #  |  #  |  #  |  #  |  #  |  #  "),
    ('}', "##   |  #  |  #  |   # |  #  |  #  |##   |     "),
    ('~', "     |     | #   |# # #|   # |     |     |     "),
];

/// Atlas cell size in texels: the glyph plus one texel of empty padding on
/// the right and bottom so nearest/linear sampling never bleeds.
const CELL_W: u32 = GLYPH_WIDTH + 1;
const CELL_H: u32 = GLYPH_HEIGHT + 1;
const COLUMNS: u32 = 16;
/// 95 glyphs plus one solid "white" cell used for untextured quads.
const CELLS: u32 = 96;
const ROWS: u32 = CELLS.div_ceil(COLUMNS);

/// Texture coordinates of one atlas cell, `v` growing downwards (row 0 of the
/// atlas image is uploaded first, so it sits at `v = 0`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct UvRect {
    /// Left `u`.
    pub u0: f32,
    /// Top `v`.
    pub v0: f32,
    /// Right `u`.
    pub u1: f32,
    /// Bottom `v`.
    pub v1: f32,
}

/// The rasterised font: a single-channel coverage image plus lookup.
#[derive(Debug, Clone)]
pub struct FontAtlas {
    /// Atlas width in texels.
    pub width: u32,
    /// Atlas height in texels.
    pub height: u32,
    /// `width * height` coverage bytes (0 or 255), row 0 first.
    pub pixels: Vec<u8>,
}

impl FontAtlas {
    /// Rasterises the built-in font.
    pub fn build() -> Self {
        let width = COLUMNS * CELL_W;
        let height = ROWS * CELL_H;
        let mut pixels = vec![0u8; (width * height) as usize];
        for (index, (_, rows)) in GLYPHS.iter().enumerate() {
            let (cx, cy) = cell_origin(index as u32);
            for (y, row) in rows.split('|').enumerate() {
                for (x, ch) in row.chars().enumerate() {
                    if ch == '#' {
                        let px = cx + x as u32;
                        let py = cy + y as u32;
                        pixels[(py * width + px) as usize] = 255;
                    }
                }
            }
        }
        // The last cell is solid so untextured quads can share the batch.
        let (cx, cy) = cell_origin(CELLS - 1);
        for y in 0..GLYPH_HEIGHT {
            for x in 0..GLYPH_WIDTH {
                pixels[((cy + y) * width + cx + x) as usize] = 255;
            }
        }
        Self {
            width,
            height,
            pixels,
        }
    }

    /// Returns `true` when glyph pixel `(x, y)` (within `0..GLYPH_WIDTH`,
    /// `0..GLYPH_HEIGHT`) is inked for `ch`.
    pub fn glyph_inked(&self, ch: char, x: u32, y: u32) -> bool {
        if x >= GLYPH_WIDTH || y >= GLYPH_HEIGHT {
            return false;
        }
        let index = match ch {
            ' '..='~' => ch as u32 - ' ' as u32,
            _ => '?' as u32 - ' ' as u32,
        };
        let (cx, cy) = cell_origin(index);
        self.pixels[((cy + y) * self.width + (cx + x)) as usize] != 0
    }

    /// Texture coordinates of the glyph for `ch`; characters outside printable
    /// ASCII render as `?`.
    pub fn glyph_uv(&self, ch: char) -> UvRect {
        let index = match ch {
            ' '..='~' => ch as u32 - ' ' as u32,
            _ => '?' as u32 - ' ' as u32,
        };
        self.cell_uv(index, GLYPH_WIDTH, GLYPH_HEIGHT)
    }

    /// UV rectangle strictly inside the solid cell, for untextured quads.
    pub fn white_uv(&self) -> UvRect {
        let (cx, cy) = cell_origin(CELLS - 1);
        // Sample the centre texel region to be immune to filtering.
        let u = (cx as f32 + 2.5) / self.width as f32;
        let v = (cy as f32 + 3.5) / self.height as f32;
        UvRect {
            u0: u,
            v0: v,
            u1: u,
            v1: v,
        }
    }

    fn cell_uv(&self, index: u32, w: u32, h: u32) -> UvRect {
        let (cx, cy) = cell_origin(index);
        UvRect {
            u0: cx as f32 / self.width as f32,
            v0: cy as f32 / self.height as f32,
            u1: (cx + w) as f32 / self.width as f32,
            v1: (cy + h) as f32 / self.height as f32,
        }
    }
}

fn cell_origin(index: u32) -> (u32, u32) {
    ((index % COLUMNS) * CELL_W, (index / COLUMNS) * CELL_H)
}

/// Width in font pixels of `text` rendered on one line.
pub fn text_width(text: &str) -> u32 {
    let n = text.chars().count() as u32;
    if n == 0 { 0 } else { n * ADVANCE - 1 }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn covers_printable_ascii_in_order() {
        for (i, (ch, _)) in GLYPHS.iter().enumerate() {
            assert_eq!(*ch as u32, 0x20 + i as u32, "glyph {i} is {ch:?}");
        }
    }

    #[test]
    fn every_glyph_is_five_by_eight() {
        for (ch, rows) in GLYPHS {
            let rows: Vec<&str> = rows.split('|').collect();
            assert_eq!(rows.len(), GLYPH_HEIGHT as usize, "{ch:?} row count");
            for row in rows {
                assert_eq!(
                    row.chars().count(),
                    GLYPH_WIDTH as usize,
                    "{ch:?} row {row:?}"
                );
                assert!(row.chars().all(|c| c == '#' || c == ' '), "{ch:?} bad char");
            }
        }
    }

    #[test]
    fn only_space_is_blank() {
        for (ch, rows) in GLYPHS {
            let inked = rows.contains('#');
            assert_eq!(inked, ch != ' ', "{ch:?}");
        }
    }

    #[test]
    fn descenders_only_where_expected() {
        for (ch, rows) in GLYPHS {
            let last = rows.split('|').nth(7).unwrap_or("");
            let has = last.contains('#');
            let expected = matches!(ch, ',' | ';' | '_' | 'g' | 'j' | 'p' | 'q' | 'y' | '|');
            assert_eq!(has, expected, "{ch:?} descender");
        }
    }

    #[test]
    fn atlas_contains_glyph_ink_and_white_cell() {
        let atlas = FontAtlas::build();
        assert_eq!(atlas.pixels.len(), (atlas.width * atlas.height) as usize);
        // 'A' top row is " ### ": texels 1..=3 inked, 0 and 4 empty.
        let (cx, cy) = cell_origin('A' as u32 - 0x20);
        let at = |x: u32, y: u32| atlas.pixels[(y * atlas.width + x) as usize];
        assert_eq!(at(cx, cy), 0);
        assert_eq!(at(cx + 1, cy), 255);
        assert_eq!(at(cx + 3, cy), 255);
        assert_eq!(at(cx + 4, cy), 0);
        // Padding column after the glyph is empty.
        assert_eq!(at(cx + 5, cy), 0);
        // White cell is solid at its sample point.
        let w = atlas.white_uv();
        let wx = (w.u0 * atlas.width as f32) as u32;
        let wy = (w.v0 * atlas.height as f32) as u32;
        assert_eq!(at(wx, wy), 255);
    }

    #[test]
    fn unknown_characters_map_to_question_mark() {
        let atlas = FontAtlas::build();
        assert_eq!(atlas.glyph_uv('é'), atlas.glyph_uv('?'));
        assert_ne!(atlas.glyph_uv('A'), atlas.glyph_uv('?'));
    }

    #[test]
    fn text_width_counts_advances() {
        assert_eq!(text_width(""), 0);
        assert_eq!(text_width("A"), 5);
        assert_eq!(text_width("AB"), 11);
    }
}
