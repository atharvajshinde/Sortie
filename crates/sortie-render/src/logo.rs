//! The marks on the opening card as pixels, worked out from the paths in their
//! SVG files.

/// Scanlines per pixel row.
const SUBROWS: usize = 4;

type Point = [f32; 2];

/// Pixels of one opacity next to each other in a row.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Run {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub alpha: u8,
}

/// Somebody else's mark, shown on the opening card. `tools/marks/flatten.py`
/// writes the files; `assets/CREDITS.md` has their terms.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mark {
    GitHub,
    OpenSource,
    Rust,
}

impl Mark {
    fn svg(self) -> &'static str {
        match self {
            Self::GitHub => include_str!("../../../data/marks/github.svg"),
            Self::OpenSource => include_str!("../../../data/marks/open_source.svg"),
            Self::Rust => include_str!("../../../data/marks/rust.svg"),
        }
    }
}

/// The `viewBox` of every mark.
const MARK_VIEW: [f32; 2] = [100.0, 100.0];
/// A mark at one height, in a single colour.
#[derive(Debug, Clone, PartialEq)]
pub struct Logo {
    pub width: u32,
    pub height: u32,
    pub runs: Vec<Run>,
}

impl Logo {
    /// Draws `mark` `height` pixels high.
    pub fn mark(mark: Mark, height: u32) -> Self {
        Self::from_shapes(vec![paths(mark.svg()).concat()], MARK_VIEW, height)
    }

    fn from_shapes(shapes: Vec<Vec<Vec<Point>>>, view: [f32; 2], height: u32) -> Self {
        let scale = height as f32 / view[1];
        let width = (view[0] * scale).ceil() as u32;
        let mut alpha = vec![0.0_f32; (width * height) as usize];
        for mut shape in shapes {
            for p in shape.iter_mut().flatten() {
                *p = p.map(|v| v * scale);
            }
            let cover = coverage(&shape, width as usize, height as usize);
            for (a, c) in alpha.iter_mut().zip(cover) {
                *a = a.max(c);
            }
        }
        let mut runs: Vec<Run> = Vec::new();
        for (i, a) in alpha.iter().enumerate() {
            let a = (a.min(1.0) * 255.0).round() as u8;
            let (x, y) = (i as u32 % width, i as u32 / width);
            if a == 0 {
                continue;
            }
            match runs.last_mut() {
                Some(r) if r.y == y && r.x + r.width == x && r.alpha == a => r.width += 1,
                _ => runs.push(Run {
                    x,
                    y,
                    width: 1,
                    alpha: a,
                }),
            }
        }
        Self {
            width,
            height,
            runs,
        }
    }
}

/// Every path of an SVG as polylines.
fn paths(svg: &str) -> Vec<Vec<Vec<Point>>> {
    svg.split(" d=\"")
        .skip(1)
        .filter_map(|s| s.split('"').next())
        .map(flatten)
        .collect()
}

/// Turns path data into polylines. Knows the commands the marks use: M, L,
/// H, V, Q, C and Z, all absolute.
fn flatten(d: &str) -> Vec<Vec<Point>> {
    let mut out: Vec<Vec<Point>> = Vec::new();
    let mut rest = d;
    while let Some(command) = rest.chars().next() {
        let args = &rest[command.len_utf8()..];
        let end = args
            .find(|c: char| c.is_ascii_alphabetic())
            .unwrap_or(args.len());
        let n = numbers(&args[..end]);
        rest = &args[end..];
        if command == 'M' {
            out.push(Vec::new());
        }
        let Some(line) = out.last_mut() else { continue };
        let from = line.last().copied().unwrap_or_default();
        match command {
            'M' | 'L' => line.extend(n.as_chunks::<2>().0),
            'H' => line.extend(n.iter().map(|x| [*x, from[1]])),
            'V' => line.extend(n.iter().map(|y| [from[0], *y])),
            'Q' => {
                for q in n.as_chunks::<4>().0 {
                    let a = line.last().copied().unwrap_or_default();
                    let to = |k: usize| a[k] + (q[k] - a[k]) * 2.0 / 3.0;
                    let back = |k: usize| q[k + 2] + (q[k] - q[k + 2]) * 2.0 / 3.0;
                    curve(line, [to(0), to(1)], [back(0), back(1)], [q[2], q[3]], 8);
                }
            }
            'C' => {
                for q in n.as_chunks::<6>().0 {
                    curve(line, [q[0], q[1]], [q[2], q[3]], [q[4], q[5]], 32);
                }
            }
            _ => {}
        }
    }
    out
}

