//! Pictures of trees and small plants, painted by the program itself: many
//! small dabs of leaf or needle, from the back to the front.

use super::Rng;

/// A picture being painted, sRGB with coverage, row 0 at the foot.
struct Canvas {
    width: usize,
    height: usize,
    rgba: Vec<u8>,
}

impl Canvas {
    fn new(width: usize, height: usize) -> Self {
        Self {
            width,
            height,
            rgba: vec![0; width * height * 4],
        }
    }

    /// An ellipse at `at` with half axes `size`, turned by `turn`, in cell
    /// `cell` of width `side`. All in units of `side`. Its lower edge is
    /// darker, so that dabs stand off each other.
    fn dab(&mut self, cell: Cell, at: [f64; 2], size: [f64; 2], turn: f64, rgb: [f64; 3]) {
        let s = cell.side as f64;
        let (sin, cos) = turn.sin_cos();
        let reach = size[0].max(size[1]);
        let span = |c: f64, max: usize| {
            let a = ((c - reach) * s).floor().max(0.0) as usize;
            let b = (((c + reach) * s).ceil().max(0.0) as usize).min(max);
            a..b
        };
        for j in span(at[1], self.height) {
            for i in span(at[0], cell.side) {
                // A clear column at both sides keeps cells apart.
                if i == 0 || i + 1 >= cell.side {
                    continue;
                }
                let x = (i as f64 + 0.5) / s - at[0];
                let y = (j as f64 + 0.5) / s - at[1];
                let (u, v) = ((x * cos + y * sin) / size[0], (y * cos - x * sin) / size[1]);
                let r2 = u * u + v * v;
                if r2 > 1.0 {
                    continue;
                }
                let light = 0.86 + 0.22 * (y / reach);
                let o = (j * self.width + cell.index * cell.side + i) * 4;
                for (k, c) in rgb.iter().enumerate() {
                    self.rgba[o + k] = ((c * light).clamp(0.0, 1.0) * 255.0) as u8;
                }
                self.rgba[o + 3] = 255;
            }
        }
    }

    /// A tapering stroke from `a` to `b`.
    fn stroke(&mut self, cell: Cell, a: [f64; 2], b: [f64; 2], wide: [f64; 2], rgb: [f64; 3]) {
        let len = (b[0] - a[0]).hypot(b[1] - a[1]);
        let n = (len * cell.side as f64).ceil().max(1.0) as usize;
        for k in 0..=n {
            let t = k as f64 / n as f64;
            let at = [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t];
            let r = (wide[0] + (wide[1] - wide[0]) * t).max(0.6 / cell.side as f64);
            self.dab(cell, at, [r, r], 0.0, rgb);
        }
    }

    /// Spreads the colour of painted texels into empty ones, so that smaller
    /// mip levels have no dark fringe.
    fn bleed(mut self) -> Vec<u8> {
        for _ in 0..8 {
            let old = self.rgba.clone();
            for j in 0..self.height {
                for i in 0..self.width {
                    let o = (j * self.width + i) * 4;
                    if old[o + 3] != 0 || old[o..o + 3] != [0, 0, 0] {
                        continue;
                    }
                    let near = [(-1i64, 0i64), (1, 0), (0, -1), (0, 1)]
                        .iter()
                        .find_map(|d| {
                            let x = usize::try_from(i as i64 + d.0).ok()?;
                            let y = usize::try_from(j as i64 + d.1).ok()?;
                            if x >= self.width || y >= self.height {
                                return None;
                            }
                            let k = (y * self.width + x) * 4;
                            (old[k..k + 3] != [0, 0, 0]).then_some(k)
                        });
                    if let Some(k) = near {
                        self.rgba[o..o + 3].copy_from_slice(&old[k..k + 3]);
                    }
                }
            }
        }
        self.rgba
    }
}

/// A square of the atlas `side` texels wide; pictures may be taller.
#[derive(Debug, Clone, Copy)]
struct Cell {
    index: usize,
    side: usize,
}

fn mixed(a: [f64; 3], b: [f64; 3], t: f64) -> [f64; 3] {
    [0, 1, 2].map(|k| a[k] + (b[k] - a[k]) * t)
}

fn scaled(c: [f64; 3], k: f64) -> [f64; 3] {
    c.map(|v| v * k)
}

/// Silhouettes of the tree atlas, side by side, each twice as tall as wide:
/// two pines, two spruces, two cottonwoods, two birches.
pub(super) const TREES: usize = 8;

