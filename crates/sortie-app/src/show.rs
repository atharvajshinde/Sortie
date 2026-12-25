//! A short airshow set to a track from the player's own music folder: four
//! jets at dusk, drawn from the position in the song.
//!
//! The flying is choreography, not simulation, but each jet banks and pulls as
//! its path needs: its lift points where the path bends. Everything here is a function
//! of the beat, so the picture follows the song through pauses and at any
//! playback speed, and any moment can be drawn on its own.

use glam::{DVec3, Mat3, Quat};
use sortie_core::night::NightSky;
use sortie_render::QualityTier;
use sortie_render::aircraft::{AircraftAnim, AircraftInstance};
use sortie_render::camera::CameraBasis;
use sortie_render::clouds::CloudWeather;
use sortie_render::color::Rgba8;
use sortie_render::effects::{BillboardParticle, EffectScene, max_particles_for_tier};
use sortie_render::scene::Scene;
use sortie_render::sky::{SkyPalette, SkyView};
use sortie_render::ui_overlay::Letterbox;

/// Beat of the recording the show was made for, measured from it. Other
/// versions still get the show, only not on the beat.
pub const SONG_BPM: f64 = 75.2;
/// Seconds per beat.
const BEAT_S: f64 = 60.0 / SONG_BPM;
/// Length of the show.
pub const SHOW_BEATS: f64 = 64.0;
/// One figure: display moves, then a quarter turn.
const PHRASE: f64 = 16.0;

const JETS: usize = 4;
/// Speed of the formation, m/s.
const SPEED_MPS: f64 = 120.0;
/// Heading at the start: out of the sunset, towards the camera.
const START_HEADING_DEG: f64 = 120.0;
/// Middle of the show over the ground, from the airfield, metres east and south.
const START_OFFSET_M: [f64; 2] = [-900.0, -900.0];
/// Height of the formation above the airfield, metres.
const HEIGHT_M: f64 = 240.0;

/// Beats at which each quarter turn starts and ends. The last comes early,
/// so the formation is level again before it splits.
const TURNS: [[f64; 2]; 4] = [[10.0, 16.0], [26.0, 32.0], [42.0, 48.0], [49.0, 55.0]];
/// Barrel rolls down the line: first start, beats between jets, length, radius.
const BARREL_FROM: f64 = 17.4;
const BARREL_GAP: f64 = 1.1;
const BARREL_BEATS: f64 = 4.6;
const BARREL_RADIUS_M: f64 = 10.0;
/// The pairs change sides between these beats, one over the other.
const CROSS: [f64; 2] = [32.5, 38.6];
const CROSS_HEIGHT_M: f64 = 11.5;
/// Aileron rolls, the left and right jets in opposite directions.
const ROLLS: [[f64; 2]; 2] = [[6.2, 9.4], [38.7, 41.9]];
/// A last roll each on the way up.
const CLIMB_ROLL: [f64; 2] = [59.8, 63.0];
/// The formation splits upwards here.
const SPLIT: f64 = 56.0;
/// Headings the jets leave on, from the formation's own, degrees.
const FAN_YAW_DEG: [f64; JETS] = [-70.0, -24.0, 24.0, 70.0];
/// Climb angle at the end of the pull, degrees.
const FAN_CLIMB_DEG: f64 = 62.0;
/// Beats the pull takes.
const PULL_BEATS: f64 = 6.0;
/// Burner speed at the end of the climb, m/s.
const CLIMB_SPEED_MPS: f64 = 190.0;

/// Smoke is on between these beats.
const SMOKE: [f64; 2] = [32.0, 62.5];
/// Time between smoke puffs, seconds.
const PUFF_S: f64 = 0.02;
/// First flare, and the beats between one flare and the next of a jet.
const FLARES_FROM: f64 = 59.5;
const FLARE_GAP: f64 = 0.25;
const FLARES_PER_JET: usize = 7;
const FLARE_BURN_S: f64 = 3.2;

/// The paths start this many beats early, for the jets behind the middle.
const RUN_UP: f64 = 2.0;
/// Path samples per beat.
const SAMPLES: usize = 32;

/// 0 before `a`, 1 after `b`, smooth between.
fn smooth(a: f64, b: f64, x: f64) -> f64 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Like [`smooth`], with a gentler start and end.
fn smoother(a: f64, b: f64, x: f64) -> f64 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * t * (t * (6.0 * t - 15.0) + 10.0)
}