fn numbers(s: &str) -> Vec<f32> {
    s.replace('-', " -")
        .split([' ', ','])
        .filter_map(|n| n.parse().ok())
        .collect()
}

fn curve(line: &mut Vec<Point>, b: Point, c: Point, d: Point, steps: usize) {
    let a = line.last().copied().unwrap_or_default();
    line.extend((1..=steps).map(|i| {
        let t = i as f32 / steps as f32;
        let u = 1.0 - t;
        [0, 1].map(|k| {
            u * u * u * a[k] + 3.0 * u * u * t * b[k] + 3.0 * u * t * t * c[k] + t * t * t * d[k]
        })
    }));
}

/// How much of each pixel the polygons cover, by the non-zero rule.
fn coverage(polygons: &[Vec<Point>], width: usize, height: usize) -> Vec<f32> {
    let mut out = vec![0.0; width * height];
    let mut crossings: Vec<(f32, i32)> = Vec::new();
    for sub in 0..height * SUBROWS {
        let y = (sub as f32 + 0.5) / SUBROWS as f32;
        crossings.clear();
        for polygon in polygons {
            for (i, a) in polygon.iter().enumerate() {
                let b = polygon[(i + 1) % polygon.len()];
                if (a[1] <= y) != (b[1] <= y) {
                    let x = a[0] + (b[0] - a[0]) * (y - a[1]) / (b[1] - a[1]);
                    crossings.push((x, if b[1] > a[1] { 1 } else { -1 }));
                }
            }
        }
        crossings.sort_unstable_by(|a, b| a.0.total_cmp(&b.0));
        let row = &mut out[sub / SUBROWS * width..][..width];
        let mut winding = 0;
        for w in crossings.windows(2) {
            winding += w[0].1;
            if winding != 0 {
                add_span(row, w[0].0, w[1].0);
            }
        }
    }
    out
}

fn add_span(row: &mut [f32], x0: f32, x1: f32) {
    let (x0, x1) = (x0.max(0.0), x1.min(row.len() as f32));
    let last = x1.ceil().max(0.0) as usize;
    for (x, cover) in row.iter_mut().enumerate().take(last).skip(x0 as usize) {
        let part = x1.min(x as f32 + 1.0) - x0.max(x as f32);
        *cover += part.max(0.0) / SUBROWS as f32;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn alpha_at(logo: &Logo, x: u32, y: u32) -> u8 {
        logo.runs
            .iter()
            .find(|r| r.y == y && (r.x..r.x + r.width).contains(&x))
            .map_or(0, |r| r.alpha)
    }

    #[test]
    fn the_marks_are_drawn_with_their_holes() {
        // Per mark: a point in the ink and one that must stay empty.
        for (mark, ink, gap) in [
            (Mark::GitHub, (8, 50), (50, 50)),
            (Mark::OpenSource, (50, 3), (18, 50)),
            (Mark::Rust, (30, 50), (50, 80)),
        ] {
            let drawn = Logo::mark(mark, 100);
            assert_eq!((drawn.width, drawn.height), (100, 100));
            assert_eq!(alpha_at(&drawn, ink.0, ink.1), 255, "{mark:?} ink");
            assert_eq!(alpha_at(&drawn, gap.0, gap.1), 0, "{mark:?} gap");
        }
    }
}
