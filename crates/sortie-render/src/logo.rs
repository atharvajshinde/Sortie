//! The Sortie logo as pixels, worked out from the paths in the README's SVG
//! so the game and the README always show the same drawing. The marks on the
//! opening card are drawn the same way.

use std::f32::consts::FRAC_PI_2;

const SVG: &str = include_str!("../../../docs/media/logo_dark.svg");
/// The SVG's `viewBox`.
const VIEW: [f32; 2] = [396.0, 120.0];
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

/// The studio's logo, drawn by `tools/marks/studio.py`.
const STUDIO: &str = include_str!("../../../docs/media/studio_dark.svg");
const STUDIO_VIEW: [f32; 2] = [400.0, 200.0];
/// The `viewBox` of every mark.
const MARK_VIEW: [f32; 2] = [100.0, 100.0];
/// The logo's jet flying to the right: nose to tail, and wing to wing.
const JET_VIEW: [f32; 2] = [57.0, 36.0];

/// A drawing at one height, in a single colour: the logo, its jet or a mark.
#[derive(Debug, Clone, PartialEq)]
pub struct Logo {
    pub width: u32,
    pub height: u32,
    pub runs: Vec<Run>,
}

impl Logo {
    /// Draws the logo `height` pixels high.
    pub fn new(height: u32) -> Self {
        Self::from_shapes(shapes(), VIEW, height)
    }

    /// Draws `mark` `height` pixels high.
    pub fn mark(mark: Mark, height: u32) -> Self {
        Self::from_shapes(vec![paths(mark.svg()).concat()], MARK_VIEW, height)
    }

    /// Draws the studio's logo `height` pixels high.
    pub fn studio(height: u32) -> Self {
        Self::from_shapes(vec![paths(STUDIO).concat()], STUDIO_VIEW, height)
    }

    /// Draws only the logo's jet, nose to the right, `height` pixels from
    /// wingtip to wingtip.
    pub fn jet(height: u32) -> Self {
        // The path has its nose up, 30 above the origin, and the tail 27 below.
        let jet = paths(SVG).into_iter().nth(2).unwrap_or_default();
        let level = jet
            .iter()
            .map(|p| p.iter().map(|[x, y]| [27.0 - y, 18.0 + x]).collect())
            .collect();
        Self::from_shapes(vec![level], JET_VIEW, height)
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

/// The four paths of the logo as polygons: flight path, runway, jet, letters.
fn shapes() -> Vec<Vec<Vec<Point>>> {
    let paths = paths(SVG);
    let [flight_path, runway, jet, letters] = paths.as_slice() else {
        return Vec::new();
    };
    // Widths, dashes and the jet's placing are the SVG's own.
    let dashes = flight_path.iter().flat_map(|p| dashed(p, 11.0, 7.0));
    let (s, c) = (FRAC_PI_2 + 15f32.to_radians()).sin_cos();
    let placed = jet
        .iter()
        .map(|p| {
            p.iter()
                .map(|[x, y]| [84.0 + x * c - y * s, 31.0 + x * s + y * c])
                .collect()
        })
        .collect();
    vec![
        dashes.flat_map(|p| stroke(&p, 5.0)).collect(),
        runway.iter().flat_map(|p| stroke(p, 9.0)).collect(),
        placed,
        letters.clone(),
    ]
}

/// Turns path data into polylines. Knows the commands the logo uses: M, L,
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

/// Cuts a polyline into dashes `on` long with gaps `off` long.
fn dashed(line: &[Point], on: f32, off: f32) -> Vec<Vec<Point>> {
    let mut out = Vec::new();
    let mut dash = line.first().map(|p| vec![*p]).unwrap_or_default();
    let (mut left, mut drawing) = (on, true);
    for w in line.windows(2) {
        let [mut a, b] = [w[0], w[1]];
        loop {
            let len = (b[0] - a[0]).hypot(b[1] - a[1]);
            if len < left {
                left -= len;
                if drawing {
                    dash.push(b);
                }
                break;
            }
            a = [0, 1].map(|k| a[k] + (b[k] - a[k]) * left / len);
            if drawing {
                dash.push(a);
                out.push(std::mem::take(&mut dash));
            } else {
                dash = vec![a];
            }
            drawing = !drawing;
            left = if drawing { on } else { off };
        }
    }
    if dash.len() > 1 {
        out.push(dash);
    }
    out
}

/// A box around each segment, all wound the same way.
fn stroke(line: &[Point], width: f32) -> Vec<Vec<Point>> {
    line.windows(2)
        .filter_map(|w| {
            let [a, b] = [w[0], w[1]];
            let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
            let len = dx.hypot(dy);
            let (nx, ny) = (-dy / len * width * 0.5, dx / len * width * 0.5);
            (len > 1e-6).then(|| {
                vec![
                    [a[0] + nx, a[1] + ny],
                    [b[0] + nx, b[1] + ny],
                    [b[0] - nx, b[1] - ny],
                    [a[0] - nx, a[1] - ny],
                ]
            })
        })
        .collect()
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

    #[test]
    fn the_studio_logo_is_drawn_with_its_dot() {
        let logo = Logo::studio(200);
        assert_eq!((logo.width, logo.height), (400, 200));
        assert_eq!(alpha_at(&logo, 200, 83), 255, "dot");
        assert_eq!(alpha_at(&logo, 200, 62), 0, "between dot and legs");
        assert_eq!(alpha_at(&logo, 200, 20), 255, "top of the A");
    }

    #[test]
    fn the_jet_flies_to_the_right() {
        let jet = Logo::jet(36);
        assert_eq!((jet.width, jet.height), (57, 36));
        assert_eq!(alpha_at(&jet, 25, 18), 255, "body");
        assert_eq!(alpha_at(&jet, 50, 4), 0, "beside the nose");
        assert!(alpha_at(&jet, 18, 2) > 0, "wingtip");
    }

    #[test]
    fn the_logo_is_drawn_with_its_holes() {
        let logo = Logo::new(120);
        assert_eq!((logo.width, logo.height), (396, 120));
        let at = |x, y| alpha_at(&logo, x, y);
        assert_eq!(at(320, 70), 255, "stem of the i");
        assert_eq!(at(202, 65), 255, "side of the o");
        assert_eq!(at(217, 65), 0, "inside of the o");
        assert_eq!(at(40, 110), 255, "runway");
        assert_eq!(at(84, 31), 255, "jet");
        assert_eq!(at(5, 5), 0, "background");
    }
}