/// First silhouette for a tree of this kind; the variant is added.
pub(super) fn tree_cell(north: bool, broadleaf: bool) -> u8 {
    u8::from(north) * 2 + u8::from(broadleaf) * 4
}

pub(super) fn tree_atlas(side: usize) -> Vec<u8> {
    let mut c = Canvas::new(side * TREES, side * 2);
    for index in 0..TREES {
        let cell = Cell { index, side };
        let mut rng = Rng::new(0x7ee5_a71a, index as i64, 1);
        match index {
            0 | 1 => conifer(&mut c, cell, &mut rng, false),
            2 | 3 => conifer(&mut c, cell, &mut rng, true),
            4 | 5 => broadleaf(&mut c, cell, &mut rng, false),
            _ => broadleaf(&mut c, cell, &mut rng, true),
        }
    }
    c.bleed()
}

/// A tree of whorled branches. Spruces are dense and pointed to the ground;
/// pines are open, with a bare lower trunk.
fn conifer(c: &mut Canvas, cell: Cell, rng: &mut Rng, spruce: bool) {
    const TOP: f64 = 1.96;
    let bark = if spruce {
        [0.24, 0.20, 0.17]
    } else {
        [0.36, 0.25, 0.18]
    };
    let (dark, light) = if spruce {
        ([0.085, 0.135, 0.085], [0.24, 0.33, 0.19])
    } else {
        ([0.11, 0.155, 0.10], [0.31, 0.37, 0.23])
    };
    let lean = 0.03 * (rng.next() - 0.5);
    let trunk = |y: f64| 0.5 + lean * y;
    c.stroke(
        cell,
        [trunk(0.0), 0.0],
        [trunk(TOP), TOP],
        [0.026, 0.004],
        bark,
    );
    let foot = if spruce {
        0.10
    } else {
        0.42 + 0.12 * rng.next()
    };
    let whorls = if spruce { 30 } else { 19 };
    // From the ground up: higher branches lie over lower ones.
    for w in 0..whorls {
        let t = (f64::from(w) + 0.6 * rng.next()) / f64::from(whorls);
        let y = foot + (TOP - 0.05 - foot) * t;
        let taper = if spruce {
            (1.0 - t).powf(0.85)
        } else {
            (1.0 - t).powf(0.6) * (0.55 + 0.45 * (t * 4.0).min(1.0))
        };
        let full = 0.44 * taper + 0.02;
        let branches = if spruce { 9 } else { 6 };
        for b in 0..branches {
            // Around the trunk: those to the side are long, those towards
            // the eye short and lighter.
            let around = std::f64::consts::PI * (f64::from(b) + rng.next()) / f64::from(branches);
            let reach = around.cos() * full * (0.62 + 0.45 * rng.next());
            let front = around.sin();
            let droop = if spruce { 0.30 } else { 0.05 } * reach.abs() + 0.012 * front;
            let tip = [trunk(y) + reach, y - droop + 0.01 * rng.next()];
            let dabs = 3 + (reach.abs() * 26.0) as usize;
            for k in 0..dabs {
                let f = (k as f64 + rng.next()) / dabs as f64;
                let at = [
                    trunk(y) + (tip[0] - trunk(y)) * f,
                    y + (tip[1] - y) * f + 0.016 * (rng.next() - 0.5),
                ];
                let tone = (0.15 + 0.55 * f + 0.35 * front * rng.next() + 0.15 * t).min(1.0);
                let size = if spruce {
                    [0.030 * (1.15 - 0.4 * f), 0.012]
                } else {
                    [0.034, 0.020]
                };
                let turn = -(droop * 2.2) * reach.signum() + 0.5 * (rng.next() - 0.5);
                c.dab(cell, at, size, turn, mixed(dark, light, tone));
            }
        }
    }
}