/// 0 outside `a..b`, 1 in the middle, smooth.
fn bump(a: f64, b: f64, x: f64) -> f64 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    (std::f64::consts::PI * t).sin().powi(3)
}

/// Level direction for a heading: 0 is north (-Z), 90 degrees east (+X).
fn level(heading_rad: f64) -> DVec3 {
    DVec3::new(heading_rad.sin(), 0.0, -heading_rad.cos())
}

fn heading_rad(beat: f64) -> f64 {
    let quarters: f64 = TURNS
        .iter()
        .map(|[a, b]| turn_ease((beat - a) / (b - a)))
        .sum();
    START_HEADING_DEG.to_radians() + quarters * std::f64::consts::FRAC_PI_2
}

/// Eases a turn: the rate builds up, holds and fades, as a pilot flies it.
fn turn_ease(t: f64) -> f64 {
    const RAMP: f64 = 0.3;
    let t = t.clamp(0.0, 1.0);
    let ramp = |u: f64| {
        let x = u / RAMP;
        RAMP * (x * x * x - x * x * x * x * 0.5)
    };
    let turned = if t < RAMP {
        ramp(t)
    } else if t <= 1.0 - RAMP {
        t - RAMP * 0.5
    } else {
        1.0 - RAMP - ramp(1.0 - t)
    };
    turned / (1.0 - RAMP)
}

/// Places in the formation for each phrase: metres right of and behind its middle.
const SLOTS: [[[f64; 2]; JETS]; 4] = [
    // A shallow arrow.
    [[-33.0, 12.0], [-11.0, -4.0], [11.0, -4.0], [33.0, 12.0]],
    // One behind the other and stepped aside, to be seen from the side.
    [[-24.0, -39.0], [-8.0, -13.0], [8.0, 13.0], [24.0, 39.0]],
    // Two pairs.
    [[-40.0, 14.0], [-17.0, -10.0], [17.0, -10.0], [40.0, 14.0]],
    [[-33.0, 14.0], [-11.0, -8.0], [11.0, -8.0], [33.0, 14.0]],
];

/// Place of jet `k` in the formation: right and behind. The jets change
/// places during the turns.
fn slot(k: usize, beat: f64) -> [f64; 2] {
    let mut s = SLOTS[0][k];
    for p in 1..SLOTS.len() {
        let [a, b] = TURNS[p - 1];
        let t = smoother(a, b, beat);
        s = [0, 1].map(|c| s[c] + (SLOTS[p][k][c] - s[c]) * t);
    }
    // Having crossed, the left pair is the right one.
    let crossed = 1.0 - 2.0 * smoother(CROSS[0], CROSS[1], beat);
    [s[0] * crossed, s[1]]
}

/// Where jet `k` is off its place, metres right and up: the display moves
/// and the small drift of a hand on the stick.
fn deviation(k: usize, beat: f64) -> [f64; 2] {
    let start = BARREL_FROM + BARREL_GAP * k as f64;
    let angle = std::f64::consts::TAU * turn_ease((beat - start) / BARREL_BEATS);
    let over = if k < 2 { 1.0 } else { -1.0 };
    let s = beat * BEAT_S;
    let phase = k as f64 * 1.9;
    let drift =
        |period_s: f64, shift: f64| (std::f64::consts::TAU * s / period_s + phase * shift).sin();
    // The nose comes up a little before an aileron roll.
    let hop: f64 = ROLLS
        .iter()
        .map(|[a, b]| 3.5 * bump(a - 1.0, b + 0.6, beat))
        .sum();
    [
        BARREL_RADIUS_M * angle.sin() + 0.45 * drift(6.1, 1.0) + 0.25 * drift(3.7, 2.3),
        BARREL_RADIUS_M * (1.0 - angle.cos())
            + over * CROSS_HEIGHT_M * bump(CROSS[0], CROSS[1], beat)
            + hop
            + 0.4 * drift(5.3, 1.7)
            + 0.2 * drift(3.1, 0.6),
    ]
}

