//! The contrails of every jet: a line of points in the air behind it, drawn
//! as a flat band that widens and thins until it has gone.

use std::collections::{BTreeMap, VecDeque};

use glam::{DVec3, Vec3};
use sortie_render::color::Rgba8;
use sortie_render::effects::Ribbon;
use sortie_sim::contrail::contrail_at;

/// Way flown between two points, metres.
const STEP_M: f64 = 50.0;
/// A longer way than this was not flown: the jet was put somewhere else.
const JUMP_M: f64 = 1_500.0;
/// Most points of one jet. Beyond it the older half is thinned out.
const MAX_KNOTS: usize = 360;
/// The exhaust has to cool before ice forms: clear air behind the nozzle, and
/// the way over which the contrail then thickens, metres.
const GAP_M: f64 = 28.0;
const RAMP_M: f64 = 45.0;
/// Points over which a contrail thickens where it began.
const STARTS_OVER: f32 = 5.0;
/// Pieces shorter than this against their distance are joined.
const FINE: f64 = 0.012;
/// Opacity at which a piece is no longer worth drawing.
const FAINT: f32 = 0.012;

/// A point of a contrail.
#[derive(Debug, Clone, Copy)]
struct Knot {
    pos_m: DVec3,
    /// Movement of the air there, m/s.
    drift_mps: DVec3,
    age_s: f32,
    lifetime_s: f32,
    strength: f32,
    /// The contrail goes on from the point before.
    joined: bool,
    /// Unevenness, 0 to 1.
    lump: f32,
}

impl Knot {
    fn is_alive(&self) -> bool {
        self.age_s < self.lifetime_s
    }

    /// Half the width, metres. It opens fast in the wake, then slowly.
    fn half_width_m(&self) -> f32 {
        let grown = 1.6 * self.age_s.powf(0.72);
        (1.0 + grown) * (0.85 + 0.3 * self.lump)
    }

    fn alpha(&self) -> f32 {
        let left = (1.0 - self.age_s / self.lifetime_s).clamp(0.0, 1.0);
        // Spread over more air, the same ice hides less.
        let thinned = 1.0 / (1.0 + self.age_s * 0.012);
        0.85 * self.strength * left.powf(0.8) * thinned * (0.75 + 0.25 * self.lump)
    }
}

/// A jet that may leave a contrail.
#[derive(Debug, Clone, Copy)]
pub struct Source {
    pub id: u32,
    /// Its nozzle, render metres.
    pub nozzle_m: DVec3,
    /// Movement of the air there, m/s.
    pub drift_mps: DVec3,
    /// Its engine burns.
    pub running: bool,
}

/// Every contrail in the sky.
#[derive(Debug, Default)]
pub struct Contrails {
    /// Points of each jet, the oldest first.
    tracks: BTreeMap<u32, VecDeque<Knot>>,
    /// Nozzles of the jets that leave one now.
    heads: BTreeMap<u32, DVec3>,
}

impl Contrails {
    pub fn clear(&mut self) {
        self.tracks.clear();
        self.heads.clear();
    }

    /// Moves everything on by `dt_s`, on a day with this share of the sky
    /// under cirrus.
    pub fn update(&mut self, sources: impl Iterator<Item = Source>, cirrus: f64, dt_s: f32) {
        for track in self.tracks.values_mut() {
            for k in track.iter_mut() {
                k.age_s += dt_s;
                k.pos_m += k.drift_mps * f64::from(dt_s);
            }
            // Not always the oldest: a jet may have climbed out of dry air.
            drop_knots(track, |_, k| !k.is_alive(), true);
        }
        self.tracks.retain(|_, t| !t.is_empty());

        self.heads.clear();
        for s in sources.filter(|s| s.running) {
            if let Some(made) = contrail_at(s.nozzle_m.y, cirrus) {
                self.heads.insert(s.id, s.nozzle_m);
                let track = self.tracks.entry(s.id).or_default();
                extend(track, &s, made.strength as f32, made.lifetime_s as f32);
            }
        }
    }

    /// The bands as seen from `camera_m`, the nearest jet's first.
    pub fn ribbons(&self, camera_m: DVec3) -> Vec<Ribbon> {
        let distance = |track: &VecDeque<Knot>| {
            let sample = track.iter().step_by(8);
            sample
                .map(|k| k.pos_m.distance_squared(camera_m))
                .fold(f64::INFINITY, f64::min)
        };
        let mut order: Vec<_> = self
            .tracks
            .iter()
            .map(|(id, track)| (distance(track), self.heads.get(id), track))
            .collect();
        order.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut out = Vec::new();
        for (_, head, track) in order {
            add_band(&outline(track, head.copied(), camera_m), &mut out);
        }
        out
    }
}

