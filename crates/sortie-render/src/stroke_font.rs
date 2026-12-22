//! Single-stroke vector font for cockpit displays, like the symbol generators
//! of real avionics. Original design on a 4 x 6 unit grid.

/// Horizontal advance from one glyph to the next, in grid units.
pub const ADVANCE: f32 = 5.6;
/// Capital height in grid units.
pub const CAP_HEIGHT: f32 = 6.0;

/// Polylines of `ch`, separated by `;`. Every two digits are one `x y` point
/// with y upwards. Unknown characters are blank.
fn strokes(ch: char) -> &'static str {
    match ch.to_ascii_uppercase() {
        'A' => "0004264440;0242",
        'B' => "00063645443303;3342413000",
        'C' => "4536160501103041",
        'D' => "00062644422000",
        'E' => "46060040;0333",
        'F' => "460600;0333",
        'G' => "45361605011030414323",
        'H' => "0006;4046;0343",
        'I' => "1030;2026;1636",
        'J' => "4641301001",
        'K' => "0006;460340",
        'L' => "060040",
        'M' => "0006234640",
        'N' => "00064046",
        'O' | '0' => "103041453616050110",
        'P' => "00063645443303",
        'Q' => "103041453616050110;2240",
        'R' => "00063645443303;2340",
        'S' => "4536160504334241301001",
        'T' => "0646;2620",
        'U' => "060110304146",
        'V' => "062046",
        'W' => "0610233046",
        'X' => "0046;0640",
        'Y' => "062346;2320",
        'Z' => "06460040",
        '1' => "152620;1030",
        '2' => "05163645440040",
        '3' => "0516364544334241301001;1333",
        '4' => "30360242",
        '5' => "460603334241301001",
        '6' => "4536160501103041423303",
        '7' => "064610",
        '8' => "13040516364544334241301001021333",
        '9' => "0110304145361605041343",
        '.' => "2021",
        '-' => "1333",
        '+' => "1333;2224",
        '/' => "0046",
        ':' => "2122;2425",
        '<' => "450341",
        '>' => "054301",
        '=' => "0242;0444",
        '%' => "0046;0506161505;3031414030",
        _ => "",
    }
}

/// Calls `line(x0, y0, x1, y1)` in grid units for every stroke of `text`,
/// starting at x = 0 on the baseline with y upwards.
pub fn for_each_segment(text: &str, mut line: impl FnMut(f32, f32, f32, f32)) {
    for (i, ch) in text.chars().enumerate() {
        let x0 = i as f32 * ADVANCE;
        for poly in strokes(ch).split(';') {
            let points = poly.as_bytes().as_chunks::<2>().0;
            let at = |p: &[u8; 2]| (x0 + f32::from(p[0] - b'0'), f32::from(p[1] - b'0'));
            for pair in points.windows(2) {
                let (a, b) = (at(&pair[0]), at(&pair[1]));
                line(a.0, a.1, b.0, b.1);
            }
        }
    }
}

/// Width of `text` in grid units.
pub fn width(text: &str) -> f32 {
    (text.chars().count() as f32 * ADVANCE - (ADVANCE - 4.0)).max(0.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn glyphs_are_well_formed_and_distinct() {
        let mut seen = std::collections::HashMap::new();
        for ch in "ABCDEFGHIJKLMNOPQRSTUVWXYZ123456789.-+/:<>=%".chars() {
            let s = strokes(ch);
            assert!(!s.is_empty(), "{ch} has no strokes");
            for poly in s.split(';') {
                assert!(poly.len() >= 4 && poly.len() % 2 == 0, "{ch}: {poly}");
                for p in poly.as_bytes().as_chunks::<2>().0 {
                    assert!((b'0'..=b'4').contains(&p[0]), "{ch} x out of grid");
                    assert!((b'0'..=b'6').contains(&p[1]), "{ch} y out of grid");
                }
            }
            assert_eq!(seen.insert(s, ch), None, "{ch} looks like another glyph");
        }
    }

    #[test]
    fn unknown_characters_are_blank_but_take_space() {
        let mut n = 0;
        for_each_segment("~ ", |_, _, _, _| n += 1);
        assert_eq!(n, 0);
        assert!((width("AB") - 9.6).abs() < 1e-5);
    }
}