/// Roll that the path does not ask for: aileron rolls, right wing down first
/// for a positive angle.
fn aileron_roll_rad(k: usize, beat: f64) -> f64 {
    // Outwards, away from the other pair.
    let side = |crossed: bool| if (k < 2) != crossed { -1.0 } else { 1.0 };
    let [first, second] = ROLLS.map(|[a, b]| smoother(a, b, beat));
    let climb = smoother(CLIMB_ROLL[0], CLIMB_ROLL[1], beat);
    std::f64::consts::TAU * (side(false) * first + side(true) * (second + climb))
}

/// Afterburner: for the barrel rolls, the crossing and the climb.
fn burner(k: usize, beat: f64) -> f64 {
    let start = BARREL_FROM + BARREL_GAP * k as f64;
    let on = |a: f64, b: f64| smooth(a, a + 0.5, beat) - smooth(b - 0.6, b, beat);
    on(start - 0.3, start + BARREL_BEATS)
        + on(CROSS[0], CROSS[1])
        + smooth(SPLIT - 0.4, SPLIT + 0.4, beat)
}

/// One jet at one moment, in world space (Y up, metres).
#[derive(Debug, Clone, Copy)]
struct Pose {
    pos_m: DVec3,
    forward: DVec3,
    up: DVec3,
    /// Load factor, g.
    load_g: f64,
}

impl Pose {
    /// Orientation of the model, whose axes are +X left, +Y up, +Z forward.
    fn rotation(&self) -> Quat {
        let left = self.up.cross(self.forward);
        Quat::from_mat3(&Mat3::from_cols(
            left.as_vec3(),
            self.up.as_vec3(),
            self.forward.as_vec3(),
        ))
        .normalize()
    }
}

/// Rolls `up` about `forward`, right wing down for a positive angle.
fn rolled(forward: DVec3, up: DVec3, roll_rad: f64) -> DVec3 {
    let (s, c) = roll_rad.sin_cos();
    up * c + forward.cross(up) * s
}

/// Camera for one moment.
#[derive(Debug, Clone, Copy)]
struct Shot {
    eye_m: DVec3,
    target_m: DVec3,
    vertical_fov_rad: f64,
}

/// Follows the position in the song, which moves in steps of one audio
/// buffer, with a smooth clock.
#[derive(Debug, Clone, Copy, Default)]
struct SongClock {
    song_s: f64,
}

impl SongClock {
    /// Error at which the clock jumps instead of drifting back, seconds.
    const JUMP_S: f64 = 0.25;

    fn advance(&mut self, reported_s: f64, speed: f64, dt_s: f64) {
        let next = self.song_s + dt_s * speed;
        let error = reported_s - next;
        self.song_s = if error.abs() > Self::JUMP_S {
            reported_s
        } else {
            // Slow down or speed up a little, but never run backwards.
            (next + error * (1.0 - (-4.0 * dt_s).exp())).max(self.song_s)
        };
    }
}

/// What the player of the song is doing.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Song {
    /// Decoding: the screen stays black.
    Loading,
    Playing {
        position_s: f64,
        speed: f64,
    },
    Paused,
    /// There is no sound device: fly without it.
    Silent,
    /// Stopped, or another track plays.
    Gone,
}

/// Light and ground for the show.
pub struct Stage<'a> {
    pub palette: SkyPalette,
    pub sun_dir: [f32; 3],
    pub clouds: CloudWeather,
    /// Stars and moon.
    pub night: NightSky,
    pub tier: QualityTier,
    /// Number of the jets' livery in the renderer.
    pub livery: u8,
    pub ground_m: &'a dyn Fn(f64, f64) -> f64,
}

/// The show in progress.
pub struct Show {
    clock: SongClock,
    /// Draw this beat and stay there (for screenshots).
    frozen: Option<f64>,
    /// Middle of the formation, [`SAMPLES`] per beat.
    lead: Vec<DVec3>,
    /// The jets' own paths after [`SPLIT`], from the same spacing.
    fan: [Vec<DVec3>; JETS],
}