/// A tree with a round, broken crown on forked limbs.
fn broadleaf(c: &mut Canvas, cell: Cell, rng: &mut Rng, birch: bool) {
    let bark = if birch {
        [0.62, 0.61, 0.57]
    } else {
        [0.40, 0.36, 0.30]
    };
    let (dark, light) = if birch {
        ([0.13, 0.19, 0.075], [0.40, 0.48, 0.20])
    } else {
        ([0.13, 0.175, 0.085], [0.38, 0.43, 0.22])
    };
    let fork = if birch { 0.52 } else { 0.38 };
    c.stroke(cell, [0.5, 0.0], [0.5, fork], [0.022, 0.017], bark);
    // Lobes of the crown, the back ones first.
    let lobes = if birch { 13 } else { 15 };
    let mut at: Vec<[f64; 4]> = (0..lobes)
        .map(|_| {
            let a = rng.next() * std::f64::consts::TAU;
            let r = rng.next().sqrt();
            let (wide, tall, mid) = if birch {
                (0.25, 0.62, 1.22)
            } else {
                (0.31, 0.62, 1.18)
            };
            let y = mid + tall * r * a.sin();
            // Narrower at the top.
            let x = 0.5 + wide * r * a.cos() * (1.25 - 0.45 * (y - 0.6));
            [x, y, 0.10 + 0.055 * rng.next(), rng.next()]
        })
        .collect();
    at.sort_unstable_by(|a, b| a[3].total_cmp(&b[3]));
    for l in &at {
        c.stroke(
            cell,
            [0.5, fork],
            [l[0], l[1]],
            [0.012, 0.003],
            scaled(bark, 0.8),
        );
    }
    for [x, y, r, depth] in at {
        for _ in 0..95 {
            let a = rng.next() * std::f64::consts::TAU;
            let d = rng.next().sqrt() * r * 1.15;
            let p = [x + d * a.cos(), y + d * a.sin() * 0.85];
            // Lit from above, darker inside and at the back.
            let up = (p[1] - y) / r * 0.5 + 0.5;
            let tone = (0.10 + 0.55 * up + 0.25 * depth + 0.25 * rng.next()).min(1.0);
            let size = 0.013 + 0.010 * rng.next();
            c.dab(cell, p, [size, size * 0.7], a, mixed(dark, light, tone));
        }
    }
}

/// Cells of the atlas of small plants. The last four are the first four seen
/// from above.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub(super) enum Plant {
    /// Sagebrush: grey-green, twiggy.
    Sage = 0,
    /// A rounder, fuller shrub.
    Shrub = 1,
    /// Juniper or dwarf willow, low and dense.
    Mat = 2,
    /// A young tree.
    Sapling = 3,
    /// Bunch grass.
    Tuft = 4,
    /// Meadow grass.
    Grass = 5,
    /// Fern.
    Fern = 6,
    /// Heather or crowberry.
    Heather = 7,
}

/// Cells side by side in the plant atlas.
pub(super) const PLANTS: usize = 12;
/// What is added to the first four cells for their view from above.
pub(super) const FROM_ABOVE: usize = 8;

