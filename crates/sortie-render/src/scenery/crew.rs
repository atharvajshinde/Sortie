//! The crew member who signals to the pilot: a jointed figure of a few
//! hundred triangles, posed anew for every frame.
//!
//! The signals follow the marshalling signals of ICAO Annex 2 as national
//! guides describe them: "chocks inserted" is both wands above the head,
//! jabbed inwards until they touch; "chocks removed" the same outwards;
//! "straight ahead" both arms bent, the wands moving from chest to head; and
//! "all clear" the right hand at head level with a thumb or wand up and the
//! left arm down.

use std::f32::consts::TAU;

use glam::{DVec3, Vec3};
use sortie_core::ramp::CrewState;

use super::Mesh;
use super::ramp::axes;
use crate::ramp::Stand;

/// A signal is given for this long, then the arms rest, seconds.
const SIGNAL_S: f32 = 5.0;
/// Time from one pose to another.
const MOVE_S: f32 = 0.5;

const OVERALL: [u8; 4] = [74, 82, 66, 255];
const VEST: [u8; 4] = [206, 226, 44, 255];
const STRIPE: [u8; 4] = [216, 218, 214, 255];
const BOOT: [u8; 4] = [30, 28, 26, 255];
const GLOVE: [u8; 4] = [52, 50, 46, 255];
const SKIN: [u8; 4] = [176, 128, 98, 255];
const CAP: [u8; 4] = [62, 66, 58, 255];
const EAR: [u8; 4] = [186, 40, 30, 255];
/// Wands glow: what is missing in the alpha shines (`scenery.frag`).
const WAND: [u8; 4] = [255, 92, 20, 40];

/// One arm in the figure's frame: `+x` outwards from the body, `+y` up from
/// the ground, `+z` forward, metres.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Arm {
    elbow: Vec3,
    hand: Vec3,
    /// Along the wand.
    wand: Vec3,
}

impl Arm {
    /// Between two poses. An arm that rises or falls far swings out to the
    /// side, not through the body.
    fn towards(self, to: Self, t: f32) -> Self {
        let out = Vec3::X * (1.2 * t * (1.0 - t) * (to.hand.y - self.hand.y).abs());
        Self {
            elbow: self.elbow.lerp(to.elbow, t) + out * 0.5,
            hand: self.hand.lerp(to.hand, t) + out,
            wand: self.wand.lerp(to.wand, t).normalize_or(to.wand),
        }
    }

    /// The same pose with bones of a fixed length.
    fn boned(self) -> Self {
        let elbow = SHOULDER + (self.elbow - SHOULDER).normalize_or(Vec3::NEG_Y) * UPPER_ARM_M;
        let hand = elbow + (self.hand - self.elbow).normalize_or(Vec3::NEG_Y) * FOREARM_M;
        Self {
            elbow,
            hand,
            ..self
        }
    }
}

/// Lengths of the bones, metres (estimated).
const UPPER_ARM_M: f32 = 0.285;
const FOREARM_M: f32 = 0.27;

const SHOULDER: Vec3 = Vec3::new(0.20, 1.44, 0.0);
const REST: Arm = Arm {
    elbow: Vec3::new(0.27, 1.16, -0.03),
    hand: Vec3::new(0.27, 0.90, 0.08),
    wand: Vec3::new(0.05, -0.93, 0.36),
};

/// Arms above the head; `apart` is 0 with the wands touching, 1 wide open.
fn overhead(apart: f32) -> Arm {
    let hand = Vec3::new(0.20 + 0.20 * apart, 1.96, 0.05);
    let lean = -0.42 + 0.95 * apart;
    Arm {
        elbow: Vec3::new(0.30 + 0.06 * apart, 1.70, 0.04),
        hand,
        wand: Vec3::new(lean, (1.0 - lean * lean).max(0.0).sqrt(), 0.0),
    }
}

/// Bent arm; the wand goes from the chest (0) to the head (1).
fn beckon(up: f32) -> Arm {
    let a = 0.15 + 1.25 * up;
    let elbow = Vec3::new(0.32, 1.22, 0.14);
    let along = Vec3::new(0.10, a.sin(), a.cos()).normalize();
    Arm {
        elbow,
        hand: elbow + along * 0.26,
        wand: along,
    }
}

const ALL_CLEAR: Arm = Arm {
    elbow: Vec3::new(0.42, 1.36, 0.12),
    hand: Vec3::new(0.40, 1.62, 0.18),
    wand: Vec3::new(0.0, 1.0, 0.0),
};

/// Quick one way, slow back: a jab. 0 to 1.
fn jab(t: f32) -> f32 {
    let p = t.rem_euclid(1.1) / 1.1;
    let x = if p < 0.35 { p / 0.35 } else { (1.0 - p) / 0.65 };
    x * x * (3.0 - 2.0 * x)
}