/// Adds a point at the nozzle once the jet has come far enough.
fn extend(track: &mut VecDeque<Knot>, s: &Source, strength: f32, lifetime_s: f32) {
    let way_m = track.back().map(|k| k.pos_m.distance(s.nozzle_m));
    if way_m.is_some_and(|w| w < STEP_M) {
        return;
    }
    let n = s.nozzle_m;
    let scatter = (n.x * 12.989 + n.y * 37.719 + n.z * 78.233).sin() * 43_758.545;
    track.push_back(Knot {
        pos_m: n,
        drift_mps: s.drift_mps,
        age_s: 0.0,
        lifetime_s,
        strength,
        joined: way_m.is_some_and(|w| w < JUMP_M),
        lump: scatter.rem_euclid(1.0) as f32,
    });
    if track.len() > MAX_KNOTS {
        let half = track.len() / 2;
        drop_knots(track, |i, _| i < half && i % 2 == 1, false);
    }
}

/// Removes the points that `goes` picks. Those round a removed one stay
/// joined unless it `leaves_gap`; a gap that was there stays in any case.
fn drop_knots(track: &mut VecDeque<Knot>, goes: impl Fn(usize, &Knot) -> bool, leaves_gap: bool) {
    let (mut i, mut gap) = (0, false);
    track.retain_mut(|k| {
        let out = goes(i, k);
        i += 1;
        if out {
            gap |= leaves_gap || !k.joined;
        } else {
            k.joined &= !gap;
            gap = false;
        }
        !out
    });
}

/// A point of the band as drawn.
#[derive(Debug, Clone, Copy)]
pub struct Shown {
    pub rel_m: Vec3,
    pub half_m: f32,
    pub alpha: f32,
    /// To the point before it.
    pub joined: bool,
    /// Colour of smoke; a contrail has none.
    pub smoke: Option<[u8; 3]>,
}

impl Shown {
    fn color(&self) -> Rgba8 {
        // Beside the camera one looks through it, not at it.
        let (from_m, over_m) = if self.smoke.is_some() {
            (4.0, 12.0)
        } else {
            (6.0, 40.0)
        };
        let near = ((self.rel_m.length() - from_m) / over_m).clamp(0.0, 1.0);
        let [r, g, b] = self.smoke.unwrap_or([255; 3]);
        Rgba8([r, g, b, (255.0 * self.alpha * near) as u8])
    }
}

/// The points worth drawing from `camera_m`, up to where ice forms behind the
/// nozzle at `head_m`.
fn outline(track: &VecDeque<Knot>, head_m: Option<DVec3>, camera_m: DVec3) -> Vec<Shown> {
    let mut line: Vec<Shown> = Vec::with_capacity(track.len() + 1);
    let mut last: Option<DVec3> = None;
    let mut since_start = 0.0_f32;
    for (i, k) in track.iter().enumerate() {
        since_start = if k.joined { since_start + 1.0 } else { 0.0 };
        // Far away, one long piece looks like many short ones. The ends of a
        // piece and the thickening behind the jet need all their points.
        let inner = k.joined && track.get(i + 1).is_some_and(|n| n.joined);
        let short = FINE * k.pos_m.distance(camera_m);
        if inner && i + 3 < track.len() && last.is_some_and(|l| k.pos_m.distance(l) < short) {
            continue;
        }
        last = Some(k.pos_m);
        // A piece thickens over its first points and tapers off at its last.
        let ends_here = track.get(i + 1).map_or(head_m.is_none(), |n| !n.joined);
        let taper = if ends_here {
            0.0
        } else {
            (since_start / STARTS_OVER).min(1.0)
        };
        let behind_m = head_m.map_or(f64::INFINITY, |h| h.distance(k.pos_m));
        line.push(Shown {
            rel_m: (k.pos_m - camera_m).as_vec3(),
            half_m: k.half_width_m(),
            alpha: k.alpha() * taper * ((behind_m - GAP_M) / RAMP_M).clamp(0.0, 1.0) as f32,
            joined: k.joined,
            smoke: None,
        });
    }
    // A last point that moves with the jet, so that the band does not grow
    // in steps.
    if let (Some(head), Some(k)) = (head_m, track.back()) {
        let to = head - k.pos_m;
        let tip_m = to.length() - GAP_M;
        if tip_m > 0.5 {
            line.push(Shown {
                rel_m: (k.pos_m + to.normalize() * tip_m - camera_m).as_vec3(),
                half_m: 1.0,
                alpha: 0.0,
                joined: true,
                smoke: None,
            });
        }
    }
    line
}