impl Show {
    /// `centre_m` is the airfield the show is flown over.
    pub fn new(centre_m: DVec3, frozen: Option<f64>) -> Self {
        let dt_s = BEAT_S / SAMPLES as f64;
        let steps = (SHOW_BEATS + 2.0 * RUN_UP) as usize * SAMPLES;
        let at = |i: usize| i as f64 / SAMPLES as f64 - RUN_UP;
        let mut pos = centre_m + DVec3::new(START_OFFSET_M[0], HEIGHT_M, START_OFFSET_M[1]);
        let mut lead = Vec::with_capacity(steps + 1);
        for i in 0..=steps {
            lead.push(pos);
            pos += level(heading_rad(at(i) + 0.5 / SAMPLES as f64)) * SPEED_MPS * dt_s;
        }
        let mut show = Self {
            clock: SongClock::default(),
            frozen,
            lead,
            fan: Default::default(),
        };
        let first = (SPLIT + RUN_UP) as usize * SAMPLES;
        show.fan = std::array::from_fn(|k| {
            let mut pos = show.in_line(k, SPLIT);
            let mut path = Vec::with_capacity(steps - first + 1);
            for i in first..=steps {
                path.push(pos);
                let mid = at(i) + 0.5 / SAMPLES as f64;
                let speed = SPEED_MPS
                    + (CLIMB_SPEED_MPS - SPEED_MPS) * smoother(SPLIT, SPLIT + PULL_BEATS, mid);
                pos += fan_direction(k, mid).0 * speed * dt_s;
            }
            path
        });
        show
    }

    /// Moves on with the song. Returns false once the show is over.
    pub fn advance(&mut self, song: Song, dt_s: f64) -> bool {
        if self.frozen.is_some() {
            return true;
        }
        match song {
            Song::Loading | Song::Paused => {}
            Song::Playing { position_s, speed } => self.clock.advance(position_s, speed, dt_s),
            Song::Silent => self.clock.song_s += dt_s,
            Song::Gone => return false,
        }
        self.beat() < SHOW_BEATS
    }

    fn beat(&self) -> f64 {
        self.frozen.unwrap_or(self.clock.song_s / BEAT_S)
    }

    fn sample(path: &[DVec3], index: f64) -> DVec3 {
        let last = path.len() - 1;
        let i = (index.max(0.0) as usize).min(last);
        path[i].lerp(path[(i + 1).min(last)], (index - i as f64).clamp(0.0, 1.0))
    }

    /// Middle of the formation; after the split, where it would have been.
    fn centre(&self, beat: f64) -> DVec3 {
        Self::sample(&self.lead, (beat + RUN_UP) * SAMPLES as f64)
    }

    /// Jet `k` on the formation's path at a beat of its own, beside the middle.
    fn in_line(&self, k: usize, beat: f64) -> DVec3 {
        let right = level(heading_rad(beat)).cross(DVec3::Y);
        let [aside, up] = deviation(k, beat);
        self.centre(beat) + right * (slot(k, beat)[0] + aside) + DVec3::Y * up
    }

    fn position(&self, k: usize, beat: f64) -> DVec3 {
        // A jet behind the others comes to the same place later, so they
        // follow each other through the turns.
        let own = beat - slot(k, beat)[1] / (SPEED_MPS * BEAT_S);
        if own <= SPLIT {
            self.in_line(k, own)
        } else {
            Self::sample(&self.fan[k], (own - SPLIT) * SAMPLES as f64)
        }
    }

    /// The jet's place, and the attitude its path needs: the nose along the
    /// path, the lift against gravity and into the bend.
    fn pose(&self, k: usize, beat: f64) -> Pose {
        const H_S: f64 = 0.3;
        let h = H_S / BEAT_S;
        let [before, pos_m, after] = [-h, 0.0, h].map(|d| self.position(k, beat + d));
        let forward = (after - before).normalize();
        let bend = (after - pos_m * 2.0 + before) / (H_S * H_S);
        let lift = bend + DVec3::Y * 9.81;
        let lift = lift - forward * lift.dot(forward);
        let up = rolled(forward, lift.normalize(), aileron_roll_rad(k, beat));
        // The nose rides above the path as the wing works harder.
        let load_g = lift.length() / 9.81;
        let alpha = (load_g * 1.6).min(11.0).to_radians();
        let (s, c) = alpha.sin_cos();
        let wing = lift.normalize();
        let raised = forward * c + wing * s;
        Pose {
            pos_m,
            forward: raised,
            up: (up - raised * up.dot(raised)).normalize(),
            load_g,
        }
    }