/// Right and left arm after `for_s` seconds in a state.
fn arms(state: CrewState, for_s: f32) -> [Arm; 2] {
    let signal = match state {
        CrewState::Away => return [REST; 2],
        CrewState::ChocksIn => [overhead(1.0 - jab(for_s)); 2],
        CrewState::ChocksOut => [overhead(jab(for_s)); 2],
        CrewState::ClearToTaxi => [beckon(0.5 - 0.5 * (for_s * TAU / 1.3).cos()); 2],
    };
    let after = match state {
        CrewState::ClearToTaxi => [ALL_CLEAR, REST],
        _ => [REST; 2],
    };
    let ease = |x: f32| {
        let x = x.clamp(0.0, 1.0);
        x * x * (3.0 - 2.0 * x)
    };
    let (rise, fall) = (ease(for_s / MOVE_S), ease((for_s - SIGNAL_S) / MOVE_S));
    std::array::from_fn(|i| {
        let arm = REST.towards(signal[i], rise).towards(after[i], fall);
        arm.boned()
    })
}

/// Writes the figure at `stand` relative to `eye`.
pub(super) fn build_person(
    mesh: &mut Mesh,
    stand: &Stand,
    eye: DVec3,
    state: CrewState,
    for_s: f32,
) {
    let (fwd, right) = axes(stand.heading_rad);
    let base = (stand.at_m - eye).as_vec3();
    let mut b = Figure {
        mesh,
        base,
        fwd,
        right,
    };
    // Nobody stands quite still.
    let sway = Vec3::X * (0.012 * (for_s * 0.9).sin());
    let v = Vec3::new;
    for side in [1.0, -1.0] {
        let x = |p: Vec3| v(p.x * side, p.y, p.z);
        let hip = x(v(0.10, 0.92, 0.0)) + sway;
        let knee = x(v(0.13, 0.50, 0.03));
        let ankle = x(v(0.15, 0.10, 0.0));
        b.limb(hip, knee, (0.095, 0.070), OVERALL);
        b.limb(knee, ankle, (0.070, 0.055), OVERALL);
        b.limb(ankle, x(v(0.17, 0.05, 0.19)), (0.055, 0.045), BOOT);
    }
    let at = |x: f32, y: f32, z: f32| v(x, y, z) + sway;
    b.trunk(
        &[
            (at(0.0, 0.88, 0.0), 0.165, 0.115, OVERALL),
            (at(0.0, 1.02, 0.0), 0.165, 0.115, VEST),
            (at(0.0, 1.12, 0.0), 0.170, 0.120, STRIPE),
            (at(0.0, 1.18, 0.0), 0.175, 0.122, VEST),
            (at(0.0, 1.38, 0.0), 0.200, 0.125, VEST),
            (at(0.0, 1.49, 0.0), 0.120, 0.080, VEST),
        ],
        8,
    );
    b.limb(
        at(0.0, 1.47, 0.0),
        at(0.0, 1.60, 0.01),
        (0.055, 0.055),
        SKIN,
    );
    b.trunk(
        &[
            (at(0.0, 1.555, 0.02), 0.045, 0.055, SKIN),
            (at(0.0, 1.60, 0.02), 0.075, 0.090, SKIN),
            (at(0.0, 1.70, 0.01), 0.080, 0.100, CAP),
            (at(0.0, 1.76, 0.0), 0.080, 0.100, CAP),
            (at(0.0, 1.81, 0.0), 0.040, 0.055, CAP),
        ],
        8,
    );
    // Peak of the cap and ear protectors.
    b.limb(
        at(0.0, 1.715, 0.10),
        at(0.0, 1.70, 0.17),
        (0.045, 0.030),
        CAP,
    );
    for side in [1.0, -1.0] {
        b.limb(
            at(0.070 * side, 1.665, 0.01),
            at(0.115 * side, 1.665, 0.01),
            (0.045, 0.036),
            EAR,
        );
    }
    for (arm, side) in arms(state, for_s).into_iter().zip([1.0, -1.0]) {
        let x = |p: Vec3| v(p.x * side, p.y, p.z) + sway;
        let (elbow, hand) = (x(arm.elbow), x(arm.hand));
        let along = v(arm.wand.x * side, arm.wand.y, arm.wand.z);
        b.limb(x(SHOULDER), elbow, (0.062, 0.048), OVERALL);
        b.limb(elbow, hand, (0.048, 0.034), OVERALL);
        b.limb(hand, hand + along * 0.10, (0.042, 0.036), GLOVE);
        let grip = hand + along * 0.10;
        b.limb(grip, grip + along * 0.34, (0.020, 0.020), WAND);
    }
}

/// Places solids of a figure in the frame `x` right, `y` up, `z` forward.
struct Figure<'a> {
    mesh: &'a mut Mesh,
    base: Vec3,
    fwd: Vec3,
    right: Vec3,
}