/// Plants in grey: their colour comes with each plant.
pub(super) fn plant_atlas(side: usize) -> Vec<u8> {
    let mut c = Canvas::new(side * PLANTS, side);
    for index in 0..PLANTS {
        let cell = Cell { index, side };
        let mut rng = Rng::new(0xb054_a71a, index as i64, 1);
        let grey = |t: f64| [t; 3];
        match index {
            0..=3 => {
                // (width, height, dabs, dab size, share of bare twigs)
                let (wide, tall, n, size, twigs) = [
                    (0.44, 0.86, 420, 0.026, 16),
                    (0.44, 0.90, 460, 0.032, 8),
                    (0.47, 0.60, 420, 0.028, 4),
                    (0.30, 0.95, 330, 0.030, 5),
                ][index];
                for _ in 0..twigs {
                    let a = std::f64::consts::PI * (0.12 + 0.76 * rng.next());
                    let tip = [0.5 + wide * a.cos(), tall * a.sin()];
                    c.stroke(cell, [0.5, 0.0], tip, [0.012, 0.004], grey(0.34));
                }
                let mut dabs: Vec<[f64; 3]> = (0..n)
                    .map(|_| {
                        let a = std::f64::consts::PI * rng.next();
                        let r = rng.next().powf(0.42);
                        // Ragged outline: some arms are longer.
                        let arm = 0.78 + 0.22 * (a * 7.0 + index as f64).sin();
                        [0.5 + wide * r * arm * a.cos(), tall * r * arm * a.sin(), r]
                    })
                    .collect();
                dabs.sort_unstable_by(|a, b| b[2].total_cmp(&a[2]));
                for [x, y, r] in dabs {
                    let up = y / tall;
                    let tone = 0.26 + 0.36 * up + 0.10 * r + 0.22 * rng.next();
                    let s = size * (0.7 + 0.6 * rng.next());
                    c.dab(cell, [x, y], [s, s * 0.65], 6.3 * rng.next(), grey(tone));
                }
            }
            4 | 5 | 6 => {
                let blades = [64, 90, 26][index - 4];
                for b in 0..blades {
                    let from = 0.5 + 0.16 * (rng.next() - 0.5) * if index == 5 { 5.0 } else { 1.0 };
                    let lean = (rng.next() - 0.5) * if index == 5 { 0.35 } else { 0.95 };
                    let tall = (0.45 + 0.5 * rng.next()) * (1.0 - 0.45 * lean.abs());
                    let tone = 0.36 + 0.30 * f64::from(b) / f64::from(blades) + 0.14 * rng.next();
                    let mut last = [from, 0.0];
                    for k in 1..=6 {
                        let t = f64::from(k) / 6.0;
                        let p = [
                            (from + lean * t * t).clamp(0.03, 0.97),
                            tall * (t - 0.22 * t * t * lean.abs()),
                        ];
                        let w = if index == 6 {
                            0.004
                        } else {
                            0.0085 * (1.15 - t)
                        };
                        c.stroke(cell, last, p, [w, w], grey(tone * (0.7 + 0.4 * t)));
                        if index == 6 {
                            // Leaflets along the frond.
                            let s = 0.055 * (1.1 - t);
                            for side in [-1.0, 1.0] {
                                let q = [p[0] + side * s, p[1] + s * 0.35];
                                c.stroke(cell, p, q, [0.014, 0.006], grey(tone));
                            }
                        }
                        last = p;
                    }
                }
            }
            7 => {
                for k in 0..150 {
                    let x = 0.5 + 0.9 * (rng.next() - 0.5);
                    let edge = 1.0 - ((x - 0.5) * 2.0).powi(2);
                    let tall = (0.25 + 0.45 * rng.next()) * edge.max(0.1);
                    let tone = 0.30 + 0.35 * f64::from(k) / 150.0 + 0.15 * rng.next();
                    let tip = [x + 0.06 * (rng.next() - 0.5), tall];
                    c.stroke(cell, [x, 0.0], tip, [0.012, 0.009], grey(tone));
                    c.dab(cell, tip, [0.020, 0.028], 0.0, grey(tone * 1.25));
                }
            }
            _ => {
                // From above: a round, ragged crown.
                let mut dabs: Vec<[f64; 3]> = (0..460)
                    .map(|_| {
                        let a = std::f64::consts::TAU * rng.next();
                        let r = rng.next().sqrt();
                        let arm = 0.80 + 0.20 * (a * 5.0 + index as f64).sin();
                        let d = 0.44 * r * arm;
                        [0.5 + d * a.cos(), 0.5 + d * a.sin(), r]
                    })
                    .collect();
                dabs.sort_unstable_by(|a, b| b[2].total_cmp(&a[2]));
                for [x, y, r] in dabs {
                    let tone = 0.66 - 0.26 * r + 0.20 * rng.next();
                    let s = 0.030 * (0.7 + 0.6 * rng.next());
                    c.dab(cell, [x, y], [s, s * 0.7], 6.3 * rng.next(), grey(tone));
                }
            }
        }
    }
    c.bleed()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_tree_has_a_crown_and_clear_edges() {
        let side = 48;
        let a = tree_atlas(side);
        let alpha = |i: usize, j: usize| a[(j * side * TREES + i) * 4 + 3];
        for t in 0..TREES {
            let painted = (0..side)
                .flat_map(|i| (0..side * 2).map(move |j| (i, j)))
                .filter(|&(i, j)| alpha(t * side + i, j) > 0)
                .count();
            let share = painted as f64 / (side * side * 2) as f64;
            assert!((0.12..0.75).contains(&share), "tree {t}: {share}");
            assert!((0..side * 2).all(|j| alpha(t * side, j) == 0));
            assert!((0..side * 2).all(|j| alpha(t * side + side - 1, j) == 0));
        }
    }

    #[test]
    fn plants_start_at_the_ground() {
        let side = 48;
        let a = plant_atlas(side);
        let alpha = |i: usize, j: usize| a[(j * side * PLANTS + i) * 4 + 3];
        for p in 0..8 {
            assert!((0..side).any(|i| alpha(p * side + i, 1) > 0), "plant {p}");
            assert_eq!(alpha(p * side + 1, side - 1), 0, "corner of plant {p}");
        }
    }
}