    fn anim(&self, k: usize, beat: f64) -> AircraftAnim {
        let h = 0.06;
        let (now, next) = (self.pose(k, beat), self.pose(k, beat + h));
        // Right wing going down is positive.
        let right = now.forward.cross(now.up);
        let rate = next.up.dot(right).atan2(next.up.dot(now.up)) / (h * BEAT_S);
        let aileron = (rate * 0.11).clamp(-0.35, 0.35) as f32;
        let pull = ((now.load_g - 1.0) * 0.03).clamp(0.0, 0.25) as f32;
        let burner = burner(k, beat).clamp(0.0, 1.0) as f32;
        AircraftAnim {
            // Trailing edge down is positive: the left one goes down to roll right.
            flaperon_l_rad: aileron,
            flaperon_r_rad: -aileron,
            stabilator_l_rad: aileron * 0.4 - pull,
            stabilator_r_rad: -aileron * 0.4 - pull,
            lef_l_rad: pull * 1.2,
            lef_r_rad: pull * 1.2,
            nozzle_open: 0.15 + 0.85 * burner,
            afterburner_plume: burner,
            flex: crate::flexing::steady((now.load_g - 1.0) as f32 / 9.0),
            ..AircraftAnim::default()
        }
    }

    /// The camera, held by hand: it wanders a little about its aim.
    fn shot(&self, beat: f64) -> Shot {
        let mut shot = self.steady_shot(beat);
        let s = beat * BEAT_S;
        let wave = |period_s: f64, shift: f64| (std::f64::consts::TAU * s / period_s + shift).sin();
        let reach = shot.eye_m.distance(shot.target_m) * shot.vertical_fov_rad;
        let side = (shot.target_m - shot.eye_m)
            .cross(DVec3::Y)
            .normalize_or_zero();
        shot.target_m += side * reach * (0.012 * wave(4.3, 0.0) + 0.006 * wave(1.9, 1.0))
            + DVec3::Y * reach * (0.010 * wave(3.6, 2.0) + 0.005 * wave(1.7, 0.5));
        shot
    }

    fn steady_shot(&self, beat: f64) -> Shot {
        let c = self.centre(beat);
        let f = level(heading_rad(beat));
        let left = -f.cross(DVec3::Y);
        let deg = f64::to_radians;
        if beat < PHRASE {
            // A still camera beside the path, zooming out as they arrive.
            let f0 = level(heading_rad(0.0));
            let left0 = -f0.cross(DVec3::Y);
            let eye = self.centre(TURNS[0][0]) + f0 * 95.0 + left0 * 62.0 - DVec3::Y * 14.0;
            let distance = eye.distance(c);
            Shot {
                eye_m: eye,
                target_m: c,
                vertical_fov_rad: (2.0 * (38.0 / distance).atan()).clamp(deg(7.0), deg(52.0)),
            }
        } else if beat < 2.0 * PHRASE {
            // Alongside and a little lower, so they stand against the sunset,
            // sliding from ahead of the jets to behind them.
            let along = 30.0 - 60.0 * smooth(16.0, 32.0, beat);
            Shot {
                eye_m: c + left * 96.0 + f * along - DVec3::Y * 13.0,
                target_m: c + DVec3::Y * 5.0,
                vertical_fov_rad: deg(47.0),
            }
        } else if beat < 3.0 * PHRASE {
            // Once round them, from below, clear of the smoke.
            let t = (beat - 32.0) / PHRASE;
            let turn = deg(60.0 + 330.0 * (0.4 * t + 0.6 * smooth(0.0, 1.0, t)));
            Shot {
                eye_m: c + (f * turn.cos() + left * turn.sin()) * 74.0 - DVec3::Y * 13.0,
                target_m: c + DVec3::Y * 2.0,
                vertical_fov_rad: deg(50.0),
            }
        } else if beat < SPLIT {
            // Under them through the last turn.
            Shot {
                eye_m: c - f * 58.0 - DVec3::Y * 34.0,
                target_m: c,
                vertical_fov_rad: deg(46.0),
            }
        } else {
            // A still camera far ahead: they come out of the sunset and the
            // fan opens in front of it.
            let from = self.centre(SPLIT);
            let f = level(heading_rad(SPLIT));
            let middle = (0..JETS).map(|k| self.position(k, beat)).sum::<DVec3>() / JETS as f64;
            let rise = smooth(SPLIT, SPLIT + 5.0, beat);
            Shot {
                eye_m: from + f * 1_050.0 - DVec3::Y * 90.0,
                target_m: from.lerp(middle, 0.6 * rise),
                vertical_fov_rad: deg(15.0 + 39.0 * rise),
            }
        }
    }