impl Figure<'_> {
    fn turn(&self, v: Vec3) -> Vec3 {
        self.right * v.x + Vec3::Y * v.y + self.fwd * v.z
    }

    /// Smoothly shaded vertex.
    fn vertex(&mut self, at: Vec3, normal: Vec3, colour: [u8; 4]) {
        let (p, n) = (self.base + self.turn(at), self.turn(normal));
        self.mesh.vertex(p, n, colour, glam::Vec2::ZERO);
    }

    /// Tapered round limb from `a` to `b` with a flat end at `b`.
    fn limb(&mut self, a: Vec3, b: Vec3, radius: (f32, f32), colour: [u8; 4]) {
        const SIDES: usize = 6;
        let along = (b - a).normalize_or(Vec3::Y);
        let u = along.any_orthonormal_vector();
        let w = along.cross(u);
        let round = |k: usize| {
            let (s, c) = (k as f32 / SIDES as f32 * TAU).sin_cos();
            u * c + w * s
        };
        for k in 0..SIDES {
            let (n0, n1) = (round(k), round(k + 1));
            let quad = [
                (a + n0 * radius.0, n0),
                (a + n1 * radius.0, n1),
                (b + n1 * radius.1, n1),
                (b + n0 * radius.1, n0),
            ];
            for i in [0, 1, 2, 0, 2, 3] {
                self.vertex(quad[i].0, quad[i].1, colour);
            }
            for p in [b, quad[2].0, quad[3].0] {
                self.vertex(p, along, colour);
            }
        }
    }

    /// Oval rings from the bottom up, each with its half width, half depth
    /// and the colour from there on.
    fn trunk(&mut self, rings: &[(Vec3, f32, f32, [u8; 4])], sides: usize) {
        let round = |k: usize| {
            let (s, c) = (k as f32 / sides as f32 * TAU).sin_cos();
            Vec3::new(c, 0.0, s)
        };
        for pair in rings.windows(2) {
            let ((a, aw, ad, colour), (b, bw, bd, _)) = (pair[0], pair[1]);
            for k in 0..sides {
                let (n0, n1) = (round(k), round(k + 1));
                let quad = [
                    (a + n0 * Vec3::new(aw, 0.0, ad), n0),
                    (a + n1 * Vec3::new(aw, 0.0, ad), n1),
                    (b + n1 * Vec3::new(bw, 0.0, bd), n1),
                    (b + n0 * Vec3::new(bw, 0.0, bd), n0),
                ];
                for i in [0, 1, 2, 0, 2, 3] {
                    self.vertex(quad[i].0, quad[i].1, colour);
                }
            }
        }
        if let Some(&(top, w, d, colour)) = rings.last() {
            for k in 0..sides {
                for p in [Vec3::ZERO, round(k), round(k + 1)] {
                    self.vertex(top + p * Vec3::new(w, 0.0, d), Vec3::Y, colour);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::STRIDE;
    use super::*;

    const SIGNALS: [CrewState; 3] = [
        CrewState::ChocksIn,
        CrewState::ChocksOut,
        CrewState::ClearToTaxi,
    ];

    #[test]
    fn the_figure_is_cheap_and_stands_on_the_ground() {
        for state in SIGNALS {
            let mut m = Mesh::new();
            let stand = Stand {
                at_m: DVec3::new(10.0, 50.0, 3.0),
                heading_rad: 1.0,
            };
            build_person(&mut m, &stand, DVec3::new(0.0, 50.0, 0.0), state, 1.0);
            let tris = m.bytes.len() / STRIDE / 3;
            assert!((300..700).contains(&tris), "{tris}");
            let y = |v: &[u8]| f32::from_ne_bytes([v[4], v[5], v[6], v[7]]);
            let (lo, hi) = (m.bytes.chunks(STRIDE).map(y))
                .fold((f32::MAX, f32::MIN), |(l, h), y| (l.min(y), h.max(y)));
            assert!((-0.02..0.05).contains(&lo), "{lo}");
            assert!((1.8..2.6).contains(&hi), "{hi}");
        }
    }

    #[test]
    fn arms_keep_their_length_and_never_jump() {
        for state in SIGNALS {
            let mut last = arms(state, 0.0);
            for i in 1..900 {
                let now = arms(state, i as f32 / 120.0);
                for (a, b) in now.iter().zip(&last) {
                    assert!(a.hand.distance(b.hand) < 0.06, "{state:?} at {i}");
                    let (upper, lower) = (a.elbow.distance(SHOULDER), a.hand.distance(a.elbow));
                    assert!((upper - UPPER_ARM_M).abs() < 1e-4, "{state:?} {upper}");
                    assert!((lower - FOREARM_M).abs() < 1e-4, "{state:?} {lower}");
                }
                last = now;
            }
        }
    }

    #[test]
    fn signals_differ_in_what_the_wands_do() {
        // Wand tips nearest each other and farthest apart in a signal.
        let gap = |state| {
            let tips = (60..500).map(|i| {
                let a = arms(state, i as f32 / 120.0)[0];
                a.hand.x + 0.44 * a.wand.x
            });
            tips.fold((f32::MAX, f32::MIN), |(l, h), x| (l.min(x), h.max(x)))
        };
        let (closest, _) = gap(CrewState::ChocksIn);
        assert!(closest.abs() < 0.04, "wands touch: {closest}");
        assert!(gap(CrewState::ChocksOut).1 > 0.5);
        let [right, left] = arms(CrewState::ClearToTaxi, 9.0);
        assert!(right.hand.y > 1.5 && left.hand.y < 1.0);
    }
}