/// Turns the points into pieces of a band that faces the camera.
pub fn add_band(line: &[Shown], out: &mut Vec<Ribbon>) {
    let mut before: Option<(Shown, Vec3)> = None;
    for (i, &here) in line.iter().enumerate() {
        let from = if here.joined { i.saturating_sub(1) } else { i };
        let to = match line.get(i + 1) {
            Some(next) if next.joined => i + 1,
            _ => i,
        };
        let along = line[to].rel_m - line[from].rel_m;
        let across = along.cross(here.rel_m).try_normalize().unwrap_or(Vec3::Y);
        let mut side = across * here.half_m;
        if let Some((last, last_side)) = before.filter(|_| here.joined) {
            // A band that turns end-on must not twist over.
            if side.dot(last_side) < 0.0 {
                side = -side;
            }
            if last.alpha.max(here.alpha) > FAINT {
                out.push(Ribbon {
                    ends_rel_m: [last.rel_m, here.rel_m],
                    sides_m: [last_side, side],
                    colors: [last.color(), here.color()],
                    additive: false,
                    smoke: here.smoke.is_some(),
                });
            }
        }
        before = Some((here, side));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn jet(nozzle_m: DVec3) -> Source {
        Source {
            id: 1,
            nozzle_m,
            drift_mps: DVec3::ZERO,
            running: true,
        }
    }

    /// Flies straight east at `speed_mps` for `seconds`.
    fn fly(c: &mut Contrails, height_m: f64, speed_mps: f64, seconds: f64) -> DVec3 {
        let mut p = DVec3::new(0.0, height_m, 0.0);
        let dt_s = 1.0 / 60.0;
        for _ in 0..(seconds / dt_s) as usize {
            p.x += speed_mps * dt_s;
            c.update(std::iter::once(jet(p)), 0.45, dt_s as f32);
        }
        p
    }

    #[test]
    fn a_contrail_is_whole_and_begins_behind_the_jet() {
        let mut c = Contrails::default();
        let at = fly(&mut c, 10_000.0, 250.0, 60.0);
        let ribbons = c.ribbons(at - DVec3::new(2_000.0, 300.0, 1_000.0));
        assert!(ribbons.len() > 20);
        for w in ribbons.windows(2) {
            assert!(w[0].ends_rel_m[1].distance(w[1].ends_rel_m[0]) < 0.01);
            assert!(w[0].sides_m[1].distance(w[1].sides_m[0]) < 0.01);
        }
        // Nothing shows right behind the nozzle, and it thickens from there.
        for r in &ribbons {
            for (end, color) in r.ends_rel_m.iter().zip(r.colors) {
                let behind_m = 2_000.0 - f64::from(end.x);
                let most = ((behind_m - GAP_M) / RAMP_M).clamp(0.0, 1.0) * 255.0;
                assert!(f64::from(color.0[3]) <= most + 1.0, "{behind_m}");
            }
        }
    }

    #[test]
    fn none_forms_low_down_and_the_points_stay_few() {
        let mut c = Contrails::default();
        fly(&mut c, 5_000.0, 250.0, 10.0);
        assert!(c.ribbons(DVec3::ZERO).is_empty());
        fly(&mut c, 10_000.0, 600.0, 140.0);
        assert!(c.tracks[&1].len() <= MAX_KNOTS);
        assert!(c.tracks[&1].iter().skip(1).all(|k| k.joined));
    }

    #[test]
    fn a_jet_put_elsewhere_draws_no_line_there() {
        let mut c = Contrails::default();
        fly(&mut c, 10_000.0, 250.0, 5.0);
        for k in 0..5 {
            let there = DVec3::new(50_000.0 + 60.0 * f64::from(k), 10_000.0, 0.0);
            c.update(std::iter::once(jet(there)), 0.45, 0.02);
        }
        let ribbons = c.ribbons(DVec3::new(25_000.0, 0.0, 0.0));
        let length = |r: &Ribbon| r.ends_rel_m[0].distance(r.ends_rel_m[1]);
        let longest = ribbons.iter().map(length).fold(0.0, f32::max);
        assert!(longest < 1_000.0, "{longest}");
    }
}