    /// Smoke and flares seen from `eye_m`.
    fn effects(&self, beat: f64, eye_m: DVec3, tier: QualityTier) -> EffectScene {
        let mut particles = Vec::new();
        for k in 0..JETS {
            for i in 0..FLARES_PER_JET {
                let born = FLARES_FROM + (i as f64) * FLARE_GAP;
                let age = (beat - born) * BEAT_S;
                if (0.0..FLARE_BURN_S).contains(&age) {
                    self.flare(k, i, born, age, eye_m, &mut particles);
                }
            }
        }
        // The rest of the tier's budget is smoke, the same for every jet.
        let puffs = max_particles_for_tier(tier).min(900) - JETS * FLARES_PER_JET * 6;
        let per_jet = puffs / JETS;
        let life_s = per_jet as f64 * PUFF_S;
        let now = (beat * BEAT_S / PUFF_S).floor();
        for i in 0..per_jet {
            // Puffs keep their place in the air: they are born on a fixed beat.
            let born_s = (now - i as f64) * PUFF_S;
            let born = born_s / BEAT_S;
            if !(SMOKE[0]..SMOKE[1]).contains(&born) {
                continue;
            }
            let age = beat * BEAT_S - born_s;
            let fade = (1.0 - age / life_s).clamp(0.0, 1.0);
            for k in 0..JETS {
                let p = self.pose(k, born);
                let at = p.pos_m - p.forward * 9.0 + DVec3::Y * 0.6 * age;
                particles.push(BillboardParticle {
                    pos_rel_m: (at - eye_m).as_vec3(),
                    radius_m: (2.9 + 2.0 * age) as f32,
                    color: Rgba8([226, 206, 204, (72.0 * fade) as u8]),
                    additive: false,
                });
            }
        }
        EffectScene {
            particles,
            ..EffectScene::default()
        }
    }

    /// One flare: thrown down and aside, slowed by drag, falling.
    fn flare(
        &self,
        k: usize,
        i: usize,
        born: f64,
        age: f64,
        eye_m: DVec3,
        out: &mut Vec<BillboardParticle>,
    ) {
        let p = self.pose(k, born);
        let side = if i.is_multiple_of(2) { 1.0 } else { -1.0 };
        let v0 =
            p.forward * CLIMB_SPEED_MPS * 0.8 - p.up * 18.0 + p.forward.cross(p.up) * side * 26.0;
        let drag_s = 0.55;
        let at = |t: f64| {
            let gone = drag_s * (1.0 - (-t / drag_s).exp());
            p.pos_m - p.forward * 5.0 + v0 * gone - DVec3::Y * 9.81 * drag_s * (t - gone)
        };
        let glow = 1.0 - smooth(FLARE_BURN_S * 0.7, FLARE_BURN_S, age);
        let rel = (at(age) - eye_m).as_vec3();
        for (radius_m, rgb, alpha) in [(6.0, [255, 176, 72], 170.0), (2.2, [255, 250, 228], 255.0)]
        {
            out.push(BillboardParticle {
                pos_rel_m: rel,
                radius_m,
                color: Rgba8([rgb[0], rgb[1], rgb[2], (alpha * glow) as u8]),
                additive: true,
            });
        }
        for j in 1..=4 {
            let back = 0.11 * f64::from(j);
            if age > back {
                out.push(BillboardParticle {
                    pos_rel_m: (at(age - back) - eye_m).as_vec3(),
                    radius_m: 1.0 + 2.2 * back as f32,
                    color: Rgba8([232, 214, 200, (100.0 * glow * (1.0 - back)) as u8]),
                    additive: false,
                });
            }
        }
    }

    /// Bars that close in at the start and the fades at both ends.
    pub fn letterbox(&self) -> Letterbox {
        let beat = self.beat();
        let shown = smooth(0.0, 2.5, beat) * (1.0 - smooth(61.5, 63.8, beat));
        Letterbox {
            bar: 0.11,
            logo: (smooth(2.5, 4.5, beat) * (1.0 - smooth(9.0, 10.5, beat))) as f32,
            fade: (1.0 - shown) as f32,
            hint: (1.0..9.0)
                .contains(&beat)
                .then(|| "Any key skips".to_owned()),
        }
    }

    /// The picture at this moment.
    pub fn scene(&self, stage: &Stage<'_>, width: u32, height: u32) -> Scene {
        let beat = self.beat();
        let shot = self.shot(beat);
        let eye = shot.eye_m;
        let aircraft = (0..JETS)
            .map(|k| {
                let p = self.pose(k, beat);
                // Four jets this close are too many triangles for Potato.
                let light = stage.tier == QualityTier::Potato && p.pos_m.distance(eye) < 250.0;
                AircraftInstance {
                    model: 0,
                    livery: stage.livery,
                    position_rel_m: (p.pos_m - eye).as_vec3(),
                    rotation: p.rotation(),
                    anim: self.anim(k, beat),
                    forced_lod: light.then_some(1),
                    agl_m: Some((p.pos_m.y - (stage.ground_m)(p.pos_m.x, p.pos_m.z)) as f32),
                }
            })
            .collect();
        Scene {
            view: SkyView {
                camera: CameraBasis::look_at(eye, shot.target_m, DVec3::Y),
                vertical_fov_rad: shot.vertical_fov_rad as f32,
                aspect: width as f32 / height.max(1) as f32,
                camera_altitude_m: eye.y as f32,
                sun_dir: stage.sun_dir,
            },
            camera_pos_m: eye,
            palette: stage.palette,
            show_terrain: true,
            test_mesh: None,
            aircraft,
            people: Vec::new(),
            cockpit: None,
            hud: None,
            effects: self.effects(beat, eye, stage.tier),
            ui_overlay: None,
            dark: None,
            ordnance: sortie_render::scene::Ordnance::default(),
            ships: Default::default(),
            ramp: sortie_render::ramp::RampScene::default(),
            clouds: stage.clouds,
            night: stage.night,
            film_look: 0.0,
            studio: None,
            time_s: (beat * BEAT_S) as f32,
        }
    }
}

/// Direction of flight and of the jet's back while it pulls up and away.
fn fan_direction(k: usize, beat: f64) -> (DVec3, DVec3) {
    let heading = heading_rad(SPLIT);
    let climb = FAN_CLIMB_DEG.to_radians();
    let from = level(heading);
    let to = level(heading - FAN_YAW_DEG[k].to_radians()) * climb.cos() + DVec3::Y * climb.sin();
    // The pull is an arc in the plane of both directions.
    let up = (to - from * to.dot(from)).normalize();
    let angle = from.dot(to).clamp(-1.0, 1.0).acos() * turn_ease((beat - SPLIT) / PULL_BEATS);
    let (s, c) = angle.sin_cos();
    (from * c + up * s, up * c - from * s)
}

#[cfg(test)]
mod tests {
    use super::*;
    use sortie_terrain::Terrain;

    const STEP: f64 = 0.01;

    fn show() -> Show {
        Show::new(DVec3::new(0.0, 1_000.0, 0.0), None)
    }

    fn beats() -> impl Iterator<Item = f64> {
        (0..(SHOW_BEATS / STEP) as usize).map(|i| i as f64 * STEP)
    }

    #[test]
    fn the_jets_never_jump() {
        let s = show();
        for k in 0..JETS {
            for b in beats() {
                let (p, q) = (s.pose(k, b), s.pose(k, b + STEP));
                let speed = p.pos_m.distance(q.pos_m) / (STEP * BEAT_S);
                assert!((70.0..230.0).contains(&speed), "jet {k}, beat {b}: {speed}");
                let turned = p.rotation().angle_between(q.rotation());
                // An F-16 rolls at up to about 324 degrees a second.
                let rate = f64::from(turned).to_degrees() / (STEP * BEAT_S);
                assert!(rate < 324.0, "jet {k}, beat {b}: {rate} deg/s");
            }
        }
    }

    #[test]
    fn the_jets_pull_what_an_f16_can() {
        let s = show();
        let most = (0..JETS)
            .flat_map(|k| beats().step_by(5).map(move |b| (k, b)))
            .map(|(k, b)| (s.pose(k, b).load_g, k, b))
            .max_by(|a, b| a.0.total_cmp(&b.0))
            .expect("poses");
        assert!((5.0..9.0).contains(&most.0), "{most:?}");
    }

    #[test]
    fn the_jets_keep_clear_of_each_other_and_the_camera() {
        let s = show();
        for b in beats() {
            let at: Vec<DVec3> = (0..JETS).map(|k| s.position(k, b)).collect();
            let eye = s.shot(b).eye_m;
            for i in 0..JETS {
                // An F-16 is 15 m long and 10 m across.
                assert!(at[i].distance(eye) > 18.0, "camera at beat {b}");
                for j in 0..i {
                    let gap = at[i].distance(at[j]);
                    assert!(gap > 18.0, "jets {i} and {j} at beat {b}: {gap} m");
                }
            }
        }
    }

    #[test]
    fn the_camera_moves_only_at_the_cuts() {
        let s = show();
        let mut before = s.shot(0.0);
        for b in beats().skip(1) {
            let now = s.shot(b);
            let cut = [16.0, 32.0, 48.0, SPLIT]
                .iter()
                .any(|c| (b - c).abs() < STEP * 1.5);
            let moved = before.eye_m.distance(now.eye_m) / (STEP * BEAT_S);
            assert!(cut || moved < 260.0, "beat {b}: {moved} m/s");
            before = now;
        }
    }

    #[test]
    fn everything_stays_above_the_ground() {
        let dir =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/terrain/sierra");
        let terrain = Terrain::load(&dir).expect("sierra");
        let af = terrain.desc.airfields.first().expect("airfield");
        let s = Show::new(
            DVec3::new(af.center_x_m, af.elevation_m, af.center_z_m),
            None,
        );
        for b in beats().step_by(5) {
            for p in (0..JETS).map(|k| s.position(k, b)).chain([s.shot(b).eye_m]) {
                let above = p.y - terrain.height_at(p.x, p.z);
                assert!(above > 60.0, "beat {b}: {above} m");
            }
        }
    }

    #[test]
    fn the_formation_flies_a_full_circle() {
        let turned = heading_rad(SHOW_BEATS) - heading_rad(0.0);
        assert!((turned - std::f64::consts::TAU).abs() < 1e-9);
    }

    #[test]
    fn particles_fit_every_tier() {
        let s = show();
        for tier in [QualityTier::Potato, QualityTier::Medium, QualityTier::High] {
            for b in beats().step_by(20) {
                let n = s.effects(b, DVec3::ZERO, tier).particles.len();
                assert!(n <= max_particles_for_tier(tier), "beat {b}: {n}");
            }
        }
    }

    #[test]
    fn the_clock_smooths_audio_steps_and_follows_pauses() {
        let (mut s, mut real) = (show(), 0.0);
        for _ in 0..600 {
            real += 1.0 / 60.0;
            // The mixer reports whole buffers of 46 ms.
            let reported = (real / 0.046_f64).floor() * 0.046;
            let before = s.clock.song_s;
            assert!(s.advance(
                Song::Playing {
                    position_s: reported,
                    speed: 1.0
                },
                1.0 / 60.0
            ));
            let step = s.clock.song_s - before;
            assert!((0.010..0.024).contains(&step) || before == 0.0, "{step}");
        }
        assert!((s.clock.song_s - real).abs() < 0.06);
        let held = s.clock.song_s;
        assert!(s.advance(Song::Paused, 1.0));
        assert_eq!(s.clock.song_s, held);
        assert!(!s.advance(Song::Gone, 0.01), "another track ends it");
        assert!(s.advance(Song::Silent, 1.0));
        assert_eq!(s.clock.song_s, held + 1.0, "it flies without sound");
        let end = Song::Playing {
            position_s: SHOW_BEATS * BEAT_S + 0.1,
            speed: 1.0,
        };
        assert!(!s.advance(end, 0.01), "it ends by itself");
    }

    #[test]
    fn it_fades_in_and_out() {
        let fade = |b| Show::new(DVec3::ZERO, Some(b)).letterbox().fade;
        assert_eq!((fade(0.0), fade(30.0), fade(SHOW_BEATS)), (1.0, 0.0, 1.0));
    }
}
